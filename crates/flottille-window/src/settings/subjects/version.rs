//! Version: updates, and what to do when something is wrong.
//!
//! It is not drawn yet (#2708): its lines are the names its settings have today.

use gpui_design_system::Icon;

use super::groups;
use crate::sentences::say;
use crate::settings::SettingsPage;
use crate::settings::subject::{Line, Subject};

pub static SUBJECT: Subject<SettingsPage> = Subject::new(
    "version",
    groups::flottille,
    Icon::Clock,
    || say!("settings.subjects.version.title"),
    LINES,
);

const LINES: &[Line<SettingsPage>] = &[
    Line::new("version", || say!("settings.subjects.version.channel"))
        .also(|| say!("settings.subjects.version.words.channel")),
    Line::new("version", || say!("settings.subjects.version.updates")),
    Line::new("check", || say!("settings.check.title"))
        .also(|| say!("settings.subjects.version.words.check")),
    Line::new("developer", || say!("settings.developer.title")),
    Line::new("developer", || say!("settings.developer.switch")),
    Line::new("developer", || say!("settings.developer.timings"))
        .also(|| say!("settings.subjects.version.words.timings")),
    Line::new("developer", || say!("settings.findings.export"))
        .also(|| say!("settings.subjects.version.words.export")),
];
