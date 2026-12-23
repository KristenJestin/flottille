//! The last messages of a conversation as data (#2331, `docs/cli.md`, `flottille agent
//! messages`): what a bot told and asked and what the user wrote, the user's messages of a session
//! and its agent's answers, as the window shows them, never the steps; a page of the last ones,
//! then the pages before it. The agents are fake ACP agents, in throwaway repositories and
//! temporary XDG folders.

use crate::common;

use std::time::{Duration, Instant};

use common::User;
use serde_json::{Value, json};

fn user() -> User {
    let user = User::with_fake_agent();
    user.fake_script(json!({"turns": [
        {"when": "hello", "do": [
            {"think": "a greeting"},
            {"mcp": {"tool": "tell", "arguments": {"text": "## Hello\n\nI am **Ada**."}}},
            {"say": "Greeted the user."}]},
        {"when": "which format", "do": [
            {"mcp": {"tool": "ask", "arguments": {"question": "Which one first?"}}},
            {"say": "Asked the user."}]},
        {"when": "the sheet", "do": [
            {"mcp": {"tool": "tell", "arguments": {"text": "The sheet, then."}}},
            {"say": "Told the user."}]},
        {"when": "Find the export", "do": [
            {"think": "where is it"},
            {"say": "I look at ", "message": "m1"},
            {"say": "the folder.", "message": "m1"},
            {"mcp": {"tool": "fs_list", "arguments": {"path": "."}}},
            {"say": "It is in README.md.", "message": "m2"}]},
        {"when": "count", "do": [{"say": "Counted."}]}
    ]}));
    let folder = user.path("work/app");
    user.git_init(&folder);
    std::fs::write(folder.join("README.md"), "app\n").unwrap();
    user.git(&folder, &["add", "."]);
    user.git(&folder, &["commit", "--quiet", "-m", "start"]);
    user.call("project.add", json!({"folder": folder, "name": "app"}))
        .unwrap();
    user
}

fn eventually(what: &str, check: impl Fn() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(20);
    while !check() {
        assert!(Instant::now() < deadline, "{what} never happened");
        std::thread::sleep(Duration::from_millis(25));
    }
}

/// What `flottille agent messages <args> --json` prints.
fn read(user: &User, args: &[&str]) -> Value {
    let output = user.run(&[&["agent", "messages"], args, &["--json"]].concat());
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).unwrap()
}

fn messages(page: &Value) -> Vec<Value> {
    page["messages"].as_array().unwrap().clone()
}

/// Each message of the page as who wrote it, its kind and its text.
fn said(page: &Value) -> Vec<(String, String, String)> {
    let text = |message: &Value, field: &str| message[field].as_str().unwrap().to_owned();
    messages(page)
        .iter()
        .map(|m| (text(m, "from"), text(m, "kind"), text(m, "text")))
        .collect()
}

fn line(from: &str, kind: &str, text: &str) -> (String, String, String) {
    (from.to_owned(), kind.to_owned(), text.to_owned())
}

fn at_rest(user: &User, id: &str) -> bool {
    user.call("agent.show", json!({"agent": id})).unwrap()["agent"]["state"] == "idle"
}

/// The session `message` starts, once its turn ended: its id.
fn session(user: &User, message: &str) -> String {
    let answer = user
        .call("agent.run", json!({"project": "app", "message": message}))
        .unwrap();
    let id = answer["agent"]["id"].as_str().unwrap().to_owned();
    eventually("its first turn's end", || at_rest(user, &id));
    id
}

#[test]
fn the_last_messages_of_a_bot_are_what_it_told_and_what_the_user_wrote() {
    let user = user();
    let made = user
        .call(
            "bot.create",
            json!({"name": "Ada", "look": {"colour": "#3b82f6"}, "role": "", "mode": "ask"}),
        )
        .unwrap();
    let id = made["bot"]["id"].as_str().unwrap().to_owned();
    let send = |message: &str| {
        user.call("bot.send", json!({"bot": id, "message": message}))
            .unwrap();
    };
    let count = || messages(&read(&user, &[&id])).len();

    send("hello");
    eventually("its greeting", || count() == 2 && at_rest(&user, &id));
    send("which format");
    eventually("its question", || count() == 4 && at_rest(&user, &id));
    let asked = messages(&read(&user, &[&id]))[3].clone();
    user.call(
        "agent.answer",
        json!({"agent": id, "question": asked["seq"], "answers": [{"text": "the sheet"}]}),
    )
    .unwrap();
    eventually("what it told of the answer", || count() == 6);

    let page = read(&user, &[&id]);
    assert_eq!(
        said(&page),
        [
            line("user", "message", "hello"),
            line("agent", "message", "## Hello\n\nI am **Ada**."),
            line("user", "message", "which format"),
            line("agent", "question", "Which one first?"),
            line("user", "answer", "the sheet"),
            line("agent", "message", "The sheet, then."),
        ],
        "{page}"
    );
    assert_eq!(page["agent"], id.as_str());
    assert_eq!(page["more"], false);
    assert_eq!(asked["questions"][0]["question"], "Which one first?");
    assert_eq!(messages(&page)[4]["asked"], asked["seq"], "{page}");
    assert!(messages(&page).iter().all(|m| m["at"].as_u64() > Some(0)));

    // By its name too; the question the answer is of is before the page.
    let last = read(&user, &["ada", "--last", "2"]);
    assert_eq!(messages(&last), messages(&page)[4..], "{last}");
    assert_eq!(last["more"], true);

    // Without --json, the same in words.
    let shown = user.run(&["agent", "messages", "Ada", "--last", "1"]);
    let shown = String::from_utf8(shown.stdout).unwrap();
    assert!(shown.contains("The sheet, then."), "{shown}");
    assert!(shown.contains("--before"), "{shown}");
}

#[test]
fn the_last_messages_of_a_session_leave_its_steps_out() {
    let user = user();
    let id = session(&user, "Find the export");

    let page = read(&user, &[&id]);

    assert_eq!(
        said(&page),
        [
            line("user", "message", "Find the export"),
            line("agent", "message", "I look at the folder."),
            line("agent", "message", "It is in README.md."),
        ],
        "{page}"
    );
}

#[test]
fn the_messages_before_a_number_are_the_page_before() {
    let user = user();
    let id = session(&user, "count one");
    for (at, message) in ["count two", "count three"].into_iter().enumerate() {
        user.call("agent.send", json!({"agent": id, "message": message}))
            .unwrap();
        eventually("its answer", || {
            messages(&read(&user, &[&id])).len() == 2 * (at + 2) && at_rest(&user, &id)
        });
    }
    let whole = messages(&read(&user, &[&id]));

    let last = read(&user, &[&id, "--last", "3"]);
    assert_eq!(messages(&last), whole[3..], "{last}");
    assert_eq!(last["more"], true);
    let before = whole[3]["seq"].to_string();
    let first = read(&user, &[&id, "--last", "3", "--before", &before]);
    assert_eq!(messages(&first), whole[..3], "{first}");
    assert_eq!(first["more"], false);

    let before = whole[0]["seq"].to_string();
    let none = read(&user, &[&id, "--before", &before]);
    assert!(messages(&none).is_empty(), "{none}");
    assert_eq!(none["more"], false);
}
