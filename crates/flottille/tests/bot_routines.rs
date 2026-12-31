//! A bot's routines (`docs/bots.md`, "Its routines"; #1968): the existing routines, owned by the
//! bot that made them with `routine`. A run of one is a new root session, led by the bot
//! (`bot_routine_runs.rs`); its result wakes the bot, saying its summary and the items new and left; nothing to say wakes it
//! and rings nothing. A bot removed leaves its routines, the user's, unowned, waking nobody.
//! Against the real daemon with the fake ACP agent, the clock the daemon's tests move
//! (`FLOTTILLE_TEST_CLOCK`, `test.advance`), throwaway projects and temporary XDG folders.

use crate::common;

use std::time::{Duration, Instant};

use common::User;
use common::mcp::{Mcp, server_of};
use jiff::Timestamp;
use jiff::tz::TimeZone;
use serde_json::{Value, json};

/// The prompts of the routines, and what the fake agent does on each.
const LIST_REVIEWS: &str = "List the tickets waiting for my review";
const LIST_AGAIN: &str = "List the review queue once more";
const NIGHTLY: &str = "Read the nightly run of the tests";
const HOLDING: &str = "Look through the whole backlog slowly";

fn user() -> User {
    let user = User::with_fake_agent().with_env("FLOTTILLE_TEST_CLOCK", "1");
    user.fake_script(json!({"turns": [
        {"when": LIST_REVIEWS, "do": [
            {"mcp": {"tool": "routine_result", "arguments": {"summary": "2 to review",
                "items": [{"id": "APP-1", "title": "Fix the login"},
                          {"id": "APP-2", "title": "Add the export"}]}}}]},
        {"when": LIST_AGAIN, "do": [
            {"mcp": {"tool": "routine_result", "arguments": {"summary": "2 to review",
                "items": [{"id": "APP-2", "title": "Add the export"},
                          {"id": "APP-3", "title": "Cover the logout"}]}}}]},
        {"when": NIGHTLY, "do": [
            {"mcp": {"tool": "routine_result", "arguments":
                {"summary": "Nightly green: nothing to do", "nothing": true}}}]},
        {"when": HOLDING, "do": [{"say": "Reading the backlog."}, {"hold": "release"}]}
    ]}));
    project(&user, "app");
    user
}

/// The project `name` over a throwaway repository.
pub(crate) fn project(user: &User, name: &str) {
    let folder = user.path(&format!("work/{name}"));
    user.git_init(&folder);
    std::fs::write(folder.join("README.md"), format!("{name}\n")).unwrap();
    user.git(&folder, &["add", "."]);
    user.git(&folder, &["commit", "--quiet", "-m", "start"]);
    user.call("project.add", json!({"folder": folder, "name": name}))
        .unwrap();
}

pub(crate) fn eventually(what: &str, check: impl Fn() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(20);
    while !check() {
        assert!(Instant::now() < deadline, "{what} never happened");
        std::thread::sleep(Duration::from_millis(25));
    }
}

pub(crate) fn turns(user: &User, agent: &str) -> usize {
    flottille_core::store::Store::open_read_only(&user.path("state/flottille/flottille.db"))
        .unwrap()
        .last_agent_events(agent, "agent.turn_ended", 200)
        .unwrap()
        .len()
}

/// The bot `name`, in Full, once it answered its first message: its id and its
/// MCP session.
pub(crate) fn bot(user: &User, name: &str) -> (String, Mcp) {
    let made = user
        .call(
            "bot.create",
            json!({"name": name, "look": {"colour": "#3b82f6"}, "mode": "full"}),
        )
        .unwrap();
    let id = made["bot"]["id"].as_str().unwrap().to_owned();
    let opened = user.received_requests("session/new").len();
    user.call("bot.send", json!({"bot": id, "message": "hello"}))
        .unwrap();
    let (url, authorization) = server_of(user, opened);
    eventually("the bot's answer", || turns(user, &id) >= 1);
    (id, Mcp::initialize(&url, &authorization))
}

/// The routine `name` the bot makes with `routine`, every day at 07:00 UTC.
pub(crate) fn make(mcp: &Mcp, name: &str, prompt: &str) {
    let made = mcp.call(
        "routine",
        json!({"action": "create", "name": name, "prompt": prompt,
            "schedule": "every day 07:00", "zone": "UTC"}),
    );
    assert!(!made.error, "{}", made.text);
}

fn now(user: &User) -> u64 {
    user.call("test.advance", json!({"ms": 0})).unwrap()["now"]
        .as_u64()
        .unwrap()
}

/// Moves the daemon's clock to the next 07:00 UTC: when the routines run.
fn to_seven(user: &User) {
    let here = Timestamp::from_millisecond(now(user) as i64)
        .unwrap()
        .to_zoned(TimeZone::UTC);
    let mut date = here.date();
    loop {
        let at = date.at(7, 0, 0, 0).to_zoned(TimeZone::UTC).unwrap();
        if at > here {
            let wait = at.timestamp().as_millisecond() - here.timestamp().as_millisecond();
            user.call("test.advance", json!({"ms": wait as u64}))
                .unwrap();
            return;
        }
        date = date.tomorrow().unwrap();
    }
}

pub(crate) fn runs(user: &User, name: &str) -> Vec<Value> {
    user.call("routine.show", json!({"routine": name})).unwrap()["runs"]
        .as_array()
        .unwrap()
        .clone()
}

/// The routine's last run, once it is no longer under way.
pub(crate) fn ended_run(user: &User, name: &str) -> Value {
    eventually("the run's end", || {
        runs(user, name)
            .first()
            .is_some_and(|run| run["outcome"] != "running")
    });
    runs(user, name)[0].clone()
}

fn listed(user: &User, name: &str) -> Value {
    let listed = user.call("routine.list", json!({})).unwrap();
    listed["routines"]
        .as_array()
        .unwrap()
        .iter()
        .find(|routine| routine["name"] == name)
        .cloned()
        .unwrap_or_else(|| panic!("no routine {name} in {listed}"))
}

/// The bodies of what woke the bot with a routine's result, oldest first.
pub(crate) fn wakes(user: &User) -> Vec<(String, String)> {
    let store = rusqlite::Connection::open(user.path("state/flottille/flottille.db")).unwrap();
    let mut statement = store
        .prepare("SELECT agent, body FROM deliveries WHERE kind = 'routine-ran' ORDER BY rowid")
        .unwrap();
    statement
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap()
}

fn prompts(user: &User) -> Vec<String> {
    user.received_requests("session/prompt")
        .iter()
        .map(|request| request["params"]["prompt"].to_string())
        .collect()
}

#[test]
fn a_bot_s_routine_add_makes_a_routine_owned_by_it() {
    let user = user();
    let (bot, mcp) = bot(&user, "Ada");

    make(&mcp, "Reviews", LIST_REVIEWS);

    let routine = listed(&user, "Reviews");
    assert_eq!(routine["project"], "app", "{routine}");
    assert_eq!(routine["bot"]["id"], bot.as_str(), "{routine}");
    assert_eq!(routine["bot"]["name"], "Ada", "{routine}");
    // One the user makes is nobody's.
    user.call(
        "routine.add",
        json!({"name": "Mine", "project": "app", "prompt": NIGHTLY,
            "schedule": "every day 07:00"}),
    )
    .unwrap();
    assert!(listed(&user, "Mine")["bot"].is_null());
    let shown = user
        .call("routine.show", json!({"routine": "Reviews"}))
        .unwrap();
    assert_eq!(shown["routine"]["bot"]["name"], "Ada", "{shown}");
}

#[test]
fn a_scheduled_run_starts_its_session_and_its_result_wakes_the_bot() {
    let user = user();
    let (bot, mcp) = bot(&user, "Ada");
    make(&mcp, "Reviews", LIST_REVIEWS);
    let before = turns(&user, &bot);

    to_seven(&user);
    let run = ended_run(&user, "Reviews");

    assert_eq!(run["outcome"], "something", "{run}");
    let session = run["session"].as_str().expect("a run is a session");
    let started = user.call("agent.show", json!({"agent": session})).unwrap()["agent"].clone();
    assert!(
        started["parent"].is_null(),
        "a root of its project: {started}"
    );
    assert_eq!(started["project"], "app");
    assert_eq!(started["led_by"], bot.as_str(), "led by its bot: {started}");
    eventually("the bot woken", || turns(&user, &bot) > before);
    let woke = wakes(&user);
    assert_eq!(woke.len(), 1, "{woke:?}");
    let (to, body) = &woke[0];
    assert_eq!(to, &bot);
    assert!(body.contains("Reviews"), "{body}");
    assert!(body.contains("2 to review"), "{body}");
    assert!(body.contains("APP-1: Fix the login"), "{body}");
    assert!(body.contains("APP-2: Add the export"), "{body}");
    assert!(
        prompts(&user).iter().any(|p| p.contains("2 to review")),
        "the bot was prompted with it: {:?}",
        prompts(&user)
    );

    // The next run says what is new and what left since the last.
    user.call(
        "routine.edit",
        json!({"routine": "Reviews", "prompt": LIST_AGAIN}),
    )
    .unwrap();
    user.call("routine.run", json!({"routine": "Reviews"}))
        .unwrap();
    eventually("the second wake", || wakes(&user).len() == 2);
    let body = &wakes(&user)[1].1;
    let new = body.split("New:").nth(1).expect("its new items");
    assert!(new.contains("APP-3: Cover the logout"), "{body}");
    let left = body.split("Left:").nth(1).expect("what left");
    assert!(left.contains("APP-1: Fix the login"), "{body}");
    assert!(
        !new.split("Left:").next().unwrap().contains("APP-2"),
        "an item kept is not new: {body}"
    );
}

#[test]
fn a_result_with_nothing_to_say_wakes_the_bot_and_rings_nothing() {
    let user = user();
    let (bot, mcp) = bot(&user, "Ada");
    make(&mcp, "Nightly", NIGHTLY);

    to_seven(&user);
    let run = ended_run(&user, "Nightly");

    assert_eq!(run["outcome"], "nothing", "{run}");
    eventually("the bot woken", || !wakes(&user).is_empty());
    let (to, body) = &wakes(&user)[0];
    assert_eq!(to, &bot);
    assert!(body.contains("Nightly green: nothing to do"), "{body}");
    std::thread::sleep(Duration::from_millis(1_500));
    let rows = user.call("notifications.list", json!({})).unwrap()["notifications"].clone();
    assert!(
        !rows
            .as_array()
            .unwrap()
            .iter()
            .any(|row| row["session"] == run["session"]),
        "nothing rings: {rows}"
    );
}

#[test]
fn the_bot_removed_its_routine_stays_unowned_and_its_runs_wake_nobody() {
    let user = user();
    let (bot, mcp) = bot(&user, "Ada");
    // An auto routine is the user's to decide, whatever the bot's mode: the user allows it.
    let held = mcp.call(
        "routine",
        json!({"action": "create", "name": "Reviews", "prompt": LIST_REVIEWS,
            "schedule": "every day 07:00", "zone": "UTC", "mode": "auto"}),
    );
    let number: u64 = held
        .text
        .strip_prefix("Waiting for the user's approval, request #")
        .and_then(|rest| rest.split('.').next())
        .and_then(|number| number.parse().ok())
        .unwrap_or_else(|| panic!("not held: {}", held.text));
    user.call("approval.approve", json!({"number": number}))
        .unwrap();
    eventually("the routine is made", || {
        user.call("routine.show", json!({"routine": "Reviews"}))
            .is_ok()
    });
    assert_eq!(listed(&user, "Reviews")["made_by"]["session"], bot.as_str());

    user.call("bot.remove", json!({"bot": bot})).unwrap();

    let routine = listed(&user, "Reviews");
    assert!(routine["bot"].is_null(), "the user's now: {routine}");
    assert!(
        routine["made_by"].is_null(),
        "made by no agent now: {routine}"
    );
    to_seven(&user);
    let run = ended_run(&user, "Reviews");
    assert_eq!(run["outcome"], "something", "it still runs: {run}");
    assert_eq!(
        run["mode"], "auto",
        "its author gone, it keeps its mode: {run}"
    );
    std::thread::sleep(Duration::from_millis(500));
    assert!(wakes(&user).is_empty(), "nobody woken: {:?}", wakes(&user));
}

#[test]
fn a_failed_run_wakes_the_bot_saying_why() {
    let user = user();
    let (bot, mcp) = bot(&user, "Ada");
    make(&mcp, "Backlog", HOLDING);
    let session = user
        .call("routine.run", json!({"routine": "Backlog"}))
        .unwrap()["run"]["session"]
        .as_str()
        .unwrap()
        .to_owned();
    eventually("its turn", || {
        user.call("agent.show", json!({"agent": session})).unwrap()["agent"]["state"] == "working"
    });

    user.call("agent.cancel", json!({"agent": session}))
        .unwrap();

    let run = ended_run(&user, "Backlog");
    assert_eq!(run["outcome"], "failed", "{run}");
    eventually("the bot woken", || !wakes(&user).is_empty());
    let (to, body) = &wakes(&user)[0];
    assert_eq!(to, &bot);
    assert!(body.contains("Backlog"), "{body}");
    assert!(body.contains("failed"), "{body}");
    assert!(
        body.contains("its turn was stopped before its result"),
        "why it failed: {body}"
    );
    std::fs::write(user.path("fake/release"), "").unwrap();
}

#[test]
fn a_skipped_run_wakes_nobody() {
    let user = user();
    let (_, mcp) = bot(&user, "Ada");
    make(&mcp, "Backlog", HOLDING);
    user.call("routine.run", json!({"routine": "Backlog"}))
        .unwrap();

    // Its time comes while the run started by hand still runs: this one is skipped.
    to_seven(&user);
    eventually("the skipped run", || {
        runs(&user, "Backlog")
            .iter()
            .any(|run| run["outcome"] == "skipped")
    });

    std::thread::sleep(Duration::from_millis(500));
    assert!(wakes(&user).is_empty(), "nobody woken: {:?}", wakes(&user));
    std::fs::write(user.path("fake/release"), "").unwrap();
}

#[test]
fn a_bot_s_edit_of_the_user_s_routine_leaves_it_the_user_s() {
    let user = user();
    let (_, mcp) = bot(&user, "Ada");
    user.call(
        "routine.add",
        json!({"name": "Mine", "project": "app", "prompt": NIGHTLY,
            "schedule": "every day 07:00"}),
    )
    .unwrap();

    let edited = mcp.call(
        "routine",
        json!({"action": "edit", "routine": "Mine", "schedule": "weekdays 08:30"}),
    );
    assert!(!edited.error, "{}", edited.text);

    let routine = listed(&user, "Mine");
    assert_eq!(routine["schedule"], "weekdays 08:30", "edited: {routine}");
    assert!(routine["bot"].is_null(), "still the user's: {routine}");
}

#[test]
fn a_bot_makes_a_routine_in_each_project_of_its_scope_naming_it() {
    let user = user();
    project(&user, "site");
    let (bot, mcp) = bot(&user, "Ada");
    // Two projects in its scope: a call names one.
    let unnamed = mcp.call("routine", json!({"action": "list"}));
    assert!(unnamed.error, "{}", unnamed.text);
    assert_eq!(unnamed.text, "refused: name the project: one of app, site");
    let made = mcp.call(
        "routine",
        json!({"action": "create", "project": "app", "name": "Reviews",
            "prompt": LIST_REVIEWS, "schedule": "every day 07:00", "zone": "UTC"}),
    );
    assert!(!made.error, "{}", made.text);
    let made = mcp.call(
        "routine",
        json!({"action": "create", "project": "site", "name": "Site nightly",
            "prompt": NIGHTLY, "schedule": "every day 07:00", "zone": "UTC"}),
    );
    assert!(!made.error, "{}", made.text);
    let site = listed(&user, "Site nightly");
    assert_eq!(site["project"], "site", "{site}");
    assert_eq!(site["bot"]["id"], bot.as_str(), "{site}");
    assert_eq!(listed(&user, "Reviews")["project"], "app");
    let listing = mcp.call("routine", json!({"action": "list", "project": "site"}));
    assert!(!listing.error, "{}", listing.text);
    assert!(listing.text.contains("Site nightly"), "{}", listing.text);
    assert!(!listing.text.contains("\"Reviews\""), "{}", listing.text);

    let edited = mcp.call(
        "routine",
        json!({"action": "edit", "project": "app", "routine": "Reviews",
            "schedule": "weekdays 08:30"}),
    );
    assert!(!edited.error, "{}", edited.text);
    assert_eq!(listed(&user, "Reviews")["schedule"], "weekdays 08:30");
    let paused = mcp.call(
        "routine",
        json!({"action": "pause", "project": "site", "routine": "Site nightly"}),
    );
    assert!(!paused.error, "{}", paused.text);
    assert_eq!(listed(&user, "Site nightly")["paused"], true);
}

#[test]
fn a_bot_s_routine_out_of_its_scope_is_refused() {
    let user = user();
    project(&user, "site");
    let (bot, mcp) = bot(&user, "Ada");
    user.call("bot.set", json!({"bot": bot, "scope": ["app"]}))
        .unwrap();

    let refused = mcp.call(
        "routine",
        json!({"action": "create", "project": "site", "name": "Site nightly",
            "prompt": NIGHTLY, "schedule": "every day 07:00"}),
    );

    assert!(refused.error, "{}", refused.text);
    assert!(
        refused.text.contains("not in this bot's scope"),
        "{}",
        refused.text
    );
    assert!(
        user.call("routine.show", json!({"routine": "Site nightly"}))
            .is_err()
    );
}
