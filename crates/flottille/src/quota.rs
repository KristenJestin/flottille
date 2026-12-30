//! A spent quota (`docs/design.md` §5.9): when a turn ends on its provider reporting a limit
//! (`agent.provider_limit`, whose message reads "You've hit your weekly limit · resets Dec 27, 1pm
//! (Europe/Paris)"; the agent's own words are never read), the **account** has reached its limit,
//! kept once (`quota_limits`) with the instant it resets, read from those words or from the windows
//! the account last said. A refusal that is no limit of the account's (a rate limit that passes)
//! holds the one session, a few minutes.
//!
//! Every agent on that account waits on it: the one whose turn was stopped at once, another as soon
//! as something would wake it (`holds`). The user's own message is tried at once: the limit may
//! have been lifted. It is over at its reset plus a margin, when a session of the account runs
//! (`ran`), or when its windows are read again with room (`limits_read`). **No hold is without an
//! end**: with no known reset, one session tries by itself, later and later, and lifts it for all
//! once it runs. Then what waits goes, a few at a time and the bots first (`check`), each in one
//! turn, unless the user chose not to resume it (`resume_at_reset` of `sessions.toml`, or their
//! choice for the session).
//!
//! What came before or after a limit is told by the numbers of the events, never by the clock,
//! which may be set back. Every time is read from the store's (`test.advance` moves it).

use std::collections::HashSet;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

use flottille_core::agent::{Agent, AgentState};
use flottille_core::approval::{self, Delivery};
use flottille_core::store::{QuotaLimit, QuotaWait, Store, now_ms};
use flottille_protocol::Event;
use jiff::civil::{Date, Time};
use jiff::tz::TimeZone;
use jiff::{Timestamp, Zoned};
use serde_json::{Value, json};

use crate::daemon::Daemon;
use crate::deliveries;
use crate::projects::Failure;

/// How long after the reset the session is resumed: the provider's own clock may be late.
pub const MARGIN_MS: u64 = 60_000;
/// The kind of the delivery that resumes a session.
pub const KIND: &str = "quota-reset";
/// What the session is told at the reset.
pub const RESUME: &str = "Your quota has reset: continue where you stopped.";
/// What it is told when it only tries: nobody knows whether the provider answers.
const TRY: &str =
    "Your provider refused your last turn and may answer now: continue where you stopped.";

/// How many agents go at once when a limit is over, and how long before the next ones: a limit that
/// still holds stops the first, and the others wait on.
const AT_ONCE: usize = 3;
const NEXT_MS: u64 = 30_000;
const MINUTE_MS: u64 = 60_000;
const HOUR_MS: u64 = 60 * MINUTE_MS;
/// How long a limit that is over is known again: said within it, before a session ran, it never was.
const KNOWN_MS: u64 = HOUR_MS;
/// How often the limits of an account something waits on are read again, where its provider gives
/// them outside a turn, and how long a reading may take.
const READ_MS: u64 = 15 * 60_000;
const READ_LIMIT: Duration = Duration::from_secs(30);

/// What Flottille tells an agent that does nothing: no news of its work.
const NUDGES: [&str; 3] = ["reminder", "children-status", crate::unanswered::KIND];

/// The models a limit can be of alone, by the word their ids and the provider's sentence share.
const FAMILIES: [&str; 4] = ["opus", "sonnet", "haiku", "fable"];

/// What one provider's message of a reported limit says: `Some(reset)`, `reset` the instant when
/// it can be read from it, `said` being when it was said.
type Recogniser = fn(text: &str, said: u64) -> Option<Option<u64>>;

/// How far in the past a reset is still that one and not the next occurrence: an hour of the day,
/// and a date. A provider refuses a while after the reset it says.
const HOUR_PASSED_MS: i64 = 60 * 60_000;
const DAY_PASSED_MS: i64 = 7 * 24 * 60 * 60_000;
/// No limit resets later than this (a month and some days): what says so was not read right.
const FARTHEST_MS: i64 = 35 * 24 * 60 * 60_000;

/// The recognisers, by provider: another provider's wording is one more entry.
const RECOGNISERS: &[(&str, Recogniser)] =
    &[("claude", claude), ("codex", codex), ("opencode", opencode)];

/// Claude's bridge reports a limit whatever Claude Code's sentence is (its own for a spent usage,
/// or none known when a rate limit was rejected): the reset is after `resets`, when it is there:
/// `You've hit your weekly limit · resets 1pm (Europe/Paris)`.
fn claude(text: &str, said: u64) -> Option<Option<u64>> {
    let reset = text
        .split_once("resets ")
        .and_then(|(_, when)| reset_at(when, said));
    Some(reset)
}

/// Codex's bridge reports a limit by its kind. Its reset is in the windows its account says.
fn codex(_text: &str, _said: u64) -> Option<Option<u64>> {
    Some(None)
}

/// OpenCode says a limit by itself, and its reset as an instant beside the words (`reset_at`).
fn opencode(_text: &str, _said: u64) -> Option<Option<u64>> {
    Some(None)
}

/// Whether the words `provider` says its limit in are read here: its sessions wait for its reset.
pub fn reads(provider: &str) -> bool {
    RECOGNISERS.iter().any(|(name, _)| *name == provider)
}

/// The messages `texts` of the limits `provider` reported (the last first) say its quota is
/// spent: the reset, when it can be read. None when it reported none.
pub fn recognise(provider: &str, texts: &[String], said: u64) -> Option<Option<u64>> {
    let (_, recogniser) = RECOGNISERS.iter().find(|(name, _)| *name == provider)?;
    texts.iter().rev().find_map(|text| recogniser(text, said))
}

/// The next instant after `now` that `when` names, in the zone it names in brackets (the
/// machine's when it names none): `1pm (Europe/Paris)`, `1:30pm`, `13:00 (UTC)`, `Nov 10, 1pm
/// (Europe/Paris)`, `Nov 10 at 1pm`, `10 Nov, 1pm`. One that passed a short while ago
/// (`HOUR_PASSED_MS`, `DAY_PASSED_MS`) is that one, in the past, not the next. `None` for anything
/// else, a zone it does not know and an instant too far ahead included.
pub fn reset_at(when: &str, now: u64) -> Option<u64> {
    let when = when.trim().trim_end_matches(['.', '!']);
    let (when, zone) = match when.split_once('(') {
        Some((when, rest)) => {
            let (name, after) = rest.split_once(')')?;
            if !after.trim().trim_end_matches(['.', '!']).is_empty() {
                return None;
            }
            (when, TimeZone::get(name.trim()).ok()?)
        }
        None => (when, TimeZone::system()),
    };
    let words: Vec<String> = when
        .split([' ', ','])
        .filter(|word| !word.is_empty() && *word != "at")
        .map(str::to_lowercase)
        .collect();
    let (day, time) = match words.as_slice() {
        [time] => (None, clock(time)?),
        [time, half] if half == "am" || half == "pm" => (None, clock(&format!("{time}{half}"))?),
        [a, b, rest @ ..] => {
            let (month, day) = match (month(a), month(b)) {
                (Some(month), None) => (month, b.parse::<i8>().ok()?),
                (None, Some(month)) => (month, a.parse::<i8>().ok()?),
                _ => return None,
            };
            let time = match rest {
                [time] => clock(time)?,
                [time, half] if half == "am" || half == "pm" => clock(&format!("{time}{half}"))?,
                _ => return None,
            };
            (Some((month, day)), time)
        }
        _ => return None,
    };
    let now = Timestamp::from_millisecond(i64::try_from(now).ok()?)
        .ok()?
        .to_zoned(zone.clone());
    let at = |date: Date| -> Option<Zoned> { date.to_datetime(time).to_zoned(zone.clone()).ok() };
    let ahead = |at: &Zoned| at.timestamp().as_millisecond() - now.timestamp().as_millisecond();
    let next = match day {
        None => {
            let today = at(now.date())?;
            if ahead(&today) > -HOUR_PASSED_MS {
                today
            } else {
                at(now.date().tomorrow().ok()?)?
            }
        }
        // Said in January, a day of December is last year's.
        Some((month, day)) => [now.year() - 1, now.year(), now.year() + 1]
            .into_iter()
            .filter_map(|year| at(Date::new(year, month, day).ok()?))
            .find(|at| ahead(at) > -DAY_PASSED_MS)?,
    };
    if ahead(&next) > FARTHEST_MS {
        return None;
    }
    u64::try_from(next.timestamp().as_millisecond()).ok()
}

/// A time of day: `1pm`, `1:30pm`, `12am`, `13:00`.
fn clock(word: &str) -> Option<Time> {
    let (digits, half) = match word {
        word if word.ends_with("am") => (&word[..word.len() - 2], Some(false)),
        word if word.ends_with("pm") => (&word[..word.len() - 2], Some(true)),
        word => (word, None),
    };
    let (hour, minute) = match digits.split_once(':') {
        Some((hour, minute)) if minute.len() == 2 => {
            (hour.parse::<i8>().ok()?, minute.parse::<i8>().ok()?)
        }
        Some(_) => return None,
        None => (digits.parse::<i8>().ok()?, 0),
    };
    let hour = match half {
        Some(pm) if (1..=12).contains(&hour) => hour % 12 + if pm { 12 } else { 0 },
        Some(_) => return None,
        // A bare number is no time: `resets 5` says nothing sure.
        None if !digits.contains(':') => return None,
        None => hour,
    };
    Time::new(hour, minute, 0, 0).ok()
}

/// A month by its name or its first three letters.
fn month(word: &str) -> Option<i8> {
    const MONTHS: [&str; 12] = [
        "january",
        "february",
        "march",
        "april",
        "may",
        "june",
        "july",
        "august",
        "september",
        "october",
        "november",
        "december",
    ];
    let word = word.trim_end_matches('.');
    if word.len() < 3 {
        return None;
    }
    MONTHS
        .iter()
        .position(|name| name.starts_with(word))
        .map(|at| at as i8 + 1)
}

/// Whether the agent goes on once the limit is over: the user's choice for it, or for the session
/// of its tree, else the app's setting, which is about going on after a stop: one that only holds
/// what came is woken by it.
fn resumes(daemon: &Daemon, agent: &Agent, wait: &QuotaWait) -> bool {
    let of_tree = || {
        let root = agent
            .is_child()
            .then(|| crate::tree::root_of(daemon, &agent.id))?;
        let of_root = daemon.read(|store| store.quota_wait(&root)).ok().flatten();
        of_root?.resume
    };
    wait.resume.or_else(of_tree).unwrap_or_else(|| {
        !wait.stopped
            || crate::inactive::read(&daemon.paths)
                .map(|settings| settings.resume)
                // A file that cannot be read may hold the user's no.
                .unwrap_or(false)
    })
}

/// The account `agent` runs on, as its limits are kept by.
fn account_of(agent: &Agent) -> String {
    crate::accounts::of(agent)
}

/// Whether `limit` stops the next turn of `agent`: its account's, and of the model that turn runs
/// on (the one just chosen, else the one it took) when it is of one.
fn stops(limit: &QuotaLimit, agent: &Agent) -> bool {
    let next = agent.pending.model.as_ref().or_else(|| took(agent));
    of_account(limit, agent) && of_model(limit, next)
}

fn of_account(limit: &QuotaLimit, agent: &Agent) -> bool {
    limit.provider == agent.provider && limit.account == account_of(agent)
}

/// The model the turn of `agent` that runs, or just ended, is on: one chosen meanwhile is the next
/// one's.
fn took(agent: &Agent) -> Option<&String> {
    agent.taken.model.as_ref().or(agent.chosen.model.as_ref())
}

pub fn of_model(limit: &QuotaLimit, model: Option<&String>) -> bool {
    limit.model.is_empty()
        || model.is_some_and(|model| match whole_id(&limit.model) {
            true => model.to_lowercase() == limit.model,
            false => model.to_lowercase().contains(&limit.model),
        })
}

/// Whether the model of a limit is an id with its model provider (OpenCode's `openai/gpt-5`), which
/// is not that of `openai/gpt-5-mini`, rather than a family's word.
fn whole_id(model: &str) -> bool {
    model.contains('/')
}

/// The limit of `limits` that stops `agent` the longest: one with no known reset first.
fn limit_of<'a>(limits: &'a [QuotaLimit], agent: &Agent) -> Option<&'a QuotaLimit> {
    limits
        .iter()
        .filter(|limit| stops(limit, agent))
        .max_by_key(|limit| limit.reset_at.unwrap_or(u64::MAX))
}

/// The limits reached now.
pub fn limits(daemon: &Daemon) -> Vec<QuotaLimit> {
    let mut limits = daemon.read(Store::quota_limits).unwrap_or_default();
    limits.retain(|limit| limit.over_at.is_none());
    limits
}

/// The model the limit `text` tells is of, for the turn of `agent` it stopped: empty for the whole
/// account's. The agent's own word for its model (`default`) when it names none. OpenCode's is always
/// of the model: one account of OpenCode's signs in to many model providers, each with its limits.
fn model_of(text: &str, agent: &Agent) -> String {
    if agent.provider == crate::opencode::PROVIDER.name {
        return took(agent).map_or_else(String::new, |model| model.to_lowercase());
    }
    let named = text.split(['·', '.']).next().unwrap_or_default();
    let named = named.to_lowercase();
    let Some(family) = FAMILIES.iter().find(|family| named.contains(*family)) else {
        return String::new();
    };
    match took(agent).map(|model| model.to_lowercase()) {
        Some(model) if !FAMILIES.iter().any(|family| model.contains(family)) => model,
        _ => (*family).to_owned(),
    }
}

/// How many percent of a window is used.
fn used(window: &Value) -> Option<u64> {
    window["used_percent"].as_u64()
}

/// Whether one of the windows of an account is full now.
fn full(windows: &Value, now: u64) -> bool {
    windows.as_array().into_iter().flatten().any(|window| {
        used(window).is_some_and(|used| used >= 100)
            && window["resets_at"].as_u64().is_none_or(|at| at > now)
    })
}

/// The windows its account last said, for `agent`.
fn windows_of(daemon: &Daemon, agent: &Agent) -> Value {
    let account = account_of(agent);
    let known = daemon.provider_limits.lock().unwrap();
    known
        .iter()
        .find(|((provider, on), _)| *provider == agent.provider && *on == account)
        .map_or_else(|| json!([]), |(_, (windows, _))| windows.clone())
}

/// Whether the instant `at` a try waits for has come: a clock set back never holds it for long.
fn due(at: u64, now: u64) -> bool {
    now >= at || at - now > 2 * HOUR_MS
}

/// How long a refusal of one session alone holds it, after `tries`.
fn alone_ms(tries: u32) -> u64 {
    ((3 * MINUTE_MS) << tries.min(5)).min(HOUR_MS)
}

/// How long until one session tries a limit whose reset is not known, or has `passed`, after `tries`.
fn try_ms(passed: bool, tries: u32) -> u64 {
    match (passed, tries) {
        (true, tries) => ((5 * MINUTE_MS) << tries.min(5)).min(HOUR_MS),
        (false, 0) => 15 * MINUTE_MS,
        (false, _) => HOUR_MS,
    }
}

/// The reset of the windows of an account that are full, the last of them: they all have to.
fn full_until(windows: &Value, now: u64) -> Option<u64> {
    windows
        .as_array()?
        .iter()
        .filter(|window| {
            window["used_percent"]
                .as_u64()
                .is_some_and(|used| used >= 100)
        })
        .filter_map(|window| window["resets_at"].as_u64())
        .filter(|at| *at > now)
        .max()
}

/// Whether `id` waits for its usage limit to be over: a turn of its own was stopped by it, or
/// something would wake it. The one reading of it, for whoever says it of an agent.
pub fn waits(daemon: &Daemon, id: &str) -> bool {
    daemon
        .read(|store| store.quota_wait(id))
        .is_ok_and(|wait| wait.is_some_and(|wait| wait.waits()))
}

/// Whether a turn of `agent` would hit a limit reached, or it waits after one, its turn to go on or
/// the user's word: Flottille starts none for it, nor nudges it.
pub fn limited(daemon: &Daemon, agent: &Agent) -> bool {
    daemon
        .read(|store| store.quota_wait(&agent.id))
        .is_ok_and(|wait| wait.is_some_and(|wait| !wait.going))
        || limit_of(&limits(daemon), agent).is_some()
            // About to run on another account, it is not at the limit of this one.
            && crate::agents::to_come(daemon, &agent.id).is_none()
}

/// What the parent of `child`, stopped by its usage limit, is told of it: once, not at each try.
pub fn told(daemon: &Daemon, child: &Agent) -> Option<String> {
    let wait = daemon
        .read(|store| store.quota_wait(&child.id))
        .ok()
        .flatten()
        .filter(|wait| wait.tries == 0)?;
    let when = wait
        .reset_at
        .and_then(flottille_core::provider::reset_dated);
    let what = match when {
        _ if wait.again_at.is_some() => {
            "was refused by its provider: it waits, and tries again by itself in a few minutes"
                .to_owned()
        }
        Some(when) => format!(
            "reached its account's usage limit, which resets {when}: it waits, and goes on by \
             itself then unless the user chose otherwise"
        ),
        None => "reached its account's usage limit, whose reset is not known: it waits until it \
                 is over"
            .to_owned(),
    };
    Some(format!("{what}. Nothing you send it is read before."))
}

/// Whether what is `queued` for `agent` waits for its usage limit to be over: it then waits on it
/// as a session its limit stopped. Never the user's own message, tried at once with all that waits:
/// the limit may have been lifted. Nor what a compaction under way asked it.
pub fn holds(daemon: &Daemon, agent: &Agent, queued: &[Delivery]) -> bool {
    if queued.iter().any(|delivery| by_the_user(agent, delivery))
        || crate::compaction::handing(daemon, &agent.id)
        || crate::compaction::bot::remembering(daemon, &agent.id)
    {
        return false;
    }
    let wakes = |delivery: &&Delivery| !deliveries::rings_nobody(&delivery.kind, &delivery.id);
    let mut wait = daemon
        .read(|store| store.quota_wait(&agent.id))
        .ok()
        .flatten();
    if wait.as_ref().is_some_and(|wait| wait.going) {
        return false;
    }
    // Not resumed, it stays at rest until something new comes: a nudge of Flottille's is none.
    if let Some(resting) = wait.as_ref().filter(|wait| wait.held.is_some())
        && queued
            .iter()
            .filter(wakes)
            .any(|delivery| !held_back(resting, delivery))
    {
        end(daemon, &agent.id, "something new came");
        wait = None;
    }
    let limits = limits(daemon);
    let limit = limit_of(&limits, agent);
    if wait.is_none() && limit.is_none() {
        return false;
    }
    // One that never started is at rest, not starting: `check` lets only those go.
    if agent.state == AgentState::Starting {
        crate::agents::change(daemon, &agent.id, AgentState::Idle, None, None);
    }
    if let Some(limit) = limit
        && wait.is_none()
        && queued.iter().any(|delivery| wakes(&delivery))
    {
        change(daemon, &agent.id, "", |wait| {
            wait.or_else(|| Some(new_wait(&agent.id, limit.reset_at, false)))
        });
    }
    true
}

/// Whether `delivery` leaves at rest the agent of `wait`, which the user chose not to resume: it
/// waited already when the limit was over, or is a nudge of Flottille's.
pub fn held_back(wait: &QuotaWait, delivery: &Delivery) -> bool {
    wait.held
        .as_ref()
        .is_some_and(|held| held.contains(&delivery.id) || NUDGES.contains(&delivery.kind.as_str()))
}

fn new_wait(agent: &str, reset_at: Option<u64>, stopped: bool) -> QuotaWait {
    QuotaWait {
        agent: agent.to_owned(),
        reset_at,
        resume: None,
        limited_at: now_ms(),
        stopped,
        going: false,
        tries: 0,
        again_at: None,
        held: None,
    }
}

/// Changes the wait of `id` in one write (`why`, once it no longer waits).
fn change(
    daemon: &Daemon,
    id: &str,
    why: &str,
    change: impl FnOnce(Option<QuotaWait>) -> Option<QuotaWait>,
) -> Option<QuotaWait> {
    daemon
        .write(|store| store.change_quota_wait(id, why, change))
        .ok()
        .flatten()
}

/// Changes `limit` in one write, as it is there (`why`, once it is over).
fn change_limit(
    daemon: &Daemon,
    limit: &QuotaLimit,
    why: &str,
    change: impl FnOnce(Option<QuotaLimit>) -> Option<QuotaLimit>,
) {
    let said = said_of(daemon, limit);
    let key = (&*limit.provider, &*limit.account, &*limit.model);
    let _ = daemon.write(|store| store.change_quota_limit(key, said, why, change));
}

/// Whether the user wrote `delivery`: not a message given again, nor the first one of a session an
/// agent or a routine started, which is of the same kind.
fn by_the_user(agent: &Agent, delivery: &Delivery) -> bool {
    let first = delivery.id.starts_with(&format!("brief-{}-", agent.id));
    delivery.kind == approval::USER
        && !flottille_core::prompt::is_replay(&delivery.id)
        && !(first && (agent.launched_by.is_some() || agent.routine.is_some()))
}

/// When the limit that would stop a session of `provider` on `account` and `model` resets, if one
/// is reached and its reset is known.
pub fn reset_of(
    daemon: &Daemon,
    provider: &str,
    account: &str,
    model: Option<&String>,
) -> Option<u64> {
    limits(daemon)
        .iter()
        .filter(|limit| {
            limit.provider == provider && limit.account == account && of_model(limit, model)
        })
        .filter_map(|limit| limit.reset_at)
        .max()
}

/// Whether a limit reached stops an agent of `provider` on `account` and `model`, its reset known or
/// not: the whole account's alone with no model.
pub fn spent(daemon: &Daemon, provider: &str, account: &str, model: Option<&String>) -> bool {
    full_accounts(daemon).contains(&(provider.to_owned(), account.to_owned()))
        || limits(daemon).iter().any(|limit| {
            limit.provider == provider && limit.account == account && of_model(limit, model)
        })
}

/// When what stops an agent of `provider` on `account` and `model` ([`spent`]) is over, once known.
pub fn spent_until(
    daemon: &Daemon,
    provider: &str,
    account: &str,
    model: Option<&String>,
) -> Option<u64> {
    let full = {
        let read = daemon.provider_limits.lock().unwrap();
        read.iter()
            .find(|((of, on), _)| *of == provider && *on == account)
            .and_then(|(_, (windows, _))| full_until(windows, now_ms()))
    };
    full.max(reset_of(daemon, provider, account, model))
}

/// The accounts, each with its provider, one of whose windows is full now.
pub fn full_accounts(daemon: &Daemon) -> HashSet<(String, String)> {
    let now = now_ms();
    let read = daemon.provider_limits.lock().unwrap();
    read.iter()
        .filter(|(_, (windows, _))| full(windows, now))
        .map(|((provider, account), _)| (provider.to_string(), account.clone()))
        .collect()
}

/// What `agent.list` and the tree say of a session's wait: `null` when it does not wait.
pub fn shown(daemon: &Daemon, agent: &Agent) -> Value {
    if agent.is_child() {
        return Value::Null;
    }
    match daemon.read(|store| store.quota_wait(&agent.id)) {
        Ok(wait) => shown_of(daemon, agent, wait.as_ref()),
        _ => Value::Null,
    }
}

/// [`shown`], of the wait read already (a list reads them all at once).
pub fn shown_of(daemon: &Daemon, agent: &Agent, wait: Option<&QuotaWait>) -> Value {
    match wait {
        Some(wait) if !agent.is_child() && wait.waits() => {
            // Nothing is resumed at an instant not read.
            let resume = wait.reset_at.is_some() && resumes(daemon, agent, wait);
            // Refused alone, it waits on no limit of its account's.
            let limits = match wait.again_at {
                Some(_) => Vec::new(),
                None => limits(daemon),
            };
            let limit = limit_of(&limits, agent);
            let words = limit.map(|limit| words_of(daemon, limit));
            let words = words.unwrap_or_default();
            // With no reset to wait for, only the provider says what to do.
            let sentence = (wait.reset_at.is_none())
                .then(|| flottille_protocol::usage_limits::sentence(&words))
                .flatten();
            json!({"reset_at": wait.reset_at, "resume": resume, "limited_at": wait.limited_at,
                "limit": limit.and_then(|limit| name_of(limit, &words)), "sentence": sentence,
                "account": shown_account(agent),
                "tried_at": (wait.tries > 0).then_some(wait.limited_at),
                "again_at": wait.again_at, "waiting": waiting(daemon, agent),
                "continuing": crate::agents::to_come(daemon, &agent.id).map(|next| {
                    let provider = next.provider.as_deref().unwrap_or(&agent.provider);
                    account_said(provider, &next.account)
                }),
                // A bot's is chosen in its settings.
                "other_accounts": crate::accounts::several(&daemon.paths, &agent.provider)
                    && crate::bots::is_bot(daemon, &agent.id)})
        }
        _ => Value::Null,
    }
}

/// The words its provider last said `limit` in.
fn words_of(daemon: &Daemon, limit: &QuotaLimit) -> String {
    let said = daemon
        .read(|store| store.events_after(limit.seq.saturating_sub(1), 1))
        .unwrap_or_default();
    let said = said
        .first()
        .and_then(|event| event.data["message"].as_str());
    said.unwrap_or_default().to_owned()
}

/// The limit by the name the user reads it by: the model's (`Opus`), else what its provider's words,
/// `said`, say of it, else the length of the window of its account that was full (`Weekly`,
/// `5-hour`).
fn name_of(limit: &QuotaLimit, said: &str) -> Option<String> {
    if let Some(family) = FAMILIES.iter().find(|family| limit.model == **family) {
        return Some(capitalised(family));
    }
    let said = said.to_lowercase();
    if said.contains("weekly limit") {
        return Some("Weekly".to_owned());
    }
    if said.contains("session limit") || said.contains("5-hour limit") {
        return Some("5-hour".to_owned());
    }
    let windows = limit.windows.as_array()?.iter();
    let full = windows
        .filter(|window| used(window) >= Some(100))
        .max_by_key(|window| window["resets_at"].as_u64())?;
    flottille_protocol::words::limit_name(full["minutes"].as_u64())
}

fn capitalised(word: &str) -> String {
    format!("{}{}", word[..1].to_uppercase(), &word[1..])
}

/// The account `agent` runs on as the user reads it.
fn shown_account(agent: &Agent) -> String {
    account_said(&agent.provider, &account_of(agent))
}

/// `account` of `provider` as the user reads it: `Claude`, `Claude · work` for one that is not the
/// first.
pub fn account_said(provider: &str, account: &str) -> String {
    let provider = crate::providers::get(provider).map_or(provider, |p| p.title);
    match account {
        "" | flottille_core::provider::DEFAULT_ACCOUNT => provider.to_owned(),
        account => format!("{provider} · {account}"),
    }
}

/// How many things came for `agent` while it waits.
fn waiting(daemon: &Daemon, agent: &Agent) -> usize {
    came_for(daemon, agent).len()
}

/// What came for `agent` while it waits, the oldest first: what would have woken it, neither the
/// user's own message, which is said where it was written, nor what Flottille tells one that does
/// nothing.
fn came_for(daemon: &Daemon, agent: &Agent) -> Vec<Delivery> {
    let queued = daemon.read(|store| store.deliveries(&agent.id, "queued"));
    let mut queued = queued.unwrap_or_default();
    queued.retain(|delivery| {
        delivery.kind != approval::USER
            && delivery.kind != KIND
            // The provider refused its turn: nothing it had to tell is late.
            && delivery.kind != crate::bot_tell::REMINDER
            && !NUDGES.contains(&delivery.kind.as_str())
            && !deliveries::rings_nobody(&delivery.kind, &delivery.id)
    });
    queued
}

/// How many of the things that wait are listed, and how much of each, in characters.
const LISTED: usize = 50;
const LISTED_CHARS: usize = 600;

/// `agent.waiting`: what came for the agent while it waits at its usage limit, the oldest first,
/// the last [`LISTED`]: its kind, its first words and when it came. Masked of the secrets of its
/// place, as whatever of an agent is shown.
pub async fn listed(daemon: &Daemon, agent: &Agent) -> Result<Value, Failure> {
    let unread = |why: String| Failure::new("unavailable", why);
    let place = crate::mcp::grant_of(daemon, agent).map_err(unread)?.place;
    let masks = crate::mcp::Masks::read(&place).await.map_err(unread)?;
    let came = came_for(daemon, agent);
    let shown = came[came.len().saturating_sub(LISTED)..].iter();
    let shown: Vec<Value> = shown
        .map(|delivery| {
            json!({"id": delivery.id, "kind": delivery.kind, "at": delivery.created_at,
                "text": masks.cut(&delivery.body, LISTED_CHARS)})
        })
        .collect();
    Ok(json!({"waiting": shown, "more": came.len().saturating_sub(LISTED)}))
}

/// The limit of its account `agent` comes near, as its row says it (`limit_near`): the window used
/// the most, from [`flottille_protocol::usage_limits::NEAR_PERCENT`] on. `null` for one that waits
/// on a limit reached, one that ended, and an account whose windows are not known.
pub fn near(daemon: &Daemon, agent: &Agent, wait: Option<&QuotaWait>) -> Value {
    if agent.is_child() || agent.state.is_final() || wait.is_some_and(QuotaWait::waits) {
        return Value::Null;
    }
    let now = now_ms();
    let windows = windows_of(daemon, agent);
    let near = windows
        .as_array()
        .into_iter()
        .flatten()
        .filter(|window| used(window) >= Some(flottille_protocol::usage_limits::NEAR_PERCENT))
        .filter(|window| window["resets_at"].as_u64().is_none_or(|at| at > now))
        .max_by_key(|window| used(window));
    // About to run on another account, this one's says nothing of it.
    let near = near.filter(|_| crate::agents::to_come(daemon, &agent.id).is_none());
    near.map_or(Value::Null, |window| {
        json!({"limit": flottille_protocol::words::limit_name(window["minutes"].as_u64()),
            "used": window["used_percent"], "reset_at": window["resets_at"],
            "account": shown_account(agent)})
    })
}

/// The number of the event of the last prompt of `id`.
fn prompted(daemon: &Daemon, id: &str) -> u64 {
    last_of(daemon, id, "agent.prompted", 1)
        .first()
        .map_or(0, |event| event.seq)
}

/// The last `count` events `name` of `id`, the oldest first.
fn last_of(daemon: &Daemon, id: &str, name: &str, count: usize) -> Vec<Event> {
    let mut events = daemon
        .read(|store| store.last_agent_events(id, name, count))
        .unwrap_or_default();
    events.sort_by_key(|event| event.seq);
    events
}

/// A turn of `id` ended: the limit its provider reported during it is its account's, which it waits
/// on; a turn that ran without the limit ends a wait, and says the limit is over. Called before the
/// agent goes idle, so that the sweep never sees an old wait of a turn that went well.
pub fn turn_ended(daemon: &Arc<Daemon>, id: &str, stop_reason: &str) {
    let Ok(Some(agent)) = daemon.read(|store| store.agent(id)) else {
        return;
    };
    if agent.state.is_final() {
        return;
    }
    let since = prompted(daemon, id);
    let during = |name: &str| -> Vec<Event> {
        let mut events = last_of(daemon, id, name, 5);
        events.retain(|event| event.seq > since);
        events
    };
    let told = during("agent.provider_limit");
    let texts: Vec<String> = told
        .iter()
        .map(|event| {
            let text = event.data["message"].as_str();
            text.unwrap_or_default().to_owned()
        })
        .collect();
    if let Some(reset) = recognise(&agent.provider, &texts, now_ms()) {
        let last = told.last();
        let seq = last.map_or(0, |event| event.seq);
        let text = texts.last().map_or("", String::as_str);
        // A usage limit said as one, with the instant it resets or `null`.
        let instant = last.and_then(|event| event.data.get("reset_at"));
        let reset = instant.map_or(reset, Value::as_u64);
        return refused(daemon, &agent, text, reset, instant.is_some(), seq);
    }
    let failed = stop_reason == "failed" || !during("agent.provider_error").is_empty();
    if failed {
        // One let go that failed before it could tell (the network) waits on, longer each time.
        change(daemon, id, "a turn ran", |wait| {
            wait.filter(|wait| wait.going).map(|wait| QuotaWait {
                going: false,
                // It may have read what woke it.
                stopped: true,
                resume: goes_on(&wait),
                again_at: Some(now_ms() + alone_ms(wait.tries.saturating_sub(1))),
                ..wait
            })
        });
        return;
    }
    end(daemon, id, "a turn ran");
    // A turn cut says nothing of the limit.
    if stop_reason != "cancelled" {
        ran(daemon, &agent, since);
    }
}

/// The choice of a wait whose turn is stopped now: one let go that only held what came keeps its
/// right to go on, which the setting would take from one that was stopped.
fn goes_on(wait: &QuotaWait) -> Option<bool> {
    wait.resume
        .or((wait.going && !wait.stopped).then_some(true))
}

/// Whether the reset the words of a limit say has its day, not an hour alone.
fn dated(text: &str) -> bool {
    text.split_once("resets ")
        .is_some_and(|(_, when)| when.split([' ', ',']).any(|word| month(word).is_some()))
}

/// Whether `at` is the hour of `past` on the next day, an hour off at most when the clocks change.
fn a_day_after(at: u64, past: u64) -> bool {
    (23 * HOUR_MS..=25 * HOUR_MS).contains(&at.saturating_sub(past))
}

/// The turn of `agent` was refused with `text`, said by the event `seq`, its reset `reset` when the
/// words say it. It is its account's limit when they are a usage limit's, say a reset, or one of
/// its windows is full: told once, and those that wait on it already follow its reset. Anything else
/// passes: the agent alone waits a few minutes. `stated` when the provider said a usage limit by
/// itself, `reset` its very instant, rather than words read here.
fn refused(daemon: &Daemon, agent: &Agent, text: &str, reset: Option<u64>, stated: bool, seq: u64) {
    let now = now_ms();
    let windows = windows_of(daemon, agent);
    let model = model_of(text, agent);
    let said = reset.or_else(|| {
        model
            .is_empty()
            .then(|| full_until(&windows, now))
            .flatten()
    });
    let of_account = stated
        || said.is_some()
        || full(&windows, now)
        || crate::bridge::USAGE_LIMIT
            .iter()
            .any(|start| text.starts_with(start));
    if !of_account {
        change(daemon, &agent.id, "", |wait| {
            let wait = wait.unwrap_or_else(|| new_wait(&agent.id, None, true));
            Some(QuotaWait {
                reset_at: None,
                limited_at: now,
                stopped: true,
                resume: goes_on(&wait),
                going: false,
                again_at: Some(now + alone_ms(wait.tries)),
                held: None,
                ..wait
            })
        });
        return;
    }
    let before = daemon
        .read(Store::quota_limits)
        .unwrap_or_default()
        .into_iter()
        .filter(|known| known.over_at.is_none_or(|at| now.abs_diff(at) < KNOWN_MS))
        .find(|known| {
            known.provider == agent.provider
                && known.account == account_of(agent)
                && known.model == model
        });
    // The reset said before that has passed. The same hour said again, with no day, is that one
    // still, never tomorrow's.
    let past = before
        .as_ref()
        .and_then(|known| known.reset_at.filter(|at| *at <= now).or(known.passed_at));
    let said = match (said, past) {
        (Some(at), Some(past))
            if at > now && reset.is_some() && !stated && !dated(text) && a_day_after(at, past) =>
        {
            Some(past)
        }
        (said, _) => said,
    };
    let passed = said.is_some_and(|at| at <= now);
    let mut limit = QuotaLimit {
        provider: agent.provider.clone(),
        account: account_of(agent),
        model,
        reset_at: said.filter(|at| *at > now),
        since: now,
        seq,
        windows,
        tries: 0,
        try_at: None,
        over_at: None,
        passed_at: said.filter(|at| *at <= now).or(past),
    };
    match before {
        Some(open) if open.over_at.is_none() => {
            limit.since = open.since;
            limit.tries = open.tries;
            // Known already, and these words do not say it.
            if limit.reset_at.is_none() {
                limit.reset_at = open.reset_at.filter(|at| *at > now);
            }
        }
        // Over a moment ago, and no session ran since: it still holds.
        Some(over) => {
            limit.since = over.since;
            limit.tries = over.tries + 1;
        }
        None => {}
    }
    if limit.reset_at.is_none() {
        limit.try_at = Some(now + try_ms(passed, limit.tries));
    }
    // Read again in a while, not at once.
    daemon.quota_read.store(now, Ordering::Relaxed);
    let (reset_at, reached) = (limit.reset_at, limit.clone());
    change_limit(daemon, &limit, "", |_| Some(reached));
    // A limit of another model than its own next turn's does not hold it: it goes on by itself.
    change(daemon, &agent.id, "", |wait| {
        let wait = wait.unwrap_or_else(|| new_wait(&agent.id, None, true));
        Some(QuotaWait {
            reset_at,
            limited_at: now,
            stopped: true,
            resume: goes_on(&wait),
            going: false,
            again_at: (!of_model(&limit, took(agent))).then(|| now + alone_ms(wait.tries)),
            held: None,
            ..wait
        })
    });
    for wait in daemon.read(Store::quota_waits).unwrap_or_default() {
        if wait.waits()
            && wait.reset_at != reset_at
            && let Ok(Some(other)) = daemon.read(|store| store.agent(&wait.agent))
            && stops(&limit, &other)
        {
            change(daemon, &other.id, "", |wait| {
                wait.map(|wait| QuotaWait { reset_at, ..wait })
            });
        }
    }
}

/// `provider.limited` of `limit`: whose it is and until when, in the words of its notification.
fn said_of(daemon: &Daemon, limit: &QuotaLimit) -> Value {
    let provider = crate::providers::get(&limit.provider).map_or(&*limit.provider, |p| p.title);
    let family = FAMILIES.iter().find(|family| limit.model == **family);
    let of = match family {
        Some(family) => format!("{} limit", capitalised(family)),
        None if whole_id(&limit.model) => format!("usage limit of {}", limit.model),
        None => "usage limit".to_owned(),
    };
    let on = match limit.account.as_str() {
        "" | flottille_core::provider::DEFAULT_ACCOUNT => String::new(),
        account => format!(" on {account}"),
    };
    let when = limit
        .reset_at
        .and_then(flottille_core::provider::reset_dated);
    let resumes = crate::inactive::read(&daemon.paths).is_ok_and(|settings| settings.resume);
    let (until, says) = match when {
        Some(when) => (
            format!("{}{when}", flottille_core::provider::IT_RESETS),
            match resumes {
                true => "Its sessions and bots go on by themselves then",
                false => "Its sessions and bots wait for you: resuming at the reset is off",
            },
        ),
        None => (
            String::new(),
            "Its reset is not known: one session tries again now and then, and the others go on once \
             it runs",
        ),
    };
    json!({"provider": limit.provider, "account": limit.account, "model": limit.model,
        "reset_at": limit.reset_at, "title": format!("{provider}'s {of} is reached{on}{until}"),
        "says": says})
}

/// The provider answers `agent`, in the turn of the prompt `since`: the limits said before that
/// would have stopped it are over, and what waits on them goes. A turn that ran already then is
/// answered once it went on from a tool's result given since: what it still streams proves nothing,
/// and that is a weaker proof, so the limit is known again if it is said again.
fn ran(daemon: &Daemon, agent: &Agent, since: u64) {
    for limit in daemon.read(Store::quota_limits).unwrap_or_default() {
        if !of_account(&limit, agent) || !of_model(&limit, took(agent)) {
            continue;
        }
        if since > limit.seq {
            let seq = limit.seq;
            change_limit(daemon, &limit, "a session ran", |known| {
                known.filter(|known| known.seq != seq)
            });
            continue;
        }
        let answered = limit.over_at.is_none()
            && last_of(daemon, &agent.id, "agent.tool_call", 50)
                .iter()
                .any(|event| {
                    event.seq > limit.seq
                        && matches!(event.data["status"].as_str(), Some("completed" | "failed"))
                });
        if answered {
            over(daemon, &limit, "a session ran");
        }
    }
}

/// The agent called a tool: its provider answered it. Heard before its turn ends, which can be
/// long, so that the agents it launches are not held.
pub fn called(daemon: &Daemon, id: &str) {
    if daemon
        .read(Store::quota_limits)
        .is_ok_and(|limits| limits.is_empty())
    {
        return;
    }
    if let Ok(Some(agent)) = daemon.read(|store| store.agent(id)) {
        ran(daemon, &agent, prompted(daemon, id));
    }
}

/// The windows of the limits of `provider`'s `account` were read: with none full, its limit is over
/// when they showed it, one full then, or one's share went down since. They say nothing of a limit
/// of one model, nor of one they never showed.
pub fn limits_read(daemon: &Daemon, provider: &str, account: &str, windows: &Value) {
    let list = |windows: &Value| windows.as_array().cloned().unwrap_or_default();
    let now = list(windows);
    let full = now.iter().any(|w| used(w) >= Some(100));
    if now.is_empty() || !(full || now.iter().all(|w| used(w).is_some())) {
        return;
    }
    for limit in limits(daemon) {
        if limit.provider != provider || limit.account != account || !limit.model.is_empty() {
            continue;
        }
        let then = list(&limit.windows);
        // A full one is what a later reading is held against.
        if full || then.is_empty() {
            change_limit(daemon, &limit, "", |known| {
                known.map(|known| QuotaLimit {
                    windows: windows.clone(),
                    ..known
                })
            });
            continue;
        }
        let freed = then.iter().any(|before| {
            used(before) >= Some(100)
                || now
                    .iter()
                    .any(|w| w["minutes"] == before["minutes"] && used(w) < used(before))
        });
        if freed {
            over(daemon, &limit, "its limits were read again");
        }
    }
}

/// The user signed in to `provider` again, on its `account` (the first one with none): what was
/// refused to it is tried.
pub fn signed_in(daemon: &Daemon, provider: &str, account: Option<&str>) {
    let account = crate::accounts::counted(account);
    for limit in limits(daemon) {
        if limit.provider == provider && limit.account == account {
            over(daemon, &limit, "signed in again");
        }
    }
    for wait in daemon.read(Store::quota_waits).unwrap_or_default() {
        if wait.again_at.is_some()
            && let Ok(Some(agent)) = daemon.read(|store| store.agent(&wait.agent))
            && agent.provider == provider
            && account_of(&agent) == account
        {
            change(daemon, &agent.id, "", |wait| {
                wait.map(|wait| QuotaWait {
                    again_at: None,
                    ..wait
                })
            });
        }
    }
}

/// `provider`'s `account` was removed: its limits go with it, another may take its name.
pub fn account_removed(daemon: &Daemon, provider: &str, account: &str) {
    for limit in daemon.read(Store::quota_limits).unwrap_or_default() {
        if limit.provider == provider && limit.account == account {
            change_limit(daemon, &limit, "the account was removed", |_| None);
        }
    }
}

/// The limit is over: those that wait on it go with the next sweeps ([`check`]). Kept a while: said
/// again before a session ran, it is the same one.
fn over(daemon: &Daemon, limit: &QuotaLimit, why: &str) {
    let seq = limit.seq;
    change_limit(daemon, limit, why, |known| {
        known.map(|known| match known.seq == seq {
            true => QuotaLimit {
                over_at: Some(now_ms()),
                ..known
            },
            false => known,
        })
    });
}

/// The agent no longer waits for its quota.
fn end(daemon: &Daemon, id: &str, why: &str) {
    change(daemon, id, why, |_| None);
}

/// The user gave the session their words: it no longer waits, and its tree, not resumed until now,
/// goes on with it.
pub fn user_wrote(daemon: &Daemon, id: &str) {
    end(daemon, id, "the user wrote");
    for agent in crate::tree::descendants(daemon, id) {
        change(daemon, &agent.id, "", |wait| {
            wait.map(|wait| match wait.held {
                Some(_) => QuotaWait {
                    held: None,
                    resume: Some(true),
                    ..wait
                },
                None => wait,
            })
        });
    }
}

/// The source of the notification of a usage limit, from its event's or its record's fields.
pub fn source(provider: &str, account: &str, model: &str, since: u64) -> String {
    format!("usage-limit:{provider}:{account}:{model}:{since}")
}

/// When the limit the notification `id` tells resets: each client says it in its own user's zone.
pub fn reset_told(daemon: &Daemon, id: u64) -> Option<u64> {
    limits(daemon)
        .into_iter()
        .find(|limit| {
            let source = source(&limit.provider, &limit.account, &limit.model, limit.since);
            daemon.read(|store| store.notification_of(&source)).ok() == Some(Some(id))
        })?
        .reset_at
}

/// `agent.quota_resume`: the user's choice to resume this session at its reset or not.
pub fn choose(daemon: &Daemon, agent: &Agent, resume: bool) -> Result<Value, Failure> {
    let wait = change(daemon, &agent.id, "", |wait| {
        wait.map(|wait| match wait.waits() {
            true => QuotaWait {
                resume: Some(resume),
                ..wait
            },
            false => wait,
        })
    });
    // Its tree follows it, one that kept its own right to go on included.
    for child in crate::tree::descendants(daemon, &agent.id) {
        change(daemon, &child.id, "", |wait| {
            wait.map(|wait| QuotaWait {
                resume: None,
                ..wait
            })
        });
    }
    match wait.filter(QuotaWait::waits) {
        Some(_) => Ok(json!({"quota": shown(daemon, agent)})),
        None => Err(Failure::refused(format!(
            "agent {} does not wait for its quota's reset",
            agent.id
        ))),
    }
}

/// `agent.quota_try`: the user has the session try now, with what waits for it, in one turn. Refused
/// again, it waits on.
pub fn try_now(daemon: &Arc<Daemon>, agent: &Agent) -> Result<Value, Failure> {
    let wait = daemon
        .read(|store| store.quota_wait(&agent.id))?
        .filter(QuotaWait::waits)
        .filter(|_| agent.state == AgentState::Idle)
        .ok_or_else(|| {
            Failure::refused(format!("agent {} does not wait for its quota", agent.id))
        })?;
    go(daemon, agent, &wait, TRY);
    Ok(json!({}))
}

/// From the daemon's start and the sweep: each limit whose reset (plus the margin) has come is over;
/// one with no known reset is tried by one session when its time comes; and what no limit stops any
/// more goes: a few at a time, the bots first. An agent in a turn keeps its wait: the end of that
/// turn says whether the quota is back. One the user chose not to resume is not woken: it waits no
/// more, and reads what came meanwhile with the next thing that wakes it.
pub fn check(daemon: &Arc<Daemon>) {
    let now = now_ms();
    for limit in daemon.read(Store::quota_limits).unwrap_or_default() {
        let reset = |at: u64| now >= at.saturating_add(MARGIN_MS);
        match limit.over_at {
            Some(at) if now.abs_diff(at) >= KNOWN_MS => {
                change_limit(daemon, &limit, "", |known| {
                    known.filter(|known| known.over_at.is_none())
                });
            }
            None if limit.reset_at.is_some_and(reset) => over(daemon, &limit, "the quota reset"),
            _ => {}
        }
    }
    let limits = limits(daemon);
    read_again(daemon, &limits, now);
    let waiting: Vec<(Agent, QuotaWait)> = daemon
        .read(Store::quota_waits)
        .unwrap_or_default()
        .into_iter()
        .filter(|wait| wait.waits() && wait.again_at.is_none_or(|at| due(at, now)))
        .filter_map(|wait| {
            let agent = daemon.read(|store| store.agent(&wait.agent)).ok()??;
            // About to run on another account, in a new session, it neither tries nor goes on here.
            let stays = crate::agents::to_come(daemon, &agent.id).is_none();
            (agent.state == AgentState::Idle && stays).then_some((agent, wait))
        })
        .collect();
    for limit in &limits {
        if limit.reset_at.is_none() && limit.try_at.is_none_or(|at| due(at, now)) {
            try_one(daemon, limit, &limits, &waiting, now);
        }
    }
    let mut going = Vec::new();
    for (agent, wait) in waiting {
        if limit_of(&limits, &agent).is_some() {
            continue;
        }
        match resumes(daemon, &agent, &wait) {
            true => going.push((crate::bots::is_bot(daemon, &agent.id), agent, wait)),
            false => {
                let queued = daemon
                    .read(|store| store.deliveries(&agent.id, "queued"))
                    .unwrap_or_default();
                let held: Vec<String> = queued.into_iter().map(|delivery| delivery.id).collect();
                change(daemon, &agent.id, "the quota reset", |now| {
                    now.map(|now| match now == wait {
                        true => QuotaWait {
                            held: Some(held),
                            ..now
                        },
                        false => now,
                    })
                });
            }
        }
    }
    // A clock moved back does not hold them.
    let last = daemon.quota_resumed.load(Ordering::Relaxed);
    if going.is_empty() || now.abs_diff(last) < NEXT_MS {
        return;
    }
    daemon.quota_resumed.store(now, Ordering::Relaxed);
    // The first stopped first, as they were read.
    going.sort_by_key(|(bot, ..)| !bot);
    for (_, agent, wait) in going.into_iter().take(AT_ONCE) {
        let words = if wait.again_at.is_some() { TRY } else { RESUME };
        go(daemon, &agent, &wait, words);
    }
}

/// One session, the one that tried the least, the first stopped of those, tries `limit`, whose reset
/// is not known: it lifts it for all if it runs, and the next try is later if not. With none that may, the next one that comes tries.
fn try_one(
    daemon: &Arc<Daemon>,
    limit: &QuotaLimit,
    limits: &[QuotaLimit],
    waiting: &[(Agent, QuotaWait)],
    now: u64,
) {
    let may = |(agent, wait): &&(Agent, QuotaWait)| {
        let mut others = limits.iter().filter(|other| *other != limit);
        stops(limit, agent)
            && !others.any(|other| stops(other, agent))
            && resumes(daemon, agent, wait)
    };
    let least = waiting
        .iter()
        .filter(may)
        .min_by_key(|(_, wait)| wait.tries);
    let Some((agent, wait)) = least else {
        return;
    };
    // The end of its turn says when the next is, sooner than this if it says so.
    change_limit(daemon, limit, "", |known| {
        known.map(|known| QuotaLimit {
            tries: known.tries + 1,
            try_at: Some(now + HOUR_MS),
            ..known
        })
    });
    go(daemon, agent, wait, TRY);
}

/// Lets `agent` go, unless its `wait` changed since it was read, taken in one write: what waited is
/// one prompt, with `words`, which say to go on, when a turn of its own was stopped.
fn go(daemon: &Arc<Daemon>, agent: &Agent, wait: &QuotaWait, words: &str) {
    let mut taken = false;
    change(daemon, &agent.id, "resumed", |now| {
        now.map(|now| {
            taken = now == *wait;
            match taken {
                true => QuotaWait {
                    going: true,
                    tries: now.tries + 1,
                    again_at: None,
                    ..now
                },
                false => now,
            }
        })
    });
    if !taken {
        return;
    }
    let told = daemon
        .read(|store| store.deliveries(&agent.id, "queued"))
        .is_ok_and(|queued| queued.iter().any(|delivery| delivery.kind == KIND));
    match wait.stopped && !told {
        true => {
            deliveries::deliver(
                daemon,
                &agent.id,
                KIND,
                Some(format!(
                    "quota-{}-{}-{}",
                    agent.id, wait.limited_at, wait.tries
                )),
                words,
                approval::BETWEEN_TURNS,
            );
        }
        false => deliveries::ring(daemon, &agent.id),
    }
}

/// Reads again, in the background, the limits of an account whose limit is reached, where its
/// provider gives them outside a turn: Codex, with no turn and nothing of the quota. Claude Code
/// says them during a turn only.
fn read_again(daemon: &Arc<Daemon>, limits: &[QuotaLimit], now: u64) {
    let provider = &crate::codex::PROVIDER;
    let of_it = limits
        .iter()
        .filter(|limit| limit.provider == provider.name);
    let accounts: std::collections::BTreeSet<String> =
        of_it.map(|limit| limit.account.clone()).collect();
    if accounts.is_empty() {
        return;
    }
    let last = daemon.quota_read.load(Ordering::Relaxed);
    if now.abs_diff(last) < READ_MS {
        return;
    }
    daemon.quota_read.store(now, Ordering::Relaxed);
    // A test's stand-in for Codex is never asked.
    if crate::providers::overridden(provider).is_some() {
        return;
    }
    let daemon = daemon.clone();
    crate::timings::spawn_blocking(move || {
        for account in accounts {
            let read = crate::providers::startable(&daemon.paths, provider, Some(&account))
                .and_then(|()| crate::codex::Folders::on(&daemon.paths, Some(&account)))
                .and_then(|folders| crate::codex_bridge::read_limits(&folders, READ_LIMIT));
            match read {
                Ok(windows) => {
                    crate::providers::limited(&daemon, provider, Some(&account), &windows);
                }
                Err(error) => {
                    eprintln!("flottille daemon: Codex's limits were not read again: {error}");
                }
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 8 November 2026, 10:00 in Paris (09:00 UTC).
    const NOW: u64 = 1_794_128_400_000;

    fn paris(ms: u64) -> String {
        Timestamp::from_millisecond(ms as i64)
            .unwrap()
            .to_zoned(TimeZone::get("Europe/Paris").unwrap())
            .strftime("%Y-%m-%d %H:%M")
            .to_string()
    }

    #[test]
    fn the_reset_is_the_next_occurrence_of_its_time_in_its_zone() {
        assert_eq!(paris(NOW), "2026-11-08 10:00");
        let later = reset_at("1pm (Europe/Paris)", NOW).unwrap();
        assert_eq!(paris(later), "2026-11-08 13:00");
        let tomorrow = reset_at("9am (Europe/Paris)", NOW).unwrap();
        assert_eq!(paris(tomorrow), "2026-11-09 09:00");
        let new_york = reset_at("1:30pm (America/New_York)", NOW).unwrap();
        assert_eq!(paris(new_york), "2026-11-08 19:30");
        assert_eq!(
            paris(reset_at("13:00 (UTC)", NOW).unwrap()),
            "2026-11-08 14:00"
        );
    }

    #[test]
    fn a_reset_time_a_few_minutes_past_is_not_read_as_tomorrow() {
        // 9:55, the provider's clock being late: the reset just passed, due at once.
        assert_eq!(
            paris(reset_at("9:55am (Europe/Paris)", NOW).unwrap()),
            "2026-11-08 09:55"
        );
        assert_eq!(
            paris(reset_at("Nov 8, 9:55am (Europe/Paris)", NOW).unwrap()),
            "2026-11-08 09:55"
        );
        // An hour past, an hour of the day is the next one.
        assert_eq!(
            paris(reset_at("8:49am (Europe/Paris)", NOW).unwrap()),
            "2026-11-09 08:49"
        );
    }

    #[test]
    fn a_dated_reset_just_passed_is_never_next_year_s() {
        for (when, that) in [
            ("Nov 8, 8am (Europe/Paris)", "2026-11-08 08:00"),
            ("Nov 3, 1pm (Europe/Paris)", "2026-11-03 13:00"),
        ] {
            assert_eq!(paris(reset_at(when, NOW).unwrap()), that);
        }
        // Said on the second of January.
        let january = NOW + 55 * 86_400_000;
        assert_eq!(paris(january), "2027-01-02 10:00");
        assert_eq!(
            paris(reset_at("Dec 31, 1pm (Europe/Paris)", january).unwrap()),
            "2026-12-31 13:00"
        );
        // Neither just passed nor soon: not read.
        assert_eq!(reset_at("Oct 20, 1pm (Europe/Paris)", NOW), None);
        assert_eq!(reset_at("Jan 2, 8am (Europe/Paris)", NOW), None);
    }

    #[test]
    fn a_reset_with_a_date_is_that_day() {
        assert_eq!(
            paris(reset_at("Nov 10, 1pm (Europe/Paris)", NOW).unwrap()),
            "2026-11-10 13:00"
        );
        assert_eq!(
            paris(reset_at("Nov 10 at 1pm (Europe/Paris)", NOW).unwrap()),
            "2026-11-10 13:00"
        );
        assert_eq!(
            paris(reset_at("10 November, 12am (Europe/Paris)", NOW).unwrap()),
            "2026-11-10 00:00"
        );
        // Past this year: next year's.
        let december = NOW + 45 * 86_400_000;
        assert_eq!(
            paris(reset_at("Jan 2, 8am (Europe/Paris)", december).unwrap()),
            "2027-01-02 08:00"
        );
    }

    #[test]
    fn a_reset_that_cannot_be_read_is_none() {
        for when in [
            "soon",
            "1pm (Mars/Olympus)",
            "5 (Europe/Paris)",
            "13pm (Europe/Paris)",
            "Feb 30, 1pm (Europe/Paris)",
            "1pm (Europe/Paris) or later",
            "",
        ] {
            assert_eq!(reset_at(when, NOW), None, "{when}");
        }
    }

    #[test]
    fn claude_s_words_for_a_spent_quota_are_recognised() {
        let said = |text: &str| recognise("claude", &[text.to_owned()], NOW);
        let weekly = said("You've hit your weekly limit · resets 1pm (Europe/Paris)").unwrap();
        assert_eq!(paris(weekly.unwrap()), "2026-11-08 13:00");
        assert_eq!(said("You've hit your limit · resets soon"), Some(None));
        assert_eq!(said("You're out of extra usage"), Some(None));
        // A reported limit, whatever its sentence: it waits, its reset unknown.
        assert_eq!(said("Request rejected"), Some(None));
        assert_eq!(recognise("claude", &[], NOW), None);
        // Codex's reset is in its account's windows, whatever its sentence; another provider's
        // words are its recogniser's: none here.
        let texts = ["You've hit your usage limit.".to_owned()];
        assert_eq!(recognise("codex", &texts, NOW), Some(None));
        assert_eq!(recognise("opencode", &texts, NOW), Some(None));
        assert_eq!(recognise("another", &texts, NOW), None);
    }

    #[test]
    fn the_reset_of_the_limits_is_the_last_of_the_full_windows() {
        let (soon, later) = (NOW + 3_600_000, NOW + 4 * 86_400_000);
        let window = |used: u64, at: u64| json!({"used_percent": used, "resets_at": at});
        assert_eq!(
            full_until(&json!([window(100, soon), window(40, later)]), NOW),
            Some(soon)
        );
        assert_eq!(
            full_until(&json!([window(100, soon), window(104, later)]), NOW),
            Some(later)
        );
        assert_eq!(full_until(&json!([window(100, NOW)]), NOW), None);
        assert_eq!(full_until(&json!([window(99, soon)]), NOW), None);
        assert_eq!(full_until(&Value::Null, NOW), None);
    }

    #[test]
    fn only_the_same_hour_of_the_next_day_is_the_one_that_passed() {
        // One o'clock has passed: what "1pm" and "6pm" are at half past two.
        let past = reset_at("1pm (Europe/Paris)", NOW).unwrap();
        let later = past + 90 * MINUTE_MS;
        let again = |when: &str| a_day_after(reset_at(when, later).unwrap(), past);
        assert!(again("1pm (Europe/Paris)"));
        assert!(!again("6pm (Europe/Paris)"));
        assert!(!again("11am (Europe/Paris)"));
        // The night the clocks go forward or back.
        assert!(a_day_after(past + 23 * HOUR_MS, past) && a_day_after(past + 25 * HOUR_MS, past));
    }

    #[test]
    fn a_reading_that_shows_a_full_window_is_what_the_next_is_held_against() {
        let dir = tempfile::tempdir().unwrap();
        let daemon = crate::daemon::tests::a_daemon(dir.path(), false);
        let windows = |used: u64| json!([{"minutes": 300, "used_percent": used}]);
        let limit = QuotaLimit {
            provider: "codex".into(),
            account: String::new(),
            model: String::new(),
            reset_at: None,
            since: NOW,
            seq: 1,
            windows: windows(30),
            tries: 0,
            try_at: None,
            over_at: None,
            passed_at: None,
        };
        let reached = limit.clone();
        change_limit(&daemon, &limit, "", |_| Some(reached));

        limits_read(&daemon, "codex", "", &windows(40));
        assert_eq!(limits(&daemon).len(), 1, "it never showed the limit");
        limits_read(&daemon, "codex", "", &windows(100));
        assert_eq!(limits(&daemon).len(), 1);
        limits_read(&daemon, "codex", "", &windows(40));
        assert!(limits(&daemon).is_empty(), "it was full, and has room");
    }

    #[test]
    fn a_limit_of_one_model_stops_the_sessions_on_it_alone() {
        let on = |model: Option<&str>| {
            let mut agent = crate::daemon::tests::an_agent("a");
            agent.provider = "claude".into();
            agent.taken.model = model.map(str::to_owned);
            agent
        };
        let opus = on(Some("claude-opus-5-5"));
        let limit = |model: String| QuotaLimit {
            provider: "claude".into(),
            account: account_of(&opus),
            model,
            reset_at: None,
            since: NOW,
            seq: 1,
            windows: json!([]),
            tries: 0,
            try_at: None,
            over_at: None,
            passed_at: None,
        };
        let of = |text: &str, agent: &Agent| limit(model_of(text, agent));

        let one = of("You've hit your Opus limit · resets 1pm", &opus);
        assert_eq!(one.model, "opus");
        assert!(stops(&one, &opus) && stops(&one, &on(Some("opus"))));
        assert!(!stops(&one, &on(Some("claude-sonnet-5-5"))));
        // The agent's own word for its model, when it does not name it.
        let default = on(Some("default"));
        assert!(stops(&of("You've hit your Opus limit", &default), &default));

        // Another model chosen during the turn is the next one's, not the one refused.
        let mut leaving = opus.clone();
        leaving.pending.model = Some("sonnet".into());
        let left = of("You've hit your Opus limit", &leaving);
        assert_eq!(left.model, "opus");
        assert!(stops(&left, &opus) && !stops(&left, &leaving));

        let all = of("You've hit your weekly limit · /model opus", &opus);
        assert_eq!(all.model, "");
        assert!(stops(&all, &on(None)) && stops(&all, &on(Some("sonnet"))));
        let mut elsewhere = opus.clone();
        elsewhere.account = Some("Work".into());
        assert!(!stops(&all, &elsewhere), "another account");
    }
}
