//! The bots in the store (`docs/bots.md`): their settings, and the removal of what each one had.
//! A bot's agent record is an agent's row of the same id, written with the agents'.

use rusqlite::{OptionalExtension, params};

use super::{Store, now_ms};
use crate::Result;
use crate::agent::GateMode;
use crate::bot::{Bot, BotTask, FaceStyle, Look, ModelLine, Models, Scope, TaskHandoff, TaskState};

/// A watch another machine holds for a task of a bot of this one (`docs/bots.md`, "Its tasks").
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WatchElsewhere {
    /// The key of the machine that holds it, as hex, and its id there.
    pub machine: String,
    pub id: String,
    pub bot: String,
    pub task: u64,
    /// Its source and what it watches, as that machine names it.
    pub source: String,
    pub named: String,
    /// What it waits for, as that machine last said it; `null` from one of before.
    pub waits: serde_json::Value,
}

const TASK: &str = "id, bot, title, state, sessions, pull, ticket, proof, reason, carded, \
    created_at, updated_at, woken_at, seen, handoff, proof_file, waits_for";

fn task_row(row: &rusqlite::Row) -> rusqlite::Result<BotTask> {
    let state: String = row.get(3)?;
    let sessions: String = row.get(4)?;
    Ok(BotTask {
        id: row.get(0)?,
        bot: row.get(1)?,
        title: row.get(2)?,
        state: TaskState::parse(&state).unwrap_or(TaskState::ToDo),
        sessions: serde_json::from_str(&sessions).unwrap_or_default(),
        pulls: links(row.get(5)?),
        tickets: links(row.get(6)?),
        proof: row.get(7)?,
        reason: row.get(8)?,
        carded: row.get(9)?,
        created_at: row.get(10)?,
        updated_at: row.get(11)?,
        woken_at: row.get(12)?,
        seen: serde_json::from_str(&row.get::<_, String>(13)?).unwrap_or_default(),
        handoff: row
            .get::<_, Option<String>>(14)?
            .and_then(|handoff| serde_json::from_str(&handoff).ok()),
        proof_file: row
            .get::<_, Option<String>>(15)?
            .and_then(|file| serde_json::from_str(&file).ok()),
        waits_for: row
            .get::<_, Option<String>>(16)?
            .and_then(|wait| serde_json::from_str(&wait).ok()),
    })
}

/// A task's pull requests or tickets, as its column keeps them: a JSON list since a task holds
/// several (#2126), one plain value as a task kept before. No migration: the columns are made by
/// a named migration, which runs after the numbered ones, so a numbered one could not change them.
fn links(kept: Option<String>) -> Vec<String> {
    let Some(kept) = kept.filter(|kept| !kept.trim().is_empty()) else {
        return Vec::new();
    };
    match serde_json::from_str::<Vec<String>>(&kept) {
        Ok(links) => links,
        Err(_) => vec![kept],
    }
}

/// The columns of a bot as they are written.
const BOT: &str = "id, name, role, look, mode, session_model, helper_model, machine, is_default, \
    created_at, updated_at, scope, stale_days, bot_model, bot_effort, session_effort, helper_effort, \
    show_work, ceiling, apart, account, session_provider, helper_provider, session_models, \
    helper_models";

/// The look a bot has: the one it was moved to, while the one it had is as it was then.
const LOOK: &str = "CASE WHEN look = moved_from THEN moved ELSE look END";

/// [`BOT`], as it is read.
fn bot_columns() -> String {
    BOT.replacen(" look,", &format!(" {LOOK},"), 1)
}

/// The column after [`BOT`] in a row read by `bot_row`: the provider the bot runs on, or is about to
/// (`Store::ask_next`), which its agent record alone keeps.
const PROVIDER: &str = "(SELECT coalesce(next_provider, provider) FROM agents \
    WHERE agents.id = bots.id)";

/// The condition that leaves the bots' agent records out of what lists, counts or sweeps the
/// sessions: a bot is in no project's tree.
pub(super) const NOT_A_BOT: &str = "id NOT IN (SELECT id FROM bots)";

/// What is kept of a list of models: its lines, or, for the helpers', that they follow the sessions',
/// with the former setting written beside it then, by which a former build's change of it is told.
#[derive(serde::Serialize, serde::Deserialize)]
#[serde(untagged)]
enum KeptList {
    Lines(Vec<ModelLine>),
    AsSessions { as_sessions: FormerSetting },
}

/// A provider, a model and an effort.
type FormerSetting = (Option<String>, Option<String>, Option<String>);

fn kept_list(kept: Option<String>) -> KeptList {
    kept.and_then(|kept| serde_json::from_str(&kept).ok())
        .unwrap_or(KeptList::Lines(Vec::new()))
}

fn helpers_former(models: &Models) -> FormerSetting {
    (
        models.helpers_provider.clone(),
        models.helpers.clone(),
        models.helpers_effort.clone(),
    )
}

/// The helpers' list as it is kept.
fn helpers_kept(models: &Models) -> Result<String> {
    let kept = match models.helpers_as_sessions {
        true => KeptList::AsSessions {
            as_sessions: helpers_former(models),
        },
        false => KeptList::Lines(models.helpers_models.clone()),
    };
    Ok(serde_json::to_string(&kept)?)
}

fn bot_row(row: &rusqlite::Row) -> rusqlite::Result<Bot> {
    let look: String = row.get(3)?;
    let mode: String = row.get(4)?;
    let mut models = Models {
        bot: row.get(13)?,
        bot_effort: row.get(14)?,
        sessions_effort: row.get(15)?,
        helpers_effort: row.get(16)?,
        sessions: row.get(5)?,
        helpers: row.get(6)?,
        sessions_provider: row.get(21)?,
        helpers_provider: row.get(22)?,
        bot_provider: row.get(25)?,
        ..Models::default()
    };
    match kept_list(row.get(23)?) {
        KeptList::Lines(lines) => models.sessions_models = lines,
        KeptList::AsSessions { .. } => {}
    }
    match kept_list(row.get(24)?) {
        KeptList::Lines(lines) => models.helpers_models = lines,
        // Unless a former build gave its helpers a model since.
        KeptList::AsSessions { as_sessions } => {
            models.helpers_as_sessions = as_sessions == helpers_former(&models);
        }
    }
    // A bot of before, or one a former build changed since.
    models.follow_former();
    Ok(Bot {
        id: row.get(0)?,
        name: row.get(1)?,
        role: row.get(2)?,
        look: serde_json::from_str(&look).unwrap_or(Look::Colour("#808080".to_owned())),
        mode: GateMode::parse(&mode).unwrap_or_default(),
        models,
        machine: row.get(7)?,
        default: row.get(8)?,
        created_at: row.get(9)?,
        updated_at: row.get(10)?,
        scope: serde_json::from_str(&row.get::<_, String>(11)?).unwrap_or(Scope::All),
        stale_days: row.get(12)?,
        show_work: row.get(17)?,
        ceiling: row.get(18)?,
        apart: row.get(19)?,
        account: row
            .get::<_, Option<String>>(20)?
            .filter(|account| !account.is_empty()),
    })
}

/// What `look` has the bot keep beside it of its face (`worn`): nothing when it is no face.
fn worn_by(look: &Look) -> Result<Option<String>> {
    Ok(match look {
        Look::Face { style, .. } => Some(serde_json::to_string(style)?),
        _ => None,
    })
}

/// The new pieces of the face of `look` (`pieces`), kept apart from what a former build writes.
fn pieces_of(look: &Look) -> Result<Option<String>> {
    let pieces = look.style().new_pieces();
    Ok((pieces != FaceStyle::default())
        .then(|| serde_json::to_string(&pieces))
        .transpose()?)
}

impl Store {
    /// Keeps a new bot, its picture with it when its look is one; a bot marked default unmarks
    /// the one that was.
    pub fn add_bot(&mut self, bot: &Bot, picture: Option<&[u8]>) -> Result<()> {
        let transaction = self.connection.transaction()?;
        if bot.default {
            transaction.execute("UPDATE bots SET is_default = 0", [])?;
        }
        transaction.execute(
            &format!(
                "INSERT INTO bots ({BOT}, picture, worn, pieces, moved_from) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, \
                 ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18, ?19, ?20, ?21, ?22, ?23, ?24, ?25, \
                 ?26, ?27, ?28, '')"
            ),
            params![
                bot.id,
                bot.name,
                bot.role,
                serde_json::to_string(&bot.look)?,
                bot.mode.as_str(),
                bot.models.sessions,
                bot.models.helpers,
                bot.machine,
                bot.default,
                bot.created_at,
                bot.updated_at,
                serde_json::to_string(&bot.scope)?,
                bot.stale_days,
                bot.models.bot,
                bot.models.bot_effort,
                bot.models.sessions_effort,
                bot.models.helpers_effort,
                bot.show_work,
                bot.ceiling,
                bot.apart,
                bot.account.as_deref().unwrap_or_default(),
                bot.models.sessions_provider,
                bot.models.helpers_provider,
                serde_json::to_string(&bot.models.sessions_models)?,
                helpers_kept(&bot.models)?,
                picture,
                worn_by(&bot.look)?,
                pieces_of(&bot.look)?,
            ],
        )?;
        transaction.commit()?;
        Ok(())
    }

    /// Writes the bot's settings as they are now, its picture too when `picture` is given (`None`
    /// inside clears it); a bot marked default unmarks the one that was. What its face wears is kept
    /// beside its look too, and stays while it is no face.
    pub fn update_bot(&mut self, bot: &Bot, picture: Option<Option<&[u8]>>) -> Result<()> {
        let transaction = self.connection.transaction()?;
        if bot.default {
            transaction.execute(
                "UPDATE bots SET is_default = 0 WHERE id != ?1",
                params![bot.id],
            )?;
        }
        transaction.execute(
            // One whose look did not change keeps the one it had before it was moved.
            &format!(
                "UPDATE bots SET name = ?2, role = ?3, \
             look = CASE WHEN {LOOK} = ?4 THEN look ELSE ?4 END, mode = ?5, session_model = ?6, \
             helper_model = ?7, machine = ?8, is_default = ?9, updated_at = ?10, scope = ?11, \
             stale_days = ?12, bot_model = ?13, bot_effort = ?14, session_effort = ?15, \
             helper_effort = ?16, show_work = ?17, ceiling = ?18, \
             apart = ?19, account = ?21, session_provider = ?22, helper_provider = ?23, \
             session_models = ?24, helper_models = ?25, pieces = COALESCE(?26, pieces), \
             worn = CASE ?20 WHEN '{{}}' THEN COALESCE(worn, '{{}}') ELSE COALESCE(?20, worn) END \
             WHERE id = ?1"
            ),
            params![
                bot.id,
                bot.name,
                bot.role,
                serde_json::to_string(&bot.look)?,
                bot.mode.as_str(),
                bot.models.sessions,
                bot.models.helpers,
                bot.machine,
                bot.default,
                now_ms(),
                serde_json::to_string(&bot.scope)?,
                bot.stale_days,
                bot.models.bot,
                bot.models.bot_effort,
                bot.models.sessions_effort,
                bot.models.helpers_effort,
                bot.show_work,
                bot.ceiling,
                bot.apart,
                worn_by(&bot.look)?,
                bot.account.as_deref().unwrap_or_default(),
                bot.models.sessions_provider,
                bot.models.helpers_provider,
                serde_json::to_string(&bot.models.sessions_models)?,
                helpers_kept(&bot.models)?,
                pieces_of(&bot.look)?,
            ],
        )?;
        if let Some(picture) = picture {
            transaction.execute(
                "UPDATE bots SET picture = ?2 WHERE id = ?1",
                params![bot.id, picture],
            )?;
        }
        transaction.commit()?;
        Ok(())
    }

    /// The bots of before the accounts were theirs to choose: which one each runs on is not said.
    pub fn bots_with_no_account_said(&self) -> Result<Vec<String>> {
        let mut statement = self
            .connection
            .prepare_cached("SELECT id FROM bots WHERE account IS NULL")?;
        let rows = statement.query_map([], |row| row.get(0))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Says the account the bot runs on: its name, `None` for the active one.
    pub fn say_bot_account(&mut self, id: &str, account: Option<&str>) -> Result<()> {
        self.connection.execute(
            "UPDATE bots SET account = ?2 WHERE id = ?1",
            params![id, account.unwrap_or_default()],
        )?;
        Ok(())
    }

    /// Puts the bot's agent record in the main checkout of `project`, with these instructions:
    /// what its next process starts on.
    pub fn place_bot_record(
        &mut self,
        id: &str,
        project: &str,
        folder: &std::path::Path,
        instructions: &str,
    ) -> Result<()> {
        self.connection.execute(
            "UPDATE agents SET project = ?2, workspace = NULL, folder = ?3, instructions = ?4, \
             updated_at = ?5 WHERE id = ?1 AND id IN (SELECT id FROM bots)",
            params![
                id,
                project,
                super::path_text(folder)?,
                instructions,
                now_ms()
            ],
        )?;
        Ok(())
    }

    /// The bots' agent records, the oldest first: what counts a bot where a session would be
    /// counted (an account in use, a question waiting, the tools of a project), since no list of
    /// sessions holds them.
    pub fn bot_records(&self) -> Result<Vec<crate::agent::Agent>> {
        let mut statement = self.connection.prepare_cached(&format!(
            "SELECT {}, {} FROM agents WHERE id IN (SELECT id FROM bots) ORDER BY created_at, id",
            super::AGENT_COLUMNS,
            super::OTHER_ACCOUNTS
        ))?;
        let rows = statement.query_map([], super::agent_row)?;
        rows.map(|row| row?).collect()
    }

    pub fn bot(&self, id: &str) -> Result<Option<Bot>> {
        let mut statement = self.connection.prepare_cached(&format!(
            "SELECT {}, {PROVIDER} FROM bots WHERE id = ?1",
            bot_columns()
        ))?;
        Ok(statement.query_row(params![id], bot_row).optional()?)
    }

    /// Every bot, the oldest first.
    pub fn bots(&self) -> Result<Vec<Bot>> {
        let mut statement = self.connection.prepare_cached(&format!(
            "SELECT {}, {PROVIDER} FROM bots ORDER BY created_at, id",
            bot_columns()
        ))?;
        let rows = statement.query_map([], bot_row)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// The bots whose face was not moved to the new pieces yet, nor found to have nothing to move.
    pub fn bots_not_moved(&self) -> Result<Vec<Bot>> {
        let mut statement = self.connection.prepare_cached(&format!(
            "SELECT {}, {PROVIDER} FROM bots WHERE moved_from IS NULL",
            bot_columns()
        ))?;
        let rows = statement.query_map([], bot_row)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Gives a bot the look its own was moved to, once, the one it had kept beside it: a build of
    /// before that runs on this store reads that one. None when there was nothing to move.
    pub fn move_bot(&mut self, id: &str, to: Option<&Look>) -> Result<()> {
        let to = to.map(serde_json::to_string).transpose()?;
        self.connection.execute(
            "UPDATE bots SET moved = ?2, moved_from = CASE WHEN ?2 IS NULL THEN '' ELSE look END \
             WHERE id = ?1 AND moved_from IS NULL",
            params![id, to],
        )?;
        Ok(())
    }

    /// What the bot's face wears, or wore before it was given another look (`docs/bots.md`, "Its
    /// look"): `None` for a bot of before, whose face was never chosen nor given.
    pub fn bot_worn(&self, id: &str) -> Result<Option<FaceStyle>> {
        let kept = self
            .connection
            .query_row(
                "SELECT worn, pieces FROM bots WHERE id = ?1",
                params![id],
                |row| {
                    Ok((
                        row.get::<_, Option<String>>(0)?,
                        row.get::<_, Option<String>>(1)?,
                    ))
                },
            )
            .optional()?;
        let Some((Some(worn), pieces)) = kept else {
            return Ok(None);
        };
        let read = |kept: &str| serde_json::from_str::<FaceStyle>(kept).unwrap_or_default();
        // A former build that ran meanwhile dropped the new pieces from what it wrote.
        let pieces = pieces.as_deref().map(read).unwrap_or_default();
        Ok(Some(read(&worn).over(&pieces)))
    }

    /// The bot's picture, when it has one.
    pub fn bot_picture(&self, id: &str) -> Result<Option<Vec<u8>>> {
        Ok(self
            .connection
            .query_row(
                "SELECT picture FROM bots WHERE id = ?1",
                params![id],
                |row| row.get::<_, Option<Vec<u8>>>(0),
            )
            .optional()?
            .flatten())
    }

    /// The bot's notebook: its text, empty when it wrote none; `None` when there is no such bot.
    pub fn bot_notebook(&self, id: &str) -> Result<Option<String>> {
        Ok(self
            .connection
            .query_row(
                "SELECT notebook FROM bots WHERE id = ?1",
                params![id],
                |row| row.get(0),
            )
            .optional()?)
    }

    /// Replaces the bot's notebook with `text`. Whether there was such a bot.
    pub fn set_bot_notebook(&mut self, id: &str, text: &str) -> Result<bool> {
        let changed = self.connection.execute(
            "UPDATE bots SET notebook = ?2 WHERE id = ?1",
            params![id, text],
        )?;
        Ok(changed > 0)
    }

    /// Where the bot stands with a message of the user's it has not answered (`bot_tell`): `None`
    /// when it owes nothing, or there is no such bot.
    pub fn bot_owed(&self, id: &str) -> Result<Option<String>> {
        Ok(self
            .connection
            .query_row("SELECT owed FROM bots WHERE id = ?1", params![id], |row| {
                row.get::<_, Option<String>>(0)
            })
            .optional()?
            .flatten())
    }

    /// Sets where the bot stands with a message of the user's it has not answered; `None` once
    /// it is answered.
    pub fn set_bot_owed(&mut self, id: &str, owed: Option<&str>) -> Result<()> {
        self.connection
            .execute("UPDATE bots SET owed = ?2 WHERE id = ?1", params![id, owed])?;
        Ok(())
    }

    /// Keeps a new task of the bot `bot`, `to do` unless `state` says otherwise: the task as kept,
    /// its id given.
    pub fn add_bot_task(&mut self, bot: &str, title: &str, state: TaskState) -> Result<BotTask> {
        let now = now_ms();
        self.connection.execute(
            "INSERT INTO bot_tasks (bot, title, state, created_at, updated_at) \
             VALUES (?1, ?2, ?3, ?4, ?4)",
            params![bot, title, state.as_str(), now],
        )?;
        let id = self.connection.last_insert_rowid() as u64;
        Ok(self.bot_task(id)?.expect("the task was just kept"))
    }

    /// The task `id`, whichever bot's it is.
    pub fn bot_task(&self, id: u64) -> Result<Option<BotTask>> {
        Ok(self
            .connection
            .query_row(
                &format!("SELECT {TASK} FROM bot_tasks WHERE id = ?1"),
                params![id],
                task_row,
            )
            .optional()?)
    }

    /// The tasks of the bot `bot`, the oldest first.
    pub fn bot_tasks(&self, bot: &str) -> Result<Vec<BotTask>> {
        let mut statement = self.connection.prepare(&format!(
            "SELECT {TASK} FROM bot_tasks WHERE bot = ?1 ORDER BY id"
        ))?;
        let rows = statement.query_map(params![bot], task_row)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Writes the task as it is now, its time of change with it.
    pub fn put_bot_task(&mut self, task: &BotTask) -> Result<()> {
        self.connection.execute(
            "UPDATE bot_tasks SET title = ?2, state = ?3, sessions = ?4, pull = ?5, ticket = ?6, \
             proof = ?7, reason = ?8, carded = ?9, updated_at = ?10, proof_file = ?11, \
             waits_for = ?12 WHERE id = ?1",
            params![
                task.id,
                task.title,
                task.state.as_str(),
                serde_json::to_string(&task.sessions)?,
                serde_json::to_string(&task.pulls)?,
                serde_json::to_string(&task.tickets)?,
                task.proof,
                task.reason,
                task.carded,
                task.updated_at,
                task.proof_file
                    .as_ref()
                    .map(serde_json::to_string)
                    .transpose()?,
                task.waits_for
                    .as_ref()
                    .map(serde_json::to_string)
                    .transpose()?,
            ],
        )?;
        Ok(())
    }

    /// The open tasks of every bot, the oldest first: what the watch of tasks that do not move
    /// reads.
    pub fn open_bot_tasks(&self) -> Result<Vec<BotTask>> {
        let mut statement = self.connection.prepare_cached(&format!(
            "SELECT {TASK} FROM bot_tasks WHERE state NOT IN ('done', 'dropped') ORDER BY id"
        ))?;
        let rows = statement.query_map([], task_row)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// The tasks of every bot that are open, or were done since `since`, the oldest first.
    pub fn bot_tasks_open_or_done_since(&self, since: u64) -> Result<Vec<BotTask>> {
        let mut statement = self.connection.prepare_cached(&format!(
            "SELECT {TASK} FROM bot_tasks WHERE state NOT IN ('done', 'dropped') \
             OR (state = 'done' AND updated_at >= ?1) ORDER BY id"
        ))?;
        let rows = statement.query_map(params![since], task_row)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Notes that the bot was woken at `at` for its task `id`, which did not move: nothing else of
    /// the task changes, its time of change included.
    pub fn bot_task_woken(&mut self, id: u64, at: u64) -> Result<()> {
        self.connection.execute(
            "UPDATE bot_tasks SET woken_at = ?2 WHERE id = ?1",
            params![id, at],
        )?;
        Ok(())
    }

    /// Notes that the bot was told how long its task `id` has waited for someone else: nothing else
    /// of the task changes, its time of change included.
    pub fn bot_task_wait_told(&mut self, id: u64) -> Result<()> {
        self.connection.execute(
            "UPDATE bot_tasks SET waits_for = json_set(waits_for, '$.told', json('true')) \
             WHERE id = ?1 AND waits_for IS NOT NULL",
            params![id],
        )?;
        Ok(())
    }

    /// Keeps the last turn seen of each session attached to the task `id`: nothing else of the
    /// task changes, its time of change included.
    pub fn bot_task_seen(
        &mut self,
        id: u64,
        seen: &std::collections::BTreeMap<String, u64>,
    ) -> Result<()> {
        self.connection.execute(
            "UPDATE bot_tasks SET seen = ?2 WHERE id = ?1",
            params![id, serde_json::to_string(seen)?],
        )?;
        Ok(())
    }

    /// Keeps the handoff of the task `id` (#2077): nothing else of the task changes, its time of
    /// change included.
    pub fn bot_task_handoff(&mut self, id: u64, handoff: Option<&TaskHandoff>) -> Result<()> {
        let handoff = handoff.map(serde_json::to_string).transpose()?;
        self.connection.execute(
            "UPDATE bot_tasks SET handoff = ?2 WHERE id = ?1",
            params![id, handoff],
        )?;
        Ok(())
    }

    /// Keeps `watch`, which another machine holds for a task of a bot of this one.
    pub fn keep_task_watch(&mut self, watch: &WatchElsewhere) -> Result<()> {
        self.connection.execute(
            "INSERT OR REPLACE INTO task_watches (machine, id, bot, task, source, named, \
             waits) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![
                watch.machine,
                watch.id,
                watch.bot,
                watch.task as i64,
                watch.source,
                watch.named,
                watch.waits.to_string()
            ],
        )?;
        Ok(())
    }

    /// Forgets the watch `id` of the machine of key `machine`.
    pub fn forget_task_watch(&mut self, machine: &str, id: &str) -> Result<()> {
        self.connection.execute(
            "DELETE FROM task_watches WHERE machine = ?1 AND id = ?2",
            params![machine, id],
        )?;
        Ok(())
    }

    /// Forgets the watches other machines hold for the session `agent` itself, for no task.
    pub fn forget_session_watches(&mut self, agent: &str) -> Result<()> {
        self.connection.execute(
            "DELETE FROM task_watches WHERE bot = ?1 AND task = 0",
            params![agent],
        )?;
        Ok(())
    }

    /// The watches other machines hold for the task `task` of `bot`.
    pub fn task_watches(&self, bot: &str, task: u64) -> Result<Vec<WatchElsewhere>> {
        let mut statement = self.connection.prepare_cached(
            "SELECT machine, id, source, named, waits FROM task_watches \
             WHERE bot = ?1 AND task = ?2 ORDER BY rowid",
        )?;
        let rows = statement.query_map(params![bot, task as i64], |row| {
            Ok(WatchElsewhere {
                machine: row.get(0)?,
                id: row.get(1)?,
                bot: bot.to_owned(),
                task,
                source: row.get(2)?,
                named: row.get(3)?,
                waits: row
                    .get::<_, Option<String>>(4)?
                    .and_then(|waits| serde_json::from_str(&waits).ok())
                    .unwrap_or_default(),
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// The routines `bot` owned, a bot of another machine that is gone, are owned by nobody.
    pub fn release_routines(&mut self, bot: &str) -> Result<()> {
        self.connection.execute(
            "UPDATE routines SET bot = NULL WHERE bot = ?1",
            params![bot],
        )?;
        Ok(())
    }

    /// Removes the bot, its settings, its agent record and everything kept of it, its
    /// conversation included, in one transaction. Whether there was one.
    pub fn remove_bot(&mut self, id: &str) -> Result<bool> {
        let transaction = self.connection.transaction()?;
        let removed = transaction.execute("DELETE FROM bots WHERE id = ?1", params![id])?;
        transaction.execute("DELETE FROM bot_tasks WHERE bot = ?1", params![id])?;
        transaction.execute("DELETE FROM task_watches WHERE bot = ?1", params![id])?;
        transaction.execute("DELETE FROM bot_listens WHERE bot = ?1", params![id])?;
        transaction.execute("DELETE FROM follow_agents WHERE agent = ?1", params![id])?;
        // Nobody waits for what became of its calls, but a session it was starting on another
        // machine is let go there once it is known.
        transaction.execute(
            "DELETE FROM asked_calls WHERE agent = ?1 AND tool != 'agent_launch'",
            params![id],
        )?;
        // Its own memory, which nobody else reads; what it noted in a project's stays there.
        transaction.execute("DELETE FROM memory_entries WHERE bot = ?1", params![id])?;
        transaction.execute("DELETE FROM memory_note_ends WHERE agent = ?1", params![id])?;
        // Its helpers, its agent record's children, go with it, before it.
        let seqs: Vec<i64> = {
            let mut statement = transaction.prepare(
                "SELECT seq FROM agent_events WHERE agent = ?1 \
                 OR agent IN (SELECT id FROM agents WHERE parent = ?1)",
            )?;
            let rows = statement.query_map(params![id], |row| row.get(0))?;
            rows.collect::<rusqlite::Result<_>>()?
        };
        // The sessions it launched stay, the user's alone: nothing records the bot any more.
        transaction.execute(
            "UPDATE agents SET launched_by = NULL, led = 0 WHERE launched_by = ?1",
            params![id],
        )?;
        transaction.execute(
            "UPDATE agents SET detached_from = NULL WHERE detached_from = ?1",
            params![id],
        )?;
        // Its routines stay, the user's: owned by nobody, made and edited by no agent any more.
        transaction.execute("UPDATE routines SET bot = NULL WHERE bot = ?1", params![id])?;
        transaction.execute(
            "UPDATE routines SET made_by = NULL WHERE made_by = ?1",
            params![id],
        )?;
        transaction.execute(
            "UPDATE routines SET edited_by = NULL WHERE edited_by = ?1",
            params![id],
        )?;
        // What its agent record holds goes with it: every table of an agent's cascades.
        transaction.execute("DELETE FROM agents WHERE parent = ?1", params![id])?;
        transaction.execute("DELETE FROM agents WHERE id = ?1", params![id])?;
        {
            // A call of its that was refused or failed is counted beside its event, which the
            // count references: it goes first.
            let mut unserved = transaction.prepare("DELETE FROM unserved_calls WHERE seq = ?1")?;
            let mut statement = transaction.prepare("DELETE FROM events WHERE seq = ?1")?;
            for seq in seqs {
                unserved.execute(params![seq])?;
                statement.execute(params![seq])?;
            }
        }
        transaction.commit()?;
        Ok(removed > 0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent::{Agent, AgentState, Choices};

    fn bot(id: &str, default: bool) -> Bot {
        Bot {
            id: id.to_owned(),
            name: format!("bot {id}"),
            role: String::new(),
            look: Look::Colour("#3b82f6".to_owned()),
            mode: GateMode::Ask,
            models: Models::default(),
            scope: Scope::Projects(vec!["app".to_owned(), "site".to_owned()]),
            machine: None,
            default,
            stale_days: crate::bot::STALE_DAYS,
            show_work: false,
            ceiling: crate::bot::CEILING,
            apart: false,
            account: None,
            created_at: 1,
            updated_at: 1,
        }
    }

    /// The agent record of the bot `id`: a root of `app` in its main checkout.
    fn record(id: &str) -> Agent {
        Agent {
            id: id.to_owned(),
            provider: "claude".to_owned(),
            role: "bot".to_owned(),
            parent: None,
            depth: 0,
            epoch: 0,
            title: None,
            titled_by: None,
            brief: None,
            reported_at: None,
            quiet_turns: 0,
            waiting_on_answer: false,
            project: "app".to_owned(),
            workspace: None,
            folder: "/work/app".into(),
            state: AgentState::Idle,
            state_reason: None,
            created_at: 1,
            updated_at: 1,
            active_at: None,
            exchanged_at: None,
            ended_at: None,
            chosen: Choices::default(),
            taken: Choices::default(),
            pending: Choices::default(),
            native_id: None,
            agent_version: None,
            reopens: false,
            images: None,
            gate_mode: GateMode::Ask,
            launched_by: None,
            led: false,
            detached_from: None,
            account: None,
            other_accounts: Default::default(),
            routine: None,
            pinned: false,
            instructions: String::new(),
            tools: Vec::new(),
        }
    }

    fn store() -> (tempfile::TempDir, Store) {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(&dir.path().join("store.db")).unwrap();
        (dir, store)
    }

    #[test]
    fn a_bot_reads_back_as_it_was_kept() {
        let (_dir, mut store) = store();
        store.add_bot(&bot("b1", false), None).unwrap();
        assert_eq!(store.bot("b1").unwrap(), Some(bot("b1", false)));
        assert_eq!(store.bots().unwrap(), vec![bot("b1", false)]);
    }

    #[test]
    fn a_bots_provider_is_its_agents_and_those_of_what_it_launches_are_its_settings() {
        let (_dir, mut store) = store();
        let mut kept = bot("b1", false);
        kept.models.sessions_provider = Some("codex".to_owned());
        store.add_bot(&kept, None).unwrap();
        store
            .create_agent(&record("b1"), ("bot.created", serde_json::json!({})))
            .unwrap();
        // A write of the bot changes no provider of its own.
        kept.models.bot_provider = Some("opencode".to_owned());
        kept.models.helpers_provider = Some("opencode".to_owned());
        store.update_bot(&kept, None).unwrap();
        let models = store.bot("b1").unwrap().unwrap().models;
        assert_eq!(models.bot_provider.as_deref(), Some("claude"));
        assert_eq!(models.sessions_provider.as_deref(), Some("codex"));
        assert_eq!(models.helpers_provider.as_deref(), Some("opencode"));
        // The one it is about to run on is the one its settings say.
        let next = crate::store::Next {
            provider: Some("codex".to_owned()),
            account: "Default".to_owned(),
        };
        assert!(store.ask_next("b1", &next).unwrap());
        let models = store.bot("b1").unwrap().unwrap().models;
        assert_eq!(models.bot_provider.as_deref(), Some("codex"));
    }

    #[test]
    fn a_bot_of_before_has_a_list_of_the_one_model_its_settings_have() {
        let (_dir, mut store) = store();
        store.add_bot(&bot("b1", false), None).unwrap();
        // As a former build writes it.
        let former = "UPDATE bots SET session_model = ?1, session_provider = 'claude', \
            session_effort = 'high' WHERE id = 'b1'";
        store.connection.execute(former, ["opus"]).unwrap();
        let null = "UPDATE bots SET session_models = NULL, helper_models = NULL";
        store.connection.execute(null, []).unwrap();
        let mut kept = store.bot("b1").unwrap().unwrap();
        let line = |model: &str, effort: Option<&str>| ModelLine {
            provider: Some("claude".into()),
            model: model.into(),
            effort: effort.map(str::to_owned),
            what_for: None,
        };
        assert_eq!(kept.models.sessions_models, [line("opus", Some("high"))]);

        // A list is kept with its first line where a former build reads it, and one it changes
        // meanwhile keeps the rest.
        kept.models.sessions_models = vec![line("haiku", None), line("opus", Some("high"))];
        kept.models.lead_former();
        store.update_bot(&kept, None).unwrap();
        let read = "SELECT session_model FROM bots WHERE id = 'b1'";
        let model: String = store
            .connection
            .query_row(read, [], |row| row.get(0))
            .unwrap();
        assert_eq!(model, "haiku");
        assert_eq!(store.bot("b1").unwrap().unwrap(), kept_now(&store, &kept));
        store.connection.execute(former, ["sonnet"]).unwrap();
        let models = store.bot("b1").unwrap().unwrap().models;
        assert_eq!(
            models.sessions_models,
            [line("sonnet", Some("high")), line("opus", Some("high"))]
        );
    }

    #[test]
    fn helpers_as_its_sessions_stay_so_until_a_former_build_gives_them_a_model() {
        let (_dir, mut store) = store();
        let mut kept = bot("b1", false);
        kept.models.sessions = Some("opus".into());
        kept.models.helpers_as_sessions = true;
        kept.models.follow_former();
        store.add_bot(&kept, None).unwrap();
        let helpers = "SELECT helper_model FROM bots WHERE id = 'b1'";
        let former: String = store
            .connection
            .query_row(helpers, [], |row| row.get(0))
            .unwrap();
        assert_eq!(former, "opus", "what a former build launches a helper on");

        // It changes the sessions' alone: the helpers follow.
        let sessions = "UPDATE bots SET session_model = 'haiku'";
        store.connection.execute(sessions, []).unwrap();
        let models = store.bot("b1").unwrap().unwrap().models;
        assert!(models.helpers_as_sessions);
        assert_eq!(models.list(false)[0].model, "haiku");

        let helpers = "UPDATE bots SET helper_model = 'sonnet'";
        store.connection.execute(helpers, []).unwrap();
        let models = store.bot("b1").unwrap().unwrap().models;
        assert!(!models.helpers_as_sessions);
        assert_eq!(models.helpers_models[0].model, "sonnet");
    }

    /// `bot` with the time of its last write.
    fn kept_now(store: &Store, bot: &Bot) -> Bot {
        Bot {
            updated_at: store.bot(&bot.id).unwrap().unwrap().updated_at,
            ..bot.clone()
        }
    }

    #[test]
    fn a_bots_scope_is_kept_as_it_is_set() {
        let (_dir, mut store) = store();
        store.add_bot(&bot("b1", false), None).unwrap();
        let all = Bot {
            scope: Scope::All,
            ..bot("b1", false)
        };
        store.update_bot(&all, None).unwrap();
        assert_eq!(store.bot("b1").unwrap().unwrap().scope, Scope::All);
    }

    #[test]
    fn a_bots_notebook_starts_empty_and_a_change_of_its_settings_keeps_it() {
        let (_dir, mut store) = store();
        store.add_bot(&bot("b1", false), None).unwrap();
        assert_eq!(store.bot_notebook("b1").unwrap().as_deref(), Some(""));

        assert!(store.set_bot_notebook("b1", "Next: the export.").unwrap());
        store.update_bot(&bot("b1", true), None).unwrap();

        assert_eq!(
            store.bot_notebook("b1").unwrap().as_deref(),
            Some("Next: the export.")
        );
        assert_eq!(store.bot_notebook("b2").unwrap(), None);
        assert!(!store.set_bot_notebook("b2", "x").unwrap());
    }

    #[test]
    fn a_bots_tasks_are_its_own_and_go_with_it() {
        let (_dir, mut store) = store();
        store.add_bot(&bot("b1", false), None).unwrap();
        store.add_bot(&bot("b2", false), None).unwrap();
        let mut task = store
            .add_bot_task("b1", "Fix the login", TaskState::ToDo)
            .unwrap();
        let other = store
            .add_bot_task("b2", "Add the export", TaskState::InProgress)
            .unwrap();
        assert_ne!(task.id, other.id);
        assert_eq!(task.state, TaskState::ToDo);
        assert!(task.sessions.is_empty() && !task.carded);

        task.state = TaskState::Done;
        task.sessions = vec!["s1".into(), "s2".into()];
        task.proof = Some("logo.svg".into());
        task.proof_file = Some(crate::bot::ProofFile {
            shown: 12,
            name: "logo.svg".into(),
        });
        task.carded = true;
        task.waits_for = Some(crate::bot::TaskWait {
            by: vec!["Maya".into(), "Noor".into()],
            why: "review of #12".into(),
            since: 7,
            told: false,
        });
        store.put_bot_task(&task).unwrap();
        store.bot_task_wait_told(task.id).unwrap();
        task.waits_for.as_mut().unwrap().told = true;
        store.bot_task_wait_told(other.id).unwrap();
        assert_eq!(store.bot_task(task.id).unwrap().as_ref(), Some(&task));
        assert_eq!(store.bot_tasks("b1").unwrap(), vec![task.clone()]);

        assert!(store.remove_bot("b1").unwrap());
        assert_eq!(store.bot_task(task.id).unwrap(), None);
        assert_eq!(store.bot_tasks("b2").unwrap(), vec![other]);
    }

    #[test]
    fn a_task_holds_several_pull_requests_and_tickets_and_one_kept_before_reads_as_one() {
        let (_dir, mut store) = store();
        store.add_bot(&bot("b1", false), None).unwrap();
        let mut task = store
            .add_bot_task("b1", "Admin dashboards", TaskState::ToDo)
            .unwrap();
        assert!(task.pulls.is_empty() && task.tickets.is_empty());
        task.pulls = vec!["#7".into(), "https://forge.example/app/pull/8".into()];
        task.tickets = vec!["ABC-12".into(), "ABC-13".into()];
        store.put_bot_task(&task).unwrap();
        assert_eq!(store.bot_task(task.id).unwrap().as_ref(), Some(&task));

        // A task kept by a former build holds one plain value in each.
        store
            .connection
            .execute(
                "UPDATE bot_tasks SET pull = '#7', ticket = 'ABC-12' WHERE id = ?1",
                params![task.id],
            )
            .unwrap();
        let kept = store.bot_task(task.id).unwrap().unwrap();
        assert_eq!(kept.pulls, vec!["#7".to_owned()]);
        assert_eq!(kept.tickets, vec!["ABC-12".to_owned()]);
    }

    #[test]
    fn one_bot_at_most_is_the_default() {
        let (_dir, mut store) = store();
        store.add_bot(&bot("b1", true), None).unwrap();
        store.add_bot(&bot("b2", true), None).unwrap();
        assert!(!store.bot("b1").unwrap().unwrap().default);
        store.update_bot(&bot("b1", true), None).unwrap();
        assert!(store.bot("b1").unwrap().unwrap().default);
        assert!(!store.bot("b2").unwrap().unwrap().default);
    }

    #[test]
    fn a_bots_agent_record_is_in_no_list_of_sessions() {
        let (_dir, mut store) = store();
        store.add_bot(&bot("b1", false), None).unwrap();
        store
            .create_agent(&record("b1"), ("bot.created", serde_json::json!({})))
            .unwrap();
        store
            .create_agent(&record("s1"), ("agent.created", serde_json::json!({})))
            .unwrap();
        let ids = |agents: Vec<Agent>| agents.into_iter().map(|a| a.id).collect::<Vec<_>>();
        assert_eq!(ids(store.agents().unwrap()), ["s1"]);
        assert_eq!(ids(store.live_agents().unwrap()), ["s1"]);
        assert_eq!(ids(store.live_tree_agents().unwrap()), ["s1"]);
        assert_eq!(ids(store.live_roots(None).unwrap()), ["s1"]);
        assert_eq!(ids(store.live_agents_and_stand_ins().unwrap()), ["s1"]);
        assert_eq!(store.running_and_failed().unwrap(), (0, 0));
        assert_eq!(store.agent("b1").unwrap().unwrap().id, "b1");
    }

    /// Every query that lists, counts or walks the agents, run against a live bot, a failed one
    /// kept to be resumed, a root and its child: each leaves the bots out on purpose (they are no
    /// sessions), but the bot's own tree, read for its page, and `bot_records`, which counts them
    /// where a session would be.
    #[test]
    fn every_list_count_and_tree_query_is_checked_against_a_bot() {
        let (_dir, mut store) = store();
        store.add_bot(&bot("b1", false), None).unwrap();
        store.add_bot(&bot("b2", false), None).unwrap();
        store
            .create_agent(&record("b1"), ("bot.created", serde_json::json!({})))
            .unwrap();
        let failed = Agent {
            state: AgentState::Failed,
            reopens: true,
            native_id: Some("n2".into()),
            ended_at: Some(2),
            ..record("b2")
        };
        store
            .create_agent(&failed, ("bot.created", serde_json::json!({})))
            .unwrap();
        store
            .create_agent(&record("s1"), ("agent.created", serde_json::json!({})))
            .unwrap();
        let child = Agent {
            parent: Some("s1".into()),
            depth: 1,
            ..record("c1")
        };
        store
            .create_agent(&child, ("agent.created", serde_json::json!({})))
            .unwrap();
        let ended = Agent {
            state: AgentState::Ended,
            reopens: true,
            native_id: Some("n3".into()),
            ended_at: Some(3),
            ..record("s2")
        };
        store
            .create_agent(&ended, ("agent.created", serde_json::json!({})))
            .unwrap();
        let ids = |agents: Vec<Agent>| {
            let mut ids: Vec<String> = agents.into_iter().map(|a| a.id).collect();
            ids.sort();
            ids
        };
        let all: Vec<String> = ["b1", "b2", "s1", "c1", "s2"].map(str::to_owned).to_vec();

        // Out on purpose: a bot is no session.
        assert_eq!(ids(store.agents().unwrap()), ["c1", "s1", "s2"]);
        assert_eq!(ids(store.live_agents().unwrap()), ["c1", "s1"]);
        assert_eq!(
            ids(store.live_agents_and_stand_ins().unwrap()),
            ["c1", "s1"]
        );
        assert_eq!(ids(store.agents_of(&all).unwrap()), ["c1", "s1", "s2"]);
        assert_eq!(ids(store.live_tree_agents().unwrap()), ["c1", "s1"]);
        assert_eq!(ids(store.live_roots(None).unwrap()), ["s1"]);
        assert_eq!(ids(store.ended_roots(None, 10).unwrap()), ["s2"]);
        assert_eq!(store.count_ended_roots(None, None).unwrap(), 1);
        assert_eq!(ids(store.kept_sessions().unwrap()), ["s2"]);
        assert_eq!(store.running_and_failed().unwrap(), (0, 0));
        assert_eq!(store.live_children("app").unwrap(), 1);
        assert_eq!(ids(store.tree_agents("s1").unwrap()), ["c1", "s1"]);
        // Its own tree, for its page, and where it counts as a session would.
        assert_eq!(ids(store.tree_agents("b1").unwrap()), ["b1"]);
        assert_eq!(ids(store.bot_records().unwrap()), ["b1", "b2"]);
        assert_eq!(store.agent("b1").unwrap().unwrap().id, "b1");
    }

    #[test]
    fn a_removed_bot_leaves_nothing_of_it() {
        let (_dir, mut store) = store();
        store.add_bot(&bot("b1", false), Some(&[1, 2, 3])).unwrap();
        store
            .create_agent(&record("b1"), ("bot.created", serde_json::json!({})))
            .unwrap();
        store
            .append_agent_event(
                "b1",
                "agent.message",
                serde_json::json!({"text": "hi"}),
                true,
            )
            .unwrap();
        assert_eq!(store.bot_picture("b1").unwrap(), Some(vec![1, 2, 3]));

        assert!(store.remove_bot("b1").unwrap());

        assert_eq!(store.bot("b1").unwrap(), None);
        assert_eq!(store.agent("b1").unwrap(), None);
        assert!(store.agent_events("b1", 0, 10).unwrap().is_empty());
        let left: i64 = store
            .connection
            .query_row(
                "SELECT count(*) FROM events WHERE name IN ('bot.created', 'agent.message')",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(left, 0);
        assert!(!store.remove_bot("b1").unwrap());
    }
}
