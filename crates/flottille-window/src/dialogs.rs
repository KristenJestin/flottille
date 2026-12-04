//! Every dialog of the window is made here (#1572): the kit's `Modal` or `Confirm`, which says, as
//! it is drawn open, that it is. The window's root reads what the last frame drew open and holds
//! this machine's update back while a dialog is (`docs/releases.md`, "Install when idle"): a
//! restart would lose what the user is filling. One way to make a dialog, so that none forgets
//! it: `Modal::new` and `Confirm::new` are refused anywhere else (`tests/window_rules.rs`), but
//! for the two Settings modals of `page.rs`, which hold no input of their own (every edit in them
//! is a dialog, which holds).

use gpui_design_system::{Confirm, Modal};
use gpui_kit::{App, ElementId, Global, SharedString};

/// The dialogs drawn open in the frame the window's root last read, and since.
#[derive(Default)]
struct Drawn {
    read: Vec<ElementId>,
    since: Vec<ElementId>,
}

impl Global for Drawn {}

/// A dialog drawn open or closed. One that changed since the frame the root read (opened, or
/// closed) has the window drawn once more, so that the root reads it: a still window draws no
/// frame of its own. Compared once the frame is drawn whole: one id may be drawn closed in one
/// place and open in another (each machine's Settings has its own sections).
fn said(id: &ElementId, open: bool, cx: &mut App) {
    let drawn = cx.default_global::<Drawn>();
    if open {
        drawn.since.push(id.clone());
    }
    if drawn.read.contains(id) != open {
        let id = id.clone();
        cx.defer(move |cx| {
            let drawn = cx.default_global::<Drawn>();
            if drawn.read.contains(&id) != drawn.since.contains(&id) {
                cx.refresh_windows();
            }
        });
    }
}

/// The kit's `Modal`, open as `open` says.
pub fn modal(
    id: impl Into<ElementId>,
    title: impl Into<SharedString>,
    open: bool,
    cx: &mut App,
) -> Modal {
    let id = id.into();
    said(&id, open, cx);
    Modal::new(id, title).open(open)
}

/// The kit's `Confirm`, open as `open` says.
pub fn confirm(
    id: impl Into<ElementId>,
    question: impl Into<SharedString>,
    open: bool,
    cx: &mut App,
) -> Confirm {
    let id = id.into();
    said(&id, open, cx);
    Confirm::new(id, question).open(open)
}

/// The dialogs the last frame drew open: the root asks before it draws the next one, which says
/// them again.
pub fn drawn_open(cx: &mut App) -> Vec<ElementId> {
    let drawn = cx.default_global::<Drawn>();
    drawn.read = std::mem::take(&mut drawn.since);
    drawn.read.clone()
}
