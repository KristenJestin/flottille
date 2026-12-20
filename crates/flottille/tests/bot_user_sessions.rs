//! A bot works on the user's sessions only (#2045, `docs/bots.md`, "Its scope"): the roots the user
//! opened, or a bot launched for them, those the sidebar holds. A session another session
//! launched, its child or a session it leads, belongs to its launcher: `sessions` does not list
//! it, `session_read`, `session_send` and `agent_stop` refuse it, `bot_task` attaches none, and its
//! end wakes no bot. Inside its scope, the scope is the bot's leave: a read of the user's session
//! asks nothing in Auto or Full and is a card in Ask; a message stays judged in the bot's mode.
//! Against the real daemon with the fake ACP agent, a throwaway project and temporary XDG folders.

use crate::common;

use std::time::{Duration, Instant};

use common::User;
use common::mcp::{Answer, Mcp, server_of};
use flottille_core::store::Store;
use serde_json::{Value, json};

fn user() -> User {
    let user = User::with_fake_agent();
    user.fake_script(json!({"turns": [
        {"when": "hello", "do": [{"say": "Hello from the agent."}]}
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

/// A pause long enough for a wake that was going to come to have come.
fn settle() {
    std::thread::sleep(Duration::from_millis(800));
}

fn store(user: &User) -> Store {
    Store::open_read_only(&user.path("state/flottille/flottille.db")).unwrap()
}

fn shown(user: &User, id: &str) -> Value {
    user.call("agent.show", json!({"agent": id})).unwrap()["agent"].clone()
}

fn requests(user: &User) -> Vec<Value> {
    user.call("approval.list", json!({})).unwrap()["requests"]
        .as_array()
        .unwrap()
        .clone()
}

fn passed(answer: &Answer) -> &str {
    assert!(!answer.error, "{}", answer.text);
    assert!(!answer.text.starts_with("Waiting for"), "{}", answer.text);
    &answer.text
}

/// The id of the session titled `title`.
fn titled(user: &User, title: &str) -> String {
    eventually("the session listed", || {
        user.call("agent.list", json!({})).unwrap()["agents"]
            .as_array()
            .unwrap()
            .iter()
            .any(|agent| agent["title"] == title)
    });
    user.call("agent.list", json!({})).unwrap()["agents"]
        .as_array()
        .unwrap()
        .iter()
        .find(|agent| agent["title"] == title)
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_owned()
}

/// A session the user opens in `app`, titled `title`, in Full, its first turn ended: its id and
/// its MCP session.
fn root(user: &User, title: &str) -> (String, Mcp) {
    let opened = user.received_requests("session/new").len();
    let started = user
        .call("agent.run", json!({"project": "app", "message": "hello"}))
        .unwrap();
    let id = started["agent"]["id"].as_str().unwrap().to_owned();
    let (url, authorization) = server_of(user, opened);
    user.call("agent.mode", json!({"agent": id, "mode": "full"}))
        .unwrap();
    eventually("the turn's end", || shown(user, &id)["state"] == "idle");
    user.call("agent.rename", json!({"agent": id, "title": title}))
        .unwrap();
    (id, Mcp::initialize(&url, &authorization))
}

/// A session `lead` launches and leads, titled `title`, its first turn ended: its id.
fn led_by(user: &User, lead: &Mcp, title: &str) -> String {
    let launched = lead.call(
        "agent_launch",
        json!({"kind": "led", "title": title, "brief": "hello"}),
    );
    passed(&launched);
    let id = titled(user, title);
    eventually("the led session's first turn", || {
        shown(user, &id)["state"] == "idle"
    });
    id
}

/// The bot Ada, at home in `app`, in `mode`, once it answered its first message: its id and its
/// MCP session.
fn bot(user: &User, mode: &str) -> (String, Mcp) {
    let made = user
        .call(
            "bot.create",
            json!({"name": "Ada", "look": {"colour": "#3b82f6"}, "home": "app", "mode": mode}),
        )
        .unwrap();
    let id = made["bot"]["id"].as_str().unwrap().to_owned();
    let opened = user.received_requests("session/new").len();
    user.call("bot.send", json!({"bot": id, "message": "hello"}))
        .unwrap();
    let (url, authorization) = server_of(user, opened);
    eventually("the bot's answer", || shown(user, &id)["state"] == "idle");
    (id, Mcp::initialize(&url, &authorization))
}

/// A task of the bot's: its id.
fn task(mcp: &Mcp, title: &str) -> u64 {
    let added = mcp.call("bot_task", json!({"action": "add", "title": title}));
    passed(&added)["Task ".len()..]
        .split_whitespace()
        .next()
        .and_then(|id| id.parse::<u64>().ok())
        .unwrap()
}

/// The wakes delivered to the bot `bot`.
fn wakes(user: &User, bot: &str) -> usize {
    store(user)
        .last_deliveries(bot, 64)
        .unwrap()
        .into_iter()
        .filter(|delivery| delivery.kind != "user")
        .count()
}

/// The user's session "Write the docs", which leads three: its id and theirs.
fn leading_three(user: &User) -> (String, Vec<String>) {
    let (lead, mcp) = root(user, "Write the docs");
    let led = ["Proofs", "Index", "Glossary"]
        .iter()
        .map(|title| led_by(user, &mcp, title))
        .collect();
    (lead, led)
}

#[test]
fn a_session_leading_three_the_bot_lists_one() {
    let user = user();
    let (lead, led) = leading_three(&user);
    let (_, mcp) = bot(&user, "full");

    let listed = mcp.call("sessions", json!({}));

    let text = passed(&listed);
    let lines: Vec<&str> = text.lines().filter(|line| line.starts_with("- ")).collect();
    assert_eq!(lines.len(), 1, "{text}");
    assert!(lines[0].contains(&lead), "{text}");
    for id in &led {
        assert!(!text.contains(id.as_str()), "{text}");
    }
}

#[test]
fn a_led_session_is_refused_by_session_read_session_send_and_agent_stop() {
    let user = user();
    let (_, led) = leading_three(&user);
    let (_, mcp) = bot(&user, "full");
    let led = &led[0];

    for (tool, args) in [
        ("session_read", json!({"session": led})),
        (
            "session_read",
            json!({"project": "app", "session": "Proofs"}),
        ),
        ("session_send", json!({"session": led, "text": "Merge it."})),
        ("agent_stop", json!({"agent_id": led})),
    ] {
        let answer = mcp.call(tool, args);
        assert!(answer.error, "{tool}: {}", answer.text);
        assert!(
            answer.text.contains("another session launched"),
            "{tool}: {}",
            answer.text
        );
    }
    assert!(requests(&user).is_empty(), "{:#?}", requests(&user));
    assert_eq!(shown(&user, led)["state"], "idle");
}

#[test]
fn a_led_session_cannot_be_attached_to_a_bot_task() {
    let user = user();
    let (lead, led) = leading_three(&user);
    let (_, mcp) = bot(&user, "full");
    let task = task(&mcp, "Docs");

    let refused = mcp.call(
        "bot_task",
        json!({"action": "attach", "task": task, "sessions": [led[0]]}),
    );
    assert!(refused.error, "{}", refused.text);

    let attached = mcp.call(
        "bot_task",
        json!({"action": "attach", "task": task, "sessions": [lead]}),
    );
    passed(&attached);
}

#[test]
fn a_led_session_s_end_does_not_wake_the_bot() {
    let user = user();
    let (_, led) = leading_three(&user);
    let (bot, _) = bot(&user, "full");
    let before = wakes(&user, &bot);

    user.call("agent.stop", json!({"agent": led[0]})).unwrap();
    eventually("the led session's end", || {
        shown(&user, &led[0])["state"] == "ended"
    });
    settle();

    assert_eq!(wakes(&user, &bot), before);
}

#[test]
fn a_session_a_bot_launched_is_listed() {
    let user = user();
    let (_, mcp) = bot(&user, "full");
    let task = task(&mcp, "Login");
    let launched = mcp.call(
        "agent_launch",
        json!({"kind": "led", "title": "Login", "brief": "hello", "task": task}),
    );
    passed(&launched);
    let session = titled(&user, "Login");
    eventually("its first turn", || {
        shown(&user, &session)["state"] == "idle"
    });

    let listed = mcp.call("sessions", json!({}));
    assert!(passed(&listed).contains(&session), "{}", listed.text);
    let read = mcp.call("session_read", json!({"session": session}));
    passed(&read);
}

#[test]
fn a_bots_session_read_in_auto_asks_nothing() {
    let user = user();
    let (session, _) = root(&user, "Rework the login");
    // No judge chosen: Auto would ask as Ask does, were the read judged.
    let (_, mcp) = bot(&user, "auto");

    let read = mcp.call("session_read", json!({"session": session, "last": 6}));

    assert!(
        passed(&read).contains("Hello from the agent."),
        "{}",
        read.text
    );
    assert!(requests(&user).is_empty(), "{:#?}", requests(&user));
}

#[test]
fn a_bots_session_send_in_auto_is_still_judged() {
    let user = user();
    let (session, _) = root(&user, "Rework the login");
    // No judge chosen: Auto asks as Ask does.
    let (_, mcp) = bot(&user, "auto");

    let sent = mcp.call(
        "session_send",
        json!({"session": session, "text": "Merge it once green."}),
    );

    assert!(
        sent.text.starts_with("Waiting for the user's approval"),
        "{}",
        sent.text
    );
    let requests = requests(&user);
    assert_eq!(requests.len(), 1, "{requests:#?}");
    assert_eq!(requests[0]["tool"], "session_send");
    assert_eq!(requests[0]["class"], "judge", "{:#?}", requests[0]);
}

#[test]
fn a_bots_session_read_in_ask_is_a_card() {
    let user = user();
    let (session, _) = root(&user, "Rework the login");
    let (_, mcp) = bot(&user, "ask");

    let read = mcp.call("session_read", json!({"session": session}));

    assert!(
        read.text.starts_with("Waiting for the user's approval"),
        "{}",
        read.text
    );
    let requests = requests(&user);
    assert_eq!(requests.len(), 1, "{requests:#?}");
    assert_eq!(requests[0]["tool"], "session_read");
}

#[test]
fn a_session_s_read_of_another_in_auto_is_still_judged() {
    let user = user();
    let (other, _) = root(&user, "Rework the login");
    let (reader, mcp) = root(&user, "Write the docs");
    user.call("agent.mode", json!({"agent": reader, "mode": "auto"}))
        .unwrap();

    let read = mcp.call("session_read", json!({"session": other}));

    // No judge chosen: Auto asks as Ask does.
    assert!(
        read.text.starts_with("Waiting for the user's approval"),
        "{}",
        read.text
    );
    assert_eq!(requests(&user).len(), 1, "{:#?}", requests(&user));
}
