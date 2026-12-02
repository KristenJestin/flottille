//! What an agent launched lives in its launcher's tree (#1537, `docs/remote.md`, "Machines are
//! one", points 6 to 8): a lasting launch is a child of its launcher in `agent.tree`, at any
//! depth, each node says the most urgent mark below it and what a child asks its launcher, and
//! the user answers a child's question as they answer a led session's. The fake ACP agent,
//! temporary folders, no real agent.

use crate::common;

use std::time::{Duration, Instant};

use common::User;
use common::mcp::{Mcp, server_of};
use serde_json::{Value, json};

/// A project `app` over a throwaway repository, and a root of it in Full, its first turn ended:
/// its id and its MCP session.
fn lead(user: &User) -> (String, Mcp) {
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
    user.call("agent.mode", json!({"agent": id, "mode": "full"}))
        .unwrap();
    eventually("its first turn", || turns(user, &id) == 1);
    (id, Mcp::initialize(&url, &authorization))
}

/// What `mcp`'s agent launched with `arguments`: its id and MCP session, once it started.
fn launch(user: &User, mcp: &Mcp, arguments: Value) -> (String, Mcp) {
    let opened = user.received_requests("session/new").len();
    let title = arguments["title"].clone();
    let answer = mcp.call("agent_launch", arguments);
    assert!(!answer.error, "{}", answer.text);
    let (url, authorization) = server_of(user, opened);
    let id = agents(user)
        .into_iter()
        .find(|a| a["title"] == title)
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_owned();
    (id, Mcp::initialize(&url, &authorization))
}

fn agents(user: &User) -> Vec<Value> {
    user.call("agent.list", json!({})).unwrap()["agents"]
        .as_array()
        .unwrap()
        .clone()
}

fn turns(user: &User, agent: &str) -> usize {
    flottille_core::store::Store::open_read_only(&user.path("state/flottille/flottille.db"))
        .unwrap()
        .last_agent_events(agent, "agent.turn_ended", 200)
        .unwrap()
        .len()
}

fn state(user: &User, id: &str) -> String {
    agents(user)
        .into_iter()
        .find(|a| a["id"] == id)
        .and_then(|a| a["state"].as_str().map(str::to_owned))
        .unwrap_or_default()
}

fn eventually(what: &str, check: impl Fn() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(20);
    while !check() {
        assert!(Instant::now() < deadline, "{what} never happened");
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// The ids of the tree of `agent`, as `agent.tree` gives it, in its order.
fn tree(user: &User, agent: &str) -> Vec<Value> {
    user.call("agent.tree", json!({"agent": agent})).unwrap()["agents"]
        .as_array()
        .unwrap()
        .clone()
}

fn ids(entries: &[Value]) -> Vec<String> {
    entries
        .iter()
        .map(|entry| entry["agent"]["id"].as_str().unwrap().to_owned())
        .collect()
}

fn entry(user: &User, root: &str, id: &str) -> Value {
    tree(user, root)
        .into_iter()
        .find(|entry| entry["agent"]["id"] == id)
        .unwrap()
}

/// The roots `agent.trees` lists.
fn roots(user: &User) -> Vec<String> {
    user.call("agent.trees", json!({})).unwrap()["trees"]
        .as_array()
        .unwrap()
        .iter()
        .map(|tree| tree["status"]["agent"]["id"].as_str().unwrap().to_owned())
        .collect()
}

#[test]
fn the_tree_of_a_session_holds_its_lasting_launches_as_children() {
    let user = User::with_fake_agent();
    let (lead, mcp) = lead(&user);
    let (led, led_mcp) = launch(
        &user,
        &mcp,
        json!({"kind": "led", "title": "Login", "brief": "Fix the login."}),
    );
    let (child, _) = launch(
        &user,
        &led_mcp,
        json!({"kind": "child", "title": "worker", "brief": "Write the tests."}),
    );

    let shown = tree(&user, &lead);

    assert_eq!(ids(&shown), [lead.clone(), led.clone(), child.clone()]);
    assert_eq!(shown[1]["agent"]["led_by"], lead.as_str());
    assert_eq!(shown[2]["agent"]["parent"], led.as_str());
    // Its launcher's tree holds it: it is no root of its own in the list of trees.
    let listed = roots(&user);
    assert!(listed.contains(&lead), "{listed:?}");
    assert!(!listed.contains(&led), "{listed:?}");
}

#[test]
fn a_node_says_the_most_urgent_mark_below_it_and_what_a_child_asks() {
    let user = User::with_fake_agent();
    let (lead, mcp) = lead(&user);
    let (child, child_mcp) = launch(
        &user,
        &mcp,
        json!({"kind": "child", "title": "worker", "brief": "Write the tests."}),
    );
    let (led, led_mcp) = launch(
        &user,
        &mcp,
        json!({"kind": "led", "title": "Login", "brief": "Fix the login."}),
    );
    eventually("the led session's first turn", || turns(&user, &led) == 1);

    let asked = child_mcp.call("ask", json!({"question": "Which test framework?"}));
    assert!(!asked.error, "{}", asked.text);
    // The led session asks the user's leave for a launch: a request held for the user.
    user.call("agent.mode", json!({"agent": led, "mode": "ask"}))
        .unwrap();
    let held = led_mcp.call(
        "agent_launch",
        json!({"kind": "led", "title": "Docs", "brief": "Write the docs."}),
    );
    assert!(
        held.text.starts_with("Waiting for the user's approval"),
        "{}",
        held.text
    );

    eventually("the child's question said", || {
        entry(&user, &lead, &child)["asks"] == "Which test framework?"
    });
    let led_entry = entry(&user, &lead, &led);
    assert_eq!(led_entry["attention"]["state"], "needs_user", "{led_entry}");
    assert_eq!(led_entry["attention"]["agent"], led.as_str(), "{led_entry}");
    let root = entry(&user, &lead, &lead);
    assert_eq!(root["attention"]["state"], "needs_user", "{root}");
    assert_eq!(root["attention"]["agent"], led.as_str(), "{root}");
    assert_eq!(root["needs_user"], true, "{root}");
    let child_entry = entry(&user, &lead, &child);
    assert_eq!(
        child_entry["attention"]["state"], "waiting",
        "{child_entry}"
    );
}

#[test]
fn the_daemon_takes_the_user_s_answer_to_a_child_s_question() {
    let user = User::with_fake_agent();
    let (lead, mcp) = lead(&user);
    let (child, child_mcp) = launch(
        &user,
        &mcp,
        json!({"kind": "child", "title": "worker", "brief": "Write the tests."}),
    );
    eventually("the child at rest", || state(&user, &child) == "idle");
    // Its launcher talks to it: the user does not, while it asks nothing.
    let refused = user
        .call("agent.send", json!({"agent": child, "message": "Hello."}))
        .unwrap_err()
        .1;
    assert!(refused.contains("only its parent"), "{refused}");

    let asked = child_mcp.call("ask", json!({"question": "Which test framework?"}));
    assert!(!asked.error, "{}", asked.text);
    user.call(
        "agent.send",
        json!({"agent": child, "message": "Use the standard one."}),
    )
    .unwrap();

    eventually("the child waits no more", || {
        entry(&user, &lead, &child)["waiting_on"].is_null()
    });
}

#[test]
fn the_user_answers_a_child_s_question_from_its_card() {
    let user = User::with_fake_agent();
    let (lead, mcp) = lead(&user);
    let (child, child_mcp) = launch(
        &user,
        &mcp,
        json!({"kind": "child", "title": "worker", "brief": "Write the tests."}),
    );
    eventually("the child at rest", || state(&user, &child) == "idle");
    let asked = child_mcp.call(
        "ask",
        json!({"questions": [{"question": "Which framework?",
            "options": [{"label": "The standard one"}, {"label": "Another"}]}]}),
    );
    assert!(!asked.error, "{}", asked.text);
    let seq =
        flottille_core::store::Store::open_read_only(&user.path("state/flottille/flottille.db"))
            .unwrap()
            .last_agent_events(&child, "agent.asked", 1)
            .unwrap()[0]
            .seq;

    user.call(
        "agent.answer",
        json!({"agent": child, "question": seq, "answers": [{"choices": ["The standard one"]}]}),
    )
    .unwrap();

    eventually("the child waits no more", || {
        entry(&user, &lead, &child)["waiting_on"].is_null()
    });
}

#[test]
fn the_user_stops_a_child_a_session_launched() {
    let user = User::with_fake_agent();
    let (lead, mcp) = lead(&user);
    let (child, _) = launch(
        &user,
        &mcp,
        json!({"kind": "child", "title": "worker", "brief": "Write the tests."}),
    );

    user.call("agent.stop", json!({"agent": child})).unwrap();

    eventually("the child ended", || {
        entry(&user, &lead, &child)["agent"]["state"] == "ended"
    });
    assert_ne!(entry(&user, &lead, &lead)["agent"]["state"], "ended");
}
