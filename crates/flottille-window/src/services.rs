//! The services of the machine (`docs/projects.md`, "Services"): the page that lists them with
//! their state, starts and stops them, shows a service's output in the run drawer, and adds,
//! edits and removes them in a form with a task's fields. The window writes nothing itself:
//! every change, start and stop is the daemon's (`service.*`).

use crate::a11y::Told as _;
use crate::design::Scale as _;
use crate::glyphs;
use crate::state::{AgentState, StateIcon, Status};
use std::collections::{HashMap, HashSet};
use std::time::Duration;

use gpui_design_system::drawer::Closed;
use gpui_design_system::motion::HOVER;
use gpui_design_system::{
    Button, Confirm, Drawer, EmptyLine, Field, Icon, LabelledLine, ListCard, ListRow, Listing,
    Menu, PageHeader, Palette, Placement, Section, Switch, Toast, enter, fade, icon, palette,
    presence, presence_of, space, toast,
};
use gpui_kit::base::input::{Input, InputEvent, InputState};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, ElementId, Entity, Focusable as _,
    InteractiveElement, IntoElement, ParentElement, Render, ScrollHandle, SharedString,
    StatefulInteractiveElement, Styled, Subscription, Task, TestSupportExt as _, WeakEntity,
    Window, div, px,
};
use serde_json::{Value, json};

use crate::actions::Command;
use crate::commands::{
    boxed, boxed_short, line_field, menu_of, optional_line, perform_later, problem_line,
    section_blocks, spaced, stack,
};
use crate::opening::{For, Opened, Unread, said_opening};
use crate::runs::{CommandOutput, CommandPanel, Readied, address_link, ready_mark};
use crate::sentences::say;
use crate::tasks::{
    AddressKind, ReadyFields, ReadyKind, TaskInfo, names_of, needs_field, needs_line, ready_and_url,
};

mod page;
pub mod said;

/// How often the open output is read again.
const OUTPUT_EVERY: Duration = Duration::from_secs(1);

/// A service as the daemon lists it (`docs/protocol.md`, "The service methods").
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ServiceInfo {
    pub name: String,
    /// Where it runs, absolute: the home when the file names none.
    pub folder: Option<String>,
    pub line: String,
    pub needs: Vec<String>,
    pub ready: Option<(ReadyKind, String)>,
    pub url: Option<(AddressKind, String)>,
    pub ask_before_running: bool,
    /// `stopped`, `starting`, `ready`, `running`, `outside` or `failed`.
    pub state: String,
    /// The line that says why it failed.
    pub why: Option<String>,
    /// Its run, going on or the last one.
    pub run: Option<String>,
    /// Its run's address, or the file's.
    pub address: Option<String>,
    /// What it needs that does not run.
    pub needs_stopped: Vec<String>,
    /// The projects whose tasks need it, each with those tasks.
    pub needed_by: Vec<(String, Vec<String>)>,
    /// Of those tasks, the ones that run now: their projects and names.
    pub running: Vec<(String, String)>,
    /// What runs now and needs it, in words (`app's api`, `the service file`): stopping it asks
    /// first.
    pub needed_now: Vec<String>,
}

impl ServiceInfo {
    pub fn of(value: &Value) -> Self {
        let text = |key: &str| value[key].as_str().map(str::to_owned);
        // Its `ready` and `url` are a task's.
        let task = TaskInfo::of(value);
        Self {
            name: text("name").unwrap_or_default(),
            folder: text("folder"),
            line: text("line").unwrap_or_default(),
            needs: names_of(&value["needs"]),
            ready: task.ready,
            url: task.url,
            ask_before_running: value["ask_before_running"] == true,
            state: text("state").unwrap_or_default(),
            why: text("why"),
            run: text("run"),
            address: text("address"),
            needs_stopped: names_of(&value["needs_stopped"]),
            needed_by: value["needed_by"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|needed| {
                    let project = needed["project"].as_str().unwrap_or_default().to_owned();
                    (project, names_of(&needed["tasks"]))
                })
                .collect(),
            running: value["needed_by"]
                .as_array()
                .into_iter()
                .flatten()
                .flat_map(|needed| {
                    let project = needed["project"].as_str().unwrap_or_default().to_owned();
                    names_of(&needed["running"])
                        .into_iter()
                        .map(move |task| (project.clone(), task))
                })
                .collect(),
            needed_now: names_of(&value["needed_now"]),
        }
    }

    /// Whether the project's task runs now.
    pub fn task_runs(&self, project: &str, task: &str) -> bool {
        self.running.iter().any(|(p, t)| p == project && t == task)
    }

    /// The projects whose tasks need it, those that run marked: `app (api running, web)`.
    pub fn needed_running_said(&self) -> String {
        self.needed_by
            .iter()
            .map(|(project, tasks)| {
                let tasks: Vec<String> = tasks
                    .iter()
                    .map(|task| match self.task_runs(project, task) {
                        true => format!("{task} running"),
                        false => task.clone(),
                    })
                    .collect();
                format!("{project} ({})", tasks.join(", "))
            })
            .collect::<Vec<_>>()
            .join("; ")
    }

    /// Whether Flottille runs it now: it can be stopped.
    pub fn runs(&self) -> bool {
        matches!(self.state.as_str(), "starting" | "ready" | "running")
    }

    /// Its state in words, as its row says it.
    pub fn state_said(&self) -> &str {
        match self.state.as_str() {
            "outside" => "running outside Flottille",
            state => state,
        }
    }

    /// The projects whose tasks need it: `app (api, web); site (dev)`.
    pub fn needed_said(&self) -> String {
        self.needed_by
            .iter()
            .map(|(project, tasks)| format!("{project} ({})", tasks.join(", ")))
            .collect::<Vec<_>>()
            .join("; ")
    }

    /// The mark its state is drawn with: the spinner while it starts, under the solid dot of
    /// one that runs.
    fn mark(&self) -> AgentState {
        match self.state.as_str() {
            "starting" | "ready" | "running" => AgentState::Running,
            "outside" => AgentState::Completed,
            "failed" => AgentState::Failed,
            _ => AgentState::Stopped,
        }
    }
}

/// What a write was, for the toast its answer says.
#[derive(Clone, Debug, PartialEq)]
pub enum Writing {
    Added(String),
    Saved(String),
    Removed(String),
}

// ── The form ───────────────────────────────────────────────────────────────────────────────────

struct Fields {
    name: Entity<InputState>,
    line: Entity<InputState>,
    folder: Entity<InputState>,
    /// What the picker of needs searches the services with.
    needs: Entity<InputState>,
    ready: ReadyFields,
}

/// The dialog that adds a service or edits one: a task's fields, with its folder and what it
/// needs. In its own view, as its text fields redraw on each blink of their caret.
pub struct ServiceForm {
    page: WeakEntity<ServicesPage>,
    /// Open on a new service (`Some(None)`) or the one named.
    form: Opened<Option<String>>,
    /// The flags, the needs and the kinds of ready and address the form shows.
    shown: ServiceInfo,
    fields: Option<Fields>,
    /// The other services, which it may need, each with its command line.
    services: Vec<(String, String)>,
    form_error: Option<SharedString>,
    _subscriptions: Vec<Subscription>,
}

impl ServiceForm {
    fn new(page: WeakEntity<ServicesPage>) -> Self {
        Self {
            page,
            form: Opened::default(),
            shown: ServiceInfo::default(),
            fields: None,
            services: Vec::new(),
            form_error: None,
            _subscriptions: Vec::new(),
        }
    }

    pub fn is_open(&self) -> bool {
        self.form.is_open()
    }

    pub fn form_error(&self) -> Option<&str> {
        self.form_error.as_deref()
    }

    pub fn name_field(&self) -> Option<&Entity<InputState>> {
        self.fields.as_ref().map(|f| &f.name)
    }

    pub fn line_field(&self) -> Option<&Entity<InputState>> {
        self.fields.as_ref().map(|f| &f.line)
    }

    pub fn folder_field(&self) -> Option<&Entity<InputState>> {
        self.fields.as_ref().map(|f| &f.folder)
    }

    /// The field the picker of needs searches the services with.
    pub fn needs_field(&self) -> Option<&Entity<InputState>> {
        self.fields.as_ref().map(|f| &f.needs)
    }

    /// The services the form says it needs, in the order they were added.
    pub fn needs(&self) -> &[String] {
        &self.shown.needs
    }

    pub fn ready_field(&self, kind: ReadyKind) -> Option<&Entity<InputState>> {
        let at = ReadyKind::ALL.iter().position(|k| *k == kind)?;
        self.fields.as_ref().map(|f| &f.ready.ready[at])
    }

    pub fn url_field(&self, kind: AddressKind) -> Option<&Entity<InputState>> {
        let at = AddressKind::ALL.iter().position(|k| *k == kind)?;
        self.fields.as_ref().map(|f| &f.ready.url[at])
    }

    fn fields(&mut self, window: &mut Window, cx: &mut Context<Self>) -> &Fields {
        if self.fields.is_none() {
            let name = line_field("mongo", window, cx);
            let line = line_field("docker compose up", window, cx);
            let folder = line_field("~/tools/docker/mongo", window, cx);
            let needs = line_field("Add a service…", window, cx);
            let ready = ReadyFields::new(true, window, cx);
            // Typing clears what a refusal said.
            for input in [&name, &line, &folder].into_iter().chain(ready.inputs()) {
                self._subscriptions
                    .push(cx.subscribe(input, |this, _, event, cx| {
                        if matches!(event, InputEvent::Change) && this.form_error.take().is_some() {
                            cx.notify();
                        }
                    }));
            }
            self.fields = Some(Fields {
                name,
                line,
                folder,
                needs,
                ready,
            });
        }
        self.fields.as_ref().expect("made above")
    }

    /// "New service", or Edit on one: the form, filled with it; `services` are the machine's.
    fn open(
        &mut self,
        info: Option<&ServiceInfo>,
        services: Vec<(String, String)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.fields(window, cx);
        let fields = self.fields.as_ref().expect("made above");
        let shown = info.cloned().unwrap_or_default();
        for (field, text) in [
            (&fields.name, &shown.name),
            (&fields.line, &shown.line),
            (
                &fields.folder,
                shown.folder.as_ref().unwrap_or(&String::new()),
            ),
        ] {
            let text = text.clone();
            field.update(cx, |f, cx| f.set_value(text, window, cx));
        }
        fields.ready.fill(&shown.ready, &shown.url, window, cx);
        fields.needs.update(cx, |f, cx| f.set_value("", window, cx));
        let focus = if info.is_some() {
            &fields.line
        } else {
            &fields.name
        }
        .read(cx)
        .focus_handle(cx);
        window.focus(&focus, cx);
        self.services = services;
        self.form.open(info.map(|info| info.name.clone()));
        self.shown = shown;
        self.form_error = None;
        cx.notify();
    }

    pub fn close(&mut self, cx: &mut Context<Self>) {
        self.form.close();
        self.form_error = None;
        cx.notify();
    }

    fn toggle_ask(&mut self, cx: &mut Context<Self>) {
        self.shown.ask_before_running = !self.shown.ask_before_running;
        cx.notify();
    }

    fn set_needs(&mut self, needs: Vec<String>, cx: &mut Context<Self>) {
        self.shown.needs = needs;
        cx.notify();
    }

    fn choose_ready(&mut self, kind: Option<ReadyKind>, cx: &mut Context<Self>) {
        self.shown.ready = kind.map(|kind| (kind, String::new()));
        self.form_error = None;
        cx.notify();
    }

    fn choose_url(&mut self, kind: Option<AddressKind>, cx: &mut Context<Self>) {
        self.shown.url = kind.map(|kind| (kind, String::new()));
        self.form_error = None;
        cx.notify();
    }

    /// Saves the form: a new service, or the one being edited.
    pub fn save(&mut self, cx: &mut Context<Self>) {
        let (Some(original), Some(fields)) = (self.form.on().cloned(), self.fields.as_ref()) else {
            return;
        };
        let value = |field: &Entity<InputState>| field.read(cx).value().trim().to_owned();
        let name = original.clone().unwrap_or_else(|| value(&fields.name));
        let ready = self.shown.ready.as_ref().map(|(kind, _)| *kind);
        let url = self.shown.url.as_ref().map(|(kind, _)| *kind);
        let (ready, url) = fields.ready.params(ready, url, cx);
        let mut params = json!({
            "name": name,
            "line": value(&fields.line),
            "needs": self.shown.needs,
            "ready": ready,
            "url": url,
            "ask_before_running": self.shown.ask_before_running,
        });
        // The daemon gives the folder resolved (`~` expanded, the home for none): sent back as it
        // is, it would rewrite the file's `~/…` or give a folder to one that had none. It is sent
        // only when the user changed it; `""` puts it back in the home.
        let folder = value(&fields.folder);
        if original.is_none() || Some(&folder) != self.shown.folder.as_ref() {
            params["folder"] = folder.into();
        }
        let (method, writing) = match original {
            Some(_) => ("service.edit", Writing::Saved(name)),
            None => ("service.add", Writing::Added(name)),
        };
        let asked = self.form.ask(writing);
        self.form_error = None;
        self.page
            .update(cx, |page, cx| page.write(method, params, asked, cx))
            .ok();
        cx.notify();
    }

    /// The daemon's answer to a write: the form it was asked from closes, or says why under its
    /// fields. Whether that form was still open.
    fn written(
        &mut self,
        asked: &For<Writing>,
        refused: Option<&str>,
        cx: &mut Context<Self>,
    ) -> bool {
        let its = self.form.answered(asked, refused.is_none());
        if its {
            self.form_error = refused.map(|why| why.to_owned().into());
            cx.notify();
        }
        its
    }
}

impl Render for ServiceForm {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let this = cx.entity().downgrade();
        let title = match self.form.on() {
            Some(Some(name)) => format!("Service {name}"),
            _ => "New service".to_owned(),
        };
        let modal = crate::dialogs::modal("service-modal", title, self.form.is_open(), cx)
            .sentence(
                "A program of the machine every project shares: run once, started by the tasks \
                 that need it. Never through a shell.",
            )
            .on_close(move |_, cx| {
                this.update(cx, |this, cx| this.close(cx)).ok();
            });
        let (Some(original), Some(fields)) = (self.form.on().cloned(), self.fields.as_ref()) else {
            return modal;
        };
        let p = palette(cx);
        let name = match &original {
            Some(name) => div()
                .id("service-name")
                .h(px(32.))
                .flex()
                .items_center()
                .mono_code()
                .text_color(p.mute)
                .child(SharedString::from(name.clone()))
                .test_support()
                .into_any_element(),
            None => boxed_short("service-name", Input::new(&fields.name), cx).into_any_element(),
        };
        let ask = Switch::new(
            "service-flag-ask_before_running",
            self.shown.ask_before_running,
            "Ask before each start",
        )
        .hint("Each start by an agent waits for you, or for the judge in Auto.")
        .on_click(cx.listener(|this, _, _, cx| this.toggle_ask(cx)));
        let needs = fields.needs.clone();
        let body = div()
            .id("service-form")
            .flex()
            .flex_col()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(space::LG)
                    .child(
                        Section::new("service-section-run", "What it runs")
                            .tag("required")
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap(space::LG)
                                    .child(
                                        Field::new("service-name-field", "Name", name)
                                            .hint("Tasks and agents name it by this name."),
                                    )
                                    .child(Field::new(
                                        "service-line-field",
                                        "Command line",
                                        boxed("service-line", Input::new(&fields.line), cx),
                                    )),
                            ),
                    )
                    .child(optional_line("service-optional", cx))
                    .child(
                        Section::new("service-section-where", "Where it runs")
                            .sentence("The home folder when left empty.")
                            .child(
                                Field::new(
                                    "service-folder-field",
                                    "Folder",
                                    boxed("service-folder", Input::new(&fields.folder), cx),
                                )
                                .hint("Absolute, or ~/…"),
                            ),
                    )
                    .child(needs_field(
                        "service",
                        &needs,
                        Some(Ok(&self.services)),
                        original.as_deref().or(Some(self.shown.name.as_str())),
                        &self.shown.needs,
                        |this: &mut Self, needs, cx| this.set_needs(needs, cx),
                        cx,
                    ))
                    .child(ready_and_url(
                        "service",
                        true,
                        &fields.ready,
                        None,
                        self.shown.ready.as_ref().map(|(kind, _)| *kind),
                        self.shown.url.as_ref().map(|(kind, _)| *kind),
                        |this: &mut Self, kind, cx| this.choose_ready(kind, cx),
                        |this: &mut Self, kind, cx| this.choose_url(kind, cx),
                        cx,
                    ))
                    .child(Section::new("service-section-agents", "Agents").child(ask)),
            )
            .test_support();
        // What a modal keeps in sight is a column without a gap: nothing to fold but the line.
        let error = problem_line("service-error", self.form_error.clone(), px(0.), cx);
        modal.child(body).kept(error).action(
            Button::primary(
                "save-service",
                if original.is_some() { "Save" } else { "Add" },
            )
            .disabled(self.form.is_waiting())
            .on_click(cx.listener(|this, _, _, cx| this.save(cx))),
        )
    }
}

// ── The page ───────────────────────────────────────────────────────────────────────────────────

/// The services page, reached from the top bar: the machine's, not a project's.
pub struct ServicesPage {
    shell: crate::commands::ShellOf,
    listed: Option<Vec<ServiceInfo>>,
    /// Why the list cannot be read.
    problem: Option<SharedString>,
    /// The rows as drawn: a removed service folds away before it is gone.
    rows: Listing<ServiceInfo>,
    menus: HashMap<String, Entity<Menu>>,
    /// Each service's mark, kept while it is listed: it turns as its state changes.
    marks: HashMap<String, (Entity<Status>, Entity<StateIcon>)>,
    form: Entity<ServiceForm>,
    /// The services saved and not read again, on which Edit waits.
    unread: Unread,
    /// The service whose removal is asked.
    confirming: Option<String>,
    /// The service whose stop is asked, since something running needs it.
    stopping: Option<String>,
    /// The service the stop's confirmation names and what runs and needs it, kept while it
    /// fades away.
    stop_asked: (String, Vec<String>),
    /// What the confirmation names, kept while it fades away.
    asked: String,
    /// The services being started or stopped: their buttons wait.
    acting: HashSet<String>,
    panel: Entity<CommandPanel>,
    /// The drawer a service's output slides in with, over the page.
    drawer: Entity<Drawer>,
    _drawer: Subscription,
    /// The run whose output is open.
    watching: Option<String>,
    /// Reads the open output again each second.
    ticker: Option<Task<()>>,
    narrow: bool,
    scroll: ScrollHandle,
    /// Every tunnel this machine carries to the runs of other machines, once the daemon said.
    tunnels: Option<Vec<crate::tunnels::Tunnel>>,
    tunnel_rows: Listing<crate::tunnels::Tunnel>,
    /// It is shown in the settings, as their subject (`services/page.rs`), rather than alone.
    in_settings: bool,
    /// The services unfolded there.
    unfolded: HashSet<String>,
    /// The last lines each run said, as those show them.
    last_said: HashMap<String, Vec<String>>,
    /// All that a service says, and what slides in over the settings with it.
    said: Entity<said::Said>,
    said_drawer: Entity<Drawer>,
    _said: Subscription,
    /// The service it is open on.
    said_of: Option<String>,
}

impl ServicesPage {
    pub fn new(
        shell: crate::commands::ShellOf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let this = cx.entity().downgrade();
        let said = cx.new(|cx| said::Said::new(this.clone(), window, cx));
        let said_drawer = cx.new(|cx| Drawer::detail("service-said-drawer", said.clone(), cx));
        let _said = cx.subscribe(&said_drawer, |this, _, _: &Closed, cx| this.close_said(cx));
        let form = cx.new(|_| ServiceForm::new(this.clone()));
        let panel = cx.new(|_| CommandPanel::new(this));
        let drawer = cx.new(|cx| Drawer::detail("service-drawer", panel.clone(), cx));
        let _drawer = cx.subscribe(&drawer, |this, _, _: &Closed, cx| this.close_output(cx));
        let unread = Unread::of(&shell, "services");
        Self {
            shell,
            listed: None,
            problem: None,
            rows: Listing::default(),
            menus: HashMap::new(),
            marks: HashMap::new(),
            form,
            unread,
            confirming: None,
            asked: String::new(),
            stopping: None,
            stop_asked: Default::default(),
            acting: HashSet::new(),
            panel,
            drawer,
            _drawer,
            watching: None,
            ticker: None,
            narrow: false,
            scroll: ScrollHandle::new(),
            tunnels: None,
            tunnel_rows: Listing::default(),
            in_settings: false,
            unfolded: HashSet::new(),
            last_said: HashMap::new(),
            said,
            said_drawer,
            _said,
            said_of: None,
        }
    }

    /// The services as last listed; `None` until the daemon has said.
    pub fn services(&self) -> Option<&[ServiceInfo]> {
        self.listed.as_deref()
    }

    pub fn problem(&self) -> Option<&str> {
        self.problem.as_deref()
    }

    pub fn form(&self) -> &Entity<ServiceForm> {
        &self.form
    }

    pub fn panel(&self) -> &Entity<CommandPanel> {
        &self.panel
    }

    pub fn is_confirming(&self) -> bool {
        self.confirming.is_some()
    }

    /// Why the service whose removal is asked cannot be removed: the tasks and the services
    /// that need it. The confirmation says it, and its button is disabled then.
    pub fn removal_refused(&self) -> Option<String> {
        let name = &self.asked;
        let listed = self.listed.as_deref().unwrap_or_default();
        let mut needing: Vec<String> = Vec::new();
        if let Some(info) = listed.iter().find(|s| &s.name == name)
            && !info.needed_by.is_empty()
        {
            needing.push(format!("the tasks of {}", info.needed_said()));
        }
        let services: Vec<&str> = listed
            .iter()
            .filter(|s| s.needs.contains(name))
            .map(|s| s.name.as_str())
            .collect();
        if !services.is_empty() {
            needing.push(format!("the services {}", services.join(", ")));
        }
        (!needing.is_empty()).then(|| {
            format!(
                "{} need it: change them first.",
                capitalized(&needing.join(" and "))
            )
        })
    }

    /// Whether the open output is read again each second.
    pub fn follows_output(&self) -> bool {
        self.ticker.is_some()
    }

    pub fn set_narrow(&mut self, narrow: bool, cx: &mut Context<Self>) {
        if self.narrow != narrow {
            self.narrow = narrow;
            cx.notify();
        }
    }

    /// Opened afresh: its rows enter again, one after another, and the list is read.
    pub fn opened(&mut self, cx: &mut Context<Self>) {
        self.rows = Listing::default();
        self.read(cx);
        self.read_tunnels(cx);
        cx.notify();
    }

    /// Asks the daemon for the tunnels this machine carries: a command line or another window
    /// opens some too.
    fn read_tunnels(&self, cx: &mut App) {
        crate::commands::perform_later(
            &self.shell,
            Command::Ask {
                method: "tunnel.list".to_owned(),
                params: json!({}),
                then: crate::extensions::Then::Tunnels(crate::tunnels::Then::Listed),
            },
            cx,
        );
    }

    /// Close: the daemon closes it, whoever opened it.
    fn close_tunnel(&self, id: &str, cx: &mut App) {
        crate::commands::perform_later(
            &self.shell,
            Command::Ask {
                method: "tunnel.close".to_owned(),
                params: json!({"tunnel": id}),
                then: crate::extensions::Then::Tunnels(crate::tunnels::Then::Closed {
                    id: id.to_owned(),
                }),
            },
            cx,
        );
    }

    /// What the daemon answered about the tunnels.
    pub fn tunnels_answered(
        &mut self,
        then: crate::tunnels::Then,
        answer: Result<Value, String>,
        cx: &mut Context<Self>,
    ) {
        match (then, answer) {
            (crate::tunnels::Then::Listed, Ok(listed)) => {
                let all: Vec<crate::tunnels::Tunnel> = listed["tunnels"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(crate::tunnels::Tunnel::listed)
                    .collect();
                self.tunnel_rows.sync(
                    all.iter().map(|tunnel| (tunnel.id.clone(), tunnel.clone())),
                    cx.background_executor().now(),
                    cx.reduce_motion(),
                );
                self.tunnels = Some(all);
            }
            (crate::tunnels::Then::Listed, Err(_)) => {}
            (crate::tunnels::Then::Closed { .. }, Ok(_)) => self.read_tunnels(cx),
            (crate::tunnels::Then::Closed { .. }, Err(why)) => {
                toast(Toast::failure("Tunnel not closed").detail(why), cx);
                self.read_tunnels(cx);
            }
        }
        cx.notify();
    }

    /// The Tunnels section: what this machine carries, by machine, each with Close.
    fn tunnels_section(&self, cx: &mut Context<Self>) -> Section {
        let p = palette(cx);
        let drawn: Vec<(String, Placement, crate::tunnels::Tunnel)> = self
            .tunnel_rows
            .rows()
            .map(|row| (row.key.to_owned(), row.placement, row.value.clone()))
            .collect();
        let mut machines: Vec<String> = Vec::new();
        for (_, _, tunnel) in &drawn {
            if !machines.contains(&tunnel.machine) {
                machines.push(tunnel.machine.clone());
            }
        }
        let mut groups = stack(space::MD);
        for machine in machines {
            let mut list = ListCard::new(format!("tunnels-list-{machine}"));
            for (key, placement, tunnel) in drawn.iter().filter(|(_, _, t)| t.machine == machine) {
                let (this, id) = (cx.entity().downgrade(), tunnel.id.clone());
                let row = ListRow::new(
                    ElementId::Name(format!("tunnels-row-{key}").into()),
                    tunnel.said(),
                )
                .mono()
                .leading(icon(glyphs::MACHINES).size(px(14.)).text_color(p.faint))
                .line(format!("Run {}, port {}", tunnel.run, tunnel.port))
                .trailing(
                    Button::quiet(
                        ElementId::Name(format!("tunnels-row-{key}-close").into()),
                        "Close",
                    )
                    .on_click(move |_, _, cx| {
                        cx.stop_propagation();
                        this.update(cx, |this, cx| this.close_tunnel(&id, cx)).ok();
                    }),
                );
                list = list.item(
                    ElementId::Name(format!("tunnels-item-{key}").into()),
                    *placement,
                    row,
                );
            }
            groups = groups.child(
                div()
                    .flex()
                    .flex_col()
                    .gap(space::SM)
                    .child(
                        div()
                            .id(ElementId::Name(format!("tunnels-machine-{machine}").into()))
                            .text_detail()
                            .text_color(p.mute)
                            .reads(SharedString::from(machine.clone()))
                            .child(SharedString::from(machine.clone()))
                            .test_support(),
                    )
                    .child(list),
            );
        }
        Section::new("tunnels", "Tunnels")
            .count(self.tunnel_rows.len().to_string())
            .sentence(
                "What this machine carries to the runs of your other machines. Close one to free \
                 its port.",
            )
            .child(groups)
    }

    /// Asks the daemon for the list.
    pub fn read(&self, cx: &mut App) {
        perform_later(&self.shell, Command::Services, cx);
    }

    /// The daemon's list.
    pub fn listed(
        &mut self,
        read: u64,
        listed: Result<Vec<ServiceInfo>, String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.unread.is_old(read) {
            return;
        }
        let known = listed.is_ok();
        let problem = listed.as_ref().err().map(|why| why.clone().into());
        // Read each second in the settings of another machine: the same list draws nothing.
        let mut changed = self.problem != problem;
        self.problem = problem;
        if let Ok(list) = listed
            && self.listed.as_ref() != Some(&list)
        {
            self.listed = Some(list);
            changed = true;
        }
        if known && let Some([name, _]) = self.unread.read(read, cx) {
            self.edit(Some(&name), window, cx);
            changed = true;
        }
        if changed {
            if self.in_settings {
                self.listed_in_settings(cx);
            }
            cx.notify();
        }
    }

    /// Opens the form on a new service, or on one. One whose save is not read again yet opens once
    /// it is: filled with what it was, it would be saved back so.
    pub fn edit(&mut self, name: Option<&str>, window: &mut Window, cx: &mut Context<Self>) {
        self.unread.forget(cx);
        if name.is_some_and(|name| self.unread.waits(name, cx)) {
            self.read(cx);
            return;
        }
        let listed = self.listed.clone().unwrap_or_default();
        let info = name.and_then(|name| listed.iter().find(|s| s.name == name));
        let services = listed
            .iter()
            .map(|s| (s.name.clone(), s.line.clone()))
            .collect();
        self.form
            .update(cx, |form, cx| form.open(info, services, window, cx));
    }

    fn write(&mut self, method: &'static str, params: Value, asked: For<Writing>, cx: &mut App) {
        if let Writing::Saved(name) = &asked.what {
            self.unread.saving(name, name, &asked, cx);
        }
        let command = Command::ServiceWrite {
            method,
            params,
            asked,
        };
        perform_later(&self.shell, command, cx);
    }

    /// The daemon's answer to a write: the list, read again, shows it; a refusal of
    /// the form it was asked from stays in it, and another opened since is left as it is.
    pub fn written(
        &mut self,
        asked: For<Writing>,
        refused: Option<String>,
        cx: &mut Context<Self>,
    ) {
        let its = self
            .form
            .update(cx, |form, cx| form.written(&asked, refused.as_deref(), cx));
        self.read(cx);
        match refused {
            None => {}
            Some(why) if !its => {
                let said = match asked.what {
                    Writing::Added(name) => format!("The service {name} was not added"),
                    Writing::Saved(name) => format!("The service {name} was not saved"),
                    Writing::Removed(name) => format!("The service {name} was not removed"),
                };
                toast(Toast::failure(said).detail(why), cx)
            }
            Some(_) => {}
        }
        cx.notify();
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
        let asked = For::no_form(Writing::Removed(name.to_owned()));
        self.write("service.remove", json!({"name": name}), asked, cx);
        cx.notify();
    }

    /// Starts the service, and what it needs first.
    pub fn start(&mut self, name: &str, cx: &mut Context<Self>) {
        self.act(name, true, false, cx);
    }

    /// Stops the service. Something running needs it: a confirmation asks first, which says
    /// what goes on without it; nothing does: it asks nothing, it is the user who clicks.
    pub fn stop(&mut self, name: &str, cx: &mut Context<Self>) {
        let listed = self.listed.as_deref().unwrap_or_default();
        let needed = listed
            .iter()
            .find(|s| s.name == name)
            .map(|s| s.needed_now.clone())
            .unwrap_or_default();
        if !needed.is_empty() {
            self.stopping = Some(name.to_owned());
            self.stop_asked = (name.to_owned(), needed);
            cx.notify();
            return;
        }
        self.act(name, false, false, cx);
    }

    /// The confirmation's Stop: stopped, whatever needs it.
    fn stop_confirmed(&mut self, name: &str, cx: &mut Context<Self>) {
        self.stopping = None;
        self.act(name, false, true, cx);
    }

    fn act(&mut self, name: &str, start: bool, force: bool, cx: &mut Context<Self>) {
        if !self.acting.insert(name.to_owned()) {
            return;
        }
        let name = name.to_owned();
        perform_later(&self.shell, Command::ServiceAct { name, start, force }, cx);
        cx.notify();
    }

    /// The daemon started or stopped the service, which its row says, or refused: a toast says why. A stop
    /// refused because something running needs it (`needed`), which started since the list was
    /// read, is asked in the confirmation instead, with what needs it as the daemon's data says.
    pub fn acted(
        &mut self,
        name: &str,
        start: bool,
        answer: Result<Value, String>,
        needed: Option<Vec<String>>,
        cx: &mut Context<Self>,
    ) {
        self.acting.remove(name);
        if let (false, Some(needed)) = (start, needed) {
            self.stopping = Some(name.to_owned());
            self.stop_asked = (name.to_owned(), needed);
            self.read(cx);
            cx.notify();
            return;
        }
        let said = match (start, answer) {
            (true, Ok(answer)) => match answer["service"]["state"].as_str() {
                Some("outside") => Some(
                    Toast::success(format!("{name} runs outside Flottille"))
                        .detail("It answered already: nothing was started."),
                ),
                _ if names_of(&answer["started"]).is_empty() => {
                    Some(Toast::success(format!("{name} runs already")))
                }
                // Its row says that it runs, and those of what it needs.
                _ => None,
            },
            (false, Ok(_)) => None,
            (true, Err(why)) => Some(Toast::failure(format!("{name} did not start")).detail(why)),
            (false, Err(why)) => {
                Some(Toast::failure(format!("{name} was not stopped")).detail(why))
            }
        };
        if let Some(said) = said {
            toast(said, cx);
        }
        self.read(cx);
        cx.notify();
    }

    /// The service whose run is `run`.
    fn service_of_run(&self, run: &str) -> Option<String> {
        self.listed
            .iter()
            .flatten()
            .find(|s| s.run.as_deref() == Some(run))
            .map(|s| s.name.clone())
    }

    /// The drawer's Stop.
    pub fn stop_run(&mut self, run: &str, cx: &mut Context<Self>) {
        if let Some(name) = self.service_of_run(run) {
            self.stop(&name, cx);
        }
    }

    /// The drawer's Restart: a service runs once, so it starts it again when it no longer runs.
    pub fn start_run(&mut self, run: &str, cx: &mut Context<Self>) {
        if let Some(name) = self.service_of_run(run) {
            self.start(&name, cx);
        }
        self.panel
            .update(cx, |panel, cx| panel.restart_refused(run, cx));
    }

    /// Opens a service's output in the drawer, followed live.
    pub fn open_output(&mut self, name: &str, cx: &mut Context<Self>) {
        let run = self
            .listed
            .iter()
            .flatten()
            .find(|s| s.name == name)
            .and_then(|s| s.run.clone());
        if let Some(run) = run {
            self.open_run(&run, cx);
        }
    }

    pub fn open_run(&mut self, run: &str, cx: &mut Context<Self>) {
        self.watching = Some(run.to_owned());
        self.panel.update(cx, |panel, cx| panel.open(run, cx));
        self.drawer.update(cx, |drawer, cx| drawer.open(cx));
        self.read_output(cx);
        self.follow(cx);
    }

    pub fn close_output(&mut self, cx: &mut Context<Self>) {
        self.watching = None;
        self.follow(cx);
        self.panel.update(cx, |panel, cx| panel.close(cx));
        self.drawer.update(cx, |drawer, cx| drawer.close(cx));
    }

    fn read_output(&self, cx: &mut App) {
        for run in self.followed() {
            self.read_run(run, cx);
        }
    }

    fn read_run(&self, run: String, cx: &mut App) {
        perform_later(&self.shell, Command::ServiceOutput { run }, cx);
    }

    /// Reads each second what is on the screen and goes on, while something does.
    fn follow(&mut self, cx: &mut Context<Self>) {
        if self.followed().is_empty() && !self.asks_what_changes() {
            self.ticker = None;
            return;
        }
        if self.ticker.is_some() {
            return;
        }
        self.ticker = Some(cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(OUTPUT_EVERY).await;
                // GPUI Fast takes any update of an entity for a change, and draws: neither the page
                // nor the window is touched to ask.
                let asked = this.read_with(cx, |this, cx| {
                    let Some(shell) = this.shell.upgrade() else {
                        return;
                    };
                    let outputs = this.followed().into_iter();
                    let outputs = outputs.map(|run| Command::ServiceOutput { run });
                    let list = this.asks_what_changes().then_some(Command::Services);
                    for command in outputs.chain(list) {
                        shell.read(cx).perform_on(this.shell.machine(), command);
                    }
                });
                if asked.is_err() {
                    break;
                }
            }
        }));
    }

    /// The output the daemon gave of the open run.
    pub fn output(&mut self, output: Option<CommandOutput>, cx: &mut Context<Self>) {
        if let Some(output) = output {
            if self.in_settings {
                self.heard(output, cx);
                return;
            }
            let row = output.row.clone();
            self.panel.update(cx, |panel, cx| {
                panel.set_rows(&[row], cx);
                panel.set(output, cx);
            });
        }
    }

    fn menu(&mut self, name: &str, cx: &mut Context<Self>) -> Entity<Menu> {
        let this = cx.entity().downgrade();
        let (change, takes_away) = match self.in_settings {
            true => (
                say!("common.change"),
                say!("settings.subjects.services.remove"),
            ),
            false => ("Edit", "Remove…"),
        };
        menu_of(&mut self.menus, "service", name, cx, move |name, menu| {
            let (edit, remove) = (this.clone(), this.clone());
            let (to_edit, to_remove) = (name.to_owned(), name.to_owned());
            menu.entry(
                format!("edit-service-{name}"),
                change,
                None,
                move |window, cx| {
                    edit.update(cx, |this, cx| this.edit(Some(&to_edit), window, cx))
                        .ok();
                },
            )
            .danger(
                format!("remove-service-{name}"),
                takes_away,
                move |_, cx| {
                    remove
                        .update(cx, |this, cx| this.remove(&to_remove, cx))
                        .ok();
                },
            )
        })
    }

    fn mark(&mut self, info: &ServiceInfo, cx: &mut Context<Self>) -> Entity<StateIcon> {
        let state = info.mark();
        let (status, icon) = self.marks.entry(info.name.clone()).or_insert_with(|| {
            let status = cx.new(|_| Status::new(state));
            let icon = {
                let status = status.clone();
                cx.new(|cx| StateIcon::new(status, cx))
            };
            (status, icon)
        });
        if status.read(cx).state() != state {
            status.update(cx, |status, cx| status.set(state, cx));
        }
        icon.clone()
    }

    /// The mark of its state: the spinner while it starts, the solid dot of one that is up.
    fn state_mark(
        &mut self,
        info: &ServiceInfo,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let p = palette(cx);
        let name = &info.name;
        let icon = self.mark(info, cx);
        div()
            .id(ElementId::Name(format!("service-mark-{name}").into()))
            .reads(SharedString::from(info.state_said().to_owned()))
            .child(ready_mark(
                ElementId::Name(format!("service-state-{name}").into()),
                ElementId::Name(format!("service-dot-{name}").into()),
                // Up: ready, or running when it says no ready. Nothing turns while it runs.
                match info.state.as_str() {
                    "ready" | "running" => Readied::Ready,
                    _ => Readied::Starting,
                },
                Some(icon.into_any_element()),
                &p,
                window,
                cx,
            ))
            .test_support()
    }

    /// Start, or Stop once it runs: the one fades into the other.
    fn act_button(
        &self,
        info: &ServiceInfo,
        start: &'static str,
        stop: &'static str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let name = &info.name;
        let runs = info.runs();
        let t = fade(
            ElementId::Name(format!("service-act-{name}").into()),
            runs,
            HOVER,
            window,
            cx,
        );
        let waiting = self.acting.contains(name);
        let start = {
            let name = name.clone();
            Button::secondary(
                ElementId::Name(format!("service-start-{name}").into()),
                start,
            )
            .leading(Icon::Play)
            .disabled(waiting)
            .on_click(cx.listener(move |this, _, _, cx| {
                cx.stop_propagation();
                this.start(&name, cx);
            }))
        };
        let stop = {
            let name = name.clone();
            Button::quiet(ElementId::Name(format!("service-stop-{name}").into()), stop)
                .leading(glyphs::STOP)
                .disabled(waiting)
                .on_click(cx.listener(move |this, _, _, cx| {
                    cx.stop_propagation();
                    this.stop(&name, cx);
                }))
        };
        // The one leaving sits over the one coming, which gives the frame its size.
        let layer = |shown: f32, over: bool| {
            div()
                .opacity(shown)
                .when(over, |d| d.absolute().top_0().right_0())
        };
        div()
            .relative()
            .flex_none()
            .when(t < 1.0, |d| d.child(layer(1.0 - t, runs).child(start)))
            .when(t > 0.0, |d| d.child(layer(t, !runs).child(stop)))
            .into_any_element()
    }

    fn row(&mut self, info: &ServiceInfo, window: &mut Window, cx: &mut Context<Self>) -> ListRow {
        let p = palette(cx);
        let name = info.name.clone();
        let menu = self.menu(&name, cx);
        let mark = self.state_mark(info, window, cx);
        let id = |part: &str| ElementId::Name(format!("service-{part}-{name}").into());
        let folder = info.folder.clone().unwrap_or_else(|| "the home".into());
        let mut lines: Vec<AnyElement> = vec![
            LabelledLine::new(
                id("folder"),
                Icon::Folder,
                "Folder",
                SharedString::from(folder.clone()),
            )
            .child(SharedString::from(folder))
            .into_any_element(),
        ];
        if !info.needs.is_empty() {
            lines.push(needs_line(id("needs"), &info.needs).into_any_element());
        }
        if !info.needed_by.is_empty() {
            let said = info.needed_running_said();
            let value = self.needed_value(info, &p, window, cx);
            lines.push(
                LabelledLine::new(id("needed"), Icon::Folder, "Needed by", said)
                    .child(value)
                    .into_any_element(),
            );
        }
        // What comes and goes with its state unfolds and folds away.
        let link_id = id("link");
        let address = info.address.as_ref().map(|url| {
            let run = info.run.clone();
            LabelledLine::new(
                id("address"),
                glyphs::GLOBE,
                "Address",
                SharedString::from(url.clone()),
            )
            .child(address_link(
                link_id.clone(),
                url,
                gpui_design_system::TextStep::Code,
                move |url, cx| crate::tunnels::open_address(run.as_deref(), url, cx),
                window,
                cx,
            ))
            .into_any_element()
        });
        lines.push(
            presence(
                id("address-line"),
                address.is_some(),
                address.unwrap_or_else(|| div().into_any_element()),
            )
            .into_any_element(),
        );
        let why = (info.state == "failed").then(|| info.why.clone().unwrap_or_default());
        let why_id = id("why");
        lines.push(
            presence_of(id("why-line"), why.map(SharedString::from), move |why| {
                LabelledLine::new(why_id.clone(), Icon::Warning, "Why", why.clone())
                    .child(div().text_color(p.fail).child(why))
                    .into_any_element()
            })
            .into_any_element(),
        );
        let outside = (info.state == "outside").then(|| {
            format!(
                "It answered before Flottille started it: Flottille did not start it and does \
                 not stop it. Start runs {} once it no longer answers.",
                info.line
            )
        });
        let outside_id = id("outside");
        lines.push(
            presence_of(
                id("outside-line"),
                outside.map(SharedString::from),
                move |said| {
                    div()
                        .id(outside_id.clone())
                        .reads(said.clone())
                        .pt(space::XS)
                        .text_detail()
                        .text_color(p.mute)
                        .child(said)
                        .test_support()
                        .into_any_element()
                },
            )
            .into_any_element(),
        );
        let stopped = (!info.needs_stopped.is_empty() && info.runs()).then(|| {
            format!(
                "What it needs is not running: {}.",
                info.needs_stopped.join(", ")
            )
        });
        let stopped_id = id("needs-stopped");
        lines.push(
            presence_of(
                id("needs-stopped-line"),
                stopped.map(SharedString::from),
                move |said| {
                    div()
                        .id(stopped_id.clone())
                        .reads(said.clone())
                        .text_detail()
                        .text_color(p.wait_ink())
                        .child(said)
                        .test_support()
                        .into_any_element()
                },
            )
            .into_any_element(),
        );
        let output = info.run.is_some().then(|| {
            let name = info.name.clone();
            Button::icon(
                ElementId::Name(format!("service-output-{name}").into()),
                Icon::Terminal,
                "Output",
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                cx.stop_propagation();
                this.open_output(&name, cx);
            }))
        });
        let trailing = div()
            .flex()
            .items_center()
            .gap(space::SM)
            .children(output)
            .child(self.act_button(info, "Start", "Stop", window, cx));
        let mut row = ListRow::new(
            ElementId::Name(format!("service-{}", info.name).into()),
            SharedString::from(info.name.clone()),
        )
        .mono()
        .leading(mark)
        .meta(SharedString::from(info.state_said().to_owned()))
        .line(SharedString::from(info.line.clone()))
        .mono_line()
        .below(div().pt(space::XS).flex().flex_col().children(lines))
        .trailing(trailing)
        .more(menu);
        if info.ask_before_running {
            row = row.tag("asks");
        }
        let edit = info.name.clone();
        let row = said_opening(row, self.unread.is_awaited(&info.name, cx));
        row.on_click(cx.listener(move |this, _, window, cx| this.edit(Some(&edit), window, cx)))
    }

    /// The projects whose tasks need the service, a running mark fading in beside each task that
    /// runs now and out once it ends.
    fn needed_value(
        &self,
        info: &ServiceInfo,
        p: &Palette,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let mut projects: Vec<AnyElement> = Vec::new();
        for (at, (project, tasks)) in info.needed_by.iter().enumerate() {
            let mut pieces: Vec<AnyElement> = Vec::new();
            pieces.push(SharedString::from(format!("{project} (")).into_any_element());
            for (n, task) in tasks.iter().enumerate() {
                let key = format!("service-running-{}-{project}-{task}", info.name);
                let t = fade(
                    ElementId::Name(format!("{key}-fade").into()),
                    info.task_runs(project, task),
                    HOVER,
                    window,
                    cx,
                );
                pieces.push(SharedString::from(task.clone()).into_any_element());
                if t > 0.0 {
                    pieces.push(
                        div()
                            .id(ElementId::Name(key.into()))
                            // It opens its place as it fades in, and closes it as it fades out.
                            .ml(px(4. * t))
                            .w(px(6. * t))
                            .h(px(6.))
                            .rounded_full()
                            .bg(p.run)
                            .opacity(t)
                            .test_support()
                            .into_any_element(),
                    );
                }
                if n + 1 < tasks.len() {
                    pieces.push(SharedString::from(", ").into_any_element());
                }
            }
            pieces.push(SharedString::from(")").into_any_element());
            if at + 1 < info.needed_by.len() {
                pieces.push(SharedString::from(";").into_any_element());
            }
            projects.push(
                div()
                    .flex()
                    .items_center()
                    .children(pieces)
                    .into_any_element(),
            );
        }
        div()
            .flex()
            .items_center()
            .gap(space::SM)
            .children(projects)
            .into_any_element()
    }

    /// The rows as they are now, each with where it is in its motion.
    fn drawn(&mut self, cx: &mut Context<Self>) -> Vec<(String, Placement, ServiceInfo)> {
        if let Some(listed) = self.listed.clone() {
            let now = cx.background_executor().now();
            let reduce = cx.reduce_motion();
            self.rows
                .sync(listed.into_iter().map(|s| (s.name.clone(), s)), now, reduce);
        }
        let drawn: Vec<_> = self
            .rows
            .rows()
            .map(|row| (row.key.to_owned(), row.placement, row.value.clone()))
            .collect();
        self.marks
            .retain(|name, _| drawn.iter().any(|(key, ..)| key == name));
        drawn
    }

    /// The confirmation of a stop that something running needs: its sentence names the service,
    /// and what goes on without it is said once, in the list under it.
    fn confirm_stop(&self, cx: &mut Context<Self>) -> Confirm {
        let p = palette(cx);
        let (name, needed) = self.stop_asked.clone();
        let said = format!("What runs and needs {name} goes on without it:");
        let lines = needed.into_iter().enumerate().map(|(at, what)| {
            let what = SharedString::from(what);
            div()
                .id(SharedString::from(format!("service-stopping-needed-{at}")))
                .reads(what.clone())
                .flex()
                .items_center()
                .gap(space::SM)
                .child(div().size(px(6.)).rounded_full().bg(p.run))
                .child(what)
                .test_support()
        });
        crate::dialogs::confirm(
            "service-stopping",
            format!("Stop {name}?"),
            self.stopping.is_some(),
            cx,
        )
        .sentence(SharedString::from(said.clone()))
        .action("Stop")
        .child(
            div()
                .id("service-stopping-needed")
                .reads(SharedString::from(said))
                .flex()
                .flex_col()
                .gap(space::XS)
                .text_detail()
                .text_color(p.mute)
                .children(lines)
                .test_support(),
        )
        .on_confirm(self.on_stop(cx))
        .on_cancel(self.on_kept(cx))
    }

    /// The asked stop, confirmed.
    fn on_stop(&self, cx: &Context<Self>) -> impl Fn(&mut Window, &mut App) + use<> {
        let (this, name) = (cx.entity().downgrade(), self.stop_asked.0.clone());
        move |_, cx| {
            this.update(cx, |this, cx| this.stop_confirmed(&name, cx))
                .ok();
        }
    }

    /// The asked stop, given up.
    fn on_kept(&self, cx: &Context<Self>) -> impl Fn(&mut Window, &mut App) + use<> {
        let this = cx.entity().downgrade();
        move |_, cx| {
            this.update(cx, |this, cx| {
                this.stopping = None;
                cx.notify();
            })
            .ok();
        }
    }

    /// The asked removal, confirmed.
    fn on_remove(&self, cx: &Context<Self>) -> impl Fn(&mut Window, &mut App) + use<> {
        let (this, name) = (cx.entity().downgrade(), self.asked.clone());
        move |_, cx| {
            this.update(cx, |this, cx| this.remove(&name, cx)).ok();
        }
    }

    /// The asked removal, given up.
    fn on_stays(&self, cx: &Context<Self>) -> impl Fn(&mut Window, &mut App) + use<> {
        let this = cx.entity().downgrade();
        move |_, cx| {
            this.update(cx, |this, cx| {
                this.confirming = None;
                cx.notify();
            })
            .ok();
        }
    }

    /// The confirmation of a removal: one that tasks or services need cannot be done, and says
    /// which.
    fn confirm(&self, cx: &mut Context<Self>) -> Confirm {
        let name = self.asked.clone();
        let refused = self.removal_refused().map(SharedString::from);
        crate::dialogs::confirm(
            "service-removal",
            format!("Remove the service {name}?"),
            self.confirming.is_some(),
            cx,
        )
        .sentence("No task can need it any more, and it leaves services.toml.")
        .action("Remove service")
        .refused(refused)
        .on_confirm(self.on_remove(cx))
        .on_cancel(self.on_stays(cx))
    }
}

fn capitalized(text: &str) -> String {
    let mut letters = text.chars();
    match letters.next() {
        Some(first) => first.to_uppercase().chain(letters).collect(),
        None => String::new(),
    }
}

impl Render for ServicesPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = palette(cx);
        if self.in_settings {
            return self.page(window, cx);
        }
        let drawn = self.drawn(cx);
        let mut list = ListCard::new("service-list");
        for (key, placement, info) in drawn {
            let row = self.row(&info, window, cx);
            list = list.item(
                ElementId::Name(format!("service-item-{key}").into()),
                placement,
                row,
            );
        }
        let count = self.rows.len();
        let empty = self.listed.as_ref().is_some_and(Vec::is_empty);
        let this = cx.entity().downgrade();
        let header = PageHeader::new("services-header", "Services").action(
            "add-service",
            "New service",
            Some(Icon::Plus),
            move |window, cx| {
                this.update(cx, |this, cx| this.edit(None, window, cx)).ok();
            },
        );
        let section = Section::new("services", "On this machine")
            .count(count.to_string())
            .sentence(
                "The programs every project shares: a database, a cache, an API. Each runs once \
                 for the whole machine; a task that needs one starts it first.",
            )
            .child(section_blocks(
                "services-blocks",
                count > 0 || empty || self.problem.is_some(),
                space::MD,
                stack(space::MD)
                    .child(presence("service-list-block", count > 0, list).space(space::MD))
                    .child(
                        presence(
                            "no-services-block",
                            empty,
                            EmptyLine::new(
                                "no-services",
                                glyphs::SERVICE,
                                "No service yet: add the programs your projects lean on (a \
                                 database, a cache, an API), so that their tasks start them when \
                                 they need them.",
                            ),
                        )
                        .space(space::MD),
                    )
                    .child(problem_line(
                        "services-problem",
                        self.problem.clone(),
                        space::MD,
                        cx,
                    )),
            ));
        let pad = if self.narrow { space::LG } else { space::XXL };
        let key = |part: &str| ElementId::Name(format!("enter-services-{part}").into());
        let has_tunnels = !self.tunnel_rows.is_empty();
        let tunnels = self.tunnels_section(cx);
        let column = div()
            .w_full()
            .max_w(space::COLUMN)
            .flex()
            .flex_col()
            .child(enter(key("header"), 0, header))
            .child(spaced(space::XXL, enter(key("list"), 1, section)))
            .child(presence("tunnels-section-block", has_tunnels, tunnels).space(space::XXL));
        div()
            .id("services-page-frame")
            .relative()
            .size_full()
            .text_color(p.text)
            .child(
                div()
                    .id("services-page")
                    .track_scroll(&self.scroll)
                    .size_full()
                    .overflow_y_scroll()
                    .flex()
                    .flex_col()
                    .items_center()
                    .px(pad)
                    .pt(space::XXL)
                    .pb(space::XXXL)
                    .child(column),
            )
            .child(self.form.clone())
            .child(self.confirm(cx))
            .child(self.confirm_stop(cx))
            // A service's output slides in over the page, which keeps its scroll beneath it.
            .child(self.drawer.clone())
            .into_any_element()
    }
}
