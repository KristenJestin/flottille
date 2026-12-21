//! The user's global memory as it travels through the hub (`docs/memory.md`, "Machines and the
//! hub"): each global entry and each type of the global scope as plain JSON, which the daemon signs
//! as its author and seals for every machine; what this machine knows the hub holds of each, the
//! removals made here and not given yet, the copies waiting for their type, the changes the hub
//! refused; and a copy of another machine taken, or a removal applied. A project's entry, and a
//! type of the project scope, are never one of them.

use rusqlite::{Connection, OptionalExtension, params};
use serde_json::{Value, json};

use super::{ENTRY, entry_of, entry_row, json_of, link, number_of};
use crate::memory::Entry;
use crate::protocol::Event;
use crate::store::{Store, append_event};
use crate::{Error, Result};

/// A copy waiting for its type: id, the copy as its author signed it, the machines it was sealed
/// for, since when it waits.
pub type Waiting = (String, String, Vec<String>, u64);

/// What a refusal of a copy whose type is not one of the global scope here says: it waits.
pub const WAITS_FOR_ITS_TYPE: &str = "waits for its type";

/// The prefix of a global type's id, as the hub keeps it: `type.decision`.
pub const TYPE_PREFIX: &str = "type.";

/// What this machine knows of the hub's copy of a global entry or type: the one it gave or took
/// last.
#[derive(Clone, Debug, PartialEq)]
pub struct HubCopy {
    /// `G-7Q2MXK4D`, or `type.<name>`.
    pub id: String,
    /// The time of that copy, in milliseconds.
    pub at: u64,
    /// What it held, as [`Store::global_memory`] gives it.
    pub plain: Value,
    /// The copy as its author signed it (`flottille_link::Authored`, JSON), kept whole so that it
    /// is sealed again as it is, and that author (a hex key).
    pub authored: String,
    pub author: String,
    /// The machines it was sealed for (hex keys).
    pub sealed_for: Vec<String>,
    /// Whether the hub holds it: false once a hub of another epoch is met.
    pub at_hub: bool,
}

/// One global entry or type of this machine, as it travels.
#[derive(Clone, Debug, PartialEq)]
pub struct Global {
    pub id: String,
    /// When it last changed here, in milliseconds (none for a type of before its time was kept).
    pub updated_at: Option<u64>,
    pub plain: Value,
}

/// The fields of a global entry that travel: its id, its time and its sources stay out (a global
/// entry has none), and its links are those it makes to other global entries.
pub fn global_plain(entry: &Entry) -> Value {
    let mut links: Vec<(String, String)> = entry
        .links
        .iter()
        .filter(|link| link.way == "to")
        .map(|link| (link.kind.clone(), link.entry.clone()))
        .collect();
    links.sort();
    json!({
        "type": entry.kind,
        "at": entry.at,
        "written_at": entry.written_at,
        "by": entry.by,
        "noted_by": entry.noted_by,
        "title": entry.title,
        "body": entry.body,
        "fields": entry.fields,
        "state": entry.state,
        "corrected": entry.corrected,
        "outside": entry.outside,
        "pinned": entry.pinned,
        "links": links.into_iter()
            .map(|(kind, entry)| json!({"kind": kind, "entry": entry}))
            .collect::<Vec<_>>(),
    })
}

/// A global entry the memory writer is about to file, as it would travel: what the hub's limit is
/// weighed against before anything is written.
pub fn written_plain(written: &crate::memory::Written) -> Value {
    let mut related = written.related.clone();
    related.sort();
    json!({
        "type": written.kind,
        "at": written.at,
        "written_at": written.at,
        "by": "writer",
        "noted_by": written.noted_by,
        "title": written.title,
        "body": written.body,
        "fields": written.fields,
        "state": "current",
        "corrected": false,
        "outside": written.outside,
        "pinned": false,
        "links": related.into_iter()
            .map(|entry| json!({"kind": "related", "entry": entry}))
            .collect::<Vec<_>>(),
    })
}

fn text(plain: &Value, field: &str) -> Result<String> {
    plain[field]
        .as_str()
        .map(str::to_owned)
        .ok_or_else(|| Error::Refused(format!("a copy of the memory has no {field}")))
}

fn strings(text: String) -> Vec<String> {
    serde_json::from_str(&text).unwrap_or_default()
}

fn copy_row(row: &rusqlite::Row) -> rusqlite::Result<HubCopy> {
    Ok(HubCopy {
        id: row.get(0)?,
        at: row.get(1)?,
        plain: json_of(row.get(2)?),
        authored: row.get(3)?,
        author: row.get(4)?,
        sealed_for: strings(row.get(5)?),
        at_hub: row.get(6)?,
    })
}

fn set_copy(connection: &Connection, copy: &HubCopy) -> Result<()> {
    connection.execute(
        "INSERT INTO memory_hub (id, at, plain, authored, author, sealed_for, at_hub) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7) \
         ON CONFLICT (id) DO UPDATE SET at = ?2, plain = ?3, authored = ?4, author = ?5, \
         sealed_for = ?6, at_hub = ?7",
        params![
            copy.id,
            copy.at,
            copy.plain.to_string(),
            copy.authored,
            copy.author,
            serde_json::to_string(&copy.sealed_for)?,
            copy.at_hub
        ],
    )?;
    Ok(())
}

/// What this machine keeps of `id` beside the hub's copy, cleared once a copy or a removal of it
/// is taken: the copy waiting for its type, the change refused.
fn settled(connection: &Connection, id: &str) -> Result<()> {
    for table in ["memory_hub_waiting", "memory_hub_refused"] {
        connection.execute(&format!("DELETE FROM {table} WHERE id = ?1"), [id])?;
    }
    Ok(())
}

impl Store {
    /// The hub's mark this machine was last sent the memory up to, with its epoch.
    pub fn memory_hub_mark(&self) -> Result<Option<(String, u64)>> {
        Ok(self
            .connection
            .query_row(
                "SELECT epoch, mark FROM memory_hub_mark WHERE id = 1",
                [],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()?)
    }

    pub fn set_memory_hub_mark(&self, epoch: &str, mark: u64) -> Result<()> {
        self.connection.execute(
            "INSERT INTO memory_hub_mark (id, epoch, mark) VALUES (1, ?1, ?2) \
             ON CONFLICT (id) DO UPDATE SET epoch = ?1, mark = ?2",
            params![epoch, mark],
        )?;
        Ok(())
    }

    /// A hub of another epoch (another hub, or this one reset) holds none of what this machine
    /// gave: each copy is given it again, as its author signed it, and so is each removal; what
    /// the hub before refused is tried again.
    pub fn memory_hub_new_epoch(&self) -> Result<()> {
        self.connection.execute_batch(
            "UPDATE memory_hub SET at_hub = 0; UPDATE memory_hub_removed SET given = 0; \
                 DELETE FROM memory_hub_refused;",
        )?;
        Ok(())
    }

    /// What this machine knows the hub holds, by id.
    pub fn memory_hub_copies(&self) -> Result<Vec<HubCopy>> {
        let mut statement = self.connection.prepare(
            "SELECT id, at, plain, authored, author, sealed_for, at_hub FROM memory_hub ORDER BY id",
        )?;
        let rows = statement.query_map([], copy_row)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn set_memory_hub_copy(&self, copy: &HubCopy) -> Result<()> {
        set_copy(&self.connection, copy)?;
        self.connection
            .execute("DELETE FROM memory_hub_refused WHERE id = ?1", [&copy.id])?;
        Ok(())
    }

    /// The global entries removed here that the hub held, each with when it was removed and
    /// whether the hub took the removal.
    pub fn memory_hub_removals(&self) -> Result<Vec<(String, u64, bool)>> {
        let mut statement = self
            .connection
            .prepare("SELECT id, at, given FROM memory_hub_removed ORDER BY id")?;
        let rows = statement.query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// The removal of `id` taken by the hub: kept (a hub of another epoch is given it again), what
    /// the hub held of it gone.
    pub fn memory_hub_removal_given(&self, id: &str) -> Result<()> {
        self.connection.execute(
            "UPDATE memory_hub_removed SET given = 1 WHERE id = ?1",
            [id],
        )?;
        self.connection
            .execute("DELETE FROM memory_hub WHERE id = ?1", [id])?;
        settled(&self.connection, id)
    }

    /// The removals made before `before` (a year ago, as the hub keeps a tombstone) forgotten.
    pub fn expire_memory_hub_removals(&self, before: u64) -> Result<()> {
        self.connection
            .execute("DELETE FROM memory_hub_removed WHERE at < ?1", [before])?;
        Ok(())
    }

    /// The copies waiting for their type: id, the copy as its author signed it, the machines it
    /// was sealed for, since when it waits.
    pub fn memory_hub_waiting(&self) -> Result<Vec<Waiting>> {
        let mut statement = self.connection.prepare(
            "SELECT id, authored, sealed_for, since FROM memory_hub_waiting ORDER BY rowid",
        )?;
        let rows = statement.query_map([], |row| {
            Ok((row.get(0)?, row.get(1)?, strings(row.get(2)?), row.get(3)?))
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// `id` waits for its type, since `since` unless it waited already.
    pub fn set_memory_hub_waiting(
        &self,
        id: &str,
        authored: &str,
        sealed_for: &[String],
        since: u64,
    ) -> Result<()> {
        self.connection.execute(
            "INSERT INTO memory_hub_waiting (id, authored, sealed_for, since) \
             VALUES (?1, ?2, ?3, ?4) \
             ON CONFLICT (id) DO UPDATE SET authored = ?2, sealed_for = ?3",
            params![id, authored, serde_json::to_string(sealed_for)?, since],
        )?;
        Ok(())
    }

    pub fn drop_memory_hub_waiting(&self, id: &str) -> Result<()> {
        self.connection
            .execute("DELETE FROM memory_hub_waiting WHERE id = ?1", [id])?;
        Ok(())
    }

    /// The change of each id the hub refused or this machine held back: its time.
    pub fn memory_hub_refused(&self) -> Result<Vec<(String, u64)>> {
        let mut statement = self
            .connection
            .prepare("SELECT id, at FROM memory_hub_refused ORDER BY id")?;
        let rows = statement.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// What was not given the hub, with why: the id, the time of the change, the sentence.
    pub fn memory_hub_refused_why(&self) -> Result<Vec<(String, u64, String)>> {
        let mut statement = self
            .connection
            .prepare("SELECT id, at, why FROM memory_hub_refused ORDER BY id")?;
        let rows = statement.query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn set_memory_hub_refused(&self, id: &str, at: u64, why: &str) -> Result<()> {
        self.connection.execute(
            "INSERT OR REPLACE INTO memory_hub_refused (id, at, why) VALUES (?1, ?2, ?3)",
            params![id, at, why],
        )?;
        Ok(())
    }

    /// This machine's types of the global scope but the built-in ones (every machine has those),
    /// then its global entries, each as it travels: a type before the entries of it.
    pub fn global_memory(&self) -> Result<Vec<Global>> {
        let mut global = Vec::new();
        let mut types = self.connection.prepare(
            "SELECT name, use_when, writers, scopes, fields, made_by, retired, changed_at \
             FROM memory_types WHERE scopes != 'project' AND made_by != 'built-in' ORDER BY rowid",
        )?;
        let rows = types.query_map([], |row| {
            Ok(Global {
                id: format!("{TYPE_PREFIX}{}", row.get::<_, String>(0)?),
                updated_at: row.get(7)?,
                plain: json!({
                    "when": row.get::<_, String>(1)?,
                    "writers": row.get::<_, String>(2)?,
                    "scopes": row.get::<_, String>(3)?,
                    "fields": json_of(row.get(4)?),
                    "by": row.get::<_, String>(5)?,
                    "retired": row.get::<_, bool>(6)?,
                }),
            })
        })?;
        global.extend(rows.collect::<rusqlite::Result<Vec<_>>>()?);
        let mut statement = self.connection.prepare(&format!(
            "SELECT {ENTRY} FROM memory_entries e WHERE e.project IS NULL AND e.bot IS NULL \
             ORDER BY e.n"
        ))?;
        let entries = statement
            .query_map([], entry_row)?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        for entry in entries {
            let entry = super::completed(&self.connection, entry)?;
            global.push(Global {
                id: entry.id.clone(),
                updated_at: Some(entry.updated_at),
                plain: global_plain(&entry),
            });
        }
        Ok(global)
    }

    /// Another machine's copy taken: the global entry or type `copy.id` made or rewritten as
    /// `copy.plain` says, at `copy.at`, and `copy` kept as what the hub holds, in one transaction
    /// with its events (none when nothing changed). An entry's text it replaces is kept as a
    /// revision; its links are made to the global entries this machine has. What was kept of the
    /// id beside (a removal made here, a copy waiting) goes. Refused when the entry's type is not
    /// known here, or the type is a built-in one or one of the project scope here.
    pub fn take_global_memory(&mut self, copy: &HubCopy) -> Result<Vec<Event>> {
        let transaction = self.connection.transaction()?;
        let mut events = Vec::new();
        let plain = &copy.plain;
        if let Some(name) = copy.id.strip_prefix(TYPE_PREFIX) {
            let before: Option<(String, String)> = transaction
                .query_row(
                    "SELECT made_by, scopes FROM memory_types WHERE name = ?1",
                    [name],
                    |row| Ok((row.get(0)?, row.get(1)?)),
                )
                .optional()?;
            match &before {
                Some((by, _)) if by == "built-in" => {
                    return Err(Error::Refused(format!("{name} is a built-in type here")));
                }
                Some((_, scopes)) if scopes == "project" => {
                    return Err(Error::Refused(format!(
                        "{name} is a type of the project scope here"
                    )));
                }
                _ => {}
            }
            let changed = transaction.execute(
                "INSERT INTO memory_types (name, use_when, writers, scopes, fields, made_by, \
                 retired, changed_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8) \
                 ON CONFLICT (name) DO UPDATE SET use_when = ?2, writers = ?3, scopes = ?4, \
                 fields = ?5, made_by = ?6, retired = ?7, changed_at = ?8 \
                 WHERE (use_when, writers, scopes, fields, made_by, retired) \
                 <> (?2, ?3, ?4, ?5, ?6, ?7)",
                params![
                    name,
                    text(plain, "when")?,
                    text(plain, "writers")?,
                    text(plain, "scopes")?,
                    plain["fields"].to_string(),
                    text(plain, "by")?,
                    plain["retired"] == true,
                    copy.at
                ],
            )?;
            if changed > 0 {
                let change = match before {
                    None => "defined",
                    Some(_) => "edited",
                };
                events.push(append_event(
                    &transaction,
                    "memory.type_changed",
                    json!({"name": name, "change": change}),
                )?);
            }
        } else {
            let kind = text(plain, "type")?;
            let scopes: Option<String> = transaction
                .query_row(
                    "SELECT scopes FROM memory_types WHERE name = ?1",
                    [&kind],
                    |row| row.get(0),
                )
                .optional()?;
            match scopes.as_deref() {
                None => {
                    return Err(Error::Refused(format!(
                        "{} {WAITS_FOR_ITS_TYPE}: {kind} is not known here yet",
                        copy.id
                    )));
                }
                Some("project") => {
                    return Err(Error::Refused(format!(
                        "{} {WAITS_FOR_ITS_TYPE}: {kind} is of the project scope here",
                        copy.id
                    )));
                }
                Some(_) => {}
            }
            let (title, body) = (
                text(plain, "title")?,
                plain["body"].as_str().unwrap_or_default(),
            );
            let (by, noted_by) = (plain["by"].to_string(), plain["noted_by"].to_string());
            let (fields, outside) = (plain["fields"].to_string(), plain["outside"].to_string());
            let state = text(plain, "state")?;
            let at = plain["at"].as_u64().unwrap_or(copy.at);
            let written_at = plain["written_at"].as_u64().unwrap_or(copy.at);
            let (corrected, pinned) = (plain["corrected"] == true, plain["pinned"] == true);
            let values = params![
                copy.id, kind, at, written_at, copy.at, by, noted_by, title, body, fields, state,
                corrected, outside, pinned,
            ];
            let n = match number_of(&transaction, &copy.id)? {
                Some(n) => {
                    let before = entry_of(&transaction, n)?;
                    if before.project.is_some() {
                        return Err(Error::Refused(format!("{} is a project's", copy.id)));
                    }
                    if global_plain(&before) != *plain || before.updated_at != copy.at {
                        if before.title != title
                            || before.body != body
                            || before.fields != plain["fields"]
                        {
                            transaction.execute(
                                "INSERT INTO memory_revisions (entry, at, by, title, body, \
                                 fields) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                                params![
                                    n,
                                    before.updated_at,
                                    json!({"by": before.by, "noted_by": before.noted_by})
                                        .to_string(),
                                    before.title,
                                    before.body,
                                    before.fields.to_string()
                                ],
                            )?;
                        }
                        transaction.execute(
                            "UPDATE memory_entries SET type = ?2, at = ?3, written_at = ?4, \
                             updated_at = ?5, by = ?6, noted_by = ?7, title = ?8, body = ?9, \
                             fields = ?10, state = ?11, corrected = ?12, outside = ?13, \
                             pinned = ?14 WHERE id = ?1",
                            values,
                        )?;
                        events.push(append_event(
                            &transaction,
                            "memory.changed",
                            json!({"id": copy.id, "project": null, "scope": "global",
                                "change": "updated"}),
                        )?);
                    }
                    n
                }
                None => {
                    let n = transaction.query_row(
                        "INSERT INTO memory_entries (id, project, type, at, written_at, \
                         updated_at, by, noted_by, title, body, fields, state, corrected, \
                         outside, pinned) \
                         VALUES (?1, NULL, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, \
                         ?14) RETURNING n",
                        values,
                        |row| row.get(0),
                    )?;
                    events.push(append_event(
                        &transaction,
                        "memory.written",
                        json!({"id": copy.id, "project": null, "scope": "global",
                            "type": kind, "by": plain["by"]}),
                    )?);
                    n
                }
            };
            transaction.execute("DELETE FROM memory_links WHERE from_entry = ?1", [n])?;
            links_of(&transaction, n, plain)?;
        }
        set_copy(&transaction, copy)?;
        settled(&transaction, &copy.id)?;
        // Later than a removal made here: the removal lost.
        transaction.execute("DELETE FROM memory_hub_removed WHERE id = ?1", [&copy.id])?;
        transaction.commit()?;
        Ok(events)
    }

    /// The links each global entry's copy makes, made where the entry they name has come since:
    /// a link to an entry of a later page is not lost.
    pub fn relink_global_memory(&mut self) -> Result<()> {
        let transaction = self.connection.transaction()?;
        let held: Vec<(String, String)> = {
            let mut statement =
                transaction.prepare("SELECT id, plain FROM memory_hub WHERE id GLOB 'G-*'")?;
            statement
                .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
                .collect::<rusqlite::Result<_>>()?
        };
        for (id, plain) in held {
            let plain = json_of(plain);
            if plain["links"].as_array().is_none_or(Vec::is_empty) {
                continue;
            }
            if let Some(n) = global_number(&transaction, &id)? {
                links_of(&transaction, n, &plain)?;
            }
        }
        transaction.commit()?;
        Ok(())
    }

    /// The global entry or type `id` removed, as another machine removed it (or as this machine
    /// drops it), and what was kept of it beside forgotten, with its event. A type some entry still
    /// has is retired instead; a type of the project scope here is left.
    pub fn forget_global_memory(&mut self, id: &str) -> Result<Vec<Event>> {
        let transaction = self.connection.transaction()?;
        let mut events = Vec::new();
        transaction.execute("DELETE FROM memory_hub WHERE id = ?1", [id])?;
        if let Some(name) = id.strip_prefix(TYPE_PREFIX) {
            let used: bool = transaction.query_row(
                "SELECT EXISTS (SELECT 1 FROM memory_entries WHERE type = ?1)",
                [name],
                |row| row.get(0),
            )?;
            let mine = "name = ?1 AND made_by != 'built-in' AND scopes != 'project'";
            let changed = match used {
                true => transaction.execute(
                    &format!("UPDATE memory_types SET retired = 1 WHERE {mine} AND retired = 0"),
                    [name],
                )?,
                false => transaction
                    .execute(&format!("DELETE FROM memory_types WHERE {mine}"), [name])?,
            };
            if changed > 0 {
                events.push(append_event(
                    &transaction,
                    "memory.type_changed",
                    json!({"name": name, "change": "retired"}),
                )?);
            }
        } else if transaction.execute(
            "DELETE FROM memory_entries WHERE id = ?1 AND project IS NULL",
            [id],
        )? > 0
        {
            events.push(append_event(
                &transaction,
                "memory.changed",
                json!({"id": id, "project": null, "scope": "global", "change": "removed"}),
            )?);
        }
        // Removed from elsewhere: nothing to give. A removal of this machine's the hub took stays
        // kept for its year.
        settled(&transaction, id)?;
        transaction.execute(
            "DELETE FROM memory_hub_removed WHERE id = ?1 AND given = 0",
            [id],
        )?;
        transaction.commit()?;
        Ok(events)
    }
}

fn global_number(connection: &Connection, id: &str) -> Result<Option<i64>> {
    Ok(connection
        .query_row(
            "SELECT n FROM memory_entries WHERE id = ?1 AND project IS NULL",
            [id],
            |row| row.get(0),
        )
        .optional()?)
}

/// The links `plain` makes from the entry `n`, to the global entries that are here.
fn links_of(connection: &Connection, n: i64, plain: &Value) -> Result<()> {
    for made in plain["links"].as_array().into_iter().flatten() {
        let (Some(kind), Some(to)) = (made["kind"].as_str(), made["entry"].as_str()) else {
            continue;
        };
        if let Some(other) = global_number(connection, to)?.filter(|other| *other != n) {
            link(connection, n, other, kind)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::memory::Written;

    fn lesson(store: &mut Store, title: &str) -> String {
        let (entry, _) = store
            .write_memory(&Written {
                project: None,
                kind: "lesson".into(),
                at: 5,
                title: title.into(),
                fields: json!({}),
                files: json!({}),
                ..Written::default()
            })
            .unwrap();
        entry.id
    }

    fn copy_of(global: &Global, at: u64) -> HubCopy {
        HubCopy {
            id: global.id.clone(),
            at,
            plain: global.plain.clone(),
            authored: "{}".into(),
            author: "aa".into(),
            sealed_for: vec!["aa".into()],
            at_hub: true,
        }
    }

    #[test]
    fn a_global_entry_taken_on_another_machine_is_the_same_there() {
        let mut here = Store::open_in_memory().unwrap();
        let mut there = Store::open_in_memory().unwrap();
        let first = lesson(&mut here, "Tests run before the push");
        let id = lesson(&mut here, "Commits are squashed at the merge only");
        here.write_memory(&Written {
            project: Some("web".into()),
            kind: "lesson".into(),
            title: "Uploads retry on a fixed backoff".into(),
            fields: json!({}),
            files: json!({}),
            ..Written::default()
        })
        .unwrap();
        let global = here.global_memory().unwrap();
        // The project's entry is none of them.
        assert_eq!(
            global.iter().map(|g| g.id.clone()).collect::<Vec<_>>(),
            vec![first.clone(), id.clone()]
        );

        for one in &global {
            let events = there.take_global_memory(&copy_of(one, 9)).unwrap();
            assert_eq!(events[0].name, "memory.written");
        }

        let taken = there.global_memory().unwrap();
        assert_eq!(
            taken.iter().map(|g| &g.plain).collect::<Vec<_>>(),
            global.iter().map(|g| &g.plain).collect::<Vec<_>>()
        );
        assert_eq!(taken[1].updated_at, Some(9));
        // Taken again, nothing changes.
        assert!(
            there
                .take_global_memory(&copy_of(&global[1], 9))
                .unwrap()
                .is_empty()
        );
        assert_eq!(there.memory_hub_copies().unwrap().len(), 2);
        // Nothing of what was taken is a removal of this machine's.
        assert!(there.memory_hub_removals().unwrap().is_empty());
    }

    #[test]
    fn the_text_a_copy_replaces_is_kept_as_a_revision() {
        let mut store = Store::open_in_memory().unwrap();
        let id = lesson(&mut store, "Commits are squashed at the merge only");
        let mut global = store.global_memory().unwrap().remove(0);
        global.plain["title"] = json!("Commits are squashed by the forge");

        let events = store.take_global_memory(&copy_of(&global, 9)).unwrap();

        assert_eq!(events[0].data["change"], "updated");
        let entry = store.memory_entry(&id).unwrap().unwrap();
        assert_eq!(entry.title, "Commits are squashed by the forge");
        let revisions = store.memory_revisions(&id).unwrap();
        assert_eq!(
            revisions[0]["title"],
            "Commits are squashed at the merge only"
        );
    }

    #[test]
    fn a_global_type_is_listed_before_its_entries_and_an_entry_of_an_unknown_type_is_refused() {
        let mut here = Store::open_in_memory().unwrap();
        let mut there = Store::open_in_memory().unwrap();
        // The entry first here, of a type defined before.
        here.define_memory_type("habit", "A habit of the user's.", "global", &json!([]))
            .unwrap();
        let (entry, _) = here
            .write_memory(&Written {
                kind: "habit".into(),
                title: "Reviews in the morning".into(),
                fields: json!({}),
                files: json!({}),
                ..Written::default()
            })
            .unwrap();
        let global = here.global_memory().unwrap();
        assert_eq!(global[0].id, "type.habit");
        assert!(global[0].updated_at.is_some());
        let taken = global.iter().find(|g| g.id == entry.id).unwrap();

        assert!(there.take_global_memory(&copy_of(taken, 3)).is_err());
        there.take_global_memory(&copy_of(&global[0], 2)).unwrap();
        there.take_global_memory(&copy_of(taken, 3)).unwrap();

        assert_eq!(
            there.memory_entry(&entry.id).unwrap().unwrap().kind,
            "habit"
        );
        assert_eq!(there.global_memory().unwrap()[0].updated_at, Some(2));
    }

    #[test]
    fn a_type_of_the_project_scope_here_is_neither_overwritten_nor_retired() {
        let mut here = Store::open_in_memory().unwrap();
        let mut there = Store::open_in_memory().unwrap();
        here.define_memory_type("habit", "A habit of the user's.", "global", &json!([]))
            .unwrap();
        there
            .define_memory_type("habit", "A habit of this project.", "project", &json!([]))
            .unwrap();
        let global = here.global_memory().unwrap().remove(0);

        assert!(there.take_global_memory(&copy_of(&global, 2)).is_err());
        there.forget_global_memory("type.habit").unwrap();

        let types = there.memory_types().unwrap();
        let kept = types.iter().find(|t| t["name"] == "habit").unwrap();
        assert_eq!(kept["when"], "A habit of this project.");
        assert_eq!(kept["retired"], false);
    }

    #[test]
    fn a_link_to_an_entry_of_a_later_page_is_made_once_it_comes() {
        let mut here = Store::open_in_memory().unwrap();
        let mut there = Store::open_in_memory().unwrap();
        let older = lesson(&mut here, "Tests run before the push");
        let (newer, _) = here
            .write_memory(&Written {
                kind: "lesson".into(),
                title: "Tests run in the hook".into(),
                fields: json!({}),
                files: json!({}),
                related: vec![older.clone()],
                ..Written::default()
            })
            .unwrap();
        let global = here.global_memory().unwrap();
        let (first, second) = (
            global.iter().find(|g| g.id == newer.id).unwrap(),
            global.iter().find(|g| g.id == older).unwrap(),
        );

        // The one that links comes first, alone.
        there.take_global_memory(&copy_of(first, 3)).unwrap();
        there.take_global_memory(&copy_of(second, 4)).unwrap();
        there.relink_global_memory().unwrap();

        let entry = there.memory_entry(&newer.id).unwrap().unwrap();
        assert_eq!(entry.links.len(), 1, "{:?}", entry.links);
        assert_eq!(entry.links[0].entry, older);
    }

    #[test]
    fn a_removal_here_is_kept_with_its_time_and_a_removal_taken_is_not() {
        let mut store = Store::open_in_memory().unwrap();
        let removed = lesson(&mut store, "Commits are squashed at the merge only");
        let taken = lesson(&mut store, "Tests run before the push");
        let global = store.global_memory().unwrap();
        for one in &global {
            store.set_memory_hub_copy(&copy_of(one, 9)).unwrap();
        }

        let before = crate::store::now_ms();
        store
            .connection
            .execute("DELETE FROM memory_entries WHERE id = ?1", [&removed])
            .unwrap();
        let events = store.forget_global_memory(&taken).unwrap();

        assert_eq!(events[0].data["change"], "removed");
        let removals = store.memory_hub_removals().unwrap();
        assert_eq!(removals.len(), 1);
        assert_eq!(removals[0].0, removed);
        assert!(removals[0].1 >= before, "{removals:?}");
        // The hub's copy of the removed one stays known until its removal is given.
        let copies = store.memory_hub_copies().unwrap();
        assert_eq!(copies.len(), 1);
        assert_eq!(copies[0].id, removed);
    }

    #[test]
    fn a_new_epoch_keeps_each_copy_and_each_removal_to_give_again() {
        let mut store = Store::open_in_memory().unwrap();
        let id = lesson(&mut store, "Commits are squashed at the merge only");
        let removed = lesson(&mut store, "Tests run before the push");
        for one in &store.global_memory().unwrap() {
            store.set_memory_hub_copy(&copy_of(one, 9)).unwrap();
        }
        store
            .connection
            .execute("DELETE FROM memory_entries WHERE id = ?1", [&removed])
            .unwrap();

        store.memory_hub_new_epoch().unwrap();

        let copies = store.memory_hub_copies().unwrap();
        assert!(
            copies
                .iter()
                .all(|copy| !copy.at_hub && copy.author == "aa")
        );
        assert!(copies.iter().any(|copy| copy.id == id));
        assert_eq!(store.memory_hub_removals().unwrap()[0].0, removed);
    }

    #[test]
    fn the_types_of_before_are_given_a_time_once() {
        let mut connection = Connection::open_in_memory().unwrap();
        let migrations = crate::store::MIGRATIONS;
        let before = migrations
            .iter()
            .position(|migration| migration.contains("CREATE TABLE memory_hub ("))
            .unwrap();
        let transaction = connection.transaction().unwrap();
        for migration in &migrations[..before] {
            transaction.execute_batch(migration).unwrap();
        }
        transaction
            .pragma_update(None, "user_version", before)
            .unwrap();
        transaction.commit().unwrap();
        connection
            .execute(
                "INSERT INTO memory_types (name, use_when, writers, scopes, made_by) \
                 VALUES ('habit', 'A habit of the user''s.', 'agents', 'global', 'writer')",
                [],
            )
            .unwrap();

        let store = Store::prepare(connection, || {}).unwrap();

        let first = store.global_memory().unwrap();
        assert_eq!(first[0].id, "type.habit");
        assert!(first[0].updated_at.is_some());
        std::thread::sleep(std::time::Duration::from_millis(5));
        assert_eq!(
            store.global_memory().unwrap()[0].updated_at,
            first[0].updated_at
        );
    }

    #[test]
    fn an_entry_whose_type_is_of_the_project_scope_here_waits() {
        let mut here = Store::open_in_memory().unwrap();
        let mut there = Store::open_in_memory().unwrap();
        here.define_memory_type("habit", "A habit of the user's.", "global", &json!([]))
            .unwrap();
        there
            .define_memory_type("habit", "A habit of this project.", "project", &json!([]))
            .unwrap();
        let (entry, _) = here
            .write_memory(&Written {
                kind: "habit".into(),
                title: "Reviews in the morning".into(),
                fields: json!({}),
                files: json!({}),
                ..Written::default()
            })
            .unwrap();
        let global = here.global_memory().unwrap();
        let taken = global.iter().find(|g| g.id == entry.id).unwrap();

        let refused = there.take_global_memory(&copy_of(taken, 3)).unwrap_err();

        assert!(
            refused.to_string().contains(WAITS_FOR_ITS_TYPE),
            "{refused}"
        );
        assert!(there.memory_entry(&entry.id).unwrap().is_none());
    }

    #[test]
    fn a_removal_the_hub_took_is_kept_for_its_year_and_given_again_to_a_new_epoch() {
        let mut store = Store::open_in_memory().unwrap();
        let id = lesson(&mut store, "Commits are squashed at the merge only");
        let global = store.global_memory().unwrap().remove(0);
        store.set_memory_hub_copy(&copy_of(&global, 9)).unwrap();
        store
            .connection
            .execute("DELETE FROM memory_entries WHERE id = ?1", [&id])
            .unwrap();
        let at = store.memory_hub_removals().unwrap()[0].1;

        store.memory_hub_removal_given(&id).unwrap();
        // Its own tombstone coming back from the hub forgets nothing of it.
        store.forget_global_memory(&id).unwrap();
        assert_eq!(
            store.memory_hub_removals().unwrap(),
            vec![(id.clone(), at, true)]
        );
        store.memory_hub_new_epoch().unwrap();
        assert_eq!(
            store.memory_hub_removals().unwrap(),
            vec![(id.clone(), at, false)]
        );

        store.expire_memory_hub_removals(at).unwrap();
        assert_eq!(store.memory_hub_removals().unwrap().len(), 1);
        store.expire_memory_hub_removals(at + 1).unwrap();
        assert!(store.memory_hub_removals().unwrap().is_empty());
    }

    #[test]
    fn a_global_entry_moved_into_a_project_is_a_removal_and_one_never_given_is_none() {
        let mut store = Store::open_in_memory().unwrap();
        let moved = lesson(&mut store, "Commits are squashed at the merge only");
        let kept_here = lesson(&mut store, "Tests run before the push");
        let global = store
            .global_memory()
            .unwrap()
            .into_iter()
            .find(|g| g.id == moved)
            .unwrap();
        store.set_memory_hub_copy(&copy_of(&global, 9)).unwrap();

        store
            .connection
            .execute(
                "UPDATE memory_entries SET project = 'web', id = 'M-' || n WHERE id = ?1",
                [&moved],
            )
            .unwrap();
        store
            .connection
            .execute("DELETE FROM memory_entries WHERE id = ?1", [&kept_here])
            .unwrap();

        let removals = store.memory_hub_removals().unwrap();
        assert_eq!(removals.len(), 1, "{removals:?}");
        assert_eq!(removals[0].0, moved);
    }

    #[test]
    fn a_copy_waits_from_the_first_time_it_came() {
        let store = Store::open_in_memory().unwrap();
        store
            .set_memory_hub_waiting("G-7Q2MXK4D", "{}", &[], 5)
            .unwrap();
        store
            .set_memory_hub_waiting("G-7Q2MXK4D", "{\"x\":1}", &[], 9)
            .unwrap();
        let waiting = store.memory_hub_waiting().unwrap();
        assert_eq!(waiting.len(), 1);
        assert_eq!((waiting[0].1.as_str(), waiting[0].3), ("{\"x\":1}", 5));
    }
}
