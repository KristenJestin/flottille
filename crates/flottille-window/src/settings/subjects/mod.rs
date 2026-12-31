//! The subjects of the settings, one file each. A subject says all of itself in its file: this list
//! holds nothing but their order, and the page needs no change for one that is written.

pub mod all_machines;
pub mod approvals;
pub mod bots;
pub mod connections;
pub mod general;
pub mod machines;
pub mod memory;
pub mod notifications;
pub mod programs;
pub mod projects;
pub mod reviews;
pub mod services;
pub mod sessions;
pub mod usage;
pub mod vault;
pub mod version;

use super::SettingsPage;
use super::subject::Subject;

/// Every subject, in the order of the page; one inside another follows it.
pub static SUBJECTS: [&Subject<SettingsPage>; 16] = [
    &all_machines::SUBJECT,
    &general::SUBJECT,
    &projects::SUBJECT,
    &notifications::SUBJECT,
    &bots::SUBJECT,
    &sessions::SUBJECT,
    &reviews::SUBJECT,
    &approvals::SUBJECT,
    &programs::SUBJECT,
    &connections::SUBJECT,
    &services::SUBJECT,
    &vault::SUBJECT,
    &memory::SUBJECT,
    &machines::SUBJECT,
    &usage::SUBJECT,
    &version::SUBJECT,
];

/// The headings of the list.
pub(super) mod groups {
    use crate::sentences::say;

    /// The first subjects, under no heading.
    pub fn top() -> &'static str {
        ""
    }

    pub fn crew() -> &'static str {
        say!("settings.page.groups.crew")
    }

    pub fn uses() -> &'static str {
        say!("settings.page.groups.uses")
    }

    pub fn flottille() -> &'static str {
        say!("settings.page.groups.flottille")
    }
}
