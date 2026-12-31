//! Usage: what the work costs.
//!
//! It is not drawn yet (#2707): its lines are the names its settings have today.

use super::groups;
use crate::glyphs;
use crate::sentences::say;
use crate::settings::SettingsPage;
use crate::settings::subject::{Line, Subject};

pub static SUBJECT: Subject<SettingsPage> = Subject::new(
    "usage",
    groups::flottille,
    glyphs::GAUGE,
    || say!("settings.subjects.usage.title"),
    LINES,
);

const LINES: &[Line<SettingsPage>] = &[
    Line::new("usage-summary", || say!("settings.subjects.usage.per_task"))
        .also(|| say!("settings.subjects.usage.words")),
    Line::new("usage-filled", || say!("settings.subjects.usage.filled")),
    Line::new("usage-weeks", || say!("settings.subjects.usage.weeks")),
    Line::new("usage-tasks", || say!("settings.subjects.usage.tasks")),
    Line::new("usage-calls", || say!("settings.subjects.usage.calls")),
];
