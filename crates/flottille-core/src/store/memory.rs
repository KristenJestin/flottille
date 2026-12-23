//! The memory's entries in the store (`docs/memory.md`): what Flottille records, read back by the
//! filters of `memory.list`.

use rusqlite::types::Value as Sql;
use rusqlite::{Connection, OptionalExtension, params, params_from_iter};
use serde_json::{Value, json};

use super::{Store, append_event, event_row, now_ms};
use crate::memory::{
    CANDIDATES, Entry, Filter, Link, Note, NoteEnd, PAGE, PAGE_MAX, Recorded, Source, Written,
    close_enough, shared_words, title_words, words_query,
};
use crate::protocol::Event;
use crate::{Error, Result};

mod hub;
pub use hub::{Global, HubCopy, TYPE_PREFIX, WAITS_FOR_ITS_TYPE, global_plain, written_plain};

const ENTRY: &str = "e.n, e.id, e.project, e.type, e.at, e.written_at, e.updated_at, e.by, e.title, \
    e.body, e.fields, e.files, e.commits, e.state, e.corrected, e.outside, e.filled, e.pinned, \
    e.noted_by, e.bot";

/// Whether two texts are the same JSON, whatever their spacing and the order of their keys.
fn same_json(one: &str, other: &str) -> bool {
    serde_json::from_str::<Value>(one).ok() == serde_json::from_str::<Value>(other).ok()
}

pub(super) fn json_of(text: String) -> Value {
    serde_json::from_str(&text).unwrap_or(Value::Null)
}

pub(super) fn entry_row(row: &rusqlite::Row) -> rusqlite::Result<Entry> {
    Ok(Entry {
        n: row.get(0)?,
        id: row.get(1)?,
        project: row.get(2)?,
        kind: row.get(3)?,
        at: row.get(4)?,
        written_at: row.get(5)?,
        updated_at: row.get(6)?,
        by: json_of(row.get(7)?),
        title: row.get(8)?,
        body: row.get(9)?,
        fields: json_of(row.get(10)?),
        files: json_of(row.get(11)?),
        commits: json_of(row.get(12)?),
        state: row.get(13)?,
        corrected: row.get(14)?,
        outside: serde_json::from_str(&row.get::<_, String>(15)?).unwrap_or_default(),
        filled: row.get(16)?,
        pinned: row.get(17)?,
        noted_by: json_of(row.get(18)?),
        bot: row.get(19)?,
        sources: Vec::new(),
        links: Vec::new(),
    })
}

/// The entry `n`'s sources and links, read beside it.
pub(super) fn completed(connection: &Connection, mut entry: Entry) -> Result<Entry> {
    let mut sources = connection
        .prepare_cached("SELECT kind, value FROM memory_sources WHERE entry = ?1 ORDER BY rowid")?;
    entry.sources = sources
        .query_map([entry.n], |row| {
            Ok(Source {
                kind: row.get(0)?,
                value: row.get(1)?,
            })
        })?
        .collect::<rusqlite::Result<_>>()?;
    let mut links = connection.prepare_cached(
        "SELECT l.kind, o.id, 'to' FROM memory_links l JOIN memory_entries o ON o.n = l.to_entry \
         WHERE l.from_entry = ?1 \
         UNION ALL \
         SELECT l.kind, o.id, 'from' FROM memory_links l JOIN memory_entries o ON o.n = l.from_entry \
         WHERE l.to_entry = ?1",
    )?;
    entry.links = links
        .query_map([entry.n], |row| {
            Ok(Link {
                kind: row.get(0)?,
                entry: row.get(1)?,
                way: row.get(2)?,
            })
        })?
        .collect::<rusqlite::Result<_>>()?;
    Ok(entry)
}

/// What a page's cursor says: the last entry of the page by date, or how many were given of a
/// search ranked by its words.
enum Cursor {
    After { at: u64, n: i64 },
    Offset(usize),
}

fn cursor_of(text: &str) -> Result<Cursor> {
    let invalid = || Error::Refused(format!("not a cursor of memory.list: {text}"));
    if let Some(offset) = text.strip_prefix("o:") {
        return offset.parse().map(Cursor::Offset).map_err(|_| invalid());
    }
    let (at, n) = text.split_once(':').ok_or_else(invalid)?;
    Ok(Cursor::After {
        at: at.parse().map_err(|_| invalid())?,
        n: n.parse().map_err(|_| invalid())?,
    })
}

/// Which owners' entries `filter` reads, as a condition: its projects', the global ones, its
/// bot's own, as its scope says (`both`: every one of them). A global entry is of no project and
/// no bot; a bot's own is never read unless the filter names that bot.
fn scope_condition(filter: &Filter, values: &mut Vec<Sql>) -> String {
    let scope = filter.scope.as_deref().unwrap_or("both");
    let projects: Vec<&String> = filter.project.iter().chain(&filter.projects).collect();
    let mut owners: Vec<String> = Vec::new();
    if matches!(scope, "project" | "both") && !projects.is_empty() {
        let mut named = Vec::new();
        for project in projects {
            values.push(Sql::Text(project.clone()));
            named.push(format!("?{}", values.len()));
        }
        owners.push(format!("e.project IN ({})", named.join(", ")));
    }
    if let Some(bot) = filter
        .bot
        .as_ref()
        .filter(|_| matches!(scope, "bot" | "both"))
    {
        values.push(Sql::Text(bot.clone()));
        owners.push(format!("e.bot = ?{}", values.len()));
    }
    // The global ones when asked, and when nothing else is: no project and no bot named.
    if scope == "global" || scope == "both" || owners.is_empty() && scope == "project" {
        owners.push("(e.project IS NULL AND e.bot IS NULL)".into());
    }
    match owners.is_empty() {
        true => "0".into(),
        false => format!("({})", owners.join(" OR ")),
    }
}

/// The pull request or ticket `asked` (`212`, `#212`, `api#212`, `ABC-41`) as a condition on a
/// source of `kind`.
fn item_condition(kind: &str, asked: &str, values: &mut Vec<Sql>) -> String {
    values.push(Sql::Text(kind.to_owned()));
    values.push(Sql::Text(asked.to_owned()));
    let mut condition = format!(
        "EXISTS (SELECT 1 FROM memory_sources s WHERE s.entry = e.n AND s.kind = ?{} \
         AND (s.value = ?{}",
        values.len() - 1,
        values.len()
    );
    let number = asked.rsplit('#').next().unwrap_or(asked);
    if !number.is_empty() && number.chars().all(|c| c.is_ascii_digit()) {
        values.push(Sql::Text(format!("%#{number}")));
        condition.push_str(&format!(" OR s.value LIKE ?{}", values.len()));
    }
    condition.push_str("))");
    condition
}

impl Store {
    /// Records what Flottille saw, in one transaction with its event: the entry of `recorded.key`
    /// made (`memory.written`) or updated (`memory.changed`). `None` when the entry says that
    /// already.
    pub fn record_memory(&mut self, recorded: &Recorded) -> Result<Option<(Entry, Event)>> {
        let transaction = self.connection.transaction()?;
        let now = now_ms();
        let outside = serde_json::to_string(&recorded.outside)?;
        let object = |value: &Value| match value {
            Value::Null => "{}".to_owned(),
            value => value.to_string(),
        };
        let (files, commits) = (object(&recorded.files), object(&recorded.commits));
        let known: Option<(i64, String, String, u64, String, String, String)> = transaction
            .query_row(
                "SELECT n, title, body, at, outside, files, commits FROM memory_entries \
                 WHERE project = ?1 AND recorded = ?2",
                params![recorded.project, recorded.key],
                |row| {
                    Ok((
                        row.get(0)?,
                        row.get(1)?,
                        row.get(2)?,
                        row.get(3)?,
                        row.get(4)?,
                        row.get(5)?,
                        row.get(6)?,
                    ))
                },
            )
            .optional()?;
        let (n, name) = match known {
            Some((n, title, body, at, was_outside, was_files, was_commits))
                if title == recorded.title
                    && body == recorded.body
                    && at == recorded.at
                    && was_outside == outside
                    && same_json(&was_files, &files)
                    && same_json(&was_commits, &commits) =>
            {
                // Its sources may still grow: a session that a pull request's branch names later.
                add_sources(&transaction, n, &recorded.sources)?;
                transaction.commit()?;
                return Ok(None);
            }
            Some((n, ..)) => {
                transaction.execute(
                    "UPDATE memory_entries SET title = ?2, body = ?3, at = ?4, outside = ?5, \
                     updated_at = ?6, files = ?7, commits = ?8 WHERE n = ?1",
                    params![
                        n,
                        recorded.title,
                        recorded.body,
                        recorded.at,
                        outside,
                        now,
                        files,
                        commits
                    ],
                )?;
                (n, "memory.changed")
            }
            None => {
                let n: i64 = transaction.query_row(
                    "INSERT INTO memory_entries (id, project, type, at, written_at, updated_at, by, \
                     title, body, outside, filled, recorded, files, commits) \
                     VALUES ('M-new', ?1, ?2, ?3, ?4, ?4, '\"flottille\"', ?5, ?6, ?7, ?8, ?9, \
                     ?10, ?11) RETURNING n",
                    params![
                        recorded.project,
                        recorded.kind,
                        recorded.at,
                        now,
                        recorded.title,
                        recorded.body,
                        outside,
                        recorded.filled,
                        recorded.key,
                        files,
                        commits
                    ],
                    |row| row.get(0),
                )?;
                transaction
                    .execute("UPDATE memory_entries SET id = 'M-' || n WHERE n = ?1", [n])?;
                (n, "memory.written")
            }
        };
        add_sources(&transaction, n, &recorded.sources)?;
        let entry = transaction.query_row(
            &format!("SELECT {ENTRY} FROM memory_entries e WHERE e.n = ?1"),
            [n],
            entry_row,
        )?;
        let entry = completed(&transaction, entry)?;
        let data = match name {
            "memory.written" => json!({"id": entry.id, "project": entry.project,
                "scope": entry.scope(), "type": entry.kind, "by": entry.by}),
            _ => json!({"id": entry.id, "project": entry.project, "scope": entry.scope(),
                "change": "updated"}),
        };
        let event = append_event(&transaction, name, data)?;
        transaction.commit()?;
        Ok(Some((entry, event)))
    }

    /// Gives the entry `id`, whose commits' files were never read, the files read since, and
    /// `said` as a line of its body: its body as it is then, `None` when it had files already.
    /// What its commits changed is no change of what it says: no event.
    pub fn memory_files_found(
        &self,
        id: &str,
        files: &Value,
        said: Option<&str>,
    ) -> Result<Option<String>> {
        Ok(self
            .connection
            .query_row(
                "UPDATE memory_entries SET files = ?2, body = CASE \
                 WHEN ?3 IS NULL THEN body WHEN body = '' THEN ?3 \
                 ELSE body || char(10) || ?3 END \
                 WHERE id = ?1 AND files = '{}' RETURNING body",
                params![id, files.to_string(), said],
                |row| row.get(0),
            )
            .optional()?)
    }

    /// The entry recorded of `key` in `project`, if any.
    pub fn recorded_memory(&self, project: &str, key: &str) -> Result<Option<Entry>> {
        let entry = self
            .connection
            .query_row(
                &format!(
                    "SELECT {ENTRY} FROM memory_entries e WHERE e.project = ?1 AND e.recorded = ?2"
                ),
                params![project, key],
                entry_row,
            )
            .optional()?;
        entry
            .map(|entry| completed(&self.connection, entry))
            .transpose()
    }

    /// The entry `id`, its sources and links.
    pub fn memory_entry(&self, id: &str) -> Result<Option<Entry>> {
        let entry = self
            .connection
            .query_row(
                &format!("SELECT {ENTRY} FROM memory_entries e WHERE e.id = ?1"),
                [id],
                entry_row,
            )
            .optional()?;
        entry
            .map(|entry| completed(&self.connection, entry))
            .transpose()
    }

    /// A page of the entries `filter` keeps, newest first (best ranked first with words), and the
    /// cursor of the next page when there is one.
    pub fn memory_entries(&self, filter: &Filter) -> Result<(Vec<Entry>, Option<String>)> {
        let (entries, next, _) = self.memory_entries_or_count(filter, false)?;
        Ok((entries, next))
    }

    /// How many entries `filter` keeps, every page of them.
    pub fn memory_entries_count(&self, filter: &Filter) -> Result<u64> {
        let (_, _, total) = self.memory_entries_or_count(filter, true)?;
        Ok(total)
    }

    fn memory_entries_or_count(
        &self,
        filter: &Filter,
        count: bool,
    ) -> Result<(Vec<Entry>, Option<String>, u64)> {
        let limit = match filter.limit {
            0 => PAGE,
            limit => limit.min(PAGE_MAX),
        };
        let mut values: Vec<Sql> = Vec::new();
        let mut conditions: Vec<String> = Vec::new();
        conditions.push(scope_condition(filter, &mut values));
        if let Some(kind) = &filter.kind {
            values.push(Sql::Text(kind.clone()));
            conditions.push(format!("e.type = ?{}", values.len()));
        }
        if let Some(since) = filter.since {
            values.push(Sql::Integer(since as i64));
            conditions.push(format!("e.at >= ?{}", values.len()));
        }
        if let Some(until) = filter.until {
            values.push(Sql::Integer(until as i64));
            conditions.push(format!("e.at < ?{}", values.len()));
        }
        if let Some(ticket) = &filter.ticket {
            conditions.push(item_condition("ticket", ticket, &mut values));
        }
        if let Some(pull) = &filter.pull {
            conditions.push(item_condition("pull", pull, &mut values));
        }
        if let Some(branch) = &filter.branch {
            values.push(Sql::Text(branch.clone()));
            conditions.push(format!(
                "e.type = 'pull' AND instr(char(10) || e.body || char(10), \
                 char(10) || 'Branch: ' || ?{} || char(10)) > 0",
                values.len()
            ));
        }
        if let Some(session) = &filter.session {
            values.push(Sql::Text(session.clone()));
            conditions.push(format!(
                "EXISTS (SELECT 1 FROM memory_sources s WHERE s.entry = e.n \
                 AND s.kind = 'session' AND s.value = ?{})",
                values.len()
            ));
        }
        if let Some(file) = &filter.file {
            let file = file.trim_end_matches('/').to_owned();
            values.push(Sql::Text(file));
            let at = values.len();
            conditions.push(format!(
                "EXISTS (SELECT 1 FROM json_tree(e.files) t WHERE t.type = 'text' \
                 AND (t.value = ?{at} OR t.value LIKE ?{at} || '/%'))"
            ));
        }
        if let Some(by) = &filter.by {
            // Kept as JSON, a word in its quotes (`"user"`).
            values.push(Sql::Text(Value::String(by.clone()).to_string()));
            conditions.push(format!("e.by = ?{}", values.len()));
        }
        if !filter.all_states {
            conditions.push("e.state = 'current'".into());
        }
        if count {
            let words = filter.words.as_deref().and_then(words_query);
            let from = match &words {
                Some(words) => {
                    values.push(Sql::Text(words.clone()));
                    conditions.push(format!("memory_words MATCH ?{}", values.len()));
                    "memory_entries e JOIN memory_words ON memory_words.rowid = e.n"
                }
                None => "memory_entries e",
            };
            let sql = format!(
                "SELECT count(*) FROM {from} WHERE {}",
                conditions.join(" AND ")
            );
            let total: i64 = self
                .connection
                .query_row(&sql, params_from_iter(values), |row| row.get(0))?;
            return Ok((Vec::new(), None, total as u64));
        }
        let cursor = filter.cursor.as_deref().map(cursor_of).transpose()?;
        let words = filter.words.as_deref().and_then(words_query);
        let (from, order, offset) = match &words {
            Some(words) => {
                values.push(Sql::Text(words.clone()));
                conditions.push(format!("memory_words MATCH ?{}", values.len()));
                let offset = match cursor {
                    Some(Cursor::Offset(offset)) => offset,
                    None => 0,
                    Some(Cursor::After { .. }) => {
                        return Err(Error::Refused("not a cursor of a search by words".into()));
                    }
                };
                (
                    "memory_entries e JOIN memory_words ON memory_words.rowid = e.n",
                    "bm25(memory_words), e.at DESC, e.n DESC",
                    offset,
                )
            }
            None => {
                match cursor {
                    Some(Cursor::After { at, n }) => {
                        values.push(Sql::Integer(at as i64));
                        values.push(Sql::Integer(n));
                        conditions.push(format!(
                            "(e.at, e.n) < (?{}, ?{})",
                            values.len() - 1,
                            values.len()
                        ));
                    }
                    Some(Cursor::Offset(_)) => {
                        return Err(Error::Refused("not a cursor of a list by date".into()));
                    }
                    None => {}
                }
                ("memory_entries e", "e.at DESC, e.n DESC", 0)
            }
        };
        let sql = format!(
            "SELECT {ENTRY} FROM {from} WHERE {} ORDER BY {order} LIMIT {} OFFSET {offset}",
            conditions.join(" AND "),
            limit + 1
        );
        let mut statement = self.connection.prepare(&sql)?;
        let mut entries: Vec<Entry> = statement
            .query_map(params_from_iter(values), entry_row)?
            .collect::<rusqlite::Result<_>>()?;
        let more = entries.len() > limit;
        entries.truncate(limit);
        let next = match (more, entries.last(), &words) {
            (false, ..) | (true, None, _) => None,
            (true, Some(_), Some(_)) => Some(format!("o:{}", offset + limit)),
            (true, Some(last), None) => Some(format!("{}:{}", last.at, last.n)),
        };
        let entries = entries
            .into_iter()
            .map(|entry| completed(&self.connection, entry))
            .collect::<Result<_>>()?;
        Ok((entries, next, 0))
    }

    /// The last event the memory recorded, and the last one it filled in at its first start;
    /// `None` before its first start.
    pub fn memory_cursor(&self) -> Result<Option<(u64, u64)>> {
        Ok(self
            .connection
            .query_row(
                "SELECT seq, filled_upto FROM memory_cursor WHERE id = 1",
                [],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()?)
    }

    /// Moves the cursor to `seq`, never back; `filled_upto` is kept from the first time.
    pub fn set_memory_cursor(&self, seq: u64, filled_upto: u64) -> Result<()> {
        self.connection.execute(
            "INSERT INTO memory_cursor (id, seq, filled_upto) VALUES (1, ?1, ?2) \
             ON CONFLICT (id) DO UPDATE SET seq = max(seq, excluded.seq)",
            params![seq, filled_upto],
        )?;
        Ok(())
    }

    /// The first event of `names` from the instant `since` on: where the memory's first start
    /// fills in from.
    pub fn first_event_since(&self, names: &[&str], since: u64) -> Result<Option<u64>> {
        let marks = vec!["?"; names.len()].join(", ");
        let values = names
            .iter()
            .map(|name| Sql::Text((*name).to_owned()))
            .chain(std::iter::once(Sql::Integer(since as i64)));
        Ok(self.connection.query_row(
            &format!(
                "SELECT min(seq) FROM events INDEXED BY events_by_name_at \
                 WHERE name IN ({marks}) AND at >= ?"
            ),
            params_from_iter(values),
            |row| row.get(0),
        )?)
    }

    /// The first `limit` events of `names` numbered after `after`, oldest first.
    pub fn events_named_page(
        &self,
        names: &[&str],
        after: u64,
        limit: usize,
    ) -> Result<Vec<Event>> {
        let marks = vec!["?"; names.len()].join(", ");
        let mut statement = self.connection.prepare(&format!(
            "SELECT seq, at, name, data FROM events INDEXED BY events_by_name \
             WHERE seq > ? AND name IN ({marks}) ORDER BY seq LIMIT ?"
        ))?;
        let values = std::iter::once(Sql::Integer(after as i64))
            .chain(names.iter().map(|name| Sql::Text((*name).to_owned())))
            .chain(std::iter::once(Sql::Integer(limit as i64)));
        let rows = statement.query_map(params_from_iter(values), event_row)?;
        rows.map(|row| row?).collect()
    }

    /// The event numbered `seq`, if the store has it.
    pub fn event_numbered(&self, seq: u64) -> Result<Option<Event>> {
        let mut statement = self
            .connection
            .prepare_cached("SELECT seq, at, name, data FROM events WHERE seq = ?1")?;
        statement
            .query_row([seq], event_row)
            .optional()?
            .transpose()
    }

    /// The root sessions that worked in the workspace `workspace` of `project`.
    pub fn roots_in_workspace(&self, project: &str, workspace: &str) -> Result<Vec<String>> {
        let mut statement = self.connection.prepare_cached(
            "SELECT id FROM agents WHERE project = ?1 AND workspace = ?2 AND parent IS NULL \
             AND depth = 0 ORDER BY created_at",
        )?;
        let rows = statement.query_map(params![project, workspace], |row| row.get(0))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// The names of the types, with the sentence that says when to use each, the built-in ones
    /// first.
    pub fn memory_types(&self) -> Result<Vec<Value>> {
        let mut statement = self.connection.prepare(
            "SELECT name, use_when, writers, scopes, fields, made_by, retired FROM memory_types \
             ORDER BY made_by != 'built-in', rowid",
        )?;
        let rows = statement.query_map([], |row| {
            Ok(json!({
                "name": row.get::<_, String>(0)?,
                "when": row.get::<_, String>(1)?,
                "writers": row.get::<_, String>(2)?,
                "scopes": row.get::<_, String>(3)?,
                "fields": json_of(row.get(4)?),
                "by": row.get::<_, String>(5)?,
                "retired": row.get::<_, bool>(6)?,
            }))
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }
}

const NOTE: &str = "id, project, agent, noted_by, at, text, why, sources, outside, batch, \
    failures, error";

/// How long, and how many of, the ends of notes are kept: enough for an agent, or the user, to
/// ask what became of one.
const NOTE_ENDS_DAYS: u64 = 90;
const NOTE_ENDS: u64 = 2_000;

const NOTE_END: &str = "note, project, agent, session, at, state, entry, why";

fn note_end_row(row: &rusqlite::Row) -> rusqlite::Result<NoteEnd> {
    Ok(NoteEnd {
        id: row.get(0)?,
        project: row.get(1)?,
        agent: row.get(2)?,
        session: row.get(3)?,
        at: row.get(4)?,
        state: row.get(5)?,
        entry: row.get(6)?,
        why: row.get(7)?,
    })
}

fn note_row(row: &rusqlite::Row) -> rusqlite::Result<Note> {
    let sources: Vec<Value> = serde_json::from_str(&row.get::<_, String>(7)?).unwrap_or_default();
    Ok(Note {
        id: row.get(0)?,
        project: row.get(1)?,
        agent: row.get(2)?,
        noted_by: json_of(row.get(3)?),
        at: row.get(4)?,
        text: row.get(5)?,
        why: row.get(6)?,
        sources: sources
            .iter()
            .filter_map(|source| {
                Some(Source::new(
                    source["kind"].as_str()?,
                    source["value"].as_str()?,
                ))
            })
            .collect(),
        outside: row.get(8)?,
        batch: row.get(9)?,
        failures: row.get(10)?,
        error: row.get(11)?,
    })
}

fn sources_json(sources: &[Source]) -> Value {
    Value::Array(
        sources
            .iter()
            .map(|source| json!({"kind": source.kind, "value": source.value}))
            .collect(),
    )
}

pub(super) fn entry_of(connection: &Connection, n: i64) -> Result<Entry> {
    let entry = connection.query_row(
        &format!("SELECT {ENTRY} FROM memory_entries e WHERE e.n = ?1"),
        [n],
        entry_row,
    )?;
    completed(connection, entry)
}

pub(super) fn number_of(connection: &Connection, id: &str) -> Result<Option<i64>> {
    Ok(connection
        .query_row("SELECT n FROM memory_entries WHERE id = ?1", [id], |row| {
            row.get(0)
        })
        .optional()?)
}

pub(super) fn link(connection: &Connection, from: i64, to: i64, kind: &str) -> Result<()> {
    connection.execute(
        "INSERT OR IGNORE INTO memory_links (from_entry, to_entry, kind) VALUES (?1, ?2, ?3)",
        params![from, to, kind],
    )?;
    Ok(())
}

/// What the writer's failures in a project say: how many, the last error, and the settings it
/// waits to see changed.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WriterState {
    pub failures: u64,
    pub error: Option<String>,
    pub blocked: Option<String>,
}

/// A batch of notes to file: the notes of one turn of one agent, and the failed tries at it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NoteBatch {
    pub batch: u64,
    pub agent: String,
    pub failures: u64,
    pub blocked: Option<String>,
}

impl Store {
    /// Keeps a note, in one transaction with its event (`memory.noted`), unless one of `keys`
    /// (its agent, its session; none for a note that is not counted) took `cap` already: `None`
    /// then, and nothing kept.
    pub fn add_memory_note(
        &mut self,
        note: &Note,
        cap: u64,
        keys: &[String],
    ) -> Result<Option<(Note, Event)>> {
        let transaction = self.connection.transaction()?;
        for key in keys {
            let taken: u64 = transaction
                .query_row(
                    "SELECT count FROM memory_noted WHERE key = ?1",
                    [key],
                    |row| row.get(0),
                )
                .optional()?
                .unwrap_or(0);
            if taken >= cap {
                return Ok(None);
            }
        }
        for key in keys {
            transaction.execute(
                "INSERT INTO memory_noted (key, count) VALUES (?1, 1) \
                 ON CONFLICT (key) DO UPDATE SET count = count + 1",
                [key],
            )?;
        }
        let id: i64 = transaction.query_row(
            "INSERT INTO memory_notes (project, agent, noted_by, at, text, why, sources, outside) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8) RETURNING id",
            params![
                note.project,
                note.agent,
                note.noted_by.to_string(),
                note.at,
                note.text,
                note.why,
                sources_json(&note.sources).to_string(),
                note.outside
            ],
            |row| row.get(0),
        )?;
        let kept = Note {
            id,
            batch: None,
            ..note.clone()
        };
        let event = append_event(
            &transaction,
            "memory.noted",
            json!({"note": kept.name(), "agent": kept.agent, "project": kept.project,
                "text": kept.text}),
        )?;
        transaction.commit()?;
        Ok(Some((kept, event)))
    }

    /// The notes of `agent` whose turn ran, now of the batch `batch`: how many.
    pub fn batch_memory_notes(&self, agent: &str, batch: u64) -> Result<usize> {
        Ok(self.connection.execute(
            "UPDATE memory_notes SET batch = ?2 WHERE agent = ?1 AND batch IS NULL",
            params![agent, batch],
        )?)
    }

    /// Every note whose turn was never said to end (a daemon stopped in it), now of the batch
    /// `batch`.
    pub fn batch_open_memory_notes(&self, batch: u64) -> Result<usize> {
        Ok(self.connection.execute(
            "UPDATE memory_notes SET batch = ?1 WHERE batch IS NULL",
            [batch],
        )?)
    }

    /// The notes whose turn ended without the writer seeing it (its events lagged), now of the
    /// batch of that end: the projects that have some.
    pub fn batch_ended_memory_notes(&self) -> Result<Vec<String>> {
        let mut statement = self.connection.prepare_cached(
            "UPDATE memory_notes SET batch = ended.seq FROM ( \
                 SELECT n.id, min(a.seq) AS seq FROM memory_notes n \
                 JOIN agent_events a ON a.agent = n.agent \
                     AND a.name IN ('agent.turn_ended', 'agent.ended', 'agent.failed') \
                 JOIN events e ON e.seq = a.seq AND e.at >= n.at \
                 WHERE n.batch IS NULL GROUP BY n.id) AS ended \
             WHERE memory_notes.id = ended.id RETURNING project",
        )?;
        let rows = statement.query_map([], |row| row.get(0))?;
        let mut projects = rows.collect::<rusqlite::Result<Vec<String>>>()?;
        projects.sort();
        projects.dedup();
        Ok(projects)
    }

    /// The project's batches, oldest first: each one agent's, so that a bot's notes and a
    /// session's are never filed in one run, even those a daemon's stop left open, which share
    /// one batch (`batch_open_memory_notes`).
    pub fn memory_batches(&self, project: &str) -> Result<Vec<NoteBatch>> {
        let mut statement = self.connection.prepare_cached(
            "SELECT batch, agent, max(failures), max(blocked) FROM memory_notes \
             WHERE project = ?1 AND batch IS NOT NULL GROUP BY batch, agent \
             ORDER BY batch, min(id)",
        )?;
        let rows = statement.query_map([project], |row| {
            Ok(NoteBatch {
                batch: row.get(0)?,
                agent: row.get(1)?,
                failures: row.get(2)?,
                blocked: row.get(3)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// The notes of `batch` in `project`, oldest first.
    pub fn memory_batch(&self, project: &str, batch: &NoteBatch) -> Result<Vec<Note>> {
        let mut statement = self.connection.prepare_cached(&format!(
            "SELECT {NOTE} FROM memory_notes WHERE project = ?1 AND batch = ?2 AND agent = ?3 \
             ORDER BY id"
        ))?;
        let rows = statement.query_map(params![project, batch.batch, batch.agent], note_row)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// A try to file `batch` failed: `failures` so far, `error` the last, and `blocked` the
    /// settings it waits to see changed, when it does. Its notes filed meanwhile are gone.
    pub fn fail_memory_batch(&self, project: &str, batch: &NoteBatch, error: &str) -> Result<()> {
        self.connection.execute(
            "UPDATE memory_notes SET failures = ?4, error = ?5, blocked = ?6, tried_at = ?7 \
             WHERE project = ?1 AND batch = ?2 AND agent = ?3",
            params![
                project,
                batch.batch,
                batch.agent,
                batch.failures,
                error,
                batch.blocked,
                now_ms()
            ],
        )?;
        Ok(())
    }

    /// The failed batches of `project` could not be tried again now: their time counts from now.
    pub fn postpone_memory_batches(&self, project: &str) -> Result<()> {
        self.connection.execute(
            "UPDATE memory_notes SET tried_at = ?2 WHERE project = ?1 AND failures > 0",
            params![project, now_ms()],
        )?;
        Ok(())
    }

    /// The projects with a batch whose last try failed and is to be tried again: `once` after its
    /// first failure, `then` after each other, in milliseconds.
    pub fn memory_projects_to_retry(&self, once: u64, then: u64) -> Result<Vec<String>> {
        let mut statement = self.connection.prepare_cached(
            "SELECT DISTINCT project FROM memory_notes WHERE failures > 0 AND blocked IS NULL \
             AND tried_at + CASE failures WHEN 1 THEN ?1 ELSE ?2 END <= ?3 ORDER BY project",
        )?;
        let rows = statement.query_map(params![once, then, now_ms()], |row| row.get(0))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// The note `id`, while it waits.
    pub fn memory_note(&self, id: i64) -> Result<Option<Note>> {
        Ok(self
            .connection
            .query_row(
                &format!("SELECT {NOTE} FROM memory_notes WHERE id = ?1"),
                [id],
                note_row,
            )
            .optional()?)
    }

    /// What became of the note `id`, once it waits no more.
    pub fn memory_note_end(&self, id: i64) -> Result<Option<NoteEnd>> {
        Ok(self
            .connection
            .query_row(
                &format!("SELECT {NOTE_END} FROM memory_note_ends WHERE note = ?1"),
                [id],
                note_end_row,
            )
            .optional()?)
    }

    /// The last notes that ended, of a project or of all, the newest first, `limit` at most.
    pub fn memory_note_ends(&self, project: Option<&str>, limit: usize) -> Result<Vec<NoteEnd>> {
        let mut statement = self.connection.prepare_cached(&format!(
            "SELECT {NOTE_END} FROM memory_note_ends WHERE ?1 IS NULL OR project = ?1 \
             ORDER BY at DESC, note DESC LIMIT ?2"
        ))?;
        let rows = statement.query_map(params![project, limit as u64], note_end_row)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// The notes of `agent` dropped since it was last told, oldest first: told now.
    pub fn tell_dropped_notes(&self, agent: &str) -> Result<Vec<i64>> {
        let mut statement = self.connection.prepare_cached(
            "UPDATE memory_note_ends SET told = 1 \
             WHERE agent = ?1 AND told = 0 AND state = 'dropped' RETURNING note",
        )?;
        let rows = statement.query_map([agent], |row| row.get(0))?;
        let mut notes = rows.collect::<rusqlite::Result<Vec<i64>>>()?;
        notes.sort();
        Ok(notes)
    }

    /// The projects with a batch of notes to file.
    pub fn memory_projects_waiting(&self) -> Result<Vec<String>> {
        let mut statement = self.connection.prepare_cached(
            "SELECT DISTINCT project FROM memory_notes WHERE batch IS NOT NULL ORDER BY project",
        )?;
        let rows = statement.query_map([], |row| row.get(0))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// The notes not filed yet, of a project or of all, oldest first.
    pub fn memory_notes(&self, project: Option<&str>) -> Result<Vec<Note>> {
        let mut statement = self.connection.prepare_cached(&format!(
            "SELECT {NOTE} FROM memory_notes WHERE ?1 IS NULL OR project = ?1 ORDER BY id"
        ))?;
        let rows = statement.query_map([project], note_row)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Files the notes `ids` (those still waiting): they leave the table, each with its end kept
    /// and its `memory.filed` event, `entry` and `how` (`filed`, `updated`) or `dropped` saying
    /// what became of it.
    pub fn file_memory_notes(
        &mut self,
        ids: &[i64],
        entry: Option<(&str, &str)>,
        dropped: Option<&str>,
    ) -> Result<Vec<Event>> {
        let transaction = self.connection.transaction()?;
        let mut events = Vec::new();
        let now = now_ms();
        for id in ids {
            let known: Option<(String, String, Value)> = transaction
                .query_row(
                    "DELETE FROM memory_notes WHERE id = ?1 RETURNING project, agent, noted_by",
                    [id],
                    |row| Ok((row.get(0)?, row.get(1)?, json_of(row.get(2)?))),
                )
                .optional()?;
            let Some((project, agent, noted_by)) = known else {
                continue;
            };
            transaction.execute(
                "INSERT OR REPLACE INTO memory_note_ends \
                 (note, project, agent, session, at, state, entry, why) \
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
                params![
                    id,
                    project,
                    agent,
                    noted_by["session"].as_str().unwrap_or(&agent),
                    now,
                    entry.map_or("dropped", |(_, how)| how),
                    entry.map(|(entry, _)| entry),
                    dropped
                ],
            )?;
            let mut data = json!({"note": format!("N-{id}"), "agent": agent, "project": project});
            if let Some((entry, how)) = entry {
                data["entry"] = entry.into();
                data["how"] = how.into();
            }
            if let Some(why) = dropped {
                data["dropped"] = why.into();
            }
            events.push(append_event(&transaction, "memory.filed", data)?);
        }
        transaction.execute(
            "DELETE FROM memory_note_ends WHERE at < ?1 OR note IN \
             (SELECT note FROM memory_note_ends ORDER BY at DESC, note DESC LIMIT -1 OFFSET ?2)",
            params![
                now.saturating_sub(NOTE_ENDS_DAYS * 24 * 3_600_000),
                NOTE_ENDS
            ],
        )?;
        transaction.commit()?;
        Ok(events)
    }

    /// Writes an entry the memory writer filed, its sources and links, in one transaction with
    /// its events: `memory.written`, and `memory.changed` `replaced` of the decision it replaces.
    pub fn write_memory(&mut self, written: &Written) -> Result<(Entry, Vec<Event>)> {
        let transaction = self.connection.transaction()?;
        let now = now_ms();
        let n: i64 = transaction.query_row(
            "INSERT INTO memory_entries (id, project, type, at, written_at, updated_at, by, \
             title, body, fields, files, outside, noted_by, bot) \
             VALUES ('M-new', ?1, ?2, ?3, ?4, ?4, '\"writer\"', ?5, ?6, ?7, ?8, ?9, ?10, ?11) \
             RETURNING n",
            params![
                written.project,
                written.kind,
                written.at,
                now,
                written.title,
                written.body,
                written.fields.to_string(),
                written.files.to_string(),
                serde_json::to_string(&written.outside)?,
                Value::Array(written.noted_by.clone()).to_string(),
                written.bot
            ],
            |row| row.get(0),
        )?;
        match (&written.project, &written.bot) {
            (Some(_), _) | (None, Some(_)) => {
                transaction
                    .execute("UPDATE memory_entries SET id = 'M-' || n WHERE n = ?1", [n])?;
            }
            (None, None) => {
                let id = super::memory_corrections::fresh_global_id(&transaction)?;
                transaction.execute(
                    "UPDATE memory_entries SET id = ?2 WHERE n = ?1",
                    params![n, id],
                )?;
            }
        }
        add_sources(&transaction, n, &written.sources)?;
        for related in &written.related {
            if let Some(other) = number_of(&transaction, related)? {
                link(&transaction, n, other, "related")?;
            }
        }
        let mut events = Vec::new();
        let entry = entry_of(&transaction, n)?;
        events.push(append_event(
            &transaction,
            "memory.written",
            json!({"id": entry.id, "project": entry.project, "bot": entry.bot,
                "scope": entry.scope(), "type": entry.kind, "by": entry.by}),
        )?);
        if let Some(replaced) = &written.replaces
            && let Some(old) = number_of(&transaction, replaced)?
        {
            link(&transaction, n, old, "replaces")?;
            transaction.execute(
                "UPDATE memory_entries SET state = 'replaced', updated_at = ?2 WHERE n = ?1",
                params![old, now],
            )?;
            events.push(append_event(
                &transaction,
                "memory.changed",
                json!({"id": replaced, "project": entry.project, "scope": entry.scope(),
                    "change": "replaced", "by": entry.id}),
            )?);
        }
        let entry = entry_of(&transaction, n)?;
        transaction.commit()?;
        Ok((entry, events))
    }

    /// Rewrites the entry `id` as the writer updates it: its title, body and fields, the text it
    /// had kept as a revision, its id, date and links kept; the sources, files, outside marks and
    /// notes added to its own. With its `memory.changed` `updated` event.
    pub fn update_memory(&mut self, id: &str, written: &Written) -> Result<(Entry, Event)> {
        let transaction = self.connection.transaction()?;
        let now = now_ms();
        let n = number_of(&transaction, id)?
            .ok_or_else(|| Error::Refused(format!("there is no entry {id}")))?;
        let before = entry_of(&transaction, n)?;
        transaction.execute(
            "INSERT INTO memory_revisions (entry, at, by, title, body, fields) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![
                n,
                before.updated_at,
                serde_json::to_string(&json!({"by": before.by, "noted_by": before.noted_by}))?,
                before.title,
                before.body,
                before.fields.to_string()
            ],
        )?;
        let mut outside = before.outside.clone();
        for field in &written.outside {
            if !outside.contains(field) {
                outside.push(field.clone());
            }
        }
        let mut noted_by = before.noted_by.as_array().cloned().unwrap_or_default();
        noted_by.extend(written.noted_by.iter().cloned());
        let files = match (&before.files, &written.files) {
            (Value::Object(had), Value::Object(new)) => {
                let mut files = had.clone();
                for (repository, paths) in new {
                    let mut kept: Vec<Value> = files
                        .get(repository)
                        .and_then(Value::as_array)
                        .cloned()
                        .unwrap_or_default();
                    for path in paths.as_array().into_iter().flatten() {
                        if !kept.contains(path) {
                            kept.push(path.clone());
                        }
                    }
                    files.insert(repository.clone(), Value::Array(kept));
                }
                Value::Object(files)
            }
            (had, _) => had.clone(),
        };
        transaction.execute(
            "UPDATE memory_entries SET title = ?2, body = ?3, fields = ?4, files = ?5, \
             outside = ?6, noted_by = ?7, by = '\"writer\"', updated_at = ?8 WHERE n = ?1",
            params![
                n,
                written.title,
                written.body,
                written.fields.to_string(),
                files.to_string(),
                serde_json::to_string(&outside)?,
                Value::Array(noted_by).to_string(),
                now
            ],
        )?;
        add_sources(&transaction, n, &written.sources)?;
        for related in &written.related {
            if let Some(other) = number_of(&transaction, related)?
                && other != n
            {
                link(&transaction, n, other, "related")?;
            }
        }
        let entry = entry_of(&transaction, n)?;
        let event = append_event(
            &transaction,
            "memory.changed",
            json!({"id": entry.id, "project": entry.project, "scope": entry.scope(),
                "change": "updated"}),
        )?;
        transaction.commit()?;
        Ok((entry, event))
    }

    /// The texts an update of the entry `id` replaced, oldest first: `{at, by, title, body,
    /// fields}`.
    /// Whether the user rewrote the title of the entry `id`: it differs from the one it had before
    /// the user's first edit (`docs/memory.md`, "The digest").
    pub fn memory_rewritten(&self, id: &str) -> Result<bool> {
        let before: Option<(String, String)> = self
            .connection
            .query_row(
                "SELECT r.title, e.title FROM memory_revisions r \
                 JOIN memory_entries e ON e.n = r.entry \
                 WHERE e.id = ?1 AND json_extract(r.by, '$.edited') = 1 ORDER BY r.id LIMIT 1",
                [id],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()?;
        Ok(before.is_some_and(|(before, now)| before != now))
    }

    pub fn memory_revisions(&self, id: &str) -> Result<Vec<Value>> {
        let mut statement = self.connection.prepare_cached(
            "SELECT r.at, r.by, r.title, r.body, r.fields FROM memory_revisions r \
             JOIN memory_entries e ON e.n = r.entry WHERE e.id = ?1 ORDER BY r.id",
        )?;
        let rows = statement.query_map([id], |row| {
            Ok(json!({
                "at": row.get::<_, u64>(0)?,
                "by": json_of(row.get(1)?),
                "title": row.get::<_, String>(2)?,
                "body": row.get::<_, String>(3)?,
                "fields": json_of(row.get(4)?),
            }))
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// The current entries of `project` (the global ones for `None`) of the type `kind` that may
    /// be the same thing as one
    /// titled `title`, about `sources` and `files` (`docs/memory.md`, "Search first"): those whose
    /// title shares enough of its words, or that name the same ticket, pull request or file. The
    /// closest first, `CANDIDATES` at most.
    pub fn memory_candidates(
        &self,
        project: Option<&str>,
        bot: Option<&str>,
        kind: &str,
        title: &str,
        sources: &[Source],
        files: &[String],
    ) -> Result<Vec<Entry>> {
        let words = title_words(title);
        let mut found: Vec<(usize, bool, Entry)> = Vec::new();
        let mut seen = std::collections::HashSet::new();
        if !words.is_empty() {
            let query = format!(
                "title : ({})",
                words
                    .iter()
                    .map(|word| format!("\"{word}\"*"))
                    .collect::<Vec<_>>()
                    .join(" OR ")
            );
            let mut statement = self.connection.prepare_cached(&format!(
                "SELECT {ENTRY} FROM memory_entries e JOIN memory_words ON memory_words.rowid = e.n \
                 WHERE e.project IS ?1 AND e.bot IS ?4 AND e.type = ?2 AND e.state = 'current' \
                 AND memory_words MATCH ?3 ORDER BY bm25(memory_words) LIMIT 50"
            ))?;
            let rows = statement.query_map(params![project, kind, query, bot], entry_row)?;
            for entry in rows {
                let entry = entry?;
                let shared = shared_words(&words, &title_words(&entry.title));
                if close_enough(shared, words.len()) && seen.insert(entry.n) {
                    found.push((shared, false, entry));
                }
            }
        }
        let items: Vec<&Source> = sources
            .iter()
            .filter(|source| matches!(source.kind.as_str(), "ticket" | "pull"))
            .collect();
        if !items.is_empty() || !files.is_empty() {
            let text = |of: Option<&str>| of.map_or(Sql::Null, |of| Sql::Text(of.into()));
            let mut values: Vec<Sql> = vec![text(project), Sql::Text(kind.into()), text(bot)];
            let mut conditions = Vec::new();
            for source in &items {
                values.push(Sql::Text(source.kind.clone()));
                values.push(Sql::Text(source.value.clone()));
                conditions.push(format!(
                    "EXISTS (SELECT 1 FROM memory_sources s WHERE s.entry = e.n \
                     AND s.kind = ?{} AND s.value = ?{})",
                    values.len() - 1,
                    values.len()
                ));
            }
            for file in files {
                values.push(Sql::Text(file.clone()));
                conditions.push(format!(
                    "EXISTS (SELECT 1 FROM json_tree(e.files) t WHERE t.type = 'text' \
                     AND t.value = ?{})",
                    values.len()
                ));
            }
            let mut statement = self.connection.prepare(&format!(
                "SELECT {ENTRY} FROM memory_entries e WHERE e.project IS ?1 AND e.bot IS ?3 \
                 AND e.type = ?2 AND e.state = 'current' AND ({}) ORDER BY e.at DESC LIMIT 50",
                conditions.join(" OR ")
            ))?;
            let rows = statement.query_map(params_from_iter(values), entry_row)?;
            for entry in rows {
                let entry = entry?;
                if seen.insert(entry.n) {
                    let shared = shared_words(&words, &title_words(&entry.title));
                    found.push((shared, true, entry));
                }
            }
        }
        found.sort_by(|a, b| b.0.cmp(&a.0).then(b.1.cmp(&a.1)).then(b.2.at.cmp(&a.2.at)));
        found
            .into_iter()
            .take(CANDIDATES)
            .map(|(_, _, entry)| completed(&self.connection, entry))
            .collect()
    }

    /// Defines a type the memory writer needs, with its `memory.type_changed` event.
    pub fn define_memory_type(
        &mut self,
        name: &str,
        when: &str,
        scopes: &str,
        fields: &Value,
    ) -> Result<Event> {
        let transaction = self.connection.transaction()?;
        transaction.execute(
            "INSERT INTO memory_types (name, use_when, writers, scopes, fields, made_by) \
             VALUES (?1, ?2, 'agents', ?3, ?4, 'writer')",
            params![name, when, scopes, fields.to_string()],
        )?;
        let event = append_event(
            &transaction,
            "memory.type_changed",
            json!({"name": name, "change": "defined"}),
        )?;
        transaction.commit()?;
        Ok(event)
    }

    /// The writer's failures in `project`.
    pub fn memory_writer_state(&self, project: &str) -> Result<WriterState> {
        Ok(self
            .connection
            .query_row(
                "SELECT failures, error, blocked FROM memory_writer WHERE project = ?1",
                [project],
                |row| {
                    Ok(WriterState {
                        failures: row.get(0)?,
                        error: row.get(1)?,
                        blocked: row.get(2)?,
                    })
                },
            )
            .optional()?
            .unwrap_or_default())
    }

    pub fn set_memory_writer_state(&self, project: &str, state: &WriterState) -> Result<()> {
        if *state == WriterState::default() {
            self.connection
                .execute("DELETE FROM memory_writer WHERE project = ?1", [project])?;
            return Ok(());
        }
        self.connection.execute(
            "INSERT INTO memory_writer (project, failures, error, blocked) VALUES (?1, ?2, ?3, ?4) \
             ON CONFLICT (project) DO UPDATE SET failures = excluded.failures, \
             error = excluded.error, blocked = excluded.blocked",
            params![project, state.failures, state.error, state.blocked],
        )?;
        Ok(())
    }

    /// Forgets every project's failures: the user asked to file now.
    pub fn clear_memory_writer_states(&self) -> Result<()> {
        self.connection.execute("DELETE FROM memory_writer", [])?;
        self.connection.execute(
            "UPDATE memory_notes SET failures = 0, error = NULL, blocked = NULL, tried_at = NULL \
             WHERE failures > 0",
            [],
        )?;
        Ok(())
    }

    /// When the last message of the user that a batch of `session` was filed with was sent.
    pub fn memory_filed_upto(&self, session: &str) -> Result<u64> {
        Ok(self
            .connection
            .query_row(
                "SELECT upto FROM memory_filed WHERE session = ?1",
                [session],
                |row| row.get(0),
            )
            .optional()?
            .unwrap_or(0))
    }

    pub fn set_memory_filed_upto(&self, session: &str, upto: u64) -> Result<()> {
        self.connection.execute(
            "INSERT INTO memory_filed (session, upto) VALUES (?1, ?2) \
             ON CONFLICT (session) DO UPDATE SET upto = max(upto, excluded.upto)",
            params![session, upto],
        )?;
        Ok(())
    }
}

pub(super) fn add_sources(connection: &Connection, n: i64, sources: &[Source]) -> Result<()> {
    for source in sources {
        connection.execute(
            "INSERT OR IGNORE INTO memory_sources (entry, kind, value) VALUES (?1, ?2, ?3)",
            params![n, source.kind, source.value],
        )?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn store() -> ((), Store) {
        ((), Store::open_in_memory().unwrap())
    }

    fn recorded(key: &str, title: &str) -> Recorded {
        Recorded {
            project: "web".into(),
            kind: "session".into(),
            key: key.into(),
            at: 1_000,
            title: title.into(),
            body: String::new(),
            outside: Vec::new(),
            sources: vec![Source::new("session", "a-1")],
            filled: false,
            files: Value::Null,
            commits: Value::Null,
        }
    }

    #[test]
    fn the_built_in_types_are_rows_of_the_store_with_their_sentence() {
        let (_dir, store) = store();
        let types = store.memory_types().unwrap();
        let names: Vec<_> = types.iter().map(|t| t["name"].as_str().unwrap()).collect();
        assert_eq!(
            names,
            [
                "session",
                "pull",
                "ticket",
                "request",
                "answer",
                "decision",
                "lesson",
                "preference",
                "memo"
            ]
        );
        for kind in &types {
            assert!(!kind["when"].as_str().unwrap().is_empty(), "{kind}");
            assert_eq!(kind["by"], "built-in");
        }
        let recorded = |name: &str| types.iter().find(|t| t["name"] == name).unwrap().clone();
        assert_eq!(recorded("pull")["writers"], "flottille");
        assert_eq!(recorded("pull")["scopes"], "project");
        assert_eq!(recorded("decision")["scopes"], "both");
    }

    #[test]
    fn one_thing_is_one_entry_made_then_updated() {
        let (_dir, mut store) = store();
        let (made, event) = store
            .record_memory(&recorded("session:a-1", "started"))
            .unwrap()
            .unwrap();
        assert_eq!(made.id, format!("M-{}", made.n));
        assert_eq!(event.name, "memory.written");
        assert!(
            store
                .record_memory(&recorded("session:a-1", "started"))
                .unwrap()
                .is_none(),
            "nothing changed, nothing said"
        );
        let (updated, event) = store
            .record_memory(&recorded("session:a-1", "reported"))
            .unwrap()
            .unwrap();
        assert_eq!(updated.id, made.id);
        assert_eq!(event.name, "memory.changed");
        assert_eq!(event.data["change"], "updated");
        assert_eq!(updated.sources, vec![Source::new("session", "a-1")]);
        let (other, _) = store
            .record_memory(&recorded("session:a-2", "started"))
            .unwrap()
            .unwrap();
        assert_ne!(other.id, made.id);
    }

    #[test]
    fn an_entry_keeps_its_files_and_commits_per_repository() {
        let (_dir, mut store) = store();
        let (made, _) = store
            .record_memory(&recorded("pull:github::212", "Opened #212"))
            .unwrap()
            .unwrap();
        assert_eq!(made.files, json!({}));
        assert_eq!(made.commits, json!({}));
        let mut merged = recorded("pull:github::212", "Opened #212");
        merged.files = json!({".": ["src/upload/retry.rs"]});
        merged.commits = json!({".": "4e1c9a0"});
        let (updated, event) = store.record_memory(&merged).unwrap().unwrap();
        assert_eq!(
            event.name, "memory.changed",
            "files and commits are a change"
        );
        assert_eq!(updated.files, json!({".": ["src/upload/retry.rs"]}));
        assert_eq!(updated.commits, json!({".": "4e1c9a0"}));
        assert!(store.record_memory(&merged).unwrap().is_none());
    }

    #[test]
    fn the_words_search_titles_and_bodies() {
        let (_dir, mut store) = store();
        store
            .record_memory(&recorded("session:a-1", "Retry the uploads"))
            .unwrap();
        let mut thumbnails = recorded("session:a-2", "Thumbnails");
        thumbnails.body = "Faster resizing of the pictures".into();
        store.record_memory(&thumbnails).unwrap();
        let search = |store: &Store, words: &str| {
            store
                .memory_entries(&Filter {
                    project: Some("web".into()),
                    words: Some(words.into()),
                    ..Filter::default()
                })
                .unwrap()
                .0
                .into_iter()
                .map(|entry| entry.title)
                .collect::<Vec<_>>()
        };
        assert_eq!(search(&store, "upload"), ["Retry the uploads"]);
        assert_eq!(search(&store, "resizing pictures"), ["Thumbnails"]);
        // A title changed is searched by its new words.
        store
            .record_memory(&recorded("session:a-1", "Retry the downloads"))
            .unwrap();
        assert!(search(&store, "uploads").is_empty());
        assert_eq!(search(&store, "downloads"), ["Retry the downloads"]);
    }

    fn note_of(agent: &str, session: &str) -> Note {
        Note {
            id: 0,
            project: "web".into(),
            agent: agent.into(),
            noted_by: json!({"agent": agent, "session": session}),
            at: 1_000,
            text: "x".into(),
            why: String::new(),
            sources: Vec::new(),
            outside: false,
            batch: None,
            failures: 0,
            error: None,
        }
    }

    #[test]
    fn notes_left_open_by_a_stop_are_one_batch_per_agent() {
        let (_dir, mut store) = store();
        for (agent, session) in [("bot", "bot"), ("root", "root"), ("bot", "bot")] {
            let note = note_of(agent, session);
            let keys = crate::memory::note_keys(&note);
            store.add_memory_note(&note, 20, &keys).unwrap().unwrap();
        }
        store.batch_open_memory_notes(7).unwrap();
        let batches = store.memory_batches("web").unwrap();
        assert_eq!(batches.len(), 2, "{batches:?}");
        let first = store.memory_batch("web", &batches[0]).unwrap();
        assert_eq!(first.len(), 2, "{first:?}");
        assert!(first.iter().all(|note| note.agent == "bot"), "{first:?}");
        let ids: Vec<i64> = first.iter().map(|note| note.id).collect();
        store.file_memory_notes(&ids, None, Some("filed")).unwrap();
        assert_eq!(store.memory_batches("web").unwrap(), batches[1..]);
        let second = store.memory_batch("web", &batches[1]).unwrap();
        assert_eq!(second.len(), 1, "{second:?}");
        assert_eq!(second[0].agent, "root");
    }

    #[test]
    fn a_store_of_before_opens_and_its_notes_wait_as_they_did() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("flottille.db");
        let named = super::super::NAMED_MIGRATIONS;
        let before = named
            .iter()
            .position(|(name, _)| *name == "memory_note_ends")
            .unwrap();
        let mut old = Connection::open(&path).unwrap();
        super::super::migrate_with(&mut old, super::super::MIGRATIONS, &named[..before], || {})
            .unwrap();
        old.execute_batch(
            "INSERT INTO memory_notes (project, agent, noted_by, at, text, batch) VALUES \
             ('web', 'a', '{\"session\": \"s\"}', 1, 'one', 5), \
             ('web', 'a', '{\"session\": \"s\"}', 2, 'two', 9), \
             ('web', 'a', '{\"session\": \"s\"}', 3, 'three', NULL), \
             ('app', 'b', '{\"session\": \"b\"}', 4, 'four', 6); \
             INSERT INTO memory_writer VALUES ('web', 3, 'claude is not signed in', 'claude/f');",
        )
        .unwrap();
        drop(old);

        let mut store = Store::open(&path).unwrap();
        let notes = store.memory_notes(None).unwrap();
        let texts: Vec<_> = notes.iter().map(|note| note.text.as_str()).collect();
        assert_eq!(texts, ["one", "two", "three", "four"]);
        // What the writer had failed at, and what it waits for, is its oldest batch's.
        let failed: Vec<_> = notes.iter().map(|note| note.failures).collect();
        assert_eq!(failed, [3, 0, 0, 0]);
        assert_eq!(notes[0].error.as_deref(), Some("claude is not signed in"));
        let batches = store.memory_batches("web").unwrap();
        assert_eq!(batches.len(), 2, "{batches:?}");
        assert_eq!(batches[0].blocked.as_deref(), Some("claude/f"));
        assert_eq!(batches[1].blocked, None);
        assert!(store.memory_note_ends(None, 10).unwrap().is_empty());

        store
            .file_memory_notes(&[1], Some(("M-7", "updated")), None)
            .unwrap();
        let end = store.memory_note_end(1).unwrap().unwrap();
        assert_eq!(end.said(), "N-1 was merged into M-7");
        assert_eq!((end.session.as_str(), end.project.as_str()), ("s", "web"));
        assert!(store.memory_note(1).unwrap().is_none());
    }

    #[test]
    fn the_ends_of_notes_are_bounded_in_time_and_number() {
        let (_dir, mut store) = store();
        let filed = |store: &mut Store| {
            let note = note_of("a", "a");
            let (note, _) = store.add_memory_note(&note, 1, &[]).unwrap().unwrap();
            store
                .file_memory_notes(&[note.id], None, Some("a plan"))
                .unwrap();
            note.id
        };
        let first = filed(&mut store);
        store
            .connection
            .execute("UPDATE memory_note_ends SET at = 1000", [])
            .unwrap();
        let second = filed(&mut store);
        assert_eq!(store.memory_note_end(first).unwrap(), None, "too old");
        store
            .connection
            .execute_batch(&format!(
                "WITH RECURSIVE n(i) AS (SELECT 100 UNION ALL SELECT i + 1 FROM n \
                 WHERE i < 99 + {NOTE_ENDS}) \
                 INSERT INTO memory_note_ends (note, project, agent, session, at, state) \
                 SELECT i, 'web', 'b', 'b', (SELECT max(at) FROM memory_note_ends), 'filed' FROM n;"
            ))
            .unwrap();
        filed(&mut store);
        let ends = store.memory_note_ends(None, usize::MAX >> 1).unwrap();
        assert_eq!(ends.len() as u64, NOTE_ENDS);
        assert_eq!(store.memory_note_end(second).unwrap(), None, "the oldest");
    }

    #[test]
    fn a_session_takes_twenty_notes_whatever_its_agents() {
        let (_dir, mut store) = store();
        let mut take = |agent: &str, session: &str| {
            store
                .add_memory_note(
                    &note_of(agent, session),
                    20,
                    &crate::memory::note_keys(&note_of(agent, session)),
                )
                .unwrap()
                .is_some()
        };
        for _ in 0..12 {
            assert!(take("root", "root"));
        }
        for _ in 0..8 {
            assert!(take("child", "root"));
        }
        // The session's twentieth note was its child's eighth.
        assert!(!take("child", "root"));
        assert!(!take("root", "root"));
        // Another session has its own.
        assert!(take("other", "other"));
    }

    #[test]
    fn the_events_are_read_a_bounded_page_at_a_time() {
        let (_dir, store) = store();
        for n in 0..5 {
            store
                .append_event("agent.created", json!({"agent": format!("a-{n}")}))
                .unwrap();
            store.append_event("agent.message", json!({})).unwrap();
        }
        let first = store.events_named_page(&["agent.created"], 0, 2).unwrap();
        assert_eq!(first.len(), 2);
        let next = store
            .events_named_page(&["agent.created"], first[1].seq, 2)
            .unwrap();
        assert_eq!(next[0].data["agent"], "a-2");
        assert_eq!(
            store.first_event_since(&["agent.created"], 0).unwrap(),
            Some(first[0].seq)
        );
        assert_eq!(
            store
                .first_event_since(&["agent.created"], u64::MAX >> 2)
                .unwrap(),
            None
        );
    }
}
