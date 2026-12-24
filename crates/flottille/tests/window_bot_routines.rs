//! A bot's routines in the window (`docs/bots.md`, "Its routines"; #1968): its settings list the
//! routines it owns (their name, their schedule, their last result), each row unfolding and
//! fading in, opening the routine's page, which says `Owned by <bot>`. On GPUI's test platform in
//! front of a real daemon with its own temporary HOME and XDG folders, the fake agent and a
//! throwaway repository. No window opens on a screen.

use crate::common;

use std::sync::Arc;
use std::time::{Duration, Instant};

use common::User;
use common::mcp::{Mcp, server_of};
use flottille_window::Shell;
use flottille_window::link::Connect;
use gpui_design_system::omarchy::Environment;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{ElementId, Entity, TestAppContext, VisualTestContext, px, size};
use serde_json::json;

const LIST_REVIEWS: &str = "List the tickets waiting for my review";

fn user() -> User {
    let user = User::with_fake_agent();
    user.fake_script(json!({"turns": [
        {"when": "hello", "do": [{"say": "Hello from the bot."}]},
        {"when": LIST_REVIEWS, "do": [
            {"mcp": {"tool": "routine_result", "arguments": {"summary": "4 to review"}}}]}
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

fn eventually(what: &str, check: impl Fn() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(20);
    while !check() {
        assert!(Instant::now() < deadline, "{what} never happened");
        std::thread::sleep(Duration::from_millis(25));
    }
}

/// The default bot Ada, in Full, once it answered: its id and its MCP session.
fn bot(user: &User) -> (String, Mcp) {
    let made = user
        .call(
            "bot.create",
            json!({"name": "Ada", "look": {"colour": "#4f8cf7"},
                "mode": "full", "default": true}),
        )
        .unwrap();
    let id = made["bot"]["id"].as_str().unwrap().to_owned();
    let opened = user.received_requests("session/new").len();
    user.call("bot.send", json!({"bot": id, "message": "hello"}))
        .unwrap();
    let (url, authorization) = server_of(user, opened);
    eventually("the bot's answer", || {
        user.call("agent.show", json!({"agent": id})).unwrap()["agent"]["state"] == "idle"
    });
    (id, Mcp::initialize(&url, &authorization))
}

/// The routine `name` the bot makes, run once by the user so that it has a last result.
fn routine_of(user: &User, mcp: &Mcp, name: &str) {
    let made = mcp.call(
        "routine",
        json!({"action": "create", "name": name, "prompt": LIST_REVIEWS,
            "schedule": "weekdays 08:30"}),
    );
    assert!(!made.error, "{}", made.text);
    user.call("routine.run", json!({"routine": name})).unwrap();
    eventually("its result", || {
        user.call("routine.show", json!({"routine": name})).unwrap()["runs"][0]["outcome"]
            == "something"
    });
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
    cx.simulate_resize(size(px(1280.), px(2400.)));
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

fn height(cx: &mut VisualTestContext, id: &ElementId) -> f32 {
    cx.update(|window, _| {
        window
            .try_find(id.clone())
            .map_or(0., |found| f32::from(found.bounds().size.height))
    })
}

fn click(shell: &Entity<Shell>, cx: &mut VisualTestContext, id: impl Into<ElementId>) {
    let id = id.into();
    cx.update(|window, cx| window.click(id, cx));
    settle(shell, cx);
}

fn open_settings(shell: &Entity<Shell>, id: &str, cx: &mut VisualTestContext) {
    until(shell, cx, "the bot's page", |cx| present(cx, "bot-header"));
    settle(shell, cx);
    shell.update_in(cx, |shell, window, cx| {
        shell.open_bot_settings(id, window, cx)
    });
    until(shell, cx, "the settings", |cx| {
        present(cx, "bot-settings-scope-all")
    });
}

#[gpui_kit::test]
fn the_bot_s_settings_list_its_routines_with_their_schedule_and_last_result(
    cx: &mut TestAppContext,
) {
    let user = user();
    let (bot, mcp) = bot(&user);
    routine_of(&user, &mcp, "Reviews");
    // The user's own is not the bot's.
    user.call(
        "routine.add",
        json!({"name": "Mine", "project": "app", "prompt": LIST_REVIEWS,
            "schedule": "every day 07:00"}),
    )
    .unwrap();
    let (shell, cx) = window(&user, cx);

    open_settings(&shell, &bot, cx);

    let row = "bot-routine-Reviews";
    until(&shell, cx, "its routine's row", |cx| present(cx, row));
    settle(&shell, cx);
    let said = label(cx, "bot-routine-Reviews-meta").unwrap_or_default();
    assert!(said.contains("4 to review"), "its last result: {said}");
    assert_eq!(label(cx, row).as_deref(), Some("Reviews"), "its name");
    assert_eq!(
        label(cx, "bot-routine-Reviews-line").as_deref(),
        Some("weekdays 08:30"),
        "its schedule"
    );
    assert!(
        !present(cx, "bot-routine-Mine"),
        "the user's own is not listed"
    );
}

#[gpui_kit::test]
fn a_routine_row_unfolds_and_opens_the_routine_s_page_which_says_owned_by_the_bot(
    cx: &mut TestAppContext,
) {
    let user = user();
    let (bot, mcp) = bot(&user);
    routine_of(&user, &mcp, "Reviews");
    let (shell, cx) = window(&user, cx);
    until(&shell, cx, "the bot's page", |cx| present(cx, "bot-header"));
    settle(&shell, cx);
    shell.update_in(cx, |shell, window, cx| {
        shell.open_bot_settings(&bot, window, cx)
    });

    let item = ElementId::Name("bot-routine-item-Reviews".into());
    until(&shell, cx, "its row", |cx| present(cx, item.clone()));
    let mut heights = Vec::new();
    for _ in 0..20 {
        heights.push(height(cx, &item));
        step(&shell, cx);
    }
    let last = *heights.last().unwrap();
    assert!(last > 0.0, "{heights:?}");
    assert!(
        heights.iter().any(|height| *height < last),
        "it appeared at once: {heights:?}"
    );

    click(&shell, cx, "bot-routine-Reviews");
    until(&shell, cx, "the routine's page", |cx| {
        present(cx, "routine-header") && present(cx, "routine-owned-by")
    });
    assert_eq!(
        label(cx, "routine-owned-by").as_deref(),
        Some("Owned by Ada"),
        "its bot"
    );
    assert!(
        !shell.read_with(cx, |shell, cx| shell
            .bot_settings_dialog()
            .read(cx)
            .is_open()),
        "the settings gave way to the page"
    );
}

#[gpui_kit::test]
fn the_bots_menu_counts_its_routines_and_opens_the_routines_showing_its_own(
    cx: &mut TestAppContext,
) {
    let user = user();
    let (bot, mcp) = bot(&user);
    let made = mcp.call(
        "routine",
        json!({"action": "create", "name": "Reviews", "prompt": LIST_REVIEWS,
            "schedule": "weekdays 08:30"}),
    );
    assert!(!made.error, "{}", made.text);
    user.call(
        "routine.add",
        json!({"name": "Mine", "project": "app", "prompt": LIST_REVIEWS,
            "schedule": "every day 07:00"}),
    )
    .unwrap();
    let (shell, cx) = window(&user, cx);
    until(&shell, cx, "the bot's page", |cx| present(cx, "bot-header"));
    settle(&shell, cx);

    until(&shell, cx, "its routines counted", |cx| {
        shell.read_with(cx, |shell, _| shell.bot_routines_count(&bot)) == 1
    });
    settle(&shell, cx);
    click(&shell, cx, flottille_window::bots::bot_menu_id());
    assert_eq!(
        label(cx, "bot-menu-routines-label").as_deref(),
        Some("Routines (1)")
    );
    click(&shell, cx, "bot-menu-routines");

    until(&shell, cx, "the Routines showing the bot's", |cx| {
        present(cx, "routine-Reviews") && present(cx, "routines-only")
    });
    settle(&shell, cx);
    assert!(!present(cx, "routine-Mine"), "the user's own is not shown");
    assert_eq!(
        label(cx, "routines-only").as_deref(),
        Some("Ada's routines")
    );

    // Show all brings the others back.
    click(&shell, cx, "routines-show-all");
    until(&shell, cx, "every routine", |cx| {
        present(cx, "routine-Mine")
    });
    settle(&shell, cx);
    assert!(!present(cx, "routines-only"));
}

#[gpui_kit::test]
fn the_routines_of_a_bot_are_its_own_by_id_not_those_of_a_bot_of_the_same_name(
    cx: &mut TestAppContext,
) {
    let user = user();
    let (_, mcp) = bot(&user);
    let made = mcp.call(
        "routine",
        json!({"action": "create", "name": "Reviews", "prompt": LIST_REVIEWS,
            "schedule": "weekdays 08:30"}),
    );
    assert!(!made.error, "{}", made.text);
    // Another bot, named Ada too, which owns none.
    let twin = user
        .call(
            "bot.create",
            json!({"name": "Ada", "look": {"colour": "#4f8cf7"}}),
        )
        .unwrap()["bot"]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let (shell, cx) = window(&user, cx);
    until(&shell, cx, "the bot's page", |cx| present(cx, "bot-header"));
    settle(&shell, cx);

    shell.update_in(cx, |shell, window, cx| {
        shell.open_bot_routines(&twin, window, cx)
    });
    until(&shell, cx, "the Routines showing the twin's", |cx| {
        present(cx, "routines-only")
    });
    settle(&shell, cx);
    assert!(
        !present(cx, "routine-Reviews"),
        "the other Ada's routine is not shown"
    );
}

#[gpui_kit::test]
fn a_routine_that_wakes_the_bot_is_a_row_of_its_settings_with_its_last_wake(
    cx: &mut TestAppContext,
) {
    let user = user();
    let (bot, _) = bot(&user);
    user.call(
        "routine.add",
        json!({"name": "Coach", "bot": bot, "prompt": "Read the exercise",
            "event": {"kind": "signal", "source": "trainer", "name": "exercise-ended"}}),
    )
    .unwrap();
    user.call("routine.run", json!({"routine": "Coach"}))
        .unwrap();
    let (shell, cx) = window(&user, cx);

    open_settings(&shell, &bot, cx);

    until(&shell, cx, "its row", |cx| present(cx, "bot-routine-Coach"));
    settle(&shell, cx);
    assert_eq!(
        label(cx, "bot-routine-Coach-line").as_deref(),
        Some("A program says something (trainer: exercise-ended)")
    );
    let last = label(cx, "bot-routine-Coach-meta").unwrap_or_default();
    assert!(last.contains("Woke Ada"), "{last}");
    // It is in no project: the row opens no page, and the settings stay.
    click(&shell, cx, "bot-routine-Coach");
    assert!(present(cx, "bot-settings-routines-field"));
}
