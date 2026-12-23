//! What Flottille's own git, and an agent's confined run, may write in a repository wherever it
//! is (#2234): below a folder kept read-only since the daemon's start for the user's git settings
//! (`docs/vault.md`, "The runtime folder"), as a dotfiles manager's is. The remotes are throwaway
//! repositories, the agents and the judge fake ACP agents.

use crate::common;

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use common::User;
use common::mcp::{Mcp, server_of};
use serde_json::{Value, json};

/// A user whose git settings are a link, in the folder `home/gitlink`, to a version a dotfiles
/// manager keeps in `home/dots`: both folders are kept read-only from the daemon's start, which
/// is now.
fn user() -> User {
    let user = User::with_fake_agent().with_allowing_judge();
    let version = user.path("home/dots/versions/a/git-config");
    std::fs::create_dir_all(version.parent().unwrap()).unwrap();
    std::fs::write(&version, "[user]\n\tname = Test\n").unwrap();
    let link = user.path("home/gitlink/config");
    std::fs::create_dir_all(link.parent().unwrap()).unwrap();
    std::os::unix::fs::symlink(&version, &link).unwrap();
    let user = user.with_env("GIT_CONFIG_GLOBAL", link.to_str().unwrap());
    user.call("project.list", json!({})).unwrap();
    user
}

/// Whether there is nothing to test: no private mount namespace, so nothing kept read-only.
fn skipped() -> bool {
    let skipped = !common::user_namespaces();
    if skipped {
        eprintln!("skipped: this kernel refuses user namespaces to this user");
    }
    skipped
}

/// A repository at `folder` with a commit its remote has too, its `.git` at `git` when given.
fn repository(user: &User, folder: &Path, git: Option<&Path>) {
    std::fs::create_dir_all(folder).unwrap();
    let mut init = vec!["init", "--quiet", "--initial-branch=main"];
    if let Some(git) = git {
        std::fs::create_dir_all(git.parent().unwrap()).unwrap();
        init.extend(["--separate-git-dir", git.to_str().unwrap()]);
    }
    user.git(folder, &init);
    std::fs::write(folder.join("README.md"), "app\n").unwrap();
    user.git(folder, &["add", "README.md"]);
    user.git(folder, &["commit", "--quiet", "-m", "start"]);
    let remote = user.path("remotes/app.git");
    let remote = remote.to_str().unwrap();
    user.git(&user.path(""), &["init", "--quiet", "--bare", remote]);
    user.git(folder, &["remote", "add", "origin", remote]);
    user.git(folder, &["push", "--quiet", "origin", "main"]);
}

/// The project `app` at `folder`, added now.
fn added(user: &User, folder: &Path) {
    user.call("project.add", json!({"folder": folder, "name": "app"}))
        .unwrap();
}

/// The workspace `login` of `app`, once its steps are done or one failed.
fn made(user: &User) -> Value {
    let asked = json!({"project": "app", "name": "login"});
    user.call("workspace.create", asked.clone()).unwrap();
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        let shown = user.call("workspace.show", asked.clone()).unwrap();
        if shown["state"] != "preparing" {
            return shown;
        }
        assert!(Instant::now() < deadline, "{shown}");
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// The workspace `login` is made, its branch renamed, and it is removed.
fn makes_renames_and_removes(user: &User) {
    let shown = made(user);
    assert_eq!(shown["state"], "ready", "{shown}");
    let fetch = &shown["repositories"][0]["base"]["fetch"];
    assert_eq!(fetch["outcome"], "fetched", "{shown}");
    let folder = PathBuf::from(shown["folder"].as_str().unwrap());
    let asked = json!({"project": "app", "name": "login", "branch": "fix/login"});
    let renamed = user.call("workspace.rename_branch", asked).unwrap();
    assert_eq!(renamed["branch"], "fix/login", "{renamed}");
    assert_eq!(
        user.git_output(&folder, &["symbolic-ref", "--short", "HEAD"])
            .trim(),
        "fix/login"
    );
    user.call(
        "workspace.remove",
        json!({"project": "app", "name": "login"}),
    )
    .unwrap();
    assert!(!folder.exists(), "{}", folder.display());
}

/// The session of a new root agent of `app`, in its folder.
fn agent(user: &User) -> Mcp {
    let opened = user.received_requests("session/new").len();
    user.call(
        "agent.run",
        json!({"project": "app", "message": "do the work, then stop"}),
    )
    .unwrap();
    let (url, authorization) = server_of(user, opened);
    Mcp::initialize(&url, &authorization)
}

/// What a run of the agent's that writes `x` in each of `files` says: `<file>=written`, or the
/// error's name.
fn writes(user: &User, mcp: &Mcp, files: &[&Path]) -> String {
    let script = user.path("writes.py");
    std::fs::write(
        &script,
        format!(
            "import errno\n\
             for file in {files:?}:\n\
             \x20   try:\n\
             \x20       open(file, 'a').write('x')\n\
             \x20       print(file + '=written')\n\
             \x20   except OSError as e:\n\
             \x20       print(file + '=' + errno.errorcode[e.errno])\n"
        ),
    )
    .unwrap();
    let line = format!("python3 {}", script.display());
    let answer = mcp.call("run", json!({"line": line}));
    assert!(!answer.error, "{}", answer.text);
    answer.text
}

#[test]
fn a_project_added_after_the_start_in_a_kept_folder_has_its_workspaces() {
    if skipped() {
        return;
    }
    let user = user();
    let folder = user.path("home/dots/app");
    repository(&user, &folder, None);
    added(&user, &folder);

    makes_renames_and_removes(&user);
}

#[test]
fn a_project_under_the_folder_of_the_git_settings_has_its_workspaces() {
    if skipped() {
        return;
    }
    let user = user();
    let folder = user.path("home/gitlink/app");
    repository(&user, &folder, None);
    added(&user, &folder);

    makes_renames_and_removes(&user);
}

#[test]
fn a_repository_whose_git_folder_is_elsewhere_has_its_workspaces() {
    if skipped() {
        return;
    }
    let user = user();
    let folder = user.path("work/app");
    repository(&user, &folder, Some(&user.path("home/dots/gits/app")));
    added(&user, &folder);

    makes_renames_and_removes(&user);
}

#[test]
fn the_workspaces_of_a_project_may_be_in_a_kept_folder() {
    if skipped() {
        return;
    }
    let user = user();
    let folder = user.path("home/dots/app");
    repository(&user, &folder, None);
    user.write_project_file(
        "app",
        &format!(
            "folder = \"{}\"\nworkspaces_root = \"{}\"\n[[repositories]]\npath = \".\"\n",
            folder.display(),
            user.path("home/dots/app-work").display()
        ),
    );

    makes_renames_and_removes(&user);
}

#[test]
fn a_run_writes_in_its_project_and_nowhere_else_in_the_kept_folder() {
    if skipped() {
        return;
    }
    let user = user();
    let folder = user.path("home/dots/app");
    repository(&user, &folder, None);
    added(&user, &folder);
    let mcp = agent(&user);

    let (own, git) = (folder.join("own"), folder.join(".git/own"));
    let (beside, version) = (
        user.path("home/dots/beside"),
        user.path("home/dots/versions/a/git-config"),
    );
    let link = user.path("home/gitlink/planted");
    let said = writes(&user, &mcp, &[&own, &git, &beside, &version, &link]);

    for file in [&own, &git] {
        assert!(
            said.contains(&format!("{}=written", file.display())),
            "{said}"
        );
    }
    for file in [&beside, &version, &link] {
        assert!(
            said.contains(&format!("{}=EROFS", file.display())),
            "{said}"
        );
    }
}

#[test]
fn the_git_settings_a_project_holds_stay_read_only() {
    if skipped() {
        return;
    }
    let user = user();
    // The version in use is itself in a repository added as a project.
    let folder = user.path("home/dots/versions");
    repository(&user, &folder, None);
    added(&user, &folder);
    let mcp = agent(&user);

    let (own, settings) = (folder.join("own"), folder.join("a/git-config"));
    let said = writes(&user, &mcp, &[&own, &settings]);

    assert!(
        said.contains(&format!("{}=written", own.display())),
        "{said}"
    );
    assert!(
        said.contains(&format!("{}=EROFS", settings.display())),
        "{said}"
    );
}

#[test]
fn a_git_file_a_run_wrote_opens_no_folder_that_is_not_a_repository() {
    if skipped() {
        return;
    }
    let user = user();
    let folder = user.path("work/app");
    repository(&user, &folder, None);
    added(&user, &folder);
    let mcp = agent(&user);
    // What a run may write in its project: a `.git` that leads to the versions of the settings.
    std::fs::rename(folder.join(".git"), user.path("work/moved")).unwrap();
    let versions = user.path("home/dots/versions");
    std::fs::write(
        folder.join(".git"),
        format!("gitdir: {}\n", versions.display()),
    )
    .unwrap();

    let planted = versions.join("planted");
    let said = writes(&user, &mcp, &[&planted]);

    assert!(
        said.contains(&format!("{}=EROFS", planted.display())),
        "{said}"
    );
}

#[test]
fn a_folder_that_stays_read_only_is_named_with_what_to_do() {
    if skipped() {
        return;
    }
    let user = user();
    // `ssh` reads `~/.ssh`, which no project opens.
    let folder = user.path("home/.ssh/app");
    repository(&user, &folder, None);
    added(&user, &folder);

    let shown = made(&user);

    assert_eq!(shown["state"], "failed", "{shown}");
    let ssh = user.path("home/.ssh");
    let named = format!("{} is kept read-only", ssh.display());
    let fetch = &shown["repositories"][0]["base"]["note"];
    let step = &shown["steps"][0]["failure"]["output"];
    for said in [fetch, step] {
        let said = said.as_str().unwrap();
        assert!(said.contains(&named), "{said}");
        assert!(said.contains("move the repository out of it"), "{said}");
    }
}
