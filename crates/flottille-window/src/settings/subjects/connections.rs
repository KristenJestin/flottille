//! Connections: other services, and the web.
//!
//! It is not drawn yet (#2704): its lines are the names its settings have today.

use super::groups;
use crate::glyphs;
use crate::sentences::say;
use crate::settings::SettingsPage;
use crate::settings::subject::{Line, Subject};

pub static SUBJECT: Subject<SettingsPage> = Subject::new(
    "connections",
    groups::uses,
    glyphs::PLUG,
    || say!("settings.subjects.connections.title"),
    LINES,
);

const LINES: &[Line<SettingsPage>] = &[
    Line::new("connections", || {
        say!("settings.subjects.connections.servers")
    })
    .also(|| say!("settings.subjects.connections.words.servers")),
    Line::new("web", || say!("settings.web.title"))
        .also(|| say!("settings.subjects.connections.words.web")),
    Line::new("web", || say!("settings.web.key_label")),
];
