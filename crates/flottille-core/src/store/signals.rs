//! The signals the user's programs said, in the store (`docs/design.md`, "Routines"): each source
//! heard and its signals, bounded, the oldest forgotten first.

use rusqlite::{OptionalExtension, params};
use serde_json::{Value, json};

use super::Store;
use crate::Result;

/// The most sources kept, and the most signals of each.
const SOURCES: i64 = 50;
const SIGNALS: i64 = 20;
/// The most ids of other machines' signals kept.
const IDS: i64 = 500;

/// A source as it was heard: what it says of itself, and where it was last said.
#[derive(Clone, Debug, PartialEq)]
pub struct HeardSource {
    pub source: String,
    pub about: Option<Value>,
    /// The other machine of the user's it was last said on.
    pub machine: Option<String>,
    pub at: u64,
    /// `{"name", "data", "count", "at"}`, the last said first.
    pub signals: Vec<Value>,
}

impl Store {
    /// Keeps a signal heard, `data` its JSON text, `times` how many it stands for. An `about`
    /// absent leaves what the source said of itself: a machine without its file says none.
    #[allow(clippy::too_many_arguments)]
    pub fn hear_signal(
        &mut self,
        source: &str,
        name: &str,
        data: &str,
        times: u64,
        about: Option<&Value>,
        machine: Option<&str>,
        at: u64,
    ) -> Result<()> {
        let transaction = self.connection.transaction()?;
        transaction.execute(
            "INSERT INTO signal_sources (source, about, machine, at) VALUES (?1, ?2, ?3, ?4) \
             ON CONFLICT (source) DO UPDATE SET about = coalesce(?2, about), machine = ?3, at = ?4",
            params![source, about.map(Value::to_string), machine, at],
        )?;
        transaction.execute(
            "INSERT INTO signals (source, name, data, count, at) VALUES (?1, ?2, ?3, ?4, ?5) \
             ON CONFLICT (source, name) DO UPDATE SET data = ?3, count = count + ?4, at = ?5",
            params![source, name, data, times, at],
        )?;
        transaction.execute(
            "DELETE FROM signals WHERE source = ?1 AND name NOT IN (SELECT name FROM signals \
             WHERE source = ?1 ORDER BY at DESC, rowid DESC LIMIT ?2)",
            params![source, SIGNALS],
        )?;
        transaction.execute(
            "DELETE FROM signal_sources WHERE source NOT IN (SELECT source FROM signal_sources \
             ORDER BY at DESC, rowid DESC LIMIT ?1)",
            params![SOURCES],
        )?;
        transaction.commit()?;
        Ok(())
    }

    /// Whether the signal `id` of another machine was heard.
    pub fn signal_id_heard(&self, id: &str) -> Result<bool> {
        Ok(self.connection.query_row(
            "SELECT EXISTS (SELECT 1 FROM signal_ids WHERE id = ?1)",
            params![id],
            |row| row.get(0),
        )?)
    }

    /// The signal `id` of another machine was heard: the last ones are remembered.
    pub fn keep_signal_id(&self, id: &str) -> Result<()> {
        self.connection.execute(
            "INSERT OR IGNORE INTO signal_ids (id) VALUES (?1)",
            params![id],
        )?;
        self.connection.execute(
            "DELETE FROM signal_ids WHERE seq <= (SELECT max(seq) FROM signal_ids) - ?1",
            params![IDS],
        )?;
        Ok(())
    }

    /// What the source says of itself, as it was last heard.
    pub fn signal_source_about(&self, source: &str) -> Result<Option<Value>> {
        let about: Option<Option<String>> = self
            .connection
            .query_row(
                "SELECT about FROM signal_sources WHERE source = ?1",
                params![source],
                |row| row.get(0),
            )
            .optional()?;
        Ok(about
            .flatten()
            .and_then(|text| serde_json::from_str(&text).ok()))
    }

    /// The sources heard, the last heard first.
    pub fn signals_heard(&self) -> Result<Vec<HeardSource>> {
        let mut sources = self.connection.prepare_cached(
            "SELECT source, about, machine, at FROM signal_sources ORDER BY at DESC, rowid DESC",
        )?;
        let mut signals = self.connection.prepare_cached(
            "SELECT name, data, count, at FROM signals WHERE source = ?1 \
             ORDER BY at DESC, rowid DESC",
        )?;
        let mut heard: Vec<HeardSource> = sources
            .query_map([], |row| {
                Ok(HeardSource {
                    source: row.get(0)?,
                    about: row
                        .get::<_, Option<String>>(1)?
                        .and_then(|text| serde_json::from_str(&text).ok()),
                    machine: row.get(2)?,
                    at: row.get(3)?,
                    signals: Vec::new(),
                })
            })?
            .collect::<rusqlite::Result<_>>()?;
        for source in &mut heard {
            let rows = signals.query_map(params![source.source], |row| {
                let data: String = row.get(1)?;
                Ok(json!({
                    "name": row.get::<_, String>(0)?,
                    // Masked text may be no JSON any more: it is then given as the text it is.
                    "data": serde_json::from_str(&data).unwrap_or(Value::String(data)),
                    "count": row.get::<_, u64>(2)?,
                    "at": row.get::<_, u64>(3)?,
                }))
            })?;
            source.signals = rows.collect::<rusqlite::Result<_>>()?;
        }
        Ok(heard)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_source_said_where_it_has_no_file_keeps_its_description() {
        let folder = tempfile::tempdir().unwrap();
        let mut store = Store::open(&folder.path().join("flottille.db")).unwrap();
        let about = json!({"about": "A training app"});
        store
            .hear_signal("trainer", "ended", "1", 1, Some(&about), None, 1)
            .unwrap();
        store
            .hear_signal("trainer", "ended", "2", 3, None, Some("server"), 2)
            .unwrap();
        let heard = store.signals_heard().unwrap();
        assert_eq!(heard[0].about, Some(about));
        assert_eq!(heard[0].signals[0]["count"], 4);
        assert_eq!(heard[0].signals[0]["data"], 2);
    }

    #[test]
    fn a_signal_of_another_machine_is_known_after_a_restart() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("flottille.db");
        let store = Store::open(&path).unwrap();
        for n in 0..=IDS {
            store.keep_signal_id(&format!("s{n}")).unwrap();
        }
        drop(store);
        let store = Store::open(&path).unwrap();
        assert!(!store.signal_id_heard("s0").unwrap(), "the oldest is gone");
        assert!(store.signal_id_heard("s1").unwrap());
        assert!(store.signal_id_heard(&format!("s{IDS}")).unwrap());
    }
}
