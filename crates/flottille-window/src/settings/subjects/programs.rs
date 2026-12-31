//! Programs: Claude, Codex and the others, their accounts, and where the code is.
//!
//! It is not drawn yet (#2703): its lines are the names its settings have today.

use super::groups;
use crate::glyphs;
use crate::sentences::say;
use crate::settings::SettingsPage;
use crate::settings::subject::{Line, Subject};

pub static SUBJECT: Subject<SettingsPage> = Subject::new(
    "programs",
    groups::uses,
    glyphs::PROGRAM,
    || say!("settings.subjects.programs.title"),
    LINES,
);

const LINES: &[Line<SettingsPage>] = &[
    Line::new("providers", || say!("settings.providers.title"))
        .also(|| say!("settings.subjects.programs.words.providers")),
    Line::new("accounts", || say!("settings.subjects.programs.accounts"))
        .also(|| say!("settings.subjects.programs.words.accounts")),
    Line::new("forges", || say!("settings.subjects.programs.forges"))
        .also(|| say!("settings.subjects.programs.words.forges")),
];
