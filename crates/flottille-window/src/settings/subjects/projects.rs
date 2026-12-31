//! Projects: each project, whose own settings are the same page.
//!
//! It is not drawn yet (#2709): its lines are the names its settings have today.

use gpui_design_system::Icon;

use super::groups;
use crate::sentences::say;
use crate::settings::SettingsPage;
use crate::settings::subject::Subject;

pub static SUBJECT: Subject<SettingsPage> = Subject::new(
    "projects",
    groups::top,
    Icon::Folder,
    || say!("settings.subjects.projects.title"),
    &[],
);
