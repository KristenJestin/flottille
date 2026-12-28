//! What the phone's search finds, as the window's Ctrl K does (`docs/documents.md`): the documents
//! first, then the sessions and the bots, on every machine, the better match first.

use flottille_protocol::document::capital;

use crate::fuzzy::{self, Match};
use crate::view::View;

/// The most results of each group: the window's.
const DOCUMENTS: usize = 6;
const SESSIONS: usize = 8;
const BOTS: usize = 6;

/// What a name typed whole adds to a result: more than any number of words found.
const EXACT: u32 = 100_000;

/// A piece of a title, and whether it is what was typed.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct FoundPiece {
    pub words: String,
    pub typed: bool,
}

/// A result of the search.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct FoundView {
    /// The heading it is under: `Documents`, `Sessions` or `Bots`.
    pub group: String,
    pub machine: String,
    /// The session or the bot whose page it opens; a document's, who handed it.
    pub agent: String,
    /// The document it opens; empty for a session or a bot.
    pub document: String,
    /// Whether that page is there to open: not of a document whose session is closed, or not known.
    pub page: bool,
    pub title: Vec<FoundPiece>,
    /// What is said under its title.
    pub line: String,
    /// When it changed, or was active; 0 for a bot.
    pub at: u64,
}

/// What `query` makes of a result: a name typed whole goes before any other.
fn matched(query: &str, title: &str, context: &str) -> Option<Match> {
    let mut found = fuzzy::find(query, title, context)?;
    let whole = found
        .pieces(title)
        .iter()
        .all(|(piece, typed)| *typed || piece.trim().is_empty());
    if whole && !found.marks.is_empty() {
        found.score += EXACT;
    }
    Some(found)
}

pub(crate) fn pieces(found: &Match, title: &str) -> Vec<FoundPiece> {
    let pieces = found.pieces(title).into_iter();
    pieces
        .map(|(words, typed)| FoundPiece { words, typed })
        .collect()
}

/// The better match first, then the one that was active last.
fn best(mut found: Vec<(u32, FoundView)>, most: usize) -> impl Iterator<Item = FoundView> {
    found.sort_by(|(a, one), (b, other)| b.cmp(a).then(other.at.cmp(&one.at)));
    found.truncate(most);
    found.into_iter().map(|(_, found)| found)
}

/// What `query` finds; nothing while nothing is typed.
pub(crate) fn find(view: &View, query: &str) -> Vec<FoundView> {
    let query = query.trim();
    if query.is_empty() {
        return Vec::new();
    }
    let documents = view.known_documents().into_iter().filter_map(|one| {
        let title = one.text("title");
        let kind = capital(one.text("kind"));
        let words = [
            kind.as_str(),
            one.text("author"),
            one.text("project"),
            one.machine,
            one.text("line"),
        ];
        let found = matched(query, title, &words.join(" "))?;
        let agent = one.text("agent");
        Some((
            found.score,
            FoundView {
                group: "Documents".into(),
                machine: one.machine.to_owned(),
                agent: agent.to_owned(),
                document: one.text("id").to_owned(),
                page: !one.closed && view.has_page(one.machine, agent),
                title: pieces(&found, title),
                line: format!("{} · on {}", one.said(), one.machine),
                at: one.at(),
            },
        ))
    });
    let documents = documents.collect();
    let sessions = view.named_sessions().into_iter().filter_map(|session| {
        let words = [&session.project, &session.machine, &session.also];
        let words = words.map(String::as_str).join(" ");
        let found = matched(query, &session.name, &words)?;
        Some((
            found.score,
            FoundView {
                group: "Sessions".into(),
                title: pieces(&found, &session.name),
                line: format!("{} · on {}", session.project, session.machine),
                machine: session.machine,
                agent: session.agent,
                document: String::new(),
                page: true,
                at: session.last,
            },
        ))
    });
    let sessions = sessions.collect();
    let bots = view
        .named_bots()
        .into_iter()
        .filter_map(|(machine, id, name)| {
            let found = matched(query, &name, &machine)?;
            Some((
                found.score,
                FoundView {
                    group: "Bots".into(),
                    title: pieces(&found, &name),
                    line: format!("bot on {machine}"),
                    machine,
                    agent: id,
                    document: String::new(),
                    page: true,
                    at: 0,
                },
            ))
        });
    let bots = bots.collect();
    best(documents, DOCUMENTS)
        .chain(best(sessions, SESSIONS))
        .chain(best(bots, BOTS))
        .collect()
}
