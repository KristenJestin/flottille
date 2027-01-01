//! Reviews: fresh eyes on each change. Its cards are `extensions/review/page.rs`'s, drawn from what
//! the daemon lists of it.

use super::groups;
use crate::extensions::review;
use crate::glyphs;
use crate::sentences::say;
use crate::settings::SettingsPage;
use crate::settings::subject::{Line, Subject};

pub static SUBJECT: Subject<SettingsPage> = Subject::new(
    "reviews",
    groups::crew,
    glyphs::SHOW,
    || say!("settings.subjects.reviews.title"),
    LINES,
)
.within("sessions")
.shown(|page, cx| !page.is_of_all(cx))
.off(|page, cx| page.reviews(cx) == Some(false))
.draw(|page, _, cx| match page.registry(cx) {
    Some(registry) => review::page::page(&registry, cx),
    None => Vec::new(),
});

const LINES: &[Line<SettingsPage>] = &[
    Line::new("review", || say!("settings.subjects.reviews.switch"))
        .also(|| say!("settings.subjects.reviews.words.switch")),
    Line::new("review-checks", || {
        say!("settings.subjects.reviews.checks.title")
    })
    .also(|| say!("settings.subjects.reviews.words.checks")),
    Line::new("review-told", || {
        say!("settings.subjects.reviews.told.title")
    })
    .also(|| say!("settings.subjects.reviews.words.told")),
];
