//! The quick switcher (Ctrl K, or a click on the search of the list): bots, sessions, projects with
//! their workspaces, settings, and the window's own actions, found by the words typed. What the
//! window already holds from the daemon is searched (the tree, the bots, the projects), and the
//! settings by the lines of their subjects (`settings/subjects/`); the content of conversations is
//! not.
//!
//! This is the data and the logic (what matches, in which order, which result is marked and what
//! choosing it does), and its look: a `Modal::search` over `ListRow`s, with one light for the
//! list, which slides from the chosen line to the next ([`Light`]).

use crate::a11y::Told as _;
use crate::design::{self, Scale as _, radius, step};
use crate::glyphs;
use crate::sentences::say;
use crate::state::{AgentState, StateIcon, Status};
use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui_design_system::fuzzy::{self, Match};
use gpui_design_system::motion::{HOVER, MODAL, Motion};
use gpui_design_system::toast::uncovered;
use gpui_design_system::{
    Icon, Item, ListRow, Listing, MarkSize, fade, icon, meta, palette, presence, space,
    tipped_when_cut,
};
use gpui_kit::base::input::{Input, InputEvent, InputState};
use gpui_kit::{
    AnyElement, AppContext as _, Bounds, Context, ElementId, Entity, Focusable as _, Hsla,
    InteractiveElement, IntoElement, KeyDownEvent, ParentElement, Pixels, Point, Render, Role,
    ScrollHandle, SharedString, StatefulInteractiveElement as _, Styled, Subscription, Task,
    TestSupportExt as _, WeakEntity, Window, canvas, div, fill, point, px, size, transparent_black,
};

use super::{Selection, Shell, now_ms};
use crate::model::{Bot, Home, Snapshot, ago};
use crate::project_settings::styled_input;
use crate::settings::subject::{Subject, find_all, path_of};
use crate::settings::subjects::{SUBJECTS, all_machines};
use crate::settings::{Reveal, SettingsPage, frame, is_in_dialog};
use crate::tree::{machine_mark, place_name};
use crate::workspaces_folder::relative_to_home;

/// The most results of each group while something is typed, and the sessions shown while nothing
/// is. The lines of the settings are counted alone: what is named a setting besides is always there.
const SESSIONS: usize = 8;
const BOTS: usize = 6;
const PROJECTS: usize = 6;
const LINES: usize = 6;
const RECENT: usize = 6;

/// How many words of a bot's role find it: what it is for is said first.
const ROLE_WORDS: usize = 12;

/// What a name typed whole adds to a result: more than any number of words found.
const EXACT: u32 = 100_000;

/// What the window offers to do, besides opening something. One list: a new screen adds its entry
/// in [`actions`] (and its arm in [`Do::run`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Do {
    NewSession,
    AddProject,
    Settings,
    /// A line of a subject of the settings, by the subject's key and the line's place; the subject
    /// itself with no place.
    Setting(&'static str, &'static str),
    /// That project's own settings.
    ProjectSettings(String),
    /// The dialog that makes a bot.
    NewBot,
    /// The settings of the bot of that id.
    BotSettings(String),
    /// The services of the machine.
    Services,
    /// What is new since the version last run, the dialog.
    WhatsNew,
}

/// An entry of the list of actions.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Action {
    /// Its result's key, the same in every language.
    pub key: String,
    pub title: String,
    /// More words that find it (`new session` is also `start`, `create`).
    pub words: &'static str,
    pub icon: Icon,
    pub then: Do,
}

/// Every action the switcher offers, in the order it lists them, for the projects and the bots
/// there are.
pub fn actions(projects: &[String], bots: &[Bot]) -> Vec<Action> {
    let action = |key: &str, title: &str, words, icon, then| Action {
        key: action_key(key),
        title: title.to_owned(),
        words,
        icon,
        then,
    };
    // No `vec!`: the scan of the sentences does not read a `say!` inside another macro.
    let mut found = Vec::from([
        action(
            "settings",
            say!("switcher.settings.title"),
            say!("switcher.settings.words"),
            Icon::Settings,
            Do::Settings,
        ),
        action(
            "new-session",
            say!("switcher.new_session.title"),
            say!("switcher.new_session.words"),
            Icon::Plus,
            Do::NewSession,
        ),
        action(
            "add-a-project",
            say!("switcher.add_project.title"),
            say!("switcher.add_project.words"),
            Icon::Folder,
            Do::AddProject,
        ),
        action(
            "new-bot",
            say!("switcher.new_bot.title"),
            say!("switcher.new_bot.words"),
            glyphs::BOT,
            Do::NewBot,
        ),
        action(
            "services",
            say!("switcher.services.title"),
            say!("switcher.services.words"),
            glyphs::SERVICE,
            Do::Services,
        ),
        action(
            "what's-new",
            say!("switcher.whats_new.title"),
            say!("switcher.whats_new.words"),
            glyphs::BLANK,
            Do::WhatsNew,
        ),
    ]);
    found.extend(projects.iter().map(|project| Action {
        key: action_key(&format!("settings-of-{project}")),
        title: say!("switcher.settings.of", name = project),
        words: say!("switcher.settings.of_project_words"),
        icon: glyphs::SLIDERS,
        then: Do::ProjectSettings(project.clone()),
    }));
    // By the bot's id: it may have the name of another machine's, or of a project.
    found.extend(bots.iter().map(|bot| Action {
        key: bot_settings_key(&bot.id),
        title: say!("switcher.settings.of", name = bot.name),
        words: say!("switcher.settings.of_bot_words"),
        icon: glyphs::SLIDERS,
        then: Do::BotSettings(bot.id.clone()),
    }));
    found
}

impl Do {
    fn run(&self, shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
        match self {
            Do::NewSession => shell.new_session(window, cx),
            Do::AddProject => shell.add_project(window, cx),
            Do::NewBot => shell.new_bot(window, cx),
            Do::BotSettings(id) => shell.open_bot_settings(id, window, cx),
            Do::Settings => shell.open(Selection::Settings, window, cx),
            Do::Services => shell.open(Selection::Services, window, cx),
            Do::WhatsNew => shell.open(Selection::WhatsNew, window, cx),
            &Do::Setting(subject, place) => {
                shell.open_settings_at(Reveal::Line(subject, place), window, cx)
            }
            Do::ProjectSettings(project) => {
                shell.open(Selection::ProjectSettings(project.clone()), window, cx)
            }
        }
    }

    /// The group it is listed in: what opens settings is a setting.
    fn group(&self) -> Group {
        match self {
            Do::Settings | Do::Setting(..) | Do::ProjectSettings(_) | Do::BotSettings(_) => {
                Group::Settings
            }
            _ => Group::Actions,
        }
    }
}

/// The subjects of the settings that can be opened: while the settings are the dialog of before,
/// those whose settings it has; once they are a page, those it lists.
fn subjects(as_page: bool) -> Vec<&'static Subject<SettingsPage>> {
    SUBJECTS
        .iter()
        .copied()
        .filter(|subject| match as_page {
            true => subject.draw.is_some() && subject.key != all_machines::SUBJECT.key,
            false => subject
                .lines
                .iter()
                .any(|line| is_in_dialog(subject.key, line.place)),
        })
        .collect()
}

/// What can be found, with what the window knows of it. Built from the daemon's last read.
#[derive(Clone, Debug, PartialEq)]
enum Target {
    Session {
        id: String,
        title: String,
        project: String,
        place: String,
        /// The bot that launched it, whose session it is; the user's own otherwise.
        bot: Option<String>,
        mark: Option<AgentState>,
        active_at: u64,
    },
    Project {
        name: String,
        /// Where it is, from the user's home.
        folder: String,
    },
    Workspace {
        project: String,
        name: String,
    },
}

impl Target {
    fn key(&self) -> String {
        match self {
            Target::Session { id, .. } => session_key(id),
            Target::Project { name, .. } => project_key(name),
            Target::Workspace { project, name } => workspace_key(project, name),
        }
    }
}

/// What can be found: the sessions, and the projects and workspaces this machine does not hide
/// (a hidden project is not offered; its sessions can still be found, which is how a question
/// waiting for the user is reached). A routine's run is its Routines tab's, never found here
/// unless it needs the user (#1893).
fn corpus(snapshot: &Snapshot, hidden: &[String]) -> Vec<Target> {
    let mut found: Vec<Target> = snapshot
        .sessions
        .iter()
        .filter(|session| !snapshot.kept_by_routine(session))
        .map(|session| Target::Session {
            id: session.id.clone(),
            title: session.title.clone(),
            project: session.project.clone(),
            place: place_name(&session.place).to_owned(),
            bot: snapshot
                .bot_that_launched(session)
                .map(|bot| bot.id.clone()),
            mark: session.mark,
            active_at: session.active_at,
        })
        .collect();
    for project in snapshot
        .projects
        .iter()
        .filter(|p| !hidden.contains(&p.name))
    {
        found.push(Target::Project {
            name: project.name.clone(),
            folder: relative_to_home(&project.folder),
        });
        found.extend(project.workspaces.iter().map(|name| Target::Workspace {
            project: project.name.clone(),
            name: name.clone(),
        }));
    }
    found
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Group {
    Bots,
    Sessions,
    Projects,
    Settings,
    Actions,
}

impl Group {
    fn heading(self) -> &'static str {
        match self {
            Group::Bots => say!("switcher.groups.bots"),
            Group::Sessions => say!("switcher.groups.sessions"),
            Group::Projects => say!("switcher.groups.projects"),
            Group::Settings => say!("switcher.groups.settings"),
            Group::Actions => say!("switcher.groups.actions"),
        }
    }

    fn key(self) -> &'static str {
        match self {
            Group::Bots => "bots",
            Group::Sessions => "sessions",
            Group::Projects => "projects",
            Group::Settings => "settings",
            Group::Actions => "actions",
        }
    }
}

/// What choosing a result does.
#[derive(Clone, Debug, PartialEq)]
enum Then {
    Open(Selection),
    Do(Do),
}

/// What a result leads with.
#[derive(Clone, Debug, PartialEq)]
enum Lead {
    /// A session of the user's: nothing, its title says it.
    Nothing,
    Icon(Icon),
    Project(String),
    /// The bot it is, or the one it is of.
    Bot(Box<Bot>),
}

/// One result, as it is drawn.
#[derive(Clone, Debug, PartialEq)]
struct Found {
    key: String,
    score: u32,
    title: String,
    pieces: Vec<(String, bool)>,
    /// What it is said with, at its right.
    line: String,
    lead: Lead,
    /// A session's: its state when it has one, how long ago it was active.
    session: Option<(Option<AgentState>, String)>,
    then: Then,
}

#[derive(Clone, Debug, PartialEq)]
enum Entry {
    Heading(Group),
    Result(Box<Found>),
}

impl Entry {
    fn key(&self) -> String {
        match self {
            Entry::Heading(group) => format!("heading-{}", group.key()),
            Entry::Result(found) => found.key.clone(),
        }
    }
}

/// The element id of the dialog and of its text field.
pub const SWITCHER: &str = "switcher";
pub const SWITCHER_FIELD: &str = "switcher-field";

/// The element id of a result's row.
pub fn row_id(key: &str) -> ElementId {
    ElementId::Name(format!("switcher-row-{key}").into())
}

/// The key of the session result `session`, of a bot, of its settings, of a project, of a
/// workspace, of an action by its English title.
pub fn session_key(session: &str) -> String {
    format!("session-{session}")
}

pub fn bot_key(bot: &str) -> String {
    format!("bot-{bot}")
}

pub fn bot_settings_key(bot: &str) -> String {
    format!("bot-settings-{bot}")
}

pub fn project_key(project: &str) -> String {
    format!("project-{project}")
}

/// A project's name holds no `/` (`flottille_core::project::valid_name`): the first one ends it.
pub fn workspace_key(project: &str, workspace: &str) -> String {
    format!("workspace-{project}/{workspace}")
}

pub fn action_key(title: &str) -> String {
    format!("action-{}", title.to_lowercase().replace(' ', "-"))
}

/// The key of a setting, by its subject's key and its name; of the subject itself with no name.
pub fn setting_key(subject: &str, name: &str) -> String {
    match name {
        "" => format!("setting-{subject}"),
        name => format!("setting-{subject}-{name}"),
    }
}

/// A session's state mark, held as the tree holds its own: the icon swaps from one state to
/// another, and folds in and away as it comes and goes.
struct Mark {
    status: Entity<Status>,
    icon: Entity<StateIcon>,
}

/// The light of the chosen line: one for the list, under the lines. It slides from a line to the
/// next over [`HOVER`], from where it is when the keys go faster than it does, and is there at
/// once when what is typed lists others.
struct Light {
    /// The line it is on, or goes to.
    on: Option<String>,
    /// How far it is from where it left (0) to its line (1), and where it left: a top in the list
    /// and a height.
    way: Motion,
    from: (Pixels, Pixels),
    /// Whether it is seen: not while nothing is found.
    seen: Motion,
    /// The next line is another list's: it does not slide there.
    jumps: bool,
    /// Where its line is laid out in this frame, which is known before anything is painted.
    line: Rc<Cell<Option<Bounds<Pixels>>>>,
    /// Where it was last painted.
    at: Rc<Cell<(Pixels, Pixels)>>,
}

impl Default for Light {
    fn default() -> Self {
        Self {
            on: None,
            way: Motion::settled(1.),
            from: (px(0.), px(0.)),
            seen: Motion::settled(0.),
            jumps: true,
            line: Rc::default(),
            at: Rc::new(Cell::new((px(0.), px(0.)))),
        }
    }
}

impl Light {
    /// Goes to the line `marked`; whether it still moves.
    fn follow(&mut self, marked: Option<&str>, now: Instant, reduce: bool) -> bool {
        if self.on.as_deref() != marked {
            let slides = !self.jumps && self.on.is_some() && marked.is_some();
            self.from = self.at.get();
            self.way = Motion::settled(1.);
            if slides {
                self.way.play(0., 1., Duration::ZERO, HOVER, now, reduce);
            }
            let seen = f32::from(u8::from(marked.is_some()));
            if self.seen.target() != seen {
                self.seen.animate(seen, HOVER, now, reduce);
            }
            self.on = marked.map(str::to_owned);
        }
        self.jumps = false;
        self.line.set(None);
        self.way.is_running(now) || self.seen.is_running(now)
    }

    /// Its paint, at the top of the list, before the lines.
    fn drawn(&self, ink: Hsla, now: Instant) -> impl IntoElement + use<> {
        let (line, at) = (self.line.clone(), self.at.clone());
        let (from, way) = (self.from, self.way.value(now));
        let ink = ink.opacity(self.seen.value(now));
        canvas(
            |_, _, _| {},
            move |list, (), window, _| {
                // With no line, it fades out where it was.
                let to = line.get().map_or(at.get(), |line| {
                    (line.top() - list.top(), line.size.height.max(px(0.)))
                });
                let between = |from: Pixels, to: Pixels| from + (to - from) * way;
                let (top, height) = (between(from.0, to.0), between(from.1, to.1));
                at.set((top, height));
                let origin = point(list.left(), list.top() + top);
                let bounds = Bounds::new(origin, size(list.size.width, height));
                window.paint_quad(fill(bounds, ink).corner_radii(radius::CONTROL));
            },
        )
        .absolute()
        .top_0()
        .left_0()
        .w_full()
        .h_0()
    }

    /// What measures its line, laid over it: under the space it keeps from the one above.
    fn measure(&self) -> impl IntoElement + use<> {
        let line = self.line.clone();
        canvas(move |bounds, _, _| line.set(Some(bounds)), |_, _, _, _| {})
            .absolute()
            .top(design::list::BETWEEN)
            .bottom_0()
            .left_0()
            .right_0()
    }
}

/// Where the lines start among what the list scrolls: after its light.
const LEADING: usize = 1;

pub struct Switcher {
    shell: WeakEntity<Shell>,
    open: bool,
    field: Entity<InputState>,
    query: String,
    corpus: Vec<Target>,
    /// The bots of every machine, a hidden one too, each with its role.
    bots: Vec<Bot>,
    /// The bots a request of which waits for the user: their faces ask, as in the sidebar.
    waiting: HashSet<String>,
    /// The bots' pictures, and the machines as the sidebar marks them, for the bots' rows.
    pictures: HashMap<String, Arc<gpui_kit::Image>>,
    homes: Vec<Home>,
    /// When the page of each bot was last opened in this window.
    visited: HashMap<String, u64>,
    actions: Vec<Action>,
    /// The projects the actions are made for.
    projects: Vec<String>,
    /// The bots this machine hides, listed only once something is typed or their page was opened.
    hidden: Vec<String>,
    entries: Vec<Entry>,
    list: Listing<Entry>,
    /// The result Enter chooses.
    marked: Option<String>,
    light: Light,
    /// Where the pointer was last seen: at rest, it chooses no line that comes under it.
    pointer: Point<Pixels>,
    marks: HashMap<String, Mark>,
    /// Lets the marks go once it has faded out: a running one ticks while it lives.
    forget: Option<Task<()>>,
    scroll: ScrollHandle,
    /// The result to bring into sight, found among the drawn rows once the next frame has them.
    scroll_to: Option<String>,
    _subscription: Subscription,
}

impl Switcher {
    pub fn new(shell: WeakEntity<Shell>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let field = cx.new(|cx| styled_input(say!("switcher.placeholder"), window, cx));
        let subscription =
            cx.subscribe_in(
                &field,
                window,
                |this, field, event, window, cx| match event {
                    InputEvent::Change => {
                        this.query = field.read(cx).value().to_string();
                        this.search(cx);
                    }
                    InputEvent::PressEnter { .. } => this.choose_marked(window, cx),
                    _ => {}
                },
            );
        Self {
            shell,
            open: false,
            field,
            query: String::new(),
            corpus: Vec::new(),
            bots: Vec::new(),
            waiting: HashSet::new(),
            pictures: HashMap::new(),
            homes: Vec::new(),
            visited: HashMap::new(),
            projects: Vec::new(),
            hidden: Vec::new(),
            actions: actions(&[], &[]),
            entries: Vec::new(),
            list: Listing::default(),
            marked: None,
            light: Light::default(),
            pointer: Point::default(),
            marks: HashMap::new(),
            forget: None,
            scroll: ScrollHandle::new(),
            scroll_to: None,
            _subscription: subscription,
        }
    }

    pub fn is_open(&self) -> bool {
        self.open
    }

    /// The text field.
    pub fn field(&self) -> &Entity<InputState> {
        &self.field
    }

    pub fn query(&self) -> &str {
        &self.query
    }

    /// The results as they are listed: each group's heading, then its results' titles.
    pub fn said(&self) -> Vec<(String, Vec<String>)> {
        let mut groups: Vec<(String, Vec<String>)> = Vec::new();
        for entry in &self.entries {
            match entry {
                Entry::Heading(group) => groups.push((group.heading().to_owned(), Vec::new())),
                Entry::Result(found) => {
                    if let Some((_, titles)) = groups.last_mut() {
                        titles.push(found.title.clone());
                    }
                }
            }
        }
        groups
    }

    /// The results' scroll.
    pub fn scroll(&self) -> &ScrollHandle {
        &self.scroll
    }

    /// The key of the marked result.
    pub fn marked(&self) -> Option<&str> {
        self.marked.as_deref()
    }

    /// The title of the marked result.
    pub fn marked_title(&self) -> Option<&str> {
        self.results()
            .find(|found| Some(found.key.as_str()) == self.marked.as_deref())
            .map(|found| found.title.as_str())
    }

    fn results(&self) -> impl Iterator<Item = &Found> {
        self.entries.iter().filter_map(|entry| match entry {
            Entry::Result(found) => Some(&**found),
            Entry::Heading(_) => None,
        })
    }

    /// Where the light of the marked result was last painted: its top in the list, and its height.
    pub fn light(&self) -> (Pixels, Pixels) {
        self.light.at.get()
    }

    /// The daemon's last read, when it changed what can be found. While it is open the results
    /// keep their places, under the pointer and the mark: only what they say is read again.
    pub fn set_snapshot(
        &mut self,
        snapshot: &Snapshot,
        hidden: &[String],
        hidden_bots: &[String],
        cx: &mut Context<Self>,
    ) {
        if self.hidden != hidden_bots {
            self.hidden = hidden_bots.to_vec();
        }
        let projects: Vec<String> = snapshot
            .projects
            .iter()
            .map(|p| p.name.clone())
            .filter(|name| !hidden.contains(name))
            .collect();
        self.projects = projects;
        self.actions = actions(&self.projects, &self.bots);
        let corpus = corpus(snapshot, hidden);
        if self.corpus != corpus {
            self.corpus = corpus;
            if self.open {
                self.refresh(cx);
            }
        }
    }

    /// The bots of every machine, their pictures and the machines, as the last read says them.
    pub fn set_bots(
        &mut self,
        bots: Vec<Bot>,
        waiting: HashSet<String>,
        pictures: HashMap<String, Arc<gpui_kit::Image>>,
        homes: Vec<Home>,
        cx: &mut Context<Self>,
    ) {
        if self.bots != bots
            || self.waiting != waiting
            || !crate::bots::same_pictures(&self.pictures, &pictures)
            || self.homes != homes
        {
            self.bots = bots;
            self.waiting = waiting;
            self.pictures = pictures;
            self.homes = homes;
            self.actions = actions(&self.projects, &self.bots);
            if self.open {
                self.refresh(cx);
            }
        }
    }

    /// The picture the result of the bot `id` draws.
    pub fn picture(&self, id: &str) -> Option<&Arc<gpui_kit::Image>> {
        self.pictures.get(id)
    }

    /// The page of the bot `id` opened: it is among the recent pages.
    pub fn visited(&mut self, id: &str) {
        self.visited.insert(id.to_owned(), now_ms());
    }

    pub fn open(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.open {
            return;
        }
        self.open = true;
        self.forget = None;
        self.field
            .update(cx, |field, cx| field.set_value("", window, cx));
        self.query.clear();
        self.pointer = window.mouse_position();
        // The dialog comes in whole, its lines with it.
        self.list = Listing::default().at_rest();
        self.search(cx);
        let focus = self.field.read(cx).focus_handle(cx);
        window.focus(&focus, cx);
        cx.notify();
    }

    /// Closes it: the window's host of dialogs gives the focus back to what had it.
    pub fn close(&mut self, cx: &mut Context<Self>) {
        if !self.open {
            return;
        }
        self.open = false;
        self.forget = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(MODAL).await;
            this.update(cx, |this, _| this.marks.clear()).ok();
        }));
        cx.notify();
    }

    pub fn toggle(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.open {
            self.close(cx);
        } else {
            self.open(window, cx);
        }
    }

    /// The pointer is at `position`, on that result: it marks it once it moves.
    fn pointed(&mut self, key: &str, position: Point<Pixels>, cx: &mut Context<Self>) {
        if self.pointer != position {
            self.pointer = position;
            self.mark(key, cx);
        }
    }

    /// Marks that result.
    pub fn mark(&mut self, key: &str, cx: &mut Context<Self>) {
        if self.marked.as_deref() != Some(key) && self.results().any(|found| found.key == key) {
            self.marked = Some(key.to_owned());
            cx.notify();
        }
    }

    /// The arrows: the mark moves by `by` results, from the last to the first and back.
    pub fn step(&mut self, by: isize, cx: &mut Context<Self>) {
        let keys: Vec<&str> = self.results().map(|found| found.key.as_str()).collect();
        if keys.is_empty() {
            return;
        }
        let at = self
            .marked
            .as_deref()
            .and_then(|key| keys.iter().position(|k| *k == key))
            .map_or(0, |at| {
                (at as isize + by).rem_euclid(keys.len() as isize) as usize
            });
        let key = keys[at].to_owned();
        self.scroll_to(&key);
        self.marked = Some(key);
        cx.notify();
    }

    /// Asks for that result to be in sight: the rows drawn are not the results (the ones that
    /// left still fold away among them), so the place is found in `render`.
    fn scroll_to(&mut self, key: &str) {
        self.scroll_to = Some(key.to_owned());
    }

    /// Scrolls to the result among the rows as they are drawn.
    fn bring_into_sight(&self, key: &str) {
        let rows: Vec<_> = self.list.rows().collect();
        let Some(at) = rows.iter().position(|row| row.key == key) else {
            return;
        };
        // The group's heading above the first result of it stays in sight too, past the results
        // of the group that are folding away.
        let above = rows[..at]
            .iter()
            .rposition(|row| !row.placement.is_gone())
            .filter(|above| matches!(rows[*above].value, Entry::Heading(_)));
        self.scroll.scroll_to_item(above.unwrap_or(at) + LEADING);
    }

    /// Enter: chooses the marked result.
    pub fn choose_marked(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(key) = self.marked.clone() {
            self.choose(&key, window, cx);
        }
    }

    /// Closes it and does what that result is: opens it or does it.
    pub fn choose(&mut self, key: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(then) = self
            .results()
            .find(|found| found.key == key)
            .map(|found| found.then.clone())
        else {
            return;
        };
        self.close(cx);
        // What is chosen has the focus (its page), not what had it before.
        self.shell
            .update(cx, |shell, cx| match then {
                Then::Open(selection) => shell.open(selection, window, cx),
                Then::Do(action) => action.run(shell, window, cx),
            })
            .ok();
    }

    /// Looks for what is typed again, and marks the best match, whatever its group.
    fn search(&mut self, cx: &mut Context<Self>) {
        self.entries = self.find(frame::as_page(cx));
        let mut best: Option<&Found> = None;
        for found in self.results() {
            if best.is_none_or(|best| found.score > best.score) {
                best = Some(found);
            }
        }
        self.marked = best.map(|found| found.key.clone());
        self.light.jumps = true;
        if let Some(key) = self.marked.clone() {
            self.scroll_to(&key);
        }
        self.keep_marks(cx);
        cx.notify();
    }

    /// The results as they are, each read again from the daemon's last read: a session's state
    /// and how long ago it was active, a bot's look; one that is gone leaves, and its group's
    /// heading with it when it was the last. Nothing comes in and nothing moves until something
    /// is typed.
    fn refresh(&mut self, cx: &mut Context<Self>) {
        let now = now_ms();
        let known: HashMap<String, &Target> = self
            .corpus
            .iter()
            .map(|target| (target.key(), target))
            .collect();
        let entries = std::mem::take(&mut self.entries);
        let mut kept: Vec<Entry> = Vec::new();
        for entry in entries {
            match entry {
                Entry::Heading(group) => kept.push(Entry::Heading(group)),
                Entry::Result(mut found) => {
                    // Its bot as it is now; one that is gone keeps the look its session had.
                    if let Lead::Bot(bot) = &mut found.lead
                        && let Some(now) = self.bots.iter().find(|known| known.id == bot.id)
                    {
                        **bot = now.clone();
                    }
                    let alive = match (&found.then, known.get(&found.key)) {
                        (Then::Do(Do::Setting(..)), _) => true,
                        (Then::Do(action), _) => {
                            self.actions.iter().any(|known| known.then == *action)
                        }
                        (Then::Open(Selection::Bot(id)), _) => {
                            self.bots.iter().any(|bot| bot.id == *id)
                        }
                        (
                            _,
                            Some(Target::Session {
                                mark, active_at, ..
                            }),
                        ) => {
                            found.session = Some((*mark, ago(now, *active_at)));
                            true
                        }
                        (_, known) => known.is_some(),
                    };
                    if alive {
                        kept.push(Entry::Result(found));
                    }
                }
            }
        }
        // A heading stays only over a result of its own.
        let mut entries = Vec::with_capacity(kept.len());
        for (at, entry) in kept.iter().enumerate() {
            let alone = matches!(entry, Entry::Heading(_))
                && !matches!(kept.get(at + 1), Some(Entry::Result(_)));
            if !alone {
                entries.push(entry.clone());
            }
        }
        self.entries = entries;
        let still = self
            .marked
            .as_deref()
            .is_some_and(|key| self.results().any(|found| found.key == key));
        if !still {
            let first = self.results().next().map(|found| found.key.clone());
            self.marked = first;
        }
        self.keep_marks(cx);
        cx.notify();
    }

    /// A state mark for each session result that has a state, kept from one read to the next.
    fn keep_marks(&mut self, cx: &mut Context<Self>) {
        let wanted: Vec<(String, AgentState)> = self
            .results()
            .filter_map(|found| match found.session {
                Some((Some(state), _)) => Some((found.key.clone(), state)),
                _ => None,
            })
            .collect();
        for (key, state) in wanted {
            match self.marks.get(&key) {
                Some(mark) => {
                    // GPUI Fast takes any update of an entity for a change: touch it only when
                    // it is one.
                    if mark.status.read(cx).state() != state {
                        mark.status.update(cx, |status, cx| status.set(state, cx));
                    }
                }
                None => {
                    let status = cx.new(|_| Status::new(state));
                    let icon = cx.new(|cx| StateIcon::new(status.clone(), cx));
                    self.marks.insert(key, Mark { status, icon });
                }
            }
        }
    }

    fn find(&self, as_page: bool) -> Vec<Entry> {
        let now = now_ms();
        let query = self.query.trim();
        // Scored first, the best kept, and only those built.
        let mut sessions: Vec<(u32, u64, &Target, Match)> = Vec::new();
        let mut projects: Vec<(u32, u64, &Target, Match)> = Vec::new();
        for target in &self.corpus {
            let found = match target {
                Target::Session {
                    title, active_at, ..
                } => matched(query, title, &self.line_of(target))
                    .map(|found| (&mut sessions, *active_at, found)),
                Target::Project { name, folder } => {
                    matched(query, name, folder).map(|found| (&mut projects, 0, found))
                }
                Target::Workspace { project, name } if !query.is_empty() => {
                    matched(query, name, project).map(|found| (&mut projects, 0, found))
                }
                Target::Workspace { .. } => None,
            };
            if let Some((group, active_at, found)) = found {
                group.push((found.score, active_at, target, found));
            }
        }
        // The better match first, then the one that was active last.
        let best = |mut list: Vec<(u32, u64, &Target, Match)>, most: usize| {
            list.sort_by(|a, b| b.0.cmp(&a.0).then(b.1.cmp(&a.1)));
            list.truncate(most);
            list.into_iter()
                .map(|(_, _, target, found)| self.built(target, &found, now))
                .collect::<Vec<Found>>()
        };
        let sessions = best(sessions, if query.is_empty() { RECENT } else { SESSIONS });
        let projects = best(projects, PROJECTS);
        // The one whose page was opened last comes first, then the others in their order.
        let mut bots: Vec<(u64, Found)> = self
            .bots
            .iter()
            .filter_map(|bot| {
                let visited = self.visited.get(&bot.id).copied();
                if query.is_empty() && visited.is_none() && self.hidden.contains(&bot.id) {
                    return None;
                }
                let role: Vec<&str> = bot.role.split_whitespace().take(ROLE_WORDS).collect();
                let line = bot_line(bot);
                let found = matched(query, &bot.name, &format!("{line} {}", role.join(" ")))?;
                Some((visited.unwrap_or(0), built_bot(bot, line, &found)))
            })
            .collect();
        bots.sort_by(|(a_at, a), (b_at, b)| b.score.cmp(&a.score).then(b_at.cmp(a_at)));
        bots.truncate(BOTS);
        let bots = bots.into_iter().map(|(_, found)| found).collect();
        let (mut settings, mut actions) = (Vec::new(), Vec::new());
        for action in &self.actions {
            // A project's and a bot's settings are found by what is typed alone.
            let own = matches!(action.then, Do::ProjectSettings(_) | Do::BotSettings(_));
            if own && query.is_empty() {
                continue;
            }
            if let Some(found) = matched(query, &action.title, action.words) {
                match action.then.group() {
                    Group::Settings => settings.push(self.built_action(action, &found)),
                    _ => actions.push(self.built_action(action, &found)),
                }
            }
        }
        settings.extend(found_settings(query, as_page));
        // Equal ones keep the order they are listed in.
        settings.sort_by_key(|found| std::cmp::Reverse(found.score));
        actions.sort_by_key(|found| std::cmp::Reverse(found.score));

        let mut entries = Vec::new();
        for (group, found) in [
            (Group::Bots, bots),
            (Group::Sessions, sessions),
            (Group::Projects, projects),
            (Group::Settings, settings),
            (Group::Actions, actions),
        ] {
            if found.is_empty() {
                continue;
            }
            entries.push(Entry::Heading(group));
            entries.extend(
                found
                    .into_iter()
                    .map(|found| Entry::Result(Box::new(found))),
            );
        }
        entries
    }

    fn bot(&self, id: &str) -> Option<&Bot> {
        self.bots.iter().find(|bot| bot.id == id)
    }

    /// What is said of a session, a project or a workspace at its right.
    fn line_of(&self, target: &Target) -> String {
        match target {
            Target::Session {
                project,
                place,
                bot,
                ..
            } => {
                let bot = bot.as_deref().and_then(|id| self.bot(id));
                let who = bot.map_or(say!("switcher.you"), |bot| bot.name.as_str());
                match place == place_name(&None) {
                    true => say!("switcher.session", who = who, project = project),
                    false => say!(
                        "switcher.session_in",
                        who = who,
                        project = project,
                        workspace = place
                    ),
                }
            }
            Target::Project { folder, .. } => folder.clone(),
            Target::Workspace { project, .. } => {
                say!("switcher.workspace_of", project = project)
            }
        }
    }

    /// The result of a session, a project or a workspace that matched.
    fn built(&self, target: &Target, found: &Match, now: u64) -> Found {
        let (title, lead, session, then) = match target {
            Target::Session {
                id,
                title,
                bot,
                mark,
                active_at,
                ..
            } => (
                title,
                match bot.as_deref().and_then(|id| self.bot(id)) {
                    Some(bot) => Lead::Bot(Box::new(bot.clone())),
                    None => Lead::Nothing,
                },
                Some((*mark, ago(now, *active_at))),
                Then::Open(Selection::Session(id.clone())),
            ),
            Target::Project { name, .. } => (
                name,
                Lead::Project(name.clone()),
                None,
                Then::Open(Selection::Project(name.clone())),
            ),
            Target::Workspace { project, name } => (
                name,
                Lead::Icon(Icon::Branch),
                None,
                Then::Open(Selection::Project(project.clone())),
            ),
        };
        Found {
            key: target.key(),
            score: found.score,
            title: title.clone(),
            pieces: found.pieces(title),
            line: self.line_of(target),
            lead,
            session,
            then,
        }
    }

    /// The result of an action that matched: the settings of a project or of a bot lead with its
    /// picture.
    fn built_action(&self, action: &Action, found: &Match) -> Found {
        let (lead, line) = match &action.then {
            Do::ProjectSettings(project) => (Lead::Project(project.clone()), String::new()),
            Do::BotSettings(id) => match self.bot(id) {
                Some(bot) => (Lead::Bot(Box::new(bot.clone())), bot_line(bot)),
                None => (Lead::Icon(action.icon), String::new()),
            },
            _ => (Lead::Icon(action.icon), String::new()),
        };
        Found {
            key: action.key.clone(),
            score: found.score,
            title: action.title.clone(),
            pieces: found.pieces(&action.title),
            line,
            lead,
            session: None,
            then: Then::Do(action.then.clone()),
        }
    }

    /// What the result `key` leads with, in the seat all have.
    fn seat(
        &self,
        found: &Found,
        chosen: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let key = &found.key;
        let named = |name: String| ElementId::Name(name.into());
        let drawn = match &found.lead {
            Lead::Nothing => None,
            Lead::Icon(shown) => Some(
                icon(*shown)
                    .size(space::LG)
                    .text_color(palette(cx).mute)
                    .into_any_element(),
            ),
            Lead::Project(name) => Some(
                div()
                    .id(named(format!("switcher-picture-{key}")))
                    .child(crate::project_picture::drawn(
                        name,
                        design::switcher::PICTURE,
                        cx,
                    ))
                    .test_support()
                    .into_any_element(),
            ),
            Lead::Bot(bot) => {
                // The bot itself is larger than what is its own.
                let (id, face, side) = match found.is_bot() {
                    true => (
                        format!("switcher-bot-{}", bot.id),
                        crate::bots::avatar_face_id(&bot.id),
                        design::switcher::FACE,
                    ),
                    false => (
                        format!("switcher-face-{key}"),
                        named(format!("bot-face-{key}")),
                        design::switcher::SMALL_FACE,
                    ),
                };
                let picture = self.pictures.get(&bot.id).cloned();
                let waiting = self.waiting.contains(&bot.id);
                let face =
                    crate::bots::one_of_many(bot, face, side, picture, waiting, chosen, window, cx);
                Some(
                    div()
                        .id(named(id))
                        .child(face)
                        .test_support()
                        .into_any_element(),
                )
            }
        };
        div()
            .w(design::switcher::SEAT)
            .flex()
            .items_center()
            .justify_center()
            .children(drawn)
            .into_any_element()
    }

    /// What ends the line of a result: what it is said with, then a session's state, as the tree
    /// says it, or how long ago it was active, and the mark of a bot's other machine.
    fn end(
        &self,
        found: &Found,
        chosen: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let key = &found.key;
        let named = |name: String| ElementId::Name(name.into());
        let lit = fade(
            named(format!("switcher-lit-{key}")),
            chosen,
            HOVER,
            window,
            cx,
        );
        let line = (!found.line.is_empty()).then(|| {
            let line = SharedString::from(found.line.clone());
            tipped_when_cut(
                div()
                    .id(named(format!("switcher-row-{key}-line")))
                    .reads(line.clone())
                    .min_w_0()
                    .max_w(design::switcher::BESIDE)
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .text_detail()
                    .text_color(palette(cx).faint_over(lit))
                    .child(line.clone()),
                line,
                window,
                cx,
            )
        });
        // One folds away as the other comes.
        let session = found.session.as_ref().map(|(state, ago)| {
            let mark = self.marks.get(key).map(|mark| mark.icon.clone());
            div()
                .flex()
                .items_center()
                .child(presence(
                    named(format!("switcher-mark-{key}")),
                    state.is_some() && mark.is_some(),
                    div().flex().items_center().children(mark),
                ))
                .child(presence(
                    named(format!("switcher-ago-{key}")),
                    state.is_none(),
                    meta(SharedString::from(ago.clone()), cx),
                ))
        });
        // A bot of another machine carries that machine's mark, as its row of the list does.
        let machine = match &found.lead {
            Lead::Bot(bot) if found.is_bot() => bot.machine.as_ref().and_then(|machine| {
                let home = self.homes.iter().find(|home| &home.machine == machine)?;
                let id = named(format!("switcher-machine-{}", bot.id));
                Some(machine_mark(id, home, MarkSize::Small, None))
            }),
            _ => None,
        };
        div()
            .flex()
            .items_center()
            .gap(space::SM)
            .children(line)
            .children(session)
            .children(machine)
            .into_any_element()
    }

    /// The line of a result. It has no fill of its own: the light of the list goes under it.
    fn row(
        &self,
        found: &Found,
        chosen: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let this = cx.entity().downgrade();
        let (on_click, on_move) = (this.clone(), this);
        let (key, moved_key) = (found.key.clone(), found.key.clone());
        let height = match found.is_bot() {
            true => design::switcher::BOT,
            false => design::list::LINE,
        };
        ListRow::new(row_id(&key), found.title.clone())
            .pieces(found.pieces.clone())
            .leading_wide(self.seat(found, chosen, window, cx))
            .trailing(self.end(found, chosen, window, cx))
            .decorate(move |row| {
                row.bg(transparent_black())
                    .aria_selected(chosen)
                    .min_h(height)
                    .py(step::TIGHT)
                    .gap(space::MD)
                    .on_mouse_move(move |event, _, cx| {
                        on_move
                            .update(cx, |this, cx| this.pointed(&moved_key, event.position, cx))
                            .ok();
                    })
            })
            .on_click(move |_, window, cx| {
                on_click
                    .update(cx, |this, cx| this.choose(&key, window, cx))
                    .ok();
            })
    }
}

impl Found {
    /// Whether it is a bot, not what is one's own.
    fn is_bot(&self) -> bool {
        matches!(self.then, Then::Open(Selection::Bot(_)))
    }
}

/// What `query` makes of a result: the kit's matching, and a name typed whole before any other,
/// whatever its group (`ada` is the bot Ada before the session "Ada's notes").
fn matched(query: &str, title: &str, context: &str) -> Option<Match> {
    let mut found = fuzzy::find(query, title, context)?;
    found.score += whole(&found.pieces(title));
    Some(found)
}

/// What a title adds to its score when all of it was typed.
fn whole(pieces: &[(String, bool)]) -> u32 {
    let typed = pieces.iter().any(|(_, typed)| *typed)
        && pieces
            .iter()
            .all(|(piece, typed)| *typed || piece.trim().is_empty());
    if typed { EXACT } else { 0 }
}

/// The settings `query` finds, by the names their subjects hold: the subjects, all of them while
/// nothing is typed, then their lines.
fn found_settings(query: &str, as_page: bool) -> Vec<Found> {
    let subjects = subjects(as_page);
    let words = say!("switcher.settings.words");
    let named = |subject: &Subject<SettingsPage>, name: &str| (subject.name)() == name;
    let mut found: Vec<Found> = subjects
        .iter()
        .copied()
        .filter_map(|subject| {
            let name = (subject.name)();
            // A line of its own name is this very result: it is found by that one's words too.
            let its = subject
                .lines
                .iter()
                .find(|line| named(subject, (line.name)()));
            let also = its.map_or("", |line| (line.also)());
            // It is said with the subject it is in: its own name is its title.
            let outer = subject
                .within
                .and_then(|outer| subjects.iter().find(|known| known.key == outer));
            let found = matched(query, name, &format!("{also} {words}"))?;
            Some(Found {
                key: setting_key(subject.key, ""),
                score: found.score,
                title: name.to_owned(),
                pieces: found.pieces(name),
                line: outer.map_or(String::new(), |outer| (outer.name)().to_owned()),
                lead: Lead::Icon(subject.icon),
                session: None,
                then: Then::Do(Do::Setting(subject.key, "")),
            })
        })
        .collect();
    let lines = find_all(&subjects, query, words).into_iter();
    let lines = lines.filter(|hit| {
        let there = as_page || is_in_dialog(hit.subject.key, hit.line.place);
        there && !named(hit.subject, (hit.line.name)())
    });
    found.extend(lines.take(LINES).map(|hit| {
        let name = (hit.line.name)();
        Found {
            key: setting_key(hit.subject.key, name),
            // Of two of one name, a page comes before a line of one.
            score: hit.score + whole(&hit.pieces).saturating_sub(1),
            title: name.to_owned(),
            pieces: hit.pieces,
            line: path_of(hit.subject, &subjects).to_string(),
            lead: Lead::Icon(hit.subject.icon),
            session: None,
            then: Then::Do(Do::Setting(hit.subject.key, hit.line.place)),
        }
    }));
    found
}

/// What is said of a bot at its right: the projects it works in, and its machine when it is
/// another, whose light list does not say its projects.
fn bot_line(bot: &Bot) -> String {
    let projects = bot.scope.as_ref().map(|projects| projects.join(", "));
    match (&bot.machine, projects) {
        (None, Some(projects)) => projects,
        (None, None) => say!("switcher.bot.everywhere").to_owned(),
        (Some(machine), None) => say!("switcher.bot.on", machine = machine),
        (Some(machine), Some(projects)) => say!(
            "switcher.bot.in_and_on",
            projects = projects,
            machine = machine
        ),
    }
}

/// The result of a bot that matched.
fn built_bot(bot: &Bot, line: String, found: &Match) -> Found {
    Found {
        key: bot_key(&bot.id),
        score: found.score,
        title: bot.name.clone(),
        pieces: found.pieces(&bot.name),
        line,
        lead: Lead::Bot(Box::new(bot.clone())),
        session: None,
        then: Then::Open(Selection::Bot(bot.id.clone())),
    }
}

impl Render for Switcher {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = palette(cx);
        let at = cx.background_executor().now();
        let reduce = cx.reduce_motion();
        // Closed, it keeps the results it showed while it fades out.
        if self.open {
            let items = self
                .entries
                .iter()
                .map(|entry| (entry.key(), entry.clone()));
            self.list.sync(items, at, reduce);
            if let Some(key) = self.scroll_to.take() {
                self.bring_into_sight(&key);
                // Rows that left still fold away above it: its place moves until they are gone,
                // so it is brought into sight again at each frame until then.
                if self.list.rows().any(|row| row.placement.is_gone()) {
                    self.scroll_to = Some(key);
                }
            }
        }
        let this = cx.entity().downgrade();
        let marked = self.marked.clone();
        if self.light.follow(marked.as_deref(), at, reduce) {
            window.request_animation_frame();
        }
        let mut rows = vec![self.light.drawn(p.card2, at).into_any_element()];
        for row in self.list.rows() {
            let id = ElementId::Name(format!("switcher-entry-{}", row.key).into());
            // One that left is no longer the chosen one, whatever its key.
            let chosen = !row.placement.is_gone() && marked.as_deref() == Some(row.key);
            let content = match row.value {
                Entry::Heading(group) => div()
                    .id(ElementId::Name(
                        format!("switcher-heading-{}", group.key()).into(),
                    ))
                    .reads(group.heading())
                    .h(design::list::HEADING)
                    .px(step::SNUG)
                    .flex()
                    .items_center()
                    .text_detail()
                    .text_color(p.faint)
                    .child(group.heading())
                    .test_support()
                    .into_any_element(),
                Entry::Result(found) => div()
                    .pt(design::list::BETWEEN)
                    .child(self.row(found, chosen, window, cx))
                    .into_any_element(),
            };
            rows.push(
                div()
                    .relative()
                    .child(Item::new(id, row.placement, content))
                    .children(chosen.then(|| self.light.measure()))
                    .into_any_element(),
            );
        }
        let nothing = self.open && self.entries.is_empty();
        let close_with = this.clone();
        let key_with = this.clone();
        let label = say!("switcher.label");
        crate::dialogs::modal(SWITCHER, label, self.open, cx)
            .search()
            .on_close(move |_, cx| {
                close_with.update(cx, |this, cx| this.close(cx)).ok();
            })
            .on_key(move |event: &KeyDownEvent, _, cx| {
                let by = match event.keystroke.key.as_str() {
                    "down" => 1,
                    "up" => -1,
                    _ => return,
                };
                cx.stop_propagation();
                key_with.update(cx, |this, cx| this.step(by, cx)).ok();
            })
            .scroll(&self.scroll)
            .above(
                div()
                    .id(SWITCHER_FIELD)
                    .role(Role::Group)
                    .aria_label(label)
                    .child(
                        div()
                            .id("switcher-input")
                            .h(design::switcher::FIELD)
                            .flex()
                            .items_center()
                            .gap(space::MD)
                            .text_reading()
                            .text_color(p.text)
                            .child(
                                div()
                                    .w(design::switcher::SEAT)
                                    .flex()
                                    .flex_none()
                                    .justify_center()
                                    .child(icon(Icon::Search).size(space::LG).text_color(p.mute)),
                            )
                            .child(div().flex_1().min_w_0().child(Input::new(&self.field)))
                            .child(uncovered("uncovered"))
                            .test_support(),
                    ),
            )
            .children(rows)
            .child(presence(
                "switcher-nothing",
                nothing,
                div()
                    .id("switcher-none")
                    .reads(say!("switcher.nothing"))
                    .px(step::SNUG)
                    .py(space::SM)
                    .text_detail()
                    .text_color(p.faint)
                    .child(say!("switcher.nothing"))
                    .test_support(),
            ))
            .kept(
                div()
                    .id("switcher-keys")
                    .flex_none()
                    .px(space::MD)
                    .py(space::SM)
                    .border_t_1()
                    .border_color(p.line)
                    .text_small()
                    .text_color(p.faint)
                    .child(say!("switcher.keys")),
            )
    }
}
