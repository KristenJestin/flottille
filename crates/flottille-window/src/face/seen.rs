//! How far a face is along what has no other trace in the window (a change, a blink, a tilt, the
//! colour of its head), for the tests: GPUI exposes no path drawn on a canvas. A face notes it
//! when it draws; a test reads it, on its own thread. Only with `test-support`: the window a
//! user runs notes nothing.

use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::Arc;

use gpui_kit::{ElementId, Hsla};

/// The most ids noted on a thread: a test that draws more starts again from none, so the notes
/// never grow without bound.
const MOST: usize = 4096;

thread_local! {
    static SEEN: RefCell<HashMap<ElementId, f32>> = RefCell::new(HashMap::new());
    static COLOURS: RefCell<HashMap<ElementId, Hsla>> = RefCell::new(HashMap::new());
}

/// What a face was drawn as, for the tests.
pub(crate) struct Notes {
    pub progress: f64,
    pub blink: f64,
    pub tilt: f64,
    pub mouth: f64,
    pub head: f64,
    pub colour: Hsla,
    pub builds: u32,
    pub outlines: usize,
    pub shape: usize,
    pub shows: usize,
}

/// Notes what the face `id` was drawn as.
pub(crate) fn note_face(id: &ElementId, notes: &Notes) {
    note(id, notes.progress as f32);
    note(&part(id, "blink"), notes.blink as f32);
    note(&part(id, "tilt"), notes.tilt as f32);
    note(&part(id, "mouth"), notes.mouth as f32);
    note(&part(id, "head"), notes.head as f32);
    note_colour(&part(id, "head"), notes.colour);
    note(&part(id, "builds"), notes.builds as f32);
    note(&part(id, "outlines"), notes.outlines as f32);
    note(&part(id, "shape"), notes.shape as f32);
    note(&part(id, "shows"), notes.shows as f32);
}

thread_local! {
    static PICTURES: RefCell<HashMap<ElementId, (flottille_face::Look, u32, u32)>> =
        RefCell::new(HashMap::new());
}

/// Notes the look the still picture `id` was drawn with, and how many drawings it built.
pub(crate) fn note_picture(id: &ElementId, look: flottille_face::Look, builds: u32) {
    PICTURES.with(|seen| {
        let mut seen = seen.borrow_mut();
        let renders = seen.get(id).map_or(0, |(_, _, renders)| *renders);
        seen.insert(id.clone(), (look, builds, renders + 1));
    });
}

/// The look the still picture `id` was last drawn with, how many drawings it built and how many
/// times it was drawn; `None` if it never was on this thread.
#[doc(hidden)]
pub fn picture(id: impl Into<ElementId>) -> Option<(flottille_face::Look, u32, u32)> {
    PICTURES.with(|seen| seen.borrow().get(&id.into()).copied())
}

thread_local! {
    static FAMILIES: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
}

/// Notes that a family of the maker (`face_maker.rs`) was drawn.
pub(crate) fn note_family() {
    FAMILIES.set(FAMILIES.get() + 1);
}

/// How many times the families of the maker were drawn on this thread.
#[doc(hidden)]
pub fn families_drawn() -> u32 {
    FAMILIES.get()
}

/// How many times the still pictures of this thread were drawn.
#[doc(hidden)]
pub fn pictures_drawn() -> u32 {
    PICTURES.with(|seen| seen.borrow().values().map(|(_, _, n)| *n).sum())
}

/// The id of the part `name` of the face `id`: `<id>-<name>` when the id is a name.
fn part(id: &ElementId, name: &str) -> ElementId {
    match id {
        ElementId::Name(text) => ElementId::Name(format!("{text}-{name}").into()),
        other => ElementId::NamedChild(Arc::new(other.clone()), name.to_owned().into()),
    }
}

fn note(id: &ElementId, value: f32) {
    SEEN.with(|seen| {
        let mut seen = seen.borrow_mut();
        if seen.len() >= MOST && !seen.contains_key(id) {
            seen.clear();
        }
        seen.insert(id.clone(), value);
    });
}

pub(crate) fn note_colour(id: &ElementId, colour: Hsla) {
    COLOURS.with(|seen| {
        let mut seen = seen.borrow_mut();
        if seen.len() >= MOST && !seen.contains_key(id) {
            seen.clear();
        }
        seen.insert(id.clone(), colour);
    });
}

/// How many ids are noted on this thread.
#[doc(hidden)]
pub fn noted() -> usize {
    SEEN.with(|seen| seen.borrow().len())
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
