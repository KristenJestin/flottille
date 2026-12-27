//! What a bot listens to (`docs/bots.md`, "What it listens to"): a subscription with no end to what
//! another program of the user's announces with bugle, held by the bot and not by one conversation
//! of it, with the events it wants, a condition on their data when it has one, and its own note.

// Said between machines too, whose link does not know the store.
pub use flottille_protocol::condition::{Condition, Is, MOST_TOLD};
use serde::{Deserialize, Serialize};

/// How often one subscription wakes its bot in an hour: past it, what comes waits, and is told
/// together once the hour has room.
pub const WAKES_AN_HOUR: usize = 6;
pub const HOUR_MS: u64 = 60 * 60 * 1000;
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

/// What came of a subscription lately, and what waits to be told. Every text of it was masked.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Heard {
    /// The last events, the newest first.
    pub last: Vec<Row>,
    /// When it woke its bot in the last hour.
    pub wakes: Vec<u64>,
    /// Those the limit held back.
    pub too_many: Option<Counted>,
    /// What the program announced and nobody could read: too many at once, or not of bugle's form.
    pub lost: Option<Counted>,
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

/// Events only counted.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Counted {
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
    /// How many were lost meanwhile, which may be some of them.
    pub lost: u64,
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
        self.lost += later.lost;
        later.events.into_iter().for_each(|said| self.push(said));
        self
    }
}

/// Whether `at` is in the hour before `now`. A clock set back leaves times ahead of it, which are of
/// no hour that will end.
fn within_the_hour(at: u64, now: u64) -> bool {
    now.checked_sub(at).is_some_and(|since| since < HOUR_MS)
}

fn counted(before: Option<Counted>, count: u64, now: u64) -> Counted {
    let before = before.filter(|before| within_the_hour(before.at, now));
    Counted {
        count: before.map_or(0, |before| before.count) + count,
        since: before.map_or(now, |before| before.since),
        at: now,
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
        self.wakes.retain(|at| within_the_hour(*at, now));
        (self.wakes.len() >= WAKES_AN_HOUR).then_some(Held::TooMany)
    }

    /// `count` more were held back by the limit.
    pub fn hold(&mut self, count: u64, now: u64) {
        self.too_many = Some(counted(self.too_many, count, now));
    }

    /// What the limit held back, while the last of it came less than an hour ago.
    pub fn held_back(&self, now: u64) -> Option<Counted> {
        self.too_many.filter(|held| within_the_hour(held.at, now))
    }

    /// `count` more were lost, which may be some it waits for: its next wake says it.
    pub fn lose(&mut self, count: u64, now: u64) {
        self.lost = Some(counted(self.lost, count, now));
        self.waits.lost += count;
    }

    pub fn lost(&self, now: u64) -> Option<Counted> {
        self.lost.filter(|lost| within_the_hour(lost.at, now))
    }

    /// Its last wake was never read, its bot's agent having failed: what it told waits again, before
    /// what came since, and the wake does not count.
    pub fn untold(&mut self) {
        let told = std::mem::take(&mut self.told);
        for row in &mut self.last {
            let was_told = |said: &Said| said.name == row.name && said.at == row.at;
            if row.held.is_none() && told.events.iter().any(was_told) {
                row.held = Some(Held::Offline);
            }
        }
        self.waits = told.joined(std::mem::take(&mut self.waits));
        self.delivery = None;
        self.wakes.pop();
    }

    /// Nothing waits any more, nor is told: what it was is set aside.
    pub fn set_aside(&mut self) {
        self.waits = Told::default();
        self.told = Told::default();
        self.delivery = None;
        self.too_many = None;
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
    fn a_clock_set_back_mutes_no_subscription() {
        let mut heard = Heard::default();
        let before = 10 * HOUR_MS;
        heard.wakes = vec![before; WAKES_AN_HOUR];
        heard.hold(9, before);
        assert_eq!(heard.full(before), Some(Held::TooMany));

        let now = before - 3 * HOUR_MS;
        assert_eq!(heard.full(now), None);
        assert_eq!(heard.held_back(now), None);
        heard.hold(1, now);
        assert_eq!(heard.held_back(now).unwrap().count, 1);
    }

    #[test]
    fn a_wake_never_read_waits_again_before_what_came_since() {
        let said = |at: u64| Said {
            name: "Finished".into(),
            data: at.to_string(),
            at,
            machine: None,
        };
        let mut heard = Heard::default();
        heard.told.push(said(1));
        heard.waits.push(said(2));
        heard.delivery = Some("d1".into());
        heard.wakes.push(1);
        heard.row(row("Finished", None));

        heard.untold();

        let waits: Vec<_> = heard.waits.events.iter().map(|said| said.at).collect();
        assert_eq!(waits, [1, 2]);
        assert_eq!(heard.last[0].held, Some(Held::Offline));
        assert!(heard.told.is_empty() && heard.delivery.is_none() && heard.wakes.is_empty());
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
