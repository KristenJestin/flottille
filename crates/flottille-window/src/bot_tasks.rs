//! A bot's tasks in the window (`docs/bots.md`, "Its tasks"): the light list of its open tasks at
//! the top of its conversation, each with its sessions folded under it, which shows nothing at all
//! when there is none; the task's card in the conversation, drawn from the task as it is now, so
//! that it updates in place; and the task history of its "⋯". The user reads them and never
//! manages one.

use std::collections::HashSet;

use gpui_design_system::color::mix;
use gpui_design_system::{
    Icon, Item, Listing, Palette, Skeleton, awaiting, changing, hoverable, icon, palette, presence,
    presence_of, space, turning,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Context, ElementId, InteractiveElement, IntoElement, ParentElement, Render,
    SharedString, StatefulInteractiveElement as _, Styled, TestSupportExt as _, Transformation,
    WeakEntity, Window, div, px, radians,
};
use serde_json::Value;

use crate::shell::Shell;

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
}

/// A task of the bot's.
#[derive(Clone, Debug, PartialEq)]
pub struct Task {
    pub id: u64,
    pub title: String,
    /// `to_do`, `in_progress`, `waiting_for_you`, `done` or `dropped`.
    pub state: String,
    pub sessions: Vec<TaskSession>,
    pub pull: Option<String>,
    pub ticket: Option<String>,
    pub proof: Option<String>,
    pub reason: Option<String>,
    /// The days it had not moved when its bot was last woken for it, while it still has not.
    pub stuck_days: Option<u64>,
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
    fn of(value: &Value) -> TaskSession {
        let pull = &value["pull_request"];
        TaskSession {
            id: value["id"].as_str().unwrap_or_default().to_owned(),
            title: value["title"].as_str().unwrap_or_default().to_owned(),
            state: value["state"].as_str().unwrap_or("unknown").to_owned(),
            machine: text_of(&value["machine"]),
            // The subject names it by its key (`#12`), as a session's row does.
            pull: text_of(&pull["key"]).map(|key| {
                match pull["state"].as_str().filter(|state| !state.is_empty()) {
                    Some(state) => format!("{key} {state}"),
                    None => key,
                }
            }),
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
            pull: text_of(&value["pull"]),
            ticket: text_of(&value["ticket"]),
            proof: text_of(&value["proof"]),
            reason: text_of(&value["reason"]),
            stuck_days: value["stuck_days"].as_u64(),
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

/// A task's state as the window says it.
pub fn state_said(state: &str) -> &'static str {
    match state {
        "in_progress" => "In progress",
        "waiting_for_you" => "Waiting for you",
        "done" => "Done",
        "dropped" => "Dropped",
        _ => "To do",
    }
}

/// A session's state as a task's line says it.
pub fn session_said(state: &str) -> &'static str {
    match state {
        "starting" => "starting",
        "working" => "working",
        "idle" => "at rest",
        "ended" => "ended",
        "failed" => "failed",
        _ => "unknown",
    }
}

/// The line of a card that counts its sessions: `Sessions · 2 launched · 2 running`.
pub fn sessions_line(sessions: &[TaskSession]) -> String {
    let running = sessions.iter().filter(|s| s.running()).count();
    let ended = sessions.iter().filter(|s| s.state == "ended").count();
    let failed = sessions.iter().filter(|s| s.state == "failed").count();
    let mut line = format!("Sessions · {} launched · {running} running", sessions.len());
    if ended > 0 {
        line.push_str(&format!(" · {ended} ended"));
    }
    if failed > 0 {
        line.push_str(&format!(" · {failed} failed"));
    }
    line
}

/// What a session's line says after its title: its state, its machine, its pull request.
fn session_facts(session: &TaskSession) -> String {
    let mut facts = session_said(&session.state).to_owned();
    if let Some(machine) = &session.machine {
        facts.push_str(&format!(" · on {machine}"));
    }
    if let Some(pull) = &session.pull {
        facts.push_str(&format!(" · pull request {pull}"));
    }
    facts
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
    let row = div()
        .id(id.clone())
        .flex()
        .items_center()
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
                .min_w_0()
                .overflow_hidden()
                .whitespace_nowrap()
                .text_ellipsis()
                .child(title),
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
        .on_click(move |_, window, cx| {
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
            let state = SharedString::from(state_said(&task.state));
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
                .on_click(move |_, _, cx| {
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
                div()
                    .pl(px(11.) + space::SM + space::SM)
                    .pb(space::XS)
                    .child(changing(task_stuck_fade_id(id), stuck, move |stuck| {
                        div()
                            .id(task_stuck_id(id))
                            .text_size(px(12.))
                            .text_color(p.faint)
                            .aria_label(stuck.clone())
                            .child(stuck)
                            .test_support()
                            .into_any_element()
                    })),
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
                .flex()
                .flex_col()
                .children(items)
                .test_support(),
        )
    }
}

/// A task's card in the bot's conversation, drawn from the task as it is now: its title, its
/// state, its sessions with their states (each a link to its page), its pull request, its proof or
/// its reason. Each line that changes cross-fades; a session attached unfolds into it.
pub fn card(
    task: Option<&Task>,
    title: &str,
    sessions: &mut Listing<TaskSession>,
    shell: WeakEntity<Shell>,
    machine: Option<String>,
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
        pull: None,
        ticket: None,
        proof: None,
        reason: None,
        stuck_days: None,
    });
    sessions.sync(
        task.sessions
            .iter()
            .map(|session| (session.id.clone(), session.clone())),
        now,
        reduce,
    );
    let state = SharedString::from(state_said(&task.state));
    let colour = state_colour(&task.state, &p);
    let counted = SharedString::from(sessions_line(&task.sessions));
    let lines: Vec<AnyElement> = sessions
        .rows()
        .map(|row| {
            Item::new(
                ElementId::Name(format!("task-card-{id}-item-{}", row.key).into()),
                row.placement,
                session_link(
                    card_session_id(id, row.key),
                    row.value,
                    shell.clone(),
                    machine.clone(),
                    p,
                ),
            )
            .into_any_element()
        })
        .collect();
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
                    .aria_label(said.clone())
                    .child(said)
                    .test_support()
                    .into_any_element()
            },
        )
    };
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
        .aria_label(SharedString::from(format!("Task {}", task.title)))
        .child(
            div()
                .flex()
                .items_center()
                .gap(space::SM)
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_size(px(13.5))
                        .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                        .child(changing(
                            card_title_fade_id(id),
                            SharedString::from(task.title.clone()),
                            |title| div().child(title).into_any_element(),
                        )),
                )
                .child(awaiting(
                    ElementId::Name(format!("task-card-{id}-state-awaiting").into()),
                    pending,
                    Skeleton::new(card_state_pending_id(id))
                        .w(px(64.))
                        .h(px(12.)),
                    changing(card_state_fade_id(id), state, move |state| {
                        div()
                            .id(card_state_id(id))
                            .flex_none()
                            .text_size(px(12.))
                            .text_color(colour)
                            .aria_label(state.clone())
                            .child(state)
                            .test_support()
                            .into_any_element()
                    }),
                )),
        )
        .child(awaiting(
            ElementId::Name(format!("task-card-{id}-sessions-awaiting").into()),
            pending,
            div().pt(space::SM).child(
                Skeleton::new(ElementId::Name(
                    format!("task-card-{id}-sessions-pending").into(),
                ))
                .w(px(180.))
                .h(px(12.)),
            ),
            changing(
                ElementId::NamedChild(std::sync::Arc::new(card_sessions_id(id)), "fade".into()),
                counted,
                move |counted| {
                    div()
                        .id(card_sessions_id(id))
                        .pt(space::SM)
                        .text_size(px(12.))
                        .text_color(p.faint)
                        .aria_label(counted.clone())
                        .child(counted)
                        .test_support()
                        .into_any_element()
                },
            ),
        ))
        .child(div().flex().flex_col().children(lines))
        .child(fact("pull", "Pull request", task.pull.clone()))
        .child(fact("ticket", "Ticket", task.ticket.clone()))
        .child(fact("proof", "Done:", task.proof.clone()))
        .child(fact("reason", "Dropped:", task.reason.clone()))
        .test_support()
        .into_any_element()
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
                        .aria_label(label)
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
