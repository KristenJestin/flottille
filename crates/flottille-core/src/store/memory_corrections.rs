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

/// Why a global entry holding these texts is refused, if it is: the clean check, run in the
/// transaction that writes.
pub type Clean<'a> = &'a dyn Fn(&[&str]) -> Option<String>;

/// The texts of an entry the clean check reads: its title, body and fields.
fn texts_of<'a>(title: &'a str, body: &'a str, fields: &'a Value) -> Vec<&'a str> {
    let mut texts = vec![title, body];
    texts.extend(
        fields
            .as_object()
            .into_iter()
            .flatten()
            .filter_map(|(_, v)| v.as_str()),
    );
    texts
}

fn clean(check: Clean, texts: &[&str]) -> Result<()> {
    match check(texts) {
        Some(why) => Err(Error::Refused(why)),
        None => Ok(()),
    }
}

/// The entries `n` replaces, read before its `replaces` links go.
fn replaced_by(connection: &Connection, n: i64) -> Result<Vec<i64>> {
    let mut statement = connection.prepare_cached(
        "SELECT to_entry FROM memory_links WHERE from_entry = ?1 AND kind = 'replaces'",
    )?;
    let rows = statement.query_map([n], |row| row.get(0))?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// Each of `olds` that nothing replaces any more is `current` again, with its `memory.changed`
/// `current`.
fn back_to_current(connection: &Connection, olds: &[i64]) -> Result<Vec<Event>> {
    let mut events = Vec::new();
    for old in olds {
        let orphan = connection.execute(
            "UPDATE memory_entries SET state = 'current', updated_at = ?2 WHERE n = ?1 \
             AND state = 'replaced' AND NOT EXISTS (SELECT 1 FROM memory_links \
                 WHERE to_entry = ?1 AND kind = 'replaces')",
            params![old, now_ms()],
        )?;
        if orphan > 0 {
            let entry = entry_of(connection, *old)?;
            events.push(append_event(
                connection,
                "memory.changed",
                changed(&entry, "current"),
            )?);
        }
    }
    Ok(events)
}

fn changed(entry: &Entry, change: &str) -> Value {
    json!({"id": entry.id, "project": entry.project, "bot": entry.bot, "scope": entry.scope(),
        "change": change})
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
        let local = written.project.is_some() || written.bot.is_some();
        let id = match local {
            true => "M-new".to_owned(),
            false => fresh_global_id(&transaction)?,
        };
        let n: i64 = transaction.query_row(
            "INSERT INTO memory_entries (id, project, type, at, written_at, updated_at, by, \
             title, body, fields, bot) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?5, '\"user\"', ?6, ?7, ?8, ?9) RETURNING n",
            params![
                id,
                written.project,
                written.kind,
                written.at,
                now,
                written.title,
                written.body,
                written.fields.to_string(),
                written.bot
            ],
            |row| row.get(0),
        )?;
        if local {
            transaction.execute("UPDATE memory_entries SET id = 'M-' || n WHERE n = ?1", [n])?;
        }
        add_sources(&transaction, n, &written.sources)?;
        let mut events = Vec::new();
        let entry = entry_of(&transaction, n)?;
        events.push(append_event(
            &transaction,
            "memory.written",
            json!({"id": entry.id, "project": entry.project, "bot": entry.bot,
                "scope": entry.scope(), "type": entry.kind, "by": entry.by}),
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
    /// A global entry's new text passes `check` first.
    pub fn edit_memory(&mut self, id: &str, edit: &Edit, check: Clean) -> Result<(Entry, Event)> {
        let transaction = self.connection.transaction()?;
        let (n, before) = existing(&transaction, id)?;
        not_recorded(&before, "edited")?;
        if before.global() {
            clean(
                check,
                &texts_of(
                    edit.title.as_ref().unwrap_or(&before.title),
                    edit.body.as_ref().unwrap_or(&before.body),
                    edit.fields.as_ref().unwrap_or(&before.fields),
                ),
            )?;
        }
        // `edited`: the user replaced this text, which the digest reads (`memory_rewritten`).
        transaction.execute(
            "INSERT INTO memory_revisions (entry, at, by, title, body, fields) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![
                n,
                before.updated_at,
                serde_json::to_string(
                    &json!({"by": before.by, "noted_by": before.noted_by, "edited": true})
                )?,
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

    /// Moves the entry `id` to `project`, or to the global scope (`None`), where it passes
    /// `check` first. It leaves what was its old place's: its sources, files, commits, links and
    /// revisions, and of each note all but its agent's role and time; an entry it replaced that
    /// nothing else replaces is current again. To the other scope it takes a new id, and the old
    /// one leads to it (`memory_moved_to`). With its `memory.changed` `moved`, `to` its id now.
    pub fn move_memory(
        &mut self,
        id: &str,
        project: Option<&str>,
        bot: Option<&str>,
        check: Clean,
    ) -> Result<(Entry, Vec<Event>)> {
        let transaction = self.connection.transaction()?;
        let (n, before) = existing(&transaction, id)?;
        not_recorded(&before, "moved")?;
        if project.is_none() && bot.is_none() {
            clean(
                check,
                &texts_of(&before.title, &before.body, &before.fields),
            )?;
        }
        let olds = replaced_by(&transaction, n)?;
        // A project's entry and a bot's are `M-<n>`, a global one `G-…`.
        let numbered =
            |project: Option<&str>, bot: Option<&str>| project.is_some() || bot.is_some();
        let new_id = match (
            numbered(before.project.as_deref(), before.bot.as_deref()),
            numbered(project, bot),
        ) {
            (_, false) => fresh_global_id(&transaction)?,
            (false, true) => format!("M-{n}"),
            (true, true) => before.id.clone(),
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
            "UPDATE memory_entries SET id = ?2, project = ?3, bot = ?5, files = '{}', \
             commits = '{}', updated_at = ?4 WHERE n = ?1",
            params![n, new_id, project, now_ms(), bot],
        )?;
        {
            // Another place reads nothing of the old one: of each note, its agent's role and its
            // time, as the writer's own global entries keep; the texts it had were the place's.
            let noted_by: Vec<Value> = before
                .noted_by
                .as_array()
                .into_iter()
                .flatten()
                .map(|by| match by.get("bot") {
                    Some(bot) => json!({"role": by["role"], "at": by["at"], "bot": bot}),
                    None => json!({"role": by["role"], "at": by["at"]}),
                })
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
        let mut events = vec![append_event(&transaction, "memory.changed", data)?];
        events.extend(back_to_current(&transaction, &olds)?);
        transaction.commit()?;
        Ok((entry, events))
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

    /// Removes the entry `id`: a deletion, its revisions, links, sources and words with it; an
    /// entry it replaced that nothing else replaces is current again. With its `memory.changed`
    /// `removed`.
    pub fn remove_memory(&mut self, id: &str) -> Result<Vec<Event>> {
        let transaction = self.connection.transaction()?;
        let (n, before) = existing(&transaction, id)?;
        let olds = replaced_by(&transaction, n)?;
        transaction.execute("DELETE FROM memory_entries WHERE n = ?1", [n])?;
        let mut events = vec![append_event(
            &transaction,
            "memory.changed",
            changed(&before, "removed"),
        )?];
        events.extend(back_to_current(&transaction, &olds)?);
        transaction.commit()?;
        Ok(events)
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

    /// How many entries of the type `name` there are of a project, and global.
    pub fn memory_type_entries(&self, name: &str) -> Result<(u64, u64)> {
        Ok(self.connection.query_row(
            "SELECT count(project), count(*) - count(project) FROM memory_entries WHERE type = ?1",
            [name],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )?)
    }

    /// The projects that have entries.
    pub fn memory_projects(&self) -> Result<Vec<String>> {
        let mut statement = self.connection.prepare(
            "SELECT DISTINCT project FROM memory_entries WHERE project IS NOT NULL ORDER BY 1",
        )?;
        let rows = statement.query_map([], |row| row.get(0))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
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

    /// The cut (`docs/memory.md`, "On disk") of the projects `projects`, those where the memory
    /// is on: a project's written entries older than `written_days` go when it is set, then its
    /// recorded ones older than `recorded_days`, unless pinned, linked to another entry, or, for a
    /// recorded one, named as a source by an entry written (its session, pull request, ticket or
    /// request); then, above `cap` entries in a project, the oldest recorded go first, then the
    /// oldest written, never a pinned one, one another entry links to, nor one that replaces
    /// another. Each bot's own memory (`docs/memory.md`, "A bot's memory") is bounded so too, by
    /// the same days, above `BOT_ENTRIES` entries of a bot. One `memory.cut` per project or bot
    /// that lost any, saying how many went and why. The global entries are the hub's to bound.
    pub fn cut_memory(
        &mut self,
        projects: &[String],
        recorded_days: u64,
        written_days: Option<u64>,
        cap: u64,
    ) -> Result<Vec<Event>> {
        let transaction = self.connection.transaction()?;
        let now = now_ms();
        let on = serde_json::to_string(projects)?;
        // Keyed by owner: a project, or a bot's own memory.
        let mut cut: BTreeMap<Owner, (u64, u64)> = BTreeMap::new();
        let mut aged = |recorded: bool, days: u64| -> Result<()> {
            let mut statement = transaction.prepare_cached(
                "DELETE FROM memory_entries AS e \
                 WHERE (e.project IN (SELECT value FROM json_each(?4)) \
                     OR e.project IS NULL AND e.bot IS NOT NULL) \
                 AND (e.by = ?1) = ?2 AND e.pinned = 0 AND e.at < ?3 \
                 AND NOT EXISTS (SELECT 1 FROM memory_links l \
                     WHERE l.from_entry = e.n OR l.to_entry = e.n) \
                 AND NOT EXISTS (SELECT 1 FROM memory_sources r \
                     JOIN memory_sources k ON k.kind = r.kind AND k.value = r.value \
                     JOIN memory_entries w ON w.n = k.entry \
                     WHERE r.entry = e.n AND w.n != e.n AND w.by != ?1 \
                     AND w.project IS e.project AND w.bot IS e.bot \
                     AND r.kind IN ('session', 'pull', 'ticket', 'request')) \
                 RETURNING project, bot",
            )?;
            let before = now.saturating_sub(days.saturating_mul(DAY));
            let rows = statement.query_map(params![FLOTTILLE, recorded, before, on], owner)?;
            for owner in rows {
                cut.entry(owner?).or_default().0 += 1;
            }
            Ok(())
        };
        // The written first: one that goes holds no recorded entry back.
        if let Some(days) = written_days {
            aged(false, days)?;
        }
        aged(true, recorded_days)?;
        let over: Vec<(Owner, u64, u64)> = {
            let mut statement = transaction.prepare(
                "SELECT project, NULL, count(*), ?1 FROM memory_entries \
                 WHERE project IN (SELECT value FROM json_each(?2)) \
                 GROUP BY project HAVING count(*) > ?1 \
                 UNION ALL \
                 SELECT NULL, bot, count(*), ?3 FROM memory_entries \
                 WHERE project IS NULL AND bot IS NOT NULL \
                 GROUP BY bot HAVING count(*) > ?3",
            )?;
            let rows = statement.query_map(params![cap, on, BOT_ENTRIES], |row| {
                Ok((owner(row)?, row.get(2)?, row.get(3)?))
            })?;
            rows.collect::<rusqlite::Result<_>>()?
        };
        for ((project, bot), count, cap) in over {
            // The recorded first (`by = flottille` is 1), the oldest first.
            let gone = transaction.execute(
                "DELETE FROM memory_entries WHERE n IN (SELECT e.n FROM memory_entries e \
                 WHERE e.project IS ?1 AND e.bot IS ?4 AND e.pinned = 0 \
                 AND NOT EXISTS (SELECT 1 FROM memory_links l WHERE l.to_entry = e.n \
                     OR (l.from_entry = e.n AND l.kind = 'replaces')) \
                 ORDER BY e.by = ?2 DESC, e.at, e.n LIMIT ?3)",
                params![project, FLOTTILLE, count - cap, bot],
            )?;
            cut.entry((project, bot)).or_default().1 += gone as u64;
        }
        let mut events = Vec::new();
        for ((project, bot), (aged, over_cap)) in cut {
            let data = match bot {
                Some(bot) => json!({"bot": bot, "aged": aged, "over_cap": over_cap}),
                None => json!({"project": project, "aged": aged, "over_cap": over_cap}),
            };
            events.push(append_event(&transaction, "memory.cut", data)?);
        }
        transaction.commit()?;
        Ok(events)
    }
}

/// The entries a bot's own memory keeps at most, as the hub keeps of the global ones
/// (`docs/memory.md`, "On disk").
pub const BOT_ENTRIES: u64 = 1_000;

/// Whose entries they are: a project's, or a bot's own (`None`, the bot's id).
type Owner = (Option<String>, Option<String>);

fn owner(row: &rusqlite::Row) -> rusqlite::Result<Owner> {
    Ok((row.get(0)?, row.get(1)?))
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
        let pass = |_: &[&str]| None;
        let (global, events) = store.move_memory(&entry.id, None, None, &pass).unwrap();
        assert!(global.id.starts_with("G-"));
        assert_eq!(global.sources, []);
        assert_eq!(events[0].data["to"], json!(global.id));
        let (back, _) = store
            .move_memory(&global.id, Some("api"), None, &pass)
            .unwrap();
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
        let refused = store
            .edit_memory(&entry.id, &Edit::default(), &|_: &[&str]| None)
            .unwrap_err();
        assert!(refused.to_string().contains("recorded"), "{refused}");
    }
}
