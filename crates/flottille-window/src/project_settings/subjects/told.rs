//! What they are told: the project's rules, its shortcuts, what is read when needed, and how its
//! sessions are titled. The three first are views of their own, which draw themselves as cards here.

use gpui_design_system::Button;
use gpui_kit::{AnyElement, Context, IntoElement, Window, div};

use super::super::ProjectSettingsPage;
use super::groups;
use crate::glyphs;
use crate::sentences::say;
use crate::settings::Reveal;
use crate::settings::card::{SettingsCard, told};
use crate::settings::own::Own;
use crate::settings::subject::{Line, Subject, place};

pub static SUBJECT: Subject<ProjectSettingsPage> = Subject::new(
    "told",
    groups::sessions,
    glyphs::FILE,
    || say!("project_settings.told.title"),
    LINES,
)
.draw(draw);

const LINES: &[Line<ProjectSettingsPage>] = &[
    Line::new("rules", || say!("project_settings.told.rules"))
        .also(|| say!("project_settings.words.rules")),
    Line::new("rules", || say!("project_settings.told.alone"))
        .also(|| say!("project_settings.words.alone")),
    Line::new("commands", || say!("project_settings.told.commands"))
        .also(|| say!("project_settings.words.commands")),
    Line::new("skills", || say!("project_settings.told.skills"))
        .also(|| say!("project_settings.words.skills")),
    Line::new("titles", || say!("project_settings.told.titles"))
        .also(|| say!("project_settings.words.titles")),
];

fn draw(
    page: &mut ProjectSettingsPage,
    _: &mut Window,
    cx: &mut Context<ProjectSettingsPage>,
) -> Vec<AnyElement> {
    vec![
        place("rules", page.rules.clone()).into_any_element(),
        place("commands", page.commands.clone()).into_any_element(),
        place("skills", page.skills.clone()).into_any_element(),
        place("titles", titles(page, cx)).into_any_element(),
    ]
}

/// How its sessions are titled: as every project, until something is written here.
fn titles(page: &ProjectSettingsPage, cx: &mut Context<ProjectSettingsPage>) -> AnyElement {
    let rule = &page.title_rule;
    let saved = rule.read(cx).saved().map(str::to_owned);
    let text = saved.clone().unwrap_or_default();
    let own = !text.trim().is_empty();
    let everywhere = page.people.providers.new_session_title_rule.clone();
    let everywhere = everywhere.filter(|rule| !rule.trim().is_empty());
    let everywhere =
        everywhere.unwrap_or_else(|| say!("project_settings.told.titles_none").to_owned());
    let (opens, follows) = (rule.downgrade(), rule.downgrade());
    let edit = Button::secondary("project-titles-edit", say!("common.edit"))
        .disabled(saved.is_none() || rule.read(cx).is_saving(cx))
        .on_click(move |_, window, cx| {
            opens.update(cx, |rule, cx| rule.edit(window, cx)).ok();
        });
    let line = Own::new(
        "project-titles",
        say!("project_settings.told.titles_rule"),
        own,
        everywhere.clone(),
    )
    .base(&page.shell, Reveal::Line("sessions", "title-rule"))
    .on_follow(move |_, cx| {
        follows.update(cx, |rule, cx| rule.clear(cx)).ok();
    })
    .line(div(), cx);
    let shown = match own {
        true => text,
        false => everywhere,
    };
    let text = told(
        "project-titles",
        None,
        &shown,
        say!("settings.subjects.no_text"),
        false,
        edit,
        cx,
    );
    SettingsCard::new("project-titles")
        .title(say!("project_settings.told.titles"))
        .sentence(say!("project_settings.told.titles_line"))
        .line(line)
        .line(text)
        .into_any_element()
}
