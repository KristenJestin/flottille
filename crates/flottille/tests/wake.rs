//! The scenarios of `wake` (`docs/tools.md`, "Waking later"): an agent asks to be woken in a few
//! minutes with its reason, and a delivery wakes it then, a subscription whose source is a timer.
//! The fake ACP agent, temporary folders, and the clock the test moves: nobody waits for real.

use crate::common;

use std::time::{Duration, Instant};

use common::User;
use common::mcp::{Answer, Mcp, server_of};
use flottille_core::store::Store;
use jiff::Timestamp;
use jiff::tz::TimeZone;
use serde_json::{Value, json};

fn user() -> User {
    User::with_fake_agent().with_env("FLOTTILLE_TEST_CLOCK", "1")
}

/// A project `app` over a throwaway repository, and an agent of it whose first turn ended: its id
/// and its MCP session.
fn agent(user: &User) -> (String, Mcp) {
    let folder = user.path("work/app");
    user.git_init(&folder);
    std::fs::write(folder.join("README.md"), "app\n").unwrap();
    user.git(&folder, &["add", "."]);
    user.git(&folder, &["commit", "--quiet", "-m", "start"]);
    user.call("project.add", json!({"folder": folder, "name": "app"}))
        .unwrap();
    let opened = user.received_requests("session/new").len();
    let answer = user
        .call("agent.run", json!({"project": "app", "message": "hello"}))
        .unwrap();
    let id = answer["agent"]["id"].as_str().unwrap().to_owned();
    let (url, authorization) = server_of(user, opened);
    eventually("its first turn", || state(user, &id) == "idle");
    (id, Mcp::initialize(&url, &authorization))
}

fn state(user: &User, agent: &str) -> String {
    user.call("agent.show", json!({"agent": agent})).unwrap()["agent"]["state"]
        .as_str()
        .unwrap()
        .to_owned()
}

fn eventually(what: &str, mut check: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(20);
    while !check() {
        assert!(Instant::now() < deadline, "{what} never happened");
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn wake(mcp: &Mcp, args: Value) -> String {
    let answer: Answer = mcp.call("wake", args);
    assert!(!answer.error, "{}", answer.text);
    answer.text
}

fn refused(mcp: &Mcp, args: Value) -> String {
    let answer: Answer = mcp.call("wake", args);
    assert!(answer.error, "not refused: {}", answer.text);
    answer.text
}

/// The wakes the agent was sent, oldest first.
fn woken(user: &User) -> Vec<String> {
    user.received_requests("session/prompt")
        .iter()
        .filter_map(|p| p["params"]["prompt"][0]["text"].as_str().map(str::to_owned))
        .filter(|p| p.contains("[flottille:subscription]"))
        .collect()
}

fn minutes(user: &User, minutes: u64) {
    user.call("test.advance", json!({"ms": minutes * 60_000}))
        .unwrap();
}

/// The agent's open subscriptions, as the window lists them.
fn listed(user: &User, agent: &str) -> Vec<Value> {
    user.call("subscription.list", json!({"tree": agent}))
        .unwrap()["subscriptions"]
        .as_array()
        .unwrap()
        .clone()
}

/// Nothing comes: the sweep had its chance, and the agent was not woken.
fn nothing_woke(user: &User) {
    std::thread::sleep(Duration::from_millis(500));
    assert!(woken(user).is_empty(), "{:?}", woken(user));
}

#[test]
fn an_agent_asks_a_wake_in_20_minutes_and_is_woken_then_with_its_why() {
    let user = user();
    let (id, mcp) = agent(&user);

    let answer = wake(
        &mcp,
        json!({"minutes": 20, "why": "the deploy of api should be done"}),
    );
    assert!(answer.contains("in 20 min"), "{answer}");
    let listed = listed(&user, &id);
    assert_eq!(listed.len(), 1, "{listed:?}");
    assert_eq!(listed[0]["source"], "timer");
    assert_eq!(listed[0]["named"], "wake: the deploy of api should be done");

    minutes(&user, 19);
    nothing_woke(&user);
    minutes(&user, 2);
    eventually("the wake", || !woken(&user).is_empty());
    let woken = woken(&user);
    assert_eq!(woken.len(), 1, "{woken:?}");
    assert!(
        woken[0].contains("the deploy of api should be done"),
        "{woken:?}"
    );
    assert!(woken[0].contains("20 min later"), "{woken:?}");
    // The time it asked at, as a time: `…T…Z`.
    assert!(woken[0].contains("Z"), "{woken:?}");
    assert!(self::listed(&user, &id).is_empty(), "it is over");
}

/// The daemon's clock.
fn now(user: &User) -> u64 {
    user.call("test.advance", json!({"ms": 0})).unwrap()["now"]
        .as_u64()
        .unwrap()
}

fn paris() -> TimeZone {
    TimeZone::get("Europe/Paris").unwrap()
}

fn new_york() -> TimeZone {
    TimeZone::get("America/New_York").unwrap()
}

/// A user whose machine is in Paris.
fn in_paris() -> User {
    user().with_env("TZ", "Europe/Paris")
}

/// `ms` as `wake` takes a time: the date and the hour of the clocks of `zone`.
fn clock(ms: u64, zone: &TimeZone) -> String {
    Timestamp::from_millisecond(ms as i64)
        .unwrap()
        .to_zoned(zone.clone())
        .strftime("%Y-%m-%d %H:%M")
        .to_string()
}

/// Moves the clock to `at`.
fn to(user: &User, at: u64) {
    let ms = at.saturating_sub(now(user));
    user.call("test.advance", json!({"ms": ms})).unwrap();
}

const HOUR: u64 = 3_600_000;
const DAY: u64 = 24 * HOUR;

/// The wakes the agent holds, by number: what they are for, and when they are due.
fn held(user: &User, agent: &str) -> Vec<(u64, String, u64)> {
    let mut held: Vec<(u64, String, u64)> = listed(user, agent)
        .iter()
        .map(|wake| {
            (
                wake["target"]["number"].as_u64().unwrap_or(0),
                wake["target"]["why"].as_str().unwrap().to_owned(),
                wake["expires_at"].as_u64().unwrap(),
            )
        })
        .collect();
    held.sort();
    held
}

#[test]
fn a_second_wake_is_added_and_the_answer_lists_those_set() {
    let user = user();
    let (id, mcp) = agent(&user);

    wake(&mcp, json!({"minutes": 10, "why": "first"}));
    let answer = wake(&mcp, json!({"minutes": 30, "why": "second"}));
    assert!(answer.contains("replaces none"), "{answer}");
    assert!(answer.contains("first"), "{answer}");
    assert_eq!(listed(&user, &id).len(), 2);
    // With nothing, it lists them.
    let listed = wake(&mcp, json!({}));
    assert!(
        listed.contains("first") && listed.contains("second"),
        "{listed}"
    );

    minutes(&user, 11);
    eventually("the first wake", || woken(&user).len() == 1);
    minutes(&user, 20);
    eventually("the second wake", || woken(&user).len() == 2);
    let woken = woken(&user);
    assert!(woken[0].contains("first"), "{woken:?}");
    assert!(woken[1].contains("second"), "{woken:?}");
}

#[test]
fn two_dates_set_each_wakes_the_agent_at_its_hour_with_its_why() {
    let user = in_paris();
    let (id, mcp) = agent(&user);
    let start = now(&user);
    let (first, second) = (
        clock(start + 9 * DAY, &paris()),
        clock(start + 12 * DAY, &paris()),
    );

    let later = wake(&mcp, json!({"at": second, "why": "read notes/demo.md"}));
    assert!(later.contains(&second), "{later}");
    wake(&mcp, json!({"at": first, "why": "prepare the review"}));
    assert_eq!(listed(&user, &id).len(), 2);

    to(&user, start + 9 * DAY - 2 * 60_000);
    nothing_woke(&user);
    to(&user, start + 9 * DAY);
    eventually("the first wake", || woken(&user).len() == 1);
    assert!(woken(&user)[0].contains("prepare the review"));
    assert!(woken(&user)[0].contains(&first));
    to(&user, start + 12 * DAY - 2 * 60_000);
    std::thread::sleep(Duration::from_millis(500));
    assert_eq!(woken(&user).len(), 1);
    to(&user, start + 12 * DAY);
    eventually("the second wake", || woken(&user).len() == 2);
    let told = woken(&user);
    assert!(told[1].contains("read notes/demo.md"), "{told:?}");
    assert!(!told[1].contains("late"), "{told:?}");
    assert!(listed(&user, &id).is_empty());
}

#[test]
fn the_answer_names_the_zone_of_the_machine_s_clocks() {
    let user = user().with_env("TZ", "Etc/UTC");
    let (_, mcp) = agent(&user);
    let start = now(&user);
    let at = clock(start + DAY, &TimeZone::UTC);

    let set = wake(&mcp, json!({"at": at, "why": "the demo"}));
    assert!(set.contains(&at) && set.contains("UTC+00:00"), "{set}");
    // So does the list, and one moved.
    let listed = wake(&mcp, json!({}));
    assert!(listed.contains("UTC+00:00"), "{listed}");
    let moved = wake(&mcp, json!({"number": 1, "minutes": 60}));
    assert!(moved.contains("UTC+00:00"), "{moved}");
}

#[test]
fn one_moved_one_dropped_the_others_stay() {
    let user = in_paris();
    let (id, mcp) = agent(&user);
    let start = now(&user);
    for (day, why) in [(2, "before"), (3, "the demo"), (4, "after"), (5, "later")] {
        wake(
            &mcp,
            json!({"at": clock(start + day * DAY, &paris()), "why": why}),
        );
    }

    let moved = wake(
        &mcp,
        json!({"number": 2, "at": clock(start + 6 * DAY, &paris())}),
    );
    assert!(moved.contains("the demo"), "{moved}");
    let dropped = wake(&mcp, json!({"number": 3, "cancel": true}));
    assert!(dropped.contains("after"), "{dropped}");
    // The answer lists those still set.
    assert!(
        dropped.contains("before") && dropped.contains("the demo") && dropped.contains("later"),
        "{dropped}"
    );
    // Its words alone.
    wake(&mcp, json!({"number": 4, "why": "much later"}));

    let left = held(&user, &id);
    let said: Vec<(u64, &str)> = left.iter().map(|(n, why, _)| (*n, why.as_str())).collect();
    assert_eq!(said, [(1, "before"), (2, "the demo"), (4, "much later")]);
    assert!(left[1].2 > start + 5 * DAY && left[2].2 < left[1].2);

    // Several are set: which one is dropped is said, and one that is not there is refused.
    let which = refused(&mcp, json!({"cancel": true}));
    assert!(
        which.contains("number") && which.contains("the demo"),
        "{which}"
    );
    let none = refused(&mcp, json!({"number": 9, "cancel": true}));
    assert!(none.contains("no wake 9"), "{none}");
    assert_eq!(listed(&user, &id).len(), 3);
}

/// Three wakes of the agent `id`, due 1, 2 and 3 days from now.
fn three(user: &User, mcp: &Mcp) -> u64 {
    let start = now(user);
    for (day, why) in [(1, "call the plumber"), (2, "send the plan"), (3, "pay")] {
        wake(
            mcp,
            json!({"at": clock(start + day * DAY, &paris()), "why": why}),
        );
    }
    start
}

/// The one wake that holds the three.
fn one_for_the_three(user: &User) {
    eventually("the wake", || !woken(user).is_empty());
    std::thread::sleep(Duration::from_millis(500));
    let told = woken(user);
    assert_eq!(told.len(), 1, "{told:?}");
    let places: Vec<usize> = ["call the plumber", "send the plan", "pay"]
        .iter()
        .map(|why| {
            told[0]
                .find(why)
                .unwrap_or_else(|| panic!("{why}: {told:?}"))
        })
        .collect();
    assert!(places.is_sorted(), "{told:?}");
    assert!(told[0].contains("3 wakes"), "{told:?}");
    assert_eq!(told[0].matches("ago").count(), 3, "{told:?}");
}

#[test]
fn the_machine_off_at_the_hour_wakes_it_once_at_the_start_told_how_late() {
    let user = in_paris();
    let (id, mcp) = agent(&user);
    three(&user, &mcp);
    drop(mcp);

    kill_daemon(&user);
    // Four days passed while it was off.
    {
        let mut store = Store::open(&user.path("state/flottille/flottille.db")).unwrap();
        for mut due in store.subscriptions().unwrap() {
            let at = due.expires_at - 4 * DAY;
            let wall = due.target["at"].as_str().unwrap().to_owned();
            assert_eq!(wall, clock(due.expires_at, &paris()));
            store.unsubscribe(&due.id).unwrap();
            due.created_at -= 4 * DAY;
            due.expires_at = at;
            due.target["at"] = json!(clock(at, &paris()));
            store.subscribe(&due).unwrap();
        }
    }
    user.status();

    one_for_the_three(&user);
    assert!(listed(&user, &id).is_empty());
}

#[test]
fn the_machine_asleep_at_the_hour_wakes_it_once_it_is_back_told_how_late() {
    let user = in_paris();
    let (id, mcp) = agent(&user);
    let start = now(&user);
    let at = clock(start + DAY, &paris());
    wake(&mcp, json!({"at": at, "why": "call the plumber"}));

    // A machine that sleeps runs nothing: its clock alone is ahead once it is back.
    to(&user, start + DAY + 3 * HOUR);
    eventually("the wake", || !woken(&user).is_empty());
    let told = woken(&user);
    assert_eq!(told.len(), 1, "{told:?}");
    assert!(told[0].contains(&at), "{told:?}");
    assert!(
        told[0].contains("3 h") && told[0].contains("late"),
        "{told:?}"
    );

    let start = three(&user, &mcp);
    to(&user, start + 4 * DAY);
    eventually("the wake of the three", || woken(&user).len() == 2);
    std::thread::sleep(Duration::from_millis(500));
    let told = woken(&user);
    assert_eq!(told.len(), 2, "{told:?}");
    assert!(
        told[1].contains("3 wakes") && told[1].contains("pay"),
        "{told:?}"
    );
    assert!(listed(&user, &id).is_empty());
}

/// The next time the clocks of Paris go forward (`true`) or back.
fn clocks_change(user: &User, forward: bool) -> u64 {
    let zone = paris();
    let after = Timestamp::from_millisecond((now(user) + 2 * HOUR) as i64).unwrap();
    zone.following(after)
        .find(|change| {
            let summer = change.offset().seconds() == 7_200;
            summer == forward
        })
        .unwrap()
        .timestamp()
        .as_millisecond() as u64
}

/// `02:30` of the day the clocks of Paris change at `at`: the hour that does not exist, or that
/// comes twice.
fn half_past_two(at: u64) -> String {
    format!("{} 02:30", &clock(at, &paris())[..10])
}

#[test]
fn an_hour_that_does_not_exist_is_as_much_later() {
    let user = in_paris();
    let (_, mcp) = agent(&user);
    let change = clocks_change(&user, true);

    let answer = wake(
        &mcp,
        json!({"at": half_past_two(change), "why": "the backup"}),
    );
    assert!(answer.contains("03:30"), "{answer}");
    assert!(answer.contains("does not exist"), "{answer}");

    to(&user, change + 28 * 60_000);
    nothing_woke(&user);
    to(&user, change + 30 * 60_000);
    eventually("the wake", || woken(&user).len() == 1);
}

#[test]
fn an_hour_that_comes_twice_is_the_first() {
    let user = in_paris();
    let (_, mcp) = agent(&user);
    let change = clocks_change(&user, false);

    let answer = wake(
        &mcp,
        json!({"at": half_past_two(change), "why": "the backup"}),
    );
    assert!(answer.contains("comes twice"), "{answer}");

    to(&user, change - 32 * 60_000);
    nothing_woke(&user);
    to(&user, change - 30 * 60_000);
    eventually("the wake", || woken(&user).len() == 1);
    // Not again an hour later.
    to(&user, change + 40 * 60_000);
    std::thread::sleep(Duration::from_millis(500));
    assert_eq!(woken(&user).len(), 1);
}

#[test]
fn a_machine_whose_time_zone_changed_wakes_it_at_the_hour_asked_on_its_clocks() {
    let user = in_paris();
    let (id, mcp) = agent(&user);
    let start = now(&user);
    let at = clock(start + 3 * DAY, &paris());
    wake(&mcp, json!({"at": at, "why": "call the plumber"}));
    wake(&mcp, json!({"minutes": 4 * 24 * 60, "why": "in four days"}));
    let before = held(&user, &id);
    drop(mcp);

    kill_daemon(&user);
    let user = user.with_env("TZ", "America/New_York");
    user.status();
    eventually("the hour of its clocks", || {
        clock(held(&user, &id)[0].2, &new_york()) == at
    });
    let after = held(&user, &id);
    assert!(after[0].2 > before[0].2, "{before:?} {after:?}");
    // What was asked in minutes is no hour of a clock: it stays.
    assert_eq!(after[1], before[1]);

    to(&user, after[0].2 - 2 * 60_000);
    nothing_woke(&user);
    to(&user, after[0].2);
    eventually("the wake", || woken(&user).len() == 1);
    assert!(woken(&user)[0].contains("call the plumber"));
}

#[test]
fn a_time_past_one_too_far_and_a_twenty_first_are_refused_with_the_reason() {
    let user = in_paris();
    let (id, mcp) = agent(&user);
    let start = now(&user);

    let past = refused(
        &mcp,
        json!({"at": clock(start - DAY, &paris()), "why": "late"}),
    );
    assert!(past.contains("past"), "{past}");
    // It says what time it is.
    assert!(
        past.contains(&clock(start, &paris())[..13]) && past.contains("Europe/Paris"),
        "{past}"
    );
    let far = refused(
        &mcp,
        json!({"at": clock(start + 370 * DAY, &paris()), "why": "far"}),
    );
    assert!(far.contains("a year ahead"), "{far}");
    for at in ["2027-01-11", "monday 08:30", "2027-02-30 08:30"] {
        let unread = refused(&mcp, json!({"at": at, "why": "unread"}));
        assert!(unread.contains("2027-01-11 08:30"), "{at}: {unread}");
    }
    let both = refused(
        &mcp,
        json!({"at": clock(start + DAY, &paris()), "minutes": 5, "why": "both"}),
    );
    assert!(both.contains("not both"), "{both}");
    assert!(listed(&user, &id).is_empty());

    for number in 1..=20 {
        wake(
            &mcp,
            json!({"at": clock(start + number * DAY, &paris()), "why": format!("day {number}")}),
        );
    }
    let full = refused(
        &mcp,
        json!({"at": clock(start + 30 * DAY, &paris()), "why": "one more"}),
    );
    assert!(full.contains("20") && full.contains("day 7"), "{full}");
    assert_eq!(listed(&user, &id).len(), 20);
    // One moved is not one more.
    wake(
        &mcp,
        json!({"number": 7, "at": clock(start + 30 * DAY, &paris())}),
    );
}

#[test]
fn the_single_wake_of_an_agent_of_before_is_kept_over_the_update() {
    let user = user();
    let (id, mcp) = agent(&user);
    wake(&mcp, json!({"minutes": 60, "why": "the old one"}));

    kill_daemon(&user);
    // As the release before stored it: what it is for, and nothing else.
    {
        let mut store = Store::open(&user.path("state/flottille/flottille.db")).unwrap();
        let mut old = store.subscriptions().unwrap().remove(0);
        store.unsubscribe(&old.id).unwrap();
        old.target = json!({"why": "the old one"});
        store.subscribe(&old).unwrap();
    }
    user.status();
    eventually("the agent back", || state(&user, &id) == "idle");
    assert_eq!(listed(&user, &id).len(), 1);

    minutes(&user, 61);
    eventually("the wake", || woken(&user).len() == 1);
    assert!(woken(&user)[0].contains("the old one"));
    drop(mcp);
}

#[test]
fn a_wake_a_day_away_or_more_leaves_the_agent_at_rest() {
    let user = in_paris();
    let (id, mcp) = agent(&user);
    let start = now(&user);
    wake(
        &mcp,
        json!({"at": clock(start + 9 * DAY, &paris()), "why": "the demo"}),
    );
    let waits = |user: &User| -> Value {
        user.call("agent.tree", json!({"agent": id})).unwrap()["agents"][0]["waiting_on"].clone()
    };
    assert!(waits(&user).is_null());
    // The nearest one says when.
    wake(&mcp, json!({"minutes": 60, "why": "second"}));
    wake(&mcp, json!({"minutes": 20, "why": "first"}));
    assert_eq!(waits(&user), "subscription");
    let tree = user.call("agent.tree", json!({"agent": id})).unwrap();
    assert_eq!(
        tree["agents"][0]["doing"], "waiting for its wake in 20 min",
        "{tree}"
    );
}

#[test]
fn cancel_removes_the_wake_and_nothing_wakes_the_agent() {
    let user = user();
    let (id, mcp) = agent(&user);

    wake(&mcp, json!({"minutes": 5, "why": "look again"}));
    let answer = wake(&mcp, json!({"cancel": true}));
    assert!(answer.contains("look again"), "{answer}");
    assert!(listed(&user, &id).is_empty());
    let again = refused(&mcp, json!({"cancel": true}));
    assert!(again.contains("no wake"), "{again}");

    minutes(&user, 6);
    nothing_woke(&user);
}

#[test]
fn minutes_past_a_year_or_no_why_are_refused_before_anything() {
    let user = user();
    let (id, mcp) = agent(&user);

    for minutes in [0, 525_601] {
        let text = refused(&mcp, json!({"minutes": minutes, "why": "later"}));
        assert!(text.contains("from 1 to 525600"), "{text}");
    }
    for args in [
        json!({"minutes": 5}),
        json!({"minutes": 5, "why": "  "}),
        json!({"why": "later"}),
    ] {
        refused(&mcp, args);
    }
    let long = "x".repeat(601);
    refused(&mcp, json!({"minutes": 5, "why": long}));
    assert!(listed(&user, &id).is_empty());
    assert!(wake(&mcp, json!({"minutes": 6001, "why": "x".repeat(600)})).contains("in 6001 min"));
}

/// Kills the daemon as a crash would; the next call starts another.
fn kill_daemon(user: &User) {
    let daemon = user.status()["pid"].as_u64().unwrap();
    // SAFETY: kill has no memory precondition.
    unsafe { libc::kill(daemon as i32, libc::SIGKILL) };
    let deadline = Instant::now() + Duration::from_secs(10);
    while std::path::Path::new(&format!("/proc/{daemon}")).exists() {
        assert!(Instant::now() < deadline, "the daemon did not die");
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn a_wake_survives_a_daemon_restart() {
    let user = user();
    let (id, mcp) = agent(&user);
    wake(&mcp, json!({"minutes": 20, "why": "after the restart"}));
    drop(mcp);

    kill_daemon(&user);
    user.status();
    assert_eq!(listed(&user, &id).len(), 1);
    nothing_woke(&user);
    minutes(&user, 21);
    eventually("the wake", || !woken(&user).is_empty());
    assert!(woken(&user)[0].contains("after the restart"));
}

#[test]
fn a_wake_due_while_the_daemon_was_down_fires_at_start() {
    let user = user();
    let (_, mcp) = agent(&user);
    wake(&mcp, json!({"minutes": 20, "why": "due meanwhile"}));
    drop(mcp);

    kill_daemon(&user);
    // Twenty minutes passed while it was down.
    {
        let mut store = Store::open(&user.path("state/flottille/flottille.db")).unwrap();
        let mut due = store.subscriptions().unwrap().remove(0);
        due.created_at -= 20 * 60_000;
        due.expires_at -= 20 * 60_000;
        store.subscribe(&due).unwrap();
    }
    user.status();
    eventually("the wake", || !woken(&user).is_empty());
    assert!(woken(&user)[0].contains("due meanwhile"));
}

#[test]
fn an_ended_agent_s_wake_is_removed() {
    let user = user();
    let (id, mcp) = agent(&user);
    wake(&mcp, json!({"minutes": 5, "why": "later"}));

    user.call("agent.stop", json!({"agent": id})).unwrap();
    eventually("the wake is removed", || listed(&user, &id).is_empty());
    minutes(&user, 6);
    nothing_woke(&user);
}

#[test]
fn the_agent_waiting_on_its_wake_says_so_and_forge_never_counts_it() {
    let user = user();
    let (id, mcp) = agent(&user);
    wake(&mcp, json!({"minutes": 20, "why": "later"}));

    let tree = user.call("agent.tree", json!({"agent": id})).unwrap();
    let me = tree["agents"]
        .as_array()
        .unwrap()
        .iter()
        .find(|a| a["agent"]["id"] == id.as_str())
        .unwrap()
        .clone();
    assert_eq!(me["waiting_on"], "subscription", "{me}");
    assert_eq!(me["doing"], "waiting for its wake in 20 min", "{me}");
}
