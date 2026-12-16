//! An agent proposes an edit of a vault entry the user accepts (#1307, `docs/vault.md`, "Proposing
//! an edit of an entry"): the request is the one of an asked entry, with each field changed said
//! as before → after; Accept applies it through the user's own Save, the secret kept; Dismiss
//! changes nothing; no mode applies it alone. Against the real daemon with the fake ACP agent and
//! the in-memory keyring the tests' configuration chooses; no real agent, keyring or site is
//! reached.

use crate::common;

use std::time::{Duration, Instant};

use common::User;
use common::mcp::{Mcp, server_of};
use flottille_core::store::Store;
use serde_json::{Value, json};

const SECRET: &str = "r3alm-l0gin-passw0rd";
const ROOT: &str = "https://id.example.invalid/realms/dev/";
const ACCOUNT: &str = "https://id.example.invalid/realms/dev/account";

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

/// The entry `example-dev-login`, saved by the user with the realm's root, which shows no form.
fn login_entry(user: &User, extra: Value) {
    let mut entry = json!({"name": "example-dev-login", "secret": SECRET,
        "description": "The test account of the dev realm", "url": ROOT,
        "username": "tester@example.invalid", "project": "app"});
    entry
        .as_object_mut()
        .unwrap()
        .extend(extra.as_object().unwrap().clone());
    user.call("vault.set", entry).unwrap();
}

/// A root agent of `app` and the client of its tools.
fn root_in(user: &User) -> (Mcp, String) {
    let opened = user.received_requests("session/new").len();
    let run = user
        .call("agent.run", json!({"project": "app", "message": "hello"}))
        .unwrap();
    let (url, authorization) = server_of(user, opened);
    (
        Mcp::initialize(&url, &authorization),
        run["agent"]["id"].as_str().unwrap().to_owned(),
    )
}

fn store(user: &User) -> Store {
    Store::open_read_only(&user.path("state/flottille/flottille.db")).unwrap()
}

fn eventually(what: &str, check: impl Fn() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(15);
    while !check() {
        assert!(Instant::now() < deadline, "{what} never happened");
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn asks(user: &User) -> Vec<Value> {
    user.call("vault.asks", json!({})).unwrap()["asks"]
        .as_array()
        .unwrap()
        .clone()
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

/// What the agent is handed once the user answered the request `number`.
fn told(user: &User, number: u64, agent: &str) -> String {
    let id = format!("vault-ask-{number}-{agent}");
    eventually("the delivery", || {
        store(user).delivery(&id).unwrap().is_some()
    });
    store(user).delivery(&id).unwrap().unwrap().body
}

/// The memory keyring refuses every store from here on: a call that wrote or replaced the secret
/// would fail.
fn keyring_untouchable(user: &User) {
    let file = user.path("config/flottille/keyring.toml");
    let kept = std::fs::read_to_string(&file).unwrap();
    std::fs::write(&file, format!("fail_stores = 1000\n{kept}")).unwrap();
}

/// No file of the daemon's (its store, its logs) holds `secret`.
fn nothing_holds(user: &User, secret: &str) {
    let mut folders = vec![user.path("state"), user.path("runtime")];
    while let Some(folder) = folders.pop() {
        for item in std::fs::read_dir(folder).into_iter().flatten().flatten() {
            let path = item.path();
            if path.is_dir() {
                folders.push(path);
            } else if let Ok(bytes) = std::fs::read(&path) {
                let found = bytes.windows(secret.len()).any(|w| w == secret.as_bytes());
                assert!(!found, "{} holds the secret", path.display());
            }
        }
    }
}

fn propose(mcp: &Mcp, fields: Value) -> common::mcp::Answer {
    let mut args = json!({"action": "propose", "name": "example-dev-login",
        "why": "the realm's root shows no login form; the form is under account"});
    args.as_object_mut()
        .unwrap()
        .extend(fields.as_object().unwrap().clone());
    mcp.call("vault", args)
}

#[test]
fn an_agent_proposes_a_new_url_for_an_entry_and_the_user_accepts_it() {
    let user = User::with_fake_agent().with_fake_acli();
    project(&user);
    login_entry(&user, json!({}));
    let (mcp, agent) = root_in(&user);

    let answer = propose(&mcp, json!({"url": ACCOUNT}));
    assert!(!answer.error, "{}", answer.text);
    // At once, held for the user: nothing waits, nothing is applied.
    assert!(answer.text.contains("held for the user"), "{}", answer.text);
    assert_eq!(entry_of(&user, "example-dev-login")["url"], ROOT);

    let open = asks(&user);
    assert_eq!(open.len(), 1, "{open:?}");
    let request = &open[0];
    assert_eq!(request["name"], "example-dev-login");
    assert_eq!(request["agent"], agent.as_str());
    assert_eq!(request["project"], "app");
    assert!(request["why"].as_str().unwrap().contains("no login form"));
    // Each field changed, before → after; the host the secret goes to, as the daemon reads it.
    assert_eq!(
        request["edit"],
        json!({"url": {"before": ROOT, "after": ACCOUNT}}),
        "{request}"
    );
    assert_eq!(request["host"], "id.example.invalid", "{request}");
    // The inbox says it is a proposed edit, not a new entry.
    let inbox = user.call("inbox.list", json!({})).unwrap();
    let text = inbox["entries"]
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["kind"] == "vault")
        .unwrap_or_else(|| panic!("no inbox entry: {inbox}"))["text"]
        .as_str()
        .unwrap()
        .to_owned();
    assert!(
        text.contains("proposes an edit of the vault entry example-dev-login"),
        "{text}"
    );

    // Accept applies it in one action: the keyring is neither written nor read.
    keyring_untouchable(&user);
    let number = request["ask"].as_u64().unwrap();
    user.call("vault.ask_accept", json!({"ask": number}))
        .unwrap();
    let entry = entry_of(&user, "example-dev-login");
    assert_eq!(entry["url"], ACCOUNT);
    // What the proposal did not name is kept.
    assert_eq!(entry["username"], "tester@example.invalid");
    assert_eq!(entry["description"], "The test account of the dev realm");
    assert_eq!(entry["project"], "app");
    assert!(asks(&user).is_empty(), "answered, not open");

    let body = told(&user, number, &agent);
    assert!(
        body.contains(
            "the user accepted your proposed edit of the vault entry `example-dev-login`"
        ),
        "{body}"
    );
    assert!(!body.contains(SECRET), "{body}");
    nothing_holds(&user, SECRET);
}

#[test]
fn a_proposal_never_changes_the_secret() {
    let user = User::with_fake_agent().with_fake_acli();
    project(&user);
    login_entry(&user, json!({}));
    let (mcp, _) = root_in(&user);

    // The schema has no field for a secret, and one given anyway is refused, never repeated.
    let tool = mcp
        .tools()
        .into_iter()
        .find(|tool| tool["name"] == "vault")
        .unwrap();
    assert!(
        tool["inputSchema"]["properties"].get("secret").is_none(),
        "{tool}"
    );
    const OTHER: &str = "an0ther-s3cret-proposed";
    let refused = propose(&mcp, json!({"secret": OTHER}));
    assert!(refused.error, "{}", refused.text);
    assert!(!refused.text.contains(OTHER), "{}", refused.text);
    assert!(asks(&user).is_empty());

    // A field that is not the entry's metadata an agent may change is refused too, and a
    // proposal that changes nothing is no proposal.
    for fields in [json!({"shared_from": "pc"}), json!({})] {
        let refused = propose(&mcp, fields.clone());
        assert!(refused.error, "{fields}: {}", refused.text);
    }
    assert!(asks(&user).is_empty());

    // An accepted proposal of every field the agent may change never reaches the keyring.
    let answer = propose(
        &mcp,
        json!({"url": ACCOUNT, "username": "qa@example.invalid",
            "description": "The QA account of the dev realm", "project": "every"}),
    );
    assert!(!answer.error, "{}", answer.text);
    keyring_untouchable(&user);
    let number = asks(&user)[0]["ask"].as_u64().unwrap();
    user.call("vault.ask_accept", json!({"ask": number}))
        .unwrap();
    let entry = entry_of(&user, "example-dev-login");
    assert_eq!(entry["username"], "qa@example.invalid");
    assert!(entry["project"].is_null(), "every project's: {entry}");
    nothing_holds(&user, SECRET);
    // The text an agent wrote is its own, recorded with its call as any argument is; what matters
    // is that the vault took nothing of it.
    let listed = user.call("vault.list", json!({})).unwrap().to_string();
    assert!(!listed.contains(OTHER), "{listed}");
}

#[test]
fn a_dismissed_proposal_changes_nothing() {
    let user = User::with_fake_agent().with_fake_acli();
    project(&user);
    login_entry(&user, json!({}));
    let (mcp, agent) = root_in(&user);
    let before = entry_of(&user, "example-dev-login");

    let answer = propose(
        &mcp,
        json!({"url": ACCOUNT, "username": "qa@example.invalid"}),
    );
    assert!(!answer.error, "{}", answer.text);
    let number = asks(&user)[0]["ask"].as_u64().unwrap();
    user.call("vault.ask_dismiss", json!({"ask": number}))
        .unwrap();

    assert_eq!(entry_of(&user, "example-dev-login"), before);
    assert!(asks(&user).is_empty());
    // Dismissed, it is accepted no more.
    assert!(
        user.call("vault.ask_accept", json!({"ask": number}))
            .is_err()
    );
    assert_eq!(entry_of(&user, "example-dev-login"), before);
    let body = told(&user, number, &agent);
    assert!(
        body.contains(
            "the user dismissed your proposed edit of the vault entry `example-dev-login`"
        ),
        "{body}"
    );
}

#[test]
fn a_proposal_in_full_mode_still_waits_for_the_user() {
    let user = User::with_fake_agent().with_fake_acli();
    project(&user);
    login_entry(&user, json!({}));
    let (mcp, agent) = root_in(&user);
    user.call("agent.mode", json!({"agent": agent, "mode": "full"}))
        .unwrap();

    let answer = propose(&mcp, json!({"url": ACCOUNT}));
    assert!(!answer.error, "{}", answer.text);
    assert!(answer.text.contains("held for the user"), "{}", answer.text);
    // Nothing is applied alone, Full included: the request waits, the entry is as it was.
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(entry_of(&user, "example-dev-login")["url"], ROOT);
    assert_eq!(asks(&user).len(), 1);
    // A second proposal for the entry while one waits is refused: one proposal a name.
    let again = propose(&mcp, json!({"username": "qa@example.invalid"}));
    assert!(again.error, "{}", again.text);
    assert_eq!(asks(&user).len(), 1);
}

#[test]
fn a_proposal_that_moves_the_host_is_checked_as_a_hand_edit() {
    let user = User::with_fake_agent().with_fake_acli();
    project(&user);
    // A login's entry: the browser types its password at its URL.
    login_entry(&user, json!({"for": "connection:browser"}));
    let (mcp, _) = root_in(&user);

    // What the user's own Save refuses (plain http to another machine, for a login) is refused
    // the same before the user is asked: its password would travel in clear to that host. (The
    // tool's words name no use: an agent is never told what an entry is bound to.)
    let plain = "http://id.example.invalid/realms/dev/account";
    let (_, by_hand) = user
        .call(
            "vault.set",
            json!({"name": "example-dev-login", "url": plain}),
        )
        .unwrap_err();
    let refused = propose(&mcp, json!({"url": plain}));
    assert!(refused.error, "{}", refused.text);
    for said in [&by_hand, &refused.text] {
        for says in ["id.example.invalid", "in clear", "https"] {
            assert!(said.contains(says), "{says}: {said}");
        }
    }
    assert!(!refused.text.contains("browser"), "{}", refused.text);
    assert!(asks(&user).is_empty());

    // A new host the Save takes is said: the card names where the secret will go.
    let moved = "https://login.example.invalid/realms/dev/account";
    let answer = propose(&mcp, json!({"url": moved}));
    assert!(!answer.error, "{}", answer.text);
    let request = asks(&user)[0].clone();
    assert_eq!(request["host"], "login.example.invalid", "{request}");
    assert_eq!(request["for"], "connection:browser", "{request}");

    // Accept goes through the Save's checks again: the entry removed meanwhile is not made anew
    // from a proposal (it would have no secret).
    let number = request["ask"].as_u64().unwrap();
    user.call(
        "vault.remove",
        json!({"name": "example-dev-login", "confirmed": true}),
    )
    .unwrap();
    let (_, refused) = user
        .call("vault.ask_accept", json!({"ask": number}))
        .unwrap_err();
    assert!(refused.contains("needs its secret"), "{refused}");
    assert!(
        user.call("vault.list", json!({})).unwrap()["entries"]
            .as_array()
            .unwrap()
            .is_empty()
    );
}

/// A second entry, `example-dev-login-2`: the same account's login on the staging realm.
const STAGING: &str = "https://id.example.invalid/realms/staging/";

fn second_entry(user: &User, secret: &str, extra: Value) {
    let mut entry = json!({"name": "example-dev-login-2", "secret": secret,
        "url": STAGING, "project": "app"});
    entry
        .as_object_mut()
        .unwrap()
        .extend(extra.as_object().unwrap().clone());
    user.call("vault.set", entry).unwrap();
}

/// The vault's entries by name.
fn names(user: &User) -> Vec<String> {
    user.call("vault.list", json!({})).unwrap()["entries"]
        .as_array()
        .unwrap()
        .iter()
        .map(|entry| entry["name"].as_str().unwrap().to_owned())
        .collect()
}

/// The open request, accepted by the user: its number.
fn accept_the_one(user: &User) -> u64 {
    let open = asks(user);
    assert_eq!(open.len(), 1, "{open:?}");
    let number = open[0]["ask"].as_u64().unwrap();
    user.call("vault.ask_accept", json!({"ask": number}))
        .unwrap();
    number
}

/// `notes`, a connection whose server is given `entry` in a header. It stays off: nothing
/// reaches it.
fn notes_naming(user: &User, entry: &str) {
    user.call(
        "connection.add",
        json!({"name": "notes", "about": "The user's notes.", "enabled": false,
            "url": "https://notes.example.invalid/mcp",
            "secrets": [{"in": "header", "name": "Authorization", "prefix": "Bearer ",
                "entry": entry}]}),
    )
    .unwrap();
}

fn connection_entries(user: &User) -> String {
    user.call("connection.list", json!({})).unwrap()["connections"].to_string()
}

#[test]
fn an_agent_proposes_a_group_and_the_user_accepts_it() {
    let user = User::with_fake_agent().with_fake_acli();
    project(&user);
    login_entry(&user, json!({}));
    let (mcp, agent) = root_in(&user);

    let answer = propose(&mcp, json!({"group": "Dev SSO"}));
    assert!(!answer.error, "{}", answer.text);
    let request = asks(&user)[0].clone();
    assert_eq!(
        request["edit"],
        json!({"group": {"before": null, "after": "Dev SSO"}}),
        "{request}"
    );
    let number = accept_the_one(&user);
    assert_eq!(entry_of(&user, "example-dev-login")["group"], "Dev SSO");
    told(&user, number, &agent);

    // An empty text clears it.
    let answer = propose(&mcp, json!({"group": ""}));
    assert!(!answer.error, "{}", answer.text);
    accept_the_one(&user);
    assert!(entry_of(&user, "example-dev-login")["group"].is_null());
}

#[test]
fn an_agent_proposes_one_more_url_and_the_entry_keeps_both() {
    let user = User::with_fake_agent().with_fake_acli();
    project(&user);
    login_entry(&user, json!({}));
    let (mcp, _) = root_in(&user);

    // An address in clear to another machine is refused as an ask refuses it.
    let refused = propose(
        &mcp,
        json!({"add_url": "http://other.example.invalid/login"}),
    );
    assert!(refused.error, "{}", refused.text);
    assert!(refused.text.contains("in clear"), "{}", refused.text);
    // An address the entry does not have cannot be removed.
    let refused = propose(&mcp, json!({"remove_url": STAGING}));
    assert!(refused.error, "{}", refused.text);
    assert!(asks(&user).is_empty());

    let answer = propose(
        &mcp,
        json!({"add_url": "https://login.example.invalid/dev"}),
    );
    assert!(!answer.error, "{}", answer.text);
    let request = asks(&user)[0].clone();
    assert_eq!(
        request["edit"]["url"]["after"],
        json!([ROOT, "https://login.example.invalid/dev"]),
        "{request}"
    );
    // Each host a new address sends the secret to.
    assert_eq!(
        request["hosts"],
        json!(["login.example.invalid"]),
        "{request}"
    );
    accept_the_one(&user);
    assert_eq!(
        entry_of(&user, "example-dev-login")["urls"],
        json!([ROOT, "https://login.example.invalid/dev"])
    );

    // And one removed.
    let answer = propose(&mcp, json!({"remove_url": ROOT}));
    assert!(!answer.error, "{}", answer.text);
    accept_the_one(&user);
    assert_eq!(
        entry_of(&user, "example-dev-login")["urls"],
        json!(["https://login.example.invalid/dev"])
    );
}

#[test]
fn an_agent_proposes_to_remove_an_entry_a_connection_uses() {
    let user = User::with_fake_agent().with_fake_acli();
    project(&user);
    login_entry(&user, json!({"project": null}));
    notes_naming(&user, "example-dev-login");
    let (mcp, agent) = root_in(&user);

    let answer = mcp.call(
        "vault",
        json!({"action": "propose_remove", "name": "example-dev-login",
            "why": "a duplicate of the staging login"}),
    );
    assert!(!answer.error, "{}", answer.text);
    assert!(answer.text.contains("held for the user"), "{}", answer.text);
    let request = asks(&user)[0].clone();
    assert_eq!(request["proposal"], "remove", "{request}");
    // The card says what uses it, the agent never.
    assert_eq!(
        request["used_by"],
        json!(["the connection notes"]),
        "{request}"
    );
    assert!(!answer.text.contains("notes"), "{}", answer.text);

    let number = request["ask"].as_u64().unwrap();
    let (_, refused) = user
        .call("vault.ask_accept", json!({"ask": number}))
        .unwrap_err();
    assert!(refused.contains("the connection notes"), "{refused}");
    assert_eq!(names(&user), ["example-dev-login"]);
    // Still open, for Dismiss.
    assert_eq!(asks(&user).len(), 1);
    user.call("vault.ask_dismiss", json!({"ask": number}))
        .unwrap();
    let body = told(&user, number, &agent);
    assert!(body.contains("dismissed"), "{body}");
}

#[test]
fn an_agent_proposes_to_remove_an_unused_entry_and_the_user_accepts_it() {
    let user = User::with_fake_agent().with_fake_acli();
    project(&user);
    login_entry(&user, json!({"group": "Dev SSO"}));
    let (mcp, agent) = root_in(&user);

    let answer = mcp.call(
        "vault",
        json!({"action": "propose_remove", "name": "example-dev-login",
            "why": "no realm of that name is left"}),
    );
    assert!(!answer.error, "{}", answer.text);
    let request = asks(&user)[0].clone();
    // What the card says of the entry.
    assert_eq!(request["group"], "Dev SSO", "{request}");
    assert_eq!(request["urls"], json!([ROOT]), "{request}");
    assert_eq!(request["username"], "tester@example.invalid", "{request}");
    assert_eq!(request["used_by"], json!([]), "{request}");

    let number = accept_the_one(&user);
    assert!(names(&user).is_empty());
    // Its secret is gone with it: an edit of that name has none to keep.
    let (_, refused) = user
        .call(
            "vault.set",
            json!({"name": "example-dev-login", "url": ROOT}),
        )
        .unwrap_err();
    assert!(refused.contains("needs its secret"), "{refused}");
    let body = told(&user, number, &agent);
    assert!(
        body.contains("the user accepted your proposed removal of the vault entry"),
        "{body}"
    );
    nothing_holds(&user, SECRET);
}

#[test]
fn an_agent_proposes_a_merge_of_two_entries_of_the_same_secret() {
    let user = User::with_fake_agent().with_fake_acli();
    project(&user);
    login_entry(&user, json!({"for": "connection:browser"}));
    second_entry(
        &user,
        SECRET,
        json!({"group": "Dev SSO", "for": "connection:browser_qa"}),
    );
    let (mcp, agent) = root_in(&user);

    let answer = mcp.call(
        "vault",
        json!({"action": "propose_merge", "keep": "example-dev-login",
            "remove": "example-dev-login-2", "why": "one account, one entry per realm"}),
    );
    assert!(!answer.error, "{}", answer.text);
    // Whether the secrets are the same is the user's alone to read.
    for never in ["same", "differ", SECRET] {
        assert!(
            !answer.text.to_lowercase().contains(never),
            "{never}: {}",
            answer.text
        );
    }
    let request = asks(&user)[0].clone();
    assert_eq!(request["proposal"], "merge", "{request}");
    assert_eq!(request["name"], "example-dev-login", "{request}");
    assert_eq!(request["remove"], "example-dev-login-2", "{request}");
    assert_eq!(request["same_secret"], true, "{request}");
    assert_eq!(
        request["edit"]["url"]["after"],
        json!([ROOT, STAGING]),
        "{request}"
    );
    assert_eq!(request["edit"]["group"]["after"], "Dev SSO", "{request}");

    // A merge counts for both entries: neither takes another proposal.
    for name in ["example-dev-login", "example-dev-login-2"] {
        let again = mcp.call(
            "vault",
            json!({"action": "propose", "name": name, "why": "w", "group": "Other"}),
        );
        assert!(again.error, "{name}: {}", again.text);
    }

    let number = accept_the_one(&user);
    assert_eq!(names(&user), ["example-dev-login"]);
    let kept = entry_of(&user, "example-dev-login");
    assert_eq!(kept["urls"], json!([ROOT, STAGING]), "{kept}");
    assert_eq!(
        kept["uses"],
        json!(["connection:browser", "connection:browser_qa"]),
        "{kept}"
    );
    assert_eq!(kept["group"], "Dev SSO", "{kept}");
    let body = told(&user, number, &agent);
    assert!(body.contains("accepted your proposed merge"), "{body}");
    for never in ["same", "differ"] {
        assert!(!body.contains(never), "{never}: {body}");
    }
    nothing_holds(&user, SECRET);
}

#[test]
fn a_merge_of_two_secrets_that_differ_says_so_and_keeps_keep_s() {
    let site = Site::start();
    let user = User::with_fake_agent()
        .with_fake_acli()
        .with_env("FLOTTILLE_TEST_WEB_OPEN", &site.addr.to_string());
    project(&user);
    // No username: the site is given the secret alone, as a bearer token.
    login_entry(
        &user,
        json!({"username": null, "url": [ROOT, site.url("/")]}),
    );
    second_entry(&user, "an0ther-st4ging-passw0rd", json!({}));
    let (mcp, _) = root_in(&user);

    let answer = mcp.call(
        "vault",
        json!({"action": "propose_merge", "keep": "example-dev-login",
            "remove": "example-dev-login-2", "why": "one account"}),
    );
    assert!(!answer.error, "{}", answer.text);
    assert_eq!(asks(&user)[0]["same_secret"], false);
    accept_the_one(&user);
    assert_eq!(names(&user), ["example-dev-login"]);
    // keep's secret is the one the merged entry signs in with.
    assert_eq!(
        signs_with(&user, &site, "example-dev-login"),
        format!("Bearer {SECRET}")
    );
    // A merge onto itself, or of an entry the project does not see, is refused.
    let refused = mcp.call(
        "vault",
        json!({"action": "propose_merge", "keep": "example-dev-login",
            "remove": "example-dev-login", "why": "w"}),
    );
    assert!(refused.error, "{}", refused.text);
    nothing_holds(&user, "an0ther-st4ging-passw0rd");
}

#[test]
fn an_agent_proposes_a_rename_and_every_reference_follows() {
    let site = Site::start();
    let user = User::with_fake_agent()
        .with_fake_acli()
        .with_env("FLOTTILLE_TEST_WEB_OPEN", &site.addr.to_string());
    project(&user);
    login_entry(
        &user,
        json!({"project": null, "username": null, "url": [ROOT, site.url("/")]}),
    );
    second_entry(&user, "an0ther-st4ging-passw0rd", json!({}));
    notes_naming(&user, "example-dev-login");
    let (mcp, agent) = root_in(&user);

    // A name taken, or one an entry cannot have, is refused before the user is asked.
    for taken in ["example-dev-login-2", "no spaces", ""] {
        let refused = propose(&mcp, json!({"rename": taken}));
        assert!(refused.error, "{taken}: {}", refused.text);
    }
    assert!(asks(&user).is_empty());

    let answer = propose(&mcp, json!({"rename": "dev-realm-login"}));
    assert!(!answer.error, "{}", answer.text);
    assert_eq!(
        asks(&user)[0]["edit"]["name"],
        json!({"before": "example-dev-login", "after": "dev-realm-login"})
    );
    let number = accept_the_one(&user);
    assert_eq!(names(&user), ["dev-realm-login", "example-dev-login-2"]);
    let entry = entry_of(&user, "dev-realm-login");
    assert_eq!(entry["url"], ROOT);
    // The secret is under the new name: a tool given it signs in with it.
    assert_eq!(
        signs_with(&user, &site, "dev-realm-login"),
        format!("Bearer {SECRET}")
    );
    // The connection names the new name.
    let declared = connection_entries(&user);
    assert!(declared.contains("dev-realm-login"), "{declared}");
    assert!(!declared.contains("\"example-dev-login\""), "{declared}");
    // The old name holds no secret any more: it is no entry.
    let (_, refused) = user
        .call(
            "vault.set",
            json!({"name": "example-dev-login", "url": ROOT}),
        )
        .unwrap_err();
    assert!(refused.contains("needs its secret"), "{refused}");
    let body = told(&user, number, &agent);
    assert!(body.contains("dev-realm-login"), "{body}");
    nothing_holds(&user, SECRET);
}

/// A local API that answers every request, the `Authorization` each one carried kept in order.
struct Site {
    addr: std::net::SocketAddr,
    authorizations: std::sync::Arc<std::sync::Mutex<Vec<String>>>,
}

impl Site {
    fn start() -> Site {
        use std::io::{BufRead, BufReader, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let authorizations = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let kept = authorizations.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { return };
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let mut authorization = String::new();
                loop {
                    let mut header = String::new();
                    if reader.read_line(&mut header).unwrap_or(0) == 0 || header == "\r\n" {
                        break;
                    }
                    if let Some((name, value)) = header.trim_end().split_once(':')
                        && name.eq_ignore_ascii_case("authorization")
                    {
                        authorization = value.trim().to_owned();
                    }
                }
                kept.lock().unwrap().push(authorization);
                let body = "{}";
                let _ = write!(
                    stream,
                    "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\n\
                     connection: close\r\n\r\n{body}",
                    body.len()
                );
            }
        });
        Site {
            addr,
            authorizations,
        }
    }

    fn url(&self, path: &str) -> String {
        format!("http://{}{path}", self.addr)
    }
}

/// What the site is sent when a session's `web read` signs in with the entry `entry`: read from
/// a new session whose user names the address, the secret itself never seen by the test.
fn signs_with(user: &User, site: &Site, entry: &str) -> String {
    let url = site.url("/api/me");
    let opened = user.received_requests("session/new").len();
    user.call(
        "agent.run",
        json!({"project": "app", "message": format!("read {url}")}),
    )
    .unwrap();
    let (server, authorization) = server_of(user, opened);
    let mcp = Mcp::initialize(&server, &authorization);
    let read = mcp.call("web", json!({"action": "read", "url": url, "entry": entry}));
    assert!(!read.error, "{}", read.text);
    site.authorizations
        .lock()
        .unwrap()
        .last()
        .cloned()
        .unwrap_or_default()
}
