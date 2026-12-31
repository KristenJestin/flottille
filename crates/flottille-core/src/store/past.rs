//! What came to the bots (`docs/bots.md`, "What came to it"): the deliveries that told them
//! something by themselves, the events of the turn each went into, and what is open in a project.

use rusqlite::{OptionalExtension, params};

use super::{Store, came_of, numbered_event_row, readable_events};
use crate::Result;
use crate::came::Came;
use crate::protocol::Event;

/// The kinds of delivery that tell what came: the text of the index `deliveries_told`, which a
/// query must have word for word to be answered by it.
macro_rules! told {
    () => {
        "kind IN ('subscription', 'announced', 'routine-ran')"
    };
}

/// What is asked of the past.
#[derive(Clone, Debug, Default)]
pub struct Asked {
    /// The bot it came to, every bot when none is named.
    pub bot: Option<String>,
    /// The source, by its kind, and by its project, its name and what it is about when they are said.
    pub kind: Option<String>,
    pub project: Option<String>,
    pub name: Option<String>,
    pub what: Option<String>,
    /// In milliseconds, `until` excluded.
    pub since: u64,
    pub until: u64,
    /// Before this one, by its time and its number: where the page before ended.
    pub before: Option<(u64, u64)>,
}

/// One delivery that told something.
#[derive(Clone, Debug)]
pub struct Told {
    /// Its row: with its time, its place in the past.
    pub row: u64,
    pub id: String,
    pub agent: String,
    pub kind: String,
    pub at: u64,
    pub read_at: Option<u64>,
    pub came: Vec<Came>,
    /// The start of its text, for one that was not told with what it tells.
    pub text: Option<String>,
    /// The number of the event that began the turn it went into.
    pub turn: Option<u64>,
}

/// The same, of any agent, as others told of the same things are looked for.
#[derive(Clone, Debug)]
pub struct Also {
    pub agent: String,
    /// The bot's name, or the title of a session.
    pub name: Option<String>,
    pub came: Vec<Came>,
}

/// What says what a turn did and how it ended.
const OF_A_TURN: &str = r#"["agent.prompted", "agent.turn_ended", "agent.told", "agent.asked",
    "agent.tool_served", "agent.provider_limit", "agent.provider_error", "agent.released",
    "agent.failed", "agent.ended"]"#;

impl Store {
    /// The `limit` last deliveries that told a bot what `asked` names, the last first.
    pub fn past(&self, asked: &Asked, limit: usize) -> Result<Vec<Told>> {
        let mut statement = self.connection.prepare_cached(concat!(
            "SELECT rowid, id, agent, kind, created_at, sent_at, came, \
             CASE WHEN came IS NULL THEN substr(body, 1, 2000) END, turn \
             FROM deliveries INDEXED BY deliveries_told WHERE ",
            told!(),
            " AND created_at >= ?1 AND created_at < ?2 \
             AND (created_at < ?3 OR (created_at = ?3 AND rowid < ?4)) \
             AND state <> 'withdrawn' AND (?5 IS NULL OR agent = ?5) \
             AND agent IN (SELECT id FROM bots) \
             AND (?6 IS NULL OR EXISTS (SELECT 1 FROM json_each(came) \
                 WHERE json_extract(value, '$.source.kind') = ?6 \
                 AND (?7 IS NULL OR json_extract(value, '$.source.project') = ?7) \
                 AND (?8 IS NULL OR json_extract(value, '$.source.name') = ?8) \
                 AND (?9 IS NULL OR json_extract(value, '$.source.what') = ?9))) \
             ORDER BY created_at DESC, rowid DESC LIMIT ?10",
        ))?;
        let end = i64::MAX as u64;
        let (at, row) = asked.before.unwrap_or((end, end));
        let rows = statement.query_map(
            params![
                asked.since,
                asked.until.min(at.saturating_add(1)).min(end),
                at.min(end),
                row.min(end),
                asked.bot,
                asked.kind,
                asked.project,
                asked.name,
                asked.what,
                limit as u64
            ],
            |row| {
                Ok(Told {
                    row: row.get(0)?,
                    id: row.get(1)?,
                    agent: row.get(2)?,
                    kind: row.get(3)?,
                    at: row.get(4)?,
                    read_at: row.get(5)?,
                    came: came_of(row.get(6)?),
                    text: row.get(7)?,
                    turn: row.get(8)?,
                })
            },
        )?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// What was told to the agents of this machine from `from` to `to`, bots and sessions, by the
    /// name of each. A stand-in's is told on its own machine.
    pub fn told_between(&self, from: u64, to: u64) -> Result<Vec<Also>> {
        let mut statement = self.connection.prepare_cached(concat!(
            "SELECT agent, coalesce((SELECT name FROM bots WHERE bots.id = agent), \
             (SELECT title FROM agents WHERE agents.id = agent)), came \
             FROM deliveries INDEXED BY deliveries_told WHERE ",
            told!(),
            " AND created_at BETWEEN ?1 AND ?2 AND came IS NOT NULL \
             AND state <> 'withdrawn' AND instr(agent, '@') = 0 ORDER BY created_at, rowid",
        ))?;
        let rows = statement.query_map(params![from, to], |row| {
            Ok(Also {
                agent: row.get(0)?,
                name: row.get(1)?,
                came: came_of(row.get(2)?),
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// The number of the event that began the turn the delivery `id` went into last.
    pub fn turn_of(&self, id: &str) -> Result<Option<u64>> {
        let mut statement = self
            .connection
            .prepare_cached("SELECT turn FROM deliveries WHERE id = ?1")?;
        let turn = statement.query_row([id], |row| row.get(0)).optional()?;
        Ok(turn.flatten())
    }

    /// The events of the agent's turn that the event `began` started, up to the next turn: those
    /// that say what it did and how it ended, `began` first.
    pub fn turn_events(&self, agent: &str, began: u64) -> Result<Vec<Event>> {
        let mut statement = self.connection.prepare_cached(
            "SELECT e.seq, e.at, e.name, e.data FROM agent_events a JOIN events e ON e.seq = a.seq \
             WHERE a.agent = ?1 AND a.name IN (SELECT value FROM json_each(?3)) \
             AND a.seq >= ?2 AND a.seq < coalesce((SELECT min(seq) FROM agent_events \
                 WHERE agent = ?1 AND name = 'agent.prompted' AND seq > ?2), ?4) \
             AND (a.name <> 'agent.tool_served' \
                 OR CASE WHEN json_valid(e.data) THEN json_extract(e.data, '$.tool') END \
                     IN ('wake', 'agent_launch')) \
             ORDER BY a.seq",
        )?;
        let rows = statement.query_map(
            params![agent, began, OF_A_TURN, i64::MAX],
            numbered_event_row,
        )?;
        readable_events(rows)
    }

    /// How many pull requests or tickets (`kind`) of the project are open, as they are stored.
    pub fn open_items(&self, project: &str, kind: &str) -> Result<u64> {
        Ok(self
            .connection
            .prepare_cached(
                "SELECT count(*) FROM items WHERE project = ?1 AND kind = ?2 \
                 AND state IN ('open', 'draft')",
            )?
            .query_row(params![project, kind], |row| row.get(0))?)
    }
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use serde_json::json;

    use super::*;
    use crate::came::Source;
    use crate::store::now_ms;

    const DAY: u64 = 24 * 3_600_000;

    /// The last 30 days of a store of three bots, `a` told of `count` things and the others of a
    /// tenth of it, each its own turn of 25 events.
    fn thirty_days(dir: &std::path::Path, count: u64) -> (Store, u64) {
        let mut store = Store::open(&dir.join("flottille.db")).unwrap();
        let since = now_ms() - 30 * DAY + 60_000;
        let transaction = store.connection.transaction().unwrap();
        for id in ["a", "b", "c"] {
            transaction
                .execute(
                    "INSERT INTO agents (id, provider, role, project, folder, state, created_at, \
                     updated_at, instructions, tools) \
                     VALUES (?1, 'claude', 'bot', '', '/bots', 'idle', 1, 1, '', '[]')",
                    [id],
                )
                .unwrap();
            transaction
                .execute(
                    "INSERT INTO bots (id, name, role, look, mode, created_at, updated_at) \
                     VALUES (?1, ?1, '', '{}', 'full', 1, 1)",
                    [id],
                )
                .unwrap();
        }
        let text = "a line of what came, as long as one is. ".repeat(50);
        for n in 0..count {
            let at = since + n * (30 * DAY - 120_000) / count;
            let told = match n % 10 {
                0 => &["a", "b", "c"][..],
                _ => &["a"][..],
            };
            for agent in told {
                let event = |name: &str, data: serde_json::Value| -> u64 {
                    let seq = transaction
                        .query_row(
                            "INSERT INTO events (at, name, data) VALUES (?1, ?2, ?3) RETURNING seq",
                            params![at, name, data.to_string()],
                            |row| row.get(0),
                        )
                        .unwrap();
                    transaction
                        .execute(
                            "INSERT INTO agent_events (seq, agent, name) VALUES (?1, ?2, ?3)",
                            params![seq, agent, name],
                        )
                        .unwrap();
                    seq
                };
                let turn = event("agent.prompted", json!({"text": text}));
                for call in 0..11 {
                    event("agent.message", json!({"text": text}));
                    let tool = ["fs_read", "wake"][usize::from(call == 10)];
                    event(
                        "agent.tool_served",
                        json!({"tool": tool, "outcome": "ok", "arguments": {"path": text}}),
                    );
                }
                event("agent.told", json!({"text": text}));
                event("agent.turn_ended", json!({"stop_reason": "end_turn"}));
                let came = Came {
                    source: Source {
                        kind: ["pull", "ticket"][usize::from(n < 60)].into(),
                        project: "app".into(),
                        name: "api".into(),
                        what: (n % 40).to_string(),
                    },
                    line: format!("A comment by maya: {n}"),
                    at,
                };
                transaction
                    .execute(
                        "INSERT INTO deliveries (id, agent, kind, body, state, created_at, \
                         sent_at, came, turn) \
                         VALUES (?1, ?2, 'subscription', ?3, 'sent', ?4, ?4, ?5, ?6)",
                        params![
                            format!("{agent}-{n}"),
                            agent,
                            text,
                            at,
                            serde_json::to_string(&[came]).unwrap(),
                            turn
                        ],
                    )
                    .unwrap();
            }
        }
        transaction.commit().unwrap();
        (store, since)
    }

    /// A page as `bot.past` reads it: who else was told, and the turn of each.
    fn page(store: &Store, asked: &Asked) -> (Vec<Told>, usize, Duration) {
        let began = Instant::now();
        let told = store.past(asked, 50).unwrap();
        let mut read = 0;
        for told in &told {
            read += store
                .told_between(told.at - 3_600_000, told.at + 3_600_000)
                .unwrap()
                .len();
            read += store
                .turn_events(&told.agent, told.turn.unwrap())
                .unwrap()
                .len();
        }
        (told, read, began.elapsed())
    }

    #[test]
    fn a_page_of_30_days_of_an_active_bot_reads_what_it_shows_and_little_more() {
        let dir = tempfile::tempdir().unwrap();
        let (store, since) = thirty_days(dir.path(), 5000);
        let last = Asked {
            bot: Some("a".into()),
            since,
            until: u64::MAX,
            ..Asked::default()
        };
        // The one that has the furthest to go: a source told of in the first hours alone, 30 days
        // ago.
        let far = Asked {
            kind: Some("ticket".into()),
            name: Some("api".into()),
            ..last.clone()
        };
        let quiet = Asked {
            bot: Some("b".into()),
            ..last.clone()
        };
        for (name, asked) in [("last", &last), ("quiet", &quiet), ("far", &far)] {
            let (told, read, took) = page(&store, asked);
            println!(
                "past, {name}: {} of 5000, {read} rows more, {took:?}",
                told.len()
            );
            assert_eq!(told.len(), 50);
            // Four events a turn, and the deliveries of the two hours around each.
            assert!(read < 50 * 60, "{name}: {read}");
            assert!(took < Duration::from_secs(2), "{name}: {took:?}");
        }
        let (told, _, _) = page(&store, &last);
        assert_eq!(told[0].came[0].line, "A comment by maya: 4999");
        let next = Asked {
            before: Some((told[49].at, told[49].row)),
            ..last
        };
        let (told, _, _) = page(&store, &next);
        assert_eq!(told[0].came[0].line, "A comment by maya: 4949");
    }
}
