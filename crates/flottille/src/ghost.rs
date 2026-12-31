//! The local ghost of each session of another machine (`docs/remote.md`, "Machines are one",
//! point 4): its conversation, its tree and its waits, kept in this machine's store from that
//! machine's events, so that opening it waits for no link and works while that machine is off.
//!
//! Once a link to a runner is made, this machine asks it for its sessions' ghosts (`ghost`), each
//! from after the last event it holds of it; the runner answers on the same stream what each one
//! missed (only that: its last events when it missed more than a ghost keeps), then each event of
//! its listed root sessions as it is stored, their tree and waits again when they move, and the end
//! of a session that leaves its list. The live children that machine's agents launched here are
//! served beside them by their view alone, though no list names them (#1716): their root's row
//! there counts their browsers from their line, as it counts those of a child of its own, and
//! nothing there reads their conversation, which stays here. Every part is what that machine's own handlers show
//! (`agent.show`'s events, `agent.tree`, `approval.list`, `vault.asks`, `run.list`), its secrets masked there
//! as they are for its own window: a ghost never holds more than that machine would show.
//!
//! The ghost only reflects: no method writes it but what that machine sends, and what the user
//! does to the session goes to that machine, through the same code as for a session there.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Arc;
use std::time::Duration;

use flottille_link::{
    GHOST_EVENTS, GhostAsk, GhostNews, Link, LinkError, MOST_SESSIONS, MachineMessage, Message,
    PublicKey, Received, Role, Streamed,
};
use flottille_protocol::Event;
use flottille_protocol::pages::Pages;
use serde_json::{Value, json};
use tokio::sync::broadcast::error::RecvError;

use flottille_core::store::{Launch, LaunchFilter};

use crate::daemon::Daemon;
use crate::link::Remote;
use crate::projects::Failure;

/// How long a session's tree and waits wait for its events to pause before they are sent again,
/// and how long at most from the first event that moved them.
const VIEW_QUIET: Duration = Duration::from_millis(150);
const VIEW_LATEST: Duration = Duration::from_secs(1);
/// The most bytes of events a frame holds: under the link's frame limit, with room to spare.
const FRAME_BYTES: usize = flottille_link::FRAME_LIMIT / 2;
/// The events of a session's stream of words: they move nothing of its tree or its waits.
const STREAMED: [&str; 2] = ["agent.message", "agent.thought"];

// The session's machine.

/// Serves the ghosts `ask` asks for, of the machine `name` of key `key`, for as long as the stream
/// lasts.
pub(crate) async fn serve(
    remote: Arc<Remote>,
    name: String,
    key: PublicKey,
    received: Received,
    ask: GhostAsk,
) {
    if let Err(why) = ask.check() {
        received.answer(Err(why));
        return;
    }
    let Some(daemon) = remote.daemon() else {
        received.answer(Err("the daemon is stopping".to_owned()));
        return;
    };
    // Subscribed before anything is read: what is stored from now comes live, what was before
    // comes in the catch-up, and an event in both is sent once.
    let Some(live) = daemon.live() else {
        received.answer(Err("the daemon is stopping".to_owned()));
        return;
    };
    let mut stream = received.stream();
    if !stream.send(b"{}").await {
        return;
    }
    let lists = remote.listed_sessions();
    let mut serving = Serving {
        daemon,
        name,
        machine: crate::link::hex_of(&key),
        known: ask.after,
        children: HashSet::new(),
        sent: HashMap::new(),
        roots: HashMap::new(),
        stale: HashSet::new(),
    };
    serving.run(&mut stream, live, lists).await;
    stream.end().await;
}

/// One machine's stream of ghosts.
struct Serving {
    daemon: Arc<Daemon>,
    /// The machine it is for, as the log names it.
    name: String,
    /// Its key, as the launches name it.
    machine: String,
    /// Where that machine's ghosts stopped when it asked: a session that joins the list later
    /// catches up from there.
    known: BTreeMap<String, u64>,
    /// The live children that machine's agents launched here, served by their view alone.
    children: HashSet<String>,
    /// Each listed session served, and the last of its events sent.
    sent: HashMap<String, u64>,
    /// The root of each agent met, by its id.
    roots: HashMap<String, String>,
    /// The sessions whose tree or waits moved since they were last sent.
    stale: HashSet<String>,
}

impl Serving {
    async fn run(
        &mut self,
        stream: &mut Streamed,
        mut live: tokio::sync::broadcast::Receiver<Event>,
        mut lists: tokio::sync::watch::Receiver<Option<flottille_link::SessionList>>,
    ) {
        let gone = stream.gone();
        tokio::pin!(gone);
        // A list not made yet says nothing of what left it: waited for. None comes while this
        // machine is no runner, which lists no session.
        while lists.borrow_and_update().is_none() {
            tokio::select! {
                _ = &mut gone => return,
                changed = lists.changed() => if changed.is_err() { return },
            }
        }
        let listed = ids_of(&lists.borrow_and_update());
        let children = self.children_now(&listed);
        // A ghost of a session that left the list while that machine was away goes now, and one
        // of a child that ended meanwhile.
        let left: Vec<String> = self
            .known
            .keys()
            .filter(|id| !listed.contains(*id) && !children.contains(*id))
            .cloned()
            .collect();
        for id in left {
            if !self.gone(stream, &id).await {
                return;
            }
        }
        if !self.list(stream, listed, children).await {
            return;
        }
        let mut stale_since: Option<tokio::time::Instant> = None;
        let mut quiet_from = tokio::time::Instant::now();
        loop {
            let due = stale_since.map(|since| (since + VIEW_LATEST).min(quiet_from + VIEW_QUIET));
            let wake = async {
                match due {
                    Some(due) => tokio::time::sleep_until(due).await,
                    None => std::future::pending().await,
                }
            };
            tokio::select! {
                _ = &mut gone => return,
                changed = lists.changed() => {
                    if changed.is_err() {
                        return;
                    }
                    // No list any more (no runner now) is no session gone.
                    if lists.borrow_and_update().is_none() {
                        continue;
                    }
                    let listed = ids_of(&lists.borrow_and_update());
                    let children = self.children_now(&listed);
                    if !self.list(stream, listed, children).await {
                        return;
                    }
                }
                event = live.recv() => {
                    // The sessions whose conversation moved: what each has after its last sent
                    // is read as `agent.show` reads it.
                    let mut touched: HashSet<String> = HashSet::new();
                    let mut joined: HashSet<String> = HashSet::new();
                    let mut next = Some(event);
                    let mut taken = 0;
                    while let Some(event) = next.take() {
                        match event {
                            Ok(event) => self.take(event, &mut touched, &mut joined),
                            // Too many at once: each listed session reads what it missed.
                            Err(RecvError::Lagged(_)) => {
                                touched.extend(self.sent.keys().cloned());
                                self.stale.extend(self.sent.keys().cloned());
                                self.stale.extend(self.children.iter().cloned());
                            }
                            Err(RecvError::Closed) => return,
                        }
                        taken += 1;
                        // What came meanwhile goes in the same frames.
                        if taken < 256 {
                            next = match live.try_recv() {
                                Err(tokio::sync::broadcast::error::TryRecvError::Lagged(n)) => {
                                    Some(Err(RecvError::Lagged(n)))
                                }
                                other => other.ok().map(Ok),
                            };
                        }
                    }
                    // A child that machine launched here, met for the first time: its view.
                    for id in joined {
                        if self.children.insert(id.clone()) && !self.view(stream, &id).await {
                            return;
                        }
                    }
                    for id in touched {
                        let Some(&from) = self.sent.get(&id) else {
                            continue;
                        };
                        let (events, reset, earlier) = self.missed(&id, from);
                        if let Some(last) = events.last() {
                            self.sent.insert(id.clone(), last.seq);
                        }
                        if !self.events(stream, &id, events, reset, earlier).await {
                            return;
                        }
                    }
                    if !self.stale.is_empty() {
                        quiet_from = tokio::time::Instant::now();
                        stale_since.get_or_insert(quiet_from);
                    }
                }
                () = wake => {
                    stale_since = None;
                    let stale: Vec<String> = self.stale.drain().collect();
                    for id in stale {
                        let sent = if self.sent.contains_key(&id) {
                            self.view(stream, &id).await
                        } else if !self.children.contains(&id) {
                            true
                        } else if live_child(&self.daemon, &self.machine, &id) {
                            self.view(stream, &id).await
                        } else {
                            // A child that ended, which no list names, goes with its end.
                            self.children.remove(&id);
                            self.gone(stream, &id).await
                        };
                        if !sent {
                            return;
                        }
                    }
                }
            }
        }
    }

    /// The live children that machine's agents launched here, those `listed` aside.
    fn children_now(&self, listed: &[String]) -> HashSet<String> {
        self.daemon
            .read(|store| store.live_children_in(&self.machine, None))
            .unwrap_or_default()
            .into_iter()
            .filter(|child| !listed.contains(child))
            .collect()
    }

    /// An event stored: its session's conversation is read again when it is one of a listed
    /// session's; its tree marked to be sent again when it moves it, a child's too. A live child
    /// that machine launched here, not served yet, `joined`.
    fn take(&mut self, event: Event, touched: &mut HashSet<String>, joined: &mut HashSet<String>) {
        // What ties a session to its project's work moves with the ticket and the branch of its
        // workspace, which name no agent.
        if matches!(
            event.name.as_str(),
            "workspace.ticket" | "workspace.changed"
        ) {
            let sent: Vec<String> = self.sent.keys().cloned().collect();
            let agents = self.daemon.read(|store| store.agents_of(&sent));
            let within = agents.unwrap_or_default().into_iter().filter(|agent| {
                event.data["project"] == agent.project.as_str()
                    && event.data["workspace"].as_str() == agent.workspace.as_deref()
            });
            self.stale.extend(within.map(|agent| agent.id));
            return;
        }
        let Some(agent) = event.data["agent"].as_str().map(str::to_owned) else {
            return;
        };
        if self.sent.get(&agent).is_some_and(|last| event.seq > *last) {
            touched.insert(agent.clone());
        }
        if STREAMED.contains(&event.name.as_str()) {
            return;
        }
        // A browser of a child on another machine names its root here, which its agent does not
        // lead to: that root's line counts it.
        if event.name == "connection.browser" {
            let roots = event.data["roots"].as_array().into_iter().flatten();
            for root in roots.filter_map(Value::as_str) {
                if self.sent.contains_key(root) {
                    self.stale.insert(root.to_owned());
                }
            }
        }
        let root = match self.roots.get(&agent) {
            Some(root) => root.clone(),
            None => {
                let root = crate::tree::root_of(&self.daemon, &agent);
                self.roots.insert(agent, root.clone());
                root
            }
        };
        if self.sent.contains_key(&root) || self.children.contains(&root) {
            self.stale.insert(root);
        } else if live_child(&self.daemon, &self.machine, &root) {
            joined.insert(root);
        }
    }

    /// The list is `listed` now, and the live children `children`: each session that left them
    /// goes, each that joined the list catches up, each child that joined has its view.
    async fn list(
        &mut self,
        stream: &mut Streamed,
        listed: Vec<String>,
        children: HashSet<String>,
    ) -> bool {
        let left: Vec<String> = self
            .sent
            .keys()
            .filter(|id| !listed.contains(*id))
            .cloned()
            .collect();
        for id in left {
            self.sent.remove(&id);
            if !children.contains(&id) && !self.gone(stream, &id).await {
                return false;
            }
        }
        let ended: Vec<String> = self.children.difference(&children).cloned().collect();
        for id in ended {
            self.children.remove(&id);
            if !listed.contains(&id) && !self.gone(stream, &id).await {
                return false;
            }
        }
        for id in children {
            if self.children.insert(id.clone()) && !self.view(stream, &id).await {
                return false;
            }
        }
        for id in listed {
            if self.sent.contains_key(&id) {
                continue;
            }
            let from = self.known.get(&id).copied().unwrap_or(0);
            if !self.catch_up(stream, &id, from).await {
                return false;
            }
        }
        true
    }

    async fn gone(&mut self, stream: &mut Streamed, id: &str) -> bool {
        self.known.remove(id);
        send(
            stream,
            &GhostNews {
                session: id.to_owned(),
                gone: true,
                ..GhostNews::default()
            },
        )
        .await
    }

    /// What the ghost of `id` holding its events up to `from` missed: what came after, or its
    /// last events in place of what it holds (`reset`, and whether it has `earlier` ones) when it
    /// holds none or missed more than a ghost keeps.
    fn missed(&self, id: &str, from: u64) -> (Vec<Event>, bool, Option<bool>) {
        if from != 0 {
            let missed = self
                .daemon
                .read(|store| store.agent_page_after(id, from, GHOST_EVENTS))
                .unwrap_or_default();
            if !missed.more {
                return (missed.events, false, None);
            }
        }
        let last = self
            .daemon
            .read(|store| store.agent_page_before(id, u64::MAX, GHOST_EVENTS))
            .unwrap_or_default();
        (last.events, true, Some(last.more))
    }

    /// What the ghost of `id` missed after its event `from`, then its tree and waits.
    async fn catch_up(&mut self, stream: &mut Streamed, id: &str, from: u64) -> bool {
        let (events, reset, earlier) = self.missed(id, from);
        eprintln!(
            "flottille daemon: the ghost of session {id} for {} caught up from event {from}: {} \
             events",
            self.name,
            events.len()
        );
        self.sent
            .insert(id.to_owned(), events.last().map_or(from, |event| event.seq));
        self.events(stream, id, events, reset, earlier).await && self.view(stream, id).await
    }

    /// `events` of `id`, in frames that fit the link: the first one says `reset` and `earlier`,
    /// sent even with no event.
    async fn events(
        &self,
        stream: &mut Streamed,
        id: &str,
        events: Vec<Event>,
        reset: bool,
        earlier: Option<bool>,
    ) -> bool {
        let mut frame = GhostNews {
            session: id.to_owned(),
            reset,
            earlier,
            ..GhostNews::default()
        };
        let mut head = reset || earlier.is_some();
        let mut bytes = 0;
        for event in events {
            let mut event = serde_json::to_value(&event).unwrap_or_default();
            let mut size = event.to_string().len();
            // One too large for the link is given cut, as `agent.show` gives it (#2217).
            if size > FRAME_BYTES {
                if !crate::fits::cut(&mut event, FRAME_BYTES) {
                    eprintln!(
                        "flottille daemon: an event of session {id} is too large for its ghost on \
                         {}: it is left out of it",
                        self.name
                    );
                    continue;
                }
                size = event.to_string().len();
            }
            if bytes + size > FRAME_BYTES && !frame.events.is_empty() {
                if !send(stream, &frame).await {
                    return false;
                }
                head = false;
                frame = GhostNews {
                    session: id.to_owned(),
                    ..GhostNews::default()
                };
                bytes = 0;
            }
            bytes += size;
            frame.events.push(event);
        }
        if frame.events.is_empty() && !head {
            return true;
        }
        send(stream, &frame).await
    }

    /// The tree and the waits of `id`, as this machine's own window reads them.
    async fn view(&self, stream: &mut Streamed, id: &str) -> bool {
        let Some(view) = view_of(&self.daemon, id).await else {
            return true;
        };
        send(
            stream,
            &GhostNews {
                session: id.to_owned(),
                view: Some(view),
                ..GhostNews::default()
            },
        )
        .await
    }
}

/// Whether `id` is a live child an agent of the machine of key `machine` launched here.
fn live_child(daemon: &Daemon, machine: &str, id: &str) -> bool {
    daemon
        .read(|store| store.live_children_in(machine, Some(id)))
        .is_ok_and(|children| !children.is_empty())
}

fn ids_of(list: &Option<flottille_link::SessionList>) -> Vec<String> {
    list.iter()
        .flat_map(|list| &list.sessions)
        .map(|session| session.id.clone())
        .collect()
}

async fn send(stream: &mut Streamed, news: &GhostNews) -> bool {
    let frame = serde_json::to_vec(news).expect("a ghost's news is JSON");
    stream.send(&frame).await
}

/// The tree of the session `id` and what waits in it, through the very handlers its own window
/// reads them by: `agent.tree`, `approval.list`, the vault asks of its agents, what its tree
/// follows (`subscription.list`), which its row says as a row of this machine says it, and the
/// runs of its tree (`run.list`), which a page shows while this machine is off (#1974).
async fn view_of(daemon: &Arc<Daemon>, id: &str) -> Option<Value> {
    let tree = crate::agents::call(daemon.clone(), "agent.tree", json!({"agent": id}))
        .await
        .ok()?;
    let requests = crate::approvals::call(daemon.clone(), "approval.list", json!({"tree": id}))
        .await
        .ok()?;
    let mut asks = Pages::new("vault.asks", json!({}));
    loop {
        let page = crate::vault::call(daemon.clone(), "vault.asks", asks.params()).await;
        if !asks.add(page.ok()?) {
            break;
        }
    }
    let asks = asks.read();
    let agents: HashSet<&str> = tree["agents"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|entry| entry["agent"]["id"].as_str())
        .collect();
    let asks: Vec<&Value> = asks["asks"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|ask| ask["agent"].as_str().is_some_and(|a| agents.contains(a)))
        .collect();
    let subscriptions =
        crate::subscriptions::call(daemon, "subscription.list", json!({"tree": id})).ok()?;
    let mut view = json!({"tree": tree["agents"], "requests": requests["requests"], "asks": asks,
        "subscriptions": subscriptions["subscriptions"],
        // What ties it to a ticket and to pull requests, for the work of its project there.
        "holds": crate::project_work::held_by(daemon, id)});
    // A tree whose runs cannot be read still has its tree and waits said, its runs left out: the
    // machine that keeps the ghost keeps the runs it last had (#1981).
    if let Ok(listed) = crate::run_methods::call(
        daemon.clone(),
        "run.list",
        json!({"tree": id, "ended": true}),
    )
    .await
    {
        view["runs"] = listed["commands"].clone();
    }
    // The lines of each run's card are what may not fit a frame: their last lines stay.
    if view.to_string().len() > FRAME_BYTES {
        // Read without indexing, which would write a null where the runs are left out.
        let runs = view.get_mut("runs").and_then(Value::as_array_mut);
        for run in runs.into_iter().flatten() {
            run["tail"] = Value::Array(Vec::new());
        }
    }
    // Then the requests, each with its call whole (`fits`): the oldest that fit beside the rest,
    // none when even one does not, so that the view is sent and the ghost goes on.
    if view.to_string().len() > FRAME_BYTES
        && let Some(mut requests) = view["requests"].as_array().cloned()
    {
        view["requests"] = Value::Array(Vec::new());
        let around = view.to_string().len();
        crate::fits::fit_within(&mut requests, around, crate::fits::Keep::First, FRAME_BYTES);
        if around + Value::Array(requests.clone()).to_string().len() <= FRAME_BYTES {
            view["requests"] = Value::Array(requests);
        }
    }
    Some(view)
}

// The machine that shows it.

/// Asks the machine `name`, linked by `link` of `generation`, for the ghosts of its sessions, and
/// keeps them while that link is the machine's.
pub(crate) async fn follow(remote: Arc<Remote>, link: Link, name: String, generation: u64) {
    let key = link.peer();
    let Some(daemon) = remote.daemon() else {
        return;
    };
    let machine = crate::link::hex_of(&key);
    // Only a runner lists sessions: only a runner's have a ghost.
    let (asking, cursors_of) = (remote.clone(), daemon.clone());
    let at = machine.clone();
    let after = crate::timings::spawn_blocking(move || {
        let (members, _) = asking.listed().ok()?;
        let member = members.by_machine(&key)?;
        (member.role == Role::Runner).then_some(())?;
        cursors_of.read(|store| store.ghost_cursors(&at)).ok()
    })
    .await
    .ok()
    .flatten();
    let Some(after) = after else {
        return;
    };
    let ask = GhostAsk {
        after: after.into_iter().collect(),
    };
    let Ok(mut answers) = link
        .ask(&Message::Machine(MachineMessage::Ghost(ask)))
        .await
    else {
        return;
    };
    match answers.next().await {
        Some(Ok(_)) => {}
        Some(Err(LinkError::Declined { reason, .. }))
            if reason == flottille_link::UNKNOWN_MESSAGE =>
        {
            eprintln!(
                "flottille daemon: {name} runs an older Flottille, which keeps no ghost of its \
                 sessions here until it is updated (flottille update): they are read there"
            );
            return;
        }
        Some(Err(error)) => {
            eprintln!("flottille daemon: the ghosts of {name}'s sessions were not asked: {error}");
            return;
        }
        None => return,
    }
    while let Some(Ok(frame)) = answers.next().await {
        let news = match serde_json::from_value::<GhostNews>(frame) {
            Ok(news) => news,
            Err(error) => {
                eprintln!("flottille daemon: {name} sent what is no ghost's: {error}");
                return;
            }
        };
        if let Err(why) = news.check() {
            eprintln!("flottille daemon: a ghost {name} sent was not kept: {why}");
            continue;
        }
        let (keeping, daemon, machine) = (remote.clone(), daemon.clone(), machine.clone());
        let kept = crate::timings::spawn_blocking(move || {
            keep(&keeping, &daemon, &key, generation, &machine, &news)
        })
        .await
        .unwrap_or(false);
        if !kept {
            return;
        }
    }
}

/// Keeps `news` of the machine of `key`, while its link of `generation` is the one kept: whether
/// to go on.
fn keep(
    remote: &Remote,
    daemon: &Daemon,
    key: &PublicKey,
    generation: u64,
    machine: &str,
    news: &GhostNews,
) -> bool {
    if !remote.on_link(key, generation) {
        return false;
    }
    // Its role as of this frame, as `took_sessions` and `took_offers` check it for each message:
    // a runner made a viewer on the same link writes nothing from then on.
    let runner = remote.listed().is_ok_and(|(members, _)| {
        members
            .by_machine(key)
            .is_some_and(|member| member.role == Role::Runner)
    });
    if !runner {
        eprintln!(
            "flottille daemon: {machine} is no runner: its ghost of {} is not kept",
            news.session
        );
        return true;
    }
    // A child an agent of this machine launched there: its root's row here counts its browsers.
    let child = (news.view.is_some() || news.gone)
        .then(|| launched_child(daemon, machine, &news.session))
        .flatten();
    let before = child
        .as_ref()
        .map(|_| browsers_in(daemon, machine, &news.session));
    let part = flottille_core::store::GhostPart {
        session: &news.session,
        events: &news.events,
        reset: news.reset,
        earlier: news.earlier,
        view: news.view.as_ref(),
        gone: news.gone,
    };
    let kept = daemon.write(|store| {
        store
            .keep_ghost(machine, &part, now(), MOST_SESSIONS, GHOST_EVENTS)
            .map(|kept| (kept, None))
    });
    if news.view.is_some() && matches!(kept, Ok(true)) {
        crate::bot_tasks::session_seen(daemon, machine, &news.session);
    }
    // Its role may have changed since it was checked: then the next list cuts it again.
    remote.kept_for(key);
    match kept {
        // What its row shows of it (its line, what its tree follows) is in that machine's list
        // here: the clients that watch read it again, as for a list that machine sent.
        Ok(true) if news.view.is_some() || news.gone => {
            if let Some(name) = remote.name_of(key) {
                remote.emit(
                    "remote.sessions",
                    json!({"name": name, "session": news.session}),
                );
            }
        }
        Ok(true) => {}
        Ok(false) => eprintln!(
            "flottille daemon: the ghost of session {} was not kept: this machine holds \
             {MOST_SESSIONS} of that machine's already",
            news.session
        ),
        Err(error) => eprintln!(
            "flottille daemon: the ghost of session {} could not be kept: {error}",
            news.session
        ),
    }
    if let (Some(launch), Some(before)) = (child, before) {
        let after = browsers_in(daemon, machine, &news.session);
        if after != before {
            // As a browser of its own tree that opened or closed, named by the agent that drives
            // it, as on one machine: the window counts it again. In no conversation.
            let root = crate::tree::root_of(daemon, &launch.caller);
            let data = json!({"agent": news.session, "open": after > before, "listed": true,
                "roots": [root], "agents": [news.session]});
            if let Err(error) = daemon.emit("connection.browser", data) {
                eprintln!(
                    "flottille daemon: the browsers of {}: {error}",
                    news.session
                );
            }
        }
    }
    true
}

/// The launch of a child that an agent of this machine started as `session` on the machine of key
/// `machine`.
fn launched_child(daemon: &Daemon, machine: &str, session: &str) -> Option<Launch> {
    daemon
        .read(|store| store.launches("out", Some(machine), LaunchFilter::Agent(session)))
        .ok()?
        .into_iter()
        .find(|launch| launch.kind == "child" && launch.state != "refused")
}

/// How many browsers the ghost of `session` of the machine of key `machine` says its session has
/// open: its line's `browsers`, which counts its own tree's there.
fn browsers_in(daemon: &Daemon, machine: &str, session: &str) -> usize {
    daemon
        .read(|store| store.ghost_browsers(machine, session))
        .unwrap_or(0)
}

/// How many browsers the children each root's tree launched on other machines have open there,
/// as their ghosts say (#1716), by root: its row counts them beside its own. Read once for a
/// whole list, and nothing more while no such child has one open.
pub(crate) fn browsers_elsewhere(daemon: &Daemon) -> HashMap<String, usize> {
    let mut by_root: HashMap<String, usize> = HashMap::new();
    for (caller, browsers) in daemon
        .read(|store| store.browsers_launched_out())
        .unwrap_or_default()
    {
        *by_root
            .entry(crate::tree::root_of(daemon, &caller))
            .or_default() += browsers;
    }
    by_root
}

fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |since| since.as_millis() as u64)
}

/// `remote.ghost {machine, session}`: what this machine keeps of the session `session` of the
/// machine `machine` (by its name), read from its own store alone: `{events, more, view, last}`.
pub(crate) fn read(daemon: &Daemon, params: Value) -> Result<Value, Failure> {
    #[derive(serde::Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Asked {
        machine: String,
        session: String,
    }
    let asked: Asked = serde_json::from_value(params)?;
    let lists = daemon.read(|store| store.machine_sessions())?;
    let not_found = || {
        Failure::new(
            flottille_protocol::code::NOT_FOUND,
            format!(
                "this machine holds no ghost of the session {} of {}",
                asked.session, asked.machine
            ),
        )
    };
    let key = lists
        .into_iter()
        .find(|(_, name, ..)| *name == asked.machine)
        .map(|(key, ..)| key)
        .ok_or_else(not_found)?;
    let ghost = daemon
        .read(|store| store.ghost(&key, &asked.session))?
        .ok_or_else(not_found)?;
    let last = ghost.events.last().map(|event| event["seq"].clone());
    Ok(json!({
        "events": ghost.events,
        "more": ghost.earlier,
        "view": ghost.view,
        "last": last,
    }))
}
