//! Vault: the keys and passwords agents may use.
//!
//! It is not drawn yet (#2705): its lines are the names its settings have today.

use super::groups;
use crate::glyphs;
use crate::sentences::say;
use crate::settings::SettingsPage;
use crate::settings::subject::{Line, Subject};

pub static SUBJECT: Subject<SettingsPage> = Subject::new(
    "vault",
    groups::uses,
    glyphs::LOCK,
    || say!("settings.subjects.vault.title"),
    LINES,
);

const LINES: &[Line<SettingsPage>] =
    &[Line::new("vault", || say!("settings.subjects.vault.title"))
        .also(|| say!("settings.subjects.vault.words"))];
