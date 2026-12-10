//! A vault entry bound to several uses (#1791, `docs/vault.md`, "Bound to its uses"): the user
//! changes them at any time without typing the secret again; every rule of a use holds for each;
//! the refusal names them all, never the value. Against the real daemon with the fake ACP agent
//! and the in-memory keyring the tests' configuration chooses; no real agent or keyring is
//! reached.

use crate::common;

use std::path::{Path, PathBuf};

use common::User;
use common::mcp::{Mcp, server_of};
use serde_json::{Value, json};

const SECRET: &str = "tr4cker-api-t0ken-of-dev";

/// A project `name` over a throwaway repository.
fn project(user: &User, name: &str) {
    let folder = user.path(&format!("work/{name}"));
    user.git_init(&folder);
    std::fs::write(folder.join("README.md"), "app\n").unwrap();
    user.git(&folder, &["add", "."]);
    user.git(&folder, &["commit", "--quiet", "-m", "start"]);
    user.call("project.add", json!({"folder": folder, "name": name}))
        .unwrap();
}

fn entry_of(user: &User, name: &str) -> Value {
    user.call("vault.list", json!({})).unwrap()["entries"]
        .as_array()
        .unwrap()
        .iter()
        .find(|entry| entry["name"] == name)
        .unwrap_or_else(|| panic!("no entry {name}"))
        .clone()
}

/// The memory keyring refuses every store from here on: a call that wrote the secret again
/// would fail.
fn keyring_untouchable(user: &User) {
    let file = user.path("config/flottille/keyring.toml");
    let kept = std::fs::read_to_string(&file).unwrap();
    std::fs::write(&file, format!("fail_stores = 1000\n{kept}")).unwrap();
}

/// The entry `tracker`, the project app's worklog token and what the connection `jira_api` is
/// given.
fn both_uses(user: &User) -> Value {
    user.call(
        "vault.set",
        json!({"name": "tracker", "secret": SECRET, "username": "dev@example.com",
            "for": ["worklog:app", "connection:jira_api"]}),
    )
    .unwrap()
}

#[test]
fn an_entry_saved_with_one_use_reads_as_before() {
    let user = User::with_fake_agent();
    project(&user, "app");
    user.call(
        "vault.set",
        json!({"name": "tracker", "secret": SECRET, "for": "worklog:app"}),
    )
    .unwrap();

    let entry = entry_of(&user, "tracker");
    assert_eq!(entry["for"], "worklog:app", "{entry}");
    assert_eq!(entry["uses"], json!(["worklog:app"]), "{entry}");
    assert_eq!(entry["project"], "app", "{entry}");
    // Set again without a use, it keeps the one it has.
    user.call(
        "vault.set",
        json!({"name": "tracker", "description": "Logs time"}),
    )
    .unwrap();
    assert_eq!(entry_of(&user, "tracker")["uses"], json!(["worklog:app"]));
    // An unbound entry has no use, as before.
    user.call("vault.set", json!({"name": "notes", "secret": SECRET}))
        .unwrap();
    let notes = entry_of(&user, "notes");
    assert_eq!(notes["for"], Value::Null, "{notes}");
    assert_eq!(notes["uses"], json!([]), "{notes}");
}

#[test]
fn an_entry_bound_to_a_worklog_and_a_connection_is_listed_with_both() {
    let user = User::with_fake_agent();
    project(&user, "app");
    let set = both_uses(&user);
    assert_eq!(
        set["uses"],
        json!(["worklog:app", "connection:jira_api"]),
        "{set}"
    );
    // The worklog's keeps it its project's.
    assert_eq!(set["project"], "app", "{set}");
    assert_eq!(entry_of(&user, "tracker")["uses"], set["uses"]);
}

#[test]
fn a_third_use_is_refused_naming_the_two_it_has() {
    let user = User::with_fake_agent();
    project(&user, "app");
    both_uses(&user);

    let (_, refused) = user
        .call(
            "vault.set",
            json!({"name": "tracker", "secret": SECRET, "for": "connection:wiki"}),
        )
        .unwrap_err();
    for says in ["the worklog of the project app", "the connection jira_api"] {
        assert!(refused.contains(says), "{says}: {refused}");
    }
    assert!(!refused.contains(SECRET), "{refused}");
    assert_eq!(
        entry_of(&user, "tracker")["uses"],
        json!(["worklog:app", "connection:jira_api"])
    );
}

#[test]
fn a_use_that_shows_the_entry_to_another_project_is_refused_before_it_is_saved() {
    let user = User::with_fake_agent();
    project(&user, "app");
    project(&user, "web");
    both_uses(&user);

    let (_, refused) = user
        .call(
            "vault.set",
            json!({"name": "tracker", "for": ["worklog:app", "worklog:web"]}),
        )
        .unwrap_err();
    assert!(refused.contains("web"), "{refused}");
    assert_eq!(
        entry_of(&user, "tracker")["uses"],
        json!(["worklog:app", "connection:jira_api"]),
        "nothing saved"
    );
}

#[test]
fn the_user_unbinds_an_entry_without_typing_its_secret_again() {
    let user = User::with_fake_agent();
    project(&user, "app");
    both_uses(&user);
    keyring_untouchable(&user);

    // One use removed, then all of them: the metadata alone is rewritten.
    user.call(
        "vault.set",
        json!({"name": "tracker", "project": "app", "for": ["worklog:app"]}),
    )
    .unwrap();
    assert_eq!(entry_of(&user, "tracker")["uses"], json!(["worklog:app"]));
    user.call(
        "vault.set",
        json!({"name": "tracker", "project": "app", "for": []}),
    )
    .unwrap();
    let entry = entry_of(&user, "tracker");
    assert_eq!(entry["uses"], json!([]), "{entry}");
    assert_eq!(entry["for"], Value::Null, "{entry}");
    // And a use added back the same way.
    user.call(
        "vault.set",
        json!({"name": "tracker", "project": "app",
            "for": ["worklog:app", "connection:jira_api"]}),
    )
    .unwrap();
    assert_eq!(
        entry_of(&user, "tracker")["uses"],
        json!(["worklog:app", "connection:jira_api"])
    );
}

/// The connection `name` declared on the fake MCP server: it exists, and gives no tool.
fn connection(user: &User, name: &str) {
    let fake = Path::new(env!("CARGO_BIN_EXE_flottille")).with_file_name("flottille-fake-mcp");
    assert!(fake.exists(), "`cargo build -p flottille-fake-mcp` first");
    let script: PathBuf = user.path(&format!("{name}-script.json"));
    std::fs::write(
        &script,
        json!({"server": {"name": name, "version": "1.0.0"}, "tools": []}).to_string(),
    )
    .unwrap();
    user.call(
        "extension.set",
        json!({"name": "connections", "enabled": true}),
    )
    .unwrap();
    user.call(
        "connection.add",
        json!({"name": name, "about": format!("The {name} of the tests."),
            "command": [fake, "--script", script]}),
    )
    .unwrap();
}

#[test]
fn a_proposed_use_reads_as_a_text_when_each_side_has_one_at_most() {
    let user = User::with_fake_agent();
    user.fake_script(json!({"turns": [{"when": "start", "do": [{"say": "ready"}]}]}));
    project(&user, "app");
    connection(&user, "jira_api");
    // Unbound: a window of before several uses reads the change as it always did.
    user.call(
        "vault.set",
        json!({"name": "tracker", "secret": SECRET, "project": "app"}),
    )
    .unwrap();
    user.call("agent.run", json!({"project": "app", "message": "hello"}))
        .unwrap();
    let (url, authorization) = server_of(&user, 0);
    let mcp = Mcp::initialize(&url, &authorization);
    let answer = mcp.call(
        "vault",
        json!({"action": "propose", "name": "tracker", "for": "connection:jira_api",
            "why": "its REST API is reached through jira_api"}),
    );
    assert!(!answer.error, "{}", answer.text);
    let asks = user.call("vault.asks", json!({})).unwrap()["asks"].clone();
    assert_eq!(
        asks[0]["edit"]["for"],
        json!({"before": null, "after": "connection:jira_api"}),
        "{asks}"
    );
}

#[test]
fn an_agent_s_ask_adding_a_use_to_an_existing_entry_waits_for_the_user() {
    let user = User::with_fake_agent();
    user.fake_script(json!({"turns": [{"when": "start", "do": [{"say": "ready"}]}]}));
    project(&user, "app");
    connection(&user, "jira_api");
    user.call(
        "vault.set",
        json!({"name": "tracker", "secret": SECRET, "for": "worklog:app"}),
    )
    .unwrap();
    let run = user
        .call("agent.run", json!({"project": "app", "message": "hello"}))
        .unwrap();
    assert!(run["agent"]["id"].is_string());
    let (url, authorization) = server_of(&user, 0);
    let mcp = Mcp::initialize(&url, &authorization);

    let answer = mcp.call(
        "vault",
        json!({"action": "ask", "name": "tracker", "for": "connection:jira_api",
            "why": "the tracker's CLI is down: its REST API is reached through jira_api"}),
    );
    assert!(!answer.error, "{}", answer.text);
    assert!(answer.text.contains("held for the user"), "{}", answer.text);
    // Nothing is applied by itself: the entry keeps its one use until the user accepts.
    assert_eq!(entry_of(&user, "tracker")["uses"], json!(["worklog:app"]));
    let asks = user.call("vault.asks", json!({})).unwrap()["asks"].clone();
    let request = &asks[0];
    assert_eq!(
        request["edit"]["for"],
        json!({"before": ["worklog:app"], "after": ["worklog:app", "connection:jira_api"]}),
        "{request}"
    );
    keyring_untouchable(&user);
    user.call(
        "vault.ask_accept",
        json!({"ask": request["ask"].as_u64().unwrap()}),
    )
    .unwrap();
    assert_eq!(
        entry_of(&user, "tracker")["uses"],
        json!(["worklog:app", "connection:jira_api"])
    );
    assert!(!answer.text.contains("worklog"), "{}", answer.text);
}
