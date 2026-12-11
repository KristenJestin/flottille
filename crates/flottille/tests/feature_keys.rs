//! A feature's key lives in its settings, the vault holds what is lent (#1808, `docs/vault.md`,
//! "Feature keys"): the tracker's token is set in the tracker's settings and kept in the keyring
//! as a key of that feature, never a vault entry; the vault lists it read-only; an entry of the
//! worklog's alone becomes the key at the upgrade. Jira is a fake HTTP server on this machine, the
//! keyring the daemon's memory: no test reaches a site or the user's keyring.

use crate::common;

use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use base64::Engine as _;
use common::User;
use common::mcp::{Answer, Mcp, server_of};
use flottille_core::store::{Store, now_ms};
use flottille_core::vault::Entry;
use serde_json::{Value, json};

const SITE: &str = "example.atlassian.net";
const SECRET: &str = "tr4cker-key-never-shown";
const ACCOUNT: &str = "dev@example.com";
const BASE: &str = "FLOTTILLE_TEST_JIRA_BASE";
const TRACKER: &str = "tracker:app";

/// A Jira that accepts every worklog and keeps the authorization of each request.
struct Jira {
    base: String,
    authorizations: Arc<Mutex<Vec<String>>>,
}

impl Jira {
    fn accepting() -> Jira {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let authorizations = Arc::new(Mutex::new(Vec::new()));
        let kept = authorizations.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { return };
                let mut raw = Vec::new();
                let mut chunk = [0u8; 4096];
                let (head, mut rest) = loop {
                    let read = stream.read(&mut chunk).unwrap_or(0);
                    raw.extend_from_slice(&chunk[..read]);
                    if let Some(at) = raw.windows(4).position(|w| w == b"\r\n\r\n") {
                        break (
                            String::from_utf8_lossy(&raw[..at]).into_owned(),
                            raw[at + 4..].to_vec(),
                        );
                    }
                    if read == 0 {
                        return;
                    }
                };
                let header = |name: &str| {
                    head.lines()
                        .filter_map(|line| line.split_once(':'))
                        .find(|(key, _)| key.eq_ignore_ascii_case(name))
                        .map(|(_, value)| value.trim().to_owned())
                        .unwrap_or_default()
                };
                let length: usize = header("content-length").parse().unwrap_or(0);
                while rest.len() < length {
                    let read = stream.read(&mut chunk).unwrap_or(0);
                    if read == 0 {
                        break;
                    }
                    rest.extend_from_slice(&chunk[..read]);
                }
                kept.lock().unwrap().push(header("authorization"));
                let said = json!({"id": "10042"}).to_string();
                let _ = stream.write_all(
                    format!(
                        "HTTP/1.1 201 Created\r\nContent-Type: application/json\r\n\
                         Content-Length: {}\r\nConnection: close\r\n\r\n{said}",
                        said.len()
                    )
                    .as_bytes(),
                );
            }
        });
        Jira {
            base,
            authorizations,
        }
    }

    fn authorizations(&self) -> Vec<String> {
        self.authorizations.lock().unwrap().clone()
    }
}

fn user(jira: &Jira) -> User {
    User::with_fake_agent()
        .with_fake_acli()
        .with_env(BASE, &jira.base)
}

/// A project `app` over a throwaway repository, its tracker Jira on `SITE`.
fn project(user: &User) {
    let folder = user.path("work/app");
    user.git_init(&folder);
    std::fs::write(folder.join("README.md"), "app\n").unwrap();
    user.git(&folder, &["add", "."]);
    user.git(&folder, &["commit", "--quiet", "-m", "start"]);
    user.call("project.add", json!({"folder": folder, "name": "app"}))
        .unwrap();
    user.call(
        "project.set_settings",
        json!({"name": "app",
            "tracker": {"kind": "jira", "site": SITE, "projects": ["ABC"]}}),
    )
    .unwrap();
}

/// The tracker's key of `app`, set as its settings set it.
fn tracker_key(user: &User) {
    user.call(
        "key.set",
        json!({"feature": TRACKER, "account": ACCOUNT, "secret": SECRET}),
    )
    .unwrap();
}

fn basic() -> String {
    format!(
        "Basic {}",
        base64::engine::general_purpose::STANDARD.encode(format!("{ACCOUNT}:{SECRET}"))
    )
}

fn root_in(user: &User) -> Mcp {
    let opened = user.received_requests("session/new").len();
    user.call("agent.run", json!({"project": "app", "message": "hello"}))
        .unwrap();
    let (url, authorization) = server_of(user, opened);
    Mcp::initialize(&url, &authorization)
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

/// `tickets log_time` on ABC-1, allowed by the user: what the agent is handed.
fn logged(user: &User, mcp: &Mcp) -> String {
    let answer: Answer = mcp.call(
        "tickets",
        json!({"action": "log_time", "ticket": "ABC-1", "duration": "1h"}),
    );
    assert!(!answer.error, "{}", answer.text);
    let number: u64 = answer
        .text
        .strip_prefix("Waiting for the user's approval, request #")
        .and_then(|rest| rest.split_once('.'))
        .map(|(number, _)| number.parse().unwrap())
        .unwrap_or_else(|| panic!("not held: {}", answer.text));
    user.call("approval.approve", json!({"number": number}))
        .unwrap();
    let id = format!("approval-{number}");
    eventually("the answer", || {
        store(user).delivery(&id).unwrap().is_some()
    });
    store(user).delivery(&id).unwrap().unwrap().body
}

fn keys(user: &User) -> Vec<Value> {
    user.call("key.list", json!({})).unwrap()["keys"]
        .as_array()
        .unwrap()
        .clone()
}

fn entries(user: &User) -> Vec<Value> {
    user.call("vault.list", json!({})).unwrap()["entries"]
        .as_array()
        .unwrap()
        .clone()
}

/// The vault as a version before #1808 left it: the entry `name`, bound to `uses`, its secret in
/// the keyring, and the project's file naming it as `worklog_token`. Written while the daemon is
/// stopped; the next call starts it again, which upgrades.
fn before_the_upgrade(user: &User, name: &str, uses: &[&str]) {
    user.run(&["daemon", "stop"]);
    let file = user.path("config/flottille/projects/app.toml");
    let text = std::fs::read_to_string(&file).unwrap();
    assert!(text.contains("[tracker]"), "{text}");
    std::fs::write(
        &file,
        text.replace(
            "[tracker]\n",
            &format!("[tracker]\nworklog_token = \"{name}\"\n"),
        ),
    )
    .unwrap();
    let mut kept = Store::open(&user.path("state/flottille/flottille.db")).unwrap();
    kept.put_vault_entry(&Entry {
        name: name.into(),
        description: None,
        urls: Vec::new(),
        username: Some(ACCOUNT.into()),
        project: Some("app".into()),
        updated_at: now_ms(),
        bound: uses.iter().map(|u| u.to_string()).collect(),
        shared_from: None,
    })
    .unwrap();
    drop(kept);
    std::fs::write(
        user.path("config/flottille/keyring.toml"),
        format!("backend = \"memory\"\n[kept]\n{name} = \"{SECRET}\"\n"),
    )
    .unwrap();
}

/// The files under `dir` whose bytes hold `needle`.
fn files_holding(dir: &Path, needle: &str) -> Vec<PathBuf> {
    let mut found = Vec::new();
    let mut folders = vec![dir.to_path_buf()];
    while let Some(folder) = folders.pop() {
        for item in std::fs::read_dir(folder).into_iter().flatten().flatten() {
            let path = item.path();
            if path.is_dir() {
                folders.push(path);
            } else if std::fs::read(&path)
                .is_ok_and(|bytes| bytes.windows(needle.len()).any(|w| w == needle.as_bytes()))
            {
                found.push(path);
            }
        }
    }
    found
}

#[test]
fn the_tracker_s_token_is_set_in_the_tracker_s_settings_and_works_for_the_worklog() {
    let jira = Jira::accepting();
    let user = user(&jira);
    project(&user);
    let mcp = root_in(&user);

    // Missing, the refusal sends the user to the tracker's settings, not to the vault.
    let missing = mcp.call(
        "tickets",
        json!({"action": "log_time", "ticket": "ABC-1", "duration": "1h"}),
    );
    assert!(missing.error, "{}", missing.text);
    assert!(
        missing.text.contains("Settings, Tracker") && missing.text.contains("key"),
        "{}",
        missing.text
    );
    assert_eq!(keys(&user)[0]["state"], "missing");

    tracker_key(&user);
    let listed = keys(&user);
    assert_eq!(listed.len(), 1, "{listed:?}");
    assert_eq!(listed[0]["feature"], TRACKER);
    assert_eq!(listed[0]["account"], ACCOUNT);
    assert_eq!(listed[0]["state"], "set");

    let done = logged(&user, &mcp);
    assert!(done.contains("10042"), "{done}");
    assert_eq!(jira.authorizations(), [basic()]);
    // A key is never short: it is masked as a vault value is.
    let short = user
        .call(
            "key.set",
            json!({"feature": TRACKER, "account": ACCOUNT, "secret": "abc"}),
        )
        .unwrap_err();
    assert!(short.1.contains("6 characters"), "{short:?}");
    // A feature Flottille does not have holds no key.
    let unknown = user
        .call(
            "key.set",
            json!({"feature": "nowhere:app", "secret": SECRET}),
        )
        .unwrap_err();
    assert!(!unknown.1.contains(SECRET), "{unknown:?}");
}

#[test]
fn the_vault_s_list_holds_no_feature_key_its_section_lists_it_read_only_with_its_link() {
    let jira = Jira::accepting();
    let user = user(&jira);
    project(&user);
    tracker_key(&user);

    assert!(entries(&user).is_empty(), "{:?}", entries(&user));
    let listed = keys(&user);
    assert_eq!(listed[0]["said"], "The tracker of the project app");
    // Its link opens its setting: the project's Settings, its tracker.
    assert_eq!(
        listed[0]["setting"],
        json!({"project": "app", "at": "tracker"})
    );
    assert!(listed[0].get("secret").is_none(), "{listed:?}");

    // Nothing of a feature's own goes into the vault: a worklog is no use of an entry.
    let refused = user
        .call(
            "vault.set",
            json!({"name": "jira-time", "secret": SECRET, "username": ACCOUNT,
                "for": "worklog:app"}),
        )
        .unwrap_err();
    assert!(refused.1.contains("Settings, Tracker"), "{refused:?}");
    assert!(entries(&user).is_empty());

    // Removed from its setting, it is missing again.
    user.call("key.remove", json!({"feature": TRACKER}))
        .unwrap();
    assert_eq!(keys(&user)[0]["state"], "missing");
}

#[test]
fn an_entry_bound_only_to_a_project_s_worklog_becomes_that_project_s_tracker_key_after_the_upgrade()
{
    let jira = Jira::accepting();
    let user = user(&jira);
    project(&user);
    before_the_upgrade(&user, "jira-time", &["worklog:app"]);

    // The entry is gone from the vault, the key there, without the secret being typed again.
    assert!(entries(&user).is_empty(), "{:?}", entries(&user));
    let listed = keys(&user);
    assert_eq!(listed[0]["state"], "set", "{listed:?}");
    assert_eq!(listed[0]["account"], ACCOUNT);
    // Said once in the window: until it is told, the key says what it was moved from.
    assert_eq!(listed[0]["moved_from"], "jira-time");
    let mcp = root_in(&user);
    logged(&user, &mcp);
    assert_eq!(jira.authorizations(), [basic()]);

    user.call("key.told", json!({"feature": TRACKER})).unwrap();
    assert!(keys(&user)[0].get("moved_from").is_none_or(Value::is_null));
    // A second start moves nothing again.
    user.run(&["daemon", "stop"]);
    assert_eq!(keys(&user)[0]["state"], "set");
    assert!(entries(&user).is_empty());
}

#[test]
fn an_entry_bound_to_a_worklog_and_a_connection_stays_in_the_vault_and_the_worklog_still_works() {
    let jira = Jira::accepting();
    let user = user(&jira);
    project(&user);
    before_the_upgrade(&user, "jira-time", &["worklog:app", "connection:jira_api"]);

    let kept = entries(&user);
    assert_eq!(kept.len(), 1, "{kept:?}");
    assert_eq!(kept[0]["name"], "jira-time");
    // The vault holds what is lent: the worklog is no longer one of its uses.
    assert_eq!(kept[0]["uses"], json!(["connection:jira_api"]));
    let listed = keys(&user);
    assert_eq!(listed[0]["state"], "set", "{listed:?}");
    assert_eq!(listed[0]["made_from"], "jira-time");

    let mcp = root_in(&user);
    logged(&user, &mcp);
    assert_eq!(jira.authorizations(), [basic()]);
}

#[test]
fn lend_it_to_agents_too_makes_a_vault_entry_with_the_use_picked() {
    let jira = Jira::accepting();
    let user = user(&jira);
    project(&user);
    tracker_key(&user);

    let lent = user
        .call(
            "key.lend",
            json!({"feature": TRACKER, "name": "jira-api", "for": "connection:jira_api"}),
        )
        .unwrap();
    assert!(!lent.to_string().contains(SECRET), "{lent}");
    let kept = entries(&user);
    assert_eq!(kept.len(), 1, "{kept:?}");
    assert_eq!(kept[0]["name"], "jira-api");
    assert_eq!(kept[0]["uses"], json!(["connection:jira_api"]));
    assert_eq!(kept[0]["username"], ACCOUNT);
    // The key stays the feature's: the entry is a second secret, not the key.
    assert_eq!(keys(&user)[0]["state"], "set");

    // A use of a feature is no use to lend to; a name the vault holds is not replaced.
    let feature = user
        .call(
            "key.lend",
            json!({"feature": TRACKER, "name": "again", "for": "worklog:app"}),
        )
        .unwrap_err();
    assert!(feature.1.contains("Settings, Tracker"), "{feature:?}");
    let taken = user
        .call(
            "key.lend",
            json!({"feature": TRACKER, "name": "jira-api", "for": "connection:jira_api"}),
        )
        .unwrap_err();
    assert!(taken.1.contains("jira-api"), "{taken:?}");
}

#[test]
fn a_feature_s_key_never_appears_in_an_answer_a_log_an_event_or_the_vault_tool_s_list() {
    let jira = Jira::accepting();
    let user = user(&jira);
    project(&user);
    let watch = user.watch(&[]);
    tracker_key(&user);
    let events = watch.until(|event| event["name"] == "key.changed");
    assert!(!json!(events).to_string().contains(SECRET), "{events:?}");

    let mcp = root_in(&user);
    // The vault tool lists the vault alone: the key is no entry.
    let listed = mcp.call("vault", json!({"action": "list"}));
    assert!(!listed.text.contains(SECRET), "{}", listed.text);
    assert!(!listed.text.contains(TRACKER), "{}", listed.text);
    let done = logged(&user, &mcp);
    let encoded = basic().strip_prefix("Basic ").unwrap().to_owned();
    let seen = vec![
        done,
        user.call("key.list", json!({})).unwrap().to_string(),
        user.call("vault.list", json!({})).unwrap().to_string(),
        user.call("approval.list", json!({})).unwrap().to_string(),
    ];
    for text in &seen {
        for forbidden in [SECRET, encoded.as_str()] {
            assert!(!text.contains(forbidden), "{forbidden} in {text}");
        }
    }
    for folder in ["state", "data", "config"] {
        for forbidden in [SECRET, encoded.as_str()] {
            assert_eq!(
                files_holding(&user.path(folder), forbidden),
                Vec::<PathBuf>::new(),
                "{forbidden} is in {folder}"
            );
        }
    }
}
