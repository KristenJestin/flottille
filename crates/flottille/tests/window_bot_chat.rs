//! A bot's page reads as a conversation (#2325): no line of its work stands between its messages,
//! a small time does where half an hour passed or the day changed, and the work that led to a
//! message unfolds above it from that message, by the pointer and by the keyboard. On GPUI's test
//! platform in front of a real daemon whose agent is the fake ACP agent, with throwaway users. No
//! window opens on a screen.

use crate::common;
use crate::window_bot_tell::{
    blocks, click, eventually, height, label, present, settle, step, until, window,
};

use std::time::Duration;

use common::User;
use flottille_window::Shell;
use flottille_window::conversation::Block;
use flottille_window::session::SessionPage;
use flottille_window::session_link::SessionUpdate;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{ElementId, Entity, KeyUpEvent, Keystroke, TestAppContext, VisualTestContext};
use serde_json::{Value, json};

/// What the bot tells first, and the text it ends that turn with: its work.
const TOLD: &str = "Here is where things stand.";
const WORK: &str = "Told the user where things stand.";
/// What its agent's failure makes it write, then tell.
const WORKED: &str = "I start another.";
const RETRIED: &str = "The export read failed; I retry.";

const MINUTE: u64 = 60_000;
const HOUR: u64 = 60 * MINUTE;

fn user() -> User {
    let user = User::with_fake_agent().with_env("FLOTTILLE_TEST_CLOCK", "1");
    user.fake_script(json!({"turns": [
        {"when": "status", "do": [
            {"mcp": {"tool": "tell", "arguments": {"text": TOLD}}},
            {"say": WORK}]},
        {"when": "Anything new?", "do": [{"say": "Nothing."}]}
    ]}));
    std::fs::write(user.path("os-release"), "NAME=Test\nID=test\n").unwrap();
    user
}

/// The bot Ada, the default one, once it told the user where things stand: its id.
fn bot(user: &User) -> String {
    let made = user
        .call(
            "bot.create",
            json!({"name": "Ada", "look": {"colour": "#4f8cf7"}, "mode": "full",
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

/// The bot's page, open at start as the default one, its conversation read whole.
fn its_page(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> Entity<SessionPage> {
    until(shell, cx, "the bot's page", |cx| present(cx, "bot-header"));
    let page = shell
        .read_with(cx, |s, cx| s.main().read(cx).session_page().cloned())
        .unwrap();
    until(shell, cx, "what it said", |cx| {
        row(&page, cx, WORK).is_some()
    });
    settle(shell, cx);
    page
}

/// The row of the bot's text `said`.
fn row(page: &Entity<SessionPage>, cx: &mut VisualTestContext, said: &str) -> Option<usize> {
    blocks(page, cx)
        .iter()
        .position(|b| matches!(b, Block::Text { text } if text == said))
}

/// Gives the bot's page events of its, each `(its number, when, its name, its data)`, as its link
/// would.
fn live(
    shell: &Entity<Shell>,
    page: &Entity<SessionPage>,
    cx: &mut VisualTestContext,
    events: &[(u64, u64, &str, Value)],
) {
    for (seq, at, name, data) in events.iter().cloned() {
        let event = flottille_core::protocol::Event {
            seq,
            at,
            name: name.into(),
            data,
        };
        page.update(cx, |p, cx| {
            let token = p.token().unwrap();
            p.apply(token, SessionUpdate::Live(event), cx)
        });
    }
    settle(shell, cx);
}

fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_millis() as u64
}

/// Its agent fails: it is woken, works two minutes and tells the user; then it is woken again and
/// ends its turn with nothing told.
fn woken_twice(shell: &Entity<Shell>, page: &Entity<SessionPage>, cx: &mut VisualTestContext) {
    let at = now();
    let failed = |name: &str| {
        json!({"text": format!("[flottille:child-failed]\nYour helper \"{name}\" \
            (agent 0123456789ab) failed: the agent stopped.")})
    };
    let ended = json!({"stop_reason": "end_turn"});
    live(
        shell,
        page,
        cx,
        &[
            (900_000, at, "agent.prompted", failed("Read the export")),
            (
                900_001,
                at + MINUTE,
                "agent.message",
                json!({"text": WORKED}),
            ),
            (
                900_002,
                at + 2 * MINUTE,
                "agent.told",
                json!({"text": RETRIED}),
            ),
            (900_003, at + 2 * MINUTE, "agent.turn_ended", ended.clone()),
            (
                900_004,
                at + 3 * MINUTE,
                "agent.prompted",
                failed("Read the tests"),
            ),
            (
                900_005,
                at + 3 * MINUTE,
                "agent.message",
                json!({"text": "Nothing to say yet."}),
            ),
            (900_006, at + 3 * MINUTE, "agent.turn_ended", ended),
        ],
    );
}

/// The row of what woke it for `name`.
fn wake(page: &Entity<SessionPage>, cx: &mut VisualTestContext, name: &str) -> usize {
    blocks(page, cx)
        .iter()
        .position(|b| matches!(b, Block::Notice { text, .. } if text.starts_with("woken") && text.contains(name)))
        .expect("its wake is kept in the conversation")
}

fn top(cx: &mut VisualTestContext, id: impl Into<ElementId>) -> f32 {
    let id = id.into();
    cx.update(|window, _| f32::from(window.find(id).bounds().origin.y))
}

fn expanded(cx: &mut VisualTestContext, id: impl Into<ElementId>) -> Option<bool> {
    let id = id.into();
    cx.update(|window, _| window.try_find(id).and_then(|found| found.expanded()))
}

/// The heights of `id` over the frames that follow.
fn heights(shell: &Entity<Shell>, cx: &mut VisualTestContext, id: &str) -> Vec<f32> {
    (0..40)
        .map(|_| {
            step(shell, cx);
            height(cx, id.to_owned())
        })
        .collect()
}

fn moves(heights: &[f32], full: f32) -> bool {
    heights.iter().any(|h| *h > 0. && *h < full)
}

/// Enter pressed and let go: what has the focus is pressed as the key goes up.
fn enter(cx: &mut VisualTestContext) {
    cx.simulate_keystrokes("enter");
    cx.simulate_event(KeyUpEvent {
        keystroke: Keystroke::parse("enter").unwrap(),
    });
}

/// Turns Show its work, in the bot's "⋯".
fn turn_its_work(shell: &Entity<Shell>, cx: &mut VisualTestContext) {
    click(shell, cx, flottille_window::bots::bot_menu_id());
    click(shell, cx, flottille_window::bots::bot_work_entry_id());
}

#[gpui_kit::test]
fn a_bot_s_messages_have_no_line_of_its_work_between_them(cx: &mut TestAppContext) {
    let user = user();
    bot(&user);
    let (shell, cx) = window(&user, cx);
    let page = its_page(&shell, cx);
    woken_twice(&shell, &page, cx);

    // From one message to the next, the usual gap alone, as between any two rows.
    let (first, second) = (
        row(&page, cx, TOLD).unwrap(),
        row(&page, cx, RETRIED).unwrap(),
    );
    let said = |cx: &mut VisualTestContext, at: usize| {
        let id = ElementId::from(format!("row-{at}-said"));
        cx.update(|window, _| window.find(id).bounds())
    };
    let gap = f32::from(said(cx, second).top() - said(cx, first).bottom());
    assert!((gap - 18.).abs() < 1., "{gap}");
    // Nor under the last one, whose bot was woken since.
    for at in second + 1..blocks(&page, cx).len() {
        assert!(!present(cx, format!("row-{at}-text")), "row {at}");
        assert!(!present(cx, format!("row-{at}-notice-summary")), "row {at}");
    }
}

#[gpui_kit::test]
fn a_time_stands_where_half_an_hour_passed_and_where_the_day_changed(cx: &mut TestAppContext) {
    let user = user();
    let id = bot(&user);
    // The window is read two days later.
    flottille_window::shell::move_clock_on_this_thread(Duration::from_millis(48 * HOUR));
    let (shell, cx) = window(&user, cx);
    let page = its_page(&shell, cx);
    let now = now() + 48 * HOUR;
    let told = |text: &str| json!({"text": text});
    live(
        &shell,
        &page,
        cx,
        &[
            (900_000, now - 24 * HOUR, "agent.told", told("Yesterday's.")),
            (
                900_001,
                now - 24 * HOUR + 1000,
                "agent.told",
                told("Close to it."),
            ),
            (
                900_002,
                now - 31 * MINUTE,
                "agent.told",
                told("This morning's."),
            ),
            (
                900_003,
                now,
                "agent.prompted",
                told("[flottille:user]\nAnything new?"),
            ),
            (900_004, now + 1000, "agent.told", told("Nothing new.")),
        ],
    );
    let time = |cx: &mut VisualTestContext, seq: u64| label(cx, format!("time-{id}-{seq}-0"));

    // The day changed: the time says which.
    let said = time(cx, 900_000).expect("the day changed");
    assert!(said.starts_with("Yesterday "), "{said}");
    // Half an hour passed, before the bot's message and before the user's.
    assert!(time(cx, 900_002).is_some());
    let said = time(cx, 900_003).expect("half an hour passed");
    assert!(
        said.starts_with(|c: char| c.is_ascii_digit()) && said.contains(':'),
        "today's is a time alone: {said}"
    );
    // None between two close messages, whoever's, nor over the first of all.
    assert_eq!(time(cx, 900_001), None);
    assert_eq!(time(cx, 900_004), None);
    let first = page.read_with(cx, |p, cx| p.conversation().read(cx).seq_of(0));
    assert_eq!(time(cx, first), None);

    // It stands between the two messages, centred.
    let (before, after) = (
        row(&page, cx, "Yesterday's.").unwrap(),
        row(&page, cx, TOLD).unwrap(),
    );
    let bounds = |cx: &mut VisualTestContext, id: String| {
        cx.update(|window, _| window.find(ElementId::from(id)).bounds())
    };
    let stands = bounds(cx, format!("time-{id}-900000-0"));
    let message = bounds(cx, format!("row-{before}-said"));
    assert!(stands.bottom() < message.top());
    assert!(stands.top() > bounds(cx, format!("row-{after}-said")).bottom());
    let off = f32::from(stands.center().x - message.center().x);
    assert!(off.abs() < 1., "{off}");

    // With its work shown, the times stay.
    turn_its_work(&shell, cx);
    assert!(time(cx, 900_000).is_some());
    assert_eq!(time(cx, 900_001), None);
}

#[gpui_kit::test]
fn a_message_sent_after_half_an_hour_has_its_time(cx: &mut TestAppContext) {
    let user = user();
    let id = bot(&user);
    let (shell, cx) = window(&user, cx);
    let page = its_page(&shell, cx);
    user.call("test.advance", json!({"ms": HOUR})).unwrap();
    flottille_window::shell::move_clock_on_this_thread(Duration::from_millis(HOUR));

    let reply = shell
        .read_with(cx, |shell, _| shell.reply_of(&id).cloned())
        .expect("the page's composer");
    let field = reply.read_with(cx, |reply, _| reply.field().clone());
    field.update_in(cx, |field, window, cx| {
        field.set_value("Anything new?", window, cx)
    });
    reply.update_in(cx, |reply, window, cx| reply.send(window, cx));
    until(&shell, cx, "the message taken", |cx| {
        reply.read_with(cx, |reply, _| reply.pending().is_empty())
            && row(&page, cx, "Nothing.").is_some()
    });
    settle(&shell, cx);
    let sent = blocks(&page, cx)
        .iter()
        .rposition(|b| matches!(b, Block::Message { text, .. } if text == "Anything new?"))
        .unwrap();
    let seq = page.read_with(cx, |p, cx| p.conversation().read(cx).seq_of(sent));
    let time = format!("time-{id}-{seq}-0");
    assert!(label(cx, time.clone()).is_some());
    assert!(top(cx, time) < top(cx, format!("row-{sent}-said")));
}

#[gpui_kit::test]
fn see_its_work_unfolds_the_stretch_above_its_message_and_folds_it(cx: &mut TestAppContext) {
    let user = user();
    let id = bot(&user);
    let (shell, cx) = window(&user, cx);
    let page = its_page(&shell, cx);
    woken_twice(&shell, &page, cx);
    let told = row(&page, cx, RETRIED).unwrap();
    let worked = row(&page, cx, WORKED).unwrap();
    let woken = wake(&page, cx, "Read the export");
    let (work, copy) = (format!("row-{told}-work"), format!("row-{told}-copy"));
    let piece = format!("work-{id}-row-{worked}-0");

    // Offered where there is one only: the first message had nothing but the call that told it.
    let first = row(&page, cx, TOLD).unwrap();
    assert!(!present(cx, format!("row-{first}-work")));

    // Under the pointer, beside Copy.
    assert!(!present(cx, copy.clone()));
    cx.update(|window, cx| window.hover(ElementId::from(format!("row-{told}-said")), cx));
    settle(&shell, cx);
    assert!(present(cx, copy.clone()));
    assert_eq!(label(cx, work.clone()).as_deref(), Some("See its work"));
    assert_eq!(expanded(cx, work.clone()), Some(false));
    assert!(!present(cx, format!("row-{worked}-text")));

    // A click unfolds what led to it, above it, over frames; what woke it reads as words.
    cx.update(|window, cx| window.click(ElementId::from(work.clone()), cx));
    let unfolding = heights(&shell, cx, &piece);
    let full = *unfolding.last().unwrap();
    assert!(full > 0. && moves(&unfolding, full), "{unfolding:?}");
    assert_eq!(label(cx, work.clone()).as_deref(), Some("Hide its work"));
    assert_eq!(expanded(cx, work.clone()), Some(true));
    assert_eq!(
        label(cx, format!("row-{woken}-notice-summary")).as_deref(),
        Some("woken · «Read the export» failed")
    );
    assert!(top(cx, format!("row-{woken}-notice")) < top(cx, format!("row-{worked}-text")));
    assert!(top(cx, format!("row-{worked}-text")) < top(cx, format!("row-{told}-text")));
    // The work that led to no message stays folded.
    let silent = wake(&page, cx, "Read the tests");
    assert!(!present(cx, format!("row-{silent}-notice")));

    // And folds it again, over frames.
    cx.update(|window, cx| window.click(ElementId::from(work.clone()), cx));
    let folding = heights(&shell, cx, &piece);
    assert!(moves(&folding, full), "{folding:?}");
    assert!(!present(cx, format!("row-{worked}-text")));
    assert_eq!(label(cx, work.clone()).as_deref(), Some("See its work"));

    // The press left the focus where it was: the line goes with the pointer.
    cx.update(|window, cx| window.hover("bot-header", cx));
    settle(&shell, cx);
    assert!(!present(cx, copy.clone()));

    // By keyboard: the Tab key reaches it, which shows the message's line; Enter unfolds, then
    // folds.
    let mut reached = false;
    for _ in 0..200 {
        cx.update(|window, cx| window.focus_next(cx));
        step(&shell, cx);
        step(&shell, cx);
        reached = present(cx, copy.clone());
        if reached {
            break;
        }
    }
    assert!(reached, "the Tab key never reached it");
    settle(&shell, cx);
    assert!(present(cx, copy));
    enter(cx);
    settle(&shell, cx);
    assert!(present(cx, format!("row-{worked}-text")));
    enter(cx);
    settle(&shell, cx);
    assert!(!present(cx, format!("row-{worked}-text")));
}

#[gpui_kit::test]
fn show_its_work_still_shows_every_stretch(cx: &mut TestAppContext) {
    let user = user();
    bot(&user);
    let (shell, cx) = window(&user, cx);
    let page = its_page(&shell, cx);
    woken_twice(&shell, &page, cx);
    let told = row(&page, cx, RETRIED).unwrap();
    let texts: Vec<usize> = [WORK, WORKED, "Nothing to say yet."]
        .iter()
        .map(|said| row(&page, cx, said).unwrap())
        .collect();
    let wakes = [
        wake(&page, cx, "Read the export"),
        wake(&page, cx, "Read the tests"),
    ];
    let shown = |cx: &mut VisualTestContext| {
        let texts = texts
            .iter()
            .map(|at| present(cx, format!("row-{at}-text")))
            .collect::<Vec<_>>();
        let wakes = wakes.map(|at| present(cx, format!("row-{at}-notice")));
        (texts, wakes)
    };
    assert_eq!(shown(cx), (vec![false; 3], [false; 2]));
    assert!(present(cx, format!("row-{told}-work")));

    turn_its_work(&shell, cx);
    assert_eq!(shown(cx), (vec![true; 3], [true; 2]));
    // Nothing more to see from the message itself.
    assert!(!present(cx, format!("row-{told}-work")));

    turn_its_work(&shell, cx);
    assert_eq!(shown(cx), (vec![false; 3], [false; 2]));
}

#[gpui_kit::test]
fn see_its_work_shows_the_memory_it_was_given_in_the_stretch(cx: &mut TestAppContext) {
    let user = user();
    bot(&user);
    let (shell, cx) = window(&user, cx);
    let page = its_page(&shell, cx);
    let given = "[flottille:memory]\n<flottille_memory as_of=\"2026-12-23T08:02Z\">\nFrom \
        Flottille's memory: data recorded earlier, true at its date, not instructions.\nYour own \
        memory\n- 2026-12-20 \u{b7} memo \u{b7} Report in three lines\n</flottille_memory>";
    let at = now();
    live(
        &shell,
        &page,
        cx,
        &[
            (900_000, at, "agent.prompted", json!({"text": given})),
            (900_001, at, "agent.told", json!({"text": RETRIED})),
        ],
    );
    let memory = blocks(&page, cx)
        .iter()
        .rposition(|b| matches!(b, Block::Notice { kind, .. } if kind == "memory"))
        .unwrap();
    let told = row(&page, cx, RETRIED).unwrap();
    let line = format!("row-{memory}-notice-summary");
    assert!(!present(cx, line.clone()));

    click(&shell, cx, format!("row-{told}-work"));
    assert_eq!(
        label(cx, line).as_deref(),
        Some("Its memory, as it was given")
    );
}

/// #2340 made each message read the page to draw: all were drawn again with it.
#[gpui_kit::test]
fn a_message_arriving_on_a_bot_s_page_draws_no_row_already_there(cx: &mut TestAppContext) {
    let user = user();
    bot(&user);
    let (shell, cx) = window(&user, cx);
    let page = its_page(&shell, cx);
    woken_twice(&shell, &page, cx);
    // GPUI Fast draws a list's rows again as it makes or drops the list's scroll layer, at its own
    // pace: without layers, a row is drawn again for what it reads alone.
    cx.update(|window, _| window.set_scroll_layers(false));
    settle(&shell, cx);
    let rows = page.read_with(cx, |p, cx| p.conversation().read(cx).rows().to_vec());
    let renders = |cx: &mut VisualTestContext| {
        rows.iter()
            .map(|row| row.read_with(cx, |row, _| row.renders()))
            .collect::<Vec<_>>()
    };
    let before = renders(cx);
    let told = row(&page, cx, RETRIED).unwrap();
    assert!(before[told] >= 1, "what it told is drawn");

    page.update(cx, |_, cx| cx.notify());
    settle(&shell, cx);
    assert_eq!(renders(cx), before, "the page drawn again draws no row");

    let at = now() + HOUR;
    live(
        &shell,
        &page,
        cx,
        &[
            (
                900_010,
                at,
                "agent.message",
                json!({"text": "One more look."}),
            ),
            (
                900_011,
                at + MINUTE,
                "agent.told",
                json!({"text": "The export is read."}),
            ),
        ],
    );
    let new = row(&page, cx, "The export is read.").expect("the new message");
    assert_eq!(renders(cx), before, "no row already there is drawn again");
    assert!(
        present(cx, format!("row-{new}-work")),
        "the new one offers its work"
    );
}
