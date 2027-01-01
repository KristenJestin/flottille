//! A bot's tasks in the window (`docs/bots.md`, "Its tasks", "Its rail"): its open tasks in the
//! Tasks section of its page's rail, each with its sessions folded under it; and the task's card in
//! the conversation, drawn from the task as it is now, so that it updates in place, the history of
//! its tasks. The user reads them and never manages one.

use std::collections::{HashMap, HashSet};
use std::fmt::Display;

use flottille_protocol::refs::Ref;
use flottille_protocol::words;
use gpui_design_system::color::mix;
use gpui_design_system::motion::PANEL;
use gpui_design_system::{
    Group, Icon, Item, Listing, Palette, Skeleton, Type as _, awaiting, changing, growing,
    hoverable, icon, palette, presence, presence_of, space, tipped, turning,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, ElementId, Entity, InteractiveElement, IntoElement,
    ParentElement, Render, Role, SharedString, StatefulInteractiveElement as _, Styled,
    TestSupportExt as _, Transformation, WeakEntity, Window, div, px, radians,
};
use serde_json::Value;

use crate::a11y::Told as _;
use crate::design::{Scale as _, radius, step};
use crate::model::{Blocked, ago};
use crate::sentences::say;
use crate::shell::Shell;
use crate::state::{AgentState, Pill, StateIcon, Status};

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
    /// Its bot, whose machine serves the file of its proof.
    pub bot: String,
    pub title: String,
    /// `to_do`, `in_progress`, `waiting_for_you`, `done` or `dropped`.
    pub state: String,
    pub sessions: Vec<TaskSession>,
    /// Its tickets, then its pull requests, ready to be shown (#2126, #2622).
    pub refs: Vec<Ref>,
    /// The bot's watches that belong to it.
    pub watches: Vec<Watch>,
    pub proof: Option<String>,
    /// The file kept of a proof that is no link (#2224): the number of the event that keeps it,
    /// and its name. A daemon of before says none.
    pub proof_file: Option<(u64, String)>,
    pub reason: Option<String>,
    /// The days it had not moved when its bot was last woken for it, while it still has not.
    pub stuck_days: Option<u64>,
    /// Whom it waits for, other than the user (#2614); a daemon of before says none.
    pub waits_for: Option<Blocked>,
    /// What it is doing, when its machine knows it for sure (#2678).
    pub doing: Option<Doing>,
    /// What the last session its bot stopped left it (#2077).
    pub handoff: Option<Handoff>,
    /// When it last changed, in milliseconds.
    pub updated_at: u64,
}

/// What a task is doing, as its machine says it in a sentence (`docs/protocol.md`, "What the daemon
/// says in a sentence").
#[derive(Clone, Debug, PartialEq)]
pub struct Doing {
    pub code: String,
    pub says: String,
}

impl Doing {
    fn of(value: &Value) -> Option<Doing> {
        Some(Doing {
            code: text_of(&value["code"])?,
            says: text_of(&value["says"])?,
        })
    }
}

/// A watch of a task: a subscription of its bot's that belongs to it, and what it follows.
#[derive(Clone, Debug, PartialEq)]
pub struct Watch {
    pub id: String,
    pub named: String,
    /// What it follows, a pull request or a ticket of a project (`pull`, `#12`), which a click
    /// on it opens; none for a watch of something else.
    pub project: Option<String>,
    pub kind: Option<String>,
    pub key: Option<String>,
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

impl TaskSession {
    pub(crate) fn of(value: &Value) -> TaskSession {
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
            bot: text_of(&value["bot"]).unwrap_or_default(),
            id: value["id"].as_u64().unwrap_or_default(),
            title: value["title"].as_str().unwrap_or_default().to_owned(),
            state: value["state"].as_str().unwrap_or("to_do").to_owned(),
            sessions: value["sessions"]
                .as_array()
                .into_iter()
                .flatten()
                .map(TaskSession::of)
                .collect(),
            refs: Ref::of_task(value),
            watches: value["watches"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|watch| {
                    Some(Watch {
                        id: text_of(&watch["id"])?,
                        named: text_of(&watch["named"]).unwrap_or_default(),
                        project: text_of(&watch["project"]),
                        kind: text_of(&watch["kind"]),
                        key: text_of(&watch["key"]),
                    })
                })
                .collect(),
            proof: text_of(&value["proof"]),
            proof_file: value["proof_file"]["shown"]
                .as_u64()
                .zip(text_of(&value["proof_file"]["name"])),
            reason: text_of(&value["reason"]),
            stuck_days: value["stuck_days"].as_u64(),
            waits_for: Blocked::of(&value["waits_for"]),
            doing: Doing::of(&value["doing"]),
            handoff: Handoff::of(&value["handoff"]),
            updated_at: value["updated_at"].as_u64().unwrap_or_default(),
        }
    }

    /// Its group in the rail, of [`GROUPS`].
    pub fn group(&self) -> usize {
        words::task_rail_group(&self.state, self.waits_for.is_some())
    }

    /// How long it has not moved, in the groups that do not say why (`Stuck 3 days`).
    fn stuck_said(&self) -> Option<String> {
        self.stuck_days
            .filter(|_| self.group() > WAITS)
            .map(|days| words::task_rail_state(&self.state, Some(days)))
    }

    /// The sentence of what it is doing, said under its title as it is given; not that it waits for
    /// the user among those that do, which its group says.
    fn doing_said(&self) -> Option<&str> {
        let doing = self.doing.as_ref()?;
        (doing.code != "you" || self.group() > 0).then_some(doing.says.as_str())
    }

    /// Its title without the key of a ticket it holds at its head, which its line says under it.
    pub fn short_title(&self) -> &str {
        flottille_protocol::refs::short_title(&self.title, &self.refs)
    }

    /// Whom it waits for, said in place of its state (`Waits for Maya · review of #12`): none while
    /// it waits for the user, which comes first.
    fn waits_said(&self) -> Option<String> {
        self.waits_for
            .as_ref()
            .filter(|_| self.group() == WAITS)
            .map(|wait| words::task_waits_said(&wait.by, &wait.why))
    }
}

/// The group of the tasks that wait for someone other than the user.
const WAITS: usize = 1;

/// The groups of the open tasks in the rail (`words::TASK_GROUPS`), by the names their folds are
/// kept under for the bot, as the rail's sections are. [`TO_DO_SECTION`] is folded at first.
pub const GROUPS: [&str; 4] = [
    "tasks-waiting-for-you",
    "tasks-waiting-for-someone",
    "tasks-in-progress",
    TO_DO_SECTION,
];
pub const TO_DO_SECTION: &str = "tasks-to-do";
/// The heading of a group, a kit's: its count is `<heading>-count`.
pub fn group_heading(group: usize) -> String {
    format!("rail-{}-heading", GROUPS[group])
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
        "waiting_for_you" => p.wait_ink(),
        "done" => p.ok,
        "dropped" => p.faint,
        "in_progress" => p.run,
        _ => p.mute,
    }
}

/// The heading of the Tasks section of a bot's rail, and of its Agents section, the session's
/// (`docs/bots.md`, "Its rail"): the kit's group, whose count is `<heading>-count`.
pub const TASKS_HEADING: &str = "rail-tasks-heading";
pub const AGENTS_HEADING: &str = "rail-agents-heading";

/// The names of the sections of a bot's rail in what the window keeps of it (#2251).
pub const TASKS_SECTION: &str = "tasks";
pub const AGENTS_SECTION: &str = "agents";

/// Where each section scrolls once its list is taller than its share of the rail: a kit
/// `ScrollArea`, its column `<id>-scroll`, the fades of its edges `<id>-edge-top` and
/// `<id>-edge-bottom`.
pub const TASKS_AREA: &str = "rail-tasks-area";
pub const AGENTS_AREA: &str = "rail-agents-area";

/// The rows of the Tasks section.
pub fn list_id() -> ElementId {
    ElementId::Name("rail-tasks-list".into())
}
/// What the Tasks section says when the bot has no open task.
pub fn no_task_id() -> ElementId {
    ElementId::Name("bot-tasks-none".into())
}
pub fn task_line_id(task: impl Display) -> ElementId {
    ElementId::Name(format!("bot-task-{task}").into())
}
/// How long a task has not moved, on its line (`Stuck 3 days`): its group says its state.
pub fn task_state_id(task: impl Display) -> ElementId {
    ElementId::Name(format!("bot-task-{task}-state").into())
}
pub fn task_session_id(task: impl Display, session: &str) -> ElementId {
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
/// What proves the task, on its card: a click opens it.
pub fn card_proof_id(task: u64) -> ElementId {
    ElementId::Name(format!("task-card-{task}-proof-said").into())
}
/// What proves an open task, under its line in the rail.
pub fn task_proof_id(task: impl Display) -> ElementId {
    ElementId::Name(format!("bot-task-{task}-proof-said").into())
}
/// What the card says of where its task is: `in the rail`; a click on the card shows it there.
pub fn card_rail_id(task: u64) -> ElementId {
    ElementId::Name(format!("task-card-{task}-rail").into())
}
/// The card's title, which wraps on words at the card's width.
pub fn card_title_id(task: u64) -> ElementId {
    ElementId::Name(format!("task-card-{task}-title").into())
}
/// Who launched the card's sessions: `launched by Ada`.
pub fn card_launched_by_id(task: u64) -> ElementId {
    ElementId::Name(format!("task-card-{task}-launched-by").into())
}
/// The fades of a line's or a card's words that change: what a test reads the cross-fade by.
pub fn task_title_fade_id(task: impl Display) -> ElementId {
    ElementId::Name(format!("bot-task-{task}-title-fade").into())
}
/// Whom a task waits for, on its line in the rail, and what for: `Maya · review of #12`, its two parts `<id>-names`, never cut, and `<id>-why`.
pub fn task_waits_id(task: impl Display) -> ElementId {
    ElementId::Name(format!("bot-task-{task}-waits").into())
}
/// The same on its card, under its title.
pub fn card_waits_id(task: u64) -> ElementId {
    ElementId::Name(format!("task-card-{task}-waits").into())
}
/// The tickets and pull requests a task's line says under its title.
pub fn task_refs_id(task: impl Display) -> ElementId {
    ElementId::Name(format!("bot-task-{task}-refs").into())
}
/// A watch of a task, under its sessions in the rail: `Watching ticket #5: commented`.
pub fn task_watch_id(task: impl Display, watch: &str) -> ElementId {
    ElementId::Name(format!("bot-task-{task}-watch-{watch}").into())
}
/// The box every task's mark is drawn in, whatever the state: the titles start on one line.
const MARK_BOX: f32 = 14.;

/// A task's title on its line in the rail.
pub fn task_title_id(task: impl Display) -> ElementId {
    ElementId::Name(format!("bot-task-{task}-title").into())
}
/// One of the tickets and pull requests a task's line names, a link when its page is known.
pub fn task_ref_id(task: impl Display, said: &str) -> ElementId {
    ElementId::Name(format!("bot-task-{task}-ref-{said}").into())
}
/// The row of a task, which unfolds as it comes and folds away as it leaves: two of them while it
/// goes from one group to another.
pub fn task_item_id(task: u64) -> ElementId {
    ElementId::Name(format!("bot-task-{task}-item").into())
}
/// How long ago a task changed, at the right of its line.
pub fn task_changed_id(task: impl Display) -> ElementId {
    ElementId::Name(format!("bot-task-{task}-changed").into())
}
/// What is under a task's line once it is unfolded: its sessions and what it watches.
pub fn task_body_id(task: impl Display) -> ElementId {
    ElementId::Name(format!("bot-task-{task}-body").into())
}

/// The fade of what a task's line says under its title.
pub fn task_state_fade_id(task: impl Display) -> ElementId {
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

/// A session's title as its row in the rail says it, as the prototype does: what comes before its
/// first colon or comma (`Fix the login redirect: users land on /` reads `Fix the login redirect`).
pub fn short_title(title: &str) -> &str {
    title
        .split([':', ','])
        .next()
        .map(str::trim)
        .filter(|short| !short.is_empty())
        .unwrap_or(title)
}

/// What a session's row in the rail says under its title before its pull request: `app · Sonnet
/// 5.5 · working · on laptop`.
pub fn rail_session_facts(session: &TaskSession) -> String {
    let state = words::task_session_said(&session.state).to_owned();
    let machine = session
        .machine
        .as_ref()
        .map(|machine| format!("on {machine}"));
    [
        session.project.clone(),
        session.model.clone(),
        Some(state),
        machine,
    ]
    .into_iter()
    .flatten()
    .filter(|part| !part.trim().is_empty())
    .collect::<Vec<_>>()
    .join(" · ")
}

/// A session's row under its task in the rail, a link to its page, on two lines as the
/// prototype draws it: its short title, then its project, model, state, machine and pull request,
/// each wrapping whole in the rail's width; its mark on the right. Its words cross-fade as they
/// change.
fn rail_session_row(
    id: ElementId,
    session: &TaskSession,
    mark: Entity<StateIcon>,
    working: bool,
    shell: WeakEntity<Shell>,
    bot_machine: Option<String>,
    p: Palette,
) -> AnyElement {
    let title = SharedString::from(short_title(&session.title).to_owned());
    let facts = SharedString::from(rail_session_facts(session));
    let label = SharedString::from(format!("{} · {}", session.title, session_facts(session)));
    let opens = session.id.clone();
    // Its machine as the bot's machine names it, else the bot's own: a session of another machine
    // than this one opens as its row there does.
    let machine = session.machine.clone().or(bot_machine);
    let part =
        |name: &str| ElementId::NamedChild(std::sync::Arc::new(id.clone()), name.to_owned().into());
    let row = div()
        .id(id.clone())
        .flex()
        .items_start()
        .gap(space::SM)
        .min_w_0()
        .px(space::SM)
        .py(space::XS)
        .rounded(radius::CONTROL)
        .cursor_pointer()
        .aria_label(label)
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .child(
                    div()
                        .id(part("title"))
                        .min_w_0()
                        .text_interface()
                        .noted(title.clone())
                        .child(changing(part("title-fade"), title, |title| {
                            div().child(title).into_any_element()
                        }))
                        .test_support(),
                )
                // One line, as the prototype's: never one that starts with a separator. The
                // model is what gives way first; the state and the pull request keep theirs.
                .child({
                    let sep = || div().flex_none().child("·");
                    let mut line = div()
                        .id(part("facts"))
                        .flex()
                        .items_center()
                        .gap(space::XS)
                        .min_w_0()
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .mono_small()
                        .text_color(p.faint)
                        .noted(facts);
                    let mut first = true;
                    // A long project's name gives way too, after the model: the pull request
                    // stays in sight.
                    if let Some(project) = session.project.clone() {
                        line = line.child(
                            div()
                                .id(part("project"))
                                .min_w_0()
                                .overflow_hidden()
                                .text_ellipsis()
                                .child(project)
                                .test_support(),
                        );
                        first = false;
                    }
                    if let Some(model) = session.model.clone() {
                        if !first {
                            line = line.child(sep());
                        }
                        // Four times the project's give: a factor under one would leave the
                        // line too long once the model is gone.
                        line = line.child(
                            div()
                                .min_w_0()
                                .overflow_hidden()
                                .text_ellipsis()
                                .map(|mut d| {
                                    d.style().flex_shrink = Some(4.);
                                    d
                                })
                                .child(changing(part("model"), model, |model| {
                                    div().child(model).into_any_element()
                                })),
                        );
                        first = false;
                    }
                    if !first {
                        line = line.child(sep());
                    }
                    let state = words::task_session_said(&session.state);
                    line = line.child(div().flex_none().child(changing(
                        part("state"),
                        state,
                        |state| div().child(state).into_any_element(),
                    )));
                    if let Some(machine) = session.machine.clone() {
                        line = line
                            .child(sep())
                            .child(div().flex_none().child(format!("on {machine}")));
                    }
                    // Its pull request, a link to its page: it unfolds and fades in as it comes.
                    let (url, links) = (session.pull_url.clone(), shell.clone());
                    let pull_id = part("pull");
                    line.child(div().flex_none().child(presence_of(
                        part("pull-shown"),
                        session.pull_key.clone().map(SharedString::from),
                        move |key| {
                            div()
                                .flex()
                                .gap(space::XS)
                                .child("·")
                                .child(link(pull_id, key, url, links, p))
                                .into_any_element()
                        },
                    )))
                    .test_support()
                }),
        )
        // Its mark fades in and out in a box of its own: none at rest, as the prototype's.
        .child(
            div()
                .flex_none()
                .w(px(MARK_BOX))
                .mt(step::HAIR)
                .child(presence(
                    part("mark-shown"),
                    working,
                    div().id(part("mark")).child(mark).test_support(),
                )),
        )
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
    Ref(Ref),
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

/// What proves a task, after its word: a link that opens its page, or the file kept of it, with the
/// system's default handler; words alone when a daemon says neither. It wraps in the room it has;
/// its ink fades on hover.
fn proof_link(
    id: ElementId,
    task: &Task,
    said: SharedString,
    shell: WeakEntity<Shell>,
    p: Palette,
) -> AnyElement {
    let element = div().id(id).min_w_0();
    let page = said.starts_with("https://") || said.starts_with("http://");
    let file = task.proof_file.clone();
    if !page && file.is_none() {
        return element
            .reads(said.clone())
            .child(said)
            .test_support()
            .into_any_element();
    }
    let bot = task.bot.clone();
    let url = said.clone();
    let element = element
        .cursor_pointer()
        .aria_label(said.clone())
        .child(said)
        .presses(move |_, _, cx| {
            cx.stop_propagation();
            match &file {
                Some((shown, name)) => crate::shown_files::open_kept(&bot, *shown, name, cx),
                None => {
                    if let Some(shell) = shell.upgrade() {
                        shell.read(cx).open_link(&url);
                    }
                }
            }
        });
    hoverable(element, move |d, t| {
        d.underline().text_color(mix(p.mute, p.text, t))
    })
    .into_any_element()
}

/// The proof of `task` in one row, its word then what it opens: it unfolds and fades in as it
/// comes, cross-fades as it changes and folds away. `row` is the row's own frame.
fn proof_row(
    (key, name): (&str, &str),
    id: ElementId,
    task: &Task,
    shell: WeakEntity<Shell>,
    p: Palette,
    row: impl FnOnce() -> gpui_kit::Div + 'static,
) -> gpui_design_system::PresenceOf {
    let part = |part: &str| ElementId::Name(format!("task-{name}-{key}{part}").into());
    let fade = part("-fade");
    let task = task.clone();
    let proof = task.proof.clone().map(SharedString::from);
    presence_of(part(""), proof, move |said| {
        let shown = said.clone();
        changing(fade, said, move |_| {
            row()
                .child(div().flex_none().child(words::TASK_PROOF))
                .child(proof_link(id, &task, shown, shell, p))
                .into_any_element()
        })
        .into_any_element()
    })
}

/// The height of the line that says whom a task waits for, its tooltip's anchor.
const WAITS_LINE: f32 = 16.;

/// The least room what a task waits for keeps beside the names: under it, it takes a line.
const WHY_LEAST: f32 = 64.;

/// Whom a task waits for, on its card, in the ink of a session's row that waits for someone, after
/// the mark of what waits for someone. It unfolds and fades in as it comes, cross-fades as it changes
/// and folds away.
fn waits_line(
    id: ElementId,
    said: Option<SharedString>,
    p: Palette,
) -> gpui_design_system::PresenceOf {
    let line = id.clone();
    let child = move |part: &str| ElementId::Name(format!("{line}-{part}").into());
    presence_of(child("shown"), said, move |said| {
        changing(child("fade"), said, move |said| {
            div()
                .pt(space::XS)
                .flex()
                .items_start()
                .gap(space::XS)
                .child(
                    icon(crate::glyphs::THEM)
                        .mt(step::HAIR)
                        .size(px(13.))
                        .flex_none()
                        .text_color(p.away),
                )
                .child(waits_words(id, &said, p).reads(said).test_support())
                .into_any_element()
        })
        .into_any_element()
    })
}

/// The words `<names> · <why>`: the names whole, wrapping when they must, and what for cut with an
/// ellipsis; no line starts with the dot.
fn waits_words(id: ElementId, said: &str, p: Palette) -> gpui_kit::Stateful<gpui_kit::Div> {
    let part = |part: &str| ElementId::Name(format!("{id}-{part}").into());
    let (names, why) = said.split_once(" · ").unwrap_or((said, ""));
    let names = div()
        .id(part("names"))
        .flex_none()
        .max_w_full()
        .child(SharedString::from(format!("{names} ·")))
        .test_support();
    let why = div()
        .id(part("why"))
        .flex_1()
        .min_w(px(WHY_LEAST))
        .overflow_hidden()
        .whitespace_nowrap()
        .text_ellipsis()
        .child(SharedString::from(why.to_owned()))
        .test_support();
    div()
        .id(id)
        .flex_1()
        .min_w_0()
        .flex()
        .flex_wrap()
        .gap_x(space::XS)
        .text_small()
        .text_color(p.away)
        .child(names)
        .child(why)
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
        .text_interface()
        .aria_label(label)
        .child(
            div()
                .id(card_session_mark_id(task, &session.id))
                .flex_none()
                .noted(pill_label.clone())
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
                .medium()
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
                        .mono_code()
                        .text_color(p.faint)
                        .noted(runs.clone())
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
                .mono_small()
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
                            .noted(pill_label)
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
            // The card around it shows its task in the rail on a click: this one opens the session.
            cx.stop_propagation();
            opener
                .update(cx, |shell, cx| {
                    shell.show_session_on(&opens, machine.as_deref(), window, cx)
                })
                .ok();
        });
    hoverable(row, move |d, t| d.bg(p.hover.opacity(t))).into_any_element()
}

/// The rows of the Tasks section of a bot's rail (`docs/bots.md`, "Its rail"): the open
/// tasks in their groups (#2622), a line each (its state's mark, its title, whom it waits for, its
/// tickets and pull requests, when it changed), its sessions and what it watches folded under it.
pub struct TaskList {
    shell: WeakEntity<Shell>,
    tasks: Tasks,
    /// The tasks were read: until then the list does not say that there is none.
    read: bool,
    /// The headings of the groups and the tasks under the unfolded ones, in one list, a task under its
    /// group's name: one that changes group folds away in the one and unfolds in the other.
    listing: Listing<Row>,
    /// The bot whose tasks they are, whom the folds of the groups are kept for: its id and its name.
    bot: Option<(String, String)>,
    /// Its page has nothing else to show either: the line that says so says it for the whole.
    pub(crate) idle: bool,
    /// What each task last said under its title, still drawn while it folds away.
    under: HashMap<String, Under>,
    /// The instant the times ago are said at: it moves on only when one of them changes.
    now: u64,
    /// The tasks whose sessions are unfolded.
    unfolded: HashSet<u64>,
    /// The sessions under each task, as they come and go.
    sessions: HashMap<String, Listing<TaskSession>>,
    /// What each task watches, as it comes and goes.
    watches: HashMap<String, Listing<Watch>>,
    /// The mark of each task (`task:<id>`) and of each of its sessions (`session:<id>:<session>`),
    /// which moves as its state changes.
    marks: HashMap<String, (Entity<Status>, Entity<StateIcon>)>,
    /// When each task was shown from its card: its line rings for [`RING`], then rests.
    rings: HashMap<u64, std::time::Instant>,
    /// Where each task's line was last drawn, in the window: the rail scrolls one into sight.
    drawn: std::rc::Rc<std::cell::RefCell<HashMap<u64, gpui_kit::Bounds<gpui_kit::Pixels>>>>,
    /// The task shown from its card: the rail scrolls to it once its line stays in its place.
    scroll_to: Option<Reveal>,
    /// The machine the bot runs on, `None` for this one: its sessions' links open there.
    machine: Option<String>,
}

impl TaskList {
    pub fn new(shell: WeakEntity<Shell>) -> Self {
        Self {
            shell,
            tasks: Tasks::default(),
            read: false,
            listing: Listing::default(),
            bot: None,
            idle: false,
            under: HashMap::new(),
            now: crate::shell::now_ms(),
            unfolded: HashSet::new(),
            sessions: HashMap::new(),
            watches: HashMap::new(),
            marks: HashMap::new(),
            rings: HashMap::new(),
            drawn: Default::default(),
            scroll_to: None,
            machine: None,
        }
    }

    /// The bot whose tasks they are, its id and its name, and the machine it runs on, `None` for this
    /// one.
    pub fn set_bot(&mut self, bot: Option<(String, String)>, machine: Option<String>) {
        self.bot = bot;
        self.machine = machine;
    }

    /// The times ago move on by themselves: drawn again only when one of their words changes.
    pub fn tick(&mut self, now: u64, cx: &mut Context<Self>) {
        let then = self.now;
        let mut open = self.tasks.open.iter();
        // What was done lately says its day.
        let day = crate::message_times::day;
        if day(now) != day(then)
            || open.any(|task| ago(now, task.updated_at) != ago(then, task.updated_at))
        {
            self.now = now;
            cx.notify();
        }
    }

    /// Whether the group `group` is unfolded, as the user left it for the bot.
    fn group_open(&self, group: usize, cx: &App) -> bool {
        let kept = self
            .shell
            .upgrade()
            .zip(self.bot.as_ref())
            .and_then(|(shell, (bot, _))| shell.read(cx).bot_section_open(bot, GROUPS[group]));
        kept.unwrap_or(crate::kept::section_at_first(GROUPS[group]))
    }

    /// The heading of the group `group`, which holds `count` tasks: a click folds and unfolds it.
    fn heading(&self, group: usize, count: usize, cx: &mut Context<Self>) -> Group {
        let (shell, bot, list) = (self.shell.clone(), self.bot.clone(), cx.weak_entity());
        Group::new(group_heading(group), words::TASK_GROUPS[group], count)
            .open(self.group_open(group, cx))
            .on_toggle(move |open, _, cx| {
                if let Some((bot, _)) = &bot {
                    shell
                        .update(cx, |shell, cx| {
                            shell.set_bot_section(bot, GROUPS[group], open, cx)
                        })
                        .ok();
                }
                list.update(cx, |_, cx| cx.notify()).ok();
            })
    }

    pub fn tasks(&self) -> &Tasks {
        &self.tasks
    }

    /// Whether they were read.
    pub fn is_read(&self) -> bool {
        self.read
    }

    /// The tasks done in the last days, the latest first.
    pub fn lately(&self) -> Vec<&Task> {
        let since = self.now.saturating_sub(LATELY_MS);
        let done = self.tasks.history.iter().filter(|t| t.state == "done");
        done.filter(|task| task.updated_at >= since).collect()
    }

    /// When the task `task` was done, as the list of those done lately says it: `16:12`, `Mon`.
    pub(crate) fn done_said(&self, task: &Task) -> String {
        crate::message_times::brief(task.updated_at, self.now)
    }

    pub fn set(&mut self, tasks: Tasks, cx: &mut Context<Self>) {
        if self.tasks != tasks || !self.read {
            self.tasks = tasks;
            self.read = true;
            self.now = crate::shell::now_ms();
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

    /// The task `task`, shown from its card in the conversation: unfolded, its line rings.
    pub fn reveal(&mut self, task: u64, cx: &mut Context<Self>) {
        self.unfolded.insert(task);
        self.scroll_to = Some(Reveal {
            task,
            at: cx.background_executor().now(),
            seen: None,
        });
        if !cx.reduce_motion() {
            self.rings.insert(task, cx.background_executor().now());
        }
        cx.notify();
    }

    /// The state the mark of `task` is drawn with, when it is a state's icon (in progress, or
    /// waiting for the user or someone else); `None` for a dot.
    pub fn task_mark(&self, task: u64, cx: &App) -> Option<AgentState> {
        let (status, _) = self.marks.get(&format!("task:{task}"))?;
        let open = self.tasks.open.iter().find(|t| t.id == task)?;
        rail_mark(open).map(|_| status.read(cx).state())
    }

    /// The task shown from its card, where its line is drawn once it stays there: the rail
    /// scrolls to it. `Some(None)` while it still moves (what opens around it unfolds, its rows
    /// one after another), `None` when there is nothing to scroll to, its task gone included.
    pub fn scroll_target(
        &mut self,
        now: std::time::Instant,
    ) -> Option<Option<gpui_kit::Bounds<gpui_kit::Pixels>>> {
        let reveal = self.scroll_to.as_mut()?;
        let task = reveal.task;
        if !self.tasks.open.iter().any(|open| open.id == task) || now > reveal.at + REVEAL_MOST {
            self.scroll_to = None;
            return None;
        }
        let drawn = self.drawn.borrow().get(&task).copied();
        // Its place is where it stays from one frame to a later one, once the fold had its time.
        let settled = match (drawn, reveal.seen) {
            (Some(line), Some((seen, then))) => line == seen && now > then,
            _ => false,
        };
        if drawn != reveal.seen.map(|(seen, _)| seen) {
            reveal.seen = drawn.map(|line| (line, now));
        }
        match settled && now.saturating_duration_since(reveal.at) >= PANEL {
            true => Some(drawn),
            false => Some(None),
        }
    }

    /// The rail scrolled to the task shown from its card.
    pub fn scrolled(&mut self) {
        self.scroll_to = None;
    }

    /// Whether the line of `task` rings now.
    pub fn is_ringing(&self, task: u64) -> bool {
        self.rings.contains_key(&task)
    }

    /// The mark of `key` in `state`, made the first time and moved as the state changes.
    fn mark(&mut self, key: String, state: AgentState, cx: &mut App) -> Entity<StateIcon> {
        let (status, icon) = self.marks.entry(key).or_insert_with(|| {
            let status = cx.new(|_| Status::new(state));
            let icon = cx.new(|cx| StateIcon::new(status.clone(), cx));
            (status, icon)
        });
        if status.read(cx).state() != state {
            status.update(cx, |status, cx| status.set(state, cx));
        }
        icon.clone()
    }

    /// The open tasks in the order the rail lists them.
    pub fn ordered(&self) -> Vec<Task> {
        let mut open: Vec<(usize, Task)> = self.tasks.open.iter().cloned().enumerate().collect();
        open.sort_by_key(|(at, task)| (task.group(), *at));
        open.into_iter().map(|(_, task)| task).collect()
    }
}

/// How long a task done stays in what its bot did lately: seven days.
const LATELY_MS: u64 = 7 * 24 * 60 * 60 * 1000;

/// A row of the rail's tasks: the heading of a group and how many it holds, or a task.
#[derive(Clone, PartialEq)]
enum Row {
    Group(usize, usize),
    Task(Box<Task>),
}

/// The key of the task `id` among the rows, in the group `group`.
fn row_key(group: usize, id: u64) -> String {
    format!("{}:{id}", GROUPS[group])
}

/// What a task's line says under its title.
#[derive(Clone, Default)]
struct Under {
    /// What it is doing (`Waits for Maya · review of #12, since 29 December`).
    doing: Option<SharedString>,
    stuck: Option<SharedString>,
    refs: Vec<Ref>,
}

impl Under {
    fn of(task: &Task) -> Under {
        Under {
            doing: task.doing_said().map(|said| said.to_owned().into()),
            stuck: task.stuck_said().map(SharedString::from),
            refs: task.refs.clone(),
        }
    }

    /// All of it in words, `None` when there is nothing to say.
    fn said(&self) -> Option<SharedString> {
        let refs = refs_said(&self.refs);
        let parts = [self.doing.as_deref(), self.stuck.as_deref(), Some(&refs)];
        let parts: Vec<&str> = parts
            .into_iter()
            .flatten()
            .filter(|part| !part.is_empty())
            .collect();
        (!parts.is_empty()).then(|| parts.join(" · ").into())
    }
}

/// The state's icon a task's mark is drawn with; `None` for a dot: it does not move, or is to do.
fn rail_mark(task: &Task) -> Option<AgentState> {
    match task.group() {
        0 => Some(AgentState::NeedsYou),
        WAITS => Some(AgentState::Blocked),
        2 if task.stuck_days.is_none() => Some(AgentState::Running),
        _ => None,
    }
}

/// How long a task's line rings once it was shown from its card, as the prototype's does.
pub const RING: std::time::Duration = std::time::Duration::from_millis(1300);

/// A task shown from its card, until the rail scrolled to it: when, and where its line was last
/// seen and since when.
struct Reveal {
    task: u64,
    at: std::time::Instant,
    seen: Option<(gpui_kit::Bounds<gpui_kit::Pixels>, std::time::Instant)>,
}

/// How long the rail waits for the line of a task shown from its card to stay in its place.
const REVEAL_MOST: std::time::Duration = std::time::Duration::from_secs(3);

/// How far a ring is drawn `t` of the way through it, 0 to 1: it comes in over its first quarter
/// and fades out over the rest.
fn ring_at(t: f32) -> f32 {
    match t {
        t if t <= 0.25 => t / 0.25,
        t => (1.0 - (t - 0.25) / 0.75).max(0.0),
    }
}

/// A state in the rail, the prototype's small tinted pill.
pub(crate) fn rail_tag(
    id: ElementId,
    state: SharedString,
    ink: gpui_kit::Hsla,
    tint: gpui_kit::Hsla,
) -> AnyElement {
    div()
        .id(id)
        .flex_none()
        .px(space::XS)
        .rounded(radius::SMALL)
        .bg(tint)
        .text_color(ink)
        .mono_small()
        .medium()
        .whitespace_nowrap()
        .noted(state.clone())
        // Uppercase, as the prototype's and the window's pills.
        .child(state.to_uppercase())
        .test_support()
        .into_any_element()
}

/// The project a task's items are of: the one its watches name, else its first session's.
fn project_of(task: &Task) -> Option<String> {
    task.watches
        .iter()
        .find_map(|watch| watch.project.clone())
        .or_else(|| {
            task.sessions
                .iter()
                .find_map(|session| session.project.clone())
        })
}

/// A ticket or a pull request: a link to its page when known, else to its detail in its
/// project's lists (`item`: the project, the kind, the key), else its words alone.
fn item_link(
    id: ElementId,
    said: SharedString,
    url: Option<String>,
    item: Option<(String, String, String)>,
    shell: WeakEntity<Shell>,
    p: Palette,
) -> AnyElement {
    let (Some((project, kind, key)), None) = (item, &url) else {
        return link(id, said, url, shell, p);
    };
    let element = div()
        .id(id)
        .flex_none()
        .whitespace_nowrap()
        .cursor_pointer()
        .border_b_1()
        .aria_label(said.clone())
        .child(said)
        .presses(move |_, window, cx| {
            cx.stop_propagation();
            shell
                .update(cx, |shell, cx| {
                    shell.open_watched(&project, &kind, &key, window, cx)
                })
                .ok();
        });
    hoverable(element, move |d, t| {
        d.text_color(mix(p.mute, p.text, t))
            .border_color(mix(p.line2, p.text, t))
    })
    .into_any_element()
}

/// What a task holds, as its line names it: its tickets, then its pull requests.
fn refs_said(refs: &[Ref]) -> String {
    let said: Vec<&str> = refs.iter().map(|one| one.said.as_str()).collect();
    said.join(", ")
}

/// One of the tickets and pull requests the line of a dropped task names under its click.
pub fn dropped_ref_id(task: u64, said: &str) -> ElementId {
    ElementId::Name(format!("bot-task-{task}-dropped-ref-{said}").into())
}

/// What leads the line of a task its bot dropped, and its title as the rail says it, by what the
/// task is now: `Removed from the tasks:`, `Alert when the API is down` (#2642). A task not read
/// keeps the title the event gave.
pub fn dropped_words(task: Option<&Task>, title: &str) -> (&'static str, String) {
    let lead = words::task_dropped_said(task.map(|task| task.state.as_str()));
    (lead, task.map_or(title, Task::short_title).to_owned())
}

/// Whether the line offers Put it back: its task is known and still dropped. One whose task is not
/// known, open again or done since, has no button.
pub fn dropped_offers(task: Option<&Task>) -> bool {
    task.is_some_and(|task| task.state == "dropped")
}

/// What a dropped task's line shows once clicked, above its button: why it was dropped, then the
/// tickets and pull requests its task holds, links as in the rail (`On hold until March · SHOP-179`).
pub fn dropped_why(
    id: ElementId,
    task: Option<&Task>,
    reason: &str,
    shell: WeakEntity<Shell>,
    p: Palette,
) -> AnyElement {
    let (number, refs, project) = match task {
        Some(task) => (task.id, task.refs.clone(), project_of(task)),
        None => (0, Vec::new(), None),
    };
    let said = match (reason.is_empty(), refs.is_empty()) {
        (_, true) => reason.to_owned(),
        (true, false) => refs_said(&refs),
        (false, false) => format!("{reason} · {}", refs_said(&refs)),
    };
    let count = refs.len();
    let links: Vec<AnyElement> = refs
        .into_iter()
        .enumerate()
        .map(|(at, one)| {
            let kind = if one.ticket { "ticket" } else { "pull" };
            let item = project
                .clone()
                .map(|project| (project, kind.to_owned(), one.key));
            let linked = item_link(
                dropped_ref_id(number, &one.said),
                SharedString::from(one.said),
                one.url,
                item,
                shell.clone(),
                p,
            );
            div()
                .flex()
                .child(linked)
                .when(at + 1 < count, |d| d.child(","))
                .into_any_element()
        })
        .collect();
    div()
        .id(id)
        .flex()
        .flex_wrap()
        .items_center()
        .gap_x(space::XS)
        .text_interface()
        .text_color(p.mute)
        .reads(SharedString::from(said))
        .when(!reason.is_empty(), |d| {
            d.child(div().min_w_0().child(SharedString::from(reason.to_owned())))
        })
        .when(!reason.is_empty() && count > 0, |d| d.child("·"))
        .children(links)
        .test_support()
        .into_any_element()
}

impl Render for TaskList {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = palette(cx);
        let now = cx.background_executor().now();
        let reduce = cx.reduce_motion();
        let open = self.ordered();
        let mut rows: Vec<(String, Row)> = Vec::new();
        for (group, name) in GROUPS.iter().enumerate() {
            let held: Vec<&Task> = open.iter().filter(|task| task.group() == group).collect();
            if held.is_empty() {
                continue;
            }
            rows.push(((*name).to_owned(), Row::Group(group, held.len())));
            if self.group_open(group, cx) {
                let tasks = held.into_iter();
                rows.extend(tasks.map(|t| (row_key(group, t.id), Row::Task(Box::new(t.clone())))));
            }
        }
        // Where a line of a folded group was says nothing of where it is once unfolded.
        self.drawn.borrow_mut().retain(|id, _| {
            let mut tasks = rows.iter().map(|(_, row)| row);
            tasks.any(|row| matches!(row, Row::Task(task) if task.id == *id))
        });
        self.listing.sync(rows, now, reduce);
        // Each row and the name its parts are known by: the task's number, but in the group a task
        // left for another, where it folds away beside itself.
        let rows: Vec<(Row, String, gpui_design_system::listing::Placement)> = self
            .listing
            .rows()
            .map(|row| {
                let name = match row.value {
                    Row::Task(task) => {
                        let now = open.iter().find(|open| open.id == task.id);
                        match now.is_some_and(|now| now.group() != task.group()) {
                            true => format!("{}-left-{}", task.id, task.group()),
                            false => task.id.to_string(),
                        }
                    }
                    Row::Group(group, _) => GROUPS[*group].to_owned(),
                };
                (row.value.clone(), name, row.placement)
            })
            .collect();
        let shown = |name: &str| {
            open.iter().any(|task| task.id.to_string() == name)
                || rows.iter().any(|(_, row, _)| row == name)
        };
        self.under.retain(|name, _| shown(name));
        self.sessions.retain(|name, _| shown(name));
        self.watches.retain(|name, _| shown(name));
        // A ring ends, and goes with a task that left.
        self.rings.retain(|id, at| {
            open.iter().any(|task| task.id == *id) && now.saturating_duration_since(*at) < RING
        });
        if !self.rings.is_empty() {
            window.request_animation_frame();
        }
        // The marks of what left the rail go with it.
        self.marks.retain(|key, _| {
            let known = open.iter().map(|task| (task.id.to_string(), task));
            let drawn = rows.iter().filter_map(|(row, name, _)| match row {
                Row::Task(task) => Some((name.clone(), &**task)),
                Row::Group(..) => None,
            });
            known.chain(drawn).any(|(name, task)| {
                *key == format!("task:{name}")
                    || task
                        .sessions
                        .iter()
                        .any(|session| *key == format!("session:{name}:{}", session.id))
            })
        });
        let shell = self.shell.clone();
        let machine = self.machine.clone();
        let mut items: Vec<AnyElement> = Vec::new();
        for (row, name, placement) in rows {
            let task = match row {
                Row::Task(task) => *task,
                Row::Group(group, count) => {
                    let heading = self.heading(group, count, cx);
                    let id = ElementId::Name(format!("rail-{}-item", GROUPS[group]).into());
                    items.push(Item::new(id, placement, heading).into_any_element());
                    continue;
                }
            };
            let id = task.id;
            // Folding away in the group it left: its parts have names of their own.
            let left = name != id.to_string();
            let unfolded = self.unfolded.contains(&id);
            let turn = turning(task_line_id(&name), unfolded, window, cx);
            let listing = self
                .sessions
                .entry(name.clone())
                .or_insert_with(|| match left {
                    true => Listing::default().at_rest(),
                    false => Listing::default(),
                });
            listing.sync(
                task.sessions
                    .iter()
                    .map(|session| (session.id.clone(), session.clone())),
                now,
                reduce,
            );
            let rows: Vec<(TaskSession, gpui_design_system::listing::Placement)> = listing
                .rows()
                .map(|row| (row.value.clone(), row.placement))
                .collect();
            let sessions: Vec<AnyElement> = rows
                .into_iter()
                .map(|(session, placement)| {
                    let state = session_state(&session);
                    let mark = self.mark(format!("session:{name}:{}", session.id), state, cx);
                    let working = state != AgentState::Idle;
                    Item::new(
                        ElementId::Name(format!("bot-task-{name}-item-{}", session.id).into()),
                        placement,
                        rail_session_row(
                            task_session_id(&name, &session.id),
                            &session,
                            mark,
                            working,
                            shell.clone(),
                            machine.clone(),
                            p,
                        ),
                    )
                    .into_any_element()
                })
                .collect();
            let watching = self
                .watches
                .entry(name.clone())
                .or_insert_with(|| match left {
                    true => Listing::default().at_rest(),
                    false => Listing::default(),
                });
            watching.sync(
                task.watches
                    .iter()
                    .map(|watch| (watch.id.clone(), watch.clone())),
                now,
                reduce,
            );
            let watches: Vec<AnyElement> = watching
                .rows()
                .map(|row| {
                    let said =
                        SharedString::from(format!("{} {}", words::TASK_WATCH, row.value.named));
                    let said_whole = said.clone();
                    // A click opens what it follows, in its project's lists.
                    let opens = match (&row.value.project, &row.value.kind, &row.value.key) {
                        (Some(project), Some(kind), Some(key)) => {
                            Some((project.clone(), kind.clone(), key.clone()))
                        }
                        _ => None,
                    };
                    let element = div()
                        .id(task_watch_id(&name, row.key))
                        .flex()
                        .items_start()
                        .gap(space::SM)
                        .px(space::SM)
                        .py(space::XS)
                        .rounded(radius::CONTROL)
                        .text_detail()
                        .child(
                            icon(crate::glyphs::SHOW)
                                .mt(step::HAIR)
                                .size(px(13.))
                                .flex_none()
                                .text_color(p.faint),
                        )
                        .child(div().flex_1().min_w_0().child(said));
                    let shown = match opens {
                        Some((project, kind, key)) => {
                            let shell = shell.clone();
                            hoverable(
                                element.aria_label(said_whole).cursor_pointer().presses(
                                    move |_, window, cx| {
                                        shell
                                            .update(cx, |shell, cx| {
                                                shell
                                                    .open_watched(&project, &kind, &key, window, cx)
                                            })
                                            .ok();
                                    },
                                ),
                                move |d, t| {
                                    d.bg(p.hover.opacity(t)).text_color(mix(p.mute, p.text, t))
                                },
                            )
                            .into_any_element()
                        }
                        None => element
                            .reads(said_whole)
                            .text_color(p.mute)
                            .test_support()
                            .into_any_element(),
                    };
                    Item::new(
                        ElementId::Name(format!("bot-task-{name}-watch-item-{}", row.key).into()),
                        row.placement,
                        shown,
                    )
                    .into_any_element()
                })
                .collect();
            // Its state is its group's to say; its label says it too.
            let state = match task.waits_said() {
                Some(waits) => waits,
                None => words::task_rail_state(&task.state, task.stuck_days),
            };
            let label = SharedString::from(format!("{} · {state}", task.title));
            let title = SharedString::from(task.short_title().to_owned());
            // What it says under its title, on one line that wraps when it must: what it is doing,
            // how long it has not moved, its tickets and its pull requests. It unfolds and folds
            // away with its words, and cross-fades as they change.
            let said = Under::of(&task);
            let whole = said.said();
            let under = self.under.entry(name.clone()).or_default();
            if whole.is_some() {
                *under = said;
            }
            let under = under.clone();
            let project = project_of(&task);
            let refs = SharedString::from(refs_said(&under.refs));
            let count = under.refs.len();
            // Each is a link to its page when known; else it opens in its project's lists, as
            // elsewhere in the window: a ticket by its key, a pull request by its number.
            let ref_links: Vec<AnyElement> = under
                .refs
                .into_iter()
                .enumerate()
                .map(|(at, one)| {
                    let kind = if one.ticket { "ticket" } else { "pull" };
                    let item = project
                        .clone()
                        .map(|project| (project, kind.to_owned(), one.key));
                    let linked = item_link(
                        task_ref_id(&name, &one.said),
                        SharedString::from(one.said),
                        one.url,
                        item,
                        shell.clone(),
                        p,
                    );
                    // `ABC-12, #409`: a comma after each but the last.
                    div()
                        .flex()
                        .child(linked)
                        .when(at + 1 < count, |d| d.child(","))
                        .into_any_element()
                })
                .collect();
            // Whom it waits for, whole and since when in a tooltip, as a session's.
            let tip = task
                .waits_for
                .as_ref()
                .map(|wait| crate::session::blocked_line(wait, true))
                .unwrap_or_default();
            let doing = under.doing.map(|said| {
                let id = task_waits_id(&name);
                let words = match said.contains(" · ") {
                    true => waits_words(id, &said, p),
                    false => div()
                        .id(id)
                        .text_small()
                        .text_color(p.faint)
                        .child(said.clone()),
                };
                let words = words.noted(said).test_support();
                let line = div()
                    .id(ElementId::Name(format!("bot-task-{name}-waits-tip").into()))
                    .child(words);
                let line = match tip.is_empty() {
                    true => line.into_any_element(),
                    false => tipped(line, tip, WAITS_LINE, window, cx).into_any_element(),
                };
                div().max_w_full().child(line)
            });
            let stuck = under.stuck.map(|said| {
                div()
                    .id(task_state_id(&name))
                    .flex_none()
                    .mono_code()
                    .text_color(p.fail)
                    .noted(said.clone())
                    .child(said)
                    .test_support()
            });
            let refs = (count > 0).then(|| {
                div()
                    .id(task_refs_id(&name))
                    .flex()
                    .mono_code()
                    .flex_wrap()
                    .items_center()
                    .gap(space::XS)
                    .noted(refs)
                    .children(ref_links)
                    .test_support()
            });
            let words_id = |part: &str| ElementId::Name(format!("bot-task-{name}-{part}").into());
            let (grows, fades) = (words_id("under"), task_state_fade_id(&name));
            let under = presence_of(words_id("under-shown"), whole, move |whole| {
                let line = changing(fades, whole, move |_| {
                    div()
                        .pt(space::XS)
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .gap_x(space::SM)
                        .text_color(p.faint)
                        .children(doing)
                        .children(stuck)
                        .children(refs)
                        .into_any_element()
                });
                growing(grows, line).into_any_element()
            });
            let toggles = cx.entity().downgrade();
            // Its state's mark: the spinner while it is in progress, the pulsing dot while it waits
            // for the user, three dots while it waits for someone else, else a dot, filled when it
            // does not move, hollow when it is to do; it fades back in as its state changes.
            let state_icon =
                rail_mark(&task).map(|state| self.mark(format!("task:{name}"), state, cx));
            let stands = task.stuck_days.is_some();
            let mark = changing(
                ElementId::Name(format!("bot-task-{name}-mark").into()),
                SharedString::from(state),
                // Every mark in one box: the titles start on one line, whatever the state.
                move |_| {
                    let mark = match state_icon.clone() {
                        Some(drawn) => drawn.into_any_element(),
                        None => div()
                            .size(px(7.))
                            .rounded_full()
                            .when(!stands, |d| d.border_1().border_color(p.faint))
                            .when(stands, |d| d.bg(p.fail))
                            .into_any_element(),
                    };
                    div()
                        .mt(step::HAIR)
                        .size(px(MARK_BOX))
                        .flex_none()
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(mark)
                        .into_any_element()
                },
            );
            // Whole, on as many lines as it takes.
            let title = growing(
                words_id("title-lines"),
                changing(task_title_fade_id(&name), title, {
                    let id = task_title_id(&name);
                    move |title| {
                        div()
                            .id(id)
                            .text_interface()
                            .noted(title.clone())
                            .child(title)
                            .test_support()
                            .into_any_element()
                    }
                }),
            );
            let changed_id = task_changed_id(&name);
            let changed = changing(
                words_id("changed-fade"),
                SharedString::from(ago(self.now, task.updated_at)),
                move |said| {
                    div()
                        .id(changed_id)
                        .flex_none()
                        .mt(step::HAIR)
                        .mono_small()
                        .text_color(p.faint)
                        .whitespace_nowrap()
                        .noted(said.clone())
                        .child(said)
                        .test_support()
                        .into_any_element()
                },
            );
            let line = div()
                .id(task_line_id(&name))
                .aria_expanded(unfolded)
                .aria_label(label)
                .flex()
                .items_start()
                .gap(space::SM)
                .min_w_0()
                .px(space::SM)
                .py(space::XS)
                .rounded(radius::CONTROL)
                .cursor_pointer()
                .child(mark)
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .child(title)
                        .child(under),
                )
                .child(div().flex_none().child(changed))
                .child(
                    icon(Icon::Chevron)
                        .mt(step::HAIR)
                        .size(px(11.))
                        .flex_none()
                        .text_color(p.faint)
                        .with_transformation(Transformation::rotate(radians(
                            -std::f32::consts::FRAC_PI_2 * turn,
                        ))),
                )
                .presses(move |_, _, cx| {
                    toggles.update(cx, |list, cx| list.toggle(id, cx)).ok();
                });
            let line = hoverable(line, move |d, t| {
                d.bg(p.hover.opacity(t)).text_color(mix(p.mute, p.text, t))
            });
            let empty = task.sessions.is_empty() && task.watches.is_empty() && task.proof.is_none();
            // What proves it, given before it is done: the row of a watch, its mark a check.
            let proof = proof_row(
                ("rail-proof", &name),
                task_proof_id(&name),
                &task,
                shell.clone(),
                p,
                move || {
                    div()
                        .flex()
                        .items_start()
                        .gap(space::SM)
                        .px(space::SM)
                        .py(space::XS)
                        .text_detail()
                        .text_color(p.mute)
                        .child(
                            icon(Icon::Check)
                                .mt(step::HAIR)
                                .size(px(13.))
                                .flex_none()
                                .text_color(p.faint),
                        )
                },
            );
            let body = div()
                .id(task_body_id(&name))
                .ml(space::MD)
                .mb(space::SM)
                .pl(space::SM)
                .border_l_1()
                .border_color(p.line)
                .flex()
                .flex_col()
                .child(presence(
                    ElementId::Name(format!("bot-task-{name}-no-session").into()),
                    empty,
                    div()
                        .px(space::SM)
                        .py(space::XS)
                        .text_detail()
                        .text_color(p.faint)
                        .child(words::TASK_NO_SESSION),
                ))
                .children(sessions)
                .children(watches)
                .child(proof)
                .test_support();
            let ring = self.rings.get(&id).filter(|_| !left).map_or(0.0, |at| {
                ring_at(now.saturating_duration_since(*at).as_secs_f32() / RING.as_secs_f32())
            });
            // Where it is drawn, for the rail to scroll to it.
            let drawn = self.drawn.clone();
            let measure = gpui_kit::canvas(
                move |bounds, _, _| {
                    if !left {
                        drawn.borrow_mut().insert(id, bounds);
                    }
                },
                |_, _, _, _| {},
            )
            .absolute()
            .size_full();
            let content = div()
                .id(ElementId::Name(format!("bot-task-{name}-ring").into()))
                .relative()
                .child(measure)
                .flex()
                .flex_col()
                .rounded(radius::CONTROL)
                .border_2()
                .border_color(p.ring_ink().opacity(ring))
                .child(line)
                .child(presence(
                    ElementId::Name(format!("bot-task-{name}-sessions").into()),
                    unfolded,
                    body,
                ));
            // Under its group's name, so that it unfolds anew where it comes.
            let group = GROUPS[task.group()];
            let item = Item::new(task_item_id(id), placement, content);
            items.push(
                div()
                    .id(ElementId::Name(format!("rail-{group}-{id}").into()))
                    .child(item)
                    .into_any_element(),
            );
        }
        let none = SharedString::from(match &self.bot {
            Some((_, name)) if self.idle => say!("bot_page.nothing", bot = name),
            _ => words::NO_OPEN_TASK.to_owned(),
        });
        div()
            .id(list_id())
            .w_full()
            .flex()
            .flex_col()
            .child(presence(
                "bot-tasks-none-shown",
                self.read && open.is_empty(),
                changing("bot-tasks-none-fade", none, move |none| {
                    div()
                        .id(no_task_id())
                        .px(space::SM)
                        .py(space::XS)
                        .text_detail()
                        .text_color(p.faint)
                        .reads(none.clone())
                        .child(none)
                        .test_support()
                        .into_any_element()
                }),
            ))
            .children(items)
            .test_support()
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
        bot: String::new(),
        title: title.to_owned(),
        state: "to_do".into(),
        sessions: Vec::new(),
        refs: Vec::new(),
        watches: Vec::new(),
        proof: None,
        proof_file: None,
        reason: None,
        stuck_days: None,
        waits_for: None,
        doing: None,
        handoff: None,
        updated_at: 0,
    });
    parts.sessions.sync(
        task.sessions
            .iter()
            .map(|session| (session.id.clone(), session.clone())),
        now,
        reduce,
    );
    // Whom it waits for is said under its title, in place of its state unless the user comes first.
    let state = match task.waits_said() {
        Some(_) => SharedString::default(),
        None => SharedString::from(words::task_state_said(&task.state)),
    };
    let waits = task
        .waits_for
        .as_ref()
        .map(|wait| SharedString::from(words::task_waits_said(&wait.by, &wait.why)));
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
    let reason = presence_of(
        ElementId::Name(format!("task-card-{id}-reason").into()),
        task.reason
            .as_ref()
            .map(|reason| SharedString::from(format!("Dropped: {reason}"))),
        move |said| {
            div()
                .id(ElementId::Name(
                    format!("task-card-{id}-reason-said").into(),
                ))
                .pt(space::XS)
                .text_detail()
                .text_color(p.mute)
                .reads(said.clone())
                .child(said)
                .test_support()
                .into_any_element()
        },
    );
    let proof = proof_row(
        ("card-proof", &id.to_string()),
        card_proof_id(id),
        &task,
        shell.clone(),
        p,
        move || {
            div()
                .pt(space::XS)
                .flex()
                .items_start()
                .gap(space::XS)
                .text_detail()
                .text_color(p.mute)
        },
    );
    // Its tickets, pull requests and watches, a row each, which unfolds as it comes and folds
    // away as it leaves.
    let refs = task.refs.iter().map(|one| {
        let kind = if one.ticket { "ticket" } else { "pull" };
        (format!("{kind}:{}", one.said), Held::Ref(one.clone()))
    });
    let held = refs.chain(
        task.watches
            .iter()
            .map(|watch| (format!("watch:{}", watch.id), Held::Watch(watch.clone()))),
    );
    parts.held.sync(held, now, reduce);
    let held: Vec<AnyElement> = parts
        .held
        .rows()
        .map(|row| {
            let shown = held_row(id, row.value, shell.clone(), p);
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
                        .text_detail()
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
                .text_detail()
                .text_color(p.mute)
                .reads(text.clone())
                .child(text)
                .test_support()
                .into_any_element()
        },
    );
    // A click on the card shows its task in the rail, unfolded and ringing.
    // A task done or dropped is no longer in the rail: its card opens its last session, as the
    // prototype's does.
    let reveals = shell.clone();
    let open = !matches!(task.state.as_str(), "done" | "dropped");
    let last = task.sessions.last().map(|session| {
        (
            session.id.clone(),
            session.machine.clone().or(machine.clone()),
        )
    });
    let card = div()
        .id(card_id(id))
        .w_full()
        .flex()
        .flex_col()
        .px(space::LG)
        .py(space::MD)
        .rounded(radius::CARD)
        .border_1()
        .bg(p.card)
        .cursor_pointer()
        .aria_label(SharedString::from(format!("Task {}", task.title)))
        .presses(move |_, window, cx| {
            reveals
                .update(cx, |shell, cx| match (open, &last) {
                    (true, _) => shell.reveal_bot_task(id, window, cx),
                    (false, Some((session, machine))) => {
                        shell.show_session_on(session, machine.as_deref(), window, cx)
                    }
                    (false, None) => {}
                })
                .ok();
        })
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
                        .text_interface()
                        .semibold()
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
                    div()
                        .flex_none()
                        .w(px(CARD_STATE_W))
                        .flex()
                        .flex_col()
                        .items_end()
                        .child(awaiting(
                            ElementId::Name(format!("task-card-{id}-state-awaiting").into()),
                            pending,
                            div().flex().justify_end().child(
                                Skeleton::new(card_state_pending_id(id))
                                    .w(px(64.))
                                    .h(px(12.)),
                            ),
                            changing(card_state_fade_id(id), state, move |state| {
                                if state.is_empty() {
                                    return div().into_any_element();
                                }
                                div()
                                    .flex()
                                    .justify_end()
                                    .child(
                                        div()
                                            .id(card_state_id(id))
                                            .flex_none()
                                            .whitespace_nowrap()
                                            .text_detail()
                                            .text_color(colour)
                                            .reads(state.clone())
                                            .child(state)
                                            .test_support(),
                                    )
                                    .into_any_element()
                            }),
                        ))
                        // Where an open task is, under its state in the header: `in the rail
                        // →`, as the prototype's, the title keeping its width; its words fade in
                        // and out as the task opens or ends.
                        .child(changing(
                            ElementId::Name(format!("task-card-{id}-rail-shown").into()),
                            match open {
                                true => words::TASK_IN_THE_RAIL,
                                false => "",
                            },
                            move |said| match said.is_empty() {
                                true => div().into_any_element(),
                                false => div()
                                    .id(card_rail_id(id))
                                    .flex_none()
                                    .mt(space::XS)
                                    .flex()
                                    .items_center()
                                    .gap(space::XS)
                                    .mono_small()
                                    .whitespace_nowrap()
                                    .text_color(p.faint)
                                    .reads(said.clone())
                                    .child(said)
                                    .child(icon(Icon::Next).size(px(11.)).text_color(p.faint))
                                    .test_support()
                                    .into_any_element(),
                            },
                        )),
                ),
        )
        .child(waits_line(card_waits_id(id), waits, p))
        // A card with no session says no line of them: it unfolds with its first.
        .child(presence(
            ElementId::Name(format!("task-card-{id}-sessions-line").into()),
            pending || !task.sessions.is_empty(),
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
                                    .text_detail()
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
                        .mono_small()
                        .text_color(p.faint)
                        .reads(said.clone())
                        .child(said)
                        .test_support()
                })),
        ))
        .child(div().flex().flex_col().children(lines))
        .child(div().flex().flex_col().children(held))
        .child(proof)
        .child(reason)
        .child(handoff_said)
        .child(handoff_text);
    hoverable(card, move |d, t| d.border_color(mix(p.line, p.line2, t))).into_any_element()
}

/// A ticket, a pull request or a watch of the task, its row on the card: a ticket and a pull
/// request are links when their page is known.
fn held_row(id: u64, held: &Held, shell: WeakEntity<Shell>, p: Palette) -> AnyElement {
    let row = || {
        div()
            .pt(space::XS)
            .flex()
            .items_center()
            .gap(space::XS)
            .text_detail()
            .text_color(p.mute)
    };
    match held {
        Held::Ref(one) if !one.ticket => row()
            .child(words::TASK_PULL)
            .child(link(
                card_pull_id(id, &one.said),
                SharedString::from(one.said.clone()),
                one.url.clone(),
                shell,
                p,
            ))
            .into_any_element(),
        Held::Ref(one) => row()
            .id(card_ticket_id(id, &one.said))
            .role(Role::Group)
            .aria_label(SharedString::from(format!(
                "{} {}",
                words::TASK_TICKET,
                one.said
            )))
            .child(words::TASK_TICKET)
            .child(link(
                ElementId::Name(format!("task-card-{id}-ticket-{}-link", one.said).into()),
                SharedString::from(one.said.clone()),
                one.url.clone(),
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
    fn a_task_s_pull_request_opens_its_link_or_its_session_s() {
        // As a daemon of before says it: what the bot gave alone.
        let task = Task::of(&serde_json::json!({"id": 1, "title": "Fix",
            "pulls": ["#12", "https://github.com/acme/app/pull/7", "#3"],
            "sessions": [{"id": "s1", "title": "Login", "state": "idle", "pull_request":
                {"key": "#12", "state": "open", "url": "https://forge.example/pull/12"}}]}));
        let read: Vec<(&str, Option<&str>)> = task
            .refs
            .iter()
            .map(|one| (one.said.as_str(), one.url.as_deref()))
            .collect();
        assert_eq!(
            read,
            [
                ("#12", Some("https://forge.example/pull/12")),
                ("#7", Some("https://github.com/acme/app/pull/7")),
                ("#3", None),
            ]
        );
    }

    #[test]
    fn a_title_loses_the_key_of_the_ticket_its_task_holds() {
        let short = |title: &str, tickets: &[&str]| {
            let task = serde_json::json!({"id": 1, "title": title, "tickets": tickets});
            Task::of(&task).short_title().to_owned()
        };
        for title in ["SHOP-12 – Ship it", "SHOP-12 - Ship it", "shop-12: Ship it"] {
            assert_eq!(short(title, &["SHOP-12"]), "Ship it");
        }
        assert_eq!(short("#5: Ship it", &["#5"]), "Ship it");
        for (title, held) in [
            // Not a ticket of its, not at its head, no separator, nothing left.
            ("SHOP-12 – Ship it", "SHOP-13"),
            ("Ship SHOP-12 – now", "SHOP-12"),
            ("SHOP-123 – Ship it", "SHOP-12"),
            ("SHOP-12 ships", "SHOP-12"),
            ("SHOP-12 – ", "SHOP-12"),
            ("é – Ship it", "SHOP-12"),
        ] {
            assert_eq!(short(title, &[held]), title.trim());
        }
    }

    #[test]
    fn a_task_proved_by_a_link_before_kept_files_reads_as_it_did() {
        // As a daemon of 0.7.2 says it: no `proof_file`.
        let link = "https://forge.example/pull/7";
        let before = Task::of(&serde_json::json!({"id": 1, "bot": "b1", "title": "Fix",
            "state": "done", "proof": link, "reason": null}));
        assert_eq!(before.proof.as_deref(), Some(link));
        assert_eq!(before.proof_file, None);
        let kept = Task::of(&serde_json::json!({"id": 1, "bot": "b1", "title": "Draw",
            "state": "done", "proof": "logo.svg",
            "proof_file": {"shown": 12, "name": "logo.svg"}}));
        assert_eq!(kept.bot, "b1");
        assert_eq!(kept.proof_file, Some((12, "logo.svg".into())));
    }

    #[test]
    fn a_task_of_a_daemon_of_before_waits_for_nobody() {
        let before = Task::of(&serde_json::json!({"id": 1, "title": "Fix",
            "state": "in_progress"}));
        assert_eq!((before.group(), before.waits_said()), (2, None));
        let mut waits = Task::of(&serde_json::json!({"id": 1, "title": "Fix",
            "state": "in_progress",
            "waits_for": {"by": ["Maya"], "why": "review of #12", "since": 7}}));
        assert_eq!(
            waits.waits_said().as_deref(),
            Some("Waits for Maya · review of #12")
        );
        // The user comes first.
        waits.state = "waiting_for_you".into();
        assert_eq!((waits.group(), waits.waits_said()), (0, None));
    }

    #[test]
    fn a_task_reads_its_tickets_pull_requests_and_watches() {
        let task = Task::of(&serde_json::json!({"id": 1, "title": "Admin dashboards",
            "tickets": ["ABC-12", "ABC-13"], "pulls": ["#7"],
            "watches": [{"id": "sub-1", "source": "tickets", "named": "ticket ABC-12"}]}));
        assert_eq!(refs_said(&task.refs), "ABC-12, ABC-13, #7");
        assert_eq!(
            task.watches,
            [Watch {
                id: "sub-1".into(),
                named: "ticket ABC-12".into(),
                project: None,
                kind: None,
                key: None,
            }]
        );
    }
}
