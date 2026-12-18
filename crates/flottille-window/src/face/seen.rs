//! How far a face is along what has no other trace in the window (a change, a blink, a tilt, the
//! colour of its head), for the tests: GPUI exposes no path drawn on a canvas. A face notes it
//! when it draws; a test reads it, on its own thread.

use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::Arc;

use gpui_kit::{ElementId, Hsla};

thread_local! {
    static SEEN: RefCell<HashMap<ElementId, f32>> = RefCell::new(HashMap::new());
    static COLOURS: RefCell<HashMap<ElementId, Hsla>> = RefCell::new(HashMap::new());
}

/// The id of the part `name` of the face `id`: `<id>-<name>` when the id is a name.
pub(crate) fn part(id: &ElementId, name: &str) -> ElementId {
    match id {
        ElementId::Name(text) => ElementId::Name(format!("{text}-{name}").into()),
        other => ElementId::NamedChild(Arc::new(other.clone()), name.to_owned().into()),
    }
}

pub(crate) fn note(id: &ElementId, value: f32) {
    SEEN.with(|seen| seen.borrow_mut().insert(id.clone(), value));
}

pub(crate) fn note_colour(id: &ElementId, colour: Hsla) {
    COLOURS.with(|seen| seen.borrow_mut().insert(id.clone(), colour));
}

/// What `id` was last drawn at, `None` if it never was on this thread.
#[doc(hidden)]
pub fn seen(id: impl Into<ElementId>) -> Option<f32> {
    SEEN.with(|seen| seen.borrow().get(&id.into()).copied())
}

/// The colour `id` was last drawn in, `None` if it never was on this thread.
#[doc(hidden)]
pub fn colour(id: impl Into<ElementId>) -> Option<Hsla> {
    COLOURS.with(|seen| seen.borrow().get(&id.into()).copied())
}
