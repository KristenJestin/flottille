//! What keeps a text selection inside the message it begins in, at no cost at rest.
//!
//! A text drawn in a selection scope of its own (`text_selection_scope`, gpui-base) writes a
//! global each time it is drawn, which every selectable text reads: one drawn in a scope is built
//! again on the next frame, whatever that frame is of, and so are all the others (#2426: the whole
//! conversation, thirty times a second, for a face that moves). So a message is in its scope only
//! while a text is being selected: at rest all of them are in the default scope, the active one,
//! and nothing is written. A press on a message leaves it there and puts the others in their own
//! scopes, out of its reach; once nothing is selected any more, all come back.

use std::cell::Cell;
use std::time::Duration;

use gpui_kit::base::{TextSelection, TextSelectionScopeId};
use gpui_kit::{App, Global, Window};

/// How often a selection that was cleared is looked for: nothing says it.
const LOOK: Duration = Duration::from_secs(1);

#[derive(Default)]
struct Selecting {
    /// The message left in the default scope, while a text is being selected.
    free: Option<TextSelectionScopeId>,
    /// The button is held: a selection may come of it.
    held: Cell<bool>,
}

impl Global for Selecting {}

pub(crate) fn init(cx: &mut App) {
    cx.set_global(Selecting::default());
}

/// Whether the message of `scope` is drawn in its scope now.
pub(crate) fn scoped(scope: TextSelectionScopeId, cx: &App) -> bool {
    let free = cx.global::<Selecting>().free;
    free.is_some_and(|free| free != scope)
}

/// The left button is pressed on the message of `scope`: what it selects stays in it.
pub(crate) fn press(scope: TextSelectionScopeId, window: &mut Window, cx: &mut App) {
    cx.global::<Selecting>().held.set(true);
    match cx.global::<Selecting>().free {
        Some(free) => {
            let active = match free == scope {
                true => TextSelectionScopeId::default(),
                false => scope,
            };
            TextSelection::activate_scope(active, window, cx);
        }
        None => {
            cx.set_global(Selecting {
                free: Some(scope),
                held: Cell::new(true),
            });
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
}

/// The button is released.
pub(crate) fn release(cx: &App) {
    cx.global::<Selecting>().held.set(false);
}

/// Puts every message back in the default scope when nothing is selected; whether it did.
fn rest(window: &mut Window, cx: &mut App) -> bool {
    if cx.global::<Selecting>().held.get() || TextSelection::has_selection(window, cx) {
        return false;
    }
    cx.set_global(Selecting::default());
    TextSelection::activate_scope(TextSelectionScopeId::default(), window, cx);
    true
}
