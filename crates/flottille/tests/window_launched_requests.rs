//! A session an agent launched, opened inside its launcher's page (#1537), and what it asks of
//! the user (#1696): its requests are shown on its page and in its launcher's "Waiting for you",
//! answered from there, and the user writes to it as on a led session's own page. On GPUI's test
//! platform in front of a real daemon whose agents are the fake ACP agent. No window opens on a
//! screen.

use crate::common;

use std::sync::Arc;
use std::time::{Duration, Instant};

use common::User;
use flottille_window::Shell;
use flottille_window::conversation::Block;
use flottille_window::link::Connect;
use flottille_window::state::AgentState;
use flottille_window::tree::session_id;
use gpui_design_system::omarchy::Environment;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{ElementId, Entity, TestAppContext, VisualTestContext, px, size};
use serde_json::{Value, json};

fn eventually(what: &str, check: impl Fn() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(20);
    while !check() {
        assert!(Instant::now() < deadline, "{what} never happened");
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn agents(user: &User) -> Vec<Value> {
    user.call("agent.list", json!({})).unwrap()["agents"]
        .as_array()
        .unwrap()
        .clone()
}

fn requests(user: &User) -> Vec<Value> {
    user.call("approval.list", json!({})).unwrap()["requests"]
        .as_array()
        .unwrap()
        .clone()
}

const DOCS: &str = "begin the docs session";

/// A user whose pilot launches the session `Docs`, which asks to read `.env` (a call held for
/// the user) and ends its turn; a message about a glossary is answered.
fn user() -> User {
    let user = User::with_fake_agent().with_env("FLOTTILLE_TEST_CLOCK", "1");
    user.fake_script(json!({"turns": [
        {"when": DOCS, "do": [{"mcp": {"tool": "agent_launch",
            "arguments": {"title": "Docs", "brief": "Write the docs", "kind": "led"}}}]},
        {"when": "Write the docs", "do": [
            {"mcp": {"tool": "fs_read", "arguments": {"path": ".env"}}},
            {"say": "I asked to read it."}]},
        {"when": "add a glossary", "do": [{"say": "Glossary added."}]}
    ]}));
    std::fs::write(user.path("os-release"), "NAME=Test\nID=test\n").unwrap();
    let folder = user.path("work/atlas");
    user.git_init(&folder);
    std::fs::write(folder.join("README.md"), "atlas\n").unwrap();
    user.git(&folder, &["add", "README.md"]);
    user.git(&folder, &["commit", "--quiet", "-m", "start"]);
    user.call("project.add", json!({"folder": folder, "name": "atlas"}))
        .unwrap();
    user
}

/// The pilot, the session it launched, and the number of that session's held call.
fn launched(user: &User) -> (String, String, u64) {
    let lead = user
        .call("agent.start", json!({"project": "atlas", "message": DOCS}))
        .unwrap()["agent"]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    eventually("the launch is held", || !requests(user).is_empty());
    let launch = requests(user)[0]["number"].as_u64().unwrap();
    user.call("approval.approve", json!({"number": launch}))
        .unwrap();
    eventually("the launched session exists", || {
        agents(user).iter().any(|a| a["led_by"] == lead.as_str())
    });
    let led = agents(user)
        .into_iter()
        .find(|a| a["led_by"] == lead.as_str())
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_owned();
    eventually("its call is held for the user", || {
        requests(user)
            .iter()
            .any(|r| r["agent"] == led.as_str() && r["tool"] == "fs_read")
    });
    let number = requests(user)
        .iter()
        .find(|r| r["agent"] == led.as_str())
        .unwrap()["number"]
        .as_u64()
        .unwrap();
    (lead, led, number)
}

fn window<'a>(
    user: &User,
    cx: &'a mut TestAppContext,
) -> (Entity<Shell>, &'a mut VisualTestContext) {
    let env = Environment {
        os_release: user.path("os-release"),
        state_home: user.path("state"),
    };
    cx.update(|cx| flottille_window::init_with(env, cx));
    let connect: Connect = Arc::new(user.connector());
    let (shell, cx) = cx.add_window_view(|window, cx| Shell::new_polled(connect, window, cx));
    cx.simulate_resize(size(px(1280.), px(800.)));
    (shell, cx)
}

fn until(
    shell: &Entity<Shell>,
    cx: &mut VisualTestContext,
    what: &str,
    check: impl Fn(&mut VisualTestContext) -> bool,
) {
    let deadline = Instant::now() + Duration::from_secs(25);
    loop {
        shell.update_in(cx, |shell, window, cx| shell.poll(window, cx));
        // What folds away gives its room back: the stack over the field, to the conversation.
        cx.executor().advance_clock(Duration::from_millis(16));
        cx.run_until_parked();
        cx.update(|window, cx| window.simulate_next_frame(cx));
        cx.run_until_parked();
        if check(cx) {
            return;
        }
        assert!(Instant::now() < deadline, "{what} never happened");
        std::thread::sleep(Duration::from_millis(25));
    }
}

fn present(cx: &mut VisualTestContext, id: impl Into<ElementId>) -> bool {
    let id = id.into();
    cx.update(|window, _| window.try_find(id).is_some())
}

fn label(cx: &mut VisualTestContext, id: impl Into<ElementId>) -> Option<String> {
    let id = id.into();
    cx.update(|window, _| {
        window
            .try_find(id)
            .and_then(|found| found.label().map(str::to_owned))
    })
}

fn settle(cx: &mut VisualTestContext) {
    for _ in 0..30 {
        cx.executor().advance_clock(Duration::from_millis(16));
        cx.run_until_parked();
        cx.update(|window, cx| window.simulate_next_frame(cx));
    }
    cx.run_until_parked();
}

/// The page in front, and the agent it shows.
fn showing(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> Option<(String, String)> {
    shell.read_with(cx, |s, cx| {
        s.main().read(cx).session_page().map(|page| {
            let page = page.read(cx);
            (page.id().to_owned(), page.shown().to_owned())
        })
    })
}

/// The pilot's page, opened from its row.
fn open(shell: &Entity<Shell>, lead: &str, cx: &mut VisualTestContext) {
    until(shell, cx, "the pilot's row", |cx| {
        present(cx, session_id(lead))
    });
    cx.update(|window, cx| window.click(session_id(lead), cx));
    until(shell, cx, "its page", |cx| {
        showing(shell, cx).is_some_and(|(page, _)| page == lead)
    });
}

/// The launched session, opened from its row among its launcher's Agents.
fn open_launched(shell: &Entity<Shell>, lead: &str, led: &str, cx: &mut VisualTestContext) {
    let row = ElementId::Name(format!("rail-row-{led}").into());
    until(shell, cx, "the launched session among its Agents", |cx| {
        present(cx, row.clone())
    });
    settle(cx);
    cx.update(|window, cx| window.click(row.clone(), cx));
    until(shell, cx, "its conversation in its launcher's page", |cx| {
        showing(shell, cx) == Some((lead.to_owned(), led.to_owned()))
    });
}

/// The blocks of the conversation shown.
fn blocks(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> Vec<Block> {
    shell.read_with(cx, |s, cx| {
        s.main().read(cx).session_page().map_or(Vec::new(), |page| {
            page.read(cx).conversation().read(cx).blocks().to_vec()
        })
    })
}

/// Whether the request `number` still waits for the user.
fn waits(user: &User, number: u64) -> bool {
    requests(user).iter().any(|r| r["number"] == number)
}

#[gpui_kit::test]
fn a_launched_session_s_request_is_answered_on_its_page(cx: &mut TestAppContext) {
    let user = user();
    let (lead, led, number) = launched(&user);
    let (shell, cx) = window(&user, cx);
    open(&shell, &lead, cx);
    open_launched(&shell, &lead, &led, cx);

    // Its conversation holds the request's line, its card waits in the rail with its actions.
    until(&shell, cx, "the request's line in its conversation", |cx| {
        blocks(&shell, cx).contains(&Block::Approval { number })
            && present(cx, format!("approval-line-{number}"))
    });
    until(&shell, cx, "its card with Allow", |cx| {
        present(cx, format!("allow-{number}"))
    });
    settle(cx);
    cx.update(|window, cx| window.click(format!("allow-{number}"), cx));
    eventually("the request is answered", || !waits(&user, number));
    until(&shell, cx, "its line says the outcome", |cx| {
        label(cx, format!("approval-record-{number}")).is_some_and(|said| !said.is_empty())
    });
}

#[gpui_kit::test]
fn a_launched_session_s_request_is_waiting_for_you_in_its_launcher_s_rail(cx: &mut TestAppContext) {
    let user = user();
    let (lead, _led, number) = launched(&user);
    let (shell, cx) = window(&user, cx);
    // The launcher's row in the sidebar says it needs the user.
    until(&shell, cx, "the pilot's row needs you", |cx| {
        shell.read_with(cx, |s, cx| {
            s.session(&lead).and_then(|row| row.read(cx).mark())
        }) == Some(AgentState::NeedsYou)
    });
    open(&shell, &lead, cx);

    // Its own conversation shown, the card waits in its rail, named with the launched session.
    until(&shell, cx, "the card in the launcher's rail", |cx| {
        present(cx, format!("allow-{number}"))
    });
    settle(cx);
    assert_eq!(showing(&shell, cx), Some((lead.clone(), lead.clone())));
    cx.update(|window, cx| window.click(format!("approval-details-{number}"), cx));
    until(&shell, cx, "its details", |cx| {
        present(cx, format!("approval-source-{number}"))
    });
    assert_eq!(
        label(cx, format!("approval-source-{number}")).as_deref(),
        Some(format!("asked by Docs · #{number}").as_str())
    );
    // The pilot's own conversation does not take the line of a request of another session.
    assert!(!blocks(&shell, cx).contains(&Block::Approval { number }));
}

#[gpui_kit::test]
fn the_user_writes_to_a_launched_session_from_its_page(cx: &mut TestAppContext) {
    let user = user();
    let (lead, led, _number) = launched(&user);
    eventually("its turn ended", || {
        agents(&user)
            .iter()
            .any(|a| a["id"] == led.as_str() && a["state"] == "idle")
    });
    let (shell, cx) = window(&user, cx);
    open(&shell, &lead, cx);
    open_launched(&shell, &lead, &led, cx);
    until(&shell, cx, "a composer for it", |cx| {
        present(cx, "reply-field")
    });
    settle(cx);
    // The note of a led session's page says where the messages go; Stop and Back stay.
    assert_eq!(
        label(cx, "session-led-note").as_deref(),
        Some(flottille_window::session::LED_NOTE)
    );
    assert!(present(cx, flottille_window::session::STOP_SHOWN));
    assert!(present(cx, "back-to-root"));

    cx.update(|window, cx| window.click("reply-field", cx));
    cx.simulate_input("add a glossary");
    cx.update(|window, cx| window.click("reply-send", cx));
    eventually("the launched session read the message", || {
        user.received_requests("session/prompt")
            .iter()
            .any(|prompt| prompt.to_string().contains("add a glossary"))
    });
    let pilot_prompts = user
        .received_requests("session/prompt")
        .iter()
        .filter(|prompt| prompt.to_string().contains("add a glossary"))
        .count();
    assert_eq!(pilot_prompts, 1, "one session read it");
    let read = user
        .call("agent.read", json!({"agent": led}))
        .unwrap()
        .to_string();
    assert!(read.contains("add a glossary"), "{read}");
}

const ELSEWHERE: &str = "begin the docs session in beta";

/// A user with two projects, `atlas` and `beta`, whose pilot in `atlas` launches the session
/// `Docs` in `beta`, which asks to read `.env` (a call held for the user).
fn user_in_two_projects() -> User {
    let user = user();
    user.fake_script(json!({"turns": [
        {"when": ELSEWHERE, "do": [{"mcp": {"tool": "agent_launch",
            "arguments": {"title": "Docs", "brief": "Write the docs", "kind": "led",
                "project": "beta"}}}]},
        {"when": "Write the docs", "do": [
            {"mcp": {"tool": "fs_read", "arguments": {"path": ".env"}}},
            {"say": "I asked to read it."}]}
    ]}));
    let folder = user.path("work/beta");
    user.git_init(&folder);
    std::fs::write(folder.join("README.md"), "beta\n").unwrap();
    user.git(&folder, &["add", "README.md"]);
    user.git(&folder, &["commit", "--quiet", "-m", "start"]);
    user.call("project.add", json!({"folder": folder, "name": "beta"}))
        .unwrap();
    user
}

/// The pilot in `atlas`, the session it leads in `beta`, and the number of that session's held
/// call.
fn launched_elsewhere(user: &User) -> (String, String, u64) {
    let lead = user
        .call(
            "agent.start",
            json!({"project": "atlas", "message": ELSEWHERE}),
        )
        .unwrap()["agent"]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    eventually("the launch is held", || !requests(user).is_empty());
    let launch = requests(user)[0]["number"].as_u64().unwrap();
    user.call("approval.approve", json!({"number": launch}))
        .unwrap();
    eventually("the session led in beta exists", || {
        agents(user)
            .iter()
            .any(|a| a["led_by"] == lead.as_str() && a["project"] == "beta")
    });
    let led = agents(user)
        .into_iter()
        .find(|a| a["led_by"] == lead.as_str())
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_owned();
    eventually("its call is held for the user", || {
        requests(user)
            .iter()
            .any(|r| r["agent"] == led.as_str() && r["tool"] == "fs_read")
    });
    let number = requests(user)
        .iter()
        .find(|r| r["agent"] == led.as_str())
        .unwrap()["number"]
        .as_u64()
        .unwrap();
    (lead, led, number)
}

#[gpui_kit::test]
fn an_approval_held_by_a_led_session_of_another_project_is_shown_and_answerable(
    cx: &mut TestAppContext,
) {
    let user = user_in_two_projects();
    let (lead, led, number) = launched_elsewhere(&user);
    let (shell, cx) = window(&user, cx);
    // The pilot's row says it needs the user.
    until(&shell, cx, "the pilot's row needs you", |cx| {
        shell.read_with(cx, |s, cx| {
            s.session(&lead).and_then(|row| row.read(cx).mark())
        }) == Some(AgentState::NeedsYou)
    });
    open(&shell, &lead, cx);

    // The card waits above the pilot's field, named with the led session.
    until(&shell, cx, "the card above the pilot's field", |cx| {
        present(cx, format!("allow-{number}"))
    });
    settle(cx);
    cx.update(|window, cx| window.click(format!("approval-details-{number}"), cx));
    until(&shell, cx, "its details", |cx| {
        present(cx, format!("approval-source-{number}"))
    });
    assert_eq!(
        label(cx, format!("approval-source-{number}")).as_deref(),
        Some(format!("asked by Docs · #{number}").as_str())
    );

    // On the led session's own page, its line and its card; Allow answers it.
    open_launched(&shell, &lead, &led, cx);
    until(&shell, cx, "the request's line in its conversation", |cx| {
        blocks(&shell, cx).contains(&Block::Approval { number })
            && present(cx, format!("approval-line-{number}"))
    });
    until(&shell, cx, "its card with Allow", |cx| {
        present(cx, format!("allow-{number}"))
    });
    settle(cx);
    cx.update(|window, cx| window.click(format!("allow-{number}"), cx));
    eventually("the request is answered", || !waits(&user, number));
    until(&shell, cx, "its line says the outcome", |cx| {
        label(cx, format!("approval-record-{number}")).is_some_and(|said| !said.is_empty())
    });
}
