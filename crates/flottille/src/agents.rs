//! The `agent.*` methods (`docs/protocol.md`) and the life of each agent (`docs/agents.md`).
//!
//! An agent is owned by one task of its own, which starts its process (its provider's ACP agent) when a
//! delivery comes, keeps it while it works, lets it go after the idle release time, notices when it dies
//! and replaces its session then. The methods only write the store and hand the task its orders:
//! none of them waits on the agent. Every prompt an agent gets is a delivery (`deliveries`).

use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::ffi::OsString;
use std::process::{ExitStatus, Stdio};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use flottille_core::agent::{
    Agent, AgentState, Choices, GateMode, TreeAccounts, TurnUsage, Used, new_id,
};
use flottille_core::approval::{self, Seen};
use flottille_core::pasted;
use flottille_core::paths::ensure_private_dir;
use flottille_core::project::Project;
use flottille_core::protocol::attached::{Marker, place};
use flottille_core::protocol::{
    AgentAnswer, AgentFile, AgentImage, AgentName, AgentRead, AgentRun, AgentSend, AgentTrees,
    FileUpload, ImageUpload, TextUpload,
};
use flottille_core::secrets::{self, Secrets};
use flottille_core::store::{AgentChange, Move, Next, Renewal, Store, now_ms};
use flottille_core::workspace::State;
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::process::{Child, Command};
use tokio::sync::{mpsc, oneshot};
use tokio::task::JoinHandle;

use crate::acp::{self, Exit};
use crate::attached;
use crate::daemon::Daemon;
use crate::deliveries;
use crate::mcp;
use crate::projects::{self, Failure};
use crate::providers::{self, Provider};
use crate::roles::{self, Role};
use crate::tree;
use crate::turn_failures;

type Answer = Result<Value, Failure>;

/// How many agents a page of every agent (`agent.list` with `cursor`) reads of the store.
const PAGE_ROWS: usize = 1_000;

/// A process idle this long is let go (`docs/reference/hemera.md` §1); the next prompt starts it
/// again. `FLOTTILLE_IDLE_RELEASE_MS` changes it, for tests and development.
const IDLE_RELEASE: Duration = Duration::from_secs(5 * 60);
/// How long a process asked to stop has before it is killed.
const STOP_GRACE: Duration = Duration::from_secs(2);
/// The events `agent.show` gives at once, as many as fit in one answer besides (`fits`): a
/// thousand events of long tool outputs are tens of megabytes, which the window waited for to open
/// a conversation (#1531), and a page read from another machine past one frame of the link never
/// came, so a long conversation showed nothing there (#2105).
const PAGE: usize = 1000;

/// `agent.unqueue`'s and `agent.send_now`'s parameters: a message that waits for the root.
/// `images` asks for its pictures back.
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct AgentUnqueue {
    agent: String,
    delivery: String,
    #[serde(default)]
    images: bool,
}

/// `agent.show`'s parameters: a page of the agent's events after `after`, or the last before
/// `before`.
#[derive(serde::Deserialize)]
struct AgentShow {
    agent: String,
    #[serde(default)]
    after: Option<u64>,
    #[serde(default)]
    before: Option<u64>,
}

/// `agent.quota_resume`'s parameters: whether the session is resumed at its quota's reset.
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct AgentQuotaResume {
    agent: String,
    resume: bool,
}

/// `agent.quota_try`'s parameters: the session that tries now; `agent.waiting`'s too.
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct AgentQuotaTry {
    agent: String,
}

/// A depth an agent may have, at most: a root is at 0, and a child, at 1, starts none
/// (`docs/design.md` §5.1).
pub const DEPTH_LIMIT: u32 = 1;
/// Replacements an agent may have in this time before it fails instead (`docs/design.md` §5.5).
const REPLACEMENTS_MAX: usize = 2;
const REPLACEMENT_WINDOW_MS: u64 = 30 * 60 * 1000;

/// What an agent's task is asked.
pub enum Order {
    /// Something was delivered: pump it when no turn runs.
    Ring,
    /// Answered whether a turn was running.
    Cancel(oneshot::Sender<bool>),
    /// The turn that runs is cancelled when it was given this delivery: never the one after it.
    Cut(String),
    /// The turn that runs is cancelled for this delivery, unless it was given it: a turn that
    /// started meanwhile with it goes on.
    CutFor(String),
    Stop,
    /// Its process is let go once no turn runs, to be started again on what changed: its task goes
    /// on, and loses no order.
    Release,
    /// Its session is let go and a new one replaces it, for this reason. The parent was told.
    Replace(String),
    /// Its conversation was summarised (`compaction`): a new session goes on from the summary.
    Compact(Box<crate::compaction::Compacted>),
}

/// The prompt taken for the agent, kept across its processes, and whether one is being played.
pub struct Turns {
    pub queued: VecDeque<deliveries::Prompt>,
    pub running: bool,
    /// Its folder, which did not answer when its process was to start: what is queued waits until
    /// it does, or until the agent is rung.
    pub waits_for: Option<std::path::PathBuf>,
}

/// An agent's task, and where its orders go.
type Task = (mpsc::UnboundedSender<Order>, JoinHandle<()>);

/// The tasks of the agents that have one, by agent id.
#[derive(Default)]
pub struct Live {
    tasks: crate::locks::Lock<HashMap<String, Task>>,
    /// The processes this daemon started that have not ended, with their start times and their
    /// agents: the only ones it kills when it stops, whatever the shared table holds.
    processes: crate::locks::Lock<HashMap<u32, (u64, String)>>,
    /// The agents whose tools the user reloads: their process goes between turns, and the next
    /// one says what changed (`mcp::mint`).
    reloads: crate::locks::Lock<HashSet<String>>,
    /// The titles that later messages gave the sessions started with a greeting (`titles::shown`).
    pub(crate) later_titles: crate::titles::Later,
}

/// The user's answers to an ask of the root (`agent.answer`): one message to the root that quotes
/// each question and gives its answer under it, which answers that ask alone; the answers are
/// kept with the ask (`agent.answered`, `asked`), for the card that shows them.
impl Live {
    /// Whether a process of an agent runs: a session of some project is at work.
    pub fn any_process(&self) -> bool {
        !self.processes.lock().unwrap().is_empty()
    }

    /// The agents whose process runs: those a stop of the daemon stops.
    pub fn with_process(&self) -> HashSet<String> {
        let processes = self.processes.lock().unwrap();
        processes.values().map(|(_, agent)| agent.clone()).collect()
    }
}

fn answer(daemon: &Arc<Daemon>, asked: AgentAnswer) -> Answer {
    let agent = find(daemon, &asked.agent)?;
    // A child's question waits for its launcher, which the user may answer in its place (#1537).
    let child_asks = agent.parent_here().is_some() && agent.waiting_on_answer;
    if !child_asks {
        refuse_child(daemon, &agent, "answers it")?;
    }
    refuse_final(&agent)?;
    // Whom the question was asked of: the user, or its launcher (its parent, on any machine, or
    // its pilot), whom the user may answer in place of (#1537).
    let to = match child_asks {
        true => "parent".to_owned(),
        false => daemon
            .read(|store| store.last_agent_events(&agent.id, "agent.asked", 50))?
            .into_iter()
            .find(|event| event.seq == asked.question)
            .and_then(|event| event.data["to"].as_str().map(str::to_owned))
            .unwrap_or_else(|| "user".to_owned()),
    };
    let open = tree::unanswered_to(daemon, &agent.id, &to)?;
    let waits = Failure::new(
        "refused",
        format!("question {} does not wait for an answer", asked.question),
    );
    let entry = open
        .iter()
        .find(|q| q["seq"] == asked.question)
        .ok_or(waits)?;
    let questions = flottille_core::question::of(entry);
    if let Some(why) = flottille_core::question::answers_refusal(&questions, &asked.answers) {
        return Err(Failure::new("refused", why));
    }
    // Asked before it changed account, the session it has now is told what it answers.
    let replaced = daemon.read(|store| store.last_agent_events(&agent.id, "agent.replaced", 1))?;
    let asked_before = replaced.iter().any(|event| event.seq > asked.question)
        && !crate::bots::is_bot(daemon, &agent.id);
    let message = match asked_before {
        true => flottille_core::question::quoted(&questions, &asked.answers),
        false => flottille_core::question::message(&questions, &asked.answers),
    };
    let after = daemon.read(Store::last_seq)?;
    let delivery = deliveries::deliver_answer(
        daemon,
        &agent.id,
        asked.question,
        &crate::commands::Message::plain(&message),
        // A bot's is the same as a message to it: taken at once (#2439).
        deliveries::user_urgency(daemon, &agent),
    )?;
    user_wrote(daemon, &agent.id);
    // Its pilot was woken with the question and may answer it too: it is told at its next wake.
    if to == "pilot" {
        crate::subscriptions::question_answered(daemon, &agent.id, asked.question, &message);
    }
    let env = std::env::vars_os().collect();
    let answers: Vec<_> = asked
        .answers
        .into_iter()
        .map(|a| flottille_core::question::Answer {
            text: secrets::mask(a.text.trim(), &env),
            ..a
        })
        .collect();
    daemon.write(|store| {
        let (_, event) = store.change_agent(
            &agent.id,
            AgentChange::default(),
            Some((
                "agent.answered",
                json!({"agent": agent.id, "asked": asked.question, "answers": answers}),
            )),
        )?;
        Ok(((), event))
    })?;
    let mut sent =
        json!({"agent": crate::accounts::to_json(&agent), "after": after, "delivery": delivery});
    say_what_it_waits_for(daemon, &agent.id, &mut sent);
    Ok(sent)
}

/// Says in `sent`, the answer to a message of the user's, that the bot reads it once it has tidied
/// its memory, when it does.
fn say_what_it_waits_for(daemon: &Daemon, agent: &str, sent: &mut Value) {
    if crate::compaction::bot::holds(daemon, agent) {
        sent["waits_for"] = "memory".into();
    }
}

/// The `agent.*` methods a bot's agent record answers: those of its conversation's page. The
/// others act on a session, which a bot is not (no stop, no resume, no rename): its own are
/// `bot.*`.
const A_BOTS: [&str; 16] = [
    "agent.show",
    "agent.page",
    // Its page reads its tree: the bot's record alone, parent of nothing.
    "agent.tree",
    "agent.image",
    "agent.file",
    "agent.forget_file",
    "agent.read",
    "agent.messages",
    "agent.status",
    "agent.cancel",
    "agent.unqueue",
    "agent.send_now",
    "agent.answer",
    // Its bar while it waits for its usage limit.
    "agent.quota_resume",
    "agent.quota_try",
    "agent.waiting",
];

/// Answers an `agent.*` request.
pub async fn call(daemon: Arc<Daemon>, method: &str, params: Value) -> Answer {
    if !A_BOTS.contains(&method)
        && let Some(id) = params["agent"].as_str()
        && crate::bots::is_bot(&daemon, id)
    {
        return Err(Failure::new(
            "not-found",
            format!("there is no agent {id}: it is a bot, driven with bot.*"),
        ));
    }
    serve(daemon, method, params).await
}

/// Tells the tree of `root` that the user changed its mode from `was`: into Full or out of it,
/// which changes what its commands are. Its agents on other machines follow, told there: the
/// sendings to those machines, for `across::reached`.
pub fn tell_mode(
    daemon: &Arc<Daemon>,
    root: &Agent,
    was: GateMode,
    mode: GateMode,
) -> Vec<tokio::task::JoinHandle<()>> {
    match (was, mode) {
        (GateMode::Full, GateMode::Full) => {}
        (_, GateMode::Full) => crate::project_map::tell_switched_to_full(daemon, root),
        (GateMode::Full, GateMode::Ask) => crate::project_map::tell_left_full(daemon, root, "Ask"),
        (GateMode::Full, GateMode::Auto) => {
            crate::project_map::tell_left_full(daemon, root, "Auto")
        }
        _ => {}
    }
    crate::across::mode_there(daemon, &root.id, was)
}

/// Puts the tree of `root` in `mode` and tells it: `root` as it is now, and the sendings to the
/// machines its agents run on.
pub(crate) fn put_in_mode(
    daemon: &Arc<Daemon>,
    root: &Agent,
    mode: GateMode,
) -> Result<(Agent, Vec<tokio::task::JoinHandle<()>>), Failure> {
    daemon.write(|store| {
        let (_, event) = store.change_agent(
            &root.id,
            flottille_core::store::AgentChange {
                gate_mode: Some(mode),
                ..Default::default()
            },
            Some((
                "agent.gate_mode_changed",
                json!({"agent": root.id, "mode": mode.as_str()}),
            )),
        )?;
        Ok(((), event))
    })?;
    let now = find(daemon, &root.id)?;
    let told = tell_mode(daemon, &now, root.gate_mode, mode);
    Ok((now, told))
}

/// Answers an `agent.*` request of a session, or of a bot's agent record when `bots` asks.
pub async fn serve(daemon: Arc<Daemon>, method: &str, params: Value) -> Answer {
    let daemon = &daemon;
    match method {
        // `agent.run` is the name it had before the pilot door; both stay.
        "agent.start" | "agent.run" => start(daemon, serde_json::from_value(params)?).await,
        "agent.upload" => crate::uploads::chunk(daemon, params).await,
        "agent.send" => {
            let mut asked: AgentSend = serde_json::from_value(params)?;
            if let Some(delivery) = &asked.delivery
                && !user_delivery(delivery)
            {
                return Err(Failure::new(
                    "invalid-params",
                    "`delivery` is `user-` and hexadecimal digits",
                ));
            }
            let agent = find(daemon, &asked.agent)?;
            // Its launcher talks to a child: the user answers what it asks (`agent.answer`) and
            // has no input (#1537).
            refuse_any_child(daemon, &agent, "writes to it")?;
            refuse_final(&agent)?;
            let upload = asked.upload.take();
            take_upload(
                daemon,
                (&mut asked.images, &mut asked.texts, &mut asked.files),
                upload,
            )
            .await?;
            if let Some(why) = flottille_core::quote::refusal(&asked.quotes) {
                return Err(Failure::refused(why));
            }
            // `/<word>` of an active extension is Flottille's to run, never the agent's to read.
            if asked.images.is_empty()
                && asked.texts.is_empty()
                && asked.files.is_empty()
                && asked.quotes.is_empty()
                && let Some(running) =
                    crate::extensions::typed(daemon, &agent, &asked.message).await
            {
                let after = daemon.read(Store::last_seq)?;
                let id = match asked.delivery {
                    Some(id) => id,
                    None => format!(
                        "command-{}",
                        flottille_core::agent::new_id()
                            .map_err(|error| Failure::new("unavailable", error.to_string()))?
                    ),
                };
                // Sent again under its id, it is taken once, as any message is.
                if !daemon.write(|store| {
                    let taken = store.take_command(&agent.id, &id, asked.message.trim())?;
                    Ok((taken, None))
                })? {
                    return Ok(
                        json!({"agent": crate::accounts::to_json(&agent), "after": after, "delivery": id}),
                    );
                }
                // Taken, it is run to its end, or again if the daemon stops before
                // (`extensions::resume_commands`).
                let done = crate::daemon::doing(&id, running).await;
                crate::across::held_while("FLOTTILLE_TEST_HELD_COMMAND_FILE").await;
                let kept = daemon.write(|store| {
                    match &done {
                        Ok(_) => store.end_command(&id)?,
                        Err(_) => store.give_command_back(&id)?,
                    }
                    Ok(((), None))
                });
                // What it did stands, or why it was refused.
                if let Err(error) = kept {
                    eprintln!(
                        "flottille daemon: the end of {} is not kept: {error}",
                        asked.message
                    );
                }
                let done = done?;
                return Ok(
                    json!({"agent": crate::accounts::to_json(&agent), "after": after, "delivery": null,
                    "command": done}),
                );
            }
            if asked.images.is_empty()
                && asked.texts.is_empty()
                && asked.files.is_empty()
                && asked.quotes.is_empty()
            {
                refuse_empty(&asked.message)?;
            }
            let after = daemon.read(Store::last_seq)?;
            // `/name` sends the project's command of that name. Its images are kept only once
            // it can be sent: a command whose file cannot be read leaves none behind.
            let mut message = crate::commands::message_for(
                daemon,
                &agent.project,
                agent.workspace.as_deref(),
                &asked.message,
            )
            .await?;
            // Decoding and scaling a big picture takes a good while for a 4K screenshot: it
            // runs where it holds no thread of the runtime. The pasted texts and the files are written
            // there too.
            let (images, written) = {
                let (daemon, agent) = (daemon.clone(), agent.clone());
                let (uploads, texts, files) = (asked.images, asked.texts, asked.files);
                crate::timings::spawn_blocking(move || {
                    let written = keep_files(&daemon, &agent.id, &texts, &files)?;
                    match keep_images(&daemon, &agent, &uploads) {
                        Ok(images) => Ok((images, written)),
                        Err(failure) => {
                            written.discard();
                            Err(failure)
                        }
                    }
                })
                .await
                .map_err(|e| Failure::new("unavailable", format!("images not kept: {e}")))??
            };
            crate::across::held_while("FLOTTILLE_TEST_HELD_SEND_FILE").await;
            // It may have ended while the command's file was read or the pictures scaled: nothing
            // waits from here to the message written.
            find(daemon, &agent.id)
                .and_then(|agent| refuse_final(&agent))
                .inspect_err(|_| {
                    deliveries::discard_images(&daemon.paths, &agent.id, &images);
                    written.discard();
                })?;
            say_where(&mut message, &written);
            quote(&mut message, asked.quotes);
            // A bot's conversation goes on while its questions wait: its messages answer none.
            message.seen = match asked.seen {
                _ if crate::bots::is_bot(daemon, &agent.id) => Seen::Asks(Vec::new()),
                Some(seen) => Seen::Asks(seen),
                None => Seen::Unknown,
            };
            // Before the delivery wakes the agent: the turn it starts takes the choice.
            if let Some(compact) = asked.compact {
                crate::compaction::choose(daemon, &agent.id, compact);
            }
            let delivery = deliveries::deliver_message(
                daemon,
                &agent.id,
                "user",
                asked.delivery.clone(),
                &message,
                deliveries::user_urgency(daemon, &agent),
                images.clone(),
            )
            .ok_or_else(|| {
                deliveries::discard_images(&daemon.paths, &agent.id, &images);
                written.discard();
                Failure::new("unavailable", "the message could not be stored")
            })?;
            // A routine's run the user writes to is theirs from now on (#1893).
            if agent.routine.is_some() {
                daemon.write_all(|store| {
                    Ok((
                        (),
                        store
                            .claim_routine_session(&agent.id)?
                            .into_iter()
                            .collect(),
                    ))
                })?;
            }
            user_wrote(daemon, &agent.id);
            let mut sent = json!({"agent": crate::accounts::to_json(&agent), "after": after, "delivery": delivery});
            say_what_it_waits_for(daemon, &agent.id, &mut sent);
            Ok(sent)
        }
        "agent.answer" => answer(daemon, serde_json::from_value(params)?),
        "agent.quota_resume" => {
            let asked: AgentQuotaResume = serde_json::from_value(params)?;
            let agent = find(daemon, &asked.agent)?;
            refuse_any_child(daemon, &agent, "chooses when it resumes")?;
            crate::quota::choose(daemon, &agent, asked.resume)
        }
        "agent.quota_try" => {
            let AgentQuotaTry { agent } = serde_json::from_value(params)?;
            let agent = find(daemon, &agent)?;
            refuse_any_child(daemon, &agent, "tries again")?;
            crate::quota::try_now(daemon, &agent)
        }
        "agent.account" => crate::places::call(daemon, params),
        "agent.waiting" => {
            let AgentQuotaTry { agent } = serde_json::from_value(params)?;
            crate::quota::listed(daemon, &find(daemon, &agent)?).await
        }
        "agent.unqueue" => {
            let asked: AgentUnqueue = serde_json::from_value(params)?;
            let agent = find(daemon, &asked.agent)?;
            refuse_any_child(daemon, &agent, "takes back a message")?;
            deliveries::withdraw(daemon, &agent.id, &asked.delivery, asked.images)
        }
        "agent.send_now" => {
            let asked: AgentUnqueue = serde_json::from_value(params)?;
            let agent = find(daemon, &asked.agent)?;
            refuse_any_child(daemon, &agent, "sends a message now")?;
            let sent = deliveries::send_now(daemon, &agent.id, &asked.delivery)?;
            wake_the_signed_out(daemon, &agent.id);
            Ok(sent)
        }
        "agent.image" => {
            let asked: AgentImage = serde_json::from_value(params)?;
            let agent = find(daemon, &asked.agent)?;
            let (mime, data) = deliveries::read_image(daemon, &agent.id, &asked.name)
                .ok_or_else(|| Failure::new("not-found", format!("no image {}", asked.name)))?;
            Ok(json!({"mime": mime, "data": data}))
        }
        "agent.file" => {
            let mut asked: AgentFile = serde_json::from_value(params)?;
            asked.agent = find(daemon, &asked.agent)?.id;
            crate::show::serve_file(daemon, asked).await
        }
        "agent.forget_file" => {
            let asked: AgentImage = serde_json::from_value(params)?;
            let agent = find(daemon, &asked.agent)?;
            refuse_any_child(daemon, &agent, "deletes a file of its messages")?;
            attached::forget_one(daemon, &agent.id, &asked.name)
        }
        "agent.stop" => {
            let asked: AgentName = serde_json::from_value(params)?;
            let agent = find(daemon, &asked.agent)?;
            // The user stops any agent a session launched, a child too, with what it launched
            // (#1537); its launcher hears of its end.
            refuse_final(&agent)?;
            tree::stop_tree(daemon, &agent.id, "stopped by the user");
            let agent = find(daemon, &agent.id)?;
            Ok(json!({"agent": crate::accounts::to_json(&agent)}))
        }
        "agent.reload_tools" => {
            let asked: AgentName = serde_json::from_value(params)?;
            let agent = find(daemon, &asked.agent)?;
            refuse_any_child(daemon, &agent, "reloads its tools")?;
            refuse_final(&agent)?;
            let asked = daemon
                .agents
                .reloads
                .lock()
                .unwrap()
                .insert(agent.id.clone());
            if asked {
                say_reload(daemon, &agent.id, true);
            }
            // Its session loop looks between turns: woken as by a delivery, it lets its process
            // go at once, or once the turn that runs ended.
            tell(daemon, &agent.id, Order::Ring);
            let after_turn = agent.state == AgentState::Working;
            Ok(json!({"agent": crate::accounts::to_json(&agent), "after_turn": after_turn}))
        }
        "agent.resume" => {
            let asked: AgentName = serde_json::from_value(params)?;
            let agent = find(daemon, &asked.agent)?;
            refuse_any_child(daemon, &agent, "resumes it")?;
            crate::projects::refuse_removing(daemon, &agent.project)?;
            if !agent.state.is_final() {
                return Err(Failure::refused(format!(
                    "agent {} has not ended: it is {}",
                    agent.id,
                    agent.state.as_str()
                )));
            }
            if let Some(why) = tree::resume_refusal(daemon, &agent) {
                return Err(Failure::refused(format!(
                    "agent {} cannot resume: {why}",
                    agent.id
                )));
            }
            // Its last process would revoke the new one's token as it goes.
            if stopping(daemon, &agent.id) {
                return Err(Failure::refused(format!(
                    "agent {} is still stopping, try again in a moment",
                    agent.id
                )));
            }
            let ended_at = agent.ended_at.unwrap_or(agent.updated_at);
            let waited = agent.waiting_on_answer;
            let failed = (agent.state == AgentState::Failed)
                .then(|| agent.state_reason.clone().unwrap_or_default());
            let agent = resume_write(daemon, &agent)?;
            if waited {
                crate::tree::answered(daemon, &agent.id, "resumed");
            }
            crate::extensions::heard(
                daemon,
                &[(
                    "agent.resumed",
                    json!({"agent": agent.id, "project": agent.project}),
                )],
            );
            tell_resumed(daemon, &agent, ended_at, failed.as_deref());
            Ok(json!({"agent": crate::accounts::to_json(&agent)}))
        }
        "agent.rename" => {
            let asked: flottille_core::protocol::AgentRename = serde_json::from_value(params)?;
            let agent = find(daemon, &asked.agent)?;
            refuse_any_child(daemon, &agent, "names it, with agent_launch")?;
            crate::titles::rename(daemon, &agent, &asked.title)
        }
        "agent.ending" => {
            let asked: AgentName = serde_json::from_value(params)?;
            let agent = find(daemon, &asked.agent)?;
            tree::ending(daemon, &agent.id).await
        }
        "agent.detach" => {
            let asked: AgentName = serde_json::from_value(params)?;
            let mut agent = tree::detach(daemon, &asked.agent)?;
            agent.gate_mode = crate::judge::mode(daemon, &agent.id);
            let mut shown = crate::accounts::to_json(&agent);
            shown["led_by"] = Value::Null;
            Ok(json!({"agent": shown}))
        }
        "agent.mode" => {
            #[derive(serde::Deserialize)]
            #[serde(deny_unknown_fields)]
            struct Mode {
                agent: String,
                mode: String,
            }
            let asked: Mode = serde_json::from_value(params)?;
            let mode = GateMode::parse(&asked.mode).ok_or_else(|| {
                Failure::new(
                    "invalid-params",
                    format!(
                        "there is no mode {}: the modes are ask, auto and full",
                        asked.mode
                    ),
                )
            })?;
            // A tree has one mode, its root's: a child of another machine's agent, and every
            // agent under it, has its root there, and no switch here sets its mode apart from it.
            let root = tree::root_of(daemon, &asked.agent);
            if let Some((caller, machine, kind)) = crate::launches::launched_from(daemon, &root)
                && kind == "child"
            {
                let whose = if root == asked.agent {
                    format!("a helper of agent {caller} of {machine}")
                } else {
                    format!("under agent {root}, a helper of agent {caller} of {machine}")
                };
                return Err(Failure::refused(format!(
                    "agent {} is {whose}: its mode is its session's, set on {machine}",
                    asked.agent
                )));
            }
            let agent = find(daemon, &root)?;
            // Only the user's door reaches this method: no tool of an agent changes a mode.
            let (agent, told) = put_in_mode(daemon, &agent, mode)?;
            crate::across::reached(daemon, &agent.id, told).await;
            Ok(json!({"agent": crate::accounts::to_json(&agent)}))
        }
        "agent.pin" => {
            #[derive(serde::Deserialize)]
            #[serde(deny_unknown_fields)]
            struct Pin {
                agent: String,
                pinned: bool,
            }
            let asked: Pin = serde_json::from_value(params)?;
            let agent = find(daemon, &asked.agent)?;
            // A child ends with its root: only a root is kept open.
            if agent.is_child() {
                return Err(Failure::refused("only a root session can be pinned"));
            }
            if agent.pinned != asked.pinned {
                // Only the user's door reaches this method: no tool of an agent pins a session.
                daemon.write(|store| {
                    let (_, event) = store.change_agent(
                        &agent.id,
                        flottille_core::store::AgentChange {
                            pinned: Some(asked.pinned),
                            ..Default::default()
                        },
                        Some((
                            "agent.pinned",
                            json!({"agent": agent.id, "pinned": asked.pinned}),
                        )),
                    )?;
                    Ok(((), event))
                })?;
            }
            let mut agent = find(daemon, &agent.id)?;
            agent.gate_mode = crate::judge::mode(daemon, &agent.id);
            Ok(json!({"agent": crate::accounts::to_json(&agent)}))
        }
        "agent.options" => {
            #[derive(serde::Deserialize)]
            #[serde(deny_unknown_fields)]
            struct Options {
                agent: String,
                #[serde(default)]
                model: Option<String>,
                #[serde(default)]
                effort: Option<String>,
            }
            let asked: Options = serde_json::from_value(params)?;
            let agent = find(daemon, &asked.agent)?;
            change_options(daemon, &agent, asked.model, asked.effort)
        }
        "agent.tree" => {
            let asked: AgentRead = serde_json::from_value(params)?;
            let agent = find(daemon, &asked.agent)?;
            let tree = json!({"agents": tree::tree(daemon, &agent)?});
            match asked.to_agent {
                true => tree::told_to_an_agent(daemon, tree).await,
                false => Ok(tree),
            }
        }
        "agent.trees" => {
            let asked: AgentTrees = match params {
                Value::Null => AgentTrees::default(),
                params => serde_json::from_value(params)?,
            };
            if asked.needs_user {
                return tree::needing_the_user(daemon, &asked);
            }
            let trees = tree::trees(daemon, &asked)?;
            match asked.to_agent {
                true => tree::told_to_an_agent(daemon, trees).await,
                false => Ok(trees),
            }
        }
        "agent.list" => {
            #[derive(serde::Deserialize, Default)]
            #[serde(deny_unknown_fields)]
            struct List {
                #[serde(default)]
                project: Option<String>,
                /// The agents of the trees that are not over only, and the `ended` roots that
                /// ended last: not every agent that ever ran (#1744).
                #[serde(default)]
                live: bool,
                #[serde(default)]
                ended: usize,
                /// The page after this place, by creation, oldest first; empty for the first.
                #[serde(default)]
                cursor: Option<String>,
            }
            let List {
                project,
                live,
                ended,
                cursor,
            } = match params {
                Value::Null => List::default(),
                params => serde_json::from_value(params)?,
            };
            let place = |agent: &Agent| crate::fits::made_at(agent.created_at, &agent.id);
            let after = match cursor.as_deref() {
                Some(cursor) => crate::fits::made(cursor)?,
                None => None,
            };
            // Where the store stopped, when it may hold others.
            let mut stopped = None;
            let mut agents = match live {
                // A page of a long history reads its own rows alone, about as many as fit.
                false if cursor.is_some() => {
                    let agents = daemon
                        .read(|store| store.agents_after(project.as_deref(), after, PAGE_ROWS))?;
                    stopped = agents
                        .last()
                        .filter(|_| agents.len() == PAGE_ROWS)
                        .map(place);
                    agents
                }
                false => daemon.read(Store::agents)?,
                true => daemon.read(|store| {
                    let mut agents = store.live_tree_agents()?;
                    agents.retain(|agent| !agent.id.contains('@'));
                    if ended > 0 {
                        // A session a live tree's agent led is listed with that tree already.
                        let listed: HashSet<String> =
                            agents.iter().map(|agent| agent.id.clone()).collect();
                        let ended = store.ended_roots(project.as_deref(), ended)?;
                        agents.extend(ended.into_iter().filter(|root| !listed.contains(&root.id)));
                    }
                    Ok(agents)
                })?,
            };
            agents.retain(|a| project.as_ref().is_none_or(|p| &a.project == p));
            // A bot's agents are no session: no row of the user's.
            crate::bots::without_bot_children(daemon, &mut agents);
            let elsewhere = crate::ghost::browsers_elsewhere(daemon);
            // What each row says, read for all of them at once.
            let known = tree::Known::of_summaries(daemon, &agents)?;
            let row = |agent: &Agent| tree::summary_known(daemon, agent, &elsewhere, &known);
            if cursor.is_some() {
                // By creation, which no end and no resume moves (`fits::page`).
                let (rows, next) = crate::fits::page(
                    agents.iter().collect(),
                    cursor.as_deref(),
                    |agent| place(agent),
                    |agent| {
                        let mut row = row(agent);
                        // What every open window reads again at each event: a client that asks
                        // for pages reads what is not there as `null`.
                        if live && let Some(row) = row.as_object_mut() {
                            row.retain(|_, value| !value.is_null());
                        }
                        row
                    },
                );
                return Ok(crate::fits::answer("agents", (rows, next.or(stopped))));
            }
            let mut listed: Vec<Value> = agents.iter().map(row).collect();
            // As many as fit in one answer (`fits`): of the live list (its live trees, then the
            // roots that ended last, the latest first) the first; of every agent (by creation,
            // oldest first) the newest.
            let keep = match live {
                true => crate::fits::Keep::First,
                false => crate::fits::Keep::Last,
            };
            let more = crate::fits::fit(&mut listed, 0, keep);
            Ok(json!({"agents": listed, "more": more}))
        }
        "agent.read" => {
            let asked: AgentRead = serde_json::from_value(params)?;
            let agent = find(daemon, &asked.agent)?;
            let after = asked.after.unwrap_or(0);
            let (name, page) = match asked.to_agent {
                true => tree::read_by_an_agent(daemon, &agent, after).await?,
                false => (
                    tree::named(&agent),
                    tree::conversation(daemon, &agent, after, &[])?,
                ),
            };
            Ok(json!({"agent": agent.id, "name": name, "lines": page.lines,
                "after": page.after, "more": page.more}))
        }
        "agent.messages" => {
            let daemon = daemon.clone();
            crate::timings::spawn_blocking(move || crate::messages::page(&daemon, params))
                .await
                .map_err(|error| Failure::new("unavailable", error.to_string()))?
        }
        "agent.page" => {
            let daemon = daemon.clone();
            crate::timings::spawn_blocking(move || crate::session_name::page(&daemon, params))
                .await
                .map_err(|error| Failure::new("unavailable", error.to_string()))?
        }
        "agent.status" => {
            let asked: AgentRead = serde_json::from_value(params)?;
            let agent = find(daemon, &asked.agent)?;
            let status = tree::status_of(daemon, &agent)?;
            match asked.to_agent {
                true => tree::told_to_an_agent(daemon, status).await,
                false => Ok(status),
            }
        }
        "agent.compact" => {
            let asked: AgentName = serde_json::from_value(params)?;
            let agent = find(daemon, &asked.agent)?;
            refuse_final(&agent)?;
            let after_turn = crate::compaction::ask(daemon, &agent)?;
            Ok(json!({"agent": crate::accounts::to_json(&agent), "after_turn": after_turn}))
        }
        "agent.cancel" => {
            let asked: AgentName = serde_json::from_value(params)?;
            let agent = find(daemon, &asked.agent)?;
            refuse_any_child(daemon, &agent, "cancels its turn")?;
            // The user's Stop: what its turn waits on stops with it (#1548).
            crate::runs::stop_with_turn(daemon, &agent.id);
            let (answer, answered) = oneshot::channel();
            let task = daemon
                .agents
                .tasks
                .lock()
                .unwrap()
                .get(&agent.id)
                .map(|(sender, _)| sender.clone());
            let sent = task.is_some_and(|task| task.send(Order::Cancel(answer)).is_ok());
            // Answered by the task at once: it never waits on the agent to do so.
            let cancelled = sent && answered.await.unwrap_or(false);
            Ok(json!({"agent": crate::accounts::to_json(&agent), "cancelled": cancelled}))
        }
        "agent.show" => {
            let asked: AgentShow = serde_json::from_value(params)?;
            let agent = find(daemon, &asked.agent)?;
            // A bot's compaction is never shown: a page of it alone is passed over for the next, as
            // one no event of which can be read.
            let (mut before, mut after) = (asked.before, asked.after.unwrap_or(0));
            let (mut events, mut more) = loop {
                let mut page = daemon.read(|store| match before {
                    Some(before) => store.agent_page_before(&agent.id, before, PAGE),
                    None => store.agent_page_after(&agent.id, after, PAGE),
                })?;
                match before {
                    Some(_) => before = page.end,
                    None => after = page.end.unwrap_or(after),
                }
                page.events
                    .retain(|event| !crate::compaction::is_quiet(event));
                if !page.events.is_empty() || !page.more {
                    break (page.events, page.more);
                }
            };
            let mut shown = crate::accounts::to_json(&agent);
            // The one the user chose, which it takes with its next turn.
            if let Some(next) = daemon.read(|store| store.next(&agent.id))?
                && next.provider.is_none()
            {
                shown["account"] = next.account.into();
            }
            shown["tools_outdated"] = daemon.mcp.outdated(&agent.id).into();
            shown["tools_reload"] = reloading(daemon, &agent.id).into();
            shown["led_by"] = json!(agent.launched_by.as_ref().filter(|_| agent.led));
            shown["bot"] = json!(crate::bot_sessions::bot_of(daemon, &agent));
            shown["launched_from"] = crate::launches::launched_from_shown(daemon, &agent.id);
            shown["quota"] = crate::quota::shown(daemon, &agent);
            shown["places"] = crate::places::Places::read(daemon).shown(daemon, &agent);
            if let Some(title) = crate::titles::shown(daemon, [&agent])?.remove(&agent.id) {
                shown["shown_title"] = title.into();
            }
            // An agent whose brief alone is past half an answer leaves room for its events.
            if shown.to_string().len() > crate::fits::PAGE_BYTES / 2 {
                crate::fits::cut(&mut shown, crate::fits::PAGE_BYTES / 2);
            }
            // The events that fit beside the agent: the newest of a page read backwards, the
            // oldest of one read forward.
            let keep = match asked.before {
                Some(_) => crate::fits::Keep::Last,
                None => crate::fits::Keep::First,
            };
            more |= crate::fits::fit(&mut events, shown.to_string().len(), keep);
            Ok(json!({"agent": shown, "events": events, "more": more}))
        }
        method => Err(Failure::new(
            "unknown-method",
            format!("unknown method `{method}`"),
        )),
    }
}

pub fn find(daemon: &Daemon, id: &str) -> Result<Agent, Failure> {
    let mut agent = daemon
        .read(|store| store.agent(id))?
        .ok_or_else(|| Failure::new("not-found", format!("there is no agent {id}")))?;
    // A child's mode is its root's: what it stored is not used.
    if agent.parent_here().is_some() {
        agent.gate_mode = crate::judge::mode(daemon, id);
    }
    Ok(agent)
}

/// A child belongs to its parent: only its parent writes to it, and it stops with its root.
fn refuse_child(daemon: &Daemon, agent: &Agent, does: &str) -> Result<(), Failure> {
    let Some(parent) = agent.parent_here() else {
        return Ok(());
    };
    let root = tree::root_of(daemon, &agent.id);
    // A root that is itself a child of another machine's agent is not the user's either: theirs
    // is that tree's root, on that machine.
    let theirs = match crate::launches::launched_from(daemon, &root) {
        Some((caller, machine, kind)) if kind == "child" => {
            format!("the root of agent {caller}'s tree, on {machine}")
        }
        _ => format!("its root, agent {root}"),
    };
    Err(Failure::refused(format!(
        "agent {} is a helper of agent {parent}: only its parent {does}; the user writes to \
         {theirs}",
        agent.id
    )))
}

/// A child an agent of another machine launched here belongs to that agent: only it writes to
/// it. The user still answers its questions and stops it, the ways out while that machine is off
/// (`docs/remote.md`, "Where a question goes when the parent is off").
fn refuse_remote_child(daemon: &Daemon, agent: &Agent, does: &str) -> Result<(), Failure> {
    match crate::launches::launched_from(daemon, &agent.id) {
        Some((caller, machine, kind)) if kind == "child" => Err(Failure::refused(format!(
            "agent {} is a helper of agent {caller} of {machine}: only its parent {does}",
            agent.id
        ))),
        _ => Ok(()),
    }
}

/// [`refuse_child`] for a child wherever its parent is: here, or on another machine.
pub(crate) fn refuse_any_child(daemon: &Daemon, agent: &Agent, does: &str) -> Result<(), Failure> {
    refuse_child(daemon, agent, does)?;
    refuse_remote_child(daemon, agent, does)
}

pub(crate) fn refuse_final(agent: &Agent) -> Result<(), Failure> {
    if agent.state.is_final() {
        return Err(Failure::refused(format!(
            "agent {} is {}{}: it takes no more messages",
            agent.id,
            agent.state.as_str(),
            agent
                .state_reason
                .as_deref()
                .map(|r| format!(" ({r})"))
                .unwrap_or_default()
        )));
    }
    Ok(())
}

use deliveries::{MAX_IMAGE_BYTES, MAX_IMAGES};

/// The images of a message, checked and written to the agent's folder of images in the data
/// folder (never the project's): the names of the files.
fn keep_images(
    daemon: &Daemon,
    agent: &Agent,
    images: &[ImageUpload],
) -> Result<Vec<String>, Failure> {
    if images.is_empty() {
        return Ok(Vec::new());
    }
    if agent.images == Some(false) {
        return Err(Failure::refused(format!(
            "the agent of {} takes no images",
            agent.id
        )));
    }
    store_images(daemon, &agent.id, check_images(images)?)
}

/// The images of a message, judged and scaled: with the extension of their file.
type Checked = Vec<(&'static str, Vec<u8>)>;

fn check_images(images: &[ImageUpload]) -> Result<Checked, Failure> {
    use base64::Engine as _;
    if images.len() > MAX_IMAGES {
        return Err(Failure::refused(format!(
            "a message carries {MAX_IMAGES} images at most"
        )));
    }
    let mut checked = Vec::new();
    for image in images {
        let (_, extension) = deliveries::IMAGE_TYPES
            .iter()
            .find(|(mime, _)| *mime == image.mime)
            .ok_or_else(|| {
                Failure::refused(format!(
                    "an image of type {} is not taken: png, jpeg, gif and webp are",
                    image.mime
                ))
            })?;
        // Judged before it is decoded: a huge request is not turned into bytes to be refused.
        if image.data.len() > MAX_IMAGE_BYTES * 4 / 3 + 4 {
            return Err(Failure::refused(format!(
                "an image is empty or over {} MiB",
                MAX_IMAGE_BYTES / 1024 / 1024
            )));
        }
        let bytes = base64::engine::general_purpose::STANDARD
            .decode(&image.data)
            .map_err(|_| Failure::refused("an image is not valid base64"))?;
        if bytes.is_empty() || bytes.len() > MAX_IMAGE_BYTES {
            return Err(Failure::refused(format!(
                "an image is empty or over {} MiB",
                MAX_IMAGE_BYTES / 1024 / 1024
            )));
        }
        // Scaled before it is stored, so that more of them fit under the byte caps of a prompt.
        let bytes = flottille_core::images::scaled_down(&image.mime, bytes);
        checked.push((*extension, bytes));
    }
    Ok(checked)
}

/// Writes images judged by [`check_images`] to the agent's folder: the names of the files.
fn store_images(daemon: &Daemon, agent: &str, checked: Checked) -> Result<Vec<String>, Failure> {
    if checked.is_empty() {
        return Ok(Vec::new());
    }
    let folder = daemon.paths.images(agent);
    ensure_private_dir(&folder).map_err(|e| Failure::new("unavailable", e.to_string()))?;
    // Without a stamp two messages could share their names: none is better than a collision.
    let stamp = new_id().map_err(|e| Failure::new("unavailable", format!("no stamp: {e}")))?;
    let mut names = Vec::new();
    for (at, (extension, bytes)) in checked.into_iter().enumerate() {
        let name = format!("{stamp}-{at}.{extension}");
        if let Err(error) = std::fs::write(folder.join(&name), bytes) {
            deliveries::discard_images(&daemon.paths, agent, &names);
            return Err(Failure::new(
                "unavailable",
                format!("an image cannot be stored: {error}"),
            ));
        }
        names.push(name);
    }
    Ok(names)
}

/// The large pasted texts of a message, checked, masked as every delivered text is, and written
/// to the agent's folder of images (the pictures' folder, which goes with them): each as
/// `<stamp>-text-<n>.txt`, the files the message says where to read.
fn keep_texts(
    daemon: &Daemon,
    agent: &str,
    texts: &[TextUpload],
) -> Result<Vec<pasted::Written>, Failure> {
    if texts.is_empty() {
        return Ok(Vec::new());
    }
    if texts.len() > pasted::MAX_TEXTS {
        return Err(Failure::refused(format!(
            "a message carries {} pasted texts at most",
            pasted::MAX_TEXTS
        )));
    }
    if texts
        .iter()
        .any(|t| t.text.is_empty() || t.text.len() > pasted::MAX_TEXT_BYTES)
    {
        return Err(Failure::refused(format!(
            "a pasted text is empty or over {} MiB",
            pasted::MAX_TEXT_BYTES / 1024 / 1024
        )));
    }
    let folder = daemon.paths.images(agent);
    ensure_private_dir(&folder).map_err(|e| Failure::new("unavailable", e.to_string()))?;
    let stamp = new_id().map_err(|e| Failure::new("unavailable", format!("no stamp: {e}")))?;
    let env = std::env::vars_os().collect();
    let mut written: Vec<pasted::Written> = Vec::new();
    for (at, upload) in texts.iter().enumerate() {
        let path = folder.join(format!("{stamp}-text-{}.txt", at + 1));
        // The same masking a delivered text has: the agent never reads a secret from the file.
        let text = secrets::mask(&upload.text, &env);
        if let Err(error) = std::fs::write(&path, &text) {
            discard_texts(&written);
            return Err(Failure::new(
                "unavailable",
                format!("a pasted text cannot be stored: {error}"),
            ));
        }
        written.push(pasted::Written {
            // The daemon's name, never the client's: the marker the agent reads is Flottille's.
            name: pasted::NAME.into(),
            bytes: text.len(),
            path: path.to_string_lossy().into_owned(),
        });
    }
    Ok(written)
}

/// The files of pasted texts go, because the message that named them was not stored.
fn discard_texts(written: &[pasted::Written]) {
    for file in written {
        let _ = std::fs::remove_file(&file.path);
    }
}

/// What a message carries as files its agent reads: its pasted texts and the files attached.
struct Written {
    texts: Vec<pasted::Written>,
    files: Vec<attached::Written>,
}

impl Written {
    /// They go, because the message that named them was not stored.
    fn discard(&self) {
        discard_texts(&self.texts);
        attached::discard(&self.files);
    }

    fn place(&self, text: &str) -> String {
        place(&pasted::place(text, &self.texts), &self.files)
    }
}

/// The pasted texts and the files of a message, checked and written to the agent's folder.
fn keep_files(
    daemon: &Daemon,
    agent: &str,
    texts: &[TextUpload],
    files: &[FileUpload],
) -> Result<Written, Failure> {
    let texts = keep_texts(daemon, agent, texts)?;
    match attached::keep(&daemon.paths, agent, files) {
        Ok(files) => Ok(Written { texts, files }),
        Err(failure) => {
            discard_texts(&texts);
            Err(failure)
        }
    }
}

/// Says in the message, where each marker is, where the file it stands for is.
fn say_where(message: &mut crate::commands::Message, written: &Written) {
    if written.texts.is_empty() && written.files.is_empty() {
        return;
    }
    message.text = written.place(&message.text);
    message.typed = message.typed.take().map(|typed| written.place(&typed));
}

/// The passages the message quotes go before its text, each followed by its answer: the agent
/// reads them so, and the user's own text is kept as what they typed (`docs/protocol.md`,
/// `agent.send`).
fn quote(message: &mut crate::commands::Message, quotes: Vec<flottille_core::quote::Quote>) {
    if quotes.is_empty() {
        return;
    }
    let typed = message.typed.take().unwrap_or_else(|| message.text.clone());
    message.text = flottille_core::quote::prompt(&quotes, &message.text);
    message.typed = Some(typed);
    message.quotes = quotes;
}

fn refuse_empty(message: &str) -> Result<(), Failure> {
    if message.trim().is_empty() {
        return Err(Failure::refused("the message is empty"));
    }
    Ok(())
}

/// The pictures, texts and files of the upload a message names, as if it carried them inline
/// (`uploads`): with an upload, the message carries none of its own.
async fn take_upload(
    daemon: &Arc<Daemon>,
    (images, texts, files): (
        &mut Vec<ImageUpload>,
        &mut Vec<TextUpload>,
        &mut Vec<FileUpload>,
    ),
    upload: Option<String>,
) -> Result<(), Failure> {
    let Some(upload) = upload else {
        return Ok(());
    };
    if !images.is_empty() || !texts.is_empty() || !files.is_empty() {
        return Err(Failure::refused(
            "a message carries its pictures, texts and files inline or in an upload, not both",
        ));
    }
    (*images, *texts, *files) = crate::uploads::take(daemon, &upload).await?;
    Ok(())
}

async fn start(daemon: &Arc<Daemon>, mut asked: AgentRun) -> Answer {
    let project = projects::load_project(daemon, &asked.project)?;
    let upload = asked.upload.take();
    take_upload(
        daemon,
        (&mut asked.images, &mut asked.texts, &mut asked.files),
        upload,
    )
    .await?;
    // Pictures alone are a first message, as they are a later one.
    if asked.images.is_empty() && asked.texts.is_empty() && asked.files.is_empty() {
        refuse_empty(&asked.message)?;
    }
    // An agent's own permission modes decide which of its calls run unasked: in bare mode every
    // call goes through Flottille's gate, which no mode may loosen.
    if let Some(mode) = &asked.mode {
        return Err(Failure::refused(format!(
            "an agent takes no mode ({mode} was asked): Flottille's gate decides every tool call, \
             and a permission mode of the agent's could only loosen it"
        )));
    }
    // The user's door alone reaches this method, so it is the user who names the session's mode,
    // or who chose the one a new session starts in (`new_session_mode` of `providers.toml`).
    let gate_mode = match asked.gate_mode.as_deref() {
        Some(text) => GateMode::parse(text).ok_or_else(|| {
            Failure::new(
                "invalid-params",
                format!("there is no mode {text}: the modes are ask, auto and full"),
            )
        })?,
        None => providers::new_session_mode(daemon)?,
    };
    let role = roles::role(asked.role.as_deref().unwrap_or(roles::LEAD)).ok_or_else(|| {
        Failure::refused(format!(
            "there is no role {}: the roles are {}",
            asked.role.as_deref().unwrap_or_default(),
            roles::ROLES.map(|role| role.name).join(", ")
        ))
    })?;
    // A provider whose last agent said it takes no images is not given any: said now, as a later
    // message to such an agent is. Not yet known, they go, and the agent says what it did with them.
    if !asked.images.is_empty() {
        let (provider, _) = providers::choose(
            daemon,
            &project,
            providers::Asked {
                provider: asked.provider.clone(),
                model: asked.model.clone(),
                effort: asked.effort.clone(),
            },
        )?;
        if providers::takes_images(daemon, provider.name) == Some(false) {
            return Err(Failure::refused(format!(
                "the agent of {} takes no images",
                provider.name
            )));
        }
    }
    // Named, it is refused as an agent's launch refuses it; left out, it is the active one.
    let named = asked.account.as_deref().map(str::trim);
    let account = match named.filter(|named| !named.is_empty()) {
        Some(named) => {
            let on = providers::Asked {
                provider: asked.provider.clone(),
                model: asked.model.clone(),
                effort: asked.effort.clone(),
            };
            let runs =
                crate::accounts::for_launch(daemon, &project, on, &Default::default(), Some(named))
                    .map_err(Failure::refused)?;
            Some(runs.tree())
        }
        None => None,
    };
    // The pictures are judged, and written to the folder of the agent-to-be, before the agent
    // exists: a refusal or a failure leaves nothing, not a session to start again. Off the
    // runtime's threads, like a later message's.
    let id = new_id().map_err(|e| Failure::new("unavailable", e.to_string()))?;
    let images = {
        let (daemon, id) = (daemon.clone(), id.clone());
        let (uploads, texts, files) = (asked.images, asked.texts, asked.files);
        crate::timings::spawn_blocking(move || {
            let stored = keep_files(&daemon, &id, &texts, &files).and_then(|written| {
                store_images(&daemon, &id, check_images(&uploads)?).map(|images| (images, written))
            });
            if stored.is_err() {
                deliveries::forget_images(&daemon.paths, &id);
            }
            stored
        })
        .await
        .map_err(|e| Failure::new("unavailable", format!("images not kept: {e}")))??
    };
    let (images, written) = images;
    let after = daemon.read(Store::last_seq)?;
    // `/name` starts the session with the project's command of that name.
    let mut message = crate::commands::message_for(
        daemon,
        &project.name,
        asked.workspace.as_deref(),
        &asked.message,
    )
    .await
    .inspect_err(|_| deliveries::forget_images(&daemon.paths, &id))?;
    say_where(&mut message, &written);
    let ready = ready(daemon, &project.name, asked.workspace.as_deref(), false)
        .await
        .inspect_err(|_| deliveries::forget_images(&daemon.paths, &id))?;
    let agent = create(
        daemon,
        ready,
        New {
            id: Some(id.clone()),
            workspace: asked.workspace,
            preparing: false,
            role,
            parent: None,
            title: None,
            brief: message.text.clone(),
            provider: asked.provider,
            model: asked.model,
            effort: asked.effort,
            gate_mode: Some(gate_mode),
            launched_by: None,
            led: false,
            launched: None,
            routine: None,
            account,
        },
    )
    .inspect_err(|_| deliveries::forget_images(&daemon.paths, &id))?;
    // The digest of its project's memory goes just before it, in the same prompt.
    crate::memory::digest::give(daemon, &agent).await;
    // The root's brief is its first message: a replacement supersedes it by its id, as any
    // brief, and delivers the brief again, with its pictures.
    if deliveries::deliver_message(
        daemon,
        &agent.id,
        "user",
        Some(format!("brief-{}-0", agent.id)),
        &message,
        approval::BETWEEN_TURNS,
        images.clone(),
    )
    .is_none()
    {
        deliveries::forget_images(&daemon.paths, &agent.id);
    }
    Ok(json!({"agent": crate::accounts::to_json(&agent), "after": after}))
}

/// What a new agent is made of.
pub struct New {
    /// Its id, when the caller made it first (the folder of its pictures is named by it).
    pub id: Option<String>,
    pub workspace: Option<String>,
    /// Its workspace may still be preparing: the agent is sent nothing until it is ready.
    pub preparing: bool,
    pub role: &'static Role,
    /// Its parent, with the parent's depth; `None` for a root. A child an agent of another
    /// machine launched has that agent, stood in for here, at its depth there.
    pub parent: Option<(String, u32)>,
    pub title: Option<String>,
    pub brief: String,
    /// Its provider, model and effort as asked: each checked, and the defaults taken for those
    /// left out (`providers::choose`).
    pub provider: Option<String>,
    pub model: Option<String>,
    pub effort: Option<String>,
    /// A child's is its parent's, a root an agent starts its launcher's tree's; the user's new
    /// root is in the mode the user named, Auto when none.
    pub gate_mode: Option<GateMode>,
    /// The agent that starts this root for the user; `None` for a child or the user's own root.
    pub launched_by: Option<String>,
    /// That agent leads it (`led`) rather than handing it over.
    pub led: bool,
    /// The routine it is a run of, by its id.
    pub routine: Option<String>,
    /// An extension launches it (`docs/extensions.md`, "Agents an extension launches"): its
    /// instructions and tools are the extension's, never the workspace's files.
    pub launched: Option<Launched>,
    /// The accounts its tree runs on, when its launch says them (`accounts::for_launch`); else its parent's or its launcher's, and a root the user starts the active ones.
    pub account: Option<TreeAccounts>,
}

/// What an extension says of an agent it launches.
pub struct Launched {
    /// The extension's name.
    pub extension: &'static str,
    /// Which of its agents it is (`pilot`, `pass`): the tools it gets.
    pub kind: &'static str,
    /// The extension's text, after the role's: what it is and what it may do.
    pub instructions: String,
    /// The folder it works in when that is not its parent's place: a pull request's copy.
    pub at: Option<std::path::PathBuf>,
}

/// What a new agent of a project is made from, read off the runtime's thread: `create` follows with
/// no wait between, so that what it decides holds when it writes.
pub struct Ready {
    /// As its file is once all was read.
    pub project: Project,
    files: Vec<roles::File>,
}

/// Reads the instruction files of the place a new agent of the project named starts in
/// (`starts_in`). The project and the place are looked at again after, and read again when they
/// changed: one removed, or begun to go meanwhile, refuses it.
pub async fn ready(
    daemon: &Daemon,
    project: &str,
    workspace: Option<&str>,
    preparing: bool,
) -> Result<Ready, Failure> {
    let look = || {
        let project = projects::load_project(daemon, project)?;
        let starts = starts_in(daemon, &project, workspace, preparing, None)?;
        Ok::<_, Failure>((project, starts))
    };
    let unread = |why| Failure::new("unavailable", why);
    let mut seen = look()?;
    loop {
        let (project, starts) = &seen;
        // What a workspace does not have is read in the project's own folder, maybe on another
        // disk: each is waited for as itself.
        if starts.folder != project.folder {
            let answers = crate::git::held::answers(&project.folder);
            answers.await.map_err(unread)?;
        }
        let (folder, repositories) = (project.folder.clone(), starts.repositories.clone());
        let read = move || roles::project_files(&folder, &repositories);
        let files = crate::git::held::read_in(&starts.folder, crate::git::Class::Read, read)
            .await
            .and_then(|files| files)
            .map_err(unread)?;
        let now = look()?;
        if now == seen {
            return Ok(Ready {
                project: now.0,
                files,
            });
        }
        seen = now;
    }
}

/// Writes a new agent, its instructions and tools frozen in it; nothing is sent to it yet. Called
/// right after `ready`: the agent that starts it may have ended while it was read.
pub fn create(daemon: &Arc<Daemon>, ready: Ready, new: New) -> Result<Agent, Failure> {
    let starter = new.parent.as_ref().map(|(parent, _)| parent);
    if let Some(starter) = starter.or(new.launched_by.as_ref())
        // A caller of another machine ends there: what lets it launch here is looked at again by
        // its launch (`launches::with_agent`) or its call (`tree::launch`).
        && !crate::across::is_stand_in(starter)
        && has_ended(daemon, starter)
    {
        return Err(Failure::refused(format!(
            "agent {starter}, which starts it, ended meanwhile"
        )));
    }
    let agent = made_of(daemon, ready, new)?;
    write_new(daemon, &agent)?;
    Ok(agent)
}

/// The agent `new` of `ready`, not written yet ([`made`]): its caller writes it with no wait
/// between.
pub fn made_of(daemon: &Arc<Daemon>, ready: Ready, new: New) -> Result<Agent, Failure> {
    made(daemon, &ready.project, new, ready.files)
}

/// Where a new agent starts.
#[derive(PartialEq)]
struct Starts {
    /// The place, in words.
    place: String,
    folder: std::path::PathBuf,
    /// Each repository: its path in the project, its folder in the place, its folder in the
    /// project.
    repositories: Vec<(String, std::path::PathBuf, std::path::PathBuf)>,
    branch: String,
}

/// Where an agent of `project` starts, in `workspace` (one still `preparing` when it waits for
/// it), at a place of an extension's own, or in the project's folder: or why it does not start
/// there now.
fn starts_in(
    daemon: &Daemon,
    project: &Project,
    workspace: Option<&str>,
    preparing: bool,
    at: Option<&std::path::Path>,
) -> Result<Starts, Failure> {
    crate::projects::refuse_removing(daemon, &project.name)?;
    let (place, folder, repositories, branch) = match (workspace, at) {
        // An extension's agent that reads a place of the extension's own (a pull request's copy).
        (None, Some(at)) => (
            "the copy of a pull request".to_owned(),
            at.to_owned(),
            vec![(".".to_owned(), at.to_owned(), at.to_owned())],
            String::new(),
        ),
        (None, None) => {
            let repositories: Vec<_> = project
                .repositories
                .iter()
                .map(|r| {
                    let folder = match r.path.as_str() {
                        "." => project.folder.clone(),
                        path => project.folder.join(path),
                    };
                    (r.path.clone(), folder.clone(), folder)
                })
                .collect();
            (
                "main".to_owned(),
                project.folder.clone(),
                repositories,
                String::new(),
            )
        }
        (Some(name), _) => {
            let workspace = daemon
                .read(|store| store.workspace(&project.name, name))?
                .ok_or_else(|| {
                    Failure::new(
                        "not-found",
                        format!("project {} has no workspace named {name}", project.name),
                    )
                })?;
            if workspace.state() != State::Ready
                && !(preparing && workspace.state() == State::Preparing)
            {
                return Err(Failure::refused(format!(
                    "workspace {name} is not ready ({}): see `flottille workspace show {} {name}`",
                    serde_json::to_value(workspace.state())
                        .ok()
                        .and_then(|v| v.as_str().map(str::to_owned))
                        .unwrap_or_default(),
                    project.name
                )));
            }
            // A removal, a resume or a preparation holds it; only an agent that waits for its
            // own preparation starts in it meanwhile.
            if daemon.preparing.lock().unwrap().contains(&workspace.id)
                && !(preparing && workspace.state() == State::Preparing)
            {
                return Err(crate::workspaces::held(daemon, &workspace));
            }
            let repositories: Vec<_> = workspace
                .repositories
                .iter()
                .map(|r| {
                    let original = project.folder.join(&r.path);
                    (r.path.clone(), workspace.folder_of(&r.path), original)
                })
                .collect();
            let branch = workspace.branch.clone();
            (
                format!("workspace {name}"),
                workspace.folder,
                repositories,
                branch,
            )
        }
    };
    Ok(Starts {
        place,
        folder,
        repositories,
        branch,
    })
}

/// A new agent, its instructions and tools frozen in it, not written yet: what may refuse it is
/// checked. `files`, the instruction files of its place: none for an agent an extension launches
/// nor for a bot.
pub fn made(
    daemon: &Arc<Daemon>,
    project: &Project,
    new: New,
    files: Vec<roles::File>,
) -> Result<Agent, Failure> {
    let Starts {
        place,
        folder,
        branch,
        ..
    } = starts_in(
        daemon,
        project,
        new.workspace.as_deref(),
        new.preparing,
        new.launched.as_ref().and_then(|l| l.at.as_deref()),
    )?;
    let accounts = match new.account.clone() {
        Some(accounts) => accounts,
        None => tree_accounts(daemon, new.parent.as_ref().map(|(parent, _)| parent))
            .or_else(|| tree_accounts(daemon, new.launched_by.as_ref()))
            .map_or_else(|| crate::accounts::active_tree(&daemon.paths), Ok)?,
    };
    // Refused now rather than failed later: the user can act on it before anything is written.
    let (provider, chosen) = providers::choose_on(
        daemon,
        project,
        providers::Asked {
            provider: new.provider,
            model: new.model,
            effort: new.effort,
        },
        &accounts,
    )?;
    let now = now_ms();
    let depth = new.parent.as_ref().map_or(0, |(_, depth)| depth + 1);
    let at_depth_limit = depth >= DEPTH_LIMIT;
    let tools = tools_of(
        daemon,
        provider,
        project,
        depth == 0,
        depth,
        crate::vault::listed_to(daemon, project),
        new.launched
            .as_ref()
            .map(|launched| (launched.extension, launched.kind)),
    );
    // An extension's agent reads the change, not the rules it brings: the files of its place are
    // left out, and the extension gives what it must read (a review's, the files of the base
    // branch). What the user wrote for the project's agents reaches it as any other.
    let rules = crate::rules::effective(&daemon.paths, project);
    let skills = match &new.launched {
        Some(_) => Vec::new(),
        None => project
            .skills
            .iter()
            .map(|(name, skill)| (name.clone(), skill.description.clone()))
            .collect(),
    };
    // A session a bot launched works for the bot, which keeps About you: it talks to the user.
    let for_bot = new
        .launched_by
        .as_deref()
        .filter(|_| new.led)
        .and_then(|pilot| crate::bot_sessions::bot_named(daemon, pilot));
    let about = match for_bot {
        Some(_) => crate::about::About::default(),
        None => crate::about::effective(daemon),
    };
    let title_rule = crate::titles::rule_in_force(daemon, project);
    let mut instructions = roles::instructions(
        new.role,
        &roles::Session {
            project: &project.name,
            place: &place,
            folder: &folder,
            title: new.title.as_deref(),
            // What an extension's agent may launch, its text says.
            at_depth_limit: at_depth_limit && new.launched.is_none(),
            skills: &skills,
            rules: &rules,
            about: &about,
            title_rule: title_rule.as_deref(),
            for_bot: for_bot.as_deref(),
            run: new.routine.is_some(),
        },
        &files,
    );
    match &new.launched {
        Some(launched) => {
            instructions.push_str(&format!("\n\n{}", launched.instructions.trim_end()));
        }
        // Masked as the rest of the session's part: the project's file is the user's to write.
        None => instructions.push_str(&format!(
            "\n\n{}",
            flottille_core::secrets::mask(
                &crate::project_map::map(
                    project,
                    &place,
                    &folder,
                    &branch,
                    &crate::forge_scopes::runs_as(crate::across::own_name(daemon)),
                ),
                &std::env::vars_os().collect(),
            )
            .trim_end()
        )),
    }
    let agent = Agent {
        id: match new.id {
            Some(id) => id,
            None => new_id().map_err(|e| Failure::new("unavailable", e.to_string()))?,
        },
        provider: provider.name.into(),
        role: new.role.name.into(),
        project: project.name.clone(),
        workspace: new.workspace.clone(),
        instructions,
        folder,
        state: AgentState::Starting,
        state_reason: None,
        created_at: now,
        updated_at: now,
        active_at: None,
        exchanged_at: None,
        ended_at: None,
        chosen,
        taken: Choices::default(),
        pending: Choices::default(),
        native_id: None,
        agent_version: None,
        tools,
        parent: new.parent.map(|(parent, _)| parent),
        depth,
        epoch: 0,
        title: new.title,
        brief: Some(new.brief),
        reported_at: None,
        quiet_turns: 0,
        waiting_on_answer: false,
        reopens: false,
        images: None,
        gate_mode: new.gate_mode.unwrap_or_default(),
        pinned: false,
        launched_by: new.launched_by,
        led: new.led,
        detached_from: None,
        routine: new.routine,
        titled_by: None,
        account: accounts.account,
        other_accounts: accounts.others,
    };
    Ok(agent)
}

/// The accounts of the tree of the agent `id`, a child's parent or a session's launcher: its own,
/// which it took from its tree, and the first ones for one of before, which ran on them. None for an
/// agent of another machine stood in for here, whose launch names the accounts.
fn tree_accounts(daemon: &Daemon, id: Option<&String>) -> Option<TreeAccounts> {
    let id = id.filter(|id| !crate::across::is_stand_in(id))?;
    let agent = daemon.read(|store| store.agent(id)).ok().flatten()?;
    let mut accounts = launches_on(daemon, &agent);
    accounts
        .account
        .get_or_insert_with(|| flottille_core::provider::DEFAULT_ACCOUNT.to_owned());
    Some(accounts)
}

/// The accounts what `agent` launches runs on: its tree's. A bot lasts, and its settings name the
/// account of its own provider alone: with the others it follows the active one, at each launch.
pub(crate) fn launches_on(daemon: &Daemon, agent: &Agent) -> TreeAccounts {
    let own = agent.accounts();
    if !crate::bots::is_bot(daemon, &agent.id) {
        return own;
    }
    let Ok(mut accounts) = crate::accounts::active_tree(&daemon.paths) else {
        return own;
    };
    accounts.set(&agent.provider, &crate::accounts::of(agent));
    accounts
}

/// Starts the ended `agent` again on its own session: the write of `agent.resume`. The room of
/// its pilot in its machine's cap is checked in this very write, as for a new session
/// ([`write_new`]): a pilot whose sessions all ended counts again with this one.
pub(crate) fn resume_write(daemon: &Arc<Daemon>, agent: &Agent) -> Result<Agent, Failure> {
    let pilot = agent.launched_by.as_ref().or(agent.detached_from.as_ref());
    let resumed = daemon.write(|store| {
        if let Some(pilot) = pilot
            && let Some(why) = crate::across::pilot_refused(store, pilot)?
        {
            return Ok((Err(why), None));
        }
        match store.resume_agent(&agent.id)? {
            Some((agent, event)) => Ok((Ok(Some(agent)), Some(event))),
            None => Ok((Ok(None), None)),
        }
    })?;
    resumed
        .map_err(Failure::refused)?
        .ok_or_else(|| Failure::refused(format!("agent {} was resumed already", agent.id)))
}

/// Writes the agent `made` made.
pub fn write_new(daemon: &Arc<Daemon>, agent: &Agent) -> Result<(), Failure> {
    let data = json!({"agent": agent.id, "project": agent.project, "workspace": agent.workspace,
        "folder": agent.folder, "provider": agent.provider, "model": agent.chosen.model,
        "role": agent.role, "parent": agent.parent, "depth": agent.depth, "title": agent.title,
        "led_by": agent.launched_by.as_ref().filter(|_| agent.led), "routine": agent.routine});
    // The pilot's room in its machine's cap is checked in this very write: one session that makes
    // it count again, and another caller, never pass the cap together.
    let bound = agent
        .parent_here()
        .and_then(|parent| crate::bot_talk::bound(daemon, parent));
    let refused = daemon.write(|store| {
        if let Some(pilot) = &agent.launched_by
            && let Some(why) = crate::across::pilot_refused(store, pilot)?
        {
            return Ok((Some(why), None));
        }
        let event = store.create_agent(agent, ("agent.created", data))?;
        if let Some(bound) = &bound {
            store.lend(&agent.id, &json!(bound).to_string())?;
        }
        Ok((None, Some(event)))
    })?;
    if let Some(why) = refused {
        return Err(Failure::refused(why));
    }
    Ok(())
}

/// Changes the model and the effort of a running agent (`docs/agents.md`, "The options"): checked
/// against what its provider is known to offer, then held as pending and set on its session
/// between turns, before its next prompt. The provider never changes. `after` is the event
/// number to follow the change from.
pub fn change_options(
    daemon: &Arc<Daemon>,
    agent: &Agent,
    model: Option<String>,
    effort: Option<String>,
) -> Answer {
    if model.is_none() && effort.is_none() {
        return Err(Failure::new(
            "invalid-params",
            "name a model or an effort to change to",
        ));
    }
    refuse_final(agent)?;
    let checked = providers::check_change(daemon, agent, model, effort.clone())?;
    let after = daemon.read(Store::last_seq)?;
    // Merged with what waits under the store's lock: a change asked at the same time, or while
    // the session sets the previous one, is kept.
    daemon.write(|store| {
        let waiting = store
            .agent(&agent.id)?
            .map(|agent| agent.pending)
            .unwrap_or_default();
        let pending = Choices {
            model: checked.model.clone().or(waiting.model),
            effort: effort
                .clone()
                .or(waiting.effort)
                .filter(|_| checked.dropped.is_none()),
            mode: None,
        };
        let (_, event) = store.change_agent(
            &agent.id,
            AgentChange {
                pending: Some(pending.clone()),
                ..AgentChange::default()
            },
            Some((
                "agent.options_pending",
                json!({"agent": agent.id, "model": pending.model, "effort": pending.effort}),
            )),
        )?;
        Ok(((), event))
    })?;
    // An agent between turns takes them now; one in a turn, once it ended.
    tell(daemon, &agent.id, Order::Ring);
    let agent = find(daemon, &agent.id)?;
    let mut answer = json!({"agent": crate::accounts::to_json(&agent), "after": after});
    if let Some(dropped) = checked.dropped {
        answer["dropped"] = dropped.into();
    }
    Ok(answer)
}

/// What a new session started by a change of its account, or of its provider, is told of it: no agent
/// is told its accounts by their names.
const ITS_ACCOUNT: &str = "the user changed the account you run on";
const ITS_PROVIDER: &str = "the user changed the provider you run on";
/// How the line of an agent whose new session did not open starts: it waits for the user then.
const NOT_STARTED: &str = "it did not start on ";
/// How the line of an agent whose change waits for its folder starts.
const NOT_CHANGED: &str = "the account was not changed yet: ";

/// Has the agent `id` run on `next` from now on (`docs/agents.md`, "A change of account"): only the
/// user asks it. A session of its provider's cannot follow from one account to another, so a new one
/// replaces it, once the agent has something to do: at once when something waits for it or it is at
/// its usage limit, whose wait ends, never in a turn. One that has nothing to do is not woken for
/// it, and one that never spoke has no session to replace. While `next` cannot run, the agent stays
/// where it is. Whether it is to change.
pub fn change_place(daemon: &Arc<Daemon>, id: &str, next: &Next) -> Result<bool, Failure> {
    let agent = find(daemon, id)?;
    // What its line said of the choice before is over.
    if agent.state == AgentState::Idle
        && agent
            .state_reason
            .as_deref()
            .is_some_and(|line| line.starts_with(NOT_CHANGED))
    {
        change(daemon, id, AgentState::Idle, None, None);
    }
    let runs = runs_on(daemon, &agent, next);
    let mut given_up = false;
    let to = moving(daemon, &agent, next);
    let bot = crate::bots::is_bot(daemon, id);
    let changes = daemon.write_all(|store| {
        let before = store.next(id)?;
        let changes = store.ask_next(id, next)?;
        given_up = before.is_some() && !changes;
        let silent = changes
            && runs
            && store
                .agent(id)?
                .is_some_and(|agent| agent.state == AgentState::Idle && agent.native_id.is_none())
            && !something_to_do(store, id)?
            && store.last_agent_events(id, "agent.prompted", 1)?.is_empty();
        let mut events = Vec::new();
        if silent {
            events = store.take_next(id, &to)?;
        } else if !bot && before != store.next(id)? {
            let data = pending(&agent, changes.then_some(next));
            events.push(store.append_agent_event(id, "agent.account_pending", data, false)?);
        }
        Ok((changes, events))
    })?;
    match given_up {
        // Its summary may be under way for it.
        true => tell(daemon, id, Order::Ring),
        false => ring_to_change(daemon, id),
    }
    Ok(changes)
}

/// `agent.account_pending`: where `agent` is about to run, nowhere else than where it is with none.
fn pending(agent: &Agent, next: Option<&Next>) -> Value {
    let provider = |next: &Next| next.provider.clone().unwrap_or(agent.provider.clone());
    json!({"agent": agent.id, "provider": next.map(provider),
        "account": next.map(|next| &next.account),
        "on": next.map(|next| crate::quota::account_said(&provider(next), &next.account))})
}

/// `agent` running on `next` from now on: with another provider, the model a new session of its
/// project takes there (a bot, the one its settings name), else the one that provider recommends,
/// and the same tools by its names.
fn moving<'a>(daemon: &Daemon, agent: &Agent, next: &'a Next) -> Move<'a> {
    let (mut chosen, mut tools) = (Choices::default(), Vec::new());
    if let Some(name) = &next.provider {
        let asked = providers::Asked {
            provider: Some(name.clone()),
            model: None,
            effort: None,
        };
        let mut accounts = agent.accounts();
        accounts.set(name, &next.account);
        chosen = match crate::bots::of_record(daemon, &agent.id) {
            Some(bot) => crate::bots::runs_on(daemon, name, &bot.models),
            None => projects::load_project(daemon, &agent.project)
                .and_then(|project| providers::choose_on(daemon, &project, asked, &accounts))
                .map(|(_, chosen)| chosen)
                .unwrap_or_default(),
        };
        if let (Ok(was), Some(now)) = (providers::of(agent), providers::get(name)) {
            let named = agent.tools.iter().filter_map(|tool| was.tool_of(tool));
            tools = named
                .map(|tool| format!("{}{tool}", now.tool_prefix))
                .collect();
        }
    }
    let said = !crate::bots::is_bot(daemon, &agent.id);
    let back = said.then(|| {
        let own = Next {
            provider: None,
            account: crate::accounts::of(agent),
        };
        pending(agent, Some(&own))
    });
    let said = back.as_ref().map(|back| {
        let mut said = pending(agent, Some(next));
        said["from"] = back["on"].clone();
        said
    });
    Move {
        next,
        chosen,
        tools,
        said,
        back,
    }
}

/// Whether `agent` can run on `next` now.
fn runs_on(daemon: &Daemon, agent: &Agent, next: &Next) -> bool {
    match &next.provider {
        None => {
            crate::accounts::cannot_run(&daemon.paths, &agent.provider, &next.account).is_none()
        }
        Some(provider) => providers::get(provider)
            .is_some_and(|provider| crate::places::can_run(&daemon.paths, provider, &next.account)),
    }
}

/// Whether the agent has a turn to take: something that wakes it is queued, or it waits at its usage
/// limit. One the user chose not to resume waits for something new (`quota::held_back`).
fn something_to_do(store: &Store, id: &str) -> flottille_core::Result<bool> {
    let wait = store.quota_wait(id)?;
    let queued = store.deliveries(id, "queued")?;
    let wakes = queued.iter().any(|delivery| {
        !deliveries::rings_nobody(&delivery.kind, &delivery.id)
            && !wait
                .as_ref()
                .is_some_and(|wait| crate::quota::held_back(wait, delivery))
    });
    Ok(wakes || wait.is_some_and(|wait| wait.waits()))
}

/// Where the agent is about to run, when it can now: until then it stays where it is.
pub fn to_come(daemon: &Daemon, id: &str) -> Option<Next> {
    let next = daemon.read(|store| store.next(id)).ok().flatten()?;
    let agent = daemon.read(|store| store.agent(id)).ok().flatten()?;
    runs_on(daemon, &agent, &next).then_some(next)
}

/// Where the agent is to run now, no turn running and something to do (`taken`: a prompt was already
/// taken for it): not while its conversation is compacted, which starts a new session of its own
/// first.
fn next_place(daemon: &Daemon, id: &str, taken: bool) -> Option<Next> {
    daemon.read(|store| store.next(id)).ok().flatten()?;
    let does = taken
        || daemon
            .read(|store| something_to_do(store, id))
            .unwrap_or(false);
    let compacts =
        crate::compaction::running(daemon, id) || crate::compaction::bot::compacts(daemon, id);
    to_come(daemon, id).filter(|_| does && !compacts)
}

/// Rings the agent when it has something to do on the account it is to change to.
fn ring_to_change(daemon: &Arc<Daemon>, id: &str) {
    let ready = daemon
        .read(|store| {
            Ok(store.next(id)?.is_some()
                && store
                    .agent(id)?
                    .is_some_and(|agent| agent.state == AgentState::Idle)
                && something_to_do(store, id)?)
        })
        .unwrap_or(false);
    if ready && to_come(daemon, id).is_some() {
        order(daemon, id, Order::Ring);
    }
}

/// From the sweep: an account that could not run and can now, which nothing says, takes the agents
/// that wait for it.
pub fn change_accounts(daemon: &Arc<Daemon>) {
    for id in daemon.read(Store::to_change_account).unwrap_or_default() {
        ring_to_change(daemon, &id);
    }
}

/// What came of a change of account.
enum Went {
    /// The agent goes on, there or where it was.
    On,
    /// It ended, or is to stop.
    Ended,
    /// The secrets of its place cannot be read, so that nothing can be handed over masked: it stays
    /// on the account it has, and waits for this folder to answer.
    Held(std::path::PathBuf),
}

/// The agent runs on `next` from now on, in a new session.
async fn on_place(
    daemon: &Arc<Daemon>,
    id: &str,
    next: &Next,
    orders: &mut mpsc::UnboundedReceiver<Order>,
) -> Went {
    let Ok(Some(agent)) = daemon.read(|store| store.agent(id)) else {
        return Went::Ended;
    };
    if agent.state.is_final() {
        return Went::Ended;
    }
    // Looked at for real, its version asked: what is known of a provider may be that nobody looked.
    if let Err(why) = crate::places::startable(daemon, &agent, next).await {
        hold_change(daemon, &agent, next, &why);
        return match to_come(daemon, id) {
            Some(_) => Went::Held(agent.folder),
            // It stays on the one it has, and works there.
            None => Went::On,
        };
    }
    let to = moving(daemon, &agent, next);
    let silent = agent.native_id.is_none()
        && daemon
            .read(|store| store.last_agent_events(id, "agent.prompted", 1))
            .is_ok_and(|prompted| prompted.is_empty());
    if silent {
        return match daemon.write_all(|store| Ok(((), store.take_next(id, &to)?))) {
            Ok(()) => Went::On,
            Err(_) => Went::Ended,
        };
    }
    let masks = match mcp::grant_of(daemon, &agent) {
        Ok(grant) => mcp::Masks::read(&grant.place).await,
        Err(why) => Err(why),
    };
    let masks = match masks {
        Ok(masks) => masks,
        Err(why) => {
            hold_change(daemon, &agent, next, &why);
            return Went::Held(agent.folder);
        }
    };
    let reason = match next.provider {
        Some(_) => ITS_PROVIDER,
        None => ITS_ACCOUNT,
    };
    let back = daemon
        .read(|store| store.former(id))
        .ok()
        .flatten()
        .is_some_and(|former| {
            let own = crate::accounts::of_former(&former);
            former.native_id.is_some()
                && next.provider.as_ref().unwrap_or(&agent.provider) == &former.provider
                && next.account == own
        });
    let to = To { to, masks, back };
    match fresh(daemon, id, reason, false, true, Some(&to), orders).await {
        true => {
            // Another model chosen meanwhile, or gone back to the session it had, on the model of
            // then.
            crate::bots::settle_model(daemon, id);
            Went::On
        }
        false => Went::Ended,
    }
}

/// Whether `next` is still where the user has the agent run next.
fn still_chosen(daemon: &Daemon, id: &str, next: &Next) -> bool {
    daemon
        .read(|store| store.next(id))
        .is_ok_and(|now| now.as_ref() == Some(next))
}

/// The change of `agent` to `next` waits, for `why`, which its line says; what was taken for it is
/// given back.
fn hold_change(daemon: &Daemon, agent: &Agent, next: &Next, why: &str) {
    let _ = daemon.write(|store| Ok(((), store.give_back(&agent.id)?)));
    // The user gave it up, or chose another, meanwhile.
    if !still_chosen(daemon, &agent.id, next) {
        return;
    }
    let why = format!("{NOT_CHANGED}{why}");
    if has_ended(daemon, &agent.id) || agent.state_reason.as_ref() == Some(&why) {
        return;
    }
    let mut data = pending(agent, Some(next));
    data["why"] = why.as_str().into();
    let event = ("agent.account_pending", data);
    change(daemon, &agent.id, AgentState::Idle, Some(why), Some(event));
}

/// Asks the agent's turn to stop, when one runs.
pub fn cancel(daemon: &Daemon, id: &str) {
    let task = daemon
        .agents
        .tasks
        .lock()
        .unwrap()
        .get(id)
        .map(|(sender, _)| sender.clone());
    if let Some(task) = task {
        let (answer, _) = oneshot::channel();
        let _ = task.send(Order::Cancel(answer));
    }
}

/// Hands an order to the agent's task, if it has one: an agent without a task has no process.
pub fn tell(daemon: &Daemon, id: &str, order: Order) {
    let task = daemon
        .agents
        .tasks
        .lock()
        .unwrap()
        .get(id)
        .map(|(sender, _)| sender.clone());
    if let Some(task) = task {
        let _ = task.send(order);
    }
}

/// Lets the agent's process go, so that its next one starts on what changed (a bot's instructions,
/// its model): at once at rest, else as soon as its turn ended, before the next one.
pub fn release(daemon: &Daemon, id: &str) {
    tell(daemon, id, Order::Release);
}

/// Whether the agent's last process is still going: its task has not let its orders go.
pub fn stopping(daemon: &Daemon, id: &str) -> bool {
    daemon
        .agents
        .tasks
        .lock()
        .unwrap()
        .get(id)
        .is_some_and(|(sender, _)| !sender.is_closed())
}

/// Whether the user asked to reload the agent's tools since its process was given them.
pub fn reloading(daemon: &Daemon, id: &str) -> bool {
    daemon.agents.reloads.lock().unwrap().contains(id)
}

/// Takes the agent's reload, its new process being given its tools: whether one was asked.
pub fn take_reload(daemon: &Daemon, id: &str) -> bool {
    let taken = daemon.agents.reloads.lock().unwrap().remove(id);
    if taken {
        say_reload(daemon, id, false);
    }
    taken
}

/// Says that a reload of the agent's tools waits for its next process, or no longer.
fn say_reload(daemon: &Daemon, id: &str, pending: bool) {
    record(
        daemon,
        id,
        "agent.tools_reload",
        json!({"pending": pending}),
        false,
    );
}

/// What a resumed root reads first in its next prompt, without being woken for it: that the user
/// stopped it, or that it failed (`failed`, why), and which of its requests were cancelled then, never to be executed.
fn tell_resumed(daemon: &Arc<Daemon>, agent: &Agent, ended_at: u64, failed: Option<&str>) {
    let cancelled = daemon
        .read(|store| store.cancelled_requests_of(&agent.id, ended_at))
        .unwrap_or_default();
    let stopped = match failed {
        Some(reason) => format!("Your session failed ({reason}), then the user resumed you on it"),
        None => "The user stopped you, then resumed you on this session".to_owned(),
    };
    let mut body = format!(
        "{stopped}: what you were doing was cut. Check the real state of your place before you go \
         on."
    );
    if !cancelled.is_empty() {
        let named: Vec<String> = cancelled
            .iter()
            .map(|request| format!("#{} ({})", request.number, request.tool))
            .collect();
        body.push_str(&format!(
            " Cancelled when you stopped, never executed: {}.",
            named.join(", ")
        ));
    }
    deliveries::queue(
        daemon,
        &agent.id,
        "resume",
        Some(format!("{}{}-{ended_at}", deliveries::RESUMED, agent.id)),
        &body,
    );
}

/// Hands an order to the agent's task, starting the task when it has none.
pub fn order(daemon: &Arc<Daemon>, id: &str, order: Order) {
    // A caller of another machine stood in for here is no agent of this machine's: nothing is
    // ever started for it.
    if crate::across::is_stand_in(id) {
        return;
    }
    let mut tasks = daemon.agents.tasks.lock().unwrap();
    let sender = match tasks.get(id) {
        Some((sender, _)) if !sender.is_closed() => sender.clone(),
        _ => {
            let (sender, orders) = mpsc::unbounded_channel();
            let task = tokio::spawn(agent_task(daemon.clone(), id.to_owned(), orders));
            tasks.insert(id.to_owned(), (sender.clone(), task));
            sender
        }
    };
    let _ = sender.send(order);
}

/// Stops every agent's process, the daemon stopping: each is let go as an idle one is. A task that
/// has not answered in time (stuck while its agent opens a session, say) is left no process: its
/// group is killed, so that the daemon goes with nothing of its own running.
pub async fn stop_all(daemon: &Daemon) {
    stop_all_but(daemon, &[]).await;
}

/// [`stop_all`] but the agents `kept`, which go on: the bots that compact as the daemon stops.
pub async fn stop_all_but(daemon: &Daemon, kept: &[String]) {
    let tasks: Vec<_> = {
        let mut tasks = daemon.agents.tasks.lock().unwrap();
        let stopped: Vec<String> = tasks
            .keys()
            .filter(|id| !kept.contains(id))
            .cloned()
            .collect();
        stopped
            .into_iter()
            .filter_map(|id| tasks.remove(&id).map(|task| (id, task)))
            .collect()
    };
    let mut stuck = Vec::new();
    for (_, (sender, mut task)) in tasks {
        let _ = sender.send(Order::Stop);
        if tokio::time::timeout(STOP_GRACE * 2, &mut task)
            .await
            .is_err()
        {
            stuck.push(task);
        }
    }
    if !stuck.is_empty() {
        // The processes of the tasks that finished are gone: those left are the stuck ones',
        // killed while their leader is alive (the task is aborted after, which kills it too).
        let left: Vec<_> = {
            let mut processes = daemon.agents.processes.lock().unwrap();
            let stopped: Vec<u32> = processes
                .iter()
                .filter(|(_, (_, agent))| !kept.contains(agent))
                .map(|(pid, _)| *pid)
                .collect();
            stopped
                .into_iter()
                .filter_map(|pid| processes.remove(&pid).map(|process| (pid, process)))
                .collect()
        };
        let _ = daemon.read(|store| {
            for (pid, (started, _)) in left {
                kill_left(store, pid, started);
            }
            Ok(())
        });
        for task in stuck {
            task.abort();
        }
    }
}

fn idle_release() -> Duration {
    std::env::var("FLOTTILLE_IDLE_RELEASE_MS")
        .ok()
        .and_then(|ms| ms.parse().ok())
        .map_or(IDLE_RELEASE, Duration::from_millis)
}

/// The agent's task: its life, then, once it ended, its session's history goes, unless it is a
/// root that can be resumed on it.
async fn agent_task(daemon: Arc<Daemon>, id: String, orders: mpsc::UnboundedReceiver<Order>) {
    agent_life(daemon.clone(), id.clone(), orders).await;
    // A reload asked of an agent that ended is over: a resumed one starts on the tools of then.
    take_reload(&daemon, &id);
    let Ok(Some(agent)) = daemon.read(|store| store.agent(&id)) else {
        return;
    };
    if !agent.state.is_final() {
        return;
    }
    // A bot comes back where it was.
    if !crate::bots::is_bot(&daemon, &id) {
        forget_former(&daemon, &id);
    }
    if tree::keeps_session(&agent) {
        // Said once its process is gone: it can be resumed now (`stopping`).
        record(
            &daemon,
            &id,
            "agent.released",
            json!({"reason": "stopped"}),
            false,
        );
        return;
    }
    if let Ok(provider) = providers::of(&agent) {
        if let Some(native) = &agent.native_id {
            let account = agent.account_on(provider.name);
            (provider.forget_session)(&daemon.paths, account, native);
        }
        (provider.forget_agent)(&daemon.paths, &agent.id);
    }
    deliveries::forget_images(&daemon.paths, &id);
    crate::drafts::forget_session(&daemon, &id);
}

/// Forgets the sessions of the ended roots kept longer than `tree::KEPT_MS`: they are resumed no
/// more, and what their tools printed goes with them. A child of another machine's agent that
/// ended before a release made it a child (#1304) was kept as a root: its session is a child's,
/// never kept, and goes at once. A child that ends now is not among them: its end clears
/// `reopens` (`Store::change_agent`) and its own task forgets its session.
pub fn forget_kept_sessions(daemon: &Daemon) {
    let now = now_ms();
    for agent in daemon.read(Store::kept_sessions).unwrap_or_default() {
        let Some(ended_at) = agent.ended_at else {
            continue;
        };
        if (tree::keeps_session(&agent) && now.saturating_sub(ended_at) < tree::KEPT_MS)
            || stopping(daemon, &agent.id)
        {
            continue;
        }
        // Written first, so that the next sweep does not find it again.
        let forgotten = daemon.write(|store| {
            let change = AgentChange {
                reopens: Some(false),
                ..AgentChange::default()
            };
            let (_, event) = store.change_agent(&agent.id, change, None)?;
            Ok(((), event))
        });
        let (Ok(()), Ok(provider), Some(native)) =
            (forgotten, providers::of(&agent), agent.native_id.clone())
        else {
            continue;
        };
        crate::drafts::forget_session(daemon, &agent.id);
        let paths = daemon.paths.clone();
        crate::timings::spawn_blocking(move || {
            (provider.forget_session)(&paths, agent.account_on(provider.name), &native);
            (provider.forget_agent)(&paths, &agent.id);
            deliveries::forget_images(&paths, &agent.id);
        });
    }
}

/// The tools of an agent of `project`, a root or a child at `depth`, as its provider names them:
/// what its role has in the project as it is now, whether the project sees an entry of the vault
/// (or the agent has a connection whose login may ask for one), and what the extensions active
/// there give it. An agent an extension launched (`launched`, the extension and the kind of its
/// agent) has a worker's tools whatever its depth, without `ask`, whose answer would come from an
/// agent that has no tool to give it, and the extension's: never an `agent_*` tool nor
/// `approval_answer`.
pub fn tools_of(
    daemon: &Daemon,
    provider: &Provider,
    project: &Project,
    root: bool,
    depth: u32,
    vault: bool,
    launched: Option<(&str, &str)>,
) -> Vec<String> {
    let given = crate::extensions::tools_for(daemon, project, root, launched);
    // A connection's login takes an entry the user may have yet to add, and so may a connection
    // a root proposes while Connections is on: its agent may ask for it.
    let vault = vault
        || (root && launched.is_none() && crate::extensions::entries_proposed(daemon))
        || given
            .iter()
            .any(|tool| crate::extensions::logs_in(daemon, tool));
    let mut tools = provider.tools(
        root && launched.is_none(),
        depth >= DEPTH_LIMIT || launched.is_some(),
        project.repositories.iter().any(|r| r.forge.is_some()),
        project.tracker.is_some(),
        vault,
    );
    if launched.is_some() {
        let ask = format!("{}ask", provider.tool_prefix);
        tools.retain(|tool| *tool != ask);
    }
    // The memory's tool, while it is on in the project (`docs/memory.md`, "In the core"): read
    // from the project given, whose lock the caller may hold.
    if crate::memory::is_on(&daemon.paths) && project.memory.on {
        tools.push(format!(
            "{}{}",
            provider.tool_prefix,
            crate::memory_tool::TOOL
        ));
    }
    tools.extend(
        given
            .into_iter()
            .map(|tool| format!("{}{tool}", provider.tool_prefix)),
    );
    tools
}

/// The life of one agent: a process per stretch of work, until it stops or fails.
async fn agent_life(daemon: Arc<Daemon>, id: String, mut orders: mpsc::UnboundedReceiver<Order>) {
    let mut turns = Turns {
        queued: VecDeque::new(),
        running: false,
        waits_for: None,
    };
    // Rung since its folder did not answer: what waits is tried again.
    let mut rung = false;
    // Its change of account waits for that folder: nothing goes on the account it has meanwhile.
    let mut held = false;
    loop {
        let next = next_place(&daemon, &id, !turns.queued.is_empty());
        if held && next.is_none() {
            // The user gave it up, or nothing waits any more.
            held = false;
            turns.waits_for = None;
            if !has_ended(&daemon, &id) {
                change(&daemon, &id, AgentState::Idle, None, None);
            }
        }
        if let Some(next) = next
            && (!held || std::mem::take(&mut rung))
        {
            // A prompt taken and played by no process is given back with the rest.
            turns.queued.clear();
            turns.waits_for = None;
            match on_place(&daemon, &id, &next, &mut orders).await {
                Went::On => held = false,
                Went::Ended => return,
                Went::Held(folder) => {
                    held = true;
                    turns.waits_for = Some(folder);
                }
            }
            continue;
        }
        if turns.queued.is_empty() {
            if !held {
                crate::compaction::before_turn(&daemon, &id);
            }
            let dead = turns.waits_for.take();
            let holds = held || dead.is_some() && !std::mem::take(&mut rung);
            // What wakes nobody starts no process: it goes with what does.
            let quiet = !deliveries::wakes_soon(&daemon, &id);
            let pumped = match holds || quiet || waits_for_the_user(&daemon, &id) {
                true => None,
                false => deliveries::pump(&daemon, &id),
            };
            let mut answers = false;
            let order = async {
                match &dead {
                    None => orders.recv().await,
                    // Its folder answering again is a ring, with nothing left to say of it.
                    Some(folder) => tokio::select! {
                        order = orders.recv() => order,
                        () = async {
                            // Never at once: it may answer, and what is read of it still not be.
                            if held {
                                tokio::time::sleep(crate::git::held::before_again()).await;
                            }
                            crate::git::held::again(folder).await;
                        } => {
                            if !held && !has_ended(&daemon, &id) {
                                change(&daemon, &id, AgentState::Idle, None, None);
                            }
                            answers = true;
                            Some(Order::Ring)
                        }
                    },
                }
            };
            match pumped {
                Some(prompt) => turns.queued.push_back(prompt),
                None => match order.await {
                    None | Some(Order::Stop) => return,
                    Some(Order::Cancel(answer)) => {
                        let _ = answer.send(false);
                        turns.waits_for = dead;
                        continue;
                    }
                    // No turn runs to be cut: what the user wrote is the next one. Nor is there a
                    // process to let go.
                    Some(Order::Ring | Order::Release | Order::Cut(_) | Order::CutFor(_)) => {
                        turns.waits_for = dead.filter(|_| !answers);
                        rung = held || turns.waits_for.is_some();
                        continue;
                    }
                    Some(Order::Replace(reason)) => {
                        if !fresh(&daemon, &id, &reason, true, false, None, &mut orders).await {
                            return;
                        }
                        continue;
                    }
                    Some(Order::Compact(compacted)) => {
                        if !compacted_session(&daemon, &id, *compacted) {
                            return;
                        }
                        continue;
                    }
                },
            }
        }
        let Ok(Some(agent)) = daemon.read(|store| store.agent(&id)) else {
            return;
        };
        if agent.state.is_final() {
            return;
        }
        match process(&daemon, &agent, &mut orders, &mut turns).await {
            Ok(true) => continue,
            Ok(false) => return,
            // A bot comes back by itself, as from any failure (`bots::bring_back`).
            Err(reason) if unopened(&daemon, &id) && !crate::bots::is_bot(&daemon, &id) => {
                turns.queued.clear();
                turns.running = false;
                rest_unopened(&daemon, &id, &reason);
            }
            Err(reason) => {
                crate::subscriptions::telling(&daemon, &id, || fail(&daemon, &id, &reason)).await;
                return;
            }
        }
    }
}

/// Whether the agent's login is gone (`turn_failures`): what is queued for it waits, started on
/// nothing, until the user writes to it, answers it (a question, a request held for them) or
/// writes to its root (`wake_the_signed_out`). A process would only fail the same way, and a
/// parent writing back at once would loop.
fn waits_for_the_user(daemon: &Daemon, id: &str) -> bool {
    daemon
        .read(|store| store.agent(id))
        .ok()
        .flatten()
        .is_some_and(|agent| {
            agent.state == AgentState::Idle
                && agent.state_reason.as_deref().is_some_and(|reason| {
                    crate::turn_failures::is_login(reason) || reason.starts_with(NOT_STARTED)
                })
        })
}

/// The user gave `id` their words, a message or the answer to a question: what every way to do so
/// owes the session, once they are stored.
pub(crate) fn user_wrote(daemon: &Arc<Daemon>, id: &str) {
    crate::subscriptions::user_wrote(daemon, id);
    crate::quota::user_wrote(daemon, id);
    wake_the_signed_out(daemon, id);
    crate::incidents::user_wrote(daemon, id);
}

/// The user wrote to `root`, or answered a request it made: they may have signed in again. It and
/// the agents of its tree that wait on a login gone lose that line and are rung, to take what
/// waits for them.
pub(crate) fn wake_the_signed_out(daemon: &Arc<Daemon>, root: &str) {
    let tree = daemon
        .read(|store| store.agent(root))
        .ok()
        .flatten()
        .into_iter()
        .chain(tree::descendants(daemon, root));
    for agent in tree {
        if waits_for_the_user(daemon, &agent.id) {
            change(daemon, &agent.id, AgentState::Idle, None, None);
            deliveries::ring(daemon, &agent.id);
        }
    }
}

/// The prompt that woke a process, as the process takes it. What came meanwhile (what minting its
/// token queued: the tools a new build changed; a message sent during the start) goes after it,
/// read before the agent answers, not a turn later. A bot's notebook as it is now goes first, and
/// only at a start: its instructions stay the same at every start, so that its cache holds
/// (#2074).
fn started_with(
    daemon: &Daemon,
    agent: &Agent,
    woke: deliveries::Prompt,
) -> Option<deliveries::Prompt> {
    // Given before what waits is taken: it supersedes one a failed turn left queued, which would
    // otherwise go with the rest.
    let notebook = crate::bots::notebook_given(daemon, agent);
    let woke = match crate::compaction::bot::given_up(daemon, &agent.id, &woke.deliveries) {
        true => deliveries::pump(daemon, &agent.id),
        false => Some(
            match deliveries::pump_joining(daemon, &agent.id, Some(&woke), None) {
                Some(more) => woke.then(more),
                None => woke,
            },
        ),
    };
    one_prompt(notebook, woke)
}

/// The notebook, then the prompt after it, as one.
fn one_prompt(
    notebook: Option<deliveries::Prompt>,
    prompt: Option<deliveries::Prompt>,
) -> Option<deliveries::Prompt> {
    match (notebook, prompt) {
        (Some(notebook), Some(prompt)) => Some(notebook.then(prompt)),
        (notebook, prompt) => prompt.or(notebook),
    }
}

/// Whether the folder of `agent` answers, its orders read meanwhile: `None` when it is to stop.
async fn seen_to_answer(
    daemon: &Daemon,
    agent: &Agent,
    orders: &mut mpsc::UnboundedReceiver<Order>,
) -> Option<Result<(), String>> {
    let answers = crate::git::held::answers(&agent.folder);
    tokio::pin!(answers);
    let mut later = Vec::new();
    let answers = loop {
        tokio::select! {
            answers = &mut answers => break answers,
            order = orders.recv() => match order {
                None | Some(Order::Stop) => return None,
                // What was delivered goes with what woke it (`started_with`), or waits with it.
                Some(Order::Ring | Order::Release | Order::Cut(_) | Order::CutFor(_)) => {}
                Some(order) => later.push(order),
            },
        }
    };
    for order in later {
        tell(daemon, &agent.id, order);
    }
    Some(answers)
}

/// The folder of `agent` did not answer when its process was to start, as `why` says: no end, as a
/// turn that failed. What woke it is given back and waits with that line, and it starts at the
/// next ring, or once its folder answers (`agent_life`). Its parent is told once.
fn wait_for_its_folder(daemon: &Arc<Daemon>, agent: &Agent, turns: &mut Turns, why: &str) {
    turns.queued.clear();
    turns.waits_for = Some(agent.folder.clone());
    let _ = daemon.write(|store| Ok(((), store.give_back(&agent.id)?)));
    // Ended meanwhile, it stays so.
    if has_ended(daemon, &agent.id) {
        return;
    }
    change(
        daemon,
        &agent.id,
        AgentState::Idle,
        Some(why.to_owned()),
        Some(("agent.released", json!({"reason": "failed"}))),
    );
    // As it was before this start: rung again while its folder is gone, nothing more is said.
    if agent.state_reason.as_deref() == Some(why) {
        return;
    }
    // A session an agent leads is no child: its leader is woken, as by a turn that failed.
    crate::subscriptions::wake_pilots(
        daemon,
        agent,
        "cannot work: its folder does not answer.",
        &format!("{why} What you send it waits, and it goes on by itself once the folder answers."),
    );
    tree::tell_parent(
        daemon,
        agent,
        "child-idle",
        &format!(
            "cannot work until its folder answers again ({why}). What you send waits, and it goes \
             on by itself once the folder answers."
        ),
        approval::BETWEEN_TURNS,
    );
}

/// One process of the agent, from its start to its end: whether the agent goes on (released) or
/// not (stopped, dead).
async fn process(
    daemon: &Arc<Daemon>,
    agent: &Agent,
    orders: &mut mpsc::UnboundedReceiver<Order>,
    turns: &mut Turns,
) -> Result<bool, String> {
    change(daemon, &agent.id, AgentState::Starting, None, None);
    crate::bots::starting(daemon, &agent.id);
    let provider = providers::of(agent)?;
    // Checked at every start, a replacement's included: the user may have disabled the provider
    // since the agent was made.
    // Its version may be asked, which can take seconds: off the daemon's thread.
    let (paths, account) = (daemon.paths.clone(), crate::accounts::of(agent));
    crate::timings::spawn_blocking(move || providers::startable(&paths, provider, Some(&account)))
        .await
        .map_err(|e| e.to_string())??;
    // The spawn waits for the child to enter its folder: it is seen to answer first, an order to
    // stop heard meanwhile.
    match seen_to_answer(daemon, agent, orders).await {
        None => return Ok(false),
        Some(Ok(())) => {}
        Some(Err(why)) => {
            wait_for_its_folder(daemon, agent, turns, &why);
            return Ok(true);
        }
    }
    // As it is now: stopped meanwhile, it is given no process; its workspace removed, it works in
    // another folder, which is waited for in its turn.
    let Ok(Some(now)) = daemon.read(|store| store.agent(&agent.id)) else {
        return Ok(false);
    };
    if now.state.is_final() {
        return Ok(false);
    }
    if now.folder != agent.folder {
        return Ok(true);
    }
    let agent = &now;
    // A session made by an older version, or before its project gained a forge or a tracker,
    // starts on the tools its role has now: a new process is a new connection, which lists
    // them.
    let refreshed = mcp::refresh(daemon, agent);
    let agent = refreshed.as_ref().unwrap_or(agent);
    let launch = match providers::launch(provider, &daemon.paths, agent) {
        Ok(launch) => launch,
        // A bot has no Resume: it waits with that line, and keeps what waits for it.
        Err(why) if turn_failures::is_login(&why) && crate::bots::is_bot(daemon, &agent.id) => {
            turns.queued.clear();
            let _ = daemon.write(|store| Ok(((), store.give_back(&agent.id)?)));
            // The one it was to leave is gone: what keeps it from the other is what to put right.
            let next = daemon.read(|store| store.next(&agent.id)).ok();
            let why = next
                .flatten()
                .and_then(|next| {
                    crate::accounts::cannot_run(&daemon.paths, &agent.provider, &next.account)
                })
                .unwrap_or(why)
                .replace(crate::accounts::START_AGAIN, "then write to it");
            let event = ("agent.released", json!({"reason": "failed"}));
            change(daemon, &agent.id, AgentState::Idle, Some(why), Some(event));
            return Ok(true);
        }
        Err(why) => return Err(why),
    };
    // A token of this process's own, which revokes the last one.
    let grant = mcp::grant_of(daemon, agent)?;
    let token = mcp::mint(daemon, grant, provider)?;
    if let Some(woke) = turns.queued.pop_front()
        && let Some(woke) = started_with(daemon, agent, woke)
    {
        turns.queued.push_front(woke);
    }
    let mut command = Command::new(&launch.program);
    // The daemon's environment, less what the agent has no business with; what Flottille sets
    // comes after, so that it is not among the removed.
    for (name, _) in std::env::vars_os() {
        if name.to_str().is_some_and(provider.withheld) {
            command.env_remove(name);
        }
    }
    command
        .envs(launch.env.iter().map(|(name, value)| (name, value)))
        .args(&launch.args)
        .current_dir(&launch.folder)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        // Its own process group: the agent, what it runs (the bridge's `claude`) and their
        // children go together.
        .process_group(0)
        .kill_on_drop(true);
    let spawned = crate::children::spawn(&mut command)
        .map_err(|e| format!("cannot start {}: {e}", launch.program.display()))
        .and_then(|child| match child.id() {
            Some(pid) => Ok((child, pid)),
            None => Err("the agent's process ended at once".to_owned()),
        });
    let (mut child, pid) = match spawned {
        Ok(spawned) => spawned,
        Err(reason) => {
            mcp::revoke(daemon, &agent.id);
            return Err(reason);
        }
    };
    if let Some(started) = start_time(pid) {
        let process = (started, agent.id.clone());
        daemon.agents.processes.lock().unwrap().insert(pid, process);
        let _ = daemon
            .read(|store| store.add_process(pid, started, &agent.id, crate::children::boot()));
    }
    // What Flottille set (a password) is masked too, wherever the agent would say it.
    let env: BTreeMap<OsString, OsString> = std::env::vars_os()
        .chain(launch.env.iter().cloned())
        .collect();
    if let Some(stderr) = child.stderr.take() {
        tokio::spawn(log_stderr(agent.id.clone(), stderr, env.clone()));
    }

    let recorder = Arc::new(Recorder {
        daemon: daemon.clone(),
        agent: agent.id.clone(),
        provider,
        account: crate::accounts::of(agent),
        pid,
        speech: Speech::new(Secrets::new(&env, &[])),
        env,
        started_at: Mutex::new(None),
        checks: Mutex::new(Vec::new()),
        read_at_end: Arc::default(),
        showing: Mutex::new(None),
    });
    let events = recorder.clone();
    let server = acp::Server {
        url: daemon.mcp.url.clone(),
        token,
    };
    let exit = acp::session(
        agent,
        provider,
        &mut child,
        events,
        orders,
        turns,
        idle_release(),
        server,
        launch.server,
        launch.watch,
        &launch.folder,
    )
    .await;
    recorder.said();
    if !matches!(exit, Ok(Exit::Died(_) | Exit::Replace(_))) {
        mcp::revoke(daemon, &agent.id);
    }
    daemon.waiting_provider.lock().unwrap().remove(&agent.id);
    let goes_on = match exit {
        Ok(Exit::Released) => {
            stop(&mut child, pid).await;
            change(
                daemon,
                &agent.id,
                AgentState::Idle,
                None,
                Some(("agent.released", json!({"reason": "idle"}))),
            );
            Ok(true)
        }
        Ok(Exit::Reload) => {
            stop(&mut child, pid).await;
            change(
                daemon,
                &agent.id,
                AgentState::Idle,
                None,
                Some(("agent.released", json!({"reason": "reload"}))),
            );
            Ok(true)
        }
        // Not an end: the session stays, its process goes as after an idle release, and the
        // state line says why until the next prompt starts it again.
        Ok(Exit::TurnFailed(said)) => {
            let account = crate::accounts::of(agent);
            let said = crate::accounts::expired(&daemon.paths, provider, &account, said);
            stop(&mut child, pid).await;
            // A prompt the session never took (a login refused when it opened) waits for the
            // user with the line: queued, the loop would start the process for it at once.
            if !turns.queued.is_empty() {
                turns.queued.clear();
                let _ = daemon.write(|store| Ok(((), store.give_back(&agent.id)?)));
            }
            change(
                daemon,
                &agent.id,
                AgentState::Idle,
                Some(said.clone()),
                Some(("agent.released", json!({"reason": "failed"}))),
            );
            // Told not to write: nothing it sends starts the child until the user acts.
            tree::tell_parent(
                daemon,
                agent,
                "child-idle",
                &format!(
                    "cannot work until the user signs in again ({said}). Do not write to it until \
                     then: what you send waits, and goes once the user writes to your tree's root."
                ),
                approval::BETWEEN_TURNS,
            );
            Ok(true)
        }
        Ok(Exit::Stopped) => {
            stop(&mut child, pid).await;
            Ok(false)
        }
        Ok(Exit::Died(status)) => {
            // The agent is gone, not what it started: a `claude` left in the bridge's group would
            // run on as an orphan, with its tools.
            signal_group(pid, libc::SIGKILL);
            mcp::retire(daemon, &agent.id);
            if unopened(daemon, &agent.id) && !crate::bots::is_bot(daemon, &agent.id) {
                turns.queued.clear();
                turns.running = false;
                let code = status.code();
                let how = code.map_or(String::new(), |code| format!(" (exit code {code})"));
                rest_unopened(daemon, &agent.id, &format!("its process died{how}"));
                daemon.agents.processes.lock().unwrap().remove(&pid);
                let _ = daemon.read(|store| store.remove_process(pid));
                (provider.forget_process)(&daemon.paths, pid);
                return Ok(true);
            }
            let ends = || died(daemon, &agent.id, status, turns);
            Ok(crate::subscriptions::telling(daemon, &agent.id, ends).await)
        }
        Ok(Exit::Replace(reason)) => {
            stop(&mut child, pid).await;
            mcp::retire(daemon, &agent.id);
            turns.running = false;
            turns.queued.clear();
            Ok(fresh(daemon, &agent.id, &reason, true, false, None, orders).await)
        }
        // Its loop starts the new session (`next_place`).
        Ok(Exit::ChangeAccount) => {
            stop(&mut child, pid).await;
            mcp::retire(daemon, &agent.id);
            Ok(true)
        }
        Ok(Exit::Unloaded(said)) => {
            stop(&mut child, pid).await;
            mcp::retire(daemon, &agent.id);
            turns.running = false;
            turns.queued.clear();
            let reason = format!("its session is gone ({said})");
            Ok(fresh(daemon, &agent.id, &reason, false, true, None, orders).await)
        }
        Ok(Exit::Compact(compacted)) => {
            stop(&mut child, pid).await;
            mcp::retire(daemon, &agent.id);
            turns.running = false;
            turns.queued.clear();
            Ok(compacted_session(daemon, &agent.id, *compacted))
        }
        Ok(Exit::Breached { session, tool }) => {
            stop(&mut child, pid).await;
            if crate::opencode::breach(&daemon.paths, &session, &tool) {
                // Its row, and where a model is chosen, are read again.
                let said = json!({"name": provider.name, "checking": false});
                let _ = daemon.emit("provider.checking", said);
                Err(format!(
                    "{} ran {tool}, a tool of its own, which its bare mode shuts off: the turn was \
                     ended, and no agent runs on it until it is checked again",
                    provider.title
                ))
            } else {
                Err(format!(
                    "{} ran {tool}, a tool of its own that you accepted: Flottille does not control \
                     it, so the turn was ended, and its session cannot go on",
                    provider.title
                ))
            }
        }
        Err(reason) => {
            stop(&mut child, pid).await;
            Err(reason)
        }
    };
    daemon.agents.processes.lock().unwrap().remove(&pid);
    let _ = daemon.read(|store| store.remove_process(pid));
    (provider.forget_process)(&daemon.paths, pid);
    goes_on
}

/// The process died: published, then the agent goes on in its own session, which the next
/// process loads (`docs/reference/hemera.md` §5 "Replacement"), even when it died loading it: a
/// death says nothing of the session, which a new one would throw away. Whether it goes on.
fn died(daemon: &Arc<Daemon>, id: &str, status: ExitStatus, turns: &mut Turns) -> bool {
    use std::os::unix::process::ExitStatusExt;
    let during_turn = std::mem::replace(&mut turns.running, false);
    turns.queued.clear();
    if during_turn {
        record(
            daemon,
            id,
            "agent.turn_ended",
            json!({"stop_reason": "interrupted", "usage": null}),
            false,
        );
    }
    let how = match (status.code(), status.signal()) {
        (Some(code), _) => format!(" (exit code {code})"),
        (_, Some(signal)) => format!(" (signal {signal})"),
        _ => String::new(),
    };
    let reason = format!("its process died{how}");
    record(
        daemon,
        id,
        "agent.died",
        json!({"code": status.code(), "signal": status.signal(), "during_turn": during_turn}),
        false,
    );
    // A bot asked for its checkpoint: its compaction failed, and it comes back as it was.
    crate::compaction::bot::died(daemon, id, &reason);
    // A session its bot stops, asked for its handoff: it leaves none, and ends (#2077).
    if crate::bot_handoff::died(daemon, id, &reason) {
        return false;
    }
    // Asked for its handoff: the new session starts without it, as a compacted one does.
    if let Some(compacted) = crate::compaction::handoff_failed(
        daemon,
        id,
        &format!("{reason} while it wrote its summary"),
    ) {
        return compacted_session(daemon, id, compacted);
    }
    revive(daemon, id, &how, during_turn)
}

/// Whether the agent went past the limit of new starts (`REPLACEMENTS_MAX` in
/// `REPLACEMENT_WINDOW_MS`), its tree failed when it did.
fn keeps_failing(daemon: &Arc<Daemon>, id: &str, reason: &str) -> bool {
    let since = now_ms().saturating_sub(REPLACEMENT_WINDOW_MS);
    let replaced = daemon
        .read(|store| store.replacements_since(id, since))
        .unwrap_or(0);
    if replaced < REPLACEMENTS_MAX {
        return false;
    }
    tree::fail_tree(
        daemon,
        id,
        &format!("it keeps failing: {reason}, after {replaced} new starts in 30 minutes"),
    );
    true
}

/// The agent's process died (`how`, its code or signal): it goes on in its own session, as after
/// a restart of Flottille. Counted against the limit of new starts; what its cut turn was given is
/// taken as sent, and the agent is told its turn was cut and given it again (`cut_turn`); its
/// parent is told. Whether it goes on.
fn revive(daemon: &Arc<Daemon>, id: &str, how: &str, cut: bool) -> bool {
    let reason = format!("its process died{how}");
    // What no turn began with waits again, before the agent may fail: a bot's wakes stay so.
    if !cut {
        let _ = daemon.write(|store| Ok(((), store.give_back(id)?)));
    }
    if keeps_failing(daemon, id, &reason) {
        return false;
    }
    let Ok(Some(agent)) = daemon.read(|store| store.agent(id)) else {
        return false;
    };
    if agent.state.is_final() {
        return false;
    }
    let _ = daemon.write(|store| {
        store.count_new_start(id, &reason)?;
        Ok(((), None::<flottille_core::protocol::Event>))
    });
    if cut {
        let _ = daemon.read(|store| store.deliveries_taken(id));
    }
    change(
        daemon,
        id,
        AgentState::Idle,
        None,
        Some(("agent.released", json!({"reason": "died"}))),
    );
    if !cut {
        return true;
    }
    crate::cut_turn::take_up(daemon, &agent, &format!("Your process died{how}"));
    tree::tell_parent(
        daemon,
        &agent,
        "child-replaced",
        &format!("its process stopped{how} during a turn; it goes on in its session."),
        approval::BETWEEN_TURNS,
    );
    true
}

/// Whether the agent has ended or failed: nothing it asked for starts any more.
pub(crate) fn has_ended(daemon: &Daemon, id: &str) -> bool {
    daemon
        .read(|store| store.agent(id))
        .ok()
        .flatten()
        .is_some_and(|agent| agent.state.is_final())
}

/// A new session replaces the agent's (`docs/reference/hemera.md` §5 "Replacement"): its own
/// could not be loaded, or it was stuck (`reason`). It starts from its first message, a summary
/// of its conversation when a compactor is set, and its latest messages word for word; its parent
/// is told when `tell` (a stuck agent's was told already). A bot's starts from its last
/// checkpoint and the user's most recent messages, unseen, as after its compaction. Past the limit of
/// new starts, when `counted`, it fails instead. Somewhere else (`to`) when that is what changes, the
/// secrets of its place masked in what is given there. Whether it goes on.
#[allow(clippy::too_many_arguments)]
async fn fresh(
    daemon: &Arc<Daemon>,
    id: &str,
    reason: &str,
    counted: bool,
    tell: bool,
    to: Option<&To<'_>>,
    orders: &mut mpsc::UnboundedReceiver<Order>,
) -> bool {
    let reason = secrets::mask(reason, &std::env::vars_os().collect());
    let failing = || counted && keeps_failing(daemon, id, &reason);
    if crate::subscriptions::telling(daemon, id, failing).await {
        let _ = daemon.write(|store| Ok(((), store.give_back(id)?)));
        return false;
    }
    // A bot has its own way back, quiet, from its checkpoint: never a session's compactor.
    if crate::bots::is_bot(daemon, id) {
        let kept = crate::compaction::settings(daemon)
            .map(|settings| crate::compaction::kept_now(daemon, id, &settings))
            .unwrap_or(crate::compaction::KEPT);
        let resume = crate::compaction::bot::fresh_body(daemon, id, &reason, kept);
        // Its digest built again, as of now, as at its compaction: it starts with what it noted
        // since (`docs/memory.md`, "A bot's memory").
        let digest = match crate::bots::of_record(daemon, id) {
            Some(bot) => crate::memory::digest::of_bot(daemon, &bot).await,
            None => None,
        };
        let renewed = renew(
            daemon,
            id,
            &reason,
            counted,
            None,
            resume,
            true,
            digest.as_deref(),
            to,
        );
        return !matches!(renewed, Renewed::Gone);
    }
    let Some(compacted) = summarised(daemon, id, to, orders).await else {
        return false;
    };
    // The summary may take minutes: an account signed out meanwhile starts nothing.
    if let Some(to) = to
        && still_chosen(daemon, id, to.to.next)
        && let Ok(Some(agent)) = daemon.read(|store| store.agent(id))
        && let Err(why) = crate::places::startable(daemon, &agent, to.to.next).await
    {
        if compacted.is_some() {
            let why = match still_chosen(daemon, id, to.to.next) {
                true => why.clone(),
                false => chosen_since(daemon, id),
            };
            crate::compaction::unused(daemon, id, &why);
        }
        hold_change(daemon, &agent, to.to.next, &why);
        return true;
    }
    let summary = compacted.as_ref().and_then(|c| c.summary.as_deref());
    let kept = crate::compaction::settings(daemon)
        .map(|settings| crate::compaction::kept_now(daemon, id, &settings))
        .unwrap_or(crate::compaction::KEPT);
    // Read before the new session starts: what the old one said is what is kept.
    let (mut resume, summed) = crate::compaction::fresh_body(daemon, id, &reason, summary, kept);
    if to.is_some() {
        resume.push_str(&crate::compaction::questions_open(daemon, id));
    }
    let told = tell.then(|| {
        let from = match summed {
            true => "its first message, a summary of its conversation and its latest messages",
            false => "its first message and its latest messages",
        };
        format!("its session was replaced: {reason}. A new session starts from {from}.")
    });
    let renewed = renew(
        daemon,
        id,
        &reason,
        counted,
        told.as_deref(),
        resume.clone(),
        false,
        None,
        to,
    );
    if let Some(compacted) = &compacted {
        match renewed {
            Renewed::New => crate::compaction::renewed(daemon, id, compacted, &resume),
            Renewed::Kept => crate::compaction::unused(daemon, id, &chosen_since(daemon, id)),
            Renewed::Gone => crate::compaction::over(daemon, id),
        }
    }
    !matches!(renewed, Renewed::Gone)
}

/// Why the summary written for a change of account is not used: what the user chose since.
fn chosen_since(daemon: &Daemon, id: &str) -> String {
    let next = daemon.read(|store| store.next(id)).ok().flatten();
    let agent = daemon.read(|store| store.agent(id)).ok().flatten();
    let Some(agent) = agent else {
        return "it is gone".to_owned();
    };
    let own = crate::accounts::of(&agent);
    match next {
        None => format!(
            "you stayed on {}",
            crate::quota::account_said(&agent.provider, &own)
        ),
        Some(next) => {
            let provider = next.provider.as_deref().unwrap_or(&agent.provider);
            let on = crate::quota::account_said(provider, &next.account);
            format!("you chose {on} meanwhile")
        }
    }
}

/// Where a new session is started, and what masks all it starts from: the secrets of the agent's
/// place too.
struct To<'a> {
    to: Move<'a>,
    masks: mcp::Masks,
    /// Back to the session it had there, which is kept: it is given what waits, and nothing it knows.
    back: bool,
}

/// What came of [`renew`].
enum Renewed {
    New,
    /// The user chose another account meanwhile, which the agent's loop looks at again: its session
    /// is the one it had.
    Kept,
    /// It ended, or could not be written.
    Gone,
}

/// The summary of the agent's conversation for its new session, when a compactor is set: the
/// compaction's under way, or one of its own, said as a compaction; written where the agent goes
/// (`to`) when the compactor's own account is at its usage limit. None inside when there is no
/// compactor or it failed; None when the agent is stopped meanwhile.
async fn summarised(
    daemon: &Arc<Daemon>,
    id: &str,
    to: Option<&To<'_>>,
    orders: &mut mpsc::UnboundedReceiver<Order>,
) -> Option<Option<crate::compaction::Compacted>> {
    let set = crate::compaction::settings(daemon).is_ok_and(|s| s.compactor.is_some());
    // The last summary holds it all already, or its session does: none is asked for.
    if !set
        || to.is_some_and(|to| to.back)
        || !(crate::compaction::running(daemon, id) || crate::compaction::has_news(daemon, id))
    {
        return Some(None);
    }
    // Never two compactor calls: one at work already sends its summary as an order.
    let waits = crate::compaction::take_over(daemon, id);
    let summary = async {
        match waits {
            true => std::future::pending().await,
            false => {
                let to = to.map(|to| (to.to.next, &to.masks));
                crate::compaction::summary(daemon, id, to).await
            }
        }
    };
    tokio::pin!(summary);
    // The compactor may take minutes: the agent can still be stopped.
    loop {
        tokio::select! {
            summary = &mut summary => return Some(summary),
            order = orders.recv() => match order {
                None | Some(Order::Stop) => {
                    crate::compaction::over(daemon, id);
                    return None;
                }
                Some(Order::Cancel(answer)) => {
                    let _ = answer.send(false);
                }
                Some(Order::Compact(compacted)) if waits => return Some(Some(*compacted)),
                // The compaction under way failed, which it said.
                Some(Order::Ring) if waits && !crate::compaction::running(daemon, id) => {
                    return Some(None);
                }
                // The user chose otherwise: the summary would be for nothing.
                Some(Order::Ring)
                    if to.is_some_and(|to| !still_chosen(daemon, id, to.to.next)) =>
                {
                    crate::compaction::unused(daemon, id, &chosen_since(daemon, id));
                    return Some(None);
                }
                Some(Order::Compact(_) | Order::Ring | Order::Release | Order::Replace(_) | Order::Cut(_) | Order::CutFor(_)) => {}
            },
        }
    }
}

/// The agent's conversation was summarised (`compaction`): its session is let go and a new one,
/// not counted as a replacement nor told to its parent, goes on from its brief, the summary and
/// its latest messages. Whether it goes on.
fn compacted_session(
    daemon: &Arc<Daemon>,
    id: &str,
    compacted: crate::compaction::Compacted,
) -> bool {
    let kept = crate::compaction::settings(daemon)
        .map(|settings| crate::compaction::kept_now(daemon, id, &settings))
        .unwrap_or(crate::compaction::KEPT);
    // Read before the new session starts: what the old one said is what is kept.
    let (resume, after) = crate::compaction::resumed(daemon, id, &compacted, kept);
    let renewed = renew(
        daemon,
        id,
        "its conversation was compacted",
        false,
        None,
        resume,
        true,
        compacted.digest.as_deref(),
        None,
    );
    let goes_on = !matches!(renewed, Renewed::Gone);
    if goes_on {
        let mut data = json!({"by": "flottille", "before": compacted.before, "after": after,
            "summary": compacted.summary,
            "source": if compacted.by_agent { "agent" } else { "compactor" }});
        if compacted.summary.is_none() {
            data["missing"] = true.into();
        }
        // A bot's compaction is never shown (`docs/bots.md`, "Its compaction").
        if crate::bots::is_bot(daemon, id) {
            data["source"] = "bot".into();
            data["quiet"] = true.into();
        }
        crate::compaction::over(daemon, id);
        record(daemon, id, "agent.compacted", data, false);
    }
    crate::compaction::finish(daemon, id);
    goes_on
}

/// The id of a delivery a new session is given again, marked as a replay when a compaction
/// started it.
fn replayed(id: String, compacted: bool) -> String {
    match compacted {
        true => flottille_core::prompt::replay_id(&id),
        false => id,
    }
}

/// A new session replaces the agent's: what its last turn did not take is given back, its first
/// message is delivered again and `resume` after it, and its parent is told `told`. `replay`
/// marks what is sent again as no news to the conversation (a compaction's). Somewhere else (`to`)
/// when that is what changes: what the limit of the old account refused is given again, all of it is
/// masked, and its open questions stay open. All of it but its parent's
/// news is one write: a daemon killed leaves the old session or the new one whole.
#[allow(clippy::too_many_arguments)]
fn renew(
    daemon: &Arc<Daemon>,
    id: &str,
    reason: &str,
    counted: bool,
    told: Option<&str>,
    resume: String,
    replay: bool,
    digest: Option<&str>,
    to: Option<&To<'_>>,
) -> Renewed {
    let reason = secrets::mask(reason, &std::env::vars_os().collect());
    let Ok(Some(before)) = daemon.read(|store| store.agent(id)) else {
        return Renewed::Gone;
    };
    // The session it had, with its provider and the account it ran on.
    let replaced = providers::of(&before)
        .ok()
        .zip(before.native_id.clone())
        .map(|(provider, native)| (provider, crate::accounts::of(&before), native));
    let former = daemon.read(|store| store.former(id)).ok().flatten();
    // A bot's compaction loses nothing that waits: its new session waits on its questions. Nor does
    // a change of account, which nothing of the agent's asked.
    let keeps = to.is_some() || replay && crate::bots::is_bot(daemon, id);
    // The new session gets one brief and one word on why: those its old sessions were given, or
    // were still to be given, go.
    let superseded = [
        format!("brief-{id}-"),
        format!("{}-{id}-", crate::memory::digest::KIND),
        format!("resume-{id}-"),
        format!("{}-{id}-", crate::compaction::HANDOFF_KIND),
        format!("{}-{id}-", crate::compaction::bot::KIND),
        // The wait for its reset is over with the account that had it.
        format!("quota-{id}-"),
    ];
    let superseded: Vec<&str> = superseded[..if to.is_some() { 6 } else { 5 }]
        .iter()
        .map(String::as_str)
        .collect();
    let epoch = before.epoch + 1;
    let mut given = Vec::new();
    let mut give = |kind: &str, id: String, text: &str, images: Vec<String>| {
        given.push(deliveries::delivery_of(
            &before.id,
            kind,
            Some(id),
            &crate::commands::Message::plain(text),
            approval::BETWEEN_TURNS,
            images,
        ));
    };
    // The digest it was given at its start, the same: no session is told of later entries. A
    // bot's is built again (`digest`).
    let digest = match digest {
        Some(fresh) => Some(fresh.to_owned()),
        None => daemon
            .read(|store| store.delivery(&crate::memory::digest::id_of(id)))
            .ok()
            .flatten()
            .map(|digest| digest.body),
    };
    // The session it goes back to knows all of it.
    let back = to.is_some_and(|to| to.back);
    if let Some(digest) = digest.filter(|_| !back) {
        let kind = crate::memory::digest::KIND;
        let id = replayed(format!("{kind}-{id}-{epoch}"), replay);
        give(kind, id, &digest, Vec::new());
    }
    if before.brief.is_some() && !back {
        let (kind, brief) = crate::tree::first_message(daemon, &before);
        // The pictures of the user's first message are given again with it: their files stay
        // in the agent's folder as long as the agent does.
        let images = daemon
            .read(|store| store.delivery(&format!("brief-{id}-0")))
            .ok()
            .flatten()
            .map(|first| first.images)
            .unwrap_or_default();
        let id = replayed(format!("brief-{id}-{epoch}"), replay);
        give(kind, id, &brief, images);
    }
    if !back {
        let id_of_it = replayed(format!("resume-{id}-{epoch}"), replay);
        give("resume", id_of_it, &resume, Vec::new());
    }
    if let Some(to) = to {
        given.extend(crate::cut_turn::left_behind(daemon, &before, epoch));
        for delivery in &mut given {
            delivery.body = to.masks.text(&delivery.body);
        }
    }
    let renewed = daemon.write_all(|store| {
        store.renew_agent(&Renewal {
            agent: id,
            reason: &reason,
            counted,
            keeps_questions: keeps,
            to: to.map(|to| &to.to),
            back,
            superseded: &superseded,
            given: &given,
        })
    });
    let agent = match renewed {
        Ok(agent) if agent.state.is_final() => return Renewed::Gone,
        // Another account was chosen meanwhile, which its loop looks at again.
        Ok(agent) if agent.epoch != epoch => return Renewed::Kept,
        Ok(agent) => agent,
        Err(error) => {
            eprintln!("flottille daemon: agent {id}: {error}");
            return Renewed::Gone;
        }
    };
    if before.waiting_on_answer && !keeps {
        crate::tree::answered(daemon, id, "replaced");
    }
    // The new session has seen no page of any file: what the old one was shown is not before it.
    daemon.mcp.kept.compacted(id);
    // Nor holds anything of the old one's context but, after a compaction, its summary.
    crate::filled::started_again(daemon, id, if replay { resume.len() } else { 0 });
    // No process runs here: the old session is over, and nothing will load it.
    // Somewhere else, it is kept until the new one was told (`forget_former`): what is neither kept nor
    // its own again goes.
    let kept = daemon.read(|store| store.former(id)).ok().flatten();
    let kept = kept.and_then(|former| former.native_id);
    let old = former.and_then(|former| {
        let provider = providers::get(&former.provider)?;
        let account = crate::accounts::of_former(&former);
        Some((provider, account, former.native_id?))
    });
    for (provider, account, native) in replaced.into_iter().chain(old) {
        if Some(&native) != kept.as_ref() && Some(&native) != agent.native_id.as_ref() {
            (provider.forget_session)(&daemon.paths, Some(&account), &native);
        }
    }
    deliveries::ring(daemon, id);
    if let Some(told) = told {
        tree::tell_parent(
            daemon,
            &agent,
            "child-replaced",
            told,
            approval::BETWEEN_TURNS,
        );
    }
    Renewed::New
}

/// The session the agent had before its last change goes, the new one having been told what came
/// before, or the agent ended.
fn forget_former(daemon: &Daemon, id: &str) {
    let Ok(Some(former)) = daemon.write(|store| Ok((store.take_former(id)?, None))) else {
        return;
    };
    let Some(provider) = providers::get(&former.provider) else {
        return;
    };
    if let Some(native) = &former.native_id {
        (provider.forget_session)(&daemon.paths, former.account_there(), native);
    }
    let now = daemon.read(|store| store.agent(id)).ok().flatten();
    if now.is_some_and(|agent| agent.provider != former.provider) {
        (provider.forget_agent)(&daemon.paths, id);
    }
}

/// Whether the session of the agent's last change of account has never opened: nothing of the agent
/// ends for a start that fails, whether it had a session before or not.
fn unopened(daemon: &Daemon, id: &str) -> bool {
    daemon.read(|store| store.unopened(id)).unwrap_or(false)
}

/// The agent did not start where the user had it go, for `why`: it is at rest, its line says it, what
/// waited is kept, and it starts again once the user writes to it or has it go on elsewhere.
fn rest_unopened(daemon: &Arc<Daemon>, id: &str, why: &str) {
    let _ = daemon.write(|store| Ok(((), store.give_back(id)?)));
    let Ok(Some(agent)) = daemon.read(|store| store.agent(id)) else {
        return;
    };
    if agent.state.is_final() {
        return;
    }
    let own = crate::accounts::of(&agent);
    let on = crate::quota::account_said(&agent.provider, &own);
    let why = secrets::mask(why, &std::env::vars_os().collect());
    let said = format!("{NOT_STARTED}{on}: {why}");
    let event = ("agent.released", json!({"reason": "failed"}));
    change(
        daemon,
        id,
        AgentState::Idle,
        Some(said.clone()),
        Some(event),
    );
    crate::subscriptions::wake_pilots(
        daemon,
        &agent,
        "cannot work: it did not start where the user had it go on.",
        &format!("{said}. What you send it waits until the user writes to it or chooses again."),
    );
}

/// The agent failed: it and its tree end, and its parent is told.
fn fail(daemon: &Arc<Daemon>, id: &str, reason: &str) {
    let _ = daemon.write(|store| Ok(((), store.give_back(id)?)));
    tree::fail_tree(daemon, id, reason);
}

/// Changes the agent's state, with its event when one is given.
pub fn change(
    daemon: &Daemon,
    id: &str,
    state: AgentState,
    reason: Option<String>,
    event: Option<(&str, Value)>,
) {
    let result = daemon.write(|store| {
        let event = event.map(|(name, mut data)| {
            data["agent"] = id.into();
            crate::compaction::hush(daemon, id, &mut data);
            (name, data)
        });
        let (_, event) = store.change_agent(
            id,
            AgentChange {
                state: Some(state),
                state_reason: reason,
                ..AgentChange::default()
            },
            event,
        )?;
        Ok(((), event))
    });
    if let Err(error) = result {
        eprintln!("flottille daemon: agent {id}: {error}");
    }
    if state.is_final() {
        daemon.mcp.kept.ended(id);
    }
}

pub fn record(daemon: &Daemon, id: &str, name: &str, mut data: Value, activity: bool) {
    data["agent"] = id.into();
    crate::compaction::hush(daemon, id, &mut data);
    if let Err(error) = daemon.write(|store| {
        let event = store.append_agent_event(id, name, data, activity)?;
        Ok(((), Some(event)))
    }) {
        eprintln!("flottille daemon: agent {id}: {error}");
    }
}

/// What the session loop reports, written to the store and the event stream.
struct Recorder {
    daemon: Arc<Daemon>,
    agent: String,
    provider: &'static Provider,
    /// The account its process runs on.
    account: String,
    pid: u32,
    /// Secrets of the daemon's environment are masked out of what the agent says and does.
    env: BTreeMap<OsString, OsString>,
    /// What the agent is saying, held back until it is settled.
    speech: Speech,
    /// When the turn under way started.
    started_at: Mutex<Option<u64>>,
    /// The checks of the pictures of its messages still running.
    checks: Mutex<Vec<tokio::task::JoinHandle<()>>>,
    /// The secrets that mask what the end of the turn tells its lead, read as it ends (`settle`).
    read_at_end: Arc<Mutex<Option<crate::mcp::Arrived>>>,
    /// What the agent was shown of its files once the turn under way is taken.
    showing: Mutex<Option<attached::Given>>,
}

/// Events of the session that say nothing of the conversation: they may come between two pieces
/// of one message without ending it.
const BOOKKEEPING: [&str; 4] = [
    "agent.usage",
    "agent.mode_changed",
    "agent.options_changed",
    "agent.provider_wait",
];

/// Events that stream a text in pieces: a secret their pieces split is whole only in the text.
const STREAMED: [&str; 3] = ["agent.message", "agent.thought", "agent.user_message"];

/// What the agent says, thinks or is told, in pieces, masked whole before it is recorded.
struct Speech {
    /// The secret values of the daemon's environment, found once for every piece.
    secrets: Secrets,
    /// The text being streamed, while it is.
    saying: Mutex<Option<Saying>>,
}

/// A text still streaming: its event, its message id when its source gives one, its last part,
/// held back until it is settled (`Secrets::settled`), the bookkeeping kept after it, and what of
/// it was recorded, masked: the pictures of a message are found in it once it ends.
struct Saying {
    name: &'static str,
    id: Option<String>,
    held: String,
    after: Vec<(String, Value, bool)>,
    recorded: String,
}

/// Where `Speech` records an event: its name, its data and whether it is activity.
type Record<'a> = &'a mut dyn FnMut(&str, Value, bool);

impl Speech {
    fn new(secrets: Secrets) -> Self {
        Speech {
            secrets,
            saying: Mutex::new(None),
        }
    }

    /// The text being streamed. A panic while one piece was handled leaves the held text as it
    /// was: the pieces after it are still kept, masked, rather than each panicking in turn.
    fn saying(&self) -> MutexGuard<'_, Option<Saying>> {
        self.saying.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// A piece of the `name` text. What of it is settled is recorded, masked, and the rest held
    /// back until the next piece or its end; a piece of another text ends the one being streamed:
    /// the message it ended, as it was recorded.
    fn say(&self, name: &'static str, data: &Value, record: Record) -> Option<String> {
        let mut saying = self.saying();
        let id = data["message_id"].as_str().map(str::to_owned);
        let mut ended = None;
        if saying
            .as_ref()
            .is_some_and(|said| said.name != name || said.id != id)
        {
            ended = self.end(saying.take(), record);
        }
        let said = saying.get_or_insert(Saying {
            name,
            id,
            held: String::new(),
            after: Vec::new(),
            recorded: String::new(),
        });
        let piece = data["text"].as_str().unwrap_or_default();
        said.held.push_str(&acp::cut(piece, &self.secrets));
        let settled: String = said
            .held
            .drain(..self.secrets.settled(&said.held))
            .collect();
        let recorded = self.record_said(name, said.id.as_deref(), &settled, record);
        said.recorded.push_str(&recorded);
        ended
    }

    /// Keeps a bookkeeping event after the text being streamed, which stays one; gives it back
    /// when none is.
    fn keep(&self, name: &str, data: Value, activity: bool) -> Result<(), Value> {
        match self.saying().as_mut() {
            Some(said) => {
                said.after.push((name.to_owned(), data, activity));
                Ok(())
            }
            None => Err(data),
        }
    }

    /// The text being streamed is over: what was held back is recorded. The message it ended, as
    /// it was recorded.
    fn said(&self, record: Record) -> Option<String> {
        let mut saying = self.saying();
        self.end(saying.take(), record)
    }

    fn end(&self, saying: Option<Saying>, record: Record) -> Option<String> {
        let mut said = saying?;
        let last = self.record_said(said.name, said.id.as_deref(), &said.held, record);
        said.recorded.push_str(&last);
        for (name, data, activity) in said.after {
            record(&name, data, activity);
        }
        (said.name == "agent.message").then_some(said.recorded)
    }

    /// Records `text` of the `name` text `id`, masked, in pieces no line of a reader cuts: the
    /// text recorded.
    fn record_said(&self, name: &str, id: Option<&str>, text: &str, record: Record) -> String {
        let masked = self.secrets.mask(text);
        for piece in secrets::pieces(&masked, tree::LINE_CHARS) {
            let mut data = json!({"text": piece, "replay": false});
            if let Some(id) = id {
                data["message_id"] = self.secrets.mask(id).into();
            }
            record(name, data, true);
        }
        masked
    }
}

/// A piece the session handled after its end (a process that died as it spoke) is kept too.
impl Drop for Recorder {
    fn drop(&mut self) {
        self.said();
    }
}

impl Recorder {
    /// What its session offers is kept for the provider's active account alone: each account has its
    /// own.
    fn learn(&self, options: &Value, fresh: bool, own_effort: bool) {
        let active = crate::accounts::active(&self.daemon.paths, self.provider.name);
        if self.account.is_empty() || active.is_ok_and(|active| active == self.account) {
            providers::learn(&self.daemon, self.provider, options, fresh, own_effort);
        }
    }

    fn record(&self, name: &str, mut data: Value, activity: bool) {
        data["agent"] = self.agent.as_str().into();
        self.daemon.say(&self.agent, name, data, activity);
    }

    /// The model the agent's process runs, as it reported it at its start.
    fn model(&self) -> Option<String> {
        self.daemon
            .read(|store| store.agent(&self.agent))
            .ok()??
            .taken
            .model
    }

    /// The context window of the agent's last usage report, when it was said of `model`: another
    /// model has a window of its own.
    fn known_window(&self, model: &Option<String>) -> Option<u64> {
        let last = self
            .daemon
            .read(|store| store.last_agent_events(&self.agent, "agent.usage", 1))
            .ok()?
            .into_iter()
            .next()?;
        let said_of = last.data["model"].as_str();
        (said_of == model.as_deref())
            .then(|| last.data["size"].as_u64())
            .flatten()
    }

    /// What the turn used, one row per model, before its end is told: a model the agent did not
    /// name is the one it had taken.
    fn record_usage(&self, stop_reason: &str, used: Vec<Used>) {
        let ended_at = now_ms();
        let started_at = self.started_at.lock().unwrap().take().unwrap_or(ended_at);
        let Ok(Some(agent)) = self.daemon.read(|store| store.agent(&self.agent)) else {
            return;
        };
        let session = tree::root_of(&self.daemon, &agent.id);
        // What the agent's turns are for comes from what launched it (`docs/usage.md`).
        let (purpose, review) = match agent.role == roles::BOT.name {
            true => (flottille_core::usage::Purpose::Bot, None),
            false => crate::extensions::purpose(&self.daemon, &agent)
                .unwrap_or((flottille_core::usage::Purpose::Session, None)),
        };
        // What it took, else what was chosen, as `providers::runs_on` says it.
        let effort = agent
            .taken
            .effort
            .clone()
            .or_else(|| agent.chosen.effort.clone())
            .unwrap_or_default();
        let mut tuning = crate::results::tuning(&self.daemon.paths, &agent.provider);
        // The turns of an agent given a digest of the memory say so (`docs/memory.md`, "What it
        // costs").
        let digest = crate::memory::digest::id_of(&agent.id);
        if self
            .daemon
            .read(|store| store.delivery(&digest))
            .is_ok_and(|found| found.is_some())
        {
            tuning = flottille_core::usage::tuning(
                tuning.split(',').chain([crate::memory::digest::KIND]),
            );
        }
        let (bot, bot_name) = crate::usage::bot_of(&self.daemon, &agent.id);
        let output = used.iter().filter_map(|used| used.output).sum();
        let filled = crate::filled::turn_ended(&self.daemon, &agent, output);
        let rows: Vec<TurnUsage> = used
            .into_iter()
            .map(|used| TurnUsage {
                agent: agent.id.clone(),
                title: agent.title.clone(),
                session: session.clone(),
                project: agent.project.clone(),
                workspace: agent.workspace.clone(),
                provider: agent.provider.clone(),
                role: agent.role.clone(),
                started_at,
                ended_at,
                stop_reason: stop_reason.to_owned(),
                used: Used {
                    model: used.model.or_else(|| agent.taken.model.clone()),
                    ..used
                },
                tuning: tuning.clone(),
                effort: Some(effort.clone()),
                purpose: Some(purpose.as_str().to_owned()),
                review: review.clone(),
                filled: Some(filled),
                account: Some(crate::accounts::of(&agent)),
                bot: bot.clone(),
                bot_name: bot_name.clone(),
            })
            .collect();
        if let Err(error) = self
            .daemon
            .write(|store| Ok((store.record_turn_usage(&rows)?, None)))
        {
            eprintln!(
                "flottille daemon: agent {}: recording its usage: {error}",
                self.agent
            );
        }
    }

    /// The text the agent was streaming is over: what was held back is recorded.
    fn said(&self) {
        let ended = self
            .speech
            .said(&mut |name, data, activity| self.record(name, data, activity));
        self.pictures(ended);
    }

    /// The pictures and the paths written in the message the agent ended are checked on a
    /// blocking thread, never on the worker that reads the agent nor under the lock of its
    /// speech, and said once checked (`crate::show::pictures`, `crate::show::paths`); the turn's
    /// end waits for them (`settle`).
    fn pictures(&self, ended: Option<String>) {
        let Some(text) = ended.filter(|text| text.contains("![") || text.contains(['/', '~']))
        else {
            return;
        };
        let (daemon, agent) = (self.daemon.clone(), self.agent.clone());
        let check = move || {
            let pictures = if text.contains("![") {
                crate::show::pictures(&daemon, &agent, &text)
            } else {
                Vec::new()
            };
            let pictures = pictures
                .into_iter()
                .map(|data| (crate::show::PICTURE_SHOWN, data));
            let paths = crate::show::paths(&daemon, &agent, &text)
                .into_iter()
                .map(|data| (crate::show::PATH_SHOWN, data));
            for (name, mut data) in pictures.chain(paths).collect::<Vec<_>>() {
                data["agent"] = agent.as_str().into();
                daemon.say(&agent, name, data, false);
            }
        };
        match tokio::runtime::Handle::try_current() {
            Ok(runtime) => self
                .checks
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .push(runtime.spawn_blocking(check)),
            // A session dropped outside the runtime has no worker to spare.
            Err(_) => check(),
        }
    }
}

impl acp::Events for Recorder {
    fn tools(&self) -> Vec<String> {
        match self.daemon.read(|store| store.agent(&self.agent)) {
            Ok(Some(agent)) => agent.tools,
            _ => Vec::new(),
        }
    }

    fn conversation(&self, name: &str, data: Value, activity: bool) {
        // The history a load replays is held already, as it happened: never recorded twice
        // (`docs/reference/hemera.md` §8.7).
        if data["replay"] == true {
            return;
        }
        // Of the provider's account, not of the conversation.
        if name == acp::PROVIDER_LIMITS {
            let account = Some(self.account.as_str());
            providers::limited(&self.daemon, self.provider, account, &data["limits"]);
            return;
        }
        if name == "agent.tool_call" && data["update"] != true {
            crate::quota::called(&self.daemon, &self.agent);
        }
        {
            let mut waiting = self.daemon.waiting_provider.lock().unwrap();
            if name == "agent.provider_wait" {
                waiting.insert(self.agent.clone());
            } else if activity {
                waiting.remove(&self.agent);
            }
        }
        // The provider's API failing: its vendor's status page says whether it has an incident.
        if matches!(name, "agent.provider_wait" | "agent.provider_error") {
            crate::incidents::provider_failed(
                &self.daemon,
                self.provider.name,
                data["message"].as_str().unwrap_or_default(),
            );
        }
        if let Some(&streamed) = STREAMED.iter().find(|&&streamed| streamed == name) {
            let ended = self
                .speech
                .say(streamed, &data, &mut |name, data, activity| {
                    self.record(name, data, activity)
                });
            self.pictures(ended);
            return;
        }
        let mut data = mask(data, &self.env);
        // A process that knows no context window yet (a new one, after a release) says the tokens
        // used alone: the window the agent had at its last report is still its own, unless its
        // model changed since.
        if name == "agent.usage" {
            let model = self.model();
            if data["size"].as_u64().is_none() {
                data["size"] = self.known_window(&model).map_or(Value::Null, Value::from);
            }
            data["model"] = model.into();
        }
        // Bookkeeping between two pieces of a message does not end it: it is kept after the
        // message, which stays one. Anything else the agent does (a tool call, a compaction…)
        // ends it.
        if name == "agent.usage"
            && let Some(used) = data["used"].as_u64()
        {
            crate::compaction::reported(&self.daemon, &self.agent, used, data["size"].as_u64());
        }
        if BOOKKEEPING.contains(&name) {
            match self.speech.keep(name, data, activity) {
                Ok(()) => return,
                Err(not_kept) => data = not_kept,
            }
        } else {
            self.said();
        }
        if name == "agent.compacted" {
            self.daemon.mcp.kept.compacted(&self.agent);
            // The CLI's own compaction: a summary of a size it does not say.
            crate::filled::started_again(&self.daemon, &self.agent, 0);
        }
        if name == "agent.tool_call"
            && data["update"] == false
            && let Some(id) = data["id"].as_str()
        {
            self.daemon
                .mcp
                .kept
                .called(&self.daemon.paths, &self.agent, id);
        }
        self.record(name, data, activity);
        if name == "agent.compacted" {
            tree::compacted(&self.daemon, &self.agent);
        }
    }

    fn pending(&self) -> Option<Choices> {
        let agent = self.daemon.read(|store| store.agent(&self.agent)).ok()??;
        (agent.pending.model.is_some() || agent.pending.effort.is_some()).then_some(agent.pending)
    }

    fn options_set(
        &self,
        settled: Choices,
        changed: Choices,
        taken: Choices,
        options: &Value,
        refused: Vec<String>,
    ) {
        // The efforts the model has now are the provider's to learn again.
        self.learn(options, false, false);
        let offered = options
            .as_array()
            .into_iter()
            .flatten()
            .find(|option| option["category"] == "thought_level")
            .map(providers::values);
        let any = changed.model.is_some() || changed.effort.is_some();
        let result = self.daemon.write(|store| {
            let Some(agent) = store.agent(&self.agent)? else {
                return Ok(((), None));
            };
            // What a later process opens with. An effort chosen earlier that the new model does
            // not offer goes: the process would fail on it.
            let effort = changed.effort.clone().or_else(|| {
                agent
                    .chosen
                    .effort
                    .filter(|chosen| offered.as_ref().is_none_or(|o| o.contains(chosen)))
            });
            // Only what was set goes from the change: a value asked since stays for the next
            // time.
            let left = |waiting: Option<String>, settled: &Option<String>| {
                waiting.filter(|waiting| settled.as_ref() != Some(waiting))
            };
            let pending = Choices {
                model: left(agent.pending.model, &settled.model),
                effort: left(agent.pending.effort, &settled.effort),
                mode: None,
            };
            let event = any.then(|| {
                (
                    "agent.options_taken",
                    json!({"agent": self.agent, "model": taken.model, "effort": taken.effort}),
                )
            });
            let (_, event) = store.change_agent(
                &self.agent,
                AgentChange {
                    chosen: Some(Choices {
                        model: changed.model.clone().or(agent.chosen.model),
                        effort,
                        mode: None,
                    }),
                    taken: any.then_some(taken),
                    pending: Some(pending),
                    ..AgentChange::default()
                },
                event,
            )?;
            Ok(((), event))
        });
        if let Err(error) = result {
            eprintln!("flottille daemon: agent {}: {error}", self.agent);
        }
        for reason in refused {
            record(
                &self.daemon,
                &self.agent,
                "agent.options_refused",
                json!({"reason": reason}),
                false,
            );
        }
    }

    fn effort_dropped(&self) {
        let result = self.daemon.write(|store| {
            let Some(agent) = store.agent(&self.agent)? else {
                return Ok(((), None));
            };
            let (_, event) = store.change_agent(
                &self.agent,
                AgentChange {
                    chosen: Some(Choices {
                        effort: None,
                        ..agent.chosen
                    }),
                    ..AgentChange::default()
                },
                None,
            )?;
            Ok(((), event))
        });
        if let Err(error) = result {
            eprintln!("flottille daemon: agent {}: {error}", self.agent);
        }
    }

    fn pump(&self) -> Option<deliveries::Prompt> {
        crate::compaction::before_turn(&self.daemon, &self.agent);
        deliveries::pump(&self.daemon, &self.agent)
    }

    fn still_asked(&self, prompt: deliveries::Prompt) -> Option<deliveries::Prompt> {
        if !crate::compaction::bot::given_up(&self.daemon, &self.agent, &prompt.deliveries) {
            return Some(prompt);
        }
        // The notebook this process was to be given with it goes with what is next.
        let own = format!("{}-{}-", crate::bots::NOTEBOOK_KIND, self.agent);
        let notebook = prompt
            .deliveries
            .iter()
            .any(|id| id.starts_with(&own))
            .then(|| find(&self.daemon, &self.agent).ok())
            .flatten()
            .and_then(|agent| crate::bots::notebook_given(&self.daemon, &agent));
        one_prompt(notebook, deliveries::pump(&self.daemon, &self.agent))
    }

    fn reloading(&self) -> bool {
        reloading(&self.daemon, &self.agent)
    }

    fn changes_account(&self, taken: bool) -> bool {
        next_place(&self.daemon, &self.agent, taken).is_some()
    }

    fn image(&self, name: &str) -> Option<(&'static str, String)> {
        deliveries::read_image(&self.daemon, &self.agent, name)
    }

    fn scans(&self, native_id: &str, takes: bool, scans: Vec<Marker>) -> Vec<attached::Shown> {
        let (shown, given) =
            attached::shown(&self.daemon.paths, &self.agent, native_id, takes, scans);
        *self.showing.lock().unwrap() = given;
        shown
    }

    fn offered(&self, options: &Value, fresh: bool, own_effort: bool) {
        self.learn(options, fresh, own_effort);
    }

    fn opened(
        &self,
        opened: &str,
        native_id: &str,
        agent_version: &str,
        taken: Choices,
        reopens: bool,
        images: bool,
    ) {
        // Stopped as it opened, it has the session of before again: this one was told nothing.
        let now = self.daemon.read(|store| store.agent(&self.agent));
        if let Ok(Some(now)) = now
            && now.state.is_final()
            && now.native_id.as_deref().is_some_and(|had| had != native_id)
        {
            return;
        }
        let result = self.daemon.write(|store| {
            let data = json!({"agent": self.agent, "pid": self.pid, "opened": opened,
                "native_id": native_id, "agent_version": agent_version, "taken": taken});
            let (_, event) = store.change_agent(
                &self.agent,
                AgentChange {
                    state: Some(AgentState::Idle),
                    native_id: Some(native_id.to_owned()),
                    agent_version: Some(agent_version.to_owned()),
                    reopens: Some(reopens),
                    images: Some(images),
                    taken: Some(taken),
                    ..AgentChange::default()
                },
                Some(("agent.started", data)),
            )?;
            Ok(((), event))
        });
        let _ = self.daemon.read(|store| store.opened(&self.agent));
        if let Err(error) = result {
            eprintln!("flottille daemon: agent {}: {error}", self.agent);
        }
    }

    fn turn_started(&self, text: &str, images: &[String], typed: &Value, deliveries: &[String]) {
        *self.started_at.lock().unwrap() = Some(now_ms());
        // The digest of the memory it holds is a part of its own.
        let digest: usize = deliveries
            .iter()
            .filter(|id| crate::memory::digest::is_digest(&self.agent, id))
            .filter_map(|id| self.daemon.read(|store| store.delivery(id)).ok().flatten())
            .map(|delivery| delivery.body.chars().count())
            .sum();
        crate::filled::prompted(&self.daemon, &self.agent, text, digest);
        let mut data = json!({"text": text, "deliveries": deliveries});
        if !images.is_empty() {
            // Which delivery each came with. Those of what is only given again (a brief after a
            // compaction, a turn that was cut) are of the message that shows them already.
            let of = |id: &String| -> Vec<String> {
                if flottille_core::prompt::is_replay(id) || crate::cut_turn::takes_up(id) {
                    return Vec::new();
                }
                let delivery = self.daemon.read(|store| store.delivery(id)).ok().flatten();
                let mut names = delivery.map(|it| it.images).unwrap_or_default();
                names.retain(|name| images.contains(name));
                names
            };
            let each: Vec<Vec<String>> = deliveries.iter().map(of).collect();
            if each.iter().any(|names| !names.is_empty()) {
                data["images"] = json!(each.concat());
                data["delivery_images"] = json!(each);
            }
        }
        if !typed.is_null() {
            data["typed"] = typed.clone();
        }
        if let Some(title) = crate::titles::as_prompted(&self.daemon, &self.agent, text) {
            data["shown_title"] = title.into();
        }
        change(
            &self.daemon,
            &self.agent,
            AgentState::Working,
            None,
            Some(("agent.prompted", data)),
        );
        crate::bot_talk::follow(&self.daemon, &self.agent, crate::bot_talk::Now::Starts);
    }

    fn settle(&self) -> Vec<tokio::task::JoinHandle<()>> {
        self.said();
        let mut checks =
            std::mem::take(&mut *self.checks.lock().unwrap_or_else(PoisonError::into_inner));
        if let Some(place) = crate::subscriptions::read_at_end(&self.daemon, &self.agent) {
            let kept = self.read_at_end.clone();
            checks.push(tokio::spawn(async move {
                let read = crate::mcp::read_strictly(&place).await;
                *kept.lock().unwrap() = Some(read);
            }));
        }
        checks
    }

    fn turn_ended(&self, stop_reason: &str, usage: Value, used: Vec<Used>) {
        self.said();
        self.record_usage(stop_reason, used);
        let showing = self.showing.lock().unwrap().take();
        // A failed turn gives back what it carried: read by no one, it goes with the next one, and
        // a scan is shown with it again.
        if stop_reason == "failed" {
            let _ = self
                .daemon
                .write(|store| Ok(((), store.give_back(&self.agent)?)));
        } else {
            let _ = self
                .daemon
                .read(|store| store.deliveries_taken(&self.agent));
            // Its session was told what came before: there is none to go back to any more.
            forget_former(&self.daemon, &self.agent);
            if let Some(given) = showing {
                attached::record(&self.daemon.paths, &self.agent, &given);
            }
        }
        // Before the agent is idle: the sweep takes the waits of idle sessions only, and this turn
        // may have ended an old wait or made a new one.
        crate::quota::turn_ended(&self.daemon, &self.agent, stop_reason);
        change(
            &self.daemon,
            &self.agent,
            AgentState::Idle,
            None,
            Some((
                "agent.turn_ended",
                json!({"stop_reason": stop_reason, "usage": usage}),
            )),
        );
        let after = || tree::after_turn(&self.daemon, &self.agent, stop_reason);
        let read = self.read_at_end.lock().unwrap().take();
        match read {
            Some(read) => crate::mcp::with_read(read, after),
            None => after(),
        }
        // Past its threshold, or asked during the turn: summarised before its next prompt.
        crate::compaction::turn_ended(&self.daemon, &self.agent);
    }
}

/// Every text of the value masked.
fn mask(value: Value, env: &BTreeMap<OsString, OsString>) -> Value {
    match value {
        Value::String(text) => Value::String(secrets::mask(&text, env)),
        Value::Array(items) => Value::Array(items.into_iter().map(|v| mask(v, env)).collect()),
        Value::Object(map) => {
            Value::Object(map.into_iter().map(|(k, v)| (k, mask(v, env))).collect())
        }
        other => other,
    }
}

async fn log_stderr(
    agent: String,
    stderr: tokio::process::ChildStderr,
    env: BTreeMap<OsString, OsString>,
) {
    let mut lines = BufReader::new(stderr).lines();
    while let Ok(Some(line)) = lines.next_line().await {
        eprintln!("agent {agent}: {}", secrets::mask(&line, &env));
    }
}

/// Asks the process group to stop, then kills it after the grace time.
async fn stop(child: &mut Child, pid: u32) {
    signal_group(pid, libc::SIGTERM);
    if tokio::time::timeout(STOP_GRACE, child.wait())
        .await
        .is_err()
    {
        signal_group(pid, libc::SIGKILL);
        let _ = child.wait().await;
    }
}

pub fn signal_group(pid: u32, signal: i32) {
    // SAFETY: killpg has no memory precondition; the group is the process's own (`process_group(0)`,
    // or the session it leads).
    unsafe {
        libc::killpg(pid as i32, signal);
    }
}

/// When the process started, in the system's own unit (clock ticks after boot on Linux): with its
/// pid, what tells it from a process that took the pid since.
pub fn start_time(pid: u32) -> Option<u64> {
    flottille_system::processes::read(pid).map(|process| process.started)
}

/// At daemon start: kills the process groups a previous daemon left running, each only when the
/// process is still the one it started, then forgets them all. A record of another boot (or when
/// this boot's id cannot be read) is forgotten unsignalled: its pid and start time say nothing
/// of this boot's processes.
pub fn kill_orphans(store: &Store) {
    let processes = match store.processes() {
        Ok(processes) => processes,
        Err(error) => {
            eprintln!("flottille daemon: reading the agents' processes: {error}");
            return;
        }
    };
    let boot = crate::children::boot();
    for (pid, started, recorded) in processes {
        if boot.is_empty() || recorded != boot {
            let _ = store.remove_process(pid);
            continue;
        }
        kill_left(store, pid, started);
    }
}

/// Kills the process group of `pid` when it is still the process started at `started`, then
/// forgets it. Through pidfds (`children::end_group_led`): never by the bare pid, which a
/// program of the user's may have taken since.
fn kill_left(store: &Store, pid: u32, started: u64) {
    if crate::children::end_group_led(pid, started) {
        eprintln!("flottille daemon: killed the agent process {pid} that was left running");
    }
    let _ = store.remove_process(pid);
}

/// At daemon start: an agent that was starting or working has lost its process and its turn. Its
/// session is kept (the next process resumes it, which keeps what it knew), and every agent with
/// something queued is rung. A working agent's prompt was sent (it is working once its prompt is
/// asked): it is taken as sent, and the agent is told its turn was cut and given again what it held
/// (`cut_turn`). Any other agent's was not sent yet (a starting one's, or one
/// taken by a daemon killed before its process started): it is given back.
pub fn settle_at_start(daemon: &Arc<Daemon>) {
    let agents = match daemon.read(Store::agents) {
        Ok(agents) => agents,
        Err(error) => {
            eprintln!("flottille daemon: reading agents: {error}");
            return;
        }
    };
    // A bot's agent record is in no list of sessions, and settles as theirs do.
    let bots = daemon
        .read(|store| {
            let mut records = Vec::new();
            for bot in store.bots()? {
                records.extend(store.agent(&bot.id)?);
            }
            Ok(records)
        })
        .unwrap_or_default();
    for agent in agents.into_iter().chain(bots) {
        if matches!(agent.state, AgentState::Starting | AgentState::Working) {
            change(
                daemon,
                &agent.id,
                AgentState::Idle,
                None,
                Some(("agent.released", json!({"reason": "restart"}))),
            );
            if agent.state == AgentState::Working {
                let _ = daemon.read(|store| store.deliveries_taken(&agent.id));
                crate::cut_turn::take_up(daemon, &agent, "Flottille restarted while you worked");
            }
        }
        if !agent.state.is_final() && agent.state != AgentState::Working {
            let _ = daemon.write(|store| Ok(((), store.give_back(&agent.id)?)));
        }
        if !agent.state.is_final()
            && daemon
                .read(|store| store.deliveries(&agent.id, "queued"))
                .is_ok_and(|queued| !queued.is_empty())
        {
            deliveries::ring(daemon, &agent.id);
        }
    }
}

/// Whether a client's delivery id is one of a message's: `user-` and 1 to 64 hexadecimal digits,
/// which no delivery of Flottille's own takes.
fn user_delivery(id: &str) -> bool {
    id.strip_prefix("user-").is_some_and(|digits| {
        (1..=64).contains(&digits.len()) && digits.chars().all(|c| c.is_ascii_hexdigit())
    })
}
#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A daemon whose store holds the bot `b1`, its notebook `notebook`.
    pub(crate) fn a_bot_with_its_notebook(
        dir: &std::path::Path,
        notebook: &str,
    ) -> (Arc<Daemon>, Agent) {
        let agent = Agent {
            role: crate::roles::BOT.name.into(),
            ..crate::daemon::tests::an_agent("b1")
        };
        let daemon = crate::tree::tests::a_daemon_with(dir, &agent);
        let bot = flottille_core::bot::Bot {
            id: "b1".into(),
            name: "Ada".into(),
            role: String::new(),
            look: flottille_core::bot::Look::Colour("#3b82f6".into()),
            mode: GateMode::Auto,
            models: Default::default(),
            scope: flottille_core::bot::Scope::All,
            machine: None,
            default: false,
            stale_days: flottille_core::bot::STALE_DAYS,
            show_work: false,
            ceiling: flottille_core::bot::CEILING,
            apart: false,
            account: None,
            created_at: 1,
            updated_at: 1,
        };
        daemon
            .write(|store| {
                store.add_bot(&bot, None)?;
                store.set_bot_notebook("b1", notebook)?;
                Ok(((), None::<flottille_core::protocol::Event>))
            })
            .unwrap();
        (daemon, agent)
    }

    /// A message of the user's to `b1`, queued: `text` typed as `/look`, its picture `image`.
    fn a_users_message(id: &str, text: &str, image: &str) -> flottille_core::approval::Delivery {
        flottille_core::approval::Delivery {
            id: id.into(),
            agent: "b1".into(),
            kind: "user".into(),
            body: text.into(),
            urgency: flottille_core::approval::BETWEEN_TURNS.into(),
            state: "queued".into(),
            created_at: 1,
            sent_at: None,
            images: vec![image.into()],
            typed: Some("/look".into()),
            commands: vec!["look".into()],
            quotes: Vec::new(),
            seen: Default::default(),
            came: Vec::new(),
        }
    }

    /// The prompt that woke `b1`'s process: a message of the user's, taken.
    fn woken_by(text: &str) -> deliveries::Prompt {
        let text = format!("[flottille:user]\n{text}");
        deliveries::Prompt {
            text,
            images: Vec::new(),
            places: Vec::new(),
            scans: Vec::new(),
            typed: Value::Null,
            deliveries: vec!["user-woke".into()],
        }
    }

    #[test]
    fn a_memory_first_message_the_user_overtook_during_a_start_is_not_given() {
        let dir = tempfile::tempdir().unwrap();
        let (daemon, agent) = a_bot_with_its_notebook(dir.path(), "Waiting for #12.");
        let message = a_users_message("user-during", "see [Image 1: a.png] here", "a.png");
        daemon
            .write(|store| Ok(((), store.deliver(&message)?)))
            .unwrap();
        let mut woke = woken_by("Before Flottille compacts your conversation");
        // Asked no more: the bot gave way to the user.
        woke.deliveries = vec!["remember-b1-1".into()];

        let started = started_with(&daemon, &agent, woke).unwrap();

        assert_eq!(started.deliveries.len(), 2, "{:?}", started.deliveries);
        assert!(started.deliveries[0].starts_with("notebook-b1-"));
        assert_eq!(started.deliveries[1], "user-during");
        assert!(!started.text.contains("Before Flottille compacts"));
    }

    #[test]
    fn a_message_arriving_during_a_start_keeps_its_deliveries_and_places_after_the_notebook() {
        let dir = tempfile::tempdir().unwrap();
        let (daemon, agent) = a_bot_with_its_notebook(dir.path(), "Waiting for #12.");
        let message = a_users_message("user-during", "see [Image 1: a.png] here", "a.png");
        daemon
            .write(|store| Ok(((), store.deliver(&message)?)))
            .unwrap();

        let started = started_with(&daemon, &agent, woken_by("Hello.")).unwrap();

        assert_eq!(started.deliveries.len(), 3, "{:?}", started.deliveries);
        assert!(started.deliveries[0].starts_with("notebook-b1-"));
        assert_eq!(started.deliveries[1..], ["user-woke", "user-during"]);
        assert_eq!(started.images, ["a.png"]);
        assert!(
            started.text[..started.places[0]].ends_with("[Image 1: a.png]"),
            "{}",
            started.text
        );
        assert_eq!(
            started.typed,
            json!([null, null, {"text": "/look", "commands": ["look"]}])
        );
        let notebook = started.text.find("</notebook>").unwrap();
        assert!(notebook < started.text.find("Hello.").unwrap());
        assert!(notebook < started.text.find("see [Image 1").unwrap());
    }

    #[test]
    fn a_leftover_notebook_from_a_failed_turn_and_a_waiting_message_give_the_notebook_once_first() {
        let dir = tempfile::tempdir().unwrap();
        let (daemon, agent) = a_bot_with_its_notebook(dir.path(), "Waiting for #12.");
        // Given back by a process whose turn failed, before it took it.
        let leftover = flottille_core::approval::Delivery {
            id: flottille_core::prompt::replay_id("notebook-b1-old"),
            kind: crate::bots::NOTEBOOK_KIND.into(),
            body: "<notebook>\nWaiting for #11.\n</notebook>".into(),
            images: Vec::new(),
            typed: None,
            commands: Vec::new(),
            ..a_users_message("leftover", "", "")
        };
        let message = a_users_message("user-during", "see [Image 1: a.png] here", "a.png");
        daemon
            .write(|store| {
                store.deliver(&leftover)?;
                Ok(((), store.deliver(&message)?))
            })
            .unwrap();

        let started = started_with(&daemon, &agent, woken_by("Hello.")).unwrap();

        let notebooks: Vec<&String> = started
            .deliveries
            .iter()
            .filter(|id| id.starts_with("notebook-b1-"))
            .collect();
        assert_eq!(notebooks.len(), 1, "{:?}", started.deliveries);
        assert!(started.deliveries[0].starts_with("notebook-b1-"));
        assert_eq!(started.deliveries[1..], ["user-woke", "user-during"]);
        assert_eq!(
            started.text.matches("<notebook>").count(),
            1,
            "{}",
            started.text
        );
        assert!(
            started.text.contains("Waiting for #12."),
            "{}",
            started.text
        );
    }

    #[test]
    fn a_message_arriving_during_a_start_counts_in_the_images_budget_of_the_prompt_it_joins() {
        let dir = tempfile::tempdir().unwrap();
        let (daemon, agent) = a_bot_with_its_notebook(dir.path(), "Waiting for #12.");
        let message = a_users_message("user-during", "see [Image 1: z.png]", "z.png");
        daemon
            .write(|store| Ok(((), store.deliver(&message)?)))
            .unwrap();
        let mut woke = woken_by("Look at these.");
        woke.images = (0..deliveries::MAX_IMAGES)
            .map(|at| format!("{at}.png"))
            .collect();

        let started = started_with(&daemon, &agent, woke).unwrap();

        // Already full, the prompt leaves it for the next one.
        assert!(!started.deliveries.contains(&"user-during".to_owned()));
        assert_eq!(started.images.len(), deliveries::MAX_IMAGES);
        let queued = daemon
            .read(|store| store.deliveries("b1", "queued"))
            .unwrap();
        assert_eq!(queued.len(), 1);
        assert_eq!(queued[0].id, "user-during");
    }

    #[tokio::test]
    async fn nothing_is_started_for_a_stand_in() {
        let dir = tempfile::tempdir().unwrap();
        let daemon = crate::daemon::tests::a_daemon(dir.path(), false);

        order(&daemon, "c0@aa", Order::Ring);

        assert!(!daemon.agents.tasks.lock().unwrap().contains_key("c0@aa"));
    }

    #[test]
    fn a_poisoned_saying_lock_still_keeps_the_pieces_after_it_masked() {
        let env = BTreeMap::from([("API_TOKEN".into(), "s3cr3t-token-value".into())]);
        let speech = Speech::new(Secrets::new(&env, &[]));
        let piece = |text: &str| json!({"text": text});
        // A recording that panics while the lock is held poisons it.
        let panicked = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            speech.say(
                "agent.message",
                &piece("plain words that settle at once and more "),
                &mut |_, _, _| panic!("the store is gone"),
            );
        }));
        assert!(panicked.is_err() && speech.saying.is_poisoned());

        let mut recorded = String::new();
        let mut record = |_: &str, data: Value, _| {
            recorded.push_str(data["text"].as_str().unwrap());
        };
        speech.say("agent.message", &piece("the token is s3cr3t-"), &mut record);
        speech.say(
            "agent.message",
            &piece("token-value, keep it quiet"),
            &mut record,
        );
        speech.said(&mut record);

        assert!(
            !recorded.contains("s3cr3t-"),
            "{}",
            recorded.replace("s3cr3t-", "<clear>")
        );
        assert!(
            recorded.ends_with("the token is [masked], keep it quiet"),
            "{recorded}"
        );
    }

    fn alive(pid: u32) -> bool {
        flottille_system::processes::read(pid).is_some_and(|process| !process.ended)
    }

    fn sleeper() -> std::process::Child {
        use std::os::unix::process::CommandExt;
        std::process::Command::new("sleep")
            .arg("30")
            .process_group(0)
            .spawn()
            .unwrap()
    }

    #[test]
    fn an_orphan_is_killed_and_a_process_that_took_its_pid_since_is_not() {
        let store = Store::open_in_memory().unwrap();
        let mut orphan = sleeper();
        let mut other = sleeper();
        store
            .add_process(
                orphan.id(),
                start_time(orphan.id()).unwrap(),
                "a",
                crate::children::boot(),
            )
            .unwrap();
        // The pid of a process that started at another time: not the one Flottille started.
        store
            .add_process(
                other.id(),
                start_time(other.id()).unwrap() + 1,
                "b",
                crate::children::boot(),
            )
            .unwrap();

        kill_orphans(&store);

        let _ = orphan.wait();
        assert!(!alive(orphan.id()));
        assert!(
            alive(other.id()),
            "a process that merely reused the pid is spared"
        );
        assert!(store.processes().unwrap().is_empty());
        let _ = other.kill();
        let _ = other.wait();
    }

    /// The body of the function `name` in the daemon's code: from its signature to the closing
    /// brace at the margin.
    fn body_of(source: &'static str, name: &str) -> &'static str {
        let from = source.find(name).unwrap_or_else(|| panic!("no {name}"));
        let rest = &source[from..];
        &rest[..rest.find("\n}\n").unwrap()]
    }

    #[test]
    fn an_orphan_agent_whose_pid_was_reused_is_not_signalled() {
        use std::io::BufRead;
        use std::os::unix::process::CommandExt;
        let store = Store::open_in_memory().unwrap();
        // A leader and a member of its group, which no process that merely took the leader's pid
        // owns: both are left alone when the record's start time is not theirs.
        let mut leader = std::process::Command::new("sh")
            .args(["-c", "sleep 30 & echo $!; wait"])
            .process_group(0)
            .stdout(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        let mut line = String::new();
        std::io::BufReader::new(leader.stdout.take().unwrap())
            .read_line(&mut line)
            .unwrap();
        let member: u32 = line.trim().parse().unwrap();
        store
            .add_process(
                leader.id(),
                start_time(leader.id()).unwrap() + 1,
                "a",
                crate::children::boot(),
            )
            .unwrap();

        kill_orphans(&store);

        assert!(
            alive(leader.id()) && alive(member),
            "a reused pid was signalled"
        );
        assert!(store.processes().unwrap().is_empty());
        // The orphan is ended through a pidfd, never by its bare pid or its group's.
        let source = include_str!("agents.rs");
        let left = body_of(source, "fn kill_left(");
        assert!(
            !left.contains("signal_group") && !left.contains("killpg"),
            "kill_left signals by bare pid:\n{left}"
        );
        let _ = leader.kill();
        let _ = leader.wait();
        // SAFETY: the member is the sleep this test started; its pid is held by the leader's group.
        unsafe { libc::kill(member as i32, libc::SIGKILL) };
    }

    #[test]
    fn agent_records_of_another_boot_are_dropped_unsignalled() {
        let store = Store::open_in_memory().unwrap();
        // Everything of an agent's process left running, its start included, but its boot.
        let mut process = sleeper();
        let pid = process.id();
        store
            .add_process(pid, start_time(pid).unwrap(), "a", "another-boot")
            .unwrap();

        kill_orphans(&store);

        assert!(alive(pid), "a process of another boot's record was killed");
        assert!(store.processes().unwrap().is_empty());
        let _ = process.kill();
        let _ = process.wait();
    }

    #[test]
    fn a_start_time_is_read_for_a_command_with_spaces_in_its_name() {
        assert!(start_time(std::process::id()).is_some());
        assert_eq!(start_time(u32::MAX), None);
    }

    #[test]
    fn every_text_is_masked() {
        let env = [(OsString::from("API_TOKEN"), OsString::from("s3cr3t-value"))].into();
        let masked = mask(json!({"a": ["the s3cr3t-value"], "n": 1}), &env);
        assert_eq!(masked, json!({"a": ["the [masked]"], "n": 1}));
    }
}
