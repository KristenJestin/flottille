//! The scenarios of a pinned session in the window (#1957): "Stays open: never closed for
//! inactivity" in the session's menus pins and unpins it through `agent.pin`, a small pin after
//! its row's title unfolds and folds away with it, and the rail says it once. On GPUI's test
//! platform in front of a real daemon whose agents are the fake ACP agent, with a throwaway user.
//! No window opens on a screen.

use crate::common;

use std::sync::Arc;
use std::time::{Duration, Instant};

use common::User;
use flottille_window::Shell;
use flottille_window::session::{PINNED, SessionPage};
use flottille_window::tree::{session_id, session_pin_id, session_pinned_id};
use gpui_kit::test::{ClickOptions, TestWindowExt};
use gpui_kit::{Entity, MouseButton, TestAppContext, VisualTestContext, point, px, size};
use serde_json::json;

fn user() -> User {
    let user = User::with_fake_agent();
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

/// A session the user starts in `app`, its first turn ended: its id.
fn start(user: &User) -> String {
    let answer = user
        .call("agent.start", json!({"project": "app", "message": "hello"}))
        .unwrap();
    let id = answer["agent"]["id"].as_str().unwrap().to_owned();
    let deadline = Instant::now() + Duration::from_secs(20);
    while user.call("agent.show", json!({"agent": id})).unwrap()["agent"]["state"] != "idle" {
        assert!(Instant::now() < deadline, "the first turn never ended");
        std::thread::sleep(Duration::from_millis(50));
    }
    id
}

fn pinned(user: &User, id: &str) -> bool {
    user.call("agent.show", json!({"agent": id})).unwrap()["agent"]["pinned"] == true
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

fn until(
    shell: &Entity<Shell>,
    cx: &mut VisualTestContext,
    what: &str,
    check: impl Fn(&mut VisualTestContext) -> bool,
) {
    let deadline = Instant::now() + Duration::from_secs(25);
    loop {
        shell.update_in(cx, |shell, window, cx| shell.poll(window, cx));
        // The window's clock moves as a frame's worth: what unfolds or folds away gets there.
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

fn one_frame(cx: &mut VisualTestContext) {
    cx.executor().advance_clock(Duration::from_millis(16));
    cx.update(|window, cx| window.simulate_next_frame(cx));
    cx.run_until_parked();
}

fn settle(cx: &mut VisualTestContext) {
    for _ in 0..40 {
        one_frame(cx);
    }
}

fn present(cx: &mut VisualTestContext, id: impl Into<gpui_kit::ElementId>) -> bool {
    let id = id.into();
    cx.update(|window, _| window.try_find(id).is_some())
}

fn width(cx: &mut VisualTestContext, id: impl Into<gpui_kit::ElementId>) -> f32 {
    let id = id.into();
    cx.update(|window, _| f32::from(window.find(id).bounds().size.width))
}

/// The window, once the session `id` has its row in the sidebar.
fn with_row<'a>(
    user: &User,
    id: &str,
    cx: &'a mut TestAppContext,
) -> (Entity<Shell>, &'a mut VisualTestContext) {
    let (shell, cx) = window(user, cx);
    until(&shell, cx, "the session's row", |cx| {
        present(cx, session_id(id))
    });
    settle(cx);
    (shell, cx)
}

fn right_click_row(id: &str, cx: &mut VisualTestContext) {
    let row = session_id(id);
    cx.update(|window, cx| {
        window.click_with_options(
            row,
            ClickOptions::new()
                .with_button(MouseButton::Right)
                .with_offset(point(px(40.), px(10.))),
            cx,
        )
    });
    settle(cx);
}

fn open_session(
    shell: &Entity<Shell>,
    id: &str,
    cx: &mut VisualTestContext,
) -> Entity<SessionPage> {
    cx.update(|window, cx| window.click(session_id(id), cx));
    until(shell, cx, "the session's page shows", |cx| {
        shell.read_with(cx, |s, cx| {
            s.main()
                .read(cx)
                .session_page()
                .is_some_and(|page| !page.read(cx).tree().is_empty())
        })
    });
    settle(cx);
    shell
        .read_with(cx, |s, cx| s.main().read(cx).session_page().cloned())
        .unwrap()
}

#[gpui_kit::test]
fn the_row_menu_entry_pins_and_unpins_the_session_through_agent_pin(cx: &mut TestAppContext) {
    let user = user();
    let id = start(&user);
    let (shell, cx) = with_row(&user, &id, cx);

    right_click_row(&id, cx);
    assert!(present(cx, session_pin_id(&id)), "the entry is in the menu");
    cx.update(|window, cx| window.click(session_pin_id(&id), cx));
    until(&shell, cx, "the pin", |_| pinned(&user, &id));

    until(&shell, cx, "the row's pin", |cx| {
        present(cx, session_pinned_id(&id))
    });
    settle(cx);
    right_click_row(&id, cx);
    cx.update(|window, cx| window.click(session_pin_id(&id), cx));
    until(&shell, cx, "the unpin", |_| !pinned(&user, &id));
}

#[gpui_kit::test]
fn the_row_s_pin_unfolds_when_pinned_and_folds_away_when_unpinned(cx: &mut TestAppContext) {
    let user = user();
    let id = start(&user);
    let (shell, cx) = with_row(&user, &id, cx);
    assert!(!present(cx, session_pinned_id(&id)), "no pin at first");

    user.call("agent.pin", json!({"agent": id, "pinned": true}))
        .unwrap();
    until(&shell, cx, "the pin comes", |cx| {
        present(cx, session_pinned_id(&id))
    });
    let coming = width(cx, session_pinned_id(&id));
    settle(cx);
    let full = width(cx, session_pinned_id(&id));
    assert!(full > 0.0, "{full}");
    assert!(coming < full, "it unfolds: {coming} then {full}");

    user.call("agent.pin", json!({"agent": id, "pinned": false}))
        .unwrap();
    until(&shell, cx, "the pin starts to leave", |cx| {
        !present(cx, session_pinned_id(&id)) || width(cx, session_pinned_id(&id)) < full
    });
    assert!(
        present(cx, session_pinned_id(&id)),
        "it folds away, not gone at once"
    );
    settle(cx);
    assert!(!present(cx, session_pinned_id(&id)), "and is gone");
}

#[gpui_kit::test]
fn the_rail_menu_entry_pins_the_session_and_the_rail_says_it_once(cx: &mut TestAppContext) {
    let user = user();
    let id = start(&user);
    let (shell, cx) = with_row(&user, &id, cx);
    let _page = open_session(&shell, &id, cx);
    assert!(!present(cx, "rail-pinned"), "nothing said while unpinned");

    common::open_rail_menu(cx);
    settle(cx);
    assert!(present(cx, "rail-agent-pin"), "the entry is in the menu");
    cx.update(|window, cx| window.click("rail-agent-pin", cx));
    until(&shell, cx, "the pin", |_| pinned(&user, &id));

    until(&shell, cx, "the rail's line", |cx| {
        present(cx, "rail-pinned")
    });
    settle(cx);
    let said = cx.update(|window, _| {
        window
            .find("rail-pinned")
            .label()
            .map(str::to_owned)
            .unwrap_or_default()
    });
    assert_eq!(said, PINNED);

    user.call("agent.pin", json!({"agent": id, "pinned": false}))
        .unwrap();
    until(&shell, cx, "the line leaves", |cx| {
        !present(cx, "rail-pinned")
    });
}
