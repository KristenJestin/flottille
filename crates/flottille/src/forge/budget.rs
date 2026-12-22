//! What the daemon asks of GitHub, and the limit GitHub sets on it (`docs/forges.md`, "GitHub's
//! limit"). Every call of `gh` goes through [`super::gh`], which counts it here by who asked, and
//! holds it back while the limit is reached: nothing is asked before the reset, the user is told
//! once, the daemon's own reads wait, and a tool's call is answered with when to try again.
//!
//! GitHub counts by account, whatever the program or the machine that asks: `gh api rate_limit`,
//! which costs nothing, says what is left for REST and GraphQL alike (a `gh pr` command prints no
//! header).

use std::collections::{BTreeMap, VecDeque};
use std::future::Future;
use std::sync::Arc;

use flottille_core::store::now_ms;
use serde_json::{Value, json};

use crate::daemon::Daemon;
use crate::locks::Lock;

const MINUTE_MS: u64 = 60_000;
const HOUR_MS: u64 = 60 * MINUTE_MS;
/// How often what is left is read, while something is asked.
const LEFT_EVERY_MS: u64 = 5 * MINUTE_MS;
/// Under this share left, the daemon's own reads come `SLOWER` times less often.
const LOW: f64 = 0.25;
const SLOWER: u64 = 4;
/// Under this share left, they wait for the reset: the rest is for the agents and the user.
const LAST: f64 = 0.05;
/// How a sentence of the limit starts, by which it is known from any other failure.
const SAID: &str = "GitHub's limit is reached until ";
/// What the notice's `source` starts with, the time of the reset after it.
pub(crate) const SOURCE: &str = "limit:github:";

#[derive(Clone, Copy, Default)]
struct Count {
    asked: u64,
    /// Those GitHub answered "not modified": they do not count against its limit.
    unchanged: u64,
}

struct State {
    /// Each hour's counts by who asked, the newest last, a day of them.
    hours: VecDeque<(u64, BTreeMap<&'static str, Count>)>,
    /// Until when GitHub refuses; 0 when it does not.
    until: u64,
    /// The limits in a row GitHub gave no reset for: each waits twice as long.
    unsaid: u32,
    /// The reset the user was last told of, while it is not over.
    told: Option<u64>,
    /// When the user was last told: a limit that comes back soon after is the same news.
    told_at: u64,
    /// The smallest share left of REST and GraphQL, and when that one is whole again.
    left: Option<(f64, u64)>,
    left_at: u64,
    /// The notices kept from before the daemon started were looked at.
    resumed: bool,
}

static STATE: Lock<State> = Lock::named(
    "GITHUB",
    State {
        hours: VecDeque::new(),
        until: 0,
        unsaid: 0,
        told: None,
        told_at: 0,
        left: None,
        left_at: 0,
        resumed: false,
    },
);

tokio::task_local! {
    static WHO: &'static str;
}

/// Counts what `work` asks of GitHub as `who`'s.
pub(crate) async fn counted<F: Future>(who: &'static str, work: F) -> F::Output {
    WHO.scope(who, work).await
}

/// Who asks: whom [`counted`] names, else an agent's tool, else the rest (the window, the
/// settings).
fn who() -> &'static str {
    WHO.try_with(|who| *who)
        .unwrap_or(match crate::reads::Reads::counted() {
            true => "tools",
            false => "other",
        })
}

/// One call of `gh` is made now.
pub(super) fn asked() {
    let who = who();
    let (now, mut state) = (now_ms(), STATE.lock().unwrap());
    let hour = now / HOUR_MS;
    if state.hours.back().is_none_or(|(at, _)| *at != hour) {
        state.hours.push_back((hour, BTreeMap::new()));
        state.hours.retain(|(at, _)| *at + 24 > hour);
    }
    let (_, counts) = state.hours.back_mut().expect("the hour just added");
    counts.entry(who).or_default().asked += 1;
}

/// Reads what is left from time to time, along with the daemon's own reads: no timer of its own,
/// so that nothing is asked while they ask nothing.
pub(super) async fn look() {
    if WHO.try_with(|_| ()).is_err() {
        return;
    }
    {
        let (now, mut state) = (now_ms(), STATE.lock().unwrap());
        // The first comes after a while: a daemon that asks little asks nothing more.
        let first = state.left_at == 0;
        if !first && now < state.left_at + LEFT_EVERY_MS {
            return;
        }
        state.left_at = now;
        if first {
            return;
        }
    }
    let share = read_left()
        .await
        .into_iter()
        .map(|(remaining, limit, reset)| (remaining as f64 / limit as f64, reset))
        .min_by(|a, b| a.0.total_cmp(&b.0));
    STATE.lock().unwrap().left = share;
}

/// The call just made was answered "not modified".
pub(super) fn unchanged() {
    let who = who();
    if let Some((_, counts)) = STATE.lock().unwrap().hours.back_mut() {
        counts.entry(who).or_default().unchanged += 1;
    }
}

/// Until when GitHub refuses, when it does now.
pub(crate) fn until() -> Option<u64> {
    let until = STATE.lock().unwrap().until;
    (until > now_ms()).then_some(until)
}

/// `GitHub's limit is reached until 22:40: …`, while it is.
pub(crate) fn reached() -> Option<String> {
    until().map(|until| {
        format!(
            "{}: forge reads wait until then, and nothing more is asked of GitHub; try again \
             after it",
            title(until)
        )
    })
}

fn title(until: u64) -> String {
    // The minute after the reset's own: at the time said, it is over.
    let minute = flottille_core::notification_settings::local_time(until + MINUTE_MS - 1).minute;
    format!("{SAID}{:02}:{:02}", minute / 60, minute % 60)
}

/// Whether `why` is the sentence of [`reached`].
pub(crate) fn is_reached(why: &str) -> bool {
    why.starts_with(SAID)
}

/// Whether the daemon's own reads of GitHub wait: the limit is reached, or so little is left that
/// it is kept for the agents and the user. Until when.
pub(crate) fn waits() -> Option<u64> {
    if let Some(until) = until() {
        return Some(until);
    }
    let left = STATE.lock().unwrap().left;
    left.filter(|(share, reset)| *share < LAST && *reset > now_ms())
        .map(|(_, reset)| reset)
}

/// How many times less often the daemon's own reads of GitHub come now.
pub(crate) fn slower() -> u64 {
    let left = STATE.lock().unwrap().left;
    match left {
        Some((share, reset)) if share < LOW && reset > now_ms() => SLOWER,
        _ => 1,
    }
}

/// Whether a failed `gh` said that GitHub's limit is reached: the hour's, or the one on what
/// comes too fast.
pub(super) fn says_limit(stderr: &str) -> bool {
    let said = stderr.to_ascii_lowercase();
    said.contains("rate limit") && said.contains("exceeded") || said.contains("http 429")
}

/// GitHub just refused a call for its limit: when it ends is asked, and the sentence given.
pub(super) async fn refused() -> String {
    if let Some(said) = reached() {
        return said;
    }
    let left = read_left().await;
    let now = now_ms();
    let mut state = STATE.lock().unwrap();
    if state.until <= now {
        let reset = left
            .iter()
            .filter(|(remaining, _, reset)| *remaining == 0 && *reset > now)
            .map(|(_, _, reset)| *reset)
            .max();
        state.until = match reset {
            Some(reset) => {
                state.unsaid = 0;
                reset
            }
            // The limit on what comes too fast names no time: GitHub asks for a minute at least,
            // and longer each time it is met again.
            None => {
                state.unsaid = match now < state.until + 30 * MINUTE_MS {
                    true => state.unsaid + 1,
                    false => 0,
                };
                now + (MINUTE_MS << state.unsaid.min(4))
            }
        };
    }
    drop(state);
    reached().unwrap_or_else(|| title(now))
}

/// What is left of REST and GraphQL: `(remaining, limit, reset in ms)` each.
async fn read_left() -> Vec<(u64, u64, u64)> {
    let args = ["api", "rate_limit", "--hostname", "github.com"];
    let Ok((true, stdout, _)) = super::run_gh(&args).await else {
        return Vec::new();
    };
    let said: Value = serde_json::from_str(&stdout).unwrap_or_default();
    ["core", "graphql"]
        .iter()
        .filter_map(|which| {
            let of = &said["resources"][which];
            Some((
                of["remaining"].as_u64()?,
                of["limit"].as_u64()?.max(1),
                of["reset"].as_u64()? * 1000,
            ))
        })
        .collect()
}

/// From the sweep: tells the user once that the limit is reached and when it is over.
pub(crate) fn check(daemon: &Arc<Daemon>) {
    resume(daemon);
    let now = now_ms();
    let (mut tell, mut over) = (None, None);
    {
        let mut state = STATE.lock().unwrap();
        let limited = state.until > now;
        if let Some(told) = state.told.filter(|told| *told <= now) {
            state.told = None;
            over = Some(told);
        }
        if limited && state.told.is_none() && (state.told_at == 0 || now >= state.told_at + HOUR_MS)
        {
            state.told = Some(state.until);
            state.told_at = now;
            tell = Some(state.until);
        }
    }
    if let Some(until) = over {
        let _ = daemon.emit(
            "forge.limit_over",
            json!({"forge": "github", "until": until}),
        );
    }
    if let Some(until) = tell {
        eprintln!("flottille daemon: {}: forge reads wait", title(until));
        let _ = daemon.emit(
            "forge.limited",
            json!({"forge": "github", "until": until, "title": title(until)}),
        );
    }
}

/// The notice the centre still shows from before the daemon started: the limit it said still
/// holds, or is over.
fn resume(daemon: &Daemon) {
    if std::mem::replace(&mut STATE.lock().unwrap().resumed, true) {
        return;
    }
    let sources = daemon
        .read(|store| store.unresolved_notifications("limit"))
        .unwrap_or_default();
    for until in sources
        .iter()
        .filter_map(|source| source.strip_prefix(SOURCE)?.parse::<u64>().ok())
    {
        if until <= now_ms() {
            let _ = daemon.emit(
                "forge.limit_over",
                json!({"forge": "github", "until": until}),
            );
            continue;
        }
        let mut state = STATE.lock().unwrap();
        state.until = until;
        state.told = Some(until);
        state.told_at = now_ms();
    }
}

/// `daemon.status`'s `github`: what was asked of it in this hour of the clock and in the last
/// day, by whom,
/// how much of it was free, and the limit.
pub(crate) fn status() -> Value {
    let now = now_ms();
    let state = STATE.lock().unwrap();
    // By the clock's hours, the one running the last.
    let of = |hours: u64| {
        let mut by: BTreeMap<&str, Count> = BTreeMap::new();
        for (_, counts) in state
            .hours
            .iter()
            .filter(|(at, _)| *at + hours > now / HOUR_MS)
        {
            for (who, count) in counts {
                let sum = by.entry(who).or_default();
                sum.asked += count.asked;
                sum.unchanged += count.unchanged;
            }
        }
        let said = |count: &Count| json!({"asked": count.asked, "unchanged": count.unchanged});
        let mut all = Count::default();
        for count in by.values() {
            all.asked += count.asked;
            all.unchanged += count.unchanged;
        }
        let mut whole = said(&all);
        whole["by"] = by
            .iter()
            .map(|(who, c)| (who.to_string(), said(c)))
            .collect();
        whole
    };
    json!({
        "hour": of(1),
        "day": of(24),
        "left": state.left.filter(|(_, reset)| *reset > now).map(|(share, _)| share),
        "limited_until": Some(state.until).filter(|until| *until > now),
        "limit": Some(state.until).filter(|until| *until > now).map(title),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_limit_is_known_from_what_gh_says_of_it_and_from_nothing_else() {
        for said in [
            "gh: API rate limit exceeded for user ID 1. (HTTP 403)",
            "GraphQL: API rate limit already exceeded for user ID 1.",
            "You have exceeded a secondary rate limit. (HTTP 403)",
            "gh: Too Many Requests (HTTP 429)",
        ] {
            assert!(says_limit(said), "{said}");
        }
        for other in [
            "gh: Resource not accessible (HTTP 403)",
            "HTTP 502: Bad Gateway",
            "gh: HTTP 304",
        ] {
            assert!(!says_limit(other), "{other}");
        }
    }
}
