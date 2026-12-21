//! The sessions a bot launches (`docs/bots.md`, "The sessions it launches"): `led` sessions whose
//! pilot is a bot, on this machine or on another. They are the user's: they never end with the
//! bot, and the bot is woken only when one reports, asks, ends or fails, never at a plain end of a
//! turn. One that ends a turn with neither a report nor a question and then sits idle is reminded
//! once to end with `report` or `ask`; a second such turn wakes the bot, saying what the user
//! wrote to it meanwhile. The session works for the bot, and is told so by its name (#2049).

use std::sync::Arc;

use flottille_core::agent::{Agent, AgentState};
use flottille_core::approval;
use flottille_core::secrets;
use flottille_core::store::{AgentChange, Store, now_ms};
use serde_json::json;

use crate::daemon::Daemon;
use crate::deliveries;

/// How long a session a bot leads sits idle after a turn that neither reported nor asked, before
/// it is reminded to end with `report` or `ask`.
pub const IDLE_MS: u64 = 10 * 60 * 1000;

/// The hidden mark of the turn a session a bot leads went quiet at: the user's messages after it
/// are said when the bot is woken.
const WENT_QUIET: &str = "agent.went_quiet";

/// What the session is reminded with: it names the bot it works for.
pub fn reminder(bot: &str) -> String {
    format!(
        "Your last turns ended with neither report nor ask. When your work is done, end with \
         report; when you need an answer to go on, ask with ask: the bot {bot} hears of your \
         work only then."
    )
}

/// What the bot is told of a session that went idle twice.
pub const WENT_IDLE: &str = "went idle without reporting: it ended a turn with neither report nor \
    ask, then another after a reminder.";

/// The user's messages a wake says at most, each cut.
const USER_MESSAGES: usize = 5;
const USER_MESSAGE_CHARS: usize = 600;

/// Whether a bot leads `session`: one of this machine, or one of another machine that launched it
/// here.
pub fn led_by_bot(daemon: &Daemon, session: &Agent) -> bool {
    bot_of(daemon, session).is_some()
}

/// The id of the bot that leads `session`, on the bot's own machine: `None` for any other
/// session. Read only for a led session, whose pilot it is: a list of sessions asks it of each.
pub fn bot_of(daemon: &Daemon, session: &Agent) -> Option<String> {
    let pilot = session.launched_by.as_deref().filter(|_| session.led)?;
    match crate::across::is_stand_in(pilot) {
        // A pilot of another machine: its launch said whether it is a bot.
        true => crate::across::led_by_bot(daemon, session)
            .then(|| crate::across::caller_of(daemon, session, "led"))
            .flatten(),
        false => crate::bots::is_bot(daemon, pilot).then(|| pilot.to_owned()),
    }
}

/// The name of the bot `pilot` is, the pilot of a session: one of this machine by its record,
/// one of another stood in for here as that machine lists it. `None` for any other pilot.
pub fn bot_named(daemon: &Daemon, pilot: &str) -> Option<String> {
    match crate::bots::of_record(daemon, pilot) {
        Some(bot) => Some(bot.name),
        None => crate::link::bot_stood_in(daemon, pilot).map(|(name, _)| name),
    }
}

/// Whether the turn that just ended asked (`ask`) or reported (`report`).
fn asked_or_reported(daemon: &Daemon, session: &str) -> bool {
    let seq_of = |name: &str| {
        daemon
            .read(|store| store.last_agent_events(session, name, 1))
            .ok()
            .and_then(|events| events.first().map(|event| event.seq))
            .unwrap_or(0)
    };
    let prompted = seq_of("agent.prompted");
    seq_of("agent.asked") > prompted || seq_of("agent.reported") > prompted
}

fn quiet(daemon: &Daemon, id: &str, turns: u32) {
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
}

/// A turn of a session ended: for one a bot leads, a report or a question starts the count of
/// idle turns again; a plain turn with nothing to wait for counts, and the one after the reminder
/// wakes the bot.
pub fn turn_ended(daemon: &Arc<Daemon>, session: &Agent, stop_reason: &str) {
    if !led_by_bot(daemon, session) {
        return;
    }
    if asked_or_reported(daemon, &session.id) {
        if session.quiet_turns != 0 {
            quiet(daemon, &session.id, 0);
        }
        return;
    }
    if stop_reason != "end_turn" {
        return;
    }
    let queued = daemon
        .read(|store| store.deliveries(&session.id, "queued"))
        .is_ok_and(|queued| !queued.is_empty());
    let asking = daemon
        .read(|store| store.pending_requests_of(&session.id))
        .is_ok_and(|requests| !requests.is_empty());
    if queued || asking || session.waiting_on_answer {
        return;
    }
    match session.quiet_turns {
        0 => {
            quiet(daemon, &session.id, 1);
            crate::agents::record(daemon, &session.id, WENT_QUIET, json!({}), false);
        }
        2 => {
            quiet(daemon, &session.id, 3);
            let last = crate::tree::last_messages(daemon, &session.id)
                .pop()
                .unwrap_or_else(|| "(no message)".to_owned());
            let said = [user_meanwhile(daemon, &session.id)]
                .into_iter()
                .flatten()
                .chain([format!(
                    "Its last message:\n\n{}",
                    crate::mcp::cut(&last, 2_000)
                )])
                .collect::<Vec<_>>()
                .join("\n\n");
            crate::subscriptions::wake_pilots(daemon, session, WENT_IDLE, &said);
        }
        // Waits for the reminder, its clock started again by this turn; or the bot was told.
        _ => {}
    }
}

/// What the user wrote to the session since it went quiet, masked and cut: `None` when nothing.
fn user_meanwhile(daemon: &Daemon, session: &str) -> Option<String> {
    let since = daemon
        .read(|store| store.last_agent_events(session, WENT_QUIET, 1))
        .ok()?
        .first()?
        .seq;
    let events = daemon
        .read(|store| store.agent_events(session, since, 500))
        .unwrap_or_default();
    let env = std::env::vars_os().collect();
    let messages: Vec<String> = events
        .iter()
        .filter(|event| event.name == "delivery.queued" && event.data["kind"] == "user")
        .filter_map(|event| {
            let id = event.data["delivery"].as_str()?;
            daemon.read(|store| store.delivery(id)).ok().flatten()
        })
        .filter(|delivery| delivery.state != "withdrawn")
        .map(|delivery| {
            let text = secrets::mask(&delivery.body, &env);
            format!("> {}", crate::mcp::cut(&text, USER_MESSAGE_CHARS))
        })
        .collect();
    if messages.is_empty() {
        return None;
    }
    let skip = messages.len().saturating_sub(USER_MESSAGES);
    Some(format!(
        "The user wrote to it meanwhile (the last {} of {}):\n{}",
        messages.len() - skip,
        messages.len(),
        messages[skip..].join("\n")
    ))
}

/// The sessions bots lead that went quiet and sat idle [`IDLE_MS`] since their last turn: each is
/// reminded once. Looked at by the sweep, on the store's clock.
pub fn remind_idle(daemon: &Arc<Daemon>) {
    let now = now_ms();
    for session in daemon.read(Store::live_agents).unwrap_or_default() {
        if session.quiet_turns != 1
            || session.state != AgentState::Idle
            || !led_by_bot(daemon, &session)
        {
            continue;
        }
        let ended = daemon
            .read(|store| store.last_agent_events(&session.id, "agent.turn_ended", 1))
            .ok()
            .and_then(|events| events.first().map(|event| event.at))
            .unwrap_or(session.updated_at);
        if now.saturating_sub(ended) < IDLE_MS {
            continue;
        }
        quiet(daemon, &session.id, 2);
        let bot = session
            .launched_by
            .as_deref()
            .and_then(|pilot| bot_named(daemon, pilot))
            .unwrap_or_else(|| "that leads this session".to_owned());
        deliveries::deliver(
            daemon,
            &session.id,
            "reminder",
            Some(format!("reminder-{}-{now}", session.id)),
            &reminder(&bot),
            approval::BETWEEN_TURNS,
        );
    }
}

/// Whether the user's message `kind` taken by `session` starts its count of idle turns again: a
/// session a bot leads keeps counting while the user talks to it, and the wake says what they
/// wrote.
pub fn counts_through(daemon: &Daemon, session: &Agent, kind: &str) -> bool {
    kind == "user" && led_by_bot(daemon, session)
}

/// The bot `bot` is removed: the sessions it leads stay as they are, the user's, at rest. Each of
/// this machine is released here, and each machine that runs one releases it there by the same
/// code (`release`): nothing is said to them.
pub fn bot_removed(daemon: &Arc<Daemon>, bot: &str) {
    let led: Vec<Agent> = daemon
        .read(|store| store.agents())
        .unwrap_or_default()
        .into_iter()
        .filter(|agent| agent.led && agent.launched_by.as_deref() == Some(bot))
        .collect();
    for session in &led {
        release(daemon, session, bot);
    }
    crate::across::bot_removed(daemon, bot);
}

/// The session `session`, which the bot `bot` (of this machine or of another) led, is released
/// as the bot is removed, on the machine it runs on: its questions still open to the bot go to the
/// user, it records no bot and no launcher any more, a plain session of the user's, and nothing
/// is delivered to it.
pub fn release(daemon: &Arc<Daemon>, session: &Agent, bot: &str) {
    crate::tree::questions_to_user(daemon, session, bot, None);
    crate::across::released(daemon, session);
    let _ = daemon.write(|store| store.release_session(&session.id).map(|()| ((), None)));
}
