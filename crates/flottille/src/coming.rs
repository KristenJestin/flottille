//! What is coming for a bot (`docs/bots.md`, "What is coming"), in two parts, each by date: its
//! wakes, each once, and what comes back, its routines on this machine or on another, each with its
//! next run. Nothing of it
//! is stored twice: the wakes are subscriptions (`subscriptions::wake`), the runs the routines'
//! own next one. A routine that is paused, or that runs on an event, has no date to say.

use flottille_core::routine::Routine;
use flottille_core::store::now_ms;
use flottille_core::store::past::Asked;
use flottille_link::{ComingList, ComingRun, MOST_SESSIONS};
use jiff::Timestamp;
use jiff::tz::TimeZone;
use serde_json::{Value, json};

use crate::daemon::Daemon;
use crate::subscriptions;

/// What is coming for the bot `bot` of this machine, as `bot.coming` gives it.
pub(crate) fn of(daemon: &Daemon, bot: &str) -> Value {
    let wakes: Vec<Value> = subscriptions::wakes_of(daemon, bot)
        .into_iter()
        .map(|wake| {
            json!({"wake": wake.id, "first": subscriptions::first_of(&wake), "number": subscriptions::number_of(&wake),
                "at": wake.expires_at, "why": wake.target["why"]})
        })
        .collect();
    let here = crate::routines::owned_by(daemon, bot)
        .into_iter()
        .filter_map(|routine| {
            Some(run(
                &routine.id,
                &routine.name,
                &routine.schedule,
                routine.next_at?,
                None,
            ))
        });
    // What another machine said last: a run whose time came since is none that is coming, and that
    // machine says the next once it is back.
    let now = now_ms();
    let there = crate::link::coming_elsewhere(daemon, bot)
        .into_iter()
        .filter(|(_, next)| next.at > now)
        .map(|(machine, next)| {
            run(
                &next.routine,
                &next.name,
                &next.schedule,
                next.at,
                Some(&machine),
            )
        });
    let mut routines: Vec<Value> = here.chain(there).collect();
    routines.sort_by_key(|routine| routine["at"].as_u64());
    // The hours are those of this machine's clocks, which a client elsewhere has not.
    let zone = TimeZone::system();
    let offset = zone.to_offset(Timestamp::now()).seconds();
    json!({"bot": bot, "late": late(daemon, bot), "wakes": wakes, "routines": routines,
        "zone": {"name": zone.iana_name(), "offset": offset}})
}

/// The wakes the bot is at now that came late, its machine being off at their hour: those its last
/// delivery of dates told, while the turn it went into runs.
fn late(daemon: &Daemon, bot: &str) -> Vec<Value> {
    let asked = Asked {
        bot: Some(bot.to_owned()),
        kind: Some("date".into()),
        until: u64::MAX,
        ..Asked::default()
    };
    let told = daemon.read(|store| store.past(&asked, 1)).ok();
    let Some(told) = told.and_then(|told| told.into_iter().next()) else {
        return Vec::new();
    };
    let turn = crate::bot_past::turn_of(daemon, bot, told.turn).unwrap_or_default();
    if turn.is_null() || !turn["ended_at"].is_null() {
        return Vec::new();
    }
    told.came
        .iter()
        .filter(|came| told.at.saturating_sub(came.at) >= subscriptions::LATE_MS)
        .map(|came| json!({"wake": came.source.what, "at": came.at, "why": came.line}))
        .collect()
}

fn run(routine: &str, name: &str, schedule: &str, at: u64, machine: Option<&str>) -> Value {
    json!({"routine": routine, "name": name, "schedule": schedule, "at": at, "machine": machine})
}

/// The next runs of the routines here that bots of other machines own, for their machines to say.
pub(crate) fn for_others(daemon: &Daemon) -> ComingList {
    let next = |routine: Routine| {
        let (bot, machine) = routine.bot.as_deref()?.split_once('@')?;
        Some(ComingRun {
            bot: bot.to_owned(),
            machine: machine.to_owned(),
            at: routine.next_at?,
            routine: routine.id,
            name: routine.name,
            schedule: routine.schedule,
        })
    };
    ComingList {
        runs: daemon
            .read(|store| store.routines(None))
            .unwrap_or_default()
            .into_iter()
            .filter_map(next)
            .filter(ComingRun::fits)
            .take(MOST_SESSIONS)
            .collect(),
    }
}
