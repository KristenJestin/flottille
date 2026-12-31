//! A project's tasks (`docs/projects.md`, "Tasks"): its named command lines. The "Tasks" section
//! of its Settings adds, edits and removes them; on the project page a place's ▶ runs one there,
//! and each place lists the task runs going on in it, the user's and its agents', each opening
//! its output, live, in the run drawer. The window writes
//! nothing itself: every change and every run is the daemon's (`task.*`, `run.*`).

use std::cell::Cell;
use std::collections::HashMap;
use std::time::Duration;

use flottille_core::params::{ParamKind, TaskParam};
use gpui_design_system::drawer::Closed;
use gpui_design_system::motion::PANEL;
use gpui_design_system::{
    Button, ChipOption, ChipPicker, Confirm, Drawer, EmptyLine, Field, Icon, LabelledLine,
    ListCard, ListRow, Listing, Menu, Modal, RadioChoices, Section, Select, SelectOption, Switch,
    Toast, fade, palette, presence, space, toast,
};
use gpui_kit::base::input::{Input, InputEvent, InputState};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, ElementId, Entity, Focusable as _,
    InteractiveElement, IntoElement, ParentElement, Render, SharedString, Styled, Subscription,
    Task, TestSupportExt as _, Window, div, px,
};
use serde_json::{Map, Value, json};

use crate::a11y::Told as _;
use crate::actions::{Command, RunAct, RunAnswer, RunFrom};
use crate::commands::{
    boxed, boxed_short, line_field, menu_of, optional_line, perform_later, problem_line,
    section_blocks, spaced, stack,
};
use crate::design::Scale as _;
use crate::opening::{For, Opened, Unread, said_opening};
use crate::project::{only_at_root, repository_label};
use crate::runs::{CommandList, CommandOutput, CommandPanel, CommandRow, Watch};

/// How often the project page reads its runs again while one runs or its output is open.
const RUNS_EVERY: Duration = Duration::from_secs(1);

/// A task as the daemon lists it (`docs/protocol.md`, "The task methods").
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TaskInfo {
    pub name: String,
    pub line: String,
    /// Where it runs; the place's top when none.
    pub repository: Option<String>,
    pub serve: bool,
    pub check: bool,
    pub read_only: bool,
    pub ask_before_running: bool,
    /// A run of it that Flottille's stop interrupted starts again at its next start.
    pub restart_after_stop: bool,
    /// When a run of it is ready, and the text, address or line that says it.
    pub ready: Option<(ReadyKind, String)>,
    /// The text a line of a ready run's output holds once it is down, its process still running.
    pub down: Option<String>,
    /// Where a run of it answers: an address, or a line that prints it.
    pub url: Option<(AddressKind, String)>,
    /// The services of the machine it needs, started first.
    pub needs: Vec<String>,
    /// Its parameters, whose values a run asks first.
    pub params: Vec<TaskParam>,
    /// The served tasks a run of it restarts once it exits with 0 (`then.restart`).
    pub restart: Vec<String>,
}

/// How a task says it is ready (`docs/projects.md`, "Tasks").
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReadyKind {
    Line,
    Url,
    Command,
}

impl ReadyKind {
    pub const ALL: [ReadyKind; 3] = [ReadyKind::Line, ReadyKind::Url, ReadyKind::Command];

    /// Its key in the file and the protocol.
    pub fn key(self) -> &'static str {
        match self {
            ReadyKind::Line => "line",
            ReadyKind::Url => "url",
            ReadyKind::Command => "command",
        }
    }

    fn choice(self) -> (&'static str, &'static str) {
        match self {
            ReadyKind::Line => (
                "A line of its output",
                "Ready once a line it prints holds a text.",
            ),
            ReadyKind::Url => (
                "An address answers",
                "Ready once a request to it is answered.",
            ),
            ReadyKind::Command => ("A command succeeds", "Ready once a line exits with 0."),
        }
    }

    /// The field's label, its placeholder and its hint.
    pub(crate) fn field(self) -> (&'static str, &'static str, &'static str) {
        match self {
            ReadyKind::Line => (
                "Text in its output",
                "ready in",
                "Plain text, no pattern. For example: ready in",
            ),
            ReadyKind::Url => (
                "Address",
                "{url}/health",
                "Tried every second. For example: {url}/health, or http://localhost:5173",
            ),
            ReadyKind::Command => (
                "Command line",
                "pg_isready -h localhost",
                "Run every second in its folder, never through a shell. For example: \
                 pg_isready -h localhost",
            ),
        }
    }
}

/// How a task says where it answers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AddressKind {
    Address,
    Command,
}

impl AddressKind {
    pub const ALL: [AddressKind; 2] = [AddressKind::Address, AddressKind::Command];

    fn key(self) -> &'static str {
        match self {
            AddressKind::Address => "address",
            AddressKind::Command => "command",
        }
    }

    /// `service`: a service of the machine, which has no workspace.
    fn choice(self, service: bool) -> (&'static str, &'static str) {
        match (self, service) {
            (AddressKind::Address, false) => {
                ("An address", "The same for every run, or templated.")
            }
            (AddressKind::Address, true) => ("An address", "Where it answers."),
            (AddressKind::Command, false) => (
                "A command prints it",
                "For an address given by a tool, per workspace.",
            ),
            (AddressKind::Command, true) => {
                ("A command prints it", "For an address given by a tool.")
            }
        }
    }

    fn field(self, service: bool) -> (&'static str, &'static str, &'static str) {
        match self {
            AddressKind::Address if service => (
                "Address",
                "http://localhost:3001",
                "For example: http://localhost:3001",
            ),
            AddressKind::Address => (
                "Address",
                "https://{workspace}.app.localhost",
                "For example: https://{workspace}.app.localhost",
            ),
            AddressKind::Command => (
                "Command line",
                "portless get web",
                "Run once as it starts; its first line is the address. For example: portless \
                 get web",
            ),
        }
    }
}

impl TaskInfo {
    pub fn of(value: &Value) -> Self {
        let text = |key: &str| value[key].as_str().unwrap_or_default().to_owned();
        Self {
            name: text("name"),
            line: text("line"),
            repository: value["repository"].as_str().map(str::to_owned),
            serve: value["serve"] == true,
            check: value["check"] == true,
            read_only: value["read_only"] == true,
            ask_before_running: value["ask_before_running"] == true,
            restart_after_stop: value["restart_after_stop"] == true,
            ready: ReadyKind::ALL.into_iter().find_map(|kind| {
                value["ready"][kind.key()]
                    .as_str()
                    .map(|text| (kind, text.to_owned()))
            }),
            down: value["down"]["line"].as_str().map(str::to_owned),
            url: match &value["url"] {
                Value::String(url) => Some((AddressKind::Address, url.clone())),
                url => url["command"]
                    .as_str()
                    .map(|line| (AddressKind::Command, line.to_owned())),
            },
            needs: names_of(&value["needs"]),
            params: serde_json::from_value(value["params"].clone()).unwrap_or_default(),
            restart: names_of(&value["then"]["restart"]),
        }
    }

    /// What it is, in a few words: where it runs and its flags.
    pub fn notes(&self) -> String {
        let mut notes = Vec::new();
        if let Some(repository) = &self.repository {
            notes.push(format!("in {repository}"));
        }
        for (set, note) in [
            (self.serve, "keeps running"),
            (self.check, "a check"),
            (self.read_only, "changes nothing"),
            (self.ask_before_running, "judged each time an agent runs it"),
            (
                self.restart_after_stop,
                "started again after Flottille restarts",
            ),
        ] {
            if set {
                notes.push(note.to_owned());
            }
        }
        notes.join(" · ")
    }
}

/// A list of names as the daemon gives it.
pub(crate) fn names_of(value: &Value) -> Vec<String> {
    value
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|name| name.as_str().map(str::to_owned))
        .collect()
}

/// The flags of a task, as the form switches them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Flag {
    Serve,
    Check,
    ReadOnly,
    AskBeforeRunning,
    RestartAfterStop,
}

impl Flag {
    pub const ALL: [Flag; 5] = [
        Flag::ReadOnly,
        Flag::Check,
        Flag::Serve,
        Flag::AskBeforeRunning,
        Flag::RestartAfterStop,
    ];

    /// The three kinds of task, what "What it is" offers; asking first is not one of them.
    pub const KINDS: [Flag; 3] = [Flag::ReadOnly, Flag::Check, Flag::Serve];

    fn key(self) -> &'static str {
        match self {
            Flag::Serve => "serve",
            Flag::Check => "check",
            Flag::ReadOnly => "read_only",
            Flag::AskBeforeRunning => "ask_before_running",
            Flag::RestartAfterStop => "restart_after_stop",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Flag::Serve => "A server",
            Flag::Check => "A check (tests, lint)",
            Flag::ReadOnly => "Changes nothing",
            Flag::AskBeforeRunning => "Ask before each run",
            Flag::RestartAfterStop => "Start again after Flottille restarts",
        }
    }

    pub fn hint(self) -> &'static str {
        match self {
            Flag::Serve => "Listed under Runs until it is stopped.",
            Flag::Check => "Its result is told to the agent that ran it.",
            Flag::ReadOnly => "Agents run it without asking, even in main.",
            Flag::AskBeforeRunning => {
                "Each run by an agent waits for you, or for the judge in Auto."
            }
            Flag::RestartAfterStop => {
                "A run Flottille's stop or an update ended runs again, for whoever started it."
            }
        }
    }

    /// The tag a row shows for it.
    fn tag(self) -> &'static str {
        match self {
            Flag::Serve => "server",
            Flag::Check => "check",
            Flag::ReadOnly => "read-only",
            Flag::AskBeforeRunning => "asks",
            Flag::RestartAfterStop => "starts again",
        }
    }

    pub fn key_of(self) -> &'static str {
        self.key()
    }

    fn of(self, info: &TaskInfo) -> bool {
        match self {
            Flag::Serve => info.serve,
            Flag::Check => info.check,
            Flag::ReadOnly => info.read_only,
            Flag::AskBeforeRunning => info.ask_before_running,
            Flag::RestartAfterStop => info.restart_after_stop,
        }
    }
}

struct Fields {
    name: Entity<InputState>,
    line: Entity<InputState>,
    /// What the picker of needs searches the services with.
    needs: Entity<InputState>,
    /// What the picker of the served tasks it restarts searches them with.
    restart: Entity<InputState>,
    ready: ReadyFields,
    /// The text that says a ready run is down: offered while it says when it is ready.
    down: Entity<InputState>,
    /// The fields of the parameter being added or changed.
    param: ParamFields,
}

/// The fields of a parameter's form, under the task's parameters.
struct ParamFields {
    name: Entity<InputState>,
    pattern: Entity<InputState>,
    /// A choice's values, separated by commas.
    values: Entity<InputState>,
    position: Entity<InputState>,
    flag: Entity<InputState>,
}

/// What the parameter's form chose besides its fields.
#[derive(Clone, Copy, Debug, PartialEq)]
struct ParamChoices {
    kind: ParamKind,
    /// Its value follows a flag, rather than standing at a position.
    flag: bool,
    optional: bool,
}

impl Default for ParamChoices {
    fn default() -> Self {
        Self {
            kind: ParamKind::String,
            flag: false,
            optional: false,
        }
    }
}

/// The kinds of parameter, in the order the form offers them.
const PARAM_KINDS: [ParamKind; 3] = [ParamKind::String, ParamKind::Boolean, ParamKind::Choice];

/// The fields of when a run is ready and where it answers, one for each kind of ready and of
/// address: a kind keeps what was typed for it. A task's form and a service's share them.
pub(crate) struct ReadyFields {
    pub ready: [Entity<InputState>; 3],
    pub url: [Entity<InputState>; 2],
    /// The kinds last chosen: drawn while their choice folds away after its switch is turned
    /// off, and chosen again when it is turned back on.
    last: Cell<(ReadyKind, AddressKind)>,
}

impl ReadyFields {
    pub fn new(service: bool, window: &mut Window, cx: &mut App) -> Self {
        Self {
            ready: ReadyKind::ALL.map(|kind| line_field(kind.field().1, window, cx)),
            url: AddressKind::ALL.map(|kind| line_field(kind.field(service).1, window, cx)),
            last: Cell::new((ReadyKind::ALL[0], AddressKind::ALL[0])),
        }
    }

    pub fn inputs(&self) -> impl Iterator<Item = &Entity<InputState>> {
        self.ready.iter().chain(&self.url)
    }

    /// Fills each field with what `ready` and `url` say, and empties the others.
    pub fn fill(
        &self,
        ready: &Option<(ReadyKind, String)>,
        url: &Option<(AddressKind, String)>,
        window: &mut Window,
        cx: &mut App,
    ) {
        self.last.set((
            ready.as_ref().map_or(ReadyKind::ALL[0], |(kind, _)| *kind),
            url.as_ref().map_or(AddressKind::ALL[0], |(kind, _)| *kind),
        ));
        for (at, field) in self.ready.iter().enumerate() {
            let text = match ready {
                Some((kind, text)) if ready_at(*kind) == at => text.clone(),
                _ => String::new(),
            };
            field.update(cx, |f, cx| f.set_value(text, window, cx));
        }
        for (at, field) in self.url.iter().enumerate() {
            let text = match url {
                Some((kind, text)) if url_at(*kind) == at => text.clone(),
                _ => String::new(),
            };
            field.update(cx, |f, cx| f.set_value(text, window, cx));
        }
    }

    /// `ready` and `url` as a write gives them. None is `""`: the link drops a `null`, which
    /// would leave it as it was.
    pub fn params(
        &self,
        ready: Option<ReadyKind>,
        url: Option<AddressKind>,
        cx: &App,
    ) -> (Value, Value) {
        let value = |field: &Entity<InputState>| field.read(cx).value().trim().to_owned();
        let ready = match ready {
            Some(kind) => json!({kind.key(): value(&self.ready[ready_at(kind)])}),
            None => "".into(),
        };
        let url = match url {
            Some(AddressKind::Address) => value(&self.url[0]).into(),
            Some(AddressKind::Command) => json!({"command": value(&self.url[1])}),
            None => "".into(),
        };
        (ready, url)
    }
}

fn ready_at(kind: ReadyKind) -> usize {
    ReadyKind::ALL.iter().position(|k| *k == kind).unwrap_or(0)
}

fn url_at(kind: AddressKind) -> usize {
    AddressKind::ALL
        .iter()
        .position(|k| *k == kind)
        .unwrap_or(0)
}

/// What a write was, for the toast its answer says.
#[derive(Clone, Debug, PartialEq)]
pub enum Writing {
    Added(String),
    Saved(String),
    Removed(String),
    /// The task and the project it goes to.
    Copied(String, String),
}

impl Writing {
    /// What says it was refused, in a toast: no form is there to say it.
    pub fn refused(&self) -> String {
        match self {
            Writing::Added(name) => format!("The task {name} was not added"),
            Writing::Saved(name) => format!("The task {name} was not saved"),
            Writing::Removed(name) => format!("The task {name} was not removed"),
            Writing::Copied(name, to) => format!("Task {name} was not copied to {to}"),
        }
    }
}

/// The "Tasks" section of the project's Settings.
pub struct TasksSection {
    shell: crate::commands::ShellOf,
    project: String,
    listed: Option<Vec<TaskInfo>>,
    /// The rows as drawn: a removed task folds away before it is gone.
    rows: Listing<TaskInfo>,
    menus: HashMap<String, Entity<Menu>>,
    /// The project's repositories, where a task may run.
    repositories: Vec<String>,
    /// Why the list cannot be read.
    problem: Option<SharedString>,
    /// The form, open on a new task (`None`) or the one named.
    form: Opened<Option<String>>,
    /// The tasks saved and not read again, on which Edit waits.
    unread: Unread,
    /// The flags and the repository the form shows.
    flags: TaskInfo,
    fields: Option<Fields>,
    /// The services of the machine, which a task may need, each with its command line, or why
    /// they cannot be read; `None` until the daemon has said.
    services: Option<Result<Vec<(String, String)>, String>>,
    form_error: Option<SharedString>,
    confirming: Option<String>,
    /// What the confirmation names, kept while it fades away.
    asked: String,
    /// The "Copy to…" dialog.
    copying: Opened,
    /// What the dialog names, kept while it fades away.
    copy_of: String,
    /// The task's parameters as drawn: one added unfolds, one removed folds away.
    param_rows: Listing<TaskParam>,
    /// The parameter's form is open: on a new one (`Some(None)`) or the one at that index.
    param_editing: Option<Option<usize>>,
    param: ParamChoices,
    /// Why the parameter cannot be kept as it is.
    param_error: Option<SharedString>,
    _subscriptions: Vec<Subscription>,
}

impl TasksSection {
    pub fn new(shell: crate::commands::ShellOf, project: String) -> Self {
        let unread = Unread::of(&shell, format!("{project}/tasks"));
        Self {
            shell,
            project,
            listed: None,
            rows: Listing::default(),
            menus: HashMap::new(),
            repositories: Vec::new(),
            problem: None,
            form: Opened::default(),
            unread,
            flags: TaskInfo::default(),
            fields: None,
            services: None,
            form_error: None,
            confirming: None,
            asked: String::new(),
            copying: Opened::default(),
            copy_of: String::new(),
            param_rows: Listing::default(),
            param_editing: None,
            param: ParamChoices::default(),
            param_error: None,
            _subscriptions: Vec::new(),
        }
    }

    /// The tasks as last listed; `None` until the daemon has said.
    pub fn tasks(&self) -> Option<&[TaskInfo]> {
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

    pub fn name_field(&self) -> Option<&Entity<InputState>> {
        self.fields.as_ref().map(|f| &f.name)
    }

    pub fn line_field(&self) -> Option<&Entity<InputState>> {
        self.fields.as_ref().map(|f| &f.line)
    }

    /// The field of a kind of ready.
    pub fn ready_field(&self, kind: ReadyKind) -> Option<&Entity<InputState>> {
        self.fields.as_ref().map(|f| &f.ready.ready[ready_at(kind)])
    }

    /// The field of the text that says a ready run is down.
    pub fn down_field(&self) -> Option<&Entity<InputState>> {
        self.fields.as_ref().map(|f| &f.down)
    }

    /// The field of a kind of address.
    pub fn url_field(&self, kind: AddressKind) -> Option<&Entity<InputState>> {
        self.fields.as_ref().map(|f| &f.ready.url[url_at(kind)])
    }

    /// The services the form says the task needs.
    pub fn needs(&self) -> &[String] {
        &self.flags.needs
    }

    /// The services of the machine the daemon listed, each with its command line, which the form
    /// offers, or why it could not.
    pub fn set_services(
        &mut self,
        services: Result<Vec<(String, String)>, String>,
        cx: &mut Context<Self>,
    ) {
        if self.services.as_ref() != Some(&services) {
            self.services = Some(services);
            cx.notify();
        }
    }

    /// The field the picker of needs searches the services with.
    pub fn needs_field(&self) -> Option<&Entity<InputState>> {
        self.fields.as_ref().map(|f| &f.needs)
    }

    /// The services the task needs, as the picker gives them: in the order they were added.
    pub fn set_needs(&mut self, needs: Vec<String>, cx: &mut Context<Self>) {
        self.flags.needs = needs;
        cx.notify();
    }

    /// The served tasks the form says the task restarts once it succeeds.
    pub fn restart(&self) -> &[String] {
        &self.flags.restart
    }

    /// The field the picker of the served tasks it restarts searches them with.
    pub fn restart_field(&self) -> Option<&Entity<InputState>> {
        self.fields.as_ref().map(|f| &f.restart)
    }

    /// The served tasks it restarts, as the picker gives them: in the order they were added.
    pub fn set_restart(&mut self, restart: Vec<String>, cx: &mut Context<Self>) {
        self.flags.restart = restart;
        cx.notify();
    }

    /// The kind of ready the form says, none when it says nothing.
    pub fn ready_kind(&self) -> Option<ReadyKind> {
        self.flags.ready.as_ref().map(|(kind, _)| *kind)
    }

    /// Says when the task is ready, or not.
    pub fn choose_ready(&mut self, kind: Option<ReadyKind>, cx: &mut Context<Self>) {
        self.flags.ready = kind.map(|kind| (kind, String::new()));
        self.form_error = None;
        cx.notify();
    }

    /// Says where the task answers, or not.
    pub fn choose_url(&mut self, kind: Option<AddressKind>, cx: &mut Context<Self>) {
        self.flags.url = kind.map(|kind| (kind, String::new()));
        self.form_error = None;
        cx.notify();
    }

    pub fn is_confirming(&self) -> bool {
        self.confirming.is_some()
    }

    /// Where the form runs the task: a repository, or the place's folder.
    pub fn repository(&self) -> Option<&str> {
        self.flags.repository.as_deref()
    }

    pub fn set_repositories(&mut self, repositories: Vec<String>, cx: &mut Context<Self>) {
        if self.repositories != repositories {
            self.repositories = repositories;
            cx.notify();
        }
    }

    /// Runs the task in `repository`, or in the place's folder.
    pub fn choose_repository(&mut self, repository: Option<String>, cx: &mut Context<Self>) {
        self.flags.repository = repository;
        cx.notify();
    }

    /// Asks the daemon for the list.
    pub fn read(&self, cx: &mut Context<Self>) {
        let project = self.project.clone();
        perform_later(&self.shell, Command::Tasks { project }, cx);
    }

    /// The daemon's list.
    pub fn listed(
        &mut self,
        read: u64,
        listed: Result<Vec<TaskInfo>, String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.unread.is_old(read) {
            return;
        }
        let known = listed.is_ok();
        match listed {
            Ok(list) => {
                self.problem = None;
                if self.listed.as_ref() != Some(&list) {
                    self.listed = Some(list);
                }
            }
            Err(why) => self.problem = Some(why.into()),
        }
        if known && let Some([name, _]) = self.unread.read(read, cx) {
            self.edit(&name, window, cx);
        }
        cx.notify();
    }

    fn fields(&mut self, window: &mut Window, cx: &mut Context<Self>) -> &Fields {
        if self.fields.is_none() {
            let name = line_field("test", window, cx);
            let line = line_field("pnpm test", window, cx);
            let needs = line_field("Add a service…", window, cx);
            let restart = line_field("Add a server…", window, cx);
            let ready = ReadyFields::new(false, window, cx);
            let down = line_field(DOWN_FIELD.1, window, cx);
            let param = ParamFields {
                name: line_field("scenario", window, cx),
                pattern: line_field("^[a-z0-9-]{1,40}$", window, cx),
                values: line_field("login, checkout", window, cx),
                position: line_field("1", window, cx),
                flag: line_field("--scenario", window, cx),
            };
            // Typing clears what a refusal said.
            for input in [&name, &line, &down].into_iter().chain(ready.inputs()) {
                self._subscriptions
                    .push(cx.subscribe(input, |this, _, event, cx| {
                        if matches!(event, InputEvent::Change) && this.form_error.take().is_some() {
                            cx.notify();
                        }
                    }));
            }
            for input in [
                &param.name,
                &param.pattern,
                &param.values,
                &param.position,
                &param.flag,
            ] {
                self._subscriptions
                    .push(cx.subscribe(input, |this, _, event, cx| {
                        if matches!(event, InputEvent::Change) && this.param_error.take().is_some()
                        {
                            cx.notify();
                        }
                    }));
            }
            self.fields = Some(Fields {
                name,
                line,
                needs,
                restart,
                ready,
                down,
                param,
            });
        }
        self.fields.as_ref().expect("made above")
    }

    /// "Edit" on a task. One whose save is not read again yet opens once it is: filled with what
    /// it was, it would be saved back so.
    pub fn edit(&mut self, name: &str, window: &mut Window, cx: &mut Context<Self>) {
        if self.unread.waits(name, cx) {
            self.read(cx);
            return;
        }
        let mut listed = self.listed.iter().flatten();
        if let Some(info) = listed.find(|task| task.name == name).cloned() {
            self.open(Some(&info), window, cx);
        }
    }

    /// "New task", or "Edit" on one: the form, filled with it.
    pub fn open(&mut self, info: Option<&TaskInfo>, window: &mut Window, cx: &mut Context<Self>) {
        self.fields(window, cx);
        let fields = self.fields.as_ref().expect("made above");
        let (name, line) = (fields.name.clone(), fields.line.clone());
        let shown = info.cloned().unwrap_or_default();
        name.update(cx, |f, cx| f.set_value(shown.name.clone(), window, cx));
        line.update(cx, |f, cx| f.set_value(shown.line.clone(), window, cx));
        fields.ready.fill(&shown.ready, &shown.url, window, cx);
        let down = shown.down.clone().unwrap_or_default();
        fields
            .down
            .update(cx, |f, cx| f.set_value(down, window, cx));
        fields.needs.update(cx, |f, cx| f.set_value("", window, cx));
        fields
            .restart
            .update(cx, |f, cx| f.set_value("", window, cx));
        // The services a task may need: the file is the user's to edit by hand too.
        perform_later(&self.shell, Command::Services, cx);
        self.flags = shown;
        self.form.open(info.map(|info| info.name.clone()));
        self.unread.forget(cx);
        self.form_error = None;
        self.param_editing = None;
        self.param_error = None;
        let focus = if info.is_some() { line } else { name }
            .read(cx)
            .focus_handle(cx);
        window.focus(&focus, cx);
        cx.notify();
    }

    pub fn close(&mut self, cx: &mut Context<Self>) {
        self.form.close();
        self.form_error = None;
        cx.notify();
    }

    pub fn toggle(&mut self, flag: Flag, cx: &mut Context<Self>) {
        let on = !flag.of(&self.flags);
        match flag {
            Flag::Serve => self.flags.serve = on,
            Flag::Check => self.flags.check = on,
            Flag::ReadOnly => self.flags.read_only = on,
            Flag::AskBeforeRunning => self.flags.ask_before_running = on,
            Flag::RestartAfterStop => self.flags.restart_after_stop = on,
        }
        cx.notify();
    }

    fn write(
        &mut self,
        method: &'static str,
        params: Value,
        asked: For<Writing>,
        cx: &mut Context<Self>,
    ) {
        self.form_error = None;
        self.problem = None;
        let command = Command::TaskWrite {
            project: self.project.clone(),
            method,
            params,
            asked,
        };
        perform_later(&self.shell, command, cx);
        cx.notify();
    }

    /// Saves the form: a new task, or the one being edited.
    pub fn save(&mut self, cx: &mut Context<Self>) {
        let Some(original) = self.form.on().cloned() else {
            return;
        };
        let Some(fields) = &self.fields else {
            return;
        };
        let value = |field: &Entity<InputState>| field.read(cx).value().trim().to_owned();
        let name = original.clone().unwrap_or_else(|| value(&fields.name));
        let mut params = json!({
            "project": self.project,
            "name": name,
            "line": value(&fields.line),
            // `""` is the place's folder: the link drops a `null`, which would leave the task
            // where it was.
            "repository": self.flags.repository.as_deref().unwrap_or_default(),
        });
        for flag in Flag::ALL {
            params[flag.key()] = flag.of(&self.flags).into();
        }
        let url = self.flags.url.as_ref().map(|(kind, _)| *kind);
        (params["ready"], params["url"]) = fields.ready.params(self.ready_kind(), url, cx);
        // Only beside a ready; none is `""`, as for `ready`.
        let down = value(&fields.down);
        params["down"] = match self.ready_kind().is_some() && !down.is_empty() {
            true => json!({"line": down}),
            false => "".into(),
        };
        params["needs"] = json!(self.flags.needs);
        // None is `""`, as for `ready`: the link drops a `null`.
        params["then"] = match self.flags.restart.is_empty() {
            true => "".into(),
            false => json!({"restart": self.flags.restart}),
        };
        params["params"] = json!(self.flags.params);
        let (method, writing) = match original {
            Some(_) => ("task.edit", Writing::Saved(name)),
            None => ("task.add", Writing::Added(name)),
        };
        let asked = self.form.ask(writing);
        if let Writing::Saved(name) = &asked.what {
            self.unread.saving(name, name, &asked, cx);
        }
        self.write(method, params, asked, cx);
    }

    /// The parameters the form says the task has.
    pub fn params(&self) -> &[TaskParam] {
        &self.flags.params
    }

    /// Whether the parameter's form is open.
    pub fn is_editing_param(&self) -> bool {
        self.param_editing.is_some()
    }

    /// Why the parameter cannot be kept, said under its form.
    pub fn param_error(&self) -> Option<&str> {
        self.param_error.as_deref()
    }

    /// A field of the parameter's form: `name`, `pattern`, `values`, `position` or `flag`.
    pub fn param_field(&self, which: &str) -> Option<&Entity<InputState>> {
        let fields = &self.fields.as_ref()?.param;
        Some(match which {
            "name" => &fields.name,
            "pattern" => &fields.pattern,
            "values" => &fields.values,
            "position" => &fields.position,
            "flag" => &fields.flag,
            _ => return None,
        })
    }

    /// "Add a parameter", or a click on one: its form, filled with it.
    pub fn open_param(&mut self, at: Option<usize>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(fields) = &self.fields else {
            return;
        };
        let param = at.and_then(|at| self.flags.params.get(at).cloned());
        let text = |param: &Option<TaskParam>, of: fn(&TaskParam) -> String| {
            param.as_ref().map(of).unwrap_or_default()
        };
        for (field, value) in [
            (&fields.param.name, text(&param, |p| p.name.clone())),
            (
                &fields.param.pattern,
                text(&param, |p| p.pattern.clone().unwrap_or_default()),
            ),
            (&fields.param.values, text(&param, |p| p.values.join(", "))),
            (
                &fields.param.position,
                text(&param, |p| {
                    p.position.map(|n| n.to_string()).unwrap_or_default()
                }),
            ),
            (
                &fields.param.flag,
                text(&param, |p| p.flag.clone().unwrap_or_default()),
            ),
        ] {
            field.update(cx, |f, cx| f.set_value(value, window, cx));
        }
        self.param = param
            .as_ref()
            .map_or_else(ParamChoices::default, |param| ParamChoices {
                kind: param.kind,
                flag: param.flag.is_some(),
                optional: param.optional,
            });
        self.param_editing = Some(at);
        self.param_error = None;
        let focus = fields.param.name.read(cx).focus_handle(cx);
        window.focus(&focus, cx);
        cx.notify();
    }

    pub fn close_param(&mut self, cx: &mut Context<Self>) {
        self.param_editing = None;
        self.param_error = None;
        cx.notify();
    }

    pub fn choose_param_kind(&mut self, kind: ParamKind, cx: &mut Context<Self>) {
        self.param.kind = kind;
        self.param_error = None;
        cx.notify();
    }

    /// Its value follows a flag (`true`) or stands at a position.
    pub fn choose_param_flag(&mut self, flag: bool, cx: &mut Context<Self>) {
        self.param.flag = flag;
        self.param_error = None;
        cx.notify();
    }

    pub fn toggle_param_optional(&mut self, cx: &mut Context<Self>) {
        self.param.optional = !self.param.optional;
        cx.notify();
    }

    /// Keeps the parameter of the form among the task's, checked with the others as the file
    /// would be; what is wrong is said under the form. The task is written by its Save.
    pub fn keep_param(&mut self, cx: &mut Context<Self>) {
        let (Some(at), Some(fields)) = (self.param_editing, &self.fields) else {
            return;
        };
        let value = |field: &Entity<InputState>| field.read(cx).value().trim().to_owned();
        let choices = self.param;
        let flagged = choices.flag || choices.kind == ParamKind::Boolean;
        let position = match flagged {
            true => None,
            false => match value(&fields.param.position).parse::<u32>() {
                Ok(position) => Some(position),
                Err(_) => {
                    self.param_error =
                        Some("The position is a number: 1 is the first argument.".into());
                    cx.notify();
                    return;
                }
            },
        };
        let param = TaskParam {
            name: value(&fields.param.name),
            kind: choices.kind,
            pattern: (choices.kind == ParamKind::String).then(|| value(&fields.param.pattern)),
            values: match choices.kind {
                ParamKind::Choice => value(&fields.param.values)
                    .split(',')
                    .map(|value| value.trim().to_owned())
                    .filter(|value| !value.is_empty())
                    .collect(),
                _ => Vec::new(),
            },
            position,
            flag: flagged.then(|| value(&fields.param.flag)),
            optional: choices.optional && choices.kind != ParamKind::Boolean,
        };
        let mut params = self.flags.params.clone();
        match at {
            Some(at) if at < params.len() => params[at] = param,
            _ => params.push(param),
        }
        if let Err(why) = flottille_core::params::check(&params) {
            // `.params[1].pattern: needs …`: what is wrong, for the form of one.
            let why = why.split_once(": ").map_or(why.as_str(), |(_, why)| why);
            self.param_error = Some(crate::run_params::capital(why).into());
            cx.notify();
            return;
        }
        self.flags.params = params;
        self.close_param(cx);
    }

    /// Takes the parameter being changed out of the task's.
    pub fn remove_param(&mut self, cx: &mut Context<Self>) {
        if let Some(Some(at)) = self.param_editing
            && at < self.flags.params.len()
        {
            self.flags.params.remove(at);
        }
        self.close_param(cx);
    }

    /// The task's parameters, each a row a click edits, and the form of the one being added or
    /// changed, which unfolds under them.
    fn params_section(&mut self, cx: &mut Context<Self>) -> Section {
        let now = cx.background_executor().now();
        let reduce = cx.reduce_motion();
        let params = self.flags.params.clone();
        self.param_rows.sync(
            params.into_iter().map(|param| (param.name.clone(), param)),
            now,
            reduce,
        );
        let drawn: Vec<_> = self
            .param_rows
            .rows()
            .map(|row| (row.key.to_owned(), row.placement, row.value.clone()))
            .collect();
        let mut list = ListCard::new("task-params-list");
        for (key, placement, param) in drawn {
            let at = self.flags.params.iter().position(|p| p.name == key);
            let row = ListRow::new(
                ElementId::Name(format!("task-param-{key}").into()),
                SharedString::from(key.clone()),
            )
            .mono()
            .line(SharedString::from(param.bounds()))
            .on_click(cx.listener(move |this, _, window, cx| {
                if let Some(at) = at {
                    this.open_param(Some(at), window, cx);
                }
            }));
            list = list.item(
                ElementId::Name(format!("task-param-item-{key}").into()),
                placement,
                row,
            );
        }
        let count = self.param_rows.len();
        let open = self.param_editing.is_some();
        let form = self.param_form(cx);
        Section::new("task-section-params", "Parameters")
            .sentence(
                "Values a run asks for, each put after the line as whole arguments, never                  through a shell.",
            )
            .child(
                stack(space::MD)
                    .child(presence("task-params-block", count > 0, list).space(space::MD))
                    .child(
                        presence(
                            "task-param-add-block",
                            !open,
                            spaced(
                                space::MD,
                                Button::secondary("task-param-add", "New parameter")
                                    .leading(Icon::Plus)
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.open_param(None, window, cx)
                                    })),
                            ),
                        )
                        .space(space::MD),
                    )
                    .child(presence("task-param-form-block", open, form).space(space::MD)),
            )
    }

    /// The form of one parameter: its name, its kind and bounds, where its value goes.
    fn param_form(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some(fields) = &self.fields else {
            return div().into_any_element();
        };
        let fields = &fields.param;
        let choices = self.param;
        let field = |id: &'static str, label: &'static str, hint: &'static str, input, short| {
            let boxed = match short {
                true => boxed_short(id, Input::new(input), cx).into_any_element(),
                false => boxed(id, Input::new(input), cx).into_any_element(),
            };
            Field::new(ElementId::Name(format!("{id}-field").into()), label, boxed).hint(hint)
        };
        let this = cx.entity().downgrade();
        let kind = RadioChoices::new("task-param-kind", "Its value")
            .choice("string", "Text", "Matching a pattern you give.")
            .choice("boolean", "Yes or no", "A flag present or not.")
            .choice("choice", "One of a list", "One of the values you name.")
            .chosen(
                PARAM_KINDS
                    .iter()
                    .position(|k| *k == choices.kind)
                    .unwrap_or(0),
            )
            .on_choose(move |index, _, cx| {
                this.update(cx, |this, cx| {
                    this.choose_param_kind(PARAM_KINDS[index], cx)
                })
                .ok();
            });
        let this = cx.entity().downgrade();
        let place = RadioChoices::new("task-param-where", "Where its value goes")
            .choice("position", "An argument", "The Nth after the line.")
            .choice("flag", "After a flag", "--from <value>.")
            .chosen(usize::from(choices.flag))
            .on_choose(move |index, _, cx| {
                this.update(cx, |this, cx| this.choose_param_flag(index == 1, cx))
                    .ok();
            });
        let boolean = choices.kind == ParamKind::Boolean;
        let flagged = choices.flag || boolean;
        let editing = matches!(self.param_editing, Some(Some(_)));
        let buttons = div()
            .flex()
            .gap(space::SM)
            .child(
                Button::secondary("task-param-keep", if editing { "Keep" } else { "Add" })
                    .on_click(cx.listener(|this, _, _, cx| this.keep_param(cx))),
            )
            .child(
                Button::quiet("task-param-cancel", "Cancel")
                    .on_click(cx.listener(|this, _, _, cx| this.close_param(cx))),
            )
            .when(editing, |row| {
                row.child(
                    Button::danger("task-param-remove", "Remove")
                        .on_click(cx.listener(|this, _, _, cx| this.remove_param(cx))),
                )
            });
        stack(space::MD)
            .child(field(
                "task-param-name",
                "Name",
                "A run gives its value by this name.",
                &fields.name,
                true,
            ))
            .child(spaced(space::MD, kind))
            .child(
                presence(
                    "task-param-pattern-block",
                    choices.kind == ParamKind::String,
                    field(
                        "task-param-pattern",
                        "Pattern",
                        "A regular expression the whole value matches.",
                        &fields.pattern,
                        false,
                    ),
                )
                .space(space::MD),
            )
            .child(
                presence(
                    "task-param-values-block",
                    choices.kind == ParamKind::Choice,
                    field(
                        "task-param-values",
                        "Values",
                        "Separated by commas.",
                        &fields.values,
                        false,
                    ),
                )
                .space(space::MD),
            )
            .child(presence("task-param-where-block", !boolean, place).space(space::MD))
            .child(
                presence(
                    "task-param-position-block",
                    !flagged,
                    field(
                        "task-param-position",
                        "Position",
                        "1 is the first argument after the line.",
                        &fields.position,
                        true,
                    ),
                )
                .space(space::MD),
            )
            .child(
                presence(
                    "task-param-flag-block",
                    flagged,
                    field(
                        "task-param-flag",
                        "Flag",
                        "One word starting with a dash, like --scenario.",
                        &fields.flag,
                        true,
                    ),
                )
                .space(space::MD),
            )
            .child(
                presence(
                    "task-param-optional-block",
                    !boolean,
                    Switch::new(
                        "task-param-optional",
                        choices.optional,
                        "It may be left out",
                    )
                    .on_click(cx.listener(|this, _, _, cx| this.toggle_param_optional(cx))),
                )
                .space(space::MD),
            )
            .child(problem_line(
                "task-param-error",
                self.param_error.clone(),
                px(0.),
                cx,
            ))
            .child(buttons)
            .into_any_element()
    }

    /// Asks to remove, in a confirmation; called again from it, removes.
    pub fn remove(&mut self, name: &str, cx: &mut Context<Self>) {
        if self.confirming.as_deref() != Some(name) {
            self.confirming = Some(name.to_owned());
            self.asked = name.to_owned();
            cx.notify();
            return;
        }
        self.confirming = None;
        let params = json!({"project": self.project, "name": name});
        let asked = For::no_form(Writing::Removed(name.to_owned()));
        self.write("task.remove", params, asked, cx);
    }

    /// Opens the dialog that copies a task to another project.
    pub fn copy(&mut self, name: &str, cx: &mut Context<Self>) {
        self.copying.open(());
        self.copy_of = name.to_owned();
        cx.notify();
    }

    /// Whether the "Copy to…" dialog is open.
    pub fn is_copying(&self) -> bool {
        self.copying.is_open()
    }

    /// Copies the task of the open dialog to the project `to`.
    pub fn copy_to(&mut self, to: &str, cx: &mut Context<Self>) {
        if !self.copying.is_open() || self.copying.is_waiting() {
            return;
        }
        let name = self.copy_of.clone();
        let params = json!({"project": self.project, "name": name, "to": to});
        let asked = self.copying.ask(Writing::Copied(name, to.to_owned()));
        self.write("task.copy", params, asked, cx);
    }

    /// The daemon's answer to a write: a toast says it, and the list is read again; a refusal of
    /// the dialog it was asked from stays in it, and another opened since is left as it is.
    pub fn written(
        &mut self,
        asked: For<Writing>,
        refused: Option<String>,
        cx: &mut Context<Self>,
    ) {
        if let Writing::Copied(name, to) = &asked.what {
            self.copying.answered(&asked, true);
            toast(
                match refused {
                    None => Toast::success(format!("Task {name} copied to {to}")),
                    Some(why) => Toast::failure(asked.what.refused()).detail(why),
                },
                cx,
            );
            cx.notify();
            return;
        }
        let its = self.form.answered(&asked, refused.is_none());
        self.read(cx);
        match refused {
            None => {
                let said = match asked.what {
                    Writing::Added(name) => Toast::success(format!("Task {name} added"))
                        .detail("Agents run it by its name; the project page has a Run for it."),
                    Writing::Saved(name) => Toast::success(format!("Task {name} saved")),
                    Writing::Removed(name) => Toast::success(format!("Task {name} removed")),
                    // A copy is answered above.
                    Writing::Copied(..) => Toast::success("Tasks saved"),
                };
                toast(said, cx);
            }
            Some(why) if !its => toast(Toast::failure(asked.what.refused()).detail(why), cx),
            Some(why) => self.form_error = Some(why.into()),
        }
        cx.notify();
    }

    /// Run in a task's "⋯": the task starts in the project folder, a toast says so; the values of
    /// its parameters are asked first.
    pub fn run(&self, name: &str, window: &mut Window, cx: &mut Context<Self>) {
        let info = self
            .listed
            .iter()
            .flatten()
            .find(|t| t.name == name)
            .cloned();
        let name = name.to_owned();
        let (shell, project) = (self.shell.clone(), self.project.clone());
        let run = move |params: Map<String, Value>, cx: &mut App| {
            let command = Command::RunTask {
                project: project.clone(),
                name: name.clone(),
                from: RunFrom::Settings,
                params,
            };
            perform_later(&shell, command, cx);
        };
        match &info {
            Some(info)
                if crate::run_params::RunParams::ask(
                    &self.shell,
                    info,
                    run.clone(),
                    window,
                    cx,
                ) => {}
            _ => run(Map::new(), cx),
        }
    }

    fn menu(&mut self, name: &str, cx: &mut Context<Self>) -> Entity<Menu> {
        let this = cx.entity().downgrade();
        menu_of(&mut self.menus, "task", name, cx, move |name, menu| {
            let (run, edit, copy, remove) =
                (this.clone(), this.clone(), this.clone(), this.clone());
            let (to_run, to_edit, to_copy, to_remove) = (
                name.to_owned(),
                name.to_owned(),
                name.to_owned(),
                name.to_owned(),
            );
            menu.entry(
                format!("menu-run-task-{name}"),
                "Run",
                Some(Icon::Play),
                move |window, cx| {
                    run.update(cx, |this, cx| this.run(&to_run, window, cx))
                        .ok();
                },
            )
            .entry(
                format!("edit-task-{name}"),
                "Edit",
                None,
                move |window, cx| {
                    edit.update(cx, |this, cx| this.edit(&to_edit, window, cx))
                        .ok();
                },
            )
            .entry(
                format!("copy-task-{name}"),
                "Copy to…",
                None,
                move |_, cx| {
                    copy.update(cx, |this, cx| this.copy(&to_copy, cx)).ok();
                },
            )
            .danger(format!("remove-task-{name}"), "Remove…", move |_, cx| {
                remove
                    .update(cx, |this, cx| this.remove(&to_remove, cx))
                    .ok();
            })
        })
    }

    fn row(&mut self, info: &TaskInfo, cx: &mut Context<Self>) -> ListRow {
        let menu = self.menu(&info.name, cx);
        let mut row = ListRow::new(
            ElementId::Name(format!("task-{}", info.name).into()),
            SharedString::from(info.name.clone()),
        )
        .mono()
        .line(SharedString::from(info.line.clone()))
        .mono_line()
        .more(menu);
        for flag in Flag::ALL {
            if flag.of(info) {
                row = row.tag(flag.tag());
            }
        }
        // The folder is the only repository: a task "in" it runs where every task runs.
        let alone = only_at_root(&self.repositories);
        row = row.detail(SharedString::from(match &info.repository {
            Some(repository) if !alone => {
                format!("in {}", repository_label(&self.project, repository))
            }
            _ => "in each place's folder".to_owned(),
        }));
        if !info.needs.is_empty() {
            row = row.below(needs_line(
                ElementId::Name(format!("task-needs-{}", info.name).into()),
                &info.needs,
            ));
        }
        if !info.restart.is_empty() {
            let said = info.restart.join(", ");
            row = row.below(
                LabelledLine::new(
                    ElementId::Name(format!("task-restart-{}", info.name).into()),
                    Icon::Restart,
                    "Restarts",
                    SharedString::from(said.clone()),
                )
                .child(SharedString::from(said)),
            );
        }
        let edit = info.name.clone();
        said_opening(row, self.unread.is_awaited(&info.name, cx))
            .on_click(cx.listener(move |this, _, window, cx| this.edit(&edit, window, cx)))
    }

    /// The confirmation of a removal.
    fn confirm(&self, cx: &mut Context<Self>) -> Confirm {
        let name = self.asked.clone();
        let (this, again) = (cx.entity().downgrade(), cx.entity().downgrade());
        crate::dialogs::confirm(
            "task-removal",
            format!("Remove the task {name}?"),
            self.confirming.is_some(),
            cx,
        )
        .sentence("Agents can no longer run it, and it leaves the project's page.")
        .action("Remove task")
        .on_confirm(move |_, cx| {
            let name = name.clone();
            this.update(cx, |this, cx| this.remove(&name, cx)).ok();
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

    /// The dialog that picks the project a task is copied to: the others, a click on one copies.
    fn copy_modal(&self, cx: &mut Context<Self>) -> Modal {
        let this = cx.entity().downgrade();
        let modal = crate::dialogs::modal(
            "task-copy-modal",
            format!("Copy the task {}", self.copy_of),
            self.copying.is_open(),
            cx,
        )
        .sentence("Pick the project that gets it, with the same line and flags.")
        .on_close(move |_, cx| {
            this.update(cx, |this, cx| {
                this.copying.close();
                cx.notify();
            })
            .ok();
        });
        let others: Vec<(String, String)> = self
            .shell
            .upgrade()
            .map(|shell| {
                let shell = shell.read(cx);
                shell
                    .snapshot()
                    .projects
                    .iter()
                    .filter(|project| !shell.is_hidden(&project.name))
                    .filter(|project| project.name != self.project)
                    .map(|project| (project.name.clone(), project.folder.clone()))
                    .collect()
            })
            .unwrap_or_default();
        let empty = others.is_empty();
        let list =
            ListCard::new("task-copy-list").rows(others.into_iter().map(|(name, folder)| {
                let to = name.clone();
                ListRow::new(
                    ElementId::Name(format!("copy-task-to-{name}").into()),
                    SharedString::from(name),
                )
                .line(SharedString::from(folder))
                .mono_line()
                .on_click(cx.listener(move |this, _, _, cx| this.copy_to(&to, cx)))
            }));
        modal.child(
            div()
                .flex()
                .flex_col()
                .child(presence("task-copy-list-block", !empty, list))
                .child(presence(
                    "task-copy-none",
                    empty,
                    EmptyLine::new(
                        "task-copy-none-line",
                        Icon::Folder,
                        "No other project yet: add one to copy tasks to it.",
                    ),
                )),
        )
    }

    fn modal(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Modal {
        let this = cx.entity().downgrade();
        let title = match self.form.on() {
            Some(Some(name)) => format!("Task {name}"),
            _ => "New task".to_owned(),
        };
        let modal = crate::dialogs::modal("task-modal", title, self.form.is_open(), cx)
            .sentence("A command line the project runs, by name. Never through a shell.")
            .on_close(move |_, cx| {
                this.update(cx, |this, cx| this.close(cx)).ok();
            });
        let params = self.params_section(cx);
        let (Some(original), Some(fields)) = (self.form.on().cloned(), self.fields.as_ref()) else {
            return modal;
        };
        let p = palette(cx);
        // The folder is the only repository: the task runs in the place's folder, no choice.
        let asked = fade(
            "task-place-asked",
            !only_at_root(&self.repositories),
            PANEL,
            window,
            cx,
        );
        let mut switch = |flag: Flag| {
            Switch::new(
                ElementId::Name(format!("task-flag-{}", flag.key()).into()),
                flag.of(&self.flags),
                flag.label(),
            )
            .hint(flag.hint())
            .on_click(cx.listener(move |this, _, _, cx| this.toggle(flag, cx)))
        };
        let kinds: Vec<_> = Flag::KINDS.into_iter().map(&mut switch).collect();
        let ask = switch(Flag::AskBeforeRunning);
        let again = switch(Flag::RestartAfterStop);
        let mut places = vec![
            SelectOption::new("place", "The place's folder")
                .line("The project folder, or the workspace's"),
        ];
        places.extend(self.repositories.iter().map(|path| {
            SelectOption::new(
                SharedString::from(format!("repository-{path}")),
                SharedString::from(repository_label(&self.project, path)),
            )
            .line("Its folder in the place")
        }));
        let chosen = self
            .flags
            .repository
            .as_ref()
            .and_then(|r| self.repositories.iter().position(|p| p == r))
            .map_or(0, |at| at + 1);
        let repositories = self.repositories.clone();
        let this = cx.entity().downgrade();
        let place = Select::new("task-place", places, chosen).on_choose(move |index, _, cx| {
            let repository = index
                .checked_sub(1)
                .and_then(|at| repositories.get(at).cloned());
            this.update(cx, |this, cx| this.choose_repository(repository, cx))
                .ok();
        });
        let name = match &original {
            Some(name) => div()
                .id("task-name")
                .h(px(32.))
                .flex()
                .items_center()
                .mono_code()
                .text_color(p.mute)
                .child(SharedString::from(name.clone()))
                .test_support()
                .into_any_element(),
            None => boxed_short("task-name", Input::new(&fields.name), cx).into_any_element(),
        };
        let needs = fields.needs.clone();
        let restart = fields.restart.clone();
        // The project's served tasks, the one being edited aside: what a run of it may restart.
        let servers: Vec<(String, String)> = self
            .listed
            .iter()
            .flatten()
            .filter(|task| task.serve && Some(&task.name) != original.as_ref())
            .map(|task| (task.name.clone(), task.line.clone()))
            .collect();
        let body = div()
            .id("task-form")
            .flex()
            .flex_col()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(space::LG)
                    .child(
                        Section::new("task-section-run", "What it runs")
                            .tag("required")
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap(space::LG)
                                    .child(
                                        div()
                                            .flex()
                                            .child(
                                                div().flex_1().min_w_0().child(
                                                    Field::new("task-name-field", "Name", name)
                                                        .hint("Agents run it by this name."),
                                                ),
                                            )
                                            .child(
                                                div()
                                                    .flex_1()
                                                    .min_w_0()
                                                    .flex_grow(asked)
                                                    .overflow_hidden()
                                                    .ml(space::MD * asked)
                                                    .opacity(asked)
                                                    .when(asked > 0., |d| {
                                                        d.child(
                                                            Field::new(
                                                                "task-place-field",
                                                                "Runs in",
                                                                place,
                                                            )
                                                            .hint("Or one repository of the place."),
                                                        )
                                                    }),
                                            ),
                                    )
                                    .child(Field::new(
                                        "task-line-field",
                                        "Command line",
                                        boxed("task-line", Input::new(&fields.line), cx),
                                    )),
                            ),
                    )
                    .child(optional_line("task-optional", cx))
                    .child(params)
                    .child(
                        Section::new("task-section-kind", "What it is")
                            .sentence(
                                "What agents may do with it without asking, and what they are \
                                 told of it.",
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap(space::MD)
                                    .children(kinds)
                                    .child(again),
                            ),
                    )
                    .child(needs_field(
                        "task",
                        &needs,
                        self.services
                            .as_ref()
                            .map(|listed| listed.as_deref().map_err(String::as_str)),
                        None,
                        &self.flags.needs,
                        |this: &mut Self, needs, cx| this.set_needs(needs, cx),
                        cx,
                    ))
                    .child(restart_field(&restart, &servers, &self.flags.restart, cx))
                    .child(ready_and_url(
                        "task",
                        false,
                        &fields.ready,
                        Some(&fields.down),
                        self.ready_kind(),
                        self.flags.url.as_ref().map(|(kind, _)| *kind),
                        |this: &mut Self, kind, cx| this.choose_ready(kind, cx),
                        |this: &mut Self, kind, cx| this.choose_url(kind, cx),
                        cx,
                    ))
                    .child(Section::new("task-section-agents", "Agents").child(ask)),
            )
            .test_support();
        // What a modal keeps in sight is a column without a gap: nothing to fold but the line.
        let error = problem_line("task-error", self.form_error.clone(), px(0.), cx);
        modal.child(body).kept(error).action(
            Button::primary("save-task", if original.is_some() { "Save" } else { "Add" })
                .disabled(self.form.is_waiting())
                .on_click(cx.listener(|this, _, _, cx| this.save(cx))),
        )
    }
}

/// The served tasks a task restarts once a run of it exits with 0, chosen from the project's
/// (`task-restart`: its chips, its search field, its menu): `servers` by name, with their lines.
fn restart_field(
    search: &Entity<InputState>,
    servers: &[(String, String)],
    chosen: &[String],
    cx: &mut Context<TasksSection>,
) -> AnyElement {
    let p = palette(cx);
    let options: Vec<ChipOption> = servers
        .iter()
        .map(|(name, line)| ChipOption::new(name.clone(), name.clone()).detail(line.clone()))
        .collect();
    // Built on every frame: it folds away once the list brings a server.
    let said = SharedString::from("No server to restart: a task that keeps running is one.");
    let none = div()
        .id("task-no-restart")
        .reads(said.clone())
        .text_detail()
        .text_color(p.faint)
        .child(said)
        .test_support();
    let empty = options.is_empty();
    let this = cx.entity().downgrade();
    let picker = ChipPicker::new(
        "task-restart",
        "Restarts",
        search,
        options,
        chosen.iter().cloned().map(SharedString::from),
    )
    .placeholder("Add a server…")
    .on_change(move |keys, _, cx| {
        let restart = keys.iter().map(ToString::to_string).collect();
        this.update(cx, |this, cx| this.set_restart(restart, cx))
            .ok();
    });
    stack(space::SM)
        .child(spaced(space::SM, picker))
        .child(spaced(
            space::SM,
            div()
                .text_detail()
                .text_color(p.faint)
                .child("Once it succeeds, their runs in the same place start again."),
        ))
        .child(presence("task-no-restart-block", empty, none).space(space::SM))
        .into_any_element()
}

/// What a task or a service needs, as a row says it under its line: `Needs mongo, redis`.
pub(crate) fn needs_line(id: ElementId, needs: &[String]) -> LabelledLine {
    let said = needs.join(", ");
    LabelledLine::new(
        id,
        crate::glyphs::SERVICE,
        "Needs",
        SharedString::from(said.clone()),
    )
    .child(SharedString::from(said))
}

/// The services a task or a service needs, chosen from those of the machine with a picker of
/// chips (`<prefix>-needs`: its chips, its search field, its menu, its count). `own` is a
/// service's own name, never offered to itself; `search` is the field the picker types in.
/// `offered` is `None` until the daemon has listed the services, and why it could not when it
/// failed. `set` is given the whole list each add or removal makes, in the order added.
pub(crate) fn needs_field<V: 'static>(
    prefix: &'static str,
    search: &Entity<InputState>,
    offered: Option<Result<&[(String, String)], &str>>,
    own: Option<&str>,
    chosen: &[String],
    set: fn(&mut V, Vec<String>, &mut Context<V>),
    cx: &mut Context<V>,
) -> AnyElement {
    let p = palette(cx);
    let offered_or_why = offered;
    let options: Vec<ChipOption> = offered
        .and_then(Result::ok)
        .unwrap_or_default()
        .iter()
        .filter(|(name, _)| Some(name.as_str()) != own)
        .map(|(name, line)| ChipOption::new(name.clone(), name.clone()).detail(line.clone()))
        .collect();
    let none = options.is_empty().then(|| {
        let (said, ink) = match offered_or_why {
            None => ("Reading the services of the machine…".to_owned(), p.faint),
            Some(Err(why)) => (format!("The services cannot be read: {why}"), p.fail),
            Some(Ok(_)) => (
                "No service to need: the Services page adds them.".to_owned(),
                p.faint,
            ),
        };
        let said = SharedString::from(said);
        div()
            .id(ElementId::Name(format!("{prefix}-no-needs").into()))
            .reads(said.clone())
            .text_detail()
            .text_color(ink)
            .child(said)
            .test_support()
    });
    let this = cx.entity().downgrade();
    let picker = ChipPicker::new(
        ElementId::Name(format!("{prefix}-needs").into()),
        "Needs",
        search,
        options,
        chosen.iter().cloned().map(SharedString::from),
    )
    .placeholder("Add a service…")
    .on_change(move |keys, _, cx| {
        let needs = keys.iter().map(ToString::to_string).collect();
        this.update(cx, |this, cx| set(this, needs, cx)).ok();
    });
    div()
        .flex()
        .flex_col()
        .gap(space::SM)
        .child(picker)
        .child(
            div()
                .text_detail()
                .text_color(p.faint)
                .child("Started first, and waited for until ready."),
        )
        .children(none)
        .into_any_element()
}

/// The label, placeholder and hint of the field that says when a ready run is down.
const DOWN_FIELD: (&str, &str, &str) = (
    "Down once a line holds",
    "Waiting for file changes",
    "Optional. Plain text, no pattern: a ready run whose output holds it stopped answering, its \
     process still running (a reloader that waits after a crash).",
);

/// When a run is ready, and where it answers: two sections of a form, each a switch ("Wait until
/// it is ready", "Link to it on its run") and, once it is on, the kinds to choose from and under
/// the chosen one the field it needs, which unfold with it. A switch off says nothing. A task's
/// form (`prefix` `task`) and a service's draw them; a task's also has `down`, the text that says
/// a ready run is down (`<prefix>-down`), which unfolds while the ready switch is on.
#[allow(clippy::too_many_arguments)]
pub(crate) fn ready_and_url<V: 'static>(
    prefix: &'static str,
    service: bool,
    fields: &ReadyFields,
    down: Option<&Entity<InputState>>,
    ready_kind: Option<ReadyKind>,
    url_kind: Option<AddressKind>,
    choose_ready: fn(&mut V, Option<ReadyKind>, &mut Context<V>),
    choose_url: fn(&mut V, Option<AddressKind>, &mut Context<V>),
    cx: &mut Context<V>,
) -> AnyElement {
    let (mut last_ready, mut last_url) = fields.last.get();
    last_ready = ready_kind.unwrap_or(last_ready);
    last_url = url_kind.unwrap_or(last_url);
    fields.last.set((last_ready, last_url));

    let this = cx.entity().downgrade();
    let on = ready_kind.is_some();
    let ready_switch = Switch::new(
        ElementId::Name(format!("{prefix}-ready-switch").into()),
        on,
        "Wait until it is ready",
    )
    .on_click(move |_, _, cx| {
        let kind = (!on).then_some(last_ready);
        this.update(cx, |this, cx| choose_ready(this, kind, cx))
            .ok();
    });
    let this = cx.entity().downgrade();
    let mut ready = RadioChoices::new(format!("{prefix}-ready"), "It is ready when");
    for kind in ReadyKind::ALL {
        let (title, line) = kind.choice();
        ready = ready.choice(kind.key(), title, line);
    }
    let ready = ready
        .chosen(ready_at(last_ready))
        .on_choose(move |index, _, cx| {
            let kind = Some(ReadyKind::ALL[index]);
            this.update(cx, |this, cx| choose_ready(this, kind, cx))
                .ok();
        });

    let this = cx.entity().downgrade();
    let on = url_kind.is_some();
    let url_switch = Switch::new(
        ElementId::Name(format!("{prefix}-url-switch").into()),
        on,
        "Link to it on its run",
    )
    .on_click(move |_, _, cx| {
        let kind = (!on).then_some(last_url);
        this.update(cx, |this, cx| choose_url(this, kind, cx)).ok();
    });
    let this = cx.entity().downgrade();
    let mut url = RadioChoices::new(format!("{prefix}-url"), "Its address");
    for kind in AddressKind::ALL {
        let (title, line) = kind.choice(service);
        url = url.choice(kind.key(), title, line);
    }
    let url = url.chosen(url_at(last_url)).on_choose(move |index, _, cx| {
        let kind = Some(AddressKind::ALL[index]);
        this.update(cx, |this, cx| choose_url(this, kind, cx)).ok();
    });
    // `<prefix>-<choice>-<kind>` is the block and its field; the box is `<id>-input`.
    let block = |id: String, shown: bool, field: (&str, &str, &str), input| {
        let (label, _, hint) = field;
        presence(
            ElementId::Name(format!("{id}-block").into()),
            shown,
            Field::new(
                ElementId::Name(format!("{id}-text").into()),
                label.to_owned(),
                boxed(
                    ElementId::Name(format!("{id}-input").into()),
                    Input::new(input),
                    cx,
                ),
            )
            .hint(hint.to_owned()),
        )
        .space(space::MD)
    };
    let ready_blocks: Vec<_> = ReadyKind::ALL
        .into_iter()
        .map(|kind| {
            block(
                format!("{prefix}-ready-{}", kind.key()),
                ready_kind == Some(kind),
                kind.field(),
                &fields.ready[ready_at(kind)],
            )
        })
        .collect();
    let url_blocks: Vec<_> = AddressKind::ALL
        .into_iter()
        .map(|kind| {
            block(
                format!("{prefix}-url-{}", kind.key()),
                url_kind == Some(kind),
                kind.field(service),
                &fields.url[url_at(kind)],
            )
        })
        .collect();
    let down_block = down.map(|input| {
        block(
            format!("{prefix}-down"),
            ready_kind.is_some(),
            DOWN_FIELD,
            input,
        )
    });
    let ready_sentence = match service {
        true => "Services and tasks that need it start once this is true.",
        false => "Tasks and services that need it start once this is true.",
    };
    div()
        .flex()
        .flex_col()
        .gap(space::LG)
        .child(
            Section::new(format!("{prefix}-section-ready"), "Ready when")
                .sentence(ready_sentence)
                .child(
                    stack(space::MD)
                        .child(spaced(space::MD, ready_switch))
                        .child(
                            presence(
                                ElementId::Name(format!("{prefix}-ready-kinds").into()),
                                ready_kind.is_some(),
                                ready,
                            )
                            .space(space::MD),
                        )
                        .children(ready_blocks)
                        .children(down_block),
                ),
        )
        .child(
            Section::new(format!("{prefix}-section-address"), "Its address")
                .sentence("Shown on its run, a link that opens it.")
                .child(
                    stack(space::MD)
                        .child(spaced(space::MD, url_switch))
                        .child(
                            presence(
                                ElementId::Name(format!("{prefix}-url-kinds").into()),
                                url_kind.is_some(),
                                url,
                            )
                            .space(space::MD),
                        )
                        .children(url_blocks),
                ),
        )
        .into_any_element()
}

impl Render for TasksSection {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = palette(cx);
        if let Some(listed) = self.listed.clone() {
            let now = cx.background_executor().now();
            let reduce = cx.reduce_motion();
            self.rows
                .sync(listed.into_iter().map(|t| (t.name.clone(), t)), now, reduce);
        }
        let drawn: Vec<_> = self
            .rows
            .rows()
            .map(|row| (row.key.to_owned(), row.placement, row.value.clone()))
            .collect();
        let mut list = ListCard::new("task-list");
        for (key, placement, info) in drawn {
            let row = self.row(&info, cx);
            list = list.item(
                ElementId::Name(format!("task-item-{key}").into()),
                placement,
                row,
            );
        }
        let count = self.rows.len();
        let empty = self.listed.as_ref().is_some_and(Vec::is_empty);
        let modal = self.modal(window, cx);
        let section = Section::new("tasks", "Tasks")
            .count(count.to_string())
            .sentence(
                "Command lines the project runs: tests, builds, servers. Agents run them by \
                 name; you run them with a place's Run on the project page.",
            )
            .action(
                Button::secondary("add-task", "New task")
                    .leading(Icon::Plus)
                    .on_click(cx.listener(|this, _, window, cx| this.open(None, window, cx))),
            )
            .child(section_blocks(
                "tasks-blocks",
                count > 0 || empty || self.problem.is_some(),
                space::MD,
                stack(space::MD)
                    .child(presence("task-list-block", count > 0, list).space(space::MD))
                    .child(
                        presence(
                            "no-tasks-block",
                            empty,
                            EmptyLine::new(
                                "no-tasks",
                                Icon::Play,
                                "No task yet: name the lines the project runs (tests, lint, a \
                                 server). Agents run them by name, and the project page has a Run \
                                 for each.",
                            ),
                        )
                        .space(space::MD),
                    )
                    .child(problem_line(
                        "tasks-problem",
                        self.problem.clone(),
                        space::MD,
                        cx,
                    )),
            ));
        div()
            .text_color(p.text)
            .child(section)
            .child(modal)
            .child(self.copy_modal(cx))
            .child(self.confirm(cx))
    }
}

// ── The project page ───────────────────────────────────────────────────────────────────────────

/// The toast of a task the user ran from the settings (`place` `None`) or a session's rail (its
/// workspace, `Some(None)` for `main`): where it runs and where its output is, or why it did not
/// start.
pub fn ran(name: &str, place: Option<Option<&str>>, refused: Option<String>, cx: &mut App) {
    let detail = match place {
        None => "In main. It shows under main on the project page.".to_owned(),
        Some(None) => "In main. Its output is under Runs.".to_owned(),
        Some(Some(workspace)) => format!("In workspace {workspace}. Its output is under Runs."),
    };
    toast(
        match refused {
            None => Toast::success(format!("{name} started")).detail(detail),
            Some(why) => Toast::failure(format!("{name} did not start")).detail(why),
        },
        cx,
    );
}

/// The project page's tasks and runs: the tasks a place's ▶ offers, the task runs of the
/// project, the user's and its agents', which Work shows in their places, and the run drawer
/// their rows open.
pub struct ProjectTasks {
    shell: crate::commands::ShellOf,
    project: String,
    listed: Option<Vec<TaskInfo>>,
    /// Why the list could not be read.
    problem: Option<SharedString>,
    /// The task being started, and where.
    starting: Option<(String, Option<String>)>,
    commands: Entity<CommandList>,
    panel: Entity<CommandPanel>,
    /// The drawer a run's detail slides in with, drawn by the page over all of it.
    drawer: Entity<Drawer>,
    _drawer: Subscription,
    /// The run, or the setup step, whose output is open.
    watching: Option<Watch>,
    /// The run whose restart was refused since its task changed, and what the next one quotes.
    restart_read: Option<crate::runs::ChangedRestart>,
    /// Reads the runs again each second while one runs or its output is open.
    ticker: Option<Task<()>>,
    _commands: Subscription,
}

impl ProjectTasks {
    pub fn new(shell: crate::commands::ShellOf, project: String, cx: &mut Context<Self>) -> Self {
        let this = cx.entity().downgrade();
        let commands = cx.new(|_| CommandList::new(this.clone()));
        // The list's own ticker moves the times of the runs drawn here.
        let observed = cx.observe(&commands, |_, _, cx| cx.notify());
        let panel = cx.new(|_| CommandPanel::new(this));
        let drawer = cx.new(|cx| Drawer::detail("run-drawer", panel.clone(), cx));
        let _drawer = cx.subscribe(&drawer, |this, _, _: &Closed, cx| this.close_command(cx));
        Self {
            shell,
            project,
            listed: None,
            problem: None,
            starting: None,
            commands,
            panel,
            drawer,
            _drawer,
            watching: None,
            restart_read: None,
            ticker: None,
            _commands: observed,
        }
    }

    pub fn tasks(&self) -> Option<&[TaskInfo]> {
        self.listed.as_deref()
    }

    pub fn problem(&self) -> Option<&str> {
        self.problem.as_deref()
    }

    pub fn commands(&self) -> &Entity<CommandList> {
        &self.commands
    }

    pub fn panel(&self) -> &Entity<CommandPanel> {
        &self.panel
    }

    /// The drawer of a run's detail, which the page draws over itself.
    pub fn drawer(&self) -> &Entity<Drawer> {
        &self.drawer
    }

    /// Asks the daemon for the tasks and the runs.
    pub fn read(&self, cx: &mut App) {
        perform_later(
            &self.shell,
            Command::Tasks {
                project: self.project.clone(),
            },
            cx,
        );
        self.read_runs(cx);
    }

    fn read_runs(&self, cx: &mut App) {
        perform_later(
            &self.shell,
            Command::ProjectRuns {
                project: self.project.clone(),
                output: self.watching.clone(),
            },
            cx,
        );
    }

    pub fn listed(&mut self, listed: Result<Vec<TaskInfo>, String>, cx: &mut Context<Self>) {
        match listed {
            Ok(list) => {
                self.problem = None;
                if self.listed.as_ref() != Some(&list) {
                    self.listed = Some(list);
                    cx.notify();
                }
            }
            Err(why) => {
                self.problem = Some(why.into());
                cx.notify();
            }
        }
    }

    /// A place's ▶: the task starts in that place (`None`: `main`), and its row joins the place's
    /// runs; the values of its parameters are asked first.
    pub fn run(
        &mut self,
        name: &str,
        workspace: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let info = self
            .listed
            .iter()
            .flatten()
            .find(|t| t.name == name)
            .cloned();
        let this = cx.entity().downgrade();
        let (to_run, place) = (name.to_owned(), workspace.clone());
        let run = move |params: Map<String, Value>, cx: &mut App| {
            this.update(cx, |this, cx| {
                this.run_with(&to_run, place.clone(), params, cx)
            })
            .ok();
        };
        match &info {
            Some(info)
                if crate::run_params::RunParams::ask(
                    &self.shell,
                    info,
                    run.clone(),
                    window,
                    cx,
                ) => {}
            _ => self.run_with(name, workspace, Map::new(), cx),
        }
    }

    /// Starts the task in the place, with the values of its parameters.
    pub fn run_with(
        &mut self,
        name: &str,
        workspace: Option<String>,
        params: Map<String, Value>,
        cx: &mut Context<Self>,
    ) {
        self.starting = Some((name.to_owned(), workspace.clone()));
        let command = Command::RunTask {
            project: self.project.clone(),
            name: name.to_owned(),
            from: RunFrom::Page { workspace },
            params,
        };
        perform_later(&self.shell, command, cx);
        cx.notify();
    }

    /// The daemon started the task, or refused with why: a toast says which.
    pub fn started(&mut self, refused: Option<String>, cx: &mut Context<Self>) {
        let (name, workspace) = self.starting.take().unwrap_or_default();
        let detail = match workspace {
            None => "In main. It shows under main on Work.".to_owned(),
            Some(workspace) => format!("In {workspace}. It shows under {workspace} on Work."),
        };
        toast(
            match refused {
                None => Toast::success(format!("{name} started")).detail(detail),
                Some(why) => Toast::failure(format!("{name} did not start")).detail(why),
            },
            cx,
        );
        self.read_runs(cx);
        cx.notify();
    }

    /// The runs the daemon listed, and the output of the one open.
    pub fn runs_listed(
        &mut self,
        listed: Result<Vec<CommandRow>, String>,
        output: Option<CommandOutput>,
        cx: &mut Context<Self>,
    ) {
        let running = match listed {
            Ok(rows) => {
                let running = rows.iter().any(CommandRow::running);
                self.panel.update(cx, |panel, cx| panel.set_rows(&rows, cx));
                self.commands.update(cx, |list, cx| list.set(rows, cx));
                running
            }
            Err(why) => {
                self.commands
                    .update(cx, |list, cx| list.failed(Some(why), cx));
                false
            }
        };
        if let Some(output) = output {
            self.panel.update(cx, |panel, cx| panel.set(output, cx));
        }
        self.follow(running || self.watching.is_some(), cx);
    }

    /// Reads the runs each second while `on`.
    fn follow(&mut self, on: bool, cx: &mut Context<Self>) {
        if !on {
            self.ticker = None;
            return;
        }
        if self.ticker.is_some() {
            return;
        }
        self.ticker = Some(cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(RUNS_EVERY).await;
                if this.update(cx, |this, cx| this.read_runs(cx)).is_err() {
                    break;
                }
            }
        }));
    }

    /// Opens a run's detail in the drawer, its output followed live.
    pub fn open_command(&mut self, run: &str, cx: &mut Context<Self>) {
        self.open_watch(Watch::Run(run.to_owned()), cx);
    }

    /// Opens a step of a workspace's setup in the same drawer: what it runs and what it writes.
    pub fn open_step(&mut self, workspace: &str, position: u32, cx: &mut Context<Self>) {
        self.open_watch(
            Watch::Step {
                workspace: workspace.to_owned(),
                position,
            },
            cx,
        );
    }

    /// The new run of a restart replaces the open command, its row and its output staying drawn
    /// until its own arrive.
    fn follow_command(&mut self, run: &str, cx: &mut Context<Self>) {
        self.open_watch_as(Watch::Run(run.to_owned()), true, cx);
    }

    fn open_watch(&mut self, watch: Watch, cx: &mut Context<Self>) {
        self.open_watch_as(watch, false, cx);
    }

    fn open_watch_as(&mut self, watch: Watch, in_place: bool, cx: &mut Context<Self>) {
        let key = watch.key();
        self.watching = Some(watch);
        let rows = self.commands.read(cx).rows().to_vec();
        self.panel.update(cx, |panel, cx| {
            if in_place {
                panel.follow(&key, cx);
            } else {
                panel.open(&key, cx);
            }
            panel.set_rows(&rows, cx);
        });
        self.drawer.update(cx, |drawer, cx| drawer.open(cx));
        self.read_runs(cx);
        self.follow(true, cx);
    }

    pub fn close_command(&mut self, cx: &mut Context<Self>) {
        self.watching = None;
        self.panel.update(cx, |panel, cx| panel.close(cx));
        self.drawer.update(cx, |drawer, cx| drawer.close(cx));
    }

    pub fn stop_command(&mut self, run: &str, cx: &mut Context<Self>) {
        self.answer_run(run, RunAct::Stop, false, cx);
    }

    /// The user runs a command again (`repeated`, by a double-click's second click), in the same place: the panel shows the new run once the
    /// daemon answers.
    pub fn restart_command(&mut self, run: &str, repeated: bool, cx: &mut Context<Self>) {
        self.answer_run(run, RunAct::Restart, repeated, cx);
    }

    fn answer_run(&mut self, run: &str, act: RunAct, repeated: bool, cx: &mut Context<Self>) {
        let read = match act {
            RunAct::Restart => self
                .restart_read
                .take()
                .and_then(|kept| kept.quoted(run, repeated, cx.background_executor().now())),
            _ => None,
        };
        let command = Command::ProjectRun {
            project: self.project.clone(),
            run: run.to_owned(),
            act,
            read,
        };
        perform_later(&self.shell, command, cx);
    }

    /// What the daemon answered to a stop, a restart or a dismissal: a refusal is a toast, and the
    /// panel shows the new run of a restart.
    pub fn run_answered(&mut self, answer: RunAnswer, cx: &mut Context<Self>) {
        let refused = answer.refusal();
        let RunAnswer {
            act,
            run,
            restarted,
            notice,
            read,
            ..
        } = answer;
        if let Some(read) = read {
            self.restart_read = Some(crate::runs::ChangedRestart {
                run: run.clone(),
                read,
                at: cx.background_executor().now(),
            });
        }
        if let Some(why) = refused {
            let title = match act {
                RunAct::Restart => "The run was not restarted",
                _ => "The run was not stopped",
            };
            toast(Toast::failure(title).detail(why), cx);
            if act == RunAct::Restart {
                self.panel
                    .update(cx, |panel, cx| panel.restart_refused(&run, cx));
            }
        }
        if let Some(run) = restarted {
            self.follow_command(&run, cx);
        }
        if let Some(notice) = notice {
            toast(Toast::success("The run is now yours").detail(notice), cx);
        }
        self.read_runs(cx);
    }
}
