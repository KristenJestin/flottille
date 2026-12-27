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
use flottille_window::bots::{
    bot_memory_entry_id, bot_menu_id, bot_notebook_entry_id, bot_remove_entry_id,
    bot_settings_entry_id, new_bot_id,
};
use flottille_window::link::Connect;
use flottille_window::shell::Selection;
use gpui_design_system::omarchy::Environment;
use gpui_kit::base::Root;
use gpui_kit::base::input::TextareaState;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{
    App, AppContext as _, ElementId, Entity, Focusable as _, Keystroke, TestAppContext,
    VisualTestContext, px, size,
};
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
    // Under the root the real window has, which moves the focus on Tab.
    let mut built = None;
    let (_, cx) = cx.add_window_view(|window, cx| {
        let shell = cx.new(|cx| Shell::new_polled(connect, window, cx));
        built = Some(shell.clone());
        Root::new(shell, window, cx)
    });
    let shell = built.unwrap();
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
    let field = composer_of(shell, row, cx);
    assert_eq!(text(&field, cx), "ab");
    field
}

/// The field of the composer of the page of `row`.
fn composer_of(
    shell: &Entity<Shell>,
    row: &str,
    cx: &mut VisualTestContext,
) -> Entity<TextareaState> {
    shell
        .read_with(cx, |shell, _| shell.reply_of(row).cloned())
        .expect("the page's composer")
        .read_with(cx, |reply, _| reply.field().clone())
}

/// A session of `app`, its page open: its row.
fn on_a_session(user: &User, shell: &Entity<Shell>, cx: &mut VisualTestContext) -> String {
    let session = user
        .call("agent.run", json!({"project": "app", "message": "hello"}))
        .unwrap()["agent"]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    until(shell, cx, "the session is listed", |cx| {
        shell.read_with(cx, |shell, _| shell.session(&session).is_some())
    });
    open(shell, Selection::Session(session.clone()), cx);
    until(shell, cx, "the session's page", |cx| {
        present(cx, "session-title")
    });
    settle(shell, cx);
    session
}

fn open(shell: &Entity<Shell>, page: Selection, cx: &mut VisualTestContext) {
    shell.update_in(cx, |shell, window, cx| shell.open(page, window, cx));
    settle(shell, cx);
}

/// Asks to end the session whose page is open.
fn ask_to_end(shell: &Entity<Shell>, cx: &mut VisualTestContext) {
    until(shell, cx, "the session's row in the rail", |cx| {
        common::rail_menu_offered(cx)
    });
    common::open_rail_menu(cx);
    settle(shell, cx);
    click(shell, cx, "rail-agent-end");
    until(shell, cx, "the question", |cx| {
        dialog(cx, "session-end-modal")
    });
}

/// Presses `first`, then `then` before any frame is drawn between the two, as two keys that come
/// faster than the frames: the effects of the first are over, its frame is not.
fn press_before_a_frame(first: &'static str, then: &'static str, cx: &mut VisualTestContext) {
    let [first, then] = [first, then].map(|key| Keystroke::parse(key).unwrap());
    cx.update(|window, cx| {
        let window_handle = window.window_handle();
        window.dispatch_keystroke(first, cx);
        // The test platform draws once every effect is over: the second key comes behind those
        // of the first, and before that.
        after_effects(8, cx, move |cx| {
            window_handle
                .update(cx, |_, window, cx| {
                    window.dispatch_keystroke(then, cx);
                })
                .unwrap();
        });
    });
    cx.run_until_parked();
}

fn after_effects(turns: usize, cx: &mut App, then: impl FnOnce(&mut App) + 'static) {
    cx.defer(move |cx| match turns {
        0 => then(cx),
        _ => after_effects(turns - 1, cx, then),
    });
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
fn the_keys_are_back_after_a_bots_removal_is_cancelled(cx: &mut TestAppContext) {
    closed_by_its_button(
        bot_remove_entry_id(),
        "bot-removal",
        "bot-removal-cancel",
        cx,
    );
}

/// Whether the element `id` has the focus.
fn on(cx: &mut VisualTestContext, id: &str) -> bool {
    let id = id.to_owned();
    cx.update(|window, _| window.try_find(id).and_then(|found| found.focused())) == Some(true)
}

/// Presses `key` as the keyboard does, down then up.
fn press(shell: &Entity<Shell>, key: &str, cx: &mut VisualTestContext) {
    cx.update(|window, cx| window.press(key, cx));
    settle(shell, cx);
}

/// #2346: a confirmation is answered without the pointer, and never by the key that opened it.
#[gpui_kit::test]
fn a_confirmation_is_accepted_from_the_keyboard(cx: &mut TestAppContext) {
    let user = user();
    let (shell, field, cx) = writing_to_ada(&user, cx);
    let bots = || user.call("bot.list", json!({})).unwrap()["bots"].clone();
    open_from_the_menu(&shell, bot_remove_entry_id(), "bot-removal", cx);
    assert!(!on(cx, "bot-removal-action"), "not on the danger button");
    press(&shell, "enter", cx);
    assert!(dialog(cx, "bot-removal"), "Enter removes nothing yet");
    press(&shell, "tab", cx);
    assert!(on(cx, "bot-removal-cancel"));
    press(&shell, "space", cx);
    the_keys_are_back(&shell, &field, "bot-removal", cx);
    assert_eq!(bots().as_array().map(Vec::len), Some(1));

    open_from_the_menu(&shell, bot_remove_entry_id(), "bot-removal", cx);
    press(&shell, "tab", cx);
    press(&shell, "tab", cx);
    assert!(on(cx, "bot-removal-action"));
    press(&shell, "enter", cx);
    until(&shell, cx, "the bot is removed", |_| {
        bots().as_array().is_some_and(Vec::is_empty)
    });
}

/// #2346: in a window too low for the form, Tab brings what it reaches into sight.
#[gpui_kit::test]
fn a_dialog_scrolls_to_the_stop_that_has_the_focus(cx: &mut TestAppContext) {
    let user = user();
    let (shell, _, cx) = writing_to_ada(&user, cx);
    click(&shell, cx, new_bot_id());
    cx.simulate_resize(size(px(1280.), px(500.)));
    settle(&shell, cx);
    let shown = |cx: &mut VisualTestContext| {
        cx.update(|window, _| {
            let top = window.find("new-bot-dialog-title").bounds().bottom();
            window.find("new-bot-name").bounds().top() >= top
        })
    };
    assert!(shown(cx), "opened at its top");
    // Back from its first stop: Create, Cancel, then the last stop of the form.
    press(&shell, "shift-tab", cx);
    assert!(on(cx, "new-bot-create"));
    press(&shell, "shift-tab", cx);
    assert!(on(cx, "new-bot-dialog-cancel"));
    assert!(shown(cx), "its buttons are always in sight");
    press(&shell, "shift-tab", cx);
    assert!(!shown(cx), "the form is scrolled to its last stop");
    for _ in 0..3 {
        press(&shell, "tab", cx);
    }
    assert!(shown(cx), "and back to the first");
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
    let (shell, _, cx) = writing_to_ada(&user, cx);
    let session = on_a_session(&user, &shell, cx);
    let field = write_ab(&shell, &session, cx);
    ask_to_end(&shell, cx);
    click(&shell, cx, "session-end-modal-cancel");
    the_keys_are_back(&shell, &field, "session-end-modal", cx);
}

#[gpui_kit::test]
fn the_keys_are_back_after_rename(cx: &mut TestAppContext) {
    let user = user();
    let (shell, _, cx) = writing_to_ada(&user, cx);
    let session = on_a_session(&user, &shell, cx);
    let field = write_ab(&shell, &session, cx);
    for close in ["rename-cancel", "rename-save"] {
        shell.update_in(cx, |shell, window, cx| {
            shell.rename_of(&session, window, cx)
        });
        settle(&shell, cx);
        assert!(present(cx, "rename-save"));
        cx.simulate_input("The login");
        settle(&shell, cx);
        click(&shell, cx, close);
        assert!(!present(cx, "rename-save"), "{close} closes it");
        let focus = cx.update(|_, cx| field.read(cx).focus_handle(cx));
        assert!(cx.update(|window, _| focus.is_focused(window)), "{close}");
    }
    cx.simulate_input("X");
    settle(&shell, cx);
    assert_eq!(text(&field, cx), "aXb");
}

/// A letter typed right after Escape, before the frame that closes the switcher, goes in the
/// composer.
#[gpui_kit::test]
fn a_letter_before_the_closing_frame_goes_in_the_composer(cx: &mut TestAppContext) {
    let user = user();
    let (shell, field, cx) = writing_to_ada(&user, cx);
    cx.simulate_keystrokes("ctrl-k");
    settle(&shell, cx);
    assert!(switcher_is_open(&shell, cx));
    press_before_a_frame("escape", "x", cx);
    settle(&shell, cx);
    assert!(!switcher_is_open(&shell, cx));
    assert_eq!(text(&field, cx), "axb");
}

/// The same with a dialog its page draws, which says it closed as it is drawn: that letter comes
/// too early, and the keys are the composer's from the next one.
#[gpui_kit::test]
fn a_letter_before_the_closing_frame_of_a_pages_dialog_loses_no_focus(cx: &mut TestAppContext) {
    let user = user();
    let (shell, _, cx) = writing_to_ada(&user, cx);
    let session = on_a_session(&user, &shell, cx);
    let field = write_ab(&shell, &session, cx);
    ask_to_end(&shell, cx);
    // The focus is in the dialog, as after a click on what it holds.
    let root = shell.read_with(cx, |shell, _| shell.focus_handle());
    cx.update(|window, cx| window.focus(&root, cx));
    settle(&shell, cx);
    press_before_a_frame("escape", "f5", cx);
    settle(&shell, cx);
    the_keys_are_back(&shell, &field, "session-end-modal", cx);
}

/// A page left with its own dialog open (a toast opens a bot): what is opened next gives the keys
/// back to the new page's composer, and the dialog left does so when the user comes back to it.
#[gpui_kit::test]
fn a_page_left_with_its_dialog_open_does_not_keep_the_keys(cx: &mut TestAppContext) {
    let user = user();
    let (shell, ada, cx) = writing_to_ada(&user, cx);
    let bot = shell.read_with(cx, |shell, _| shell.selected().cloned().unwrap());
    let session = on_a_session(&user, &shell, cx);
    write_ab(&shell, &session, cx);
    ask_to_end(&shell, cx);

    // What a toast's action does.
    open(&shell, bot, cx);
    until(&shell, cx, "the bot's page", |cx| present(cx, "bot-header"));
    click(&shell, cx, "reply-field");
    cx.simulate_keystrokes("end left");
    // A key while the menu is open: the menu has the focus, and the composer is what had it.
    click(&shell, cx, bot_menu_id());
    cx.simulate_keystrokes("down");
    click(&shell, cx, bot_settings_entry_id());
    until(&shell, cx, "the settings open", |cx| {
        dialog(cx, "bot-settings")
    });
    settle(&shell, cx);
    escape(&shell, cx);
    the_keys_are_back(&shell, &ada, "bot-settings", cx);

    open(&shell, Selection::Session(session.clone()), cx);
    until(&shell, cx, "the question is shown again", |cx| {
        dialog(cx, "session-end-modal")
    });
    click(&shell, cx, "session-end-modal-cancel");
    let field = composer_of(&shell, &session, cx);
    the_keys_are_back(&shell, &field, "session-end-modal", cx);
}

#[gpui_kit::test]
fn new_session_chosen_in_the_switcher_leaves_the_caret_in_the_new_composer(
    cx: &mut TestAppContext,
) {
    let user = user();
    let (shell, ada, cx) = writing_to_ada(&user, cx);
    cx.simulate_keystrokes("ctrl-k");
    settle(&shell, cx);
    cx.simulate_input("New session");
    settle(&shell, cx);
    cx.simulate_keystrokes("enter");
    settle(&shell, cx);
    assert!(!switcher_is_open(&shell, cx));
    cx.simulate_input("X");
    settle(&shell, cx);
    let field = shell
        .read_with(cx, |shell, _| shell.composer_of("app").cloned())
        .expect("the project's composer")
        .read_with(cx, |composer, _| composer.field().clone());
    assert_eq!(text(&field, cx), "X");
    assert_eq!(text(&ada, cx), "ab");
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
