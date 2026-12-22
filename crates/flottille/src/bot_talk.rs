//! Bots between them (`docs/bots.md`, "Bots between them"): `bots` lists the user's other bots,
//! those of every machine as one list; `bot_send` writes to one by its name, which wakes it as a
//! message does. The answer comes back the same way.
//!
//! A bot's word is a colleague's, never the user's: it is a delivery of a kind of its own (`bot`),
//! which nothing that reads the user's messages reads. Each message is an event of both
//! conversations (`bot.talked`), and the exchange is counted from those: one that goes on with
//! nothing of the user nor of a task between stops, and the bot that started it tells the user.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use flottille_core::approval;
use flottille_core::bot::{Bot, BotState, Scope};
use flottille_core::store::now_ms;
use flottille_link::{CARD_ROLE_LIMIT, LightCard};
use flottille_protocol::talk::TALKED;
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
/// An exchange silent for this long is over: what is written next starts another.
const OVER_MS: u64 = 60 * 60 * 1000;
/// The longest message, in characters: a `session_send`'s.
const TEXT_LIMIT: usize = 8_000;
/// How many of the last messages between bots are looked at to count an exchange.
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
    /// Who wrote it and to whom, by their names.
    pub from: String,
    pub to: String,
    pub text: String,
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
            || self.exchange.chars().count() > 64
            || (self.starter != from && self.starter != to)
            || self.text.trim().is_empty()
            || self.text.chars().count() > TEXT_LIMIT
        {
            return Err("this is no message between two bots".to_owned());
        }
        Ok(())
    }

    /// Whether the exchange stops with it.
    fn stops(&self) -> bool {
        self.n >= MOST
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

    /// What `reader` is told of an exchange that stops with this message.
    fn stopped(&self, reader: &str) -> String {
        format!(
            "This exchange stops here, {MOST} messages with nothing of the user nor of a task \
             between: {}.",
            self.who_tells(reader)
        )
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

/// The place of the next message of `me` to `peer` in their exchange: the one going on, or a new
/// one. The refusal when it stopped.
fn next(daemon: &Daemon, me: &Bot, peer: &Peer, text: String) -> Result<Said, String> {
    let message = flottille_core::agent::new_id().map_err(|error| format!("failed: {error}"))?;
    let new = Said {
        exchange: message.clone(),
        message,
        starter: me.id.clone(),
        pair: (me.name.clone(), peer.name.clone()),
        n: 1,
        from: me.name.clone(),
        to: peer.name.clone(),
        text,
    };
    let talked = daemon
        .read(|store| store.last_agent_events(&me.id, TALKED, LOOKED_AT))
        .map_err(|error| format!("failed: {error}"))?;
    let mut with_them = talked
        .iter()
        .filter(|event| event.data["with"] == peer.id.as_str());
    let Some(latest) = with_them.next() else {
        return Ok(new);
    };
    let Ok(last) = serde_json::from_value::<Said>(latest.data.clone()) else {
        return Ok(new);
    };
    // Two messages that crossed may be kept out of their order: the exchange is at its furthest.
    let n = with_them
        .filter(|event| event.data["exchange"] == last.exchange.as_str())
        .filter_map(|event| event.data["n"].as_u64())
        .fold(last.n, u64::max);
    if now_ms().saturating_sub(latest.at) > OVER_MS || moved_since(daemon, &me.id, latest.at) {
        return Ok(new);
    }
    let last = Said { n, ..last };
    if last.stops() {
        return Err(format!(
            "refused: your exchange with {} stopped after {MOST} messages with nothing of the \
             user nor of a task between: {}. Write again once the user, or a task of yours, needs \
             it",
            peer.name,
            last.who_tells(&me.id)
        ));
    }
    Ok(Said {
        exchange: last.exchange,
        starter: last.starter,
        pair: last.pair,
        n: n + 1,
        ..new
    })
}

/// Whether the user wrote to the bot, or one of its tasks changed, since `at`.
fn moved_since(daemon: &Daemon, bot: &str, at: u64) -> bool {
    daemon
        .read(|store| {
            let wrote = store
                .last_deliveries_of(bot, approval::USER, 16)?
                .iter()
                .any(|delivery| {
                    delivery.created_at > at && !flottille_core::prompt::is_replay(&delivery.id)
                });
            Ok(wrote
                || store
                    .bot_tasks(bot)?
                    .iter()
                    .any(|task| task.updated_at > at))
        })
        .unwrap_or(false)
}

/// Keeps `said` in the conversation of the bot `bot`, exchanged with the bot `with`. Never hushed,
/// as what its compaction does is: the user sees every message.
fn keep(daemon: &Daemon, bot: &str, with: &str, said: &Said) -> Result<(), String> {
    let mut data = json!(said);
    data["agent"] = bot.into();
    data["with"] = with.into();
    data["line"] = said.line().into();
    daemon
        .write(|store| {
            let event = store.append_agent_event(bot, TALKED, data, false)?;
            Ok(((), Some(event)))
        })
        .map_err(|error| error.to_string())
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

/// The bot `to` of this machine is given `said`, written by the bot `from` (of the machine named
/// `machine` when it is another): kept in its conversation, and delivered as a message that wakes
/// it, once. One that is off is brought back for it, as the user's messages do.
pub fn receive(
    daemon: &Arc<Daemon>,
    to: &Bot,
    from: &str,
    machine: Option<&str>,
    said: &Said,
) -> Result<(), NotTaken> {
    let failed = |error: flottille_core::Error| NotTaken::Failed(error.to_string());
    if to.apart {
        return Err(NotTaken::Refused(format!(
            "{} takes no message of other bots: the user set it apart from them",
            to.name
        )));
    }
    let stops = said.stops();
    let tells = match stops && said.starter == to.id {
        true => TO_TELL,
        false => "",
    };
    let id = format!("{KIND}-{from}-{}{tells}", said.message);
    if daemon
        .read(|store| store.delivery(&id))
        .map_err(failed)?
        .is_some()
    {
        return Ok(());
    }
    let kept = daemon
        .read(|store| store.last_agent_events(&to.id, TALKED, LOOKED_AT))
        .map_err(failed)?
        .iter()
        .any(|event| event.data["message"] == said.message.as_str());
    if !kept {
        // Before it is delivered: its answer counts it.
        keep(daemon, &to.id, from, said).map_err(NotTaken::Failed)?;
    }
    let record = daemon.read(|store| store.agent(&to.id)).map_err(failed)?;
    if let Some(record) = record.filter(|record| record.state.is_final())
        && !crate::agents::stopping(daemon, &to.id)
    {
        let _ = crate::agents::resume_write(daemon, &record);
    }
    let on = machine.map_or(String::new(), |machine| format!(" (on {machine})"));
    let mut body = format!(
        "From the bot {}{on}, a colleague, not the user:\n\n{}",
        said.from, said.text
    );
    if stops {
        body.push_str("\n\n");
        body.push_str(&said.stopped(&to.id));
    }
    crate::deliveries::deliver(daemon, &to.id, KIND, Some(id), &body, approval::URGENT)
        .map(|_| ())
        .ok_or_else(|| NotTaken::Failed("the message could not be stored".to_owned()))
}

/// The writes of each bot under way: its messages are counted one after the other.
static WRITING: Mutex<BTreeMap<String, Arc<tokio::sync::Mutex<()>>>> = Mutex::new(BTreeMap::new());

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
    let writing = {
        let mut writing = WRITING.lock().unwrap();
        writing.entry(grant.agent.clone()).or_default().clone()
    };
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
    let sent = match &peer.there {
        None => {
            let to = match daemon.read(|store| store.bot(&peer.id)) {
                Ok(Some(to)) => to,
                Ok(None) => return Outcome::Refused(format!("refused: {name} was removed")),
                Err(error) => return Outcome::Failed(error.to_string()),
            };
            match receive(daemon, &to, &me.id, None, &said) {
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
                Written::Taken => format!("Sent to {name}, on {machine}."),
                Written::Kept => format!(
                    "{machine} is off: the message is kept, and {name} reads it once it is back."
                ),
                Written::Refused(why) => return Outcome::Refused(format!("refused: {why}")),
                Written::Failed(why) => return Outcome::Failed(why),
            }
        }
    };
    if let Err(error) = keep(daemon, &me.id, &peer.id, &said) {
        eprintln!("flottille daemon: bot {}: {error}", me.id);
    }
    Outcome::Done(match said.stops() {
        true => {
            if said.starter == me.id {
                crate::bot_tell::owe(daemon, &me.id);
            }
            format!("{sent} {}", said.stopped(&me.id))
        }
        false => format!(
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
    fn another_machine_s_message_is_one_of_the_two_bots() {
        let said = Said {
            message: "m1".into(),
            exchange: "m1".into(),
            starter: "ada".into(),
            pair: ("Ada".into(), "Grace".into()),
            n: 1,
            from: "Ada".into(),
            to: "Grace".into(),
            text: "Is it merged?".into(),
        };
        assert_eq!(said.check("ada", "grace"), Ok(()));
        assert!(said.check("bea", "grace").is_err(), "started by neither");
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
