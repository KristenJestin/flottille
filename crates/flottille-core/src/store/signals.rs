//! The signals the user's programs said, in the store (`docs/design.md`, "Routines"): each source
//! heard and its signals, bounded, the oldest forgotten first.

use rusqlite::{OptionalExtension, params};
use serde_json::{Value, json};

use super::Store;
use crate::Result;

/// The most sources kept, and the most signals of each.
const SOURCES: i64 = 50;
const SIGNALS: i64 = 20;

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
    /// Keeps a signal heard, `data` its JSON text, `times` how many it stands for; an `about`
    /// absent forgets what the source said of itself.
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
             ON CONFLICT (source) DO UPDATE SET about = ?2, machine = ?3, at = ?4",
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

    /// Counts a signal not kept; one never heard is not.
    pub fn count_signal(&self, source: &str, name: &str) -> Result<()> {
        self.connection.execute(
            "UPDATE signals SET count = count + 1 WHERE source = ?1 AND name = ?2",
            params![source, name],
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
