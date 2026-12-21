//! The scenarios of #1536: a row's menu opens with a right click, at the pointer, or with the
//! Menu key or Shift+F10 on the focused row, below it; nothing appears on hover but the row's own
//! fill; the menu holds the entries the "⋯" opened; the Projects header keeps its "⋯". On GPUI's
//! test platform in front of a real daemon whose agents are the fake ACP agent, with a throwaway
//! user. No window opens on a screen.

use crate::common;

use std::sync::Arc;
use std::time::{Duration, Instant};

use common::User;
use flottille_window::Shell;
use flottille_window::tree::{
    project_hide_id, project_id, project_open_settings_id, project_options_id, projects_menu_id,
    session_end_id, session_id, session_menu_id, session_pin_id, session_rename_id,
};
use gpui_design_system::Menu;
use gpui_design_system::omarchy::Environment;
use gpui_kit::Focusable as _;
use gpui_kit::test::{ClickOptions, TestWindowExt};
use gpui_kit::{
    Bounds, ElementId, Entity, MouseButton, Pixels, Point, TestAppContext, VisualTestContext,
    point, px, size,
};
use serde_json::json;

fn user() -> User {
    let user = User::with_fake_agent();
    std::fs::write(user.path("os-release"), "NAME=Test\nID=test\n").unwrap();
    user
}

fn project(user: &User, name: &str) {
    let folder = user.path(&format!("work/{name}"));
    user.git_init(&folder);
    std::fs::write(folder.join("README.md"), format!("{name}\n")).unwrap();
    user.git(&folder, &["add", "README.md"]);
    user.git(&folder, &["commit", "--quiet", "-m", "start"]);
    user.call("project.add", json!({"folder": folder, "name": name}))
        .unwrap();
}

/// A session the user starts in `project`, its first turn ended: its id.
fn start(user: &User, project: &str) -> String {
    let answer = user
        .call(
            "agent.start",
            json!({"project": project, "message": "hello"}),
        )
        .unwrap();
    let id = answer["agent"]["id"].as_str().unwrap().to_owned();
    let deadline = Instant::now() + Duration::from_secs(20);
    while user.call("agent.show", json!({"agent": id})).unwrap()["agent"]["state"] != "idle" {
        assert!(Instant::now() < deadline, "the first turn never ended");
        std::thread::sleep(Duration::from_millis(50));
    }
    id
}

/// The window of `user`, once the session `id` has its row in the sidebar.
fn tree_with<'a>(
    user: &User,
    id: &str,
    cx: &'a mut TestAppContext,
) -> (Entity<Shell>, &'a mut VisualTestContext) {
    let env = Environment {
        os_release: user.path("os-release"),
        state_home: user.path("state"),
    };
    cx.update(|cx| flottille_window::init_with(env, cx));
    let connect = Arc::new(user.connector());
    let (shell, cx) = cx.add_window_view(|window, cx| Shell::new_polled(connect, window, cx));
    cx.simulate_resize(size(px(1280.), px(800.)));
    let deadline = Instant::now() + Duration::from_secs(20);
    while !has(session_id(id), cx) {
        assert!(Instant::now() < deadline, "the session's row never came");
        shell.update_in(cx, |shell, window, cx| shell.poll(window, cx));
        cx.run_until_parked();
        cx.update(|window, cx| window.simulate_next_frame(cx));
        cx.run_until_parked();
        std::thread::sleep(Duration::from_millis(25));
    }
    settle(cx);
    (shell, cx)
}

fn settle(cx: &mut VisualTestContext) {
    for _ in 0..60 {
        cx.executor().advance_clock(Duration::from_millis(16));
        cx.update(|window, cx| window.simulate_next_frame(cx));
        cx.run_until_parked();
    }
}

fn has(id: ElementId, cx: &mut VisualTestContext) -> bool {
    cx.update(|window, _| window.try_find(id).is_some())
}

fn bounds(id: ElementId, cx: &mut VisualTestContext) -> Bounds<Pixels> {
    cx.update(|window, _| window.find(id).bounds())
}

/// The list a menu opened: `<menu>-menu`.
fn list_of(menu: ElementId) -> ElementId {
    ElementId::Name(format!("{menu}-menu").into())
}

/// A right click on `row`, `at` from its top left corner.
fn right_click(row: ElementId, at: Point<Pixels>, cx: &mut VisualTestContext) {
    cx.update(|window, cx| {
        window.click_with_options(
            row,
            ClickOptions::new()
                .with_button(MouseButton::Right)
                .with_offset(at),
            cx,
        )
    });
    settle(cx);
}

/// The Tab key until `row` holds the focus, as a keyboard reaches it.
fn tab_to(row: ElementId, cx: &mut VisualTestContext) {
    for _ in 0..200 {
        let focused = cx.update(|window, cx| {
            window.focus_next(cx);
            window.render_frame(cx);
            window.find(row.clone()).focused()
        });
        if focused == Some(true) {
            settle(cx);
            return;
        }
    }
    panic!("the Tab key never reached {row}");
}

#[gpui_kit::test]
fn a_sidebar_row_shows_no_menu_button_on_hover(cx: &mut TestAppContext) {
    let user = user();
    project(&user, "app");
    let id = start(&user, "app");
    let (_, cx) = tree_with(&user, &id, cx);

    cx.update(|window, cx| window.hover(session_id(&id), cx));
    settle(cx);
    assert!(
        !has(session_menu_id(&id), cx),
        "no button on a session's row under the pointer"
    );
    cx.update(|window, cx| window.hover(project_id("app"), cx));
    settle(cx);
    assert!(
        !has(project_options_id("app"), cx),
        "no button on a project's row under the pointer"
    );
}

#[gpui_kit::test]
fn a_right_click_on_a_row_opens_its_menu_at_the_pointer(cx: &mut TestAppContext) {
    let user = user();
    project(&user, "app");
    let id = start(&user, "app");
    let (_, cx) = tree_with(&user, &id, cx);

    // A project's row: its Settings… first, as the maintainer reaches it from the sidebar.
    let row = bounds(project_id("app"), cx);
    let at = point(px(60.), px(12.));
    right_click(project_id("app"), at, cx);
    let list = bounds(list_of(project_options_id("app")), cx);
    let pointer = row.origin + at;
    assert!(
        (list.left() - pointer.x).abs() <= px(1.) && (list.top() - pointer.y).abs() <= px(1.),
        "{list:?} hangs from the pointer {pointer:?}"
    );
    let settings = bounds(project_open_settings_id("app"), cx);
    let hide = bounds(project_hide_id("app"), cx);
    assert!(settings.top() < hide.top(), "Settings… comes first");
    cx.update(|window, cx| window.press("escape", cx));
    settle(cx);
    assert!(
        !has(project_open_settings_id("app"), cx),
        "Escape closes it"
    );

    // A session's row.
    let row = bounds(session_id(&id), cx);
    let at = point(px(40.), px(10.));
    right_click(session_id(&id), at, cx);
    let list = bounds(list_of(session_menu_id(&id)), cx);
    let pointer = row.origin + at;
    assert!(
        (list.left() - pointer.x).abs() <= px(1.) && (list.top() - pointer.y).abs() <= px(1.),
        "{list:?} hangs from the pointer {pointer:?}"
    );
}

#[gpui_kit::test]
fn shift_f10_opens_the_focused_row_s_menu(cx: &mut TestAppContext) {
    let user = user();
    project(&user, "app");
    let id = start(&user, "app");
    let (_, cx) = tree_with(&user, &id, cx);

    tab_to(session_id(&id), cx);
    cx.update(|window, cx| window.press("shift-f10", cx));
    settle(cx);
    let (row, list) = (
        bounds(session_id(&id), cx),
        bounds(list_of(session_menu_id(&id)), cx),
    );
    assert!(
        (list.left() - row.left()).abs() <= px(1.)
            && list.top() >= row.bottom() - px(1.)
            && list.top() <= row.bottom() + px(8.),
        "{list:?} below {row:?}"
    );
    cx.update(|window, cx| window.press("escape", cx));
    settle(cx);
    assert!(!has(session_end_id(&id), cx), "Escape closes it");

    // The Menu key does the same, on a project's row.
    tab_to(project_id("app"), cx);
    cx.update(|window, cx| window.press("menu", cx));
    settle(cx);
    assert!(has(project_open_settings_id("app"), cx));
}

#[gpui_kit::test]
fn the_menu_holds_the_same_entries_as_before(cx: &mut TestAppContext) {
    let user = user();
    project(&user, "app");
    let id = start(&user, "app");
    let (shell, cx) = tree_with(&user, &id, cx);

    // The very entries the "⋯" opened, in their order.
    let (project_menu, session_menu) = shell.read_with(cx, |s, cx| {
        let project = s
            .sidebar()
            .read(cx)
            .projects()
            .iter()
            .find(|p| p.read(cx).name() == "app")
            .expect("the project's row")
            .clone();
        let session = project
            .read(cx)
            .sessions(cx)
            .into_iter()
            .find(|row| row.read(cx).id() == id)
            .expect("the session's row");
        let menu = |m: Option<&Entity<Menu>>| m.expect("a menu").clone();
        (menu(project.read(cx).menu()), menu(session.read(cx).menu()))
    });
    let ids = |menu: &Entity<Menu>, cx: &mut VisualTestContext| -> Vec<ElementId> {
        menu.read_with(cx, |m, _| {
            m.entries().into_iter().map(|(id, _, _)| id).collect()
        })
    };
    assert_eq!(
        ids(&project_menu, cx),
        [project_open_settings_id("app"), project_hide_id("app")],
        "Settings…, then Hide on this machine"
    );
    assert_eq!(
        ids(&session_menu, cx),
        [
            session_rename_id(&id),
            session_pin_id(&id),
            session_end_id(&id)
        ],
        "Rename…, Stays open, then End session"
    );

    right_click(project_id("app"), point(px(60.), px(12.)), cx);
    assert!(has(project_open_settings_id("app"), cx), "Settings…");
    assert!(has(project_hide_id("app"), cx), "Hide on this machine");
    cx.update(|window, cx| window.press("escape", cx));
    settle(cx);

    right_click(session_id(&id), point(px(40.), px(10.)), cx);
    assert!(has(session_end_id(&id), cx), "End session");
    // Picking an entry closes the menu and does what it says: End asks first.
    cx.update(|window, cx| window.click(session_end_id(&id), cx));
    settle(cx);
    assert!(!has(session_end_id(&id), cx), "the menu closed");
    cx.update(|window, _| assert!(window.find("sidebar-end-modal").visible()));
}

#[gpui_kit::test]
fn the_projects_header_keeps_its_menu_button(cx: &mut TestAppContext) {
    let user = user();
    project(&user, "app");
    let id = start(&user, "app");
    let (_, cx) = tree_with(&user, &id, cx);

    assert!(
        has(projects_menu_id(), cx),
        "the header's \"⋯\" is there at rest"
    );
    cx.update(|window, cx| window.click(projects_menu_id(), cx));
    settle(cx);
    assert!(has(list_of(projects_menu_id()), cx), "it opens its menu");
}

/// #1536, round 2: a right click does not leave the row holding the focus. Once its menu closed,
/// the row is not lit and the composer the user was typing in has its focus again.
#[gpui_kit::test]
fn a_right_clicked_row_is_not_lit_once_its_menu_closes_and_the_composer_keeps_its_focus(
    cx: &mut TestAppContext,
) {
    let user = user();
    project(&user, "app");
    let id = start(&user, "app");
    let (shell, cx) = tree_with(&user, &id, cx);
    cx.update(|window, cx| window.click(session_id(&id), cx));
    let deadline = Instant::now() + Duration::from_secs(20);
    while !has(ElementId::Name("reply-field".into()), cx) || !common::rail_menu_offered(cx) {
        assert!(Instant::now() < deadline, "the session's page never opened");
        shell.update_in(cx, |shell, window, cx| shell.poll(window, cx));
        settle(cx);
        std::thread::sleep(Duration::from_millis(25));
    }
    settle(cx);
    let composer = |shell: &Entity<Shell>, cx: &mut VisualTestContext| {
        let field = shell.read_with(cx, |s, cx| {
            let page = s.main().read(cx).session_page().cloned().expect("the page");
            let reply = page.read(cx).reply().cloned().expect("its composer");
            reply.read(cx).field().clone()
        });
        cx.update(|window, cx| field.read(cx).focus_handle(cx).is_focused(window))
    };
    cx.update(|window, cx| window.click("reply-field", cx));
    settle(cx);
    assert!(composer(&shell, cx), "the user types in the composer");
    let title = ElementId::Name(format!("{}-title", session_id(&id)).into());
    let rest = gpui_design_system::seen::colour(title.clone()).expect("the row's title");

    // The sidebar's row.
    right_click(session_id(&id), point(px(40.), px(10.)), cx);
    assert!(has(session_end_id(&id), cx), "its menu is open");
    cx.update(|window, cx| window.press("escape", cx));
    settle(cx);
    assert!(composer(&shell, cx), "the composer has its focus again");
    assert_eq!(
        gpui_design_system::seen::colour(title.clone()),
        Some(rest),
        "the row is not lit"
    );

    // The Agents panel's row.
    common::open_rail_menu(cx);
    settle(cx);
    assert!(
        has(ElementId::Name("rail-agent-end".into()), cx),
        "its menu is open"
    );
    cx.update(|window, cx| window.press("escape", cx));
    settle(cx);
    assert!(
        composer(&shell, cx),
        "the composer has its focus again: the row holds none, it is not lit"
    );
}
