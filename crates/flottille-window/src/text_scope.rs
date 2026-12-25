//! What keeps a text selection inside the message it begins in, at no cost at rest.
//!
//! A text drawn in a selection scope of its own (`text_selection_scope`, gpui-base) writes a
//! global each time it is drawn, which every selectable text reads: one drawn in a scope is built
//! again on the next frame, whatever that frame is of, and so are all the others (#2426: the whole
//! conversation, thirty times a second, for a face that moves). So a message is in its scope only
//! while a text is being selected. At rest all of them are in the default scope, nothing is
//! written, and the active scope is one no text is in: a press beside the messages selects none.
//! A press on a message makes the default scope the active one, leaves that message there and
//! puts the others in their own scopes, out of its reach; once nothing is selected any more, all
//! come back.

use std::cell::Cell;
use std::time::Duration;

use gpui_kit::base::{TextSelection, TextSelectionScopeId};
use gpui_kit::{App, Global, Window};

/// How often a selection that was cleared is looked for: nothing says it.
const LOOK: Duration = Duration::from_secs(1);
/// How many looks a press that selected nothing is kept for: Shift and a second press in the same
/// message select from the first.
const KEPT: u32 = 10;

struct Selecting {
    /// The scope no text is in, the active one at rest.
    nobody: TextSelectionScopeId,
    /// The message left in the default scope, while a text is being selected.
    free: Option<TextSelectionScopeId>,
    /// The button is held: a selection may come of it.
    held: Cell<bool>,
    /// The looks since the last press.
    looks: Cell<u32>,
}

impl Global for Selecting {}

pub(crate) fn init(cx: &mut App) {
    cx.set_global(Selecting {
        nobody: TextSelectionScopeId::new(),
        free: None,
        held: Cell::new(false),
        looks: Cell::new(0),
    });
}

/// The window opens: nothing is selected in it.
pub(crate) fn begin(window: &mut Window, cx: &mut App) {
    let nobody = cx.global::<Selecting>().nobody;
    TextSelection::activate_scope(nobody, window, cx);
}

/// Leaves the message of `free` in the default scope, or all of them; the others are drawn again.
fn leave(free: Option<TextSelectionScopeId>, cx: &mut App) {
    let nobody = cx.global::<Selecting>().nobody;
    cx.set_global(Selecting {
        nobody,
        free,
        held: Cell::new(free.is_some()),
        looks: Cell::new(0),
    });
}

/// Whether the message of `scope` is drawn in its scope now.
pub(crate) fn scoped(scope: TextSelectionScopeId, cx: &App) -> bool {
    let free = cx.global::<Selecting>().free;
    free.is_some_and(|free| free != scope)
}

/// The left button is pressed on the message of `scope`: what it selects stays in it.
pub(crate) fn press(scope: TextSelectionScopeId, window: &mut Window, cx: &mut App) {
    let selecting = cx.global::<Selecting>();
    selecting.held.set(true);
    selecting.looks.set(0);
    let begins = selecting.free.is_none();
    let active = match selecting.free {
        Some(free) if free != scope => scope,
        _ => TextSelectionScopeId::default(),
    };
    TextSelection::activate_scope(active, window, cx);
    if begins {
        leave(Some(scope), cx);
        // The others are out of its reach before the pointer gets to them.
        window.refresh();
        window
            .spawn(cx, async move |cx| {
                loop {
                    cx.background_executor().timer(LOOK).await;
                    if cx.update(rest).unwrap_or(true) {
                        break;
                    }
                }
            })
            .detach();
    }
}

/// A button is released, wherever the pointer is.
pub(crate) fn release(cx: &App) {
    cx.global::<Selecting>().held.set(false);
}

/// Puts every message back in the default scope once nothing is selected; whether it did.
fn rest(window: &mut Window, cx: &mut App) -> bool {
    let selecting = cx.global::<Selecting>();
    selecting.looks.set(selecting.looks.get() + 1);
    let kept = selecting.held.get() || selecting.looks.get() < KEPT;
    if kept || TextSelection::has_selection(window, cx) {
        return false;
    }
    leave(None, cx);
    begin(window, cx);
    true
}
