//! The sessions a bot launches (`docs/bots.md`, "The sessions it launches"): `led` sessions whose
//! pilot is a bot, on this machine or on another. They are the user's: they never end with the
//! bot, and the bot is woken only when one reports, asks, ends or fails, never at a plain end of a
//! turn. One that ends a turn with neither a report nor a question and then sits idle is reminded
//! once to end with `report` or `ask`; a second such turn wakes the bot, saying what the user
//! wrote to it meanwhile. One that waits for something ([`waits_for`]) is not idle: neither
//! reminded nor said idle (#2231). The session works for the bot, and is told so by its name
//! (#2049).

use std::collections::BTreeMap;
use std::sync::Arc;

use flottille_core::agent::{Agent, AgentState, WAITS_FOR_ITS_LEAD};
use flottille_core::approval;
use flottille_core::secrets;
use flottille_core::store::{AgentChange, Store, now_ms};
use serde_json::json;

use crate::daemon::Daemon;
use crate::deliveries;
use crate::going_on::{self, Asks};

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
         report (its waits_for says what you wait for of {bot} itself, a merge); when you need an \
         answer to go on, ask with ask: the bot {bot} hears of your work only then."
    )
}

/// What the bot is told of a session that went idle twice, with `running`, what it left running
/// that is no wait (its server).
fn went_idle(running: &[String]) -> String {
    let running = match running {
        [] => String::new(),
        running => format!(" ({} still running)", running.join(", ")),
    };
    format!(
        "went idle without reporting{running}: it ended a turn with neither report nor ask, then \
         another after a reminder."
    )
}

/// How often the waits of a session that went quiet are looked at again.
const LOOKED_AT_MS: u64 = 60_000;

/// The quiet sessions whose waits were looked at: when, and whether one waited then.
static LOOKED: crate::locks::Lock<BTreeMap<String, (u64, bool)>> =
    crate::locks::Lock::named("LOOKED", BTreeMap::new());

/// Whether `session`, quiet long enough, waits for nothing: looked at once a minute, and twice
/// once it waited, since the news that ends a wait may be on its way to it.
fn waits_no_more(daemon: &Daemon, session: &Agent, now: u64, asks: &Asks) -> bool {
    let before = LOOKED.lock().unwrap().get(&session.id).copied();
    if before.is_some_and(|(at, _)| now.saturating_sub(at) < LOOKED_AT_MS) {
        return false;
    }
    let waits =
        deliveries::wakes_soon(daemon, &session.id) || waits_for(daemon, session, asks).is_some();
    LOOKED
        .lock()
        .unwrap()
        .insert(session.id.clone(), (now, waits));
    !waits && !before.is_some_and(|(_, waited)| waited)
}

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

/// Whether the turn that just ended asked (`ask`) or reported (`report`), at its end or in the
/// middle of it, or carried on one that reported before it was cut or cancelled to take a message.
pub(crate) fn asked_or_reported(daemon: &Daemon, session: &str) -> bool {
    let seq_of = |name: &str| {
        daemon
            .read(|store| store.last_agent_events(session, name, 1))
            .ok()
            .and_then(|events| events.first().map(|event| event.seq))
            .unwrap_or(0)
    };
    seq_of("agent.asked") > seq_of("agent.prompted")
        || crate::subscriptions::report_of_work(daemon, session).is_some()
}

/// Whether the last report of the session's last turn (`asked_or_reported`) waits for the bot's
/// own act.
fn act_said(daemon: &Daemon, session: &str) -> bool {
    crate::subscriptions::report_of_work(daemon, session)
        .is_some_and(|report| report.data["waits_for"].is_string())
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

/// The bot's own act the last report of `session` waits for (`report`'s `waits_for`), if any.
fn act_awaited(daemon: &Daemon, session: &str) -> Option<String> {
    let (_, report) = daemon
        .read(|store| crate::late_words::last_report(store, session))
        .ok()??;
    Some(report.data["waits_for"].as_str()?.to_owned())
}

/// What `session`, one a bot leads, waits for at the end of a turn, in a few words (`waiting for
/// #12: checks`, `waiting for its agents: Tests`): its row for the bot says it. `None` when it
/// waits for nothing: it is idle.
pub fn waits_for(daemon: &Daemon, session: &Agent, asks: &Asks) -> Option<String> {
    let mut waits = going_on::asked(daemon, session, true, asks);
    waits.extend(
        going_on::left_going(daemon, session, asks)
            .into_iter()
            .map(|wait| wait.what),
    );
    // Said with the report: it holds from the end of that turn, the count written or not yet.
    if (session.quiet_turns == WAITS_FOR_ITS_LEAD || act_said(daemon, &session.id))
        && let Some(act) = act_awaited(daemon, &session.id)
    {
        waits.push(format!("its bot: {act}"));
    }
    (!waits.is_empty()).then(|| format!("waiting for {}", waits.join("; ")))
}

/// A turn of a session ended: for one a bot leads, a report or a question starts the count of
/// idle turns again; a plain turn with nothing to wait for counts, and the one after the reminder
/// wakes the bot. One that waits for something is not idle ([`waits_for`]).
pub fn turn_ended(daemon: &Arc<Daemon>, session: &Agent, stop_reason: &str) {
    // A run of its routine is reminded of its result, and its end said, by its routine.
    if !led_by_bot(daemon, session) || crate::routines::speaks_by_result(daemon, session) {
        return;
    }
    if asked_or_reported(daemon, &session.id) {
        let turns = match act_said(daemon, &session.id) {
            true => WAITS_FOR_ITS_LEAD,
            false => 0,
        };
        if session.quiet_turns != turns {
            quiet(daemon, &session.id, turns);
        }
        return;
    }
    if stop_reason != "end_turn" {
        return;
    }
    if deliveries::wakes_soon(daemon, &session.id) {
        return;
    }
    // What it asked is always answered by a delivery: nothing counts until then.
    let asks = Asks::new();
    if !going_on::asked(daemon, session, true, &asks).is_empty() {
        if matches!(session.quiet_turns, 1 | 2) {
            quiet(daemon, &session.id, 0);
        }
        return;
    }
    // What it follows may end without a word to it (the user cancels it): the count stays where
    // the sweep reminds it once nothing is left to wait for.
    if session.quiet_turns == 2 && !going_on::left_going(daemon, session, &asks).is_empty() {
        quiet(daemon, &session.id, 1);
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
                .map(|last| crate::subscriptions::masked_of(daemon, session)(&last))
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
            let what = went_idle(&going_on::no_wait(daemon, &session.id));
            crate::subscriptions::wake_pilots(daemon, session, &what, &said);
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

/// The sessions bots lead that went quiet and sat idle [`IDLE_MS`] since their last turn, waiting
/// for nothing: each is reminded once. Looked at by the sweep, on the store's clock.
pub fn remind_idle(daemon: &Arc<Daemon>) {
    let now = now_ms();
    let mut sessions = daemon.read(Store::live_agents).unwrap_or_default();
    sessions.retain(|session| session.quiet_turns == 1 && session.state == AgentState::Idle);
    LOOKED
        .lock()
        .unwrap()
        .retain(|id, _| sessions.iter().any(|session| session.id == *id));
    let asks = Asks::new();
    for session in sessions {
        if !led_by_bot(daemon, &session) {
            continue;
        }
        let ended = daemon
            .read(|store| store.last_agent_events(&session.id, "agent.turn_ended", 1))
            .ok()
            .and_then(|events| events.first().map(|event| event.at))
            .unwrap_or(session.updated_at);
        if now.saturating_sub(ended) < IDLE_MS || !waits_no_more(daemon, &session, now, &asks) {
            continue;
        }
        quiet(daemon, &session.id, 2);
        let bot = session
            .launched_by
            .as_deref()
            .and_then(|pilot| bot_named(daemon, pilot))
            .unwrap_or_else(|| "this session's parent".to_owned());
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

/// The bot `pilot` (of this machine, or the stand-in here of one of another) leads `session`, the
/// run of its routine that starts now, as a session it started: by its following here, or by a
/// launch here its machine is told of.
pub fn leads_run(
    daemon: &Arc<Daemon>,
    pilot: &str,
    session: &Agent,
    routine: &flottille_core::routine::Routine,
) -> Result<(), String> {
    match crate::across::is_stand_in(pilot) {
        true => crate::across::lead_run(daemon, pilot, session, routine),
        false => crate::subscriptions::lead(daemon, pilot, session),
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
    // What it asks the user stood on the bot's page, which goes: it stands on its own from now on.
    for request in daemon
        .read(|store| store.pending_requests(approval::USER))
        .unwrap_or_default()
        .iter()
        .filter(|request| crate::tree::root_of(daemon, &request.agent) == session.id)
    {
        let source = format!("request:{}", request.number);
        let _ = daemon.read(|store| store.move_notification(&source, &session.id));
    }
}

/// The kind of what a session is told when a bot leads it from now on, or no more (#2127): its
/// own daemon's alone.
pub const PILOT_KIND: &str = "pilot";
/// The kind of the line its previous launcher is told, on this machine or through its launch
/// from another.
pub const LAUNCHER_KIND: &str = "pilot-changed";
/// The line of a session's conversation that says a bot leads it now, attached to one of its
/// tasks: what led it before is kept in it, to give it back.
pub const TOOK: &str = "bot.took";
/// The line of a session's conversation that says the bot gave it back.
pub const GAVE_BACK: &str = "bot.gave_back";
/// The mark that a bot which took the session let it go while another bot led it: nothing
/// changes for the session, but it is never given back to that bot.
const LET_GO: &str = "bot.let_go";

/// A bot that took a session, and what led the session before it.
struct Taken {
    bot: String,
    before: Option<String>,
    led: bool,
}

/// The bots that took `session` and still hold it, the one that leads it last, each with what
/// it gives the session back to. A bot that lets it go while another leads it leaves the stack,
/// the bot above it taking what it would have given back.
fn taken(daemon: &Daemon, session: &str) -> Vec<Taken> {
    let mut events: Vec<_> = [TOOK, GAVE_BACK, LET_GO]
        .iter()
        .flat_map(|name| {
            daemon
                .read(|store| store.last_agent_events(session, name, 64))
                .unwrap_or_default()
        })
        .collect();
    events.sort_by_key(|event| event.seq);
    let mut stack: Vec<Taken> = Vec::new();
    for event in events {
        let bot = event.data["bot"].as_str().unwrap_or_default().to_owned();
        if event.name == TOOK {
            stack.push(Taken {
                bot,
                before: event.data["before"].as_str().map(str::to_owned),
                led: event.data["led"] == true,
            });
            continue;
        }
        let Some(at) = stack.iter().position(|held| held.bot == bot) else {
            continue;
        };
        let gone = stack.remove(at);
        if let Some(above) = stack.get_mut(at) {
            above.before = gone.before;
            above.led = gone.led;
        }
    }
    stack
}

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

/// Tells `launcher`, the agent that had `session` before, one line: one of this machine while it
/// runs, one of another machine through its launch, as a wake crosses. The user, who had it, is
/// told by the line of the session's conversation.
fn tell_launcher(daemon: &Arc<Daemon>, launcher: Option<&str>, session: &str, body: &str) {
    let Some(launcher) = launcher else {
        return;
    };
    if crate::across::is_stand_in(launcher) {
        crate::across::tell_starter(daemon, session, launcher, LAUNCHER_KIND, body);
        return;
    }
    let running = daemon
        .read(|store| store.agent(launcher))
        .ok()
        .flatten()
        .is_some_and(|agent| !agent.state.is_final());
    if running {
        deliveries::deliver(
            daemon,
            launcher,
            LAUNCHER_KIND,
            Some(format!("{LAUNCHER_KIND}-{launcher}-{session}-{}", now_ms())),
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

/// `pilot` leads `session` from now on, or no more: a pilot of this machine by its following, one
/// of another machine by its launch here, held while another leads it.
fn follows(daemon: &Daemon, pilot: &str, session: &Agent, on: bool) {
    match (crate::across::is_stand_in(pilot), on) {
        (true, true) => crate::across::hold(daemon, &session.id, pilot, Some(true)),
        (true, false) => crate::across::hold(daemon, &session.id, pilot, None),
        (false, true) => {
            if let Err(error) = crate::subscriptions::lead(daemon, pilot, session) {
                eprintln!("flottille daemon: agent {}: {error}", session.id);
            }
        }
        (false, false) => unfollow(daemon, pilot, &session.id),
    }
}

fn set_launcher(daemon: &Daemon, session: &str, launcher: Option<&str>, led: bool) -> bool {
    match daemon.write(|store| {
        store
            .set_launcher(session, launcher, led)
            .map(|()| ((), None))
    }) {
        Ok(()) => {
            daemon.mcp.launched(session, launcher.is_some());
            true
        }
        Err(error) => {
            eprintln!("flottille daemon: agent {session}: {error}");
            false
        }
    }
}

/// The bot `pilot` (of this machine, or the stand-in here of one of another) attached `session`,
/// which it did not launch, to its task titled `task`: it leads it from now on, as if it had
/// launched it (#2127, `docs/bots.md`, "Its tasks"). What led it before stops leading it until it
/// is given back (a pilot of another machine keeps its launch, held), the session is told once,
/// and its previous launcher in one line, wherever it runs. Played on the machine the session runs
/// on, by this code whatever machine the bot runs on. False when the bot leads it already.
pub fn take(daemon: &Arc<Daemon>, session: &Agent, pilot: &str, task: &str) -> bool {
    if session.led && session.launched_by.as_deref() == Some(pilot) {
        return false;
    }
    let bot = bot_named(daemon, pilot).unwrap_or_else(|| "this session's parent".to_owned());
    let before = session.launched_by.clone();
    if session.led
        && let Some(before) = &before
    {
        follows(daemon, before, session, false);
    }
    if !set_launcher(daemon, &session.id, Some(pilot), true) {
        return false;
    }
    // A bot of another machine is woken through its launch here; one of this machine follows it.
    if !crate::across::is_stand_in(pilot) {
        follows(daemon, pilot, session, true);
    }
    crate::agents::record(
        daemon,
        &session.id,
        TOOK,
        json!({"bot": pilot, "task": task, "before": before, "led": session.led,
            "line": format!("This session is the child of {bot} now, for its task \"{task}\": its \
                reports and questions go to {bot}.")}),
        false,
    );
    let title = session.title.clone().unwrap_or_else(|| session.id.clone());
    tell_launcher(
        daemon,
        before.as_deref(),
        &session.id,
        &format!(
            "the session \"{title}\" (agent {}) is the child of the bot {bot} now, for its task \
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
                "You work for the bot {bot} now: it took this session for its task \"{task}\". \
                 Your result goes to {bot} with report, your questions to {bot} with ask, and \
                 {bot} reads nothing else you write. The user may still look in or write to you: \
                 when they do, answer them."
            ),
            approval::BETWEEN_TURNS,
        );
    }
    true
}

/// The bot `pilot` lets go `session`, which it took when it attached it to a task (`take`): it is
/// given back to what led it before, the same way whatever machine that runs on (a pilot of
/// another machine leads it again through its launch here), told the same way; a question still
/// open to the bot goes to whoever leads it again. Let go while another bot that took it after
/// leads it, it is only never given back to it. A session the bot launched itself stays led by
/// it. Played on the machine the session runs on. False when the bot holds no such session.
pub fn give_back(daemon: &Arc<Daemon>, session: &Agent, pilot: &str) -> bool {
    let stack = taken(daemon, &session.id);
    let Some(at) = stack.iter().position(|held| held.bot == pilot) else {
        return false;
    };
    let leads = session.led && session.launched_by.as_deref() == Some(pilot);
    if !leads || at + 1 != stack.len() {
        crate::agents::record(daemon, &session.id, LET_GO, json!({"bot": pilot}), false);
        crate::across::let_go(daemon, session, pilot);
        return true;
    }
    let held = &stack[at];
    let bot = bot_named(daemon, pilot).unwrap_or_else(|| "this session's parent before".to_owned());
    let before = held.before.clone();
    let led = held.led && before.is_some();
    unfollow(daemon, pilot, &session.id);
    crate::across::let_go(daemon, session, pilot);
    if !set_launcher(daemon, &session.id, before.as_deref(), led) {
        return false;
    }
    let back = daemon
        .read(|store| store.agent(&session.id))
        .ok()
        .flatten()
        .unwrap_or_else(|| session.clone());
    if led && let Some(before) = before.as_deref() {
        follows(daemon, before, &back, true);
    }
    let whose = match led {
        true => launcher_named(daemon, before.as_deref()),
        false => "the user".to_owned(),
    };
    // Its questions still open to the bot go to whoever leads it now, the user when nobody does.
    let moved = match crate::tree::pilot_of(daemon, &back) {
        Some(to) => crate::tree::questions_to_pilot(daemon, &back, pilot, &to),
        None => crate::tree::questions_to_user(daemon, &back, pilot, None),
    };
    crate::agents::record(
        daemon,
        &session.id,
        GAVE_BACK,
        json!({"bot": pilot, "before": before,
            "line": format!("This session is no longer the child of {bot}: it is {whose}'s again.")}),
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
        let moved = match moved {
            0 => String::new(),
            1 => format!(" Your question still open went to {whose}."),
            n => format!(" Your {n} questions still open went to {whose}."),
        };
        deliveries::deliver(
            daemon,
            &session.id,
            PILOT_KIND,
            Some(format!("{PILOT_KIND}-{}-{}", session.id, now_ms())),
            &format!(
                "You no longer work for the bot {bot}: it let this session go. You work for \
                 {whose} again: your result and your questions go to them.{moved}"
            ),
            approval::BETWEEN_TURNS,
        );
    }
    true
}
