//! What a bot listens to (`docs/bots.md`, "What it listens to"): a subscription with no end to what
//! another program of the user's announces with bugle, held by the bot and not by one conversation
//! of it, with the events it wants, a condition on their data when it has one, and its own note.

use std::fmt;

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// How often one subscription wakes its bot in an hour: past it, what comes waits, and is told
/// together once the hour has room.
pub const WAKES_AN_HOUR: usize = 6;
pub const HOUR_MS: u64 = 60 * 60 * 1000;
/// How many events one wake tells, the last ones: the others are counted.
pub const MOST_TOLD: usize = 5;
/// How many of the last events its page shows.
pub const MOST_SHOWN: usize = 3;
/// What is kept of the data of an event to show it, in characters.
const SHOWN_CHARS: usize = 300;

/// A bot's subscription to a program.
#[derive(Clone, Debug, PartialEq)]
pub struct Listen {
    pub id: u64,
    pub bot: String,
    pub asked: Asked,
    pub paused: bool,
    pub heard: Heard,
    pub made_at: u64,
}

/// What the bot asked for.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Asked {
    /// A few words the user reads on the bot's page.
    pub title: String,
    /// The program, as it names itself: `app.timer`.
    pub program: String,
    /// The events of it that count; every one when `None`.
    pub events: Option<Vec<String>>,
    pub condition: Option<Condition>,
    /// What the bot tells itself for when it is woken.
    pub note: String,
}

impl Asked {
    pub fn wants(&self, event: &str) -> bool {
        self.events
            .as_ref()
            .is_none_or(|events| events.iter().any(|wanted| wanted == event))
    }

    /// Its events in words: `Finished, Failed`, `all its events`.
    pub fn events_said(&self) -> String {
        match &self.events {
            Some(events) => events.join(", "),
            None => "all its events".to_owned(),
        }
    }
}

/// A condition on one field of an event's data.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Condition {
    /// The field, by its name; one inside another by both, `result.score`.
    pub field: String,
    pub is: Is,
    /// A number or a text.
    pub value: Value,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Is {
    Equal,
    Different,
    Less,
    More,
}

impl Condition {
    /// Why it is no condition to keep.
    pub fn check(&self) -> Result<(), String> {
        let field = &self.field;
        if field.trim() != field || field.is_empty() || field.chars().count() > 100 {
            return Err("a condition names a field of the data, 100 characters at most".into());
        }
        if field.chars().any(char::is_control) {
            return Err("a condition's field is one line".into());
        }
        match (&self.value, self.is) {
            (Value::Number(_), _) => Ok(()),
            (Value::String(text), Is::Equal | Is::Different) => match text.chars().count() {
                0..=200 => Ok(()),
                _ => Err("the text a condition compares with is 200 characters at most".into()),
            },
            (Value::String(_), _) => {
                Err("less and more compare with a number: give value without quotes".into())
            }
            _ => Err("a condition compares with a number or a text".into()),
        }
    }

    /// The field of `data` it looks at, when it is there.
    pub fn field_of<'a>(&self, data: &'a Value) -> Option<&'a Value> {
        data.get(&self.field).or_else(|| {
            self.field
                .split('.')
                .try_fold(data, |inside, name| inside.get(name))
        })
    }

    /// Whether `data` meets it. A field that is missing, or that is not of the type it is compared
    /// with, does not, `different` included.
    pub fn met(&self, data: &Value) -> bool {
        use std::cmp::Ordering;
        let order = match (self.field_of(data), &self.value) {
            (Some(Value::Number(found)), Value::Number(value)) => {
                match (found.as_i64(), value.as_i64()) {
                    // Whole numbers exactly: an identifier may be past what a float tells apart.
                    (Some(found), Some(value)) => Some(found.cmp(&value)),
                    _ => found
                        .as_f64()
                        .zip(value.as_f64())
                        .and_then(|(found, value)| found.partial_cmp(&value)),
                }
            }
            (Some(Value::String(found)), Value::String(value)) => Some(found.cmp(value)),
            _ => None,
        };
        match (order, self.is) {
            (None, _) => false,
            (Some(order), Is::Equal) => order == Ordering::Equal,
            (Some(order), Is::Different) => order != Ordering::Equal,
            (Some(order), Is::Less) => order == Ordering::Less,
            (Some(order), Is::More) => order == Ordering::Greater,
        }
    }
}

impl fmt::Display for Condition {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let sign = match self.is {
            Is::Equal => "=",
            Is::Different => "≠",
            Is::Less => "<",
            Is::More => ">",
        };
        write!(f, "{} {sign} {}", self.field, self.value)
    }
}

/// What came of a subscription lately, and what waits to be told. Every text of it was masked.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Heard {
    /// The last events, the newest first.
    pub last: Vec<Row>,
    /// When it woke its bot in the last hour.
    pub wakes: Vec<u64>,
    pub too_many: Option<TooMany>,
    /// What waits to be told, the oldest first, and how many before those are only counted.
    pub waits: Told,
    /// What its last wake tells, which what comes joins while the bot has not read it.
    pub told: Told,
    pub delivery: Option<String>,
}

/// An event as its page shows it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Row {
    pub name: String,
    /// Its data, cut.
    pub data: String,
    /// The value of the condition's field in it.
    pub value: Option<String>,
    pub at: u64,
    /// The other machine it was announced on.
    pub machine: Option<String>,
    /// Why it woke nobody.
    pub held: Option<Held>,
    /// How many it stands for: those of one name past the limit are one row.
    pub count: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Held {
    /// Its data does not meet the condition: never told.
    Condition,
    /// The bot was woken as often as it is in an hour: told with the next wake.
    TooMany,
    /// The bot's agent failed: told once it is back.
    Offline,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TooMany {
    /// How many were held back.
    pub count: u64,
    /// When the first and the last of them came.
    pub since: u64,
    pub at: u64,
}

/// Events told together: the last ones, and how many before them.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Told {
    pub events: Vec<Said>,
    pub more: u64,
}

/// An event as its bot is told it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Said {
    pub name: String,
    pub data: String,
    pub at: u64,
    pub machine: Option<String>,
}

impl Told {
    pub fn is_empty(&self) -> bool {
        self.events.is_empty()
    }

    pub fn push(&mut self, said: Said) {
        self.events.push(said);
        if self.events.len() > MOST_TOLD {
            self.events.remove(0);
            self.more += 1;
        }
    }

    /// These, then `later`.
    pub fn joined(mut self, later: Told) -> Told {
        // What was only counted of `later` came before its events.
        self.more += later.more;
        later.events.into_iter().for_each(|said| self.push(said));
        self
    }
}

impl Heard {
    /// An event came: a row of its page. One past the limit joins the row of the same name before
    /// it.
    pub fn row(&mut self, row: Row) {
        let row = Row {
            data: row.data.chars().take(SHOWN_CHARS).collect(),
            ..row
        };
        if let Some(first) = self.last.first_mut()
            && row.held == Some(Held::TooMany)
            && first.held == row.held
            && first.name == row.name
        {
            let count = first.count + row.count;
            *first = Row { count, ..row };
            return;
        }
        self.last.insert(0, row);
        self.last.truncate(MOST_SHOWN);
    }

    /// Why what comes now would wait, `None` when it may wake its bot.
    pub fn full(&mut self, now: u64) -> Option<Held> {
        self.wakes.retain(|at| now.saturating_sub(*at) < HOUR_MS);
        (self.wakes.len() >= WAKES_AN_HOUR).then_some(Held::TooMany)
    }

    /// `count` more were held back by the limit.
    pub fn hold(&mut self, count: u64, now: u64) {
        let before = self.held_back(now);
        self.too_many = Some(TooMany {
            count: before.map_or(0, |before| before.count) + count,
            since: before.map_or(now, |before| before.since),
            at: now,
        });
    }

    /// What the limit held back, while the last of it came less than an hour ago.
    pub fn held_back(&self, now: u64) -> Option<TooMany> {
        self.too_many
            .filter(|held| now.saturating_sub(held.at) < HOUR_MS)
    }

    /// What waited is told: its rows are no longer held.
    pub fn let_go(&mut self) {
        for row in &mut self.last {
            if row.held != Some(Held::Condition) {
                row.held = None;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn condition(field: &str, is: Is, value: Value) -> Condition {
        Condition {
            field: field.into(),
            is,
            value,
        }
    }

    #[test]
    fn a_condition_compares_a_number_or_a_text() {
        let data = json!({"score": 51, "ratio": 0.5, "disk": "home",
            "result": {"errors": 3}, "a.b": 1, "id": 9_007_199_254_740_993_i64});
        for (field, is, value, met) in [
            ("score", Is::Less, json!(60), true),
            ("score", Is::Less, json!(51), false),
            ("score", Is::More, json!(50.5), true),
            ("score", Is::Equal, json!(51.0), true),
            ("score", Is::Different, json!(51), false),
            ("ratio", Is::More, json!(0), true),
            ("disk", Is::Equal, json!("home"), true),
            ("disk", Is::Different, json!("root"), true),
            ("result.errors", Is::More, json!(2), true),
            ("a.b", Is::Equal, json!(1), true),
            ("id", Is::Equal, json!(9_007_199_254_740_992_i64), false),
        ] {
            let condition = condition(field, is, value);
            assert!(condition.check().is_ok(), "{condition}");
            assert_eq!(condition.met(&data), met, "{condition}");
        }
    }

    #[test]
    fn a_missing_field_or_one_of_another_type_does_not_meet_it() {
        for data in [
            json!({}),
            json!(null),
            json!([51]),
            json!("score"),
            json!({"score": "51"}),
            json!({"score": null}),
            json!({"score": true}),
            json!({"score": {"of": 51}}),
        ] {
            for is in [Is::Equal, Is::Different, Is::Less, Is::More] {
                assert!(!condition("score", is, json!(60)).met(&data), "{data}");
            }
        }
    }

    #[test]
    fn a_condition_that_compares_nothing_is_refused() {
        for bad in [
            condition("", Is::Equal, json!(1)),
            condition("score", Is::Less, json!("60")),
            condition("score", Is::Equal, json!(null)),
            condition("score", Is::Equal, json!([1])),
        ] {
            assert!(bad.check().is_err(), "{bad}");
        }
    }

    fn row(name: &str, held: Option<Held>) -> Row {
        Row {
            name: name.into(),
            data: "1".into(),
            value: None,
            at: 1,
            machine: None,
            held,
            count: 1,
        }
    }

    #[test]
    fn what_a_flood_holds_back_is_one_row_with_its_count() {
        let mut heard = Heard::default();
        heard.row(row("Started", None));
        heard.row(row("Progress", None));
        for _ in 0..41 {
            heard.row(row("Progress", Some(Held::TooMany)));
        }
        let shown: Vec<_> = heard
            .last
            .iter()
            .map(|r| (r.name.as_str(), r.held, r.count))
            .collect();
        assert_eq!(
            shown,
            [
                ("Progress", Some(Held::TooMany), 41),
                ("Progress", None, 1),
                ("Started", None, 1),
            ]
        );
    }

    #[test]
    fn an_hour_takes_six_wakes_and_no_more() {
        let mut heard = Heard::default();
        for at in 0..WAKES_AN_HOUR as u64 {
            assert_eq!(heard.full(at), None);
            heard.wakes.push(at);
        }
        assert_eq!(heard.full(10), Some(Held::TooMany));
        assert_eq!(heard.full(HOUR_MS), None, "the first is an hour old");
        heard.hold(3, 10);
        heard.hold(2, 20);
        assert_eq!(heard.held_back(20).unwrap().count, 5);
        assert_eq!(heard.held_back(20 + HOUR_MS), None);
    }

    #[test]
    fn events_told_together_are_the_last_ones_and_the_count_of_the_others() {
        let said = |n: u64| Said {
            name: "Progress".into(),
            data: n.to_string(),
            at: n,
            machine: None,
        };
        let mut first = Told::default();
        (0..4).for_each(|n| first.push(said(n)));
        let mut later = Told::default();
        (4..11).for_each(|n| later.push(said(n)));
        let told = first.joined(later);
        let data: Vec<_> = told.events.iter().map(|said| said.data.as_str()).collect();
        assert_eq!(data, ["6", "7", "8", "9", "10"]);
        assert_eq!(told.more, 6);
    }
}
