//! Vault: the keys and passwords agents may use. The section is a view of its own
//! ([`crate::vault::VaultSection`], drawn by `vault/page.rs`), which says its place.

use gpui_kit::IntoElement;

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
)
.shown(|page, cx| !page.is_of_all(cx))
.draw(|page, _, _| vec![page.vault().clone().into_any_element()]);

const LINES: &[Line<SettingsPage>] = &[
    Line::new("vault", || say!("settings.subjects.vault.title"))
        .also(|| say!("settings.subjects.vault.words")),
    Line::new("vault", || say!("settings.subjects.vault.add"))
        .also(|| say!("settings.subjects.vault.add_words")),
];
