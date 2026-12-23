//! What Flottille's own git, and an agent's confined run, may write in a repository wherever it
//! is (#2234), where folders are kept read-only for the user's git settings (`docs/vault.md`, "The
//! runtime folder"), as a dotfiles manager's is: which ones is worked out again when the user adds
//! or removes a project. The remotes are throwaway repositories, the agents and the judge fake
//! ACP agents.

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
fn a_run_commits_at_once_in_a_project_added_below_a_kept_folder() {
    if skipped() {
        return;
    }
    let user = user();
    let folder = user.path("home/dots/app");
    repository(&user, &folder, None);
    added(&user, &folder);
    let mcp = agent(&user);

    let line = "git commit --quiet --allow-empty -m \"docs(app): say more\"";
    let answer = mcp.call("run", json!({"line": line}));

    assert!(
        answer.text.contains("exited with code 0"),
        "{}",
        answer.text
    );
    let last = user.git_output(&folder, &["log", "-1", "--format=%s"]);
    assert_eq!(last.trim(), "docs(app): say more");
}

#[test]
fn the_folders_that_hold_no_project_stay_read_only() {
    if skipped() {
        return;
    }
    let user = user();
    let folder = user.path("home/dots/app");
    repository(&user, &folder, None);
    added(&user, &folder);
    let mcp = agent(&user);

    let own = folder.join("own");
    let kept = [
        user.path("home/dots/versions/planted"),
        user.path("home/dots/versions/a/git-config"),
        user.path("home/gitlink/planted"),
        user.path("home/.ssh/planted"),
    ];
    let files: Vec<&Path> = std::iter::once(&own).chain(&kept).map(|f| &**f).collect();
    let said = writes(&user, &mcp, &files);

    assert!(
        said.contains(&format!("{}=written", own.display())),
        "{said}"
    );
    for file in &kept {
        refused(&said, file);
    }
}

#[test]
fn a_folder_is_kept_again_once_its_project_is_removed() {
    if skipped() {
        return;
    }
    let user = user();
    let folder = user.path("home/dots/app");
    repository(&user, &folder, None);
    added(&user, &folder);
    user.call("project.remove", json!({"name": "app"})).unwrap();
    let other = user.path("work/app");
    user.git_init(&other);
    added(&user, &other);
    let mcp = agent(&user);

    let planted = folder.join("planted");
    refused(&writes(&user, &mcp, &[&planted]), &planted);
}

#[test]
fn the_workspaces_folder_of_a_project_may_be_in_a_kept_folder() {
    if skipped() {
        return;
    }
    let user = user();
    let folder = user.path("work/app");
    repository(&user, &folder, None);
    added(&user, &folder);
    let own = user.path("home/dots/app-work");
    user.call(
        "workspaces_folder.set",
        json!({"project": "app", "own": own}),
    )
    .unwrap();

    makes_renames_and_removes(&user);
}

/// `file` was refused as read-only to the run that said `said`.
fn refused(said: &str, file: &Path) {
    let line = format!("{}=EROFS", file.display());
    assert!(said.contains(&line), "{line}: {said}");
}

/// The dotfiles are a repository of the user's, a project is elsewhere, and what a run made of
/// that project's `.git` (`turned`, given both git folders) opens nothing of theirs.
fn opens_nothing_of_the_dotfiles(turned: impl FnOnce(&Path, &Path)) {
    if skipped() {
        return;
    }
    let user = user();
    let dots = user.path("home/dots");
    user.git_init(&dots);
    let folder = user.path("work/app");
    repository(&user, &folder, None);
    added(&user, &folder);
    let mcp = agent(&user);
    let (git, theirs) = (folder.join(".git"), dots.join(".git"));
    std::fs::rename(&git, user.path("work/moved")).unwrap();
    turned(&git, &theirs);

    std::fs::create_dir_all(theirs.join("hooks")).unwrap();
    let files = [theirs.join("hooks/x"), theirs.join("config")];
    let said = writes(&user, &mcp, &[&files[0], &files[1]]);

    for file in &files {
        refused(&said, file);
    }
    assert!(!files[0].exists());
}

#[test]
fn a_git_file_that_leads_to_the_dotfiles_opens_nothing_there() {
    opens_nothing_of_the_dotfiles(|git, theirs| {
        std::fs::write(git, format!("gitdir: {}\n", theirs.display())).unwrap();
    });
}

#[test]
fn a_git_link_that_leads_to_the_dotfiles_opens_nothing_there() {
    opens_nothing_of_the_dotfiles(|git, theirs| {
        std::os::unix::fs::symlink(theirs, git).unwrap();
    });
}

/// What the fetch and the step of the workspace `login`, which could not be made, say.
fn said_of_failure(user: &User) -> [String; 2] {
    let shown = made(user);
    assert_eq!(shown["state"], "failed", "{shown}");
    let text = |said: &Value| said.as_str().unwrap_or_default().to_owned();
    [
        text(&shown["repositories"][0]["base"]["note"]),
        text(&shown["steps"][0]["failure"]["output"]),
    ]
}

#[test]
fn a_git_folder_elsewhere_in_a_kept_folder_is_said_to_be_moved() {
    if skipped() {
        return;
    }
    let user = user();
    let (folder, git) = (user.path("work/app"), user.path("home/dots/gits/app"));
    repository(&user, &folder, Some(&git));
    added(&user, &folder);

    for said in said_of_failure(&user) {
        let kept = format!("{} is kept read-only", user.path("home/dots").display());
        assert!(said.contains(&kept), "{said}");
        let leads = format!(
            "the .git of {} leads there, to {}",
            folder.display(),
            git.display()
        );
        assert!(said.contains(&leads), "{said}");
        assert!(said.contains("only if it is that project's own"), "{said}");
        // A restart keeps that folder too.
        assert!(!said.contains("restart"), "{said}");
    }
}

#[test]
fn a_project_put_in_the_files_by_hand_is_said_to_need_a_restart() {
    if skipped() {
        return;
    }
    let user = user();
    let folder = user.path("home/dots/app");
    repository(&user, &folder, None);
    // A run could write that file: it changes nothing of what is kept.
    user.write_project_file(
        "app",
        &format!(
            "folder = \"{}\"\n[[repositories]]\npath = \".\"\n",
            folder.display()
        ),
    );

    for said in said_of_failure(&user) {
        assert!(said.contains("restart the daemon"), "{said}");
        let opened = format!("if {} is where", folder.display());
        assert!(said.contains(&opened), "{said}");
        assert!(said.contains("a push over SSH is refused"), "{said}");
    }
}

#[test]
fn a_project_below_ssh_is_said_to_be_moved() {
    if skipped() {
        return;
    }
    let user = user();
    let folder = user.path("home/.ssh/app");
    repository(&user, &folder, None);
    added(&user, &folder);

    for said in said_of_failure(&user) {
        let kept = format!("{} is kept read-only", user.path("home/.ssh").display());
        assert!(said.contains(&kept), "{said}");
        assert!(said.contains("out of it"), "{said}");
        assert!(!said.contains("restart"), "{said}");
    }
}
