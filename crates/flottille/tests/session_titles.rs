//! A session's title (#589, #1788, `docs/tools.md`, "The session's title"): its root's agent
//! names it with `session_title` in its first turn, one it gives later answers the user and is
//! theirs, the user renames it, and the title is checked and masked. Against the real daemon with the fake ACP agent,
//! throwaway repositories and temporary XDG folders.

use crate::common;

use std::process::Output;
use std::time::{Duration, Instant};

use common::User;
use common::mcp::{Answer, Mcp, server_of};
use serde_json::{Value, json};

/// A user whose root titles its session in the turn of "rework the site".
fn user() -> User {
    scripted(User::with_fake_agent())
}

/// The same, on the clock the test moves: a wake comes when it says so.
fn user_with_clock() -> User {
    scripted(User::with_fake_agent().with_env("FLOTTILLE_TEST_CLOCK", "1"))
}

fn scripted(user: User) -> User {
    user.fake_script(json!({"turns": [
        {"when": "rework the site", "do": [
            {"mcp": {"tool": "session_title", "arguments": {"title": "Rework the Flottille site"}}},
            {"say": "On it."}
        ]},
        {"when": "cut the first turn", "times": 1, "do": [{"die": 0}]},
        {"when": "Your process died", "do": [
            {"mcp": {"tool": "session_title", "arguments": {"title": "Move the site to Astro"}}}
        ]},
        {"when": "hold the first turn", "do": [{"hold": "release"}]},
        {"when": "[flottille:subscription]", "do": [
            {"mcp": {"tool": "session_title", "arguments": {"title": "Move the site to Astro"}}}
        ]},
        {"when": "retitle yourself", "do": [
            {"mcp": {"tool": "session_title", "arguments": {"title": "Document the Flottille site"}}}
        ]},
        {"when": "title it twice", "do": [
            {"mcp": {"tool": "session_title", "arguments": {"title": "Rework the Flottille site"}}},
            {"mcp": {"tool": "session_title", "arguments": {"title": "Move the site to Astro"}}}
        ]},
        {"when": "title it when I have named it", "do": [
            {"hold": "release"},
            {"mcp": {"tool": "session_title", "arguments": {"title": "Rework the Flottille site"}}}
        ]}
    ]}));
    user
}

fn project(user: &User) {
    let folder = user.path("work/app");
    user.git_init(&folder);
    std::fs::write(folder.join("README.md"), "app\n").unwrap();
    user.git(&folder, &["add", "."]);
    user.git(&folder, &["commit", "--quiet", "-m", "start"]);
    user.call("project.add", json!({"folder": folder, "name": "app"}))
        .unwrap();
}

fn eventually(what: &str, check: impl Fn() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(15);
    while !check() {
        assert!(Instant::now() < deadline, "{what} never happened");
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn shown(user: &User, agent: &str) -> Value {
    user.call("agent.show", json!({"agent": agent})).unwrap()
}

/// A root the user starts with `message`, its first turn ended: its id and its MCP session.
fn root(user: &User, message: &str) -> (String, Mcp) {
    let opened = user.received_requests("session/new").len();
    let started = user
        .call("agent.start", json!({"project": "app", "message": message}))
        .unwrap();
    let id = started["agent"]["id"].as_str().unwrap().to_owned();
    let (url, authorization) = server_of(user, opened);
    eventually("the turn's end", || {
        shown(user, &id)["agent"]["state"] == "idle"
    });
    (id, Mcp::initialize(&url, &authorization))
}

/// The `agent.titled` events of the agent, their data.
fn titled(user: &User, agent: &str) -> Vec<Value> {
    shown(user, agent)["events"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|event| event["name"] == "agent.titled")
        .map(|event| event["data"].clone())
        .collect()
}

fn refused(answer: Answer) -> String {
    assert!(answer.error, "not refused: {}", answer.text);
    answer.text
}

fn title_of(user: &User, agent: &str) -> (Value, Value) {
    let agent = &shown(user, agent)["agent"];
    (agent["title"].clone(), agent["titled_by"].clone())
}

#[test]
fn a_root_agent_titles_its_session_in_its_first_turn() {
    let user = user();
    project(&user);
    let (id, _) = root(&user, "rework the site, all of it, page by page");

    assert_eq!(
        title_of(&user, &id),
        (json!("Rework the Flottille site"), json!("agent"))
    );
    assert_eq!(
        titled(&user, &id),
        [json!({"agent": id, "title": "Rework the Flottille site", "by": "agent"})]
    );
}

#[test]
fn a_title_too_long_or_on_several_lines_is_refused_with_the_reason() {
    let user = user();
    project(&user);
    let (id, mcp) = root(&user, "look around");

    let long = "Rework every page of the Flottille site with a brand new design system";
    let why = refused(mcp.call("session_title", json!({"title": long})));
    assert!(why.contains("at most 60 characters"), "{why}");
    let why = refused(mcp.call("session_title", json!({"title": "Rework the\nsite"})));
    assert!(why.contains("one line"), "{why}");
    let why = refused(mcp.call("session_title", json!({"title": "Site"})));
    assert!(why.contains("3 to 8 words"), "{why}");
    let why = refused(mcp.call("session_title", json!({"title": "a b c d e f g h i"})));
    assert!(why.contains("3 to 8 words"), "{why}");

    assert_eq!(title_of(&user, &id), (Value::Null, Value::Null));
    assert!(titled(&user, &id).is_empty());
}

/// The `agent.tool_served` events of the agent's `session_title` calls, their data.
fn served(user: &User, agent: &str) -> Vec<Value> {
    shown(user, agent)["events"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|event| {
            event["name"] == "agent.tool_served" && event["data"]["tool"] == "session_title"
        })
        .map(|event| event["data"].clone())
        .collect()
}

#[test]
fn a_call_refused_for_its_input_says_so_at_its_end_and_another_refusal_does_not() {
    let user = user();
    project(&user);
    let (id, mcp) = root(&user, "look around");

    refused(mcp.call("session_title", json!({"title": "Site"})));
    refused(mcp.call("session_title", json!({"title": "Rework the\nsite"})));
    refused(mcp.call("session_title", json!({"title": 7})));
    let answer = mcp.call(
        "session_title",
        json!({"title": "Rework the Flottille site"}),
    );
    assert!(!answer.error, "{}", answer.text);
    let ends: Vec<(Value, Value)> = served(&user, &id)
        .iter()
        .map(|end| (end["outcome"].clone(), end["input_refused"].clone()))
        .collect();
    assert_eq!(
        ends,
        [
            (json!("refused"), json!(true)),
            (json!("refused"), json!(true)),
            (json!("refused"), json!(true)),
            (json!("ok"), Value::Null),
        ]
    );
}

#[test]
fn an_agent_retitles_its_session_in_its_first_turn() {
    let user = user();
    project(&user);
    let (id, _) = root(&user, "title it twice");

    assert_eq!(
        title_of(&user, &id),
        (json!("Move the site to Astro"), json!("agent"))
    );
    assert_eq!(titled(&user, &id).len(), 2);
}

#[test]
fn a_title_the_agent_gives_in_a_later_turn_is_the_user_s() {
    let user = user();
    project(&user);
    let (id, mcp) = root(&user, "rework the site");
    assert_eq!(
        title_of(&user, &id).1,
        json!("agent"),
        "its own, in its first turn"
    );

    let answer = mcp.call("session_title", json!({"title": "Move the site to Astro"}));
    assert!(!answer.error, "{}", answer.text);

    assert_eq!(
        title_of(&user, &id),
        (json!("Move the site to Astro"), json!("user"))
    );
    assert_eq!(
        titled(&user, &id).last().unwrap(),
        &json!({"agent": id, "title": "Move the site to Astro", "by": "user"})
    );
    // The title is checked as ever.
    let why = refused(mcp.call("session_title", json!({"title": "Site"})));
    assert!(why.contains("3 to 8 words"), "{why}");
    assert_eq!(title_of(&user, &id).0, json!("Move the site to Astro"));
}

#[test]
fn a_title_the_agent_gives_in_a_later_turn_replaces_the_one_the_user_gave() {
    let user = user();
    project(&user);
    let (id, mcp) = root(&user, "rework the site");
    user.call(
        "agent.rename",
        json!({"agent": id, "title": "Site, take two"}),
    )
    .unwrap();

    // The user asked it to rename itself: that is the user's title, as the last they gave.
    let answer = mcp.call("session_title", json!({"title": "Move the site to Astro"}));
    assert!(!answer.error, "{}", answer.text);
    assert_eq!(
        title_of(&user, &id),
        (json!("Move the site to Astro"), json!("user"))
    );
}

#[test]
fn the_user_renames_a_session_and_the_agent_cannot_retitle_it_in_its_first_turn() {
    let user = user();
    project(&user);
    let id = user
        .call(
            "agent.start",
            json!({"project": "app", "message": "title it when I have named it"}),
        )
        .unwrap()["agent"]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    // The turn holds: it is the agent's first.
    user.call(
        "agent.rename",
        json!({"agent": id, "title": "Site, take two"}),
    )
    .unwrap();
    std::fs::write(user.path("fake/release"), "").unwrap();
    eventually("the turn's end", || {
        shown(&user, &id)["agent"]["state"] == "idle"
    });

    assert_eq!(
        title_of(&user, &id),
        (json!("Site, take two"), json!("user"))
    );
    assert_eq!(
        served(&user, &id)
            .iter()
            .map(|end| (end["outcome"].clone(), end["input_refused"].clone()))
            .collect::<Vec<_>>(),
        [(json!("refused"), Value::Null)],
        "refused for the user's title, not for its input"
    );
}

/// Moves the test clock by `minutes`.
fn minutes(user: &User, minutes: u64) {
    user.call("test.advance", json!({"ms": minutes * 60_000}))
        .unwrap();
}

#[test]
fn a_title_the_agent_gives_in_a_turn_a_wake_started_stays_its_own() {
    let user = user_with_clock();
    project(&user);
    let (id, mcp) = root(&user, "look around");
    let woke = mcp.call("wake", json!({"minutes": 1, "why": "check the deploy"}));
    assert!(!woke.error, "{}", woke.text);

    minutes(&user, 2);
    eventually("the title", || !titled(&user, &id).is_empty());

    assert_eq!(
        title_of(&user, &id),
        (json!("Move the site to Astro"), json!("agent")),
        "no message of the user started that turn"
    );
}

#[test]
fn a_turn_a_wake_started_cannot_retitle_what_the_user_named() {
    let user = user_with_clock();
    project(&user);
    let (id, mcp) = root(&user, "look around");
    user.call(
        "agent.rename",
        json!({"agent": id, "title": "Site, take two"}),
    )
    .unwrap();
    let woke = mcp.call("wake", json!({"minutes": 1, "why": "check the deploy"}));
    assert!(!woke.error, "{}", woke.text);

    minutes(&user, 2);
    eventually("the call", || !served(&user, &id).is_empty());

    assert_eq!(
        title_of(&user, &id),
        (json!("Site, take two"), json!("user"))
    );
    assert_eq!(served(&user, &id)[0]["outcome"], "refused");
}

#[test]
fn a_session_a_pilot_asks_to_title_itself_keeps_its_agent_s_title() {
    let user = user();
    project(&user);
    let (pilot, mcp) = root(&user, "look around");
    user.call("agent.mode", json!({"agent": pilot, "mode": "full"}))
        .unwrap();
    let launched = mcp.call(
        "agent_launch",
        json!({"kind": "led", "title": "Docs", "brief": "Write the docs"}),
    );
    assert!(!launched.error, "{}", launched.text);
    let led = || -> String {
        let agents = user.call("agent.list", json!({})).unwrap();
        agents["agents"]
            .as_array()
            .unwrap()
            .iter()
            .find(|agent| agent["title"] == "Docs" || agent["launched_by"] == json!(pilot))
            .map(|agent| agent["id"].as_str().unwrap().to_owned())
            .unwrap_or_default()
    };
    eventually("the led session's first turn", || {
        let id = led();
        !id.is_empty() && shown(&user, &id)["agent"]["state"] == "idle"
    });
    let led = led();

    let sent = mcp.call(
        "session_send",
        json!({"session": led, "text": "retitle yourself, please"}),
    );
    assert!(!sent.error, "{}", sent.text);
    eventually("the title", || !titled(&user, &led).is_empty());

    assert_eq!(
        title_of(&user, &led),
        (json!("Document the Flottille site"), json!("agent")),
        "its pilot wrote it, not the user"
    );
}

#[test]
fn a_first_turn_cut_short_does_not_end_the_first_turn() {
    let user = user();
    project(&user);
    let id = user
        .call(
            "agent.start",
            json!({"project": "app", "message": "cut the first turn"}),
        )
        .unwrap()["agent"]["id"]
        .as_str()
        .unwrap()
        .to_owned();

    // Its process died: it goes on in its next turn, which nobody started.
    eventually("the title", || !titled(&user, &id).is_empty());

    assert_eq!(
        title_of(&user, &id),
        (json!("Move the site to Astro"), json!("agent")),
        "its first title is its own"
    );
}

#[test]
fn a_first_turn_the_user_cancelled_does_not_end_the_first_turn() {
    let user = user();
    project(&user);
    let id = user
        .call(
            "agent.start",
            json!({"project": "app", "message": "hold the first turn"}),
        )
        .unwrap()["agent"]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    eventually("the turn", || {
        shown(&user, &id)["agent"]["state"] == "working"
    });
    user.call("agent.cancel", json!({"agent": id})).unwrap();
    eventually("the turn's end", || {
        shown(&user, &id)["agent"]["state"] == "idle"
    });

    // The user writes again: the agent has still not had its first turn.
    user.call(
        "agent.send",
        json!({"agent": id, "message": "retitle yourself, please"}),
    )
    .unwrap();
    eventually("the title", || !titled(&user, &id).is_empty());

    assert_eq!(
        title_of(&user, &id),
        (json!("Document the Flottille site"), json!("agent"))
    );
}

#[test]
fn the_user_renames_a_session_again_as_often_as_they_like() {
    let user = user();
    project(&user);
    let (id, _) = root(&user, "rework the site");

    let renamed = user
        .call(
            "agent.rename",
            json!({"agent": id, "title": "Site, take two"}),
        )
        .unwrap();
    assert_eq!(renamed["title"], "Site, take two");
    assert_eq!(
        title_of(&user, &id),
        (json!("Site, take two"), json!("user"))
    );
    assert_eq!(
        titled(&user, &id).last().unwrap(),
        &json!({"agent": id, "title": "Site, take two", "by": "user"})
    );
    user.call("agent.rename", json!({"agent": id, "title": "The site"}))
        .unwrap();
    assert_eq!(title_of(&user, &id).0, json!("The site"));
    // An empty title or one on two lines is no title.
    for title in ["  ", "The\nsite"] {
        let (code, _) = user
            .call("agent.rename", json!({"agent": id, "title": title}))
            .unwrap_err();
        assert_eq!(code, "invalid-params");
    }
}

#[test]
fn a_secret_in_a_title_is_masked() {
    let user = user();
    project(&user);
    let (id, mcp) = root(&user, "look around");
    let token = "ghp_abcdefghijklmnopqrstuvwxyz0123456789";

    let answer = mcp.call(
        "session_title",
        json!({"title": format!("Rotate {token} now")}),
    );
    assert!(!answer.error, "{}", answer.text);
    let (title, _) = title_of(&user, &id);
    assert_eq!(title, "Rotate [masked] now");
    assert!(!answer.text.contains(token));

    user.call(
        "agent.rename",
        json!({"agent": id, "title": format!("Token {token}")}),
    )
    .unwrap();
    assert_eq!(title_of(&user, &id).0, "Token [masked]");
    assert!(!shown(&user, &id).to_string().contains(token));
}

#[test]
fn a_child_cannot_be_renamed_by_the_user() {
    let user = User::with_fake_agent();
    user.fake_script(json!({"turns": [
        {"when": "plan it", "do": [{"mcp": {"tool": "agent_launch",
            "arguments": {"title": "planner", "brief": "Plan the work", "kind": "child"}}}]}
    ]}));
    project(&user);
    let (id, _) = root(&user, "plan it");
    eventually("the child", || {
        user.call("agent.list", json!({})).unwrap()["agents"]
            .as_array()
            .unwrap()
            .len()
            == 2
    });
    let child = user.call("agent.list", json!({})).unwrap()["agents"]
        .as_array()
        .unwrap()
        .iter()
        .find(|agent| agent["parent"] == id.as_str())
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let (_, why) = user
        .call("agent.rename", json!({"agent": child, "title": "Other"}))
        .unwrap_err();
    assert!(why.contains("is a helper"), "{why}");
    assert_eq!(title_of(&user, &child).0, "planner");
}

fn json_of(output: Output) -> Value {
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).unwrap()
}

#[test]
fn the_cli_renames_a_session() {
    let user = user();
    project(&user);
    let (id, _) = root(&user, "rework the site");

    let renamed = json_of(user.run(&["agent", "rename", &id, "Site, take two", "--json"]));
    assert_eq!(renamed["title"], "Site, take two");
    let said = user.run(&["agent", "rename", &id, "The site"]);
    assert!(said.status.success());
    assert_eq!(
        String::from_utf8_lossy(&said.stdout).trim(),
        format!("Renamed agent {id}: \"The site\".")
    );
    assert_eq!(title_of(&user, &id), (json!("The site"), json!("user")));
}

/// #2502: the title every client shows follows the first message that says the work, however late
/// it comes, then the user's; the turn that gives it says it, for a client that follows the events.
#[test]
fn a_session_started_with_a_greeting_is_titled_by_the_message_that_says_its_work() {
    let user = user();
    project(&user);
    let (id, _) = root(&user, "Hello");
    let said = |user: &User| shown(user, &id)["agent"]["shown_title"].clone();
    let prompts = |user: &User| -> Vec<Value> {
        shown(user, &id)["events"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|event| event["name"] == "agent.prompted")
            .map(|event| event["data"]["shown_title"].clone())
            .collect()
    };
    assert_eq!(said(&user), "");
    assert_eq!(prompts(&user), [Value::Null]);

    user.call(
        "agent.send",
        json!({"agent": id, "message": "Fix the export of the invoices\nIt fails."}),
    )
    .unwrap();
    eventually("the second turn starts", || prompts(&user).len() == 2);
    assert_eq!(said(&user), "Fix the export of the invoices");
    assert_eq!(prompts(&user)[1], "Fix the export of the invoices");

    // Kept or worked out again, it is the same once the daemon starts again.
    eventually("the turn's end", || {
        shown(&user, &id)["agent"]["state"] == "idle"
    });
    assert!(user.run(&["daemon", "stop"]).status.success());
    user.status();
    assert_eq!(said(&user), "Fix the export of the invoices");

    user.call("agent.rename", json!({"agent": id, "title": "Invoices"}))
        .unwrap();
    assert_eq!(said(&user), "Invoices");
}
