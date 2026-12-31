//! Approvals: who decides in Auto, and what it is told.

use gpui_kit::{AnyElement, Context, IntoElement, Window};

use super::groups;
use crate::glyphs;
use crate::sentences::say;
use crate::settings::SettingsPage;
use crate::settings::subject::{Line, Subject, place};

pub static SUBJECT: Subject<SettingsPage> = Subject::new(
    "approvals",
    groups::crew,
    glyphs::SHIELD,
    || say!("settings.subjects.approvals.title"),
    LINES,
)
.shown(|page, cx| !page.is_of_all(cx))
.draw(draw);

const LINES: &[Line<SettingsPage>] = &[
    Line::new("judge", || say!("settings.judge.switch"))
        .also(|| say!("settings.subjects.approvals.words.judge")),
    Line::new("judge", || say!("settings.judge.title")),
    Line::new("judge", || say!("settings.judge.model")),
    Line::new("judge-guidance", || {
        say!("settings.subjects.approvals.told")
    })
    .also(|| say!("settings.subjects.approvals.words.told")),
];

fn draw(
    page: &mut SettingsPage,
    _: &mut Window,
    cx: &mut Context<SettingsPage>,
) -> Vec<AnyElement> {
    page.scope_guidance(cx);
    vec![
        place("judge", page.judge_section(cx)).into_any_element(),
        place("judge-guidance", page.judge_guidance().clone()).into_any_element(),
    ]
}
