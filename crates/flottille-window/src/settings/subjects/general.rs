//! General: who the user is, the look of the window, what is hidden here. Its look and what it
//! hides are this computer's alone.
//!
//! It is not drawn yet (#2700): its lines are the names its settings have today.

use gpui_design_system::Icon;

use super::groups;
use crate::sentences::say;
use crate::settings::SettingsPage;
use crate::settings::subject::{Line, Subject};

pub static SUBJECT: Subject<SettingsPage> = Subject::new(
    "general",
    groups::top,
    Icon::Settings,
    || say!("settings.subjects.general.title"),
    LINES,
);

const LINES: &[Line<SettingsPage>] = &[
    Line::new("about", || say!("settings.subjects.general.about"))
        .also(|| say!("settings.subjects.general.words.about")),
    Line::new("about", || say!("settings.subjects.general.name")),
    Line::new("about", || say!("settings.subjects.general.pronouns"))
        .also(|| say!("settings.subjects.general.words.pronouns")),
    Line::new("about", || say!("settings.subjects.general.notes")),
    Line::new("appearance", || say!("settings.appearance.title"))
        .also(|| say!("settings.subjects.general.words.appearance")),
    Line::new("appearance", || say!("settings.appearance.colours"))
        .also(|| say!("settings.subjects.general.words.colours")),
    Line::new("appearance", || say!("settings.appearance.shade"))
        .also(|| say!("settings.subjects.general.words.shade")),
    Line::new("hidden", || say!("settings.hidden.title"))
        .also(|| say!("settings.subjects.general.words.hidden")),
];
