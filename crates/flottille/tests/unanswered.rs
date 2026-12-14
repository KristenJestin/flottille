//! The reminder of what an agent asked that is still unanswered (`docs/design.md` §5.2): a
//! request held for longer than the delay the user set (3 minutes unless they chose another)
//! sends its agent one `unanswered` delivery, once, stored before it is sent, never again for that
//! request; reminders turned off send none. The clock is the one the daemon's tests move
//! (`FLOTTILLE_TEST_CLOCK`, `test.advance`). The agent is the fake ACP agent, in a throwaway
//! repository and temporary XDG folders.

use crate::common;

use std::path::PathBuf;
use std::time::{Duration, Instant};

use common::User;
use common::mcp::{Answer, Mcp, server_of};
use serde_json::{Value, json};

const MINUTE: u64 = 60_000;
const MARK: &str = "[flottille:unanswered]";

fn user() -> User {
    User::with_fake_agent().with_env("FLOTTILLE_TEST_CLOCK", "1")
}

fn eventually(what: &str, check: impl Fn() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(20);
    while !check() {
        assert!(Instant::now() < deadline, "{what} never happened");
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// A project `app` over a throwaway repository holding a `.env` (a sensitive place, so a read of
/// it is held for the user), and the session of a root agent working in its folder, idle once its
/// first turn ended: its id and its MCP session.
fn session(user: &User) -> (String, Mcp, PathBuf) {
    let folder = user.path("work/app");
    user.git_init(&folder);
    std::fs::write(folder.join("README.md"), "app\n").unwrap();
    std::fs::write(folder.join(".gitignore"), ".env\n").unwrap();
    std::fs::write(folder.join(".env"), "DB_PASSWORD=hunter2-hunter2\n").unwrap();
    user.git(&folder, &["add", "README.md", ".gitignore"]);
    user.git(&folder, &["commit", "--quiet", "-m", "start"]);
    user.call("project.add", json!({"folder": folder, "name": "app"}))
        .unwrap();
    let opened = user.received_requests("session/new").len();
    let answer = user
        .call("agent.run", json!({"project": "app", "message": "hello"}))
        .unwrap();
    let id = answer["agent"]["id"].as_str().unwrap().to_owned();
    let (url, authorization) = server_of(user, opened);
    let mcp = Mcp::initialize(&url, &authorization);
    eventually("the first turn", || state(user, &id) == "idle");
    (id, mcp, folder)
}

fn state(user: &User, agent: &str) -> String {
    user.call("agent.show", json!({"agent": agent})).unwrap()["agent"]["state"]
        .as_str()
        .unwrap()
        .to_owned()
}

fn advance(user: &User, ms: u64) {
    user.call("test.advance", json!({"ms": ms})).unwrap();
}

/// The number of the request a held call's answer names.
fn held(answer: Answer) -> u64 {
    assert!(!answer.error, "an error: {}", answer.text);
    let rest = answer
        .text
        .strip_prefix("Waiting for the user's approval, request #")
        .unwrap_or_else(|| panic!("not held: {}", answer.text));
    rest.split_once('.').unwrap().0.parse().unwrap()
}

/// A read of `.env` the gate holds for the user: its number.
fn held_read(mcp: &Mcp) -> u64 {
    held(mcp.call("fs_read", json!({"path": ".env"})))
}

/// Every prompt the fake agents were sent, oldest first.
fn prompts(user: &User) -> Vec<String> {
    user.received_requests("session/prompt")
        .iter()
        .map(|p| {
            p["params"]["prompt"][0]["text"]
                .as_str()
                .unwrap()
                .to_owned()
        })
        .collect()
}

/// The reminders the agents were sent, as the prompts that hold one.
fn reminders(user: &User) -> Vec<String> {
    prompts(user)
        .into_iter()
        .filter(|prompt| prompt.contains(MARK))
        .collect()
}

/// Lets a sweep run that would send something, then says nothing was.
fn none_sent(user: &User) {
    std::thread::sleep(Duration::from_millis(400));
    assert!(reminders(user).is_empty(), "{:#?}", reminders(user));
}

fn remind(user: &User, minutes: Value) -> Value {
    user.call("sessions.set", json!({"remind": minutes}))
        .unwrap()
}

#[test]
fn a_request_unanswered_after_the_delay_reminds_its_agent_once() {
    let user = user();
    let (_id, mcp, _) = session(&user);
    let number = held_read(&mcp);

    advance(&user, 2 * MINUTE);
    none_sent(&user);
    advance(&user, MINUTE + 1_000);

    eventually("the reminder", || reminders(&user).len() == 1);
    let reminder = &reminders(&user)[0];
    assert!(
        reminder.contains(&format!(
            "Still no answer to request #{number}, a call held for approval: fs_read"
        )),
        "{reminder}"
    );
    assert!(reminder.contains("(3 min)"), "{reminder}");
    assert!(
        reminder.contains(
            "Go on with what does not need it; if nothing can go on without it, say what blocks \
             you and end your turn."
        ),
        "{reminder}"
    );
    assert!(!reminder.contains("hunter2"), "{reminder}");
}

#[test]
fn a_request_answered_before_the_delay_sends_no_reminder() {
    let user = user();
    let (_id, mcp, _) = session(&user);
    let number = held_read(&mcp);
    advance(&user, 2 * MINUTE);

    user.call("approval.deny", json!({"number": number}))
        .unwrap();
    advance(&user, 10 * MINUTE);

    none_sent(&user);
}

#[test]
fn a_reminder_is_sent_once_never_again_for_that_request() {
    let user = user();
    let (id, mcp, _) = session(&user);
    held_read(&mcp);
    advance(&user, 4 * MINUTE);
    eventually("the reminder", || reminders(&user).len() == 1);
    eventually("the reminder's turn", || state(&user, &id) == "idle");

    advance(&user, 30 * MINUTE);
    advance(&user, 60 * MINUTE);
    std::thread::sleep(Duration::from_millis(400));
    assert_eq!(reminders(&user).len(), 1);

    // Nor after a restart: what was sent is in the store.
    assert!(user.run(&["daemon", "stop"]).status.success());
    user.status();
    advance(&user, 30 * MINUTE);
    std::thread::sleep(Duration::from_millis(400));
    assert_eq!(reminders(&user).len(), 1);
}

#[test]
fn the_answer_after_the_reminder_is_delivered_as_today() {
    let user = user();
    let (id, mcp, _) = session(&user);
    let number = held_read(&mcp);
    advance(&user, 4 * MINUTE);
    eventually("the reminder", || reminders(&user).len() == 1);
    eventually("the reminder's turn", || state(&user, &id) == "idle");

    user.call("approval.deny", json!({"number": number}))
        .unwrap();

    eventually("the answer", || {
        prompts(&user).iter().any(|prompt| {
            prompt.contains("[flottille:approval]")
                && prompt.contains(&format!("Request #{number}"))
                && prompt.contains("was refused by the user")
        })
    });
    assert_eq!(reminders(&user).len(), 1);
}

#[test]
fn reminders_turned_off_send_none() {
    let user = user();
    assert_eq!(
        user.call("sessions.show", json!({})).unwrap()["remind"],
        3,
        "on, 3 minutes, by default"
    );
    assert_eq!(remind(&user, json!("off"))["remind"], "off");
    let (_id, mcp, _) = session(&user);
    held_read(&mcp);

    advance(&user, 60 * MINUTE);

    none_sent(&user);
}

#[test]
fn the_delay_set_in_the_settings_is_the_one_used() {
    let user = user();
    assert_eq!(remind(&user, json!(10))["remind"], 10);
    let file = user.path("config/flottille/sessions.toml");
    assert_eq!(
        std::fs::read_to_string(&file).unwrap(),
        "remind_unanswered_minutes = 10\n"
    );
    for wrong in [json!(0), json!(31), json!("soon")] {
        let refused = user
            .call("sessions.set", json!({"remind": wrong}))
            .unwrap_err();
        assert_eq!(refused.0, "invalid-params", "{wrong}");
    }
    let (_id, mcp, _) = session(&user);
    held_read(&mcp);

    advance(&user, 9 * MINUTE);
    none_sent(&user);
    advance(&user, MINUTE + 1_000);

    eventually("the reminder", || reminders(&user).len() == 1);
    assert!(reminders(&user)[0].contains("(10 min)"));
}

#[test]
fn a_question_unanswered_after_the_delay_reminds_its_agent_once() {
    let user = user();
    let (_id, mcp, _) = session(&user);
    let asked = mcp.call(
        "ask",
        json!({"question": "Which format first, CSV or JSON?"}),
    );
    assert!(!asked.error, "{}", asked.text);

    advance(&user, 4 * MINUTE);

    eventually("the reminder", || reminders(&user).len() == 1);
    let reminder = &reminders(&user)[0];
    assert!(
        reminder.contains("Still no answer to your question: Which format first, CSV or JSON?"),
        "{reminder}"
    );
}

/// The time `ms` ago, on the real clock a restarted daemon's starts from.
fn ago(ms: u64) -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_millis() as i64
        - ms as i64
}

/// With the daemon stopped: the request `number` held at `held`, and the reminders begun at
/// `since` (the first start of this version).
fn moved_while_stopped(user: &User, number: u64, held: i64, since: i64) {
    let db = rusqlite::Connection::open(user.path("state/flottille/flottille.db")).unwrap();
    db.execute(
        "UPDATE approval_requests SET created_at = ?1 WHERE number = ?2",
        rusqlite::params![held, number as i64],
    )
    .unwrap();
    db.execute("UPDATE unanswered_since SET at = ?1", [since])
        .unwrap();
}

#[test]
fn an_overdue_reminder_is_sent_once_when_the_daemon_starts() {
    let user = user();
    let (_id, mcp, _) = session(&user);
    let number = held_read(&mcp);
    assert!(user.run(&["daemon", "stop"]).status.success());
    // Held 4 minutes ago, while the daemon was off a few minutes: due one minute before the start.
    moved_while_stopped(&user, number, ago(4 * MINUTE), 0);

    user.status();

    eventually("the reminder at start", || reminders(&user).len() == 1);
    assert!(reminders(&user)[0].contains(&format!("request #{number}")));
}

#[test]
fn a_request_due_long_before_the_daemon_started_is_not_reminded() {
    let user = user();
    let (_id, mcp, _) = session(&user);
    let number = held_read(&mcp);
    assert!(user.run(&["daemon", "stop"]).status.success());
    // Held an hour ago: the daemon was off long, and the session is left at rest.
    moved_while_stopped(&user, number, ago(60 * MINUTE), 0);

    user.status();
    advance(&user, 10 * MINUTE);

    none_sent(&user);
}

#[test]
fn a_request_held_before_this_version_first_started_is_never_reminded() {
    let user = user();
    let (_id, mcp, _) = session(&user);
    let number = held_read(&mcp);
    assert!(user.run(&["daemon", "stop"]).status.success());
    // The upgrade: the reminders begin after the request was held.
    moved_while_stopped(&user, number, ago(MINUTE), ago(0) + 1_000);

    user.status();
    advance(&user, 10 * MINUTE);

    none_sent(&user);
}

#[test]
fn a_reminder_queued_while_its_request_is_answered_is_not_read() {
    let user = user();
    user.fake_script(json!({"turns": [
        {"when": "busy", "do": [{"hold": "release"}]}
    ]}));
    let (id, mcp, _) = session(&user);
    user.call("agent.send", json!({"agent": id, "message": "busy"}))
        .unwrap();
    eventually("the busy turn", || state(&user, &id) == "working");
    let number = held_read(&mcp);
    advance(&user, 4 * MINUTE);
    let reminder = format!("unanswered-request-{number}");
    let stored = || {
        let db = rusqlite::Connection::open(user.path("state/flottille/flottille.db")).unwrap();
        db.query_row(
            "SELECT state FROM deliveries WHERE id = ?1",
            [&reminder],
            |row| row.get::<_, String>(0),
        )
        .ok()
    };
    eventually("the reminder queued", || {
        stored().as_deref() == Some("queued")
    });

    user.call("approval.deny", json!({"number": number}))
        .unwrap();
    std::fs::write(user.path("fake/release"), "").unwrap();

    eventually("the answer", || {
        prompts(&user).iter().any(|prompt| {
            prompt.contains("[flottille:approval]") && prompt.contains("was refused by the user")
        })
    });
    eventually("the turn of the answer", || state(&user, &id) == "idle");
    assert!(reminders(&user).is_empty(), "{:#?}", reminders(&user));
    assert_eq!(stored().as_deref(), Some("withdrawn"));
}

#[test]
fn a_vault_entry_asked_unanswered_after_the_delay_reminds_its_agent_once() {
    let user = user();
    let (_id, mcp, _) = session(&user);
    // An agent has the vault while its project sees an entry.
    user.call(
        "vault.set",
        json!({"name": "registry-token", "secret": "inv3nted-registry-t0ken", "project": "app"}),
    )
    .unwrap();
    let ask = || {
        mcp.call(
            "vault",
            json!({"action": "ask", "name": "staging-login", "why": "to sign in to staging",
                "url": "https://staging.example.com/login"}),
        )
    };
    eventually("the vault given", || !ask().error);

    advance(&user, 4 * MINUTE);

    eventually("the reminder", || reminders(&user).len() == 1);
    let reminder = &reminders(&user)[0];
    assert!(
        reminder.contains("a vault entry asked: staging-login: to sign in to staging"),
        "{reminder}"
    );
    advance(&user, 30 * MINUTE);
    std::thread::sleep(Duration::from_millis(400));
    assert_eq!(reminders(&user).len(), 1);
}

#[test]
fn an_ended_agent_is_not_woken() {
    let user = user();
    let (id, mcp, _) = session(&user);
    held_read(&mcp);
    user.call("agent.stop", json!({"agent": id})).unwrap();
    eventually("the end", || state(&user, &id) == "ended");
    let before = prompts(&user).len();

    advance(&user, 10 * MINUTE);

    none_sent(&user);
    assert_eq!(prompts(&user).len(), before);
    assert_eq!(state(&user, &id), "ended");
}
