//! Memory: what is kept from one session to the next. Its lines are a view of their own
//! ([`crate::memory::MemorySettings`], drawn by `memory/settings/page.rs`), which says their places.

use gpui_kit::{Context, IntoElement};

use super::groups;
use crate::glyphs;
use crate::sentences::say;
use crate::settings::SettingsPage;
use crate::settings::subject::{Line, Subject};

pub static SUBJECT: Subject<SettingsPage> = Subject::new(
    "memory",
    groups::uses,
    glyphs::BOOK,
    || say!("settings.subjects.memory.title"),
    LINES,
)
.shown(|page, cx| !page.is_of_all(cx))
.off(|page, cx| !page.memory().read(cx).on())
.read(|page, cx| {
    page.memory()
        .clone()
        .update(cx, |memory, cx| memory.ensure(cx));
})
.draw(|page, _, _| vec![page.memory().clone().into_any_element()]);

const LINES: &[Line<SettingsPage>] = &[
    Line::new("memory-on", || say!("settings.subjects.memory.switch"))
        .also(|| say!("settings.subjects.memory.words.switch")),
    Line::new("memory-given", || say!("settings.subjects.memory.given"))
        .also(|| say!("settings.subjects.memory.words.given")),
    Line::new("memory-keep", || say!("settings.subjects.memory.kept"))
        .also(|| say!("settings.subjects.memory.words.kept")),
    Line::new("memory-writer", || say!("settings.subjects.memory.writer"))
        .also(|| say!("settings.subjects.memory.words.writer")),
    Line::new("memory-limits", || {
        say!("settings.subjects.memory.in_session")
    })
    .also(|| say!("settings.subjects.memory.words.limits"))
    .unfold(unfold_limits),
    Line::new("memory-limits", || {
        say!("settings.subjects.memory.in_project")
    })
    .also(|| say!("settings.subjects.memory.words.limits"))
    .unfold(unfold_limits),
    Line::new("memory-limits", || say!("settings.subjects.memory.yours"))
        .also(|| say!("settings.subjects.memory.words.limits"))
        .unfold(unfold_limits),
    Line::new("memory-types", || say!("settings.subjects.memory.types"))
        .also(|| say!("settings.subjects.memory.words.types"))
        .unfold(|page, cx| {
            let memory = page.memory().clone();
            memory.update(cx, |memory, cx| memory.open_kinds(cx));
        }),
];

fn unfold_limits(page: &mut SettingsPage, cx: &mut Context<SettingsPage>) {
    let memory = page.memory().clone();
    memory.update(cx, |memory, cx| memory.open_limits(cx));
}
