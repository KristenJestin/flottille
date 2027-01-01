//! The open session page's own way to the daemon, on its own thread and connection: it subscribes
//! to the events first, reads the session's tree, the requests of the tree that reached the user,
//! the last pages of the shown agent's stored conversation and the place's facts, then follows
//! the events: each event of the shown agent goes to the page as it comes, and what changes the
//! tree, the requests or the place is read again once the events pause (or a short while after
//! the first, when they do not). A broken connection resumes the events after the last one seen:
//! the conversation is read once per link. Nothing here waits on the UI, and the UI never waits
//! on it.
//!
//! Each link has a token: the page applies only what its current link sends, so that what a
//! closed page's link sent late is dropped.

use flottille_system::socket::UnixStream;
use std::collections::HashSet;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use flottille_protocol::Event;
use flottille_protocol::usage_limits::{Near, Room, Wait};
use serde_json::{Value, json};

use crate::actions::{Changes, RepositoryStatus};
use crate::browsers::BrowserCard;
use crate::conversation::{Conversation, VaultAsk, one_line};
use crate::exceptions::ExceptionRow;
use crate::leaves::LeaveRow;
use crate::link::{Conn, Connect, Update, Updates, quiet_wait};
use crate::model::OpenQuestion;
use crate::runs::{CommandOutput, CommandRow};
use crate::subscriptions::SubscriptionRow;

/// How the tool of a connection is named: `conn_` and the connection's name.
const CONNECTION: &str = "conn_";

/// One agent of the session's tree, as `agent.tree` gives it.
#[derive(Clone, Debug, PartialEq)]
pub struct TreeAgent {
    pub id: String,
    pub parent: Option<String>,
    pub depth: u64,
    pub role: String,
    pub title: Option<String>,
    pub state: String,
    pub state_reason: Option<String>,
    pub provider: String,
    /// The account it runs on, by its name; `None` from a daemon of before.
    pub account: Option<String>,
    pub model: Option<String>,
    /// The effort it runs at, when it took or was asked one.
    pub effort: Option<String>,
    /// Its model and effort by name, as the daemon names them (`model::runs_on`).
    pub runs_on: String,
    /// The model and the effort the user changed to, set before its next prompt.
    pub pending: Pending,
    pub doing: String,
    /// `parent`, `user` or nothing.
    pub waiting_on: Option<String>,
    pub needs_user: bool,
    /// The questions it asked the user that wait for the answer, the oldest first.
    pub questions: Vec<OpenQuestion>,
    /// The asks the user answered from their card whose answers the agent has not taken yet, each
    /// with the delivery that holds them.
    pub answering: Vec<(u64, String)>,
    /// An ended root the daemon can start again on its own session (`agent.resume`).
    pub resumable: bool,
    /// An agent that ended whose process is still stopping: it cannot be resumed yet.
    pub stopping: bool,
    /// Whether its agent takes images in a prompt; `None` until its process first started.
    pub images: Option<bool>,
    /// `ask` or `auto`: how the gate answers the calls to judge of the agent.
    pub gate_mode: Option<String>,
    /// The user keeps the session open: it is never closed for inactivity (`agent.pin`).
    pub pinned: bool,
    /// How much of its context it used at its last report, in percent.
    pub context: Option<u64>,
    /// The tokens its context holds at that report: known before the window's size is.
    pub context_tokens: Option<u64>,
    /// What the user wrote to it while it worked, not sent to it yet, the oldest first.
    pub queued: Vec<Queued>,
    /// Its running session runs an older list of tools than its role has: a restart gives the
    /// new one.
    pub tools_outdated: bool,
    /// A reload of its tools waits for its next process (`agent.reload_tools`).
    pub tools_reload: bool,
    /// Flottille compacts its conversation: the compactor works, or it writes its handoff.
    pub compacting: bool,
    /// A bot tidies its memory, and whether a message written now waits for it.
    pub tidying: Option<bool>,
    /// The root waits for its quota's reset (`docs/design.md` §5.9).
    pub quota: Option<Wait>,
    /// Where it may run, the one it is on first: empty while there is no choice.
    pub places: Vec<Room>,
    /// The usage limit of its account it comes near.
    pub limit_near: Option<Near>,
    /// What the parts of Flottille the user can turn off say of it, each under its name.
    pub extensions: Value,
    /// The agent that leads it, for a session an agent leads.
    pub led_by: Option<String>,
    /// A session an agent of the tree leads: its launcher's child in this tree, a lasting launch.
    pub lasting: bool,
    /// The short text of the question it asked its launcher, while it waits on it.
    pub asks: Option<String>,
    /// Those questions, with their answers to choose: the user may answer them too.
    pub launcher_questions: Vec<OpenQuestion>,
    /// The most urgent mark of what is under it, its own included (`attention`).
    pub attention: Option<crate::state::AgentState>,
    /// The ticket of its place, for a lasting launch's row: its key.
    pub workspace: Option<String>,
    /// Its project.
    pub project: String,
}

/// A change of model and effort waiting for the end of the turn.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Pending {
    pub model: Option<String>,
    pub effort: Option<String>,
}

impl Pending {
    pub fn is_empty(&self) -> bool {
        self.model.is_none() && self.effort.is_none()
    }
}

/// A message the user wrote to the root while it worked: the root reads it between its turns.
#[derive(Clone, Debug, PartialEq)]
pub struct Queued {
    pub delivery: String,
    /// What the user typed.
    pub text: String,
    /// The commands it used, in the order of their first use; empty for a plain message.
    pub commands: Vec<String>,
    /// How many pictures go with it.
    pub images: usize,
    /// Their names, which `agent.image` reads back.
    pub pictures: Vec<String>,
    /// The passages it quotes, each with its answer (#1933).
    pub quotes: Vec<flottille_protocol::Quote>,
    pub at: u64,
}

impl TreeAgent {
    fn of(entry: &Value) -> TreeAgent {
        let agent = &entry["agent"];
        let text = |value: &Value| value.as_str().map(str::to_owned);
        TreeAgent {
            id: text(&agent["id"]).unwrap_or_default(),
            parent: text(&agent["parent"]),
            depth: agent["depth"].as_u64().unwrap_or(0),
            role: text(&agent["role"]).unwrap_or_default(),
            title: text(&agent["title"]),
            state: text(&agent["state"]).unwrap_or_default(),
            state_reason: text(&agent["state_reason"]),
            provider: text(&agent["provider"]).unwrap_or_default(),
            account: text(&agent["account"]),
            model: text(&agent["model"]),
            effort: text(&agent["effort"]),
            runs_on: crate::model::runs_on(&agent["runs_on"]),
            pending: Pending {
                model: text(&agent["pending"]["model"]),
                effort: text(&agent["pending"]["effort"]),
            },
            doing: text(&entry["doing"]).unwrap_or_default(),
            waiting_on: text(&entry["waiting_on"]),
            needs_user: entry["needs_user"] == true,
            questions: OpenQuestion::of_entry(entry),
            answering: entry["answering"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|given| Some((given["question"].as_u64()?, text(&given["delivery"])?)))
                .collect(),
            resumable: agent["resumable"] == true,
            stopping: agent["stopping"] == true,
            images: agent["images"].as_bool(),
            gate_mode: text(&agent["gate_mode"]),
            pinned: agent["pinned"] == true,
            context: entry["context"].as_u64(),
            context_tokens: entry["context_tokens"].as_u64(),
            queued: entry["queued"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|queued| Queued {
                    delivery: text(&queued["delivery"]).unwrap_or_default(),
                    text: text(&queued["text"]).unwrap_or_default(),
                    commands: queued["commands"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .filter_map(|name| name.as_str().map(str::to_owned))
                        .collect(),
                    images: queued["images"].as_u64().unwrap_or(0) as usize,
                    pictures: queued["pictures"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .filter_map(|name| name.as_str().map(str::to_owned))
                        .collect(),
                    quotes: serde_json::from_value(queued["quotes"].clone()).unwrap_or_default(),
                    at: queued["at"].as_u64().unwrap_or(0),
                })
                .collect(),
            tools_outdated: agent["tools_outdated"] == true,
            tools_reload: agent["tools_reload"] == true,
            extensions: entry["extensions"].clone(),
            compacting: agent["compacting"] == true,
            tidying: agent["tidying"]
                .is_object()
                .then(|| agent["tidying"]["holds"] == true),
            quota: Wait::of_line(agent),
            places: Room::list(agent),
            limit_near: Near::of(&agent["limit_near"]),
            led_by: text(&agent["led_by"]),
            lasting: false,
            asks: text(&entry["asks"]),
            launcher_questions: OpenQuestion::of_entry(
                &json!({"questions": entry["launcher_questions"]}),
            ),
            workspace: text(&agent["workspace"]),
            project: text(&agent["project"]).unwrap_or_default(),
            attention: match entry["attention"]["state"].as_str() {
                Some("needs_user") => Some(crate::state::AgentState::NeedsYou),
                Some("running") => Some(crate::state::AgentState::Running),
                Some("waiting") => Some(crate::state::AgentState::Waiting),
                _ => None,
            },
        }
    }
}

/// The agents of a tree as `agent.tree` lists them. A session an agent of the tree leads (a
/// lasting launch) is that agent's child here, as a one-shot child is: one row shape, one tree
/// (#1537).
pub fn tree_of(entries: &Value) -> Vec<TreeAgent> {
    let mut tree: Vec<TreeAgent> = entries
        .as_array()
        .into_iter()
        .flatten()
        .map(TreeAgent::of)
        .collect();
    let ids: HashSet<String> = tree.iter().map(|agent| agent.id.clone()).collect();
    for agent in tree.iter_mut().skip(1) {
        if agent.parent.is_none()
            && let Some(launcher) = agent.led_by.clone().filter(|by| ids.contains(by))
        {
            agent.parent = Some(launcher);
            agent.lasting = true;
        }
    }
    // Its depth in this tree, each agent one under its launcher: the tree lists a launcher before
    // what it launched.
    let mut depths: std::collections::HashMap<String, u64> = std::collections::HashMap::new();
    for agent in &mut tree {
        if let Some(parent) = &agent.parent
            && let Some(depth) = depths.get(parent)
        {
            agent.depth = depth + 1;
        }
        depths.insert(agent.id.clone(), agent.depth);
    }
    tree
}

/// A request the user holds, asked by an agent of the session.
#[derive(Clone, Debug, PartialEq)]
pub struct Request {
    pub number: u64,
    /// The agent that asked.
    pub agent: String,
    pub tool: String,
    /// Its arguments, as the daemon cut and masked them.
    pub call: Value,
    pub reasons: Vec<String>,
    /// The agents that passed it up, each with its sentence.
    pub forwards: Vec<(String, String)>,
    /// In the base: it always comes back to the user, whatever the mode.
    pub base: bool,
    /// What the Auto judge said of it, when it was judged: `(by, verdict, reason)`.
    pub judgement: Option<(String, String, String)>,
    /// `call`, or `action` (a change of the project the agent asks for).
    pub kind: String,
    /// What it changes, in words, one sentence each.
    pub says: Vec<String>,
    /// What it does, as Flottille states it: none from a machine of before.
    pub stated: Option<flottille_protocol::deeds::Stated>,
    /// The words it says, by the name its machine gives them: an answer is to these. None from a
    /// machine of before.
    pub words: Option<String>,
    /// What its machine left out of it (`{"chars", "items"}`); null when it is whole.
    pub cut: Value,
    /// When it was asked.
    pub created_at: u64,
    /// `deny`, `once` once decided, `cancelled` when nobody answered it.
    pub decision: Option<String>,
    /// A held launch's files to share before it is allowed (its `needs`).
    pub needs: Option<crate::waiting::Needs>,
    /// The fields of About you an agent proposes for all machines (`project set_about {all}`),
    /// which Allow signs as `about.share` before it allows the request.
    pub shares_about: Option<Vec<(String, String)>>,
    /// The routine a run of a bot's asks it for, by its name.
    pub routine: Option<String>,
}

/// The fields of a `project {action: set_about, all: true}`, as the request carries them whole.
fn shares_about(tool: &Value, call: &Value) -> Option<Vec<(String, String)>> {
    if *tool != "project" || call["action"] != "set_about" || call["all"] != true {
        return None;
    }
    Some(
        ["name", "pronouns", "notes"]
            .into_iter()
            .filter_map(|key| Some((key.to_owned(), call[key].as_str()?.to_owned())))
            .collect(),
    )
}

impl Request {
    pub(crate) fn of(request: &Value) -> Request {
        let text = |value: &Value| value.as_str().unwrap_or_default().to_owned();
        Request {
            number: request["number"].as_u64().unwrap_or(0),
            agent: text(&request["agent"]),
            tool: text(&request["tool"]),
            call: request["call"].clone(),
            reasons: request["reasons"]
                .as_array()
                .into_iter()
                .flatten()
                .map(text)
                .collect(),
            forwards: request["forwards"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|f| (text(&f["by"]), text(&f["why"])))
                .collect(),
            base: request["class"] == "base",
            judgement: request["judgement"].is_object().then(|| {
                let judgement = &request["judgement"];
                (
                    text(&judgement["by"]),
                    text(&judgement["verdict"]),
                    text(&judgement["reason"]),
                )
            }),
            kind: request["kind"].as_str().unwrap_or("call").to_owned(),
            says: request["says"]
                .as_array()
                .into_iter()
                .flatten()
                .map(text)
                .collect(),
            stated: flottille_protocol::deeds::Stated::of(&request["deed"]),
            words: request["words"].as_str().map(str::to_owned),
            cut: request["cut"].clone(),
            created_at: request["created_at"].as_u64().unwrap_or(0),
            decision: match request["state"].as_str() {
                Some("cancelled") => Some("cancelled".into()),
                _ => request["decision"].as_str().map(str::to_owned),
            },
            needs: crate::waiting::Needs::of(&request["call"]["needs"]),
            shares_about: shares_about(&request["tool"], &request["call"]),
            routine: request["routine"]["name"].as_str().map(str::to_owned),
        }
    }

    /// Whether it waits for the user again though they allowed it: what it does had changed.
    pub fn waits_again(&self) -> bool {
        self.decision.is_none() && flottille_protocol::words::asked_again(&self.reasons)
    }

    /// The call on one line, as the agent made it: a command's line, else the tool and its
    /// arguments (`fs_read {"path":".env"}`).
    pub fn call_line(&self) -> String {
        match (self.tool.as_str(), self.call["line"].as_str()) {
            ("run", Some(line)) => line.to_owned(),
            // A connection's call says its server, its action and its arguments.
            (tool, _) if tool.starts_with(CONNECTION) => {
                let name = &tool[CONNECTION.len()..];
                let action = self.call["action"].as_str().unwrap_or("?");
                match &self.call["arguments"] {
                    Value::Null => format!("{name} {action}"),
                    arguments => format!("{name} {action} {}", one_line(arguments)),
                }
            }
            (tool, _) => format!("{tool} {}", one_line(&self.call)),
        }
    }

    /// What is asked, in a few words: `Run npm test`, `Read .env`: the words the daemon's
    /// notification says too.
    pub fn asked(&self) -> String {
        flottille_core::notification::asked(&self.tool, &self.call)
    }
}

/// A repository's pull request, as `workspace.forge` gives it.
#[derive(Clone, Debug, PartialEq)]
pub struct PullRequest {
    /// The repository's path in the project.
    pub repository: String,
    pub number: u64,
    /// `open`, `draft`, `merged` or `closed`.
    pub state: String,
    /// Its checks as one mark: `passing`, `failing`, `pending` or `stopped`; none without checks.
    pub mark: Option<String>,
    pub url: String,
}

impl PullRequest {
    /// `#12 open`.
    pub fn label(&self) -> String {
        format!("#{} {}", self.number, self.state)
    }
}

/// The pull requests of a `workspace.forge` answer, and what stops the daemon from reading them.
pub fn pull_requests(forge: &Value) -> (Vec<PullRequest>, Option<String>) {
    let pulls = forge["repositories"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|repository| {
            let pull = &repository["pull_request"];
            Some(PullRequest {
                repository: repository["path"].as_str()?.to_owned(),
                number: pull["number"].as_u64()?,
                state: pull["state"].as_str().unwrap_or_default().to_owned(),
                mark: pull["mark"].as_str().map(str::to_owned),
                url: pull["url"].as_str().unwrap_or_default().to_owned(),
            })
        })
        .collect();
    (pulls, forge["problem"].as_str().map(str::to_owned))
}

/// What each repository of a `workspace.forge` answer says of its forge, in a line: the forge and
/// its repository (`github · acme/api`), else why there is none, else why it could not be read.
pub fn forge_lines(forge: &Value) -> Vec<(String, String)> {
    forge["repositories"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|repository| {
            let text = |key: &str| repository[key].as_str();
            let line = match (
                text("forge"),
                text("repository"),
                text("error"),
                text("note"),
            ) {
                (_, _, Some(error), _) => error.to_owned(),
                (Some(forge), Some(name), _, _) => format!("{forge} · {name}"),
                (Some(forge), None, _, _) => forge.to_owned(),
                (None, _, _, Some(note)) => note.to_owned(),
                (None, _, _, None) => return None,
            };
            Some((text("path")?.to_owned(), line))
        })
        .collect()
}

/// A workspace's ticket, as `workspace.ticket` gives it.
#[derive(Clone, Debug, PartialEq)]
pub struct TicketFacts {
    /// `#123` or `ABC-123`.
    pub reference: String,
    pub state: Option<String>,
    pub title: Option<String>,
    pub url: Option<String>,
    /// Why the tracker could not be read (`gh` or `acli` missing, not signed in, no such ticket).
    pub problem: Option<String>,
}

/// The ticket of a `workspace.ticket` answer; none when the workspace has none.
pub fn ticket_facts(read: &Value) -> Option<TicketFacts> {
    let text = |key: &str| read[key].as_str().map(str::to_owned);
    Some(TicketFacts {
        reference: text("ticket")?,
        state: text("state"),
        title: text("title"),
        url: text("url"),
        problem: text("problem"),
    })
}

/// How long a ticket read stays as it is: a ticket is read when the page opens, when it is linked
/// or unlinked, and again after this, never at every turn.
pub(crate) const TICKET_FRESH: Duration = Duration::from_secs(300);

/// What a place shows in the rail: each repository and its lines changed, and its facts.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PlaceFacts {
    /// Each repository's path, and its lines changed (a workspace), or the branch its checkout
    /// is on (the project folder).
    pub repositories: Vec<(String, RepositoryFacts)>,
    pub branch: Option<String>,
    /// The workspace's own folder (a workspace).
    pub folder: Option<String>,
    pub bases: Vec<String>,
    /// Each repository's pull request (a workspace).
    pub pulls: Vec<PullRequest>,
    /// Each repository's forge in a line, as the daemon says it.
    pub forges: Vec<(String, String)>,
    /// Why the forges cannot be read (`gh` missing, not signed in), with what to do.
    pub forge_problem: Option<String>,
    /// The ticket it is linked to (a workspace).
    pub ticket: Option<TicketFacts>,
    /// Where each of its repositories stands (a workspace).
    pub statuses: Vec<RepositoryStatus>,
    /// The forge has not answered yet: the pull requests and forges are still to come.
    pub forge_pending: bool,
    /// The ticket is linked and its tracker has not answered yet.
    pub ticket_pending: bool,
    /// Its teardown steps, which its removal's confirmation offers (a workspace).
    pub teardown: Vec<crate::teardown::TeardownBox>,
    /// Its removal waits for its disk, which is not mounted (a workspace).
    pub waits_for_disk: bool,
}

/// The forge's part of a place: what `workspace.forge` says, sent when it answers.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ForgeFacts {
    pub pulls: Vec<PullRequest>,
    pub forges: Vec<(String, String)>,
    pub problem: Option<String>,
}

impl ForgeFacts {
    /// The part of a `workspace.forge` answer; nothing when the daemon refused it.
    fn of(answer: Option<&Value>) -> ForgeFacts {
        let Some(forge) = answer else {
            return ForgeFacts::default();
        };
        let (pulls, problem) = pull_requests(forge);
        ForgeFacts {
            pulls,
            forges: forge_lines(forge),
            problem,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum RepositoryFacts {
    Changes(Option<Changes>),
    Branch(Option<String>),
}

#[derive(Clone, Debug, PartialEq)]
pub enum SessionUpdate {
    /// What this machine keeps of a session of another machine, its ghost, as that machine last
    /// showed it: no word of that machine now.
    Ghost(Vec<SessionUpdate>),
    Tree(Vec<TreeAgent>),
    /// The last pages of the shown agent's stored conversation, oldest first, once per link;
    /// `earlier` when older events were left out.
    History {
        events: Vec<Event>,
        earlier: bool,
    },
    /// What of the page its machine could not answer, each with why; empty once everything was read
    /// (#2217). The rest is followed as ever.
    Unread(Unread),
    /// The history could not be read, with why: the link goes on trying.
    HistoryFailed(String),
    /// The page's follow broke and could not start again while Flottille answers, with why: the
    /// conversation may be behind, and the link goes on trying; `None` once it follows again
    /// (#2143).
    Behind(Option<String>),
    /// The page of the shown agent's events before those shown, oldest first
    /// ([`SessionLink::earlier`]); `earlier` when older ones remain.
    Earlier {
        events: Vec<Event>,
        earlier: bool,
    },
    /// The page asked by [`SessionLink::earlier`] could not be read, with why.
    EarlierFailed(String),
    /// An event of the shown agent, as it comes.
    Live(Event),
    /// The requests an agent of the session asked that reached the user, pending or decided,
    /// oldest first.
    Requests(Vec<Request>),
    /// The requests for a vault entry that wait for the user, those an agent of the session asked,
    /// oldest first.
    VaultAsks(Vec<VaultAsk>),
    /// A request of the session was decided (`deny`, `once`, `tree`) or cancelled (`cancelled`).
    Decided {
        number: u64,
        decision: String,
    },
    /// The place's facts that git knows, at once; `None` when the daemon has none (the workspace
    /// was removed). The forge's part and the ticket's are marked pending until their own
    /// updates come.
    Place(Option<Box<PlaceFacts>>),
    /// The forge's part of the place, when the forge answers: only it is replaced.
    PlaceForge(ForgeFacts),
    /// The ticket's part of the place, when the tracker answers: only it is replaced.
    PlaceTicket(Option<TicketFacts>),
    /// The commands of the session's tree: those running, then those that ended and were not
    /// dismissed.
    Commands(Vec<CommandRow>),
    /// The output of the command whose panel is open.
    CommandOutput(Box<CommandOutput>),
    /// What the agents of the session's tree wait for (`subscription.list`).
    Subscriptions(Vec<SubscriptionRow>),
    /// The leaves that let the root write to another session, or another to write to it
    /// (`leave.list`).
    Leaves(Vec<LeaveRow>),
    /// The exceptions of the root's tree: rules of the gate the user lifted for it or one of its
    /// sub-agents (`exception.list`).
    Exceptions(Vec<ExceptionRow>),
    /// The root's session refused a model or an effort the user changed to, with why.
    OptionsRefused(String),
    /// The browsers its agents drive that are open (`connection.browsers`, #1691).
    Browsers(Vec<BrowserCard>),
    /// A bot's page: its tasks (`bot.tasks`), read again as they change and as the sessions
    /// attached to them do.
    BotTasks(crate::bot_tasks::Tasks),
    /// A bot's page: what is coming for it (`bot.coming`), read again as its wakes and its
    /// routines change.
    BotComing(crate::coming::Coming),
    /// A bot's page: what it listens to (`bot.listens`), read again as it changes and as
    /// something of it is heard.
    BotListens(crate::listens::Listens),
    /// What the live view of the browser viewed heard (#1734): a frame, or a refusal.
    BrowserLive(crate::live_view::LiveNews),
}

impl SessionUpdate {
    /// What it is, in a word of the log, never what it holds: `live agent.told #12`.
    pub fn kind(&self) -> String {
        match self {
            SessionUpdate::Ghost(_) => "ghost".into(),
            SessionUpdate::Tree(_) => "tree".into(),
            SessionUpdate::History { events, .. } => format!("history of {} events", events.len()),
            SessionUpdate::Unread(unread) => format!("{} parts unread", unread.parts.len()),
            SessionUpdate::HistoryFailed(_) => "history failed".into(),
            SessionUpdate::Behind(_) => "behind".into(),
            SessionUpdate::Earlier { .. } => "earlier".into(),
            SessionUpdate::EarlierFailed(_) => "earlier failed".into(),
            SessionUpdate::Live(event) => format!("live {} #{}", event.name, event.seq),
            SessionUpdate::Requests(_) => "requests".into(),
            SessionUpdate::VaultAsks(_) => "vault asks".into(),
            SessionUpdate::Decided { .. } => "decided".into(),
            SessionUpdate::Place(_) => "place".into(),
            SessionUpdate::PlaceForge(_) => "place's forge".into(),
            SessionUpdate::PlaceTicket(_) => "place's ticket".into(),
            SessionUpdate::Commands(_) => "commands".into(),
            SessionUpdate::CommandOutput(_) => "command output".into(),
            SessionUpdate::Subscriptions(_) => "subscriptions".into(),
            SessionUpdate::Leaves(_) => "leaves".into(),
            SessionUpdate::Exceptions(_) => "exceptions".into(),
            SessionUpdate::OptionsRefused(_) => "options refused".into(),
            SessionUpdate::Browsers(_) => "browsers".into(),
            SessionUpdate::BotTasks(_) => "bot tasks".into(),
            SessionUpdate::BotComing(_) => "coming".into(),
            SessionUpdate::BotListens(_) => "bot listens".into(),
            SessionUpdate::BrowserLive(_) => "browser live view".into(),
        }
    }
}

/// What of a page its machine could not answer.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Unread {
    /// Each part that could not be read, with why.
    pub parts: Vec<(&'static str, String)>,
    /// How many requests wait for the user that the page could not be given.
    pub waiting: usize,
}

/// Where the session works.
#[derive(Clone, Debug, PartialEq)]
pub struct Where {
    pub project: String,
    pub workspace: Option<String>,
}

/// The link's handle: dropping it stops the link.
pub struct SessionLink {
    token: u64,
    stop: Arc<AtomicBool>,
    stream: Arc<Mutex<Option<UnixStream>>>,
    /// The command whose output the link reads, about once a second.
    watched: Arc<Mutex<Option<String>>>,
    connect: Connect,
    updates: Updates,
    shown: String,
    /// The page is a bot's: the link reads its tasks too.
    bot: Arc<AtomicBool>,
    /// What could not be read is to be asked again ([`SessionLink::again`]).
    again: Arc<AtomicBool>,
}

impl SessionLink {
    pub fn token(&self) -> u64 {
        self.token
    }

    /// The page is a bot's: the link reads its tasks from now on, and again as they change.
    pub fn for_bot(&self) {
        self.bot.store(true, Ordering::SeqCst);
    }

    /// Asks again what the machine could not answer, that alone, at the link's next turn, within
    /// a second.
    pub fn again(&self) {
        self.again.store(true, Ordering::SeqCst);
    }

    /// Reads this command's output from now on (none to stop): the link sends what the daemon
    /// says of it at its next turn, within a second.
    pub fn watch(&self, run: Option<String>) {
        *self.watched.lock().unwrap() = run;
    }

    /// Reads the page of the shown agent's events numbered before `before`, the oldest shown,
    /// and sends it as [`SessionUpdate::Earlier`]. It is read beside the link, whose own
    /// connection waits on the events: the link goes on, and nothing read is read again. While a
    /// bot's work is hidden (`told_only`), a page that is all work shows nothing: the ones before
    /// it are read too, one after the other, at most [`PASSED_OVER`], and sent at once.
    pub fn earlier(&self, before: u64, told_only: bool) {
        let (connect, updates) = (self.connect.clone(), self.updates.clone());
        let (token, stop, shown) = (self.token, self.stop.clone(), self.shown.clone());
        let stopped = stop.clone();
        let read = move || {
            let mut conn =
                Conn::new(connect().map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
            let (mut events, mut earlier) = read_page(&mut conn, &shown, before)?;
            let mut says = !told_only || Conversation::says_something(&events);
            for _ in 1..PASSED_OVER {
                let Some(oldest) = events.first().map(|event| event.seq) else {
                    break;
                };
                if says || !earlier || stopped.load(Ordering::SeqCst) {
                    break;
                }
                // What is read stays when the page before cannot be: asked again, it says why.
                let Ok((page, more)) = read_page(&mut conn, &shown, oldest) else {
                    break;
                };
                says = Conversation::says_something(&page);
                earlier = more;
                events.splice(0..0, page);
            }
            Ok::<_, String>((events, earlier))
        };
        std::thread::Builder::new()
            .name("flottille-earlier".into())
            .spawn(move || {
                let update = match read() {
                    Ok((events, earlier)) => SessionUpdate::Earlier { events, earlier },
                    Err(why) => SessionUpdate::EarlierFailed(why),
                };
                if !stop.load(Ordering::SeqCst) {
                    let _ = updates.unbounded_send(Update::Session { token, update });
                }
            })
            .expect("a thread for an earlier page");
    }
}

/// The most pages of a bot's hidden work read for one page asked: what the window folds at once.
const PASSED_OVER: usize = 8;

/// The page of `agent`'s events numbered before `before`, oldest first, as the daemon pages
/// them; whether older ones remain.
fn read_page(conn: &mut Conn, agent: &str, before: u64) -> Result<(Vec<Event>, bool), String> {
    let shown = conn.request("agent.show", json!({"agent": agent, "before": before}))?;
    let page = shown["events"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|e| serde_json::from_value(e.clone()).ok())
        .collect();
    Ok((page, shown["more"] == true))
}

impl Drop for SessionLink {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        // Wakes the thread from its read, at once.
        if let Some(stream) = self.stream.lock().unwrap().take() {
            flottille_system::socket::close(&stream);
        }
    }
}

static TOKENS: AtomicU64 = AtomicU64::new(1);

/// A token no link has, for what else tells a page what it read (the live view of a browser).
pub fn new_token() -> u64 {
    TOKENS.fetch_add(1, Ordering::Relaxed)
}

/// The events after which the tree is read again: those that move a state, a launch, a request.
const TREE_EVENTS: &[&str] = &[
    "agent.created",
    "agent.started",
    "agent.prompted",
    "agent.turn_ended",
    "agent.released",
    "agent.died",
    "agent.replaced",
    "agent.failed",
    "agent.ended",
    "agent.resumed",
    "agent.gate_mode_changed",
    // The rail says once that the session stays open, and its menu's switch follows.
    "agent.pinned",
    // The model and the effort the composer's pickers say, and the mark of a change waiting.
    "agent.options_pending",
    "agent.options_taken",
    "agent.options_refused",
    "agent.reported",
    "agent.asked",
    // A question answered: its card folds away.
    "agent.answered",
    // A request for a vault entry, and its answer, which folds its card away.
    "vault.asked",
    "vault.ask_answered",
    // A connection waits for the user's review after an accepted request, and is reviewed.
    "connection.review_waits",
    "connection.review_done",
    // The rail's gauge of each agent's context, when the tree known does not take it
    // ([`Link::gauge`]).
    "agent.usage",
    // What the agent does now: a command, or a wait for its provider.
    "run.started",
    "run.ended",
    "agent.provider_wait",
    // The line that says the session runs an older list of tools.
    "agent.tools_outdated",
    // The line that says the tools reload after this turn.
    "agent.tools_reload",
    // The session says it compacts while it does, and what waits says it waits for that.
    "agent.compacting",
    "agent.compacted",
    // The session waits for its quota's reset, or no longer does.
    "agent.quota",
    // Where it runs is about to change, or did.
    "agent.account_pending",
    "agent.account_changed",
    "agent.compaction_failed",
    // A bot tidies its memory, or no longer does: its composer says it.
    "bot.tidying",
    "delivery.queued",
    // A waiting message taken back leaves the queue under the conversation.
    "delivery.withdrawn",
    // A review's row says its passes and its findings: its pilot is the event's agent.
    "review.started",
    "review.progress",
    "review.reported",
    "review.failed",
    "review.stopped",
    "review.finding_changed",
];

const FIRST_RETRY: Duration = Duration::from_millis(100);
const LAST_RETRY: Duration = Duration::from_secs(5);
/// How often the commands of the session, and the output of the one watched, are read while a
/// command runs or an output is open: a command's output is no event.
const COMMANDS_EVERY: Duration = Duration::from_secs(1);
/// How long the reports of its agents' context move the tree a page read last, before one has it
/// read again.
const TREE_KEPT: Duration = Duration::from_secs(10);
/// What the daemon says an agent does while it is in a turn, nothing held and no command running.
const IN_A_TURN: &str = "in a turn";
/// How long a page's link may stay behind the events the window heard of its machine, without
/// one more coming to it, before it takes its connection as one whose events stopped and makes
/// it again, resuming after its last event (#2143).
pub const STALE_AFTER: Duration = Duration::from_secs(10);
/// How long a page's link waits for an answer of the daemon: past it, the connection is made
/// again, and the events resume after the last one seen (#2143). A forge's read takes seconds.
pub const ANSWER_WITHIN: Duration = Duration::from_secs(60);

/// [`STALE_AFTER`] and [`ANSWER_WITHIN`], or what a scenario of the window set for the pages it
/// opens on its thread.
fn limits() -> (Duration, Duration) {
    #[cfg(feature = "test-support")]
    if let Some(limits) = LIMITS_HERE.with(std::cell::Cell::get) {
        return limits;
    }
    (STALE_AFTER, ANSWER_WITHIN)
}

#[cfg(feature = "test-support")]
thread_local! {
    static LIMITS_HERE: std::cell::Cell<Option<(Duration, Duration)>> =
        const { std::cell::Cell::new(None) };
}

/// For a scenario of the window: the pages opened on this thread take their events as stopped
/// after `stale`, and an answer as not coming after `answer`. A thread of its own, so that the
/// scenarios that run beside it keep the production's.
#[cfg(feature = "test-support")]
pub fn page_limits_on_this_thread(stale: Duration, answer: Duration) {
    LIMITS_HERE.with(|here| here.set(Some((stale, answer))));
}

#[cfg(feature = "test-support")]
thread_local! {
    static PANIC_HERE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// For a scenario of the window: the next page's link made on this thread panics as its first
/// follow starts, once.
#[cfg(feature = "test-support")]
pub fn panic_next_follow_on_this_thread() {
    PANIC_HERE.with(|here| here.set(true));
}

/// Whether the link made now panics at its first follow (a scenario's, [`panic_next_follow_on_this_thread`]).
fn panics() -> Arc<AtomicBool> {
    #[cfg(feature = "test-support")]
    if PANIC_HERE.with(|here| here.replace(false)) {
        return Arc::new(AtomicBool::new(true));
    }
    Arc::new(AtomicBool::new(false))
}

/// Whether the event is a request of a session a following follows, or of an agent below it,
/// asked or answered: it changes what the following says the session waits for (#1305, #1496).
/// `followed` holds those sessions and every agent below them. An ask answered names the sessions
/// that joined it, which wait on it as the one that asked.
fn request_of_a_followed(name: &str, data: &Value, followed: &HashSet<String>) -> bool {
    let of = |agent: &Value| agent.as_str().is_some_and(|agent| followed.contains(agent));
    (name.starts_with("approval.")
        || matches!(
            name,
            "vault.asked" | "vault.ask_answered" | "vault.ask_joined"
        ))
        && (of(&data["agent"])
            || data["joined"]
                .as_array()
                .is_some_and(|joined| joined.iter().any(of)))
}

/// What a launch's link follows of the runs of its tree there (#1907).
struct Followed {
    rows: Vec<CommandRow>,
    /// When a run's event said the list changed, until it is read again.
    stale: Option<Instant>,
    /// When the running ones' last lines, and the output watched, are next read.
    next: Instant,
    /// The run whose output was last read.
    output: Option<String>,
}

impl Followed {
    fn new(rows: Vec<CommandRow>) -> Followed {
        Followed {
            rows,
            stale: None,
            next: Instant::now() + COMMANDS_EVERY,
            output: None,
        }
    }

    /// Whether something of it is read each second: a run that goes on, or an output open.
    fn going(&self, watched: &Mutex<Option<String>>) -> bool {
        self.rows.iter().any(CommandRow::running) || watched.lock().unwrap().is_some()
    }
}

/// Where the ghost of a session of another machine is read (`docs/remote.md`, "Machines are
/// one"): this machine's own daemon, which keeps it, and that machine's name.
#[derive(Clone)]
pub struct Ghosted {
    pub local: Connect,
    pub machine: String,
}

/// Starts the link of the session of `root`, showing the last `pages` pages of `shown`'s
/// conversation. A session of another machine whose ghost this machine keeps (`ghost`) shows it
/// first, read from this machine's daemon, then follows that machine from where its ghost stops.
///
/// `heard` is what the window's own link heard of the page's machine: a page's link that stays
/// behind it is made again (#2143).
#[allow(clippy::too_many_arguments)]
pub fn spawn(
    connect: Connect,
    updates: impl Into<Updates>,
    root: String,
    shown: String,
    place: Where,
    pages: usize,
    ghost: Option<Ghosted>,
    heard: Option<Arc<crate::link::Seen>>,
) -> SessionLink {
    let updates = updates.into();
    let (stale_after, answer_within) = limits();
    let link = Link {
        log: updates.log().clone(),
        heard,
        stale_after,
        answer_within,
        panics: panics(),
        connect: connect.clone(),
        updates: updates.clone(),
        token: TOKENS.fetch_add(1, Ordering::Relaxed),
        root,
        shown: shown.clone(),
        place,
        pages: pages.max(1),
        ghost,
        stop: Arc::new(AtomicBool::new(false)),
        stream: Arc::new(Mutex::new(None)),
        watched: Arc::new(Mutex::new(None)),
        conversation_only: false,
        requests_only: false,
        bot: Arc::new(AtomicBool::new(false)),
        again: Arc::default(),
        unread: Mutex::default(),
        tree: Mutex::default(),
        asking: Mutex::default(),
        given: Mutex::default(),
    };
    start(link, connect, updates, shown)
}

/// A link that follows the conversation of the session `agent` alone, and its tree for its state:
/// an agent a session launched on another machine, read there and shown in its launcher's page
/// (#1537). `ghost` is where that machine's ghost of it is read first.
pub fn spawn_conversation(
    connect: Connect,
    updates: impl Into<Updates>,
    agent: String,
    ghost: Option<Ghosted>,
    heard: Option<Arc<crate::link::Seen>>,
) -> SessionLink {
    let updates = updates.into();
    let (stale_after, answer_within) = limits();
    let link = Link {
        log: updates.log().clone(),
        heard,
        stale_after,
        answer_within,
        panics: panics(),
        connect: connect.clone(),
        updates: updates.clone(),
        token: TOKENS.fetch_add(1, Ordering::Relaxed),
        root: agent.clone(),
        shown: agent.clone(),
        place: Where {
            project: String::new(),
            workspace: None,
        },
        pages: 1,
        ghost,
        stop: Arc::new(AtomicBool::new(false)),
        stream: Arc::new(Mutex::new(None)),
        watched: Arc::new(Mutex::new(None)),
        conversation_only: true,
        requests_only: false,
        bot: Arc::new(AtomicBool::new(false)),
        again: Arc::default(),
        unread: Mutex::default(),
        tree: Mutex::default(),
        asking: Mutex::default(),
        given: Mutex::default(),
    };
    start(link, connect, updates, agent)
}

/// A link that follows the tree of the session `agent`, the requests it asked the user and the
/// runs of its tree, and no conversation: a launch of another machine of a page's tree, whose
/// requests wait in that page's rail while it is open (#1696) and whose runs its Runs list
/// (#1907). `ghost` is where that machine's ghost of it is read
/// first, which says them while the machine is off.
pub fn spawn_requests(
    connect: Connect,
    updates: impl Into<Updates>,
    agent: String,
    ghost: Option<Ghosted>,
    heard: Option<Arc<crate::link::Seen>>,
) -> SessionLink {
    let updates = updates.into();
    let (stale_after, answer_within) = limits();
    let link = Link {
        log: updates.log().clone(),
        heard,
        stale_after,
        answer_within,
        panics: panics(),
        connect: connect.clone(),
        updates: updates.clone(),
        token: TOKENS.fetch_add(1, Ordering::Relaxed),
        root: agent.clone(),
        shown: agent.clone(),
        place: Where {
            project: String::new(),
            workspace: None,
        },
        pages: 1,
        ghost,
        stop: Arc::new(AtomicBool::new(false)),
        stream: Arc::new(Mutex::new(None)),
        watched: Arc::new(Mutex::new(None)),
        conversation_only: true,
        requests_only: true,
        bot: Arc::new(AtomicBool::new(false)),
        again: Arc::default(),
        unread: Mutex::default(),
        tree: Mutex::default(),
        asking: Mutex::default(),
        given: Mutex::default(),
    };
    start(link, connect, updates, agent)
}

fn start(link: Link, connect: Connect, updates: Updates, shown: String) -> SessionLink {
    let (token, stop, stream, watched, bot, again) = (
        link.token,
        link.stop.clone(),
        link.stream.clone(),
        link.watched.clone(),
        link.bot.clone(),
        link.again.clone(),
    );
    std::thread::Builder::new()
        .name("flottille-session".into())
        .spawn(move || link.run())
        .expect("a thread for the session page");
    SessionLink {
        token,
        stop,
        stream,
        watched,
        connect,
        updates,
        shown,
        bot,
        again,
    }
}

struct Link {
    /// Where it says what happens to its connections and its follow (#2143).
    log: crate::window_log::Log,
    /// What the window's own link heard of the machine: the number of its last event.
    heard: Option<Arc<crate::link::Seen>>,
    /// How long it may stay behind `heard` before it makes its connection again.
    stale_after: Duration,
    /// How long it waits for an answer before it makes its connection again.
    answer_within: Duration,
    /// Its first follow panics: a scenario's, for the catch of a failed follow.
    #[cfg_attr(not(feature = "test-support"), allow(dead_code))]
    panics: Arc<AtomicBool>,
    connect: Connect,
    updates: Updates,
    token: u64,
    root: String,
    shown: String,
    place: Where,
    pages: usize,
    ghost: Option<Ghosted>,
    stop: Arc<AtomicBool>,
    stream: Arc<Mutex<Option<UnixStream>>>,
    watched: Arc<Mutex<Option<String>>>,
    /// It follows the shown agent's conversation and state alone ([`spawn_conversation`]).
    conversation_only: bool,
    /// It follows its tree, the requests it asked the user and its runs alone
    /// ([`spawn_requests`]).
    requests_only: bool,
    /// The page is a bot's: its tasks are read too ([`SessionLink::for_bot`]).
    bot: Arc<AtomicBool>,
    /// What it could not read is to be asked again ([`SessionLink::again`]).
    again: Arc<AtomicBool>,
    /// What its machine could not answer when it was last read ([`SessionUpdate::Unread`]).
    unread: Mutex<Unread>,
    /// The tree as last read, and when.
    tree: Mutex<Option<(Instant, Vec<TreeAgent>)>>,
    /// The agents its tree says a request of theirs waits for the user, as last read.
    asking: Mutex<HashSet<String>>,
    /// The agents whose waiting requests the page was given, when the list was last read.
    given: Mutex<HashSet<String>>,
}

/// What outlives a connection: the last event seen, to resume after it, whether the
/// conversation was read, and what the place's slow parts last said, which the place of the
/// next connection shows while it asks again.
#[derive(Default)]
struct Resume {
    last: Option<u64>,
    read: bool,
    known: Known,
    /// The page was told its conversation may be behind ([`SessionUpdate::Behind`]).
    behind: bool,
    /// The connection followed so far caught up: it read what it reads at its start and
    /// follows the events.
    caught_up: bool,
}

/// What the place's slow parts last said: a place read again shows them while it asks again.
#[derive(Default)]
struct Known {
    ticket: Option<(TicketFacts, Instant)>,
    forge: Option<ForgeFacts>,
}

#[derive(Default)]
struct Stale {
    tree: bool,
    requests: bool,
    place: bool,
    commands: bool,
    subscriptions: bool,
    leaves: bool,
    exceptions: bool,
    browsers: bool,
    /// A bot's tasks.
    tasks: bool,
    /// What a bot listens to.
    listens: bool,
    /// What is coming for a bot.
    coming: bool,
    /// When the first of them was marked.
    since: Option<Instant>,
}

impl Stale {
    fn mark(&mut self, tree: bool, requests: bool, place: bool, commands: bool) {
        self.tree |= tree;
        self.requests |= requests;
        self.place |= place;
        self.commands |= commands;
        if (tree || requests || place || commands) && self.since.is_none() {
            self.since = Some(Instant::now());
        }
    }
}

/// The parts of a page asked alone, as the page names those it could not read.
const AGENTS: &str = "agents";
const REQUESTS: &str = "requests";
const VAULT_REQUESTS: &str = "vault requests";
const COMMANDS: &str = "commands";
const SUBSCRIPTIONS: &str = "subscriptions";
const LEAVES: &str = "leaves";
const EXCEPTIONS: &str = "exceptions";
const EARLIER: &str = "earlier messages";

/// What a machine says of an answer a link cannot carry (`docs/remote.md`).
const PAST_A_LINK: &str = "more than a link to another machine carries";

impl Link {
    fn stopped(&self) -> bool {
        self.stop.load(Ordering::SeqCst)
    }

    fn send(&self, update: SessionUpdate) -> bool {
        !self.stopped()
            && self
                .updates
                .unbounded_send(Update::Session {
                    token: self.token,
                    update,
                })
                .is_ok()
    }

    /// One part of the page, asked alone: a machine that refuses it (an answer past what a link
    /// carries) is said on the page, and the rest is read (#2217). Only the connection's own
    /// failure is an error.
    fn part(
        &self,
        conn: &mut Conn,
        what: &'static str,
        method: &str,
        params: Value,
    ) -> Result<Option<Value>, String> {
        let answer = conn.ask(method, params)?;
        let refused = answer.as_ref().err().map(|why| format!("{method}: {why}"));
        self.said_of(what, refused);
        Ok(answer.ok())
    }

    /// [`Self::part`], for a list read page by page: `None` when a page was refused, the page keeping
    /// what it showed; one whose rest a daemon of before cannot give is said too.
    fn whole(
        &self,
        conn: &mut Conn,
        what: &'static str,
        method: &str,
        params: Value,
    ) -> Result<Option<Value>, String> {
        let (read, failed) = crate::link::whole(conn, method, params)?;
        let refused = failed.is_some();
        let missing = failed
            .map(|why| format!("{method}: {why}"))
            .or_else(|| (read["more"] == true).then(|| flottille_protocol::pages::cut(method)));
        self.said_of(what, missing);
        Ok((!refused).then_some(read))
    }

    /// Says on the page that `what` could not be read, with why, or that it is again.
    fn said_of(&self, what: &'static str, refused: Option<String>) {
        self.tell_unread(|unread| {
            let parts = &mut unread.parts;
            match (parts.iter().position(|(part, _)| *part == what), refused) {
                (Some(at), Some(why)) => parts[at].1 = why,
                (Some(at), None) => {
                    parts.remove(at);
                }
                (None, Some(why)) => parts.push((what, why)),
                (None, None) => {}
            }
        });
    }

    fn tell_unread(&self, change: impl FnOnce(&mut Unread)) {
        let mut unread = self.unread.lock().unwrap();
        let before = unread.clone();
        change(&mut unread);
        if *unread != before {
            self.send(SessionUpdate::Unread(unread.clone()));
        }
    }

    /// How the log names it: the page's agent, and the agent shown when it is another.
    fn said(&self) -> String {
        match self.shown == self.root {
            true => format!("page {}", self.root),
            false => format!("page {} showing {}", self.root, self.shown),
        }
    }

    fn run(self) {
        let mut retry = FIRST_RETRY;
        let mut resume = Resume::default();
        // The follows in a row that broke soon though Flottille took the connection.
        let mut broken = 0;
        self.log.info(format!("{}: follow starting", self.said()));
        // Its ghost first, from this machine: nothing waits for the link to the session's own.
        if self.shown == self.root
            && let Some(ghost) = &self.ghost
        {
            self.read_ghost(ghost, &mut resume);
        }
        while !self.stopped() {
            let mut taken = false;
            resume.caught_up = false;
            let broke = match (self.connect)().and_then(|s| Ok((s.try_clone()?, s))) {
                Ok((clone, stream)) => {
                    taken = true;
                    *self.stream.lock().unwrap() = Some(clone);
                    if self.stopped() {
                        return;
                    }
                    // A follow that fails in any way is made again after its last event: a page
                    // never stays behind for good, silently.
                    let followed = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                        self.follow(stream, &mut resume)
                    }));
                    match followed {
                        Ok(Ok(())) => {
                            self.log.info(format!("{}: follow stopped", self.said()));
                            return;
                        }
                        Ok(Err(why)) => why,
                        Err(failed) => format!(
                            "its follow failed: {}",
                            crate::window_log::unquoted(
                                failed
                                    .downcast_ref::<String>()
                                    .map(String::as_str)
                                    .or_else(|| failed.downcast_ref::<&str>().copied())
                                    .unwrap_or("a panic")
                            )
                        ),
                    }
                }
                Err(why) => why.to_string(),
            };
            if self.stopped() {
                self.log.info(format!("{}: follow stopped", self.said()));
                return;
            }
            self.log.info(format!(
                "{}: connection lost: {broke}; resumes after event {}",
                self.said(),
                resume.last.unwrap_or(0)
            ));
            // Flottille out of reach is said once for every page, by the top bar: a page says only
            // that its own follow cannot start again while Flottille answers. A follow counts as
            // started again only once it caught up, however long it took to fail.
            broken = match (taken, resume.caught_up) {
                (true, false) => broken + 1,
                (true, true) => 1,
                (false, _) => 0,
            };
            if resume.read && broken >= 2 && !resume.behind {
                resume.behind = self.send(SessionUpdate::Behind(Some(broke.clone())));
            }
            // A page of earlier events asked for says why it does not come.
            if !resume.read {
                self.send(SessionUpdate::HistoryFailed(broke));
            }
            // The wait is short again only after a follow that caught up.
            if resume.caught_up {
                retry = FIRST_RETRY;
            }
            std::thread::sleep(retry);
            retry = (retry * 2).min(LAST_RETRY);
        }
    }

    /// Follows one connection until it breaks (an error) or the link is stopped (`Ok`).
    fn follow(&self, stream: UnixStream, resume: &mut Resume) -> Result<(), String> {
        let mut conn = Conn::new(stream).map_err(|e| e.to_string())?;
        conn.bound = Some(self.answer_within);
        conn.log = self.log.clone();
        conn.about = format!("{}: ", self.said());
        #[cfg(feature = "test-support")]
        if self.panics.swap(false, Ordering::SeqCst) {
            panic!("a scenario panics; it is inside 'é' of `Café secret`");
        }
        let started = conn.request("events.watch", json!({"after": resume.last}))?;
        self.log.info(match resume.last {
            Some(last) => format!("{}: events resumed after event {last}", self.said()),
            None => format!(
                "{}: events followed from event {}",
                self.said(),
                started["after"].as_u64().unwrap_or(0)
            ),
        });
        let after = *resume
            .last
            .get_or_insert(started["after"].as_u64().unwrap_or(0));
        // Without its tree, the page is still its session's and its shown agent's.
        let mut tree = self
            .read_tree(&mut conn)?
            .unwrap_or_else(|| HashSet::from([self.root.clone(), self.shown.clone()]));
        if !self.conversation_only || self.requests_only {
            self.read_requests(&mut conn, &tree)?;
        }
        // A launch of the tree on another machine: the browsers its agents drive there are the
        // page's when it is a child, as a child's of the page's machine are (#1691).
        if self.requests_only {
            self.read_browsers(&mut conn)?;
        }
        // What is coming for a bot before its conversation: the card of a date still to come is there
        // with it, and those of dates gone never show.
        let mut late = false;
        let coming_read =
            self.bot.load(Ordering::SeqCst) && !self.requests_only && !self.conversation_only;
        if coming_read {
            late = self.read_coming(&mut conn)?;
        }
        if !resume.read && !self.requests_only {
            let (events, earlier) = self.history(&mut conn, after)?;
            self.log.info(format!(
                "{}: caught up: {} events of {} up to event {after}",
                self.said(),
                events.len(),
                self.shown
            ));
            if !self.send(SessionUpdate::History { events, earlier }) {
                return Ok(());
            }
            resume.read = true;
        }
        if self.conversation_only {
            return self.follow_conversation(&mut conn, tree, resume);
        }
        // The runs and the subscriptions never wait for the place, whose forge and tracker are
        // reads of seconds.
        let mut followed = self.read_subscriptions(&mut conn)?;
        self.read_leaves(&mut conn)?;
        self.read_exceptions(&mut conn)?;
        self.read_browsers(&mut conn)?;
        let mut rows = self.read_commands(&mut conn)?;
        self.read_place(&mut conn, &mut resume.known)?;
        // A bot's tasks, and the sessions attached to them, whose changes read them again.
        let mut tasks_read = false;
        let mut attached: HashSet<String> = HashSet::new();
        if self.bot.load(Ordering::SeqCst) {
            if !coming_read {
                late = self.read_coming(&mut conn)?;
            }
            self.read_listens(&mut conn)?;
            // The last of what its work holds: whether it has some is known then.
            attached = self.read_tasks(&mut conn)?;
            tasks_read = true;
        }
        let mut next_commands = Instant::now() + COMMANDS_EVERY;
        // The command whose output was last read.
        let mut read_output: Option<String> = None;
        let mut stale = Stale::default();
        let mut behind = None;
        self.following_again(resume);
        loop {
            if self.stopped() {
                return Ok(());
            }
            self.not_behind(&conn, resume, &mut behind)?;
            for part in self.asked_again(&mut conn, resume.last)? {
                match part {
                    AGENTS => stale.tree = true,
                    REQUESTS | VAULT_REQUESTS => stale.requests = true,
                    COMMANDS => stale.commands = true,
                    SUBSCRIPTIONS => stale.subscriptions = true,
                    LEAVES => stale.leaves = true,
                    EXCEPTIONS => stale.exceptions = true,
                    _ => continue,
                }
                stale.since.get_or_insert_with(Instant::now);
            }
            // While a command runs the link wakes each second, events or not: what a program
            // writes is no event. Otherwise it wakes as often to see a panel opened.
            let running = rows.iter().any(CommandRow::running);
            let wait = match quiet_wait(stale.since) {
                Some(wait) => Some(wait),
                None if running => Some(next_commands.saturating_duration_since(Instant::now())),
                None => Some(COMMANDS_EVERY),
            };
            let Some(event) = conn.next_event(wait)? else {
                if stale.tree {
                    tree = self.read_tree(&mut conn)?.unwrap_or(tree);
                }
                if stale.requests {
                    self.read_requests(&mut conn, &tree)?;
                }
                if stale.place {
                    self.read_place(&mut conn, &mut resume.known)?;
                }
                if stale.subscriptions {
                    followed = self.read_subscriptions(&mut conn)?;
                }
                if stale.leaves {
                    self.read_leaves(&mut conn)?;
                }
                if stale.exceptions {
                    self.read_exceptions(&mut conn)?;
                }
                if stale.browsers {
                    self.read_browsers(&mut conn)?;
                }
                let bot_now = !tasks_read && self.bot.load(Ordering::SeqCst);
                if stale.listens || bot_now {
                    self.read_listens(&mut conn)?;
                }
                if stale.coming || bot_now {
                    late |= self.read_coming(&mut conn)?;
                }
                if stale.tasks || bot_now {
                    attached = self.read_tasks(&mut conn)?;
                    tasks_read = true;
                }
                let due = running && Instant::now() >= next_commands;
                // The list is read again when a run says it changed; in between, the running
                // ones' last lines are read from the daemon's memory, never its store (#1743).
                if stale.commands {
                    rows = self.read_commands(&mut conn)?;
                } else if due {
                    self.read_going(&mut conn, &mut rows)?;
                }
                if stale.commands || due {
                    next_commands = Instant::now() + COMMANDS_EVERY;
                }
                // An output is read when its panel opens, then as long as the command runs.
                let watched = self.watched.lock().unwrap().clone();
                if watched != read_output || ((stale.commands || due) && watched.is_some()) {
                    if let Some(run) = &watched {
                        self.read_output(&mut conn, run)?;
                    }
                    read_output = watched;
                }
                stale = Stale::default();
                continue;
            };
            resume.last = Some(event.seq);
            let data = &event.data;
            let agent = data["agent"].as_str().unwrap_or_default();
            let name = event.name.as_str();
            if name.starts_with("workspace.")
                && self.place.workspace.as_deref() == data["workspace"].as_str()
                && data["project"] == self.place.project.as_str()
            {
                stale.mark(false, false, true, false);
            }
            // A task the user ran in the project may be one of this place's, which the rail lists.
            if name.starts_with("run.")
                && data["agent"].is_null()
                && data["project"] == self.place.project.as_str()
            {
                stale.mark(false, false, false, true);
            }
            // The usage of its account moves the line that says its limit is near.
            if name == "provider.limits_read" {
                stale.mark(true, false, false, false);
            }
            // A leave names two sessions, and goes with the end of either, the other one too.
            let root = self.root.as_str();
            if (name.starts_with("leave.") && (data["writer"] == root || data["session"] == root))
                || matches!(name, "agent.ended" | "agent.failed")
            {
                stale.leaves = true;
                stale.since.get_or_insert_with(Instant::now);
            }
            // A request of a session the tree follows, asked or answered, changes what its
            // following says the session waits for (#1305).
            if request_of_a_followed(name, data, &followed) {
                stale.subscriptions = true;
                stale.since.get_or_insert_with(Instant::now);
            }
            // A browser of the session's agents opened, changed or closed: it names their roots.
            if self.browser_of_its_tree(name, data) {
                stale.browsers = true;
                stale.since.get_or_insert_with(Instant::now);
            }
            // The tree's exceptions are listed, and each goes with the end of its session.
            if name.starts_with("exception.") || matches!(name, "agent.ended" | "agent.failed") {
                stale.exceptions = true;
                stale.since.get_or_insert_with(Instant::now);
            }
            // A bot's task changed, or a session attached to one moved: its tasks are read again.
            // A pull request opened, merged or checked: a forge's change, or what a session
            // attached is about.
            if tasks_read
                && ((name == "bot_task.changed" && data["bot"] == root)
                    || (((TREE_EVENTS.contains(&name) && name != "agent.usage")
                        || name == "agent.updated")
                        && attached.contains(agent))
                    || name == "workspace.forge"
                    || name == "remote.sessions")
            {
                stale.tasks = true;
                stale.since.get_or_insert_with(Instant::now);
            }
            if tasks_read && name == "bot_listen.changed" && data["bot"] == root {
                stale.listens = true;
                stale.since.get_or_insert_with(Instant::now);
            }
            // A wake of the bot's, a routine that runs or changes, here or on another machine.
            if tasks_read
                && ((name.starts_with("subscription.") && agent == self.root)
                    || name.starts_with("routine.")
                    || name == "remote.sessions")
            {
                stale.coming = true;
                stale.since.get_or_insert_with(Instant::now);
            }
            // A date that came is listed while the turn it woke the bot for runs, when it came late.
            if tasks_read && agent == self.root {
                let of_a_turn = matches!(
                    name,
                    "agent.prompted" | "agent.turn_ended" | "agent.released" | "agent.failed"
                );
                if late && of_a_turn {
                    stale.coming = true;
                    stale.since.get_or_insert_with(Instant::now);
                    late = name == "agent.prompted";
                }
                late |= name == "subscription.ended" && data["why"] == "delivered";
            }
            // A following that pauses or resumes is the follower's subscription.
            let following = name.starts_with("session.following_");
            let agent = match following {
                true => data["follower"].as_str().unwrap_or_default(),
                false => agent,
            };
            let ours = tree.contains(agent)
                // A session one of the tree leads is of it too, from its start.
                || (name == "agent.created"
                    && [&data["parent"], &data["led_by"]]
                        .into_iter()
                        .filter_map(Value::as_str)
                        .any(|above| tree.contains(above)));
            // An agent that joins a followed session's tree: its requests are the following's to say.
            if name == "agent.created"
                && data["parent"]
                    .as_str()
                    .is_some_and(|p| followed.contains(p))
            {
                followed.insert(agent.to_owned());
            }
            // Where the session may run is on its line.
            if name == "provider.accounts_changed" {
                stale.mark(true, false, false, false);
            }
            if !ours {
                continue;
            }
            if name == "agent.created" {
                tree.insert(agent.to_owned());
            }
            // A request for a vault entry asked or answered moves the rail's cards as a request does.
            let approval = name.starts_with("approval.")
                || matches!(
                    name,
                    "vault.asked" | "vault.ask_answered" | "vault.ask_joined"
                );
            // A subscription opened or ended changes the list, and whether the agent waits.
            let subscription = name.starts_with("subscription.") || following;
            stale.subscriptions |= subscription;
            let gauged = name == "agent.usage" && self.gauge(&event);
            stale.mark(
                (TREE_EVENTS.contains(&name) && !gauged) || approval || subscription,
                approval,
                name == "agent.turn_ended",
                name.starts_with("run."),
            );
            let decided = match name {
                "approval.decided" => data["decision"].as_str(),
                "approval.cancelled" => Some("cancelled"),
                _ => None,
            };
            if name == "agent.options_refused" && agent == self.root {
                let reason = data["reason"].as_str().unwrap_or_default().to_owned();
                if !self.send(SessionUpdate::OptionsRefused(reason)) {
                    return Ok(());
                }
            }
            if let Some(decision) = decided {
                let number = data["number"].as_u64().unwrap_or(0);
                let decision = decision.to_owned();
                if !self.send(SessionUpdate::Decided { number, decision }) {
                    return Ok(());
                }
            }
            if agent == self.shown && !self.send(SessionUpdate::Live(event.clone())) {
                return Ok(());
            }
        }
    }

    /// The page that was told it may be behind is told it follows again.
    fn following_again(&self, resume: &mut Resume) {
        resume.caught_up = true;
        if resume.behind && self.send(SessionUpdate::Behind(None)) {
            resume.behind = false;
            self.log.info(format!("{}: following again", self.said()));
        }
    }

    /// An error once the link stayed behind what the window heard of the machine for
    /// `stale_after` without one more event coming to it: its connection no longer brings the
    /// events, and is made again (#2143). `behind` holds since when, and at which event.
    fn not_behind(
        &self,
        conn: &Conn,
        resume: &Resume,
        behind: &mut Option<(u64, Instant)>,
    ) -> Result<(), String> {
        let Some(heard) = &self.heard else {
            return Ok(());
        };
        // Events kept while it read are to be taken first: they are its next ones.
        if conn.has_queued() {
            *behind = None;
            return Ok(());
        }
        let heard = heard.last_seq.load(Ordering::Relaxed);
        let last = resume.last.unwrap_or(0);
        if heard <= last {
            *behind = None;
            return Ok(());
        }
        match *behind {
            // Counted from its last answer too: a long read is no time without events.
            Some((at, since)) if at == last => match conn
                .answered_at
                .map_or(since, |answered| answered.max(since))
                .elapsed()
                >= self.stale_after
            {
                true => Err(format!(
                    "its events stopped coming: the window heard event {heard}, the page's \
                     last is event {last}"
                )),
                false => Ok(()),
            },
            _ => {
                *behind = Some((last, Instant::now()));
                Ok(())
            }
        }
    }

    /// Follows the shown agent's conversation and its tree's states alone, until the connection
    /// breaks (an error) or the link is stopped (`Ok`).
    fn follow_conversation(
        &self,
        conn: &mut Conn,
        mut tree: HashSet<String>,
        resume: &mut Resume,
    ) -> Result<(), String> {
        let mut stale: Option<Instant> = None;
        let mut requests = false;
        let mut browsers = false;
        // A launch of the tree on another machine: the runs of its tree there are the page's
        // too, read as its own page reads them (#1907).
        let mut runs = match self.requests_only {
            true => Some(Followed::new(self.read_commands(conn)?)),
            false => None,
        };
        let mut behind = None;
        self.following_again(resume);
        loop {
            if self.stopped() {
                return Ok(());
            }
            self.not_behind(conn, resume, &mut behind)?;
            for part in self.asked_again(conn, resume.last)? {
                match part {
                    AGENTS => {}
                    REQUESTS | VAULT_REQUESTS => requests = true,
                    COMMANDS => {
                        if let Some(runs) = &mut runs {
                            runs.stale.get_or_insert_with(Instant::now);
                        }
                        continue;
                    }
                    _ => continue,
                }
                stale.get_or_insert_with(Instant::now);
            }
            let since = match (stale, runs.as_ref().and_then(|runs| runs.stale)) {
                (Some(tree), Some(runs)) => Some(tree.min(runs)),
                (tree, runs) => tree.or(runs),
            };
            let mut wait = quiet_wait(since).unwrap_or(COMMANDS_EVERY);
            // While a run goes on there or its output is open, its next read is never put off
            // by a machine that keeps talking (#1907), as the page's own link does.
            if let Some(runs) = runs.as_ref().filter(|runs| runs.going(&self.watched)) {
                wait = wait.min(runs.next.saturating_duration_since(Instant::now()));
            }
            let event = conn.next_event(Some(wait))?;
            if event.is_none() {
                if stale.take().is_some() {
                    tree = self.read_tree(conn)?.unwrap_or(tree);
                }
                if std::mem::take(&mut requests) {
                    self.read_requests(conn, &tree)?;
                }
                if std::mem::take(&mut browsers) {
                    self.read_browsers(conn)?;
                }
            }
            // Read on every turn, not only when the events pause: every event of that machine
            // comes on this connection, those of other trees too.
            if let Some(runs) = &mut runs {
                self.read_runs(conn, runs, event.is_none())?;
            }
            let Some(event) = event else {
                continue;
            };
            resume.last = Some(event.seq);
            let agent = event.data["agent"].as_str().unwrap_or_default();
            if !tree.contains(agent) {
                continue;
            }
            let name = event.name.as_str();
            let approval = self.requests_only
                && (name.starts_with("approval.")
                    || matches!(
                        name,
                        "vault.asked" | "vault.ask_answered" | "vault.ask_joined"
                    ));
            requests |= approval;
            if let Some(runs) = runs.as_mut().filter(|_| name.starts_with("run.")) {
                runs.stale.get_or_insert_with(Instant::now);
            }
            let browser = self.requests_only && self.browser_of_its_tree(name, &event.data);
            browsers |= browser;
            let gauged = name == "agent.usage" && self.gauge(&event);
            if (TREE_EVENTS.contains(&name) && !gauged) || approval || browser {
                stale.get_or_insert_with(Instant::now);
            }
            if agent == self.shown
                && !self.requests_only
                && !self.send(SessionUpdate::Live(event.clone()))
            {
                return Ok(());
            }
        }
    }

    /// The runs of a launch's tree, followed ([`Followed`]): listed again once a run's event has
    /// been followed by a pause (`quiet`) or a second went by, the running ones' last lines read
    /// each second, and the output watched read when it changes or moved.
    fn read_runs(&self, conn: &mut Conn, runs: &mut Followed, quiet: bool) -> Result<(), String> {
        let now = Instant::now();
        let due = now >= runs.next;
        let listed = runs.stale.is_some() && (quiet || due);
        let going = due && runs.rows.iter().any(CommandRow::running);
        if listed {
            runs.stale = None;
            runs.rows = self.read_commands(conn)?;
        } else if going {
            self.read_going(conn, &mut runs.rows)?;
        }
        if listed || due {
            runs.next = now + COMMANDS_EVERY;
        }
        let watched = self.watched.lock().unwrap().clone();
        if watched != runs.output || ((listed || going) && watched.is_some()) {
            if let Some(run) = &watched {
                self.read_output(conn, run)?;
            }
            runs.output = watched;
        }
        Ok(())
    }

    /// The ghost this machine keeps of the session, sent as the session's own machine would
    /// have answered it: its tree, its waits, the runs of its tree, its conversation. The link to
    /// that machine then resumes its events after the ghost's last one, and reads no
    /// conversation again. A ghost that cannot be read, or holds no event yet, changes nothing:
    /// the session is read there.
    fn read_ghost(&self, ghost: &Ghosted, resume: &mut Resume) {
        let Ok(stream) = (ghost.local)() else {
            return;
        };
        let Ok(mut conn) = Conn::new(stream) else {
            return;
        };
        let kept = conn.ask(
            "remote.ghost",
            json!({"machine": ghost.machine, "session": self.root}),
        );
        let Ok(Ok(kept)) = kept else {
            return;
        };
        let Some(last) = kept["last"].as_u64() else {
            return;
        };
        let view = &kept["view"];
        let tree = tree_of(&view["tree"]);
        let ids: HashSet<String> = tree.iter().map(|agent| agent.id.clone()).collect();
        let requests = view["requests"]
            .as_array()
            .into_iter()
            .flatten()
            .map(Request::of)
            .collect();
        let asks = view["asks"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|ask| {
                ask["agent"]
                    .as_str()
                    .is_some_and(|agent| ids.contains(agent))
            })
            .map(|ask| VaultAsk::of(ask["ask"].as_u64().unwrap_or_default(), ask))
            .collect();
        let events: Vec<Event> = kept["events"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|event| serde_json::from_value(event.clone()).ok())
            .collect();
        let mut shown = Vec::new();
        if !tree.is_empty() {
            shown.push(SessionUpdate::Tree(tree));
        }
        shown.push(SessionUpdate::Requests(requests));
        shown.push(SessionUpdate::VaultAsks(asks));
        // The runs of its tree as they last were, which a ghost of before #1974 does not hold.
        if let Some(runs) = view["runs"].as_array() {
            shown.push(SessionUpdate::Commands(
                runs.iter().map(CommandRow::of).collect(),
            ));
        }
        let earlier = kept["more"] == true;
        shown.push(SessionUpdate::History { events, earlier });
        if self.send(SessionUpdate::Ghost(shown)) {
            resume.last = Some(last);
            resume.read = true;
        }
    }

    /// [`Link::read_history`], what a machine of before cannot give over the link (a page that
    /// holds an event larger than it) said as not read: the conversation opens without it, and
    /// goes on from here (#2217).
    fn history(&self, conn: &mut Conn, after: u64) -> Result<(Vec<Event>, bool), String> {
        match self.read_history(conn, after) {
            Err(why) if why.contains(PAST_A_LINK) => {
                self.said_of(EARLIER, Some(why));
                Ok((Vec::new(), false))
            }
            Ok(read) => {
                self.said_of(EARLIER, None);
                Ok(read)
            }
            Err(why) => Err(why),
        }
    }

    /// What could not be read, when it is asked again: the parts' names, none otherwise. The
    /// conversation's missing messages are read here, up to the last event followed.
    fn asked_again(&self, conn: &mut Conn, last: Option<u64>) -> Result<Vec<&'static str>, String> {
        if !self.again.swap(false, Ordering::SeqCst) {
            return Ok(Vec::new());
        }
        let parts: Vec<&'static str> = {
            let unread = self.unread.lock().unwrap();
            let waits = (unread.waiting > 0).then_some(REQUESTS);
            unread
                .parts
                .iter()
                .map(|(part, _)| *part)
                .chain(waits)
                .collect()
        };
        if parts.contains(&EARLIER)
            && let Some(last) = last
        {
            let (events, earlier) = self.history(conn, last)?;
            if !events.is_empty() {
                self.send(SessionUpdate::History { events, earlier });
            }
        }
        Ok(parts)
    }

    /// The last pages of the shown agent's events up to `after`, oldest first, as the daemon
    /// pages them; whether older ones remain.
    fn read_history(&self, conn: &mut Conn, after: u64) -> Result<(Vec<Event>, bool), String> {
        let mut events: Vec<Event> = Vec::new();
        let mut before = after.saturating_add(1);
        let mut earlier = false;
        for _ in 0..self.pages {
            let (page, more) = match read_page(conn, &self.shown, before) {
                // The pages read stay, though one before them cannot be.
                Err(why) if !events.is_empty() && why.contains(PAST_A_LINK) => {
                    earlier = true;
                    break;
                }
                read => read?,
            };
            earlier = more;
            before = page.first().map_or(before, |e| e.seq);
            events.splice(0..0, page);
            if !earlier {
                break;
            }
        }
        Ok((events, earlier))
    }

    /// The tree, sent; the ids of its agents, none when its machine could not answer it.
    fn read_tree(&self, conn: &mut Conn) -> Result<Option<HashSet<String>>, String> {
        let asked = json!({"agent": self.root});
        let Some(answer) = self.part(conn, AGENTS, "agent.tree", asked)? else {
            return Ok(None);
        };
        // An agent carries the most urgent mark under it, with the agent it is of.
        *self.asking.lock().unwrap() = answer["agents"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|entry| &entry["attention"])
            .filter(|attention| attention["why"] == "a request")
            .filter_map(|attention| attention["agent"].as_str().map(str::to_owned))
            .collect();
        let agents = tree_of(&answer["agents"]);
        let ids = agents.iter().map(|a| a.id.clone()).collect();
        *self.tree.lock().unwrap() = Some((Instant::now(), agents.clone()));
        self.send(SessionUpdate::Tree(agents));
        Ok(Some(ids))
    }

    /// Whether the context `event` reports (`agent.usage`, once a second for each agent that
    /// works) was moved on the tree as last read, which has nothing else to say of it (#2512). It
    /// is read again for an agent that was not merely in a turn, which that report may end, and
    /// once the tree is [`TREE_KEPT`] old.
    fn gauge(&self, event: &Event) -> bool {
        let mut tree = self.tree.lock().unwrap();
        let Some((read, agents)) = tree.as_mut() else {
            return false;
        };
        let agent = event.data["agent"].as_str().unwrap_or_default();
        let agent = agents.iter_mut().find(|known| known.id == agent);
        let used = event.data["used"].as_u64();
        let (Some(agent), Some(used)) = (agent, used) else {
            return false;
        };
        if read.elapsed() >= TREE_KEPT || agent.doing != IN_A_TURN {
            return false;
        }
        let size = event.data["size"].as_u64().filter(|size| *size > 0);
        // As the daemon counts it.
        let context = size.map(|size| used * 100 / size);
        if (agent.context, agent.context_tokens) != (context, Some(used)) {
            (agent.context, agent.context_tokens) = (context, Some(used));
            self.send(SessionUpdate::Tree(agents.clone()));
        }
        true
    }

    fn read_requests(&self, conn: &mut Conn, tree: &HashSet<String>) -> Result<(), String> {
        let asked = json!({"tree": self.root});
        let answer = self.part(conn, REQUESTS, "approval.list", asked)?;
        let unshown = self.unshown(answer.as_ref());
        self.tell_unread(|unread| unread.waiting = unshown);
        if let Some(answer) = answer {
            let requests = answer["requests"]
                .as_array()
                .into_iter()
                .flatten()
                .map(Request::of)
                .collect();
            self.send(SessionUpdate::Requests(requests));
        }
        // The requests for a vault entry wait for the user too; the daemon lists every open one.
        if let Some(answer) = self.whole(conn, VAULT_REQUESTS, "vault.asks", json!({}))? {
            let asks = answer["asks"]
                .as_array()
                .into_iter()
                .flatten()
                .filter(|ask| {
                    ask["agent"]
                        .as_str()
                        .is_some_and(|agent| tree.contains(agent))
                })
                .map(|ask| VaultAsk::of(ask["ask"].as_u64().unwrap_or_default(), ask))
                .collect();
            self.send(SessionUpdate::VaultAsks(asks));
        }
        Ok(())
    }

    /// How many requests wait for the user that `answer`, the list of the tree's, does not hold:
    /// none for a list given whole. A machine of before may leave one out for those decided
    /// before it, or refuse the list: its tree still says which agents ask (#2217).
    fn unshown(&self, answer: Option<&Value>) -> usize {
        let mut asking = self.asking.lock().unwrap().clone();
        let mut given = self.given.lock().unwrap();
        if let Some(answer) = answer {
            let listed = answer["requests"].as_array().into_iter().flatten();
            let listed: Vec<&str> = listed
                .filter(|request| request["state"] == "pending")
                .filter_map(|request| request["agent"].as_str())
                .collect();
            *given = listed.iter().map(|agent| (*agent).to_owned()).collect();
            if answer["more"] != true {
                return 0;
            }
            if let Some(waiting) = answer["waiting"].as_u64() {
                return (waiting as usize).saturating_sub(listed.len());
            }
        }
        // The cards the page was given before stay on it.
        asking.retain(|agent| !given.contains(agent));
        asking.len()
    }

    /// The commands of the session's tree, sent.
    fn read_commands(&self, conn: &mut Conn) -> Result<Vec<CommandRow>, String> {
        let asked = json!({"tree": self.root, "ended": true});
        let Some(answer) = self.part(conn, COMMANDS, "run.list", asked)? else {
            return Ok(Vec::new());
        };
        let rows: Vec<CommandRow> = answer["commands"]
            .as_array()
            .into_iter()
            .flatten()
            .map(CommandRow::of)
            .collect();
        self.send(SessionUpdate::Commands(rows.clone()));
        Ok(rows)
    }

    /// The last lines of the running commands of `rows`, as they go on: sent when one moved.
    fn read_going(&self, conn: &mut Conn, rows: &mut [CommandRow]) -> Result<(), String> {
        let mut moved = false;
        for row in rows.iter_mut().filter(|row| row.running()) {
            if let Ok(output) = conn.ask(
                "run.output",
                json!({"run": row.run, "tail": crate::runs::TAIL_LINES}),
            )? {
                moved |= row.follow(output["output"].as_str().unwrap_or_default());
            }
        }
        if moved {
            self.send(SessionUpdate::Commands(rows.to_vec()));
        }
        Ok(())
    }

    /// The subscriptions of the session's tree, sent; the sessions its followings follow, and
    /// every agent below them, whose requests the followings say too.
    fn read_subscriptions(&self, conn: &mut Conn) -> Result<HashSet<String>, String> {
        let asked = json!({"tree": self.root});
        let Some(answer) = self.whole(conn, SUBSCRIPTIONS, "subscription.list", asked)? else {
            return Ok(HashSet::new());
        };
        let listed = answer["subscriptions"]
            .as_array()
            .cloned()
            .unwrap_or_default();
        let sessions: HashSet<String> = listed
            .iter()
            .filter(|s| s["source"] == "session")
            .filter_map(|s| s["target"]["session"].as_str().map(str::to_owned))
            .collect();
        let rows = listed.iter().map(SubscriptionRow::of).collect();
        self.send(SessionUpdate::Subscriptions(rows));
        // A session that ended since is its own tree; its following goes with it.
        let mut followed = sessions.clone();
        for session in &sessions {
            if let Ok(tree) = conn.ask("agent.tree", json!({"agent": session}))? {
                let below = tree["agents"].as_array().into_iter().flatten();
                followed.extend(below.filter_map(|a| a["agent"]["id"].as_str().map(str::to_owned)));
            }
        }
        Ok(followed)
    }

    /// The leaves that name the session's root, sent.
    fn read_leaves(&self, conn: &mut Conn) -> Result<(), String> {
        let asked = json!({"session": self.root});
        let Some(answer) = self.part(conn, LEAVES, "leave.list", asked)? else {
            return Ok(());
        };
        let rows = answer["leaves"]
            .as_array()
            .into_iter()
            .flatten()
            .map(LeaveRow::of)
            .collect();
        self.send(SessionUpdate::Leaves(rows));
        Ok(())
    }

    /// The exceptions of the session's tree, its root's and its sub-agents', sent.
    fn read_exceptions(&self, conn: &mut Conn) -> Result<(), String> {
        let asked = json!({"session": self.root, "tree": true});
        let Some(answer) = self.part(conn, EXCEPTIONS, "exception.list", asked)? else {
            return Ok(());
        };
        let rows = answer["exceptions"]
            .as_array()
            .into_iter()
            .flatten()
            .map(ExceptionRow::of)
            .collect();
        self.send(SessionUpdate::Exceptions(rows));
        Ok(())
    }

    /// Whether the event `name` is a browser of the session's agents that opened, changed or
    /// closed: it names their roots.
    fn browser_of_its_tree(&self, name: &str, data: &Value) -> bool {
        name == "connection.browser"
            && data["roots"]
                .as_array()
                .is_some_and(|roots| roots.iter().any(|root| root == self.root.as_str()))
    }

    /// The browsers the session's agents drive, sent. A daemon whose Connections are off answers
    /// none, which is no error of the connection.
    /// A bot's tasks, sent; the ids of the sessions attached to them.
    fn read_tasks(&self, conn: &mut Conn) -> Result<HashSet<String>, String> {
        let tasks = match conn.ask("bot.tasks", json!({"bot": self.root}))? {
            Ok(answer) => crate::bot_tasks::Tasks::of(&answer),
            Err(_) => return Ok(HashSet::new()),
        };
        let attached = tasks
            .open
            .iter()
            .chain(&tasks.history)
            .flat_map(|task| task.sessions.iter().map(|session| session.id.clone()))
            .collect();
        self.send(SessionUpdate::BotTasks(tasks));
        Ok(attached)
    }

    /// What a bot listens to, sent. A machine of before knows none of it: its page has no such
    /// section.
    fn read_listens(&self, conn: &mut Conn) -> Result<(), String> {
        if let Ok(answer) = conn.ask("bot.listens", json!({"bot": self.root}))? {
            let listens = crate::listens::Listens::of(&answer);
            self.send(SessionUpdate::BotListens(listens));
        }
        Ok(())
    }

    /// What is coming for a bot, sent; whether some of it came late, which it is at now. A machine of
    /// before knows none of it, as above.
    fn read_coming(&self, conn: &mut Conn) -> Result<bool, String> {
        let Ok(answer) = conn.ask("bot.coming", json!({"bot": self.root}))? else {
            return Ok(false);
        };
        let coming = crate::coming::Coming::of(&answer);
        let late = coming.rows.iter().any(|row| row.late);
        self.send(SessionUpdate::BotComing(coming));
        Ok(late)
    }

    fn read_browsers(&self, conn: &mut Conn) -> Result<(), String> {
        let cards = match conn.ask("connection.browsers", json!({"tree": self.root}))? {
            Ok(answer) => answer["browsers"]
                .as_array()
                .into_iter()
                .flatten()
                .map(BrowserCard::of)
                .collect(),
            Err(_) => Vec::new(),
        };
        self.send(SessionUpdate::Browsers(cards));
        Ok(())
    }

    /// The output of the command watched, sent. A command the daemon no longer knows is not an
    /// error of the connection.
    fn read_output(&self, conn: &mut Conn, run: &str) -> Result<(), String> {
        if let Ok(output) = conn.ask("run.output", json!({"run": run}))? {
            self.send(SessionUpdate::CommandOutput(Box::new(CommandOutput::of(
                &output,
            ))));
        }
        Ok(())
    }

    /// The place's facts, in parts, each sent when it is read: what git knows first (with the
    /// forge's part and the ticket's marked pending unless `known` holds them from an earlier
    /// read, which stay shown while they are asked again), then the forge's part, then the
    /// ticket's. `known` keeps the ticket for [`TICKET_FRESH`].
    fn read_place(&self, conn: &mut Conn, known: &mut Known) -> Result<(), String> {
        // A bot is of no project: its page has no place to ask for.
        if self.place.project.is_empty() {
            self.send(SessionUpdate::Place(None));
            return Ok(());
        }
        let Some(name) = &self.place.workspace else {
            let Ok(shown) = conn.ask("project.show", json!({"name": self.place.project}))? else {
                self.send(SessionUpdate::Place(None));
                return Ok(());
            };
            let facts = PlaceFacts {
                repositories: shown["repositories"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .map(|r| {
                        (
                            r["path"].as_str().unwrap_or_default().to_owned(),
                            RepositoryFacts::Branch(r["branch"].as_str().map(str::to_owned)),
                        )
                    })
                    .collect(),
                ..PlaceFacts::default()
            };
            self.send(SessionUpdate::Place(Some(Box::new(facts))));
            return Ok(());
        };
        let shown = conn.ask(
            "workspace.show",
            json!({"project": self.place.project, "name": name}),
        )?;
        // A workspace removed under the session: it has no facts, the link goes on.
        let Ok(shown) = shown else {
            self.send(SessionUpdate::Place(None));
            return Ok(());
        };
        let mut bases: Vec<String> = Vec::new();
        let mut repositories = Vec::new();
        for repository in shown["repositories"].as_array().into_iter().flatten() {
            let base = repository["base"]["branch"]
                .as_str()
                .unwrap_or_default()
                .to_owned();
            if !bases.contains(&base) {
                bases.push(base);
            }
            let changes = &repository["changes"];
            let changes = (!changes.is_null()).then(|| Changes {
                added: changes["added"].as_u64().unwrap_or(0),
                removed: changes["removed"].as_u64().unwrap_or(0),
                capped: changes["capped"] == true,
            });
            repositories.push((
                repository["path"].as_str().unwrap_or_default().to_owned(),
                RepositoryFacts::Changes(changes),
            ));
        }
        let linked = shown["ticket"].as_str();
        if known
            .ticket
            .as_ref()
            .is_some_and(|(kept, _)| Some(kept.reference.as_str()) != linked)
        {
            known.ticket = None;
        }
        let ticket_stale = linked.is_some()
            && known
                .ticket
                .as_ref()
                .is_none_or(|(_, at)| at.elapsed() > TICKET_FRESH);
        let forge = known.forge.clone().unwrap_or_default();
        let facts = PlaceFacts {
            forges: forge.forges,
            ticket: known.ticket.as_ref().map(|(facts, _)| facts.clone()),
            statuses: RepositoryStatus::of_workspace(&shown),
            repositories,
            branch: shown["branch"].as_str().map(str::to_owned),
            folder: shown["folder"].as_str().map(str::to_owned),
            bases,
            pulls: forge.pulls,
            forge_problem: forge.problem,
            forge_pending: known.forge.is_none(),
            ticket_pending: linked.is_some() && known.ticket.is_none(),
            teardown: serde_json::from_value::<Vec<flottille_core::workspace::Teardown>>(
                shown["teardown"].clone(),
            )
            .map(|steps| crate::teardown::TeardownBox::of(&steps))
            .unwrap_or_default(),
            waits_for_disk: shown["waits_for_disk"] == true,
        };
        if !self.send(SessionUpdate::Place(Some(Box::new(facts)))) {
            return Ok(());
        }
        // Watched for as long as this connection lasts: the daemon reads the forges again about
        // once a minute, and says when they changed.
        let answer = conn.ask(
            "workspace.forge",
            json!({"project": self.place.project, "name": name, "watch": true}),
        )?;
        let part = ForgeFacts::of(answer.as_ref().ok());
        known.forge = Some(part.clone());
        self.send(SessionUpdate::PlaceForge(part));
        if ticket_stale {
            let read = conn
                .ask(
                    "workspace.ticket",
                    json!({"project": self.place.project, "name": name}),
                )?
                .ok()
                .and_then(|read| ticket_facts(&read))
                .or_else(|| {
                    linked.map(|reference| TicketFacts {
                        reference: reference.to_owned(),
                        state: None,
                        title: None,
                        url: None,
                        problem: Some("the ticket could not be read".into()),
                    })
                });
            known.ticket = read.clone().map(|facts| (facts, Instant::now()));
            self.send(SessionUpdate::PlaceTicket(read));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_ask_answered_touches_the_following_of_a_session_that_only_joined_it() {
        let followed = HashSet::from(["led".to_owned()]);
        let answered = json!({"agent": "asker", "ask": 7, "joined": ["led"]});
        assert!(request_of_a_followed(
            "vault.ask_answered",
            &answered,
            &followed
        ));
        let elsewhere = json!({"agent": "asker", "ask": 7, "joined": ["other"]});
        assert!(!request_of_a_followed(
            "vault.ask_answered",
            &elsewhere,
            &followed
        ));
        let own = json!({"agent": "led", "ask": 7});
        assert!(request_of_a_followed("vault.ask_answered", &own, &followed));
    }

    #[test]
    fn a_request_of_an_agent_below_a_followed_session_touches_the_following_and_no_other() {
        let followed = HashSet::from(["led".to_owned(), "child".to_owned()]);
        let child = json!({"agent": "child", "number": 3, "held_by": "user"});
        assert!(request_of_a_followed(
            "approval.forwarded",
            &child,
            &followed
        ));
        assert!(request_of_a_followed("approval.decided", &child, &followed));
        let unrelated = json!({"agent": "elsewhere", "number": 4, "held_by": "user"});
        assert!(!request_of_a_followed(
            "approval.forwarded",
            &unrelated,
            &followed
        ));
        assert!(!request_of_a_followed(
            "agent.turn_ended",
            &child,
            &followed
        ));
    }
}
