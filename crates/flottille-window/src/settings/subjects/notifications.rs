//! Notifications: what rings, with which sound, and when.
//!
//! It is not drawn yet (#2700): its lines are the names its settings have today.

use gpui_design_system::Icon;

use super::groups;
use crate::sentences::say;
use crate::settings::SettingsPage;
use crate::settings::subject::{Line, Subject};

pub static SUBJECT: Subject<SettingsPage> = Subject::new(
    "notifications",
    groups::top,
    Icon::Bell,
    || say!("settings.subjects.notifications.title"),
    LINES,
);

const LINES: &[Line<SettingsPage>] = &[
    Line::new("notifications-dnd", || {
        say!("settings.notifications.dnd.title")
    })
    .also(|| say!("settings.subjects.notifications.words.dnd")),
    Line::new("notifications-kinds", || {
        say!("settings.notifications.kinds.title")
    }),
    Line::new("notifications-sound", || {
        say!("settings.notifications.sound.title")
    }),
    Line::new("notifications-sound", || {
        say!("settings.notifications.sound.default")
    }),
    Line::new("notifications-sound", || {
        say!("settings.notifications.sound.volume")
    }),
    Line::new("notifications-quiet", || {
        say!("settings.notifications.quiet.title")
    })
    .also(|| say!("settings.subjects.notifications.words.quiet")),
    Line::new("notifications-phone", || {
        say!("settings.subjects.notifications.phone")
    }),
];
