//! What a notification offers beside opening its page (`docs/protocol.md`, `notifications.list`):
//! decided once by the daemon of the machine it comes from, and drawn as it is by every client,
//! the desktop's notification server, the window's toast, the phone or any other program.

use serde::{Deserialize, Serialize};

/// The most choices a notification has a button for, and the longest label of one, in characters.
pub const CHOICES: usize = 4;
pub const CHOICE_CHARS: usize = 24;

/// The labels of the buttons that are Flottille's own: a choice of the same name would be read as one.
const OURS: [&str; 5] = ["open", "allow", "deny", "answer", "reply"];

/// What may be answered from a notification. A field of a later version is left aside.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Offers {
    /// Allow: the notification says the whole call and why it was held.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub allow: bool,
    /// Deny: a request.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub deny: bool,
    /// The choices of a question, each a button: one of them answers it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub choices: Vec<String>,
    /// Words of the user's own are taken: a question's answer, or a message to the bot.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub written: Option<Written>,
}

/// The field the user writes in.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Written {
    /// Its button: `Answer`, `Reply`.
    pub label: String,
    /// What the field says while it is empty: `Your answer`, `Message Ada`.
    #[serde(default)]
    pub placeholder: String,
}

impl Offers {
    /// What a request offers: Deny, and Allow when it is said `whole`.
    pub fn request(whole: bool) -> Offers {
        Offers {
            allow: whole,
            deny: true,
            ..Offers::default()
        }
    }

    /// What a question of `choices` offers, `None` when it has too many, one too long for a
    /// button or one named as a button of ours: it is answered in its page.
    pub fn question(choices: Vec<String>) -> Option<Offers> {
        let fits = choices.iter().all(|label| {
            let ours = OURS.contains(&label.trim().to_lowercase().as_str());
            !ours && label.chars().count() <= CHOICE_CHARS
        });
        (fits && choices.len() <= CHOICES).then(|| Offers {
            choices,
            written: Some(Written {
                label: "Answer".to_owned(),
                placeholder: "Your answer".to_owned(),
            }),
            ..Offers::default()
        })
    }

    /// What a message of the bot `name` offers: a message to it.
    pub fn message(name: &str) -> Offers {
        Offers {
            written: Some(Written {
                label: "Reply".to_owned(),
                placeholder: format!("Message {name}"),
            }),
            ..Offers::default()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_question_past_four_choices_or_with_a_long_one_offers_nothing() {
        let labels = |count: usize| vec!["Yes".to_owned(); count];
        assert!(Offers::question(labels(0)).unwrap().written.is_some());
        assert_eq!(Offers::question(labels(4)).unwrap().choices.len(), 4);
        assert_eq!(Offers::question(labels(5)), None);
        assert_eq!(Offers::question(vec!["x".repeat(CHOICE_CHARS + 1)]), None);
        assert_eq!(Offers::question(vec!["Close".into(), "Open".into()]), None);
    }

    #[test]
    fn what_is_not_offered_is_not_said() {
        assert_eq!(json!(Offers::default()), json!({}));
        assert_eq!(json!(Offers::request(false)), json!({"deny": true}));
        let later = json!({"deny": true, "later": 1});
        assert_eq!(
            serde_json::from_value::<Offers>(later).unwrap(),
            Offers::request(false)
        );
    }
}
