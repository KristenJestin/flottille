//! The reader of a calendar (`docs/follows.md`, "A calendar"): iCalendar (RFC 5545), as Google, Outlook
//! and Apple publish one. It says the events of a file as items, each by its own number (`UID`, and
//! the date of a repeated one), its repeats unfolded with their exceptions.
//!
//! The dates of a repeat are worked out as those of a wall calendar by the crate `rrule`, with no
//! time zone, then put on the clocks of the event's own zone: 9:00 stays 9:00 when they change.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::time::{Duration, Instant};

use flottille_core::follow::{Fact, Found, Item, When, Window};
use flottille_core::secrets::Secrets;
use jiff::civil::{Date, DateTime};
use jiff::tz::{Offset, TimeZone};
use jiff::{Span, Timestamp, ToSpan as _};
use sha2::{Digest as _, Sha256};

use super::{Reader, Trouble};

pub(super) struct Calendar;

/// The most events a calendar may hold in the days ahead: more is not followed, as cutting them
/// would tell the last ones as cancelled.
const MOST_ITEMS: usize = 2_000;
/// The most of them one event may be: one that repeats more is not understood, alone.
const MOST_REPEATS: usize = 500;
/// How long the repeats of a file are worked out for: past it, those left are not understood.
const REPEATS: Duration = Duration::from_secs(10);
/// The longest number an event is known by as it is, in bytes: it is in the key of each repeat.
const UID_BYTES: usize = 255;
/// The longest notes kept of an event, in characters, and any other value.
const NOTES_CHARS: usize = 4_000;
const VALUE_CHARS: usize = 500;
/// What is read past them to know a secret the cut goes through.
const AROUND_CHARS: usize = 4_000;
/// What is not in the file is said so, never guessed.
const NOT_GIVEN: &str = "not given";

impl Reader for Calendar {
    fn kind(&self) -> &'static str {
        "calendar"
    }

    fn is(&self, bytes: &[u8]) -> bool {
        const BEGIN: &[u8] = b"BEGIN:VCALENDAR";
        let bytes = bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(bytes);
        let bytes = bytes.trim_ascii_start();
        bytes.len() >= BEGIN.len() && bytes[..BEGIN.len()].eq_ignore_ascii_case(BEGIN)
    }

    fn read(
        &self,
        bytes: &[u8],
        known: &[Item],
        window: &Window,
        secrets: &Secrets,
    ) -> Result<Found, Trouble> {
        let file = File::of(bytes)?;
        let name = file.name.as_deref();
        let mut found = Found {
            name: name.map(|name| cut(name, VALUE_CHARS, secrets)),
            ..Found::default()
        };
        let mut series: BTreeMap<String, Vec<&Event>> = BTreeMap::new();
        for event in &file.events {
            series.entry(event.uid()).or_default().push(event);
        }
        let mut before: HashMap<&str, Vec<&Item>> = HashMap::new();
        for item in known {
            let uid = item.key.split(DATED).next().unwrap_or_default();
            before.entry(uid).or_default().push(item);
        }
        for (uid, events) in series {
            let known = before.remove(uid.as_str()).unwrap_or_default();
            match file.items(&uid, &events, &known, window, secrets) {
                Some(items) => found.items.extend(items),
                None => found
                    .unsure
                    .extend(known.iter().map(|item| item.key.clone())),
            }
            if found.items.len() > MOST_ITEMS {
                return Err(Trouble::TooLarge);
            }
        }
        Ok(found)
    }
}

/// Between an event's own number and the date of one of its repeats.
const DATED: char = '\u{1f}';

/// A line of the file: its name, its parameters, its value as written.
struct Property {
    name: String,
    parameters: Vec<(String, String)>,
    value: String,
}

impl Property {
    fn of(line: &str) -> Option<Property> {
        // A parameter's value may be quoted, with a `:` or a `;` inside.
        let (mut quoted, mut cuts, mut end) = (false, Vec::new(), None);
        for (at, c) in line.char_indices() {
            match c {
                '"' => quoted = !quoted,
                ';' if !quoted => cuts.push(at),
                ':' if !quoted => {
                    end = Some(at);
                    break;
                }
                _ => {}
            }
        }
        let end = end?;
        cuts.push(end);
        let mut parts = Vec::new();
        let mut from = 0;
        for cut in cuts {
            parts.push(&line[from..cut]);
            from = cut + 1;
        }
        let mut parts = parts.into_iter();
        let name = parts.next()?.to_ascii_uppercase();
        let parameters = parts
            .filter_map(|part| part.split_once('='))
            .map(|(name, value)| (name.to_ascii_uppercase(), value.replace('"', "")))
            .collect();
        Some(Property {
            name,
            parameters,
            value: line[end + 1..].to_owned(),
        })
    }

    fn parameter(&self, name: &str) -> Option<&str> {
        let found = self.parameters.iter().find(|(named, _)| named == name)?;
        Some(&found.1)
    }

    /// Its value as a text: `\n`, `\,`, `\;` and `\\` read.
    fn text(&self) -> String {
        let mut text = String::new();
        let mut chars = self.value.chars();
        while let Some(c) = chars.next() {
            text.push(match c {
                '\\' => match chars.next() {
                    Some('n' | 'N') => '\n',
                    Some(other) => other,
                    None => break,
                },
                c => c,
            });
        }
        text.trim().to_owned()
    }
}

/// One event, or one part of a zone: its lines.
#[derive(Default)]
struct Event(Vec<Property>);

impl Event {
    fn get(&self, name: &str) -> Option<&Property> {
        self.0.iter().find(|property| property.name == name)
    }

    fn all<'a>(&'a self, name: &'a str) -> impl Iterator<Item = &'a Property> {
        self.0.iter().filter(move |property| property.name == name)
    }

    fn text(&self, name: &str) -> Option<String> {
        let text = self.get(name)?.text();
        (!text.is_empty()).then_some(text)
    }

    /// Its own number. One without, which no program should write, is known by what it says.
    fn uid(&self) -> String {
        let said = |name: &str| self.get(name).map_or("", |property| property.value.trim());
        let uid = match said("UID") {
            "" => format!("{} {}", said("SUMMARY"), said("DTSTART")),
            uid => uid.to_owned(),
        };
        match uid.len() > UID_BYTES || uid.contains(DATED) {
            true => crate::across::hex(&Sha256::digest(uid.as_bytes())),
            false => uid,
        }
    }
}

/// When something is: a whole day, or a time on the clocks of a zone.
#[derive(Clone, Debug)]
enum At {
    Day(Date),
    Time(DateTime, TimeZone),
}

impl At {
    /// Its instant, in milliseconds: a whole day's is its midnight in UTC. A birthday may start before
    /// 1970.
    fn instant(&self) -> Option<i64> {
        let at = match self {
            At::Day(day) => day.to_zoned(TimeZone::UTC).ok()?.timestamp(),
            // An hour the clocks go over is as much later, one that comes twice its first.
            At::Time(at, zone) => zone.to_ambiguous_timestamp(*at).compatible().ok()?,
        };
        Some(at.as_millisecond())
    }

    fn ms(&self) -> Option<u64> {
        u64::try_from(self.instant()?).ok()
    }

    fn wall(&self) -> DateTime {
        match self {
            At::Day(day) => day.to_datetime(jiff::civil::Time::midnight()),
            At::Time(at, _) => *at,
        }
    }

    /// When what starts at it and lasts `length` milliseconds is.
    fn lasting(&self, length: u64) -> Option<When> {
        let start = self.ms()?;
        Some(When {
            start,
            end: start + length,
            day: matches!(self, At::Day(_)),
        })
    }

    /// The same kind of time, at `wall`.
    fn at(&self, wall: DateTime) -> At {
        match self {
            At::Day(_) => At::Day(wall.date()),
            At::Time(_, zone) => At::Time(wall, zone.clone()),
        }
    }

    /// `other` on the clocks of this.
    fn wall_of(&self, other: &At) -> Option<DateTime> {
        match (self, other) {
            (At::Time(_, zone), At::Time(..)) => {
                let at = Timestamp::from_millisecond(other.instant()?).ok()?;
                Some(at.to_zoned(zone.clone()).datetime())
            }
            _ => Some(other.wall()),
        }
    }
}

struct File {
    name: Option<String>,
    events: Vec<Event>,
    /// The zones the file describes, by the names it gives them.
    zones: HashMap<String, TimeZone>,
    /// When its repeats are worked out no more.
    until: Instant,
}

impl File {
    fn of(bytes: &[u8]) -> Result<File, Trouble> {
        let mut file = File {
            name: None,
            events: Vec::new(),
            zones: HashMap::new(),
            until: Instant::now() + REPEATS,
        };
        let mut within: Vec<String> = Vec::new();
        let (mut event, mut zone) = (Event::default(), String::new());
        let (mut part, mut parts) = (Event::default(), Vec::new());
        let mut whole = false;
        for line in unfolded(bytes) {
            let Some(property) = Property::of(&line) else {
                continue;
            };
            match property.name.as_str() {
                "BEGIN" => {
                    within.push(property.value.trim().to_ascii_uppercase());
                    whole = false;
                    continue;
                }
                "END" => {
                    // A last line cut short ends nothing.
                    let ended = property.value.trim().to_ascii_uppercase();
                    if within.last() != Some(&ended) {
                        continue;
                    }
                    match within.pop().as_deref() {
                        Some("VEVENT") => file.events.push(std::mem::take(&mut event)),
                        Some(kind @ ("STANDARD" | "DAYLIGHT")) => {
                            parts.push((kind == "DAYLIGHT", std::mem::take(&mut part)));
                        }
                        Some("VTIMEZONE") => {
                            let read = described(&std::mem::take(&mut parts));
                            if let Some(read) = read {
                                file.zones.insert(std::mem::take(&mut zone), read);
                            }
                        }
                        _ => {}
                    }
                    whole = within.is_empty();
                    continue;
                }
                _ => {}
            }
            match within.last().map(String::as_str) {
                Some("VEVENT") => event.0.push(property),
                Some("STANDARD" | "DAYLIGHT") => part.0.push(property),
                Some("VTIMEZONE") if property.name == "TZID" => zone = property.value,
                Some("VCALENDAR") if matches!(property.name.as_str(), "X-WR-CALNAME" | "NAME") => {
                    file.name = Some(property.text()).filter(|name| !name.is_empty());
                }
                _ => {}
            }
        }
        // What was cut on its way is no calendar without the events it lacks.
        match whole {
            true => Ok(file),
            false => Err(Trouble::Cut),
        }
    }

    fn zone(&self, named: &str, window: &Window) -> TimeZone {
        // `/mozilla.org/20050126_1/Europe/Paris`: the end is a name of the time zone database, which
        // has three parts at most.
        let name = named.trim_matches('/');
        let mut ends: Vec<&str> = name
            .rmatch_indices('/')
            .take(3)
            .map(|(at, _)| &name[at + 1..])
            .collect();
        if ends.len() < 3 {
            ends.push(name);
        }
        ends.iter()
            .rev()
            .filter(|name| !name.is_empty())
            .find_map(|name| TimeZone::get(name).ok())
            .or_else(|| self.zones.get(named).cloned())
            .unwrap_or_else(|| window.zone.clone())
    }

    /// One time as a line writes it: `20270111`, `20270111T090000Z`, `20270111T090000` on the
    /// clocks its zone says, or on the user's.
    fn at(&self, value: &str, property: &Property, window: &Window) -> Option<At> {
        let value = value.trim();
        if value.len() == 8 {
            return Date::strptime("%Y%m%d", value).ok().map(At::Day);
        }
        let (wall, zone) = match value.strip_suffix(['Z', 'z']) {
            Some(wall) => (wall, TimeZone::UTC),
            None => match property.parameter("TZID") {
                Some(named) => (value, self.zone(named, window)),
                None => (value, window.zone.clone()),
            },
        };
        let wall = DateTime::strptime("%Y%m%dT%H%M%S", wall).ok()?;
        Some(At::Time(wall, zone))
    }

    fn time(&self, event: &Event, name: &str, window: &Window) -> Option<At> {
        let property = event.get(name)?;
        self.at(&property.value, property, window)
    }

    /// How long the event is, from its start, in milliseconds.
    fn length(&self, event: &Event, start: &At, window: &Window) -> Option<u64> {
        if event.get("DTEND").is_some() {
            let end = self.time(event, "DTEND", window)?;
            return Some(u64::try_from(end.instant()? - start.instant()?).unwrap_or(0));
        }
        if let Some(duration) = event.get("DURATION") {
            let span: Span = duration.value.trim().parse().ok()?;
            // Its days are of the calendar, its hours those that go by.
            let zone = match start {
                At::Day(_) => TimeZone::UTC,
                At::Time(_, zone) => zone.clone(),
            };
            let end = start.wall().to_zoned(zone).ok()?.checked_add(span).ok()?;
            let end = end.timestamp().as_millisecond();
            return Some(u64::try_from(end - start.instant()?).unwrap_or(0));
        }
        // A day alone lasts it, a time alone is an instant.
        Some(match start {
            At::Day(_) => 24 * 3_600_000,
            At::Time(..) => 0,
        })
    }

    /// The events of one number, as items: those ahead, and the `known` ones wherever they are now.
    /// `None` when their times cannot be read, or are too many.
    fn items(
        &self,
        uid: &str,
        events: &[&Event],
        known: &[&Item],
        window: &Window,
        secrets: &Secrets,
    ) -> Option<Vec<Item>> {
        let (changed, whole): (Vec<&Event>, Vec<&Event>) = events
            .iter()
            .copied()
            .partition(|event| event.get("RECURRENCE-ID").is_some());
        // The last word on it, when a file holds several.
        let sequence = |event: &&Event| -> i64 {
            let said = event.get("SEQUENCE");
            said.and_then(|said| said.value.trim().parse().ok())
                .unwrap_or(0)
        };
        let main = whole.into_iter().max_by_key(sequence);
        // Where each is, by its key.
        let mut places: Places = BTreeMap::new();
        // The date of each repeat, by its instant.
        let mut dates: BTreeMap<u64, String> = BTreeMap::new();
        let mut first = None;
        if let Some(main) = main {
            let start = self.time(main, "DTSTART", window)?;
            let length = self.length(main, &start, window)?;
            let repeated = ["RRULE", "RDATE"].iter().any(|n| main.get(n).is_some());
            let walls = match repeated {
                true => self.repeats(main, &start, length, window)?,
                false => vec![start.wall()],
            };
            for wall in walls {
                let when = start.at(wall).lasting(length)?;
                let key = match repeated {
                    true => dated(uid, wall, &places),
                    false => uid.to_owned(),
                };
                dates.insert(when.start, key.clone());
                places.insert(key, (main, when));
            }
            first = Some(start);
        }
        for event in changed {
            let was = self.time(event, "RECURRENCE-ID", window)?;
            let start = self.time(event, "DTSTART", window)?;
            let length = self.length(event, &start, window)?;
            // The repeat it takes the place of: the one at that instant, else that day.
            let wall = first.as_ref().unwrap_or(&start).wall_of(&was)?;
            let key = was
                .ms()
                .and_then(|at| dates.get(&at).cloned())
                .unwrap_or_else(|| dated(uid, wall, &BTreeMap::new()));
            places.insert(key, (event, start.lasting(length)?));
        }
        let keys: BTreeSet<&str> = known.iter().map(|item| item.key.as_str()).collect();
        places.retain(|key, (_, when)| when.is_ahead(window) || keys.contains(key.as_str()));
        if places.len() > MOST_REPEATS {
            return None;
        }
        // What the repeats say is the same: read once.
        let mut said: Option<Item> = None;
        let items = places.into_iter().map(|(key, (event, when))| {
            // One made a repeat, or no repeat any more, is the same event on its day.
            let same = known.iter().find(|was| {
                was.key.contains(DATED) != key.contains(DATED) && was.when == Some(when)
            });
            let item = match main.is_some_and(|main| std::ptr::eq(main, event)) {
                true => said
                    .get_or_insert_with(|| self.item(event, window, secrets))
                    .clone(),
                false => self.item(event, window, secrets),
            };
            Item {
                key: same.map_or(key, |same| same.key.clone()),
                when: Some(when),
                ..item
            }
        });
        Some(items.collect())
    }

    /// The times a repeated event starts at, on its own clocks, in the days ahead.
    fn repeats(
        &self,
        event: &Event,
        start: &At,
        length: u64,
        window: &Window,
    ) -> Option<Vec<DateTime>> {
        let wall = |ms: u64| {
            let zone = match start {
                At::Day(_) => TimeZone::UTC,
                At::Time(_, zone) => zone.clone(),
            };
            let at = Timestamp::from_millisecond(ms as i64).ok()?;
            Some(at.to_zoned(zone).datetime())
        };
        // A day more on each side, whatever the zones: what is not ahead is left out after.
        let from = wall(window.today.saturating_sub(length))?;
        let from = from.checked_sub(1.day()).ok()?;
        let until = wall(window.until)?.checked_add(1.day()).ok()?;
        let mut walls = BTreeSet::from([start.wall()]);
        for rule in event.all("RRULE") {
            walls.extend(rule::dates(&rule.value, start, (from, until), self.until)?);
        }
        let listed = |name| -> Option<Vec<At>> {
            let mut times = Vec::new();
            for property in event.all(name) {
                for value in property.value.split(',').filter(|value| !value.is_empty()) {
                    // A period starts at its first half.
                    let value = value.split('/').next().unwrap_or(value);
                    times.push(self.at(value, property, window)?);
                }
            }
            Some(times)
        };
        for at in listed("RDATE")? {
            walls.insert(start.wall_of(&at)?);
        }
        walls.retain(|wall| (from..=until).contains(wall));
        // A whole day leaves out what starts on it.
        let mut days = BTreeSet::new();
        for at in listed("EXDATE")? {
            match at {
                At::Day(day) => {
                    days.insert(day);
                }
                At::Time(..) => {
                    walls.remove(&start.wall_of(&at)?);
                }
            }
        }
        walls.retain(|wall| !days.contains(&wall.date()));
        Some(walls.into_iter().collect())
    }

    /// What the event says, but its key and when it is.
    fn item(&self, event: &Event, window: &Window, secrets: &Secrets) -> Item {
        let cut = |text: &str, chars: usize| cut(text, chars, secrets);
        let word = |name: &str| {
            let said = cut(event.get(name)?.value.trim(), VALUE_CHARS);
            (!said.is_empty()).then_some(said.to_ascii_uppercase())
        };
        let fact = |name: &str, value: String| Fact {
            name: name.to_owned(),
            value,
            quiet: false,
        };
        let status = word("STATUS");
        let mut facts = vec![
            fact(
                "status",
                match status.as_deref() {
                    Some("TENTATIVE") => "provisional".into(),
                    Some(said) => said.to_lowercase(),
                    None => NOT_GIVEN.into(),
                },
            ),
            fact(
                "time",
                match word("TRANSP").as_deref() {
                    Some("TRANSPARENT") => "free",
                    Some("OPAQUE") => "busy",
                    _ => NOT_GIVEN,
                }
                .into(),
            ),
        ];
        // What Outlook adds beside.
        if let Some(said) = word("X-MICROSOFT-CDO-BUSYSTATUS") {
            let said = match said.as_str() {
                "TENTATIVE" => "provisional".to_owned(),
                "OOF" => "out of the office".to_owned(),
                "WORKINGELSEWHERE" => "working elsewhere".to_owned(),
                _ => said.to_lowercase(),
            };
            facts.push(fact("in Outlook", said));
        }
        if let Some(place) = event.text("LOCATION") {
            facts.push(fact("place", cut(&place.replace('\n', ", "), VALUE_CHARS)));
        }
        let people: Vec<(&str, &'static str)> = event.all("ATTENDEE").map(person).collect();
        facts.push(fact(
            "people",
            match people.is_empty() {
                true => NOT_GIVEN.into(),
                false => {
                    // In one order, as a server may give another at each read.
                    let names: BTreeSet<&str> = people.iter().map(|(name, _)| *name).collect();
                    let names: Vec<&str> = names.into_iter().collect();
                    cut(&names.join(", "), NOTES_CHARS)
                }
            },
        ));
        if !people.is_empty() {
            let answers: BTreeSet<String> = people
                .iter()
                .map(|(name, answer)| format!("{name}: {answer}"))
                .collect();
            let answers: Vec<String> = answers.into_iter().collect();
            facts.push(Fact {
                quiet: true,
                ..fact("answers", cut(&answers.join(", "), NOTES_CHARS))
            });
        }
        if let Some(by) = event.get("ORGANIZER") {
            facts.push(Fact {
                quiet: true,
                ..fact("organised by", cut(person(by).0, VALUE_CHARS))
            });
        }
        if let Some(notes) = event.text("DESCRIPTION") {
            facts.push(fact("notes", cut(&notes, NOTES_CHARS)));
        }
        Item {
            title: event.text("SUMMARY").map_or_else(
                || "(no title)".to_owned(),
                |title| cut(&title.replace('\n', " "), VALUE_CHARS),
            ),
            gone: status.as_deref() == Some("CANCELLED"),
            made_at: self.time(event, "CREATED", window).and_then(|at| at.ms()),
            facts,
            ..Item::default()
        }
    }
}

/// Each event of one number, by its key, and when it is.
type Places<'a> = BTreeMap<String, (&'a Event, When)>;

/// The key of the repeat of `uid` at `wall`: its date, and its hour too for a second one of a day.
fn dated(uid: &str, wall: DateTime, taken: &Places) -> String {
    let day = format!("{uid}{DATED}{}", wall.date());
    match taken.contains_key(&day) {
        true => format!("{day} {}", wall.time()),
        false => day,
    }
}

/// Someone of an event: their name, or their address when they have none, and their answer.
fn person(property: &Property) -> (&str, &'static str) {
    let address = property.value.trim();
    let address = address
        .get(..7)
        .filter(|scheme| scheme.eq_ignore_ascii_case("mailto:"))
        .map_or(address, |_| &address[7..]);
    let name = property
        .parameter("CN")
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .unwrap_or(address);
    let answer = match property.parameter("PARTSTAT").map(str::to_ascii_uppercase) {
        Some(said) if said == "ACCEPTED" => "accepted",
        Some(said) if said == "DECLINED" => "refused",
        Some(said) if said == "TENTATIVE" => "perhaps",
        Some(said) if said == "DELEGATED" => "sent someone else",
        Some(said) if said == "NEEDS-ACTION" => "no answer yet",
        _ => "answer not given",
    };
    (name, answer)
}

/// `text` cut at `chars`, masked before: a cut through a secret would leave a part of it, which
/// nothing knows any more.
fn cut(text: &str, chars: usize, secrets: &Secrets) -> String {
    let (masked, more) = match text.char_indices().nth(chars + AROUND_CHARS) {
        Some((at, _)) => (secrets.mask(&secrets.mask_cut_end(&text[..at])), true),
        None => (secrets.mask(text), false),
    };
    match masked.char_indices().nth(chars) {
        Some((at, _)) => format!("{}…", &masked[..at]),
        None if more => format!("{masked}…"),
        None => masked,
    }
}

/// The lines of the file, each put back in one: a long one is folded, the next starting with a
/// space, which may cut a character in two. So bytes first, then text.
fn unfolded(bytes: &[u8]) -> Vec<String> {
    let bytes = bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(bytes);
    let mut lines: Vec<Vec<u8>> = Vec::new();
    for line in bytes.split(|byte| *byte == b'\n') {
        let line = line.strip_suffix(b"\r").unwrap_or(line);
        match (line.first(), lines.last_mut()) {
            (Some(b' ' | b'\t'), Some(last)) => last.extend_from_slice(&line[1..]),
            _ => lines.push(line.to_vec()),
        }
    }
    lines
        .into_iter()
        .map(|line| String::from_utf8_lossy(&line).into_owned())
        .collect()
}

/// The zone a file describes by its parts, each summer's or not: the rule in force last. Outlook
/// names its zones as Windows does, which no database of zones knows, and describes each.
fn described(parts: &[(bool, Event)]) -> Option<TimeZone> {
    let last = |summer: bool| {
        parts
            .iter()
            .filter(|(is, _)| *is == summer)
            .map(|(_, part)| part)
            .max_by_key(|part| part.get("DTSTART").map(|start| start.value.clone()))
    };
    let offset = |part: &Event| {
        let said = part.get("TZOFFSETTO")?.value.trim().to_owned();
        let (sign, digits) = match said.strip_prefix('-') {
            Some(digits) => (-1, digits.to_owned()),
            None => (1, said.trim_start_matches('+').to_owned()),
        };
        let two = |at: usize| match digits.get(at..at + 2) {
            Some(two) => two.parse::<i32>().ok(),
            None => (at == 4).then_some(0),
        };
        Some(sign * (two(0)? * 3600 + two(2)? * 60 + two(4)?))
    };
    // When its rule has it start each year, as a time zone's own words write it: `M3.5.0/2`.
    let begins = |part: &Event| {
        let rule = part.get("RRULE")?.value.to_ascii_uppercase();
        if rule.contains("UNTIL=") {
            return None;
        }
        let of = |name: &str| {
            rule.split(';')
                .find_map(|p| p.strip_prefix(name)?.strip_prefix('='))
        };
        let start = DateTime::strptime("%Y%m%dT%H%M%S", &part.get("DTSTART")?.value).ok()?;
        let month: i8 = of("BYMONTH").map_or(Some(start.month()), |m| m.parse().ok())?;
        let day = of("BYDAY")?;
        let (nth, day) = day.split_at_checked(day.len().checked_sub(2)?)?;
        let day = ["SU", "MO", "TU", "WE", "TH", "FR", "SA"]
            .iter()
            .position(|name| *name == day)?;
        let week = match (nth.trim_start_matches('+'), of("BYMONTHDAY")) {
            ("-1", _) => 5,
            ("", Some(days)) => (days.split(',').next()?.parse::<i8>().ok()? - 1) / 7 + 1,
            (nth, _) => nth.parse().ok().filter(|nth| (1..=5).contains(nth))?,
        };
        let (hour, minute) = (start.hour(), start.minute());
        Some(format!("M{month}.{week}.{day}/{hour}:{minute:02}"))
    };
    let standard = last(false).or_else(|| last(true))?;
    let base = offset(standard)?;
    let fixed = || Offset::from_seconds(base).ok().map(TimeZone::fixed);
    let Some((summer, more, ends)) = last(true)
        .zip(begins(standard))
        .and_then(|(summer, ends)| Some((begins(summer)?, offset(summer)?, ends)))
    else {
        return fixed();
    };
    // There, an offset is what is added to the clocks to have UTC's.
    let written = |seconds: i32| {
        let sign = if seconds > 0 { "-" } else { "" };
        let seconds = seconds.abs();
        format!("{sign}{}:{:02}", seconds / 3600, seconds % 3600 / 60)
    };
    let rule = format!(
        "<STD>{}<DST>{},{summer},{ends}",
        written(base),
        written(more)
    );
    TimeZone::posix(&rule).ok().or_else(fixed)
}

/// The dates of a rule, by the crate `rrule`, on a wall calendar with no zone.
mod rule {
    use std::time::Instant;

    use chrono::{Datelike, NaiveDate, TimeZone as _, Timelike};
    use jiff::civil::DateTime;
    use jiff::tz::TimeZone;
    use rrule::{Frequency, RRule, RRuleSet, Tz, Unvalidated};

    use super::At;

    /// The most dates walked in one rule, from its start: each day for more than two centuries.
    const MOST_WALKED: usize = 100_000;
    /// The longest rule read: one that lists each minute and second of the day makes millions of
    /// dates at once, before the first is given.
    const RULE_BYTES: usize = 300;

    fn theirs(wall: DateTime) -> Option<chrono::DateTime<Tz>> {
        let date = NaiveDate::from_ymd_opt(
            wall.year().into(),
            wall.month().try_into().ok()?,
            wall.day().try_into().ok()?,
        )?;
        let time = date.and_hms_opt(
            wall.hour().try_into().ok()?,
            wall.minute().try_into().ok()?,
            wall.second().try_into().ok()?,
        )?;
        Some(Tz::UTC.from_utc_datetime(&time))
    }

    fn ours(at: &chrono::DateTime<Tz>) -> Option<DateTime> {
        DateTime::new(
            at.year().try_into().ok()?,
            at.month().try_into().ok()?,
            at.day().try_into().ok()?,
            at.hour().try_into().ok()?,
            at.minute().try_into().ok()?,
            at.second().try_into().ok()?,
            0,
        )
        .ok()
    }

    /// The starts `rule` gives an event that starts at `start`, between `from` and `until`. `None`
    /// for a rule that cannot be read, or not before `stop`.
    pub(super) fn dates(
        rule: &str,
        start: &At,
        (from, until): (DateTime, DateTime),
        stop: Instant,
    ) -> Option<Vec<DateTime>> {
        if rule.len() > RULE_BYTES {
            return None;
        }
        let begins = theirs(start.wall())?;
        let mut parts = Vec::new();
        for part in rule.trim().split(';').filter(|part| !part.is_empty()) {
            match part.split_once('=') {
                Some((name, value)) if name.eq_ignore_ascii_case("UNTIL") => {
                    let last = last(value, start)?;
                    // Over before it began: a repeat cut where another took it on.
                    if last < start.wall() {
                        return Some(Vec::new());
                    }
                    parts.push(last.strftime("UNTIL=%Y%m%dT%H%M%SZ").to_string());
                }
                _ => parts.push(part.to_owned()),
            }
        }
        let rule: RRule<Unvalidated> = parts.join(";").parse().ok()?;
        let rule = rule.validate(begins).ok()?;
        // No meeting comes back each minute, and what looks for the next one is not bounded there.
        if matches!(rule.get_freq(), Frequency::Minutely | Frequency::Secondly) {
            return None;
        }
        let (from, until) = (theirs(from)?, theirs(until)?);
        let mut dates = Vec::new();
        // Walked from its start whatever the days asked for.
        for (walked, at) in RRuleSet::new(begins)
            .rrule(rule)
            .limit()
            .into_iter()
            .enumerate()
        {
            if at > until {
                break;
            }
            if walked >= MOST_WALKED || Instant::now() > stop {
                return None;
            }
            if at >= from {
                dates.push(ours(&at)?);
            }
        }
        Some(dates)
    }

    /// `UNTIL` on the wall of the event: a file gives it in UTC for an event on the clocks of a zone,
    /// and a day is its whole.
    fn last(value: &str, start: &At) -> Option<DateTime> {
        let value = value.trim();
        if value.len() == 8 {
            let day = jiff::civil::Date::strptime("%Y%m%d", value).ok()?;
            return Some(day.at(23, 59, 59, 0));
        }
        let wall = DateTime::strptime("%Y%m%dT%H%M%S", value.trim_end_matches(['Z', 'z'])).ok()?;
        match value.ends_with(['Z', 'z']) {
            true => start.wall_of(&At::Time(wall, TimeZone::UTC)),
            false => Some(wall),
        }
    }
}

#[cfg(test)]
mod tests {
    use flottille_core::follow::{Change, Read, compared};

    use super::*;

    fn zone(name: &str) -> TimeZone {
        TimeZone::get(name).unwrap()
    }

    /// Two months from Monday 1 March 2027, in Paris: its clocks go forward on the 28th.
    fn window() -> Window {
        from("2027-03-01 08:00", "Europe/Paris")
    }

    fn from(at: &str, named: &str) -> Window {
        let at = flottille_core::wake::parse(at).unwrap();
        let (now, _) = flottille_core::wake::instant(at, &zone(named)).unwrap();
        Window::from(now, zone(named))
    }

    fn file(events: &[&str]) -> String {
        let events = events
            .iter()
            .map(|e| format!("BEGIN:VEVENT\n{e}\nEND:VEVENT\n"));
        format!(
            "BEGIN:VCALENDAR\n{}END:VCALENDAR\n",
            events.collect::<String>()
        )
    }

    fn read(bytes: &[u8], known: &[Item], window: &Window) -> Result<Found, Trouble> {
        let found = crate::follows::understood(crate::follows::READERS, None, bytes, known, window);
        found.map(|(_, found)| found)
    }

    /// The items of `file`, or `None` when it is still being read after a while: whoever writes it
    /// must not hold the daemon.
    fn in_time(file: String) -> Option<Vec<Item>> {
        let (done, answer) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let found = read(file.as_bytes(), &[], &window());
            let _ = done.send(found.map_or_else(|trouble| panic!("{trouble:?}"), |f| f.items));
        });
        answer.recv_timeout(Duration::from_secs(40)).ok()
    }

    fn items(file: &str, known: &[Item], window: &Window) -> Vec<Item> {
        assert!(Calendar.is(file.as_bytes()));
        let read = read(file.as_bytes(), known, window);
        let mut items = read
            .map_err(|trouble| format!("{trouble:?}"))
            .unwrap()
            .items;
        items.sort_by_key(|item| item.when.unwrap().start);
        items
    }

    fn said(items: &[Item], window: &Window) -> Vec<String> {
        let line =
            |item: &Item| format!("{} {}", item.title, item.when.unwrap().said(&window.zone));
        items.iter().map(line).collect()
    }

    fn fact<'a>(item: &'a Item, name: &str) -> &'a str {
        let fact = item.facts.iter().find(|fact| fact.name == name);
        fact.map_or("", |fact| &fact.value)
    }

    /// The lines the file `after` makes of the file `before`.
    fn changes(before: &str, after: &str) -> Vec<String> {
        let window = window();
        let known = items(before, &[], &window);
        let found = read(after.as_bytes(), &known, &window).unwrap();
        let last = Read {
            at: Some(window.now),
            until: window.until,
            ..Read::default()
        };
        let (_, changes) = compared(&known, Some(&last), found, &window);
        let line = |change: &Change| change.line(&window.zone, |text| text.to_owned());
        changes.iter().map(line).collect()
    }

    const TALK: &str = "UID:a\nSUMMARY:Talk\nDTSTART;TZID=Europe/Paris:20270310T090000\n\
        DTEND;TZID=Europe/Paris:20270310T100000";

    #[test]
    fn how_an_event_stands_is_said_as_the_file_says_it_and_a_change_of_it_is_told() {
        let bare = items(&file(&[TALK]), &[], &window()).remove(0);
        for name in ["status", "time", "people"] {
            assert_eq!(fact(&bare, name), "not given", "{name}");
        }
        assert_eq!(fact(&bare, "in Outlook"), "");

        let with = |more: &str| file(&[&format!("{TALK}\n{more}")]);
        let before = with("STATUS:TENTATIVE\nTRANSP:OPAQUE");
        assert_eq!(
            changes(&before, &with("STATUS:CONFIRMED\nTRANSP:TRANSPARENT")),
            ["Changed: Talk, Wed 10 Mar, 9:00; status: provisional → confirmed; time: busy → free"]
        );
        let outlook = |said: &str| with(&format!("X-MICROSOFT-CDO-BUSYSTATUS:{said}"));
        assert_eq!(
            changes(&outlook("TENTATIVE"), &outlook("OOF")),
            ["Changed: Talk, Wed 10 Mar, 9:00; in Outlook: provisional → out of the office"]
        );
        assert_eq!(
            changes(&before, &with("STATUS:CANCELLED")),
            ["Cancelled: Talk, Wed 10 Mar, 9:00"]
        );
        // An answer of someone is read, and is no news.
        let lena = |said: &str| {
            with(&format!(
                "ATTENDEE;CN=Lena;PARTSTAT={said}:mailto:l@x.example"
            ))
        };
        assert!(changes(&lena("NEEDS-ACTION"), &lena("ACCEPTED")).is_empty());
        let read = items(&lena("ACCEPTED"), &[], &window()).remove(0);
        assert_eq!(fact(&read, "answers"), "Lena: accepted");
        assert_eq!(
            changes(&with(""), &lena("ACCEPTED")),
            ["Changed: Talk, Wed 10 Mar, 9:00; people: not given → Lena"]
        );
    }

    const WEEKLY: &str = "UID:w\nSUMMARY:Review\nDTSTART;TZID=Europe/Paris:20260105T100000\n\
        DTEND;TZID=Europe/Paris:20260105T110000\nRRULE:FREQ=WEEKLY;BYDAY=MO";

    #[test]
    fn a_weekly_meeting_keeps_its_hour_when_the_clocks_change_with_one_moved_and_one_cancelled() {
        let moved = "UID:w\nSUMMARY:Review\nRECURRENCE-ID;TZID=Europe/Paris:20270315T100000\n\
            DTSTART;TZID=Europe/Paris:20270316T140000\nDTEND;TZID=Europe/Paris:20270316T150000";
        let left = format!("{WEEKLY}\nEXDATE;TZID=Europe/Paris:20270322T100000");
        let window = window();
        let read = items(&file(&[&left, moved]), &[], &window);
        assert_eq!(
            said(&read, &window),
            [
                "Review Mon 1 Mar, 10:00",
                "Review Mon 8 Mar, 10:00",
                "Review Tue 16 Mar, 14:00",
                "Review Mon 29 Mar, 10:00",
                "Review Mon 5 Apr, 10:00",
                "Review Mon 12 Apr, 10:00",
                "Review Mon 19 Apr, 10:00",
                "Review Mon 26 Apr, 10:00",
            ]
        );
        // Told as what they are: the date of a repeat names it.
        assert_eq!(
            changes(&file(&[WEEKLY]), &file(&[&left, moved])),
            [
                "Moved: Review, Mon 15 Mar, 10:00 → Tue 16 Mar, 14:00",
                "Cancelled: Review, Mon 22 Mar, 10:00",
            ]
        );
        // The same one, its date written in UTC: once at 9:00 there, once at 8:00.
        for (at, day) in [
            ("20270315T090000Z", "15 Mar"),
            ("20270405T080000Z", "5 Apr"),
        ] {
            let one = format!(
                "UID:w\nSUMMARY:Review\nRECURRENCE-ID:{at}\nSTATUS:CANCELLED\nDTSTART:{at}"
            );
            assert_eq!(
                changes(&file(&[WEEKLY]), &file(&[WEEKLY, &one])),
                [format!("Cancelled: Review, Mon {day}, 10:00")]
            );
        }
        // Another hour for all of them is each moved, never cancelled and new.
        let later = WEEKLY.replace("T100000", "T103000");
        let lines = changes(&file(&[WEEKLY]), &file(&[&later]));
        assert_eq!(lines.len(), 9, "{lines:?}");
        assert_eq!(lines[0], "Moved: Review, Mon 1 Mar, 10:00 → 10:30");
    }

    #[test]
    fn rules_are_unfolded_as_the_standard_says() {
        let window = window();
        let starts = |more: &str| {
            let event = format!("UID:r\nSUMMARY:R\n{more}");
            let read = items(&file(&[&event]), &[], &window);
            let days = read
                .iter()
                .map(|item| item.when.unwrap().said(&window.zone));
            days.map(|day| day.split_once(' ').unwrap().1.to_owned())
                .collect::<Vec<_>>()
        };
        let at = "DTSTART;TZID=Europe/Paris:20270302T090000";
        for (rule, days) in [
            (
                "FREQ=DAILY;COUNT=3",
                &["2 Mar, 9:00", "3 Mar, 9:00", "4 Mar, 9:00"][..],
            ),
            // The last one is at its very end, said in UTC, after the clocks changed too.
            (
                "FREQ=WEEKLY;INTERVAL=2;UNTIL=20270330T070000Z",
                &["2 Mar, 9:00", "16 Mar, 9:00", "30 Mar, 9:00"],
            ),
            (
                "FREQ=WEEKLY;INTERVAL=2;UNTIL=20270330T065959Z",
                &["2 Mar, 9:00", "16 Mar, 9:00"],
            ),
            (
                "FREQ=WEEKLY;BYDAY=TU;UNTIL=20270309",
                &["2 Mar, 9:00", "9 Mar, 9:00"],
            ),
            // The first Tuesday, and the last working day, of each month.
            ("FREQ=MONTHLY;BYDAY=1TU", &["2 Mar, 9:00", "6 Apr, 9:00"]),
            (
                "FREQ=MONTHLY;BYDAY=MO,TU,WE,TH,FR;BYSETPOS=-1",
                &["2 Mar, 9:00", "31 Mar, 9:00"],
            ),
            ("FREQ=YEARLY", &["2 Mar, 9:00"]),
        ] {
            assert_eq!(starts(&format!("{at}\nRRULE:{rule}")), days, "{rule}");
        }
        // One that began long ago, its day not in each month: the 31st.
        assert_eq!(
            starts("DTSTART;TZID=Europe/Paris:20200131T090000\nRRULE:FREQ=MONTHLY"),
            ["31 Mar, 9:00"]
        );
        // Over before the days ahead, and a rule that ends before it starts.
        assert!(starts("DTSTART:20200101T090000Z\nRRULE:FREQ=DAILY;COUNT=9").is_empty());
        assert_eq!(
            starts(&format!("{at}\nRRULE:FREQ=DAILY;UNTIL=20270101")),
            ["2 Mar, 9:00"]
        );
        // A birthday, of long before the clocks of computers.
        assert_eq!(
            starts("DTSTART;VALUE=DATE:19650312\nDTEND;VALUE=DATE:19650313\nRRULE:FREQ=YEARLY"),
            ["12 Mar"]
        );
        // Dates added by hand.
        assert_eq!(
            starts(&format!(
                "{at}\nRDATE;TZID=Europe/Paris:20270304T090000,20270305T180000"
            )),
            ["2 Mar, 9:00", "4 Mar, 9:00", "5 Mar, 18:00"]
        );
    }

    #[test]
    fn a_whole_day_and_a_repeated_one_are_days_whatever_the_zone() {
        let day = "UID:d\nSUMMARY:Holiday\nDTSTART;VALUE=DATE:20270329\nDTEND;VALUE=DATE:20270331";
        let weekly = "UID:e\nSUMMARY:Bins\nDTSTART;VALUE=DATE:20270302\nRRULE:FREQ=WEEKLY;COUNT=2\n\
            EXDATE;VALUE=DATE:20270309";
        for zone in ["Europe/Paris", "America/New_York", "Pacific/Auckland"] {
            let window = from("2027-03-01 08:00", zone);
            let read = items(&file(&[day, weekly]), &[], &window);
            assert_eq!(
                said(&read, &window),
                ["Bins Tue 2 Mar", "Holiday Mon 29 Mar"],
                "{zone}"
            );
            assert!(read[1].when.unwrap().day);
        }
        let longer = day.replace("20270331", "20270401");
        assert_eq!(
            changes(&file(&[day]), &file(&[&longer])),
            ["Moved: Holiday, Mon 29 Mar, until Wed 31 Mar"]
        );
    }

    #[test]
    fn an_event_of_another_zone_is_on_the_clocks_of_the_user() {
        let window = window();
        let at = |start: &str| {
            let event = format!("UID:z\nSUMMARY:Z\n{start}\nDURATION:PT1H30M");
            let item = items(&file(&[&event]), &[], &window).remove(0);
            let when = item.when.unwrap();
            assert_eq!(when.end - when.start, 90 * 60_000);
            when.said(&window.zone)
        };
        // New York's clocks go forward two weeks before Paris's.
        assert_eq!(
            at("DTSTART;TZID=America/New_York:20270310T090000"),
            "Wed 10 Mar, 15:00"
        );
        assert_eq!(
            at("DTSTART;TZID=America/New_York:20270317T090000"),
            "Wed 17 Mar, 14:00"
        );
        assert_eq!(at("DTSTART:20270310T080000Z"), "Wed 10 Mar, 9:00");
        assert_eq!(
            at("DTSTART:20270310T090000"),
            "Wed 10 Mar, 9:00",
            "of no zone"
        );
        assert_eq!(
            at("DTSTART;TZID=/example.org/20270101_1/Europe/London:20270310T090000"),
            "Wed 10 Mar, 10:00"
        );
        // An hour the clocks go over, and one that comes twice.
        assert_eq!(
            at("DTSTART;TZID=Europe/Paris:20270328T023000"),
            "Sun 28 Mar, 3:30"
        );
    }

    #[test]
    fn a_zone_only_the_file_knows_is_the_one_it_describes() {
        let zones = |name: &str, summer: &str| {
            format!(
                "BEGIN:VTIMEZONE\nTZID:{name}\nBEGIN:STANDARD\nDTSTART:16010101T030000\n\
                 TZOFFSETFROM:+0200\nTZOFFSETTO:+0100\n\
                 RRULE:FREQ=YEARLY;INTERVAL=1;BYDAY=-1SU;BYMONTH=10\nEND:STANDARD\n{summer}\
                 END:VTIMEZONE\n"
            )
        };
        let summer = "BEGIN:DAYLIGHT\nDTSTART:16010101T020000\nTZOFFSETFROM:+0100\n\
            TZOFFSETTO:+0200\nRRULE:FREQ=YEARLY;INTERVAL=1;BYDAY=-1SU;BYMONTH=3\nEND:DAYLIGHT\n";
        let window = from("2027-03-01 08:00", "UTC");
        for (described, after) in [
            (zones("Head office", summer), "7:00"),
            (zones("Head office", ""), "8:00"),
        ] {
            let file = file(&[
                "UID:a\nSUMMARY:A\nDTSTART;TZID=Head office:20270310T090000",
                "UID:b\nSUMMARY:B\nDTSTART;TZID=\"Head office\":20270330T090000",
            ])
            .replacen("BEGIN:VEVENT", &format!("{described}BEGIN:VEVENT"), 1);
            let read = items(&file, &[], &window);
            assert_eq!(
                said(&read, &window),
                [
                    "A Wed 10 Mar, 8:00".to_owned(),
                    format!("B Tue 30 Mar, {after}")
                ]
            );
        }
    }

    #[test]
    fn one_made_a_repeat_stays_the_same_event() {
        let weekly = format!("{TALK}\nRRULE:FREQ=WEEKLY;COUNT=3");
        let (once, repeated) = (file(&[TALK]), file(&[&weekly]));
        let new = ["New: Talk, Wed 17 Mar, 9:00", "New: Talk, Wed 24 Mar, 9:00"];
        assert_eq!(changes(&once, &repeated), new);
        // Read again, it is still.
        let window = window();
        let first = items(&once, &[], &window);
        let then = items(&repeated, &first, &window);
        let keys = |items: &[Item]| items.iter().map(|i| i.key.clone()).collect::<Vec<_>>();
        assert_eq!(keys(&items(&repeated, &then, &window)), keys(&then));
        let lines = changes(&repeated, &once);
        assert_eq!(lines, new.map(|line| line.replace("New", "Cancelled")));
    }

    #[test]
    fn long_lines_are_put_back_together_even_cut_inside_a_character() {
        let whole = "SUMMARY:Réunion d’équipe\\, salle 4\\; à midi";
        let mut folded = b"BEGIN:VCALENDAR\r\nBEGIN:VEVENT\r\nUID:u\r\n".to_vec();
        for (at, byte) in whole.bytes().enumerate() {
            folded.push(byte);
            if at % 7 == 6 {
                folded.extend_from_slice(b"\r\n ");
            }
        }
        folded.extend_from_slice(
            b"\r\nDTSTART:20270310T090000Z\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n\r\n",
        );
        let found = read(&folded, &[], &window()).unwrap();
        assert_eq!(found.items[0].title, "Réunion d’équipe, salle 4; à midi");
    }

    #[test]
    fn a_file_cut_anywhere_is_never_read_as_whole() {
        let whole = file(&[TALK, WEEKLY]);
        let whole = whole.trim_end();
        for at in "BEGIN:VCALENDAR".len()..whole.len() {
            let read = read(&whole.as_bytes()[..at], &[], &window());
            assert_eq!(read.err(), Some(Trouble::Cut), "at {at}");
        }
        assert!(read(whole.as_bytes(), &[], &window()).is_ok());
    }

    #[test]
    fn an_event_that_cannot_be_read_stays_as_it_was_known() {
        for broken in [
            TALK.replace("20270310T090000", "someday"),
            format!("{TALK}\nRRULE:FREQ=NEVER"),
        ] {
            assert!(
                changes(&file(&[TALK]), &file(&[&broken])).is_empty(),
                "{broken}"
            );
        }
    }

    #[test]
    fn a_rule_that_never_rests_is_not_understood_alone() {
        let every = |start: &str, rule: &str| {
            format!("UID:s\nSUMMARY:S\nDTSTART:{start}\nRRULE:FREQ={rule}")
        };
        let all = |most: u32| {
            (0..most)
                .map(|n| n.to_string())
                .collect::<Vec<_>>()
                .join(",")
        };
        let each = format!(
            "YEARLY;BYDAY=MO,TU,WE,TH,FR,SA,SU;BYHOUR={};BYMINUTE={};BYSECOND={}",
            all(24),
            all(60),
            all(60)
        );
        let known = file(&[TALK, &every("20270310T090000Z", "DAILY;COUNT=2")]);
        for rule in [
            every("20270301T080000Z", "SECONDLY"),
            every("20200101T000000Z", "SECONDLY"),
            every("20270301T080000Z", "HOURLY"),
            every("16010101T000000Z", "HOURLY"),
            every("20270301T080000Z", &each),
        ] {
            let read = in_time(file(&[TALK, &rule]));
            let read = read.unwrap_or_else(|| panic!("still read: {rule}"));
            let titles: Vec<&str> = read.iter().map(|item| item.title.as_str()).collect();
            assert_eq!(titles, ["Talk"], "{rule}");
        }
        // What it was before stays, and nothing of it is told.
        let after = file(&[TALK, &every("20270301T080000Z", "MINUTELY")]);
        assert!(changes(&known, &after).is_empty());
        // Each of them is little, and all of them no more than what a file is given.
        let many: Vec<String> = (0..2_000)
            .map(|n| every("19000101T000000Z", "HOURLY").replace("UID:s", &format!("UID:{n}")))
            .collect();
        let mut many: Vec<&str> = many.iter().map(String::as_str).collect();
        many.push(TALK);
        assert_eq!(in_time(file(&many)).expect("many rules in time").len(), 1);
    }

    #[test]
    fn a_calendar_of_too_many_events_is_refused() {
        let many: Vec<String> = (0..=MOST_ITEMS)
            .map(|n| TALK.replace("UID:a", &format!("UID:{n}")))
            .collect();
        let many: Vec<&str> = many.iter().map(String::as_str).collect();
        let refused = read(file(&many).as_bytes(), &[], &window());
        assert_eq!(refused.err(), Some(Trouble::TooLarge));
    }

    #[test]
    fn a_file_made_to_take_long_is_read_in_time() {
        let hours = |more: &str| {
            format!(
                "UID:h\nSUMMARY:H\nDTSTART:20270310T090000Z\nRRULE:FREQ=HOURLY;COUNT=400\n{more}"
            )
        };
        let seconds = |many: u32| {
            let at = |n: u32| {
                format!(
                    "200001{:02}T{:02}{:02}{:02}Z",
                    1 + n / 86_400,
                    n / 3_600 % 24,
                    n / 60 % 60,
                    n % 60
                )
            };
            (0..many).map(at).collect::<Vec<_>>()
        };
        let guests: String = (0..150_000)
            .map(|n| format!("ATTENDEE;CN=Guest {n}:mailto:g{n}@x.example\n"))
            .collect();
        let moved: Vec<String> = seconds(60_000)
            .iter()
            .map(|at| format!("UID:h\nRECURRENCE-ID:{at}\nDTSTART:{at}"))
            .collect();
        let once = hours("");
        let moved: Vec<&str> = std::iter::once(once.as_str())
            .chain(moved.iter().map(String::as_str))
            .collect();
        let late: Vec<&str> = [
            (
                "a zone of a million parts",
                file(&[&format!(
                    "UID:z\nSUMMARY:Z\nDTSTART;TZID={}:20270310T090000",
                    "a/".repeat(1_000_000)
                )]),
            ),
            (
                "dates added and days left out",
                file(&[&hours(&format!(
                    "RDATE:{}\nEXDATE;VALUE=DATE:{}",
                    seconds(100_000).join(","),
                    vec!["20000301"; 100_000].join(",")
                ))]),
            ),
            ("the guests of each repeat", file(&[&hours(&guests)])),
            ("repeats moved", file(&moved)),
        ]
        .into_iter()
        .filter_map(|(what, file)| in_time(file).is_none().then_some(what))
        .collect();
        assert!(late.is_empty(), "{late:?}");
    }

    #[test]
    fn a_number_and_a_state_of_any_length_are_kept_short() {
        let long = "u".repeat(200_000);
        let event = format!(
            "UID:{long}\nSUMMARY:L\nDTSTART:20270310T090000Z\nRRULE:FREQ=DAILY;COUNT=2\n\
             STATUS:{long}\nX-MICROSOFT-CDO-BUSYSTATUS:{long}"
        );
        let read = items(&file(&[&event]), &[], &window());
        assert_eq!(read.len(), 2);
        assert_ne!(read[0].key, read[1].key);
        for item in &read {
            assert!(item.key.len() < 300, "{}", item.key.len());
            for name in ["status", "in Outlook"] {
                assert!(
                    fact(item, name).chars().count() <= VALUE_CHARS + 1,
                    "{name}"
                );
            }
        }
        // The same one at the next read.
        assert!(changes(&file(&[&event]), &file(&[&event])).is_empty());
    }

    #[test]
    fn a_secret_the_cut_goes_through_leaves_no_part_of_it() {
        flottille_core::secrets::add_vault_value("zqx-s3cret-0123456789abcdef");
        for secret in [
            "zqx-s3cret-0123456789abcdef",
            "ghp_0123456789abcdefghijABCDEFGHIJ012345",
        ] {
            let event = |before: usize, name: &str| {
                format!(
                    "{TALK}\n{name}:{} {secret} and more{}",
                    "x".repeat(before),
                    " y".repeat(9_000)
                )
            };
            for (name, said, chars) in [
                ("DESCRIPTION", "notes", NOTES_CHARS),
                ("LOCATION", "place", VALUE_CHARS),
            ] {
                let read = items(&file(&[&event(chars - 12, name)]), &[], &window());
                let kept = fact(&read[0], said);
                assert!(!kept.contains(&secret[..8]), "{}", &kept[chars - 20..]);
                assert!(kept.chars().count() <= chars + 1);
            }
        }
    }

    /// Files written as each of the three writes its own, whose events were invented
    /// (`tests/fixtures/calendars`).
    #[test]
    fn a_file_of_google_of_outlook_and_of_apple_is_read() {
        let window = window();
        for (name, text, lines) in [
            (
                "Example team",
                include_str!("../../tests/fixtures/calendars/google.ics"),
                &[
                    "Stand-up Mon 8 Mar, 9:30",
                    "Design review Wed 10 Mar, 14:00",
                    "Stand-up Mon 15 Mar, 11:00",
                    "Trip Thu 18 Mar",
                    "Stand-up Mon 29 Mar, 9:30",
                ][..],
            ),
            (
                "Calendar",
                include_str!("../../tests/fixtures/calendars/outlook.ics"),
                &[
                    "Budget Tue 2 Mar, 10:00",
                    "Away Fri 12 Mar",
                    "Budget Tue 6 Apr, 10:00",
                ],
            ),
            (
                "Home",
                include_str!("../../tests/fixtures/calendars/apple.ics"),
                &[
                    "Dentist Fri 5 Mar, 16:30",
                    "Swimming Sat 27 Mar, 10:00",
                    "Swimming Sat 3 Apr, 10:00",
                ],
            ),
        ] {
            // The repository keeps no CRLF, which they all write.
            let text = text.replace('\n', "\r\n");
            let found = read(text.as_bytes(), &[], &window).unwrap();
            assert_eq!(found.name.as_deref(), Some(name));
            assert!(found.unsure.is_empty(), "{name}");
            let mut read = found.items;
            read.sort_by_key(|item| item.when.unwrap().start);
            assert_eq!(said(&read, &window), lines, "{name}");
        }
    }
}
