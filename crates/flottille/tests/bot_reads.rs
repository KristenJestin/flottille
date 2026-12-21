//! A bot reads to understand (#2130, `docs/bots.md`, "Its tools of work are at the margin"): a file
//! the user points to, a file of a project of its scope, it reads itself with `fs_read` and
//! `fs_list`, judged by the gate like any agent's read. Against the real daemon with the fake ACP
//! agent, throwaway projects and temporary XDG folders.

use crate::common;

use std::path::PathBuf;
use std::time::{Duration, Instant};

use common::User;
use common::mcp::{Answer, Mcp, server_of};
use flottille_core::store::Store;
use serde_json::{Value, json};

fn user() -> User {
    let user = User::with_fake_agent();
    user.fake_script(json!({"turns": [
        {"when": "hello", "do": [{"say": "Hello from the bot."}]}
    ]}));
    for name in ["app", "kit"] {
        project(&user, name);
    }
    user
}

/// A project `name` over a throwaway repository with one commit: its folder.
fn project(user: &User, name: &str) -> PathBuf {
    let folder = user.path(&format!("work/{name}"));
    user.git_init(&folder);
    std::fs::write(folder.join("README.md"), format!("The {name} readme.\n")).unwrap();
    user.git(&folder, &["add", "."]);
    user.git(&folder, &["commit", "--quiet", "-m", "start"]);
    user.call("project.add", json!({"folder": folder, "name": name}))
        .unwrap();
    folder
}

fn eventually(what: &str, check: impl Fn() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(20);
    while !check() {
        assert!(Instant::now() < deadline, "{what} never happened");
        std::thread::sleep(Duration::from_millis(25));
    }
}

fn store(user: &User) -> Store {
    Store::open_read_only(&user.path("state/flottille/flottille.db")).unwrap()
}

/// The bot Ada in Ask, its scope `app`, once it answered its first message: its MCP session.
fn bot(user: &User) -> Mcp {
    let made = user
        .call(
            "bot.create",
            json!({"name": "Ada", "look": {"colour": "#3b82f6"}, "mode": "ask", "scope": ["app"]}),
        )
        .unwrap();
    let id = made["bot"]["id"].as_str().unwrap().to_owned();
    let opened = user.received_requests("session/new").len();
    user.call("bot.send", json!({"bot": id, "message": "hello"}))
        .unwrap();
    let (url, authorization) = server_of(user, opened);
    eventually("the bot's answer", || {
        user.call("agent.show", json!({"agent": id})).unwrap()["events"]
            .as_array()
            .unwrap()
            .iter()
            .any(|event| event["name"] == "agent.message")
    });
    Mcp::initialize(&url, &authorization)
}

fn requests(user: &User) -> Vec<Value> {
    user.call("approval.list", json!({})).unwrap()["requests"]
        .as_array()
        .unwrap()
        .clone()
}

/// A call held for the user: its request's number.
fn held(answer: &Answer) -> u64 {
    assert!(!answer.error, "{}", answer.text);
    let rest = answer
        .text
        .strip_prefix("Waiting for the user's approval, request #")
        .unwrap_or_else(|| panic!("not held: {}", answer.text));
    rest.split_once('.').unwrap().0.parse().unwrap()
}

#[test]
fn a_bot_in_ask_reads_a_downloaded_file_once_the_user_approves_its_one_request() {
    let user = user();
    let mcp = bot(&user);
    let downloaded = user.path("Downloads/notes.txt");
    std::fs::create_dir_all(downloaded.parent().unwrap()).unwrap();
    std::fs::write(&downloaded, "Ship the export on Friday.\n").unwrap();

    let read = mcp.call("fs_read", json!({"path": downloaded.to_str().unwrap()}));

    let number = held(&read);
    let listed = requests(&user);
    assert_eq!(listed.len(), 1, "{listed:#?}");
    assert_eq!(listed[0]["tool"], "fs_read");
    assert_eq!(listed[0]["held_by"], "user");
    user.call("approval.approve", json!({"number": number}))
        .unwrap();
    let id = format!("approval-{number}");
    eventually("the read delivered", || {
        store(&user).delivery(&id).unwrap().is_some()
    });
    let body = store(&user).delivery(&id).unwrap().unwrap().body;
    assert!(body.contains("Ship the export on Friday."), "{body}");
    assert!(requests(&user).is_empty());
}

#[test]
fn a_file_of_a_project_of_its_scope_is_read_without_a_request() {
    let user = user();
    let mcp = bot(&user);
    let app = user.path("work/app");

    let read = mcp.call(
        "fs_read",
        json!({"path": app.join("README.md").to_str().unwrap()}),
    );
    let listed = mcp.call("fs_list", json!({"path": app.to_str().unwrap()}));
    let found = mcp.call(
        "search",
        json!({"pattern": "app readme", "repository": app.to_str().unwrap()}),
    );

    assert!(!read.error, "{}", read.text);
    assert!(read.text.contains("The app readme."), "{}", read.text);
    assert!(!listed.error, "{}", listed.text);
    assert!(listed.text.contains("README.md"), "{}", listed.text);
    assert!(!found.error, "{}", found.text);
    assert!(found.text.contains("README.md:1"), "{}", found.text);
    assert!(requests(&user).is_empty(), "{:#?}", requests(&user));
}

#[test]
fn a_file_of_a_project_out_of_its_scope_is_asked_for_as_any_read_outside() {
    let user = user();
    let mcp = bot(&user);
    let kit = user.path("work/kit/README.md");

    let read = mcp.call("fs_read", json!({"path": kit.to_str().unwrap()}));

    held(&read);
    assert_eq!(requests(&user).len(), 1);
}
