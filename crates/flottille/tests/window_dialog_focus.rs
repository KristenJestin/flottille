//! A dialog that closes gives the keys back to what had them (#2175, `docs/design.md` §10):
//! after each of a bot's dialogs, and the window's others, closed by Escape, Cancel or Save,
//! Ctrl+K opens the switcher at once and what is typed goes in the composer, where its caret was.
//! On GPUI's test platform in front of a real daemon with its own temporary HOME and XDG folders,
//! a fake agent and a throwaway repository. No window opens on a screen.

use crate::common;

use std::sync::Arc;
use std::time::{Duration, Instant};

use common::User;
use flottille_window::Shell;
use flottille_window::bot_tasks::history_entry_id;
use flottille_window::bots::{
    bot_memory_entry_id, bot_menu_id, bot_notebook_entry_id, bot_remove_entry_id,
    bot_settings_entry_id, new_bot_id,
};
use flottille_window::link::Connect;
use flottille_window::shell::Selection;
use gpui_design_system::omarchy::Environment;
use gpui_kit::base::input::TextareaState;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{ElementId, Entity, Focusable as _, TestAppContext, VisualTestContext, px, size};
use serde_json::json;

fn user() -> User {
    let user = User::with_fake_agent();
    user.fake_script(json!({"turns": [
        {"when": "hello", "do": [{"say": "Hello."}]}
    ]}));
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

fn present(cx: &mut VisualTestContext, id: impl Into<ElementId>) -> bool {
    let id = id.into();
    cx.update(|window, _| window.try_find(id).is_some())
}

/// Whether the dialog `id` is drawn, by its title: a page's button may have the dialog's own id.
fn dialog(cx: &mut VisualTestContext, id: &str) -> bool {
    present(cx, format!("{id}-title"))
}

/// Waits for the element to be drawn, then clicks it.
fn click(shell: &Entity<Shell>, cx: &mut VisualTestContext, id: impl Into<ElementId>) {
    let id = id.into();
    until(shell, cx, &format!("{id:?} is drawn"), |cx| {
        present(cx, id.clone())
    });
    settle(shell, cx);
    cx.update(|window, cx| window.click(id, cx));
    settle(shell, cx);
}

/// The window on the page of `Ada`, the default bot, `ab` typed in its composer and the caret
/// between the two: the composer's field.
fn writing_to_ada<'a>(
    user: &User,
    cx: &'a mut TestAppContext,
) -> (
    Entity<Shell>,
    Entity<TextareaState>,
    &'a mut VisualTestContext,
) {
    let made = user
        .call(
            "bot.create",
            json!({"name": "Ada", "look": {"colour": "#4f8cf7"}, "default": true}),
        )
        .unwrap();
    let id = made["bot"]["id"].as_str().unwrap().to_owned();
    let env = Environment {
        os_release: user.path("os-release"),
        state_home: user.path("state"),
    };
    cx.update(|cx| flottille_window::init_with(env, cx));
    let connect: Connect = Arc::new(user.connector());
    let (shell, cx) = cx.add_window_view(|window, cx| Shell::new_polled(connect, window, cx));
    cx.simulate_resize(size(px(1280.), px(1600.)));
    until(&shell, cx, "the bot's page", |cx| present(cx, "bot-header"));
    let field = write_ab(&shell, &id, cx);
    (shell, field, cx)
}

/// Types `ab` in the composer of the page of `row`, the caret between the two.
fn write_ab(shell: &Entity<Shell>, row: &str, cx: &mut VisualTestContext) -> Entity<TextareaState> {
    click(shell, cx, "reply-field");
    cx.simulate_input("ab");
    cx.simulate_keystrokes("left");
    settle(shell, cx);
    let field = shell
        .read_with(cx, |shell, _| shell.reply_of(row).cloned())
        .expect("the page's composer")
        .read_with(cx, |reply, _| reply.field().clone());
    assert_eq!(text(&field, cx), "ab");
    field
}

fn text(field: &Entity<TextareaState>, cx: &mut VisualTestContext) -> String {
    field.read_with(cx, |field, _| field.value().to_string())
}

fn switcher_is_open(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> bool {
    shell.read_with(cx, |shell, cx| shell.switcher().read(cx).is_open())
}

/// The dialog `id` closed: Ctrl+K opens the switcher at once, and what is typed goes in the
/// composer `field` between the `a` and the `b`.
fn the_keys_are_back(
    shell: &Entity<Shell>,
    field: &Entity<TextareaState>,
    id: &str,
    cx: &mut VisualTestContext,
) {
    assert!(!dialog(cx, id), "{id} is closed");
    cx.simulate_keystrokes("ctrl-k");
    settle(shell, cx);
    assert!(
        switcher_is_open(shell, cx),
        "Ctrl+K opens the switcher once {id} is closed"
    );
    cx.simulate_keystrokes("escape");
    settle(shell, cx);
    assert!(!switcher_is_open(shell, cx));
    cx.simulate_input("X");
    settle(shell, cx);
    assert_eq!(
        text(field, cx),
        "aXb",
        "typed in the composer, where its caret was, once {id} is closed"
    );
}

/// Opens the entry `entry` of the bot's "⋯", whose dialog is `id`.
fn open_from_the_menu(
    shell: &Entity<Shell>,
    entry: impl Into<ElementId>,
    id: &str,
    cx: &mut VisualTestContext,
) {
    click(shell, cx, bot_menu_id());
    click(shell, cx, entry);
    until(shell, cx, &format!("{id} opens"), |cx| dialog(cx, id));
    settle(shell, cx);
}

fn escape(shell: &Entity<Shell>, cx: &mut VisualTestContext) {
    cx.simulate_keystrokes("escape");
    settle(shell, cx);
}

/// A dialog of the bot's "⋯", closed by Escape.
fn closed_by_escape(entry: ElementId, id: &str, cx: &mut TestAppContext) {
    let user = user();
    let (shell, field, cx) = writing_to_ada(&user, cx);
    open_from_the_menu(&shell, entry, id, cx);
    escape(&shell, cx);
    the_keys_are_back(&shell, &field, id, cx);
}

/// A dialog of the bot's "⋯", closed by its button `button`.
fn closed_by_its_button(entry: ElementId, id: &str, button: &'static str, cx: &mut TestAppContext) {
    let user = user();
    let (shell, field, cx) = writing_to_ada(&user, cx);
    open_from_the_menu(&shell, entry, id, cx);
    click(&shell, cx, button);
    the_keys_are_back(&shell, &field, id, cx);
}

#[gpui_kit::test]
fn the_keys_are_back_after_a_bots_settings_closed_by_escape(cx: &mut TestAppContext) {
    closed_by_escape(bot_settings_entry_id(), "bot-settings", cx);
}

#[gpui_kit::test]
fn the_keys_are_back_after_a_bots_settings_closed_by_cancel(cx: &mut TestAppContext) {
    closed_by_its_button(
        bot_settings_entry_id(),
        "bot-settings",
        "bot-settings-cancel",
        cx,
    );
}

#[gpui_kit::test]
fn the_keys_are_back_after_a_bots_settings_closed_by_save(cx: &mut TestAppContext) {
    let user = user();
    let (shell, field, cx) = writing_to_ada(&user, cx);
    open_from_the_menu(&shell, bot_settings_entry_id(), "bot-settings", cx);
    click(&shell, cx, "bot-settings-name");
    cx.simulate_input("n");
    settle(&shell, cx);
    click(&shell, cx, "bot-settings-save");
    until(&shell, cx, "the settings are saved and closed", |cx| {
        !dialog(cx, "bot-settings")
    });
    assert_ne!(
        user.call("bot.list", json!({})).unwrap()["bots"][0]["name"],
        "Ada",
        "the new name is saved"
    );
    the_keys_are_back(&shell, &field, "bot-settings", cx);
}

#[gpui_kit::test]
fn the_keys_are_back_after_a_bots_notebook_closed_by_escape(cx: &mut TestAppContext) {
    closed_by_escape(bot_notebook_entry_id(), "bot-notebook", cx);
}

#[gpui_kit::test]
fn the_keys_are_back_after_a_bots_notebook_closed_by_its_button(cx: &mut TestAppContext) {
    closed_by_its_button(
        bot_notebook_entry_id(),
        "bot-notebook",
        "bot-notebook-close",
        cx,
    );
}

#[gpui_kit::test]
fn the_keys_are_back_after_a_bots_memory_closed_by_escape(cx: &mut TestAppContext) {
    closed_by_escape(bot_memory_entry_id(), "bot-memory", cx);
}

#[gpui_kit::test]
fn the_keys_are_back_after_a_bots_memory_closed_by_its_button(cx: &mut TestAppContext) {
    closed_by_its_button(bot_memory_entry_id(), "bot-memory", "bot-memory-close", cx);
}

#[gpui_kit::test]
fn the_keys_are_back_after_an_entry_is_saved_in_a_bots_memory(cx: &mut TestAppContext) {
    let user = user();
    let (shell, field, cx) = writing_to_ada(&user, cx);
    open_from_the_menu(&shell, bot_memory_entry_id(), "bot-memory", cx);
    click(&shell, cx, "memory-new");
    click(&shell, cx, "memory-form-title-box");
    cx.simulate_input("Ask before closing a ticket");
    settle(&shell, cx);
    click(&shell, cx, "memory-form-save");
    until(&shell, cx, "the entry is saved", |cx| {
        !dialog(cx, "memory-entry-form")
    });
    settle(&shell, cx);
    // The form gave the keys to the memory under it: Escape closes that one.
    assert!(dialog(cx, "bot-memory"));
    escape(&shell, cx);
    the_keys_are_back(&shell, &field, "bot-memory", cx);
}

#[gpui_kit::test]
fn the_keys_are_back_after_a_bots_task_history_closed_by_escape(cx: &mut TestAppContext) {
    closed_by_escape(history_entry_id(), "bot-task-history", cx);
}

#[gpui_kit::test]
fn the_keys_are_back_after_a_bots_task_history_closed_by_its_button(cx: &mut TestAppContext) {
    closed_by_its_button(
        history_entry_id(),
        "bot-task-history",
        "bot-task-history-close",
        cx,
    );
}

#[gpui_kit::test]
fn the_keys_are_back_after_a_bots_removal_is_cancelled(cx: &mut TestAppContext) {
    closed_by_its_button(
        bot_remove_entry_id(),
        "bot-removal",
        "bot-removal-cancel",
        cx,
    );
}

#[gpui_kit::test]
fn the_keys_are_back_after_new_bot_closed_by_escape_and_by_cancel(cx: &mut TestAppContext) {
    let user = user();
    let (shell, field, cx) = writing_to_ada(&user, cx);
    click(&shell, cx, new_bot_id());
    assert!(dialog(cx, "new-bot-dialog"));
    escape(&shell, cx);
    // The keys are the composer's again: the next dialog gives them back to it too.
    let focus = cx.update(|_, cx| field.read(cx).focus_handle(cx));
    assert!(cx.update(|window, _| focus.is_focused(window)));
    click(&shell, cx, new_bot_id());
    assert!(dialog(cx, "new-bot-dialog"));
    click(&shell, cx, "new-bot-dialog-cancel");
    the_keys_are_back(&shell, &field, "new-bot-dialog", cx);
}

#[gpui_kit::test]
fn the_keys_are_back_after_the_dialogs_of_the_sidebar(cx: &mut TestAppContext) {
    let user = user();
    let (shell, field, cx) = writing_to_ada(&user, cx);
    shell.update_in(cx, |shell, window, cx| shell.add_project(window, cx));
    settle(&shell, cx);
    assert!(dialog(cx, "add-project-modal"));
    escape(&shell, cx);
    // The keys are the composer's again, and the next dialog gives them back to it too.
    let focus = cx.update(|_, cx| field.read(cx).focus_handle(cx));
    assert!(cx.update(|window, _| focus.is_focused(window)));
    shell.update_in(cx, |shell, window, cx| shell.new_group(window, cx));
    settle(&shell, cx);
    assert!(dialog(cx, "group-name"));
    cx.simulate_input("Work");
    settle(&shell, cx);
    click(&shell, cx, "group-name-save");
    the_keys_are_back(&shell, &field, "group-name", cx);
}

/// A dialog its page draws (the end of a session) gives the keys back as those of the host do.
#[gpui_kit::test]
fn the_keys_are_back_after_a_pages_own_dialog(cx: &mut TestAppContext) {
    let user = user();
    let session = user
        .call("agent.run", json!({"project": "app", "message": "hello"}))
        .unwrap()["agent"]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let (shell, _, cx) = writing_to_ada(&user, cx);
    shell.update_in(cx, |shell, window, cx| {
        shell.open(Selection::Session(session.clone()), window, cx)
    });
    until(&shell, cx, "the session's page", |cx| {
        present(cx, "session-title")
    });
    settle(&shell, cx);
    let field = write_ab(&shell, &session, cx);
    until(&shell, cx, "the session's row in the rail", |cx| {
        common::rail_menu_offered(cx)
    });
    common::open_rail_menu(cx);
    settle(&shell, cx);
    click(&shell, cx, "rail-agent-end");
    until(&shell, cx, "the question", |cx| {
        dialog(cx, "session-end-modal")
    });
    click(&shell, cx, "session-end-modal-cancel");
    the_keys_are_back(&shell, &field, "session-end-modal", cx);
}

/// Settings opened over the composer: a dialog of Settings that closes gives the keys to the
/// window, which Escape closes Settings from, never to the composer under it.
#[gpui_kit::test]
fn a_dialog_over_settings_never_gives_the_keys_to_the_composer_under_it(cx: &mut TestAppContext) {
    let user = user();
    let (shell, field, cx) = writing_to_ada(&user, cx);
    shell.update_in(cx, |shell, window, cx| {
        shell.open(Selection::Settings, window, cx)
    });
    until(&shell, cx, "Settings", |cx| dialog(cx, "settings-dialog"));
    settle(&shell, cx);
    click(&shell, cx, "settings-tabs-general");
    click(&shell, cx, "about-edit");
    until(&shell, cx, "the dialog", |cx| dialog(cx, "about-dialog"));
    escape(&shell, cx);
    assert!(!dialog(cx, "about-dialog"));
    cx.simulate_input("X");
    settle(&shell, cx);
    assert_eq!(text(&field, cx), "ab", "nothing typed under Settings");
    escape(&shell, cx);
    assert!(!dialog(cx, "settings-dialog"), "Escape closes Settings");
}
