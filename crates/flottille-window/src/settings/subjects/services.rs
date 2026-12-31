//! Local services: a database, an API, started once for all.
//!
//! It is not drawn yet (#2705): its lines are the names its settings have today.

use super::groups;
use crate::glyphs;
use crate::sentences::say;
use crate::settings::SettingsPage;
use crate::settings::subject::Subject;

pub static SUBJECT: Subject<SettingsPage> = Subject::new(
    "services",
    groups::uses,
    glyphs::SERVICE,
    || say!("settings.subjects.services.title"),
    &[],
);
