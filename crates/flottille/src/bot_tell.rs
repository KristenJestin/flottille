//! `tell` (`docs/bots.md`, "What the user sees"): a bot speaks to the user only through it. Its
//! text is a message of the bot's in its conversation (`agent.told`), with its notification; the
//! rest of a turn, its text included, is its work, which its page hides unless the user shows it.
//!
//! So that a bot never leaves the user unanswered, a turn that took a message of the user's and
//! ends without a `tell` (or a question of its to the user) is reminded once; when the turn of
//! that reminder ends without one too, its last message is told for it.

use std::sync::Arc;

use flottille_core::approval;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::daemon::Daemon;
use crate::mcp::{Grant, Outcome};

/// The tool only a bot has.
pub const TOOL: &str = "tell";

/// The event of what a bot told the user: a message of its in its conversation.
pub const TOLD: &str = "agent.told";

/// The kind of the reminder of an unanswered message of the user's.
pub const REMINDER: &str = "tell-reminder";

/// What the reminder says.
pub const REMINDER_TEXT: &str = "You did not answer the user: answer with tell.";

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Call {
    text: String,
}

/// Where a bot that owes the user an answer stands with its reminder, as the store keeps it
/// (`bots.owed`), so that a restart of the daemon forgets no message of the user's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Reminder {
    /// Not sent: the turn that took the user's message has not ended yet.
    None,
    /// Sent, not read yet.
    Queued,
    /// Read: the turn under way is the last chance to tell.
    Taken,
}

impl Reminder {
    fn word(self) -> &'static str {
        match self {
            Reminder::None => "owed",
            Reminder::Queued => "reminded",
            Reminder::Taken => "last",
        }
    }

    fn of(word: &str) -> Option<Reminder> {
        match word {
            "owed" => Some(Reminder::None),
            "reminded" => Some(Reminder::Queued),
            "last" => Some(Reminder::Taken),
            _ => None,
        }
    }
}

/// Where the bot stands with a message of the user's: `None` when it owes nothing.
fn owed(daemon: &Daemon, bot: &str) -> Option<Reminder> {
    daemon
        .read(|store| store.bot_owed(bot))
        .ok()
        .flatten()
        .as_deref()
        .and_then(Reminder::of)
}

fn set_owed(daemon: &Daemon, bot: &str, reminder: Option<Reminder>) {
    if let Err(error) = daemon.write(|store| {
        store.set_bot_owed(bot, reminder.map(Reminder::word))?;
        Ok(((), None::<flottille_core::protocol::Event>))
    }) {
        eprintln!("flottille daemon: bot {bot}: {error}");
    }
}

/// The bot owes the user a word: where its exchange with another bot stopped (`bot_talk`). One it
/// owes already is that one.
pub fn owe(daemon: &Daemon, bot: &str) {
    if owed(daemon, bot).is_none() {
        set_owed(daemon, bot, Some(Reminder::None));
    }
}

/// `tell {text}`: the text becomes a message of the bot's to the user, masked.
pub fn tool(daemon: &Daemon, grant: &Grant, args: Value) -> Outcome {
    let call: Call = match crate::mcp::arguments(TOOL, args) {
        Ok(call) => call,
        Err(refused) => return refused,
    };
    if !crate::bots::is_bot(daemon, &grant.agent) {
        return Outcome::Refused(
            "refused: only a bot tells the user: a session's messages are its own".into(),
        );
    }
    if call.text.trim().is_empty() {
        return Outcome::Invalid("refused: tell takes the text the user reads".into());
    }
    told(
        daemon,
        &grant.agent,
        &crate::mcp::masked(&call.text, &grant.place),
        false,
    );
    Outcome::Done("The user has it in your conversation.".into())
}

/// Records what the bot told the user; `fallback` when it is a turn's last message, told for it.
fn told(daemon: &Daemon, bot: &str, text: &str, fallback: bool) {
    set_owed(daemon, bot, None);
    let mut data = json!({"text": text});
    if fallback {
        data["fallback"] = true.into();
    }
    crate::agents::record(daemon, bot, TOLD, data, true);
}

/// What a bot taking deliveries changes: a message of the user's is owed an answer, and the
/// reminder read makes this turn the last before its text is told for it.
pub fn took(daemon: &Daemon, agent: &str, taken: &[(String, String)]) {
    let user = taken.iter().any(|(kind, id)| {
        kind == approval::USER && !flottille_core::prompt::is_replay(id)
                // Where an exchange with another bot stopped is owed to them too.
                || crate::bot_talk::owes_the_user(kind, id)
    });
    let reminded = taken.iter().any(|(kind, _)| kind == REMINDER);
    if !(user || reminded) || !crate::bots::is_bot(daemon, agent) {
        return;
    }
    // Read and written in one hold of the store: a turn's end in between changes nothing.
    let changed = daemon.write(|store| {
        let now = store.bot_owed(agent)?;
        let now = now.as_deref().and_then(Reminder::of);
        let next = match now {
            Some(_) if reminded => Some(Reminder::Taken),
            Some(now) => Some(now),
            None if user => Some(Reminder::None),
            None => None,
        };
        if next != now {
            store.set_bot_owed(agent, next.map(Reminder::word))?;
        }
        Ok(((), None::<flottille_core::protocol::Event>))
    });
    if let Err(error) = changed {
        eprintln!("flottille daemon: bot {agent}: {error}");
    }
}

/// At the end of a bot's turn: a message of the user's left unanswered is reminded once, then
/// the last message of the reminder's turn is told for it. A turn cancelled or failed decides
/// nothing: what it carried comes again.
pub fn turn_ended(daemon: &Arc<Daemon>, agent: &str, stop_reason: &str) {
    if matches!(stop_reason, "cancelled" | "failed") {
        return;
    }
    let reminder = owed(daemon, agent);
    // A question of its to the user is an answer too: its card reaches them.
    if reminder.is_some() && asked_the_user(daemon, agent) {
        set_owed(daemon, agent, None);
        return;
    }
    match reminder {
        Some(Reminder::None) => {
            set_owed(daemon, agent, Some(Reminder::Queued));
            crate::deliveries::deliver(
                daemon,
                agent,
                REMINDER,
                None,
                REMINDER_TEXT,
                approval::BETWEEN_TURNS,
            );
        }
        Some(Reminder::Taken) => {
            let last = crate::tree::last_messages_after(daemon, agent, turn_start(daemon, agent))
                .pop()
                .filter(|text| !text.trim().is_empty());
            match last {
                Some(text) => told(daemon, agent, &text, true),
                None => set_owed(daemon, agent, None),
            }
        }
        Some(Reminder::Queued) | None => {}
    }
}

/// Whether the agent asked the user a question with `ask` in its last turn.
fn asked_the_user(daemon: &Daemon, agent: &str) -> bool {
    let start = turn_start(daemon, agent);
    daemon
        .read(|store| store.last_agent_events(agent, "agent.asked", 1))
        .ok()
        .and_then(|events| events.into_iter().next())
        .is_some_and(|asked| asked.seq > start && asked.data["to"] == "user")
}

/// The event that started the agent's last turn: its last prompt.
fn turn_start(daemon: &Daemon, agent: &str) -> u64 {
    daemon
        .read(|store| store.last_agent_events(agent, "agent.prompted", 1))
        .ok()
        .and_then(|events| events.first().map(|event| event.seq))
        .unwrap_or(0)
}
