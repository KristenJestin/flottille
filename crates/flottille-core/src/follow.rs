//! A followed address (`docs/follows.md`): an address on the web that Flottille reads now and then,
//! what was in it last, and what changed since. Nothing here knows a kind of address: a reader says
//! the items it found, and they are compared as they are.

use std::collections::{BTreeSet, HashMap};

use jiff::tz::TimeZone;
use jiff::{Timestamp, ToSpan as _};
use serde::{Deserialize, Serialize};

/// How far ahead an address is read.
pub const DAYS_AHEAD: i64 = 60;
/// How often one is read, in minutes: the least, the most, and when nothing is said.
pub const EVERY_LEAST: u64 = 15;
pub const EVERY_MOST: u64 = 24 * 60;
pub const EVERY: u64 = 60;
/// How many lines of what happened to an address are kept, and changes told at once: past them,
/// they are counted.
pub const NEWS_KEPT: u64 = 50;
pub const MOST_TOLD: usize = 20;
/// How many changes wait at most for one who cannot be told them yet: the last ones.
pub const MOST_WAIT: usize = 200;
/// A value longer than this is said to have changed, never shown twice in a line.
const SHORT: usize = 80;
const DAY_MS: u64 = 24 * 3_600_000;

/// An address, without the address itself, which the keyring alone holds.
#[derive(Clone, Debug, PartialEq)]
pub struct Address {
    pub id: String,
    pub name: String,
    pub kind: String,
    /// In minutes.
    pub every: u64,
    pub made_at: u64,
    pub read: Read,
}

/// How its reads went.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Read {
    /// When it answered last.
    pub at: Option<u64>,
    /// When it was read whole last: an answer that says nothing changed says nothing of the days that
    /// came in since.
    pub whole_at: Option<u64>,
    /// Until when its last whole read looked: what starts after is no news once it is seen.
    pub until: u64,
    pub etag: Option<String>,
    pub modified: Option<String>,
    /// Since it answers no more.
    pub failing: Option<Failing>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Failing {
    pub since: u64,
    pub tried_at: u64,
    pub times: u32,
    /// Why, as a code.
    pub why: String,
}

impl Address {
    /// When it is read next. One that does not answer is tried again soon, once, then less and less
    /// often.
    pub fn next_at(&self) -> u64 {
        let every = self.every * 60_000;
        match &self.read.failing {
            Some(failing) => {
                let wait = match failing.times {
                    0 | 1 => every.min(EVERY_LEAST * 60_000),
                    times => (every << (times - 2).min(7)).min(EVERY_MOST * 60_000),
                };
                failing.tried_at + wait
            }
            None => self.read.at.map_or(0, |at| at + every),
        }
    }
}

/// The time an address is read for: from today to [`DAYS_AHEAD`] later, on the user's clocks.
#[derive(Clone, Debug)]
pub struct Window {
    pub now: u64,
    /// The start of today.
    pub today: u64,
    pub until: u64,
    pub zone: TimeZone,
}

impl Window {
    pub fn from(now: u64, zone: TimeZone) -> Window {
        let at = Timestamp::from_millisecond(now as i64).unwrap_or_default();
        let at = at.to_zoned(zone.clone());
        let ms = |at: jiff::Zoned| at.timestamp().as_millisecond().max(0) as u64;
        let today = at.start_of_day().map_or(now, ms);
        let until = at.checked_add(DAYS_AHEAD.days());
        Window {
            now,
            today,
            until: until.map_or(now + DAYS_AHEAD as u64 * DAY_MS, ms),
            zone,
        }
    }
}

/// When an item is, in milliseconds. A whole day is the midnights of its dates in UTC, so that it is
/// the same day whatever the clocks.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct When {
    pub start: u64,
    /// Excluded.
    pub end: u64,
    #[serde(default)]
    pub day: bool,
}

impl When {
    /// Where it starts and ends on the clocks of `window`.
    fn on(&self, window: &Window) -> (u64, u64) {
        match self.day {
            false => (self.start, self.end),
            true => {
                let there = |ms: u64| {
                    let day = Timestamp::from_millisecond(ms as i64).unwrap_or_default();
                    let day = day.to_zoned(TimeZone::UTC).datetime();
                    let at = day.to_zoned(window.zone.clone());
                    at.map_or(ms, |at| at.timestamp().as_millisecond().max(0) as u64)
                };
                (there(self.start), there(self.end))
            }
        }
    }

    pub fn is_over(&self, window: &Window) -> bool {
        self.on(window).1.max(self.on(window).0 + 1) <= window.now
    }

    /// Whether it is in what is kept: its day is not over, and it starts before the end.
    pub fn is_ahead(&self, window: &Window) -> bool {
        let (start, end) = self.on(window);
        end.max(start + 1) > window.today && start < window.until
    }

    /// `Mon 11 Jan, 9:00`, or `Mon 11 Jan` for a whole day.
    pub fn said(&self, zone: &TimeZone) -> String {
        match self.day {
            true => on_clocks(self.start, &TimeZone::UTC, "%a %-d %b"),
            false => on_clocks(self.start, zone, "%a %-d %b, %-H:%M"),
        }
    }

    /// `9:00 → 14:00` of one that moved from `was`, its day said once when it is the same.
    fn moved_said(&self, was: &When, zone: &TimeZone) -> String {
        let hour = |ms| on_clocks(ms, zone, "%-H:%M");
        let date = |when: &When| match when.day {
            true => on_clocks(when.start, &TimeZone::UTC, "%a %-d %b"),
            false => on_clocks(when.start, zone, "%a %-d %b"),
        };
        if self.day || was.day {
            return match self.start == was.start && self.day == was.day {
                // Its last day alone.
                true => format!("{}, until {}", self.said(zone), {
                    on_clocks(self.end.saturating_sub(DAY_MS), &TimeZone::UTC, "%a %-d %b")
                }),
                false if date(self) == date(was) => match self.day {
                    true => format!("{} → the whole day", was.said(zone)),
                    false => format!("{}, the whole day → {}", date(was), hour(self.start)),
                },
                false => format!("{} → {}", was.said(zone), self.said(zone)),
            };
        }
        if self.start == was.start {
            return format!(
                "{}, until {} → {}",
                was.said(zone),
                hour(was.end),
                hour(self.end)
            );
        }
        match date(self) == date(was) {
            true => format!("{} → {}", was.said(zone), hour(self.start)),
            false => format!("{} → {}", was.said(zone), self.said(zone)),
        }
    }
}

fn on_clocks(ms: u64, zone: &TimeZone, format: &str) -> String {
    Timestamp::from_millisecond(ms as i64)
        .map(|at| at.to_zoned(zone.clone()).strftime(format).to_string())
        .unwrap_or_default()
}

/// One thing of an address, as its reader understood it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Item {
    /// The same from one read to the next, whatever moves or changes.
    pub key: String,
    pub title: String,
    /// `None` for what has no time: it is ahead while it is there.
    pub when: Option<When>,
    /// Said to be cancelled, though it is still there.
    pub gone: bool,
    /// When it was written, when the address says it.
    pub made_at: Option<u64>,
    pub facts: Vec<Fact>,
}

/// One thing said of an item: `place`, `Room 4`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Fact {
    pub name: String,
    pub value: String,
    /// A change of it is no news: an agent reads it, and nobody is told.
    pub quiet: bool,
}

impl Item {
    fn is_over(&self, window: &Window) -> bool {
        self.when.is_some_and(|when| when.is_over(window))
    }

    pub fn is_ahead(&self, window: &Window) -> bool {
        self.when.is_none_or(|when| when.is_ahead(window))
    }
}

/// What a reader found in an answer.
#[derive(Clone, Debug, Default)]
pub struct Found {
    /// How the address names itself.
    pub name: Option<String>,
    /// What is ahead, and what was known and is elsewhere now.
    pub items: Vec<Item>,
    /// The keys of what is there and could not be understood: it stays as it was.
    pub unsure: Vec<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum What {
    New,
    Moved,
    Changed,
    Cancelled,
    /// It was cancelled, and is no more.
    Back,
}

/// One change of an address, as it is told and kept.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Change {
    pub what: What,
    pub key: String,
    pub title: String,
    /// When it is now, and when it was, for one that moved.
    #[serde(default)]
    pub when: Option<When>,
    #[serde(default)]
    pub was: Option<When>,
    #[serde(default)]
    pub details: Vec<Detail>,
    /// When it was read, the same for all who are told it.
    #[serde(default)]
    pub at: u64,
}

/// What changed of an item beside its time. A value too long to be told is `None`, on both sides.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Detail {
    pub name: String,
    pub was: Option<String>,
    pub now: Option<String>,
}

/// What `found` changes of the items `known`, read until `until` last (`None` for a first read, which
/// is no news), and those to keep.
pub fn compared(
    known: &[Item],
    last: Option<&Read>,
    found: Found,
    window: &Window,
) -> (Vec<Item>, Vec<Change>) {
    let (mut kept, mut changes): (Vec<Item>, Vec<Change>) = (Vec::new(), Vec::new());
    let there: BTreeSet<&str> = found.items.iter().map(|item| item.key.as_str()).collect();
    let missing = |was: &&Item| !there.contains(was.key.as_str());
    let mut before: HashMap<&str, &Item> =
        known.iter().map(|item| (item.key.as_str(), item)).collect();
    // Some servers give the same event another key: one that is missing and a new one of its title
    // and its time are one.
    let mut same: HashMap<(&str, Option<When>), Vec<&Item>> = HashMap::new();
    for was in known.iter().filter(missing) {
        if !found.unsure.contains(&was.key) {
            same.entry((&was.title, was.when)).or_default().push(was);
        }
    }
    let mut renamed = BTreeSet::new();
    for item in &found.items {
        if !before.contains_key(item.key.as_str())
            && let Some(was) = same
                .get_mut(&(item.title.as_str(), item.when))
                .and_then(Vec::pop)
        {
            before.insert(&item.key, was);
            renamed.insert(was.key.as_str());
        }
    }
    for was in known.iter().filter(missing) {
        if renamed.contains(was.key.as_str()) {
            continue;
        }
        if found.unsure.contains(&was.key) {
            kept.extend(was.is_ahead(window).then(|| was.clone()));
        } else if !was.gone && !was.is_over(window) {
            changes.push(change(What::Cancelled, was));
        }
    }
    for item in &found.items {
        match before.get(item.key.as_str()) {
            Some(was) if !was.is_over(window) || !item.is_over(window) => {
                changes.extend(changed(was, item));
            }
            Some(_) => {}
            // What the days bring in is no news, unless it was written since.
            None => {
                let came = |last: &Read| {
                    let written = item
                        .made_at
                        .zip(last.at)
                        .is_some_and(|(made, at)| made > at);
                    let seen = item.when.is_none_or(|w| w.on(window).0 < last.until);
                    seen || written
                };
                if !item.gone
                    && item.is_ahead(window)
                    && !item.is_over(window)
                    && last.is_some_and(came)
                {
                    changes.push(change(What::New, item));
                }
            }
        }
    }
    kept.extend(found.items.into_iter().filter(|item| item.is_ahead(window)));
    let at = |when: Option<When>| when.map_or(0, |when| when.start);
    kept.sort_by(|a, b| (at(a.when), &a.key).cmp(&(at(b.when), &b.key)));
    changes.sort_by(|a, b| (at(a.when), &a.key).cmp(&(at(b.when), &b.key)));
    changes.iter_mut().for_each(|change| change.at = window.now);
    (kept, changes)
}

fn change(what: What, item: &Item) -> Change {
    Change {
        what,
        key: item.key.clone(),
        title: item.title.clone(),
        when: item.when,
        was: None,
        details: Vec::new(),
        at: 0,
    }
}

fn changed(was: &Item, now: &Item) -> Option<Change> {
    match (was.gone, now.gone) {
        (true, true) => return None,
        (false, true) => return Some(change(What::Cancelled, now)),
        _ => {}
    }
    let mut details = Vec::new();
    let mut differs = |name: &str, was: Option<&str>, now: Option<&str>| {
        if was != now {
            let short = |value: &str| value.chars().count() <= SHORT && !value.contains('\n');
            let told = was.is_none_or(short) && now.is_none_or(short);
            let value = |value: Option<&str>| value.filter(|_| told).map(str::to_owned);
            details.push(Detail {
                name: name.to_owned(),
                was: value(was),
                now: value(now),
            });
        }
    };
    differs("title", Some(&was.title), Some(&now.title));
    let of = |item: &Item, name: &str| -> Option<String> {
        let fact = item.facts.iter().find(|fact| fact.name == name)?;
        Some(fact.value.clone())
    };
    // A fact has one name, whichever side has it.
    let mut names: Vec<&str> = Vec::new();
    for fact in now.facts.iter().chain(&was.facts) {
        if !fact.quiet && !names.contains(&fact.name.as_str()) {
            names.push(&fact.name);
        }
    }
    for name in names {
        differs(name, of(was, name).as_deref(), of(now, name).as_deref());
    }
    let moved = was.when != now.when;
    let what = match (was.gone, moved) {
        (true, _) => What::Back,
        (false, true) => What::Moved,
        (false, false) if details.is_empty() => return None,
        (false, false) => What::Changed,
    };
    // What it was while it was cancelled is nothing to tell.
    if what == What::Back {
        details.clear();
    }
    Some(Change {
        was: was.when.filter(|_| moved),
        details,
        ..change(what, now)
    })
}

impl Change {
    /// `Moved: AI meeting, Mon 11 Jan, 9:00 → 14:00`, its words as `shown` shows those of others.
    pub fn line(&self, zone: &TimeZone, shown: impl Fn(&str) -> String) -> String {
        let what = match self.what {
            What::New => "New",
            What::Moved => "Moved",
            What::Changed => "Changed",
            What::Cancelled => "Cancelled",
            What::Back => "Put back",
        };
        let mut line = format!("{what}: {}", shown(&self.title));
        match (self.when, self.was) {
            (Some(now), Some(was)) => line.push_str(&format!(", {}", now.moved_said(&was, zone))),
            (Some(now), None) => line.push_str(&format!(", {}", now.said(zone))),
            (None, _) => {}
        }
        for detail in &self.details {
            let name = shown(&detail.name);
            line.push_str("; ");
            line.push_str(&match (&detail.was, &detail.now) {
                (Some(was), Some(now)) => format!("{name}: {} → {}", shown(was), shown(now)),
                (None, Some(now)) => format!("{name}: {}", shown(now)),
                (Some(_), None) => format!("{name}: none any more"),
                (None, None) => format!("{name} changed"),
            });
        }
        line
    }
}

/// An agent that follows an address, or that was given leave to: its id, `<id>@<machine's key>` for
/// one of another machine.
#[derive(Clone, Debug, PartialEq)]
pub struct Follower {
    pub address: String,
    pub agent: String,
    /// It stopped by itself, and may start again.
    pub stopped: bool,
    pub told: Told,
}

/// What waits to be told to a follower, and what its last wake tells while it has not read it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Told {
    pub waits: Vec<Change>,
    pub last: Vec<Change>,
    pub delivery: Option<String>,
}

/// A line of what happened to an address.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct News {
    #[serde(default)]
    pub id: u64,
    pub at: u64,
    pub what: Happened,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Happened {
    /// It changed: the first changes, how many more, and the delivery that told each follower.
    Changed {
        changes: Vec<Change>,
        #[serde(default)]
        more: usize,
        #[serde(default)]
        told: Vec<ToldTo>,
    },
    /// Reads that found nothing, one after the other.
    Quiet {
        count: u64,
        since: u64,
    },
    /// It answered no more, and why.
    Lost {
        why: String,
    },
    Back,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ToldTo {
    pub agent: String,
    /// `None` while it waits.
    #[serde(default)]
    pub delivery: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;

    const HOUR: u64 = 3_600_000;

    fn paris() -> TimeZone {
        TimeZone::get("Europe/Paris").unwrap()
    }

    fn at(text: &str) -> u64 {
        crate::wake::instant(crate::wake::parse(text).unwrap(), &paris())
            .unwrap()
            .0
    }

    fn window(now: &str) -> Window {
        Window::from(at(now), paris())
    }

    fn item(key: &str, start: &str) -> Item {
        Item {
            key: key.into(),
            title: key.into(),
            when: Some(When {
                start: at(start),
                end: at(start) + HOUR,
                day: false,
            }),
            ..Item::default()
        }
    }

    fn found(items: &[Item]) -> Found {
        Found {
            items: items.to_vec(),
            ..Found::default()
        }
    }

    /// The lines `found` makes of `known`, read at `then` and now at `now`.
    fn lines(known: &[Item], then: &str, items: &[Item], now: &str) -> Vec<String> {
        let last = Read {
            at: Some(at(then)),
            until: window(then).until,
            ..Read::default()
        };
        let (_, changes) = compared(known, Some(&last), found(items), &window(now));
        let shown = |text: &str| text.to_owned();
        changes.iter().map(|c| c.line(&paris(), shown)).collect()
    }

    #[test]
    fn a_change_is_one_line_with_all_that_changed() {
        let was = item("Talk", "2027-01-11 09:00");
        let mut now = item("Talk", "2027-01-11 14:00");
        let day = "2027-01-04 08:00";
        assert_eq!(
            lines(std::slice::from_ref(&was), day, &[now.clone()], day),
            ["Moved: Talk, Mon 11 Jan, 9:00 → 14:00"]
        );
        now.title = "Long talk".into();
        now.facts = vec![Fact {
            name: "place".into(),
            value: "Room 4".into(),
            quiet: false,
        }];
        assert_eq!(
            lines(std::slice::from_ref(&was), day, &[now], day),
            ["Moved: Long talk, Mon 11 Jan, 9:00 → 14:00; title: Talk → Long talk; place: Room 4"]
        );
        let next = item("Talk", "2027-01-12 09:00");
        assert_eq!(
            lines(std::slice::from_ref(&was), day, &[next], day),
            ["Moved: Talk, Mon 11 Jan, 9:00 → Tue 12 Jan, 9:00"]
        );
        let mut longer = was.clone();
        longer.when.as_mut().unwrap().end += HOUR;
        assert_eq!(
            lines(&[was], day, &[longer], day),
            ["Moved: Talk, Mon 11 Jan, 9:00, until 10:00 → 11:00"]
        );
    }

    #[test]
    fn what_the_days_bring_in_and_take_away_is_no_news() {
        let then = "2027-01-04 08:00";
        let far = item("Far", "2027-03-05 07:00");
        let farther = item("Farther", "2027-03-08 09:00");
        let past = item("Past", "2027-01-04 09:00");
        let known = [past, far.clone()];
        let now = "2027-01-09 08:00";
        assert!(lines(&known, then, &[far.clone(), farther.clone()], now).is_empty());
        let mut written = farther;
        written.made_at = Some(at("2027-01-08 08:00"));
        assert_eq!(
            lines(&known, then, &[far, written], now),
            ["New: Farther, Mon 8 Mar, 9:00"]
        );
    }

    #[test]
    fn one_that_goes_past_the_days_moved_and_one_that_is_gone_is_cancelled() {
        let day = "2027-01-04 08:00";
        let known = [item("A", "2027-01-11 09:00"), item("B", "2027-01-12 09:00")];
        let moved = item("A", "2027-06-01 09:00");
        assert_eq!(
            lines(&known, day, &[moved], day),
            [
                "Cancelled: B, Tue 12 Jan, 9:00",
                "Moved: A, Mon 11 Jan, 9:00 → Tue 1 Jun, 9:00"
            ]
        );
    }

    #[test]
    fn one_given_another_key_is_the_same_event() {
        let day = "2027-01-04 08:00";
        let named = |key: &str, title: &str, start: &str| Item {
            title: title.into(),
            ..item(key, start)
        };
        let known = [
            named("1", "Talk", "2027-01-11 09:00"),
            named("2", "Talk", "2027-01-12 09:00"),
            named("3", "Lunch", "2027-01-12 12:00"),
        ];
        // A server that numbers its events anew at each read.
        let mut anew: Vec<Item> = known.to_vec();
        for (n, item) in anew.iter_mut().enumerate() {
            item.key = format!("anew-{n}");
        }
        assert!(lines(&known, day, &anew, day).is_empty());
        // What changed of one is told as that, and another hour as two events.
        anew[0].facts = vec![Fact {
            name: "place".into(),
            value: "Room 4".into(),
            quiet: false,
        }];
        anew[2] = named("anew-2", "Lunch", "2027-01-12 13:00");
        assert_eq!(
            lines(&known, day, &anew, day),
            [
                "Changed: Talk, Mon 11 Jan, 9:00; place: Room 4",
                "Cancelled: Lunch, Tue 12 Jan, 12:00",
                "New: Lunch, Tue 12 Jan, 13:00",
            ]
        );
        // Two of one title at one time: one for one.
        let twice = [
            named("1", "Talk", "2027-01-11 09:00"),
            named("2", "Talk", "2027-01-11 09:00"),
        ];
        let once = [named("anew", "Talk", "2027-01-11 09:00")];
        assert_eq!(
            lines(&twice, day, &once, day),
            ["Cancelled: Talk, Mon 11 Jan, 9:00"]
        );
    }

    #[test]
    fn what_could_not_be_understood_stays_as_it_was() {
        let known = [item("A", "2027-01-11 09:00")];
        let unsure = Found {
            unsure: vec!["A".into()],
            ..Found::default()
        };
        let now = window("2027-01-04 08:00");
        let (kept, changes) = compared(&known, Some(&Read::default()), unsure, &now);
        assert_eq!((kept.as_slice(), changes.len()), (&known[..], 0));
    }

    #[test]
    fn a_whole_day_is_the_same_whatever_the_clocks() {
        let when = When {
            start: 1_799_625_600_000, // 2027-01-11 in UTC
            end: 1_799_712_000_000,
            day: true,
        };
        assert_eq!(when.said(&paris()), "Mon 11 Jan");
        let york = TimeZone::get("America/New_York").unwrap();
        assert_eq!(when.said(&york), "Mon 11 Jan");
        assert!(!when.is_over(&window("2027-01-11 23:30")));
        assert!(when.is_over(&window("2027-01-12 00:30")));
    }

    #[test]
    fn an_address_that_does_not_answer_is_tried_again_less_and_less_often() {
        let mut address = Address {
            id: "a".into(),
            name: "Work".into(),
            kind: "calendar".into(),
            every: 60,
            made_at: 0,
            read: Read {
                at: Some(0),
                ..Read::default()
            },
        };
        assert_eq!(address.next_at(), HOUR);
        let waits: Vec<u64> = (1..9)
            .map(|times| {
                address.read.failing = Some(Failing {
                    since: 0,
                    tried_at: 0,
                    times,
                    why: String::new(),
                });
                address.next_at() / 60_000
            })
            .collect();
        assert_eq!(waits, [15, 60, 120, 240, 480, 960, 1440, 1440]);
    }
}
