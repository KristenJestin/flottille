//! A session led by the agent that started it (#521) in the window, on GPUI's test platform in
//! front of a real daemon whose agents are the fake ACP agent: it has no row of the sidebar, its
//! pilot's Agents panel holding it (#1537), and the user detaches it from its pilot from its page's
//! menu. No window opens on a screen.

use crate::common;

use std::cell::Cell;
use std::sync::Arc;
use std::time::{Duration, Instant};

use common::User;
use flottille_window::Shell;
use flottille_window::conversation::Block;
use flottille_window::link::Connect;
use flottille_window::session::SessionPage;
use flottille_window::tree::{
    session_end_id, session_id, session_menu_id, session_summary_id, session_waits_id,
};
use gpui_design_system::omarchy::Environment;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{Entity, TestAppContext, VisualTestContext, px, size};
use serde_json::json;

fn user() -> User {
    let user = User::with_fake_agent();
    user.fake_script(json!({"turns": [
        {"when": "begin the docs session", "do": [{"mcp": {"tool": "agent_launch",
            "arguments": {"title": "Docs", "brief": "Write the docs", "kind": "led"}}}]}
    ]}));
    std::fs::write(user.path("os-release"), "NAME=Test\nID=test\n").unwrap();
    user
}

fn eventually(what: &str, check: impl Fn() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(20);
    while !check() {
        assert!(Instant::now() < deadline, "{what} never happened");
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn project(user: &User) {
    let folder = user.path("work/atlas");
    user.git_init(&folder);
    std::fs::write(folder.join("README.md"), "atlas\n").unwrap();
    std::fs::write(folder.join(".gitignore"), ".env\n").unwrap();
    std::fs::write(folder.join(".env"), "TOKEN=made-up-made-up\n").unwrap();
    user.git(&folder, &["add", "README.md", ".gitignore"]);
    user.git(&folder, &["commit", "--quiet", "-m", "start"]);
    let remote = user.path("remotes/atlas.git");
    user.git(
        &user.path(""),
        &["init", "--quiet", "--bare", remote.to_str().unwrap()],
    );
    user.git(
        &folder,
        &["remote", "add", "origin", remote.to_str().unwrap()],
    );
    user.git(&folder, &["push", "--quiet", "origin", "main"]);
    user.call("project.add", json!({"folder": folder, "name": "atlas"}))
        .unwrap();
}

fn agents(user: &User) -> Vec<serde_json::Value> {
    user.call("agent.list", json!({})).unwrap()["agents"]
        .as_array()
        .unwrap()
        .clone()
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
        common::unfold_pilots(shell, cx);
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

fn label(cx: &mut VisualTestContext, id: gpui_kit::ElementId) -> Option<String> {
    cx.update(|window, _| {
        window
            .try_find(id)
            .and_then(|found| found.label().map(str::to_owned))
    })
}

/// The lead the user started and the session it leads: their ids.
fn lead_and_led(user: &User) -> (String, String) {
    project(user);
    started_led(user)
}

/// The lead the user started in `atlas` and the session it leads, which the user allowed.
fn started_led(user: &User) -> (String, String) {
    let lead = user
        .call(
            "agent.start",
            json!({"project": "atlas", "message": "begin the docs session"}),
        )
        .unwrap()["agent"]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    // The launch comes to the user; the session starts once they allow it.
    eventually("the launch is held", || {
        !user.call("approval.list", json!({})).unwrap()["requests"]
            .as_array()
            .unwrap()
            .is_empty()
    });
    let number = user.call("approval.list", json!({})).unwrap()["requests"][0]["number"]
        .as_u64()
        .unwrap();
    user.call("approval.approve", json!({"number": number}))
        .unwrap();
    eventually("the session exists", || agents(user).len() == 2);
    let launched = agents(user)
        .into_iter()
        .find(|agent| agent["led_by"] == lead.as_str())
        .expect("a session led by the lead")["id"]
        .as_str()
        .unwrap()
        .to_owned();
    (lead, launched)
}

/// The ids of the rows of the project's level, in the order drawn.
fn listed(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> Vec<String> {
    shell.read_with(cx, |s, cx| {
        s.project("atlas")
            .map(|node| {
                node.read(cx)
                    .sessions(cx)
                    .iter()
                    .map(|row| row.read(cx).id().to_owned())
                    .collect()
            })
            .unwrap_or_default()
    })
}

fn led_by(shell: &Entity<Shell>, id: &str, cx: &mut VisualTestContext) -> Option<String> {
    shell.read_with(cx, |s, cx| {
        s.session(id)
            .and_then(|row| row.read(cx).led_by().map(str::to_owned))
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

#[gpui_kit::test]
fn the_window_offers_detach_and_moves_the_session_under_its_workspace(cx: &mut TestAppContext) {
    let user = user();
    let (lead, led) = lead_and_led(&user);
    let (shell, cx) = window(&user, cx);
    until(&shell, cx, "the led session known", |cx| {
        common::known(&shell, &led, cx)
    });
    assert!(!listed(&shell, cx).contains(&led), "no row of the sidebar");
    // Its page says who leads it, and that the user's messages go straight to it.
    common::open_here(&shell, &led, cx);
    until(&shell, cx, "the page says who leads it", |cx| {
        label(cx, "session-led-by".into()).as_deref() == Some("led by begin the docs session")
    });
    let note = label(cx, "session-led-note".into()).expect("the note");
    assert!(note.contains("straight to this session"), "{note}");

    until(&shell, cx, "its rail's menu", |cx| {
        label(cx, "rail-agent-menu".into()).is_some()
    });
    settle(cx);
    cx.update(|window, cx| window.click("rail-agent-menu", cx));
    settle(cx);
    cx.update(|window, cx| window.click("rail-agent-detach", cx));

    // The user's now: among the project's sessions, a row of its own, led by no one.
    until(&shell, cx, "the session detached, in the sidebar", |cx| {
        listed(&shell, cx).contains(&led) && led_by(&shell, &led, cx).is_none()
    });
    let shown = user.call("agent.show", json!({"agent": led})).unwrap();
    assert_eq!(shown["agent"]["detached_from"], lead.as_str());
    let rows = listed(&shell, cx);
    assert!(rows.contains(&led) && rows.contains(&lead), "{rows:?}");
    until(&shell, cx, "a toast says it was detached", |cx| {
        shell.read_with(cx, |s, cx| {
            s.toasts()
                .read(cx)
                .toasts()
                .any(|toast| toast.title() == "Detached from begin the docs session")
        })
    });
    assert_eq!(
        shell.read_with(cx, |s, cx| s
            .toasts()
            .read(cx)
            .toasts()
            .map(|toast| toast.title().to_owned())
            .collect::<Vec<_>>()),
        ["Detached from begin the docs session"]
    );
    // The line that said who led it folds away, the note with it.
    settle(cx);
    until(&shell, cx, "the led line gone", |cx| {
        label(cx, "session-led-by".into()).is_none()
            && label(cx, "session-led-note".into()).is_none()
    });
}

fn mark_of(
    shell: &Entity<Shell>,
    id: &str,
    cx: &mut VisualTestContext,
) -> Option<flottille_window::state::AgentState> {
    shell.read_with(cx, |s, cx| {
        s.session(id).and_then(|row| row.read(cx).mark())
    })
}

#[gpui_kit::test]
fn a_launcher_s_row_spins_while_the_session_it_launched_runs(cx: &mut TestAppContext) {
    let user = User::with_fake_agent();
    user.fake_script(json!({"turns": [
        {"when": "begin the docs session", "do": [{"mcp": {"tool": "agent_launch",
            "arguments": {"title": "Docs", "brief": "Write the docs", "kind": "led"}}}]},
        {"when": "Write the docs", "do": [{"hang": true}]}
    ]}));
    std::fs::write(user.path("os-release"), "NAME=Test\nID=test\n").unwrap();
    let (lead, led) = lead_and_led(&user);
    let (shell, cx) = window(&user, cx);
    // The pilot waits for it, and its row carries the most urgent mark of its tree: it spins for
    // the session it launched, which has no row of its own (#1537).
    until(&shell, cx, "the launcher's row spins", |cx| {
        mark_of(&shell, &lead, cx) == Some(flottille_window::state::AgentState::Running)
    });
    settle(cx);
    assert_eq!(listed(&shell, cx), std::slice::from_ref(&lead));
    assert!(label(cx, session_id(&led)).is_none(), "no row of its own");
    assert_eq!(
        user.call("agent.show", json!({"agent": lead})).unwrap()["agent"]["state"],
        "idle",
        "the pilot itself is at rest"
    );
}

#[gpui_kit::test]
fn a_pilot_that_waits_for_its_led_session_sums_it_up_on_its_row(cx: &mut TestAppContext) {
    let user = User::with_fake_agent();
    user.fake_script(json!({"turns": [
        {"when": "begin the docs session", "do": [{"mcp": {"tool": "agent_launch",
            "arguments": {"title": "Docs", "brief": "Write the docs", "kind": "led"}}}]},
        {"when": "Write the docs", "do": [{"hang": true}]}
    ]}));
    std::fs::write(user.path("os-release"), "NAME=Test\nID=test\n").unwrap();
    let (lead, _led) = lead_and_led(&user);
    let (shell, cx) = window(&user, cx);
    // Its summary takes the place of what it waits for (#1452), which its tooltip still says.
    until(&shell, cx, "the pilot sums up what it leads", |cx| {
        label(cx, session_summary_id(&lead)).as_deref() == Some("leads 1")
    });
    settle(cx);
    assert_eq!(label(cx, session_waits_id(&lead)), None);
}

#[gpui_kit::test]
fn a_pilot_s_summary_stays_inside_its_row_at_one_line_high(cx: &mut TestAppContext) {
    let title = "Documentation of the authentication and authorisation subsystem internals";
    let user = User::with_fake_agent();
    user.fake_script(json!({"turns": [
        {"when": "begin the docs session", "do": [{"mcp": {"tool": "agent_launch",
            "arguments": {"title": title, "brief": "Write the docs", "kind": "led"}}}]},
        {"when": "Write the docs", "do": [{"hang": true}]}
    ]}));
    std::fs::write(user.path("os-release"), "NAME=Test\nID=test\n").unwrap();
    let (lead, _) = lead_and_led(&user);
    let lone = lone(&user);
    let (shell, cx) = window(&user, cx);
    until(&shell, cx, "the pilot's summary", |cx| {
        label(cx, session_summary_id(&lead)).is_some()
    });
    until(&shell, cx, "the lone session's row", |cx| {
        label(cx, session_id(&lone)).is_some()
    });
    settle(cx);

    let bounds = |id: gpui_kit::ElementId, cx: &mut VisualTestContext| {
        cx.update(|window, _| window.find(id).bounds())
    };
    let (row, summary) = (
        bounds(session_id(&lead), cx),
        bounds(session_summary_id(&lead), cx),
    );
    assert!(
        summary.right() <= row.right() && summary.bottom() <= row.bottom(),
        "inside the row: {summary:?} in {row:?}"
    );
    assert!(summary.size.height <= px(17.), "one line high: {summary:?}");
    // The row is as high as one that sums up nothing.
    assert_eq!(
        row.size.height,
        bounds(session_id(&lone), cx).size.height,
        "the second line keeps its height"
    );
}

/// A session of the user's own in `atlas`, which leads no one: its id.
fn lone(user: &User) -> String {
    user.call(
        "agent.start",
        json!({"project": "atlas", "message": "a session of its own"}),
    )
    .unwrap()["agent"]["id"]
        .as_str()
        .unwrap()
        .to_owned()
}

/// The project `web` beside `atlas`, one repository with no remote.
fn web(user: &User) {
    let folder = user.path("work/web");
    user.git_init(&folder);
    std::fs::write(folder.join("README.md"), "web\n").unwrap();
    user.git(&folder, &["add", "README.md"]);
    user.git(&folder, &["commit", "--quiet", "-m", "start"]);
    user.call("project.add", json!({"folder": folder, "name": "web"}))
        .unwrap();
}

/// A user whose lead in `atlas` leads the session `title` in `web`: its row has no summary, as
/// what it leads is among another project's rows, and it says what it waits for.
fn leading_in_web(title: &str) -> User {
    let user = User::with_fake_agent();
    user.fake_script(json!({"turns": [
        {"when": "begin the docs session", "do": [{"mcp": {"tool": "agent_launch",
            "arguments": {"title": title, "brief": "Write the docs", "kind": "led",
                "project": "web"}}}]},
        {"when": "Write the docs", "do": [{"hang": true}]}
    ]}));
    std::fs::write(user.path("os-release"), "NAME=Test\nID=test\n").unwrap();
    project(&user);
    web(&user);
    user
}

#[gpui_kit::test]
fn a_long_wait_stays_inside_its_row_at_one_line_high(cx: &mut TestAppContext) {
    let title = "Documentation of the authentication and authorisation subsystem internals";
    let user = leading_in_web(title);
    let (lead, _) = started_led(&user);
    let lone = lone(&user);
    let (shell, cx) = window(&user, cx);
    until(&shell, cx, "the pilot says what it waits for", |cx| {
        label(cx, session_waits_id(&lead)).is_some()
    });
    until(&shell, cx, "the lone session's row", |cx| {
        label(cx, session_id(&lone)).is_some()
    });
    settle(cx);

    let bounds = |id: gpui_kit::ElementId, cx: &mut VisualTestContext| {
        cx.update(|window, _| window.find(id).bounds())
    };
    let (row, waits) = (
        bounds(session_id(&lead), cx),
        bounds(session_waits_id(&lead), cx),
    );
    assert_eq!(
        label(cx, session_waits_id(&lead)),
        Some(format!("waits for {title}")),
        "the whole words are there, the row cuts them"
    );
    assert_eq!(label(cx, session_summary_id(&lead)), None);
    assert!(
        waits.right() <= row.right() && waits.bottom() <= row.bottom(),
        "inside the row: {waits:?} in {row:?}"
    );
    assert!(waits.size.height <= px(17.), "one line high: {waits:?}");
    // The row is as high as one that waits for nothing.
    assert_eq!(
        row.size.height,
        bounds(session_id(&lone), cx).size.height,
        "the second line keeps its height"
    );
}

#[gpui_kit::test]
fn a_pilot_s_row_follows_the_led_session_when_it_is_renamed_and_the_words_fade(
    cx: &mut TestAppContext,
) {
    let user = leading_in_web("Docs");
    let (lead, led) = started_led(&user);
    let (shell, cx) = window(&user, cx);
    let says = |cx: &mut VisualTestContext| label(cx, session_waits_id(&lead));
    until(&shell, cx, "the pilot says what it waits for", |cx| {
        says(cx).as_deref() == Some("waits for Docs")
    });
    settle(cx);
    assert_eq!(
        cx.update(|window, cx| window.simulate_next_frame(cx)),
        0,
        "nothing asks for a frame while the words rest"
    );

    user.call("agent.rename", json!({"agent": led, "title": "Handbook"}))
        .unwrap();
    until(&shell, cx, "the row follows the new title", |cx| {
        says(cx).as_deref() == Some("waits for Handbook")
    });
    // The words do not swap at once: they fade back in over a few frames, then rest.
    let mut frames = 0;
    for _ in 0..60 {
        cx.executor().advance_clock(Duration::from_millis(16));
        cx.run_until_parked();
        if cx.update(|window, cx| window.simulate_next_frame(cx)) == 0 {
            break;
        }
        frames += 1;
    }
    assert!(frames >= 4, "the words fade over HOVER, {frames} frames");
}

#[gpui_kit::test]
fn a_long_summary_stays_inside_its_row_at_one_line_high(cx: &mut TestAppContext) {
    // The pilot works in a workspace of a long name: its place and its summary share the line.
    let name = "documentation-of-the-authentication-and-authorisation-subsystem";
    let user = User::with_fake_agent();
    user.fake_script(json!({"turns": [
        {"when": "begin the docs session", "do": [{"mcp": {"tool": "agent_launch",
            "arguments": {"title": "Docs", "brief": "Write the docs", "kind": "led"}}}]},
        {"when": "Write the docs", "do": [{"hang": true}]}
    ]}));
    std::fs::write(user.path("os-release"), "NAME=Test\nID=test\n").unwrap();
    project(&user);
    user.call(
        "workspace.create",
        json!({"project": "atlas", "name": name, "offline": true}),
    )
    .unwrap();
    let lead = user
        .call(
            "agent.start",
            json!({"project": "atlas", "workspace": name, "message": "begin the docs session"}),
        )
        .unwrap()["agent"]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    eventually("the launch is held", || {
        !user.call("approval.list", json!({})).unwrap()["requests"]
            .as_array()
            .unwrap()
            .is_empty()
    });
    let number = user.call("approval.list", json!({})).unwrap()["requests"][0]["number"]
        .as_u64()
        .unwrap();
    user.call("approval.approve", json!({"number": number}))
        .unwrap();
    let (shell, cx) = window(&user, cx);
    until(&shell, cx, "the pilot's summary", |cx| {
        label(cx, session_summary_id(&lead)).as_deref() == Some("leads 1")
    });
    settle(cx);

    let bounds = |id: gpui_kit::ElementId, cx: &mut VisualTestContext| {
        cx.update(|window, _| window.find(id).bounds())
    };
    let (row, summary) = (
        bounds(session_id(&lead), cx),
        bounds(session_summary_id(&lead), cx),
    );
    assert!(
        summary.right() <= row.right() && summary.bottom() <= row.bottom(),
        "inside the row: {summary:?} in {row:?}"
    );
    assert!(summary.size.height <= px(17.), "one line high: {summary:?}");
}

const QUESTION: &str = "Cover the logout too?";

/// A lead that starts a led session, which asks its lead a question and goes on.
fn asking() -> User {
    let user = User::with_fake_agent();
    user.fake_script(json!({"turns": [
        {"when": "begin the docs session", "do": [{"mcp": {"tool": "agent_launch",
            "arguments": {"title": "Docs", "brief": "Write the docs", "kind": "led"}}}]},
        {"when": "Write the docs", "do": [
            {"mcp": {"tool": "ask", "arguments": {"question": QUESTION}}},
            {"say": "Asked."}]}
    ]}));
    std::fs::write(user.path("os-release"), "NAME=Test\nID=test\n").unwrap();
    user
}

/// The page of the led session, opened as a link of the window opens it.
fn open_led(shell: &Entity<Shell>, led: &str, cx: &mut VisualTestContext) -> Entity<SessionPage> {
    until(shell, cx, "the led session known", |cx| {
        common::known(shell, led, cx)
    });
    common::open_here(shell, led, cx);
    until(shell, cx, "the led session's page", |cx| {
        shell
            .read_with(cx, |s, cx| s.main().read(cx).session_page().cloned())
            .is_some()
    });
    shell
        .read_with(cx, |s, cx| s.main().read(cx).session_page().cloned())
        .unwrap()
}

/// The row of the first block of the conversation that `pick` finds.
fn row_of(
    page: &Entity<SessionPage>,
    pick: impl Fn(&Block) -> bool,
    cx: &mut VisualTestContext,
) -> Option<usize> {
    page.read_with(cx, |page, cx| {
        page.conversation().read(cx).blocks().iter().position(&pick)
    })
}

/// The number of the ask of row `at`, which names the elements of its card in the dock.
fn seq_at(page: &Entity<SessionPage>, at: usize, cx: &mut VisualTestContext) -> u64 {
    page.read_with(cx, |page, cx| {
        match &page.conversation().read(cx).blocks()[at] {
            Block::Question { seq, .. } => *seq,
            _ => panic!("no ask at row {at}"),
        }
    })
}

#[gpui_kit::test]
fn a_led_session_s_question_card_says_it_asks_its_pilot(cx: &mut TestAppContext) {
    let user = asking();
    let (_, led) = lead_and_led(&user);
    let (shell, cx) = window(&user, cx);
    let page = open_led(&shell, &led, cx);

    let seen = Cell::new(None);
    until(&shell, cx, "the card of the question", |cx| {
        seen.set(row_of(
            &page,
            |block| matches!(block, Block::Asked { .. }),
            cx,
        ));
        seen.get()
            .is_some_and(|at| label(cx, format!("row-{at}-asked-title").into()).is_some())
    });
    let at = seen.get().unwrap();
    assert_eq!(
        label(cx, format!("row-{at}-asked-title").into()).as_deref(),
        Some("Write the docs asks its lead begin the docs session")
    );
    assert_eq!(
        label(cx, format!("row-{at}-asked-note").into()).as_deref(),
        Some("Its lead answers at the end of its turn; you can answer here too.")
    );
    // A card of the user's own would say it asks them, with a field.
    assert!(row_of(&page, |block| matches!(block, Block::Question { .. }), cx).is_none());
}

#[gpui_kit::test]
fn once_the_pilot_stops_following_the_card_says_it_asks_you(cx: &mut TestAppContext) {
    let user = asking();
    let (_, led) = lead_and_led(&user);
    let (shell, cx) = window(&user, cx);
    let page = open_led(&shell, &led, cx);
    let seen = Cell::new(None);
    until(&shell, cx, "the card of the question", |cx| {
        seen.set(row_of(
            &page,
            |block| matches!(block, Block::Asked { .. }),
            cx,
        ));
        seen.get()
            .is_some_and(|at| label(cx, format!("row-{at}-asked-title").into()).is_some())
    });
    let asked = seen.get().unwrap();

    // The user takes the session from its pilot: its open question goes to them.
    user.call("agent.detach", json!({"agent": led})).unwrap();

    let seen = Cell::new(None);
    until(&shell, cx, "the question is the user's", |cx| {
        seen.set(row_of(
            &page,
            |block| matches!(block, Block::Question { .. }),
            cx,
        ));
        seen.get().is_some_and(|at| {
            let seq = seq_at(&page, at, cx);
            label(cx, format!("ask-{seq}-question-title").into()).is_some()
        })
    });
    let now = seq_at(&page, seen.get().unwrap(), cx);
    assert_eq!(
        label(cx, format!("ask-{now}-question-title").into()).as_deref(),
        Some("Write the docs")
    );
    assert_eq!(
        label(cx, format!("ask-{now}-question-tag").into()).as_deref(),
        Some("asks you")
    );
    // The card of the pilot folds away: nobody is waiting for it any more.
    settle(cx);
    assert!(label(cx, format!("row-{asked}-asked-title").into()).is_none());
    assert!(label(cx, format!("row-{asked}-asked-note").into()).is_none());
}

/// A lead whose led session, "Docs", works in a workspace holding a file not committed.
fn lead_and_led_with_unsaved_work(user: &User) -> (String, String) {
    user.fake_script(json!({"turns": [
        {"when": "begin the docs session", "do": [{"mcp": {"tool": "agent_launch",
            "arguments": {"title": "Docs", "brief": "Write the docs", "kind": "led",
                "workspace": "docs"}}}]}
    ]}));
    project(user);
    let workspace = user
        .call(
            "workspace.create",
            json!({"project": "atlas", "name": "docs", "offline": true}),
        )
        .unwrap();
    let folder = workspace["folder"].as_str().unwrap();
    std::fs::write(std::path::Path::new(folder).join("draft.md"), "not saved\n").unwrap();
    started_led(user)
}

#[gpui_kit::test]
fn the_end_confirmation_lists_the_led_sessions_and_their_unsaved_work(cx: &mut TestAppContext) {
    let user = user();
    let (lead, led) = lead_and_led_with_unsaved_work(&user);
    let (shell, cx) = window(&user, cx);
    until(&shell, cx, "the pilot's summary", |cx| {
        label(cx, session_summary_id(&lead)).is_some()
    });
    settle(cx);

    // The pilot's end asks once and lists what ends with it.
    cx.update(|window, cx| window.hover(session_id(&lead), cx));
    settle(cx);
    cx.update(|window, cx| window.click(session_menu_id(&lead), cx));
    settle(cx);
    cx.update(|window, cx| window.click(session_end_id(&lead), cx));
    until(&shell, cx, "the led session is listed", |cx| {
        label(cx, ("sidebar-end-led-".to_owned() + &led).into()).is_some()
    });
    settle(cx);
    assert_eq!(
        label(cx, ("sidebar-end-led-".to_owned() + &led).into()).as_deref(),
        Some("Session Docs in atlas, uncommitted changes")
    );
    assert_eq!(
        label(cx, "sidebar-end-confirm".into()).as_deref(),
        Some("End 2 sessions")
    );

    // Cancelled, nothing ends.
    cx.update(|window, cx| window.click("sidebar-end-modal-cancel", cx));
    settle(cx);
    for id in [&lead, &led] {
        let shown = user.call("agent.show", json!({"agent": id})).unwrap();
        assert_ne!(shown["agent"]["state"], "ended", "{shown}");
    }

    // Confirmed once, both end and leave the project's level.
    cx.update(|window, cx| window.hover(session_id(&lead), cx));
    settle(cx);
    cx.update(|window, cx| window.click(session_menu_id(&lead), cx));
    settle(cx);
    cx.update(|window, cx| window.click(session_end_id(&lead), cx));
    settle(cx);
    cx.update(|window, cx| window.click("sidebar-end-confirm", cx));
    until(&shell, cx, "both rows left the project's level", |cx| {
        listed(&shell, cx).is_empty()
    });
    for id in [&lead, &led] {
        let shown = user.call("agent.show", json!({"agent": id})).unwrap();
        assert_eq!(shown["agent"]["state"], "ended", "{shown}");
    }
}

#[gpui_kit::test]
fn a_session_with_no_led_session_lists_none_in_its_end_confirmation(cx: &mut TestAppContext) {
    let user = user();
    project(&user);
    let lone = lone(&user);
    let (shell, cx) = window(&user, cx);
    until(&shell, cx, "the session's row", |cx| {
        label(cx, session_id(&lone)).is_some()
    });
    settle(cx);

    cx.update(|window, cx| window.hover(session_id(&lone), cx));
    settle(cx);
    cx.update(|window, cx| window.click(session_menu_id(&lone), cx));
    settle(cx);
    cx.update(|window, cx| window.click(session_end_id(&lone), cx));
    settle(cx);
    std::thread::sleep(Duration::from_millis(300));
    settle(cx);

    assert_eq!(
        label(cx, ("sidebar-end-led-".to_owned() + &lone).into()),
        None
    );
    assert_eq!(
        label(cx, "sidebar-end-confirm".into()).as_deref(),
        Some("End session")
    );
}

#[gpui_kit::test]
fn the_session_page_s_end_confirmation_lists_the_led_sessions_too(cx: &mut TestAppContext) {
    let user = user();
    let (lead, led) = lead_and_led_with_unsaved_work(&user);
    let (shell, cx) = window(&user, cx);
    until(&shell, cx, "the pilot's summary", |cx| {
        label(cx, session_summary_id(&lead)).is_some()
    });
    settle(cx);
    cx.update(|window, cx| window.click(session_id(&lead), cx));
    until(&shell, cx, "the pilot's page", |cx| {
        label(cx, "rail-agent-menu".into()).is_some()
    });
    settle(cx);

    cx.update(|window, cx| window.click("rail-agent-menu", cx));
    settle(cx);
    cx.update(|window, cx| window.click("rail-agent-end", cx));
    until(&shell, cx, "the led session is listed", |cx| {
        label(cx, ("session-end-led-".to_owned() + &led).into()).is_some()
    });
    assert_eq!(
        label(cx, ("session-end-led-".to_owned() + &led).into()).as_deref(),
        Some("Session Docs in atlas, uncommitted changes")
    );

    cx.update(|window, cx| window.click("session-end-confirm", cx));
    until(&shell, cx, "both ended", |_| {
        [&lead, &led].iter().all(|id| {
            user.call("agent.show", json!({"agent": id})).unwrap()["agent"]["state"] == "ended"
        })
    });
}
