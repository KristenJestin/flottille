//! The panel of a session, at its right: its agents, its workspace, its runs, what waits.

pub(super) mod agents;
mod drawn;
pub(super) mod tie;
pub(super) mod workspace;

use crate::a11y::Told as _;
use crate::design::Scale as _;
use crate::state::{AgentState, StateIcon, Status};
use std::collections::{HashMap, HashSet};

use gpui_design_system::motion::{Motion, PANEL};
use gpui_design_system::{Menu, Palette, changing, enter, fade, space, toast};
use gpui_kit::base::input::InputState;
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, ElementId, Entity, Hsla, InteractiveElement,
    IntoElement, ParentElement, Pixels, ScrollHandle, SharedString, Size, Styled, Subscription,
    TestSupportExt as _, WeakEntity, Window, div, px,
};

use super::SessionPage;
use super::column::WorkPlace;
use super::follow::Opened;
use super::removal::{Removed, removal_toast};
use super::waiting::RequestKey;
use crate::actions::Command;
use crate::bot_lately::LatelyList;
use crate::bots::BotSessions;
use crate::browsers::BrowserList;
use crate::coming::ComingList;
use crate::exceptions::ExceptionList;
use crate::leaves::LeaveList;
use crate::listens::ListenList;
use crate::runs::{CommandList, EndedFold};
use crate::session_link::{ForgeFacts, PlaceFacts, TicketFacts};
use crate::subscriptions::SubscriptionList;
use crate::waiting::Waiting;
use agents::agent_menu;
use flottille_protocol::usage_limits::{Room, Wait};
use workspace::workspace_menu_of;

/// An agent's row in the rail.
#[derive(Clone, Debug, PartialEq)]
pub struct RailAgent {
    pub id: String,
    pub name: String,
    pub provider: String,
    pub model: Option<String>,
    /// Its provider and model, as a line.
    pub runs_on: String,
    /// Its model and effort, by name: what a child's row says before what it does.
    pub model_effort: String,
    pub depth: u64,
    /// The agent that launched it; `None` for the root.
    pub parent: Option<String>,
    /// A child that completed or was stopped: the rail gathers those under one folded row.
    pub ended: bool,
    /// How much of its context it used, in percent.
    pub context: Option<u64>,
    /// The tokens its context holds, when the window's size is not known yet.
    pub context_tokens: Option<u64>,
    /// What it does, in a few words.
    pub doing: String,
    /// It waits between turns for what happens outside (`doing` says what).
    pub waits_on_subscription: bool,
    /// Flottille compacts its conversation.
    pub compacting: bool,
    /// Between turns, it waits for its usage limit to be over: until when, the bar saying why.
    pub out_of_quota: Option<Wait>,
    pub status: Entity<Status>,
    /// What the parts of Flottille the user can turn off say of it (`agent.tree`).
    pub extensions: serde_json::Value,
    /// A session an agent of the tree leads: a lasting launch, its row says its place.
    pub lasting: bool,
    /// Its place, for a lasting launch: its workspace, `None` for the project's folder.
    pub place: Option<String>,
    /// What it asks its launcher, while it waits on it.
    pub asks: Option<String>,
    /// The most urgent mark of what is under it (`attention` of `agent.tree`): its row says it
    /// while it is folded (#1537).
    pub attention: Option<AgentState>,
}

/// A row of the rail: an agent, or the row of an agent that holds agents of its own, which folds
/// from its right what is under it: a review's checks and its findings, a launch's own launches
/// (#1537). An agent that ended has no row (`docs/design.md` §10, "The Agents panel").
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RailRow {
    Agent(String),
    Fold {
        holder: String,
        /// The rows behind it while it is unfolded: a review's checks, every one of them, ended
        /// or not; a launch's live agents, and theirs behind their own folds.
        count: usize,
        open: bool,
    },
}

/// The key a row's fold is animated and kept under.
pub fn fold_key(holder: &str) -> String {
    format!("fold:{holder}")
}

/// What [`rail_rows`] needs of an agent.
pub(super) struct Node<'a> {
    pub(super) id: &'a str,
    pub(super) parent: Option<&'a str>,
    pub(super) ended: bool,
    /// It is the pilot of a review: its row folds its passes.
    pub(super) pilot: bool,
}

/// The rail's rows, in tree order. An agent that ended is left out, unless one of its
/// descendants has not ended: that one would be hidden with it. An agent below the root that
/// holds live agents of its own has a fold, as a review has: the rows behind an open one follow
/// it, in tree order.
pub(super) fn rail_rows(nodes: &[Node], open: &HashSet<String>) -> Vec<RailRow> {
    fn children<'a, 'b>(
        nodes: &'b [Node<'a>],
        id: &'b str,
    ) -> impl Iterator<Item = &'b Node<'a>> + use<'a, 'b> {
        nodes.iter().filter(move |n| n.parent == Some(id))
    }
    fn all_ended(nodes: &[Node], id: &str) -> bool {
        children(nodes, id).all(|n| n.ended && all_ended(nodes, n.id))
    }
    fn descendants<'a>(nodes: &[Node<'a>], id: &str, out: &mut Vec<&'a str>) {
        for node in children(nodes, id) {
            out.push(node.id);
            descendants(nodes, node.id, out);
        }
    }
    fn walk(nodes: &[Node], open: &HashSet<String>, parent: &str, rows: &mut Vec<RailRow>) {
        for child in children(nodes, parent) {
            if child.ended && all_ended(nodes, child.id) {
                continue;
            }
            let mut behind = Vec::new();
            if child.pilot {
                let mut ids = Vec::new();
                descendants(nodes, child.id, &mut ids);
                behind.extend(ids.into_iter().map(|id| RailRow::Agent(id.to_owned())));
            } else {
                walk(nodes, open, child.id, &mut behind);
            }
            if behind.is_empty() && !child.pilot {
                rows.push(RailRow::Agent(child.id.to_owned()));
                continue;
            }
            let open = open.contains(&fold_key(child.id));
            rows.push(RailRow::Fold {
                holder: child.id.to_owned(),
                count: behind.len(),
                open,
            });
            if open {
                rows.extend(behind);
            }
        }
    }
    let known: HashSet<&str> = nodes.iter().map(|n| n.id).collect();
    let mut rows = Vec::new();
    for top in nodes
        .iter()
        .filter(|n| n.parent.is_none_or(|p| !known.contains(p)))
    {
        rows.push(RailRow::Agent(top.id.to_owned()));
        walk(nodes, open, top.id, &mut rows);
    }
    rows
}

/// The element id of the Agents list, which scrolls within its height.
pub const AGENTS_LIST: &str = "rail-agents-rows";

/// The share of the window's height the Agents list takes at most.
pub const AGENTS_SHARE: f32 = 0.5;

/// The height of a child's row in the rail, which the lines that tie it to its parent run over.
pub(crate) const RAIL_ROW: f32 = 44.;

/// The height of a one-line row of the rail's lists: a subscription.
pub const RAIL_LINE: f32 = 28.;

/// The most a list of the rail is tall (Subscriptions, Exceptions, Write access), about six
/// lines, past which it scrolls inside: the sections under it stay in sight (#1640).
pub const RAIL_LIST_MAX: f32 = 6. * RAIL_LINE;

/// The rows of the Agents panels the user folded or unfolded, by their agent: kept while the
/// window is open, whatever page is shown meanwhile, never stored. Any other row is folded
/// (#1804).
#[derive(Default)]
struct RailFolds(HashMap<String, bool>);

impl gpui_kit::Global for RailFolds {}

/// What a row that holds agents says of them beside its own line: `3 agents`.
fn held_said(held: usize) -> String {
    format!("{held} agent{}", if held == 1 { "" } else { "s" })
}

/// What a review's row says under its title, from its pilot's facts: `3/4 checks · 2 findings`,
/// and how it ended once it did.
pub fn review_said(facts: &serde_json::Value) -> String {
    let review = &facts["review"];
    let mut said = format!(
        "{}/{} checks",
        review["passes"]["done"].as_u64().unwrap_or(0),
        review["passes"]["total"].as_u64().unwrap_or(0)
    );
    match review["state"].as_str() {
        Some("done") => {
            let found = review["findings"].as_u64().unwrap_or(0);
            said.push_str(&format!(
                " · {found} finding{}",
                if found == 1 { "" } else { "s" }
            ));
        }
        Some("failed") => said.push_str(" · ended without its findings"),
        Some("stopped") => said.push_str(" · stopped"),
        _ => {}
    }
    if review["changed"].is_string() {
        said.push_str(" · the workspace changed");
    }
    said
}

/// The findings of a review, under its line: each its identifier, severity and confidence, its
/// place, what is wrong, and its status, which fades to a new one; each enters as it comes.
fn review_findings(pilot: &str, facts: &serde_json::Value, p: Palette) -> Vec<AnyElement> {
    let text = |value: &serde_json::Value| value.as_str().unwrap_or_default().to_owned();
    facts["review"]["shown"]
        .as_array()
        .into_iter()
        .flatten()
        .enumerate()
        .map(|(at, finding)| {
            let id = text(&finding["id"]);
            let place = match (finding["file"].as_str(), finding["lines"].as_str()) {
                (Some(file), Some(lines)) => format!(" · {file}:{lines}"),
                (Some(file), None) => format!(" · {file}"),
                _ => String::new(),
            };
            let head = format!(
                "{id} · {} · {}{place}",
                text(&finding["severity"]),
                text(&finding["confidence"])
            );
            let said = text(&finding["text"]);
            let status = match finding["status"].as_str() {
                Some("settle") => "to settle with you".to_owned(),
                Some(status) => status.to_owned(),
                None => String::new(),
            };
            let label = format!("{head} · {status}: {said}");
            enter(
                ElementId::Name(format!("rail-finding-{pilot}-{id}").into()),
                at,
                div()
                    .id(ElementId::Name(
                        format!("rail-finding-row-{pilot}-{id}").into(),
                    ))
                    .py(space::XS)
                    .px(space::SM)
                    .flex()
                    .flex_col()
                    .reads(label)
                    .child(
                        div()
                            .flex()
                            .gap(space::SM)
                            .text_small()
                            .text_color(p.faint)
                            .child(head)
                            .child(changing(
                                ElementId::Name(format!("rail-finding-status-{pilot}-{id}").into()),
                                status,
                                |status| div().child(status).into_any_element(),
                            )),
                    )
                    .child(
                        div()
                            .text_detail()
                            .text_color(p.text)
                            .text_ellipsis()
                            .overflow_hidden()
                            .child(said),
                    )
                    .test_support(),
            )
            .into_any_element()
        })
        .collect()
}

/// A count of tokens as the row says it: `812`, `45k`, `1.2M`.
fn tokens(count: u64) -> String {
    match count {
        0..1000 => count.to_string(),
        1000..1_000_000 => format!("{}k", count / 1000),
        _ => format!("{:.1}M", count as f64 / 1_000_000.0),
    }
}

/// The rail: the session's agents, its workspace and its facts.
pub struct SessionRail {
    page: WeakEntity<SessionPage>,
    agents: Vec<RailAgent>,
    marks: HashMap<String, Entity<StateIcon>>,
    /// How far each fold of a row is unfolded (a review's, a launch's): what is under it stays
    /// drawn until a fold ends.
    ended_folds: HashMap<String, EndedFold>,
    /// The agents that came into the tree since it was first read: their rows unfold on the next
    /// frame (#1537).
    arriving: HashSet<String>,
    /// The rows that came, drawn folded until a frame has passed.
    coming: HashSet<String>,
    /// When each agent that ended while its row was drawn ended: its row folds away over
    /// [`PANEL`], then leaves the panel, which shows no ended agent (#1537).
    leaving: HashMap<String, std::time::Instant>,
    /// How far the Agents list is scrolled within its height.
    agents_scroll: ScrollHandle,
    /// How far the bar of each agent's gauge is filled, following the use.
    gauges: HashMap<String, Motion>,
    /// How many task runs each agent last had going: its row says it while the count folds away.
    last_runs: HashMap<String, usize>,
    /// The sessions and children started on other machines the rail has drawn: one that is gone
    /// from the tree's launches folds away with its last words.
    remote_seen: HashMap<String, crate::model::RemoteAgent>,
    /// When each of them left the tree's launches: its row is folding away, and is forgotten,
    /// with the lines it was in, once it has folded.
    remote_left: HashMap<String, std::time::Instant>,
    /// The sessions the session leads: a row each among its Agents, but for those launched on
    /// another machine, whose row is their launch's.
    led: crate::leads::LedRows,
    selected: String,
    workspace: Option<String>,
    project: String,
    place: Option<PlaceFacts>,
    /// The daemon answered for the place (with facts, or with none): until then the Workspace
    /// section waits as a skeleton.
    place_known: bool,
    /// The "⋯" menu of the WORKSPACE section.
    menu: Entity<Menu>,
    /// The Agents and Workspace sections are open under their headings, as the user left them:
    /// open at first (#1690).
    agents_open: bool,
    workspace_open: bool,
    /// A bot's page's rail: its open tasks, what it did lately, its helpers, what is coming, its
    /// sessions, then what it listens to, and no other section (#2124, #2365, #2682, #2752). Which are unfolded is the shell's, which keeps it for the bot
    /// (#2251).
    bot: Option<Entity<crate::bot_tasks::TaskList>>,
    listens: Option<Entity<ListenList>>,
    lately: Option<Entity<LatelyList>>,
    /// Where a bot's stands on its page, and the room that page has.
    stands: (WorkPlace, Size<Pixels>),
    /// The sessions the bot launched, and what redraws the rail as they change.
    bot_sessions: Option<(Entity<BotSessions>, Subscription)>,
    /// How far its Tasks are scrolled within their height.
    tasks_scroll: ScrollHandle,
    /// The same of what it did lately, its sessions, what it listens to, and what is coming.
    lately_scroll: ScrollHandle,
    sessions_scroll: ScrollHandle,
    listens_scroll: ScrollHandle,
    coming_scroll: ScrollHandle,
    /// What is coming for the page's agent: a section of a bot's rail and of a session's.
    pub(super) dates: Entity<ComingList>,
    /// The "⋯" of each of a bot's agents: open its conversation, stop it.
    bot_agent_menus: HashMap<String, Entity<Menu>>,
    /// The scroll to a task shown from its card, while it moves.
    scrolling: Option<Motion>,
    /// A ticket is linked to the place (or its tracker is being read), as the menu says.
    linked: bool,
    /// The place is a workspace, which the menu can remove.
    removable: bool,
    /// The "⋯" menu of the root's row: it reloads, compacts, detaches and ends the session.
    agent_menu: Entity<Menu>,
    /// The agent that started the session, which the menu detaches it from.
    detach: Option<String>,
    /// The user keeps the session open: the Agents panel says it once, and the menu's switch is
    /// on.
    pinned: bool,
    /// The commands of the session's tree.
    pub(super) commands: Entity<CommandList>,
    /// What the agents of the session's tree wait for outside Flottille.
    pub(super) subscriptions: Entity<SubscriptionList>,
    /// The browsers its agents drive (#1691).
    pub(super) browsers: Entity<BrowserList>,
    /// The leaves that let the session write to another, or another to write to it.
    pub(super) leaves: Entity<LeaveList>,
    /// The rules of the gate the user lifted for the session.
    pub(super) exceptions: Entity<ExceptionList>,
    /// The requests that wait for the user, pinned at the rail's bottom.
    pub(super) waiting: Entity<Waiting>,
    /// The scroll of the sections above what waits.
    scroll: ScrollHandle,
    /// Where a ticket is typed to link it, made when the section first shows a workspace.
    ticket_field: Option<Entity<InputState>>,
    /// The user chose "Link a ticket…": the field shows under the Ticket line.
    linking: bool,
    /// What the daemon said of the ticket typed.
    ticket_error: Option<SharedString>,
    /// The last ticket the place had, drawn while its line folds away after an unlink.
    last_ticket: Option<TicketFacts>,
    _ticket_subscription: Option<Subscription>,
    /// Where the session may run, and whether it waits at its usage limit, for the agent's menu.
    places: Vec<Room>,
    waits: bool,
    /// That menu is still to be made again: it was open.
    menu_waits: bool,
    /// "Remove workspace…" was chosen: the confirmation is open.
    confirming: bool,
    /// Its teardown steps' boxes, in order, set to their defaults when it opens.
    teardown_checked: Vec<bool>,
    /// The daemon is removing the workspace: the section says so until it answers.
    removing: bool,
    /// The workspace is gone: the section folds away and the page stays.
    removed: bool,
    renders: usize,
}

impl SessionRail {
    /// The "⋯" menu of the root's row.
    pub fn agent_menu(&self) -> &Entity<Menu> {
        &self.agent_menu
    }

    /// The "⋯" menu of the Workspace section.
    pub fn workspace_menu(&self) -> &Entity<Menu> {
        &self.menu
    }

    pub(super) fn new(
        page: WeakEntity<SessionPage>,
        root: String,
        opened: &Opened,
        cx: &mut Context<Self>,
    ) -> Self {
        let rail = cx.entity().downgrade();
        let removable = opened.place.is_some();
        let detach = opened.started_by.clone();
        let agent_menu = cx.new(|cx| agent_menu(&page, detach.as_deref(), false, &[], false, cx));
        let menu = cx.new(|cx| workspace_menu_of(&page, &rail, removable, false, cx));
        let commands = cx.new(|_| CommandList::new(page.clone()).of_agent(root.clone()));
        let subscriptions = cx.new(|_| SubscriptionList::new(page.clone()));
        let dates = cx.new(|_| ComingList::new(page.clone()));
        cx.observe(&dates, |_, _, cx| cx.notify()).detach();
        let browsers = cx.new(|_| BrowserList::new(page.clone()));
        let leaves = cx.new(|_| LeaveList::new(page.clone(), root.clone()));
        let exceptions = cx.new(|_| ExceptionList::new(page.clone(), root.clone()));
        let waiting = cx.new(|cx| Waiting::new(page.clone(), cx));
        Self {
            page,
            commands,
            subscriptions,
            browsers,
            leaves,
            exceptions,
            waiting,
            scroll: ScrollHandle::new(),
            agents: Vec::new(),
            marks: HashMap::new(),
            arriving: HashSet::new(),
            coming: HashSet::new(),
            leaving: HashMap::new(),
            agents_scroll: ScrollHandle::new(),
            ended_folds: HashMap::new(),
            gauges: HashMap::new(),
            last_runs: HashMap::new(),
            remote_seen: HashMap::new(),
            remote_left: HashMap::new(),
            led: crate::leads::LedRows::default(),
            menu,
            linked: false,
            removable,
            agent_menu,
            detach,
            pinned: false,
            places: Vec::new(),
            waits: false,
            menu_waits: false,
            selected: root,
            workspace: opened.place.clone(),
            project: opened.project.clone(),
            place: None,
            place_known: false,
            agents_open: true,
            bot: None,
            listens: None,
            lately: None,
            stands: (WorkPlace::Beside, Size::default()),
            bot_sessions: None,
            tasks_scroll: ScrollHandle::new(),
            lately_scroll: ScrollHandle::new(),
            sessions_scroll: ScrollHandle::new(),
            listens_scroll: ScrollHandle::new(),
            coming_scroll: ScrollHandle::new(),
            dates,
            bot_agent_menus: HashMap::new(),
            scrolling: None,
            workspace_open: true,
            ticket_field: None,
            linking: false,
            ticket_error: None,
            last_ticket: None,
            _ticket_subscription: None,
            confirming: false,
            teardown_checked: Vec::new(),
            removing: false,
            removed: false,
            renders: 0,
        }
    }

    /// The session it stood in for started: its root is `root` now.
    pub(super) fn started(&mut self, root: String, cx: &mut Context<Self>) {
        // The sections keep the folds the user left them in (#1690).
        let open = (
            self.commands.read(cx).open,
            self.leaves.read(cx).open,
            self.exceptions.read(cx).open,
        );
        self.commands = cx.new(|_| {
            let mut list = CommandList::new(self.page.clone()).of_agent(root.clone());
            list.open = open.0;
            list
        });
        self.leaves = cx.new(|_| {
            let mut list = LeaveList::new(self.page.clone(), root.clone());
            list.open = open.1;
            list
        });
        self.exceptions = cx.new(|_| {
            let mut list = ExceptionList::new(self.page.clone(), root.clone());
            list.open = open.2;
            list
        });
        self.selected = root;
        cx.notify();
    }

    /// Who started the session, as the daemon says now: the agent's menu offers Detach from it
    /// while there is one.
    pub fn set_detach(&mut self, by: Option<&str>, cx: &mut Context<Self>) {
        if self.detach.as_deref() == by {
            return;
        }
        self.detach = by.map(str::to_owned);
        self.make_agent_menu(cx);
    }

    /// Where the session may run, and whether it waits at its usage limit: the agent's menu offers
    /// each place it may go to. One that is open keeps those it opened with.
    pub(super) fn set_places(&mut self, places: Vec<Room>, waits: bool, cx: &mut Context<Self>) {
        if (&self.places, self.waits) != (&places, waits) {
            (self.places, self.waits) = (places, waits);
            self.menu_waits = true;
            cx.notify();
        }
        if self.menu_waits && !self.agent_menu.read(cx).is_open() {
            self.make_agent_menu(cx);
        }
    }

    fn make_agent_menu(&mut self, cx: &mut Context<Self>) {
        self.menu_waits = false;
        let (page, detach) = (self.page.clone(), self.detach.clone());
        let (places, waits) = (self.places.clone(), self.waits);
        self.agent_menu =
            cx.new(|cx| agent_menu(&page, detach.as_deref(), self.pinned, &places, waits, cx));
        cx.notify();
    }

    /// Whether the session is pinned, as the daemon says now: the line unfolds or folds away, and
    /// the menu's switch, open or not, slides there.
    pub fn set_pinned(&mut self, pinned: bool, cx: &mut Context<Self>) {
        if self.pinned == pinned {
            return;
        }
        self.pinned = pinned;
        self.agent_menu.update(cx, |menu, cx| {
            menu.set_switch(&ElementId::Name("rail-agent-pin".into()), pinned, cx)
        });
        cx.notify();
    }

    /// The Workspace menu says what applies to the ticket: it is made again when a ticket is
    /// linked or unlinked.
    fn sync_menu(&mut self, cx: &mut Context<Self>) {
        let linked = self
            .place
            .as_ref()
            .is_some_and(|place| place.ticket.is_some() || place.ticket_pending);
        if self.linked == linked {
            return;
        }
        self.linked = linked;
        let (page, rail, removable) = (self.page.clone(), cx.entity().downgrade(), self.removable);
        self.menu = cx.new(|cx| workspace_menu_of(&page, &rail, removable, linked, cx));
    }

    /// "Remove workspace…": the confirmation opens, unless the workspace is already going.
    fn ask_removal(&mut self, cx: &mut Context<Self>) {
        if self.removing || self.removed {
            return;
        }
        self.teardown_checked = self.teardown().iter().map(|s| s.checked).collect();
        self.confirming = true;
        cx.notify();
    }

    /// Where the workspace's files stay, when its removal waits for a disk that is not mounted.
    fn left(&self) -> Option<&str> {
        let place = self.place.as_ref().filter(|place| place.waits_for_disk)?;
        place.folder.as_deref()
    }

    /// The workspace's teardown steps, as its facts last said.
    fn teardown(&self) -> &[crate::teardown::TeardownBox] {
        self.place
            .as_ref()
            .map(|place| &place.teardown[..])
            .unwrap_or_default()
    }

    /// A box of the removal's teardown clicked.
    fn toggle_teardown(&mut self, index: usize, cx: &mut Context<Self>) {
        if let Some(checked) = self.teardown_checked.get_mut(index) {
            *checked = !*checked;
            cx.notify();
        }
    }

    /// The confirmation's "Remove workspace": the same command the project page's place sends.
    fn remove_workspace(&mut self, cx: &mut Context<Self>) {
        self.confirming = false;
        let Some(name) = self.workspace.clone() else {
            return;
        };
        self.removing = true;
        let teardown = self.teardown();
        let command = Command::RemoveWorkspace {
            project: self.project.clone(),
            name,
            steps: (!teardown.is_empty())
                .then(|| crate::teardown::chosen(teardown, &self.teardown_checked)),
        };
        self.page
            .update(cx, |page, cx| page.perform(command, cx))
            .ok();
        cx.notify();
    }

    /// What the daemon answered to the removal: a toast says why not, or what was left; once removed, the section folds
    /// away, and the page stays.
    pub(super) fn removal_answered(
        &mut self,
        refused: Option<&str>,
        done: Removed<'_>,
        cx: &mut Context<Self>,
    ) {
        if !std::mem::take(&mut self.removing) {
            return;
        }
        let name = self.workspace.clone().unwrap_or_default();
        if let Some(said) = removal_toast(&name, refused, done) {
            toast(said, cx);
        }
        self.removed = refused.is_none();
        cx.notify();
    }

    /// The field a ticket is typed in.
    pub fn ticket_field(&self) -> Option<&Entity<InputState>> {
        self.ticket_field.as_ref()
    }

    pub fn ticket_error(&self) -> Option<&str> {
        self.ticket_error.as_deref()
    }

    /// The user chose "Link a ticket…": the field shows, for the ticket to be typed.
    fn start_linking(&mut self, cx: &mut Context<Self>) {
        self.linking = true;
        cx.notify();
    }

    /// Links the workspace to the ticket typed, or to none (`None`).
    fn link_ticket(&mut self, ticket: Option<String>, cx: &mut Context<Self>) {
        let Some(name) = self.workspace.clone() else {
            return;
        };
        self.ticket_error = None;
        let command = Command::LinkTicket {
            project: self.project.clone(),
            name,
            ticket,
        };
        self.page
            .update(cx, |page, cx| page.perform(command, cx))
            .ok();
        cx.notify();
    }

    /// The daemon linked what was typed, and the field empties; or it says why not.
    pub(super) fn ticket_answered(
        &mut self,
        refused: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match refused {
            None => {
                self.ticket_error = None;
                self.linking = false;
                if let Some(field) = self.ticket_field.clone() {
                    field.update(cx, |field, cx| field.set_value("", window, cx));
                }
            }
            Some(why) => self.ticket_error = Some(why.into()),
        }
        cx.notify();
    }

    pub fn agents(&self) -> &[RailAgent] {
        &self.agents
    }

    /// What the rail draws of the agents: the ones in their place, and the folded rows.
    pub fn rows(&self, cx: &App) -> Vec<RailRow> {
        self.rows_among(&self.open_keys(cx))
    }

    /// Whether a row's fold is open: as the user left it, else folded (#1804).
    fn review_open(&self, pilot: &str, cx: &App) -> bool {
        cx.try_global::<RailFolds>()
            .and_then(|folds| folds.0.get(pilot))
            .copied()
            .unwrap_or(false)
    }

    /// The keys of the folds that are open.
    fn open_keys(&self, cx: &App) -> HashSet<String> {
        self.agents
            .iter()
            .filter(|a| self.review_open(&a.id, cx))
            .map(|a| fold_key(&a.id))
            .collect()
    }

    /// Folds or unfolds a row's fold, over [`PANEL`], and keeps what the user chose while the
    /// window is open.
    pub fn toggle_review(&mut self, pilot: &str, cx: &mut Context<Self>) {
        if !self.agents.iter().any(|a| a.id == pilot) {
            return;
        }
        let open = !self.review_open(pilot, cx);
        cx.default_global::<RailFolds>()
            .0
            .insert(pilot.to_owned(), open);
        let now = cx.background_executor().now();
        let reduce = cx.reduce_motion();
        self.ended_folds
            .entry(fold_key(pilot))
            .or_insert_with(|| EndedFold::at(!open))
            .animate(open, now, reduce);
        self.sync_marks(cx);
        cx.notify();
    }

    /// The children this tree started on other machines that the rail draws in the tree, under
    /// the agent that started them, as a child of this machine: the live ones and those folding
    /// away, in the order of their keys.
    fn remote_children(&self) -> impl Iterator<Item = &crate::model::RemoteAgent> {
        let mut children: Vec<_> = self
            .remote_seen
            .values()
            .filter(|found| found.kind != "led" && self.agents.iter().any(|a| a.id == found.caller))
            .collect();
        children.sort_by(|a, b| a.key.cmp(&b.key));
        children.into_iter()
    }

    /// [`SessionRail::rows`] with the folds of `open` unfolded. An agent whose row folds away
    /// keeps it until the fold ends.
    fn rows_among(&self, open: &HashSet<String>) -> Vec<RailRow> {
        rail_rows(&self.nodes(), open)
    }

    /// How many agents each row that holds some has under it, at any depth, as its rows would be
    /// listed unfolded.
    fn held(&self) -> HashMap<String, usize> {
        let nodes = self.nodes();
        let all: HashSet<String> = nodes.iter().map(|n| fold_key(n.id)).collect();
        let mut held: HashMap<String, usize> = HashMap::new();
        let rows = rail_rows(&nodes, &all);
        let parent_of: HashMap<&str, &str> = nodes
            .iter()
            .filter_map(|n| n.parent.map(|p| (n.id, p)))
            .collect();
        for row in &rows {
            let id = match row {
                RailRow::Agent(id) | RailRow::Fold { holder: id, .. } => id.as_str(),
            };
            let mut at = parent_of.get(id).copied();
            while let Some(parent) = at {
                *held.entry(parent.to_owned()).or_default() += 1;
                at = parent_of.get(parent).copied();
            }
        }
        held
    }

    /// The agents of the tree and its launches on other machines, as [`rail_rows`] reads them.
    fn nodes(&self) -> Vec<Node<'_>> {
        self.agents
            .iter()
            .map(|a| Node {
                id: &a.id,
                parent: a.parent.as_deref(),
                ended: a.ended && !self.leaving.contains_key(&a.id),
                pilot: a.extensions["review"]["kind"] == "pilot",
            })
            .chain(self.remote_children().map(|remote| Node {
                id: &remote.key,
                parent: Some(&remote.caller),
                ended: false,
                pilot: false,
            }))
            .collect()
    }

    /// The Workspace section's "⋯" menu.
    pub fn menu(&self) -> &Entity<Menu> {
        &self.menu
    }

    pub fn place(&self) -> Option<&PlaceFacts> {
        self.place.as_ref()
    }

    /// The state the mark of `agent`'s row in the Agents list is drawn with.
    pub fn mark_of(&self, agent: &str, cx: &App) -> Option<AgentState> {
        let icon = self.marks.get(agent)?;
        Some(icon.read(cx).status().read(cx).state())
    }

    /// How far the Agents list can scroll within its height: zero when it holds all its rows.
    pub fn agents_overflow(&self) -> f32 {
        f32::from(self.agents_scroll.max_offset().y)
    }

    /// How far the rail is scrolled, in pixels from its top.
    pub fn scrolled(&self) -> Pixels {
        -self.scroll.offset().y
    }

    /// Lights the card of request `number`, in sight at the rail's bottom.
    pub fn reveal(&mut self, key: RequestKey, cx: &mut Context<Self>) {
        self.waiting
            .update(cx, |waiting, cx| waiting.point_at(key, cx));
    }

    pub fn renders(&self) -> usize {
        self.renders
    }

    /// Makes it a bot's rail: its tasks, those done lately with them, and what it listens to.
    pub(super) fn set_bot(
        &mut self,
        tasks: Entity<crate::bot_tasks::TaskList>,
        listens: Entity<ListenList>,
        cx: &mut Context<Self>,
    ) {
        cx.observe(&tasks, |_, _, cx| cx.notify()).detach();
        cx.observe(&listens, |_, _, cx| cx.notify()).detach();
        self.lately = Some(cx.new(|cx| LatelyList::new(tasks.clone(), cx)));
        self.bot = Some(tasks);
        self.listens = Some(listens);
        cx.notify();
    }

    /// Where a bot's stands on its page, in the room `sheet`.
    pub(super) fn stand(&mut self, place: WorkPlace, sheet: Size<Pixels>, cx: &mut Context<Self>) {
        if self.stands != (place, sheet) {
            self.stands = (place, sheet);
            cx.notify();
        }
    }

    /// The sessions the bot launched: a section of its rail while there is one.
    pub(super) fn set_bot_sessions(
        &mut self,
        sessions: Option<Entity<BotSessions>>,
        cx: &mut Context<Self>,
    ) {
        if self.bot_sessions.as_ref().map(|(held, _)| held) != sessions.as_ref() {
            self.bot_sessions = sessions.map(|sessions| {
                let follows = cx.observe(&sessions, |_, _, cx| cx.notify());
                (sessions, follows)
            });
            cx.notify();
        }
    }

    /// Whether a bot's holds nothing at all: no task open nor done lately, no helper, no session,
    /// nothing coming, nothing listened to, nothing that waits for the user.
    pub(super) fn is_idle(&self, cx: &App) -> bool {
        let tasks = self.bot.as_ref().map(|tasks| tasks.read(cx));
        tasks.is_none_or(|tasks| tasks.tasks().open.is_empty() && tasks.lately().is_empty())
            && self.dates.read(cx).rows().is_empty()
            && self.bot_agents(cx).is_empty()
            && (self.listens.as_ref()).is_none_or(|list| list.read(cx).count() == 0)
            && (self.bot_sessions.as_ref()).is_none_or(|(list, _)| list.read(cx).is_empty(cx))
            && !self.waiting.read(cx).waits()
    }

    /// Whether it is a bot's rail.
    pub fn is_bot(&self) -> bool {
        self.bot.is_some()
    }

    /// The bot's agents its rail lists, by their rows' keys: its own children that run, here and
    /// on other machines; not the bot itself, not the sessions it leads (its tasks') nor what is
    /// under one. The one list that gives the count, the toggle's words and the rows.
    pub fn bot_agents(&self, cx: &App) -> Vec<String> {
        let Some(root) = self
            .agents
            .iter()
            .find(|a| a.depth == 0)
            .map(|a| a.id.clone())
        else {
            return Vec::new();
        };
        let here = self
            .agents
            .iter()
            .filter(|a| self.is_bot_agent(&root, a))
            .filter(|a| !a.ended && !self.leaving.contains_key(&a.id))
            .map(|a| a.id.clone());
        // Those of other machines as the news of them arrives, drawn or not (a closed rail).
        let elsewhere: Vec<String> = cx
            .try_global::<crate::model::RemoteAgents>()
            .map(|launched| launched.0.clone())
            .unwrap_or_default()
            .into_iter()
            .filter(|found| found.kind != "led" && found.caller == root)
            // One that ended there has left, as one of this machine.
            .filter(|found| {
                !matches!(
                    found.mark,
                    AgentState::Completed | AgentState::Failed | AgentState::Stopped
                )
            })
            .map(|found| found.key)
            .collect();
        here.chain(elsewhere).collect()
    }

    /// Whether `agent` is one of the bot `root`'s own agents: its child, no session it leads.
    fn is_bot_agent(&self, root: &str, agent: &RailAgent) -> bool {
        agent.parent.as_deref() == Some(root) && !agent.lasting
    }

    pub(super) fn set_agents(&mut self, agents: Vec<RailAgent>, cx: &mut Context<Self>) {
        if self.agents == agents {
            return;
        }
        for agent in &agents {
            if self.marks.contains_key(&agent.id) {
                continue;
            }
            // Its mark is the rail's own: a folded row says what it hides. It follows the agent's
            // state as it changes.
            let state = agent.status.read(cx).state();
            let shown = cx.new(|_| Status::new(state));
            cx.observe(&agent.status, |rail, _, cx| rail.sync_marks(cx))
                .detach();
            self.marks
                .insert(agent.id.clone(), cx.new(|cx| StateIcon::new(shown, cx)));
        }
        let now = cx.background_executor().now();
        let reduce = cx.reduce_motion();
        // The gauges of the agents that left the rail go with them.
        self.gauges
            .retain(|id, _| agents.iter().any(|agent| &agent.id == id));
        // An agent that comes unfolds its row; one that ends folds its row away (#1537). The
        // first tree read is simply there.
        if !self.agents.is_empty() {
            for agent in &agents {
                match self.agents.iter().find(|before| before.id == agent.id) {
                    None if !agent.ended => {
                        self.arriving.insert(agent.id.clone());
                    }
                    Some(before) if agent.ended && !before.ended => {
                        self.leaving.insert(agent.id.clone(), now);
                    }
                    _ => {}
                }
            }
        }
        // So do a review's fold and the choice the user made of it.
        let here = |id: &str| agents.iter().any(|agent| agent.id == id);
        self.leaving.retain(|id, _| here(id));
        self.arriving.retain(|id| here(id));
        for gone in self.agents.iter().filter(|agent| !here(&agent.id)) {
            self.ended_folds.remove(&fold_key(&gone.id));
        }
        for agent in &agents {
            let fill = agent.context.unwrap_or(0) as f32;
            let had_bar = self
                .agents
                .iter()
                .any(|before| before.id == agent.id && before.context.is_some());
            match self.gauges.get_mut(&agent.id) {
                // The fill follows a change of the use; a bar that unfolds is already at its
                // share, and an agent first seen shows its gauge at once.
                Some(motion) if had_bar => motion.animate(fill, PANEL, now, reduce),
                Some(motion) => *motion = Motion::settled(fill),
                None => {
                    self.gauges.insert(agent.id.clone(), Motion::settled(fill));
                }
            }
        }
        self.agents = agents;
        // Each row's fold is as the user left it, the tree changing or not: one unfolded on a
        // page shown before is drawn unfolded at once (#1804).
        for at in 0..self.agents.len() {
            let id = self.agents[at].id.clone();
            let open = self.review_open(&id, cx);
            self.ended_folds
                .entry(fold_key(&id))
                .or_insert_with(|| EndedFold::at(open));
        }
        self.sync_marks(cx);
        cx.notify();
    }

    /// Draws each row's mark: its agent's state, or, while its row is folded, the most urgent
    /// mark of what it hides when that one is more urgent. It cross-fades as it changes.
    fn sync_marks(&mut self, cx: &mut Context<Self>) {
        let folded: HashSet<String> = self
            .rows_among(&self.open_keys(cx))
            .into_iter()
            .filter_map(|row| match row {
                RailRow::Fold {
                    holder,
                    open: false,
                    ..
                } => Some(holder),
                _ => None,
            })
            .collect();
        for agent in &self.agents {
            let own = agent.status.read(cx).state();
            let shown = match agent.attention.filter(|_| folded.contains(&agent.id)) {
                Some(held) if AgentState::strongest_held([own, held]) == Some(held) => held,
                _ => own,
            };
            if let Some(mark) = self.marks.get(&agent.id) {
                let status = mark.read(cx).status().clone();
                if status.read(cx).state() != shown {
                    status.update(cx, |status, cx| status.set(shown, cx));
                }
            }
        }
    }

    pub(super) fn set_led(&mut self, lines: Vec<crate::leads::LedLine>, cx: &mut Context<Self>) {
        self.led.set(lines, cx);
        cx.notify();
    }

    pub(super) fn set_selected(&mut self, selected: String, cx: &mut Context<Self>) {
        if self.selected != selected {
            self.commands
                .update(cx, |commands, cx| commands.show_agent(&selected, cx));
            self.selected = selected;
            cx.notify();
        }
    }

    /// The place's facts; `None` when the daemon has none (the workspace was removed).
    pub(super) fn set_place(&mut self, place: Option<PlaceFacts>, cx: &mut Context<Self>) {
        let first = !std::mem::replace(&mut self.place_known, true);
        if self.place != place || first {
            self.place = place;
            self.sync_menu(cx);
            cx.notify();
        }
    }

    /// The forge's part of the place, when it answers; the rest of the place is not touched.
    pub(super) fn set_forge(&mut self, forge: ForgeFacts, cx: &mut Context<Self>) {
        let Some(place) = &mut self.place else {
            return;
        };
        let ForgeFacts {
            pulls,
            forges,
            problem,
        } = forge;
        if place.forge_pending
            || place.pulls != pulls
            || place.forges != forges
            || place.forge_problem != problem
        {
            place.pulls = pulls;
            place.forges = forges;
            place.forge_problem = problem;
            place.forge_pending = false;
            cx.notify();
        }
    }

    /// The ticket's part of the place, when its tracker answers.
    pub(super) fn set_ticket(&mut self, ticket: Option<TicketFacts>, cx: &mut Context<Self>) {
        let Some(place) = &mut self.place else {
            return;
        };
        if place.ticket_pending || place.ticket != ticket {
            place.ticket = ticket;
            place.ticket_pending = false;
            self.sync_menu(cx);
            cx.notify();
        }
    }
}

/// How far from the edges of its section a task shown from its card stops: what the kit's
/// `ScrollArea` fades there.
const SECTION_EDGE: Pixels = px(16.);

/// A section of a bot's rail: its name in what the window keeps, its heading, how many it holds (0
/// where its heading says none), its list and where it scrolls; how far it is there, 0 to 1.
struct BotSection<'a> {
    name: &'static str,
    heading: &'static str,
    title: &'static str,
    count: usize,
    there: f32,
    area: &'static str,
    scroll: &'a ScrollHandle,
    list: AnyElement,
}

impl BotSection<'_> {
    /// Its heading, a click on which folds it, and its list, unfolded as it is `open`.
    fn drawn(
        self,
        open: bool,
        page: &WeakEntity<SessionPage>,
        rail: &WeakEntity<SessionRail>,
        surface: Hsla,
        window: &mut Window,
        cx: &mut App,
    ) -> crate::rail_layout::Section {
        let (name, area, scroll) = (self.name, self.area, self.scroll.clone());
        let (page, rail) = (page.clone(), rail.clone());
        let unfolded = fade(self.area, open, PANEL, window, cx);
        crate::rail_layout::Section {
            heading: gpui_design_system::Group::new(self.heading, self.title, self.count)
                .kept()
                .header_height(px(32.))
                .open(open)
                .on_toggle(move |open, _, cx| {
                    page.update(cx, |page, cx| page.set_bot_section(name, open, cx))
                        .ok();
                    rail.update(cx, |_, cx| cx.notify()).ok();
                })
                .into_any_element(),
            list: div().opacity(unfolded).child(self.list).into_any_element(),
            open: unfolded,
            there: self.there,
            scroll: self.scroll.clone(),
            area: Box::new(move |space, height| {
                div()
                    .opacity(unfolded)
                    .child(
                        gpui_design_system::ScrollArea::new(area, &scroll, height)
                            .fading(surface)
                            .child(space),
                    )
                    .into_any_element()
            }),
        }
    }
}
