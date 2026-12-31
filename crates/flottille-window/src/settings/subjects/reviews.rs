//! Reviews: fresh eyes on each change.
//!
//! It is not drawn yet (#2700): its lines are the names its settings have today.

use super::groups;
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
.within("sessions");

const LINES: &[Line<SettingsPage>] =
    &[
        Line::new("review", || say!("settings.subjects.reviews.switch"))
            .also(|| say!("settings.subjects.reviews.words")),
    ];
