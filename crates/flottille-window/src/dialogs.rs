//! Every dialog of the window is made here (#1572): the kit's `Modal` or `Confirm`, which says, as
//! its view draws it, whether it is open. While one is, the window holds this machine's update
//! back (`docs/releases.md`, "Install when idle"): a restart would lose what the user is filling.
//! One way to make a dialog, so that none forgets it: `Modal::new` and `Confirm::new` are refused
//! anywhere else (`tests/window_rules.rs`), but for the two Settings modals of `page.rs`, which
//! hold no input of their own (every edit in them is a dialog, which holds), and What's new
//! (`whats_new.rs`), which holds no input and is opened from the update's own button: left open,
//! it would hold back the install it describes.
//!
//! A dialog is known by its id and the view that draws it (each machine's Settings has its own
//! sections, so one id may be drawn by several views), and only its changes are said: nothing is
//! read or drawn again for it at every frame. The window's host of dialogs (`modals.rs`) hears each
//! change and gives the focus back, whichever view draws the dialog.

use std::rc::Rc;

use gpui_design_system::{Confirm, FollowFocus, Modal};
use gpui_kit::{
    AnyWeakEntity, App, Context, ElementId, Entity, EntityId, Global, IntoElement, ScrollHandle,
    SharedString, StatefulInteractiveElement, Subscription, Window,
};

/// A dialog that opened or closed: its id, the view that draws it, and whether it is open now. One
/// that went with its view (the page it is in, let go) closed too: `view` is gone then.
pub struct Change {
    pub id: ElementId,
    pub owner: EntityId,
    pub view: AnyWeakEntity,
    pub open: bool,
}

/// What is told of each dialog that opens or closes.
pub type OnChange = Rc<dyn Fn(&Change, &mut App)>;

/// The dialogs open, by id and the view that draws them, with what waits for that view to go, and
/// who is told.
#[derive(Default)]
struct Dialogs {
    open: Vec<(ElementId, EntityId, AnyWeakEntity, Subscription)>,
    on_change: Option<OnChange>,
}

impl Global for Dialogs {}

fn said<T: 'static>(id: &ElementId, open: bool, cx: &mut Context<T>) {
    let of = cx.entity();
    said_by(id, open, &of, cx);
}

/// What [`said`] does for the view `of`.
fn said_by<T: 'static>(id: &ElementId, open: bool, of: &Entity<T>, cx: &mut App) {
    let (owner, view) = (of.entity_id(), AnyWeakEntity::from(of.downgrade()));
    // Read first, written only on a change: writing a global tells its observers, and every
    // draw of every dialog would have the window drawn again.
    let at = cx.try_global::<Dialogs>().and_then(|dialogs| {
        dialogs
            .open
            .iter()
            .position(|(known, by, ..)| known == id && *by == owner)
    });
    match (open, at) {
        (true, None) => {
            // Its first frame is the one being drawn: done once this update is.
            // Its first frame is the one being built: written once that frame is drawn.
            crate::timings::opened("dialog", cx);
            if let Some(timings) = crate::timings::of(cx)
                && timings.on()
            {
                cx.defer(move |cx| {
                    let drawn = timings.clone();
                    let window = cx.active_window();
                    let asked = window.is_some_and(|window| {
                        window
                            .update(cx, |_, window, _| {
                                window.on_next_frame(move |_, _| drawn.shown("dialog"))
                            })
                            .is_ok()
                    });
                    if !asked {
                        timings.shown("dialog");
                    }
                });
            }
            let left = id.clone();
            let gone = cx.observe_release(of, move |_, cx| went(&left, owner, cx));
            cx.default_global::<Dialogs>()
                .open
                .push((id.clone(), owner, view.clone(), gone));
        }
        (false, Some(at)) => {
            drop(cx.default_global::<Dialogs>().open.remove(at));
        }
        _ => return,
    }
    tell(
        Change {
            id: id.clone(),
            owner,
            view,
            open,
        },
        cx,
    );
}

/// The view `owner` went with its dialog `id` open: nothing draws it closed.
fn went(id: &ElementId, owner: EntityId, cx: &mut App) {
    let open = &mut cx.default_global::<Dialogs>().open;
    let Some(at) = open
        .iter()
        .position(|(known, by, ..)| known == id && *by == owner)
    else {
        return;
    };
    let (id, owner, view, _) = open.remove(at);
    let open = false;
    tell(
        Change {
            id,
            owner,
            view,
            open,
        },
        cx,
    );
}

fn tell(change: Change, cx: &mut App) {
    // Told once the view is drawn: the one told may update entities of its own.
    cx.defer(move |cx| {
        if let Some(on_change) = cx
            .try_global::<Dialogs>()
            .and_then(|dialogs| dialogs.on_change.clone())
        {
            on_change(&change, cx);
        }
    });
}

/// The kit's `Modal`, open as `open` says.
pub fn modal<T: 'static>(
    id: impl Into<ElementId>,
    title: impl Into<SharedString>,
    open: bool,
    cx: &mut Context<T>,
) -> Modal {
    let id = id.into();
    said(&id, open, cx);
    Modal::new(id, title).open(open)
}

/// The kit's `Modal` of the entity `of`, open as `open` says, made with the entity read, never
/// updated: a view written while the window draws has every view that read it drawn again
/// (#2016).
pub fn modal_of<T: 'static>(
    id: impl Into<ElementId>,
    title: impl Into<SharedString>,
    open: bool,
    of: &Entity<T>,
    cx: &mut App,
) -> Modal {
    let id = id.into();
    said_by(&id, open, of, cx);
    Modal::new(id, title).open(open)
}

/// The kit's `Confirm`, open as `open` says.
pub fn confirm<T: 'static>(
    id: impl Into<ElementId>,
    question: impl Into<SharedString>,
    open: bool,
    cx: &mut Context<T>,
) -> Confirm {
    let id = id.into();
    said(&id, open, cx);
    Confirm::new(id, question).open(open)
}

/// The kit's `Confirm` of the entity `of`, open as `open` says, made as [`modal_of`] is.
pub fn confirm_of<T: 'static>(
    id: impl Into<ElementId>,
    question: impl Into<SharedString>,
    open: bool,
    of: &Entity<T>,
    cx: &mut App,
) -> Confirm {
    let id = id.into();
    said_by(&id, open, of, cx);
    Confirm::new(id, question).open(open)
}

/// `column`, the part `id` of a dialog that scrolls by itself, brought to the stop that has the
/// focus as the dialog's own body is. Its place is forgotten once it is no longer drawn.
pub fn following(
    id: &'static str,
    column: impl StatefulInteractiveElement + IntoElement,
    window: &mut Window,
    cx: &mut App,
) -> FollowFocus {
    let scroll = window
        .use_keyed_state(
            ElementId::NamedChild(std::sync::Arc::new(id.into()), "scroll".into()),
            cx,
            |_, _| ScrollHandle::new(),
        )
        .read(cx)
        .clone();
    FollowFocus::new(id, &scroll, column.track_scroll(&scroll))
}

/// Whether a dialog is open that `known` does not know, by its id and the view that draws it.
pub fn any_other(known: impl Fn(&ElementId, EntityId) -> bool, cx: &mut App) -> bool {
    any_open(cx)
        && cx
            .global::<Dialogs>()
            .open
            .iter()
            .any(|(id, owner, ..)| !known(id, *owner))
}

/// Whether a dialog is open; one whose view is gone is forgotten.
pub fn any_open(cx: &mut App) -> bool {
    let gone = cx.try_global::<Dialogs>().is_some_and(|dialogs| {
        dialogs
            .open
            .iter()
            .any(|(_, _, view, _)| view.upgrade().is_none())
    });
    if gone {
        cx.default_global::<Dialogs>()
            .open
            .retain(|(_, _, view, _)| view.upgrade().is_some());
    }
    cx.try_global::<Dialogs>()
        .is_some_and(|dialogs| !dialogs.open.is_empty())
}

/// `on_change` is told each time a dialog opens or closes.
pub fn on_change(on_change: OnChange, cx: &mut App) {
    cx.default_global::<Dialogs>().on_change = Some(on_change);
}
