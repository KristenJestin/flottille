//! The documents a bot or a session hands its user, on the phone (`docs/documents.md`, "On the
//! phone"): their cards and their list for the view, and what a page reads of one. What is merged,
//! compared or cut in passages is `flottille_protocol::document`'s, the daemon's and the window's.

use std::collections::HashSet;

use flottille_protocol::document::merge::{self, Changed, Kind};
use flottille_protocol::document::reading::{self, Body, Change, Compared, Mark, Run};
use flottille_protocol::document::{Whose, capital, chosen, take_theirs, wrote_meanwhile};
use serde_json::{Value, json};

use crate::MobileError;
use crate::mobile::{Core, Inner};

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
    /// The user corrected it since the last text its agent handed.
    pub mine: bool,
    /// What both wrote of it.
    pub choices: Vec<DocumentChoice>,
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

/// A passage both wrote: the user's words are in the text, the others here.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct DocumentChoice {
    pub id: u64,
    /// `Ada wrote meanwhile`.
    pub said: String,
    /// The other words, as Markdown; empty for a passage taken out.
    pub other: String,
    /// `Take Ada's`.
    pub take: String,
    /// What is said once the user kept theirs, and once they took the others.
    pub kept: String,
    pub taken: String,
}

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

impl Read {
    /// When what it says was written.
    fn at(&self) -> u64 {
        self.shown["document"]["version"]["at"]
            .as_u64()
            .unwrap_or_default()
    }

    fn page(&self, copy: bool) -> DocumentText {
        let document = &self.shown["document"];
        let version = &document["version"];
        // A bot has its name; a session's document is its agent's, whatever the session is titled.
        let author = (document["author"].as_str()).filter(|_| document["project"].is_null());
        let said = text(&self.shown["text"]);
        let by_user = version["by"] == "user";
        let number = version["number"].as_u64().unwrap_or(1);
        let mine = (self.handed.iter())
            .flat_map(|handed| merge::placed(handed, &said))
            .filter(|placed| !matches!(placed.change, Changed::Moved(_)))
            .flat_map(|placed| placed.at..placed.at + placed.passages)
            .collect();
        let left = self.shown["choices"].as_array().into_iter().flatten();
        let left = left.filter_map(|choice| {
            let at = choice["at"].as_u64().unwrap_or_default() as usize;
            // One the user deleted is under what stands before its place.
            let at = at.saturating_sub(usize::from(choice["mine"].is_null()));
            Some((at, choice_of(choice, author, number, by_user)?))
        });
        DocumentText {
            title: text(&document["title"]),
            author: author.unwrap_or("The agent").to_owned(),
            version: number,
            by_user,
            at: self.at(),
            passages: passages(&said, &mine, left.collect()),
            text: said,
            versions: versions(&self.history),
            last_copy: copy,
        }
    }
}

/// A passage both wrote of the version `number`, `by_user` or by `author`.
fn choice_of(
    choice: &Value,
    author: Option<&str>,
    number: u64,
    by_user: bool,
) -> Option<DocumentChoice> {
    let whose = match choice["by"] == "user" {
        true => Whose::Elsewhere,
        false => Whose::Agent(author),
    };
    let (kept, taken) = chosen(whose, number, by_user);
    Some(DocumentChoice {
        id: choice["id"].as_u64()?,
        said: wrote_meanwhile(whose, choice["mine"].is_null(), choice["other"].is_null()),
        other: text(&choice["other"]),
        take: take_theirs(whose),
        kept,
        taken,
    })
}

/// The passages of `text` as a page draws them, a table whole: `mine`, those the user corrected,
/// and what is left to choose, each by the passage it is under.
fn passages(
    text: &str,
    mine: &HashSet<usize>,
    choices: Vec<(usize, DocumentChoice)>,
) -> Vec<DocumentPassage> {
    let mut made: Vec<DocumentPassage> = Vec::new();
    // The one drawn that holds each passage.
    let mut holds = Vec::new();
    let said = merge::passages(text);
    for (at, (said, drawn)) in said.iter().zip(reading::compared(text, &[])).enumerate() {
        let body = dedented(&said.text, said.depth, said.kind);
        match made.last_mut() {
            Some(table) if said.kind == Kind::Row && table.kind == "table" => {
                table.markdown.push('\n');
                table.markdown.push_str(&body);
            }
            _ => made.push(DocumentPassage {
                markdown: match drawn.body {
                    Body::Same(_, ref words) if said.kind == Kind::Item => words.clone(),
                    _ => body,
                },
                ..drawn_as(&drawn)
            }),
        }
        holds.push(made.len() - 1);
        made[holds[at]].mine |= mine.contains(&at);
    }
    if made.is_empty() && !choices.is_empty() {
        // Nothing is left of the text but what is to choose.
        made.push(DocumentPassage {
            kind: "text".into(),
            ..DocumentPassage::default()
        });
    }
    for (at, choice) in choices {
        let at = holds.get(at).copied().unwrap_or(made.len() - 1);
        made[at].choices.push(choice);
    }
    made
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
    made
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
    async fn copy_of(&self, machine: &str, document: &str) -> Option<Read> {
        let mut last = self.state().view.document_read(machine, document);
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
                && last.as_ref().is_none_or(|last| last.at() < copy.at())
            {
                last = Some(copy);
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
                let (read, copy) = match inner.read_document(&machine, &document).await {
                    Ok(read) => {
                        let mut state = inner.state();
                        state.view.document_was_read(&machine, &document, &read);
                        (read, false)
                    }
                    // Refused by its machine, which answers: there is nothing else to show.
                    Err(why)
                        if !matches!(why, MobileError::Unanswered { .. })
                            && inner.link_of(&machine).is_ok() =>
                    {
                        return Err(why);
                    }
                    Err(why) => match inner.copy_of(&machine, &document).await {
                        Some(read) => (read, true),
                        None => return Err(why),
                    },
                };
                // A long text is compared whole: off the threads of the links.
                away(move || read.page(copy)).await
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
                })
            })
            .await
    }

    /// Takes the other words of a passage both wrote, or keeps the user's (`document.choose`).
    pub async fn choose_passage(
        &self,
        machine: String,
        document: String,
        choice: u64,
        take: bool,
    ) -> Result<(), MobileError> {
        let asked = json!({"document": document, "choice": choice, "take": take});
        let inner = self.inner.clone();
        self.inner
            .on(async move {
                let chosen = inner.call(&machine, "document.choose", asked).await;
                chosen.map(drop)
            })
            .await
    }

    /// Puts the version `number` of a document back (`document.restore`): the number of the new one.
    pub async fn restore_document(
        &self,
        machine: String,
        document: String,
        number: u64,
    ) -> Result<u64, MobileError> {
        let asked = json!({"document": document, "version": number});
        let inner = self.inner.clone();
        self.inner
            .on(async move {
                let made = inner.call(&machine, "document.restore", asked).await?;
                let number = made["document"]["version"]["number"].as_u64();
                Ok(number.unwrap_or_default())
            })
            .await
    }
}

/// Runs `work` where it holds no link up.
async fn away<T: Send + 'static>(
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
        let page = read.page(false);
        let mine: Vec<bool> = page.passages.iter().map(|one| one.mine).collect();
        assert_eq!(mine, [false, true]);
        let said = |at: usize| -> Vec<(&str, &str, &str)> {
            let choices = page.passages[at].choices.iter();
            choices
                .map(|one| (one.said.as_str(), one.other.as_str(), one.take.as_str()))
                .collect()
        };
        assert_eq!(
            said(1),
            [
                ("Ada wrote meanwhile", "Drop it.", "Take Ada's"),
                ("You took this out, Ada changed it", "Three.", "Take Ada's")
            ]
        );
        assert_eq!(
            said(0),
            [("You took this out elsewhere", "", "Take those words")]
        );
        let first = &page.passages[1].choices[0];
        assert_eq!(first.kept, "Yours stays; Ada's is kept in version 3");
        assert_eq!(first.taken, "Ada's is in; yours is kept in version 3");
    }

    #[test]
    fn a_choice_of_a_text_with_nothing_left_is_still_shown() {
        let left = json!({"id": 1, "at": 0, "mine": null, "other": "One.", "by": "agent"});
        let choice = choice_of(&left, None, 2, true).unwrap();
        assert_eq!(choice.kept, "Yours stays");
        assert_eq!(choice.said, "You took this out, the agent changed it");
        let found = passages("", &HashSet::new(), vec![(0, choice)]);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].choices.len(), 1);
    }
}
