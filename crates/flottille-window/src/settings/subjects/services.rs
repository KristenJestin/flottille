//! Local services: a database, an API, started once for all. The page of them is a view of its own
//! ([`crate::services::ServicesPage`], drawn here by `services/page.rs`), one for each machine.

use gpui_kit::IntoElement;

use super::groups;
use crate::glyphs;
use crate::sentences::say;
use crate::settings::SettingsPage;
use crate::settings::subject::{Line, Subject};

pub static SUBJECT: Subject<SettingsPage> = Subject::new(
    "services",
    groups::uses,
    glyphs::SERVICE,
    || say!("settings.subjects.services.title"),
    LINES,
)
.shown(|page, cx| !page.is_of_all(cx))
// The page opens on them again: they were left with it.
.read(|page, cx| {
    if page.subject == Some("services") {
        page.services
            .update(cx, |services, cx| services.enter_settings(cx));
    }
})
.draw(|page, _, _| vec![page.services().clone().into_any_element()]);

const LINES: &[Line<SettingsPage>] =
    &[
        Line::new("services", || say!("settings.subjects.services.title"))
            .also(|| say!("settings.subjects.services.words")),
    ];
