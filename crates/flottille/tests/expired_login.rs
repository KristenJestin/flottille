//! A turn that fails for a reason that leaves the agent's session usable (an expired login) does
//! not end the session, and a failed root whose session is known can be resumed (#631). Against
//! the fake agent, scripted to answer a prompt with Claude's own sign-in error.

use crate::common;

use common::User;
use common::mcp::{Mcp, server_of};
use serde_json::{Value, json};

/// What Claude Code 2.1.325 says with no login, as the bridge fails the prompt with it (seen on a
/// real run, #875).
const EXPIRED: &str = "Not logged in · Please run /login";

/// What the session's state line says then.
const LOGIN_LINE: &str = "Claude's login expired: sign in again (run claude and /login)";

fn project(user: &User) {
    let folder = user.path("work/app");
    user.git_init(&folder);
    std::fs::write(folder.join("README.md"), "app\n").unwrap();
    user.git(&folder, &["add", "."]);
    user.git(&folder, &["commit", "--quiet", "-m", "start"]);
    user.call("project.add", json!({"folder": folder, "name": "app"}))
        .unwrap();
}

fn run(user: &User, message: &str) -> (String, u64) {
    let answer = user
        .call("agent.run", json!({"project": "app", "message": message}))
        .unwrap();
    (
        answer["agent"]["id"].as_str().unwrap().to_owned(),
        answer["after"].as_u64().unwrap(),
    )
}

/// The agent's events from `after`, up to the first one named one of `names`.
fn events_until(user: &User, agent: &str, after: u64, names: &[&str]) -> Vec<Value> {
    let of = |event: &Value| event["data"]["agent"] == agent;
    user.watch(&["--after", &after.to_string()])
        .until(|e| of(e) && names.iter().any(|name| e["name"] == *name))
        .into_iter()
        .filter(of)
        .collect()
}

fn show(user: &User, agent: &str) -> Value {
    user.call("agent.show", json!({"agent": agent})).unwrap()["agent"].clone()
}

fn in_short(user: &User, agent: &str) -> Value {
    user.call("agent.list", json!({})).unwrap()["agents"]
        .as_array()
        .unwrap()
        .iter()
        .find(|a| a["id"] == agent)
        .cloned()
        .unwrap()
}

fn said(events: &[Value]) -> String {
    events
        .iter()
        .filter(|e| e["name"] == "agent.message")
        .filter_map(|e| e["data"]["text"].as_str())
        .collect()
}

#[test]
fn an_expired_login_fails_the_turn_without_ending_the_session() {
    let user = User::with_fake_agent();
    user.fake_script(json!({"turns": [
        {"when": "hello", "do": [{"say": "Looking"}], "error": EXPIRED}
    ]}));
    project(&user);
    let (id, after) = run(&user, "hello");

    let events = events_until(&user, &id, after, &["agent.released", "agent.failed"]);

    let names: Vec<&str> = events.iter().map(|e| e["name"].as_str().unwrap()).collect();
    assert!(!names.contains(&"agent.failed"), "{names:?}");
    let ended = events
        .iter()
        .find(|e| e["name"] == "agent.turn_ended")
        .unwrap_or_else(|| panic!("the turn ends: {names:?}"));
    assert_eq!(ended["data"]["stop_reason"], "failed");
    let released = events.last().unwrap();
    assert_eq!(released["name"], "agent.released");
    assert_eq!(released["data"]["reason"], "failed");
    let agent = show(&user, &id);
    assert_eq!(agent["state"], "idle", "the session stays");
    assert_eq!(agent["state_reason"], LOGIN_LINE);
    assert_eq!(agent["ended_at"], Value::Null);
    let listed = in_short(&user, &id);
    assert_eq!(listed["state"], "idle", "it stays in the sidebar");
    assert_eq!(listed["state_reason"], LOGIN_LINE);
}

#[test]
fn the_next_message_after_an_expired_login_resumes_the_same_session() {
    let user = User::with_fake_agent();
    user.fake_script(json!({"turns": [
        {"when": "hello", "error": EXPIRED, "times": 1},
        {"when": "recall", "do": [{"recall": true}]}
    ]}));
    project(&user);
    let (id, after) = run(&user, "hello");
    events_until(&user, &id, after, &["agent.released", "agent.failed"]);
    let before = show(&user, &id);
    assert_eq!(before["state"], "idle");

    let sent = user
        .call("agent.send", json!({"agent": id, "message": "recall"}))
        .unwrap();

    let events = events_until(
        &user,
        &id,
        sent["after"].as_u64().unwrap(),
        &["agent.turn_ended", "agent.failed"],
    );
    let started = events
        .iter()
        .find(|e| e["name"] == "agent.started")
        .unwrap();
    assert_eq!(started["data"]["opened"], "resumed");
    let resumes = user.received_requests("session/resume");
    assert_eq!(resumes.len(), 1);
    assert_eq!(resumes[0]["params"]["sessionId"], before["native_id"]);
    assert_eq!(user.received_requests("session/new").len(), 1);
    let text = said(&events);
    assert!(
        text.starts_with("earlier you said:") && text.contains("hello"),
        "the same conversation: {text}"
    );
    let agent = show(&user, &id);
    assert_eq!(agent["epoch"], before["epoch"], "not a replacement");
    assert_eq!(agent["native_id"], before["native_id"]);
    assert_eq!(agent["state"], "idle");
    assert_eq!(agent["state_reason"], Value::Null, "the login line goes");
}

#[test]
fn a_failed_root_whose_session_is_known_can_be_resumed() {
    let user = User::with_fake_agent();
    // A reason no recogniser knows still fails the root, as every login did before.
    user.fake_script(json!({"turns": [
        {"when": "hello", "error": "something nobody knows broke", "times": 1},
        {"when": "recall", "do": [{"recall": true}]}
    ]}));
    project(&user);
    let (id, after) = run(&user, "hello");
    events_until(&user, &id, after, &["agent.failed"]);
    let before = show(&user, &id);
    assert_eq!(before["state"], "failed");
    assert!(before["native_id"].is_string(), "its session is known");
    let tree = user.call("agent.tree", json!({"agent": id})).unwrap();
    assert_eq!(tree["agents"][0]["agent"]["resumable"], true);
    assert_eq!(in_short(&user, &id)["resumable"], true);

    let resumed = user.resume(&id);

    assert_eq!(resumed["agent"]["state"], "idle");
    assert_eq!(resumed["agent"]["state_reason"], Value::Null);
    let sent = user
        .call("agent.send", json!({"agent": id, "message": "recall"}))
        .unwrap();
    let events = events_until(
        &user,
        &id,
        sent["after"].as_u64().unwrap(),
        &["agent.turn_ended", "agent.failed"],
    );
    let started = events
        .iter()
        .find(|e| e["name"] == "agent.started")
        .unwrap();
    assert_eq!(started["data"]["opened"], "resumed");
    assert_eq!(
        user.received_requests("session/resume")[0]["params"]["sessionId"],
        before["native_id"]
    );
    let text = said(&events);
    assert!(text.contains("hello"), "the same conversation: {text}");
    let prompts = user.received_requests("session/prompt");
    let told: String = prompts.last().unwrap()["params"]["prompt"][0]["text"]
        .as_str()
        .unwrap()
        .to_owned();
    assert!(told.contains("failed"), "it reads that it failed: {told}");
}

#[test]
fn a_session_that_cannot_start_at_all_still_ends() {
    let user = User::with_fake_agent();
    // Not a login: a login refused at the first open waits for the user (#1465).
    user.fake_script(json!({"open_error": "something nobody knows broke"}));
    project(&user);
    let (id, after) = run(&user, "hello");

    let events = events_until(&user, &id, after, &["agent.failed", "agent.released"]);

    assert_eq!(events.last().unwrap()["name"], "agent.failed");
    let agent = show(&user, &id);
    assert_eq!(agent["state"], "failed");
    assert_eq!(agent["native_id"], Value::Null);
    assert_eq!(
        in_short(&user, &id)["resumable"],
        false,
        "no session to resume"
    );
}

#[test]
fn a_turn_failed_on_an_expired_login_gives_its_deliveries_back() {
    let user = User::with_fake_agent();
    user.fake_script(json!({"turns": [{"when": "hello", "error": EXPIRED}]}));
    project(&user);
    let (id, after) = run(&user, "hello");

    let events = events_until(&user, &id, after, &["agent.released", "agent.failed"]);

    let given_back = events
        .iter()
        .find(|e| e["name"] == "delivery.given_back")
        .unwrap_or_else(|| panic!("given back: {events:?}"));
    assert_eq!(
        given_back["data"]["deliveries"].as_array().unwrap().len(),
        1
    );
    let tree = user.call("agent.tree", json!({"agent": id})).unwrap();
    let queued = &tree["agents"][0]["queued"];
    assert_eq!(queued[0]["text"], "hello", "it waits again: {queued}");
}

#[test]
fn messages_queued_behind_a_failed_turn_wait_for_the_next_message() {
    let user = User::with_fake_agent();
    user.fake_script(json!({"turns": [
        {"when": "hello", "do": [{"wait": 1500}], "error": EXPIRED, "times": 1}
    ]}));
    project(&user);
    let (id, after) = run(&user, "hello");
    events_until(&user, &id, after, &["agent.prompted"]);
    user.call("agent.send", json!({"agent": id, "message": "later"}))
        .unwrap();
    events_until(&user, &id, after, &["agent.released", "agent.failed"]);

    std::thread::sleep(std::time::Duration::from_millis(1500));

    assert_eq!(
        user.received_requests("session/prompt").len(),
        1,
        "nothing started a process that would fail the same way"
    );
    assert_eq!(show(&user, &id)["state_reason"], LOGIN_LINE);
    let sent = user
        .call("agent.send", json!({"agent": id, "message": "now"}))
        .unwrap();
    events_until(
        &user,
        &id,
        sent["after"].as_u64().unwrap(),
        &["agent.turn_ended", "agent.failed"],
    );
    let prompts = user.received_requests("session/prompt");
    assert_eq!(prompts.len(), 2);
    let text = prompts[1]["params"]["prompt"][0]["text"].as_str().unwrap();
    for words in ["hello", "later", "now"] {
        assert!(text.contains(words), "{words} goes with it: {text}");
    }
}

#[test]
fn a_waiting_message_sent_now_wakes_a_session_that_was_signed_out() {
    let user = User::with_fake_agent();
    user.fake_script(json!({"turns": [{"when": "check", "error": EXPIRED, "times": 1}]}));
    project(&user);
    let (id, after) = run(&user, "hello");
    events_until(&user, &id, after, &["agent.turn_ended", "agent.failed"]);
    let sent = user
        .call("agent.send", json!({"agent": id, "message": "check"}))
        .unwrap();
    let after = sent["after"].as_u64().unwrap();
    let events = events_until(&user, &id, after, &["agent.released", "agent.failed"]);
    let released = events.last().unwrap()["seq"].as_u64().unwrap();
    assert_eq!(show(&user, &id)["state_reason"], LOGIN_LINE);

    user.call(
        "agent.send_now",
        json!({"agent": id, "delivery": sent["delivery"]}),
    )
    .unwrap();

    let events = events_until(&user, &id, released, &["agent.turn_ended", "agent.failed"]);
    assert_eq!(events.last().unwrap()["data"]["stop_reason"], "end_turn");
    assert_eq!(show(&user, &id)["state_reason"], Value::Null);
}

/// A session signed out with a request held, which the user answers with `method` once signed in
/// again: the agent takes the answer, `said`, with nothing more from them.
fn answered_after_the_sign_in(method: &str, said: &str) {
    let user = User::with_fake_agent();
    user.fake_script(json!({"turns": [{"when": "check", "error": EXPIRED, "times": 1}]}));
    project(&user);
    let (id, after) = run(&user, "hello");
    events_until(&user, &id, after, &["agent.turn_ended", "agent.failed"]);
    let (url, authorization) = server_of(&user, 0);
    let note = user.path("elsewhere/note.txt");
    let held = Mcp::initialize(&url, &authorization).call(
        "fs_write",
        json!({"path": note.to_str().unwrap(), "content": "written\n"}),
    );
    assert!(held.text.contains("request #"), "{}", held.text);
    let request = user.call("approval.list", json!({})).unwrap()["requests"][0].clone();
    let sent = user
        .call("agent.send", json!({"agent": id, "message": "check"}))
        .unwrap();
    let after = sent["after"].as_u64().unwrap();
    let events = events_until(&user, &id, after, &["agent.released", "agent.failed"]);
    let released = events.last().unwrap()["seq"].as_u64().unwrap();
    assert_eq!(show(&user, &id)["state_reason"], LOGIN_LINE);

    user.call(method, json!({"number": request["number"]}))
        .unwrap();

    let events = events_until(&user, &id, released, &["agent.turn_ended", "agent.failed"]);
    assert_eq!(events.last().unwrap()["data"]["stop_reason"], "end_turn");
    let prompts = user.received_requests("session/prompt");
    let last = prompts.last().unwrap()["params"]["prompt"].to_string();
    assert!(last.contains(said), "{last}");
    assert_eq!(show(&user, &id)["state_reason"], Value::Null);
}

#[test]
fn a_request_allowed_wakes_a_session_that_was_signed_out() {
    answered_after_the_sign_in("approval.approve", "was approved by the user");
}

#[test]
fn a_request_denied_wakes_a_session_that_was_signed_out() {
    answered_after_the_sign_in("approval.deny", "was refused by the user");
}

/// What the session's state line says when Codex's login is gone.
const CODEX_LOGIN_LINE: &str = "Codex's login expired: sign in again (run codex login)";

/// Codex, signed in when its first process opens the session, signed out when the next one
/// resumes it: a login refused at open, as `codex app-server` answers it with no login
/// (`account: null, requiresOpenaiAuth: true`, seen on a real run, #875).
#[test]
fn a_resume_refused_for_no_login_at_open_says_sign_in() {
    let user = User::with_fake_codex();
    user.write_providers("[claude]\nenabled = false\n[codex]\nenabled = true\n");
    project(&user);
    user.codex_script(json!({"turns": [{"when": "boom", "do": [{"die": 3}]}]}));
    let (id, after) = run(&user, "hello");
    events_until(&user, &id, after, &["agent.turn_ended"]);
    let before = show(&user, &id);
    // Its process dies; the next one is signed out when it opens the thread again.
    user.codex_script(json!({"account": Value::Null}));
    user.call("agent.send", json!({"agent": id, "message": "boom"}))
        .unwrap();

    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    while show(&user, &id)["state_reason"]
        .as_str()
        .is_none_or(|reason| !reason.contains("sign in again"))
        && show(&user, &id)["state"] != "failed"
    {
        assert!(std::time::Instant::now() < deadline, "{}", show(&user, &id));
        std::thread::sleep(std::time::Duration::from_millis(50));
    }

    let agent = show(&user, &id);
    assert_eq!(agent["state"], "idle", "the session stays: {agent}");
    assert_eq!(agent["state_reason"], CODEX_LOGIN_LINE);
    assert_eq!(agent["native_id"], before["native_id"]);
    assert_eq!(agent["ended_at"], Value::Null);
    let listed = in_short(&user, &id);
    assert_eq!(listed["state"], "idle", "it stays in the sidebar");
    assert_eq!(listed["state_reason"], CODEX_LOGIN_LINE);
    // Nothing starts it again in a loop before the user writes.
    std::thread::sleep(std::time::Duration::from_millis(500));
    let opens = user
        .codex_received()
        .into_iter()
        .filter(|e| e["received"]["method"] == "account/read")
        .count();
    assert_eq!(opens, 2, "one open, one refused resume");
    assert_eq!(show(&user, &id)["state"], "idle");
}

/// Codex signed out when its first process opens the session: `session/new` refused as
/// `codex app-server` answers with no login (`account: null, requiresOpenaiAuth: true`, seen on a
/// real run, #875). A session never opened has no native id to keep; the agent waits for the user
/// with the login line, as for a resume.
#[test]
fn a_first_session_refused_for_no_login_says_sign_in() {
    let user = User::with_fake_codex();
    user.write_providers("[claude]\nenabled = false\n[codex]\nenabled = true\n");
    project(&user);
    user.codex_script(json!({"account": Value::Null}));
    let (id, after) = run(&user, "hello");

    events_until(&user, &id, after, &["agent.released", "agent.failed"]);

    let agent = show(&user, &id);
    assert_eq!(agent["state"], "idle", "it waits for the user: {agent}");
    assert_eq!(agent["state_reason"], CODEX_LOGIN_LINE);
    assert_eq!(agent["native_id"], Value::Null, "no session was opened");
    assert_eq!(agent["ended_at"], Value::Null);
    let listed = in_short(&user, &id);
    assert_eq!(listed["state"], "idle", "it stays in the sidebar");
    assert_eq!(listed["state_reason"], CODEX_LOGIN_LINE);
    // Nothing starts it again in a loop before the user writes.
    std::thread::sleep(std::time::Duration::from_millis(500));
    let opens = user
        .codex_received()
        .into_iter()
        .filter(|e| e["received"]["method"] == "account/read")
        .count();
    assert_eq!(opens, 1, "one open, never retried");
    assert_eq!(show(&user, &id)["state"], "idle");
}
