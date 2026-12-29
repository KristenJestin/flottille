//! Every dialog draws without writing (#2019): a dialog of Settings, of a project's settings or of
//! the window's host is made with what it belongs to read, never updated, so a view that reads
//! that is not drawn again each time the dialog is, nor each time the main area that draws a
//! project's settings is. On GPUI's test platform in front of a real daemon in temporary folders.
//! No window opens on a screen.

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
use gpui_kit::{
    App, AppContext as _, Context, Entity, IntoElement, ParentElement as _, Render, Styled as _,
    TestAppContext, VisualTestContext, Window, div, px, size,
};
use serde_json::json;

/// What a view reads while it draws.
type Read = Box<dyn Fn(&App)>;

/// A view that reads an entity while it draws, as a view of its own would: it counts its renders.
struct Reads {
    read: Option<Read>,
    renders: usize,
}

impl Render for Reads {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.renders += 1;
        if let Some(read) = &self.read {
            read(cx);
        }
        div()
    }
}

/// The shell beside the view that reads.
struct Around {
    shell: Entity<Shell>,
    reader: Entity<Reads>,
}

impl Render for Around {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .child(self.reader.clone())
            .child(self.shell.clone())
    }
}

fn user() -> User {
    let user = User::with_fake_providers().with_sign_in_programs(&["gh"]);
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
    cx: &'a mut TestAppContext,
) -> (Entity<Around>, &'a mut VisualTestContext) {
    let env = Environment {
        os_release: user.path("os-release"),
        state_home: user.path("state"),
    };
    cx.update(|cx| flottille_window::init_with(env, cx));
    let connect: flottille_window::link::Connect = Arc::new(user.connector());
    let (around, cx) = cx.add_window_view(|window, cx| Around {
        shell: cx.new(|cx| Shell::new_polled(connect, window, cx)),
        reader: cx.new(|_| Reads {
            read: None,
            renders: 0,
        }),
    });
    cx.simulate_resize(size(px(1280.), px(800.)));
    (around, cx)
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

fn frame(cx: &mut VisualTestContext) {
    cx.executor().advance_clock(Duration::from_millis(16));
    cx.run_until_parked();
    cx.update(|window, cx| window.simulate_next_frame(cx));
    cx.run_until_parked();
}

fn present(cx: &mut VisualTestContext, id: &str) -> bool {
    cx.update(|window, _| window.try_find(id.to_owned()).is_some())
}

/// The window's Settings, read.
fn settings(around: &Entity<Around>, cx: &mut VisualTestContext) -> Entity<SettingsPage> {
    let shell = around.read_with(cx, |a, _| a.shell.clone());
    shell.update_in(cx, |s, window, cx| s.open(Selection::Settings, window, cx));
    until(&shell, cx, "the settings are shown", |cx| {
        shell.read_with(cx, |s, cx| s.main().read(cx).settings_page().is_some())
    });
    shell
        .read_with(cx, |s, cx| s.main().read(cx).settings_page().cloned())
        .unwrap()
}

/// The project `name`'s settings, read.
fn project_settings(
    around: &Entity<Around>,
    name: &str,
    cx: &mut VisualTestContext,
) -> Entity<ProjectSettingsPage> {
    let shell = around.read_with(cx, |a, _| a.shell.clone());
    shell.update_in(cx, |s, window, cx| {
        s.open(Selection::ProjectSettings(name.into()), window, cx)
    });
    until(&shell, cx, "the project's settings are read", |cx| {
        shell
            .read_with(cx, |s, cx| {
                s.main().read(cx).project_settings_page().cloned()
            })
            .is_some_and(|page| {
                page.read_with(cx, |page, cx| page.is_loaded() && page.has_read(cx))
            })
    });
    shell
        .read_with(cx, |s, cx| {
            s.main().read(cx).project_settings_page().cloned()
        })
        .unwrap()
}

/// The reader given `read`, then the window at rest: how many times it is drawn afterwards.
fn reading(
    around: &Entity<Around>,
    read: Read,
    cx: &mut VisualTestContext,
) -> impl Fn(&mut VisualTestContext) -> usize + use<> {
    let reader = around.read_with(cx, |a, _| a.reader.clone());
    reader.update(cx, |reader, cx| {
        reader.read = Some(read);
        cx.notify();
    });
    for _ in 0..60 {
        frame(cx);
    }
    move |cx: &mut VisualTestContext| reader.read_with(cx, |r, _| r.renders)
}

/// The dialog `modal` of `section`, which the window's host holds as `hosted`, opened by `open`, then its Cancel button hovered and left,
/// which draws the dialog again, and the view around it drawn again, as the shell is at each
/// change of the sessions: how many times the view that reads the section was drawn meanwhile.
fn renders_while_a_dialog_is_drawn_again<T: 'static>(
    around: &Entity<Around>,
    section: Entity<T>,
    hosted: &str,
    modal: &str,
    open: impl FnOnce(&mut T, &mut Window, &mut Context<T>),
    cx: &mut VisualTestContext,
) -> usize {
    section.update_in(cx, open);
    for _ in 0..60 {
        frame(cx);
    }
    let cancel = format!("{modal}-cancel");
    assert!(present(cx, &cancel), "{cancel} is drawn");
    let read = section.clone();
    let renders = reading(around, Box::new(move |cx| _ = read.read(cx)), cx);
    let before = renders(cx);
    let shell = around.read_with(cx, |a, _| a.shell.clone());
    let draws =
        |cx: &mut VisualTestContext| shell.read_with(cx, |s, cx| s.dialog_draws(hosted, cx));
    let drawn_before = draws(cx);
    // The pointer moved as the platform moves it: the kit's `hover` draws the whole window
    // first, which would draw the reader too.
    let on_cancel = cx.update(|window, _| window.find(cancel.clone()).bounds().center());
    for _ in 0..3 {
        cx.simulate_mouse_move(on_cancel, None, Default::default());
        for _ in 0..20 {
            frame(cx);
        }
        cx.simulate_mouse_move(gpui_kit::point(px(1.), px(1.)), None, Default::default());
        for _ in 0..20 {
            frame(cx);
        }
        around.update(cx, |_, cx| cx.notify());
        frame(cx);
    }
    // A hover that drew nothing again would leave nothing to count.
    assert!(
        draws(cx) > drawn_before,
        "the dialog {modal} is drawn again as its Cancel button is hovered"
    );
    renders(cx) - before
}

/// The reader reading `section`, then the main area drawn again three times, as the shell draws
/// it at each change of the sessions: how many times the reader was drawn meanwhile.
fn renders_while_the_main_area_is_drawn_again<T: 'static>(
    around: &Entity<Around>,
    section: Entity<T>,
    cx: &mut VisualTestContext,
) -> usize {
    let renders = reading(around, Box::new(move |cx| _ = section.read(cx)), cx);
    let before = renders(cx);
    let shell = around.read_with(cx, |a, _| a.shell.clone());
    let main = shell.read_with(cx, |s, _| s.main().clone());
    for _ in 0..3 {
        main.update(cx, |_, cx| cx.notify());
        frame(cx);
    }
    renders(cx) - before
}

const NOT_DRAWN_AGAIN: &str = "the view that reads what the dialog belongs to is not drawn again";

// ── The dialogs of Settings ───────────────────────────────────────────────────────────────

#[gpui_kit::test]
fn the_about_dialog_drawn_again_leaves_the_views_that_read_it_as_they_are(cx: &mut TestAppContext) {
    let user = user();
    let (around, cx) = window(&user, cx);
    let section = settings(&around, cx).read_with(cx, |s, _| s.about().clone());
    let renders = renders_while_a_dialog_is_drawn_again(
        &around,
        section,
        flottille_window::about::MODAL,
        flottille_window::about::MODAL,
        |s, window, cx| s.edit(window, cx),
        cx,
    );
    assert_eq!(renders, 0, "{NOT_DRAWN_AGAIN}");
}

#[gpui_kit::test]
fn the_title_rule_dialog_drawn_again_leaves_the_views_that_read_it_as_they_are(
    cx: &mut TestAppContext,
) {
    let user = user();
    let (around, cx) = window(&user, cx);
    let section = settings(&around, cx).read_with(cx, |s, _| s.title_rule().clone());
    let renders = renders_while_a_dialog_is_drawn_again(
        &around,
        section,
        flottille_window::conventions::GLOBAL_TITLE_RULE_MODAL,
        "global-title-rule-dialog",
        |s, window, cx| s.edit(window, cx),
        cx,
    );
    assert_eq!(renders, 0, "{NOT_DRAWN_AGAIN}");
}

#[gpui_kit::test]
fn the_travelled_folder_dialog_drawn_again_leaves_the_views_that_read_it_as_they_are(
    cx: &mut TestAppContext,
) {
    let user = user();
    let (around, cx) = window(&user, cx);
    let section = settings(&around, cx).read_with(cx, |s, _| s.travelled_folder().clone());
    let renders = renders_while_a_dialog_is_drawn_again(
        &around,
        section,
        flottille_window::travelled_folder::MODAL,
        flottille_window::travelled_folder::MODAL,
        |s, window, cx| s.edit(window, cx),
        cx,
    );
    assert_eq!(renders, 0, "{NOT_DRAWN_AGAIN}");
}

#[gpui_kit::test]
fn the_workspaces_folder_dialog_drawn_again_leaves_the_views_that_read_it_as_they_are(
    cx: &mut TestAppContext,
) {
    let user = user();
    let (around, cx) = window(&user, cx);
    let section = settings(&around, cx).read_with(cx, |s, _| s.workspaces_folder().clone());
    let renders = renders_while_a_dialog_is_drawn_again(
        &around,
        section,
        flottille_window::workspaces_folder::MODAL,
        flottille_window::workspaces_folder::MODAL,
        |s, window, cx| s.edit(window, cx),
        cx,
    );
    assert_eq!(renders, 0, "{NOT_DRAWN_AGAIN}");
}

#[gpui_kit::test]
fn the_vault_entry_dialog_drawn_again_leaves_the_views_that_read_the_vault_as_they_are(
    cx: &mut TestAppContext,
) {
    let user = user();
    let (around, cx) = window(&user, cx);
    let section = settings(&around, cx).read_with(cx, |s, _| s.vault().clone());
    let renders = renders_while_a_dialog_is_drawn_again(
        &around,
        section,
        flottille_window::vault::MODAL,
        flottille_window::vault::MODAL,
        |s, window, cx| s.add(window, cx),
        cx,
    );
    assert_eq!(renders, 0, "{NOT_DRAWN_AGAIN}");
}

#[gpui_kit::test]
fn the_vault_sharing_dialog_drawn_again_leaves_the_views_that_read_the_vault_as_they_are(
    cx: &mut TestAppContext,
) {
    let user = user();
    let (around, cx) = window(&user, cx);
    let section = settings(&around, cx).read_with(cx, |s, _| s.vault().clone());
    let renders = renders_while_a_dialog_is_drawn_again(
        &around,
        section,
        flottille_window::vault::SHARE_MODAL,
        flottille_window::vault::SHARE_MODAL,
        |s, _, cx| s.share_with("forge-token", cx),
        cx,
    );
    assert_eq!(renders, 0, "{NOT_DRAWN_AGAIN}");
}

#[gpui_kit::test]
fn the_sign_in_dialog_drawn_again_leaves_the_views_that_read_the_sign_ins_as_they_are(
    cx: &mut TestAppContext,
) {
    let user = user();
    let (around, cx) = window(&user, cx);
    let section = settings(&around, cx).read_with(cx, |s, _| s.sign_in().clone());
    let shell = around.read_with(cx, |a, _| a.shell.clone());
    until(&shell, cx, "gh's row is listed", |cx| {
        section.read_with(cx, |s, _| s.row("gh").is_some())
    });
    let renders = renders_while_a_dialog_is_drawn_again(
        &around,
        section,
        flottille_window::sign_in::MODAL,
        flottille_window::sign_in::MODAL,
        |s, window, cx| s.start("gh", window, cx),
        cx,
    );
    assert_eq!(renders, 0, "{NOT_DRAWN_AGAIN}");
}

#[gpui_kit::test]
fn the_account_dialog_drawn_again_leaves_the_views_that_read_the_accounts_as_they_are(
    cx: &mut TestAppContext,
) {
    let user = user();
    let (around, cx) = window(&user, cx);
    let section = settings(&around, cx).read_with(cx, |s, _| s.accounts().clone());
    // The dialog is a program's: it opens once the programs are listed.
    let shell = around.read_with(cx, |a, _| a.shell.clone());
    until(&shell, cx, "the accounts are listed", |cx| {
        section.read_with(cx, |s, _| s.programs().is_some_and(|all| !all.is_empty()))
    });
    let renders = renders_while_a_dialog_is_drawn_again(
        &around,
        section,
        flottille_window::accounts::MODAL,
        flottille_window::accounts::MODAL,
        |s, window, cx| s.add("claude", window, cx),
        cx,
    );
    assert_eq!(renders, 0, "{NOT_DRAWN_AGAIN}");
}

#[gpui_kit::test]
fn the_connection_form_drawn_again_leaves_the_views_that_read_the_connections_as_they_are(
    cx: &mut TestAppContext,
) {
    let user = user();
    let (around, cx) = window(&user, cx);
    let section = settings(&around, cx).read_with(cx, |s, _| s.connections().clone());
    let renders = renders_while_a_dialog_is_drawn_again(
        &around,
        section,
        flottille_window::extensions::connections::FORM_MODAL,
        flottille_window::extensions::connections::FORM_MODAL,
        |s, window, cx| s.add(window, cx),
        cx,
    );
    assert_eq!(renders, 0, "{NOT_DRAWN_AGAIN}");
}

#[gpui_kit::test]
fn the_connection_review_drawn_again_leaves_the_views_that_read_the_connections_as_they_are(
    cx: &mut TestAppContext,
) {
    let user = user();
    let (around, cx) = window(&user, cx);
    let section = settings(&around, cx).read_with(cx, |s, _| s.connections().clone());
    let renders = renders_while_a_dialog_is_drawn_again(
        &around,
        section,
        flottille_window::extensions::connections::REVIEW_MODAL,
        flottille_window::extensions::connections::REVIEW_MODAL,
        |s, _, cx| s.open_review("notes", cx),
        cx,
    );
    assert_eq!(renders, 0, "{NOT_DRAWN_AGAIN}");
}

#[gpui_kit::test]
fn the_connection_sharing_drawn_again_leaves_the_views_that_read_the_connections_as_they_are(
    cx: &mut TestAppContext,
) {
    let user = user();
    let (around, cx) = window(&user, cx);
    let section = settings(&around, cx).read_with(cx, |s, _| s.connections().clone());
    let renders = renders_while_a_dialog_is_drawn_again(
        &around,
        section,
        flottille_window::extensions::connections::SHARE_MODAL,
        flottille_window::extensions::connections::SHARE_MODAL,
        |s, _, cx| s.share_with("notes", cx),
        cx,
    );
    assert_eq!(renders, 0, "{NOT_DRAWN_AGAIN}");
}

#[gpui_kit::test]
fn the_memory_keep_dialog_drawn_again_leaves_the_views_that_read_the_memory_as_they_are(
    cx: &mut TestAppContext,
) {
    let user = user();
    let (around, cx) = window(&user, cx);
    let section = settings(&around, cx).read_with(cx, |s, _| s.memory().clone());
    let renders = renders_while_a_dialog_is_drawn_again(
        &around,
        section,
        flottille_window::memory::settings::KEEP_MODAL,
        flottille_window::memory::settings::KEEP_MODAL,
        |s, window, cx| s.open_keep(window, cx),
        cx,
    );
    assert_eq!(renders, 0, "{NOT_DRAWN_AGAIN}");
}

#[gpui_kit::test]
fn the_memory_given_dialog_drawn_again_leaves_the_views_that_read_the_memory_as_they_are(
    cx: &mut TestAppContext,
) {
    let user = user();
    let (around, cx) = window(&user, cx);
    let section = settings(&around, cx).read_with(cx, |s, _| s.memory().clone());
    let renders = renders_while_a_dialog_is_drawn_again(
        &around,
        section,
        flottille_window::memory::settings::GIVEN_MODAL,
        flottille_window::memory::settings::GIVEN_MODAL,
        |s, window, cx| s.open_given(window, cx),
        cx,
    );
    assert_eq!(renders, 0, "{NOT_DRAWN_AGAIN}");
}

#[gpui_kit::test]
fn the_memory_type_dialog_drawn_again_leaves_the_views_that_read_the_memory_as_they_are(
    cx: &mut TestAppContext,
) {
    let user = user();
    let (around, cx) = window(&user, cx);
    let section = settings(&around, cx).read_with(cx, |s, _| s.memory().clone());
    let renders = renders_while_a_dialog_is_drawn_again(
        &around,
        section,
        flottille_window::memory::settings::TYPE_MODAL,
        flottille_window::memory::settings::TYPE_MODAL,
        |s, window, cx| s.open_type(None, window, cx),
        cx,
    );
    assert_eq!(renders, 0, "{NOT_DRAWN_AGAIN}");
}

// ── A project's settings ──────────────────────────────────────────────────────────────────

#[gpui_kit::test]
fn project_settings_drawn_again_leave_the_views_that_read_them_as_they_are(
    cx: &mut TestAppContext,
) {
    let user = user();
    project(&user, "harbor");
    let (around, cx) = window(&user, cx);
    let page = project_settings(&around, "harbor", cx);
    assert_eq!(
        renders_while_the_main_area_is_drawn_again(&around, page, cx),
        0,
        "the view that reads the project's settings is not drawn again"
    );
}

/// Each section of a project's settings that has a dialog, by what names it in the test.
fn project_section(page: &ProjectSettingsPage, section: &str) -> Read {
    fn reads<T: 'static>(entity: &Entity<T>) -> Read {
        let entity = entity.clone();
        Box::new(move |cx| _ = entity.read(cx))
    }
    match section {
        "workspaces folder" => reads(page.workspaces_folder()),
        "message checks" => reads(page.message_checks()),
        "commit checks" => reads(page.commit_checks()),
        "memory" => reads(page.memory()),
        convention => reads(page.convention(convention)),
    }
}

fn project_section_drawn_again(section: &'static str, cx: &mut TestAppContext) -> usize {
    let user = user();
    project(&user, "harbor");
    let (around, cx) = window(&user, cx);
    let page = project_settings(&around, "harbor", cx);
    let section = page.read_with(cx, |page, _| project_section(page, section));
    let renders = reading(&around, section, cx);
    let before = renders(cx);
    let shell = around.read_with(cx, |a, _| a.shell.clone());
    let main = shell.read_with(cx, |s, _| s.main().clone());
    for _ in 0..3 {
        main.update(cx, |_, cx| cx.notify());
        frame(cx);
    }
    renders(cx) - before
}

#[gpui_kit::test]
fn a_project_s_workspaces_folder_drawn_again_leaves_the_views_that_read_it_as_they_are(
    cx: &mut TestAppContext,
) {
    assert_eq!(
        project_section_drawn_again("workspaces folder", cx),
        0,
        "{NOT_DRAWN_AGAIN}"
    );
}

#[gpui_kit::test]
fn a_project_s_message_checks_drawn_again_leave_the_views_that_read_them_as_they_are(
    cx: &mut TestAppContext,
) {
    assert_eq!(
        project_section_drawn_again("message checks", cx),
        0,
        "{NOT_DRAWN_AGAIN}"
    );
}

#[gpui_kit::test]
fn a_project_s_commit_checks_drawn_again_leave_the_views_that_read_them_as_they_are(
    cx: &mut TestAppContext,
) {
    assert_eq!(
        project_section_drawn_again("commit checks", cx),
        0,
        "{NOT_DRAWN_AGAIN}"
    );
}

#[gpui_kit::test]
fn a_project_s_memory_drawn_again_leaves_the_views_that_read_it_as_they_are(
    cx: &mut TestAppContext,
) {
    assert_eq!(
        project_section_drawn_again("memory", cx),
        0,
        "{NOT_DRAWN_AGAIN}"
    );
}

#[gpui_kit::test]
fn a_project_s_branch_format_drawn_again_leaves_the_views_that_read_it_as_they_are(
    cx: &mut TestAppContext,
) {
    assert_eq!(
        project_section_drawn_again("branch_format", cx),
        0,
        "{NOT_DRAWN_AGAIN}"
    );
}

#[gpui_kit::test]
fn a_project_s_pull_request_template_drawn_again_leaves_the_views_that_read_it_as_they_are(
    cx: &mut TestAppContext,
) {
    assert_eq!(
        project_section_drawn_again("pull_request_template", cx),
        0,
        "{NOT_DRAWN_AGAIN}"
    );
}

#[gpui_kit::test]
fn a_project_s_title_rule_drawn_again_leaves_the_views_that_read_it_as_they_are(
    cx: &mut TestAppContext,
) {
    assert_eq!(
        project_section_drawn_again("title_rule", cx),
        0,
        "{NOT_DRAWN_AGAIN}"
    );
}
