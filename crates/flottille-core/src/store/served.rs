//! What the user wrote on another machine while this one was off, and this one served
//! (`docs/remote.md`, "What the user writes to a machine that is off"): one row a request, by its
//! number, written with the first event of what it changed, in the same transaction. The two are
//! kept or lost together, whatever the method, which has nothing to do for it. An extension's
//! command typed as a message (`/review`) is served once it is taken, before its work: `commands.rs`
//! has it run again if the daemon stops meanwhile.

use std::cell::RefCell;

use rusqlite::{Connection, OptionalExtension, params};

use super::Store;
use crate::Result;

/// A request that is served once.
#[derive(Clone, Debug, PartialEq)]
pub struct Served {
    /// Its number, as hexadecimal digits: no other request has it.
    pub nonce: String,
    /// When it can no longer be sent again, in milliseconds since the Unix epoch.
    pub until: u64,
}

thread_local! {
    /// The request whose changes this thread writes.
    static SERVING: RefCell<Option<Served>> = const { RefCell::new(None) };
}

/// Puts back what was served before, a panic included.
struct Restored(Option<Served>);

impl Drop for Restored {
    fn drop(&mut self) {
        SERVING.replace(self.0.take());
    }
}

/// Runs `write`, whose events say that `served` is served, when there is one.
pub fn serving<T>(served: Option<&Served>, write: impl FnOnce() -> T) -> T {
    let Some(served) = served else {
        return write();
    };
    let _before = Restored(SERVING.replace(Some(served.clone())));
    write()
}

/// Marks the request being served, if one is, in the transaction `connection` is in.
pub(super) fn mark(connection: &Connection) -> Result<()> {
    SERVING.with_borrow(|serving| {
        if let Some(served) = serving {
            connection
                .prepare_cached(
                    "INSERT OR IGNORE INTO served_writes (nonce, until) VALUES (?1, ?2)",
                )?
                .execute(params![served.nonce, served.until as i64])?;
        }
        Ok(())
    })
}

/// The request being served, if one is, is served no more: it changed nothing, whatever was written
/// beside it.
pub(super) fn unmark(connection: &Connection) -> Result<()> {
    SERVING.with_borrow(|serving| {
        if let Some(served) = serving {
            connection.execute(
                "DELETE FROM served_writes WHERE nonce = ?1",
                params![served.nonce],
            )?;
        }
        Ok(())
    })
}

impl Store {
    /// Whether the request `nonce` was served: `None` when it was not, otherwise why it was
    /// refused, if it was.
    pub fn served_write(&self, nonce: &str) -> Result<Option<Option<String>>> {
        Ok(self
            .connection
            .query_row(
                "SELECT refused FROM served_writes WHERE nonce = ?1",
                params![nonce],
                |row| row.get(0),
            )
            .optional()?)
    }

    /// Keeps that `served` was answered: done, though it may have changed nothing, or `refused`.
    pub fn answered_write(&self, served: &Served, refused: Option<&str>) -> Result<()> {
        self.connection.execute(
            "INSERT INTO served_writes (nonce, until, refused) VALUES (?1, ?2, ?3) \
             ON CONFLICT (nonce) DO UPDATE SET refused = ?3",
            params![served.nonce, served.until as i64, refused],
        )?;
        Ok(())
    }

    /// Forgets those that can no longer be sent again at `now`, and what became of those left here.
    pub fn forget_served_writes(&self, now: u64) -> Result<()> {
        self.connection.execute(
            "DELETE FROM left_writes WHERE until < ?1",
            params![now as i64],
        )?;
        self.connection.execute(
            "DELETE FROM served_writes WHERE until < ?1",
            params![now as i64],
        )?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn store() -> (tempfile::TempDir, Store) {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(&dir.path().join("flottille.db")).unwrap();
        (dir, store)
    }

    fn served(nonce: &str, until: u64) -> Served {
        Served {
            nonce: nonce.into(),
            until,
        }
    }

    #[test]
    fn a_request_is_served_with_what_it_changed_or_not_at_all() {
        let (_dir, mut store) = store();
        let request = served("aa", 10);

        // Rolled back, as by a daemon stopped before the commit: neither is there.
        let lost = store.connection.transaction().unwrap();
        serving(Some(&request), || {
            super::super::append_event(&lost, "document.changed", json!({})).unwrap()
        });
        drop(lost);
        assert_eq!(store.served_write("aa").unwrap(), None);
        assert_eq!(store.last_seq().unwrap(), 0);

        let kept = store.connection.transaction().unwrap();
        serving(Some(&request), || {
            super::super::append_event(&kept, "document.changed", json!({})).unwrap()
        });
        kept.commit().unwrap();
        assert_eq!(store.served_write("aa").unwrap(), Some(None));

        // What is written beside it, for no request, marks none.
        store.append_event("document.changed", json!({})).unwrap();
        assert_eq!(store.served_write("").unwrap(), None);
    }

    #[test]
    fn a_request_served_is_known_with_its_refusal_until_it_can_no_longer_come() {
        let (dir, store) = store();
        store.answered_write(&served("aa", 10), None).unwrap();
        store
            .answered_write(&served("bb", 20), Some("there is no bot"))
            .unwrap();
        drop(store);

        let store = Store::open(&dir.path().join("flottille.db")).unwrap();
        assert_eq!(store.served_write("aa").unwrap(), Some(None));
        let refused = Some(Some("there is no bot".to_owned()));
        assert_eq!(store.served_write("bb").unwrap(), refused);

        store.forget_served_writes(10).unwrap();
        assert_eq!(store.served_write("aa").unwrap(), Some(None));
        store.forget_served_writes(11).unwrap();
        assert_eq!(store.served_write("aa").unwrap(), None);
        assert_eq!(store.served_write("bb").unwrap(), refused);
    }
}
