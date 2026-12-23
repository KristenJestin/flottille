//! What the daemon asks of GitHub, and the limit GitHub sets on it (`docs/forges.md`, "GitHub's
//! limit"). Every call of `gh` goes through here, counted by who asked. While the limit is
//! reached nothing is asked; near it, the daemon's own reads that GitHub counts wait, the free
//! ones going on. Whatever waits is said, by one notice.
//!
//! What is left is what GitHub's own answers say (`X-RateLimit-*`, of the conditional requests):
//! it keeps several counts of its REST API for one account, of which `gh api rate_limit` says one
//! alone. That command, which is free, says GraphQL's, whose answers `gh pr` shows no header of.

use std::collections::{BTreeMap, VecDeque};
use std::future::Future;
use std::sync::Arc;

use flottille_core::store::now_ms;
use serde_json::{Value, json};

use crate::daemon::Daemon;
use crate::locks::Lock;

const MINUTE_MS: u64 = 60_000;
const HOUR_MS: u64 = 60 * MINUTE_MS;
/// How often what is left of GraphQL is read, while something is asked.
const LEFT_EVERY_MS: u64 = 5 * MINUTE_MS;
/// And after this many calls of what was done between two dates, which asks many at once.
const LEFT_EVERY_CALLS: u32 = 50;
/// Under this share left, a thing that moved is read again by the daemon every `SLOW_MS` at most.
const LOW: f64 = 0.25;
const SLOW_MS: u64 = 4 * MINUTE_MS;
/// Under this share left, the daemon's own reads that count wait for the reset: the rest is for
/// the agents and the user.
const LAST: f64 = 0.05;
/// How every sentence of the limit starts, by which it is known from any other failure.
const SAID: &str = "GitHub's limit is ";
/// What a read of the daemon that comes too soon near the limit is answered.
const SLOWED: &str = "GitHub's limit is near: it is read again a few minutes after the last time";
/// What the notice's `source` starts with, when it was first shown after it.
pub(crate) const SOURCE: &str = "limit:github:";

#[derive(Clone, Copy, Default)]
struct Count {
    asked: u64,
    /// Those GitHub answered "not modified": they do not count against its limit.
    unchanged: u64,
}

/// The notice of the limit: one row of the notification centre, said again when what it says
/// changes and when it comes back within the hour.
struct Notice {
    /// When it was first shown: its row's name.
    since: u64,
    title: String,
    until: u64,
    /// Whether it is shown as going on, and since when it is so or not.
    open: bool,
    at: u64,
}

#[derive(Default)]
struct State {
    /// Each hour's counts by who asked, the newest last, a day of them.
    hours: VecDeque<(u64, BTreeMap<&'static str, Count>)>,
    /// Until when GitHub refuses; 0 when it does not.
    until: u64,
    /// The limits in a row GitHub gave no reset for: each waits twice as long.
    unsaid: u32,
    /// What is left, as a share, of each count GitHub keeps: by what it is of and the minute it is
    /// whole again (the resets it says of one move by a second), with that time.
    left: BTreeMap<(String, u64), (f64, u64)>,
    left_at: u64,
    /// The calls of `done` since.
    left_since: u32,
    /// Whether a read of the daemon waits because little is left.
    held: bool,
    notice: Option<Notice>,
    /// The notice left by the daemon before was looked for.
    resumed: bool,
    /// GitHub answered since the daemon started: a notice left from before may be over.
    answered: bool,
}

static STATE: std::sync::LazyLock<Lock<State>> =
    std::sync::LazyLock::new(|| Lock::named("GITHUB", State::default()));

impl State {
    /// The smallest share left, and when it is whole again.
    fn share(&self) -> Option<(f64, u64)> {
        let now = now_ms();
        self.left
            .values()
            .filter(|(_, reset)| *reset > now)
            .copied()
            .min_by(|a, b| a.0.total_cmp(&b.0))
    }

    /// Whether what is left is to be read again now.
    fn looks(&mut self, now: u64) -> bool {
        // The first comes after a while: a daemon that asks little asks nothing more.
        let first = self.left_at == 0;
        let many = self.left_since >= LEFT_EVERY_CALLS;
        if !first && !many && now < self.left_at + LEFT_EVERY_MS {
            return false;
        }
        self.left_at = now;
        if first && !many {
            return false;
        }
        self.left_since = 0;
        true
    }

    fn low(&self) -> Option<u64> {
        self.share()
            .filter(|(share, _)| *share < LAST)
            .map(|(_, reset)| reset)
    }

    /// What waits now, as it is said, and until when.
    fn waiting(&self) -> Option<(String, u64)> {
        if self.until > now_ms() {
            return Some((title("reached until", self.until), self.until));
        }
        let until = self.low().filter(|_| self.held)?;
        Some((title("nearly reached: some reads wait until", until), until))
    }

    fn saw(&mut self, of: &str, remaining: u64, limit: u64, reset: u64) {
        let now = now_ms();
        self.left.retain(|_, (_, reset)| *reset > now);
        if reset > now {
            let share = remaining as f64 / limit.max(1) as f64;
            self.left
                .insert((of.to_owned(), reset / MINUTE_MS), (share, reset));
        }
    }
}

fn title(how: &str, until: u64) -> String {
    // The minute after the reset's own: at the time said, it is over.
    let minute = flottille_core::notification_settings::local_time(until + MINUTE_MS - 1).minute;
    format!("{SAID}{how} {:02}:{:02}", minute / 60, minute % 60)
}

tokio::task_local! {
    static WHO: (&'static str, bool);
}

/// Counts what `work` asks of GitHub as `who`'s. `own`, it is the daemon's own reading, which
/// waits near the limit; else someone asked for it.
pub(crate) async fn counted<F: Future>(who: &'static str, own: bool, work: F) -> F::Output {
    WHO.scope((who, own), work).await
}

/// Who asks: whom [`counted`] names, else an agent's tool, else the rest (the window, the
/// settings).
fn who() -> &'static str {
    WHO.try_with(|(who, _)| *who)
        .unwrap_or(match crate::reads::Reads::counted() {
            true => "tools",
            false => "other",
        })
}

fn own() -> bool {
    WHO.try_with(|(_, own)| *own).unwrap_or(false)
}

/// One call of `gh` is made now.
pub(super) fn asked() {
    let who = who();
    let mut state = STATE.lock().unwrap();
    let hour = now_ms() / HOUR_MS;
    if state.hours.back().is_none_or(|(at, _)| *at != hour) {
        state.hours.push_back((hour, BTreeMap::new()));
        state.hours.retain(|(at, _)| *at + 24 > hour);
    }
    let (_, counts) = state.hours.back_mut().expect("the hour just added");
    counts.entry(who).or_default().asked += 1;
    if who == "done" {
        state.left_since += 1;
    }
}

/// The call just made was answered "not modified".
pub(super) fn unchanged() {
    let who = who();
    if let Some((_, counts)) = STATE.lock().unwrap().hours.back_mut() {
        counts.entry(who).or_default().unchanged += 1;
    }
}

/// GitHub answered a call.
pub(super) fn answered() {
    STATE.lock().unwrap().answered = true;
}

/// Reads what is left of GraphQL from time to time, along with the daemon's own reads: no timer
/// of its own, so that nothing is asked while they ask nothing.
pub(super) async fn look() {
    if !own() {
        return;
    }
    {
        let (now, mut state) = (now_ms(), STATE.lock().unwrap());
        if !state.looks(now) {
            return;
        }
    }
    read_left().await;
}

/// What the head of an answer of GitHub says of what is left.
pub(super) fn heard(head: &str) {
    let number = |name: &str| header(head, name)?.parse::<u64>().ok();
    if let (Some(of), Some(remaining), Some(limit), Some(reset)) = (
        header(head, "x-ratelimit-resource"),
        number("x-ratelimit-remaining"),
        number("x-ratelimit-limit"),
        number("x-ratelimit-reset"),
    ) {
        let mut state = STATE.lock().unwrap();
        state.saw(of, remaining, limit, reset * 1000);
    }
}

/// A header of an answer, by its name in lower case.
pub(super) fn header<'a>(head: &'a str, name: &str) -> Option<&'a str> {
    head.lines().find_map(|line| {
        let (key, value) = line.split_once(':')?;
        key.eq_ignore_ascii_case(name).then(|| value.trim())
    })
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
            title("reached until", until)
        )
    })
}

/// Why a read of the daemon that GitHub counts waits: little is left. What is said of it starts
/// then.
pub(super) fn holds() -> Option<String> {
    if !own() {
        return None;
    }
    let mut state = STATE.lock().unwrap();
    let until = state.low()?;
    state.held = true;
    Some(title("nearly reached: some reads wait until", until))
}

/// Whether so little is left that the daemon's own reads that count wait.
pub(super) fn low() -> bool {
    own() && STATE.lock().unwrap().low().is_some()
}

/// Why the daemon does not read again yet a thing it read at `read_at`: a quarter is left.
pub(super) fn slows(read_at: u64) -> Option<String> {
    let slow = own() && now_ms() < read_at + SLOW_MS;
    let share = STATE.lock().unwrap().share();
    (slow && share.is_some_and(|(share, _)| share < LOW)).then(|| SLOWED.to_owned())
}

/// Whether `why` says that a read waits for GitHub's limit: it did not fail, it is made later.
pub(crate) fn waits(why: &str) -> bool {
    why.starts_with(SAID)
}

/// Whether `why` is that of a read put off a few minutes, which nobody needs to be told.
pub(crate) fn is_slowed(why: &str) -> bool {
    why == SLOWED
}

/// Whether a failed `gh` said that GitHub's limit is reached: the hour's, or the one on what
/// comes too fast.
pub(super) fn says_limit(stderr: &str) -> bool {
    let said = stderr.to_ascii_lowercase();
    said.contains("rate limit") && said.contains("exceeded") || said.contains("http 429")
}

/// GitHub just refused a call for its limit, saying `stderr`: until `said` when its answer says a
/// time, else until what is left says; the sentence is given.
pub(super) async fn refused(said: Option<u64>, stderr: &str) -> String {
    if said.is_none() {
        read_left().await;
    }
    {
        let now = now_ms();
        let mut state = STATE.lock().unwrap();
        let fast = stderr.to_ascii_lowercase().contains("secondary");
        // Of the hour's limit, the count that is out, else the one nearest to it.
        let out = match fast {
            true => None,
            false => state.share().filter(|(share, _)| *share < LAST),
        };
        let until = match said.or(out.map(|(_, reset)| reset)) {
            Some(until) => {
                state.unsaid = 0;
                until
            }
            // No time is said: GitHub asks for a minute at least, and longer each time it is met
            // again. Those refused together met it once.
            None if state.until > now => state.until,
            None => {
                state.unsaid = match state.until > 0 && now < state.until + 30 * MINUTE_MS {
                    true => state.unsaid + 1,
                    false => 0,
                };
                now + (MINUTE_MS << state.unsaid.min(4))
            }
        };
        // A longer one met meanwhile holds.
        state.until = state.until.max(until);
    }
    reached().unwrap_or_else(|| title("reached until", now_ms()))
}

/// Reads what is left of GraphQL, and of the count of REST that `gh api rate_limit` says.
async fn read_left() {
    let args = ["api", "rate_limit", "--hostname", "github.com"];
    let Ok((true, stdout, _)) = super::run_gh(&args).await else {
        return;
    };
    let said: Value = serde_json::from_str(&stdout).unwrap_or_default();
    let mut state = STATE.lock().unwrap();
    for which in ["core", "graphql"] {
        let of = &said["resources"][which];
        if let (Some(remaining), Some(limit), Some(reset)) = (
            of["remaining"].as_u64(),
            of["limit"].as_u64(),
            of["reset"].as_u64(),
        ) {
            state.saw(which, remaining, limit, reset * 1000);
        }
    }
}

/// Another account is signed in: GitHub counts by account, so nothing known of the limit holds.
/// What was asked is still what was asked.
pub(super) fn another_account() {
    let mut state = STATE.lock().unwrap();
    state.until = 0;
    state.unsaid = 0;
    state.left.clear();
    state.left_at = 0;
    state.held = false;
}

/// From the sweep: the notice says what waits and until when, for as long as it does, and that it
/// is over once nothing waits.
pub(crate) fn check(daemon: &Arc<Daemon>) {
    resume(daemon);
    let now = now_ms();
    let said = {
        let mut state = STATE.lock().unwrap();
        let waiting = state.waiting();
        let answered = state.answered;
        if waiting.is_none() {
            state.held = false;
        }
        match (waiting, &mut state.notice) {
            (Some((title, until)), Some(notice)) if notice.open || now < notice.at + HOUR_MS => {
                // The resets GitHub says of one count move by a second: no news.
                let how = |title: &str| title.split(" until ").next().map(str::to_owned);
                let same = notice.open
                    && how(&notice.title) == how(&title)
                    && notice.until.abs_diff(until) < 2 * MINUTE_MS;
                (!same).then(|| {
                    notice.title = title;
                    notice.until = until;
                    notice.open = true;
                    notice.at = now;
                    ("forge.limited", said_of(notice))
                })
            }
            (Some((title, until)), notice) => {
                let shown = Notice {
                    since: now,
                    title,
                    until,
                    open: true,
                    at: now,
                };
                let said = said_of(&shown);
                *notice = Some(shown);
                Some(("forge.limited", said))
            }
            // One left from before the daemon started is over once GitHub answers, or in time.
            (None, Some(notice))
                if notice.open
                    && (!notice.title.is_empty() || answered || now >= notice.at + HOUR_MS) =>
            {
                notice.open = false;
                notice.at = now;
                Some(("forge.limit_over", said_of(notice)))
            }
            _ => None,
        }
    };
    if let Some((event, data)) = said {
        if let Some(title) = data["title"].as_str().filter(|_| event == "forge.limited") {
            eprintln!("flottille daemon: {title}");
        }
        let _ = daemon.emit(event, data);
    }
}

fn said_of(notice: &Notice) -> Value {
    json!({"forge": "github", "since": notice.since, "until": notice.until,
        "title": notice.title})
}

/// The notice the centre still shows from before the daemon started goes on as this daemon's.
fn resume(daemon: &Daemon) {
    if std::mem::replace(&mut STATE.lock().unwrap().resumed, true) {
        return;
    }
    let since = daemon
        .read(|store| store.unresolved_notifications("limit"))
        .unwrap_or_default()
        .iter()
        .filter_map(|source| source.strip_prefix(SOURCE)?.parse::<u64>().ok())
        .max();
    if let Some(since) = since {
        STATE.lock().unwrap().notice = Some(Notice {
            since,
            title: String::new(),
            until: 0,
            open: true,
            at: now_ms(),
        });
    }
}

/// `daemon.status`'s `github`: what was asked of it in this hour of the clock and in the last
/// day, by whom, how much of it was free, and the limit.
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
    let waiting = state.waiting();
    json!({
        "hour": of(1),
        "day": of(24),
        "left": state.share().map(|(share, _)| share),
        "limited_until": waiting.as_ref().map(|(_, until)| *until),
        "limit": waiting.map(|(title, _)| title),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_left_is_read_again_after_many_calls_of_what_was_done() {
        let mut state = State::default();
        assert!(!state.looks(1_000), "the first comes after a while");
        state.left_since = LEFT_EVERY_CALLS - 1;
        assert!(!state.looks(2_000));
        state.left_since = LEFT_EVERY_CALLS;
        assert!(state.looks(3_000));
        assert!(!state.looks(4_000), "counted anew");
        assert!(state.looks(3_000 + LEFT_EVERY_MS));
    }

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
