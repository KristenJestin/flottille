//! A routine (`docs/design.md`, "Routines"): work the daemon starts by itself, as a new root
//! session, when its trigger comes; and its runs, each a session but a skipped one.

use jiff::civil::{Time, Weekday};
use jiff::tz::TimeZone;
use jiff::{Timestamp, Zoned};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

/// The modes of a routine: what its run's session may do.
pub const READ_ONLY: &str = "read_only";
pub const ASK: &str = "ask";
pub const AUTO: &str = "auto";
pub const MODES: [&str; 3] = [READ_ONLY, ASK, AUTO];

/// Where a run's result rings: in the notification centre when it has something to say, or
/// never (its history only).
pub const RINGS_SOMETHING: &str = "something";
pub const RINGS_NEVER: &str = "never";
/// Only when its result has an item that was not in the last run's.
pub const RINGS_NEW: &str = "new";
pub const RINGS: [&str; 3] = [RINGS_SOMETHING, RINGS_NEW, RINGS_NEVER];

/// A run missed while the daemon was off is still run this many hours after it was due.
pub const MISSED_HOURS: u64 = 12;

/// The outcomes of a run.
pub const RUNNING: &str = "running";
/// It ended with something to say.
pub const SOMETHING: &str = "something";
/// It ended with nothing to say.
pub const NOTHING: &str = "nothing";
/// It said something, and its session goes on as any session.
pub const GOES_ON: &str = "goes_on";
/// It did not start: the last run still ran, or it was missed too long ago.
pub const SKIPPED: &str = "skipped";
/// Its session ended or failed without its result, or could not start.
pub const FAILED: &str = "failed";
/// It woke its bot in the bot's own conversation: it has no session.
pub const WOKE: &str = "woke";

/// How the row of an event given to the session still open of the last run says it: the session
/// follows.
pub const DELIVERED: &str = "delivered to its session still open, ";

/// When a routine runs: days of the week and a time of day, never a cron line. One reading for
/// the daemon that runs it and the window that says its next run.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Schedule {
    /// Monday first.
    days: [bool; 7],
    time: Time,
}

const DAYS: [(&str, Weekday); 7] = [
    ("monday", Weekday::Monday),
    ("tuesday", Weekday::Tuesday),
    ("wednesday", Weekday::Wednesday),
    ("thursday", Weekday::Thursday),
    ("friday", Weekday::Friday),
    ("saturday", Weekday::Saturday),
    ("sunday", Weekday::Sunday),
];

const SCHEDULE_SAID: &str = "a schedule is the days and an hour: `every day 07:00`, \
    `weekdays 08:30`, `mondays 09:00`";

impl Schedule {
    /// `every day 07:00`, `weekdays 08:30`, `weekends 10:00`, `mondays 09:00` (`monday` too).
    pub fn parse(text: &str) -> Result<Schedule, String> {
        let words: Vec<String> = text.split_whitespace().map(str::to_lowercase).collect();
        let (days, time) = match words.as_slice() {
            [every, day, time] if every == "every" && day == "day" => ([true; 7], time),
            [days, time] => {
                let days = match days.as_str() {
                    "daily" => [true; 7],
                    "weekdays" => [true, true, true, true, true, false, false],
                    "weekends" => [false, false, false, false, false, true, true],
                    day => {
                        let day = day.strip_suffix('s').unwrap_or(day);
                        let at = DAYS
                            .iter()
                            .position(|(name, _)| *name == day)
                            .ok_or_else(|| format!("{text}: {SCHEDULE_SAID}"))?;
                        let mut days = [false; 7];
                        days[at] = true;
                        days
                    }
                };
                (days, time)
            }
            _ => return Err(format!("{text}: {SCHEDULE_SAID}")),
        };
        let time = time
            .split_once(':')
            .filter(|(_, minute)| minute.len() == 2)
            .and_then(|(hour, minute)| {
                Time::new(hour.parse().ok()?, minute.parse().ok()?, 0, 0).ok()
            })
            .ok_or_else(|| format!("{text}: the hour is HH:MM, as 08:30 ({SCHEDULE_SAID})"))?;
        Ok(Schedule { days, time })
    }

    /// The first time after `after` it names, in `zone`.
    pub fn next_after(&self, zone: &TimeZone, after: u64) -> Option<u64> {
        let here = Timestamp::from_millisecond(i64::try_from(after).ok()?)
            .ok()?
            .to_zoned(zone.clone());
        let mut date = here.date();
        for _ in 0..8 {
            let day = DAYS
                .iter()
                .position(|(_, weekday)| *weekday == date.weekday())?;
            if self.days[day] {
                let at: Zoned = date.to_datetime(self.time).to_zoned(zone.clone()).ok()?;
                if at.timestamp() > here.timestamp() {
                    return u64::try_from(at.timestamp().as_millisecond()).ok();
                }
            }
            date = date.tomorrow().ok()?;
        }
        None
    }
}

impl Schedule {
    /// The last time at or before `now` it names, in `zone`.
    pub fn last_at_or_before(&self, zone: &TimeZone, now: u64) -> Option<u64> {
        let here = Timestamp::from_millisecond(i64::try_from(now).ok()?)
            .ok()?
            .to_zoned(zone.clone());
        let mut date = here.date();
        for _ in 0..8 {
            let day = DAYS
                .iter()
                .position(|(_, weekday)| *weekday == date.weekday())?;
            if self.days[day] {
                let at: Zoned = date.to_datetime(self.time).to_zoned(zone.clone()).ok()?;
                if at.timestamp() <= here.timestamp() {
                    return u64::try_from(at.timestamp().as_millisecond()).ok();
                }
            }
            date = date.yesterday().ok()?;
        }
        None
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Routine {
    /// Opaque, given by the daemon.
    pub id: String,
    /// The user's, unique.
    pub name: String,
    /// Empty for one that wakes its bot (`wakes_bot`).
    pub project: String,
    /// The user's own words: the first message of each run's session.
    pub prompt: String,
    /// The agent each run starts on; `None` for the defaults of a new session.
    pub provider: Option<String>,
    pub model: Option<String>,
    pub effort: Option<String>,
    /// `weekdays 08:30`, `every day 07:00`, `mondays 09:00`; empty for a routine that runs on an
    /// event.
    pub schedule: String,
    /// The event it runs on instead of a schedule (`docs/protocol.md`, "The routine methods"),
    /// every field of its kind said.
    pub event: Option<Value>,
    /// The time zone the schedule is read in, an IANA name; `None` for the machine's.
    pub zone: Option<String>,
    /// One of `MODES`.
    pub mode: String,
    /// One of `RINGS`.
    pub rings: String,
    pub paused: bool,
    /// How long after its time a run missed while the daemon was off still runs.
    pub missed_hours: u64,
    /// When its next run is due; `None` while it is paused.
    pub next_at: Option<u64>,
    /// Why its next run comes later than its schedule says (a spent quota), while it does.
    pub delayed: Option<String>,
    pub created_at: u64,
    pub updated_at: u64,
    /// The session of the agent that made it (`routine` create, `docs/tools.md`); `None` for the
    /// user's own.
    pub made_by: Option<String>,
    /// The session of the agent that edited it last with the tool `routine`; `None` when no
    /// agent has.
    pub edited_by: Option<String>,
    /// The bot that owns it, the one that made it with the tool `routine`, which each run's
    /// result wakes (`docs/bots.md`, "Its routines"); `None` for the user's own.
    pub bot: Option<String>,
    /// Each run wakes `bot` in its own conversation rather than start a session: it has no project,
    /// and its mode, its model and what it tells the user are the bot's.
    pub wakes_bot: bool,
}

impl Routine {
    pub fn to_json(&self) -> Value {
        json!({
            "id": self.id,
            "name": self.name,
            "project": (!self.wakes_bot).then_some(&self.project),
            "prompt": self.prompt,
            "target": if self.wakes_bot { "bot" } else { "session" },
            "agent": {"provider": self.provider, "model": self.model, "effort": self.effort},
            "schedule": match self.event {
                Some(_) => Value::Null,
                None => json!(self.schedule),
            },
            "event": self.event,
            "zone": self.zone,
            "mode": self.mode,
            "rings": self.rings,
            "paused": self.paused,
            "missed_hours": self.missed_hours,
            "next_at": self.next_at,
            "delayed": self.delayed,
            "created_at": self.created_at,
            "updated_at": self.updated_at,
            "made_by": self.made_by.as_ref().map(|session| json!({"session": session})),
            "edited_by": self.edited_by.as_ref().map(|session| json!({"session": session})),
            "bot": self.bot.as_ref().map(|bot| json!({"id": bot})),
        })
    }
}

/// One item of a run's list (`routine_result`, `docs/tools.md`): what the agent said of it,
/// masked, and whether the last run's list had it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ResultItem {
    /// Stable from one run to the next (a ticket's key): what the runs are compared by.
    pub id: String,
    pub title: String,
    /// A web link, opened by the system's handler, never fetched.
    pub link: Option<String>,
    /// One sentence.
    pub text: Option<String>,
    /// Short labels.
    pub tags: Vec<String>,
    /// The heading it is listed under.
    pub group: Option<String>,
    /// Not in the last run's list.
    pub new: bool,
}

/// An item the last run's list had and this one has not.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Left {
    pub id: String,
    pub title: String,
}

/// One run of a routine.
#[derive(Clone, Debug, PartialEq)]
pub struct Run {
    pub id: u64,
    /// The routine's id.
    pub routine: String,
    /// When it was due (when it was asked, for a run started by hand).
    pub due_at: u64,
    pub started_at: u64,
    pub ended_at: Option<u64>,
    /// Its root session; `None` for a skipped run.
    pub session: Option<String>,
    /// The routine's mode when it started: a later edit does not change a session under way.
    pub mode: String,
    /// One of the outcomes.
    pub outcome: String,
    /// The one line its result said.
    pub summary: Option<String>,
    /// Why it was skipped or failed.
    pub why: Option<String>,
    /// What started it, as the forge or the tracker said it: none for a run of its schedule or
    /// by hand.
    pub trigger: Option<String>,
    /// When the user opened its result, if they did: a result with something to say that was not
    /// opened is unread.
    pub opened_at: Option<u64>,
    /// The list its result gave, in the agent's order.
    pub items: Vec<ResultItem>,
    /// What the last run's list had that this one has not, said once, with this run.
    pub left: Vec<Left>,
    /// Markdown the result gave beside its items.
    pub body: Option<String>,
}

impl Run {
    pub fn to_json(&self) -> Value {
        json!({
            "id": self.id,
            "routine": self.routine,
            "due_at": self.due_at,
            "started_at": self.started_at,
            "ended_at": self.ended_at,
            "session": self.session,
            "mode": self.mode,
            "outcome": self.outcome,
            "summary": self.summary,
            "why": self.why,
            "trigger": self.trigger,
            "opened": self.opened_at.is_some(),
            "items": self.items,
            "left": self.left,
            "body": self.body,
        })
    }
}

/// What a project's routines hold for the user, in the words every client says it (#1893).
pub use flottille_protocol::routines::{Waiting, is_run, waiting};
