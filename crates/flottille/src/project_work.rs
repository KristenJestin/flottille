//! The work of a project (`docs/projects.md`, "Its work"; `project.work`): a ticket, its sessions
//! and its pull request are one piece of it when what ties them is sure, and the daemon says in a
//! sentence where the whole stands. Read from what Flottille holds already (the items, the
//! workspaces, the sessions of every machine, the bots' tasks), nothing stored and nothing asked
//! of a forge or of a tracker.

use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use flottille_core::agent::Agent;
use flottille_core::approval;
use flottille_core::bot::{BotTask, TaskState};
use flottille_core::declared::ProjectTracker;
use flottille_core::item::{Filter, Item};
use flottille_core::project::Project;
use flottille_core::store::{Store, now_ms};
use flottille_core::ticket::Key;
use flottille_core::workspace::Workspace;
use flottille_protocol::refs::{Ref, Reference, short_title};
use flottille_protocol::words;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::sync::{broadcast, watch};

use crate::bot_tasks::{Drawing, Drawn, Holds};
use crate::daemon::Daemon;
use crate::fits::Keep;
use crate::projects::Failure;
use crate::task_doing::{BURST, Session, Waits};
use crate::tickets::progress::{closed_by, named};

/// How long what is done is still told.
const LATELY_MS: u64 = 7 * 24 * 60 * 60 * 1000;

/// The states of a piece, a task's own words, in the order they are told: what waits for the user
/// first.
const STATES: [TaskState; 4] = [
    TaskState::WaitingForYou,
    TaskState::InProgress,
    TaskState::ToDo,
    TaskState::Done,
];

/// The work of the projects asked for, as last read: nothing is read again until something that may
/// change it happens.
#[derive(Default)]
pub struct Work {
    /// How many times something that may change a piece happened.
    moved: AtomicU64,
    kept: Mutex<HashMap<String, Kept>>,
}

struct Kept {
    /// `Work::moved` as it was before the pieces were read.
    moved: u64,
    read: Read,
}

/// The work of a project as it was read.
#[derive(Clone, Debug, Default, PartialEq)]
struct Read {
    pieces: Vec<Value>,
    bots: Vec<Value>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Asked {
    project: String,
}

/// `project.work {project}`.
pub async fn call(daemon: Arc<Daemon>, params: Value) -> Result<Value, Failure> {
    let asked: Asked = serde_json::from_value(params)?;
    let project = crate::projects::load_project(&daemon, &asked.project)?;
    crate::timings::spawn_blocking(move || {
        let mut kept = daemon.work.kept.lock().unwrap();
        let read = read(&daemon, &project, &mut kept)?;
        drop(kept);
        Ok(answer(&project.name, read, now_ms()))
    })
    .await
    .map_err(|error| Failure::new("unavailable", error.to_string()))?
}

/// The answer, without what was done too long ago since the pieces were read.
fn answer(project: &str, read: Read, now: u64) -> Value {
    let Read { mut pieces, bots } = read;
    pieces.retain(|piece| {
        piece["state"] != TaskState::Done.as_str()
            || piece["doing"]["at"].as_u64().unwrap_or(0) + LATELY_MS >= now
    });
    let count = |state: TaskState| {
        let of = pieces.iter().filter(|one| one["state"] == state.as_str());
        (state.as_str().to_owned(), json!(of.count()))
    };
    let counts: serde_json::Map<String, Value> = STATES.into_iter().map(count).collect();
    let mut said = json!({"project": project, "counts": counts, "bots": bots, "more": false});
    let around = said.to_string().len();
    said["more"] = crate::fits::fit(&mut pieces, around, Keep::First).into();
    said["pieces"] = pieces.into();
    said
}

/// The pieces of the project, read again only when something happened since they last were. One
/// that changed since is told to the clients.
fn read(
    daemon: &Daemon,
    project: &Project,
    kept: &mut HashMap<String, Kept>,
) -> Result<Read, Failure> {
    let moved = daemon.work.moved.load(Ordering::SeqCst);
    if let Some(kept) = kept.get(&project.name)
        && kept.moved == moved
    {
        return Ok(kept.read.clone());
    }
    let read = work_of(daemon, project)?;
    let now = Kept {
        moved,
        read: read.clone(),
    };
    let was = kept.insert(project.name.clone(), now);
    if was.is_some_and(|was| was.read != read) {
        tell(daemon, &project.name);
    }
    Ok(read)
}

fn tell(daemon: &Daemon, project: &str) {
    let _ = daemon.emit("project.work_changed", json!({"project": project}));
}

/// Whether an event may change a piece, beside what a round of the items stores.
fn moves(name: &str) -> bool {
    crate::task_doing::moves(name)
        || matches!(
            name,
            "agent.created"
                | "agent.moved"
                | "bot.created"
                | "bot.removed"
                | "bot.updated"
                | "bot_task.changed"
                | "project.changed"
                | "project.removed"
                | "workspace.changed"
                | "workspace.created"
                | "workspace.removed"
                | "workspace.ticket"
        )
}

/// Tells each project whose work changed since it was last read, until the daemon stops.
pub async fn run(daemon: Arc<Daemon>, mut stopping: watch::Receiver<bool>) {
    let Some(mut live) = daemon.live() else {
        return;
    };
    let mut stored = daemon.items.stored.subscribe();
    loop {
        let moved = tokio::select! {
            received = live.recv() => match received {
                Ok(event) => moves(&event.name),
                Err(broadcast::error::RecvError::Lagged(_)) => true,
                Err(broadcast::error::RecvError::Closed) => return,
            },
            // What a round stores may change no event says.
            _ = stored.changed() => true,
            _ = async { let _ = stopping.wait_for(|stopping| *stopping).await; } => return,
        };
        if !moved {
            continue;
        }
        // From now on a client that asks has it read again; the rest of the burst is read with it.
        daemon.work.moved.fetch_add(1, Ordering::SeqCst);
        tokio::time::sleep(BURST).await;
        live = live.resubscribe();
        stored.mark_unchanged();
        daemon.work.moved.fetch_add(1, Ordering::SeqCst);
        let read = daemon.clone();
        if crate::timings::spawn_blocking(move || settle(&read))
            .await
            .is_err()
        {
            return;
        }
    }
}

/// Reads again the projects asked for. One that changed is told once, then read no more until a
/// client asks for it: nothing is read for nobody.
fn settle(daemon: &Daemon) {
    let mut kept = daemon.work.kept.lock().unwrap();
    let moved = daemon.work.moved.load(Ordering::SeqCst);
    kept.retain(|name, kept| {
        if kept.moved == moved {
            return true;
        }
        // One removed is told by `project.removed`.
        let Ok(project) = crate::projects::load_project(daemon, name) else {
            return false;
        };
        let same = work_of(daemon, &project).is_ok_and(|read| read == kept.read);
        kept.moved = moved;
        if !same {
            tell(daemon, name);
        }
        same
    });
}

/// What a session holds of its project's work: the ticket it is on, and the branches whose pull
/// requests are its own. Said by its own machine, so that one of another machine is tied as one
/// of this machine is (`docs/remote.md`, "One list of every machine").
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Held {
    ticket: Option<String>,
    branch: Option<Branch>,
}

/// A branch of a session or of a workspace in some repositories of the project: a pull request
/// that ended before `since` was another work's.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Branch {
    name: String,
    repositories: Vec<String>,
    since: u64,
}

/// What the session `id` of this machine holds, for the ghosts of it.
pub fn held_by(daemon: &Daemon, id: &str) -> Value {
    let held = daemon.read(|store| match store.agent(id)? {
        Some(agent) => held(store, &agent),
        None => Ok(Held::default()),
    });
    json!(held.unwrap_or_default())
}

/// The ticket is the one its workspace is linked to, else the one it took in hand (it changed it
/// or subscribed to it, `subject`), never one it only read. The branch is its workspace's; with a
/// ticket the workspace is not linked to, only the one of the pull request it opened since it took
/// that ticket.
fn held(store: &Store, agent: &Agent) -> flottille_core::Result<Held> {
    let workspace = match &agent.workspace {
        Some(name) => store.workspace(&agent.project, name)?,
        None => None,
    };
    let (in_hand, _) = store.agent_subject(&agent.id)?;
    Ok(holds_of(agent, workspace.as_ref(), &in_hand))
}

/// [`held`], of a session whose workspace and what it has in hand are read.
fn holds_of(agent: &Agent, workspace: Option<&Workspace>, in_hand: &Value) -> Held {
    let linked = workspace.and_then(|own| own.ticket.clone());
    let took = in_hand["ticket"]["key"].as_str().map(str::to_owned);
    let opened = &in_hand["pull"];
    let opened = opened["branch"].as_str().map(|name| Branch {
        name: name.to_owned(),
        repositories: serde_json::from_value(opened["repositories"].clone()).unwrap_or_default(),
        since: agent.created_at,
    });
    let own = workspace
        .filter(|_| linked.is_some() || took.is_none())
        .map(|own| Branch {
            name: own.branch.clone(),
            repositories: own
                .repositories
                .iter()
                .map(|one| one.path.clone())
                .collect(),
            since: own.created_at,
        });
    Held {
        ticket: linked.or(took),
        branch: own.or(opened),
    }
}

/// A ticket of the project's tracker, `None` while no round read it.
struct Ticket {
    key: String,
    item: Option<Item>,
}

impl Ticket {
    fn open(&self) -> bool {
        self.item.as_ref().is_none_or(|item| item.state != "closed")
    }
}

/// A live session of the project, on whatever machine.
struct Working {
    drawing: Drawing,
    held: Held,
    /// It is one of the user's: a piece of its own when nothing ties it to another. A session
    /// another one leads, or a routine's run, is in the piece it is tied to alone.
    own: bool,
    began: u64,
    /// The workspace of this machine it works in.
    workspace: Option<String>,
    asks: Option<Value>,
}

struct Task {
    task: BotTask,
    holds: Holds,
    /// What its bot asks the user, while the task waits for them.
    asks: Option<Value>,
}

/// Something a piece holds, by its place in `Found`.
#[derive(Clone, Copy)]
enum Part {
    Ticket(usize),
    Pull(usize),
    Task(usize),
    Session(usize),
}

/// All that a project's pieces are made of.
struct Found<'a> {
    daemon: &'a Daemon,
    project: &'a Project,
    tickets: Vec<Ticket>,
    by_key: HashMap<String, usize>,
    pulls: Vec<Item>,
    /// The pull requests of each branch, those of a fork left out.
    by_branch: HashMap<String, Vec<usize>>,
    tasks: Vec<Task>,
    sessions: Vec<Working>,
    /// The workspaces of the project on this machine.
    copies: Vec<Workspace>,
    /// Those linked to a ticket, by its place: each one's name and when it was made.
    workspaces: BTreeMap<usize, Vec<(String, u64)>>,
}

fn work_of(daemon: &Daemon, project: &Project) -> Result<Read, Failure> {
    let pieces = pieces_of(daemon, project)?;
    let bots = bots_of(daemon, project, &pieces)?;
    Ok(Read { pieces, bots })
}

/// The bots that work on the project: those of this machine that cover it, and those of any machine
/// one of its pieces is in the hands of, each with how many of these are open. Who has some first.
fn bots_of(daemon: &Daemon, project: &Project, pieces: &[Value]) -> Result<Vec<Value>, Failure> {
    let mut open: BTreeMap<&str, usize> = BTreeMap::new();
    for piece in pieces
        .iter()
        .filter(|one| one["state"] != TaskState::Done.as_str())
    {
        let named = [&piece["tasks"], &piece["sessions"]]
            .into_iter()
            .filter_map(Value::as_array)
            .flatten();
        let hands: BTreeSet<&str> = named.filter_map(|one| one["bot"].as_str()).collect();
        for bot in hands {
            *open.entry(bot).or_default() += 1;
        }
    }
    let mut bots = Vec::new();
    for bot in daemon.read(Store::bots)? {
        let holds = open.remove(bot.id.as_str());
        if holds.is_some() || bot.scope.covers(&project.name) {
            bots.push(json!({"id": bot.id, "name": bot.name, "machine": null,
                "open": holds.unwrap_or(0)}));
        }
    }
    if !open.is_empty() {
        for bot in crate::link::bots_elsewhere(daemon) {
            let holds = bot["id"].as_str().and_then(|id| open.remove(id));
            if let Some(holds) = holds {
                bots.push(json!({"id": bot["id"], "name": bot["name"],
                    "machine": bot["machine"], "open": holds}));
            }
        }
    }
    bots.sort_by_key(|bot| bot["open"] == 0);
    Ok(bots)
}

/// What the session or the bot drawn asks the user: who asks, whose card answers it, and in words its
/// first question, else what the first request held for them does.
fn asked(daemon: &Daemon, drawing: &Drawing) -> Option<Value> {
    if !drawing.does.needs_you {
        return None;
    }
    let id = &drawing.does.id;
    let agent = daemon.read(|store| store.agent(id)).ok().flatten();
    let questions = agent.and_then(|agent| crate::tree::open_questions(daemon, &agent).ok());
    let question =
        questions.and_then(|asked| asked.first()?["question"].as_str().map(str::to_owned));
    let text = question.or_else(|| {
        let held = daemon.read(|store| store.pending_requests(approval::USER));
        let mut held = held.ok()?.into_iter();
        let first = held.find(|request| crate::tree::root_of(daemon, &request.agent) == *id)?;
        first.deed?["says"]["title"].as_str().map(str::to_owned)
    });
    let line = text.as_deref().and_then(|text| text.lines().next());
    let line = line.filter(|line| !line.trim().is_empty());
    Some(json!({"agent": id, "machine": drawing.shown["machine"], "text": line}))
}

fn pieces_of(daemon: &Daemon, project: &Project) -> Result<Vec<Value>, Failure> {
    let since = now_ms().saturating_sub(LATELY_MS);
    let mut found = Found::of(daemon, project, since)?;
    let ties = found.ties()?;
    let mut pieces: Vec<(Place, Value)> = found
        .gathered(&ties)
        .iter()
        .filter_map(|parts| found.piece(parts))
        .collect();
    pieces.sort_by(|(one, _), (other, _)| one.cmp(other));
    Ok(pieces.into_iter().map(|(_, piece)| piece).collect())
}

impl<'a> Found<'a> {
    fn of(daemon: &'a Daemon, project: &'a Project, since: u64) -> Result<Found<'a>, Failure> {
        let filter = Filter {
            open_or_since: Some(crate::session_read::shown_date(since)),
            ..Filter::default()
        };
        let (items, copies) = daemon.read(|store| {
            let items = store.items(&project.name, &filter)?;
            Ok((items, store.workspaces(Some(&project.name))?))
        })?;
        let mut found = Found {
            daemon,
            project,
            tickets: Vec::new(),
            by_key: HashMap::new(),
            pulls: Vec::new(),
            by_branch: HashMap::new(),
            tasks: Vec::new(),
            sessions: Vec::new(),
            copies,
            workspaces: BTreeMap::new(),
        };
        for item in items {
            // Its forge or its tracker has it no more.
            if item.details["removed"] == true {
                continue;
            }
            if item.kind == "ticket" {
                found.add_ticket(item);
            } else {
                if item.details["cross"] != true
                    && let Some(head) = item.details["head"].as_str()
                {
                    let at = found.pulls.len();
                    found.by_branch.entry(head.to_owned()).or_default().push(at);
                }
                found.pulls.push(item);
            }
        }
        let mut drawn = Drawn::default();
        found.sessions = sessions(daemon, project, &found.copies, &mut drawn)?;
        let here: HashSet<&str> = found.sessions.iter().map(Working::id).collect();
        let tasks = daemon.read(|store| store.bot_tasks_open_or_done_since(since))?;
        for task in tasks {
            let holds = crate::bot_tasks::holds(daemon, &task, &mut drawn);
            let ours = holds.project.as_deref() == Some(project.name.as_str())
                || task.sessions.iter().any(|id| here.contains(id.as_str()))
                || holds.tickets.iter().any(|one| found.key_of(one).is_some())
                || holds.pulls.iter().any(|one| found.pull_of(one).is_some());
            if ours {
                let asks = (task.state == TaskState::WaitingForYou)
                    .then(|| crate::bot_tasks::drawing(daemon, &task.bot, &mut drawn))
                    .and_then(|bot| asked(daemon, &bot));
                found.tasks.push(Task { task, holds, asks });
            }
        }
        Ok(found)
    }

    fn add_ticket(&mut self, item: Item) -> usize {
        let key = match item.source.as_str() {
            "jira" => item.key.clone(),
            _ => format!("#{}", item.key),
        };
        self.add(Ticket {
            key,
            item: Some(item),
        })
    }

    fn add(&mut self, ticket: Ticket) -> usize {
        let at = self.tickets.len();
        self.by_key.insert(ticket.key.clone(), at);
        self.tickets.push(ticket);
        at
    }

    /// The place of the ticket `key`: one that ended long ago is read alone. One no round read is
    /// there when a workspace or a session holds it (`held`), and is none when a text names it.
    fn ticket(&mut self, key: &str, held: bool) -> Result<Option<usize>, Failure> {
        if let Some(at) = self.by_key.get(key) {
            return Ok(Some(*at));
        }
        let stored = key.trim_start_matches('#');
        let item = self
            .daemon
            .read(|store| store.item_by_key(&self.project.name, "ticket", None, stored))?;
        Ok(match item {
            Some(item) => Some(self.add_ticket(item)),
            None if held => Some(self.add(Ticket {
                key: key.to_owned(),
                item: None,
            })),
            None => None,
        })
    }

    /// The key of the ticket `one` when it is of the project's tracker: a number is one of the
    /// tracker's repository, said so or known to be.
    fn key_of(&self, one: &Reference) -> Option<String> {
        match (self.project.tracker.as_ref()?, Key::parse(&one.key).ok()?) {
            (ProjectTracker::Github { repository }, key @ Key::Issue(_)) => {
                (self.repository_of(one)? == repository).then(|| key.text())
            }
            (ProjectTracker::Jira { projects, .. }, Key::Jira(key)) => {
                let (of, _) = key.rsplit_once('-')?;
                projects.iter().any(|project| project == of).then_some(key)
            }
            _ => None,
        }
    }

    /// The project's repository `one` is of, by its path.
    fn repository_of(&self, one: &Reference) -> Option<&str> {
        let repositories = &self.project.repositories;
        let of = repositories.iter().find(|repository| {
            repository
                .forge
                .as_ref()
                .is_some_and(|forge| one.is_of(&format!("{}/{}", forge.host(), forge.repository())))
        });
        of.map(|repository| repository.path.as_str())
    }

    fn pull_of(&self, one: &Reference) -> Option<usize> {
        let repository = self.repository_of(one)?;
        let number = one.key.strip_prefix('#')?;
        self.pulls
            .iter()
            .position(|pull| pull.key == number && pull.repository == repository)
    }

    fn pulls_on(&self, branch: &Branch) -> Vec<usize> {
        let on = self.by_branch.get(&branch.name).into_iter().flatten();
        on.copied()
            .filter(|at| {
                let pull = &self.pulls[*at];
                branch.repositories.contains(&pull.repository)
                    && ended_at(pull).is_none_or(|at| at >= branch.since)
            })
            .collect()
    }

    /// The keys of the tickets the pull request names: on GitHub those its description closes, of
    /// its own repository unless it says another; on Jira those its title or its branch names.
    fn named_by(&self, pull: &Item) -> Vec<String> {
        let text = |field: &str| pull.details[field].as_str().unwrap_or_default();
        match &self.project.tracker {
            Some(ProjectTracker::Github { repository }) => closed_by(text("description"))
                .iter()
                .filter_map(|target| {
                    let one = Reference::of(target);
                    match one.repository {
                        None if pull.repository == *repository => {
                            Some(Key::parse(&one.key).ok()?.text())
                        }
                        None => None,
                        Some(_) => self.key_of(&one),
                    }
                })
                .collect(),
            Some(ProjectTracker::Jira { projects, .. }) => projects
                .iter()
                .flat_map(|of| {
                    let titled = named(&pull.title, of);
                    titled.into_iter().chain(named(text("head"), of))
                })
                .collect(),
            None => Vec::new(),
        }
    }

    /// Every link that is sure (`docs/projects.md`, "Its work"), and no other.
    fn ties(&mut self) -> Result<Vec<(Part, Part)>, Failure> {
        let mut ties = Vec::new();
        // The ticket a workspace is linked to, and the pull requests of its branch.
        for workspace in std::mem::take(&mut self.copies) {
            let Some(key) = &workspace.ticket else {
                continue;
            };
            let Some(ticket) = self.ticket(key, true)? else {
                continue;
            };
            let branch = Branch {
                name: workspace.branch,
                repositories: workspace
                    .repositories
                    .into_iter()
                    .map(|repository| repository.path)
                    .collect(),
                since: workspace.created_at,
            };
            for pull in self.pulls_on(&branch) {
                ties.push((Part::Ticket(ticket), Part::Pull(pull)));
            }
            let made = (workspace.name, workspace.created_at);
            self.workspaces.entry(ticket).or_default().push(made);
        }
        // The tickets a pull request names.
        for pull in 0..self.pulls.len() {
            for key in self.named_by(&self.pulls[pull]) {
                if let Some(ticket) = self.ticket(&key, false)? {
                    ties.push((Part::Ticket(ticket), Part::Pull(pull)));
                }
            }
        }
        // What a bot's task holds, by its bot's own word.
        let mut tasks_of: HashMap<String, Vec<usize>> = HashMap::new();
        for at in 0..self.tasks.len() {
            let Task { task, holds, .. } = &self.tasks[at];
            if task.state.is_open() {
                for session in &task.sessions {
                    tasks_of.entry(session.clone()).or_default().push(at);
                }
            }
            let pulls = holds.pulls.iter().filter_map(|one| self.pull_of(one));
            ties.extend(pulls.map(|pull| (Part::Task(at), Part::Pull(pull))));
            let keys = holds.tickets.iter().filter_map(|one| self.key_of(one));
            for key in keys.collect::<Vec<_>>() {
                if let Some(ticket) = self.ticket(&key, true)? {
                    ties.push((Part::Task(at), Part::Ticket(ticket)));
                }
            }
        }
        // What a session holds, and the task it serves: which one is not sure when it serves two.
        for at in 0..self.sessions.len() {
            let held = self.sessions[at].held.clone();
            if let Some(key) = &held.ticket
                && let Some(ticket) = self.ticket(key, true)?
            {
                ties.push((Part::Session(at), Part::Ticket(ticket)));
            }
            if let Some(branch) = &held.branch {
                let pulls = self.pulls_on(branch).into_iter();
                ties.extend(pulls.map(|pull| (Part::Session(at), Part::Pull(pull))));
            }
            if let Some([task]) = tasks_of.get(self.sessions[at].id()).map(Vec::as_slice) {
                ties.push((Part::Session(at), Part::Task(*task)));
            }
        }
        Ok(ties)
    }

    /// The parts that `ties` joins, those of a piece together.
    fn gathered(&self, ties: &[(Part, Part)]) -> Vec<Vec<Part>> {
        let parts: Vec<Part> = (0..self.tickets.len())
            .map(Part::Ticket)
            .chain((0..self.pulls.len()).map(Part::Pull))
            .chain((0..self.tasks.len()).map(Part::Task))
            .chain((0..self.sessions.len()).map(Part::Session))
            .collect();
        let pulls = self.tickets.len();
        let tasks = pulls + self.pulls.len();
        let sessions = tasks + self.tasks.len();
        let place = |part: Part| match part {
            Part::Ticket(at) => at,
            Part::Pull(at) => pulls + at,
            Part::Task(at) => tasks + at,
            Part::Session(at) => sessions + at,
        };
        fn head(up: &mut [usize], mut at: usize) -> usize {
            while up[at] != at {
                up[at] = up[up[at]];
                at = up[at];
            }
            at
        }
        let mut up: Vec<usize> = (0..parts.len()).collect();
        for (one, other) in ties {
            let (one, other) = (head(&mut up, place(*one)), head(&mut up, place(*other)));
            up[one.max(other)] = one.min(other);
        }
        let mut gathered: BTreeMap<usize, Vec<Part>> = BTreeMap::new();
        for (at, part) in parts.into_iter().enumerate() {
            gathered.entry(head(&mut up, at)).or_default().push(part);
        }
        gathered.into_values().collect()
    }

    /// The piece `parts` make, with its place among the others; `None` for what is no work of the
    /// project's: a pull request closed unmerged, a session that is another's.
    fn piece(&self, parts: &[Part]) -> Option<(Place, Value)> {
        let (mut tickets, mut pulls, mut tasks, mut sessions) =
            (Vec::new(), Vec::new(), Vec::new(), Vec::new());
        let mut workspaces: Vec<&(String, u64)> = Vec::new();
        for part in parts {
            match part {
                Part::Ticket(at) => {
                    tickets.push(&self.tickets[*at]);
                    workspaces.extend(self.workspaces.get(at).into_iter().flatten());
                }
                Part::Pull(at) => pulls.push(&self.pulls[*at]),
                Part::Task(at) => tasks.push(&self.tasks[*at].task),
                Part::Session(at) => sessions.push(&self.sessions[*at]),
            }
        }
        // A session's own card first: its bot's may be for another of its tasks.
        let of_session = parts.iter().find_map(|part| match part {
            Part::Session(at) => self.sessions[*at].asks.as_ref(),
            _ => None,
        });
        let asks = of_session.or_else(|| {
            parts.iter().find_map(|part| match part {
                Part::Task(at) => self.tasks[*at].asks.as_ref(),
                _ => None,
            })
        });
        if parts.len() == 1 && sessions.iter().any(|session| !session.own) {
            return None;
        }
        // By their number, the oldest first: the piece keeps its name as others join.
        tickets.sort_by_key(|ticket| number(&ticket.key));
        pulls.sort_by_key(|pull| (number(&pull.key), pull.repository.clone()));

        let open_tasks: Vec<&BotTask> = tasks
            .iter()
            .copied()
            .filter(|task| task.state.is_open())
            .collect();
        let mut waits: Vec<Waits> = open_tasks
            .iter()
            .flat_map(|task| crate::bot_tasks::watch_waits(self.daemon, task))
            .collect();
        waits.extend(pulls.iter().map(|pull| Waits {
            checks: crate::task_doing::running_of(pull),
            blocked: None,
        }));
        let does: Vec<Session> = sessions
            .iter()
            .map(|one| one.drawing.does.clone())
            .collect();
        let doing = crate::task_doing::sure(
            open_tasks
                .iter()
                .any(|task| task.state == TaskState::WaitingForYou),
            open_tasks.iter().find_map(|task| task.waits_for.as_ref()),
            &does,
            &waits,
        );
        let open_ticket = tickets.iter().any(|ticket| ticket.open());
        let open_pull = pulls.iter().any(|pull| ended_at(pull).is_none());
        let merged = pulls.iter().any(|pull| pull.state == "merged");
        let ended = !open_ticket
            && !open_pull
            && open_tasks.is_empty()
            && (merged || !tickets.is_empty() || !tasks.is_empty());
        let begun = !doing.is_null()
            || open_pull
            || merged
            || !sessions.is_empty()
            || !workspaces.is_empty()
            || tasks.iter().any(|task| task.state != TaskState::ToDo)
            || tickets.iter().any(|ticket| {
                let item = ticket.item.as_ref();
                item.is_some_and(|item| item.details["category"] == "indeterminate")
            });
        let state = match () {
            _ if doing["code"] == "you" => TaskState::WaitingForYou,
            _ if ended && !does.iter().any(|one| one.works) => TaskState::Done,
            _ if begun => TaskState::InProgress,
            _ if open_ticket || !open_tasks.is_empty() => TaskState::ToDo,
            _ => return None,
        };
        // The last of what ended it.
        let done_at = tickets
            .iter()
            .filter_map(|ticket| changed_at(ticket.item.as_ref()?))
            .chain(pulls.iter().filter_map(|pull| ended_at(pull)))
            .chain(tasks.iter().map(|task| task.updated_at))
            .max()
            .unwrap_or(0);
        let says = words::task_state_said(state.as_str());
        let doing = match state {
            TaskState::Done => json!({"code": state.as_str(), "at": done_at, "says": says}),
            _ if doing.is_null() => json!({"code": state.as_str(), "says": says}),
            _ => doing,
        };

        let task = open_tasks.first().or(tasks.first());
        let title = match (task, tickets.first(), pulls.first(), sessions.first()) {
            (Some(task), ..) => {
                let keys: Vec<Ref> = tickets
                    .iter()
                    .map(|ticket| Ref {
                        ticket: true,
                        said: ticket.key.clone(),
                        key: ticket.key.clone(),
                        url: None,
                    })
                    .collect();
                short_title(&task.title, &keys)
            }
            // The key of one no round read yet is all that is known of it.
            (_, Some(ticket), ..) => ticket
                .item
                .as_ref()
                .map_or(ticket.key.as_str(), |item| item.title.as_str()),
            (_, _, Some(pull), _) => pull.title.as_str(),
            (.., Some(session)) => session.title(),
            _ => return None,
        };
        let id = match (tickets.first(), pulls.first(), task, sessions.first()) {
            (Some(ticket), ..) => format!("ticket {}", ticket.key),
            (_, Some(pull), ..) => format!("pull {} #{}", pull.repository, pull.key),
            (_, _, Some(task), _) => format!("task {}", task.id),
            (.., Some(session)) => format!("session {}", session.id()),
            _ => return None,
        };
        let began = sessions
            .iter()
            .map(|session| session.began)
            .chain(workspaces.iter().map(|(_, made)| *made))
            .chain(tasks.iter().map(|task| task.created_at))
            .min();
        let mine = tickets.iter().filter_map(|one| one.item.as_ref());
        let place = Place {
            rank: STATES.iter().position(|one| *one == state)?,
            done: Reverse(if state == TaskState::Done { done_at } else { 0 }),
            began: Reverse(began),
            others: !mine.chain(pulls.iter().copied()).any(|item| item.mine),
            number: Reverse(match (tickets.last(), pulls.last()) {
                (Some(ticket), _) => number(&ticket.key),
                (None, Some(pull)) => number(&pull.key),
                (None, None) => 0,
            }),
            id: id.clone(),
        };
        let said = json!({
            "id": id,
            "title": title,
            "state": state.as_str(),
            "doing": doing,
            "asks": asks,
            "tickets": tickets.iter().map(|one| ticket_json(one)).collect::<Vec<_>>(),
            "pulls": pulls.iter().map(|one| pull_json(one)).collect::<Vec<_>>(),
            "sessions": sessions.iter().map(|one| one.to_json()).collect::<Vec<_>>(),
            "tasks": tasks.iter().map(|task| json!({"id": task.id, "bot": task.bot,
                "title": task.title, "state": task.state.as_str()})).collect::<Vec<_>>(),
            "workspaces": workspaces.iter().map(|(name, _)| name).collect::<Vec<_>>(),
        });
        Some((place, said))
    }
}

/// Where a piece is among the others: by its state; what is done, the last first; what Flottille
/// works on before the rest, the last begun first; then the user's own, and the newest. Nothing
/// here moves while the piece stays as it is.
#[derive(PartialEq, Eq, PartialOrd, Ord)]
struct Place {
    rank: usize,
    done: Reverse<u64>,
    began: Reverse<Option<u64>>,
    others: bool,
    number: Reverse<u64>,
    id: String,
}

impl Working {
    fn id(&self) -> &str {
        &self.drawing.does.id
    }

    /// The title every client shows it with.
    fn title(&self) -> &str {
        self.drawing.line["shown_title"]
            .as_str()
            .filter(|title| !title.is_empty())
            .or(self.drawing.shown["title"].as_str())
            .unwrap_or(self.id())
    }

    fn to_json(&self) -> Value {
        let shown = &self.drawing.shown;
        json!({"id": self.id(), "title": self.title(), "state": shown["state"],
            "needs_you": shown["needs_you"], "machine": shown["machine"],
            "bot": self.drawing.line["bot"], "workspace": self.workspace})
    }
}

/// The live sessions of the project, those of this machine and of the others.
fn sessions(
    daemon: &Daemon,
    project: &Project,
    copies: &[Workspace],
    drawn: &mut Drawn,
) -> Result<Vec<Working>, Failure> {
    let mut agents = daemon.read(Store::live_agents)?;
    agents.retain(|agent| {
        agent.project == project.name
            && agent.parent_here().is_none()
            && !crate::across::remote_child(daemon, agent)
    });
    crate::bot_tasks::draw_here(daemon, &agents, drawn);
    // Read once for them all: each on its own, they are most of what this costs.
    let copies: HashMap<&str, &Workspace> =
        (copies.iter().map(|copy| (copy.name.as_str(), copy))).collect();
    let ids: Vec<String> = agents.iter().map(|agent| agent.id.clone()).collect();
    let subjects = daemon.read(|store| store.agent_subjects(&ids))?;
    let mut found = Vec::new();
    for agent in &agents {
        let own = (agent.workspace.as_deref()).and_then(|name| copies.get(name).copied());
        let in_hand = subjects
            .get(&agent.id)
            .map_or(&Value::Null, |(held, _)| held);
        let drawing = crate::bot_tasks::drawing(daemon, &agent.id, drawn);
        found.push(Working {
            asks: asked(daemon, &drawing),
            workspace: agent.workspace.clone(),
            drawing,
            held: holds_of(agent, own, in_hand),
            own: agent.routine.is_none() && crate::tree::users_session(daemon, agent),
            began: agent.created_at,
        });
    }
    for away in crate::across::sessions_of_project(daemon, &project.name) {
        let id = &away.session.id;
        let drawing = crate::bot_tasks::drawing(daemon, id, drawn);
        let holds = daemon.read(|store| store.ghost_holds(&away.machine, id))?;
        found.push(Working {
            own: away.users && drawing.line["routine"].is_null(),
            asks: asked(daemon, &drawing),
            workspace: None,
            drawing,
            // A machine of before says nothing of it: nothing ties its session.
            held: holds
                .and_then(|holds| serde_json::from_value(holds).ok())
                .unwrap_or_default(),
            began: away.session.created_at,
        });
    }
    Ok(found)
}

/// The number of a ticket or a pull request, whatever stands before it.
fn number(key: &str) -> u64 {
    let digits = key.rsplit(['-', '#']).next().unwrap_or(key);
    digits.parse().unwrap_or(0)
}

/// When its forge or its tracker says it last changed.
fn changed_at(item: &Item) -> Option<u64> {
    crate::items::time_ms(item.updated_at.as_deref()?)
}

/// When a pull request was merged or closed, its last change when its forge gives no date; `None`
/// while it is open.
fn ended_at(pull: &Item) -> Option<u64> {
    if matches!(pull.state.as_str(), "open" | "draft") {
        return None;
    }
    let at = crate::forge::merged_at(pull).or_else(|| changed_at(pull));
    Some(at.unwrap_or(0))
}

fn ticket_json(ticket: &Ticket) -> Value {
    let item = ticket.item.as_ref();
    json!({
        "key": ticket.key,
        "title": item.map(|item| &item.title),
        "state": item.map(|item| &item.state),
        "status": item.map(|item| &item.details["status"]),
        "url": item.and_then(|item| item.url.as_ref()),
        "mine": item.is_some_and(|item| item.mine),
    })
}

fn pull_json(pull: &Item) -> Value {
    let count = |is: fn(&str) -> bool| pull.checks.iter().filter(|one| is(&one.state)).count();
    json!({
        "repository": pull.repository,
        "key": format!("#{}", pull.key),
        "title": pull.title,
        "state": pull.state,
        "url": pull.url,
        "author": pull.author,
        "mine": pull.mine,
        "checks": (!pull.checks.is_empty()).then(|| json!({
            "ended": count(|state| state != "pending"),
            "of": pull.checks.len(),
            "failing": count(|state| state == "failing"),
        })),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    use flottille_core::agent::AgentState;
    use flottille_core::item::Check;
    use flottille_core::protocol::Event;
    use flottille_core::workspace::{Base, Worktree};

    /// What a workspace or a session of these tests was made at.
    const MADE: u64 = 1_792_843_730_808;

    /// A daemon with the bot `b1` and the project `app` of the repositories `api` and `web`, its
    /// tracker `tracker`.
    fn fixture(dir: &std::path::Path, tracker: &str) -> (Arc<Daemon>, Project) {
        let projects = dir.join("config/projects");
        std::fs::create_dir_all(&projects).unwrap();
        let repository = |name: &str| {
            format!(
                "[[repositories]]\npath = \"{name}\"\n\
                 forge = {{ kind = \"github\", repository = \"acme/{name}\" }}\n"
            )
        };
        let (api, web) = (repository("api"), repository("web"));
        let text = format!("folder = \"/work/app\"\n{api}{web}[tracker]\n{tracker}\n");
        std::fs::write(projects.join("app.toml"), text).unwrap();
        let (daemon, _) = crate::agents::tests::a_bot_with_its_notebook(dir, "");
        let project = crate::projects::load_project(&daemon, "app")
            .unwrap_or_else(|failure| panic!("{}", failure.message));
        (daemon, project)
    }

    const GITHUB: &str = "kind = \"github\"\nrepository = \"api\"";
    const JIRA: &str = "kind = \"jira\"\nsite = \"acme.example.net\"\nprojects = [\"ABC\"]";

    fn wrote(daemon: &Daemon, write: impl FnOnce(&mut Store) -> flottille_core::Result<()>) {
        daemon
            .write(|store| {
                write(store)?;
                Ok(((), None::<Event>))
            })
            .unwrap();
    }

    fn item(kind: &str, repository: &str, key: &str, title: &str, details: Value) -> Item {
        Item {
            project: "app".into(),
            kind: kind.into(),
            source: "github".into(),
            repository: repository.into(),
            key: key.into(),
            title: title.into(),
            state: "open".into(),
            author: None,
            assignees: Vec::new(),
            labels: Vec::new(),
            url: None,
            updated_at: Some(crate::session_read::shown_date(now_ms())),
            seen_at: 0,
            mine: false,
            details,
            checks: Vec::new(),
        }
    }

    fn ticket(key: &str) -> Item {
        item("ticket", "api", key, &format!("Ticket {key}"), json!({}))
    }

    fn pull(repository: &str, key: &str, head: &str) -> Item {
        let title = format!("Pull {key}");
        item("pull", repository, key, &title, json!({"head": head}))
    }

    fn has(daemon: &Daemon, items: &[Item]) {
        wrote(daemon, |store| store.put_items(items, Vec::new()).map(drop));
    }

    fn workspace(daemon: &Daemon, name: &str, ticket: Option<&str>) {
        let worktree = Worktree {
            path: "api".into(),
            base: Base {
                branch: "main".into(),
                remote: "origin".into(),
                reference: "refs/remotes/origin/main".into(),
                commit: "0123abcd".into(),
                fetched_now: true,
                fetched_at: None,
                note: None,
                fetch: None,
            },
            resumed: false,
            resumed_branch: None,
            laid: None,
            brought: None,
        };
        let made = Workspace {
            id: 0,
            project: "app".into(),
            name: name.into(),
            branch: format!("app/{name}"),
            folder: format!("/data/{name}").into(),
            project_folder: "/work/app".into(),
            created_at: MADE,
            variables: Default::default(),
            repositories: vec![worktree],
            steps: Vec::new(),
            teardown: Vec::new(),
            ticket: ticket.map(str::to_owned),
            waits_for_disk: false,
        };
        wrote(daemon, |store| {
            let made = store.create_workspace(&made, ("workspace.created", json!({})));
            made.map(drop)
        });
    }

    fn session(daemon: &Daemon, id: &str, workspace: Option<&str>, held: Value) {
        let agent = Agent {
            state: AgentState::Idle,
            workspace: workspace.map(str::to_owned),
            title: Some(format!("Session {id}")),
            created_at: MADE,
            ..crate::daemon::tests::an_agent(id)
        };
        wrote(daemon, |store| {
            store.create_agent(&agent, ("agent.created", json!({})))?;
            store.set_agent_held(id, &held)
        });
    }

    fn task(daemon: &Daemon, title: &str, sessions: &[&str]) {
        wrote(daemon, |store| {
            let mut task = store.add_bot_task("b1", title, TaskState::InProgress)?;
            task.sessions = sessions.iter().map(|id| (*id).to_owned()).collect();
            store.put_bot_task(&task)
        });
    }

    fn pieces(daemon: &Daemon, project: &Project) -> Vec<Value> {
        pieces_of(daemon, project).unwrap_or_else(|failure| panic!("{}", failure.message))
    }

    fn whole(daemon: &Daemon, project: &Project) -> Read {
        work_of(daemon, project).unwrap_or_else(|failure| panic!("{}", failure.message))
    }

    /// Each piece by what it holds: `#5 api#12 s1`, sorted.
    fn held_together(daemon: &Daemon, project: &Project) -> Vec<String> {
        let of = |piece: &Value| {
            let list = |name: &str| piece[name].as_array().unwrap().clone();
            let text = |value: &Value| value.as_str().unwrap_or_default().to_owned();
            let tickets = list("tickets")
                .iter()
                .map(|one| text(&one["key"]))
                .collect();
            let pulls = list("pulls")
                .iter()
                .map(|one| text(&one["repository"]) + &text(&one["key"]))
                .collect();
            let sessions = list("sessions")
                .iter()
                .map(|one| text(&one["id"]))
                .collect();
            let tasks = list("tasks")
                .iter()
                .map(|one| text(&one["title"]))
                .collect();
            let all: [Vec<String>; 4] = [tickets, pulls, sessions, tasks];
            all.concat().join(" ")
        };
        let mut all: Vec<String> = pieces(daemon, project).iter().map(of).collect();
        all.sort();
        all
    }

    #[tokio::test]
    async fn a_pull_request_of_a_workspace_s_branch_is_its_ticket_s_unless_another_work_made_it() {
        let dir = tempfile::tempdir().unwrap();
        let (daemon, project) = fixture(dir.path(), GITHUB);
        workspace(&daemon, "login", Some("#5"));
        let mut fork = pull("api", "13", "app/login");
        fork.details["cross"] = true.into();
        // Merged before the workspace of the same branch was made, and told again since.
        let mut before = pull("api", "14", "app/login");
        before.state = "merged".into();
        before.details["merged_at"] = json!(crate::session_read::shown_date(MADE - 1000));
        let mut its = pull("api", "15", "app/login");
        its.state = "merged".into();
        its.details["merged_at"] = json!(crate::session_read::shown_date(now_ms()));
        has(
            &daemon,
            &[
                ticket("5"),
                pull("api", "12", "app/login"),
                fork,
                before,
                its,
                // The workspace does not take this repository.
                pull("web", "16", "app/login"),
            ],
        );

        // What was merged before is done, long ago or not as its own date says.
        let held = held_together(&daemon, &project);

        assert_eq!(held, ["#5 api#12 api#15", "api#13", "api#14", "web#16"]);
        let answer = answer("app", whole(&daemon, &project), now_ms());
        assert_eq!(answer["pieces"].as_array().unwrap().len(), 3, "{answer}");
        assert_eq!(answer["counts"]["done"], 0, "{answer}");
    }

    #[tokio::test]
    async fn a_pull_request_names_a_jira_ticket_by_its_title_or_its_branch() {
        let dir = tempfile::tempdir().unwrap();
        let (daemon, project) = fixture(dir.path(), JIRA);
        let jira = |key: &str| Item {
            source: "jira".into(),
            repository: String::new(),
            ..ticket(key)
        };
        let mut titled = pull("api", "12", "export");
        titled.title = "ABC-1 Export the week".into();
        let mut mentions = pull("api", "14", "later");
        mentions.details["description"] = "After ABC-2.".into();
        // One no round read is not known to be a ticket.
        let mut unknown = pull("api", "15", "abc-9-draft");
        unknown.title = "ABC-9".into();
        has(
            &daemon,
            &[
                jira("ABC-1"),
                jira("ABC-2"),
                jira("ABC-12"),
                titled,
                pull("web", "13", "feat/abc-12-export"),
                mentions,
                unknown,
            ],
        );

        let held = held_together(&daemon, &project);

        assert_eq!(
            held,
            ["ABC-1 api#12", "ABC-12 web#13", "ABC-2", "api#14", "api#15"]
        );
    }

    #[tokio::test]
    async fn a_session_is_on_the_ticket_it_took_and_the_pull_request_it_opened_for_it() {
        let dir = tempfile::tempdir().unwrap();
        let (daemon, project) = fixture(dir.path(), GITHUB);
        for name in ["one", "two", "three", "four"] {
            let linked = (name == "four").then_some("#8");
            workspace(&daemon, name, linked);
        }
        let took = |key: &str| json!({"key": key, "from": "a ticket it changed"});
        let opened = json!({"branch": "app/one", "repositories": ["api"]});
        session(
            &daemon,
            "s1",
            Some("one"),
            json!({"ticket": took("#5"), "pull": opened}),
        );
        // It changed a ticket in a workspace whose pull request it did not open since.
        session(&daemon, "s2", Some("two"), json!({"ticket": took("#6")}));
        // It only read one: its branch alone says what it is on.
        session(&daemon, "s3", Some("three"), json!({"read": {"key": "#7"}}));
        // The ticket its workspace is linked to stays its own, whatever it wrote elsewhere.
        session(&daemon, "s4", Some("four"), json!({"ticket": took("#7")}));
        has(
            &daemon,
            &[
                ticket("5"),
                ticket("6"),
                ticket("7"),
                ticket("8"),
                pull("api", "11", "app/one"),
                pull("api", "12", "app/two"),
                pull("api", "13", "app/three"),
            ],
        );

        let held = held_together(&daemon, &project);

        assert_eq!(
            held,
            [
                "#5 api#11 s1",
                "#6 s2",
                "#7",
                "#8 s4",
                "api#12",
                "api#13 s3"
            ]
        );
    }

    #[tokio::test]
    async fn a_session_is_in_the_piece_of_its_task_unless_it_serves_two() {
        let dir = tempfile::tempdir().unwrap();
        let (daemon, project) = fixture(dir.path(), GITHUB);
        for id in ["s1", "s2"] {
            session(&daemon, id, None, json!({}));
        }
        task(&daemon, "Export", &["s1", "s2"]);
        task(&daemon, "Import", &["s2"]);

        let held = held_together(&daemon, &project);

        assert_eq!(held, ["Import", "s1 Export", "s2"]);
    }

    #[tokio::test]
    async fn nothing_is_read_again_when_nothing_changed_and_a_change_is_told_once() {
        let dir = tempfile::tempdir().unwrap();
        let (daemon, project) = fixture(dir.path(), GITHUB);
        has(&daemon, &[ticket("5")]);
        let ask = || {
            let mut kept = daemon.work.kept.lock().unwrap();
            let read = read(&daemon, &project, &mut kept);
            read.unwrap_or_else(|failure| panic!("{}", failure.message))
                .pieces
                .len()
        };
        let told = || {
            let events = daemon.read(|store| store.events_named(&["project.work_changed"], 0));
            events.unwrap().len()
        };
        let moved = || {
            daemon.work.moved.fetch_add(1, Ordering::SeqCst);
            settle(&daemon);
        };
        assert_eq!(ask(), 1);
        // Written behind its back: what was read is what it says, until something says it moved.
        has(&daemon, &[ticket("6")]);
        assert_eq!(ask(), 1);
        assert_eq!(told(), 0);

        moved();
        assert_eq!(told(), 1);
        // Nobody read it since: nothing more is said.
        has(&daemon, &[ticket("7")]);
        moved();
        assert_eq!(told(), 1);
        assert_eq!(ask(), 3);
        // What moves and changes no piece of it is not said.
        moved();
        assert_eq!(told(), 1);
    }

    /// 500 tickets, 200 sessions, 100 pull requests: read in the time of the lists it is made of
    /// (`items.list`, `agent.list`), and not read again while nothing changed.
    #[tokio::test]
    async fn a_project_of_500_tickets_answers_within_its_budget() {
        let dir = tempfile::tempdir().unwrap();
        let (daemon, project) = fixture(dir.path(), GITHUB);
        let text = "What it is, in a few words. ".repeat(40);
        let mut items: Vec<Item> = (1..=500)
            .map(|n| {
                let mut one = ticket(&n.to_string());
                one.details["description"] = json!(text);
                one
            })
            .collect();
        items.extend((1..=100).map(|n| {
            let mut one = pull("api", &(1000 + n).to_string(), &format!("app/w{n}"));
            one.details["description"] = json!(format!("{text}\n\nCloses #{}", n + 100));
            one.checks = (0..6)
                .map(|at| Check {
                    name: format!("check {at}"),
                    state: "passing".into(),
                    started_at: None,
                    ended_at: None,
                    link: None,
                    outcome: None,
                })
                .collect();
            one
        }));
        has(&daemon, &items);
        for n in 1..=100 {
            workspace(&daemon, &format!("w{n}"), Some(&format!("#{n}")));
        }
        for n in 1..=200 {
            let own = format!("w{}", (n - 1) / 2 + 1);
            session(&daemon, &format!("s{n}"), Some(&own), json!({}));
        }
        let lists = || {
            let read = daemon.read(|store| store.items("app", &Filter::default()));
            assert_eq!(read.unwrap().len(), 600);
            let agents = daemon.read(Store::live_agents).unwrap();
            crate::bot_tasks::draw_here(&daemon, &agents, &mut Drawn::default());
        };
        let whole = || {
            // Each of the 100 pull requests ties the ticket of its branch to the one it closes.
            assert_eq!(pieces(&daemon, &project).len(), 400);
        };
        let again = || {
            let mut kept = daemon.work.kept.lock().unwrap();
            assert!(read(&daemon, &project, &mut kept).is_ok());
        };
        // The best of each, in turns: one is a budget for the other, and what else the machine does
        // slows them both, where each timed on its own met a machine of its own.
        let mut best = [Duration::MAX; 3];
        for _ in 0..10 {
            for (best, act) in best.iter_mut().zip([&lists as &dyn Fn(), &whole, &again]) {
                let began = Instant::now();
                act();
                *best = began.elapsed().min(*best);
            }
        }
        let [lists, whole, again] = best;

        eprintln!("the lists {lists:?}, the work {whole:?}, again {again:?}");
        assert!(whole < lists * 3, "{whole:?}, the lists {lists:?}");
        assert!(again < whole / 4, "{again:?}, read whole {whole:?}");
    }
}
