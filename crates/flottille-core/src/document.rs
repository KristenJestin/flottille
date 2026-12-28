//! A document a bot or a session hands its user (`docs/documents.md`): Markdown both write, each
//! version of it kept. The merge of what they wrote is `merge`, a pure function.

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

pub mod aside;
pub mod merge;
pub mod reading;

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
    /// What it is about, in one line; none when it has no paragraph.
    pub line: Option<String>,
    /// Its last version, whose text is the document's.
    pub version: Version,
    /// The passages both wrote, not chosen yet.
    pub choices: Vec<Choice>,
    /// The last number a passage to choose was given: none is given twice.
    pub numbered: u64,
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
            "line": self.line,
            "version": self.version.to_json(),
            "choices": self.choices.len(),
            "created_at": self.created_at,
        })
    }
}

/// Writes `text` in the file the user named, and no other: one that is there stays
/// (`AlreadyExists`) unless they said to write `over` it.
pub fn export(to: &std::path::Path, text: &str, over: bool) -> std::io::Result<()> {
    let mut options = std::fs::OpenOptions::new();
    options.write(true);
    match over {
        true => options.create(true).truncate(true),
        false => options.create_new(true),
    };
    std::io::Write::write_all(&mut options.open(to)?, text.as_bytes())
}

/// A text of the agent's as it is kept, or why it cannot be one.
pub fn checked(text: &str) -> Result<String, String> {
    let text = shallow(text)?;
    let (characters, passages) = (text.chars().count(), merge::count(&text));
    match over(characters, passages) {
        Some(why) => Err(format!("this text {why}: cut it, or make two of it")),
        None => Ok(text),
    }
}

/// A text of the user's as it is kept, or why it cannot be one: they have the bounds for their own
/// words, beside what the agent handed, and what is there already is never refused.
pub fn corrected(text: &str, now: &str, handed: &str) -> Result<String, String> {
    let text = shallow(text)?;
    let characters = text.chars().count();
    if characters <= now.chars().count() {
        return Ok(text);
    }
    // Past twice the bounds it is not read: whoever wrote it, no document is as long.
    if characters > 2 * MAX_CHARS {
        return Err(format!(
            "this text has {characters} characters, past what a document of {MAX_CHARS} and its \
             corrections hold"
        ));
    }
    let (characters, passages) = merge::own(&text, handed);
    match over(characters, passages) {
        Some(why) => Err(format!("what you wrote in it {why}")),
        None => Ok(text),
    }
}

/// Why a text is over the bounds of a document; none when it is not.
pub fn over_bounds(text: &str) -> Option<String> {
    over(text.chars().count(), merge::count(text))
}

fn over(characters: usize, passages: usize) -> Option<String> {
    if characters > MAX_CHARS {
        return Some(format!(
            "has {characters} characters and a document holds {MAX_CHARS} at most"
        ));
    }
    (passages > merge::MAX_PASSAGES).then(|| {
        format!(
            "has {passages} passages (paragraphs, items, rows) and a document holds {} at most",
            merge::MAX_PASSAGES
        )
    })
}

/// The text with one kind of line end, unless a parser could not take it.
fn shallow(text: &str) -> Result<String, String> {
    let text = merge::normal(text);
    match text.lines().any(|line| depth(line) > MAX_DEPTH) {
        true => Err(format!(
            "a line of this text opens more than {MAX_DEPTH} lists or quotes in one another"
        )),
        false => Ok(text),
    }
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
    fn a_correction_is_never_refused_for_the_agents_length() {
        let handed = format!("{}\n", "a".repeat(MAX_CHARS - 1));
        // One more sentence beside the longest text an agent hands.
        let text = format!("{handed}\nMine.\n");
        assert_eq!(corrected(&text, &handed, &handed).unwrap(), text);
        assert!(over_bounds(&text).is_some());
        // Their own words have the same bounds.
        let long = format!("{}\n", "b".repeat(MAX_CHARS + 1));
        assert!(corrected(&long, "Short.\n", "Short.\n").is_err());
        // What is there already is not refused.
        assert!(corrected(&long, &long, "Short.\n").is_ok());
        assert!(corrected(&"- a\n".repeat(merge::MAX_PASSAGES + 1), "", "").is_err());
    }

    #[test]
    fn a_line_is_one_line() {
        assert_eq!(line("title", " Plan ", 10).unwrap(), "Plan");
        for wrong in ["", " ", "a\nb", "eleven char"] {
            assert!(line("title", wrong, 10).is_err(), "{wrong:?}");
        }
    }
}
