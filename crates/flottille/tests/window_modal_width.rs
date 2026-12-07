//! The Settings modal and a project's settings modal as wide as their content (#1689): the
//! header's title and close button line up with the tabs and the sections, one inner padding all
//! around; the modal still fits a narrow window. A short field is as wide as what it holds, a long
//! text keeps the column's width. On GPUI's test platform in front of a real daemon in temporary
//! folders. No window opens on a screen.

use crate::common;

use std::sync::Arc;
use std::time::{Duration, Instant};

use common::User;
use flottille_window::Shell;
use flottille_window::settings::SettingsPage;
use flottille_window::shell::Selection;
use gpui_design_system::omarchy::Environment;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{Bounds, Entity, Pixels, TestAppContext, VisualTestContext, px, size};
use serde_json::json;

fn user() -> User {
    let user = User::with_fake_providers();
    std::fs::write(user.path("os-release"), "NAME=Test\nID=test\n").unwrap();
    user
}

/// A project over a throwaway repository.
fn project(user: &User, name: &str) {
    let folder = user.path(&format!("work/{name}"));
    user.git_init(&folder);
    std::fs::write(folder.join("README.md"), format!("{name}\n")).unwrap();
    user.git(&folder, &["add", "README.md"]);
    user.git(&folder, &["commit", "--quiet", "-m", "start"]);
    user.call("project.add", json!({"folder": folder, "name": name}))
        .unwrap();
}

fn window<'a>(
    user: &User,
    width: f32,
    cx: &'a mut TestAppContext,
) -> (Entity<Shell>, &'a mut VisualTestContext) {
    let env = Environment {
        os_release: user.path("os-release"),
        state_home: user.path("state"),
    };
    cx.update(|cx| flottille_window::init_with(env, cx));
    let connect: flottille_window::link::Connect = Arc::new(user.connector());
    let (shell, cx) = cx.add_window_view(|window, cx| Shell::new_polled(connect, window, cx));
    cx.simulate_resize(size(px(width), px(1600.)));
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
        cx.executor().advance_clock(Duration::from_millis(50));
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

fn present(cx: &mut VisualTestContext, id: &str) -> bool {
    cx.update(|window, _| window.try_find(id.to_owned()).is_some())
}

fn bounds(cx: &mut VisualTestContext, id: &str) -> Bounds<Pixels> {
    let id = id.to_owned();
    cx.update(|window, _| window.find(id).bounds())
}

fn click(cx: &mut VisualTestContext, id: &str) {
    let id = id.to_owned();
    cx.update(|window, cx| window.click(id, cx));
    settle(cx);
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
        page.read_with(cx, |p, _| p.providers().known) && present(cx, "providers-title")
    });
    settle(cx);
    page
}

fn open_project_settings(shell: &Entity<Shell>, project: &str, cx: &mut VisualTestContext) {
    shell.update_in(cx, |s, window, cx| {
        s.open(Selection::ProjectSettings(project.into()), window, cx)
    });
    until(shell, cx, "the project's settings are read", |cx| {
        shell
            .read_with(cx, |s, cx| {
                s.main().read(cx).project_settings_page().cloned()
            })
            .is_some_and(|page| {
                page.read_with(cx, |page, cx| {
                    page.name() == project && page.is_loaded() && page.has_read(cx)
                })
            })
            && present(cx, "repositories-title")
    });
    settle(cx);
}

/// Within a pixel: layout rounds.
fn same(a: Pixels, b: Pixels, what: &str) {
    let (a, b) = (f32::from(a), f32::from(b));
    assert!((a - b).abs() <= 1.0, "{what}: {a} and {b}");
}

/// The header of the modal `dialog` lines up with its tabs `tabs`, the column of its sections
/// `page` and its first section's title `first`: the title on their left edge, the close button
/// on their right one, one padding all around.
fn lined_up(cx: &mut VisualTestContext, dialog: &str, tabs: &str, page: &str, first: &str) {
    let panel = bounds(cx, dialog);
    let title = bounds(cx, &format!("{dialog}-title"));
    let close = bounds(cx, &format!("{dialog}-close"));
    let tabs = bounds(cx, tabs);
    let page = bounds(cx, page);
    let first = bounds(cx, first);
    same(
        title.left(),
        tabs.left(),
        "the title and the tabs' left edge",
    );
    same(
        first.left(),
        tabs.left(),
        "the first section and the tabs' left edge",
    );
    same(
        page.left(),
        tabs.left(),
        "the sections and the tabs' left edge",
    );
    same(
        close.right(),
        tabs.right(),
        "the close button and the tabs' right edge",
    );
    same(
        page.right(),
        tabs.right(),
        "the sections and the tabs' right edge",
    );
    // The same padding on either side: no margin of its own beside the content.
    same(
        tabs.left() - panel.left(),
        panel.right() - tabs.right(),
        "the padding on either side",
    );
    same(
        title.left() - panel.left(),
        gpui_design_system::space::XL,
        "the inner padding",
    );
}

#[gpui_kit::test]
fn the_settings_modal_is_as_wide_as_its_content(cx: &mut TestAppContext) {
    let user = user();
    let (shell, cx) = window(&user, 1600., cx);
    open_settings(&shell, cx);
    lined_up(
        cx,
        "settings-dialog",
        "settings-tabs",
        "settings-page",
        "providers-title",
    );
    // The content's column is the reading column: the modal is no wider than it and its padding.
    let tabs = bounds(cx, "settings-tabs");
    same(
        tabs.size.width,
        gpui_design_system::space::COLUMN,
        "the column's width",
    );
}

#[gpui_kit::test]
fn a_project_s_settings_modal_is_as_wide_as_its_content(cx: &mut TestAppContext) {
    let user = user();
    project(&user, "atlas");
    let (shell, cx) = window(&user, 1600., cx);
    open_project_settings(&shell, "atlas", cx);
    lined_up(
        cx,
        "project-settings-dialog",
        "project-settings-tabs",
        "project-settings-page",
        "repositories-title",
    );
    let tabs = bounds(cx, "project-settings-tabs");
    same(
        tabs.size.width,
        gpui_design_system::space::COLUMN,
        "the column's width",
    );
}

#[gpui_kit::test]
fn the_settings_modal_fits_a_narrow_window(cx: &mut TestAppContext) {
    let user = user();
    let (shell, cx) = window(&user, 720., cx);
    open_settings(&shell, cx);
    let panel = bounds(cx, "settings-dialog");
    let viewport = cx.update(|window, _| window.viewport_size());
    assert!(
        panel.left() > px(0.) && panel.right() < viewport.width,
        "the modal stays inside the window: {panel:?}"
    );
    same(
        panel.left(),
        viewport.width - panel.right(),
        "the modal stays centred",
    );
    assert!(
        panel.size.width < gpui_design_system::space::COLUMN,
        "it shrinks with the window"
    );
    lined_up(
        cx,
        "settings-dialog",
        "settings-tabs",
        "settings-page",
        "providers-title",
    );
}

#[gpui_kit::test]
fn a_short_field_is_as_wide_as_what_it_holds(cx: &mut TestAppContext) {
    let user = user();
    let (shell, cx) = window(&user, 1600., cx);
    let page = open_settings(&shell, cx);
    until(&shell, cx, "the tab is there", |cx| {
        present(cx, "settings-tabs-general")
    });
    click(cx, "settings-tabs-general");
    let editor = page.read_with(cx, |p, _| p.about().clone());
    until(&shell, cx, "what the user said is read", |cx| {
        editor.read_with(cx, |e, _| e.shown().is_some()) && present(cx, "about-name-box")
    });
    settle(cx);

    // On the page: Name and How to refer to you narrower than the column, the text as wide.
    let column = bounds(cx, "settings-page").size.width;
    for short in ["about-name-box", "about-pronouns-box"] {
        let width = bounds(cx, short).size.width;
        assert!(
            width < column / 2.,
            "{short} is as wide as what it holds: {width:?} in {column:?}"
        );
    }
    same(
        bounds(cx, "about-notes-box").size.width,
        column,
        "the long text keeps the column's width",
    );

    // In its dialog, the same.
    click(cx, "about-edit");
    let notes = bounds(cx, "about-notes-field-box").size.width;
    for short in ["about-name-field-box", "about-pronouns-field-box"] {
        let width = bounds(cx, short).size.width;
        assert!(
            width < notes,
            "{short} in the dialog is as wide as what it holds: {width:?} in {notes:?}"
        );
    }
}
