//! The routines and their runs in the store (`docs/design.md`, "Routines").

use rusqlite::{OptionalExtension, params};

use super::Store;
use crate::routine::{DELIVERED, Left, ResultItem, Routine, Run};
use crate::{Error, Result};

const ROUTINE: &str = "id, name, project, prompt, provider, model, effort, schedule, zone, mode, \
    rings, paused, missed_hours, next_at, delayed, created_at, updated_at, event, made_by, edited_by, bot, \
    wakes_bot";
/// The most events held for a routine: the newest, the earlier ones only counted.
pub const HELD: usize = 20;
const EARLIER_START: &str = "(and ";
const EARLIER_END: &str = " earlier events, not kept)";

/// The line that says how many earlier events were let go.
pub fn earlier(count: u64) -> String {
    format!("{EARLIER_START}{count}{EARLIER_END}")
}

/// The count of the line that says how many earlier events were let go.
pub fn earlier_of(line: &str) -> Option<u64> {
    line.strip_prefix(EARLIER_START)?
        .strip_suffix(EARLIER_END)?
        .parse()
        .ok()
}

const RUN: &str = "id, routine, due_at, started_at, ended_at, session, mode, outcome, summary, why, trigger, \
    opened_at, items, left_items, body";

/// What a run's result listed, beside its summary.
#[derive(Default)]
pub struct Listed<'a> {
    pub items: &'a [ResultItem],
    pub left: &'a [Left],
    pub body: Option<&'a str>,
}

fn list_of<T: serde::de::DeserializeOwned>(text: Option<String>) -> Vec<T> {
    text.and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default()
}

fn routine_row(row: &rusqlite::Row) -> rusqlite::Result<Routine> {
    Ok(Routine {
        id: row.get(0)?,
        name: row.get(1)?,
        project: row.get(2)?,
        prompt: row.get(3)?,
        provider: row.get(4)?,
        model: row.get(5)?,
        effort: row.get(6)?,
        schedule: row.get(7)?,
        zone: row.get(8)?,
        mode: row.get(9)?,
        rings: row.get(10)?,
        paused: row.get(11)?,
        missed_hours: row.get(12)?,
        next_at: row.get(13)?,
        delayed: row.get(14)?,
        created_at: row.get(15)?,
        updated_at: row.get(16)?,
        event: row
            .get::<_, Option<String>>(17)?
            .and_then(|text| serde_json::from_str(&text).ok()),
        made_by: row.get(18)?,
        edited_by: row.get(19)?,
        bot: row.get(20)?,
        wakes_bot: row.get(21)?,
    })
}

fn run_row(row: &rusqlite::Row) -> rusqlite::Result<Run> {
    Ok(Run {
        id: row.get(0)?,
        routine: row.get(1)?,
        due_at: row.get(2)?,
        started_at: row.get(3)?,
        ended_at: row.get(4)?,
        session: row.get(5)?,
        mode: row.get(6)?,
        outcome: row.get(7)?,
        summary: row.get(8)?,
        why: row.get(9)?,
        trigger: row.get(10)?,
        opened_at: row.get(11)?,
        items: list_of(row.get(12)?),
        left: list_of(row.get(13)?),
        body: row.get(14)?,
    })
}

/// What a new run is.
pub struct NewRun<'a> {
    pub routine: &'a str,
    pub due_at: u64,
    pub started_at: u64,
    pub mode: &'a str,
    pub outcome: &'a str,
    pub why: Option<&'a str>,
    pub trigger: Option<&'a str>,
    /// The user asked for it now.
    pub by_user: bool,
}

impl Store {
    /// Keeps a new routine; refused when its name is taken.
    pub fn add_routine(&self, routine: &Routine) -> Result<()> {
        if self.routine(&routine.name)?.is_some() {
            return Err(Error::Refused(format!(
                "there is a routine named {} already",
                routine.name
            )));
        }
        self.write_routine(routine, true)
    }

    /// Writes the routine as it is now; refused when another one has its name.
    pub fn update_routine(&self, routine: &Routine) -> Result<()> {
        if let Some(other) = self.routine(&routine.name)?
            && other.id != routine.id
        {
            return Err(Error::Refused(format!(
                "there is a routine named {} already",
                routine.name
            )));
        }
        self.write_routine(routine, false)
    }

    fn write_routine(&self, r: &Routine, new: bool) -> Result<()> {
        let event = r.event.as_ref().map(|event| event.to_string());
        let fields = params![
            r.id,
            r.name,
            r.project,
            r.prompt,
            r.provider,
            r.model,
            r.effort,
            r.schedule,
            r.zone,
            r.mode,
            r.rings,
            r.paused,
            r.missed_hours,
            r.next_at,
            r.delayed,
            r.created_at,
            r.updated_at,
            event,
            r.made_by,
            r.edited_by,
            r.bot,
            r.wakes_bot
        ];
        match new {
            true => self.connection.execute(
                &format!(
                    "INSERT INTO routines ({ROUTINE}) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, \
                     ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18, ?19, ?20, ?21, ?22)"
                ),
                fields,
            )?,
            // Who made it, the bot that owns it and whether it wakes that bot are said once, when it
            // is made: no edit changes them (`?19` is unused, the last two not given).
            false => self.connection.execute(
                "UPDATE routines SET name = ?2, project = ?3, prompt = ?4, provider = ?5, \
                 model = ?6, effort = ?7, schedule = ?8, zone = ?9, mode = ?10, rings = ?11, \
                 paused = ?12, missed_hours = ?13, next_at = ?14, delayed = ?15, \
                 created_at = ?16, updated_at = ?17, event = ?18, edited_by = ?20 WHERE id = ?1",
                &fields[..20],
            )?,
        };
        Ok(())
    }

    /// The routine of this id or name.
    pub fn routine(&self, key: &str) -> Result<Option<Routine>> {
        Ok(self
            .connection
            .query_row(
                &format!("SELECT {ROUTINE} FROM routines WHERE id = ?1 OR name = ?1"),
                params![key],
                routine_row,
            )
            .optional()?)
    }

    /// The routines, of one project or all, by name.
    pub fn routines(&self, project: Option<&str>) -> Result<Vec<Routine>> {
        let mut statement = self.connection.prepare_cached(&format!(
            "SELECT {ROUTINE} FROM routines WHERE ?1 IS NULL OR project = ?1 ORDER BY name"
        ))?;
        let rows = statement.query_map(params![project], routine_row)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// The earliest run due of every routine not paused: what the daemon waits for.
    pub fn next_routine_due(&self) -> Result<Option<u64>> {
        Ok(self.connection.query_row(
            "SELECT min(coalesce(min(next_at, held_at), next_at, held_at)) FROM routines \
             WHERE paused = 0",
            [],
            |row| row.get(0),
        )?)
    }

    /// Takes the run due at `due` and sets the next: false when another took it first.
    pub fn take_routine_due(&self, id: &str, due: u64, next: Option<u64>) -> Result<bool> {
        Ok(self.connection.execute(
            "UPDATE routines SET next_at = ?3, delayed = NULL WHERE id = ?1 AND next_at = ?2",
            params![id, due, next],
        )? == 1)
    }

    /// Moves the run due at `due` to `until`, saying why: false when it was taken meanwhile.
    pub fn delay_routine(&self, id: &str, due: u64, until: u64, why: &str) -> Result<bool> {
        Ok(self.connection.execute(
            "UPDATE routines SET next_at = ?3, delayed = ?4 WHERE id = ?1 AND next_at = ?2",
            params![id, due, until, why],
        )? == 1)
    }

    /// Forgets a routine and its runs; the sessions of its runs stay.
    pub fn remove_routine(&self, id: &str) -> Result<bool> {
        Ok(self
            .connection
            .execute("DELETE FROM routines WHERE id = ?1", params![id])?
            == 1)
    }

    pub fn add_routine_run(&self, new: &NewRun) -> Result<Run> {
        Ok(self.connection.query_row(
            &format!(
                "INSERT INTO routine_runs (routine, due_at, started_at, mode, outcome, why, \
                 trigger, by_user) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8) RETURNING {RUN}"
            ),
            params![
                new.routine,
                new.due_at,
                new.started_at,
                new.mode,
                new.outcome,
                new.why,
                new.trigger,
                new.by_user
            ],
            run_row,
        )?)
    }

    /// The run's session, once it started.
    pub fn set_routine_run_session(&self, run: u64, session: &str) -> Result<()> {
        self.connection.execute(
            "UPDATE routine_runs SET session = ?2 WHERE id = ?1",
            params![run, session],
        )?;
        Ok(())
    }

    /// Ends a run under way with its outcome: `None` when it was not under way any more.
    pub fn end_routine_run(
        &self,
        run: u64,
        outcome: &str,
        summary: Option<&str>,
        why: Option<&str>,
        at: u64,
    ) -> Result<Option<Run>> {
        self.end_routine_run_listing(run, outcome, summary, why, at, &Listed::default())
    }

    /// `end_routine_run`, with the list the result gave.
    pub fn end_routine_run_listing(
        &self,
        run: u64,
        outcome: &str,
        summary: Option<&str>,
        why: Option<&str>,
        at: u64,
        listed: &Listed,
    ) -> Result<Option<Run>> {
        let (items, left) = (
            serde_json::to_string(listed.items)?,
            serde_json::to_string(listed.left)?,
        );
        Ok(self
            .connection
            .query_row(
                &format!(
                    "UPDATE routine_runs SET outcome = ?2, summary = ?3, why = ?4, ended_at = ?5, \
                     items = ?6, left_items = ?7, body = ?8 \
                     WHERE id = ?1 AND outcome = 'running' RETURNING {RUN}"
                ),
                params![run, outcome, summary, why, at, items, left, listed.body],
                run_row,
            )
            .optional()?)
    }

    /// The last result the routine gave before the run `before`: the run it is compared with.
    /// A run that failed or was skipped gave none.
    pub fn routine_last_result(&self, routine: &str, before: u64) -> Result<Option<Run>> {
        Ok(self
            .connection
            .query_row(
                &format!(
                    "SELECT {RUN} FROM routine_runs WHERE routine = ?1 AND id < ?2 \
                     AND outcome IN ('something', 'nothing', 'goes_on') ORDER BY id DESC LIMIT 1"
                ),
                params![routine, before],
                run_row,
            )
            .optional()?)
    }

    /// The routine's runs, the last first, at most `limit`.
    pub fn routine_runs(&self, routine: &str, limit: usize) -> Result<Vec<Run>> {
        let mut statement = self.connection.prepare_cached(&format!(
            "SELECT {RUN} FROM routine_runs WHERE routine = ?1 ORDER BY id DESC LIMIT ?2"
        ))?;
        let rows = statement.query_map(params![routine, limit as i64], run_row)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Marks the run's result opened, once: `None` when there is no such run.
    pub fn open_routine_run(&self, run: u64, at: u64) -> Result<Option<Run>> {
        Ok(self
            .connection
            .query_row(
                &format!(
                    "UPDATE routine_runs SET opened_at = coalesce(opened_at, ?2) WHERE id = ?1 \
                     RETURNING {RUN}"
                ),
                params![run, at],
                run_row,
            )
            .optional()?)
    }

    /// How many results of the routine have something to say and were not opened.
    pub fn routine_unread(&self, routine: &str) -> Result<u64> {
        Ok(self.connection.query_row(
            "SELECT count(*) FROM routine_runs WHERE routine = ?1 AND opened_at IS NULL \
             AND outcome IN ('something', 'goes_on')",
            params![routine],
            |row| row.get(0),
        )?)
    }

    /// The run whose session this is, if it is one.
    pub fn routine_run_of(&self, session: &str) -> Result<Option<Run>> {
        Ok(self
            .connection
            .query_row(
                &format!(
                    "SELECT {RUN} FROM routine_runs WHERE session = ?1 ORDER BY id DESC LIMIT 1"
                ),
                params![session],
                run_row,
            )
            .optional()?)
    }

    /// The routine's runs that may still be under way, the last first: those running, and those
    /// whose work goes on (as long as their session is open, which the caller reads).
    pub fn routine_runs_under_way(&self, routine: &str) -> Result<Vec<Run>> {
        let mut statement = self.connection.prepare_cached(&format!(
            "SELECT {RUN} FROM routine_runs WHERE routine = ?1 \
             AND outcome IN ('running', 'goes_on') ORDER BY id DESC"
        ))?;
        let rows = statement.query_map(params![routine], run_row)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Every run under way.
    pub fn running_routine_runs(&self) -> Result<Vec<Run>> {
        let mut statement = self.connection.prepare_cached(&format!(
            "SELECT {RUN} FROM routine_runs WHERE outcome = 'running' ORDER BY id"
        ))?;
        let rows = statement.query_map([], run_row)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// What the routine's watch of an event last saw (the workflow runs it read), none before
    /// its first read.
    pub fn routine_seen(&self, id: &str) -> Result<Option<serde_json::Value>> {
        let seen: Option<Option<String>> = self
            .connection
            .query_row(
                "SELECT seen FROM routines WHERE id = ?1",
                params![id],
                |row| row.get(0),
            )
            .optional()?;
        Ok(seen
            .flatten()
            .and_then(|text| serde_json::from_str(&text).ok()))
    }

    pub fn set_routine_seen(&self, id: &str, seen: &serde_json::Value) -> Result<()> {
        self.connection.execute(
            "UPDATE routines SET seen = ?2 WHERE id = ?1",
            params![id, seen.to_string()],
        )?;
        Ok(())
    }

    /// Forgets what the routine's event saw and held: its event changed.
    pub fn reset_routine_event(&self, id: &str) -> Result<()> {
        self.connection.execute(
            "UPDATE routines SET seen = NULL, held_at = NULL, held = NULL WHERE id = ?1",
            params![id],
        )?;
        Ok(())
    }

    /// Holds what an event said until `at` (its `not_before`), with what was held already: one
    /// held earlier keeps its time. The newest `HELD` are kept, and a first line says how many
    /// earlier ones were let go; `said` may be such a line itself (`earlier`), which only counts.
    pub fn hold_routine_event(&self, id: &str, at: u64, said: &str) -> Result<()> {
        let held: Option<Option<String>> = self
            .connection
            .query_row(
                "SELECT held FROM routines WHERE id = ?1",
                params![id],
                |row| row.get(0),
            )
            .optional()?;
        let mut held: Vec<String> = held
            .flatten()
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default();
        let mut earlier = match held.first().and_then(|first| earlier_of(first)) {
            Some(earlier) => {
                held.remove(0);
                earlier
            }
            None => 0,
        };
        match earlier_of(said) {
            Some(more) => earlier += more,
            None => held.push(said.to_owned()),
        }
        if held.len() > HELD {
            let over = held.len() - HELD;
            held.drain(..over);
            earlier += over as u64;
        }
        if earlier > 0 {
            held.insert(0, self::earlier(earlier));
        }
        self.connection.execute(
            "UPDATE routines SET held_at = coalesce(held_at, ?2), held = ?3 WHERE id = ?1",
            params![id, at, serde_json::to_string(&held)?],
        )?;
        Ok(())
    }

    /// When each of the routine's runs since `since` started its session or woke its bot, the
    /// oldest first; `held`, for a routine whose events wait rather than are let go, counts too those
    /// given to a session still open, and not the runs the user asked for.
    pub fn routine_starts_since(&self, routine: &str, since: u64, held: bool) -> Result<Vec<u64>> {
        let mut statement = self.connection.prepare_cached(
            "SELECT started_at FROM routine_runs WHERE routine = ?1 AND started_at >= ?2 \
             AND (session IS NOT NULL OR outcome = 'woke' OR (?3 AND why LIKE ?4 || '%')) \
             AND NOT (?3 AND by_user) ORDER BY started_at",
        )?;
        let rows =
            statement.query_map(params![routine, since, held, DELIVERED], |row| row.get(0))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// When what is held for the routine is due, none while nothing is.
    pub fn routine_held_at(&self, id: &str) -> Result<Option<u64>> {
        let at: Option<Option<u64>> = self
            .connection
            .query_row(
                "SELECT held_at FROM routines WHERE id = ?1",
                params![id],
                |row| row.get(0),
            )
            .optional()?;
        Ok(at.flatten())
    }

    /// The routines whose held events are due at `now`, with when they were.
    pub fn routines_held_due(&self, now: u64) -> Result<Vec<(String, u64)>> {
        let mut statement = self.connection.prepare_cached(
            "SELECT id, held_at FROM routines WHERE held_at <= ?1 AND paused = 0",
        )?;
        let rows = statement.query_map(params![now], |row| Ok((row.get(0)?, row.get(1)?)))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Takes what was held until `at`: none when another took it first.
    pub fn take_routine_held(&self, id: &str, at: u64) -> Result<Option<Vec<String>>> {
        let held: Option<Option<String>> = self
            .connection
            .query_row(
                "SELECT held FROM routines WHERE id = ?1 AND held_at = ?2",
                params![id, at],
                |row| row.get(0),
            )
            .optional()?;
        let Some(held) = held else {
            return Ok(None);
        };
        let taken = self.connection.execute(
            "UPDATE routines SET held_at = NULL, held = NULL WHERE id = ?1 AND held_at = ?2",
            params![id, at],
        )? == 1;
        Ok(taken.then(|| {
            held.and_then(|text| serde_json::from_str(&text).ok())
                .unwrap_or_default()
        }))
    }

    /// The session may write nothing from now on: a read-only run's. Never cleared.
    pub fn set_read_only(&self, agent: &str) -> Result<()> {
        self.connection.execute(
            "UPDATE agents SET read_only = 1 WHERE id = ?1",
            params![agent],
        )?;
        Ok(())
    }

    /// Whether the session may write nothing; false for one Flottille has no row of.
    pub fn read_only(&self, agent: &str) -> Result<bool> {
        Ok(self
            .connection
            .query_row(
                "SELECT read_only FROM agents WHERE id = ?1",
                params![agent],
                |row| row.get(0),
            )
            .optional()?
            .unwrap_or(false))
    }

    /// The session is a routine's run, or one of its tree, from now on. Never cleared.
    pub fn set_routine_run_session_flag(&self, agent: &str) -> Result<()> {
        self.connection.execute(
            "UPDATE agents SET routine_run = 1 WHERE id = ?1",
            params![agent],
        )?;
        Ok(())
    }

    /// Whether the session is a routine's run or one of its tree; false for one Flottille has no
    /// row of.
    pub fn routine_run_session(&self, agent: &str) -> Result<bool> {
        Ok(self
            .connection
            .query_row(
                "SELECT routine_run FROM agents WHERE id = ?1",
                params![agent],
                |row| row.get(0),
            )
            .optional()?
            .unwrap_or(false))
    }

    /// The user wrote to a routine's run: the session is theirs from now on, a row of their
    /// sessions as any they started (#1893). `agent.claimed` says it, once: none for a session
    /// that was no routine's, or that the user already wrote to.
    pub fn claim_routine_session(&mut self, agent: &str) -> Result<Option<crate::protocol::Event>> {
        let transaction = self.connection.transaction()?;
        let project: Option<String> = transaction
            .query_row(
                "UPDATE agents SET routine = NULL WHERE id = ?1 AND routine IS NOT NULL \
                 RETURNING project",
                params![agent],
                |row| row.get(0),
            )
            .optional()?;
        let Some(project) = project else {
            return Ok(None);
        };
        let event = super::append_agent_event(
            &transaction,
            agent,
            "agent.claimed",
            serde_json::json!({"agent": agent, "project": project}),
        )?;
        transaction.commit()?;
        Ok(Some(event))
    }
}
