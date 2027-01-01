//! The scenarios of ending inactive sessions in the window (`docs/design.md` §5.7), on GPUI's
//! test platform in front of a real daemon, with a throwaway user. The setting is off by default,
//! its days field unfolds when it is switched on, and every movement is animated. No window opens
//! on a screen.

use crate::common;

use std::sync::Arc;
use std::time::{Duration, Instant};

use common::User;
use flottille_window::Shell;
use flottille_window::link::Connect;
use flottille_window::settings::SettingsPage;
use gpui_design_system::omarchy::Environment;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{Entity, TestAppContext, VisualTestContext, px, size};
use serde_json::json;

fn window<'a>(
    user: &User,
    cx: &'a mut TestAppContext,
) -> (Entity<Shell>, &'a mut VisualTestContext) {
    let connect: Connect = Arc::new(user.connector());
    let env = Environment {
        os_release: user.path("os-release"),
        state_home: user.path("state"),
    };
    cx.update(|cx| flottille_window::init_with(env, cx));
    let (shell, cx) = cx.add_window_view(|window, cx| Shell::new_polled(connect, window, cx));
    // Tall enough for the whole Agents tab: the page scrolls, and a click needs the control drawn
    // in view.
    cx.simulate_resize(size(px(1280.), px(4000.)));
    (shell, cx)
}

/// Runs the window until `check` holds: takes what the links sent, then draws what changed.
fn until(
    shell: &Entity<Shell>,
    cx: &mut VisualTestContext,
    what: &str,
    check: impl Fn(&mut VisualTestContext) -> bool,
) {
    let deadline = Instant::now() + Duration::from_secs(20);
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

/// Lets every motion end.
fn settle(cx: &mut VisualTestContext) {
    run_for(Duration::from_millis(1_440), cx);
    cx.update(|window, cx| window.draw(cx).clear(cx));
}

fn run_for(by: Duration, cx: &mut VisualTestContext) {
    let step = Duration::from_millis(16);
    let mut gone = Duration::ZERO;
    while gone < by {
        cx.executor().advance_clock(step);
        cx.update(|window, cx| window.simulate_next_frame(cx));
        cx.run_until_parked();
        gone += step;
    }
}

/// Opens Settings, once the page knows the setting.
fn open_sessions(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> Entity<SettingsPage> {
    cx.update(|window, cx| window.click("settings", cx));
    until(shell, cx, "the settings page is shown", |cx| {
        shell.read_with(cx, |s, cx| s.main().read(cx).settings_page().is_some())
    });
    settle(cx);
    let page = shell
        .read_with(cx, |s, cx| s.main().read(cx).settings_page().cloned())
        .unwrap();
    until(shell, cx, "the page knows the setting", |cx| {
        page.read_with(cx, |p, _| p.sessions_known())
    });
    settle(cx);
    page
}

#[gpui_kit::test]
fn the_setting_chosen_from_elsewhere_is_followed_by_the_page(cx: &mut TestAppContext) {
    let user = User::new();
    let (shell, cx) = window(&user, cx);
    let page = open_sessions(&shell, cx);

    user.call("sessions.set", json!({"days": 14})).unwrap();

    until(&shell, cx, "the page shows 14", |cx| {
        page.read_with(cx, |p, _| p.sessions_said() == Some(Some(14)))
    });
}
