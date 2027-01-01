//! A project's page as its work (`docs/projects.md`, "Its work"; #2711): what waits for the user, what
//! is under way, what is to do and what was done lately, each piece on one line; at the side, who works
//! here and what comes. The daemon says it all (`project.work`), the window only draws it; a piece opens
//! in a panel over the page (`piece.rs`).
//!
//! It is not shown to the user yet: the page with tabs is ([`ProjectAsPage`]).

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use gpui_design_system::color::mix;
use gpui_design_system::motion::HOVER;
use gpui_design_system::popover::Toggle;
use gpui_design_system::{
    Align, Button, EmptyLine, Icon, Item, ListRow, Listing, Popover, Skeleton, awaiting, changing,
    enter, fade, hoverable, icon, palette, presence, selectable, space, tipped, tipped_when_cut,
    turning,
};
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, Div, ElementId, Entity, Global, InteractiveElement,
    IntoElement, ParentElement, Pixels, Render, Role, ScrollHandle, SharedString,
    StatefulInteractiveElement as _, Styled, TestSupportExt as _, Transformation, WeakEntity,
    Window, div, px, radians,
};
use serde_json::{Value, json};

use super::piece::PiecePanel;
use super::{PageTab, ProjectPage};
use crate::a11y::Told as _;
use crate::actions::{Changes, Command};
use crate::bot_tasks::TaskSession;
use crate::commands::{ShellOf, perform_later};
use crate::design::{self, Scale as _, project as size, radius, step};
use crate::message_times;
use crate::model::Bot;
use crate::routines::Routine;
use crate::sentences::{say, say_count};
use crate::shell::{Selection, now_ms};
use crate::state::{AgentState, StateIcon, Status};

/// Whether a project's page is its work, for the whole of this window: the next version turns it on
/// with everything it leads to (#2712).
#[derive(Clone, Copy, Debug, Default)]
pub struct ProjectAsPage(pub bool);

impl Global for ProjectAsPage {}

pub fn as_page(cx: &App) -> bool {
    cx.try_global::<ProjectAsPage>().is_some_and(|page| page.0)
}

/// How many pieces to do are shown: the first ones.
pub const TO_DO: usize = 5;
/// How many of the next runs of the routines are at the side.
const COMING: usize = 5;

/// What to do with an answer of the daemon.
#[derive(Clone, Debug, PartialEq)]
pub enum Then {
    /// `project.work`, the read `asked`.
    Read { project: String, asked: u64 },
    /// `items.show` of a ticket or a pull request of the piece open.
    Shown { project: String, item: ItemOf },
}

impl Then {
    pub fn project(&self) -> &str {
        match self {
            Then::Read { project, .. } | Then::Shown { project, .. } => project,
        }
    }
}

/// A ticket (`repository` none) or a pull request.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct ItemOf {
    pub repository: Option<String>,
    pub key: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Ticket {
    pub key: String,
    pub url: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Pull {
    pub repository: String,
    pub key: String,
    pub url: Option<String>,
    pub checks: Option<Checks>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Checks {
    pub ended: u64,
    pub of: u64,
    pub failing: u64,
}

/// Who asks the user something for a piece, whose card answers it.
#[derive(Clone, Debug, PartialEq)]
pub struct Asks {
    pub agent: String,
    /// Its machine, when it is not the page's.
    pub machine: Option<String>,
    pub text: Option<String>,
}

/// A live session of a piece, the bot that leads it, and its workspace on the page's machine.
#[derive(Clone, Debug, PartialEq)]
pub struct WorkSession {
    pub session: TaskSession,
    pub bot: Option<String>,
    pub workspace: Option<String>,
}

/// A piece of work, as `project.work` says it.
#[derive(Clone, Debug, PartialEq)]
pub struct Piece {
    pub id: String,
    pub title: String,
    /// `waiting_for_you`, `in_progress`, `to_do` or `done`.
    pub state: String,
    /// What it is doing: its code and its sentence, and when what is done was.
    pub code: String,
    pub says: String,
    pub at: Option<u64>,
    pub asks: Option<Asks>,
    pub tickets: Vec<Ticket>,
    pub pulls: Vec<Pull>,
    pub sessions: Vec<WorkSession>,
    /// The bots whose tasks are in it.
    pub bots: Vec<String>,
    pub workspaces: Vec<String>,
}

fn text(value: &Value) -> Option<String> {
    value.as_str().map(str::to_owned)
}

fn list<T>(value: &Value, of: impl Fn(&Value) -> Option<T>) -> Vec<T> {
    value
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(of)
        .collect()
}

impl Piece {
    pub fn of(value: &Value) -> Option<Piece> {
        let doing = &value["doing"];
        let asks = &value["asks"];
        Some(Piece {
            id: text(&value["id"])?,
            title: text(&value["title"])?,
            state: text(&value["state"])?,
            code: text(&doing["code"]).unwrap_or_default(),
            says: text(&doing["says"]).unwrap_or_default(),
            at: doing["at"].as_u64(),
            asks: text(&asks["agent"]).map(|agent| Asks {
                agent,
                machine: text(&asks["machine"]),
                text: text(&asks["text"]),
            }),
            tickets: list(&value["tickets"], |one| {
                Some(Ticket {
                    key: text(&one["key"])?,
                    url: text(&one["url"]),
                })
            }),
            pulls: list(&value["pulls"], |one| {
                let checks = &one["checks"];
                Some(Pull {
                    repository: text(&one["repository"])?,
                    key: text(&one["key"])?,
                    url: text(&one["url"]),
                    checks: checks["of"].as_u64().map(|of| Checks {
                        of,
                        ended: checks["ended"].as_u64().unwrap_or(0),
                        failing: checks["failing"].as_u64().unwrap_or(0),
                    }),
                })
            }),
            sessions: list(&value["sessions"], |one| {
                Some(WorkSession {
                    session: TaskSession::of(one),
                    bot: text(&one["bot"]),
                    workspace: text(&one["workspace"]),
                })
            }),
            bots: list(&value["tasks"], |one| text(&one["bot"])),
            workspaces: list(&value["workspaces"], text),
        })
    }

    /// The bot that has it: the one whose task it is, else the one that leads a session of it.
    pub fn bot(&self) -> Option<&str> {
        let leads = self.sessions.iter().find_map(|one| one.bot.as_deref());
        self.bots.first().map(String::as_str).or(leads)
    }

    /// Whether it is a ticket nobody has, which can be handed to someone.
    pub fn free(&self) -> bool {
        self.state == "to_do" && self.bots.is_empty() && !self.tickets.is_empty()
    }

    /// Whether it is the same work as `other`, whatever its name became as a part joined it.
    fn follows(&self, other: &Piece) -> bool {
        let session = |one: &WorkSession| one.session.id.clone();
        let pull = |one: &Pull| (one.repository.clone(), one.key.clone());
        self.id == other.id
            || (self.tickets.iter()).any(|one| other.tickets.iter().any(|o| o.key == one.key))
            || (self.pulls.iter().map(pull))
                .any(|one| other.pulls.iter().map(pull).any(|o| o == one))
            || (self.sessions.iter().map(session))
                .any(|one| other.sessions.iter().map(session).any(|o| o == one))
    }

    /// The workspaces of the page's machine its work is in.
    pub fn places(&self) -> Vec<String> {
        let own = self.sessions.iter().filter_map(|one| one.workspace.clone());
        let mut places: Vec<String> = self.workspaces.iter().cloned().chain(own).collect();
        places.sort();
        places.dedup();
        places
    }

    /// The mark before what it is doing.
    fn mark(&self) -> AgentState {
        match self.code.as_str() {
            "you" => AgentState::NeedsYou,
            "session" | "checks" => AgentState::Running,
            "someone" | "review" => AgentState::Blocked,
            "done" => AgentState::Completed,
            _ => AgentState::Idle,
        }
    }

    /// The question asked for it, else what it is doing.
    fn said(&self) -> SharedString {
        let asked = self.asks.as_ref().and_then(|asks| asks.text.clone());
        asked.unwrap_or_else(|| self.says.clone()).into()
    }
}

/// A bot of the project, and how many pieces it has.
#[derive(Clone, Debug, PartialEq)]
pub struct Worker {
    pub id: String,
    pub name: String,
    pub open: u64,
}

/// The work of a project, as the daemon said it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Work {
    pub pieces: Vec<Piece>,
    pub workers: Vec<Worker>,
    counts: [u64; 4],
}

impl Work {
    pub fn of(answer: &Value) -> Work {
        let count = |group: &Group| answer["counts"][group.state].as_u64().unwrap_or(0);
        Work {
            pieces: list(&answer["pieces"], Piece::of),
            workers: list(&answer["bots"], |one| {
                Some(Worker {
                    id: text(&one["id"])?,
                    name: text(&one["name"])?,
                    open: one["open"].as_u64().unwrap_or(0),
                })
            }),
            counts: GROUPS.each_ref().map(count),
        }
    }
}

/// A group of the page: the state of its pieces.
struct Group {
    state: &'static str,
    title: fn() -> &'static str,
}

static GROUPS: [Group; 4] = [
    Group {
        state: "waiting_for_you",
        title: || say!("project_work.waits"),
    },
    Group {
        state: "in_progress",
        title: || say!("project_work.progress"),
    },
    Group {
        state: "to_do",
        title: || say!("project_work.to_do"),
    },
    Group {
        state: "done",
        title: || say!("project_work.done"),
    },
];
const PROGRESS: usize = 1;
const TODO: usize = 2;
const DONE: usize = 3;

/// The bots as the window knows them: how each looks.
#[derive(Clone, Default)]
pub struct Crew {
    bots: Vec<Bot>,
    pictures: HashMap<String, Arc<gpui_kit::Image>>,
    waiting: HashSet<String>,
}

impl PartialEq for Crew {
    fn eq(&self, other: &Self) -> bool {
        self.bots == other.bots
            && self.waiting == other.waiting
            && crate::bots::same_pictures(&self.pictures, &other.pictures)
    }
}

impl Crew {
    pub fn new(
        bots: Vec<Bot>,
        pictures: HashMap<String, Arc<gpui_kit::Image>>,
        waiting: HashSet<String>,
    ) -> Self {
        Self {
            bots,
            pictures,
            waiting,
        }
    }

    pub fn name(&self, id: &str) -> Option<&str> {
        let bot = self.bots.iter().find(|bot| bot.id == id)?;
        Some(&bot.name)
    }

    /// The bot `id`, `side` wide, under `face`; nothing for one the window does not know yet.
    pub(super) fn face(
        &self,
        id: &str,
        face: ElementId,
        side: f32,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<AnyElement> {
        let bot = self.bots.iter().find(|bot| bot.id == id)?;
        Some(crate::bots::one_of_many(
            bot,
            face,
            side,
            self.pictures.get(id).cloned(),
            self.waiting.contains(id),
            false,
            window,
            cx,
        ))
    }
}

/// Who a ticket is handed to.
#[derive(Clone, Debug, PartialEq)]
pub enum Hand {
    Bot(String),
    Session,
}

pub const PAGE: &str = "project-home";
pub const TITLE: &str = "project-home-title";
pub const SIDE: &str = "project-side";
/// What the page says while nothing is under way.
pub const NOTHING: &str = "project-nothing-runs";

/// The group of the pieces in `state`; `<id>-title` and `<id>-count` are its heading's.
pub fn group_id(state: &str) -> ElementId {
    ElementId::Name(format!("work-{state}").into())
}
/// The line of the piece `id`, and its part `part`: `title`, `says`, `lines`, `pull`, `ticket`,
/// `when`, `act`, `give`.
pub fn piece_id(id: &str) -> ElementId {
    ElementId::Name(format!("piece-{id}").into())
}
pub fn piece_part(id: &str, part: &str) -> ElementId {
    ElementId::Name(format!("piece-{id}-{part}").into())
}
/// The line of the bot `id` at the side; `<id>-open` says how many pieces it has.
pub fn worker_id(id: &str) -> ElementId {
    ElementId::Name(format!("project-worker-{id}").into())
}
/// The next run of the routine `id` at the side.
pub fn coming_id(id: &str) -> ElementId {
    ElementId::Name(format!("project-coming-{id}").into())
}
/// Who `of` is given to, in its list: a bot's id, or `session`.
pub fn hand_id(hand: &str) -> ElementId {
    ElementId::Name(format!("give-to-{hand}").into())
}

pub struct WorkPage {
    shell: ShellOf,
    page: WeakEntity<ProjectPage>,
    project: String,
    folder: String,
    /// The project's row in the list at the left, whose picture it has.
    row: String,
    read: Option<Result<Work, String>>,
    asked: u64,
    answered: u64,
    crew: Crew,
    /// The next runs of its routines: the routine, its name and when.
    coming: Vec<(String, String, u64)>,
    changes: HashMap<String, Changes>,
    lists: [Listing<Piece>; 4],
    marks: HashMap<String, (Entity<Status>, Entity<StateIcon>)>,
    gives: HashMap<String, Entity<Popover>>,
    /// The piece open over the page, and its panel.
    open: Option<Entity<PiecePanel>>,
    /// Kept beside it: a panel read as the page is drawn would have the page drawn with it.
    open_id: Option<String>,
    folded: HashSet<&'static str>,
    width: Pixels,
    /// When the times are said.
    now: u64,
    scroll: ScrollHandle,
    renders: usize,
}

impl WorkPage {
    pub fn new(
        shell: ShellOf,
        page: WeakEntity<ProjectPage>,
        project: String,
        cx: &mut Context<Self>,
    ) -> Self {
        // Asked once the shell, which is making this page, is no longer being updated.
        let this = cx.entity();
        cx.defer(move |cx| this.update(cx, |this, cx| this.read(cx)));
        Self {
            shell,
            page,
            row: project.clone(),
            project,
            folder: String::new(),
            read: None,
            asked: 0,
            answered: 0,
            crew: Crew::default(),
            coming: Vec::new(),
            changes: HashMap::new(),
            lists: Default::default(),
            marks: HashMap::new(),
            gives: HashMap::new(),
            open: None,
            open_id: None,
            folded: HashSet::new(),
            width: size::WIDEST,
            now: now_ms(),
            scroll: ScrollHandle::new(),
            renders: 0,
        }
    }

    pub fn project(&self) -> &str {
        &self.project
    }

    pub fn renders(&self) -> usize {
        self.renders
    }

    pub fn crew(&self) -> &Crew {
        &self.crew
    }

    pub fn workers(&self) -> &[Worker] {
        self.work().map_or(&[], |work| &work.workers)
    }

    fn work(&self) -> Option<&Work> {
        self.read.as_ref()?.as_ref().ok()
    }

    /// The piece `id`, as last read.
    pub fn piece(&self, id: &str) -> Option<&Piece> {
        self.work()?.pieces.iter().find(|piece| piece.id == id)
    }

    /// The piece called `title`, as last read.
    pub fn piece_titled(&self, title: &str) -> Option<&Piece> {
        self.work()?
            .pieces
            .iter()
            .find(|piece| piece.title == title)
    }

    /// Asks the daemon for the work.
    pub fn read(&mut self, cx: &mut App) {
        self.asked += 1;
        let project = self.project.clone();
        let then = Then::Read {
            project: project.clone(),
            asked: self.asked,
        };
        let command = Command::Ask {
            method: "project.work".to_owned(),
            params: json!({"project": project}),
            then: crate::extensions::Then::Work(then),
        };
        perform_later(&self.shell, command, cx);
    }

    /// What the daemon answered to the read `asked`; one that failed leaves what was read before.
    pub fn answered(&mut self, asked: u64, answer: Result<Value, String>, cx: &mut Context<Self>) {
        if asked < self.answered {
            return;
        }
        self.answered = asked;
        let read = answer.map(|answer| Work::of(&answer));
        if (read.is_err() && self.work().is_some()) || self.read.as_ref() == Some(&read) {
            return;
        }
        self.read = Some(read);
        self.now = now_ms();
        self.say_marks(cx);
        self.say_piece(cx);
        cx.notify();
    }

    /// Each piece's mark follows what it is doing.
    fn say_marks(&mut self, cx: &mut Context<Self>) {
        let pieces = self.work().map(|work| work.pieces.clone());
        let pieces = pieces.unwrap_or_default();
        self.marks
            .retain(|id, _| pieces.iter().any(|piece| &piece.id == id));
        self.gives
            .retain(|id, _| pieces.iter().any(|piece| &piece.id == id && piece.free()));
        for piece in &pieces {
            let state = piece.mark();
            match self.marks.get(&piece.id) {
                Some((status, _)) => status.update(cx, |status, cx| status.set(state, cx)),
                None => {
                    let status = cx.new(|_| Status::new(state));
                    let mark = cx.new(|cx| StateIcon::new(status.clone(), cx));
                    self.marks.insert(piece.id.clone(), (status, mark));
                }
            }
        }
    }

    /// The piece open is as it is now; one that is no more stays as it was last known.
    fn say_piece(&mut self, cx: &mut Context<Self>) {
        let Some(panel) = self.open.clone() else {
            return;
        };
        let was = panel.read(cx).piece().clone();
        let pieces = self.work().map_or(&[][..], |work| &work.pieces);
        let now = pieces
            .iter()
            .find(|piece| piece.id == was.id)
            .or_else(|| pieces.iter().find(|piece| piece.follows(&was)))
            .cloned();
        if let Some(now) = &now {
            self.open_id = Some(now.id.clone());
        }
        let changes = self.changes.clone();
        panel.update(cx, |panel, cx| {
            if let Some(now) = now {
                panel.set(now, cx);
            }
            panel.set_changes(changes, cx);
        });
    }

    /// Opens the piece `id`: its panel, which the main area draws.
    pub fn open(&mut self, id: &str, cx: &mut Context<Self>) -> Option<Entity<PiecePanel>> {
        let piece = self.piece(id)?.clone();
        let (shell, project, row) = (self.shell.clone(), self.project.clone(), self.row.clone());
        let (crew, changes) = (self.crew.clone(), self.changes.clone());
        let workers = self.workers().to_vec();
        let panel =
            cx.new(|cx| PiecePanel::new(shell, (project, row), piece, workers, crew, changes, cx));
        self.open = Some(panel.clone());
        self.open_id = Some(id.to_owned());
        cx.notify();
        Some(panel)
    }

    /// No piece is open any more.
    pub fn closed(&mut self, cx: &mut Context<Self>) {
        if self.open.take().is_some() {
            self.open_id = None;
            cx.notify();
        }
    }

    pub fn set_head(&mut self, row: &str, folder: &str, cx: &mut Context<Self>) {
        if self.row != row || self.folder != folder {
            self.row = row.to_owned();
            self.folder = folder.to_owned();
            cx.notify();
        }
    }

    pub fn set_crew(&mut self, crew: Crew, cx: &mut Context<Self>) {
        self.crew = crew.clone();
        if let Some(panel) = self.open.clone() {
            panel.update(cx, |panel, cx| panel.set_crew(crew, cx));
        }
        cx.notify();
    }

    /// The lines changed in each workspace.
    pub fn set_changes(&mut self, changes: &HashMap<String, Changes>, cx: &mut Context<Self>) {
        if &self.changes != changes {
            self.changes = changes.clone();
            self.say_piece(cx);
            cx.notify();
        }
    }

    /// The next runs of the project's routines, the next one first.
    pub fn set_routines(&mut self, routines: &[Routine], cx: &mut Context<Self>) {
        let next = |one: &Routine| {
            let at = one.next_at.filter(|_| !one.paused)?;
            Some((one.id.clone(), one.name.clone(), at))
        };
        let mut coming: Vec<_> = routines.iter().filter_map(next).collect();
        coming.sort_by_key(|(_, _, at)| *at);
        coming.truncate(COMING);
        if self.coming != coming {
            self.coming = coming;
            cx.notify();
        }
    }

    /// The room the page has.
    pub fn set_width(&mut self, width: Pixels, cx: &mut Context<Self>) {
        if self.width != width {
            self.width = width;
            cx.notify();
        }
    }

    /// The times move on: drawn again only when one of them is said otherwise.
    pub fn tick(&mut self, now: u64, cx: &mut Context<Self>) {
        let done = self.work().into_iter().flat_map(|work| &work.pieces);
        let moved = done
            .filter_map(|piece| piece.at)
            .any(|at| message_times::brief(at, now) != message_times::brief(at, self.now))
            || (self.coming.iter()).any(|(_, _, at)| {
                message_times::due(*at, now) != message_times::due(*at, self.now)
            });
        if moved {
            self.now = now;
            cx.notify();
        }
    }

    /// What opens the piece `id`.
    fn opens(&self, id: &str) -> impl Fn(&mut Window, &mut App) + 'static + use<> {
        let (shell, id) = (self.shell.clone(), id.to_owned());
        move |window, cx| {
            shell
                .update(cx, |shell, cx| shell.open_piece(&id, window, cx))
                .ok();
        }
    }
}

/// `+13 −1`, of several workspaces together; nothing when nothing changed.
pub(super) fn lines_of(changes: &HashMap<String, Changes>, places: &[String]) -> Option<Changes> {
    let of = places.iter().filter_map(|place| changes.get(place));
    let all = of.fold(Changes::default(), |all, one| Changes {
        added: all.added + one.added,
        removed: all.removed + one.removed,
        capped: all.capped || one.capped,
    });
    (all.added + all.removed > 0).then_some(all)
}

/// The lines added and removed, in their colours.
pub(super) fn lines_said(id: ElementId, lines: Changes, cx: &App) -> AnyElement {
    let p = palette(cx);
    // Capped, the daemon stopped counting: there are more.
    let least = if lines.capped { "≥" } else { "" };
    let (added, removed) = (
        format!("{least}+{}", lines.added),
        format!("−{}", lines.removed),
    );
    div()
        .id(id)
        .reads(SharedString::from(format!("{added} {removed}")))
        .flex_none()
        .flex()
        .gap(step::TIGHT)
        .mono_small()
        .child(div().text_color(p.ok).child(added))
        .child(div().text_color(p.fail).child(removed))
        .test_support()
        .into_any_element()
}

/// `#412` and its checks: how many ended, or a sign once they all did.
fn pull_said(id: ElementId, pull: &Pull, window: &mut Window, cx: &mut App) -> AnyElement {
    let p = palette(cx);
    let checks = pull.checks.map(|checks| {
        let Checks { ended, of, failing } = checks;
        let said = match (failing, ended < of) {
            (1.., _) => say!("project_work.checks.failed", failing = failing, of = of),
            (_, true) => say!("project_work.checks.run", ended = ended, of = of),
            _ => say!("project_work.checks.passed").to_owned(),
        };
        let sign = |glyph: Icon, ink| icon(glyph).size(px(14.)).text_color(ink).into_any_element();
        let drawn = match (failing, ended < of) {
            (1.., _) => sign(crate::glyphs::FAILED, p.fail),
            (_, true) => div()
                .text_color(p.run)
                .child(format!("{ended}/{of}"))
                .into_any_element(),
            _ => sign(Icon::Check, p.ok),
        };
        let mark = div()
            .id(ElementId::NamedChild(Arc::new(id.clone()), "checks".into()))
            .flex_none()
            .reads(SharedString::from(said.clone()))
            .child(drawn);
        tipped(mark, said, 18., window, cx).into_any_element()
    });
    let key = SharedString::from(pull.key.clone());
    div()
        .id(id)
        .flex_none()
        .flex()
        .items_center()
        .gap(step::TIGHT)
        .mono_small()
        .text_color(p.mute)
        .noted(key.clone())
        .child(key)
        .children(checks)
        .test_support()
        .into_any_element()
}

/// The heading of a part of the side or of a piece: its name, how many it holds and the chevron that
/// folds it.
pub(super) fn heading(
    id: &str,
    title: impl Into<SharedString>,
    count: usize,
    open: bool,
    toggles: impl Fn(&mut Window, &mut App) + 'static,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let p = palette(cx);
    let title = title.into();
    let part = |part: &str| ElementId::Name(format!("{id}-{part}").into());
    let turned = turning(part("chevron"), open, window, cx);
    let fold = div()
        .id(SharedString::from(id.to_owned()))
        .h(design::list::FOLD)
        .px(space::SM)
        .rounded(radius::SMALL)
        .flex()
        .items_center()
        .gap(step::TIGHT)
        .text_detail()
        .font_weight(design::LABEL)
        .cursor_pointer()
        .aria_label(title.clone())
        .aria_expanded(open)
        .presses(move |_, window, cx| toggles(window, cx));
    let count = (count > 0).then(|| SharedString::from(count.to_string()));
    let count_id = part("count");
    hoverable(fold, move |fold, hover| {
        let ink = mix(p.faint, p.text, hover);
        fold.text_color(ink)
            .child(title)
            .children(count.map(|count| {
                div()
                    .id(count_id)
                    .reads(count.clone())
                    .child(count)
                    .test_support()
            }))
            .child(
                icon(Icon::Chevron)
                    .size(px(14.))
                    .flex_none()
                    .text_color(ink)
                    .with_transformation(Transformation::rotate(radians(
                        -std::f32::consts::FRAC_PI_2 * turned,
                    ))),
            )
    })
    .into_any_element()
}

/// The button that hands the ticket of `piece` to someone, and the list of who it can be: the bots of
/// the project, each with its face, and a new session. `main`: it is the panel's own action.
pub(super) fn give(
    shell: ShellOf,
    project: String,
    piece: &Piece,
    main: bool,
    hands: impl Fn(&App) -> (Vec<Worker>, Crew) + 'static,
    cx: &mut Context<Popover>,
) -> Popover {
    let id = match main {
        true => ElementId::Name("piece-panel-give".into()),
        false => piece_part(&piece.id, "give"),
    };
    let button = id.clone();
    let piece = piece.clone();
    let popover = cx.entity().downgrade();
    Popover::new(
        ElementId::NamedChild(Arc::new(id), "hands".into()),
        move |_, toggle: Toggle, _, _| {
            let words = say!("project_work.give");
            let made = match main {
                true => Button::primary(button.clone(), words),
                false => Button::secondary(button.clone(), words),
            };
            made.track_focus(toggle.focus())
                .on_click(move |_, window, cx| toggle.call(window, cx))
                .into_any_element()
        },
        move |window, cx| {
            let p = palette(cx);
            let (workers, crew) = hands(cx);
            let gives = |to: Hand| {
                let (shell, project, piece, closes) = (
                    shell.clone(),
                    project.clone(),
                    piece.clone(),
                    popover.clone(),
                );
                move |window: &mut Window, cx: &mut App| {
                    closes
                        .update(cx, |popover, cx| popover.close(window, cx))
                        .ok();
                    shell
                        .update(cx, |shell, cx| {
                            shell.give_piece(&project, &piece, to.clone(), window, cx)
                        })
                        .ok();
                }
            };
            let seat = |content: AnyElement| {
                div()
                    .size(px(size::SMALL_FACE))
                    .flex_none()
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(content)
            };
            let mut rows = Vec::new();
            for worker in &workers {
                let face = ElementId::Name(format!("give-to-face-{}", worker.id).into());
                let face = crew.face(&worker.id, face, size::SMALL_FACE, window, cx);
                let gives = gives(Hand::Bot(worker.id.clone()));
                rows.push(
                    ListRow::new(hand_id(&worker.id), worker.name.clone())
                        .leading_wide(seat(face.unwrap_or_else(|| div().into_any_element())))
                        .on_click(move |_, window, cx| gives(window, cx)),
                );
            }
            let session = icon(crate::glyphs::SESSION)
                .size(size::ICON)
                .text_color(p.mute)
                .into_any_element();
            let starts = gives(Hand::Session);
            rows.push(
                ListRow::new(hand_id("session"), say!("project_work.new_session"))
                    .leading_wide(seat(session))
                    .on_click(move |_, window, cx| starts(window, cx)),
            );
            div()
                .w(size::HANDS)
                .flex()
                .flex_col()
                .gap(design::list::BETWEEN)
                .children(rows)
                .into_any_element()
        },
        cx,
    )
    .align(Align::End)
    .label(say!("project_work.hands"))
}

impl WorkPage {
    /// What a line starts with: the bot that has the piece, else what it is made of.
    fn lead(&self, piece: &Piece, window: &mut Window, cx: &mut App) -> AnyElement {
        let p = palette(cx);
        let seat = || {
            div()
                .size(px(size::SEAT))
                .flex_none()
                .flex()
                .items_center()
                .justify_center()
        };
        let mark = || self.marks.get(&piece.id).map(|(_, mark)| mark.clone());
        // What is to do and what is done start with their mark, as in every list.
        if matches!(piece.state.as_str(), "to_do" | "done") {
            return seat().children(mark()).into_any_element();
        }
        if let Some(bot) = piece.bot()
            && let Some(name) = self.crew.name(bot).map(str::to_owned)
            && let Some(face) =
                self.crew
                    .face(bot, piece_part(&piece.id, "face"), size::SEAT, window, cx)
        {
            let seat = seat()
                .id(piece_part(&piece.id, "lead"))
                .noted(name.clone())
                .child(face);
            return tipped(seat, name, size::SEAT, window, cx).into_any_element();
        }
        let (glyph, said) = match (piece.sessions.is_empty(), piece.pulls.is_empty()) {
            (false, _) => (crate::glyphs::SESSION, say!("project_work.lead.session")),
            (_, false) => (crate::glyphs::PULL_REQUEST, say!("project_work.lead.pull")),
            _ => (crate::glyphs::TICKET, say!("project_work.lead.ticket")),
        };
        let seat = seat()
            .id(piece_part(&piece.id, "lead"))
            .noted(said)
            .child(icon(glyph).size(size::ICON).text_color(p.mute));
        tipped(seat, said, size::SEAT, window, cx).into_any_element()
    }

    /// The button of a free ticket, made the first time its line is drawn.
    fn give_of(&mut self, piece: &Piece, cx: &mut Context<Self>) -> Option<Entity<Popover>> {
        if !piece.free() {
            return None;
        }
        if let Some(give) = self.gives.get(&piece.id) {
            return Some(give.clone());
        }
        let (shell, project, this) = (
            self.shell.clone(),
            self.project.clone(),
            cx.entity().downgrade(),
        );
        let made = cx.new(|cx| {
            let hands = move |cx: &App| {
                this.read_with(cx, |this, _| (this.workers().to_vec(), this.crew.clone()))
                    .unwrap_or_default()
            };
            give(shell, project, piece, false, hands, cx)
        });
        self.gives.insert(piece.id.clone(), made.clone());
        Some(made)
    }

    /// The line of a piece: who has it, its name and what it is doing, its numbers, and the one thing
    /// to do.
    fn line(&mut self, piece: &Piece, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let p = palette(cx);
        let part = |name: &str| piece_part(&piece.id, name);
        let low = matches!(piece.state.as_str(), "to_do" | "done");
        let open = self.open_id.as_ref() == Some(&piece.id);
        let lead = self.lead(piece, window, cx);
        let title = SharedString::from(piece.title.clone());
        let name = div()
            .id(part("title"))
            .noted(title.clone())
            .text_interface()
            .overflow_hidden()
            .whitespace_nowrap()
            .text_ellipsis()
            .child(title.clone());
        let name = tipped_when_cut(name, title.clone(), window, cx);
        // A piece to do says it by its group; one a bot has, who.
        let says = (!low || (piece.state == "to_do" && piece.code != "to_do")).then(|| {
            let id = part("says");
            let mark = (!low).then(|| self.marks.get(&piece.id).map(|(_, mark)| mark.clone()));
            let said = changing(part("says-fade"), piece.said(), move |said| {
                div()
                    .id(id)
                    .reads(said.clone())
                    .min_w_0()
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .child(said)
                    .test_support()
                    .into_any_element()
            });
            div()
                .flex()
                .items_center()
                .gap(step::TIGHT)
                .min_w_0()
                .text_detail()
                .text_color(p.mute)
                .children(mark.flatten())
                .child(div().min_w_0().flex_1().child(said))
        });
        let lines = (!low && self.width > size::NARROW)
            .then(|| lines_of(&self.changes, &piece.places()))
            .flatten()
            .map(|lines| lines_said(part("lines"), lines, cx));
        let number = match (piece.pulls.last(), piece.tickets.first()) {
            (Some(pull), _) => Some(pull_said(part("pull"), pull, window, cx)),
            (None, Some(ticket)) => {
                let key = SharedString::from(ticket.key.clone());
                let number = div()
                    .id(part("ticket"))
                    .flex_none()
                    .reads(key.clone())
                    .mono_small()
                    .text_color(p.faint)
                    .child(key)
                    .test_support();
                Some(number.into_any_element())
            }
            _ => None,
        };
        let when = piece.at.filter(|_| piece.state == "done").map(|at| {
            let said = SharedString::from(message_times::brief(at, self.now));
            div()
                .id(part("when"))
                .flex_none()
                .min_w(px(size::SEAT * 2.))
                .text_right()
                .reads(said.clone())
                .text_small()
                .text_color(p.faint)
                .child(said)
                .test_support()
        });
        let act = (piece.state == "waiting_for_you" && piece.asks.is_some()).then(|| {
            let opens = self.opens(&piece.id);
            Button::secondary(part("act"), say!("project_work.answer"))
                .on_click(move |_, window, cx| opens(window, cx))
        });
        let give = self.give_of(piece, cx);
        // In sight for the keyboard and while its list is open, as under the pointer.
        let held = give.as_ref().is_some_and(|give| {
            let give = give.read(cx);
            give.is_open() || give.trigger_focus().is_focused(window)
        });
        let held = fade(part("give-held"), held, HOVER, window, cx);
        let opens = self.opens(&piece.id);
        let row = div()
            .id(piece_id(&piece.id))
            .relative()
            .w_full()
            .min_h(if low { size::LOW_LINE } else { size::LINE })
            .pl(step::SNUG)
            .pr(step::SNUG)
            .rounded(radius::BOT)
            .flex()
            .items_center()
            .gap(space::MD)
            .cursor_pointer()
            .aria_label(title)
            .aria_selected(open)
            .presses(move |_, window, cx| opens(window, cx));
        let words = div()
            .flex_1()
            .min_w_0()
            .py(space::XS)
            .text_color(if piece.state == "done" {
                p.mute
            } else {
                p.text
            })
            .child(name)
            .children(says);
        let facts = div()
            .flex_none()
            .flex()
            .items_center()
            .gap(space::MD)
            .children(lines)
            .children(number)
            .children(when);
        let own = |id: ElementId, control: AnyElement| {
            // Its click is its own, not the line's.
            div()
                .id(id)
                .flex_none()
                .on_click(|_, _, cx| cx.stop_propagation())
                .child(control)
        };
        let act = act.map(|act| own(part("act-slot"), act.into_any_element()));
        let give = give.map(|give| own(part("give-slot"), give.into_any_element()));
        selectable(row, open, move |row, hover, chosen| {
            let lit = (size::LIT * hover).max(size::OPEN * chosen);
            // The number gives its place to the button that hands the ticket.
            let handing = if give.is_some() { hover.max(held) } else { 0. };
            row.bg(mix(p.card, p.card2, lit))
                .child(lead)
                .child(words)
                .child(facts.opacity(1. - handing))
                .children(act)
                .children(give.map(|give| {
                    div()
                        .absolute()
                        .right(step::TIGHT)
                        .top_0()
                        .bottom_0()
                        .flex()
                        .items_center()
                        .opacity(handing)
                        .child(give)
                }))
        })
        .into_any_element()
    }

    /// The group `at` of the page, its pieces in a card under its name and how many there are.
    fn group(&mut self, at: usize, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let p = palette(cx);
        let Group { state, title } = &GROUPS[at];
        let (pieces, count) = self.work().map_or((Vec::new(), 0), |work| {
            let of = work.pieces.iter().filter(|piece| piece.state == *state);
            let most = if at == TODO { TO_DO } else { usize::MAX };
            (of.take(most).cloned().collect(), work.counts[at])
        });
        let any = !pieces.is_empty();
        let (now, reduce) = (cx.background_executor().now(), cx.reduce_motion());
        let keyed = pieces
            .into_iter()
            .map(|piece: Piece| (piece.id.clone(), piece));
        self.lists[at].sync(keyed, now, reduce);
        let drawn: Vec<_> = self.lists[at]
            .rows()
            .map(|row| (row.value.clone(), row.placement))
            .collect();
        let mut lines = Vec::new();
        for (piece, placement) in drawn {
            let line = self.line(&piece, window, cx);
            let line =
                crate::sight::in_sight(piece_part(&piece.id, "sight"), line).tall(if at >= TODO {
                    size::LOW_LINE
                } else {
                    size::LINE
                });
            let item = ElementId::Name(format!("piece-{}-item-{state}", piece.id).into());
            lines.push(
                Item::new(item, placement, line)
                    .gap(design::list::BETWEEN)
                    .into_any_element(),
            );
        }
        let title = title();
        let part = |part: &str| ElementId::Name(format!("work-{state}-{part}").into());
        let counted = SharedString::from(count.to_string());
        let count_id = part("count");
        let count = (at != DONE && count > 0).then(|| {
            changing(part("count-fade"), counted, move |said| {
                div()
                    .id(count_id)
                    .reads(said.clone())
                    .text_color(p.faint)
                    .child(said)
                    .test_support()
                    .into_any_element()
            })
        });
        let head = div()
            .flex()
            .items_center()
            .gap(space::SM)
            .pl(step::WIDE)
            .pb(space::SM)
            .text_heading()
            .child(
                div()
                    .id(part("title"))
                    .role(Role::Heading)
                    .aria_level(2)
                    .aria_label(title)
                    .child(title)
                    .test_support(),
            )
            .children(count);
        // Only what is under way is there with nothing in it: it says so.
        let nothing = (at == PROGRESS).then(|| {
            let said = say!("project_work.nothing");
            let words = div()
                .id(NOTHING)
                .p(step::WIDE)
                .text_interface()
                .text_color(p.faint)
                .reads(said)
                .child(said)
                .test_support();
            presence("project-nothing-runs-shown", !any, words)
        });
        let group = div()
            .id(group_id(state))
            .pb(space::XL)
            .child(head)
            .child(
                div()
                    .rounded(radius::CARD)
                    .bg(p.card)
                    .p(space::XS)
                    .child(crate::tree::lines(lines))
                    .children(nothing),
            )
            .test_support();
        presence(part("shown"), any || at == PROGRESS, group).into_any_element()
    }

    /// A part of the side, folded by its heading.
    fn beside(
        &self,
        id: &'static str,
        title: &'static str,
        rows: Vec<AnyElement>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let this = cx.entity().downgrade();
        let open = !self.folded.contains(id);
        let toggles = move |_: &mut Window, cx: &mut App| {
            this.update(cx, |this, cx| {
                if !this.folded.remove(id) {
                    this.folded.insert(id);
                }
                cx.notify();
            })
            .ok();
        };
        let body = ElementId::Name(format!("{id}-body").into());
        div()
            .child(heading(id, title, 0, open, toggles, window, cx))
            .child(presence(body, open, crate::tree::lines(rows)))
    }

    /// Who works here, and the next runs of the project's routines.
    fn side(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let p = palette(cx);
        let workers = self.workers().to_vec();
        let mut rows = Vec::new();
        for worker in &workers {
            let face = ElementId::Name(format!("project-worker-{}-face", worker.id).into());
            let face = self.crew.face(&worker.id, face, size::FACE, window, cx);
            let open = (worker.open > 0).then(|| {
                let said = SharedString::from(say_count!("project_work.open", worker.open));
                div()
                    .id(ElementId::Name(
                        format!("project-worker-{}-open", worker.id).into(),
                    ))
                    .reads(said.clone())
                    .text_small()
                    .text_color(p.faint)
                    .child(said)
                    .test_support()
            });
            let (shell, id) = (self.shell.clone(), worker.id.clone());
            let row = ListRow::new(worker_id(&worker.id), worker.name.clone())
                .leading_wide(div().size(px(size::FACE)).flex_none().children(face))
                .on_click(move |_, window, cx| {
                    let bot = Selection::Bot(id.clone());
                    shell
                        .update(cx, |shell, cx| shell.open(bot, window, cx))
                        .ok();
                });
            let row = match open {
                Some(open) => row.trailing(open),
                None => row,
            };
            rows.push(row.into_any_element());
        }
        if workers.is_empty() && self.work().is_some() {
            let said = say!("project_work.no_bot");
            rows.push(
                div()
                    .id("project-no-bot")
                    .px(step::SNUG)
                    .py(space::SM)
                    .text_interface()
                    .text_color(p.faint)
                    .reads(said)
                    .child(said)
                    .test_support()
                    .into_any_element(),
            );
        }
        let who = self.beside("project-crew", say!("project_work.crew"), rows, window, cx);
        let coming: Vec<AnyElement> = (self.coming.iter())
            .map(|(id, name, at)| {
                let said = SharedString::from(message_times::due(*at, self.now));
                let when = div()
                    .id(ElementId::Name(format!("project-coming-{id}-when").into()))
                    .reads(said.clone())
                    .text_small()
                    .text_color(p.faint)
                    .child(said)
                    .test_support();
                let (shell, page, project, id) = (
                    self.shell.clone(),
                    self.page.clone(),
                    self.project.clone(),
                    id.clone(),
                );
                ListRow::new(coming_id(&id), name.clone())
                    .leading(
                        icon(Icon::Clock)
                            .size(design::list::PICTURE)
                            .text_color(p.mute),
                    )
                    .trailing(when)
                    .on_click(move |_, _, cx| {
                        page.update(cx, |page, cx| page.show_routine(&id, cx)).ok();
                        // The shell keeps the history.
                        let tab = PageTab::Routines;
                        shell
                            .update(cx, |shell, cx| shell.tab_chosen(&project, tab, cx))
                            .ok();
                    })
                    .into_any_element()
            })
            .collect();
        let any = !coming.is_empty();
        let coming = self.beside("project-coming", say!("coming.title"), coming, window, cx);
        div()
            .id(SIDE)
            .w_full()
            .rounded(radius::CARD)
            .bg(design::work(&p))
            .p(space::SM)
            .child(who)
            .child(presence("project-coming-shown", any, coming).space(step::WIDE))
            .test_support()
            .into_any_element()
    }

    /// The header: the project's picture and name, where it is, and what starts something in it.
    fn header(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let p = palette(cx);
        let title = SharedString::from(self.project.clone());
        let name = div()
            .id(TITLE)
            .role(Role::Heading)
            .aria_level(1)
            .aria_label(title.clone())
            .min_w_0()
            .overflow_hidden()
            .whitespace_nowrap()
            .text_ellipsis()
            .text_title()
            .child(title)
            .test_support();
        let folder = SharedString::from(super::home_relative(&self.folder));
        let path = div()
            .id("project-home-folder")
            .reads(folder.clone())
            .min_w_0()
            .overflow_hidden()
            .whitespace_nowrap()
            .text_ellipsis()
            .text_detail()
            .text_color(p.faint)
            .child(folder)
            .test_support();
        let (shell, project) = (self.shell.clone(), self.project.clone());
        let new = Button::secondary("project-new-session", say!("new_session.title"))
            .leading(Icon::Plus)
            .on_click(move |_, window, cx| {
                shell
                    .update(cx, |shell, cx| shell.new_session_in(&project, window, cx))
                    .ok();
            });
        // What starts something is held while the machine of the page takes no change.
        let new = crate::machines::hold_unless_off(
            div().id("project-new-session-held").flex_none().child(new),
            window,
            cx,
        );
        let (shell, project) = (self.shell.clone(), self.project.clone());
        let settings = Button::icon(
            "project-settings",
            crate::glyphs::SLIDERS,
            say!("project_work.settings", project = self.project),
        )
        .on_click(move |_, window, cx| {
            let settings = Selection::ProjectSettings(project.clone());
            shell
                .update(cx, |shell, cx| shell.open(settings, window, cx))
                .ok();
        });
        div()
            .h(design::HEADER)
            .flex_none()
            .flex()
            .items_center()
            .gap(step::SNUG)
            .child(crate::project_picture::drawn(&self.row, size::PICTURE, cx))
            .child(name)
            .child(path)
            .child(new)
            .child(div().flex_1())
            .child(settings)
            .into_any_element()
    }
}

impl Render for WorkPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.renders += 1;
        crate::timings::built::<Self>(cx);
        let key =
            |part: &str| ElementId::Name(format!("enter-{}-home-{part}", self.project).into());
        let (head, main, aside) = (key("head"), key("work"), key("side"));
        let header = self.header(window, cx);
        let failed = match &self.read {
            Some(Err(why)) => Some(why.clone()),
            _ => None,
        };
        let pending = self.read.is_none();
        let groups: Vec<AnyElement> = (0..GROUPS.len())
            .map(|at| self.group(at, window, cx))
            .collect();
        let bars =
            (0..3).map(|at| Skeleton::new(format!("project-work-skeleton-{at}")).h(design::LINE));
        let skeleton = div().flex().flex_col().gap(space::SM).children(bars);
        let work = awaiting(
            "project-work-wait",
            pending,
            skeleton,
            div().children(groups),
        );
        let this = cx.entity().downgrade();
        let problem = failed.map(|why| {
            let again = Button::secondary("project-work-again", say!("project_work.again"))
                .on_click(move |_, _, cx| {
                    this.update(cx, |this, cx| this.read(cx)).ok();
                });
            let said = say!("project_work.not_read", why = why);
            EmptyLine::new("project-work-not-read", crate::glyphs::FAILED, said).action(again)
        });
        let side = self.side(window, cx);
        let one = self.width <= size::ONE_COLUMN;
        let pad = if self.width <= size::NARROW {
            space::MD
        } else {
            space::XL
        };
        let main = enter(
            main,
            1,
            match problem {
                Some(problem) => div().child(problem),
                None => div().child(work),
            },
        );
        let aside = enter(aside, 2, side);
        let content = match one {
            true => div()
                .flex()
                .flex_col()
                .gap(space::XL)
                .child(main)
                .child(aside),
            false => div()
                .flex()
                .items_start()
                .gap(design::GROUPS)
                .child(div().flex_1().min_w_0().child(main))
                .child(div().w(size::SIDE).flex_none().child(aside)),
        };
        let content = div().id("project-home-held").child(content);
        let content = crate::machines::hold_unless_covered(content, window, cx);
        let column = || {
            div()
                .w_full()
                .max_w(size::WIDEST + pad * 2.)
                .mx_auto()
                .px(pad)
        };
        div()
            .id(PAGE)
            .size_full()
            .flex()
            .flex_col()
            .child(column().flex_none().child(enter(head, 0, header)))
            .child(
                div()
                    .id("project-home-scroll")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .track_scroll(&self.scroll)
                    .child(column().pt(space::XS).pb(space::XXXL).child(content)),
            )
            .test_support()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn piece(value: Value) -> Piece {
        Piece::of(&value).expect("a piece")
    }

    fn said(id: &str, state: &str, more: Value) -> Piece {
        let mut value = json!({"id": id, "title": "Sign in again", "state": state,
            "doing": {"code": state, "says": "To do"}});
        for (key, of) in more.as_object().into_iter().flatten() {
            value[key] = of.clone();
        }
        piece(value)
    }

    #[test]
    fn a_line_says_the_question_asked_else_what_the_piece_does() {
        let waits = json!({"doing": {"code": "you", "says": "Waits for you"},
            "asks": {"agent": "b1", "machine": null, "text": "Keep it?"}});
        assert_eq!(
            said("a", "waiting_for_you", waits.clone()).said(),
            "Keep it?"
        );
        let mut held = waits;
        held["asks"]["text"] = Value::Null;
        assert_eq!(said("a", "waiting_for_you", held).said(), "Waits for you");
    }

    #[test]
    fn a_ticket_is_handed_while_nobody_has_it() {
        let ticket = json!([{"key": "#5", "url": null}]);
        assert!(said("a", "to_do", json!({"tickets": ticket})).free());
        let task = json!([{"id": 1, "bot": "b1"}]);
        assert!(!said("a", "to_do", json!({"tickets": ticket, "tasks": task})).free());
        assert!(!said("a", "in_progress", json!({"tickets": ticket})).free());
        assert!(!said("a", "to_do", json!({})).free());
    }

    #[test]
    fn a_piece_is_followed_as_a_ticket_joins_it() {
        let session =
            json!([{"id": "s1", "title": "Login", "state": "idle", "workspace": "login"}]);
        let was = said("session s1", "in_progress", json!({"sessions": session}));
        let now = said(
            "ticket #5",
            "in_progress",
            json!({"sessions": session, "tickets": [{"key": "#5"}], "workspaces": ["login"]}),
        );
        assert!(now.follows(&was));
        assert_eq!(now.places(), ["login"]);
        assert!(!said("ticket #6", "to_do", json!({})).follows(&was));
    }
}
