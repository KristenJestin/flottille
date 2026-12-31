//! What a usage limit says to the user (`docs/design.md` §5.9): the bar over the composer, the row
//! of a session or of a bot, the line of an account several of them wait on, and the moment kept in
//! the conversation. One rule and the same words for every client, each giving its own clock. What the
//! bar says and when is [`crate::limit_bar`]'s.

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::message_times::{Moment, clock, day_and_month, weekday};

/// What the bar, the state and the conversation lead with.
pub const REACHED: &str = "Usage limit reached";
/// Said in place of [`REACHED`] of a refusal that is no limit of the account's.
pub const REFUSED: &str = "Refused by its provider";
/// The bar for a moment, once the limit is over: at its reset, or before.
pub const RESET: &str = "The limit has reset";
pub const LIFTED: &str = "Limit lifted early";
/// What follows them while the session goes on by itself.
pub const RESUMING: &str = "resuming";
/// While a try runs.
pub const TRYING: &str = "trying…";
/// The bar's buttons.
pub const DONT_RESUME: &str = "Don't resume";
pub const RESUME: &str = "Resume at the reset";
pub const TRY_NOW: &str = "Try now";
/// What a refusal of another account or provider says.
pub const NOT_CONTINUED: &str = "Not continued there";
pub const WAITING_UNREAD: &str = "What waits was not read";
/// What leads the toast of a choice, or of a try, the daemon refused.
pub const NOT_CHOSEN: &str = "The resume at the reset was not changed";
pub const NOT_TRIED: &str = "Not tried";
/// Under a message of the user's the provider refused.
pub const MESSAGE_WAITS: &str = "Waits for the reset";
const UNKNOWN: &str = "reset time unknown";

/// The clock a client reads: the time now, how far east of UTC it is at an instant, in seconds, and
/// whether it counts its hours by twelve.
#[derive(Clone, Copy)]
pub struct Clock<'a> {
    pub now: u64,
    pub offset: &'a dyn Fn(u64) -> i64,
    pub twelve: bool,
}

impl Clock<'_> {
    fn moment(&self, ms: u64) -> Moment {
        Moment {
            ms,
            offset: (self.offset)(ms),
        }
    }

    /// The time of day at `at`: `13:00`.
    pub fn hour(&self, at: u64) -> String {
        clock(self.moment(at), self.twelve)
    }

    /// When a limit resets, its date whole when it is not today: `at 13:00`, `tomorrow 13:00`,
    /// `Sunday 27 December, 13:00`.
    pub fn when(&self, at: u64) -> String {
        self.dated(at, false)
    }

    /// The same where there is little room: `Sun 27 Dec, 13:00`.
    pub fn when_short(&self, at: u64) -> String {
        self.dated(at, true)
    }

    /// The same where there is less still: its hour within a day, its weekday within a week
    /// (`Sun`), else its date (`27 Dec`).
    pub fn when_brief(&self, at: u64) -> String {
        const DAY: u64 = 24 * 3_600_000;
        let day = self.moment(at).day();
        if at < self.now + DAY {
            return self.hour(at);
        }
        if day - self.moment(self.now).day() < 7 {
            return weekday(day)[..3].to_owned();
        }
        let (of_month, month) = day_and_month(day);
        format!("{of_month} {}", &month[..3])
    }

    /// The day whole whatever the day: what is stored, and read any day after.
    pub fn whole(&self, at: u64) -> String {
        self.day(at, false)
    }

    fn day(&self, at: u64, short: bool) -> String {
        let day = self.moment(at).day();
        let (of_month, month) = day_and_month(day);
        let cut = |name: &'static str| if short { &name[..3] } else { name };
        let weekday = cut(weekday(day));
        format!("{weekday} {of_month} {}, {}", cut(month), self.hour(at))
    }

    fn dated(&self, at: u64, short: bool) -> String {
        match self.moment(at).day() - self.moment(self.now).day() {
            0 => format!("at {}", self.hour(at)),
            1 => format!("tomorrow {}", self.hour(at)),
            _ => self.day(at, short),
        }
    }
}

/// The longest sentence of a provider's that is kept.
const SENTENCE_LIMIT: usize = 160;

/// What a provider's words for a limit tell the user to do, when they say no reset to wait for
/// (`Your org is out of usage · add funds to continue`). `None` for words that say a reset, read or
/// not, and for those that only say the limit is reached.
pub fn sentence(words: &str) -> Option<String> {
    let words = words.trim();
    let bare = ["You've hit your", "You've reached your"]
        .iter()
        .any(|start| words.starts_with(start))
        && words
            .split_once("limit")
            .is_none_or(|(_, after)| !after.contains(char::is_alphanumeric));
    (!words.is_empty() && !bare && !words.contains("resets "))
        .then(|| words.chars().take(SENTENCE_LIMIT).collect())
}

/// A session's or a bot's wait for its account's usage limit to be over (`quota`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Wait {
    /// When it resets; `None` when it is not known.
    pub reset_at: Option<u64>,
    /// It goes on by itself then.
    pub resume: bool,
    /// When its provider said it last.
    pub limited_at: u64,
    /// With no known reset, what its provider says to do ([`sentence`]).
    pub sentence: Option<String>,
    /// The limit by its name (`Weekly`, `5-hour`, `Opus`), when it is known.
    pub limit: Option<String>,
    /// The account it is of (`Claude`, `Claude · work`), when the daemon says it.
    pub account: Option<String>,
    /// When its last try was refused, once there was one.
    pub tried_at: Option<u64>,
    /// Refused alone, by no limit of its account's: when it tries again.
    pub again_at: Option<u64>,
    /// How many things came for it meanwhile, the user's own messages aside.
    pub waiting: u64,
    /// Its machine takes a try (`agent.quota_try`): one of before 0.7.7, which counts nothing that
    /// waits, knows none.
    #[serde(default)]
    pub tries: bool,
    /// It is a bot's, whose settings have another account to offer.
    #[serde(default)]
    pub other_accounts: bool,
    /// Where it is about to go on, while its new session is prepared.
    #[serde(default)]
    pub continuing: Option<String>,
    /// Where it may run, as its line says it ([`Wait::of_line`]).
    #[serde(default)]
    pub places: Vec<Room>,
}

/// An account or a provider a session may run on (`places` of its line): how much of it is used, and
/// whether the session may go there.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Room {
    pub provider: String,
    /// Empty for a provider that has one.
    pub account: String,
    /// `Claude · home`, `Codex`.
    pub title: String,
    /// In percent, of its most used window; `None` until a session on it said it.
    pub used: Option<u64>,
    /// The session runs there.
    pub runs: bool,
    /// The session goes there with its next turn.
    pub next: bool,
    /// Why it does not go there yet: `not signed in`, `not ready`, `removed`.
    #[serde(default)]
    pub waits: Option<String>,
    pub continues: bool,
}

impl Room {
    /// The places of the session of `line`, the one it is on first: empty while there is no choice,
    /// and for a machine of before, which says none.
    pub fn list(line: &Value) -> Vec<Room> {
        let places = line["places"].as_array().into_iter().flatten();
        let text = |place: &Value, key: &str| text_of(&place[key]).unwrap_or_default();
        places
            .map(|place| Room {
                provider: text(place, "provider"),
                account: text(place, "account"),
                title: text(place, "title"),
                used: place["used"].as_u64().map(|used| used.min(100)),
                runs: place["runs"] == true,
                next: place["next"] == true,
                waits: text_of(&place["waits"]),
                continues: place["continues"] == true,
            })
            .collect()
    }

    /// The menu's entry, and what it says under it: `Continue on Claude · home`, `38% used`; for a
    /// session that does not wait, `With its next turn · 38% used`. `Stay on Claude` for the one it
    /// is on, which gives a change up.
    pub fn entry(&self, waits: bool) -> (String, String) {
        if self.runs {
            return (format!("Stay on {}", self.title), self.used_whole());
        }
        let when = if waits { "" } else { "With its next turn · " };
        (
            format!("Continue on {}", self.title),
            format!("{when}{}", self.used_whole()),
        )
    }

    fn used_whole(&self) -> String {
        match self.used {
            Some(used) => format!("{used}% used"),
            None => "usage not known yet".to_owned(),
        }
    }

    /// How much of it is used, as its line says it.
    pub fn used_said(&self) -> String {
        match (&self.waits, self.used) {
            (Some(why), _) => why.clone(),
            (None, Some(used)) => format!("{used}%"),
            (None, None) => "not known yet".to_owned(),
        }
    }
}

/// Where the session of `places` runs, as its page says it: `Claude · work`, and once the user chose
/// another, `Claude · home with its next turn`, or `Claude · home · not signed in` while it cannot go
/// there. `None` while there is no choice.
pub fn runs_said(places: &[Room]) -> Option<String> {
    let of = |is: fn(&Room) -> bool| places.iter().find(|place| is(place));
    let next = of(|place| place.next).map(|next| match &next.waits {
        Some(why) => format!("{} · {why}", next.title),
        None => format!("{} with its next turn", next.title),
    });
    next.or_else(|| of(|place| place.runs).map(|runs| runs.title.clone()))
}

/// What the conversation says as its session's account or provider changed.
pub fn changed_said(data: &Value) -> String {
    let on = text_of(&data["on"]).unwrap_or_default();
    format!("Continues on {on}")
}

/// What the conversation says of a compaction no longer needed (`given_up` of
/// `agent.compaction_failed`): `You stayed on Claude`.
pub fn given_up_said(data: &Value) -> String {
    crate::listens::capitalised(data["reason"].as_str().unwrap_or_default())
}

/// One of the things that wait for a session or a bot at its limit (`agent.waiting`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Waiting {
    pub id: String,
    /// Who or what it is from: `Ada`, `Command`, `Request`.
    pub who: String,
    pub said: String,
    pub at: u64,
}

impl Waiting {
    pub fn list(answer: &Value) -> Vec<Waiting> {
        let things = answer["waiting"].as_array().into_iter().flatten();
        things.map(Waiting::of).collect()
    }

    fn of(thing: &Value) -> Waiting {
        let body = thing["text"].as_str().unwrap_or_default();
        let line = |text: &str| -> String {
            let line = text.lines().find(|line| !line.trim().is_empty());
            line.unwrap_or_default().trim().to_owned()
        };
        let (who, said) = match thing["kind"].as_str().unwrap_or_default() {
            "session" => match crate::words::session_said(body) {
                Some((who, text)) => (who.to_owned(), line(text)),
                None => ("Message".to_owned(), line(body)),
            },
            "subscription" => ("News".to_owned(), crate::words::woken_by(body)),
            "command-ended" => ("Command".to_owned(), line(body)),
            "approval" => ("Request".to_owned(), line(body)),
            "turn-ended" => ("Session".to_owned(), line(body)),
            kind if kind.starts_with("child-") => ("Agent".to_owned(), line(body)),
            _ => ("Flottille".to_owned(), line(body)),
        };
        Waiting {
            id: text_of(&thing["id"]).unwrap_or_default(),
            who,
            said,
            at: thing["at"].as_u64().unwrap_or(0),
        }
    }

    /// When it came, where there is little room: `11:04`, `Sat 26 Dec, 11:04`.
    pub fn when(&self, clock: &Clock) -> String {
        let when = clock.when_short(self.at);
        when.strip_prefix("at ").unwrap_or(&when).to_owned()
    }
}

fn text_of(value: &Value) -> Option<String> {
    value.as_str().map(str::to_owned)
}

impl Wait {
    /// `None` for what does not wait.
    pub fn of(quota: &Value) -> Option<Wait> {
        quota.is_object().then(|| Wait {
            reset_at: quota["reset_at"].as_u64(),
            resume: quota["resume"] == true,
            limited_at: quota["limited_at"].as_u64().unwrap_or(0),
            sentence: text_of(&quota["sentence"]),
            limit: text_of(&quota["limit"]),
            account: text_of(&quota["account"]),
            tried_at: quota["tried_at"].as_u64(),
            again_at: quota["again_at"].as_u64(),
            waiting: quota["waiting"].as_u64().unwrap_or(0),
            tries: quota["waiting"].is_u64(),
            other_accounts: quota["other_accounts"] == true,
            continuing: text_of(&quota["continuing"]),
            places: Vec::new(),
        })
    }

    /// The wait of the session of `line`, with where it may run.
    pub fn of_line(line: &Value) -> Option<Wait> {
        Wait::of(&line["quota"]).map(|wait| Wait {
            places: Room::list(line),
            ..wait
        })
    }

    /// What happened: a limit reached, or a refusal that passes.
    pub fn title(&self) -> &'static str {
        match self.again_at {
            Some(_) => REFUSED,
            None => REACHED,
        }
    }

    /// What follows it: `Weekly · resumes Sunday 27 December, 13:00`, `resets` in place of
    /// `resumes` when it does not go on by itself, `Weekly · reset time unknown`.
    pub fn detail(&self, clock: &Clock) -> String {
        let when = match (self.again_at, self.reset_at) {
            (Some(at), _) => format!("tries again {}", clock.when(at)),
            (None, Some(at)) => format!("{} {}", self.verb(), clock.when(at)),
            (None, None) => match (self.tried_at, &self.sentence) {
                (Some(at), None) => format!("still reached {}", clock.when(at)),
                (Some(at), Some(says)) => format!("still reached {} · {says}", clock.when(at)),
                (None, _) => self.unknown().to_owned(),
            },
        };
        self.named(when)
    }

    /// What is said in place of a reset nobody knows.
    fn unknown(&self) -> &str {
        self.sentence.as_deref().unwrap_or(UNKNOWN)
    }

    /// The detail while a try runs.
    pub fn trying(&self) -> String {
        self.named(TRYING.to_owned())
    }

    /// The detail while its new session is prepared `there`.
    pub fn going_on(&self, there: &str) -> String {
        self.named(format!("continuing on {there}…"))
    }

    fn named(&self, when: String) -> String {
        match &self.limit {
            Some(limit) => format!("{limit} · {when}"),
            None => when,
        }
    }

    fn verb(&self) -> &'static str {
        if self.resume { "resumes" } else { "resets" }
    }

    /// The whole of it, for a state's words: `Usage limit reached · Weekly · resumes tomorrow
    /// 13:00`.
    pub fn said(&self, clock: &Clock) -> String {
        format!("{} · {}", self.title(), self.detail(clock))
    }

    /// Its row's line, the day short: `resumes Sun 27 Dec, 13:00`, `limited until 13:00`.
    pub fn row(&self, clock: &Clock) -> String {
        match (self.again_at, self.reset_at) {
            (Some(at), _) => format!("tries again {}", clock.when_short(at)),
            (None, Some(at)) if self.resume => format!("resumes {}", clock.when_short(at)),
            (None, Some(at)) => {
                let when = clock.when_short(at);
                format!(
                    "limited until {}",
                    when.strip_prefix("at ").unwrap_or(&when)
                )
            }
            (None, None) => self.unknown().to_owned(),
        }
    }

    /// `3 things wait for it`, `1 thing waits for Ada`; `None` when nothing does.
    pub fn waiting_said(&self, whom: &str) -> Option<String> {
        match self.waiting {
            0 => None,
            1 => Some(format!("1 thing waits for {whom}")),
            n => Some(format!("{n} things wait for {whom}")),
        }
    }
}

/// How much of a limit is used from which it is said to be near, in percent.
pub const NEAR_PERCENT: u64 = 90;

/// A limit near, not reached (`limit_near` of a session): one quiet line, once, that can be closed.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Near {
    pub limit: Option<String>,
    pub used: u64,
    pub reset_at: Option<u64>,
    pub account: String,
}

impl Near {
    pub fn of(near: &Value) -> Option<Near> {
        Some(Near {
            used: near["used"].as_u64()?,
            limit: text_of(&near["limit"]),
            reset_at: near["reset_at"].as_u64(),
            account: text_of(&near["account"]).unwrap_or_default(),
        })
    }

    /// `92% of the weekly limit used`.
    pub fn title(&self) -> String {
        format!("{}% of the {} used", self.used, limit_words(&self.limit))
    }

    pub fn detail(&self, clock: &Clock) -> String {
        self.reset_at
            .map(|at| format!("resets {}", clock.when(at)))
            .unwrap_or_default()
    }

    /// What its line is closed under and with, at `now`: this limit of this account until its reset,
    /// or for a while when that is not known. Another account may have the same name on another
    /// machine: its reset is another.
    pub fn closing(&self, now: u64) -> (String, u64) {
        let limit = self.limit.as_deref().unwrap_or("usage");
        let reset = self.reset_at.unwrap_or(0) / HOUR_MS;
        let key = format!("{}:{limit}:{reset}", self.account);
        (key, self.reset_at.unwrap_or(now))
    }

    /// Whether one of `closed`, each a [`Near::closing`], closed it.
    pub fn is_closed<'a>(
        &self,
        closed: impl IntoIterator<Item = (&'a String, &'a u64)>,
        now: u64,
    ) -> bool {
        let (mine, _) = self.closing(now);
        let of = |key: &str| key.rsplit_once(':').map(|(of, _)| of.to_owned());
        closed.into_iter().any(|(key, at)| {
            of(key) == of(&mine)
                && match self.reset_at {
                    Some(reset) => reset.abs_diff(*at) <= SAME_RESET_MS,
                    None => key.ends_with(":0") && now.saturating_sub(*at) < CLOSED_MS,
                }
        })
    }
}

const HOUR_MS: u64 = 60 * 60 * 1000;
/// Two readings of one reset are some minutes apart at most.
const SAME_RESET_MS: u64 = 10 * 60 * 1000;
/// How long a line whose reset is not known stays closed.
pub const CLOSED_MS: u64 = 7 * 24 * HOUR_MS;

/// `weekly limit`, `5-hour limit`, `Opus limit`, `usage limit`.
fn limit_words(limit: &Option<String>) -> String {
    match limit.as_deref() {
        None => "usage limit".to_owned(),
        Some("Weekly") => "weekly limit".to_owned(),
        Some(limit) => format!("{limit} limit"),
    }
}

/// One that waits: its wait, and its name when it is a bot.
pub struct Waiter<'a> {
    pub wait: &'a Wait,
    pub bot: Option<&'a str>,
}

/// The line of a limit two or more wait on, said once for them all.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AccountLine {
    /// The same as long as it is of the same limit.
    pub key: String,
    /// `Claude · work · weekly limit`.
    pub title: String,
    /// `6 sessions and Ada resume`, `4 of 7 resume`, `None resumes by itself`.
    pub who: String,
    /// `Sunday 27 December, 13:00`.
    pub when: String,
    /// The accounts and the providers there are, the limited one first: where there is room left.
    pub places: Vec<Room>,
}

/// What tells the limit `wait` is of from another: its account, its name and its reset. `None` for
/// a refusal of one session alone, and for a wait whose account its machine does not say.
pub fn limit_key(wait: &Wait) -> Option<String> {
    let account = wait.account.as_ref().filter(|_| wait.again_at.is_none())?;
    let limit = wait.limit.as_deref().unwrap_or("usage");
    let reset = wait.reset_at.unwrap_or(0);
    Some(format!("{account}:{limit}:{reset}"))
}

/// The lines of the limits two or more of `waiters` wait on, in their order: each of these says no
/// more than its mark.
pub fn account_lines(waiters: &[Waiter], clock: &Clock) -> Vec<AccountLine> {
    let mut groups: Vec<(String, Vec<&Waiter>)> = Vec::new();
    for waiter in waiters {
        let Some(key) = limit_key(waiter.wait) else {
            continue;
        };
        match groups.iter_mut().find(|(known, _)| *known == key) {
            Some((_, group)) => group.push(waiter),
            None => groups.push((key, vec![waiter])),
        }
    }
    groups.retain(|(_, group)| group.len() > 1);
    let lines = groups.into_iter().map(|(key, group)| {
        let wait = group[0].wait;
        let account = wait.account.as_deref().unwrap_or_default();
        let resume = group.iter().filter(|waiter| waiter.wait.resume).count();
        let (who, when) = match wait.reset_at {
            None => (
                format!("{} wait", people(&group)),
                wait.unknown().to_owned(),
            ),
            Some(at) if resume == 0 => (
                "None resumes by itself".to_owned(),
                format!("resets {}", clock.when(at)),
            ),
            Some(at) if resume == group.len() => {
                (format!("{} resume", people(&group)), clock.when(at))
            }
            Some(at) => {
                let verb = if resume == 1 { "resumes" } else { "resume" };
                (
                    format!("{resume} of {} {verb}", group.len()),
                    clock.when(at),
                )
            }
        };
        // A bot says none.
        let places = group.iter().map(|waiter| &waiter.wait.places);
        let places = places.into_iter().find(|places| !places.is_empty());
        AccountLine {
            places: places.cloned().unwrap_or_default(),
            title: format!("{account} · {}", limit_words(&wait.limit)),
            key,
            who,
            when,
        }
    });
    lines.collect()
}

/// Whether one of `lines` says `wait` for all that wait on its limit.
pub fn gathered(lines: &[AccountLine], wait: &Wait) -> bool {
    limit_key(wait).is_some_and(|key| lines.iter().any(|line| line.key == key))
}

/// `6 sessions and Ada`, `2 sessions, Ada and Linus`.
fn people(group: &[&Waiter]) -> String {
    let bots: Vec<&str> = group.iter().filter_map(|waiter| waiter.bot).collect();
    let mut people: Vec<String> = match group.len() - bots.len() {
        0 => Vec::new(),
        1 => vec!["1 session".to_owned()],
        n => vec![format!("{n} sessions")],
    };
    people.extend(bots.into_iter().map(str::to_owned));
    let last = people.pop().unwrap_or_default();
    match people.is_empty() {
        true => last,
        false => format!("{} and {last}", people.join(", ")),
    }
}

/// The line the conversation keeps of a wait: `Usage limit reached · 10:42`, and once it is over
/// how it ended: `resumed Sun 27 Dec, 13:00`, `lifted 12:20`.
pub fn kept(title: &str, at: u64, over: Option<(u64, bool)>, clock: &Clock) -> String {
    // Read long after: the day of each is said against the other's, the first against today.
    let began = clock.when_short(at);
    let mut said = format!("{title} · {}", began.strip_prefix("at ").unwrap_or(&began));
    if let Some((end, resumed)) = over {
        let then = Clock { now: at, ..*clock };
        let when = match then.moment(end).day() == then.moment(at).day() {
            true => clock.hour(end),
            false => {
                // `tomorrow` is no word of the past.
                let far = Clock { now: 0, ..*clock };
                far.when_short(end)
            }
        };
        let how = if resumed { "resumed" } else { "lifted" };
        said.push_str(&format!(" · {how} {when}"));
    }
    said
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::collections::HashMap;

    const HOUR: u64 = HOUR_MS;
    const DAY: u64 = 24 * HOUR;
    /// Wednesday 23 December 2026, 10:42 UTC.
    const NOW: u64 = 1_797_984_000_000 + 10 * HOUR + 42 * 60_000;
    /// Sunday 27 December, 13:00.
    const SUNDAY: u64 = 1_797_984_000_000 + 4 * DAY + 13 * HOUR;

    fn utc() -> Clock<'static> {
        Clock {
            now: NOW,
            offset: &|_| 0,
            twelve: false,
        }
    }

    fn wait(change: Value) -> Wait {
        let mut quota = json!({"reset_at": SUNDAY, "resume": true, "limited_at": NOW,
            "limit": "Weekly", "account": "Claude"});
        for (key, change) in change.as_object().unwrap() {
            quota[key] = change.clone();
        }
        Wait::of(&quota).unwrap()
    }

    #[test]
    fn a_place_chosen_that_cannot_run_says_why_it_waits() {
        let place = |title: &str, runs: bool, waits: Value| {
            json!({"provider": "claude", "account": title, "title": title, "used": null,
                "runs": runs, "next": !runs, "waits": waits, "continues": runs})
        };
        let said = |waits: Value| {
            let line = json!({"places": [place("Claude", true, Value::Null),
                place("Claude · home", false, waits)]});
            runs_said(&Room::list(&line)).unwrap()
        };
        assert_eq!(said(Value::Null), "Claude · home with its next turn");
        assert_eq!(
            said(json!("not signed in")),
            "Claude · home · not signed in"
        );
        assert_eq!(
            given_up_said(&json!({"reason": "you stayed on Claude"})),
            "You stayed on Claude"
        );
    }

    #[test]
    fn a_reset_of_another_day_says_its_whole_date() {
        assert_eq!(utc().when(NOW + HOUR), "at 11:42");
        assert_eq!(utc().when(SUNDAY - 3 * DAY), "tomorrow 13:00");
        assert_eq!(utc().when(SUNDAY), "Sunday 27 December, 13:00");
        assert_eq!(utc().when_short(SUNDAY), "Sun 27 Dec, 13:00");
        assert_eq!(utc().when_brief(NOW + HOUR), "11:42");
        assert_eq!(
            utc().when_brief(NOW + 20 * HOUR),
            utc().hour(NOW + 20 * HOUR)
        );
        assert_eq!(utc().when_brief(SUNDAY), "Sun");
        assert_eq!(utc().when_brief(SUNDAY + 7 * DAY), "3 Jan");
        // Stored, it is read any day after: never `tomorrow`.
        assert_eq!(utc().whole(SUNDAY - 3 * DAY), "Thursday 24 December, 13:00");
        // Midnight is in the reader's zone, and so are the hours.
        let paris = Clock {
            offset: &|_| 3600,
            twelve: true,
            ..utc()
        };
        assert_eq!(
            paris.when(SUNDAY - 4 * DAY + 10 * HOUR),
            "tomorrow 12:00 AM"
        );
    }

    #[test]
    fn the_bar_says_the_limit_and_when_it_goes_on() {
        let said = |change: Value| wait(change).said(&utc());
        assert_eq!(
            said(json!({})),
            "Usage limit reached · Weekly · resumes Sunday 27 December, 13:00"
        );
        assert_eq!(
            said(json!({"resume": false})),
            "Usage limit reached · Weekly · resets Sunday 27 December, 13:00"
        );
        assert_eq!(
            said(json!({"reset_at": null, "limit": null})),
            "Usage limit reached · reset time unknown"
        );
        assert_eq!(
            said(json!({"reset_at": null, "tried_at": NOW})),
            "Usage limit reached · Weekly · still reached at 10:42"
        );
        assert_eq!(
            said(json!({"reset_at": null, "limit": null, "again_at": NOW + 180_000})),
            "Refused by its provider · tries again at 10:45"
        );
        // A daemon of before says neither the limit nor the account.
        let before = Wait::of(&json!({"reset_at": SUNDAY, "resume": true, "limited_at": NOW}));
        assert_eq!(
            before.unwrap().detail(&utc()),
            "resumes Sunday 27 December, 13:00"
        );
        assert_eq!(Wait::of(&Value::Null), None);
    }

    #[test]
    fn a_limit_with_no_reset_to_wait_for_says_what_its_provider_says() {
        let says = "Your org is out of usage · add funds to continue";
        assert_eq!(sentence(says).as_deref(), Some(says));
        assert!(sentence("Your usage allocation has been disabled by your admin").is_some());
        assert!(sentence("You've hit your usage limit. Upgrade to go on.").is_some());
        for bare in [
            "You've hit your limit · resets whenever",
            "You've hit your usage limit.",
            "",
        ] {
            assert_eq!(sentence(bare), None, "{bare}");
        }
        let waits = |change: Value| {
            let mut quota = json!({"reset_at": null, "limit": null, "sentence": says});
            quota["tried_at"] = change;
            wait(quota)
        };
        assert_eq!(
            waits(json!(null)).said(&utc()),
            format!("Usage limit reached · {says}")
        );
        assert_eq!(waits(json!(null)).row(&utc()), says);
        assert_eq!(
            waits(json!(NOW)).detail(&utc()),
            format!("still reached at 10:42 · {says}")
        );
    }

    #[test]
    fn a_line_closed_is_closed_for_its_own_reset() {
        let near = |reset: Value| {
            Near::of(
                &json!({"limit": "Weekly", "used": 92, "reset_at": reset, "account": "Claude"}),
            )
            .unwrap()
        };
        let closed = HashMap::from([near(json!(SUNDAY)).closing(NOW)]);
        assert!(near(json!(SUNDAY)).is_closed(&closed, NOW));
        assert!(
            near(json!(SUNDAY - 120_000)).is_closed(&closed, NOW),
            "read again"
        );
        // Another machine's first account has the same name.
        assert!(!near(json!(SUNDAY + DAY)).is_closed(&closed, NOW));
        assert!(!near(json!(null)).is_closed(&closed, NOW));
        let closed = HashMap::from([near(json!(null)).closing(NOW)]);
        assert!(near(json!(null)).is_closed(&closed, NOW + DAY));
        assert!(!near(json!(null)).is_closed(&closed, NOW + 8 * DAY));
        assert!(!near(json!(SUNDAY)).is_closed(&closed, NOW));
    }

    #[test]
    fn a_row_says_it_short() {
        let row = |change: Value| wait(change).row(&utc());
        assert_eq!(row(json!({})), "resumes Sun 27 Dec, 13:00");
        assert_eq!(
            row(json!({"resume": false})),
            "limited until Sun 27 Dec, 13:00"
        );
        let today = json!({"resume": false, "reset_at": NOW + HOUR});
        assert_eq!(row(today), "limited until 11:42");
        assert_eq!(row(json!({"reset_at": null})), "reset time unknown");
    }

    #[test]
    fn what_waits_is_counted() {
        let said = |n: u64| wait(json!({"waiting": n})).waiting_said("Ada");
        assert_eq!(said(0), None);
        assert_eq!(said(1).unwrap(), "1 thing waits for Ada");
        assert_eq!(said(3).unwrap(), "3 things wait for Ada");
    }

    #[test]
    fn a_limit_near_is_said_with_its_share() {
        let near = Near::of(&json!({"limit": "Weekly", "used": 92, "reset_at": SUNDAY,
            "account": "Claude"}))
        .unwrap();
        assert_eq!(near.title(), "92% of the weekly limit used");
        assert_eq!(near.detail(&utc()), "resets Sunday 27 December, 13:00");
        assert_eq!(Near::of(&Value::Null), None);
    }

    #[test]
    fn several_on_one_account_have_one_line() {
        let (on, off) = (wait(json!({})), wait(json!({"resume": false})));
        let other = wait(json!({"account": "Codex"}));
        let line = |waits: &[(&Wait, Option<&str>)]| {
            let waiters: Vec<Waiter> = waits
                .iter()
                .map(|&(wait, bot)| Waiter { wait, bot })
                .collect();
            account_lines(&waiters, &utc())
        };
        assert!(line(&[(&on, None), (&other, None)]).is_empty());
        let all = line(&[(&on, Some("Ada")), (&on, None), (&other, None), (&on, None)]);
        assert_eq!(all.len(), 1);
        assert_eq!(all[0].title, "Claude · weekly limit");
        assert_eq!(all[0].who, "2 sessions and Ada resume");
        assert_eq!(all[0].when, "Sunday 27 December, 13:00");
        assert_eq!(
            line(&[(&on, None), (&off, None), (&off, None)])[0].who,
            "1 of 3 resumes"
        );
        let none = line(&[(&off, None), (&off, None)]);
        assert_eq!(none[0].who, "None resumes by itself");
        assert_eq!(none[0].when, "resets Sunday 27 December, 13:00");
        let unknown = wait(json!({"reset_at": null}));
        let unknown = line(&[(&unknown, Some("Ada")), (&unknown, Some("Linus"))]);
        assert_eq!(unknown[0].who, "Ada and Linus wait");
        // One refused alone is on no account's line.
        let alone = wait(json!({"again_at": NOW}));
        assert!(line(&[(&alone, None), (&alone, None)]).is_empty());
    }

    #[test]
    fn the_conversation_keeps_the_moment_and_its_end() {
        let said = |over| kept(REACHED, NOW, over, &utc());
        assert_eq!(said(None), "Usage limit reached · 10:42");
        assert_eq!(
            said(Some((SUNDAY, true))),
            "Usage limit reached · 10:42 · resumed Sun 27 Dec, 13:00"
        );
        assert_eq!(
            said(Some((NOW + HOUR, false))),
            "Usage limit reached · 10:42 · lifted 11:42"
        );
        // Read days after, its own day is said.
        let later = Clock {
            now: SUNDAY + DAY,
            ..utc()
        };
        assert_eq!(
            kept(REACHED, NOW, None, &later),
            "Usage limit reached · Wed 23 Dec, 10:42"
        );
    }
}
