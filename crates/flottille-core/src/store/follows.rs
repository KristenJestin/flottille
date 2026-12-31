//! The followed addresses, in the store (`docs/follows.md`): what is ahead in each as it was read
//! last, who follows it, and what happened to it. Never the address itself.

use rusqlite::{OptionalExtension, params};

use super::{Store, append_event};
use crate::Result;
use crate::follow::{
    Address, Follower, Happened, Item, MOST_TOLD, MOST_WAIT, NEWS_KEPT, News, Read, Told, ToldTo,
};
use crate::protocol::Event;

const ADDRESS: &str = "id, name, kind, every, made_at, read";

type Row = (String, String, String, u64, u64, String);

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

fn address((id, name, kind, every, made_at, read): Row) -> Address {
    Address {
        id,
        name,
        kind,
        every,
        made_at,
        read: serde_json::from_str(&read).unwrap_or_default(),
    }
}

impl Store {
    /// The followed addresses, by their names.
    pub fn follows(&self) -> Result<Vec<Address>> {
        let mut statement = self.connection.prepare_cached(&format!(
            "SELECT {ADDRESS} FROM follows ORDER BY name COLLATE NOCASE, id"
        ))?;
        let rows = statement.query_map([], row)?;
        rows.map(|row| Ok(address(row?))).collect()
    }

    /// Keeps the new address `address` with what is ahead in it.
    pub fn add_follow(&mut self, address: &Address, items: &[Item]) -> Result<()> {
        self.connection.execute(
            "INSERT INTO follows (id, name, kind, every, made_at, read, items) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![
                address.id,
                address.name,
                address.kind,
                address.every,
                address.made_at,
                serde_json::to_string(&address.read)?,
                serde_json::to_string(items)?
            ],
        )?;
        Ok(())
    }

    /// Its name, its kind and how often it is read; whether it was still there.
    pub fn change_follow(&mut self, address: &Address) -> Result<bool> {
        Ok(self.connection.execute(
            "UPDATE follows SET name = ?2, kind = ?3, every = ?4 WHERE id = ?1",
            params![address.id, address.name, address.kind, address.every],
        )? > 0)
    }

    /// What is ahead in the address `id`, as it was read last.
    pub fn follow_items(&self, id: &str) -> Result<Vec<Item>> {
        let items: Option<String> = self
            .connection
            .query_row("SELECT items FROM follows WHERE id = ?1", [id], |row| {
                row.get(0)
            })
            .optional()?;
        // Read again from the address when they cannot be: worth no refusal of the rest.
        Ok(items
            .and_then(|items| serde_json::from_str(&items).ok())
            .unwrap_or_default())
    }

    /// What a read of the address `id` made of it, in one transaction: how it went, what is ahead
    /// when it was read whole, what happened, and what waits for each who follows it. `None` when the
    /// address was removed meanwhile. A read that found nothing joins the one before it.
    pub fn take_follow(
        &mut self,
        id: &str,
        read: &Read,
        items: Option<&[Item]>,
        news: Option<&News>,
        event: Option<(&str, serde_json::Value)>,
    ) -> Result<Option<Option<Event>>> {
        let transaction = self.connection.transaction()?;
        let there = transaction.execute(
            "UPDATE follows SET read = ?2, items = coalesce(?3, items) WHERE id = ?1",
            params![
                id,
                serde_json::to_string(read)?,
                items.map(serde_json::to_string).transpose()?
            ],
        )?;
        if there == 0 {
            return Ok(None);
        }
        if let Some(news) = news {
            let mut what = news.what.clone();
            if let Happened::Changed {
                changes,
                more,
                told,
            } = &mut what
            {
                let mut statement = transaction.prepare(
                    "SELECT agent, told FROM follow_agents WHERE address = ?1 AND stopped = 0 \
                     ORDER BY rowid",
                )?;
                let rows = statement.query_map([id], |row| Ok((row.get(0)?, row.get(1)?)))?;
                let agents: Vec<(String, String)> = rows.collect::<rusqlite::Result<_>>()?;
                for (agent, waiting) in agents {
                    let mut waiting: Told = serde_json::from_str(&waiting).unwrap_or_default();
                    waiting.waits.extend(changes.iter().cloned());
                    let over = waiting.waits.len().saturating_sub(MOST_WAIT);
                    waiting.waits.drain(..over);
                    transaction.execute(
                        "UPDATE follow_agents SET told = ?3 WHERE address = ?1 AND agent = ?2",
                        params![id, agent, serde_json::to_string(&waiting)?],
                    )?;
                    told.push(ToldTo {
                        agent,
                        delivery: None,
                    });
                }
                *more = changes.len().saturating_sub(MOST_TOLD);
                changes.truncate(MOST_TOLD);
            }
            let last: Option<(u64, String)> = transaction
                .query_row(
                    "SELECT id, what FROM follow_news WHERE address = ?1 ORDER BY id DESC LIMIT 1",
                    [id],
                    |row| Ok((row.get(0)?, row.get(1)?)),
                )
                .optional()?;
            let last = last.and_then(|(at, what)| Some((at, serde_json::from_str(&what).ok()?)));
            match (last, &what) {
                (Some((last, Happened::Quiet { count, since })), Happened::Quiet { .. }) => {
                    let what = Happened::Quiet {
                        count: count + 1,
                        since,
                    };
                    transaction.execute(
                        "UPDATE follow_news SET at = ?2, what = ?3 WHERE id = ?1",
                        params![last, news.at, serde_json::to_string(&what)?],
                    )?;
                }
                _ => {
                    transaction.execute(
                        "INSERT INTO follow_news (address, at, what) VALUES (?1, ?2, ?3)",
                        params![id, news.at, serde_json::to_string(&what)?],
                    )?;
                }
            }
            transaction.execute(
                "DELETE FROM follow_news WHERE address = ?1 AND id NOT IN \
                 (SELECT id FROM follow_news WHERE address = ?1 ORDER BY id DESC LIMIT ?2)",
                params![id, NEWS_KEPT],
            )?;
        }
        let event = match event {
            Some((name, data)) => Some(append_event(&transaction, name, data)?),
            None => None,
        };
        transaction.commit()?;
        Ok(Some(event))
    }

    /// Removes the address `id` with all that was kept of it; whether it was there.
    pub fn remove_follow(&mut self, id: &str) -> Result<bool> {
        let transaction = self.connection.transaction()?;
        let removed = transaction.execute("DELETE FROM follows WHERE id = ?1", [id])?;
        transaction.execute("DELETE FROM follow_agents WHERE address = ?1", [id])?;
        transaction.execute("DELETE FROM follow_news WHERE address = ?1", [id])?;
        transaction.commit()?;
        Ok(removed > 0)
    }

    /// What happened to the address `id`, the last first.
    pub fn follow_news(&self, id: &str) -> Result<Vec<News>> {
        let mut statement = self.connection.prepare_cached(
            "SELECT id, at, what FROM follow_news WHERE address = ?1 ORDER BY id DESC",
        )?;
        let rows = statement.query_map([id], |row| {
            Ok((row.get(0)?, row.get(1)?, row.get::<_, String>(2)?))
        })?;
        let mut news = Vec::new();
        for row in rows {
            let (id, at, what) = row?;
            if let Ok(what) = serde_json::from_str(&what) {
                news.push(News { id, at, what });
            }
        }
        Ok(news)
    }

    /// What waited for `agent` of the address `id`, and what its delivery `lost` said when it never
    /// read it, is told by the delivery `delivery`.
    pub fn follow_told(
        &mut self,
        id: &str,
        agent: &str,
        lost: Option<&str>,
        delivery: &str,
    ) -> Result<()> {
        for mut news in self.follow_news(id)? {
            let Happened::Changed { told, .. } = &mut news.what else {
                continue;
            };
            let Some(to) = told.iter_mut().find(|to| {
                to.agent == agent && (to.delivery.is_none() || to.delivery.as_deref() == lost)
            }) else {
                continue;
            };
            to.delivery = Some(delivery.to_owned());
            self.connection.execute(
                "UPDATE follow_news SET what = ?2 WHERE id = ?1",
                params![news.id, serde_json::to_string(&news.what)?],
            )?;
        }
        Ok(())
    }

    /// Who follows the address `address`, or every one: those who stopped by themselves too.
    pub fn followers(&self, address: Option<&str>) -> Result<Vec<Follower>> {
        let mut statement = self.connection.prepare_cached(
            "SELECT address, agent, stopped, told FROM follow_agents \
             WHERE ?1 IS NULL OR address = ?1 ORDER BY rowid",
        )?;
        let rows = statement.query_map([address], |row| {
            Ok(Follower {
                address: row.get(0)?,
                agent: row.get(1)?,
                stopped: row.get(2)?,
                told: serde_json::from_str(&row.get::<_, String>(3)?).unwrap_or_default(),
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Whether what waits for one who follows an address, or a wake of its, may be looked at.
    pub fn follows_wait(&self) -> Result<bool> {
        Ok(self.connection.query_row(
            "SELECT EXISTS (SELECT 1 FROM follow_agents WHERE told <> '{}')",
            [],
            |row| row.get(0),
        )?)
    }

    /// Writes one who follows an address as it is now.
    pub fn put_follower(&mut self, follower: &Follower) -> Result<()> {
        let told = match follower.told == Told::default() {
            true => "{}".to_owned(),
            false => serde_json::to_string(&follower.told)?,
        };
        // Never of an address removed meanwhile: nothing of it is left.
        self.connection.execute(
            "INSERT INTO follow_agents (address, agent, stopped, told) \
             SELECT ?1, ?2, ?3, ?4 WHERE EXISTS (SELECT 1 FROM follows WHERE id = ?1) \
             ON CONFLICT (address, agent) DO UPDATE SET stopped = ?3, told = ?4",
            params![follower.address, follower.agent, follower.stopped, told],
        )?;
        Ok(())
    }

    /// The agent `agent` follows `address` no more, nor any other when none is named, and has no
    /// leave left; whether it had one.
    pub fn remove_follower(&mut self, address: Option<&str>, agent: &str) -> Result<bool> {
        Ok(self.connection.execute(
            "DELETE FROM follow_agents WHERE agent = ?2 AND (?1 IS NULL OR address = ?1)",
            params![address, agent],
        )? > 0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::follow::{Change, What};

    fn kept(store: &mut Store) -> Address {
        let address = Address {
            id: "a1".into(),
            name: "Work".into(),
            kind: "calendar".into(),
            every: 60,
            made_at: 1,
            read: Read::default(),
        };
        store.add_follow(&address, &[Item::default()]).unwrap();
        address
    }

    fn news(at: u64, what: Happened) -> News {
        News { id: 0, at, what }
    }

    #[test]
    fn reads_that_found_nothing_are_one_line_and_the_last_ones_alone_are_kept() {
        let folder = tempfile::tempdir().unwrap();
        let mut store = Store::open(&folder.path().join("flottille.db")).unwrap();
        let address = kept(&mut store);
        let quiet = |at| {
            news(
                at,
                Happened::Quiet {
                    count: 1,
                    since: at,
                },
            )
        };
        for at in 1..=3 {
            let taken = store.take_follow("a1", &address.read, None, Some(&quiet(at)), None);
            assert!(taken.unwrap().is_some());
        }
        let all = store.follow_news("a1").unwrap();
        assert_eq!(all.len(), 1);
        assert_eq!(all[0].what, Happened::Quiet { count: 3, since: 1 });
        assert_eq!(all[0].at, 3);
        for at in 0..NEWS_KEPT + 5 {
            let what = match at % 2 {
                0 => Happened::Back,
                _ => Happened::Lost { why: "x".into() },
            };
            let news = news(at, what);
            store
                .take_follow("a1", &address.read, None, Some(&news), None)
                .unwrap();
        }
        assert_eq!(store.follow_news("a1").unwrap().len() as u64, NEWS_KEPT);
        assert_eq!(store.follow_items("a1").unwrap().len(), 1, "they stay");
    }

    #[test]
    fn a_change_waits_for_each_who_follows_and_nothing_is_left_once_removed() {
        let folder = tempfile::tempdir().unwrap();
        let mut store = Store::open(&folder.path().join("flottille.db")).unwrap();
        let address = kept(&mut store);
        for (agent, stopped) in [("b1", false), ("b2", true)] {
            store
                .put_follower(&Follower {
                    address: "a1".into(),
                    agent: agent.into(),
                    stopped,
                    told: Told::default(),
                })
                .unwrap();
        }
        assert!(!store.follows_wait().unwrap());
        let what = Happened::Changed {
            changes: vec![Change {
                what: What::New,
                key: "k".into(),
                title: "Lunch".into(),
                when: None,
                was: None,
                details: Vec::new(),
                at: 1,
            }],
            more: 0,
            told: Vec::new(),
        };
        store
            .take_follow("a1", &address.read, None, Some(&news(1, what)), None)
            .unwrap();
        let waits = |store: &Store| -> Vec<usize> {
            let followers = store.followers(Some("a1")).unwrap();
            followers.iter().map(|f| f.told.waits.len()).collect()
        };
        assert_eq!(waits(&store), [1, 0], "one that stopped is told nothing");
        assert!(store.follows_wait().unwrap());
        let told = |store: &Store| match &store.follow_news("a1").unwrap()[0].what {
            Happened::Changed { told, .. } => told.clone(),
            other => panic!("{other:?}"),
        };
        assert_eq!(told(&store).len(), 1);
        assert_eq!(told(&store)[0].delivery, None);
        store.follow_told("a1", "b1", None, "d1").unwrap();
        store.follow_told("a1", "b1", Some("d1"), "d2").unwrap();
        assert_eq!(told(&store)[0].delivery.as_deref(), Some("d2"));

        assert!(store.remove_follow("a1").unwrap());
        assert!(store.followers(None).unwrap().is_empty());
        assert!(store.follow_news("a1").unwrap().is_empty());
        let late = Follower {
            address: "a1".into(),
            agent: "b1".into(),
            stopped: false,
            told: Told::default(),
        };
        store.put_follower(&late).unwrap();
        assert!(store.followers(None).unwrap().is_empty(), "it is not back");
        let read = store.take_follow("a1", &address.read, None, None, None);
        assert!(read.unwrap().is_none());
    }
}
