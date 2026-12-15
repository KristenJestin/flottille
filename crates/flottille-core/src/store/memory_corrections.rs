//! The user's corrections of the memory and its types (`docs/memory.md`, "Who writes", "Stale and
//! wrong entries", #1904): an entry written, edited (its text kept as a revision, the entry
//! `corrected`), moved, removed, pinned; a type added, edited, retired; and the cut of the
//! retention settings.

use std::collections::BTreeMap;

use rusqlite::{Connection, OptionalExtension, params};
use serde_json::{Value, json};

use super::memory::{add_sources, entry_of, link, number_of};
use super::{Store, append_event, now_ms};
use crate::memory::{Edit, Entry, UserWritten, global_id};
use crate::protocol::Event;
use crate::{Error, Result};

const DAY: u64 = 24 * 3_600_000;
/// How a recorded entry's author is stored.
const FLOTTILLE: &str = "\"flottille\"";

/// A global id no entry has, nor had before a move.
pub(super) fn fresh_global_id(connection: &Connection) -> Result<String> {
    loop {
        let id = global_id()?;
        let taken: bool = connection.query_row(
            "SELECT EXISTS (SELECT 1 FROM memory_entries WHERE id = ?1) \
             OR EXISTS (SELECT 1 FROM memory_moved WHERE old = ?1)",
            [&id],
            |row| row.get(0),
        )?;
        if !taken {
            return Ok(id);
        }
    }
}

/// The entry `id`, refused when there is none.
fn existing(connection: &Connection, id: &str) -> Result<(i64, Entry)> {
    let n = number_of(connection, id)?
        .ok_or_else(|| Error::Refused(format!("there is no entry {id}")))?;
    Ok((n, entry_of(connection, n)?))
}

/// Refused for an entry Flottille recorded: what it saw is never rewritten, only removed.
fn not_recorded(entry: &Entry, what: &str) -> Result<()> {
    if entry.by == "flottille" {
        return Err(Error::Refused(format!(
            "{} is recorded by Flottille: it is never {what}, only removed",
            entry.id
        )));
    }
    Ok(())
}

fn changed(entry: &Entry, change: &str) -> Value {
    json!({"id": entry.id, "project": entry.project, "scope": entry.scope(), "change": change})
}

fn type_json(row: &rusqlite::Row) -> rusqlite::Result<Value> {
    Ok(json!({
        "name": row.get::<_, String>(0)?,
        "when": row.get::<_, String>(1)?,
        "writers": row.get::<_, String>(2)?,
        "scopes": row.get::<_, String>(3)?,
        "fields": serde_json::from_str::<Value>(&row.get::<_, String>(4)?).unwrap_or(Value::Null),
        "by": row.get::<_, String>(5)?,
        "retired": row.get::<_, bool>(6)?,
    }))
}

fn type_named(connection: &Connection, name: &str) -> Result<Option<Value>> {
    Ok(connection
        .query_row(
            "SELECT name, use_when, writers, scopes, fields, made_by, retired FROM memory_types \
             WHERE name = ?1",
            [name],
            type_json,
        )
        .optional()?)
}

impl Store {
    /// Writes an entry of the user's, its sources, in one transaction with its events:
    /// `memory.written`, and `memory.changed` `replaced` of the decision it replaces.
    pub fn user_write_memory(&mut self, written: &UserWritten) -> Result<(Entry, Vec<Event>)> {
        let transaction = self.connection.transaction()?;
        let now = now_ms();
        let id = match written.project {
            Some(_) => "M-new".to_owned(),
            None => fresh_global_id(&transaction)?,
        };
        let n: i64 = transaction.query_row(
            "INSERT INTO memory_entries (id, project, type, at, written_at, updated_at, by, \
             title, body, fields) VALUES (?1, ?2, ?3, ?4, ?5, ?5, '\"user\"', ?6, ?7, ?8) \
             RETURNING n",
            params![
                id,
                written.project,
                written.kind,
                written.at,
                now,
                written.title,
                written.body,
                written.fields.to_string()
            ],
            |row| row.get(0),
        )?;
        if written.project.is_some() {
            transaction.execute("UPDATE memory_entries SET id = 'M-' || n WHERE n = ?1", [n])?;
        }
        add_sources(&transaction, n, &written.sources)?;
        let mut events = Vec::new();
        let entry = entry_of(&transaction, n)?;
        events.push(append_event(
            &transaction,
            "memory.written",
            json!({"id": entry.id, "project": entry.project, "scope": entry.scope(),
                "type": entry.kind, "by": entry.by}),
        )?);
        if let Some(replaced) = &written.replaces {
            let (old, _) = existing(&transaction, replaced)?;
            link(&transaction, n, old, "replaces")?;
            transaction.execute(
                "UPDATE memory_entries SET state = 'replaced', updated_at = ?2 WHERE n = ?1",
                params![old, now],
            )?;
            let mut data = changed(&entry_of(&transaction, old)?, "replaced");
            data["by"] = json!(entry.id);
            events.push(append_event(&transaction, "memory.changed", data)?);
        }
        let entry = entry_of(&transaction, n)?;
        transaction.commit()?;
        Ok((entry, events))
    }

    /// The user's edit of the entry `id`: the text it had kept as a revision, the entry marked
    /// `corrected`, which the memory writer no longer updates. With its `memory.changed`
    /// `edited`.
    pub fn edit_memory(&mut self, id: &str, edit: &Edit) -> Result<(Entry, Event)> {
        let transaction = self.connection.transaction()?;
        let (n, before) = existing(&transaction, id)?;
        not_recorded(&before, "edited")?;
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
        transaction.execute(
            "UPDATE memory_entries SET title = ?2, body = ?3, fields = ?4, at = ?5, \
             corrected = 1, updated_at = ?6 WHERE n = ?1",
            params![
                n,
                edit.title.as_ref().unwrap_or(&before.title),
                edit.body.as_ref().unwrap_or(&before.body),
                edit.fields.as_ref().unwrap_or(&before.fields).to_string(),
                edit.at.unwrap_or(before.at),
                now_ms()
            ],
        )?;
        let entry = entry_of(&transaction, n)?;
        let event = append_event(&transaction, "memory.changed", changed(&entry, "edited"))?;
        transaction.commit()?;
        Ok((entry, event))
    }

    /// Moves the entry `id` to `project`, or to the global scope (`None`). It leaves what was its
    /// old place's: its sources, files, commits and links. To the other scope it takes a new id,
    /// and the old one leads to it (`memory_moved_to`). With its `memory.changed` `moved`, `to`
    /// its id now.
    pub fn move_memory(&mut self, id: &str, project: Option<&str>) -> Result<(Entry, Event)> {
        let transaction = self.connection.transaction()?;
        let (n, before) = existing(&transaction, id)?;
        not_recorded(&before, "moved")?;
        let new_id = match (&before.project, project) {
            (_, None) => fresh_global_id(&transaction)?,
            (None, Some(_)) => format!("M-{n}"),
            (Some(_), Some(_)) => before.id.clone(),
        };
        if new_id != before.id {
            transaction.execute(
                "INSERT OR REPLACE INTO memory_moved (old, entry) VALUES (?1, ?2)",
                params![before.id, n],
            )?;
            transaction.execute("DELETE FROM memory_moved WHERE old = ?1", [&new_id])?;
        }
        transaction.execute("DELETE FROM memory_sources WHERE entry = ?1", [n])?;
        transaction.execute(
            "DELETE FROM memory_links WHERE from_entry = ?1 OR to_entry = ?1",
            [n],
        )?;
        transaction.execute(
            "UPDATE memory_entries SET id = ?2, project = ?3, files = '{}', commits = '{}', \
             updated_at = ?4 WHERE n = ?1",
            params![n, new_id, project, now_ms()],
        )?;
        if project.is_none() {
            // A global entry keeps nothing of a project: of each note, its agent's role and its
            // time, as the writer's own global entries; the texts it had were the project's.
            let noted_by: Vec<Value> = before
                .noted_by
                .as_array()
                .into_iter()
                .flatten()
                .map(|by| json!({"role": by["role"], "at": by["at"]}))
                .collect();
            transaction.execute(
                "UPDATE memory_entries SET noted_by = ?2 WHERE n = ?1",
                params![n, Value::Array(noted_by).to_string()],
            )?;
            transaction.execute("DELETE FROM memory_revisions WHERE entry = ?1", [n])?;
        }
        let entry = entry_of(&transaction, n)?;
        let mut data = changed(&entry, "moved");
        data["id"] = json!(before.id);
        data["to"] = json!(entry.id);
        let event = append_event(&transaction, "memory.changed", data)?;
        transaction.commit()?;
        Ok((entry, event))
    }

    /// The id the entry once named `id` has now, when it was moved.
    pub fn memory_moved_to(&self, id: &str) -> Result<Option<String>> {
        Ok(self
            .connection
            .query_row(
                "SELECT e.id FROM memory_moved m JOIN memory_entries e ON e.n = m.entry \
                 WHERE m.old = ?1",
                [id],
                |row| row.get(0),
            )
            .optional()?)
    }

    /// Removes the entry `id`: a deletion, its revisions, links, sources and words with it. With
    /// its `memory.changed` `removed`.
    pub fn remove_memory(&mut self, id: &str) -> Result<Event> {
        let transaction = self.connection.transaction()?;
        let (n, before) = existing(&transaction, id)?;
        transaction.execute("DELETE FROM memory_entries WHERE n = ?1", [n])?;
        let event = append_event(&transaction, "memory.changed", changed(&before, "removed"))?;
        transaction.commit()?;
        Ok(event)
    }

    /// Pins or unpins the entry `id`, with its `memory.changed` `pinned` or `unpinned` when that
    /// changed it.
    pub fn pin_memory(&mut self, id: &str, pinned: bool) -> Result<(Entry, Option<Event>)> {
        let transaction = self.connection.transaction()?;
        let (n, before) = existing(&transaction, id)?;
        if before.pinned == pinned {
            return Ok((before, None));
        }
        transaction.execute(
            "UPDATE memory_entries SET pinned = ?2 WHERE n = ?1",
            params![n, pinned],
        )?;
        let entry = entry_of(&transaction, n)?;
        let change = if pinned { "pinned" } else { "unpinned" };
        let event = append_event(&transaction, "memory.changed", changed(&entry, change))?;
        transaction.commit()?;
        Ok((entry, Some(event)))
    }

    /// The type `name`, as `memory_types` lists it.
    pub fn memory_type(&self, name: &str) -> Result<Option<Value>> {
        type_named(&self.connection, name)
    }

    /// Adds the type `name` the user defines, or sets the one there is as told: with its
    /// `memory.type_changed` `added` or `edited`. Who defined a type stays said.
    pub fn set_memory_type(
        &mut self,
        name: &str,
        when: &str,
        writers: &str,
        scopes: &str,
        fields: &Value,
    ) -> Result<(Value, Event)> {
        let transaction = self.connection.transaction()?;
        let change = match type_named(&transaction, name)? {
            Some(_) => {
                transaction.execute(
                    "UPDATE memory_types SET use_when = ?2, writers = ?3, scopes = ?4, \
                     fields = ?5 WHERE name = ?1",
                    params![name, when, writers, scopes, fields.to_string()],
                )?;
                "edited"
            }
            None => {
                transaction.execute(
                    "INSERT INTO memory_types (name, use_when, writers, scopes, fields, made_by) \
                     VALUES (?1, ?2, ?3, ?4, ?5, 'user')",
                    params![name, when, writers, scopes, fields.to_string()],
                )?;
                "added"
            }
        };
        let kind = type_named(&transaction, name)?.unwrap_or_default();
        let event = append_event(
            &transaction,
            "memory.type_changed",
            json!({"name": name, "change": change}),
        )?;
        transaction.commit()?;
        Ok((kind, event))
    }

    /// Retires the type `name`: it takes no new entry, its entries stay. With its
    /// `memory.type_changed` `retired`.
    pub fn retire_memory_type(&mut self, name: &str) -> Result<(Value, Event)> {
        let transaction = self.connection.transaction()?;
        transaction.execute(
            "UPDATE memory_types SET retired = 1 WHERE name = ?1",
            [name],
        )?;
        let kind = type_named(&transaction, name)?
            .ok_or_else(|| Error::Refused(format!("there is no type {name}")))?;
        let event = append_event(
            &transaction,
            "memory.type_changed",
            json!({"name": name, "change": "retired"}),
        )?;
        transaction.commit()?;
        Ok((kind, event))
    }

    /// The cut (`docs/memory.md`, "On disk"): a project's recorded entries older than
    /// `recorded_days` go, and its written ones older than `written_days` when it is set, unless
    /// pinned or linked to another entry; then, above `cap` entries in a project, the oldest
    /// recorded go first, then the oldest written, never a pinned one. One `memory.cut` per
    /// project that lost any, saying how many went and why. The global entries are the hub's to
    /// bound.
    pub fn cut_memory(
        &mut self,
        recorded_days: u64,
        written_days: Option<u64>,
        cap: u64,
    ) -> Result<Vec<Event>> {
        let transaction = self.connection.transaction()?;
        let now = now_ms();
        let mut cut: BTreeMap<String, (u64, u64)> = BTreeMap::new();
        let mut aged = |recorded: bool, days: u64| -> Result<()> {
            let mut statement = transaction.prepare_cached(
                "DELETE FROM memory_entries AS e WHERE e.project IS NOT NULL \
                 AND (e.by = ?1) = ?2 AND e.pinned = 0 AND e.at < ?3 \
                 AND NOT EXISTS (SELECT 1 FROM memory_links l \
                     WHERE l.from_entry = e.n OR l.to_entry = e.n) \
                 RETURNING project",
            )?;
            let before = now.saturating_sub(days.saturating_mul(DAY));
            let rows = statement.query_map(params![FLOTTILLE, recorded, before], |row| {
                row.get::<_, String>(0)
            })?;
            for project in rows {
                cut.entry(project?).or_default().0 += 1;
            }
            Ok(())
        };
        aged(true, recorded_days)?;
        if let Some(days) = written_days {
            aged(false, days)?;
        }
        let over: Vec<(String, u64)> = {
            let mut statement = transaction.prepare(
                "SELECT project, count(*) FROM memory_entries WHERE project IS NOT NULL \
                 GROUP BY project HAVING count(*) > ?1",
            )?;
            let rows = statement.query_map([cap], |row| Ok((row.get(0)?, row.get(1)?)))?;
            rows.collect::<rusqlite::Result<_>>()?
        };
        for (project, count) in over {
            // The recorded first (`by = flottille` is 1), the oldest first.
            let gone = transaction.execute(
                "DELETE FROM memory_entries WHERE n IN (SELECT n FROM memory_entries \
                 WHERE project = ?1 AND pinned = 0 \
                 ORDER BY memory_entries.by = ?2 DESC, at, n LIMIT ?3)",
                params![project, FLOTTILLE, count - cap],
            )?;
            cut.entry(project).or_default().1 += gone as u64;
        }
        let mut events = Vec::new();
        for (project, (aged, over_cap)) in cut {
            events.push(append_event(
                &transaction,
                "memory.cut",
                json!({"project": project, "aged": aged, "over_cap": over_cap}),
            )?);
        }
        transaction.commit()?;
        Ok(events)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::memory::Source;

    fn memo(project: Option<&str>, title: &str) -> UserWritten {
        UserWritten {
            project: project.map(str::to_owned),
            kind: "memo".into(),
            at: 1_000,
            title: title.into(),
            fields: json!({}),
            sources: vec![Source::new("ticket", "#3")],
            ..UserWritten::default()
        }
    }

    #[test]
    fn a_move_to_the_other_scope_and_back_leads_every_old_id_to_the_entry() {
        let mut store = Store::open_in_memory().unwrap();
        let (entry, _) = store.user_write_memory(&memo(Some("web"), "x")).unwrap();
        let (global, event) = store.move_memory(&entry.id, None).unwrap();
        assert!(global.id.starts_with("G-"));
        assert_eq!(global.sources, []);
        assert_eq!(event.data["to"], json!(global.id));
        let (back, _) = store.move_memory(&global.id, Some("api")).unwrap();
        assert_eq!(back.id, entry.id, "its project id is its number again");
        assert_eq!(
            store.memory_moved_to(&global.id).unwrap(),
            Some(back.id.clone())
        );
        assert_eq!(store.memory_moved_to(&entry.id).unwrap(), None);
        store.remove_memory(&back.id).unwrap();
        assert_eq!(store.memory_moved_to(&global.id).unwrap(), None);
    }

    #[test]
    fn a_recorded_entry_is_refused_an_edit() {
        let mut store = Store::open_in_memory().unwrap();
        let (entry, _) = store
            .record_memory(&crate::memory::Recorded {
                project: "web".into(),
                kind: "session".into(),
                key: "session:a".into(),
                at: 1,
                title: "started".into(),
                ..Default::default()
            })
            .unwrap()
            .unwrap();
        let refused = store.edit_memory(&entry.id, &Edit::default()).unwrap_err();
        assert!(refused.to_string().contains("recorded"), "{refused}");
    }
}
