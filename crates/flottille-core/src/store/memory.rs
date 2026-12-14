//! The memory's entries in the store (`docs/memory.md`): what Flottille records, read back by the
//! filters of `memory.list`.

use rusqlite::types::Value as Sql;
use rusqlite::{Connection, OptionalExtension, params, params_from_iter};
use serde_json::{Value, json};

use super::{Store, append_event, event_row, now_ms};
use crate::memory::{Entry, Filter, Link, PAGE, PAGE_MAX, Recorded, Source, words_query};
use crate::protocol::Event;
use crate::{Error, Result};

const ENTRY: &str = "e.n, e.id, e.project, e.type, e.at, e.written_at, e.updated_at, e.by, e.title, \
    e.body, e.fields, e.files, e.commits, e.state, e.corrected, e.outside, e.filled, e.pinned";

/// Whether two texts are the same JSON, whatever their spacing and the order of their keys.
fn same_json(one: &str, other: &str) -> bool {
    serde_json::from_str::<Value>(one).ok() == serde_json::from_str::<Value>(other).ok()
}

fn json_of(text: String) -> Value {
    serde_json::from_str(&text).unwrap_or(Value::Null)
}

fn entry_row(row: &rusqlite::Row) -> rusqlite::Result<Entry> {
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
        sources: Vec::new(),
        links: Vec::new(),
    })
}

/// The entry `n`'s sources and links, read beside it.
fn completed(connection: &Connection, mut entry: Entry) -> Result<Entry> {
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
        let limit = match filter.limit {
            0 => PAGE,
            limit => limit.min(PAGE_MAX),
        };
        let mut values: Vec<Sql> = Vec::new();
        let mut conditions: Vec<String> = Vec::new();
        let scope = filter.scope.as_deref().unwrap_or("both");
        match (&filter.project, scope) {
            (None, _) | (Some(_), "global") => conditions.push("e.project IS NULL".into()),
            (Some(project), "project") => {
                values.push(Sql::Text(project.clone()));
                conditions.push(format!("e.project = ?{}", values.len()));
            }
            (Some(project), _) => {
                values.push(Sql::Text(project.clone()));
                conditions.push(format!(
                    "(e.project = ?{} OR e.project IS NULL)",
                    values.len()
                ));
            }
        }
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
        if !filter.all_states {
            conditions.push("e.state = 'current'".into());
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
        Ok((entries, next))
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

fn add_sources(connection: &Connection, n: i64, sources: &[Source]) -> Result<()> {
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
