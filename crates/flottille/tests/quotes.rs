//! Quoting passages of a conversation and answering each (`docs/protocol.md`, `agent.send`): the
//! agent reads plain Markdown, each quote as a block quote followed by its answer, then the text,
//! and nothing of where a passage was written; the `agent.prompted` event keeps the quotes and their
//! sources beside the user's own text for the window; a quote without an answer goes alone; a
//! message taken back brings its quotes; a draft keeps them. Against the real daemon with the fake
//! ACP agent, throwaway repositories and temporary XDG folders.

use crate::common;

use std::time::{Duration, Instant};

use common::User;
use serde_json::{Value, json};

/// A user whose agents are the fake ACP agent, on a project `app` over a throwaway repository.
fn user() -> User {
    let user = User::with_fake_agent();
    let folder = user.path("work/app");
    user.git_init(&folder);
    std::fs::write(folder.join("README.md"), "app\n").unwrap();
    user.git(&folder, &["add", "."]);
    user.git(&folder, &["commit", "--quiet", "-m", "start"]);
    user.call("project.add", json!({"folder": folder, "name": "app"}))
        .unwrap();
    user
}

fn eventually(what: &str, mut check: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(20);
    while !check() {
        assert!(Instant::now() < deadline, "{what} never happened");
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// A session whose first turn is over: its root's id.
fn idle_session(user: &User) -> String {
    let answer = user
        .call("agent.run", json!({"project": "app", "message": "hello"}))
        .unwrap();
    let agent = answer["agent"]["id"].as_str().unwrap().to_owned();
    eventually("the first turn", || {
        user.call("agent.show", json!({"agent": agent})).unwrap()["agent"]["state"] == "idle"
    });
    agent
}

/// The texts of the prompts the fake agent received, in order, each message after its section's
/// header.
fn prompts(user: &User) -> Vec<String> {
    user.received_requests("session/prompt")
        .iter()
        .filter_map(|p| p["params"]["prompt"][0]["text"].as_str().map(str::to_owned))
        .collect()
}

/// A message of the user as the agent's prompt holds it.
fn said(text: &str) -> String {
    format!("[flottille:user]\n{text}")
}

fn quote(text: &str, answer: &str, from: Option<(&str, u64)>) -> Value {
    let mut quote = json!({"text": text});
    if !answer.is_empty() {
        quote["answer"] = json!(answer);
    }
    if let Some((agent, seq)) = from {
        quote["from"] = json!({"agent": agent, "seq": seq});
    }
    quote
}

/// The `agent.prompted` events of the agent, oldest first.
fn prompted(user: &User, agent: &str) -> Vec<Value> {
    let shown = user.call("agent.show", json!({"agent": agent})).unwrap();
    shown["events"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|event| event["name"] == "agent.prompted")
        .cloned()
        .collect()
}

#[test]
fn two_quotes_with_their_answers_and_a_text_reach_the_agent_as_block_quotes() {
    let user = user();
    let agent = idle_session(&user);
    user.call(
        "agent.send",
        json!({"agent": agent, "message": "text", "quotes": [
            quote("q1", "a1", Some((&agent, 4))),
            quote("q2", "a2", Some((&agent, 9))),
        ]}),
    )
    .unwrap();
    eventually("the quoted message", || {
        prompts(&user).contains(&said("> q1\n\na1\n\n> q2\n\na2\n\ntext"))
    });
    // Nothing of the window: where a passage was written is not the agent's to read.
    for text in prompts(&user) {
        assert!(
            !text.contains("seq") && !text.contains("\"from\""),
            "{text}"
        );
    }
}

#[test]
fn an_empty_answer_sends_the_quote_alone() {
    let user = user();
    let agent = idle_session(&user);
    user.call(
        "agent.send",
        json!({"agent": agent, "message": "", "quotes": [
            quote("Which port?\nThe default is taken.", "", None),
            quote("Restart it?", "yes", None),
        ]}),
    )
    .unwrap();
    eventually("the quotes alone", || {
        prompts(&user).contains(&said(
            "> Which port?\n> The default is taken.\n\n> Restart it?\n\nyes",
        ))
    });
}

#[test]
fn the_prompted_event_keeps_the_quotes_where_they_were_written_and_the_text() {
    let user = user();
    let agent = idle_session(&user);
    let quotes = json!([quote("q1", "a1", Some((&agent, 4))), quote("q2", "", None)]);
    user.call(
        "agent.send",
        json!({"agent": agent, "message": "and the tests", "quotes": quotes}),
    )
    .unwrap();
    eventually("the second turn", || prompted(&user, &agent).len() == 2);
    let event = prompted(&user, &agent).pop().unwrap();
    assert_eq!(
        event["data"]["text"],
        said("> q1\n\na1\n\n> q2\n\nand the tests")
    );
    let typed = &event["data"]["typed"][0];
    assert_eq!(typed["text"], "and the tests", "the user's own words");
    assert_eq!(typed["commands"], json!([]));
    assert_eq!(typed["quotes"], quotes);
}

#[test]
fn quotes_past_the_bounds_are_refused() {
    let user = user();
    let agent = idle_session(&user);
    let refused = |quotes: Value| {
        user.call(
            "agent.send",
            json!({"agent": agent, "message": "x", "quotes": quotes}),
        )
        .unwrap_err()
    };
    let (code, why) = refused(json!([quote("  ", "a", None)]));
    assert_eq!(
        (code.as_str(), why.as_str()),
        ("refused", "quote 1 is empty")
    );
    let many: Vec<Value> = (0..21).map(|_| quote("q", "", None)).collect();
    assert!(refused(json!(many)).1.contains("20 quotes at most"));
    let (code, _) = refused(json!([{"text": "q", "link": "x"}]));
    assert_eq!(code, "invalid-params");
}

#[test]
fn a_waiting_message_taken_back_brings_its_quotes() {
    let user = user();
    user.fake_script(json!({"turns": [
        {"when": "hello", "do": [{"hold": "release"}, {"say": "done"}]}
    ]}));
    let answer = user
        .call("agent.run", json!({"project": "app", "message": "hello"}))
        .unwrap();
    let agent = answer["agent"]["id"].as_str().unwrap().to_owned();
    let quotes = json!([quote("q1", "a1", Some((&agent, 4)))]);
    let sent = user
        .call(
            "agent.send",
            json!({"agent": agent, "message": "text", "quotes": quotes}),
        )
        .unwrap();
    let delivery = sent["delivery"].as_str().unwrap().to_owned();
    let trees = user.call("agent.trees", json!({})).unwrap();
    let waiting = trees["trees"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|tree| tree["agents"].as_array().unwrap().clone())
        .find(|entry| entry["agent"]["id"] == agent.as_str())
        .unwrap()["queued"][0]
        .clone();
    assert_eq!(waiting["text"], "text", "the user's own words wait");
    assert_eq!(waiting["quotes"], quotes, "with their quotes");
    let taken = user
        .call(
            "agent.unqueue",
            json!({"agent": agent, "delivery": delivery, "images": true}),
        )
        .unwrap();
    assert_eq!(taken["text"], "text");
    assert_eq!(taken["quotes"], quotes);
    std::fs::write(user.path("fake/release"), "").unwrap();
}

#[test]
fn a_draft_keeps_its_quotes() {
    let user = user();
    let agent = idle_session(&user);
    let target = json!({"kind": "session", "target": agent});
    let quotes = json!([quote("q1", "a1", Some((&agent, 4))), quote("q2", "", None)]);
    let mut set = target.clone();
    set["text"] = json!("half a thought");
    set["quotes"] = quotes.clone();
    user.call("draft.set", set).unwrap();
    let read = user.call("draft.get", target.clone()).unwrap();
    assert_eq!(read["draft"]["quotes"], quotes);
    // Left out, the quotes it holds stay; no words but a quote is still a draft.
    let mut set = target.clone();
    set["text"] = json!("");
    user.call("draft.set", set).unwrap();
    let read = user.call("draft.get", target.clone()).unwrap();
    assert_eq!(
        (
            read["draft"]["text"].clone(),
            read["draft"]["quotes"].clone()
        ),
        (json!(""), quotes)
    );
    let mut set = target.clone();
    set["quotes"] = json!([]);
    user.call("draft.set", set).unwrap();
    assert_eq!(
        user.call("draft.get", target).unwrap()["draft"],
        Value::Null
    );
}
