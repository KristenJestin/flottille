//! The tree (`docs/design.md` §5, `docs/agents.md` "The tree"): agents launched by agents, the
//! tools that launch, read, write to and stop them, and what their parent is told.
//!
//! A child belongs to its parent: only its parent writes to it and answers what it asks, and the
//! parent is told everything that matters as deliveries (`deliveries`). Stopping an agent stops
//! its tree, deepest first.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use flottille_core::agent::{Agent, AgentState, GateMode};
use flottille_core::approval::{self, Decision, Request, Seen};
use flottille_core::protocol::{AgentTrees, Event};
use flottille_core::question;
use flottille_core::secrets;
use flottille_core::store::{AgentChange, Store, now_ms};
use flottille_core::subscription::Subscription;
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::sync::broadcast::error::RecvError;

use crate::agents::{self, DEPTH_LIMIT, New, Order};
use crate::approvals;
use crate::bot_models::Chosen;
use crate::daemon::Daemon;
use crate::deliveries;
use crate::git::{self, Class};
use crate::mcp::{Grant, Outcome, arguments};
use crate::place::Place;
use crate::projects::{self, Failure};
use crate::providers;
use crate::roles;
use crate::workspaces;

/// The tree's tools, served with the others.
pub const TOOLS: [&str; 11] = [
    "agent_launch",
    "agent_send",
    "agent_status",
    "agent_stop",
    "report",
    "ask",
    "ask_user",
    "ask_parent",
    "approval_answer",
    "session_send",
    "session_read",
];

/// What `agent_status` shows of a conversation at once, at most, in characters: under the result
/// limit, with room for the notes pinned on it.
const READ_PAGE: usize = 30_000;
/// What a line of a conversation keeps of a text.
pub(crate) const LINE_CHARS: usize = 2_000;
/// The last messages `agent_status` and a parent's deliveries show of a child.
const LAST_MESSAGES: usize = 3;
const MESSAGE_CHARS: usize = 600;
/// What the last message of a bot's agent that ended without a report keeps, in characters: it is
/// what the bot has of its work, as a report is.
const LAST_WORDS_CHARS: usize = 40_000;
/// What a report holds at most, in characters: it rides whole as a note on its parent's results.
pub(crate) const REPORT_CHARS: usize = 10_000;
/// A reported child still in its turn this long after is stopped.
const REPORT_GRACE_MS: u64 = 2 * 60 * 1000;

/// `pinned`, what the call's card held it to (`actions::Card::pin`).
pub async fn call(
    daemon: &Arc<Daemon>,
    grant: &Arc<Grant>,
    tool: &str,
    args: Value,
    pinned: &[String],
) -> Outcome {
    let caller = match daemon.read(|store| store.agent(&grant.agent)) {
        Ok(Some(caller)) => caller,
        Ok(None) => return Outcome::Failed(format!("there is no agent {}", grant.agent)),
        Err(error) => return Outcome::Failed(error.to_string()),
    };
    // A session it started on another machine is reached through its daemon.
    if let Some(outcome) = crate::across::call(daemon, &caller, &grant.place, tool, &args).await {
        return outcome;
    }
    let done = match tool {
        "agent_launch" => launch(daemon, &caller, args, pinned).await,
        "agent_send" => send(daemon, &caller, args).await,
        "agent_status" => status(daemon, grant, &caller, args).await,
        "agent_stop" => stop(daemon, &caller, args),
        "report" => report(daemon, grant, &caller, args).await,
        // The two names `ask` replaced stay answered for one release, routed as `ask` is.
        "ask" | "ask_user" | "ask_parent" => ask(daemon, grant, &caller, tool, args),
        "approval_answer" => answer(daemon, &caller, args),
        "session_send" => session_send(daemon, &caller, args),
        "session_read" => Ok(crate::session_read::read(daemon, grant, args).await),
        other => Err(Outcome::Failed(format!("{other} is not served"))),
    };
    done.unwrap_or_else(|outcome| outcome)
}

type Done = Result<Outcome, Outcome>;

fn refused(text: impl Into<String>) -> Outcome {
    Outcome::Refused(text.into())
}

fn failed(error: impl std::fmt::Display) -> Outcome {
    Outcome::Failed(error.to_string())
}

/// How an agent is named to another: its title and its id.
pub fn named(agent: &Agent) -> String {
    if let Some(named) = crate::across::stand_in_name(agent) {
        return named;
    }
    match &agent.title {
        Some(title) => format!("\"{title}\" (agent {})", agent.id),
        None => format!("agent {}", agent.id),
    }
}

/// How a session hears of an agent that writes to it or started it: a bot by its name alone, as
/// one names a colleague (`Ada`), never by an id (#2113); any other agent as [`named`].
pub fn sender_named(daemon: &Daemon, agent: &Agent) -> String {
    crate::bot_sessions::bot_named(daemon, &agent.id).unwrap_or_else(|| named(agent))
}

pub use flottille_protocol::words::SESSION_WROTE;

/// How a session hears of a session that writes to it: as a session, so that it never takes it
/// for the user or for a bot (`the session "Login" (agent …)`, `the session (agent …)`).
fn session_named(agent: &Agent) -> String {
    let named = named(agent);
    match named.starts_with('"') {
        true => format!("the session {named}"),
        false => format!("the session ({named})"),
    }
}

/// Whether the bot `writer` leads `session`: the session works for it, and its `ask` and `report`
/// reach it.
fn leads_as_bot(session: &Agent, writer: &str) -> bool {
    session.led && session.launched_by.as_deref() == Some(writer)
}

/// The line a session that does not work for the bot `name` (`writer`) gets under the bot's first
/// message to it: who the bot is, so that it says "Ada sent me…", not "the session Ada", and how
/// an answer reaches a bot that is not written to and that this session does not wake. Told once:
/// a session an earlier message already told, whatever its sender's id then, is not told again.
fn who_the_bot_is(daemon: &Daemon, session: &Agent, writer: &str, name: &str) -> String {
    if leads_as_bot(session, writer) {
        return String::new();
    }
    // The line whole, at the end of a message: "Release Bot" told is not "Bot" told.
    let line = format!("\n\n{}", flottille_protocol::words::who_the_bot_is(name));
    let told = daemon
        .read(|store| store.last_deliveries_of(&session.id, "session", 10_000))
        .is_ok_and(|written| written.iter().any(|d| d.body.ends_with(&line)));
    match told {
        true => String::new(),
        false => line,
    }
}

/// One of the caller's children, or the refusal.
fn child_of(daemon: &Daemon, caller: &Agent, id: &str) -> Result<Agent, Outcome> {
    match daemon.read(|store| store.agent(id)) {
        Ok(Some(agent))
            if crate::across::parent_of(daemon, &agent).as_deref() == Some(caller.id.as_str())
                && !crate::extensions::hidden(daemon, &caller.id, &agent.id) =>
        {
            Ok(agent)
        }
        Ok(_) => Err(not_a_child(daemon, caller, id)),
        Err(error) => Err(failed(error)),
    }
}

/// The refusal of an id that is no child of the caller's: where it finds them, which for a bot,
/// without `agent_status`, is what `agent_launch` answered.
fn not_a_child(daemon: &Daemon, caller: &Agent, id: &str) -> Outcome {
    let why = match crate::bots::acts_as_bot(daemon, &caller.id) {
        true => format!(
            "refused: {id} is not one of your agents: give the id agent_launch answered with"
        ),
        false => format!("refused: {id} is not one of your helpers: agent_status lists them"),
    };
    refused(match crate::extensions::stops_with(daemon, caller, id) {
        Some(how) => format!("{why}. {how}"),
        None => why,
    })
}

// Launching.

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Launch {
    title: String,
    brief: String,
    provider: Option<String>,
    model: Option<String>,
    effort: Option<String>,
    /// The account of its program it runs on, on the machine it runs on (`accounts::for_launch`):
    /// the usual one when left out.
    account: Option<String>,
    role: Option<String>,
    workspace: Option<String>,
    new_workspace: Option<String>,
    repositories: Option<Vec<String>>,
    /// With `new_workspace`: its branch, `<branch prefix>/<name>` when left out; an existing one
    /// is resumed, as `workspace create` does.
    branch: Option<String>,
    /// With `new_workspace` or `machine`: where the session starts, one for every repository of
    /// its workspace or each by its path, never left out (`starts::chosen`).
    base: Option<workspaces::BaseChoice>,
    /// With `new_workspace`: the labels of the setup steps it runs, those checked by default when
    /// left out, as `workspace create` takes them.
    steps: Option<Vec<String>>,
    /// Which agent the launch starts (`docs/tools.md`, "The tree's tools"): never guessed.
    kind: Option<LaunchKind>,
    /// With `led` or `handed`: the registered project the session is started in, the caller's
    /// when left out (`docs/tools.md`, "Sessions an agent starts").
    project: Option<String>,
    /// Another of the user's machines, a runner, to start it on, in a copy of the caller's place
    /// (`docs/remote.md`, "Starting a session on another machine"); this one when left out.
    machine: Option<String>,
    /// A bot's: the task the session serves, which it is attached to (`docs/bots.md`, "Its
    /// tasks").
    task: Option<u64>,
    /// How the machine of the bot that launches names it, in a project only this machine has
    /// (`across::Named`): written by that machine's daemon, never an agent's.
    launch: Option<crate::across::Named>,
}

/// What `agent_launch` starts: a child in the caller's place, a session the caller leads, or a
/// session it hands to the user (`docs/tools.md`, "Sessions an agent starts").
#[derive(Deserialize, Clone, Copy, PartialEq, Eq, Debug)]
#[serde(rename_all = "snake_case")]
pub enum LaunchKind {
    Child,
    Led,
    Handed,
}

/// What each kind does, as a refusal names them.
const KINDS: &str = "helper: a part of your own task, in your place, that you direct and that \
    gives you its answer and goes; session: your child session, an autonomous job of its own (its \
    own workspace or main), a real session the user sees and may talk to, which asks you its \
    questions and wakes you at each end of its turns";

/// What a launch without `kind` is told.
fn kind_required() -> String {
    format!("refused: kind is required: say which agent you start. {KINDS}")
}

/// What a launch still using `root` or `follow` is told: there is no silent mapping.
fn root_and_follow_gone(field: &str) -> String {
    format!(
        "refused: {field} is no longer taken: kind says which agent you start, instead of root \
         and follow. {KINDS}"
    )
}

/// Whether the arguments of `agent_launch` start a session (`led` or `handed`) rather than a
/// child.
pub fn starts_session(args: &Value) -> bool {
    matches!(args["kind"].as_str(), Some("led" | "handed"))
}

/// Where a child works: an existing workspace, a new one, or its parent's place. The workspace
/// fields are plain and optional, and a mix of them is refused with the field to use.
enum WorkspaceChoice {
    Own,
    Existing(String),
    New {
        name: String,
        repositories: Option<Vec<String>>,
        branch: Option<String>,
        steps: Option<Vec<String>>,
    },
}

/// What a child is told when it would work in another place than its parent's: a workspace is a
/// session's (`docs/tools.md`, "Sessions an agent starts").
pub const CHILD_PLACES: &str = "refused: a helper works where you work: workspace and \
    new_workspace are for a session, which works there on its own, agent_launch {\"kind\": \
    \"session\", \"title\": \"Fix login\", \"brief\": \"...\", \"workspace\": \"login\"} (or \
    \"new_workspace\": \"login\", \"base\": \"base branch\"), judged; leave them out for a helper \
    in your own place";

/// Whether `name`, given as the workspace of a session for the user, is the project folder:
/// `main`, unless the project holds a workspace of that name, made before it was reserved, which
/// keeps it (`docs/workspaces.md`, "Main").
pub fn names_main(daemon: &Daemon, project: &str, name: &str) -> bool {
    name == flottille_core::workspace::MAIN
        && daemon
            .read(|store| store.workspace(project, name))
            .is_ok_and(|workspace| workspace.is_none())
}

/// The refusals of a launch that need nothing looked up but the caller's place: checked before
/// the gate is asked, and again when the launch is performed.
pub fn launch_refusal(project: &str, workspace: Option<&str>, args: &Value) -> Result<(), Outcome> {
    let asked = Launch::of(args.clone())?;
    asked.elsewhere_refusal(project)?;
    asked.machine_refusal()?;
    asked.place(workspace).map(|_| ())
}

/// The other project a launch starts its session in, when it names one that is not the caller's
/// (`docs/tools.md`, "Sessions an agent starts"): held for the user in every mode.
pub fn launched_elsewhere<'a>(caller_project: &str, args: &'a Value) -> Option<&'a str> {
    args["project"]
        .as_str()
        .map(str::trim)
        .filter(|project| !project.is_empty() && *project != caller_project)
}

/// The mode of a session an agent starts in another project: the mode that project gives a new
/// session, never above the caller's tree's (`docs/design.md` §7.1). A project gives a new
/// session Auto; Full is the user's choice for one tree, never carried to another project.
pub fn mode_elsewhere(caller: GateMode) -> GateMode {
    match caller {
        GateMode::Ask => GateMode::Ask,
        GateMode::Auto | GateMode::Full => GateMode::default(),
    }
}

/// The arguments of `agent_launch` of the bot `caller` as they are sent to the machine that has
/// the project it names: what this machine alone knows of the bot made explicit, its provider, the
/// models of its settings and what its task's last session left. Arguments that do not fit are
/// sent as they are: that machine refuses them as this one would.
pub(crate) fn launch_sent(daemon: &Daemon, caller: &Agent, args: &Value) -> Value {
    let mut args = args.clone();
    let Ok(mut asked) = Launch::of(args.clone()) else {
        return args;
    };
    asked.completed(daemon, caller);
    args["brief"] = asked.brief.into();
    args["provider"] = asked
        .provider
        .unwrap_or_else(|| caller.provider.clone())
        .into();
    if let Some(model) = asked.model {
        args["model"] = model.into();
    }
    if let Some(effort) = asked.effort {
        args["effort"] = effort.into();
    }
    args
}

/// The account the launch `args` of `caller` names, for its card, as the user sees it; or the refusal
/// of one that cannot be taken here, or of a `provider` that is none, before anything is asked.
pub(crate) fn account_named(
    daemon: &Daemon,
    caller: &Agent,
    args: &Value,
) -> Result<Option<String>, Outcome> {
    let mut asked = Launch::of(args.clone())?;
    // Judged on the machine it runs on.
    let provider = asked.provider.as_deref();
    let unknown = provider.is_some_and(|name| providers::get(name).is_none());
    if asked.machine.is_some() || (asked.account().is_none() && !unknown) {
        return Ok(None);
    }
    if crate::bots::of_record(daemon, &caller.id).is_some() {
        asked.completed(daemon, caller);
    }
    let project = asked.project.as_deref().map(str::trim);
    let project = project.filter(|project| !project.is_empty());
    // One that is not there is refused by the launch itself.
    let Ok(project) = projects::load_project(daemon, project.unwrap_or(&caller.project)) else {
        return Ok(None);
    };
    Ok(asked.runs(daemon, caller, &project)?.on)
}

impl Launch {
    /// The account it names, if it does.
    fn account(&self) -> Option<&str> {
        let account = self.account.as_deref().map(str::trim);
        account.filter(|account| !account.is_empty())
    }

    /// What it runs on here, in `project`: a launch of an agent of this machine, or of a bot of
    /// another one, stood in for here, whose machine says what the user chose for it.
    fn runs(
        &self,
        daemon: &Daemon,
        caller: &Agent,
        project: &flottille_core::project::Project,
    ) -> Result<crate::accounts::Runs, Outcome> {
        // A child runs on its parent's provider unless it names another.
        let provider = self.provider.as_ref().unwrap_or(&caller.provider);
        if let Some(model) = &self.model
            && let Some(why) = crate::named_models::refusal(daemon, provider, model)
        {
            return Err(refused(format!("refused: {why}")));
        }
        let on = providers::Asked {
            provider: Some(provider.clone()),
            model: self.model.clone(),
            effort: self.effort.clone(),
        };
        let follows = match (&self.launch, crate::across::is_stand_in(&caller.id)) {
            (Some(launch), _) => launch.follows.clone(),
            (None, true) => Default::default(),
            (None, false) => crate::accounts::followed_here(daemon, caller),
        };
        let runs = crate::accounts::for_launch(daemon, project, on, &follows, self.account())
            .map_err(|why| refused(format!("refused: {why}")))?;
        // One of this machine on the same program runs on that very account: it is signed in,
        // whatever its files show.
        let there = crate::across::is_stand_in(&caller.id);
        let proven = !there && *provider == caller.provider;
        if self.account().is_none()
            && !proven
            && let Some(why) = crate::accounts::default_signed_out(daemon, provider, &runs)
        {
            return Err(refused(format!("refused: {why}")));
        }
        Ok(runs)
    }

    /// What a launch of the bot `caller` of this machine leaves out, from its task and its
    /// settings.
    fn completed(&mut self, daemon: &Daemon, caller: &Agent) {
        // A task taken up again: the new session is given what the one stopped left (#2077).
        if let Some(task) = self.task {
            self.brief = crate::bot_handoff::brief(daemon, task, &self.brief);
        }
        // A bot's sessions run on the model its settings give them, on the provider they name, its
        // own when they name none, unless the launch names one. Its own agents on its helpers'
        // model, else the smallest of that provider when this machine's offers it.
        // Once the user gave it a list, it runs on a line of it, or on the other they allowed.
        let named = (
            self.provider.as_deref(),
            self.model.as_deref(),
            self.effort.as_deref(),
        );
        match crate::bot_models::launched_on(daemon, &caller.id, self.session(), named) {
            Chosen::Line(line) => {
                self.provider = line.provider;
                self.model = Some(line.model);
                self.effort = line.effort;
                return;
            }
            Chosen::Other(provider, _) => {
                self.provider = Some(provider);
                return;
            }
            Chosen::Any => {}
        }
        if self.provider.is_some() {
            return;
        }
        let Some(chosen) = crate::bots::launches_on(daemon, caller, self.session()) else {
            return;
        };
        self.provider = chosen.0;
        // A model named alone is one of the provider the user chose for what it launches: the model
        // and the effort they chose there go with one another.
        if self.model.is_some() {
            return;
        }
        self.model = chosen.1;
        if self.effort.is_none() {
            self.effort = chosen.2;
        }
    }

    /// The arguments of a launch, its kind named: `root` and `follow`, which it replaced, are
    /// refused before the arguments are read, so that the refusal names `kind`.
    fn of(args: Value) -> Result<Launch, Outcome> {
        if let Some(field) = ["root", "follow"].into_iter().find(|f| !args[*f].is_null()) {
            return Err(refused(root_and_follow_gone(field)));
        }
        let asked: Launch = arguments("agent_launch", args)?;
        if asked.kind.is_none() {
            return Err(refused(kind_required()));
        }
        Ok(asked)
    }

    fn kind(&self) -> LaunchKind {
        self.kind.unwrap_or(LaunchKind::Child)
    }

    /// A child works in its parent's project: only a session is started in another.
    fn elsewhere_refusal(&self, caller_project: &str) -> Result<(), Outcome> {
        let elsewhere = self
            .project
            .as_deref()
            .map(str::trim)
            .filter(|project| !project.is_empty() && *project != caller_project);
        match elsewhere {
            Some(project) if !self.session() => Err(refused(format!(
                "refused: a helper works in your project, never in another: project {project} is \
                 for a session there, agent_launch {{\"kind\": \"session\", \"project\": \
                 \"{project}\", \"title\": \"...\", \"brief\": \"...\"}}, held for the user"
            ))),
            _ => Ok(()),
        }
    }

    /// On another machine, the agent works in a new workspace there: a child in a copy of its
    /// parent's place, a session from where `base` says. No other place is taken with `machine`.
    fn machine_refusal(&self) -> Result<(), Outcome> {
        if self.machine.is_none() {
            return Ok(());
        }
        let given = [
            ("workspace", self.workspace.is_some()),
            ("new_workspace", self.new_workspace.is_some()),
            ("repositories", self.repositories.is_some()),
            ("branch", self.branch.is_some() && !self.session()),
            ("base", self.base.is_some() && !self.session()),
            ("steps", self.steps.is_some()),
            ("project", self.project.is_some()),
        ];
        let from = match self.session() {
            true => "whose start base says, and whose branch branch names",
            false => "a copy of your place (your branch and your uncommitted changes)",
        };
        match given.iter().find(|(_, given)| *given) {
            Some((field, _)) => Err(refused(format!(
                "refused: {field} is not taken with machine: the agent works there in a new \
                 workspace, {from}: drop {field}"
            ))),
            None => Ok(()),
        }
    }

    /// Whether it starts a session rather than a child.
    fn session(&self) -> bool {
        self.kind() != LaunchKind::Child
    }

    /// Where the agent launched works: a session anywhere, a child only in its parent's place,
    /// which it may name.
    fn place(&self, own: Option<&str>) -> Result<WorkspaceChoice, Outcome> {
        match self.workspace_choice()? {
            WorkspaceChoice::Existing(name) if !self.session() && own == Some(name.as_str()) => {
                Ok(WorkspaceChoice::Own)
            }
            WorkspaceChoice::Existing(_) | WorkspaceChoice::New { .. } if !self.session() => {
                Err(refused(CHILD_PLACES))
            }
            choice => Ok(choice),
        }
    }

    fn workspace_choice(&self) -> Result<WorkspaceChoice, Outcome> {
        if self.new_workspace.is_none()
            && self.machine.is_none()
            && let Some(field) = [
                ("branch", self.branch.is_some()),
                ("base", self.base.is_some()),
                ("steps", self.steps.is_some()),
            ]
            .iter()
            .find_map(|(field, given)| given.then_some(field))
        {
            return Err(refused(format!(
                "refused: {field} goes with new_workspace, the name of the workspace to make on \
                 it: add it, or drop {field}"
            )));
        }
        match (&self.workspace, &self.new_workspace, &self.repositories) {
            (Some(_), Some(_), _) => Err(refused(
                "refused: workspace and new_workspace are exclusive: workspace names an existing \
                 workspace, new_workspace the name of one to make; leave both out for your own \
                 place",
            )),
            (Some(_), None, Some(_)) => Err(refused(
                "refused: repositories goes with new_workspace, which makes a workspace; \
                 workspace names one that exists: drop repositories, or use new_workspace",
            )),
            (None, None, Some(_)) => Err(refused(
                "refused: repositories goes with new_workspace, the name of the workspace to \
                 make: add it, or drop repositories to work in your own place",
            )),
            (Some(name), None, None) => Ok(WorkspaceChoice::Existing(name.clone())),
            (None, Some(name), repositories) => Ok(WorkspaceChoice::New {
                name: name.clone(),
                repositories: repositories.clone(),
                branch: self.branch.clone(),
                steps: self.steps.clone(),
            }),
            (None, None, None) => Ok(WorkspaceChoice::Own),
        }
    }
}

async fn launch(daemon: &Arc<Daemon>, caller: &Agent, args: Value, pinned: &[String]) -> Done {
    let asked = Launch::of(args.clone())?;
    let session = asked.session();
    // Checked again here, as the request was: only a root starts a root. A child an agent of
    // another machine launched has no parent here, and is a child: its depth says it.
    if session && (caller.parent_here().is_some() || caller.depth > 0) {
        return Err(refused(crate::actions::CHILD_ROOTS));
    }
    let kind = asked.kind();
    let led = kind == LaunchKind::Led;
    let by_bot = crate::bots::acts_as_bot(daemon, &caller.id);
    // A bot of another machine, stood in for here, launches in a project of this one: its machine
    // completed the launch, and holds its task and its following.
    let there = crate::across::is_stand_in(&caller.id);
    // A bot's child is one of its agents, a short read (`docs/bots.md`, "Its agents").
    let bot_child = by_bot && !session;
    if asked.task.is_some() && !by_bot {
        return Err(refused(
            "refused: task names a bot's task: a session launches without one",
        ));
    }
    if asked.task.is_some() && bot_child {
        return Err(refused(
            "refused: task goes with a session: an agent of yours serves none",
        ));
    }
    if bot_child && asked.role.is_some() {
        return Err(refused(
            "refused: role is not taken for an agent of yours: it reads, and reports to you",
        ));
    }
    let task = asked.task.filter(|_| by_bot);
    let mut asked = asked;
    if by_bot && !there {
        asked.completed(daemon, caller);
    }
    // A bot has no project of its own: its agent reads in the one of its scope it names, which
    // its scope checked.
    if !bot_child {
        asked.elsewhere_refusal(&caller.project)?;
    }
    let elsewhere = asked
        .project
        .as_deref()
        .map(str::trim)
        .filter(|project| !project.is_empty() && *project != caller.project)
        .map(str::to_owned);
    let choice = asked.place(caller.workspace.as_deref())?;
    if !session && caller.depth + 1 > DEPTH_LIMIT {
        return Err(refused(format!(
            "refused: this agent is at the depth limit ({DEPTH_LIMIT}): it cannot launch helpers; \
             do the work yourself"
        )));
    }
    if asked.title.trim().is_empty() || asked.brief.trim().is_empty() {
        return Err(refused(
            "refused: a helper needs a title and a brief: the brief is all it will know",
        ));
    }
    if bot_child && asked.title.trim().contains('\n') {
        return Err(refused(
            "refused: title is its short name, one line: \"Read the open pull requests\"",
        ));
    }
    // A session for the user is made as the window makes one: a lead by default.
    let role = match session {
        true => roles::LEAD,
        false => roles::WORKER,
    };
    let role = match bot_child {
        true => Some(&roles::BOT_CHILD),
        false => roles::role(asked.role.as_deref().unwrap_or(role)),
    };
    let role = role.ok_or_else(|| {
        refused(format!(
            "refused: there is no role {}: the roles are lead and worker",
            asked.role.as_deref().unwrap_or_default()
        ))
    })?;
    // A bot has no place of its own to copy: on another machine, its session works in a copy of
    // the main checkout of the project it names (`docs/bots.md`, "The sessions it launches").
    let copied = match (&asked.machine, crate::bots::is_bot(daemon, &caller.id)) {
        (Some(_), true) => asked
            .project
            .take()
            .map(|project| project.trim().to_owned()),
        _ => None,
    };
    asked.machine_refusal()?;
    let own = (caller.project.as_str(), caller.workspace.as_deref());
    let starts = crate::starts::chosen(daemon, &caller.id, own, &args).await?;
    if let Some(machine) = &asked.machine {
        let account = asked.account().map(str::to_owned);
        let remote = crate::launches::Asked {
            kind: asked.kind(),
            title: asked.title.trim().to_owned(),
            brief: asked.brief.clone(),
            provider: asked.provider.unwrap_or_else(|| caller.provider.clone()),
            model: asked.model.clone(),
            effort: asked.effort.clone(),
            account,
            role: role.name.to_owned(),
            task,
            starts,
        };
        let project = copied.as_deref().unwrap_or(&caller.project);
        return crate::launches::launch(daemon, caller, project, machine, remote).await;
    }
    let project = match &elsewhere {
        Some(name) => projects::load_project(daemon, name)
            .map_err(|f| refused(format!("refused: {}", f.message)))?,
        None => projects::load_project(daemon, &caller.project).map_err(|f| failed(f.message))?,
    };
    let runs = asked.runs(daemon, caller, &project)?;
    // A child runs on its parent's provider unless it names another.
    let provider = asked.provider.or_else(|| Some(caller.provider.clone()));
    // The slot is taken before anything is made: a launch refused leaves nothing behind. A
    // session for the user is no child, and counts in no cap of children.
    let _slot = match session {
        true => None,
        false => Some(Slot::take(daemon, &project.name, project.max_children)?),
    };
    let in_main = matches!(&choice, WorkspaceChoice::Existing(name)
        if names_main(daemon, &project.name, name));
    // In another project, the caller's own place is none of that project's: its folder is meant.
    let in_main = in_main || (elsewhere.is_some() && matches!(choice, WorkspaceChoice::Own));
    let mut began = String::new();
    let (workspace, preparing) = match choice {
        WorkspaceChoice::Own if elsewhere.is_some() => (None, false),
        WorkspaceChoice::Own => (caller.workspace.clone(), false),
        WorkspaceChoice::Existing(_) if in_main => (None, false),
        WorkspaceChoice::Existing(name) => (Some(name), false),
        WorkspaceChoice::New {
            name,
            repositories,
            branch,
            steps,
        } => {
            let unmade =
                |why: String| refused(format!("refused: the workspace cannot be made: {why}"));
            let starts = starts.ok_or_else(|| failed("where it starts could not be read"))?;
            let taken = starts.taken().await.map_err(unmade)?;
            let brought = taken
                .iter()
                .map(|(path, (snapshot, _))| (path.clone(), snapshot.clone()))
                .collect();
            let created = workspaces::create_started(
                daemon.clone(),
                json!({"project": project.name, "name": name,
                    "repositories": repositories, "branch": branch,
                    "bases": starts.bases(), "steps": steps}),
                brought,
                pinned,
            )
            .await;
            let created = match created {
                Ok(created) => created,
                Err(failure) => {
                    starts.let_go(&taken).await;
                    return Err(unmade(failure.message));
                }
            };
            began = format!(
                " It starts from {}.",
                crate::starts::said(&starts.began(&created, &taken).await)
            );
            let name = created["name"].as_str().unwrap_or(&name).to_owned();
            (Some(name), true)
        }
    };
    // A workspace made for it is one it can be launched in again.
    let stays = |why: String| match workspace.as_deref().filter(|_| preparing) {
        Some(made) => refused(format!(
            "refused: {why}. The workspace {made} was made and stays: launch in it with \
             workspace, or remove it"
        )),
        None => refused(format!("refused: {why}")),
    };
    let ready = agents::ready(daemon, &project.name, workspace.as_deref(), preparing)
        .await
        .map_err(|f| stays(f.message))?;
    // Decided and written from here with no wait: the caller's mode is the one it has now, and a
    // bot, of this machine or another, still has the project in its scope.
    if by_bot && !crate::bots::covers(daemon, &caller.id, &project.name) {
        return Err(stays(format!(
            "the project {} left your scope meanwhile",
            project.name
        )));
    }
    let child = agents::create(
        daemon,
        ready,
        New {
            id: None,
            workspace: workspace.clone(),
            preparing,
            role,
            parent: (!session).then(|| (caller.id.clone(), caller.depth)),
            title: Some(asked.title.trim().to_owned()),
            brief: asked.brief.clone(),
            provider,
            model: asked.model,
            effort: asked.effort,
            // A child's is not read: a tree runs in its root's mode (`judge::mode`). A new root
            // takes the mode of the tree that started it, never a looser one: in Full, the caller
            // could already do all the new session would do.
            // A bot's scope is its leave: each project of it is as its own.
            gate_mode: Some(match &elsewhere {
                Some(_) if !by_bot => mode_elsewhere(crate::judge::mode(daemon, &caller.id)),
                _ => crate::judge::mode(daemon, &caller.id),
            }),
            launched_by: session.then(|| caller.id.clone()),
            led,
            routine: None,
            launched: None,
            account: Some(runs.tree()),
        },
    )
    .map_err(|f| stays(f.message))?;
    // Its request keeps its brief too, masked again with it once its workspace is ready.
    if let Some(number) = crate::approvals::performing().filter(|_| preparing)
        && let Err(error) =
            daemon.write(|store| Ok((store.request_started(number, &child.id)?, None)))
    {
        eprintln!("flottille daemon: request #{number}: what it started: {error}");
    }
    // The child is a live child now: held on, it would count twice while its session opens.
    drop(_slot);
    // Before its first message, so that whatever it says goes to its bot's machine.
    if let Some(named) = &asked.launch {
        let made = workspace.as_deref().filter(|_| preparing);
        if let Err(why) =
            crate::across::launched_here(daemon, caller, named, (kind, task), &child, made)
        {
            stop_tree(daemon, &child.id, "its launch could not be recorded");
            return Err(failed(why));
        }
    }
    match task {
        // What the bot held here for its task since its last session was stopped is this one's.
        Some(task) if there => {
            crate::subscriptions::hand_to_session(daemon, &caller.id, task, &child.id);
        }
        Some(task) => crate::bot_tasks::launched(daemon, &caller.id, task, &child.id, None),
        None => {}
    }
    // Told by the answer if its session fails as it opens: `fail_tree` does not tell it again.
    let waiting = (!preparing).then(|| Opening::new(daemon, &child.id));
    // Before its first message, so that its first turn wakes its pilot too.
    if led && !there {
        crate::subscriptions::lead(daemon, &caller.id, &child).map_err(failed)?;
    }
    if preparing {
        tokio::spawn(brief_once_ready(daemon.clone(), child.clone()));
    } else {
        brief(daemon, &child);
    }
    let place = match (workspace, in_main) {
        (_, true) => "main, the project folder".to_owned(),
        (Some(w), _) => format!("workspace {w}"),
        (None, _) => "your own place".to_owned(),
    };
    // A session of another project: its place is that project's, and writing to it asks the user
    // once, though the caller started it.
    let (place, leave) = match &elsewhere {
        Some(name) if by_bot => (format!("{place} of project {name}"), String::new()),
        Some(name) => (
            format!("{place} of project {name}"),
            format!(
                " It is a session of project {name}, with that project's tools: you do not act in \
                 its places yourself, and your first message to it with session_send asks the \
                 user once."
            ),
        ),
        None => (place, String::new()),
    };
    let place = match crate::across::own_name(daemon).filter(|_| there) {
        Some(here) => format!("{place}, on {here}"),
        None => place,
    };
    let here = crate::across::own_name(daemon).filter(|_| there);
    let on = (runs.on.as_deref(), runs.missing.as_deref());
    let began = format!(
        "{}{began}",
        crate::accounts::ran(on.0, on.1, here.as_deref())
    );
    // What the answer says it runs on is what its session took: a model or an effort left out is
    // the agent's own to take, which only its session says.
    let runs = match preparing {
        true => providers::agent_asked_runs_on(daemon, &child),
        false => {
            let seen = opened(daemon, &child.id).await;
            // A failure from here on is told as ever; one in the meantime is read here.
            drop(waiting);
            match (
                seen,
                daemon.read(|store| store.agent(&child.id)).ok().flatten(),
            ) {
                (_, Some(agent)) if agent.state == AgentState::Failed => {
                    return Ok(Outcome::Done(format!(
                        "Started {} on {}, in {place}, but its session failed as it opened: {}.",
                        named(&child),
                        providers::agent_asked_runs_on(daemon, &child),
                        agent.state_reason.as_deref().unwrap_or("no reason given")
                    )));
                }
                (Some(_), Some(agent)) => providers::agent_runs_on(daemon, &agent),
                _ => providers::agent_asked_runs_on(daemon, &child),
            }
        }
    };
    if led && by_bot {
        return Ok(Outcome::Done(format!(
            "Started a session as your child, {}, on {runs}, in {place}. It is a real session of \
             the user's: the user sees it in the sidebar and may talk to it, and it does not end \
             with you. A delivery [flottille:session-turn-ended] wakes you when it reports, asks \
             you a question, ends or fails, or goes idle without reporting; not at each end of \
             its turns. Answer with session_send, relay to the user with ask, or do \
             nothing.{began}",
            named(&child)
        )));
    }
    if led {
        return Ok(Outcome::Done(format!(
            "Started a session as your child, {}, on {runs}, in {place}. It is a real session: \
             the user sees it under you and may talk to it, and the agent_* tools do not reach \
             it. It asks you its questions: a delivery [flottille:session-turn-ended] wakes you \
             at each end of its turns, with its last message. Answer with session_send, relay to \
             the user with ask, or do nothing; forge unsubscribe with its session stops the \
             wakes.{leave}{began}",
            named(&child)
        )));
    }
    if session {
        return Ok(Outcome::Done(format!(
            "Started a session for the user, {}, on {runs}, in {place}. It is the user's, not \
             your child: the user follows it in the window and the agent_* tools do not reach it. \
             You hear nothing more of it unless it writes to you; you can write to it with \
             session_send.{leave}{began}",
            named(&child)
        )));
    }
    if bot_child {
        return Ok(Outcome::Done(format!(
            "Launched {} on {runs}, in {place}. It reads and reports: its report comes to you \
             as a message, and it ends with it: go on meanwhile.{began}",
            named(&child)
        )));
    }
    Ok(Outcome::Done(format!(
        "Launched {} on {runs}, in {place}. It works on its own: you are told when it reports, asks, \
         fails, is stuck or goes idle, so do not poll it. Go on with your own work, or end your \
         turn.{began}",
        named(&child)
    )))
}

/// How long a launch waits for its agent's session to open, to say what it took.
const OPENING: Duration = Duration::from_secs(20);

/// The agent once its session opened (or failed to), waited for a while; `None` while it has not.
/// Answered as soon as it did, before its first turn could do anything.
async fn opened(daemon: &Daemon, id: &str) -> Option<Agent> {
    // Subscribed before the store is read: an opening meanwhile is not missed.
    let mut live = daemon.live()?;
    let wait = async {
        loop {
            let agent = daemon.read(|store| store.agent(id)).ok().flatten()?;
            if agent.native_id.is_some() || agent.state.is_final() {
                return Some(agent);
            }
            // It opens once its account's usage limit is over.
            if crate::quota::waits(daemon, id) {
                return None;
            }
            loop {
                match live.recv().await {
                    Ok(event) if event.data["agent"] == id => break,
                    Ok(_) => {}
                    Err(RecvError::Lagged(_)) => break,
                    Err(RecvError::Closed) => return None,
                }
            }
        }
    };
    tokio::time::timeout(OPENING, wait).await.ok().flatten()
}

/// A child whose launch waits for its session to open: if the session fails meanwhile, the
/// launch's answer says so, and its parent is not told again by a delivery.
struct Opening<'a> {
    daemon: &'a Daemon,
    agent: String,
}

impl<'a> Opening<'a> {
    fn new(daemon: &'a Daemon, agent: &str) -> Opening<'a> {
        daemon.opening.lock().unwrap().insert(agent.to_owned());
        Opening {
            daemon,
            agent: agent.to_owned(),
        }
    }
}

impl Drop for Opening<'_> {
    fn drop(&mut self) {
        self.daemon.opening.lock().unwrap().remove(&self.agent);
    }
}

/// A slot of a project's children cap, taken by a launch until its child exists (and counts as a
/// live child), or the launch fails.
pub(crate) struct Slot<'a> {
    daemon: &'a Daemon,
    project: String,
}

impl<'a> Slot<'a> {
    pub(crate) fn take(daemon: &'a Daemon, project: &str, cap: u8) -> Result<Slot<'a>, Outcome> {
        let mut launching = daemon.launching.lock().unwrap();
        let taken = launching.get(project).copied().unwrap_or(0);
        let running = daemon
            .read(|store| store.live_children(project))
            .map_err(failed)?
            + taken;
        if running >= usize::from(cap) {
            return Err(refused(format!(
                "refused: {running} helpers already run in project {project}, its cap: do the \
                 work yourself, or wait for one of them to end (agent_stop ends one of yours)"
            )));
        }
        *launching.entry(project.to_owned()).or_default() += 1;
        Ok(Slot {
            daemon,
            project: project.to_owned(),
        })
    }
}

impl Drop for Slot<'_> {
    fn drop(&mut self) {
        let mut launching = self.daemon.launching.lock().unwrap();
        if let Some(taken) = launching.get_mut(&self.project) {
            *taken -= 1;
            if *taken == 0 {
                launching.remove(&self.project);
            }
        }
    }
}

/// Launches an agent an extension asked for in `project`, as a child of `parent`, in its place and its tree's
/// mode (`docs/extensions.md`, "Agents an extension launches"): only a root or an agent the same
/// extension launched has one, 2 deep at most, and it counts in the project's children cap,
/// refused above it, never queued. `before` runs once the agent is made and before it is written,
/// so that the extension knows it as its own before its tools are ever read again; its refusal
/// leaves no agent behind.
#[allow(clippy::too_many_arguments)]
pub fn launch_for_extension(
    daemon: &Arc<Daemon>,
    extension: &'static str,
    project: &str,
    parent: &Agent,
    kind: &'static str,
    title: &str,
    brief: &str,
    instructions: String,
    provider: providers::Asked,
    at: Option<std::path::PathBuf>,
    before: impl FnOnce(&Agent) -> Result<(), String>,
) -> Result<Agent, Failure> {
    let launcher = crate::extensions::launched(daemon, &parent.id);
    let allowed = match launcher {
        // A child an agent of another machine launched has no parent here, and is no session.
        None => parent.parent_here().is_none() && parent.depth == 0,
        Some((owner, _)) => owner.name == extension,
    };
    if !allowed {
        return Err(Failure::refused(format!(
            "{} cannot have helpers: only a session, or an agent {extension} launched, does",
            named(parent)
        )));
    }
    if parent.depth + 1 > EXTENSION_DEPTH_LIMIT {
        return Err(Failure::refused(format!(
            "{} is at the depth limit of the agents an extension launches \
             ({EXTENSION_DEPTH_LIMIT}): it launches nothing",
            named(parent)
        )));
    }
    let project = projects::load_project(daemon, project)?;
    // The cap is a refusal of now, `unavailable`: once a child ends, the launch can be asked again.
    let _slot = Slot::take(daemon, &project.name, project.max_children).map_err(|refusal| {
        Failure::new(
            "unavailable",
            match refusal {
                Outcome::Refused(_) | Outcome::Invalid(_) => format!(
                    "the project {} runs its cap of {} helpers: wait for one of them to end",
                    project.name, project.max_children
                ),
                Outcome::Done(text)
                | Outcome::Failed(text)
                | Outcome::Unknown(text)
                | Outcome::Held(text) => text,
            },
        )
    })?;
    let child = agents::made(
        daemon,
        &project,
        New {
            id: None,
            workspace: match at {
                Some(_) => None,
                None => parent.workspace.clone(),
            },
            preparing: false,
            role: &roles::LAUNCHED,
            parent: Some((parent.id.clone(), parent.depth)),
            title: Some(title.to_owned()),
            brief: brief.to_owned(),
            provider: provider.provider,
            model: provider.model,
            effort: provider.effort,
            gate_mode: Some(crate::judge::mode(daemon, &parent.id)),
            launched_by: None,
            led: false,
            routine: None,
            launched: Some(agents::Launched {
                extension,
                kind,
                instructions,
                at,
            }),
            account: None,
        },
        Vec::new(),
    )?;
    before(&child).map_err(Failure::refused)?;
    crate::across::held_here("FLOTTILLE_TEST_HELD_LAUNCH_FILE");
    agents::write_new(daemon, &child)?;
    self::brief(daemon, &child);
    Ok(child)
}

/// The depth of an agent an extension launched, at most: the session (0), the extension's agent
/// (1), its own children (2), which launch nothing.
pub const EXTENSION_DEPTH_LIMIT: u32 = 2;

/// The first message of an agent a launch made: a child's brief, or the first message of a session
/// an agent or an extension started for the user.
pub fn brief(daemon: &Arc<Daemon>, child: &Agent) {
    let (kind, body) = first_message(daemon, child);
    let (id, key) = (
        child.id.clone(),
        format!("brief-{}-{}", child.id, child.epoch),
    );
    // A session started for the user is given the digest of its project's memory just before.
    crate::memory::digest::give_then(daemon, child, move |daemon| {
        deliveries::deliver(daemon, &id, kind, Some(key), &body, approval::BETWEEN_TURNS);
    });
}

/// Whether the first message of `agent` was delivered.
pub fn briefed(daemon: &Daemon, agent: &Agent) -> bool {
    let key = format!("brief-{}-{}", agent.id, agent.epoch);
    // A compaction's new session was given its brief again under the replay's id: given all
    // the same, it is never given a third time as news.
    let replay = flottille_core::prompt::replay_id(&key);
    [&key, &replay].into_iter().any(|id| {
        daemon
            .read(|store| store.delivery(id))
            .is_ok_and(|d| d.is_some())
    })
}

/// At start: an agent whose first message was never delivered (a daemon stopped while its new
/// workspace was preparing, and the wait for it lived in memory only, or before an extension's
/// session was sent its first message) gets it, once its workspace is ready. The delivery's id is the key, so one stored already is not stored twice.
pub fn brief_at_start(daemon: &Arc<Daemon>) {
    let agents = match daemon.read(|store| store.agents()) {
        Ok(agents) => agents,
        Err(error) => {
            eprintln!("flottille daemon: reading agents: {error}");
            return;
        }
    };
    for agent in agents {
        // A session the user started has its message delivered where it is made, as theirs.
        let launched = agent.parent_here().is_some()
            || agent.launched_by.is_some()
            || agent.detached_from.is_some()
            || crate::launches::started_here(daemon, &agent.id);
        if agent.state.is_final() || agent.brief.is_none() || !launched {
            continue;
        }
        if briefed(daemon, &agent) {
            continue;
        }
        match agent.workspace {
            Some(_) => {
                tokio::spawn(brief_once_ready(daemon.clone(), agent));
            }
            None => brief(daemon, &agent),
        }
    }
}

/// What follows the launcher's name on the first line of a session an agent started for the user.
pub const LAUNCHED: &str = " started this session for the user with this message:";

/// The kind and the body of an agent's first message as it is delivered: a root's is the user's
/// (`user`), a child's its parent's `brief`, and a session an agent started for the user's
/// `launched`, under a line naming that agent: never the user's words, for the window, the judge
/// or the agent itself.
pub fn first_message(daemon: &Daemon, agent: &Agent) -> (&'static str, String) {
    let brief = agent.brief.clone().unwrap_or_default();
    // Detached, it is still that agent's words.
    // Started for an agent of another machine: that agent's words, never the user's. What is kept
    // of it was masked of the secrets of its place once that was ready (`brief_once_ready`).
    if let Some((caller, machine, kind)) = crate::launches::launched_from(daemon, &agent.id) {
        if kind == "child" {
            return ("brief", brief);
        }
        // Led from there, it is told where its questions go as a session led here is; the off case
        // stays inside that paragraph, which the window cuts whole.
        // A bot of there is named as that machine lists it, by its name alone as one here is.
        let bot = agent
            .launched_by
            .as_deref()
            .and_then(|pilot| crate::link::bot_stood_in(daemon, pilot))
            .map(|(name, _)| name);
        let (who, leads) = match &bot {
            Some(name) => (name.clone(), format!("the bot {name}")),
            None => (
                format!("agent {caller} of {machine}"),
                format!("agent {caller} of {machine}"),
            ),
        };
        let guide = match agent.led {
            true => format!(
                "\n\n{WHERE_QUESTIONS_GO} the parent of this session is {leads}: what you need \
                 answered goes through ask, which reaches it, and its answer comes as \
                 [flottille:session]; the user may also write to you directly. A question left in \
                 a report or in your last message is a follow-up, not a wait: nobody is told to \
                 answer it.\nWhile {machine} is not linked to this machine, ask reaches the \
                 user's inbox instead."
            ),
            false => String::new(),
        };
        return ("launched", format!("{who}{LAUNCHED}\n\n{brief}{guide}"));
    }
    let Some(launcher) = agent.launched_by.as_ref().or(agent.detached_from.as_ref()) else {
        let theirs = agent.parent_here().is_none();
        let kind = if theirs { "user" } else { "brief" };
        return (kind, brief);
    };
    let who = match daemon.read(|store| store.agent(launcher)) {
        Ok(Some(launcher)) => sender_named(daemon, &launcher),
        _ => format!("agent {launcher}"),
    };
    let bot = crate::bot_sessions::bot_named(daemon, launcher).filter(|_| agent.led);
    let guide = where_questions_go(launcher, bot.as_deref(), agent.led);
    ("launched", format!("{who}{LAUNCHED}\n\n{brief}\n\n{guide}"))
}

/// What opens the paragraph of a session's first message that says where a question goes: the
/// window shows the message without it.
pub const WHERE_QUESTIONS_GO: &str = "Where a question goes:";

/// Where a question of a session an agent started goes (`docs/tools.md`, "Sessions an agent
/// starts"): nothing reads the text of a message to find one, so the session is told.
fn where_questions_go(starter: &str, bot: Option<&str>, led: bool) -> String {
    let leads = match bot {
        Some(name) => format!("the bot {name}"),
        None => format!("agent {starter}"),
    };
    let goes = match led {
        true => format!(
            "the parent of this session is {leads}: what you need answered goes through ask, \
             which reaches it, and its answer comes as [flottille:session]; the user may also \
             write to you directly."
        ),
        false => format!(
            "this session is the user's: what you need answered goes through ask, which reaches \
             the user's inbox. Agent {starter} started it and hears nothing more of it unless you \
             write to it with session_send {{\"session\": \"{starter}\", \"text\": \"…\"}}."
        ),
    };
    format!(
        "{WHERE_QUESTIONS_GO} {goes} A question left in a report or in your last message is a \
         follow-up, not a wait: nobody is told to answer it."
    )
}

/// In a test build, while the file it names exists, a brief whose workspace is ready waits.
const HELD_BRIEF: &str = "FLOTTILLE_TEST_HELD_BRIEF_FILE";

/// The brief of a child whose new workspace is being prepared, once it is ready; a workspace
/// that fails fails the child. What was kept of the brief is masked first of the secrets of that
/// workspace, known only now: never given nor kept unmasked, a place whose secrets cannot be read
/// fails the child too.
pub async fn brief_once_ready(daemon: Arc<Daemon>, child: Agent) {
    let name = child.workspace.clone().unwrap_or_default();
    loop {
        let workspace = daemon.read(|store| store.workspace(&child.project, &name));
        match workspace.ok().flatten().map(|w| w.state()) {
            Some(flottille_core::workspace::State::Ready) => {
                crate::across::held_while(HELD_BRIEF).await;
                return match crate::across::brief_masked(&daemon, &child).await {
                    Ok(child) => brief(&daemon, &child),
                    Err(why) => fail_tree(
                        &daemon,
                        &child.id,
                        &format!("the secrets of its workspace {name} cannot be read: {why}"),
                    ),
                };
            }
            Some(flottille_core::workspace::State::Preparing) => {}
            _ => {
                // Its setup may have written them before it failed. It fails either way.
                let _ = crate::across::brief_masked(&daemon, &child).await;
                return fail_tree(
                    &daemon,
                    &child.id,
                    &format!(
                        "its workspace {name} could not be prepared: see `flottille workspace \
                         show {} {name}`",
                        child.project
                    ),
                );
            }
        }
        tokio::time::sleep(std::time::Duration::from_millis(500)).await;
    }
}

// Writing, reading, stopping.

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Send {
    agent_id: String,
    message: String,
    /// The child's provider never changes: these are its model and effort, set between its
    /// turns, as `agent.options` does for the user.
    #[serde(default)]
    model: Option<String>,
    #[serde(default)]
    effort: Option<String>,
}

async fn send(daemon: &Arc<Daemon>, caller: &Agent, args: Value) -> Done {
    let asked: Send = arguments("agent_send", args)?;
    let to = || -> Result<Agent, Outcome> {
        let child = child_of(daemon, caller, &asked.agent_id)?;
        if child.state.is_final() {
            return Err(refused(format!(
                "refused: {} has {}: launch a new helper whose brief names what it left",
                named(&child),
                child.state.as_str()
            )));
        }
        Ok(child)
    };
    let child = to()?;
    if asked.message.trim().is_empty() {
        return Err(refused("refused: the message is empty"));
    }
    // `/name` sends the project's command of that name, as the user's composer does.
    let message = crate::commands::message_for(
        daemon,
        &child.project,
        child.workspace.as_deref(),
        &asked.message,
    )
    .await
    .map_err(|failure| refused(format!("refused: {}", failure.message)))?;
    // It may have ended while the command's file was read.
    let child = to()?;
    // Checked before anything is sent: a refused change sends no message.
    let changed = asked.model.is_some() || asked.effort.is_some();
    let mut dropped = String::new();
    if changed {
        let answer = crate::agents::change_options(daemon, &child, asked.model, asked.effort)
            .map_err(|failure| refused(format!("refused: {}", failure.message)))?;
        if let Some(why) = answer["dropped"].as_str() {
            dropped = format!(" {why}.");
        }
    }
    // Written to for another bot, it is bound as one started for it.
    crate::bot_talk::lend(daemon, &caller.id, &child.id).map_err(failed)?;
    deliveries::deliver_message(
        daemon,
        &child.id,
        "parent",
        None,
        &message,
        approval::URGENT,
        Vec::new(),
    );
    let options = if changed {
        let runs = crate::agents::find(daemon, &child.id)
            .map(|child| providers::agent_next_runs_on(daemon, &child))
            .unwrap_or_default();
        format!(
            " Its model and effort change between its turns, before its next prompt: it runs on \
             {runs} from its next turn.{dropped}"
        )
    } else {
        String::new()
    };
    Ok(Outcome::Done(format!(
        "Sent to {}: it reaches it on its next tool result, or as a new turn.{options}",
        named(&child)
    )))
}

// Sessions that talk to each other.

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SessionSend {
    pub session: String,
    /// Another registered project, whose root sessions a title is matched among
    /// (`session_name`): by then `session` is the id.
    #[allow(dead_code)]
    pub project: Option<String>,
    pub text: String,
    /// The number of the question of that session to the user a bot's message answers.
    pub answers: Option<u64>,
}

/// How the caller of `session_send` stands to the session it writes to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Relation {
    /// The caller started it.
    Started,
    /// It started the caller.
    StartedYou,
    /// The user let the caller write to it.
    Leave,
    /// The caller is a bot whose scope covers it: the scope is its leave.
    Scope,
    /// None of these: the first message asks the user's leave.
    NoLeave,
}

/// The session a `session_send` writes to, and how the caller stands to it, or the refusal: a
/// live root of the caller's project other than its own.
pub fn session_of(
    daemon: &Daemon,
    caller: &Agent,
    asked: &SessionSend,
) -> Result<(Agent, Relation), Outcome> {
    // A caller of another machine stood in for here runs nothing: it is no session.
    let found = daemon
        .read(|store| store.agent(&asked.session))
        .map_err(failed)?
        .filter(|agent| !crate::across::is_stand_in(&agent.id));
    let id = &asked.session;
    let session = match found {
        None => {
            return Err(refused(format!(
                "refused: {id} names no session: session_send writes to a session of your \
                 project, named by its agent id"
            )));
        }
        Some(agent) if agent.id == caller.id => {
            return Err(refused(format!(
                "refused: {id} is your own session: session_send writes to another"
            )));
        }
        Some(agent) if crate::bots::is_bot(daemon, &agent.id) => {
            let name = crate::bot_sessions::bot_named(daemon, &agent.id)
                .unwrap_or_else(|| "the bot".to_owned());
            return Err(refused(format!(
                "refused: {id} is a bot, not a session: {}",
                crate::session_name::way_to_bot(daemon, caller, &name)
            )));
        }
        Some(agent)
            if crate::across::parent_of(daemon, &agent).as_deref() == Some(caller.id.as_str()) =>
        {
            return Err(refused(format!(
                "refused: {id} is one of your helpers: they are written to with agent_send"
            )));
        }
        // A child an agent of another machine launched here has no parent here, and is one.
        Some(agent)
            if agent.parent_here().is_some() || crate::across::remote_child(daemon, &agent) =>
        {
            return Err(refused(format!(
                "refused: {id} is a helper of another session: it is written to by its parent, \
                 never with session_send"
            )));
        }
        Some(agent) => match not_the_users(daemon, &caller.id, &agent) {
            Some(why) => return Err(refused(why)),
            None => agent,
        },
    };
    let leave = || {
        daemon
            .read(|store| store.has_leave(&caller.id, &session.id))
            .map_err(failed)
    };
    // Across projects, even a session the caller started is written to with the user's leave,
    // once per pair (`docs/tools.md`, "Sessions that talk to each other").
    let elsewhere = session.project != caller.project;
    let relation = if crate::bots::covers_session(daemon, &caller.id, &session.id, &session.project)
    {
        Relation::Scope
    } else if session.launched_by.as_deref() == Some(caller.id.as_str()) {
        match !elsewhere || leave()? {
            true => Relation::Started,
            false => Relation::NoLeave,
        }
    } else if caller.launched_by.as_deref() == Some(session.id.as_str())
        || crate::across::launcher_here(daemon, &caller.id).as_deref() == Some(session.id.as_str())
    {
        Relation::StartedYou
    } else if leave()? {
        Relation::Leave
    } else {
        Relation::NoLeave
    };
    if session.state.is_final() {
        return Err(refused(format!(
            "refused: {} has {}: it reads nothing more",
            named(&session),
            session.state.as_str()
        )));
    }
    if asked.text.trim().is_empty() {
        return Err(refused("refused: the text is empty"));
    }
    Ok((session, relation))
}

/// Whether a `session_send` asks the user's leave: anything but a session the caller started,
/// the one that started it, or one the user let it write to. A call that names no session it may
/// write to is the refusal that says why (an ended session, a child), so that nothing passes on a
/// doubt and the agent reads what changed.
pub fn needs_leave(daemon: &Daemon, grant: &Grant, args: &Value) -> Result<bool, String> {
    let asked = serde_json::from_value::<SessionSend>(args.clone())
        .map_err(|error| format!("refused: session_send: {error}"))?;
    let caller = match daemon.read(|store| store.agent(&grant.agent)) {
        Ok(Some(caller)) => caller,
        Ok(None) => return Err("refused: the agent that writes no longer exists".into()),
        Err(error) => return Err(format!("failed: {error}")),
    };
    match session_of(daemon, &caller, &asked) {
        Ok((_, relation)) => Ok(relation == Relation::NoLeave),
        Err(
            Outcome::Refused(why)
            | Outcome::Invalid(why)
            | Outcome::Failed(why)
            | Outcome::Unknown(why)
            | Outcome::Held(why)
            | Outcome::Done(why),
        ) => Err(why),
    }
}

/// The pair a leave across projects is asked for, as the user reads it on a request: both
/// sessions, each with its project, and who started the one reached.
pub fn sessions_across(daemon: &Daemon, caller: &Agent, session: &Agent) -> (String, String) {
    let starter = match session.launched_by.as_deref() {
        Some(id) if id == caller.id => "started by this agent".to_owned(),
        None => "started by you, not by this agent".to_owned(),
        Some(id) => match daemon.read(|store| store.agent(id)) {
            Ok(Some(agent)) => format!("started by {}, not by this agent", named(&agent)),
            _ => format!("started by agent {id}, not by this agent"),
        },
    };
    (
        format!("{} of project {}", named(caller), caller.project),
        format!(
            "the session {} of project {} ({starter})",
            named(session),
            session.project
        ),
    )
}

/// A session another agent acts on, as the user reads it on a request: its name, and who started
/// it, which is never the agent asking.
pub fn other_session(daemon: &Daemon, session: &Agent) -> String {
    let starter = match &session.launched_by {
        None => "you".to_owned(),
        Some(id) => match daemon.read(|store| store.agent(id)) {
            Ok(Some(agent)) => named(&agent),
            _ => format!("agent {id}"),
        },
    };
    format!(
        "the session {} (started by {starter}, not by this agent)",
        named(session)
    )
}

/// The user allowed the first message of `writer` to `session`: the pair writes without asking
/// the user again, until either session ends or the user takes it back.
pub fn grant_leave(daemon: &Daemon, writer: &str, session: &str, request: u64) {
    if let Err(error) = daemon.write(|store| store.grant_leave(writer, session, request)) {
        eprintln!("flottille daemon: the leave of {writer} to write to {session}: {error}");
    }
}

/// How what a bot is told of a question of the session it wrote to begins: its machine tells it
/// when that comes after the bot was answered (`across::tell_answer`).
pub const ITS_QUESTION: &str = " Its question #";

/// `session_send`: a message to another session of the caller's project, once the gate let it
/// through (`Relation`), delivered as `session` under a line naming the sender: an agent's words, never the user's.
/// The delivery's id names the sender, for the judge (`judge::session_messages`).
fn session_send(daemon: &Arc<Daemon>, caller: &Agent, args: Value) -> Done {
    let asked: SessionSend = arguments("session_send", args)?;
    let (session, _) = session_of(daemon, caller, &asked)?;
    // A following ties a session to the one that started it; two sessions a leave joins have none.
    // Told by who started whom, not by the relation: across projects the first message of a pair
    // is performed once the user allowed it, before the leave is kept, as `NoLeave`, and it counts.
    // A session of another machine its launcher here started writes as its stand-in
    // `<session>@<machine>`: the following is the launcher's of that session, as across.
    let following = if session.launched_by.as_deref() == Some(caller.id.as_str()) {
        Some((caller.id.as_str(), session.id.as_str()))
    } else if caller.launched_by.as_deref() == Some(session.id.as_str()) {
        Some((session.id.as_str(), caller.id.as_str()))
    } else if crate::across::launcher_here(daemon, &caller.id).as_deref()
        == Some(session.id.as_str())
    {
        let (stood_in, _) = caller.id.split_once('@').unwrap_or((&caller.id, ""));
        Some((session.id.as_str(), stood_in))
    } else {
        None
    };
    if let Some((starter, followed)) = following
        && crate::subscriptions::paused(daemon, starter, followed)
    {
        return Err(refused(crate::subscriptions::PAUSED));
    }
    // The user answered the session's question while its pilot was still to read it: what this
    // writes may be its own answer, which the session would get twice.
    if let Some(told) = crate::subscriptions::pilot_answer_refusal(daemon, &caller.id, &session.id)
    {
        return Err(refused(format!(
            "refused: {told}\n\nNothing was sent: if you still have something to say, send it \
             again."
        )));
    }
    let bot = crate::bots::acts_as_bot(daemon, &caller.id);
    let mut open = match bot {
        true => open_questions(daemon, &session).unwrap_or_default(),
        false => Vec::new(),
    };
    let mut answers = asked.answers;
    let mut late = String::new();
    if let Some(seq) = asked.answers {
        if !bot {
            return Err(refused(
                "refused: answers is a bot's, which passes on what the user told it: nothing was \
                 sent",
            ));
        }
        let asks_pilot = pilot_questions(daemon, &session).unwrap_or_default();
        if !open
            .iter()
            .chain(&asks_pilot)
            .any(|open| open["seq"] == seq)
        {
            // Answered since, as when the machine of the session was off: the words go all the
            // same, and the bot is told.
            answers = None;
            late = format!(
                "{ITS_QUESTION}{seq} waited for no answer any more: your message went as any other."
            );
        }
        open.retain(|open| open["seq"] != seq);
    }
    let (from, who) = match crate::bot_sessions::bot_named(daemon, &caller.id) {
        Some(name) => {
            let who = who_the_bot_is(daemon, &session, &caller.id, &name);
            (name, who)
        }
        None => (session_named(caller), String::new()),
    };
    let id = flottille_core::agent::new_id().map_err(failed)?;
    let id = match bot {
        true => crate::bot_talk::written_in(&id, crate::judge::mode(daemon, &caller.id)),
        false => id,
    };
    deliveries::deliver_message(
        daemon,
        &session.id,
        "session",
        Some(format!("session-{}-{id}", caller.id)),
        &crate::commands::Message {
            text: format!("{from}{SESSION_WROTE}\n\n{}{who}", asked.text),
            seen: answers.map_or(Seen::Unknown, |seq| Seen::Asks(vec![seq])),
            ..Default::default()
        },
        approval::URGENT,
        Vec::new(),
    );
    if let Some((starter, followed)) = following {
        crate::subscriptions::exchanged(daemon, starter, followed);
    }
    // A session does not write to a bot: what it answers comes by the bot's own ways.
    let answer = match bot {
        false => "An answer comes as a [flottille:session] message.",
        true if leads_as_bot(&session, &caller.id) => {
            "It does not write back to a bot: what it needs reaches you as its ask, and its work \
             as its report, each waking you."
        }
        true => {
            "It does not write back to a bot, and this session does not wake you: read its \
             answer with session_read."
        }
    };
    let waits: String = open
        .iter()
        .filter_map(|open| open["seq"].as_u64())
        .map(|seq| {
            format!(
                "{ITS_QUESTION}{seq} to the user still waits: a message that answers it says so \
                 with answers."
            )
        })
        .collect();
    Ok(Outcome::Done(format!(
        "Sent to {}: it reaches it on its next tool result, or as a new turn. {answer}{late}{waits}",
        named(&session)
    )))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Status {
    agent_id: Option<String>,
    action: Option<String>,
    detail: Option<String>,
    after: Option<u64>,
}

/// `agent_status`: how the children do, or the conversation of one of them.
async fn status(daemon: &Daemon, grant: &Grant, caller: &Agent, args: Value) -> Done {
    let asked: Status = arguments("agent_status", args)?;
    match asked.action.as_deref().unwrap_or("status") {
        "status" => {
            if asked.after.is_some() {
                return Err(refused(
                    "refused: after is for action conversation: it pages a helper's conversation",
                ));
            }
            // All the children at once are a line each; one child, which was asked for, is
            // shown whole.
            let full = match asked.detail.as_deref() {
                Some("full") => true,
                Some("short") => false,
                None => asked.agent_id.is_some(),
                Some(other) => {
                    return Err(refused(format!(
                        "refused: agent_status has no detail {other:?}: its details are short and \
                         full"
                    )));
                }
            };
            states(daemon, grant, caller, asked.agent_id, full).await
        }
        "conversation" => {
            if asked.detail.is_some() {
                return Err(refused(
                    "refused: detail is for action status; a conversation is paged with after",
                ));
            }
            let Some(id) = asked.agent_id else {
                return Err(refused(
                    "refused: action conversation needs agent_id, the helper whose conversation \
                     to read: agent_status without it lists your helpers",
                ));
            };
            read(daemon, grant, caller, &id, asked.after).await
        }
        other => Err(refused(format!(
            "refused: agent_status has no action {other:?}: its actions are status (the default) \
             and conversation"
        ))),
    }
}

/// What masks the words of children for `agent_status`, which waits for no folder: the secrets of
/// each place, read once, or why its words are not shown now. That of the caller, where most work,
/// was looked at as its call arrived.
#[derive(Default)]
pub(crate) struct Shown(HashMap<PathBuf, Result<Vec<String>, String>>);

impl Shown {
    fn new(grant: &Grant) -> Shown {
        let silent = crate::mcp::secrets_of(&grant.place).err();
        let own = silent.map(|why| (grant.place.root.clone(), Err(why)));
        Shown(own.into_iter().collect())
    }

    async fn of(&mut self, daemon: &Daemon, child: &Agent) -> Result<Vec<String>, String> {
        let place = crate::mcp::grant_of(daemon, child)
            .map_err(|why| format!("cannot be shown: {why}"))?
            .place;
        let known = match self.0.get(&place.root) {
            Some(known) => known.clone(),
            None => {
                let read = |place: Place| async move { place.secrets_there().await };
                let known = place.at_once(read).await;
                self.0.insert(place.root, known.clone());
                known
            }
        };
        known.map_err(|why| format!("{NOT_YET} ({why}); call agent_status again later"))
    }

    /// Those of the places of `agents`, read side by side: nothing waits between the words it masks
    /// ([`Shown::values`]).
    pub(crate) async fn read(daemon: &Daemon, agents: &[Agent]) -> Shown {
        let places: HashMap<&PathBuf, &Agent> =
            agents.iter().map(|agent| (&agent.folder, agent)).collect();
        let read = places.into_values().map(|agent| async move {
            let read = |place: Place| async move { place.secrets_there().await };
            let known = match crate::mcp::grant_of(daemon, agent) {
                Ok(grant) => grant.place.at_once(read).await,
                Err(why) => Err(why),
            };
            let known = match known {
                Ok(values) => Ok(values),
                Err(why) => Err(match place_is_gone(daemon, agent).await {
                    true => NO_LONGER.to_owned(),
                    false => format!("{NOT_YET} ({why})"),
                }),
            };
            (agent.folder.clone(), known)
        });
        Shown(futures::future::join_all(read).await.into_iter().collect())
    }

    /// The secrets of the place of `agent`, or why its words are not shown now. An agent's folder is
    /// the root of its place.
    pub(crate) fn values(&self, agent: &Agent) -> Result<&Vec<String>, String> {
        match self.0.get(&agent.folder) {
            Some(known) => known.as_ref().map_err(Clone::clone),
            None => Err(format!("{NOT_YET} ({})", crate::subscriptions::NOT_READ)),
        }
    }
}

/// Whether the place of `agent` is no more: its workspace was removed, or the copy of the pull request
/// it reviewed, which goes with the review.
pub(crate) async fn place_is_gone(daemon: &Daemon, agent: &Agent) -> bool {
    match &agent.workspace {
        Some(name) => daemon
            .read(|store| store.workspace(&agent.project, name))
            .is_ok_and(|found| found.is_none()),
        None => {
            agent.folder.starts_with(daemon.paths.reviews())
                && !tokio::fs::try_exists(&agent.folder).await.unwrap_or(true)
        }
    }
}

/// What is said of an agent's words while its place does not answer.
const NOT_YET: &str = "cannot be shown yet, as the secrets of its place cannot be read";

/// What is said of them once its place is no more ([`place_is_gone`]).
const NO_LONGER: &str = "can no longer be shown: its place was removed, and the secrets to mask in \
                         it with it";

/// How one child, or each of them, does: a line each, with the child's last messages when `full`.
async fn states(
    daemon: &Daemon,
    grant: &Grant,
    caller: &Agent,
    id: Option<String>,
    full: bool,
) -> Done {
    let one = id.is_some();
    let children = match id {
        Some(id) => vec![child_of(daemon, caller, &id)?],
        None => daemon
            .read(|store| store.children(&caller.id))
            .map_err(failed)?
            .into_iter()
            .filter(|child| !crate::extensions::hidden(daemon, &caller.id, &child.id))
            .collect(),
    };
    // Nothing masks this answer then: it holds no words, a command's or a title's either.
    if let Err(why) = crate::mcp::secrets_of(&grant.place) {
        let lines: Vec<String> = children
            .iter()
            .map(|child| format!("- agent {}: {}\n", child.id, child.state.as_str()))
            .collect();
        return Ok(Outcome::Done(format!(
            "{}What they do and say, and your child sessions, cannot be shown yet, as the secrets \
             of your place cannot be read ({why}); call agent_status again later.",
            lines.concat()
        )));
    }
    // One of another machine named by its id never comes here: that machine answers for it.
    let (elsewhere, leading) = match one {
        true => (Vec::new(), String::new()),
        false => (
            lines_elsewhere(
                daemon,
                crate::across::children_elsewhere_of(daemon, &caller.id),
            ),
            leading(daemon, caller)?,
        ),
    };
    if children.is_empty() && elsewhere.is_empty() {
        return Ok(Outcome::Done(format!("You have no helpers.{leading}")));
    }
    let mut shown = Shown::new(grant);
    let mut blocks = Vec::new();
    for child in &children {
        let mut block = format!("- {}", line(daemon, child));
        if full && !last_messages(daemon, &child.id).is_empty() {
            match shown.of(daemon, child).await {
                Ok(values) => {
                    let until = readable_to(daemon, &child.id, &values).map_err(failed)?;
                    let messages = last_messages_between(daemon, &child.id, 0, until, &values);
                    block.push_str(&quoted(&messages, &values, "\n  > "));
                }
                Err(why) => block.push_str(&format!("\n  Its last messages {why}")),
            }
        }
        blocks.push(block);
    }
    blocks.extend(elsewhere);
    let mut text = blocks.join("\n");
    if !full {
        text.push_str(
            "\n\nTheir last messages: agent_status {\"detail\": \"full\"}, or {\"agent_id\": \
             \"<id>\"} for one helper; its conversation: {\"agent_id\": \"<id>\", \"action\": \
             \"conversation\"}.",
        );
    }
    text.push_str(&leading);
    Ok(Outcome::Done(text))
}

/// The sessions the caller leads and has not ended, as `agent_status` says them after its
/// children: here, then on other machines, and what reads them. Empty for one that leads none.
fn leading(daemon: &Daemon, caller: &Agent) -> Result<String, Outcome> {
    let here = daemon.read(|store| store.live_agents()).map_err(failed)?;
    let lines: Vec<String> = here
        .iter()
        .filter(|session| leads(caller, session))
        .map(|session| format!("- {}", line(daemon, session)))
        .chain(lines_elsewhere(
            daemon,
            crate::across::led_elsewhere_by(daemon, &caller.id),
        ))
        .collect();
    if lines.is_empty() {
        return Ok(String::new());
    }
    Ok(format!(
        "\n\nYour child sessions, each read with session_read {{\"session\": \"<id>\"}}:\n{}",
        lines.join("\n")
    ))
}

/// [`line`] of what was launched on other machines, as each machine last listed it: its title,
/// what keeps its machine from being reached, its state and its activity. What its machine does
/// not list (a child, a session just started) has the title it was launched with. `on` alone
/// names a provider in these lines, so a machine is said as one.
fn lines_elsewhere(
    daemon: &Daemon,
    launches: Vec<(flottille_core::store::Launch, String)>,
) -> Vec<String> {
    if launches.is_empty() {
        return Vec::new();
    }
    let listed = crate::across::sessions_elsewhere(daemon, None);
    let now = now_ms();
    launches
        .into_iter()
        .map(|(launch, machine)| {
            let id = launch.agent.unwrap_or_default();
            let session = listed
                .iter()
                .find(|away| away.machine == launch.machine && away.session.id == id)
                .map(|away| &away.session);
            let title = match session {
                Some(session) => session.title.as_str(),
                None => launch.asked["title"].as_str().unwrap_or_default(),
            };
            let named = match title {
                "" => format!("agent {id}"),
                title => format!("\"{title}\" (agent {id})"),
            };
            let mut said = format!("- {named}, on the machine {machine}");
            if let Some(why) = crate::across::unreachable_named(daemon, &machine) {
                said.push_str(&format!(", {why}"));
            }
            if let Some(session) = session {
                said.push_str(&format!(
                    "; {}; last sign of activity {} ago",
                    session.state,
                    ago(now.saturating_sub(session.exchanged_at))
                ));
            }
            said
        })
        .collect()
}

/// One line of what a child is and does, as `agent_status` and `children-status` give it.
pub fn line(daemon: &Daemon, agent: &Agent) -> String {
    let now = now_ms();
    let mut parts = vec![format!(
        "{}, on {}, {}",
        named(agent),
        providers::agent_runs_on(daemon, agent),
        doing(daemon, agent)
    )];
    if !agent.state.is_final() {
        let last = agent.active_at.unwrap_or(agent.created_at);
        parts.push(format!(
            "last sign of activity {} ago",
            ago(now.saturating_sub(last))
        ));
        if let Some(used) = context_used(daemon, agent) {
            parts.push(format!("context {used}% used"));
        }
    }
    parts.join("; ")
}

/// The children of `id` on this machine that have not ended, those an extension launched left out.
pub fn running_children(daemon: &Daemon, id: &str) -> Vec<Agent> {
    daemon
        .read(|store| store.children(id))
        .unwrap_or_default()
        .into_iter()
        .filter(|child| !child.state.is_final())
        .filter(|child| !crate::extensions::hidden(daemon, id, &child.id))
        .collect()
}

/// How much of its context the agent used at its last report, in percent; `None` before one,
/// and while the window's size is not known.
pub fn context_used(daemon: &Daemon, agent: &Agent) -> Option<u64> {
    percent_used(context_tokens(daemon, agent))
}

/// The share of its context window an agent used, of its tokens and its window's size.
fn percent_used(tokens: Option<(u64, Option<u64>)>) -> Option<u64> {
    let (used, size) = tokens?;
    let size = size.filter(|s| *s > 0)?;
    Some(used * 100 / size)
}

/// The tokens the agent's context holds at its last report, and the window's size when known.
pub fn context_tokens(daemon: &Daemon, agent: &Agent) -> Option<(u64, Option<u64>)> {
    let usage = daemon
        .read(|store| store.last_agent_events(&agent.id, "agent.usage", 1))
        .ok()?
        .into_iter()
        .next();
    context_of(usage.as_ref())
}

/// `context_tokens`, of the agent's last `agent.usage` read already.
fn context_of(usage: Option<&flottille_core::protocol::Event>) -> Option<(u64, Option<u64>)> {
    let usage = usage?;
    Some((usage.data["used"].as_u64()?, usage.data["size"].as_u64()))
}

/// What the agent does now, in a few words.
pub fn doing(daemon: &Daemon, agent: &Agent) -> String {
    let now = now_ms();
    match agent.state {
        AgentState::Ended | AgentState::Failed => {
            let reason = agent
                .state_reason
                .as_deref()
                .map(|r| format!(": {r}"))
                .unwrap_or_default();
            return format!("{}{reason}", agent.state.as_str());
        }
        AgentState::Starting => return "starting".into(),
        _ => {}
    }
    if let Some(request) = daemon
        .read(|store| store.pending_requests_of(&agent.id))
        .ok()
        .and_then(|requests| requests.into_iter().next())
    {
        return format!("waiting for approval #{}", request.number);
    }
    if let Some(run) = daemon.read(Store::running_runs).ok().and_then(|runs| {
        runs.into_iter()
            .find(|run| run.agent.as_deref() == Some(agent.id.as_str()))
    }) {
        let line = secrets::mask(&run.line, &std::env::vars_os().collect());
        return format!(
            "running `{}` for {}",
            cut(&line, 200),
            ago(now.saturating_sub(run.started_at))
        );
    }
    if daemon.waiting_provider.lock().unwrap().contains(&agent.id) {
        return "waiting on the provider".into();
    }
    // A bot's compaction is nobody's to see.
    if crate::compaction::running(daemon, &agent.id) && agent.role != crate::roles::BOT.name {
        return "compacting the conversation".into();
    }
    match agent.state {
        AgentState::Working => "in a turn".into(),
        _ if agent.reported_at.is_some() => "reported".into(),
        _ if agent.waiting_on_answer && agent.parent_here().is_some() => {
            "waiting for its parent's answer".into()
        }
        _ if agent.waiting_on_answer && waits_on_pilot(daemon, agent) => {
            "waiting for its parent's answer".into()
        }
        _ if agent.waiting_on_answer => "waiting for the user's answer".into(),
        _ if crate::quota::waits(daemon, &agent.id) => {
            "waiting for its account's usage limit to be over".into()
        }
        _ => match crate::subscriptions::waiting_for(daemon, &agent.id) {
            Some(waiting) => waiting,
            None => format!("idle for {}", ago(now.saturating_sub(agent.updated_at))),
        },
    }
}

/// A duration as a person says it.
pub(crate) fn ago(ms: u64) -> String {
    let seconds = ms / 1000;
    if seconds < 90 {
        format!("{seconds} s")
    } else if seconds < 90 * 60 {
        format!("{} min", seconds / 60)
    } else {
        format!("{} h", seconds / 3600)
    }
}

pub(crate) fn cut(text: &str, limit: usize) -> String {
    let count = text.chars().count();
    if count <= limit {
        return text.to_owned();
    }
    let kept: String = text.chars().take(limit).collect();
    format!("{kept}‹+{} chars›", count - limit)
}

/// The id a piece of a reply carries when its source marks which message it belongs to.
fn message_id(data: &Value) -> Option<&str> {
    data["message_id"].as_str()
}

/// Whether the event starts or ends a turn: no message goes on across it. Any other may be one the
/// daemon records itself between two pieces of a message the agent is still saying (a tool it
/// serves, a delivery, a link shown, a title).
pub(crate) fn bounds_a_turn(name: &str) -> bool {
    matches!(name, "agent.prompted" | "agent.turn_ended")
}

/// The text of a piece of a message.
fn piece_of(event: &Event) -> &str {
    event.data["text"].as_str().unwrap_or_default()
}

/// `messages` as another agent is told them, each after `mark`: masked of `values`, the secrets of
/// the place they were said from, then cut.
fn quoted(messages: &[String], values: &[String], mark: &str) -> String {
    messages
        .iter()
        .map(|message| crate::late_words::mask_with(message, values))
        .map(|message| format!("{mark}{}", cut(&message, MESSAGE_CHARS)))
        .collect()
}

/// The pieces, oldest first, of the message the agent was saying at the event `at`, up to it; none
/// when it was saying none. With an id, the message goes on across every event of its turn but
/// another message; without one, across those where one of `values` may lie over the two pieces.
fn saying(
    daemon: &Daemon,
    agent: &str,
    at: u64,
    values: &[String],
) -> flottille_core::Result<Vec<Event>> {
    let mut pieces: Vec<Event> = Vec::new();
    let mut before = at.saturating_add(1);
    let mut parted = false;
    // Most are found at once; the outputs of the tools are never read.
    let mut limit = 20;
    'reading: loop {
        let events = daemon.read(|store| store.conversation_events_before(agent, before, limit))?;
        if events.is_empty() {
            break;
        }
        for event in events.into_iter().rev() {
            before = event.seq;
            if event.name != "agent.message" {
                if bounds_a_turn(&event.name) {
                    break 'reading;
                }
                parted = true;
                continue;
            }
            let id = message_id(&event.data);
            let same = pieces
                .last()
                .is_none_or(|next| message_id(&next.data) == id);
            if !same || (id.is_none() && parted && !secrets::goes_on(piece_of(&event), values)) {
                break 'reading;
            }
            parted = false;
            pieces.push(event);
        }
        limit = 200;
    }
    pieces.reverse();
    Ok(pieces)
}

/// The number of the last event of the agent that a reader who must not see `values`, the secrets
/// of its place, is shown now. The recorder knows nothing of these: the last pieces of a message
/// still being written, from the one where a value may have started, wait for what follows them.
/// An agent in no turn writes none.
pub(crate) fn readable_to(
    daemon: &Daemon,
    agent: &str,
    values: &[String],
) -> flottille_core::Result<u64> {
    if values.is_empty() {
        return Ok(u64::MAX);
    }
    // Both at once: a turn that starts meanwhile is after `until`.
    let (mut until, writes) = daemon.read(|store| {
        let last = store.agent_page_before(agent, u64::MAX, 1)?.end;
        let writes = store
            .agent(agent)?
            .is_some_and(|agent| matches!(agent.state, AgentState::Starting | AgentState::Working));
        Ok((last.unwrap_or(0), writes))
    })?;
    if !writes {
        return Ok(until);
    }
    let mut pieces = saying(daemon, agent, until, values)?;
    let mut text: String = pieces.iter().map(piece_of).collect();
    // What is left may end inside a value of its own: looked at again.
    while let Some(at) = secrets::begun(&text, values) {
        while text.len() > at
            && let Some(held) = pieces.pop()
        {
            until = held.seq - 1;
            text.truncate(text.len() - piece_of(&held).len());
        }
    }
    Ok(until)
}

/// `pieces` of a message of the agent, each with its event's number, as a reader who must not see
/// `values` is shown them: masked with those a value may lie across to, before and after them.
pub(crate) fn masked_there(
    daemon: &Daemon,
    agent: &str,
    pieces: &[(u64, String)],
    known: &secrets::Secrets,
    values: &[String],
) -> flottille_core::Result<String> {
    let (Some((first, _)), Some((last, end))) = (pieces.first(), pieces.last()) else {
        return Ok(String::new());
    };
    let mut before = saying(daemon, agent, *first, values)?;
    let id = before
        .last()
        .and_then(|piece| message_id(&piece.data).map(str::to_owned));
    before.retain(|piece| piece.seq < *first);
    let mut after: Vec<Event> = Vec::new();
    let mut read = *last;
    let mut goes_on = secrets::goes_on(end, values);
    while goes_on {
        let events = daemon.read(|store| store.agent_events(agent, read, 20))?;
        goes_on = !events.is_empty();
        for event in events {
            read = event.seq;
            if event.name == "agent.message" && message_id(&event.data) == id.as_deref() {
                goes_on = secrets::goes_on(piece_of(&event), values);
                after.push(event);
            } else if event.name == "agent.message" || bounds_a_turn(&event.name) {
                goes_on = false;
            }
            if !goes_on {
                break;
            }
        }
    }
    let texts: Vec<&str> = before
        .iter()
        .map(piece_of)
        .chain(pieces.iter().map(|(_, text)| text.as_str()))
        .chain(after.iter().map(piece_of))
        .collect();
    let masked = known.mask_pieces(&texts);
    Ok(masked[before.len()..before.len() + pieces.len()].concat())
}

/// The agent's last messages, each whole (its pieces joined) and masked, the oldest first.
pub fn last_messages(daemon: &Daemon, agent: &str) -> Vec<String> {
    last_messages_after(daemon, agent, 0)
}

/// [`last_messages`], of those after the event `after` only. The last one is whole, whatever the
/// number of pieces it was streamed in.
pub fn last_messages_after(daemon: &Daemon, agent: &str, after: u64) -> Vec<String> {
    last_messages_between(daemon, agent, after, u64::MAX, &[])
}

/// [`last_messages_after`], of those up to the event `until` only. For a reader who must not see
/// `values`, two messages one of them may lie across are one, to be masked whole.
fn last_messages_between(
    daemon: &Daemon,
    agent: &str,
    after: u64,
    until: u64,
    values: &[String],
) -> Vec<String> {
    // Pieces of one message share its id: an event the daemon recorded between them does not
    // split it. Without an id, the pieces of one follow each other among the agent's own events:
    // another of its events between them starts another message. The numbers of the store are
    // everyone's, so a gap in them says nothing: the daemon records other things meanwhile, and
    // a reply held back in two pieces (`agents::Speech`) is parted by any of them.
    let follows = |last: u64, seq: u64| {
        daemon
            .read(|store| store.agent_events(agent, last, 1))
            .is_ok_and(|next| next.first().is_some_and(|next| next.seq == seq))
    };
    let across = |last: u64, message: &str, seq: u64| {
        secrets::goes_on(message, values)
            && saying(daemon, agent, seq, values)
                .is_ok_and(|pieces| pieces.iter().any(|piece| piece.seq == last))
    };
    let mut limit = 200;
    let messages = loop {
        let mut events = daemon
            .read(|store| store.last_agent_events(agent, "agent.message", limit))
            .unwrap_or_default();
        let all = events.len() < limit;
        events.retain(|event| event.seq <= until);
        let read = events.len();
        events.retain(|event| event.seq > after);
        let mut messages: Vec<(u64, Option<String>, String)> = Vec::new();
        for event in events.iter().rev() {
            let text = event.data["text"].as_str().unwrap_or_default();
            let id = message_id(&event.data);
            match messages.last_mut() {
                Some((last, current, message))
                    if id == current.as_deref()
                        && (id.is_some()
                            || event.seq == *last + 1
                            || follows(*last, event.seq)
                            || across(*last, message, event.seq)) =>
                {
                    message.push_str(text);
                    *last = event.seq;
                }
                _ => messages.push((event.seq, id.map(str::to_owned), text.to_owned())),
            }
        }
        // Every piece read is the last message's: its start may be before them.
        if all || events.len() < read || messages.len() > 1 {
            break messages;
        }
        limit *= 4;
    };
    let skip = messages.len().saturating_sub(LAST_MESSAGES);
    // A reply is stored masked whole (`agents::Recorder`); masked again for one stored before.
    let env = std::env::vars_os().collect();
    messages
        .into_iter()
        .skip(skip)
        .map(|(_, _, message)| secrets::mask(&message, &env))
        .collect()
}

/// A page of an agent's conversation.
pub struct Page {
    /// Each line led by the number of its event.
    pub lines: Vec<String>,
    /// The number to read on after.
    pub after: u64,
    /// Whether the page stopped before the end of what is stored.
    pub more: bool,
}

/// The agent's conversation after the event `after`, at most `READ_PAGE` characters of it. A
/// message streamed in pieces is one line, led by the number of its first piece; a long one goes
/// on, whole, on the next lines, each of `LINE_CHARS` at most. A piece that carries another message
/// id starts another line; one that carries the same id joins it across the events recorded
/// meanwhile, whose lines follow it. Without an id, an event between two pieces parts their lines.
/// A message is masked whole, of `values` too, the
/// secrets of its place when another agent reads it, before it is cut in lines and pages: a page
/// ends between two of its pieces, and the next one masks it whole again from its first.
pub fn conversation(
    daemon: &Daemon,
    agent: &Agent,
    after: u64,
    values: &[String],
) -> flottille_core::Result<Page> {
    let mut page = Page {
        lines: Vec::new(),
        after,
        more: false,
    };
    let mut size = 0;
    // Lines that go together, unless the page is full: they end after the event `last`.
    let mut add = |page: &mut Page, (lines, last): Lines| {
        let lines: Vec<String> = lines
            .into_iter()
            .map(|(first, line)| format!("#{first} {line}"))
            .collect();
        let length: usize = lines.iter().map(|line| line.len() + 1).sum();
        if size + length > READ_PAGE + 1 && !page.lines.is_empty() {
            page.more = true;
            return false;
        }
        size += length;
        page.lines.extend(lines);
        page.after = last;
        true
    };
    // A reply is stored masked whole (`agents::Recorder`); masked again for one stored before.
    let known = secrets::Secrets::new(&std::env::vars_os().collect(), values);
    let until = readable_to(daemon, &agent.id, values)?;
    let begun = saying(daemon, &agent.id, after, values)?;
    let id = begun
        .first()
        .and_then(|piece| message_id(&piece.data).map(str::to_owned));
    let mut said = (!begun.is_empty()).then_some(Said {
        id,
        pieces: begun,
        between: Vec::new(),
    });
    let mut read = after;
    'pages: loop {
        let mut events = daemon.read(|store| store.agent_events(&agent.id, read, 200))?;
        events.retain(|event| event.seq <= until);
        if events.is_empty() {
            break;
        }
        for event in events {
            read = event.seq;
            if let Some(said) = &mut said {
                let id = message_id(&event.data);
                if event.name == "agent.message" {
                    if said.id.as_deref() == id {
                        said.pieces.push(event);
                        continue;
                    }
                } else if !bounds_a_turn(&event.name) && said.goes_on(values) {
                    let line = conversation_line(&event.name, &event.data, &known);
                    said.between.push((event.seq, line));
                    continue;
                }
            }
            for lines in said
                .take()
                .into_iter()
                .flat_map(|said| said.lines(after, &known))
            {
                if !add(&mut page, lines) {
                    break 'pages;
                }
            }
            if event.name == "agent.message" {
                said = Some(Said {
                    id: message_id(&event.data).map(str::to_owned),
                    pieces: vec![event],
                    between: Vec::new(),
                });
                continue;
            }
            match conversation_line(&event.name, &event.data, &known) {
                Some(line) => {
                    if !add(&mut page, (vec![(event.seq, line)], event.seq)) {
                        break 'pages;
                    }
                }
                None => page.after = event.seq,
            }
        }
    }
    if !page.more {
        for lines in said.into_iter().flat_map(|said| said.lines(after, &known)) {
            if !add(&mut page, lines) {
                break;
            }
        }
    }
    Ok(page)
}

/// Lines a page holds together, each led by the number of its event, and the number of the last
/// event they cover.
type Lines = (Vec<(u64, String)>, u64);

/// A message being joined, or several with no id that a secret may lie across: its id, its pieces,
/// and the events recorded between them and after, each with its number and its line when it has
/// one.
struct Said {
    id: Option<String>,
    pieces: Vec<Event>,
    between: Vec<(u64, Option<String>)>,
}

/// An event of [`Said`] by itself: its line, when it has one.
fn alone((seq, line): &(u64, Option<String>)) -> Lines {
    (line.iter().map(|line| (*seq, line.clone())).collect(), *seq)
}

impl Said {
    /// Whether a piece that comes after another event is masked with these.
    fn goes_on(&self, values: &[String]) -> bool {
        self.id.is_some()
            || self
                .pieces
                .last()
                .is_some_and(|piece| secrets::goes_on(piece_of(piece), values))
    }

    /// What of the message, masked whole, comes after the event `after`: each line, and those of
    /// the events that came before the next one.
    fn lines(self, after: u64, known: &secrets::Secrets) -> Vec<Lines> {
        let texts: Vec<&str> = self.pieces.iter().map(piece_of).collect();
        let mut pieces = self
            .pieces
            .iter()
            .map(|piece| piece.seq)
            .zip(known.mask_pieces(&texts))
            .filter(|(seq, _)| *seq > after)
            .peekable();
        let mut between = self.between.as_slice();
        let mut all: Vec<Lines> = Vec::new();
        while let Some((first, mut text)) = pieces.next() {
            // What came before it goes by itself.
            let (now, later) = between.split_at(between.partition_point(|(at, _)| *at < first));
            all.extend(now.iter().map(alone));
            between = later;
            let (mut last, mut crossed) = (first, 0);
            while let Some((seq, piece)) = pieces.peek() {
                let ahead = between.partition_point(|(at, _)| at < seq);
                let said: usize = between[..ahead]
                    .iter()
                    .flat_map(|(_, line)| line)
                    .map(String::len)
                    .sum();
                // The lines a line of the message crosses go with it: they are kept few.
                if text.chars().count() + piece.chars().count() > LINE_CHARS
                    || said > LINE_CHARS
                    || (self.id.is_none() && ahead > crossed)
                {
                    break;
                }
                crossed = ahead;
                last = *seq;
                text.push_str(piece);
                pieces.next();
            }
            // A mask may be longer than what it hides.
            let mut lines: Vec<(u64, String)> = secrets::pieces(&text, LINE_CHARS)
                .into_iter()
                .map(|line| (first, format!("said: {line}")))
                .collect();
            let (with, later) = between.split_at(crossed);
            lines.extend(with.iter().flat_map(|event| alone(event).0));
            between = later;
            all.push((lines, last));
        }
        all.extend(between.iter().map(alone));
        all
    }
}

/// `text` masked of `known`, a part of it cut already: a secret a cut left the start of shows none
/// of it. A cut is said by `‹+12 chars›` ([`cut`]) or `…`.
fn mask_cut(text: &str, known: &secrets::Secrets) -> String {
    const CUTS: [char; 2] = ['‹', '…'];
    let masked = known.mask(text);
    masked
        .split_inclusive(CUTS)
        .map(|piece| match piece.strip_suffix(CUTS) {
            Some(before) => known.mask_cut_end(before) + &piece[before.len()..],
            None => piece.to_owned(),
        })
        .collect()
}

/// The page of the conversation of `agent` after the event `after`, and its name, as an agent outside
/// Flottille reads them (`flottille mcp`): masked of the secrets of its place, or why they cannot be
/// shown yet, a second later at most.
pub(crate) async fn read_by_an_agent(
    daemon: &Daemon,
    agent: &Agent,
    after: u64,
) -> Result<(String, Page), Failure> {
    let shown = Shown::read(daemon, std::slice::from_ref(agent)).await;
    match shown.values(agent) {
        Ok(values) => Ok((
            crate::late_words::mask_with(&named(agent), values),
            conversation(daemon, agent, after, values)?,
        )),
        Err(why) => Ok((
            format!("agent {}", agent.id),
            Page {
                lines: vec![format!("What it was told and said {why}.")],
                after,
                more: false,
            },
        )),
    }
}

/// The parts of `answer`, of `agent.status`, `agent.tree` or `agent.trees`, that each tell of one
/// agent, its `agent`.
fn told_of<'a>(answer: &'a mut Value, found: &mut Vec<&'a mut Value>) {
    if answer["agent"].is_object() {
        found.push(answer);
        return;
    }
    match answer {
        Value::Array(held) => {
            for value in held {
                told_of(value, found);
            }
        }
        Value::Object(held) => {
            for value in held.values_mut() {
                told_of(value, found);
            }
        }
        _ => {}
    }
}

/// `answer`, of `agent.status`, `agent.tree` or `agent.trees`, as an agent outside Flottille reads
/// it (`flottille mcp`), where the user's own clients read it as it is: masked of the secrets of the
/// places its agents work in, each waited for a second at most. Of an agent whose place cannot be
/// read, its state alone.
pub(crate) async fn told_to_an_agent(daemon: &Daemon, mut answer: Value) -> Result<Value, Failure> {
    let mut parts = Vec::new();
    told_of(&mut answer, &mut parts);
    let ids: Vec<&str> = parts
        .iter()
        .map(|part| part["agent"]["id"].as_str().unwrap_or_default())
        .collect();
    let agents: Vec<Option<Agent>> =
        daemon.read(|store| ids.iter().map(|id| store.agent(id)).collect())?;
    let found: Vec<Agent> = agents.iter().flatten().cloned().collect();
    let shown = Shown::read(daemon, &found).await;
    // All of them mask each part: an agent may be told of by the words of another.
    let values: Vec<String> = shown.0.values().flatten().flatten().cloned().collect();
    let known = secrets::Secrets::new(&std::env::vars_os().collect(), &values);
    for (part, agent) in parts.into_iter().zip(&agents) {
        // Only the user chooses where a session runs.
        if let Some(agent) = part["agent"].as_object_mut() {
            agent.remove("places");
        }
        let place = match agent {
            Some(agent) => shown.values(agent).map(drop),
            None => Err("cannot be shown: it is gone".to_owned()),
        };
        match place {
            Ok(()) => mask_texts(part, &known),
            Err(why) => state_alone(part, &why),
        }
    }
    Ok(answer)
}

/// What names an agent and its place, which a caller gives back: never masked, never words of an
/// agent.
const NAMES: [&str; 6] = ["id", "role", "project", "workspace", "parent", "state"];

/// Masks each text `value` holds, but the [`NAMES`].
fn mask_texts(value: &mut Value, known: &secrets::Secrets) {
    match value {
        Value::String(text) => *text = mask_cut(text, known),
        Value::Array(held) => held.iter_mut().for_each(|value| mask_texts(value, known)),
        Value::Object(held) => held
            .iter_mut()
            .filter(|(name, value)| !(value.is_string() && NAMES.contains(&name.as_str())))
            .for_each(|(_, value)| mask_texts(value, known)),
        _ => {}
    }
}

/// `part`, which tells of one agent, without its words, for `why`: a title and the line of a command
/// are some.
fn state_alone(part: &mut Value, why: &str) {
    let of = |name: &str| part["agent"][name].clone();
    let mut agent: serde_json::Map<String, Value> = NAMES
        .map(|name| (name.to_owned(), of(name)))
        .into_iter()
        .collect();
    agent.insert("depth".to_owned(), of("depth"));
    let name = format!("agent {}", agent["id"].as_str().unwrap_or_default());
    let doing = format!(
        "{}; what it does and says {why}",
        agent["state"].as_str().unwrap_or_default()
    );
    *part = json!({
        "agent": agent,
        "name": name,
        "line": format!("{name}, {doing}"),
        "doing": doing,
        "waiting_on": part["waiting_on"],
        "needs_user": part["needs_user"],
        "messages": [],
    });
}

/// [`state_alone`] of each agent `answer` tells of.
pub(crate) fn states_alone(answer: &mut Value, why: &str) {
    let mut parts = Vec::new();
    told_of(answer, &mut parts);
    for part in parts {
        state_alone(part, why);
    }
}

async fn read(
    daemon: &Daemon,
    grant: &Grant,
    caller: &Agent,
    id: &str,
    after: Option<u64>,
) -> Done {
    let child = child_of(daemon, caller, id)?;
    let values = match Shown::new(grant).of(daemon, &child).await {
        Ok(values) => values,
        Err(why) => {
            return Ok(Outcome::Done(format!(
                "The conversation of agent {} {why}.",
                child.id
            )));
        }
    };
    let Page { lines, after, more } =
        conversation(daemon, &child, after.unwrap_or(0), &values).map_err(failed)?;
    let mut text = format!("The conversation of {}:\n", named(&child));
    if lines.is_empty() {
        text.push_str("(nothing after this point)");
    } else {
        text.push_str(&lines.join("\n"));
    }
    if more {
        text.push_str(&format!(
            "\n\nMore follows: agent_status {{\"agent_id\": \"{}\", \"action\": \"conversation\", \
             \"after\": {after}}}",
            child.id
        ));
    } else {
        text.push_str(&format!(
            "\n\nThat is all for now; later, read on with after {after}."
        ));
    }
    Ok(Outcome::Done(text))
}

/// A line of a conversation, for an event that is one and no message, masked before it is cut.
fn conversation_line(name: &str, data: &Value, known: &secrets::Secrets) -> Option<String> {
    let text = |field: &str| {
        let whole = known.mask(data[field].as_str().unwrap_or_default());
        cut(&whole, LINE_CHARS)
    };
    Some(match name {
        "agent.prompted" => {
            // What a compaction sends the new session again was not said to it by anyone.
            let sent = flottille_core::prompt::without_replay(data);
            if sent.is_empty() {
                return None;
            }
            format!("sent: {}", cut(&known.mask(&sent), LINE_CHARS))
        }
        "agent.tool_call" if data["update"] != true => {
            format!("tool call: {}", text("title"))
        }
        "agent.tool_served" => format!(
            "{} ({})",
            data["tool"].as_str().unwrap_or_default(),
            data["outcome"].as_str().unwrap_or_default()
        ),
        "agent.turn_ended" => format!(
            "turn ended ({})",
            data["stop_reason"].as_str().unwrap_or_default()
        ),
        "agent.replaced" => format!("its session was replaced: {}", text("reason")),
        "agent.reported" => format!("reported: {}", text("text")),
        _ => return None,
    })
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct StopChild {
    agent_id: String,
}

/// What `agent_stop` names: one of the caller's children, stopped at once as ever, or a live
/// session of its project, ended only once the user allowed it, every time.
enum Stopped {
    Child(Agent),
    Session(Agent),
}

/// What `agent_stop` ends, or the refusal, before anything is asked: the caller itself, a child
/// of another session, an unknown id or a session that ended. A session of another project is
/// ended as one of the caller's: its own when it leads it, the user's to allow otherwise.
fn stopped(daemon: &Daemon, caller: &Agent, id: &str) -> Result<Stopped, Outcome> {
    // A caller of another machine stood in for here runs nothing: it is no agent to stop.
    let found = daemon
        .read(|store| store.agent(id))
        .map_err(failed)?
        .filter(|agent| !crate::across::is_stand_in(&agent.id));
    match found {
        None => Err(refused(format!(
            "refused: {id} names no agent: agent_stop ends one of your helpers or a session of \
             your project, named by its agent id"
        ))),
        // The agents an extension launched under the caller are the extension's, not its children.
        Some(agent)
            if crate::across::parent_of(daemon, &agent).as_deref() == Some(caller.id.as_str())
                && crate::extensions::hidden(daemon, &caller.id, &agent.id) =>
        {
            Err(not_a_child(daemon, caller, id))
        }
        Some(agent)
            if crate::across::parent_of(daemon, &agent).as_deref() == Some(caller.id.as_str()) =>
        {
            Ok(Stopped::Child(agent))
        }
        Some(agent) if agent.id == caller.id => Err(refused(format!(
            "refused: {id} is your own session: agent_stop ends another; end your turn instead"
        ))),
        Some(agent) if crate::bots::is_bot(daemon, &agent.id) => Err(refused(format!(
            "refused: {id} is a bot, not a session: a bot has no stop, only the user removes one"
        ))),
        Some(agent)
            if agent.parent_here().is_some() || crate::across::remote_child(daemon, &agent) =>
        {
            let why = format!(
                "refused: {id} is a helper of another session: it is stopped by its parent, never \
                 by you"
            );
            Err(refused(
                match crate::extensions::stops_with(daemon, caller, id) {
                    Some(how) => format!("{why}. {how}"),
                    None => why,
                },
            ))
        }
        Some(agent) => match not_the_users(daemon, &caller.id, &agent) {
            Some(why) => Err(refused(why)),
            None if agent.state.is_final() => Err(refused(format!(
                "refused: {} has {} already",
                named(&agent),
                agent.state.as_str()
            ))),
            None => Ok(Stopped::Session(agent)),
        },
    }
}

fn caller_of(daemon: &Daemon, grant: &Grant) -> Result<Agent, Outcome> {
    daemon
        .read(|store| store.agent(&grant.agent))
        .map_err(failed)?
        .ok_or_else(|| failed(format!("there is no agent {}", grant.agent)))
}

/// What `agent_stop` does, in words, for a session the user is asked to end: the session, where
/// it works, who started it, and what ending does; nothing for a child, stopped as ever. A call
/// that names nothing it may end is the refusal, before anything is asked.
pub async fn stop_says(
    daemon: &Arc<Daemon>,
    grant: &Grant,
    args: &Value,
) -> Result<crate::actions::Card, Outcome> {
    let asked: StopChild = arguments("agent_stop", args.clone())?;
    let caller = caller_of(daemon, grant)?;
    let Stopped::Session(session) = stopped(daemon, &caller, &asked.agent_id)? else {
        return Ok(crate::actions::Card::of_arguments(Vec::new()));
    };
    let place = match &session.workspace {
        Some(name) => format!("the workspace {name}"),
        None => "main".to_owned(),
    };
    let place = match session.project == caller.project {
        true => place,
        false => format!("{place} of project {}", session.project),
    };
    let starter = match session.launched_by.as_deref() {
        Some(id) if id == caller.id && session.led => "this agent, its parent".to_owned(),
        Some(id) if id == caller.id => "this agent for you: yours".to_owned(),
        None => "you, not by this agent".to_owned(),
        Some(id) => match daemon.read(|store| store.agent(id)) {
            Ok(Some(agent)) => format!("{}, not by this agent", named(&agent)),
            _ => format!("agent {id}, not by this agent"),
        },
    };
    let mut card = crate::actions::Card::of_arguments(vec![format!(
        "End the session {}, in {place}, started by {starter}: its tree, its runs and what was \
         queued for it are stopped; its workspace stays",
        named(&session)
    )]);
    // The sessions it leads end with it: the user reads them here, as the window's confirmation
    // lists them (`agent.ending`), before the end is allowed.
    let ending = ending(daemon, &session.id)
        .await
        .map_err(|failure| failed(failure.message))?;
    for led in ending["sessions"].as_array().into_iter().flatten() {
        let id = format!("agent {}", led["id"].as_str().unwrap_or_default());
        let title = match led["title"].as_str() {
            Some(title) => format!("\"{title}\" ({id})"),
            None => id.clone(),
        };
        let unsaved = match led["state"].as_str() {
            Some("clean") | None => String::new(),
            Some("uncommitted") => ", which holds uncommitted changes".to_owned(),
            Some("unpushed") => ", which holds commits not pushed".to_owned(),
            Some(_) => ", whose work cannot be checked".to_owned(),
        };
        card.says.push(format!(
            "It ends with it the session {title}, in project {}{unsaved}",
            led["project"].as_str().unwrap_or_default()
        ));
        // Held to by its id: a title that changed ends no other session, and whether it has work
        // unsaved changes as it works, which its workspace keeps.
        card.does.push(format!("It ends with it the session {id}"));
    }
    Ok(card)
}

/// Whether an `agent_stop` ends a session that is neither one of the caller's children nor one
/// it leads: the user is asked, every time, in every mode (`gate::end_session`).
pub fn ends_session(daemon: &Daemon, grant: &Grant, args: &Value) -> bool {
    session_ended(daemon, grant, args).is_some_and(|led| !led)
        && !ends_in_scope(daemon, grant, args)
}

/// Whether an `agent_stop` of a bot ends a session of its scope it does not lead: judged in its
/// mode, as the scope is its leave (`gate::end_in_scope`).
pub fn ends_in_scope(daemon: &Daemon, grant: &Grant, args: &Value) -> bool {
    let Some(asked) = serde_json::from_value::<StopChild>(args.clone()).ok() else {
        return false;
    };
    let Ok(caller) = caller_of(daemon, grant) else {
        return false;
    };
    match stopped(daemon, &caller, &asked.agent_id) {
        Ok(Stopped::Session(session)) => {
            !leads(&caller, &session)
                && crate::bots::covers_session(daemon, &caller.id, &session.id, &session.project)
        }
        _ => false,
    }
}

/// Whether an `agent_stop` ends a session the caller leads: judged as any call of its tree
/// (`gate::end_led`).
pub fn ends_led(daemon: &Daemon, grant: &Grant, args: &Value) -> bool {
    session_ended(daemon, grant, args).is_some_and(|led| led)
}

/// For an `agent_stop` that ends a session, whether the caller leads it; `None` for a child or a
/// call refused before anything is asked.
fn session_ended(daemon: &Daemon, grant: &Grant, args: &Value) -> Option<bool> {
    let asked = serde_json::from_value::<StopChild>(args.clone()).ok()?;
    let caller = caller_of(daemon, grant).ok()?;
    match stopped(daemon, &caller, &asked.agent_id).ok()? {
        Stopped::Session(session) => Some(leads(&caller, &session)),
        Stopped::Child(_) => None,
    }
}

/// Whether `caller` started `session` as `led` and still leads it: the session is its own to end
/// (`docs/tools.md`, "Ending another session"). A handed one, or one the user opened, is not.
pub fn leads(caller: &Agent, session: &Agent) -> bool {
    session.led && session.launched_by.as_deref() == Some(caller.id.as_str())
}

/// Whether `agent` is one of the user's sessions, those the sidebar holds (the window's
/// `Snapshot::launched`): a root of this machine, no child an agent of another machine launched
/// here, that no agent leads but a bot. One handed to the user or detached is theirs, and one a
/// bot launched is the user's too (`docs/bots.md`, "The sessions it launches"); a session another
/// session leads is that session's. A bot works on these only (`docs/bots.md`, "Its scope").
pub fn users_session(daemon: &Daemon, agent: &Agent) -> bool {
    agent.parent_here().is_none()
        && !crate::bots::is_bot(daemon, &agent.id)
        && !crate::across::remote_child(daemon, agent)
        && (!agent.led
            || agent.launched_by.is_none()
            || crate::bot_sessions::led_by_bot(daemon, agent))
}

/// The refusal of a bot's call on `session` when it is no session of the user's: a session
/// another session launched is its launcher's (`users_session`). `None` for any other caller,
/// and for a child, which its own refusal names.
pub fn not_the_users(daemon: &Daemon, caller: &str, session: &Agent) -> Option<String> {
    (crate::bots::acts_as_bot(daemon, caller)
        && session.parent_here().is_none()
        && !crate::across::remote_child(daemon, session)
        && !users_session(daemon, session))
    .then(|| {
        format!(
            "refused: {} is a session another session launched: it is that session's, which \
             reads, writes to and ends it; a bot works on the user's sessions only, those \
             sessions lists",
            session.id
        )
    })
}

/// `agent_stop`: one of the caller's children, or, once the user allowed it, a session of its
/// project, ended as the window's "End session" ends it.
fn stop(daemon: &Arc<Daemon>, caller: &Agent, args: Value) -> Done {
    let asked: StopChild = arguments("agent_stop", args)?;
    let child = match stopped(daemon, caller, &asked.agent_id)? {
        Stopped::Child(child) => child,
        Stopped::Session(session) => {
            // A session serving an open task of its bot's writes its handoff first (#2077).
            if let Some(said) = crate::bot_handoff::ask(daemon, caller, &session) {
                return Ok(Outcome::Done(said));
            }
            // A bot of this machine by its name; one of another, as its stand-in is named.
            let bot =
                crate::bots::covers_session(daemon, &caller.id, &session.id, &session.project)
                    .then(|| {
                        crate::bots::of_record(daemon, &caller.id)
                            .map(|bot| bot.name)
                            .or_else(|| crate::across::stand_in_name(caller))
                            .unwrap_or_else(|| named(caller))
                    });
            let reason = match (leads(caller, &session), bot) {
                (true, _) => format!("ended by its parent, {}", named(caller)),
                (false, Some(bot)) => format!("ended by the bot {bot}"),
                (false, None) => format!(
                    "ended at the request of the session {}, allowed by you",
                    named(caller)
                ),
            };
            stop_tree(daemon, &session.id, &reason);
            return Ok(Outcome::Done(format!(
                "Ended the session {} with its tree. Its workspace stays.",
                named(&session)
            )));
        }
    };
    if child.state.is_final() {
        return Ok(Outcome::Done(format!(
            "{} has {} already.",
            named(&child),
            child.state.as_str()
        )));
    }
    stop_tree(daemon, &child.id, "stopped by its parent");
    Ok(Outcome::Done(format!(
        "Stopped {} and its own helpers. Its workspace stays.",
        named(&child)
    )))
}

// Reporting and asking.

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Report {
    text: String,
    /// The bot's own act a session it leads waits for, its work done.
    waits_for: Option<String>,
}

/// The longest act a report waits for, in characters: `merge #12`, not a brief.
const WAITS_FOR_CHARS: usize = 200;

async fn report(daemon: &Arc<Daemon>, grant: &Grant, caller: &Agent, args: Value) -> Done {
    let asked: Report = arguments("report", args)?;
    // An agent an extension launched under a session reports to the extension: the session is
    // told nothing of it, so the tree's report would reach no one.
    if let Some(parent) = &caller.parent
        && crate::extensions::hidden(daemon, parent, &caller.id)
        && let Some((extension, _)) = crate::extensions::launched(daemon, &caller.id)
    {
        return Err(refused(format!(
            "refused: you report through the tool {0}, {{\"action\": \"report\", …}}, as your \
             instructions say: report reaches no one from you",
            extension.name
        )));
    }
    if asked.text.trim().is_empty() {
        return Err(refused("refused: the report is empty"));
    }
    // The handoff its bot asked for as it stops it (#2077): kept on the task, cut to its bound.
    if let Some(said) = crate::bot_handoff::reported(daemon, grant, caller, &asked.text) {
        return Ok(said);
    }
    if crate::routines::speaks_by_result(daemon, caller) {
        return Err(refused(
            "refused: this session is the run of a routine: what it found goes with \
             routine_result, once, at its end, and what it needs answered with ask",
        ));
    }
    let length = asked.text.chars().count();
    if length > REPORT_CHARS {
        return Err(refused(format!(
            "refused: the report is {length} characters, over {REPORT_CHARS}: say what was done \
             and what is left in fewer words, and put the details in a file of your place that \
             the report names"
        )));
    }
    // A child of an agent of another machine reports to it as to a parent here.
    let parented = caller.parent_here().is_some() || crate::across::remote_child(daemon, caller);
    if caller.reported_at.is_some() && parented {
        return Err(refused(
            "refused: you reported already: your session ends with this turn, end it now",
        ));
    }
    let waits_for = asked.waits_for.as_deref().map(str::trim);
    if let Some(act) = waits_for {
        if !crate::bot_sessions::led_by_bot(daemon, caller) {
            return Err(refused(
                "refused: waits_for is for a bot's child session: report without it",
            ));
        }
        if act.is_empty()
            || act.chars().count() > WAITS_FOR_CHARS
            || act.contains(|c: char| c.is_control())
        {
            return Err(refused(format!(
                "refused: waits_for is one line of {WAITS_FOR_CHARS} characters at most: the act \
                 of the bot you wait for (merge #12)"
            )));
        }
    }
    let env = std::env::vars_os().collect();
    let (said, late) = match crate::late_words::known(grant) {
        Ok(values) => {
            let mask = |text: &str| crate::late_words::mask_with(text, &values);
            let mut said = json!({"agent": caller.id, "text": mask(&asked.text)});
            if let Some(act) = waits_for {
                said["waits_for"] = mask(act).into();
            }
            (said, None)
        }
        // Its place does not answer: its words wait, and what is told now says so.
        Err(why) => {
            let words = (asked.text.as_str(), waits_for);
            let late = crate::late_words::report(daemon, caller, words, &why);
            late.map(|(said, late)| (said, Some(late)))
                .map_err(failed)?
        }
    };
    let text = said["text"].as_str().unwrap_or_default().to_owned();
    daemon
        .write(|store| {
            let (_, event) = store.change_agent(
                &caller.id,
                AgentChange {
                    reported_at: parented.then_some(Some(now_ms())),
                    ..AgentChange::default()
                },
                Some(("agent.reported", said)),
            )?;
            Ok(((), event))
        })
        .map_err(failed)?;
    if !parented {
        let mut went = report_went(daemon, caller);
        if waits_for.is_some() {
            went.push_str(
                " What you wait for is said with it: end your turn, you are woken after.",
            );
        }
        return Ok(comes_later(
            daemon,
            grant,
            caller,
            late,
            Outcome::Done(went),
        ));
    }
    // Its words are data: only the daemon names a ref its commits came back into.
    let mut body = format!(
        "reported:\n\n{}\n\n",
        flottille_core::prompt::unforged(&text)
    );
    body.push_str(&format!(
        "It worked in {}.",
        caller
            .workspace
            .as_ref()
            .map_or("the project folder".to_owned(), |w| format!(
                "workspace {w}, branch {}",
                grant.place.branch
            ))
    ));
    // Nothing of a place that does not answer is read.
    let read = late.is_none().then_some(&grant.place.repositories);
    for (path, folder) in read.into_iter().flatten() {
        if let Ok(commit) = git::output(
            folder,
            &["log", "-1", "--format=%h %s", "--end-of-options", "HEAD"],
            Class::Read,
        )
        .await
        {
            body.push_str(&format!(
                "\nLast commit in {path}: {}",
                secrets::mask(commit.trim(), &env)
            ));
        }
    }
    tell_parent(daemon, caller, "child-report", &body, approval::URGENT);
    let went = "Your report went to your parent. Your session ends with this turn: end it now.";
    Ok(comes_later(
        daemon,
        grant,
        caller,
        late,
        Outcome::Done(went.into()),
    ))
}

/// `went`, the answer of a report; that of one whose words wait (`late`) says so, and
/// they are told once the place of `caller` answers.
fn comes_later(
    daemon: &Arc<Daemon>,
    grant: &Grant,
    caller: &Agent,
    late: Option<crate::late_words::Late>,
    went: Outcome,
) -> Outcome {
    let Some(late) = late else {
        return went;
    };
    crate::late_words::report_comes(daemon, caller, &grant.place, late);
    crate::late_words::said_later(went)
}

/// What a root is answered of where its report went: to the agent that leads it and still follows
/// it, of this machine or of another, linked or not (its wake waits for that machine), a bot by
/// its name; to the user otherwise.
fn report_went(daemon: &Daemon, caller: &Agent) -> String {
    let followed = match crate::across::remote_led(daemon, caller) {
        true => crate::across::followed(daemon, caller),
        false => pilot_of(daemon, caller).is_some(),
    };
    if !followed {
        return "Your report went to the user.".to_owned();
    }
    let bot = caller
        .launched_by
        .as_deref()
        .and_then(|pilot| crate::bot_sessions::bot_named(daemon, pilot));
    let whom = match bot {
        Some(name) => name,
        None if crate::bot_sessions::led_by_bot(daemon, caller) => {
            "the bot, this session's parent".to_owned()
        }
        None => "your parent".to_owned(),
    };
    format!(
        "Your report went to {whom}, whole: it is read when this turn ends, or in a minute if it \
         goes on."
    )
}

/// `ask`'s arguments: one question with its options, or up to four (`docs/tools.md`, "ask").
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Asking {
    question: Option<String>,
    #[serde(default, deserialize_with = "question::or_null")]
    options: Vec<question::Choice>,
    #[serde(default, deserialize_with = "question::or_null")]
    multiple: bool,
    /// The number of a question of its that a message of the user's answered: it asks nothing.
    answered: Option<u64>,
    questions: Option<Vec<question::Question>>,
    /// A bot's: the run of its routine it asks this for, whose routine the card names.
    run: Option<String>,
}

/// `ask {"answered": n}`: the agent went on with a message of the user's that answered its question
/// `seq`, which no client could say (`docs/tools.md`, "Answering an ask"). Recorded, it closes the
/// question everywhere. Only what such a message may have answered: never a bot's question, whose
/// card alone answers it, nor one no message came after.
fn said_answered(daemon: &Arc<Daemon>, caller: &Agent, seq: u64) -> Done {
    let open = unanswered(daemon, &caller.id).unwrap_or_default();
    let Some(open_at) = open
        .iter()
        .find(|open| open["seq"] == seq)
        .and_then(|open| open["at"].as_u64())
    else {
        return Err(refused(format!(
            "refused: question #{seq} does not wait for the user"
        )));
    };
    let message = daemon
        .read(|store| store.last_deliveries_of(&caller.id, "user", 64))
        .map_err(failed)?
        .into_iter()
        .find(|message| {
            message.seen == Seen::Unknown
                && question::answered_ask(&message.id).is_none()
                && !flottille_core::prompt::is_replay(&message.id)
                && matches!(message.state.as_str(), "sending" | "sent")
                && message.sent_at.is_some_and(|sent| sent > open_at)
        });
    let Some(message) = message else {
        return Err(refused(format!(
            "refused: no message of the user's may have answered question #{seq}: it still waits \
             for its card"
        )));
    };
    let left = open.len() > 1
        || !pilot_questions(daemon, caller)
            .unwrap_or_default()
            .is_empty();
    daemon
        .write(|store| {
            let (_, event) = store.change_agent(
                &caller.id,
                AgentChange {
                    waiting_on_answer: (!left).then_some(false),
                    ..AgentChange::default()
                },
                Some((
                    "agent.answered",
                    json!({"agent": caller.id, "asked": seq, "by": "agent",
                        "message": message.id}),
                )),
            )?;
            Ok(((), event))
        })
        .map_err(failed)?;
    Ok(Outcome::Done(format!("Question #{seq} is closed.")))
}

fn ask(daemon: &Arc<Daemon>, grant: &Grant, caller: &Agent, tool: &str, args: Value) -> Done {
    let asked: Asking = arguments(tool, args)?;
    if let Some(seq) = asked.answered {
        if asked.question.is_some() || asked.questions.is_some() {
            return Err(refused(
                "refused: answered goes alone: ask your next question in another call",
            ));
        }
        return said_answered(daemon, caller, seq);
    }
    let questions = match (asked.question, asked.questions) {
        (Some(_), Some(_)) => {
            return Err(refused(
                "refused: question and questions are exclusive: one question, or questions for \
                 several",
            ));
        }
        (Some(one), None) => vec![question::Question {
            question: one,
            options: asked.options,
            multiple: asked.multiple,
        }],
        (None, Some(_)) if asked.multiple || !asked.options.is_empty() => {
            return Err(refused(
                "refused: options and multiple go with question: with questions, each has its own",
            ));
        }
        (None, Some(several)) => several,
        (None, None) => return Err(refused("refused: the question is empty")),
    };
    if let Some(why) = question::refusal(&questions) {
        return Err(refused(&why));
    }
    let routine = match &asked.run {
        None => None,
        Some(run) => Some(
            crate::routines::asked_for(daemon, &caller.id, run).ok_or_else(|| {
                refused(format!(
                    "refused: {run} is no run of a routine of yours: leave run out"
                ))
            })?,
        ),
    };
    match crate::late_words::known(grant) {
        Ok(values) => {
            let questions = crate::late_words::questions_masked(questions, &values);
            put_question(daemon, caller, questions, routine, ("", ""), &[])
        }
        Err(why) => crate::late_words::ask(daemon, caller, &grant.place, questions, routine, &why),
    }
}

/// Puts `questions`, masked, to whom `caller` asks. `mark` is a field of its event and its value,
/// for words that wait or that waited (`late_words`; none when it is empty), and `closed` the asks
/// this one stands for, which wait no more. `routine` is the one a bot asks it for, by its id and
/// its name: a client says it over the question; a run's own question names its own.
pub(crate) fn put_question(
    daemon: &Arc<Daemon>,
    caller: &Agent,
    questions: Vec<question::Question>,
    routine: Option<Value>,
    mark: (&str, &str),
    closed: &[u64],
) -> Done {
    let question = question::text(&questions);
    let pilot = pilot_of(daemon, caller);
    // The machine of the agent of another machine that started it, while it is off: the question
    // goes to the user instead.
    let mut offline = ["child", "led"]
        .into_iter()
        .find_map(|kind| crate::across::starter(daemon, caller, kind))
        .and_then(Result::err);
    let parented = caller.parent_here().is_some()
        || (crate::across::remote_child(daemon, caller) && offline.is_none());
    let to = match (parented, &pilot) {
        (true, _) => "parent",
        (false, Some(_)) => "pilot",
        (false, None) => "user",
    };
    let mut asked = json!({"agent": caller.id, "question": question, "questions": questions,
        "to": to, "pilot": pilot});
    if let Some(routine) = routine.or_else(|| named_routine(daemon, &caller.id)) {
        asked["routine"] = routine;
    }
    if let Some(machine) = &offline {
        asked["offline"] = json!(machine);
    }
    if !mark.0.is_empty() {
        asked[mark.0] = mark.1.into();
    }
    daemon
        .write_all(|store| {
            let mut events = Vec::new();
            let (_, event) = store.change_agent(
                &caller.id,
                AgentChange {
                    waiting_on_answer: Some(true),
                    ..AgentChange::default()
                },
                Some(("agent.asked", asked.clone())),
            )?;
            events.extend(event);
            for seq in closed {
                events.extend(self::closed(store, &caller.id, *seq, "shown")?);
            }
            Ok(((), events))
        })
        .map_err(failed)?;
    // The pilot's machine may have gone off between the check and the write, its questions moved
    // before this one was written: checked again, and moved too.
    let gone = pilot
        .as_ref()
        .and_then(|_| crate::across::starter(daemon, caller, "led"))
        .and_then(Result::err);
    if let (Some(pilot), Some(machine)) = (&pilot, gone) {
        if let Ok(Some(session)) = daemon.read(|store| store.agent(&caller.id)) {
            questions_to_user(daemon, &session, pilot, Some(&machine));
        }
        offline = Some(machine);
    } else if let Some(pilot) = pilot {
        return Ok(Outcome::Done(format!(
            "Your question went to agent {pilot}, this session's parent: it is told when your \
             turn ends, and its answer comes later as [flottille:session]. Go on with what does \
             not depend on it, or end your turn saying what you wait for."
        )));
    }
    if let Some(machine) = &offline {
        let whose = match crate::across::remote_child(daemon, caller) {
            true => "your parent",
            false => "the parent of this session",
        };
        return Ok(Outcome::Done(format!(
            "Your question was given to the user, as {machine} is offline, the machine of {whose}; \
             the answer comes later as a message. Go on with what does not depend on it, or end \
             your turn saying what you wait for."
        )));
    }
    if !parented {
        return Ok(Outcome::Done(
            "Your question was given to the user; the answer comes later as a message. Go on \
             with what does not depend on it, or end your turn saying what you wait for."
                .into(),
        ));
    }
    // One whose words wait is not to be answered yet.
    let body = match mark.0 == crate::late_words::UNREAD {
        true => format!("asks:\n\n{question}"),
        false => format!(
            "asks:\n\n{question}\n\nAnswer with agent_send {{\"agent_id\": \"{}\", \"message\": \
             \"…\"}}.",
            caller.id
        ),
    };
    tell_parent(
        daemon,
        caller,
        "child-question",
        &body,
        approval::BETWEEN_TURNS,
    );
    Ok(Outcome::Done(
        "Your question went to your parent; its answer comes later as [flottille:parent]. Go on \
         with what does not depend on it, or end your turn saying what you wait for."
            .into(),
    ))
}

/// The routine whose run, led by a bot, `agent` is of (`Store::asks_for_routine`).
fn named_routine(daemon: &Daemon, agent: &str) -> Option<Value> {
    daemon
        .read(|store| store.asks_for_routine(agent))
        .ok()
        .flatten()
}

/// The agent that leads `agent`'s session and still follows it: where its questions go
/// (`docs/tools.md`, "Where a question goes"). A pilot that ended its subscription, or whose
/// following is paused, is not woken, so the session's questions go to the user.
pub fn pilot_of(daemon: &Daemon, agent: &Agent) -> Option<String> {
    // An agent of another machine leads it while the link to that machine is up, and it still
    // follows it.
    if let Some(Ok(pilot)) = crate::across::starter(daemon, agent, "led") {
        return crate::across::followed(daemon, agent).then_some(pilot);
    }
    let pilot = agent.launched_by.as_ref().filter(|_| agent.led)?;
    crate::subscriptions::following(daemon, pilot, Some(&agent.id))
        .iter()
        .any(|following| following.seen["paused"] != true)
        .then(|| pilot.clone())
}

/// The user detaches a session from the agent that started it (`docs/tools.md`, "Detach"): the
/// agent's subscription ends and it is told once, the session becomes the user's alone and is
/// told so, at once. There is no undo.
pub fn detach(daemon: &Arc<Daemon>, id: &str) -> Result<Agent, Failure> {
    let session = daemon
        .read(|store| store.agent(id))?
        .ok_or_else(|| Failure::new("not-found", format!("there is no agent {id}")))?;
    // A bot's session is the user's already, and the relation is only who hears of its end.
    if crate::bot_sessions::led_by_bot(daemon, &session) {
        return Err(Failure::refused(format!(
            "{} was launched by a bot: there is nothing to take, a bot's session is already yours \
             to talk to and never ends with the bot",
            named(&session)
        )));
    }
    let Some(starter) = session.launched_by.clone() else {
        let why = match &session.detached_from {
            Some(from) => format!(
                "{} is already the user's alone, no longer tied to agent {from}, and there is no \
                 undo",
                named(&session)
            ),
            None => format!(
                "{}: no agent started it, so it is already the user's alone",
                named(&session)
            ),
        };
        return Err(Failure::new("invalid-params", why));
    };
    let followings = crate::subscriptions::following(daemon, &starter, Some(&session.id));
    // One write: no reader sees the followings ended while the session is still led.
    daemon.write_all(|store| {
        let mut events = Vec::new();
        for following in &followings {
            if store.unsubscribe(&following.id)? {
                events.push(store.append_event(
                    "subscription.ended",
                    json!({"agent": following.agent, "subscription": following.id,
                        "why": "detached"}),
                )?);
            }
        }
        let (_, event) = store.change_agent(
            &session.id,
            AgentChange {
                detached_from: Some(starter.clone()),
                ..AgentChange::default()
            },
            Some((
                "agent.detached",
                json!({"agent": session.id, "from": starter}),
            )),
        )?;
        events.extend(event);
        Ok(((), events))
    })?;
    daemon.mcp.detached(&session.id);
    // A pilot of another machine was asked its questions under its own id there.
    let remote = crate::across::caller_of(daemon, &session, "led");
    let moved = questions_to_user(
        daemon,
        &session,
        remote.as_deref().unwrap_or(&starter),
        None,
    );
    let title = session.title.clone().unwrap_or_else(|| session.id.clone());
    let starter_alive = daemon
        .read(|store| store.agent(&starter))
        .ok()
        .flatten()
        .is_some_and(|agent| !agent.state.is_final());
    // Its pilot there is told on its machine, and the launch is the user's on both: its pilot
    // reaches it no more as the session it leads.
    let starter_named = match crate::across::detached(daemon, &session, &title) {
        Some(named) => named,
        None => format!("agent {starter}"),
    };
    // The starter of a session started from another machine is a stand-in here, which nobody
    // reads: a handed session's pilot is told nothing, and a led one's was told across.
    let stood_in = crate::launches::launched_from(daemon, &session.id).is_some();
    if starter_alive && remote.is_none() && !stood_in {
        deliveries::deliver(
            daemon,
            &starter,
            "detached",
            Some(format!("detached-{starter}-from-{}", session.id)),
            &format!(
                "the user took the session \"{title}\" (agent {}): it is theirs alone, no longer \
                 your child. You are no longer woken by it, and writing to it now asks the user's \
                 leave.",
                session.id
            ),
            approval::BETWEEN_TURNS,
        );
    }
    if !session.state.is_final() {
        deliveries::deliver(
            daemon,
            &session.id,
            "detached",
            Some(format!("detached-{}", session.id)),
            &format!(
                "The user took this session from {starter_named}: it is now the user's alone. \
                 What you need answered goes through ask to the user, and writing to \
                 {starter_named} now asks the user's leave.{}",
                moved_said(moved)
            ),
            approval::BETWEEN_TURNS,
        );
    }
    daemon
        .read(|store| store.agent(id))?
        .ok_or_else(|| Failure::new("not-found", format!("there is no agent {id}")))
}

/// The pilot no longer reads `session` (it stopped following it, it ended, or the user detached
/// the session): the questions still open to it are asked again of the user (`agent.asked` to
/// the user, `moved_from` the pilot), which closes the pilot's, so that the session waits on the
/// user and the inbox shows them. How many went. `offline` names the pilot's machine when they
/// go because it is off (`docs/remote.md`, "Where a question goes when the parent is off").
pub fn questions_to_user(
    daemon: &Daemon,
    session: &Agent,
    pilot: &str,
    offline: Option<&str>,
) -> usize {
    if session.parent_here().is_some() || !session.waiting_on_answer || session.state.is_final() {
        return 0;
    }
    let open = unanswered_to(daemon, &session.id, "pilot").unwrap_or_default();
    for question in &open {
        let mut asked = json!({"agent": session.id, "question": question["question"],
            "questions": question["questions"], "to": "user", "pilot": null, "moved_from": pilot});
        moved_mark(daemon, question, &mut asked);
        if !question["routine"].is_null() {
            asked["routine"] = question["routine"].clone();
        }
        if let Some(machine) = offline {
            asked["offline"] = json!(machine);
        }
        let _ = daemon.write(|store| {
            let (_, event) = store.change_agent(
                &session.id,
                AgentChange::default(),
                Some(("agent.asked", asked.clone())),
            )?;
            Ok(((), event))
        });
    }
    open.len()
}

/// The ask `seq` of the agent `id` waits no more, though nobody answered it: `why` as
/// [`Store::asks_closed`] reads it.
pub(crate) fn closed(
    store: &mut Store,
    id: &str,
    seq: u64,
    why: &str,
) -> flottille_core::Result<Option<flottille_core::protocol::Event>> {
    let said = json!({"agent": id, "asked": seq, "why": why});
    let said = Some(("agent.answered", said));
    Ok(store.change_agent(id, AgentChange::default(), said)?.1)
}

/// `asked`, made of the open `question` for someone else, is told the words of that one too when they
/// still wait (`late_words`).
fn moved_mark(daemon: &Daemon, question: &Value, asked: &mut Value) {
    let mark = crate::late_words::mark_of(daemon, &question["seq"]);
    if mark.is_string() {
        asked[crate::late_words::UNREAD] = mark;
    }
}

/// The bot `from` that led `session` gave it back to `to`, the pilot that leads it again
/// (#2127): its questions still open to the bot are asked again of `to` (`agent.asked` to the
/// pilot, `moved_from` the bot), which closes the bot's, and `to` is woken by them as by any ask
/// of a session it leads, wherever it runs. How many went.
pub fn questions_to_pilot(daemon: &Arc<Daemon>, session: &Agent, from: &str, to: &str) -> usize {
    if session.parent_here().is_some() || !session.waiting_on_answer || session.state.is_final() {
        return 0;
    }
    let open = unanswered_to(daemon, &session.id, "pilot").unwrap_or_default();
    for question in &open {
        let mut asked = json!({"agent": session.id, "question": question["question"],
            "questions": question["questions"], "to": "pilot", "pilot": to, "moved_from": from});
        moved_mark(daemon, question, &mut asked);
        let _ = daemon.write(|store| {
            let (_, event) = store.change_agent(
                &session.id,
                AgentChange::default(),
                Some(("agent.asked", asked.clone())),
            )?;
            Ok(((), event))
        });
    }
    if !open.is_empty() {
        let said: Vec<String> = open
            .iter()
            .map(|question| {
                format!(
                    "> {}",
                    question["question"]
                        .as_str()
                        .unwrap_or("(several questions)")
                )
            })
            .collect();
        crate::subscriptions::wake_pilots(
            daemon,
            session,
            "asked you: its question was open to the bot it was the child of, which let it go.",
            &said.join("\n"),
        );
    }
    open.len()
}

/// What a session its pilot no longer reads is told of its questions that went to the user.
pub fn moved_said(moved: usize) -> String {
    match moved {
        0 => String::new(),
        1 => " Your question still open went to the user.".into(),
        n => format!(" Your {n} questions still open went to the user."),
    }
}

/// The pilot stopped following the session it leads (`forge unsubscribe`, or the user's Cancel):
/// the session stays led, but its questions now go to the user, those still open to the pilot
/// too, and it is told once.
pub fn unfollowed(daemon: &Arc<Daemon>, following: &Subscription) {
    let Some(id) = following.target["session"].as_str() else {
        return;
    };
    let Ok(Some(session)) = daemon.read(|store| store.agent(id)) else {
        // A session it leads on another machine: that machine is told.
        crate::across::following(daemon, &following.agent, id, "ended");
        return;
    };
    if session.state.is_final()
        || !session.led
        || session.launched_by.as_deref() != Some(following.agent.as_str())
    {
        return;
    }
    let moved = questions_to_user(daemon, &session, &following.agent, None);
    let name = match daemon.read(|store| store.agent(&following.agent)) {
        Ok(Some(pilot)) => named(&pilot),
        _ => format!("agent {}", following.agent),
    };
    deliveries::deliver(
        daemon,
        &session.id,
        "unfollowed",
        Some(format!("unfollowed-{}-{}", session.id, following.id)),
        &format!(
            "{name}, the parent of this session, no longer follows it: what you need answered now \
             goes through ask to the user.{}",
            moved_said(moved)
        ),
        approval::BETWEEN_TURNS,
    );
}

/// The pilot ended for good: the sessions it leads end with it, in its project and in others,
/// and each one's own led sessions in turn, since it ends as any session does. A led session the
/// user kept was detached before and is no one's to end. A pilot that failed ends nothing: it can
/// be resumed, and its sessions go on led by it.
fn end_led(daemon: &Arc<Daemon>, pilot: &Agent) {
    // A bot never stops, and the sessions it launched are the user's: none ends with it.
    if crate::bots::is_bot(daemon, &pilot.id) {
        return;
    }
    for session in led_by_pilot(daemon, &pilot.id) {
        stop_tree(daemon, &session.id, ITS_PILOT_ENDED);
    }
}

/// Why a led session ended with its pilot.
pub const ITS_PILOT_ENDED: &str = "its parent ended";
/// Why a child ended with its parent.
pub const ITS_PARENT_STOPPED: &str = "its parent stopped";
/// Why a child ended as its parent failed.
pub const ITS_PARENT_FAILED: &str = "its parent failed";
/// Why a child that reported ends: its report told its parent, and brought its commits back.
const REPORTED: &str = "it reported";

/// The sessions that end with `pilot`'s end, its led sessions and theirs in turn, the oldest
/// first: what the user is told before they confirm.
fn led_by_pilot(daemon: &Daemon, pilot: &str) -> Vec<Agent> {
    let agents = daemon.read(|store| store.agents()).unwrap_or_default();
    let mut found: Vec<Agent> = Vec::new();
    let mut pilots = vec![pilot.to_owned()];
    while let Some(pilot) = pilots.pop() {
        let sessions: Vec<&Agent> = agents
            .iter()
            .filter(|agent| {
                agent.led
                    && agent.launched_by.as_deref() == Some(pilot.as_str())
                    && !agent.state.is_final()
            })
            .collect();
        for session in sessions {
            pilots.push(session.id.clone());
            found.push(session.clone());
        }
    }
    found
}

/// Until when the End confirmation reads the repositories standing in the workspaces of all the
/// sessions it lists: less than a machine waits for another's (`across::LOSSES_WAIT`).
pub(crate) fn ending_read_by() -> tokio::time::Instant {
    let limit = std::time::Duration::from_secs(2);
    tokio::time::Instant::now() + crate::test_time::tuned("FLOTTILLE_TEST_ENDING_MS", limit)
}

/// `agent.ending`: the led sessions the end of `id` would end, by title and project, each with
/// what its workspace holds that is not saved (`clean`, `uncommitted`, `unpushed` or `unknown`,
/// as `project.removal` says it). Nothing is changed.
pub async fn ending(daemon: &Arc<Daemon>, id: &str) -> Result<Value, Failure> {
    let mut sessions = Vec::new();
    let by = ending_read_by();
    for session in led_by_pilot(daemon, id) {
        let (state, losses) = losses_of(daemon, &session, by).await;
        sessions.push(json!({
            "id": session.id,
            "title": session.title,
            "project": session.project,
            "workspace": session.workspace,
            "state": state,
            "losses": losses,
        }));
    }
    // Those it leads on other machines end there with it: their work is read there, each machine
    // asked at once, the answer awaited no longer than a bounded wait.
    let pilots = std::iter::once(id.to_owned()).chain(
        led_by_pilot(daemon, id)
            .into_iter()
            .map(|session| session.id),
    );
    let elsewhere: Vec<_> = pilots
        .flat_map(|pilot| crate::across::led_elsewhere_by(daemon, &pilot))
        .collect();
    let until = tokio::time::Instant::now() + crate::across::LOSSES_WAIT;
    let answers = futures::future::join_all(
        elsewhere
            .iter()
            .map(|(launch, _)| crate::across::losses_there(daemon, launch, until)),
    )
    .await;
    for ((launch, machine), answer) in elsewhere.iter().zip(answers) {
        let (state, losses) = answer.unwrap_or_else(|| {
            (
                "unknown".to_owned(),
                vec![format!("unknown (on {machine})")],
            )
        });
        sessions.push(json!({
            "id": launch.agent,
            "title": launch.asked["title"],
            "project": launch.asked["there"]["project"].as_str().unwrap_or(&launch.project),
            "workspace": launch.workspace,
            "machine": machine,
            "state": state,
            "losses": losses,
        }));
    }
    Ok(json!({"agent": id, "sessions": sessions}))
}

/// What the workspace of the session `session` holds that is not saved, as `project.removal` says
/// it (`clean`, `uncommitted`, `unpushed` or `unknown`), each loss as a sentence. A repository
/// standing in it that is not read `by` then is said whole.
pub(crate) async fn losses_of(
    daemon: &Daemon,
    session: &Agent,
    by: tokio::time::Instant,
) -> (&'static str, Vec<String>) {
    let workspace = match &session.workspace {
        Some(name) => daemon
            .read(|store| store.workspace(&session.project, name))
            .ok()
            .flatten(),
        None => None,
    };
    match workspace {
        Some(workspace) => match workspaces::loss_state(daemon, &workspace, Some(by)).await {
            Ok(found) => found,
            Err(failure) => ("unknown", vec![failure.message]),
        },
        None => ("clean", Vec::new()),
    }
}

// Requests.

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Answer {
    request_id: u64,
    decision: Choice,
    why: String,
    /// The machine a child of the caller runs on, which holds the request.
    machine: Option<String>,
}

#[derive(Deserialize, PartialEq)]
#[serde(rename_all = "snake_case")]
enum Choice {
    Forward,
    Deny,
}

fn answer(daemon: &Arc<Daemon>, caller: &Agent, args: Value) -> Done {
    let asked: Answer = arguments("approval_answer", args)?;
    let number = asked.request_id;
    // A request of another machine is answered there (`across::call`): none of the caller's
    // children runs on this one.
    if let Some(machine) = &asked.machine {
        return Err(refused(format!(
            "refused: no helper of yours runs on {}: request #{number} is not held by this agent \
             there; leave machine out for a request of this machine",
            machine.chars().take(64).collect::<String>()
        )));
    }
    daemon
        .read(|store| store.request(number))
        .map_err(failed)?
        .filter(|r| r.held_by == caller.id && r.state == approval::RequestState::Pending)
        .ok_or_else(|| {
            refused(format!(
                "refused: request #{number} is not held by this agent: you answer only the \
                 pending requests that reach you as [flottille:child-asks]"
            ))
        })?;
    let why = asked.why.trim();
    if why.is_empty() {
        return Err(refused(
            "refused: say why in one sentence: it goes with your answer",
        ));
    }
    let why = secrets::mask(why, &std::env::vars_os().collect());
    if asked.decision == Choice::Deny {
        let decided = daemon
            .write(|store| {
                Ok(match store.decide(number, Decision::Deny, &caller.id)? {
                    Some((request, event)) => (Some(request), Some(event)),
                    None => (None, None),
                })
            })
            .map_err(failed)?
            .ok_or_else(|| refused(format!("refused: request #{number} was answered meanwhile")))?;
        approvals::store_answer(
            daemon,
            &decided,
            "refused",
            &format!(
                "Request #{number} ({}) was refused by {}: {why}. Nothing was done.",
                decided.tool,
                if decided.agent == caller.id {
                    "you".to_owned()
                } else {
                    named(caller)
                }
            ),
        );
        return Ok(Outcome::Done(format!(
            "Request #{number} is refused; the agent that asked is told why."
        )));
    }
    // A child an agent of another machine launched forwards to it.
    let above = caller
        .parent_here()
        .map(str::to_owned)
        .or_else(|| crate::across::caller_of(daemon, caller, "child"));
    let to = above.clone().unwrap_or_else(|| approval::USER.to_owned());
    let forwarded = daemon
        .write(|store| {
            Ok(match store.forward(number, &caller.id, &why, &to)? {
                Some((request, event)) => (Some(request), Some(event)),
                None => (None, None),
            })
        })
        .map_err(failed)?
        .ok_or_else(|| refused(format!("refused: request #{number} was answered meanwhile")))?;
    if above.is_none() {
        return Ok(Outcome::Done(format!(
            "Request #{number} went to the user, with your why. Its answer comes to the agent \
             that asked."
        )));
    }
    asks_parent(daemon, &forwarded);
    Ok(Outcome::Done(format!(
        "Request #{number} went to your parent, with your why. You cannot answer it any more."
    )))
}

/// Tells the agent that holds the request, a parent, that it is held for it (`child-asks`).
pub fn asks_parent(daemon: &Arc<Daemon>, request: &Request) {
    // A parent of another machine is told there.
    if crate::across::asks_parent(daemon, request) {
        return;
    }
    let Ok(Some(holder)) = daemon.read(|store| store.agent(&request.held_by)) else {
        return;
    };
    let Ok(Some(asker)) = daemon.read(|store| store.agent(&request.agent)) else {
        return;
    };
    let mut body = format!(
        "Request #{} of {}: a call held by the gate, which has not happened.\nThe call: {} {}\n\
         Held because: {}.",
        request.number,
        named(&asker),
        request.tool,
        request.to_json()["call"],
        request.reasons.join("; ")
    );
    for forward in &request.forwards {
        let by = daemon
            .read(|store| store.agent(&forward.by))
            .ok()
            .flatten()
            .map_or_else(|| forward.by.clone(), |a| named(&a));
        body.push_str(&format!("\nForwarded by {by}: {}", forward.why));
    }
    body.push_str(&format!(
        "\n\nAnswer with approval_answer {{\"request_id\": {}, \"decision\": \"forward\" or \
         \"deny\", \"why\": \"…\"}}. You cannot allow it: forward it when {} should decide.",
        request.number,
        if holder.parent_here().is_some() {
            "your parent"
        } else {
            "the user"
        }
    ));
    deliveries::deliver(
        daemon,
        &holder.id,
        "child-asks",
        Some(format!("asks-{}-{}", request.number, holder.id)),
        &body,
        approval::URGENT,
    );
}

// What the parent is told, and ends.

/// A delivery to the agent's parent about it: `text` follows its name. Nothing for a root.
pub fn tell_parent(daemon: &Arc<Daemon>, child: &Agent, kind: &str, text: &str, urgency: &str) {
    let Some(parent) = child.parent_here() else {
        // A child an agent of another machine launched: told there, its commits going back
        // with its report.
        if crate::across::remote_child(daemon, child) {
            crate::across::tell(
                daemon,
                &child.id,
                kind,
                &format!("Your helper {} {text}", named(child)),
                urgency,
                // Its commits go back with its report or its failure: never left there.
                matches!(kind, "child-report" | "child-failed"),
                matches!(kind, "child-report" | "child-failed"),
            );
        }
        return;
    };
    // The agents an extension launched under a session are the extension's: it tells the
    // session what they found, the session is never told of them as of its children.
    if crate::extensions::hidden(daemon, parent, &child.id) {
        return;
    }
    deliveries::deliver(
        daemon,
        parent,
        kind,
        None,
        &format!("Your helper {} {text}", named(child)),
        urgency,
    );
}

/// Why a bot's agent ended with a turn of no report.
const ENDED_WITHOUT_REPORT: &str = "ended without a report: its turn ended and a bot's agent does \
     not wait";

/// [`stop_tree`], saying whether the agent was still running, and so ended now.
fn stop_tree_ended(daemon: &Arc<Daemon>, id: &str, reason: &str) -> bool {
    let running = daemon
        .read(|store| store.agent(id))
        .ok()
        .flatten()
        .is_some_and(|agent| !agent.state.is_final());
    stop_tree(daemon, id, reason);
    running
}

/// The agent and its tree end, deepest first: each stops, and what was queued for it is
/// superseded.
pub fn stop_tree(daemon: &Arc<Daemon>, id: &str, reason: &str) {
    let mut tree = descendants(daemon, id);
    tree.sort_by_key(|agent| std::cmp::Reverse(agent.depth));
    for agent in &tree {
        end(daemon, &agent.id, AgentState::Ended, ITS_PARENT_STOPPED);
    }
    end(daemon, id, AgentState::Ended, reason);
}

/// The agent fails: its tree ends, and its parent is told, with its last messages, masked of the
/// secrets of its place, read before (`subscriptions::telling`).
pub fn fail_tree(daemon: &Arc<Daemon>, id: &str, reason: &str) {
    let mut tree = descendants(daemon, id);
    tree.sort_by_key(|agent| std::cmp::Reverse(agent.depth));
    for agent in &tree {
        end(daemon, &agent.id, AgentState::Ended, ITS_PARENT_FAILED);
    }
    let reason = secrets::mask(reason, &std::env::vars_os().collect());
    if !end(daemon, id, AgentState::Failed, &reason) {
        return;
    }
    let Ok(Some(agent)) = daemon.read(|store| store.agent(id)) else {
        return;
    };
    let mut text = format!("failed: {reason}.");
    let known = crate::mcp::grant_of(daemon, &agent)
        .and_then(|grant| crate::mcp::secrets_read(&grant.place));
    let values = known.as_deref().unwrap_or_default();
    let messages = last_messages_between(daemon, id, 0, u64::MAX, values);
    match known {
        _ if messages.is_empty() => {}
        Ok(values) => {
            text.push_str("\nIts last messages:");
            text.push_str(&quoted(&messages, &values, "\n> "));
        }
        Err(why) => {
            let reader = match crate::bots::is_bot_child(daemon, &agent) {
                true => format!("session_read {{\"session\": \"{id}\"}}"),
                false => format!("agent_status {{\"agent_id\": \"{id}\"}}"),
            };
            text.push_str(&format!(
                "\nIts last messages {NOT_YET} ({why}): {reader} shows them once they can."
            ));
        }
    }
    // Its launch is waiting for its session and answers with the failure: told once.
    if daemon.opening.lock().unwrap().contains(id) {
        return;
    }
    tell_parent(daemon, &agent, "child-failed", &text, approval::URGENT);
}

/// The ids of the agents of the tree under `root`, `root` first, ended ones too.
pub fn ids(daemon: &Daemon, root: &str) -> Result<Vec<String>, Failure> {
    let mut found = vec![root.to_owned()];
    let mut at = 0;
    while let Some(parent) = found.get(at).cloned() {
        let children = daemon.read(|store| store.children(&parent))?;
        found.extend(children.into_iter().map(|child| child.id));
        at += 1;
    }
    Ok(found)
}

/// The ids of the agents `agent.tree` shows under `root`, `root` first, ended ones too: its tree
/// and, at any depth, the sessions an agent of it launched to last (a led session) with theirs.
pub fn ids_with_launches(daemon: &Daemon, root: &str) -> Result<Vec<String>, Failure> {
    let all = daemon.read(Store::agents)?;
    let mut found = vec![root.to_owned()];
    let mut seen: std::collections::HashSet<String> = found.iter().cloned().collect();
    let mut at = 0;
    while let Some(parent) = found.get(at).cloned() {
        let children = daemon.read(|store| store.children(&parent))?;
        let lasting = all.iter().filter(|a| launched_lasting(a, &parent)).cloned();
        for agent in children.into_iter().chain(lasting) {
            if seen.insert(agent.id.clone()) {
                found.push(agent.id);
            }
        }
        at += 1;
    }
    Ok(found)
}

/// Every agent below this one that has not ended.
pub fn descendants(daemon: &Daemon, id: &str) -> Vec<Agent> {
    let mut found = Vec::new();
    let mut parents = vec![id.to_owned()];
    while let Some(parent) = parents.pop() {
        for child in daemon
            .read(|store| store.children(&parent))
            .unwrap_or_default()
        {
            parents.push(child.id.clone());
            if !child.state.is_final() {
                found.push(child);
            }
        }
    }
    found
}

/// Ends one agent: its state, its queued deliveries, its process and its runs. Whether it was
/// still going.
fn end(daemon: &Arc<Daemon>, id: &str, state: AgentState, reason: &str) -> bool {
    let Ok(Some(agent)) = daemon.read(|store| store.agent(id)) else {
        return false;
    };
    if agent.state.is_final() {
        return false;
    }
    let event = if state == AgentState::Failed {
        "agent.failed"
    } else {
        "agent.ended"
    };
    agents::change(
        daemon,
        id,
        state,
        Some(reason.to_owned()),
        Some((event, json!({"reason": reason}))),
    );
    crate::extensions::heard(
        daemon,
        &[(
            event,
            json!({"agent": id, "project": agent.project, "reason": reason}),
        )],
    );
    // A bot comes back by itself: what its wakes told it, and no turn took, waits for it.
    let kept = crate::bots::is_bot(daemon, id).then_some(crate::subscriptions::WAKES_TOLD);
    let _ = daemon.write(|store| Ok(((), store.supersede(id, kept)?)));
    // Nobody is left to answer what it asked, nor to answer what it held: nobody sees them.
    let _ = daemon.write_all(|store| {
        let events = store.cancel_requests(id, &format!("agent {id} {}", state.as_str()))?;
        Ok(((), events))
    });
    // A launch of another machine's agent held for the user, whose request just went with it.
    crate::launches::cancelled(daemon, id);
    deliveries::forget(daemon, id);
    // The browser tabs it opened close with it (#1846).
    crate::extensions::agent_ended(daemon, id);
    crate::subscriptions::ended(daemon, id);
    crate::bot_handoff::ended(daemon, id, state, reason);
    let why = match state {
        AgentState::Failed => format!("failed: {reason}"),
        _ => format!("ended: {reason}"),
    };
    let reports = agent
        .led
        .then(|| crate::subscriptions::reports_at_end(daemon, &agent))
        .flatten();
    crate::subscriptions::followed_ended(daemon, &agent, &why, reports.as_deref());
    // Its pilot on another machine is told, as one here is, unless it ended with its pilot.
    if crate::across::remote_led(daemon, &agent) && crate::routines::ends_by_result(daemon, &agent)
    {
        // The end of a run of a bot's routine is told by the routine, once: that machine only ends
        // its following of it.
        let (kind, urgency) = (crate::across::RUN_ENDED, approval::BETWEEN_TURNS);
        crate::across::tell(daemon, id, kind, "", urgency, false, true);
    } else if crate::across::remote_led(daemon, &agent) && reason != ITS_PILOT_ENDED {
        crate::across::tell(
            daemon,
            id,
            crate::subscriptions::TURN_ENDED,
            // As the wake of a session led here says it.
            &crate::subscriptions::wake_body(
                daemon,
                &agent,
                &format!("{why}. Your following of it is over."),
                reports.as_deref(),
            ),
            approval::BETWEEN_TURNS,
            // Commits made since its last report go back with its end.
            true,
            true,
        );
    }
    // A child an agent of another machine launched, stopped but by its parent's own end: its
    // parent is told there, with the commits it made since its last report.
    if state == AgentState::Ended
        && crate::across::remote_child(daemon, &agent)
        && ![ITS_PARENT_STOPPED, ITS_PARENT_FAILED, REPORTED].contains(&reason)
    {
        crate::across::tell(
            daemon,
            id,
            "child-ended",
            &format!("Your helper {} ended: {reason}.", named(&agent)),
            approval::BETWEEN_TURNS,
            true,
            true,
        );
    }
    if state == AgentState::Ended {
        end_led(daemon, &agent);
    }
    // What it started on other machines stops there as it would here.
    crate::across::ended(daemon, id, state == AgentState::Failed);
    agents::tell(daemon, id, Order::Stop);
    let (daemon, id) = (daemon.clone(), id.to_owned());
    tokio::spawn(async move { crate::runs::stop_runs_of(&daemon, &id).await });
    true
}

/// The kind of the delivery that reminds a pilot of a led session whose work is integrated.
pub const LED_INTEGRATED: &str = "led-integrated";

/// At the end of a turn of a led session or of its pilot: each led session among them that
/// reported, is idle, and whose work is integrated in its base reminds its
/// pilot once to stop it and remove its workspace (`docs/tools.md`, "Following a session").
fn remind_integrated(daemon: &Arc<Daemon>, agent: &Agent) {
    let sessions: Vec<Agent> = daemon
        .read(|store| store.agents())
        .unwrap_or_default()
        .into_iter()
        .filter(|session| session.led && session.workspace.is_some())
        .filter(|session| {
            session.id == agent.id || session.launched_by.as_deref() == Some(agent.id.as_str())
        })
        .collect();
    if sessions.is_empty() {
        return;
    }
    let daemon = daemon.clone();
    tokio::spawn(async move {
        for session in sessions {
            remind_once(&daemon, &session).await;
        }
    });
}

/// The led sessions whose check found the forge asked too recently, or found their work not
/// integrated yet, and when it may be asked again: checked then by the sweep, since neither of
/// the two may end a turn before (a pull request merged later, both idle).
static CHECK_AGAIN: std::sync::LazyLock<std::sync::Mutex<std::collections::HashMap<String, u64>>> =
    std::sync::LazyLock::new(Default::default);

/// From the sweep: the led sessions whose check may run again are checked, a turn ending or
/// not, while their pilot is idle too (a pilot's turn checks them again when it ends).
pub fn remind_integrated_due(daemon: &Arc<Daemon>) {
    let now = now_ms();
    let mut due = Vec::new();
    CHECK_AGAIN
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .retain(|id, until| {
            let over = *until <= now;
            if over {
                due.push(id.clone());
            }
            !over
        });
    if due.is_empty() {
        return;
    }
    let daemon = daemon.clone();
    tokio::spawn(async move {
        for id in due {
            let Ok(Some(session)) = daemon.read(|store| store.agent(&id)) else {
                continue;
            };
            // A pilot of another machine is told between its turns there, whatever its
            // stand-in here says.
            let pilot_idle = session.launched_by.as_deref().is_some_and(|pilot| {
                crate::across::is_stand_in(pilot)
                    || matches!(
                        daemon.read(|store| store.agent(pilot)),
                        Ok(Some(pilot)) if pilot.state == AgentState::Idle
                    )
            });
            if pilot_idle {
                remind_once(&daemon, &session).await;
            }
        }
    });
}

async fn remind_once(daemon: &Arc<Daemon>, session: &Agent) {
    let (Some(pilot), Some(workspace)) = (&session.launched_by, &session.workspace) else {
        return;
    };
    let id = format!("{LED_INTEGRATED}-{}", session.id);
    if !matches!(daemon.read(|store| store.delivery(&id)), Ok(None)) {
        return;
    }
    let idle = matches!(
        daemon.read(|store| store.agent(&session.id)),
        Ok(Some(now)) if now.state == AgentState::Idle && now.led
    );
    let reported = daemon
        .read(|store| store.last_agent_events(&session.id, "agent.reported", 1))
        .is_ok_and(|events| !events.is_empty());
    if !idle || !reported {
        return;
    }
    let branch = match crate::workspaces::integrated(daemon, &session.project, workspace).await {
        Ok(Some(branch)) => branch,
        Ok(None) => return,
        Err(until) => {
            CHECK_AGAIN
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .insert(session.id.clone(), until);
            return;
        }
    };
    // The pilot's workspace tool reaches its own project's workspaces: a session led from another
    // project is stopped, and its workspace is left to that session and its project (a workspace
    // of the same name in the pilot's project is none of this one).
    let across = matches!(
        daemon.read(|store| store.agent(pilot)),
        Ok(Some(pilot)) if pilot.project != session.project
    );
    let text = match across {
        true => format!(
            "{} reported and its branch is in {branch}: stop it. Its workspace {workspace} is in \
             project {}, which your workspace tool does not reach: it is that session's, or that \
             project's, to remove, never one of yours",
            named(session),
            session.project
        ),
        false => format!(
            "{} reported and its branch is in {branch}: stop it and remove its workspace?",
            named(session)
        ),
    };
    // A pilot of another machine is told there, through its stand-in here.
    deliveries::deliver(
        daemon,
        pilot,
        LED_INTEGRATED,
        Some(id),
        &text,
        approval::BETWEEN_TURNS,
    );
}

/// What follows the end of an agent's turn, for a child: a reported child ends; one that ended
/// its turn without reporting, with nothing to wait for, is reminded once, then its parent is
/// told it went idle.
pub fn after_turn(daemon: &Arc<Daemon>, id: &str, stop_reason: &str) {
    let Ok(Some(agent)) = daemon.read(|store| store.agent(id)) else {
        return;
    };
    if agent.state.is_final() {
        return;
    }
    if agent.parent_here().is_none() && !crate::across::remote_child(daemon, &agent) {
        // The turn of its handoff, or the one cut for it: it ends, and nothing else follows.
        if crate::bot_handoff::turn_ended(daemon, &agent, stop_reason) {
            return;
        }
        crate::subscriptions::turn_ended(daemon, &agent, stop_reason);
        crate::bot_sessions::turn_ended(daemon, &agent, stop_reason);
        crate::bot_tell::turn_ended(daemon, &agent.id, stop_reason);
        crate::bot_talk::follow(daemon, &agent.id, crate::bot_talk::Now::Ended);
        remind_integrated(daemon, &agent);
        crate::routines::turn_ended(daemon, &agent, stop_reason);
        // Last: what the lines above sent it makes it go on.
        crate::notifications::turn_ended(daemon, id, stop_reason);
        return;
    }
    if agent.reported_at.is_some() {
        stop_tree(daemon, id, REPORTED);
        return;
    }
    // A cancelled turn is followed by what cancelled it.
    if stop_reason != "end_turn" {
        return;
    }
    // Its usage limit stopped it: it goes on by itself, and its parent is told, unless the limit
    // is its own too.
    if crate::quota::waits(daemon, id) {
        let parent = agent
            .parent_here()
            .and_then(|parent| daemon.read(|store| store.agent(parent)).ok().flatten());
        if !parent.is_some_and(|parent| crate::quota::limited(daemon, &parent))
            && let Some(told) = crate::quota::told(daemon, &agent)
        {
            tell_parent(daemon, &agent, "child-idle", &told, approval::BETWEEN_TURNS);
        }
        return;
    }
    let queued = daemon
        .read(|store| store.deliveries(id, "queued"))
        .unwrap_or_default();
    let asking = daemon
        .read(|store| store.pending_requests_of(id))
        .is_ok_and(|requests| !requests.is_empty());
    // An agent whose children still run waits for their reports, which wake it.
    let children_run = daemon
        .read(|store| store.children(id))
        .is_ok_and(|children| children.iter().any(|child| !child.state.is_final()));
    if !queued.is_empty() || asking || agent.waiting_on_answer || children_run {
        return;
    }
    // A bot's agent is one-shot: its turn over with nothing it waits for, it ends, reported or
    // not, and its bot is told.
    if crate::bots::is_bot_child(daemon, &agent) {
        let last = last_messages(daemon, id)
            .pop()
            .map(|m| {
                let reader = format!("session_read {{\"session\": \"{id}\"}}");
                let m = crate::subscriptions::masked_of(daemon, &agent)(&m);
                let said = crate::subscriptions::cut_at(&m, LAST_WORDS_CHARS, &reader);
                format!(" Its last message:\n\n{said}")
            })
            .unwrap_or_default();
        if stop_tree_ended(daemon, id, ENDED_WITHOUT_REPORT) {
            tell_parent(
                daemon,
                &agent,
                "child-ended",
                &format!("{ENDED_WITHOUT_REPORT}.{last}"),
                approval::BETWEEN_TURNS,
            );
        }
        return;
    }
    let quiet = |turns| {
        let _ = daemon.write(|store| {
            let (_, event) = store.change_agent(
                id,
                AgentChange {
                    quiet_turns: Some(turns),
                    ..AgentChange::default()
                },
                None,
            )?;
            Ok(((), event))
        });
    };
    match agent.quiet_turns {
        0 => {
            quiet(1);
            deliveries::deliver(
                daemon,
                id,
                "reminder",
                Some(format!("reminder-{id}-{}", now_ms())),
                "End with report: your report is the only thing you return to your parent. If \
                 what you need is held for approval or asked of your parent and nothing else can \
                 be done, report what is missing.",
                approval::BETWEEN_TURNS,
            );
        }
        1 => {
            quiet(2);
            let last = last_messages(daemon, id)
                .pop()
                .map(|m| {
                    let m = crate::subscriptions::masked_of(daemon, &agent)(&m);
                    format!(" Its last message:\n\n{}", cut(&m, MESSAGE_CHARS))
                })
                .unwrap_or_default();
            tell_parent(
                daemon,
                &agent,
                "child-idle",
                &format!(
                    "ended two turns without reporting, even after a reminder, and waits.{last}"
                ),
                approval::BETWEEN_TURNS,
            );
        }
        _ => {}
    }
}

/// A child whose conversation was compacted gets its brief again: what it knew of its task was
/// in the part that went (`docs/reference/hemera.md` §5 "Activity signals").
pub fn compacted(daemon: &Arc<Daemon>, id: &str) {
    let Ok(Some(agent)) = daemon.read(|store| store.agent(id)) else {
        return;
    };
    // A child an agent of another machine launched has no parent here, and is a child.
    if agent.parent_here().is_none() && agent.depth == 0 {
        return;
    }
    if let Some(brief) = &agent.brief {
        deliveries::deliver(
            daemon,
            id,
            "brief",
            Some(flottille_core::prompt::replay_id(&format!(
                "brief-{id}-{}-{}",
                agent.epoch,
                now_ms()
            ))),
            &format!("Your conversation was compacted. Your brief, again:\n\n{brief}"),
            approval::BETWEEN_TURNS,
        );
    }
}

/// A child reported, and its turn has not ended long after: it is stopped.
pub fn end_late_reporters(daemon: &Arc<Daemon>) {
    let late = now_ms().saturating_sub(REPORT_GRACE_MS);
    for agent in daemon.read(Store::live_agents).unwrap_or_default() {
        if agent.parent_here().is_some() && agent.reported_at.is_some_and(|at| at < late) {
            stop_tree(daemon, &agent.id, REPORTED);
        }
    }
}

// The tree as the user's clients read it.

/// The root of the agent's tree.
pub fn root_of(daemon: &Daemon, id: &str) -> String {
    daemon
        .read(|store| Ok(root_in(store, id)))
        .unwrap_or_else(|_| id.to_owned())
}

/// [`root_of`], read from `store` in one access.
pub fn root_in(store: &Store, id: &str) -> String {
    let mut id = id.to_owned();
    for _ in 0..=DEPTH_LIMIT + 8 {
        match store.agent(&id).ok().flatten() {
            Some(agent) if agent.parent_here().is_some() => {
                id = agent.parent_here().unwrap_or_default().to_owned()
            }
            _ => break,
        }
    }
    id
}

/// Whether `other` is `agent` or an agent of the tree it is in, as [`Store::tree_agents`] reads it.
pub fn of_its_tree(daemon: &Daemon, agent: &str, other: &str) -> bool {
    agent == other
        || daemon
            .read(|store| store.tree_agents(&root_in(store, agent)))
            .is_ok_and(|tree| tree.iter().any(|found| found.id == other))
}

/// Whether the agent's session is kept for `agent.resume`: a root that ended or failed (a failure
/// rarely takes the agent's own session with it, and one that did fails again at its next start,
/// but for a breach of the bare mode, which `resume_refusal` refuses)
/// whose agent said it resumes or loads sessions, and that opened one. Flottille forgets it
/// `KEPT_MS` after the root ended (`forget_kept_sessions`).
pub fn keeps_session(agent: &Agent) -> bool {
    agent.state.is_final() && !agent.is_child() && agent.reopens && agent.native_id.is_some()
}

/// How long an ended root's session is kept to be resumed: 7 days.
pub const KEPT_MS: u64 = 7 * 24 * 3_600_000;

/// Why `agent.resume` could not start the ended agent again on its own session, `None` when it
/// could once its last process is gone (`agents::stopping`).
pub fn resume_refusal(daemon: &Daemon, agent: &Agent) -> Option<&'static str> {
    if !keeps_session(agent) {
        return Some("its agent can neither resume nor load its session, or it was forgotten");
    }
    if agent.native_id.as_deref().is_some_and(|session| {
        (agent.provider == crate::codex::PROVIDER.name
            && crate::codex::breached(&daemon.paths, session))
            || (agent.provider == crate::opencode::PROVIDER.name
                && crate::opencode::breached(&daemon.paths, session))
    }) {
        return Some("its agent started a tool its bare mode shuts off: its session cannot go on");
    }
    // Gone, or made again under the same name since: not the place the session worked in.
    let Ok(project) = projects::load_project(daemon, &agent.project) else {
        return Some("its project is gone");
    };
    match &agent.workspace {
        None if project.folder != agent.folder => Some("its project is gone"),
        None => None,
        Some(name) => match daemon.read(|store| store.workspace(&agent.project, name)) {
            Ok(Some(workspace)) if workspace.created_at <= agent.created_at => None,
            _ => Some("its workspace is gone"),
        },
    }
}

/// An agent as a list shows it: without its instructions and its brief.
pub fn summary(daemon: &Daemon, agent: &Agent) -> Value {
    let elsewhere = match agent.parent_here() {
        None => crate::ghost::browsers_elsewhere(daemon),
        Some(_) => HashMap::new(),
    };
    summary_with(daemon, agent, &elsewhere)
}

/// `summary`, the browsers the children of each root drive on other machines read already
/// (`ghost::browsers_elsewhere`): a list reads them once for all its rows.
pub fn summary_with(daemon: &Daemon, agent: &Agent, elsewhere: &HashMap<String, usize>) -> Value {
    let known = Known::of_summaries(daemon, std::slice::from_ref(agent)).unwrap_or_default();
    summary_known(daemon, agent, elsewhere, &known)
}

/// What a listing of agents says of each, read for all of them in a few queries rather than
/// several for each (#1744): a tree that holds a thousand ended agents is read in as many as one
/// of two.
#[derive(Default)]
pub(crate) struct Known {
    /// The agents read, by id: an agent's mode is its root's, found among them.
    agents: HashMap<String, Agent>,
    /// What each holds and the subject last said of it (`Store::agent_subject`).
    subjects: HashMap<String, (Value, Value)>,
    /// The first launch that started each here for an agent of another machine.
    launches: HashMap<String, flottille_core::store::Launch>,
    /// The sessions that wait for their quota's reset.
    quota: HashMap<String, flottille_core::store::QuotaWait>,
    /// Where a session may run on this machine, read when one of the agents may choose.
    places: Option<crate::places::Places>,
    /// The models each provider of the agents listed last.
    models: HashMap<String, Vec<Value>>,
    /// The title each that is a session is shown with (`titles::shown`).
    titles: HashMap<String, String>,
    /// For a tree: the requests of each that wait, its last usage, the extensions' facts.
    requests: HashMap<String, Vec<Request>>,
    usage: HashMap<String, flottille_core::protocol::Event>,
    facts: HashMap<String, Value>,
    /// The vault asks open, once one of them needs them.
    asks: crate::going_on::Asks,
}

impl Known {
    /// What [`summary_known`] reads of each of `agents`.
    pub(crate) fn of_summaries(daemon: &Daemon, agents: &[Agent]) -> Result<Known, Failure> {
        let ids: Vec<String> = agents.iter().map(|agent| agent.id.clone()).collect();
        let (subjects, launches, waits) = daemon.read(|store| {
            Ok((
                store.agent_subjects(&ids)?,
                store.launches(
                    "in",
                    None,
                    flottille_core::store::LaunchFilter::Agents(&ids),
                )?,
                store.quota_waits()?,
            ))
        })?;
        let mut first = HashMap::new();
        for launch in launches {
            if let Some(agent) = launch.agent.clone() {
                first.entry(agent).or_insert(launch);
            }
        }
        let mut models = HashMap::new();
        for agent in agents {
            if !models.contains_key(&agent.provider) {
                let listed = providers::models_of(daemon, &agent.provider);
                models.insert(agent.provider.clone(), listed);
            }
        }
        let chooses = |agent: &Agent| !agent.is_child() && !agent.state.is_final();
        Ok(Known {
            places: (agents.iter().any(chooses)).then(|| crate::places::Places::read(daemon)),
            models,
            titles: crate::titles::shown(daemon, agents)?,
            agents: agents
                .iter()
                .map(|agent| (agent.id.clone(), agent.clone()))
                .collect(),
            subjects,
            launches: first,
            quota: waits
                .into_iter()
                .map(|wait| (wait.agent.clone(), wait))
                .collect(),
            ..Known::default()
        })
    }

    /// What [`tree`] reads of each of its agents.
    fn of_tree(daemon: &Daemon, agents: &[Agent]) -> Result<Known, Failure> {
        let mut known = Known::of_summaries(daemon, agents)?;
        let ids: Vec<String> = agents.iter().map(|agent| agent.id.clone()).collect();
        let (requests, usage) = daemon.read(|store| {
            Ok((
                store.pending_requests_of_agents(&ids)?,
                store.last_agent_event_of_each(&ids, "agent.usage")?,
            ))
        })?;
        for request in requests {
            known
                .requests
                .entry(request.agent.clone())
                .or_default()
                .push(request);
        }
        known.usage = usage;
        known.facts = crate::extensions::facts(daemon, &ids);
        Ok(known)
    }

    /// The agent's mode, its root's (`judge::mode`), the root found among the agents read; read
    /// from the store when it is not.
    fn mode(&self, daemon: &Daemon, agent: &Agent) -> GateMode {
        let mut at = agent;
        for _ in 0..=DEPTH_LIMIT + 8 {
            let Some(parent) = at.parent_here() else {
                return self.agents.get(&at.id).unwrap_or(at).gate_mode;
            };
            match self.agents.get(parent) {
                Some(up) => at = up,
                None => break,
            }
        }
        crate::judge::mode(daemon, &agent.id)
    }
}

/// `summary_with`, of what `known` read of the agent.
pub(crate) fn summary_known(
    daemon: &Daemon,
    agent: &Agent,
    elsewhere: &HashMap<String, usize>,
    known: &Known,
) -> Value {
    let runs = match known.models.get(&agent.provider) {
        Some(models) => providers::agent_named_among(agent, models),
        None => providers::agent_named(daemon, agent),
    };
    // What it holds and the subject last said of it.
    let (held, said) = known
        .subjects
        .get(&agent.id)
        .cloned()
        .unwrap_or((Value::Null, Value::Null));
    let hushed = agent.role == crate::roles::BOT.name
        && crate::compaction::bot::at_rest_meanwhile(daemon, &agent.id);
    let bot = crate::bot_sessions::bot_of(daemon, agent);
    let followed = crate::blocked::followed(daemon, agent);
    let mut said = json!({
        "id": agent.id,
        "provider": agent.provider,
        // The account it runs on, by its name (`docs/agents.md`, "Accounts").
        "account": crate::accounts::shown(agent),
        // What it runs on: what it took at its last start, else what was asked.
        "model": agent.taken.model.as_ref().or(agent.chosen.model.as_ref()),
        "effort": agent.taken.effort.as_ref().or(agent.chosen.effort.as_ref()),
        // The same by name, as the agents' tools say it (`providers::runs_on`): `effort` `null`
        // for a model its provider offers none for.
        "runs_on": {"model": runs.model, "effort": runs.effort},
        // What the user changed to, set before the next prompt: `null` when nothing waits.
        "pending": (agent.pending.model.is_some() || agent.pending.effort.is_some())
            .then(|| json!({"model": agent.pending.model, "effort": agent.pending.effort})),
        "role": agent.role,
        "title": agent.title,
        // Who named the session: its agent or the user; `null` while its first message does.
        "titled_by": agent.titled_by,
        "project": agent.project,
        "workspace": agent.workspace,
        // A list holds this machine's tree: a child of another machine's agent is a root of it,
        // its parent there said by `launched_from` (`agent.show` names its stand-in).
        "parent": agent.parent_here(),
        "launched_by": agent.launched_by,
        // The agent that leads it (`docs/tools.md`, "Sessions an agent starts"); `null` for a
        // session handed to the user.
        "led_by": agent.launched_by.as_ref().filter(|_| agent.led),
        // The bot that leads it, of this machine or of another: its only mark, its avatar on
        // its row (`docs/bots.md`, "The sessions it launches").
        "bot": bot,
        // The agent the user detached it from, kept for the record (`docs/tools.md`, "Detach").
        "detached_from": agent.detached_from,
        // The routine whose run it is, while the user did not write to it: no row of theirs.
        "routine": agent.routine,
        // The agent of another machine that started it here (`launches::launched_from_shown`).
        "launched_from": crate::launches::launched_from_of(known.launches.get(&agent.id)),
        "depth": agent.depth,
        "epoch": agent.epoch,
        // A bot's compaction is nobody's to see: it reads at rest meanwhile (`bots::state`).
        "state": if hushed { AgentState::Idle } else { agent.state },
        "state_reason": agent.state_reason,
        "created_at": agent.created_at,
        "active_at": agent.active_at,
        "exchanged_at": agent.exchanged_at,
        "ended_at": agent.ended_at,
        "waiting_on_answer": agent.waiting_on_answer,
        // The user keeps it open: the inactivity ending never ends it (`agent.pin`).
        "pinned": agent.pinned,
        // At rest, it waits on a person through a subscription (`blocked`): who, what for,
        // since when; `null` otherwise.
        "blocked": crate::blocked::of(daemon, agent, &followed),
        // At rest, for one an agent of another machine launched: until when it goes on
        // (`going_on`), which that agent's machine counts on; `null` when it does not.
        "goes_on_until": (agent.state == AgentState::Idle
            && crate::launches::launched_from_of(known.launches.get(&agent.id)) != Value::Null)
            .then(|| crate::going_on::until(daemon, agent, &known.asks)),
        // At rest, what a session a bot leads waits for, in words; `null` when it is idle.
        "waits_for": (agent.state == AgentState::Idle && bot.is_some())
            .then(|| crate::bot_sessions::waits_for(daemon, agent, &known.asks)),
        "gate_mode": known.mode(daemon, agent),
        "resumable": agent.state.is_final() && resume_refusal(daemon, agent).is_none(),
        "stopping": agent.state.is_final() && agents::stopping(daemon, &agent.id),
        "images": agent.images,
        // Its session runs an older list of tools than its role has: a restart gives the new one.
        "tools_outdated": daemon.mcp.outdated(&agent.id),
        // A reload of its tools waits for its next process (`agent.reload_tools`).
        "tools_reload": agents::reloading(daemon, &agent.id),
        // Flottille's compaction of it runs (`docs/design.md` §5.8): the compactor at work, or the
        // agent writing its handoff.
        "compacting": !hushed && crate::compaction::running(daemon, &agent.id),
        // It waits for its quota's reset (`docs/design.md` §5.9): when, and whether it resumes.
        "quota": crate::quota::shown_of(daemon, agent, known.quota.get(&agent.id)),
        // What it is about, derived from what it took in hand and kept as last said
        // (`subject::said`): `null` while it held nothing.
        "subject": crate::subject::said(daemon, agent, said),
        // The last run its tree followed that ended, a session's root alone keeping one
        // (`forge::followed`): `null` while none ended.
        "run": held["run"],
        // The browsers open for its session, a root's alone (#1691): its sidebar row's mark. Those
        // its children drive on other machines count as those of a child here (#1716).
        "browsers": match agent.parent_here() {
            None => {
                crate::extensions::browsers_of(daemon, &agent.id)
                    + elsewhere.get(&agent.id).copied().unwrap_or(0)
            }
            Some(_) => 0,
        },
    });
    // The title every client shows its session with, `""` while nothing says its work: a session's
    // alone, a child's is its `title`.
    if let Some(title) = known.titles.get(&agent.id) {
        said["shown_title"] = title.as_str().into();
    }
    // Where it may run, when there is a choice.
    let places = known.places.as_ref().map(|all| all.shown(daemon, agent));
    if let Some(places) = places.filter(|places| !places.is_null()) {
        said["places"] = places;
    }
    // At rest, the checks it waits for and how many ended (`task_doing`): only then, as below.
    let checks = crate::task_doing::checks_of(daemon, agent, &followed, &said["subject"]);
    if let Some(checks) = checks {
        said["checks"] = json!(checks);
    }
    // The limit of its account it comes near, which its page says once: only then, as below.
    let near = crate::quota::near(daemon, agent, known.quota.get(&agent.id));
    if !near.is_null() {
        said["limit_near"] = near;
    }
    // A bot that tidies its memory, which its composer says, and whether what the user writes
    // waits for it (`docs/bots.md`, "Its compaction"): only then, every other row goes without.
    if let Some(holds) = crate::compaction::bot::tidying(daemon, &agent.id)
        && !agent.state.is_final()
    {
        said["tidying"] = json!({"holds": holds});
    }
    said
}

/// What `agent.status` gives of one agent: what it is and does, what it waits on, its last
/// messages.
pub fn status_of(daemon: &Daemon, agent: &Agent) -> Result<Value, Failure> {
    let entry = tree(daemon, agent)?
        .into_iter()
        .find(|entry| entry["agent"]["id"] == agent.id.as_str())
        .unwrap_or_default();
    Ok(status_from(daemon, agent, &entry))
}

/// `status_of` for an agent whose entry of its tree is known.
fn status_from(daemon: &Daemon, agent: &Agent, entry: &Value) -> Value {
    json!({
        "agent": summary(daemon, agent),
        "name": named(agent),
        "line": line(daemon, agent),
        "doing": entry["doing"],
        "waiting_on": entry["waiting_on"],
        "needs_user": entry["needs_user"],
        "questions": entry["questions"],
        "messages": last_messages(daemon, &agent.id)
            .iter()
            .map(|message| cut(message, MESSAGE_CHARS))
            .collect::<Vec<_>>(),
    })
}

/// The root agents a page of `agent.trees` holds at most.
pub const TREES_PAGE: usize = 20;

/// A page of root agents, newest first, each with its status and its whole tree, in one answer:
/// the live ones, or all of them with `ended`; `before` reads on after the last root of the
/// page before. `more` says whether roots follow, `hidden` how many ended roots a live-only
/// listing leaves out.
pub fn trees(daemon: &Daemon, asked: &AgentTrees) -> Result<Value, Failure> {
    // The live trees alone, unless the ended ones are asked for: not every agent that ever ran
    // (#1744).
    let mut all = match asked.ended {
        true => daemon.read(Store::agents)?,
        false => {
            let mut live = daemon.read(Store::live_tree_agents)?;
            live.retain(|agent| !agent.id.contains('@'));
            live
        }
    };
    // A bot's agents are no session: its parent is in no list, they would be roots of their own.
    crate::bots::without_bot_children(daemon, &mut all);
    let by_id: std::collections::HashMap<&str, &Agent> =
        all.iter().map(|agent| (agent.id.as_str(), agent)).collect();
    fn root_in<'a>(
        by_id: &std::collections::HashMap<&str, &'a Agent>,
        agent: &'a Agent,
    ) -> &'a Agent {
        let mut at = agent;
        while let Some(parent) = at.parent_here().and_then(|id| by_id.get(id)) {
            at = parent;
        }
        at
    }
    let listed = |agent: &Agent| {
        agent.parent_here().is_none()
            && asked.project.as_ref().is_none_or(|p| &agent.project == p)
            && (asked.ended || !agent.state.is_final())
    };
    // A session an agent of this machine leads is in its launcher's tree, not a root of its own,
    // when that tree is listed here: else it is one, so that what it needs is still said (#1537).
    let held = |agent: &Agent| {
        agent.led
            && agent
                .launched_by
                .as_deref()
                .and_then(|launcher| by_id.get(launcher))
                .is_some_and(|launcher| listed(root_in(&by_id, launcher)))
    };
    let mut roots: Vec<Agent> = all
        .iter()
        .filter(|agent| agent.parent_here().is_none() && !held(agent))
        .filter(|agent| asked.project.as_ref().is_none_or(|p| &agent.project == p))
        .cloned()
        .collect();
    // The store gives them oldest first.
    roots.reverse();
    // Where the page before ended: any root, one that ended since included, marks the place.
    let before = match &asked.before {
        None => None,
        Some(before) => {
            let refused =
                || Failure::refused(format!("there is no agent {before} among the root agents"));
            let at = match by_id.get(before.as_str()) {
                Some(agent) => (*agent).clone(),
                None => daemon
                    .read(|store| store.agent(before))?
                    .ok_or_else(refused)?,
            };
            if at.parent_here().is_some() || held(&at) {
                return Err(refused());
            }
            roots.retain(|root| (root.created_at, &root.id) < (at.created_at, &at.id));
            Some(at)
        }
    };
    let hidden = if asked.ended {
        0
    } else {
        // The ended roots left out, counted by the store; those held in a listed tree are no
        // roots of their own.
        let ended = daemon.read(|store| {
            store.count_ended_roots(
                asked.project.as_deref(),
                before.as_ref().map(|at| (at.created_at, at.id.as_str())),
            )
        })?;
        let held_away = all
            .iter()
            .filter(|agent| agent.parent_here().is_none() && agent.state.is_final())
            .filter(|agent| asked.project.as_ref().is_none_or(|p| &agent.project == p))
            .filter(|agent| held(agent))
            .filter(|agent| {
                before
                    .as_ref()
                    .is_none_or(|at| (agent.created_at, &agent.id) < (at.created_at, &at.id))
            })
            .count();
        roots.retain(|root| !root.state.is_final());
        ended.saturating_sub(held_away)
    };
    let more = roots.len() > TREES_PAGE;
    roots.truncate(TREES_PAGE);
    let mut trees = Vec::new();
    for root in &roots {
        let agents = tree(daemon, root)?;
        let entry = agents.first().cloned().unwrap_or_default();
        trees.push(json!({"status": status_from(daemon, root, &entry), "agents": agents}));
    }
    // The first that fit in one answer (`fits`): the next page starts after the last given.
    let more = crate::fits::fit(&mut trees, 0, crate::fits::Keep::First) || more;
    Ok(json!({"trees": trees, "more": more, "hidden": hidden}))
}

/// The sessions of the live trees that need the user, the oldest first, by their ids alone: those
/// [`trees`] marks `needs_user`, in one read of the store and no tree built (#2485). An agent that
/// asks the user marks its session, and each session whose agents lead that one.
pub fn needing_the_user(daemon: &Daemon, asked: &AgentTrees) -> Result<Value, Failure> {
    if asked.ended || asked.before.is_some() {
        return Err(Failure::new(
            "invalid-params",
            "`needs_user` gives every session that needs the user at once, and one that ended \
             needs nothing: leave `ended` and `before` out",
        ));
    }
    let (all, asking) = daemon.read(|store| {
        let all = store.live_tree_agents()?;
        let requests: HashSet<String> = store
            .pending_requests(approval::USER)?
            .into_iter()
            .map(|request| request.agent)
            .collect();
        let asking: Vec<usize> = (0..all.len())
            .filter(|at| {
                let agent = &all[*at];
                !agent.state.is_final()
                    && (requests.contains(&agent.id) || asks_the_user_in(store, agent))
            })
            .collect();
        Ok((all, asking))
    })?;
    let by_id: HashMap<&str, &Agent> = all.iter().map(|a| (a.id.as_str(), a)).collect();
    // The agent it sits under in a tree, as `tree` places it: its parent, else what leads it.
    let above = |agent: &Agent| {
        let held = |id: &str| by_id.get(id).copied();
        let launcher = agent.launched_by.as_deref();
        agent.parent.as_deref().and_then(held).or_else(|| {
            launcher
                .filter(|launcher| launched_lasting(agent, launcher))
                .and_then(held)
        })
    };
    // A live session of what is asked: the trees `trees` lists are those under one.
    let listed = |agent: &Agent| {
        agent.parent_here().is_none()
            && !agent.state.is_final()
            && !agent.id.contains('@')
            && asked.project.as_ref().is_none_or(|p| &agent.project == p)
    };
    let mut needing: HashSet<&str> = HashSet::new();
    for at in asking {
        let mut path = vec![&all[at]];
        while let Some(up) = above(path[path.len() - 1])
            && path.iter().all(|below| below.id != up.id)
        {
            path.push(up);
        }
        let held = path.iter().rposition(|agent| listed(agent));
        needing.extend(
            path[..held.map_or(0, |top| top + 1)]
                .iter()
                .filter(|agent| agent.parent_here().is_none())
                .map(|agent| agent.id.as_str()),
        );
    }
    let sessions: Vec<&str> = all
        .iter()
        .map(|agent| agent.id.as_str())
        .filter(|id| needing.contains(id))
        .collect();
    Ok(json!({"sessions": sessions}))
}

/// A root whose question waits for the user's answer, whatever it asked its pilot since; a root
/// that ended waits for nothing, and a question they answered from its card waits for the agent
/// (#2240).
pub fn asks_the_user(daemon: &Daemon, agent: &Agent) -> bool {
    daemon
        .read(|store| Ok(asks_the_user_in(store, agent)))
        .unwrap_or(false)
}

/// [`asks_the_user`], read from `store`.
pub fn asks_the_user_in(store: &Store, agent: &Agent) -> bool {
    waits_on_answer(agent)
        && (waiting_in(store, &agent.id).is_ok_and(|open| !open.is_empty())
            || asks_a_parent_away(store, agent))
}

/// Whether the root's last question went to its parent on another machine: it has none here. One
/// that waits with no question recorded waits for the user too.
fn asks_a_parent_away(store: &Store, agent: &Agent) -> bool {
    store
        .last_agent_events(&agent.id, "agent.asked", 1)
        .is_ok_and(|asked| {
            asked
                .first()
                .is_none_or(|event| event.data["to"] == "parent")
        })
}

/// The asks of the root the user answered from their card, whose answers the root has not taken
/// yet, each with the delivery that holds them. Taken back, the ask waits for the user again.
fn given(store: &Store, id: &str) -> flottille_core::Result<Vec<(u64, String)>> {
    Ok(store
        .deliveries(id, "queued")?
        .into_iter()
        .filter(|delivery| delivery.kind == "user")
        .filter_map(|delivery| Some((question::answered_ask(&delivery.id)?, delivery.id)))
        .collect())
}

/// The questions the root asked the user that wait for them: [`unanswered`], without those they
/// answered from the card, whose answers the root has not taken yet.
pub fn waiting_for_the_user(daemon: &Daemon, id: &str) -> Result<Vec<Value>, Failure> {
    Ok(daemon.read(|store| waiting_in(store, id))?)
}

/// [`waiting_for_the_user`], read from `store`.
fn waiting_in(store: &Store, id: &str) -> flottille_core::Result<Vec<Value>> {
    let given = given(store, id)?;
    let mut open = unanswered_in(store, id, "user", &[])?;
    open.retain(|question| given.iter().all(|(seq, _)| question["seq"] != *seq));
    Ok(open)
}

fn waits_on_answer(agent: &Agent) -> bool {
    agent.parent_here().is_none() && agent.waiting_on_answer && !agent.state.is_final()
}

/// The questions a led session asked its pilot that wait for its answer, the oldest first.
pub fn pilot_questions(daemon: &Daemon, agent: &Agent) -> Result<Vec<Value>, Failure> {
    match waits_on_answer(agent) {
        true => unanswered_to(daemon, &agent.id, "pilot"),
        false => Ok(Vec::new()),
    }
}

/// Whether the root waits on its pilot, and on no answer of the user's.
fn waits_on_pilot(daemon: &Daemon, agent: &Agent) -> bool {
    !asks_the_user(daemon, agent)
        && pilot_questions(daemon, agent).is_ok_and(|open| !open.is_empty())
}

/// The questions a root asked the user that wait for the answer, the oldest first, each with
/// when it was asked: none while it does not wait (`waiting_on_answer`), else
/// [`waiting_for_the_user`].
pub fn open_questions(daemon: &Daemon, agent: &Agent) -> Result<Vec<Value>, Failure> {
    match waits_on_answer(agent) {
        true => waiting_for_the_user(daemon, &agent.id),
        false => Ok(Vec::new()),
    }
}

/// The questions the root asked the user (`agent.asked`) that nothing answered since: a question
/// is answered once the root took the answer of its card, or a message that names it ([`answers`]):
/// the user's, written with its card in front of them, or a bot's, which says so; or once the root
/// said a message of the user's answered it. Each is recorded as it happens, never worked out from
/// who leads the session; and none asked before the root's session was replaced or resumed waits any more, but
/// across a bot's compaction, whose new session waits on them. The store alone says
/// it, whatever version wrote it: `agent.answered` only tells a client to read again.
pub fn unanswered(daemon: &Daemon, id: &str) -> Result<Vec<Value>, Failure> {
    unanswered_to(daemon, id, "user")
}

/// The same, of the questions the root asked `to` (`user`, or `pilot`, which answers with
/// `session_send`).
pub fn unanswered_to(daemon: &Daemon, id: &str, to: &str) -> Result<Vec<Value>, Failure> {
    unanswered_without(daemon, id, to, &[])
}

/// Whether `delivery` answers the ask of `seq` asked of the user at `at`: the answer of its card, or
/// a message that names it (#2219). One of the user's stored before that was kept answers every ask
/// asked before it, as it did.
pub fn answers(delivery: &approval::Delivery, seq: u64, at: u64) -> bool {
    match (question::answered_ask(&delivery.id), &delivery.seen) {
        (Some(asked), _) => asked == seq,
        (None, Seen::Asks(asks)) => asks.contains(&seq),
        (None, Seen::Unknown) => false,
        (None, Seen::Before) => delivery.kind == approval::USER && delivery.created_at > at,
    }
}

/// Whether a question of the root's that `message` answers waits for its answer, now that the
/// message was taken back.
pub fn waits_without(
    store: &Store,
    id: &str,
    message: &approval::Delivery,
) -> flottille_core::Result<bool> {
    for to in ["user", "pilot"] {
        let open = unanswered_in(store, id, to, &[])?;
        if open.iter().any(|question| answers_one(message, question)) {
            return Ok(true);
        }
    }
    Ok(false)
}

/// [`answers`], of a question as [`unanswered`] gives it.
pub fn answers_one(delivery: &approval::Delivery, question: &Value) -> bool {
    let of = |key: &str| question[key].as_u64().unwrap_or_default();
    answers(delivery, of("seq"), of("at"))
}

/// [`unanswered_to`], as if the deliveries `without` had not been taken.
pub fn unanswered_without(
    daemon: &Daemon,
    id: &str,
    to: &str,
    without: &[&str],
) -> Result<Vec<Value>, Failure> {
    Ok(daemon.read(|store| unanswered_in(store, id, to, without))?)
}

/// [`unanswered_without`], read from `store`.
fn unanswered_in(
    store: &Store,
    id: &str,
    to: &str,
    without: &[&str],
) -> flottille_core::Result<Vec<Value>> {
    let limit = store.questions_closed_at(id)?;
    let mut asked = store.last_agent_events(id, "agent.asked", 50)?;
    asked.reverse();
    let since = asked.iter().map(|event| event.at).min().unwrap_or(0);
    let mut taken = store.answering_deliveries(id, "user", since)?;
    if to == "pilot" {
        // The user answers a question to the pilot from its card too, that ask alone (#1537).
        taken.retain(|delivery| question::answered_ask(&delivery.id).is_some());
        taken.extend(store.last_deliveries_of(id, "session", 64)?);
    } else {
        taken.extend(store.answering_deliveries(id, "session", since)?);
    }
    let said = store.asks_said_answered(id)?;
    let taken: Vec<_> = taken
        .into_iter()
        .filter(|delivery| !without.contains(&delivery.id.as_str()))
        // A pilot's answer still queued, the session busy, answers too: it reaches the session
        // whatever becomes of the pilot's machine.
        .filter(|delivery| {
            matches!(delivery.state.as_str(), "sending" | "sent")
                || (to == "pilot" && delivery.state == "queued")
        })
        // Given again by a compaction, a message is no answer: it was written before.
        .filter(|delivery| !flottille_core::prompt::is_replay(&delivery.id))
        .collect();
    // A `session_send` of its pilot, whose key names it, answers what was asked before it.
    let answered = |event: &flottille_core::protocol::Event| {
        let pilot = event.data["pilot"].as_str().filter(|_| to == "pilot");
        taken.iter().any(|delivery| {
            answers(delivery, event.seq, event.at)
                || (delivery.created_at > event.at
                    && pilot.is_some_and(|pilot| written_by(&delivery.id, pilot)))
        }) || said.iter().any(|(asked, _)| *asked == event.seq)
    };
    // The questions moved to the user were asked of them again: the pilot's are closed.
    let moved = asked
        .iter()
        .filter(|event| !event.data["moved_from"].is_null())
        .map(|event| event.seq)
        .max()
        .unwrap_or(0);
    // One whose words waited is closed once another says them, or they are lost.
    let closed = store.asks_closed(id)?;
    asked.retain(|event| !closed.contains(&event.seq));
    Ok(asked
        .into_iter()
        .filter(|event| event.seq > limit && event.data["to"] == to)
        .filter(|event| to != "pilot" || event.seq > moved)
        .filter(|event| !answered(event))
        .map(|event| {
            let mut said = json!({"seq": event.seq, "at": event.at,
                "question": event.data["question"], "questions": question::of(&event.data)});
            if event.data["routine"].is_object() {
                said["routine"] = event.data["routine"].clone();
            }
            said
        })
        .collect())
}

/// Whether the delivery `id` is a `session_send` of `pilot`: of it here, or of it on another
/// machine through its stand-in here (`<pilot>@<machine's key>`).
pub fn written_by(id: &str, pilot: &str) -> bool {
    id.starts_with(&format!("session-{pilot}-")) || id.starts_with(&format!("session-{pilot}@"))
}

/// The id of a delivery that answers the ask of `seq` alone (`agent.answer`).
pub fn answer_id(seq: u64) -> String {
    question::answer_id(seq, &flottille_core::agent::new_id().unwrap_or_default())
}

/// The root's questions no longer wait (`why`: its session was replaced or resumed): clients
/// read them again.
pub fn answered(daemon: &Daemon, id: &str, why: &str) {
    let _ = daemon.write(|store| {
        let (_, event) = store.change_agent(
            id,
            AgentChange::default(),
            Some(("agent.answered", json!({"agent": id, "why": why}))),
        )?;
        Ok(((), event))
    });
}

/// Whether `agent` is a lasting launch of `launcher`: a session it leads, which its tree holds as
/// its child (`docs/remote.md`, "Machines are one", point 6).
fn launched_lasting(agent: &Agent, launcher: &str) -> bool {
    agent.led && agent.parent_here().is_none() && agent.launched_by.as_deref() == Some(launcher)
}

/// The marks a node's `attention` says, the most urgent first.
const ATTENTION: [&str; 3] = ["needs_user", "running", "waiting"];

/// The text of the last question `agent` asked, cut short: what a node says a child or a led
/// session asks its launcher while it waits on it.
fn last_question(daemon: &Daemon, agent: &str) -> Option<String> {
    let asked = daemon
        .read(|store| store.last_agent_events(agent, "agent.asked", 1))
        .ok()?;
    let question = asked.first()?.data["question"].as_str()?.trim().to_owned();
    (!question.is_empty()).then(|| cut(&question, ASKS_CHARS))
}

/// How long the short text of a question a node says is, at most.
const ASKS_CHARS: usize = 120;

/// The agent's whole tree, from its root, each agent before its children: what it does, whom it
/// waits on (a child on its parent, never on the user), and for the root, whether a request of
/// its tree waits for the user. The sessions an agent of it leads are its children too, with
/// their own trees, at any depth (#1537); each node says the most urgent mark of what is under it
/// (`attention`: `needs_user`, `running` or `waiting`, the agent that has it and why), and what
/// it asks its launcher while it waits on it (`asks`).
pub fn tree(daemon: &Daemon, agent: &Agent) -> Result<Vec<Value>, Failure> {
    let root = root_of(daemon, &agent.id);
    // The whole tree in one query, not two for each of its agents (#1744).
    let (user_requests, all) = daemon.read(|store| {
        Ok((
            store.pending_requests(approval::USER)?,
            store.tree_agents(&root)?,
        ))
    })?;
    let by_id: HashMap<&str, &Agent> = all.iter().map(|a| (a.id.as_str(), a)).collect();
    // Below each agent, oldest first: its children, then the sessions it leads.
    let mut below: HashMap<&str, Vec<&str>> = HashMap::new();
    for child in &all {
        if let Some(parent) = child.parent.as_deref() {
            below.entry(parent).or_default().push(&child.id);
        }
    }
    for lasting in all.iter().filter(|a| !a.id.contains('@')) {
        if let Some(launcher) = lasting.launched_by.as_deref()
            && launched_lasting(lasting, launcher)
        {
            below.entry(launcher).or_default().push(&lasting.id);
        }
    }
    // The agents in tree order, each with the node it sits under.
    let mut nodes: Vec<(Agent, Option<String>)> = Vec::new();
    let mut seen = std::collections::HashSet::new();
    let mut stack: Vec<(&str, Option<String>)> = vec![(root.as_str(), None)];
    while let Some((id, under)) = stack.pop() {
        if !seen.insert(id) {
            continue;
        }
        let Some(agent) = by_id.get(id) else {
            continue;
        };
        if let Some(below) = below.get(id) {
            stack.extend(
                below
                    .iter()
                    .rev()
                    .map(|child| (*child, Some(agent.id.clone()))),
            );
        }
        nodes.push(((*agent).clone(), under));
    }
    let agents: Vec<Agent> = nodes.iter().map(|(agent, _)| agent.clone()).collect();
    let known = Known::of_tree(daemon, &agents)?;
    let elsewhere = match nodes.iter().any(|(agent, _)| agent.parent_here().is_none()) {
        true => crate::ghost::browsers_elsewhere(daemon),
        false => HashMap::new(),
    };
    let mut out = Vec::new();
    for (agent, under) in nodes {
        let asking = known
            .requests
            .get(&agent.id)
            .is_some_and(|requests| !requests.is_empty());
        let waiting_on = match (agent.parent_here(), asking || agent.waiting_on_answer) {
            // Between turns with a subscription open: it waits for what happens outside.
            (_, false)
                if !matches!(agent.state, AgentState::Working | AgentState::Starting)
                    && !agent.state.is_final()
                    && crate::subscriptions::waiting_for(daemon, &agent.id).is_some() =>
            {
                "subscription".into()
            }
            (_, false) => Value::Null,
            (Some(_), true) => "parent".into(),
            (None, true) if !asking && waits_on_pilot(daemon, &agent) => "pilot".into(),
            // Every question answered from its card: it waits for its own turn to end.
            (None, true) if !asking && !asks_the_user(daemon, &agent) => Value::Null,
            (None, true) => "user".into(),
        };
        let needs_user = agent.parent_here().is_none()
            && (asks_the_user(daemon, &agent)
                || user_requests
                    .iter()
                    .any(|request| root_of(daemon, &request.agent) == agent.id));
        // What the user wrote to the root while it worked, not sent yet: the window shows it
        // waiting until the root reads it.
        let queued: Vec<Value> = match agent.parent_here() {
            Some(_) => Vec::new(),
            None => daemon
                .read(|store| store.deliveries(&agent.id, "queued"))?
                .into_iter()
                // The answer of a question's card is said apart (`answering`).
                .filter(|delivery| {
                    delivery.kind == "user" && question::answered_ask(&delivery.id).is_none()
                })
                .map(|delivery| {
                    // What the user typed is shown; what the agent will receive unfolds.
                    let mut queued = json!({"delivery": delivery.id,
                        "text": delivery.typed.as_deref().unwrap_or(&delivery.body),
                        "images": delivery.images.len(), "pictures": delivery.images,
                        "at": delivery.created_at});
                    if !delivery.quotes.is_empty() {
                        queued["quotes"] = json!(delivery.quotes);
                    }
                    if delivery.typed.is_some() {
                        queued["commands"] = json!(delivery.commands);
                        queued["received"] = delivery.body.into();
                    }
                    queued
                })
                .collect(),
        };
        // Its own mark: what it asks of the user (a request held for the user, a question to
        // them), else that it works, else that it waits on someone (its launcher, a
        // subscription).
        let own = match () {
            _ if agent.state.is_final() => None,
            _ if asking_user(&agent.id, &user_requests) => Some(("needs_user", "a request")),
            _ if asks_the_user(daemon, &agent) => Some(("needs_user", "a question")),
            _ if matches!(agent.state, AgentState::Working | AgentState::Starting) => {
                Some(("running", ""))
            }
            _ if !waiting_on.is_null() => Some(("waiting", "")),
            _ => None,
        };
        let asks = match waiting_on.as_str() {
            Some("parent" | "pilot") => last_question(daemon, &agent.id),
            _ => None,
        };
        // The questions it asked its launcher, with their answers to choose: the user may answer
        // them too (`agent.answer`).
        let launcher_questions = match waiting_on.as_str() {
            Some("parent") => unanswered_to(daemon, &agent.id, "parent")?,
            // Beside those it asked the user, when it waits on both.
            _ => pilot_questions(daemon, &agent)?,
        };
        let tokens = context_of(known.usage.get(&agent.id));
        // A child's row counts no browser: what a root's children drive is said on the root's.
        let browsers = match agent.parent_here() {
            None => &elsewhere,
            Some(_) => &HashMap::new(),
        };
        // The asks answered from their card, whose answers it has not taken.
        let answering: Vec<Value> = match agent.parent_here() {
            Some(_) => Vec::new(),
            None => daemon
                .read(|store| given(store, &agent.id))?
                .into_iter()
                .map(|(seq, delivery)| json!({"question": seq, "delivery": delivery}))
                .collect(),
        };
        out.push(json!({
            "agent": summary_known(daemon, &agent, browsers, &known),
            "doing": doing(daemon, &agent),
            "waiting_on": waiting_on,
            "needs_user": needs_user,
            "questions": open_questions(daemon, &agent)?,
            "answering": answering,
            "context": percent_used(tokens),
            "context_tokens": tokens.map(|(used, _)| used),
            "queued": queued,
            "extensions": known.facts.get(&agent.id).cloned().unwrap_or_else(|| json!({})),
            "attention": own.map(|(state, why)| json!({"state": state, "agent": agent.id, "why": why})),
            "asks": asks,
            "launcher_questions": launcher_questions,
            "under": under,
        }));
    }
    // Each node takes the most urgent mark under it, from the leaves up: the first in tree order
    // at the same urgency, its own before its children's. A session holds what its lasting
    // launches need of the user too.
    // Where each agent is, not searched for each node: a tree may hold a thousand.
    let index: HashMap<String, usize> = out
        .iter()
        .enumerate()
        .filter_map(|(at, entry)| Some((entry["agent"]["id"].as_str()?.to_owned(), at)))
        .collect();
    for at in (0..out.len()).rev() {
        let Some(under) = out[at]["under"].as_str() else {
            continue;
        };
        let Some(&up) = index.get(under) else {
            continue;
        };
        let rank = |attention: &Value| {
            attention["state"]
                .as_str()
                .and_then(|state| ATTENTION.iter().position(|known| *known == state))
                .unwrap_or(ATTENTION.len())
        };
        let below = out[at]["attention"].clone();
        if rank(&below) < rank(&out[up]["attention"]) {
            out[up]["attention"] = below.clone();
        }
        if below["state"] == "needs_user" && out[up]["agent"]["parent"].is_null() {
            out[up]["needs_user"] = true.into();
        }
    }
    for entry in &mut out {
        if let Some(entry) = entry.as_object_mut() {
            entry.remove("under");
        }
    }
    Ok(out)
}

/// Whether a request of `agent` waits for the user.
fn asking_user(agent: &str, user_requests: &[Request]) -> bool {
    user_requests.iter().any(|request| request.agent == agent)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A child an agent of another machine launched here, as the store keeps it: no parent, one
    /// below that agent's depth.
    pub(crate) fn a_child_of_another_machine() -> Agent {
        Agent {
            depth: 1,
            role: "worker".into(),
            ..crate::daemon::tests::an_agent("c1")
        }
    }

    /// A daemon on temporary folders and a throwaway store holding `agent`.
    pub(crate) fn a_daemon_with(dir: &std::path::Path, agent: &Agent) -> Arc<Daemon> {
        let paths = flottille_core::paths::Paths {
            runtime: dir.join("runtime"),
            state: dir.join("state"),
            config: dir.join("config"),
            data: dir.join("data"),
        };
        let mut store = Store::open_in_memory().unwrap();
        store
            .create_agent(agent, ("agent.created", json!({})))
            .unwrap();
        let projects = projects::Projects::open(&paths).unwrap();
        Arc::new(Daemon::new(&paths, store, projects, 0, None))
    }

    #[tokio::test]
    async fn a_child_of_another_machine_s_agent_starts_no_session_even_given_the_tool() {
        let dir = tempfile::tempdir().unwrap();
        let child = a_child_of_another_machine();
        let daemon = a_daemon_with(dir.path(), &child);

        for kind in ["led", "handed"] {
            let launched = launch(
                &daemon,
                &child,
                json!({"kind": kind, "title": "Another", "brief": "Do more."}),
                &[],
            )
            .await;
            assert!(
                matches!(&launched, Err(Outcome::Refused(why)) if why == crate::actions::CHILD_ROOTS),
                "{kind}"
            );
        }
        // Nor does it pilot an extension's agents: it is no session.
        let piloted = launch_for_extension(
            &daemon,
            "review",
            &child.project,
            &child,
            "pilot",
            "Review",
            "Read the change.",
            String::new(),
            providers::Asked {
                provider: None,
                model: None,
                effort: None,
            },
            None,
            |_| Ok(()),
        )
        .unwrap_err();
        assert!(
            piloted.message.contains("cannot have helpers"),
            "{}",
            piloted.message
        );
        assert_eq!(daemon.read(Store::agents).unwrap().len(), 1);
    }

    /// The agent `c1` of `a_daemon_with` says `pieces` (text, message id), an event of the
    /// daemon's own recorded after each of the first `between` of them: the numbers of its
    /// pieces then skip, as they do when anything else of the daemon is recorded meanwhile.
    fn said_with_the_daemon_recording(
        daemon: &Daemon,
        pieces: &[(&str, Option<&str>)],
        between: usize,
    ) {
        for (at, (text, id)) in pieces.iter().enumerate() {
            let mut data = json!({"text": text});
            if let Some(id) = id {
                data["message_id"] = (*id).into();
            }
            daemon
                .write(|store| {
                    let event = store.append_agent_event("c1", "agent.message", data, true)?;
                    Ok(((), Some(event)))
                })
                .unwrap();
            if at < between {
                daemon
                    .write(|store| {
                        let event = store.append_event("remote.connected", json!({}))?;
                        Ok(((), Some(event)))
                    })
                    .unwrap();
            }
        }
    }

    #[test]
    fn a_secret_a_cut_left_the_start_of_shows_none_of_it() {
        let known = secrets::Secrets::new(&Default::default(), &["hunter2-hunter2".to_owned()]);
        let said = "ran `login hunter2-hunter‹+12 chars›` in api, then hunter2-hunter2…";

        let masked = mask_cut(said, &known);

        assert_eq!(
            masked,
            "ran `login [masked]‹+12 chars›` in api, then [masked]…"
        );
    }

    #[test]
    fn a_message_whose_pieces_the_daemon_s_own_events_part_is_one_message() {
        let dir = tempfile::tempdir().unwrap();
        let daemon = a_daemon_with(dir.path(), &crate::daemon::tests::an_agent("c1"));
        // What `agents::Speech` records of one reply when the daemon holds the end of it back: the
        // settled part, then the held part at the turn's end, and the daemon recorded something
        // else of its own between them.
        said_with_the_daemon_recording(
            &daemon,
            &[("The export is ", None), ("finished, CSV and JSON.", None)],
            1,
        );

        assert_eq!(
            last_messages_after(&daemon, "c1", 0),
            ["The export is finished, CSV and JSON."]
        );
    }

    #[test]
    fn two_messages_of_the_agent_with_an_event_of_its_own_between_stay_two() {
        let dir = tempfile::tempdir().unwrap();
        let daemon = a_daemon_with(dir.path(), &crate::daemon::tests::an_agent("c1"));
        said_with_the_daemon_recording(&daemon, &[("First.", None)], 0);
        daemon
            .write(|store| {
                let event = store.append_agent_event("c1", "agent.tool_call", json!({}), true)?;
                Ok(((), Some(event)))
            })
            .unwrap();
        said_with_the_daemon_recording(&daemon, &[("Second.", None)], 0);

        assert_eq!(last_messages_after(&daemon, "c1", 0), ["First.", "Second."]);
    }

    /// What the agent `c1` said, from the page after `after`, read page by page to the end by a
    /// reader who knows `values`: what each line says, and where each page stopped.
    fn read_to_the_end(
        daemon: &Daemon,
        mut after: u64,
        values: &[String],
    ) -> (Vec<String>, Vec<u64>) {
        let agent = daemon.read(|store| store.agent("c1")).unwrap().unwrap();
        let (mut said, mut stops) = (Vec::new(), Vec::new());
        loop {
            let page = conversation(daemon, &agent, after, values).unwrap();
            said.extend(
                page.lines
                    .iter()
                    .filter_map(|line| Some(line.split_once(" said: ")?.1.to_owned())),
            );
            assert!(!page.more || page.after > after, "a page that never ends");
            after = page.after;
            stops.push(after);
            if !page.more {
                return (said, stops);
            }
        }
    }

    #[test]
    fn a_message_longer_than_a_page_is_read_whole_with_no_part_twice_nor_missing() {
        const SECRET: &str = "hunter2-hunter2";
        for id in [None, Some("m1")] {
            let dir = tempfile::tempdir().unwrap();
            let daemon = a_daemon_with(dir.path(), &crate::daemon::tests::an_agent("c1"));
            // A secret across every cut, each part told from the others.
            let whole: String = (0..40)
                .map(|n| {
                    format!(
                        "{n:04}{}{SECRET}",
                        "x".repeat(LINE_CHARS - 4 - SECRET.len())
                    )
                })
                .collect();
            let whole = format!("ten chars {whole}");
            let pieces = secrets::pieces(&whole, LINE_CHARS);
            assert!(pieces[..40].iter().all(|piece| !piece.ends_with(SECRET)));
            let pieces: Vec<_> = pieces.into_iter().map(|piece| (piece, id)).collect();
            said_with_the_daemon_recording(&daemon, &pieces, 0);

            let (said, stops) = read_to_the_end(&daemon, 0, &[SECRET.to_owned()]);

            assert!(stops.len() > 2, "{stops:?}");
            assert!(said.iter().all(|line| line.chars().count() <= LINE_CHARS));
            let masked = whole.replace(SECRET, "[masked]");
            assert!(said.concat() == masked, "{id:?}: {stops:?}");
            // From any number, a page of before included: what follows it, no half of a secret.
            let events = daemon
                .read(|store| store.agent_events("c1", 0, 100))
                .unwrap();
            for event in events {
                let (rest, _) = read_to_the_end(&daemon, event.seq, &[SECRET.to_owned()]);
                let rest = rest.concat();
                assert!(masked.ends_with(&rest), "{id:?} after {}", event.seq);
            }
        }
    }

    #[test]
    fn a_message_still_being_written_holds_back_what_may_start_a_secret() {
        let secret = "open sesame now".to_owned();
        let dir = tempfile::tempdir().unwrap();
        let daemon = a_daemon_with(dir.path(), &crate::daemon::tests::an_agent("c1"));
        let values = [secret];
        let said = |text| said_with_the_daemon_recording(&daemon, &[(text, Some("m1"))], 0);
        said("The words are ");
        said("then open ");

        let (first, stops) = read_to_the_end(&daemon, 0, &values);
        assert_eq!(first, ["The words are "]);
        let until = readable_to(&daemon, "c1", &values).unwrap();
        assert_eq!(
            last_messages_between(&daemon, "c1", 0, until, &values),
            ["The words are "]
        );
        said("sesame ");
        let (second, again) = read_to_the_end(&daemon, stops[0], &values);
        assert!(second.is_empty(), "{second:?}");
        assert_eq!(again, stops);
        said("now, and it opens.");
        let (third, _) = read_to_the_end(&daemon, again[0], &values);

        assert_eq!(third, ["then [masked], and it opens."]);
    }

    #[test]
    fn a_secret_across_another_event_of_the_agent_is_masked() {
        let values = ["open sesame now".to_owned()];
        for (name, id) in [
            ("agent.link_shown", None),
            ("agent.link_shown", Some("m1")),
            ("agent.tool_call", Some("m1")),
        ] {
            let dir = tempfile::tempdir().unwrap();
            let daemon = a_daemon_with(dir.path(), &crate::daemon::tests::an_agent("c1"));
            let between = || {
                daemon
                    .write(|store| {
                        let event = store.append_agent_event("c1", name, json!({}), true)?;
                        Ok(((), Some(event)))
                    })
                    .unwrap();
            };
            said_with_the_daemon_recording(&daemon, &[("They say open ", id)], 0);
            between();
            let (said, _) = read_to_the_end(&daemon, 0, &values);
            assert!(said.is_empty(), "{name} {id:?}: {said:?}");
            // A piece of the value alone, then its end.
            said_with_the_daemon_recording(&daemon, &[("sesame ", id)], 0);
            between();
            said_with_the_daemon_recording(&daemon, &[("now, and wait", id)], 0);

            let (said, _) = read_to_the_end(&daemon, 0, &values);
            match id {
                Some(_) => assert_eq!(said, ["They say [masked], and wait"], "{name}"),
                None => assert_eq!(said, ["They say [masked]", ", and wait"], "{name}"),
            }
            let last = last_messages_between(&daemon, "c1", 0, u64::MAX, &values);
            let last = quoted(&last, &values, "");
            assert_eq!(last, "They say [masked], and wait", "{name} {id:?}");
            let events = daemon.read(|store| store.agent_events("c1", 0, 100));
            let events = events.unwrap();
            let known = secrets::Secrets::new(&Default::default(), &values);
            for event in &events {
                let (rest, _) = read_to_the_end(&daemon, event.seq, &values);
                let rest = rest.concat();
                assert!("They say [masked], and wait".ends_with(&rest), "{rest}");
            }
            // As `session_read` shows them, each piece a message of its own.
            let apart: Vec<String> = events
                .iter()
                .filter(|event| event.name == "agent.message")
                .map(|event| {
                    let piece = [(event.seq, piece_of(event).to_owned())];
                    masked_there(&daemon, "c1", &piece, &known, &values).unwrap()
                })
                .collect();
            assert_eq!(apart, ["They say [masked]", "", ", and wait"], "{name}");
        }
    }

    #[test]
    fn an_agent_in_no_turn_holds_nothing_back() {
        let dir = tempfile::tempdir().unwrap();
        let idle = Agent {
            state: AgentState::Idle,
            ..crate::daemon::tests::an_agent("c1")
        };
        let daemon = a_daemon_with(dir.path(), &idle);
        said_with_the_daemon_recording(&daemon, &[("It is open", Some("m1"))], 0);

        let (said, _) = read_to_the_end(&daemon, 0, &["open sesame now".to_owned()]);

        assert_eq!(said, ["It is open"]);
    }

    #[test]
    fn a_message_that_ended_holds_nothing_back() {
        let dir = tempfile::tempdir().unwrap();
        let daemon = a_daemon_with(dir.path(), &crate::daemon::tests::an_agent("c1"));
        said_with_the_daemon_recording(&daemon, &[("It is open", None)], 0);
        daemon
            .write(|store| {
                let event = store.append_agent_event("c1", "agent.turn_ended", json!({}), true)?;
                Ok(((), Some(event)))
            })
            .unwrap();

        let (said, _) = read_to_the_end(&daemon, 0, &["open sesame now".to_owned()]);

        assert_eq!(said, ["It is open"]);
    }

    #[test]
    fn a_secret_across_the_cut_of_what_an_agent_was_sent_is_masked() {
        let dir = tempfile::tempdir().unwrap();
        let daemon = a_daemon_with(dir.path(), &crate::daemon::tests::an_agent("c1"));
        let text = format!("{}hunter2-hunter2", "x".repeat(LINE_CHARS - 7));
        daemon
            .write(|store| {
                let data = json!({"text": text});
                let event = store.append_agent_event("c1", "agent.prompted", data, true)?;
                Ok(((), Some(event)))
            })
            .unwrap();
        let agent = daemon.read(|store| store.agent("c1")).unwrap().unwrap();

        let page = conversation(&daemon, &agent, 0, &["hunter2-hunter2".to_owned()]).unwrap();

        let line = page.lines.concat();
        assert!(line.contains(" sent: xxx"), "{line}");
        assert!(!line.contains("hunter2"), "{line}");
    }

    #[test]
    fn a_duration_is_said_in_its_unit() {
        assert_eq!(ago(40_000), "40 s");
        assert_eq!(ago(12 * 60_000), "12 min");
        assert_eq!(ago(3 * 3_600_000), "3 h");
    }

    #[test]
    fn a_conversation_line_keeps_what_a_parent_reads() {
        let known = secrets::Secrets::new(&Default::default(), &[]);
        let line = |name: &str, data: Value| conversation_line(name, &data, &known);
        assert_eq!(
            line("agent.reported", json!({"text": "done"})).as_deref(),
            Some("reported: done")
        );
        assert_eq!(
            line(
                "agent.tool_served",
                json!({"tool": "fs_read", "outcome": "ok"})
            )
            .as_deref(),
            Some("fs_read (ok)")
        );
        assert!(line("agent.thought", json!({"text": "hm"})).is_none());
        assert!(line("agent.tool_call", json!({"update": true, "title": "x"})).is_none());
    }

    /// The store accesses `serve` makes, measured as a request's are.
    pub(crate) fn store_accesses<T>(daemon: &Daemon, serve: impl FnOnce() -> T) -> (T, u64) {
        daemon.timings.set(true);
        let request = crate::timings::Request::begin("test", "test", None);
        let served = crate::timings::Request::sync_scope(Some(&request), serve);
        (served, request.store_accesses())
    }

    /// #2485: who needs the user is known in one access to the store, whatever the number of live
    /// sessions, an open window asking it at each event.
    #[test]
    fn who_needs_the_user_is_read_in_one_store_access() {
        let dir = tempfile::tempdir().unwrap();
        let waiting = |id: &str, waiting_on_answer: bool| Agent {
            state: AgentState::Idle,
            waiting_on_answer,
            ..crate::daemon::tests::an_agent(id)
        };
        let daemon = a_daemon_with(dir.path(), &waiting("r0", true));
        for n in 1..100 {
            let agent = waiting(&format!("r{n}"), false);
            daemon
                .write(|store| {
                    store
                        .create_agent(&agent, ("agent.created", json!({})))
                        .map(|event| ((), event))
                })
                .unwrap();
        }
        let asked = AgentTrees {
            needs_user: true,
            ..AgentTrees::default()
        };

        let (needing, accesses) =
            store_accesses(&daemon, || needing_the_user(&daemon, &asked).ok().unwrap());

        assert_eq!(needing, json!({"sessions": ["r0"]}));
        assert_eq!(accesses, 1);
    }

    /// `agent.trees` (#1744): a live root whose tree holds 1,000 ended agents is listed in a
    /// bounded number of store accesses, not one or more per agent it holds.
    #[test]
    fn agent_trees_makes_a_bounded_number_of_store_calls_with_1000_ended_agents() {
        let dir = tempfile::tempdir().unwrap();
        let root = Agent {
            state: AgentState::Idle,
            ..crate::daemon::tests::an_agent("r1")
        };
        let daemon = a_daemon_with(dir.path(), &root);
        daemon
            .write(|store| {
                for n in 0..1_000 {
                    let ended = Agent {
                        state: AgentState::Ended,
                        role: "worker".into(),
                        parent: Some("r1".into()),
                        depth: 1,
                        created_at: root.created_at + 1 + n,
                        ..crate::daemon::tests::an_agent(&format!("c{n:04}"))
                    };
                    store.create_agent(&ended, ("agent.created", json!({})))?;
                }
                // An ended session beside it, which a live-only listing leaves out.
                let gone = Agent {
                    state: AgentState::Ended,
                    created_at: root.created_at - 1,
                    ..crate::daemon::tests::an_agent("r0")
                };
                store
                    .create_agent(&gone, ("agent.created", json!({})))
                    .map(|event| ((), event))
            })
            .unwrap();

        let began = std::time::Instant::now();
        let (listed, accesses) = store_accesses(&daemon, || {
            trees(&daemon, &AgentTrees::default()).ok().unwrap()
        });
        println!(
            "agent.trees: {accesses} store accesses, {:.0} ms",
            began.elapsed().as_secs_f64() * 1000.0
        );
        assert_eq!(listed["trees"].as_array().unwrap().len(), 1, "{listed}");
        assert_eq!(
            listed["trees"][0]["agents"].as_array().unwrap().len(),
            1_001
        );
        assert_eq!(listed["hidden"], 1);
        assert!(accesses <= 40, "{accesses} store accesses");
    }
}
