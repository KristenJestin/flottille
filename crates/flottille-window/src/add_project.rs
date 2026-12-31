//! Adding a project (`docs/projects.md`, "Adding a project"): the one form, opened from wherever a
//! project is chosen, and which gives it back to the form it came from ([`Then`]); with none, the
//! project's settings open. On which machine first, when the user has others that run agents
//! (choosing one shows it, as opening one of its sessions does); then what it is made from: a
//! folder (typed, or picked with the system's own dialog on this machine, picked from the folders
//! that machine lists on another: `docs/remote.md`, "Paths are picked, not typed"), or nothing.
//! What the daemon will do is shown before anything is written, by itself: once typing rests, or
//! at once for what is picked.

use std::path::PathBuf;
use std::time::Duration;

use flottille_protocol::Author;
use gpui_design_system::{
    Button, Field, Icon, ListCard, ListRow, RadioChoices, Select, SelectOption, Toast, enter, icon,
    palette, presence, presence_of, space, toast,
};
use gpui_kit::base::input::{InputEvent, InputState};
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, ElementId, Entity, Focusable as _,
    InteractiveElement, IntoElement, ParentElement, PathPromptOptions, Render, SharedString,
    Styled, Subscription, Task, TestSupportExt as _, WeakEntity, Window, div, px,
};
use serde_json::Value;

use crate::a11y::Told as _;
use crate::actions::Command;
use crate::commands::problem_line;
use crate::design::Scale as _;
use crate::opening::{For, Opened};
use crate::project_settings::{field_frame, styled_input};
use crate::sentences::{say, say_count};
use crate::shell::Shell;

/// How long typing rests before the folder typed is detected.
const DETECT_AFTER: Duration = Duration::from_millis(400);

/// The folders of this machine offered before one is typed, at most.
const NEARBY: usize = 6;

/// What a project added is given back to, by its name: the form it was asked from.
pub type Then = Box<dyn FnOnce(&mut Shell, String, &mut Window, &mut Context<Shell>)>;

/// Opens the form on `machine` over the form of `cx`'s, which waits as it is and is given the name
/// of the project once it is added.
pub(crate) fn asked_from(
    shell: WeakEntity<Shell>,
    machine: Option<String>,
    added: impl FnOnce(String, &mut App) + 'static,
    window: &mut Window,
    cx: &mut App,
) {
    window.defer(cx, move |window, cx| {
        let then: Then = Box::new(move |_, name, _, cx| added(name, cx));
        shell
            .update(cx, |shell, cx| {
                shell.add_project_for(machine, then, window, cx)
            })
            .ok();
    });
}

/// What the project is made from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Way {
    /// A folder the user has.
    Folder,
    /// Nothing: Flottille makes the folder.
    Nothing,
}

/// What the daemon would register.
#[derive(Clone, Debug, PartialEq)]
pub struct Detected {
    pub name: String,
    pub folder: String,
    /// The folder from `~`: `~/code/app`.
    pub shown: String,
    pub repositories: Vec<String>,
    /// The main branch of each repository, as the daemon read it.
    pub base: Vec<Option<String>>,
    /// It has no repository: one is started, once this is accepted.
    pub starts: bool,
    /// Git has a name to sign its first commit with.
    pub signed: bool,
}

/// Where a project made from nothing would go, as `project.place` says it.
#[derive(Clone, Debug, PartialEq)]
pub struct Placed {
    pub name: String,
    /// From `~`: `~/code/garden`.
    pub shown: String,
    /// Git has a name to sign its first commit with.
    pub signed: bool,
}

/// A folder a project made from nothing may go in.
#[derive(Clone, Debug, PartialEq)]
struct Offered {
    path: String,
    shown: String,
    /// The user's other projects are there.
    beside: bool,
}

/// What the daemon is asked to look at.
#[derive(Clone, Debug, PartialEq)]
enum Look {
    Folder {
        folder: String,
        name: Option<String>,
    },
    Place {
        name: String,
        parent: Option<String>,
    },
}

/// A repository as the modal names it: the folder's own name for the project's root (`.`).
pub fn repository_name(folder: &str, path: &str) -> String {
    match path {
        "." => std::path::Path::new(folder).file_name().map_or_else(
            || folder.to_owned(),
            |name| name.to_string_lossy().into_owned(),
        ),
        path => path.to_owned(),
    }
}

/// A folder of another machine, as `project.folders` lists it.
#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    pub name: String,
    pub path: String,
    /// It is a Git repository itself: it is picked, not opened.
    pub repository: bool,
    pub repositories: usize,
    /// The project already registered there.
    pub project: Option<String>,
}

/// A folder of another machine and what is in it, as `project.folders` says it.
#[derive(Clone, Debug, PartialEq)]
pub struct Browsed {
    pub path: String,
    /// From `~`: `~/code`.
    pub shown: String,
    pub parent: Option<String>,
    pub folders: Vec<Entry>,
}

/// What a machine said of a folder, or why it could not be read.
pub type Listed = Result<Browsed, String>;

/// The step the dialog is at: on which machine, then the folder there.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    Machine,
    Folder,
}

pub struct AddProject {
    shell: WeakEntity<Shell>,
    form: Opened,
    way: Way,
    folder: Entity<InputState>,
    name: Entity<InputState>,
    detected: Option<Detected>,
    /// What `detected` was kept after, to fold away with its text still there.
    shown: Option<Detected>,
    /// The name of a project made from nothing.
    new_name: Entity<InputState>,
    placed: Option<Placed>,
    /// The folders it may go in, and the one chosen: past the last, another one.
    places: Vec<Offered>,
    place: usize,
    another: Entity<InputState>,
    author_name: Entity<InputState>,
    author_email: Entity<InputState>,
    /// What the look (answered, or on its way) is for.
    asked: Option<Look>,
    /// Counts the changes of the folder and name; an answer to an older one is dropped.
    generation: u64,
    detecting: bool,
    /// The pause before a typed folder is detected; replaced by the next change.
    pause: Option<Task<()>>,
    /// The folders another machine listed (`project.folders`): the machine they are of, and each
    /// one's path and how it is shown (`~/code/app`), or why they could not be read.
    folders: Option<(Option<String>, Listed)>,
    /// The machine the project is added on (`None`: this one): chosen in the form, apart from the
    /// machine of the page behind, which stays shown (#1271).
    machine: Option<String>,
    /// The machine the form was last drawn for: what was typed for another is let go.
    drawn_for: Option<String>,
    step: Step,
    /// Whether the dialog asks on which machine: the user has other machines that run agents.
    asks_machine: bool,
    /// The form it was asked from, given the project; none for the project's settings.
    then: Option<Then>,
    error: Option<SharedString>,
    _subscriptions: Vec<Subscription>,
}

impl AddProject {
    pub fn new(shell: WeakEntity<Shell>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let mut input = |placeholder: &str| cx.new(|cx| styled_input(placeholder, window, cx));
        let folder = input(say!("new_project.folder.example"));
        let name = input(say!("new_project.name.example"));
        let new_name = input(say!("new_project.nothing.example"));
        let another = input(say!("new_project.place.example"));
        let author_name = input(say!("new_project.author.name_example"));
        let author_email = input(say!("new_project.author.email_example"));
        let looked_at = [&folder, &name, &new_name, &another];
        let subscriptions = looked_at
            .into_iter()
            .chain([&author_name, &author_email])
            .enumerate()
            .map(|(at, field)| {
                let looks = at < looked_at.len();
                cx.subscribe_in(field, window, move |this, _, event, _, cx| match event {
                    InputEvent::Change if looks => this.changed(cx),
                    InputEvent::Change => cx.notify(),
                    InputEvent::PressEnter { .. } => this.next(cx),
                    _ => {}
                })
            })
            .collect();
        Self {
            shell,
            form: Opened::default(),
            way: Way::Folder,
            folder,
            name,
            detected: None,
            shown: None,
            new_name,
            placed: None,
            places: Vec::new(),
            place: 0,
            another,
            author_name,
            author_email,
            asked: None,
            generation: 0,
            detecting: false,
            pause: None,
            folders: None,
            machine: None,
            drawn_for: None,
            step: Step::Folder,
            asks_machine: false,
            then: None,
            error: None,
            _subscriptions: subscriptions,
        }
    }

    pub fn is_open(&self) -> bool {
        self.form.is_open()
    }

    pub fn folder_field(&self) -> &Entity<InputState> {
        &self.folder
    }

    /// The name of a project made from nothing.
    pub fn new_name_field(&self) -> &Entity<InputState> {
        &self.new_name
    }

    pub fn detected(&self) -> Option<&Detected> {
        self.detected.as_ref()
    }

    /// Where the project made from nothing would go, once the daemon looked.
    pub fn placed(&self) -> Option<&Placed> {
        self.placed.as_ref()
    }

    /// How many times the folder or name changed: what an answer to a detection says it is for.
    pub fn generation(&self) -> u64 {
        self.generation
    }

    pub fn error(&self) -> Option<&str> {
        self.error.as_deref()
    }

    /// The step the dialog is at.
    pub fn step(&self) -> Step {
        self.step
    }

    /// Opens the dialog on `machine`, on which machine first when `asks_machine`, the user having
    /// others.
    pub fn open(
        &mut self,
        asks_machine: bool,
        machine: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.form.open(());
        self.machine = machine;
        self.then = None;
        self.error = None;
        self.asks_machine = asks_machine;
        self.step = if asks_machine {
            Step::Machine
        } else {
            Step::Folder
        };
        self.focus(window, cx);
        cx.notify();
    }

    /// Opens the dialog on `machine` for the form that asked, which `then` gives the project to.
    pub fn open_for(
        &mut self,
        machine: Option<String>,
        then: Then,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open(false, machine, window, cx);
        self.then = Some(then);
    }

    fn focus(&self, window: &mut Window, cx: &mut Context<Self>) {
        let field = match self.way {
            Way::Folder => &self.folder,
            Way::Nothing => &self.new_name,
        };
        let focus = field.read(cx).focus_handle(cx);
        window.focus(&focus, cx);
    }

    /// Chooses what the project is made from; what was typed for the other stays there.
    pub fn choose_way(&mut self, way: Way, window: &mut Window, cx: &mut Context<Self>) {
        self.way = way;
        self.changed(cx);
        self.look(cx);
        self.focus(window, cx);
    }

    pub fn close(&mut self, cx: &mut Context<Self>) {
        self.form.close();
        cx.notify();
    }

    /// The machine the project is added on, `None` for this one.
    pub fn machine(&self) -> Option<&str> {
        self.machine.as_deref()
    }

    /// The machine chosen in the form: what it asks goes there.
    pub fn set_machine(&mut self, machine: Option<String>, cx: &mut Context<Self>) {
        if self.machine != machine {
            self.machine = machine;
            cx.notify();
        }
    }

    /// Asks the machine the project is added on.
    fn ask(&self, command: Command, cx: &mut Context<Self>) {
        let machine = self.machine.clone();
        self.shell
            .update(cx, |shell, _| shell.perform_on(machine.as_deref(), command))
            .ok();
    }

    fn said(field: &Entity<InputState>, cx: &App) -> Option<String> {
        let said = field.read(cx).value().trim().to_owned();
        (!said.is_empty()).then_some(said)
    }

    /// What the form says now, when it says enough to be looked at.
    fn typed(&self, cx: &App) -> Option<Look> {
        match self.way {
            Way::Folder => Some(Look::Folder {
                folder: Self::said(&self.folder, cx)?,
                name: Self::said(&self.name, cx),
            }),
            Way::Nothing => Some(Look::Place {
                name: Self::said(&self.new_name, cx)?,
                parent: match self.places.get(self.place) {
                    Some(offered) => Some(offered.path.clone()),
                    // Before the daemon said the places: the one it chooses.
                    None if self.places.is_empty() => None,
                    None => Some(self.another_place(cx)?),
                },
            }),
        }
    }

    /// Another folder than those offered: typed on this machine, the one opened on another.
    fn another_place(&self, cx: &App) -> Option<String> {
        match &self.machine {
            None => Self::said(&self.another, cx),
            Some(_) => Some(self.folders()?.as_ref().ok()?.path.clone()),
        }
    }

    /// What is typed changed: what was shown is for what it was asked, so it goes, and the daemon
    /// looks again once typing rests.
    fn changed(&mut self, cx: &mut Context<Self>) {
        let typed = self.typed(cx);
        if typed.is_some() && self.asked == typed {
            return;
        }
        self.generation += 1;
        self.asked = None;
        self.detected = None;
        self.placed = None;
        self.error = None;
        self.detecting = false;
        self.pause = typed.is_some().then(|| {
            cx.spawn(async move |this, cx| {
                cx.background_executor().timer(DETECT_AFTER).await;
                this.update(cx, |this, cx| this.look(cx)).ok();
            })
        });
        cx.notify();
    }

    /// Asks the daemon what it would do, without waiting for the pause to end.
    fn look(&mut self, cx: &mut Context<Self>) {
        self.pause = None;
        let Some(typed) = self.typed(cx) else {
            return;
        };
        if self.asked.as_ref() == Some(&typed) {
            return;
        }
        self.asked = Some(typed.clone());
        self.detecting = true;
        let seq = self.generation;
        let command = match typed {
            Look::Folder { folder, name } => Command::DetectProject { folder, name, seq },
            Look::Place { name, parent } => Command::PlaceProject { name, parent, seq },
        };
        self.ask(command, cx);
        cx.notify();
    }

    /// Whether the first commit has no one to sign it: Git has no name, and it is not given here.
    fn unsigned(&self) -> bool {
        let signed = match self.way {
            Way::Folder => self.detected.as_ref().map(|found| found.signed),
            Way::Nothing => self.placed.as_ref().map(|placed| placed.signed),
        };
        signed == Some(false)
    }

    /// Who signs its first commit, when Git has no name of its own.
    fn author(&self, cx: &App) -> Option<Author> {
        if !self.unsigned() {
            return None;
        }
        Some(Author {
            name: Self::said(&self.author_name, cx)?,
            email: Self::said(&self.author_email, cx)?,
        })
    }

    /// Whether what is shown can be added.
    fn is_ready(&self, cx: &App) -> bool {
        let shown = match self.way {
            Way::Folder => self.detected.is_some(),
            Way::Nothing => self.placed.is_some(),
        };
        shown && (!self.unsigned() || self.author(cx).is_some())
    }

    /// Enter or the main button: add what is shown; Enter before it looks at once.
    fn next(&mut self, cx: &mut Context<Self>) {
        if self.form.is_waiting() {
            return;
        }
        if !self.is_ready(cx) {
            self.look(cx);
            return;
        }
        let author = self.author(cx);
        let command = match (self.way, &self.detected, &self.asked) {
            (Way::Folder, Some(detected), _) => Command::AddProject {
                folder: detected.folder.clone(),
                name: Some(detected.name.clone()),
                repositories: detected.repositories.clone(),
                start: detected.starts,
                author,
                asked: self.form.ask(detected.name.clone()),
            },
            (Way::Nothing, _, Some(Look::Place { name, parent })) => Command::CreateProject {
                name: name.clone(),
                parent: parent.clone(),
                author,
                asked: self.form.ask(name.clone()),
            },
            _ => return,
        };
        self.error = None;
        self.ask(command, cx);
        cx.notify();
    }

    /// The system's own folder dialog; `take` is given what is picked.
    fn browse(
        &mut self,
        take: fn(&mut Self, PathBuf, &mut Window, &mut Context<Self>),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let picked = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some(say!("new_project.folder.choose").into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(paths))) = picked.await else {
                return;
            };
            let Some(path) = paths.into_iter().next() else {
                return;
            };
            this.update_in(cx, |this, window, cx| take(this, path, window, cx))
                .ok();
        })
        .detach();
    }

    fn set_another(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        let text = path.display().to_string();
        self.another
            .update(cx, |field, cx| field.set_value(text, window, cx));
        self.changed(cx);
        self.look(cx);
    }

    /// Chooses the folder a project made from nothing goes in: past those offered, another one,
    /// where the folders of another machine start from its home.
    fn choose_place(&mut self, at: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.place = at;
        self.changed(cx);
        self.look(cx);
        if at == self.places.len() && self.machine.is_none() {
            let focus = self.another.read(cx).focus_handle(cx);
            window.focus(&focus, cx);
        }
    }

    pub fn set_folder(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        let text = path.display().to_string();
        self.folder
            .update(cx, |field, cx| field.set_value(text, window, cx));
        self.changed(cx);
        self.look(cx);
    }

    /// What the daemon detected in the folder, or why it cannot be registered.
    pub fn detect_answered(
        &mut self,
        seq: u64,
        read: Result<Value, String>,
        cx: &mut Context<Self>,
    ) {
        if seq != self.generation {
            return;
        }
        self.detecting = false;
        match read {
            Ok(found) => {
                let repositories: Vec<String> = found["repositories"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(Value::as_str)
                    .map(str::to_owned)
                    .collect();
                self.detected = Some(Detected {
                    name: found["name"].as_str().unwrap_or_default().to_owned(),
                    folder: found["folder"].as_str().unwrap_or_default().to_owned(),
                    shown: found["shown"].as_str().unwrap_or_default().to_owned(),
                    base: repositories
                        .iter()
                        .map(|path| found["base"][path].as_str().map(str::to_owned))
                        .collect(),
                    repositories,
                    starts: found["start"].is_object(),
                    signed: !found["start"].is_object() || found["start"]["author"].is_string(),
                });
                self.shown = self.detected.clone();
            }
            Err(why) => self.error = Some(why.into()),
        }
        cx.notify();
    }

    /// Where a project made from nothing would go, or why it cannot.
    pub fn place_answered(
        &mut self,
        seq: u64,
        read: Result<Value, String>,
        cx: &mut Context<Self>,
    ) {
        if seq != self.generation {
            return;
        }
        self.detecting = false;
        let text = |value: &Value| value.as_str().unwrap_or_default().to_owned();
        match read {
            Ok(place) => {
                self.placed = Some(Placed {
                    name: text(&place["name"]),
                    shown: text(&place["shown"]),
                    signed: place["author"].is_string(),
                });
                // Offered once: a list that changed under the user would move their choice.
                if self.places.is_empty() {
                    self.places = place["places"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .map(|offered| Offered {
                            path: text(&offered["path"]),
                            shown: text(&offered["shown"]),
                            beside: offered["beside"] == true,
                        })
                        .collect();
                    self.place = 0;
                    // What was asked is the first of them: it is not asked again by its path.
                    self.asked = self.typed(cx);
                }
            }
            Err(why) => self.error = Some(why.into()),
        }
        cx.notify();
    }

    /// The folders `machine` listed, or why not: kept for that machine only.
    pub fn folders_answered(
        &mut self,
        machine: Option<String>,
        read: Result<Value, String>,
        cx: &mut Context<Self>,
    ) {
        let text = |value: &Value| value.as_str().map(str::to_owned);
        let listed = read.map(|read| Browsed {
            path: text(&read["path"]).unwrap_or_default(),
            shown: text(&read["shown"]).unwrap_or_default(),
            parent: text(&read["parent"]),
            folders: read["folders"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|folder| Entry {
                    name: text(&folder["name"]).unwrap_or_default(),
                    path: text(&folder["path"]).unwrap_or_default(),
                    repository: folder["repository"] == true,
                    repositories: folder["repositories"].as_u64().unwrap_or_default() as usize,
                    project: text(&folder["project"]),
                })
                .collect(),
        });
        let shown = machine == self.machine;
        self.folders = Some((machine, listed));
        // The folder opened on another machine is where the project goes.
        if shown && self.machine.is_some() && self.goes_elsewhere() {
            self.changed(cx);
            self.look(cx);
        }
        cx.notify();
    }

    /// Whether a project made from nothing goes in another folder than those offered.
    fn goes_elsewhere(&self) -> bool {
        self.way == Way::Nothing && !self.places.is_empty() && self.place == self.places.len()
    }

    /// Opens the folder `path` of the machine shown: its folders are listed in place of these.
    fn browse_to(&mut self, path: String, cx: &mut Context<Self>) {
        let machine = self.machine.clone();
        self.ask(
            Command::ProjectFolders {
                machine,
                path: Some(path),
            },
            cx,
        );
    }

    /// From on which machine to the folder there, and back.
    fn go_to_step(&mut self, step: Step, cx: &mut Context<Self>) {
        self.step = step;
        self.error = None;
        cx.notify();
    }

    /// The folders `machine` listed, once it answered.
    pub fn folders_of(&self, machine: Option<&str>) -> Option<&Listed> {
        self.folders
            .as_ref()
            .filter(|(listed, _)| listed.as_deref() == machine)
            .map(|(_, listed)| listed)
    }

    /// The folders listed by the machine shown, once it answered.
    pub fn folders(&self) -> Option<&Listed> {
        self.folders_of(self.machine.as_deref())
    }

    /// The project registered: its name, and the form it is given to (none: its settings open); or
    /// why not. With another opening of the form since, what is typed in it stays, and nothing
    /// opens under it.
    pub fn add_answered(
        &mut self,
        asked: For<String>,
        read: Result<Value, String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<(String, Option<Then>)> {
        let its = self.form.answered(&asked, read.is_ok());
        let mut added = None;
        match read {
            Ok(_) if self.form.is_open() => {
                toast(
                    Toast::success(say!("new_project.added", project = asked.what)),
                    cx,
                );
            }
            Ok(project) => {
                added = project["name"]
                    .as_str()
                    .map(|name| (name.to_owned(), self.then.take()));
                self.forget(window, cx);
                self.new_name
                    .update(cx, |field, cx| field.set_value("", window, cx));
                self.way = Way::Folder;
            }
            Err(why) if its => self.error = Some(why.into()),
            Err(why) => toast(
                Toast::failure(say!("new_project.not_added", project = asked.what)).detail(why),
                cx,
            ),
        }
        cx.notify();
        added
    }

    /// Lets go of what was typed and shown for one machine, or for a project that is added.
    fn forget(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        for field in [&self.folder, &self.name, &self.another] {
            field.update(cx, |field, cx| field.set_value("", window, cx));
        }
        self.places.clear();
        self.place = 0;
        self.changed(cx);
    }
}

impl AddProject {
    /// Whether the form's machine takes no change now: it is the one added on, whichever
    /// machine's page is behind (#1271).
    fn held(&self, cx: &App) -> bool {
        self.shell.upgrade().is_some_and(|shell| {
            let machines = shell.read(cx).machines().read(cx).machines();
            crate::machines::holding(self.machine.as_deref(), machines).is_some()
        })
    }

    /// On which machine: this one first, then the other machines that run agents, each with its
    /// role and state; the project is added on the one chosen, the page behind staying shown.
    fn machine_choice(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = palette(cx);
        let read = self
            .shell
            .upgrade()
            .and_then(|shell| shell.read(cx).machines().read(cx).machines().cloned())
            .unwrap_or_default();
        let choices = crate::machines::choices(&read);
        let shown = self.machine.clone();
        let chosen = choices
            .iter()
            .position(|choice| choice.name == shown)
            .unwrap_or(0);
        let names: Vec<Option<String>> = choices.iter().map(|choice| choice.name.clone()).collect();
        let weak = self.shell.clone();
        let choose = move |at: usize, window: &mut Window, cx: &mut App| {
            let name = names[at].clone();
            weak.update(cx, |shell, cx| {
                shell.choose_machine_to_add(name, window, cx)
            })
            .ok();
        };
        let control = crate::machines::machine_choice(
            "add-project-machine",
            say!("new_project.machine.which"),
            &choices,
            chosen,
            Some(Box::new(choose)),
        );
        div()
            .flex()
            .flex_col()
            .gap(space::LG)
            .child(Field::new(
                "add-project-machine-field",
                say!("new_project.machine.which"),
                control,
            ))
            .child(
                div()
                    .text_detail()
                    .text_color(p.mute)
                    .child(say!("new_project.machine.lives")),
            )
            .into_any_element()
    }

    /// What it is made from: two kinds, each with what will happen.
    fn way_choice(&self, cx: &mut Context<Self>) -> AnyElement {
        const WAYS: [Way; 2] = [Way::Folder, Way::Nothing];
        let this = cx.entity().downgrade();
        let control = RadioChoices::new("add-project-way", say!("new_project.way"))
            .choice(
                "folder",
                say!("new_project.folder.title"),
                say!("new_project.folder.hint"),
            )
            .leading(Icon::Folder)
            .choice(
                "nothing",
                say!("new_project.nothing.title"),
                say!("new_project.nothing.hint"),
            )
            .leading(Icon::Plus)
            .chosen(WAYS.iter().position(|way| *way == self.way).unwrap_or(0))
            .on_choose(move |at, window, cx| {
                this.update(cx, |this, cx| this.choose_way(WAYS[at], window, cx))
                    .ok();
            });
        Field::new("add-project-way-field", say!("new_project.way"), control).into_any_element()
    }

    /// A path of this machine: typed, or picked with the system's dialog.
    fn path_field(
        &self,
        id: &'static str,
        browse: &'static str,
        field: &Entity<InputState>,
        take: fn(&mut Self, PathBuf, &mut Window, &mut Context<Self>),
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        div()
            .flex()
            .gap(space::SM)
            .child(div().flex_1().min_w_0().child(field_frame(id, field, cx)))
            .child(
                Button::secondary(browse, say!("new_project.folder.browse")).on_click(
                    cx.listener(move |this, _, window, cx| this.browse(take, window, cx)),
                ),
            )
    }

    /// The folder: typed or picked with the system's dialog on this machine; on another, picked in
    /// that machine's folders, opened one after the other, never typed.
    fn folder_choice(&self, cx: &mut Context<Self>) -> AnyElement {
        let name = Field::new(
            "add-project-name-field",
            say!("new_project.name.label"),
            field_frame("add-project-name", &self.name, cx),
        )
        .optional();
        let Some(machine) = self.machine.clone() else {
            let path = self.path_field(
                "add-project-folder",
                "add-project-browse",
                &self.folder,
                Self::set_folder,
                cx,
            );
            return div()
                .flex()
                .flex_col()
                .child(Field::new(
                    "add-project-folder-field",
                    say!("new_project.folder.label"),
                    path,
                ))
                .child(self.nearby(cx))
                .child(div().mt(space::LG).child(name))
                .into_any_element();
        };
        div()
            .flex()
            .flex_col()
            .gap(space::LG)
            .child(self.folders_there(&machine, cx))
            .child(name)
            .into_any_element()
    }

    /// The folders beside this machine's projects that are not one yet: a press takes one.
    fn nearby(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let p = palette(cx);
        let listed = self
            .folders_of(None)
            .and_then(|listed| listed.as_ref().ok());
        let found: Vec<(Entry, String)> = listed
            .into_iter()
            .flat_map(|browsed| browsed.folders.iter().map(move |entry| (browsed, entry)))
            .filter(|(_, entry)| entry.project.is_none())
            .take(NEARBY)
            .map(|(browsed, entry)| {
                let shown = std::path::Path::new(&browsed.shown).join(&entry.name);
                (entry.clone(), shown.display().to_string())
            })
            .collect();
        let typed = Self::said(&self.folder, cx);
        let this = cx.entity().downgrade();
        let present = !found.is_empty();
        let list = found.into_iter().enumerate().fold(
            ListCard::new("add-project-nearby"),
            |list, (at, (entry, shown))| {
                let (this, path) = (this.clone(), PathBuf::from(&entry.path));
                list.row(
                    ListRow::new(
                        ElementId::Name(format!("add-project-nearby-{at}").into()),
                        SharedString::from(entry.name.clone()),
                    )
                    .leading(icon(Icon::Folder).text_color(p.faint))
                    .detail(shown)
                    .meta(holds(&entry))
                    .selected(typed.as_ref() == Some(&entry.path))
                    .on_click(move |_, window, cx| {
                        let path = path.clone();
                        this.update(cx, |this, cx| this.set_folder(path, window, cx))
                            .ok();
                    }),
                )
            },
        );
        presence(
            "add-project-nearby-block",
            present,
            div()
                .flex()
                .flex_col()
                .gap(space::SM)
                .child(
                    div()
                        .text_detail()
                        .text_color(p.faint)
                        .child(say!("new_project.folder.nearby")),
                )
                .child(list),
        )
        .space(space::LG)
    }

    /// The folders of `machine`, opened one after the other. A repository is picked; any other
    /// folder is opened, and the one open can be picked too, while a folder is what is asked.
    fn folders_there(&self, machine: &str, cx: &mut Context<Self>) -> AnyElement {
        let p = palette(cx);
        let intro = div()
            .text_detail()
            .text_color(p.mute)
            .child(say!("new_project.folder.there", machine = machine));
        let listed = match self.folders() {
            None => {
                return div()
                    .flex()
                    .flex_col()
                    .gap(space::LG)
                    .child(intro)
                    .child(
                        div()
                            .id("add-project-folders-reading")
                            .mono_small()
                            .text_color(p.faint)
                            .child(say!("new_project.folder.reading"))
                            .test_support(),
                    )
                    .into_any_element();
            }
            Some(listed) => listed.clone(),
        };
        let browsed = match listed {
            Ok(browsed) => browsed,
            Err(why) => {
                let why = SharedString::from(say!("new_project.folder.not_read", why = why));
                return div()
                    .flex()
                    .flex_col()
                    .gap(space::LG)
                    .child(intro)
                    .child(problem_line(
                        "add-project-folders-error",
                        Some(why),
                        px(0.),
                        cx,
                    ))
                    .into_any_element();
            }
        };
        let picks = self.way == Way::Folder;
        let typed = Self::said(&self.folder, cx);
        let this = cx.entity().downgrade();
        let mut list = ListCard::new("add-project-folders");
        if let Some(parent) = browsed.parent.clone() {
            let this = this.clone();
            list = list.row(
                ListRow::new("add-project-up", "..")
                    .mono()
                    .line(say!("new_project.folder.above"))
                    .on_click(move |_, _, cx| {
                        let parent = parent.clone();
                        this.update(cx, |this, cx| this.browse_to(parent, cx)).ok();
                    }),
            );
        }
        for entry in &browsed.folders {
            let mut row = ListRow::new(
                ElementId::Name(format!("add-project-folder-{}", entry.name).into()),
                SharedString::from(entry.name.clone()),
            )
            .mono()
            .selected(picks && typed.as_ref() == Some(&entry.path));
            if entry.project.is_some() || entry.repositories > 0 {
                row = row.line(holds(entry));
            }
            // A project's folder is neither picked nor opened, nor is a repository a place for
            // another project.
            if entry.project.is_none() && (picks || !entry.repository) {
                let (this, path, pick) = (this.clone(), entry.path.clone(), entry.repository);
                row = row.on_click(move |_, window, cx| {
                    let path = path.clone();
                    this.update(cx, |this, cx| match pick {
                        true => this.set_folder(PathBuf::from(path), window, cx),
                        false => this.browse_to(path, cx),
                    })
                    .ok();
                });
            }
            list = list.row(row);
        }
        let empty = browsed
            .folders
            .is_empty()
            .then(|| SharedString::from(say!("new_project.folder.empty", folder = browsed.shown)));
        let path = SharedString::from(format!("{machine}: {}", browsed.shown));
        let open = PathBuf::from(&browsed.path);
        let this_one =
            picks.then(|| {
                Button::secondary("add-project-this-folder", say!("new_project.folder.choose"))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.set_folder(open.clone(), window, cx)
                    }))
            });
        div()
            .flex()
            .flex_col()
            .gap(space::MD)
            .child(intro)
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(space::MD)
                    .child(
                        div()
                            .id("add-project-path")
                            .reads(path.clone())
                            .min_w_0()
                            .mono_code()
                            .text_color(p.faint)
                            .child(path)
                            .test_support(),
                    )
                    .children(this_one),
            )
            // Another folder opened: its list rises in where the last one was.
            .child(enter(
                ElementId::Name(format!("add-project-list-{}", browsed.path).into()),
                0,
                div()
                    .child(list)
                    .child(presence_of("add-project-empty", empty, move |line| {
                        div()
                            .id("add-project-empty")
                            .reads(line.clone())
                            .text_detail()
                            .text_color(p.faint)
                            .child(line)
                            .test_support()
                            .into_any_element()
                    })),
            ))
            .into_any_element()
    }

    /// From nothing: its name, then where it goes, once the daemon said the places there are.
    fn nothing_choice(&self, cx: &mut Context<Self>) -> AnyElement {
        let name = Field::new(
            "add-project-new-name-field",
            say!("new_project.name.label"),
            field_frame("add-project-new-name", &self.new_name, cx),
        );
        let options = self
            .places
            .iter()
            .enumerate()
            .map(|(at, offered)| {
                let said = match offered.beside {
                    true => say!("new_project.place.beside", folder = offered.shown),
                    false => offered.shown.clone(),
                };
                SelectOption::new(at.to_string(), said)
            })
            .chain([SelectOption::new(
                "another",
                say!("new_project.place.another"),
            )]);
        let this = cx.entity().downgrade();
        let select = Select::new("add-project-place", options, self.place).on_choose(
            move |at, window, cx| {
                this.update(cx, |this, cx| this.choose_place(at, window, cx))
                    .ok();
            },
        );
        let elsewhere = self.goes_elsewhere();
        let another = match self.machine.clone() {
            None => self
                .path_field(
                    "add-project-another",
                    "add-project-another-browse",
                    &self.another,
                    Self::set_another,
                    cx,
                )
                .into_any_element(),
            Some(machine) => match elsewhere {
                true => self.folders_there(&machine, cx),
                false => div().into_any_element(),
            },
        };
        let place = div()
            .flex()
            .flex_col()
            .child(Field::new(
                "add-project-place-field",
                say!("new_project.place.label"),
                select,
            ))
            .child(presence("add-project-another-block", elsewhere, another).space(space::SM));
        div()
            .flex()
            .flex_col()
            .child(name)
            .child(
                presence("add-project-place-block", !self.places.is_empty(), place)
                    .space(space::LG),
            )
            .into_any_element()
    }

    /// What will be done, before it is: what the folder holds, or the history it gets.
    fn what_it_will_be(&self, detected: &Detected, cx: &App) -> AnyElement {
        let p = palette(cx);
        let count = detected.repositories.len() as u64;
        let holds = match detected.starts {
            true => say!("new_project.starts").to_owned(),
            false => say_count!("new_project.repositories", count),
        };
        let repositories = detected.repositories.iter().zip(&detected.base);
        let repositories = repositories.enumerate().map(|(i, (path, base))| {
            let name = SharedString::from(repository_name(&detected.folder, path));
            let from = base
                .as_ref()
                .map(|branch| say!("new_project.starts_from", branch = branch));
            div()
                .flex()
                .items_baseline()
                .justify_between()
                .gap(space::MD)
                .child(
                    div()
                        .id(ElementId::Name(
                            format!("add-project-repository-{i}").into(),
                        ))
                        .reads(name.clone())
                        .mono_code()
                        .text_color(p.text)
                        .child(name)
                        .test_support(),
                )
                .children(from.map(|from| {
                    div()
                        .id(ElementId::Name(format!("add-project-base-{i}").into()))
                        .reads(from.clone())
                        .child(from)
                        .test_support()
                }))
        });
        div()
            .id("add-project-detected")
            .flex()
            .flex_col()
            .gap(space::SM)
            .text_detail()
            .text_color(p.mute)
            .child(
                div()
                    .text_heading()
                    .text_color(p.text)
                    .child(say!("new_project.will_be")),
            )
            .child(
                div()
                    .flex()
                    .items_baseline()
                    .justify_between()
                    .gap(space::MD)
                    .child(
                        div()
                            .text_interface()
                            .text_color(p.text)
                            .child(SharedString::from(detected.name.clone())),
                    )
                    .child(
                        div()
                            .min_w_0()
                            .mono_small()
                            .child(SharedString::from(detected.shown.clone())),
                    ),
            )
            .child(
                div()
                    .id("add-project-holds")
                    .reads(SharedString::from(holds.clone()))
                    .child(SharedString::from(holds))
                    .test_support(),
            )
            .children(repositories)
            .child(
                div()
                    .text_color(p.faint)
                    .child(say!("new_project.defaults")),
            )
            .test_support()
            .into_any_element()
    }

    /// Who signs the first commit, asked only when Git has no name on that machine.
    fn author_fields(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let p = palette(cx);
        let why = say!("new_project.author.why");
        div()
            .flex()
            .flex_col()
            .gap(space::MD)
            .child(
                div()
                    .id("add-project-author")
                    .reads(why)
                    .text_detail()
                    .text_color(p.mute)
                    .child(why)
                    .test_support(),
            )
            .child(Field::new(
                "add-project-author-name-field",
                say!("new_project.author.name"),
                field_frame("add-project-author-name", &self.author_name, cx),
            ))
            .child(Field::new(
                "add-project-author-email-field",
                say!("new_project.author.email"),
                field_frame("add-project-author-email", &self.author_email, cx),
            ))
    }
}

/// What a folder holds, as its row says it.
fn holds(entry: &Entry) -> String {
    match (&entry.project, entry.repositories) {
        (Some(_), _) => say!("new_project.folder.is_project").to_owned(),
        (None, 0) => say!("new_project.folder.no_repository").to_owned(),
        (None, count) => say_count!("new_project.repositories_there", count as u64),
    }
}

impl Render for AddProject {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let shown = self.machine.clone();
        if self.drawn_for != shown {
            // A folder of one machine is no folder of another.
            self.drawn_for = shown.clone();
            self.forget(window, cx);
        }
        let p = palette(cx);
        let this = cx.entity().downgrade();
        let action = match self.form.is_waiting() {
            true => enter(
                "add-project-busy",
                0,
                div()
                    .mono_small()
                    .text_color(p.faint)
                    .child(say!("new_project.adding")),
            )
            .into_any_element(),
            false => Button::primary("add-project-next", say!("new_project.add"))
                .disabled(!self.is_ready(cx) || self.held(cx))
                .on_click(cx.listener(|this, _, _, cx| this.next(cx)))
                .into_any_element(),
        };
        let title = match (self.step, &shown) {
            (Step::Folder, Some(machine)) => say!("new_project.title_there", machine = machine),
            _ => say!("new_project.title").to_owned(),
        };
        let modal = crate::dialogs::modal(
            "add-project-modal",
            SharedString::from(title),
            self.form.is_open(),
            cx,
        )
        .on_close(move |_, cx| {
            this.update(cx, |this, cx| this.close(cx)).ok();
        });
        if self.step == Step::Machine {
            // Each step enters as it is shown, where the other was.
            return modal
                .child(enter(
                    "add-project-step-machine",
                    0,
                    self.machine_choice(cx),
                ))
                .action(
                    Button::primary("add-project-step-next", say!("new_project.machine.next"))
                        .on_click(cx.listener(|this, _, _, cx| this.go_to_step(Step::Folder, cx))),
                );
        }
        let (from, fields) = match self.way {
            Way::Folder => ("add-project-from-folder", self.folder_choice(cx)),
            Way::Nothing => ("add-project-from-nothing", self.nothing_choice(cx)),
        };
        // Folding away, the result still shows what it held.
        let detected = (self.shown.as_ref()).map(|detected| self.what_it_will_be(detected, cx));
        let goes = self
            .placed
            .as_ref()
            .map(|placed| SharedString::from(say!("new_project.goes_in", folder = placed.shown)));
        let body = div()
            .flex()
            .flex_col()
            .child(self.way_choice(cx))
            .child(div().mt(space::LG).child(enter(from, 0, fields)))
            .child(
                presence(
                    "add-project-looking",
                    self.detecting,
                    div()
                        .id("add-project-looking")
                        .mono_small()
                        .text_color(p.faint)
                        .child(say!("new_project.looking"))
                        .test_support(),
                )
                .space(space::LG),
            )
            .child(
                presence(
                    "add-project-found",
                    self.way == Way::Folder && self.detected.is_some(),
                    div().children(detected),
                )
                .space(space::LG),
            )
            .child(
                presence_of("add-project-goes-block", goes, move |goes| {
                    div()
                        .id("add-project-goes")
                        .reads(goes.clone())
                        .text_detail()
                        .text_color(p.mute)
                        .child(goes)
                        .test_support()
                        .into_any_element()
                })
                .space(space::LG),
            )
            .child(
                presence(
                    "add-project-author-block",
                    self.unsigned(),
                    self.author_fields(cx),
                )
                .space(space::LG),
            )
            .child(problem_line(
                "add-project-error",
                self.error.clone(),
                space::LG,
                cx,
            ));
        let modal = modal.child(enter("add-project-step-folder", 0, body));
        let modal = match self.asks_machine {
            true => modal.action(
                Button::secondary("add-project-back", say!("new_project.back"))
                    .on_click(cx.listener(|this, _, _, cx| this.go_to_step(Step::Machine, cx))),
            ),
            false => modal,
        };
        modal.action(action)
    }
}
