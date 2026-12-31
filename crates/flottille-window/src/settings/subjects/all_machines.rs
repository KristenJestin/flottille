//! All machines: what every machine shares, while the choice of the machine is on it
//! (`docs/remote.md`, "Settings for all machines"). It is the one subject then.

use super::groups;
use crate::glyphs;
use crate::sentences::say;
use crate::settings::SettingsPage;
use crate::settings::subject::Subject;

pub static SUBJECT: Subject<SettingsPage> = Subject::new(
    "all-machines",
    groups::top,
    glyphs::MACHINES,
    || say!("settings.subjects.all_machines.title"),
    &[],
)
.shown(|page: &SettingsPage, cx| page.is_of_all(cx))
.draw(|page, window, cx| {
    page.place_about(true, window, cx);
    page.blocks_of_all(window, cx)
        .into_iter()
        .map(|(_, block)| block)
        .collect()
});
