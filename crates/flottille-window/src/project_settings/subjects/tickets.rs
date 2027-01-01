//! Tickets: where the project's work is written. GitHub and nowhere act at once; Jira needs an
//! address, an account and a key, typed in its dialog.
//!
//! What moves: what the tickets need unfolds under the choice and folds away with it, and so does what
//! the program they are read with lacks.

use gpui_design_system::{
    Button, Segmented, Select, SelectOption, Skeleton, awaiting, palette, space,
};
use gpui_kit::{
    AnyElement, Context, InteractiveElement, IntoElement, ParentElement, SharedString, Styled,
    TestSupportExt as _, Window, div,
};

use super::super::{Dialog, ProjectSettingsPage, Saving, TrackerKind};
use super::groups;
use crate::a11y::Told as _;
use crate::design::{HEADER, Scale as _, WIDE_SELECT};
use crate::glyphs;
use crate::opening::For;
use crate::programs::{ProgramState, program_block};
use crate::project::repository_label;
use crate::sentences::say;
use crate::settings::card::{SettingsCard, line, setting};
use crate::settings::subject::{Line, Subject, place};
use flottille_core::declared::ProjectTracker;

pub static SUBJECT: Subject<ProjectSettingsPage> = Subject::new(
    "tickets",
    groups::made_of,
    glyphs::TICKET,
    || say!("project_settings.tickets.title"),
    LINES,
)
.draw(draw);

const LINES: &[Line<ProjectSettingsPage>] = &[
    Line::new("tickets", || say!("project_settings.tickets.are"))
        .also(|| say!("project_settings.words.tickets")),
    Line::new("tickets", || say!("project_settings.tickets.repository"))
        .also(|| say!("project_settings.words.tickets")),
    Line::new("tickets", || say!("project_settings.tickets.jira"))
        .also(|| say!("project_settings.words.jira")),
];

const KINDS: [TrackerKind; 3] = [TrackerKind::None, TrackerKind::Github, TrackerKind::Jira];

fn draw(
    page: &mut ProjectSettingsPage,
    _: &mut Window,
    cx: &mut Context<ProjectSettingsPage>,
) -> Vec<AnyElement> {
    let p = palette(cx);
    let kind = page.tracker();
    let paths = page.github_paths();
    let this = cx.entity().downgrade();
    let choice = Segmented::new(
        "tracker-choice",
        say!("project_settings.tickets.are"),
        [
            ("none", say!("project_settings.tickets.nowhere")),
            ("github", say!("project_settings.tickets.on_github")),
            ("jira", say!("project_settings.tickets.on_jira")),
        ],
        KINDS.iter().position(|known| *known == kind).unwrap_or(0),
    )
    .on_choose(move |at, window, cx| {
        this.update(cx, |this, cx| this.take_tickets(KINDS[at], window, cx))
            .ok();
    });
    let waits = page.is_saving(&Dialog::Tracker, cx);
    let change = Button::secondary("edit-tracker", say!("common.change"))
        .disabled(waits)
        .on_click(cx.listener(|this, _, window, cx| this.open_tracker(window, cx)));
    let jira = match &page.tracker {
        Some(ProjectTracker::Jira { site, projects, .. }) => setting(
            "tracker-jira",
            site.clone(),
            Some(
                say!(
                    "project_settings.tickets.projects",
                    projects = projects.join(", ")
                )
                .into(),
            ),
            change,
            cx,
        ),
        _ => div(),
    };
    let programs = page.programs.read(cx);
    let state = programs.tracker().cloned().or_else(|| {
        let program = kind.program()?;
        (programs.is_unread()).then(|| ProgramState::unread(program))
    });
    let block = program_block(
        "tracker-program",
        state.as_ref(),
        &page.shell,
        &page.programs,
        cx,
    );
    let no_github = line().child(
        div()
            .id("tracker-no-github")
            .reads(say!("project_settings.tickets.no_github"))
            .text_detail()
            .text_color(p.mute)
            .child(say!("project_settings.tickets.no_github"))
            .test_support(),
    );
    let card = SettingsCard::new("tracker")
        .sentence(say!("project_settings.tickets.line"))
        .line(
            div()
                .flex()
                .flex_col()
                .child(setting(
                    "tracker",
                    say!("project_settings.tickets.are"),
                    None,
                    choice,
                    cx,
                ))
                .child(div().pb(space::XS).child(block)),
        )
        .line_while(
            "tracker-github-block",
            kind == TrackerKind::Github,
            setting(
                "tracker-repository",
                say!("project_settings.tickets.repository"),
                Some(say!("project_settings.tickets.repository_line").into()),
                repository(page, &paths, cx),
                cx,
            ),
        )
        .line_while("tracker-jira-block", kind == TrackerKind::Jira, jira)
        .line_while(
            "tracker-no-github-block",
            paths.is_empty() && kind != TrackerKind::Github && page.loaded,
            no_github,
        );
    let card = awaiting(
        "tracker-waiting",
        !page.loaded && page.error.is_none(),
        Skeleton::new("tracker-skeleton").h(HEADER),
        card,
    );
    vec![place("tickets", card).into_any_element()]
}

/// The repository whose issues are the tickets, by its name on GitHub.
fn repository(
    page: &ProjectSettingsPage,
    paths: &[String],
    cx: &mut Context<ProjectSettingsPage>,
) -> Select {
    let now = match &page.tracker {
        Some(ProjectTracker::Github { repository }) => Some(repository.clone()),
        _ => None,
    };
    let mut paths = paths.to_vec();
    // One whose forge was taken away since is still what the file says.
    if let Some(now) = now.as_ref().filter(|now| !paths.contains(now)) {
        paths.push(now.clone());
    }
    let named = |path: &String| {
        let form = page.forms.iter().find(|form| &form.path == path);
        let forge = form.and_then(|form| form.declared.as_ref());
        forge.map_or_else(
            || repository_label(&page.name, path).to_string(),
            |forge| forge.repository().to_owned(),
        )
    };
    let options = paths
        .iter()
        .map(|path| SelectOption::new(path.clone(), SharedString::from(named(path))));
    let options: Vec<_> = options.collect();
    let chosen = paths.iter().position(|path| Some(path) == now.as_ref());
    let this = cx.entity().downgrade();
    Select::new(
        "tracker-repository-choice",
        options,
        chosen.unwrap_or_default(),
    )
    .width(WIDE_SELECT)
    .on_choose(move |at, _, cx| {
        let repository = paths[at].clone();
        this.update(cx, |this, cx| {
            this.save_tracker(Some(ProjectTracker::Github { repository }), cx)
        })
        .ok();
    })
}

impl ProjectSettingsPage {
    /// The tickets are on `kind` from now on: at once, or once its dialog is filled for Jira.
    pub fn take_tickets(&mut self, kind: TrackerKind, window: &mut Window, cx: &mut Context<Self>) {
        match kind {
            TrackerKind::None => self.save_tracker(None, cx),
            TrackerKind::Jira => {
                self.open_tracker(window, cx);
                self.choose_tracker(kind, cx);
            }
            TrackerKind::Github => match self.github_paths().into_iter().next() {
                Some(repository) => {
                    self.save_tracker(Some(ProjectTracker::Github { repository }), cx)
                }
                None => gpui_design_system::toast(
                    gpui_design_system::Toast::failure(Saving::Tracker.refused(&self.name))
                        .detail(say!("project_settings.tickets.no_github")),
                    cx,
                ),
            },
        }
    }

    fn save_tracker(&mut self, tracker: Option<ProjectTracker>, cx: &mut Context<Self>) {
        let keys = serde_json::json!({"tracker": tracker});
        self.save_keys(keys, For::no_form(Saving::Tracker), cx);
    }
}
