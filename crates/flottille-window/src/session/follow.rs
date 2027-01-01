//! What the daemon tells of a session, given to its parts: its events, its tree.

use crate::state::{AgentState, Status};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;

use gpui_kit::{AppContext as _, Context, SharedString};

use super::conversation::{ConversationView, Read};
use super::menu::older_tools;
use super::rail::RailAgent;
use super::status_line::{root_runs_on, runs_on};
use super::timer::WRITING;
use super::words::{name_of, state_of};
use super::{BEHIND, Chose, SessionPage};
use crate::clock;
use crate::link::{Connect, Updates};
use crate::model::Place;
use crate::open::Opener;
use crate::session_link::{self, SessionUpdate, TreeAgent};
use crate::session_options::Runs;

/// What the page needs of the shell to follow a session.
#[derive(Clone)]
pub struct Follow {
    pub connect: Connect,
    pub updates: Updates,
    pub opener: Opener,
    /// What shows a file in its folder, selected, rather than open it: a program an agent showed.
    pub reveal: Opener,
    /// For a page of another machine: where its sessions' ghosts are read, at once and while
    /// that machine is off (`docs/remote.md`, "Machines are one").
    pub ghost: Option<crate::session_link::Ghosted>,
    /// What the window's own link heard of this machine: a page's link that stays behind it
    /// starts again from its last event (#2143).
    pub heard: Option<Arc<crate::link::Seen>>,
}

/// What the shell knows of the session when it opens it.
#[derive(Clone, Debug, PartialEq)]
pub struct Opened {
    /// The root agent.
    pub id: String,
    pub title: String,
    /// What the header says: the sidebar row's first line, by its rule (#1661).
    pub header: String,
    pub project: String,
    pub place: Place,
    /// The place's folder, for the editor.
    pub folder: Option<PathBuf>,
    /// The agent that started the session for the user, by the name it goes by; `None` for a
    /// session the user started. The header says it, not the left tree.
    pub started_by: Option<String>,
    /// The agent that leads it, by the name it goes by; `None` for a session no agent leads.
    pub led_by: Option<String>,
    /// The agent of another machine whose child its root is (`agent b1 of pc`): its parent writes
    /// to it, never the user, so no composer is drawn.
    pub child_of: Option<String>,
}

/// The links a page reads through: its own, that of the launch of another machine shown in its
/// place, and that of each launch of its tree on another machine, by its key.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Reader {
    Page,
    Aside,
    Launch(String),
}

impl SessionPage {
    /// Reads one more page of the shown agent's conversation, before those shown: the button's
    /// and the scroll's. One page is asked at a time, and one that failed is asked again.
    pub fn show_earlier(&mut self, cx: &mut Context<Self>) {
        let Some(again) = self.conversation.update(cx, |view, cx| view.asking(cx)) else {
            return;
        };
        if !again {
            self.pages += 1;
        }
        // Only the page before the oldest event shown is read, beside the link.
        let view = self.conversation.read(cx);
        let (oldest, told_only) = (view.oldest(), view.hides_work());
        let link = match &self.aside {
            Some(aside) => Some(&aside.link),
            None => self.link.as_ref(),
        };
        match (link, oldest) {
            (Some(link), Some(before)) => link.earlier(before, told_only),
            _ => self.relink_shown(),
        }
        cx.notify();
    }

    /// The first page of the shown conversation, which could not be read, is asked again.
    pub fn read_again(&mut self, cx: &mut Context<Self>) {
        self.conversation.update(cx, |view, cx| view.read_again(cx));
        self.relink_shown();
        cx.notify();
    }

    /// How many pages of the shown conversation are asked for.
    pub fn pages(&self) -> usize {
        self.pages
    }

    /// The user chose an agent's conversation: the root's, with the composer, or a sub-agent's,
    /// read only. The window's history keeps the choice.
    pub fn select(&mut self, agent: &str, cx: &mut Context<Self>) {
        self.show(agent, cx);
        cx.emit(Chose(agent.to_owned()));
    }

    /// [`SessionPage::select`], for the window's history going back to a place: it does not
    /// record it again.
    /// Opened from the row of another machine's session: its header, its conversation and its
    /// composer enter staggered, as a page that shows up.
    pub fn arrive(&mut self, cx: &mut Context<Self>) {
        if !self.arrived {
            self.arrived = true;
            cx.notify();
        }
    }

    pub fn show(&mut self, agent: &str, cx: &mut Context<Self>) {
        self.leave_panels(cx);
        let aside = self.aside.take().is_some();
        // An agent that left the tree has no conversation to show: the session's is. Before the
        // tree is read nothing is known, and `set_tree` looks again.
        let known = self.tree.is_empty() || self.tree.iter().any(|a| a.id == agent);
        let agent = match known {
            true => agent.to_owned(),
            false => self.opened.id.clone(),
        };
        self.unchecked = self.tree.is_empty() && agent != self.opened.id;
        if self.shown == agent && !aside {
            return;
        }
        let agent = agent.as_str();
        self.shown = agent.to_owned();
        self.pages = 1;
        let parent = self.parent_of(agent).map(|p| self.said_name(&p));
        let (page, name) = (cx.entity().downgrade(), self.said_name(agent));
        let shown = self.shown.clone();
        let project = self.opened.project.clone();
        self.conversation =
            cx.new(|cx| ConversationView::new(page, &shown, name, parent, project, cx));
        self.place_talk(cx);
        self.rail
            .update(cx, |rail, cx| rail.set_selected(agent.to_owned(), cx));
        self.sync_pending(cx);
        self.relink();
        self.refresh_conversation(cx);
        cx.notify();
    }

    /// A new link for the conversation shown: the page's own, or the one of the launch of another
    /// machine it shows.
    fn relink_shown(&mut self) {
        let Some(aside) = &mut self.aside else {
            self.relink();
            return;
        };
        self.read = false;
        aside.link = session_link::spawn_conversation(
            aside.follow.connect.clone(),
            aside.follow.updates.clone(),
            aside.launch.agent.clone(),
            aside.follow.ghost.clone(),
            aside.follow.heard.clone(),
        );
        self.behind = None;
        self.unread.remove(&Reader::Aside);
    }

    /// The line that says what of the page could not be read, and why; first, that a request
    /// waits for the user which the page could not show, and where it is answered.
    pub fn unread_line(&self) -> Option<SharedString> {
        // A link that is gone says nothing any more.
        let unread: Vec<(Option<&str>, &session_link::Unread)> = self
            .unread
            .iter()
            .filter_map(|(reader, unread)| {
                let machine = match reader {
                    Reader::Page => self.machine.as_deref(),
                    Reader::Aside => self.aside.as_ref()?.machine.as_deref(),
                    Reader::Launch(key) => self.watches.get(key)?.machine.as_deref(),
                };
                Some((machine, unread))
            })
            .collect();
        let mut said = Vec::new();
        for (machine, unread) in unread.iter().filter(|(_, unread)| unread.waiting > 0) {
            let waits = match unread.waiting {
                1 => "1 request waits for you and could not be shown".to_owned(),
                n => format!("{n} requests wait for you and could not be shown"),
            };
            let on = machine.map_or(String::new(), |machine| format!(" on {machine}"));
            said.push(format!("{waits}: answer with `flottille approvals`{on}."));
        }
        let parts: Vec<_> = unread.iter().flat_map(|(_, u)| &u.parts).collect();
        if let Some((_, why)) = parts.first() {
            let mut names: Vec<&str> = parts.iter().map(|(part, _)| *part).collect();
            names.dedup();
            said.push(format!("Not read here: {} ({why})", names.join(", ")));
        }
        (!said.is_empty()).then(|| said.join(" ").into())
    }

    /// What could not be read is asked again, that alone, by the link that asked it: the
    /// conversation stays as it is, and the line until it is read.
    pub fn read_parts_again(&self) {
        for reader in self.unread.keys() {
            let link = match reader {
                Reader::Page => self.link.as_ref(),
                Reader::Aside => self.aside.as_ref().map(|aside| &aside.link),
                Reader::Launch(key) => self.watches.get(key).map(|watch| &watch.link),
            };
            if let Some(link) = link {
                link.again();
            }
        }
    }

    /// What the page's link read or saw; what an older link sends is not for it. The pieces of a
    /// reply or a thought, which come many times a second, wait for the window's next tick and are
    /// shown in its one frame; anything else is taken at once, after the pieces before it.
    pub fn apply(&mut self, token: u64, update: SessionUpdate, cx: &mut Context<Self>) {
        if let SessionUpdate::Live(event) = &update
            && matches!(event.name.as_str(), "agent.message" | "agent.thought")
        {
            self.pieces.push((token, update));
            if self.written.is_none() {
                let tick = clock::until_tick(cx);
                self.written = Some(cx.spawn(async move |this, cx| {
                    cx.background_executor().timer(tick).await;
                    this.update(cx, |this, cx| this.take_pieces(cx)).ok();
                }));
            }
            return;
        }
        self.take_pieces(cx);
        self.take(token, update, cx);
    }

    /// The pieces that waited for the tick are taken, in their order.
    pub fn take_pieces(&mut self, cx: &mut Context<Self>) {
        // This may be that very task: detached, not dropped, which would cancel it as it runs.
        if let Some(written) = self.written.take() {
            written.detach();
        }
        if !self.pieces.is_empty() {
            crate::timings::ticked([WRITING], cx);
        }
        for (token, piece) in std::mem::take(&mut self.pieces) {
            self.take(token, piece, cx);
        }
    }

    fn take(&mut self, token: u64, update: SessionUpdate, cx: &mut Context<Self>) {
        if let SessionUpdate::BrowserLive(news) = update {
            if self.live_token == token {
                let list = self.browsers(cx);
                list.update(cx, |list, cx| list.heard(news, cx));
            }
            return;
        }
        if let Some(key) = self
            .watches
            .iter()
            .find(|(_, w)| w.link.token() == token)
            .map(|(key, _)| key.clone())
        {
            return self.apply_watch(&key, update, cx);
        }
        let aside = self
            .aside
            .as_ref()
            .is_some_and(|aside| aside.link.token() == token);
        if !aside && self.token() != Some(token) {
            return;
        }
        if let SessionUpdate::Unread(unread) = update {
            let reader = if aside { Reader::Aside } else { Reader::Page };
            self.unread.insert(reader, unread);
            cx.notify();
            return;
        }
        let conversation = matches!(
            update,
            SessionUpdate::History { .. }
                | SessionUpdate::Earlier { .. }
                | SessionUpdate::EarlierFailed(_)
                | SessionUpdate::HistoryFailed(_)
                | SessionUpdate::Behind(_)
                | SessionUpdate::Live(_)
        );
        // While a launch of another machine is shown, its link fills the conversation; it says
        // nothing else of the page but its state.
        if aside {
            match update {
                SessionUpdate::Ghost(updates) => {
                    for update in updates {
                        self.apply(token, update, cx);
                    }
                    return;
                }
                SessionUpdate::Tree(tree) => {
                    self.forget_answered_folds(&tree, cx);
                    let Some(aside) = &mut self.aside else {
                        return;
                    };
                    let agent = tree
                        .iter()
                        .find(|agent| agent.id == aside.launch.agent)
                        .or(tree.first())
                        .cloned();
                    if aside.agent != agent {
                        aside.agent = agent;
                        self.refresh_conversation(cx);
                        self.ask_dock.update(cx, |dock, cx| dock.ask_again(cx));
                        cx.notify();
                    }
                    return;
                }
                _ if !conversation => return,
                _ => {}
            }
        } else if conversation && self.aside.is_some() {
            return;
        }
        match update {
            SessionUpdate::Ghost(updates) => {
                for update in updates {
                    match update {
                        // What it last held may be of before a question: it forgets no fold.
                        SessionUpdate::Tree(tree) => self.set_tree(tree, cx),
                        update => self.apply(token, update, cx),
                    }
                }
            }
            // Taken above.
            SessionUpdate::BrowserLive(_) => {}
            SessionUpdate::Tree(tree) => {
                self.forget_answered_folds(&tree, cx);
                self.set_tree(tree, cx)
            }
            SessionUpdate::History { events, earlier } => {
                self.histories += 1;
                self.read = true;
                // The dock learns that what waits now waited at the opening.
                self.ask_dock.update(cx, |dock, cx| dock.ask_again(cx));
                for event in &events {
                    self.note_decision(event);
                }
                if self.shown == self.opened.id {
                    for event in &events {
                        self.note_read(event, cx);
                    }
                }
                // What the root's cache last said, in the latest events.
                for event in &events {
                    self.cache_news(event, cx);
                }
                self.fold(events, earlier, cx);
                self.shown_started(false, cx);
                self.seek_quoted(cx);
            }
            SessionUpdate::Earlier { events, earlier } => {
                // What newer events decided stands.
                let known = self.decisions_shown().clone();
                for event in &events {
                    self.note_decision(event);
                }
                self.decisions_shown().extend(known);
                let mut events = events;
                let shown = self.conversation.update(cx, |view, _| view.take_events());
                events.extend(shown);
                self.fold(events, earlier, cx);
                self.seek_quoted(cx);
            }
            SessionUpdate::EarlierFailed(why) => {
                self.conversation
                    .update(cx, |view, cx| view.load_failed(why, cx));
            }
            SessionUpdate::Behind(why) => {
                let why = why.map(|why| SharedString::from(format!("{BEHIND}: {why}")));
                if self.behind != why {
                    self.behind = why;
                    cx.notify();
                }
            }
            // Taken above.
            SessionUpdate::Unread(_) => {}
            SessionUpdate::HistoryFailed(why) => {
                self.shown_started(true, cx);
                // A page asked for says why at its line; the first read, in place of the rows.
                match self.pages > 1 {
                    true => self
                        .conversation
                        .update(cx, |view, cx| view.load_failed(why, cx)),
                    false => self
                        .conversation
                        .update(cx, |view, cx| view.unread(why, cx)),
                }
            }
            // One row added or drawn again: nothing else is looked at.
            SessionUpdate::Live(event) => {
                self.note_decision(&event);
                if self.shown == self.opened.id {
                    self.sending_left(&event, cx);
                    self.note_read(&event, cx);
                }
                self.cache_news(&event, cx);
                // Each composer of the page hears the session it writes to.
                for reply in [Some(&self.reply), self.launched_reply.as_ref()] {
                    let Some(reply) = reply.map(|reply| reply.read(cx)) else {
                        continue;
                    };
                    if event.data["agent"].as_str() == Some(reply.session()) {
                        let limit = reply.limit().clone();
                        limit.update(cx, |limit, cx| limit.hear(&event, cx));
                    }
                }
                let (conversation, this) = (self.conversation.clone(), &*self);
                conversation.update(cx, |view, cx| {
                    let new = event.seq > view.model.last_seq();
                    let changes = view.model.apply(&event);
                    if new {
                        view.events.push(view.model.kept(event.clone()));
                    }
                    view.changed(&changes, this, cx);
                });
                if event.name == "agent.tool_call" {
                    self.sync_command_cards(cx);
                }
                self.note_activity(cx);
                self.sync_change(cx);
                if matches!(
                    event.name.as_str(),
                    "agent.prompted" | "agent.tool_served" | "agent.tool_call"
                ) {
                    self.fetch_pictures(cx);
                }
                self.shown_started(false, cx);
            }
            SessionUpdate::Requests(requests) => {
                self.requests = requests.into_iter().map(|r| (r.number, r)).collect();
                // The rail's cards do not wait for the conversation to be read.
                self.refresh_conversation(cx);
                self.follow_removal(cx);
            }
            // Read after the requests.
            SessionUpdate::VaultAsks(asks) => {
                self.vault_asks = asks;
                self.refresh_conversation(cx);
                self.sight_waiting(cx);
                // None waits any more: a later one is not what the user came for.
                self.seeking.set(false);
            }
            SessionUpdate::Decided { number, decision } => {
                self.decisions.insert(number, decision);
                self.refresh_conversation(cx);
            }
            SessionUpdate::Place(facts) => {
                self.rail
                    .update(cx, |rail, cx| rail.set_place(facts.map(|facts| *facts), cx));
            }
            SessionUpdate::PlaceForge(forge) => {
                self.rail.update(cx, |rail, cx| rail.set_forge(forge, cx));
            }
            SessionUpdate::PlaceTicket(ticket) => {
                self.rail.update(cx, |rail, cx| rail.set_ticket(ticket, cx));
            }
            SessionUpdate::Commands(rows) => {
                self.own_commands = rows;
                self.sync_commands(cx);
            }
            SessionUpdate::Subscriptions(rows) => {
                // A bot's are read with its routines (`BotComing`).
                if !self.coming.read(cx).is_bot() {
                    let wakes = crate::coming::Coming::wakes_of(&rows);
                    self.coming.update(cx, |list, cx| list.set(wakes, cx));
                }
                let list = self.subscriptions(cx);
                list.update(cx, |list, cx| list.set(rows, cx));
            }
            SessionUpdate::Browsers(cards) => {
                self.own_browsers = cards;
                self.sync_browsers(cx);
            }
            SessionUpdate::Leaves(rows) => {
                let list = self.leaves(cx);
                list.update(cx, |list, cx| list.set(rows, cx));
            }
            SessionUpdate::Exceptions(rows) => {
                let list = self.exceptions(cx);
                list.update(cx, |list, cx| list.set(rows, cx));
            }
            SessionUpdate::CommandOutput(output) => {
                self.command_panel
                    .update(cx, |panel, cx| panel.set(*output, cx));
            }
            SessionUpdate::OptionsRefused(reason) => {
                let options = self.reply.read(cx).options.clone();
                options.update(cx, |options, cx| options.refused(reason, cx));
            }
            // The rail lists it, and the card of each date in the conversation is drawn from it.
            SessionUpdate::BotComing(coming) => {
                let list = self.coming.clone();
                list.update(cx, |list, cx| list.set(coming, cx));
                self.conversation
                    .update(cx, |conversation, cx| conversation.dates_changed(&list, cx));
                self.note_work(cx);
            }
            SessionUpdate::BotListens(listens) => {
                self.bot_listens
                    .update(cx, |list, cx| list.set(listens, cx));
                self.note_work(cx);
            }
            // The list at the top reads them, and each task's card in the conversation.
            SessionUpdate::BotTasks(tasks) => {
                let list = self.bot_tasks.clone();
                list.update(cx, |list, cx| list.set(tasks, cx));
                self.conversation
                    .update(cx, |conversation, cx| conversation.tasks_changed(&list, cx));
                self.note_work(cx);
            }
        }
    }

    /// What the link of a launch of another machine of the tree read there: its tree and the
    /// requests it asked the user; its conversation is read where it is shown.
    fn apply_watch(&mut self, key: &str, update: SessionUpdate, cx: &mut Context<Self>) {
        let Some(watch) = self.watches.get_mut(key) else {
            return;
        };
        match update {
            SessionUpdate::Ghost(updates) => {
                for update in updates {
                    self.apply_watch(key, update, cx);
                }
                return;
            }
            SessionUpdate::Unread(unread) => {
                self.unread.insert(Reader::Launch(key.to_owned()), unread);
                cx.notify();
                return;
            }
            SessionUpdate::Tree(tree) => watch.tree = tree,
            SessionUpdate::Requests(requests) => {
                watch.requests = requests.into_iter().map(|r| (r.number, r)).collect();
            }
            SessionUpdate::VaultAsks(asks) => watch.vault_asks = asks,
            SessionUpdate::Browsers(cards) => {
                watch.browsers = cards;
                self.sync_browsers(cx);
                return;
            }
            // A task the user ran in its place there is no run of the page's tree: the page lists
            // the user's of its own place.
            SessionUpdate::Commands(rows) => {
                watch.commands = rows.into_iter().filter(|r| !r.agent.is_empty()).collect();
                self.sync_commands(cx);
                return;
            }
            SessionUpdate::CommandOutput(output) => {
                if self.watching_via.as_deref() == Some(key) {
                    self.command_panel
                        .update(cx, |panel, cx| panel.set(*output, cx));
                }
                return;
            }
            _ => return,
        }
        self.refresh_conversation(cx);
        self.sync_run_names(cx);
    }

    /// Makes the shown conversation's rows from its events read, oldest first: what the page
    /// opened on, or an earlier page with the events shown after it.
    fn fold(
        &mut self,
        events: Vec<flottille_protocol::Event>,
        earlier: bool,
        cx: &mut Context<Self>,
    ) {
        // The requests another agent of the tree asked are not in this one's events:
        // each is placed at the time it was asked.
        let placed = self
            .placed_here()
            .into_iter()
            .filter_map(|number| self.request(&self.shown_key(number)))
            .map(|r| (r.created_at, r.number))
            .collect();
        let launched_before = earlier && self.has_children();
        let follow = self.pages == 1;
        let (conversation, this) = (self.conversation.clone(), &*self);
        conversation.update(cx, |view, cx| {
            let read = Read {
                events,
                earlier,
                placed,
                launched_before,
                follow,
            };
            view.rebuild(read, this, cx)
        });
        self.refresh_conversation(cx);
        self.sync_command_cards(cx);
        self.note_activity(cx);
        self.sync_change(cx);
        self.fetch_pictures(cx);
    }

    pub(super) fn set_tree(&mut self, tree: Vec<TreeAgent>, cx: &mut Context<Self>) {
        for agent in &tree {
            let state = self.state_shown(agent);
            match self.statuses.get(&agent.id) {
                Some(status) => {
                    if status.read(cx).state() != state {
                        status.update(cx, |status, cx| status.set(state, cx));
                    }
                }
                None => {
                    let status = cx.new(|_| Status::new(state));
                    self.statuses.insert(agent.id.clone(), status);
                }
            }
        }
        if let Some(root) = tree.iter().find(|a| a.parent.is_none()) {
            let runs = Runs {
                provider: root.provider.clone(),
                model: root.model.clone(),
                effort: root.effort.clone(),
                pending: root.pending.clone(),
                working: root.state == "working",
            };
            let options = self.reply.read(cx).options.clone();
            options.update(cx, |options, cx| options.set_runs(runs, cx));
            let mode = self.reply.read(cx).mode.clone();
            let gate_mode = root.gate_mode.clone();
            mode.update(cx, |mode, cx| mode.set_mode(gate_mode, cx));
            let pinned = root.pinned;
            self.rail.update(cx, |rail, cx| rail.set_pinned(pinned, cx));
            let (places, waits) = (root.places.clone(), root.quota.is_some());
            options.update(cx, |options, cx| options.set_places(places.clone(), cx));
            self.rail
                .update(cx, |rail, cx| rail.set_places(places, waits, cx));
            let running = root.state == "working";
            let images = root.images;
            let queued = root.queued.clone();
            self.queued.update(cx, |list, cx| list.set(queued, cx));
            let tidying = root.tidying;
            self.queued
                .update(cx, |list, cx| list.set_tidying(tidying == Some(true), cx));
            self.conversation
                .update(cx, |view, cx| view.set_tidying(tidying == Some(true), cx));
            let compacting = root.compacting;
            self.queued
                .update(cx, |list, cx| list.set_compacting(compacting, cx));
            self.sync_pending(cx);
            self.fetch_pictures(cx);
            // Between turns, why its last turn failed and its session stayed (`agent.released`,
            // reason `failed`): said once, in the state line.
            let stayed = (root.state == "idle")
                .then(|| root.state_reason.clone())
                .flatten();
            self.reply.update(cx, |reply, cx| {
                reply.set_images(images);
                reply.set_stayed(stayed, cx);
                reply.set_tidying(tidying.is_some(), cx);
                reply.set_running(running, cx)
            });
        }
        // Each composer of the page has the wait of the agent it writes to.
        for reply in [Some(&self.reply), self.launched_reply.as_ref()] {
            let Some(reply) = reply.map(|reply| reply.read(cx)) else {
                continue;
            };
            let Some(agent) = tree.iter().find(|agent| agent.id == reply.session()) else {
                continue;
            };
            let (wait, near) = (agent.quota.clone(), agent.limit_near.clone());
            let running = state_of(agent) == AgentState::Running;
            reply
                .limit()
                .clone()
                .update(cx, |limit, cx| limit.set(wait, near, running, cx));
        }
        let names: HashMap<String, String> =
            tree.iter().map(|a| (a.id.clone(), name_of(a))).collect();
        let rows: Vec<RailAgent> = tree
            .iter()
            .filter_map(|agent| {
                let status = self.statuses.get(&agent.id)?.clone();
                Some(RailAgent {
                    id: agent.id.clone(),
                    name: name_of(agent),
                    provider: agent.provider.clone(),
                    model: agent.model.clone(),
                    runs_on: match agent.depth {
                        // The root's row says what the session runs on, its account with it.
                        0 => root_runs_on(&self.providers, agent),
                        _ => runs_on(&self.providers, &agent.provider, agent.model.as_deref()),
                    },
                    model_effort: agent.runs_on.clone(),
                    depth: agent.depth,
                    parent: agent.parent.clone(),
                    ended: matches!(state_of(agent), AgentState::Completed | AgentState::Stopped),
                    context: agent.context,
                    context_tokens: agent.context_tokens,
                    doing: agent.doing.clone(),
                    waits_on_subscription: agent.waiting_on.as_deref() == Some("subscription"),
                    compacting: agent.compacting,
                    out_of_quota: agent
                        .quota
                        .as_ref()
                        .filter(|_| state_of(agent) == AgentState::Waiting)
                        .cloned(),
                    status,
                    extensions: agent.extensions.clone(),
                    lasting: agent.lasting,
                    place: agent.workspace.clone(),
                    asks: agent.asks.clone(),
                    attention: agent.attention,
                })
            })
            .collect();
        self.rail.update(cx, |rail, cx| rail.set_agents(rows, cx));
        let changed = self.tree != tree;
        let ended = |tree: &[TreeAgent]| {
            tree.iter()
                .find(|a| a.parent.is_none())
                .map(|root| matches!(root.state.as_str(), "ended" | "failed"))
        };
        let (was_ended, now_ended) = (ended(&self.tree), ended(&tree));
        let root = |tree: &[TreeAgent]| older_tools(tree.iter().find(|a| a.parent.is_none()));
        let older_changed = root(&self.tree) != root(&tree);
        // The root's questions, and those each agent it launched asks its launcher.
        let questions = |tree: &[TreeAgent]| {
            tree.iter()
                .map(|a| (a.questions.clone(), a.launcher_questions.clone()))
                .collect::<Vec<_>>()
        };
        let asked_changed = questions(&self.tree) != questions(&tree);
        let was_waiting = self.reloads_after_turn();
        let names_changed = self.tree.iter().map(name_of).ne(tree.iter().map(name_of));
        self.tree = tree;
        self.sync_run_names(cx);
        // A child's tabs are under its name, which the tree gives (#1937).
        if names_changed && !self.own_browsers.is_empty() {
            self.sync_browsers(cx);
        }
        // The line of a reload that waits for the turn comes and goes with the daemon's word.
        if older_changed || was_waiting != self.reloads_after_turn() {
            cx.notify();
        }
        if let Some(now_ended) = now_ended.filter(|now| was_ended != Some(*now)) {
            if was_ended.is_some() {
                // Ended or resumed: what was said before it is over.
                self.resume_error = None;
            }
            if !now_ended {
                self.resuming = false;
            }
            cx.notify();
        }
        if std::mem::take(&mut self.unchecked) && !self.tree.iter().any(|a| a.id == self.shown) {
            let root = self.opened.id.clone();
            self.show(&root, cx);
        }
        if changed {
            let conversation = self.conversation.clone();
            conversation.update(cx, |view, _| view.model.set_names(names));
            self.refresh_conversation(cx);
        } else if asked_changed {
            self.refresh_conversation(cx);
        }
        if asked_changed {
            self.ask_dock.update(cx, |dock, cx| dock.ask_again(cx));
        }
    }
}
