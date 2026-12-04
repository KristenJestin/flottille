//! Every dialog of the window is made here (#1572): the kit's `Modal` or `Confirm`, which says, as
//! it is drawn open, that it is. The window's root reads what the last frame drew open and holds
//! this machine's update back while a dialog is (`docs/releases.md`, "Install when idle"): a
//! restart would lose what the user is filling. One way to make a dialog, so that none forgets
//! it: `Modal::new` and `Confirm::new` are refused anywhere else (`tests/window_rules.rs`), but
//! for the two Settings modals of `page.rs`, which hold no input of their own (every edit in them
//! is a dialog, which holds).

use gpui_design_system::{Confirm, Modal};
use gpui_kit::{App, ElementId, Global, SharedString};

/// The dialogs drawn open since the window's root last read them.
#[derive(Default)]
struct Drawn(Vec<ElementId>);

impl Global for Drawn {}

fn said(id: &ElementId, open: bool, cx: &mut App) {
    if open {
        cx.default_global::<Drawn>().0.push(id.clone());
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

/// The dialogs the last frame drew open, forgotten: the root asks before it draws the next one.
pub fn drawn_open(cx: &mut App) -> Vec<ElementId> {
    std::mem::take(&mut cx.default_global::<Drawn>().0)
}
