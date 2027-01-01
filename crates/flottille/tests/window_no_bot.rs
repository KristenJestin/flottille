//! With no bot yet (#2692): the page of the validated prototype, a boat on the water and one button
//! which makes the first bot. The water moves while something just happened, and lies flat after;
//! with reduced motion it never moves; whoever has projects and sessions and no bot finds them as
//! before. On GPUI's test platform in front of a real daemon with its own temporary HOME and XDG
//! folders and the fake agent. No window opens on a screen.

use crate::common;

use std::sync::Arc;
use std::time::{Duration, Instant};

use common::User;
use flottille_window::Shell;
use flottille_window::link::Connect;
use flottille_window::no_bot::NoBot;
use flottille_window::shell::Selection;
use flottille_window::tree::session_id;
use gpui_design_system::omarchy::Environment;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{ElementId, Entity, Modifiers, TestAppContext, VisualTestContext, point, px, size};
use serde_json::json;

const FRAME: Duration = Duration::from_millis(16);

fn user() -> User {
    let user = User::with_fake_agent();
    std::fs::write(user.path("os-release"), "NAME=Test\nID=test\n").unwrap();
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
    cx.simulate_resize(size(px(1440.), px(900.)));
    (shell, cx)
}

/// One frame of the window: how many animation frames were asked.
fn step(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> usize {
    shell.update_in(cx, |shell, window, cx| shell.poll(window, cx));
    cx.executor().advance_clock(FRAME);
    cx.run_until_parked();
    let asked = cx.update(|window, cx| window.simulate_next_frame(cx));
    cx.run_until_parked();
    asked
}

fn run(shell: &Entity<Shell>, cx: &mut VisualTestContext, seconds: f32) {
    for _ in 0..(seconds / FRAME.as_secs_f32()) as usize {
        step(shell, cx);
    }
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

fn present(cx: &mut VisualTestContext, id: impl Into<ElementId>) -> bool {
    let id = id.into();
    cx.update(|window, _| window.try_find(id).is_some())
}

fn label(cx: &mut VisualTestContext, id: &'static str) -> Option<String> {
    cx.update(|window, _| {
        window
            .try_find(id)
            .and_then(|found| found.label().map(str::to_owned))
    })
}

fn page(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> Option<Entity<NoBot>> {
    shell.read_with(cx, |shell, cx| shell.main().read(cx).no_bot_page().cloned())
}

/// The page that says there is no bot, once it is shown.
fn shown(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> Entity<NoBot> {
    until(shell, cx, "the page with no bot", |cx| {
        present(cx, "first-bot")
    });
    page(shell, cx).expect("the page")
}

fn moves(page: &Entity<NoBot>, cx: &mut VisualTestContext) -> bool {
    page.read_with(cx, |page, cx| page.sea().read(cx).moves())
}

fn waves(page: &Entity<NoBot>, cx: &mut VisualTestContext) -> f32 {
    page.read_with(cx, |page, cx| page.sea().read(cx).waves())
}

fn boat(page: &Entity<NoBot>, cx: &mut VisualTestContext) -> (f32, f32, f32) {
    page.read_with(cx, |page, cx| page.sea().read(cx).boat())
}

/// The frames drawn over `seconds` of the window's clock, and the animation frames asked. What the
/// daemon answers meanwhile waits: it has the window drawn again for itself, not for the sea.
fn frames(cx: &mut VisualTestContext, seconds: f32) -> (u64, usize) {
    cx.update(|window, _| window.reset_layout_stats());
    let mut asked = 0;
    for _ in 0..(seconds / FRAME.as_secs_f32()) as usize {
        cx.executor().advance_clock(FRAME);
        cx.run_until_parked();
        asked += cx.update(|window, cx| window.simulate_next_frame(cx));
        cx.run_until_parked();
    }
    (cx.update(|window, _| window.layout_stats().frames), asked)
}

/// The pointer goes along the page, over the water.
fn pass_over(cx: &mut VisualTestContext) {
    for x in [700., 730., 760.] {
        cx.simulate_mouse_move(point(px(x), px(640.)), None, Modifiers::default());
    }
}

#[gpui_kit::test]
fn with_no_bot_one_button_makes_the_first_and_the_boat_sails(cx: &mut TestAppContext) {
    let user = user();
    let (shell, cx) = window(&user, cx);
    let page = shown(&shell, cx);
    assert_eq!(label(cx, "no-bot-title").as_deref(), Some("No bot yet"));
    assert_eq!(
        label(cx, "no-bot-what-to-do").as_deref(),
        Some("Give the first one a name and something to look after.")
    );
    assert!(!present(cx, "add-first-project"), "one button");
    assert!(present(cx, "add-project"), "the list adds a project");
    run(&shell, cx, 1.);
    assert!(!present(cx, "bots-none"), "said once in the window");
    let sails =
        |cx: &mut VisualTestContext| page.read_with(cx, |page, cx| page.sea().read(cx).sails());
    assert!(sails(cx) < 0.1, "no wind yet");

    cx.update(|window, cx| window.click("first-bot", cx));
    run(&shell, cx, 1.);
    let dialog = shell.read_with(cx, |shell, _| shell.new_bot_dialog().clone());
    assert!(dialog.read_with(cx, |dialog, _| dialog.is_open()));
    assert!(sails(cx) > 0.7, "the wind is in the sails: {}", sails(cx));
}

#[gpui_kit::test]
fn at_rest_no_frame_is_drawn_and_what_happens_moves_the_water_again(cx: &mut TestAppContext) {
    let user = user();
    let (shell, cx) = window(&user, cx);
    let page = shown(&shell, cx);
    run(&shell, cx, 1.);
    assert!(waves(&page, cx) > 2., "it moves as it is shown");

    // While it moves, the sea alone is drawn, thirty times a second at most: fifteen in a window
    // that has not the focus (`clock.rs`), so thirty in two seconds, one more or less by where the
    // first falls between two ticks.
    assert!(!cx.update(|window, _| window.is_window_active()));
    let renders = |cx: &mut VisualTestContext| {
        let of_the_shell = shell.read_with(cx, |shell, _| shell.renders());
        (of_the_shell, page.read_with(cx, |page, _| page.renders()))
    };
    let before = renders(cx);
    let (drawn, asked) = frames(cx, 2.);
    assert!((29..=31).contains(&drawn), "{drawn} frames in 2 s");
    assert_eq!(asked, 0, "on the window's clock");
    assert_eq!(renders(cx), before, "nothing around it is built again");

    let rests = |cx: &mut VisualTestContext, after: &str| {
        run(&shell, cx, 10.);
        assert!(!moves(&page, cx), "it rests after {after}");
        assert_eq!(waves(&page, cx), 0., "flat after {after}");
        assert_eq!(frames(cx, 10.), (0, 0), "at rest after {after}");
    };
    rests(cx, "its arrival");

    pass_over(cx);
    run(&shell, cx, 0.2);
    assert!(waves(&page, cx) > 1., "a wave where the pointer passes");
    rests(cx, "the pointer");

    cx.simulate_resize(size(px(1300.), px(900.)));
    run(&shell, cx, 1.);
    assert!(moves(&page, cx), "its place changed size");
    rests(cx, "a new size");
}

#[gpui_kit::test]
fn with_reduced_motion_the_sea_is_flat_and_the_boat_still(cx: &mut TestAppContext) {
    let user = user();
    cx.update(|cx| cx.set_reduce_motion(true));
    let (shell, cx) = window(&user, cx);
    let page = shown(&shell, cx);
    let still = boat(&page, cx);
    assert_eq!(still.2, 0., "it does not lean");
    let holds = |cx: &mut VisualTestContext, what: &str| {
        for _ in 0..60 {
            step(&shell, cx);
            assert!(!moves(&page, cx), "{what}");
            assert_eq!(waves(&page, cx), 0., "{what}");
            assert_eq!(boat(&page, cx), still, "{what}");
        }
    };
    holds(cx, "as it is shown");
    pass_over(cx);
    holds(cx, "under the pointer");
    assert_eq!(frames(cx, 5.), (0, 0));
    cx.update(|window, cx| window.click("first-bot", cx));
    holds(cx, "as New bot opens");
}

#[gpui_kit::test]
fn a_user_with_sessions_and_no_bot_still_finds_them(cx: &mut TestAppContext) {
    let user = user();
    let folder = user.path("work/app");
    user.git_init(&folder);
    std::fs::write(folder.join("README.md"), "app\n").unwrap();
    user.git(&folder, &["add", "."]);
    user.git(&folder, &["commit", "--quiet", "-m", "start"]);
    user.call("project.add", json!({"folder": folder, "name": "app"}))
        .unwrap();
    let started = user
        .call("agent.start", json!({"project": "app", "message": "hello"}))
        .unwrap();
    let id = started["agent"]["id"].as_str().unwrap().to_owned();
    let (shell, cx) = window(&user, cx);
    until(&shell, cx, "its row", |cx| present(cx, session_id(&id)));
    let selected = |cx: &mut VisualTestContext| shell.read_with(cx, |s, _| s.selected().cloned());
    // The window opens on their project, as it did: the boat takes the place of nothing.
    assert_eq!(selected(cx), Some(Selection::Project("app".into())));
    assert!(page(&shell, cx).is_none());
    assert!(!present(cx, "first-bot"));
    run(&shell, cx, 1.);
    assert!(present(cx, "bots-none"), "the list says there is no bot");

    cx.update(|window, cx| window.click(session_id(&id), cx));
    run(&shell, cx, 1.);
    assert_eq!(selected(cx), Some(Selection::Session(id)));
    assert!(page(&shell, cx).is_none());

    // The project hidden, there is nothing else to show; shown again, it is found again.
    shell.update_in(cx, |shell, window, cx| {
        shell.open(Selection::Project("app".into()), window, cx);
        shell.hide_project("app", window, cx);
    });
    shown(&shell, cx);
    shell.update_in(cx, |shell, window, cx| {
        shell.show_project("app", window, cx)
    });
    until(&shell, cx, "the project's page", |cx| {
        !present(cx, "first-bot")
    });
    assert_eq!(selected(cx), Some(Selection::Project("app".into())));
}

#[gpui_kit::test]
fn with_a_bot_and_no_project_the_empty_page_adds_a_project_as_before(cx: &mut TestAppContext) {
    let user = user();
    user.call(
        "bot.create",
        json!({"name": "Ada", "look": {"colour": "#4f8cf7"}, "default": false}),
    )
    .unwrap();
    let (shell, cx) = window(&user, cx);
    until(&shell, cx, "the empty page", |cx| {
        present(cx, "add-first-project")
    });
    assert!(page(&shell, cx).is_none());
    assert!(!present(cx, "first-bot"));
}
