//! Repositories: what a session starts from in each, where it is pushed, and what it waits for from
//! the others; then those its folder holds besides. What is chosen acts at once.
//!
//! What moves: a card unfolds as its repository comes, folds away as it goes and slides; what its
//! forge's program lacks unfolds under its line.

use flottille_core::project::{RepositorySet, cycle_sentence};
use gpui_design_system::{
    Button, EmptyLine, Icon, Item, Select, SelectOption, Skeleton, Toast, awaiting, presence,
    space, toast,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, IntoElement, ParentElement, SharedString, Styled, Window, div,
};
use serde_json::json;

use super::super::{
    Dialog, ForgeKind, ProjectSettingsPage, RepositoryForm, RepositoryRow, Saving, Typed,
    base_rule, forge_said,
};
use super::groups;
use crate::commands::problem_line;
use crate::design::{HEADER, WIDE_SELECT};
use crate::opening::For;
use crate::programs::{ProgramState, program_block};
use crate::project::repository_label;
use crate::repositories::RepositoryInfo;
use crate::sentences::say;
use crate::settings::card::{SettingsCard, part, setting};
use crate::settings::subject::{Line, Subject, place};

pub static SUBJECT: Subject<ProjectSettingsPage> = Subject::new(
    "repositories",
    groups::made_of,
    Icon::Folder,
    || say!("project_settings.repositories.title"),
    LINES,
)
.draw(draw);

const LINES: &[Line<ProjectSettingsPage>] = &[
    Line::new("repositories", || {
        say!("project_settings.repositories.title")
    })
    .also(|| say!("project_settings.words.repositories")),
    Line::new("repositories", || {
        say!("project_settings.repositories.starts")
    })
    .also(|| say!("project_settings.words.starts")),
    Line::new("repositories", || {
        say!("project_settings.repositories.pushed")
    })
    .also(|| say!("project_settings.words.forge")),
    Line::new("repositories", || {
        say!("project_settings.repositories.after")
    })
    .also(|| say!("project_settings.words.after")),
    Line::new("repositories", || {
        say!("project_settings.repositories.remote")
    })
    .unfold(|page, cx| page.open_more("repositories", cx)),
    Line::new("repositories", || {
        say!("project_settings.repositories.taken")
    })
    .unfold(|page, cx| page.open_more("repositories", cx)),
];

fn draw(
    page: &mut ProjectSettingsPage,
    window: &mut Window,
    cx: &mut Context<ProjectSettingsPage>,
) -> Vec<AnyElement> {
    page.sync_repositories(cx);
    let read = page.repositories.read(cx).repositories().cloned();
    let none = (read.as_ref()).is_some_and(|read| read.listed.is_empty() && read.new.is_empty());
    let problem = page.repositories.read(cx).problem();
    let problem = problem.map(|why| SharedString::from(why.to_owned()));
    let pending = page.repository_rows.is_empty() && !none && problem.is_none();
    let drawn: Vec<_> = (page.repository_rows.rows())
        .map(|row| (row.key.to_owned(), row.placement, row.value.clone()))
        .collect();
    let mut known = div().flex().flex_col();
    let mut found = div().flex().flex_col();
    let (mut before, mut left) = (0, 0);
    for (key, placement, row) in drawn {
        let id = part("repository-item", &key);
        match row {
            RepositoryRow::Known(info) => {
                let card = div()
                    .when(before > 0, |d| d.pt(space::XXL))
                    .child(card(page, &info, cx));
                known = known.child(Item::new(id, placement, card));
                before += 1;
            }
            RepositoryRow::Found(path) => {
                let row = offered(page, &path, cx);
                found = found.child(Item::new(id, placement, row));
                left += usize::from(!placement.is_gone());
            }
        }
    }
    let found = SettingsCard::new("repositories-found")
        .title(say!("project_settings.repositories.found"))
        .sentence(say!("project_settings.repositories.found_line"))
        .line(found);
    let all = div()
        .flex()
        .flex_col()
        .child(known)
        .child(presence(
            "no-repositories-block",
            none,
            EmptyLine::new(
                "no-repositories",
                Icon::Folder,
                say!("project_settings.repositories.none"),
            ),
        ))
        .child(problem_line("repositories-problem", problem, space::MD, cx))
        .child(presence("repositories-found-block", left > 0, found).space(space::XXL));
    let all = awaiting(
        "repositories-waiting",
        pending,
        Skeleton::new("repositories-skeleton").h(HEADER),
        all,
    );
    let mut blocks = vec![place("repositories", all).into_any_element()];
    blocks.extend(more(page, window, cx));
    blocks
}

fn card(
    page: &mut ProjectSettingsPage,
    info: &RepositoryInfo,
    cx: &mut Context<ProjectSettingsPage>,
) -> AnyElement {
    let path = info.path.clone();
    let label = repository_label(&page.name, &path);
    let form = page.forms.iter().find(|form| form.path == path).cloned();
    let several = page.forms.len() > 1;
    let at = match (info.found, path.as_str()) {
        (false, _) => say!("project_settings.repositories.not_there").to_owned(),
        (true, ".") => say!("project_settings.repositories.itself").to_owned(),
        (true, path) => format!("{path}/"),
    };
    let mut card = SettingsCard::new(format!("repository-{path}"))
        .title(label.clone())
        .sentence(at);
    if several {
        let (repositories, out) = (page.repositories.downgrade(), path.clone());
        card = card.trailing(
            Button::icon(
                part("remove-repository", &path),
                Icon::Trash,
                say!("project_settings.repositories.take_out"),
            )
            .on_click(move |_, _, cx| {
                repositories
                    .update(cx, |section, cx| section.remove(&out, cx))
                    .ok();
            }),
        );
    }
    let Some(form) = form else {
        return card.into_any_element();
    };
    card = card
        .line(setting(
            &format!("repository-base-{path}"),
            say!("project_settings.repositories.starts"),
            Some(say!("project_settings.repositories.starts_line").into()),
            base(&form, info, cx),
            cx,
        ))
        .line(pushed(page, &form, cx));
    if several {
        card = card.line(setting(
            &format!("repository-after-{path}"),
            say!("project_settings.repositories.after"),
            Some(say!("project_settings.repositories.after_line").into()),
            after(page, &form, cx),
            cx,
        ));
    }
    card.into_any_element()
}

/// The branch a session starts from: one the repository has, or several in an order, in their
/// dialog.
fn base(
    form: &RepositoryForm,
    info: &RepositoryInfo,
    cx: &mut Context<ProjectSettingsPage>,
) -> Select {
    let alone = |branch: &String| form.base.len() == 1 && form.base[0] == *branch;
    let branches: Vec<String> = info
        .branches
        .iter()
        .filter(|branch| !alone(branch))
        .cloned()
        .collect();
    let now = match form.base.as_slice() {
        [] => say!("project_settings.repositories.no_base").to_owned(),
        base => base_rule(base),
    };
    let options = std::iter::once(SelectOption::new("now", now))
        .chain(branches.iter().map(|branch| {
            SelectOption::new(
                format!("branch-{branch}"),
                SharedString::from(branch.clone()),
            )
        }))
        .chain([SelectOption::new(
            "several",
            say!("project_settings.repositories.several"),
        )]);
    let (this, path) = (cx.entity().downgrade(), form.path.clone());
    Select::new(
        part("repository-base-choice", &form.path),
        options.collect::<Vec<_>>(),
        0,
    )
    .width(WIDE_SELECT)
    .on_choose(move |at, window, cx| {
        this.update(cx, |this, cx| match branches.get(at - 1) {
            Some(branch) => this.save_base(&path, branch.clone(), cx),
            None => this.open_repository(&path, window, cx),
        })
        .ok();
    })
}

/// Where it is pushed: its forge, or the one its remote proposes, and what the forge's program
/// lacks.
fn pushed(
    page: &ProjectSettingsPage,
    form: &RepositoryForm,
    cx: &mut Context<ProjectSettingsPage>,
) -> AnyElement {
    let path = form.path.clone();
    let said = match (&form.declared, &form.proposal) {
        (Some(forge), _) => match &form.disagrees {
            Some(why) => format!("{} · {why}", forge_said(forge)),
            None => forge_said(forge),
        },
        (None, Some(proposal)) => {
            say!(
                "project_settings.repositories.proposed",
                forge = forge_said(proposal)
            )
        }
        (None, None) => say!("project_settings.repositories.nowhere").to_owned(),
    };
    let used = path.clone();
    let take = form.proposed().then(|| {
        Button::secondary(
            part("repository-use", &path),
            say!("project_settings.repositories.use"),
        )
        .on_click(cx.listener(move |this, _, _, cx| this.use_proposal(&used, cx)))
    });
    let opened = path.clone();
    let waits = page.is_saving(&Dialog::Repository(path.clone()), cx);
    let change = Button::secondary(part("edit-repository", &path), say!("common.change"))
        .disabled(waits)
        .on_click(
            cx.listener(move |this, _, window, cx| this.open_repository(&opened, window, cx)),
        );
    let buttons = div()
        .flex()
        .items_center()
        .gap(space::SM)
        .children(take)
        .child(change);
    let programs = page.programs.read(cx);
    // A read that never succeeded is said where its program is needed.
    let state = programs.repository(&path).cloned().or_else(|| {
        let program = ForgeKind::of(form.declared.as_ref()?).program()?;
        (programs.is_unread()).then(|| ProgramState::unread(program))
    });
    let block = program_block(
        &format!("repository-program-{path}"),
        state.as_ref(),
        &page.shell,
        &page.programs,
        cx,
    );
    div()
        .flex()
        .flex_col()
        .child(setting(
            &format!("repository-forge-{path}"),
            say!("project_settings.repositories.pushed"),
            Some(said.into()),
            buttons,
            cx,
        ))
        .child(block)
        .into_any_element()
}

/// The repositories this one waits for: they are prepared and merged first.
fn after(
    page: &ProjectSettingsPage,
    form: &RepositoryForm,
    cx: &mut Context<ProjectSettingsPage>,
) -> Select {
    let others: Vec<String> = (page.forms.iter())
        .filter(|other| other.path != form.path)
        .map(|other| other.path.clone())
        .collect();
    let options = others
        .iter()
        .map(|path| SelectOption::new(path.clone(), repository_label(&page.name, path)));
    let chosen = form
        .depends_on
        .iter()
        .filter_map(|path| others.iter().position(|other| other == path));
    let (this, path) = (cx.entity().downgrade(), form.path.clone());
    Select::several(
        part("repository-after-choice", &form.path),
        say!("project_settings.repositories.after_nothing"),
        options.collect::<Vec<_>>(),
        chosen.collect::<Vec<_>>(),
    )
    .fit()
    .on_change(move |chosen, _, cx| {
        let after = chosen.into_iter().filter_map(|at| others.get(at).cloned());
        let after: Vec<String> = after.collect();
        this.update(cx, |this, cx| this.save_after(&path, after, cx))
            .ok();
    })
}

fn offered(
    page: &ProjectSettingsPage,
    path: &str,
    cx: &mut Context<ProjectSettingsPage>,
) -> AnyElement {
    let section = page.repositories.read(cx);
    let (adding, busy) = (section.is_adding(path), section.is_busy());
    let (repositories, added) = (page.repositories.downgrade(), path.to_owned());
    let add = Button::secondary(
        part("add-repository", path),
        match adding {
            true => say!("project_settings.repositories.adding"),
            false => say!("project_settings.add"),
        },
    )
    .leading(Icon::Plus)
    .disabled(busy)
    .on_click(move |_, _, cx| {
        repositories
            .update(cx, |section, cx| section.add(&added, cx))
            .ok();
    });
    setting(
        &format!("found-repository-{path}"),
        repository_label(&page.name, path),
        Some(format!("{path}/").into()),
        add,
        cx,
    )
    .into_any_element()
}

/// Under "More": the repositories a workspace takes, and the git remote each is pushed to.
fn more(
    page: &ProjectSettingsPage,
    window: &mut Window,
    cx: &mut Context<ProjectSettingsPage>,
) -> Option<AnyElement> {
    let rare = page.rare.as_ref()?;
    let mut body = div().flex().flex_col();
    if page.forms.len() > 1 {
        let paths: Vec<String> = page.forms.iter().map(|form| form.path.clone()).collect();
        let options = paths
            .iter()
            .map(|path| SelectOption::new(path.clone(), repository_label(&page.name, path)));
        let chosen: Vec<usize> = match &rare.repositories {
            RepositorySet::All => Vec::new(),
            RepositorySet::Only(some) => some
                .iter()
                .filter_map(|path| paths.iter().position(|known| known == path))
                .collect(),
        };
        let this = cx.entity().downgrade();
        let taken = paths.clone();
        let select = Select::several(
            "project-taken",
            say!("project_settings.repositories.all_of_them"),
            options.collect::<Vec<_>>(),
            chosen,
        )
        .fit()
        .on_change(move |chosen, _, cx| {
            let some: Vec<&String> = chosen.iter().filter_map(|at| taken.get(*at)).collect();
            let value = match some.is_empty() {
                true => json!("all"),
                false => json!(some),
            };
            this.update(cx, |this, cx| {
                this.choose_key("default_repositories", value, cx)
            })
            .ok();
        });
        body = body.child(setting(
            "project-taken",
            say!("project_settings.repositories.taken"),
            Some(say!("project_settings.repositories.taken_line").into()),
            select,
            cx,
        ));
    }
    for form in &page.forms {
        let what = Typed::Remote(form.path.clone());
        let change = Button::secondary(
            part("repository-remote-change", &form.path),
            say!("common.change"),
        )
        .on_click(cx.listener(move |this, _, window, cx| this.type_rare(what.clone(), window, cx)));
        let name = say!(
            "project_settings.repositories.remote_of",
            repository = repository_label(&page.name, &form.path)
        );
        body = body.child(setting(
            &format!("repository-remote-{}", form.path),
            name,
            Some(form.remote.clone().into()),
            change,
            cx,
        ));
    }
    let fold = page.more("repositories", body, window, cx);
    Some(
        SettingsCard::new("project-repositories-rare")
            .line(fold)
            .into_any_element(),
    )
}

impl ProjectSettingsPage {
    /// A session starts from `branch` alone, in the repository at `path`.
    fn save_base(&mut self, path: &str, branch: String, cx: &mut Context<Self>) {
        let asked = For::no_form(Saving::Forge {
            path: path.to_owned(),
        });
        self.save_repository(path, json!({"base": [branch]}), asked, cx);
    }

    /// The repositories the one at `path` waits for. Two that wait for each other are refused here,
    /// in a sentence: the daemon's is in the words of the file.
    fn save_after(&mut self, path: &str, after: Vec<String>, cx: &mut Context<Self>) {
        let graph: Vec<(String, Vec<String>)> = (self.forms.iter())
            .map(|form| match form.path == path {
                true => (path.to_owned(), after.clone()),
                false => (form.path.clone(), form.depends_on.clone()),
            })
            .collect();
        let saving = Saving::Forge {
            path: path.to_owned(),
        };
        if let Some(why) = cycle_sentence(&graph, path) {
            toast(Toast::failure(saving.refused(&self.name)).detail(why), cx);
            return cx.notify();
        }
        let asked = For::no_form(saving);
        self.save_repository(path, json!({"depends_on": after}), asked, cx);
    }
}
