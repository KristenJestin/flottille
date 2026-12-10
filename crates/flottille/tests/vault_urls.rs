//! A vault entry holding several URLs (#1760, `docs/vault.md`, "An entry"): the same account signs
//! in on several addresses; everywhere the entry's URL is used, any of its URLs counts, and nothing
//! else. Against the real daemon with the fake ACP agent and the in-memory keyring the tests'
//! configuration chooses; no real agent, keyring or site is reached.

use crate::common;

use common::User;
use common::mcp::{Mcp, server_of};
use serde_json::{Value, json};

const SECRET: &str = "ss0-l0gin-passw0rd-dev";
const DEV: &str = "https://sso.example.com/realms/acme-dev/";
const STAGING: &str = "https://sso.example.com/realms/acme-staging/";

/// A project `app` over a throwaway repository.
fn project(user: &User) {
    let folder = user.path("work/app");
    user.git_init(&folder);
    std::fs::write(folder.join("README.md"), "app\n").unwrap();
    user.git(&folder, &["add", "."]);
    user.git(&folder, &["commit", "--quiet", "-m", "start"]);
    user.call("project.add", json!({"folder": folder, "name": "app"}))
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

/// A root agent of `app` and the client of its tools: the vault holds an entry, so the agent has
/// its tool.
fn agent(user: &User) -> Mcp {
    user.call(
        "vault.set",
        json!({"name": "notes", "secret": "n0tes-s3cret-key"}),
    )
    .unwrap();
    user.fake_script(json!({"turns": [{"when": "start", "do": [{"say": "ready"}]}]}));
    user.call("agent.run", json!({"project": "app", "message": "hello"}))
        .unwrap();
    let (url, authorization) = server_of(user, 0);
    Mcp::initialize(&url, &authorization)
}

#[test]
fn an_entry_saved_with_one_url_reads_as_before() {
    let user = User::with_fake_agent();
    user.call(
        "vault.set",
        json!({"name": "sso", "secret": SECRET, "url": DEV}),
    )
    .unwrap();
    let entry = entry_of(&user, "sso");
    assert_eq!(entry["url"], DEV, "{entry}");
    assert_eq!(entry["urls"], json!([DEV]), "{entry}");
    // Several, as a list: the first is the one a client that knows one shows.
    user.call("vault.set", json!({"name": "sso", "url": [DEV, STAGING]}))
        .unwrap();
    let entry = entry_of(&user, "sso");
    assert_eq!(entry["url"], DEV, "{entry}");
    assert_eq!(entry["urls"], json!([DEV, STAGING]), "{entry}");
    // None: no URL, as before.
    user.call("vault.set", json!({"name": "sso", "url": []}))
        .unwrap();
    let entry = entry_of(&user, "sso");
    assert_eq!(entry["url"], Value::Null, "{entry}");
    assert_eq!(entry["urls"], json!([]), "{entry}");
}

#[test]
fn each_url_is_checked_as_one_is() {
    let user = User::with_fake_agent();
    // A login's entry: its password would travel in clear to a URL of plain http elsewhere.
    let (_, refused) = user
        .call(
            "vault.set",
            json!({"name": "sso", "secret": SECRET, "for": "connection:browser",
                "url": [DEV, "http://sso.example.com/realms/acme-staging/"]}),
        )
        .unwrap_err();
    assert!(refused.contains("in clear"), "{refused}");
    assert!(refused.contains("sso.example.com"), "{refused}");
    assert!(!refused.contains(SECRET), "{refused}");
    user.call(
        "vault.set",
        json!({"name": "sso", "secret": SECRET, "for": "connection:browser",
            "url": [DEV, STAGING]}),
    )
    .unwrap();
}

#[test]
fn an_agent_s_ask_with_two_urls_makes_an_entry_with_both() {
    let user = User::with_fake_agent();
    project(&user);
    let mcp = agent(&user);
    let answer = mcp.call(
        "vault",
        json!({"action": "ask", "name": "sso", "url": [DEV, STAGING],
            "why": "the same test account signs in on dev and staging"}),
    );
    assert!(!answer.error, "{}", answer.text);
    let asks = user.call("vault.asks", json!({})).unwrap()["asks"].clone();
    let request = &asks[0];
    assert_eq!(request["urls"], json!([DEV, STAGING]), "{request}");
    assert_eq!(request["url"], DEV, "{request}");
    assert_eq!(request["host"], "sso.example.com", "{request}");
    // The form it opens saves them both.
    user.call(
        "vault.set",
        json!({"name": "sso", "secret": SECRET, "project": "app", "url": request["urls"]}),
    )
    .unwrap();
    assert_eq!(entry_of(&user, "sso")["urls"], json!([DEV, STAGING]));
    // The tool lists each.
    let listed = mcp.call("vault", json!({"action": "list"}));
    assert!(listed.text.contains(DEV), "{}", listed.text);
    assert!(listed.text.contains(STAGING), "{}", listed.text);
}

#[test]
fn an_agent_s_ask_adding_a_url_to_an_existing_entry_waits_for_the_user() {
    let user = User::with_fake_agent();
    project(&user);
    user.call(
        "vault.set",
        json!({"name": "sso", "secret": SECRET, "project": "app", "url": DEV}),
    )
    .unwrap();
    let mcp = agent(&user);
    let answer = mcp.call(
        "vault",
        json!({"action": "ask", "name": "sso", "url": STAGING,
            "why": "staging signs in with the same account"}),
    );
    assert!(!answer.error, "{}", answer.text);
    assert!(answer.text.contains("held for the user"), "{}", answer.text);
    assert_eq!(
        entry_of(&user, "sso")["urls"],
        json!([DEV]),
        "nothing applied"
    );
    let asks = user.call("vault.asks", json!({})).unwrap()["asks"].clone();
    let request = &asks[0];
    assert_eq!(
        request["edit"]["url"],
        json!({"before": [DEV], "after": [DEV, STAGING]}),
        "{request}"
    );
    user.call(
        "vault.ask_accept",
        json!({"ask": request["ask"].as_u64().unwrap()}),
    )
    .unwrap();
    assert_eq!(entry_of(&user, "sso")["urls"], json!([DEV, STAGING]));
}
