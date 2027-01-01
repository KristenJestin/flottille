//! The commands the agents run, as the window shows them: the rail's Runs section (every command
//! of the session's tree, running ones first, the last ended ones in sight and the older ones
//! behind one folded row), the panel that follows one's output live, and the one compact line a
//! command's result is in the conversation.
//!
//! What a program wrote is drawn as the daemon gave it (masked): its colours (`ESC [ … m`) turned
//! into the palette's, every other escape sequence dropped (`flottille_core::ansi`). The stored
//! output is untouched.

use crate::a11y::Told as _;
use crate::design::{Scale as _, line_of, radius, size_of, step, steps};
use crate::glyphs;
use crate::sentences::say;
use crate::state::{AgentState, StateIcon, Status};
use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::f32::consts::FRAC_PI_2;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use flottille_core::ansi;
use gpui_design_system::TextStep;
use gpui_design_system::color::mix;
use gpui_design_system::motion::{MODAL, Motion, PANEL, SWAP_FROM};
use gpui_design_system::{
    Button, Group, Icon, Item, Listing, Menu, Palette, Skeleton, Toast, Type, awaiting, changing,
    fade, fold_frame, hoverable, icon, palette, presence, space, tipped, tipped_when_cut, toast,
    turning,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, AppContext as _, ClickEvent, Context, ElementId, Entity, FocusHandle,
    HighlightStyle, Hsla, InteractiveElement, IntoElement, ParentElement, Pixels, Render,
    ScrollHandle, SharedString, StatefulInteractiveElement, Styled, StyledText, Task,
    TestSupportExt as _, Transformation, WeakEntity, Window, div, px, radians,
};
use serde_json::Value;

use crate::conversation::{CommandCard, Ending, Stopper};
use crate::services::ServicesPage;
use crate::session::{SessionPage, THE_CONVERSATION, seconds};
use crate::shell::now_ms;
use crate::tasks::{ProjectTasks, TaskInfo};
use crate::tunnels::TunnelLines;

/// Where a list of commands and its panel are: a session's rail, a project page, which lists
/// the tasks the user ran there, or the services page, which shows a service's run.
#[derive(Clone)]
pub enum Owner {
    Session(WeakEntity<SessionPage>),
    Project(WeakEntity<ProjectTasks>),
    Services(WeakEntity<ServicesPage>),
}

impl From<WeakEntity<ServicesPage>> for Owner {
    fn from(page: WeakEntity<ServicesPage>) -> Self {
        Owner::Services(page)
    }
}

impl From<WeakEntity<SessionPage>> for Owner {
    fn from(page: WeakEntity<SessionPage>) -> Self {
        Owner::Session(page)
    }
}

impl From<WeakEntity<ProjectTasks>> for Owner {
    fn from(tasks: WeakEntity<ProjectTasks>) -> Self {
        Owner::Project(tasks)
    }
}

/// How long the refusal of a changed task's restart is on screen before a Restart is taken as the
/// answer of who read it.
const READ_AFTER: Duration = Duration::from_secs(1);

/// The restart refused since its task changed, whose toast says the line it has now.
pub(crate) struct ChangedRestart {
    pub run: String,
    /// What the next Restart of the run quotes.
    pub read: String,
    /// When its toast came.
    pub at: Instant,
}

impl ChangedRestart {
    /// What a Restart of `run` at `now` quotes: nothing for a click that came too soon to be an
    /// answer, or that is one of a double-click (`repeated`).
    pub fn quoted(self, run: &str, repeated: bool, now: Instant) -> Option<String> {
        let read = !repeated && now.duration_since(self.at) >= READ_AFTER;
        (read && self.run == run).then_some(self.read)
    }
}

impl Owner {
    fn open(&self, run: &str, cx: &mut App) {
        match self {
            Owner::Session(page) => page.update(cx, |page, cx| page.open_command(run, cx)).ok(),
            Owner::Project(tasks) => tasks
                .update(cx, |tasks, cx| tasks.open_command(run, cx))
                .ok(),
            Owner::Services(page) => page.update(cx, |page, cx| page.open_run(run, cx)).ok(),
        };
    }

    fn close(&self, cx: &mut App) {
        match self {
            Owner::Session(page) => page.update(cx, |page, cx| page.close_command(cx)).ok(),
            Owner::Project(tasks) => tasks.update(cx, |tasks, cx| tasks.close_command(cx)).ok(),
            Owner::Services(page) => page.update(cx, |page, cx| page.close_output(cx)).ok(),
        };
    }

    fn stop(&self, run: &str, cx: &mut App) {
        match self {
            Owner::Session(page) => page.update(cx, |page, cx| page.stop_command(run, cx)).ok(),
            Owner::Project(tasks) => tasks
                .update(cx, |tasks, cx| tasks.stop_command(run, cx))
                .ok(),
            Owner::Services(page) => page.update(cx, |page, cx| page.stop_run(run, cx)).ok(),
        };
    }

    /// `repeated`: the click is the second of a double-click, or a later one.
    fn restart(&self, run: &str, repeated: bool, cx: &mut App) {
        match self {
            Owner::Session(page) => page
                .update(cx, |page, cx| page.restart_command(run, repeated, cx))
                .ok(),
            Owner::Project(tasks) => tasks
                .update(cx, |tasks, cx| tasks.restart_command(run, repeated, cx))
                .ok(),
            Owner::Services(page) => page.update(cx, |page, cx| page.start_run(run, cx)).ok(),
        };
    }

    /// The user runs a project's task from the list: a session's page runs it in its place, the
    /// values of its parameters asked first.
    fn run_task(&self, task: &TaskInfo, window: &mut Window, cx: &mut App) {
        if let Owner::Session(page) = self {
            page.update(cx, |page, cx| page.run_task(task, window, cx))
                .ok();
        }
    }

    /// Shows the conversation of the agent that started a run: a session's page does.
    fn show_agent(&self, agent: &str, window: &mut Window, cx: &mut App) {
        if let Owner::Session(page) = self {
            page.update(cx, |page, cx| page.show_agent(agent, window, cx))
                .ok();
        }
    }
}

/// A command of the session, as `run.list` gives it.
#[derive(Clone, Debug, PartialEq)]
pub struct CommandRow {
    pub run: String,
    /// The agent that started it; empty for a task the user ran.
    pub agent: String,
    /// The task it runs, none for a line of the agent's.
    pub name: Option<String>,
    /// The workspace it runs in, none for the project folder.
    pub workspace: Option<String>,
    pub line: String,
    /// `running`, `exited`, `stopped` or `interrupted`.
    pub state: String,
    pub exit_code: Option<i32>,
    pub signal: Option<i32>,
    pub started_at: u64,
    pub ended_at: Option<u64>,
    /// The last line of its output with something on it, as the program wrote it.
    pub last_line: String,
    /// The last lines of its output, as the program wrote them: what the card of its result
    /// shows, while it runs as once it ended.
    pub tail: Vec<String>,
    /// A step of a workspace's setup, not a command: the daemon starts it, nobody stops it from
    /// here, and its end is `done` or `failed`.
    pub step: bool,
    /// `starting`, `ready` or `missed` for a task that says when it is ready; none otherwise.
    pub ready: Option<String>,
    /// Where it answers, as its task says.
    pub url: Option<String>,
    /// A service's run: the daemon's, of no agent and no project; `name` is the service's.
    pub service: bool,
    /// The services it needs that stopped while it runs.
    pub needs_stopped: Vec<String>,
    /// Who stopped it, for one stopped or interrupted (`agent`, `user`, `session`, `workspace`,
    /// `daemon`).
    pub stopped_by: Option<String>,
    /// A command of the conversation the user ran (#2140): `agent`'s run, started by the user.
    pub by_user: bool,
    /// The block of a message it was run from, by the window's name for it (`run_block.rs`), and
    /// how many of the block's commands were started.
    pub block: Option<String>,
    pub begun: usize,
}

/// The lines of a running command's output its row keeps, as `run.list` gives them.
pub const TAIL_LINES: usize = 20;
/// What a line of them keeps, in characters.
const LINE_CHARS: usize = 300;

/// What the drawer follows: a command, or a step of a workspace's setup.
#[derive(Clone, Debug, PartialEq)]
pub enum Watch {
    Run(String),
    Step { workspace: String, position: u32 },
}

impl Watch {
    /// The key the drawer holds it under.
    pub fn key(&self) -> String {
        match self {
            Watch::Run(run) => run.clone(),
            Watch::Step {
                workspace,
                position,
            } => format!("step:{workspace}:{position}"),
        }
    }
}

impl CommandRow {
    pub fn of(value: &Value) -> CommandRow {
        let text = |key: &str| value[key].as_str().unwrap_or_default().to_owned();
        CommandRow {
            run: text("run"),
            agent: text("agent"),
            name: value["name"].as_str().map(str::to_owned),
            workspace: value["workspace"].as_str().map(str::to_owned),
            line: text("line"),
            state: text("state"),
            exit_code: value["exit_code"].as_i64().map(|code| code as i32),
            signal: value["signal"].as_i64().map(|signal| signal as i32),
            started_at: value["started_at"].as_u64().unwrap_or(0),
            ended_at: value["ended_at"].as_u64(),
            last_line: text("last_line"),
            tail: value["tail"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|line| line.as_str().map(str::to_owned))
                .collect(),
            step: false,
            ready: value["ready"].as_str().map(str::to_owned),
            url: value["url"].as_str().map(str::to_owned),
            service: value["project"] == "" && value["agent"] == "",
            needs_stopped: value["needs_stopped"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|name| name.as_str().map(str::to_owned))
                .collect(),
            stopped_by: value["stopped_by"].as_str().map(str::to_owned),
            by_user: value["by_user"] == true,
            block: value["block"].as_str().map(str::to_owned),
            begun: value["begun"].as_u64().unwrap_or(1) as usize,
        }
    }

    /// A step of a setup as `workspace.step_output` gives it, held under `key`.
    pub fn of_step(value: &Value, key: &str) -> CommandRow {
        let place = match value["repository"].as_str() {
            Some(repository) => format!(
                "{} · {repository}",
                value["workspace"].as_str().unwrap_or_default()
            ),
            None => value["workspace"].as_str().unwrap_or_default().to_owned(),
        };
        let (state, exit_code) = match value["state"].as_str() {
            Some("running") => ("running", None),
            Some("failed") => ("exited", Some(1)),
            _ => ("exited", Some(0)),
        };
        CommandRow {
            run: key.to_owned(),
            agent: String::new(),
            name: None,
            workspace: Some(place),
            line: value["line"].as_str().unwrap_or_default().to_owned(),
            state: state.to_owned(),
            exit_code,
            signal: None,
            started_at: value["started_at"].as_u64().unwrap_or(0),
            ended_at: value["ended_at"].as_u64(),
            last_line: String::new(),
            tail: Vec::new(),
            step: true,
            ready: None,
            url: None,
            service: false,
            needs_stopped: Vec::new(),
            stopped_by: None,
            by_user: false,
            block: None,
            begun: 1,
        }
    }

    pub fn running(&self) -> bool {
        self.state == "running"
    }

    /// Its last line and tail from the last lines of its output, as `run.list` gives them: whether
    /// they moved.
    pub fn follow(&mut self, output: &str) -> bool {
        let lines: Vec<&str> = output.trim_end().lines().collect();
        let from = lines.len().saturating_sub(TAIL_LINES);
        let cut = |line: &str| line.chars().take(LINE_CHARS).collect::<String>();
        let tail: Vec<String> = lines[from..].iter().map(|line| cut(line)).collect();
        let last_line = lines
            .iter()
            .rev()
            .find(|line| !line.trim().is_empty())
            .map_or_else(String::new, |line| cut(line.trim_end()));
        let moved = tail != self.tail || last_line != self.last_line;
        (self.tail, self.last_line) = (tail, last_line);
        moved
    }

    /// Whether the Runs list it: a run of one of the project's tasks (the daemon gives it its
    /// task's name), or a command of the conversation the user ran, which no card of a call shows;
    /// not a one-off line of the agent's (`run {"line": …}`).
    pub fn is_listed(&self) -> bool {
        self.name.is_some() || self.by_user
    }

    /// `starting`, `ready` or `down` while it runs, for a task that says when it is ready.
    pub fn readiness(&self) -> Option<&str> {
        self.ready
            .as_deref()
            .filter(|ready| self.running() && matches!(*ready, "starting" | "ready" | "down"))
    }

    /// Its address while it runs: a server's, which is shown in place of its last line.
    pub fn address(&self) -> Option<&str> {
        self.url.as_deref().filter(|_| self.running())
    }

    pub fn ending(&self) -> Ending {
        match (self.state.as_str(), self.exit_code, self.signal) {
            ("running", ..) => Ending::Running,
            ("exited", Some(code), _) => Ending::Exited(code),
            ("exited", None, signal) => Ending::Killed(signal.unwrap_or_default()),
            ("stopped", ..) => Ending::Stopped(Stopper::of(self.stopped_by.as_deref())),
            _ => Ending::Interrupted,
        }
    }

    /// How long it has run, or ran.
    pub fn elapsed_ms(&self, now: u64) -> u64 {
        self.ended_at.unwrap_or(now).saturating_sub(self.started_at)
    }
}

/// How many lines the window of the last lines slid by between two readings: the smallest shift
/// that leaves what stayed of `before` at the start of `after`.
pub(crate) fn slid(before: &[String], after: &[String]) -> usize {
    (0..=before.len())
        .find(|&shift| {
            let stayed = &before[shift..];
            after.len() >= stayed.len() && after[..stayed.len()] == *stayed
        })
        .unwrap_or(before.len())
}

/// A command's output: the last lines the daemon gave, as the program wrote them.
#[derive(Clone, Debug, PartialEq)]
pub struct CommandOutput {
    pub row: CommandRow,
    pub lines: Vec<String>,
    /// Lines before these were left out.
    pub earlier: bool,
}

impl CommandOutput {
    /// A step's output as `workspace.step_output` gives it, held under `key`.
    pub fn of_step(value: &Value, key: &str) -> CommandOutput {
        CommandOutput {
            row: CommandRow::of_step(value, key),
            ..CommandOutput::of(value)
        }
    }

    pub fn of(value: &Value) -> CommandOutput {
        CommandOutput {
            row: CommandRow::of(value),
            lines: value["output"]
                .as_str()
                .unwrap_or_default()
                .lines()
                .map(str::to_owned)
                .collect(),
            earlier: value["earlier"] == true,
        }
    }
}

/// What a command's ending is drawn with: its mark, its ink and its words. The shape says it as
/// well as the colour.
pub fn mark_of(ending: Ending, p: &Palette) -> (Icon, Hsla, String) {
    let (mark, ink) = match ending {
        Ending::Running => (glyphs::RUNS, p.run),
        Ending::Exited(0) => (Icon::Check, p.ok),
        Ending::Exited(_) | Ending::Killed(_) => (glyphs::FAILED, p.fail),
        Ending::Stopped(_) | Ending::Interrupted => (glyphs::RESTS, p.faint),
    };
    (mark, ink, ending.said())
}

/// A colour of a program's output, in the palette: the ink of the state it stands for.
pub(crate) fn ink(color: ansi::Color, p: &Palette) -> Hsla {
    match (color.index, color.bright) {
        (0, _) => p.faint,
        (1, _) => p.fail,
        (2, _) => p.ok,
        (3, _) => p.wait_ink(),
        (4, _) => p.run,
        (5, _) => mix(p.run, p.fail, 0.5),
        (6, _) => mix(p.run, p.ok, 0.5),
        (_, true) => p.text,
        _ => p.mute,
    }
}

/// A line of output with its colours, on one line: the text is `base`, its colours the palette's.
/// What it says without them is its label.
pub fn coloured_line(id: ElementId, text: &str, base: Hsla, p: &Palette) -> impl IntoElement {
    let spans = ansi::spans(text);
    let plain: String = spans.iter().map(|span| span.text.as_str()).collect();
    // `flex_none`: in a column of fixed height a line that may shrink (it clips its overflow)
    // is squeezed onto the ones around it once the output is longer than the column.
    div()
        .id(id)
        .flex()
        .flex_none()
        .mono_small()
        .text_color(base)
        .whitespace_nowrap()
        .overflow_hidden()
        .reads(SharedString::from(plain))
        .children(spans.into_iter().map(|span| {
            div()
                .flex_none()
                .when_some(span.color, |d, color| d.text_color(ink(color, p)))
                .when(span.bold, |d| d.semibold())
                .child(SharedString::from(span.text))
        }))
        .test_support()
}

/// The words of a line of output with their colours, on as many lines as they need, and what they
/// say without them.
pub(crate) fn coloured_words(text: &str, p: &Palette) -> (SharedString, StyledText) {
    let mut plain = String::new();
    let mut marks = Vec::new();
    for span in ansi::spans(text) {
        let from = plain.len();
        plain.push_str(&span.text);
        let style = HighlightStyle {
            color: span.color.map(|color| ink(color, p)),
            font_weight: span.bold.then_some(gpui_kit::FontWeight::SEMIBOLD),
            ..HighlightStyle::default()
        };
        marks.push((from..plain.len(), style));
    }
    let plain = SharedString::from(plain);
    (plain.clone(), StyledText::new(plain).with_highlights(marks))
}

/// A command's result in the conversation, as one compact line: an icon, the line, how it ended
/// (a colour and a shape) and how long it took. The output is not here: a click opens it in the
/// panel the rail opens. `at` makes the ids.
pub fn card(
    card: &CommandCard,
    at: usize,
    open: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    cx: &App,
) -> AnyElement {
    let p = palette(cx);
    let (mark, color, said) = mark_of(card.ending, &p);
    let id = |part: &str| ElementId::Name(format!("command-{part}-{at}").into());
    let did = match card.ending {
        Ending::Running => say!("steps.ran.going", what = '\u{1}'),
        _ => say!("steps.ran.done", what = '\u{1}'),
    };
    let (before, after) = did.split_once('\u{1}').unwrap_or((&did, ""));
    let words = |said: &str| {
        let said = SharedString::from(said.trim().to_owned());
        (!said.is_empty()).then(|| div().flex_none().child(said))
    };
    let line = div()
        .id(id("card"))
        .aria_label(SharedString::from(card.line.clone()))
        .w_full()
        .min_h(steps::LINE)
        .flex()
        .items_center()
        .gap(step::SNUG)
        .px(space::SM)
        .rounded(radius::CONTROL)
        .text_interface()
        .cursor_pointer()
        .presses(open)
        .child(
            div()
                .flex_none()
                .w(steps::ICON)
                .child(icon(Icon::Play).size(steps::ICON).text_color(p.faint)),
        )
        // The line is code: the words around it are the sentence's.
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .items_center()
                .gap(step::TIGHT)
                .children(words(before))
                .child(
                    div()
                        .id(id("line"))
                        .min_w_0()
                        .mono_code()
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .text_ellipsis()
                        .noted(SharedString::from(card.line.clone()))
                        .child(SharedString::from(card.line.clone()))
                        .test_support(),
                )
                .children(words(after)),
        )
        .children(card.allowed_by.as_ref().map(|by| {
            div()
                .id(id("allowed"))
                .flex_none()
                .text_small()
                .text_color(p.faint)
                .child(SharedString::from(format!("allowed by {by}")))
                .test_support()
        }))
        .child(
            div()
                .id(id("exit"))
                .flex_none()
                .flex()
                .items_center()
                .gap(space::XS)
                .mono_small()
                .text_color(color)
                .reads(SharedString::from(said.clone()))
                .child(icon(mark).size(px(12.)).text_color(color))
                // From running to how it ended, and who stopped it: the words cross-fade.
                .child(changing(id("exit-said"), said, |said| {
                    div().child(said).into_any_element()
                }))
                .test_support(),
        )
        .children(card.seconds.map(|seconds_taken| {
            div()
                .id(id("seconds"))
                .flex_none()
                .mono_small()
                .text_color(p.faint)
                .child(SharedString::from(seconds((seconds_taken * 1000.) as u64)))
                .test_support()
        }))
        // Its output opens in the panel at the right, not under it.
        .child(
            div()
                .flex_none()
                .w(steps::CHEVRON)
                .child(icon(Icon::Next).size(steps::CHEVRON).text_color(p.faint)),
        );
    hoverable(line, move |d, t| {
        d.bg(p.hover.opacity(t)).text_color(mix(p.mute, p.text, t))
    })
    .into_any_element()
}

/// The finished runs that stay listed under the running ones, the latest first.
pub const KEPT_ENDED: usize = 5;

/// The rail's runs, sorted: what is listed.
#[derive(Debug, PartialEq)]
pub struct Arranged<'a> {
    /// Running first, in the order the daemon lists them.
    pub running: Vec<&'a CommandRow>,
    /// Then the last [`KEPT_ENDED`] to have finished, the latest first.
    pub kept: Vec<&'a CommandRow>,
}

/// The machine of each run a page read from another machine than its own, by the run's id
/// (`None`: this machine, for a page of another one).
pub type Machines = HashMap<String, Option<String>>;

/// Opens the address of `run`: on `machine` when the run was read from another machine than the
/// page's (#1907), else on the machine in front, which the page shows.
fn open_run_address(run: &str, machine: Option<&Option<String>>, url: &str, cx: &mut App) {
    match machine {
        Some(machine) => crate::tunnels::open_address_on(machine.clone(), url, cx),
        None => crate::tunnels::open_address(Some(run), url, cx),
    }
}

/// Sorts the task runs of the section: the running ones, then the last ones to have finished.
pub fn arrange(rows: &[CommandRow]) -> Arranged<'_> {
    arrange_of(rows, None, &HashMap::new())
}

/// [`arrange`] for the runs `agent` started, the user's, and those of the agents under it
/// (#1887), which `parents` says (each agent's parent, a led session's its pilot), its own and
/// the user's first; for every one when no agent is given. A one-off line of the agent's is left out: its card
/// in the conversation is where it is seen.
pub fn arrange_of<'a>(
    rows: &'a [CommandRow],
    agent: Option<&str>,
    parents: &HashMap<String, String>,
) -> Arranged<'a> {
    let own = |row: &CommandRow| row.agent.is_empty() || agent.is_none_or(|a| row.agent == a);
    let under = |row: &CommandRow| {
        let Some(agent) = agent else { return true };
        let mut at = row.agent.as_str();
        // Bounded by the tree's size: a loop in what the tree said ends it.
        for _ in 0..=parents.len() {
            match parents.get(at) {
                Some(parent) if parent == agent => return true,
                Some(parent) => at = parent,
                None => return false,
            }
        }
        false
    };
    let mine = |row: &&CommandRow| row.is_listed() && (own(row) || under(row));
    let mut running: Vec<&CommandRow> = rows
        .iter()
        .filter(mine)
        .filter(|row| row.running())
        .collect();
    let mut ended: Vec<&CommandRow> = rows
        .iter()
        .filter(mine)
        .filter(|row| !row.running())
        .collect();
    let ended_at = |row: &CommandRow| row.ended_at.unwrap_or(row.started_at);
    ended.sort_by_key(|row| std::cmp::Reverse((ended_at(row), row.started_at)));
    ended.truncate(KEPT_ENDED);
    // The session's own runs stay first; the sort is stable, so each part keeps its order.
    running.sort_by_key(|row| !own(row));
    ended.sort_by_key(|row| !own(row));
    Arranged {
        running,
        kept: ended,
    }
}

/// How far the children behind a folded "N ended" row are unfolded: they stay drawn until the
/// fold ends.
pub(crate) struct EndedFold {
    pub motion: Motion,
    /// The children's height, measured while they are drawn.
    pub height: Rc<Cell<Pixels>>,
}

impl EndedFold {
    pub fn new() -> Self {
        Self {
            motion: Motion::settled(0.0),
            height: Rc::new(Cell::new(px(0.))),
        }
    }

    /// A fold that already is open or folded, with nothing moving.
    pub fn at(open: bool) -> Self {
        Self {
            motion: Motion::settled(if open { 1.0 } else { 0.0 }),
            ..Self::new()
        }
    }

    /// Unfolds or folds over [`PANEL`].
    pub fn animate(&mut self, open: bool, now: Instant, reduce: bool) {
        self.motion
            .animate(if open { 1.0 } else { 0.0 }, PANEL, now, reduce);
    }
}

/// The row that gathers what ended, under the Agents' and under the runs: a chevron that turns
/// as its level folds, and `label`, which `said` names.
pub(crate) fn ended_row(
    id: ElementId,
    said: SharedString,
    label: impl IntoElement,
    open: bool,
    turn: f32,
    p: Palette,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    let row = div()
        .id(id)
        .aria_expanded(open)
        .aria_label(said)
        .h(px(28.))
        .flex()
        .items_center()
        .gap(space::SM)
        .px(space::SM)
        .rounded(radius::CONTROL)
        .cursor_pointer()
        .text_detail()
        .child(
            icon(Icon::Chevron)
                .size(px(11.))
                .text_color(p.faint)
                .with_transformation(Transformation::rotate(radians(-FRAC_PI_2 * (1.0 - turn)))),
        )
        .child(label)
        .presses(on_click);
    hoverable(row, move |d, t| {
        d.bg(p.hover.opacity(t)).text_color(mix(p.faint, p.text, t))
    })
}

/// Who started a command: the task, then the agent as `names` calls it, or the user. The root
/// agent is not named: its conversation is the page the rail is on, so the name says nothing.
fn who(row: &CommandRow, names: &HashMap<String, String>) -> Option<String> {
    // A server that says when it is ready says that instead of who started it. Its green dot
    // says it is ready, so only a server still starting says so here. One of another agent of
    // the tree, a child or a session it leads, still says whose it is (#1887).
    if let (Some(name), Some(ready)) = (&row.name, row.readiness()) {
        let said = match ready {
            "ready" => format!("task {name}"),
            ready => format!("task {name} · {ready}"),
        };
        return Some(
            match names.get(&row.agent).filter(|by| *by != THE_CONVERSATION) {
                Some(by) => format!("{said} · {by}"),
                None => said,
            },
        );
    }
    if row.by_user {
        let of = names.get(&row.agent).filter(|by| *by != THE_CONVERSATION);
        return Some(of.map_or_else(|| "you".to_owned(), |by| format!("you · {by}")));
    }
    let agent = match row.agent.as_str() {
        "" => Some("you".to_owned()),
        agent => names
            .get(agent)
            .cloned()
            .or_else(|| Some(format!("agent {agent}"))),
    }
    .filter(|name| name != THE_CONVERSATION);
    match (&row.name, agent) {
        (Some(name), Some(agent)) => Some(format!("task {name} · {agent}")),
        (Some(name), None) => Some(format!("task {name}")),
        (None, agent) => agent,
    }
}

/// A command's mark: a spinner while it runs, else the icon of how it ended, in a 16 px box. A
/// server that says when it is ready crossfades from its spinner to a solid dot once it is.
fn run_mark(
    id: ElementId,
    dot: ElementId,
    row: &CommandRow,
    spinner: Option<AnyElement>,
    p: &Palette,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let (mark, color, said) = mark_of(row.ending(), p);
    if let Some(readiness) = row.readiness() {
        // Where no spinner turns (the drawer), the running mark stands for it.
        let spinner = spinner.unwrap_or_else(|| {
            icon(glyphs::RUNS)
                .size(px(12.))
                .text_color(p.run)
                .into_any_element()
        });
        return ready_mark(
            id,
            dot,
            Readied::of(readiness),
            Some(spinner),
            p,
            window,
            cx,
        );
    }
    div()
        .id(id)
        .flex_none()
        .w(px(16.))
        .h(px(18.))
        .flex()
        .items_center()
        .justify_center()
        .reads(SharedString::from(said))
        .map(|d| match spinner.filter(|_| row.running()) {
            Some(spinner) => d.child(spinner),
            None => d.child(icon(mark).size(px(12.)).text_color(color)),
        })
        .test_support()
        .into_any_element()
}

/// Where a server that says when it is ready is.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Readied {
    Starting,
    Ready,
    /// It was ready and stopped answering, its process still running.
    Down,
}

impl Readied {
    /// From a run's `ready`: `starting`, `ready` or `down`.
    pub fn of(readiness: &str) -> Readied {
        match readiness {
            "ready" => Readied::Ready,
            "down" => Readied::Down,
            _ => Readied::Starting,
        }
    }
}

/// The mark of a server that says when it is ready: its spinner while it starts, then a solid dot
/// of the ok colour, the one fading into the other over `PANEL`; a server that is down has the
/// error dot of a run that failed, which grows and fades in over the ok one, and away when it is
/// ready again. Its label says which; the dot is the element `dot` once it shows, the error dot
/// `<dot>-down`.
pub fn ready_mark(
    id: ElementId,
    dot: ElementId,
    readied: Readied,
    spinner: Option<AnyElement>,
    p: &Palette,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let t = fade(
        ElementId::NamedChild(Arc::new(id.clone()), "ready".into()),
        readied != Readied::Starting,
        PANEL,
        window,
        cx,
    );
    let down = fade(
        ElementId::NamedChild(Arc::new(id.clone()), "down".into()),
        readied == Readied::Down,
        PANEL,
        window,
        cx,
    );
    let down_dot = match &dot {
        ElementId::Name(name) => ElementId::Name(format!("{name}-down").into()),
        other => ElementId::NamedChild(Arc::new(other.clone()), "down".into()),
    };
    let layer = || {
        div()
            .absolute()
            .inset_0()
            .flex()
            .items_center()
            .justify_center()
    };
    div()
        .id(id)
        .relative()
        .flex_none()
        .w(px(16.))
        .h(px(18.))
        .reads(match readied {
            Readied::Starting => "starting",
            Readied::Ready => "ready",
            Readied::Down => "down",
        })
        .when(t < 1.0, |d| {
            d.children(spinner.map(|spinner| layer().opacity(1.0 - t).child(spinner)))
        })
        .when(t > 0.0, |d| {
            d.child(
                layer().opacity(t).child(
                    div()
                        .id(dot)
                        .size(px(8.))
                        .rounded_full()
                        .bg(p.ok)
                        .test_support(),
                ),
            )
        })
        // GPUI cannot scale an element: the error dot grows inside the box of the ok one.
        .when(t > 0.0 && down > 0.0, |d| {
            d.child(
                layer().opacity(t * down).child(
                    div()
                        .id(down_dot)
                        .size(px(8. * (SWAP_FROM + (1.0 - SWAP_FROM) * down)))
                        .rounded_full()
                        .bg(p.fail)
                        .test_support(),
                ),
            )
        })
        .test_support()
        .into_any_element()
}

/// What a run's row says of the services it needs that stopped: `needs auth, stopped`.
fn needs_said(stopped: &[String]) -> String {
    format!("needs {}, stopped", stopped.join(", "))
}

/// An address as a row shows it: its host and path, without its scheme.
pub fn address_shown(url: &str) -> String {
    let rest = url
        .strip_prefix("https://")
        .or_else(|| url.strip_prefix("http://"))
        .unwrap_or(url);
    rest.trim_end_matches('/').to_owned()
}

/// A run's address as a link: its host and path in the accent, cut with an ellipsis, a small
/// external-link icon after it, the whole address in a tooltip. A click opens it with the
/// system's handler, and only that: the row's own click is not given it. Its ink fades on hover.
pub fn address_link(
    id: ElementId,
    url: &str,
    step: TextStep,
    open: impl Fn(&str, &mut App) + 'static,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let p = palette(cx);
    let shown = address_shown(url);
    let url = url.to_owned();
    // The words are the element `id`, which a test finds; the link around them takes the click.
    let link = div()
        .id(ElementId::Name(format!("{id}-click").into()))
        .aria_label(SharedString::from(shown.clone()))
        .flex()
        .items_center()
        .gap(space::XS)
        .min_w_0()
        .cursor_pointer()
        .mono_code()
        .on_step(step)
        .child(
            div()
                .id(id.clone())
                .min_w_0()
                .overflow_hidden()
                .whitespace_nowrap()
                .text_ellipsis()
                .noted(SharedString::from(shown.clone()))
                .child(SharedString::from(shown))
                .test_support(),
        )
        .child(icon(glyphs::GLOBE).size(px(size_of(step) - 1.)).flex_none())
        .presses({
            let url = url.clone();
            move |_, _, cx| {
                cx.stop_propagation();
                open(&url, cx);
            }
        });
    let link = hoverable(link, move |d, t| d.text_color(mix(p.acc_ink(), p.text, t)));
    let tipped_frame = div()
        .id(ElementId::Name(format!("{id}-tip").into()))
        .flex()
        .min_w_0()
        .child(link);
    tipped(tipped_frame, url, line_of(step), window, cx).into_any_element()
}

/// The rail's Runs section: nothing while the session ran no command.
pub struct CommandList {
    page: Owner,
    rows: Vec<CommandRow>,
    /// The agent whose runs are listed; none lists every agent's (the project page's).
    agent: Option<String>,
    /// The running runs as drawn: one that goes folds away before it is gone.
    running: Listing<CommandRow>,
    /// The ended runs as drawn, behind the `N ended` row.
    ended: Listing<CommandRow>,
    /// The `N ended` row is open.
    open_ended: bool,
    /// The section is open under its heading, as the user left it: open at first (#1690).
    pub(crate) open: bool,
    fold: EndedFold,
    /// How many ended runs the row last said, drawn while it folds away.
    ended_said: usize,
    /// How the tree names each agent.
    names: HashMap<String, String>,
    /// Each agent's parent in the tree, a led session's its pilot: the runs under the agent
    /// shown are listed too.
    parents: HashMap<String, String>,
    /// The machine of each run read from another machine than the page's (`None`: this one),
    /// where its address opens (#1907).
    machines: Machines,
    /// The runs of a machine that is off, as its ghost last said them: shown, but no Stop
    /// reaches them (#1974).
    held: HashSet<String>,
    /// The spinner of each running command.
    spinners: HashMap<String, Entity<StateIcon>>,
    error: Option<SharedString>,
    /// The daemon listed the commands once: until then the section waits as a skeleton.
    known: bool,
    /// Draws the time again each second, while a command runs.
    ticker: Option<Task<()>>,
    /// The project's tasks, which Run a task offers.
    tasks: Vec<TaskInfo>,
    /// Run a task's button and the list it opens, made again when the tasks change.
    picker: Option<Entity<Menu>>,
    /// The tunnels held to the runs, each said under its run.
    tunnels: TunnelLines,
    /// The machine of the session's page it is in (`None` in it: this one); unsaid for the pages
    /// that are always those of the machine shown.
    of: Option<Option<String>>,
    renders: usize,
}

impl CommandList {
    pub fn new(page: impl Into<Owner>) -> Self {
        Self {
            page: page.into(),
            rows: Vec::new(),
            agent: None,
            running: Listing::default(),
            ended: Listing::default(),
            open_ended: false,
            open: true,
            fold: EndedFold::new(),
            ended_said: 0,
            names: HashMap::new(),
            parents: HashMap::new(),
            machines: Machines::new(),
            held: HashSet::new(),
            spinners: HashMap::new(),
            error: None,
            known: false,
            ticker: None,
            tasks: Vec::new(),
            picker: None,
            tunnels: TunnelLines::default(),
            of: None,
            renders: 0,
        }
    }

    /// Its page is of `machine`, whichever is shown: two pages may be at once (#2685).
    pub(crate) fn of_machine(&mut self, machine: Option<String>) {
        self.of = Some(machine);
    }

    fn machine(&self, cx: &App) -> Option<String> {
        (self.of.clone()).unwrap_or_else(|| crate::machines::shown_machine(cx))
    }

    /// The project's tasks, offered by Run a task: the section stays for them when nothing ran.
    pub fn set_tasks(&mut self, tasks: Vec<TaskInfo>, cx: &mut Context<Self>) {
        if self.tasks != tasks {
            self.picker = None;
            self.tasks = tasks;
            cx.notify();
        }
    }

    /// Run a task, an icon button ending the section's title: the list of the project's tasks,
    /// a pick runs one.
    fn run_picker(&mut self, cx: &mut Context<Self>) -> Entity<Menu> {
        if let Some(menu) = &self.picker {
            return menu.clone();
        }
        let list = cx.entity().downgrade();
        let tasks = self.tasks.clone();
        let menu = cx.new(|cx| {
            let menu = Menu::new("rail-run-task", "Run a task", cx)
                .glyph(Icon::Play)
                .width(px(220.));
            tasks.into_iter().fold(menu, |menu, task| {
                let list = list.clone();
                let name = task.name.clone();
                menu.entry(
                    ElementId::Name(format!("rail-run-task-{name}").into()),
                    name,
                    None,
                    move |window, cx| {
                        list.update(cx, |list, cx| list.page.run_task(&task, window, cx))
                            .ok();
                    },
                )
            })
        });
        self.picker = Some(menu.clone());
        menu
    }

    /// Lists the runs of `agent` only.
    pub fn of_agent(mut self, agent: String) -> Self {
        self.agent = Some(agent);
        self
    }

    /// Every run of the session's tree, whoever started it and whatever it is.
    pub fn rows(&self) -> &[CommandRow] {
        &self.rows
    }

    /// The runs listed, as the section sorts them now: the task runs of the agent shown and of
    /// the agents under it.
    pub fn arranged(&self) -> Arranged<'_> {
        arrange_of(&self.rows, self.agent.as_deref(), &self.parents)
    }

    /// The agent whose runs are listed changed: the other's runs fade in, and what ended is
    /// folded again.
    pub fn show_agent(&mut self, agent: &str, cx: &mut Context<Self>) {
        if self.agent.as_deref() == Some(agent) {
            return;
        }
        self.agent = Some(agent.to_owned());
        self.open_ended = false;
        self.fold = EndedFold::new();
        cx.notify();
    }

    /// The `N ended` row opens or folds; the runs behind it come and go over [`PANEL`].
    fn toggle_ended(&mut self, cx: &mut Context<Self>) {
        self.open_ended = !self.open_ended;
        let now = cx.background_executor().now();
        self.fold.animate(self.open_ended, now, cx.reduce_motion());
        cx.notify();
    }

    pub fn renders(&self) -> usize {
        self.renders
    }

    pub fn error(&self) -> Option<&str> {
        self.error.as_deref()
    }

    /// What the daemon listed; nothing is drawn again when it is what was drawn.
    pub fn set(&mut self, rows: Vec<CommandRow>, cx: &mut Context<Self>) {
        if !std::mem::replace(&mut self.known, true) && self.rows == rows {
            // Nothing to list: the skeleton gives way to the empty section.
            cx.notify();
            return;
        }
        if self.rows == rows {
            return;
        }
        let running = rows.iter().any(CommandRow::running);
        self.spinners
            .retain(|run, _| rows.iter().any(|row| &row.run == run && row.running()));
        for row in rows.iter().filter(|row| row.running()) {
            self.spinners.entry(row.run.clone()).or_insert_with(|| {
                let status = cx.new(|_| Status::new(AgentState::Running));
                cx.new(|cx| StateIcon::new(status, cx))
            });
        }
        self.rows = rows;
        if running && self.ticker.is_none() {
            self.ticker = Some(cx.spawn(async move |this, cx| {
                loop {
                    cx.background_executor().timer(Duration::from_secs(1)).await;
                    if this.update(cx, |_, cx| cx.notify()).is_err() {
                        break;
                    }
                }
            }));
        }
        if !running {
            self.ticker = None;
        }
        cx.notify();
    }

    pub fn set_names(&mut self, names: HashMap<String, String>, cx: &mut Context<Self>) {
        if self.names != names {
            self.names = names;
            cx.notify();
        }
    }

    /// Each agent's parent in the tree, a led session's its pilot.
    pub fn set_parents(&mut self, parents: HashMap<String, String>, cx: &mut Context<Self>) {
        if self.parents != parents {
            self.parents = parents;
            cx.notify();
        }
    }

    /// The machine of each run read from another machine than the page's.
    pub fn set_machines(&mut self, machines: Machines, cx: &mut Context<Self>) {
        if self.machines != machines {
            self.machines = machines;
            cx.notify();
        }
    }

    /// The runs of a machine that is off: read-only until it is back.
    pub fn set_held(&mut self, held: HashSet<String>, cx: &mut Context<Self>) {
        if self.held != held {
            self.held = held;
            cx.notify();
        }
    }

    /// Whether `run` is of a machine that is off, which takes no Stop.
    pub fn held(&self, run: &str) -> bool {
        self.held.contains(run)
    }

    /// Who started `run`, as its row says it: `task web · Write the docs · server · offline
    /// since 22:14`.
    pub fn said_by(&self, run: &str) -> Option<String> {
        let row = self.rows.iter().find(|row| row.run == run)?;
        who(row, &self.names)
    }

    /// The daemon refused what was asked of a command, and why; none clears it.
    pub fn failed(&mut self, why: Option<String>, cx: &mut Context<Self>) {
        self.error = why.map(Into::into);
        cx.notify();
    }

    /// One run: its mark, its line, who started it and how long (or how it ended), the last line
    /// of its output, and Stop while it runs. A click opens its drawer.
    fn run_row(
        &self,
        row: &CommandRow,
        now: u64,
        p: Palette,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        let ended = !row.running();
        let (_, color, said) = mark_of(row.ending(), &p);
        let run = row.run.clone();
        let id = |part: &str| ElementId::Name(format!("command-{part}-{run}").into());
        let open = {
            let page = self.page.clone();
            let run = run.clone();
            move |_: &ClickEvent, _: &mut Window, cx: &mut App| page.open(&run, cx)
        };
        let last = ansi::strip(&row.last_line);
        // The address while it runs; once it ends, the last one is drawn while it folds away.
        let address = row.address().map(str::to_owned);
        let link = match &row.url {
            Some(url) => {
                let (run, machine) = (run.clone(), self.machines.get(&run).cloned());
                address_link(
                    id("link"),
                    url,
                    TextStep::Small,
                    move |url, cx| open_run_address(&run, machine.as_ref(), url, cx),
                    window,
                    cx,
                )
            }
            None => div().into_any_element(),
        };
        let who = who(row, &self.names);
        let has_who = who.is_some();
        let time = seconds(row.elapsed_ms(now));
        let line = |id: ElementId, text: String, window: &mut Window, cx: &mut App| {
            tipped_when_cut(
                div()
                    .id(id)
                    .mono_small()
                    .text_color(p.faint)
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .reads(SharedString::from(text.clone()))
                    .child(SharedString::from(text.clone())),
                SharedString::from(text),
                window,
                cx,
            )
        };
        let tunnels = self.tunnels.of_run(&row.run, p);
        // A run of a machine that is off takes no Stop: faded until it is back.
        let held = self.held.contains(&row.run);
        let stop = (!ended).then(|| {
            let (page, run) = (self.page.clone(), run.clone());
            Button::icon(id("stop"), glyphs::STOP, "Stop")
                .disabled(held)
                .on_click(move |_, _, cx| {
                    cx.stop_propagation();
                    page.stop(&run, cx);
                })
        });
        let card = div()
            .id(ElementId::Name(format!("command-{}", row.run).into()))
            .aria_label(SharedString::from(row.line.clone()))
            .flex()
            .items_start()
            .gap(space::SM)
            .p(space::SM)
            .rounded(radius::CONTROL)
            .cursor_pointer()
            .presses(open)
            .child(run_mark(
                id("mark"),
                id("dot"),
                row,
                self.spinners
                    .get(&row.run)
                    .cloned()
                    .map(IntoElement::into_any_element),
                &p,
                window,
                cx,
            ))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .child(tipped_when_cut(
                        div()
                            .id(id("line"))
                            .mono_code()
                            .medium()
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .text_ellipsis()
                            .noted(SharedString::from(row.line.clone()))
                            .child(SharedString::from(row.line.clone())),
                        SharedString::from(row.line.clone()),
                        window,
                        cx,
                    ))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(space::XS)
                            .mono_small()
                            .text_color(p.faint)
                            .when(ended, |d| {
                                d.child(
                                    div()
                                        .id(id("status"))
                                        .flex_none()
                                        .text_color(color)
                                        .noted(SharedString::from(said.clone()))
                                        .child(SharedString::from(said.clone()))
                                        .test_support(),
                                )
                                .child("·")
                            })
                            .children(who.map(|who| {
                                tipped_when_cut(
                                    div()
                                        .id(id("who"))
                                        .min_w_0()
                                        .overflow_hidden()
                                        .whitespace_nowrap()
                                        .text_ellipsis()
                                        .reads(SharedString::from(who.clone()))
                                        .child(SharedString::from(who.clone())),
                                    SharedString::from(who),
                                    window,
                                    cx,
                                )
                            }))
                            .children(has_who.then_some("·"))
                            .child(
                                div()
                                    .id(id("time"))
                                    .flex_none()
                                    .child(SharedString::from(time))
                                    .test_support(),
                            ),
                    )
                    // A server's address takes the place of its last line, which its output
                    // still shows; a run that wrote nothing has no line to show, not an empty one.
                    .child(presence(id("link-presence"), address.is_some(), link))
                    // What it needs that stopped, while it runs: it goes on without it.
                    .child(presence(
                        id("needs-presence"),
                        !ended && !row.needs_stopped.is_empty(),
                        div()
                            .id(id("needs"))
                            .mono_small()
                            .text_color(p.wait_ink())
                            .reads(SharedString::from(needs_said(&row.needs_stopped)))
                            .child(SharedString::from(needs_said(&row.needs_stopped)))
                            .test_support(),
                    ))
                    .child(presence(
                        id("last-presence"),
                        address.is_none() && !last.is_empty(),
                        line(id("last"), last, window, cx),
                    ))
                    // The tunnels held to it, one line each, unfolding as one opens.
                    .children(tunnels),
            )
            .children(stop)
            .opacity(if ended { 0.75 } else { 1.0 });
        hoverable(card, move |d, t| d.bg(p.hover.opacity(t))).into_any_element()
    }
}

impl Render for CommandList {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.renders += 1;
        crate::timings::built::<Self>(cx);
        let arranged = self.arranged();
        let keyed = |rows: &[&CommandRow]| -> Vec<(String, CommandRow)> {
            rows.iter()
                .map(|row| (row.run.clone(), (*row).clone()))
                .collect()
        };
        let (running, ended) = (keyed(&arranged.running), keyed(&arranged.kept));
        let at = cx.background_executor().now();
        let reduce = cx.reduce_motion();
        self.running.sync(running, at, reduce);
        self.ended.sync(ended, at, reduce);
        let machine = self.machine(cx);
        self.tunnels.sync(machine, cx);
        let ended_count = self.ended.len();
        if ended_count > 0 {
            self.ended_said = ended_count;
        }
        // A folding row still has its runs until the fold ends.
        let mut drawn_open = self.open_ended;
        if self.fold.motion.is_running(at) {
            window.request_animation_frame();
            drawn_open = true;
        } else {
            self.fold.motion.settle(at);
        }
        let p = palette(cx);
        let now = now_ms();
        let present = !self.running.is_empty() || ended_count > 0 || !self.tasks.is_empty();
        let draw =
            |this: &Self, listing: &Listing<CommandRow>, window: &mut Window, cx: &mut App| {
                let listed: Vec<(String, CommandRow, gpui_design_system::Placement)> = listing
                    .rows()
                    .map(|listed| {
                        (
                            listed.key.to_owned(),
                            listed.value.clone(),
                            listed.placement,
                        )
                    })
                    .collect();
                listed
                    .into_iter()
                    .map(|(key, row, placement)| {
                        let content = this.run_row(&row, now, p, window, cx);
                        Item::new(
                            ElementId::Name(format!("command-item-{key}").into()),
                            placement,
                            content,
                        )
                        .into_any_element()
                    })
                    .collect::<Vec<AnyElement>>()
            };
        let running_rows = draw(self, &self.running, window, cx);
        let ended_rows = match drawn_open {
            true => draw(self, &self.ended, window, cx),
            false => Vec::new(),
        };
        let ended_id = ElementId::Name("rail-runs-ended".into());
        let turn = turning(ended_id.clone(), self.open_ended, window, cx);
        let said = SharedString::from(format!("{} ended", self.ended_said));
        let ended_block = presence(
            "rail-runs-ended-block",
            ended_count > 0,
            div()
                .flex()
                .flex_col()
                .child(ended_row(
                    ended_id,
                    said.clone(),
                    changing("rail-runs-ended-count", said, |said| {
                        div().child(said).into_any_element()
                    }),
                    self.open_ended,
                    turn,
                    p,
                    cx.listener(|this, _, _, cx| this.toggle_ended(cx)),
                ))
                .when(drawn_open, |d| {
                    d.child(fold_frame(
                        "rail-runs-ended-children",
                        self.open_ended,
                        self.fold.motion.is_running(at),
                        self.fold.motion.value(at),
                        &self.fold.height,
                        div().flex().flex_col().children(ended_rows),
                    ))
                }),
        );
        // Run a task comes and goes with the project's tasks.
        let picker = presence(
            "rail-run-task-shown",
            !self.tasks.is_empty(),
            self.run_picker(cx),
        );
        // Switching the agent shown fades the other's runs in.
        let body = div()
            .flex()
            .flex_col()
            .children(running_rows)
            .child(ended_block)
            .children(self.error.clone().map(|error| {
                div()
                    .id("rail-runs-error")
                    .px(space::SM)
                    .py(space::XS)
                    .text_small()
                    .text_color(p.fail)
                    .child(error)
                    .test_support()
            }))
            .into_any_element();
        let toggle = rail_fold(cx.entity().downgrade(), |list: &mut Self, open| {
            list.open = open
        });
        let section = div()
            .id("rail-runs")
            .flex()
            .flex_col()
            .border_t_1()
            .border_color(p.line)
            .pt(space::SM)
            .pb(space::MD)
            .child(
                rail_section("rail-runs-heading", "Runs", self.open, toggle)
                    .trailing(picker)
                    .child(changing(
                        "rail-runs-body",
                        self.agent.clone().unwrap_or_default(),
                        move |_| body,
                    )),
            )
            .test_support();
        // Before the first listing the section is a skeleton: a run's row, its mark, its line and
        // what it says under it, each bar of its text's size in a line of its height; it folds
        // away when the session ran nothing.
        let bar = |id: &'static str, width: f32, size: f32| {
            div()
                .h(px((size * 1.4).round()))
                .flex()
                .items_center()
                .child(Skeleton::new(id).w(px(width)).h(px(size)))
        };
        let waiting = div()
            .id("rail-runs-skeleton")
            .flex()
            .flex_col()
            .border_t_1()
            .border_color(p.line)
            .pt(space::SM)
            .pb(space::MD)
            .child(
                div()
                    .h(px(32.))
                    .px(space::SM)
                    .flex()
                    .items_center()
                    .child(bar("rail-runs-skeleton-title", 40., 11.)),
            )
            .child(
                div()
                    .id("rail-runs-skeleton-row")
                    .p(space::SM)
                    .flex()
                    .items_start()
                    .gap(space::SM)
                    .child(bar("rail-runs-skeleton-mark", 14., 14.))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .child(bar("rail-runs-skeleton-line", 150., 12.5))
                            .child(bar("rail-runs-skeleton-meta", 90., 11.)),
                    )
                    .test_support(),
            )
            .test_support();
        awaiting(
            "rail-runs-wait",
            !self.known,
            waiting,
            presence("rail-runs-presence", present, section),
        )
    }
}

/// A section of the rail under its heading, which folds it: 32 px, its chevron, its name in small
/// capitals and its count at the same edge for every section, a control at its end
/// ([`Group::trailing`]). `<id>` is the heading, `<id>-title` its name (#1690).
pub fn rail_section(
    id: &'static str,
    title: &'static str,
    open: bool,
    on_toggle: impl Fn(bool, &mut Window, &mut App) + 'static,
) -> Group {
    Group::new(id, title, 0)
        .kept()
        .header_height(px(32.))
        .open(open)
        .on_toggle(on_toggle)
}

/// What a click on a section's heading does: `set` keeps whether it is open on `entity`, which
/// draws it again.
pub fn rail_fold<T: 'static>(
    entity: WeakEntity<T>,
    set: fn(&mut T, bool),
) -> impl Fn(bool, &mut Window, &mut App) + 'static {
    move |open, _, cx| {
        entity
            .update(cx, |this, cx| {
                set(this, open);
                cx.notify();
            })
            .ok();
    }
}

/// The detail of one run, in the drawer that slides in from the right: what it runs, where, who
/// started it, since when or how it ended, its output following the end, Copy, and Stop while it
/// runs. The session's rail and its conversation, and the project page, open the same.
pub struct CommandPanel {
    page: Owner,
    /// The command whose detail is open.
    run: Option<String>,
    /// Its row, as the owner's list gives it.
    row: Option<CommandRow>,
    shown: Option<CommandOutput>,
    /// How the session's tree names each agent, and the session's title.
    names: HashMap<String, String>,
    session: Option<String>,
    /// The machine of each run read from another machine than the page's (#1907).
    machines: Machines,
    /// The runs of a machine that is off: no Stop or Restart reaches them (#1974).
    held: HashSet<String>,
    /// Where the focus rests while it is open, so that Escape reaches the drawer.
    focus: Option<FocusHandle>,
    focused: bool,
    renders: usize,
    /// The output as the drawer draws it.
    feed: Feed,
    /// The number of the first line of `shown`, counted from the first line read (the daemon does
    /// not say how many it left out before it): it gives the last lines only, so it moves on as
    /// the output grows past what it gives.
    first: usize,
    /// The command seen large, in a modal over the window.
    expanded: bool,
    /// The output as the modal draws it: its own, since it opens when the drawer has long been
    /// open.
    modal: Feed,
    /// When the modal was closed: it still draws its content while it fades out.
    collapsed_at: Option<Instant>,
    /// The run whose restart was asked, until the new run has taken its place: Stop and Restart
    /// wait, so that a second click starts nothing.
    restarting: Option<String>,
    /// As [`CommandList`]'s.
    of: Option<Option<String>>,
}

/// An output drawn in a scrolling box: the lines there when it was first read are drawn as they
/// are, the ones that follow unfold as they arrive.
struct Feed {
    scroll: ScrollHandle,
    /// How many lines the output had when it was first read, counted from the first line read.
    base: Option<usize>,
    arrivals: Listing<String>,
}

impl Feed {
    fn new(base: Option<usize>) -> Self {
        Feed {
            scroll: ScrollHandle::new(),
            base,
            arrivals: Listing::default(),
        }
    }
}

impl CommandPanel {
    pub fn new(page: impl Into<Owner>) -> Self {
        Self {
            page: page.into(),
            run: None,
            row: None,
            shown: None,
            names: HashMap::new(),
            session: None,
            machines: Machines::new(),
            held: HashSet::new(),
            focus: None,
            focused: false,
            renders: 0,
            feed: Feed::new(None),
            first: 0,
            expanded: false,
            modal: Feed::new(None),
            collapsed_at: None,
            restarting: None,
            of: None,
        }
    }

    /// As [`CommandList::of_machine`].
    pub(crate) fn of_machine(&mut self, machine: Option<String>) {
        self.of = Some(machine);
    }

    fn machine(&self, cx: &App) -> Option<String> {
        (self.of.clone()).unwrap_or_else(|| crate::machines::shown_machine(cx))
    }

    /// Whether the command is seen large.
    pub fn expanded(&self) -> bool {
        self.expanded
    }

    /// Shows the command large, in a modal over the window: what is already written is drawn as
    /// it is, the lines that follow unfold.
    pub fn expand(&mut self, cx: &mut Context<Self>) {
        let base = self
            .shown
            .as_ref()
            .map(|shown| self.first + shown.lines.len());
        self.modal = Feed::new(base);
        self.expanded = true;
        self.collapsed_at = None;
        cx.notify();
    }

    /// Closes the modal and leaves the drawer as it was.
    pub fn collapse(&mut self, cx: &mut Context<Self>) {
        if self.expanded {
            self.expanded = false;
            self.collapsed_at = Some(cx.background_executor().now());
            // The focus goes back to the drawer, so that Escape reaches it.
            self.focused = false;
            cx.notify();
        }
    }

    /// The command whose detail is open.
    pub fn run(&self) -> Option<&str> {
        self.run.as_deref()
    }

    pub fn shown(&self) -> Option<&CommandOutput> {
        self.shown.as_ref()
    }

    pub fn renders(&self) -> usize {
        self.renders
    }

    pub fn open(&mut self, run: &str, cx: &mut Context<Self>) {
        if self.run.as_deref() != Some(run) {
            self.shown = None;
            self.row = None;
            self.feed = Feed::new(None);
            self.modal = Feed::new(None);
            self.first = 0;
            self.restarting = None;
        }
        self.run = Some(run.to_owned());
        self.focused = false;
        cx.notify();
    }

    /// A restart was asked: Stop and Restart wait for the new run.
    pub fn restart_asked(&mut self, run: &str, cx: &mut Context<Self>) {
        self.restarting = Some(run.to_owned());
        cx.notify();
    }

    /// The restart of `run` was refused: the buttons are back, unless what waits is another
    /// restart.
    pub fn restart_refused(&mut self, run: &str, cx: &mut Context<Self>) {
        if self.restarting.as_deref() == Some(run) {
            self.restarting = None;
            cx.notify();
        }
    }

    /// Whether a restart waits for its new run: Stop and Restart are faded meanwhile.
    pub fn restarting(&self) -> bool {
        self.restarting.is_some()
    }

    /// The new run of a restart takes the open command's place: its row and its output stay
    /// drawn, the modal too, until the new run's own arrive and replace them in place.
    pub fn follow(&mut self, run: &str, cx: &mut Context<Self>) {
        if self.run.is_none() {
            self.open(run, cx);
            return;
        }
        self.run = Some(run.to_owned());
        cx.notify();
    }

    pub fn close(&mut self, cx: &mut Context<Self>) {
        self.run = None;
        self.restarting = None;
        self.focused = false;
        self.collapse(cx);
        cx.notify();
    }

    /// What the daemon gave of the output; one of a command closed since is dropped.
    pub fn set(&mut self, output: CommandOutput, cx: &mut Context<Self>) {
        if self.run.as_deref() != Some(output.row.run.as_str())
            || self.shown.as_ref() == Some(&output)
        {
            return;
        }
        if self
            .shown
            .as_ref()
            .is_some_and(|before| before.row.run != output.row.run)
        {
            // The new run of a restart: its output replaces the old one's from its first line.
            self.shown = None;
            self.first = 0;
            self.feed = Feed::new(None);
            self.modal = Feed::new(None);
        }
        if self
            .row
            .as_ref()
            .is_some_and(|row| row.run != output.row.run)
        {
            self.row = None;
        }
        if let Some(before) = &self.shown {
            self.first += slid(&before.lines, &output.lines);
        }
        let end = self.first + output.lines.len();
        for feed in [&mut self.feed, &mut self.modal] {
            feed.base.get_or_insert(end);
            feed.scroll.scroll_to_bottom();
        }
        if self.restarting.as_ref() != Some(&output.row.run) {
            self.restarting = None;
        }
        self.shown = Some(output);
        cx.notify();
    }

    /// The owner's list of commands: the open one's row, which says where it runs.
    pub fn set_rows(&mut self, rows: &[CommandRow], cx: &mut Context<Self>) {
        let row = self
            .run
            .as_ref()
            .and_then(|run| rows.iter().find(|row| &row.run == run))
            .cloned();
        if row.is_some() && self.row != row {
            if self.restarting.as_ref() != row.as_ref().map(|row| &row.run) {
                self.restarting = None;
            }
            self.row = row;
            cx.notify();
        }
    }

    /// The machine of each run read from another machine than the page's.
    pub fn set_machines(&mut self, machines: Machines, cx: &mut Context<Self>) {
        if self.machines != machines {
            self.machines = machines;
            cx.notify();
        }
    }

    /// The runs of a machine that is off: read-only until it is back.
    pub fn set_held(&mut self, held: HashSet<String>, cx: &mut Context<Self>) {
        if self.held != held {
            self.held = held;
            cx.notify();
        }
    }

    /// Whether `run` is of a machine that is off, which takes no Stop or Restart.
    pub fn held(&self, run: &str) -> bool {
        self.held.contains(run)
    }

    /// How the agents are named, and the title of the session they belong to.
    pub fn set_names(
        &mut self,
        names: HashMap<String, String>,
        session: Option<String>,
        cx: &mut Context<Self>,
    ) {
        if self.names != names || self.session != session {
            self.names = names;
            self.session = session;
            cx.notify();
        }
    }

    /// The whole output shown, as the program wrote it without its colours.
    pub fn text(&self) -> String {
        self.shown
            .iter()
            .flat_map(|shown| shown.lines.iter())
            .map(|line| ansi::strip(line))
            .collect::<Vec<_>>()
            .join("\n")
    }
}

/// What the drawer says of a command, one line each.
struct Fact {
    id: &'static str,
    key: &'static str,
    value: String,
}

/// A fact of the drawer: a label and its value.
fn fact(prefix: &str, fact: &Fact, value: impl IntoElement, p: &Palette) -> AnyElement {
    div()
        .flex()
        .items_start()
        .gap(space::LG)
        .text_detail()
        .child(
            div()
                .w(px(96.))
                .flex_none()
                .text_color(p.faint)
                .child(fact.key),
        )
        .child(
            div()
                .id(ElementId::Name(format!("{prefix}-{}", fact.id).into()))
                .flex_1()
                .min_w_0()
                .mono_code()
                .reads(SharedString::from(fact.value.clone()))
                .child(value)
                .test_support(),
        )
        .into_any_element()
}

/// A fact of the modal, which has the room: the label and the value (`value`, or the fact's own
/// text), side by side, several to a line.
fn inline_fact(fact: &Fact, value: Option<AnyElement>, p: &Palette) -> AnyElement {
    div()
        .id(ElementId::Name(
            format!("run-modal-fact-{}", fact.id).into(),
        ))
        .flex()
        .gap(space::SM)
        .min_w_0()
        .max_w_full()
        .text_detail()
        .reads(SharedString::from(fact.value.clone()))
        .child(div().flex_none().text_color(p.faint).child(fact.key))
        .child(div().min_w_0().mono_code().child(
            value.unwrap_or_else(|| SharedString::from(fact.value.clone()).into_any_element()),
        ))
        .test_support()
        .into_any_element()
}

impl CommandPanel {
    /// The output in its box, with its title and Copy: `modal` draws the modal's, which has its
    /// own ids and its own scroll.
    fn output_box(
        &mut self,
        modal: bool,
        at: Instant,
        reduce: bool,
        p: &Palette,
        copy: AnyElement,
    ) -> gpui_kit::Div {
        let name = if modal {
            "command-modal"
        } else {
            "command-panel"
        };
        let (feed, shown, first) = (
            if modal {
                &mut self.modal
            } else {
                &mut self.feed
            },
            &self.shown,
            self.first,
        );
        let base = feed.base.unwrap_or(0);
        // The lines of `shown` before this index were there when it opened (or are gone).
        let opened = match shown {
            Some(shown) => base.saturating_sub(first).min(shown.lines.len()),
            None => 0,
        };
        if let Some(shown) = shown {
            feed.arrivals.sync(
                shown
                    .lines
                    .iter()
                    .enumerate()
                    .skip(opened)
                    .map(|(i, line)| ((first + i).to_string(), line.clone())),
                at,
                reduce,
            );
        }
        let arrived: Vec<AnyElement> = feed
            .arrivals
            .rows()
            .map(|row| {
                let i = row.key;
                Item::new(
                    ElementId::Name(format!("{name}-item-{i}").into()),
                    row.placement,
                    coloured_line(
                        ElementId::Name(format!("{name}-line-{i}").into()),
                        row.value,
                        p.mute,
                        p,
                    ),
                )
                .into_any_element()
            })
            .collect();
        div()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .gap(space::SM)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(space::SM)
                    .child(div().text_detail().medium().child("Output"))
                    .child(
                        div()
                            .flex_1()
                            .mono_small()
                            .text_color(p.faint)
                            .child("follows the end"),
                    )
                    .child(copy),
            )
            .child(
                div()
                    .id(ElementId::Name(format!("{name}-output").into()))
                    .flex_1()
                    .min_h_0()
                    .py(space::SM)
                    .px(space::MD)
                    .rounded(radius::CONTROL)
                    .bg(p.field)
                    .border_1()
                    .border_color(p.field_line)
                    .overflow_y_scroll()
                    .track_scroll(&feed.scroll)
                    .flex()
                    .flex_col()
                    .when_some(shown.as_ref(), |d, shown| {
                        d.when(shown.earlier, |d| {
                            d.child(
                                div()
                                    .mono_small()
                                    .text_color(p.faint)
                                    .child("(earlier lines are left out)"),
                            )
                        })
                        .children(
                            shown
                                .lines
                                .iter()
                                .enumerate()
                                .take(opened)
                                .map(|(i, line)| {
                                    coloured_line(
                                        ElementId::Name(
                                            format!("{name}-line-{}", first + i).into(),
                                        ),
                                        line,
                                        p.mute,
                                        p,
                                    )
                                }),
                        )
                        .children(arrived)
                    })
                    .when(shown.as_ref().is_none_or(|s| s.lines.is_empty()), |d| {
                        d.child(div().mono_small().text_color(p.faint).child(match shown {
                            Some(_) => "(no output yet)",
                            None => "Reading…",
                        }))
                    })
                    .test_support(),
            )
    }
}

impl Render for CommandPanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.renders += 1;
        crate::timings::built::<Self>(cx);
        crate::timings::shown_once_drawn("panel", window, cx);
        let p = palette(cx);
        let focus = self.focus.get_or_insert_with(|| cx.focus_handle()).clone();
        if self.run.is_some() && !self.focused && !self.expanded {
            self.focused = true;
            window.focus(&focus, cx);
        }
        let row = self
            .row
            .clone()
            .or_else(|| self.shown.as_ref().map(|shown| shown.row.clone()));
        let root = div()
            .id("run-drawer-body")
            .track_focus(&focus)
            .size_full()
            .flex()
            .flex_col();
        let Some(row) = row else {
            return root.child(
                div()
                    .p(space::XL)
                    .text_detail()
                    .text_color(p.faint)
                    .child("Reading…"),
            );
        };
        let now = now_ms();
        let running = row.running();
        let (_, color, said) = mark_of(row.ending(), &p);
        // A step of a setup ends `done` or `failed`, not with an exit code.
        let said = match (row.step, row.ending()) {
            (true, Ending::Exited(0)) => "done".to_owned(),
            (true, Ending::Exited(_)) => "failed".to_owned(),
            _ => said,
        };
        let time = seconds(row.elapsed_ms(now));
        let kind = if row.service { "Service" } else { "Task" };
        let sub = match (&row.name, running) {
            _ if row.step && running => format!("Setup step · running for {time}"),
            _ if row.step => format!("Setup step · {said} after {time}"),
            (Some(task), true) => match row.readiness() {
                Some(ready) => format!("{kind} {task} · {ready} · {time}"),
                None => format!("{kind} {task} · running for {time}"),
            },
            (None, true) => format!("Running for {time}"),
            (Some(task), false) => format!("{kind} {task} · {said} after {time}"),
            (None, false) => format!("{} after {time}", capitalized(&said)),
        };
        let page = self.page.clone();
        let owner = self.page.clone();
        // Built from the address it had, so that it still shows while it folds away.
        let link = |id: &str, step: TextStep, window: &mut Window, cx: &mut App| {
            row.url
                .as_deref()
                .map(|url| {
                    let run = row.run.clone();
                    let machine = self.machines.get(&run).cloned();
                    address_link(
                        ElementId::Name(id.to_owned().into()),
                        url,
                        step,
                        move |url, cx| open_run_address(&run, machine.as_ref(), url, cx),
                        window,
                        cx,
                    )
                })
                .unwrap_or_else(|| div().into_any_element())
        };
        let linked = row.address().is_some();
        let drawer_link = presence(
            "run-drawer-link-presence",
            linked,
            link("run-drawer-link", TextStep::Code, window, cx),
        );
        let modal_link = presence(
            "run-modal-link-presence",
            linked,
            link("run-modal-link", TextStep::Code, window, cx),
        );
        // Stop and Restart, in the drawer's header and in the modal's: a step of a setup is the
        // daemon's, nobody runs it again from here.
        // They wait, faded, while a restart is on its way, and while the run's machine is off,
        // its last known state read-only (#1974).
        let waiting = self.restarting.is_some() || self.held.contains(&row.run);
        let panel = cx.entity().downgrade();
        let actions = |prefix: &str| {
            let restart = (!row.step).then(|| {
                let (page, run, panel) = (owner.clone(), row.run.clone(), panel.clone());
                Button::secondary(format!("{prefix}-restart"), "Restart")
                    .leading(Icon::Restart)
                    .disabled(waiting)
                    .on_click(move |event, _, cx| {
                        panel
                            .update(cx, |panel, cx| panel.restart_asked(&run, cx))
                            .ok();
                        page.restart(&run, event.click_count() > 1, cx)
                    })
            });
            let stop = (running && !row.step).then(|| {
                let (page, run) = (owner.clone(), row.run.clone());
                Button::secondary(format!("{prefix}-stop"), "Stop")
                    .leading(glyphs::STOP)
                    .disabled(waiting)
                    .on_click(move |_, _, cx| page.stop(&run, cx))
            });
            (restart, stop)
        };
        let header = {
            let (restart, stop) = actions("run-drawer");
            let expand = {
                let panel = cx.entity().downgrade();
                Button::quiet("run-drawer-expand", say!("runs.open")).on_click(move |_, _, cx| {
                    panel.update(cx, |panel, cx| panel.expand(cx)).ok();
                })
            };
            div()
                .flex_none()
                .flex()
                .items_center()
                .gap(space::MD)
                .pl(space::XL)
                .pr(space::MD)
                .py(space::MD)
                .border_b_1()
                .border_color(p.line)
                .child(run_mark(
                    "run-drawer-mark".into(),
                    "run-drawer-dot".into(),
                    &row,
                    None,
                    &p,
                    window,
                    cx,
                ))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .child(
                            div()
                                .id("run-drawer-line")
                                .mono_code()
                                .medium()
                                .overflow_hidden()
                                .whitespace_nowrap()
                                .text_ellipsis()
                                .reads(SharedString::from(row.line.clone()))
                                .child(SharedString::from(row.line.clone()))
                                .test_support(),
                        )
                        .child(
                            div()
                                .id("run-drawer-sub")
                                .text_detail()
                                .text_color(if running { p.faint } else { color })
                                .reads(SharedString::from(sub.clone()))
                                .child(SharedString::from(sub.clone()))
                                .test_support(),
                        )
                        .child(drawer_link),
                )
                .children(restart)
                .children(stop)
                .child(expand)
                .child(
                    Button::icon("run-drawer-close", Icon::Close, "Close (Esc)")
                        .on_click(move |_, _, cx| page.close(cx)),
                )
        };
        // Who started it: the agent's name and, quoted, the session it works in. The session's title
        // is a line of its own, ellipsized to the room the name leaves (#589).
        let (by, by_session) = match row.agent.as_str() {
            _ if row.step => ("the workspace's setup".to_owned(), None),
            "" => ("you".to_owned(), None),
            agent => {
                let name = self
                    .names
                    .get(agent)
                    .cloned()
                    .unwrap_or_else(|| format!("agent {agent}"));
                match &self.session {
                    Some(session) => (name, Some(session.clone())),
                    None => (name, None),
                }
            }
        };
        let by_sentence = |id: &'static str, window: &mut Window, cx: &mut App| match &by_session {
            Some(session) => {
                gpui_design_system::quoted(id, &format!("{by}, in "), session, "", window, cx)
            }
            None => SharedString::from(by.clone()).into_any_element(),
        };
        let by_said = match &by_session {
            Some(session) => format!(
                "{by}, in {}",
                session.lines().next().unwrap_or_default().trim()
            ),
            None => by.clone(),
        };
        let mut by_link = Some({
            let (page, agent) = (self.page.clone(), row.agent.clone());
            let link = div()
                .id("run-fact-by-link")
                .aria_label(SharedString::from(by_said.clone()))
                .min_w_0()
                .cursor_pointer()
                .child(by_sentence("run-fact-by-said", window, cx))
                .presses(move |_, window, cx| page.show_agent(&agent, window, cx));
            hoverable(link, move |d, t| {
                d.underline().text_color(mix(p.mute, p.text, t))
            })
        });
        let place = row.workspace.clone().unwrap_or_else(|| "main".to_owned());
        let when = match running {
            true => format!("{time} ago"),
            false => format!(
                "{said} · {} ago",
                seconds(now.saturating_sub(row.ended_at.unwrap_or(row.started_at)))
            ),
        };
        // What the drawer and the modal both say, after the command itself. Runs are the daemon's,
        // on this machine, until a remote one runs them (design §12).
        let mut facts: Vec<Fact> = Vec::new();
        if let Some(task) = &row.name {
            facts.push(Fact {
                id: "task",
                key: "Task",
                value: task.clone(),
            });
        }
        facts.push(Fact {
            id: "where",
            key: "Where",
            value: place,
        });
        facts.push(Fact {
            id: "by",
            key: "Started by",
            value: by_said.clone(),
        });
        facts.push(Fact {
            id: "since",
            key: if running { "Started" } else { "Ended" },
            value: when,
        });
        // Of another machine's page, the run is that machine's: "this PC" would be this one.
        facts.push(Fact {
            id: "machine",
            key: "Machine",
            value: self.machine(cx).unwrap_or_else(|| "this PC".to_owned()),
        });
        let command = Fact {
            id: "command",
            key: "Command",
            value: row.line.clone(),
        };
        let mut shown_facts: Vec<AnyElement> = vec![fact(
            "run-fact",
            &command,
            SharedString::from(row.line.clone()),
            &p,
        )];
        for entry in &facts {
            let element = match (entry.id, row.agent.is_empty()) {
                ("by", false) => by_link
                    .take()
                    .expect("the facts hold one \"by\"")
                    .into_any_element(),
                _ => SharedString::from(entry.value.clone()).into_any_element(),
            };
            shown_facts.push(fact("run-fact", entry, element, &p));
        }
        let facts_view = div()
            .id("run-drawer-facts")
            .flex_none()
            .flex()
            .flex_col()
            .gap(space::SM)
            .px(space::XL)
            .py(space::MD)
            .border_b_1()
            .border_color(p.line)
            .children(shown_facts);
        let (at, reduce) = (cx.background_executor().now(), cx.reduce_motion());
        let written = self.text();
        let copy = |id: &'static str| {
            let text = written.clone();
            Button::quiet(id, "Copy")
                .on_click(move |_, _, cx| {
                    cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(text.clone()));
                    toast(
                        Toast::success("Output copied").detail("What the drawer shows of it."),
                        cx,
                    );
                })
                .into_any_element()
        };
        let output = self
            .output_box(false, at, reduce, &p, copy("run-drawer-copy"))
            .pl(space::XL)
            .pr(space::MD)
            .pt(space::SM)
            .pb(space::LG);
        // The modal draws its content while it is open and while it fades out.
        let showing = self.expanded
            || self
                .collapsed_at
                .is_some_and(|at_close| at.saturating_duration_since(at_close) < MODAL * 2);
        let modal = {
            let panel = cx.entity().downgrade();
            let mut modal = crate::dialogs::modal(
                "run-modal",
                SharedString::from(row.line.clone()),
                self.expanded,
                cx,
            )
            .sentence(sub)
            .under_title(Some(modal_link))
            .large()
            .takes_focus()
            .on_close(move |_, cx| {
                panel.update(cx, |panel, cx| panel.collapse(cx)).ok();
            });
            if showing {
                let (restart, stop) = actions("run-modal");
                let output = self.output_box(true, at, reduce, &p, copy("run-modal-copy"));
                for button in [restart, stop].into_iter().flatten() {
                    modal = modal.action(button);
                }
                modal = modal
                    .child(
                        div()
                            .id("run-modal-facts")
                            .flex_none()
                            .flex()
                            .flex_wrap()
                            .gap_x(space::XL)
                            .gap_y(space::XS)
                            .children(facts.iter().map(|entry| {
                                let said = (entry.id == "by" && by_session.is_some())
                                    .then(|| by_sentence("run-modal-fact-by-said", window, cx));
                                inline_fact(entry, said, &p)
                            })),
                    )
                    .child(output);
            }
            modal
        };
        root.child(header)
            .child(facts_view)
            .child(output)
            .child(modal)
    }
}

/// A sentence's first letter in capital.
fn capitalized(text: &str) -> String {
    let mut chars = text.chars();
    chars
        .next()
        .map(|c| c.to_uppercase().collect::<String>() + chars.as_str())
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lines(range: std::ops::RangeInclusive<u32>) -> Vec<String> {
        range.map(|i| format!("line {i}")).collect()
    }

    #[test]
    fn a_window_of_lines_that_only_grows_has_not_slid() {
        assert_eq!(slid(&lines(1..=3), &lines(1..=5)), 0);
        assert_eq!(slid(&lines(1..=3), &lines(1..=3)), 0);
    }

    #[test]
    fn a_window_that_dropped_its_first_lines_says_by_how_many() {
        assert_eq!(slid(&lines(1..=5), &lines(3..=8)), 2);
        assert_eq!(slid(&lines(1..=5), &lines(6..=10)), 5);
    }

    #[test]
    fn a_window_with_nothing_in_common_slid_past_all_of_what_it_had() {
        assert_eq!(slid(&lines(1..=3), &lines(50..=52)), 3);
    }

    fn row(run: &str, state: &str, started_at: u64, ended_at: Option<u64>) -> CommandRow {
        CommandRow {
            run: run.into(),
            agent: "a".into(),
            name: None,
            workspace: None,
            line: run.into(),
            state: state.into(),
            exit_code: Some(0),
            signal: None,
            started_at,
            ended_at,
            last_line: String::new(),
            tail: Vec::new(),
            step: false,
            ready: None,
            url: None,
            service: false,
            needs_stopped: Vec::new(),
            stopped_by: None,
            by_user: false,
            block: None,
            begun: 1,
        }
    }

    #[test]
    fn a_stopped_command_says_who_stopped_it() {
        for (by, said) in [
            ("agent", "stopped by the agent"),
            ("user", "stopped by you"),
            ("session", "stopped when its session ended"),
            ("workspace", "stopped when its workspace was removed"),
        ] {
            let row = CommandRow::of(&serde_json::json!({"run": "r1", "state": "stopped",
                "stopped_by": by}));
            assert_eq!(row.ending().said(), said, "{by}");
        }
        let row = CommandRow::of(&serde_json::json!({"run": "r1", "state": "interrupted",
            "stopped_by": "daemon"}));
        assert_eq!(row.ending().said(), "interrupted when Flottille stopped");
    }

    #[test]
    fn a_ready_server_of_another_agent_of_the_tree_says_whose_it_is() {
        let names = HashMap::from([
            ("a".to_owned(), crate::session::THE_CONVERSATION.to_owned()),
            ("b".to_owned(), "Docs".to_owned()),
        ]);
        let mut run = row("r1", "running", 1, None);
        run.name = Some("web".into());
        run.ready = Some("ready".into());
        assert_eq!(who(&run, &names).as_deref(), Some("task web"));
        run.agent = "b".into();
        assert_eq!(who(&run, &names).as_deref(), Some("task web · Docs"));
        run.ready = Some("starting".into());
        assert_eq!(
            who(&run, &names).as_deref(),
            Some("task web · starting · Docs")
        );
        // A list that names no agent, the project page's, says the task alone.
        assert_eq!(
            who(&run, &HashMap::new()).as_deref(),
            Some("task web · starting")
        );
    }

    #[test]
    fn a_command_the_user_ran_is_listed_as_started_by_them() {
        let names = HashMap::from([
            ("a".to_owned(), crate::session::THE_CONVERSATION.to_owned()),
            ("b".to_owned(), "Docs".to_owned()),
        ]);
        let mut run = row("r1", "running", 1, None);
        assert!(!run.is_listed(), "a line of the agent's own is not");
        run.by_user = true;
        assert!(run.is_listed());
        assert_eq!(who(&run, &names).as_deref(), Some("you"));
        run.agent = "b".into();
        assert_eq!(who(&run, &names).as_deref(), Some("you · Docs"));
    }

    #[test]
    fn the_root_agent_is_not_named_on_its_own_commands() {
        let names = HashMap::from([
            ("a".to_owned(), crate::session::THE_CONVERSATION.to_owned()),
            ("b".to_owned(), "build the form".to_owned()),
        ]);
        let by = |agent: &str, task: Option<&str>| {
            let mut run = row("r", "exited", 1, Some(2));
            run.agent = agent.into();
            run.name = task.map(str::to_owned);
            who(&run, &names)
        };
        assert_eq!(by("a", None), None, "the root says nothing of itself");
        assert_eq!(by("a", Some("build")).as_deref(), Some("task build"));
        assert_eq!(by("b", None).as_deref(), Some("build the form"));
        assert_eq!(
            by("b", Some("build")).as_deref(),
            Some("task build · build the form")
        );
        assert_eq!(by("", None).as_deref(), Some("you"));
    }

    /// The rows as runs of a task: a one-off line has no name.
    fn tasks(rows: Vec<CommandRow>) -> Vec<CommandRow> {
        rows.into_iter()
            .map(|mut run| {
                run.name = Some("build".into());
                run
            })
            .collect()
    }

    #[test]
    fn a_one_off_line_is_never_arranged_and_another_agent_s_run_only_when_none_is_asked() {
        let mut rows = tasks(vec![
            row("mine", "running", 1, None),
            row("theirs", "running", 2, None),
            row("done", "exited", 3, Some(4)),
        ]);
        rows[1].agent = "b".into();
        let mut lines = vec![
            row("line", "running", 5, None),
            row("old", "exited", 6, Some(7)),
        ];
        rows.append(&mut lines);

        let all = arrange_of(&rows, None, &HashMap::new());
        assert_eq!(runs(&all.running), ["mine", "theirs"]);
        assert_eq!(runs(&all.kept), ["done"]);
        let mine = arrange_of(&rows, Some("a"), &HashMap::new());
        assert_eq!(runs(&mine.running), ["mine"]);
        assert_eq!(runs(&mine.kept), ["done"]);
        assert_eq!(
            runs(&arrange_of(&rows, Some("c"), &HashMap::new()).running),
            [] as [&str; 0]
        );
    }

    #[test]
    fn a_task_the_user_ran_is_arranged_whichever_agent_is_shown() {
        let mut rows = tasks(vec![
            row("mine", "running", 1, None),
            row("user", "running", 2, None),
        ]);
        rows[1].agent = String::new();

        assert_eq!(
            runs(&arrange_of(&rows, Some("a"), &HashMap::new()).running),
            ["mine", "user"]
        );
        assert_eq!(
            runs(&arrange_of(&rows, Some("c"), &HashMap::new()).running),
            ["user"]
        );
    }

    #[test]
    fn the_runs_of_the_agents_under_the_one_shown_are_listed_after_its_own() {
        // a leads the session b, which launched the child c; d is another tree's.
        let mut rows = tasks(vec![
            row("child", "running", 1, None),
            row("led", "running", 2, None),
            row("own", "running", 3, None),
            row("other", "running", 4, None),
            row("led-ended", "exited", 5, Some(9)),
            row("own-ended", "exited", 6, Some(7)),
        ]);
        for (at, agent) in [(0, "c"), (1, "b"), (3, "d"), (4, "b")] {
            rows[at].agent = agent.into();
        }
        let parents: HashMap<String, String> = [("b", "a"), ("c", "b")]
            .into_iter()
            .map(|(child, parent)| (child.to_owned(), parent.to_owned()))
            .collect();

        let pilot = arrange_of(&rows, Some("a"), &parents);
        assert_eq!(runs(&pilot.running), ["own", "child", "led"]);
        assert_eq!(runs(&pilot.kept), ["own-ended", "led-ended"]);
        let led = arrange_of(&rows, Some("b"), &parents);
        assert_eq!(runs(&led.running), ["led", "child"]);
        assert_eq!(runs(&led.kept), ["led-ended"]);
        let child = arrange_of(&rows, Some("c"), &parents);
        assert_eq!(runs(&child.running), ["child"]);
    }

    fn runs(rows: &[&CommandRow]) -> Vec<String> {
        rows.iter().map(|row| row.run.clone()).collect()
    }

    #[test]
    fn running_come_first_then_the_last_five_finished_the_latest_first() {
        let rows = tasks(vec![
            row("e1", "exited", 10, Some(20)),
            row("r1", "running", 15, None),
            row("e2", "exited", 11, Some(30)),
            row("e3", "exited", 12, Some(40)),
            row("e4", "exited", 13, Some(50)),
            row("r2", "running", 16, None),
            row("e5", "stopped", 14, Some(60)),
            row("e6", "exited", 15, Some(70)),
        ]);
        let arranged = arrange(&rows);
        assert_eq!(runs(&arranged.running), ["r1", "r2"]);
        assert_eq!(
            runs(&arranged.kept),
            ["e6", "e5", "e4", "e3", "e2"],
            "the latest first, the sixth left out"
        );
    }
}
