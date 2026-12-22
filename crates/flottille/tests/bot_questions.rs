//! A bot's questions (#1961, `docs/bots.md`, "Its questions"): its `ask` goes to the user as any
//! root's does, the real ask card with its options, several questions and a free answer; it is in
//! the inbox and the notification centre, answered with `agent.answer` taking the bot's id, and
//! the answer is the bot's next prompt. A message the user writes to the bot answers none (#2219);
//! the reminder of what is unanswered reaches it once. The agents are fake ACP agents, in
//! throwaway repositories and temporary XDG folders, the clock the one the daemon's tests move.

use crate::common;

use std::time::{Duration, Instant};

use common::User;
use flottille_core::store::Store;
use serde_json::{Value, json};

const MINUTE: u64 = 60_000;

/// The ask of the issue: two questions, each with options.
fn two_questions() -> Value {
    json!({"mcp": {"tool": "ask", "arguments": {"questions": [
        {"question": "Merge the export pull request now?",
         "options": [{"label": "Merge"}, {"label": "Wait", "description": "Until the review"}]},
        {"question": "Which format first?",
         "options": [{"label": "CSV"}, {"label": "JSON"}]}
    ]}}})
}

fn user() -> User {
    let user = User::with_fake_agent().with_env("FLOTTILLE_TEST_CLOCK", "1");
    user.fake_script(json!({"turns": [
        {"when": "ship it", "do": [two_questions(), {"say": "Asked."}]},
        {"when": "ask twice", "do": [
            {"mcp": {"tool": "ask", "arguments": {"question": "Q1: which chart?"}}},
            {"mcp": {"tool": "ask", "arguments": {"question": "Q2: which colour?"}}},
            {"say": "Asked."}]},
        {"when": "Bars, blue", "do": [{"say": "Fine."}]},
        {"when": "CSV", "do": [{"say": "Merging, CSV first."}]}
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

/// The bot Ada: its id.
fn bot(user: &User) -> String {
    user.call(
        "bot.create",
        json!({"name": "Ada", "look": {"colour": "#3b82f6"}, "role": ""}),
    )
    .unwrap()["bot"]["id"]
        .as_str()
        .unwrap()
        .to_owned()
}

fn send(user: &User, id: &str, message: &str) {
    user.call("bot.send", json!({"bot": id, "message": message}))
        .unwrap();
}

fn state(user: &User, id: &str) -> String {
    user.call("agent.show", json!({"agent": id})).unwrap()["agent"]["state"]
        .as_str()
        .unwrap()
        .to_owned()
}

/// The bot's open asks, as its page's tree says them.
fn open(user: &User, id: &str) -> Vec<Value> {
    user.call("agent.tree", json!({"agent": id})).unwrap()["agents"]
        .as_array()
        .unwrap()
        .iter()
        .find(|entry| entry["agent"]["id"] == id)
        .map(|entry| entry["questions"].as_array().cloned().unwrap_or_default())
        .unwrap_or_default()
}

/// The bot `id` once it asked on `message` and its turn ended.
fn asked(user: &User, id: &str, message: &str, asks: usize) {
    send(user, id, message);
    eventually("its asks", || open(user, id).len() == asks);
    eventually("its turn's end", || state(user, id) == "idle");
}

fn prompts(user: &User) -> Vec<String> {
    user.received_requests("session/prompt")
        .iter()
        .map(|r| {
            r["params"]["prompt"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|block| block["text"].as_str())
                .collect::<Vec<_>>()
                .join("\n")
        })
        .collect()
}

fn notifications(user: &User) -> Value {
    user.call("notifications.list", json!({})).unwrap()
}

fn store(user: &User) -> Store {
    Store::open_read_only(&user.path("state/flottille/flottille.db")).unwrap()
}

#[test]
fn a_bots_ask_with_two_questions_goes_to_the_user_with_its_options() {
    let user = user();
    let id = bot(&user);

    asked(&user, &id, "ship it", 1);

    let ask = &open(&user, &id)[0];
    let questions = ask["questions"].as_array().unwrap();
    assert_eq!(questions.len(), 2, "{ask}");
    assert_eq!(
        questions[0]["question"],
        "Merge the export pull request now?"
    );
    assert_eq!(questions[0]["options"][1]["label"], "Wait", "{ask}");
    assert_eq!(questions[1]["options"][0]["label"], "CSV", "{ask}");
    let event = store(&user)
        .last_agent_events(&id, "agent.asked", 1)
        .unwrap()
        .remove(0);
    assert_ne!(event.data["to"], "pilot", "{:?}", event.data);
    // In the inbox, as any root's question.
    let inbox = user.call("inbox.list", json!({})).unwrap();
    assert!(
        inbox["entries"]
            .as_array()
            .unwrap()
            .iter()
            .any(|entry| entry["kind"] == "question" && entry["agent"] == id.as_str()),
        "{inbox}"
    );
}

#[test]
fn a_bots_question_is_a_notification_that_needs_the_user() {
    let user = user();
    let id = bot(&user);

    asked(&user, &id, "ship it", 1);

    eventually("its row", || {
        notifications(&user)["notifications"]
            .as_array()
            .unwrap()
            .iter()
            .any(|row| row["kind"] == "question" && row["session"] == id.as_str())
    });
    let listed = notifications(&user);
    let row = listed["notifications"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["kind"] == "question")
        .unwrap()
        .clone();
    assert_eq!(row["needs_you"], true, "{row}");
    assert_eq!(row["resolved"], false, "{row}");
    assert_eq!(listed["unread"]["needs_you"], 1, "{listed}");
}

#[test]
fn answering_the_bots_card_gives_it_one_message_quoting_each_question_and_its_answer() {
    let user = user();
    let id = bot(&user);
    asked(&user, &id, "ship it", 1);
    let seq = open(&user, &id)[0]["seq"].as_u64().unwrap();

    user.call(
        "agent.answer",
        json!({"agent": id, "question": seq, "answers": [
            {"choices": ["Merge"]},
            {"choices": ["CSV"], "text": "Then JSON."}
        ]}),
    )
    .unwrap();

    eventually("the bot took it", || {
        prompts(&user).iter().any(|p| p.contains("Then JSON."))
    });
    let prompt = prompts(&user)
        .into_iter()
        .find(|p| p.contains("Then JSON."))
        .unwrap();
    assert!(
        prompt.contains(
            "> Merge the export pull request now?\n\nMerge\n\n> Which format first?\n\nCSV\nThen JSON."
        ),
        "{prompt}"
    );
    eventually("no longer open", || open(&user, &id).is_empty());
    eventually("its row resolved", || {
        notifications(&user)["notifications"]
            .as_array()
            .unwrap()
            .iter()
            .any(|row| row["kind"] == "question" && row["resolved"] == true)
    });
}

#[test]
fn a_message_to_a_bot_closes_no_question() {
    let user = user();
    let id = bot(&user);
    asked(&user, &id, "ask twice", 2);
    let seqs: Vec<Value> = open(&user, &id)
        .iter()
        .map(|ask| ask["seq"].clone())
        .collect();

    // Even with their cards in front: its conversation goes on while they wait.
    user.call(
        "bot.send",
        json!({"bot": id, "message": "Bars, blue", "seen": seqs}),
    )
    .unwrap();

    let read = || {
        prompts(&user)
            .into_iter()
            .find(|p| p.contains("Bars, blue"))
    };
    eventually("the message read", || read().is_some());
    eventually("its turn's end", || state(&user, &id) == "idle");
    assert_eq!(open(&user, &id).len(), 2);
    let read = read().unwrap();
    assert!(read.contains("Your question still waits"), "{read}");
    assert!(read.contains("Q1: which chart?"), "{read}");
    assert!(read.contains("and 1 more"), "{read}");
}

#[test]
fn the_reminder_of_an_unanswered_question_reaches_the_bot_once_after_its_delay() {
    let user = user();
    let id = bot(&user);
    asked(&user, &id, "ship it", 1);
    let reminders = |user: &User| {
        prompts(user)
            .into_iter()
            .filter(|p| p.contains("[flottille:unanswered]"))
            .collect::<Vec<_>>()
    };

    user.call("test.advance", json!({"ms": 4 * MINUTE}))
        .unwrap();

    eventually("the reminder", || reminders(&user).len() == 1);
    assert!(
        reminders(&user)[0].contains("Merge the export pull request now?"),
        "{:?}",
        reminders(&user)
    );
    let delivered = store(&user).last_deliveries(&id, 16).unwrap();
    assert_eq!(
        delivered
            .iter()
            .filter(|delivery| delivery.kind == "unanswered")
            .count(),
        1
    );
    user.call("test.advance", json!({"ms": 4 * MINUTE}))
        .unwrap();
    std::thread::sleep(Duration::from_millis(400));
    assert_eq!(reminders(&user).len(), 1, "{:?}", reminders(&user));
}
