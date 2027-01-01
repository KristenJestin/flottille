//! Bots: what every bot is told, and how one starts. The text is a [`RulesEditor`]'s and the models
//! [`NewBotStarts`]'s, views of their own.
//!
//! [`RulesEditor`]: crate::rules::RulesEditor
//! [`NewBotStarts`]: crate::bots::NewBotStarts

use gpui_kit::IntoElement;

use super::groups;
use crate::glyphs;
use crate::sentences::say;
use crate::settings::SettingsPage;
use crate::settings::subject::{Line, Subject, place};

pub static SUBJECT: Subject<SettingsPage> = Subject::new(
    "bots",
    groups::crew,
    glyphs::BOT,
    || say!("settings.subjects.bots.title"),
    LINES,
)
.shown(|page, cx| !page.is_of_all(cx))
.read(|page, cx| page.read_bots(cx))
.draw(|page, _, _| {
    vec![
        place("bot-rules", page.bot_rules().clone()).into_any_element(),
        place("bot-starts", page.starts().clone()).into_any_element(),
    ]
});

const LINES: &[Line<SettingsPage>] = &[
    Line::new("bot-rules", || say!("settings.subjects.bots.told.title"))
        .also(|| say!("settings.subjects.bots.words.told")),
    Line::new("bot-starts", || say!("settings.subjects.bots.starts.title"))
        .also(|| say!("settings.subjects.bots.words.starts")),
];
