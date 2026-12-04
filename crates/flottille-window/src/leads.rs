//! What the window says of the sessions a pilot leads (`docs/design.md` §10, "A pilot sums up"):
//! the summary on its sidebar row, and one short row each among its Agents, in the rail of its
//! page: the state mark, the session's own title, what it waits for when that is the user or
//! someone named, its pull request when its checks failed and the last run it followed when it
//! ended red. A click opens the session. A
//! session launched on another machine has its row there already, which takes the last two. A row
//! sits under its pilot's, indented and joined by the branch line as a child's is, after the
//! pilot's own children. Rows unfold, fold away and slide; what they say fades as it changes and
//! folds away as it leaves.

use std::collections::{HashMap, HashSet};

use gpui_design_system::motion::PANEL;
use gpui_design_system::{
    Icon, Item, Listing, Type as _, changed, fade, hoverable, icon, palette, presence, space,
    tipped_when_cut,
};
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, ElementId, Entity, InteractiveElement as _,
    IntoElement as _, ParentElement as _, SharedString, StatefulInteractiveElement as _,
    Styled as _, TestSupportExt as _, WeakEntity, Window, div, px,
};

use crate::model::{RedRun, Session};
use crate::session::{
    FIRST_LINE, Launch, Lines, RAIL_ROW, SessionPage, mark_column, second_line_column, tied,
};
use crate::shell::{Selection, Shell};
use crate::state::{AgentState, StateIcon, Status};

/// The element id of a led session's row among its pilot's Agents, labelled with its title; `key`
/// is the led session's row id. A session of another machine launched from here keeps the row of
/// its launch, which takes only what [`led_waits_id`] and [`led_pull_id`] name.
pub fn led_row_id(key: &str) -> ElementId {
    ElementId::Name(format!("rail-led-{key}").into())
}

/// The element id of the place a row unfolds in, folds away from and slides in.
pub fn led_item_id(key: &str) -> ElementId {
    ElementId::Name(format!("rail-led-item-{key}").into())
}

/// The element id of what a led session waits for, when that is the user or someone named.
pub fn led_waits_id(key: &str) -> ElementId {
    ElementId::Name(format!("rail-led-waits-{key}").into())
}

/// The element id of a led session's pull request whose checks failed: `#12, checks failing`.
pub fn led_pull_id(key: &str) -> ElementId {
    ElementId::Name(format!("rail-led-pull-{key}").into())
}

/// The element id of the last run a led session followed, while it ended red: `Run 900 of api,
/// ended failure`.
pub fn led_run_id(key: &str) -> ElementId {
    ElementId::Name(format!("rail-led-run-{key}").into())
}

/// What a pilot's page says of one session it leads.
#[derive(Clone, Debug, PartialEq)]
pub struct LedLine {
    /// The led session's row id.
    pub key: String,
    /// Its state: `None` at rest.
    pub mark: Option<AgentState>,
    /// Its own title.
    pub title: String,
    /// What it waits for, when that is the user or someone named: `needs you: a permission`,
    /// `waits for Maya · review of #12`.
    pub waits: Option<String>,
    /// The number of its pull request, while its checks failed.
    pub failing: Option<u64>,
    /// The last run it followed, while it ended red.
    pub red_run: Option<RedRun>,
}

/// Whether `session` is one its pilot `pilot` leads, as its summary counts and its Agents list:
/// live, and neither a child its tree launched on another machine nor one in another project,
/// which sits among that project's rows and says who leads it there.
fn led_by(session: &Session, pilot: &str) -> bool {
    session.pilot.as_deref() == Some(pilot)
        && session.id != pilot
        && !session.ended
        && !session.led_from_elsewhere
        && !session.child
}

/// The pull request of `session` whose checks failed, as its tree's line says it.
fn failing(session: &Session) -> Option<u64> {
    let pull = session.subject.as_ref()?.pull.as_ref()?;
    (pull.mark.as_deref() == Some("failing")).then_some(pull.number)
}

/// What `session` waits for that the user can act on: the user themselves, or someone named. A
/// wait for checks, a run, a timer or a quota says nothing here: its mark does. Nor does a need
/// of the user that nothing here names, which its mark already says.
fn waits_on_someone(session: &Session) -> Option<String> {
    match session.mark? {
        AgentState::NeedsYou => session.needs.map(|what| format!("needs you: {what}")),
        // Whom it waits on, as its sidebar row's line says it.
        AgentState::Blocked => session.blocked.as_ref().map(|blocked| blocked.line()),
        AgentState::Waiting if session.waits == crate::model::PAUSED => Some(session.waits.clone()),
        _ => None,
    }
}

/// The sessions the pilot `pilot` leads, in launch order.
pub fn led_lines<'a>(pilot: &str, sessions: impl IntoIterator<Item = &'a Session>) -> Vec<LedLine> {
    // One led from another project is in its pilot's panel too: it has no row of the sidebar.
    let mut led: Vec<&Session> = sessions
        .into_iter()
        .filter(|s| {
            led_by(s, pilot)
                || (s.led_from_elsewhere
                    && s.pilot.as_deref() == Some(pilot)
                    && !s.ended
                    && !s.child)
        })
        .collect();
    led.sort_by(|a, b| a.created_at.cmp(&b.created_at).then(a.id.cmp(&b.id)));
    led.dedup_by(|a, b| a.id == b.id);
    led.into_iter()
        .map(|session| LedLine {
            key: session.id.clone(),
            mark: session.mark,
            title: session.title.clone(),
            waits: waits_on_someone(session),
            failing: failing(session),
            red_run: session.red_run.clone(),
        })
        .collect()
}

/// The sessions the session `pilot` leads, as its page's Agents list them. The page of a session
/// of another machine is that machine's: its tree holds those of its own machine, each by its id
/// there, which their lines take, as a local page's tree holds a local one (#1537).
pub fn led_lines_of(snapshot: &crate::model::Snapshot, pilot: &str) -> Vec<LedLine> {
    let rows = || snapshot.sessions.iter().chain(&snapshot.elsewhere);
    let machine_of = |id: &str| {
        rows()
            .find(|row| row.id == id)
            .and_then(|row| row.elsewhere.as_ref())
            .filter(|there| !there.here)
            .map(|there| (there.machine.clone(), there.agent.clone()))
    };
    let mut lines = led_lines(pilot, rows());
    if let Some((machine, _)) = machine_of(pilot) {
        for line in &mut lines {
            if let Some((_, agent)) = machine_of(&line.key).filter(|(there, _)| *there == machine) {
                line.key = agent;
            }
        }
    }
    lines
}

/// What each pilot says of the sessions it leads, by its row id, from the tree's lines alone, as
/// every client says it (`flottille_core::leads`): the same sessions its Agents list, wherever
/// their rows sit, a check red when the pull request its line says has failing checks or the last
/// run it followed ended red. A pilot that leads none has none.
pub fn summaries<'a>(
    sessions: impl IntoIterator<Item = &'a Session>,
) -> HashMap<String, Vec<flottille_core::leads::Part>> {
    let sessions: Vec<&Session> = sessions.into_iter().collect();
    let mut led: HashMap<&str, Vec<&Session>> = HashMap::new();
    for session in &sessions {
        if let Some(pilot) = session.pilot.as_deref()
            && led_by(session, pilot)
            && !led
                .get(pilot)
                .is_some_and(|counted| counted.iter().any(|s| s.id == session.id))
        {
            led.entry(pilot).or_default().push(session);
        }
    }
    sessions
        .iter()
        .filter_map(|pilot| {
            let counted: Vec<flottille_core::leads::Led> = led
                .get(pilot.id.as_str())?
                .iter()
                .map(|session| flottille_core::leads::Led {
                    needs_you: session.mark == Some(AgentState::NeedsYou),
                    red: failing(session).is_some(),
                    run_red: session.red_run.is_some(),
                    blocked_by: session
                        .blocked
                        .as_ref()
                        .map(|blocked| blocked.by.clone())
                        .unwrap_or_default(),
                })
                .collect();
            let summary = flottille_core::leads::summary(&counted, pilot.held)?;
            Some((pilot.id.clone(), summary))
        })
        .collect()
}

/// [`summaries`] of every session of `snapshot`, this machine's and the other machines'.
pub fn summaries_of(
    snapshot: &crate::model::Snapshot,
) -> HashMap<String, Vec<flottille_core::leads::Part>> {
    summaries(snapshot.sessions.iter().chain(&snapshot.elsewhere))
}

/// What the rows of the led sessions hold: the rows as they come, fold and slide, the mark of
/// each, which fades from a state to the next, and the last words of what folds away.
#[derive(Default)]
pub struct LedRows {
    /// The lines as the page last said them; `None` before it said any.
    lines: Option<Vec<LedLine>>,
    /// The rows drawn: the lines but those a launch's row says.
    rows: Listing<LedLine>,
    marks: HashMap<String, Entity<StateIcon>>,
    statuses: HashMap<String, Entity<Status>>,
    /// The last wait each row said, and the state whose ink it took.
    asked: HashMap<String, (SharedString, AgentState)>,
    /// The state whose ink the words of each session took last: the one it waits for, and a need
    /// of the user nothing here names, which its mark says.
    inks: HashMap<String, AgentState>,
    /// The last failing pull request each row said.
    failed: HashMap<String, u64>,
    /// The last red run each row said.
    ran: HashMap<String, RedRun>,
}

/// What a led session's row says beyond its title, the same on a row of its own and on the row of
/// a launch on another machine.
pub(crate) struct Facts {
    /// What it waits for now.
    pub waits: Option<SharedString>,
    /// The state whose ink the last words take, which they keep as they leave.
    pub ink: Option<AgentState>,
    /// Its failing pull request, drawn while it unfolds and folds away.
    pub pull: Option<AnyElement>,
    /// The last run it followed that ended red, drawn as the pull request is.
    pub run: Option<AnyElement>,
}

impl LedRows {
    /// Takes the lines as they are now, and moves each mark to its new state.
    pub fn set<V: 'static>(&mut self, lines: Vec<LedLine>, cx: &mut Context<V>) {
        for line in &lines {
            let state = line.mark.unwrap_or(AgentState::Idle);
            match self.statuses.get(&line.key) {
                Some(status) => {
                    if status.read(cx).state() != state {
                        status.update(cx, |status, cx| status.set(state, cx));
                    }
                }
                None => {
                    let status = cx.new(|_| Status::new(state));
                    let mark = cx.new(|cx| StateIcon::new(status.clone(), cx));
                    self.statuses.insert(line.key.clone(), status);
                    self.marks.insert(line.key.clone(), mark);
                }
            }
            if let Some(waits) = &line.waits {
                self.asked
                    .insert(line.key.clone(), (waits.clone().into(), state));
            }
            if line.waits.is_some() || state == AgentState::NeedsYou {
                self.inks.insert(line.key.clone(), state);
            }
            if let Some(number) = line.failing {
                self.failed.insert(line.key.clone(), number);
            }
            if let Some(run) = &line.red_run {
                self.ran.insert(line.key.clone(), run.clone());
            }
        }
        self.lines = Some(lines);
    }

    /// Takes the rows to draw, the lines but those of `listed`: a new one unfolds, one that moved
    /// slides, and one that is missing folds away, be its session led no more or its launch's row
    /// come to say it. Only a drawn frame takes them, so that a row the launch's row says from the
    /// first is never one that folds away.
    pub(crate) fn sync<T>(&mut self, listed: &HashMap<String, T>, cx: &App) {
        let Some(lines) = &self.lines else {
            return;
        };
        self.rows.sync(
            lines
                .iter()
                .filter(|line| !listed.contains_key(&line.key))
                .map(|line| (line.key.clone(), line.clone())),
            cx.background_executor().now(),
            cx.reduce_motion(),
        );
        // A row gone for good takes its mark and its words with it; a launch's row keeps its.
        let kept: HashSet<String> = self
            .rows
            .rows()
            .map(|row| row.key.to_owned())
            .chain(lines.iter().map(|line| line.key.clone()))
            .chain(listed.keys().cloned())
            .collect();
        self.marks.retain(|key, _| kept.contains(key));
        self.statuses.retain(|key, _| kept.contains(key));
        self.asked.retain(|key, _| kept.contains(key));
        self.inks.retain(|key, _| kept.contains(key));
        self.failed.retain(|key, _| kept.contains(key));
        self.ran.retain(|key, _| kept.contains(key));
    }

    /// The title of the led session `key`, as its pilot was last given it.
    pub(crate) fn title_of(&self, key: &str) -> Option<&str> {
        self.lines
            .iter()
            .flatten()
            .find(|line| line.key == key)
            .map(|line| line.title.as_str())
    }

    /// The keys of the rows drawn, in the order drawn.
    pub(crate) fn keys(&self) -> impl Iterator<Item = &str> {
        self.rows.rows().map(|row| row.key)
    }

    /// What the session `key` says beyond its title, while it is one the pilot leads.
    pub(crate) fn facts(&self, key: &str, window: &mut Window, cx: &mut App) -> Facts {
        let line = self.lines.iter().flatten().find(|line| line.key == key);
        self.said(key, line, window, cx)
    }

    fn said(&self, key: &str, line: Option<&LedLine>, window: &mut Window, cx: &mut App) -> Facts {
        let failing = line.and_then(|line| line.failing);
        let t = fade(
            ElementId::Name(format!("rail-led-pull-fade-{key}").into()),
            failing.is_some(),
            PANEL,
            window,
            cx,
        );
        let pull = failing
            .or_else(|| self.failed.get(key).copied().filter(|_| t > 0.0))
            .map(|number| {
                red_mark(
                    led_pull_id(key),
                    format!("#{number}, checks failing"),
                    format!("#{number}"),
                    t,
                    cx,
                )
            });
        let red_run = line.and_then(|line| line.red_run.as_ref());
        let t = fade(
            ElementId::Name(format!("rail-led-run-fade-{key}").into()),
            red_run.is_some(),
            PANEL,
            window,
            cx,
        );
        let run = red_run
            .or_else(|| self.ran.get(key).filter(|_| t > 0.0))
            .map(|run| {
                // `Run 900` on the row, its repository and how it ended in its label.
                let short = run.name.split(" of ").next().unwrap_or_default().to_owned();
                red_mark(
                    led_run_id(key),
                    format!("{}, ended {}", run.name, run.result),
                    short,
                    t,
                    cx,
                )
            });
        Facts {
            waits: line
                .and_then(|line| line.waits.clone())
                .map(SharedString::from),
            ink: self.inks.get(key).copied(),
            pull,
            run,
        }
    }

    /// The rows [`LedRows::sync`] took, each tied to its pilot by the lines of `lines`, as a
    /// child's row is.
    pub(crate) fn draw(
        &mut self,
        lines: &HashMap<String, Lines>,
        shell: Option<WeakEntity<Shell>>,
        page: WeakEntity<SessionPage>,
        window: &mut Window,
        cx: &mut App,
    ) -> Vec<AnyElement> {
        let p = palette(cx);
        let mut drawn = Vec::new();
        for slot in self.rows.rows() {
            let (key, line) = (slot.key, slot.value);
            let facts = self.said(key, Some(line), window, cx);
            let title = SharedString::from(line.title.clone());
            let title_id = ElementId::Name(format!("rail-led-title-{key}").into());
            // A new title fades in over the old one.
            let renamed = changed(&title_id, &title, window, cx);
            let heading = tipped_when_cut(
                div()
                    .id(title_id)
                    .flex_1()
                    .min_w_0()
                    .medium()
                    .text_size(px(13.))
                    .text_ellipsis()
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .opacity(renamed)
                    .child(title.clone()),
                title.clone(),
                window,
                cx,
            );
            // The line under the title is there only while there is something to do.
            let waits = self.asked.get(key).map(|(last, state)| {
                let said = facts.waits.clone().unwrap_or_else(|| last.clone());
                let id = led_waits_id(key);
                let shown = changed(&id, &said, window, cx);
                let words = tipped_when_cut(
                    div()
                        .id(ElementId::Name(format!("rail-led-words-{key}").into()))
                        .mono(11.)
                        .text_color(state.colors(&p).0)
                        .text_ellipsis()
                        .overflow_hidden()
                        .opacity(shown)
                        .child(said.clone()),
                    said.clone(),
                    window,
                    cx,
                );
                div().id(id).aria_label(said).child(words).test_support()
            });
            let below = presence(
                ElementId::Name(format!("rail-led-waits-block-{key}").into()),
                facts.waits.is_some(),
                div().children(waits),
            );
            let (shell, page, session) = (shell.clone(), page.clone(), key.to_owned());
            let named_title = line.title.clone();
            let row = div()
                .id(ElementId::Name(format!("rail-led-row-{key}").into()))
                .w_full()
                .h(px(RAIL_ROW))
                .flex()
                .items_center()
                .gap(space::SM)
                .pl(space::SM)
                .pr(space::XS)
                .rounded(px(8.))
                .cursor_pointer()
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        // Its icon on the first line, where its turn meets it (#1641); each line
                        // clips its own words, and the icon's pulse is not clipped.
                        .child(
                            div()
                                .h(px(FIRST_LINE))
                                .flex()
                                .items_center()
                                .child(mark_column(div().children(self.marks.get(key).cloned())))
                                .child(heading)
                                .children(facts.pull)
                                .children(facts.run),
                        )
                        .child(second_line_column(below)),
                )
                // It opens in its pilot's page, as an agent of its tree does, read on its own
                // machine (#1537).
                .on_click(move |_, window, cx| {
                    let (Some(shell), Some(page)) = (shell.as_ref(), page.upgrade()) else {
                        return;
                    };
                    let (session, title) = (session.clone(), named_title.clone());
                    let launcher = page.read(cx).id().to_owned();
                    shell
                        .update(cx, |shell, cx| match shell.launch_of_row(&session) {
                            Some((machine, agent)) => {
                                let launch = Launch {
                                    key: session,
                                    agent,
                                    launcher,
                                    title,
                                };
                                shell.show_launch(&page, machine, launch, cx)
                            }
                            None => shell.open(Selection::Session(session), window, cx),
                        })
                        .ok();
                });
            let named = div()
                .id(led_row_id(key))
                .aria_label(title)
                .flex_1()
                .min_w_0()
                .child(hoverable(row, move |d, t| d.bg(p.hover.opacity(t))))
                .test_support();
            let tie = lines.get(key).cloned().unwrap_or_default();
            // Its icon moves up with its first line as what it waits for unfolds under it. The
            // line under the title is drawn whenever `waits` is set: `set` keeps what it says
            // (`asked`) for every line whose `waits` is set, before any frame draws it.
            let second = fade(
                format!("rail-led-lines-{key}"),
                facts.waits.is_some(),
                PANEL,
                window,
                cx,
            );
            // Its icon as drawn in this frame, swaps included; a row has its icon from its first
            // line on.
            let glyph = self
                .marks
                .get(key)
                .map_or(0., |mark| mark.read(cx).drawn(cx));
            let turn = crate::session::Turn { second, glyph };
            let named = tied(key, 1, Some(turn), &tie, p, named, cx);
            drawn.push(Item::new(led_item_id(key), slot.placement, named).into_any_element());
        }
        drawn
    }
}

/// What ended red on a led session's row, `words` and a cross, unfolding and fading in as `t`
/// goes from 0 to 1: its failing pull request, or the last run it followed.
fn red_mark(id: ElementId, label: String, words: String, t: f32, cx: &App) -> AnyElement {
    let p = palette(cx);
    div()
        .id(id)
        .aria_label(SharedString::from(label))
        .flex()
        .flex_none()
        .items_center()
        .gap(space::XS)
        .max_w(px(80.) * t)
        .ml(space::XS * t)
        .opacity(t)
        .overflow_hidden()
        .whitespace_nowrap()
        .mono(11.)
        .text_color(p.faint)
        .child(SharedString::from(words))
        .child(icon(Icon::Close).size(px(11.)).text_color(p.fail))
        .test_support()
        .into_any_element()
}
