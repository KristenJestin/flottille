//! A document a bot or a session hands its user (`docs/documents.md`): Markdown both write, each
//! version of it kept. The merge of what they wrote is `merge`, a pure function.

use serde_json::{Value, json};

pub mod merge;

use merge::Choice;

/// The longest text of a document, in characters.
pub const MAX_CHARS: usize = 100_000;
/// The longest title, and the longest line that says what a version changed.
pub const TITLE_CHARS: usize = 120;
pub const SAID_CHARS: usize = 200;
/// The longest kind: a word or two (summary, note, plan).
pub const KIND_CHARS: usize = 24;
/// The versions kept of one document; past it the agent's oldest go first, the user's only once
/// none of the agent's is left to go.
pub const MAX_VERSIONS: usize = 100;
/// How deep a list or a quote goes on one line: far past what is read, short of what a parser
/// cannot take.
const MAX_DEPTH: usize = 50;

/// Who wrote a version.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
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

/// A document, without its text: the store gives a version's (`Store::document_text`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Document {
    pub id: String,
    /// The bot or the session that hands it.
    pub agent: String,
    /// Its name when it handed it: the document outlives it.
    pub author: Option<String>,
    /// The session's project; empty for a bot's.
    pub project: String,
    pub title: String,
    pub kind: String,
    /// Its last version, whose text is the document's.
    pub version: Version,
    /// The passages both wrote, not chosen yet.
    pub choices: Vec<Choice>,
    pub created_at: u64,
}

/// One version of a document.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Version {
    /// From 1, never given twice.
    pub number: u64,
    pub by: By,
    /// What it changed, in one line.
    pub said: String,
    pub at: u64,
    pub characters: usize,
}

/// What a version holds.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Text {
    pub text: String,
    /// The text the agent handed, when the merge made another of it: nothing it wrote is lost.
    pub given: Option<String>,
}

impl Text {
    /// The text its author wrote.
    pub fn written(&self) -> &str {
        self.given.as_deref().unwrap_or(&self.text)
    }
}

impl Version {
    pub fn to_json(&self) -> Value {
        json!({
            "number": self.number,
            "by": self.by.as_str(),
            "said": self.said,
            "at": self.at,
            "characters": self.characters,
        })
    }
}

impl Document {
    pub fn to_json(&self) -> Value {
        json!({
            "id": self.id,
            "agent": self.agent,
            "author": self.author,
            "project": Some(&self.project).filter(|project| !project.is_empty()),
            "title": self.title,
            "kind": self.kind,
            "version": self.version.to_json(),
            "choices": self.choices.len(),
            "created_at": self.created_at,
        })
    }
}

/// The text of a document as it is kept, or why it cannot be one.
pub fn checked(text: &str) -> Result<String, String> {
    let text = merge::normal(text);
    let count = text.chars().count();
    if count > MAX_CHARS {
        return Err(format!(
            "this text is {count} characters and a document holds {MAX_CHARS} at most: cut it, or \
             make two of it"
        ));
    }
    if text.lines().any(|line| depth(line) > MAX_DEPTH) {
        return Err(format!(
            "a line of this text opens more than {MAX_DEPTH} lists or quotes in one another"
        ));
    }
    let passages = merge::count(&text);
    if passages > merge::MAX_PASSAGES {
        return Err(format!(
            "this text has {passages} passages (paragraphs, items, rows) and a document holds {} \
             at most: make two of it",
            merge::MAX_PASSAGES
        ));
    }
    Ok(text)
}

/// How many lists and quotes a line opens in one another.
fn depth(line: &str) -> usize {
    let mut depth = 0;
    for word in line.split_whitespace() {
        let quotes = word.bytes().take_while(|byte| *byte == b'>').count();
        depth += quotes;
        let rest = &word[quotes..];
        let number = rest.strip_suffix(['.', ')']).is_some_and(|number| {
            !number.is_empty() && number.bytes().all(|byte| byte.is_ascii_digit())
        });
        if matches!(rest, "-" | "*" | "+") || number {
            depth += 1;
        } else if !rest.is_empty() {
            break;
        }
    }
    depth
}

/// One line of `text` for a title, a kind or what changed, or why it cannot be one.
pub fn line(what: &str, text: &str, most: usize) -> Result<String, String> {
    let text = text.trim();
    match text.is_empty() || text.chars().count() > most || text.contains(char::is_control) {
        true => Err(format!(
            "{what} is one line of {most} characters at most, and not empty"
        )),
        false => Ok(text.to_owned()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_text_too_long_too_deep_or_of_too_many_passages_is_refused() {
        assert_eq!(checked("\nA.\r\n\r\nB.  ").unwrap(), "A.\n\nB.\n");
        assert!(checked(&"a".repeat(MAX_CHARS + 1)).is_err());
        assert!(checked(&"> ".repeat(MAX_DEPTH + 1)).is_err());
        assert!(checked(&"- ".repeat(MAX_DEPTH + 1)).is_err());
        assert!(checked(&">".repeat(MAX_CHARS - 1)).is_err());
        assert!(checked("---------------------------------------------------------------").is_ok());
        assert!(checked(&"- a\n".repeat(merge::MAX_PASSAGES + 1)).is_err());
        assert!(checked(&"- a\n".repeat(merge::MAX_PASSAGES)).is_ok());
    }

    #[test]
    fn a_line_is_one_line() {
        assert_eq!(line("title", " Plan ", 10).unwrap(), "Plan");
        for wrong in ["", " ", "a\nb", "eleven char"] {
            assert!(line("title", wrong, 10).is_err(), "{wrong:?}");
        }
    }
}
