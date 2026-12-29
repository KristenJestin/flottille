//! A bot's `review`, `vault` and `run` in a project of its scope only another machine has (#2220,
//! `docs/bots.md`, "Its scope"): each goes to that machine, which plays it in that project as it
//! plays its own bots' calls. A hub served in the test on 127.0.0.1 and two daemons, each with its
//! own temporary HOME and XDG folders and fake agents, the fake `gh` and `ssh` on the server.

use crate::remote_bot_reads::{machines, played, site};
use crate::remote_bot_scope::{bot, machines_with, no_request, passed};
use crate::remote_deliveries::prompts_with;
use crate::remote_launch::{Machine, TestHub, allowing, done, eventually, refused, server_user};

use crate::common::mcp::Answer;

use serde_json::json;

/// `machines`, the server having `site` on GitHub with the pull request #12, Review on for both.
fn with_a_pull_request() -> (TestHub, Machine, Machine) {
    let user = server_user(allowing()).with_fake_gh().with_fake_ssh(&[]);
    let (hub, pc, server, _, _) = machines_with(user);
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
    (hub, pc, server)
}

#[test]
fn a_bot_reviews_a_pull_request_of_a_project_of_another_machine() {
    let (_hub, pc, server) = with_a_pull_request();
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
    let pilot = pilot_in(&started);
    // Or it ended by itself already.
    let _ = server.user.call("agent.stop", json!({"agent": pilot}));
    eventually("the review's end told to the bot", || {
        prompts_with(&pc, "The review of pull request #12 ended") == 1
    });
}

/// The pilot the answer of a started review names.
fn pilot_in(started: &Answer) -> String {
    done(started).split("reviewer agent ").nth(1).unwrap()[..12].to_owned()
}

#[test]
fn a_review_asked_of_another_machine_runs_on_the_bot_s_provider_or_that_machine_s() {
    let (_hub, pc, server) = with_a_pull_request();
    let file = server.user.project_file("site");
    let text = std::fs::read_to_string(&file).unwrap();
    std::fs::write(&file, format!("provider = \"opencode\"\n{text}")).unwrap();
    let (_, mcp) = bot(&pc, "full", json!(["app", "site"]));
    let start = || {
        mcp.call(
            "review",
            json!({"action": "start", "pull_request": 12, "project": "site"}),
        )
    };

    let pilot = pilot_in(&start());
    assert_eq!(server.agent(&pilot)["provider"], "claude");
    let _ = server.user.call("agent.stop", json!({"agent": pilot}));
    eventually("the first review's end", || {
        prompts_with(&pc, "The review of pull request #12 ended") == 1
    });
    // It has not the bot's any more.
    let providers = server.user.path("config/flottille/providers.toml");
    let text = std::fs::read_to_string(&providers).unwrap();
    assert!(text.contains("[claude]\nenabled = true"), "{text}");
    server
        .user
        .write_providers(&text.replace("[claude]\nenabled = true", "[claude]\nenabled = false"));

    let pilot = pilot_in(&start());
    assert_eq!(server.agent(&pilot)["provider"], "opencode");
}

#[test]
fn a_run_of_a_bot_of_another_machine_is_started_again_where_it_ran() {
    let (_hub, pc, server) = machines();
    let file = server.user.project_file("site");
    let mut text = std::fs::read_to_string(&file).unwrap();
    text.push_str("\n[tasks.dev]\nline = \"sleep 300\"\nserve = true\n");
    std::fs::write(&file, text).unwrap();
    let (_, mcp) = bot(&pc, "full", json!(["app", "site"]));
    let going = mcp.call("run", json!({"task": "dev", "project": "site"}));
    let call = "run_status {\"project\": \"site\", \"machine\": \"server\", \"run\": \"";
    let run: String = passed(&going)
        .split(call)
        .nth(1)
        .unwrap_or_else(|| panic!("not said how to follow it: {}", going.text))
        .chars()
        .take_while(|c| *c != '"')
        .collect();

    let again = server
        .user
        .call("run.restart", json!({"run": run}))
        .unwrap()["run"]
        .clone();

    assert_eq!(again["project"], "site");
    assert_eq!(again["state"], "running", "{again}");
    // The bot is told, and how to read it from its own machine.
    // The fake agent's prompts are read as the JSON they came in.
    let told = format!("{call}{}", again["run"].as_str().unwrap()).replace('"', "\\\"");
    eventually("the restart told to the bot", || {
        prompts_with(&pc, &told) == 1
    });
    let stopped = mcp.call(
        "run_status",
        json!({"project": "site", "run": again["run"], "action": "stop"}),
    );
    passed(&stopped);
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

/// The task `api` of `site`, on the server, and the service `db` it needs, as they are written.
fn names_on(server: &Machine, task: &str, service: &str) {
    let config = server.user.path("config/flottille/services.toml");
    std::fs::write(
        config,
        format!("[services.db]\nline = \"sleep {service}\"\n"),
    )
    .unwrap();
    let method = match server
        .user
        .call("task.show", json!({"project": "site", "name": "api"}))
    {
        Ok(_) => "task.edit",
        Err(_) => "task.add",
    };
    server
        .user
        .call(
            method,
            json!({"project": "site", "name": "api", "line": task, "needs": ["db"]}),
        )
        .unwrap();
}

#[test]
fn a_task_of_another_machine_edited_after_the_request_is_not_run_by_its_allow() {
    let (_hub, pc, server) = machines();
    let (_, mcp) = bot(&pc, "ask", json!(["app", "site"]));

    // Its own line, then that of what it needs.
    for (line, service, now) in [
        ("touch other.txt", "301", "touch other.txt"),
        ("touch read.txt", "302", "sleep 302"),
    ] {
        names_on(&server, "touch read.txt", "301");
        let held = mcp.call("run", json!({"task": "api", "project": "site"}));
        assert!(done(&held).starts_with("Waiting for"), "{}", held.text);
        let card = server.requests()[0].clone();
        // The card says the line, there as here.
        assert!(
            card["says"]
                .to_string()
                .contains("It runs the task api: `touch read.txt`"),
            "{card}"
        );

        names_on(&server, line, service);
        let number = card["number"].as_u64().unwrap();
        server
            .user
            .call("approval.approve", json!({"number": number}))
            .unwrap();

        let again = server.user.asked_again(number);
        assert!(again["says"].to_string().contains(now), "{again}");
        for made in ["read.txt", "other.txt"] {
            assert!(!site(&server).join(made).exists(), "{made}: {again}");
        }
        server
            .user
            .call("approval.deny", json!({"number": number}))
            .unwrap();
        assert!(no_request(&server), "{:#?}", server.requests());
    }
}

#[test]
fn the_call_after_an_allowed_one_asks_again_with_the_line_of_then_of_another_machine() {
    let (_hub, pc, server) = machines();
    let (_, mcp) = bot(&pc, "ask", json!(["app", "site"]));
    let run = json!({"task": "api", "project": "site"});
    names_on(&server, "touch read.txt", "301");
    done(&mcp.call("run", run.clone()));
    let first = server.requests()[0]["number"].clone();
    server
        .user
        .call("approval.approve", json!({"number": first}))
        .unwrap();
    eventually("the line allowed run", || {
        site(&server).join("read.txt").exists()
    });

    names_on(&server, "touch other.txt", "301");
    let held = mcp.call("run", run);

    assert!(done(&held).starts_with("Waiting for"), "{}", held.text);
    let card = server.requests()[0].clone();
    assert_ne!(card["number"], first);
    assert!(
        card["says"].to_string().contains("touch other.txt"),
        "{card}"
    );
    assert!(!site(&server).join("other.txt").exists());
}

#[test]
fn the_judge_reads_the_line_of_a_task_of_another_machine() {
    let (_hub, pc, server, _, _) = machines_with(server_user(allowing()));
    let (_, mcp) = bot(&pc, "auto", json!(["app", "site"]));
    names_on(&server, "touch read.txt", "301");

    passed(&mcp.call("run", json!({"task": "api", "project": "site"})));

    assert!(site(&server).join("read.txt").exists());
    let judged = server.user.judge_received();
    assert!(
        judged.iter().any(|message| message
            .to_string()
            .contains("It runs the task api: `touch read.txt`")),
        "{judged:#?}"
    );
}
