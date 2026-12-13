//! How fast a workspace is read (#1746): `workspace.show` reads its repositories at once, through
//! a git that the test slows down and watches. Throwaway repositories, temporary folders.

use crate::common;

use std::path::PathBuf;

use common::User;
use serde_json::json;

const REPOSITORIES: [&str; 3] = ["web", "api", "lib"];

/// How long the watched git takes for each `status` of a worktree.
const SLOW_MS: u64 = 600;

/// A user whose daemon runs, for itself, a git that writes when each worktree's `status` of
/// `workspace.show` (the one call that skips the optional locks) began and ended to `reads`,
/// taking `SLOW_MS` for it.
fn watched_git() -> (User, PathBuf) {
    let user = User::new();
    let real = std::process::Command::new("sh")
        .args(["-c", "command -v git"])
        .output()
        .unwrap();
    let real = String::from_utf8(real.stdout).unwrap().trim().to_owned();
    let (bin, reads) = (user.path("watched-git"), user.path("reads"));
    std::fs::create_dir_all(&bin).unwrap();
    // Made here: the daemon's git is confined, and may add to a file it could not have made.
    std::fs::write(&reads, "").unwrap();
    let script = bin.join("git");
    let seconds = SLOW_MS as f64 / 1000.0;
    std::fs::write(
        &script,
        format!(
            "#!/bin/sh\ncase \"$*\" in *\"no-optional-locks status\"*)\n  \
             began=$(date +%s%N); sleep {seconds}\n  \
             echo \"$began $(date +%s%N)\" >> '{reads}';;\nesac\nexec '{real}' \"$@\"\n",
            reads = reads.display(),
        ),
    )
    .unwrap();
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
    // The daemon's own git is the one found at its start, not the `PATH`'s first.
    (
        user.with_env("FLOTTILLE_TEST_GIT", script.to_str().unwrap()),
        reads,
    )
}

/// A project `app` of three repositories, each pushed to a bare remote of its own, and its ready
/// workspace `login`.
fn three_repositories(user: &User) {
    let folder = user.path("work/app");
    for repository in REPOSITORIES {
        let dir = folder.join(repository);
        user.git_init(&dir);
        std::fs::write(dir.join("README.md"), format!("{repository}\n")).unwrap();
        user.git(&dir, &["add", "."]);
        user.git(&dir, &["commit", "--quiet", "-m", "start"]);
        let remote = user.path(&format!("remotes/{repository}.git"));
        user.git(
            &user.path(""),
            &["init", "--quiet", "--bare", remote.to_str().unwrap()],
        );
        user.git(&dir, &["remote", "add", "origin", remote.to_str().unwrap()]);
        user.git(&dir, &["push", "--quiet", "origin", "main"]);
    }
    user.call("project.add", json!({"folder": folder, "name": "app"}))
        .unwrap();
    let workspace = user
        .call(
            "workspace.create",
            json!({"project": "app", "name": "login"}),
        )
        .unwrap();
    assert_eq!(workspace["state"], "ready", "{workspace}");
}

#[test]
fn a_workspace_of_three_repositories_is_read_concurrently() {
    let (user, reads) = watched_git();
    three_repositories(&user);

    let shown = user
        .call("workspace.show", json!({"project": "app", "name": "login"}))
        .unwrap();

    let repositories = shown["repositories"].as_array().unwrap();
    assert_eq!(repositories.len(), 3, "{shown}");
    for repository in repositories {
        assert_eq!(repository["branch"], "app/login", "{repository}");
        assert_eq!(repository["uncommitted"], 0, "{repository}");
        assert_eq!(repository["ahead"], 0, "{repository}");
    }
    let spans: Vec<(u128, u128)> = std::fs::read_to_string(&reads)
        .unwrap()
        .lines()
        .map(|line| {
            let (began, ended) = line.split_once(' ').unwrap();
            (began.parse().unwrap(), ended.parse().unwrap())
        })
        .collect();
    assert_eq!(spans.len(), 3, "{spans:?}");
    // Read one after the other, the last would begin after the first ended.
    let last_began = spans.iter().map(|(began, _)| *began).max().unwrap();
    let first_ended = spans.iter().map(|(_, ended)| *ended).min().unwrap();
    assert!(
        last_began < first_ended,
        "the three reads did not overlap: {spans:?}"
    );
}
