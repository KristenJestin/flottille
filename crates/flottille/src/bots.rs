//! The `bot.*` methods (`docs/bots.md`, `docs/protocol.md`): a bot is someone the user talks to,
//! its own object and not a session. Its settings are a row of `bots`; its agent process runs
//! through the runner of every agent (`agents`), on a record of the same id that is in no
//! project's tree, so that the gate judges every call of it in its mode as any root's.
//!
//! It is always on: there is no stop and no start. Its process comes when it has something to
//! answer and goes at rest, as an idle session's; when it dies or fails, the bot is `offline` and
//! comes back by itself.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use base64::Engine as _;
use flottille_core::agent::{Agent, AgentState, Choices, GateMode};
use flottille_core::bot::{self, Bot, BotState, FaceStyle, Look, ModelLine, Models, Scope};
use flottille_core::notification;
use flottille_core::project::Project;
use flottille_core::store::{AgentChange, Next, now_ms};

use serde_json::{Value, json};
use tokio::sync::{broadcast, watch};

use crate::daemon::Daemon;
use crate::mcp::{Grant, Outcome};
use crate::projects::{self, Failure};
use crate::roles;

type Answer = Result<Value, Failure>;

/// The tools of a root a bot has not: it follows no child (its agents are its short reads, which
/// ask, report and end), answers no request of the gate's (they stay the user's), titles
/// no session and reports to nobody. It ends a session of its scope with `agent_stop`. Those that
/// act on the agent's own project can only fail for a bot, which has none.
const LEFT_OUT: [&str; 9] = [
    "agent_status",
    "approval_answer",
    "session_title",
    "report",
    "tasks",
    "setup",
    "skills",
    "commands",
    "skill_read",
];

/// How long a bot whose agent failed waits before it comes back by itself. `FLOTTILLE_BOT_BACK_MS`
/// changes it, for tests.
fn back_after() -> u64 {
    std::env::var("FLOTTILLE_BOT_BACK_MS")
        .ok()
        .and_then(|ms| ms.parse().ok())
        .unwrap_or(60_000)
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Create {
    name: String,
    look: Look,
    #[serde(default)]
    role: String,
    /// The PNG (or any picture) of a look that is one, in base64.
    #[serde(default)]
    picture: Option<String>,
    #[serde(default)]
    mode: Option<String>,
    #[serde(default)]
    models: Option<Models>,
    #[serde(default)]
    scope: Option<Scope>,
    #[serde(default)]
    default: bool,
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Named {
    bot: String,
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Suggest {
    /// None for a bot that is not made yet.
    #[serde(default)]
    bot: Option<String>,
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Set {
    bot: String,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    role: Option<String>,
    look: Option<Value>,
    #[serde(default)]
    picture: Option<String>,
    #[serde(default)]
    mode: Option<String>,
    /// [`Models`], as said: a provider left out changes none (`models_asked`).
    #[serde(default)]
    models: Option<Value>,
    #[serde(default)]
    scope: Option<Scope>,
    #[serde(default)]
    stale_days: Option<u32>,
    #[serde(default)]
    show_work: Option<bool>,
    #[serde(default)]
    ceiling: Option<u64>,
    #[serde(default)]
    apart: Option<bool>,
    #[serde(default)]
    default: Option<bool>,
    /// An account by its name, `null` for the active one; left out, it stays.
    #[serde(default, deserialize_with = "crate::tasks::present")]
    account: Option<Option<String>>,
}

/// Whether a test build answers as one of before, which knows nothing of what a face wears.
fn of_before() -> bool {
    cfg!(debug_assertions) && std::env::var_os("FLOTTILLE_TEST_PLAIN_FACES").is_some()
}

/// Answers a `bot.*` request.
pub async fn call(daemon: Arc<Daemon>, method: &str, mut params: Value) -> Answer {
    let daemon = &daemon;
    if of_before()
        && let Some(face) = params
            .pointer_mut("/look/face")
            .and_then(Value::as_object_mut)
    {
        face.retain(|key, _| ["head", "colour", "mouth"].contains(&key.as_str()));
    }
    match method {
        "bot.create" => {
            crate::bot_starts::fill(daemon, &mut params);
            let made = create(daemon, serde_json::from_value(params)?)?;
            // Its digest waits for its first message (`docs/memory.md`, "A bot's memory").
            if let Some(id) = made["bot"]["id"].as_str() {
                crate::memory::digest::give_bot(daemon, id).await;
            }
            Ok(made)
        }
        "bot.list" => {
            let cursor: Option<String> = serde_json::from_value(params["cursor"].clone())?;
            crate::fits::named_place(cursor.as_deref())?;
            // Every machine's bots, as a session of another machine is shown (`docs/bots.md`).
            let mut bots = list(daemon)?;
            let elsewhere = {
                let daemon = daemon.clone();
                crate::timings::spawn_blocking(move || crate::link::bots_elsewhere(&daemon))
                    .await
                    .unwrap_or_default()
            };
            bots.extend(elsewhere);
            let hidden = crate::drafts::hidden_bots(daemon)?;
            for bot in &mut bots {
                bot["hidden"] = hidden.iter().any(|id| bot["id"] == id.as_str()).into();
            }
            // This machine's first, as many as fit in one answer (`fits`).
            let page = crate::fits::page(
                bots,
                cursor.as_deref(),
                |bot| {
                    let text = |key: &str| bot[key].as_str().unwrap_or_default();
                    crate::fits::named(text("machine"), text("id"))
                },
                Value::clone,
            );
            Ok(crate::fits::answer("bots", page))
        }
        "bot.show" => {
            let asked: Named = serde_json::from_value(params)?;
            let bot = find(daemon, &asked.bot)?;
            let mut shown = shown(daemon, &bot);
            // When it was last compacted, which its conversation never shows.
            shown["compacted_at"] = daemon
                .read(|store| store.last_agent_events(&bot.id, "agent.compacted", 1))?
                .first()
                .map(|event| event.at)
                .into();
            if matches!(bot.look, Look::Picture(_))
                && let Some(picture) = daemon.read(|store| store.bot_picture(&bot.id))?
            {
                shown["picture"] = base64::engine::general_purpose::STANDARD
                    .encode(picture)
                    .into();
            }
            // The accounts it may run on, empty while there is nothing to choose. That they are said
            // tells that the account can be set here.
            // Each provider's are said too, for a form that chooses another one, and what it runs on
            // now, which what is chosen may not be yet.
            if let Some(record) = daemon.read(|store| store.agent(&bot.id))? {
                let own = provider_of(&bot, &record);
                let mut by_provider = json!({});
                for provider in crate::providers::PROVIDERS {
                    let its = bot.account.as_deref().filter(|_| provider.name == own);
                    by_provider[provider.name] =
                        crate::accounts::offered(daemon, provider.name, its);
                }
                shown["accounts"] = by_provider[own].clone();
                shown["accounts_by_provider"] = by_provider;
                crate::bot_models::fill(daemon, &bot, own, &mut shown);
                shown["runs_on"] = json!({
                    "provider": record.provider,
                    "model": record.taken.model.as_ref().or(record.chosen.model.as_ref()),
                    "effort": record.taken.effort.as_ref().or(record.chosen.effort.as_ref()),
                });
            }
            // What its face wears or wore, for a form that gives it one again. That it is said, null
            // or not, tells that a part of a face can be set here.
            if !of_before() {
                shown["worn"] = json!(daemon.read(|store| store.bot_worn(&bot.id))?);
            }
            Ok(json!({"bot": shown}))
        }
        "bot.set" => set(daemon, serde_json::from_value(params)?).await,
        "bot.starts" | "bot.set_starts" => crate::bot_starts::call(daemon, method, params),
        // Proposed, and nothing written: `bot.set` takes what the user keeps of it.
        "bot.suggest_models" => {
            let asked: Suggest = serde_json::from_value(params)?;
            let own = match asked.bot {
                Some(bot) => {
                    let bot = find(daemon, &bot)?;
                    let record = crate::agents::find(daemon, &bot.id)?;
                    Some((provider_of(&bot, &record).to_owned(), bot.account))
                }
                None => None,
            };
            crate::bot_models::suggested(daemon, own)
        }
        // This machine's view of the bots, kept beside the hidden projects (#2101): the bot is left
        // as it is, and nothing is asked of its machine.
        "bot.hide" | "bot.unhide" | "bot.hidden" => crate::drafts::call(daemon, method, params),
        // Read only: the notebook is the bot's, which the user may read and never writes.
        "bot.notebook" => {
            let asked: Named = serde_json::from_value(params)?;
            let bot = find(daemon, &asked.bot)?;
            let text = daemon
                .read(|store| store.bot_notebook(&bot.id))?
                .unwrap_or_default();
            Ok(json!({"bot": bot.id, "text": text}))
        }
        // Read only: the tasks are the bot's own tracking, which the user sees and never manages.
        "bot.tasks" => {
            let asked: Named = serde_json::from_value(params)?;
            let bot = find(daemon, &asked.bot)?;
            crate::bot_tasks::listed(daemon, &bot.id)
        }
        "bot.sessions" => {
            let asked: Named = serde_json::from_value(params)?;
            let bot = find(daemon, &asked.bot)?;
            crate::bot_sessions_all::listed(daemon, &bot.id)
        }
        "bot.coming" => {
            let asked: Named = serde_json::from_value(params)?;
            let bot = find(daemon, &asked.bot)?;
            Ok(crate::coming::of(daemon, &bot.id))
        }
        "bot.past" => crate::bot_past::answer(daemon, params),
        "bot.listens" | "bot.listen_pause" | "bot.listen_resume" | "bot.listen_remove" => {
            crate::listens::call(daemon, method, params)
        }
        "bot.send" => {
            let mut params = params;
            let asked = params
                .as_object_mut()
                .and_then(|params| params.remove("bot"))
                .and_then(|bot| bot.as_str().map(str::to_owned))
                .ok_or_else(|| Failure::new("invalid-params", "bot.send names its bot"))?;
            let bot = find(daemon, &asked)?;
            params["agent"] = bot.id.clone().into();
            let mut sent = crate::agents::serve(daemon.clone(), "agent.send", params).await?;
            sent.as_object_mut().map(|sent| sent.remove("agent"));
            sent["bot"] = shown(daemon, &bot);
            Ok(sent)
        }
        "bot.remove" => {
            let asked: Named = serde_json::from_value(params)?;
            let bot = find(daemon, &asked.bot)?;
            crate::bot_sessions::bot_removed(daemon, &bot.id);
            crate::bot_talk::follow(daemon, &bot.id, crate::bot_talk::Now::Removed);
            crate::across::withhold_bot_s(daemon, &bot.id);
            stop_children(daemon, &bot.id);
            crate::agents::tell(daemon, &bot.id, crate::agents::Order::Stop);
            // Its process and its agents' go before what they had: a write of their last words
            // would find nothing.
            let ids = crate::tree::ids(daemon, &bot.id)?;
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
            while ids.iter().any(|id| crate::agents::stopping(daemon, id))
                && std::time::Instant::now() < deadline
            {
                tokio::time::sleep(std::time::Duration::from_millis(50)).await;
            }
            for id in &ids {
                if let Ok(Some(agent)) = daemon.read(|store| store.agent(id))
                    && let Ok(provider) = crate::providers::of(&agent)
                {
                    if let Some(native) = &agent.native_id {
                        (provider.forget_session)(
                            &daemon.paths,
                            agent.account_on(provider.name),
                            native,
                        );
                    }
                    (provider.forget_agent)(&daemon.paths, &agent.id);
                }
            }
            let routines = crate::routines::owned_by(daemon, &bot.id);
            daemon.write(|store| {
                store.remove_bot(&bot.id)?;
                Ok(((), None::<flottille_core::protocol::Event>))
            })?;
            crate::routines::bot_removed(daemon, &routines);
            crate::listens::refresh(daemon);
            crate::deliveries::forget_images(&daemon.paths, &bot.id);
            let _ = std::fs::remove_dir_all(daemon.paths.bot(&bot.id));
            let _ = daemon.emit("bot.removed", json!({"bot": bot.id}));
            // This machine no longer hides what is gone (#2101).
            crate::drafts::forget_bot(daemon, &bot.id);
            Ok(json!({"bot": bot.id}))
        }
        method => Err(Failure::new(
            "unknown-method",
            format!("unknown method `{method}`"),
        )),
    }
}

/// Whether `id` is a bot's: its agent record is no session, and the `agent.*` methods that act on
/// a session leave it alone.
pub fn is_bot(daemon: &Daemon, id: &str) -> bool {
    daemon.read(|store| store.bot(id)).ok().flatten().is_some()
}

/// The bot of this id, or of this name.
pub(crate) fn find(daemon: &Daemon, id: &str) -> Result<Bot, Failure> {
    if let Some(bot) = daemon.read(|store| store.bot(id))? {
        return Ok(bot);
    }
    daemon
        .read(|store| store.bots())?
        .into_iter()
        .find(|bot| bot.name.eq_ignore_ascii_case(id.trim()))
        .ok_or_else(|| Failure::new("not-found", format!("there is no bot {id}")))
}

/// Every bot of this machine, with its state: what decides their faces read once for them all.
fn list(daemon: &Daemon) -> Result<Vec<Value>, Failure> {
    let bots = daemon.read(|store| store.bots())?;
    let ids: Vec<String> = bots.iter().map(|bot| bot.id.clone()).collect();
    Ok(bots
        .iter()
        .zip(expressions(daemon, &ids))
        .map(|(bot, face)| shown_as(daemon, bot, face))
        .collect())
}

/// The bot as the protocol shows it: its settings, its state, its look as a client draws it, and
/// the expression the window draws its face with.
pub fn shown(daemon: &Daemon, bot: &Bot) -> Value {
    shown_as(
        daemon,
        bot,
        expressions(daemon, std::slice::from_ref(&bot.id)).remove(0),
    )
}

fn shown_as(daemon: &Daemon, bot: &Bot, face: Shows) -> Value {
    let mut shown = bot.to_json();
    shown["state"] = face.state.as_str().into();
    shown["expression"] = face.expression.into();
    shown["unread_since"] = face.unread_since.into();
    shown["last"] = last_json(face.last.as_ref());
    shown["appearance"] = bot.look.appearance();
    shown["quota"] = quota(daemon, &bot.id);
    shown
}

/// The wait of the bot `id` for its usage limit to be over, as a session's says it (`quota`); `null`
/// when it does not wait.
pub fn quota(daemon: &Daemon, id: &str) -> Value {
    match daemon.read(|store| store.agent(id)) {
        Ok(Some(agent)) if !agent.state.is_final() => crate::quota::shown(daemon, &agent),
        _ => Value::Null,
    }
}

/// What a bot is said to be: its state, what its face shows, for a message the user has not seen,
/// when the newest one came, and the last thing it said to them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Shows {
    pub state: BotState,
    pub expression: &'static str,
    pub unread_since: Option<u64>,
    pub last: Option<LastSaid>,
}

/// The last thing a bot said to the user, a message or a question: its first words, plain and
/// masked, and when.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LastSaid {
    pub text: String,
    pub at: u64,
}

/// `last` of a bot, as `bot.list` and `bot.state` say it.
pub fn last_json(last: Option<&LastSaid>) -> Value {
    last.map_or(
        Value::Null,
        |last| json!({"text": last.text, "at": last.at}),
    )
}

/// The most characters of [`LastSaid`]: more than a line of a list shows, and what goes to the
/// user's other machines.
pub const LAST_SAID: usize = 120;

/// The last thing the bot `id` said to the user, with `tell` or as a question of its.
fn last_said(daemon: &Daemon, id: &str) -> Option<LastSaid> {
    let last = |name: &str, most: usize| {
        daemon
            .read(|store| store.last_agent_events(id, name, most))
            .unwrap_or_default()
    };
    let told = last(crate::bot_tell::TOLD, 1).into_iter().next();
    // A question of its to another bot is none of the user's.
    let asked = last("agent.asked", 5)
        .into_iter()
        .find(|event| event.data["to"] == "user");
    let event = told
        .into_iter()
        .chain(asked)
        .max_by_key(|event| event.seq)?;
    let text = match event.name.as_str() {
        crate::bot_tell::TOLD => {
            // Its start alone: this is read at each step of the bot.
            let text = event.data["text"].as_str().unwrap_or_default();
            notification::preview(&text.chars().take(LAST_SAID * 5).collect::<String>())
        }
        _ => notification::asks(&flottille_core::question::of(&event.data)),
    };
    Some(LastSaid {
        text: notification::cut(&text, LAST_SAID),
        at: event.at,
    })
    .filter(|last| !last.text.is_empty())
}

/// What the face of the bot `id` of this machine shows now (`expression` of a bot).
pub fn expression(daemon: &Daemon, id: &str) -> &'static str {
    expressions(daemon, &[id.to_owned()]).remove(0).expression
}

/// Each bot of this machine with what its face shows now (`expression` of a bot).
pub fn faces(daemon: &Daemon) -> Vec<(String, Shows)> {
    let ids: Vec<String> = daemon
        .read(|store| store.bots())
        .unwrap_or_default()
        .into_iter()
        .map(|bot| bot.id)
        .collect();
    let said = expressions(daemon, &ids);
    ids.into_iter().zip(said).collect()
}

/// The state of each of the bots `ids` and what its face shows, the one answer every client
/// shows: the first that holds of what is true of it now ([`bot::FaceMoment`]). What decides them
/// is read once for them all, and the sessions they launched only for a bot at rest.
fn expressions(daemon: &Daemon, ids: &[String]) -> Vec<Shows> {
    let agents: Vec<Option<Agent>> = ids
        .iter()
        .map(|id| daemon.read(|store| store.agent(id)).ok().flatten())
        .collect();
    let states: Vec<BotState> = ids.iter().map(|id| state(daemon, id)).collect();
    let waiting = waiting_for_user(daemon, ids);
    let unread = daemon.read(|store| store.unread_told()).unwrap_or_default();
    let launched = match states.contains(&BotState::AtRest) {
        true => working_launches(daemon),
        false => HashSet::new(),
    };
    let now = now_ms();
    ids.iter()
        .zip(agents)
        .zip(states)
        .map(|((id, agent), state)| {
            let failed = agent.as_ref().is_some_and(|agent| failed(daemon, agent));
            let mut moment = bot::FaceMoment {
                // Its machine is this one, which is on.
                off: false,
                starting: agent.as_ref().is_some_and(|agent| starts(daemon, agent)),
                asks: waiting.contains(id),
                failed,
                limited: agent.as_ref().is_some_and(|agent| limited(daemon, agent)),
                works: state == BotState::Working,
                unread: unread.contains_key(id),
                launched: launched.contains(id),
                dozes: false,
            };
            moment.dozes = rested(daemon, id, moment, agent.as_ref(), now);
            Shows {
                state,
                expression: moment.expression(),
                // Whatever the face shows: a message told in a turn is not seen for it.
                unread_since: unread.get(id).copied(),
                last: last_said(daemon, id),
            }
        })
        .collect()
}

/// Whether nothing of the bot `id` changed for so long that it dozes: since it was last seen
/// otherwise than at rest, or since its last turn for one not looked at yet.
fn rested(
    daemon: &Daemon,
    id: &str,
    moment: bot::FaceMoment,
    agent: Option<&Agent>,
    now: u64,
) -> bool {
    let mut resting = daemon.bots.resting.lock().unwrap();
    if moment != bot::FaceMoment::default() {
        resting.insert(id.to_owned(), None);
        return false;
    }
    let since = resting
        .entry(id.to_owned())
        .or_insert_with(|| agent.map(|agent| agent.updated_at.min(now)))
        .get_or_insert(now);
    now.saturating_sub(*since) >= bot::DOZES_AFTER_MS
}

/// Whether the bot's process starts, or its context is compacted: a turn of the compaction's is
/// nobody's to see.
fn starts(daemon: &Daemon, agent: &Agent) -> bool {
    match agent.state {
        AgentState::Starting => true,
        AgentState::Working => crate::compaction::bot::at_rest_meanwhile(daemon, &agent.id),
        AgentState::Idle => crate::compaction::bot::compacts(daemon, &agent.id),
        AgentState::Ended | AgentState::Failed => false,
    }
}

/// Whether the bot's last turn failed, its process died by itself (one released at rest did not),
/// or its account is signed out: until it works again, or its process is back.
fn failed(daemon: &Daemon, agent: &Agent) -> bool {
    if died_last(daemon, &agent.id) {
        return true;
    }
    match agent.state {
        AgentState::Failed => true,
        AgentState::Idle => {
            let signed_out = agent
                .state_reason
                .as_deref()
                .is_some_and(crate::turn_failures::is_login);
            signed_out
                || last_event(daemon, &agent.id, "agent.turn_ended").is_some_and(|event| {
                    ["failed", "interrupted"]
                        .contains(&event.data["stop_reason"].as_str().unwrap_or_default())
                })
                || cut_last(daemon, &agent.id, "agent.provider_error")
        }
        _ => false,
    }
}

/// Whether the bot waits for a usage limit to be over (`quota::waits`, the one reading of it); on a
/// provider whose limits are not read, whether its last turn ended on one, until it works again.
fn limited(daemon: &Daemon, agent: &Agent) -> bool {
    agent.state == AgentState::Idle
        && match crate::quota::reads(&agent.provider) {
            true => crate::quota::waits(daemon, &agent.id),
            false => cut_last(daemon, &agent.id, "agent.provider_limit"),
        }
}

fn last_event(daemon: &Daemon, id: &str, name: &str) -> Option<flottille_core::protocol::Event> {
    daemon
        .read(|store| store.last_agent_events(id, name, 1))
        .ok()?
        .into_iter()
        .next()
}

/// Whether the event `name` came in the last turn of the agent `id`.
fn cut_last(daemon: &Daemon, id: &str, name: &str) -> bool {
    last_event(daemon, id, name).is_some_and(|cut| {
        last_event(daemon, id, "agent.prompted").is_none_or(|began| cut.seq > began.seq)
    })
}

/// The bots among `ids` whose tree has something waiting for the user, as the bell counts it: a
/// question of theirs, a request held for the user, a vault entry asked.
fn waiting_for_user(daemon: &Daemon, ids: &[String]) -> HashSet<String> {
    let mut waiting: HashSet<String> = ids
        .iter()
        .filter(|id| {
            daemon
                .read(|store| store.agent(id))
                .ok()
                .flatten()
                .is_some_and(|agent| crate::tree::asks_the_user(daemon, &agent))
        })
        .cloned()
        .collect();
    let requests = daemon
        .read(|store| store.pending_requests(flottille_core::approval::USER))
        .unwrap_or_default();
    let asking = daemon.read(crate::vault::asking).unwrap_or_default();
    for agent in requests.iter().map(|request| &request.agent).chain(&asking) {
        let root = crate::tree::root_of(daemon, agent);
        if ids.contains(&root) {
            waiting.insert(root);
        }
    }
    waiting
}

/// The bots a session they launched and lead works for: its tree works, its own agent or one of
/// its sub-agents, on this machine, or on another as that machine's lists say it.
fn working_launches(daemon: &Daemon) -> HashSet<String> {
    let live = daemon.read(|store| store.live_agents()).unwrap_or_default();
    let by_id: HashMap<&str, &Agent> = live
        .iter()
        .map(|agent| (agent.id.as_str(), agent))
        .collect();
    let mut working: HashSet<String> = live
        .iter()
        .filter(|agent| matches!(agent.state, AgentState::Working | AgentState::Starting))
        .filter_map(|agent| {
            let mut session = agent;
            while let Some(parent) = session.parent_here().and_then(|parent| by_id.get(parent)) {
                session = *parent;
            }
            session.launched_by.clone().filter(|_| session.led)
        })
        .collect();
    working.extend(crate::link::led_running_elsewhere(daemon));
    working
}

/// The process of the agent `id` starts, which no event says: a bot's face.
pub fn starting(daemon: &Daemon, id: &str) {
    if is_bot(daemon, id) {
        say_state(daemon, id);
    }
}

/// Says the bots that doze since the last sweep, and those whose limit is over: nothing else tells
/// that time passed.
fn time_passed(daemon: &Daemon) {
    let now = now_ms();
    let due: Vec<String> = {
        let said = daemon.bots.said.lock().unwrap();
        let resting = daemon.bots.resting.lock().unwrap();
        let shows = |id: &String| said.get(id).map(|said| said.expression);
        let dozes = |since: u64| now.saturating_sub(since) >= bot::DOZES_AFTER_MS;
        resting
            .iter()
            .filter(|(id, since)| {
                (since.is_some_and(dozes) && shows(id) != Some("asleep"))
                    || shows(id) == Some("blocked")
            })
            .map(|(id, _)| id.clone())
            .collect()
    };
    for id in due.iter().filter(|id| is_bot(daemon, id)) {
        say_state(daemon, id);
    }
}

/// Says the state of each bot of this machine that changed: a session one leads on another
/// machine may have started or stopped working.
pub fn say_states(daemon: &Daemon) {
    let ids: Vec<String> = daemon
        .read(|store| store.bots())
        .unwrap_or_default()
        .into_iter()
        .map(|bot| bot.id)
        .collect();
    let now = expressions(daemon, &ids);
    say(daemon, ids.iter().zip(now));
}

/// What the bot is doing, read from its agent record: `offline` while its process is dead and not
/// started again, or its agent failed.
pub fn state(daemon: &Daemon, id: &str) -> BotState {
    let record = daemon.read(|store| store.agent(id)).ok().flatten();
    match record {
        None => BotState::Offline,
        Some(agent) => match agent.state {
            // A turn of its compaction's is nobody's to see.
            AgentState::Starting | AgentState::Working
                if crate::compaction::bot::at_rest_meanwhile(daemon, id) =>
            {
                BotState::AtRest
            }
            AgentState::Starting | AgentState::Working => BotState::Working,
            AgentState::Ended | AgentState::Failed => BotState::Offline,
            AgentState::Idle if died_last(daemon, id) => BotState::Offline,
            AgentState::Idle => BotState::AtRest,
        },
    }
}

/// Whether its process died after it last started: it is `offline` until it comes back.
fn died_last(daemon: &Daemon, id: &str) -> bool {
    daemon.bots.dead.lock().unwrap().contains_key(id)
}

/// What refuses a scope that names no project.
const NO_PROJECT: &str = "a bot covers at least one project, or all";

/// The scope asked for, each of its projects registered on one of the user's machines, one at
/// least; a new bot covers all projects.
fn scope_checked(daemon: &Daemon, asked: Option<Scope>) -> Result<Scope, Failure> {
    let scope = asked
        .unwrap_or(Scope::All)
        .tidied()
        .ok_or_else(|| Failure::new("invalid-params", NO_PROJECT))?;
    if let Scope::Projects(projects) = &scope {
        let known = known_projects(daemon);
        for project in projects {
            if !known.contains(project) {
                return Err(Failure::new(
                    "not-found",
                    format!("there is no project {project}"),
                ));
            }
        }
    }
    Ok(scope)
}

/// The projects of the user's machines, each once, sorted: this machine's and those another
/// machine of the user's lists, which are its projects as any (machines are one).
fn known_projects(daemon: &Daemon) -> Vec<String> {
    // Read without the projects' lock, as a bot's tools are.
    let mut known: Vec<String> = flottille_core::registry::Registry::new(&daemon.paths)
        .load_all()
        .map(|loaded| loaded.projects)
        .unwrap_or_default()
        .into_iter()
        .map(|project| project.name)
        .chain(
            crate::link::lists_elsewhere(daemon)
                .iter()
                .flat_map(|list| list["projects"].as_array().cloned().unwrap_or_default())
                .filter_map(|project| project["name"].as_str().map(str::to_owned)),
        )
        .collect();
    known.sort();
    known.dedup();
    known
}

/// The projects `caller` may launch in on another machine: those of a bot's scope, else its own,
/// `own`.
pub(crate) fn launches_in(daemon: &Daemon, caller: &str, own: &str) -> Vec<String> {
    match scope_of(daemon, caller) {
        Some(scope) => projects_in(daemon, &scope),
        None => vec![own.to_owned()],
    }
}

/// The projects of `scope`, sorted: those it lists, or every project of the user's machines.
fn projects_in(daemon: &Daemon, scope: &Scope) -> Vec<String> {
    match scope {
        Scope::All => known_projects(daemon),
        Scope::Projects(projects) => {
            let mut projects = projects.clone();
            projects.sort();
            projects
        }
    }
}

/// The projects of this machine the scope of `caller`, a bot or the stand-in of one, covers; none
/// for any other agent.
pub fn projects_covered(daemon: &Daemon, caller: &str) -> Vec<Project> {
    let Some(scope) = scope_of(daemon, caller) else {
        return Vec::new();
    };
    projects_in(daemon, &scope)
        .iter()
        .filter_map(|name| projects::load_project(daemon, name).ok())
        .collect()
}

/// The place a bot runs in, as the runner of every agent takes one: a project of no name in the
/// bot's own folder, with no repository and nothing set, registered nowhere. A bot has no project
/// of its own (`docs/bots.md`, "Its process").
pub fn own_place(daemon: &Daemon, id: &str) -> Project {
    Project::new("", daemon.paths.bot(id), Vec::new(), &daemon.paths.data)
}

/// The place of `agent` when it is a bot's record, which no project has: its own folder.
pub fn place_of_record(daemon: &Daemon, agent: &Agent) -> Option<Project> {
    (agent.project.is_empty() && is_bot(daemon, &agent.id)).then(|| own_place(daemon, &agent.id))
}

/// Makes the bot's own folder, readable by the user only.
fn own_folder(daemon: &Daemon, id: &str) -> Result<(), Failure> {
    flottille_core::paths::ensure_private_dir(&daemon.paths.bot(id)).map_err(|error| {
        Failure::new(
            "unavailable",
            format!("cannot make the bot's folder: {error}"),
        )
    })
}

/// Puts each bot's agent record in its own folder, its instructions as they are now: a bot of
/// before ran in its home project's checkout, and its next process starts in its own folder; one
/// made before bots wrote to each other learns when it may (`docs/bots.md`, "Bots between them").
pub fn settle(daemon: &Arc<Daemon>) {
    for bot in daemon.read(|store| store.bots()).unwrap_or_default() {
        let place = own_place(daemon, &bot.id);
        let Ok(Some(record)) = daemon.read(|store| store.agent(&bot.id)) else {
            continue;
        };
        if own_folder(daemon, &bot.id).is_err()
            || (record.project.is_empty()
                && record.folder == place.folder
                && record.instructions.contains(crate::bot_talk::SEND))
        {
            continue;
        }
        let instructions = instructions(daemon, &bot, &place);
        let placed = daemon.write(|store| {
            store.place_bot_record(&bot.id, "", &place.folder, &instructions)?;
            Ok(((), None::<flottille_core::protocol::Event>))
        });
        if let Err(error) = placed {
            eprintln!("flottille daemon: bot {}: {error}", bot.id);
        }
    }
}

/// The provider `bot` runs on, or is about to: the one its settings say.
fn provider_of<'a>(bot: &'a Bot, record: &'a Agent) -> &'a str {
    let chosen = bot.models.bot_provider.as_deref();
    chosen.unwrap_or(&record.provider)
}

/// What a bot of these settings runs on with `provider`: its own model, else the one that provider
/// recommends, by its name, so that a session it goes back to does not keep another.
pub(crate) fn runs_on(daemon: &Daemon, provider: &str, models: &Models) -> Choices {
    Choices {
        model: models
            .bot
            .clone()
            .or_else(|| crate::providers::default_model(daemon, provider)),
        effort: models.bot_effort.clone(),
        mode: None,
    }
}

/// Has the bot `id`, which went to another place, run on the model its settings say now.
pub(crate) fn settle_model(daemon: &Daemon, id: &str) {
    let record = daemon.read(|store| store.agent(id)).ok().flatten();
    let (Some(bot), Some(record)) = (of_record(daemon, id), record) else {
        return;
    };
    let runs = runs_on(daemon, &record.provider, &bot.models);
    let chosen = bot.models.bot.is_some() || record.chosen.model.is_some();
    if !chosen || provider_of(&bot, &record) != record.provider || runs == record.chosen {
        return;
    }
    let settled = daemon.write(|store| {
        let change = AgentChange {
            chosen: Some(runs),
            ..AgentChange::default()
        };
        store.change_agent(id, change, None)?;
        Ok(((), None::<flottille_core::protocol::Event>))
    });
    if let Err(error) = settled {
        eprintln!("flottille daemon: bot {id}: {error}");
    }
}

/// The models asked of a bot that has `had`: a provider left out is the one it has, for the bot, its
/// sessions and its helpers alike, so that a client of before, which names none, changes none. A list
/// left out is the one it has, its usual model the one said.
fn models_asked(asked: Value, had: &Models) -> Result<Models, Failure> {
    let said = |key: &str| asked.get(key).is_some();
    let (sessions, helpers) = (said("sessions_provider"), said("helpers_provider"));
    let given = (said("sessions_models"), said("helpers_models"));
    let usual = (said("sessions"), said("helpers"));
    let follows = said("helpers_as_sessions");
    let helpers_said = said("helpers") || said("helpers_effort");
    let mut models: Models = serde_json::from_value(asked)?;
    if models.bot_provider.is_none() {
        models.bot_provider.clone_from(&had.bot_provider);
    }
    if !sessions {
        models.sessions_provider.clone_from(&had.sessions_provider);
    }
    if !helpers {
        models.helpers_provider.clone_from(&had.helpers_provider);
    }
    // A client of before that says all it read back says the lists as they were beside the model it
    // changes: that model is what it says.
    let named = |lines: &[ModelLine]| -> Vec<_> {
        let named = |line: &ModelLine| {
            let line = line.clone();
            (line.provider, line.model, line.effort)
        };
        lines.iter().map(named).collect()
    };
    let lists = (
        given.0 && (!usual.0 || named(&models.sessions_models) != named(&had.sessions_models)),
        given.1 && (!usual.1 || named(&models.helpers_models) != named(&had.helpers_models)),
    );
    // Its helpers stop following its sessions when they are given another model, or a list.
    let former = |of: &Models| {
        let of = of.clone();
        (of.helpers_provider, of.helpers, of.helpers_effort)
    };
    if follows {
        models.helpers_as_sessions &=
            !had.helpers_as_sessions || models.helpers.is_none() || former(&models) == former(had);
    } else {
        models.helpers_as_sessions = had.helpers_as_sessions
            && !lists.1
            && (!(helpers || helpers_said) || former(&models) == former(had));
    }
    // A model kept as the bot goes to another provider stays the one it is: of the provider it had.
    if models.bot_provider != had.bot_provider {
        if models.sessions.is_some()
            && models.sessions == had.sessions
            && models.sessions_provider.is_none()
        {
            models.sessions_provider.clone_from(&had.bot_provider);
        }
        if models.helpers.is_some()
            && models.helpers == had.helpers
            && models.helpers_provider.is_none()
        {
            models.helpers_provider.clone_from(&had.bot_provider);
        }
    }
    if !given.0 {
        models.sessions_models.clone_from(&had.sessions_models);
    }
    if !given.1 {
        models.helpers_models.clone_from(&had.helpers_models);
    }
    if models.bot_provider != had.bot_provider {
        for (lines, had_lines) in [
            (&mut models.sessions_models, &had.sessions_models),
            (&mut models.helpers_models, &had.helpers_models),
        ] {
            let was = |line: &ModelLine| {
                let mut had = had_lines.iter();
                line.provider.is_none()
                    && had.any(|had| had.provider.is_none() && had.model == line.model)
            };
            for line in lines.iter_mut().filter(|line| was(line)) {
                line.provider.clone_from(&had.bot_provider);
            }
        }
    }
    settle_lines(&mut models, lists);
    Ok(models)
}

/// Has the lists of `models` and the former settings say the same usual model: the lists `said` lead,
/// the others follow.
pub(crate) fn settle_lines(models: &mut Models, said: (bool, bool)) {
    let mut led = models.clone();
    led.lead_former();
    if said.0 {
        models.sessions = led.sessions;
        models.sessions_provider = led.sessions_provider;
        models.sessions_effort = led.sessions_effort;
    }
    if said.1 {
        models.helpers = led.helpers;
        models.helpers_provider = led.helpers_provider;
        models.helpers_effort = led.helpers_effort;
    }
    models.follow_former();
}

/// The model `model` as `provider` lists it, once `provider` can run now on `account` (the active one
/// when none is named) and offers it with `effort`; why not, said as for a session.
pub(crate) fn checked_on(
    daemon: &Daemon,
    provider: &str,
    account: Option<&str>,
    model: Option<String>,
    effort: Option<String>,
) -> Result<Option<String>, Failure> {
    let mut accounts = crate::accounts::active_tree(&daemon.paths)?;
    if let Some(account) = account {
        accounts.set(provider, account);
    }
    let named = model.is_some();
    let asked = crate::providers::Asked {
        provider: Some(provider.to_owned()),
        model: model.or_else(|| crate::providers::default_model(daemon, provider)),
        effort,
    };
    let (_, chosen) =
        crate::providers::choose_on(daemon, &own_place(daemon, ""), asked, &accounts)?;
    let account = crate::accounts::counted(accounts.on(provider));
    account_checked(daemon, provider, Some(&account))?;
    Ok(chosen.model.filter(|_| named))
}

/// Checks the models of what a bot launches, those of a provider they name and that are not what they
/// were (`had`): one its provider does not offer would fail every launch, unsaid.
pub(crate) fn launched_checked(
    daemon: &Daemon,
    models: &mut Models,
    account: Option<&str>,
    had: &Models,
) -> Result<(), Failure> {
    if let Some(why) = models.lines_refusal() {
        return Err(Failure::new("invalid-params", why));
    }
    let own = models.bot_provider.clone();
    let was = |provider: &Option<String>| provider.clone().or_else(|| had.bot_provider.clone());
    for (lines, had) in [
        (&mut models.sessions_models, &had.sessions_models),
        (&mut models.helpers_models, &had.helpers_models),
    ] {
        // The usual one is the former setting, checked below.
        for line in lines.iter_mut().skip(1) {
            let kept = |had: &ModelLine| {
                (was(&had.provider), &had.model, &had.effort)
                    == (was(&line.provider), &line.model, &line.effort)
            };
            let Some(named) = line.provider.clone().filter(|_| !had.iter().any(kept)) else {
                continue;
            };
            let account = account.filter(|_| Some(&named) == own.as_ref());
            let (model, effort) = (Some(line.model.clone()), line.effort.clone());
            if let Some(model) = checked_on(daemon, &named, account, model, effort)? {
                line.model = model;
            }
        }
    }
    let (sessions_effort, helpers_effort) = (&models.sessions_effort, &models.helpers_effort);
    for (provider, model, effort, had) in [
        (
            &models.sessions_provider,
            &mut models.sessions,
            sessions_effort,
            (&had.sessions_provider, &had.sessions, &had.sessions_effort),
        ),
        (
            &models.helpers_provider,
            &mut models.helpers,
            helpers_effort,
            (&had.helpers_provider, &had.helpers, &had.helpers_effort),
        ),
    ] {
        let Some(named) = provider else {
            continue;
        };
        if (was(provider), &*model, effort) == (was(had.0), had.1, had.2) {
            continue;
        }
        let account = account.filter(|_| Some(named) == own.as_ref());
        *model = checked_on(daemon, named, account, model.clone(), effort.clone())?;
    }
    // As the provider lists it, in both.
    for (lines, model) in [
        (&mut models.sessions_models, &models.sessions),
        (&mut models.helpers_models, &models.helpers),
    ] {
        if let (Some(first), Some(model)) = (lines.first_mut(), model) {
            first.model.clone_from(model);
        }
    }
    Ok(())
}

/// Why a bot cannot be given `account`, one `provider` has on this machine and signed in, or the
/// active one (`None`).
fn account_checked(daemon: &Daemon, provider: &str, account: Option<&str>) -> Result<(), Failure> {
    let Some(account) = account else {
        return Ok(());
    };
    match crate::accounts::cannot_run(&daemon.paths, provider, account) {
        None => Ok(()),
        Some(why) => Err(Failure::refused(
            why.replace(crate::accounts::START_AGAIN, "then choose it again"),
        )),
    }
}

/// Has `bot` run on the provider and the account its settings say, the active one when they name
/// none. Whether it is to change.
fn on_its_place(daemon: &Arc<Daemon>, bot: &Bot) -> Result<bool, Failure> {
    let record = crate::agents::find(daemon, &bot.id)?;
    let provider = provider_of(bot, &record);
    let account = match &bot.account {
        Some(account) => account.clone(),
        None => crate::accounts::active(&daemon.paths, provider)?,
    };
    let next = Next {
        provider: (provider != record.provider).then(|| provider.to_owned()),
        account,
    };
    crate::agents::change_place(daemon, &bot.id, &next)
}

/// The active account may be another one: the bots that name none run on it from now on. How many
/// follow it.
pub fn follow_active_account(daemon: &Arc<Daemon>) -> usize {
    let bots = daemon.read(|store| store.bots()).unwrap_or_default();
    let mut follow = 0;
    for bot in bots.iter().filter(|bot| bot.account.is_none()) {
        match on_its_place(daemon, bot) {
            Ok(changes) => follow += usize::from(changes),
            Err(failure) => eprintln!("flottille daemon: bot {}: {}", bot.id, failure.message),
        }
    }
    follow
}

/// A bot of before the accounts were its settings' keeps the one it runs on: named when it is not
/// the active one, so that nothing moves by itself. The others follow the active one, which the
/// user may have changed in its file since.
pub fn settle_accounts(daemon: &Arc<Daemon>) {
    for id in daemon
        .read(|store| store.bots_with_no_account_said())
        .unwrap_or_default()
    {
        let Ok(Some(record)) = daemon.read(|store| store.agent(&id)) else {
            continue;
        };
        let Ok(active) = crate::accounts::active(&daemon.paths, &record.provider) else {
            return;
        };
        let on = crate::accounts::of(&record);
        let named = (on != active).then_some(on);
        let _ = daemon.write(|store| {
            store.say_bot_account(&id, named.as_deref())?;
            Ok(((), None::<flottille_core::protocol::Event>))
        });
    }
    follow_active_account(daemon);
}

/// Gives each bot of before whose look is a face its eyes, its temper and the hat of its role, once
/// (`docs/bots.md`, "Its look"): the store keeps that it was. A face whose look lost what it wore (a
/// former build ran meanwhile) gets that back instead.
pub fn give_own_faces(daemon: &Daemon) {
    // Read and written at once: a change that comes meanwhile is not written over.
    let given = daemon.write(|store| {
        let mut given = Vec::new();
        for mut bot in store.bots()? {
            let style = bot.look.style();
            let look = match store.bot_worn(&bot.id)? {
                Some(worn) => bot.look.clone().with_style(style.over(&worn)),
                None if style != FaceStyle::default() => continue,
                None => match crate::looks::of_its_own(&bot) {
                    Some(look) => look,
                    None => continue,
                },
            };
            if look != bot.look {
                bot.look = look;
                store.update_bot(&bot, None)?;
                given.push(bot);
            }
        }
        Ok((given, None::<flottille_core::protocol::Event>))
    });
    match given {
        Ok(given) => given.iter().for_each(|bot| updated(daemon, Some(bot))),
        Err(error) => eprintln!("flottille daemon: the bots' own faces: {error}"),
    }
}

/// Moves the face of each bot that exists to the new pieces, once (`docs/bots.md`, "Its look"): the
/// store keeps the one it had beside it, for a build of before.
pub fn move_faces(daemon: &Daemon) {
    let moved = daemon.write(|store| {
        let mut moved = Vec::new();
        for mut bot in store.bots_not_moved()? {
            let look = bot.look.redrawn();
            store.move_bot(&bot.id, look.as_ref())?;
            if let Some(look) = look {
                bot.look = look;
                moved.push(bot);
            }
        }
        Ok((moved, None::<flottille_core::protocol::Event>))
    });
    match moved {
        Ok(moved) => moved.iter().for_each(|bot| updated(daemon, Some(bot))),
        Err(error) => eprintln!("flottille daemon: the bots' new faces: {error}"),
    }
}

/// The look asked of `bot`, which may say a part of a face alone: with its head and its colour both
/// it is a whole one (no mouth said is none), else what is missing is as the bot has it, and so is
/// a mouth said null.
fn look_asked(mut look: Value, bot: &Bot) -> Result<Look, Failure> {
    if let Some(face) = look.get_mut("face").and_then(Value::as_object_mut)
        && !(face.contains_key("head")
            && face.contains_key("colour")
            && face.get("mouth") != Some(&Value::Null))
    {
        let Look::Face {
            head,
            colour,
            mouth,
            ..
        } = &bot.look
        else {
            return Err(Failure::new(
                "invalid-params",
                "it has no face to change a part of: say its head and its colour too",
            ));
        };
        face.retain(|_, said| !said.is_null());
        for (key, had) in [
            ("head", json!(head)),
            ("colour", json!(colour)),
            ("mouth", json!(mouth)),
        ] {
            face.entry(key).or_insert(had);
        }
    }
    Ok(serde_json::from_value(look)?)
}

fn mode_of(daemon: &Daemon, asked: Option<&str>) -> Result<GateMode, Failure> {
    match asked {
        Some(text) => GateMode::parse(text).ok_or_else(|| {
            Failure::new(
                "invalid-params",
                format!("there is no mode {text}: the modes are ask, auto and full"),
            )
        }),
        None => crate::providers::new_session_mode(daemon),
    }
}

/// The picture of a look, as the 128 px square PNG Flottille keeps.
fn picture_of(data: &str) -> Result<Vec<u8>, Failure> {
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(data.trim())
        .map_err(|_| Failure::new("invalid-params", "the picture is not base64"))?;
    let mime = crate::pictures::sniffed(&bytes)
        .ok_or_else(|| Failure::refused("the picture is not a PNG, JPEG, GIF or WebP"))?;
    flottille_core::images::thumbnail(mime, &bytes, (bot::PICTURE_SIDE, bot::PICTURE_SIDE))
        .map_err(|_| Failure::refused("the picture cannot be read"))
}

/// The picture `look` comes with, once the look is checked: a face's names are those that exist, or
/// what the bot `had` already.
fn look_checked(
    look: &Look,
    had: &FaceStyle,
    picture: Option<&str>,
) -> Result<Option<Vec<u8>>, Failure> {
    if let Some(why) = look.refusal_over(had) {
        return Err(Failure::new("invalid-params", why));
    }
    match (look, picture) {
        (Look::Picture(_), Some(data)) => Ok(Some(picture_of(data)?)),
        (Look::Picture(_), None) => Err(Failure::new(
            "invalid-params",
            "a picture look comes with its picture",
        )),
        (_, Some(_)) => Err(Failure::new(
            "invalid-params",
            "a picture is given only with a picture look",
        )),
        _ => Ok(None),
    }
}

/// The agent record a bot runs on: a root of no project, in its own folder (`place`), with a
/// root's tools but those it has no use of, in its mode, its instructions its own.
fn record(daemon: &Arc<Daemon>, bot: &Bot, project: &Project) -> Result<Agent, Failure> {
    let mut agent = crate::agents::made(
        daemon,
        project,
        crate::agents::New {
            id: Some(bot.id.clone()),
            workspace: None,
            preparing: false,
            role: &roles::BOT,
            parent: None,
            title: None,
            brief: String::new(),
            provider: bot.models.bot_provider.clone(),
            model: bot.models.bot.clone(),
            effort: bot.models.bot_effort.clone(),
            gate_mode: Some(bot.mode),
            launched_by: None,
            led: false,
            launched: None,
            routine: None,
            account: None,
        },
        Vec::new(),
    )?;
    agent.state = AgentState::Idle;
    agent.instructions = instructions(daemon, bot, project);
    let provider = crate::providers::of(&agent).map_err(Failure::refused)?;
    bot_tools(daemon, provider, bot, &mut agent.tools);
    Ok(agent)
}

/// A root's tools as a bot has them: those it has no use of left out, the forge and the tracker
/// when a project of its scope declares one or is another machine's, and `sessions`, the roots of
/// its scope.
pub fn bot_tools(
    daemon: &Daemon,
    provider: &crate::providers::Provider,
    bot: &Bot,
    tools: &mut Vec<String>,
) {
    // Read without the projects' lock, which a project's change holds while it gives the bots
    // their tools.
    let covered: Vec<Project> = flottille_core::registry::Registry::new(&daemon.paths)
        .load_all()
        .map(|loaded| loaded.projects)
        .unwrap_or_default()
        .into_iter()
        .filter(|project| bot.scope.covers(&project.name))
        .collect();
    // What a project of another machine declares is known there alone, and said by its answer.
    let elsewhere = crate::link::lists_elsewhere(daemon)
        .iter()
        .flat_map(|list| list["projects"].as_array().into_iter().flatten())
        .filter_map(|project| project["name"].as_str())
        .any(|name| bot.scope.covers(name) && covered.iter().all(|project| project.name != name));
    let forge = elsewhere
        || covered
            .iter()
            .any(|project| project.repositories.iter().any(|r| r.forge.is_some()));
    let tracker = elsewhere || covered.iter().any(|project| project.tracker.is_some());
    let vault = elsewhere
        || covered
            .iter()
            .any(|project| crate::vault::listed_to(daemon, project));
    with_bot_tools(provider, (forge, tracker, vault), tools);
}

/// A root's `tools` as a bot has them, its scope declaring a forge or a tracker, or seeing an entry
/// of the vault, or not.
fn with_bot_tools(
    provider: &crate::providers::Provider,
    (forge, tracker, vault): (bool, bool, bool),
    tools: &mut Vec<String>,
) {
    tools.retain(|tool| {
        provider
            .tool_of(tool)
            .is_none_or(|t| !LEFT_OUT.contains(&t))
    });
    for (given, tool) in [
        (forge, "forge"),
        (tracker, "tickets"),
        (vault, "vault"),
        (true, SESSIONS),
        (true, crate::bot_tell::TOOL),
        (true, NOTEBOOK),
        (true, crate::bot_tasks::TOOL),
        (true, crate::bot_history::TOOL),
        (true, CREATE),
        (true, crate::bot_talk::LIST),
        (true, crate::bot_talk::SEND),
        (true, crate::listens::TOOL),
    ] {
        let named = format!("{}{tool}", provider.tool_prefix);
        if given && !tools.contains(&named) {
            tools.push(named);
        }
    }
}

/// The bot whose agent record this is, when it is one.
pub fn of_record(daemon: &Daemon, id: &str) -> Option<Bot> {
    daemon.read(|store| store.bot(id)).ok().flatten()
}

/// The scope of the bot `caller` acts as: a bot of this machine, or the stand-in of a bot of
/// another, whose scope its call carried (`stood_in`). `None` for any other agent.
fn scope_of(daemon: &Daemon, caller: &str) -> Option<Scope> {
    if let Some(bot) = of_record(daemon, caller) {
        return Some(bot.scope);
    }
    crate::across::is_stand_in(caller)
        .then(|| daemon.bots.stand_ins.lock().unwrap().get(caller).cloned())
        .flatten()
}

/// Whether the agent `caller` acts as a bot: one of this machine, or the stand-in of one of
/// another.
pub fn acts_as_bot(daemon: &Daemon, caller: &str) -> bool {
    scope_of(daemon, caller).is_some()
}

/// Whether the agent `caller` is a bot whose scope covers `project`: there it reads, writes to and
/// ends every root session with no leave of its own (`docs/bots.md`, "Its scope"), on its machine
/// and on every other alike.
pub fn covers(daemon: &Daemon, caller: &str, project: &str) -> bool {
    scope_of(daemon, caller).is_some_and(|scope| scope.covers(project))
}

/// Whether the agent `caller` is a bot whose scope covers the session `id` of `project`: that
/// project is of its scope, or it launched the session from one that is, which the machine it runs
/// on calls otherwise (`docs/bots.md`, "Its scope").
pub fn covers_session(daemon: &Daemon, caller: &str, id: &str, project: &str) -> bool {
    scope_of(daemon, caller).is_some_and(|scope| reaches(daemon, &scope, caller, id, project))
}

/// [`covers_session`], of the scope `scope` of the bot `caller`.
fn reaches(daemon: &Daemon, scope: &Scope, caller: &str, id: &str, project: &str) -> bool {
    scope.covers(project)
        || crate::launches::named_from(daemon, caller, id)
            .is_some_and(|project| scope.covers(&project))
}

/// The scope of the bot `caller`, as its calls to another machine carry it; `None` for a session.
pub fn carried(daemon: &Daemon, caller: &str) -> Option<flottille_link::BotScope> {
    let bot = of_record(daemon, caller)?;
    Some(flottille_link::BotScope {
        home_of_before: said_to_before(daemon, &bot.scope),
        all: bot.scope == Scope::All,
        projects: match bot.scope {
            Scope::All => Vec::new(),
            Scope::Projects(projects) => projects,
        },
        tasks: Vec::new(),
    })
}

/// The project a machine of an earlier 0.7 build is told is the bot's home, which it requires and
/// takes as covered: the first of its scope, so that it covers no more than the scope does.
pub fn said_to_before(daemon: &Daemon, scope: &Scope) -> String {
    match scope {
        Scope::Projects(projects) => projects.first().cloned(),
        Scope::All => known_projects(daemon).into_iter().next(),
    }
    .unwrap_or_default()
}

/// The scope a call of a bot of another machine carries.
pub(crate) fn scope_carried(bot: &flottille_link::BotScope) -> Scope {
    match bot.all {
        true => Scope::All,
        false => Scope::Projects(bot.projects.clone()),
    }
}

/// The stand-in `stand_in` of a caller of another machine called with `bot`: the scope its bot
/// covers, through which this machine judges its calls as its own machine does; none for a
/// session's.
pub fn stood_in(daemon: &Daemon, stand_in: &str, bot: Option<&flottille_link::BotScope>) {
    let mut stand_ins = daemon.bots.stand_ins.lock().unwrap();
    match bot {
        Some(bot) => {
            stand_ins.insert(stand_in.to_owned(), scope_carried(bot));
        }
        None => {
            stand_ins.remove(stand_in);
        }
    }
}

/// Forgets the scopes of the stand-ins this machine no longer keeps (`across::drop_old`).
pub fn forget_stand_ins(daemon: &Daemon) {
    let ids: Vec<String> = daemon
        .bots
        .stand_ins
        .lock()
        .unwrap()
        .keys()
        .cloned()
        .collect();
    let gone: Vec<String> = ids
        .into_iter()
        .filter(|id| matches!(daemon.read(|store| store.agent(id)), Ok(None)))
        .collect();
    let mut stand_ins = daemon.bots.stand_ins.lock().unwrap();
    for id in gone {
        stand_ins.remove(&id);
    }
}

/// What a bot's launch of a `handed` session is refused with, whatever its role or reason says
/// (#2121): a session handed over reports and asks to no one the bot hears.
const NO_HANDED: &str = "refused: every session a bot launches is its child; the user starts a \
    session of their own from the window";

/// The refusal of a call outside the scope.
fn outside(scope: &Scope, project: &str) -> String {
    let said = scope.said();
    format!(
        "refused: {project} is not in this bot's scope ({said}): the user changes it in the \
         bot's settings"
    )
}

/// The argument a bot names a project of its scope with: `in_project` for `tickets`, whose
/// `project` is the tracker's, and for `vault`, whose `project` says whose an entry is.
fn project_key(tool: &str) -> &'static str {
    match tool {
        "tickets" | "vault" => "in_project",
        _ => "project",
    }
}

/// The project a bot's call names (`project_key`), as given.
pub fn project_named<'a>(tool: &str, args: &'a Value) -> Option<&'a str> {
    match tool {
        "forge" | "workspace" | "routine" | "sessions" | "session_read" | "session_send"
        | "agent_launch" | "fs_read" | "fs_list" | "search" | "tickets" | "vault" | "review"
        | "run" | "run_status" => {}
        _ if shows_a_path(tool, args) || reads_rules(tool, args) => {}
        _ => return None,
    }
    args[project_key(tool)]
        .as_str()
        .map(str::trim)
        .filter(|project| !project.is_empty())
}

/// The project of the session `id`, of this machine or of another that lists it.
fn project_of_session(daemon: &Daemon, id: &str) -> Option<String> {
    if let Some(session) = daemon.read(|store| store.agent(id)).ok().flatten() {
        return Some(session.project);
    }
    crate::across::sessions_elsewhere(daemon, None)
        .into_iter()
        .find(|away| away.session.id == id)
        .map(|away| away.session.project)
}

/// Why a bot's call is refused before anything is asked: it names a project, or a session of this
/// machine or of another, out of its scope. `None` for every other call, and for every call of an
/// agent that is no bot.
pub fn refusal(daemon: &Daemon, caller: &str, tool: &str, args: &Value) -> Option<String> {
    let Some(scope) = scope_of(daemon, caller) else {
        if tool == CREATE {
            return Some(NOT_A_BOT.to_owned());
        }
        // The rules of another project it works with are any session's to read.
        if reads_rules(tool, args) {
            return not_placed(daemon, caller, tool, args);
        }
        // A session acts in its own project: another is a bot's to name.
        return (in_a_project(tool, args) && project_named(tool, args).is_some()).then(|| {
            format!(
                "refused: only a bot names another project to {tool}: yours is the one you work \
                 in; a session of the other project does its work there"
            )
        });
    };
    // What it creates never has more leave than it has.
    if tool == CREATE
        && let Some(creator) = creator(daemon, caller)
        && let Some(why) = beyond(&creator, args)
    {
        return Some(why);
    }
    if tool == "agent_launch" && args["kind"] == "handed" {
        return Some(NO_HANDED.to_owned());
    }
    if let Some(why) = crate::bot_models::refusal(daemon, caller, tool, args) {
        return Some(why);
    }
    // A session a bot launches serves one of its tasks, which it is attached to; its own agents
    // serve none.
    if tool == "agent_launch"
        && crate::tree::starts_session(args)
        && !crate::across::is_stand_in(caller)
        && let Some(why) = crate::bot_tasks::launch_refusal(daemon, caller, args)
    {
        return Some(why);
    }
    // A bot's watch belongs to one of its open tasks (#2126).
    if !crate::across::is_stand_in(caller)
        && let Some(why) = crate::bot_tasks::watch_refusal(daemon, caller, tool, args)
    {
        return Some(why);
    }
    // A call of a project names it when its scope has more than one: no hidden default.
    // The workspace of a session it launched on another machine is that session's.
    if needs_a_project(tool, args)
        && project_named(tool, args).is_none()
        && !crate::across::removes_a_launch_s(daemon, caller, tool, args)
    {
        return Some(match projects_in(daemon, &scope).as_slice() {
            [] => NO_PROJECT_YET.to_owned(),
            projects => format!("refused: name the project: one of {}", projects.join(", ")),
        });
    }
    if let Some(project) = project_named(tool, args)
        && !scope.covers(project)
    {
        return Some(outside(&scope, project));
    }
    if let Some(why) = not_placed(daemon, caller, tool, args) {
        return Some(why);
    }
    let field = match tool {
        "session_read" | "session_send" => "session",
        "agent_stop" => "agent_id",
        _ => return None,
    };
    let id = args[field].as_str()?.trim();
    let project = project_of_session(daemon, id)?;
    (!reaches(daemon, &scope, caller, id, &project)).then(|| outside(&scope, &project))
}

/// Why a call that acts in the project it names cannot be played there, here or on the machine that
/// has it.
fn not_placed(daemon: &Daemon, caller: &str, tool: &str, args: &Value) -> Option<String> {
    match whereabouts(daemon, caller, tool, args) {
        Some(Where::Refused(why)) => return Some(why),
        Some(Where::There(..)) => return None,
        Some(Where::Here) | None => {}
    }
    // A `workspace` that names a machine is said what that does (`across::removal_aimed`).
    if in_a_project(tool, args)
        && args["machine"].is_null()
        && let Some(project) = project_named(tool, args)
        && let Err(failure) = projects::load_project(daemon, project)
    {
        return Some(match failure.code {
            "not-found" => format!("refused: no project named {project}"),
            _ => format!("refused: {}", failure.message),
        });
    }
    None
}

/// What a call that acts in a project is refused with while the user's machines have none.
const NO_PROJECT_YET: &str = "refused: there is no project yet: the user adds a project first";

/// Whether a bot's call acts in a project, which it names unless its scope has only one. A line it
/// runs acts in its own folder when it names none; a review of a session it leads is in that
/// session's project.
fn needs_a_project(tool: &str, args: &Value) -> bool {
    let given = |key: &str| !args[key].is_null();
    match tool {
        "forge" | "tickets" | "workspace" | "routine" | "agent_launch" | "vault" => true,
        "project" => reads_rules(tool, args),
        "review" => {
            matches!(args["action"].as_str(), Some("start" | "stop")) && given("pull_request")
        }
        // `command` is `task`'s name of before.
        "run" => given("task") || given("command") || given("machine"),
        "run_status" => given("machine"),
        _ => false,
    }
}

/// Whether a bot's call of `tool` that names a project of its scope is played in that project's
/// main checkout: here (`placed`), or on the machine that has it (`placed_there`).
pub fn in_a_project(tool: &str, args: &Value) -> bool {
    matches!(
        tool,
        "forge" | "workspace" | "tickets" | "routine" | "vault" | "review" | "run" | "run_status"
    ) || reads_a_path(tool, args)
        || reads_rules(tool, args)
}

/// Whether a call reads the rules of a project (`project` `rules`), which a session too names
/// another one to.
fn reads_rules(tool: &str, args: &Value) -> bool {
    tool == "project" && args["action"] == "rules"
}

/// Whether a call hands the user a file or a folder by its path (`web` `show_link`), which is
/// judged and placed as the read of it (#2180).
fn shows_a_path(tool: &str, args: &Value) -> bool {
    tool == "web" && crate::show::is(args) && args["path"].is_string()
}

/// Whether a call takes a path of the project it names: a read, or a path shown.
fn reads_a_path(tool: &str, args: &Value) -> bool {
    READS.contains(&tool) || shows_a_path(tool, args)
}

/// Where a bot's call that names a project is played.
enum Where {
    Here,
    /// On another machine: its key, as hex, and its name.
    There(String, String),
    Refused(String),
}

/// What a project a launch brings to `machine` gives, and what the user does to have more
/// (`docs/remote.md`, "What travels").
pub(crate) fn brought(machine: &str) -> String {
    format!(
        "A project a launch brings has no remote there: its sessions cannot push nor open a pull \
         request, and their commits come back here, on \
         refs/flottille/machines/{machine}/<launch>/<branch>, to be merged and pushed from here. \
         For sessions there to open their pull requests themselves, the user adds the project on \
         {machine}: Add a project (+ beside Projects) in the window, then On which machine?, or \
         flottille --machine {machine} project add <folder>."
    )
}

/// Where the call of the bot `caller` that names a project of its scope is played: on the machine
/// it names (`machine`), otherwise on this one when it has the project, else on the one that does.
/// Other machines that have different projects of that name (`docs/remote.md`, "The same project")
/// are the bot's to tell apart: refused, naming them. `None` for any other call, for a project no machine has or
/// whose file cannot be used, and for a caller of another machine, whose own sends its calls.
fn whereabouts(daemon: &Daemon, caller: &str, tool: &str, args: &Value) -> Option<Where> {
    let launches = tool == "agent_launch";
    let names_one =
        is_bot(daemon, caller) || (reads_rules(tool, args) && !crate::across::is_stand_in(caller));
    if !(in_a_project(tool, args) || launches) || !names_one {
        return None;
    }
    let project = project_named(tool, args)?;
    let here = match projects::load_project(daemon, project) {
        // A launch in a project of this machine is made here, or in a copy of it on the machine
        // it names (`launches::launch`).
        Ok(_) if launches => return None,
        Ok(_) => true,
        Err(failure) if failure.code == "not-found" => false,
        Err(_) => return None,
    };
    let own = crate::across::own_name(daemon).unwrap_or_else(|| "this machine".to_owned());
    let holders = crate::link::holders_of(daemon, project);
    let names = || {
        let mut names: Vec<&str> = here.then_some(own.as_str()).into_iter().collect();
        names.extend(holders.iter().map(|holder| holder.name.as_str()));
        names.join(", ")
    };
    let machine = args["machine"]
        .as_str()
        .map(str::trim)
        .filter(|machine| !machine.is_empty());
    if let Some(machine) = machine {
        // The workspace of a session it launched there is removed as that session's.
        if crate::across::removal_aimed(daemon, caller, tool, args)
            .is_some_and(|aimed| aimed.is_ok())
        {
            return None;
        }
        if here && machine == own {
            return Some(Where::Here);
        }
        if let Some(holder) = holders.iter().find(|holder| holder.name == machine) {
            return Some(Where::There(holder.key.clone(), holder.name.clone()));
        }
        // What `workspace` does with `machine` is said by itself.
        if tool == "workspace" || (!here && holders.is_empty()) {
            return (tool != "workspace")
                .then(|| Where::Refused(format!("refused: no project named {project}")));
        }
        // A launch from here takes it to any machine that runs agents.
        let brings = here
            && is_bot(daemon, caller)
            && crate::link::projects_elsewhere(daemon)
                .iter()
                .any(|runner| runner.name == machine);
        return Some(Where::Refused(match brings {
            true => format!(
                "refused: {machine} has no project {project}. To work in it there, agent_launch \
                 with machine {machine} takes it there at once, code and settings: nothing is to \
                 be added by hand; {}. For this call, name one that has it as machine ({}). {}",
                crate::starts::SAY_IT,
                names(),
                brought(machine)
            ),
            false => format!(
                "refused: {machine} has no project {project}: name one that has it as machine ({})",
                names()
            ),
        }));
    }
    if here {
        return Some(Where::Here);
    }
    let mut remotes = holders.iter().map(|holder| &holder.remotes);
    let first = remotes.next()?;
    if holders.len() > 1 && (first.is_empty() || remotes.any(|remotes| remotes != first)) {
        return Some(Where::Refused(format!(
            "refused: {project} is not known to be the same project on {}: their repositories' \
             remotes differ, or one has none. Say which one with machine",
            names()
        )));
    }
    let holder = holders
        .iter()
        .find(|holder| holder.linked)
        .or(holders.first())?;
    Some(Where::There(holder.key.clone(), holder.name.clone()))
}

/// The project a bot's call names that is played on another machine, with that machine's key and
/// name (`whereabouts`): as `placed` plays it here.
pub fn placed_there(
    daemon: &Daemon,
    caller: &str,
    tool: &str,
    args: &Value,
) -> Option<(String, (String, String))> {
    match whereabouts(daemon, caller, tool, args)? {
        Where::There(key, name) => Some((project_named(tool, args)?.to_owned(), (key, name))),
        Where::Here | Where::Refused(_) => None,
    }
}

/// The call of a bot's tool that acts in a project (`in_a_project`), which names one of its
/// scope: the grant of that project's main checkout, and the arguments without the project, so that the
/// tool, the gate and the result are that project's as they are for its own sessions. `None` for
/// any other call.
pub fn placed(
    daemon: &Daemon,
    grant: &crate::mcp::Grant,
    tool: &str,
    args: &Value,
) -> Option<(crate::mcp::Grant, Value)> {
    // A full path shown with no project is placed as its read when it is judged (`show`).
    if READS.contains(&tool) || (shows_a_path(tool, args) && project_named(tool, args).is_some()) {
        return read_placed(daemon, grant, tool, args);
    }
    if !in_a_project(tool, args) || shows_a_path(tool, args) {
        return None;
    }
    let project = project_named(tool, args)?.to_owned();
    // A stand-in that names one is a bot's: `refusal` refused any other, but to read its rules.
    if !is_bot(daemon, &grant.agent)
        && !crate::across::is_stand_in(&grant.agent)
        && !reads_rules(tool, args)
    {
        return None;
    }
    let mut args = here_named(daemon, args);
    args.as_object_mut()?.remove(project_key(tool));
    let project = projects::load_project(daemon, &project).ok()?;
    let place = crate::place::Place::main(&project, project.folder.clone());
    Some((
        crate::mcp::Grant {
            place,
            ..grant.clone()
        },
        args,
    ))
}

/// `args` without the `machine` that names this one, which no tool takes.
fn here_named(daemon: &Daemon, args: &Value) -> Value {
    let mut args = args.clone();
    if let Some(given) = args.as_object_mut()
        && given
            .get("machine")
            .and_then(Value::as_str)
            .is_some_and(|name| crate::across::own_name(daemon).as_deref() == Some(name.trim()))
    {
        given.remove("machine");
    }
    args
}

/// The tools a bot reads with, which take a project of its scope as `forge` does (#2130).
const READS: [&str; 3] = ["fs_read", "fs_list", "search"];

/// A bot's read (`fs_read`, `fs_list`, `search`) that names a project of its scope, or a full path
/// in one (`path`, or `search`'s `repository`; `~` is its home): in that project's main checkout,
/// so that the gate judges it as that project's sessions' reads (#2130). A full path anywhere else
/// stays outside its folder, judged as any read outside an agent's place.
fn read_placed(
    daemon: &Daemon,
    grant: &crate::mcp::Grant,
    tool: &str,
    args: &Value,
) -> Option<(crate::mcp::Grant, Value)> {
    let mut args = here_named(daemon, args);
    let project = match args.as_object_mut()?.remove("project") {
        Some(named) => projects::load_project(daemon, named.as_str()?.trim()).ok()?,
        None => {
            let field = if tool == "search" {
                "repository"
            } else {
                "path"
            };
            let given = args[field].as_str()?;
            let named = match (given.strip_prefix('~'), &grant.place.home) {
                (Some(rest), Some(home)) if rest.is_empty() || rest.starts_with('/') => {
                    home.join(rest.trim_start_matches('/'))
                }
                _ => PathBuf::from(given),
            };
            if !named.is_absolute() {
                return None;
            }
            // The path without `..` only chooses the project: the tool resolves the path as
            // written, a link before the `..` after it followed first.
            let scope = of_record(daemon, &grant.agent)?.scope;
            let (project, _) = project_at(daemon, &scope, &named)?;
            if tool == "search" {
                // A repository is named by its path in the project, which a `..` is not.
                match named.strip_prefix(&project.folder).ok()?.to_str()? {
                    // The project's top: the place's own, whatever its repositories.
                    "" => args.as_object_mut()?.remove(field),
                    inside if !inside.split('/').any(|part| part == "..") => {
                        args.as_object_mut()?.insert(field.into(), json!(inside))
                    }
                    _ => return None,
                };
            } else {
                args[field] = json!(named);
            }
            project
        }
    };
    let place = crate::place::Place::main(&project, project.folder.clone());
    Some((
        crate::mcp::Grant {
            place,
            ..grant.clone()
        },
        args,
    ))
}

/// The project of `scope`, of this machine, whose main checkout the full path `named` is in, and
/// where it is there. The deepest: a project nested in another is its own.
fn project_at(daemon: &Daemon, scope: &Scope, named: &Path) -> Option<(Project, String)> {
    let chosen = crate::place::lexical(named);
    let project = projects_in(daemon, scope)
        .iter()
        .filter_map(|name| projects::load_project(daemon, name).ok())
        .filter(|project| chosen.starts_with(&project.folder))
        .max_by_key(|project| project.folder.components().count())?;
    let inside = chosen.strip_prefix(&project.folder).ok()?;
    let inside = inside.to_str()?.to_owned();
    Some((project, inside))
}

/// `named`, its `~` being the user's home.
fn full_path(named: &str) -> PathBuf {
    let home = std::env::var_os("HOME").map(PathBuf::from);
    from_home(Path::new(""), named, home.as_deref())
}

/// Where the project's checks of a git line run: the place of the project it works in, and the
/// repository there with its folder.
pub struct CheckedIn {
    pub place: crate::place::Place,
    pub repository: String,
    pub folder: PathBuf,
}

impl CheckedIn {
    /// `place`, in the deepest of its repositories that holds `at`, else at its top.
    fn of(place: crate::place::Place, at: &Path, led: &crate::git::held::Led) -> CheckedIn {
        let (repository, folder) = place
            .repositories
            .iter()
            .filter(|(_, folder)| at.starts_with(led.at(folder)))
            .max_by_key(|(_, folder)| folder.components().count())
            .cloned()
            .unwrap_or_else(|| (".".to_owned(), place.root.clone()));
        CheckedIn {
            place,
            repository,
            folder,
        }
    }
}

/// A path as the disk has it, or as it is when it is not there.
fn real(path: &Path) -> PathBuf {
    std::fs::canonicalize(path).unwrap_or_else(|_| path.to_owned())
}

/// Where the checks of the line `words`, which the bot `bot` runs from `from` in its own place
/// `own`, run: for each git command of it that may commit or push, the workspace or the project
/// its folder is in, of the user's whatever the bot's scope (the checks are the user's), else the
/// scope's only project. None for a folder of no project; a refusal when the project cannot be
/// told.
pub async fn checked_in(
    daemon: &Daemon,
    bot: &str,
    own: &crate::place::Place,
    from: &Path,
    words: &[String],
) -> Result<Vec<CheckedIn>, String> {
    use crate::message_checks::{commits_after_all, makes_no_commit, pushes};
    let mut found: Vec<CheckedIn> = Vec::new();
    const NOTHING: &str = "nothing was committed nor pushed";
    let gits: Vec<_> = crate::message_checks::gits(own, from, words)
        .await
        .map_err(|why| format!("refused: {why}; {NOTHING}"))?
        .into_iter()
        .filter(|git| pushes(git) || !makes_no_commit(git))
        .collect();
    if gits.is_empty() {
        return Ok(found);
    }
    let unread = |why: String| {
        format!(
            "refused: the user's projects cannot be read, so their checks cannot run ({why}); {NOTHING}"
        )
    };
    let loaded = flottille_core::registry::Registry::new(&daemon.paths)
        .load_all()
        .map_err(|error| unread(error.to_string()))?;
    let workspaces = daemon
        .read(|store| store.workspaces(None))
        .map_err(|error| unread(error.to_string()))?;
    let scope = scope_of(daemon, bot).unwrap_or(Scope::All);
    let env = crate::runs::environment(daemon, own, ".").map_err(unread)?;
    let folders = loaded.projects.iter().map(|project| project.folder.clone());
    let led = crate::git::held::Led::of(
        folders.chain(workspaces.iter().map(|workspace| workspace.folder.clone())),
    )
    .await;
    for git in gits {
        // Its folder says nothing of a commit or a push another program, an option or a variable
        // leads elsewhere.
        let astray = match pushes(&git) {
            true => crate::commit_checks::pushes_elsewhere(&git),
            false if !commits_after_all(&git, &env).await => continue,
            false => crate::commit_checks::doubt(&git).is_some(),
        };
        let at = crate::message_checks::in_folder(&git.folder, |at| Ok(real(at)))
            .await
            .map_err(|why| format!("refused: {why}; {NOTHING}"))?;
        let within = |at: &Path| {
            loaded
                .projects
                .iter()
                .filter(|project| at.starts_with(led.at(&project.folder)))
                .max_by_key(|project| project.folder.components().count())
                .map(|project| crate::place::Place::main(project, project.folder.clone()))
        };
        let place = match astray {
            true => None,
            false => {
                let workspace = workspaces
                    .iter()
                    .filter(|workspace| at.starts_with(led.at(&workspace.folder)))
                    .max_by_key(|workspace| workspace.folder.components().count())
                    .map(|workspace| {
                        crate::place::Place::of_workspace(workspace, workspace.folder.clone())
                    });
                match workspace.or_else(|| within(&at)) {
                    Some(place) => Some(place),
                    // A worktree made outside the project is its repository's all the same.
                    None => match crate::commit_checks::repository_at(&at, &env).await {
                        Ok((common, _)) => within(&common),
                        Err(_) => None,
                    },
                }
            }
        };
        // It may be in one that does not answer, whose checks would not run.
        if place.is_none()
            && !astray
            && let Some(silent) = led.silent()
        {
            let why = format!("{} does not answer", silent.display());
            return Err(unread(why));
        }
        let place = place.or_else(|| {
            let only = projects_in(daemon, &scope);
            let [only] = only.as_slice() else {
                return None;
            };
            loaded
                .projects
                .iter()
                .find(|project| project.name == *only)
                .map(|project| crate::place::Place::main(project, project.folder.clone()))
        });
        let Some(place) = place else {
            // It may be the project of its scope whose file cannot be read, whose checks would not
            // run.
            if let Some(invalid) = loaded
                .invalid
                .iter()
                .find(|invalid| scope.covers(&invalid.name))
            {
                return Err(unread(invalid.to_string()));
            }
            if astray {
                return Err(format!(
                    "refused: Flottille cannot tell which project this git line works in, so \
                     its checks cannot run: give run its project, one of {}; {NOTHING}",
                    projects_in(daemon, &scope).join(", ")
                ));
            }
            continue;
        };
        let led =
            crate::git::held::Led::of(place.repositories.iter().map(|(_, folder)| folder.clone()))
                .await;
        if let Some(silent) = led.silent() {
            let why = format!("{} does not answer", silent.display());
            return Err(unread(why));
        }
        let checked = CheckedIn::of(place, &at, &led);
        if !found.iter().any(|known| {
            (&known.place.root, &known.repository) == (&checked.place.root, &checked.repository)
        }) {
            found.push(checked);
        }
    }
    Ok(found)
}

/// Where a call that takes a path of a project (a read, a path shown) finds it, as its
/// `agent.tool_served` says it (`read_in`): its folder and its user's home. `None` for any other
/// call, and for one of an agent that is no bot, whose paths are all its own place's.
pub fn read_in(
    daemon: &Daemon,
    grant: &crate::mcp::Grant,
    tool: &str,
    args: &Value,
) -> Option<Value> {
    (reads_a_path(tool, args) && acts_as_bot(daemon, &grant.agent))
        .then(|| json!({"root": grant.place.root, "home": grant.place.home}))
}

/// How many of a bot's last calls say where the paths of its message were read.
const READS_LOOKED_AT: usize = 200;

/// A path's origin: a place a bot read in.
pub struct ReadIn {
    /// The machine it is on, its key as hex and its name, and the project there; `None` here.
    pub there: Option<(String, String, String)>,
    /// What it named: a file, or the folder it listed or searched.
    path: PathBuf,
    home: Option<PathBuf>,
    /// The very file is named, not only a folder it is in.
    exact: bool,
}

/// Where the bot `bot` read last, newest first: its calls that took a path of a project, here or on
/// another machine, as their `agent.tool_served` says them (#2180).
pub fn last_reads(daemon: &Daemon, bot: &str) -> Vec<ReadIn> {
    daemon
        .read(|store| store.last_agent_events(bot, "agent.tool_served", READS_LOOKED_AT))
        .unwrap_or_default()
        .iter()
        .filter(|event| matches!(event.data["outcome"].as_str(), Some("ok" | "held")))
        .filter_map(|event| {
            let (said, args) = (&event.data["read_in"], &event.data["arguments"]);
            let root = PathBuf::from(said["root"].as_str()?);
            let tool = event.data["tool"].as_str()?;
            let home = said["home"].as_str().map(PathBuf::from);
            let base = root.join(args["repository"].as_str().unwrap_or_default());
            let named = args["path"].as_str().unwrap_or_default();
            let path = from_home(&base, named, home.as_deref());
            let there = match said["key"].as_str() {
                Some(key) => Some((
                    key.to_owned(),
                    said["machine"].as_str()?.to_owned(),
                    args["project"].as_str()?.trim().to_owned(),
                )),
                None => None,
            };
            Some(ReadIn {
                there,
                path: crate::place::lexical(&path),
                home,
                exact: !matches!(tool, "fs_list" | "search"),
            })
        })
        .collect()
}

/// `path` as `base` finds it, a `~` being `home`.
fn from_home(base: &Path, path: &str, home: Option<&Path>) -> PathBuf {
    match (path.strip_prefix("~/"), home) {
        (Some(rest), Some(home)) => home.join(rest),
        _ => base.join(path),
    }
}

/// The read of `reads` that says where the full path `named` of a message is: the last that named
/// that very file, else the last that listed or searched a folder it is in.
pub fn read_of<'a>(reads: &'a [ReadIn], named: &str) -> Option<&'a ReadIn> {
    let at = |read: &ReadIn| {
        crate::place::lexical(&from_home("/".as_ref(), named, read.home.as_deref()))
    };
    reads
        .iter()
        .find(|read| read.exact && at(read) == read.path)
        .or_else(|| {
            reads
                .iter()
                .find(|read| !read.exact && at(read).starts_with(&read.path))
        })
}

/// A bot's call as `placed` had it, its project named again: what a request held for the user
/// keeps, so that it is played in that project once allowed (`approvals`). Any other call as it is.
pub fn unplaced(daemon: &Daemon, grant: &crate::mcp::Grant, tool: &str, args: &Value) -> Value {
    let mut args = args.clone();
    if in_a_project(tool, &args)
        && !grant.place.project.is_empty()
        && project_named(tool, &args).is_none()
        && acts_as_bot(daemon, &grant.agent)
        && let Some(given) = args.as_object_mut()
    {
        given.insert(project_key(tool).to_owned(), json!(grant.place.project));
    }
    args
}

/// The tool that lists the root sessions of a bot's scope.
pub const SESSIONS: &str = "sessions";

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Sessions {
    project: Option<String>,
}

/// `sessions`: the user's sessions of the bot's scope (`tree::users_session`), or of one project of
/// it, a line each with its
/// project, its place, its state, its ticket and its pull request, the most recently active first.
pub fn sessions(daemon: &Daemon, grant: &crate::mcp::Grant, args: Value) -> crate::mcp::Outcome {
    use crate::mcp::Outcome;
    let asked: Sessions = match crate::mcp::arguments(SESSIONS, args) {
        Ok(asked) => asked,
        Err(refused) => return refused,
    };
    let Some(bot) = of_record(daemon, &grant.agent) else {
        return Outcome::Refused("refused: sessions is a bot's".into());
    };
    let wanted = asked.project.as_deref().map(str::trim);
    let roots = match daemon.read(|store| store.agents()) {
        Ok(agents) => agents,
        Err(error) => return Outcome::Failed(error.to_string()),
    };
    let mut roots: Vec<Agent> = roots
        .into_iter()
        .filter(|agent| {
            crate::tree::users_session(daemon, agent)
                && !agent.state.is_final()
                && bot.scope.covers(&agent.project)
                && wanted.is_none_or(|wanted| agent.project == wanted)
        })
        .collect();
    // Those other machines list, as theirs: a session is the same wherever it runs.
    let mut away = crate::across::sessions_elsewhere(daemon, None);
    away.retain(|away| {
        let session = &away.session;
        // One it launched is of the project it named, whatever that machine calls it.
        let of = |project: &str| {
            bot.scope.covers(project) && wanted.is_none_or(|wanted| project == wanted)
        };
        away.users
            && (of(&session.project)
                || crate::launches::named_from(daemon, &bot.id, &session.id)
                    .is_some_and(|project| of(&project)))
    });
    away.sort_by_key(|away| std::cmp::Reverse(away.session.exchanged_at));
    if roots.is_empty() && away.is_empty() {
        return Outcome::Done(match wanted {
            Some(project) => format!("No session of project {project} is open."),
            None => "No session of your scope is open.".to_owned(),
        });
    }
    roots.sort_by_key(|agent| {
        std::cmp::Reverse(
            agent
                .active_at
                .or(agent.exchanged_at)
                .unwrap_or(agent.created_at),
        )
    });
    let known = match crate::tree::Known::of_summaries(daemon, &roots) {
        Ok(known) => known,
        Err(failure) => return Outcome::Failed(failure.message),
    };
    let elsewhere = HashMap::new();
    let now = now_ms();
    let mut text = String::from(
        "The open root sessions of your scope, the most recently active first: <title> · <id> · \
         <project> · <place> · <state>, then its ticket and its pull request when it has them.",
    );
    for agent in &roots {
        let summary = crate::tree::summary_known(daemon, agent, &elsewhere, &known);
        let mut line = crate::session_name::line_in(agent, now);
        let subject = &summary["subject"];
        if subject["kind"] == "ticket"
            && let Some(key) = subject["key"].as_str()
        {
            line.push_str(&format!(" · ticket {key}"));
        }
        let pull = &subject["pull_request"];
        if let Some(number) = pull["number"].as_u64() {
            line.push_str(&format!(
                " · pull request #{number} {}",
                pull["state"].as_str().unwrap_or_default()
            ));
        }
        if let Some(waits) = summary["waits_for"].as_str() {
            line.push_str(&format!(" · {waits}"));
        } else if summary["waiting_on_answer"] == true {
            line.push_str(" · waits for an answer");
        }
        text.push_str("\n- ");
        text.push_str(&line);
    }
    for away in &away {
        text.push_str("\n- ");
        text.push_str(&crate::session_name::away_line_in(daemon, away, now));
        // What it waits for, as its machine's own list says it (its ghost here).
        let ghost = daemon
            .read(|store| store.ghost_line(&away.machine, &away.session.id))
            .ok()
            .flatten()
            .unwrap_or_default();
        if away.session.state != "running"
            && let Some(waits) = ghost["waits_for"].as_str()
        {
            text.push_str(&format!(" · {waits}"));
        }
    }
    Outcome::Done(crate::mcp::masked(&text, &grant.place))
}

/// Its instructions, in `place`, its own folder: the user's rules for their bots, which no project's
/// add to.
fn instructions(daemon: &Daemon, bot: &Bot, place: &Project) -> String {
    roles::bot_instructions(
        &crate::rules::of_bots(&daemon.paths, place),
        &crate::about::effective(daemon),
        &place.folder,
        &bot.role,
    )
}

fn create(daemon: &Arc<Daemon>, asked: Create) -> Answer {
    if let Some(why) = bot::name_refusal(&asked.name) {
        return Err(Failure::new("invalid-params", why));
    }
    let none = FaceStyle::default();
    let picture = look_checked(&asked.look, &none, asked.picture.as_deref())?;
    let scope = scope_checked(daemon, asked.scope)?;
    let now = now_ms();
    let id =
        flottille_core::agent::new_id().map_err(|e| Failure::new("unavailable", e.to_string()))?;
    own_folder(daemon, &id)?;
    let project = own_place(daemon, &id);
    let mut bot = Bot {
        id,
        name: asked.name.trim().to_owned(),
        role: asked.role,
        look: match asked.look {
            Look::Picture(_) => Look::Picture(true),
            look => {
                let style = look.style().over(&none);
                look.with_style(style)
            }
        },
        mode: mode_of(daemon, asked.mode.as_deref())?,
        models: {
            let mut models = asked.models.unwrap_or_default();
            let said = |lines: &[ModelLine]| !lines.is_empty();
            let said = (said(&models.sessions_models), said(&models.helpers_models));
            settle_lines(&mut models, said);
            models
        },
        scope,
        machine: None,
        default: asked.default,
        stale_days: bot::STALE_DAYS,
        show_work: false,
        ceiling: bot::CEILING,
        apart: false,
        account: None,
        created_at: now,
        updated_at: now,
    };
    if let Some(provider) = &bot.models.bot_provider {
        let models = &bot.models;
        checked_on(
            daemon,
            provider,
            None,
            models.bot.clone(),
            models.bot_effort.clone(),
        )?;
    }
    // Its record's launch checks its own model and effort against what its provider offers, once
    // known, and refuses one it does not; what it is made on is kept, the model as the provider
    // lists it, so that its settings say it whatever is set for new sessions later.
    let agent = record(daemon, &bot, &project)?;
    bot.models.bot.clone_from(&agent.chosen.model);
    bot.models.bot_effort.clone_from(&agent.chosen.effort);
    bot.models.bot_provider = Some(agent.provider.clone());
    launched_checked(daemon, &mut bot.models, None, &Models::default())?;
    let data = json!({"bot": bot.id, "name": bot.name});
    daemon.write(|store| {
        store.add_bot(&bot, picture.as_deref())?;
        match store.create_agent(&agent, ("bot.created", data)) {
            Ok(event) => Ok(((), Some(event))),
            Err(error) => {
                store.remove_bot(&bot.id)?;
                Err(error)
            }
        }
    })?;
    crate::bot_face::keep(daemon, &bot);
    if bot.default {
        updated(daemon, None);
    }
    Ok(json!({"bot": shown(daemon, &bot)}))
}

async fn set(daemon: &Arc<Daemon>, asked: Set) -> Answer {
    let mut bot = find(daemon, &asked.bot)?;
    if let Some(name) = asked.name {
        if let Some(why) = bot::name_refusal(&name) {
            return Err(Failure::new("invalid-params", why));
        }
        bot.name = name.trim().to_owned();
    }
    let picture = match asked.look {
        Some(look) => {
            // What it does not say of a face is kept: a client of before says a head, a colour and
            // a mouth alone. A bot that had another look wears again what its face wore.
            let look = look_asked(look, &bot)?;
            let had = match bot.look.style() {
                none if none == FaceStyle::default() => {
                    let worn = daemon.read(|store| store.bot_worn(&bot.id))?;
                    worn.unwrap_or_default()
                }
                had => had,
            };
            let picture = look_checked(&look, &had, asked.picture.as_deref())?;
            bot.look = match look {
                Look::Picture(_) => Look::Picture(true),
                look => {
                    let style = look.style().over(&had);
                    look.with_style(style)
                }
            };
            Some(picture)
        }
        None if asked.picture.is_some() => {
            return Err(Failure::new(
                "invalid-params",
                "a picture is given only with a picture look",
            ));
        }
        None => None,
    };
    let mode = asked
        .mode
        .as_deref()
        .map(|mode| mode_of(daemon, Some(mode)))
        .transpose()?;
    if let Some(mode) = mode {
        bot.mode = mode;
    }
    let had = bot.models.clone();
    let mut models = match asked.models {
        Some(models) => models_asked(models, &had)?,
        None => had.clone(),
    };
    // Another provider: it changes place, as a session does. The account named for the one it leaves
    // is not that one's.
    let moves = models.bot_provider != had.bot_provider;
    let account = match &asked.account {
        Some(account) => account.clone(),
        None if moves => None,
        None => bot.account.clone(),
    };
    // A model of its own changed: its next process opens on it.
    let remodelled = (&models.bot, &models.bot_effort) != (&had.bot, &had.bot_effort);
    let record = daemon.read(|store| store.agent(&bot.id))?;
    // On the provider it is to run on, which is the one its process runs on unless it is about to
    // change place.
    let stays = record
        .as_ref()
        .is_some_and(|record| models.bot_provider.as_ref() == Some(&record.provider));
    // Checked against what its provider offers once known: a model or an effort it does not offer
    // would fail its next process, unsaid. Without another provider, as a session's model change is.
    if let Some(record) = record.as_ref().filter(|_| remodelled && stays && !moves) {
        let checked = crate::providers::check_change(
            daemon,
            record,
            models.bot.clone(),
            models.bot_effort.clone(),
        )?;
        models.bot = checked.model;
    } else if moves || remodelled {
        let provider = models.bot_provider.clone().unwrap_or_default();
        models.bot = checked_on(
            daemon,
            &provider,
            account.as_deref(),
            models.bot.clone(),
            models.bot_effort.clone(),
        )?;
    }
    launched_checked(daemon, &mut models, account.as_deref(), &had)?;
    // One that is about to go elsewhere takes it there (`agents::change_place`).
    let repicked = record
        .as_ref()
        .filter(|record| stays && (moves || remodelled || record.pending != Choices::default()))
        .map(|record| (runs_on(daemon, &record.provider, &models), &record.chosen))
        .filter(|(runs, had)| runs != *had)
        .map(|(runs, _)| runs);
    if let (Some(provider), false) = (&models.bot_provider, moves)
        && account != bot.account
    {
        account_checked(daemon, provider, account.as_deref())?;
    }
    // Its next launch brings it the lists as they are now.
    if models != had {
        daemon.mcp.guide_again(&bot.id, "agent_launch");
    }
    bot.models = models;
    bot.account = account;
    if let Some(days) = asked.stale_days {
        if let Some(why) = bot::stale_days_refusal(days) {
            return Err(Failure::new("invalid-params", why));
        }
        bot.stale_days = days;
    }
    if let Some(shown) = asked.show_work {
        bot.show_work = shown;
    }
    if let Some(tokens) = asked.ceiling {
        if let Some(why) = bot::ceiling_refusal(tokens) {
            return Err(Failure::new("invalid-params", why));
        }
        bot.ceiling = tokens;
    }
    let set_apart = asked.apart == Some(true) && !bot.apart;
    if let Some(apart) = asked.apart {
        bot.apart = apart;
    }
    if let Some(default) = asked.default {
        bot.default = default;
    }
    // Its instructions are its role's: a change of it is taken by its next process, which
    // starts on its conversation.
    let rewritten = asked.role.is_some();
    let rescoped = asked.scope.is_some();
    if let Some(role) = asked.role {
        bot.role = role;
    }
    let project = own_place(daemon, &bot.id);
    if let Some(scope) = asked.scope {
        bot.scope = scope_checked(daemon, Some(scope))?;
    }
    let was_default = daemon
        .read(|store| store.bots())?
        .into_iter()
        .find(|other| other.default && other.id != bot.id);
    daemon.write(|store| {
        store.update_bot(&bot, picture.as_ref().map(|p| p.as_deref()))?;
        if let Some(mode) = mode {
            store.change_agent(
                &bot.id,
                AgentChange {
                    gate_mode: Some(mode),
                    ..AgentChange::default()
                },
                None,
            )?;
        }
        if let Some(chosen) = &repicked {
            store.change_agent(
                &bot.id,
                AgentChange {
                    chosen: Some(chosen.clone()),
                    pending: Some(Choices::default()),
                    ..AgentChange::default()
                },
                None,
            )?;
        }
        if rewritten {
            store.place_bot_record(
                &bot.id,
                "",
                &project.folder,
                &instructions(daemon, &bot, &project),
            )?;
        }
        Ok(((), None::<flottille_core::protocol::Event>))
    })?;
    // Its agents follow its mode, and are told as those of any tree.
    let told = match (record, mode) {
        (Some(record), Some(mode)) => {
            crate::agents::tell_mode(daemon, &record, record.gate_mode, mode)
        }
        _ => Vec::new(),
    };
    if rewritten || repicked.is_some() {
        crate::agents::release(daemon, &bot.id);
    }
    if moves || asked.account.is_some() {
        on_its_place(daemon, &bot)?;
    }
    if set_apart {
        crate::across::withhold_bot_s(daemon, &bot.id);
    }
    // Its scope gives it the forge and the tracker of the projects it covers.
    if rescoped
        && !rewritten
        && let Ok(Some(record)) = daemon.read(|store| store.agent(&bot.id))
    {
        let _projects = daemon.projects.lock().unwrap();
        crate::mcp::with_tools_now(daemon, &record, &project);
    }
    let bot = find(daemon, &bot.id)?;
    crate::bot_face::keep(daemon, &bot);
    updated(daemon, Some(&bot));
    // The one it replaced as the default is told it is no longer.
    if bot.default
        && let Some(other) = was_default
        && let Ok(other) = find(daemon, &other.id)
    {
        updated(daemon, Some(&other));
    }
    crate::across::reached(daemon, &bot.id, told).await;
    Ok(json!({"bot": shown(daemon, &bot)}))
}

// Its notebook.

/// The tool only a bot has: its notebook, its own free-text working state (`docs/bots.md`, "Its
/// notebook").
pub const NOTEBOOK: &str = "notebook";
/// The most characters a notebook holds: past it, the bot prunes rather than piles on.
pub const NOTEBOOK_CHARS: usize = 8_000;

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct NotebookCall {
    action: NotebookAction,
    #[serde(default)]
    text: Option<String>,
    #[serde(default)]
    edits: Option<Vec<crate::files::Change>>,
}

#[derive(serde::Deserialize)]
#[serde(rename_all = "lowercase")]
enum NotebookAction {
    Read,
    Write,
    Edit,
}

/// `notebook`: the bot reads its notebook, replaces it, or corrects it where it changed. A write
/// goes to the store only: the bot's context keeps the copy it was given when its process started,
/// so that its cache holds.
pub async fn notebook(daemon: &Daemon, grant: &Grant, args: Value) -> Outcome {
    let asked: NotebookCall = match crate::mcp::arguments(NOTEBOOK, args) {
        Ok(asked) => asked,
        Err(refused) => return refused,
    };
    let kept = match daemon.read(|store| store.bot_notebook(&grant.agent)) {
        Ok(Some(kept)) => kept,
        Ok(None) => return Outcome::Refused("refused: only a bot has a notebook".into()),
        Err(error) => return Outcome::Failed(error.to_string()),
    };
    match (asked.action, asked.text, asked.edits) {
        (NotebookAction::Read, None, None) if kept.is_empty() => {
            Outcome::Done("Your notebook is empty.".into())
        }
        (NotebookAction::Read, None, None) => Outcome::Done(format!(
            "Your notebook, {} of {NOTEBOOK_CHARS} characters:\n\n{kept}",
            kept.chars().count()
        )),
        (NotebookAction::Read, ..) => Outcome::Invalid(
            "refused: read takes nothing; edit corrects the notebook, write replaces it".into(),
        ),
        (NotebookAction::Write, Some(text), None) => {
            keep_notebook(daemon, grant, |_| Ok(text)).await
        }
        (NotebookAction::Write, ..) => Outcome::Invalid(
            "refused: write takes text alone, the whole text the notebook holds from now on".into(),
        ),
        (NotebookAction::Edit, None, Some(edits)) => {
            if let Some(refused) = crate::files::edits_refusal("an edit of the notebook", &edits) {
                return Outcome::Invalid(refused);
            }
            keep_notebook(daemon, grant, |kept| {
                crate::files::edited(kept, &edits, "your notebook")
                    .map_err(|refused| format!("{refused}: read gives it as it is now"))
            })
            .await
        }
        (NotebookAction::Edit, ..) => Outcome::Invalid(
            "refused: edit takes edits alone, each the old text and the new one".into(),
        ),
    }
}

/// Keeps what `change` makes of the notebook as it is now, unless it refuses or the text is over
/// the cap. Read and written at once: of two edits made together, none is lost.
async fn keep_notebook(
    daemon: &Daemon,
    grant: &Grant,
    change: impl FnOnce(String) -> Result<String, String>,
) -> Outcome {
    // Read before the store is held: they come from files.
    let secrets = match grant.place.secrets().await {
        Ok(secrets) => secrets,
        Err(why) => return Outcome::Failed(why),
    };
    let env = std::env::vars_os().collect();
    let kept = daemon.write(|store| {
        let now = store.bot_notebook(&grant.agent)?.unwrap_or_default();
        let text = match change(now) {
            // Counted as it is kept: masked, a secret's place is not its length.
            Ok(text) => flottille_core::secrets::mask_also(&text, &env, &secrets),
            Err(refused) => return Ok((Err(refused), None::<flottille_core::protocol::Event>)),
        };
        let count = text.chars().count();
        if count > NOTEBOOK_CHARS {
            return Ok((
                Err(format!(
                    "refused: this text is {count} characters and your notebook holds \
                     {NOTEBOOK_CHARS} at most: prune it to what you still need and write it \
                     again. Your notebook is unchanged."
                )),
                None,
            ));
        }
        store.set_bot_notebook(&grant.agent, &text)?;
        Ok((Ok(count), None))
    });
    match kept {
        Ok(Ok(count)) => Outcome::Done(format!(
            "Your notebook is kept, {count} of {NOTEBOOK_CHARS} characters. It is given \
             back to you when your context starts again; this one keeps what it had."
        )),
        Ok(Err(refused)) => Outcome::Invalid(refused),
        Err(error) => Outcome::Failed(error.to_string()),
    }
}

/// The kind of the delivery that gives a bot its notebook as its process starts.
pub const NOTEBOOK_KIND: &str = "notebook";

/// The bot's notebook as its process starts (a restart, the new session of a compaction), taken
/// as a prompt to go first in the one that woke it: never in its instructions, which stay the
/// same at every start so that its prompt cache holds. Given again, it is no news to the
/// conversation (a replay). `None` when the agent is no bot's or its notebook is empty.
pub fn notebook_given(daemon: &Daemon, agent: &Agent) -> Option<crate::deliveries::Prompt> {
    let notebook = daemon
        .read(|store| store.bot_notebook(&agent.id))
        .ok()
        .flatten()
        .filter(|notebook| !notebook.trim().is_empty())?;
    let own = format!("{NOTEBOOK_KIND}-{}-", agent.id);
    // One given back by a process that never took it (its turn failed) is this one, older.
    let _ = daemon.write(|store| Ok(((), store.supersede_like(&agent.id, &[&own])?)));
    let id = flottille_core::prompt::replay_id(&format!(
        "{own}{}",
        flottille_core::agent::new_id().ok()?
    ));
    crate::deliveries::queue(
        daemon,
        &agent.id,
        NOTEBOOK_KIND,
        Some(id),
        &roles::notebook_given(&notebook),
    )?;
    // The notebook alone: what else waits goes after the prompt that woke the process, which
    // says whether its turn is quiet.
    crate::deliveries::pump_joining(daemon, &agent.id, None, Some(NOTEBOOK_KIND))
}

// Its agents.

/// The reason a bot's agent ends with its bot.
const ITS_BOT_REMOVED: &str = "its bot was removed";

/// Whether `agent` is one of a bot's agents: a child of a bot's agent record, or of the stand-in
/// of a bot of another machine.
pub fn is_bot_child(daemon: &Daemon, agent: &Agent) -> bool {
    // An agent an extension launched for it (a review's pilot) is the extension's.
    if crate::extensions::launched(daemon, &agent.id).is_some() {
        return false;
    }
    match (agent.parent_here(), agent.parent.as_deref()) {
        (Some(parent), _) => is_bot(daemon, parent),
        // Launched here by a bot of another machine: its stand-in acts as that bot once it called
        // since this daemon started, and its launch says it whenever.
        (None, Some(parent)) => {
            acts_as_bot(daemon, parent) || crate::across::child_of_bot(daemon, agent)
        }
        (None, None) => false,
    }
}

/// The agents a list of sessions shows, a bot's agents left out: they are no session.
pub fn without_bot_children(daemon: &Daemon, agents: &mut Vec<Agent>) {
    let bots: std::collections::HashSet<String> = daemon
        .read(|store| store.bots())
        .unwrap_or_default()
        .into_iter()
        .map(|bot| bot.id)
        .collect();
    if !bots.is_empty() {
        agents.retain(|agent| {
            agent
                .parent_here()
                .is_none_or(|parent| !bots.contains(parent))
        });
    }
}

/// What the settings of the bot `caller` say its sessions, or its helpers, run on: the provider (its
/// own when they name none), the model and the effort. `None` for one that is no bot of this machine.
#[allow(clippy::type_complexity)]
pub(crate) fn launches_on(
    daemon: &Daemon,
    caller: &Agent,
    session: bool,
) -> Option<(Option<String>, Option<String>, Option<String>)> {
    let models = of_record(daemon, &caller.id)?.models;
    if session || models.helpers_as_sessions {
        let effort = models.sessions_effort;
        return Some((models.sessions_provider, models.sessions, effort));
    }
    let on = models.helpers_provider.as_ref().unwrap_or(&caller.provider);
    let model = models.helpers.or_else(|| smallest(daemon, on));
    Some((models.helpers_provider, model, models.helpers_effort))
}

/// What a launch of the bot `id` runs on when it names nothing, for its guide.
pub(crate) fn chosen_said(daemon: &Daemon, id: &str) -> Option<String> {
    let caller = daemon.read(|store| store.agent(id)).ok().flatten()?;
    let said = |session: bool| {
        let (provider, model, effort) = launches_on(daemon, &caller, session)?;
        let provider = provider.unwrap_or_else(|| caller.provider.clone());
        Some(match model {
            Some(model) => {
                let effort = effort.as_deref();
                crate::providers::named(daemon, &provider, Some(&model), effort).to_string()
            }
            None => format!("{provider}, its usual model"),
        })
    };
    Some(format!(
        "With provider, model and effort left out, the user's choice now: a session on {}; a \
         helper on {}.",
        said(true)?,
        said(false)?
    ))
}

/// The smallest model of `provider`, while this machine's provider offers it: what a bot's agent
/// runs on when the bot has no helpers' model.
pub fn smallest(daemon: &Daemon, provider: &str) -> Option<String> {
    crate::providers::SMALLEST
        .iter()
        .find(|(of, _)| *of == provider)
        .map(|(_, model)| (*model).to_owned())
        .filter(|model| crate::providers::lacks(daemon, provider, Some(model)).is_none())
}

/// The bot's agents end with it, before its rows go.
fn stop_children(daemon: &Arc<Daemon>, bot: &str) {
    for child in crate::tree::descendants(daemon, bot) {
        crate::tree::stop_tree(daemon, &child.id, ITS_BOT_REMOVED);
    }
}

/// Says the bot changed (`bot.updated`); `None` says it of every bot.
fn updated(daemon: &Daemon, bot: Option<&Bot>) {
    let bots = match bot {
        Some(bot) => vec![bot.clone()],
        None => daemon.read(|store| store.bots()).unwrap_or_default(),
    };
    for bot in bots {
        let _ = daemon.emit("bot.updated", json!({"bot": shown(daemon, &bot)}));
    }
}

/// What the daemon keeps of its bots between their events.
#[derive(Default)]
pub struct Bots {
    /// The bots whose process died and has not started again, with when.
    dead: std::sync::Mutex<HashMap<String, u64>>,
    /// What each bot was last said to be.
    said: std::sync::Mutex<HashMap<String, Shows>>,
    /// Since when each bot looked at is at rest with nothing that changes: none while it is not.
    resting: std::sync::Mutex<HashMap<String, Option<u64>>>,
    /// The stand-ins of the bots of other machines that called here, with the scope their last
    /// call carried (`stood_in`).
    stand_ins: std::sync::Mutex<HashMap<String, Scope>>,
}

/// Follows the events of the bots' agent records and says each change of a bot's state
/// (`bot.state`); brings back by itself a bot whose agent failed.
pub async fn run(daemon: Arc<Daemon>, mut stopping: watch::Receiver<bool>) {
    let Some(mut live) = daemon.live() else {
        return;
    };
    loop {
        let event = tokio::select! {
            received = live.recv() => match received {
                Ok(event) => Some(event),
                Err(broadcast::error::RecvError::Lagged(_)) => None,
                Err(broadcast::error::RecvError::Closed) => return,
            },
            _ = async { let _ = stopping.wait_for(|stopping| *stopping).await; } => return,
        };
        let agent = event
            .as_ref()
            .and_then(|event| event.data["agent"].as_str().map(str::to_owned));
        let name = event.as_ref().map(|event| event.name.as_str());
        if let Some(event) = &event {
            crate::reactions::heard(&daemon, event);
        }
        // A request held for the user, or a vault entry asked, that comes or is settled: the face
        // of the bot whose tree it is in asks, or no longer does.
        if matches!(
            name,
            Some(
                "approval.requested"
                    | "approval.decided"
                    | "approval.cancelled"
                    | "approval.forwarded"
                    | "approval.settled"
                    | "vault.asked"
                    | "vault.ask_joined"
                    | "vault.ask_answered"
                    // A message of a bot came, or was seen, on any machine.
                    | "notifications.changed"
            )
        ) {
            say_states(&daemon);
            continue;
        }
        let Some(agent) = agent else {
            if event.is_none() {
                say_states(&daemon);
            }
            continue;
        };
        if !is_bot(&daemon, &agent) {
            // An agent of a session a bot of this machine leads, its own or a sub-agent's, that
            // starts or stops working: the bot's face.
            if matches!(
                name,
                Some(
                    "agent.started"
                        | "agent.prompted"
                        | "agent.turn_ended"
                        | "agent.ended"
                        | "agent.failed"
                        | "agent.died"
                )
            ) {
                let root = crate::tree::root_of(&daemon, &agent);
                if let Some(pilot) = daemon
                    .read(|store| store.agent(&root))
                    .ok()
                    .flatten()
                    .filter(|session| session.led)
                    .and_then(|session| session.launched_by)
                    .filter(|pilot| is_bot(&daemon, pilot))
                {
                    say_state(&daemon, &pilot);
                }
            }
            continue;
        }
        match event.as_ref().map(|event| event.name.as_str()) {
            Some("agent.died") => {
                daemon
                    .bots
                    .dead
                    .lock()
                    .unwrap()
                    .insert(agent.clone(), now_ms());
            }
            Some("agent.prompted") | Some("agent.started") => {
                daemon.bots.dead.lock().unwrap().remove(&agent);
            }
            _ => {}
        }
        say_state(&daemon, &agent);
    }
}

/// Says the bot's state when it or its face's expression changed: a question that comes or is
/// answered, a message seen, a session it leads that works, changes the face alone. Read before the
/// lock of what was said, and said under it.
fn say_state(daemon: &Daemon, id: &str) {
    let id = id.to_owned();
    let now = expressions(daemon, std::slice::from_ref(&id));
    say(daemon, std::iter::once(&id).zip(now));
}

/// Says each bot's state and expression that differs from what was last said of it.
fn say<'a>(daemon: &Daemon, now: impl IntoIterator<Item = (&'a String, Shows)>) {
    let mut said = daemon.bots.said.lock().unwrap();
    for (id, now) in now {
        if said.get(id) != Some(&now) {
            let _ = daemon.emit(
                "bot.state",
                json!({"bot": id, "state": now.state.as_str(), "expression": now.expression,
                    "unread_since": now.unread_since, "last": last_json(now.last.as_ref())}),
            );
            said.insert(id.clone(), now);
        }
    }
}

/// A bot is always on: one whose agent failed, or whose process died and was not asked for since,
/// comes back by itself after a while, on its own conversation. Looked at by the sweep, which
/// already runs: no timer of its own wakes the daemon.
pub fn bring_back(daemon: &Arc<Daemon>) {
    time_passed(daemon);
    let now = now_ms();
    let wait = back_after();
    for bot in daemon.read(|store| store.bots()).unwrap_or_default() {
        let died = daemon.bots.dead.lock().unwrap().get(&bot.id).copied();
        if let Some(at) = died
            && now.saturating_sub(at) >= wait
        {
            daemon.bots.dead.lock().unwrap().remove(&bot.id);
            say_state(daemon, &bot.id);
        }
        let Ok(Some(agent)) = daemon.read(|store| store.agent(&bot.id)) else {
            continue;
        };
        if agent.state.is_final()
            && now.saturating_sub(agent.ended_at.unwrap_or(agent.updated_at)) >= wait
            && !crate::agents::stopping(daemon, &bot.id)
            && crate::agents::resume_write(daemon, &agent).is_ok()
        {
            say_state(daemon, &bot.id);
            crate::deliveries::ring(daemon, &bot.id);
        }
    }
}

// The bots it creates.

/// The tool only a bot has: a bot it creates, the user's own (`docs/bots.md`, "The bots it
/// creates").
pub const CREATE: &str = "bot_create";
/// The event that says, once, at the top of a created bot's conversation, who created it.
pub const CREATED_BY: &str = "bot.created_by";
/// What a caller that is no bot is refused `bot_create` with, before anything is asked.
const NOT_A_BOT: &str = "refused: only a bot creates a bot: the user makes one with New bot";
/// The look of a bot created with none: a neutral colour, which the user changes in its settings.
const CREATED_LOOK: &str = "#64748b";

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct CreateCall {
    name: String,
    instructions: String,
    #[serde(default)]
    scope: Option<Scope>,
    #[serde(default)]
    mode: Option<String>,
    #[serde(default)]
    provider: Option<String>,
    #[serde(default)]
    model: Option<String>,
    #[serde(default)]
    effort: Option<String>,
    #[serde(default)]
    look: Option<Look>,
    #[serde(default)]
    first_message: Option<String>,
}

/// The bot that calls, as what it creates is bounded by: its name, scope and mode. A bot of this
/// machine, or the stand-in of a bot of another, whose scope and mode its call carried.
struct Creator {
    name: String,
    scope: Scope,
    mode: GateMode,
}

fn creator(daemon: &Daemon, caller: &str) -> Option<Creator> {
    if let Some(bot) = of_record(daemon, caller) {
        return Some(Creator {
            name: bot.name,
            scope: bot.scope,
            // Its mode now, never above that of a bot whose message it acts on.
            mode: crate::judge::mode(daemon, caller),
        });
    }
    let scope = scope_of(daemon, caller)?;
    let stand_in = daemon.read(|store| store.agent(caller)).ok().flatten()?;
    let name = match stand_in.title.filter(|title| !title.trim().is_empty()) {
        Some(title) => title,
        None => format!(
            "a bot of {}",
            stand_in.brief.as_deref().unwrap_or("another machine")
        ),
    };
    Some(Creator {
        name,
        scope,
        mode: stand_in.gate_mode,
    })
}

pub(crate) fn rank(mode: GateMode) -> u8 {
    match mode {
        GateMode::Ask => 0,
        GateMode::Auto => 1,
        GateMode::Full => 2,
    }
}

/// Why `bot_create` with `args` asks more leave than its creator has: a scope wider than its own,
/// a mode above its own. Refused before anything is asked or sent.
fn beyond(creator: &Creator, args: &Value) -> Option<String> {
    let scope = creator.scope.said();
    let wider = |what: &str| {
        format!("refused: a bot you create covers at most your scope ({scope}): {what}")
    };
    match serde_json::from_value::<Scope>(args["scope"].clone()) {
        Ok(Scope::All) if creator.scope != Scope::All => {
            return Some(wider("all projects is wider"));
        }
        Ok(Scope::Projects(projects)) => {
            if let Some(out) = projects
                .iter()
                .find(|project| !creator.scope.covers(project))
            {
                return Some(wider(&format!("{out} is not in it")));
            }
        }
        _ => {}
    }
    let asked = args["mode"].as_str().and_then(GateMode::parse)?;
    (rank(asked) > rank(creator.mode)).then(|| {
        format!(
            "refused: a bot you create gets at most your mode ({}): {} is above it",
            creator.mode.as_str(),
            asked.as_str()
        )
    })
}

/// A bot's call with what it leaves out made explicit, so that the refusal, the card and the judge
/// see what will be done: the project of a call that acts in one, when its scope has only one
/// (`needs_a_project`), a review's by the full path of its repository first; for `bot_create`, its creator's scope and mode, and the look of a bot
/// created with none. Any other call as it is.
pub fn with_defaults(daemon: &Daemon, caller: &str, tool: &str, args: Value) -> Value {
    let mut args = crate::bot_models::completed(daemon, caller, tool, args);
    // A read or a run naming no project, empty or null, is one of the agent's own place.
    if (reads_a_path(tool, &args)
        || reads_rules(tool, &args)
        || matches!(tool, "run" | "run_status" | "review" | "vault"))
        && let Some(given) = args.as_object_mut()
        && given
            .get(project_key(tool))
            .is_some_and(|project| project.as_str().is_none_or(|name| name.trim().is_empty()))
    {
        given.remove(project_key(tool));
    }
    if tool == "review"
        && project_named(tool, &args).is_none()
        && let Some(repository) = args["repository"].as_str()
        && let Some(scope) = scope_of(daemon, caller)
        && let Some((project, inside)) = project_at(daemon, &scope, &full_path(repository))
    {
        args["project"] = json!(project.name);
        args["repository"] = json!(match inside.as_str() {
            "" => ".",
            inside => inside,
        });
    }
    if needs_a_project(tool, &args)
        && project_named(tool, &args).is_none()
        && !crate::across::removes_a_launch_s(daemon, caller, tool, &args)
        && let Some(scope) = scope_of(daemon, caller)
        && let [only] = projects_in(daemon, &scope).as_slice()
        && let Some(given) = args.as_object_mut()
    {
        given.insert(project_key(tool).to_owned(), json!(only));
    }
    if tool != CREATE {
        return args;
    }
    let Some(creator) = creator(daemon, caller) else {
        return args;
    };
    let Some(given) = args.as_object_mut() else {
        return args;
    };
    let defaults = [
        ("scope", json!(creator.scope)),
        ("mode", json!(creator.mode.as_str())),
        ("look", json!(Look::Colour(CREATED_LOOK.into()))),
    ];
    for (key, value) in defaults {
        if given.get(key).is_none_or(Value::is_null) {
            given.insert(key.to_owned(), value);
        }
    }
    args
}

/// The machine a `bot_create` names, where it is played: `None` for one of this machine.
pub fn created_there(tool: &str, args: &Value) -> Option<String> {
    (tool == CREATE)
        .then(|| args["machine"].as_str().map(str::trim))
        .flatten()
        .filter(|machine| !machine.is_empty())
        .map(str::to_owned)
}

/// `bot_create`: a bot of the user's, made through the method New bot calls (`bot.create`), within
/// its creator's leave; its conversation says once who created it, then gets its first message as
/// from the user. Nothing ties it to its creator after.
pub async fn create_tool(daemon: &Arc<Daemon>, grant: &Grant, args: Value) -> Outcome {
    let Some(creator) = creator(daemon, &grant.agent) else {
        return Outcome::Refused(NOT_A_BOT.into());
    };
    if let Some(why) = beyond(&creator, &args) {
        return Outcome::Refused(why);
    }
    let mut args = args;
    if let Some(args) = args.as_object_mut() {
        args.remove("machine");
    }
    let asked: CreateCall = match crate::mcp::arguments(CREATE, args) {
        Ok(asked) => asked,
        Err(refused) => return refused,
    };
    let place = own_place(daemon, "");
    let (provider, model) = (asked.provider.as_deref(), asked.model.as_deref());
    if let Some(why) = crate::named_models::refusal_in(daemon, &place, provider, model) {
        return Outcome::Refused(format!("refused: {why}"));
    }
    let look = asked.look.unwrap_or(Look::Colour(CREATED_LOOK.into()));
    if matches!(look, Look::Picture(_)) {
        return Outcome::Invalid(
            "refused: a bot you create looks like a face ({\"face\": {\"head\", \"colour\"}}), a \
             colour ({\"colour\": \"#rrggbb\"}) or an icon ({\"icon\": \"<name>\"}); the user \
             gives it a picture in its settings"
                .into(),
        );
    }
    // A whole face: only a bot of before has no temper.
    let style = look.style().over(&FaceStyle::plain());
    let look = look.with_style(style);
    let mut params = json!({
        "name": asked.name,
        "look": look,
        "role": crate::mcp::masked(&asked.instructions, &grant.place),
        "scope": asked.scope.unwrap_or_else(|| creator.scope.clone()),
        "mode": asked.mode.unwrap_or_else(|| creator.mode.as_str().to_owned()),
    });
    // Named none, it starts as the user said a new bot does.
    if asked.model.is_some() || asked.effort.is_some() || asked.provider.is_some() {
        params["models"] = json!({"bot": asked.model, "bot_effort": asked.effort,
            "bot_provider": asked.provider});
    }
    let made = match Box::pin(call(daemon.clone(), "bot.create", params)).await {
        Ok(made) => made,
        Err(failure) => return Outcome::Refused(format!("refused: {}", failure.message)),
    };
    let bot = &made["bot"];
    let id = bot["id"].as_str().unwrap_or_default().to_owned();
    crate::agents::record(
        daemon,
        &id,
        CREATED_BY,
        json!({"by": creator.name, "line": format!("Created by {}", creator.name)}),
        false,
    );
    let name = bot["name"].as_str().unwrap_or_default();
    let mut said = format!(
        "Bot {name} (id {id}) is created, the user's own: in {}, covering {}.",
        bot["mode"].as_str().unwrap_or_default(),
        match bot["scope"].as_str() {
            Some(_) => "all projects".to_owned(),
            None => bot["scope"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .collect::<Vec<_>>()
                .join(", "),
        },
    );
    if let Some(text) = asked.first_message.filter(|text| !text.trim().is_empty()) {
        let text = crate::mcp::masked(&text, &grant.place);
        let sent = Box::pin(crate::agents::serve(
            daemon.clone(),
            "agent.send",
            json!({"agent": id, "message": text}),
        ))
        .await;
        if let Err(failure) = sent {
            said.push_str(&format!(
                " Its first message was not sent: {}.",
                failure.message
            ));
        }
    }
    said.push_str(
        " It does not report to you: the user talks to it, changes it or removes it, and \
         bot_send writes to it as to any bot.",
    );
    Outcome::Done(said)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_bots_instructions_stay_under_their_bound() {
        // What a bot carries into every call besides its conversation (#2078): its instructions,
        // its tools as it is listed them (the most: a forge, a tracker, the vault and the
        // memory), its notebook full and its digest at its most. Measured on 2026-12-20: 13,527
        // characters of instructions and 51,081 of tools, 78,608 in all (about 20k tokens at 4
        // characters a token); since, the tools a bot uses at the margin or now and then are read
        // on demand, and the gate's lists on a command or a write are in their guides: 11,500 and
        // 47,219, 72,719 in all. On 2026-12-22 the whole text was read again, and the tools a bot
        // can never use are no longer listed to it (#2173): 10,747 and 35,942, 60,689 in all. With
        // `bots` and `bot_send` (#2238), its own shorter `session_send`, and `session_read`,
        // `routine`, `notebook` and `bot_create` read on demand, made the
        // room. `notebook`'s `edit` (#2442) took 200 more: some 40 cached tokens a call, for a
        // notebook of up to 8,000 characters no longer written whole at each compaction. `listen`
        // (#2397), listed short, took the room of what the role and the short texts said that a
        // delivery, a guide or another line says too. `wake` (#2752), listed short, and what the role
        // says of the dates the user gives took 1,100 more, some 270 cached tokens a call: a bot
        // that is not told to set a date leaves it in its notebook, and misses it. `follow` (#2780),
        // listed short, took 700 more: a bot that does not know of the user's calendar asks for it
        // nowhere else. What a launch says of its model (#2786) took the last hundred, on the line of
        // the version before this one. A change
        // that grows them past the bound is seen here: weigh what it adds against
        // what every call of every bot pays for it.
        const BOUND: usize = 64_100;
        let provider = &crate::claude::PROVIDER;
        let mut tools = provider.tools(true, false, true, true, true);
        tools.push(format!("{}memory", provider.tool_prefix));
        with_bot_tools(provider, (true, true, true), &mut tools);
        let names: Vec<&str> = tools.iter().filter_map(|t| provider.tool_of(t)).collect();
        let rules = crate::rules::Rules {
            shared: crate::rules::DEFAULT.to_owned(),
            ..Default::default()
        };
        let about = crate::about::About::default();
        let folder = std::path::Path::new("/data/flottille/bots/b1");
        let instructions = roles::bot_instructions(&rules, &about, folder, "").len();
        let listed = crate::mcp::bot_listed_chars(&names);
        let digest = crate::memory::digest::SIZE_MAX as usize * 4;
        let total = instructions + listed + NOTEBOOK_CHARS + digest;
        assert!(
            total <= BOUND,
            "a bot carries {total} characters into every call ({instructions} of instructions, \
             {listed} of tools, {NOTEBOOK_CHARS} of notebook, {digest} of digest), at most {BOUND}"
        );
    }

    #[test]
    fn a_bot_is_told_where_its_face_is() {
        let rules = crate::rules::Rules::default();
        let about = crate::about::About::default();
        let folder = std::path::Path::new("/data/flottille/bots/b1");
        let told = roles::bot_instructions(&rules, &about, folder, "");
        assert!(
            told.contains(&format!("`{}`", crate::bot_face::FILE)),
            "{told}"
        );
    }

    #[test]
    fn a_tool_a_bot_can_never_use_is_not_listed_to_it() {
        let provider = &crate::claude::PROVIDER;
        let mut tools = provider.tools(true, false, true, true, true);
        with_bot_tools(provider, (true, true, true), &mut tools);
        let names: Vec<&str> = tools.iter().filter_map(|t| provider.tool_of(t)).collect();
        // They act on the agent's own project, and a bot has none: each could only fail.
        for tool in ["tasks", "setup", "skills", "commands", "skill_read"] {
            assert!(!names.contains(&tool), "{tool} is listed to a bot");
        }
        // Of `project`, it reads the user's machines, what was done in its scope and the rules of
        // its projects alone.
        assert!(names.contains(&"project"));
        let project = crate::mcp::bot_listed("project");
        assert_eq!(
            project["inputSchema"]["properties"],
            json!({"action": {"type": "string", "enum": ["machines", "done", "rules"]},
                "project": {"type": "string"}, "machine": {"type": "string"},
                "from": {"type": "string"},
                "to": {"type": "string"}, "by": {"type": "string"},
                "by_ticket": {"type": "boolean"}, "fresh": {"type": "boolean"}})
        );
        let said = project["description"].as_str().unwrap();
        assert!(!said.contains("guide"), "{said}");
    }
}
