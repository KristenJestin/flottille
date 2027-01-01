//! Their pull requests: what is checked before one opens, what it says, and what becomes of its
//! branch.
//!
//! What moves: the lines of the reviews come with what the daemon says of them, a repository's branch
//! moves with its switch.

use gpui_design_system::{Button, Skeleton, Switch, awaiting};
use gpui_kit::{
    AnyElement, Context, IntoElement, ParentElement, SharedString, Styled, Window, div,
};

use super::super::{ProjectSettingsPage, Typed};
use super::groups;
use crate::design::HEADER;
use crate::extensions::review;
use crate::glyphs;
use crate::project::repository_label;
use crate::sentences::say;
use crate::settings::card::{SettingsCard, part, setting, setting_text};
use crate::settings::subject::{Line, Subject, place};

pub static SUBJECT: Subject<ProjectSettingsPage> = Subject::new(
    "ends",
    groups::sessions,
    glyphs::PULL_REQUEST,
    || say!("project_settings.ends.title"),
    LINES,
)
.draw(draw);

const LINES: &[Line<ProjectSettingsPage>] = &[
    Line::new("reviewed", || say!("project_settings.ends.reviewed"))
        .also(|| say!("project_settings.words.reviewed")),
    Line::new("reviewed", || say!("project_settings.ends.checks"))
        .also(|| say!("project_settings.words.checks"))
        .unfold(|page, cx| page.open_more("ends", cx)),
    Line::new("commit-checks", || say!("project_settings.ends.commits"))
        .also(|| say!("project_settings.words.commits")),
    Line::new("message-checks", || say!("project_settings.ends.words"))
        .also(|| say!("project_settings.words.messages")),
    Line::new("opens", || say!("project_settings.ends.reviewers"))
        .also(|| say!("project_settings.words.reviewers")),
    Line::new("opens", || say!("project_settings.ends.template"))
        .also(|| say!("project_settings.words.template")),
    Line::new("opens", || say!("project_settings.ends.pull_title")),
    Line::new("merged", || say!("project_settings.ends.merged"))
        .also(|| say!("project_settings.words.merged")),
];

fn draw(
    page: &mut ProjectSettingsPage,
    window: &mut Window,
    cx: &mut Context<ProjectSettingsPage>,
) -> Vec<AnyElement> {
    vec![
        place("reviewed", reviewed(page, window, cx)).into_any_element(),
        place("commit-checks", page.commit_checks.clone()).into_any_element(),
        place("message-checks", page.message_checks.clone()).into_any_element(),
        place("opens", opens(page, cx)).into_any_element(),
        place("merged", merged(page, cx)).into_any_element(),
    ]
}

/// Once a session is done: what a review looks at.
fn reviewed(
    page: &ProjectSettingsPage,
    window: &mut Window,
    cx: &mut Context<ProjectSettingsPage>,
) -> AnyElement {
    let registry = page
        .shell
        .upgrade()
        .map(|shell| shell.read(cx).extensions().clone());
    let lines = registry
        .as_ref()
        .and_then(|registry| review::project::lines(registry, &page.name, &page.shell, cx));
    let known = lines.is_some();
    let mut card = SettingsCard::new("project-reviews").title(say!("project_settings.ends.done"));
    if let Some(lines) = lines {
        for line in lines.first {
            card = card.line(line);
        }
        let more = div().flex().flex_col().children(lines.more);
        card = card.line(page.more("ends", more, window, cx));
    }
    awaiting(
        "project-reviews-waiting",
        !known,
        Skeleton::new("project-reviews-skeleton").h(HEADER),
        card,
    )
    .into_any_element()
}

/// When it opens: who is asked to look, what it says when its session wrote nothing.
fn opens(page: &ProjectSettingsPage, cx: &mut Context<ProjectSettingsPage>) -> AnyElement {
    let template = page.pull_request_template.read(cx);
    let saved = template.saved().map(str::to_owned);
    let edits = page.pull_request_template.downgrade();
    let edit = Button::secondary("project-template-edit", say!("common.edit"))
        .disabled(saved.is_none() || template.is_saving(cx))
        .on_click(move |_, window, cx| {
            edits
                .update(cx, |template, cx| template.edit(window, cx))
                .ok();
        });
    let mut card = SettingsCard::new("project-opens").title(say!("project_settings.ends.opens"));
    if let Some(rare) = &page.rare {
        let reviewers = match rare.reviewers.is_empty() {
            true => say!("project_settings.ends.nobody").to_owned(),
            false => rare.reviewers.join(", "),
        };
        let title = match rare.title.trim() {
            "" => say!("project_settings.ends.any_title").to_owned(),
            title => title.to_owned(),
        };
        card = card
            .line(setting(
                "project-reviewers",
                say!("project_settings.ends.reviewers"),
                Some(reviewers.into()),
                Button::secondary("project-reviewers-edit", say!("common.change")).on_click(
                    cx.listener(|this, _, window, cx| this.type_rare(Typed::Reviewers, window, cx)),
                ),
                cx,
            ))
            .line(setting(
                "project-pull-title",
                say!("project_settings.ends.pull_title"),
                Some(title.into()),
                Button::secondary("project-pull-title-edit", say!("common.change")).on_click(
                    cx.listener(|this, _, window, cx| this.type_rare(Typed::PullTitle, window, cx)),
                ),
                cx,
            ));
    }
    card.line(setting_text(
        "project-template",
        say!("project_settings.ends.template"),
        &saved.unwrap_or_default(),
        say!("settings.subjects.no_text"),
        false,
        edit,
        cx,
    ))
    .into_any_element()
}

/// Once it is merged: its branch on the forge goes, in the repositories where it is asked.
fn merged(page: &ProjectSettingsPage, cx: &mut Context<ProjectSettingsPage>) -> AnyElement {
    let several = page.forms.len() > 1;
    let mut card = SettingsCard::new("project-merged").title(say!("project_settings.ends.merged"));
    for form in &page.forms {
        let (path, on) = (form.path.clone(), form.delete_branch_on_merge);
        let name = match several {
            true => say!(
                "project_settings.ends.delete_in",
                repository = repository_label(&page.name, &path)
            ),
            false => say!("project_settings.ends.delete").to_owned(),
        };
        let this = cx.entity().downgrade();
        let id = format!("delete-branch-{path}");
        let switch = Switch::new(part("delete-branch-on-merge", &path), on, name.clone())
            .unlabelled()
            .on_click(move |_, _, cx| {
                this.update(cx, |this, cx| this.delete_branches(&path, !on, cx))
                    .ok();
            });
        card = card.line(setting(
            &id,
            SharedString::from(name),
            Some(say!("project_settings.ends.delete_line").into()),
            switch,
            cx,
        ));
    }
    card.into_any_element()
}
