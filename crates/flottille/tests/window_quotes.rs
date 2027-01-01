//! The scenarios of #1933 and #2122, quoting a passage of a conversation and answering it: a
//! selection in a message offers Quote by its end, which puts the passage in the composer's field as
//! a chip `Quote 1` at the caret, the field taking the caret right after it (and so does
//! `Ctrl+Shift+Q`); several are numbered, Backspace or the chip's × takes one away; what is typed
//! after a chip is its answer; the agent receives each quote whole as a block quote with its
//! answer, then the text; the message sent draws its quotes, and a click on one shows where it was
//! written, reading earlier pages when it is no longer loaded; a draft keeps its chips. Quote takes
//! a press from its first frame, and a triple click keeps it for the sentence. It goes with its
//! passage when the conversation moves, and fades with it out of view and back (#2440). On GPUI's
//! test platform in front of a real daemon whose agent is the fake ACP agent, with a throwaway
//! user. No window opens on a screen.

use crate::common;

use std::sync::Arc;
use std::time::{Duration, Instant};

use common::User;
use flottille_window::Shell;
use flottille_window::conversation::Block;
use flottille_window::link::Connect;
use flottille_window::session::{QUOTE_ID, Reply, SessionPage};
use flottille_window::tree::session_id;
use gpui_design_system::motion::{ENTER, PANEL};
use gpui_design_system::omarchy::Environment;
use gpui_design_system::seen::seen;
use gpui_kit::base::Root;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{
    AppContext as _, Entity, Focusable as _, Modifiers, MouseButton, TestAppContext,
    VisualTestContext, point, px, size,
};
use serde_json::{Value, json};

/// What the agent answers the first message: plain words, so that what is selected reads as it
/// is written.
const REPLY: &str = "Which port should the preview server listen on, the default one is taken";

/// The user's first message.
const MINE: &str = "lead the work and start the preview server for the review";

/// What a bot tells the user (#2048): plain words, as a session's reply is.
const TOLD: &str = "The export is merged and the release notes wait for your review";

fn script() -> Value {
    let output: String = (0..2000)
        .map(|n| format!("line {n}: the build compiled the module and its tests passed\n"))
        .collect();
    let mut a_lot = Vec::new();
    for n in 0..12 {
        let call = format!("c{n}");
        a_lot.push(
            json!({"update": {"sessionUpdate": "tool_call", "toolCallId": call,
                "title": "mcp__flottille__fs_read", "kind": "other", "status": "in_progress",
                "rawInput": {"path": "build.log"}}}),
        );
        a_lot.push(
            json!({"update": {"sessionUpdate": "tool_call_update", "toolCallId": call,
                "status": "completed", "rawOutput": {"text": output}}}),
        );
    }
    a_lot.push(json!({"say": "Built."}));
    // Taller than the window: what was said before it is out of sight.
    let long: String = (0..150)
        .map(|n| format!("Paragraph {n} of a long answer about the preview server.\n\n"))
        .collect();
    let note: String = (0..60)
        .map(|n| format!("Line {n} of a long note about the export.\n\n"))
        .collect();
    // It takes pictures: one may follow a chip.
    json!({"images": true, "turns": [
        {"when": "lead the work", "do": [{"say": REPLY}]},
        {"when": "write a lot", "do": a_lot},
        {"when": "write long", "do": [{"say": long}]},
        {"when": "hold on", "do": [{"hold": "release"}, {"say": "Released."}]},
        {"when": "status", "do": [
            {"mcp": {"tool": "tell", "arguments": {"text": TOLD}}},
            {"say": "Told the user."}]},
        {"when": "long note", "do": [
            {"mcp": {"tool": "tell", "arguments": {"text": note}}},
            {"say": "Told the user."}]},
    ]})
}

fn user() -> User {
    let user = User::with_fake_agent();
    user.fake_script(script());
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

fn idle(user: &User, id: &str) -> bool {
    user.call("agent.show", json!({"agent": id})).unwrap()["agent"]["state"] == "idle"
}

/// A session the user started in a throwaway project, its first turn ended.
fn lead(user: &User) -> String {
    let folder = user.path("work/app");
    user.git_init(&folder);
    std::fs::write(folder.join("README.md"), "app\n").unwrap();
    user.git(&folder, &["add", "."]);
    user.git(&folder, &["commit", "--quiet", "-m", "start"]);
    user.call("project.add", json!({"folder": folder, "name": "app"}))
        .unwrap();
    let answer = user
        .call("agent.run", json!({"project": "app", "message": MINE}))
        .unwrap();
    let id = answer["agent"]["id"].as_str().unwrap().to_owned();
    eventually("the lead's first turn", || idle(user, &id));
    id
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
    // Under the kit's root, which holds the window's text selection, as the real window is.
    let mut built = None;
    let (_, cx) = cx.add_window_view(|window, cx| {
        let shell = cx.new(|cx| Shell::new_polled(connect, window, cx));
        built = Some(shell.clone());
        Root::new(shell, window, cx)
    });
    let shell = built.unwrap();
    cx.simulate_resize(size(px(1440.), px(800.)));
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

fn settle(cx: &mut VisualTestContext) {
    for _ in 0..40 {
        cx.executor().advance_clock(Duration::from_millis(16));
        cx.update(|window, cx| window.simulate_next_frame(cx));
        cx.run_until_parked();
    }
}

fn has(id: impl Into<gpui_kit::ElementId>, cx: &mut VisualTestContext) -> bool {
    let id = id.into();
    cx.update(|window, _| window.try_find(id).is_some_and(|found| found.visible()))
}

fn page_of(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> Option<Entity<SessionPage>> {
    shell.read_with(cx, |s, cx| s.main().read(cx).session_page().cloned())
}

fn reply_of(shell: &Entity<Shell>, id: &str, cx: &mut VisualTestContext) -> Entity<Reply> {
    shell.read_with(cx, |s, _| s.reply_of(id).cloned().expect("a composer"))
}

/// The row of the first block that matches, in the conversation shown.
fn row(
    page: &Entity<SessionPage>,
    cx: &mut VisualTestContext,
    matches: impl Fn(&Block) -> bool,
) -> Option<usize> {
    page.read_with(cx, |page, cx| {
        page.conversation()
            .read(cx)
            .blocks()
            .iter()
            .position(matches)
    })
}

/// Whether the row `at` is drawn inside the conversation's list, in sight.
fn in_sight(page: &Entity<SessionPage>, at: usize, cx: &mut VisualTestContext) -> bool {
    let viewport = page.read_with(cx, |page, cx| page.conversation().read(cx).viewport());
    let id = format!("row-{at}-text-region");
    cx.update(|window, _| {
        window
            .try_find(id)
            .filter(|found| found.visible())
            .is_some_and(|found| {
                let drawn = found.bounds();
                drawn.top() >= viewport.top() - px(1.)
                    && drawn.top() < viewport.bottom()
                    && drawn.bottom() > viewport.top()
            })
    })
}

fn is_reply(block: &Block) -> bool {
    matches!(block, Block::Text { text } if text == REPLY)
}

fn is_mine(block: &Block) -> bool {
    matches!(block, Block::Message { text, .. } if text == MINE)
}

/// Opens the session from its row and waits for its reply.
fn open_session<'a>(
    user: &User,
    agent: &str,
    cx: &'a mut TestAppContext,
) -> (
    Entity<Shell>,
    Entity<SessionPage>,
    &'a mut VisualTestContext,
) {
    let (shell, cx) = window(user, cx);
    open(&shell, agent, cx, is_reply);
    let page = page_of(&shell, cx).unwrap();
    (shell, page, cx)
}

fn open(shell: &Entity<Shell>, agent: &str, cx: &mut VisualTestContext, shows: fn(&Block) -> bool) {
    until(shell, cx, "the session is in the tree", |cx| {
        has(session_id(agent), cx)
    });
    settle(cx);
    cx.update(|window, cx| window.click(session_id(agent), cx));
    until(
        shell,
        cx,
        "the session's page shows its conversation",
        |cx| {
            page_of(shell, cx).is_some_and(|page| {
                page.read_with(cx, |page, _| page.id() == agent)
                    && row(&page, cx, shows).is_some()
                    && page.read_with(cx, |page, _| page.reply().is_some())
            }) && shell.read_with(cx, |s, _| s.reply_of(agent).is_some())
        },
    );
    settle(cx);
}

/// Selects the whole text of the row the block `matches` is, as `Ctrl+A` over it does.
fn select(page: &Entity<SessionPage>, cx: &mut VisualTestContext, matches: fn(&Block) -> bool) {
    let at = row(page, cx, matches).expect("the row is shown");
    let row = page.read_with(cx, |page, cx| {
        page.conversation().read(cx).rows()[at].clone()
    });
    row.update(cx, |row, cx| row.select_all(cx));
    settle(cx);
}

/// `Ctrl+Shift+Q`, with the caret where it is.
fn quote_keys(cx: &mut VisualTestContext) {
    cx.simulate_keystrokes("ctrl-shift-q");
    settle(cx);
}

fn quoted(reply: &Entity<Reply>, cx: &mut VisualTestContext) -> Vec<flottille_protocol::Quote> {
    reply.read_with(cx, |reply, cx| reply.quoted(cx))
}

/// Types `text` in the composer's field, where its caret is.
fn type_in(text: &str, cx: &mut VisualTestContext) {
    cx.simulate_input(text);
    settle(cx);
}

/// The field's text and chips, a chip as `[<label> <detail>]`.
fn field_reads(reply: &Entity<Reply>, cx: &mut VisualTestContext) -> String {
    reply.read_with(cx, |reply, cx| {
        reply
            .tokens()
            .read(cx)
            .value(cx)
            .iter()
            .map(|piece| match piece {
                gpui_design_system::Piece::Text(text) => text.to_string(),
                gpui_design_system::Piece::Token(token) => match &token.look.detail {
                    Some(detail) => format!("[{} {detail}]", token.look.label),
                    None => format!("[{}]", token.look.label),
                },
            })
            .collect()
    })
}

/// The caret of the composer's field, in bytes of its text (a chip is its label).
fn caret(reply: &Entity<Reply>, cx: &mut VisualTestContext) -> usize {
    reply.read_with(cx, |reply, cx| reply.field().read(cx).cursor())
}

fn field_focused(reply: &Entity<Reply>, cx: &mut VisualTestContext) -> bool {
    let focus = reply.read_with(cx, |reply, cx| reply.field().read(cx).focus_handle(cx));
    cx.update(|window, _| focus.is_focused(window))
}

/// The remove button of the chip of the quote `key`.
fn remove_of(key: u64) -> String {
    format!("reply-text-quote-{key}-remove")
}

/// The texts of the prompts the fake agent received, in order.
fn prompts(user: &User) -> Vec<String> {
    user.received_requests("session/prompt")
        .iter()
        .filter_map(|p| p["params"]["prompt"][0]["text"].as_str().map(str::to_owned))
        .collect()
}

#[gpui_kit::test]
fn selecting_a_passage_of_an_agent_message_offers_quote_and_makes_a_chip(cx: &mut TestAppContext) {
    let user = user();
    let lead = lead(&user);
    let (shell, page, cx) = open_session(&user, &lead, cx);
    let at = row(&page, cx, is_reply).unwrap();
    let region = cx.update(|window, _| window.find(format!("row-{at}-text-region")).bounds());
    assert!(!has(QUOTE_ID, cx), "nothing selected, no Quote");

    // A drag along the reply's line selects a part of it; Quote stands where it ended.
    let none = Modifiers::default();
    let pressed = point(region.origin.x + px(20.), region.origin.y + px(8.));
    let released = point(region.origin.x + px(260.), pressed.y);
    cx.simulate_mouse_move(pressed, None, none);
    settle(cx);
    cx.simulate_mouse_down(pressed, MouseButton::Left, none);
    for step in 1..=10 {
        let to = pressed + (released - pressed) * (step as f32 / 10.);
        cx.simulate_mouse_move(to, MouseButton::Left, none);
        settle(cx);
    }
    cx.simulate_mouse_up(released, MouseButton::Left, none);
    cx.executor().advance_clock(Duration::from_millis(40));
    cx.update(|window, cx| window.simulate_next_frame(cx));
    let fading = seen(QUOTE_ID).expect("Quote shows by the selection");
    assert!(fading < 1.0, "it fades in: {fading}");
    settle(cx);
    assert_eq!(seen(QUOTE_ID), Some(1.0));
    let button = cx.update(|window, _| window.find(QUOTE_ID).bounds());
    assert!(
        button.bottom() <= released.y,
        "above where the selection ended: {button:?}"
    );
    assert!(
        (button.center().x - released.x).abs() < px(2.),
        "centred on it: {button:?}"
    );
    assert_eq!(
        cx.update(|window, cx| window.simulate_next_frame(cx)),
        0,
        "at rest"
    );

    let reply = reply_of(&shell, &lead, cx);
    // Something typed already, the caret after it: the chip goes there.
    reply.update_in(cx, |reply, window, cx| {
        reply.tokens().update(cx, |field, cx| {
            field
                .set_value(
                    [gpui_design_system::Piece::Text("About this: ".into())],
                    window,
                    cx,
                )
                .unwrap()
        });
        reply
            .field()
            .update(cx, |field, cx| field.set_selected_range(12..12, cx));
    });
    settle(cx);
    cx.update(|window, cx| window.click(format!("{QUOTE_ID}-button"), cx));
    settle(cx);
    let quotes = quoted(&reply, cx);
    assert_eq!(quotes.len(), 1, "a quote in the composer");
    assert!(
        !quotes[0].text.is_empty() && REPLY.contains(&quotes[0].text),
        "the passage selected: {:?}",
        quotes[0].text
    );
    let source = page.read_with(cx, |page, cx| page.conversation().read(cx).seq_of(at));
    assert_eq!(
        quotes[0]
            .from
            .as_ref()
            .map(|from| (from.agent.as_str(), from.seq)),
        Some((lead.as_str(), source)),
        "where it was written, for the window alone"
    );
    let first: Vec<&str> = quotes[0].text.split_whitespace().take(3).collect();
    assert_eq!(
        field_reads(&reply, cx),
        format!("About this: [Quote 1 «{}…»]", first.join(" ")),
        "a chip in the field, at the caret"
    );
    assert!(!has("quote-0-line", cx), "no bar above the field");
    let selected = page.read_with(cx, |page, cx| {
        page.conversation().read(cx).selected_passage(cx)
    });
    assert_eq!(selected, None, "the selection is cleared");
    assert!(field_focused(&reply, cx), "the field has the caret");
    assert_eq!(
        caret(&reply, cx),
        "About this: Quote 1".len(),
        "right after the chip"
    );
    type_in(" 8080", cx);
    assert_eq!(
        field_reads(&reply, cx),
        format!("About this: [Quote 1 «{}…»] 8080", first.join(" ")),
        "what is typed goes after the chip"
    );
    settle(cx);
    assert!(!has(QUOTE_ID, cx), "Quote went with the selection");
    assert_eq!(
        cx.update(|window, cx| window.simulate_next_frame(cx)),
        0,
        "at rest"
    );
}

#[gpui_kit::test]
fn ctrl_shift_q_quotes_the_selection(cx: &mut TestAppContext) {
    let user = user();
    let lead = lead(&user);
    let (shell, page, cx) = open_session(&user, &lead, cx);
    quote_keys(cx);
    let reply = reply_of(&shell, &lead, cx);
    assert!(
        quoted(&reply, cx).is_empty(),
        "nothing selected, nothing quoted"
    );
    select(&page, cx, is_reply);
    quote_keys(cx);
    let quotes = quoted(&reply, cx);
    assert_eq!(
        quotes.iter().map(|q| q.text.as_str()).collect::<Vec<_>>(),
        [REPLY]
    );
}

#[gpui_kit::test]
fn two_quotes_are_numbered_and_each_unfolds_in_the_field(cx: &mut TestAppContext) {
    let user = user();
    let lead = lead(&user);
    let (shell, page, cx) = open_session(&user, &lead, cx);
    select(&page, cx, is_reply);
    cx.simulate_keystrokes("ctrl-shift-q");
    cx.executor().advance_clock(ENTER / 3);
    cx.update(|window, cx| window.simulate_next_frame(cx));
    let reply = reply_of(&shell, &lead, cx);
    // The keys are the window's own, counted across its composers: read, never assumed.
    let first = reply.read_with(cx, |reply, _| reply.quote_keys())[0];
    let chip = || gpui_kit::ElementId::Name(format!("reply-text-quote-{first}-0").into());
    let part = seen(chip()).expect("the chip is drawn in the field");
    assert!(0.0 < part && part < 1.0, "it unfolds: {part}");
    settle(cx);
    assert_eq!(seen(chip()), Some(1.0));
    select(&page, cx, is_mine);
    quote_keys(cx);
    assert_eq!(
        field_reads(&reply, cx),
        "[Quote 1 «Which port should…»][Quote 2 «lead the work…»]",
        "numbered in the order of the field"
    );
    let keys = reply.read_with(cx, |reply, _| reply.quote_keys());
    assert_eq!(keys.len(), 2);
    assert_eq!(keys[0], first, "in the order of the field");
}

#[gpui_kit::test]
fn a_draft_and_a_message_taken_back_keep_the_places_of_their_chips(cx: &mut TestAppContext) {
    let user = user();
    let lead = lead(&user);
    user.call(
        "draft.set",
        json!({"kind": "session", "target": lead,
            "text": "I agree with [Quote 1] but not [Quote 2].", "quotes": [
            {"text": REPLY, "from": {"agent": lead, "seq": 3}}, {"text": MINE}
        ]}),
    )
    .unwrap();
    let (shell, page, cx) = open_session(&user, &lead, cx);
    let reply = reply_of(&shell, &lead, cx);
    until(&shell, cx, "the draft is read", |cx| {
        reply.read_with(cx, |reply, cx| reply.quoted(cx).len() == 2)
    });
    settle(cx);
    let reads = "I agree with [Quote 1 «Which port should…»] but not [Quote 2 «lead the work…»].";
    assert_eq!(field_reads(&reply, cx), reads, "each chip where it stood");

    // Sent while a turn runs, then taken back: the chips come back where they were.
    user.call("agent.send", json!({"agent": lead, "message": "hold on"}))
        .unwrap();
    until(&shell, cx, "the turn runs", |cx| {
        reply.read_with(cx, |r, _| r.is_running())
    });
    reply.update_in(cx, |reply, window, cx| reply.send(window, cx));
    until(&shell, cx, "the message waits", |cx| {
        page.read_with(cx, |page, cx| {
            page.queued()
                .read(cx)
                .messages()
                .iter()
                .any(|m| m.quotes.len() == 2)
        })
    });
    settle(cx);
    let delivery = page.read_with(cx, |page, cx| {
        page.queued()
            .read(cx)
            .messages()
            .iter()
            .find(|m| m.quotes.len() == 2)
            .map(|m| m.delivery.clone())
            .unwrap()
    });
    let waiting = page.read_with(cx, |page, cx| {
        page.queued()
            .read(cx)
            .messages()
            .iter()
            .find(|m| m.delivery == delivery)
            .map(|m| m.text.clone())
            .unwrap()
    });
    assert_eq!(
        waiting, "I agree with [Quote 1] but not [Quote 2].",
        "the waiting message keeps its chips where they stand"
    );
    assert!(!has(format!("queued-{delivery}-quote-0"), cx));
    page.update(cx, |page, cx| {
        page.queued()
            .update(cx, |q, cx| q.unqueue(&delivery, true, cx))
    });
    until(&shell, cx, "the message is back in the composer", |cx| {
        reply.read_with(cx, |reply, cx| reply.quoted(cx).len() == 2)
    });
    settle(cx);
    assert_eq!(
        field_reads(&reply, cx),
        reads,
        "taken back, each chip where it stood"
    );
    std::fs::write(user.path("fake/release"), "").unwrap();
}

/// The prompt the fake agent received last, its parts as they came: `text:<text>`, `image`.
fn last_parts(user: &User) -> Vec<String> {
    let prompt =
        user.received_requests("session/prompt").last().unwrap()["params"]["prompt"].clone();
    prompt
        .as_array()
        .unwrap()
        .iter()
        .map(|part| match part["type"].as_str() {
            Some("text") => format!("text:{}", part["text"].as_str().unwrap_or_default()),
            Some(other) => other.to_owned(),
            None => String::new(),
        })
        .collect()
}

/// The user's message the conversation shows that quotes, and where it is.
fn quoting(page: &Entity<SessionPage>, cx: &mut VisualTestContext) -> Option<(usize, Block)> {
    page.read_with(cx, |page, cx| {
        page.conversation()
            .read(cx)
            .blocks()
            .iter()
            .enumerate()
            .find(|(_, block)| matches!(block, Block::Message { quotes, .. } if !quotes.is_empty()))
            .map(|(at, block)| (at, block.clone()))
    })
}

/// The chip `n` (from 0) of the message shown in row `at`.
fn message_chip(at: usize, n: u64) -> gpui_kit::ElementId {
    gpui_kit::ElementId::NamedInteger(format!("row-{at}-message-tokens-token").into(), n)
}

#[gpui_kit::test]
fn the_agent_reads_words_and_quotes_in_the_order_they_were_written(cx: &mut TestAppContext) {
    let user = user();
    let lead = lead(&user);
    let (shell, page, cx) = open_session(&user, &lead, cx);
    cx.update(|window, cx| window.click("reply-field", cx));
    type_in("I agree with ", cx);
    select(&page, cx, is_reply);
    quote_keys(cx);
    type_in(" but not with ", cx);
    select(&page, cx, is_mine);
    quote_keys(cx);
    type_in(", because it is slow", cx);
    let reply = reply_of(&shell, &lead, cx);
    assert_eq!(
        reply.read_with(cx, |reply, cx| reply.message_text(cx)),
        "I agree with [Quote 1] but not with [Quote 2], because it is slow",
        "each chip is its marker where it stands"
    );
    reply.update_in(cx, |reply, window, cx| reply.send(window, cx));

    let expected = format!(
        "[flottille:user]\nI agree with\n> {REPLY}\n\nbut not with\n> {MINE}\n\n, because it is slow"
    );
    eventually("the agent reads it in its order", || {
        prompts(&user).contains(&expected)
    });
    until(&shell, cx, "the message is recorded", |cx| {
        quoting(&page, cx).is_some_and(
            |(_, block)| matches!(block, Block::Message { quotes, .. } if quotes.len() == 2),
        ) && reply.read_with(cx, |reply, _| !reply.is_sending())
    });
    settle(cx);
    let (at, block) = quoting(&page, cx).unwrap();
    let Block::Message { text, .. } = block else {
        unreachable!()
    };
    assert_eq!(
        text, "I agree with [Quote 1] but not with [Quote 2], because it is slow",
        "what the user wrote"
    );
    cx.update(|window, _| {
        assert_eq!(window.find(message_chip(at, 0)).label(), Some("Quote 1"));
        assert_eq!(window.find(message_chip(at, 1)).label(), Some("Quote 2"));
    });
    assert!(
        !has(format!("row-{at}-quote-0"), cx),
        "no block above the words: each quote is a chip where it was put"
    );
    assert_eq!(field_reads(&reply, cx), "", "its chips went with it");
}

#[gpui_kit::test]
fn a_quote_marker_typed_by_hand_stays_text(cx: &mut TestAppContext) {
    let user = user();
    let lead = lead(&user);
    let (shell, page, cx) = open_session(&user, &lead, cx);
    cx.update(|window, cx| window.click("reply-field", cx));
    type_in("see [Quote 1] here ", cx);
    select(&page, cx, is_reply);
    quote_keys(cx);
    let reply = reply_of(&shell, &lead, cx);
    assert_eq!(
        reply.read_with(cx, |reply, cx| reply.message_text(cx)),
        "see [\u{2060}Quote 1] here [Quote 1]",
        "the typed one is made text, the chip is the marker"
    );
    reply.update_in(cx, |reply, window, cx| reply.send(window, cx));
    let expected = format!("[flottille:user]\nsee [\u{2060}Quote 1] here\n> {REPLY}");
    eventually("the typed words stay words", || {
        prompts(&user).contains(&expected)
    });
}

#[gpui_kit::test]
fn a_command_after_a_chip_is_a_command(cx: &mut TestAppContext) {
    let user = user();
    let lead = lead(&user);
    user.call(
        "command.add",
        json!({"project": "app", "name": "ship", "description": "Ship it",
            "instructions": "Push the branch, then open its pull request."}),
    )
    .unwrap();
    let (shell, page, cx) = open_session(&user, &lead, cx);
    let reply = reply_of(&shell, &lead, cx);
    until(&shell, cx, "the composer knows the commands", |cx| {
        reply.read_with(cx, |r, _| r.knows_commands())
    });
    select(&page, cx, is_reply);
    quote_keys(cx);
    type_in(" then /ship ", cx);
    reply.update_in(cx, |reply, window, cx| reply.send(window, cx));
    eventually("the agent got the message", || {
        prompts(&user).iter().any(|p| p.contains("[command ship]"))
    });
    let sent = prompts(&user)
        .into_iter()
        .find(|p| p.contains("[command ship]"))
        .unwrap();
    // The command's instructions come first, as for any command; then the message as written,
    // the passage where its chip was and the command where it was typed.
    assert!(sent.contains("Push the branch"), "{sent}");
    assert!(
        sent.ends_with(&format!("> {REPLY}\n\nthen [command ship]")),
        "the passage, then the command, in their order: {sent}"
    );
}

#[gpui_kit::test]
fn a_picture_and_a_large_paste_after_a_chip_go_where_they_were_put(cx: &mut TestAppContext) {
    let user = user();
    let lead = lead(&user);
    let (shell, page, cx) = open_session(&user, &lead, cx);
    select(&page, cx, is_reply);
    quote_keys(cx);
    type_in(" see ", cx);
    let reply = reply_of(&shell, &lead, cx);
    let png = {
        let mut bytes = Vec::new();
        let image = image::RgbaImage::from_pixel(4, 4, image::Rgba([200, 30, 30, 255]));
        image
            .write_to(
                &mut std::io::Cursor::new(&mut bytes),
                image::ImageFormat::Png,
            )
            .unwrap();
        bytes
    };
    reply.update_in(cx, |reply, _, cx| {
        reply.attach(
            gpui_kit::Image::from_bytes(gpui_kit::ImageFormat::Png, png),
            cx,
        )
    });
    settle(cx);
    type_in(" and ", cx);
    let big = "line of the build log\n".repeat(2000);
    reply.update_in(cx, |reply, _, cx| reply.attach_text(big, cx));
    settle(cx);
    assert_eq!(
        reply.read_with(cx, |reply, cx| reply.message_text(cx)),
        "[Quote 1] see [Image 1: image.png] and [Pasted text 1: pasted-text.txt]"
    );
    reply.update_in(cx, |reply, window, cx| reply.send(window, cx));
    eventually("the agent got the message", || {
        prompts(&user).iter().any(|p| p.contains("pasted-text"))
            || user
                .received_requests("session/prompt")
                .last()
                .is_some_and(|p| p.to_string().contains("pasted-text"))
    });
    let parts = last_parts(&user);
    assert!(
        parts[0].starts_with(&format!("text:[flottille:user]\n> {REPLY}\n\nsee")),
        "the passage first, where its chip was: {parts:?}"
    );
    assert_eq!(parts.get(1).map(String::as_str), Some("image"), "{parts:?}");
    assert!(
        parts[2].contains("pasted-text.txt") && parts[2].contains("read it at"),
        "the large paste where it was put, with its path: {parts:?}"
    );
}

/// Copies all the composer's field holds, as Ctrl+A then Ctrl+C in it do.
fn copy_field(cx: &mut VisualTestContext) {
    cx.update(|window, cx| window.click("reply-field", cx));
    cx.simulate_keystrokes("ctrl-a ctrl-c");
    settle(cx);
}

#[gpui_kit::test]
fn a_chip_pasted_in_another_session_quotes_its_passage(cx: &mut TestAppContext) {
    let user = user();
    let lead = lead(&user);
    let other = user
        .call("agent.run", json!({"project": "app", "message": "another"}))
        .unwrap()["agent"]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    eventually("the other session's turn", || idle(&user, &other));
    let (shell, page, cx) = open_session(&user, &lead, cx);
    select(&page, cx, is_reply);
    quote_keys(cx);
    copy_field(cx);

    open(&shell, &other, cx, |_| true);
    cx.update(|window, cx| window.click("reply-field", cx));
    cx.simulate_keystrokes("ctrl-v");
    settle(cx);
    let there = reply_of(&shell, &other, cx);
    assert_eq!(
        quoted(&there, cx)
            .iter()
            .map(|q| q.text.as_str())
            .collect::<Vec<_>>(),
        [REPLY],
        "the passage came with its chip"
    );
    type_in(" here too", cx);
    there.update_in(cx, |reply, window, cx| reply.send(window, cx));
    let expected = format!("[flottille:user]\n> {REPLY}\n\nhere too");
    eventually("the other session reads the passage", || {
        prompts(&user).contains(&expected)
    });
}

#[gpui_kit::test]
fn a_chip_pasted_after_its_message_was_sent_still_quotes_its_passage(cx: &mut TestAppContext) {
    let user = user();
    let lead = lead(&user);
    let (shell, page, cx) = open_session(&user, &lead, cx);
    select(&page, cx, is_reply);
    quote_keys(cx);
    copy_field(cx);
    let reply = reply_of(&shell, &lead, cx);
    reply.update_in(cx, |reply, window, cx| reply.send(window, cx));
    until(&shell, cx, "the composer is empty again", |cx| {
        reply.read_with(cx, |reply, cx| {
            !reply.is_sending() && reply.quoted(cx).is_empty()
        })
    });
    eventually("its turn", || idle(&user, &lead));

    cx.update(|window, cx| window.click("reply-field", cx));
    cx.simulate_keystrokes("ctrl-v");
    settle(cx);
    type_in(" again", cx);
    assert_eq!(
        quoted(&reply, cx).len(),
        1,
        "the chip pasted is a quote again"
    );
    reply.update_in(cx, |reply, window, cx| reply.send(window, cx));
    let expected = format!("[flottille:user]\n> {REPLY}\n\nagain");
    eventually("the passage again", || prompts(&user).contains(&expected));
}

#[gpui_kit::test]
fn a_chip_pasted_in_the_new_session_composer_is_its_words(cx: &mut TestAppContext) {
    let user = user();
    let lead = lead(&user);
    let (shell, page, cx) = open_session(&user, &lead, cx);
    select(&page, cx, is_reply);
    quote_keys(cx);
    type_in(" check this", cx);
    copy_field(cx);

    shell.update_in(cx, |s, window, cx| {
        s.open(
            flottille_window::shell::Selection::Project("app".into()),
            window,
            cx,
        )
    });
    until(&shell, cx, "the project's composer", |cx| {
        shell.read_with(cx, |s, _| s.composer_of("app").is_some())
    });
    shell.update_in(cx, |s, window, cx| s.new_session_in("app", window, cx));
    settle(cx);
    let composer = shell.read_with(cx, |s, _| s.composer_of("app").cloned().unwrap());
    let focus = composer.read_with(cx, |c, cx| c.field().read(cx).focus_handle(cx));
    cx.update(|window, cx| window.focus(&focus, cx));
    cx.simulate_keystrokes("ctrl-v");
    settle(cx);
    let before = prompts(&user).len();
    composer.update_in(cx, |c, window, cx| c.send(window, cx));
    eventually("the new session's first message", || {
        prompts(&user).len() > before
    });
    let first = prompts(&user).last().cloned().unwrap();
    assert!(
        first.contains("Quote 1 check this"),
        "the chip's own words, nothing lost: {first:?}"
    );
    assert!(
        !first.chars().any(|c| c.is_control() && c != '\n'),
        "no raw mark: {first:?}"
    );
}

#[gpui_kit::test]
fn removing_a_chip_removes_its_quote_from_what_is_sent(cx: &mut TestAppContext) {
    let user = user();
    let lead = lead(&user);
    let (shell, page, cx) = open_session(&user, &lead, cx);
    select(&page, cx, is_reply);
    quote_keys(cx);
    select(&page, cx, is_mine);
    quote_keys(cx);
    let reply = reply_of(&shell, &lead, cx);
    let keys = reply.read_with(cx, |reply, _| reply.quote_keys());

    // Its ×: it folds away, and the one after it is Quote 1 now.
    cx.update(|window, cx| window.click(remove_of(keys[0]), cx));
    cx.executor().advance_clock(PANEL / 3);
    cx.update(|window, cx| window.simulate_next_frame(cx));
    let part = seen(gpui_kit::ElementId::Name(
        format!("reply-text-quote-{}-0", keys[0]).into(),
    ))
    .unwrap();
    assert!(0.0 < part && part < 1.0, "it folds away: {part}");
    settle(cx);
    assert_eq!(field_reads(&reply, cx), "[Quote 1 «lead the work…»]");
    assert_eq!(quoted(&reply, cx).len(), 1);

    // Backspace over the other: no quote is left.
    cx.update(|window, cx| window.click("reply-field", cx));
    cx.simulate_keystrokes("end backspace");
    settle(cx);
    assert!(quoted(&reply, cx).is_empty(), "Backspace takes it away");

    // Undo brings it back, quoted again.
    cx.simulate_keystrokes("ctrl-z");
    settle(cx);
    assert_eq!(quoted(&reply, cx).len(), 1, "an undo brings it back");
    assert_eq!(quoted(&reply, cx)[0].text, MINE);
    // Written after the chip: the agent reads the words in the order they stand.
    cx.simulate_keystrokes("end");
    type_in(" and restart it", cx);
    assert_eq!(
        reply.read_with(cx, |reply, cx| reply.message_text(cx)),
        "[Quote 1] and restart it"
    );
    reply.update_in(cx, |reply, window, cx| reply.send(window, cx));
    let expected = format!("[flottille:user]\n> {MINE}\n\nand restart it");
    let deadline = Instant::now() + Duration::from_secs(20);
    while !prompts(&user).contains(&expected) {
        assert!(
            Instant::now() < deadline,
            "the one left never reached the agent: {:?}",
            prompts(&user)
        );
        std::thread::sleep(Duration::from_millis(50));
    }
}

#[gpui_kit::test]
fn a_quote_alone_is_sent_as_its_passage(cx: &mut TestAppContext) {
    let user = user();
    let lead = lead(&user);
    let (shell, page, cx) = open_session(&user, &lead, cx);
    select(&page, cx, is_reply);
    quote_keys(cx);
    let reply = reply_of(&shell, &lead, cx);
    reply.update_in(cx, |reply, window, cx| reply.send(window, cx));
    let expected = format!("[flottille:user]\n> {REPLY}");
    eventually("the quote alone reaches the agent", || {
        prompts(&user).contains(&expected)
    });
}

#[gpui_kit::test]
fn an_old_message_with_an_answer_is_read_and_shown_as_before(cx: &mut TestAppContext) {
    let user = user();
    let lead = lead(&user);
    // As an older window sends it: no marker, the answer beside the passage.
    user.call(
        "agent.send",
        json!({"agent": lead, "message": "and this", "quotes": [
            {"text": REPLY, "answer": "8080"}
        ]}),
    )
    .unwrap();
    let expected = format!("[flottille:user]\n> {REPLY}\n\n8080\n\nand this");
    eventually("read as before", || prompts(&user).contains(&expected));
    eventually("its turn", || idle(&user, &lead));
    let (shell, cx) = window(&user, cx);
    let is_sent =
        |block: &Block| matches!(block, Block::Message { quotes, .. } if !quotes.is_empty());
    open(&shell, &lead, cx, is_sent);
    let page = page_of(&shell, cx).unwrap();
    let at = row(&page, cx, is_sent).unwrap();
    assert!(
        has(format!("row-{at}-quote-0"), cx),
        "its block above the words"
    );
    assert!(
        has(format!("row-{at}-quote-0-answer"), cx),
        "its answer under it"
    );
}

#[gpui_kit::test]
fn the_sent_message_draws_its_quotes_and_a_click_shows_where_one_was_written(
    cx: &mut TestAppContext,
) {
    let user = user();
    let lead = lead(&user);
    // A long answer after the reply: the reply is out of sight once the window opens.
    user.call(
        "agent.send",
        json!({"agent": lead, "message": "write long"}),
    )
    .unwrap();
    eventually("the long answer", || {
        prompts(&user).len() == 2 && idle(&user, &lead)
    });
    let (shell, page, cx) = open_session(&user, &lead, cx);
    let source = row(&page, cx, is_reply).unwrap();
    cx.update(|window, cx| window.click("reply-field", cx));
    type_in("and restart it ", cx);
    select(&page, cx, is_reply);
    quote_keys(cx);
    type_in("8080", cx);
    let reply = reply_of(&shell, &lead, cx);
    reply.update_in(cx, |reply, window, cx| reply.send(window, cx));
    let is_sent = |block: &Block| {
        matches!(block, Block::Message { text, quotes, .. }
            if text == "and restart it [Quote 1]8080" && quotes.len() == 1)
    };
    until(&shell, cx, "the message is recorded with its quote", |cx| {
        row(&page, cx, is_sent).is_some()
    });
    settle(cx);
    let sent = row(&page, cx, is_sent).unwrap();
    cx.update(|window, _| {
        assert_eq!(
            window.find(message_chip(sent, 0)).label(),
            Some("Quote 1"),
            "the quote is a chip where it was put"
        );
    });
    assert!(!in_sight(&page, source, cx), "the reply is out of sight");

    cx.update(|window, cx| window.click(message_chip(sent, 0), cx));
    cx.executor().advance_clock(Duration::from_millis(16));
    cx.update(|window, cx| window.simulate_next_frame(cx));
    let lit = format!("row-{source}-lit");
    assert!(has(lit.clone(), cx), "the source lights up");
    let is_lit = |cx: &mut VisualTestContext| {
        page.read_with(cx, |page, cx| {
            page.conversation().read(cx).rows()[source]
                .read(cx)
                .is_lit()
        })
    };
    assert!(is_lit(cx));
    assert!(
        cx.update(|window, cx| window.simulate_next_frame(cx)) > 0,
        "the list glides and the light fades in"
    );
    settle(cx);
    assert!(in_sight(&page, source, cx), "the list went to the reply");
    // The light fades away by itself.
    for _ in 0..200 {
        cx.executor().advance_clock(Duration::from_millis(16));
        cx.update(|window, cx| window.simulate_next_frame(cx));
        cx.run_until_parked();
    }
    assert!(!is_lit(cx));
    assert!(!has(lit.clone(), cx), "the light faded away");
    assert_eq!(
        cx.update(|window, cx| window.simulate_next_frame(cx)),
        0,
        "at rest"
    );
}

#[gpui_kit::test]
fn a_quote_of_a_message_no_longer_loaded_opens_it(cx: &mut TestAppContext) {
    let user = user();
    let lead = lead(&user);
    // The reply's event, before more than a page of events.
    let events = user.call("agent.show", json!({"agent": lead})).unwrap()["events"].clone();
    let seq = events
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e.to_string().contains("Which port should"))
        .and_then(|e| e["seq"].as_u64())
        .expect("the reply's event");
    user.call(
        "agent.send",
        json!({"agent": lead, "message": "write a lot"}),
    )
    .unwrap();
    eventually("the long turn", || {
        prompts(&user).len() == 2 && idle(&user, &lead)
    });
    user.call(
        "agent.send",
        json!({"agent": lead, "message": "and this", "quotes": [
            {"text": REPLY, "answer": "8080", "from": {"agent": lead, "seq": seq}}
        ]}),
    )
    .unwrap();
    eventually("the quoted message", || {
        prompts(&user).len() == 3 && idle(&user, &lead)
    });

    let (shell, cx) = window(&user, cx);
    let is_sent =
        |block: &Block| matches!(block, Block::Message { quotes, .. } if !quotes.is_empty());
    open(&shell, &lead, cx, is_sent);
    let page = page_of(&shell, cx).unwrap();
    assert_eq!(
        row(&page, cx, is_reply),
        None,
        "the reply is on an earlier page"
    );
    let sent = row(&page, cx, is_sent).unwrap();
    cx.update(|window, cx| window.click(format!("row-{sent}-quote-0"), cx));
    until(&shell, cx, "the reply is read and lit", |cx| {
        row(&page, cx, is_reply).is_some_and(|at| {
            page.read_with(cx, |page, cx| {
                page.conversation().read(cx).rows()[at].read(cx).is_lit()
            })
        })
    });
    settle(cx);
    let at = row(&page, cx, is_reply).unwrap();
    assert!(in_sight(&page, at, cx), "the list went to the reply");
}

#[gpui_kit::test]
fn a_quote_whose_agent_is_gone_says_so(cx: &mut TestAppContext) {
    let user = user();
    let lead = lead(&user);
    user.call(
        "agent.send",
        json!({"agent": lead, "message": "and this", "quotes": [
            {"text": "From a session that ended", "from": {"agent": "0123456789ab", "seq": 3}}
        ]}),
    )
    .unwrap();
    eventually("the quoted message", || {
        prompts(&user).len() == 2 && idle(&user, &lead)
    });
    let (shell, cx) = window(&user, cx);
    let is_sent =
        |block: &Block| matches!(block, Block::Message { quotes, .. } if !quotes.is_empty());
    open(&shell, &lead, cx, is_sent);
    let page = page_of(&shell, cx).unwrap();
    let sent = row(&page, cx, is_sent).unwrap();
    cx.update(|window, cx| window.click(format!("row-{sent}-quote-0"), cx));
    until(&shell, cx, "the toast says the message is gone", |cx| {
        shell.read_with(cx, |s, cx| {
            s.toasts()
                .read(cx)
                .toasts()
                .any(|toast| toast.title() == flottille_window::session::QUOTED_GONE)
        })
    });
}

#[gpui_kit::test]
fn ctrl_shift_q_waits_while_a_dialog_is_open(cx: &mut TestAppContext) {
    let user = user();
    let lead = lead(&user);
    let (shell, page, cx) = open_session(&user, &lead, cx);
    select(&page, cx, is_reply);
    // The quick switcher, a dialog over the page, holds the keys.
    cx.simulate_keystrokes("ctrl-k");
    settle(cx);
    quote_keys(cx);
    let reply = reply_of(&shell, &lead, cx);
    assert!(
        quoted(&reply, cx).is_empty(),
        "nothing quoted under the dialog"
    );
    cx.simulate_keystrokes("escape");
    settle(cx);
    quote_keys(cx);
    assert_eq!(quoted(&reply, cx).len(), 1, "quoted once it is closed");
}

#[gpui_kit::test]
fn a_waiting_message_draws_its_quotes(cx: &mut TestAppContext) {
    let user = user();
    let lead = lead(&user);
    let (shell, page, cx) = open_session(&user, &lead, cx);
    user.call("agent.send", json!({"agent": lead, "message": "hold on"}))
        .unwrap();
    let reply = reply_of(&shell, &lead, cx);
    until(&shell, cx, "the turn runs", |cx| {
        reply.read_with(cx, |r, _| r.is_running())
    });
    // A message made of quotes alone waits under the conversation.
    let sent = user
        .call(
            "agent.send",
            json!({"agent": lead, "message": "", "quotes": [
                {"text": REPLY, "answer": "8080"}, {"text": MINE}
            ]}),
        )
        .unwrap();
    let delivery = sent["delivery"].as_str().unwrap().to_owned();
    until(&shell, cx, "the message waits with its quotes", |cx| {
        page.read_with(cx, |page, cx| {
            page.queued()
                .read(cx)
                .messages()
                .iter()
                .any(|m| m.quotes.len() == 2)
        })
    });
    settle(cx);
    until(&shell, cx, "the waiting message shows its quotes", |cx| {
        has(format!("queued-{delivery}-quote-1"), cx)
    });
    settle(cx);
    cx.update(|window, _| {
        assert_eq!(
            window.find(format!("queued-{delivery}-quote-0")).label(),
            Some(REPLY)
        );
        assert_eq!(
            window
                .find(format!("queued-{delivery}").to_string())
                .label(),
            Some(REPLY),
            "the bubble says its first quote, having no words of its own"
        );
    });
    assert!(has(format!("queued-{delivery}-quote-0-answer"), cx));
    assert!(!has(format!("queued-{delivery}-quote-1-answer"), cx));
    assert!(
        !has(format!("queued-{delivery}-text"), cx),
        "no empty line of text"
    );
    std::fs::write(user.path("fake/release"), "").unwrap();
}

#[gpui_kit::test]
fn a_draft_with_chips_survives_leaving_and_coming_back(cx: &mut TestAppContext) {
    let user = user();
    let lead = lead(&user);
    let other = user
        .call("agent.run", json!({"project": "app", "message": "another"}))
        .unwrap()["agent"]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    eventually("the other session's turn", || idle(&user, &other));
    let (shell, page, cx) = open_session(&user, &lead, cx);
    select(&page, cx, is_reply);
    quote_keys(cx);
    type_in(" 8080", cx);
    let reply = reply_of(&shell, &lead, cx);
    let kept = quoted(&reply, cx);
    let reads = field_reads(&reply, cx);

    // Another session, and back: the chip and its answer are where they were.
    open(&shell, &other, cx, |_| true);
    open(&shell, &lead, cx, is_reply);
    assert_eq!(quoted(&reply_of(&shell, &lead, cx), cx), kept);
    assert_eq!(field_reads(&reply_of(&shell, &lead, cx), cx), reads);
    until(&shell, cx, "the draft is written", |cx| {
        reply_of(&shell, &lead, cx).read_with(cx, |reply, _| reply.drafts_unanswered() == 0)
            && reply_of(&shell, &lead, cx).read_with(cx, |reply, _| reply.drafts_sent() > 0)
    });
    let draft = user
        .call("draft.get", json!({"kind": "session", "target": lead}))
        .unwrap();
    assert_eq!(draft["draft"]["text"], "[Quote 1] 8080", "{draft}");
    assert_eq!(draft["draft"]["quotes"][0]["text"], REPLY, "{draft}");
}

#[gpui_kit::test]
fn a_window_opened_again_finds_the_chips_of_its_draft(cx: &mut TestAppContext) {
    let user = user();
    let lead = lead(&user);
    user.call(
        "draft.set",
        json!({"kind": "session", "target": lead, "text": "half a thought", "quotes": [
            {"text": REPLY, "answer": "8080", "from": {"agent": lead, "seq": 3}},
            {"text": MINE}
        ]}),
    )
    .unwrap();
    let (shell, _, cx) = open_session(&user, &lead, cx);
    let reply = reply_of(&shell, &lead, cx);
    until(&shell, cx, "the draft is read", |cx| {
        reply.read_with(cx, |reply, cx| reply.quoted(cx).len() == 2)
    });
    settle(cx);
    assert_eq!(
        reply.read_with(cx, |reply, cx| reply.message_text(cx)),
        "[Quote 1] 8080\n[Quote 2]\nhalf a thought",
        "an older draft's quotes come first, as the agent read them, each answer after its chip"
    );
    assert_eq!(
        field_reads(&reply, cx),
        "[Quote 1 «Which port should…»] 8080\n[Quote 2 «lead the work…»]\nhalf a thought",
        "each chip with its answer after it, then the words"
    );
    assert_eq!(
        cx.update(|window, cx| window.simulate_next_frame(cx)),
        0,
        "at rest"
    );
}

/// The bot Ada, the default one, once it told the user something: its id.
fn bot_told(user: &User) -> String {
    let folder = user.path("work/app");
    user.git_init(&folder);
    std::fs::write(folder.join("README.md"), "app\n").unwrap();
    user.git(&folder, &["add", "."]);
    user.git(&folder, &["commit", "--quiet", "-m", "start"]);
    user.call("project.add", json!({"folder": folder, "name": "app"}))
        .unwrap();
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

fn is_told(block: &Block) -> bool {
    matches!(block, Block::Text { text } if text == TOLD)
}

/// A drag along the first line of row `at`, from its start: Quote stands where it ended.
fn drag_along(at: usize, cx: &mut VisualTestContext) {
    let region = cx.update(|window, _| window.find(format!("row-{at}-text-region")).bounds());
    let none = Modifiers::default();
    let pressed = point(region.origin.x + px(20.), region.origin.y + px(8.));
    let released = point(region.origin.x + px(260.), pressed.y);
    cx.simulate_mouse_move(pressed, None, none);
    settle(cx);
    cx.simulate_mouse_down(pressed, MouseButton::Left, none);
    for step in 1..=10 {
        let to = pressed + (released - pressed) * (step as f32 / 10.);
        cx.simulate_mouse_move(to, MouseButton::Left, none);
        settle(cx);
    }
    cx.simulate_mouse_up(released, MouseButton::Left, none);
    settle(cx);
}

/// A press on the middle of Quote, held longer than a fade, then released: a hand that clicks
/// slowly. While it is held, Quote still stands whole.
fn press_quote(cx: &mut VisualTestContext) {
    let at = cx.update(|window, _| window.find(format!("{QUOTE_ID}-button")).bounds().center());
    let none = Modifiers::default();
    cx.simulate_mouse_move(at, None, none);
    settle(cx);
    cx.simulate_mouse_down(at, MouseButton::Left, none);
    settle(cx);
    assert_eq!(seen(QUOTE_ID), Some(1.0), "Quote stays under the press");
    cx.simulate_mouse_up(at, MouseButton::Left, none);
    settle(cx);
}

/// The window on the page of `bot`, the default one: what it told shows.
fn open_bot<'a>(
    user: &User,
    bot: &str,
    cx: &'a mut TestAppContext,
) -> (
    Entity<Shell>,
    Entity<SessionPage>,
    &'a mut VisualTestContext,
) {
    let (shell, cx) = window(user, cx);
    until(&shell, cx, "the bot's page shows what it told", |cx| {
        page_of(&shell, cx).is_some_and(|page| {
            page.read_with(cx, |page, _| page.id() == bot)
                && row(&page, cx, is_told).is_some()
                && page.read_with(cx, |page, _| page.reply().is_some())
        }) && shell.read_with(cx, |s, _| s.reply_of(bot).is_some())
    });
    settle(cx);
    let page = page_of(&shell, cx).unwrap();
    (shell, page, cx)
}

/// Writes `I agree with [what the bot told] but not yet` to `bot` and sends it: the row of the
/// message once the conversation has it.
fn answer_a_bot(
    shell: &Entity<Shell>,
    page: &Entity<SessionPage>,
    bot: &str,
    cx: &mut VisualTestContext,
) -> usize {
    cx.update(|window, cx| window.click("reply-field", cx));
    type_in("I agree with ", cx);
    select(page, cx, is_told);
    quote_keys(cx);
    type_in(" but not yet", cx);
    let reply = reply_of(shell, bot, cx);
    reply.update_in(cx, |reply, window, cx| reply.send(window, cx));
    until(shell, cx, "the message is recorded with its quote", |cx| {
        quoting(page, cx).is_some() && reply.read_with(cx, |reply, _| !reply.is_sending())
    });
    settle(cx);
    quoting(page, cx).unwrap().0
}

#[gpui_kit::test]
fn a_quote_sent_to_a_bot_shows_its_chip_in_the_message(cx: &mut TestAppContext) {
    let user = user();
    let bot = bot_told(&user);
    let (shell, page, cx) = open_bot(&user, &bot, cx);
    let at = answer_a_bot(&shell, &page, &bot, cx);
    let Some((_, Block::Message { text, quotes, .. })) = quoting(&page, cx) else {
        panic!("no message that quotes");
    };
    assert_eq!(
        text, "I agree with [Quote 1] but not yet",
        "what the user wrote, its answer right after the quote"
    );
    assert_eq!(quotes[0].text, TOLD, "its passage whole");
    cx.update(|window, _| {
        assert_eq!(window.find(message_chip(at, 0)).label(), Some("Quote 1"));
    });
}

#[gpui_kit::test]
fn a_click_on_a_quote_sent_to_a_bot_goes_back_to_its_passage(cx: &mut TestAppContext) {
    let user = user();
    let bot = bot_told(&user);
    // A long note after it: the passage is out of sight once the window opens.
    user.call("bot.send", json!({"bot": bot, "message": "long note"}))
        .unwrap();
    eventually("the long note", || {
        prompts(&user).len() == 2 && idle(&user, &bot)
    });
    let (shell, page, cx) = open_bot(&user, &bot, cx);
    let source = row(&page, cx, is_told).unwrap();
    let sent = answer_a_bot(&shell, &page, &bot, cx);
    assert!(!in_sight(&page, source, cx), "the passage is out of sight");

    cx.update(|window, cx| window.click(message_chip(sent, 0), cx));
    cx.executor().advance_clock(Duration::from_millis(16));
    cx.update(|window, cx| window.simulate_next_frame(cx));
    assert!(
        has(format!("row-{source}-lit"), cx),
        "the passage lights up"
    );
    settle(cx);
    assert!(in_sight(&page, source, cx), "the list went to the passage");
}

#[gpui_kit::test]
fn a_bot_reads_a_quoted_passage_where_it_was_put(cx: &mut TestAppContext) {
    let user = user();
    let bot = bot_told(&user);
    let (shell, page, cx) = open_bot(&user, &bot, cx);
    answer_a_bot(&shell, &page, &bot, cx);
    let expected = format!("[flottille:user]\nI agree with\n> {TOLD}\n\nbut not yet");
    let read = prompts(&user);
    assert!(read.iter().any(|it| it.contains(&expected)), "{read:?}");
}

#[gpui_kit::test]
fn quote_on_a_passage_a_bot_told_puts_it_in_the_composer(cx: &mut TestAppContext) {
    let user = user();
    let bot = bot_told(&user);
    let (shell, page, cx) = open_bot(&user, &bot, cx);
    let at = row(&page, cx, is_told).unwrap();

    drag_along(at, cx);
    assert!(has(QUOTE_ID, cx), "Quote shows by the selection");
    press_quote(cx);

    let reply = reply_of(&shell, &bot, cx);
    let quotes = quoted(&reply, cx);
    assert_eq!(quotes.len(), 1, "a chip in the composer");
    assert!(
        !quotes[0].text.is_empty() && TOLD.contains(&quotes[0].text),
        "the passage selected: {:?}",
        quotes[0].text
    );
    let source = page.read_with(cx, |page, cx| page.conversation().read(cx).seq_of(at));
    assert_eq!(
        quotes[0]
            .from
            .as_ref()
            .map(|from| (from.agent.as_str(), from.seq)),
        Some((bot.as_str(), source)),
        "where it was written"
    );
    assert!(
        field_reads(&reply, cx).starts_with("[Quote 1 «"),
        "its chip is in the field"
    );
    assert!(field_focused(&reply, cx), "the field has the caret");
    assert!(!has(QUOTE_ID, cx), "Quote went with the selection");
}

#[gpui_kit::test]
fn quote_pressed_on_a_passage_of_a_session_puts_it_in_the_composer(cx: &mut TestAppContext) {
    let user = user();
    let lead = lead(&user);
    let (shell, page, cx) = open_session(&user, &lead, cx);
    let at = row(&page, cx, is_reply).unwrap();

    drag_along(at, cx);
    assert!(has(QUOTE_ID, cx), "Quote shows by the selection");
    press_quote(cx);

    let quotes = quoted(&reply_of(&shell, &lead, cx), cx);
    assert_eq!(quotes.len(), 1, "a chip in the composer");
    assert!(REPLY.contains(&quotes[0].text), "{:?}", quotes[0].text);
}

#[gpui_kit::test]
fn a_press_outside_the_conversation_takes_quote_away_once_released(cx: &mut TestAppContext) {
    let user = user();
    let lead = lead(&user);
    let (shell, page, cx) = open_session(&user, &lead, cx);
    drag_along(row(&page, cx, is_reply).unwrap(), cx);
    assert!(has(QUOTE_ID, cx), "Quote shows by the selection");

    let at = cx.update(|window, _| window.find("reply-field").bounds().center());
    let none = Modifiers::default();
    cx.simulate_mouse_move(at, None, none);
    settle(cx);
    cx.simulate_mouse_down(at, MouseButton::Left, none);
    settle(cx);
    cx.simulate_mouse_up(at, MouseButton::Left, none);
    cx.executor().advance_clock(Duration::from_millis(40));
    cx.update(|window, cx| window.simulate_next_frame(cx));
    let fading = seen(QUOTE_ID).expect("Quote fades out");
    assert!(fading < 1.0, "it fades out: {fading}");
    settle(cx);
    assert!(!has(QUOTE_ID, cx), "Quote went with the selection");
    assert!(
        quoted(&reply_of(&shell, &lead, cx), cx).is_empty(),
        "nothing quoted"
    );
}

#[gpui_kit::test]
fn a_quick_click_on_quote_with_reduced_motion_puts_it_in_the_composer(cx: &mut TestAppContext) {
    let user = user();
    let lead = lead(&user);
    let (shell, page, cx) = open_session(&user, &lead, cx);
    cx.update(|_, cx| cx.set_reduce_motion(true));
    drag_along(row(&page, cx, is_reply).unwrap(), cx);
    assert!(has(QUOTE_ID, cx), "Quote shows by the selection");

    // A tap: pressed and released within a frame or two.
    let at = cx.update(|window, _| window.find(format!("{QUOTE_ID}-button")).bounds().center());
    let none = Modifiers::default();
    cx.simulate_mouse_move(at, None, none);
    settle(cx);
    cx.simulate_mouse_down(at, MouseButton::Left, none);
    cx.executor().advance_clock(Duration::from_millis(16));
    cx.update(|window, cx| window.simulate_next_frame(cx));
    cx.run_until_parked();
    cx.simulate_mouse_up(at, MouseButton::Left, none);
    settle(cx);

    let quotes = quoted(&reply_of(&shell, &lead, cx), cx);
    assert_eq!(quotes.len(), 1, "a chip in the composer");
}

/// A press and its release at `at`, the `count`th of a sequence of clicks.
fn click_at(at: gpui_kit::Point<gpui_kit::Pixels>, count: usize, cx: &mut VisualTestContext) {
    let none = Modifiers::default();
    cx.simulate_event(gpui_kit::MouseDownEvent {
        button: MouseButton::Left,
        position: at,
        modifiers: none,
        click_count: count,
        first_mouse: false,
    });
    cx.simulate_event(gpui_kit::MouseUpEvent {
        button: MouseButton::Left,
        position: at,
        modifiers: none,
        click_count: count,
    });
}

#[gpui_kit::test]
fn a_press_on_quote_in_the_frame_after_the_release_takes_the_quote(cx: &mut TestAppContext) {
    let user = user();
    let lead = lead(&user);
    let (shell, page, cx) = open_session(&user, &lead, cx);
    let at = row(&page, cx, is_reply).unwrap();
    let region = cx.update(|window, _| window.find(format!("row-{at}-text-region")).bounds());
    let none = Modifiers::default();
    let pressed = point(region.origin.x + px(20.), region.origin.y + px(8.));
    let released = point(region.origin.x + px(260.), pressed.y);
    cx.simulate_mouse_move(pressed, None, none);
    settle(cx);
    cx.simulate_mouse_down(pressed, MouseButton::Left, none);
    for step in 1..=10 {
        let to = pressed + (released - pressed) * (step as f32 / 10.);
        cx.simulate_mouse_move(to, MouseButton::Left, none);
        settle(cx);
    }
    cx.simulate_mouse_up(released, MouseButton::Left, none);
    // The frame right after the release: Quote only starts to fade in.
    cx.executor().advance_clock(Duration::from_millis(8));
    cx.update(|window, cx| window.simulate_next_frame(cx));
    let shown = seen(QUOTE_ID).expect("Quote is drawn");
    assert!(shown < 1.0, "it is only appearing: {shown}");
    let button = cx.update(|window, _| window.find(format!("{QUOTE_ID}-button")).bounds());
    assert!(
        button.bottom() <= released.y,
        "within the pointer's reach, above it"
    );
    // Near its top, the last of it a pointer coming up from the selection reaches.
    let target = point(button.center().x, button.top() + px(2.));
    cx.simulate_mouse_move(target, None, none);
    cx.simulate_mouse_down(target, MouseButton::Left, none);
    cx.simulate_mouse_up(target, MouseButton::Left, none);
    settle(cx);
    let quotes = quoted(&reply_of(&shell, &lead, cx), cx);
    assert_eq!(quotes.len(), 1, "the quote is taken");
    assert!(REPLY.contains(&quotes[0].text), "{:?}", quotes[0].text);
}

#[gpui_kit::test]
fn a_double_then_triple_click_selects_the_sentence_and_quote_takes_it_whole(
    cx: &mut TestAppContext,
) {
    let user = user();
    let lead = lead(&user);
    let (shell, page, cx) = open_session(&user, &lead, cx);
    let at = row(&page, cx, is_reply).unwrap();
    let region = cx.update(|window, _| window.find(format!("row-{at}-text-region")).bounds());
    let word = point(region.origin.x + px(60.), region.origin.y + px(8.));
    cx.simulate_mouse_move(word, None, Modifiers::default());
    settle(cx);

    // A double click selects a word, and Quote stands by it.
    click_at(word, 1, cx);
    click_at(word, 2, cx);
    settle(cx);
    let selected = page.read_with(cx, |page, cx| {
        page.conversation().read(cx).selected_passage(cx)
    });
    let word_selected = selected.map(|(_, text)| text).unwrap_or_default();
    assert!(
        !word_selected.contains(' ') && REPLY.contains(word_selected.as_str()),
        "a word: {word_selected:?}"
    );
    assert_eq!(seen(QUOTE_ID), Some(1.0), "Quote stands by the word");

    // The third click of the same sequence selects the sentence, and keeps Quote.
    cx.simulate_event(gpui_kit::MouseDownEvent {
        button: MouseButton::Left,
        position: word,
        modifiers: Modifiers::default(),
        click_count: 3,
        first_mouse: false,
    });
    cx.executor().advance_clock(Duration::from_millis(40));
    cx.update(|window, cx| window.simulate_next_frame(cx));
    assert_eq!(
        seen(QUOTE_ID),
        Some(1.0),
        "Quote stays while the sequence goes on"
    );
    cx.simulate_event(gpui_kit::MouseUpEvent {
        button: MouseButton::Left,
        position: word,
        modifiers: Modifiers::default(),
        click_count: 3,
    });
    settle(cx);
    assert_eq!(seen(QUOTE_ID), Some(1.0), "Quote stands for the sentence");

    cx.update(|window, cx| window.click(format!("{QUOTE_ID}-button"), cx));
    settle(cx);
    let quotes = quoted(&reply_of(&shell, &lead, cx), cx);
    assert_eq!(
        quotes.iter().map(|q| q.text.as_str()).collect::<Vec<_>>(),
        [REPLY],
        "the whole sentence"
    );
}

/// One wheel event over the conversation of `agent`, then the one frame it draws.
fn wheel(agent: &str, by: f32, cx: &mut VisualTestContext) {
    let over = cx.update(|window, _| {
        window
            .find(format!("conversation-{agent}"))
            .bounds()
            .center()
    });
    cx.simulate_event(gpui_kit::ScrollEvent {
        position: over,
        delta: gpui_kit::ScrollDelta::Pixels(point(px(0.), px(by))),
        ..Default::default()
    });
    cx.update(|window, cx| window.simulate_next_frame(cx));
}

/// From the corner of the text of row `at` to the bottom of Quote, as the last frame drew Quote.
/// The text is drawn anew before it is looked for: a list that only scrolled does not say where
/// its rows are.
fn apart(at: usize, cx: &mut VisualTestContext) -> (f32, f32) {
    let quote = cx.update(|window, _| window.find(QUOTE_ID).bounds());
    cx.update(|window, _| window.refresh());
    cx.run_until_parked();
    let text = cx.update(|window, _| window.find(format!("row-{at}-text-region")).bounds());
    (
        f32::from(quote.center().x - text.left()),
        f32::from(quote.bottom() - text.top()),
    )
}

#[track_caller]
fn same_place(now: (f32, f32), before: (f32, f32), when: &str) {
    assert!(
        (now.0 - before.0).abs() < 1.5 && (now.1 - before.1).abs() < 1.5,
        "{when}: Quote stands {now:?} from its text, not {before:?}"
    );
}

/// Quote is inside the conversation's view: never over the header nor the composer.
#[track_caller]
fn inside(page: &Entity<SessionPage>, cx: &mut VisualTestContext) {
    let view = page.read_with(cx, |page, cx| page.conversation().read(cx).viewport());
    let quote = cx.update(|window, _| window.find(QUOTE_ID).bounds());
    assert!(
        quote.top() >= view.top() - px(1.) && quote.bottom() <= view.bottom() + px(1.),
        "Quote at {quote:?} is out of the conversation's view {view:?}"
    );
}

fn passage(page: &Entity<SessionPage>, cx: &mut VisualTestContext) -> Option<String> {
    page.read_with(cx, |page, cx| {
        let selected = page.conversation().read(cx).selected_passage(cx);
        selected.map(|(_, text)| text)
    })
}

/// The session of `lead` and a long answer under its first reply, scrolled up to that reply, a
/// passage of which is selected: the row of the reply.
fn long_session<'a>(
    user: &User,
    lead: &str,
    cx: &'a mut TestAppContext,
) -> (
    Entity<Shell>,
    Entity<SessionPage>,
    usize,
    &'a mut VisualTestContext,
) {
    user.call(
        "agent.send",
        json!({"agent": lead, "message": "write long"}),
    )
    .unwrap();
    eventually("the long answer", || {
        prompts(user).len() == 2 && idle(user, lead)
    });
    let (shell, page, cx) = open_session(user, lead, cx);
    for _ in 0..4 {
        wheel(lead, 20_000., cx);
        settle(cx);
    }
    // Drawn anew: a list that only scrolled does not say where its rows are.
    cx.update(|window, _| window.refresh());
    settle(cx);
    let at = row(&page, cx, is_reply).unwrap();
    assert!(in_sight(&page, at, cx), "the reply is in sight");
    drag_along(at, cx);
    assert_eq!(seen(QUOTE_ID), Some(1.0), "Quote shows by the selection");
    (shell, page, at, cx)
}

#[gpui_kit::test]
fn quote_moves_with_its_passage_when_the_conversation_is_scrolled(cx: &mut TestAppContext) {
    let user = user();
    let lead = lead(&user);
    let (shell, page, at, cx) = long_session(&user, &lead, cx);
    let selected = passage(&page, cx).expect("a passage");
    let place = apart(at, cx);
    let top = |cx: &mut VisualTestContext| {
        cx.update(|window, _| f32::from(window.find(QUOTE_ID).bounds().top()))
    };
    let before = top(cx);

    // Down a little at a time, then back: each frame of the scroll has it by its passage.
    for by in [-12., -7., -20., -9., 16., 5.] {
        wheel(&lead, by, cx);
        same_place(apart(at, cx), place, "scrolled");
        inside(&page, cx);
    }
    assert!(
        (before - top(cx) - 27.).abs() < 1.5,
        "it moved with the scroll, from {before} to {}",
        top(cx)
    );
    assert_eq!(seen(QUOTE_ID), Some(1.0), "it stood all along");

    // The window resized: the text keeps its lines, then is wrapped anew.
    cx.simulate_resize(size(px(1600.), px(700.)));
    same_place(apart(at, cx), place, "resized");
    settle(cx);
    same_place(apart(at, cx), place, "resized");
    cx.simulate_resize(size(px(520.), px(700.)));
    settle(cx);
    inside(&page, cx);
    let (_, under) = apart(at, cx);
    let text = cx.update(|window, _| window.find(format!("row-{at}-text-region")).bounds());
    assert!(
        under >= 0. && under <= f32::from(text.size.height),
        "by a line of its text: {under} of {text:?}"
    );
    cx.simulate_resize(size(px(1440.), px(800.)));
    settle(cx);
    same_place(apart(at, cx), place, "as wide as before");
    assert_eq!(
        cx.update(|window, cx| window.simulate_next_frame(cx)),
        0,
        "at rest"
    );

    // What it quotes is the passage selected.
    press_quote(cx);
    let quotes = quoted(&reply_of(&shell, &lead, cx), cx);
    assert_eq!(quotes.len(), 1, "a chip in the composer");
    assert_eq!(quotes[0].text, selected.trim_matches('\n'));
}

#[gpui_kit::test]
fn quote_follows_when_a_message_arrives_or_a_step_unfolds_above(cx: &mut TestAppContext) {
    let user = user();
    let lead = lead(&user);
    user.call(
        "agent.send",
        json!({"agent": lead, "message": "write a lot"}),
    )
    .unwrap();
    eventually("the steps", || {
        prompts(&user).len() == 2 && idle(&user, &lead)
    });
    let (shell, page, cx) = open_session(&user, &lead, cx);
    let is_built = |block: &Block| matches!(block, Block::Text { text } if text == "Built.");
    until(&shell, cx, "the steps are read", |cx| {
        row(&page, cx, is_built).is_some()
    });
    settle(cx);
    let at = row(&page, cx, is_built).unwrap();
    let steps = page.read_with(cx, |page, cx| {
        let view = page.conversation().read(cx);
        let group = view.groups().into_iter().find(|rows| rows.end == at);
        view.group_id(&group.expect("the steps before it")).unwrap()
    });
    let top = |cx: &mut VisualTestContext| {
        cx.update(|window, _| f32::from(window.find(QUOTE_ID).bounds().top()))
    };
    let select_word = |cx: &mut VisualTestContext| {
        let text = cx.update(|window, _| window.find(format!("row-{at}-text-region")).bounds());
        let on = point(text.left() + px(12.), text.top() + px(8.));
        click_at(on, 1, cx);
        click_at(on, 2, cx);
        cx.update(|window, cx| window.simulate_next_frame(cx));
        assert_eq!(passage(&page, cx).as_deref(), Some("Built"));
    };
    let still_by_it = |place, when, cx: &mut VisualTestContext| {
        for _ in 0..40 {
            cx.executor().advance_clock(Duration::from_millis(16));
            cx.update(|window, cx| window.simulate_next_frame(cx));
            same_place(apart(at, cx), place, when);
            cx.run_until_parked();
        }
    };

    // The conversation follows its end: a message that comes pushes the passage up.
    select_word(cx);
    settle(cx);
    let (place, before) = (apart(at, cx), top(cx));
    user.call("agent.send", json!({"agent": lead, "message": "hold on"}))
        .unwrap();
    let is_new = |block: &Block| matches!(block, Block::Message { text, .. } if text == "hold on");
    until(&shell, cx, "the message comes", |cx| {
        same_place(apart(at, cx), place, "a message arrives");
        row(&page, cx, is_new).is_some()
    });
    still_by_it(place, "a message arrives", cx);
    assert!(top(cx) < before - 10., "the message pushed it up");
    assert_eq!(
        passage(&page, cx).as_deref(),
        Some("Built"),
        "still selected"
    );
    std::fs::write(user.path("fake/release"), "").unwrap();
    eventually("the end of the turn", || idle(&user, &lead));

    // Scrolled up, with a long answer under it, what unfolds above pushes the passage down. The
    // steps begin to unfold, then the word under them is selected, a press clearing what was.
    user.call(
        "agent.send",
        json!({"agent": lead, "message": "write long"}),
    )
    .unwrap();
    let is_long =
        |block: &Block| matches!(block, Block::Text { text } if text.contains("Paragraph 149"));
    until(&shell, cx, "the long answer", |cx| {
        row(&page, cx, is_long).is_some()
    });
    settle(cx);
    for _ in 0..4 {
        wheel(&lead, 20_000., cx);
        settle(cx);
    }
    cx.update(|window, _| window.refresh());
    settle(cx);
    assert!(in_sight(&page, at, cx), "the passage is in sight");
    cx.update(|window, cx| window.click(steps, cx));
    select_word(cx);
    let (place, before) = (apart(at, cx), top(cx));
    still_by_it(place, "a step unfolds above", cx);
    assert!(top(cx) > before + 10., "the steps pushed it down");
}

#[gpui_kit::test]
fn quote_goes_with_a_passage_out_of_view_and_comes_back_with_it(cx: &mut TestAppContext) {
    let user = user();
    let lead = lead(&user);
    let (shell, page, at, cx) = long_session(&user, &lead, cx);
    let selected = passage(&page, cx).expect("a passage");
    let place = apart(at, cx);

    // Up to the header and under it: it stays in the view, and fades out with its passage.
    let mut steps = 0;
    while seen(QUOTE_ID) == Some(1.0) {
        inside(&page, cx);
        wheel(&lead, -6., cx);
        cx.executor().advance_clock(Duration::from_millis(16));
        cx.update(|window, cx| window.simulate_next_frame(cx));
        steps += 1;
        assert!(steps < 100, "Quote never went");
    }
    let fading = seen(QUOTE_ID).expect("Quote fades out");
    assert!(fading > 0.0 && fading < 1.0, "it fades out: {fading}");
    inside(&page, cx);
    settle(cx);
    assert!(!has(QUOTE_ID, cx), "it went with its passage");
    assert_eq!(passage(&page, cx), Some(selected.clone()), "still selected");
    // GPUI Fast may ask for one frame after the last draw, to check what it kept under the pointer:
    // none follows it.
    cx.update(|window, cx| window.simulate_next_frame(cx));
    cx.run_until_parked();
    assert_eq!(
        cx.update(|window, cx| window.simulate_next_frame(cx)),
        0,
        "at rest"
    );

    // Far under: the list draws other rows, and the selection is kept.
    for _ in 0..5 {
        wheel(&lead, -400., cx);
        settle(cx);
    }
    assert!(!in_sight(&page, at, cx), "the passage is far");
    assert!(!has(QUOTE_ID, cx));
    assert_eq!(passage(&page, cx), Some(selected.clone()), "still selected");

    // Back: it fades in again by its passage.
    for _ in 0..4 {
        wheel(&lead, 20_000., cx);
    }
    cx.executor().advance_clock(Duration::from_millis(40));
    cx.update(|window, cx| window.simulate_next_frame(cx));
    let fading = seen(QUOTE_ID).expect("Quote comes back");
    assert!(fading > 0.0 && fading < 1.0, "it fades in: {fading}");
    settle(cx);
    assert_eq!(seen(QUOTE_ID), Some(1.0));
    same_place(apart(at, cx), place, "back in view");
    assert_eq!(passage(&page, cx), Some(selected.clone()), "still selected");

    // A window so short that the passage is behind the composer.
    let view = page.read_with(cx, |page, cx| page.conversation().read(cx).viewport());
    let text = cx.update(|window, _| window.find(format!("row-{at}-text-region")).bounds());
    let short = px(800.) - (view.bottom() - text.top());
    cx.simulate_resize(size(px(1440.), short));
    settle(cx);
    assert!(!has(QUOTE_ID, cx), "never over the composer");
    cx.simulate_resize(size(px(1440.), px(800.)));
    settle(cx);
    same_place(apart(at, cx), place, "the window as tall as before");

    press_quote(cx);
    let quotes = quoted(&reply_of(&shell, &lead, cx), cx);
    assert_eq!(quotes.len(), 1, "a chip in the composer");
    assert_eq!(
        quotes[0].text,
        selected.trim_matches('\n'),
        "the passage selected"
    );
}

#[gpui_kit::test]
fn quote_comes_back_after_its_passage_was_out_of_sight_for_more_than_ten_seconds(
    cx: &mut TestAppContext,
) {
    let user = user();
    let lead = lead(&user);
    let (shell, page, at, cx) = long_session(&user, &lead, cx);
    let selected = passage(&page, cx).expect("a passage");
    let place = apart(at, cx);
    for _ in 0..5 {
        wheel(&lead, -400., cx);
        settle(cx);
    }
    assert!(!in_sight(&page, at, cx), "the passage is far");

    // The window looks every second whether a text is still selected, and after ten looks puts
    // the messages back in one scope when none is (`text_scope.rs`).
    for second in 1..=15 {
        for _ in 0..4 {
            cx.executor().advance_clock(Duration::from_millis(250));
            cx.update(|window, cx| window.simulate_next_frame(cx));
            cx.run_until_parked();
        }
        assert_eq!(
            passage(&page, cx),
            Some(selected.clone()),
            "still selected after {second} s"
        );
        let held = cx.update(gpui_kit::base::TextSelection::has_selection);
        assert!(held, "the window still has it after {second} s");
        assert!(!has(QUOTE_ID, cx), "out of sight");
    }

    for _ in 0..4 {
        wheel(&lead, 20_000., cx);
    }
    settle(cx);
    assert_eq!(seen(QUOTE_ID), Some(1.0), "Quote stands there still");
    same_place(apart(at, cx), place, "back in view");
    assert_eq!(passage(&page, cx), Some(selected.clone()), "still selected");
    press_quote(cx);
    let quotes = quoted(&reply_of(&shell, &lead, cx), cx);
    assert_eq!(quotes.len(), 1, "a chip in the composer");
    assert_eq!(quotes[0].text, selected.trim_matches('\n'));
}

/// An address of 200 characters with no space: the passage of a quote that is one long word.
fn address() -> String {
    format!("https://example.test/{}", "a".repeat(178))
}

/// A message quoting the address, sent to the lead through the daemon, the chip where its marker
/// stands.
fn send_address(user: &User, lead: &str) {
    user.call(
        "agent.send",
        json!({"agent": lead, "message": "open [Quote 1] please", "quotes": [{"text": address()}]}),
    )
    .unwrap();
}

#[track_caller]
fn ends_inside(chip: (f32, f32), bubble: (f32, f32)) {
    assert!(
        chip.1 <= bubble.1 + 1. && chip.0 >= bubble.0 - 1.,
        "the chip {chip:?} goes past its bubble {bubble:?}"
    );
}

fn a_sent_address_stays_inside_its_message_at(width: f32, cx: &mut TestAppContext) {
    let user = user();
    let lead = lead(&user);
    let (shell, page, cx) = open_session(&user, &lead, cx);
    cx.simulate_resize(size(px(width), px(800.)));
    settle(cx);
    send_address(&user, &lead);
    until(&shell, cx, "the message is recorded with its quote", |cx| {
        quoting(&page, cx).is_some()
    });
    settle(cx);
    let (at, _) = quoting(&page, cx).unwrap();
    cx.update(|window, _| {
        let chip = window.find(message_chip(at, 0)).bounds();
        let bubble = window.find(format!("row-{at}-bubble")).bounds();
        ends_inside(
            (f32::from(chip.left()), f32::from(chip.right())),
            (f32::from(bubble.left()), f32::from(bubble.right())),
        );
        assert_eq!(
            window.find(message_chip(at, 0)).label(),
            Some("Quote 1"),
            "still the chip of the quote"
        );
    });
}

#[gpui_kit::test]
fn a_sent_message_that_quotes_an_address_keeps_its_chip_inside_its_bubble_at_1440(
    cx: &mut TestAppContext,
) {
    a_sent_address_stays_inside_its_message_at(1440., cx);
}

#[gpui_kit::test]
fn a_sent_message_that_quotes_an_address_keeps_its_chip_inside_its_bubble_at_700(
    cx: &mut TestAppContext,
) {
    a_sent_address_stays_inside_its_message_at(700., cx);
}

#[gpui_kit::test]
fn a_waiting_message_that_quotes_an_address_keeps_its_words_inside_its_bubble(
    cx: &mut TestAppContext,
) {
    let user = user();
    let lead = lead(&user);
    let (shell, page, cx) = open_session(&user, &lead, cx);
    user.call("agent.send", json!({"agent": lead, "message": "hold on"}))
        .unwrap();
    let reply = reply_of(&shell, &lead, cx);
    until(&shell, cx, "the turn runs", |cx| {
        reply.read_with(cx, |r, _| r.is_running())
    });
    let sent = user
        .call(
            "agent.send",
            json!({"agent": lead, "message": "open [Quote 1] please", "quotes": [{"text": address()}]}),
        )
        .unwrap();
    let delivery = sent["delivery"].as_str().unwrap().to_owned();
    until(&shell, cx, "the message waits with its quote", |cx| {
        page.read_with(cx, |page, cx| {
            page.queued()
                .read(cx)
                .messages()
                .iter()
                .any(|m| m.quotes.len() == 1)
        })
    });
    cx.simulate_resize(size(px(700.), px(800.)));
    settle(cx);
    // The words of a waiting message are clipped by their own box, which the bubble holds: the chip
    // is not an element the test platform finds, so it is the words' box that must end inside.
    let words = format!("queued-{delivery}-text");
    until(&shell, cx, "the waiting message shows its words", |cx| {
        has(words.clone(), cx)
    });
    cx.update(|window, _| {
        let words = window.find(words.clone()).bounds();
        let bubble = window.find(format!("queued-{delivery}")).bounds();
        ends_inside(
            (f32::from(words.left()), f32::from(words.right())),
            (f32::from(bubble.left()), f32::from(bubble.right())),
        );
    });
    std::fs::write(user.path("fake/release"), "").unwrap();
}

#[gpui_kit::test]
fn a_quote_of_ordinary_words_is_cut_as_before(cx: &mut TestAppContext) {
    let user = user();
    let lead = lead(&user);
    let (shell, page, cx) = open_session(&user, &lead, cx);
    user.call(
        "agent.send",
        json!({"agent": lead, "message": "see [Quote 1]", "quotes": [{"text": REPLY}]}),
    )
    .unwrap();
    until(&shell, cx, "the message is recorded with its quote", |cx| {
        quoting(&page, cx).is_some()
    });
    settle(cx);
    let (at, _) = quoting(&page, cx).unwrap();
    cx.update(|window, _| {
        assert_eq!(
            window.find(message_chip(at, 0)).label(),
            Some("Quote 1"),
            "the chip says its number"
        );
    });
    assert_eq!(
        flottille_window::quotes::look(1, REPLY).detail.as_deref(),
        Some("«Which port should…»"),
        "the first three words, an ellipsis after them"
    );
}
