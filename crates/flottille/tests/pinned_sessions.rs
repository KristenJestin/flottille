//! The scenarios of a pinned session (#1957, `docs/design.md` §5.7): a root the user pins is
//! never ended for inactivity, whatever its dates, and stays one to end as any other. The clock is
//! the one the daemon's tests move (`FLOTTILLE_TEST_CLOCK`, `test.advance`). The agent is the fake
//! ACP agent, in a throwaway repository and temporary XDG folders.

use crate::common;

use std::time::{Duration, Instant};

use common::User;
use common::mcp::{Mcp, server_of};
use flottille_core::store::Store;
use serde_json::{Value, json};

const DAY: u64 = 24 * 3_600_000;

/// A user whose agents answer every message, with a judge allowing every call, and a project
/// `app` over a throwaway repository.
fn user() -> User {
    let user = User::with_fake_agent()
        .with_env("FLOTTILLE_TEST_CLOCK", "1")
        .with_allowing_judge();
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
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// A root the user starts in `app`, idle once its first turn ended: its id and its MCP session.
fn root(user: &User) -> (String, Mcp) {
    let opened = user.received_requests("session/new").len();
    let started = user
        .call("agent.run", json!({"project": "app", "message": "hello"}))
        .unwrap();
    let id = started["agent"]["id"].as_str().unwrap().to_owned();
    let (url, authorization) = server_of(user, opened);
    eventually("the first turn", || state(user, &id) == "idle");
    (id, Mcp::initialize(&url, &authorization))
}

fn show(user: &User, agent: &str) -> Value {
    user.call("agent.show", json!({"agent": agent})).unwrap()["agent"].clone()
}

fn state(user: &User, agent: &str) -> String {
    show(user, agent)["state"].as_str().unwrap().to_owned()
}

fn pin(user: &User, agent: &str, pinned: bool) -> Value {
    user.call("agent.pin", json!({"agent": agent, "pinned": pinned}))
        .unwrap()
}

/// The id of the child titled `title`, once the store holds it.
fn child_titled(user: &User, title: &str) -> Option<String> {
    Store::open_read_only(&user.path("state/flottille/flottille.db"))
        .unwrap()
        .agents()
        .unwrap()
        .into_iter()
        .find(|agent| agent.title.as_deref() == Some(title))
        .map(|agent| agent.id)
}

fn advance(user: &User, ms: u64) {
    user.call("test.advance", json!({"ms": ms})).unwrap();
}

#[test]
fn a_pinned_root_at_rest_past_the_days_is_not_ended_and_an_unpinned_one_beside_it_is() {
    let user = user();
    let (pinned, _a) = root(&user);
    let (unpinned, _b) = root(&user);
    pin(&user, &pinned, true);
    user.call("sessions.set", json!({"days": 3})).unwrap();

    advance(&user, 10 * DAY);

    eventually("the unpinned one's end", || {
        state(&user, &unpinned) == "ended"
    });
    assert_eq!(
        show(&user, &unpinned)["state_reason"],
        "inactive for 3 days"
    );
    assert_eq!(state(&user, &pinned), "idle");
    assert_eq!(show(&user, &pinned)["pinned"], true);
}

#[test]
fn an_unpinned_root_is_ended_for_inactivity_again() {
    let user = user();
    let (id, _mcp) = root(&user);
    pin(&user, &id, true);
    user.call("sessions.set", json!({"days": 3})).unwrap();
    advance(&user, 10 * DAY);
    assert_eq!(state(&user, &id), "idle");

    pin(&user, &id, false);
    advance(&user, 2 * 3_600_000);

    eventually("the end", || state(&user, &id) == "ended");
}

#[test]
fn a_pinned_session_is_still_ended_by_the_user_s_end_session() {
    let user = user();
    let (id, _mcp) = root(&user);
    pin(&user, &id, true);

    user.call("agent.stop", json!({"agent": id})).unwrap();

    eventually("the end", || state(&user, &id) == "ended");
    assert_eq!(show(&user, &id)["pinned"], true, "the pin stays its own");
}

#[test]
fn the_pin_survives_a_restart_of_the_daemon() {
    let user = user();
    let (id, _mcp) = root(&user);
    pin(&user, &id, true);

    assert!(user.run(&["daemon", "stop"]).status.success());
    user.status();

    assert_eq!(show(&user, &id)["pinned"], true);
    user.call("sessions.set", json!({"days": 3})).unwrap();
    advance(&user, 10 * DAY);
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(state(&user, &id), "idle");
}

#[test]
fn agent_pin_on_a_child_is_refused_with_its_sentence_and_nothing_changes() {
    let user = user();
    let (_root, mcp) = root(&user);
    let launched = mcp.call(
        "agent_launch",
        json!({"kind": "child", "title": "Tests", "brief": "Write the tests."}),
    );
    assert!(!launched.error, "{}", launched.text);
    eventually("the child", || child_titled(&user, "Tests").is_some());
    let child = child_titled(&user, "Tests").unwrap();
    let watch = user.watch(&["--after", "0"]);

    let refused = user
        .call("agent.pin", json!({"agent": child, "pinned": true}))
        .unwrap_err();

    assert_eq!(refused.0, "refused", "{refused:?}");
    assert_eq!(refused.1, "only a root session can be pinned");
    assert_eq!(show(&user, &child)["pinned"], false);
    std::thread::sleep(Duration::from_millis(300));
    assert!(
        !watch
            .within(Duration::from_millis(300))
            .iter()
            .any(|e| e["name"] == "agent.pinned"),
        "nothing was pinned"
    );
}

#[test]
fn a_pin_is_an_event_and_is_in_the_list_the_show_and_the_tree() {
    let user = user();
    let (id, _mcp) = root(&user);
    assert_eq!(show(&user, &id)["pinned"], false);
    let watch = user.watch(&["--after", "0"]);

    let answer = pin(&user, &id, true);

    assert_eq!(answer["agent"]["id"], id.as_str());
    assert_eq!(answer["agent"]["pinned"], true);
    let events = watch.until(|e| e["name"] == "agent.pinned");
    let event = events.last().unwrap();
    assert_eq!(event["data"], json!({"agent": id, "pinned": true}));
    assert_eq!(show(&user, &id)["pinned"], true);
    let listed = user.call("agent.list", json!({})).unwrap();
    let listed = listed["agents"]
        .as_array()
        .unwrap()
        .iter()
        .find(|a| a["id"] == id.as_str())
        .unwrap()
        .clone();
    assert_eq!(listed["pinned"], true);
    let tree = user.call("agent.tree", json!({"agent": id})).unwrap();
    assert_eq!(tree["agents"][0]["agent"]["pinned"], true, "{tree}");
}

#[test]
fn flottille_agent_pin_and_unpin_change_the_flag_and_say_so() {
    let user = user();
    let (id, _mcp) = root(&user);

    let pinned = user.run(&["agent", "pin", &id]);
    assert!(pinned.status.success(), "{pinned:?}");
    assert_eq!(
        String::from_utf8_lossy(&pinned.stdout),
        format!("Pinned agent {id}: it stays open, never closed for inactivity.\n")
    );
    assert_eq!(show(&user, &id)["pinned"], true);
    let shown = user.run(&["agent", "show", &id]);
    assert!(
        String::from_utf8_lossy(&shown.stdout)
            .contains("\n  pinned: stays open, never closed for inactivity\n"),
        "{}",
        String::from_utf8_lossy(&shown.stdout)
    );

    let unpinned = user.run(&["agent", "unpin", &id, "--json"]);
    assert!(unpinned.status.success(), "{unpinned:?}");
    let said: Value = serde_json::from_slice(&unpinned.stdout).unwrap();
    assert_eq!(said["agent"]["pinned"], false);
    let unpinned = user.run(&["agent", "unpin", &id]);
    assert_eq!(
        String::from_utf8_lossy(&unpinned.stdout),
        format!("Unpinned agent {id}: it may be closed for inactivity again.\n")
    );
    let shown = user.run(&["agent", "show", &id]);
    assert!(
        !String::from_utf8_lossy(&shown.stdout).contains("pinned:"),
        "{}",
        String::from_utf8_lossy(&shown.stdout)
    );
}
