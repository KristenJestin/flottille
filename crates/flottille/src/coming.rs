//! What is coming for a bot (`docs/bots.md`, "What is coming"), in two parts, each by date: its
//! wakes, each once, and what comes back, its routines on this machine or on another: each with its
//! next run, then those on an event, then those paused, which have none. Nothing of it is stored
//! twice: the wakes are subscriptions (`subscriptions::wake`), the runs the routines' own next one.

use flottille_core::store::now_ms;
use flottille_core::store::past::Asked;
use flottille_link::{ComingList, ComingRun, MOST_SESSIONS, RestingList, RestingRoutine};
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
    let mut routines: Vec<Value> = crate::routines::owned_by(daemon, bot)
        .into_iter()
        .map(|routine| {
            comes_back(
                [&routine.id, &routine.name, &routine.schedule],
                routine.next_at,
                &routine.event.unwrap_or_default(),
                routine.paused,
                None,
            )
        })
        .collect();
    // What another machine said last: a run whose time came since is none that is coming, and that
    // machine says the next once it is back.
    let now = now_ms();
    let (next, resting) = crate::link::routines_elsewhere(daemon, bot);
    let next = next.iter().filter(|(_, next)| next.at > now);
    routines.extend(next.map(|(machine, next)| {
        let said: [&str; 3] = [&next.routine, &next.name, &next.schedule];
        comes_back(said, Some(next.at), &Value::Null, false, Some(machine))
    }));
    routines.extend(resting.iter().map(|(machine, one)| {
        let said: [&str; 3] = [&one.routine, &one.name, &one.schedule];
        comes_back(said, None, &one.event, one.paused, Some(machine))
    }));
    // The next run first, then those on an event, then those paused.
    routines.sort_by_key(|routine| {
        (
            routine["paused"] == true,
            !routine["event"].is_null(),
            routine["at"].as_u64().unwrap_or(u64::MAX),
        )
    });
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

/// A routine of the bot's: its id, its name and its schedule, and when it runs next.
fn comes_back(
    [routine, name, schedule]: [&str; 3],
    at: Option<u64>,
    event: &Value,
    paused: bool,
    machine: Option<&str>,
) -> Value {
    json!({"routine": routine, "name": name, "schedule": schedule, "at": at, "event": event,
        "paused": paused, "machine": machine})
}

/// The routines here that bots of other machines own, for their machines to say: the next runs,
/// and those with none.
pub(crate) fn for_others(daemon: &Daemon) -> (ComingList, RestingList) {
    let (mut runs, mut resting) = (Vec::new(), Vec::new());
    let routines = daemon.read(|store| store.routines(None));
    for routine in routines.unwrap_or_default() {
        let Some((bot, machine)) = routine.bot.as_deref().and_then(|bot| bot.split_once('@'))
        else {
            continue;
        };
        let (bot, machine) = (bot.to_owned(), machine.to_owned());
        match routine.next_at {
            Some(at) => runs.push(ComingRun {
                bot,
                machine,
                at,
                routine: routine.id,
                name: routine.name,
                schedule: routine.schedule,
            }),
            None => resting.push(RestingRoutine {
                bot,
                machine,
                routine: routine.id,
                name: routine.name,
                schedule: routine.schedule,
                event: routine.event.unwrap_or_default(),
                paused: routine.paused,
            }),
        }
    }
    runs.retain(ComingRun::fits);
    runs.truncate(MOST_SESSIONS);
    resting.retain(RestingRoutine::fits);
    resting.truncate(MOST_SESSIONS);
    (ComingList { runs }, RestingList { routines: resting })
}
