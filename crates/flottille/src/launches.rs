//! Sessions and children an agent starts on another of the user's machines (`docs/remote.md`,
//! "Starting a session on another machine"): `agent_launch` with `machine`.
//!
//! On the caller's machine, the launch is checked against what that machine offers, sent as the
//! `launch` machine message, then the caller's place travels by itself (`travel.rs`). On the
//! machine it runs on, its gate judges it every time, child or led, before any code is taken:
//! the code of a launch it did not record is refused, and a workspace made of it runs its setup
//! only once the launch is allowed (at once in Full or by the judge, or by the user's answer).
//! The agent gets no network and no tool to move code: the transport is the daemons'.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;

use flottille_core::agent::{Agent, FIRST_WITH_ACCOUNTS, GateMode};
use flottille_core::approval::{self, Judgement, Kind, Request, RequestState};
use flottille_core::project::Project;
pub(crate) use flottille_core::store::Launch;
use flottille_core::store::{LaunchFilter, LaunchRefused, now_ms};
use flottille_link::{
    LaunchAsk, LaunchStart, Link, LinkError, MachineMessage, Message, PublicKey, Received, Role,
    UNKNOWN_MESSAGE,
};
use serde_json::{Value, json};

use crate::agents::{self, DEPTH_LIMIT, New};
use crate::daemon::Daemon;
use crate::git::{Class, held};
use crate::link::Remote;
use crate::mcp::{Masks, Outcome};
use crate::place::Place;
use crate::projects;
use crate::starts::Chosen;
use crate::travel::Snapshots;
use crate::travelled::Found;
use crate::tree::{LaunchKind, Slot};

/// The most launches one machine may leave here waiting for their code: past them, its next is
/// refused, so that a machine that sends launches and never their code fills no disk.
const MOST_WAITING: usize = 4;

/// The most launches of one machine, of any kind, that may wait here for the user's answer: past
/// them, its next is refused, so that a machine fills no list of requests.
pub(crate) const MOST_HELD: usize = 4;

/// How long a launch may wait for its code before it is forgotten, with what came of it.
const WAITING_FOR_CODE: Duration = Duration::from_secs(60 * 60);

/// The longest title a launch of another machine may have, in characters: it is shown on a card.
const LONGEST_TITLE: usize = 200;

/// The longest branch name a launch of another machine may give, in bytes.
const LONGEST_BRANCH: usize = 255;

/// What an agent asked `agent_launch` to start on another machine.
pub struct Asked {
    pub kind: LaunchKind,
    pub title: String,
    pub brief: String,
    pub provider: String,
    pub model: Option<String>,
    pub effort: Option<String>,
    /// The account of its provider it named, of that machine's.
    pub account: Option<String>,
    pub role: String,
    /// A bot's task the session serves, attached to it here once it is placed there.
    pub task: Option<u64>,
    /// Where a session starts; a child in its parent's place as it is.
    pub starts: Option<Chosen>,
}

type Done = Result<Outcome, Outcome>;

fn refused(text: impl Into<String>) -> Outcome {
    Outcome::Refused(text.into())
}

pub(crate) fn kind_word(kind: LaunchKind) -> &'static str {
    match kind {
        LaunchKind::Child => "child",
        LaunchKind::Led => "led",
        LaunchKind::Handed => "handed",
    }
}

/// Whether `id` is an agent's id as a machine names one: 1 to 64 letters, digits, dashes or
/// underscores.
fn agent_id(id: &str) -> bool {
    (1..=64).contains(&id.len())
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

/// The mode of `caller`'s tree as another machine is told it, with a launch or a call: its root,
/// and the mode's word, Full included (`docs/remote.md`, "Machines are one").
pub(crate) fn mode_sent(daemon: &Daemon, caller: &Agent) -> (String, &'static str) {
    let tree = crate::tree::root_of(daemon, &caller.id);
    let mode = match crate::judge::mode(daemon, &caller.id) {
        GateMode::Ask => "ask",
        GateMode::Auto => "auto",
        GateMode::Full => "full",
    };
    (tree, mode)
}

/// The mode another machine's launch or call is taken in: the one its tree has there, as a
/// launch or a call of that tree here takes it. A runner is the user: its Full is taken as it is.
/// A device of another role stays bounded by it: never Full.
pub(crate) fn mode_taken(mode: &str, role: Role) -> GateMode {
    match mode {
        "ask" => GateMode::Ask,
        "full" if role == Role::Runner => GateMode::Full,
        _ => GateMode::Auto,
    }
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// The machine named `machine` that an agent's call starts something on (a session, a bot), as
/// the link to the user's machines: refused when it is this machine (`leave machine out to <verb>
/// it here`) or one that runs no agent.
pub(crate) async fn runner_named(
    daemon: &Arc<Daemon>,
    machine: &str,
    verb: &str,
) -> Result<Arc<crate::link::Remote>, String> {
    let remote = crate::link::remote_of(daemon)
        .map_err(|_| "refused: this machine is linked to no other: remote is off".to_owned())?;
    let (members, this) = {
        let remote = remote.clone();
        crate::timings::spawn_blocking(move || remote.members())
            .await
            .unwrap_or_else(|_| Err("the member list could not be read".to_owned()))
            .map_err(|why| format!("refused: {why}"))?
    };
    if machine == this {
        return Err(format!(
            "refused: {machine} is this machine: leave machine out to {verb} it here"
        ));
    }
    flottille_link::runs_agents(&members, machine, "agent.start")
        .map_err(|why| actioned(&why.to_string(), machine, ""))?;
    Ok(remote)
}

/// Starts what `caller` asked on the machine named `machine`, in a workspace of `project` made there
/// of what goes with it: a child's of its parent's place, a session's of where it starts. Refused at
/// once when that machine cannot take it, answered at once with the agent it started there, or the
/// request that waits for the user there.
pub async fn launch(
    daemon: &Arc<Daemon>,
    caller: &Agent,
    project: &str,
    machine: &str,
    asked: Asked,
) -> Done {
    let remote = runner_named(daemon, machine, "start")
        .await
        .map_err(refused)?;
    remote.link_to(machine).map_err(|why| {
        refused(format!(
            "refused: {}",
            actioned(&why, machine, &asked.provider)
        ))
    })?;
    let project = projects::load_project(daemon, project).map_err(|f| refused(f.message))?;
    let child = asked.kind == LaunchKind::Child;
    let offers = remote.offers();
    // No program of Flottille's is signed in anywhere: said as such, never as one signed out.
    if crate::providers::get(&asked.provider).is_none()
        && let Some((_, offered)) = offers.iter().find(|(name, _)| name == machine)
    {
        let accounts = remote.accounts_of(machine);
        let programs = crate::accounts::programs(&offered.agents, &accounts);
        let named = &asked.provider;
        let why = crate::accounts::no_program(named, Some(machine), &programs, &accounts);
        return Err(refused(format!("refused: {why}")));
    }
    let takes = |name: &str| {
        offers
            .iter()
            .find(|(offering, _)| offering == name)
            .map(|(_, offers)| {
                // The project goes with the launch: only the agent and the slots bound it.
                // An account named is judged there: what is offered says the default one alone.
                let named = asked.account.is_some() && name == machine;
                let why = match named {
                    true => None,
                    false => offers.agent_refusal(name, Some(&asked.provider)),
                };
                let full = child
                    && offers
                        .projects
                        .iter()
                        .any(|offered| offered.name == project.name && offered.slots == 0);
                match (why, full) {
                    (Some(why), _) => Some(why),
                    (None, true) => Some(format!(
                        "{name} has no slot free for project {}",
                        project.name
                    )),
                    (None, false) => None,
                }
            })
    };
    let refusal = match takes(machine) {
        None => Some(format!(
            "{machine} has not said yet what it offers: try again in a moment"
        )),
        Some(why) => why,
    };
    if let Some(why) = refusal {
        let others: Vec<&str> = offers
            .iter()
            .map(|(name, _)| name.as_str())
            .filter(|name| *name != machine && takes(name) == Some(None))
            .collect();
        let others = match others.as_slice() {
            [] => String::new(),
            [one] => format!("; {one} would take it"),
            [rest @ .., last] => format!("; {} and {last} would take it", rest.join(", ")),
        };
        let signed_in = match why.contains("is not signed in on") {
            true => {
                let accounts = remote.accounts_of(machine);
                crate::accounts::signed_in_said(&asked.provider, &accounts)
            }
            false => String::new(),
        };
        let why = actioned(&why, machine, &asked.provider);
        let runs_there = offers
            .iter()
            .find(|(name, _)| name == machine)
            .is_some_and(|(_, offers)| offers.agents.contains(&asked.provider));
        let way = match &asked.model {
            Some(model) if !runs_there => {
                crate::named_models::way_out(model, &remote.models_of(machine))
            }
            _ => String::new(),
        };
        return Err(refused(format!("refused: {why}{others}{signed_in}{way}")));
    }
    // A child counts in its parent's project cap here too, refused above it, never queued.
    let _slot = match child {
        true => Some(Slot::take(daemon, &project.name, project.max_children)?),
        false => None,
    };
    let place = place_of(daemon, caller.workspace.as_deref(), &project)?;
    let branch = asked.starts.as_ref().and_then(Chosen::branch);
    let identities = crate::travelled::identities(&project, &place).await;
    let settings = projects::travelling(daemon, &project.name).map_err(|f| refused(f.message))?;
    if serde_json::to_string(&settings)
        .is_ok_and(|text| text.len() > crate::travelled::LONGEST_SETTINGS)
    {
        return Err(refused(format!(
            "refused: the settings of {} are more than {} KiB: they cannot travel",
            project.name,
            crate::travelled::LONGEST_SETTINGS / 1024
        )));
    }
    let repositories: Vec<String> = place.iter().map(|(path, _)| path.clone()).collect();
    let (of, paths) = (project.clone(), repositories.clone());
    let copied = move || crate::travelled::copied(&of, &paths);
    let copied = held::read_in(&project.folder, Class::Read, copied);
    let copied = copied
        .await
        .map_err(|why| refused(format!("refused: {why}")))?;
    let launch = flottille_core::agent::new_id().map_err(|error| refused(error.to_string()))?;
    let mut snapshots = Snapshots::of(&launch);
    let taken = match &asked.starts {
        Some(starts) => starts.sent(&mut snapshots, machine).await,
        None => {
            let mut taken = Ok(Vec::new());
            for (_, folder) in &place {
                if let Err(why) = snapshots.take(folder).await {
                    taken = Err(crate::starts::unsent(machine, &why));
                    break;
                }
            }
            taken
        }
    };
    let taken = match branch {
        Some(branch) => taken.map(|starts| (starts, branch.to_owned())),
        None => match (taken, branch_of(&place[0].1).await) {
            (Ok(starts), Ok(branch)) => Ok((starts, branch)),
            (Err(why), _) => Err(why),
            (_, Err(why)) => Err(why.trim_start_matches("refused: ").to_owned()),
        },
    };
    let (starts, branch) = match taken {
        Ok(taken) => taken,
        Err(why) => {
            snapshots.remove().await;
            return Err(refused(format!("refused: {why}")));
        }
    };
    // Read from here on, with no wait before it is sent: what was fetched and taken took its time, and
    // the mode is the one its tree has now, over the link that is there now.
    let left = project.name.as_str();
    let left =
        crate::bots::is_bot(daemon, &caller.id) && !crate::bots::covers(daemon, &caller.id, left);
    let linked = match left {
        true => Err(format!(
            "the project {} left your scope meanwhile",
            project.name
        )),
        false => remote
            .link_to(machine)
            .map_err(|why| actioned(&why, machine, &asked.provider)),
    };
    let (link, key) = match linked {
        Ok(linked) => linked,
        Err(why) => {
            snapshots.remove().await;
            return Err(refused(format!("refused: {why}")));
        }
    };
    let (tree, mode) = mode_sent(daemon, caller);
    let mut accounts = crate::accounts::chosen_for(daemon, caller);
    let mut message = LaunchAsk {
        launch: launch.clone(),
        caller: caller.id.clone(),
        tree,
        kind: kind_word(asked.kind).to_owned(),
        project: project.name.clone(),
        title: asked.title.clone(),
        brief: asked.brief.clone(),
        provider: asked.provider.clone(),
        model: asked.model.clone(),
        effort: asked.effort.clone(),
        role: Some(asked.role.clone()),
        mode: mode.to_owned(),
        switch: None,
        branch: branch.clone(),
        repositories: repositories.clone(),
        identities,
        settings: Some(settings),
        launched: launched(daemon, caller),
        depth: caller.depth,
        copied,
        tools: crate::across::carried(daemon, caller),
        account: accounts.remove(FIRST_WITH_ACCOUNTS),
        accounts,
        named_account: asked.account.clone(),
        bot: crate::bots::carried(daemon, &caller.id),
        task: asked.task,
        starts: crate::starts::bounded(&starts),
    };
    let judged = match launch_judged(&remote, &link, &mut message).await {
        Ok(judged) => judged,
        Err(error) => {
            snapshots.remove().await;
            return Err(refused(format!(
                "refused by {machine}: {}",
                actioned(&error.to_string(), machine, &asked.provider)
            )));
        }
    };
    let mut record = Launch {
        way: "out".into(),
        machine: hex(key.as_bytes()),
        launch: launch.clone(),
        caller: caller.id.clone(),
        kind: message.kind.clone(),
        project: project.name.clone(),
        state: judged["state"].as_str().unwrap_or("held").to_owned(),
        request: None,
        agent: None,
        workspace: None,
        workspace_id: None,
        asked: serde_json::to_value(&message).unwrap_or_default(),
        at: now_ms(),
    };
    // One started for another bot keeps its bound, whatever the mode of its tree becomes, and found
    // again too.
    if let Some(bound) = crate::bot_talk::bound(daemon, &caller.id) {
        record.asked["lent"] = json!(bound);
    }
    // Said to its caller, whatever its machine was sent of it.
    record.asked["starts"] = json!(starts);
    // Kept before the code goes, so that a child counts in the cap here from now on, and that what
    // became of it is asked whatever is cut or restarted.
    let sending = match crate::across::launch_kept(daemon, &record, machine) {
        Ok(sending) => sending,
        Err(why) => {
            snapshots.remove().await;
            return Err(refused(why));
        }
    };
    drop(_slot);
    let mut placing = None;
    let sent = crate::travel::send_placing(
        daemon,
        machine,
        &project.name,
        &place,
        &snapshots,
        crate::travel::Testing::default(),
        || placing = Some(Placing::new(&remote, &record.machine, &launch, &caller.id)),
    )
    .await;
    let placed = match sent {
        Ok(placed) => Some(placed),
        Err(crate::travel::Unplaced::Cut(_)) => None,
        Err(crate::travel::Unplaced::Refused(why)) => {
            sending.dropped().await;
            snapshots.remove().await;
            let why = crate::starts::unsent(machine, &why);
            return Err(refused(format!("refused: {why}")));
        }
    };
    if let (Some(placing), Some(placed)) = (&placing, &placed) {
        if let Some(session) = placed["session"].as_str() {
            placing.named(session);
        }
        while crate::across::playing_slow_call() {
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    }
    let outcome = sending.placed(caller, placed).await;
    drop(placing);
    // Slow (git), so after the write that ends the wait of the session's first calls.
    snapshots.remove().await;
    Ok(outcome)
}

/// What the caller of the launch `id`, sent with its code to the machine of key `key` named
/// `machine`, is told of `placed`, what that machine answered, recorded already: `None` when it
/// names no session.
pub(crate) fn placed_said(
    daemon: &Daemon,
    (key, machine): (&str, &str),
    id: &str,
    placed: &Value,
) -> Option<String> {
    placed["session"].as_str()?;
    let launch = daemon
        .read(|store| store.launches("out", Some(key), LaunchFilter::Named(id)))
        .ok()?
        .into_iter()
        .next()?;
    let mut placed = placed.clone();
    // The user there may have answered before this was recorded: their answer, come first, was
    // kept (`Store::decide_launch`), and the caller is never told it waits for it.
    if placed["request"].is_u64() && launch.state != "held" {
        placed["decided"] = launch.state.clone().into();
    }
    let title = launch.asked["title"].as_str().unwrap_or_default();
    let starts = starts_of(&launch.asked);
    Some(answer_to_caller(
        &launch.kind,
        title,
        machine,
        id,
        &placed,
        &starts,
    ))
}

/// Where the session of a launch starts, as the message it was asked with says it; nothing for a
/// child, nor for a launch of a machine of before.
fn starts_of(asked: &Value) -> Vec<LaunchStart> {
    serde_json::from_value(asked["starts"].clone()).unwrap_or_default()
}

/// The account of each program its launch follows, by its first name.
fn followed(asked: &LaunchAsk) -> BTreeMap<String, String> {
    let mut accounts = asked.accounts.clone();
    if let Some(account) = &asked.account {
        accounts.insert(FIRST_WITH_ACCOUNTS.to_owned(), account.clone());
    }
    accounts
}

/// What the launch `asked` of another machine runs on here, in `project`: as one asked here does.
fn runs_on(
    daemon: &Daemon,
    project: &Project,
    asked: &LaunchAsk,
) -> Result<crate::accounts::Runs, String> {
    let named = asked.named_account.as_deref();
    let on = crate::providers::Asked {
        provider: Some(asked.provider.clone()),
        model: asked.model.clone(),
        effort: asked.effort.clone(),
    };
    crate::accounts::for_launch(daemon, project, on, &followed(asked), named)
}

/// Sends a launch, and gives what that machine judged of it. One of before knows no account but
/// Claude's, or no start either, and refuses the whole message for it: it is sent again without the
/// accounts of the providers the launch is not on, then without the starts, its workspace the same. The
/// account it runs on is never dropped in silence: such a machine has none of that name.
async fn launch_judged(
    remote: &Remote,
    link: &Link,
    asked: &mut LaunchAsk,
) -> Result<Value, LinkError> {
    let message =
        |asked: &LaunchAsk| Message::Machine(MachineMessage::Launch(Box::new(asked.clone())));
    let unknown = |judged: &Result<Value, LinkError>| matches!(judged, Err(LinkError::Declined { reason, .. }) if reason == UNKNOWN_MESSAGE);
    let mut judged = remote.send(link, &message(asked)).await;
    let own = asked.provider.clone();
    // The one the agent named is never dropped, nor tried by a name that machine may not know.
    if unknown(&judged)
        && let Some(account) = &asked.named_account
        && let Err(LinkError::Declined { reason, .. }) = &mut judged
    {
        *reason = format!(
            "its Flottille is too old to be told the account {account}: the user updates it, or \
             leave account out"
        );
        return judged;
    }
    // The first account is the only one it has: it needs no name.
    let needed = |provider: &String, account: &String| {
        *provider == own && account != flottille_core::provider::DEFAULT_ACCOUNT
    };
    if unknown(&judged) && asked.accounts.iter().any(|(of, on)| !needed(of, on)) {
        asked.accounts.retain(|of, on| needed(of, on));
        judged = remote.send(link, &message(asked)).await;
    }
    if unknown(&judged)
        && let Some(account) = asked.accounts.get(&own)
        && let Err(LinkError::Declined { reason, .. }) = &mut judged
    {
        *reason = format!(
            "its Flottille is too old to run a session on {}: update it",
            crate::quota::account_said(&own, account)
        );
        return judged;
    }
    if unknown(&judged) && !asked.starts.is_empty() {
        asked.starts.clear();
        judged = remote.send(link, &message(asked)).await;
    }
    judged
}

/// The branch each repository of `launch`, sent here, started from, by its path.
pub(crate) fn bases_of(launch: &Launch) -> std::collections::BTreeMap<String, String> {
    let starts = starts_of(&launch.asked["asked"]).into_iter();
    starts.map(|start| (start.path, start.branch)).collect()
}

/// `why` a launch on `machine` is refused, with the window's action that would let it through,
/// when there is one: never a command line, which the agent cannot run and the user would have
/// to look up (`docs/remote.md`, "Starting a session on another machine").
fn actioned(why: &str, machine: &str, provider: &str) -> String {
    let action = if why.contains("is not signed in on") {
        let title = match provider {
            "claude" => "Claude",
            "codex" => "Codex",
            "opencode" => "OpenCode",
            other => other,
        };
        format!("Sign in to {title} on {machine} in Settings › Programs")
    } else if why.contains("no agent is signed in on") {
        format!("Sign in to an agent on {machine} in Settings › Programs")
    } else if why.contains("is offline since") {
        format!("Settings › Machines says when {machine} is back")
    } else if why.contains("it runs no agent") {
        format!("Settings › Machines says the role of each machine: {machine}'s is not a runner")
    } else if why.contains("has no slot free") {
        format!("{machine} takes one once one of its helpers there ends")
    } else {
        return why.to_owned();
    };
    let why = why.trim_end_matches('.');
    format!("{why}. {action}")
}

/// What the caller is told of its launch on `machine`, of `kind` titled `title`: held, and once
/// started, the result of the user's answer when it was held.
fn answer_to_caller(
    kind: &str,
    title: &str,
    machine: &str,
    launch: &str,
    placed: &Value,
    starts: &[LaunchStart],
) -> String {
    let id = placed["session"].as_str().unwrap_or_default();
    let named = format!("\"{title}\" (agent {id})");
    let there = placed["branch"].as_str().unwrap_or_default();
    let workspace = placed["workspace"].as_str().unwrap_or_default();
    let place = format!("in workspace {workspace} there");
    let place = match starts {
        starts if crate::starts::copies(starts) => format!(
            "{place}, a copy of your place: your branch and your uncommitted changes, on {there}"
        ),
        _ => format!("{place}, on {there}"),
    };
    let place = match starts {
        [] => place,
        starts => format!("{place}, started from {}", crate::starts::said(starts)),
    };
    let back = format!(
        "Its commits come back to you on refs/flottille/machines/{machine}/{launch}/{there} of \
         each repository, which you review and merge as you would a local helper's work; nothing \
         moves your branch."
    );
    let kept = match placed["kept"].as_str() {
        Some(whose) => {
            let project = placed["project"].as_str().unwrap_or_default();
            let whose = match whose {
                "user" => format!("which the user registered on {machine}: it keeps its own"),
                _ => format!(
                    "which Flottille made on {machine} for another machine's launches: it keeps \
                     that machine's"
                ),
            };
            format!(" It runs in the project {project} there, {whose} settings, not yours.")
        }
        None => String::new(),
    };
    let on = crate::accounts::ran(
        placed["account"]["on"].as_str(),
        placed["account"]["missing"].as_str(),
        Some(machine),
    );
    let back = format!("{back}{kept}{on}");
    // Said as a call held here, then where it will run: the user's answer comes as a held call's.
    if let Some(number) = placed["request"].as_u64() {
        // Unless that answer came before this call returned: it was handed to the caller already.
        let asked = format!("Request #{number} on {machine} (agent_launch)");
        match placed["decided"].as_str() {
            // Approved, and its session may have ended since: still approved.
            Some("started" | "ended") => {
                return format!(
                    "{asked} was approved by the user there before this call returned: its \
                     result was handed to you."
                );
            }
            Some(_) => {
                return format!(
                    "{asked} was refused by the user there before this call returned. Nothing \
                     was done; the reason was handed to you."
                );
            }
            None => {}
        }
        let waiting = crate::approvals::waiting(number).replacen(
            &format!("#{number}."),
            &format!("#{number} on {machine}."),
            1,
        );
        let follows = match kind {
            "led" => {
                "it runs as your child session: each end of its turns wakes you as a local one's \
                 does, and session_send reaches it"
            }
            "child" => {
                "it runs as your helper: its report, questions and failure come to you as a local \
                 helper's do, and agent_send reaches it"
            }
            _ => "it runs as the user's own session",
        };
        return format!(
            "{waiting}\nIt will run as {named} on {machine} {place}, once allowed. {back} Once \
             the user allows it there, {follows}."
        );
    }
    match kind {
        "child" => format!(
            "Launched {named} on {machine}, {place}. {back} Its report, questions and failure \
             come to you as a local helper's; agent_send, agent_status and agent_stop reach it \
             while {machine} is on, and a message sent while it is off is kept and delivered when \
             it is back."
        ),
        "led" => format!(
            "Started a session as your child, {named}, on {machine}, {place}. It is a real \
             session of {machine}: the user sees it there and may talk to it, and the agent_* \
             tools do not reach it. It asks you its questions: a delivery \
             [flottille:session-turn-ended] wakes you at each end of its turns, with its last \
             message, kept while this machine is off. Answer with session_send, relay to the user \
             with ask, or do nothing; session_read reads it, and forge unsubscribe with its \
             session stops the wakes. {back}"
        ),
        _ => format!(
            "Started a session for the user, {named}, on {machine}, {place}. It is the user's, \
             not your child: the user follows it in the window and the agent_* tools do not reach \
             it. You hear nothing more of it unless it writes to you; you can write to it with \
             session_send. {back}"
        ),
    }
}

/// The launches this machine sent to another whose session there is not recorded here yet: from
/// the moment their code is there and their workspace is asked to the write that names their
/// session (`launch`). A session may call here in its first turn within that round trip, before
/// its launch names it (`across::launches_recorded`).
#[derive(Default)]
pub(crate) struct Placings(std::sync::Mutex<Vec<Placed>>);

/// One launch of [`Placings`]: its machine's key, its id, its caller here, and its session there
/// once that machine answered.
struct Placed {
    machine: String,
    launch: String,
    caller: String,
    session: Option<String>,
}

impl Placings {
    fn lock(&self) -> std::sync::MutexGuard<'_, Vec<Placed>> {
        self.0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Whether a call of the machine of key `machine`, of its agent `caller` aimed at `agent`
    /// here, may be the first call of a session one of these launches starts: `caller` is that
    /// session, or, while that machine has not named it yet, `agent` is the launch's caller.
    pub(crate) fn holds(&self, machine: &str, caller: &str, agent: &str) -> bool {
        self.lock().iter().any(|placed| {
            placed.machine == machine
                && match &placed.session {
                    Some(session) => session == caller,
                    None => placed.caller == agent,
                }
        })
    }
}

/// One launch of [`Placings`], for as long as it lives, however its launch ends.
struct Placing {
    remote: Arc<Remote>,
    launch: String,
}

impl Placing {
    fn new(remote: &Arc<Remote>, machine: &str, launch: &str, caller: &str) -> Placing {
        remote.placing.lock().push(Placed {
            machine: machine.to_owned(),
            launch: launch.to_owned(),
            caller: caller.to_owned(),
            session: None,
        });
        Placing {
            remote: remote.clone(),
            launch: launch.to_owned(),
        }
    }

    /// Its session there, as that machine answered.
    fn named(&self, session: &str) {
        if let Some(placed) = self
            .remote
            .placing
            .lock()
            .iter_mut()
            .find(|placed| placed.launch == self.launch)
        {
            placed.session = Some(session.to_owned());
        }
    }
}

impl Drop for Placing {
    fn drop(&mut self) {
        self.remote
            .placing
            .lock()
            .retain(|placed| placed.launch != self.launch);
    }
}

/// The repositories of a place of `project`, its workspace `workspace` or its main checkout: their
/// paths in the project and their folders here.
pub(crate) fn place_of(
    daemon: &Daemon,
    workspace: Option<&str>,
    project: &Project,
) -> Result<Vec<(String, std::path::PathBuf)>, Outcome> {
    let place: Vec<_> = match workspace {
        Some(name) => {
            let workspace = daemon
                .read(|store| store.workspace(&project.name, name))
                .ok()
                .flatten()
                .ok_or_else(|| refused(format!("refused: your workspace {name} is gone")))?;
            workspace
                .repositories
                .iter()
                .map(|r| (r.path.clone(), workspace.folder_of(&r.path)))
                .collect()
        }
        None => project
            .repositories
            .iter()
            .map(|r| {
                let folder = match r.path.as_str() {
                    "." => project.folder.clone(),
                    path => project.folder.join(path),
                };
                (r.path.clone(), folder)
            })
            .collect(),
    };
    if place.is_empty() {
        return Err(refused("refused: your place has no repository to send"));
    }
    Ok(place)
}

/// The branch `folder` is on.
async fn branch_of(folder: &std::path::Path) -> Result<String, String> {
    let on = crate::git::output(
        folder,
        &["symbolic-ref", "--quiet", "HEAD"],
        crate::git::Class::Read,
    )
    .await
    .map_err(|_| format!("refused: {} is not on a branch", folder.display()))?;
    on.trim()
        .strip_prefix("refs/heads/")
        .map(str::to_owned)
        .ok_or_else(|| format!("refused: {} is not on a branch", folder.display()))
}

// The machine it runs on.

/// A `launch` the machine of `from` sent: checked, judged by this machine's gate, and recorded,
/// so that its code is taken; refused otherwise, with why.
pub(crate) async fn serve(
    remote: Arc<Remote>,
    from: PublicKey,
    received: Received,
    asked: Box<LaunchAsk>,
) {
    let answer = match remote.daemon() {
        None => Err("the daemon is stopping".to_owned()),
        Some(daemon) => judged(&daemon, &remote, &from, *asked).await,
    };
    if let Err(why) = &answer {
        eprintln!("flottille daemon: a launch was refused: {why}");
    }
    received.answer(answer);
}

/// Who the launch's sender is, and this machine's name, by the checked member list.
struct Names {
    from: String,
    /// The sender's role, as the member list says it: the mode its launch is taken in hangs on it.
    role: Role,
    here: String,
    members: flottille_link::Members,
}

fn names(remote: &Remote, from: &PublicKey) -> Result<Names, String> {
    let (members, here) = remote.members()?;
    let member = members
        .by_machine(from)
        .ok_or_else(|| "it is no member's machine".to_owned())?;
    if member.role != Role::Runner {
        return Err(format!(
            "{} is a {}: it runs no agent, so no agent of it launches",
            member.name,
            member.role.word()
        ));
    }
    flottille_link::runs_agents(&members, &here, "agent.start").map_err(|why| why.to_string())?;
    Ok(Names {
        from: member.name.clone(),
        role: member.role,
        here,
        members,
    })
}

/// The project `found` names, as it is or as it would be made.
fn project_of(daemon: &Daemon, found: &Found, asked: &LaunchAsk) -> Project {
    match found {
        Found::Here(project) => (**project).clone(),
        Found::Made { name, folder } => Project::new(
            name,
            folder.clone(),
            asked.repositories.clone(),
            &daemon.paths.data,
        ),
    }
}

/// A launch as its card says it: when it is asked, and again when its setup changed while it was
/// held (`asked_again`).
struct Carded {
    classed: crate::travelled::Classed,
    /// The files its setup copies that the project here lacks: made from the vault entries the
    /// user shares from the caller's machine. A secret written into a file is the user's to allow,
    /// whatever the mode, those shared already named, those not yet asked for (`missing`).
    needs: Vec<crate::travelled::Need>,
    missing: Vec<crate::travelled::Need>,
    /// The setup it plays, in words, and what the answer holds it to (`actions::plays_held`).
    plays: Vec<String>,
    setup: Vec<String>,
    /// What masks all the card says, as any card's words and reasons are.
    masks: Masks,
    /// Where the repositories of the projects here are, read with the rest.
    led: held::Led,
}

impl Carded {
    /// The launch `asked` by the machine named `sender`, of key `machine`, in the project `found`;
    /// an error when the gate refuses it.
    async fn of(
        daemon: &Daemon,
        found: &Found,
        asked: &LaunchAsk,
        kind: LaunchKind,
        mode: GateMode,
        (sender, machine): (&str, &str),
    ) -> Result<Carded, String> {
        let project = project_of(daemon, found, asked);
        let masks = Masks::read(&Place::main(&project, project.folder.clone())).await?;
        // Its project's settings, classed as the same writes of an agent here: one base makes the
        // launch the user's to decide, never the judge's.
        let led = projects::led(daemon).await;
        let (of, folder) = (asked.clone(), project.folder.clone());
        let needs = move || crate::travelled::needs(&of, &folder);
        let needs = held::read_in(&project.folder, Class::Read, needs).await?;
        let mut classed = crate::travelled::classed(daemon, found, asked, (sender, machine), &led)?;
        // No chain without the user, across machines as here: a session another agent started
        // starts a session only as base (`gate::LAUNCHED_LAUNCH`). A child is not held for it, as a
        // launched session's children are not here. A session this machine itself started on the
        // sender is such a session whatever the launch says; of any other caller, the sender's word
        // is taken (the machines are the user's own).
        let launched = asked.launched || started_there(daemon, machine, &asked.caller);
        if launched && kind != LaunchKind::Child {
            classed.base = true;
            classed
                .reasons
                .push(crate::gate::LAUNCHED_LAUNCH.to_owned());
        }
        let missing = crate::travelled::missing(daemon, &needs, sender);
        // Its setup is played as a new workspace's is here, and judged by the same code. A launch
        // from another machine chooses no step: the defaults run.
        let after = classed.after.as_ref().unwrap_or(&project);
        let grant = crate::travelled::launch_grant(asked, after);
        let steps = crate::actions::plays_new(after, None).unwrap_or_default();
        let played = crate::mcp::steps_judged(daemon, &grant, Some(after), &steps)?;
        if mode != GateMode::Full
            && let Some(why) = crate::gate::drives_windows(&played)
        {
            return Err(why);
        }
        let (plays, setup) = crate::actions::plays_held(daemon, after, &steps);
        classed.base |= played.class == crate::gate::Class::Base;
        for reason in played.reasons {
            if !classed.reasons.contains(&reason) {
                classed.reasons.push(reason);
            }
        }
        Ok(Carded {
            classed,
            needs,
            missing,
            plays,
            setup,
            masks,
            led,
        })
    }

    /// The words of the card, in the project `found`.
    fn says(
        &self,
        found: &Found,
        asked: &LaunchAsk,
        kind: LaunchKind,
        names: &Names,
        machine: &str,
    ) -> Vec<String> {
        let sender = names.from.as_str();
        let name_of = |key: &str| {
            let mut members = names.members.members().iter();
            let member = members.find(|member| {
                let theirs = member.machine.as_ref();
                theirs.is_some_and(|k| hex(k.as_bytes()) == key)
            });
            member.map(|member| member.name.clone())
        };
        let mut says = words(kind, asked, sender);
        says.splice(1..1, self.plays.iter().cloned());
        says.splice(
            1..1,
            crate::travelled::words(found, asked, (sender, machine), name_of, &self.classed),
        );
        let lays = crate::travelled::lays(&asked.project, sender, &self.needs, &self.missing);
        says.splice(0..0, lays);
        if !self.missing.is_empty() {
            says.insert(
                0,
                crate::travelled::asked_to_share(&asked.project, &names.here, &self.missing),
            );
        }
        says.iter().map(|said| self.masks.text(said)).collect()
    }

    /// Why it is asked, each once.
    fn reasons(&self, sender: &str) -> Vec<String> {
        let named = |needs: &mut dyn Iterator<Item = &crate::travelled::Need>| -> Vec<String> {
            needs
                .map(|need| format!("{} (the vault entry {})", need.path, need.entry))
                .collect()
        };
        let mut reasons = self.classed.reasons.clone();
        let laid = named(
            &mut self
                .needs
                .iter()
                .filter(|need| !self.missing.contains(need)),
        );
        if !laid.is_empty() {
            reasons.push(format!(
                "it writes into this machine's project secrets of the vault that {sender} shared: {}",
                crate::travelled::listed(&laid)
            ));
        }
        let lacking = named(&mut self.missing.iter());
        if !lacking.is_empty() {
            reasons.push(format!(
                "its setup copies what this machine lacks, which {sender} shares through the \
                 vault: {}",
                crate::travelled::listed(&lacking)
            ));
        }
        reasons.iter().map(|why| self.masks.text(why)).collect()
    }
}

async fn judged(
    daemon: &Arc<Daemon>,
    remote: &Arc<Remote>,
    from: &PublicKey,
    mut asked: LaunchAsk,
) -> Result<Value, String> {
    let names = {
        let (remote, from) = (remote.clone(), *from);
        crate::timings::spawn_blocking(move || names(&remote, &from))
            .await
            .map_err(|_| "the member list could not be read".to_owned())??
    };
    let Names {
        from: sender,
        role,
        here,
        ..
    } = &names;
    // Its name goes in ref names: one component git takes, always.
    if asked.launch.is_empty()
        || asked.launch.len() > 64
        || !asked
            .launch
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    {
        return Err("a launch is named by 1 to 64 letters, digits, dashes or underscores".into());
    }
    if asked.caller.trim().is_empty() || asked.tree.trim().is_empty() {
        return Err(format!(
            "the launch names no agent of {sender}'s: only an agent launches"
        ));
    }
    // What the sender says goes on a card and to the judge: bounded before either reads it.
    for id in [&asked.caller, &asked.tree] {
        if !agent_id(id) {
            return Err(format!(
                "{:?} is not an agent's id: 1 to 64 letters, digits, dashes or underscores",
                id.chars().take(64).collect::<String>()
            ));
        }
    }
    if asked.title.contains(|c: char| c.is_control()) {
        return Err("a title is one line, of no control character".to_owned());
    }
    let chars = asked.title.chars().count();
    if chars > LONGEST_TITLE {
        return Err(format!(
            "a title is at most {LONGEST_TITLE} characters, this one has {chars}"
        ));
    }
    if asked.branch.len() > LONGEST_BRANCH || !crate::forge::branch_name(&asked.branch) {
        return Err(format!(
            "{:?} is not a branch name: git's rules, at most {LONGEST_BRANCH} bytes",
            asked.branch.chars().take(64).collect::<String>()
        ));
    }
    if let Some(why) = crate::starts::unfit(&asked.starts, &asked.repositories) {
        return Err(why);
    }
    let kind = match asked.kind.as_str() {
        "child" => LaunchKind::Child,
        "led" => LaunchKind::Led,
        "handed" => LaunchKind::Handed,
        other => return Err(format!("there is no kind of launch {other}")),
    };
    // A child is at its parent's depth plus one, on whichever machine it runs: the limit holds
    // across machines. A caller that sends no depth is a root (`LaunchAsk::depth`).
    if kind == LaunchKind::Child && asked.depth >= DEPTH_LIMIT {
        return Err(format!(
            "agent {} of {sender} is at the depth limit ({DEPTH_LIMIT}): it cannot launch helpers",
            asked.caller
        ));
    }
    // Only a root starts a session, here as on its own machine.
    if kind != LaunchKind::Child && asked.depth > 0 {
        return Err(format!(
            "agent {} of {sender} is a helper: only a root starts a session",
            asked.caller
        ));
    }
    if asked.title.trim().is_empty() || asked.brief.trim().is_empty() {
        return Err("a launch needs a title and a brief".to_owned());
    }
    if let Some(crate::gate::Verdict::Deny(why)) =
        crate::gate::too_long("brief", &json!(asked.brief))
    {
        return Err(why);
    }
    let machine = hex(from.as_bytes());
    for launch in waited(daemon, Some(&machine)) {
        forget_unplaced(daemon, &launch).await;
    }
    let launches = daemon
        .read(|store| store.launches("in", Some(&machine), LaunchFilter::All))
        .map_err(|error| error.to_string())?;
    let waiting = launches
        .iter()
        .filter(|launch| launch.agent.is_none() && launch.state != "refused")
        .count();
    if waiting >= MOST_WAITING {
        return Err(too_many_waiting(sender));
    }
    let held = launches
        .iter()
        .filter(|launch| launch.state == "held")
        .count();
    if held >= MOST_HELD {
        return Err(too_many_held(sender));
    }
    // The project it runs in: one this machine has, recognised by its repositories, or one made
    // for it once every check passed.
    let found = crate::travelled::recognise(daemon, &asked, here).await?;
    let project = project_of(daemon, &found, &asked);
    let offered = {
        let daemon = daemon.clone();
        crate::timings::spawn_blocking(move || crate::link::offered(&daemon))
            .await
            .unwrap_or_default()
    };
    let accounts = crate::accounts::to_name(daemon);
    if crate::providers::get(&asked.provider).is_none() {
        let programs = crate::accounts::programs(&offered.agents, &accounts);
        let named = &asked.provider;
        return Err(crate::accounts::no_program(
            named,
            Some(here),
            &programs,
            &accounts,
        ));
    }
    if let Some(model) = &asked.model
        && let Some(why) = crate::named_models::refusal(daemon, &asked.provider, model)
    {
        return Err(why);
    }
    let unsigned = || {
        let signed_in = crate::accounts::signed_in_said(&asked.provider, &accounts);
        Err(format!(
            "{} is not signed in on {here}{signed_in}",
            asked.provider
        ))
    };
    // What is offered says the default account alone: one named is judged by itself.
    let offers = offered.agents.contains(&asked.provider);
    if !offers && asked.named_account.is_none() {
        return unsigned();
    }
    let runs = runs_on(daemon, &project, &asked)?;
    let on = runs.on.as_deref().unwrap_or_default();
    let signed_in = accounts.iter().any(|account| {
        account.provider == asked.provider && account.name == on && !account.signed_out
    });
    if !offers && !signed_in {
        return unsigned();
    }
    // Its card says it as the user here sees it.
    if asked.named_account.is_some() {
        asked.named_account = runs.on.clone();
    }
    if let Some(role) = &asked.role
        && crate::roles::role(role).is_none()
    {
        return Err(format!("there is no role {role}"));
    }
    // A child counts in the project's cap here: refused above it, never queued.
    let _slot = match kind {
        LaunchKind::Child => Some(
            Slot::take(daemon, &project.name, project.max_children)
                .map_err(|_| format!("{here} has no slot free for project {}", project.name))?,
        ),
        _ => None,
    };
    let mode = mode_taken(&asked.mode, *role);
    let carded = Carded::of(daemon, &found, &asked, kind, mode, (sender, &machine)).await?;
    let (needs, missing) = (&carded.needs, &carded.missing);
    let classed = &carded.classed;
    let said = |found: &Found| carded.says(found, &asked, kind, &names, &machine);
    let says = said(&found);
    let judgement = match mode {
        GateMode::Full => None,
        GateMode::Ask => None,
        GateMode::Auto if classed.base || !needs.is_empty() => None,
        GateMode::Auto => match crate::judge::chosen(daemon).await {
            Some(judge) => {
                let place = Place::main(&project, project.folder.clone());
                let args = json!({"kind": asked.kind, "machine": sender, "title": asked.title,
                    "brief": asked.brief});
                let mut reasons = says.clone();
                reasons.extend(carded.reasons(sender));
                Some(crate::judge::judge_launch(daemon, &judge, &place, &args, &reasons).await)
            }
            None => None,
        },
    };
    let accepted = needs.is_empty()
        && (mode == GateMode::Full
            || judgement
                .as_ref()
                .is_some_and(|judged| judged.verdict == "allow"));
    let reasons = carded.reasons(sender);
    let state = if accepted { "accepted" } else { "held" };
    // The project is recognised again first, two launches of a new one at once making it once;
    // it is made only once the launch is recorded. The words kept are said of it as it is now.
    let (found, _making) = crate::travelled::again(daemon, found, &asked, here).await?;
    let says = said(&found);
    let (name, made, folder) = match &found {
        Found::Here(project) => (project.name.clone(), false, None),
        Found::Made { name, folder } => (name.clone(), true, Some(folder)),
    };
    let record = Launch {
        way: "in".into(),
        machine,
        launch: asked.launch.clone(),
        caller: asked.caller.clone(),
        kind: asked.kind.clone(),
        project: name.clone(),
        state: state.into(),
        request: None,
        agent: None,
        workspace: None,
        workspace_id: None,
        asked: json!({
            "asked": asked,
            "from": sender,
            "mode": mode.as_str(),
            "says": says,
            "reasons": reasons,
            "base": classed.base,
            "classed": classed.text,
            "judgement": judgement,
            "made": made,
            "folder": folder,
            "needs": needs,
            "missing": missing,
            // The accounts of its tree here, kept so that it starts on what it was judged on.
            "runs": runs,
            // What its setup plays, as it was read; nobody reads what Full passes.
            "services": (!accepted || mode != GateMode::Full).then_some(&carded.setup),
        }),
        at: now_ms(),
    };
    // Counted again as it is recorded: launches asked at once never go past the caps.
    let refused = daemon
        .write(|store| {
            store
                .add_launch(&record, MOST_WAITING, MOST_HELD)
                .map(|refused| (refused, None))
        })
        .map_err(|error| error.to_string())?;
    match refused {
        None => {}
        Some(LaunchRefused::Known) => {
            return Err(format!("launch {} was asked already", record.launch));
        }
        Some(LaunchRefused::Waiting) => return Err(too_many_waiting(sender)),
        Some(LaunchRefused::Held) => return Err(too_many_held(sender)),
    }
    // Its project's settings are laid only once the launch is allowed: now, or at the user's
    // answer.
    let prepared = crate::travelled::made(daemon, &found, &asked, &record.machine).and_then(|()| {
        if !accepted {
            return Ok(());
        }
        let came = serde_json::to_value(&asked).unwrap_or_default();
        crate::travelled::take_settings(
            daemon,
            &name,
            &came,
            &record.machine,
            classed.text.as_deref(),
            &carded.led,
        )
    });
    if let Err(why) = prepared {
        let _ = daemon.write(|store| {
            store
                .forget_launch("in", &record.machine, &record.launch)
                .map(|()| ((), None))
        });
        crate::travelled::unmake(daemon, &record);
        return Err(why);
    }
    eprintln!(
        "flottille daemon: launch {} of agent {} of {sender} {state} ({})",
        record.launch,
        asked.caller,
        mode.as_str()
    );
    Ok(json!({"state": state}))
}

fn too_many_waiting(sender: &str) -> String {
    format!(
        "{sender} has {MOST_WAITING} launches waiting for their code already: send their code \
         first"
    )
}

fn too_many_held(sender: &str) -> String {
    format!(
        "{sender} has {MOST_HELD} launches waiting for the user already: the user answers them \
         first"
    )
}

/// What the user and the judge read of a launch: what it starts, for whom, where, and its first
/// message whole.
fn words(kind: LaunchKind, asked: &LaunchAsk, from: &str) -> Vec<String> {
    let (caller, branch, title) = (&asked.caller, &asked.branch, &asked.title);
    let place = format!("in a new workspace on {branch}");
    let place = match crate::starts::copies(&asked.starts) {
        true => format!("{place} with its uncommitted changes"),
        false => place,
    };
    let place = match asked.starts.as_slice() {
        [] => place,
        starts => format!("{place}, started from {}", crate::starts::said(starts)),
    };
    let account = asked.named_account.iter();
    let account = account.map(|named| crate::actions::account_says(named));
    let first = match kind {
        LaunchKind::Child => format!(
            "Start a helper of agent {caller} of {from} on this machine, {place}, a copy of its \
             place: \"{title}\""
        ),
        LaunchKind::Led => format!(
            "Start a child session of agent {caller} of {from} on this machine, {place}: \
             \"{title}\""
        ),
        LaunchKind::Handed => format!(
            "Start a session for the user, asked by agent {caller} of {from}, on this machine, \
             {place}: \"{title}\""
        ),
    };
    let mut says = vec![first];
    says.extend(account);
    says.push(format!("{}{}", approval::FIRST_MESSAGE, asked.brief));
    says
}

/// The launches sent here by the machine `machine` (any, when `None`) that waited for their code
/// too long, nothing of it having come meanwhile.
fn waited(daemon: &Daemon, machine: Option<&str>) -> Vec<Launch> {
    let old = now_ms().saturating_sub(WAITING_FOR_CODE.as_millis() as u64);
    let comes = |launch: &Launch| {
        daemon
            .read(|store| store.travels("in", Some(&launch.machine), &launch.launch))
            .is_ok_and(|travels| travels.iter().any(|travel| travel.at >= old))
    };
    daemon
        .read(|store| store.launches("in", machine, LaunchFilter::Unplaced(old)))
        .unwrap_or_default()
        .into_iter()
        .filter(|launch| !comes(launch))
        .collect()
}

/// Forgets the launches of every machine that waited for their code too long: each held a slot
/// here, and a machine that offers none is sent no launch that would find them.
pub(crate) fn sweep(daemon: &Arc<Daemon>) {
    let waited = waited(daemon, None);
    if waited.is_empty() {
        return;
    }
    let daemon = daemon.clone();
    tokio::spawn(async move {
        for launch in &waited {
            forget_unplaced(&daemon, launch).await;
        }
    });
}

/// Forgets the launches of `machine` it was told never came, once something of it was taken:
/// until then none of them could be ([`forget_unplaced`]), and each held a slot here.
pub(crate) async fn forget_never_come(daemon: &Arc<Daemon>, machine: &str) {
    let any = LaunchFilter::Unplaced(i64::MAX as u64);
    let unplaced = daemon
        .read(|store| store.launches("in", Some(machine), any))
        .unwrap_or_default();
    for launch in &unplaced {
        if crate::across::told_never(daemon, launch) {
            forget_unplaced(daemon, launch).await;
        }
    }
}

/// Forgets `launch`, sent here with its code and with no agent, with what came of it. Not while
/// something of its machine is being taken: its code, once taken, would be kept for a launch that
/// is no more. What takes it forgets it then (`forget_never_come`), or the sweep.
pub(crate) async fn forget_unplaced(daemon: &Arc<Daemon>, launch: &Launch) {
    let machine = &launch.machine;
    let remote = crate::link::remote_of(daemon).ok();
    let forgotten = daemon.write(|store| {
        // Asked in this write: code that comes after it finds the launch gone.
        if remote
            .as_ref()
            .is_some_and(|remote| remote.receiving.takes(machine))
        {
            return Ok((false, None));
        }
        store
            .forget_unplaced(machine, &launch.launch)
            .map(|forgotten| (forgotten, None))
    });
    // It has an agent since, was forgotten already, or its code comes.
    if !forgotten.unwrap_or(false) {
        return;
    }
    let travels = daemon
        .read(|store| store.travels("in", Some(machine), &launch.launch))
        .unwrap_or_default();
    for travel in travels {
        let folder = std::path::Path::new(&travel.folder);
        let reference = crate::git::bundle::incoming_ref(machine, &launch.launch);
        if let Err(error) = crate::git::bundle::remove_ref(folder, &reference).await {
            eprintln!(
                "flottille daemon: what came for launch {} in {} is kept: {error}",
                launch.launch,
                folder.display()
            );
        }
    }
    let _ = daemon.write(|store| {
        store
            .forget_travels("in", machine, &launch.launch)
            .map(|()| ((), None))
    });
    // Nothing of it is set up: what was made of its code goes with it, and the project made for
    // it.
    if let Some(workspace) = launch.workspace_id {
        remove_workspace(daemon, workspace, None);
    }
    crate::travelled::unmake(daemon, launch);
}

/// Removes the workspace `id` made of a launch's code that was refused or forgotten, once `agent`,
/// its agent, has ended: what it holds is a copy of the sender's work, never this machine's. Only
/// while each of its repositories is still one laid of code that came: any other is kept.
pub(crate) fn remove_workspace(daemon: &Arc<Daemon>, id: i64, agent: Option<String>) {
    let daemon = daemon.clone();
    tokio::spawn(async move {
        let deadline = tokio::time::Instant::now() + Duration::from_secs(60);
        while let Some(agent) = &agent
            && tokio::time::Instant::now() < deadline
            && !daemon
                .read(|store| store.agent(agent))
                .ok()
                .flatten()
                .is_none_or(|agent| {
                    agent.state.is_final() && !crate::agents::stopping(&daemon, &agent.id)
                })
        {
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        let Ok(workspace) = daemon.read(|store| store.workspace_by_id(id)) else {
            return;
        };
        let (project, name) = (workspace.project.clone(), workspace.name.clone());
        let removed = remove_unless_work_came(&daemon, &workspace, async || {});
        if let Err(why) = removed.await {
            eprintln!(
                "flottille daemon: the workspace {name} of project {project}, made of a launch \
                 that did not start, is kept: {why}"
            );
        }
    });
}

/// Removes `workspace`, made of code that came, unless something in it changes while it is read:
/// the function does not tell the code that came from other work, it refuses only what moves
/// between its two reads. What it holds is read first, then what the removal would lose, which it
/// checks again: a file written between the two reads, even one said lost the same, differs from
/// the first, and the workspace is kept. `between` runs after the first read.
async fn remove_unless_work_came(
    daemon: &Arc<Daemon>,
    workspace: &flottille_core::workspace::Workspace,
    between: impl AsyncFnOnce(),
) -> Result<(), String> {
    if workspace.repositories.iter().any(|r| r.laid.is_none()) {
        return Err("it is not made only of code that came".to_owned());
    }
    // Asked again, it would be forgotten without its disk: that is the user's to ask.
    if crate::workspaces::waits(daemon, workspace.id) {
        return Err("its removal waits for its disk".to_owned());
    }
    let digest = crate::workspaces::digest(daemon, workspace)
        .await
        .map_err(|failure| failure.message)?;
    between().await;
    let losses = crate::workspaces::losses(daemon, &workspace.project, &workspace.name)
        .await
        .map_err(|failure| failure.message)?;
    crate::workspaces::remove_with_project(daemon.clone(), workspace, Some((&losses, &digest)))
        .await
        .map_err(|failure| failure.message)
        .map(|_| ())
}

/// Refused when what `git` says of the code it sends is not the launch's: its project, one of its
/// repositories, its branch.
pub(crate) fn refuse_other_code(launch: &Launch, git: &flottille_link::Git) -> Result<(), String> {
    use flottille_link::Git;
    let asked: LaunchAsk = serde_json::from_value(launch.asked["asked"].clone())
        .map_err(|error| format!("the launch cannot be read: {error}"))?;
    let name = &launch.launch;
    let (project, repositories, branch): (&str, Vec<&String>, Option<&str>) = match git {
        Git::Has(has) => (&has.project, vec![&has.repository], None),
        Git::Offer(offer) => (&offer.project, vec![&offer.repository], None),
        Git::Place(place) => (
            &place.project,
            place.repositories.iter().collect(),
            Some(&place.branch),
        ),
        Git::Fetch(_) => return Ok(()),
    };
    // The sender names its project as it calls it: the project here may have another name.
    if project != asked.project {
        return Err(format!(
            "launch {name} is for project {}, not {project}: no code of another is taken for it",
            asked.project
        ));
    }
    let whole = matches!(git, Git::Place(_));
    let mut given: Vec<&String> = repositories.clone();
    given.sort();
    let mut taken: Vec<&String> = asked.repositories.iter().collect();
    taken.sort();
    if repositories
        .iter()
        .any(|path| !asked.repositories.contains(path))
        || (whole && given != taken)
    {
        return Err(format!(
            "launch {name} takes the repositories {}, no other",
            asked.repositories.join(", ")
        ));
    }
    if let Some(branch) = branch
        && branch != asked.branch
    {
        return Err(format!(
            "launch {name} is on {}, not {branch}",
            asked.branch
        ));
    }
    Ok(())
}

/// The launch `launch` the machine `machine` sent, while it waits for its code: its gate did not
/// refuse it, and nothing is made of it yet.
pub(crate) fn open(daemon: &Daemon, machine: &str, launch: &str) -> Option<Launch> {
    daemon
        .read(|store| store.launches("in", Some(machine), LaunchFilter::Named(launch)))
        .ok()?
        .into_iter()
        .find(|launch| {
            launch.agent.is_none() && matches!(launch.state.as_str(), "held" | "accepted")
        })
}

/// Whether the setup of `workspace` waits: made of code another machine sent, it runs its setup
/// only as the launch that very workspace was made for (by its id, never its name, which a later
/// one may take), once it is allowed (accepted by the gate or by the user). Held by default: a
/// launch held, refused or forgotten, or none, runs nothing.
pub(crate) fn holds(daemon: &Daemon, workspace: &flottille_core::workspace::Workspace) -> bool {
    if workspace.repositories.iter().all(|r| r.laid.is_none()) {
        return false;
    }
    !daemon
        .read(|store| store.launches("in", None, LaunchFilter::All))
        .unwrap_or_default()
        .iter()
        .any(|launch| {
            matches!(launch.state.as_str(), "accepted" | "started")
                && launch.project == workspace.project
                && launch.workspace_id == Some(workspace.id)
        })
}

/// The agent of `launch`, in the workspace `placed` names: started at once when the gate accepted
/// it, or made to wait, with the user's request, when it is held. What `placed` says, with the
/// agent's id and the request's number.
pub(crate) async fn placed(
    daemon: &Arc<Daemon>,
    launch: Launch,
    placed: Value,
) -> Result<Value, String> {
    let name = placed["workspace"].as_str().unwrap_or_default();
    let id = daemon
        .read(|store| store.workspace(&launch.project, name))
        .ok()
        .flatten()
        .map(|workspace| workspace.id);
    let started = with_agent(daemon, launch, placed, id).await;
    // A workspace whose launch has no agent would wait for nothing: it goes.
    if started.is_err()
        && let Some(id) = id
    {
        remove_workspace(daemon, id, None);
    }
    started
}

async fn with_agent(
    daemon: &Arc<Daemon>,
    mut launch: Launch,
    placed: Value,
    workspace_id: Option<i64>,
) -> Result<Value, String> {
    let asked: LaunchAsk = serde_json::from_value(launch.asked["asked"].clone())
        .map_err(|error| format!("the launch cannot be read: {error}"))?;
    let workspace = placed["workspace"].as_str().unwrap_or_default().to_owned();
    // Read first: all that follows is decided and written with no wait between.
    let project = projects::load_project(daemon, &launch.project).map_err(|f| f.message)?;
    let masks = Masks::read(&Place::main(&project, project.folder.clone())).await?;
    let led = looked_at(daemon, &launch).await?;
    let ready = agents::ready(daemon, &launch.project, Some(&workspace), true)
        .await
        .map_err(|failure| failure.message)?;
    if open(daemon, &launch.machine, &launch.launch).is_none() {
        return Err(format!("launch {} was forgotten meanwhile", launch.launch));
    }
    // Judged before its code came: an edit made meanwhile is refused, as one made while the judge
    // reads a call of this machine is. Full reads nothing; one held is compared at its answer.
    if launch.state == "accepted"
        && launch.asked["mode"] != GateMode::Full.as_str()
        && !setup_as_read(daemon, &launch, &led)?
    {
        return Err(
            "what its setup runs changed since the launch was judged: launch it again".to_owned(),
        );
    }
    let project = ready.project.clone();
    // One recorded by a build of before says none.
    let runs = match serde_json::from_value(launch.asked["runs"].clone()) {
        Ok(runs) => runs,
        Err(_) => runs_on(daemon, &project, &asked)?,
    };
    let child = launch.kind == "child";
    // A bot's child is one of its agents, here as on its machine (`docs/bots.md`, "Its agents").
    let bot_child = child && asked.bot.is_some();
    let role = asked
        .role
        .as_deref()
        .unwrap_or(if child { "worker" } else { "lead" });
    let role = match bot_child {
        true => &crate::roles::BOT_CHILD,
        false => crate::roles::role(role).ok_or_else(|| format!("there is no role {role}"))?,
    };
    let mode =
        GateMode::parse(launch.asked["mode"].as_str().unwrap_or_default()).unwrap_or_default();
    // A child records its parent, and a led or handed session the agent that started it, as one
    // started here does: the caller, stood in for here.
    let led = launch.kind == "led";
    let caller = crate::across::pilot_stand_in(daemon, &launch, &asked.project, mode)?;
    let stand_in = caller.clone();
    // Its stand-in acts as the bot it stands in for, as it does for the bot's calls.
    if bot_child {
        crate::bots::stood_in(daemon, &stand_in, asked.bot.as_ref());
    }
    let (parent, pilot) = match child {
        true => (Some((caller, asked.depth)), None),
        false => (None, Some(caller)),
    };
    let agent = agents::create(
        daemon,
        ready,
        New {
            id: None,
            workspace: Some(workspace.clone()),
            preparing: true,
            role,
            // A child here of an agent of there: at that agent's depth plus one.
            parent,
            title: Some(asked.title.trim().to_owned()),
            brief: asked.brief.clone(),
            provider: Some(asked.provider.clone()),
            model: asked.model.clone(),
            effort: asked.effort.clone(),
            gate_mode: Some(mode),
            launched_by: pilot,
            led,
            routine: None,
            launched: None,
            account: Some(runs.tree()),
        },
    )
    .map_err(|failure| failure.message)?;
    launch.agent = Some(agent.id.clone());
    // What the bot held here for its task since its last session was stopped is this one's.
    if let (false, Some(task)) = (child, asked.task) {
        crate::subscriptions::hand_to_session(daemon, &stand_in, task, &agent.id);
    }
    if launch.state == "held" {
        let says: Vec<String> =
            serde_json::from_value(launch.asked["says"].clone()).unwrap_or_default();
        let judgement: Option<Judgement> =
            serde_json::from_value(launch.asked["judgement"].clone()).unwrap_or_default();
        let shown = call_shown(daemon, &launch, &asked, &masks);
        let deed = crate::gate::deeds::tool("agent_launch", "", &shown).to_json();
        let request = Request {
            number: 0,
            agent: agent.id.clone(),
            call_key: Some(format!("launch-{}", launch.launch)),
            tool: "agent_launch".into(),
            arguments: shown.clone(),
            shown,
            reasons: request_reasons(
                launch.asked["from"].as_str().unwrap_or_default(),
                serde_json::from_value(launch.asked["reasons"].clone()).unwrap_or_default(),
            ),
            base: launch.asked["base"] == true,
            kind: Kind::Action,
            says,
            judgement,
            held_by: approval::USER.to_owned(),
            forwards: Vec::new(),
            state: RequestState::Pending,
            decision: None,
            created_at: 0,
            decided_at: None,
            place: Some(format!("workspace {workspace}")),
            digest: None,
            does: None,
            deed: Some(deed),
        };
        let (request, _) = daemon
            .write(|store| {
                let (request, event) = store.ask(&request)?;
                Ok(((request, ()), event))
            })
            .map_err(|error| error.to_string())?;
        launch.request = Some(request.number);
    } else {
        // Never one that lays a file: that one is held for the user.
        launch.state = "started".into();
    }
    // The workspace is recorded as it is in this very write: one removed since `placed` read it
    // is none, never an id a later workspace may take.
    let recorded = daemon
        .write(|store| {
            store
                .place_launch(&launch, workspace_id)
                .map(|recorded| (recorded, None))
        })
        .map_err(|error| error.to_string())?
        .ok_or_else(|| format!("launch {} was forgotten meanwhile", launch.launch))?;
    launch.workspace_id = recorded;
    if launch.state == "started" {
        go_on(daemon, &launch, &agent.id);
    }
    Ok(placed_as(&launch, Some(&project), placed))
}

/// `placed`, the workspace made for `launch`, with its agent, the user's request it waits for,
/// which project it runs in, whether it was made for it, and whose settings it keeps: what the
/// caller's row and answer say of it.
fn placed_as(
    launch: &Launch,
    project: Option<&flottille_core::project::Project>,
    mut placed: Value,
) -> Value {
    placed["session"] = json!(launch.agent);
    if let Some(number) = launch.request {
        placed["request"] = number.into();
    }
    placed["project"] = launch.project.clone().into();
    placed["made"] = (launch.asked["made"] == true).into();
    if let Some(kept) = project.and_then(|project| kept_of(project, launch)) {
        placed["kept"] = kept.into();
    }
    let runs = &launch.asked["runs"];
    if runs["on"].is_string() {
        placed["account"] = json!({"on": runs["on"], "missing": runs["missing"]});
    }
    placed
}

/// What the launch `id` of the machine of key `machine`, sent here with its code, was answered
/// once its agent was made, read again: `None` when none was.
pub(crate) fn placed_again(daemon: &Daemon, machine: &str, id: &str) -> Option<Value> {
    let launch = daemon
        .read(|store| store.launches("in", Some(machine), LaunchFilter::Named(id)))
        .ok()?
        .into_iter()
        .find(|launch| launch.agent.is_some() && crate::across::came_with_code(launch))?;
    let branch = daemon
        .read(|store| store.travels("in", Some(machine), id))
        .ok()?
        .into_iter()
        .find_map(|travel| travel.there);
    let project = projects::load_project(daemon, &launch.project).ok();
    let placed = json!({"workspace": launch.workspace, "branch": branch});
    Some(placed_as(&launch, project.as_ref(), placed))
}

/// The setup of the workspace of `launch`, allowed now, goes on, and its agent `agent` is sent its
/// first message once it is ready.
fn go_on(daemon: &Arc<Daemon>, launch: &Launch, agent: &str) {
    if let Some(id) = launch.workspace_id
        && let Ok(made) = daemon.read(|store| store.workspace_by_id(id))
        && made.state() == flottille_core::workspace::State::Preparing
    {
        crate::workspaces::go_on_preparing(daemon, made.id);
    }
    if let Ok(Some(agent)) = daemon.read(|store| store.agent(agent)) {
        tokio::spawn(crate::tree::brief_once_ready(daemon.clone(), agent));
    }
}

/// The call of the request of `launch`, as a client shows it, masked with `masks` as any call a
/// request keeps.
fn call_shown(daemon: &Daemon, launch: &Launch, asked: &LaunchAsk, masks: &Masks) -> Value {
    let mut shown = json!({"kind": asked.kind, "machine": launch.asked["from"],
        "title": asked.title, "brief": asked.brief});
    // What the user is asked to share from the caller's machine, by the entries' names: what a
    // device makes there from the caller's project (`vault.from_file`) and shares with this
    // machine before it allows the launch.
    if launch.asked["missing"]
        .as_array()
        .is_some_and(|missing| !missing.is_empty())
    {
        shown["needs"] = json!({"from": launch.asked["from"], "to": this_machine(daemon),
            "project": asked.project, "files": launch.asked["missing"]});
    }
    crate::mcp::whole_with(&shown, masks)
}

/// The reasons of the request of a launch of the machine `from`: that it is one, then its own.
fn request_reasons(from: &str, reasons: Vec<String>) -> Vec<String> {
    let first = format!("it starts an agent {from} asked for on this machine");
    std::iter::once(first).chain(reasons).collect()
}

/// What [`setup_as_read`] and the settings of `launch` need of the disk, read off the runtime's
/// thread before they are looked at with no wait: its project's folder answers, and where the
/// others' repositories are.
async fn looked_at(daemon: &Daemon, launch: &Launch) -> Result<held::Led, String> {
    let project = projects::load_project(daemon, &launch.project).map_err(|f| f.message)?;
    held::answers(&project.folder).await?;
    Ok(projects::led(daemon).await)
}

/// Whether the setup `launch` plays is still the one its card said: an edit of anything else, or of
/// a step it does not play, changes nothing. An error when it cannot be played at all.
/// `led` is where the projects' repositories are ([`looked_at`]).
fn setup_as_read(daemon: &Daemon, launch: &Launch, led: &held::Led) -> Result<bool, String> {
    let Some(read) = services_read(launch) else {
        return Ok(true);
    };
    let (project, asked) = project_and_ask(daemon, launch)?;
    let from = launch.asked["from"].as_str().unwrap_or_default();
    let found = Found::Here(Box::new(project.clone()));
    let classed = crate::travelled::classed(daemon, &found, &asked, (from, &launch.machine), led)?;
    let after = classed.after.unwrap_or(project);
    let steps = crate::actions::plays_new(&after, None).unwrap_or_default();
    let (_, now) = crate::actions::plays_held(daemon, &after, &steps);
    Ok(crate::services::same(&read, &now))
}

fn project_and_ask(daemon: &Daemon, launch: &Launch) -> Result<(Project, LaunchAsk), String> {
    let project = projects::load_project(daemon, &launch.project).map_err(|f| f.message)?;
    let asked =
        serde_json::from_value(launch.asked["asked"].clone()).map_err(|error| error.to_string())?;
    Ok((project, asked))
}

/// The user allowed `launch` on a setup its card did not say: nothing starts, and its `request`
/// waits for them again with its card of now, as a call of this machine does
/// (`approvals::ask_again`). Its caller is told nothing. An error when it cannot be asked.
async fn asked_again(
    daemon: &Arc<Daemon>,
    launch: &Launch,
    request: &Request,
) -> Result<(), String> {
    let (project, asked) = project_and_ask(daemon, launch)?;
    let from = crate::across::key_of(&launch.machine)
        .ok_or_else(|| "the machine that sent it is not known".to_owned())?;
    let remote = crate::link::remote_of(daemon).map_err(|failure| failure.message)?;
    let names = crate::timings::spawn_blocking(move || names(&remote, &from))
        .await
        .map_err(|_| "the member list could not be read".to_owned())??;
    let kind = match launch.kind.as_str() {
        "child" => LaunchKind::Child,
        "led" => LaunchKind::Led,
        _ => LaunchKind::Handed,
    };
    let mode =
        GateMode::parse(launch.asked["mode"].as_str().unwrap_or_default()).unwrap_or_default();
    let found = Found::Here(Box::new(project));
    let machine = launch.machine.as_str();
    let carded = Carded::of(daemon, &found, &asked, kind, mode, (&names.from, machine)).await?;
    let says = carded.says(&found, &asked, kind, &names, machine);
    let reasons = carded.reasons(&names.from);
    let fields = [
        ("says", json!(says)),
        ("reasons", json!(reasons)),
        ("base", json!(carded.classed.base)),
        ("classed", json!(carded.classed.text)),
        ("judgement", Value::Null),
        ("services", json!(carded.setup)),
        ("needs", json!(carded.needs)),
        ("missing", json!(carded.missing)),
    ];
    let mut now = launch.clone();
    for (field, value) in &fields {
        now.asked[*field] = value.clone();
    }
    let shown = call_shown(daemon, &now, &asked, &carded.masks);
    let mut reasons = request_reasons(&names.from, reasons);
    reasons.push(format!(
        "{}: what its setup runs changed since the user allowed it",
        flottille_protocol::words::ASKED_AGAIN
    ));
    let again = Request {
        arguments: shown.clone(),
        shown,
        says,
        reasons,
        base: carded.classed.base,
        judgement: None,
        ..request.clone()
    };
    let asked = daemon
        .write(|store| {
            store.reword_launch(&launch.machine, &launch.launch, &fields)?;
            let event = store.ask_again(&again)?;
            Ok((event.is_some(), event))
        })
        .map_err(|error| error.to_string())?;
    match asked {
        true => Ok(()),
        false => Err("its session there is gone".to_owned()),
    }
}

/// The launch held by the user's request `number`, when it is one.
pub(crate) fn held_by_request(daemon: &Daemon, number: u64) -> Option<Launch> {
    daemon
        .read(|store| store.launches("in", None, LaunchFilter::Request(number)))
        .ok()?
        .into_iter()
        .find(|launch| launch.state == "held")
}

/// The user answered the request of a launch held for them: allowed, its workspace's setup goes
/// on and its agent is sent its first message once it is ready; refused, its agent ends and its
/// workspace is removed. Allowed on a setup edited since its card, it is asked again.
pub(crate) async fn decided(
    daemon: Arc<Daemon>,
    mut launch: Launch,
    request: Request,
    allowed: bool,
) {
    let (daemon, request) = (&daemon, &request);
    let mut unfit = None;
    let mut led = held::Led::default();
    if allowed && launch.agent.is_some() {
        let read = match looked_at(daemon, &launch).await {
            Ok(looked) => {
                led = looked;
                setup_as_read(daemon, &launch, &led)
            }
            Err(why) => Err(why),
        };
        unfit = match read {
            Ok(true) => None,
            Ok(false) => match asked_again(daemon, &launch, request).await {
                Ok(()) => return,
                Err(why) => Some(why),
            },
            Err(why) => Some(why),
        };
    }
    let Some(agent) = launch.agent.clone() else {
        let why = allowed.then_some("its session there is gone");
        never_started(daemon, &launch, request, why);
        return;
    };
    let state = match allowed {
        true => "started",
        false => "refused",
    };
    // Settled first, and only while it is held: a launch whose agent ended meanwhile
    // (`cancelled`) lays nothing. Its workspace is read as it is now, never as `launch` was read.
    let settled = match daemon.write(|store| {
        store
            .settle_launch(&launch.machine, &launch.launch, state)
            .map(|settled| (settled, None))
    }) {
        Ok(Some(workspace_id)) => {
            launch.state = state.into();
            launch.workspace_id = workspace_id;
            true
        }
        Ok(None) => false,
        Err(why) => {
            eprintln!(
                "flottille daemon: launch {}: its answer cannot be kept: {why}",
                launch.launch
            );
            // Its caller would wait for the answer for ever.
            let here = this_machine(daemon);
            let asked = asked_of(Some(request.number), &here, &launch);
            crate::across::tell_decided(
                daemon,
                &launch,
                &format!(
                    "{asked} was answered by the user, but nothing was done: the answer could not \
                     be kept there."
                ),
                false,
            );
            false
        }
    };
    if !settled {
        return;
    }
    // The files it needs are made from the vault first, which is read off this thread.
    let needs = needs_of(&launch);
    if allowed && unfit.is_none() && !needs.is_empty() {
        let (daemon, request) = (daemon.clone(), request.clone());
        tokio::spawn(async move {
            let mut launch = launch;
            let from = launch.asked["from"].as_str().unwrap_or_default().to_owned();
            let laid = crate::travelled::lay(&daemon, &mut launch, &needs, &from).await;
            let laid = laid.map_err(NotStarted::Unlaid);
            finish(&daemon, launch, &request, agent, laid, (false, &led));
        });
        return;
    }
    let answer = match (allowed, unfit) {
        (true, None) => Ok(()),
        (true, Some(why)) => Err(NotStarted::Unfit(why)),
        (false, _) => Err(NotStarted::Refused),
    };
    finish(daemon, launch, request, agent, answer, (false, &led));
}

/// What the setup of `launch` plays, its lines and the services they start first, as it was read
/// when it was asked (`actions::plays_held`); none for one nobody read. A launch asked before it was
/// kept said nothing of it: it is asked again if it has a setup.
pub(crate) fn services_read(launch: &Launch) -> Option<Vec<String>> {
    match launch.asked.get("services") {
        Some(services) => serde_json::from_value(services.clone()).unwrap_or_default(),
        None => Some(Vec::new()),
    }
}

/// The files the setup of `launch` copies that its project here lacked when it was judged.
fn needs_of(launch: &Launch) -> Vec<crate::travelled::Need> {
    serde_json::from_value(launch.asked["needs"].clone()).unwrap_or_default()
}

/// Why a held launch the user answered does not start.
enum NotStarted {
    /// The user refused it.
    Refused,
    /// Allowed, the files it needs could not be laid from the vault.
    Unlaid(String),
    /// Allowed, it could not start for another reason.
    Unfit(String),
}

/// The end of the user's answer to the held `launch`, its agent `agent`: `Ok` when it is allowed
/// and what it needed is made. With `told`, its caller may have been told it was approved already.
fn finish(
    daemon: &Arc<Daemon>,
    mut launch: Launch,
    request: &Request,
    agent: String,
    answer: Result<(), NotStarted>,
    (told, led): (bool, &held::Led),
) {
    // Compared once more, with nothing waited for before its setup is taken: files may have been
    // laid since it was. Before its settings are, which a launch refused leaves nowhere.
    let answer = answer.and_then(|()| match setup_as_read(daemon, &launch, led) {
        Ok(true) => Ok(()),
        Ok(false) => Err(NotStarted::Unfit(
            "what its setup runs changed as it was allowed: launch it again".to_owned(),
        )),
        Err(why) => Err(NotStarted::Unfit(why)),
    });
    // Then its project's settings, which its setup follows, laid only on the project the user
    // allowed them for: a launch whose settings cannot be used here, or whose project changed
    // since, is refused, saying why.
    let answer = answer.and_then(|()| {
        crate::travelled::take_settings(
            daemon,
            &launch.project,
            &launch.asked["asked"],
            &launch.machine,
            launch.asked["classed"].as_str(),
            led,
        )
        .map_err(NotStarted::Unfit)
    });
    if let Err(NotStarted::Unlaid(why) | NotStarted::Unfit(why)) = &answer {
        eprintln!(
            "flottille daemon: launch {} is refused: {why}",
            launch.launch
        );
        launch.state = "refused".into();
        if let Err(error) = daemon.write(|store| {
            store
                .refuse_started_launch(&launch.machine, &launch.launch)
                .map(|()| ((), None))
        }) {
            eprintln!(
                "flottille daemon: launch {}: its refusal cannot be kept: {error}",
                launch.launch
            );
        }
    }
    let outcome = match answer {
        Ok(()) => "done",
        Err(_) => "refused",
    };
    if let Err(error) = daemon.write(|store| {
        if playing_unsettled() {
            return Err(flottille_core::Error::Refused("a test refused it".into()));
        }
        Ok(((), store.settle_unsent(request, outcome)?))
    }) {
        eprintln!(
            "flottille daemon: request #{}: its answer cannot be stored: {error}",
            request.number
        );
    }
    if let Err(why) = answer {
        let missing: Vec<crate::travelled::Need> =
            serde_json::from_value(launch.asked["missing"].clone()).unwrap_or_default();
        let reason = match &why {
            NotStarted::Unlaid(why) | NotStarted::Unfit(why) => {
                format!("its launch is refused: {why}")
            }
            NotStarted::Refused if missing.is_empty() => "the user refused its launch".to_owned(),
            NotStarted::Refused => {
                let paths: Vec<String> = missing.iter().map(|need| need.path.clone()).collect();
                format!(
                    "the user refused its launch, which needed {} here",
                    crate::travelled::listed(&paths)
                )
            }
        };
        // The agent that launched it is told, and what it lacked, as a held call's result comes:
        // it would wait for nothing.
        let here = this_machine(daemon);
        let asked = asked_of(Some(request.number), &here, &launch);
        let body = match &why {
            NotStarted::Unlaid(why) if !missing.is_empty() => {
                refused_for_missing(&asked, &here, &missing, Some(why))
            }
            NotStarted::Unlaid(why) | NotStarted::Unfit(why) => format!(
                "{asked} was approved by the user, but nothing was done: it could not start \
                 there: {why}."
            ),
            NotStarted::Refused if !missing.is_empty() => {
                refused_for_missing(&asked, &here, &missing, None)
            }
            NotStarted::Refused => {
                format!("{asked} was refused by the user. Nothing was done.")
            }
        };
        match told {
            true => crate::across::tell_stopped(daemon, &launch, &body),
            false => crate::across::tell_decided(daemon, &launch, &body, false),
        }
        crate::tree::stop_tree(daemon, &agent, &reason);
        // Its setup never runs: the workspace made of its code goes once its agent ended, and
        // the project made for it then.
        if let Some(workspace) = launch.workspace_id {
            remove_workspace(daemon, workspace, Some(agent));
        }
        crate::travelled::unmake(daemon, &launch);
        return;
    }
    // Its workspace was made while it was held, before these settings were laid: its setup is
    // the project's as it is now.
    if let Some(id) = launch.workspace_id
        && let Err(why) =
            crate::workspaces::resnapshot(daemon, id, services_read(&launch).as_deref())
    {
        eprintln!(
            "flottille daemon: launch {}: its setup is not taken again: {why}",
            launch.launch
        );
    }
    // Told before its setup goes on, so that a setup that fails at once is never heard of first.
    let here = this_machine(daemon);
    let asked = asked_of(Some(request.number), &here, &launch);
    let title = launch.asked["asked"]["title"].as_str().unwrap_or_default();
    let placed = placed_of(daemon, &launch, &agent);
    let starts = starts_of(&launch.asked["asked"]);
    let result = answer_to_caller(&launch.kind, title, &here, &launch.launch, &placed, &starts);
    crate::across::tell_decided(
        daemon,
        &launch,
        &format!(
            "{asked} was approved by the user, and Flottille has now done it. Its \
             result:\n\n{result}"
        ),
        true,
    );
    go_on(daemon, &launch, &agent);
}

/// Whether a test plays a store that refuses to keep the user's answer once: in a test build, when
/// the file `FLOTTILLE_TEST_UNSETTLED_FILE` names exists, which it removes.
fn playing_unsettled() -> bool {
    cfg!(debug_assertions)
        && std::env::var_os("FLOTTILLE_TEST_UNSETTLED_FILE")
            .is_some_and(|file| std::fs::remove_file(file).is_ok())
}

/// What the agent `agent` of the held `launch`, allowed now, was placed in: as `placed` says it
/// to the caller's answer.
fn placed_of(daemon: &Daemon, launch: &Launch, agent: &str) -> Value {
    let branch = launch
        .workspace_id
        .and_then(|id| daemon.read(|store| store.workspace_by_id(id)).ok())
        .map(|workspace| workspace.branch)
        .unwrap_or_default();
    let mut placed = json!({"session": agent, "workspace": launch.workspace, "branch": branch});
    if let Ok(project) = projects::load_project(daemon, &launch.project)
        && let Some(kept) = kept_of(&project, launch)
    {
        placed["project"] = launch.project.clone().into();
        placed["kept"] = kept.into();
    }
    placed
}

/// Whose settings the project of `launch` here keeps instead of the caller's, when it keeps its
/// own: `user` when the user registered it, `machine` when it was made for another machine.
fn kept_of(project: &flottille_core::project::Project, launch: &Launch) -> Option<&'static str> {
    let settings = !launch.asked["asked"]["settings"].is_null();
    if !settings || crate::travelled::takes(project, &launch.machine) {
        return None;
    }
    Some(match project.from_machine {
        None => "user",
        Some(_) => "machine",
    })
}

/// This machine's name among the user's, as the agents of the others know it.
fn this_machine(daemon: &Daemon) -> String {
    crate::link::remote_of(daemon)
        .ok()
        .and_then(|remote| remote.listed().ok().map(|(_, name)| name))
        .unwrap_or_else(|| "the other machine".to_owned())
}

/// The request `number` of the held `launch`, as its caller is told of the user's answer, as a
/// held call's answer names its request: `Request #4 on server (agent_launch)`. A launch with no
/// request is named by its title.
fn asked_of(number: Option<u64>, here: &str, launch: &Launch) -> String {
    match number {
        Some(number) => format!("Request #{number} on {here} (agent_launch)"),
        None => {
            let title = launch.asked["asked"]["title"].as_str().unwrap_or_default();
            format!("Your launch \"{title}\" on {here}")
        }
    }
}

/// The held `launch`, answered by `request`, never starts: it has no session here, or, with
/// `why`, it could not start. Refused, its workspace removed, and its caller told, which would
/// otherwise wait for ever.
fn never_started(daemon: &Arc<Daemon>, launch: &Launch, request: &Request, why: Option<&str>) {
    if let Err(error) = daemon.write(|store| {
        store.settle_launch(&launch.machine, &launch.launch, "refused")?;
        store
            .refuse_started_launch(&launch.machine, &launch.launch)
            .map(|()| ((), None))
    }) {
        eprintln!(
            "flottille daemon: launch {}: its refusal cannot be kept: {error}",
            launch.launch
        );
    }
    if let Some(workspace) = launch.workspace_id {
        remove_workspace(daemon, workspace, None);
    }
    if let Err(error) = daemon.write(|store| Ok(((), store.settle_unsent(request, "refused")?))) {
        eprintln!(
            "flottille daemon: request #{}: its answer cannot be stored: {error}",
            request.number
        );
    }
    let here = this_machine(daemon);
    let asked = asked_of(Some(request.number), &here, launch);
    let body = match why {
        Some(why) => format!(
            "{asked} was approved by the user, but nothing was done: it could not start there: \
             {why}."
        ),
        None => format!("{asked} was refused by the user. Nothing was done."),
    };
    crate::across::tell_decided(daemon, launch, &body, false);
    crate::travelled::unmake(daemon, launch);
}

/// At start: a request allowed whose answer was never stored, which held a launch of another
/// machine here: the daemon stopped while it set it up, before its caller was told. It never
/// starts, and its caller is told so.
pub(crate) fn interrupted_at_start(daemon: &Arc<Daemon>) {
    let unsettled = match daemon.read(|store| store.unsettled_requests()) {
        Ok(unsettled) => unsettled,
        Err(error) => {
            eprintln!("flottille daemon: reading the requests: {error}");
            return;
        }
    };
    for request in unsettled {
        interrupted(
            daemon,
            &request,
            "Flottille stopped there while it was setting it up",
        );
    }
}

/// The launch held by `request`, cut while it was set up, by a stop of the daemon
/// (`interrupted_at_start`) or a failure of the answer's own task, if it is one: `why`.
pub(crate) fn interrupted(daemon: &Arc<Daemon>, request: &Request, why: &str) {
    let Some(mut launch) = daemon
        .read(|store| store.launches("in", None, LaunchFilter::Request(request.number)))
        .ok()
        .and_then(|launches| {
            launches
                .into_iter()
                .find(|launch| matches!(launch.state.as_str(), "held" | "started"))
        })
    else {
        return;
    };
    let Some(agent) = launch.agent.clone() else {
        never_started(daemon, &launch, request, Some(why));
        return;
    };
    // Its setup is over and its session was briefed: it runs, and its caller was told. Only the
    // answer's settling was lost: it is stored again, and nothing is stopped.
    if launch.state == "started" && ran(daemon, &launch, &agent) {
        if let Err(error) = daemon.write(|store| Ok(((), store.settle_unsent(request, "done")?))) {
            eprintln!(
                "flottille daemon: request #{}: its answer cannot be stored: {error}",
                request.number
            );
        }
        return;
    }
    // Settled started, its caller may have heard it was approved: the answer then may not have been
    // kept (#1374).
    let told = launch.state == "started";
    // Stopped before its answer was settled: settled as allowed, which `finish` refuses.
    if launch.state == "held"
        && let Ok(Some(workspace_id)) = daemon.write(|store| {
            store
                .settle_launch(&launch.machine, &launch.launch, "started")
                .map(|settled| (settled, None))
        })
    {
        launch.state = "started".into();
        launch.workspace_id = workspace_id;
    }
    finish(
        daemon,
        launch,
        request,
        agent,
        Err(NotStarted::Unfit(why.to_owned())),
        (told, &held::Led::default()),
    );
}

/// Whether the `agent` of the allowed `launch` ran: its workspace is no longer being prepared and
/// its first message was delivered.
fn ran(daemon: &Daemon, launch: &Launch, agent: &str) -> bool {
    let prepared = launch
        .workspace_id
        .and_then(|id| daemon.read(|store| store.workspace_by_id(id)).ok())
        .is_some_and(|made| made.state() != flottille_core::workspace::State::Preparing);
    prepared
        && daemon
            .read(|store| store.agent(agent))
            .ok()
            .flatten()
            .is_some_and(|agent| crate::tree::briefed(daemon, &agent))
}

/// What the agent of the other machine that asked `asked` is told when it is refused for lacking
/// `missing` here: refused by the user, or, with `why`, allowed while they were still not shared.
fn refused_for_missing(
    asked: &str,
    here: &str,
    missing: &[crate::travelled::Need],
    why: Option<&str>,
) -> String {
    let lacking: Vec<String> = missing
        .iter()
        .map(|need| format!("{} (the vault entry {})", need.path, need.entry))
        .collect();
    let what = match why {
        None => "was refused by the user. Nothing was done".to_owned(),
        Some(_) => "was approved by the user, but nothing was done: it was allowed before what it \
             needs there was shared"
            .to_owned(),
    };
    format!(
        "{asked} {what}. Its setup copies what {here} lacks: {}, which the user shares from this \
         machine through the vault. Launch it again once they are shared.",
        crate::travelled::listed(&lacking)
    )
}

/// The agent `agent` ended, its requests cancelled: a launch it was held for the user's answer
/// is refused, as if the user had refused it, and its workspace goes, so that it counts against
/// no cap and keeps no place.
pub(crate) fn cancelled(daemon: &Arc<Daemon>, agent: &str) {
    let held = daemon
        .read(|store| store.launches("in", None, LaunchFilter::Agent(agent)))
        .unwrap_or_default()
        .into_iter()
        .find(|launch| launch.state == "held");
    let Some(launch) = held else {
        return;
    };
    let settled = daemon.write(|store| {
        store
            .settle_launch(&launch.machine, &launch.launch, "refused")
            .map(|settled| (settled, None))
    });
    if let Ok(Some(Some(workspace))) = settled {
        remove_workspace(daemon, workspace, Some(agent.to_owned()));
    }
    if matches!(settled, Ok(Some(_))) {
        // Its caller would wait for the user's answer for ever.
        let here = this_machine(daemon);
        let asked = asked_of(launch.request, &here, &launch);
        crate::across::tell_decided(
            daemon,
            &launch,
            &format!(
                "{asked} was refused: its session there ended before the user of {here} \
                 decided. Nothing was done."
            ),
            false,
        );
        crate::travelled::unmake(daemon, &launch);
    }
}

/// For an agent started here for an agent of another machine: that agent, its machine's name,
/// and the launch's kind (`child`, `led` or `handed`).
pub(crate) fn launched_from(daemon: &Daemon, agent: &str) -> Option<(String, String, String)> {
    let launch = daemon
        .read(|store| store.launches("in", None, LaunchFilter::Agent(agent)))
        .ok()?
        .into_iter()
        .next()?;
    let from = launch.asked["from"]
        .as_str()
        .unwrap_or("another machine")
        .to_owned();
    Some((launch.caller, from, launch.kind))
}

/// [`launched_from`] as `agent.list` and `agent.show` say it, `{machine, agent, kind}`: the window,
/// the CLI and the phone draw a child of it as that agent's, never as a session of the user's;
/// `null` for an agent started here.
pub(crate) fn launched_from_shown(daemon: &Daemon, agent: &str) -> Value {
    let launch = daemon
        .read(|store| store.launches("in", None, LaunchFilter::Agent(agent)))
        .ok()
        .and_then(|launches| launches.into_iter().next());
    launched_from_of(launch.as_ref())
}

/// [`launched_from_shown`] of the first launch that started the agent here, as a list reads it
/// for all its agents at once.
pub(crate) fn launched_from_of(launch: Option<&Launch>) -> Value {
    let Some(launch) = launch else {
        return Value::Null;
    };
    let machine = launch.asked["from"].as_str().unwrap_or("another machine");
    let mut shown = json!({"machine": machine, "agent": launch.caller, "kind": launch.kind});
    // The root of the caller's tree there: its session's row is where the launch belongs
    // (`docs/remote.md`, "Machines are one").
    if let Some(session) = launch.asked["asked"]["tree"]
        .as_str()
        .filter(|tree| !tree.is_empty())
    {
        shown["session"] = session.into();
    }
    shown
}

/// Whether `agent` is a session another agent started: here (`launched_by`), or on another
/// machine. Its own launches come to the user (`gate::LAUNCHED_LAUNCH`).
pub(crate) fn launched(daemon: &Daemon, agent: &Agent) -> bool {
    agent.launched_by.is_some() || launched_from(daemon, &agent.id).is_some()
}

/// The project the agent `caller` named when it launched the session `agent`, which the machine it
/// runs on may call otherwise (`travelled::recognise`): of a caller of this machine, what it
/// launched on another; of the stand-in of one of another, what it launched here. `None` for a
/// session it did not launch across machines.
pub(crate) fn named_from(daemon: &Daemon, caller: &str, agent: &str) -> Option<String> {
    let (way, caller, machine) = match caller.split_once('@') {
        Some((caller, machine)) => ("in", caller, Some(machine)),
        None => ("out", caller, None),
    };
    daemon
        .read(|store| store.launches(way, machine, LaunchFilter::Agent(agent)))
        .unwrap_or_default()
        .into_iter()
        .find(|launch| launch.caller == caller && launch.state != "refused")
        .map(|launch| match launch.asked["asked"]["project"].as_str() {
            Some(named) if way == "in" => named.to_owned(),
            _ => launch.project,
        })
}

/// Whether `agent` of the machine `machine` (its key in hex) is a session an agent of this
/// machine launched there.
fn started_there(daemon: &Daemon, machine: &str, agent: &str) -> bool {
    daemon
        .read(|store| store.launches("out", Some(machine), LaunchFilter::Agent(agent)))
        .unwrap_or_default()
        .iter()
        .any(|launch| launch.state != "refused")
}

/// Whether `agent` was started here for another machine's agent, and allowed: its first message
/// is due.
pub(crate) fn started_here(daemon: &Daemon, agent: &str) -> bool {
    daemon
        .read(|store| store.launches("in", None, LaunchFilter::Agent(agent)))
        .unwrap_or_default()
        .iter()
        .any(|launch| launch.state == "started")
}

#[cfg(test)]
mod tests {
    use super::*;
    use flottille_core::workspace::{Base, Workspace, Worktree};

    #[test]
    fn a_launch_that_names_one_account_alone_keeps_it() {
        let asked = |said: Value| -> LaunchAsk {
            let mut whole = json!({"launch": "l", "caller": "c", "tree": "c", "kind": "led",
                "project": "app", "title": "T", "brief": "B", "provider": "codex",
                "mode": "auto", "branch": "b", "repositories": ["."]});
            whole
                .as_object_mut()
                .unwrap()
                .extend(said.as_object().unwrap().clone());
            serde_json::from_value(whole).unwrap()
        };
        assert!(followed(&asked(json!({}))).is_empty());
        let codex = followed(&asked(json!({"accounts": {"codex": "Team"}})));
        assert_eq!(codex, BTreeMap::from([("codex".into(), "Team".into())]));
        let claude = followed(&asked(json!({"account": "Work"})));
        assert_eq!(claude, BTreeMap::from([("claude".into(), "Work".into())]));
    }

    #[test]
    fn a_runner_s_full_is_taken_and_no_other_role_s() {
        // A runner is the user: the mode of its tree is taken as it is, Full included.
        assert_eq!(mode_taken("full", Role::Runner), GateMode::Full);
        assert_eq!(mode_taken("auto", Role::Runner), GateMode::Auto);
        assert_eq!(mode_taken("ask", Role::Runner), GateMode::Ask);
        // A device of another role stays bounded by it.
        assert_eq!(mode_taken("full", Role::Controller), GateMode::Auto);
        assert_eq!(mode_taken("full", Role::Viewer), GateMode::Auto);
        assert_eq!(mode_taken("ask", Role::Controller), GateMode::Ask);
        // A word no machine sends is no mode of its own.
        assert_eq!(mode_taken("root", Role::Runner), GateMode::Auto);
    }

    #[test]
    fn a_refusal_before_waiting_is_never_answered_as_waiting() {
        // The user there answered between the caller's two writes: its answer came first.
        for (decided, said) in [
            ("refused", "was refused by the user there"),
            ("started", "was approved by the user there"),
            // Approved, then its session ended before this call returned.
            ("ended", "was approved by the user there"),
        ] {
            let placed = json!({"session": "0123456789ab", "workspace": "w", "branch": "b",
                "request": 4, "decided": decided});

            let answer = answer_to_caller("led", "Docs", "server", "first", &placed, &[]);

            assert!(!answer.contains("Waiting"), "{answer}");
            assert!(
                answer.starts_with(&format!("Request #4 on server (agent_launch) {said}")),
                "{answer}"
            );
            if decided == "refused" {
                assert!(answer.contains("the reason was handed to you"), "{answer}");
            }
        }
    }

    /// Runs `git` in `dir`, in a home and a configuration of its own.
    async fn git(dir: &std::path::Path, args: &[&str]) {
        let nowhere = std::ffi::OsStr::new("/dev/null");
        let name = std::ffi::OsStr::new("Test");
        let email = std::ffi::OsStr::new("test@example.org");
        let env = [
            ("GIT_CONFIG_GLOBAL", nowhere),
            ("GIT_CONFIG_NOSYSTEM", std::ffi::OsStr::new("1")),
            ("GIT_AUTHOR_NAME", name),
            ("GIT_COMMITTER_NAME", name),
            ("GIT_AUTHOR_EMAIL", email),
            ("GIT_COMMITTER_EMAIL", email),
        ];
        crate::git::output_with(dir, args, crate::git::Class::Work, &env)
            .await
            .unwrap();
    }

    /// A workspace made of code that came (a repository laid), in a throwaway repository, with
    /// `notes.txt` written in it and not committed: what the sender's work was.
    async fn made_of_code_that_came(dir: &std::path::Path) -> (Arc<Daemon>, Workspace) {
        let project = dir.join("app");
        let folder = dir.join("workspace");
        std::fs::create_dir_all(&project).unwrap();
        git(&project, &["init", "--quiet", "-b", "main"]).await;
        std::fs::write(project.join("a.txt"), "a\n").unwrap();
        git(&project, &["add", "a.txt"]).await;
        git(&project, &["commit", "--quiet", "-m", "first"]).await;
        let commit = crate::git::output(&project, &["rev-parse", "HEAD"], crate::git::Class::Read)
            .await
            .unwrap()
            .trim()
            .to_owned();
        let at = folder.to_string_lossy().into_owned();
        git(&project, &["worktree", "add", "--quiet", "-b", "fix", &at]).await;
        std::fs::write(folder.join("notes.txt"), "one\n").unwrap();
        let mut workspace = Workspace {
            id: 0,
            project: "app".into(),
            name: "workspace".into(),
            branch: "fix".into(),
            folder,
            project_folder: project,
            created_at: 1,
            variables: Default::default(),
            repositories: vec![Worktree {
                path: ".".into(),
                base: Base {
                    branch: "main".into(),
                    remote: "origin".into(),
                    reference: "refs/heads/main".into(),
                    commit,
                    fetched_now: false,
                    fetched_at: None,
                    note: None,
                    fetch: None,
                },
                resumed: false,
                resumed_branch: None,
                laid: Some("laid".into()),
                brought: None,
            }],
            steps: Vec::new(),
            teardown: Vec::new(),
            ticket: None,
            waits_for_disk: false,
        };
        let daemon = crate::daemon::tests::a_daemon(dir, false);
        workspace.id = daemon
            .write(|store| {
                let (id, event) =
                    store.create_workspace(&workspace, ("workspace.created", json!({})))?;
                Ok((id, event))
            })
            .unwrap();
        (daemon, workspace)
    }

    #[tokio::test]
    async fn a_workspace_of_code_that_came_goes_when_nothing_was_written_after_it() {
        let dir = tempfile::tempdir().unwrap();
        let (daemon, workspace) = made_of_code_that_came(dir.path()).await;

        let removed = remove_unless_work_came(&daemon, &workspace, async || {}).await;

        assert_eq!(removed, Ok(()));
        assert!(!workspace.folder.exists());
    }

    #[tokio::test]
    async fn work_written_after_a_held_agent_stops_is_not_lost_by_the_removal() {
        let dir = tempfile::tempdir().unwrap();
        let (daemon, workspace) = made_of_code_that_came(dir.path()).await;
        let notes = workspace.folder.join("notes.txt");

        // The file the sender's work holds is written again between the two reads of what the
        // workspace holds: the same sentence says it lost, only its content tells.
        let removed = remove_unless_work_came(&daemon, &workspace, async || {
            std::fs::write(&notes, "two\n").unwrap();
        })
        .await;

        assert!(removed.is_err(), "{removed:?}");
        assert_eq!(std::fs::read_to_string(&notes).unwrap(), "two\n");
    }
}
