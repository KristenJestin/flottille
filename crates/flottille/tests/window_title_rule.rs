//! The title rule in the window (#1889): the user's for every project in Settings › Agents
//! ("Session titles"), the project's in its Settings' Instructions, each a value row whose Edit
//! opens its dialog, saved by the daemon and said in a toast. On GPUI's test platform in front of
//! a real daemon in temporary folders. No window opens on a screen.

use crate::common;

use std::sync::Arc;
use std::time::{Duration, Instant};

use common::User;
use flottille_window::Shell;
use flottille_window::project_settings::ProjectSettingsPage;
use flottille_window::settings::SettingsPage;
use flottille_window::shell::Selection;
use gpui_design_system::omarchy::Environment;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{Entity, TestAppContext, VisualTestContext, px, size};
use serde_json::{Value, json};

const GLOBAL: &str = "Start with the ticket's key, then what is done";
const OWN: &str = "Name the screen first, then the change";

fn user() -> User {
    let user = User::with_fake_providers();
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

fn window<'a>(
    user: &User,
    cx: &'a mut TestAppContext,
) -> (Entity<Shell>, &'a mut VisualTestContext) {
    let env = Environment {
        os_release: user.path("os-release"),
        state_home: user.path("state"),
    };
    cx.update(|cx| flottille_window::init_with(env, cx));
    let connect: flottille_window::link::Connect = Arc::new(user.connector());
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
    // A whole frame: a view drawn again from its cache registers none of its elements.
    cx.update(|window, cx| window.draw(cx).clear(cx));
}

fn present(cx: &mut VisualTestContext, id: &str) -> bool {
    cx.update(|window, _| window.try_find(id.to_owned()).is_some())
}

fn label(cx: &mut VisualTestContext, id: &str) -> Option<String> {
    cx.update(|window, _| {
        window
            .try_find(id.to_owned())
            .and_then(|found| found.label().map(str::to_owned))
    })
}

/// A dialog's action, clicked as the dialog draws it: its button is no element a test finds.
fn press(cx: &mut VisualTestContext, id: &str) {
    let id = id.to_owned();
    cx.update(|window, cx| window.click(id, cx));
    settle(cx);
}

/// Waits for the element to be drawn, then clicks it.
fn click(shell: &Entity<Shell>, cx: &mut VisualTestContext, id: &str) {
    until(shell, cx, &format!("{id} is drawn"), |cx| present(cx, id));
    let id = id.to_owned();
    cx.update(|window, cx| window.click(id, cx));
    settle(cx);
}

fn toast_said(shell: &Entity<Shell>, what: &str, cx: &mut VisualTestContext) {
    until(shell, cx, &format!("a toast says {what}"), |cx| {
        shell.read_with(cx, |s, cx| {
            s.toasts()
                .read(cx)
                .toasts()
                .any(|toast| toast.title().contains(what))
        })
    });
}

fn open_settings(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> Entity<SettingsPage> {
    cx.update(|window, cx| window.click("settings", cx));
    until(shell, cx, "the settings page is shown", |cx| {
        shell.read_with(cx, |s, cx| s.main().read(cx).settings_page().is_some())
    });
    let page = shell
        .read_with(cx, |s, cx| s.main().read(cx).settings_page().cloned())
        .unwrap();
    until(shell, cx, "the providers are listed", |cx| {
        page.read_with(cx, |p, _| p.providers().known)
    });
    settle(cx);
    page
}

fn open_project_settings(
    shell: &Entity<Shell>,
    cx: &mut VisualTestContext,
) -> Entity<ProjectSettingsPage> {
    shell.update_in(cx, |s, window, cx| {
        s.open(Selection::ProjectSettings("app".into()), window, cx)
    });
    until(shell, cx, "the project's settings are read", |cx| {
        shell
            .read_with(cx, |s, cx| {
                s.main().read(cx).project_settings_page().cloned()
            })
            .is_some_and(|page| page.read_with(cx, |page, _| page.is_loaded()))
    });
    settle(cx);
    shell
        .read_with(cx, |s, cx| {
            s.main().read(cx).project_settings_page().cloned()
        })
        .unwrap()
}

#[gpui_kit::test]
fn the_global_title_rule_saves_and_shows_in_settings(cx: &mut TestAppContext) {
    let user = user();
    let (shell, cx) = window(&user, cx);
    let page = open_settings(&shell, cx);
    click(&shell, cx, "settings-tabs-agents");
    let section = page.read_with(cx, |page, _| page.title_rule().clone());

    // Its section, under New sessions, says none while the user wrote none.
    until(&shell, cx, "the section is drawn", |cx| {
        present(cx, "global-title-rule-section-title")
    });
    assert_eq!(
        label(cx, "global-title-rule-section-title").as_deref(),
        Some("Session titles")
    );
    assert_eq!(
        label(cx, "global-title-rule-value").as_deref(),
        Some("None")
    );
    cx.update(|window, _| {
        let y = |id: &str| window.find(id.to_owned()).bounds().origin.y;
        assert!(y("new-sessions-title") < y("global-title-rule-section-title"));
    });

    // Edit opens its dialog, the field focused; Save writes it and the toast says so.
    click(&shell, cx, "global-title-rule-edit");
    assert!(present(cx, "global-title-rule-dialog-title"));
    assert_eq!(
        label(cx, "global-title-rule-input-field-label").as_deref(),
        Some("Title rule")
    );
    section.update_in(cx, |s, window, cx| s.type_text(GLOBAL, window, cx));
    settle(cx);
    assert!(section.read_with(cx, |s, cx| s.savable(cx)));
    press(cx, "global-title-rule-save");
    toast_said(&shell, "Title rule saved", cx);
    until(&shell, cx, "the row says the rule", |cx| {
        label(cx, "global-title-rule-value").as_deref() == Some(GLOBAL)
    });
    assert!(
        !section.read_with(cx, |s, _| s.is_open()),
        "the dialog closed"
    );
    assert_eq!(
        user.call("provider.list", Value::Null).unwrap()["new_session_title_rule"],
        GLOBAL
    );

    // A rule past 500 characters is refused under its field, nothing written.
    // The toast of the save lies over Edit: the dialog opens as Edit opens it.
    section.update_in(cx, |s, window, cx| s.edit(window, cx));
    settle(cx);
    let long = "word ".repeat(101);
    section.update_in(cx, |s, window, cx| s.type_text(&long, window, cx));
    settle(cx);
    press(cx, "global-title-rule-save");
    until(&shell, cx, "the refusal is said", |cx| {
        section.read_with(cx, |s, _| s.problem().is_some())
    });
    let problem = section.read_with(cx, |s, _| s.problem().unwrap().to_owned());
    assert!(problem.contains("500 characters"), "{problem}");
    assert_eq!(
        user.call("provider.list", Value::Null).unwrap()["new_session_title_rule"],
        GLOBAL
    );
}

#[gpui_kit::test]
fn the_project_title_rule_saves_and_shows_in_its_instructions(cx: &mut TestAppContext) {
    let user = user();
    let (shell, cx) = window(&user, cx);
    let page = open_project_settings(&shell, cx);
    click(&shell, cx, "project-settings-tabs-instructions");
    let section = page.read_with(cx, |page, _| page.convention("title_rule").clone());

    until(&shell, cx, "the section is drawn", |cx| {
        present(cx, "title-rule-section-app-title")
    });
    assert_eq!(
        label(cx, "title-rule-value-app").as_deref(),
        Some("The global rule")
    );
    cx.update(|window, _| {
        let y = |id: &str| window.find(id.to_owned()).bounds().origin.y;
        assert!(y("rules-title") < y("title-rule-section-app-title"));
    });

    click(&shell, cx, "title-rule-edit-app");
    assert!(present(cx, "title-rule-dialog-app-title"));
    section.update_in(cx, |s, window, cx| s.type_text(OWN, window, cx));
    settle(cx);
    press(cx, "title-rule-save-app");
    toast_said(&shell, "Title rule saved", cx);
    until(&shell, cx, "the row says the rule", |cx| {
        label(cx, "title-rule-value-app").as_deref() == Some(OWN)
    });
    let file = std::fs::read_to_string(user.project_file("app")).unwrap();
    assert!(file.contains(&format!("title_rule = \"{OWN}\"")), "{file}");

    // Emptied, the project follows the global rule again, and its row says so.
    // The toast of the save lies over Edit: the dialog opens as Edit opens it.
    section.update_in(cx, |s, window, cx| s.edit(window, cx));
    settle(cx);
    section.update_in(cx, |s, window, cx| s.type_text("", window, cx));
    settle(cx);
    press(cx, "title-rule-save-app");
    until(&shell, cx, "the row says the global rule", |cx| {
        label(cx, "title-rule-value-app").as_deref() == Some("The global rule")
    });
    let file = std::fs::read_to_string(user.project_file("app")).unwrap();
    assert!(!file.contains("title_rule"), "{file}");
    settle(cx);
    assert_eq!(
        cx.update(|window, cx| window.simulate_next_frame(cx)),
        0,
        "nothing moves at rest"
    );
}
