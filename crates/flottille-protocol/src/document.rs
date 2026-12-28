//! What a document two write is compared, merged and read with (`docs/documents.md`): pure functions
//! of its Markdown, which the daemon, the window and the phone's core call.

use serde::{Deserialize, Serialize};

pub mod field;
pub mod merge;
pub mod reading;

/// Who wrote a version, or a passage.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum By {
    Agent,
    User,
}

impl By {
    pub fn as_str(self) -> &'static str {
        match self {
            By::Agent => "agent",
            By::User => "user",
        }
    }

    pub fn parse(word: &str) -> By {
        match word {
            "user" => By::User,
            _ => By::Agent,
        }
    }
}

/// Whose the other words of a passage both wrote are.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Whose<'a> {
    /// The bot's of that name, or a session's agent, which has none.
    Agent(Option<&'a str>),
    /// The user's own, from another client.
    Elsewhere,
}

impl Whose<'_> {
    /// Its name inside a sentence.
    fn named(self) -> String {
        match self {
            Whose::Agent(Some(name)) => name.to_owned(),
            Whose::Agent(None) => "the agent".to_owned(),
            Whose::Elsewhere => "you".to_owned(),
        }
    }
}

/// `text` as a sentence starts.
pub fn capital(text: &str) -> String {
    let mut letters = text.chars();
    match letters.next() {
        Some(first) => first.to_uppercase().chain(letters).collect(),
        None => String::new(),
    }
}

/// What stands over the other words of a passage both wrote: `mine_gone`, the user deleted it;
/// `theirs_gone`, the others did.
pub fn wrote_meanwhile(whose: Whose, mine_gone: bool, theirs_gone: bool) -> String {
    let name = whose.named();
    match (whose, theirs_gone, mine_gone) {
        (Whose::Elsewhere, true, _) => "You took this out elsewhere".to_owned(),
        (Whose::Elsewhere, false, _) => "You wrote elsewhere".to_owned(),
        (_, true, _) => format!("{} took this out", capital(&name)),
        (_, false, true) => format!("You took this out, {name} changed it"),
        (_, false, false) => format!("{} wrote meanwhile", capital(&name)),
    }
}

/// The button that takes them: `Take Ada's`.
pub fn take_theirs(whose: Whose) -> String {
    match whose {
        Whose::Agent(_) => format!("Take {}'s", whose.named()),
        Whose::Elsewhere => "Take those words".to_owned(),
    }
}

/// What is said once the user kept theirs, and once they took the others, where `version` is the
/// document's last one: `by_user`, that one holds nothing of the agent's.
pub fn chosen(whose: Whose, version: u64, by_user: bool) -> (String, String) {
    let theirs = match whose {
        Whose::Agent(_) => format!("{}'s", whose.named()),
        Whose::Elsewhere => return ("These words stay".into(), "Those words are in".into()),
    };
    let kept = match by_user {
        true => "Yours stays".to_owned(),
        false => format!("Yours stays; {theirs} is kept in version {version}"),
    };
    let taken = format!(
        "{} is in; yours is kept in version {version}",
        capital(&theirs)
    );
    (kept, taken)
}
