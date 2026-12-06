//! The scenarios of the message checks (`docs/projects.md`, "Message checks"): the command lines
//! the user declares on a project, run on an agent's commit message before the commit, on a pull
//! request's title before it is opened and on a squash message before the merge; and the squash
//! message `forge merge` gives the forge. The checks are scripts of the test, never of the
//! repository; the agent is the fake ACP agent, the forges the fake `gh` and `bkt`, in throwaway
//! repositories and temporary XDG folders.

use crate::common;

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use common::User;
use common::mcp::{Answer, Mcp, server_of};
use flottille_core::store::Store;
use serde_json::{Value, json};

/// A check that refuses a message holding the word `bad`, saying its first line, and writes
/// every message it is given to `seen`.
const REFUSES_BAD: &str = "#!/bin/sh\ncat \"$1\" >> \"$(dirname \"$0\")/seen\"\n\
    if grep -q bad \"$1\"; then echo \"the message says bad: $(head -n 1 \"$1\")\"; exit 1; fi\n\
    echo fine\n";

/// A check that passes every message, and says it ran in `passed`.
const PASSES: &str = "#!/bin/sh\necho ran >> \"$(dirname \"$0\")/passed\"\n";

/// A project `app` over a throwaway repository pushed to a throwaway remote, `prepare` given its
/// folder before the workspace `login` is made (offline: nothing is fetched). The folder.
fn prepared(user: &User, prepare: impl FnOnce(&Path)) -> PathBuf {
    prepared_on(user, prepare, json!({}))
}

/// `prepared`, the workspace made with the parameters `more` too (a branch to resume).
fn prepared_on(user: &User, prepare: impl FnOnce(&Path), more: Value) -> PathBuf {
    let folder = user.path("work/app");
    user.git_init(&folder);
    std::fs::write(folder.join("README.md"), "app\n").unwrap();
    user.git(&folder, &["add", "."]);
    user.git(&folder, &["commit", "--quiet", "-m", "start"]);
    let remote = user.path("remotes/app.git");
    user.git(
        &user.path(""),
        &["init", "--quiet", "--bare", remote.to_str().unwrap()],
    );
    user.git(
        &folder,
        &["remote", "add", "origin", remote.to_str().unwrap()],
    );
    user.git(&folder, &["push", "--quiet", "origin", "main"]);
    prepare(&folder);
    user.call("project.add", json!({"folder": folder, "name": "app"}))
        .unwrap();
    let mut asked = json!({"project": "app", "name": "login", "offline": true});
    asked
        .as_object_mut()
        .unwrap()
        .extend(more.as_object().unwrap().clone());
    let workspace = user.call("workspace.create", asked).unwrap();
    assert_eq!(workspace["state"], "ready", "{workspace}");
    folder
}

/// The workspace's checkout.
fn worktree(user: &User) -> PathBuf {
    user.path("data/flottille/workspaces/app/login")
}

/// A check script of the test, outside every repository: its path.
fn script(user: &User, name: &str, text: &str) -> PathBuf {
    let path = user.path(&format!("checks/{name}"));
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, text).unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    path
}

/// Declares the project's message checks, as the project's Settings does.
fn declare(user: &User, checks: &[String]) {
    user.call(
        "project.set_message_checks",
        json!({"name": "app", "checks": checks}),
    )
    .unwrap();
}

/// The check refusing `bad`, then the passing one: their lines.
fn two_checks(user: &User) -> (String, String) {
    let refusing = script(user, "refuses-bad.sh", REFUSES_BAD);
    let passing = script(user, "passes.sh", PASSES);
    (
        format!("{} {{message}}", passing.display()),
        format!("{} {{message}}", refusing.display()),
    )
}

/// What the check refusing `bad` was given, every message in turn.
fn seen(user: &User) -> String {
    std::fs::read_to_string(user.path("checks/seen")).unwrap_or_default()
}

/// A root agent started in `login`.
fn agent(user: &User) -> Mcp {
    let opened = user.received_requests("session/new").len();
    user.call(
        "agent.run",
        json!({"project": "app", "workspace": "login", "message": "hello"}),
    )
    .unwrap();
    let (url, authorization) = server_of(user, opened);
    Mcp::initialize(&url, &authorization)
}

fn eventually(what: &str, check: impl Fn() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(15);
    while !check() {
        assert!(Instant::now() < deadline, "{what} never happened");
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// The number of a request a held call's answer names.
fn held(answer: &Answer) -> u64 {
    assert!(!answer.error, "{}", answer.text);
    answer
        .text
        .strip_prefix("Waiting for the user's approval, request #")
        .and_then(|rest| rest.split_once('.'))
        .map(|(number, _)| number.parse().unwrap())
        .unwrap_or_else(|| panic!("not held: {}", answer.text))
}

/// A call the gate holds, allowed by the user: the answer the agent is handed for it, an error
/// when it was not done.
fn allowed(user: &User, answer: Answer) -> Answer {
    let number = held(&answer);
    user.call("approval.approve", json!({"number": number}))
        .unwrap();
    let store = || Store::open_read_only(&user.path("state/flottille/flottille.db")).unwrap();
    let id = format!("approval-{number}");
    eventually("the answer", || store().delivery(&id).unwrap().is_some());
    let text = store().delivery(&id).unwrap().unwrap().body;
    Answer {
        error: !text.contains("and Flottille has now done it"),
        text,
    }
}

/// A line the agent runs in the workspace: harmless ones answer at once, the others are allowed
/// by the user.
fn line(user: &User, mcp: &Mcp, line: &str) -> Answer {
    let answer = mcp.call("run", json!({"line": line, "timeout": 30}));
    if answer.text.starts_with("Waiting for the user's approval") {
        allowed(user, answer)
    } else {
        answer
    }
}

/// A file changed and staged in the workspace, ready to commit.
fn staged(user: &User, mcp: &Mcp) {
    let written = mcp.call(
        "fs_write",
        json!({"path": "change.txt", "content": "change\n"}),
    );
    assert!(!written.error, "{}", written.text);
    let added = line(user, mcp, "git add change.txt");
    assert!(added.text.contains("exited with code 0"), "{}", added.text);
}

/// The subjects of the workspace's branch, newest first.
fn subjects(user: &User) -> String {
    user.git_output(&worktree(user), &["log", "--format=%s"])
}

#[test]
fn a_commit_whose_message_a_check_refuses_is_not_made() {
    let user = User::with_fake_agent();
    prepared(&user, |_| {});
    let (passing, refusing) = two_checks(&user);
    declare(&user, &[passing, refusing]);
    let mcp = agent(&user);
    staged(&user, &mcp);

    let answer = line(&user, &mcp, "git commit -m 'bad change'");

    assert!(answer.error, "{}", answer.text);
    assert!(
        answer.text.contains("nothing was committed"),
        "{}",
        answer.text
    );
    assert!(
        !subjects(&user).contains("bad change"),
        "{}",
        subjects(&user)
    );
    assert_eq!(seen(&user), "bad change\n");
}

#[test]
fn the_agent_is_told_which_check_failed_and_why() {
    let user = User::with_fake_agent();
    prepared(&user, |_| {});
    let (passing, refusing) = two_checks(&user);
    declare(&user, &[passing.clone(), refusing.clone()]);
    let mcp = agent(&user);
    staged(&user, &mcp);

    let answer = line(&user, &mcp, "git commit -m 'bad change' -m 'its body'");

    assert!(answer.error, "{}", answer.text);
    assert!(answer.text.contains(&refusing), "{}", answer.text);
    assert!(!answer.text.contains(&passing), "{}", answer.text);
    assert!(
        answer.text.contains("exited with code 1"),
        "{}",
        answer.text
    );
    assert!(
        answer.text.contains("the message says bad: bad change"),
        "{}",
        answer.text
    );
    // Both messages of `-m`, a paragraph each, as git writes them.
    assert_eq!(seen(&user), "bad change\n\nits body\n");
}

#[test]
fn a_commit_passes_when_every_check_passes() {
    let user = User::with_fake_agent();
    prepared(&user, |_| {});
    let (passing, refusing) = two_checks(&user);
    declare(&user, &[passing, refusing]);
    let mcp = agent(&user);
    staged(&user, &mcp);
    std::fs::write(worktree(&user).join("message.txt"), "fix: a good change\n").unwrap();

    let answer = line(&user, &mcp, "git commit -F message.txt");

    assert!(!answer.error, "{}", answer.text);
    assert!(
        answer.text.contains("exited with code 0"),
        "{}",
        answer.text
    );
    assert!(
        subjects(&user).starts_with("fix: a good change"),
        "{}",
        subjects(&user)
    );
    assert_eq!(seen(&user), "fix: a good change\n");
    assert_eq!(
        std::fs::read_to_string(user.path("checks/passed")).unwrap(),
        "ran\n"
    );
}

#[test]
fn a_check_that_cannot_run_refuses_the_commit() {
    let user = User::with_fake_agent();
    prepared(&user, |_| {});
    let missing = user.path("checks/missing-linter");
    declare(&user, &[format!("{} {{message}}", missing.display())]);
    let mcp = agent(&user);
    staged(&user, &mcp);

    let answer = line(&user, &mcp, "git commit -m 'fix: a good change'");

    assert!(answer.error, "{}", answer.text);
    assert!(answer.text.contains("could not run"), "{}", answer.text);
    assert!(
        answer.text.contains("nothing was committed"),
        "{}",
        answer.text
    );
    assert!(
        !subjects(&user).contains("good change"),
        "{}",
        subjects(&user)
    );
}

#[test]
fn a_commit_whose_message_cannot_be_known_is_refused_when_checks_are_declared() {
    let user = User::with_fake_agent();
    prepared(&user, |_| {});
    let (passing, refusing) = two_checks(&user);
    declare(&user, &[passing, refusing]);
    let mcp = agent(&user);
    staged(&user, &mcp);

    // An editor would write it, after the checks.
    let answer = line(&user, &mcp, "git commit");

    assert!(answer.error, "{}", answer.text);
    assert!(answer.text.contains("-m"), "{}", answer.text);
    assert!(
        answer.text.contains("nothing was committed"),
        "{}",
        answer.text
    );
    assert_eq!(subjects(&user).lines().count(), 1, "{}", subjects(&user));
    assert_eq!(seen(&user), "");
}

#[test]
fn no_check_declared_changes_nothing() {
    let user = User::with_fake_agent();
    prepared(&user, |_| {});
    let mcp = agent(&user);
    staged(&user, &mcp);

    let answer = line(&user, &mcp, "git commit -m 'bad change'");

    assert!(!answer.error, "{}", answer.text);
    assert!(
        answer.text.contains("exited with code 0"),
        "{}",
        answer.text
    );
    assert!(
        subjects(&user).starts_with("bad change"),
        "{}",
        subjects(&user)
    );
    let shown = user.call("project.show", json!({"name": "app"})).unwrap();
    assert!(shown.get("message_checks").is_none(), "{shown}");
}

#[test]
fn the_checks_come_from_the_project_not_the_repository() {
    let user = User::with_fake_agent();
    // The repository's own commit-msg hook, which the agent could write.
    prepared(&user, |folder| {
        let hooks = folder.join(".githooks");
        std::fs::create_dir_all(&hooks).unwrap();
        let hook = hooks.join("commit-msg");
        std::fs::write(
            &hook,
            format!(
                "#!/bin/sh\necho hook >> '{}'\n",
                user.path("marks").display()
            ),
        )
        .unwrap();
        std::fs::set_permissions(&hook, std::fs::Permissions::from_mode(0o755)).unwrap();
        user.git(folder, &["add", ".githooks"]);
        user.git(folder, &["commit", "--quiet", "-m", "hooks"]);
        user.git(folder, &["push", "--quiet", "origin", "main"]);
        user.git(folder, &["config", "core.hooksPath", ".githooks"]);
    });
    let (passing, refusing) = two_checks(&user);
    declare(&user, &[passing, refusing]);
    let shown = user.call("project.show", json!({"name": "app"})).unwrap();
    assert_eq!(
        shown["message_checks"].as_array().unwrap().len(),
        2,
        "{shown}"
    );
    let mcp = agent(&user);
    staged(&user, &mcp);

    let answer = line(&user, &mcp, "git commit -m 'fix: a good change'");

    assert!(!answer.error, "{}", answer.text);
    assert!(
        subjects(&user).starts_with("fix: a good change"),
        "{}",
        subjects(&user)
    );
    assert_eq!(seen(&user), "fix: a good change\n");
    assert!(
        !user.path("marks").exists(),
        "{}",
        std::fs::read_to_string(user.path("marks")).unwrap_or_default()
    );
    // An agent's settings change never reaches them.
    let tried = mcp.call(
        "project",
        json!({"action": "set_settings", "message_checks": []}),
    );
    assert!(tried.error, "{}", tried.text);
    let shown = user.call("project.show", json!({"name": "app"})).unwrap();
    assert_eq!(
        shown["message_checks"].as_array().unwrap().len(),
        2,
        "{shown}"
    );
}

// The other ways to commit: the user's alias, a merge, a tree commit, a revert.

#[test]
fn a_commit_made_through_the_users_alias_is_checked() {
    let user = User::with_fake_agent();
    prepared(&user, |folder| {
        user.git(folder, &["config", "alias.ci", "commit"])
    });
    let (passing, refusing) = two_checks(&user);
    declare(&user, &[passing, refusing]);
    let mcp = agent(&user);
    staged(&user, &mcp);

    let answer = line(&user, &mcp, "git ci -m 'bad change'");

    assert!(answer.error, "{}", answer.text);
    assert!(
        answer.text.contains("nothing was committed"),
        "{}",
        answer.text
    );
    assert_eq!(seen(&user), "bad change\n");
    assert_eq!(subjects(&user).lines().count(), 1, "{}", subjects(&user));
}

/// A branch `other` with a commit of its own, beside the workspace's branch.
fn other_branch(user: &User) {
    let worktree = worktree(user);
    let branch = user.git_output(&worktree, &["rev-parse", "--abbrev-ref", "HEAD"]);
    user.git(&worktree, &["checkout", "--quiet", "-b", "other"]);
    std::fs::write(worktree.join("other.txt"), "other\n").unwrap();
    user.git(&worktree, &["add", "other.txt"]);
    user.git(&worktree, &["commit", "--quiet", "-m", "other"]);
    user.git(&worktree, &["checkout", "--quiet", branch.trim()]);
}

#[test]
fn a_merge_message_is_checked_before_the_merge() {
    let user = User::with_fake_agent();
    prepared(&user, |_| {});
    other_branch(&user);
    let (passing, refusing) = two_checks(&user);
    declare(&user, &[passing, refusing]);
    let mcp = agent(&user);

    let answer = line(&user, &mcp, "git merge --no-ff -m 'bad merge' other");
    assert!(answer.error, "{}", answer.text);
    assert!(
        answer.text.contains("nothing was committed"),
        "{}",
        answer.text
    );
    assert!(
        !subjects(&user).contains("bad merge"),
        "{}",
        subjects(&user)
    );
    // Git would write its message itself.
    let answer = line(&user, &mcp, "git merge --no-ff other");
    assert!(answer.error, "{}", answer.text);
    assert!(answer.text.contains("-m"), "{}", answer.text);

    let answer = line(&user, &mcp, "git merge --no-ff -m 'fix: merge other' other");
    assert!(!answer.error, "{}", answer.text);
    assert!(
        subjects(&user).starts_with("fix: merge other"),
        "{}",
        subjects(&user)
    );
    assert_eq!(seen(&user), "bad merge\nfix: merge other\n");
}

#[test]
fn a_tree_commit_message_is_checked() {
    let user = User::with_fake_agent();
    prepared(&user, |_| {});
    let (passing, refusing) = two_checks(&user);
    declare(&user, &[passing, refusing]);
    let mcp = agent(&user);

    let answer = line(
        &user,
        &mcp,
        "git commit-tree -m 'bad tree' -p HEAD HEAD^{tree}",
    );

    assert!(answer.error, "{}", answer.text);
    assert!(
        answer.text.contains("nothing was committed"),
        "{}",
        answer.text
    );
    assert_eq!(seen(&user), "bad tree\n");
}

#[test]
fn a_revert_is_refused_while_checks_are_declared() {
    let user = User::with_fake_agent();
    prepared(&user, |_| {});
    let (passing, refusing) = two_checks(&user);
    declare(&user, &[passing, refusing]);
    let mcp = agent(&user);
    staged(&user, &mcp);
    let answer = line(&user, &mcp, "git commit -m 'fix: a good change'");
    assert!(!answer.error, "{}", answer.text);

    // Git writes `Revert "…"`, which no check reads first.
    let answer = line(&user, &mcp, "git revert --no-edit HEAD");

    assert!(answer.error, "{}", answer.text);
    assert!(answer.text.contains("--no-commit"), "{}", answer.text);
    assert!(answer.text.contains("git commit -m"), "{}", answer.text);
    assert!(
        subjects(&user).starts_with("fix: a good change"),
        "{}",
        subjects(&user)
    );
}

#[test]
fn a_commit_made_through_gits_autocorrect_is_checked() {
    let user = User::with_fake_agent();
    prepared(&user, |_| {});
    let (passing, refusing) = two_checks(&user);
    declare(&user, &[passing, refusing]);
    let mcp = agent(&user);
    staged(&user, &mcp);

    // `comit` is no command and no alias: git would run `commit` in its place.
    let answer = line(
        &user,
        &mcp,
        "git -c help.autocorrect=immediate comit -m 'bad change'",
    );

    assert!(answer.error, "{}", answer.text);
    assert!(answer.text.contains("comit"), "{}", answer.text);
    assert!(
        answer.text.contains("nothing was committed"),
        "{}",
        answer.text
    );
    assert_eq!(subjects(&user).lines().count(), 1, "{}", subjects(&user));
}

// The checks of a push: each commit it sends, however it was made.

/// The workspace's branch.
fn branch(user: &User) -> String {
    user.git_output(&worktree(user), &["rev-parse", "--abbrev-ref", "HEAD"])
        .trim()
        .to_owned()
}

/// The commit the remote's `branch` is at: `None` when the remote has no such branch.
fn remote_head(user: &User, branch: &str) -> Option<String> {
    let listed = user.git_output(
        &user.path("remotes/app.git"),
        &[
            "for-each-ref",
            "--format=%(objectname)",
            &format!("refs/heads/{branch}"),
        ],
    );
    let listed = listed.trim();
    (!listed.is_empty()).then(|| listed.to_owned())
}

/// The commit the workspace is at.
fn head(user: &User) -> String {
    user.git_output(&worktree(user), &["rev-parse", "HEAD"])
        .trim()
        .to_owned()
}

/// A commit made in the workspace outside of the agent's calls, as another command would make
/// it: its sha.
fn committed_outside(user: &User, file: &str, message: &str) -> String {
    let worktree = worktree(user);
    std::fs::write(worktree.join(file), format!("{file}\n")).unwrap();
    user.git(&worktree, &["add", file]);
    user.git(&worktree, &["commit", "--quiet", "-m", message]);
    head(user)
}

/// The short sha of a commit, as a refusal names it.
fn short(user: &User, sha: &str) -> String {
    user.git_output(&worktree(user), &["rev-parse", "--short", sha])
        .trim()
        .to_owned()
}

#[test]
fn a_push_with_a_commit_that_fails_the_check_is_refused_naming_it() {
    let user = User::with_fake_agent();
    prepared(&user, |_| {});
    let (passing, refusing) = two_checks(&user);
    declare(&user, &[passing, refusing]);
    let mcp = agent(&user);
    committed_outside(&user, "good.txt", "fix: a good change");
    let bad = committed_outside(&user, "bad.txt", "bad change");

    // A new branch: every commit no remote branch has is sent.
    let answer = line(&user, &mcp, "git push origin HEAD");

    assert!(answer.error, "{}", answer.text);
    assert!(answer.text.contains(&short(&user, &bad)), "{}", answer.text);
    assert!(answer.text.contains("bad change"), "{}", answer.text);
    assert!(
        answer.text.contains("the message says bad"),
        "{}",
        answer.text
    );
    assert!(
        answer.text.contains("nothing was pushed"),
        "{}",
        answer.text
    );
    assert_eq!(remote_head(&user, &branch(&user)), None);
    assert_eq!(seen(&user), "fix: a good change\nbad change\n");
}

#[test]
fn a_push_to_an_existing_branch_checks_only_the_commits_it_sends() {
    let user = User::with_fake_agent();
    prepared(&user, |_| {});
    // Already on the remote before the checks were declared.
    committed_outside(&user, "old.txt", "bad but old");
    user.git(&worktree(&user), &["push", "--quiet", "origin", "HEAD"]);
    let (passing, refusing) = two_checks(&user);
    declare(&user, &[passing, refusing]);
    let mcp = agent(&user);
    committed_outside(&user, "new.txt", "fix: a new change");

    let answer = line(&user, &mcp, "git push origin HEAD");

    assert!(!answer.error, "{}", answer.text);
    assert_eq!(remote_head(&user, &branch(&user)), Some(head(&user)));
    assert_eq!(seen(&user), "fix: a new change\n");
}

#[test]
fn a_force_push_checks_the_commits_it_sends() {
    let user = User::with_fake_agent();
    prepared(&user, |_| {});
    let pushed = committed_outside(&user, "a.txt", "fix: a good change");
    user.git(&worktree(&user), &["push", "--quiet", "origin", "HEAD"]);
    let (passing, refusing) = two_checks(&user);
    declare(&user, &[passing, refusing]);
    let mcp = agent(&user);
    user.git(
        &worktree(&user),
        &["commit", "--quiet", "--amend", "-m", "bad amend"],
    );

    let answer = line(&user, &mcp, "git push --force origin HEAD");

    assert!(answer.error, "{}", answer.text);
    assert!(answer.text.contains("bad amend"), "{}", answer.text);
    assert_eq!(remote_head(&user, &branch(&user)), Some(pushed));
}

#[test]
fn a_push_of_a_cherry_picked_commit_is_checked() {
    let user = User::with_fake_agent();
    prepared(&user, |_| {});
    let worktree = worktree(&user);
    let branch = branch(&user);
    user.git(&worktree, &["checkout", "--quiet", "-b", "other"]);
    let picked = committed_outside(&user, "other.txt", "bad pick");
    user.git(&worktree, &["checkout", "--quiet", &branch]);
    let (passing, refusing) = two_checks(&user);
    declare(&user, &[passing, refusing]);
    let mcp = agent(&user);

    // Git takes the message of the commit it picks: no check reads it at commit time.
    let answer = line(&user, &mcp, &format!("git cherry-pick {picked}"));
    assert!(!answer.error, "{}", answer.text);
    assert!(
        subjects(&user).starts_with("bad pick"),
        "{}",
        subjects(&user)
    );

    let answer = line(&user, &mcp, "git push origin HEAD");

    assert!(answer.error, "{}", answer.text);
    assert!(answer.text.contains("bad pick"), "{}", answer.text);
    assert!(
        answer.text.contains("nothing was pushed"),
        "{}",
        answer.text
    );
    assert_eq!(remote_head(&user, &branch), None);
}

#[test]
fn a_push_of_a_raw_commit_object_is_checked() {
    let user = User::with_fake_agent();
    prepared(&user, |_| {});
    let (passing, refusing) = two_checks(&user);
    declare(&user, &[passing, refusing]);
    let mcp = agent(&user);
    let worktree = worktree(&user);
    let tree = user.git_output(&worktree, &["rev-parse", "HEAD^{tree}"]);
    let object = format!(
        "tree {}\nparent {}\nauthor A <a@example.com> 1 +0000\ncommitter A <a@example.com> 1 \
         +0000\n\nbad raw commit\n",
        tree.trim(),
        head(&user)
    );
    let written = mcp.call("fs_write", json!({"path": "object.txt", "content": object}));
    assert!(!written.error, "{}", written.text);
    let sha = user.git_output(&worktree, &["hash-object", "-t", "commit", "object.txt"]);
    let sha = sha.trim();

    // Written as an object, then moved onto the branch: no commit command made it.
    let answer = line(&user, &mcp, "git hash-object -t commit -w object.txt");
    assert!(!answer.error, "{}", answer.text);
    let answer = line(&user, &mcp, &format!("git merge --ff-only {sha}"));
    assert!(!answer.error, "{}", answer.text);
    assert_eq!(head(&user), sha);

    let answer = line(&user, &mcp, "git push origin HEAD");

    assert!(answer.error, "{}", answer.text);
    assert!(answer.text.contains("bad raw commit"), "{}", answer.text);
    assert_eq!(remote_head(&user, &branch(&user)), None);
}

#[test]
fn a_push_whose_commits_pass_goes_through() {
    let user = User::with_fake_agent();
    prepared(&user, |_| {});
    let (passing, refusing) = two_checks(&user);
    declare(&user, &[passing, refusing]);
    let mcp = agent(&user);
    staged(&user, &mcp);
    let answer = line(&user, &mcp, "git commit -m 'fix: a good change'");
    assert!(!answer.error, "{}", answer.text);

    let answer = line(&user, &mcp, "git push origin HEAD");

    assert!(!answer.error, "{}", answer.text);
    assert!(
        answer.text.contains("exited with code 0"),
        "{}",
        answer.text
    );
    assert_eq!(remote_head(&user, &branch(&user)), Some(head(&user)));
    // Once before the commit, once before the push.
    assert_eq!(seen(&user), "fix: a good change\nfix: a good change\n");
}

#[test]
fn a_push_without_declared_checks_is_unchanged() {
    let user = User::with_fake_agent();
    prepared(&user, |_| {});
    let mcp = agent(&user);
    committed_outside(&user, "bad.txt", "bad change");

    let answer = line(&user, &mcp, "git push origin HEAD");

    assert!(!answer.error, "{}", answer.text);
    assert_eq!(remote_head(&user, &branch(&user)), Some(head(&user)));
    assert_eq!(seen(&user), "");
}

/// The remote's folder, as its URL.
fn remote(user: &User) -> String {
    user.path("remotes/app.git").to_str().unwrap().to_owned()
}

/// The keys that rewrite the remote for reads to the workspace itself, which has every commit,
/// and for pushes to the remote.
fn rewrites(user: &User) -> [String; 2] {
    [
        format!("url.{}.insteadOf", worktree(user).display()),
        format!("url.{}.pushInsteadOf", remote(user)),
    ]
}

#[test]
fn a_push_to_a_remote_rewritten_for_reads_on_the_line_is_refused() {
    let user = User::with_fake_agent();
    prepared(&user, |_| {});
    let (passing, refusing) = two_checks(&user);
    declare(&user, &[passing, refusing]);
    let mcp = agent(&user);
    committed_outside(&user, "bad.txt", "bad change");
    let [reads, pushes] = rewrites(&user);
    let remote = remote(&user);

    let answer = line(
        &user,
        &mcp,
        &format!("git -c {reads}={remote} -c {pushes}={remote} push origin HEAD"),
    );

    assert!(answer.error, "{}", answer.text);
    assert!(answer.text.contains("rewritten"), "{}", answer.text);
    assert_eq!(remote_head(&user, &branch(&user)), None);
    assert_eq!(seen(&user), "");
}

#[test]
fn a_push_to_a_remote_rewritten_for_reads_in_the_repository_is_refused() {
    let user = User::with_fake_agent();
    prepared(&user, |folder| {
        for key in rewrites(&user) {
            user.git(folder, &["config", &key, &remote(&user)]);
        }
    });
    let (passing, refusing) = two_checks(&user);
    declare(&user, &[passing, refusing]);
    let mcp = agent(&user);
    committed_outside(&user, "bad.txt", "bad change");

    let answer = line(&user, &mcp, "git push origin HEAD");

    assert!(answer.error, "{}", answer.text);
    assert!(answer.text.contains("rewritten"), "{}", answer.text);
    assert_eq!(remote_head(&user, &branch(&user)), None);
    assert_eq!(seen(&user), "");
}

#[test]
fn a_push_with_a_valued_option_without_its_value_is_refused() {
    // Given `--dry-run` as its value, the option would turn the dry run into the real push.
    for ending in ["--repo", "-o"] {
        let user = User::with_fake_agent();
        prepared(&user, |_| {});
        let (passing, refusing) = two_checks(&user);
        declare(&user, &[passing, refusing]);
        let mcp = agent(&user);
        committed_outside(&user, "bad.txt", "bad change");

        let answer = line(&user, &mcp, &format!("git push origin HEAD {ending}"));

        assert!(answer.error, "{ending}: {}", answer.text);
        assert!(
            answer.text.contains("nothing was pushed"),
            "{ending}: {}",
            answer.text
        );
        assert_eq!(remote_head(&user, &branch(&user)), None, "{ending}");
    }
}

#[test]
fn a_push_whose_dry_run_fails_for_one_of_its_urls_is_refused() {
    let user = User::with_fake_agent();
    let gone = user.path("remotes/gone.git");
    prepared(&user, |folder| {
        for url in [remote(&user), gone.to_str().unwrap().to_owned()] {
            user.git(
                folder,
                &["remote", "set-url", "--add", "--push", "origin", &url],
            );
        }
    });
    let (passing, refusing) = two_checks(&user);
    declare(&user, &[passing, refusing]);
    let mcp = agent(&user);
    // Unread for the URL that did not answer, it may answer at the real push.
    committed_outside(&user, "good.txt", "fix: a good change");

    let answer = line(&user, &mcp, "git push origin HEAD");

    assert!(answer.error, "{}", answer.text);
    assert!(
        answer.text.contains("nothing was pushed"),
        "{}",
        answer.text
    );
    assert_eq!(remote_head(&user, &branch(&user)), None);
}

#[test]
fn a_push_dry_run_cannot_read_the_user_s_runtime_folder() {
    if common::landlock_abi() < 2 {
        eprintln!(
            "skipped: this kernel's Landlock (ABI {}) is not used",
            common::landlock_abi()
        );
        return;
    }
    let user = User::with_fake_agent();
    let kept = user.path("runtime/app.git");
    prepared(&user, |folder| {
        user.git(
            &user.path(""),
            &["init", "--quiet", "--bare", kept.to_str().unwrap()],
        );
        user.git(
            folder,
            &[
                "remote",
                "set-url",
                "--push",
                "origin",
                kept.to_str().unwrap(),
            ],
        );
    });
    let (passing, refusing) = two_checks(&user);
    declare(&user, &[passing, refusing]);
    let mcp = agent(&user);
    committed_outside(&user, "good.txt", "fix: a good change");

    let answer = line(&user, &mcp, "git push origin HEAD");

    // The dry run reads what it would send from the remote: kept out of it, it reads nothing,
    // and no check is run on what it could not read.
    assert!(answer.error, "{}", answer.text);
    assert!(
        answer.text.contains("nothing was pushed"),
        "{}",
        answer.text
    );
    assert_eq!(seen(&user), "");
}

/// The commit the remote's `name` is at, any ref: `None` when the remote has no such ref.
fn remote_ref(user: &User, name: &str) -> Option<String> {
    let listed = user.git_output(
        &user.path("remotes/app.git"),
        &["for-each-ref", "--format=%(objectname)", name],
    );
    let listed = listed.trim();
    (!listed.is_empty()).then(|| listed.to_owned())
}

#[test]
fn a_push_of_notes_or_another_ref_checks_no_commit() {
    let user = User::with_fake_agent();
    prepared(&user, |_| {});
    let (passing, refusing) = two_checks(&user);
    declare(&user, &[passing, refusing]);
    let mcp = agent(&user);
    let bad = committed_outside(&user, "bad.txt", "bad change");
    user.git(&worktree(&user), &["notes", "add", "-m", "a note", "HEAD"]);

    // Neither git's own notes commit nor a ref outside branches and tags is the project's history.
    let answer = line(
        &user,
        &mcp,
        "git push origin refs/notes/commits HEAD:refs/kept/bad",
    );

    assert!(!answer.error, "{}", answer.text);
    assert_eq!(remote_ref(&user, "refs/kept/bad"), Some(bad));
    assert!(remote_ref(&user, "refs/notes/commits").is_some());
    assert_eq!(seen(&user), "");
}

#[test]
fn a_push_of_a_tag_checks_its_commits() {
    let user = User::with_fake_agent();
    prepared(&user, |_| {});
    let (passing, refusing) = two_checks(&user);
    declare(&user, &[passing, refusing]);
    let mcp = agent(&user);
    committed_outside(&user, "bad.txt", "bad change");
    user.git(&worktree(&user), &["tag", "-a", "-m", "v1", "v1"]);

    let answer = line(&user, &mcp, "git push origin v1");

    assert!(answer.error, "{}", answer.text);
    assert!(answer.text.contains("bad change"), "{}", answer.text);
    assert_eq!(remote_ref(&user, "refs/tags/v1"), None);
}

#[test]
fn a_push_that_pushes_submodules_is_refused_while_checks_are_declared() {
    let user = User::with_fake_agent();
    prepared(&user, |_| {});
    let (passing, refusing) = two_checks(&user);
    declare(&user, &[passing, refusing]);
    let mcp = agent(&user);
    committed_outside(&user, "good.txt", "fix: a good change");
    let worktree = worktree(&user);

    // The submodules' own commits would go out, which nothing reads.
    for (keys, push) in [
        (
            &[][..],
            "git push --recurse-submodules=on-demand origin HEAD",
        ),
        (&[], "git push --recurse-submodules only origin HEAD"),
        (
            &[],
            "git -c push.recurseSubmodules=on-demand push origin HEAD",
        ),
        (
            &[("push.recurseSubmodules", "only")],
            "git push origin HEAD",
        ),
        (&[("submodule.recurse", "true")], "git push origin HEAD"),
        // Git takes whichever of the two it reads last.
        (
            &[
                ("push.recurseSubmodules", "no"),
                ("submodule.recurse", "true"),
            ],
            "git push origin HEAD",
        ),
    ] {
        for (key, value) in keys {
            user.git(&worktree, &["config", key, value]);
        }

        let answer = line(&user, &mcp, push);

        assert!(answer.error, "{push} {keys:?}: {}", answer.text);
        assert!(answer.text.contains("submodule"), "{push}: {}", answer.text);
        assert_eq!(remote_head(&user, &branch(&user)), None, "{push} {keys:?}");
        for (key, _) in keys {
            user.git(&worktree, &["config", "--unset", key]);
        }
    }

    // Said on the line, it wins over the configuration, as in git.
    user.git(
        &worktree,
        &["config", "push.recurseSubmodules", "on-demand"],
    );
    let answer = line(
        &user,
        &mcp,
        "git push --recurse-submodules=check origin HEAD",
    );
    assert!(!answer.error, "{}", answer.text);
    assert_eq!(remote_head(&user, &branch(&user)), Some(head(&user)));
}

#[test]
fn a_push_past_the_wall_is_refused_naming_git_push() {
    let user = User::with_fake_agent();
    prepared(&user, |_| {});
    let (passing, refusing) = two_checks(&user);
    declare(&user, &[passing, refusing]);
    let mcp = agent(&user);
    committed_outside(&user, "bad.txt", "bad change");
    let remote = remote(&user);
    let branch = branch(&user);

    for (command, push) in [
        (
            "send-pack",
            format!("git send-pack {remote} HEAD:refs/heads/{branch}"),
        ),
        (
            "http-push",
            format!("git http-push http://127.0.0.1:9/app.git HEAD:refs/heads/{branch}"),
        ),
        ("remote-ext", format!("git remote-ext origin {remote}")),
    ] {
        let answer = mcp.call("run", json!({"line": push, "timeout": 30}));

        assert!(answer.error, "{push}: {}", answer.text);
        assert!(
            answer.text.contains(&format!(
                "refused: git {command} pushes past Flottille's wall; use git push"
            )),
            "{push}: {}",
            answer.text
        );
    }
    assert_eq!(remote_head(&user, &branch), None);
    assert_eq!(seen(&user), "");
}

/// Whether the process `pid` still runs: a zombie has ended.
fn alive(pid: &str) -> bool {
    std::fs::read_to_string(format!("/proc/{pid}/stat")).is_ok_and(|stat| {
        stat.rsplit_once(") ")
            .is_some_and(|(_, rest)| !rest.starts_with('Z'))
    })
}

#[test]
fn a_check_stops_with_the_call_that_is_given_up() {
    let user = User::with_fake_agent();
    prepared(&user, |_| {});
    // A check whose own child outlives it unless its whole group is stopped.
    let slow = script(
        &user,
        "slow.sh",
        "#!/bin/sh\nsleep 30 &\necho $$ $! > \"$(dirname \"$0\")/pids.tmp\"\n\
         mv \"$(dirname \"$0\")/pids.tmp\" \"$(dirname \"$0\")/pids\"\nwait\n",
    );
    declare(&user, &[format!("{} {{message}}", slow.display())]);
    let opened = user.received_requests("session/new").len();
    let started = user
        .call(
            "agent.run",
            json!({"project": "app", "workspace": "login", "message": "hello"}),
        )
        .unwrap();
    let id = started["agent"]["id"].as_str().unwrap().to_owned();
    let (url, authorization) = server_of(&user, opened);
    let mcp = Mcp::initialize(&url, &authorization);
    staged(&user, &mcp);
    // Full: the commit is not held, and the call is the agent's own until it ends.
    let output = user.run(&["agent", "mode", &id, "full"]);
    assert!(output.status.success(), "{output:?}");
    let pids = user.path("checks/pids");

    let given_up = Instant::now();
    mcp.call_given_up(
        "run",
        json!({"line": "git commit -m 'fix: a good change'", "timeout": 60}),
        || pids.exists(),
    );

    let pids = std::fs::read_to_string(&pids).unwrap();
    let pids: Vec<&str> = pids.split_whitespace().collect();
    assert_eq!(pids.len(), 2, "{pids:?}");
    eventually("the check's processes stop", || {
        pids.iter().all(|pid| !alive(pid))
    });
    assert!(given_up.elapsed() < Duration::from_secs(20));
    assert_eq!(subjects(&user).lines().count(), 1, "{}", subjects(&user));
}

/// A note pinned while a call waits that cannot answer early for it (a commit's check), then
/// given up as its turn is cancelled for a message sent at once: the call has no one to read it,
/// so it is not taken there and goes in the next prompt (#1548, #1558).
#[test]
fn a_call_given_up_takes_no_note() {
    let user = User::with_fake_agent();
    prepared(&user, |_| {});
    let slow = script(
        &user,
        "slow.sh",
        "#!/bin/sh\necho started > \"$(dirname \"$0\")/started\"\nsleep 30\n",
    );
    declare(&user, &[format!("{} {{message}}", slow.display())]);
    user.fake_script(json!({"turns": [
        {"when": "commit it", "do": [{"mcp": {"tool": "run",
            "arguments": {"line": "git commit -m 'fix: a good change'", "timeout": 60},
            "keyed": true, "cancellable": true}}]}
    ]}));
    let opened = user.received_requests("session/new").len();
    let started = user
        .call(
            "agent.run",
            json!({"project": "app", "workspace": "login", "message": "hello"}),
        )
        .unwrap();
    let id = started["agent"]["id"].as_str().unwrap().to_owned();
    let (url, authorization) = server_of(&user, opened);
    let mcp = Mcp::initialize(&url, &authorization);
    staged(&user, &mcp);
    // Full: the commit is not held, and its check waits under the call.
    let output = user.run(&["agent", "mode", &id, "full"]);
    assert!(output.status.success(), "{output:?}");
    let prompts = || -> Vec<String> {
        user.received_requests("session/prompt")
            .iter()
            .map(|p| p["params"]["prompt"].to_string())
            .collect()
    };
    eventually("the first turn's end", || {
        user.call("agent.show", json!({"agent": id})).unwrap()["agent"]["state"] == "idle"
    });
    user.call("agent.send", json!({"agent": id, "message": "commit it"}))
        .unwrap();
    let check = user.path("checks/started");
    eventually("the check to wait", || check.exists());
    // A command of the agent's that outlives its call: its end is an urgent note, pinned.
    let other = mcp.call("run", json!({"line": "sleep 2", "timeout": 1}));
    assert!(!other.error, "{}", other.text);
    let other = other.text.split(':').next().unwrap().replace("run ", "");
    eventually("the other command's end", || {
        user.call("run.list", json!({"tree": id, "ended": true}))
            .unwrap()["commands"]
            .as_array()
            .unwrap()
            .iter()
            .any(|run| run["run"] == other.as_str() && run["state"] == "exited")
    });
    std::thread::sleep(Duration::from_millis(300));
    let delivery = user
        .call(
            "agent.send",
            json!({"agent": id, "message": "Look at this first."}),
        )
        .unwrap()["delivery"]
        .as_str()
        .unwrap()
        .to_owned();

    user.call("agent.send_now", json!({"agent": id, "delivery": delivery}))
        .unwrap();

    eventually("the call given up", || {
        user.received()
            .iter()
            .any(|record| record["mcp"]["cancelled"] == true)
    });
    eventually("the note in a prompt", || {
        prompts()
            .iter()
            .any(|p| p.contains("[flottille:command-ended]") && p.contains(&other))
    });
    assert!(
        !user
            .received()
            .iter()
            .filter(|record| record["mcp"]["status"].is_u64())
            .any(|record| record["mcp"]["body"].to_string().contains(&other)),
        "the note went in an answer"
    );
}

// The forge: the title of a pull request, the message of a squash merge.

/// The fixture on GitHub (`acme/app`), its forge declared and the branch `app/login` as a push
/// leaves it: the agent's session.
fn on_github(user: &User) -> Mcp {
    prepared(user, |folder| {
        user.git(
            folder,
            &["remote", "set-url", "origin", "git@github.com:acme/app.git"],
        )
    });
    declare_proposed(user);
    pushed(user);
    agent(user)
}

/// The same on Bitbucket Cloud (`acme/app`).
fn on_bitbucket(user: &User) -> Mcp {
    prepared(user, |folder| {
        user.git(
            folder,
            &[
                "remote",
                "set-url",
                "origin",
                "git@bitbucket.org:acme/app.git",
            ],
        )
    });
    declare_proposed(user);
    pushed(user);
    agent(user)
}

/// Saves the forges the project's settings propose from the remotes, as the user does.
fn declare_proposed(user: &User) {
    let settings = user
        .call("project.settings", json!({"name": "app"}))
        .unwrap();
    let repositories: Vec<Value> = settings["repositories"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| json!({"path": r["path"], "forge": r["proposal"]}))
        .collect();
    user.call(
        "project.set_settings",
        json!({"name": "app", "repositories": repositories}),
    )
    .unwrap();
}

/// `app/login` as a push leaves it: its remote-tracking ref at its head.
fn pushed(user: &User) {
    user.git(
        &worktree(user),
        &["update-ref", "refs/remotes/origin/app/login", "HEAD"],
    );
}

fn calls(received: Vec<Value>) -> Vec<String> {
    received
        .iter()
        .map(|call| {
            call["args"]
                .as_array()
                .unwrap()
                .iter()
                .map(|a| a.as_str().unwrap())
                .collect::<Vec<_>>()
                .join(" ")
        })
        .collect()
}

fn starting(calls: &[String], start: &str) -> usize {
    calls.iter().filter(|call| call.starts_with(start)).count()
}

/// The open pull request #12 of `app/login` into `main` on GitHub, its checks passing.
fn github_pull(user: &User) {
    user.gh_script(
        json!({"pulls": {"acme/app": {"app/login": {"number": 12, "title": "Login",
        "state": "OPEN", "isDraft": false, "baseRefName": "main", "isCrossRepository": false,
        "url": "https://github.com/acme/app/pull/12", "statusCheckRollup": [{
            "__typename": "CheckRun", "name": "build", "status": "COMPLETED",
            "conclusion": "SUCCESS"}]}}}}),
    );
}

#[test]
fn a_pull_request_title_is_checked_before_it_is_created() {
    let user = User::with_fake_agent().with_fake_gh();
    let mcp = on_github(&user);
    user.gh_script(json!({"created": 12}));
    let (passing, refusing) = two_checks(&user);
    declare(&user, &[passing, refusing.clone()]);

    let answer = allowed(
        &user,
        mcp.call(
            "forge",
            json!({"action": "create", "repository": ".", "title": "bad title", "body": "x"}),
        ),
    );
    assert!(answer.error, "{}", answer.text);
    assert!(answer.text.contains(&refusing), "{}", answer.text);
    assert!(
        answer.text.contains("the message says bad: bad title"),
        "{}",
        answer.text
    );
    assert_eq!(starting(&calls(user.gh_received()), "pr create"), 0);

    let answer = allowed(
        &user,
        mcp.call(
            "forge",
            json!({"action": "create", "repository": ".", "title": "feat: add the login",
                "body": "x"}),
        ),
    );
    assert!(!answer.error, "{}", answer.text);
    assert_eq!(starting(&calls(user.gh_received()), "pr create"), 1);
    assert_eq!(seen(&user), "bad title\nfeat: add the login\n");
}

#[test]
fn a_squash_message_is_given_to_the_forge() {
    let message = "feat: add the login\n\nThe page and its form.";
    // GitHub: its subject and its body.
    let user = User::with_fake_agent().with_fake_gh();
    let mcp = on_github(&user);
    github_pull(&user);
    let merge = json!({"action": "merge", "repository": ".", "message": message});
    let answer = mcp.call("forge", merge.clone());
    // The user reads it whole on the card.
    let number = held(&answer);
    let requests = user.call("approval.list", json!({})).unwrap()["requests"].clone();
    let request = requests
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["number"] == number)
        .unwrap()
        .clone();
    assert!(
        request["says"]
            .to_string()
            .contains("Its message: feat: add the login\\n\\nThe page and its form."),
        "{request}"
    );
    user.call("approval.deny", json!({"number": number})).ok();
    let answer = allowed(&user, mcp.call("forge", merge));
    assert!(!answer.error, "{}", answer.text);
    let calls_made = calls(user.gh_received());
    assert!(
        calls_made.contains(
            &"pr merge 12 -R github.com/acme/app --squash --subject feat: add the login --body \
              The page and its form."
                .to_owned()
        ),
        "{calls_made:?}"
    );

    // Bitbucket: the whole message.
    let user = User::with_fake_agent().with_fake_bkt();
    let mcp = on_bitbucket(&user);
    user.bkt_script(
        json!({"pulls": {"acme/app": [{"id": 12, "title": "Login", "state": "OPEN",
            "source": {"branch": {"name": "app/login"}, "repository": {"full_name": "acme/app"}},
            "destination": {"branch": {"name": "main"}, "repository": {"full_name": "acme/app"}},
            "links": {"html": {"href": "https://bitbucket.org/acme/app/pull-requests/12"}}}]},
        "checks": {"acme/app": {"12": [{"state": "SUCCESSFUL", "name": "build"}]}},
        "api": {"/repositories/acme/app/pullrequests/12": {"id": 12, "participants": []}}}),
    );
    let answer = allowed(
        &user,
        mcp.call(
            "forge",
            json!({"action": "merge", "repository": ".", "message": message}),
        ),
    );
    assert!(!answer.error, "{}", answer.text);
    let made = user.bkt_received();
    let merged = made
        .iter()
        .find(|call| call["args"][1] == "merge")
        .unwrap_or_else(|| panic!("{made:?}"));
    let args: Vec<&str> = merged["args"]
        .as_array()
        .unwrap()
        .iter()
        .map(|a| a.as_str().unwrap())
        .collect();
    let at = args
        .iter()
        .position(|a| *a == "--message")
        .expect("--message");
    assert_eq!(args[at + 1], message, "{args:?}");
}

#[test]
fn a_squash_message_is_checked_before_the_merge() {
    let user = User::with_fake_agent().with_fake_gh();
    let mcp = on_github(&user);
    github_pull(&user);
    let (passing, refusing) = two_checks(&user);
    declare(&user, &[passing, refusing.clone()]);

    let answer = allowed(
        &user,
        mcp.call(
            "forge",
            json!({"action": "merge", "repository": ".", "message": "bad squash\n\nbody"}),
        ),
    );

    assert!(answer.error, "{}", answer.text);
    assert!(answer.text.contains(&refusing), "{}", answer.text);
    assert!(
        answer.text.contains("nothing was merged"),
        "{}",
        answer.text
    );
    assert_eq!(starting(&calls(user.gh_received()), "pr merge"), 0);
    assert_eq!(seen(&user), "bad squash\n\nbody\n");
}

#[test]
fn a_squash_message_with_another_method_is_refused() {
    let user = User::with_fake_agent().with_fake_gh();
    let mcp = on_github(&user);
    github_pull(&user);

    for method in ["merge", "rebase"] {
        let answer = mcp.call(
            "forge",
            json!({"action": "merge", "repository": ".", "method": method,
                "message": "feat: add the login"}),
        );
        assert!(answer.error, "{method}: {}", answer.text);
        assert!(answer.text.contains("squash"), "{method}: {}", answer.text);
    }
    // A message is for a merge alone.
    let answer = mcp.call(
        "forge",
        json!({"action": "create", "repository": ".", "title": "x", "message": "y"}),
    );
    assert!(answer.error, "{}", answer.text);
    let made = calls(user.gh_received());
    assert_eq!(
        starting(&made, "pr merge") + starting(&made, "pr create"),
        0,
        "{made:?}"
    );
    assert!(
        user.call("approval.list", json!({})).unwrap()["requests"]
            .as_array()
            .unwrap()
            .is_empty()
    );
}

#[test]
fn a_pull_request_title_is_checked_before_it_is_edited() {
    let user = User::with_fake_agent().with_fake_gh();
    let mcp = on_github(&user);
    github_pull(&user);
    let (passing, refusing) = two_checks(&user);
    declare(&user, &[passing, refusing.clone()]);

    let answer = allowed(
        &user,
        mcp.call(
            "forge",
            json!({"action": "edit", "repository": ".", "number": 12, "title": "bad title"}),
        ),
    );
    assert!(answer.error, "{}", answer.text);
    assert!(answer.text.contains(&refusing), "{}", answer.text);
    assert!(
        answer.text.contains("nothing was written to the forge"),
        "{}",
        answer.text
    );
    assert_eq!(starting(&calls(user.gh_received()), "pr edit"), 0);

    let answer = allowed(
        &user,
        mcp.call(
            "forge",
            json!({"action": "edit", "repository": ".", "number": 12,
                "title": "feat: add the login"}),
        ),
    );
    assert!(!answer.error, "{}", answer.text);
    assert_eq!(starting(&calls(user.gh_received()), "pr edit"), 1);
    assert_eq!(seen(&user), "bad title\nfeat: add the login\n");
}

#[test]
fn a_forge_check_runs_in_the_place_of_the_workspace_it_writes_for() {
    let user = User::with_fake_agent().with_fake_gh();
    prepared(&user, |folder| {
        user.git(
            folder,
            &["remote", "set-url", "origin", "git@github.com:acme/app.git"],
        )
    });
    declare_proposed(&user);
    pushed(&user);
    user.gh_script(json!({"created": 12}));
    // The check says the workspace its place names.
    let file = user.project_file("app");
    let mut text = std::fs::read_to_string(&file).unwrap();
    text.push_str("\n[variables]\nWHERE = \"{workspace}\"\n");
    std::fs::write(&file, text).unwrap();
    let says = script(
        &user,
        "says-where.sh",
        "#!/bin/sh\necho \"$WHERE\" >> \"$(dirname \"$0\")/where\"\n",
    );
    declare(&user, &[format!("{} {{message}}", says.display())]);
    let made = user
        .call(
            "workspace.create",
            json!({"project": "app", "name": "signup", "offline": true}),
        )
        .unwrap();
    let signup = PathBuf::from(made["folder"].as_str().unwrap());
    let branch = user.git_output(&signup, &["rev-parse", "--abbrev-ref", "HEAD"]);
    user.git(
        &signup,
        &[
            "update-ref",
            &format!("refs/remotes/origin/{}", branch.trim()),
            "HEAD",
        ],
    );
    // An agent of main, writing for the workspace.
    let opened = user.received_requests("session/new").len();
    user.call("agent.run", json!({"project": "app", "message": "hello"}))
        .unwrap();
    let (url, authorization) = server_of(&user, opened);
    let mcp = Mcp::initialize(&url, &authorization);

    let answer = allowed(
        &user,
        mcp.call(
            "forge",
            json!({"action": "create", "workspace": "signup", "repository": ".",
                "title": "feat: add the signup", "body": "x"}),
        ),
    );

    assert!(!answer.error, "{}", answer.text);
    assert_eq!(
        std::fs::read_to_string(user.path("checks/where")).unwrap(),
        "signup\n"
    );
}

// The project's branch format at the push (#466): a branch outside it is not sent.

#[test]
fn a_push_of_a_branch_outside_the_format_is_refused() {
    let user = User::with_fake_agent();
    prepared(&user, |_| {});
    let format = "^(feat|fix)/[A-Z]+-[0-9]+-[a-z0-9-]+$";
    // Set once the workspace is made on app/login, which the format does not take.
    user.call(
        "project.set_conventions",
        json!({"name": "app", "branch_format": format}),
    )
    .unwrap();
    let mcp = agent(&user);
    committed_outside(&user, "good.txt", "fix: a good change");

    let answer = line(&user, &mcp, "git push origin HEAD");

    assert!(answer.error, "{}", answer.text);
    assert!(answer.text.contains(format), "{}", answer.text);
    assert!(answer.text.contains("app/login"), "{}", answer.text);
    assert!(
        answer.text.contains("nothing was pushed"),
        "{}",
        answer.text
    );
    assert_eq!(remote_head(&user, "app/login"), None);

    // To a branch within the format, it goes.
    let answer = line(&user, &mcp, "git push origin HEAD:fix/ABC-12-login");
    assert!(!answer.error, "{}", answer.text);
    assert_eq!(remote_head(&user, "fix/ABC-12-login"), Some(head(&user)));
}

/// The format of the push tests' branches.
const FORMAT: &str = "^(feat|fix)/[A-Z]+-[0-9]+-[a-z0-9-]+$";

/// Sets the project's branch format, as its Settings does.
fn branch_format(user: &User) {
    user.call(
        "project.set_conventions",
        json!({"name": "app", "branch_format": FORMAT}),
    )
    .unwrap();
}

/// A workspace `login` that resumed the user's own branch `legacy-work`, which the format does not
/// take and the remote does not have, the format set after.
fn resumed_legacy_work(user: &User) {
    prepared_on(
        user,
        |folder| user.git(folder, &["branch", "--quiet", "legacy-work"]),
        json!({"branch": "legacy-work"}),
    );
    branch_format(user);
}

#[test]
fn the_push_of_a_resumed_branch_is_allowed() {
    let user = User::with_fake_agent();
    resumed_legacy_work(&user);
    let mcp = agent(&user);
    committed_outside(&user, "good.txt", "fix: a good change");

    let answer = line(&user, &mcp, "git push -u origin HEAD");

    assert!(!answer.error, "{}", answer.text);
    assert_eq!(remote_head(&user, "legacy-work"), Some(head(&user)));
}

#[test]
fn a_new_branch_switched_to_in_a_resumed_workspace_is_refused_at_the_push() {
    let user = User::with_fake_agent();
    resumed_legacy_work(&user);
    let mcp = agent(&user);
    let switched = line(&user, &mcp, "git switch -c whatever");
    assert!(!switched.error, "{}", switched.text);
    // The workspace follows the branch its worktree is on now.
    let shown = user
        .call("workspace.show", json!({"project": "app", "name": "login"}))
        .unwrap();
    assert_eq!(shown["branch"], "whatever", "{shown}");
    committed_outside(&user, "good.txt", "fix: a good change");

    let answer = line(&user, &mcp, "git push -u origin whatever");

    assert!(answer.error, "{}", answer.text);
    assert!(answer.text.contains(FORMAT), "{}", answer.text);
    assert!(answer.text.contains("whatever"), "{}", answer.text);
    assert_eq!(remote_head(&user, "whatever"), None);
}

#[test]
fn a_push_to_a_full_ref_outside_the_format_is_refused() {
    let user = User::with_fake_agent();
    prepared(&user, |_| {});
    branch_format(&user);
    let mcp = agent(&user);
    committed_outside(&user, "good.txt", "fix: a good change");

    let answer = line(&user, &mcp, "git push origin HEAD:refs/heads/x");

    assert!(answer.error, "{}", answer.text);
    assert!(answer.text.contains(FORMAT), "{}", answer.text);
    assert_eq!(remote_head(&user, "x"), None);
}

#[test]
fn a_push_of_all_branches_with_a_new_one_outside_the_format_is_refused() {
    let user = User::with_fake_agent();
    prepared(&user, |_| {});
    branch_format(&user);
    let mcp = agent(&user);
    committed_outside(&user, "good.txt", "fix: a good change");

    let answer = line(&user, &mcp, "git push --all origin");

    assert!(answer.error, "{}", answer.text);
    assert!(answer.text.contains(FORMAT), "{}", answer.text);
    assert!(answer.text.contains("app/login"), "{}", answer.text);
    assert_eq!(remote_head(&user, "app/login"), None);
}

#[test]
fn a_push_to_a_branch_the_remote_already_has_is_allowed() {
    let user = User::with_fake_agent();
    prepared(&user, |_| {});
    // Pushed by the user before the format: it was named before.
    user.git(&worktree(&user), &["push", "--quiet", "origin", "HEAD"]);
    branch_format(&user);
    let mcp = agent(&user);
    committed_outside(&user, "good.txt", "fix: a good change");

    let answer = line(&user, &mcp, "git push origin HEAD");

    assert!(!answer.error, "{}", answer.text);
    assert_eq!(remote_head(&user, "app/login"), Some(head(&user)));
}

#[test]
fn a_push_whose_dry_run_fails_is_refused_by_the_format_saying_why() {
    let user = User::with_fake_agent();
    prepared(&user, |_| {});
    branch_format(&user);
    let mcp = agent(&user);
    let nowhere = user.path("remotes/nowhere.git");

    let answer = line(
        &user,
        &mcp,
        &format!("git push {} HEAD:fix/ABC-1-x", nowhere.display()),
    );

    assert!(answer.error, "{}", answer.text);
    assert!(
        answer.text.contains("the project's branch format"),
        "{}",
        answer.text
    );
    assert!(
        answer.text.contains("git could not say what it sends"),
        "{}",
        answer.text
    );
    assert!(
        answer.text.contains("nothing was pushed"),
        "{}",
        answer.text
    );
}
