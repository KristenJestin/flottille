//! The scenario of #1886 in the window: the Tasks tab's form switches `restart_after_stop`, "Start
//! again after Flottille restarts", saves it, and the task's row says it. On GPUI's test platform
//! in front of a real daemon, on a throwaway repository. No window opens on a screen.

use crate::common;

use std::sync::Arc;
use std::time::{Duration, Instant};

use common::User;
use flottille_window::Shell;
use flottille_window::project_settings::{ProjectSettingsPage, Reveal};
use gpui_design_system::omarchy::Environment;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{Entity, TestAppContext, VisualTestContext, px, size};
use serde_json::json;

fn user() -> User {
    let user = User::with_fake_agent();
    std::fs::write(user.path("os-release"), "NAME=Test\nID=test\n").unwrap();
    user
}

/// The project `app` over a throwaway repository, with two servers, a seed and `db-own`.
fn project(user: &User) {
    let folder = user.path("work/app");
    user.git_init(&folder);
    std::fs::write(folder.join("README.md"), "app\n").unwrap();
    user.git(&folder, &["add", "."]);
    user.git(&folder, &["commit", "--quiet", "-m", "start"]);
    user.call("project.add", json!({"folder": folder, "name": "app"}))
        .unwrap();
    let file = user.project_file("app");
    let mut text = std::fs::read_to_string(&file).unwrap();
    text.push_str(
        "\n[tasks.\"api:dev\"]\nline = \"pnpm --filter api dev\"\nserve = true\n\
         [tasks.\"web:dev\"]\nline = \"pnpm --filter web dev\"\nserve = true\n\
         [tasks.seed]\nline = \"tools/db seed\"\n\
         [tasks.db-own]\nline = \"tools/db own\"\n",
    );
    std::fs::write(&file, text).unwrap();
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
    let connect = Arc::new(user.connector());
    let (shell, cx) = cx.add_window_view(|window, cx| Shell::new_polled(connect, window, cx));
    cx.simulate_resize(size(px(1280.), px(2400.)));
    (shell, cx)
}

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

/// Lets every motion end, then draws.
fn settle(cx: &mut VisualTestContext) {
    for _ in 0..90 {
        cx.executor().advance_clock(Duration::from_millis(16));
        cx.update(|window, cx| window.simulate_next_frame(cx));
        cx.run_until_parked();
    }
    cx.update(|window, cx| window.draw(cx).clear(cx));
}

fn label_of(id: &str, cx: &mut VisualTestContext) -> Option<String> {
    let id = id.to_owned();
    cx.update(|window, _| {
        window
            .try_find(id)
            .and_then(|found| found.label().map(str::to_owned))
    })
}

fn click(id: &str, cx: &mut VisualTestContext) {
    let id = id.to_owned();
    cx.update(|window, cx| window.click(id, cx));
}

fn file(user: &User) -> String {
    std::fs::read_to_string(user.project_file("app")).unwrap()
}

#[gpui_kit::test]
fn the_tasks_tab_switches_and_saves_start_again_after_flottille_restarts(cx: &mut TestAppContext) {
    let user = user();
    project(&user);
    let (shell, cx) = window(&user, cx);
    until(&shell, cx, "the project is known", |cx| {
        shell.read_with(cx, |s, _| !s.snapshot().projects.is_empty())
    });
    shell.update_in(cx, |s, window, cx| {
        s.open_project_settings_at("app", Reveal::Tasks, window, cx)
    });
    let settings = |cx: &mut VisualTestContext| -> Option<Entity<ProjectSettingsPage>> {
        shell.read_with(cx, |s, cx| {
            s.main().read(cx).project_settings_page().cloned()
        })
    };
    until(&shell, cx, "the settings are read", |cx| {
        settings(cx).is_some_and(|page| page.read_with(cx, |page, _| page.is_loaded()))
    });
    let section = settings(cx)
        .unwrap()
        .read_with(cx, |p, _| p.tasks().clone());
    until(&shell, cx, "the tasks are listed", |cx| {
        section.read_with(cx, |s, _| s.tasks().is_some_and(|t| t.len() == 4))
    });
    settle(cx);

    click("task-api:dev", cx);
    until(&shell, cx, "the form is open on it", |cx| {
        section.read_with(cx, |s, _| s.is_open())
    });
    settle(cx);
    let id = "task-flag-restart_after_stop";
    assert_eq!(
        label_of(&format!("{id}-label"), cx).as_deref(),
        Some("Start again after Flottille restarts"),
        "the switch has its visible label"
    );
    let knob_right = |cx: &mut VisualTestContext| {
        let knob = cx.update(|window, _| window.find(format!("{id}-knob")).bounds());
        let track = cx.update(|window, _| window.find(format!("{id}-track")).bounds());
        knob.left() - track.left() > track.size.width / 3.
    };
    assert!(!knob_right(cx), "off when the file does not say it");

    click(id, cx);
    cx.executor().advance_clock(Duration::from_millis(16));
    assert!(
        cx.update(|window, cx| window.simulate_next_frame(cx)) > 0,
        "the switch slides"
    );
    settle(cx);
    assert!(knob_right(cx), "on once switched");
    click("save-task", cx);
    until(&shell, cx, "the file holds it", |_| {
        file(&user).contains("restart_after_stop = true")
    });
    until(&shell, cx, "the list holds it", |cx| {
        section.read_with(cx, |s, _| {
            s.tasks().is_some_and(|tasks| {
                tasks
                    .iter()
                    .any(|t| t.name == "api:dev" && t.restart_after_stop)
            })
        })
    });
    settle(cx);

    // Opened again, the form says it; switched off and saved, the file no longer holds it.
    click("task-api:dev", cx);
    until(&shell, cx, "the form is open on it", |cx| {
        section.read_with(cx, |s, _| s.is_open())
    });
    settle(cx);
    assert!(knob_right(cx), "the form reads it");
    click(id, cx);
    settle(cx);
    click("save-task", cx);
    until(&shell, cx, "the file no longer holds it", |_| {
        !file(&user).contains("restart_after_stop")
    });
    until(&shell, cx, "the form closed", |cx| {
        section.read_with(cx, |s, _| !s.is_open())
    });
    settle(cx);
    assert_eq!(
        cx.update(|window, cx| window.simulate_next_frame(cx)),
        0,
        "nothing is redrawn at rest"
    );
}
