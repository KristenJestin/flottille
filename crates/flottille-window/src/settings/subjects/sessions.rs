//! Sessions: their rules, from their start to their end.
//!
//! It is not drawn yet (#2700): its lines are the names its settings have today.

use super::groups;
use crate::glyphs;
use crate::sentences::say;
use crate::settings::SettingsPage;
use crate::settings::subject::{Line, Subject};

pub static SUBJECT: Subject<SettingsPage> = Subject::new(
    "sessions",
    groups::crew,
    glyphs::SESSION,
    || say!("settings.subjects.sessions.title"),
    LINES,
);

const LINES: &[Line<SettingsPage>] = &[
    Line::new("new-sessions", || say!("settings.new_sessions.title")),
    Line::new("new-sessions", || say!("settings.new_sessions.start_on"))
        .also(|| say!("settings.subjects.sessions.words.start_on")),
    Line::new("new-sessions", || say!("settings.new_sessions.mode"))
        .also(|| say!("settings.subjects.sessions.words.mode")),
    Line::new("title-rule", || say!("settings.subjects.sessions.titles")),
    Line::new("rules", || say!("settings.subjects.sessions.rules"))
        .also(|| say!("settings.subjects.sessions.words.rules")),
    Line::new("sessions", || say!("settings.sessions.remind"))
        .also(|| say!("settings.subjects.sessions.words.remind")),
    Line::new("sessions", || say!("settings.sessions.end"))
        .also(|| say!("settings.subjects.sessions.words.end")),
    Line::new("sessions", || say!("settings.sessions.resume"))
        .also(|| say!("settings.subjects.sessions.words.resume")),
    Line::new("compaction", || say!("settings.compaction.title"))
        .also(|| say!("settings.subjects.sessions.words.compaction")),
    Line::new("compaction", || say!("settings.compaction.switch")),
    Line::new("compaction", || say!("settings.compaction.written_by")),
    Line::new("compaction", || say!("settings.compaction.automatic")),
    Line::new("compaction", || say!("settings.compaction.threshold")),
    Line::new("compaction", || say!("settings.compaction.maximum")),
    Line::new("compaction", || say!("settings.compaction.kept")),
    Line::new("compaction", || say!("settings.compaction.before_expiry")),
    Line::new("compaction", || say!("settings.compaction.after_expiry")),
    Line::new("tool-results", || say!("settings.tool_results.title"))
        .also(|| say!("settings.subjects.sessions.words.tool_results")),
    Line::new("tool-results", || say!("settings.tool_results.cut_above")),
    Line::new("tool-results", || say!("settings.tool_results.unchanged")),
    Line::new("tool-results", || say!("settings.tool_results.filters")),
    Line::new("tool-results", || say!("settings.tool_results.outline")),
    Line::new("workspaces", || {
        say!("settings.subjects.sessions.workspaces")
    })
    .also(|| say!("settings.subjects.sessions.words.workspaces")),
];
