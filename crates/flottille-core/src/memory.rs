//! The memory of the work (`docs/memory.md`): dated entries of typed kinds, each of one project or
//! global, tied to their sources. What the store keeps of them and how they are shown.

use serde_json::{Value, json};

/// The most entries a page of `memory.list` holds.
pub const PAGE_MAX: usize = 200;
/// The entries a page holds when the caller says nothing.
pub const PAGE: usize = 50;
/// The longest title, in characters.
pub const TITLE_MAX: usize = 120;
/// The longest body, in characters.
pub const BODY_MAX: usize = 2_000;
/// The most paths an entry is about.
pub const FILES_MAX: usize = 20;

/// One entry of the memory.
#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    /// The store's own number, which a project entry's id is made of.
    pub n: i64,
    /// `M-<n>` for a project entry, `G-` and 8 characters for a global one.
    pub id: String,
    /// `None` for a global entry.
    pub project: Option<String>,
    pub kind: String,
    /// When what it says happened, in milliseconds.
    pub at: u64,
    pub written_at: u64,
    pub updated_at: u64,
    /// `"flottille"`, `"user"`, or the agent that wrote it.
    pub by: Value,
    pub title: String,
    pub body: String,
    /// The type's own fields.
    pub fields: Value,
    /// The paths it is about, per repository.
    pub files: Value,
    /// The commit it was true at, per repository.
    pub commits: Value,
    /// `current` or `replaced`.
    pub state: String,
    pub corrected: bool,
    /// The fields that hold text from outside Flottille.
    pub outside: Vec<String>,
    /// Filled in from the store at the first start rather than recorded as it happened.
    pub filled: bool,
    pub pinned: bool,
    pub sources: Vec<Source>,
    pub links: Vec<Link>,
}

/// What an entry is about or comes from: a session (its agent's id), a pull request or a ticket
/// (`#212`, `api#212`, `ABC-41`), a request (its number), a commit, a file, a message.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Source {
    pub kind: String,
    pub value: String,
}

impl Source {
    pub fn new(kind: &str, value: impl Into<String>) -> Source {
        Source {
            kind: kind.to_owned(),
            value: value.into(),
        }
    }
}

/// A named relation to another entry, seen from this one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Link {
    /// `replaces` or `related`.
    pub kind: String,
    /// The other entry's id.
    pub entry: String,
    /// `to` when this entry names the other, `from` when the other names this one.
    pub way: String,
}

impl Entry {
    pub fn scope(&self) -> &'static str {
        match self.project {
            Some(_) => "project",
            None => "global",
        }
    }

    pub fn to_json(&self) -> Value {
        json!({
            "id": self.id,
            "scope": self.scope(),
            "project": self.project,
            "type": self.kind,
            "at": self.at,
            "written_at": self.written_at,
            "updated_at": self.updated_at,
            "by": self.by,
            "title": self.title,
            "body": self.body,
            "fields": self.fields,
            "files": self.files,
            "commits": self.commits,
            "state": self.state,
            "corrected": self.corrected,
            "outside": self.outside,
            "filled": self.filled,
            "pinned": self.pinned,
            "sources": self.sources.iter()
                .map(|source| json!({"kind": source.kind, "value": source.value}))
                .collect::<Vec<_>>(),
            "links": self.links.iter()
                .map(|link| json!({"kind": link.kind, "entry": link.entry, "way": link.way}))
                .collect::<Vec<_>>(),
        })
    }
}

/// What Flottille records of something it saw: one entry per thing (`key`), made the first time
/// and updated as it goes.
#[derive(Clone, Debug, Default)]
pub struct Recorded {
    pub project: String,
    pub kind: String,
    /// What it is of (`session:<agent>`, `pull:<source>:<repository>:<key>`…): one entry each.
    pub key: String,
    pub at: u64,
    pub title: String,
    pub body: String,
    pub outside: Vec<String>,
    pub sources: Vec<Source>,
    pub filled: bool,
    /// The paths it is about, per repository: `{"<path>": ["<file>", …]}`; none is `{}`.
    pub files: Value,
    /// The commit it was true at, per repository: `{"<path>": "<hash>"}`; none is `{}`.
    pub commits: Value,
}

/// Which entries `Store::memory_entries` gives.
#[derive(Clone, Debug, Default)]
pub struct Filter {
    /// The project's entries, and the global ones unless `scope` says; `None`: the global ones.
    pub project: Option<String>,
    /// `project`, `global` or `both` (the default).
    pub scope: Option<String>,
    pub kind: Option<String>,
    pub words: Option<String>,
    /// From this instant on, in milliseconds.
    pub since: Option<u64>,
    /// Before this instant, in milliseconds.
    pub until: Option<u64>,
    pub ticket: Option<String>,
    pub pull: Option<String>,
    pub file: Option<String>,
    pub session: Option<String>,
    /// The replaced entries too.
    pub all_states: bool,
    pub limit: usize,
    /// Where the page starts: what the previous page's `cursor` said.
    pub cursor: Option<String>,
}

/// The words of `text` as an FTS5 query: each word quoted, so that nothing in it is read as the
/// query's syntax, and each a prefix. `None` when it holds no word.
pub fn words_query(text: &str) -> Option<String> {
    let words: Vec<String> = text
        .split(|c: char| !c.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .map(|word| format!("\"{word}\"*"))
        .collect();
    (!words.is_empty()).then(|| words.join(" "))
}

/// `text` cut to `max` characters, an ellipsis saying it was.
pub fn cut(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        return text.to_owned();
    }
    let mut cut: String = text.chars().take(max.saturating_sub(1)).collect();
    cut.push('…');
    cut
}

/// A title as an entry holds it: one line, no control nor invisible character, 120 characters
/// at most.
pub fn title_of(text: &str) -> String {
    let line: String = text
        .chars()
        .map(|c| if c.is_whitespace() { ' ' } else { c })
        .filter(|c| {
            !c.is_control()
                && !matches!(c, '\u{200b}'..='\u{200f}' | '\u{2060}'..='\u{2064}' | '\u{feff}')
        })
        .collect();
    let line = line.split_whitespace().collect::<Vec<_>>().join(" ");
    cut(&line, TITLE_MAX)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_are_quoted_and_searched_as_prefixes() {
        assert_eq!(
            words_query("token \"format\" OR x*").as_deref(),
            Some("\"token\"* \"format\"* \"OR\"* \"x\"*")
        );
        assert_eq!(words_query("  -- "), None);
    }

    #[test]
    fn a_title_is_one_line_without_invisible_characters() {
        assert_eq!(
            title_of("Retry\nthe\u{200b} uploads\t"),
            "Retry the uploads"
        );
        assert_eq!(title_of(&"x".repeat(200)).chars().count(), TITLE_MAX);
    }
}
