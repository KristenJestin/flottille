//! A signal, one fact a program of the user's said (`docs/design.md`, "Routines"), from the machine
//! it was said on to the others, and what each machine's routines follow (`docs/remote.md`, "What
//! a machine may send").

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// The longest name of a source or of a signal, in characters.
pub const SIGNAL_NAME_LIMIT: usize = 64;
/// The longest data of a signal, in characters of its JSON text; what its program says of itself
/// is as long at most.
pub const SIGNAL_DATA_LIMIT: usize = 8_000;
/// The most routines a list of what is followed names, and the most signals one of them does.
pub const MOST_FOLLOWS: usize = 200;
pub const MOST_FOLLOWED_NAMES: usize = 20;
/// The longest name of a routine or of a bot in that list, in characters.
pub const FOLLOW_NAME_LIMIT: usize = 120;

/// A signal said on the sender.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Signal {
    /// Its id: the receiver hears it once, however often it comes.
    pub id: String,
    pub source: String,
    pub name: String,
    #[serde(default)]
    pub data: Value,
    /// When it was said, on the sender's clock, in milliseconds.
    pub at: u64,
    /// How many of the same came before it and were not kept.
    #[serde(default)]
    pub earlier: u64,
    /// What its program says of itself, when it does.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub about: Option<Value>,
}

/// Whether `text` names a source or a signal: plain words, which name a file too.
pub fn names_a_signal(text: &str) -> bool {
    !text.is_empty()
        && text.chars().count() <= SIGNAL_NAME_LIMIT
        && !text.starts_with('.')
        && text.trim() == text
        && text
            .chars()
            .all(|c| c.is_alphanumeric() || matches!(c, '-' | '_' | '.' | ' '))
}

/// `value` as JSON on one line, each invisible character of its texts written as its escape: the
/// data is the same, and none of it hides from who reads it.
pub fn json_line(value: &Value) -> String {
    let mut line = String::new();
    for c in value.to_string().chars() {
        if c.is_control() || crate::hidden(c) {
            let mut units = [0; 2];
            for unit in c.encode_utf16(&mut units) {
                line.push_str(&format!("\\u{unit:04x}"));
            }
        } else {
            line.push(c);
        }
    }
    line
}

impl Signal {
    /// Whether it is one to hear: named by plain words, its data bounded.
    pub fn check(&self) -> Result<(), String> {
        for (what, text) in [("source", &self.source), ("name", &self.name)] {
            if !names_a_signal(text) {
                return Err(format!(
                    "a signal's {what} is plain words: letters, digits, spaces, `-`, `_` and `.`, \
                     {SIGNAL_NAME_LIMIT} characters at most"
                ));
            }
        }
        // As it is told, its invisible characters escaped.
        let long = |value: &Value| json_line(value).chars().count() > SIGNAL_DATA_LIMIT;
        if long(&self.data) || self.about.as_ref().is_some_and(long) {
            return Err(format!(
                "a signal's data is {SIGNAL_DATA_LIMIT} characters of JSON at most"
            ));
        }
        Ok(())
    }
}

/// What the sender's routines follow: a signal of it is kept for the sender while it is off, and
/// its program is told who it is for.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FollowList {
    pub follows: Vec<LightFollow>,
}

/// One routine of a [`FollowList`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LightFollow {
    pub source: String,
    /// The signals of the source it follows; every one of it when empty.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub names: Vec<String>,
    /// The routine's name.
    pub routine: String,
    /// The name of the bot it wakes, when it wakes one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bot: Option<String>,
}

impl FollowList {
    /// Whether another machine's list is one to keep: within its bounds, every text one a client
    /// may show as it is.
    pub fn check(&self) -> Result<(), String> {
        if self.follows.len() > MOST_FOLLOWS {
            return Err(format!("a list names {MOST_FOLLOWS} routines at most"));
        }
        let shown = |text: &str| {
            text.chars().count() <= FOLLOW_NAME_LIMIT
                && !text.chars().any(|c| c.is_control() || crate::hidden(c))
        };
        let fit = |follow: &LightFollow| {
            names_a_signal(&follow.source)
                && follow.names.len() <= MOST_FOLLOWED_NAMES
                && follow.names.iter().all(|name| names_a_signal(name))
                && shown(&follow.routine)
                && follow.bot.as_deref().is_none_or(shown)
        };
        match self.follows.iter().all(fit) {
            true => Ok(()),
            false => Err("a routine of a list, its bot and what it follows are plain words".into()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_signal_is_named_by_plain_words_and_its_data_is_bounded() {
        for name in ["trainer", "exercise-ended", "Séance 2", "a.b_c"] {
            assert!(names_a_signal(name), "{name}");
        }
        for name in ["", " a", ".a", "../a", "a/b", "a\nb", "a\u{202e}b", "<a>"] {
            assert!(!names_a_signal(name), "{name:?}");
        }
        assert!(!names_a_signal(&"a".repeat(65)));
        let signal = |data: Value| Signal {
            id: "s1".into(),
            source: "trainer".into(),
            name: "done".into(),
            data,
            at: 1,
            earlier: 0,
            about: None,
        };
        assert!(signal(Value::Null).check().is_ok());
        assert!(
            signal("x".repeat(SIGNAL_DATA_LIMIT).into())
                .check()
                .is_err()
        );
        // Its invisible characters count as they are told.
        let hidden = "\u{200b}".repeat(SIGNAL_DATA_LIMIT / 4);
        assert!(signal(hidden.into()).check().is_err());
    }

    #[test]
    fn invisible_characters_of_the_data_are_escaped_and_the_data_is_the_same() {
        let data = serde_json::json!({"a\u{202e}": "b\nc\u{200b}"});
        let line = json_line(&data);
        assert!(!line.chars().any(|c| c.is_control() || crate::hidden(c)));
        assert_eq!(serde_json::from_str::<Value>(&line).unwrap(), data);
    }

    #[test]
    fn a_list_of_what_is_followed_within_its_bounds_is_kept_and_another_refused() {
        let list = |routine: &str, count: usize| FollowList {
            follows: vec![
                LightFollow {
                    source: "trainer".into(),
                    names: vec!["done".into()],
                    routine: routine.into(),
                    bot: Some("Ada".into()),
                };
                count
            ],
        };
        assert!(list("Coach", MOST_FOLLOWS).check().is_ok());
        assert!(list("Coach", MOST_FOLLOWS + 1).check().is_err());
        assert!(list("Co\u{202e}ach", 1).check().is_err());
    }
}
