//! Codex agents end to end: the daemon starts Flottille's Codex bridge, which drives the fake
//! `codex` (`crates/flottille-fake-codex`). No real agent ever runs here.

use crate::common;

use std::path::PathBuf;
use std::time::{Duration, Instant};

use common::User;
use serde_json::{Value, json};

/// A user with Codex alone enabled, on the fake `codex`, and a project `app` over a throwaway
/// repository with one commit.
fn user_with_codex() -> (User, PathBuf) {
    with_codex(User::with_fake_codex())
}

/// The same, of a user on the fake `codex` whose daemon has not started.
fn with_codex(user: User) -> (User, PathBuf) {
    user.write_providers("[claude]\nenabled = false\n[codex]\nenabled = true\n");
    let folder = user.path("work/app");
    user.git_init(&folder);
    std::fs::write(folder.join("README.md"), "app\n").unwrap();
    user.git(&folder, &["add", "."]);
    user.git(&folder, &["commit", "--quiet", "-m", "start"]);
    user.call("project.add", json!({"folder": folder, "name": "app"}))
        .unwrap();
    (user, folder)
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

fn events_until(user: &User, agent: &str, after: u64, name: &str) -> Vec<Value> {
    let of = |event: &Value| event["data"]["agent"] == agent;
    let watch = user.watch(&["--after", &after.to_string()]);
    watch
        .until(|e| of(e) && e["name"] == name)
        .into_iter()
        .filter(of)
        .collect()
}

fn agent(user: &User, id: &str) -> Value {
    user.call("agent.show", json!({"agent": id})).unwrap()["agent"].clone()
}

/// The messages the fake `codex` read, of one method.
fn sent(user: &User, method: &str) -> Vec<Value> {
    user.codex_received()
        .into_iter()
        .filter_map(|e| e.get("received").cloned())
        .filter(|m| m["method"] == method)
        .collect()
}

fn eventually(what: &str, check: impl Fn() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(20);
    while !check() {
        assert!(Instant::now() < deadline, "{what} never happened");
        std::thread::sleep(Duration::from_millis(50));
    }
}

#[test]
fn the_daemon_runs_a_codex_agent_through_the_bridge_with_its_bare_session() {
    let (user, folder) = user_with_codex();
    user.codex_script(json!({"turns": [{"when": "hello", "do": [{"say": "Hello!"}]}]}));

    let (id, after) = run(&user, "hello");

    let events = events_until(&user, &id, after, "agent.turn_ended");
    assert!(
        events
            .iter()
            .any(|e| e["name"] == "agent.message" && e["data"]["text"] == "Hello!"),
        "{events:?}"
    );
    assert_eq!(events.last().unwrap()["data"]["stop_reason"], "end_turn");
    let agent = agent(&user, &id);
    assert_eq!(agent["provider"], "codex");
    assert_eq!(agent["taken"]["model"], "gpt-fake");
    // What the daemon sent was taken: its instructions, its server with its header, its tools.
    let thread = &sent(&user, "thread/start")[0]["params"];
    assert_eq!(thread["cwd"], folder.to_str().unwrap());
    assert!(
        thread["baseInstructions"].as_str().unwrap().len() > 100,
        "{thread}"
    );
    let server = &thread["config"]["mcp_servers"]["flottille"];
    let url = server["url"].as_str().unwrap();
    assert!(
        url.starts_with("http://127.0.0.1:") && url.ends_with("/mcp"),
        "{url}"
    );
    let headers = server["http_headers"].as_object().unwrap();
    assert_eq!(headers.len(), 1, "{server}");
    assert!(
        headers["Authorization"]
            .as_str()
            .unwrap()
            .starts_with("Bearer "),
        "{server}"
    );
    let tools: Vec<&str> = server["enabled_tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t.as_str().unwrap())
        .collect();
    for tool in ["fs_read", "run", "report", "ask"] {
        assert!(tools.contains(&tool), "{tools:?}");
    }
    assert_eq!(thread["environments"], json!([]));
    assert_eq!(
        agent["native_id"],
        sent(&user, "turn/start")[0]["params"]["threadId"]
    );
}

#[test]
fn a_codex_session_s_thread_is_deleted_when_flottille_forgets_it() {
    let (user, _) = user_with_codex();
    // A thread it left cannot be resumed: its death is followed by a new session.
    user.codex_script(
        json!({"resume_error": true, "turns": [{"when": "boom", "do": [{"die": 3}]}]}),
    );
    let (id, after) = run(&user, "hello");
    events_until(&user, &id, after, "agent.turn_ended");
    let native = agent(&user, &id)["native_id"].as_str().unwrap().to_owned();
    let thread = user.path(&format!("codex/threads/{native}"));
    assert!(thread.exists());

    // Its process dies and its thread cannot be resumed: a new session replaces the old one,
    // which nothing will open again (the message, among its latest, kills the next ones too,
    // until the agent fails).
    let sent_at = user
        .call("agent.send", json!({"agent": id, "message": "boom"}))
        .unwrap()["after"]
        .as_u64()
        .unwrap();
    events_until(&user, &id, sent_at, "agent.replaced");

    eventually("the thread deleted", || !thread.exists());
    let deleted = sent(&user, "thread/delete");
    assert_eq!(deleted[0]["params"], json!({"threadId": native}));
}

#[test]
fn a_stopped_codex_root_keeps_its_thread_to_be_resumed() {
    let (user, _) = user_with_codex();
    let (id, after) = run(&user, "hello");
    events_until(&user, &id, after, "agent.turn_ended");
    let native = agent(&user, &id)["native_id"].as_str().unwrap().to_owned();
    let thread = user.path(&format!("codex/threads/{native}"));

    user.call("agent.stop", json!({"agent": id})).unwrap();
    events_until(&user, &id, after, "agent.ended");
    std::thread::sleep(std::time::Duration::from_millis(500));

    assert!(thread.exists());
    assert!(sent(&user, "thread/delete").is_empty());
}

#[test]
fn a_reply_streamed_in_many_deltas_reads_as_one_message() {
    let (user, _) = user_with_codex();
    let pieces = [
        "Available",
        " tool",
        " names",
        ":",
        " `",
        "fs",
        "_list",
        "`.",
    ];
    user.codex_script(json!({"turns": [{"when": "tools", "do": [{"say": pieces}]}]}));

    let (id, after) = run(&user, "tools");

    let events = events_until(&user, &id, after, "agent.turn_ended");
    // The stream, for `watch` and the window, is the reply as it settles.
    let streamed: String = events
        .iter()
        .filter(|e| e["name"] == "agent.message")
        .map(|e| e["data"]["text"].as_str().unwrap())
        .collect();
    assert_eq!(streamed, pieces.concat(), "{events:?}");
    let read = user.call("agent.read", json!({"agent": id})).unwrap();
    let said: Vec<&str> = read["lines"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|l| l.as_str())
        .filter(|l| l.contains(" said: "))
        .collect();
    assert_eq!(said.len(), 1, "{read}");
    assert!(
        said[0].ends_with(" said: Available tool names: `fs_list`."),
        "{said:?}"
    );
}

#[test]
fn a_root_failed_on_a_bare_mode_breach_is_not_resumable() {
    let (user, _) = user_with_codex();
    user.codex_script(json!({"turns": [{"when": "shell", "do": [
        {"item": {"type": "commandExecution", "id": "c-1", "command": "ls"}},
        {"hang": true}]}]}));
    let (id, after) = run(&user, "shell");
    events_until(&user, &id, after, "agent.failed");
    let failed = agent(&user, &id);
    assert!(failed["native_id"].is_string(), "its session is known");
    assert!(
        failed["state_reason"]
            .as_str()
            .unwrap()
            .contains("bare mode"),
        "{failed}"
    );

    let listed = user.call("agent.list", json!({})).unwrap()["agents"]
        .as_array()
        .unwrap()
        .iter()
        .find(|a| a["id"] == id.as_str())
        .cloned()
        .unwrap();
    assert_eq!(listed["resumable"], false);
    let (_, refusal) = user.call("agent.resume", json!({"agent": id})).unwrap_err();
    assert!(refusal.contains("bare mode"), "{refusal}");
}

#[test]
fn the_switches_codex_ignores_are_a_warning_of_their_own_kind() {
    let (user, _) = user_with_codex();
    user.codex_script(json!({"unknown": ["features.goals"]}));
    let (id, after) = run(&user, "hello");
    events_until(&user, &id, after, "agent.turn_ended");

    let listed = user.call("provider.list", json!({})).unwrap();

    let codex = listed["providers"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["name"] == "codex")
        .unwrap();
    let kinds = codex["warning_kinds"].as_array().unwrap();
    let at = kinds.iter().position(|kind| kind == "switches").unwrap();
    let warning = codex["warnings"][at].as_str().unwrap();
    assert!(warning.ends_with(": features.goals"), "{warning}");
    assert_eq!(codex["ready"], true);
}

/// Seconds since the epoch, `ahead` from now, as Codex says a reset.
fn seconds_ahead(ahead: u64) -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs()
        + ahead
}

/// The limits of a provider's account, as `provider.list` gives them.
fn limits(user: &User, provider: &str) -> Value {
    let listed = user.call("provider.list", json!({})).unwrap();
    listed["providers"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["name"] == provider)
        .unwrap()["limits"]
        .clone()
}

/// What `flottille provider list` prints.
fn listed_text(user: &User) -> String {
    let output = user.run(&["provider", "list"]);
    assert!(output.status.success());
    String::from_utf8(output.stdout).unwrap()
}

fn window(used: u64, minutes: u64, resets: u64) -> Value {
    json!({"usedPercent": used, "windowDurationMins": minutes, "resetsAt": resets})
}

#[test]
fn codexs_usage_windows_are_listed_and_follow_its_turns() {
    let (user, _) = with_codex(User::with_fake_codex().with_env("FLOTTILLE_TEST_CLOCK", "1"));
    let (soon, later) = (seconds_ahead(3600), seconds_ahead(5 * 86_400));
    user.codex_script(json!({
        "limits": {"limitId": "codex", "primary": window(67, 300, soon),
            "secondary": window(11, 10_080, later)},
        "turns": [{"when": "again", "do": [
            // Another meter's, then this one's: the window it leaves out stays.
            {"limits": {"limitId": "other", "primary": window(99, 300, soon)}},
            {"limits": {"limitId": "codex", "primary": window(70, 300, soon), "secondary": null}},
            {"say": "Done"},
        ]}],
    }));
    assert_eq!(limits(&user, "codex"), Value::Null, "none before a session");
    let (id, after) = run(&user, "hello");
    events_until(&user, &id, after, "agent.turn_ended");

    let weekly = json!({"minutes": 10_080, "used_percent": 11, "resets_at": later * 1000});
    let of = |used: u64| json!([{"minutes": 300, "used_percent": used, "resets_at": soon * 1000}, weekly]);
    eventually("the limits are listed", || limits(&user, "codex") == of(67));
    assert_eq!(limits(&user, "claude"), Value::Null, "Claude gives none");
    let said = listed_text(&user);
    let line = said
        .lines()
        .find(|line| line.contains("5-hour limit: 67% used, resets "))
        .unwrap_or_else(|| panic!("{said}"));
    assert!(
        line.contains(" · Weekly limit: 11% used, resets on "),
        "{line}"
    );

    user.call("agent.send", json!({"agent": id, "message": "again"}))
        .unwrap();
    eventually("the turn's limits are listed", || {
        limits(&user, "codex") == of(70)
    });

    // A window that has reset says nothing true any more.
    user.call("test.advance", json!({"ms": 2 * 3_600_000}))
        .unwrap();
    assert_eq!(limits(&user, "codex"), json!([weekly]));
}

#[test]
fn a_codex_that_gives_no_limits_shows_none() {
    let (user, _) = user_with_codex();
    let (id, after) = run(&user, "hello");
    events_until(&user, &id, after, "agent.turn_ended");

    assert_eq!(sent(&user, "account/rateLimits/read").len(), 1);
    assert_eq!(limits(&user, "codex"), Value::Null);
    let said = listed_text(&user);
    assert!(!said.contains("limit"), "{said}");
}

/// A Codex session that said hello, its account's limits read or not by its end.
fn said_hello(user: &User) {
    let (id, after) = run(user, "hello");
    events_until(user, &id, after, "agent.turn_ended");
}

#[test]
fn a_failed_read_of_the_limits_keeps_those_known_and_a_refused_one_says_there_is_none() {
    let (user, _) = user_with_codex();
    let known = json!([{"minutes": 300, "used_percent": 67, "resets_at": null}]);
    user.codex_script(json!({"limits": {"limitId": "codex",
        "primary": {"usedPercent": 67, "windowDurationMins": 300, "resetsAt": null}}}));
    said_hello(&user);
    assert_eq!(limits(&user, "codex"), known);

    // Another session, whose read fails.
    user.codex_script(json!({"limits_error": -32603}));
    said_hello(&user);
    assert_eq!(sent(&user, "account/rateLimits/read").len(), 2);
    assert_eq!(
        limits(&user, "codex"),
        known,
        "the failed read says nothing"
    );

    // One whose read is refused: the account has none.
    user.codex_script(json!({}));
    said_hello(&user);
    assert_eq!(limits(&user, "codex"), Value::Null);
}

#[test]
fn the_limits_go_when_codex_is_signed_in_or_out() {
    let (user, _) = with_codex(User::with_fake_codex().with_sign_in_programs(&["codex"]));
    user.sign_in_script(
        "codex",
        json!({"limits": {"limitId": "codex",
            "primary": {"usedPercent": 67, "windowDurationMins": 300, "resetsAt": null}}}),
    );
    said_hello(&user);
    assert!(limits(&user, "codex").is_array());

    user.call("signin.sign_out", json!({"program": "codex"}))
        .unwrap();
    assert_eq!(limits(&user, "codex"), Value::Null, "signed out");

    said_hello(&user);
    assert!(limits(&user, "codex").is_array());
    user.call("signin.start", json!({"program": "codex"}))
        .unwrap();
    user.approve_sign_in("codex");
    eventually("the limits of the account before are gone", || {
        limits(&user, "codex").is_null()
    });
}

#[test]
fn codex_s_limits_are_read_again_while_something_waits() {
    let (user, _) = with_codex(User::with_fake_codex().with_env("FLOTTILLE_TEST_CLOCK", "1"));
    let (soon, later) = (seconds_ahead(3600), seconds_ahead(5 * 86_400));
    let limits = |used: u64| {
        json!({"limitId": "codex", "primary": window(20, 300, soon),
            "secondary": window(used, 10_080, later)})
    };
    let turns = json!([{"when": "hello", "do": [], "error": {
        "message": "You've hit your usage limit.", "codexErrorInfo": "usageLimitExceeded"}}]);
    user.codex_script(json!({"limits": limits(100), "turns": turns}));
    let first = run(&user, "work").0;
    eventually("the limits", || !self::limits(&user, "codex").is_null());
    eventually("its turn ends", || agent(&user, &first)["state"] == "idle");

    let id = run(&user, "hello").0;

    // Its words say no reset: the account's full window does.
    eventually("the limit", || agent(&user, &id)["quota"].is_object());
    assert_eq!(agent(&user, &id)["quota"]["reset_at"], later * 1000);

    // The limit is lifted days before: read again, with no turn.
    user.codex_script(json!({"limits": limits(3)}));
    user.call("test.advance", json!({"ms": 16 * 60_000}))
        .unwrap();
    eventually("it goes on", || {
        sent(&user, "turn/start")
            .iter()
            .any(|turn| turn.to_string().contains("Your quota has reset"))
    });
}

#[test]
fn a_codex_limit_its_windows_do_not_show_is_not_tried_at_each_reading() {
    let (user, _) = with_codex(User::with_fake_codex().with_env("FLOTTILLE_TEST_CLOCK", "1"));
    let limits = json!({"limitId": "codex", "primary": window(20, 300, seconds_ahead(4 * 3600)),
        "secondary": window(30, 10_080, seconds_ahead(5 * 86_400))});
    let refused = json!({"message": "You've hit your usage limit.",
        "codexErrorInfo": "usageLimitExceeded"});
    user.codex_script(json!({"limits": limits, "turns": [
        {"when": "hello", "do": [], "error": refused},
        {"when": "continue where you stopped", "do": [], "error": refused}]}));
    let id = run(&user, "hello").0;
    eventually("the limit", || agent(&user, &id)["quota"].is_object());
    assert_eq!(agent(&user, &id)["quota"]["reset_at"], Value::Null);
    let tries = || {
        sent(&user, "turn/start")
            .iter()
            .filter(|turn| turn.to_string().contains("continue where you stopped"))
            .count()
    };

    for quarter in 1..=3 {
        user.call("test.advance", json!({"ms": 16 * 60_000}))
            .unwrap();
        eventually("the one try", || tries() == 1);
        eventually("it waits", || agent(&user, &id)["quota"].is_object());
        std::thread::sleep(Duration::from_millis(1_000));
        assert_eq!(tries(), 1, "quarter {quarter}: it is read again, not tried");
    }
    let rows = user.call("notifications.list", json!({})).unwrap()["notifications"].clone();
    let told = rows.as_array().unwrap().iter();
    assert_eq!(told.filter(|row| row["kind"] == "usage_limit").count(), 1);
}
