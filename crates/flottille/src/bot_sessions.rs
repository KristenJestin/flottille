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

/// The kind of what a session is told when a bot leads it from now on, or no more, and of the
/// line its previous launcher is told (#2127).
pub const PILOT_KIND: &str = "pilot";
/// The line of a session's conversation that says a bot leads it now, attached to one of its
/// tasks: what led it before is kept in it, to give it back.
pub const TOOK: &str = "bot.took";
/// The line of a session's conversation that says the bot gave it back.
pub const GAVE_BACK: &str = "bot.gave_back";

/// Who `launcher` is, as a session and its lines name it: the user when none, a bot by its name,
/// any other agent by its title.
fn launcher_named(daemon: &Daemon, launcher: Option<&str>) -> String {
    let Some(launcher) = launcher else {
        return "the user".to_owned();
    };
    if let Some(bot) = bot_named(daemon, launcher) {
        return format!("the bot {bot}");
    }
    match daemon.read(|store| store.agent(launcher)) {
        Ok(Some(agent)) => format!("the session {}", crate::tree::named(&agent)),
        _ => format!("agent {launcher}"),
    }
}

/// Tells `launcher`, an agent of this machine still running, one line of `session`: a stand-in of
/// another machine is told nothing, as the starter of a session handed across is not.
fn tell_launcher(daemon: &Arc<Daemon>, launcher: Option<&str>, session: &str, body: &str) {
    let Some(launcher) = launcher.filter(|id| !crate::across::is_stand_in(id)) else {
        return;
    };
    let running = daemon
        .read(|store| store.agent(launcher))
        .ok()
        .flatten()
        .is_some_and(|agent| !agent.state.is_final());
    if running {
        deliveries::deliver(
            daemon,
            launcher,
            PILOT_KIND,
            Some(format!("{PILOT_KIND}-{launcher}-{session}-{}", now_ms())),
            body,
            approval::BETWEEN_TURNS,
        );
    }
}

/// Ends the followings of `session` by `pilot`, in one write.
fn unfollow(daemon: &Daemon, pilot: &str, session: &str) {
    let followings = crate::subscriptions::following(daemon, pilot, Some(session));
    let _ = daemon.write_all(|store| {
        let mut events = Vec::new();
        for following in &followings {
            if store.unsubscribe(&following.id)? {
                events.push(store.append_event(
                    "subscription.ended",
                    json!({"agent": following.agent, "subscription": following.id,
                        "why": "given back"}),
                )?);
            }
        }
        Ok(((), events))
    });
}

/// The bot `pilot` (of this machine, or the stand-in here of one of another) attached `session`,
/// which it did not launch, to its task titled `task`: it leads it from now on, as if it had
/// launched it (#2127, `docs/bots.md`, "Its tasks"). What led it before is kept in the line its
/// conversation says, the session is told once, and its previous launcher in one line. Played on
/// the machine the session runs on, by this code whatever machine the bot runs on. False when the
/// bot leads it already.
pub fn take(daemon: &Arc<Daemon>, session: &Agent, pilot: &str, task: &str) -> bool {
    if session.led && session.launched_by.as_deref() == Some(pilot) {
        return false;
    }
    let bot = bot_named(daemon, pilot).unwrap_or_else(|| "that leads this session".to_owned());
    let before = session.launched_by.clone();
    if session.led
        && let Some(before) = &before
    {
        unfollow(daemon, before, &session.id);
    }
    // A bot of another machine that led it leads it no more: its launch here is handed.
    if session.led
        && before
            .as_deref()
            .is_some_and(|id| crate::across::is_stand_in(id) && id != pilot)
    {
        crate::across::released(daemon, session);
    }
    if let Err(error) = daemon.write(|store| {
        store
            .set_launcher(&session.id, Some(pilot), true)
            .map(|()| ((), None))
    }) {
        eprintln!("flottille daemon: agent {}: {error}", session.id);
        return false;
    }
    daemon.mcp.launched(&session.id, true);
    // A bot of another machine follows it there; this machine's wakes it through its launch.
    if !crate::across::is_stand_in(pilot)
        && let Err(error) = crate::subscriptions::lead(daemon, pilot, session)
    {
        eprintln!("flottille daemon: agent {}: {error}", session.id);
    }
    crate::agents::record(
        daemon,
        &session.id,
        TOOK,
        json!({"bot": pilot, "task": task, "before": before, "led": session.led,
            "line": format!("{bot} leads this session now, for its task \"{task}\": its \
                reports and questions go to {bot}.")}),
        false,
    );
    let title = session.title.clone().unwrap_or_else(|| session.id.clone());
    tell_launcher(
        daemon,
        before.as_deref(),
        &session.id,
        &format!(
            "the bot {bot} leads the session \"{title}\" (agent {}) now, attached to its task \
             \"{task}\": you are no longer woken by it, and it comes back to you once {bot} lets \
             it go.",
            session.id
        ),
    );
    if !session.state.is_final() {
        deliveries::deliver(
            daemon,
            &session.id,
            PILOT_KIND,
            Some(format!("{PILOT_KIND}-{}-{}", session.id, now_ms())),
            &format!(
                "You work for the bot {bot} now: it attached this session to its task \"{task}\". \
                 Your result goes to {bot} with report, your questions to {bot} with ask, and \
                 {bot} reads nothing else you write. The user may still look in or write to \
                 you: when they do, answer them."
            ),
            approval::BETWEEN_TURNS,
        );
    }
    true
}

/// The bot `pilot` lets go `session`, which it took when it attached it to a task (`take`): it is
/// given back to what led it before, told the same way. A session the bot launched itself stays
/// led by it. Played on the machine the session runs on. False when it did not take it.
pub fn give_back(daemon: &Arc<Daemon>, session: &Agent, pilot: &str) -> bool {
    if !(session.led && session.launched_by.as_deref() == Some(pilot)) {
        return false;
    }
    let Some(took) = daemon
        .read(|store| store.last_agent_events(&session.id, TOOK, 1))
        .ok()
        .and_then(|events| events.into_iter().next())
        .filter(|event| event.data["bot"] == pilot)
    else {
        return false;
    };
    let bot = bot_named(daemon, pilot).unwrap_or_else(|| "that led this session".to_owned());
    let before = took.data["before"].as_str().map(str::to_owned);
    // A bot of another machine that led it before handed its launch here as it was taken: the
    // session is the user's.
    let led = took.data["led"] == true
        && before
            .as_deref()
            .is_some_and(|id| !crate::across::is_stand_in(id));
    unfollow(daemon, pilot, &session.id);
    crate::across::let_go(daemon, session, pilot);
    let moved = crate::tree::questions_to_user(daemon, session, pilot, None);
    if let Err(error) = daemon.write(|store| {
        store
            .set_launcher(&session.id, before.as_deref(), led)
            .map(|()| ((), None))
    }) {
        eprintln!("flottille daemon: agent {}: {error}", session.id);
        return false;
    }
    daemon.mcp.launched(&session.id, before.is_some());
    if led
        && let Some(before) = before.as_deref()
        && let Ok(Some(back)) = daemon.read(|store| store.agent(&session.id))
        && let Err(error) = crate::subscriptions::lead(daemon, before, &back)
    {
        eprintln!("flottille daemon: agent {}: {error}", session.id);
    }
    let whose = match led {
        true => launcher_named(daemon, before.as_deref()),
        false => "the user".to_owned(),
    };
    crate::agents::record(
        daemon,
        &session.id,
        GAVE_BACK,
        json!({"bot": pilot, "before": before,
            "line": format!("{bot} no longer leads this session: it is {whose}'s again.")}),
        false,
    );
    let title = session.title.clone().unwrap_or_else(|| session.id.clone());
    tell_launcher(
        daemon,
        before.as_deref(),
        &session.id,
        &format!(
            "the bot {bot} let the session \"{title}\" (agent {}) go: it is back with you, as \
             before.",
            session.id
        ),
    );
    if !session.state.is_final() {
        deliveries::deliver(
            daemon,
            &session.id,
            PILOT_KIND,
            Some(format!("{PILOT_KIND}-{}-{}", session.id, now_ms())),
            &format!(
                "You no longer work for the bot {bot}: it let this session go. You work for \
                 {whose} again: your result and your questions go to them.{}",
                crate::tree::moved_said(moved)
            ),
            approval::BETWEEN_TURNS,
        );
    }
    true
}
