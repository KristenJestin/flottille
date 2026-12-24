//! What a bot's face plays once, over its state (`docs/bots.md`, "Its face"): something of the
//! bot's went well (`done`) or wrong (`error`). The daemon says it (`bot.reaction`), the bot is
//! asked nothing. It is a moment and not a state: no answer says it again, and a client that was
//! not there does not play it.
//!
//! It is said where it is seen: a session a bot of another machine leads here, a pull request it
//! follows here, are told to its machine, which says it as it does its own, to its clients and to
//! every machine.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use flottille_core::bot::{FACE_REACTIONS, REACTIONS_APART_MS};
use flottille_core::store::now_ms;
use flottille_link::{BotReaction, MachineMessage, Message};
use flottille_protocol::Event;
use serde_json::{Value, json};

use crate::daemon::Daemon;

/// How long a turn lasts for its end to be some work done.
const WORK_MS: u64 = 60_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Reaction {
    Done,
    Error,
}

impl Reaction {
    fn name(self) -> &'static str {
        FACE_REACTIONS[self as usize]
    }

    fn named(name: &str) -> Option<Reaction> {
        [Reaction::Done, Reaction::Error]
            .into_iter()
            .find(|reaction| reaction.name() == name)
    }
}

/// How far apart a bot's reactions are. `FLOTTILLE_REACTIONS_APART_MS` changes it, for tests.
fn apart() -> u64 {
    std::env::var("FLOTTILLE_REACTIONS_APART_MS")
        .ok()
        .and_then(|ms| ms.parse().ok())
        .unwrap_or(REACTIONS_APART_MS)
}

/// What is kept of the reactions, while the daemon runs.
#[derive(Default)]
pub struct Reactions {
    last: Mutex<HashMap<String, Last>>,
    /// The pull requests whose checks last failed, each with the bot it is of.
    red: Mutex<HashSet<(String, String)>>,
}

/// The last reaction of a bot: when it was said, what it was about, and the one that waits.
struct Last {
    at: u64,
    about: String,
    next: Option<Reaction>,
}

/// The bot `agent` acts for, of this machine or of another (its stand-in here): itself, or the one
/// that launched and leads its session.
fn bot_over(daemon: &Daemon, agent: &str) -> Option<String> {
    let root = crate::tree::root_of(daemon, agent);
    if crate::bots::acts_as_bot(daemon, &root) {
        return Some(root);
    }
    let session = daemon.read(|store| store.agent(&root)).ok().flatten()?;
    session
        .launched_by
        .filter(|pilot| session.led && crate::bots::acts_as_bot(daemon, pilot))
}

/// The bot `bot` reacts to `about`: said at once, or, within thirty seconds of the last one, once
/// they are over, the last that came winning. What several of its agents are told of once is one.
pub(crate) fn react(daemon: &Arc<Daemon>, bot: &str, reaction: Reaction, about: String) {
    if let Some((id, machine)) = bot.split_once('@') {
        let said = BotReaction {
            bot: id.to_owned(),
            reaction: reaction.name().to_owned(),
            yours: true,
        };
        tell(daemon, Some(machine), said);
        return;
    }
    let (now, apart) = (now_ms(), apart());
    let wait = {
        let mut last = daemon.reactions.last.lock().unwrap();
        let since = last.get(bot).map(|last| now.saturating_sub(last.at));
        match (last.get_mut(bot), since) {
            (Some(last), Some(since)) if since < apart => {
                if last.about == about {
                    return;
                }
                last.about = about;
                if last.next.replace(reaction).is_some() {
                    return;
                }
                Some(apart - since)
            }
            _ => {
                let next = None;
                last.insert(
                    bot.to_owned(),
                    Last {
                        at: now,
                        about,
                        next,
                    },
                );
                None
            }
        }
    };
    let Some(wait) = wait else {
        return say(daemon, bot, reaction);
    };
    let (daemon, bot) = (daemon.clone(), bot.to_owned());
    let Ok(runtime) = tokio::runtime::Handle::try_current() else {
        return;
    };
    runtime.spawn(async move {
        tokio::time::sleep(Duration::from_millis(wait)).await;
        let next = {
            let mut last = daemon.reactions.last.lock().unwrap();
            last.get_mut(&bot).and_then(|last| {
                last.at = now_ms();
                last.next.take()
            })
        };
        if let Some(reaction) = next {
            say(&daemon, &bot, reaction);
        }
    });
}

/// Says the reaction of a bot of this machine, here and to every machine linked; never over a bot
/// that asks the user, nor one that is off.
fn say(daemon: &Arc<Daemon>, bot: &str, reaction: Reaction) {
    if !crate::bots::is_bot(daemon, bot)
        || ["asking", "offline"].contains(&crate::bots::expression(daemon, bot))
    {
        return;
    }
    let reaction = reaction.name();
    let _ = daemon.emit("bot.reaction", json!({"bot": bot, "reaction": reaction}));
    let said = BotReaction {
        bot: bot.to_owned(),
        reaction: reaction.to_owned(),
        yours: false,
    };
    tell(daemon, None, said);
}

/// Tells the machine of key `machine`, or every machine linked. Told once: one that is off, or of
/// before, plays nothing.
fn tell(daemon: &Daemon, machine: Option<&str>, said: BotReaction) {
    let (Ok(remote), Ok(runtime)) = (
        crate::link::remote_of(daemon),
        tokio::runtime::Handle::try_current(),
    ) else {
        return;
    };
    for link in remote.links_to(machine) {
        let message = Message::Machine(MachineMessage::Reaction(said.clone()));
        runtime.spawn(async move { link.send(&message).await });
    }
}

/// The machine named `name` said a reaction: of a bot of its own, which this machine's clients
/// play; or of one of this machine's, whose session or pull request is there.
pub(crate) fn told(daemon: &Arc<Daemon>, name: &str, said: &BotReaction) -> Result<(), String> {
    let reaction = Reaction::named(&said.reaction)
        .ok_or_else(|| format!("a face has no reaction {}", said.reaction))?;
    if said.yours {
        let about = format!("{name}: {}", said.reaction);
        react(daemon, &said.bot, reaction, about);
    } else {
        let _ = daemon.emit(
            "bot.reaction",
            json!({"bot": said.bot, "machine": name, "reaction": said.reaction}),
        );
    }
    Ok(())
}

/// What an event of the daemon makes a bot react to: its turn that ended after some work, a
/// session it leads that failed, a merge refused.
pub(crate) fn heard(daemon: &Arc<Daemon>, event: &Event) {
    let data = &event.data;
    let Some(agent) = data["agent"].as_str() else {
        return;
    };
    let reacts = match event.name.as_str() {
        "agent.turn_ended" if data["stop_reason"] == "end_turn" => {
            (worked(daemon, agent, event)).then(|| (agent.to_owned(), Reaction::Done))
        }
        "agent.failed" if crate::tree::root_of(daemon, agent) == agent => bot_over(daemon, agent)
            .filter(|bot| bot != agent)
            .map(|bot| (bot, Reaction::Error)),
        "agent.tool_served"
            if data["tool"] == "forge"
                && data["arguments"]["action"] == "merge"
                && data["gate"] != "deny"
                && (data["outcome"] == "failed" || data["outcome"] == "refused") =>
        {
            bot_over(daemon, agent).map(|bot| (bot, Reaction::Error))
        }
        _ => None,
    };
    if let Some((bot, reaction)) = reacts {
        react(daemon, &bot, reaction, format!("event {}", event.seq));
    }
}

/// A command `agent` left in the background, whose end it waits to be told, failed: the bot's
/// own, never one inside a call, whose answer says how it ended (a search that finds nothing
/// exits with 1 too).
pub(crate) fn command_failed(daemon: &Arc<Daemon>, agent: &str, run: &str) {
    if crate::bots::acts_as_bot(daemon, agent) {
        react(daemon, agent, Reaction::Error, format!("run {run}"));
    }
}

/// Whether the turn of the bot `id` that ended with `event` went well after some work: not its
/// compaction's, not one its limit or its provider cut.
fn worked(daemon: &Daemon, id: &str, event: &Event) -> bool {
    if !crate::bots::is_bot(daemon, id) || crate::compaction::bot::is_quiet(daemon, id) {
        return false;
    }
    // The next turn may have begun since.
    let last_before = |name: &str| {
        let last = daemon.read(|store| store.last_agent_events(id, name, 5));
        let mut last = last.unwrap_or_default().into_iter();
        last.find(|before| before.seq < event.seq)
    };
    let Some(began) = last_before("agent.prompted") else {
        return false;
    };
    event.at.saturating_sub(began.at) >= WORK_MS
        && ["agent.provider_error", "agent.provider_limit"]
            .iter()
            .all(|cut| last_before(cut).is_none_or(|cut| cut.seq < began.seq))
}

/// What a round found of the pull request a subscription of `agent` watches: merged, its checks
/// that failed, or that pass again after they did.
pub(crate) fn pull_moved(
    daemon: &Arc<Daemon>,
    agent: &str,
    pull: &str,
    events: &[&(&'static str, Value)],
) {
    let Some(bot) = bot_over(daemon, agent) else {
        return;
    };
    for (name, data) in events {
        let key = (bot.clone(), pull.to_owned());
        let red = || daemon.reactions.red.lock().unwrap();
        let reaction = match (*name, data["checks"].as_str()) {
            ("item.merged", _) => Reaction::Done,
            ("item.checks", Some("failing")) => {
                red().insert(key);
                Reaction::Error
            }
            ("item.checks", Some("passing")) if red().remove(&key) => Reaction::Done,
            _ => continue,
        };
        react(daemon, &bot, reaction, format!("{pull} {name}"));
    }
}
