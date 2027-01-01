//! A program that is enabled and cannot start is said where a model is chosen, with its reason and
//! the way to its row in Settings (#2757). Claude stands on the fake agent, and Codex is the fake
//! `codex`, whose start check refuses it for an address it asks for. On GPUI's test platform in front
//! of a real daemon with its own temporary HOME and XDG folders. No window opens on a screen.

use crate::common;

use std::sync::Arc;
use std::time::{Duration, Instant};

use common::User;
use flottille_window::link::Connect;
use flottille_window::shell::Selection;
use flottille_window::{Shell, bots};
use gpui_design_system::omarchy::Environment;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{ElementId, Entity, TestAppContext, VisualTestContext, px, size};
use serde_json::json;

const SAID: &str = "Codex · not ready: Codex asks for `chatgpt.com/backend-api/invented`, which \
                    Flottille does not expect";

/// Codex refused by its start check.
fn user() -> User {
    let user = User::with_fake_codex();
    std::fs::create_dir(user.path("fake-claude")).unwrap();
    let claude = user.path("fake-claude/agent");
    std::os::unix::fs::symlink(common::fake_agent(), &claude).unwrap();
    let user = user.with_env("FLOTTILLE_AGENT_COMMAND_CLAUDE", claude.to_str().unwrap());
    user.write_providers("[codex]\nenabled = true\n");
    user.codex_script(json!({"check": {"asks": ["/backend-api/invented"]}}));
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

fn named(id: &str) -> ElementId {
    ElementId::Name(id.to_owned().into())
}

/// What a screen reader is told of `id`, while it is drawn.
fn read(cx: &mut VisualTestContext, id: &str) -> Option<String> {
    let id = named(id);
    cx.update(|window, _| {
        window
            .try_find(id)
            .and_then(|found| found.label().map(str::to_owned))
    })
}

fn click(shell: &Entity<Shell>, cx: &mut VisualTestContext, id: &str) {
    let id = named(id);
    cx.update(|window, cx| window.click(id, cx));
    settle(shell, cx);
}

fn said(shell: &Entity<Shell>, cx: &mut VisualTestContext, id: &str) {
    until(shell, cx, id, |cx| read(cx, id).as_deref() == Some(SAID));
    // It unfolds as it comes: what it holds is there to click once it has.
    settle(shell, cx);
}

/// Settings is in front, and the dialog the link was in is closed.
fn in_settings(shell: &Entity<Shell>, cx: &mut VisualTestContext) {
    until(shell, cx, "Settings opens at the providers", |cx| {
        shell.read_with(cx, |s, _| s.selected() == Some(&Selection::Settings))
    });
}

fn open_project(shell: &Entity<Shell>, cx: &mut VisualTestContext) {
    shell.update_in(cx, |s, window, cx| {
        s.open(Selection::Project("app".into()), window, cx)
    });
    until(shell, cx, "the project's page is shown", |cx| {
        shell.read_with(cx, |s, _| s.composer_of("app").is_some())
    });
    settle(shell, cx);
}

#[gpui_kit::test]
fn a_program_not_ready_is_said_where_a_session_s_model_is_chosen_until_it_is_ready(
    cx: &mut TestAppContext,
) {
    let user = user();
    let (shell, cx) = window(&user, cx);
    open_project(&shell, cx);
    click(&shell, cx, "project-new-session");
    said(&shell, cx, "composer-codex-not-ready");
    let offered = |cx: &mut VisualTestContext| {
        let composer = shell.read_with(cx, |s, _| s.composer_of("app").cloned());
        composer.unwrap().read_with(cx, |c, _| c.offered())
    };
    assert_eq!(offered(cx), ["claude"]);

    // Ready again: offered with no restart, and the line folds away.
    user.codex_script(json!({}));
    user.call("provider.check", json!({"name": "codex"}))
        .unwrap();
    until(&shell, cx, "Codex is offered", |cx| {
        offered(cx) == ["claude", "codex"]
    });
    until(&shell, cx, "the line is gone", |cx| {
        read(cx, "composer-codex-not-ready").is_none()
    });
}

#[gpui_kit::test]
fn a_program_not_ready_is_said_where_a_bot_s_model_is_chosen_and_leads_to_settings(
    cx: &mut TestAppContext,
) {
    let user = user();
    let (shell, cx) = window(&user, cx);
    until(&shell, cx, "the Bots section", |cx| {
        cx.update(|window, _| window.try_find(bots::new_bot_id()).is_some())
    });
    cx.update(|window, cx| window.click(bots::new_bot_id(), cx));
    said(&shell, cx, "new-bot-codex-not-ready");
    settle(&shell, cx);

    click(&shell, cx, "new-bot-codex-not-ready-open");

    in_settings(&shell, cx);
    until(&shell, cx, "the dialog closed", |cx| {
        read(cx, "new-bot-codex-not-ready").is_none()
    });
}

#[gpui_kit::test]
fn a_bot_whose_program_is_not_ready_keeps_it_and_its_settings_say_why(cx: &mut TestAppContext) {
    let user = user();
    user.codex_script(json!({}));
    let made = user
        .call(
            "bot.create",
            json!({"name": "Ada", "look": {"colour": "#3b82f6"}, "mode": "full",
                "models": {"bot_provider": "codex"}}),
        )
        .unwrap();
    let id = made["bot"]["id"].as_str().unwrap().to_owned();
    user.codex_script(json!({"check": {"asks": ["/backend-api/invented"]}}));
    user.call("provider.check", json!({"name": "codex"}))
        .unwrap();
    let (shell, cx) = window(&user, cx);
    until(&shell, cx, "the bot listed", |cx| {
        cx.update(|window, _| window.try_find(bots::bot_row_id(&id)).is_some())
    });
    settle(&shell, cx);
    shell.update_in(cx, |shell, window, cx| {
        shell.open_bot_settings(&id, window, cx)
    });

    said(&shell, cx, "bot-settings-codex-not-ready");
    let shown = user.call("bot.show", json!({"bot": id})).unwrap();
    assert_eq!(shown["bot"]["models"]["bot_provider"], "codex", "{shown:#}");
}

#[gpui_kit::test]
fn a_program_not_ready_is_said_where_a_routine_s_model_is_chosen(cx: &mut TestAppContext) {
    let user = user();
    let (shell, cx) = window(&user, cx);
    open_project(&shell, cx);
    click(&shell, cx, "project-tabs-routines");
    until(&shell, cx, "the tab is read", |cx| {
        cx.update(|window, _| window.try_find(named("routines-empty-new")).is_some())
    });
    click(&shell, cx, "routines-empty-new");

    said(&shell, cx, "routine-codex-not-ready");
    click(&shell, cx, "routine-codex-not-ready-open");
    in_settings(&shell, cx);
}
