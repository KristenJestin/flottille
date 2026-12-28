//! What a bot listens to, as its page says it (`docs/bots.md`, "What it listens to"): a subscription
//! of `bot.listens`, its last sign and its events in words. One rule and the same words for every
//! client, each giving its own clock.

use serde_json::Value;

use crate::message_times::{Moment, clock};

/// What the limit held back is said for as long as the daemon says it: an hour after the last.
const HOUR_MS: u64 = 3_600_000;

/// An event the bot's page shows (`last`).
#[derive(Clone, Debug, PartialEq)]
pub struct Heard {
    pub name: String,
    /// The value of the condition's field in it.
    pub value: Option<String>,
    pub at: u64,
    /// The other machine it was announced on.
    pub machine: Option<String>,
    /// Why it woke nobody: `condition`, `too_many`, `offline`.
    pub held: Option<String>,
    /// How many it stands for.
    pub count: u64,
}

/// What the limit of wakes held back.
#[derive(Clone, Debug, PartialEq)]
pub struct TooMany {
    pub held_back: u64,
    pub since: u64,
    pub woken: u64,
}

/// A subscription of a bot, as `bot.listens` gives it.
#[derive(Clone, Debug, PartialEq)]
pub struct Listen {
    pub id: u64,
    pub title: String,
    pub program: String,
    /// The events it follows, `None` for all of them.
    pub events: Option<Vec<String>>,
    /// The field its condition looks at, and the condition in words (`score < 60`).
    pub field: Option<String>,
    pub only_when: Option<String>,
    pub note: String,
    pub paused: bool,
    /// Its last events, the newest first.
    pub last: Vec<Heard>,
    pub too_many: Option<TooMany>,
    /// How many of the program's announcements were lost, any of which it may wait for, and since
    /// when.
    pub lost: Option<(u64, u64)>,
}

/// The small tag of a row's sign.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tag {
    Paused,
    TooMany,
}

impl Tag {
    pub fn said(self) -> &'static str {
        match self {
            Tag::Paused => "Paused",
            Tag::TooMany => "Too many",
        }
    }
}

fn text_of(value: &Value) -> Option<String> {
    value
        .as_str()
        .filter(|text| !text.trim().is_empty())
        .map(str::to_owned)
}

impl Heard {
    fn of(value: &Value) -> Heard {
        Heard {
            name: text_of(&value["name"]).unwrap_or_default(),
            value: text_of(&value["value"]),
            at: value["at"].as_u64().unwrap_or_default(),
            machine: text_of(&value["machine"]),
            held: text_of(&value["held"]),
            count: value["count"].as_u64().unwrap_or(1),
        }
    }

    /// When it came: `2 h ago`, `on server · 2 h ago` when another machine heard it.
    pub fn when(&self, now: u64) -> String {
        match &self.machine {
            Some(machine) => format!("on {machine} · {}", ago(now, self.at)),
            None => ago(now, self.at),
        }
    }
}

impl Listen {
    /// `None` for one that has no number.
    pub fn of(value: &Value) -> Option<Listen> {
        let too_many = &value["too_many"];
        let lost = &value["lost"];
        Some(Listen {
            id: value["id"].as_u64()?,
            title: text_of(&value["title"]).unwrap_or_default(),
            program: text_of(&value["program"]).unwrap_or_default(),
            events: value["events"]
                .as_array()
                .map(|names| names.iter().filter_map(text_of).collect()),
            field: text_of(&value["condition"]["field"]),
            only_when: text_of(&value["only_when"]),
            note: text_of(&value["note"]).unwrap_or_default(),
            paused: value["paused"] == true,
            last: value["last"]
                .as_array()
                .into_iter()
                .flatten()
                .map(Heard::of)
                .collect(),
            too_many: too_many["held_back"].as_u64().map(|held_back| TooMany {
                held_back,
                since: too_many["since"].as_u64().unwrap_or_default(),
                woken: too_many["woken"].as_u64().unwrap_or_default(),
            }),
            lost: lost["count"].as_u64().zip(lost["since"].as_u64()),
        })
    }

    /// What it listens to: `app.timer · Finished`, `app.printer · all its events`.
    pub fn what(&self) -> String {
        match &self.events {
            Some(names) => format!("{} · {}", self.program, names.join(", ")),
            None => format!("{} · all its events", self.program),
        }
    }

    /// What the limit holds back now.
    fn flood(&self, now: u64) -> Option<&TooMany> {
        let last = self.last.first().map_or(0, |heard| heard.at);
        self.too_many
            .as_ref()
            .filter(|_| now.saturating_sub(last) < HOUR_MS)
    }

    /// The last sign of its row, after its tag when it has one: `2 h ago`, `Nothing heard yet`,
    /// `Now, held back by its condition`. A paused one says only that it is.
    pub fn sign(&self, bot: &str, now: u64) -> (Option<Tag>, String) {
        if self.paused {
            return (Some(Tag::Paused), String::new());
        }
        let Some(last) = self.last.first() else {
            return (None, "Nothing heard yet".into());
        };
        let when = ago(now, last.at);
        if self.flood(now).is_some() {
            return (Some(Tag::TooMany), when);
        }
        let mut when = capitalised(&when);
        match last.held.as_deref() {
            Some("condition") => when.push_str(", held back by its condition"),
            Some("offline") => when.push_str(&format!(", told once {bot} is back")),
            _ => {}
        }
        (None, when)
    }

    /// An event of its list: the value its condition looks at when there is one (`score 51`), after
    /// the event's name when it follows several, else the name; and that it was held back.
    pub fn heard(&self, heard: &Heard) -> String {
        let one = self.events.as_ref().is_some_and(|names| names.len() == 1);
        let mut said = match (&self.field, &heard.value) {
            (Some(field), Some(value)) if one => format!("{field} {value}"),
            (Some(field), Some(value)) => format!("{}, {field} {value}", heard.name),
            _ => heard.name.clone(),
        };
        match (&heard.held, heard.count) {
            (Some(_), 0 | 1) => said.push_str(", held back"),
            (Some(_), count) => said.push_str(&format!(", {count} held back")),
            (None, 0 | 1) => {}
            (None, count) => said.push_str(&format!(", {count} times")),
        }
        said
    }

    /// Its last events, each under a key it keeps as the list goes on: what the limit holds back is
    /// one row whose time and count move, and two of one name at once are counted from the oldest.
    pub fn keyed(&self) -> Vec<(String, &Heard)> {
        let mut rows: Vec<(String, &Heard)> = Vec::new();
        for heard in self.last.iter().rev() {
            let key = match heard.held.as_deref() {
                Some("too_many") => format!("{}-many", heard.name),
                _ => format!("{}-{}", heard.name, heard.at),
            };
            let nth = (1..)
                .map(|nth| format!("{key}-{nth}"))
                .find(|key| rows.iter().all(|(taken, _)| taken != key))
                .expect("a number not taken");
            rows.push((nth, heard));
        }
        rows.reverse();
        rows
    }

    /// The sentence of a flood: `41 held back in an hour: Ada was woken 6 times.`
    pub fn flooded(&self, bot: &str, now: Moment, twelve: bool) -> Option<String> {
        let flood = self.flood(now.ms)?;
        let since = match now.ms.saturating_sub(flood.since) < HOUR_MS {
            true => "in an hour".to_owned(),
            false => format!("since {}", clock_of(flood.since, now, twelve)),
        };
        let times = match flood.woken {
            1 => "once".to_owned(),
            times => format!("{times} times"),
        };
        Some(format!(
            "{} held back {since}: {bot} was woken {times}.",
            flood.held_back
        ))
    }

    /// What says that some were lost: `9 more were lost since 14:05: too many at once, or not
    /// readable.`
    pub fn lost_said(&self, now: Moment, twelve: bool) -> Option<String> {
        let (count, since) = self.lost?;
        let more = match count {
            1 => "1 more was".to_owned(),
            count => format!("{count} more were"),
        };
        let since = clock_of(since, now, twelve);
        Some(format!(
            "{more} lost since {since}: too many at once, or not readable."
        ))
    }
}

/// The time of day of `at`, on the clock `now` is read on.
fn clock_of(at: u64, now: Moment, twelve: bool) -> String {
    clock(Moment { ms: at, ..now }, twelve)
}

/// What says that the bot's machine hears no program itself: the others' still reach the bot.
pub fn deaf_said(machine: &str, bot: &str) -> String {
    format!("{machine} hears no program itself: {bot} is woken by what your other machines hear.")
}

/// How long ago, in the rail's words: `now`, `5 min ago`, `2 h ago`, `yesterday`, `3 days ago`.
pub fn ago(now: u64, then: u64) -> String {
    let minutes = now.saturating_sub(then) / 60_000;
    match minutes {
        0 => "now".into(),
        1..60 => format!("{minutes} min ago"),
        60..1_440 => format!("{} h ago", minutes / 60),
        1_440..2_880 => "yesterday".into(),
        _ => format!("{} days ago", minutes / 1_440),
    }
}

pub(crate) fn capitalised(text: &str) -> String {
    let mut chars = text.chars();
    chars
        .next()
        .map(|first| first.to_uppercase().chain(chars).collect())
        .unwrap_or_default()
}

/// The spans of `text` between backquotes, and the text without these.
pub fn code_spans(text: &str) -> (String, Vec<std::ops::Range<usize>>) {
    let (mut plain, mut spans) = (String::new(), Vec::new());
    let mut rest = text;
    while let Some((before, (code, after))) = rest
        .split_once('`')
        .and_then(|(before, inside)| Some((before, inside.split_once('`')?)))
    {
        plain.push_str(before);
        spans.push(plain.len()..plain.len() + code.len());
        plain.push_str(code);
        rest = after;
    }
    plain.push_str(rest);
    (plain, spans)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const MINUTE: u64 = 60_000;
    /// 20:00 UTC, 100 days in.
    const NOW: u64 = (100 * 24 + 20) * 60 * MINUTE;

    fn now() -> Moment {
        Moment { ms: NOW, offset: 0 }
    }

    fn event(name: &str, minutes: u64, held: Value, count: u64) -> Value {
        json!({"name": name, "data": "", "value": null, "at": NOW - minutes * MINUTE,
            "machine": null, "held": held, "count": count})
    }

    fn listen(change: Value) -> Listen {
        let mut value = json!({"id": 1, "bot": "b1", "title": "Practice under 60",
            "program": "app.timer", "events": ["Finished"],
            "condition": {"field": "score", "is": "less", "value": 60}, "only_when": "score < 60",
            "note": "", "paused": false, "made_at": 1, "last": [], "too_many": null});
        for (key, change) in change.as_object().unwrap() {
            value[key] = change.clone();
        }
        Listen::of(&value).unwrap()
    }

    #[test]
    fn a_row_says_its_last_sign() {
        let sign = |change: Value| listen(change).sign("Ada", NOW);
        assert_eq!(sign(json!({})), (None, "Nothing heard yet".into()));
        let heard = |held: Value| json!({"last": [event("Finished", 120, held, 1)]});
        assert_eq!(sign(heard(json!(null))), (None, "2 h ago".into()));
        assert_eq!(
            sign(json!({"last": [event("Finished", 0, json!("condition"), 1)]})),
            (None, "Now, held back by its condition".into())
        );
        assert_eq!(
            sign(heard(json!("offline"))),
            (None, "2 h ago, told once Ada is back".into())
        );
        assert_eq!(
            sign(json!({"paused": true, "last": [event("Finished", 120, json!(null), 1)]})),
            (Some(Tag::Paused), String::new())
        );
    }

    #[test]
    fn a_flood_is_said_for_an_hour() {
        let flood = |minutes: u64, since: u64| {
            json!({"events": null, "condition": null, "only_when": null,
                "last": [event("Progress", minutes, json!("too_many"), 41)],
                "too_many": {"held_back": 41, "since": NOW - since * MINUTE, "woken": 6}})
        };
        let flooded = |listen: &Listen| listen.flooded("Ada", now(), false);
        let fresh = listen(flood(5, 30));
        assert_eq!(fresh.what(), "app.timer · all its events");
        assert_eq!(
            fresh.sign("Ada", NOW),
            (Some(Tag::TooMany), "5 min ago".into())
        );
        assert_eq!(fresh.heard(&fresh.last[0]), "Progress, 41 held back");
        assert_eq!(
            flooded(&fresh).unwrap(),
            "41 held back in an hour: Ada was woken 6 times."
        );
        assert_eq!(
            flooded(&listen(flood(5, 300))).unwrap(),
            "41 held back since 15:00: Ada was woken 6 times."
        );
        let past = listen(flood(61, 90));
        assert_eq!(past.sign("Ada", NOW), (None, "1 h ago".into()));
        assert_eq!(flooded(&past), None);
    }

    #[test]
    fn what_was_lost_is_counted() {
        let lost = |lost: Value| listen(json!({"lost": lost})).lost_said(now(), false);
        assert_eq!(lost(json!(null)), None);
        let since = NOW - 5 * MINUTE;
        assert_eq!(
            lost(json!({"count": 1, "since": since})).unwrap(),
            "1 more was lost since 19:55: too many at once, or not readable."
        );
        assert_eq!(
            lost(json!({"count": 9, "since": since})).unwrap(),
            "9 more were lost since 19:55: too many at once, or not readable."
        );
    }

    #[test]
    fn an_event_says_the_value_its_condition_looks_at() {
        let scored = |events: Value, held: Value| {
            let mut heard = event("Finished", 1, held, 1);
            heard["value"] = json!("78");
            let listen = listen(json!({"events": events, "last": [heard]}));
            listen.heard(&listen.last[0])
        };
        assert_eq!(scored(json!(["Finished"]), json!(null)), "score 78");
        assert_eq!(
            scored(json!(["Finished"]), json!("condition")),
            "score 78, held back"
        );
        assert_eq!(scored(json!(null), json!(null)), "Finished, score 78");
        // The field is not in it: its name says what came.
        let bare = listen(json!({"last": [event("Finished", 1, json!("condition"), 1)]}));
        assert_eq!(bare.heard(&bare.last[0]), "Finished, held back");
    }

    #[test]
    fn an_event_of_another_machine_names_it_beside_its_time() {
        let mut heard = event("Finished", 5, json!(null), 1);
        assert_eq!(Heard::of(&heard).when(NOW), "5 min ago");
        heard["machine"] = json!("server");
        assert_eq!(Heard::of(&heard).when(NOW), "on server · 5 min ago");
    }

    #[test]
    fn an_event_keeps_its_key_as_the_list_goes_on() {
        let keys = |last: Value| -> Vec<String> {
            let listen = listen(json!({"last": last}));
            listen.keyed().into_iter().map(|(key, _)| key).collect()
        };
        let (old, twin) = (
            event("Finished", 9, json!(null), 1),
            event("Finished", 9, json!("condition"), 1),
        );
        let before = keys(json!([
            event("Finished", 5, json!("too_many"), 3),
            twin,
            old
        ]));
        assert_eq!(
            before
                .iter()
                .collect::<std::collections::HashSet<_>>()
                .len(),
            3
        );
        // One more is held back: the same rows.
        let after = keys(json!([
            event("Finished", 1, json!("too_many"), 4),
            twin,
            old
        ]));
        assert_eq!(before, after);
    }

    #[test]
    fn the_times_are_said_in_the_rail_s_words() {
        for (minutes, said) in [
            (0, "now"),
            (1, "1 min ago"),
            (59, "59 min ago"),
            (60, "1 h ago"),
            (23 * 60, "23 h ago"),
            (24 * 60, "yesterday"),
            (3 * 24 * 60, "3 days ago"),
        ] {
            assert_eq!(ago(NOW, NOW - minutes * MINUTE), said);
        }
    }

    #[test]
    fn the_code_of_a_note_loses_its_backquotes() {
        let (plain, spans) = code_spans("Read with `timer show`, then `é`: a ` alone");
        assert_eq!(plain, "Read with timer show, then é: a ` alone");
        let code: Vec<&str> = spans.into_iter().map(|span| &plain[span]).collect();
        assert_eq!(code, ["timer show", "é"]);
    }
}
