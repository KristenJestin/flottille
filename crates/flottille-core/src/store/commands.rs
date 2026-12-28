//! An extension's command typed as a message (`/review`), run by Flottille and read by no agent: a
//! delivery of the kind `command`. It is `begun` from when it is taken until its work is written,
//! then `sent`: one found `begun` as the daemon starts was cut, and is run again
//! (`docs/extensions.md`, "What the core offers").

use std::cell::RefCell;

use rusqlite::{Connection, params};

use super::{Store, now_ms, served};
use crate::Result;

thread_local! {
    /// The command whose work this thread writes, by its delivery.
    static DOING: RefCell<Option<String>> = const { RefCell::new(None) };
}

/// Puts back what was done before, a panic included.
struct Restored(Option<String>);

impl Drop for Restored {
    fn drop(&mut self) {
        DOING.replace(self.0.take());
    }
}

/// Runs `write`, part of the work of `command`, when there is one.
pub fn doing<T>(command: Option<&str>, write: impl FnOnce() -> T) -> T {
    let Some(command) = command else {
        return write();
    };
    let _before = Restored(DOING.replace(Some(command.to_owned())));
    write()
}

/// The command being run, if one is, did its work: written in the transaction `connection` is in,
/// with that work. Never called for what is written beside it (an older review said to have failed).
pub(super) fn done(connection: &Connection) -> Result<()> {
    DOING.with_borrow(|command| match command {
        Some(command) => end(connection, command),
        None => Ok(()),
    })
}

fn end(connection: &Connection, id: &str) -> Result<()> {
    connection.execute(
        "UPDATE deliveries SET state = 'sent' WHERE id = ?1 AND state = 'begun'",
        params![id],
    )?;
    Ok(())
}

impl Store {
    /// Takes `id` for `command`, and the request it came in as served, together: from here it is
    /// this machine's to run, a restart included. `false` when one of its id was stored already.
    pub fn take_command(&mut self, agent: &str, id: &str, command: &str) -> Result<bool> {
        let transaction = self.connection.transaction()?;
        let taken = transaction.execute(
            "INSERT OR IGNORE INTO deliveries (id, agent, kind, body, state, created_at) \
             VALUES (?1, ?2, 'command', ?3, 'begun', ?4)",
            params![id, agent, command, now_ms()],
        )?;
        if taken > 0 {
            served::mark(&transaction)?;
        }
        transaction.commit()?;
        Ok(taken > 0)
    }

    /// Gives `id` back, and the request it came in: its command was refused, and nothing was done.
    /// One that did its work stays taken.
    pub fn give_command_back(&mut self, id: &str) -> Result<()> {
        let transaction = self.connection.transaction()?;
        let given = transaction.execute(
            "DELETE FROM deliveries WHERE id = ?1 AND state = 'begun'",
            params![id],
        )?;
        if given > 0 {
            served::unmark(&transaction)?;
        }
        transaction.commit()?;
        Ok(())
    }

    /// The command `id` is over: it is not run again.
    pub fn end_command(&self, id: &str) -> Result<()> {
        end(&self.connection, id)
    }

    /// The commands taken whose work was not written, oldest first: the delivery, the agent and
    /// the words of each.
    pub fn begun_commands(&self) -> Result<Vec<(String, String, String)>> {
        let mut statement = self.connection.prepare(
            "SELECT id, agent, body FROM deliveries WHERE state = 'begun' \
             ORDER BY created_at, rowid",
        )?;
        let rows = statement.query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }
}
