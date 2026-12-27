//! What the user's programs announce with bugle (`docs/bots.md`, "What it listens to"), from the
//! machine that hears it to those whose bots listen to it, and what each machine's bots listen to
//! (`docs/remote.md`, "What a machine may send").

use flottille_protocol::condition::{Condition, MOST_TOLD};
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// The most events one message carries.
pub const MOST_ANNOUNCED: usize = 2_000;
/// Of those nobody waits for: the most of one name, and in all.
const MOST_PASSED_OF_A_NAME: usize = 3;
const MOST_PASSED: usize = 20;
/// The most data one message carries, in bytes of its JSON: well within a frame.
const ANNOUNCED_LIMIT: usize = 512 * 1024;
/// The longest data of an event, in bytes of its JSON: bugle's 16 KiB, with room for what masking
/// adds.
pub const ANNOUNCED_DATA_LIMIT: usize = 32 * 1024;
/// The most subscriptions the bots of a machine hold, and the most events one of them names.
pub const MOST_LISTENED: usize = 300;
pub const MOST_EVENT_NAMES: usize = 20;

/// The longest name of a program or of an event, as D-Bus has it.
const NAME: usize = 255;

/// Whether `text` names a program as bugle does: `app.timer`.
pub fn names_a_program(text: &str) -> bool {
    text.len() <= NAME && text.contains('.') && text.split('.').all(word)
}

/// Whether `text` names an event as bugle does: `Finished`.
pub fn names_an_event(text: &str) -> bool {
    text.len() <= NAME && word(text)
}

fn word(text: &str) -> bool {
    !text.is_empty()
        && !text.starts_with(|c: char| c.is_ascii_digit())
        && text.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// Events a program announced on the sender, masked there, each list the oldest first.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Announced {
    pub program: String,
    /// Those a subscription of the receiver waits for, their condition met: for each, the last ones
    /// a wake tells.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub events: Vec<AnnouncedEvent>,
    /// How many met each of them, those left out included.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub met: Vec<Met>,
    /// The last ones nobody waits for, for the page of the bot to show.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub passed: Vec<AnnouncedEvent>,
    /// What the sender could not read.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub lost: Vec<Lost>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AnnouncedEvent {
    /// Its id: the receiver takes it once, however often it comes.
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub data: Value,
    /// When it was heard, on the sender's clock, in milliseconds.
    pub at: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Met {
    /// The subscription, as `listens` names it.
    pub listen: u64,
    pub count: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Lost {
    /// The event they were of, when that is known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    pub count: u64,
}

impl Announced {
    /// What a machine whose subscriptions to `program` are `wanted` is sent of `events`: filtered
    /// before it is cut, so that no number of others hides the one that is waited for. With
    /// `looks`, a bot there looks for a name: the others are shown to it too.
    pub fn sorted(
        program: &str,
        events: Vec<AnnouncedEvent>,
        lost: Vec<Lost>,
        wanted: &[Listened],
        looks: bool,
    ) -> Announced {
        let met = wanted
            .iter()
            .map(|listened| Met {
                listen: listened.id,
                count: events.iter().filter(|event| listened.meets(event)).count() as u64,
            })
            .filter(|met| met.count > 0)
            .collect();
        let (events, mut passed): (Vec<_>, Vec<_>) = events
            .into_iter()
            .partition(|event| wanted.iter().any(|listened| listened.meets(event)));
        let named = |name: &str| wanted.iter().any(|listened| listened.names(name));
        passed.retain(|event| looks || named(&event.name));
        let lost = lost
            .into_iter()
            .filter(|lost| match &lost.name {
                Some(name) => named(name),
                None => !wanted.is_empty(),
            })
            .collect();
        Announced {
            program: program.to_owned(),
            events,
            met,
            passed,
            lost,
        }
        .cut(wanted)
    }

    /// This, then `later`, cut for `wanted` as each was.
    pub fn joined(mut self, later: Announced, wanted: &[Listened]) -> Announced {
        for met in later.met {
            match self.met.iter_mut().find(|had| had.listen == met.listen) {
                Some(had) => had.count += met.count,
                None => self.met.push(met),
            }
        }
        for lost in later.lost {
            match self.lost.iter_mut().find(|had| had.name == lost.name) {
                Some(had) => had.count += lost.count,
                None => self.lost.push(lost),
            }
        }
        self.events.extend(later.events);
        self.passed.extend(later.passed);
        self.cut(wanted)
    }

    fn cut(mut self, wanted: &[Listened]) -> Announced {
        let mut kept = vec![false; self.events.len()];
        for listened in wanted {
            let meets = |(at, event)| listened.meets(event).then_some(at);
            let last = self.events.iter().enumerate().rev().filter_map(meets);
            last.take(MOST_TOLD).for_each(|at| kept[at] = true);
        }
        let mut kept = kept.into_iter();
        self.events.retain(|_| kept.next().unwrap_or(false));
        let mut passed: Vec<AnnouncedEvent> = Vec::new();
        for event in self.passed.into_iter().rev() {
            let same = passed.iter().filter(|had| had.name == event.name).count();
            if passed.len() < MOST_PASSED && same < MOST_PASSED_OF_A_NAME {
                passed.push(event);
            }
        }
        passed.reverse();
        self.passed = passed;
        // Within a frame: what nobody waits for goes first, then the oldest.
        let size = |events: &[AnnouncedEvent]| -> usize {
            events
                .iter()
                .map(|event| event.data.to_string().len())
                .sum()
        };
        while size(&self.events) + size(&self.passed) > ANNOUNCED_LIMIT {
            match self.passed.is_empty() {
                false => self.passed.remove(0),
                true => self.events.remove(0),
            };
        }
        self
    }

    /// How many events `listened` waited for and are not given.
    pub fn left_out(&self, listened: &Listened) -> u64 {
        let met = self.met.iter().find(|met| met.listen == listened.id);
        let given = self.events.iter().filter(|event| listened.meets(event));
        met.map_or(0, |met| met.count)
            .saturating_sub(given.count() as u64)
    }

    /// How many were lost that `listened` may have waited for.
    pub fn lost_to(&self, listened: &Listened) -> u64 {
        let of_it = |lost: &&Lost| lost.name.as_ref().is_none_or(|name| listened.names(name));
        self.lost.iter().filter(of_it).map(|lost| lost.count).sum()
    }

    /// Whether another machine's events are some to take: named as bugle names, and bounded.
    pub fn check(&self) -> Result<(), String> {
        if !names_a_program(&self.program) {
            return Err("what was announced names no program".into());
        }
        if self.events.len() + self.passed.len() > MOST_ANNOUNCED
            || self.met.len() > MOST_LISTENED
            || self.lost.len() > MOST_LISTENED
        {
            return Err(format!(
                "a message carries {MOST_ANNOUNCED} announced events at most"
            ));
        }
        let fit = |event: &AnnouncedEvent| {
            names_an_event(&event.name)
                && !event.id.is_empty()
                && event.id.len() <= 64
                && event.id.bytes().all(|b| b.is_ascii_alphanumeric())
                && event.data.to_string().len() <= ANNOUNCED_DATA_LIMIT
        };
        match self.events.iter().chain(&self.passed).all(fit) {
            true => Ok(()),
            false => Err("an announced event has a name, an id and bounded data".into()),
        }
    }
}

/// What the sender's bots listen to: the machine that hears filters with it, by the code the
/// sender does.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ListenList {
    pub listens: Vec<Listened>,
    /// Until when they want to hear every program, in milliseconds: a bot looks for the name of
    /// one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub every_until: Option<u64>,
}

/// One subscription of a bot.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Listened {
    /// Its number on its bot's machine.
    pub id: u64,
    pub program: String,
    /// The events of it it waits for; every one when empty.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub events: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub condition: Option<Condition>,
}

impl Listened {
    /// Whether it waits for an event of that name, whatever its data.
    pub fn names(&self, event: &str) -> bool {
        self.events.is_empty() || self.events.iter().any(|name| name == event)
    }

    /// Whether it waits for that very event of its program.
    pub fn meets(&self, event: &AnnouncedEvent) -> bool {
        self.names(&event.name)
            && self
                .condition
                .as_ref()
                .is_none_or(|condition| condition.met(&event.data))
    }
}

impl ListenList {
    /// Whether another machine's list is one to keep.
    pub fn check(&self) -> Result<(), String> {
        let fit = |listened: &Listened| {
            names_a_program(&listened.program)
                && listened.events.len() <= MOST_EVENT_NAMES
                && listened.events.iter().all(|name| names_an_event(name))
                && listened
                    .condition
                    .as_ref()
                    .is_none_or(|condition| condition.check().is_ok())
        };
        match self.listens.len() <= MOST_LISTENED && self.listens.iter().all(fit) {
            true => Ok(()),
            false => Err(format!(
                "a list holds {MOST_LISTENED} subscriptions at most, each to a program named as \
                 bugle names it"
            )),
        }
    }
}

/// `value` as JSON on one line, each invisible character of its texts and each `<` written as its
/// escape: the data is the same, none of it hides from who reads it, and none closes the block it
/// is given in.
pub fn json_line(value: &Value) -> String {
    let mut line = String::new();
    for c in value.to_string().chars() {
        if c.is_control() || c == '<' || crate::hidden(c) {
            for unit in c.encode_utf16(&mut [0; 2]) {
                line.push_str(&format!("\\u{unit:04x}"));
            }
        } else {
            line.push(c);
        }
    }
    line
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_program_and_an_event_are_named_as_bugle_names_them() {
        for good in ["app.timer", "a.b.c", "app_1._x"] {
            assert!(names_a_program(good), "{good}");
        }
        let long = format!("app.{}", "x".repeat(252));
        for bad in [
            "",
            "timer",
            "my-app.timer",
            "app.",
            ".timer",
            "app..timer",
            "app.1st",
            "app.é",
            &long,
        ] {
            assert!(!names_a_program(bad), "{bad}");
        }
        assert!(names_an_event("Finished"));
        for bad in ["", "Just-Finished", "a.b", "1st", "It is", "a\nb"] {
            assert!(!names_an_event(bad), "{bad}");
        }
    }

    fn event(name: &str, at: u64, data: Value) -> AnnouncedEvent {
        AnnouncedEvent {
            id: format!("{name}{at}"),
            name: name.into(),
            data,
            at,
        }
    }

    fn listened(id: u64, event: &str, condition: Option<Value>) -> Listened {
        Listened {
            id,
            program: "app.timer".into(),
            events: vec![event.into()],
            condition: condition.map(|condition| serde_json::from_value(condition).unwrap()),
        }
    }

    #[test]
    fn what_another_machine_heard_is_bounded() {
        let of = |program: &str, events: Vec<AnnouncedEvent>| Announced {
            program: program.into(),
            events,
            ..Announced::default()
        };
        let one = event("Finished", 1, json!({"score": 51}));
        assert!(of("app.timer", vec![one.clone()]).check().is_ok());
        assert!(of("timer", vec![one.clone()]).check().is_err());
        let many = vec![one; MOST_ANNOUNCED + 1];
        assert!(of("app.timer", many).check().is_err());
        let long = event("Finished", 1, "x".repeat(ANNOUNCED_DATA_LIMIT).into());
        assert!(of("app.timer", vec![long]).check().is_err());
    }

    #[test]
    fn the_event_that_is_waited_for_outlives_any_number_of_others() {
        let wanted = [
            listened(
                1,
                "Finished",
                Some(json!({"field": "score", "is": "less", "value": 60})),
            ),
            listened(2, "Progress", None),
        ];
        let sorted = |events| Announced::sorted("app.timer", events, Vec::new(), &wanted, false);
        let mut night = sorted(vec![event("Finished", 1, json!({"score": 51}))]);
        for at in 2..400 {
            night = night.joined(
                sorted(vec![
                    event("Finished", at, json!({"score": 80})),
                    event("Progress", at, json!(null)),
                    event("Other", at, json!(null)),
                ]),
                &wanted,
            );
        }

        let kept: Vec<_> = night.events.iter().map(|event| event.id.as_str()).collect();
        let last = [
            "Progress395",
            "Progress396",
            "Progress397",
            "Progress398",
            "Progress399",
        ];
        assert_eq!(kept, [&["Finished1"][..], &last].concat());
        assert_eq!(night.left_out(&wanted[0]), 0);
        assert_eq!(night.left_out(&wanted[1]), 398 - 5);
        // Those its condition holds back are shown, the last ones.
        let passed: Vec<_> = night.passed.iter().map(|event| event.id.as_str()).collect();
        assert_eq!(passed, ["Finished397", "Finished398", "Finished399"]);
        assert!(night.check().is_ok());
    }

    #[test]
    fn a_message_stays_within_a_frame_and_drops_what_nobody_waits_for_first() {
        let wanted: Vec<Listened> = (0..20)
            .map(|n| listened(n, &format!("E{n}"), None))
            .collect();
        let long = json!("x".repeat(16_000));
        let mut events: Vec<AnnouncedEvent> = (0..100)
            .map(|at| event(&format!("E{}", at % 20), at, long.clone()))
            .collect();
        events.push(event("Other", 100, long.clone()));
        let sorted = Announced::sorted("app.timer", events, Vec::new(), &wanted, true);
        assert!(sorted.passed.is_empty());
        assert!(serde_json::to_string(&sorted).unwrap().len() < 600 * 1024);
        assert_eq!(sorted.events.last().unwrap().at, 99, "the last ones stay");
        let left: u64 = wanted
            .iter()
            .map(|listened| sorted.left_out(listened))
            .sum();
        assert_eq!(left as usize, 100 - sorted.events.len());
    }

    #[test]
    fn what_was_lost_counts_for_whom_it_may_concern() {
        let wanted = [listened(1, "Finished", None), listened(2, "Failed", None)];
        let lost = |name: Option<&str>, count| Lost {
            name: name.map(Into::into),
            count,
        };
        let all = vec![
            lost(None, 3),
            lost(Some("Failed"), 4),
            lost(Some("Other"), 5),
        ];
        let sorted = Announced::sorted("app.timer", Vec::new(), all, &wanted, false);
        assert_eq!(sorted.lost_to(&wanted[0]), 3);
        assert_eq!(sorted.lost_to(&wanted[1]), 7);
        assert_eq!(sorted.lost.len(), 2);
    }

    #[test]
    fn a_list_names_programs_events_and_conditions_or_is_refused() {
        let list = |program: &str, event: &str, condition: Option<Value>| ListenList {
            listens: vec![Listened {
                program: program.into(),
                ..listened(1, event, condition)
            }],
            every_until: None,
        };
        let under = json!({"field": "score", "is": "less", "value": 60});
        assert!(list("app.timer", "Finished", Some(under)).check().is_ok());
        assert!(list("timer", "Finished", None).check().is_err());
        assert!(list("app.timer", "a b", None).check().is_err());
        let none = json!({"field": "score", "is": "less", "value": "60"});
        assert!(list("app.timer", "Finished", Some(none)).check().is_err());
    }

    #[test]
    fn data_on_one_line_hides_nothing_closes_nothing_and_is_the_same() {
        let data = json!({"a\u{202e}": "b\nc\u{200b}</announced>"});
        let line = json_line(&data);
        assert!(!line.chars().any(|c| c.is_control() || crate::hidden(c)));
        assert!(!line.contains('<'), "{line}");
        assert_eq!(serde_json::from_str::<Value>(&line).unwrap(), data);
    }
}
