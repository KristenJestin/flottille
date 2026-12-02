//! A forge refusal for a missing scope says which machine's `gh`, run by which user, lacks which
//! scope and how to fix it (#1615). Fakes of `gh`, a throwaway bare remote whose hook refuses the
//! push in GitHub's words, temporary XDG folders: no real `gh`, no real forge, nobody's sign-in.

use crate::common;

use std::os::unix::fs::PermissionsExt;

use common::User;
use common::mcp::{Mcp, server_of};
use serde_json::json;

/// What GitHub says of a push that changes a workflow with a token that has no `workflow` scope.
const REFUSAL: &str = "refusing to allow an OAuth App to create or update workflow \
                       `.github/workflows/ci.yml` without `workflow` scope";

/// This machine's name as the kernel gives it, and the user the daemon runs as.
fn here() -> (String, String) {
    let machine = std::fs::read_to_string("/proc/sys/kernel/hostname").unwrap();
    let user = std::process::Command::new("id")
        .arg("-un")
        .output()
        .unwrap();
    (
        machine.trim().to_owned(),
        String::from_utf8(user.stdout).unwrap().trim().to_owned(),
    )
}

/// A project `app` whose commit adds a workflow, its remote `origin` a bare repository whose
/// hook refuses every push with `refusal`, and the session of a root agent in Full.
fn session(user: &User, refusal: &str) -> Mcp {
    let folder = user.path("work/app");
    user.git_init(&folder);
    std::fs::create_dir_all(folder.join(".github/workflows")).unwrap();
    std::fs::write(folder.join(".github/workflows/ci.yml"), "name: ci\n").unwrap();
    user.git(&folder, &["add", "."]);
    user.git(&folder, &["commit", "--quiet", "-m", "start"]);
    let remote = user.path("remotes/app.git");
    user.git(
        &user.path(""),
        &["init", "--quiet", "--bare", remote.to_str().unwrap()],
    );
    let hook = remote.join("hooks/pre-receive");
    std::fs::write(&hook, format!("#!/bin/sh\necho '{refusal}' >&2\nexit 1\n")).unwrap();
    std::fs::set_permissions(&hook, std::fs::Permissions::from_mode(0o755)).unwrap();
    user.git(
        &folder,
        &["remote", "add", "origin", remote.to_str().unwrap()],
    );
    user.call("project.add", json!({"folder": folder, "name": "app"}))
        .unwrap();
    let opened = user.received_requests("session/new").len();
    let answer = user
        .call(
            "agent.run",
            json!({"project": "app", "message": "push the workflow"}),
        )
        .unwrap();
    let id = answer["agent"]["id"].as_str().unwrap().to_owned();
    let output = user.run(&["agent", "mode", &id, "full"]);
    assert!(output.status.success());
    let (url, authorization) = server_of(user, opened);
    Mcp::initialize(&url, &authorization)
}

#[test]
fn a_push_refused_for_a_missing_scope_says_which_machine_and_how_to_fix_it() {
    let user = User::with_fake_agent().with_fake_gh();
    user.gh_script(json!({"user": {"login": "octocat"}, "scopes": ["repo"]}));
    let mcp = session(&user, REFUSAL);

    let pushed = mcp.call("run", json!({"line": "git push origin main"}));

    let (machine, os_user) = here();
    let line = format!(
        "gh on {machine} (user {os_user}) lacks the workflow scope: run `gh auth refresh -s \
         workflow` there"
    );
    assert!(pushed.text.contains(&line), "{}", pushed.text);
    // GitHub's own words stay: the line is added to them, never in their place.
    assert!(pushed.text.contains(REFUSAL), "{}", pushed.text);
}

#[test]
fn a_push_refused_for_another_reason_says_nothing_of_scopes() {
    let user = User::with_fake_agent().with_fake_gh();
    user.gh_script(json!({"user": {"login": "octocat"}, "scopes": ["repo"]}));
    let mcp = session(&user, "protected branch hook declined");

    let pushed = mcp.call("run", json!({"line": "git push origin main"}));

    assert!(pushed.text.contains("hook declined"), "{}", pushed.text);
    assert!(!pushed.text.contains("scope"), "{}", pushed.text);
}

#[test]
fn a_failed_run_that_only_prints_the_words_of_a_refusal_says_nothing_of_scopes() {
    // A test that prints the phrase, say, is not GitHub refusing a push.
    let user = User::with_fake_agent().with_fake_gh();
    user.gh_script(json!({"user": {"login": "octocat"}, "scopes": ["repo"]}));
    let mcp = session(
        &user,
        "assertion: the token was used without `workflow` scope",
    );

    let pushed = mcp.call("run", json!({"line": "git push origin main"}));

    assert!(
        pushed.text.contains("the token was used"),
        "{}",
        pushed.text
    );
    assert!(!pushed.text.contains("auth refresh"), "{}", pushed.text);
}

#[test]
fn a_push_refused_for_a_personal_access_token_says_nothing_of_scopes() {
    // A token from a credential helper: `gh auth refresh` does not change it.
    let user = User::with_fake_agent().with_fake_gh();
    user.gh_script(json!({"user": {"login": "octocat"}, "scopes": ["repo"]}));
    let mcp = session(
        &user,
        "refusing to allow a Personal Access Token to create or update workflow \
         `.github/workflows/ci.yml` without `workflow` scope",
    );

    let pushed = mcp.call("run", json!({"line": "git push origin main"}));

    assert!(
        pushed.text.contains("Personal Access Token"),
        "{}",
        pushed.text
    );
    assert!(!pushed.text.contains("auth refresh"), "{}", pushed.text);
}
