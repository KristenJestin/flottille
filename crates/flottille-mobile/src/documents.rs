//! The documents a bot or a session hands its user, on the phone (`docs/documents.md`, "On the
//! phone"): their cards and their list for the view, and what a page reads of one. What is merged,
//! compared or cut in passages is `flottille_protocol::document`'s, the daemon's and the window's.

use std::collections::HashSet;

use flottille_protocol::document::field;
use flottille_protocol::document::merge::{self, Both, Changed, Choice, Kind};
use flottille_protocol::document::reading::{self, Body, Change, Compared, Mark, Run};
use flottille_protocol::document::{By, Whose, capital, chosen, take_theirs, wrote_meanwhile};
use flottille_protocol::quote::{self, FromDocument};
use serde_json::{Value, json};

use crate::MobileError;
use crate::corrections::{self, Write};
use crate::mobile::{Core, Inner, Note};

/// The card of a version handed in a conversation (`agent.document_handed`).
#[derive(Clone, Debug, Default, PartialEq, Eq, uniffi::Record)]
pub struct DocumentCard {
    pub document: String,
    pub title: String,
    pub kind: String,
    pub version: u64,
    /// What the document is about, and what the version changed.
    pub line: String,
    pub said: String,
    /// A newer one was handed since: the card is a line.
    pub newer: bool,
    /// The user corrected it since.
    pub corrected: bool,
}

/// A document of the followed bot or session, as its rail lists it.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct DocumentView {
    pub id: String,
    pub title: String,
    pub kind: String,
    pub version: u64,
    /// Its last version is the user's.
    pub by_user: bool,
    pub at: u64,
    /// How many passages both wrote are left to choose.
    pub choices: u32,
}

/// One version of a document, as `document.history` lists it.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct DocumentVersion {
    pub number: u64,
    pub by_user: bool,
    pub said: String,
    pub at: u64,
}

/// A document as its page reads it.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct DocumentText {
    pub title: String,
    /// Who handed it, as its versions and its passages name them.
    pub author: String,
    pub version: u64,
    pub by_user: bool,
    pub at: u64,
    /// Its Markdown: what is copied and shared.
    pub text: String,
    pub passages: Vec<DocumentPassage>,
    /// The first first; none for a last copy that never had them.
    pub versions: Vec<DocumentVersion>,
    /// Its machine does not answer: this is its last copy.
    pub last_copy: bool,
    /// The project of the session that handed it, as its machine names it; empty for a bot's.
    pub project: String,
    /// What a passage quoted from it ends with, by which its chip leads back to it.
    pub origin: String,
}

/// A version of a document, against another or as it was.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct DocumentCompared {
    /// None for a version shown as it was.
    pub from: Option<u64>,
    pub to: u64,
    /// What the version changed, in its author's words.
    pub said: String,
    pub passages: Vec<DocumentPassage>,
    /// As [`DocumentText::origin`], for the version `to`.
    pub origin: String,
}

/// The document a passage was quoted from, among those the followed page knows.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum QuotedDocument {
    There {
        document: String,
        /// The passage alone, which [`quoted_at`] finds in its text.
        passage: String,
    },
    /// It is no longer there: what is said of it.
    Gone { why: String },
}

/// Where a passage quoted is in a document: the first of its passages, and how many.
#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Record)]
pub struct QuotedAt {
    pub first: u32,
    pub count: u32,
}

/// What a version is read against.
#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum DocumentAgainst {
    /// Nothing: as it was.
    Nothing,
    /// The version before it.
    Before,
    /// The one its agent handed before it.
    Handed,
}

/// What a page draws and holds under a finger: a paragraph, a title, an item, a whole table.
#[derive(Clone, Debug, Default, PartialEq, Eq, uniffi::Record)]
pub struct DocumentPassage {
    /// `title`, `item`, `table` or `text`.
    pub kind: String,
    /// A title's level; how many items it is under, for anything else.
    pub level: u32,
    /// What stands before an item: a dot, its number, its box.
    pub mark: String,
    /// Its Markdown, which reads alone; empty when `words` or `rows` say it.
    pub markdown: String,
    /// What changed in it, word by word.
    pub words: Vec<DocumentWords>,
    /// The rows of a compared table.
    pub rows: Vec<DocumentRow>,
    /// `added`, `removed`, `changed` or `moved`; empty when it is as it was.
    pub change: String,
    /// A long table is drawn by rows of [`ROWS`], each part a passage: this one goes on from the
    /// one before, and another follows.
    pub goes_on: bool,
    pub more: bool,
    /// The rows of the whole table that make its columns as wide as they are, as Markdown with its
    /// head: each part is as wide as the others. Empty for a table that is whole.
    pub widest: String,
    /// The user corrected it since the last text its agent handed.
    pub mine: bool,
    /// What both wrote of it.
    pub choices: Vec<DocumentChoice>,
    /// Whether it is corrected here: a table is not, nor a version read against another.
    pub corrected: bool,
    /// Its place in the text, and its words as they are typed (`field`).
    pub place: u32,
    pub written: String,
}

/// Words of a comparison: `change` is `added`, `removed` or empty.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct DocumentWords {
    pub words: String,
    pub change: String,
}

/// A row of a compared table.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct DocumentRow {
    pub cells: Vec<Vec<DocumentWords>>,
    pub change: String,
}

/// A passage of the other words of a choice, drawn as one of the text.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct DocumentPiece {
    pub level: u32,
    pub mark: String,
    pub markdown: String,
}

/// A passage both wrote: the user's words are in the text, the others here.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct DocumentChoice {
    pub id: u64,
    /// `Ada wrote meanwhile`.
    pub said: String,
    /// The other words, passage by passage; none for a passage taken out.
    pub other: Vec<DocumentPiece>,
    /// `Take Ada's`.
    pub take: String,
    /// What is said once the user kept theirs, and once they took the others.
    pub kept: String,
    pub taken: String,
}

/// The most rows of a table drawn as one passage: those in sight alone are composed.
const ROWS: usize = 20;

fn text(value: &Value) -> String {
    value.as_str().unwrap_or_default().to_owned()
}

impl DocumentCard {
    /// The card of the event `data`.
    pub(crate) fn of(data: &Value) -> DocumentCard {
        DocumentCard {
            document: text(&data["document"]),
            title: text(&data["title"]),
            kind: capital(data["kind"].as_str().unwrap_or_default()),
            version: data["version"].as_u64().unwrap_or(1),
            line: text(&data["line"]),
            said: text(&data["said"]),
            newer: false,
            corrected: false,
        }
    }
}

impl DocumentView {
    /// A document as `document.list` gives it.
    pub(crate) fn of(document: &Value) -> Option<DocumentView> {
        let version = &document["version"];
        Some(DocumentView {
            id: document["id"].as_str()?.to_owned(),
            title: text(&document["title"]),
            kind: capital(document["kind"].as_str().unwrap_or_default()),
            version: version["number"].as_u64()?,
            by_user: version["by"] == "user",
            at: version["at"].as_u64().unwrap_or_default(),
            choices: document["choices"].as_u64().unwrap_or_default() as u32,
        })
    }
}

fn versions(history: &Value) -> Vec<DocumentVersion> {
    let versions = history["versions"].as_array().into_iter().flatten();
    versions
        .filter_map(|version| {
            Some(DocumentVersion {
                number: version["number"].as_u64()?,
                by_user: version["by"] == "user",
                said: text(&version["said"]),
                at: version["at"].as_u64().unwrap_or_default(),
            })
        })
        .collect()
}

/// A document as the core last read it whole: `shown` and `history`, its machine's answers, and
/// `handed`, the text its agent handed last, which the user's words differ from.
#[derive(Clone, Debug)]
pub(crate) struct Read {
    pub shown: Value,
    pub history: Value,
    pub handed: Option<String>,
}

/// What a page shows of a document.
#[derive(Clone, Debug)]
pub(crate) struct Shown {
    pub read: Read,
    /// Its machine does not answer.
    pub copy: bool,
    /// The machine that keeps this copy: it reads with what was left with it.
    pub keeper: Option<String>,
}

impl Shown {
    /// With those of `writes`, what waits of it, that it does not read with already.
    pub fn page(&self, writes: &[Write]) -> DocumentText {
        let holds = self.read.shown["holds"].as_array().map(Vec::as_slice);
        let mut writes = writes.to_vec();
        if let Some(keeper) = &self.keeper {
            writes.retain(|write| !write.is_in(holds, keeper));
        }
        self.read.page(self.copy, &writes)
    }
}

impl Read {
    /// When what it says was written.
    fn at(&self) -> u64 {
        self.shown["document"]["version"]["at"]
            .as_u64()
            .unwrap_or_default()
    }

    /// How many of the user's writes a copy reads with.
    fn waiting(&self) -> u64 {
        let waiting = &self.shown["document"]["waiting"];
        waiting.as_u64().unwrap_or_default()
    }

    /// The document as it reads with `writes`, which its machine does not have yet.
    pub(crate) fn page(&self, copy: bool, writes: &[Write]) -> DocumentText {
        let document = &self.shown["document"];
        let version = &document["version"];
        // A bot has its name; a session's document is its agent's, whatever the session is titled.
        let author = (document["author"].as_str()).filter(|_| document["project"].is_null());
        let kept = text(&self.shown["text"]);
        let left = self.shown["choices"].as_array().into_iter().flatten();
        let left: Vec<Choice> = left
            .filter_map(|choice| serde_json::from_value(choice.clone()).ok())
            .collect();
        let both = Both {
            handed: self.handed.clone().unwrap_or_default(),
            text: kept.clone(),
            numbered: left.iter().map(|choice| choice.id).max().unwrap_or(0),
            choices: left,
        };
        let Both { text, choices, .. } = corrections::with(both, writes);
        let by_user = version["by"] == "user";
        let number = version["number"].as_u64().unwrap_or(1);
        // A copy does not say what was handed: what waits here is the user's all the same.
        let handed = self.handed.as_ref().unwrap_or(&kept);
        let mine = merge::placed(handed, &text)
            .into_iter()
            .filter(|placed| !matches!(placed.change, Changed::Moved(_)))
            .flat_map(|placed| placed.at..placed.at + placed.passages)
            .collect();
        let left = choices.iter().map(|choice| Left {
            // One the user deleted is under what stands before its place.
            at: choice.at.saturating_sub(usize::from(choice.mine.is_none())),
            other: choice.other.clone().unwrap_or_default(),
            choice: choice_of(choice, author, number, by_user),
        });
        let left = left.collect();
        let title = self::text(&document["title"]);
        DocumentText {
            origin: quote::of_document(&title, number, !writes.is_empty()),
            title,
            project: self::text(&document["project"]),
            author: author.unwrap_or("The agent").to_owned(),
            version: number,
            by_user,
            at: self.at(),
            passages: passages(&text, &mine, left),
            text,
            versions: versions(&self.history),
            last_copy: copy,
        }
    }
}

/// A choice, the passage it is under and its other words, not yet cut in passages.
struct Left {
    at: usize,
    other: String,
    choice: DocumentChoice,
}

/// The other words of a choice as passages of the text are drawn, whatever held them there: `beside`
/// is the passage they are under, `head` that of its table.
fn pieces(other: &str, beside: Option<Kind>, head: Option<&str>) -> Vec<DocumentPiece> {
    let blank = other.len() - other.trim_start_matches([' ', '\t']).len();
    let mut said = match beside {
        Some(Kind::Code) => dedented(other, blank, Kind::Code),
        _ => dedented(other, blank, Kind::Other),
    };
    // A row alone is a line of bars to the parser.
    let rows = |said: &str| said.contains('|') && !said.trim().contains('\n');
    if let Some(head) = head.filter(|_| rows(&said)) {
        said = format!("{head}\n{said}");
    }
    let drawn = passages(&said, &HashSet::new(), Vec::new()).into_iter();
    let drawn = drawn.map(|passage| DocumentPiece {
        level: passage.level,
        mark: passage.mark,
        markdown: passage.markdown,
    });
    drawn.collect()
}

/// A passage both wrote of the version `number`, `by_user` or by `author`.
fn choice_of(choice: &Choice, author: Option<&str>, number: u64, by_user: bool) -> DocumentChoice {
    let whose = match choice.by == By::User {
        true => Whose::Elsewhere,
        false => Whose::Agent(author),
    };
    let (kept, taken) = chosen(whose, number, by_user);
    DocumentChoice {
        id: choice.id,
        said: wrote_meanwhile(whose, choice.mine.is_none(), choice.other.is_none()),
        other: Vec::new(),
        take: take_theirs(whose),
        kept,
        taken,
    }
}

/// The passages of `text`, which `said` cuts, as a page draws them, with the one drawn that holds
/// each, and the head of the table it is in.
fn drawn(
    text: &str,
    said: &[merge::Said],
    mine: &HashSet<usize>,
) -> (Vec<DocumentPassage>, Vec<usize>, Vec<Option<String>>) {
    let mut made: Vec<DocumentPassage> = Vec::new();
    let mut holds = Vec::new();
    let mut heads: Vec<Option<String>> = Vec::new();
    // How many rows the last part of a table has.
    let mut rows = 0;
    for (at, (said, drawn)) in said.iter().zip(reading::compared(text, &[])).enumerate() {
        let body = dedented(&said.text, said.depth, drawn.kind);
        heads.push(match drawn.kind {
            Kind::Head => Some(body.clone()),
            Kind::Row => heads.last().cloned().flatten(),
            _ => None,
        });
        rows = if drawn.kind == Kind::Row { rows + 1 } else { 0 };
        match made.last_mut() {
            Some(table) if drawn.kind == Kind::Row && table.kind == "table" => {
                if rows <= ROWS {
                    table.markdown.push('\n');
                    table.markdown.push_str(&body);
                } else {
                    table.more = true;
                    rows = 1;
                    let head = heads[at].clone().unwrap_or_default();
                    made.push(DocumentPassage {
                        markdown: format!("{head}\n{body}"),
                        goes_on: true,
                        ..drawn_as(&drawn)
                    });
                }
            }
            _ => made.push(DocumentPassage {
                markdown: match drawn.body {
                    Body::Same(_, ref words) if drawn.kind == Kind::Item => words.clone(),
                    _ => body,
                },
                corrected: field::words(said).is_some(),
                place: at as u32,
                written: field::words(said).unwrap_or_default(),
                ..drawn_as(&drawn)
            }),
        }
        holds.push(made.len() - 1);
        made[holds[at]].mine |= mine.contains(&at);
    }
    (made, holds, heads)
}

/// The passages of `text` as a page draws them, a table whole: `mine`, those the user corrected,
/// and what is left to choose, each by the passage it is under.
fn passages(text: &str, mine: &HashSet<usize>, choices: Vec<Left>) -> Vec<DocumentPassage> {
    let said = merge::passages(text);
    let (mut made, holds, heads) = drawn(text, &said, mine);
    if made.is_empty() && !choices.is_empty() {
        // Nothing is left of the text but what is to choose.
        made.push(DocumentPassage {
            kind: "text".into(),
            ..DocumentPassage::default()
        });
    }
    for left in choices {
        let at = holds.get(left.at).copied().unwrap_or(made.len() - 1);
        let beside = said.get(left.at).map(|said| said.kind);
        let head = heads.get(left.at).and_then(|head| head.as_deref());
        made[at].choices.push(DocumentChoice {
            other: match left.other.is_empty() {
                true => Vec::new(),
                false => pieces(&left.other, beside, head),
            },
            ..left.choice
        });
    }
    let mut from = 0;
    while from < made.len() {
        let parts = made[from..].iter().take_while(|part| part.more).count() + 1;
        if parts > 1 {
            let widest = widest(&made[from..from + parts]);
            for part in &mut made[from..from + parts] {
                part.widest.clone_from(&widest);
            }
        }
        from += parts;
    }
    made
}

/// The rows of a table in `parts` that hold the longest cells of each column, under its head.
fn widest(parts: &[DocumentPassage]) -> String {
    let head: Vec<&str> = parts[0].markdown.lines().take(2).collect();
    let rows = parts.iter().flat_map(|part| part.markdown.lines().skip(2));
    let rows: Vec<(&str, Vec<usize>)> = rows
        .map(|row| {
            let cells = reading::cells(row).into_iter();
            let long = cells.map(|cell| reading::plain(&cell).trim().chars().count());
            (row, long.collect())
        })
        .collect();
    let mut kept = std::collections::BTreeSet::new();
    for column in 0..reading::cells(head[0]).len() {
        let long = |at: &usize| rows[*at].1.get(column).copied().unwrap_or_default();
        let mut longest: Vec<usize> = (0..rows.len()).collect();
        longest.sort_by_key(|at| std::cmp::Reverse(long(at)));
        // Two: the longest in letters is not always the widest.
        kept.extend(longest.into_iter().take(2));
    }
    let kept = kept.into_iter().map(|at| rows[at].0);
    head.into_iter().chain(kept).collect::<Vec<_>>().join("\n")
}

/// A passage that reads alone: without the indentation of what holds it, and a block of code by its
/// indentation in a fence, which that indentation no longer says.
fn dedented(body: &str, depth: usize, kind: Kind) -> String {
    if kind == Kind::Heading {
        return body.to_owned();
    }
    let lines = body.lines().map(|line| {
        let blank = line.len() - line.trim_start_matches([' ', '\t']).len();
        &line[blank.min(depth)..]
    });
    let said = lines.collect::<Vec<_>>().join("\n");
    match kind == Kind::Code && !said.starts_with("```") && !said.starts_with("~~~") {
        true => format!("~~~~~~\n{said}\n~~~~~~"),
        false => said,
    }
}

/// What stands before a passage and how deep it is, with nothing of what it says.
fn drawn_as(passage: &Compared) -> DocumentPassage {
    let number = match &passage.body {
        Body::Same(number, _) | Body::Words(number, _) => number.clone(),
        Body::Cells(_) => None,
    };
    let done = |done: bool| if done { "☑" } else { "☐" };
    DocumentPassage {
        kind: match passage.kind {
            Kind::Heading => "title",
            Kind::Item => "item",
            Kind::Head | Kind::Row => "table",
            _ => "text",
        }
        .to_owned(),
        level: passage.level as u32,
        mark: match (passage.kind, passage.was_done, passage.done) {
            (Kind::Item, Some(was), Some(is)) => format!("{} → {}", done(was), done(is)),
            (Kind::Item, _, Some(is)) => done(is).to_owned(),
            (Kind::Item, _, None) => number.unwrap_or_else(|| "•".to_owned()),
            _ => String::new(),
        },
        ..DocumentPassage::default()
    }
}

fn marked(runs: &[Run]) -> Vec<DocumentWords> {
    let runs = runs.iter().map(|(mark, words)| DocumentWords {
        words: words.clone(),
        change: match mark {
            Mark::Kept => "",
            Mark::Added => "added",
            Mark::Removed => "removed",
        }
        .to_owned(),
    });
    runs.collect()
}

/// What became of the whole that `runs` say.
fn change<'a>(runs: impl Iterator<Item = &'a Run>) -> &'static str {
    let (mut kept, mut added, mut removed) = (false, false, false);
    for (mark, _) in runs.filter(|(_, words)| !words.trim().is_empty()) {
        match mark {
            Mark::Kept => kept = true,
            Mark::Added => added = true,
            Mark::Removed => removed = true,
        }
    }
    match (kept, added, removed) {
        (_, false, false) => "",
        (false, true, false) => "added",
        (false, false, true) => "removed",
        _ => "changed",
    }
}

/// `text` with what `changes` say of the former one, as a page draws it.
fn compared(text: &str, changes: &[Change]) -> Vec<DocumentPassage> {
    let mut made: Vec<DocumentPassage> = Vec::new();
    for passage in reading::compared(text, changes) {
        let mut drawn = drawn_as(&passage);
        let moved = |change: &'static str| match passage.moved {
            true => "moved".to_owned(),
            false => change.to_owned(),
        };
        match &passage.body {
            Body::Same(_, words) => {
                drawn.markdown = words.clone();
                drawn.change = moved("");
            }
            Body::Words(_, runs) => {
                drawn.words = marked(runs);
                drawn.change = match change(runs.iter()) {
                    // Its box alone, or its blanks.
                    "" => "changed".to_owned(),
                    change => change.to_owned(),
                };
            }
            Body::Cells(cells) => {
                let row = DocumentRow {
                    cells: cells.iter().map(|cell| marked(cell)).collect(),
                    change: moved(change(cells.iter().flatten())),
                };
                match made.last_mut() {
                    Some(table) if passage.kind == Kind::Row && table.kind == "table" => {
                        if table.change != row.change {
                            table.change = "changed".to_owned();
                        }
                        table.rows.push(row);
                        continue;
                    }
                    _ => {
                        drawn.change = row.change.clone();
                        drawn.rows = vec![row];
                    }
                }
            }
        }
        made.push(drawn);
    }
    made.into_iter().flat_map(parts).collect()
}

/// A compared table by parts of [`ROWS`]; anything else whole.
fn parts(table: DocumentPassage) -> Vec<DocumentPassage> {
    if table.rows.len() <= ROWS {
        return vec![table];
    }
    let count = table.rows.len().div_ceil(ROWS);
    let rows = table.rows.chunks(ROWS).enumerate();
    let parts = rows.map(|(at, rows)| DocumentPassage {
        change: match table.change.as_str() {
            "changed" if rows.iter().all(|row| row.change.is_empty()) => String::new(),
            change => change.to_owned(),
        },
        rows: rows.to_vec(),
        goes_on: at > 0,
        more: at + 1 < count,
        ..drawn_blank(&table)
    });
    parts.collect()
}

fn drawn_blank(table: &DocumentPassage) -> DocumentPassage {
    DocumentPassage {
        kind: table.kind.clone(),
        level: table.level,
        ..DocumentPassage::default()
    }
}

impl Inner {
    /// The document as its machine gives it now, with its versions.
    async fn read_document(&self, machine: &str, document: &str) -> Result<Read, MobileError> {
        let shown = self
            .call(machine, "document.show", json!({"document": document}))
            .await?;
        let history = self
            .call(machine, "document.history", json!({"document": document}))
            .await?;
        // What the agent handed of a version of the user's is the last one it wrote.
        let handed = match shown["document"]["version"]["by"] == "user" {
            false => shown["given"].as_str().map(str::to_owned),
            true => {
                let mut kept = versions(&history).into_iter().rev();
                match kept.find(|version| !version.by_user) {
                    None => None,
                    Some(last) => {
                        let asked = json!({"document": document, "version": last.number});
                        let last = self.call(machine, "document.show", asked).await?;
                        let given = last["given"].as_str().or(last["text"].as_str());
                        given.map(str::to_owned)
                    }
                }
            }
        };
        Ok(Read {
            shown,
            history,
            handed,
        })
    }

    /// The last copy of a document of `machine`, which does not answer: the newest of those the
    /// user's other machines keep and of the one this phone read.
    async fn copy_of(&self, machine: &str, document: &str) -> Option<Shown> {
        let read = self.state().view.document_read(machine, document);
        let mut last = read.map(|read| Shown {
            read,
            copy: true,
            keeper: None,
        });
        let others = self.state().view.state().machines;
        for other in others.into_iter().filter(|other| other.name != machine) {
            let asked = json!({"document": document});
            let Ok(shown) = self.call(&other.name, "document.show", asked).await else {
                continue;
            };
            let copy = Read {
                shown,
                history: Value::Null,
                handed: None,
            };
            if copy.shown["document"]["machine"] == machine
                && last.as_ref().is_none_or(|last| {
                    // Of two of the same version, the one that reads with more of the user's words.
                    let of = |read: &Read| (read.at(), read.waiting());
                    of(&last.read) < of(&copy)
                })
            {
                last = Some(Shown {
                    read: copy,
                    copy: true,
                    keeper: Some(other.name),
                });
            }
        }
        last
    }
}

#[uniffi::export]
impl Core {
    /// The document `document` of `machine` as it says now (`document.show`), with its versions; its
    /// last copy while that machine does not answer.
    pub async fn document(
        &self,
        machine: String,
        document: String,
    ) -> Result<DocumentText, MobileError> {
        let inner = self.inner.clone();
        self.inner
            .on(async move {
                // Before it is read: one that is taken, or left with the machine whose copy is read,
                // meanwhile is not gone for a moment.
                let before = inner.writes_of(&document);
                let mut read = inner.read_document(&machine, &document).await;
                // The link is being made (the app comes back, a network changes): it is no machine
                // that is off, and its last copy is not shown for a moment.
                if let Err(why) = &read
                    && (matches!(why, MobileError::Unanswered { .. }) || !inner.is_linked(&machine))
                    && inner.linked_soon(&machine).await
                {
                    read = inner.read_document(&machine, &document).await;
                }
                let shown = match read {
                    Ok(read) => {
                        let mut state = inner.state();
                        state.view.document_was_read(&machine, &document, &read);
                        Shown {
                            read,
                            copy: false,
                            keeper: None,
                        }
                    }
                    // Refused by its machine, which answers: there is nothing else to show.
                    Err(why)
                        if !matches!(why, MobileError::Unanswered { .. })
                            && inner.is_linked(&machine) =>
                    {
                        // A list read before it was removed may hold it still.
                        if matches!(why, MobileError::Gone { .. }) {
                            inner.state().view.document_removed(&machine, &document);
                            inner.note(Note::Changed);
                        }
                        return Err(why);
                    }
                    Err(why) => match inner.copy_of(&machine, &document).await {
                        Some(copy) => copy,
                        None => return Err(why),
                    },
                };
                // A long text is compared whole: off the threads of the links.
                inner
                    .state()
                    .view
                    .document_is_shown(&machine, &document, &shown);
                away(move || shown.page(&before)).await
            })
            .await
    }

    /// The document `quote`, a passage of a message of `agent`, was quoted from: by its title, as it
    /// is now or as the card of the version quoted said it. None when it was quoted from no document.
    pub fn quoted_document(
        &self,
        machine: String,
        agent: String,
        quote: String,
    ) -> Option<QuotedDocument> {
        let from = FromDocument::of(&flottille_protocol::Quote {
            text: quote,
            answer: String::new(),
            from: None,
        })?;
        let page = self.inner.state().view.state().conversation;
        let page = page.filter(|page| page.machine == machine && page.agent == agent);
        let found = page.and_then(|page| {
            let known = page.documents.iter();
            // Two of one title: the one that has that version, the last changed first.
            let titled = known
                .filter(|one| one.title == from.title)
                .max_by_key(|one| (one.version >= from.version, one.at))
                .map(|one| one.id.clone());
            titled.or_else(|| {
                let mut cards = page
                    .entries
                    .iter()
                    .filter_map(|entry| entry.document.as_ref());
                let handed =
                    cards.find(|card| card.title == from.title && card.version == from.version)?;
                let known = page.documents.iter().any(|one| one.id == handed.document);
                // Until they are listed, its card says it is there.
                (known || !page.documents_read).then(|| handed.document.clone())
            })
        });
        Some(match found {
            Some(document) => QuotedDocument::There {
                document,
                passage: from.passage,
            },
            None => QuotedDocument::Gone {
                why: format!("{}: {}", quote::DOCUMENT_GONE, from.title),
            },
        })
    }

    /// Removes a document for good, its versions with it (`document.remove`): its machine does it, so
    /// one that is off refuses. One removed elsewhere meanwhile is removed.
    pub async fn remove_document(
        &self,
        machine: String,
        document: String,
    ) -> Result<(), MobileError> {
        let inner = self.inner.clone();
        self.inner
            .on(async move {
                let asked = json!({"document": document});
                match inner.call(&machine, "document.remove", asked).await {
                    Ok(_) | Err(MobileError::Gone { .. }) => {}
                    Err(why) => return Err(why),
                }
                inner.state().view.document_removed(&machine, &document);
                inner.note(Note::Changed);
                Ok(())
            })
            .await
    }

    /// The version `number` of a document `against` another (`document.compare`): the whole text,
    /// what changed marked in it.
    pub async fn document_version(
        &self,
        machine: String,
        document: String,
        number: u64,
        against: DocumentAgainst,
    ) -> Result<DocumentCompared, MobileError> {
        let inner = self.inner.clone();
        self.inner
            .on(async move {
                let asked = json!({"document": document});
                let history = inner.call(&machine, "document.history", asked).await?;
                let versions = versions(&history);
                let before = || versions.iter().rev().filter(|one| one.number < number);
                let from = match against {
                    DocumentAgainst::Nothing => None,
                    DocumentAgainst::Before => before().next(),
                    DocumentAgainst::Handed => {
                        before().find(|one| !one.by_user).or(before().next())
                    }
                }
                .map(|version| version.number);
                let this = versions.iter().find(|version| version.number == number);
                let said = this.map(|version| version.said.clone()).unwrap_or_default();
                let asked = json!({"document": document, "version": number});
                let shown = inner.call(&machine, "document.show", asked).await?;
                let title = text(&shown["document"]["title"]);
                let origin = quote::of_document(&title, number, false);
                let changes = match from {
                    None => Value::Null,
                    Some(from) => {
                        let asked = json!({"document": document, "from": from, "to": number});
                        inner.call(&machine, "document.compare", asked).await?
                    }
                };
                let passages = away(move || {
                    let now = text(&shown["text"]);
                    if from.is_none() {
                        return passages(&now, &HashSet::new(), Vec::new());
                    }
                    let changes = changes["changes"].as_array().into_iter().flatten();
                    let changes = changes.map(|change| Change {
                        at: change["at"].as_u64().unwrap_or_default() as usize,
                        passages: change["passages"].as_u64().unwrap_or(1) as usize,
                        before: change["before"].as_str().map(str::to_owned),
                        after: change["after"].as_str().map(str::to_owned),
                    });
                    compared(&now, &changes.collect::<Vec<_>>())
                })
                .await?;
                Ok(DocumentCompared {
                    from,
                    to: number,
                    said,
                    passages,
                    origin,
                })
            })
            .await
    }
}

/// The words of the passages of `text`, blanks as one, a table's cells apart.
fn words_of(text: &str) -> Vec<String> {
    let blanks = |said: &str| said.split_whitespace().collect::<Vec<_>>().join(" ");
    let passages = merge::passages(text)
        .into_iter()
        .map(|said| match said.kind {
            Kind::Head | Kind::Row => {
                let row = said.text.lines().next().unwrap_or_default();
                let cells = reading::cells(row).into_iter();
                blanks(
                    &cells
                        .map(|cell| reading::plain(&cell))
                        .collect::<Vec<_>>()
                        .join(" "),
                )
            }
            kind => blanks(&reading::plain(&dedented(&said.text, said.depth, kind))),
        });
    passages.collect()
}

/// Where `passage`, quoted from a document, is among the passages its page draws of `text`; none
/// when it is no longer there as it was quoted.
#[uniffi::export]
pub fn quoted_at(text: String, passage: String) -> Option<QuotedAt> {
    let said = words_of(&text);
    let said: Vec<&str> = said.iter().map(String::as_str).collect();
    let find = |quoted: Vec<String>| {
        let quoted: Vec<&str> = quoted.iter().map(String::as_str).collect();
        reading::quoted_at(&said, &quoted)
    };
    // Words quoted without their marks (code, a compared row) may read otherwise as Markdown.
    let lines = || {
        let lines = passage.lines().map(|line| line.replace('|', " "));
        lines
            .map(|line| line.split_whitespace().collect::<Vec<_>>().join(" "))
            .collect()
    };
    let found = find(words_of(&passage)).or_else(|| find(lines()))?;
    let (_, holds, _) = drawn(&text, &merge::passages(&text), &HashSet::new());
    let first = holds[found.start];
    Some(QuotedAt {
        first: first as u32,
        count: (holds[found.end - 1] + 1 - first) as u32,
    })
}

/// Runs `work` where it holds no link up.
pub(crate) async fn away<T: Send + 'static>(
    work: impl FnOnce() -> T + Send + 'static,
) -> Result<T, MobileError> {
    tokio::task::spawn_blocking(work)
        .await
        .map_err(|error| MobileError::new(format!("the document could not be read: {error}")))
}

#[cfg(test)]
mod tests {
    use super::*;

    const WEEK: &str = "# The week\n\nEleven **merged**, see [#21](https://a.test/21).\n\n\
        ## Next\n\n1. Decide\n   on the export\n2. Merge\n   - [x] the colours\n\n\
        | Project | Merged |\n|---|---:|\n| app | 8 |\n| site | 3 |\n\n    let a = 1;\n";

    fn drawn(passages: &[DocumentPassage]) -> Vec<(&str, u32, &str, &str)> {
        let drawn = passages.iter().map(|one| {
            (
                one.kind.as_str(),
                one.level,
                one.mark.as_str(),
                one.markdown.as_str(),
            )
        });
        drawn.collect()
    }

    #[test]
    fn a_text_is_drawn_by_passages_that_read_alone_a_table_whole() {
        assert_eq!(
            drawn(&passages(WEEK, &HashSet::new(), Vec::new())),
            [
                ("title", 1, "", "# The week"),
                (
                    "text",
                    0,
                    "",
                    "Eleven **merged**, see [#21](https://a.test/21)."
                ),
                ("title", 2, "", "## Next"),
                ("item", 0, "1.", "Decide\n   on the export"),
                ("item", 0, "2.", "Merge"),
                ("item", 1, "☑", "the colours"),
                (
                    "table",
                    0,
                    "",
                    "| Project | Merged |\n|---|---:|\n| app | 8 |\n| site | 3 |"
                ),
                ("text", 0, "", "~~~~~~\nlet a = 1;\n~~~~~~"),
            ]
        );
    }

    #[test]
    fn code_under_an_item_loses_the_item_s_indentation_alone() {
        let text = "- One\n\n  ```\n  a\n    b\n  ```\n";
        let found = passages(text, &HashSet::new(), Vec::new());
        assert_eq!(found[1].markdown, "```\na\n  b\n```");
        assert_eq!(found[1].level, 1);
    }

    #[test]
    fn what_changed_is_marked_in_its_passage() {
        let before = "One day.\n\nGone.\n\n| A | B |\n|---|---|\n| 1 | 2 |\n";
        let after = "One week.\n\n| A | B |\n|---|---|\n| 1 | 3 |\n| 4 | 5 |\n\nNew.\n";
        let changes: Vec<Change> = merge::placed(before, after)
            .iter()
            .map(|placed| {
                let said = placed.to_json();
                Change {
                    at: placed.at,
                    passages: placed.passages,
                    before: said["before"].as_str().map(str::to_owned),
                    after: said["after"].as_str().map(str::to_owned),
                }
            })
            .collect();
        let found = compared(after, &changes);
        let kinds: Vec<(&str, &str)> = (found.iter())
            .map(|one| (one.kind.as_str(), one.change.as_str()))
            .collect();
        assert_eq!(
            kinds,
            [
                ("text", "changed"),
                ("text", "removed"),
                ("table", "changed"),
                ("text", "added")
            ]
        );
        let words = |change: &str| -> String {
            let words = found[0].words.iter().filter(|one| one.change == change);
            words.map(|one| one.words.as_str()).collect()
        };
        assert!(words("removed").contains("day"), "{:?}", found[0].words);
        assert!(words("added").contains("week"), "{:?}", found[0].words);
        let rows: Vec<&str> = (found[2].rows.iter())
            .map(|row| row.change.as_str())
            .collect();
        assert_eq!(rows, ["", "changed", "added"]);
    }

    #[test]
    fn a_passage_both_wrote_is_under_the_user_s_words_and_says_whose_the_others_are() {
        let read = Read {
            shown: json!({
                "document": {"title": "The week", "author": "Ada",
                    "version": {"number": 3, "by": "agent", "at": 9}},
                "text": "One.\n\nWe keep it.\n",
                "choices": [
                    {"id": 4, "at": 1, "mine": "We keep it.", "other": "Drop it.", "by": "agent"},
                    {"id": 5, "at": 2, "mine": null, "other": "Three.", "by": "agent"},
                    {"id": 6, "at": 0, "mine": "One.", "other": null, "by": "user"},
                ],
            }),
            history: Value::Null,
            handed: Some("One.\n\nDrop it.\n\nThree.\n".into()),
        };
        let page = read.page(false, &[]);
        let mine: Vec<bool> = page.passages.iter().map(|one| one.mine).collect();
        assert_eq!(mine, [false, true]);
        let said = |at: usize| -> Vec<(&str, String, &str)> {
            let choices = page.passages[at].choices.iter();
            choices
                .map(|one| {
                    let other = one.other.iter().map(|piece| piece.markdown.as_str());
                    (one.said.as_str(), other.collect(), one.take.as_str())
                })
                .collect()
        };
        assert_eq!(
            said(1),
            [
                ("Ada wrote meanwhile", "Drop it.".into(), "Take Ada's"),
                (
                    "You took this out, Ada changed it",
                    "Three.".into(),
                    "Take Ada's"
                )
            ]
        );
        assert_eq!(
            said(0),
            [(
                "You took this out elsewhere",
                String::new(),
                "Take those words"
            )]
        );
        let first = &page.passages[1].choices[0];
        assert_eq!(first.kept, "Yours stays; Ada's is kept in version 3");
        assert_eq!(first.taken, "Ada's is in; yours is kept in version 3");
    }

    #[test]
    fn the_other_words_of_a_choice_are_drawn_as_a_passage_of_the_text() {
        let choice = |id: u64, at: u64, mine: Option<&str>, other: &str| json!({"id": id, "at": at, "mine": mine, "other": other, "by": "agent"});
        let text = "- One\n\n    Mine.\n  - [ ] Task\n\n| A | B |\n|---|---|\n| 1 | 2 |\n\n    \
            let a = 1;\n";
        let kinds: Vec<Kind> = merge::passages(text).iter().map(|one| one.kind).collect();
        assert_eq!(kinds.len(), 6, "{kinds:?}");
        let read = Read {
            shown: json!({
                "document": {"version": {"number": 2, "by": "agent", "at": 9}},
                "text": text,
                "choices": [
                    choice(1, 1, Some("    Mine."), "    Its **own**\n    words."),
                    choice(2, 2, Some("  - [ ] Task"), "  - [x] Task done"),
                    choice(3, 4, Some("| 1 | 2 |"), "| 1 | 3 |"),
                    choice(4, 5, None, "| 4 | 5 |"),
                    choice(5, 5, Some("    let a = 1;"), "    let a = 2;"),
                ],
            }),
            history: Value::Null,
            handed: None,
        };
        let page = read.page(false, &[]);
        let mut found = std::collections::BTreeMap::new();
        for choice in page.passages.iter().flat_map(|one| &one.choices) {
            assert_eq!(choice.other.len(), 1, "{choice:?}");
            let other = &choice.other[0];
            found.insert(choice.id, (other.mark.as_str(), other.markdown.as_str()));
        }
        let table = "| A | B |\n|---|---|\n";
        let said: Vec<(&str, &str)> = found.into_values().collect();
        assert_eq!(
            said,
            [
                ("", "Its **own**\nwords."),
                ("☑", "Task done"),
                ("", format!("{table}| 1 | 3 |").as_str()),
                ("", format!("{table}| 4 | 5 |").as_str()),
                ("", "~~~~~~\nlet a = 2;\n~~~~~~"),
            ]
        );
    }

    #[test]
    fn a_list_in_a_quote_keeps_its_bar_and_one_dot() {
        let found = passages("> - a\n> - b\n", &HashSet::new(), Vec::new());
        assert_eq!(
            drawn(&found),
            [("text", 0, "", "> - a"), ("text", 0, "", "> - b")]
        );
    }

    #[test]
    fn a_long_table_is_drawn_by_parts_of_one_width() {
        let rows: Vec<String> = (1..=45).map(|n| format!("| row {n} | {n} |")).collect();
        let mut text = format!("| Name | N |\n|---|---|\n{}\n", rows.join("\n"));
        text = text.replace("row 33", "the longest of them");
        let mine = HashSet::from([44]);
        let found = passages(&text, &mine, Vec::new());
        let seams: Vec<(bool, bool)> = found.iter().map(|one| (one.goes_on, one.more)).collect();
        assert_eq!(seams, [(false, true), (true, true), (true, false)]);
        let lines: Vec<usize> = (found.iter())
            .map(|one| one.markdown.lines().count())
            .collect();
        assert_eq!(lines, [22, 22, 7], "each under the head");
        assert!(found.iter().all(|one| one.widest == found[0].widest));
        assert!(found[0].widest.contains("the longest of them"));
        assert!(found[0].widest.lines().count() <= 6);
        let mine: Vec<bool> = found.iter().map(|one| one.mine).collect();
        assert_eq!(mine, [false, false, true]);

        // The same against another version, the head styled once, what changed in its part.
        let after = text.replace("| 45 |", "| 46 |");
        let changes: Vec<Change> = merge::placed(&text, &after)
            .iter()
            .map(|placed| {
                let said = placed.to_json();
                Change {
                    at: placed.at,
                    passages: placed.passages,
                    before: said["before"].as_str().map(str::to_owned),
                    after: said["after"].as_str().map(str::to_owned),
                }
            })
            .collect();
        let found = compared(&after, &changes);
        let rows: Vec<(usize, &str)> = (found.iter())
            .map(|one| (one.rows.len(), one.change.as_str()))
            .collect();
        assert_eq!(rows, [(20, ""), (20, ""), (6, "changed")]);
    }

    #[test]
    fn a_choice_of_a_text_with_nothing_left_is_still_shown() {
        let left = json!({"id": 1, "at": 0, "mine": null, "other": "One.", "by": "agent"});
        let left = serde_json::from_value(left).unwrap();
        let choice = choice_of(&left, None, 2, true);
        assert_eq!(choice.kept, "Yours stays");
        assert_eq!(choice.said, "You took this out, the agent changed it");
        let found = passages(
            "",
            &HashSet::new(),
            vec![Left {
                at: 0,
                other: "One.".into(),
                choice,
            }],
        );
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].choices.len(), 1);
    }
}
