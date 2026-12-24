//! A bot's compaction (`docs/bots.md`, "Its compaction"), invisible: once at rest past the
//! threshold of `docs/design.md` §5.8, the bot is sent a turn of its own that files its memory,
//! brings its notebook and its tasks up to date, and answers with its checkpoint in fixed
//! sections, which holds none of what those say (#2442); its new session starts from its
//! instructions, its notebook, what Flottille holds of its work, that checkpoint, the user's most
//! recent messages within a budget and its latest messages. Nothing of it is shown: its events are
//! kept, marked `quiet`, for `history` and for the next compaction. A compaction that fails
//! changes nothing: the bot goes on in its session.
//!
//! Its cache is kept from going cold on a whole context: a bot at rest whose context is worth it
//! compacts the margin before its cache expires, and when the daemon stops (`at_stop`).
//!
//! The user comes first (#2436): the memory-first turn waits until they have been quiet
//! ([`QUIET`]), and what they write during it cuts it (`gives_way`), unless the context is past
//! the most it may be (`most`). Clients are told that the bot tidies its memory, and whether a message waits for it
//! (`tidying`, `bot.tidying`).

use std::future::Future;
use std::sync::Arc;
use std::time::Duration;

use flottille_core::agent::Agent;
use flottille_core::approval::{self, Delivery};
use flottille_core::protocol::Event;
use flottille_core::store::{Store, now_ms};
use serde_json::{Value, json};

use super::{
    CHARS_PER_TOKEN, Compacted, Handoff, MARGIN_PERCENT, MARGIN_TOKENS, Phase, Settings,
    compacts_at, escaped, finish, grown_past, over, window,
};

use crate::agents::{self, Order};
use crate::daemon::Daemon;
use crate::deliveries;

/// The kind of the message that asks a bot for its memory-first turn.
pub const KIND: &str = "remember";

/// The sections of a checkpoint, in order: each is always there, `None.` when it has nothing.
pub const SECTIONS: [&str; 6] = [
    "Goal",
    "Done",
    "Decisions",
    "Constraints",
    "Exact names and identifiers",
    "Not verified",
];

/// The sections a checkpoint had before #2442, whose facts are the notebook's and Flottille's
/// (`state`): no longer asked for, and kept, after the others, when the bot wrote one.
const FORMER: [&str; 3] = ["Waiting for the user", "Open tasks", "Next"];

/// What a section with nothing in it says.
const EMPTY: &str = "None.";

/// The share of the bot's context window, in percent, that the user's messages given again word
/// for word may take: a share rather than a size, so that a small window is not filled by them
/// and a large one keeps more.
const MESSAGES_PERCENT: u64 = 10;
/// Their budget when the window is not known, in tokens: the share of a 200k window.
const MESSAGES_TOKENS: u64 = 20_000;

/// A bot is worth compacting before its cache goes cold once its context passed this share of the
/// size that compacts it (one over it): a third, so that a bot past it starts its next session at a
/// small part of what it would read again cold, and a bot that just started or was just compacted
/// (its checkpoint, its instructions, a few messages) is left as it is.
const WORTH_SHARE: u64 = 3;

/// How long the user must have written nothing to the bot, and the bot said nothing to them, before
/// it compacts at rest: they read its answer, and may write again.
const QUIET: Duration = Duration::from_secs(3 * 60);

/// How many times [`QUIET`] the user's cuts make a bot wait, at most: 12 minutes.
const PATIENCE_MOST: u64 = 4;

/// Past this share of its ceiling or this one of its model's window, in percent, whichever comes
/// first, a bot compacts at the end of its turn without waiting, and its memory-first turn is not
/// cut: the ceiling bounds what each call costs on a large window, and on a small one the turn needs
/// room of its own.
const MOST_OF_CEILING_PERCENT: u64 = 150;
const MOST_OF_WINDOW_PERCENT: u64 = 75;
/// The window taken for one not known, in tokens.
const WINDOW: u64 = 200_000;

/// How many of its memory-first turns the user cut are counted, and how many of its last prompts are
/// looked at for what it filed.
const CUTS: usize = 20;
const PROMPTS: usize = 200;
/// How much of what it filed is quoted to it, in characters, by call.
const FILED_CHARS: usize = 300;

/// How many of its tasks that ended, and of its notes not filed yet, the bot is told, the latest.
const LATEST: usize = 20;

/// [`QUIET`], another in the tests.
fn quiet_for() -> u64 {
    std::env::var("FLOTTILLE_BOT_QUIET_MS")
        .ok()
        .and_then(|ms| ms.parse().ok())
        .unwrap_or(QUIET.as_millis() as u64)
}

/// How long a daemon that stops waits for its bots' compactions, run together: past it, it stops
/// anyway and a bot starts cold on its session next time, nothing lost.
const STOP_CAP: Duration = Duration::from_secs(90);

/// [`STOP_CAP`], shortened by the tests.
pub fn stop_cap() -> Duration {
    std::env::var("FLOTTILLE_STOP_COMPACTION_MS")
        .ok()
        .and_then(|ms| ms.parse().ok())
        .map_or(STOP_CAP, Duration::from_millis)
}

/// Whether the bot is asked for its memory-first turn: that message is its only prompt.
pub fn remembering(daemon: &Daemon, agent: &str) -> bool {
    daemon.compactions.phases.lock().unwrap().get(agent) == Some(&Phase::Remembering)
}

/// The compaction's settings as the bot compacts by them: its ceiling is a maximum size of its
/// own, under the one every agent has (`docs/bots.md`, "Its compaction"), whatever its window.
fn of_bot(daemon: &Daemon, agent: &str, settings: &Settings) -> Settings {
    let mut settings = settings.clone();
    if let Some(bot) = crate::bots::of_record(daemon, agent) {
        settings.maximum = Some(settings.maximum.map_or(bot.ceiling, |m| m.min(bot.ceiling)));
    }
    settings
}

/// Whether the bot reads at rest though a turn runs or its session starts: its compaction's.
pub fn at_rest_meanwhile(daemon: &Daemon, agent: &str) -> bool {
    compacts(daemon, agent) || daemon.compactions.quiet.lock().unwrap().contains(agent)
}

/// Whether the bot's compaction is under way.
pub fn compacts(daemon: &Daemon, agent: &str) -> bool {
    matches!(
        daemon.compactions.phases.lock().unwrap().get(agent),
        Some(Phase::Remembering | Phase::Running)
    )
}

/// Whether the bot tidies its memory, as its clients are told: `Some` from the start of its
/// memory-first turn to the end of its new session's first one, true while a message of the user's
/// waits for it.
pub fn tidying(daemon: &Daemon, agent: &str) -> Option<bool> {
    let tidying = daemon.compactions.tidying.lock().unwrap();
    tidying.get(agent).copied()
}

/// Whether a message of the user's waits for the bot to have tidied its memory.
pub fn holds(daemon: &Daemon, agent: &str) -> bool {
    tidying(daemon, agent) == Some(true)
}

/// Tells the clients that the bot tidies its memory, or no longer does, when it changed.
fn say_tidying(daemon: &Daemon, agent: &str, now: Option<bool>) {
    let mut tidying = daemon.compactions.tidying.lock().unwrap();
    let before = match now {
        Some(holds) => tidying.insert(agent.to_owned(), holds),
        None => tidying.remove(agent),
    };
    if before != now {
        let _ = daemon.emit(
            "bot.tidying",
            json!({"bot": agent, "agent": agent, "tidying": now.is_some(),
                "holds": now == Some(true)}),
        );
    }
}

/// The context past which the bot compacts without waiting, on a window of `size`.
fn most(daemon: &Daemon, agent: &str, size: Option<u64>) -> u64 {
    let of_window = size.unwrap_or(WINDOW) * MOST_OF_WINDOW_PERCENT / 100;
    crate::bots::of_record(daemon, agent).map_or(of_window, |bot| {
        of_window.min(bot.ceiling * MOST_OF_CEILING_PERCENT / 100)
    })
}

/// Whether the bot's context is past the most it may be (`most`).
fn too_large(daemon: &Daemon, agent: &str) -> bool {
    super::usage(daemon, agent).is_some_and(|(used, size)| used >= most(daemon, agent, size))
}

/// Whether the bot compacts now, whatever waits for it: compaction automatic, its context past the
/// most it may be, and grown by a tenth of that since its session started, so that a session that
/// starts near it is not compacted at each turn. One that failed is tried again at the next turn's
/// end.
fn must(daemon: &Daemon, agent: &str) -> bool {
    if !Settings::load(&daemon.paths).is_ok_and(|settings| settings.automatic) {
        return false;
    }
    let Some((used, size)) = super::usage(daemon, agent) else {
        return false;
    };
    let most = most(daemon, agent, size);
    let compacted = daemon
        .read(|store| store.last_agent_events(agent, "agent.compacted", 1))
        .unwrap_or_default();
    let started = compacted
        .first()
        .map(|compacted| super::started_at(daemon, agent, compacted));
    used >= most && started.is_none_or(|started| used >= started + most / 10)
}

/// The bot reported its context during its compaction: once past the most it may be, its
/// memory-first turn is no longer cut.
pub(super) fn grew(daemon: &Daemon, agent: &str, used: u64, size: Option<u64>) {
    if remembering(daemon, agent)
        && tidying(daemon, agent) == Some(false)
        && used >= most(daemon, agent, size)
    {
        say_tidying(daemon, agent, Some(true));
    }
}

/// The memory-first turns the user cut since the bot's last compaction.
fn cuts(store: &Store, agent: &str) -> flottille_core::Result<Vec<Event>> {
    let compacted = store.last_agent_events(agent, "agent.compacted", 1)?;
    let since = compacted.first().map_or(0, |event| event.seq);
    let mut cuts = store.last_agent_events(agent, "agent.compaction_cut", CUTS)?;
    cuts.retain(|cut| cut.seq > since);
    Ok(cuts)
}

/// How many times [`QUIET`] a bot due for its compaction waits: twice as long after each
/// memory-first turn the user cut, up to [`PATIENCE_MOST`], so that one cut again and again does not
/// lose one at each rest.
fn patience(daemon: &Daemon, agent: &str) -> u64 {
    let cuts = daemon.read(|store| cuts(store, agent)).unwrap_or_default();
    (1 << cuts.len()).min(PATIENCE_MOST)
}

/// Whether the user is quiet at `now`: they wrote nothing to the bot, and it told and asked them
/// nothing, for `times` [`QUIET`].
fn is_quiet_time(daemon: &Daemon, agent: &str, now: u64, times: u64) -> bool {
    let spoke = daemon.read(|store| {
        let wrote = store
            .last_deliveries_of(agent, approval::USER, 1)?
            .first()
            .map_or(0, |message| message.created_at);
        let last = |name| -> flottille_core::Result<u64> {
            let last = store.last_agent_events(agent, name, 1)?;
            Ok(last.first().map_or(0, |event| event.at))
        };
        Ok(wrote.max(last("agent.told")?).max(last("agent.asked")?))
    });
    spoke.is_ok_and(|spoke| now >= spoke + quiet_for() * times)
}

/// The user wrote to the bot, or answered it (`queued`, what waits for it), while it files its
/// memory: that turn gives way. Its message is taken back or its turn cut, its compaction is over
/// for now, and starts again once the user is quiet. What it filed is kept. Not once a message
/// waits for it (`holds`), nor as the daemon stops. Whether it gave way.
pub fn gives_way(daemon: &Arc<Daemon>, agent: &str, queued: &[Delivery]) -> bool {
    if !queued
        .iter()
        .any(|delivery| delivery.kind == approval::USER)
        || !remembering(daemon, agent)
        || tidying(daemon, agent) != Some(false)
        || daemon.is_stopping()
    {
        return false;
    }
    // The one that takes it out decides: its turn may be ending now (`remembered`).
    let Some(asked) = daemon.compactions.remembering.lock().unwrap().remove(agent) else {
        return false;
    };
    let _ = daemon.write(|store| store.withdraw_of(agent, &asked.delivery, KIND));
    daemon.developer.write(
        "compaction",
        json!({"agent": agent, "source": "bot", "cut": "the user wrote"}),
        &[],
    );
    // Kept: the next one waits longer (`patience`).
    agents::record(
        daemon,
        agent,
        "agent.compaction_cut",
        json!({"delivery": asked.delivery, "used": asked.before, "source": "bot", "quiet": true}),
        false,
    );
    over(daemon, agent);
    say_tidying(daemon, agent, None);
    agents::order(daemon, agent, Order::Cut(asked.delivery));
    true
}

/// Whether `deliveries` hold a memory-first message no longer asked: the user wrote, the daemon
/// was stopped. It is given to no turn.
pub fn given_up<'a>(
    daemon: &Daemon,
    agent: &str,
    deliveries: impl IntoIterator<Item = &'a String>,
) -> bool {
    let own = format!("{KIND}-{agent}-");
    let mut asked = deliveries
        .into_iter()
        .filter(|id| id.starts_with(&own))
        .peekable();
    if asked.peek().is_none() {
        return false;
    }
    let remembering = daemon.compactions.remembering.lock().unwrap();
    let current = remembering.get(agent).map(|asked| &asked.delivery);
    asked.any(|id| Some(id) != current)
}

/// The agent takes the deliveries `kinds` (kind, id) as its next prompt: a bot's turn is quiet
/// when they are all its compaction's (the memory-first message, what its new session is given
/// again), and nobody sees it.
pub fn taking(daemon: &Daemon, agent: &Agent, kinds: &[(String, String)]) {
    let quiet = agent.role == crate::roles::BOT.name
        && kinds
            .iter()
            .all(|(kind, id)| kind == KIND || flottille_core::prompt::is_replay(id));
    // Its new session's first turn is one the user sees: their message is in it.
    if !quiet && !compacts(daemon, &agent.id) {
        say_tidying(daemon, &agent.id, None);
    }
    let mut hushed = daemon.compactions.quiet.lock().unwrap();
    match quiet {
        true => hushed.insert(agent.id.clone()),
        false => hushed.remove(&agent.id),
    };
}

/// Whether the bot's next turn is quiet, as `taking` said.
pub fn is_quiet(daemon: &Daemon, agent: &str) -> bool {
    daemon.compactions.quiet.lock().unwrap().contains(agent)
}

/// The bot's next turn is not quiet: what it takes besides a prompt it took already is all its
/// compaction's (`taking`), but that prompt is not.
pub fn not_quiet(daemon: &Daemon, agent: &str) {
    daemon.compactions.quiet.lock().unwrap().remove(agent);
}

/// The bot's turn ended: the end of its memory-first turn, or, at rest past the threshold, the
/// start of one: at once when its context is past the most it may be, whatever waits for it, else when nothing
/// does and the user is quiet (`at_rest` looks again later). A bot is never compacted by hand:
/// `agent.compact` drives sessions, not bots.
pub(super) fn turn_ended(daemon: &Arc<Daemon>, agent: &str) {
    let phase = daemon
        .compactions
        .phases
        .lock()
        .unwrap()
        .get(agent)
        .copied();
    match phase {
        Some(Phase::Remembering) => return remembered(daemon, agent),
        Some(_) => return,
        None => {}
    }
    // Its new session's first turn, the last of its compaction.
    say_tidying(daemon, agent, None);
    // A turn that failed (a login refused, a limit) says that another would now.
    let failed = daemon
        .read(|store| store.last_agent_events(agent, "agent.turn_ended", 1))
        .is_ok_and(|last| last.iter().any(|end| end.data["stop_reason"] == "failed"));
    let starts = !failed
        && (must(daemon, agent)
            || (due(daemon, agent)
                && nothing_waits(daemon, agent)
                && is_quiet_time(daemon, agent, now_ms(), patience(daemon, agent))));
    if starts {
        start(daemon, agent);
    }
}

/// Whether nothing is queued for the bot.
fn nothing_waits(daemon: &Daemon, agent: &str) -> bool {
    daemon
        .read(|store| store.deliveries(agent, "queued"))
        .is_ok_and(|queued| queued.is_empty())
}

/// The one rule of whether a bot's context is worth compacting before its cache goes cold (its
/// expiry, the daemon stopping): compaction automatic, its context past a share of the size that
/// compacts it, and grown by the margin of §5.8 past where its session started and its last
/// compaction failed.
fn worth_it(daemon: &Daemon, agent: &str, settings: &Settings) -> bool {
    let settings = &of_bot(daemon, agent, settings);
    if !settings.automatic {
        return false;
    }
    let Some((used, size)) = super::usage(daemon, agent) else {
        return false;
    };
    let Some(compacts_at) = compacts_at(size, settings) else {
        return false;
    };
    let margin = size.map_or(MARGIN_TOKENS, |size| size * MARGIN_PERCENT / 100);
    used * WORTH_SHARE >= compacts_at
        && super::floor(daemon, agent).is_none_or(|floor| used >= floor + margin)
}

/// Whether the bot is at rest with nothing waiting for it, its compaction not under way.
fn resting(daemon: &Daemon, agent: &Agent) -> bool {
    agent.state == flottille_core::agent::AgentState::Idle
        && !daemon
            .compactions
            .phases
            .lock()
            .unwrap()
            .contains_key(&agent.id)
        && nothing_waits(daemon, &agent.id)
}

/// The bot at rest (`super::at_rest`): once the user is quiet it compacts when it is due, or the
/// margin before its cache expires, as a session would, when its context is worth it: one
/// [`QUIET`] then, whatever was cut, which fits in any cache's life.
pub(super) fn at_rest(daemon: &Arc<Daemon>, agent: &Agent, now: u64, settings: &Settings) {
    let signed_out = agent
        .state_reason
        .as_deref()
        .is_some_and(crate::turn_failures::is_login);
    if signed_out {
        return;
    }
    // Read at each sweep: whether it is worth it first, its deliveries only then.
    let goes_cold = super::cache_expires(daemon, agent)
        .is_some_and(|expires| super::inside_margin(settings, expires, now))
        && worth_it(daemon, &agent.id, settings);
    if !goes_cold && !due(daemon, &agent.id) {
        return;
    }
    let times = match goes_cold {
        true => 1,
        false => patience(daemon, &agent.id),
    };
    if resting(daemon, agent) && is_quiet_time(daemon, &agent.id, now, times) {
        start(daemon, &agent.id);
    }
}

/// Starts the bot's memory-first turn, unless its compaction is under way. Whether it started.
fn start(daemon: &Arc<Daemon>, agent: &str) -> bool {
    // A daemon that stops starts none but those it lets compact.
    if daemon.is_stopping() && !compacting_at_stop(daemon, agent) {
        return false;
    }
    let mut phases = daemon.compactions.phases.lock().unwrap();
    if phases.contains_key(agent) {
        return false;
    }
    phases.insert(agent.to_owned(), Phase::Remembering);
    // `remember` reads where the bot's sessions stand, whether each compacts: under the phases'
    // lock it would wait for itself (#2102).
    drop(phases);
    // At the daemon's stop, what is written waits for its next start.
    let holds = daemon.is_stopping() || too_large(daemon, agent);
    say_tidying(daemon, agent, Some(holds));
    remember(daemon, agent);
    true
}

/// The bots' agents: `Store::live_agents` leaves them out.
pub fn agents(daemon: &Daemon) -> Vec<Agent> {
    daemon
        .read(|store| store.bots())
        .unwrap_or_default()
        .into_iter()
        .filter_map(|bot| daemon.read(|store| store.agent(&bot.id)).ok().flatten())
        .collect()
}

/// The bots that compact as the daemon stops, picked once (`daemon.stop` says whether there are
/// any, and its stop then runs them): each at rest and worth it, nothing waiting for it, and each
/// whose compaction is under way already, which is let end.
pub fn picked_at_stop(daemon: &Daemon) -> Vec<String> {
    let mut picked = daemon.compactions.at_stop.lock().unwrap();
    if let Some(bots) = &*picked {
        return bots.clone();
    }
    let settings = Settings::load(&daemon.paths).ok();
    let bots: Vec<String> = agents(daemon)
        .into_iter()
        .filter(|agent| {
            under_way(daemon, &agent.id)
                || settings.as_ref().is_some_and(|settings| {
                    resting(daemon, agent) && worth_it(daemon, &agent.id, settings)
                })
        })
        .map(|agent| agent.id)
        // The sessions writing the handoff their bot asked as it stopped them go through the
        // same phase, under the same cap (#2077).
        .chain(crate::bot_handoff::handing(daemon))
        .collect();
    *picked = Some(bots.clone());
    bots
}

/// Whether the bot's compaction is under way: its memory-first turn, or its new session starting.
fn under_way(daemon: &Daemon, agent: &str) -> bool {
    matches!(
        daemon.compactions.phases.lock().unwrap().get(agent),
        Some(Phase::Remembering | Phase::Running)
    )
}

/// Whether the daemon, stopping, lets the bot compact: it alone is served meanwhile.
pub fn compacting_at_stop(daemon: &Daemon, agent: &str) -> bool {
    daemon
        .compactions
        .at_stop
        .lock()
        .unwrap()
        .as_ref()
        .is_some_and(|bots| bots.iter().any(|bot| bot == agent))
}

/// The daemon stops, everything else stopped: the bots `picked` compact, all together, each up to
/// its new session's first turn, for [`stop_cap`] in all at most, or until `abort` (a second
/// signal). One still at it then is cut: its memory-first message withdrawn, its turn cancelled,
/// its compaction failed (quietly, as any), and it starts in the session it had next time.
pub async fn at_stop(daemon: &Arc<Daemon>, picked: &[String], abort: impl Future<Output = ()>) {
    let last = |agent: &str, name: &str| {
        daemon
            .read(|store| store.last_agent_events(agent, name, 1))
            .ok()
            .and_then(|events| events.into_iter().next())
            .map_or(0, |event| event.seq)
    };
    let mut started: Vec<(String, u64)> = Vec::new();
    // A session writing its handoff is done once it ended, with its handoff or without.
    let (handing, picked): (Vec<String>, Vec<String>) = picked
        .iter()
        .cloned()
        .partition(|agent| !crate::bots::is_bot(daemon, agent));
    let ended = |agent: &str| {
        daemon
            .read(|store| store.agent(agent))
            .ok()
            .flatten()
            .is_none_or(|found| found.state.is_final())
    };
    for agent in &picked {
        let since = last(agent, "agent.turn_ended");
        let found = daemon.read(|store| store.agent(agent)).ok().flatten();
        let goes = under_way(daemon, agent)
            || found.is_some_and(|found| resting(daemon, &found) && start(daemon, agent));
        match goes {
            true => started.push((agent.clone(), since)),
            // Busy since it was picked: stopped as any other.
            false => let_go(daemon, agent),
        }
    }
    if started.is_empty() && handing.is_empty() {
        return;
    }
    // Done once it failed, or once its new session's first turn ended.
    let done = |(agent, since): &(String, u64)| {
        let compacted = last(agent, "agent.compacted");
        last(agent, "agent.compaction_failed") > *since
            || (compacted > *since && last(agent, "agent.turn_ended") > compacted)
    };
    let all_done = async {
        while !started.iter().all(done) || !handing.iter().all(|agent| ended(agent)) {
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    };
    tokio::select! {
        finished = tokio::time::timeout(stop_cap(), all_done) => if finished.is_ok() {
            return;
        },
        _ = abort => {}
    }
    for (agent, _) in started.iter().filter(|started| !done(started)) {
        cut(daemon, agent);
    }
    for agent in handing.iter().filter(|agent| !ended(agent)) {
        let_go(daemon, agent);
        crate::bot_handoff::cut_at_stop(daemon, agent);
    }
}

/// The bot is no longer let compact as the daemon stops: it is not served, and starts no
/// compaction.
fn let_go(daemon: &Daemon, agent: &str) {
    if let Some(bots) = &mut *daemon.compactions.at_stop.lock().unwrap() {
        bots.retain(|bot| bot != agent);
    }
}

/// Cuts the bot's compaction as the daemon stops past the cap.
fn cut(daemon: &Arc<Daemon>, agent: &str) {
    let_go(daemon, agent);
    let asked = daemon
        .compactions
        .remembering
        .lock()
        .unwrap()
        .get(agent)
        .map(|asked| asked.delivery.clone());
    // Not taken yet: it would be its first prompt next time.
    if let Some(delivery) = asked {
        let _ = deliveries::withdraw(daemon, agent, &delivery, false);
    }
    daemon.developer.write(
        "compaction",
        json!({"agent": agent, "source": "bot", "cut": "the daemon stopped past the cap"}),
        &[],
    );
    fail(daemon, agent, "the daemon stopped before it ended");
    // A turn of it that runs ends cancelled, quiet, before its process goes.
    over(daemon, agent);
    let (answer, _) = tokio::sync::oneshot::channel();
    agents::order(daemon, agent, Order::Cancel(answer));
}

/// Whether Flottille compacts the bot now: compaction automatic, its context past the threshold or
/// the maximum size and grown past where it started or last failed. A question of its waiting for
/// the user does not hold it back: its new session waits on it. No compaction model is needed: the
/// bot writes its own checkpoint.
fn due(daemon: &Daemon, agent: &str) -> bool {
    let Ok(settings) = Settings::load(&daemon.paths) else {
        return false;
    };
    let settings = of_bot(daemon, agent, &settings);
    if !settings.automatic {
        return false;
    }
    let Some((used, size)) = super::usage(daemon, agent) else {
        return false;
    };
    if !grown_past(daemon, agent, &settings, settings.threshold, used, size) {
        return false;
    }
    daemon
        .read(|store| store.agent(agent))
        .is_ok_and(|found| found.is_some_and(|found| !found.state.is_final()))
}

/// Sends the bot its memory-first message, its next prompt alone. Called with its phase
/// `Remembering`.
fn remember(daemon: &Arc<Daemon>, agent: &str) {
    let before = super::usage(daemon, agent).map_or(0, |(used, _)| used);
    let text = asked(daemon, agent);
    let id = format!("{KIND}-{agent}-{}", now_ms());
    daemon.compactions.remembering.lock().unwrap().insert(
        agent.to_owned(),
        Handoff {
            delivery: id.clone(),
            before,
            interrupted: false,
        },
    );
    // Spawned: the delivery rings the bot, whose orders are not taken under the phases' lock.
    let daemon = daemon.clone();
    let agent = agent.to_owned();
    tokio::spawn(async move {
        daemon.developer.write(
            "compaction",
            json!({"agent": agent, "before": before, "source": "bot"}),
            &[],
        );
        // It gave way to the user already.
        if given_up(&daemon, &agent, [&id]) {
            return;
        }
        if deliveries::deliver(
            &daemon,
            &agent,
            KIND,
            Some(id.clone()),
            &text,
            flottille_core::approval::BETWEEN_TURNS,
        )
        .is_none()
        {
            fail(
                &daemon,
                &agent,
                "the message asking for it could not be stored",
            );
            return;
        }
        // A bot that never ends its memory-first turn has it cut, which fails it.
        tokio::time::sleep(super::timeout()).await;
        let still = daemon
            .compactions
            .remembering
            .lock()
            .unwrap()
            .get(&agent)
            .is_some_and(|asked| asked.delivery == id);
        if still {
            let (answer, running) = tokio::sync::oneshot::channel();
            agents::order(&daemon, &agent, Order::Cancel(answer));
            if running.await != Ok(true) {
                fail(
                    &daemon,
                    &agent,
                    "the bot did not take the message asking for it",
                );
            }
        }
    });
}

/// The memory-first message: what to file, what to update, and the checkpoint to write, with the
/// previous one to update and what Flottille holds of the bot's work.
fn asked(daemon: &Daemon, agent: &str) -> String {
    let sections: Vec<String> = SECTIONS
        .iter()
        .map(|section| format!("## {section}"))
        .collect();
    let previous = match last_checkpoint(daemon, agent) {
        Some(previous) => format!(
            "Your checkpoint of the last compaction, to update rather than start over:\n\n\
             <previous_checkpoint>\n{}\n</previous_checkpoint>{}",
            escaped(&previous),
            moved(&previous)
        ),
        None => "This is your first compaction: there is no previous checkpoint.".to_owned(),
    };
    let begun = match filed(daemon, agent) {
        Some(filed) => format!(
            "You began this already, and it was cut before its end. What you filed then is \
             kept: do not file it again, file only what is missing and what is new since.\n\n\
             <filed>\n{}\n</filed>\n\n",
            escaped(&filed)
        ),
        None => String::new(),
    };
    format!(
        "Before Flottille compacts your conversation, this turn is for your memory, and the user \
         sees nothing of it. Your next session starts from your instructions, your notebook, what \
         Flottille holds of your work (as below, as it is then), the checkpoint you write now, the \
         most recent messages the user wrote to you and your latest messages; the exact earlier \
         text, the user's earlier messages included, stays searchable with history. It reads them \
         all: write each fact once, in the first place below that fits it, and nothing \
         Flottille holds.\n\n{begun}\
         1. File with memory note what should last beyond this work (a decision of the user's, a \
         convention, a fact you checked), when you have the memory tool.\n\
         2. Bring your tasks up to date (bot_task): each one's state as it really is, its \
         sessions, its pull requests and its tickets.\n\
         3. Correct your notebook where it changed (notebook edit; write replaces it whole, for \
         an empty one): what you are in the middle of, why, what else you wait for, from the user \
         too, your next steps. They are nowhere else.\n\
         4. Then answer with your checkpoint, your whole last message, with no tool call, in \
         these sections in this order, each one there, `{EMPTY}` under one that has nothing: only \
         what neither the memory, your tasks nor your notebook hold. Done: what is no task's. \
         Decisions and constraints: those you noted in no memory. Names and identifiers: ids, \
         branches, files, as they are written.\n\n{}\n\n{previous}\n\n\
         What Flottille holds of your work now:\n\n<flottille_state>\n{}\n</flottille_state>",
        sections.join("\n"),
        escaped(&state(daemon, agent)),
    )
}

/// What the bot is told of the sections of its previous checkpoint that one no longer has, when it
/// wrote some: what they hold goes where it belongs now.
fn moved(previous: &str) -> String {
    let written: Vec<&str> = FORMER
        .into_iter()
        .filter(|section| {
            previous
                .split_once(&format!("## {section}\n"))
                .is_some_and(|(_, text)| !text.starts_with(EMPTY))
        })
        .collect();
    match written.is_empty() {
        true => String::new(),
        false => format!(
            "\n\nIt has sections a checkpoint no longer has: {}. Move what still holds of them to \
             your tasks or your notebook, when it is not there yet.",
            written.join(", ")
        ),
    }
}

/// What the bot filed in the memory-first turns it had since its last compaction, a line by call:
/// each was cut (by the user, a stop of the daemon, the time it has) or wrote no checkpoint, and
/// what it filed stays. `None` when there was none.
fn filed(daemon: &Daemon, agent: &str) -> Option<String> {
    let calls = daemon.read(|store| {
        let compacted = store.last_agent_events(agent, "agent.compacted", 1)?;
        let since = compacted.first().map_or(0, |event| event.seq);
        let own = format!("{KIND}-{agent}-");
        let mut turns = store.last_agent_events(agent, "agent.prompted", PROMPTS)?;
        turns.retain(|prompted| {
            prompted.seq > since
                && prompted.data["deliveries"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(Value::as_str)
                    .any(|id| id.starts_with(&own))
        });
        if turns.is_empty() {
            return Ok(None);
        }
        let mut calls = Vec::new();
        for prompted in turns {
            let mut after = prompted.seq;
            'turn: loop {
                let page = store.agent_events(agent, after, 1_000)?;
                let Some(last) = page.last() else {
                    break;
                };
                after = last.seq;
                for event in page {
                    match event.name.as_str() {
                        "agent.tool_served" if files(&event.data) => calls.push(event),
                        "agent.turn_ended" | "agent.prompted" => break 'turn,
                        _ => {}
                    }
                }
            }
        }
        calls.sort_by_key(|call| call.seq);
        Ok(Some(calls))
    });
    let calls = calls.ok().flatten()?;
    if calls.is_empty() {
        return Some("Nothing yet.".to_owned());
    }
    let lines: Vec<String> = calls
        .iter()
        .map(|call| {
            format!(
                "- {} {}",
                call.data["tool"].as_str().unwrap_or_default(),
                crate::mcp::cut(&call.data["arguments"].to_string(), FILED_CHARS)
            )
        })
        .collect();
    Some(lines.join("\n"))
}

/// Whether a call the bot was answered (`agent.tool_served`) filed something: in its memory, its
/// notebook or its tasks.
fn files(served: &Value) -> bool {
    let reads = ["recall", "show", "list", "read", "search"];
    served["outcome"] == "ok"
        && ["memory", "notebook", "bot_task"]
            .iter()
            .any(|tool| served["tool"] == *tool)
        && !reads
            .iter()
            .any(|action| served["arguments"]["action"] == *action)
}

/// The checkpoint the bot wrote at its last compaction, if it was ever compacted.
fn last_checkpoint(daemon: &Daemon, agent: &str) -> Option<String> {
    daemon
        .read(|store| store.last_agent_events(agent, "agent.compacted", 1))
        .ok()
        .and_then(|events| events.into_iter().next())
        .and_then(|event| event.data["summary"].as_str().map(str::to_owned))
}

/// What Flottille holds of the bot's work: its open tasks, each with its sessions and their
/// states, its last ones that ended, what of it waits for the user, its notes the memory writer has
/// not filed yet (its digest does not hold them), and its agents that run, on this machine and
/// others, with what each waits for. What its checkpoint is not asked for: its memory-first turn and
/// its new session are both given it.
fn state(daemon: &Daemon, agent: &str) -> String {
    let Ok(listed) = crate::bot_tasks::listed(daemon, agent) else {
        return "Its tasks could not be read.".to_owned();
    };
    let tasks: Vec<String> = listed["open"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|task| {
            let text = |key: &str| task[key].as_str().unwrap_or_default().to_owned();
            let mut line = format!(
                "- Task {} \"{}\": {}",
                task["id"],
                text("title"),
                text("state")
            );
            for (key, what) in [("pulls", "pull request"), ("tickets", "ticket")] {
                for value in task[key].as_array().into_iter().flatten() {
                    line.push_str(&format!(", {what} {}", value.as_str().unwrap_or_default()));
                }
            }
            if task["handoff"]["state"] == "written" {
                line.push_str(&format!(
                    "\n  - a handoff from \"{}\", given to the next session launched for it",
                    task["handoff"]["title"].as_str().unwrap_or_default()
                ));
            }
            for watch in task["watches"].as_array().into_iter().flatten() {
                line.push_str(&format!(
                    "\n  - watch on {}",
                    watch["named"].as_str().unwrap_or_default()
                ));
            }
            for session in task["sessions"].as_array().into_iter().flatten() {
                let text = |key: &str| session[key].as_str().unwrap_or_default().to_owned();
                line.push_str(&format!(
                    "\n  - session {} \"{}\": {}",
                    text("id"),
                    text("title"),
                    text("state")
                ));
                if let Some(machine) = session["machine"].as_str() {
                    line.push_str(&format!(", on {machine}"));
                }
            }
            line
        })
        .collect();
    let mut state = match tasks.is_empty() {
        true => "Open tasks: none.".to_owned(),
        false => format!("Open tasks:\n{}", tasks.join("\n")),
    };
    let ended = listed["history"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_default();
    let said: Vec<String> = ended
        .iter()
        .take(LATEST)
        .map(|task| {
            let text = |key: &str| task[key].as_str().unwrap_or_default();
            let mut line = format!(
                "- Task {} \"{}\": {}",
                task["id"],
                text("title"),
                text("state")
            );
            for (key, what) in [("proof", "proof"), ("reason", "because")] {
                if let Some(value) = task[key].as_str() {
                    line.push_str(&format!(", {what} {value}"));
                }
            }
            line
        })
        .collect();
    if !said.is_empty() {
        state.push_str(&format!(
            "\n\nYour tasks that ended, the latest first:\n{}",
            said.join("\n")
        ));
    }
    if ended.len() > LATEST {
        state.push_str(&format!(
            "\n({} earlier are in your history)",
            ended.len() - LATEST
        ));
    }
    let questions: Vec<String> = crate::tree::waiting_for_the_user(daemon, agent)
        .unwrap_or_default()
        .iter()
        .map(|asked| {
            format!(
                "- question #{}: {}",
                asked["seq"],
                asked["question"].as_str().unwrap_or_default()
            )
        })
        .collect();
    let requests = daemon
        .read(|store| store.pending_requests_of(agent))
        .unwrap_or_default();
    let waits: Vec<String> = questions
        .into_iter()
        .chain(requests.iter().map(|request| {
            let call = crate::mcp::cut(&request.shown.to_string(), FILED_CHARS);
            format!("- request #{}: {} {call}", request.number, request.tool)
        }))
        .collect();
    if !waits.is_empty() {
        state.push_str(&format!(
            "\n\nWhat you asked that still waits for its answer:\n{}",
            waits.join("\n")
        ));
    }
    let notes: Vec<String> = daemon
        .read(|store| store.memory_notes(None))
        .unwrap_or_default()
        .iter()
        .filter(|note| note.agent == agent)
        .map(|note| match note.why.is_empty() {
            true => format!("- {}", note.text),
            false => format!("- {} ({})", note.text, note.why),
        })
        .collect();
    if !notes.is_empty() {
        state.push_str(&format!(
            "\n\nYour latest notes the memory writer has not filed yet:\n{}",
            notes[notes.len().saturating_sub(LATEST)..].join("\n")
        ));
    }
    let launches = daemon
        .read(flottille_core::store::Store::children_elsewhere)
        .unwrap_or_default();
    let agents: Vec<String> = crate::tree::running_children(daemon, agent)
        .iter()
        .map(|child| crate::tree::line(daemon, child))
        .chain(crate::across::children_there(daemon, agent, &launches))
        .map(|line| format!("- {line}"))
        .collect();
    if !agents.is_empty() {
        state.push_str(&format!(
            "\n\nYour agents that run (agent_send answers one that waits for you):\n{}",
            agents.join("\n")
        ));
    }
    // What the bot wrote is given back to it: no secret of the daemon's environment in it.
    flottille_core::secrets::mask(&state, &std::env::vars_os().collect())
}

/// The bot's memory-first turn ended: its answer is its checkpoint when the turn was that one and
/// ended well, and its new session starts; else the compaction failed.
fn remembered(daemon: &Arc<Daemon>, agent: &str) {
    let Some(delivery) = daemon
        .compactions
        .remembering
        .lock()
        .unwrap()
        .get(agent)
        .map(|asked| asked.delivery.clone())
    else {
        return;
    };
    let Ok(events) = daemon.read(|store| store.last_agent_events(agent, "agent.prompted", 1))
    else {
        return;
    };
    let Some(prompted) = events.into_iter().next() else {
        return;
    };
    let asked = prompted.data["deliveries"]
        .as_array()
        .is_some_and(|ids| ids.iter().any(|id| id == delivery.as_str()));
    if !asked {
        return;
    }
    let mut said = String::new();
    let mut stop = String::new();
    let mut after = prompted.seq;
    while let Ok(page) = daemon.read(|store| store.agent_events(agent, after, 1_000)) {
        let Some(last) = page.last() else {
            break;
        };
        after = last.seq;
        for event in &page {
            match event.name.as_str() {
                // Its last message is its checkpoint: what it said before a tool call is not.
                "agent.tool_call" => said.clear(),
                "agent.message" => said.push_str(event.data["text"].as_str().unwrap_or_default()),
                "agent.turn_ended" => {
                    stop = event.data["stop_reason"]
                        .as_str()
                        .unwrap_or_default()
                        .to_owned()
                }
                _ => {}
            }
        }
    }
    if stop != "end_turn" {
        return fail(
            daemon,
            agent,
            &format!("the turn that asked for its checkpoint ended `{stop}`"),
        );
    }
    let Some(checkpoint) = checkpoint(&said) else {
        return fail(daemon, agent, "the bot wrote no checkpoint");
    };
    let Some(asked) = daemon.compactions.remembering.lock().unwrap().remove(agent) else {
        return;
    };
    daemon
        .compactions
        .phases
        .lock()
        .unwrap()
        .insert(agent.to_owned(), Phase::Running);
    // Its new session starts: what the user writes waits for it.
    say_tidying(daemon, agent, Some(true));
    // Model output, kept and given back: no secret of the daemon's environment in it.
    let checkpoint = flottille_core::secrets::mask(&checkpoint, &std::env::vars_os().collect());
    daemon.developer.write(
        "compaction",
        json!({"agent": agent, "before": asked.before, "source": "bot",
            "summary_chars": checkpoint.chars().count()}),
        &[],
    );
    // Its digest is built again, as of now: a bot lives for months (`docs/memory.md`, "A bot's
    // memory"). Built from git, then the new session starts.
    let compacted = Compacted {
        summary: Some(checkpoint),
        before: asked.before,
        by_agent: true,
        interrupted: false,
        digest: None,
    };
    let Ok(handle) = tokio::runtime::Handle::try_current() else {
        return agents::order(daemon, agent, Order::Compact(Box::new(compacted)));
    };
    let (daemon, agent) = (daemon.clone(), agent.to_owned());
    handle.spawn(async move {
        let digest = match crate::bots::of_record(&daemon, &agent) {
            Some(bot) => crate::memory::digest::of_bot(&daemon, &bot).await,
            None => None,
        };
        let compacted = Compacted {
            digest,
            ..compacted
        };
        agents::order(&daemon, &agent, Order::Compact(Box::new(compacted)));
    });
}

/// The checkpoint the bot wrote, in its fixed sections: each in its order, `None.` when the bot
/// left it out or empty; then those of [`FORMER`] it wrote something under, so that nothing of
/// them is lost. What is under no section of these is left out. None when it wrote none.
pub fn checkpoint(written: &str) -> Option<String> {
    let known: Vec<&str> = SECTIONS.into_iter().chain(FORMER).collect();
    let mut found: Vec<Option<String>> = vec![None; known.len()];
    let mut current: Option<usize> = None;
    for line in written.lines() {
        if let Some(title) = line.trim_start().strip_prefix("## ") {
            let title = title.trim().trim_end_matches(':');
            current = known
                .iter()
                .position(|section| section.eq_ignore_ascii_case(title));
            if let Some(at) = current {
                found[at].get_or_insert_with(String::new);
            }
            continue;
        }
        if let Some(at) = current
            && let Some(text) = &mut found[at]
        {
            text.push_str(line);
            text.push('\n');
        }
    }
    if found.iter().all(Option::is_none) {
        return None;
    }
    let sections: Vec<String> = known
        .iter()
        .zip(found)
        .enumerate()
        .filter_map(|(at, (section, text))| {
            let text = text.unwrap_or_default();
            let text = match text.trim() {
                "" => EMPTY,
                text => text,
            };
            (at < SECTIONS.len() || text != EMPTY).then(|| format!("## {section}\n{text}"))
        })
        .collect();
    Some(sections.join("\n\n"))
}

/// The memory-first turn failed: said in the developer log and by a quiet event, and nothing
/// changes; the bot goes on in its session. Its context must grow before the next try (`floor`).
fn fail(daemon: &Arc<Daemon>, agent: &str, reason: &str) {
    let Some(asked) = daemon.compactions.remembering.lock().unwrap().remove(agent) else {
        return;
    };
    daemon.developer.write(
        "compaction",
        json!({"agent": agent, "source": "bot", "failed": reason}),
        &[],
    );
    over(daemon, agent);
    say_tidying(daemon, agent, None);
    agents::record(
        daemon,
        agent,
        "agent.compaction_failed",
        json!({"reason": reason, "used": asked.before, "source": "bot", "quiet": true}),
        false,
    );
    finish(daemon, agent);
}

/// The bot's process died: a memory-first turn it was in failed.
pub fn died(daemon: &Arc<Daemon>, agent: &str, reason: &str) {
    if daemon
        .compactions
        .remembering
        .lock()
        .unwrap()
        .contains_key(agent)
    {
        fail(
            daemon,
            agent,
            &format!("{reason} while it wrote its checkpoint"),
        );
    }
}

/// What the bot's new session is sent after its compaction: its checkpoint, what Flottille holds of
/// its work, the most recent messages the user wrote to it, word for word, within their budget, and
/// its latest messages as they were.
pub(super) fn body(daemon: &Daemon, agent: &str, checkpoint: &str, kept: u64) -> String {
    opened(
        daemon,
        agent,
        "Your conversation was compacted by Flottille: this new session starts from your \
         instructions, your notebook, the checkpoint you wrote at the end of your last session, \
         what Flottille holds of your work, the most recent messages the user wrote to you and \
         your latest messages.",
        Some(checkpoint),
        kept,
    )
}

/// What the bot's new session is sent when its own could not go on (`reason`: it could not be
/// loaded, it was stuck): as after its compaction, from the checkpoint of its last one, and
/// nobody sees it either (`docs/bots.md`, "Its compaction"). No compactor is asked for it.
pub fn fresh_body(daemon: &Daemon, agent: &str, reason: &str, kept: u64) -> String {
    let checkpoint = last_checkpoint(daemon, agent);
    let from = match checkpoint {
        Some(_) => "the checkpoint you wrote at your last compaction",
        None => "your checkpoint (you have none: you were never compacted)",
    };
    opened(
        daemon,
        agent,
        &format!(
            "Flottille started you again in a new session: {reason}. It starts from your \
             instructions, your notebook, {from}, what Flottille holds of your work, the most \
             recent messages the user wrote to you and your latest messages."
        ),
        checkpoint.as_deref(),
        kept,
    )
}

/// `opening`, then the checkpoint when there is one, what Flottille holds of the bot's work, the
/// most recent messages the user wrote to the bot within their budget, and its latest messages.
fn opened(
    daemon: &Daemon,
    agent: &str,
    opening: &str,
    checkpoint: Option<&str>,
    kept: u64,
) -> String {
    let mut body = format!(
        "{opening} The user sees nothing of this message. The exact earlier text is in your \
         history: search it with history."
    );
    match checkpoint {
        Some(checkpoint) => body.push_str(&format!(
            "\n\nYour checkpoint; where it disagrees with your notebook, with what Flottille holds \
             or with what you find now, they win:\n\n\
             <checkpoint>\n{}\n</checkpoint>",
            escaped(checkpoint)
        )),
        None => body.push_str(
            "\n\nYou have no checkpoint yet: check the real state of your work before you act.",
        ),
    }
    body.push_str(&format!(
        "\n\nWhat Flottille holds of your work now:\n\n<flottille_state>\n{}\n</flottille_state>",
        escaped(&state(daemon, agent))
    ));
    let shown: Vec<String> = user_messages(daemon, agent)
        .iter()
        .map(|(at, text)| {
            format!(
                "[{}]\n{}\n\n",
                crate::session_read::shown_date(*at),
                escaped(text)
            )
        })
        .collect();
    let (left, kept_messages) = within(&shown, budget(daemon, agent) * CHARS_PER_TOKEN as u64);
    match left {
        0 => body
            .push_str("\n\nEvery message the user wrote to you, word for word, oldest first:\n\n"),
        left => body.push_str(&format!(
            "\n\nThe user's most recent messages to you, word for word, oldest first. The {left} \
             earlier messages the user wrote to you are not here: search them with history.\n\n"
        )),
    }
    body.push_str("<user_messages>\n");
    match kept_messages.is_empty() {
        true if left == 0 => body.push_str("None yet.\n"),
        true => {}
        false => body.push_str(&kept_messages.concat()),
    }
    body.push_str("</user_messages>");
    let latest = super::latest(daemon, agent, kept);
    if !latest.is_empty() {
        body.push_str("\n\nYour latest messages, word for word, oldest first:\n\n");
        body.push_str(&latest.join("\n\n"));
    }
    body.push_str(
        "\n\nNothing is asked of you now: answer this message in one line, and go on with the \
         next one.",
    );
    body
}

/// The tokens the user's messages may take in the bot's new session: a share of its window, never
/// more than a quarter of the size that compacts it, so that they alone never bring it near.
fn budget(daemon: &Daemon, agent: &str) -> u64 {
    let window = window(daemon, agent);
    let share = window.map_or(MESSAGES_TOKENS, |size| size * MESSAGES_PERCENT / 100);
    let compacts_at = Settings::load(&daemon.paths)
        .ok()
        .and_then(|settings| compacts_at(window, &of_bot(daemon, agent, &settings)));
    compacts_at.map_or(share, |at| share.min(at / 4))
}

/// The most recent of `texts` (oldest first) whose characters fit in `room`, oldest first, and
/// how many older ones are left out.
fn within(texts: &[String], room: u64) -> (usize, &[String]) {
    let mut used = 0;
    let mut from = texts.len();
    for text in texts.iter().rev() {
        used += text.len() as u64;
        if used > room {
            break;
        }
        from -= 1;
    }
    (from, &texts[from..])
}

/// Every message the user wrote to the bot since it started, as they wrote it (the passages it
/// quotes where they were), with when it was taken, oldest first.
fn user_messages(daemon: &Daemon, agent: &str) -> Vec<(u64, String)> {
    let mut messages = Vec::new();
    let mut after = 0;
    while let Ok(page) = daemon.read(|store| store.agent_events(agent, after, 1_000)) {
        let Some(last) = page.last() else {
            break;
        };
        after = last.seq;
        for event in page.iter().filter(|event| event.name == "agent.prompted") {
            let ids = event.data["deliveries"].as_array().into_iter().flatten();
            for id in ids.filter_map(Value::as_str) {
                if flottille_core::prompt::is_replay(id) {
                    continue;
                }
                if let Ok(Some(delivery)) = daemon.read(|store| store.delivery(id))
                    && delivery.kind == "user"
                {
                    // As the user wrote it, each quote's passage where its chip was (#2122).
                    let written = match delivery.typed {
                        Some(typed) if !delivery.quotes.is_empty() => {
                            flottille_core::quote::prompt(&delivery.quotes, &typed)
                        }
                        typed => typed.unwrap_or(delivery.body),
                    };
                    messages.push((event.at, written));
                }
            }
        }
    }
    messages
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_checkpoint_has_every_section_in_its_order_and_says_the_empty_ones() {
        let written = "Some words first.\n## Next\nMerge #12.\n\n## goal:\nShip it.\n## Other\nx\n## Done\n\n";
        let kept = checkpoint(written).unwrap();
        // One of before (#2442) that holds something is kept, after them.
        let expected = SECTIONS
            .iter()
            .map(|section| match *section {
                "Goal" => "## Goal\nShip it.".to_owned(),
                section => format!("## {section}\nNone."),
            })
            .chain(["## Next\nMerge #12.".to_owned()])
            .collect::<Vec<_>>()
            .join("\n\n");
        assert_eq!(kept, expected);
    }

    #[test]
    fn the_most_recent_messages_are_kept_within_the_budget_and_the_older_counted() {
        let texts: Vec<String> = ["aaaa", "bb", "cc", "d"].map(str::to_owned).to_vec();
        assert_eq!(within(&texts, 5), (1, &texts[1..]));
        assert_eq!(within(&texts, 4), (2, &texts[2..]));
        assert_eq!(within(&texts, 100), (0, &texts[..]));
        // A newest message larger than the budget leaves every one to history.
        assert_eq!(within(&texts, 0), (4, &texts[4..]));
    }

    #[test]
    fn the_quiet_time_fits_in_every_cache_s_life_before_the_least_margin() {
        let claude = crate::providers::get("claude").unwrap();
        // An hour on a subscription, five minutes on an API key: this machine's is one of them.
        let lives = [5 * 60, 60 * 60];
        assert!(lives.contains(&(claude.cache_lifetime)().unwrap()));
        for life in lives.map(Duration::from_secs) {
            let last = life - Duration::from_secs(60 * super::super::MARGINS.start());
            assert!(QUIET + crate::sweep::EVERY <= last, "{life:?}");
        }
    }

    #[test]
    fn a_text_with_none_of_the_sections_is_no_checkpoint() {
        assert_eq!(checkpoint("I have nothing to add."), None);
        assert_eq!(checkpoint(""), None);
    }
}
