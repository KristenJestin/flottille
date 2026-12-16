//! The bots in the window (`docs/bots.md`, "In the window"): the Bots section heads the sidebar
//! above the projects, New bot makes one through `bot.create` with a name, a look and an empty
//! role, the default bot opens at start, and its page's "⋯" has no Stop or Start; a new bot's row
//! unfolds. On GPUI's test platform in front of a real daemon with its own temporary HOME and XDG
//! folders, a fake agent and a throwaway repository. No window opens on a screen.

use crate::common;

use std::sync::Arc;
use std::time::{Duration, Instant};

use common::User;
use flottille_window::Shell;
use flottille_window::link::Connect;
use gpui_design_system::omarchy::Environment;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{Entity, TestAppContext, VisualTestContext, px, size};
use serde_json::{Value, json};

fn user() -> User {
    let user = User::with_fake_agent();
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

fn present(cx: &mut VisualTestContext, id: impl Into<gpui_kit::ElementId>) -> bool {
    let id = id.into();
    cx.update(|window, _| window.try_find(id).is_some())
}

fn top(cx: &mut VisualTestContext, id: impl Into<gpui_kit::ElementId>) -> f32 {
    let id = id.into();
    cx.update(|window, _| f32::from(window.try_find(id).unwrap().bounds().origin.y))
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

/// A bot named `name` made through the daemon: its id.
fn made(user: &User, name: &str, default: bool) -> String {
    let made = user
        .call(
            "bot.create",
            json!({"name": name, "look": {"colour": "#4f8cf7"}, "default": default}),
        )
        .unwrap();
    made["bot"]["id"].as_str().unwrap().to_owned()
}

fn bots(user: &User) -> Vec<Value> {
    user.call("bot.list", json!({})).unwrap()["bots"]
        .as_array()
        .unwrap()
        .clone()
}

#[gpui_kit::test]
fn the_bots_section_sits_above_the_projects(cx: &mut TestAppContext) {
    let user = user();
    let id = made(&user, "Ada", false);
    let (shell, cx) = window(&user, cx);

    until(&shell, cx, "the bot's row", |cx| {
        present(cx, flottille_window::bots::bot_row_id(&id))
    });
    settle(&shell, cx);

    let bots = top(cx, flottille_window::bots::section_id());
    let projects = top(cx, "add-project");
    assert!(
        bots < projects,
        "the Bots section at {bots}, the projects at {projects}"
    );
    assert!(present(cx, flottille_window::bots::new_bot_id()));
    assert_eq!(
        label(cx, flottille_window::bots::bot_state_id(&id)).as_deref(),
        Some("At rest")
    );
}

#[gpui_kit::test]
fn new_bot_makes_one_through_bot_create_with_only_a_name_a_look_and_an_empty_role(
    cx: &mut TestAppContext,
) {
    let user = user();
    let (shell, cx) = window(&user, cx);
    until(&shell, cx, "the Bots section", |cx| {
        present(cx, flottille_window::bots::new_bot_id())
    });

    click(&shell, cx, flottille_window::bots::new_bot_id());
    assert!(shell.read_with(cx, |shell, cx| shell.new_bot_dialog().read(cx).is_open()));
    for field in [
        "new-bot-name",
        "new-bot-colour",
        "new-bot-icon",
        "new-bot-role",
    ] {
        assert!(present(cx, field), "{field}");
    }
    let role = shell.read_with(cx, |shell, cx| {
        shell
            .new_bot_dialog()
            .read(cx)
            .role_field()
            .read(cx)
            .value()
            .to_string()
    });
    assert_eq!(role, "");
    click(&shell, cx, "new-bot-name");
    cx.simulate_input("Ada");
    settle(&shell, cx);
    click(&shell, cx, "new-bot-create");

    until(&shell, cx, "the bot made", |_| !bots(&user).is_empty());
    let made = bots(&user);
    assert_eq!(made.len(), 1);
    assert_eq!(made[0]["name"], "Ada");
    assert_eq!(made[0]["role"], "");
    assert!(made[0]["look"]["colour"].is_string(), "{}", made[0]);
    let id = made[0]["id"].as_str().unwrap().to_owned();
    until(&shell, cx, "its page open", |cx| {
        label(cx, "bot-title").as_deref() == Some("Ada")
    });
    assert!(present(cx, flottille_window::bots::bot_row_id(&id)));
}

#[gpui_kit::test]
fn the_default_bot_opens_at_start(cx: &mut TestAppContext) {
    let user = user();
    made(&user, "Grace", false);
    made(&user, "Ada", true);

    let (shell, cx) = window(&user, cx);

    until(&shell, cx, "the default bot's page", |cx| {
        label(cx, "bot-title").as_deref() == Some("Ada")
    });
    assert!(present(cx, "bot-header"));
    assert!(!present(cx, "session-rail"));
}

#[gpui_kit::test]
fn the_bots_menu_has_no_stop_or_start(cx: &mut TestAppContext) {
    let user = user();
    made(&user, "Ada", true);
    let (shell, cx) = window(&user, cx);
    until(&shell, cx, "the bot's page", |cx| present(cx, "bot-header"));

    click(&shell, cx, flottille_window::bots::bot_menu_id());

    let entries: Vec<Option<String>> = [
        "bot-menu-settings-label",
        "bot-menu-default-label",
        "bot-menu-remove-label",
    ]
    .into_iter()
    .map(|id| label(cx, id))
    .collect();
    assert_eq!(
        entries,
        [
            Some("Settings…".to_owned()),
            Some("Mark as default".to_owned()),
            Some("Remove bot…".to_owned())
        ]
    );
    for gone in ["session-stop", "session-end", "bot-stop", "bot-start"] {
        assert!(!present(cx, gone), "{gone}");
    }
}

#[gpui_kit::test]
fn a_new_bots_row_unfolds_into_the_section(cx: &mut TestAppContext) {
    let user = user();
    let (shell, cx) = window(&user, cx);
    until(&shell, cx, "the Bots section", |cx| {
        present(cx, flottille_window::bots::new_bot_id())
    });
    settle(&shell, cx);

    let id = made(&user, "Ada", false);
    let item = gpui_kit::ElementId::Name(format!("bot-item-{id}").into());
    until(&shell, cx, "its row", |cx| present(cx, item.clone()));
    let mut heights = Vec::new();
    for _ in 0..20 {
        heights.push(cx.update(|window, _| {
            window
                .try_find(item.clone())
                .map_or(0., |found| f32::from(found.bounds().size.height))
        }));
        step(&shell, cx);
    }
    let last = *heights.last().unwrap();
    assert!(last > 0.0, "{heights:?}");
    assert!(
        heights.iter().any(|height| *height < last),
        "it appeared at once: {heights:?}"
    );
}
