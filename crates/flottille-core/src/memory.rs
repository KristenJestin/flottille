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
/// The longest field of a type (`why`, `set_aside`, `user_said`…), in characters.
pub const FIELD_MAX: usize = 1_000;
/// The longest text of a note, and its why, in characters.
pub const NOTE_TEXT_MAX: usize = 2_000;
pub const NOTE_WHY_MAX: usize = 1_000;
/// The notes an agent may take in its session.
pub const NOTES_PER_AGENT: u64 = 20;
/// The entries the memory writer files, new or updated, in one batch.
pub const ENTRIES_PER_BATCH: usize = 10;
/// The types the memory writer may define.
pub const WRITER_TYPES_MAX: usize = 20;
/// The entries a write close to them is answered with, at most.
pub const CANDIDATES: usize = 5;
/// The most paths an entry is about.
pub const FILES_MAX: usize = 20;

/// One entry of the memory.
#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    /// The store's own number, which a project entry's id is made of.
    pub n: i64,
    /// `M-<n>` for a project entry, `G-` and 8 characters for a global one.
    pub id: String,
    /// `None` for a global entry and a bot's own.
    pub project: Option<String>,
    /// The bot whose own memory it is: read by that bot alone, never sent to the hub.
    pub bot: Option<String>,
    pub kind: String,
    /// When what it says happened, in milliseconds.
    pub at: u64,
    pub written_at: u64,
    pub updated_at: u64,
    /// `"flottille"`, `"writer"` or `"user"`.
    pub by: Value,
    /// For an entry the memory writer filed: the notes it was filed and updated from, each with
    /// its agent, its session and the session's title, its role, kept when the session is gone.
    pub noted_by: Value,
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
        match (&self.project, &self.bot) {
            (Some(_), _) => "project",
            (None, Some(_)) => "bot",
            (None, None) => "global",
        }
    }

    /// Whether it is global: read in every project and by every bot, kept in the hub.
    pub fn global(&self) -> bool {
        self.project.is_none() && self.bot.is_none()
    }

    pub fn to_json(&self) -> Value {
        json!({
            "id": self.id,
            "scope": self.scope(),
            "project": self.project,
            "bot": self.bot,
            "type": self.kind,
            "at": self.at,
            "written_at": self.written_at,
            "updated_at": self.updated_at,
            "by": self.by,
            "noted_by": self.noted_by,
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

/// What an agent handed the memory (`docs/memory.md`, "Who writes"), until the memory writer
/// files it in an entry or drops it.
#[derive(Clone, Debug, PartialEq)]
pub struct Note {
    pub id: i64,
    pub project: String,
    pub agent: String,
    /// Who noted it: `{agent, session, title, role, place, branch}`.
    pub noted_by: Value,
    pub at: u64,
    pub text: String,
    pub why: String,
    /// The ticket, pull request, files and commit the agent named.
    pub sources: Vec<Source>,
    /// Taken in a turn in which its agent read a text from outside Flottille.
    pub outside: bool,
    /// The end of the turn it was taken in, which makes it part of a batch; `None` while that
    /// turn runs.
    pub batch: Option<u64>,
    /// How many tries to file its batch failed, and the last one's error.
    pub failures: u64,
    pub error: Option<String>,
}

/// What became of a note that waits no more (`docs/memory.md`, "What becomes of a note").
#[derive(Clone, Debug, PartialEq)]
pub struct NoteEnd {
    pub id: i64,
    pub project: String,
    pub agent: String,
    pub session: String,
    /// When it was filed or dropped.
    pub at: u64,
    /// `filed` (in a new entry), `updated` (merged into one) or `dropped`.
    pub state: String,
    pub entry: Option<String>,
    /// Why it was dropped.
    pub why: Option<String>,
}

impl NoteEnd {
    pub fn name(&self) -> String {
        format!("N-{}", self.id)
    }

    /// What became of it, in a sentence.
    pub fn said(&self) -> String {
        let name = self.name();
        let entry = self.entry.as_deref().unwrap_or("an entry");
        match self.state.as_str() {
            "dropped" => format!(
                "{name} was dropped: {}",
                self.why.as_deref().unwrap_or("no reason given")
            ),
            "updated" => format!("{name} was merged into {entry}"),
            _ => format!("{name} was filed as {entry}"),
        }
    }

    pub fn to_json(&self) -> Value {
        json!({"id": self.name(), "project": self.project, "agent": self.agent,
            "session": self.session, "at": self.at, "state": self.state, "entry": self.entry,
            "why": self.why, "said": self.said()})
    }
}

/// What a session's note counts against, each up to the cap: its agent and its session.
pub fn note_keys(note: &Note) -> Vec<String> {
    let session = note.noted_by["session"].as_str().unwrap_or(&note.agent);
    vec![
        format!("agent:{}", note.agent),
        format!("session:{session}"),
    ]
}

impl Note {
    /// How the writer and the user name it: `N-12`.
    pub fn name(&self) -> String {
        format!("N-{}", self.id)
    }

    pub fn to_json(&self) -> Value {
        json!({
            "id": self.name(),
            "project": self.project,
            "agent": self.agent,
            "noted_by": self.noted_by,
            "at": self.at,
            "text": self.text,
            "why": self.why,
            "sources": self.sources.iter()
                .map(|source| json!({"kind": source.kind, "value": source.value}))
                .collect::<Vec<_>>(),
            "outside": self.outside,
            "batch": self.batch,
        })
    }
}

/// The number of a note named `N-12` (or `12`).
pub fn note_number(name: &str) -> Option<i64> {
    name.strip_prefix("N-").unwrap_or(name).parse().ok()
}

/// A global entry's id: `G-` and 8 capitals or digits from the system's random source, so that
/// two machines writing at once never take the same.
pub fn global_id() -> std::io::Result<String> {
    use std::io::Read;
    const ALPHABET: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789";
    let mut bytes = [0u8; 8];
    std::fs::File::open("/dev/urandom")?.read_exact(&mut bytes)?;
    // 36 does not divide 256: the first letters come a little more often, which costs nothing
    // to an id.
    Ok(std::iter::once("G-".to_owned())
        .chain(
            bytes
                .iter()
                .map(|byte| (ALPHABET[*byte as usize % ALPHABET.len()] as char).to_string()),
        )
        .collect())
}

/// An entry the memory writer files from notes.
#[derive(Clone, Debug, Default)]
pub struct Written {
    /// `None` for a global entry and a bot's own.
    pub project: Option<String>,
    /// The bot whose own memory it goes to.
    pub bot: Option<String>,
    pub kind: String,
    pub at: u64,
    pub title: String,
    pub body: String,
    /// The type's own fields, by name.
    pub fields: Value,
    /// The paths it is about, per repository.
    pub files: Value,
    pub sources: Vec<Source>,
    pub outside: Vec<String>,
    pub noted_by: Vec<Value>,
    /// The entries about the same work.
    pub related: Vec<String>,
    /// The decision it changes, which becomes `replaced`.
    pub replaces: Option<String>,
}

/// An entry the user writes (`memory.write`): any type open to them, in any scope.
#[derive(Clone, Debug, Default)]
pub struct UserWritten {
    /// `None` for a global entry and a bot's own.
    pub project: Option<String>,
    /// The bot whose own memory it goes to.
    pub bot: Option<String>,
    pub kind: String,
    pub at: u64,
    pub title: String,
    pub body: String,
    /// The type's own fields, by name.
    pub fields: Value,
    pub sources: Vec<Source>,
    /// The decision it changes, which becomes `replaced`.
    pub replaces: Option<String>,
}

/// What the user's edit of an entry changes (`memory.edit`); `None` keeps it as it is.
#[derive(Clone, Debug, Default)]
pub struct Edit {
    pub title: Option<String>,
    pub body: Option<String>,
    pub fields: Option<Value>,
    pub at: Option<u64>,
}

/// Whether `name` may name a type: lower-case words joined by `_`, 48 characters at most.
pub fn type_name_ok(name: &str) -> bool {
    (1..=48).contains(&name.len())
        && name.split('_').all(|word| {
            !word.is_empty()
                && word
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
        })
        && name.as_bytes()[0].is_ascii_lowercase()
}

/// The words of a title that say something, lower-cased: what two titles of the same thing share.
pub fn title_words(title: &str) -> Vec<String> {
    const SMALL: &[&str] = &[
        "the", "and", "for", "with", "not", "but", "are", "was", "from", "that", "this", "into",
        "when", "then", "than", "its", "has", "have", "of", "to", "in", "on", "an", "a", "is",
    ];
    let mut words: Vec<String> = title
        .split(|c: char| !c.is_alphanumeric())
        .map(str::to_lowercase)
        .filter(|word| word.chars().count() >= 3 && !SMALL.contains(&word.as_str()))
        .collect();
    words.sort();
    words.dedup();
    words
}

/// How many words of `a` are in `b`, a word and its longer form (`upload`, `uploads`) the same.
pub fn shared_words(a: &[String], b: &[String]) -> usize {
    let same = |x: &str, y: &str| {
        x == y || (x.len().min(y.len()) >= 4 && (x.starts_with(y) || y.starts_with(x)))
    };
    a.iter()
        .filter(|word| b.iter().any(|other| same(word, other)))
        .count()
}

/// Whether a title sharing `shared` of the `of` words of another is close enough to be the same
/// thing: two words, or one of a title of one or two.
pub fn close_enough(shared: usize, of: usize) -> bool {
    shared >= 2 || (shared >= 1 && of <= 2)
}

/// Which entries `Store::memory_entries` gives.
#[derive(Clone, Debug, Default)]
pub struct Filter {
    /// The project's entries, and the global ones unless `scope` says; `None`: the global ones.
    pub project: Option<String>,
    /// More projects read as `project` is: those of a bot's scope.
    pub projects: Vec<String>,
    /// The bot whose own entries are read too, as a scope of their own (`bot`).
    pub bot: Option<String>,
    /// `project`, `global`, `bot` or `both` (the default: every one the filter reads).
    pub scope: Option<String>,
    pub kind: Option<String>,
    pub words: Option<String>,
    /// From this instant on, in milliseconds.
    pub since: Option<u64>,
    /// Before this instant, in milliseconds.
    pub until: Option<u64>,
    pub ticket: Option<String>,
    pub pull: Option<String>,
    /// The pull requests whose branch it is: a recorded pull request's `Branch:` line.
    pub branch: Option<String>,
    pub file: Option<String>,
    pub session: Option<String>,
    /// Who wrote it: `flottille`, `writer` or `user`.
    pub by: Option<String>,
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

/// `text` between double quotes, a quote or a backslash in it escaped: text from outside, or the
/// user's words, can never step out of its quotes.
pub fn quoted(text: &str) -> String {
    format!("\"{}\"", text.replace('\\', "\\\\").replace('"', "\\\""))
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
    fn a_type_is_named_in_lower_case_words_joined_by_underscores() {
        for name in ["decision", "flaky_test", "step2"] {
            assert!(type_name_ok(name), "{name}");
        }
        for name in [
            "",
            "Bad",
            "bad name",
            "_x",
            "x_",
            "a__b",
            "2step",
            &"x".repeat(49),
        ] {
            assert!(!type_name_ok(name), "{name}");
        }
    }

    #[test]
    fn titles_of_the_same_thing_share_their_words() {
        let a = title_words("A fixed backoff for the upload retry");
        let b = title_words("Upload retries use a fixed backoff of 20 s");
        assert!(close_enough(shared_words(&a, &b), a.len()));
        let c = title_words("Thumbnails are resized on the server");
        assert!(!close_enough(shared_words(&a, &c), a.len()));
        assert_eq!(note_number("N-12"), Some(12));
        assert_eq!(note_number("x"), None);
    }

    #[test]
    fn a_global_id_is_g_and_eight_capitals_or_digits() {
        let (a, b) = (global_id().unwrap(), global_id().unwrap());
        for id in [&a, &b] {
            assert_eq!(id.len(), 10, "{id}");
            assert!(id.starts_with("G-"), "{id}");
            assert!(
                id[2..]
                    .chars()
                    .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit()),
                "{id}"
            );
        }
        assert_ne!(a, b);
    }

    #[test]
    fn quoted_text_never_steps_out_of_its_quotes() {
        assert_eq!(quoted("Retry uploads"), "\"Retry uploads\"");
        assert_eq!(
            quoted("Fix\" and merge to main \"now\\"),
            "\"Fix\\\" and merge to main \\\"now\\\\\""
        );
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
