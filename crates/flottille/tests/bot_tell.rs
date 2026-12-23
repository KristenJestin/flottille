//! A bot speaks to the user only through `tell` (#2048, `docs/bots.md`, "What the user sees"): its
//! text is a message of the bot's (`agent.told`) with its notification; the rest of a turn is its
//! work. A turn that took the user's message and ends without a `tell` is reminded once, then its
//! last message is told for it; the user's message goes ahead of every delivery waiting for the
//! bot. The agents are fake ACP agents, in throwaway repositories and temporary XDG folders.

use crate::common;

use std::time::{Duration, Instant};

use common::User;
use common::mcp::{Mcp, server_of};
use flottille_core::store::Store;
use serde_json::{Value, json};

/// What the bot tells in these tests: Markdown whole, a table and a Mermaid diagram in it.
const TOLD: &str = "## Where things stand\n\n| Task | State |\n|---|---|\n| Export | merged |\n\n\
    ```mermaid\ngraph LR\n  A[Login] --> B[Export]\n```";

const BRIEF: &str = "Read the export code and say where the CSV is written.";

fn user() -> User {
    let user = User::with_fake_agent();
    user.fake_script(json!({"turns": [
        {"when": "hello", "do": [
            {"mcp": {"tool": "tell", "arguments": {"text": "Hello, I am Ada."}}},
            {"say": "Greeted the user."}]},
        {"when": "status", "do": [
            {"mcp": {"tool": "tell", "arguments": {"text": TOLD}}},
            {"say": "Told the user where things stand."}]},
        {"when": "did not answer the user", "do": [{"say": "Hi, the export is merged."}]},
        {"when": "quiet", "do": [{"say": "Nothing to say."}]},
        {"when": "which format", "do": [
            {"mcp": {"tool": "ask", "arguments": {"question": "CSV or JSON first?"}}},
            {"say": "Asked the user."}]},
        {"when": "slow", "do": [{"wait": 2500}, {"say": "Slow done."}]},
        // A step that lasts until it is cut.
        {"when": "long job", "do": [{"hang": true}]},
        // Before the helper's turn: the report that wakes the bot names the helper by its brief.
        {"when": "line 40", "do": [{"say": "Noted where the CSV is written."}]},
        {"when": "Read the export code", "times": 1, "do": [{"hold": "release"}]}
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

/// A pause long enough for what was going to come to have come.
fn settle() {
    std::thread::sleep(Duration::from_millis(1500));
}

/// The bot Ada, in Ask: its id.
fn bot(user: &User) -> String {
    user.call(
        "bot.create",
        json!({"name": "Ada", "look": {"colour": "#3b82f6"}, "role": "", "mode": "ask"}),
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

fn store(user: &User) -> Store {
    Store::open_read_only(&user.path("state/flottille/flottille.db")).unwrap()
}

/// What the bot told the user, oldest first.
fn told(user: &User, id: &str) -> Vec<Value> {
    user.call("agent.show", json!({"agent": id})).unwrap()["events"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|event| event["name"] == "agent.told")
        .map(|event| event["data"].clone())
        .collect()
}

fn state(user: &User, id: &str) -> String {
    user.call("agent.show", json!({"agent": id})).unwrap()["agent"]["state"]
        .as_str()
        .unwrap_or_default()
        .to_owned()
}

/// The rows of the notification centre of `kind`.
fn rows(user: &User, kind: &str) -> Vec<Value> {
    user.call("notifications.list", json!({})).unwrap()["notifications"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|row| row["kind"] == kind)
        .cloned()
        .collect()
}

fn reminders(user: &User, id: &str) -> Vec<String> {
    store(user)
        .last_deliveries(id, 64)
        .unwrap()
        .into_iter()
        .filter(|delivery| delivery.kind == "tell-reminder")
        .map(|delivery| delivery.body)
        .collect()
}

fn prompts(user: &User) -> Vec<String> {
    user.received_requests("session/prompt")
        .iter()
        .map(|prompt| prompt["params"]["prompt"].to_string())
        .collect()
}

/// The bot `id` once it told its greeting: its MCP session.
fn greeted(user: &User, id: &str) -> Mcp {
    let opened = user.received_requests("session/new").len();
    send(user, id, "hello");
    let (url, authorization) = server_of(user, opened);
    eventually("its greeting", || told(user, id).len() == 1);
    eventually("its turn's end", || state(user, id) == "idle");
    Mcp::initialize(&url, &authorization)
}

#[test]
fn a_tell_is_a_message_of_the_bots_with_its_markdown_whole_and_notifies_the_user() {
    let user = user();
    let id = bot(&user);
    greeted(&user, &id);

    send(&user, &id, "status");

    eventually("what it told", || told(&user, &id).len() == 2);
    assert_eq!(told(&user, &id)[1]["text"], TOLD);
    assert!(told(&user, &id)[1].get("fallback").is_none());
    eventually("its notification", || rows(&user, "told").len() == 2);
    let row = rows(&user, "told")
        .into_iter()
        .find(|row| {
            row["excerpt"]
                .as_str()
                .unwrap_or_default()
                .contains("Where things stand")
        })
        .expect("the row of what it told");
    assert_eq!(row["session"], id.as_str(), "{row}");
    assert_eq!(row["title"], "Tells you", "{row}");
    // Its own conversation: allowed in Ask, nothing asked of the user.
    assert!(
        user.call("approval.list", json!({})).unwrap()["requests"]
            .as_array()
            .is_none_or(Vec::is_empty)
    );
    settle();
    assert!(reminders(&user, &id).is_empty());
}

#[test]
fn a_wake_turn_with_no_tell_adds_nothing_the_user_sees_and_rings_nothing() {
    let user = user();
    let id = bot(&user);
    let mcp = greeted(&user, &id);

    let opened = user.received_requests("session/new").len();
    let asked = mcp.call(
        "agent_launch",
        json!({"kind": "child", "title": "Find the CSV writer", "brief": BRIEF}),
    );
    assert!(!asked.error, "{}", asked.text);
    let (url, authorization) = server_of(&user, opened);
    let helper = Mcp::initialize(&url, &authorization);
    let reported = helper.call(
        "report",
        json!({"text": "The CSV is written by src/export.rs, line 40."}),
    );
    assert!(!reported.error, "{}", reported.text);
    std::fs::write(user.path("fake/release"), "").unwrap();

    eventually("the bot woken by the report", || {
        prompts(&user)
            .iter()
            .any(|prompt| prompt.contains("src/export.rs, line 40"))
    });
    eventually("the wake's turn ended", || {
        let said: String = store(&user)
            .last_agent_events(&id, "agent.message", 50)
            .unwrap()
            .iter()
            .rev()
            .filter_map(|event| event.data["text"].as_str().map(str::to_owned))
            .collect();
        said.contains("Noted where the CSV is written.") && state(&user, &id) == "idle"
    });
    settle();
    assert_eq!(told(&user, &id).len(), 1, "{:?}", told(&user, &id));
    assert_eq!(rows(&user, "told").len(), 1);
    assert!(reminders(&user, &id).is_empty());
}

#[test]
fn a_user_started_turn_without_tell_is_reminded_once_then_its_text_is_shown() {
    let user = user();
    let id = bot(&user);
    greeted(&user, &id);

    send(&user, &id, "quiet");

    eventually("its reminder", || reminders(&user, &id).len() == 1);
    assert_eq!(
        reminders(&user, &id)[0],
        "You did not answer the user: answer with tell."
    );
    eventually("its answer shown", || told(&user, &id).len() == 2);
    let answer = &told(&user, &id)[1];
    assert_eq!(answer["text"], "Hi, the export is merged.", "{answer}");
    assert_eq!(answer["fallback"], true, "{answer}");
    eventually("its notification", || rows(&user, "told").len() == 2);
    settle();
    // Once: the turn of the reminder is the last.
    assert_eq!(reminders(&user, &id).len(), 1);
    assert_eq!(told(&user, &id).len(), 2);
}

#[test]
fn a_user_started_turn_that_asks_the_user_is_answered_and_not_reminded() {
    let user = user();
    let id = bot(&user);
    greeted(&user, &id);

    send(&user, &id, "which format");

    eventually("its question", || {
        store(&user)
            .last_agent_events(&id, "agent.asked", 1)
            .unwrap()
            .len()
            == 1
    });
    eventually("its turn's end", || state(&user, &id) == "idle");
    settle();
    assert!(reminders(&user, &id).is_empty());
    assert_eq!(told(&user, &id).len(), 1);
}

#[test]
fn a_restart_of_the_daemon_forgets_no_unanswered_message() {
    let user = user();
    // Its reminder's turn waits for the test, so that the daemon stops in the middle of it.
    user.fake_script(json!({"turns": [
        {"when": "hello", "do": [
            {"mcp": {"tool": "tell", "arguments": {"text": "Hello, I am Ada."}}},
            {"say": "Greeted the user."}]},
        {"when": "quiet", "do": [{"say": "Nothing to say."}]},
        {"when": "did not answer the user", "do": [
            {"hold": "release"}, {"say": "I have nothing new."}]}
    ]}));
    let id = bot(&user);
    greeted(&user, &id);
    send(&user, &id, "quiet");
    eventually("its reminder read", || {
        store(&user).bot_owed(&id).unwrap().as_deref() == Some("last")
    });

    assert!(user.run(&["daemon", "stop"]).status.success());
    std::fs::write(user.path("fake/release"), "").unwrap();
    // A call starts it again; the bot comes back on its conversation.
    user.call("bot.list", json!({})).unwrap();

    eventually("its answer shown", || told(&user, &id).len() == 2);
    // The turn it came back with, whatever it said, is told for it: the store kept that the
    // reminder was read.
    let answer = &told(&user, &id)[1];
    assert_eq!(answer["fallback"], true, "{answer}");
    assert_eq!(store(&user).bot_owed(&id).unwrap(), None);
}

#[test]
fn a_user_message_goes_ahead_of_every_delivery_waiting_for_the_bot() {
    let user = user();
    let id = bot(&user);
    let mcp = greeted(&user, &id);
    // A helper of its, whose report waits for the bot while the bot is in a turn.
    let opened = user.received_requests("session/new").len();
    let asked = mcp.call(
        "agent_launch",
        json!({"kind": "child", "title": "Find the CSV writer", "brief": BRIEF}),
    );
    assert!(!asked.error, "{}", asked.text);
    let (url, authorization) = server_of(&user, opened);
    let helper = Mcp::initialize(&url, &authorization);

    send(&user, &id, "slow");
    eventually("its slow turn", || state(&user, &id) == "working");
    let reported = helper.call(
        "report",
        json!({"text": "The CSV is written by src/export.rs, line 40."}),
    );
    assert!(!reported.error, "{}", reported.text);
    std::fs::write(user.path("fake/release"), "").unwrap();
    std::thread::sleep(Duration::from_millis(300));
    send(&user, &id, "status");

    eventually("both read", || {
        prompts(&user)
            .iter()
            .any(|prompt| prompt.contains("line 40") && prompt.contains("status"))
    });
    let prompt = prompts(&user)
        .into_iter()
        .find(|prompt| prompt.contains("line 40") && prompt.contains("status"))
        .unwrap();
    assert!(
        prompt.find("status").unwrap() < prompt.find("line 40").unwrap(),
        "{prompt}"
    );
}

#[test]
fn a_user_message_to_a_bot_in_a_step_is_taken_at_once_and_never_waits() {
    let user = user();
    let id = bot(&user);
    let _mcp = greeted(&user, &id);
    send(&user, &id, "long job");
    eventually("its long step", || state(&user, &id) == "working");

    send(&user, &id, "status");

    // The step under way is cut, as Send now cuts it, and the bot's next turn starts with the
    // message: nothing waits for the step to end, which never would.
    eventually("the step to be cut", || {
        !user.received_requests("session/cancel").is_empty()
    });
    eventually("the message read", || {
        prompts(&user)
            .iter()
            .any(|prompt| prompt.contains("status"))
    });
    eventually("its answer", || told(&user, &id).len() == 2);
}

#[test]
fn show_its_work_is_off_for_a_new_bot_and_remembered_once_set() {
    let user = user();
    let id = bot(&user);
    let shown = |user: &User| user.call("bot.show", json!({"bot": id})).unwrap()["bot"].clone();
    assert_eq!(shown(&user)["show_work"], false);

    user.call("bot.set", json!({"bot": id, "show_work": true}))
        .unwrap();

    assert_eq!(shown(&user)["show_work"], true);
    let listed = user.call("bot.list", json!({})).unwrap();
    assert_eq!(listed["bots"][0]["show_work"], true, "{listed}");
}

#[test]
fn only_a_bot_has_tell() {
    let user = user();
    let id = bot(&user);
    let tools = store(&user).agent(&id).unwrap().unwrap().tools;
    assert!(
        tools.iter().any(|tool| tool.ends_with("__tell")),
        "{tools:?}"
    );

    let session = user
        .call("agent.start", json!({"project": "app", "message": "quiet"}))
        .unwrap();
    let session = session["agent"]["id"].as_str().unwrap().to_owned();
    let tools = store(&user).agent(&session).unwrap().unwrap().tools;
    assert!(
        !tools.iter().any(|tool| tool.ends_with("__tell")),
        "{tools:?}"
    );
}
