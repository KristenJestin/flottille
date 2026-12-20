//! A bot speaks to the user only through `tell` (#2048): its page shows what it told, Markdown
//! whole, and the user's messages; its work (its steps, the text it ends a turn with, what woke it)
//! is hidden until "Show its work" in its ⋯ is on, which unfolds it, folds it away again, and is
//! remembered for the bot. On GPUI's test platform in front of a real daemon whose agent is the
//! fake ACP agent, with a throwaway user. No window opens on a screen.

use crate::common;

use std::sync::Arc;
use std::time::{Duration, Instant};

use common::User;
use flottille_window::Shell;
use flottille_window::conversation::Block;
use flottille_window::session::SessionPage;
use flottille_window::session_link::SessionUpdate;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{Entity, TestAppContext, VisualTestContext, px, size};
use serde_json::{Value, json};

/// What the bot tells: a heading, a table and a Mermaid diagram.
const TOLD: &str = "## Where things stand\n\n| Task | State |\n|---|---|\n| Export | merged |\n\n\
    ```mermaid\nflowchart LR\n  Login --> Export\n```";

/// The text it ends that turn with: its work.
const WORK: &str = "Told the user where things stand.";

fn user() -> User {
    let user = User::with_fake_agent();
    user.fake_script(json!({"turns": [
        {"when": "status", "do": [
            {"mcp": {"tool": "tell", "arguments": {"text": TOLD}}},
            {"say": WORK}]}
    ]}));
    std::fs::write(user.path("os-release"), "NAME=Test\nID=test\n").unwrap();
    let folder = user.path("work/app");
    user.git_init(&folder);
    std::fs::write(folder.join("README.md"), "app\n").unwrap();
    user.git(&folder, &["add", "README.md"]);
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

/// The bot Ada, the default one, once it told the user where things stand: its id.
fn told(user: &User) -> String {
    let made = user
        .call(
            "bot.create",
            json!({"name": "Ada", "look": {"colour": "#4f8cf7"}, "home": "app", "mode": "full",
                "default": true}),
        )
        .unwrap();
    let id = made["bot"]["id"].as_str().unwrap().to_owned();
    user.call("bot.send", json!({"bot": id, "message": "status"}))
        .unwrap();
    eventually("its turn", || {
        let shown = user.call("agent.show", json!({"agent": id})).unwrap();
        shown["agent"]["state"] == "idle"
            && shown["events"]
                .as_array()
                .unwrap()
                .iter()
                .any(|event| event["name"] == "agent.told")
    });
    id
}

fn window<'a>(
    user: &User,
    cx: &'a mut TestAppContext,
) -> (Entity<Shell>, &'a mut VisualTestContext) {
    let env = gpui_design_system::omarchy::Environment {
        os_release: user.path("os-release"),
        state_home: user.path("state"),
    };
    cx.update(|cx| flottille_window::init_with(env, cx));
    let connect: flottille_window::link::Connect = Arc::new(user.connector());
    let (shell, cx) = cx.add_window_view(|window, cx| Shell::new_polled(connect, window, cx));
    cx.simulate_resize(size(px(1280.), px(1600.)));
    (shell, cx)
}

fn step(shell: &Entity<Shell>, cx: &mut VisualTestContext) {
    shell.update_in(cx, |shell, window, cx| shell.poll(window, cx));
    cx.executor().advance_clock(Duration::from_millis(16));
    cx.run_until_parked();
    cx.update(|window, cx| window.simulate_next_frame(cx));
    cx.run_until_parked();
}

fn until(
    shell: &Entity<Shell>,
    cx: &mut VisualTestContext,
    what: &str,
    check: impl Fn(&mut VisualTestContext) -> bool,
) {
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        step(shell, cx);
        if check(cx) {
            return;
        }
        assert!(Instant::now() < deadline, "{what} never happened");
        std::thread::sleep(Duration::from_millis(25));
    }
}

fn settle(shell: &Entity<Shell>, cx: &mut VisualTestContext) {
    for _ in 0..40 {
        step(shell, cx);
    }
}

fn present(cx: &mut VisualTestContext, id: impl Into<gpui_kit::ElementId>) -> bool {
    let id = id.into();
    cx.update(|window, _| window.try_find(id).is_some())
}

fn height(cx: &mut VisualTestContext, id: impl Into<gpui_kit::ElementId>) -> f32 {
    let id = id.into();
    cx.update(|window, _| {
        window
            .try_find(id)
            .map_or(0., |found| f32::from(found.bounds().size.height))
    })
}

fn label(cx: &mut VisualTestContext, id: impl Into<gpui_kit::ElementId>) -> Option<String> {
    let id = id.into();
    cx.update(|window, _| {
        window
            .try_find(id)
            .and_then(|found| found.label().map(str::to_owned))
    })
}

fn click(shell: &Entity<Shell>, cx: &mut VisualTestContext, id: impl Into<gpui_kit::ElementId>) {
    let id = id.into();
    cx.update(|window, cx| window.click(id, cx));
    settle(shell, cx);
}

/// The bot's page, open at start as the default one, its conversation read.
fn its_page(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> Entity<SessionPage> {
    until(shell, cx, "the bot's page", |cx| present(cx, "bot-header"));
    let page = shell
        .read_with(cx, |s, cx| s.main().read(cx).session_page().cloned())
        .unwrap();
    until(shell, cx, "what it told", |cx| told_at(&page, cx).is_some());
    settle(shell, cx);
    page
}

fn blocks(page: &Entity<SessionPage>, cx: &mut VisualTestContext) -> Vec<Block> {
    page.read_with(cx, |page, cx| {
        page.conversation().read(cx).blocks().to_vec()
    })
}

/// The row of what it told.
fn told_at(page: &Entity<SessionPage>, cx: &mut VisualTestContext) -> Option<usize> {
    blocks(page, cx)
        .iter()
        .position(|b| matches!(b, Block::Text { text } if text == TOLD))
}

/// The row of the text it ended its turn with.
fn work_at(page: &Entity<SessionPage>, cx: &mut VisualTestContext) -> usize {
    blocks(page, cx)
        .iter()
        .position(|b| matches!(b, Block::Text { text } if text == WORK))
        .expect("its work is kept in the conversation")
}

/// The row of the `tell` call it made, among its steps.
fn steps_at(page: &Entity<SessionPage>, cx: &mut VisualTestContext) -> usize {
    blocks(page, cx)
        .iter()
        .position(|b| matches!(b, Block::Steps { .. }))
        .expect("its steps are kept in the conversation")
}

#[gpui_kit::test]
fn a_tell_shows_as_a_message_with_markdown_table_and_mermaid_rendered(cx: &mut TestAppContext) {
    let user = user();
    told(&user);
    let (shell, cx) = window(&user, cx);
    let page = its_page(&shell, cx);

    let at = told_at(&page, cx).unwrap();
    assert!(present(cx, format!("row-{at}-text")), "its message");
    // Drawn as an agent's reply: the Mermaid fence is a diagram, after the table.
    let fence = TOLD.find("```mermaid").unwrap();
    until(&shell, cx, "its diagram", |cx| {
        present(cx, format!("diagram-{fence}-drawing"))
    });
    assert_eq!(
        label(cx, format!("diagram-{fence}-meta")).as_deref(),
        Some("mermaid · flowchart")
    );
}

#[gpui_kit::test]
fn a_wake_turn_with_no_tell_adds_nothing_visible(cx: &mut TestAppContext) {
    let user = user();
    told(&user);
    let (shell, cx) = window(&user, cx);
    let page = its_page(&shell, cx);
    let before = blocks(&page, cx).len();

    // A helper's failure wakes the bot, which ends its turn with text and no `tell`.
    let events = [
        (
            "agent.prompted",
            json!({"text": "[flottille:child-failed]\nYour helper \"Read the export\" \
                (agent 0123456789ab) failed: the agent stopped."}),
        ),
        (
            "agent.message",
            json!({"text": "The helper failed; I start another."}),
        ),
        ("agent.turn_ended", json!({"stop_reason": "end_turn"})),
    ];
    for (n, (name, data)) in events.into_iter().enumerate() {
        let event = flottille_core::protocol::Event {
            seq: 900_000 + n as u64,
            at: 900_000 + n as u64,
            name: name.into(),
            data,
        };
        page.update(cx, |p, cx| {
            let token = p.token().unwrap();
            p.apply(token, SessionUpdate::Live(event), cx)
        });
    }
    until(&shell, cx, "the wake kept", |cx| {
        blocks(&page, cx).len() >= before + 2
    });
    settle(&shell, cx);

    let shown = blocks(&page, cx);
    for (at, block) in shown.iter().enumerate().skip(before) {
        assert!(
            !present(cx, format!("row-{at}-text"))
                && !present(cx, format!("row-{at}-notice-summary")),
            "row {at} is in sight: {block:?}"
        );
    }
    // Its earlier work too, and what it told stays.
    let work = work_at(&page, cx);
    assert!(!present(cx, format!("row-{work}-text")));
    let at = told_at(&page, cx).unwrap();
    assert!(present(cx, format!("row-{at}-text")));
}

#[gpui_kit::test]
fn show_its_work_reveals_the_hidden_steps_and_text_folded_and_is_remembered(
    cx: &mut TestAppContext,
) {
    let user = user();
    let id = told(&user);
    let (shell, cx) = window(&user, cx);
    let page = its_page(&shell, cx);
    let work = work_at(&page, cx);
    assert!(!present(cx, format!("row-{work}-text")));

    click(&shell, cx, flottille_window::bots::bot_menu_id());
    assert_eq!(
        label(cx, "bot-menu-work-label").as_deref(),
        Some("Show its work")
    );
    cx.update(|window, cx| window.click(flottille_window::bots::bot_work_entry_id(), cx));
    // Its work unfolds over the panel's duration, not at once.
    let mut heights = Vec::new();
    for _ in 0..30 {
        step(&shell, cx);
        heights.push(height(cx, format!("work-{id}-row-{work}-0")));
    }
    let full = *heights.last().unwrap();
    assert!(full > 0., "{heights:?}");
    assert!(
        heights.iter().any(|h| *h > 0. && *h < full),
        "it unfolds: {heights:?}"
    );
    assert!(present(cx, format!("row-{work}-text")));
    // Its steps come back folded under their quiet line, as a session's do.
    let steps = steps_at(&page, cx);
    let line = page
        .read_with(cx, |page, cx| {
            page.conversation().read(cx).group_line_of(steps)
        })
        .expect("its steps fold under a line");
    assert!(present(cx, line), "its line");

    // Remembered for the bot, on its machine.
    eventually("the choice kept", || {
        user.call("bot.show", json!({"bot": id})).unwrap()["bot"]["show_work"] == true
    });
    settle(&shell, cx);
    assert!(present(cx, format!("row-{work}-text")), "it stays shown");

    // And folds away again.
    click(&shell, cx, flottille_window::bots::bot_menu_id());
    cx.update(|window, cx| window.click(flottille_window::bots::bot_work_entry_id(), cx));
    settle(&shell, cx);
    assert!(!present(cx, format!("row-{work}-text")));
    until(&shell, cx, "the choice kept", |_| {
        user.call("bot.show", json!({"bot": id})).unwrap()["bot"]["show_work"] == false
    });
    settle(&shell, cx);
    assert!(!present(cx, format!("row-{work}-text")), "it stays folded");
}

/// Gives the bot's page an event of its, as its link would.
fn live(page: &Entity<SessionPage>, cx: &mut VisualTestContext, seq: u64, name: &str, data: Value) {
    let event = flottille_core::protocol::Event {
        seq,
        at: seq,
        name: name.into(),
        data,
    };
    page.update(cx, |p, cx| {
        let token = p.token().unwrap();
        p.apply(token, SessionUpdate::Live(event), cx)
    });
}

#[gpui_kit::test]
fn its_messages_to_sessions_and_the_reports_it_reads_are_hidden_by_default_and_shown_with_its_work(
    cx: &mut TestAppContext,
) {
    let user = user();
    told(&user);
    let (shell, cx) = window(&user, cx);
    let page = its_page(&shell, cx);

    // A session's report wakes it, and it writes to that session (`session_send`).
    live(
        &page,
        cx,
        900_000,
        "agent.prompted",
        json!({"text": "[flottille:child-report]\nYour child \"Login\" (agent 0123456789ab) \
            reported:\n\nThe redirect keeps the page you came from; its checks pass."}),
    );
    let send = |seq: u64, status: &str, output: Value| {
        json!({"id": "s1", "title": "mcp__flottille__session_send", "update": seq > 900_001,
            "status": status,
            "raw_input": {"session": "0123456789ab", "text": "Merge it once the review is in."},
            "raw_output": output})
    };
    live(
        &page,
        cx,
        900_001,
        "agent.tool_call",
        send(900_001, "in_progress", Value::Null),
    );
    live(
        &page,
        cx,
        900_002,
        "agent.tool_call",
        send(
            900_002,
            "completed",
            json!({"result": {"content": [{"type": "text", "text":
                "Sent to \"Login\" (agent 0123456789ab): it reaches it on its next tool result, \
                 or as a new turn."}]}}),
        ),
    );
    live(
        &page,
        cx,
        900_003,
        "agent.turn_ended",
        json!({"stop_reason": "end_turn"}),
    );
    let rows = |cx: &mut VisualTestContext| {
        let shown = blocks(&page, cx);
        let relayed = shown
            .iter()
            .position(|b| matches!(b, Block::Relayed { sent: true, .. }));
        let report = shown.iter().position(|b| matches!(b, Block::Report { .. }));
        (relayed, report)
    };
    until(&shell, cx, "its message and the report kept", |cx| {
        matches!(rows(cx), (Some(_), Some(_)))
    });
    settle(&shell, cx);
    let (Some(relayed), Some(report)) = rows(cx) else {
        unreachable!()
    };

    // Hidden by default.
    assert!(
        !present(cx, format!("row-{relayed}-relayed")),
        "its message to the session"
    );
    assert!(!present(cx, format!("row-{report}-report")), "the report");

    // Shown with its work.
    click(&shell, cx, flottille_window::bots::bot_menu_id());
    cx.update(|window, cx| window.click(flottille_window::bots::bot_work_entry_id(), cx));
    settle(&shell, cx);
    assert!(
        present(cx, format!("row-{relayed}-relayed")),
        "its message to the session"
    );
    assert!(present(cx, format!("row-{report}-report")), "the report");
}
