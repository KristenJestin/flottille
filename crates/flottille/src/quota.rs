//! A spent quota (`docs/design.md` §5.9): when a turn ends on its provider reporting the quota is
//! spent (`agent.provider_limit`, whose message reads "You've hit your weekly limit · resets Dec
//! 27, 1pm (Europe/Paris)"; the agent's own words are never read), the **account** has reached its
//! limit, kept once (`quota_limits`) with the instant it resets, read from those words or from the
//! windows the account last said (none when neither says it).
//!
//! Every agent on that account waits on it: the one whose turn was stopped at once, another as soon
//! as something would wake it (`holds`), and nothing is tried until the limit is over. The user's
//! own message is: it may have been lifted. It is over at its reset plus a margin, when a session
//! of the account runs, or when its windows are read again under 100 % ([`limits_read`]). Then what
//! waits goes, a few at a time and the bots first ([`check`]), each in one turn, unless the user
//! chose not to resume (`resume_at_reset` of `sessions.toml`, or their choice for the session).
//!
//! Every time is read from the store's clock, which a test moves ahead (`test.advance`).

use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

use flottille_core::agent::{Agent, AgentState};
use flottille_core::approval::{self, Delivery};
use flottille_core::store::{QuotaLimit, QuotaWait, Store, now_ms};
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

/// How many agents go at once when a limit is over, and how long before the next ones: a limit that
/// still holds stops the first, and the others wait on.
const AT_ONCE: usize = 3;
const NEXT_MS: u64 = 30_000;
/// A reset said that has passed already: the provider's clock is late, and it is tried again then.
const RETRY_MS: u64 = 5 * 60_000;
/// How often the limits of an account something waits on are read again, where its provider gives
/// them outside a turn, and how long a reading may take.
const READ_MS: u64 = 15 * 60_000;
const READ_LIMIT: Duration = Duration::from_secs(30);

/// The models a limit can be of alone, by the word their ids and the provider's sentence share.
const FAMILIES: [&str; 4] = ["opus", "sonnet", "haiku", "fable"];

/// What one provider's message of a reported limit says: `Some(reset)`, `reset` the instant when
/// it can be read from it, `said` being when it was said.
type Recogniser = fn(text: &str, said: u64) -> Option<Option<u64>>;

/// How far in the past a reset time is still that reset and not the next occurrence.
const JUST_PASSED_MS: i64 = 10 * 60_000;

/// The recognisers, by provider: another provider's wording is one more entry.
const RECOGNISERS: &[(&str, Recogniser)] = &[("claude", claude), ("codex", codex)];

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

/// The messages `texts` of the limits `provider` reported (the last first) say its quota is
/// spent: the reset, when it can be read. None when it reported none.
pub fn recognise(provider: &str, texts: &[String], said: u64) -> Option<Option<u64>> {
    let (_, recogniser) = RECOGNISERS.iter().find(|(name, _)| *name == provider)?;
    texts.iter().rev().find_map(|text| recogniser(text, said))
}

/// The next instant after `now` that `when` names, in the zone it names in brackets (the
/// machine's when it names none): `1pm (Europe/Paris)`, `1:30pm`, `13:00 (UTC)`, `Nov 10, 1pm
/// (Europe/Paris)`, `Nov 10 at 1pm`, `10 Nov, 1pm`. An instant passed up to `JUST_PASSED_MS` ago
/// is that one, not the next: a provider whose clock is late says a reset that came already, and
/// the next occurrence would be a day (a year) away. `None` for anything else, a zone it does not know included.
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
    let still = |at: &Zoned| {
        at.timestamp().as_millisecond() + JUST_PASSED_MS > now.timestamp().as_millisecond()
    };
    let next = match day {
        None => {
            let today = at(now.date())?;
            if still(&today) {
                today
            } else {
                at(now.date().tomorrow().ok()?)?
            }
        }
        Some((month, day)) => {
            let this_year = at(Date::new(now.year(), month, day).ok()?)?;
            if still(&this_year) {
                this_year
            } else {
                at(Date::new(now.year() + 1, month, day).ok()?)?
            }
        }
    };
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

/// Whether the session is resumed at its reset: the user's choice for it, else the app's setting.
fn resumes(daemon: &Daemon, wait: &QuotaWait) -> bool {
    wait.resume.unwrap_or_else(|| {
        crate::inactive::read(&daemon.paths)
            .map(|settings| settings.resume)
            // A file that cannot be read may hold the user's no.
            .unwrap_or(false)
    })
}

/// The account `agent` runs on, as its limits are kept by.
fn account_of(agent: &Agent) -> String {
    crate::accounts::counted(&agent.provider, agent.account.as_deref())
}

/// Whether `limit` stops a turn of `agent`: its account's, and of its model when it is of one.
fn stops(limit: &QuotaLimit, agent: &Agent) -> bool {
    limit.provider == agent.provider
        && limit.account == account_of(agent)
        && of_model(limit, runs_on(agent))
}

/// The model the next turn of `agent` runs on: the one just chosen, else the one it took.
fn runs_on(agent: &Agent) -> Option<&String> {
    let next = agent.pending.model.as_ref();
    next.or(agent.taken.model.as_ref())
        .or(agent.chosen.model.as_ref())
}

fn of_model(limit: &QuotaLimit, model: Option<&String>) -> bool {
    limit.model.is_empty() || model.is_some_and(|model| model.to_lowercase().contains(&limit.model))
}

/// The limit of `limits` that stops `agent` the longest: one with no known reset first.
fn limit_of<'a>(limits: &'a [QuotaLimit], agent: &Agent) -> Option<&'a QuotaLimit> {
    limits
        .iter()
        .filter(|limit| stops(limit, agent))
        .max_by_key(|limit| limit.reset_at.unwrap_or(u64::MAX))
}

fn limits(daemon: &Daemon) -> Vec<QuotaLimit> {
    daemon.read(Store::quota_limits).unwrap_or_default()
}

/// The model the limit `text` tells is of, for `agent` it stopped: empty for the whole account's.
/// A model the agent's own does not name (`default`) is said by the agent's.
fn model_of(text: &str, agent: &Agent) -> String {
    let named = text.split(['·', '.']).next().unwrap_or_default();
    let named = named.to_lowercase();
    let Some(family) = FAMILIES.iter().find(|family| named.contains(*family)) else {
        return String::new();
    };
    match runs_on(agent).map(|model| model.to_lowercase()) {
        Some(model) if !model.contains(family) => model,
        _ => (*family).to_owned(),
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
        .is_ok_and(|wait| wait.is_some())
}

/// Whether a turn of `agent` would hit a limit reached, or waits its turn to go on after one:
/// nothing starts one for it but the user.
pub fn limited(daemon: &Daemon, agent: &Agent) -> bool {
    waits(daemon, &agent.id) || limit_of(&limits(daemon), agent).is_some()
}

/// What the parent of `child`, stopped by its usage limit, is told of it.
pub fn told(daemon: &Daemon, child: &Agent) -> String {
    let wait = daemon.read(|store| store.quota_wait(&child.id));
    let reset = wait.ok().flatten().and_then(|wait| wait.reset_at);
    match reset.and_then(|at| flottille_core::provider::reset_said(at, now_ms())) {
        Some(when) => format!(
            "reached its account's usage limit, which resets {when}: it waits, and goes on by \
             itself then unless the user chose otherwise. Nothing you send it is read before."
        ),
        None => {
            "reached its account's usage limit, whose reset is not known: it waits until it is \
                 over. Nothing you send it is read before."
                .to_owned()
        }
    }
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
    let waiting = waits(daemon, &agent.id);
    let limits = limits(daemon);
    let limit = limit_of(&limits, agent);
    if !waiting && limit.is_none() {
        return false;
    }
    // One that never started is at rest, not starting: `check` lets only those go.
    if agent.state == AgentState::Starting {
        crate::agents::change(daemon, &agent.id, AgentState::Idle, None, None);
    }
    if let Some(limit) = limit
        && !waiting
        && deliveries::wakes_soon(daemon, &agent.id)
    {
        let _ = daemon.write(|store| store.limit_quota(&agent.id, limit.reset_at, false));
    }
    true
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
        Some(wait) if !agent.is_child() => {
            // Nothing is resumed at an instant not read.
            let resume = wait.reset_at.is_some() && resumes(daemon, wait);
            json!({"reset_at": wait.reset_at, "resume": resume, "limited_at": wait.limited_at})
        }
        _ => Value::Null,
    }
}

/// The last prompt of `id`: its event's number and when it was given.
fn prompted(daemon: &Daemon, id: &str) -> (u64, u64) {
    daemon
        .read(|store| store.last_agent_events(id, "agent.prompted", 1))
        .ok()
        .and_then(|events| events.first().map(|event| (event.seq, event.at)))
        .unwrap_or_default()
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
    let (seq, at) = prompted(daemon, id);
    let during = |name: &str| -> Vec<String> {
        daemon
            .read(|store| store.last_agent_events(id, name, 5))
            .unwrap_or_default()
            .into_iter()
            .rev()
            .filter(|event| event.seq > seq)
            .map(|event| {
                event.data["message"]
                    .as_str()
                    .unwrap_or_default()
                    .to_owned()
            })
            .collect()
    };
    let texts = during("agent.provider_limit");
    match recognise(&agent.provider, &texts, now_ms()) {
        Some(reset) => reached(daemon, &agent, &texts, reset),
        None => {
            end(daemon, id, "a turn ran");
            // A turn cut or failed says nothing of the limit.
            if !matches!(stop_reason, "cancelled" | "failed")
                && during("agent.provider_error").is_empty()
            {
                ran(daemon, &agent, at);
            }
        }
    }
}

/// The turn of `agent` was stopped by the limit `texts` tell, which resets at `reset` when they say
/// it: it is its account's, told once, and those that wait on it already follow its reset.
fn reached(daemon: &Daemon, agent: &Agent, texts: &[String], reset: Option<u64>) {
    let now = now_ms();
    let account = account_of(agent);
    let model = model_of(texts.last().map_or("", String::as_str), agent);
    let reset = reset
        .or_else(|| {
            let known = daemon.provider_limits.lock().unwrap();
            known
                .iter()
                .find(|((provider, on), _)| *provider == agent.provider && *on == account)
                .filter(|_| model.is_empty())
                .and_then(|(_, windows)| full_until(windows, now))
        })
        .map(|at| if at <= now { now + RETRY_MS } else { at });
    let limit = QuotaLimit {
        provider: agent.provider.clone(),
        account,
        model,
        reset_at: reset,
        since: now,
        limited_at: now,
    };
    let said = said_of(daemon, &limit, now);
    let _ = daemon.write(|store| store.reach_quota_limit(&limit, said));
    let _ = daemon.write(|store| store.limit_quota(&agent.id, reset, true));
    for wait in daemon.read(Store::quota_waits).unwrap_or_default() {
        if wait.reset_at != reset
            && let Ok(Some(other)) = daemon.read(|store| store.agent(&wait.agent))
            && stops(&limit, &other)
        {
            let _ = daemon.write(|store| store.limit_quota(&other.id, reset, false));
        }
    }
}

/// `provider.limited` of `limit`: whose it is and until when, in the words of its notification.
fn said_of(daemon: &Daemon, limit: &QuotaLimit, now: u64) -> Value {
    let provider = crate::providers::get(&limit.provider).map_or(&*limit.provider, |p| p.title);
    let family = FAMILIES.iter().find(|family| limit.model == **family);
    let of = family.map_or_else(
        || "usage limit".to_owned(),
        |family| format!("{}{} limit", family[..1].to_uppercase(), &family[1..]),
    );
    let on = match limit.account.as_str() {
        "" | flottille_core::provider::DEFAULT_ACCOUNT => String::new(),
        account => format!(" on {account}"),
    };
    let when = limit
        .reset_at
        .and_then(|at| flottille_core::provider::reset_said(at, now));
    let resumes = crate::inactive::read(&daemon.paths).is_ok_and(|settings| settings.resume);
    let (until, says) = match when {
        Some(when) => (
            format!(", it resets {when}"),
            match resumes {
                true => "Its sessions and bots go on by themselves then",
                false => "Its sessions and bots wait for you: resuming at the reset is off",
            },
        ),
        None => (
            String::new(),
            "Its sessions and bots wait until it is over, or until you write to one",
        ),
    };
    json!({"provider": limit.provider, "account": limit.account, "model": limit.model,
        "reset_at": limit.reset_at, "title": format!("{provider}'s {of} is reached{on}{until}"),
        "says": says})
}

/// `agent` ran in a turn started at `at`: the limits said before it that would have stopped it are
/// over, and what waits on them goes.
fn ran(daemon: &Daemon, agent: &Agent, at: u64) {
    for limit in limits(daemon) {
        if limit.limited_at < at && stops(&limit, agent) {
            over(daemon, &limit, "a session ran");
        }
    }
}

/// The agent called a tool: its provider answered it. Heard before its turn ends, which can be
/// long, so that the agents it launches are not held.
pub fn called(daemon: &Daemon, id: &str) {
    if limits(daemon).is_empty() {
        return;
    }
    if let Ok(Some(agent)) = daemon.read(|store| store.agent(id)) {
        ran(daemon, &agent, prompted(daemon, id).1);
    }
}

/// The windows of the limits of `provider`'s `account` were read: with none full, its limit is
/// over. They say nothing of a limit of one model.
pub fn limits_read(daemon: &Daemon, provider: &str, account: &str, windows: &Value) {
    let free = windows.as_array().is_some_and(|windows| {
        !windows.is_empty()
            && windows.iter().all(|window| {
                window["used_percent"]
                    .as_u64()
                    .is_some_and(|used| used < 100)
            })
    });
    if !free {
        return;
    }
    for limit in limits(daemon) {
        if limit.provider == provider && limit.account == account && limit.model.is_empty() {
            over(daemon, &limit, "its limits were read again");
        }
    }
}

/// The user signed in to `provider` again, on its first account: another account may be there.
pub fn signed_in(daemon: &Daemon, provider: &str) {
    let account = crate::accounts::counted(provider, None);
    for limit in limits(daemon) {
        if limit.provider == provider && limit.account == account {
            over(daemon, &limit, "signed in again");
        }
    }
}

/// The limit is over: those that wait on it go with the next sweeps ([`check`]).
fn over(daemon: &Daemon, limit: &QuotaLimit, why: &str) {
    let _ = daemon.write(|store| store.end_quota_limit(limit, why));
}

/// The session no longer waits for its quota.
pub fn end(daemon: &Daemon, id: &str, why: &str) {
    let _ = daemon.write(|store| store.end_quota_wait(id, None, why));
}

/// The user wrote to the session: it no longer waits for its reset.
pub fn user_wrote(daemon: &Daemon, id: &str) {
    end(daemon, id, "the user wrote");
}

/// `agent.quota_resume`: the user's choice to resume this session at its reset or not.
pub fn choose(daemon: &Daemon, agent: &Agent, resume: bool) -> Result<Value, Failure> {
    let wait = daemon.write(|store| store.choose_quota_resume(&agent.id, resume))?;
    match wait {
        Some(_) => Ok(json!({"quota": shown(daemon, agent)})),
        None => Err(Failure::refused(format!(
            "agent {} does not wait for its quota's reset",
            agent.id
        ))),
    }
}

/// From the daemon's start and the sweep: each limit whose reset (plus the margin) has come is over,
/// and what no limit stops any more goes: a few at a time, the bots first. An agent in a turn keeps
/// its wait: the end of that turn says whether the quota is back. One the user chose not to resume
/// is not woken: it waits no more, and reads what came meanwhile with what wakes it next.
pub fn check(daemon: &Arc<Daemon>) {
    let now = now_ms();
    for limit in limits(daemon) {
        if limit
            .reset_at
            .is_some_and(|at| now >= at.saturating_add(MARGIN_MS))
        {
            over(daemon, &limit, "the quota reset");
        }
    }
    let limits = limits(daemon);
    read_again(daemon, &limits, now);
    let mut free: Vec<(bool, Agent, QuotaWait)> = Vec::new();
    for wait in daemon.read(Store::quota_waits).unwrap_or_default() {
        let Ok(Some(agent)) = daemon.read(|store| store.agent(&wait.agent)) else {
            continue;
        };
        if agent.state != AgentState::Idle || limit_of(&limits, &agent).is_some() {
            continue;
        }
        free.push((crate::bots::is_bot(daemon, &agent.id), agent, wait));
    }
    // The choice made for a session is its whole tree's: read before any wait ends.
    let chosen: Vec<bool> = free
        .iter()
        .map(|(_, agent, wait)| match agent.is_child() {
            true => {
                let root = crate::tree::root_of(daemon, &agent.id);
                let of_root = daemon.read(|store| store.quota_wait(&root)).ok().flatten();
                resumes(daemon, of_root.as_ref().unwrap_or(wait))
            }
            false => resumes(daemon, wait),
        })
        .collect();
    let mut going = Vec::new();
    for ((bot, agent, wait), resume) in free.into_iter().zip(chosen) {
        match resume {
            true => going.push((bot, agent, wait)),
            false => {
                let _ = take(daemon, &wait, "the quota reset");
            }
        }
    }
    // A clock moved back does not hold them.
    let last = daemon.quota_resumed.load(Ordering::Relaxed);
    if going.is_empty() || now.abs_diff(last) < NEXT_MS {
        return;
    }
    daemon.quota_resumed.store(now, Ordering::Relaxed);
    going.sort_by_key(|(bot, _, wait)| (!bot, wait.limited_at));
    for (_, agent, wait) in going.into_iter().take(AT_ONCE) {
        if !take(daemon, &wait, "resumed") {
            continue;
        }
        // One prompt either way: this message is queued with what waited.
        match wait.stopped {
            true => {
                deliveries::deliver(
                    daemon,
                    &agent.id,
                    KIND,
                    Some(format!("quota-{}-{}", agent.id, wait.limited_at)),
                    RESUME,
                    approval::BETWEEN_TURNS,
                );
            }
            false => deliveries::ring(daemon, &agent.id),
        }
    }
}

/// The wait ends, taken in one write: only its taker resumes the agent.
fn take(daemon: &Daemon, wait: &QuotaWait, why: &str) -> bool {
    daemon
        .write(|store| store.end_quota_wait(&wait.agent, Some(wait.limited_at), why))
        .unwrap_or(false)
}

/// Reads again, in the background, the limits of an account whose limit is reached, where its
/// provider gives them outside a turn: Codex, with no turn and nothing of the quota. Claude Code
/// says them during a turn only.
fn read_again(daemon: &Arc<Daemon>, limits: &[QuotaLimit], now: u64) {
    let Some(limit) = limits.iter().find(|limit| limit.provider == "codex") else {
        return;
    };
    let last = daemon.quota_read.load(Ordering::Relaxed);
    if now.abs_diff(last) < READ_MS || now.abs_diff(limit.limited_at) < READ_MS {
        return;
    }
    daemon.quota_read.store(now, Ordering::Relaxed);
    let provider = &crate::codex::PROVIDER;
    // A test's stand-in for Codex is never asked.
    if crate::providers::overridden(provider).is_some() {
        return;
    }
    let daemon = daemon.clone();
    crate::timings::spawn_blocking(move || {
        let read = crate::providers::startable(&daemon.paths, provider)
            .and_then(|()| {
                crate::providers::find_program("codex").ok_or("`codex` is not on PATH".into())
            })
            .and_then(|program| {
                crate::codex_bridge::read_limits(&program, &daemon.paths, READ_LIMIT)
            });
        match read {
            Ok(windows) => crate::providers::limited(&daemon, provider, None, &windows),
            Err(error) => {
                eprintln!("flottille daemon: Codex's limits were not read again: {error}");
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
        // Longer past, it is the next one.
        assert_eq!(
            paris(reset_at("9:49am (Europe/Paris)", NOW).unwrap()),
            "2026-11-09 09:49"
        );
        assert_eq!(
            paris(reset_at("Nov 8, 9:49am (Europe/Paris)", NOW).unwrap()),
            "2027-11-08 09:49"
        );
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
        assert_eq!(
            paris(reset_at("Jan 2, 8am (Europe/Paris)", NOW).unwrap()),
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
        // words are its recogniser's: none yet.
        let texts = ["You've hit your usage limit.".to_owned()];
        assert_eq!(recognise("codex", &texts, NOW), Some(None));
        assert_eq!(recognise("opencode", &texts, NOW), None);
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
            limited_at: NOW,
        };
        let of = |text: &str, agent: &Agent| limit(model_of(text, agent));

        let one = of("You've hit your Opus limit · resets 1pm", &opus);
        assert_eq!(one.model, "opus");
        assert!(stops(&one, &opus) && stops(&one, &on(Some("opus"))));
        assert!(!stops(&one, &on(Some("claude-sonnet-5-5"))));
        // The agent's own word for its model, when it does not name it.
        let default = on(Some("default"));
        assert!(stops(&of("You've hit your Opus limit", &default), &default));

        let all = of("You've hit your weekly limit · /model opus", &opus);
        assert_eq!(all.model, "");
        assert!(stops(&all, &on(None)) && stops(&all, &on(Some("sonnet"))));
        let mut elsewhere = opus.clone();
        elsewhere.account = Some("Work".into());
        assert!(!stops(&all, &elsewhere), "another account");
    }
}
