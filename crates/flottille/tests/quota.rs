//! The scenarios of a spent quota (`docs/design.md` §5.9): the provider's words recognised at the
//! end of a turn, the reset read with its zone and stored, the limit told once for all the sessions
//! of the account, nothing tried before it is over, the sessions resumed then, a few at a time, unless
//! the user said not to, a message of the user's tried at once, and a restart keeping it all. The agent is the fake ACP agent, which reports a limit as the bridge does
//! (`agent.provider_limit`, Claude's words in it); the clock is the one the daemon's tests move (`FLOTTILLE_TEST_CLOCK`, `test.advance`), so no test
//! waits for a reset.

use crate::common;

use std::time::{Duration, Instant};

use common::User;
use common::mcp::{Mcp, server_of};
use jiff::Timestamp;
use jiff::tz::TimeZone;
use serde_json::{Value, json};

const RESUME: &str = "Your quota has reset: continue where you stopped.";
/// What every message that lets a session go on says, a try's too.
const GO_ON: &str = "continue where you stopped.";
const MINUTE: u64 = 60_000;

/// The step in which the provider reports a spent limit, as the bridge does at the end of a turn.
fn limit(message: &str) -> Value {
    json!({"update": {"sessionUpdate": "session_info_update", "_meta": {"jetbrains": {"air":
        {"sessionFailure": {"severity": "error", "category": "limit", "message": message}}}}}})
}

fn user() -> User {
    user_with(json!([]))
}

/// The same, whose agents play `turns` too: a process reads its script as it starts.
fn user_with(turns: Value) -> User {
    let user = User::with_fake_agent().with_env("FLOTTILLE_TEST_CLOCK", "1");
    let mut turns = turns.as_array().unwrap().clone();
    let known = json!([
        {"when": "hello", "do": [
            limit("You've hit your weekly limit · resets 1pm (Europe/Paris)")]},
        {"when": "unreadable", "do": [limit("You've hit your limit · resets whenever")]},
        {"when": "funds", "do": [
            limit("Your org is out of usage · add funds to continue")]},
        {"when": "rejected", "do": [limit("Request rejected by the provider")]},
        {"when": "quoting", "do": [
            {"say": "You've hit your limit · resets 3pm (Europe/Paris)"}]},
    ]);
    turns.extend(known.as_array().unwrap().clone());
    user.fake_script(json!({"turns": turns}));
    user
}

/// The step in which the provider's service fails, no limit in it.
fn broken() -> Value {
    json!({"update": {"sessionUpdate": "session_info_update", "_meta": {"jetbrains": {"air":
        {"sessionFailure": {"severity": "error", "category": "service",
            "message": "API Error: connection refused"}}}}}})
}

fn eventually(what: &str, check: impl Fn() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(20);
    while !check() {
        assert!(Instant::now() < deadline, "{what} never happened");
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// Another session of the project, started with `message`.
fn started(user: &User, message: &str) -> String {
    let answer = user
        .call("agent.run", json!({"project": "app", "message": message}))
        .unwrap();
    answer["agent"]["id"].as_str().unwrap().to_owned()
}

/// Another session of the project that its account's limit stopped too.
fn limited(user: &User) -> String {
    limited_by(user, "hello")
}

/// The same, its first message `message`.
fn limited_by(user: &User, message: &str) -> String {
    let id = started(user, message);
    eventually("its limit", || quota(user, &id).is_object());
    id
}

/// The notifications of the usage limits.
fn told(user: &User) -> Vec<Value> {
    user.call("notifications.list", json!({})).unwrap()["notifications"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|row| row["kind"] == "usage_limit")
        .cloned()
        .collect()
}

/// A project `app` over a throwaway repository and a root agent started in its folder with
/// `message`, idle once its first turn ended: its id.
fn session(user: &User, message: &str) -> String {
    move_clock_to(user, 8, 0);
    let folder = user.path("work/app");
    user.git_init(&folder);
    std::fs::write(folder.join("README.md"), "app\n").unwrap();
    user.git(&folder, &["add", "README.md"]);
    user.git(&folder, &["commit", "--quiet", "-m", "start"]);
    user.call("project.add", json!({"folder": folder, "name": "app"}))
        .unwrap();
    let answer = user
        .call("agent.run", json!({"project": "app", "message": message}))
        .unwrap();
    let id = answer["agent"]["id"].as_str().unwrap().to_owned();
    eventually("the first turn", || {
        prompts(user).len() == 1 && show(user, &id)["state"] == "idle"
    });
    id
}

fn show(user: &User, agent: &str) -> Value {
    user.call("agent.show", json!({"agent": agent})).unwrap()["agent"].clone()
}

fn quota(user: &User, agent: &str) -> Value {
    show(user, agent)["quota"].clone()
}

fn listed_quota(user: &User, agent: &str) -> Value {
    let list = user.call("agent.list", json!({})).unwrap();
    list["agents"]
        .as_array()
        .unwrap()
        .iter()
        .find(|a| a["id"] == agent)
        .unwrap()["quota"]
        .clone()
}

/// The texts of the prompts the fake agent took.
fn prompts(user: &User) -> Vec<String> {
    user.received_requests("session/prompt")
        .iter()
        .map(|request| request["params"]["prompt"].to_string())
        .collect()
}

fn resumes(user: &User) -> usize {
    prompts(user)
        .iter()
        .filter(|prompt| prompt.contains(GO_ON))
        .count()
}

fn now(user: &User) -> u64 {
    user.call("test.advance", json!({"ms": 0})).unwrap()["now"]
        .as_u64()
        .unwrap()
}

fn advance(user: &User, ms: u64) {
    user.call("test.advance", json!({"ms": ms})).unwrap();
}

/// The agent's MCP session, for the first one opened.
fn mcp(user: &User) -> Mcp {
    let (url, authorization) = server_of(user, 0);
    Mcp::initialize(&url, &authorization)
}

/// Its agent asks to be woken in 20 minutes, which come.
fn woken(user: &User, mcp: &Mcp, why: &str) {
    let wake = mcp.call("wake", json!({"minutes": 20, "why": why}));
    assert!(!wake.error, "{}", wake.text);
    advance(user, 21 * MINUTE);
    std::thread::sleep(Duration::from_millis(500));
}

fn prompted_with(user: &User, text: &str) -> bool {
    prompts(user).iter().any(|prompt| prompt.contains(text))
}

/// Moves the daemon's clock to the next `hour`:`minute` in Paris, far from every reset the fake
/// agent says (1pm, 3pm), so that no test depends on the real time of day.
fn move_clock_to(user: &User, hour: i8, minute: i8) {
    let paris = TimeZone::get("Europe/Paris").unwrap();
    let here = Timestamp::from_millisecond(now(user) as i64)
        .unwrap()
        .to_zoned(paris.clone());
    let at = |date: jiff::civil::Date| date.at(hour, minute, 0, 0).to_zoned(paris.clone()).unwrap();
    let mut target = at(here.date());
    if target <= here {
        target = at(here.date().tomorrow().unwrap());
    }
    let wait = target.timestamp().as_millisecond() - here.timestamp().as_millisecond();
    advance(user, wait as u64);
}

fn resume_setting(user: &User, on: bool) {
    user.call("sessions.set", json!({"resume": on})).unwrap();
}

/// The reset the session waits for, after `advance`ing past it is due.
fn reset_at(user: &User, agent: &str) -> u64 {
    quota(user, agent)["reset_at"].as_u64().expect("a reset")
}

fn past_the_reset(user: &User, agent: &str) {
    let due = reset_at(user, agent) + MINUTE;
    advance(user, due.saturating_sub(now(user)) + 1_000);
}

#[test]
fn a_spent_quota_is_recognised_and_its_reset_read_in_its_zone() {
    let user = user();
    let id = session(&user, "hello");
    let said = now(&user);

    let wait = quota(&user, &id);

    let reset = wait["reset_at"].as_u64().expect("a reset read");
    assert!(reset > said && reset <= said + 24 * 60 * MINUTE, "{wait}");
    let paris = Timestamp::from_millisecond(reset as i64)
        .unwrap()
        .to_zoned(TimeZone::get("Europe/Paris").unwrap());
    assert_eq!(paris.strftime("%H:%M").to_string(), "13:00");
    assert_eq!(wait["resume"], true, "on by default");
    assert_eq!(listed_quota(&user, &id), wait, "the list says it too");
    assert_eq!(show(&user, &id)["state"], "idle");
}

#[test]
fn a_limit_with_no_known_reset_is_tried_by_one_session_later_and_later() {
    let user = user_with(json!([{"when": GO_ON, "times": 1, "do": [
        limit("You've hit your limit · resets whenever")]}]));
    let id = session(&user, "unreadable");
    let other = limited_by(&user, "unreadable");
    let wait = quota(&user, &id);
    assert_eq!(wait["reset_at"], Value::Null, "{wait}");
    assert_eq!(wait["resume"], false);

    advance(&user, 14 * MINUTE);
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(resumes(&user), 0, "not at once");
    advance(&user, 2 * MINUTE);
    eventually("one tries", || resumes(&user) == 1);
    eventually("it waits again", || quota(&user, &id).is_object());
    assert!(!prompted_with(&user, RESUME), "nobody knows that it reset");
    advance(&user, 40 * MINUTE);
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(resumes(&user), 1, "an hour now, and one alone");
    assert!(quota(&user, &other).is_object());

    // The next is the one that tried the least. It runs: it is over for both.
    advance(&user, 21 * MINUTE);
    eventually("the other tries", || quota(&user, &other).is_null());
    eventually("it tries again", || resumes(&user) >= 2);
    advance(&user, 31_000);
    eventually("the other goes on", || resumes(&user) == 3);
    eventually("neither waits", || {
        quota(&user, &id).is_null() && quota(&user, &other).is_null()
    });
    assert_eq!(told(&user).len(), 1, "told once, not at each try");
}

#[test]
fn an_agent_quoting_the_limit_message_does_not_wait_for_a_reset() {
    let user = user();
    resume_setting(&user, true);

    let id = session(&user, "quoting");

    assert_eq!(quota(&user, &id), Value::Null, "its own words are no limit");
    advance(&user, 8 * 24 * 60 * MINUTE);
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(resumes(&user), 0);
}

#[test]
fn a_passing_refusal_holds_its_session_alone_a_few_minutes() {
    let user = user();
    let id = session(&user, "rejected");

    let wait = quota(&user, &id);
    assert!(wait.is_object(), "it waits: {wait}");
    assert_eq!(wait["reset_at"], Value::Null);
    std::thread::sleep(Duration::from_millis(300));
    assert!(told(&user).is_empty(), "no limit of the account's");
    // Another agent of the account is not held.
    let launched = mcp(&user).call(
        "agent_launch",
        json!({"kind": "child", "title": "Export", "brief": "Write the export."}),
    );
    assert!(!launched.error, "{}", launched.text);
    eventually("the child runs", || {
        prompted_with(&user, "Write the export.")
    });
    assert_eq!(resumes(&user), 0);

    advance(&user, 4 * MINUTE);
    eventually("it tries again", || resumes(&user) == 1);
    eventually("it waits no more", || quota(&user, &id).is_null());
}

#[test]
fn a_turn_without_the_limit_is_no_wait() {
    let user = user();
    let id = session(&user, "work");

    assert_eq!(quota(&user, &id), Value::Null);
}

#[test]
fn a_limited_session_resumes_at_the_reset_by_default() {
    let user = user();
    let id = session(&user, "hello");
    assert_eq!(quota(&user, &id)["resume"], true);

    // Before the reset and its margin: nothing.
    let due = reset_at(&user, &id) + MINUTE;
    advance(&user, due - now(&user) - 2_000);
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(resumes(&user), 0, "not before the reset");

    advance(&user, 3_000);
    eventually("the resume", || resumes(&user) == 1);
    eventually("the turn it starts ends", || {
        show(&user, &id)["state"] == "idle" && quota(&user, &id).is_null()
    });

    advance(&user, 7 * 24 * 60 * MINUTE);
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(resumes(&user), 1, "never twice");
}

#[test]
fn with_the_setting_off_nothing_is_sent_at_the_reset() {
    let user = user();
    let id = session(&user, "hello");
    resume_setting(&user, false);

    past_the_reset(&user, &id);
    eventually("the wait ends with its reset", || {
        quota(&user, &id).is_null()
    });

    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(resumes(&user), 0);
    assert_eq!(prompts(&user).len(), 1);
}

#[test]
fn the_user_s_choice_not_to_resume_is_kept() {
    let user = user();
    let id = session(&user, "hello");

    let answer = user
        .call("agent.quota_resume", json!({"agent": id, "resume": false}))
        .unwrap();
    assert_eq!(answer["quota"]["resume"], false);
    // Another session of the account hits the limit again, and Flottille restarts.
    limited(&user);
    assert!(user.run(&["daemon", "stop"]).status.success());
    user.status();
    assert_eq!(quota(&user, &id)["resume"], false);
    past_the_reset(&user, &id);
    eventually("the wait ends", || quota(&user, &id).is_null());
    eventually("the other resumes", || resumes(&user) == 1);
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(resumes(&user), 1, "off for this session");
}

#[test]
fn a_session_switched_on_alone_is_resumed_with_the_setting_off() {
    let user = user();
    let id = session(&user, "hello");
    resume_setting(&user, false);

    user.call("agent.quota_resume", json!({"agent": id, "resume": true}))
        .unwrap();
    past_the_reset(&user, &id);

    eventually("the resume", || resumes(&user) == 1);
}

#[test]
fn a_session_that_does_not_wait_has_no_choice_to_make() {
    let user = user();
    let id = session(&user, "work");

    let refused = user
        .call("agent.quota_resume", json!({"agent": id, "resume": true}))
        .unwrap_err();

    assert_eq!(refused.0, "refused", "{refused:?}");
}

#[test]
fn the_user_s_message_tries_at_once() {
    let user = user();
    let id = session(&user, "hello");
    let watch = user.watch(&["--after", "0"]);

    user.call("agent.send", json!({"agent": id, "message": "go on"}))
        .unwrap();

    let cleared = watch.until(|e| e["name"] == "agent.quota" && e["data"]["limited"] == false);
    assert_eq!(cleared.last().unwrap()["data"]["why"], "the user wrote");
    eventually("the second turn", || {
        prompts(&user).len() == 2 && show(&user, &id)["state"] == "idle"
    });
    assert_eq!(quota(&user, &id), Value::Null);

    advance(&user, 8 * 24 * 60 * MINUTE);
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(resumes(&user), 0, "nothing at the old reset");
}

#[test]
fn a_wait_says_its_limit_its_account_and_what_waits() {
    let user = user();
    let id = session(&user, "hello");
    let said = quota(&user, &id);
    assert_eq!(said["limit"], "Weekly", "{said}");
    assert_eq!(said["account"], "Claude");
    assert_eq!(said["waiting"], 0);
    assert_eq!(said["tried_at"], Value::Null);
    assert_eq!(said["again_at"], Value::Null);
    assert_eq!(listed_quota(&user, &id)["limit"], "Weekly", "a list too");

    let mcp = mcp(&user);
    woken(&user, &mcp, "look at the export");
    eventually("it is counted", || quota(&user, &id)["waiting"] == 1);
}

#[test]
fn the_command_line_says_a_usage_limit_and_what_the_provider_says_to_do() {
    let user = user();
    let id = session(&user, "work");
    let ran = |args: &[&str]| {
        let output = user.run(args);
        assert!(output.status.success(), "{args:?}");
        String::from_utf8(output.stdout).unwrap()
    };
    assert!(!ran(&["agent", "show", &id]).contains("Usage limit"));

    let sent = ran(&["agent", "send", &id, "hello", "--follow"]);
    assert!(
        sent.contains("Usage limit reached · Weekly · resumes "),
        "{sent}"
    );
    let shown = ran(&["agent", "show", &id]);
    assert!(
        shown.contains("Usage limit reached · Weekly · resumes "),
        "{shown}"
    );

    // No reset to wait for: the provider's sentence says what to do.
    let says = "Your org is out of usage · add funds to continue";
    let user = self::user();
    let id = session(&user, "funds");
    eventually("its limit", || quota(&user, &id)["sentence"] == says);
    let shown = user.run(&["agent", "show", &id]).stdout;
    let shown = String::from_utf8(shown).unwrap();
    assert!(shown.contains(says), "{shown}");
}

#[test]
fn the_user_has_a_session_try_now() {
    let user = user_with(json!([{"when": "refused your last turn", "do": [
        limit("You've hit your limit · resets whenever")], "times": 1}]));
    let id = session(&user, "unreadable");
    assert_eq!(quota(&user, &id)["reset_at"], Value::Null);

    user.call("agent.quota_try", json!({"agent": id})).unwrap();
    eventually("it tried, in vain", || {
        quota(&user, &id)["tried_at"].is_u64()
    });
    assert_eq!(prompts(&user).len(), 2);

    // One that does not wait has nothing to try.
    let other = started(&user, "work");
    let refused = user
        .call("agent.quota_try", json!({"agent": other}))
        .unwrap_err();
    assert_eq!(refused.0, "refused", "{refused:?}");
}

#[test]
fn the_waits_hold_across_a_restart() {
    let user = user();
    let id = session(&user, "hello");
    let other = limited(&user);
    let before = quota(&user, &id);
    user.call("agent.quota_resume", json!({"agent": id, "resume": false}))
        .unwrap();

    assert!(user.run(&["daemon", "stop"]).status.success());
    user.status();

    let after = quota(&user, &id);
    assert_eq!(after["reset_at"], before["reset_at"]);
    assert_eq!(after["resume"], false, "the session's choice kept");
    assert_eq!(quota(&user, &other)["reset_at"], before["reset_at"]);
    assert_eq!(told(&user).len(), 1);
    assert_eq!(resumes(&user), 0);

    past_the_reset(&user, &other);
    eventually("the other resumes", || resumes(&user) == 1);
}

/// The stored reset moved to an instant already past, the daemon stopped: as if it was down at
/// the reset.
fn reset_passed_while_stopped(user: &User, id: &str) {
    assert!(user.run(&["daemon", "stop"]).status.success());
    let db = rusqlite::Connection::open(user.path("state/flottille/flottille.db")).unwrap();
    let past = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_millis() as i64
        - 10 * MINUTE as i64;
    let moved = db
        .execute(
            "UPDATE quota_waits SET reset_at = ?1 WHERE agent = ?2",
            rusqlite::params![past, id],
        )
        .unwrap();
    assert_eq!(moved, 1);
    db.execute("UPDATE quota_limits SET reset_at = ?1", [past])
        .unwrap();
}

#[test]
fn a_reset_already_past_at_start_resumes_at_once_when_allowed() {
    let user = user();
    let id = session(&user, "hello");
    resume_setting(&user, true);
    reset_passed_while_stopped(&user, &id);

    user.status();

    eventually("the resume at start", || resumes(&user) == 1);
}

#[test]
fn a_reset_already_past_at_start_resumes_nothing_when_not_allowed() {
    let user = user();
    let id = session(&user, "hello");
    resume_setting(&user, false);
    reset_passed_while_stopped(&user, &id);

    user.status();

    eventually("the wait ends", || quota(&user, &id).is_null());
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(resumes(&user), 0);
}

#[test]
fn the_setting_is_kept_beside_the_days() {
    let user = user();
    assert_eq!(
        user.call("sessions.show", json!({})).unwrap()["resume"],
        true
    );
    user.call("sessions.set", json!({"days": 7})).unwrap();

    resume_setting(&user, false);

    let shown = user.call("sessions.show", json!({})).unwrap();
    assert_eq!(shown["resume"], false);
    assert_eq!(shown["days"], 7, "the days kept");
    assert_eq!(
        std::fs::read_to_string(user.path("config/flottille/sessions.toml")).unwrap(),
        "end_inactive_days = 7\nresume_at_reset = false\n"
    );
    let refused = user
        .call("sessions.set", json!({"resume": "yes"}))
        .unwrap_err();
    assert_eq!(refused.0, "invalid-params");
}

#[test]
fn an_ended_session_waits_no_more() {
    let user = user();
    let id = session(&user, "hello");
    resume_setting(&user, true);

    user.call("agent.stop", json!({"agent": id})).unwrap();
    advance(&user, 8 * 24 * 60 * MINUTE);

    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(resumes(&user), 0);
    assert_eq!(quota(&user, &id), Value::Null);
}

#[test]
fn a_setting_turned_off_before_stays_off() {
    let user = user();
    std::fs::create_dir_all(user.path("config/flottille")).unwrap();
    std::fs::write(
        user.path("config/flottille/sessions.toml"),
        "resume_at_reset = false\n",
    )
    .unwrap();

    let id = session(&user, "hello");

    assert_eq!(quota(&user, &id)["resume"], false);
    past_the_reset(&user, &id);
    eventually("the wait ends", || quota(&user, &id).is_null());
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(resumes(&user), 0);
}

#[test]
fn a_reset_with_a_date_is_said_whole() {
    let user = user();
    let paris = TimeZone::get("Europe/Paris").unwrap();
    let day = Timestamp::from_millisecond(now(&user) as i64)
        .unwrap()
        .to_zoned(paris)
        .date()
        .checked_add(jiff::Span::new().days(4))
        .unwrap();
    let words = day.strftime("%b %-d, 1pm (Europe/Paris)");
    user.fake_script(json!({"turns": [{"when": "dated", "do": [
        limit(&format!("You've hit your weekly limit · resets {words}"))]}]}));

    let id = session(&user, "dated");

    let reset = reset_at(&user, &id);
    let at = day.at(13, 0, 0, 0).in_tz("Europe/Paris").unwrap();
    assert_eq!(reset as i64, at.timestamp().as_millisecond());
    let local = Timestamp::from_millisecond(reset as i64)
        .unwrap()
        .to_zoned(TimeZone::system());
    eventually("the notification", || told(&user).len() == 1);
    assert_eq!(
        told(&user)[0]["title"],
        format!(
            "Claude's usage limit is reached, it resets {}",
            local.strftime("%A %-d %B, %H:%M")
        )
    );
}

#[test]
fn nothing_wakes_a_limited_session_before_the_reset() {
    let user = user();
    let id = session(&user, "hello");
    let (url, authorization) = server_of(&user, 0);
    let mcp = Mcp::initialize(&url, &authorization);
    for why in ["look at the export", "look at the import"] {
        let wake = mcp.call("wake", json!({"minutes": 20, "why": why}));
        assert!(!wake.error, "{}", wake.text);
        advance(&user, 21 * MINUTE);
        std::thread::sleep(Duration::from_millis(500));
    }

    assert_eq!(prompts(&user).len(), 1, "what wakes it waits");
    assert!(quota(&user, &id).is_object());

    past_the_reset(&user, &id);
    eventually("the resume", || prompts(&user).len() == 2);
    std::thread::sleep(Duration::from_millis(500));
    let prompts = prompts(&user);
    assert_eq!(prompts.len(), 2, "in one turn");
    for part in [RESUME, "look at the export", "look at the import"] {
        assert!(prompts[1].contains(part), "{part}: {}", prompts[1]);
    }
}

#[test]
fn an_agent_launched_on_a_limited_account_starts_once_the_limit_is_over() {
    let user = user();
    let id = session(&user, "hello");
    let (url, authorization) = server_of(&user, 0);
    let mcp = Mcp::initialize(&url, &authorization);

    let launched = mcp.call(
        "agent_launch",
        json!({"kind": "child", "title": "Export", "brief": "Write the export."}),
    );

    assert!(!launched.error, "{}", launched.text);
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(prompts(&user).len(), 1, "its first message waits");
    let tree = user.call("agent.tree", json!({"agent": id})).unwrap();
    let child = tree["agents"]
        .as_array()
        .unwrap()
        .iter()
        .map(|entry| &entry["agent"])
        .find(|agent| agent["id"] != id.as_str())
        .unwrap_or_else(|| panic!("no child: {}; {tree}", launched.text))
        .clone();
    assert_eq!(child["state"], "idle", "{child}");

    past_the_reset(&user, &id);
    eventually("it starts", || {
        prompts(&user)
            .iter()
            .any(|prompt| prompt.contains("Write the export."))
    });
    assert!(
        prompts(&user)
            .iter()
            .all(|prompt| !(prompt.contains("Write the export.") && prompt.contains(RESUME))),
        "it never stopped: it has nothing to continue"
    );
}

#[test]
fn a_child_its_limit_stopped_goes_on_at_the_reset() {
    let user = user();
    session(&user, "work");
    let (url, authorization) = server_of(&user, 0);
    let mcp = Mcp::initialize(&url, &authorization);

    let launched = mcp.call(
        "agent_launch",
        json!({"kind": "child", "title": "Export", "brief": "hello"}),
    );

    assert!(!launched.error, "{}", launched.text);
    eventually("its limit", || !told(&user).is_empty());
    std::thread::sleep(Duration::from_millis(500));
    // Neither reminded to report nor said to its parent, whose limit it is too.
    assert_eq!(prompts(&user).len(), 2, "{:?}", prompts(&user));

    advance(&user, 24 * 60 * MINUTE);
    eventually("it goes on", || resumes(&user) == 1);
}

#[test]
fn the_limit_of_an_account_is_told_once_for_all_its_sessions() {
    let user = user();
    let first = session(&user, "hello");

    let others = [limited(&user), limited(&user)];

    eventually("the notification", || !told(&user).is_empty());
    std::thread::sleep(Duration::from_millis(300));
    let rows = told(&user);
    assert_eq!(rows.len(), 1, "{rows:?}");
    let title = rows[0]["title"].as_str().unwrap();
    assert!(
        title.starts_with("Claude's usage limit is reached, it resets "),
        "{title}"
    );
    for other in &others {
        assert_eq!(
            quota(&user, other)["reset_at"],
            quota(&user, &first)["reset_at"]
        );
    }

    past_the_reset(&user, &first);
    eventually("it is over", || told(&user)[0]["resolved"] == true);
}

#[test]
fn a_limit_lifted_early_resumes_every_session_of_the_account() {
    let user = user();
    let first = session(&user, "hello");
    let unread = limited(&user);

    // A session of the account runs, hours before the reset.
    started(&user, "work");

    eventually("both resume", || resumes(&user) == 2);
    eventually("neither waits", || {
        quota(&user, &first).is_null() && quota(&user, &unread).is_null()
    });
    eventually("it is over", || told(&user)[0]["resolved"] == true);
}

#[test]
fn a_limit_with_no_known_reset_is_lifted_by_a_session_that_runs() {
    let user = user();
    let id = session(&user, "unreadable");

    started(&user, "work");

    eventually("it resumes", || resumes(&user) == 1);
    eventually("it waits no more", || quota(&user, &id).is_null());
}

#[test]
fn sessions_resume_a_few_at_a_time() {
    let user = user();
    let first = session(&user, "hello");
    for _ in 0..3 {
        limited(&user);
    }
    // The bot is stopped last, and goes first.
    let bot = user
        .call(
            "bot.create",
            json!({"name": "Ada", "look": {"colour": "#3b82f6"}, "role": "", "mode": "auto"}),
        )
        .unwrap()["bot"]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    user.call("bot.send", json!({"bot": bot, "message": "hello"}))
        .unwrap();
    eventually("the bot's limit", || quota(&user, &bot).is_object());

    past_the_reset(&user, &first);

    eventually("the first ones", || resumes(&user) == 3);
    std::thread::sleep(Duration::from_millis(500));
    assert_eq!(resumes(&user), 3, "the others wait their turn");
    eventually("the bot is among them", || quota(&user, &bot).is_null());

    advance(&user, 31_000);
    eventually("the others", || resumes(&user) == 5);
}

#[test]
fn a_dated_reset_just_passed_is_tried_again_soon() {
    let user = user();
    session(&user, "work");
    advance(&user, (5 * 60 + 13) * MINUTE);
    let today = Timestamp::from_millisecond(now(&user) as i64)
        .unwrap()
        .to_zoned(TimeZone::get("Europe/Paris").unwrap());
    let words = today.strftime("%b %-d, 1pm (Europe/Paris)");
    user.fake_script(json!({"turns": [{"when": "dated", "do": [
        limit(&format!("You've hit your weekly limit · resets {words}"))]}]}));

    let id = limited_by(&user, "dated");

    // Never next year's.
    assert_eq!(quota(&user, &id)["reset_at"], Value::Null);
    advance(&user, 6 * MINUTE);
    eventually("it tries again", || resumes(&user) == 1);
    eventually("it waits no more", || quota(&user, &id).is_null());
}

#[test]
fn a_refusal_just_after_the_reset_is_the_same_limit_tried_later() {
    let user = user_with(json!([{"when": RESUME, "times": 1, "do": [
        limit("You've hit your weekly limit · resets 1pm (Europe/Paris)")]}]));
    let id = session(&user, "hello");

    past_the_reset(&user, &id);
    eventually("the resume", || resumes(&user) == 1);
    eventually("it is refused still", || quota(&user, &id).is_object());
    assert_eq!(quota(&user, &id)["reset_at"], Value::Null, "not tomorrow's");

    advance(&user, 11 * MINUTE);
    eventually("it tries again", || resumes(&user) == 2);
    eventually("it is over", || {
        let rows = told(&user);
        rows.len() == 1 && rows[0]["resolved"] == true
    });
}

#[test]
fn what_was_only_held_goes_at_the_reset_with_the_setting_off() {
    let user = user_with(json!([{"when": "Write the export.", "times": 1, "do": [
        limit("You've hit your weekly limit · resets 1pm (Europe/Paris)")]}]));
    let id = session(&user, "hello");
    resume_setting(&user, false);
    let launched = mcp(&user).call(
        "agent_launch",
        json!({"kind": "child", "title": "Export", "brief": "Write the export."}),
    );
    assert!(!launched.error, "{}", launched.text);
    std::thread::sleep(Duration::from_millis(300));
    assert!(!prompted_with(&user, "Write the export."));

    past_the_reset(&user, &id);

    eventually("the child starts", || {
        prompted_with(&user, "Write the export.")
    });
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(resumes(&user), 0, "the one stopped does not go on");

    // Refused as it goes, the child keeps its right to: it was only held.
    advance(&user, 11 * MINUTE);
    eventually("the child tries again", || resumes(&user) == 1);
    advance(&user, 24 * 60 * MINUTE);
    std::thread::sleep(Duration::from_millis(500));
    assert_eq!(resumes(&user), 1, "it alone");
}

#[test]
fn the_user_s_no_holds_for_its_tree_and_across_a_restart() {
    let user = user();
    let id = session(&user, "hello");
    let mcp = mcp(&user);
    let launched = mcp.call(
        "agent_launch",
        json!({"kind": "child", "title": "Export", "brief": "Write the export."}),
    );
    assert!(!launched.error, "{}", launched.text);
    woken(&user, &mcp, "look at the export");
    user.call("agent.quota_resume", json!({"agent": id, "resume": false}))
        .unwrap();

    past_the_reset(&user, &id);
    eventually("the wait ends", || quota(&user, &id).is_null());
    assert!(user.run(&["daemon", "stop"]).status.success());
    user.status();
    std::thread::sleep(Duration::from_millis(800));
    assert_eq!(
        prompts(&user).len(),
        1,
        "nothing starts: {:?}",
        prompts(&user)
    );

    // Their word starts it, with what waited, and its tree goes on with it.
    user.call("agent.send", json!({"agent": id, "message": "go on"}))
        .unwrap();
    eventually("the session goes", || {
        prompted_with(&user, "look at the export")
    });
    eventually("its child too", || {
        prompted_with(&user, "Write the export.")
    });
}

#[test]
fn one_that_resumes_and_fails_on_the_network_waits_on() {
    let user = user_with(json!([{"when": RESUME, "times": 1, "do": [broken()]}]));
    let id = session(&user, "hello");

    past_the_reset(&user, &id);
    eventually("the resume", || resumes(&user) == 1);
    eventually("it waits on", || quota(&user, &id).is_object());

    advance(&user, 4 * MINUTE);
    eventually("it tries again", || resumes(&user) == 2);
    eventually("it waits no more", || quota(&user, &id).is_null());
}

#[test]
fn a_turn_already_running_that_is_answered_lifts_the_limit() {
    let user = user();
    let call = |id: &str, update: &str, status: &str| {
        json!({"update": {"sessionUpdate": update, "toolCallId": id, "title": "read",
            "kind": "other", "status": status}})
    };
    user.fake_script(json!({"turns": [
        {"when": GO_ON, "times": 1, "do": [
            limit("You've hit your weekly limit · resets 1pm (Europe/Paris)")]},
        {"when": "long", "do": [
            {"hold": "before"},
            call("c1", "tool_call", "in_progress"),
            {"hold": "result"},
            call("c1", "tool_call_update", "completed"),
            call("c2", "tool_call", "in_progress"),
            {"hold": "end"}]},
        {"when": "hello", "do": [
            limit("You've hit your weekly limit · resets 1pm (Europe/Paris)")]},
    ]}));
    session(&user, "work");
    started(&user, "long");
    eventually("the long turn", || prompted_with(&user, "long"));
    let id = limited(&user);

    // What it still said of its request of before proves nothing.
    std::fs::write(user.path("fake/before"), "").unwrap();
    std::thread::sleep(Duration::from_millis(800));
    assert!(quota(&user, &id).is_object());

    std::fs::write(user.path("fake/result"), "").unwrap();
    eventually("it goes on", || resumes(&user) == 1);
    // Said again, it is the same limit: that proof was weak.
    eventually("it is refused", || quota(&user, &id).is_object());
    std::thread::sleep(Duration::from_millis(500));
    assert_eq!(told(&user).len(), 1);
    std::fs::write(user.path("fake/end"), "").unwrap();
}

#[test]
fn an_hour_already_tried_is_never_tomorrow_s() {
    let user = user_with(json!([{"when": GO_ON, "times": 4, "do": [
        limit("You've hit your weekly limit · resets 1pm (Europe/Paris)")]}]));
    let id = session(&user, "hello");
    past_the_reset(&user, &id);
    eventually("the resume", || resumes(&user) == 1);
    for (tries, minutes) in [(2, 11), (3, 21), (4, 41)] {
        eventually("it is refused", || quota(&user, &id).is_object());
        assert_eq!(quota(&user, &id)["reset_at"], Value::Null);
        advance(&user, minutes * MINUTE);
        eventually("it tries again", || resumes(&user) == tries);
    }

    // It is past two: one o'clock is still today's.
    eventually("it is refused", || quota(&user, &id).is_object());
    assert_eq!(quota(&user, &id)["reset_at"], Value::Null);
    advance(&user, 61 * MINUTE);
    eventually("it runs", || resumes(&user) == 5);
    eventually("it waits no more", || quota(&user, &id).is_null());
}

#[test]
fn another_hour_said_after_the_reset_is_a_reset_to_come() {
    let user = user_with(json!([{"when": GO_ON, "times": 4, "do": [
        limit("You've hit your session limit · resets 6pm (Europe/Paris)")]}]));
    let id = session(&user, "hello");
    let first = reset_at(&user, &id);
    past_the_reset(&user, &id);
    eventually("the resume", || resumes(&user) == 1);
    eventually("it is refused", || quota(&user, &id).is_object());

    // One o'clock has passed, six has not.
    assert_eq!(quota(&user, &id)["reset_at"], first + 5 * 60 * MINUTE);
    advance(&user, 4 * 60 * MINUTE);
    std::thread::sleep(Duration::from_millis(500));
    assert_eq!(resumes(&user), 1, "nothing before six");

    // Six has passed in its turn: it is the hour said again, even an hour later.
    past_the_reset(&user, &id);
    for (tries, minutes) in [(2, 21), (3, 41), (4, 61)] {
        eventually("it goes on", || resumes(&user) == tries);
        eventually("it is refused", || quota(&user, &id).is_object());
        assert_eq!(quota(&user, &id)["reset_at"], Value::Null, "try {tries}");
        advance(&user, minutes * MINUTE);
    }
    eventually("it runs", || resumes(&user) == 5);
    eventually("it waits no more", || quota(&user, &id).is_null());
}

#[test]
fn a_bot_past_its_largest_context_waits_for_its_usage_limit() {
    let memory_first = "Before Flottille compacts your conversation";
    let user = user_with(json!([
        {"when": "<checkpoint>", "do": [{"say": "Picking up."},
            {"usage": {"used": 25_000, "size": 200_000}}]},
        {"when": memory_first, "do": [{"say": "## Goal\nShip the CSV export."}]},
        {"when": "HUGE", "do": [
            {"mcp": {"tool": "tell", "arguments": {"text": "On it."}}},
            {"usage": {"used": 190_000, "size": 200_000}},
            {"hold": "release"},
            {"say": "Done."}]},
    ]));
    session(&user, "work");
    let bot = crate::bot_compaction::bot(&user);
    let ended = |of: &str| {
        let shown = user.call("agent.show", json!({"agent": of})).unwrap();
        let events = shown["events"].as_array().unwrap().clone();
        events.iter().any(|e| e["name"] == "agent.turn_ended")
    };
    crate::bot_compaction::send(&user, &bot, "HUGE");
    eventually("its context past the most", || {
        let shown = user.call("agent.show", json!({"agent": bot})).unwrap();
        shown["events"].to_string().contains("190000")
    });
    // Its account's limit is reached by another session while its turn runs.
    let limited = limited(&user);

    std::fs::write(user.path("fake/release"), "").unwrap();
    eventually("the end of its turn", || ended(&bot));
    std::thread::sleep(Duration::from_secs(1));

    assert!(quota(&user, &limited).is_object(), "the limit still holds");
    assert!(!prompted_with(&user, memory_first), "it ran into the limit");
    past_the_reset(&user, &limited);
    eventually("its compaction, the limit over", || {
        prompted_with(&user, memory_first) && prompted_with(&user, "<checkpoint>")
    });
}

/// The daemon and the fake agent, whose session that takes the work over is not stopped by its limit.
fn user_going_on() -> User {
    user_with(json!([{"when": "You take it over", "do": [{"say": "I go on."}]}]))
}

/// Another Claude account of the user's, signed in: its sign-in file is there, never read.
fn account(user: &User, name: &str) {
    let folder = user.path(&format!("claude-{name}"));
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join(".credentials.json"), "not even JSON").unwrap();
    user.call(
        "provider.add_account",
        json!({"provider": "claude", "name": name, "folder": folder}),
    )
    .unwrap();
}

/// The work of `id` goes on on the account `name`: the new session, once it is there.
fn goes_on(user: &User, id: &str, name: &str) -> String {
    user.call(
        "agent.continue",
        json!({"agent": id, "provider": "claude", "account": name}),
    )
    .unwrap();
    eventually("its work goes on", || {
        show(user, id)["went_on_in"].is_string()
    });
    show(user, id)["went_on_in"].as_str().unwrap().to_owned()
}

fn idle(user: &User, id: &str) {
    eventually("it is at rest", || show(user, id)["state"] == "idle");
}

/// The events `name` of the agent.
fn events(user: &User, id: &str, name: &str) -> Vec<Value> {
    let shown = user.call("agent.show", json!({"agent": id})).unwrap();
    let events = shown["events"].as_array().unwrap().clone();
    events.into_iter().filter(|e| e["name"] == name).collect()
}

/// A session at its limit for which a wake waits, and another account.
fn limited_with_a_wake(user: &User) -> String {
    account(user, "home");
    let id = session(user, "hello");
    woken(user, &mcp(user), "look at the export");
    eventually("it waits", || quota(user, &id)["waiting"] == 1);
    id
}

#[test]
fn a_limited_session_goes_on_in_a_new_one_that_takes_what_waited() {
    let user = user_going_on();
    let id = limited_with_a_wake(&user);

    let next = goes_on(&user, &id, "home");

    eventually("the new one reads what waited", || {
        prompted_with(&user, "look at the export")
    });
    idle(&user, &next);
    let new = show(&user, &next);
    assert_eq!(new["account"], "home");
    assert_eq!(new["project"], "app");
    assert_eq!(new["folder"], show(&user, &id)["folder"], "the same place");
    // It knows what was asked, and where it comes from; nobody said it, for the clients.
    let first = prompts(&user)
        .into_iter()
        .find(|prompt| prompt.contains("You take it over"))
        .unwrap();
    assert!(first.contains("<first_message>\\nhello\\n"), "{first}");
    assert!(first.contains(&id), "{first}");
    let from = events(&user, &next, "agent.went_on_from");
    assert_eq!(from[0]["data"]["from"], json!(id));
    let went = &events(&user, &id, "agent.went_on")[0]["data"];
    assert_eq!(went["to"], json!(next));
    assert_eq!(went["on"], "Claude · home");
    assert_eq!(went["took"], 1);
    // The old one waits for nothing, and is not over.
    assert!(quota(&user, &id).is_null());
    assert_eq!(show(&user, &id)["state"], "idle");
}

#[test]
fn the_old_session_never_resumes_what_the_new_one_took() {
    let user = user_going_on();
    let id = limited_with_a_wake(&user);
    let old = mcp(&user);
    // It watches something else, which comes once its work is elsewhere.
    let wake = old.call("wake", json!({"minutes": 60, "why": "look at the import"}));
    assert!(!wake.error, "{}", wake.text);
    let reset = reset_at(&user, &id);
    let next = goes_on(&user, &id, "home");
    eventually("the new one works", || {
        prompted_with(&user, "look at the export")
    });
    idle(&user, &next);
    let taken = |user: &User| events(user, &id, "agent.prompted").len();
    let before = taken(&user);

    for refused in [
        user.call("agent.quota_try", json!({"agent": id})),
        user.call("agent.quota_resume", json!({"agent": id, "resume": true})),
    ] {
        assert_eq!(refused.unwrap_err().0, "refused");
    }
    assert!(user.run(&["daemon", "stop"]).status.success());
    user.status();
    advance(&user, reset.saturating_sub(now(&user)) + 2 * MINUTE);
    eventually("what it watched wakes the new one", || {
        prompted_with(&user, "look at the import")
    });
    advance(&user, 24 * 60 * MINUTE);
    std::thread::sleep(Duration::from_millis(800));

    assert_eq!(taken(&user), before, "nothing woke the old one");
    assert!(!prompted_with(&user, RESUME));
    let once = prompts(&user)
        .iter()
        .filter(|prompt| prompt.contains("look at the export"))
        .count();
    assert_eq!(once, 1, "read once");

    // The user writes to it: it works again, told where its work went.
    user.call(
        "agent.send",
        json!({"agent": id, "message": "one more thing"}),
    )
    .unwrap();
    eventually("it takes it", || prompted_with(&user, "one more thing"));
    let prompts = prompts(&user);
    let told = prompts.iter().find(|p| p.contains("one more thing"));
    assert!(told.unwrap().contains(&next), "{told:?}");
    assert!(show(&user, &id)["went_on_in"].is_null());
}

#[test]
fn the_agents_a_limited_session_leads_go_with_its_work() {
    let user = user_with(json!([{"when": "a long export", "do": [{"say": "Waiting"}]}]));
    account(&user, "home");
    let id = session(&user, "work");
    let launched = mcp(&user).call(
        "agent_launch",
        json!({"kind": "child", "title": "Export", "brief": "a long export"}),
    );
    assert!(!launched.error, "{}", launched.text);
    let parent = |child: &str| show(&user, child)["parent"].clone();
    let child = user.call("agent.tree", json!({"agent": id})).unwrap()["agents"][1]["agent"]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    idle(&user, &child);
    user.call("agent.send", json!({"agent": id, "message": "hello"}))
        .unwrap();
    eventually("its limit", || quota(&user, &id).is_object());

    let next = goes_on(&user, &id, "home");

    assert_eq!(parent(&child), json!(next));
}

#[test]
fn only_an_account_or_a_provider_that_can_run_is_offered() {
    let user = user_going_on();
    let id = session(&user, "hello");
    let offered = |id: &str| -> Vec<String> {
        let accounts = quota(&user, id)["accounts"].as_array().unwrap().clone();
        let offered = accounts.iter().filter(|room| room["continues"] == true);
        offered
            .map(|room| room["title"].as_str().unwrap().to_owned())
            .collect()
    };
    assert!(offered(&id).is_empty(), "one account: nowhere to go");

    account(&user, "home");
    account(&user, "away");
    // Not signed in: not there.
    let folder = user.path("claude-old");
    std::fs::create_dir_all(&folder).unwrap();
    user.call(
        "provider.add_account",
        json!({"provider": "claude", "name": "old", "folder": folder}),
    )
    .unwrap();
    assert_eq!(offered(&id), ["Claude · home", "Claude · away"]);
    let ask = |asked: Value| user.call("agent.continue", asked).unwrap_err();
    // Named, never taken: with none, what there is is said.
    let unnamed = ask(json!({"agent": id, "provider": "claude"}));
    assert_eq!(unnamed.0, "refused");
    assert!(
        unnamed.1.contains("Claude · home, Claude · away"),
        "{unnamed:?}"
    );
    for (provider, account) in [("claude", "old"), ("claude", "Default"), ("codex", "")] {
        let refused = ask(json!({"agent": id, "provider": provider, "account": account}));
        assert_eq!(refused.0, "refused", "{provider} {account}: {refused:?}");
    }

    // One whose own limit is reached is no place to go.
    let next = goes_on(&user, &id, "home");
    idle(&user, &next);
    user.call("agent.send", json!({"agent": next, "message": "hello"}))
        .unwrap();
    eventually("its limit too", || quota(&user, &next).is_object());
    assert_eq!(offered(&next), ["Claude · away"]);
    let working = started(&user, "work");
    let refused = ask(json!({"agent": working, "provider": "claude", "account": "away"}));
    assert_eq!(refused.0, "refused", "it does not wait");
}

#[test]
fn what_waits_for_a_limited_session_is_listed() {
    let user = user();
    let id = limited_with_a_wake(&user);

    let answer = user.call("agent.waiting", json!({"agent": id})).unwrap();

    let waiting = answer["waiting"].as_array().unwrap();
    assert_eq!(waiting.len(), 1, "{answer}");
    let text = waiting[0]["text"].as_str().unwrap();
    assert!(text.contains("look at the export"), "{answer}");
    let shown = user.run(&["agent", "waiting", &id]).stdout;
    let shown = String::from_utf8(shown).unwrap();
    assert!(shown.contains("News: "), "{shown}");
}
