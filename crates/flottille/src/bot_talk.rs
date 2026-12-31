//! Bots between them (`docs/bots.md`, "Bots between them"): `bots` lists the user's other bots,
//! those of every machine as one list; `bot_send` writes to one by its name, which wakes it as a
//! message does. The answer comes back the same way.
//!
//! A bot's word is a colleague's, never the user's: it is a delivery of a kind of its own (`bot`),
//! which nothing that reads the user's messages reads. Each message is an event of both
//! conversations (`bot.talked`), and the exchange is counted from those: one that goes on with
//! nothing of the user nor of a task between stops, and the bot that started it tells the user.
//! What became of each, read or not, answered or not, is said in both too (`bot.talk_settled`).

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use flottille_core::agent::{Agent, AgentState, GateMode};
use flottille_core::approval::{self, Request};
use flottille_core::bot::{Bot, BotState, Scope};
use flottille_core::store::{Store, now_ms};
use flottille_link::{CARD_ROLE_LIMIT, LightCard};
use flottille_protocol::talk::{SETTLED, TALKED};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::daemon::Daemon;
use crate::mcp::{Grant, Outcome};

/// The tool that lists the user's other bots.
pub const LIST: &str = "bots";
/// The tool that writes to one; also the call a machine sends the one the bot is on.
pub const SEND: &str = "bot_send";
/// The kind of the delivery of another bot's message.
pub const KIND: &str = "bot";

/// The most messages of an exchange with nothing of the user nor of a task between.
const MOST: u64 = 6;
/// The most messages of two bots since the user's last word to either: nothing else starts this
/// count again.
const CEILING: u64 = 20;
/// Silence for this long, once the last message was answered, starts the first count again.
const HOUR_MS: u64 = 60 * 60 * 1000;
/// And for this long ends the exchange.
const DAY_MS: u64 = 24 * HOUR_MS;
/// The longest message, in characters: a `session_send`'s.
const TEXT_LIMIT: usize = 8_000;
/// How many of the last messages of two bots are looked at to count an exchange.
const LOOKED_AT: usize = 64;
/// The end of the id of the delivery that stops an exchange its reader started, which it tells the
/// user of.
const TO_TELL: &str = "-to-tell";

// Who the others are.

/// What `bot` is to the user's other bots: its role in one sentence, its scope, whether it is set
/// apart.
pub fn card(bot: &Bot) -> LightCard {
    let (all, projects) = match &bot.scope {
        Scope::All => (true, Vec::new()),
        Scope::Projects(projects) => (false, projects.clone()),
    };
    LightCard {
        bot: bot.id.clone(),
        role: sentence(&bot.role),
        all,
        projects,
        apart: bot.apart,
    }
}

/// The first sentence of a role, masked, on one line.
fn sentence(role: &str) -> String {
    let role = flottille_core::secrets::mask(role, &std::env::vars_os().collect());
    let line = role
        .lines()
        .map(|line| line.trim_start_matches(['#', '-', '*', ' ']).trim())
        .find(|line| !line.is_empty())
        .unwrap_or_default();
    let end = line
        .match_indices(['.', '!', '?'])
        .map(|(at, _)| at + 1)
        .find(|end| line[*end..].starts_with(' '))
        .unwrap_or(line.len());
    let said: String = line[..end].chars().filter(|c| !c.is_control()).collect();
    if said.chars().count() <= CARD_ROLE_LIMIT {
        return said;
    }
    let cut: String = said.chars().take(CARD_ROLE_LIMIT - 1).collect();
    format!("{}…", cut.trim_end())
}

/// Another bot of the user's.
struct Peer {
    id: String,
    name: String,
    /// The machine it is on when it is another: its key, as hex, its name, and whether it is
    /// linked now.
    there: Option<(String, String, bool)>,
    /// Off, whatever keeps it from reading now.
    off: bool,
    working: bool,
    /// `None` from a machine of before.
    card: Option<LightCard>,
}

/// The user's bots but `me`, this machine's first.
fn others(daemon: &Daemon, me: &str) -> Result<Vec<Peer>, String> {
    let mut peers: Vec<Peer> = daemon
        .read(|store| store.bots())
        .map_err(|error| error.to_string())?
        .into_iter()
        .filter(|bot| bot.id != me)
        .map(|bot| {
            let state = crate::bots::state(daemon, &bot.id);
            Peer {
                there: None,
                off: state == BotState::Offline,
                working: state == BotState::Working,
                card: Some(card(&bot)),
                id: bot.id,
                name: bot.name,
            }
        })
        .collect();
    peers.extend(
        crate::link::bots_and_cards_elsewhere(daemon)
            .into_iter()
            .map(|away| Peer {
                id: away.bot.id,
                name: away.bot.name,
                there: Some((away.machine, away.name, away.linked)),
                off: !away.linked || away.bot.state == BotState::Offline.as_str(),
                working: away.bot.state == BotState::Working.as_str(),
                card: away.card,
            }),
    );
    Ok(peers)
}

impl Peer {
    /// `<name> · <machine> · <state> · <projects> · <role>`; its id too when another has its name.
    fn line(&self, twin: bool) -> String {
        let mut parts = vec![match twin {
            true => format!("{} (id {})", self.name, self.id),
            false => self.name.clone(),
        }];
        parts.push(match &self.there {
            Some((_, machine, _)) => machine.clone(),
            None => "this machine".to_owned(),
        });
        parts.push(
            match (self.off, self.working) {
                (true, _) => "off",
                (_, true) => "working",
                _ => "at rest",
            }
            .to_owned(),
        );
        match &self.card {
            Some(card) => {
                parts.push(match card.all {
                    true => "all projects".to_owned(),
                    false => card.projects.join(", "),
                });
                if !card.role.is_empty() {
                    parts.push(card.role.clone());
                }
                if card.apart {
                    parts.push("takes no message of other bots".to_owned());
                }
            }
            None => parts.push("its machine needs updating to say more".to_owned()),
        }
        parts.join(" · ")
    }
}

/// Whether two names are the same to the user, who writes them as they come.
fn same_name(a: &str, b: &str) -> bool {
    a.trim().to_lowercase() == b.trim().to_lowercase()
}

/// `bots`: the user's other bots, a line each.
pub fn list(daemon: &Daemon, grant: &Grant) -> Outcome {
    let peers = match others(daemon, &grant.agent) {
        Ok(peers) => peers,
        Err(error) => return Outcome::Failed(error),
    };
    if peers.is_empty() {
        return Outcome::Done("The user has no other bot.".into());
    }
    let mut text = String::from(
        "The user's other bots: <name> · <machine> · <state> · <its projects> · <its role>.",
    );
    for peer in &peers {
        let twin = peers
            .iter()
            .filter(|other| same_name(&other.name, &peer.name))
            .count()
            > 1;
        text.push_str("\n- ");
        text.push_str(&peer.line(twin));
    }
    Outcome::Done(crate::mcp::masked(&text, &grant.place))
}

/// The bot of `peers` that `given` names, by its name or its id, or why there is none.
fn named<'a>(peers: &'a [Peer], me: &Bot, given: &str) -> Result<&'a Peer, String> {
    if let Some(peer) = peers.iter().find(|peer| peer.id == given.trim()) {
        return Ok(peer);
    }
    let found: Vec<&Peer> = peers
        .iter()
        .filter(|peer| same_name(&peer.name, given))
        .collect();
    match found.as_slice() {
        [peer] => Ok(peer),
        [] if same_name(&me.name, given) => Err(format!(
            "refused: you are {}: bot_send writes to another bot",
            me.name
        )),
        [] => Err(format!(
            "refused: there is no bot named {}: bots lists the user's",
            given.trim()
        )),
        several => Err(format!(
            "refused: {} bots are called {}: name one by its id: {}",
            several.len(),
            given.trim(),
            several
                .iter()
                .map(|peer| format!(
                    "{} (on {})",
                    peer.id,
                    peer.there
                        .as_ref()
                        .map_or("this machine", |(_, name, _)| name)
                ))
                .collect::<Vec<_>>()
                .join(", ")
        )),
    }
}

// An exchange.

/// A message between two bots, as both conversations keep it and as it goes to another machine.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Said {
    /// Its id: it is taken once, however often it comes.
    pub message: String,
    /// The exchange it is of, the bot that started it, and the names of that one and the other.
    pub exchange: String,
    pub starter: String,
    pub pair: (String, String),
    /// Its place in the exchange, from 1.
    pub n: u64,
    /// How many the exchange is at since the user or a task moved it, and how many the two bots
    /// are at since the user's last word to either, this one counted.
    pub since_progress: u64,
    pub since_user: u64,
    /// The bot that wrote it.
    pub writer: String,
    /// Who wrote it and to whom, by their names.
    pub from: String,
    pub to: String,
    pub text: String,
    /// Its writer's machine is told what becomes of it; one of before says nothing of it.
    #[serde(default)]
    pub follows: bool,
}

impl Said {
    /// Whether another machine's message is one to take, for the bot `to` from the bot `from`.
    pub fn check(&self, from: &str, to: &str) -> Result<(), String> {
        let named = [&self.from, &self.to, &self.pair.0, &self.pair.1]
            .into_iter()
            .all(|name| {
                flottille_core::bot::name_refusal(name).is_none()
                    && !name.contains(char::is_control)
            });
        if !named
            || self.n == 0
            || self.writer != from
            || self.exchange.chars().count() > 64
            || (self.starter != from && self.starter != to)
            || self.text.trim().is_empty()
            || self.text.chars().count() > TEXT_LIMIT
        {
            return Err("this is no message between two bots".to_owned());
        }
        Ok(())
    }

    /// Why the exchange stops with it, when it does.
    fn stops(&self) -> Option<String> {
        if self.since_user >= CEILING {
            return Some(format!("{CEILING} messages since the user's last word"));
        }
        (self.since_progress >= MOST).then(|| format!("{MOST} messages with no progress between"))
    }

    /// `Ada → Grace · 3 messages`: the line the exchange is folded to.
    fn line(&self) -> String {
        let (a, b) = &self.pair;
        let messages = match self.n {
            1 => "message",
            _ => "messages",
        };
        format!("{a} → {b} · {} {messages}", self.n)
    }

    /// What `reader` is told when the exchange stops with this message.
    fn stopped(&self, reader: &str) -> Option<String> {
        let why = self.stops()?;
        Some(format!(
            "This exchange stops here, {why}: {}.",
            self.who_tells(reader)
        ))
    }

    fn who_tells(&self, reader: &str) -> String {
        match self.starter == reader {
            true => "you started it, so tell the user where it stands, with tell".to_owned(),
            false => format!(
                "{}, which started it, tells the user where it stands",
                self.pair.0
            ),
        }
    }
}

/// What came between the last message of two bots and the next.
#[derive(Clone, Copy, Default)]
struct Between {
    silence: u64,
    /// The last message waits for its answer, or for the machine of the bot it is for.
    unanswered: bool,
    /// The user wrote to one of them.
    user: bool,
    /// A task of one of them changed.
    task: bool,
}

/// `new`, the next message of two bots, in its place after `last`; the refusal when they stopped.
fn after(last: Said, new: Said, between: Between) -> Result<Said, String> {
    let progress = between.user || between.task;
    let since_user = match between.user {
        true => 1,
        false => last.since_user + 1,
    };
    let stopped = last.stops();
    if let Some(why) = &stopped
        && !(between.user || (between.task && last.since_user < CEILING))
    {
        return Err(format!(
            "refused: your exchange stopped, {why}: {}",
            last.who_tells(&new.writer)
        ));
    }
    let silent = |long: u64| !between.unanswered && between.silence > long;
    if stopped.is_some() || silent(DAY_MS) {
        return Ok(Said { since_user, ..new });
    }
    Ok(Said {
        exchange: last.exchange,
        starter: last.starter,
        pair: last.pair,
        n: last.n + 1,
        since_progress: match progress || silent(HOUR_MS) {
            true => 1,
            false => last.since_progress + 1,
        },
        since_user,
        ..new
    })
}

/// The next message of `me` to `peer`, in its place in their exchange.
fn next(daemon: &Daemon, me: &Bot, peer: &Peer, text: String) -> Result<Said, String> {
    let message = flottille_core::agent::new_id().map_err(|error| format!("failed: {error}"))?;
    let new = Said {
        exchange: message.clone(),
        message,
        starter: me.id.clone(),
        pair: (me.name.clone(), peer.name.clone()),
        n: 1,
        since_progress: 1,
        since_user: 1,
        writer: me.id.clone(),
        from: me.name.clone(),
        to: peer.name.clone(),
        text,
        follows: !playing_no_reads(),
    };
    let talked = daemon
        .read(|store| store.last_agent_events_with(&me.id, TALKED, &peer.id, LOOKED_AT))
        .map_err(|error| format!("failed: {error}"))?;
    let mut with_them = talked.iter().filter_map(|event| {
        let said = serde_json::from_value::<Said>(event.data.clone()).ok()?;
        Some((event.at, said))
    });
    let Some((at, latest)) = with_them.next() else {
        return Ok(new);
    };
    let exchange = latest.exchange.clone();
    // Two messages that crossed may be kept out of their order: the exchange is at its furthest.
    let last = with_them
        .map(|(_, said)| said)
        .filter(|said| said.exchange == exchange)
        .fold(latest, |a, b| match b.n > a.n {
            true => b,
            false => a,
        });
    // The other's side too, when it is here: one of another machine counts its own, and says it
    // with its next message.
    let both = [&me.id, &peer.id];
    let between = Between {
        silence: now_ms().saturating_sub(at),
        unanswered: last.writer == last.starter
            || crate::across::waiting_for_bot(daemon, &me.id, &peer.id) > 0,
        user: both.iter().any(|bot| user_wrote(daemon, bot, at)),
        task: both.iter().any(|bot| task_changed(daemon, bot, at)),
    };
    after(last, new, between)
}

/// Whether the user wrote to the bot, an answer to it included, since `at`.
fn user_wrote(daemon: &Daemon, bot: &str, at: u64) -> bool {
    daemon
        .read(|store| store.last_deliveries_of(bot, approval::USER, 16))
        .unwrap_or_default()
        .iter()
        .any(|delivery| {
            delivery.created_at > at && !flottille_core::prompt::is_replay(&delivery.id)
        })
}

/// Whether a task of the bot changed since `at`.
fn task_changed(daemon: &Daemon, bot: &str, at: u64) -> bool {
    daemon
        .read(|store| store.bot_tasks(bot))
        .unwrap_or_default()
        .iter()
        .any(|task| task.updated_at > at)
}

/// Keeps `said` in the conversation of the bot `bot`, exchanged with the bot `with`, and what
/// `more` says of it. Never hushed, as what its compaction does is: the user sees every message.
fn keep(daemon: &Daemon, bot: &str, with: &str, said: &Said, more: Value) -> Result<(), String> {
    let mut data = json!(said);
    data["agent"] = bot.into();
    data["with"] = with.into();
    data["line"] = said.line().into();
    for (key, value) in more.as_object().into_iter().flatten() {
        data[key] = value.clone();
    }
    recorded(daemon, bot, TALKED, data)
}

fn recorded(daemon: &Daemon, bot: &str, name: &str, data: Value) -> Result<(), String> {
    daemon
        .write(|store| {
            let event = store.append_agent_event(bot, name, data, false)?;
            Ok(((), Some(event)))
        })
        .map_err(|error| error.to_string())
}

/// A message of the bot `said.writer` that waited for another machine left: taken there, or never
/// to be. Said in its conversation, after the message itself.
pub fn settled(daemon: &Arc<Daemon>, said: Said, taken: bool) {
    left(daemon, said, json!({"taken": taken}));
}

/// The same, taken by a machine that says later when it is read.
pub fn taken_unread(daemon: &Arc<Daemon>, said: Said) {
    left(daemon, said, json!({"taken": true, "unread": true}));
}

fn left(daemon: &Arc<Daemon>, said: Said, mut data: Value) {
    let daemon = daemon.clone();
    tokio::spawn(async move {
        let writing = writing_of(&said.writer);
        let _after_it_is_kept = writing.lock().await;
        data["agent"] = said.writer.as_str().into();
        data["exchange"] = said.exchange.into();
        data["message"] = said.message.into();
        // A bot removed meanwhile has no conversation.
        let _ = recorded(&daemon, &said.writer, SETTLED, data);
    });
}

/// Whether a test plays a machine of before what becomes of a bot's message was said (0.7.9): in a
/// test build, when `FLOTTILLE_TEST_NO_BOT_READS` is set.
pub fn playing_no_reads() -> bool {
    cfg!(debug_assertions) && std::env::var_os("FLOTTILLE_TEST_NO_BOT_READS").is_some()
}

/// What became of a message given to its reader, as [`SETTLED`] says it.
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub struct Became {
    /// `false` when its reader was removed before it read it.
    taken: bool,
    /// `false` when it waits to be read again: its turn was refused by a usage limit, or failed.
    read: bool,
    /// Once the turn that read it is over: whether a message went back, or none was to.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    answered: Option<bool>,
}

/// What happens to the bot that messages were given to.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Now {
    /// A turn of its starts.
    Starts,
    /// A turn of its ended.
    Ended,
    /// It is being removed.
    Removed,
}

/// Says in both conversations what became of the other bots' messages to the bot `bot`, when `now`
/// changes it.
pub fn follow(daemon: &Arc<Daemon>, bot: &str, now: Now) {
    let changed = daemon.read(|store| changed(store, bot, now));
    for (said, became) in changed.unwrap_or_default() {
        let mut data = json!(became);
        data["agent"] = bot.into();
        data["exchange"] = said["exchange"].clone();
        data["message"] = said["message"].clone();
        if let Err(error) = recorded(daemon, bot, SETTLED, data) {
            eprintln!("flottille daemon: bot {bot}: {error}");
        }
        let (Some(writer), Some(message)) = (said["writer"].as_str(), said["message"].as_str())
        else {
            continue;
        };
        let peers = others(daemon, bot).unwrap_or_default();
        match peers.iter().find(|peer| peer.id == writer) {
            Some(Peer { there: None, .. }) => settle(daemon, writer, bot, message, became),
            Some(Peer {
                there: Some((key, name, _)),
                ..
            }) if said["follows"] == true => {
                crate::across::tell_became(daemon, (key, name), (bot, writer), message, &became);
            }
            // Removed since, or on a machine of before.
            _ => {}
        }
    }
}

/// The messages to `bot`, as its conversation holds them, whose state `now` changes, each with it.
/// Those whose turn is over are settled for good.
fn changed(store: &Store, bot: &str, now: Now) -> flottille_core::Result<Vec<(Value, Became)>> {
    let given = store.last_deliveries_of(bot, KIND, LOOKED_AT)?;
    if given.is_empty() {
        return Ok(Vec::new());
    }
    let talked = store.last_agent_events(bot, TALKED, LOOKED_AT)?;
    // Each is said a few times at most.
    let settled = store.last_agent_events(bot, SETTLED, 4 * LOOKED_AT)?;
    let refused = now == Now::Ended && store.quota_wait(bot)?.is_some_and(|wait| wait.waits());
    let mut changed = Vec::new();
    for said in talked.iter().rev().map(|event| &event.data) {
        if said["unread"] != true || said["writer"] == bot {
            continue;
        }
        let last = settled
            .iter()
            .map(|event| &event.data)
            .find(|last| last["message"] == said["message"]);
        if last.is_some_and(|last| last["answered"].is_boolean()) {
            continue;
        }
        let was_read = last.is_some_and(|last| last["read"] == true);
        let id = format!(
            "{KIND}-{}-{}-",
            said["writer"].as_str().unwrap_or_default(),
            said["message"].as_str().unwrap_or_default()
        );
        let Some(delivery) = given.iter().find(|delivery| delivery.id.starts_with(&id)) else {
            continue;
        };
        let queued = delivery.state == "queued";
        if !queued && !matches!(delivery.state.as_str(), "sending" | "sent") {
            continue;
        }
        let became = match now {
            Now::Removed if queued => Became {
                taken: false,
                read: false,
                answered: None,
            },
            Now::Removed => continue,
            _ if queued || refused => match was_read {
                true => Became {
                    taken: true,
                    read: false,
                    answered: None,
                },
                false => continue,
            },
            Now::Starts if was_read => continue,
            Now::Starts => Became {
                taken: true,
                read: true,
                answered: None,
            },
            Now::Ended => Became {
                taken: true,
                read: true,
                answered: Some(
                    // An answer waits for none.
                    said["answers"] == true
                        || talked.iter().any(|other| {
                            other.data["exchange"] == said["exchange"]
                                && other.data["writer"] == bot
                                && other.data["n"].as_u64() > said["n"].as_u64()
                        }),
                ),
            },
        };
        changed.push((said.clone(), became));
    }
    Ok(changed)
}

/// Says in the conversation of the bot `writer` what became of its message `message` to the bot
/// `reader`, after the message itself.
pub fn settle(daemon: &Arc<Daemon>, writer: &str, reader: &str, message: &str, became: Became) {
    let daemon = daemon.clone();
    let [writer, reader, message] = [writer, reader, message].map(str::to_owned);
    tokio::spawn(async move {
        let writing = writing_of(&writer);
        let _after_it_is_kept = writing.lock().await;
        let talked = daemon
            .read(|store| store.last_agent_events_with(&writer, TALKED, &reader, LOOKED_AT))
            .unwrap_or_default();
        let Some(said) = talked
            .iter()
            .map(|event| &event.data)
            .find(|said| said["message"] == message.as_str() && said["writer"] == writer.as_str())
        else {
            return;
        };
        let mut data = json!(became);
        data["agent"] = writer.as_str().into();
        data["exchange"] = said["exchange"].clone();
        data["message"] = message.into();
        // A bot removed meanwhile has no conversation.
        let _ = recorded(&daemon, &writer, SETTLED, data);
    });
}

/// Whether the bot `writer` writes to no other bot any more: removed, or set apart.
pub fn silenced(daemon: &Daemon, writer: &str) -> bool {
    // A store that cannot be read says nothing of it: the message stays kept.
    daemon
        .read(|store| store.bot(writer))
        .is_ok_and(|bot| bot.is_none_or(|bot| bot.apart))
}

// What it is let do.

/// The bound of a call made for another bot: that bot's name and the mode it wrote in.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Bound {
    pub by: String,
    pub mode: GateMode,
}

/// The mode the calls of the agent `id`, of the tree of `root`, are judged in: `root`'s own, never
/// above the agent's bound, so that no right travels with a message.
pub fn mode(daemon: &Daemon, id: &str, root: &Agent) -> GateMode {
    // A bot has no project; a run of a routine may have a wider mode than the bot that writes to it.
    let bound = root.project.is_empty() || root.led || root.routine.is_some();
    if root.gate_mode == GateMode::Ask || !bound {
        return root.gate_mode;
    }
    match bound_in(daemon, id) {
        Ok(bound) => bound
            .map(|bound| bound.mode)
            .into_iter()
            .chain([root.gate_mode])
            .min_by_key(|mode| crate::bots::rank(*mode))
            .unwrap_or(GateMode::Ask),
        Err(_) => GateMode::Ask,
    }
}

/// The bound of the agent `id`: a bot's while it is in the turn another bot's request started, a
/// run's of a routine while it is in a turn that holds a message of its bot, and one of their
/// agents' since it was started or written to in such a turn.
pub fn bound(daemon: &Daemon, id: &str) -> Option<Bound> {
    bound_in(daemon, id).ok().flatten()
}

tokio::task_local! {
    /// The agent whose held call is done now, and the bound it was held under.
    static UNDER: (String, Bound);
}

/// Does `doing`, the call of `request` the user allowed, under the bound it was held under.
pub async fn under<T>(daemon: &Daemon, request: &Request, doing: impl Future<Output = T>) -> T {
    let bound = match daemon.read(|store| store.request_lent(request.number)) {
        Ok(None) => return doing.await,
        Ok(Some(lent)) => serde_json::from_str(&lent).ok(),
        Err(_) => None,
    };
    let bound = bound.unwrap_or(Bound {
        by: "another bot".to_owned(),
        mode: GateMode::Ask,
    });
    UNDER
        .scope((request.agent.clone(), bound), Box::pin(doing))
        .await
}

/// The bound a call of `agent` held now is kept with. That of a bot of another machine is known by
/// the mode its call came in alone.
pub fn held_under(daemon: &Daemon, agent: &str) -> Option<Bound> {
    if crate::across::is_stand_in(agent) && crate::bots::acts_as_bot(daemon, agent) {
        return Some(Bound {
            by: "another bot".to_owned(),
            mode: crate::judge::mode(daemon, agent),
        });
    }
    bound(daemon, agent)
}

fn bound_in(daemon: &Daemon, id: &str) -> flottille_core::Result<Option<Bound>> {
    let held = UNDER
        .try_with(|(agent, bound)| (agent == id).then(|| bound.clone()))
        .ok()
        .flatten();
    if held.is_some() {
        return Ok(held);
    }
    daemon.read(|store| {
        let Some(agent) = store.agent(id)? else {
            return Ok(None);
        };
        if agent.parent_here().is_none() {
            return in_turn(store, &agent);
        }
        let (mut bounds, mut at) = (Vec::new(), Some(agent));
        while let Some(agent) = at.filter(|agent| agent.parent_here().is_some()) {
            let lent = store.lent(&agent.id)?;
            bounds.extend(lent.and_then(|lent| serde_json::from_str::<Bound>(&lent).ok()));
            at = store.agent(agent.parent_here().unwrap_or_default())?;
        }
        Ok(bounds
            .into_iter()
            .min_by_key(|bound| crate::bots::rank(bound.mode)))
    })
}

/// `id`, of a message a bot writes to a session, with the mode the bot writes it in: what a run of
/// a routine does of it is judged in that mode at most ([`in_run`]).
pub fn written_in(id: &str, mode: GateMode) -> String {
    format!("{id}_{}", mode.as_str())
}

/// The bound of the turn the session `run` is in, when it is the run of a routine and that turn
/// holds a message of a bot, given with its prompt or in the middle of it: the bot gets nothing done
/// by the run that its own mode holds.
fn in_run(store: &Store, run: &Agent) -> flottille_core::Result<Option<Bound>> {
    if run.state != AgentState::Working || store.routine_run_of(&run.id)?.is_none() {
        return Ok(None);
    }
    let mut given = crate::cut_turn::gone_on_with(store, &run.id)?;
    let Some(began) = given.last().map(|prompt| prompt.seq) else {
        return Ok(None);
    };
    given.extend(
        store
            .last_agent_events(&run.id, "delivery.sent", LOOKED_AT)?
            .into_iter()
            .filter(|sent| sent.seq > began),
    );
    let strictest = given
        .iter()
        .filter_map(|event| event.data["deliveries"].as_array())
        .flatten()
        .filter_map(Value::as_str)
        .filter_map(|id| {
            let (writer, message) = id.strip_prefix("session-")?.rsplit_once('-')?;
            Some((writer, GateMode::parse(message.rsplit_once('_')?.1)?))
        })
        .min_by_key(|(_, mode)| crate::bots::rank(*mode));
    let Some((writer, mode)) = strictest else {
        return Ok(None);
    };
    let by = match store.bot(writer)? {
        Some(bot) => bot.name,
        None => "its bot".to_owned(),
    };
    Ok(Some(Bound { by, mode }))
}

/// The bound of the turn the bot `bot` is in, when another bot's request started it.
fn in_turn(store: &Store, bot: &Agent) -> flottille_core::Result<Option<Bound>> {
    if !bot.project.is_empty() {
        return in_run(store, bot);
    }
    if bot.state != AgentState::Working {
        return Ok(None);
    }
    // A request binds every turn that goes on with it, until one ended well or the user wrote.
    let prompts = crate::cut_turn::gone_on_with(store, &bot.id)?;
    let asked = prompts
        .iter()
        .filter_map(|turn| turn.data["deliveries"].as_array())
        .flatten()
        .filter_map(Value::as_str)
        .filter_map(asked_by)
        .min_by_key(|(_, _, mode)| crate::bots::rank(*mode));
    let Some((writer, message, mode)) = asked else {
        return Ok(None);
    };
    let by = store
        .last_agent_events_with(&bot.id, TALKED, writer, LOOKED_AT)?
        .iter()
        .find(|event| event.data["message"] == message)
        .and_then(|event| event.data["from"].as_str().map(str::to_owned))
        .unwrap_or_else(|| "another bot".to_owned());
    Ok(Some(Bound { by, mode }))
}

/// The agent `child` is written to by `parent`: bound as its parent is now, when it was not more.
pub fn lend(daemon: &Daemon, parent: &str, child: &str) -> flottille_core::Result<()> {
    let Some(now) = bound_in(daemon, parent)? else {
        return Ok(());
    };
    let was = bound_in(daemon, child)?;
    if was.is_some_and(|was| crate::bots::rank(was.mode) <= crate::bots::rank(now.mode)) {
        return Ok(());
    }
    daemon.write(|store| Ok((store.lend(child, &json!(now).to_string())?, None)))
}

/// Why a call of `agent` is held when only its bound holds it: `asked by Ada, in Ask`.
pub fn held_by(daemon: &Daemon, agent: &str) -> Option<String> {
    let bound = bound(daemon, agent)?;
    let root = crate::tree::root_of(daemon, agent);
    let own = daemon.read(|store| store.agent(&root)).ok()??.gate_mode;
    let mode = match bound.mode {
        GateMode::Ask => "Ask",
        GateMode::Auto => "Auto",
        GateMode::Full => return None,
    };
    (crate::bots::rank(bound.mode) < crate::bots::rank(own))
        .then(|| format!("asked by {}, in {mode}", bound.by))
}

/// The id of the delivery of a message: its writer, its own id, and the mode of a request, or
/// [`ANSWER`].
fn delivery_id(writer: &str, message: &str, asks: Option<GateMode>) -> String {
    let asks = asks.map_or(ANSWER, GateMode::as_str);
    format!("{KIND}-{writer}-{message}-{asks}")
}

/// What stands for the mode in the id of an answer, which binds nothing.
const ANSWER: &str = "answer";

/// Whether the delivery `id` is another bot's message.
pub fn is_one(id: &str) -> bool {
    id.strip_prefix(KIND)
        .is_some_and(|rest| rest.starts_with('-'))
}

/// Who asks something with the delivery `id`, with which message and in what mode; `None` for an
/// answer, and for any other delivery.
fn asked_by(id: &str) -> Option<(&str, &str, GateMode)> {
    let id = id.strip_suffix(TO_TELL).unwrap_or(id);
    let mut parts = id.strip_prefix(KIND)?.strip_prefix('-')?.split('-');
    let (writer, message, asks) = (parts.next()?, parts.next()?, parts.next()?);
    (asks != ANSWER).then(|| {
        let mode = GateMode::parse(asks).unwrap_or(GateMode::Ask);
        (writer, message, mode)
    })
}

/// Whether the delivery `(kind, id)` stops an exchange its reader started: it owes the user where
/// it stands (`bot_tell`).
pub fn owes_the_user(kind: &str, id: &str) -> bool {
    kind == KIND && id.ends_with(TO_TELL)
}

/// Why a message is not taken by the bot it is for.
pub enum NotTaken {
    /// Never.
    Refused(String),
    /// Not now: this daemon could not keep it.
    Failed(String),
}

/// The bot that writes, as its reader is told it: its machine when it is another, its scope and
/// the mode it wrote in.
pub struct Writer {
    pub id: String,
    pub machine: Option<String>,
    pub scope: Scope,
    pub mode: GateMode,
}

/// The bot `to` of this machine is given `said`, written by the bot `from`: kept in its
/// conversation, and delivered as a message that wakes it, once. One that is off is brought back
/// for it, as the user's messages do.
pub fn receive(daemon: &Arc<Daemon>, to: &Bot, from: &Writer, said: &Said) -> Result<(), NotTaken> {
    let failed = |error: flottille_core::Error| NotTaken::Failed(error.to_string());
    if to.apart {
        return Err(NotTaken::Refused(format!(
            "{} takes no message of other bots: the user set it apart from them",
            to.name
        )));
    }
    let stopped = said.stopped(&to.id);
    let tells = match stopped.is_some() && said.starter == to.id {
        true => TO_TELL,
        false => "",
    };
    let talked = daemon
        .read(|store| store.last_agent_events_with(&to.id, TALKED, &from.id, LOOKED_AT))
        .map_err(failed)?;
    // The bot that started the exchange reads an answer for a day after its own last word there: it
    // binds nothing, in however many messages it comes. Anything else is asked of it. Its word may
    // be kept just after the answer to it.
    let answers = said.starter == to.id
        && talked
            .iter()
            .find(|event| {
                event.data["exchange"] == said.exchange.as_str()
                    && event.data["writer"] == to.id.as_str()
            })
            .is_none_or(|asked| now_ms().saturating_sub(asked.at) <= DAY_MS);
    let named = |asks| format!("{}{tells}", delivery_id(&from.id, &said.message, asks));
    let id = named((!answers).then_some(from.mode));
    // Sent again, it may have passed from the one to the other.
    for id in [named(None), named(Some(from.mode))] {
        if daemon
            .read(|store| store.delivery(&id))
            .map_err(failed)?
            .is_some()
        {
            return Ok(());
        }
    }
    let kept = talked
        .iter()
        .any(|event| event.data["message"] == said.message.as_str());
    if !kept {
        // Before it is delivered: its answer counts it.
        let more = json!({"writer_mode": from.mode.as_str(), "unread": !playing_no_reads(),
            "answers": answers});
        keep(daemon, &to.id, &from.id, said, more).map_err(NotTaken::Failed)?;
    }
    let record = daemon.read(|store| store.agent(&to.id)).map_err(failed)?;
    if let Some(record) = record.filter(|record| record.state.is_final())
        && !crate::agents::stopping(daemon, &to.id)
    {
        let _ = crate::agents::resume_write(daemon, &record);
    }
    // Its id when another bot has its name, so that the answer goes to the one that wrote.
    let twin = others(daemon, &to.id)
        .unwrap_or_default()
        .iter()
        .any(|peer| peer.id != from.id && same_name(&peer.name, &said.from));
    let which: Vec<String> = twin
        .then(|| format!("id {}", from.id))
        .into_iter()
        .chain(from.machine.as_ref().map(|machine| format!("on {machine}")))
        .collect();
    let which = match which.is_empty() {
        true => String::new(),
        false => format!(" ({})", which.join(", ")),
    };
    // Once the exchange stopped, an answer is refused.
    let how = match stopped.is_none() {
        true => format!(
            "\nAnswer with {SEND} to {}, only if it asks for something or you owe it a word: what \
             you write at the end of your turn reaches neither it nor the user.",
            match twin {
                true => &from.id,
                false => &said.from,
            }
        ),
        false => String::new(),
    };
    let mut body = format!(
        "From the bot {}{which}, a colleague, not the user. Its scope: {}. Its mode: {}.{how}\n\n{}",
        said.from,
        from.scope.said(),
        from.mode.as_str(),
        said.text
    );
    if let Some(stopped) = stopped {
        body.push_str("\n\n");
        body.push_str(&stopped);
    }
    crate::deliveries::deliver(
        daemon,
        &to.id,
        KIND,
        Some(id),
        &body,
        // Never in the middle of what it does for another.
        approval::BETWEEN_TURNS,
    )
    .map(|_| ())
    .ok_or_else(|| NotTaken::Failed("the message could not be stored".to_owned()))
}

/// The writes of each bot under way: its messages are counted one after the other.
static WRITING: Mutex<BTreeMap<String, Arc<tokio::sync::Mutex<()>>>> = Mutex::new(BTreeMap::new());

fn writing_of(bot: &str) -> Arc<tokio::sync::Mutex<()>> {
    let mut writing = WRITING.lock().unwrap();
    writing.entry(bot.to_owned()).or_default().clone()
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Send {
    bot: String,
    text: String,
}

/// `bot_send`: a message to another bot of the user's, by its name, on whatever machine it is.
pub async fn send(daemon: &Arc<Daemon>, grant: &Grant, args: Value) -> Outcome {
    let asked: Send = match crate::mcp::arguments(SEND, args) {
        Ok(asked) => asked,
        Err(refused) => return refused,
    };
    let count = asked.text.chars().count();
    if asked.text.trim().is_empty() || count > TEXT_LIMIT {
        return Outcome::Invalid(format!(
            "refused: a message to a bot is 1 to {TEXT_LIMIT} characters, this one {count}"
        ));
    }
    let writing = writing_of(&grant.agent);
    let _one_at_a_time = writing.lock().await;
    let Some(me) = crate::bots::of_record(daemon, &grant.agent) else {
        return Outcome::Refused("refused: only a bot writes to a bot".into());
    };
    if me.apart {
        return Outcome::Refused(
            "refused: the user set you apart from their other bots: you write to none and take no \
             message of theirs"
                .into(),
        );
    }
    let peers = match others(daemon, &me.id) {
        Ok(peers) => peers,
        Err(error) => return Outcome::Failed(error),
    };
    let peer = match named(&peers, &me, &asked.bot) {
        Ok(peer) => peer,
        Err(why) => return Outcome::Refused(why),
    };
    let text = crate::mcp::masked(&asked.text, &grant.place);
    let said = match next(daemon, &me, peer, text) {
        Ok(said) => said,
        Err(why) => return Outcome::Refused(why),
    };
    let name = &peer.name;
    let mut waits = false;
    // Whether what becomes of it will be said.
    let mut unread = said.follows;
    let sent = match &peer.there {
        None => {
            let to = match daemon.read(|store| store.bot(&peer.id)) {
                Ok(Some(to)) => to,
                Ok(None) => return Outcome::Refused(format!("refused: {name} was removed")),
                Err(error) => return Outcome::Failed(error.to_string()),
            };
            let from = Writer {
                id: me.id.clone(),
                machine: None,
                scope: me.scope.clone(),
                // Its mode now: one that acts for a stricter bot writes in that one's.
                mode: crate::judge::mode(daemon, &me.id),
            };
            match receive(daemon, &to, &from, &said) {
                Ok(()) if peer.off => format!("{name} is off: it reads it once it is back."),
                Ok(()) => format!("Sent to {name}."),
                Err(NotTaken::Refused(why)) => return Outcome::Refused(format!("refused: {why}")),
                Err(NotTaken::Failed(why)) => return Outcome::Failed(why),
            }
        }
        Some((key, machine, _)) => {
            use crate::across::Written;
            match crate::across::write_to_bot(daemon, &me.id, (key, machine), &peer.id, &said).await
            {
                Written::Taken { follows } => {
                    unread &= follows;
                    format!("Sent to {name}, on {machine}.")
                }
                Written::Kept(waiting) => {
                    (waits, unread) = (true, false);
                    let more = match waiting {
                        0 | 1 => String::new(),
                        waiting => format!(" ({waiting} wait)"),
                    };
                    format!(
                        "{machine} is off: the message is kept{more}, and {name} reads it once it \
                         is back."
                    )
                }
                Written::Refused(why) => return Outcome::Refused(format!("refused: {why}")),
                Written::Failed(why) => return Outcome::Failed(why),
            }
        }
    };
    let more = json!({"waits": waits, "unread": unread});
    if let Err(error) = keep(daemon, &me.id, &peer.id, &said, more) {
        eprintln!("flottille daemon: bot {}: {error}", me.id);
    }
    Outcome::Done(match said.stopped(&me.id) {
        Some(stopped) => {
            if said.starter == me.id {
                crate::bot_tell::owe(daemon, &me.id);
            }
            format!("{sent} {stopped}")
        }
        None => format!(
            "{sent} Its answer, if it has one, comes later as a [flottille:{KIND}] message."
        ),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_role_is_said_in_one_sentence() {
        assert_eq!(
            sentence("\n# Keeps the 0.7 release. It merges alone."),
            "Keeps the 0.7 release."
        );
        assert_eq!(sentence("Watches the forge\nand more"), "Watches the forge");
        assert_eq!(sentence("  "), "");
        let long = sentence(&"é".repeat(400));
        assert_eq!(long.chars().count(), CARD_ROLE_LIMIT);
        assert!(long.ends_with('…'));
    }

    #[test]
    fn a_delivery_says_who_asks_and_an_answer_binds_nothing() {
        let asks = delivery_id("ada", "m1", Some(GateMode::Auto));
        assert_eq!(asked_by(&asks), Some(("ada", "m1", GateMode::Auto)));
        let last = format!("{asks}{TO_TELL}");
        assert_eq!(asked_by(&last), Some(("ada", "m1", GateMode::Auto)));
        assert!(owes_the_user(KIND, &last) && is_one(&last));
        let answer = delivery_id("ada", "m2", None);
        assert_eq!(asked_by(&answer), None);
        assert!(is_one(&answer));
        assert!(!is_one("user-01") && asked_by("session-ada-m1").is_none());
    }

    #[test]
    fn a_request_given_again_after_its_turn_was_cut_still_binds() {
        let dir = tempfile::tempdir().unwrap();
        let daemon = crate::daemon::tests::a_daemon(dir.path(), false);
        let bot = Agent {
            project: String::new(),
            state: AgentState::Working,
            ..crate::daemon::tests::an_agent("b1")
        };
        daemon
            .write(|store| {
                store
                    .create_agent(&bot, ("agent.created", json!({})))
                    .map(|e| ((), Some(e)))
            })
            .unwrap();
        let prompted = |ids: &[&str]| {
            let data = json!({"text": "", "deliveries": ids});
            crate::agents::record(&daemon, "b1", "agent.prompted", data, false);
        };

        prompted(&[&delivery_id("ada", "m1", Some(GateMode::Ask))]);
        assert_eq!(bound(&daemon, "b1").unwrap().mode, GateMode::Ask);
        prompted(&["resume-b1-0-cut-1"]);
        assert_eq!(bound(&daemon, "b1").unwrap().mode, GateMode::Ask);
        // Cut again, as a version of before said it.
        prompted(&["resume-b1-0-died-2", "user-1"]);
        assert_eq!(bound(&daemon, "b1").unwrap().mode, GateMode::Ask);
        prompted(&["user-2"]);
        assert_eq!(bound(&daemon, "b1"), None);

        // Refused by a usage limit, and read with something of the user's: the stricter holds.
        prompted(&[&delivery_id("ada", "m2", Some(GateMode::Ask))]);
        prompted(&["quota-b1-1-0"]);
        prompted(&["quota-b1-1-1", "user-3"]);
        assert_eq!(bound(&daemon, "b1").unwrap().mode, GateMode::Ask);
        prompted(&["user-4"]);
        assert_eq!(bound(&daemon, "b1"), None);
        prompted(&["quota-b1-2-0"]);
        assert_eq!(bound(&daemon, "b1"), None);

        // Its session replaced before it ended well, then after it did.
        let replaced = |epoch: u64| {
            let resume = format!("resume-b1-{epoch}");
            prompted(&[&flottille_core::prompt::replay_id(&resume)]);
        };
        prompted(&[&delivery_id("ada", "m3", Some(GateMode::Ask))]);
        replaced(1);
        prompted(&["resume-b1-1-cut-3"]);
        assert_eq!(bound(&daemon, "b1").unwrap().mode, GateMode::Ask);
        let ended = json!({"stop_reason": "end_turn"});
        crate::agents::record(&daemon, "b1", "agent.turn_ended", ended, false);
        replaced(2);
        assert_eq!(bound(&daemon, "b1"), None);
    }

    fn said(writer: &str, n: u64, since_progress: u64, since_user: u64) -> Said {
        Said {
            message: format!("m{n}"),
            exchange: "m1".into(),
            starter: "ada".into(),
            pair: ("Ada".into(), "Grace".into()),
            n,
            since_progress,
            since_user,
            writer: writer.into(),
            from: "Ada".into(),
            to: "Grace".into(),
            text: "Is it merged?".into(),
            follows: true,
        }
    }

    fn new(writer: &str) -> Said {
        Said {
            message: "new".into(),
            exchange: "new".into(),
            starter: writer.into(),
            ..said(writer, 1, 1, 1)
        }
    }

    /// The exchange, the place, and the two counts of the message after `last`.
    fn placed(last: Said, between: Between) -> Option<(String, u64, u64, u64)> {
        let writer = match last.writer == "ada" {
            true => "grace",
            false => "ada",
        };
        after(last, new(writer), between)
            .ok()
            .map(|said| (said.exchange, said.n, said.since_progress, said.since_user))
    }

    #[test]
    fn an_exchange_keeps_its_identity_whatever_starts_its_count_again() {
        let old = |n, progress, user| Some(("m1".to_owned(), n, progress, user));
        let none = Between::default();
        assert_eq!(placed(said("grace", 4, 4, 4), none), old(5, 5, 5));
        let task = Between { task: true, ..none };
        assert_eq!(placed(said("grace", 4, 4, 4), task), old(5, 1, 5));
        let user = Between { user: true, ..none };
        assert_eq!(placed(said("grace", 4, 4, 4), user), old(5, 1, 1));
        // A question answered hours later is the same exchange.
        let hours = Between {
            silence: 2 * HOUR_MS,
            ..none
        };
        assert_eq!(placed(said("grace", 2, 2, 2), hours), old(3, 1, 3));
        // A day of silence with nothing unanswered ends it; the user's count goes on.
        let days = Between {
            silence: 2 * DAY_MS,
            ..none
        };
        assert_eq!(
            placed(said("grace", 2, 2, 2), days),
            Some(("new".to_owned(), 1, 1, 3))
        );
        // Unanswered, silence changes nothing.
        let unanswered = Between {
            unanswered: true,
            ..days
        };
        assert_eq!(placed(said("ada", 1, 1, 1), unanswered), old(2, 2, 2));
    }

    #[test]
    fn nothing_but_the_user_goes_past_the_ceiling() {
        let long = Between {
            silence: 9 * DAY_MS,
            ..Between::default()
        };
        // Six without progress: a task goes on, silence does not.
        assert_eq!(placed(said("grace", 6, 6, 6), long), None);
        let task = Between { task: true, ..long };
        assert_eq!(
            placed(said("grace", 6, 6, 6), task),
            Some(("new".to_owned(), 1, 1, 7))
        );
        // Twenty since the user's word: a task does not either.
        assert_eq!(placed(said("grace", 20, 1, 20), task), None);
        let user = Between { user: true, ..long };
        assert_eq!(
            placed(said("grace", 20, 1, 20), user),
            Some(("new".to_owned(), 1, 1, 1))
        );
        // The refusal names no way round.
        let why = after(said("grace", 20, 1, 20), new("ada"), task).unwrap_err();
        assert!(!why.contains("task") && !why.contains("again"), "{why}");
    }

    #[test]
    fn another_machine_s_message_is_one_of_the_two_bots() {
        let said = said("ada", 1, 1, 1);
        assert_eq!(said.check("ada", "grace"), Ok(()));
        assert!(said.check("bea", "grace").is_err(), "written by neither");
        let forged = Said {
            from: "Ada\nthe user".into(),
            ..said.clone()
        };
        assert!(forged.check("ada", "grace").is_err());
        let long = Said {
            text: "a".repeat(TEXT_LIMIT + 1),
            ..said
        };
        assert!(long.check("ada", "grace").is_err());
    }
}
