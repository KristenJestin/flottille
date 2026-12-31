//! Machines: the user's computers and phone.
//!
//! It is not drawn yet (#2706): its lines are the names its settings have today.

use super::groups;
use crate::glyphs;
use crate::sentences::say;
use crate::settings::SettingsPage;
use crate::settings::subject::{Line, Subject};

pub static SUBJECT: Subject<SettingsPage> = Subject::new(
    "machines",
    groups::flottille,
    glyphs::MACHINES,
    || say!("settings.subjects.machines.title"),
    LINES,
);

const LINES: &[Line<SettingsPage>] = &[
    Line::new("remote", || say!("settings.subjects.machines.remote")),
    Line::new("hub", || say!("settings.subjects.machines.hub"))
        .also(|| say!("settings.subjects.machines.words.hub")),
    Line::new("devices", || say!("settings.subjects.machines.devices"))
        .also(|| say!("settings.subjects.machines.words.devices")),
    Line::new("travelled", || say!("settings.subjects.machines.travelled"))
        .also(|| say!("settings.subjects.machines.words.travelled")),
];
