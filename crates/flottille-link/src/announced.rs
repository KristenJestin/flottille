//! What the user's programs announce with bugle (`docs/bots.md`, "What it listens to"), from the
//! machine that hears it to those whose bots listen to it, and what each machine's bots listen to
//! (`docs/remote.md`, "What a machine may send").

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// The most events one message carries.
pub const MOST_ANNOUNCED: usize = 20;
/// The longest data of an event, in bytes of its JSON: bugle's 16 KiB, with room for what masking
/// adds.
pub const ANNOUNCED_DATA_LIMIT: usize = 32 * 1024;
/// The most programs a list names, and the most events of one of them.
pub const MOST_LISTENED: usize = 256;
pub const MOST_EVENT_NAMES: usize = 256;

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

/// Events a program announced on the sender, masked there, the oldest first.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Announced {
    pub program: String,
    pub events: Vec<AnnouncedEvent>,
    /// How many more there were that are not given.
    #[serde(default)]
    pub more: u64,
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

impl Announced {
    /// Whether another machine's events are some to take: named as bugle names, and bounded.
    pub fn check(&self) -> Result<(), String> {
        if !names_a_program(&self.program) {
            return Err("what was announced names no program".into());
        }
        if self.events.len() > MOST_ANNOUNCED {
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
        match self.events.iter().all(fit) {
            true => Ok(()),
            false => Err("an announced event has a name, an id and bounded data".into()),
        }
    }
}

/// What the sender's bots listen to.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ListenList {
    pub programs: Vec<Listened>,
    /// Until when they want to hear every program, in milliseconds: a bot looks for the name of
    /// one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub every_until: Option<u64>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Listened {
    pub program: String,
    /// The events of it they want; every one when empty.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub events: Vec<String>,
}

impl ListenList {
    /// Whether another machine's list is one to keep.
    pub fn check(&self) -> Result<(), String> {
        let fit = |listened: &Listened| {
            names_a_program(&listened.program)
                && listened.events.len() <= MOST_EVENT_NAMES
                && listened.events.iter().all(|name| names_an_event(name))
        };
        match self.programs.len() <= MOST_LISTENED && self.programs.iter().all(fit) {
            true => Ok(()),
            false => Err(format!(
                "a list names {MOST_LISTENED} programs at most, each as bugle names it"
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

    #[test]
    fn what_another_machine_heard_is_bounded() {
        let event = |data: Value| AnnouncedEvent {
            id: "a1".into(),
            name: "Finished".into(),
            data,
            at: 1,
        };
        let of = |program: &str, events: Vec<AnnouncedEvent>| Announced {
            program: program.into(),
            events,
            more: 0,
        };
        let one = event(json!({"score": 51}));
        assert!(of("app.timer", vec![one.clone()]).check().is_ok());
        assert!(of("timer", vec![one.clone()]).check().is_err());
        let many = vec![one; MOST_ANNOUNCED + 1];
        assert!(of("app.timer", many).check().is_err());
        let long = event("x".repeat(ANNOUNCED_DATA_LIMIT).into());
        assert!(of("app.timer", vec![long]).check().is_err());
    }

    #[test]
    fn a_list_names_programs_and_events_or_is_refused() {
        let list = |program: &str, event: &str| ListenList {
            programs: vec![Listened {
                program: program.into(),
                events: vec![event.into()],
            }],
            every_until: None,
        };
        assert!(list("app.timer", "Finished").check().is_ok());
        assert!(list("timer", "Finished").check().is_err());
        assert!(list("app.timer", "a b").check().is_err());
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
