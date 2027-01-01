//! Each repository's commit checks, in the Instructions tab of the project's Settings
//! (`docs/projects.md`, "Commit checks"): one command line each, run before an agent's commit in
//! the repository (pre-commit) and on its message (commit-msg). The page says them and holds
//! Edit, which opens the repository's dialog (#1650): never a field typed on the page. What the
//! repository's hooks hold is proposed in the dialog under its fields, each line with Add, and
//! runs only once it is saved; the page says how many lines are proposed. The window writes and
//! reads nothing itself: the daemon reads the hooks (`project.commit_checks`) and saves
//! (`project.set_commit_checks`), and the page shows what it says next.

use std::cell::RefCell;
use std::collections::HashMap;

use gpui_design_system::{
    Button, Field, Icon, ListCard, ListRow, Listing, Modal, Section, Skeleton, Toast, awaiting,
    follow_theme, growing, icon, palette, presence, presence_of, space, toast,
};
use gpui_kit::base::input::{InputEvent, TextareaState};
use gpui_kit::{
    AnyElement, App, AppContext as _, ClickEvent, Context, ElementId, Entity, Focusable as _,
    InteractiveElement, IntoElement, ParentElement, Render, SharedString, Styled, Subscription,
    TestSupportExt as _, Window, div, px,
};
use serde_json::Value;

use crate::a11y::Told as _;
use crate::actions::Command;
use crate::commands::{perform_later, section_blocks, spaced, stack};
use crate::design::{Scale as _, radius};
use crate::opening::{For, Opened, Unread};
use crate::project::{only_at_root, repository_label};
use crate::project_settings::value_row;
use crate::sentences::{say, say_count};
use crate::settings::card::{SettingsCard, told};
use crate::settings::frame::as_page;

/// What the section says they are for.
pub const SENTENCE: &str = "Command lines run before an agent commits in a repository: before \
                            the commit, then on its message. One that fails refuses the commit, \
                            and the agent is told why. They are yours: the repository's own \
                            hooks never run, and what they hold is only proposed here.";

/// The two hooks a check stands for, as the daemon names them, with the key of their lines.
const HOOKS: [(&str, &str); 2] = [("pre-commit", "pre_commit"), ("commit-msg", "commit_msg")];

/// A line of the repository's hooks: proposed to be added, or left out with why.
#[derive(Clone, Debug, PartialEq)]
pub struct Proposal {
    pub hook: String,
    pub line: String,
    pub from: String,
    /// Why it cannot be a check (shell syntax); none for a line that can be added.
    pub why: Option<String>,
}

impl Proposal {
    fn key(&self) -> String {
        format!("{}\n{}\n{}", self.hook, self.from, self.line)
    }

    /// What its row's ids are made of, the same for as long as it is proposed.
    pub fn id(&self) -> String {
        use std::hash::{Hash, Hasher};
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        self.key().hash(&mut hasher);
        format!("{:016x}", hasher.finish())
    }
}

/// What says that a save of `repository`'s was refused, in a toast: no form is there to say it.
pub fn refused(project: &str, repository: &str) -> String {
    let label = repository_label(project, repository);
    format!("Commit checks of {label} were not saved")
}

/// One repository's checks: its two fields, what was saved, what its hooks propose.
pub struct RepositoryChecks {
    pub path: String,
    /// Made when its dialog opens (`edit`), since a text field needs a window: pre-commit, then
    /// commit-msg.
    fields: [Option<Entity<TextareaState>>; 2],
    /// The lines as the daemon last said them, by hook.
    saved: [Vec<String>; 2],
    proposals: Vec<Proposal>,
    /// What the dialog's list drew: brought up to date as it draws, the section read, never
    /// updated (#2019).
    rows: RefCell<Listing<Proposal>>,
    /// Why the last save was refused, under the fields until the text changes.
    problem: Option<SharedString>,
}

impl RepositoryChecks {
    fn of(read: &Value) -> RepositoryChecks {
        let lines = |key: &str| -> Vec<String> {
            read[key]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .map(str::to_owned)
                .collect()
        };
        let mut proposals: Vec<Proposal> = Vec::new();
        for (key, left) in [("proposed", false), ("left_out", true)] {
            for found in read[key].as_array().into_iter().flatten() {
                let text = |key: &str| found[key].as_str().unwrap_or_default().to_owned();
                proposals.push(Proposal {
                    hook: text("hook"),
                    line: text("line"),
                    from: text("from"),
                    why: left.then(|| text("why")),
                });
            }
        }
        RepositoryChecks {
            path: read["path"].as_str().unwrap_or_default().to_owned(),
            fields: [None, None],
            saved: [lines(HOOKS[0].1), lines(HOOKS[1].1)],
            proposals,
            rows: RefCell::default(),
            problem: None,
        }
    }

    /// The text in the field of the hook at `at`.
    pub fn typed(&self, at: usize, cx: &App) -> Option<String> {
        self.fields[at]
            .as_ref()
            .map(|field| field.read(cx).value().to_string())
    }

    /// The checks a field holds: one a line, blank lines left out.
    fn lines(&self, at: usize, cx: &App) -> Option<Vec<String>> {
        self.typed(at, cx).map(|typed| {
            typed
                .lines()
                .map(str::trim)
                .filter(|line| !line.is_empty())
                .map(str::to_owned)
                .collect()
        })
    }

    /// Whether a field differs from what the daemon last said.
    fn typing(&self, cx: &App) -> bool {
        (0..2).any(|at| {
            self.lines(at, cx)
                .is_some_and(|lines| lines != self.saved[at])
        })
    }

    pub fn saved(&self, at: usize) -> &[String] {
        &self.saved[at]
    }

    pub fn problem(&self) -> Option<&str> {
        self.problem.as_deref()
    }

    /// What its hooks propose, the lines left out included, as last read.
    pub fn proposals(&self) -> &[Proposal] {
        &self.proposals
    }

    /// What its hooks propose that the fields do not hold yet, and what they hold that cannot be
    /// a check.
    pub fn shown(&self, cx: &App) -> Vec<Proposal> {
        self.proposals
            .iter()
            .filter(|proposal| {
                proposal.why.is_some()
                    || !HOOKS.iter().enumerate().any(|(at, (hook, _))| {
                        *hook == proposal.hook
                            && self
                                .lines(at, cx)
                                .unwrap_or_else(|| self.saved[at].clone())
                                .contains(&proposal.line)
                    })
            })
            .cloned()
            .collect()
    }

    /// How many lines its hooks propose that are not saved yet: what the page says.
    fn proposed(&self) -> usize {
        self.proposals
            .iter()
            .filter(|proposal| {
                proposal.why.is_none()
                    && !HOOKS.iter().enumerate().any(|(at, (hook, _))| {
                        *hook == proposal.hook && self.saved[at].contains(&proposal.line)
                    })
            })
            .count()
    }
}

pub struct CommitChecks {
    shell: crate::commands::ShellOf,
    project: String,
    /// None until the daemon answered the first read.
    repositories: Option<Vec<RepositoryChecks>>,
    /// Why the checks could not be read.
    unread: Option<SharedString>,
    /// The dialog, on the repository it is of.
    form: Opened<String>,
    /// The repositories whose checks are saved and not read again, on which Edit waits.
    saves: Unread,
    _subscriptions: Vec<Subscription>,
}

impl CommitChecks {
    pub fn new(shell: crate::commands::ShellOf, project: String) -> Self {
        let saves = Unread::of(&shell, format!("{project}/commit_checks"));
        Self {
            shell,
            project,
            repositories: None,
            unread: None,
            form: Opened::default(),
            saves,
            _subscriptions: Vec::new(),
        }
    }

    pub fn read(&mut self, cx: &mut Context<Self>) {
        perform_later(
            &self.shell,
            Command::ReadCommitChecks(self.project.clone()),
            cx,
        );
    }

    pub fn repositories(&self) -> Option<&[RepositoryChecks]> {
        self.repositories.as_deref()
    }

    /// Whether the daemon has answered the first read, with the checks or with a problem.
    pub fn has_read(&self) -> bool {
        self.repositories.is_some() || self.unread.is_some()
    }

    fn repository(&self, path: &str) -> Option<&RepositoryChecks> {
        self.repositories
            .as_ref()?
            .iter()
            .find(|repository| repository.path == path)
    }

    /// The field of `path`'s hook `hook` (`pre-commit`, `commit-msg`), once drawn.
    pub fn field(&self, path: &str, hook: &str) -> Option<Entity<TextareaState>> {
        let at = HOOKS.iter().position(|(name, _)| *name == hook)?;
        self.repository(path)?.fields[at].clone()
    }

    /// Opens the dialog of `path`'s checks, its fields holding what is kept.
    pub fn edit(&mut self, path: &str, window: &mut Window, cx: &mut Context<Self>) {
        let mut first = None;
        for at in 0..HOOKS.len() {
            let field = match self.repository(path).and_then(|r| r.fields[at].clone()) {
                Some(field) => Some(field),
                None => self.make_field(path, at, window, cx),
            };
            let Some(field) = field else {
                return;
            };
            let text = self
                .repository(path)
                .map(|r| r.saved[at].join("\n"))
                .unwrap_or_default();
            field.update(cx, |field, cx| field.set_value(&text, window, cx));
            first.get_or_insert(field);
        }
        // The first field takes the focus, as every form's dialog gives it.
        if let Some(field) = first {
            let focus = field.read(cx).focus_handle(cx);
            window.focus(&focus, cx);
        }
        if let Some(repository) = self
            .repositories
            .as_mut()
            .and_then(|all| all.iter_mut().find(|r| r.path == path))
        {
            repository.problem = None;
        }
        self.form.open(path.to_owned());
        cx.notify();
    }

    /// The dialog closed by Cancel, Escape or its scrim: what was typed is dropped as it opens
    /// again.
    pub fn close(&mut self, cx: &mut Context<Self>) {
        if self.form.is_open() {
            self.form.close();
            cx.notify();
        }
    }

    /// The repository whose dialog is open.
    pub fn editing(&self) -> Option<&str> {
        self.form.on().map(String::as_str)
    }

    /// Adds a proposed line at the end of its field: its row folds away, since the field holds it.
    pub fn add(
        &mut self,
        path: &str,
        proposal: &Proposal,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(field) = self.field(path, &proposal.hook) else {
            return;
        };
        let mut text = field.read(cx).value().to_string();
        if !text.is_empty() && !text.ends_with('\n') {
            text.push('\n');
        }
        text.push_str(&proposal.line);
        field.update(cx, |field, cx| field.set_value(&text, window, cx));
        cx.notify();
    }

    pub fn save(&mut self, path: &str, cx: &mut Context<Self>) {
        let project = self.project.clone();
        let Some(repository) = self
            .repositories
            .as_mut()
            .and_then(|all| all.iter_mut().find(|repository| repository.path == path))
        else {
            return;
        };
        let (Some(pre_commit), Some(commit_msg)) =
            (repository.lines(0, cx), repository.lines(1, cx))
        else {
            return;
        };
        // One at a time: the answer says the checks of every repository.
        if self.saves.is_saving(cx) || !repository.typing(cx) {
            return;
        }
        let asked = self.form.ask(());
        self.saves.saving(path, path, &asked, cx);
        repository.problem = None;
        let command = Command::SaveCommitChecks {
            project,
            repository: path.to_owned(),
            pre_commit,
            commit_msg,
            asked,
        };
        perform_later(&self.shell, command, cx);
        cx.notify();
    }

    /// The daemon's answer to the read `asked_at`, or to the save of `saved`'s repository: every
    /// repository's checks and proposals, or why nothing was read or written. The dialog a save was
    /// asked from closes, or says why it was refused; a field follows what was saved unless
    /// something is being typed in its repository.
    pub fn answered(
        &mut self,
        asked_at: u64,
        read: Result<Value, String>,
        saved: Option<(String, For)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let its = saved
            .as_ref()
            .is_some_and(|(_, asked)| self.form.answered(asked, read.is_ok()));
        if saved.is_none() && self.saves.is_old(asked_at) {
            return;
        }
        if its
            && let Some((path, _)) = &saved
            && let Some(repository) = self
                .repositories
                .as_mut()
                .and_then(|all| all.iter_mut().find(|r| r.path == *path))
        {
            repository.problem = read.as_ref().err().map(|why| why.clone().into());
        }
        let read = match read {
            Ok(read) => read,
            Err(why) => {
                match &saved {
                    // Read again: a machine that stopped answering may have saved it.
                    Some(_) => self.read(cx),
                    None => self.unread = Some(why.clone().into()),
                }
                if let Some((path, _)) = saved.filter(|_| !its) {
                    let said = refused(&self.project, &path);
                    toast(Toast::failure(said).detail(why), cx);
                }
                cx.notify();
                return;
            }
        };
        self.unread = None;
        match saved {
            Some(_) => self.saves.known(cx),
            None => self.saves.read(asked_at, cx),
        };
        let mut old: HashMap<String, RepositoryChecks> = self
            .repositories
            .take()
            .into_iter()
            .flatten()
            .map(|repository| (repository.path.clone(), repository))
            .collect();
        let mut repositories = Vec::new();
        for answer in read["repositories"].as_array().into_iter().flatten() {
            let mut new = RepositoryChecks::of(answer);
            if let Some(kept) = old.remove(&new.path) {
                let typing = self.form.on() == Some(&new.path) && kept.typing(cx);
                new.fields = kept.fields;
                new.rows = kept.rows;
                new.problem = kept.problem;
                if !typing {
                    for at in 0..2 {
                        if let Some(field) = new.fields[at].clone() {
                            let text = new.saved[at].join("\n");
                            field.update(cx, |field, cx| field.set_value(&text, window, cx));
                        }
                    }
                }
            }
            repositories.push(new);
        }
        self.repositories = Some(repositories);
        cx.notify();
    }

    fn make_field(
        &mut self,
        path: &str,
        at: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Entity<TextareaState>> {
        let placeholder = match at {
            0 => "lint-staged",
            _ => "npx --no -- commitlint --edit {message_file}",
        };
        let field = cx.new(|cx| {
            let mut field = TextareaState::new(window, cx)
                .auto_grow(2, 8)
                .placeholder(placeholder);
            follow_theme(&mut field, cx);
            field
        });
        let changed = path.to_owned();
        self._subscriptions
            .push(cx.subscribe(&field, move |this, _, event, cx| {
                if matches!(event, InputEvent::Change) {
                    if let Some(repository) = this
                        .repositories
                        .as_mut()
                        .and_then(|all| all.iter_mut().find(|r| r.path == changed))
                    {
                        repository.problem = None;
                    }
                    cx.notify();
                }
            }));
        let repository = self
            .repositories
            .as_mut()?
            .iter_mut()
            .find(|repository| repository.path == path)?;
        let text = repository.saved[at].join("\n");
        field.update(cx, |field, cx| field.set_value(&text, window, cx));
        repository.fields[at] = Some(field.clone());
        Some(field)
    }

    /// One repository's block on the page: its name when the project has several, its two lists
    /// of checks on their rows with Edit, and how many lines its hooks propose.
    fn repository_block(&self, path: &str, named: bool, cx: &mut Context<Self>) -> AnyElement {
        let p = palette(cx);
        let project = self.project.clone();
        let id =
            |part: &str| ElementId::Name(format!("commit-checks-{part}-{project}-{path}").into());
        let Some(repository) = self.repository(path) else {
            return div().into_any_element();
        };
        let label = repository_label(&self.project, path);
        let waits = self.saves.holds(path, cx);
        let rows = HOOKS.iter().enumerate().map(|(at, (hook, _))| {
            let editing = path.to_owned();
            let edit = Button::secondary(id(&format!("{hook}-edit")), "Edit")
                .disabled(waits)
                .on_click(cx.listener(move |this, _, window, cx| this.edit(&editing, window, cx)));
            let title = match at {
                0 => "Before the commit (pre-commit)",
                _ => "On its message (commit-msg)",
            };
            Field::new(
                id(&format!("{hook}-field")),
                title,
                value_row(
                    |part| id(&format!("{hook}-{part}")),
                    &repository.saved[at].join("\n"),
                    "None",
                    edit,
                    cx,
                ),
            )
        });
        let proposed = match repository.proposed() {
            0 => None,
            1 => Some(SharedString::from(
                "Its hooks hold a line you can add: Edit to see it.",
            )),
            n => Some(SharedString::from(format!(
                "Its hooks hold {n} lines you can add: Edit to see them."
            ))),
        };
        let proposed_id = id("proposed");
        // A column whose blocks each hold their own space: the proposed line comes and goes.
        let column = stack(space::MD).children(named.then(|| {
            spaced(
                space::MD,
                div()
                    .id(id("name"))
                    .reads(SharedString::from(label.clone()))
                    .flex()
                    .items_center()
                    .gap(space::SM)
                    .text_interface()
                    .child(icon(Icon::Folder).size(px(14.)).text_color(p.faint))
                    .child(SharedString::from(label.clone()))
                    .test_support(),
            )
        }));
        div()
            .id(id("repository"))
            .child(
                column
                    .children(rows.map(|row| spaced(space::MD, row)))
                    .child(
                        presence_of(id("proposed-block"), proposed, move |line| {
                            div()
                                .id(proposed_id)
                                .reads(line.clone())
                                .text_detail()
                                .text_color(p.mute)
                                .child(line)
                                .test_support()
                                .into_any_element()
                        })
                        .space(space::MD),
                    ),
            )
            .test_support()
            .into_any_element()
    }

    /// The dialog of the repository being edited, drawn beside the project's settings: its two
    /// fields, what its hooks propose with Add, and Save. A refusal is said under the field of
    /// the hook it names, and the dialog stays.
    pub fn dialog(this: &Entity<Self>, window: &mut Window, cx: &mut App) -> Modal {
        let s = this.read(cx);
        let project = s.project.clone();
        let open = s.form.on().cloned();
        let title = match &open {
            Some(path) => format!("Commit checks of {}", repository_label(&s.project, path)),
            None => "Commit checks".to_owned(),
        };
        let body = open
            .as_deref()
            .map(|path| Self::dialog_body(this, path, cx));
        let closed = this.downgrade();
        let mut modal = crate::dialogs::modal_of(
            ElementId::Name(format!("commit-checks-dialog-{project}").into()),
            title,
            open.is_some(),
            this,
            cx,
        )
        .on_close(move |_, cx| {
            closed.update(cx, |this, cx| this.close(cx)).ok();
        })
        .sentence(SENTENCE);
        if let (Some(body), Some(path)) = (body, open) {
            let s = this.read(cx);
            let savable = !s.saves.is_saving(cx)
                && s.repository(&path)
                    .is_some_and(|repository| repository.typing(cx));
            let id = ElementId::Name(format!("commit-checks-save-{project}-{path}").into());
            modal =
                modal
                    .child(body)
                    .action(Button::primary(id, "Save").disabled(!savable).on_click(
                        window.listener_for(this, move |this, _, _, cx| this.save(&path, cx)),
                    ));
        }
        modal
    }

    /// What the dialog of `path` holds: its two fields and what its hooks propose. Made from the
    /// section read: it writes nothing of it.
    fn dialog_body(this: &Entity<Self>, path: &str, cx: &App) -> AnyElement {
        let p = palette(cx);
        let s = this.read(cx);
        let project = s.project.clone();
        let id =
            |part: &str| ElementId::Name(format!("commit-checks-{part}-{project}-{path}").into());
        let mut texts = Vec::new();
        for (at, _) in HOOKS.iter().enumerate() {
            // Made as it opens (`edit`).
            let field = s.repository(path).and_then(|r| r.fields[at].clone());
            let hook = HOOKS[at].0;
            let text = div()
                .id(id(&format!("{hook}-text")))
                .px(space::MD)
                .py(space::SM)
                .rounded(radius::CONTROL)
                .bg(p.field)
                .border_1()
                .border_color(p.field_line)
                .mono_code()
                .children(field)
                .test_support();
            // The field grows by a line as a check is added, and its height eases there.
            texts.push(growing(id(&format!("{hook}-height")), text));
        }
        let Some(repository) = s.repository(path) else {
            return div().into_any_element();
        };
        // A refusal is said under the field of the hook it names, the commit-msg one otherwise.
        let problem = repository.problem.clone();
        let pre_commit = problem.as_ref().is_some_and(|why| {
            why.split('`')
                .next()
                .is_some_and(|start| start.contains("pre-commit check"))
        });
        let (pre_problem, msg_problem) = match pre_commit {
            true => (problem, None),
            false => (None, problem),
        };
        let now = cx.background_executor().now();
        let reduce = cx.reduce_motion();
        let shown = repository.shown(cx);
        let mut list = ListCard::new(id("proposals-list"));
        repository.rows.borrow_mut().sync(
            shown.into_iter().map(|proposal| (proposal.key(), proposal)),
            now,
            reduce,
        );
        let drawn: Vec<_> = repository
            .rows
            .borrow()
            .rows()
            .map(|row| (row.value.id(), row.placement, row.value.clone()))
            .collect();
        let rows = drawn.len();
        for (n, placement, proposal) in drawn {
            let row_id = |part: &str| id(&format!("{part}-{n}"));
            let mut row = ListRow::new(
                row_id("proposal"),
                SharedString::from(proposal.line.clone()),
            )
            .mono()
            .leading(icon(Icon::File).size(px(14.)).text_color(p.faint))
            .tag(SharedString::from(proposal.hook.clone()));
            match &proposal.why {
                Some(why) => {
                    row = row.below(
                        div()
                            .id(row_id("left-out"))
                            .reads(SharedString::from(format!(
                                "Left out of {}: {why}",
                                proposal.from
                            )))
                            .text_detail()
                            .text_color(p.mute)
                            .child(SharedString::from(format!(
                                "Left out of {}: {why}",
                                proposal.from
                            )))
                            .test_support(),
                    );
                }
                None => {
                    let (this, path, added) = (this.downgrade(), path.to_owned(), proposal.clone());
                    row = row
                        .line(SharedString::from(format!("From {}", proposal.from)))
                        .trailing(Button::secondary(row_id("add"), "Add").on_click(
                            move |_: &ClickEvent, window, cx| {
                                cx.stop_propagation();
                                this.update(cx, |this, cx| this.add(&path, &added, window, cx))
                                    .ok();
                            },
                        ));
                }
            }
            list = list.item(row_id("proposal-item"), placement, row);
        }
        let [pre_text, msg_text]: [_; 2] = match texts.try_into() {
            Ok(texts) => texts,
            Err(_) => {
                return div().into_any_element();
            }
        };
        div()
            .id(id("repository-dialog"))
            .flex()
            .flex_col()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(space::MD)
                    .child(
                        Field::new(
                            id("pre-commit-input-field"),
                            "Before the commit (pre-commit)",
                            pre_text,
                        )
                        .optional()
                        .hint("One command line per line, run in the repository's folder.")
                        .error(pre_problem),
                    )
                    .child(
                        Field::new(
                            id("commit-msg-input-field"),
                            "On its message (commit-msg)",
                            msg_text,
                        )
                        .optional()
                        .hint(
                            "One command line per line; {message_file} stands for the file \
                                 that holds the message.",
                        )
                        .error(msg_problem),
                    ),
            )
            .child(
                presence(
                    id("proposals-block"),
                    rows > 0,
                    div()
                        .id(id("proposals"))
                        .flex()
                        .flex_col()
                        .gap(space::SM)
                        .child(
                            div()
                                .min_h(px(30.))
                                .flex()
                                .items_center()
                                .text_detail()
                                .text_color(p.mute)
                                .child("Read in the repository's hooks, not saved yet"),
                        )
                        .child(list)
                        .test_support(),
                )
                .space(space::MD),
            )
            .test_support()
            .into_any_element()
    }
}

impl Render for CommitChecks {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = palette(cx);
        let project = self.project.clone();
        let paths: Vec<String> = self
            .repositories
            .iter()
            .flatten()
            .map(|repository| repository.path.clone())
            .collect();
        let named = !only_at_root(&paths);
        let blocks: Vec<AnyElement> = paths
            .iter()
            .map(|path| self.repository_block(path, named, cx))
            .collect();
        let pending = self.repositories.is_none() && self.unread.is_none();
        if as_page(cx) {
            return self.card(&paths, named, pending, cx);
        }
        let id = |part: &str| ElementId::Name(format!("commit-checks-{part}-{project}").into());
        Section::new(format!("commit-checks-{project}"), "Commit checks")
            .sentence(SENTENCE)
            .child(awaiting(
                id("read"),
                pending,
                Skeleton::new(id("skeleton")).h(px(96.)),
                div()
                    .id(id("repositories"))
                    .flex()
                    .flex_col()
                    .gap(space::XL)
                    .children(blocks)
                    .test_support(),
            ))
            .child(section_blocks(
                "commit-checks-blocks",
                self.unread.is_some(),
                space::MD,
                stack(space::MD).child(
                    presence_of(id("unread-block"), self.unread.clone(), move |why| {
                        div()
                            .id("commit-checks-unread")
                            .reads(why.clone())
                            .text_detail()
                            .text_color(p.fail)
                            .child(why)
                            .test_support()
                            .into_any_element()
                    })
                    .space(space::MD),
                ),
            ))
            .into_any_element()
    }
}

impl CommitChecks {
    /// On the page of the settings: a line for each repository, what runs before its commits and on
    /// their message, and what its hooks hold besides.
    fn card(
        &self,
        paths: &[String],
        named: bool,
        pending: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let mut card = SettingsCard::new("commit-checks")
            .title(say!("project_settings.ends.commits"))
            .sentence(match named {
                true => say!("project_settings.ends.commits_each"),
                false => say!("project_settings.ends.commits_line"),
            });
        for path in paths {
            card = card.line(self.repository_line(path, named, cx));
        }
        if let Some(why) = self.unread.clone() {
            card = card.line(crate::commands::problem_line(
                "commit-checks-unread",
                Some(why),
                space::SM,
                cx,
            ));
        }
        awaiting(
            "commit-checks-waiting",
            pending,
            Skeleton::new("commit-checks-skeleton").h(crate::design::HEADER),
            card,
        )
        .into_any_element()
    }

    fn repository_line(&self, path: &str, named: bool, cx: &mut Context<Self>) -> AnyElement {
        let Some(repository) = self.repository(path) else {
            return div().into_any_element();
        };
        let p = palette(cx);
        let editing = path.to_owned();
        let id = format!("commit-checks-{path}");
        let edit = Button::secondary(
            ElementId::Name(format!("{id}-edit").into()),
            say!("common.edit"),
        )
        .disabled(self.saves.holds(path, cx))
        .on_click(cx.listener(move |this, _, window, cx| this.edit(&editing, window, cx)));
        let label = named.then(|| repository_label(&self.project, path).into());
        let on_message = (!repository.saved[1].is_empty()).then(|| {
            say!(
                "project_settings.ends.on_message",
                lines = repository.saved[1].join(", ")
            )
            .into()
        });
        let proposed = (repository.proposed() > 0).then(|| {
            say_count!(
                "project_settings.ends.proposed",
                repository.proposed() as u64
            )
            .into()
        });
        let under = |part: &str, said: Option<SharedString>| {
            let named = ElementId::Name(format!("{id}-{part}").into());
            presence_of(
                ElementId::Name(format!("{id}-{part}-block").into()),
                said,
                move |said| {
                    div()
                        .id(named)
                        .reads(said.clone())
                        .pb(space::MD)
                        .text_detail()
                        .text_color(p.mute)
                        .child(said)
                        .test_support()
                        .into_any_element()
                },
            )
        };
        div()
            .flex()
            .flex_col()
            .child(told(
                &id,
                label,
                &repository.saved[0].join("\n"),
                say!("settings.subjects.no_text"),
                true,
                edit,
                cx,
            ))
            .child(under("message", on_message))
            .child(under("proposed", proposed))
            .into_any_element()
    }
}
