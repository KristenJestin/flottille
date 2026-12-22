//! A bot's tasks in the window (`docs/bots.md`, "Its tasks"): the light list of its open tasks at
//! the top of its conversation, each with its sessions folded under it, which shows nothing at all
//! when there is none; the task's card in the conversation, drawn from the task as it is now, so
//! that it updates in place; and the task history of its "⋯". The user reads them and never
//! manages one.

use std::collections::{HashMap, HashSet};

use flottille_protocol::words;
use gpui_design_system::color::mix;
use gpui_design_system::{
    Icon, Item, Listing, Palette, Skeleton, Type as _, awaiting, changing, hoverable, icon,
    palette, presence, presence_of, space, turning,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, ElementId, Entity, InteractiveElement, IntoElement,
    ParentElement, Render, Role, SharedString, StatefulInteractiveElement as _, Styled,
    TestSupportExt as _, Transformation, WeakEntity, Window, div, px, radians,
};
use serde_json::Value;

use crate::a11y::Told as _;
use crate::shell::Shell;
use crate::state::{AgentState, Pill, StateIcon, Status};

/// The "⋯" entry of a bot's page that opens its task history.
pub const HISTORY_ENTRY: &str = "Tasks";

/// One session attached to a task, as its machine last said it.
#[derive(Clone, Debug, PartialEq)]
pub struct TaskSession {
    pub id: String,
    pub title: String,
    /// `starting`, `working`, `idle`, `ended`, `failed` or `unknown`.
    pub state: String,
    /// The machine it runs on, when it is another.
    pub machine: Option<String>,
    /// Its pull request, as its line says it (`#7 open`).
    pub pull: Option<String>,
    /// Its pull request's page, which its link opens.
    pub pull_url: Option<String>,
    /// Its pull request's key (`#7`).
    pub pull_key: Option<String>,
    /// The ticket it is about (`#5`), and its page.
    pub ticket: Option<String>,
    pub ticket_url: Option<String>,
    /// Its project and the model it runs on, by name.
    pub project: Option<String>,
    pub model: Option<String>,
    /// It waits for the user: a question or a request held for them.
    pub needs_you: bool,
}

/// A task of the bot's.
#[derive(Clone, Debug, PartialEq)]
pub struct Task {
    pub id: u64,
    pub title: String,
    /// `to_do`, `in_progress`, `waiting_for_you`, `done` or `dropped`.
    pub state: String,
    pub sessions: Vec<TaskSession>,
    /// Its pull requests and its tickets, as the bot gave them (#2126).
    pub pulls: Vec<String>,
    pub tickets: Vec<String>,
    /// The bot's watches that belong to it.
    pub watches: Vec<Watch>,
    pub proof: Option<String>,
    pub reason: Option<String>,
    /// The days it had not moved when its bot was last woken for it, while it still has not.
    pub stuck_days: Option<u64>,
    /// What the last session its bot stopped left it (#2077).
    pub handoff: Option<Handoff>,
}

/// A watch of a task: a subscription of its bot's that belongs to it, and what it follows.
#[derive(Clone, Debug, PartialEq)]
pub struct Watch {
    pub id: String,
    pub named: String,
}

/// The handoff of the last session a bot stopped before the work of its task was done.
#[derive(Clone, Debug, PartialEq)]
pub struct Handoff {
    /// `asked`, `written` or `none`.
    pub state: String,
    /// The session's title.
    pub title: String,
    pub text: Option<String>,
    /// Why there is none.
    pub why: Option<String>,
}

impl Handoff {
    fn of(value: &Value) -> Option<Handoff> {
        Some(Handoff {
            state: text_of(&value["state"])?,
            title: text_of(&value["title"]).unwrap_or_default(),
            text: text_of(&value["text"]),
            why: text_of(&value["why"]),
        })
    }

    /// Its line on the card: `Handoff from «Login»`.
    pub fn said(&self) -> Option<String> {
        words::task_handoff_said(&self.state, &self.title, self.why.as_deref())
    }
}

/// The bot's tasks as `bot.tasks` gives them: the open ones, the oldest first, and the history,
/// the latest first.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Tasks {
    pub open: Vec<Task>,
    pub history: Vec<Task>,
}

fn text_of(value: &Value) -> Option<String> {
    value
        .as_str()
        .map(str::trim)
        .filter(|text| !text.is_empty())
        .map(str::to_owned)
}

fn texts_of(value: &Value) -> Vec<String> {
    value
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(text_of)
        .collect()
}

impl TaskSession {
    fn of(value: &Value) -> TaskSession {
        let pull = &value["pull_request"];
        TaskSession {
            id: value["id"].as_str().unwrap_or_default().to_owned(),
            title: value["title"].as_str().unwrap_or_default().to_owned(),
            state: value["state"].as_str().unwrap_or("unknown").to_owned(),
            machine: text_of(&value["machine"]),
            // The subject names it by its key (`#12`), as a session's row does.
            pull: words::task_pull_said(pull),
            pull_url: text_of(&pull["url"]),
            pull_key: text_of(&pull["key"]),
            ticket: text_of(&value["ticket"]["key"]),
            ticket_url: text_of(&value["ticket"]["url"]),
            project: text_of(&value["project"]),
            model: text_of(&value["model"]),
            needs_you: value["needs_you"] == true,
        }
    }

    /// Whether it still runs: neither ended nor failed, nor lost from every list.
    pub fn running(&self) -> bool {
        !matches!(self.state.as_str(), "ended" | "failed" | "unknown")
    }
}

impl Task {
    pub fn of(value: &Value) -> Task {
        Task {
            id: value["id"].as_u64().unwrap_or_default(),
            title: value["title"].as_str().unwrap_or_default().to_owned(),
            state: value["state"].as_str().unwrap_or("to_do").to_owned(),
            sessions: value["sessions"]
                .as_array()
                .into_iter()
                .flatten()
                .map(TaskSession::of)
                .collect(),
            pulls: texts_of(&value["pulls"]),
            tickets: texts_of(&value["tickets"]),
            watches: value["watches"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|watch| {
                    Some(Watch {
                        id: text_of(&watch["id"])?,
                        named: text_of(&watch["named"]).unwrap_or_default(),
                    })
                })
                .collect(),
            proof: text_of(&value["proof"]),
            reason: text_of(&value["reason"]),
            stuck_days: value["stuck_days"].as_u64(),
            handoff: Handoff::of(&value["handoff"]),
        }
    }
}

impl Tasks {
    pub fn of(answer: &Value) -> Tasks {
        let list = |key: &str| -> Vec<Task> {
            answer[key]
                .as_array()
                .into_iter()
                .flatten()
                .map(Task::of)
                .collect()
        };
        Tasks {
            open: list("open"),
            history: list("history"),
        }
    }

    /// The task `id`, open or in the history.
    pub fn find(&self, id: u64) -> Option<&Task> {
        self.open
            .iter()
            .chain(&self.history)
            .find(|task| task.id == id)
    }
}

/// The line of a card that counts its sessions: `Sessions · 2 launched · 2 running`.
pub fn sessions_line(sessions: &[TaskSession]) -> String {
    words::task_sessions_line(sessions.iter().map(|session| session.state.as_str()))
}

/// What a session's line says after its title: its state, its machine, its pull request.
fn session_facts(session: &TaskSession) -> String {
    words::task_session_facts(
        &session.state,
        session.machine.as_deref(),
        session.pull.as_deref(),
    )
}

fn state_colour(state: &str, p: &Palette) -> gpui_kit::Hsla {
    match state {
        "waiting_for_you" => p.wait,
        "done" => p.ok,
        "dropped" => p.faint,
        "in_progress" => p.acc,
        _ => p.mute,
    }
}

pub fn list_id() -> ElementId {
    ElementId::Name("bot-tasks".into())
}
pub fn task_line_id(task: u64) -> ElementId {
    ElementId::Name(format!("bot-task-{task}").into())
}
pub fn task_state_id(task: u64) -> ElementId {
    ElementId::Name(format!("bot-task-{task}-state").into())
}
pub fn task_session_id(task: u64, session: &str) -> ElementId {
    ElementId::Name(format!("bot-task-{task}-session-{session}").into())
}
pub fn card_id(task: u64) -> ElementId {
    ElementId::Name(format!("task-card-{task}").into())
}
pub fn card_state_id(task: u64) -> ElementId {
    ElementId::Name(format!("task-card-{task}-state").into())
}
pub fn card_sessions_id(task: u64) -> ElementId {
    ElementId::Name(format!("task-card-{task}-sessions").into())
}
pub fn card_session_id(task: u64, session: &str) -> ElementId {
    ElementId::Name(format!("task-card-{task}-session-{session}").into())
}
/// A session's mark on a card, labelled with its state (`running`, `completed`, `needs you`, …).
pub fn card_session_mark_id(task: u64, session: &str) -> ElementId {
    ElementId::Name(format!("task-card-{task}-session-{session}-mark").into())
}
/// A session's pill on a card, shown while it ended, failed or waits for the user.
pub fn card_session_pill_id(task: u64, session: &str) -> ElementId {
    ElementId::Name(format!("task-card-{task}-session-{session}-pill").into())
}
/// A session's `{project} · {model}` on a card.
pub fn card_session_runs_id(task: u64, session: &str) -> ElementId {
    ElementId::Name(format!("task-card-{task}-session-{session}-runs").into())
}
/// A session's pull request on a card, a link, else its ticket.
pub fn card_session_link_id(task: u64, session: &str) -> ElementId {
    ElementId::Name(format!("task-card-{task}-session-{session}-link").into())
}
/// One of the card's own pull requests, a link when its page is known.
pub fn card_pull_id(task: u64, pull: &str) -> ElementId {
    ElementId::Name(format!("task-card-{task}-pull-{pull}-said").into())
}
/// One of the card's tickets: `Ticket #5`.
pub fn card_ticket_id(task: u64, ticket: &str) -> ElementId {
    ElementId::Name(format!("task-card-{task}-ticket-{ticket}-said").into())
}
/// One of the card's watches: `Watching ticket #5 of api: commented`.
pub fn card_watch_id(task: u64, watch: &str) -> ElementId {
    ElementId::Name(format!("task-card-{task}-watch-{watch}-said").into())
}
/// The row of a ticket (`ticket:<it>`), a pull request (`pull:<it>`) or a watch (`watch:<id>`)
/// on the card, which unfolds as it comes and folds away as it leaves.
pub fn card_held_id(task: u64, key: &str) -> ElementId {
    ElementId::Name(format!("task-card-{task}-held-{key}").into())
}
/// The card's title, which wraps on words at the card's width.
pub fn card_title_id(task: u64) -> ElementId {
    ElementId::Name(format!("task-card-{task}-title").into())
}
/// Who launched the card's sessions: `launched by Ada`.
pub fn card_launched_by_id(task: u64) -> ElementId {
    ElementId::Name(format!("task-card-{task}-launched-by").into())
}
/// The list's frame, which scrolls once it is [`LIST_MOST`] high.
pub fn list_scroll_id() -> ElementId {
    ElementId::Name("bot-tasks-scroll".into())
}
/// The highest the list of open tasks grows above the conversation: past it, it scrolls.
pub const LIST_MOST: f32 = 240.;

/// The fades of a line's or a card's words that change: what a test reads the cross-fade by.
pub fn task_title_fade_id(task: u64) -> ElementId {
    ElementId::Name(format!("bot-task-{task}-title-fade").into())
}
/// The quiet line under a task's that says how long it has not moved, and its fade.
pub fn task_stuck_id(task: u64) -> ElementId {
    ElementId::Name(format!("bot-task-{task}-stuck").into())
}
pub fn task_stuck_fade_id(task: u64) -> ElementId {
    ElementId::NamedChild(std::sync::Arc::new(task_stuck_id(task)), "fade".into())
}

/// How long a task has not moved, as its line says it.
pub fn stuck_said(days: u64) -> String {
    match days {
        1 => "stuck for 1 day".to_owned(),
        days => format!("stuck for {days} days"),
    }
}

pub fn task_state_fade_id(task: u64) -> ElementId {
    ElementId::NamedChild(std::sync::Arc::new(task_state_id(task)), "fade".into())
}
pub fn card_title_fade_id(task: u64) -> ElementId {
    ElementId::Name(format!("task-card-{task}-title-fade").into())
}
pub fn card_state_fade_id(task: u64) -> ElementId {
    ElementId::NamedChild(std::sync::Arc::new(card_state_id(task)), "fade".into())
}
/// The skeleton a card's state is until its task is read.
pub fn card_state_pending_id(task: u64) -> ElementId {
    ElementId::Name(format!("task-card-{task}-state-pending").into())
}
pub fn history_entry_id() -> ElementId {
    ElementId::Name("bot-menu-tasks".into())
}
pub fn history_row_id(task: u64) -> ElementId {
    ElementId::Name(format!("bot-history-{task}").into())
}

/// A session's line, a link to its page: its title, then its state, machine and pull request,
/// which cross-fade as they change.
fn session_link(
    id: ElementId,
    session: &TaskSession,
    shell: WeakEntity<Shell>,
    bot_machine: Option<String>,
    p: Palette,
) -> AnyElement {
    let title = SharedString::from(session.title.clone());
    let facts = SharedString::from(session_facts(session));
    let label = SharedString::from(format!("{} · {}", session.title, facts));
    let opens = session.id.clone();
    // Its machine as the bot's machine names it, else the bot's own: a session of another machine
    // than this one opens as its row there does.
    let machine = session.machine.clone().or(bot_machine);
    // Its whole title, wrapped on words: the row grows to hold it (#2044).
    let row = div()
        .id(id.clone())
        .flex()
        .items_start()
        .gap(space::SM)
        .min_w_0()
        .px(space::SM)
        .py(space::XS)
        .rounded(px(6.))
        .cursor_pointer()
        .text_size(px(12.5))
        .aria_label(label)
        .child(
            div()
                .id(ElementId::NamedChild(
                    std::sync::Arc::new(id.clone()),
                    "title".into(),
                ))
                .flex_1()
                .min_w_0()
                .child(title)
                .test_support(),
        )
        .child(changing(
            ElementId::NamedChild(std::sync::Arc::new(id), "facts".into()),
            facts,
            move |facts| {
                div()
                    .flex_none()
                    .text_color(p.faint)
                    .child(facts)
                    .into_any_element()
            },
        ))
        .presses(move |_, window, cx| {
            shell
                .update(cx, |shell, cx| {
                    shell.show_session_on(&opens, machine.as_deref(), window, cx)
                })
                .ok();
        });
    hoverable(row, move |d, t| {
        d.bg(p.hover.opacity(t)).text_color(mix(p.mute, p.text, t))
    })
    .into_any_element()
}

/// A session's state on a card, in the window's state vocabulary: its mark and its pill.
pub fn session_state(session: &TaskSession) -> AgentState {
    match session.state.as_str() {
        _ if session.needs_you && session.running() => AgentState::NeedsYou,
        "starting" | "working" => AgentState::Running,
        "ended" => AgentState::Completed,
        "failed" => AgentState::Failed,
        "unknown" => AgentState::Stopped,
        _ => AgentState::Idle,
    }
}

/// Whether a card says the state with a pill (ended, failed, waiting for the user); the others
/// are said in words, the mark beside them.
pub fn pilled(state: AgentState) -> bool {
    matches!(
        state,
        AgentState::Completed | AgentState::Failed | AgentState::NeedsYou
    )
}

/// The page one of the card's own pull requests opens: the one it names when it is a link, else
/// the page of the attached session's pull request of that key (`#12`).
pub fn task_pull_url(task: &Task, pull: &str) -> Option<String> {
    let pull = pull.trim();
    if pull.starts_with("https://") || pull.starts_with("http://") {
        return Some(pull.to_owned());
    }
    task.sessions
        .iter()
        .find(|session| session.pull_key.as_deref() == Some(pull))
        .and_then(|session| session.pull_url.clone())
}

/// A session's state on a card, and its mark and its pill, which read it.
type Marks = (Entity<Status>, Entity<StateIcon>, Entity<Pill>);

/// What a card keeps from one frame to the next: its sessions as they come, and the mark and the
/// pill of each, which move as its state changes.
pub struct CardParts {
    sessions: Listing<TaskSession>,
    marks: HashMap<String, Marks>,
    /// Its tickets, pull requests and watches as they come and go.
    held: Listing<Held>,
}

/// What a task holds, a row each on its card.
#[derive(Clone, Debug, PartialEq)]
enum Held {
    Ticket(String),
    Pull(String),
    Watch(Watch),
}

impl Default for CardParts {
    fn default() -> Self {
        Self {
            sessions: Listing::default().at_rest(),
            marks: HashMap::new(),
            held: Listing::default().at_rest(),
        }
    }
}

impl CardParts {
    fn marks(&mut self, session: &TaskSession, cx: &mut App) -> (Entity<StateIcon>, Entity<Pill>) {
        let state = session_state(session);
        let (status, icon, pill) = self.marks.entry(session.id.clone()).or_insert_with(|| {
            let status = cx.new(|_| Status::new(state));
            let (icon, pill) = crate::state::views(&status, cx);
            (status, icon, pill)
        });
        if status.read(cx).state() != state {
            status.update(cx, |status, cx| status.set(state, cx));
        }
        (icon.clone(), pill.clone())
    }
}

/// A link that opens its page with the system's default handler; words alone without one. Its
/// ink and its underline fade on hover.
fn link(
    id: ElementId,
    said: SharedString,
    url: Option<String>,
    shell: WeakEntity<Shell>,
    p: Palette,
) -> AnyElement {
    let Some(url) = url else {
        return div()
            .id(id)
            .flex_none()
            .whitespace_nowrap()
            .reads(said.clone())
            .child(said)
            .test_support()
            .into_any_element();
    };
    let element = div()
        .id(id)
        .flex_none()
        .whitespace_nowrap()
        .cursor_pointer()
        .border_b_1()
        .aria_label(said.clone())
        .child(said)
        .presses(move |_, _, cx| {
            cx.stop_propagation();
            if let Some(shell) = shell.upgrade() {
                shell.read(cx).open_link(&url);
            }
        });
    hoverable(element, move |d, t| {
        d.text_color(mix(p.mute, p.text, t))
            .border_color(mix(p.line2, p.text, t))
    })
    .into_any_element()
}

/// A session's row on a task's card, a link to its page (`docs/bots.md`, "Its tasks"): its mark,
/// its title, `{project} · {model}`, then on the right its pull request as a link (else its
/// ticket) and its pill when it ended, failed or waits for the user, else its state in words.
fn card_session_row(
    task: u64,
    session: &TaskSession,
    marks: (Entity<StateIcon>, Entity<Pill>),
    shell: WeakEntity<Shell>,
    bot_machine: Option<String>,
    p: Palette,
) -> AnyElement {
    let id = card_session_id(task, &session.id);
    let child = |part: &str| ElementId::NamedChild(std::sync::Arc::new(id.clone()), part.into());
    let state = session_state(session);
    let (icon, pill) = marks;
    let label = SharedString::from(format!("{} · {}", session.title, session_facts(session)));
    let mut runs: Vec<String> = [&session.project, &session.model]
        .into_iter()
        .flatten()
        .cloned()
        .collect();
    // The machine it runs on, as its line in the list says it.
    if let Some(machine) = &session.machine {
        runs.push(format!("on {machine}"));
    }
    let runs = SharedString::from(runs.join(" · "));
    let (said, url) = match (&session.pull_key, &session.ticket) {
        (Some(key), _) => (Some(key.clone()), session.pull_url.clone()),
        (None, Some(ticket)) => (Some(ticket.clone()), session.ticket_url.clone()),
        (None, None) => (None, None),
    };
    let words = SharedString::from(words::task_session_said(&session.state));
    let opens = session.id.clone();
    let machine = session.machine.clone().or(bot_machine);
    let opener = shell.clone();
    let pill_id = card_session_pill_id(task, &session.id);
    let pill_label = SharedString::from(state.label().to_lowercase());
    let runs_id = card_session_runs_id(task, &session.id);
    let link_id = card_session_link_id(task, &session.id);
    let row = div()
        .id(id.clone())
        .flex()
        .items_center()
        .gap(space::SM)
        .min_w_0()
        .px(space::SM)
        .py(space::SM)
        .border_t_1()
        .border_color(p.line)
        .cursor_pointer()
        .text_size(px(13.))
        .aria_label(label)
        .child(
            div()
                .id(card_session_mark_id(task, &session.id))
                .flex_none()
                .aria_label(pill_label.clone())
                .child(icon)
                .test_support(),
        )
        // The title gives way, cut with an ellipsis; what it runs on keeps its room right after
        // it, as in the prototype (#2044). The title does not grow: the room left is the gap
        // before the right part.
        .child(
            div()
                .flex_initial()
                .min_w_0()
                .overflow_hidden()
                .whitespace_nowrap()
                .text_ellipsis()
                .text_color(p.text)
                .font_weight(gpui_kit::FontWeight::MEDIUM)
                .child(SharedString::from(session.title.clone())),
        )
        .child(
            div()
                .flex_none()
                .child(changing(child("runs-fade"), runs, move |runs| {
                    div()
                        .id(runs_id)
                        .flex_none()
                        .whitespace_nowrap()
                        .mono(12.)
                        .text_color(p.faint)
                        .aria_label(runs.clone())
                        .child(runs)
                        .test_support()
                        .into_any_element()
                })),
        )
        .child(div().flex_1())
        .child(
            div()
                .flex_none()
                .flex()
                .items_center()
                .gap(space::SM)
                .mono(11.5)
                .text_color(p.faint)
                .child(changing(
                    child("link-fade"),
                    SharedString::from(said.clone().unwrap_or_default()),
                    move |text| match said {
                        Some(_) => link(link_id, text, url, shell, p),
                        None => div().into_any_element(),
                    },
                ))
                // The pill, else the state in words: the one fades in as the other leaves.
                .child(changing(
                    child("state-fade"),
                    SharedString::from(match pilled(state) {
                        true => state.label().to_owned(),
                        false => words.to_string(),
                    }),
                    move |said| match pilled(state) {
                        true => div()
                            .id(pill_id)
                            .aria_label(pill_label)
                            .child(pill)
                            .test_support()
                            .into_any_element(),
                        false => div()
                            .flex_none()
                            .whitespace_nowrap()
                            .child(said)
                            .into_any_element(),
                    },
                )),
        )
        .presses(move |_, window, cx| {
            opener
                .update(cx, |shell, cx| {
                    shell.show_session_on(&opens, machine.as_deref(), window, cx)
                })
                .ok();
        });
    hoverable(row, move |d, t| d.bg(p.hover.opacity(t))).into_any_element()
}

/// The light list of a bot's open tasks, at the top of its page: one line each, its title and its
/// state, its sessions folded under it; nothing at all when there is none.
pub struct TaskList {
    shell: WeakEntity<Shell>,
    tasks: Tasks,
    listing: Listing<Task>,
    /// The tasks whose sessions are unfolded.
    unfolded: HashSet<u64>,
    /// The sessions under each task, as they come and go.
    sessions: std::collections::HashMap<u64, Listing<TaskSession>>,
    /// The machine the bot runs on, `None` for this one: its sessions' links open there.
    machine: Option<String>,
    /// What each task's quiet line last said of how long it has not moved: kept while the line
    /// folds away once it moved.
    stuck: std::collections::HashMap<u64, SharedString>,
}

impl TaskList {
    pub fn new(shell: WeakEntity<Shell>) -> Self {
        Self {
            shell,
            tasks: Tasks::default(),
            listing: Listing::default(),
            unfolded: HashSet::new(),
            sessions: std::collections::HashMap::new(),
            machine: None,
            stuck: std::collections::HashMap::new(),
        }
    }

    /// The machine the bot runs on, `None` for this one.
    pub fn set_machine(&mut self, machine: Option<String>) {
        self.machine = machine;
    }

    pub fn tasks(&self) -> &Tasks {
        &self.tasks
    }

    pub fn set(&mut self, tasks: Tasks, cx: &mut Context<Self>) {
        if self.tasks != tasks {
            self.tasks = tasks;
            cx.notify();
        }
    }

    pub fn is_unfolded(&self, task: u64) -> bool {
        self.unfolded.contains(&task)
    }

    pub fn toggle(&mut self, task: u64, cx: &mut Context<Self>) {
        if !self.unfolded.remove(&task) {
            self.unfolded.insert(task);
        }
        cx.notify();
    }
}

impl Render for TaskList {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = palette(cx);
        let now = cx.background_executor().now();
        let reduce = cx.reduce_motion();
        let open = self.tasks.open.clone();
        self.listing.sync(
            open.iter().map(|task| (task.id.to_string(), task.clone())),
            now,
            reduce,
        );
        self.sessions
            .retain(|id, _| open.iter().any(|task| task.id == *id));
        self.stuck
            .retain(|id, _| open.iter().any(|task| task.id == *id));
        let shell = self.shell.clone();
        let machine = self.machine.clone();
        let rows: Vec<(Task, gpui_design_system::listing::Placement)> = self
            .listing
            .rows()
            .map(|row| (row.value.clone(), row.placement))
            .collect();
        let mut items: Vec<AnyElement> = Vec::new();
        for (task, placement) in rows {
            let id = task.id;
            let unfolded = self.unfolded.contains(&id);
            let turn = turning(task_line_id(id), unfolded, window, cx);
            let listing = self.sessions.entry(id).or_default();
            listing.sync(
                task.sessions
                    .iter()
                    .map(|session| (session.id.clone(), session.clone())),
                now,
                reduce,
            );
            let sessions: Vec<AnyElement> = listing
                .rows()
                .map(|row| {
                    Item::new(
                        ElementId::Name(format!("bot-task-{id}-item-{}", row.key).into()),
                        row.placement,
                        session_link(
                            task_session_id(id, row.key),
                            row.value,
                            shell.clone(),
                            machine.clone(),
                            p,
                        ),
                    )
                    .into_any_element()
                })
                .collect();
            let state = SharedString::from(words::task_state_said(&task.state));
            let title = SharedString::from(task.title.clone());
            let colour = state_colour(&task.state, &p);
            let toggles = cx.entity().downgrade();
            let foldable = !task.sessions.is_empty();
            let line = div()
                .id(task_line_id(id))
                .aria_expanded(unfolded)
                .aria_label(SharedString::from(format!("{} · {}", task.title, state)))
                .flex()
                .items_center()
                .gap(space::SM)
                .min_w_0()
                .px(space::SM)
                .py(space::XS)
                .rounded(px(7.))
                .when(foldable, |d| d.cursor_pointer())
                .text_size(px(13.))
                .child(
                    icon(Icon::Chevron)
                        .size(px(11.))
                        .text_color(p.faint)
                        .opacity(if foldable { 1.0 } else { 0.0 })
                        .with_transformation(Transformation::rotate(radians(
                            -std::f32::consts::FRAC_PI_2 * (1.0 - turn),
                        ))),
                )
                .child(div().flex_1().min_w_0().child(changing(
                    task_title_fade_id(id),
                    title,
                    |title| {
                        div()
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .text_ellipsis()
                            .child(title)
                            .into_any_element()
                    },
                )))
                .child(changing(task_state_fade_id(id), state, move |state| {
                    div()
                        .id(task_state_id(id))
                        .flex_none()
                        .text_size(px(12.))
                        .text_color(colour)
                        .aria_label(state.clone())
                        .child(state)
                        .test_support()
                        .into_any_element()
                }))
                .presses(move |_, _, cx| {
                    if foldable {
                        toggles.update(cx, |list, cx| list.toggle(id, cx)).ok();
                    }
                });
            let line = hoverable(line, move |d, t| {
                d.bg(p.hover.opacity(t)).text_color(mix(p.mute, p.text, t))
            });
            if let Some(days) = task.stuck_days {
                self.stuck.insert(id, stuck_said(days).into());
            }
            let stuck = self.stuck.get(&id).cloned().unwrap_or_default();
            let stuck = presence(
                ElementId::Name(format!("bot-task-{id}-stuck-shown").into()),
                task.stuck_days.is_some(),
                div().pl(space::XL).pb(space::XS).child(changing(
                    task_stuck_fade_id(id),
                    stuck,
                    move |stuck| {
                        div()
                            .id(task_stuck_id(id))
                            .text_size(px(12.))
                            .text_color(p.faint)
                            .reads(stuck.clone())
                            .child(stuck)
                            .test_support()
                            .into_any_element()
                    },
                )),
            );
            let content = div()
                .flex()
                .flex_col()
                .child(line)
                .child(stuck)
                .child(presence(
                    ElementId::Name(format!("bot-task-{id}-sessions").into()),
                    unfolded && foldable,
                    div().pl(space::XL).flex().flex_col().children(sessions),
                ));
            items.push(
                Item::new(
                    ElementId::Name(format!("bot-task-{id}-item").into()),
                    placement,
                    content,
                )
                .into_any_element(),
            );
        }
        // The list comes with its first task and leaves with its last: no frame, no empty state.
        // Past its height the list scrolls in its own frame, never over the conversation.
        presence(
            "bot-tasks-shown",
            !open.is_empty(),
            div()
                .id(list_id())
                .w_full()
                .max_w(px(780.))
                .mx_auto()
                .px(space::XXL)
                .pt(space::SM)
                .child(
                    div()
                        .id(list_scroll_id())
                        .max_h(px(LIST_MOST))
                        .overflow_y_scroll()
                        .flex()
                        .flex_col()
                        .children(items)
                        .test_support(),
                )
                .test_support(),
        )
    }
}

/// The width kept for a card's state on the right of its title: its longest words
/// (`Waiting for you`) fit, and its title wraps on words in the rest of the card's width.
const CARD_STATE_W: f32 = 112.;

/// A task's card in the bot's conversation, drawn from the task as it is now: its title, which
/// wraps on words, its state, `Sessions · 2 launched · 2 running` and who launched them, its
/// sessions (each a link to its page, with its mark, its project and model, its pull request as a
/// link or its ticket, its pill), its pull request as a link, its proof or its reason, and the
/// handoff of the last session its bot stopped, its text only with Show its work (`work`). Each
/// line that changes cross-fades; a session attached unfolds into it.
#[allow(clippy::too_many_arguments)]
pub fn card(
    task: Option<&Task>,
    title: &str,
    parts: &mut CardParts,
    shell: WeakEntity<Shell>,
    machine: Option<String>,
    bot: Option<String>,
    work: bool,
    id: u64,
    cx: &mut App,
) -> AnyElement {
    let p = palette(cx);
    let now = cx.background_executor().now();
    let reduce = cx.reduce_motion();
    // Until its page read the task, its state and its count are not known: skeletons say so.
    let pending = task.is_none();
    let task = task.cloned().unwrap_or(Task {
        id,
        title: title.to_owned(),
        state: "to_do".into(),
        sessions: Vec::new(),
        pulls: Vec::new(),
        tickets: Vec::new(),
        watches: Vec::new(),
        proof: None,
        reason: None,
        stuck_days: None,
        handoff: None,
    });
    parts.sessions.sync(
        task.sessions
            .iter()
            .map(|session| (session.id.clone(), session.clone())),
        now,
        reduce,
    );
    let state = SharedString::from(words::task_state_said(&task.state));
    let colour = state_colour(&task.state, &p);
    let counted = SharedString::from(sessions_line(&task.sessions));
    let rows: Vec<(String, TaskSession, gpui_design_system::listing::Placement)> = parts
        .sessions
        .rows()
        .map(|row| (row.key.to_owned(), row.value.clone(), row.placement))
        .collect();
    let lines: Vec<AnyElement> = rows
        .into_iter()
        .map(|(key, session, placement)| {
            let marks = parts.marks(&session, cx);
            Item::new(
                ElementId::Name(format!("task-card-{id}-item-{key}").into()),
                placement,
                card_session_row(id, &session, marks, shell.clone(), machine.clone(), p),
            )
            .into_any_element()
        })
        .collect();
    parts
        .marks
        .retain(|session, _| task.sessions.iter().any(|each| each.id == *session));
    let fact = |key: &'static str, label: &'static str, value: Option<String>| {
        presence_of(
            ElementId::Name(format!("task-card-{id}-{key}").into()),
            value.map(|value| SharedString::from(format!("{label} {value}"))),
            move |said| {
                div()
                    .id(ElementId::Name(format!("task-card-{id}-{key}-said").into()))
                    .pt(space::XS)
                    .text_size(px(12.5))
                    .text_color(p.mute)
                    .reads(said.clone())
                    .child(said)
                    .test_support()
                    .into_any_element()
            },
        )
    };
    // Its tickets, pull requests and watches, a row each, which unfolds as it comes and folds
    // away as it leaves.
    let held = task
        .tickets
        .iter()
        .map(|ticket| (format!("ticket:{ticket}"), Held::Ticket(ticket.clone())))
        .chain(
            task.pulls
                .iter()
                .map(|pull| (format!("pull:{pull}"), Held::Pull(pull.clone()))),
        )
        .chain(
            task.watches
                .iter()
                .map(|watch| (format!("watch:{}", watch.id), Held::Watch(watch.clone()))),
        );
    parts.held.sync(held, now, reduce);
    let held: Vec<AnyElement> = parts
        .held
        .rows()
        .map(|row| {
            let shown = held_row(id, &task, row.value, shell.clone(), p);
            Item::new(card_held_id(id, row.key), row.placement, shown).into_any_element()
        })
        .collect();
    let launched_by = bot.map(|bot| SharedString::from(words::task_launched_by(&bot)));
    // The handoff's line, and its text under it only with Show its work: each unfolds and fades
    // in, cross-fades as it changes, and folds away.
    let handoff_said = presence_of(
        ElementId::Name(format!("task-card-{id}-handoff").into()),
        task.handoff
            .as_ref()
            .and_then(Handoff::said)
            .map(SharedString::from),
        move |said| {
            changing(
                ElementId::Name(format!("task-card-{id}-handoff-fade").into()),
                said,
                move |said| {
                    div()
                        .id(card_handoff_id(id))
                        .pt(space::XS)
                        .text_size(px(12.5))
                        .text_color(p.mute)
                        .reads(said.clone())
                        .child(said)
                        .test_support()
                        .into_any_element()
                },
            )
            .into_any_element()
        },
    );
    let handoff_text = presence_of(
        ElementId::Name(format!("task-card-{id}-handoff-text").into()),
        task.handoff
            .as_ref()
            .filter(|_| work)
            .and_then(|handoff| handoff.text.clone())
            .map(SharedString::from),
        move |text| {
            div()
                .id(card_handoff_text_id(id))
                .mt(space::XS)
                .pl(space::SM)
                .border_l_2()
                .border_color(p.line)
                .text_size(px(12.5))
                .text_color(p.mute)
                .reads(text.clone())
                .child(text)
                .test_support()
                .into_any_element()
        },
    );
    div()
        .id(card_id(id))
        .w_full()
        .flex()
        .flex_col()
        .px(space::LG)
        .py(space::MD)
        .rounded(px(10.))
        .border_1()
        .border_color(p.line)
        .bg(p.card)
        .role(Role::Group)
        .aria_label(SharedString::from(format!("Task {}", task.title)))
        .child(
            div()
                .flex()
                .items_start()
                .gap(space::SM)
                .child(
                    div()
                        .id(card_title_id(id))
                        .flex_1()
                        .min_w_0()
                        .text_size(px(13.5))
                        .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                        .child(changing(
                            card_title_fade_id(id),
                            SharedString::from(task.title.clone()),
                            |title| div().child(title).into_any_element(),
                        ))
                        .test_support(),
                )
                // The kit's `awaiting` takes all the width it is given: its own column keeps the
                // title's room (#2044).
                .child(
                    div().flex_none().w(px(CARD_STATE_W)).child(awaiting(
                        ElementId::Name(format!("task-card-{id}-state-awaiting").into()),
                        pending,
                        div().flex().justify_end().child(
                            Skeleton::new(card_state_pending_id(id))
                                .w(px(64.))
                                .h(px(12.)),
                        ),
                        changing(card_state_fade_id(id), state, move |state| {
                            div()
                                .flex()
                                .justify_end()
                                .child(
                                    div()
                                        .id(card_state_id(id))
                                        .flex_none()
                                        .whitespace_nowrap()
                                        .text_size(px(12.))
                                        .text_color(colour)
                                        .reads(state.clone())
                                        .child(state)
                                        .test_support(),
                                )
                                .into_any_element()
                        }),
                    )),
                ),
        )
        .child(
            div()
                .pt(space::SM)
                .pb(space::SM)
                .flex()
                .items_center()
                .gap(space::SM)
                .child(
                    div().flex_1().min_w_0().child(awaiting(
                        ElementId::Name(format!("task-card-{id}-sessions-awaiting").into()),
                        pending,
                        Skeleton::new(ElementId::Name(
                            format!("task-card-{id}-sessions-pending").into(),
                        ))
                        .w(px(180.))
                        .h(px(12.)),
                        changing(
                            ElementId::NamedChild(
                                std::sync::Arc::new(card_sessions_id(id)),
                                "fade".into(),
                            ),
                            counted,
                            move |counted| {
                                div()
                                    .id(card_sessions_id(id))
                                    .text_size(px(12.))
                                    .text_color(p.faint)
                                    .reads(counted.clone())
                                    .child(counted)
                                    .test_support()
                                    .into_any_element()
                            },
                        ),
                    )),
                )
                .children(launched_by.map(|said| {
                    div()
                        .id(card_launched_by_id(id))
                        .flex_none()
                        .whitespace_nowrap()
                        .mono(11.5)
                        .text_color(p.faint)
                        .reads(said.clone())
                        .child(said)
                        .test_support()
                })),
        )
        .child(div().flex().flex_col().children(lines))
        .child(div().flex().flex_col().children(held))
        .child(fact("proof", "Done:", task.proof.clone()))
        .child(fact("reason", "Dropped:", task.reason.clone()))
        .child(handoff_said)
        .child(handoff_text)
        .test_support()
        .into_any_element()
}

/// A ticket, a pull request or a watch of the task, its row on the card: a ticket and a pull
/// request are links when their page is known.
fn held_row(id: u64, task: &Task, held: &Held, shell: WeakEntity<Shell>, p: Palette) -> AnyElement {
    let row = || {
        div()
            .pt(space::XS)
            .flex()
            .items_center()
            .gap(space::XS)
            .text_size(px(12.5))
            .text_color(p.mute)
    };
    let page = |link: &str| {
        let link = link.trim();
        (link.starts_with("https://") || link.starts_with("http://")).then(|| link.to_owned())
    };
    match held {
        Held::Pull(pull) => row()
            .child(words::TASK_PULL)
            .child(link(
                card_pull_id(id, pull),
                SharedString::from(pull.clone()),
                task_pull_url(task, pull),
                shell,
                p,
            ))
            .into_any_element(),
        Held::Ticket(ticket) => row()
            .id(card_ticket_id(id, ticket))
            .role(Role::Group)
            .aria_label(SharedString::from(format!(
                "{} {ticket}",
                words::TASK_TICKET
            )))
            .child(words::TASK_TICKET)
            .child(link(
                ElementId::Name(format!("task-card-{id}-ticket-{ticket}-link").into()),
                SharedString::from(ticket.clone()),
                page(ticket),
                shell,
                p,
            ))
            .test_support()
            .into_any_element(),
        Held::Watch(watch) => {
            let said = SharedString::from(format!("{} {}", words::TASK_WATCH, watch.named));
            row()
                .id(card_watch_id(id, &watch.id))
                .min_w_0()
                .reads(said.clone())
                .child(div().min_w_0().child(said))
                .test_support()
                .into_any_element()
        }
    }
}

pub fn card_handoff_id(task: u64) -> ElementId {
    ElementId::Name(format!("task-card-{task}-handoff-said").into())
}

pub fn card_handoff_text_id(task: u64) -> ElementId {
    ElementId::Name(format!("task-card-{task}-handoff-text-said").into())
}

/// The task history of a bot, from its page's "⋯": the tasks done, each with its proof, and those
/// dropped, each with its reason, the latest first, in the kit's modal. Read only.
pub struct TaskHistory {
    /// The bot's name and its history, while it is open; what it showed last stays while it
    /// fades out.
    shown: Option<(String, Vec<Task>)>,
    open: bool,
    rows: Listing<Task>,
}

impl TaskHistory {
    pub fn new() -> Self {
        Self {
            shown: None,
            open: false,
            rows: Listing::default().at_rest(),
        }
    }

    pub fn show(&mut self, name: &str, history: Vec<Task>, cx: &mut Context<Self>) {
        self.shown = Some((name.to_owned(), history));
        self.open = true;
        cx.notify();
    }

    pub fn close(&mut self, cx: &mut Context<Self>) {
        self.open = false;
        cx.notify();
    }

    pub fn is_open(&self) -> bool {
        self.open
    }
}

impl Default for TaskHistory {
    fn default() -> Self {
        Self::new()
    }
}

impl Render for TaskHistory {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = palette(cx);
        let (name, history) = self.shown.clone().unwrap_or_default();
        let now = cx.background_executor().now();
        self.rows.sync(
            history
                .iter()
                .map(|task| (task.id.to_string(), task.clone())),
            now,
            cx.reduce_motion(),
        );
        let closes = cx.entity().downgrade();
        let modal =
            crate::dialogs::modal("bot-task-history", format!("{name}'s tasks"), self.open, cx)
                .sentence(match history.is_empty() {
                    true => {
                        "No task is done or dropped yet: the bot's open tasks are at the top of \
                    its conversation."
                    }
                    false => {
                        "The tasks the bot finished, each with what proves it, and those it \
                    dropped, each with why. Read only."
                    }
                })
                .large()
                .takes_focus()
                .on_close(move |_, cx| {
                    closes.update(cx, |this, cx| this.close(cx)).ok();
                });
        let rows: Vec<AnyElement> = self
            .rows
            .rows()
            .map(|row| {
                let task = row.value;
                let why = match task.state.as_str() {
                    "done" => format!("Done: {}", task.proof.clone().unwrap_or_default()),
                    _ => format!("Dropped: {}", task.reason.clone().unwrap_or_default()),
                };
                let label = SharedString::from(format!("{} · {why}", task.title));
                Item::new(
                    ElementId::Name(format!("bot-history-item-{}", row.key).into()),
                    row.placement,
                    div()
                        .id(history_row_id(task.id))
                        .flex()
                        .flex_col()
                        .py(space::SM)
                        .border_b_1()
                        .border_color(p.line)
                        .reads(label)
                        .child(
                            div()
                                .text_size(px(13.))
                                .text_color(p.text)
                                .child(SharedString::from(task.title.clone())),
                        )
                        .child(
                            div()
                                .text_size(px(12.5))
                                .text_color(p.mute)
                                .child(SharedString::from(why)),
                        )
                        .test_support(),
                )
                .into_any_element()
            })
            .collect();
        modal.child(
            div()
                .id("bot-task-history-rows")
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .flex()
                .flex_col()
                .children(rows)
                .test_support(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn session(state: &str, needs_you: bool) -> TaskSession {
        TaskSession::of(
            &serde_json::json!({"id": "s1", "title": "Login", "state": state,
            "needs_you": needs_you, "project": "app", "model": "Sonnet 5.5"}),
        )
    }

    #[test]
    fn each_state_has_its_mark_and_its_pill() {
        let said = |state: &str, needs_you: bool| {
            let state = session_state(&session(state, needs_you));
            (state.mark(), pilled(state).then(|| state.label()))
        };
        use crate::state::Mark;
        assert_eq!(said("working", false), (Mark::Spinner, None));
        assert_eq!(said("starting", false), (Mark::Spinner, None));
        assert_eq!(said("ended", false), (Mark::Check, Some("COMPLETED")));
        assert_eq!(said("idle", true), (Mark::Pulse, Some("NEEDS YOU")));
        assert_eq!(said("working", true), (Mark::Pulse, Some("NEEDS YOU")));
        assert_eq!(said("failed", false), (Mark::Cross, Some("FAILED")));
        assert_eq!(said("idle", false), (Mark::Hollow, None));
        // An ended session no longer waits for anyone.
        assert_eq!(said("ended", true), (Mark::Check, Some("COMPLETED")));
    }

    #[test]
    fn the_card_s_pull_request_opens_its_link_or_its_session_s() {
        let task = Task::of(
            &serde_json::json!({"id": 1, "title": "Fix", "pulls": ["#12"],
            "sessions": [{"id": "s1", "title": "Login", "state": "idle", "pull_request":
                {"key": "#12", "state": "open", "url": "https://forge.example/pull/12"}}]}),
        );
        assert_eq!(task.pulls, ["#12"]);
        assert_eq!(
            task_pull_url(&task, "#12").as_deref(),
            Some("https://forge.example/pull/12")
        );
        assert_eq!(
            task_pull_url(&task, "https://forge.example/pull/7").as_deref(),
            Some("https://forge.example/pull/7")
        );
        assert_eq!(task_pull_url(&task, "#3"), None);
    }

    #[test]
    fn a_task_reads_its_tickets_pull_requests_and_watches() {
        let task = Task::of(&serde_json::json!({"id": 1, "title": "Admin dashboards",
            "tickets": ["ABC-12", "ABC-13"], "pulls": ["#7"],
            "watches": [{"id": "sub-1", "source": "tickets", "named": "ticket ABC-12"}]}));
        assert_eq!(task.tickets, ["ABC-12", "ABC-13"]);
        assert_eq!(task.pulls, ["#7"]);
        assert_eq!(
            task.watches,
            [Watch {
                id: "sub-1".into(),
                named: "ticket ABC-12".into()
            }]
        );
    }
}
