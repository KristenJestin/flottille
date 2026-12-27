//! What the bots listen to, in the store (`docs/bots.md`, "What it listens to").

use rusqlite::{OptionalExtension, params};

use serde_json::Value;

use super::{Store, append_event, now_ms};
use crate::Result;
use crate::listen::{Asked, Heard, Listen};
use crate::protocol::Event;

/// The ids of other machines' events that are remembered.
const IDS: i64 = 1_000;

const LISTEN: &str = "id, bot, asked, paused, heard, made_at";

type Row = (u64, String, String, bool, String, u64);

fn row(row: &rusqlite::Row) -> rusqlite::Result<Row> {
    Ok((
        row.get(0)?,
        row.get(1)?,
        row.get(2)?,
        row.get(3)?,
        row.get(4)?,
        row.get(5)?,
    ))
}

fn listen((id, bot, asked, paused, heard, made_at): Row) -> Result<Listen> {
    Ok(Listen {
        id,
        bot,
        asked: serde_json::from_str(&asked)?,
        paused,
        // What came lately is worth no refusal of the rest.
        heard: serde_json::from_str(&heard).unwrap_or_default(),
        made_at,
    })
}

impl Store {
    /// Keeps a new subscription of `bot`: it as kept, its id given.
    pub fn add_listen(&mut self, bot: &str, asked: &Asked) -> Result<Listen> {
        let made_at = now_ms();
        self.connection.execute(
            "INSERT INTO bot_listens (bot, asked, made_at) VALUES (?1, ?2, ?3)",
            params![bot, serde_json::to_string(asked)?, made_at],
        )?;
        Ok(Listen {
            id: self.connection.last_insert_rowid() as u64,
            bot: bot.to_owned(),
            asked: asked.clone(),
            paused: false,
            heard: Heard::default(),
            made_at,
        })
    }

    /// The subscription `id`, whichever bot's it is.
    pub fn listen(&self, id: u64) -> Result<Option<Listen>> {
        self.connection
            .query_row(
                &format!("SELECT {LISTEN} FROM bot_listens WHERE id = ?1"),
                params![id],
                row,
            )
            .optional()?
            .map(listen)
            .transpose()
    }

    /// The subscriptions of `bot`, or of every bot, the oldest first.
    pub fn listens(&self, bot: Option<&str>) -> Result<Vec<Listen>> {
        let mut statement = self.connection.prepare_cached(&format!(
            "SELECT {LISTEN} FROM bot_listens WHERE ?1 IS NULL OR bot = ?1 ORDER BY id"
        ))?;
        let rows = statement.query_map(params![bot], row)?;
        rows.map(|row| listen(row?)).collect()
    }

    /// Writes the subscription as it is now; whether it was still there.
    pub fn put_listen(&mut self, listen: &Listen) -> Result<bool> {
        Ok(self.put_listens(std::slice::from_ref(listen))? > 0)
    }

    /// Writes each subscription as it is now, in one transaction: how many were still there.
    pub fn put_listens(&mut self, listens: &[Listen]) -> Result<usize> {
        let transaction = self.connection.transaction()?;
        let mut there = 0;
        for listen in listens {
            there += transaction.execute(
                "UPDATE bot_listens SET asked = ?2, paused = ?3, heard = ?4 WHERE id = ?1",
                params![
                    listen.id,
                    serde_json::to_string(&listen.asked)?,
                    listen.paused,
                    serde_json::to_string(&listen.heard)?
                ],
            )?;
        }
        transaction.commit()?;
        Ok(there)
    }

    /// Appends the event `name` in place of the one of number `old`, which said the same before:
    /// what is said again and again is kept once.
    pub fn replace_event(&mut self, old: Option<u64>, name: &str, data: Value) -> Result<Event> {
        let transaction = self.connection.transaction()?;
        if let Some(old) = old {
            transaction.execute(
                "DELETE FROM events WHERE seq = ?1 AND name = ?2",
                params![old, name],
            )?;
        }
        let event = append_event(&transaction, name, data)?;
        transaction.commit()?;
        Ok(event)
    }

    /// Removes a subscription; whether it was there.
    pub fn remove_listen(&mut self, id: u64) -> Result<bool> {
        Ok(self
            .connection
            .execute("DELETE FROM bot_listens WHERE id = ?1", params![id])?
            > 0)
    }

    /// Takes the events `ids` of other machines, in one transaction: those not taken already. The
    /// last ones are remembered.
    pub fn take_announced<'a>(
        &mut self,
        ids: impl Iterator<Item = &'a str>,
    ) -> Result<Vec<&'a str>> {
        let transaction = self.connection.transaction()?;
        let mut taken = Vec::new();
        for id in ids {
            let new = transaction.execute(
                "INSERT OR IGNORE INTO announced_ids (id) VALUES (?1)",
                params![id],
            )?;
            if new > 0 {
                taken.push(id);
            }
        }
        transaction.execute(
            "DELETE FROM announced_ids WHERE seq <= (SELECT max(seq) FROM announced_ids) - ?1",
            params![IDS],
        )?;
        transaction.commit()?;
        Ok(taken)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::listen::{Condition, Is};

    fn asked(title: &str) -> Asked {
        Asked {
            title: title.into(),
            program: "app.timer".into(),
            events: Some(vec!["Finished".into()]),
            condition: Some(Condition {
                field: "score".into(),
                is: Is::Less,
                value: 60.into(),
            }),
            note: "Out of 100".into(),
        }
    }

    #[test]
    fn a_subscription_is_kept_changed_and_removed() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("flottille.db");
        let mut store = Store::open(&path).unwrap();
        let first = store.add_listen("b1", &asked("Under 60")).unwrap();
        store.add_listen("b2", &asked("Another bot's")).unwrap();
        drop(store);

        let mut store = Store::open(&path).unwrap();
        assert_eq!(store.listens(Some("b1")).unwrap(), vec![first.clone()]);
        assert_eq!(store.listens(None).unwrap().len(), 2);
        let mut changed = first.clone();
        changed.paused = true;
        changed.asked.events = None;
        changed.heard.wakes.push(7);
        assert!(store.put_listen(&changed).unwrap());
        assert_eq!(store.listen(first.id).unwrap(), Some(changed.clone()));
        assert!(store.remove_listen(first.id).unwrap());
        assert!(!store.remove_listen(first.id).unwrap());
        assert!(!store.put_listen(&changed).unwrap(), "it is not back");
    }

    #[test]
    fn an_event_of_another_machine_is_taken_once_after_a_restart_too() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("flottille.db");
        let mut store = Store::open(&path).unwrap();
        let ids: Vec<String> = (0..=IDS).map(|n| format!("e{n}")).collect();
        let take = |store: &mut Store, ids: &[String]| {
            let taken = store.take_announced(ids.iter().map(String::as_str));
            taken.unwrap().len()
        };
        assert_eq!(take(&mut store, &ids), ids.len());
        drop(store);
        let mut store = Store::open(&path).unwrap();
        assert_eq!(take(&mut store, &ids[1..2]), 0);
        assert_eq!(take(&mut store, &ids[..1]), 1, "the oldest is gone");
    }

    #[test]
    fn what_is_said_again_and_again_is_kept_once() {
        let folder = tempfile::tempdir().unwrap();
        let mut store = Store::open(&folder.path().join("flottille.db")).unwrap();
        let other = store.append_event("bot.updated", Value::Null).unwrap().seq;
        let mut last = Some(other);
        for _ in 0..3 {
            let event = store.replace_event(last, "bot_listen.changed", Value::Null);
            last = Some(event.unwrap().seq);
        }
        let kept: Vec<u64> = store
            .events_after(0, 10)
            .unwrap()
            .iter()
            .map(|e| e.seq)
            .collect();
        assert_eq!(kept, [other, last.unwrap()], "another event stays");
    }
}
