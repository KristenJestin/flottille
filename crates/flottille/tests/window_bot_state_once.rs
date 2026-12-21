//! A bot's state is said once (#2112, `docs/bots.md`, "In the window"): a face says its state
//! alone, with no spinner and no word on its row or in its header; what a face cannot say (Needs
//! you, an unread message) is said by the row's mark only; a look that is no face says its state
//! by its row's mark, the header saying nothing more; the row's second line says only how many
//! sessions it launched are open. On GPUI's test platform in front of a real daemon with its own
//! temporary HOME and XDG folders, the fake agent and a throwaway repository. No window opens on
//! a screen.

use crate::common;

use std::sync::Arc;
use std::time::{Duration, Instant};

use common::User;
use flottille_window::Shell;
use flottille_window::bots::{bot_row_id, bot_state_id};
use flottille_window::link::Connect;
use gpui_design_system::omarchy::Environment;
use gpui_kit::test::{TestQueryExt, TestWindowExt};
use gpui_kit::{ElementId, Entity, TestAppContext, VisualTestContext, px, size};
use serde_json::{Value, json};

fn user() -> User {
    let user = User::with_fake_agent();
    user.fake_script(json!({"turns": [
        {"when": "hello", "do": [{"say": "Reading."}, {"hold": "release"}, {"say": "Done."}]},
        {"when": "ship it", "do": [
            {"mcp": {"tool": "ask", "arguments": {"question": "Merge the export now?"}}},
            {"say": "Asked."}]},
        {"when": "status", "do": [
            {"mcp": {"tool": "tell", "arguments": {"text": "The export is merged."}}},
            {"say": "Told."}]}
    ]}));
    std::fs::write(user.path("os-release"), "NAME=Test\nID=test\n").unwrap();
    let folder = user.path("work/app");
    user.git_init(&folder);
    std::fs::write(folder.join("README.md"), "app\n").unwrap();
    user.git(&folder, &["add", "."]);
    user.git(&folder, &["commit", "--quiet", "-m", "start"]);
    user.call("project.add", json!({"folder": folder, "name": "app"}))
        .unwrap();
    user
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

fn eventually(what: &str, check: impl Fn() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(20);
    while !check() {
        assert!(Instant::now() < deadline, "{what} never happened");
        std::thread::sleep(Duration::from_millis(25));
    }
}

fn present(cx: &mut VisualTestContext, id: impl Into<ElementId>) -> bool {
    let id = id.into();
    cx.update(|window, _| window.try_find(id).is_some())
}

fn width(cx: &mut VisualTestContext, id: impl Into<ElementId>) -> f32 {
    let id = id.into();
    cx.update(|window, _| {
        window
            .try_find(id)
            .map_or(0., |found| f32::from(found.bounds().size.width))
    })
}

/// How many elements of the window say `words`, in either case.
fn said(cx: &mut VisualTestContext, words: &str) -> usize {
    let (lower, upper) = (words.to_lowercase(), {
        let mut chars = words.chars();
        chars
            .next()
            .map(|first| first.to_uppercase().collect::<String>() + chars.as_str())
            .unwrap_or_default()
    });
    cx.update(|window, _| {
        window.find_all_by_label(&lower).len() + window.find_all_by_label(&upper).len()
    })
}

/// A bot named Ada, the default one (its page opens), with the look `look`: its id.
fn made(user: &User, look: Value, default: bool) -> String {
    let made = user
        .call(
            "bot.create",
            json!({"name": "Ada", "look": look, "default": default}),
        )
        .unwrap();
    made["bot"]["id"].as_str().unwrap().to_owned()
}

fn face() -> Value {
    json!({"face": {"head": "dome", "colour": "teal"}})
}

fn colour() -> Value {
    json!({"colour": "#4f8cf7"})
}

fn state(user: &User) -> String {
    user.call("bot.list", json!({})).unwrap()["bots"][0]["state"]
        .as_str()
        .unwrap_or_default()
        .to_owned()
}

fn mark(id: &str) -> ElementId {
    ElementId::Name(format!("bot-row-{id}-mark").into())
}

fn unread(id: &str) -> ElementId {
    ElementId::Name(format!("bot-row-{id}-unread").into())
}

fn row_line(id: &str) -> ElementId {
    ElementId::Name(format!("bot-row-line-{id}").into())
}

#[gpui_kit::test]
fn a_face_bot_working_shows_no_spinner_and_no_working_word(cx: &mut TestAppContext) {
    let user = user();
    let id = made(&user, face(), true);
    let (shell, cx) = window(&user, cx);
    until(&shell, cx, "its page", |cx| present(cx, "bot-header"));

    user.call("bot.send", json!({"bot": id, "message": "hello"}))
        .unwrap();
    eventually("its turn", || state(&user) == "working");
    until(&shell, cx, "its face thinks", |cx| said(cx, "thinking") > 0);
    settle(&shell, cx);

    // Its face, on its row and in its header, says it alone.
    assert_eq!(said(cx, "working"), 0, "no state word");
    assert_eq!(said(cx, "running"), 0, "no spinner");
    assert!(!present(cx, mark(&id)), "no mark on its row");
    assert!(!present(cx, bot_state_id(&id)), "no state in words");
    // Nothing launched: its row has no second line.
    assert!(!present(cx, row_line(&id)), "no second line");

    std::fs::write(user.path("fake").join("release"), "").unwrap();
    eventually("at rest", || state(&user) == "at_rest");
    settle(&shell, cx);
    assert_eq!(said(cx, "idle"), 0, "no word at rest either");
    assert!(!present(cx, mark(&id)));
}

#[gpui_kit::test]
fn a_face_bot_with_a_question_waiting_has_the_dot_once_on_its_row(cx: &mut TestAppContext) {
    let user = user();
    let id = made(&user, face(), true);
    let (shell, cx) = window(&user, cx);
    until(&shell, cx, "its page", |cx| present(cx, "bot-header"));

    user.call("bot.send", json!({"bot": id, "message": "ship it"}))
        .unwrap();
    until(&shell, cx, "the dot on its row", |cx| {
        width(cx, mark(&id)) >= 16.
    });
    settle(&shell, cx);

    assert_eq!(said(cx, "needs you"), 1, "said once, by the row's dot");
    assert!(!present(cx, bot_state_id(&id)), "no word, row or header");
}

#[gpui_kit::test]
fn a_colour_bot_working_has_the_spinner_once_and_no_word(cx: &mut TestAppContext) {
    let user = user();
    let id = made(&user, colour(), true);
    let (shell, cx) = window(&user, cx);
    until(&shell, cx, "its page", |cx| present(cx, "bot-header"));

    user.call("bot.send", json!({"bot": id, "message": "hello"}))
        .unwrap();
    until(&shell, cx, "the spinner on its row", |cx| {
        width(cx, mark(&id)) >= 16.
    });
    settle(&shell, cx);

    assert_eq!(said(cx, "running"), 1, "the row's spinner, once");
    assert_eq!(said(cx, "working"), 0, "no word, row or header");
    assert!(!present(cx, bot_state_id(&id)));

    std::fs::write(user.path("fake").join("release"), "").unwrap();
    eventually("at rest", || state(&user) == "at_rest");
    until(&shell, cx, "the spinner leaves", |cx| {
        !present(cx, mark(&id))
    });
    assert_eq!(said(cx, "idle"), 0, "no word at rest");
}

#[gpui_kit::test]
fn a_told_message_while_another_page_is_in_front_shows_the_unread_dot_until_its_page_is_seen(
    cx: &mut TestAppContext,
) {
    let user = user();
    // Not the default bot: the project's page is in front.
    let id = made(&user, face(), false);
    let (shell, cx) = window(&user, cx);
    until(&shell, cx, "its row", |cx| present(cx, bot_row_id(&id)));
    settle(&shell, cx);
    assert!(!present(cx, "bot-header"), "another page in front");
    assert!(!present(cx, unread(&id)), "nothing told yet");

    user.call("bot.send", json!({"bot": id, "message": "status"}))
        .unwrap();
    eventually("it told", || {
        let shown = user.call("agent.show", json!({"agent": id})).unwrap();
        shown["events"]
            .as_array()
            .unwrap()
            .iter()
            .any(|event| event["name"] == "agent.told")
    });
    until(&shell, cx, "the unread dot on its row", |cx| {
        present(cx, unread(&id))
    });
    let mut widths = Vec::new();
    for _ in 0..30 {
        widths.push(width(cx, unread(&id)));
        step(&shell, cx);
    }
    let full = *widths.last().unwrap();
    assert!(full > 0.);
    assert!(
        widths.iter().any(|w| *w > 0. && *w < full),
        "it unfolds: {widths:?}"
    );
    eventually("at rest", || state(&user) == "at_rest");
    settle(&shell, cx);
    assert!(present(cx, unread(&id)), "it stays until its page is seen");
    assert!(!present(cx, mark(&id)), "the only mark");

    // Its page seen: the dot folds away.
    cx.update(|window, cx| window.click(bot_row_id(&id), cx));
    until(&shell, cx, "the dot starts to go", |cx| {
        width(cx, unread(&id)) < full
    });
    let mut widths = Vec::new();
    for _ in 0..30 {
        widths.push(width(cx, unread(&id)));
        step(&shell, cx);
    }
    assert!(
        widths.iter().any(|w| *w > 0. && *w < full),
        "it folds away: {widths:?}"
    );
    assert!(!present(cx, unread(&id)), "gone once its page is seen");
}
