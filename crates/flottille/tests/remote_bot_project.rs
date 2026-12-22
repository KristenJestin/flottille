//! A bot's `review`, `vault` and `run` in a project of its scope only another machine has (#2220,
//! `docs/bots.md`, "Its scope"): each goes to that machine, which plays it in that project as it
//! plays its own bots' calls. A hub served in the test on 127.0.0.1 and two daemons, each with its
//! own temporary HOME and XDG folders and fake agents, the fake `gh` and `ssh` on the server.

use crate::remote_bot_reads::{machines, played, site};
use crate::remote_bot_scope::{bot, machines_with, passed};
use crate::remote_deliveries::prompts_with;
use crate::remote_launch::{allowing, done, eventually, refused, server_user};

use serde_json::json;

#[test]
fn a_bot_reviews_a_pull_request_of_a_project_of_another_machine() {
    let user = server_user(allowing()).with_fake_gh().with_fake_ssh(&[]);
    let (_hub, pc, server, _, _) = machines_with(user);
    let folder = site(&server);
    let remote = server.user.path("remotes/site.git");
    server.git(
        &server.user.path(""),
        &["init", "--quiet", "--bare", remote.to_str().unwrap()],
    );
    server.git(
        &folder,
        &["remote", "add", "origin", remote.to_str().unwrap()],
    );
    server.git(
        &folder,
        &["push", "--quiet", "origin", "HEAD:refs/heads/main"],
    );
    server.git(&folder, &["checkout", "--quiet", "-b", "docs"]);
    std::fs::write(folder.join("install.md"), "Unpack the archive.\n").unwrap();
    server.git(&folder, &["add", "."]);
    server.git(&folder, &["commit", "--quiet", "-m", "docs"]);
    server.git(
        &folder,
        &["push", "--quiet", "origin", "HEAD:refs/pull/12/head"],
    );
    let head = server
        .user
        .git_output(&folder, &["rev-parse", "HEAD"])
        .trim()
        .to_owned();
    server.git(
        &folder,
        &[
            "remote",
            "set-url",
            "origin",
            "git@github.com:acme/site.git",
        ],
    );
    server
        .user
        .call(
            "project.set_settings",
            json!({"name": "site",
                "repositories": [{"path": ".", "forge": {"kind": "github", "repository": "acme/site"}}]}),
        )
        .unwrap();
    server
        .user
        .gh_script(json!({"pulls": {"acme/site": {"docs": {
            "number": 12, "title": "Publish the docs", "state": "OPEN", "isDraft": false,
            "headRefName": "docs", "baseRefName": "main", "headRefOid": head,
            "url": "https://github.com/acme/site/pull/12", "author": {"login": "someone"},
            "assignees": [], "labels": [], "updatedAt": "2999-01-01T00:00:00Z",
            "mergeable": "MERGEABLE", "reviewDecision": "REVIEW_REQUIRED",
            "statusCheckRollup": [], "comments": [], "reviews": []}}}}));
    for machine in [&pc, &server] {
        machine
            .user
            .call("extension.set", json!({"name": "review", "enabled": true}))
            .unwrap();
    }
    let (_, mcp) = bot(&pc, "full", json!(["app", "site"]));

    let started = mcp.call(
        "review",
        json!({"action": "start", "pull_request": 12, "project": "site"}),
    );

    assert!(
        done(&started).starts_with("Started the review of pull request #12"),
        "{}",
        started.text
    );
    assert_eq!(played(&server, "review"), 1, "{}", server.log());
    // What became of the review comes to the bot.
    let pilot = started.text.split("agent ").nth(1).unwrap()[..12].to_owned();
    // Or it ended by itself already.
    let _ = server.user.call("agent.stop", json!({"agent": pilot}));
    eventually("the review's end told to the bot", || {
        prompts_with(&pc, "The review of pull request #12 ended") == 1
    });
}

#[test]
fn a_bot_asks_the_vault_of_a_project_of_another_machine() {
    let (_hub, pc, server) = machines();
    server
        .user
        .call(
            "vault.set",
            json!({"name": "site-login", "secret": "an-invented-secret", "project": "site"}),
        )
        .unwrap();
    let (_, mcp) = bot(&pc, "full", json!(["app", "site"]));

    let listed = mcp.call("vault", json!({"action": "list", "in_project": "site"}));
    assert!(passed(&listed).contains("site-login"), "{}", listed.text);
    let asked = mcp.call(
        "vault",
        json!({"action": "ask", "in_project": "site", "name": "docs-login",
            "why": "to sign in to the docs"}),
    );
    passed(&asked);
    let asks = server.user.call("vault.asks", json!({})).unwrap();
    assert_eq!(asks["asks"][0]["project"], "site", "{asks}");
    server
        .user
        .call(
            "vault.set",
            json!({"name": "docs-login", "secret": "another-invented-secret", "project": "site"}),
        )
        .unwrap();

    eventually("the answer told to the bot", || {
        prompts_with(&pc, "the user set the vault entry `docs-login`") == 1
    });
}

#[test]
fn a_bot_runs_a_git_line_in_a_project_of_another_machine() {
    let (_hub, pc, server) = machines();
    std::fs::write(site(&server).join("README.md"), "site, changed\n").unwrap();
    let (_, mcp) = bot(&pc, "full", json!(["app", "site"]));

    let unnamed = mcp.call("run", json!({"task": "test"}));
    assert_eq!(
        refused(&unnamed),
        "refused: name the project: one of app, site"
    );
    let diff = mcp.call("run", json!({"line": "git diff", "project": "site"}));
    assert!(passed(&diff).contains("site, changed"), "{}", diff.text);
    assert_eq!(played(&server, "run"), 1, "{}", server.log());
}

#[test]
fn a_run_on_another_machine_is_followed_there() {
    let (_hub, pc, server) = machines();
    let (_, mcp) = bot(&pc, "full", json!(["app", "site"]));

    let going = mcp.call(
        "run",
        json!({"line": "sleep 60", "project": "site", "timeout": 1}),
    );
    let text = passed(&going);
    let call = "run_status {\"project\": \"site\", \"machine\": \"server\", \"run\": \"";
    let at = text
        .find(call)
        .unwrap_or_else(|| panic!("not said how to follow it: {text}"));
    let run: String = text[at + call.len()..]
        .chars()
        .take_while(|c| *c != '"')
        .collect();
    let stopped = mcp.call(
        "run_status",
        json!({"project": "site", "machine": "server", "run": run, "action": "stop"}),
    );

    passed(&stopped);
    assert_eq!(played(&server, "run_status"), 1, "{}", server.log());
}
