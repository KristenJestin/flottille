//! The user's global memory as it travels through the hub (`docs/memory.md`, "Machines and the
//! hub"): each global entry and each type of the global scope as one copy of plain JSON, which the
//! daemon seals for every machine; what this machine knows the hub holds of each; and a copy of
//! another machine taken, or a removal applied. A project's entry is never one of them.

use rusqlite::{OptionalExtension, params};
use serde_json::{Value, json};

use super::{ENTRY, entry_of, entry_row, json_of, link, number_of};
use crate::protocol::Event;
use crate::store::{Store, append_event};
use crate::{Error, Result};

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
    /// The machine that sealed it, and those it was sealed for (hex keys).
    pub sealer: String,
    pub sealed_for: Vec<String>,
}

/// One global entry or type of this machine, as it travels.
#[derive(Clone, Debug, PartialEq)]
pub struct Global {
    pub id: String,
    /// When it last changed here, in milliseconds: none for a type, which keeps no time.
    pub updated_at: Option<u64>,
    pub plain: Value,
}

/// The fields of an entry that travel: its id, its time and its sources stay out (a global entry
/// has none), and its links are those it makes to other global entries.
fn entry_plain(entry: &crate::memory::Entry) -> Value {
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

/// A global entry the memory writer is about to file, as it would travel: what the hub's limit
/// is weighed against before anything is written.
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

    /// Forgets what the hub was known to hold: another hub, or one reset, holds none of it, and
    /// is given it all again.
    pub fn clear_memory_hub(&self) -> Result<()> {
        self.connection
            .execute_batch("DELETE FROM memory_hub; DELETE FROM memory_hub_mark;")?;
        Ok(())
    }

    /// What this machine knows the hub holds, by id.
    pub fn memory_hub_copies(&self) -> Result<Vec<HubCopy>> {
        let mut statement = self
            .connection
            .prepare("SELECT id, at, plain, sealer, sealed_for FROM memory_hub ORDER BY id")?;
        let rows = statement.query_map([], |row| {
            Ok(HubCopy {
                id: row.get(0)?,
                at: row.get(1)?,
                plain: json_of(row.get(2)?),
                sealer: row.get(3)?,
                sealed_for: serde_json::from_str(&row.get::<_, String>(4)?).unwrap_or_default(),
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn set_memory_hub_copy(&self, copy: &HubCopy) -> Result<()> {
        set_copy(&self.connection, copy)
    }

    pub fn drop_memory_hub_copy(&self, id: &str) -> Result<()> {
        self.connection
            .execute("DELETE FROM memory_hub WHERE id = ?1", [id])?;
        Ok(())
    }

    /// This machine's global entries, and its types of the global scope but the built-in ones
    /// (every machine has those), each as it travels.
    pub fn global_memory(&self) -> Result<Vec<Global>> {
        let mut global = Vec::new();
        let mut statement = self.connection.prepare(&format!(
            "SELECT {ENTRY} FROM memory_entries e WHERE e.project IS NULL ORDER BY e.n"
        ))?;
        let entries = statement
            .query_map([], entry_row)?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        for entry in entries {
            let entry = super::completed(&self.connection, entry)?;
            global.push(Global {
                id: entry.id.clone(),
                updated_at: Some(entry.updated_at),
                plain: entry_plain(&entry),
            });
        }
        let mut types = self.connection.prepare(
            "SELECT name, use_when, writers, scopes, fields, made_by, retired FROM memory_types \
             WHERE scopes != 'project' AND made_by != 'built-in' ORDER BY rowid",
        )?;
        let rows = types.query_map([], |row| {
            Ok(Global {
                id: format!("{TYPE_PREFIX}{}", row.get::<_, String>(0)?),
                updated_at: None,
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
        Ok(global)
    }

    /// Another machine's copy taken: the global entry or type `copy.id` made or rewritten as
    /// `copy.plain` says, at `copy.at`, and `copy` kept as what the hub holds, in one transaction
    /// with its events (none when nothing changed). An entry's text it replaces is kept as a
    /// revision; its links are made to the global entries this machine has. Refused when the
    /// entry's type is not known here.
    pub fn take_global_memory(&mut self, copy: &HubCopy) -> Result<Vec<Event>> {
        let transaction = self.connection.transaction()?;
        let mut events = Vec::new();
        let plain = &copy.plain;
        if let Some(name) = copy.id.strip_prefix(TYPE_PREFIX) {
            let before: Option<String> = transaction
                .query_row(
                    "SELECT made_by FROM memory_types WHERE name = ?1",
                    [name],
                    |row| row.get(0),
                )
                .optional()?;
            if before.as_deref() == Some("built-in") {
                return Err(Error::Refused(format!("{name} is a built-in type")));
            }
            let changed = transaction.execute(
                "INSERT INTO memory_types (name, use_when, writers, scopes, fields, made_by, \
                 retired) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7) \
                 ON CONFLICT (name) DO UPDATE SET use_when = ?2, writers = ?3, scopes = ?4, \
                 fields = ?5, made_by = ?6, retired = ?7 \
                 WHERE (use_when, writers, scopes, fields, made_by, retired) \
                 <> (?2, ?3, ?4, ?5, ?6, ?7)",
                params![
                    name,
                    text(plain, "when")?,
                    text(plain, "writers")?,
                    text(plain, "scopes")?,
                    plain["fields"].to_string(),
                    text(plain, "by")?,
                    plain["retired"] == true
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
            let known: bool = transaction.query_row(
                "SELECT EXISTS (SELECT 1 FROM memory_types WHERE name = ?1)",
                [&kind],
                |row| row.get(0),
            )?;
            if !known {
                return Err(Error::Refused(format!(
                    "{} is of the type {kind}, not known here yet",
                    copy.id
                )));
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
                    if entry_plain(&before) != *plain || before.updated_at != copy.at {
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
            for made in plain["links"].as_array().into_iter().flatten() {
                let (Some(kind), Some(to)) = (made["kind"].as_str(), made["entry"].as_str()) else {
                    continue;
                };
                let other: Option<i64> = transaction
                    .query_row(
                        "SELECT n FROM memory_entries WHERE id = ?1 AND project IS NULL",
                        [to],
                        |row| row.get(0),
                    )
                    .optional()?;
                if let Some(other) = other.filter(|other| *other != n) {
                    link(&transaction, n, other, kind)?;
                }
            }
        }
        set_copy(&transaction, copy)?;
        transaction.commit()?;
        Ok(events)
    }

    /// The global entry or type `id` removed, as another machine removed it, and what the hub was
    /// known to hold of it forgotten, with its event. A type some entry still has is retired
    /// instead.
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
            let changed = match used {
                true => transaction.execute(
                    "UPDATE memory_types SET retired = 1 \
                     WHERE name = ?1 AND made_by != 'built-in' AND retired = 0",
                    [name],
                )?,
                false => transaction.execute(
                    "DELETE FROM memory_types WHERE name = ?1 AND made_by != 'built-in'",
                    [name],
                )?,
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
        transaction.commit()?;
        Ok(events)
    }
}

fn set_copy(connection: &rusqlite::Connection, copy: &HubCopy) -> Result<()> {
    connection.execute(
        "INSERT INTO memory_hub (id, at, plain, sealer, sealed_for) VALUES (?1, ?2, ?3, ?4, ?5) \
         ON CONFLICT (id) DO UPDATE SET at = ?2, plain = ?3, sealer = ?4, sealed_for = ?5",
        params![
            copy.id,
            copy.at,
            copy.plain.to_string(),
            copy.sealer,
            serde_json::to_string(&copy.sealed_for)?
        ],
    )?;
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
            sealer: "aa".into(),
            sealed_for: vec!["aa".into()],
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
    fn a_global_type_travels_and_an_entry_of_an_unknown_type_waits() {
        let mut here = Store::open_in_memory().unwrap();
        let mut there = Store::open_in_memory().unwrap();
        here.define_memory_type("habit", "A habit of the user's.", "global", &json!([]))
            .unwrap();
        let id = {
            let (entry, _) = here
                .write_memory(&Written {
                    kind: "habit".into(),
                    title: "Reviews in the morning".into(),
                    fields: json!({}),
                    files: json!({}),
                    ..Written::default()
                })
                .unwrap();
            entry.id
        };
        let global = here.global_memory().unwrap();
        let entry = global.iter().find(|g| g.id == id).unwrap();
        let kind = global.iter().find(|g| g.id == "type.habit").unwrap();

        assert!(there.take_global_memory(&copy_of(entry, 3)).is_err());
        there.take_global_memory(&copy_of(kind, 2)).unwrap();
        there.take_global_memory(&copy_of(entry, 3)).unwrap();

        assert_eq!(there.memory_entry(&id).unwrap().unwrap().kind, "habit");
    }

    #[test]
    fn a_removal_taken_drops_the_entry_and_what_the_hub_held() {
        let mut store = Store::open_in_memory().unwrap();
        let id = lesson(&mut store, "Commits are squashed at the merge only");
        let global = store.global_memory().unwrap().remove(0);
        store.set_memory_hub_copy(&copy_of(&global, 9)).unwrap();

        let events = store.forget_global_memory(&id).unwrap();

        assert_eq!(events[0].data["change"], "removed");
        assert!(store.memory_entry(&id).unwrap().is_none());
        assert!(store.memory_hub_copies().unwrap().is_empty());
    }
}
