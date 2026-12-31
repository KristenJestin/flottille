//! Bots: what every bot is told, and how one starts.
//!
//! It is not drawn yet (#2700): its lines are the names its settings have today.

use super::groups;
use crate::glyphs;
use crate::sentences::say;
use crate::settings::SettingsPage;
use crate::settings::subject::Subject;

pub static SUBJECT: Subject<SettingsPage> = Subject::new(
    "bots",
    groups::crew,
    glyphs::BOT,
    || say!("settings.subjects.bots.title"),
    &[],
);
