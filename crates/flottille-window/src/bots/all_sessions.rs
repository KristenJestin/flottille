//! All the sessions of a bot (#2689), in the panel over its page, from its "⋯": those that wait for the
//! user, those at work, those at rest and those that ended, each with the task it is for or none. What
//! is listed and in what order is its daemon's (`bot.sessions`); a field finds one by its title, and
//! one chosen opens in the same panel (`shell/bot_sessions.rs`).

use std::collections::{HashMap, HashSet};

use gpui_design_system::listing::Placement;
use gpui_design_system::{
    EmptyLine, FollowFocus, Group, Item, ListRow, Listing, SearchField, Skeleton, awaiting,
    follow_theme, fuzzy, palette, presence_of, space,
};
use gpui_kit::base::input::{InputEvent, InputState};
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, ElementId, Entity, InteractiveElement, IntoElement,
    ParentElement, Render, ScrollHandle, SharedString, StatefulInteractiveElement as _, Styled,
    Subscription, TestSupportExt as _, WeakEntity, Window, div,
};
use serde_json::Value;

use crate::a11y::Told as _;
use crate::design::{self, Scale as _, radius, step};
use crate::model::{Session, Snapshot};
use crate::sentences::say;
use crate::shell::Shell;
use crate::sight::in_sight;
use crate::state::{AgentState, StateIcon, Status};

/// The panel's content, its field, and what closes it.
pub const LIST: &str = "bot-sessions";
pub const FIND: &str = "bot-sessions-find";
pub const CLOSE: &str = "bot-sessions-close";
/// The line that says why nothing is listed.
pub const NONE: &str = "bot-sessions-none";

/// The line of the session `id`.
pub fn line_id(id: &str) -> ElementId {
    ElementId::Name(format!("bot-sessions-line-{id}").into())
}

/// A part of the list, in the daemon's order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Part {
    WaitingForYou,
    AtWork,
    AtRest,
    Done,
}

const PARTS: [Part; 4] = [Part::WaitingForYou, Part::AtWork, Part::AtRest, Part::Done];

impl Part {
    fn code(self) -> &'static str {
        match self {
            Part::WaitingForYou => "waiting_for_you",
            Part::AtWork => "at_work",
            Part::AtRest => "at_rest",
            Part::Done => "done",
        }
    }

    fn said(self) -> &'static str {
        match self {
            Part::WaitingForYou => say!("bot_sessions.waiting_for_you"),
            Part::AtWork => say!("bot_sessions.at_work"),
            Part::AtRest => say!("bot_sessions.at_rest"),
            Part::Done => say!("bot_sessions.done"),
        }
    }

    /// Its heading.
    pub fn heading(self) -> ElementId {
        ElementId::Name(format!("bot-sessions-{}", self.code()).into())
    }
}

/// A session as the list says it.
#[derive(Clone, Debug, PartialEq)]
pub struct Line {
    pub id: String,
    pub title: String,
    pub part: Part,
    state: AgentState,
    /// Its machine, as the bot's names it: `None` for the bot's own.
    machine: Option<String>,
    /// The title of the task it is for.
    task: Option<String>,
    /// Its last exchange, or its end.
    at: u64,
}

impl Line {
    fn read(value: &Value) -> Option<Line> {
        let text = |key: &str| value[key].as_str().map(str::to_owned);
        let part = PARTS
            .into_iter()
            .find(|part| value["group"] == part.code())?;
        let state = match (part, value["state"].as_str()) {
            (Part::WaitingForYou, _) => AgentState::NeedsYou,
            (Part::AtWork, _) => AgentState::Running,
            (Part::AtRest, _) => AgentState::Idle,
            (Part::Done, Some("failed")) => AgentState::Failed,
            (Part::Done, _) => AgentState::Completed,
        };
        Some(Line {
            id: text("id")?,
            title: text("title").unwrap_or_default(),
            part,
            state,
            machine: text("machine"),
            task: value["task"]["title"].as_str().map(str::to_owned),
            at: value["at"].as_u64().unwrap_or(0),
        })
    }

    /// The lines of an answer of `bot.sessions`; a part this window does not know is left aside.
    pub fn of(answer: &Value) -> Vec<Line> {
        let sessions = answer["sessions"].as_array().into_iter().flatten();
        sessions.filter_map(Line::read).collect()
    }

    /// Those this window knows of the bot `bot`, whose machine is of before `bot.sessions`: with no
    /// task, and of those that ended the last ones.
    pub fn known(snapshot: &Snapshot, bot: &str) -> Vec<Line> {
        let this = snapshot.this_machine.as_ref();
        let own = snapshot
            .bot(bot)
            .and_then(|bot| bot.machine.as_ref())
            .or(this);
        let line = |session: &Session, part: Part, state: AgentState| {
            let there = session.elsewhere.as_ref();
            let machine = there.map(|there| &there.machine).or(this);
            Line {
                id: there.map_or_else(|| session.id.clone(), |there| there.agent.clone()),
                title: session.title.clone(),
                part,
                state,
                machine: machine.filter(|machine| Some(*machine) != own).cloned(),
                task: None,
                at: match part {
                    Part::Done => session.ended_at,
                    _ => session.active_at,
                },
            }
        };
        let (live, ended) = snapshot.sessions_of_bot(bot);
        let live = live.into_iter().map(|session| match session.mark {
            Some(AgentState::NeedsYou) => line(session, Part::WaitingForYou, AgentState::NeedsYou),
            Some(AgentState::Running) => line(session, Part::AtWork, AgentState::Running),
            _ => line(session, Part::AtRest, AgentState::Idle),
        });
        let mut lines: Vec<Line> = live.collect();
        lines.sort_by_key(|line| PARTS.iter().position(|part| *part == line.part));
        let over = ended.into_iter();
        lines.extend(over.map(|session| line(session, Part::Done, AgentState::Completed)));
        lines
    }

    /// What is under its title: the task it is for, unless it says the same, and its machine.
    fn said(&self) -> Option<String> {
        let task = self.task.as_ref().filter(|task| **task != self.title);
        match (task, &self.machine) {
            (Some(task), Some(machine)) => Some(say!(
                "bot_sessions.for_task_there",
                task = task,
                machine = machine
            )),
            (Some(task), None) => Some(say!("bot_sessions.for_task", task = task)),
            (None, Some(machine)) => Some(say!("bot_sessions.there", machine = machine)),
            (None, None) => None,
        }
    }

    fn titled(&self) -> SharedString {
        match self.title.is_empty() {
            true => say!("bot_sessions.untitled").into(),
            false => self.title.clone().into(),
        }
    }
}

/// A line found, with the pieces of its title that were typed.
type Found = (Line, Option<Vec<(String, bool)>>);

pub struct AllSessions {
    shell: WeakEntity<Shell>,
    bot: String,
    name: SharedString,
    /// The bot's machine: `None` for this one.
    machine: Option<String>,
    /// `None` until they were read.
    lines: Option<Vec<Line>>,
    /// Why they could not be, while none was.
    refused: Option<SharedString>,
    /// They are being read; and something happened since that was asked.
    asked: bool,
    stale: bool,
    search: Entity<InputState>,
    query: SharedString,
    folded: HashSet<Part>,
    lists: [Listing<Found>; 4],
    marks: HashMap<String, (Entity<Status>, Entity<StateIcon>)>,
    scroll: ScrollHandle,
    _typed: Subscription,
}

impl AllSessions {
    pub(crate) fn new(
        shell: WeakEntity<Shell>,
        bot: &crate::model::Bot,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let search = cx.new(|cx| {
            let mut input = InputState::new(window, cx);
            follow_theme(&mut input, cx);
            input
        });
        let typed = cx.subscribe(&search, |this, input, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                let query = input.read(cx).value();
                if query != this.query {
                    this.query = query;
                    cx.notify();
                }
            }
        });
        Self {
            shell,
            bot: bot.id.clone(),
            name: bot.name.clone().into(),
            machine: bot.machine.clone(),
            lines: None,
            refused: None,
            asked: false,
            stale: false,
            search,
            query: SharedString::default(),
            folded: HashSet::new(),
            lists: Default::default(),
            marks: HashMap::new(),
            scroll: ScrollHandle::new(),
            _typed: typed,
        }
    }

    /// The bot whose sessions these are.
    pub fn bot(&self) -> &str {
        &self.bot
    }

    pub(crate) fn machine(&self) -> Option<&str> {
        self.machine.as_deref()
    }

    pub fn search(&self) -> &Entity<InputState> {
        &self.search
    }

    /// Every session of the bot, as last read.
    pub fn lines(&self) -> &[Line] {
        self.lines.as_deref().unwrap_or_default()
    }

    /// Something happened: whether to ask for them now. While they are being read, they are once
    /// more when that is answered.
    pub(crate) fn asks(&mut self) -> bool {
        self.stale = self.asked;
        !std::mem::replace(&mut self.asked, true)
    }

    /// What was asked came: whether to ask once more.
    pub(crate) fn answered(
        &mut self,
        answer: Result<Vec<Line>, String>,
        cx: &mut Context<Self>,
    ) -> bool {
        self.asked = false;
        match answer {
            Ok(lines) => {
                let known: HashSet<&str> = lines.iter().map(|line| line.id.as_str()).collect();
                self.marks.retain(|id, _| known.contains(id.as_str()));
                if self.lines.as_ref() != Some(&lines) || self.refused.is_some() {
                    self.refused = None;
                    self.lines = Some(lines);
                    cx.notify();
                }
            }
            // Those read before stay.
            Err(why) if self.lines.is_none() => {
                self.refused = Some(why.into());
                cx.notify();
            }
            Err(_) => {}
        }
        std::mem::take(&mut self.stale)
    }

    /// The mark of the session `id` in `state`, made the first time and moved as it changes.
    fn mark(&mut self, id: &str, state: AgentState, cx: &mut App) -> Entity<StateIcon> {
        let (status, icon) = self.marks.entry(id.to_owned()).or_insert_with(|| {
            let status = cx.new(|_| Status::new(state));
            let icon = cx.new(|cx| StateIcon::new(status.clone(), cx));
            (status, icon)
        });
        if status.read(cx).state() != state {
            status.update(cx, |status, cx| status.set(state, cx));
        }
        icon.clone()
    }

    fn row(
        &mut self,
        (line, pieces): Found,
        placement: Placement,
        now: u64,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = palette(cx);
        let id = line_id(&line.id);
        let mark = self.mark(&line.id, line.state, cx);
        let (opens, shell) = (line.clone(), self.shell.clone());
        let mut row = ListRow::new(id.clone(), line.titled())
            .leading(mark)
            .decorate(|row| row.min_h(design::PANEL_LINE))
            .on_click(move |_, window, cx| {
                shell
                    .update(cx, |shell, cx| {
                        shell.open_listed_session(&opens.id, opens.machine.as_deref(), window, cx)
                    })
                    .ok();
            });
        if let Some(pieces) = pieces {
            row = row.pieces(pieces);
        }
        if let Some(said) = line.said() {
            row = row.line(said);
        }
        // One at work, or that waits, is so now.
        if matches!(line.part, Part::AtRest | Part::Done) {
            let when = SharedString::from(crate::message_times::brief(line.at, now));
            row = row.trailing(
                div()
                    .id(ElementId::Name(format!("{id}-when").into()))
                    .text_small()
                    .text_color(p.faint)
                    .reads(when.clone())
                    .child(when)
                    .test_support(),
            );
        }
        let part = |part: &str| ElementId::Name(format!("{id}-{part}").into());
        let seen = in_sight(part("sight"), row).tall(design::PANEL_LINE);
        Item::new(part("item"), placement, seen)
            .gap(design::list::BETWEEN)
            .into_any_element()
    }

    /// The part `at` of the list: its heading, which folds it, and its card. It comes and goes with
    /// what it holds.
    fn part(&mut self, at: usize, query: &str, cx: &mut Context<Self>) -> AnyElement {
        let part = PARTS[at];
        let found = self.lines().iter().filter(|line| line.part == part);
        let found = found.filter_map(|line| {
            let hit = fuzzy::find(query, &line.title, "")?;
            let pieces = (!query.is_empty()).then(|| hit.pieces(&line.title));
            Some((line.id.clone(), (line.clone(), pieces)))
        });
        let found: Vec<(String, Found)> = found.collect();
        let count = found.len();
        let clock = cx.background_executor().now();
        self.lists[at].sync(found, clock, cx.reduce_motion());
        let drawn: Vec<(Found, Placement)> = self.lists[at]
            .rows()
            .map(|row| (row.value.clone(), row.placement))
            .collect();
        let now = crate::shell::now_ms();
        let rows = drawn
            .into_iter()
            .map(|(found, placement)| self.row(found, placement, now, cx))
            .collect();
        let card = div()
            .rounded(radius::CARD)
            .bg(design::on_raised(palette(cx)).card)
            .p(space::XS)
            .child(crate::tree::lines(rows));
        // What is found is never folded away.
        let open = !query.is_empty() || !self.folded.contains(&part);
        let this = cx.entity().downgrade();
        Group::new(part.heading(), part.said(), count)
            .gap(space::LG)
            .open(open)
            .on_toggle(move |open, _, cx| {
                this.update(cx, |this, cx| {
                    match open {
                        true => this.folded.remove(&part),
                        false => this.folded.insert(part),
                    };
                    cx.notify();
                })
                .ok();
            })
            .child(card)
            .into_any_element()
    }

    /// Why no session is shown, when none is.
    fn none(&self, query: &str) -> Option<SharedString> {
        if let Some(why) = &self.refused {
            return Some(say!("bot_sessions.not_read", why = why).into());
        }
        let lines = self.lines.as_ref()?;
        if lines.is_empty() {
            return Some(say!("bot_sessions.none", bot = self.name).into());
        }
        let found = |line: &Line| fuzzy::find(query, &line.title, "").is_some();
        (!lines.iter().any(found)).then(|| say!("bot_sessions.not_found").into())
    }

    fn header(&self, cx: &App) -> impl IntoElement + use<> {
        let shell = self.shell.clone();
        div()
            .id("bot-sessions-header")
            .flex_none()
            .h(design::HEADER)
            .pl(space::XL)
            .pr(step::WIDE)
            .flex()
            .items_center()
            .gap(space::MD)
            .child(crate::session::before_title(self.name.clone(), cx))
            .child(
                div()
                    .id("bot-sessions-title")
                    .flex_1()
                    .text_interface()
                    .font_weight(design::LABEL)
                    .reads(say!("bot_page.sessions"))
                    .child(say!("bot_page.sessions"))
                    .test_support(),
            )
            .child(
                gpui_design_system::Button::icon(
                    CLOSE,
                    gpui_design_system::Icon::Close,
                    say!("bot_sessions.close"),
                )
                .on_click(move |_, window, cx| {
                    shell
                        .update(cx, |shell, cx| shell.close_panel(window, cx))
                        .ok();
                }),
            )
    }
}

impl Render for AllSessions {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let query = self.query.trim().to_owned();
        let parts: Vec<AnyElement> = (0..PARTS.len())
            .map(|at| self.part(at, &query, cx))
            .collect();
        let none = presence_of("bot-sessions-none-block", self.none(&query), |said| {
            EmptyLine::new(NONE, crate::glyphs::SESSION, said).into_any_element()
        })
        .space(space::LG);
        let waits = self.lines.is_none() && self.refused.is_none();
        let listed = div().flex().flex_col().child(none).child(
            div()
                .pt(space::LG)
                .flex()
                .flex_col()
                .gap(space::LG)
                .children(parts),
        );
        let column = div()
            .id("bot-sessions-scroll")
            .track_scroll(&self.scroll)
            .size_full()
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .px(space::XL)
            .pb(space::XL)
            .child(
                div().flex_none().child(
                    SearchField::new(FIND, &self.search, say!("bot_sessions.find"))
                        .placeholder(say!("bot_sessions.find")),
                ),
            )
            .child(
                div().flex_none().child(awaiting(
                    "bot-sessions-awaiting",
                    waits,
                    div().pt(space::LG).child(
                        Skeleton::new("bot-sessions-skeleton")
                            .h(design::PANEL_LINE + design::PANEL_LINE),
                    ),
                    listed,
                )),
            )
            .test_support();
        div()
            .id(LIST)
            .size_full()
            .flex()
            .flex_col()
            .child(self.header(cx))
            .child(div().flex_1().min_h_0().child(FollowFocus::new(
                "bot-sessions-focus",
                &self.scroll,
                column,
            )))
            .test_support()
    }
}
