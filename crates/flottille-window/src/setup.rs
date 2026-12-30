//! A project's setup in its Settings (`docs/projects.md`, "The setup"): the steps that prepare
//! each new workspace, in order. The "Setup" section lists them by number; each moves up or down,
//! is edited or removed, and the modal makes one: its kind (copy, link, root entries, run, task),
//! where it is done (the project folder, each repository, or one), and a time limit for a run
//! or a task. The window writes nothing itself: every change is the daemon's (`setup.*`), which
//! checks the step as the file is checked, and the section shows the list the daemon gives next.
//!
//! The same view, made with [`SetupSection::teardown`], is the Teardown part under it
//! (`docs/projects.md`, "The teardown"): the steps run when a workspace is removed, each a line
//! or a task with its label, whether its box is checked by default, and whether its failure
//! blocks the removal.

use std::collections::HashMap;

use flottille_core::project::{OnFailure, SetupStep, TeardownStep};
use gpui_design_system::{
    Button, CheckState, Checkbox, Confirm, EmptyLine, Field, Icon, ListCard, ListRow, Listing,
    Menu, Modal, Section, Select, SelectOption, Toast, icon, palette, presence, space, toast,
};
use gpui_kit::base::input::{Input, InputEvent, InputState};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AppContext as _, Context, ElementId, Entity, Focusable as _, InteractiveElement, IntoElement,
    ParentElement, Render, SharedString, StatefulInteractiveElement, Styled, Subscription,
    TestSupportExt as _, Window, div, px,
};
use serde_json::{Value, json};

use crate::actions::Command;
use crate::commands::{
    boxed, line_field, menu_of, perform_later, problem_line, section_blocks, stack,
};
use crate::design::{Scale as _, radius};
use crate::opening::{For, Opened, Unread, said_opening};
use crate::project::repository_label;

/// A step of `setup.list`, without the number the daemon adds; `None` for one this window cannot
/// read.
pub fn step_of(value: &Value) -> Option<SetupStep> {
    let mut value = value.clone();
    value.as_object_mut()?.remove("number");
    value.as_object_mut()?.remove("name");
    serde_json::from_value(value).ok()
}

/// A step in words: what it does and where.
pub fn said(step: &SetupStep) -> String {
    let kind = match kind_of(step) {
        Some(kind) => kind,
        None => return "a step this window cannot show: edit the project's file".into(),
    };
    let what = match (kind, step) {
        (Kind::Copy, _) => format!("Copy {}", step.copy.clone().unwrap_or_default().join(", ")),
        (Kind::Link, _) => format!("Link {}", step.link.clone().unwrap_or_default()),
        (Kind::RootEntries, _) => "Link the project folder's other entries".to_owned(),
        (Kind::Run, _) => format!("Run {}", step.run.clone().unwrap_or_default()),
        (Kind::Task, _) => format!("Run the task {}", step.task.clone().unwrap_or_default()),
    };
    let place = match (&step.repository, step.for_each_repository, kind) {
        (_, _, Kind::RootEntries) => String::new(),
        (Some(repository), _, _) => format!(" · in {repository}"),
        (None, true, _) => " · in each repository, leaves first".to_owned(),
        (None, false, Kind::Task) => " · where the task says".to_owned(),
        (None, false, _) => " · in the project folder".to_owned(),
    };
    let limit = step.time_limit.map_or_else(String::new, |limit| {
        format!(" · stops after {}", duration_said(limit))
    });
    format!("{what}{place}{limit}")
}

/// What a step does, in words: the row's title.
pub fn what(step: &SetupStep) -> String {
    match kind_of(step) {
        None => "A step this window cannot show".to_owned(),
        Some(Kind::Copy) => format!("Copy {}", step.copy.clone().unwrap_or_default().join(" ")),
        Some(Kind::Link) => format!("Link {}", step.link.clone().unwrap_or_default()),
        Some(Kind::RootEntries) => "Link the folder's other entries".to_owned(),
        Some(Kind::Run) => format!("Run {}", step.run.clone().unwrap_or_default()),
        Some(Kind::Task) => format!("Run the task {}", step.task.clone().unwrap_or_default()),
    }
}

/// A duration of seconds in words, as a step's time limit says it: `30 s`, `10 min`, `1 h`.
pub fn duration_said(seconds: u64) -> String {
    match seconds {
        s if s != 0 && s.is_multiple_of(3600) => format!("{} h", s / 3600),
        s if s != 0 && s.is_multiple_of(60) => format!("{} min", s / 60),
        s => format!("{s} s"),
    }
}

fn capitalised(word: &str) -> String {
    let mut chars = word.chars();
    chars
        .next()
        .map(|first| first.to_uppercase().chain(chars).collect())
        .unwrap_or_default()
}

/// The time limits the form offers, in seconds.
const LIMITS: [u64; 7] = [30, 60, 120, 300, 600, 1800, 3600];

/// Where a step is done and its time limit, in words: the row's line.
pub fn where_said(step: &SetupStep) -> String {
    let Some(kind) = kind_of(step) else {
        return "Edit the project's file to change it.".to_owned();
    };
    let mut parts = vec![match (&step.repository, step.for_each_repository, kind) {
        (_, _, Kind::RootEntries) => "in the project folder".to_owned(),
        (Some(repository), _, _) => format!("in {repository}"),
        (None, true, _) => "in each repository, leaves first".to_owned(),
        (None, false, Kind::Task) => "where the task says".to_owned(),
        (None, false, _) => "in the project folder".to_owned(),
    }];
    if let Some(limit) = step.time_limit {
        parts.push(format!("stops after {}", duration_said(limit)));
    }
    parts.join(" · ")
}

/// A step being dragged by its grip: its number, and what it shows under the pointer.
#[derive(Clone)]
pub struct Dragged {
    pub number: usize,
    words: SharedString,
}

impl Render for Dragged {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = palette(cx);
        div()
            .px(space::MD)
            .py(space::SM)
            .rounded(radius::CONTROL)
            .bg(p.card2)
            .border_1()
            .border_color(p.line2)
            .text_detail()
            .text_color(p.text)
            .child(self.words.clone())
    }
}

/// What a step does, as the form chooses it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Copy,
    Link,
    RootEntries,
    Run,
    Task,
}

impl Kind {
    pub const ALL: [Kind; 5] = [
        Kind::Copy,
        Kind::Link,
        Kind::RootEntries,
        Kind::Run,
        Kind::Task,
    ];

    fn word(self) -> &'static str {
        match self {
            Kind::Copy => "copy",
            Kind::Link => "link",
            Kind::RootEntries => "root-entries",
            Kind::Run => "run",
            Kind::Task => "task",
        }
    }

    fn label(self) -> &'static str {
        match self {
            Kind::Copy => "Copy files",
            Kind::Link => "Link files",
            Kind::RootEntries => "Link the folder's entries",
            Kind::Run => "Run a command",
            Kind::Task => "Run a task",
        }
    }

    fn line(self) -> &'static str {
        match self {
            Kind::Copy => "From the project folder into the workspace",
            Kind::Link => "A link to the project folder's file, shared",
            Kind::RootEntries => "Every entry of the project folder that is not a repository",
            Kind::Run => "A command line, never through a shell",
            Kind::Task => "One of the project's tasks, by its name",
        }
    }

    /// What its field is called, and what it holds.
    fn field(self) -> (&'static str, &'static str, &'static str) {
        match self {
            Kind::Copy => (
                "Files to copy",
                ".env .env.*",
                "Globs, copied from the project folder; a file already there is never replaced.",
            ),
            Kind::Link => (
                "Entry to link",
                "node_modules",
                "An entry of the project folder, linked into the workspace.",
            ),
            Kind::RootEntries => ("", "", ""),
            Kind::Run => ("Command line", "pnpm install", "Never run by a shell."),
            Kind::Task => ("Task", "build", "A task of the project, by its name."),
        }
    }

    fn placeholder(self) -> &'static str {
        self.field().1
    }

    /// Whether it takes a time limit.
    fn runs(self) -> bool {
        matches!(self, Kind::Run | Kind::Task)
    }
}

fn kind_of(step: &SetupStep) -> Option<Kind> {
    let kinds = [
        (step.copy.is_some(), Kind::Copy),
        (step.link.is_some(), Kind::Link),
        (step.root_entries.is_some(), Kind::RootEntries),
        (step.run.is_some(), Kind::Run),
        (step.task.is_some(), Kind::Task),
    ];
    let mut set = kinds.iter().filter(|(set, _)| *set).map(|(_, kind)| *kind);
    match (set.next(), set.next()) {
        (Some(kind), None) => Some(kind),
        _ => None,
    }
}

/// Where a step is done, as the form chooses it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Where {
    /// The workspace folder (for a task, where the task says).
    Workspace,
    EachRepository,
    Repository(String),
}

impl Where {
    fn of(step: &SetupStep) -> Where {
        match (&step.repository, step.for_each_repository) {
            (Some(repository), _) => Where::Repository(repository.clone()),
            (None, true) => Where::EachRepository,
            (None, false) => Where::Workspace,
        }
    }
}

/// The step the form says, from its kind, its field, where and its time limit.
pub fn step_from(
    kind: Kind,
    value: &str,
    place: &Where,
    limit: Option<u64>,
) -> Result<SetupStep, String> {
    let value = value.trim();
    let mut step = SetupStep::default();
    match kind {
        Kind::Copy => {
            step.copy = Some(
                value
                    .split(|c: char| c == ',' || c.is_whitespace())
                    .filter(|glob| !glob.is_empty())
                    .map(str::to_owned)
                    .collect(),
            )
        }
        Kind::Link => step.link = Some(value.to_owned()),
        Kind::RootEntries => step.root_entries = Some(true),
        Kind::Run => step.run = Some(value.to_owned()),
        Kind::Task => step.task = Some(value.to_owned()),
    }
    if kind != Kind::RootEntries {
        match place {
            Where::Workspace => {}
            Where::EachRepository => step.for_each_repository = true,
            Where::Repository(path) => step.repository = Some(path.clone()),
        }
    }
    if kind.runs() {
        step.time_limit = limit;
    }
    Ok(step)
}

struct Fields {
    value: Entity<InputState>,
    /// A teardown step's label.
    label: Entity<InputState>,
}

/// The form: a new step (`number` none), or the step of that number.
#[derive(Clone, Debug, PartialEq)]
struct Form {
    number: Option<usize>,
    kind: Kind,
    place: Where,
    /// The time limit in seconds, none for the project's own.
    limit: Option<u64>,
    /// A teardown step: its box is checked when a removal's confirmation opens.
    checked: bool,
    /// A teardown step: its failure stops the removal.
    block: bool,
}

/// What a teardown step holds besides what a setup step does.
#[derive(Clone, Debug, PartialEq)]
pub struct Extra {
    pub label: String,
    pub checked: bool,
    pub on_failure: OnFailure,
}

/// A teardown step of `setup.list`, without the number the daemon adds.
pub fn teardown_of(value: &Value) -> Option<TeardownStep> {
    let mut value = value.clone();
    value.as_object_mut()?.remove("number");
    serde_json::from_value(value).ok()
}

/// The teardown step the form says.
pub fn teardown_from(step: &SetupStep, label: &str, checked: bool, block: bool) -> Value {
    let mut value = serde_json::to_value(step).expect("a step is JSON");
    value["label"] = label.trim().into();
    value["checked"] = checked.into();
    value["on_failure"] = json!(match block {
        true => OnFailure::Block,
        false => OnFailure::Warn,
    });
    value
}

/// An element id of a section: the Teardown part's says `teardown` where the setup's says
/// `setup`.
fn id_of(teardown: bool, text: &str) -> ElementId {
    match teardown {
        true => ElementId::Name(text.replace("setup", "teardown").into()),
        false => ElementId::Name(text.to_owned().into()),
    }
}

/// What a change to the steps is, for the toast its answer says.
#[derive(Clone, Debug, PartialEq)]
pub struct Writing {
    /// `Step 2 saved`, and what that does.
    title: String,
    detail: Option<String>,
    /// `Setup step 2 was not saved`.
    refused: String,
}

impl Writing {
    /// What says it was refused, in a toast: no form is there to say it.
    pub fn refused(&self) -> &str {
        &self.refused
    }
}

/// The steps as [`Unread`] names them: an entry added, moved or removed changes the number of the
/// others, so Edit on any waits while one change is not read again.
const STEPS: &str = "steps";

pub struct SetupSection {
    shell: crate::commands::ShellOf,
    project: String,
    /// The Teardown part: the steps run when a workspace is removed.
    teardown: bool,
    listed: Option<Vec<SetupStep>>,
    /// Each teardown step's label, box and failure, beside `listed`.
    extras: Vec<Extra>,
    /// The rows as drawn: a removed step folds away and a moved one slides before it settles.
    rows: Listing<(usize, SetupStep)>,
    menus: HashMap<String, Entity<Menu>>,
    /// The project's repositories, for where a step is done.
    repositories: Vec<String>,
    /// What the daemon said when the list could not be read, or a change was refused.
    problem: Option<SharedString>,
    form: Opened<Form>,
    fields: Option<Fields>,
    /// The changes not read again since, on which Edit waits.
    unread: Unread,
    /// The step whose Edit waits: its number, the step as it was drawn there, and how many there
    /// were.
    next: Option<(usize, SetupStep, usize)>,
    form_error: Option<SharedString>,
    confirming: Option<usize>,
    /// What the confirmation names, kept while it fades away.
    asked: usize,
    _subscriptions: Vec<Subscription>,
}

impl SetupSection {
    pub fn new(shell: crate::commands::ShellOf, project: String) -> Self {
        let unread = Unread::of(&shell, format!("{project}/setup"));
        Self {
            shell,
            project,
            teardown: false,
            listed: None,
            extras: Vec::new(),
            rows: Listing::default(),
            menus: HashMap::new(),
            repositories: Vec::new(),
            problem: None,
            form: Opened::default(),
            fields: None,
            unread,
            next: None,
            form_error: None,
            confirming: None,
            asked: 0,
            _subscriptions: Vec::new(),
        }
    }

    /// The Teardown part, under the setup.
    pub fn teardown(shell: crate::commands::ShellOf, project: String) -> Self {
        Self {
            teardown: true,
            unread: Unread::of(&shell, format!("{project}/teardown")),
            ..Self::new(shell, project)
        }
    }

    pub fn is_teardown(&self) -> bool {
        self.teardown
    }

    fn id(&self, text: &str) -> ElementId {
        id_of(self.teardown, text)
    }

    /// Each teardown step's label, box and failure, as last listed.
    pub fn extras(&self) -> &[Extra] {
        &self.extras
    }

    pub fn label_field(&self) -> Option<&Entity<InputState>> {
        self.fields.as_ref().map(|f| &f.label)
    }

    /// The form's box and failure, for a teardown step.
    pub fn form_teardown(&self) -> Option<(bool, bool)> {
        self.form.on().map(|form| (form.checked, form.block))
    }

    pub fn set_checked(&mut self, checked: bool, cx: &mut Context<Self>) {
        if let Some(form) = self.form.on_mut() {
            form.checked = checked;
        }
        cx.notify();
    }

    pub fn set_block(&mut self, block: bool, cx: &mut Context<Self>) {
        if let Some(form) = self.form.on_mut() {
            form.block = block;
        }
        cx.notify();
    }

    /// The daemon's teardown.
    pub fn listed_teardown(
        &mut self,
        read: u64,
        listed: Result<Vec<TeardownStep>, String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.unread.is_old(read) {
            return;
        }
        let listed = listed.map(|steps| {
            self.extras = steps
                .iter()
                .map(|step| Extra {
                    label: step.label.clone(),
                    checked: step.checked,
                    on_failure: step.on_failure,
                })
                .collect();
            steps.iter().map(TeardownStep::as_setup).collect()
        });
        self.listed(read, listed, window, cx);
    }

    /// The steps as last listed; `None` until the daemon has said.
    pub fn steps(&self) -> Option<&[SetupStep]> {
        self.listed.as_deref()
    }

    pub fn problem(&self) -> Option<&str> {
        self.problem.as_deref()
    }

    pub fn form_error(&self) -> Option<&str> {
        self.form_error.as_deref()
    }

    pub fn is_open(&self) -> bool {
        self.form.is_open()
    }

    pub fn value_field(&self) -> Option<&Entity<InputState>> {
        self.fields.as_ref().map(|f| &f.value)
    }

    /// The time limit the form chooses, in seconds.
    pub fn limit(&self) -> Option<u64> {
        self.form.on().and_then(|form| form.limit)
    }

    pub fn choose_limit(&mut self, limit: Option<u64>, cx: &mut Context<Self>) {
        if let Some(form) = self.form.on_mut() {
            form.limit = limit;
        }
        cx.notify();
    }

    pub fn is_confirming(&self) -> bool {
        self.confirming.is_some()
    }

    /// What the form says the step does, and where.
    pub fn form_kind(&self) -> Option<(Kind, Where)> {
        self.form.on().map(|form| (form.kind, form.place.clone()))
    }

    pub fn set_repositories(&mut self, repositories: Vec<String>, cx: &mut Context<Self>) {
        if self.repositories != repositories {
            self.repositories = repositories;
            cx.notify();
        }
    }

    /// Asks the daemon for the list.
    pub fn read(&self, cx: &mut Context<Self>) {
        let project = self.project.clone();
        perform_later(&self.shell, Command::Setup { project }, cx);
    }

    /// The daemon's list.
    pub fn listed(
        &mut self,
        read: u64,
        listed: Result<Vec<SetupStep>, String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.unread.is_old(read) {
            return;
        }
        let known = listed.is_ok();
        match listed {
            Ok(list) => {
                if self.listed.as_ref() != Some(&list) {
                    self.listed = Some(list);
                }
            }
            Err(why) => self.problem = Some(why.into()),
        }
        if known && self.unread.read(read, cx).is_some() {
            self.open_next(window, cx);
        }
        cx.notify();
    }

    /// Opens the step whose Edit waited where it is now: at its number, or at the one it moved to.
    /// The step just edited is found as it was no more, and kept its number; one removed since
    /// opens nothing.
    fn open_next(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (Some((number, was, count)), Some(steps)) = (self.next.take(), &self.listed) else {
            return;
        };
        let at = match steps.get(number - 1) == Some(&was) {
            true => Some(number),
            false => steps
                .iter()
                .position(|step| *step == was)
                .map(|index| index + 1)
                .or((steps.len() == count).then_some(number)),
        };
        if at.is_some() {
            self.open(at, window, cx);
        }
    }

    fn fields(&mut self, window: &mut Window, cx: &mut Context<Self>) -> &Fields {
        if self.fields.is_none() {
            let value = line_field("", window, cx);
            let label = line_field("Drop the database", window, cx);
            for field in [&value, &label] {
                self._subscriptions
                    .push(cx.subscribe(field, |this, _, event, cx| {
                        if matches!(event, InputEvent::Change) && this.form_error.take().is_some() {
                            cx.notify();
                        }
                    }));
            }
            self.fields = Some(Fields { value, label });
        }
        self.fields.as_ref().expect("made above")
    }

    /// "New step", or "Edit" on the step of that number: the form, filled with it. Edit waits
    /// while a change is not read again yet: filled with what the step was, or with the one that
    /// had its number, it would be saved back so.
    pub fn open(&mut self, number: Option<usize>, window: &mut Window, cx: &mut Context<Self>) {
        self.unread.forget(cx);
        self.next = None;
        if let Some(number) = number
            && self.unread.waits(STEPS, cx)
        {
            let steps = self.listed.as_deref().unwrap_or_default();
            self.next = steps
                .get(number - 1)
                .map(|step| (number, step.clone(), steps.len()));
            self.read(cx);
            return;
        }
        let step = number
            .and_then(|n| self.listed.as_ref()?.get(n - 1).cloned())
            .unwrap_or_else(|| match self.teardown {
                true => SetupStep {
                    run: Some(String::new()),
                    ..Default::default()
                },
                false => SetupStep {
                    copy: Some(Vec::new()),
                    ..Default::default()
                },
            });
        // A setup step holds its label and its box itself.
        let extra = match self.teardown {
            true => number.and_then(|n| self.extras.get(n - 1).cloned()),
            false => Some(Extra {
                label: step.label.clone().unwrap_or_default(),
                checked: step.checked,
                on_failure: OnFailure::Warn,
            }),
        };
        let kind = kind_of(&step).unwrap_or(Kind::Copy);
        let value = match kind {
            Kind::Copy => step.copy.clone().unwrap_or_default().join(" "),
            Kind::Link => step.link.clone().unwrap_or_default(),
            Kind::RootEntries => String::new(),
            Kind::Run => step.run.clone().unwrap_or_default(),
            Kind::Task => step.task.clone().unwrap_or_default(),
        };
        let fields = self.fields(window, cx);
        let (value_field, label_field) = (fields.value.clone(), fields.label.clone());
        value_field.update(cx, |f, cx| {
            f.set_placeholder(kind.placeholder(), window, cx);
            f.set_value(value, window, cx);
        });
        let label = extra.as_ref().map(|e| e.label.clone()).unwrap_or_default();
        let example = match self.teardown {
            true => "Drop the database",
            false => "Own database",
        };
        label_field.update(cx, |f, cx| {
            f.set_placeholder(example, window, cx);
            f.set_value(label, window, cx);
        });
        self.form.open(Form {
            number,
            kind,
            place: Where::of(&step),
            limit: step.time_limit,
            checked: extra.as_ref().is_none_or(|e| e.checked),
            block: extra
                .as_ref()
                .is_some_and(|e| e.on_failure == OnFailure::Block),
        });
        self.form_error = None;
        let focus = match self.teardown {
            true => label_field.read(cx).focus_handle(cx),
            false => value_field.read(cx).focus_handle(cx),
        };
        window.focus(&focus, cx);
        cx.notify();
    }

    pub fn close(&mut self, cx: &mut Context<Self>) {
        self.form.close();
        self.form_error = None;
        cx.notify();
    }

    pub fn choose_kind(&mut self, kind: Kind, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(form) = self.form.on_mut() {
            form.kind = kind;
        }
        if let Some(fields) = &self.fields {
            fields.value.update(cx, |f, cx| {
                f.set_placeholder(kind.placeholder(), window, cx);
            });
        }
        self.form_error = None;
        cx.notify();
    }

    pub fn choose_place(&mut self, place: Where, cx: &mut Context<Self>) {
        if let Some(form) = self.form.on_mut() {
            form.place = place;
        }
        cx.notify();
    }

    fn write(
        &mut self,
        method: &'static str,
        mut params: Value,
        asked: For<Writing>,
        cx: &mut Context<Self>,
    ) {
        self.unread.saving(STEPS, STEPS, &asked, cx);
        self.form_error = None;
        self.problem = None;
        params["project"] = self.project.clone().into();
        if self.teardown {
            params["teardown"] = true.into();
        }
        let command = Command::SetupWrite {
            project: self.project.clone(),
            method,
            params,
            teardown: self.teardown,
            asked,
        };
        perform_later(&self.shell, command, cx);
        cx.notify();
    }

    /// Saves the form: a new last step, or the step being edited.
    pub fn save(&mut self, cx: &mut Context<Self>) {
        let (Some(form), Some(fields)) = (self.form.on().cloned(), &self.fields) else {
            return;
        };
        let value = fields.value.read(cx).value().to_string();
        let step = match step_from(form.kind, &value, &form.place, form.limit) {
            // The values a step gives its task's parameters stay while it runs the same task.
            Ok(mut step) => {
                let was = form.number.and_then(|n| self.listed.as_ref()?.get(n - 1));
                if let Some(was) = was
                    && was.task.is_some()
                    && was.task == step.task
                {
                    step.params = was.params.clone();
                }
                step
            }
            Err(why) => {
                self.form_error = Some(why.into());
                cx.notify();
                return;
            }
        };
        let words = what(&step);
        let (step, added) = match self.teardown {
            true => {
                let label = fields.label.read(cx).value().to_string();
                if label.trim().is_empty() {
                    self.form_error =
                        Some("Give it a label: the removal's confirmation shows it.".into());
                    cx.notify();
                    return;
                }
                (
                    teardown_from(&step, &label, form.checked, form.block),
                    format!("Removals: {}", words.to_lowercase()),
                )
            }
            false => {
                let mut step = step;
                let label = fields.label.read(cx).value().trim().to_owned();
                step.label = (!label.is_empty()).then_some(label);
                step.checked = form.checked;
                (
                    serde_json::to_value(&step).expect("a step is JSON"),
                    format!("New workspaces: {}", words.to_lowercase()),
                )
            }
        };
        match form.number {
            Some(number) => {
                let writing = self.writing_of(number, "saved", Some(words));
                let asked = self.form.ask(writing);
                self.write(
                    "setup.edit",
                    json!({"number": number, "step": step}),
                    asked,
                    cx,
                )
            }
            None => {
                let number = self.listed.as_ref().map_or(0, Vec::len) + 1;
                let writing = self.writing_of(number, "added", Some(added));
                let asked = self.form.ask(writing);
                self.write("setup.add", json!({"step": step}), asked, cx)
            }
        }
    }

    /// What the change `done` (`saved`) to the step of that number says.
    fn writing_of(&self, number: usize, done: &str, detail: Option<String>) -> Writing {
        let part = match self.teardown {
            true => "Teardown",
            false => "Setup",
        };
        Writing {
            title: format!("Step {number} {done}"),
            detail,
            refused: format!("{part} step {number} was not {done}"),
        }
    }

    /// Moves the step of that number to another, when there is one.
    pub fn move_step(&mut self, number: usize, to: usize, cx: &mut Context<Self>) {
        let count = self.listed.as_ref().map_or(0, Vec::len);
        if to == 0 || to > count || to == number || self.unread.is_saving(cx) {
            return;
        }
        let writing = self.writing_of(number, &format!("moved to {to}"), None);
        self.write(
            "setup.move",
            json!({"number": number, "to": to}),
            For::no_form(writing),
            cx,
        );
    }

    /// Asks to remove, in a confirmation; called again from it, removes.
    pub fn remove(&mut self, number: usize, cx: &mut Context<Self>) {
        if self.confirming != Some(number) {
            self.confirming = Some(number);
            self.asked = number;
            cx.notify();
            return;
        }
        self.confirming = None;
        let detail = match self.teardown {
            true => "Workspaces made from now on do not run it when they are removed.",
            false => "New workspaces skip it from now on.",
        };
        let writing = self.writing_of(number, "removed", Some(detail.to_owned()));
        self.write(
            "setup.remove",
            json!({"number": number}),
            For::no_form(writing),
            cx,
        );
    }

    /// The daemon's answer to a change: a toast says it, and the list is read again; a refusal
    /// of the dialog it was asked from stays in it, and another opened since is left as it is.
    pub fn written(
        &mut self,
        asked: For<Writing>,
        refused: Option<String>,
        cx: &mut Context<Self>,
    ) {
        let its = self.form.answered(&asked, refused.is_none());
        self.read(cx);
        match refused {
            None => {
                let Writing { title, detail, .. } = asked.what;
                let said = Toast::success(title);
                toast(
                    match detail {
                        Some(detail) => said.detail(detail),
                        None => said,
                    },
                    cx,
                );
            }
            Some(why) if !its => toast(Toast::failure(asked.what.refused).detail(why), cx),
            Some(why) => self.form_error = Some(why.into()),
        }
        cx.notify();
    }

    fn menu(&mut self, number: usize, cx: &mut Context<Self>) -> Entity<Menu> {
        let this = cx.entity().downgrade();
        let teardown = self.teardown;
        // A step has no name: its menu is the menu of its place in the list.
        menu_of(
            &mut self.menus,
            match teardown {
                true => "teardown",
                false => "setup",
            },
            &number.to_string(),
            cx,
            move |_, menu| {
                let named = |text: String| id_of(teardown, &text);
                let (edit, up, down, remove) =
                    (this.clone(), this.clone(), this.clone(), this.clone());
                menu.entry(
                    named(format!("edit-setup-{number}")),
                    "Edit",
                    None,
                    move |window, cx| {
                        edit.update(cx, |this, cx| this.open(Some(number), window, cx))
                            .ok();
                    },
                )
                .entry(
                    named(format!("setup-up-{number}")),
                    "Move up",
                    None,
                    move |_, cx| {
                        up.update(cx, |this, cx| {
                            this.move_step(number, number.saturating_sub(1), cx)
                        })
                        .ok();
                    },
                )
                .entry(
                    named(format!("setup-down-{number}")),
                    "Move down",
                    None,
                    move |_, cx| {
                        down.update(cx, |this, cx| this.move_step(number, number + 1, cx))
                            .ok();
                    },
                )
                .danger(
                    named(format!("remove-setup-{number}")),
                    "Remove…",
                    move |_, cx| {
                        remove.update(cx, |this, cx| this.remove(number, cx)).ok();
                    },
                )
            },
        )
    }

    fn row(&mut self, number: usize, step: &SetupStep, cx: &mut Context<Self>) -> ListRow {
        let p = palette(cx);
        let menu = self.menu(number, cx);
        let extra = self.extras.get(number - 1).filter(|_| self.teardown);
        let words = SharedString::from(match (extra, &step.label) {
            (Some(extra), _) => extra.label.clone(),
            (None, Some(label)) => label.clone(),
            (None, None) => what(step),
        });
        let line = match extra {
            Some(extra) => {
                let mut parts = vec![what(step), where_said(step)];
                if !extra.checked {
                    parts.push("unchecked by default".into());
                }
                if extra.on_failure == OnFailure::Block {
                    parts.push("blocks the removal when it fails".into());
                }
                parts.join(" · ")
            }
            // A setup step: what it does when its label is its title, and its default.
            None => {
                let mut parts = Vec::new();
                if step.label.is_some() {
                    parts.push(what(step));
                }
                parts.push(where_said(step));
                if !step.checked {
                    parts.push("unchecked by default".into());
                }
                parts.join(" · ")
            }
        };
        let dragged = Dragged {
            number,
            words: words.clone(),
        };
        let grip = div()
            .id(self.id(&format!("setup-grip-{number}")))
            .cursor_grab()
            .child(icon(Icon::Grip).size(px(14.)).text_color(p.faint))
            .on_drag(dragged, |dragged, _, _, cx| cx.new(|_| dragged.clone()))
            .test_support();
        let lead = div()
            .flex()
            .items_center()
            .gap(space::SM)
            .child(grip)
            .child(
                div()
                    .w(px(16.))
                    .mono_small()
                    .text_color(p.faint)
                    .child(SharedString::from(number.to_string())),
            );
        let this = cx.entity().downgrade();
        let waits = self.unread.is_awaited(STEPS, cx)
            && self.next.as_ref().is_some_and(|(next, ..)| *next == number);
        let row = ListRow::new(self.id(&format!("setup-step-{number}")), words)
            .leading_wide(lead)
            .line(SharedString::from(line))
            .more(menu)
            .decorate(move |row| {
                row.on_drop(move |dragged: &Dragged, _, cx| {
                    let from = dragged.number;
                    this.update(cx, |this, cx| this.move_step(from, number, cx))
                        .ok();
                })
            })
            .on_click(cx.listener(move |this, _, window, cx| this.open(Some(number), window, cx)));
        said_opening(row, waits)
    }

    /// The confirmation of a removal.
    fn confirm(&self, cx: &mut Context<Self>) -> Confirm {
        let number = self.asked;
        let (this, again) = (cx.entity().downgrade(), cx.entity().downgrade());
        let (question, sentence) = match self.teardown {
            true => (
                format!("Remove teardown step {number}?"),
                "Workspaces made from now on do not run it when they are removed; the ones made \
                 already keep it.",
            ),
            false => (
                format!("Remove setup step {number}?"),
                "New workspaces skip it from now on; the ones made already keep what it did.",
            ),
        };
        crate::dialogs::confirm(
            self.id("setup-removal"),
            question,
            self.confirming.is_some(),
            cx,
        )
        .sentence(sentence)
        .action("Remove step")
        .on_confirm(move |_, cx| {
            this.update(cx, |this, cx| this.remove(number, cx)).ok();
        })
        .on_cancel(move |_, cx| {
            again
                .update(cx, |this, cx| {
                    this.confirming = None;
                    cx.notify();
                })
                .ok();
        })
    }

    fn modal(&mut self, cx: &mut Context<Self>) -> Modal {
        let teardown = self.teardown;
        let n = |text: &str| id_of(teardown, text);
        let p = palette(cx);
        let this = cx.entity().downgrade();
        let part = match teardown {
            true => "teardown",
            false => "setup",
        };
        let title = match self.form.on().and_then(|f| f.number) {
            Some(number) => format!("{} step {number}", capitalised(part)),
            None => format!("New {part} step"),
        };
        let modal = crate::dialogs::modal(n("setup-modal"), title, self.form.is_open(), cx)
            .sentence(match teardown {
                true => {
                    "Run when a workspace is removed, before anything of it is touched, after the \
                     ones before it, if its box is left checked."
                }
                false => "Done for each new workspace, after the ones before it.",
            })
            .on_close(move |_, cx| {
                this.update(cx, |this, cx| this.close(cx)).ok();
            });
        let (Some(form), Some(fields)) = (self.form.on().cloned(), self.fields.as_ref()) else {
            return modal;
        };
        // A teardown runs a line or a task: what copies or links undoes nothing.
        let offered: Vec<Kind> = match teardown {
            true => vec![Kind::Run, Kind::Task],
            false => Kind::ALL.to_vec(),
        };
        let kinds = offered
            .iter()
            .map(|kind| SelectOption::new(kind.word(), kind.label()).line(kind.line()));
        let chosen_kind = offered.iter().position(|k| *k == form.kind).unwrap_or(0);
        let this = cx.entity().downgrade();
        let choices = offered.clone();
        let kind =
            Select::new(n("setup-kind"), kinds, chosen_kind).on_choose(move |index, window, cx| {
                this.update(cx, |this, cx| this.choose_kind(choices[index], window, cx))
                    .ok();
            });
        let this = cx.entity().downgrade();
        let checked = Checkbox::new(
            n("setup-checked"),
            match form.checked {
                true => CheckState::Checked,
                false => CheckState::Empty,
            },
            match teardown {
                true => "Checked when a removal asks",
                false => "Checked when a workspace is made",
            },
        )
        .labelled()
        .on_change(move |state, _, cx| {
            this.update(cx, |this, cx| {
                this.set_checked(state == CheckState::Checked, cx)
            })
            .ok();
        });
        let this = cx.entity().downgrade();
        let failure = Select::new(
            n("setup-failure"),
            [
                SelectOption::new("warn", "Say it and go on")
                    .line("The workspace is removed; the failure is said"),
                SelectOption::new("block", "Stop the removal")
                    .line("The workspace is kept, unless its work is discarded"),
            ],
            usize::from(form.block),
        )
        .on_choose(move |index, _, cx| {
            this.update(cx, |this, cx| this.set_block(index == 1, cx))
                .ok();
        });
        let places = [
            SelectOption::new(
                "workspace",
                match form.kind {
                    Kind::Task => "Where the task says",
                    _ => "The project folder",
                },
            ),
            SelectOption::new("each", "Each repository").line("Leaves first"),
            SelectOption::new("one", "One repository"),
        ];
        let chosen_place = match &form.place {
            Where::Workspace => 0,
            Where::EachRepository => 1,
            Where::Repository(_) => 2,
        };
        let first = self.repositories.first().cloned().unwrap_or_default();
        let this = cx.entity().downgrade();
        let place =
            Select::new(n("setup-where"), places, chosen_place).on_choose(move |index, _, cx| {
                let place = match index {
                    0 => Where::Workspace,
                    1 => Where::EachRepository,
                    _ => Where::Repository(first.clone()),
                };
                this.update(cx, |this, cx| this.choose_place(place, cx))
                    .ok();
            });
        let repositories = self.repositories.clone();
        let chosen_repository = match &form.place {
            Where::Repository(path) => repositories.iter().position(|r| r == path).unwrap_or(0),
            _ => 0,
        };
        let this = cx.entity().downgrade();
        let repository = Select::new(
            n("setup-repository"),
            repositories.iter().map(|path| {
                SelectOption::new(
                    SharedString::from(path.clone()),
                    SharedString::from(repository_label(&self.project, path)),
                )
            }),
            chosen_repository,
        )
        .on_choose(move |index, _, cx| {
            let place = Where::Repository(repositories[index].clone());
            this.update(cx, |this, cx| this.choose_place(place, cx))
                .ok();
        });
        // The limits in words, the project's own first; one the file holds that is not offered
        // stays an option, so that an edit never changes it.
        let mut limits: Vec<u64> = LIMITS.to_vec();
        if let Some(own) = form.limit.filter(|own| !limits.contains(own)) {
            limits.push(own);
            limits.sort_unstable();
        }
        let chosen_limit = form
            .limit
            .and_then(|own| limits.iter().position(|l| *l == own))
            .map_or(0, |at| at + 1);
        let this = cx.entity().downgrade();
        let choices = limits.clone();
        let limit = Select::new(
            n("setup-limit"),
            std::iter::once(SelectOption::new("default", "The project's limit")).chain(
                limits
                    .iter()
                    .map(|l| SelectOption::new(l.to_string(), duration_said(*l))),
            ),
            chosen_limit,
        )
        .on_choose(move |index, _, cx| {
            let limit = index.checked_sub(1).map(|at| choices[at]);
            this.update(cx, |this, cx| this.choose_limit(limit, cx))
                .ok();
        });
        let (label, _, hint) = form.kind.field();
        let one = matches!(form.place, Where::Repository(_));
        let named = Field::new(
            n("setup-label-field"),
            "Label",
            boxed(n("setup-label"), Input::new(&fields.label), cx),
        );
        let label_field = div().pb(space::LG).child(match teardown {
            true => named.hint("What the removal's confirmation calls it."),
            false => named
                .optional()
                .hint("What the creation's dialog calls it; what it does when left empty."),
        });
        let teardown_fields = div()
            .pt(space::LG)
            .flex()
            .flex_col()
            .gap(space::LG)
            .when(teardown, |fields| {
                fields.child(Field::new(
                    n("setup-failure-field"),
                    "When it fails",
                    failure,
                ))
            })
            .child(checked);
        let body = div()
            .id(n("setup-form"))
            .flex()
            .flex_col()
            .child(label_field)
            .child(Field::new(n("setup-kind-field"), "What it does", kind))
            // What the kind needs unfolds as it is chosen and the rest folds away.
            .child(
                presence(
                    n("setup-value-block"),
                    form.kind != Kind::RootEntries,
                    Field::new(
                        n("setup-value-field"),
                        label,
                        boxed(n("setup-value"), Input::new(&fields.value), cx),
                    )
                    .hint(hint),
                )
                .space(space::LG),
            )
            .child(
                presence(
                    n("setup-root-note"),
                    form.kind == Kind::RootEntries,
                    div().text_detail().text_color(p.mute).child(
                        "Links into the workspace folder every top-level entry of the project \
                         folder that is not a repository, .git or .gitignore.",
                    ),
                )
                .space(space::LG),
            )
            .child(
                presence(
                    n("setup-where-block"),
                    form.kind != Kind::RootEntries,
                    div()
                        .flex()
                        .gap(space::MD)
                        .child(div().flex_1().min_w_0().child(Field::new(
                            n("setup-where-field"),
                            "Where",
                            place,
                        )))
                        .child(div().flex_1().min_w_0().child(presence(
                            n("setup-repository-block"),
                            one,
                            Field::new(n("setup-repository-field"), "Repository", repository),
                        ))),
                )
                .space(space::LG),
            )
            .child(
                presence(
                    n("setup-limit-block"),
                    form.kind.runs(),
                    Field::new(n("setup-limit-field"), "Time limit", limit)
                        .optional()
                        .hint("The project's limit when none is chosen."),
                )
                .space(space::LG),
            )
            .child(teardown_fields)
            .child(problem_line(
                match teardown {
                    true => "teardown-error",
                    false => "setup-error",
                },
                self.form_error.clone(),
                space::LG,
                cx,
            ))
            .test_support();
        modal.child(body).action(
            Button::primary(
                n("save-setup"),
                if form.number.is_some() { "Save" } else { "Add" },
            )
            .disabled(self.form.is_waiting())
            .on_click(cx.listener(|this, _, _, cx| this.save(cx))),
        )
    }
}

impl Render for SetupSection {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let teardown = self.teardown;
        let n = |text: &str| id_of(teardown, text);
        let p = palette(cx);
        if let Some(listed) = self.listed.clone() {
            let now = cx.background_executor().now();
            let reduce = cx.reduce_motion();
            // A step has no name: its words tell it from the others, and a repeat is numbered.
            let mut seen: HashMap<String, usize> = Default::default();
            let extras = self.extras.clone();
            let keyed = listed.into_iter().enumerate().map(|(index, step)| {
                // A teardown step is named by its label.
                let words = match extras.get(index).filter(|_| teardown) {
                    Some(extra) => extra.label.clone(),
                    None => said(&step),
                };
                let again = seen.entry(words.clone()).or_default();
                *again += 1;
                (format!("{words}#{again}"), (index + 1, step))
            });
            self.rows.sync(keyed, now, reduce);
        }
        let count = self.rows.len();
        let drawn: Vec<_> = self
            .rows
            .rows()
            .map(|row| (row.key.to_owned(), row.placement, row.value.clone()))
            .collect();
        let mut list = ListCard::new(n("setup-list"));
        for (key, placement, (number, step)) in drawn {
            let row = self.row(number, &step, cx);
            list = list.item(n(&format!("setup-item-{key}")), placement, row);
        }
        let empty = self.listed.as_ref().is_some_and(Vec::is_empty);
        let modal = self.modal(cx);
        let (title, sentence, none) = match teardown {
            true => (
                "Teardown",
                "Run in order when a workspace is removed, each chosen in the removal's \
                 confirmation. Drag to reorder.",
                "No step yet: removing a workspace runs nothing first. Drop the database the \
                 setup made, stop its containers, free its port.",
            ),
            false => (
                "Setup",
                "Done in order when a workspace is made. Drag to reorder.",
                "No step yet: a new workspace is a copy of the repositories alone. Copy the .env \
                 files, link what is shared, run the install.",
            ),
        };
        let section = Section::new(n("setup"), title)
            .count(count.to_string())
            .sentence(sentence)
            .action(
                Button::secondary(n("add-setup"), "New step")
                    .leading(Icon::Plus)
                    .on_click(cx.listener(|this, _, window, cx| this.open(None, window, cx))),
            )
            .child(section_blocks(
                match teardown {
                    true => "teardown-blocks",
                    false => "setup-blocks",
                },
                count > 0 || empty || self.problem.is_some(),
                space::MD,
                stack(space::MD)
                    .child(presence(n("setup-list-block"), count > 0, list).space(space::MD))
                    .child(
                        presence(
                            n("no-setup-block"),
                            empty,
                            EmptyLine::new(n("no-setup"), Icon::Folder, none),
                        )
                        .space(space::MD),
                    )
                    .child(problem_line(
                        match teardown {
                            true => "teardown-problem",
                            false => "setup-problem",
                        },
                        self.problem.clone(),
                        space::MD,
                        cx,
                    )),
            ));
        div()
            .text_color(p.text)
            .child(section)
            .child(modal)
            .child(self.confirm(cx))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_form_makes_each_kind_of_step_where_it_is_done() {
        let each = Where::EachRepository;
        let copy = step_from(Kind::Copy, ".env, .env.*", &each, None).unwrap();
        assert_eq!(copy.copy, Some(vec![".env".into(), ".env.*".into()]));
        assert!(copy.for_each_repository);
        let run = step_from(
            Kind::Run,
            "npm ci",
            &Where::Repository("web".into()),
            Some(60),
        )
        .unwrap();
        assert_eq!(
            (
                run.run.as_deref(),
                run.repository.as_deref(),
                run.time_limit
            ),
            (Some("npm ci"), Some("web"), Some(60))
        );
        let root = step_from(Kind::RootEntries, "", &each, Some(5)).unwrap();
        assert_eq!(root.root_entries, Some(true));
        assert!(!root.for_each_repository && root.time_limit.is_none());
        let link = step_from(Kind::Link, "node_modules", &Where::Workspace, Some(9)).unwrap();
        assert_eq!(link.time_limit, None, "a link takes no time limit");
    }

    #[test]
    fn a_step_reads_back_from_the_daemon_s_list_and_is_said_in_words() {
        let step =
            step_of(&json!({"number": 2, "copy": [".env"], "for_each_repository": true})).unwrap();
        assert_eq!(said(&step), "Copy .env · in each repository, leaves first");
        let task = step_of(&json!({"number": 1, "task": "build", "time_limit": 30})).unwrap();
        assert_eq!(
            said(&task),
            "Run the task build · where the task says · stops after 30 s"
        );
    }

    #[test]
    fn a_time_limit_is_said_as_a_duration() {
        assert_eq!(duration_said(30), "30 s");
        assert_eq!(duration_said(90), "90 s");
        assert_eq!(duration_said(600), "10 min");
        assert_eq!(duration_said(3600), "1 h");
        assert_eq!(duration_said(7200), "2 h");
    }
}
