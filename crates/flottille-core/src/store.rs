//! The store: one SQLite file, its schema brought up to date by numbered migrations.

use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{SystemTime, UNIX_EPOCH};

use rusqlite::hooks::{AuthAction, AuthContext, Authorization};
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::agent::{
    Agent, AgentState, Choices, FIRST_WITH_ACCOUNTS, GateMode, TreeAccounts, TurnUsage, Used,
    WAITS_FOR_ITS_LEAD,
};
use crate::approval::{
    Decision, Delivery, Exception, Forward, Judgement, Kind, Leave, Request, RequestState, Scope,
    Seen,
};
use crate::came::Came;
use crate::finding::{self, Finding};
use crate::item::{Check, Cursor, Filter, Item, Post};
use crate::notification::{self, New as NewNotification, Notification};
use crate::protocol::Event;
use crate::run::{Readiness, Run, RunState};
use crate::subscription::Subscription;
use crate::usage::Filled;
use crate::workspace::{Action, Failure, Step, StepState, Workspace};
use crate::{Error, Result};

/// A tool call that ended `refused` or `failed` (`Store::unserved_calls_between`).
#[derive(Clone, Debug, PartialEq)]
pub struct UnservedCall {
    pub at: u64,
    pub outcome: String,
    pub agent: Option<String>,
    pub tool: Option<String>,
    /// The agent's report of the call that holds what it was told (`agent.tool_call`).
    pub answer: Option<Value>,
}

/// What filled a turn's context, from the five columns of `turn_usage` from `at` on and
/// `filled_memory` at `memory`: `None` when they are NULL, a row recorded before or of the judge
/// or the compactor.
fn filled(row: &rusqlite::Row, at: usize, memory: usize) -> rusqlite::Result<Option<Filled>> {
    let Some(instructions) = row.get::<_, Option<u64>>(at)? else {
        return Ok(None);
    };
    let part = |n: usize| {
        row.get::<_, Option<u64>>(at + n)
            .map(Option::unwrap_or_default)
    };
    Ok(Some(Filled {
        instructions,
        files: part(1)?,
        tools: part(2)?,
        replies: part(3)?,
        compaction: part(4)?,
        memory: row.get::<_, Option<u64>>(memory)?.unwrap_or_default(),
    }))
}

mod bots;
mod commands;
mod follows;
mod listens;
use bots::NOT_A_BOT;
/// The code of one repository that travelled for a launch (`travels`).
mod memory;
mod memory_corrections;
pub mod past;
mod routines;
mod served;
pub use bots::WatchElsewhere;
pub use commands::doing;
pub use memory::{NoteBatch, WriterState};
pub use routines::{Listed, NewRun};
pub use served::{Served, serving};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Travel {
    /// `out` when it went to `machine`, `in` when it came from it.
    pub way: String,
    /// The other machine's key.
    pub machine: String,
    pub launch: String,
    /// Its path in the project.
    pub repository: String,
    pub project: String,
    pub folder: String,
    /// The sender's branch.
    pub branch: String,
    pub tip: String,
    pub snapshot: String,
    pub workspace: Option<String>,
    pub there: Option<String>,
    pub returned: Option<String>,
    pub at: u64,
}

/// A session or a child started on another machine by an agent (`launches`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Launch {
    /// `out` on the caller's machine, `in` on the machine it runs on.
    pub way: String,
    /// The other machine's key.
    pub machine: String,
    pub launch: String,
    pub caller: String,
    pub kind: String,
    pub project: String,
    /// `held`, `accepted`, `started` or `refused`; `ended`, for `out`, once its end came back.
    pub state: String,
    pub request: Option<u64>,
    pub agent: Option<String>,
    pub workspace: Option<String>,
    /// The store's id of `workspace`, the one made of the launch's code; cleared when that
    /// workspace is removed, as a later one may take its name and its id.
    pub workspace_id: Option<i64>,
    pub asked: Value,
    pub at: u64,
}

/// What another machine sent of one of its sessions' ghost (`Store::keep_ghost`).
#[derive(Debug, Clone, Default)]
pub struct GhostPart<'a> {
    pub session: &'a str,
    /// Its events after those kept, oldest first, each as that machine's `agent.show` gives it.
    pub events: &'a [Value],
    /// What was kept is dropped first.
    pub reset: bool,
    /// Whether it has events earlier than those sent, when that machine says it.
    pub earlier: Option<bool>,
    /// Its tree and its waits, as that machine shows them.
    pub view: Option<&'a Value>,
    /// It left that machine's list.
    pub gone: bool,
}

/// The ghost of a session of another machine, as this machine keeps it.
#[derive(Debug, Clone, PartialEq)]
pub struct Ghost {
    /// Its last events, oldest first.
    pub events: Vec<Value>,
    /// Whether it has events earlier than those.
    pub earlier: bool,
    pub view: Option<Value>,
}

/// A call of an agent of this machine sent to another, until its answer is handed to that agent
/// (`docs/remote.md`, "A call whose answer is lost").
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AskedCall {
    pub id: String,
    /// The key of the machine it was sent to, as hex, and its name then.
    pub machine: String,
    pub name: String,
    pub agent: String,
    pub tool: String,
    /// It only reads: made again, it does nothing twice.
    pub reads: bool,
    /// It is a launch sent with its code, by its own name.
    pub coded: bool,
    pub at: u64,
}

/// A message kept for another machine until it takes it (`outbox`): a delivery for one of its
/// agents, or a message to a session there (`docs/remote.md`, "Deliveries across machines").
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Outgoing {
    /// Its order among those kept: they are sent in it.
    pub seq: i64,
    /// The idempotent id the other machine stores it under.
    pub id: String,
    /// The other machine's key, and its name when the message was kept.
    pub machine: String,
    pub name: String,
    pub launch: String,
    /// The machine message, as JSON.
    pub message: Value,
    /// Whether the commits of the launch go back first, the message then naming where they came.
    pub back: bool,
    pub at: u64,
}

/// Why `Store::add_launch` did not record a launch: the launch was asked already, or its machine
/// has as many launches waiting for their code, or for the user, as it may.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LaunchRefused {
    Known,
    Waiting,
    Held,
}

/// Which launches `Store::launches` gives.
#[derive(Debug, Clone, Copy)]
pub enum LaunchFilter<'a> {
    All,
    Named(&'a str),
    Agent(&'a str),
    /// The launches of any of these agents, in one query.
    Agents(&'a [String]),
    Request(u64),
    /// Those with no agent yet, asked before then.
    Unplaced(u64),
    /// Those whose agent is still to be stopped, its stop dropped while its machine was away.
    Unstopped,
    /// Those this agent made.
    CalledBy(&'a str),
}

/// A run's process recorded while it runs (`run_processes`), what a daemon started after a crash
/// ends.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunProcess {
    pub pid: u32,
    /// In clock ticks after boot.
    pub started: u64,
    /// The run's id, also the value of `FLOTTILLE_RUN` in the environment of what it started.
    pub run: String,
    /// The boot it was recorded in (`/proc/sys/kernel/random/boot_id`).
    pub boot: String,
}

/// Applied in order; the database's `user_version` is the number of those already applied. A
/// migration is never edited once released: a change is a new one.
const MIGRATIONS: &[&str] = &[
    "
    -- AUTOINCREMENT: a number is never given twice, even after the last events are deleted, so a
    -- client resuming with `--after` never misses one.
    CREATE TABLE events (
        seq  INTEGER PRIMARY KEY AUTOINCREMENT,
        at   INTEGER NOT NULL,
        name TEXT NOT NULL,
        data TEXT NOT NULL
    ) STRICT;
",
    "
    -- A workspace and what it was made from: its repositories with their bases and the project's
    -- variables, as JSON, written once. Its steps change as it is prepared.
    CREATE TABLE workspaces (
        id             INTEGER PRIMARY KEY,
        project        TEXT NOT NULL,
        name           TEXT NOT NULL,
        branch         TEXT NOT NULL,
        folder         TEXT NOT NULL,
        project_folder TEXT NOT NULL,
        created_at     INTEGER NOT NULL,
        variables      TEXT NOT NULL,
        repositories   TEXT NOT NULL,
        UNIQUE (project, name)
    ) STRICT;
    CREATE TABLE workspace_steps (
        workspace     INTEGER NOT NULL REFERENCES workspaces (id) ON DELETE CASCADE,
        position      INTEGER NOT NULL,
        repository    TEXT,
        action        TEXT NOT NULL,
        state         TEXT NOT NULL,
        failed_doing  TEXT,
        failed_output TEXT,
        PRIMARY KEY (workspace, position)
    ) STRICT;
",
    "
    -- An agent session (`docs/agents.md`): where it works, what it was started with (frozen:
    -- its instructions and its tool names), what the agent took, and the ACP session id a
    -- restarted process opens again. The tree (parent, lineage, depth) comes with the deliveries.
    CREATE TABLE agents (
        id            TEXT PRIMARY KEY,
        provider      TEXT NOT NULL,
        role          TEXT NOT NULL,
        project       TEXT NOT NULL,
        workspace     TEXT,
        folder        TEXT NOT NULL,
        state         TEXT NOT NULL,
        state_reason  TEXT,
        created_at    INTEGER NOT NULL,
        updated_at    INTEGER NOT NULL,
        active_at     INTEGER,
        ended_at      INTEGER,
        chosen_model  TEXT,
        chosen_effort TEXT,
        chosen_mode   TEXT,
        taken_model   TEXT,
        taken_effort  TEXT,
        taken_mode    TEXT,
        native_id     TEXT,
        agent_version TEXT,
        instructions  TEXT NOT NULL,
        tools         TEXT NOT NULL
    ) STRICT;
    -- Which events are an agent's conversation: an agent's events are read without scanning
    -- every event.
    CREATE TABLE agent_events (
        seq   INTEGER PRIMARY KEY REFERENCES events (seq),
        agent TEXT NOT NULL REFERENCES agents (id) ON DELETE CASCADE
    ) STRICT;
    CREATE INDEX agent_events_by_agent ON agent_events (agent, seq);
    -- The adapter processes running, each known by its pid and its start time, so that a daemon
    -- started after a crash kills its own leftovers and never a process that took the pid since.
    CREATE TABLE agent_processes (
        pid     INTEGER PRIMARY KEY,
        started INTEGER NOT NULL,
        agent   TEXT NOT NULL
    ) STRICT;
",
    "
    -- What each agent's session read (`docs/tools.md`): the fingerprint of every file it read or
    -- wrote, so that it never writes over a change it has not seen, across restarts too.
    CREATE TABLE session_files (
        agent  TEXT NOT NULL REFERENCES agents (id) ON DELETE CASCADE,
        path   TEXT NOT NULL,
        sha256 TEXT NOT NULL,
        PRIMARY KEY (agent, path)
    ) STRICT;
    -- The commands agents run, and the end of their output once they ended.
    CREATE TABLE runs (
        id         TEXT PRIMARY KEY,
        agent      TEXT NOT NULL REFERENCES agents (id) ON DELETE CASCADE,
        name       TEXT,
        line       TEXT NOT NULL,
        folder     TEXT NOT NULL,
        state      TEXT NOT NULL,
        exit_code  INTEGER,
        signal     INTEGER,
        started_at INTEGER NOT NULL,
        ended_at   INTEGER,
        output     TEXT NOT NULL
    ) STRICT;
    -- The process group of each run going on, as for the agents' processes: a daemon started
    -- after a crash kills its own leftovers and never a process that took the pid since.
    CREATE TABLE run_processes (
        pid     INTEGER PRIMARY KEY,
        started INTEGER NOT NULL,
        run     TEXT NOT NULL
    ) STRICT;
",
    "
    -- The calls the gate held (`docs/design.md` §7), numbered for the user across every agent.
    -- The same call key of the same agent is the same request. `held_by` is 'user' or the id of
    -- the agent that holds it.
    CREATE TABLE approval_requests (
        number     INTEGER PRIMARY KEY AUTOINCREMENT,
        agent      TEXT NOT NULL REFERENCES agents (id) ON DELETE CASCADE,
        call_key   TEXT,
        tool       TEXT NOT NULL,
        arguments  TEXT NOT NULL,
        shown      TEXT NOT NULL,
        reasons    TEXT NOT NULL,
        sensitive  INTEGER NOT NULL,
        identity   TEXT NOT NULL,
        held_by    TEXT NOT NULL,
        forwards   TEXT NOT NULL,
        state      TEXT NOT NULL,
        decision   TEXT,
        created_at INTEGER NOT NULL,
        decided_at INTEGER,
        UNIQUE (agent, call_key)
    ) STRICT;
    CREATE INDEX approval_requests_held ON approval_requests (held_by, state);
    -- The calls the user allowed for a root's tree: an exact identity each.
    CREATE TABLE approval_grants (
        tree       TEXT NOT NULL,
        identity   TEXT NOT NULL,
        request    INTEGER NOT NULL REFERENCES approval_requests (number) ON DELETE CASCADE,
        created_at INTEGER NOT NULL,
        PRIMARY KEY (tree, identity)
    ) STRICT;
    -- What Flottille hands to an agent, stored before it is sent, once for its id. The gate
    -- stores the answers of the requests here; sending them comes with the tree.
    CREATE TABLE deliveries (
        id         TEXT PRIMARY KEY,
        agent      TEXT NOT NULL REFERENCES agents (id) ON DELETE CASCADE,
        kind       TEXT NOT NULL,
        body       TEXT NOT NULL,
        state      TEXT NOT NULL,
        created_at INTEGER NOT NULL
    ) STRICT;
",
    "
    -- The tree (`docs/design.md` §5): an agent's id is its lineage, kept across replacements;
    -- its parent is another agent's id, `NULL` for a root. `epoch` grows with each replacement.
    ALTER TABLE agents ADD COLUMN parent TEXT REFERENCES agents (id);
    ALTER TABLE agents ADD COLUMN depth INTEGER NOT NULL DEFAULT 0;
    ALTER TABLE agents ADD COLUMN epoch INTEGER NOT NULL DEFAULT 0;
    ALTER TABLE agents ADD COLUMN title TEXT;
    ALTER TABLE agents ADD COLUMN brief TEXT;
    ALTER TABLE agents ADD COLUMN reported_at INTEGER;
    ALTER TABLE agents ADD COLUMN quiet_turns INTEGER NOT NULL DEFAULT 0;
    ALTER TABLE agents ADD COLUMN waiting_on_parent INTEGER NOT NULL DEFAULT 0;
    CREATE INDEX agents_by_parent ON agents (parent);
    -- Deliveries are sent now: how soon, and when. `sending` while the prompt holding one plays,
    -- given back to `queued` when that turn fails.
    ALTER TABLE deliveries ADD COLUMN urgency TEXT NOT NULL DEFAULT 'between-turns';
    ALTER TABLE deliveries ADD COLUMN sent_at INTEGER;
    CREATE INDEX deliveries_by_agent ON deliveries (agent, state);
    -- Each replacement of an agent, for the replacement limit: those Flottille caused by
    -- restarting do not count.
    CREATE TABLE agent_replacements (
        agent   TEXT NOT NULL REFERENCES agents (id) ON DELETE CASCADE,
        at      INTEGER NOT NULL,
        epoch   INTEGER NOT NULL,
        reason  TEXT NOT NULL,
        counted INTEGER NOT NULL
    ) STRICT;
",
    "
    -- A root's question waits for the user as a child's waits for its parent.
    ALTER TABLE agents RENAME COLUMN waiting_on_parent TO waiting_on_answer;
",
    "
    -- When a workspace's last preparation ended, kept with it rather than looked for among the
    -- events: a store that has them takes it from its newest `workspace.ready` event.
    ALTER TABLE workspaces ADD COLUMN ready_at INTEGER;
    UPDATE workspaces SET ready_at = (
        SELECT max(e.at) FROM events e WHERE e.name = 'workspace.ready'
        AND json_extract(e.data, '$.project') = workspaces.project
        AND json_extract(e.data, '$.workspace') = workspaces.name
        AND e.at >= workspaces.created_at
    );
",
    "
    -- What each provider's agents offered when their sessions opened (`docs/agents.md`,
    -- \"Providers\"): its models, each with its efforts once one was seen chosen, as JSON, and the
    -- version of the provider they were read from: another version starts over.
    CREATE TABLE provider_models (
        provider   TEXT PRIMARY KEY,
        version    TEXT,
        models     TEXT NOT NULL,
        updated_at INTEGER NOT NULL
    ) STRICT;
",
    "
    -- The ticket a workspace is linked to (`docs/tickets.md`): `#123` or a Jira key, or none.
    ALTER TABLE workspaces ADD COLUMN ticket TEXT;
",
    "
    -- The runs of procedures (`docs/procedures.md`): the grants each gives, frozen when the user
    -- confirmed them, held for the run's root agent until the run ends.
    CREATE TABLE procedure_runs (
        agent      TEXT PRIMARY KEY REFERENCES agents (id) ON DELETE CASCADE,
        project    TEXT NOT NULL,
        workspace  TEXT NOT NULL,
        procedure  TEXT NOT NULL,
        grants     TEXT NOT NULL,
        children   INTEGER NOT NULL,
        started_at INTEGER NOT NULL,
        ended_at   INTEGER
    ) STRICT;
",
    "
    -- The agents' tools as their providers name them: `commands_output` and `commands_stop` became
    -- `commands_status` and `agent_read` became `agent_status` (`docs/tools.md`), so an agent made
    -- before keeps what it could do. Each name takes the place of the first one it replaces, once,
    -- the others' order untouched.
    UPDATE agents SET tools = (
        SELECT json_group_array(name) FROM (
            SELECT name FROM (
                SELECT CASE value
                    WHEN 'mcp__flottille__commands_output' THEN 'mcp__flottille__commands_status'
                    WHEN 'mcp__flottille__commands_stop' THEN 'mcp__flottille__commands_status'
                    WHEN 'mcp__flottille__agent_read' THEN 'mcp__flottille__agent_status'
                    WHEN 'flottille_commands_output' THEN 'flottille_commands_status'
                    WHEN 'flottille_commands_stop' THEN 'flottille_commands_status'
                    WHEN 'flottille_agent_read' THEN 'flottille_agent_status'
                    ELSE value
                END AS name, min(key) AS first
                FROM json_each(agents.tools) GROUP BY name
            ) ORDER BY first
        )
    );
",
    "
    -- What a request is (`call`, `catalogue` or `action`), which says what the user may answer,
    -- and what it changes in words (`docs/tools.md`, \"The project\").
    ALTER TABLE approval_requests ADD COLUMN kind TEXT NOT NULL DEFAULT 'call';
    ALTER TABLE approval_requests ADD COLUMN says TEXT NOT NULL DEFAULT '[]';
",
    "
    -- Whether an agent's agent can resume or load its session, as it said when it last opened
    -- one: an ended root whose agent can is resumed on its own session (`agent.resume`).
    ALTER TABLE agents ADD COLUMN reopens INTEGER NOT NULL DEFAULT 0;
",
    "
    -- Whether an agent's agent takes images in a prompt, as it said when it last started (`NULL`
    -- before it did), and the images a delivery carries: the names of files in the agent's folder
    -- of the data folder.
    ALTER TABLE agents ADD COLUMN images INTEGER;
    ALTER TABLE deliveries ADD COLUMN images TEXT NOT NULL DEFAULT '[]';
",
    "
    -- Ask and Auto (`docs/design.md` §7): the gate classes each call instead of handing out
    -- rights. Each session has its mode, Auto unless the user chose Ask; a request keeps the
    -- judge's verdict; its `sensitive` is now whether its class is base. The grants go: those the
    -- user gave a tree, and those of procedure runs, which now run as plain instructions.
    ALTER TABLE agents ADD COLUMN gate_mode TEXT NOT NULL DEFAULT 'auto';
    ALTER TABLE approval_requests ADD COLUMN judgement TEXT;
    DROP TABLE approval_grants;
    ALTER TABLE procedure_runs DROP COLUMN grants;
    ALTER TABLE procedure_runs DROP COLUMN children;
",
    "
    -- A command that ended stays in the session's list until the user dismisses it.
    ALTER TABLE runs ADD COLUMN dismissed INTEGER NOT NULL DEFAULT 0;
    -- The lists of a session's commands, and the runs that go with their agents, look runs up by
    -- agent.
    CREATE INDEX runs_by_agent ON runs (agent);
",
    "
    -- Skills and Commands (`docs/skills.md`, `docs/commands.md`): references are skills and
    -- procedures are commands, sent to an agent as a message, so the runs of procedures go. An
    -- agent made before keeps its tools under their new names, in their order; a request keeps
    -- its tool's new name; a workspace's step names the task it runs. A procedure the user had
    -- not answered is refused, and its agent told what to do instead, as a refusal is.
    DROP TABLE procedure_runs;
    INSERT OR IGNORE INTO deliveries (id, agent, kind, body, urgency, state, created_at)
        SELECT 'approval-' || number, agent, 'approval',
            'Request #' || number || ' (procedure) was refused: procedures were replaced by '
                || 'commands; start it again with /'
                || coalesce(json_extract(arguments, '$.name'), '<name>') || '.',
            'urgent', 'queued', CAST((julianday('now') - 2440587.5) * 86400000 AS INTEGER)
        FROM approval_requests WHERE tool = 'procedure' AND state = 'pending';
    UPDATE approval_requests
        SET state = 'denied', decision = 'deny',
            decided_at = CAST((julianday('now') - 2440587.5) * 86400000 AS INTEGER)
        WHERE tool = 'procedure' AND state = 'pending';
    UPDATE agents SET tools = (
        SELECT json_group_array(name) FROM (
            SELECT CASE value
                WHEN 'mcp__flottille__reference_read' THEN 'mcp__flottille__skill_read'
                WHEN 'mcp__flottille__procedure' THEN 'mcp__flottille__commands'
                WHEN 'flottille_reference_read' THEN 'flottille_skill_read'
                WHEN 'flottille_procedure' THEN 'flottille_commands'
                ELSE value
            END AS name FROM json_each(agents.tools) ORDER BY key
        )
    );
    UPDATE approval_requests SET tool = CASE tool
        WHEN 'reference_read' THEN 'skill_read'
        WHEN 'procedure' THEN 'commands'
        ELSE tool
    END;
    UPDATE workspace_steps
        SET action = json_set(json_remove(action, '$.command'), '$.task',
            json_extract(action, '$.command'))
        WHERE json_type(action, '$.command') IS NOT NULL;
",
    "
    -- Tasks (`docs/tools.md`, \"Tasks\"): the user runs a task from the window too, a run of no
    -- agent's, kept with its project. The command tools take the names of what they run: an agent
    -- made before keeps its tools under their new names, in their order, and a request its tool's.
    CREATE TABLE runs_by_project (
        id         TEXT PRIMARY KEY,
        agent      TEXT REFERENCES agents (id) ON DELETE CASCADE,
        name       TEXT,
        line       TEXT NOT NULL,
        folder     TEXT NOT NULL,
        state      TEXT NOT NULL,
        exit_code  INTEGER,
        signal     INTEGER,
        started_at INTEGER NOT NULL,
        ended_at   INTEGER,
        output     TEXT NOT NULL,
        dismissed  INTEGER NOT NULL DEFAULT 0,
        project    TEXT NOT NULL DEFAULT ''
    ) STRICT;
    INSERT INTO runs_by_project (id, agent, name, line, folder, state, exit_code, signal,
            started_at, ended_at, output, dismissed, project)
        SELECT r.id, r.agent, r.name, r.line, r.folder, r.state, r.exit_code, r.signal,
            r.started_at, r.ended_at, r.output, r.dismissed, coalesce(a.project, '')
        FROM runs r LEFT JOIN agents a ON a.id = r.agent;
    DROP TABLE runs;
    ALTER TABLE runs_by_project RENAME TO runs;
    CREATE INDEX runs_by_agent ON runs (agent);
    CREATE INDEX runs_of_users ON runs (project) WHERE agent IS NULL;
    UPDATE agents SET tools = (
        SELECT json_group_array(name) FROM (
            SELECT CASE value
                WHEN 'mcp__flottille__commands_list' THEN 'mcp__flottille__tasks'
                WHEN 'mcp__flottille__commands_run' THEN 'mcp__flottille__run'
                WHEN 'mcp__flottille__commands_status' THEN 'mcp__flottille__run_status'
                WHEN 'flottille_commands_list' THEN 'flottille_tasks'
                WHEN 'flottille_commands_run' THEN 'flottille_run'
                WHEN 'flottille_commands_status' THEN 'flottille_run_status'
                ELSE value
            END AS name FROM json_each(agents.tools) ORDER BY key
        )
    );
    UPDATE approval_requests
        SET arguments = json_set(json_remove(arguments, '$.command'), '$.task',
            json_extract(arguments, '$.command'))
        WHERE tool = 'commands_run' AND json_type(arguments, '$.command') IS NOT NULL;
    UPDATE approval_requests SET tool = CASE tool
        WHEN 'commands_run' THEN 'run'
        WHEN 'commands_status' THEN 'run_status'
        ELSE tool
    END;
",
    "
    -- Complete families (#141): `forge_read` and `forge_write` became `forge`, `ticket_read`
    -- `tickets`, and `workspace_remove` the `remove` of `workspace`, which every agent now has. An
    -- agent made before keeps its tools under the new names, in their order, each once, and a
    -- request its tool's with the action it meant.
    UPDATE agents SET tools = (
        SELECT json_group_array(name) FROM (
            SELECT CASE value
                WHEN 'mcp__flottille__forge_read' THEN 'mcp__flottille__forge'
                WHEN 'mcp__flottille__forge_write' THEN 'mcp__flottille__forge'
                WHEN 'mcp__flottille__ticket_read' THEN 'mcp__flottille__tickets'
                WHEN 'mcp__flottille__workspace_remove' THEN 'mcp__flottille__workspace'
                WHEN 'flottille_forge_read' THEN 'flottille_forge'
                WHEN 'flottille_forge_write' THEN 'flottille_forge'
                WHEN 'flottille_ticket_read' THEN 'flottille_tickets'
                WHEN 'flottille_workspace_remove' THEN 'flottille_workspace'
                ELSE value
            END AS name FROM json_each(agents.tools) AS tool
            WHERE NOT (
                tool.value IN ('mcp__flottille__forge_write', 'flottille_forge_write')
                AND EXISTS (SELECT 1 FROM json_each(agents.tools) AS other WHERE other.value
                    IN ('mcp__flottille__forge_read', 'flottille_forge_read'))
            ) AND NOT (
                tool.value IN ('mcp__flottille__workspace_remove', 'flottille_workspace_remove')
                AND EXISTS (SELECT 1 FROM json_each(agents.tools) AS other WHERE other.value
                    IN ('mcp__flottille__workspace', 'flottille_workspace'))
            )
            ORDER BY tool.key
        )
    );
    UPDATE approval_requests SET arguments = json_set(arguments, '$.action', CASE
            json_extract(arguments, '$.action')
            WHEN 'pr-create' THEN 'create'
            WHEN 'pr-merge-squash' THEN 'merge'
            WHEN 'pipeline-rerun' THEN 'checks'
            ELSE json_extract(arguments, '$.action')
        END)
        WHERE tool = 'forge_write';
    UPDATE approval_requests SET arguments = json_set(arguments, '$.action', 'show')
        WHERE tool IN ('forge_read', 'ticket_read');
    UPDATE approval_requests
        SET arguments = json_set(json_remove(arguments, '$.workspace'), '$.action', 'remove')
        WHERE tool = 'workspace_remove' AND json_type(arguments, '$.workspace') IS NULL;
    UPDATE approval_requests
        SET arguments = json_set(json_remove(arguments, '$.workspace'), '$.action', 'remove',
            '$.name', json_extract(arguments, '$.workspace'))
        WHERE tool = 'workspace_remove' AND json_type(arguments, '$.workspace') IS NOT NULL;
    UPDATE approval_requests SET tool = CASE tool
        WHEN 'forge_read' THEN 'forge'
        WHEN 'forge_write' THEN 'forge'
        WHEN 'ticket_read' THEN 'tickets'
        WHEN 'workspace_remove' THEN 'workspace'
        ELSE tool
    END;
",
    "
    -- A root an agent started for the user keeps who started it: such a root cannot start one in
    -- turn without the user (`docs/tools.md`, \"The tree's tools\").
    ALTER TABLE agents ADD COLUMN launched_by TEXT REFERENCES agents (id);
",
    "
    -- When each step of a workspace's preparation last started and ended: the window says how
    -- long a step took, or how long it has been running.
    ALTER TABLE workspace_steps ADD COLUMN started_at INTEGER;
    ALTER TABLE workspace_steps ADD COLUMN ended_at INTEGER;
",
    "
    -- What a step wrote while it ran, masked and bounded as a run's output is: the window opens it
    -- from the project page, in the run drawer.
    ALTER TABLE workspace_steps ADD COLUMN output TEXT;
",
    "
    -- An agent waiting, once, for the next event of what a source watches (`docs/design.md`
    -- §5.6): kept across restarts, with what its source last saw, so that nothing that happened
    -- meanwhile is lost.
    CREATE TABLE subscriptions (
        id         TEXT PRIMARY KEY,
        agent      TEXT NOT NULL REFERENCES agents (id) ON DELETE CASCADE,
        source     TEXT NOT NULL,
        target     TEXT NOT NULL,
        events     TEXT NOT NULL,
        from_whom  TEXT NOT NULL,
        seen       TEXT NOT NULL,
        created_at INTEGER NOT NULL,
        expires_at INTEGER NOT NULL
    ) STRICT;
",
    "
    -- Every pull request and ticket of a project, as its forge or tracker last said it
    -- (`docs/items.md`), the checks of the pull requests, and where each source's reads stand.
    CREATE TABLE items (
        project    TEXT NOT NULL,
        kind       TEXT NOT NULL,
        source     TEXT NOT NULL,
        repository TEXT NOT NULL,
        key        TEXT NOT NULL,
        title      TEXT NOT NULL,
        state      TEXT NOT NULL,
        author     TEXT,
        assignees  TEXT NOT NULL,
        labels     TEXT NOT NULL,
        url        TEXT,
        updated_at TEXT,
        seen_at    INTEGER NOT NULL,
        mine       INTEGER NOT NULL,
        details    TEXT NOT NULL,
        PRIMARY KEY (project, kind, repository, key)
    ) STRICT;
    CREATE TABLE item_checks (
        project    TEXT NOT NULL,
        kind       TEXT NOT NULL,
        repository TEXT NOT NULL,
        key        TEXT NOT NULL,
        position   INTEGER NOT NULL,
        name       TEXT NOT NULL,
        state      TEXT NOT NULL,
        started_at TEXT,
        ended_at   TEXT,
        link       TEXT,
        PRIMARY KEY (project, kind, repository, key, position),
        FOREIGN KEY (project, kind, repository, key)
            REFERENCES items (project, kind, repository, key) ON DELETE CASCADE
    ) STRICT;
    CREATE TABLE fetch_cursors (
        project  TEXT NOT NULL,
        kind     TEXT NOT NULL,
        target   TEXT NOT NULL,
        source   TEXT NOT NULL,
        cursor   INTEGER,
        round_at INTEGER,
        failures INTEGER NOT NULL,
        problem  TEXT,
        first_at INTEGER,
        note     TEXT,
        PRIMARY KEY (project, kind, target)
    ) STRICT;
",
    "
    -- A model and an effort changed on a running session, set before its next prompt
    -- (`docs/agents.md`, \"The options\").
    ALTER TABLE agents ADD COLUMN pending_model TEXT;
    ALTER TABLE agents ADD COLUMN pending_effort TEXT;
",
    "
    -- The whole text of a tool result that was cut at the source (`docs/tools.md`, \"Long
    -- results\"), masked, for the agent whose session it is and nobody else: it goes with the
    -- session, as its runs do.
    CREATE TABLE tool_results (
        id         TEXT PRIMARY KEY,
        agent      TEXT NOT NULL REFERENCES agents (id) ON DELETE CASCADE,
        tool       TEXT NOT NULL,
        text       TEXT NOT NULL,
        created_at INTEGER NOT NULL
    ) STRICT;
    CREATE INDEX tool_results_agent ON tool_results (agent);
",
    "
    -- Where the agent worked when it asked (`main`, or `workspace <name>`): a request is done
    -- only there (`docs/workspaces.md`, \"Its own workspace\"). NULL before it was kept.
    ALTER TABLE approval_requests ADD COLUMN place TEXT;
",
    "
    -- What Flottille posted for an agent on a forge or a tracker (`docs/forges.md`, \"What Flottille
    -- posts is recorded\"): the text carries no mark, so the daemon knows its posts by this.
    CREATE TABLE posts (
        id          INTEGER PRIMARY KEY,
        project     TEXT NOT NULL,
        source      TEXT NOT NULL,
        repository  TEXT NOT NULL,
        key         TEXT NOT NULL,
        kind        TEXT NOT NULL,
        comment_id  TEXT,
        fingerprint TEXT,
        posted_at   INTEGER NOT NULL
    ) STRICT;
    CREATE INDEX posts_item ON posts (project, source, repository, key);
",
    "
    -- The last exchange of a session (`docs/protocol.md`, `agent.tree`): the later of the last
    -- message the user gave the agent and the end of its last turn, which the sidebar sorts by.
    -- NULL before either.
    ALTER TABLE agents ADD COLUMN exchanged_at INTEGER;
    UPDATE agents SET exchanged_at = (
        SELECT max(at) FROM (
            SELECT max(sent_at) AS at FROM deliveries
                WHERE agent = agents.id AND kind = 'user' AND sent_at IS NOT NULL
            UNION ALL
            SELECT max(e.at) FROM agent_events a JOIN events e ON e.seq = a.seq
                WHERE a.agent = agents.id AND e.name = 'agent.turn_ended'
        )
    );
",
    "
    -- A task's run says when it is ready and where it answers (`docs/projects.md`, \"Tasks\"):
    -- `ready` is NULL for a task that does not say, else starting, ready or missed.
    ALTER TABLE runs ADD COLUMN ready TEXT;
    ALTER TABLE runs ADD COLUMN url TEXT;
    ALTER TABLE runs ADD COLUMN url_error TEXT;
",
    "
    -- What each turn used, one row per model the turn used (`docs/reference/acp.md`, \"What a
    -- turn used\"). History, not state: no reference to the agents or the workspaces, so that
    -- their removal neither takes the rows nor is held by them; the ids and names are those of
    -- the time. A count the agent did not give is NULL, never 0. Times in milliseconds.
    CREATE TABLE turn_usage (
        id           INTEGER PRIMARY KEY,
        agent        TEXT NOT NULL,
        title        TEXT,
        session      TEXT NOT NULL,
        project      TEXT NOT NULL,
        workspace    TEXT,
        provider     TEXT NOT NULL,
        role         TEXT NOT NULL,
        model        TEXT,
        started_at   INTEGER NOT NULL,
        ended_at     INTEGER NOT NULL,
        stop_reason  TEXT NOT NULL,
        input        INTEGER,
        output       INTEGER,
        cache_read   INTEGER,
        cache_write  INTEGER,
        reasoning    INTEGER,
        cost_usd     REAL
    ) STRICT;
    -- The statistics read a span of time, of everything or of one project, by day, model or
    -- kind of agent.
    CREATE INDEX turn_usage_by_time ON turn_usage (started_at);
    CREATE INDEX turn_usage_by_project ON turn_usage (project, started_at);
",
    "
    -- The tool list an agent's last process was given (`docs/tools.md`, \"When the tools
    -- change\"): its digest and the actions of each tool, as JSON; NULL before its first process.
    ALTER TABLE agents ADD COLUMN tools_given TEXT;
",
    "
    -- A message that used commands keeps what the user typed beside what the agent received
    -- (`body`), with the names of the commands, in the order of their first use: nothing reads
    -- them back from the text. A message stored before held one command, named by its header:
    -- it is read once here, and its typed text, never kept, stays NULL.
    ALTER TABLE deliveries ADD COLUMN typed TEXT;
    ALTER TABLE deliveries ADD COLUMN commands TEXT NOT NULL DEFAULT '[]';
    UPDATE deliveries
        SET commands = json_array(substr(body, 13, instr(body, ' of project ') - 13))
        WHERE kind IN ('user', 'parent')
            AND body GLOB 'The command * of project *: *'
            AND instr(body, ' of project ') > 13
            AND instr(substr(body, 13, instr(body, ' of project ') - 13), ' ') = 0;
",
    "
    -- The agent that wrote each service of `services.toml` the daemon last wrote for an agent
    -- (`docs/projects.md`, \"Services\"): its lines are judged again when another agent's call
    -- starts it. No row: the user's own (written by hand, from the command line or the window).
    -- Not in the file, which the user edits.
    CREATE TABLE service_writers (
        name   TEXT PRIMARY KEY,
        agent  TEXT NOT NULL
    ) STRICT;
",
    "
    -- The user's leave for a session to write to another it did not start, one way, given once
    -- for the pair (`docs/tools.md`, \"Sessions that talk to each other\"): it goes with the end
    -- of either session.
    CREATE TABLE session_leaves (
        writer     TEXT NOT NULL REFERENCES agents (id) ON DELETE CASCADE,
        session    TEXT NOT NULL REFERENCES agents (id) ON DELETE CASCADE,
        request    INTEGER NOT NULL,
        granted_at INTEGER NOT NULL,
        PRIMARY KEY (writer, session)
    ) STRICT;
    CREATE INDEX session_leaves_session ON session_leaves (session);
",
    "
    -- The vault's entries (`docs/vault.md`): their metadata only. Their secrets are the
    -- keyring's, never the store's.
    CREATE TABLE vault_entries (
        name        TEXT PRIMARY KEY,
        description TEXT,
        url         TEXT,
        username    TEXT,
        project     TEXT,
        updated_at  INTEGER NOT NULL
    ) STRICT;
",
    "
    -- A session an agent started is led by it or handed to the user (`docs/tools.md`, \"Sessions
    -- an agent starts\"): one its starter still followed is led, the others handed. A following,
    -- which woke its starter at each turn end, now wakes a pilot when its session asks, reports
    -- or ends.
    ALTER TABLE agents ADD COLUMN led INTEGER NOT NULL DEFAULT 0;
    UPDATE agents SET led = 1 WHERE launched_by IS NOT NULL AND EXISTS (
        SELECT 1 FROM subscriptions WHERE source = 'session' AND agent = agents.launched_by
            AND json_extract(target, '$.session') = agents.id);
    UPDATE subscriptions SET events = '[\"asked\",\"reported\",\"ended\"]'
        WHERE source = 'session';
",
    "
    -- The agent a session was detached from by the user (`docs/tools.md`, \"Detach\"): kept for
    -- the record once `launched_by` is cleared, and to keep its first message the agent's.
    ALTER TABLE agents ADD COLUMN detached_from TEXT REFERENCES agents (id);
",
    "
    -- The state of the workspace a removal's request names, read when it was asked: the answer to
    -- discard removes only that (`docs/workspaces.md`, \"Removal\"). NULL for any other request.
    ALTER TABLE approval_requests ADD COLUMN digest TEXT;
",
    "
    -- Who named a session (`docs/tools.md`, \"The session's title\"): its agent, with
    -- `session_title`, or the user, whose title always wins; `NULL` while it keeps the first line
    -- of its first message.
    ALTER TABLE agents ADD COLUMN titled_by TEXT;
",
    "
    -- The workspace a task the user ran from a session's rail runs in: that session lists it.
    ALTER TABLE runs ADD COLUMN workspace TEXT;
",
    "
    -- A session whose provider said its quota is spent waits for its reset (`docs/design.md`
    -- §5.9): the instant, NULL when it could not be read, and the user's choice for this session
    -- alone, NULL to follow the app's setting. Kept across restarts; gone with the session.
    CREATE TABLE quota_waits (
        agent      TEXT PRIMARY KEY REFERENCES agents (id) ON DELETE CASCADE,
        reset_at   INTEGER,
        resume     INTEGER,
        limited_at INTEGER NOT NULL
    ) STRICT;
",
    "
    -- The one use a vault entry is bound to (`docs/vault.md`, \"Bound to one use\"): only that
    -- feature reads it. The entries that exist are bound to none, and work as they did.
    ALTER TABLE vault_entries ADD COLUMN bound TEXT;
",
    "
    -- How a failing check ended, in the forge's own word, so that a wake says whether the code or
    -- the CI failed (`docs/forges.md`, \"What kind of failure it was\").
    ALTER TABLE item_checks ADD COLUMN outcome TEXT;
",
    "
    -- A pull request an agent opened with `forge create`, until the rounds see it open or it is
    -- too old (Automatic subscriptions, #793): what tells it from one opened
    -- another way, across a restart of the daemon.
    CREATE TABLE opened_pulls (
        id         INTEGER PRIMARY KEY,
        project    TEXT NOT NULL,
        repository TEXT NOT NULL,
        branch     TEXT NOT NULL,
        opened_at  INTEGER NOT NULL
    ) STRICT;
    CREATE INDEX opened_pulls_branch ON opened_pulls (project, repository, branch);
",
    "
    -- The boot each run process was recorded in: a pid and a start time say nothing of a process
    -- after a reboot, and a record from before one is dropped unsignalled. One recorded before
    -- this has none, and counts as another boot's.
    ALTER TABLE run_processes ADD COLUMN boot TEXT NOT NULL DEFAULT '';
",
    "
    -- The boot each agent process was recorded in, as a run process's: a record from before a
    -- reboot, or from before this, is dropped unsignalled.
    ALTER TABLE agent_processes ADD COLUMN boot TEXT NOT NULL DEFAULT '';
",
    "
    -- How long each step of a workspace's preparation took, from a monotonic clock, in
    -- milliseconds: the two timestamps beside it are the wall clock's and can jump (`docs/workspaces.md`,
    -- \"How long it took\").
    ALTER TABLE workspace_steps ADD COLUMN duration_ms INTEGER;
",
    "
    -- What the user left in a composer of the window and did not send (`docs/design.md` §10):
    -- the text, and the names of its pictures' files, which are in the daemon's state folder and
    -- go with the draft. `key` is `session:<agent>` or `project:<name>`. The user's own words:
    -- no event, no log and no agent ever reads them.
    CREATE TABLE drafts (
        key        TEXT PRIMARY KEY,
        text       TEXT NOT NULL,
        pictures   TEXT NOT NULL,
        updated_at INTEGER NOT NULL
    ) STRICT;
    -- The window's own small state, one JSON value by key (what the sidebar has folded).
    CREATE TABLE window_state (
        key   TEXT PRIMARY KEY,
        value TEXT NOT NULL
    ) STRICT;
",
    "
    -- The code of a repository that went to another machine for a launch (`out`), or came from
    -- one (`in`) (`docs/remote.md`, \"What travels\"): what a machine checks a bundle coming back
    -- against, and what it sends back past. `machine` is the other machine's key. `folder` is the
    -- repository it was sent from, or the one it was fetched into; `tip` the commit the sender's
    -- branch was on, `snapshot` its uncommitted work; `workspace` and `there` the workspace made
    -- of it on the receiving machine and its branch; `returned` the last commit that came back.
    CREATE TABLE travels (
        way        TEXT NOT NULL CHECK (way IN ('out', 'in')),
        machine    TEXT NOT NULL,
        launch     TEXT NOT NULL,
        repository TEXT NOT NULL,
        project    TEXT NOT NULL,
        folder     TEXT NOT NULL,
        branch     TEXT NOT NULL,
        tip        TEXT NOT NULL,
        snapshot   TEXT NOT NULL,
        workspace  TEXT,
        there      TEXT,
        returned   TEXT,
        at         INTEGER NOT NULL,
        PRIMARY KEY (way, machine, launch, repository)
    ) STRICT;
",
    "
    -- The machine a vault entry was shared from (`docs/remote.md`, \"Vault entries\"): a copy
    -- of that machine's entry, NULL for an entry of this machine's own.
    ALTER TABLE vault_entries ADD COLUMN shared_from TEXT;
",
    "
    -- A session or a child started on another machine by an agent (`docs/remote.md`, \"Starting
    -- a session on another machine\"): `out` on the caller's machine, `in` on the machine it runs
    -- on. `machine` is the other machine's key; `caller` the agent that launched it (of this
    -- machine for `out`, of the other for `in`); `state` `held` (for the user there), `accepted`
    -- (by the gate there), `started`, or `refused`; `request` the user's request there while it is
    -- held; `agent` the agent it started (there for `out`); `asked` the launch as it was asked.
    CREATE TABLE launches (
        way       TEXT NOT NULL CHECK (way IN ('out', 'in')),
        machine   TEXT NOT NULL,
        launch    TEXT NOT NULL,
        caller    TEXT NOT NULL,
        kind      TEXT NOT NULL,
        project   TEXT NOT NULL,
        state     TEXT NOT NULL,
        request   INTEGER,
        agent     TEXT,
        workspace TEXT,
        asked     TEXT NOT NULL,
        at        INTEGER NOT NULL,
        PRIMARY KEY (way, machine, launch)
    ) STRICT;
    CREATE INDEX launches_by_agent ON launches (agent);
    -- The user's switch of a tree to Full, as the device that made it signed it: what a launch on
    -- another machine needs to start in Full there.
    ALTER TABLE agents ADD COLUMN full_switch TEXT;
",
    "
    -- The store's id of the workspace a launch's code was made into (`workspace` is its name),
    -- until that workspace is removed: a later one may take the name, and the id.
    ALTER TABLE launches ADD COLUMN workspace_id INTEGER;
",
    "
    -- What this machine keeps for another until it takes it (`docs/remote.md`, \"Deliveries
    -- across machines\"): a delivery for an agent there, or a message to a session there, sent in
    -- the order of `seq`, once each (`id`), and forgotten once taken, or after 30 days.
    CREATE TABLE outbox (
        seq     INTEGER PRIMARY KEY AUTOINCREMENT,
        id      TEXT NOT NULL UNIQUE,
        machine TEXT NOT NULL,
        name    TEXT NOT NULL,
        launch  TEXT NOT NULL,
        message TEXT NOT NULL,
        back    INTEGER NOT NULL DEFAULT 0,
        at      INTEGER NOT NULL
    ) STRICT;
    CREATE INDEX outbox_by_machine ON outbox (machine, seq);
",
    "
    -- What the daemon tells the user, one row each, for every client to read and mark
    -- (`docs/protocol.md`, `notifications.list`). `source` is what the row is about, once: a
    -- row is written once for it, so that the events read again change nothing. A row is kept 30
    -- days, or the newest 1,000.
    CREATE TABLE notifications (
        id        INTEGER PRIMARY KEY AUTOINCREMENT,
        at        INTEGER NOT NULL,
        kind      TEXT NOT NULL,
        source    TEXT NOT NULL UNIQUE,
        session   TEXT,
        project   TEXT,
        workspace TEXT,
        title     TEXT NOT NULL,
        excerpt   TEXT NOT NULL,
        read_at   INTEGER,
        resolved  INTEGER NOT NULL DEFAULT 0
    ) STRICT;
    CREATE INDEX notifications_by_session ON notifications (session);
    -- The last event the centre made rows of: the last there is, the centre starting with the
    -- events that come after it. `seeded` says the rows of what still waited at the upgrade (a
    -- request, a question, a vault entry) were made.
    CREATE TABLE notification_cursor (
        id     INTEGER PRIMARY KEY CHECK (id = 1),
        seq    INTEGER NOT NULL,
        seeded INTEGER NOT NULL DEFAULT 0
    ) STRICT;
    INSERT INTO notification_cursor (id, seq) SELECT 1, coalesce(max(seq), 0) FROM events;
",
    "
    -- The light copy of each other machine's list of sessions (`docs/remote.md`, \"One list of
    -- every machine\"): the list it last told over its link, kept whole as JSON (each live root
    -- session's id, title, project, state and last exchange, never its conversation), so that
    -- the clients list the sessions of a machine that is off. One row per machine, by its key.
    CREATE TABLE machine_sessions (
        machine TEXT PRIMARY KEY,
        name    TEXT NOT NULL,
        list    TEXT NOT NULL,
        at      INTEGER NOT NULL
    ) STRICT;
",
    "
    -- What the agents report about Flottille itself (`docs/developer.md`, \"The findings\"): one
    -- finding per bug, each time it was met an occurrence. Texts are masked before they are kept.
    CREATE TABLE findings (
        id       INTEGER PRIMARY KEY AUTOINCREMENT,
        title    TEXT NOT NULL,
        expected TEXT NOT NULL,
        filed    TEXT
    ) STRICT;
    CREATE TABLE finding_occurrences (
        id       INTEGER PRIMARY KEY AUTOINCREMENT,
        finding  INTEGER NOT NULL REFERENCES findings (id),
        at       INTEGER NOT NULL,
        session  TEXT NOT NULL,
        called   TEXT NOT NULL,
        happened TEXT NOT NULL,
        differs  TEXT
    ) STRICT;
    CREATE INDEX finding_occurrences_by_finding ON finding_occurrences (finding, id);
",
    "
    -- The answers an agent of this machine waits for from another machine: a call of a session
    -- there held for that machine's user (`docs/remote.md`, \"A tree across machines\"). Its
    -- answer is taken from that machine only while it is waited for.
    CREATE TABLE awaited_answers (
        machine TEXT NOT NULL,
        request INTEGER NOT NULL,
        agent   TEXT NOT NULL REFERENCES agents (id) ON DELETE CASCADE,
        at      INTEGER NOT NULL,
        PRIMARY KEY (machine, request)
    ) STRICT;
",
    "
    -- The exceptions the user accepted for a session (`docs/design.md` §7.3): a rule of the gate
    -- that no longer stops it. They go with the end of the session.
    CREATE TABLE session_exceptions (
        agent      TEXT NOT NULL REFERENCES agents (id) ON DELETE CASCADE,
        rule       TEXT NOT NULL,
        why        TEXT NOT NULL,
        request    INTEGER NOT NULL,
        granted_at INTEGER NOT NULL,
        PRIMARY KEY (agent, rule)
    ) STRICT;
",
    "
    -- What an exception covers (`approval::Scope`): '' and NULL where the rule names none, and
    -- for a merge the head commit and what blocked it, as the card said. Added after the table,
    -- which a pre-release made without them: an exception it granted covers no repository,
    -- branch nor pull request, so no push nor merge.
    ALTER TABLE session_exceptions ADD COLUMN repository TEXT NOT NULL DEFAULT '';
    ALTER TABLE session_exceptions ADD COLUMN branch     TEXT NOT NULL DEFAULT '';
    ALTER TABLE session_exceptions ADD COLUMN pull       INTEGER;
    ALTER TABLE session_exceptions ADD COLUMN head       TEXT;
    ALTER TABLE session_exceptions ADD COLUMN blocks     TEXT;
",
    "
    -- What a session took in hand, the ground of its subject (`docs/design.md` §10, \"What a
    -- session is about\"): the ticket and the pull request it holds, the ticket it last read,
    -- and the subject last said, which a change is told against.
    CREATE TABLE agent_subjects (
        agent TEXT PRIMARY KEY REFERENCES agents (id) ON DELETE CASCADE,
        held  TEXT NOT NULL,
        shown TEXT
    ) STRICT;
",
    "
    -- The local ghost of each session another machine lists (`docs/remote.md`, \"Machines are
    -- one\"): what that machine shows of it, masked there, kept current from its events, so that
    -- it opens at once and while that machine is off. One row per session, by its machine's key:
    -- its tree and its waits (`view`, JSON), whether it has events earlier than those kept, and
    -- when it last moved; its last events beside it. It only reflects: nothing here acts on it.
    CREATE TABLE ghosts (
        machine TEXT NOT NULL,
        session TEXT NOT NULL,
        view    TEXT,
        earlier INTEGER NOT NULL DEFAULT 0,
        at      INTEGER NOT NULL,
        PRIMARY KEY (machine, session)
    ) STRICT;
    CREATE TABLE ghost_events (
        machine TEXT NOT NULL,
        session TEXT NOT NULL,
        seq     INTEGER NOT NULL,
        event   TEXT NOT NULL,
        PRIMARY KEY (machine, session, seq),
        FOREIGN KEY (machine, session) REFERENCES ghosts (machine, session) ON DELETE CASCADE
    ) STRICT;
",
    "
    -- Who stopped a run that was stopped (`agent`, `user`, `session`, `daemon`): its result says
    -- so, never only that it stopped. `NULL` for any other end, and for a run stopped before.
    ALTER TABLE runs ADD COLUMN stopped_by TEXT;
",
    "
    -- What a finding is about (`bug`, `friction`, `idea`), those kept before all bugs, and the
    -- task the agent was doing each time, which a friction or an idea says.
    ALTER TABLE findings ADD COLUMN kind TEXT NOT NULL DEFAULT 'bug';
    ALTER TABLE finding_occurrences ADD COLUMN task TEXT;
",
    "
    -- What is said of a task's runs looks them up by their project and name: a scan reads past
    -- the output of every run to find a project.
    CREATE INDEX runs_by_task ON runs (project, name);
",
    "
    -- The optimisations on during each turn (`docs/usage.md`, \"What was on\"): their names,
    -- sorted, joined by commas. A row recorded before reads as empty: none was on.
    ALTER TABLE turn_usage ADD COLUMN tuning TEXT NOT NULL DEFAULT '';
",
    "
    -- The agent that made a change recorded in `posts` (kind `change`: a transition, an
    -- assignment, a closing or a merge its tools performed). NULL for every other post.
    ALTER TABLE posts ADD COLUMN agent TEXT;
",
    "
    -- What each turn was for and the effort it ran with (`docs/usage.md`, \"What a turn was
    -- for\"): its purpose, from what launched its agent; the effort, empty when it had none; the
    -- pilot of the review a turn of a review is of. NULL in a row recorded before: unknown.
    ALTER TABLE turn_usage ADD COLUMN effort TEXT;
    ALTER TABLE turn_usage ADD COLUMN purpose TEXT;
    ALTER TABLE turn_usage ADD COLUMN review TEXT;
",
    "
    -- The log is read by name (the marks read back, the workspaces' branches): an index finds
    -- them without walking every event, however many there are. A store may have it already,
    -- made by hand before this migration.
    CREATE INDEX IF NOT EXISTS events_by_name ON events (name, seq);
",
    "
    -- An agent's event's name, beside it: its last event of a name (its last question, its last
    -- report) is found without reading each of its events. A row whose event is gone (a store
    -- edited by hand, foreign keys off) keeps an empty name rather than stop the migration.
    ALTER TABLE agent_events ADD COLUMN name TEXT NOT NULL DEFAULT '';
    UPDATE agent_events SET name = coalesce(
        (SELECT e.name FROM events e WHERE e.seq = agent_events.seq), '');
    CREATE INDEX agent_events_by_name ON agent_events (agent, name, seq);
",
    "
    -- The calls refused and failed in a period (the Usage tab) are read by name and time: an
    -- index finds a period's events without reading each of that name ever stored.
    CREATE INDEX IF NOT EXISTS events_by_name_at ON events (name, at);
",
    "
    -- The live agents, few beside those that ended: the children another machine's agents
    -- launched here are found among them, not in every launch that machine ever made (#1716).
    CREATE INDEX agents_live ON agents (id) WHERE state NOT IN ('ended', 'failed');
",
    "
    -- When this version first started (#1739): an agent is reminded only of what it asked from
    -- then on, so that the first start after the upgrade wakes no session idle on an old request.
    CREATE TABLE unanswered_since (at INTEGER NOT NULL) STRICT;
    INSERT INTO unanswered_since (at)
        VALUES (CAST((julianday('now') - 2440587.5) * 86400000 AS INTEGER));
",
    "
    -- The sessions an agent launched, found from it: a tree is read by its own agents, not by a
    -- scan of every agent for each one it reaches (#1744).
    CREATE INDEX agents_by_launcher ON agents (launched_by);
",
    "
    -- The keys of Flottille's own features (#1808, `docs/vault.md`, \"Feature keys\"): their
    -- metadata only, their secrets the keyring's.
    CREATE TABLE feature_keys (
        feature    TEXT PRIMARY KEY,
        account    TEXT,
        updated_at INTEGER NOT NULL,
        refused    INTEGER NOT NULL DEFAULT 0,
        moved_from TEXT,
        made_from  TEXT,
        -- The entries the upgrade left in the vault, one a line, until the window said so.
        left       TEXT
    ) STRICT;
    -- The features the upgrade is done for: a key removed afterwards is never made again.
    CREATE TABLE features_upgraded (feature TEXT PRIMARY KEY) STRICT;
",
    "
    -- The user's group a vault entry is listed under (#1762): free text, NULL for none.
    ALTER TABLE vault_entries ADD COLUMN entry_group TEXT;
",
    "
    -- A workspace's teardown as the project's was when it was made (#1841), as JSON: run, as
    -- chosen, when it is removed. A workspace made before has none.
    ALTER TABLE workspaces ADD COLUMN teardown TEXT NOT NULL DEFAULT '[]';
",
    "
    -- What `usage.stats` reads beside the turns (#1745), kept by triggers as the events are
    -- written, so that it reads no event's payload. The tool calls refused or failed, as their
    -- `agent.tool_served` said, by when they were answered:
    CREATE TABLE unserved_calls (
        seq     INTEGER PRIMARY KEY REFERENCES events (seq),
        at      INTEGER NOT NULL,
        agent   TEXT,
        outcome TEXT NOT NULL
    ) STRICT;
    CREATE INDEX unserved_calls_by_at ON unserved_calls (at);
    INSERT INTO unserved_calls (seq, at, agent, outcome)
        SELECT seq, at, json_extract(data, '$.agent'), json_extract(data, '$.outcome')
        FROM events INDEXED BY events_by_name WHERE name = 'agent.tool_served'
        AND json_extract(data, '$.outcome') IN ('refused', 'failed');
    CREATE TRIGGER events_keep_unserved_calls AFTER INSERT ON events
        WHEN NEW.name = 'agent.tool_served'
        AND json_extract(NEW.data, '$.outcome') IN ('refused', 'failed')
    BEGIN
        INSERT INTO unserved_calls (seq, at, agent, outcome) VALUES (NEW.seq, NEW.at,
            json_extract(NEW.data, '$.agent'), json_extract(NEW.data, '$.outcome'));
    END;
    -- The last branch of each workspace that was made, kept once it is removed:
    CREATE TABLE workspace_branches (
        project   TEXT NOT NULL,
        workspace TEXT NOT NULL,
        branch    TEXT NOT NULL,
        PRIMARY KEY (project, workspace)
    ) STRICT;
    INSERT OR REPLACE INTO workspace_branches (project, workspace, branch)
        SELECT project, workspace, branch FROM (
            SELECT seq, json_extract(data, '$.project') AS project,
            json_extract(data, '$.workspace') AS workspace,
            json_extract(data, '$.branch') AS branch
            FROM events INDEXED BY events_by_name
            WHERE name IN ('workspace.created', 'workspace.changed'))
        WHERE project IS NOT NULL AND workspace IS NOT NULL AND branch IS NOT NULL
        ORDER BY seq;
    CREATE TRIGGER events_keep_workspace_branches AFTER INSERT ON events
        WHEN NEW.name IN ('workspace.created', 'workspace.changed')
        AND json_extract(NEW.data, '$.project') IS NOT NULL
        AND json_extract(NEW.data, '$.workspace') IS NOT NULL
        AND json_extract(NEW.data, '$.branch') IS NOT NULL
    BEGIN
        INSERT INTO workspace_branches (project, workspace, branch) VALUES (
            json_extract(NEW.data, '$.project'), json_extract(NEW.data, '$.workspace'),
            json_extract(NEW.data, '$.branch'))
        ON CONFLICT (project, workspace) DO UPDATE SET branch = excluded.branch;
    END;
",
    "
    -- The values a run of a task was given for its parameters (#1842), as a JSON object: a
    -- restart gives them again. NULL for a run with none.
    ALTER TABLE runs ADD COLUMN params TEXT;
",
    "
    -- What filled the agent's context at the end of each turn (`docs/usage.md`, \"Where the
    -- tokens go\"), in estimated tokens. NULL in a row of the judge or the compactor, and in a
    -- row recorded before: not recorded. A turn reads the agent's last one by its index.
    ALTER TABLE turn_usage ADD COLUMN filled_instructions INTEGER;
    ALTER TABLE turn_usage ADD COLUMN filled_files INTEGER;
    ALTER TABLE turn_usage ADD COLUMN filled_tools INTEGER;
    ALTER TABLE turn_usage ADD COLUMN filled_replies INTEGER;
    ALTER TABLE turn_usage ADD COLUMN filled_compaction INTEGER;
    CREATE INDEX turn_usage_by_agent ON turn_usage (agent, id);
",
    "
    -- A run a daemon's stop or crash interrupted (#1886), until the next daemon's start told its
    -- agent and started it again if its task asks: 1 until then. And whether its agent asked to
    -- be told when it is ready, which a run started again keeps.
    ALTER TABLE runs ADD COLUMN after_stop INTEGER NOT NULL DEFAULT 0;
    ALTER TABLE runs ADD COLUMN notify INTEGER NOT NULL DEFAULT 0;
",
    "
    -- The Claude account an agent's tree runs on, by its name, and the one each turn ran on
    -- (`docs/agents.md`, \"Accounts\"): NULL for an agent and a turn of before.
    ALTER TABLE agents ADD COLUMN account TEXT;
    ALTER TABLE turn_usage ADD COLUMN account TEXT;
",
    "
    -- The memory of the work (`docs/memory.md`, #1899): its types, data each saying when to use
    -- it; its entries, each of a project or global (`project` NULL), dated, tied to their sources
    -- and linked to each other; the texts an update replaced; the words of each, for a search.
    CREATE TABLE memory_types (
        name     TEXT PRIMARY KEY,
        use_when TEXT NOT NULL,
        -- `flottille` (recorded only), `agents` (filed by the memory writer from agents' notes,
        -- and the user), or `user`.
        writers  TEXT NOT NULL,
        -- `project`, `global` or `both`.
        scopes   TEXT NOT NULL,
        -- Its fields beyond the common ones, as JSON: [{name, required}].
        fields   TEXT NOT NULL DEFAULT '[]',
        -- `built-in`, `user`, or `writer` (the memory writer, and the run that defined it).
        made_by  TEXT NOT NULL DEFAULT 'built-in',
        retired  INTEGER NOT NULL DEFAULT 0
    ) STRICT;
    INSERT INTO memory_types (name, use_when, writers, scopes, fields) VALUES
        ('session', 'A root session started, reported, ended or failed.',
            'flottille', 'project', '[]'),
        ('pull', 'A pull request of the project was opened, merged or closed unmerged.',
            'flottille', 'project', '[]'),
        ('ticket', 'A ticket of the project was closed or reopened.',
            'flottille', 'project', '[]'),
        ('request', 'The user denied a call of the gate, or allowed one against the strong warning.',
            'flottille', 'project', '[]'),
        ('answer', 'The user answered an `ask`.', 'flottille', 'project', '[]'),
        ('decision', 'A choice that engages what follows, with why and what was set aside. A '
            || 'decision that changes an earlier one replaces it.', 'agents', 'both',
            '[{\"name\": \"why\", \"required\": true}, {\"name\": \"set_aside\", \"required\": false}]'),
        ('lesson', 'Something true and not obvious, learned by doing: a failure and its cause, a '
            || 'limit, a trap of the code or of a tool.', 'agents', 'both', '[]'),
        ('preference', 'How the user wants the work done, in the user''s own words, quoted.',
            'agents', 'both', '[{\"name\": \"user_said\", \"required\": true}]'),
        ('memo', 'Anything the user wants kept that no other type holds.', 'user', 'both', '[]');
    CREATE TABLE memory_entries (
        n          INTEGER PRIMARY KEY AUTOINCREMENT,
        -- `M-<n>` for a project entry, `G-` and 8 characters for a global one.
        id         TEXT NOT NULL UNIQUE,
        project    TEXT,
        type       TEXT NOT NULL REFERENCES memory_types (name),
        -- When what it says happened, then when it was made and last updated, in ms.
        at         INTEGER NOT NULL,
        written_at INTEGER NOT NULL,
        updated_at INTEGER NOT NULL,
        -- JSON: `\"flottille\"`, `\"user\"`, or the agent that wrote it.
        by         TEXT NOT NULL,
        title      TEXT NOT NULL,
        body       TEXT NOT NULL DEFAULT '',
        fields     TEXT NOT NULL DEFAULT '{}',
        files      TEXT NOT NULL DEFAULT '{}',
        commits    TEXT NOT NULL DEFAULT '{}',
        -- `current` or `replaced`.
        state      TEXT NOT NULL DEFAULT 'current',
        corrected  INTEGER NOT NULL DEFAULT 0,
        -- The fields that hold text from outside Flottille, as JSON.
        outside    TEXT NOT NULL DEFAULT '[]',
        -- Filled in from the store at the memory's first start.
        filled     INTEGER NOT NULL DEFAULT 0,
        pinned     INTEGER NOT NULL DEFAULT 0,
        -- What a recorded entry is of (`session:<agent>`…): one entry each, updated as it goes.
        recorded   TEXT
    ) STRICT;
    CREATE UNIQUE INDEX memory_entries_recorded ON memory_entries (project, recorded)
        WHERE recorded IS NOT NULL;
    CREATE INDEX memory_entries_by_at ON memory_entries (project, at, n);
    CREATE INDEX memory_entries_by_type ON memory_entries (project, type, at);
    CREATE TABLE memory_revisions (
        id     INTEGER PRIMARY KEY AUTOINCREMENT,
        entry  INTEGER NOT NULL REFERENCES memory_entries (n) ON DELETE CASCADE,
        at     INTEGER NOT NULL,
        by     TEXT NOT NULL,
        title  TEXT NOT NULL,
        body   TEXT NOT NULL,
        fields TEXT NOT NULL
    ) STRICT;
    CREATE INDEX memory_revisions_by_entry ON memory_revisions (entry);
    -- `replaces` (a new decision to the one it changes) or `related`.
    CREATE TABLE memory_links (
        from_entry INTEGER NOT NULL REFERENCES memory_entries (n) ON DELETE CASCADE,
        to_entry   INTEGER NOT NULL REFERENCES memory_entries (n) ON DELETE CASCADE,
        kind       TEXT NOT NULL,
        PRIMARY KEY (from_entry, to_entry, kind)
    ) STRICT;
    CREATE INDEX memory_links_to ON memory_links (to_entry);
    -- A session, a pull request, a ticket, a request, a commit, a file, a message of the user.
    CREATE TABLE memory_sources (
        entry INTEGER NOT NULL REFERENCES memory_entries (n) ON DELETE CASCADE,
        kind  TEXT NOT NULL,
        value TEXT NOT NULL,
        PRIMARY KEY (entry, kind, value)
    ) STRICT;
    CREATE INDEX memory_sources_by_value ON memory_sources (kind, value);
    CREATE VIRTUAL TABLE memory_words USING fts5 (
        title, body, fields, content = 'memory_entries', content_rowid = 'n'
    );
    CREATE TRIGGER memory_entries_words_in AFTER INSERT ON memory_entries BEGIN
        INSERT INTO memory_words (rowid, title, body, fields)
            VALUES (NEW.n, NEW.title, NEW.body, NEW.fields);
    END;
    CREATE TRIGGER memory_entries_words_out AFTER DELETE ON memory_entries BEGIN
        INSERT INTO memory_words (memory_words, rowid, title, body, fields)
            VALUES ('delete', OLD.n, OLD.title, OLD.body, OLD.fields);
    END;
    CREATE TRIGGER memory_entries_words_changed
        AFTER UPDATE OF title, body, fields ON memory_entries BEGIN
        INSERT INTO memory_words (memory_words, rowid, title, body, fields)
            VALUES ('delete', OLD.n, OLD.title, OLD.body, OLD.fields);
        INSERT INTO memory_words (rowid, title, body, fields)
            VALUES (NEW.n, NEW.title, NEW.body, NEW.fields);
    END;
    -- The last event the memory recorded, and the last one its first start filled in: no row
    -- before that start, which fills the last 30 days in.
    CREATE TABLE memory_cursor (
        id          INTEGER PRIMARY KEY CHECK (id = 1),
        seq         INTEGER NOT NULL,
        filled_upto INTEGER NOT NULL
    ) STRICT;
",
    "
    -- The notes agents hand the memory (`docs/memory.md`, \"Who writes\", #1900), kept until the
    -- memory writer files them in an entry or drops them: a note is never lost. `batch` is the
    -- event that ended the turn it was taken in, null while that turn runs.
    CREATE TABLE memory_notes (
        id       INTEGER PRIMARY KEY AUTOINCREMENT,
        project  TEXT NOT NULL,
        agent    TEXT NOT NULL,
        -- JSON: {agent, session, title, role, place, branch}.
        noted_by TEXT NOT NULL,
        at       INTEGER NOT NULL,
        text     TEXT NOT NULL,
        why      TEXT NOT NULL DEFAULT '',
        sources  TEXT NOT NULL DEFAULT '[]',
        outside  INTEGER NOT NULL DEFAULT 0,
        batch    INTEGER
    ) STRICT;
    CREATE INDEX memory_notes_by_batch ON memory_notes (project, batch, id);
    CREATE INDEX memory_notes_by_agent ON memory_notes (agent, batch);
    -- How many notes each agent, and each session, took, filed or not: their caps. `key` is
    -- `agent:<id>` or `session:<root's id>`.
    CREATE TABLE memory_noted (
        key   TEXT PRIMARY KEY,
        count INTEGER NOT NULL
    ) STRICT;
    -- The memory writer's failures in a project, its last error, and, after three, the settings
    -- it waits to see changed before it runs again.
    CREATE TABLE memory_writer (
        project  TEXT PRIMARY KEY,
        failures INTEGER NOT NULL DEFAULT 0,
        error    TEXT,
        blocked  TEXT
    ) STRICT;
    -- The last message of the user each session's notes were filed with: the writer is given
    -- those after it.
    CREATE TABLE memory_filed (
        session TEXT PRIMARY KEY,
        upto    INTEGER NOT NULL
    ) STRICT;
    -- The notes an entry the writer filed was filed and updated from (JSON).
    ALTER TABLE memory_entries ADD COLUMN noted_by TEXT NOT NULL DEFAULT '[]';
",
    "
    -- The ids an entry the user moved to the other scope had (`docs/memory.md`, \"Entries\",
    -- #1904): each leads to the entry it is now.
    CREATE TABLE memory_moved (
        old   TEXT PRIMARY KEY,
        entry INTEGER NOT NULL REFERENCES memory_entries (n) ON DELETE CASCADE
    ) STRICT;
    CREATE INDEX memory_moved_by_entry ON memory_moved (entry);
",
    "
    -- What the digest of the memory filled of the agent's context (`docs/memory.md`, \"What it
    -- costs\", #1902): null for a row recorded before.
    ALTER TABLE turn_usage ADD COLUMN filled_memory INTEGER;
",
    "
    -- The user's global memory as the hub holds it (`docs/memory.md`, \"Machines and the hub\",
    -- #1912). For each global entry (`G-…`) or global type (`type.<name>`) this machine gave the
    -- hub or took from it: the time of that copy, what it held (JSON), the copy as its author
    -- signed it (`flottille_link::Authored`, JSON) and that author (a hex key), the machines it was
    -- sealed for, and whether the hub holds it (0 once a hub of another epoch is met: given again).
    CREATE TABLE memory_hub (
        id         TEXT PRIMARY KEY,
        at         INTEGER NOT NULL,
        plain      TEXT NOT NULL,
        authored   TEXT NOT NULL,
        author     TEXT NOT NULL,
        sealed_for TEXT NOT NULL DEFAULT '[]',
        at_hub     INTEGER NOT NULL DEFAULT 1
    ) STRICT;
    -- The global entries the hub held that were removed here (or moved into a project), and
    -- when: a removal is of its own time, never of the time it is given. Kept a year after that
    -- time, as the hub keeps a tombstone, `given` once the hub took it: a hub of another epoch is
    -- given it again, so that a machine that was off brings nothing removed back.
    CREATE TABLE memory_hub_removed (
        id    TEXT PRIMARY KEY,
        at    INTEGER NOT NULL,
        given INTEGER NOT NULL DEFAULT 0
    ) STRICT;
    CREATE TRIGGER memory_hub_entry_removed AFTER DELETE ON memory_entries
        WHEN OLD.project IS NULL AND OLD.id GLOB 'G-*'
            AND EXISTS (SELECT 1 FROM memory_hub WHERE id = OLD.id) BEGIN
        INSERT OR REPLACE INTO memory_hub_removed (id, at)
            VALUES (OLD.id, CAST(unixepoch('subsec') * 1000 AS INTEGER));
    END;
    CREATE TRIGGER memory_hub_entry_moved AFTER UPDATE OF id, project ON memory_entries
        WHEN OLD.project IS NULL AND OLD.id GLOB 'G-*'
            AND (NEW.project IS NOT NULL OR NEW.id IS NOT OLD.id)
            AND EXISTS (SELECT 1 FROM memory_hub WHERE id = OLD.id) BEGIN
        INSERT OR REPLACE INTO memory_hub_removed (id, at)
            VALUES (OLD.id, CAST(unixepoch('subsec') * 1000 AS INTEGER));
    END;
    -- The copies of another machine taken before their type is here, or while the type of its
    -- name is of the project scope here (as their author signed them, JSON, the machines they
    -- were sealed for, and since when they wait): kept once it comes, a while at most.
    CREATE TABLE memory_hub_waiting (
        id         TEXT PRIMARY KEY,
        authored   TEXT NOT NULL,
        sealed_for TEXT NOT NULL DEFAULT '[]',
        since      INTEGER NOT NULL
    ) STRICT;
    -- The change of each id the hub refused, or this machine held back, and why: not given again
    -- until it changes.
    CREATE TABLE memory_hub_refused (
        id  TEXT PRIMARY KEY,
        at  INTEGER NOT NULL,
        why TEXT NOT NULL
    ) STRICT;
    -- The hub's mark this machine was last sent its memory up to, and the epoch of that mark.
    CREATE TABLE memory_hub_mark (
        id    INTEGER PRIMARY KEY CHECK (id = 1),
        epoch TEXT NOT NULL,
        mark  INTEGER NOT NULL
    ) STRICT;
    -- When each type last changed, in ms: the time of its copy. A change that does not say it is
    -- of now.
    ALTER TABLE memory_types ADD COLUMN changed_at INTEGER;
    -- The types of before: of now, once, so that their time stays the same from one look to the
    -- next.
    UPDATE memory_types SET changed_at = CAST(unixepoch('subsec') * 1000 AS INTEGER)
        WHERE made_by != 'built-in';
    CREATE TRIGGER memory_types_made AFTER INSERT ON memory_types
        WHEN NEW.changed_at IS NULL BEGIN
        UPDATE memory_types SET changed_at = CAST(unixepoch('subsec') * 1000 AS INTEGER)
            WHERE name = NEW.name;
    END;
    CREATE TRIGGER memory_types_changed AFTER UPDATE ON memory_types
        WHEN NEW.changed_at IS OLD.changed_at BEGIN
        UPDATE memory_types SET changed_at = CAST(unixepoch('subsec') * 1000 AS INTEGER)
            WHERE name = NEW.name;
    END;
",
    "
    -- The user pinned the root: the inactivity ending never ends it (`docs/design.md` §5.7).
    ALTER TABLE agents ADD COLUMN pinned INTEGER NOT NULL DEFAULT 0;
",
    "
    -- The passages a message quoted, with the user's answer to each and where each was written
    -- (`docs/protocol.md`, `agent.send`), as JSON: the agent read them in `body`, the window
    -- draws them from here. A composer's draft keeps its quotes the same way.
    ALTER TABLE deliveries ADD COLUMN quotes TEXT NOT NULL DEFAULT '[]';
    ALTER TABLE drafts ADD COLUMN quotes TEXT NOT NULL DEFAULT '[]';
",
    "
    -- Codex takes images now (#2155): what its agents said before is not known any more, so that a
    -- picture is not refused until one of them starts again.
    UPDATE agents SET images = NULL WHERE provider = 'codex' AND images = 0;
",
    "
    -- A line of the conversation the user ran, as a run of its agent (`docs/protocol.md`,
    -- `run.start`).
    ALTER TABLE runs ADD COLUMN by_user INTEGER NOT NULL DEFAULT 0;
",
    "
    -- The block of a message the user ran it from, by the window's own name for it, and how many
    -- of its commands were started (`docs/protocol.md`, `run.check`): the block finds its last run
    -- again. `commands` is what it ran, the words and the folder of each command, as JSON: what a
    -- restart runs, its line never read a second time.
    ALTER TABLE runs ADD COLUMN block TEXT;
    ALTER TABLE runs ADD COLUMN commands TEXT;
    ALTER TABLE runs ADD COLUMN begun INTEGER NOT NULL DEFAULT 1;
    CREATE INDEX runs_by_block ON runs (agent, block) WHERE block IS NOT NULL;
",
];

/// The migrations of the version after dev's (`docs/releases.md`, "The next version"), each by
/// its name, which the store keeps once it is applied (`named_migrations`): applied at every open
/// after the numbered ones, never twice, whatever their place. A `next/X.Y` line adds its own
/// here and never to `MIGRATIONS`: dev's own are merged forward into it numbered, and the number a
/// next build had taken would be the one of dev's later migration, which a store of that build
/// would then never run. Never renamed nor edited once released, and never moved to `MIGRATIONS`.
const NAMED_MIGRATIONS: &[(&str, &str)] = &[
    (
        "routines",
        r#"
    -- The routines (`docs/design.md`, "Routines"): work the daemon starts by itself, as a new
    -- root session, at its time. `next_at` is when its next run is due, null while it is paused;
    -- `delayed` why that is later than its schedule says (a spent quota).
    CREATE TABLE routines (
        id           TEXT PRIMARY KEY,
        name         TEXT NOT NULL UNIQUE,
        project      TEXT NOT NULL,
        prompt       TEXT NOT NULL,
        provider     TEXT,
        model        TEXT,
        effort       TEXT,
        schedule     TEXT NOT NULL,
        zone         TEXT,
        mode         TEXT NOT NULL,
        rings        TEXT NOT NULL,
        paused       INTEGER NOT NULL DEFAULT 0,
        missed_hours INTEGER NOT NULL,
        next_at      INTEGER,
        delayed      TEXT,
        created_at   INTEGER NOT NULL,
        updated_at   INTEGER NOT NULL
    ) STRICT;
    -- Each run of a routine: its session (none for a skipped run), kept with the run once the
    -- session ended, and the mode it started in.
    CREATE TABLE routine_runs (
        id         INTEGER PRIMARY KEY AUTOINCREMENT,
        routine    TEXT NOT NULL REFERENCES routines (id) ON DELETE CASCADE,
        due_at     INTEGER NOT NULL,
        started_at INTEGER NOT NULL,
        ended_at   INTEGER,
        session    TEXT,
        mode       TEXT NOT NULL,
        outcome    TEXT NOT NULL,
        summary    TEXT,
        why        TEXT
    ) STRICT;
    CREATE INDEX routine_runs_by_routine ON routine_runs (routine, id);
    CREATE INDEX routine_runs_by_session ON routine_runs (session);
    -- A run's session that may write nothing, set when the run starts and given to the children
    -- it makes: the gate reads it on the session's own row, whatever becomes of its routine.
    ALTER TABLE agents ADD COLUMN read_only INTEGER NOT NULL DEFAULT 0;
"#,
    ),
    (
        "routine_events",
        r#"
    -- A routine that runs on an event instead of a schedule (#1125): `event` its trigger (JSON),
    -- its `schedule` empty; `seen` what its watch last read (the workflow runs it saw end), so
    -- that a restart of the daemon neither misses nor repeats one; `held_at` and `held` the
    -- events held until its `not_before`, with when they are due.
    ALTER TABLE routines ADD COLUMN event TEXT;
    ALTER TABLE routines ADD COLUMN seen TEXT;
    ALTER TABLE routines ADD COLUMN held_at INTEGER;
    ALTER TABLE routines ADD COLUMN held TEXT;
    -- What started a run of an event, as the forge or the tracker said it.
    ALTER TABLE routine_runs ADD COLUMN trigger TEXT;
"#,
    ),
    (
        "routine_opened",
        r#"
    -- When the user opened a run's result: the windows' dot says a result with something to say
    -- is not opened yet. The runs that ended before this column are taken as opened.
    ALTER TABLE routine_runs ADD COLUMN opened_at INTEGER;
    UPDATE routine_runs SET opened_at = COALESCE(ended_at, started_at);
"#,
    ),
    (
        "routine_items",
        r#"
    -- The list a run's result gave (#1124): its items in the agent's order (JSON), each marked
    -- new or not against the last run's, what left since it, and the markdown given beside them.
    ALTER TABLE routine_runs ADD COLUMN items TEXT;
    ALTER TABLE routine_runs ADD COLUMN left_items TEXT;
    ALTER TABLE routine_runs ADD COLUMN body TEXT;
"#,
    ),
    (
        "routine_made_by",
        r#"
    -- The session of the agent that made a routine with the tool `routine` (#1129); none for
    -- the user's own.
    ALTER TABLE routines ADD COLUMN made_by TEXT;
"#,
    ),
    (
        "routine_edited_by",
        r#"
    -- The session of the agent that edited a routine last with the tool `routine` (#1129).
    ALTER TABLE routines ADD COLUMN edited_by TEXT;
"#,
    ),
    (
        "routine_run_flag",
        r#"
    -- A session that a routine's run started, or one of its tree, set when the run starts and
    -- given to the children it makes: the tool `routine` reads it on the session's own row,
    -- whatever becomes of its routine (a removal forgets its runs).
    ALTER TABLE agents ADD COLUMN routine_run INTEGER NOT NULL DEFAULT 0;
"#,
    ),
    (
        "routine_session",
        r#"
    -- The routine whose run started a session, while the session is the routine's (#1893): it
    -- is no row of the user's sessions. Cleared when the user writes to it.
    ALTER TABLE agents ADD COLUMN routine TEXT;
"#,
    ),
    (
        "notification_held",
        r#"
    -- How many notifications the quiet hours or Do not disturb held since the last that rang
    -- (#1473): the next ring says it, a restart of the daemon in between forgets nothing.
    CREATE TABLE notification_held (
        id    INTEGER PRIMARY KEY CHECK (id = 1),
        count INTEGER NOT NULL
    ) STRICT;
"#,
    ),
    (
        "bots",
        r#"
    -- The bots (`docs/bots.md`): someone the user talks to, not a session. Its agent process runs
    -- on a record of `agents` of the same id, which no list of sessions, tree, cap or sweep reads.
    -- `look` is JSON; `picture` the user's picture, a 128 px square PNG, never sent to an agent.
    CREATE TABLE bots (
        id            TEXT PRIMARY KEY,
        name          TEXT NOT NULL,
        role          TEXT NOT NULL,
        look          TEXT NOT NULL,
        picture       BLOB,
        mode          TEXT NOT NULL,
        session_model TEXT,
        helper_model  TEXT,
        home          TEXT NOT NULL,
        machine       TEXT,
        is_default    INTEGER NOT NULL DEFAULT 0,
        created_at    INTEGER NOT NULL,
        updated_at    INTEGER NOT NULL
    ) STRICT;
"#,
    ),
    (
        "bot_notebook",
        r#"
    -- A bot's notebook (`docs/bots.md`, "Its notebook"): its own free-text working state, written
    -- by the bot alone with `notebook`, at most 8,000 characters.
    ALTER TABLE bots ADD COLUMN notebook TEXT NOT NULL DEFAULT '';
"#,
    ),
    (
        "bot_scope",
        r#"
    -- The projects a bot covers, its leave (`docs/bots.md`, "Its scope"): JSON, "all" or a list
    -- of project names, its home always covered. A bot covers all projects until told otherwise.
    ALTER TABLE bots ADD COLUMN scope TEXT NOT NULL DEFAULT '"all"';
"#,
    ),
    (
        "bot_tasks",
        r#"
    -- A bot's tasks (`docs/bots.md`, "Its tasks"): its own tracking of the work under way, which
    -- the user sees and never manages. `sessions` is a JSON list of the attached sessions' ids;
    -- `carded` once its card was posted in the bot's conversation.
    CREATE TABLE bot_tasks (
        id         INTEGER PRIMARY KEY,
        bot        TEXT NOT NULL,
        title      TEXT NOT NULL,
        state      TEXT NOT NULL,
        sessions   TEXT NOT NULL DEFAULT '[]',
        pull       TEXT,
        ticket     TEXT,
        proof      TEXT,
        reason     TEXT,
        carded     INTEGER NOT NULL DEFAULT 0,
        created_at INTEGER NOT NULL,
        updated_at INTEGER NOT NULL
    ) STRICT;
    CREATE INDEX bot_tasks_of_bot ON bot_tasks (bot);
"#,
    ),
    (
        "routine_bot",
        r#"
    -- The bot that owns a routine (`docs/bots.md`, "Its routines"): the one that made it with the
    -- tool `routine`, which each run's result wakes. None for the user's own, and again once the
    -- bot is removed.
    ALTER TABLE routines ADD COLUMN bot TEXT;
"#,
    ),
    (
        "bot_stale_tasks",
        r#"
    -- Tasks that do not move (`docs/bots.md`): after `stale_days` days without movement, a task
    -- wakes its bot, and again at each such period; `woken_at` is when it last did. `seen` is a
    -- JSON object of the last turn seen of each session attached, by its id: what a session no
    -- machine lists any more counts from.
    ALTER TABLE bots ADD COLUMN stale_days INTEGER NOT NULL DEFAULT 3;
    ALTER TABLE bot_tasks ADD COLUMN woken_at INTEGER;
    ALTER TABLE bot_tasks ADD COLUMN seen TEXT NOT NULL DEFAULT '{}';
"#,
    ),
    (
        "memory_bot",
        r#"
    -- A bot's own memory (`docs/memory.md`, "A bot's memory"): an entry of no project whose `bot`
    -- is the bot's id is that bot's alone, read by no other bot and no session, never sent to the
    -- hub. A global entry has neither.
    ALTER TABLE memory_entries ADD COLUMN bot TEXT;
    CREATE INDEX memory_entries_of_bot ON memory_entries (bot, at, n) WHERE bot IS NOT NULL;
"#,
    ),
    (
        "bot_model",
        r#"
    -- The model a bot itself runs on (`docs/bots.md`, "Its settings"), null for its provider's
    -- default, and the effort of it and of the sessions and helpers it launches, null for the
    -- model's own.
    ALTER TABLE bots ADD COLUMN bot_model TEXT;
    ALTER TABLE bots ADD COLUMN bot_effort TEXT;
    ALTER TABLE bots ADD COLUMN session_effort TEXT;
    ALTER TABLE bots ADD COLUMN helper_effort TEXT;
"#,
    ),
    (
        "bot_show_work",
        r#"
    -- A bot speaks to the user through `tell` (`docs/bots.md`, "What the user sees"): its page
    -- shows the rest of its turns, its work, only when the user turned this on for it.
    ALTER TABLE bots ADD COLUMN show_work INTEGER NOT NULL DEFAULT 0;
    -- A message of the user's the bot has not answered yet, and where its reminder stands
    -- (`owed`, `reminded`, `last`): kept so that a restart of the daemon forgets none.
    ALTER TABLE bots ADD COLUMN owed TEXT;
"#,
    ),
    (
        "bot_no_home",
        r#"
    -- A bot has no home project (`docs/bots.md`, "Its process"): its scope stays as it was, its
    -- old home already in it, and its agent record is of no project. The daemon puts that record
    -- in the bot's own folder at its start, which the store does not know.
    UPDATE agents SET project = '' WHERE id IN (SELECT id FROM bots);
    ALTER TABLE bots DROP COLUMN home;
"#,
    ),
    (
        "bot_ceiling",
        r#"
    -- A bot compacts at a ceiling of its own (`docs/bots.md`, "Its compaction"): the size of its
    -- context, in tokens, past which it compacts at rest, whatever its window.
    ALTER TABLE bots ADD COLUMN ceiling INTEGER NOT NULL DEFAULT 120000;
"#,
    ),
    (
        "bot_apart",
        r#"
    -- A bot set apart from the user's others (`docs/bots.md`, "Bots between them"): it writes to
    -- none and takes no message of theirs.
    ALTER TABLE bots ADD COLUMN apart INTEGER NOT NULL DEFAULT 0;
    -- The bound of a bot's agent started or written to for another bot: JSON, that bot's name and
    -- the mode it wrote in, above which the agent's calls are never judged.
    ALTER TABLE agents ADD COLUMN lent TEXT;
    -- The same of a call held while its agent was bound: it is done under it, whenever it is allowed.
    ALTER TABLE approval_requests ADD COLUMN lent TEXT;
"#,
    ),
    (
        "bot_task_handoff",
        r#"
    -- A stopped task's handoff (#2077): a JSON object, what the last session its bot stopped
    -- before its work was done wrote in its last turn, or why it wrote none.
    ALTER TABLE bot_tasks ADD COLUMN handoff TEXT;
"#,
    ),
    (
        "calls_across",
        r#"
    -- The calls that write another machine's agents made here (#2171), each by its caller stood in
    -- for here and the id its machine gave it, with what it was answered (none while it is played,
    -- or when the daemon stopped before it was): a call sent again is answered, never played twice.
    CREATE TABLE served_calls (
        caller TEXT NOT NULL,
        id     TEXT NOT NULL,
        answer TEXT,
        at     INTEGER NOT NULL,
        PRIMARY KEY (caller, id)
    ) STRICT;
    -- The watches of this machine's bots that another machine holds for one of their tasks, as that
    -- machine said them.
    CREATE TABLE task_watches (
        machine TEXT NOT NULL,
        id      TEXT NOT NULL,
        bot     TEXT NOT NULL,
        task    INTEGER NOT NULL,
        source  TEXT NOT NULL,
        named   TEXT NOT NULL,
        PRIMARY KEY (machine, id)
    ) STRICT;
"#,
    ),
    (
        "calls_asked",
        r#"
    -- The calls of this machine's agents sent to another (#2171), kept before they are sent and
    -- until their answer is handed: what became of one whose answer never came is asked, whatever
    -- was cut or restarted. `reads` says that nothing of it is done twice.
    CREATE TABLE asked_calls (
        id      TEXT PRIMARY KEY,
        machine TEXT NOT NULL,
        name    TEXT NOT NULL,
        agent   TEXT NOT NULL,
        tool    TEXT NOT NULL,
        reads   INTEGER NOT NULL,
        at      INTEGER NOT NULL
    ) STRICT;
    -- The request whose call, once allowed, gave the result: its answer names it.
    ALTER TABLE tool_results ADD COLUMN request INTEGER;
"#,
    ),
    (
        "delivery_seen",
        r#"
    -- The asks a message answers (#2219), as JSON: those whose card was in front of the user as
    -- they wrote it, or the one a bot said; JSON's null when that is not known. SQL's null for a
    -- message of before, which answered every ask asked before it and still does, so that no ask
    -- it closed opens again.
    ALTER TABLE deliveries ADD COLUMN seen TEXT DEFAULT '[]';
    UPDATE deliveries SET seen = NULL WHERE kind = 'user';
"#,
    ),
    (
        "request_does",
        r#"
    -- What a request's call does (#2232), as JSON: what is compared when it is performed, beside
    -- `says`, the words its card shows. NULL for a request of before.
    ALTER TABLE approval_requests ADD COLUMN does TEXT;
"#,
    ),
    (
        "bot_agents_unmarked",
        r#"
    -- A bot's agent is judged as any other (#2223): one that runs as Flottille is updated loses the
    -- mark of a read-only routine's run it was made with, launched by a bot of this machine or, as
    -- its launch says, of another.
    UPDATE agents SET read_only = 0 WHERE parent IN (SELECT id FROM bots) OR id IN (
        SELECT agent FROM launches WHERE way = 'in' AND kind = 'child' AND agent IS NOT NULL
        AND json_extract(asked, '$.asked.bot') IS NOT NULL);
"#,
    ),
    (
        "bot_task_proof",
        r#"
    -- The file kept of a task's proof that is no link (#2224): a JSON object, the number of the
    -- event that keeps it and its name; `proof` says it in words, which a former build shows.
    ALTER TABLE bot_tasks ADD COLUMN proof_file TEXT;
"#,
    ),
    (
        "calls_asked_coded",
        r#"
    -- Whether what was sent is a launch with its code, by its own name, and not a call (#2282).
    ALTER TABLE asked_calls ADD COLUMN coded INTEGER NOT NULL DEFAULT 0;
"#,
    ),
    (
        "forge_rerun",
        r#"
    -- `forge` `checks` only reads since #2229, and `rerun` starts the failed jobs again: a request
    -- held under the old name still does what its card says.
    UPDATE approval_requests SET arguments = json_set(arguments, '$.action', 'rerun')
        WHERE tool = 'forge' AND json_extract(arguments, '$.action') = 'checks';
"#,
    ),
    (
        "removals_cut",
        r#"
    -- A workspace's removal from the moment its files go (#2311), as JSON: what a daemon started
    -- after one that stopped meanwhile needs to finish it. NULL when none is under way.
    ALTER TABLE workspaces ADD COLUMN removal TEXT;
    -- The folders of removed projects, renamed and not deleted yet, wherever they are.
    CREATE TABLE left_folders (path TEXT PRIMARY KEY) STRICT;
"#,
    ),
    (
        "memory_note_ends",
        r#"
    -- What became of each note once it left `memory_notes` (#2357): filed in `entry`, merged into
    -- it (`updated`) or dropped and `why`; never its text again. `told`: its agent was told it was
    -- dropped. Bounded in time and number (`NOTE_ENDS`).
    CREATE TABLE memory_note_ends (
        note    INTEGER PRIMARY KEY,
        project TEXT NOT NULL,
        agent   TEXT NOT NULL,
        session TEXT NOT NULL,
        at      INTEGER NOT NULL,
        state   TEXT NOT NULL,
        entry   TEXT,
        why     TEXT,
        told    INTEGER NOT NULL DEFAULT 0
    ) STRICT;
    CREATE INDEX memory_note_ends_by_agent ON memory_note_ends (agent, told);
    -- The failed tries to file a batch, on each of its notes: how many, the last one's error and
    -- when, and, after three, the writer's settings it waits to see changed. What a project's
    -- writer had failed at was its oldest batch.
    ALTER TABLE memory_notes ADD COLUMN failures INTEGER NOT NULL DEFAULT 0;
    ALTER TABLE memory_notes ADD COLUMN error TEXT;
    ALTER TABLE memory_notes ADD COLUMN tried_at INTEGER;
    ALTER TABLE memory_notes ADD COLUMN blocked TEXT;
    UPDATE memory_notes SET (failures, error, blocked) =
        (SELECT w.failures, w.error, w.blocked FROM memory_writer w
         WHERE w.project = memory_notes.project)
        WHERE project IN (SELECT project FROM memory_writer)
        AND batch = (SELECT min(o.batch) FROM memory_notes o
                     WHERE o.project = memory_notes.project);
"#,
    ),
    (
        "left_folders_made",
        r#"
    -- What finishes the removal of the project a left folder was of (#2326), as JSON, kept before
    -- it is renamed. NULL for a folder left by a version before it.
    ALTER TABLE left_folders ADD COLUMN made TEXT;
"#,
    ),
    (
        "quota_limits",
        r#"
    -- The usage limits reached, each of a provider's account (`docs/design.md` §5.9): `account`
    -- empty for a provider that has one, `model` the model a limit is of, empty for the whole
    -- account's; `reset_at` NULL when it is not known: one session tries again at `try_at`, after
    -- `tries` of them; `since` when it was first said, `seq` the event that last said it, `windows`
    -- the account's windows then; `over_at` once it is over, kept a while to know it again.
    CREATE TABLE quota_limits (
        provider TEXT NOT NULL,
        account  TEXT NOT NULL,
        model    TEXT NOT NULL,
        reset_at INTEGER,
        since    INTEGER NOT NULL,
        seq      INTEGER NOT NULL,
        windows  TEXT NOT NULL DEFAULT '[]',
        tries    INTEGER NOT NULL DEFAULT 0,
        try_at   INTEGER,
        over_at  INTEGER,
        passed_at INTEGER,
        PRIMARY KEY (provider, account, model)
    ) STRICT;
    -- `stopped`: a turn of the agent's own was stopped, or it only holds what would wake it; every
    -- wait of before was of the first kind. `going`: it was let go, its turn not ended yet.
    -- `again_at`: it waits alone, a refusal that is no limit of the account's, after `tries`.
    -- `held`: the limit is over and the user chose not to resume it, the deliveries that wait.
    ALTER TABLE quota_waits ADD COLUMN stopped INTEGER NOT NULL DEFAULT 1;
    ALTER TABLE quota_waits ADD COLUMN going INTEGER NOT NULL DEFAULT 0;
    ALTER TABLE quota_waits ADD COLUMN tries INTEGER NOT NULL DEFAULT 0;
    ALTER TABLE quota_waits ADD COLUMN again_at INTEGER;
    ALTER TABLE quota_waits ADD COLUMN held TEXT;
    -- What waited for no known reset, or for one long past, is no limit of today: those sessions
    -- stay at rest. The others wait on their account's, the last one said (SQLite takes the other
    -- columns of the row that has the maximum).
    DELETE FROM quota_waits
        WHERE reset_at IS NULL OR reset_at < CAST(unixepoch('subsec') * 1000 AS INTEGER) - 3600000;
    INSERT INTO quota_limits (provider, account, model, reset_at, since, seq)
        SELECT provider, account, '', reset_at, limited_at, 0 FROM (
            SELECT a.provider AS provider,
                CASE a.provider WHEN 'claude' THEN coalesce(a.account, 'Default') ELSE '' END
                    AS account,
                w.reset_at AS reset_at, max(w.limited_at) AS limited_at
            FROM quota_waits w JOIN agents a ON a.id = w.agent GROUP BY 1, 2);
"#,
    ),
    (
        "runs_allowed",
        r#"
    -- What a run of a task was allowed to run (#2392), as the digests of its line, its folder and
    -- the services it needs, in JSON: a restart runs nothing else without the user. NULL for a
    -- line, and for a run of a version before it.
    ALTER TABLE runs ADD COLUMN allowed TEXT;
"#,
    ),
    (
        "bot_worn",
        r#"
    -- What a bot's face wears (`docs/bots.md`, "Its look"), kept beside its look: JSON, the eyes, the
    -- top, the mark and the temper it last had, `{}` for a face that was chosen without them. It
    -- outlives another look and a former build, which drops them from `look`. NULL for a bot of
    -- before, whose face was never chosen nor given.
    ALTER TABLE bots ADD COLUMN worn TEXT;
"#,
    ),
    (
        "request_started",
        r#"
    -- The agent a request's launch started (#2496), once it was played: what the request kept of
    -- its brief is masked again once that agent's workspace is ready. NULL for any other request.
    ALTER TABLE approval_requests ADD COLUMN started TEXT;
"#,
    ),
    (
        "runs_listed",
        r#"
    -- `run.list` is asked at each refresh of a window (#2512). A run's row holds what it printed,
    -- 64 KiB at most: the runs going on, and the last ones an agent ended, are found by these
    -- alone, however many runs the store keeps.
    CREATE INDEX runs_running ON runs (agent, started_at) WHERE state = 'running';
    CREATE INDEX runs_ended ON runs (agent, ended_at, id)
        WHERE state != 'running' AND dismissed = 0;
"#,
    ),
    (
        "bot_listens",
        r#"
    -- What a bot listens to of what the user's programs announce (#2365, `docs/bots.md`, "What it
    -- listens to"), for good: `asked` is the title, the program, its events, the condition and the
    -- note, `heard` what came of it lately and what waits to be told, both JSON.
    CREATE TABLE bot_listens (
        id      INTEGER PRIMARY KEY AUTOINCREMENT,
        bot     TEXT NOT NULL,
        asked   TEXT NOT NULL,
        paused  INTEGER NOT NULL DEFAULT 0,
        heard   TEXT NOT NULL DEFAULT '{}',
        made_at INTEGER NOT NULL
    ) STRICT;
    CREATE INDEX bot_listens_by_bot ON bot_listens (bot);
    -- The events other machines sent that were taken, the last ones: one sent again is taken once.
    CREATE TABLE announced_ids (
        seq INTEGER PRIMARY KEY AUTOINCREMENT,
        id  TEXT NOT NULL UNIQUE
    ) STRICT;
"#,
    ),
    (
        "served_writes",
        r#"
    -- What the user wrote on another machine while this one was off, and this one served
    -- (`docs/remote.md`): the number of each request, written with what it changed, so that one sent
    -- again is not served again. `until`: when it can no longer come; `refused`: why, if it was.
    CREATE TABLE served_writes (
        nonce   TEXT PRIMARY KEY,
        until   INTEGER NOT NULL,
        refused TEXT
    ) STRICT;
"#,
    ),
    (
        "bot_task_waits_for",
        r#"
    -- Whom a bot's task waits for, other than the user (#2614, `docs/bots.md`, "Its tasks"): JSON,
    -- `by` the names, `why`, `since` and whether the bot was told that it lasts. Its state stays
    -- `in_progress`, which a former build reads. NULL while it waits for nobody else.
    ALTER TABLE bot_tasks ADD COLUMN waits_for TEXT;
"#,
    ),
    (
        "bot_account",
        r#"
    -- The account a bot runs on (#2574, `docs/bots.md`, "Its account"): empty for the active one,
    -- else its name. NULL for a bot of before, which keeps the one it is on (`bots::settle`).
    ALTER TABLE bots ADD COLUMN account TEXT;
    -- The account an agent is about to run on, once its turn ended (`docs/agents.md`, "A change of
    -- account"): NULL while none was asked.
    ALTER TABLE agents ADD COLUMN next_account TEXT;
    CREATE INDEX agents_to_change_account ON agents (id) WHERE next_account IS NOT NULL;
"#,
    ),
    (
        "session_provider",
        r#"
    -- The provider an agent is about to run on with `next_account`, when it is another than its own
    -- (#2573, `docs/agents.md`, "A change of account"): NULL while it keeps its own.
    ALTER TABLE agents ADD COLUMN next_provider TEXT;
    -- Where it ran before it went there, and the session it had, as JSON, until the new one was told
    -- what came before: NULL once it was.
    ALTER TABLE agents ADD COLUMN former TEXT;
    -- The new session has never opened since.
    ALTER TABLE agents ADD COLUMN unopened INTEGER NOT NULL DEFAULT 0;
"#,
    ),
    (
        "bot_provider",
        r#"
    -- The providers of the sessions and of the helpers a bot launches (#2667, `docs/bots.md`, "Its
    -- settings"): NULL for the bot's own, which its agent's row says.
    ALTER TABLE bots ADD COLUMN session_provider TEXT;
    ALTER TABLE bots ADD COLUMN helper_provider TEXT;
"#,
    ),
    (
        "turn_bot",
        r#"
    -- The bot each turn was for (#2706, `docs/usage.md`, "The bot"): its id, empty for none, NULL
    -- while it is not known, and its name then.
    ALTER TABLE turn_usage ADD COLUMN bot TEXT;
    ALTER TABLE turn_usage ADD COLUMN bot_name TEXT;
    -- The turns of before, by their session, while it is known: down from each bot, of this machine
    -- or of another whose launch here said so, and from each session of the user's own, to what they
    -- launched. A session detached, or released by a bot that is gone, says no longer whose it was.
    CREATE TEMP TABLE bot_of (agent TEXT PRIMARY KEY, bot TEXT NOT NULL, name TEXT) STRICT;
    WITH RECURSIVE down(agent, bot, name) AS (
        SELECT id, id, name FROM bots
        UNION
        SELECT caller || '@' || machine, caller, (
            SELECT json_extract(said.value, '$.name')
            FROM machine_sessions, json_each(machine_sessions.list, '$.bots') AS said
            WHERE machine_sessions.machine = launches.machine
              AND json_extract(said.value, '$.id') = launches.caller
        ) FROM launches
        WHERE way = 'in'
          AND CASE WHEN json_valid(asked) THEN json_type(asked, '$.asked.bot') END = 'object'
        UNION
        SELECT id, '', NULL FROM agents
        WHERE parent IS NULL AND launched_by IS NULL AND detached_from IS NULL
          AND instr(id, '@') = 0 AND id NOT IN (SELECT id FROM bots)
          AND id NOT IN (SELECT agent FROM launches WHERE way = 'in' AND agent IS NOT NULL)
          AND NOT EXISTS (SELECT 1 FROM deliveries
              WHERE deliveries.agent = agents.id AND deliveries.kind = 'launched')
        UNION
        SELECT agents.id, down.bot, down.name FROM down JOIN agents ON agents.parent = down.agent
        UNION
        SELECT agents.id, down.bot, down.name FROM down
            JOIN agents ON agents.launched_by = down.agent
    )
    INSERT OR IGNORE INTO bot_of SELECT agent, bot, name FROM down;
    UPDATE turn_usage SET bot = bot_of.bot, bot_name = bot_of.name
        FROM bot_of WHERE bot_of.agent = turn_usage.session;
    DROP TABLE bot_of;
"#,
    ),
    (
        "provider_accounts",
        r#"
    -- What is kept of a provider's account, by its name, its key everywhere (#2702,
    -- `docs/agents.md`, "Accounts"): `shown` the name the user has it shown by, NULL for its own;
    -- `limits` the windows of its usage limits a session last said, and when.
    CREATE TABLE provider_accounts (
        provider  TEXT NOT NULL,
        account   TEXT NOT NULL,
        shown     TEXT,
        limits    TEXT,
        limits_at INTEGER,
        PRIMARY KEY (provider, account)
    ) STRICT;
"#,
    ),
    (
        "bot_models",
        r#"
    -- The models a bot may use for its sessions and for its helpers (#2795, `docs/bots.md`, "The
    -- models it may use"): JSON, the usual one first. `session_model`, `session_provider` and
    -- `session_effort` say that first one, and so do the helpers', which a former build reads and
    -- writes: when they say another, they are right. NULL for a bot of before. The helpers' is
    -- `{"as_sessions": [provider, model, effort]}` while they follow the sessions', with what
    -- their former columns say then.
    ALTER TABLE bots ADD COLUMN session_models TEXT;
    ALTER TABLE bots ADD COLUMN helper_models TEXT;
"#,
    ),
    (
        "bot_pieces",
        r#"
    -- The new pieces of a bot's face (#2694, `docs/bots.md`, "Its look"), as `worn` has them: JSON,
    -- kept apart as a former build writes `look` and `worn` without them. NULL while it has none.
    ALTER TABLE bots ADD COLUMN pieces TEXT;
"#,
    ),
    (
        "task_watch_waits",
        r#"
    -- What a watch another machine holds for a bot's task waits for (#2678, `docs/bots.md`, "What it
    -- is doing"), as that machine last said it: JSON. NULL from a machine or a build of before.
    ALTER TABLE task_watches ADD COLUMN waits TEXT;
"#,
    ),
    (
        "deliveries_came",
        r#"
    -- What came to an agent and what came of it (#2762, `docs/bots.md`, "What came to it"). `came`:
    -- the things the delivery tells, each with its source and a short line, as JSON, NULL for one of
    -- before and for any that tells none. `turn`: the number of the `agent.prompted` of the turn it
    -- went into last, whose events say how it ended.
    ALTER TABLE deliveries ADD COLUMN came TEXT;
    ALTER TABLE deliveries ADD COLUMN turn INTEGER;
    CREATE INDEX deliveries_told ON deliveries (created_at)
        WHERE kind IN ('subscription', 'announced', 'routine-ran');
    -- A list of the source was cut at its cap once: what was past it was never read, and `note` is
    -- the last round's alone. A source of before that holds as many as a cap is taken for one.
    ALTER TABLE fetch_cursors ADD COLUMN cut INTEGER NOT NULL DEFAULT 0;
    UPDATE fetch_cursors SET cut = 1 WHERE (
        SELECT count(*) FROM items WHERE items.project = fetch_cursors.project
            AND items.kind = fetch_cursors.kind
            AND (items.kind = 'ticket' OR items.repository = fetch_cursors.target)
    ) >= CASE source WHEN 'jira' THEN 10000 ELSE 1000 END;
"#,
    ),
    (
        "follows",
        r#"
    -- The addresses Flottille reads now and then (#2780, `docs/follows.md`), never the address
    -- itself, which the keyring holds: `every` in minutes, `read` how the reads went and `items` what
    -- is ahead as it was read last, both JSON.
    CREATE TABLE follows (
        id      TEXT PRIMARY KEY,
        name    TEXT NOT NULL UNIQUE COLLATE NOCASE,
        kind    TEXT NOT NULL,
        every   INTEGER NOT NULL,
        made_at INTEGER NOT NULL,
        read    TEXT NOT NULL,
        items   TEXT NOT NULL
    ) STRICT;
    -- Who has leave to follow each, `<agent>@<machine>` for one of another machine: `stopped` by
    -- itself, `told` what waits for it and what its last wake tells, JSON.
    CREATE TABLE follow_agents (
        address TEXT NOT NULL,
        agent   TEXT NOT NULL,
        stopped INTEGER NOT NULL DEFAULT 0,
        told    TEXT NOT NULL DEFAULT '{}',
        UNIQUE (address, agent)
    ) STRICT;
    -- What happened to each, the last ones: `what` in JSON.
    CREATE TABLE follow_news (
        id      INTEGER PRIMARY KEY AUTOINCREMENT,
        address TEXT NOT NULL,
        at      INTEGER NOT NULL,
        what    TEXT NOT NULL
    ) STRICT;
    CREATE INDEX follow_news_by_address ON follow_news (address, id);
"#,
    ),
    (
        "request_deed",
        r#"
    -- What a held call does, as Flottille reads it (#2684, `docs/tools.md`, "What a request says"):
    -- JSON. NULL for one asked before.
    ALTER TABLE approval_requests ADD COLUMN deed TEXT;
"#,
    ),
    (
        "bot_faces_moved",
        r#"
    -- The look a bot's face was moved to when the faces were drawn again (#2695, `docs/bots.md`,
    -- "Its look"), beside the one it had: it holds while `look` is still `moved_from`, which a build
    -- of before reads and draws. `moved_from` is NULL for a bot not looked at yet, and empty for one
    -- made since, or whose look had nothing to move.
    ALTER TABLE bots ADD COLUMN moved TEXT;
    ALTER TABLE bots ADD COLUMN moved_from TEXT;
"#,
    ),
];

/// How many of each extension's own migrations were applied (`docs/extensions.md`, "Data"): its
/// tables, `ext_<name>_…`, are brought up to date as the store's are, and kept when it is turned
/// off. Made at every open after the core's migrations, never as one of them, so that its place
/// never depends on how many the core has.
const EXTENSION_MIGRATIONS: &str = "
    CREATE TABLE IF NOT EXISTS extension_migrations (
        name    TEXT PRIMARY KEY,
        applied INTEGER NOT NULL
    ) STRICT;
";

/// A child an agent of another machine launched here was stored with no parent at depth 0 before
/// #1274, a root's place, and a beta of it put it at depth 1 but left the agents it had started
/// here at theirs: each is put at its place in the tree (`docs/remote.md`, "A tree across
/// machines"), the remote child at its caller's depth plus one, as its launch says (1 when it
/// says none), and each agent under it one lower than its parent, so that a stop ordered by depth
/// ends them before it. A depth is only ever raised, never lowered, and an agent no launch of a
/// child names, nor any under it, is left alone: made at every open rather than as a numbered
/// migration, it changes nothing once done.
const REMOTE_CHILDREN_DEPTH: &str = "
    WITH RECURSIVE placed(id, level) AS (
        SELECT agents.id, max(agents.depth, 1 + coalesce((
            SELECT max(json_extract(launches.asked, '$.asked.depth')) FROM launches
            WHERE launches.way = 'in' AND launches.kind = 'child' AND launches.agent = agents.id
              AND json_valid(launches.asked)
        ), 0))
        FROM agents
        WHERE agents.parent IS NULL
          AND agents.id IN (SELECT agent FROM launches WHERE way = 'in' AND kind = 'child')
        UNION ALL
        SELECT agents.id, placed.level + 1 FROM agents JOIN placed ON agents.parent = placed.id
    )
    UPDATE agents SET depth = placed.level FROM placed
    WHERE placed.id = agents.id AND placed.level > agents.depth;
";

/// The accounts of an agent's tree with the providers other than the one the column `account` is of
/// (`agent::FIRST_WITH_ACCOUNTS`), when they are not the first ones (`docs/agents.md`, "Accounts").
/// Made at every open, never as a numbered migration, so that a former build still opens the store:
/// it runs every other provider on its first account, and reads none of this.
const AGENT_ACCOUNTS: &str = "
    CREATE TABLE IF NOT EXISTS agent_accounts (
        agent    TEXT NOT NULL REFERENCES agents (id) ON DELETE CASCADE,
        provider TEXT NOT NULL,
        account  TEXT NOT NULL,
        PRIMARY KEY (agent, provider)
    ) STRICT;
";

/// The column after `AGENT_COLUMNS` in a row read by `agent_row`: those accounts, in JSON.
const OTHER_ACCOUNTS: &str = "(SELECT json_group_object(provider, account) FROM agent_accounts \
     WHERE agent_accounts.agent = agents.id)";

const REQUEST_COLUMNS: &str = "number, agent, call_key, tool, arguments, shown, reasons, sensitive, \
    identity, held_by, forwards, state, decision, created_at, decided_at, kind, says, judgement, place, digest, \
     does, deed";

const RUN_COLUMNS: &str = "id, agent, name, line, folder, state, exit_code, signal, started_at, \
    ended_at, output, dismissed, project, ready, url, url_error, workspace, by_user";

/// A run's row as what is said of a task's runs needs it, in the order of `RUN_COLUMNS`: its line,
/// folder and what it printed are left unread (an output is up to 80 KiB a row). `?1` is the
/// project the query filters on.
const TASK_RUN_COLUMNS: &str = "id, agent, name, '', '', state, exit_code, signal, started_at, \
    ended_at, '', 0, ?1, NULL, NULL, NULL, workspace, by_user";

const AGENT_COLUMNS: &str = "id, provider, role, project, workspace, folder, state, state_reason, \
    created_at, updated_at, active_at, ended_at, chosen_model, chosen_effort, chosen_mode, \
    taken_model, taken_effort, taken_mode, native_id, agent_version, instructions, tools, parent, \
    depth, epoch, title, brief, reported_at, quiet_turns, waiting_on_answer, reopens, images, gate_mode, \
    launched_by, pending_model, pending_effort, exchanged_at, led, detached_from, titled_by, account, \
    routine, pinned";

/// What a composer of the window holds and did not send, as the store keeps it.
#[derive(Clone, Debug, PartialEq)]
pub struct KeptDraft {
    pub text: String,
    /// The names of its pictures' files.
    pub pictures: Vec<String>,
    pub quotes: Vec<crate::quote::Quote>,
}

const DELIVERY_COLUMNS: &str = "id, agent, kind, body, urgency, state, created_at, sent_at, images, typed, commands, quotes, \
    seen, came";

/// The kind and the time of the last delivery a launch on another machine sent here.
pub type Heard = (String, u64);

/// What changes on an agent; what is left `None` stays as it is.
#[derive(Clone, Debug, Default)]
pub struct AgentChange {
    pub state: Option<AgentState>,
    /// Set with the state: `None` there forgets the reason.
    pub state_reason: Option<String>,
    pub native_id: Option<String>,
    pub agent_version: Option<String>,
    pub reopens: Option<bool>,
    pub images: Option<bool>,
    /// Only the user changes it (`agent.mode`).
    pub gate_mode: Option<GateMode>,
    /// Only the user changes it (`agent.pin`).
    pub pinned: Option<bool>,
    pub taken: Option<Choices>,
    /// The model and the effort a later process opens with (the mode is left as it is).
    pub chosen: Option<Choices>,
    /// The model and the effort to set before the next prompt; `Some` of none forgets them.
    pub pending: Option<Choices>,
    /// `Some(None)` forgets it.
    pub reported_at: Option<Option<u64>>,
    pub quiet_turns: Option<u32>,
    pub waiting_on_answer: Option<bool>,
    pub led: Option<bool>,
    /// The user detached the session from the agent that started it: `launched_by` is cleared,
    /// `detached_from` keeps that agent (`docs/tools.md`, "Detach").
    pub detached_from: Option<String>,
}

/// A new session that replaces an agent's ([`Store::renew_agent`]).
#[derive(Clone, Debug, Default)]
pub struct Renewal<'a> {
    pub agent: &'a str,
    pub reason: &'a str,
    /// It counts against the agent's limit of replacements.
    pub counted: bool,
    /// Its open questions stay open (a bot's compaction): the new session waits on them.
    pub keeps_questions: bool,
    /// Where it runs from now on, when that is what changes: it then waits no more for the limit of
    /// the account it had.
    pub to: Option<&'a Move<'a>>,
    /// It goes back to the session it had there ([`Store::former`]), which the one that replaced it
    /// never opened for.
    pub back: bool,
    /// The starts of the ids of what its old sessions were still to be given.
    pub superseded: &'a [&'a str],
    /// What the new session starts from, in order.
    pub given: &'a [Delivery],
}

/// Where the user has an agent run next (`docs/agents.md`, "A change of account").
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Next {
    /// Another provider than its own; `None` while it keeps it.
    pub provider: Option<String>,
    /// The account, by its name; empty for a provider that has one.
    pub account: String,
}

/// What an agent had where it ran before its last change, whose new session was told nothing yet: the
/// session it goes back to, as it was.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Former {
    pub provider: String,
    pub account: Option<String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub other_accounts: BTreeMap<String, String>,
    /// `None` when it had none that knew the conversation: it starts there anew.
    pub native_id: Option<String>,
    agent_version: Option<String>,
    images: Option<bool>,
    chosen: Choices,
    taken: Choices,
    tools: Vec<String>,
    /// [`Move::back`], once it has it again.
    #[serde(default)]
    back: Option<Value>,
}

impl Former {
    /// The account it ran on there: `None` when nothing says it, which is the first one.
    pub fn account_there(&self) -> Option<&str> {
        match self.provider == FIRST_WITH_ACCOUNTS {
            true => self.account.as_deref(),
            false => self.other_accounts.get(&self.provider).map(String::as_str),
        }
    }
}

/// An agent runs somewhere else from now on ([`Renewal::to`], [`Store::take_next`]).
#[derive(Clone, Debug)]
pub struct Move<'a> {
    pub next: &'a Next,
    /// With another provider: what it runs on there, and its tools by that provider's names.
    pub chosen: Choices,
    pub tools: Vec<String>,
    /// The data of its `agent.account_changed`, for an agent whose conversation says it.
    pub said: Option<Value>,
    /// The same for where it runs until then, `from` aside: said if it ends before its new session
    /// was told anything, and is back there.
    pub back: Option<Value>,
}

/// An agent waiting for its account's usage limit to be over (`docs/design.md` §5.9).
#[derive(Clone, Debug, PartialEq)]
pub struct QuotaWait {
    pub agent: String,
    /// When the quota resets; `None` when it is not known.
    pub reset_at: Option<u64>,
    /// The user's choice for this session; `None` follows the app's setting.
    pub resume: Option<bool>,
    /// When the provider said it.
    pub limited_at: u64,
    /// A turn of its own was stopped by the limit; else it only holds what would wake it.
    pub stopped: bool,
    /// It was let go: its turn, not ended yet, says whether it waits on.
    pub going: bool,
    /// How many times it was let go and stopped again.
    pub tries: u32,
    /// Refused alone, by no limit of its account's: when it tries again.
    pub again_at: Option<u64>,
    /// The limit is over and it is not resumed: the deliveries that wait for something new.
    pub held: Option<Vec<String>>,
}

impl QuotaWait {
    fn of_row(row: &rusqlite::Row) -> rusqlite::Result<QuotaWait> {
        let held: Option<String> = row.get(8)?;
        Ok(QuotaWait {
            agent: row.get(0)?,
            reset_at: row.get(1)?,
            resume: row.get(2)?,
            limited_at: row.get(3)?,
            stopped: row.get(4)?,
            going: row.get(5)?,
            tries: row.get(6)?,
            again_at: row.get(7)?,
            held: held.map(|held| serde_json::from_str(&held).unwrap_or_default()),
        })
    }

    /// Whether it waits, as it is said: not one let go, nor one whose limit is over.
    pub fn waits(&self) -> bool {
        !self.going && self.held.is_none()
    }

    pub fn to_json(&self) -> Value {
        json!({"agent": self.agent, "limited": true, "reset_at": self.reset_at,
            "resume": self.resume, "limited_at": self.limited_at, "again_at": self.again_at})
    }
}

/// A usage limit reached, of a provider's account (`docs/design.md` §5.9): what every session on it
/// waits for.
#[derive(Clone, Debug, PartialEq)]
pub struct QuotaLimit {
    pub provider: String,
    /// The account's name; empty for a provider that has one.
    pub account: String,
    /// The model the limit is of, a word of its id; empty for the whole account's.
    pub model: String,
    /// When it resets; `None` when it is not known.
    pub reset_at: Option<u64>,
    /// When it was first said.
    pub since: u64,
    /// The event that last said it.
    pub seq: u64,
    /// The windows of the account then.
    pub windows: Value,
    /// With no known reset: how many sessions tried, and when the next does.
    pub tries: u32,
    pub try_at: Option<u64>,
    /// When it was over, kept a while: said again, it is the same one.
    pub over_at: Option<u64>,
    /// The last reset it said that passed without lifting it.
    pub passed_at: Option<u64>,
}

/// How many cut tool results of one agent keep their whole text (`docs/tools.md`, "Long
/// results"): a result is at most 40,000 characters, so an agent holds at most a few MiB.
pub const KEPT_RESULTS_PER_AGENT: usize = 20;

/// What a cut result's id leads to.
#[derive(Debug, PartialEq, Eq)]
pub enum Kept {
    Text(String),
    /// Kept once, dropped since for the latest ones.
    Dropped,
}

pub struct Store {
    connection: Connection,
    /// The prefix of the extension whose space the connection is confined to, if one is.
    confined: Confined,
    /// The events a change wrote beside the one it returns ([`Store::beside`]).
    beside: Vec<Event>,
}

type Confined = Arc<Mutex<Option<String>>>;

impl Store {
    pub fn open(path: &Path) -> Result<Store> {
        Store::open_saying(path, || {})
    }

    /// Opens the store at `path`, calling `updating` first when it is to be migrated: one a
    /// former build wrote, at an older schema, which may take a while when it is large.
    pub fn open_saying(path: &Path, updating: impl FnOnce()) -> Result<Store> {
        Store::prepare(Connection::open(path)?, updating)
    }

    pub fn open_in_memory() -> Result<Store> {
        Store::prepare(Connection::open_in_memory()?, || {})
    }

    /// Opens a store another process keeps, to read it: SQLite refuses every write, and nothing
    /// is migrated or pragma'd, because `open` writes (its migrations' immediate transaction, the
    /// `user_version`) and such a write between the read and the write of the owner's deferred
    /// transaction fails that one with `SQLITE_BUSY_SNAPSHOT`.
    pub fn open_read_only(path: &Path) -> Result<Store> {
        let connection =
            Connection::open_with_flags(path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)?;
        connection.busy_timeout(std::time::Duration::from_secs(10))?;
        Ok(Store {
            connection,
            confined: Confined::default(),
            beside: Vec::new(),
        })
    }

    fn prepare(mut connection: Connection, updating: impl FnOnce()) -> Result<Store> {
        connection.pragma_update(None, "journal_mode", "WAL")?;
        connection.pragma_update(None, "foreign_keys", true)?;
        connection.busy_timeout(std::time::Duration::from_secs(5))?;
        migrate(&mut connection, updating)?;
        // A `Transaction` lends only `&Connection`, and an authorizer is set with `&mut`: it is
        // set once, and lets everything through outside an extension's space.
        let confined = Confined::default();
        let held = Arc::clone(&confined);
        connection.authorizer(Some(move |context: AuthContext<'_>| {
            match held
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .as_deref()
            {
                None => Authorization::Allow,
                Some(prefix) => within(prefix, &context),
            }
        }))?;
        Ok(Store {
            connection,
            confined,
            beside: Vec::new(),
        })
    }

    /// The events written beside those that were returned since the last call, for the subscribers.
    pub fn beside(&mut self) -> Vec<Event> {
        std::mem::take(&mut self.beside)
    }

    pub fn schema_version(&self) -> Result<usize> {
        Ok(self
            .connection
            .pragma_query_value(None, "user_version", |row| row.get(0))?)
    }

    pub fn append_event(&self, name: &str, data: Value) -> Result<Event> {
        append_event(&self.connection, name, data)
    }

    /// Writes a new workspace with its steps, all pending, and its event, in one transaction.
    /// The id is the store's. Refused when the project has a workspace of that name.
    pub fn create_workspace(
        &mut self,
        workspace: &Workspace,
        event: (&str, Value),
    ) -> Result<(i64, Event)> {
        let transaction = self.connection.transaction()?;
        let inserted = transaction.execute(
            "INSERT INTO workspaces (project, name, branch, folder, project_folder, created_at, \
             variables, repositories, ticket, teardown) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
            params![
                workspace.project,
                workspace.name,
                workspace.branch,
                path_text(&workspace.folder)?,
                path_text(&workspace.project_folder)?,
                workspace.created_at,
                serde_json::to_string(&workspace.variables)?,
                serde_json::to_string(&workspace.repositories)?,
                workspace.ticket,
                serde_json::to_string(&workspace.teardown)?,
            ],
        );
        match inserted {
            Err(rusqlite::Error::SqliteFailure(error, _))
                if error.code == rusqlite::ErrorCode::ConstraintViolation =>
            {
                return Err(Error::Refused(format!(
                    "project {} already has a workspace named {}",
                    workspace.project, workspace.name
                )));
            }
            inserted => inserted?,
        };
        let id = transaction.last_insert_rowid();
        for step in &workspace.steps {
            transaction.execute(
                "INSERT INTO workspace_steps (workspace, position, repository, action, state) \
                 VALUES (?1, ?2, ?3, ?4, ?5)",
                params![
                    id,
                    step.position,
                    step.repository,
                    serde_json::to_string(&step.action)?,
                    // Pending, or skipped when the creation left the step out.
                    step.state.as_str(),
                ],
            )?;
        }
        let event = append_event(&transaction, event.0, event.1)?;
        transaction.commit()?;
        Ok((id, event))
    }

    /// The project's workspace of that name.
    pub fn workspace(&self, project: &str, name: &str) -> Result<Option<Workspace>> {
        let id: Option<i64> = self
            .connection
            .query_row(
                "SELECT id FROM workspaces WHERE project = ?1 AND name = ?2",
                params![project, name],
                |row| row.get(0),
            )
            .optional()?;
        id.map(|id| self.workspace_by_id(id)).transpose()
    }

    /// Every workspace, or the project's, by project then name.
    pub fn workspaces(&self, project: Option<&str>) -> Result<Vec<Workspace>> {
        let mut statement = self.connection.prepare_cached(
            "SELECT id FROM workspaces WHERE ?1 IS NULL OR project = ?1 ORDER BY project, name",
        )?;
        let ids = statement
            .query_map(params![project], |row| row.get(0))?
            .collect::<rusqlite::Result<Vec<i64>>>()?;
        ids.into_iter().map(|id| self.workspace_by_id(id)).collect()
    }

    pub fn workspace_by_id(&self, id: i64) -> Result<Workspace> {
        let (
            project,
            name,
            branch,
            folder,
            project_folder,
            created_at,
            variables,
            repositories,
            ticket,
            teardown,
        ) = self.connection.query_row(
            "SELECT project, name, branch, folder, project_folder, created_at, variables, \
             repositories, ticket, teardown FROM workspaces WHERE id = ?1",
            params![id],
            |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, String>(3)?,
                    row.get::<_, String>(4)?,
                    row.get::<_, u64>(5)?,
                    row.get::<_, String>(6)?,
                    row.get::<_, String>(7)?,
                    row.get::<_, Option<String>>(8)?,
                    row.get::<_, String>(9)?,
                ))
            },
        )?;
        let mut statement = self.connection.prepare_cached(
            "SELECT position, repository, action, state, failed_doing, failed_output, \
             started_at, ended_at, duration_ms FROM workspace_steps WHERE workspace = ?1 \
             ORDER BY position",
        )?;
        let rows = statement.query_map(params![id], |row| {
            Ok((
                row.get::<_, u32>(0)?,
                row.get::<_, Option<String>>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, String>(3)?,
                row.get::<_, Option<String>>(4)?,
                row.get::<_, Option<String>>(5)?,
                row.get::<_, Option<u64>>(6)?,
                row.get::<_, Option<u64>>(7)?,
                row.get::<_, Option<u64>>(8)?,
            ))
        })?;
        let mut steps = Vec::new();
        for row in rows {
            let (
                position,
                repository,
                action,
                state,
                doing,
                output,
                started_at,
                ended_at,
                duration_ms,
            ) = row?;
            steps.push(Step {
                position,
                repository,
                action: serde_json::from_str::<Action>(&action)?,
                state: StepState::parse(&state).ok_or_else(|| {
                    Error::Refused(format!(
                        "the store holds a step in an unknown state {state}"
                    ))
                })?,
                failure: doing.map(|doing| Failure {
                    doing,
                    output: output.unwrap_or_default(),
                }),
                started_at,
                ended_at,
                duration_ms,
            });
        }
        Ok(Workspace {
            id,
            project,
            name,
            branch,
            folder: folder.into(),
            project_folder: project_folder.into(),
            created_at,
            variables: serde_json::from_str(&variables)?,
            repositories: serde_json::from_str(&repositories)?,
            steps,
            teardown: serde_json::from_str(&teardown)?,
            ticket,
            waits_for_disk: false,
        })
    }

    /// Sets one step's state, and its failure (forgotten unless given), with its event, in one
    /// transaction.
    pub fn set_step(
        &mut self,
        workspace: i64,
        position: u32,
        state: StepState,
        failure: Option<&Failure>,
        event: (&str, Value),
    ) -> Result<Event> {
        let transaction = self.connection.transaction()?;
        let event = append_event(&transaction, event.0, event.1)?;
        // A step that starts forgets when it last ended; one that ends keeps when it started.
        transaction.execute(
            "UPDATE workspace_steps SET state = ?3, failed_doing = ?4, failed_output = ?5, \
             started_at = CASE WHEN ?3 = 'running' THEN ?6 ELSE started_at END, \
             ended_at = CASE WHEN ?3 = 'running' THEN NULL ELSE ?6 END \
             WHERE workspace = ?1 AND position = ?2",
            params![
                workspace,
                position,
                state.as_str(),
                failure.map(|f| &f.doing),
                failure.map(|f| &f.output),
                event.at
            ],
        )?;
        transaction.commit()?;
        Ok(event)
    }

    /// Keeps how long a step took, once it ended (a monotonic clock's, in milliseconds).
    pub fn set_step_duration(&mut self, workspace: i64, position: u32, took: u64) -> Result<()> {
        self.connection.execute(
            "UPDATE workspace_steps SET duration_ms = ?3 WHERE workspace = ?1 AND position = ?2",
            params![workspace, position, took],
        )?;
        Ok(())
    }

    /// Keeps what a step wrote, masked, once it ended.
    pub fn set_step_output(&mut self, workspace: i64, position: u32, output: &str) -> Result<()> {
        self.connection.execute(
            "UPDATE workspace_steps SET output = ?3 WHERE workspace = ?1 AND position = ?2",
            params![workspace, position, output],
        )?;
        Ok(())
    }

    /// What a step wrote and kept; none for a step that never ran.
    pub fn step_output(&self, workspace: i64, position: u32) -> Result<Option<String>> {
        Ok(self
            .connection
            .query_row(
                "SELECT output FROM workspace_steps WHERE workspace = ?1 AND position = ?2",
                params![workspace, position],
                |row| row.get(0),
            )
            .optional()?
            .flatten())
    }

    /// Replaces the setup steps of the workspace `workspace` that have not started, its worktrees
    /// kept, by `steps` (none of them a worktree), numbered after the steps that stay, in one
    /// transaction: a workspace made of another machine's code takes the setup its launch laid,
    /// once allowed. Nothing is changed when a setup step has started.
    pub fn replace_pending_steps(&mut self, workspace: i64, steps: &[Step]) -> Result<bool> {
        let transaction = self.connection.transaction()?;
        let started: u32 = transaction.query_row(
            "SELECT COUNT(*) FROM workspace_steps WHERE workspace = ?1 \
             AND state NOT IN ('pending', 'skipped') \
             AND json_extract(action, '$.kind') IS NOT 'worktree'",
            params![workspace],
            |row| row.get(0),
        )?;
        if started > 0 {
            return Ok(false);
        }
        transaction.execute(
            "DELETE FROM workspace_steps WHERE workspace = ?1 \
             AND json_extract(action, '$.kind') IS NOT 'worktree'",
            params![workspace],
        )?;
        let next: u32 = transaction.query_row(
            "SELECT COALESCE(MAX(position) + 1, 0) FROM workspace_steps WHERE workspace = ?1",
            params![workspace],
            |row| row.get(0),
        )?;
        for (at, step) in steps.iter().enumerate() {
            transaction.execute(
                "INSERT INTO workspace_steps (workspace, position, repository, action, state) \
                 VALUES (?1, ?2, ?3, ?4, ?5)",
                params![
                    workspace,
                    next + at as u32,
                    step.repository,
                    serde_json::to_string(&step.action)?,
                    // Pending, or skipped when the creation left the step out.
                    step.state.as_str(),
                ],
            )?;
        }
        transaction.commit()?;
        Ok(true)
    }

    /// Puts these steps back to pending, forgetting their failure, with one event, in one
    /// transaction.
    pub fn reset_steps(
        &mut self,
        workspace: i64,
        positions: &[u32],
        event: (&str, Value),
    ) -> Result<Event> {
        let transaction = self.connection.transaction()?;
        for position in positions {
            transaction.execute(
                "UPDATE workspace_steps SET state = 'pending', failed_doing = NULL, \
                 failed_output = NULL, output = NULL, started_at = NULL, ended_at = NULL, \
                 duration_ms = NULL \
                 WHERE workspace = ?1 AND position = ?2",
                params![workspace, position],
            )?;
        }
        let event = append_event(&transaction, event.0, event.1)?;
        transaction.commit()?;
        Ok(event)
    }

    /// Writes again what these steps do, by their positions, in one transaction.
    pub fn set_step_actions(&mut self, workspace: i64, actions: &[(u32, Action)]) -> Result<()> {
        let transaction = self.connection.transaction()?;
        for (position, action) in actions {
            transaction.execute(
                "UPDATE workspace_steps SET action = ?3 WHERE workspace = ?1 AND position = ?2",
                params![workspace, position, serde_json::to_string(action)?],
            )?;
        }
        transaction.commit()?;
        Ok(())
    }

    /// The workspace's preparation ended: when, kept with it, and its `workspace.ready` event, in
    /// one transaction.
    pub fn workspace_ready(&mut self, workspace: i64, data: Value) -> Result<Event> {
        let transaction = self.connection.transaction()?;
        let event = append_event(&transaction, "workspace.ready", data)?;
        transaction.execute(
            "UPDATE workspaces SET ready_at = ?2 WHERE id = ?1",
            params![workspace, event.at],
        )?;
        transaction.commit()?;
        Ok(event)
    }

    /// When the workspace's last preparation ended, if one did.
    pub fn workspace_ready_at(&self, workspace: i64) -> Result<Option<u64>> {
        Ok(self.connection.query_row(
            "SELECT ready_at FROM workspaces WHERE id = ?1",
            params![workspace],
            |row| row.get(0),
        )?)
    }

    /// Links the workspace to a ticket, or to none, with its event, in one transaction.
    pub fn set_ticket(
        &mut self,
        workspace: i64,
        ticket: Option<&str>,
        event: (&str, Value),
    ) -> Result<Event> {
        let transaction = self.connection.transaction()?;
        transaction.execute(
            "UPDATE workspaces SET ticket = ?2 WHERE id = ?1",
            params![workspace, ticket],
        )?;
        let event = append_event(&transaction, event.0, event.1)?;
        transaction.commit()?;
        Ok(event)
    }

    /// Records the branch the workspace's worktrees are on now, with its event, in one
    /// transaction.
    pub fn set_workspace_branch(
        &mut self,
        workspace: i64,
        branch: &str,
        event: (&str, Value),
    ) -> Result<Event> {
        let transaction = self.connection.transaction()?;
        transaction.execute(
            "UPDATE workspaces SET branch = ?2 WHERE id = ?1",
            params![workspace, branch],
        )?;
        let event = append_event(&transaction, event.0, event.1)?;
        transaction.commit()?;
        Ok(event)
    }

    /// Records the repositories of the workspace as they are now (a base that moved), with its
    /// event, in one transaction.
    pub fn set_workspace_repositories(
        &mut self,
        workspace: i64,
        repositories: &[crate::workspace::Worktree],
        event: (&str, Value),
    ) -> Result<Event> {
        let transaction = self.connection.transaction()?;
        transaction.execute(
            "UPDATE workspaces SET repositories = ?2 WHERE id = ?1",
            params![workspace, serde_json::to_string(repositories)?],
        )?;
        let event = append_event(&transaction, event.0, event.1)?;
        transaction.commit()?;
        Ok(event)
    }

    /// Forgets a workspace and its steps, with its event, in one transaction.
    pub fn remove_workspace(&mut self, workspace: i64, event: (&str, Value)) -> Result<Event> {
        let transaction = self.connection.transaction()?;
        transaction.execute("DELETE FROM workspaces WHERE id = ?1", params![workspace])?;
        forget_launches_workspace(&transaction, workspace)?;
        let event = append_event(&transaction, event.0, event.1)?;
        transaction.commit()?;
        Ok(event)
    }

    /// Keeps that the removal of the workspace has begun to delete its files, with what finishes
    /// it after a restart, or that it no longer goes on (`None`).
    pub fn set_removal(&mut self, workspace: i64, removal: Option<&Value>) -> Result<()> {
        self.connection.execute(
            "UPDATE workspaces SET removal = ?2 WHERE id = ?1",
            params![workspace, removal.map(Value::to_string)],
        )?;
        Ok(())
    }

    /// The removals that have begun to delete files ([`Store::set_removal`]), by workspace.
    pub fn removals(&self) -> Result<HashMap<i64, Value>> {
        let mut statement = self
            .connection
            .prepare_cached("SELECT id, removal FROM workspaces WHERE removal IS NOT NULL")?;
        let rows = statement.query_map([], |row| {
            Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?))
        })?;
        rows.map(|row| {
            let (id, removal) = row?;
            Ok((id, serde_json::from_str(&removal)?))
        })
        .collect()
    }

    /// Keeps `folder`, what is left of a removed project, until it is deleted, with what finishes
    /// that removal (`made`), which takes the place of what was kept of it.
    pub fn keep_left_folder(&mut self, folder: &Path, made: &Value) -> Result<()> {
        self.connection.execute(
            "INSERT OR REPLACE INTO left_folders (path, made) VALUES (?1, ?2)",
            params![path_text(folder)?, made.to_string()],
        )?;
        Ok(())
    }

    /// The folders left ([`Store::keep_left_folder`]), each with what finishes its removal; none
    /// for one an older version left.
    pub fn left_folders(&self) -> Result<Vec<(PathBuf, Option<Value>)>> {
        let mut statement = self
            .connection
            .prepare_cached("SELECT path, made FROM left_folders ORDER BY path")?;
        let rows = statement.query_map([], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, Option<String>>(1)?))
        })?;
        rows.map(|row| {
            let (path, made) = row?;
            let made = made.map(|made| serde_json::from_str(&made)).transpose()?;
            Ok((PathBuf::from(path), made))
        })
        .collect()
    }

    pub fn forget_left_folder(&mut self, folder: &Path) -> Result<()> {
        self.connection.execute(
            "DELETE FROM left_folders WHERE path = ?1",
            params![path_text(folder)?],
        )?;
        Ok(())
    }

    /// Forgets the workspace, when one is given, and moves the agent that worked in it to the project's `folder`
    /// (`main`), its instructions now saying so, with their events, in one transaction: the agent
    /// is never left in a workspace that is gone. The pending requests the agent made are
    /// cancelled in it (`why`): they were asked in the workspace, and would otherwise be performed
    /// in `main`. The events, then the requests cancelled.
    pub fn move_to_main(
        &mut self,
        workspace: Option<i64>,
        agent: &str,
        folder: &Path,
        instructions: &str,
        events: Vec<(&str, Value)>,
        why: &str,
    ) -> Result<(Vec<Event>, Vec<Request>)> {
        let transaction = self.connection.transaction()?;
        if let Some(workspace) = workspace {
            transaction.execute("DELETE FROM workspaces WHERE id = ?1", params![workspace])?;
            forget_launches_workspace(&transaction, workspace)?;
        }
        transaction.execute(
            "UPDATE agents SET workspace = NULL, folder = ?2, instructions = ?3, updated_at = ?4 \
             WHERE id = ?1",
            params![agent, path_text(folder)?, instructions, now_ms()],
        )?;
        let mut written = Vec::new();
        for (name, data) in events {
            written.push(append_event(&transaction, name, data)?);
        }
        let pending: Vec<Request> = {
            let mut statement = transaction.prepare_cached(&format!(
                "SELECT {REQUEST_COLUMNS} FROM approval_requests \
                 WHERE agent = ?1 AND state = 'pending' ORDER BY number"
            ))?;
            let rows = statement.query_map(params![agent], request_row)?;
            rows.map(|row| row?).collect::<Result<_>>()?
        };
        for request in &pending {
            transaction.execute(
                "UPDATE approval_requests SET state = 'cancelled', decided_at = ?2 \
                 WHERE number = ?1",
                params![request.number, now_ms()],
            )?;
            written.push(append_agent_event(
                &transaction,
                agent,
                "approval.cancelled",
                json!({"number": request.number, "agent": agent, "held_by": request.held_by,
                    "why": why}),
            )?);
        }
        transaction.commit()?;
        Ok((written, pending))
    }

    /// Writes a new agent with its event, in one transaction.
    pub fn create_agent(&mut self, agent: &Agent, event: (&str, Value)) -> Result<Event> {
        let transaction = self.connection.transaction()?;
        transaction.execute(
            &format!(
                "INSERT INTO agents ({AGENT_COLUMNS}) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, \
                 ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18, ?19, ?20, ?21, ?22, ?23, ?24, \
                 ?25, ?26, ?27, ?28, ?29, ?30, ?31, ?32, ?33, ?34, ?35, ?36, ?37, ?38, ?39, ?40, \
                 ?41, ?42, ?43)"
            ),
            params![
                agent.id,
                agent.provider,
                agent.role,
                agent.project,
                agent.workspace,
                path_text(&agent.folder)?,
                agent.state.as_str(),
                agent.state_reason,
                agent.created_at,
                agent.updated_at,
                agent.active_at,
                agent.ended_at,
                agent.chosen.model,
                agent.chosen.effort,
                agent.chosen.mode,
                agent.taken.model,
                agent.taken.effort,
                agent.taken.mode,
                agent.native_id,
                agent.agent_version,
                agent.instructions,
                serde_json::to_string(&agent.tools)?,
                agent.parent,
                agent.depth,
                agent.epoch,
                agent.title,
                agent.brief,
                agent.reported_at,
                agent.quiet_turns,
                agent.waiting_on_answer,
                agent.reopens,
                agent.images,
                agent.gate_mode.as_str(),
                agent.launched_by,
                agent.pending.model,
                agent.pending.effort,
                agent.exchanged_at,
                agent.led,
                agent.detached_from,
                agent.titled_by,
                agent.account,
                agent.routine,
                agent.pinned,
            ],
        )?;
        set_other_accounts_in(&transaction, &agent.id, &agent.other_accounts)?;
        // A child of a session that may write nothing may write nothing either, whatever becomes
        // of its parent (a detach): the flag is its own.
        transaction.execute(
            "UPDATE agents SET read_only = 1 WHERE id = ?1 \
             AND (SELECT read_only FROM agents WHERE id = ?2) = 1",
            params![agent.id, agent.parent],
        )?;
        transaction.execute(
            "UPDATE agents SET routine_run = 1 WHERE id = ?1 \
             AND (SELECT routine_run FROM agents WHERE id = ?2) = 1",
            params![agent.id, agent.parent],
        )?;
        let event = append_agent_event(&transaction, &agent.id, event.0, event.1)?;
        commands::done(&transaction)?;
        transaction.commit()?;
        Ok(event)
    }

    pub fn agent(&self, id: &str) -> Result<Option<Agent>> {
        let mut statement = self.connection.prepare_cached(&format!(
            "SELECT {AGENT_COLUMNS}, {OTHER_ACCOUNTS} FROM agents WHERE id = ?1"
        ))?;
        let agent = statement
            .query_row(params![id], agent_row)
            .optional()?
            .transpose()?;
        Ok(agent)
    }

    /// Every agent, the oldest first. A caller of another machine stood in for here
    /// ([`Store::keep_stand_in`]) is none of this machine's: only its id finds it.
    pub fn agents(&self) -> Result<Vec<Agent>> {
        let mut statement = self.connection.prepare_cached(&format!(
            "SELECT {AGENT_COLUMNS}, {OTHER_ACCOUNTS} FROM agents WHERE id NOT LIKE '%@%' AND {NOT_A_BOT} \
             ORDER BY created_at, id"
        ))?;
        let rows = statement.query_map([], agent_row)?;
        rows.map(|row| row?).collect()
    }

    /// The `limit` agents of [`Store::agents`] (of `project`) that follow the one made at `after`
    /// (`(created_at, id)`, from the first when `None`): a page of a long history reads its own rows.
    pub fn agents_after(
        &self,
        project: Option<&str>,
        after: Option<(u64, &str)>,
        limit: usize,
    ) -> Result<Vec<Agent>> {
        let (at, id) = after.unwrap_or((0, ""));
        let mut statement = self.connection.prepare_cached(&format!(
            "SELECT {AGENT_COLUMNS}, {OTHER_ACCOUNTS} FROM agents WHERE id NOT LIKE '%@%' AND {NOT_A_BOT} \
             AND (?1 IS NULL OR project = ?1) AND (created_at, id) > (?2, ?3) \
             ORDER BY created_at, id LIMIT ?4"
        ))?;
        let rows = statement.query_map(params![project, at, id, limit as u64], agent_row)?;
        rows.map(|row| row?).collect()
    }

    /// The agents not in a final state: what the daemon's sweep looks after, every few seconds,
    /// without reading the whole history (each agent holds its instructions).
    /// The agents that have not ended, the stand-ins of other machines' agents among them.
    pub fn live_agents_and_stand_ins(&self) -> Result<Vec<Agent>> {
        let mut statement = self.connection.prepare_cached(&format!(
            "SELECT {AGENT_COLUMNS}, {OTHER_ACCOUNTS} FROM agents WHERE state NOT IN ('ended', 'failed') \
             AND {NOT_A_BOT} ORDER BY created_at, id"
        ))?;
        let rows = statement.query_map([], agent_row)?;
        rows.map(|row| row?).collect()
    }

    /// How many agents of this machine are starting or working, and how many failed: counted,
    /// no agent read (`daemon.status`).
    pub fn running_and_failed(&self) -> Result<(u64, u64)> {
        Ok(self.connection.query_row(
            "SELECT count(*) FILTER (WHERE state IN ('starting', 'working')), \
             count(*) FILTER (WHERE state = 'failed') FROM agents WHERE id NOT LIKE '%@%' \
             AND id NOT IN (SELECT id FROM bots)",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )?)
    }

    pub fn live_agents(&self) -> Result<Vec<Agent>> {
        let mut statement = self.connection.prepare_cached(&format!(
            "SELECT {AGENT_COLUMNS}, {OTHER_ACCOUNTS} FROM agents WHERE state NOT IN ('ended', 'failed') \
             AND id NOT LIKE '%@%' AND {NOT_A_BOT} ORDER BY created_at, id"
        ))?;
        let rows = statement.query_map([], agent_row)?;
        rows.map(|row| row?).collect()
    }

    /// The agents of `ids` that are this machine's, the oldest first, in one query.
    pub fn agents_of(&self, ids: &[String]) -> Result<Vec<Agent>> {
        let mut statement = self.connection.prepare_cached(&format!(
            "SELECT {AGENT_COLUMNS}, {OTHER_ACCOUNTS} FROM agents WHERE id IN (SELECT value FROM json_each(?1)) \
             AND id NOT LIKE '%@%' AND {NOT_A_BOT} ORDER BY created_at, id"
        ))?;
        let rows = statement.query_map(params![serde_json::to_string(ids)?], agent_row)?;
        rows.map(|row| row?).collect()
    }

    /// The sessions of this machine the agent `pilot` leads, ended ones included, the oldest first,
    /// in one query.
    pub fn sessions_led_by(&self, pilot: &str) -> Result<Vec<Agent>> {
        let mut statement = self.connection.prepare_cached(&format!(
            "SELECT {AGENT_COLUMNS}, {OTHER_ACCOUNTS} FROM agents WHERE launched_by = ?1 \
             AND led = 1 AND parent IS NULL AND id NOT LIKE '%@%' ORDER BY created_at, id"
        ))?;
        let rows = statement.query_map(params![pilot], agent_row)?;
        rows.map(|row| row?).collect()
    }

    /// When each delivery stored under a name came to `agent`, the oldest first: a launch on another
    /// machine names those it sends (`<launch>-…`).
    pub fn deliveries_at(&self, agent: &str) -> Result<Vec<(String, u64)>> {
        let mut statement = self.connection.prepare_cached(
            "SELECT id, created_at FROM deliveries WHERE agent = ?1 ORDER BY created_at, rowid",
        )?;
        let rows = statement.query_map(params![agent], |row| Ok((row.get(0)?, row.get(1)?)))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// The agents of the tree of `root` (`root` included), the oldest first, in one query: its
    /// descendants, and the sessions an agent of it launched and leads (no parent here), theirs
    /// with them.
    pub fn tree_agents(&self, root: &str) -> Result<Vec<Agent>> {
        self.agents_below("SELECT ?1", Some(root))
    }

    /// Every agent of a tree that holds an agent not in a final state, as [`Store::tree_agents`]
    /// reads a tree: the live agents, and what is below them, ended or not, the stand-ins of
    /// other machines' agents among them. One query, however many agents ended in trees that are
    /// over.
    pub fn live_tree_agents(&self) -> Result<Vec<Agent>> {
        self.agents_below(LIVE_SEEDS, None)
    }

    /// The agents `seeds` (a query of ids, of `?1` when `seed` is given) name and those below
    /// them, as a tree holds them.
    fn agents_below(&self, seeds: &str, seed: Option<&str>) -> Result<Vec<Agent>> {
        let mut statement = self.connection.prepare_cached(&agents_below_sql(seeds))?;
        let rows = statement.query_map(rusqlite::params_from_iter(seed), agent_row)?;
        rows.map(|row| row?).collect()
    }

    /// The roots of this machine (or of `project`) that ended or failed, the latest end first:
    /// every one still kept to be resumed (`tree::keeps_session`, a few days' worth), and the
    /// `limit` that ended most recently among the others, the sessions an agent leads counted
    /// out. One query, however many ended.
    pub fn ended_roots(&self, project: Option<&str>, limit: usize) -> Result<Vec<Agent>> {
        let mut statement = self.connection.prepare_cached(&format!(
            "SELECT {AGENT_COLUMNS}, {OTHER_ACCOUNTS} FROM agents WHERE state IN ('ended', 'failed') \
             AND (parent IS NULL OR parent LIKE '%@%') AND id NOT LIKE '%@%' \
             AND (?1 IS NULL OR project = ?1) AND {NOT_A_BOT} \
             AND ((reopens = 1 AND native_id IS NOT NULL) OR id IN ( \
             SELECT id FROM agents WHERE state IN ('ended', 'failed') \
             AND (parent IS NULL OR parent LIKE '%@%') AND id NOT LIKE '%@%' \
             AND (?1 IS NULL OR project = ?1) AND led = 0 \
             AND NOT (reopens = 1 AND native_id IS NOT NULL) \
             ORDER BY ended_at DESC, created_at DESC, id DESC LIMIT ?2)) \
             ORDER BY ended_at DESC, created_at DESC, id DESC"
        ))?;
        let rows = statement.query_map(params![project, limit as u64], agent_row)?;
        rows.map(|row| row?).collect()
    }

    /// The roots of this machine (or of `project`) that ended or failed and were created before
    /// `before` (`(created_at, id)`, all of them when `None`).
    pub fn count_ended_roots(
        &self,
        project: Option<&str>,
        before: Option<(u64, &str)>,
    ) -> Result<usize> {
        let (at, id) = before.map_or((None, None), |(at, id)| (Some(at), Some(id)));
        let count: u64 = self.connection.query_row(
            "SELECT count(*) FROM agents WHERE state IN ('ended', 'failed') \
             AND (parent IS NULL OR parent LIKE '%@%') AND id NOT LIKE '%@%' \
             AND (?1 IS NULL OR project = ?1) AND id NOT IN (SELECT id FROM bots) \
             AND (?2 IS NULL OR created_at < ?2 OR (created_at = ?2 AND id < ?3))",
            params![project, at, id],
            |row| row.get(0),
        )?;
        Ok(count as usize)
    }

    /// The roots of this machine (or of `project`) not in a final state, the oldest first.
    pub fn live_roots(&self, project: Option<&str>) -> Result<Vec<Agent>> {
        let mut statement = self.connection.prepare_cached(&format!(
            "SELECT {AGENT_COLUMNS}, {OTHER_ACCOUNTS} FROM agents WHERE state NOT IN ('ended', 'failed') \
             AND (parent IS NULL OR parent LIKE '%@%') AND id NOT LIKE '%@%' \
             AND (?1 IS NULL OR project = ?1) AND {NOT_A_BOT} ORDER BY created_at, id"
        ))?;
        let rows = statement.query_map(params![project], agent_row)?;
        rows.map(|row| row?).collect()
    }

    /// The ended or failed sessions marked as kept to be resumed: those the sweep looks at. A root
    /// is kept for `tree::KEPT_MS`. A child of another machine's agent that a release of before
    /// kept as a root is among them too, to be forgotten at once: since a child's end clears
    /// `reopens`, no other child is.
    pub fn kept_sessions(&self) -> Result<Vec<Agent>> {
        let mut statement = self.connection.prepare_cached(&format!(
            "SELECT {AGENT_COLUMNS}, {OTHER_ACCOUNTS} FROM agents WHERE state IN ('ended', 'failed') \
             AND parent IS NULL AND reopens = 1 AND native_id IS NOT NULL AND {NOT_A_BOT} \
             ORDER BY created_at, id"
        ))?;
        let rows = statement.query_map([], agent_row)?;
        rows.map(|row| row?).collect()
    }

    /// Changes an agent, with its event when one is given, in one transaction; the agent as it
    /// is now. An agent in a final state keeps it.
    pub fn change_agent(
        &mut self,
        id: &str,
        change: AgentChange,
        event: Option<(&str, Value)>,
    ) -> Result<(Agent, Option<Event>)> {
        let transaction = self.connection.transaction()?;
        let now = now_ms();
        let mut returned = None;
        if let Some(state) = change.state {
            let changed = transaction.execute(
                "UPDATE agents SET state = ?2, state_reason = ?3, \
                 ended_at = CASE WHEN ?4 THEN ?5 ELSE ended_at END \
                 WHERE id = ?1 AND state NOT IN ('ended', 'failed')",
                params![
                    id,
                    state.as_str(),
                    change.state_reason,
                    state.is_final(),
                    now
                ],
            )?;
            // Ended before its new session was told anything, a root has the one it had again, to be
            // resumed on. A bot comes back by itself where it was.
            if changed > 0 && state.is_final() {
                let session: Option<Option<String>> = transaction
                    .prepare_cached(&format!(
                        "SELECT native_id FROM agents WHERE id = ?1 AND parent IS NULL \
                         AND former IS NOT NULL AND {NOT_A_BOT}"
                    ))?
                    .query_row(params![id], |row| row.get(0))
                    .optional()?;
                let told = match &session {
                    Some(Some(native)) => told_in(&transaction, id, native)?,
                    _ => false,
                };
                if session.is_some()
                    && !told
                    && let Some(former) = former_in(&transaction, id)?
                    && former.native_id.is_some()
                {
                    return_to_in(&transaction, id, &former)?;
                    returned = said_back_in(&transaction, id, former)?;
                }
            }
            // A child's session is never kept to be resumed (`tree::keeps_session`): its end
            // says so, so that the sweep never finds it among the kept sessions and forgets
            // what its own task forgets.
            if changed > 0 && state.is_final() {
                transaction.execute(
                    "UPDATE agents SET reopens = 0 \
                     WHERE id = ?1 AND (parent IS NOT NULL OR depth > 0)",
                    params![id],
                )?;
            }
        }
        // A leave lasts while both sessions do: one that ends, even to be resumed, takes it.
        // So does a wait for the quota's reset: an ended session is never resumed by it.
        if change.state.is_some_and(AgentState::is_final) {
            transaction.execute(
                "DELETE FROM session_leaves WHERE writer = ?1 OR session = ?1",
                params![id],
            )?;
            transaction.execute(
                "DELETE FROM session_exceptions WHERE agent = ?1",
                params![id],
            )?;
            transaction.execute("DELETE FROM quota_waits WHERE agent = ?1", params![id])?;
        }
        if let Some(native_id) = change.native_id {
            transaction.execute(
                "UPDATE agents SET native_id = ?2 WHERE id = ?1",
                params![id, native_id],
            )?;
        }
        if let Some(version) = change.agent_version {
            transaction.execute(
                "UPDATE agents SET agent_version = ?2 WHERE id = ?1",
                params![id, version],
            )?;
        }
        if let Some(reopens) = change.reopens {
            transaction.execute(
                "UPDATE agents SET reopens = ?2 WHERE id = ?1",
                params![id, reopens],
            )?;
        }
        if let Some(images) = change.images {
            transaction.execute(
                "UPDATE agents SET images = ?2 WHERE id = ?1",
                params![id, images],
            )?;
        }
        if let Some(mode) = change.gate_mode {
            transaction.execute(
                "UPDATE agents SET gate_mode = ?2 WHERE id = ?1",
                params![id, mode.as_str()],
            )?;
        }
        if let Some(pinned) = change.pinned {
            transaction.execute(
                "UPDATE agents SET pinned = ?2 WHERE id = ?1",
                params![id, pinned],
            )?;
        }
        if let Some(reported_at) = change.reported_at {
            transaction.execute(
                "UPDATE agents SET reported_at = ?2 WHERE id = ?1",
                params![id, reported_at],
            )?;
        }
        if let Some(quiet_turns) = change.quiet_turns {
            transaction.execute(
                "UPDATE agents SET quiet_turns = ?2 WHERE id = ?1",
                params![id, quiet_turns],
            )?;
        }
        if let Some(from) = change.detached_from {
            transaction.execute(
                "UPDATE agents SET detached_from = ?2, launched_by = NULL, led = 0 WHERE id = ?1",
                params![id, from],
            )?;
        }
        if let Some(led) = change.led {
            transaction.execute("UPDATE agents SET led = ?2 WHERE id = ?1", params![id, led])?;
        }
        if let Some(waiting) = change.waiting_on_answer {
            transaction.execute(
                "UPDATE agents SET waiting_on_answer = ?2 WHERE id = ?1",
                params![id, waiting],
            )?;
        }
        if let Some(taken) = change.taken {
            transaction.execute(
                "UPDATE agents SET taken_model = ?2, taken_effort = ?3, taken_mode = ?4 \
                 WHERE id = ?1",
                params![id, taken.model, taken.effort, taken.mode],
            )?;
        }
        if let Some(chosen) = change.chosen {
            transaction.execute(
                "UPDATE agents SET chosen_model = ?2, chosen_effort = ?3 WHERE id = ?1",
                params![id, chosen.model, chosen.effort],
            )?;
        }
        if let Some(pending) = change.pending {
            transaction.execute(
                "UPDATE agents SET pending_model = ?2, pending_effort = ?3 WHERE id = ?1",
                params![id, pending.model, pending.effort],
            )?;
        }
        transaction.execute(
            "UPDATE agents SET updated_at = ?2 WHERE id = ?1",
            params![id, now],
        )?;
        let event = event
            .map(|(name, data)| append_agent_event(&transaction, id, name, data))
            .transpose()?;
        transaction.commit()?;
        self.beside.extend(returned);
        let agent = self
            .agent(id)?
            .ok_or_else(|| Error::Refused(format!("there is no agent {id}")))?;
        Ok((agent, event))
    }

    /// Names a session, with its `agent.titled` event, in one transaction: by `"user"` always, by
    /// `"agent"` only while the user has not named it. `None` when the user's title held.
    pub fn retitle_agent(&mut self, id: &str, title: &str, by: &str) -> Result<Option<Event>> {
        let transaction = self.connection.transaction()?;
        let changed = transaction.execute(
            "UPDATE agents SET title = ?2, titled_by = ?3, updated_at = ?4 \
             WHERE id = ?1 AND (?3 = 'user' OR titled_by IS NOT 'user')",
            params![id, title, by, now_ms()],
        )?;
        if changed == 0 {
            return Ok(None);
        }
        let event = append_agent_event(
            &transaction,
            id,
            "agent.titled",
            json!({"agent": id, "title": title, "by": by}),
        )?;
        transaction.commit()?;
        Ok(Some(event))
    }

    /// Gives the agent the tools its role has now, with the agent's event, in one transaction.
    pub fn set_agent_tools(&mut self, agent: &str, tools: &[String], data: Value) -> Result<Event> {
        let transaction = self.connection.transaction()?;
        transaction.execute(
            "UPDATE agents SET tools = ?2 WHERE id = ?1",
            params![agent, serde_json::to_string(tools)?],
        )?;
        let event = append_agent_event(&transaction, agent, "agent.tools_changed", data)?;
        transaction.commit()?;
        Ok(event)
    }

    /// The tool list the agent's last process was given, as `set_agent_tools_given` kept it.
    pub fn agent_tools_given(&self, agent: &str) -> Result<Option<String>> {
        Ok(self
            .connection
            .query_row(
                "SELECT tools_given FROM agents WHERE id = ?1",
                params![agent],
                |row| row.get(0),
            )
            .optional()?
            .flatten())
    }

    /// Keeps the tool list the agent's process is given.
    pub fn set_agent_tools_given(&mut self, agent: &str, given: &str) -> Result<()> {
        self.connection.execute(
            "UPDATE agents SET tools_given = ?2 WHERE id = ?1",
            params![agent, given],
        )?;
        Ok(())
    }

    /// An event of the agent's conversation; `activity` says it is a sign of activity, which
    /// moves the agent's `active_at`.
    pub fn append_agent_event(
        &mut self,
        agent: &str,
        name: &str,
        data: Value,
        activity: bool,
    ) -> Result<Event> {
        let transaction = self.connection.transaction()?;
        let event = append_agent_event(&transaction, agent, name, data)?;
        if activity {
            transaction.execute(
                "UPDATE agents SET active_at = ?2 WHERE id = ?1",
                params![agent, event.at],
            )?;
        }
        transaction.commit()?;
        Ok(event)
    }

    /// `append_agent_event` for each of `events` (agent, name, data, activity), in order and in
    /// one transaction: what a stream said meanwhile costs one commit, so one `fsync`, not one a
    /// piece (#903).
    pub fn append_agent_events(
        &mut self,
        events: &[(String, String, Value, bool)],
    ) -> Result<Vec<Event>> {
        let transaction = self.connection.transaction()?;
        let mut appended = Vec::with_capacity(events.len());
        for (agent, name, data, activity) in events {
            let event = append_agent_event(&transaction, agent, name, data.clone())?;
            if *activity {
                transaction.execute(
                    "UPDATE agents SET active_at = ?2 WHERE id = ?1",
                    params![agent, event.at],
                )?;
            }
            appended.push(event);
        }
        transaction.commit()?;
        Ok(appended)
    }

    /// At most `limit` events of the agent numbered after `after`, oldest first.
    pub fn agent_events(&self, agent: &str, after: u64, limit: usize) -> Result<Vec<Event>> {
        Ok(self.agent_page_after(agent, after, limit)?.events)
    }

    /// The page of at most `limit` events of the agent numbered after `after`, oldest first.
    pub fn agent_page_after(&self, agent: &str, after: u64, limit: usize) -> Result<EventPage> {
        let mut statement = self.connection.prepare_cached(
            "SELECT e.seq, e.at, e.name, e.data FROM agent_events a JOIN events e ON e.seq = a.seq \
             WHERE a.agent = ?1 AND a.seq > ?2 ORDER BY a.seq LIMIT ?3",
        )?;
        let rows =
            statement.query_map(params![agent, after, limit as u64 + 1], numbered_event_row)?;
        event_page(rows, limit)
    }

    /// At most `limit` events of the agent numbered before `before`, the last ones, oldest first.
    pub fn agent_events_before(
        &self,
        agent: &str,
        before: u64,
        limit: usize,
    ) -> Result<Vec<Event>> {
        Ok(self.agent_page_before(agent, before, limit)?.events)
    }

    /// The page of at most `limit` events of the agent numbered before `before`, the last ones,
    /// oldest first.
    pub fn agent_page_before(&self, agent: &str, before: u64, limit: usize) -> Result<EventPage> {
        let mut statement = self.connection.prepare_cached(
            "SELECT e.seq, e.at, e.name, e.data FROM agent_events a JOIN events e ON e.seq = a.seq \
             WHERE a.agent = ?1 AND a.seq < ?2 ORDER BY a.seq DESC LIMIT ?3",
        )?;
        // SQLite's integers are signed: a bound past them is every event.
        let before = i64::try_from(before).unwrap_or(i64::MAX);
        let rows =
            statement.query_map(params![agent, before, limit as u64 + 1], numbered_event_row)?;
        let mut page = event_page(rows, limit)?;
        page.events.reverse();
        Ok(page)
    }

    /// [`Store::agent_events_before`], for the messages of the conversation alone: every event is
    /// there, in its place, but only those that hold words or say what became of them have their
    /// data, a tool call its id and whether it is an update, and the others none (the outputs of
    /// the tools are megabytes).
    pub fn conversation_events_before(
        &self,
        agent: &str,
        before: u64,
        limit: usize,
    ) -> Result<Vec<Event>> {
        let mut statement = self.connection.prepare_cached(
            "SELECT e.seq, e.at, e.name, CASE \
             WHEN e.name IN ('agent.prompted', 'agent.message', 'agent.told', 'agent.asked', \
             'agent.answered', 'delivery.withdrawn', 'delivery.given_back', \
             'delivery.superseded') THEN e.data \
             WHEN e.name = 'agent.tool_call' AND json_valid(e.data) THEN json_object(\
             'id', json_extract(e.data, '$.id'), 'update', json(e.data -> '$.update')) \
             ELSE '{}' END \
             FROM agent_events a JOIN events e ON e.seq = a.seq \
             WHERE a.agent = ?1 AND a.seq < ?2 ORDER BY a.seq DESC LIMIT ?3",
        )?;
        // SQLite's integers are signed: a bound past them is every event.
        let before = i64::try_from(before).unwrap_or(i64::MAX);
        let rows = statement.query_map(params![agent, before, limit as u64], numbered_event_row)?;
        let mut events = readable_events(rows)?;
        events.reverse();
        Ok(events)
    }

    /// The agent's last events of that name numbered before `before`, the newest first.
    pub fn agent_events_named_before(
        &self,
        agent: &str,
        name: &str,
        before: u64,
        limit: usize,
    ) -> Result<Vec<Event>> {
        let mut statement = self.connection.prepare_cached(
            "SELECT e.seq, e.at, e.name, e.data FROM agent_events a JOIN events e ON e.seq = a.seq \
             WHERE a.agent = ?1 AND a.name = ?2 AND a.seq < ?3 ORDER BY a.seq DESC LIMIT ?4",
        )?;
        let rows = statement.query_map(
            params![agent, name, before, limit as u64],
            numbered_event_row,
        )?;
        readable_events(rows)
    }

    /// The agent's last events of that name, the newest first.
    pub fn last_agent_events(&self, agent: &str, name: &str, limit: usize) -> Result<Vec<Event>> {
        let mut statement = self.connection.prepare_cached(
            "SELECT e.seq, e.at, e.name, e.data FROM agent_events a JOIN events e ON e.seq = a.seq \
             WHERE a.agent = ?1 AND a.name = ?2 ORDER BY a.seq DESC LIMIT ?3",
        )?;
        let rows = statement.query_map(params![agent, name, limit as u64], event_row)?;
        rows.map(|row| row?).collect()
    }

    /// What `pick` finds in the first of the agent's events of that name numbered after `after` it
    /// finds something in, read one by one, oldest first; and the number of the last one read.
    pub fn first_in_agent_events<T>(
        &self,
        agent: &str,
        name: &str,
        after: u64,
        pick: impl Fn(&Value) -> Option<T>,
    ) -> Result<(Option<T>, u64)> {
        let mut statement = self.connection.prepare_cached(
            "SELECT e.seq, e.at, e.name, e.data FROM agent_events a JOIN events e ON e.seq = a.seq \
             WHERE a.agent = ?1 AND a.name = ?2 AND a.seq > ?3 ORDER BY a.seq",
        )?;
        let mut last = after;
        for row in statement.query_map(params![agent, name, after], numbered_event_row)? {
            let (seq, event) = row?;
            last = seq;
            // One that cannot be read is passed, as a page passes it.
            if let Some(found) = event.ok().and_then(|event| pick(&event.data)) {
                return Ok((Some(found), last));
            }
        }
        Ok((None, last))
    }

    /// The agent's last events of that name whose `with` is `with`, the newest first: a bot's
    /// messages with another.
    pub fn last_agent_events_with(
        &self,
        agent: &str,
        name: &str,
        with: &str,
        limit: usize,
    ) -> Result<Vec<Event>> {
        let mut statement = self.connection.prepare_cached(
            "SELECT e.seq, e.at, e.name, e.data FROM agent_events a JOIN events e ON e.seq = a.seq \
             WHERE a.agent = ?1 AND a.name = ?2 AND CASE WHEN json_valid(e.data) THEN json_extract(e.data, '$.with') END = ?3 \
             ORDER BY a.seq DESC LIMIT ?4",
        )?;
        let rows = statement.query_map(params![agent, name, with, limit as u64], event_row)?;
        rows.map(|row| row?).collect()
    }

    /// The bound of a bot's agent started or written to for another bot, as [`Store::lend`] kept it.
    pub fn lent(&self, agent: &str) -> Result<Option<String>> {
        Ok(self
            .connection
            .query_row(
                "SELECT lent FROM agents WHERE id = ?1",
                params![agent],
                |row| row.get(0),
            )
            .optional()?
            .flatten())
    }

    /// The bound the call of the request `number` was held under, as [`Store::lend_request`] kept it.
    pub fn request_lent(&self, number: u64) -> Result<Option<String>> {
        Ok(self
            .connection
            .query_row(
                "SELECT lent FROM approval_requests WHERE number = ?1",
                params![number],
                |row| row.get(0),
            )
            .optional()?
            .flatten())
    }

    pub fn lend_request(&mut self, number: u64, bound: &str) -> Result<()> {
        self.connection.execute(
            "UPDATE approval_requests SET lent = ?2 WHERE number = ?1",
            params![number, bound],
        )?;
        Ok(())
    }

    pub fn lend(&mut self, agent: &str, bound: &str) -> Result<()> {
        self.connection.execute(
            "UPDATE agents SET lent = ?2 WHERE id = ?1",
            params![agent, bound],
        )?;
        Ok(())
    }

    /// The number of the agent's last event that closed its open questions: an `agent.resumed`,
    /// or an `agent.replaced` that did not keep them. 0 when none did.
    pub fn questions_closed_at(&self, agent: &str) -> Result<u64> {
        Ok(self.connection.query_row(
            "SELECT coalesce(max(a.seq), 0) FROM agent_events a JOIN events e ON e.seq = a.seq \
             WHERE a.agent = ?1 AND (a.name = 'agent.resumed' OR (a.name = 'agent.replaced' \
             AND coalesce(json_extract(e.data, '$.questions_kept'), 0) = 0))",
            params![agent],
            |row| row.get(0),
        )?)
    }

    /// Whether a turn of the agent ended normally: one that did not end `interrupted`, `failed`
    /// or `cancelled`.
    pub fn has_finished_a_turn(&self, agent: &str) -> Result<bool> {
        Ok(self.connection.query_row(
            "SELECT EXISTS (SELECT 1 FROM agent_events a JOIN events e ON e.seq = a.seq \
             WHERE a.agent = ?1 AND a.name = 'agent.turn_ended' \
             AND coalesce(json_extract(e.data, '$.stop_reason'), '') \
             NOT IN ('interrupted', 'failed', 'cancelled'))",
            params![agent],
            |row| row.get(0),
        )?)
    }

    /// The last event named `name` of each of `agents` that has one: [`Store::last_agent_events`]
    /// of one event, for many agents in one query.
    pub fn last_agent_event_of_each(
        &self,
        agents: &[String],
        name: &str,
    ) -> Result<HashMap<String, Event>> {
        let mut statement = self.connection.prepare_cached(
            "SELECT a.agent, e.seq, e.at, e.name, e.data FROM events e JOIN \
             (SELECT agent, max(seq) AS seq FROM agent_events \
             WHERE agent IN (SELECT value FROM json_each(?1)) AND name = ?2 GROUP BY agent) a \
             ON e.seq = a.seq",
        )?;
        let rows = statement.query_map(params![serde_json::to_string(agents)?, name], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, u64>(1)?,
                row.get::<_, u64>(2)?,
                row.get::<_, String>(3)?,
                row.get::<_, String>(4)?,
            ))
        })?;
        rows.map(|row| {
            let (agent, seq, at, name, data) = row?;
            Ok((
                agent,
                Event {
                    seq,
                    at,
                    name,
                    data: serde_json::from_str(&data)?,
                },
            ))
        })
        .collect()
    }

    /// The `seq` of the agent's last event of that name about the request `number`, `held_by`
    /// that one when given: however many came after it.
    pub fn last_request_event(
        &self,
        agent: &str,
        name: &str,
        number: u64,
        held_by: Option<&str>,
    ) -> Result<Option<u64>> {
        Ok(self.connection.query_row(
            "SELECT max(e.seq) FROM agent_events a JOIN events e ON e.seq = a.seq \
             WHERE a.agent = ?1 AND a.name = ?2 AND json_extract(e.data, '$.number') = ?3 \
             AND (?4 IS NULL OR json_extract(e.data, '$.held_by') = ?4)",
            params![agent, name, number, held_by],
            |row| row.get(0),
        )?)
    }

    /// When the last of the agent's runs ended, if one did.
    pub fn last_run_end(&self, agent: &str) -> Result<Option<u64>> {
        Ok(self.connection.query_row(
            "SELECT max(ended_at) FROM runs WHERE agent = ?1",
            params![agent],
            |row| row.get(0),
        )?)
    }

    /// The latest sign of activity of these agents, from what is recorded: their events (but
    /// those the daemon says on its own, `agent.tools_outdated`, `agent.tools_reload`,
    /// `agent.released`, `agent.requests_said`, `agent.questions_said` and `agent.reports_said`,
    /// `agent.quota`, `agent.done`, and the user's pin, `agent.pinned`), their
    /// deliveries made and sent, their runs started and ended, their requests asked and decided,
    /// and the agents' own `created_at`, `active_at` and `exchanged_at`. `None` for no agent.
    /// Of each agent's events, the last one written is read: a conversation of any length is
    /// not walked.
    pub fn last_activity_of(&self, agents: &[String]) -> Result<Option<u64>> {
        Ok(self.connection.query_row(
            "WITH tree(id) AS (SELECT value FROM json_each(?1)) \
             SELECT max(at) FROM ( \
               SELECT max(created_at, coalesce(active_at, 0), coalesce(exchanged_at, 0)) AS at \
                 FROM agents WHERE id IN tree \
               UNION ALL SELECT (SELECT e.at FROM agent_events a JOIN events e ON e.seq = a.seq \
                 WHERE a.agent = tree.id \
                 AND a.name NOT IN ('agent.tools_outdated', 'agent.tools_reload', \
                   'agent.released', 'agent.requests_said', 'agent.questions_said', \
                   'agent.reports_said', 'agent.pinned', 'agent.quota', 'agent.done', \
                   'agent.account_pending', 'agent.account_changed') \
                 ORDER BY a.seq DESC LIMIT 1) FROM tree \
               UNION ALL SELECT max(created_at, coalesce(sent_at, 0)) FROM deliveries \
                 WHERE agent IN tree \
               UNION ALL SELECT max(started_at, coalesce(ended_at, 0)) FROM runs \
                 WHERE agent IN tree \
               UNION ALL SELECT max(created_at, coalesce(decided_at, 0)) FROM approval_requests \
                 WHERE agent IN tree)",
            params![serde_json::to_string(agents)?],
            |row| row.get(0),
        )?)
    }

    /// An adapter process started for the agent: its pid and its start time, in the boot `boot`.
    pub fn add_process(&self, pid: u32, started: u64, agent: &str, boot: &str) -> Result<()> {
        self.connection.execute(
            "INSERT OR REPLACE INTO agent_processes (pid, started, agent, boot) \
             VALUES (?1, ?2, ?3, ?4)",
            params![pid, started, agent, boot],
        )?;
        Ok(())
    }

    pub fn remove_process(&self, pid: u32) -> Result<()> {
        self.connection
            .execute("DELETE FROM agent_processes WHERE pid = ?1", params![pid])?;
        Ok(())
    }

    /// Every process recorded, each `(pid, start time, boot)`.
    pub fn processes(&self) -> Result<Vec<(u32, u64, String)>> {
        let mut statement = self
            .connection
            .prepare_cached("SELECT pid, started, boot FROM agent_processes ORDER BY pid")?;
        let rows = statement.query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// The fingerprint of the file as the agent last read or wrote it.
    pub fn file_read(&self, agent: &str, path: &str) -> Result<Option<String>> {
        Ok(self
            .connection
            .query_row(
                "SELECT sha256 FROM session_files WHERE agent = ?1 AND path = ?2",
                params![agent, path],
                |row| row.get(0),
            )
            .optional()?)
    }

    pub fn set_file_read(&self, agent: &str, path: &str, sha256: &str) -> Result<()> {
        self.connection.execute(
            "INSERT OR REPLACE INTO session_files (agent, path, sha256) VALUES (?1, ?2, ?3)",
            params![agent, path, sha256],
        )?;
        Ok(())
    }

    /// Writes a new run with its event, in one transaction.
    pub fn create_run(&mut self, run: &Run, event: (&str, Value)) -> Result<Event> {
        let transaction = self.connection.transaction()?;
        transaction.execute(
            &format!(
                "INSERT INTO runs ({RUN_COLUMNS}) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, \
                 ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18)"
            ),
            params![
                run.id,
                run.agent,
                run.name,
                run.line,
                path_text(&run.folder)?,
                run.state.as_str(),
                run.exit_code,
                run.signal,
                run.started_at,
                run.ended_at,
                run.output,
                run.dismissed,
                run.project,
                run.ready.map(Readiness::as_str),
                run.url,
                run.url_error,
                run.workspace,
                run.by_user,
            ],
        )?;
        let event = append_event(&transaction, event.0, event.1)?;
        transaction.commit()?;
        Ok(event)
    }

    /// Ends a running run, with its output and its event, in one transaction; `None` when it had
    /// already ended.
    pub fn end_run(
        &mut self,
        id: &str,
        state: RunState,
        exit_code: Option<i32>,
        signal: Option<i32>,
        output: &str,
        event: (&str, Value),
    ) -> Result<Option<Event>> {
        let transaction = self.connection.transaction()?;
        let changed = transaction.execute(
            "UPDATE runs SET state = ?2, exit_code = ?3, signal = ?4, output = ?5, ended_at = ?6, \
             ready = CASE ready WHEN 'starting' THEN 'missed' ELSE ready END, \
             after_stop = (?2 = 'interrupted') \
             WHERE id = ?1 AND state = 'running'",
            params![id, state.as_str(), exit_code, signal, output, now_ms()],
        )?;
        if changed == 0 {
            return Ok(None);
        }
        let event = append_event(&transaction, event.0, event.1)?;
        transaction.commit()?;
        Ok(Some(event))
    }

    /// Keeps who stopped a running run, before its end is recorded.
    pub fn set_run_stopped_by(&mut self, id: &str, by: &str) -> Result<()> {
        self.connection.execute(
            "UPDATE runs SET stopped_by = ?2 WHERE id = ?1 AND state = 'running'",
            params![id, by],
        )?;
        Ok(())
    }

    /// The runs a daemon's stop or crash interrupted that the next start has not dealt with yet,
    /// the oldest started first.
    pub fn runs_after_stop(&self) -> Result<Vec<Run>> {
        let mut statement = self.connection.prepare_cached(&format!(
            "SELECT {RUN_COLUMNS} FROM runs WHERE after_stop = 1 ORDER BY started_at, id"
        ))?;
        let rows = statement.query_map([], run_row)?;
        rows.map(|row| row?).collect()
    }

    /// The start dealt with the run a daemon's stop interrupted: it is not again.
    pub fn clear_after_stop(&mut self, id: &str) -> Result<()> {
        self.connection
            .execute("UPDATE runs SET after_stop = 0 WHERE id = ?1", params![id])?;
        Ok(())
    }

    /// Keeps that the run's agent asked to be told when it is ready.
    pub fn set_run_notify(&mut self, id: &str) -> Result<()> {
        self.connection
            .execute("UPDATE runs SET notify = 1 WHERE id = ?1", params![id])?;
        Ok(())
    }

    /// Whether the run's agent asked to be told when it is ready.
    pub fn run_notify(&self, id: &str) -> Result<bool> {
        let notify: Option<bool> = self
            .connection
            .query_row(
                "SELECT notify FROM runs WHERE id = ?1",
                params![id],
                |row| row.get(0),
            )
            .optional()?;
        Ok(notify.unwrap_or(false))
    }

    /// Keeps the values a run of a task was given for its parameters, as a JSON object.
    pub fn set_run_params(&mut self, id: &str, params: &str) -> Result<()> {
        self.connection.execute(
            "UPDATE runs SET params = ?2 WHERE id = ?1",
            params![id, params],
        )?;
        Ok(())
    }

    /// The values a run of a task was given for its parameters, as a JSON object; none without.
    pub fn run_params(&self, id: &str) -> Result<Option<String>> {
        let given = self
            .connection
            .query_row(
                "SELECT params FROM runs WHERE id = ?1",
                params![id],
                |row| row.get(0),
            )
            .optional()?;
        Ok(given.flatten())
    }

    /// Keeps what a run of a task was allowed to run, as a JSON list of digests.
    pub fn set_run_allowed(&mut self, id: &str, allowed: &str) -> Result<()> {
        self.connection.execute(
            "UPDATE runs SET allowed = ?2 WHERE id = ?1",
            params![id, allowed],
        )?;
        Ok(())
    }

    /// What a run of a task was allowed to run, as a JSON list of digests; none for a line, and
    /// for a run of a version that kept none.
    pub fn run_allowed(&self, id: &str) -> Result<Option<String>> {
        let allowed = self
            .connection
            .query_row(
                "SELECT allowed FROM runs WHERE id = ?1",
                params![id],
                |row| row.get(0),
            )
            .optional()?;
        Ok(allowed.flatten())
    }

    /// Adds `said` to the end of the output of a run that ended.
    pub fn add_run_output(&mut self, id: &str, said: &str) -> Result<()> {
        self.connection.execute(
            "UPDATE runs SET output = output || ?2 WHERE id = ?1 AND state != 'running'",
            params![id, said],
        )?;
        Ok(())
    }

    /// Keeps the block of a message the user ran the run from.
    pub fn set_run_block(&mut self, id: &str, block: &str) -> Result<()> {
        self.connection.execute(
            "UPDATE runs SET block = ?2 WHERE id = ?1",
            params![id, block],
        )?;
        Ok(())
    }

    /// Keeps what a run of the user's ran, which a restart runs again: a JSON list.
    pub fn set_run_commands(&mut self, id: &str, commands: &str) -> Result<()> {
        self.connection.execute(
            "UPDATE runs SET commands = ?2 WHERE id = ?1",
            params![id, commands],
        )?;
        Ok(())
    }

    /// What [`set_run_commands`](Self::set_run_commands) kept, none for any other run.
    pub fn run_commands(&self, id: &str) -> Result<Option<String>> {
        let kept = self
            .connection
            .query_row(
                "SELECT commands FROM runs WHERE id = ?1",
                params![id],
                |row| row.get(0),
            )
            .optional()?;
        Ok(kept.flatten())
    }

    /// The `begun`th command of the run starts, with its event, in one transaction.
    pub fn begin_run_command(
        &mut self,
        id: &str,
        begun: usize,
        event: (&str, Value),
    ) -> Result<Event> {
        let transaction = self.connection.transaction()?;
        transaction.execute(
            "UPDATE runs SET begun = ?2 WHERE id = ?1",
            params![id, begun as u64],
        )?;
        let event = append_event(&transaction, event.0, event.1)?;
        transaction.commit()?;
        Ok(event)
    }

    /// The block of a message the user ran the run from, none for any other, and how many of its
    /// commands were started.
    pub fn run_block(&self, id: &str) -> Result<(Option<String>, usize)> {
        let kept = self
            .connection
            .query_row(
                "SELECT block, begun FROM runs WHERE id = ?1",
                params![id],
                |row| Ok((row.get(0)?, row.get::<_, u64>(1)? as usize)),
            )
            .optional()?;
        Ok(kept.unwrap_or((None, 1)))
    }

    /// The last run of a block of a message of `agent`, whoever dismissed it since.
    pub fn last_run_of_block(&self, agent: &str, block: &str) -> Result<Option<Run>> {
        let mut statement = self.connection.prepare_cached(&format!(
            "SELECT {RUN_COLUMNS} FROM runs WHERE agent = ?1 AND block = ?2 \
             ORDER BY started_at DESC, rowid DESC LIMIT 1"
        ))?;
        let run = statement
            .query_row(params![agent, block], run_row)
            .optional()?;
        run.transpose()
    }

    /// Who stopped the run, when it was stopped.
    pub fn run_stopped_by(&self, id: &str) -> Result<Option<String>> {
        let by = self
            .connection
            .query_row(
                "SELECT stopped_by FROM runs WHERE id = ?1",
                params![id],
                |row| row.get(0),
            )
            .optional()?;
        Ok(by.flatten())
    }

    /// Marks a starting or down run ready, with its event, in one transaction; `None` when it was
    /// neither (ready already, ended, or with no ready state).
    pub fn ready_run(&mut self, id: &str, event: (&str, Value)) -> Result<Option<Event>> {
        let transaction = self.connection.transaction()?;
        let changed = transaction.execute(
            "UPDATE runs SET ready = 'ready' WHERE id = ?1 AND state = 'running' \
             AND ready IN ('starting', 'down')",
            params![id],
        )?;
        if changed == 0 {
            return Ok(None);
        }
        let event = append_event(&transaction, event.0, event.1)?;
        transaction.commit()?;
        Ok(Some(event))
    }

    /// Marks a ready run down, its process still running, and appends `event`: nothing for a run
    /// that is not ready, or ended.
    pub fn down_run(&mut self, id: &str, event: (&str, Value)) -> Result<Option<Event>> {
        let transaction = self.connection.transaction()?;
        let changed = transaction.execute(
            "UPDATE runs SET ready = 'down' WHERE id = ?1 AND state = 'running' \
             AND ready = 'ready'",
            params![id],
        )?;
        if changed == 0 {
            return Ok(None);
        }
        let event = append_event(&transaction, event.0, event.1)?;
        transaction.commit()?;
        Ok(Some(event))
    }

    pub fn run(&self, id: &str) -> Result<Option<Run>> {
        let mut statement = self
            .connection
            .prepare_cached(&format!("SELECT {RUN_COLUMNS} FROM runs WHERE id = ?1"))?;
        let run = statement
            .query_row(params![id], run_row)
            .optional()?
            .transpose()?;
        Ok(run)
    }

    /// The runs still marked running, the oldest first.
    pub fn running_runs(&self) -> Result<Vec<Run>> {
        let mut statement = self.connection.prepare_cached(&format!(
            "SELECT {RUN_COLUMNS} FROM runs WHERE state = 'running' ORDER BY started_at, id"
        ))?;
        let rows = statement.query_map([], run_row)?;
        rows.map(|row| row?).collect()
    }

    /// The runs of these agents that are still running, oldest first.
    pub fn running_runs_of(&self, agents: &[String]) -> Result<Vec<Run>> {
        let mut statement = self.connection.prepare_cached(&format!(
            "SELECT {RUN_COLUMNS} FROM runs WHERE agent = ?1 AND state = 'running'"
        ))?;
        let mut found = Vec::new();
        for agent in agents {
            for row in statement.query_map(params![agent], run_row)? {
                found.push(row??);
            }
        }
        found.sort_by(|a, b| (a.started_at, &a.id).cmp(&(b.started_at, &b.id)));
        Ok(found)
    }

    /// The `limit` runs of these agents that ended most recently and were not dismissed, the
    /// oldest started first, each with only the last `tail` characters of its output: a list
    /// reads the end of an output, not the 64 KiB a run keeps.
    pub fn ended_runs_of(&self, agents: &[String], limit: usize, tail: usize) -> Result<Vec<Run>> {
        let mut statement = self.connection.prepare_cached(&format!(
            "SELECT id, agent, name, line, folder, state, exit_code, signal, started_at, \
             ended_at, substr(output, -{tail}), dismissed, project, ready, url, url_error, workspace, \
             by_user \
             FROM runs \
             WHERE agent = ?1 AND state != 'running' AND dismissed = 0 \
             ORDER BY ended_at DESC, id DESC LIMIT ?2"
        ))?;
        let mut found = Vec::new();
        for agent in agents {
            for row in statement.query_map(params![agent, limit as u64], run_row)? {
                found.push(row??);
            }
        }
        found.sort_by(|a, b| (b.ended_at, &b.id).cmp(&(a.ended_at, &a.id)));
        found.truncate(limit);
        found.sort_by(|a, b| (a.started_at, &a.id).cmp(&(b.started_at, &b.id)));
        Ok(found)
    }

    /// The `limit` runs of the agents of this machine, or of those of `project`, that ended most
    /// recently and were not dismissed, as [`Store::ended_runs_of`] gives them: one query, however
    /// many agents ever ran.
    pub fn ended_agent_runs(
        &self,
        project: Option<&str>,
        limit: usize,
        tail: usize,
    ) -> Result<Vec<Run>> {
        let mut statement = self.connection.prepare_cached(&format!(
            "SELECT id, agent, name, line, folder, state, exit_code, signal, started_at, \
             ended_at, substr(output, -{tail}), dismissed, project, ready, url, url_error, workspace, \
             by_user \
             FROM runs \
             WHERE id IN (SELECT id FROM runs \
             WHERE agent IS NOT NULL AND agent NOT LIKE '%@%' AND (?1 IS NULL OR project = ?1) \
             AND state != 'running' AND dismissed = 0 \
             ORDER BY ended_at DESC, id DESC LIMIT ?2) \
             ORDER BY started_at, id"
        ))?;
        // The outputs are cut for the runs listed only, not for every run sorted.
        let rows = statement.query_map(params![project, limit as u64], run_row)?;
        rows.map(|row| row?).collect()
    }

    /// The runs the user started in the project, of no agent: those running, then the `limit`
    /// that ended most recently and were not dismissed, each with the last `tail` characters of
    /// its output; the oldest started first.
    pub fn user_runs_of(&self, project: &str, limit: usize, tail: usize) -> Result<Vec<Run>> {
        let mut statement = self.connection.prepare_cached(&format!(
            "SELECT id, agent, name, line, folder, state, exit_code, signal, started_at, \
             ended_at, substr(output, -{tail}), dismissed, project, ready, url, url_error, workspace, \
             by_user \
             FROM runs \
             WHERE agent IS NULL AND project = ?1 AND (state = 'running' OR (dismissed = 0 \
             AND id IN (SELECT id FROM runs WHERE agent IS NULL AND project = ?1 \
             AND state != 'running' AND dismissed = 0 ORDER BY ended_at DESC, id DESC LIMIT ?2))) \
             ORDER BY started_at, id"
        ))?;
        let rows = statement.query_map(params![project, limit as u64], run_row)?;
        rows.map(|row| row?).collect()
    }

    /// The runs of the task `name` of the project, whoever started them, dismissed ones included:
    /// those running, and the `limit` last started of those that ended at `since` or later; the
    /// newest started first. Each holds only what is said of it (`TASK_RUN_COLUMNS`).
    pub fn task_runs(
        &self,
        project: &str,
        name: &str,
        since: u64,
        limit: usize,
    ) -> Result<Vec<Run>> {
        let mut statement = self.connection.prepare_cached(&format!(
            "SELECT {TASK_RUN_COLUMNS} FROM runs \
             WHERE project = ?1 AND name = ?2 AND (state = 'running' \
             OR id IN (SELECT id FROM runs WHERE project = ?1 AND name = ?2 \
             AND state != 'running' AND ended_at >= ?3 \
             ORDER BY started_at DESC, id DESC LIMIT ?4)) \
             ORDER BY started_at DESC, id DESC"
        ))?;
        let limit = i64::try_from(limit).unwrap_or(i64::MAX);
        let rows = statement.query_map(params![project, name, since, limit], run_row)?;
        rows.map(|row| row?).collect()
    }

    /// The runs of the project's tasks still running, the oldest first, each as `task_runs`
    /// gives it.
    pub fn running_task_runs(&self, project: &str) -> Result<Vec<Run>> {
        let mut statement = self.connection.prepare_cached(&format!(
            "SELECT {TASK_RUN_COLUMNS} FROM runs \
             WHERE project = ?1 AND name IS NOT NULL AND state = 'running' \
             ORDER BY started_at, id"
        ))?;
        let rows = statement.query_map(params![project], run_row)?;
        rows.map(|row| row?).collect()
    }

    /// The agents that have runs, ended or not, or a cut tool result kept.
    pub fn agents_with_runs(&self) -> Result<Vec<String>> {
        let mut statement = self.connection.prepare_cached(
            "SELECT agent FROM runs WHERE agent IS NOT NULL UNION SELECT agent FROM tool_results",
        )?;
        let rows = statement.query_map([], |row| row.get(0))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// The runs of these agents that ended go, and the cut tool results kept for them, their
    /// session being over for good. A run still running is left to end.
    pub fn forget_runs_of(&self, agents: &[String]) -> Result<usize> {
        let mut statement = self
            .connection
            .prepare_cached("DELETE FROM runs WHERE agent = ?1 AND state != 'running'")?;
        let mut results = self
            .connection
            .prepare_cached("DELETE FROM tool_results WHERE agent = ?1")?;
        let mut forgotten = 0;
        for agent in agents {
            forgotten += statement.execute(params![agent])?;
            forgotten += results.execute(params![agent])?;
        }
        Ok(forgotten)
    }

    /// Keeps the whole text of a tool result of `agent` that was cut, under its id. Only the
    /// latest `KEPT_RESULTS_PER_AGENT` of an agent keep their text: the older ones are emptied,
    /// and say so when read.
    pub fn keep_result(&self, id: &str, agent: &str, tool: &str, text: &str) -> Result<()> {
        self.connection.execute(
            "INSERT INTO tool_results (id, agent, tool, text, created_at) \
             VALUES (?1, ?2, ?3, ?4, ?5)",
            params![id, agent, tool, text, now_ms()],
        )?;
        self.connection.execute(
            "UPDATE tool_results SET text = '' WHERE agent = ?1 AND text != '' AND rowid NOT IN \
             (SELECT rowid FROM tool_results WHERE agent = ?1 AND text != '' \
              ORDER BY rowid DESC LIMIT ?2)",
            params![agent, KEPT_RESULTS_PER_AGENT as i64],
        )?;
        Ok(())
    }

    /// What is kept under `id`, for the agent it was kept for alone.
    pub fn kept_result(&self, id: &str, agent: &str) -> Result<Option<Kept>> {
        let mut statement = self
            .connection
            .prepare_cached("SELECT text FROM tool_results WHERE id = ?1 AND agent = ?2")?;
        let text: Option<String> = statement
            .query_row(params![id, agent], |row| row.get(0))
            .optional()?;
        // A text kept is never empty: it was longer than the limit.
        Ok(text.map(|text| {
            if text.is_empty() {
                Kept::Dropped
            } else {
                Kept::Text(text)
            }
        }))
    }

    /// Dismisses a run that ended, with its event, in one transaction; `None` when it is still
    /// running, already dismissed or unknown.
    pub fn dismiss_run(&mut self, id: &str, event: (&str, Value)) -> Result<Option<Event>> {
        let transaction = self.connection.transaction()?;
        let changed = transaction.execute(
            "UPDATE runs SET dismissed = 1 WHERE id = ?1 AND state != 'running' AND dismissed = 0",
            params![id],
        )?;
        if changed == 0 {
            return Ok(None);
        }
        let event = append_event(&transaction, event.0, event.1)?;
        transaction.commit()?;
        Ok(Some(event))
    }

    /// A run's process group started: its leader's pid and start time, in the boot `boot`.
    pub fn add_run_process(&self, pid: u32, started: u64, run: &str, boot: &str) -> Result<()> {
        self.connection.execute(
            "INSERT OR REPLACE INTO run_processes (pid, started, run, boot) \
             VALUES (?1, ?2, ?3, ?4)",
            params![pid, started, run, boot],
        )?;
        Ok(())
    }

    pub fn remove_run_process(&self, pid: u32) -> Result<()> {
        self.connection
            .execute("DELETE FROM run_processes WHERE pid = ?1", params![pid])?;
        Ok(())
    }

    /// Every run process recorded.
    pub fn run_processes(&self) -> Result<Vec<RunProcess>> {
        let mut statement = self
            .connection
            .prepare_cached("SELECT pid, started, run, boot FROM run_processes ORDER BY pid")?;
        let rows = statement.query_map([], |row| {
            Ok(RunProcess {
                pid: row.get(0)?,
                started: row.get(1)?,
                run: row.get(2)?,
                boot: row.get(3)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Writes a request the gate held, with its `approval.requested` event, in one transaction:
    /// its number, its state (pending) and when it was made are the store's. The same call key
    /// of the same agent gives back the request it already made, with no event.
    pub fn ask(&mut self, asked: &Request) -> Result<(Request, Option<Event>)> {
        let transaction = self.connection.transaction()?;
        if let Some(key) = &asked.call_key {
            let number: Option<u64> = transaction
                .query_row(
                    "SELECT number FROM approval_requests WHERE agent = ?1 AND call_key = ?2",
                    params![asked.agent, key],
                    |row| row.get(0),
                )
                .optional()?;
            if let Some(number) = number {
                drop(transaction);
                let request = self
                    .request(number)?
                    .ok_or_else(|| Error::Refused(format!("there is no request #{number}")))?;
                return Ok((request, None));
            }
        }
        let created_at = now_ms();
        let number: u64 = transaction.query_row(
            "INSERT INTO approval_requests (agent, call_key, tool, arguments, shown, reasons, \
             sensitive, identity, held_by, forwards, state, created_at, kind, says, judgement, \
             place, digest, does, deed) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, '', ?8, ?9, 'pending', ?10, ?11, ?12, ?13, ?14, \
             ?15, ?16, ?17) \
             RETURNING number",
            params![
                asked.agent,
                asked.call_key,
                asked.tool,
                serde_json::to_string(&asked.arguments)?,
                serde_json::to_string(&asked.shown)?,
                serde_json::to_string(&asked.reasons)?,
                asked.base,
                asked.held_by,
                serde_json::to_string(&asked.forwards)?,
                created_at,
                asked.kind.as_str(),
                serde_json::to_string(&asked.says)?,
                asked
                    .judgement
                    .as_ref()
                    .map(serde_json::to_string)
                    .transpose()?,
                asked.place,
                asked.digest,
                asked.does.as_ref().map(serde_json::to_string).transpose()?,
                asked.deed.as_ref().map(Value::to_string),
            ],
            |row| row.get(0),
        )?;
        let request = Request {
            number,
            state: RequestState::Pending,
            decision: None,
            created_at,
            decided_at: None,
            ..asked.clone()
        };
        let event = append_agent_event(
            &transaction,
            &request.agent,
            "approval.requested",
            asked_event(&transaction, &request)?,
        )?;
        transaction.commit()?;
        Ok((request, Some(event)))
    }

    pub fn request(&self, number: u64) -> Result<Option<Request>> {
        let mut statement = self.connection.prepare_cached(&format!(
            "SELECT {REQUEST_COLUMNS} FROM approval_requests WHERE number = ?1"
        ))?;
        let request = statement
            .query_row(params![number], request_row)
            .optional()?
            .transpose()?;
        Ok(request)
    }

    /// The pending requests `held_by` holds (`approval::USER` for the user's), oldest first.
    pub fn pending_requests(&self, held_by: &str) -> Result<Vec<Request>> {
        let mut statement = self.connection.prepare_cached(&format!(
            "SELECT {REQUEST_COLUMNS} FROM approval_requests \
             WHERE held_by = ?1 AND state = 'pending' ORDER BY number"
        ))?;
        let rows = statement.query_map(params![held_by], request_row)?;
        rows.map(|row| row?).collect()
    }

    /// The requests `held_by` holds or held, in any state, that one of `agents` asked, oldest
    /// first: a request that reached the user stays held by them.
    pub fn requests_reaching(&self, held_by: &str, agents: &[String]) -> Result<Vec<Request>> {
        let mut statement = self.connection.prepare_cached(&format!(
            "SELECT {REQUEST_COLUMNS} FROM approval_requests WHERE held_by = ?1 \
             AND agent IN (SELECT value FROM json_each(?2)) ORDER BY number"
        ))?;
        let rows = statement.query_map(
            params![held_by, serde_json::to_string(agents)?],
            request_row,
        )?;
        rows.map(|row| row?).collect()
    }

    /// The pending requests the agent's calls made, whoever holds them, oldest first.
    pub fn pending_requests_of(&self, agent: &str) -> Result<Vec<Request>> {
        let mut statement = self.connection.prepare_cached(&format!(
            "SELECT {REQUEST_COLUMNS} FROM approval_requests \
             WHERE agent = ?1 AND state = 'pending' ORDER BY number"
        ))?;
        let rows = statement.query_map(params![agent], request_row)?;
        rows.map(|row| row?).collect()
    }

    /// The requests of `agents` that wait, by number: [`Store::pending_requests_of`] for many
    /// agents in one query.
    pub fn pending_requests_of_agents(&self, agents: &[String]) -> Result<Vec<Request>> {
        let mut statement = self.connection.prepare_cached(&format!(
            "SELECT {REQUEST_COLUMNS} FROM approval_requests \
             WHERE agent IN (SELECT value FROM json_each(?1)) AND state = 'pending' ORDER BY number"
        ))?;
        let rows = statement.query_map(params![serde_json::to_string(agents)?], request_row)?;
        rows.map(|row| row?).collect()
    }

    /// The requests the agent's calls made that were cancelled at `since` or after, oldest first.
    pub fn cancelled_requests_of(&self, agent: &str, since: u64) -> Result<Vec<Request>> {
        let mut statement = self.connection.prepare_cached(&format!(
            "SELECT {REQUEST_COLUMNS} FROM approval_requests \
             WHERE agent = ?1 AND state = 'cancelled' AND decided_at >= ?2 ORDER BY number"
        ))?;
        let rows = statement.query_map(params![agent, since], request_row)?;
        rows.map(|row| row?).collect()
    }

    /// The agent `by`, which holds the pending request, passes it to `to` (its parent, or
    /// `approval::USER`) with one sentence of why, and its `approval.forwarded` event; `None`
    /// when the request is not pending or not held by `by`.
    pub fn forward(
        &mut self,
        number: u64,
        by: &str,
        why: &str,
        to: &str,
    ) -> Result<Option<(Request, Event)>> {
        let transaction = self.connection.transaction()?;
        let forwards: Option<String> = transaction
            .query_row(
                "SELECT forwards FROM approval_requests \
                 WHERE number = ?1 AND state = 'pending' AND held_by = ?2",
                params![number, by],
                |row| row.get(0),
            )
            .optional()?;
        let Some(forwards) = forwards else {
            return Ok(None);
        };
        let mut forwards: Vec<Forward> = serde_json::from_str(&forwards)?;
        forwards.push(Forward {
            by: by.to_owned(),
            why: why.to_owned(),
        });
        transaction.execute(
            "UPDATE approval_requests SET held_by = ?2, forwards = ?3 WHERE number = ?1",
            params![number, to, serde_json::to_string(&forwards)?],
        )?;
        let agent: String = transaction.query_row(
            "SELECT agent FROM approval_requests WHERE number = ?1",
            params![number],
            |row| row.get(0),
        )?;
        let event = append_agent_event(
            &transaction,
            &agent,
            "approval.forwarded",
            json!({"number": number, "agent": agent, "by": by, "why": why, "held_by": to}),
        )?;
        transaction.commit()?;
        let request = self
            .request(number)?
            .ok_or_else(|| Error::Refused(format!("there is no request #{number}")))?;
        Ok(Some((request, event)))
    }

    /// The decision on a pending request `by` holds (`approval::USER`, or an agent, which only
    /// denies), with its `approval.decided` event; `None` when the request is not pending or not
    /// held by `by`.
    pub fn decide(
        &mut self,
        number: u64,
        decision: Decision,
        by: &str,
    ) -> Result<Option<(Request, Event)>> {
        let transaction = self.connection.transaction()?;
        let now = now_ms();
        let state = match decision {
            Decision::Deny => RequestState::Denied,
            Decision::Once => RequestState::Allowed,
        };
        let changed = transaction.execute(
            "UPDATE approval_requests SET state = ?2, decision = ?3, decided_at = ?4 \
             WHERE number = ?1 AND state = 'pending' AND held_by = ?5",
            params![number, state.as_str(), decision.as_str(), now, by],
        )?;
        if changed == 0 {
            return Ok(None);
        }
        let agent: String = transaction.query_row(
            "SELECT agent FROM approval_requests WHERE number = ?1",
            params![number],
            |row| row.get(0),
        )?;
        let event = append_agent_event(
            &transaction,
            &agent,
            "approval.decided",
            json!({"number": number, "agent": agent, "decision": decision.as_str(), "by": by}),
        )?;
        transaction.commit()?;
        let request = self
            .request(number)?
            .ok_or_else(|| Error::Refused(format!("there is no request #{number}")))?;
        Ok(Some((request, event)))
    }

    /// The launch the request `number` held was played: it started `agent`.
    pub fn request_started(&mut self, number: u64, agent: &str) -> Result<()> {
        self.connection.execute(
            "UPDATE approval_requests SET started = ?2 WHERE number = ?1",
            params![number, agent],
        )?;
        Ok(())
    }

    /// Masks with `mask`, in one transaction, what is kept of the brief of `agent`: its own
    /// record, the launch that came from another machine for it, and the request it was held in.
    /// The agent is there, so the call was played: nothing is to be done with its arguments any
    /// more. No event holds the brief (`approval::without_brief`).
    pub fn mask_brief(&mut self, agent: &str, mask: &dyn Fn(&str) -> String) -> Result<()> {
        fn masked(value: &mut Value, mask: &dyn Fn(&str) -> String) {
            match value {
                Value::String(text) => *text = mask(text),
                Value::Array(items) => items.iter_mut().for_each(|item| masked(item, mask)),
                // How another machine's daemon names its launch is read again by its name.
                Value::Object(map) => map
                    .iter_mut()
                    .filter(|(key, _)| *key != "launch")
                    .for_each(|(_, value)| masked(value, mask)),
                _ => {}
            }
        }
        let transaction = self.connection.transaction()?;
        let brief: Option<String> = transaction
            .query_row(
                "SELECT brief FROM agents WHERE id = ?1",
                params![agent],
                |row| row.get(0),
            )
            .optional()?
            .flatten();
        if let Some(brief) = brief {
            transaction.execute(
                "UPDATE agents SET brief = ?2 WHERE id = ?1",
                params![agent, mask(&brief)],
            )?;
        }
        let launches: Vec<(i64, String)> = {
            let mut statement = transaction
                .prepare("SELECT rowid, asked FROM launches WHERE way = 'in' AND agent = ?1")?;
            let rows = statement.query_map(params![agent], |row| Ok((row.get(0)?, row.get(1)?)))?;
            rows.collect::<rusqlite::Result<_>>()?
        };
        for (row, asked) in launches {
            let mut asked: Value = serde_json::from_str(&asked)?;
            for held in ["/asked/brief", "/says", "/reasons", "/judgement"] {
                if let Some(held) = asked.pointer_mut(held) {
                    masked(held, mask);
                }
            }
            transaction.execute(
                "UPDATE launches SET asked = ?2 WHERE rowid = ?1",
                params![row, asked.to_string()],
            )?;
        }
        for column in ["arguments", "shown", "says", "reasons", "judgement"] {
            let kept: Vec<(u64, String)> = {
                let mut statement = transaction.prepare(&format!(
                    "SELECT number, {column} FROM approval_requests WHERE {column} IS NOT NULL \
                     AND (started = ?1 OR number IN \
                          (SELECT request FROM launches WHERE way = 'in' AND agent = ?1))"
                ))?;
                let rows =
                    statement.query_map(params![agent], |row| Ok((row.get(0)?, row.get(1)?)))?;
                rows.collect::<rusqlite::Result<_>>()?
            };
            for (number, text) in kept {
                let mut value: Value = serde_json::from_str(&text)?;
                masked(&mut value, mask);
                transaction.execute(
                    &format!("UPDATE approval_requests SET {column} = ?2 WHERE number = ?1"),
                    params![number, value.to_string()],
                )?;
            }
        }
        transaction.commit()?;
        Ok(())
    }

    /// What a pending removal says is said again, in other words, of the workspace's state
    /// `digest`: its `approval.reworded` event; `None` when it waits no more or says so already.
    pub fn reword_request(
        &mut self,
        number: u64,
        says: &[String],
        digest: &str,
    ) -> Result<Option<Event>> {
        let transaction = self.connection.transaction()?;
        let agent: Option<String> = transaction
            .query_row(
                "UPDATE approval_requests SET says = ?2, does = NULL, digest = ?3 WHERE number = ?1 \
                 AND state = 'pending' AND (says <> ?2 OR digest IS NOT ?3) RETURNING agent",
                params![number, serde_json::to_string(says)?, digest],
                |row| row.get(0),
            )
            .optional()?;
        let Some(agent) = agent else {
            return Ok(None);
        };
        let event = append_agent_event(
            &transaction,
            &agent,
            "approval.reworded",
            json!({"number": number, "agent": agent}),
        )?;
        transaction.commit()?;
        Ok(Some(event))
    }

    /// A request the user allowed, whose call does something else now: nothing was done, and it
    /// waits for them again as `asked` says it, with a second `approval.requested` event of the
    /// same number. `None` when it was answered to its agent meanwhile, or that agent ended.
    pub fn ask_again(&mut self, asked: &Request) -> Result<Option<Event>> {
        let transaction = self.connection.transaction()?;
        let changed = transaction.execute(
            "UPDATE approval_requests SET state = 'pending', decision = NULL, decided_at = NULL, \
             judgement = NULL, says = ?2, does = ?3, reasons = ?4, sensitive = ?5, digest = ?6, \
             kind = ?7, arguments = ?8, shown = ?9, deed = ?10 \
             WHERE number = ?1 AND state = 'allowed' \
             AND NOT EXISTS (SELECT 1 FROM deliveries WHERE id = 'approval-' || ?1) \
             AND EXISTS (SELECT 1 FROM agents WHERE agents.id = approval_requests.agent \
                         AND agents.state NOT IN ('ended', 'failed'))",
            params![
                asked.number,
                serde_json::to_string(&asked.says)?,
                asked.does.as_ref().map(serde_json::to_string).transpose()?,
                serde_json::to_string(&asked.reasons)?,
                asked.base,
                asked.digest,
                asked.kind.as_str(),
                serde_json::to_string(&asked.arguments)?,
                serde_json::to_string(&asked.shown)?,
                asked.deed.as_ref().map(Value::to_string),
            ],
        )?;
        if changed == 0 {
            return Ok(None);
        }
        // Its notification was answered: another takes its source, and rings as the first did.
        transaction.execute(
            "UPDATE notifications SET source = source || ':' || id, resolved = 1, \
             read_at = coalesce(read_at, ?2) WHERE source = ?1",
            params![format!("request:{}", asked.number), now_ms()],
        )?;
        let request = Request {
            state: RequestState::Pending,
            decision: None,
            decided_at: None,
            judgement: None,
            ..asked.clone()
        };
        let event = append_agent_event(
            &transaction,
            &request.agent,
            "approval.requested",
            asked_event(&transaction, &request)?,
        )?;
        transaction.commit()?;
        Ok(Some(event))
    }

    /// The pending requests the agent made or holds are cancelled: it ended, and nobody is left
    /// to answer them or to be answered. Their `approval.cancelled` events, one per request.
    pub fn cancel_requests(&mut self, agent: &str, why: &str) -> Result<Vec<Event>> {
        let transaction = self.connection.transaction()?;
        let cancelled: Vec<(u64, String, String)> = {
            let mut statement = transaction.prepare_cached(
                "UPDATE approval_requests SET state = 'cancelled', decided_at = ?2 \
                 WHERE (agent = ?1 OR held_by = ?1) AND state = 'pending' \
                 RETURNING number, agent, held_by",
            )?;
            statement
                .query_map(params![agent, now_ms()], |row| {
                    Ok((row.get(0)?, row.get(1)?, row.get(2)?))
                })?
                .collect::<rusqlite::Result<_>>()?
        };
        let mut events = Vec::new();
        for (number, asker, held_by) in cancelled {
            events.push(append_agent_event(
                &transaction,
                &asker,
                "approval.cancelled",
                json!({"number": number, "agent": asker, "held_by": held_by, "why": why}),
            )?);
        }
        transaction.commit()?;
        events.sort_by_key(|e| e.data["number"].as_u64());
        Ok(events)
    }

    /// Stores the answer of a decided request as the `approval` delivery of the agent that asked,
    /// with its `approval.settled` event; `None` when it was stored already. An `outcome` of
    /// `unknown` is said as `failed` with `unknown: true` beside it.
    pub fn settle(
        &mut self,
        request: &Request,
        outcome: &str,
        body: &str,
        images: &[String],
    ) -> Result<Option<Event>> {
        let transaction = self.connection.transaction()?;
        let id = format!("approval-{}", request.number);
        let stored = transaction.execute(
            "INSERT OR IGNORE INTO deliveries (id, agent, kind, body, urgency, state, created_at, \
             images) VALUES (?1, ?2, 'approval', ?3, 'urgent', 'queued', ?4, ?5)",
            params![
                id,
                request.agent,
                body,
                now_ms(),
                serde_json::to_string(images)?
            ],
        )?;
        if stored == 0 {
            return Ok(None);
        }
        // The word released clients know, and beside it that nobody knows whether it was done.
        let unknown = outcome == "unknown";
        let mut data = json!({"number": request.number, "agent": request.agent,
            "outcome": if unknown { "failed" } else { outcome }, "delivery": id});
        if unknown {
            data["unknown"] = true.into();
        }
        let event = append_agent_event(&transaction, &request.agent, "approval.settled", data)?;
        transaction.commit()?;
        Ok(Some(event))
    }

    /// Settles a request whose answer is for no agent: the launch of another machine's agent,
    /// which the user allowed or refused here. Its answer is kept as sent, never delivered.
    pub fn settle_unsent(&mut self, request: &Request, outcome: &str) -> Result<Option<Event>> {
        let transaction = self.connection.transaction()?;
        let id = format!("approval-{}", request.number);
        let stored = transaction.execute(
            "INSERT OR IGNORE INTO deliveries (id, agent, kind, body, urgency, state, created_at, \
             images) VALUES (?1, ?2, 'approval', ?3, 'urgent', 'superseded', ?4, '[]')",
            params![id, request.agent, outcome, now_ms()],
        )?;
        if stored == 0 {
            return Ok(None);
        }
        let event = append_agent_event(
            &transaction,
            &request.agent,
            "approval.settled",
            json!({"number": request.number, "agent": request.agent, "outcome": outcome,
                "delivery": id}),
        )?;
        transaction.commit()?;
        Ok(Some(event))
    }

    /// The requests allowed whose answer was never stored: a daemon stopped while it performed
    /// them.
    pub fn unsettled_requests(&self) -> Result<Vec<Request>> {
        let mut statement = self.connection.prepare_cached(&format!(
            "SELECT {REQUEST_COLUMNS} FROM approval_requests WHERE state = 'allowed' \
             AND NOT EXISTS (SELECT 1 FROM deliveries WHERE id = 'approval-' || number) \
             ORDER BY number"
        ))?;
        let rows = statement.query_map([], request_row)?;
        rows.map(|row| row?).collect()
    }

    pub fn delivery(&self, id: &str) -> Result<Option<Delivery>> {
        let mut statement = self.connection.prepare_cached(&format!(
            "SELECT {DELIVERY_COLUMNS} FROM deliveries WHERE id = ?1"
        ))?;
        Ok(statement.query_row(params![id], delivery_row).optional()?)
    }

    /// Stores a delivery, queued, with its `delivery.queued` event; `None` when one of its id
    /// was stored already, or its agent ended (nothing would ever send it).
    pub fn deliver(&mut self, delivery: &Delivery) -> Result<Option<Event>> {
        let transaction = self.connection.transaction()?;
        let event = deliver_in(&transaction, delivery)?;
        transaction.commit()?;
        Ok(event)
    }

    /// Gives the delivery `id` another body, and what it tells, while the agent has not taken it;
    /// whether it still waited.
    pub fn rewrite_queued(&self, id: &str, body: &str, came: &[Came]) -> Result<bool> {
        Ok(self.connection.execute(
            "UPDATE deliveries SET body = ?2, came = ?3 WHERE id = ?1 AND state = 'queued'",
            params![id, body, came_text(came)?],
        )? > 0)
    }

    /// The agent's deliveries in one state, oldest first.
    pub fn deliveries(&self, agent: &str, state: &str) -> Result<Vec<Delivery>> {
        let mut statement = self.connection.prepare_cached(&format!(
            "SELECT {DELIVERY_COLUMNS} FROM deliveries WHERE agent = ?1 AND state = ?2 \
             ORDER BY created_at, rowid"
        ))?;
        let rows = statement.query_map(params![agent, state], delivery_row)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// The agent's last deliveries, the newest first, whatever their state.
    pub fn last_deliveries(&self, agent: &str, limit: usize) -> Result<Vec<Delivery>> {
        let mut statement = self.connection.prepare_cached(&format!(
            "SELECT {DELIVERY_COLUMNS} FROM deliveries WHERE agent = ?1 \
             ORDER BY created_at DESC, rowid DESC LIMIT ?2"
        ))?;
        let rows = statement.query_map(params![agent, limit as u64], delivery_row)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Whether a message of the user whose id starts with `prefix` waits for the agent or was
    /// taken by it: one withdrawn is neither.
    pub fn user_message_taken_or_waiting(&self, agent: &str, prefix: &str) -> Result<bool> {
        Ok(self.connection.query_row(
            "SELECT EXISTS (SELECT 1 FROM deliveries WHERE agent = ?1 AND kind = 'user' \
             AND substr(id, 1, length(?2)) = ?2 AND state IN ('queued', 'sending', 'sent'))",
            params![agent, prefix],
            |row| row.get(0),
        )?)
    }

    /// The agent's last deliveries of `kind`, newest first.
    pub fn last_deliveries_of(
        &self,
        agent: &str,
        kind: &str,
        limit: usize,
    ) -> Result<Vec<Delivery>> {
        let mut statement = self.connection.prepare_cached(&format!(
            "SELECT {DELIVERY_COLUMNS} FROM deliveries WHERE agent = ?1 AND kind = ?2 \
             ORDER BY created_at DESC, rowid DESC LIMIT ?3"
        ))?;
        let rows = statement.query_map(params![agent, kind, limit as u64], delivery_row)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// The agent's deliveries of `kind` written since `since` that answer an ask, the newest
    /// first: the answers from a card, those that name what they answer (`Seen`) and those of
    /// before that was kept. Every one of them, however many were written since.
    pub fn answering_deliveries(
        &self,
        agent: &str,
        kind: &str,
        since: u64,
    ) -> Result<Vec<Delivery>> {
        let mut statement = self.connection.prepare_cached(&format!(
            "SELECT {DELIVERY_COLUMNS} FROM deliveries WHERE agent = ?1 AND kind = ?2 \
             AND created_at >= ?3 AND (seen IS NULL OR seen NOT IN ('[]', 'null') \
             OR substr(id, 1, 7) = 'answer-') ORDER BY created_at DESC, rowid DESC"
        ))?;
        let rows = statement.query_map(params![agent, kind, since], delivery_row)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// The asks the agent said a message of the user's answered (`ask`, `answered`), each with
    /// that message's id.
    pub fn asks_said_answered(&self, agent: &str) -> Result<Vec<(u64, String)>> {
        let mut statement = self.connection.prepare_cached(
            "SELECT json_extract(e.data, '$.asked'), json_extract(e.data, '$.message') \
             FROM agent_events a JOIN events e ON e.seq = a.seq \
             WHERE a.agent = ?1 AND a.name = 'agent.answered' \
             AND json_extract(e.data, '$.by') = 'agent'",
        )?;
        let rows = statement.query_map(params![agent], |row| Ok((row.get(0)?, row.get(1)?)))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// The asks of the agent closed with no answer, as their words were `shown` by another ask or are
    /// `lost` (`agent.answered`, `why`).
    pub fn asks_closed(&self, agent: &str) -> Result<Vec<u64>> {
        let mut statement = self.connection.prepare_cached(
            "SELECT json_extract(e.data, '$.asked') \
             FROM agent_events a JOIN events e ON e.seq = a.seq \
             WHERE a.agent = ?1 AND a.name = 'agent.answered' \
             AND json_extract(e.data, '$.why') IN ('shown', 'lost')",
        )?;
        let rows = statement.query_map(params![agent], |row| row.get(0))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Moves the agent's deliveries of these ids from `from` to `to` (`sending` or `sent`), with
    /// a `delivery.sent` event saying `how` when they are sent; the ids moved. A delivery that
    /// left `from` meanwhile is not moved.
    pub fn move_deliveries(
        &mut self,
        agent: &str,
        ids: &[String],
        from: &str,
        to: &str,
        how: &str,
    ) -> Result<(Vec<String>, Option<Event>)> {
        let transaction = self.connection.transaction()?;
        let now = now_ms();
        let mut moved = Vec::new();
        for id in ids {
            let changed = transaction.execute(
                "UPDATE deliveries SET state = ?3, sent_at = ?4 \
                 WHERE id = ?1 AND agent = ?2 AND state = ?5",
                params![id, agent, to, now, from],
            )?;
            if changed > 0 {
                moved.push(id.clone());
                // The user's message reaches the agent: the session's last exchange.
                transaction.execute(
                    "UPDATE agents SET exchanged_at = ?2 WHERE id = ?1 \
                     AND EXISTS (SELECT 1 FROM deliveries WHERE id = ?3 AND kind = 'user')",
                    params![agent, now, id],
                )?;
            }
        }
        let event = if moved.is_empty() {
            None
        } else {
            Some(append_agent_event(
                &transaction,
                agent,
                "delivery.sent",
                json!({"agent": agent, "deliveries": moved, "how": how}),
            )?)
        };
        transaction.commit()?;
        Ok((moved, event))
    }

    /// Takes back a message the user wrote to the agent, if it still waits: its state becomes
    /// `withdrawn`, with a `delivery.withdrawn` event. Checked and written in one transaction, so
    /// a delivery a prompt took first is left as it is and `None` comes back.
    pub fn withdraw(&mut self, agent: &str, id: &str) -> Result<(Option<Delivery>, Option<Event>)> {
        self.withdraw_of(agent, id, "user")
    }

    /// The same, of a queued delivery of `kind`: a reminder whose request was answered meanwhile.
    pub fn withdraw_of(
        &mut self,
        agent: &str,
        id: &str,
        kind: &str,
    ) -> Result<(Option<Delivery>, Option<Event>)> {
        let transaction = self.connection.transaction()?;
        let changed = transaction.execute(
            "UPDATE deliveries SET state = 'withdrawn' \
             WHERE id = ?1 AND agent = ?2 AND kind = ?3 AND state = 'queued'",
            params![id, agent, kind],
        )?;
        if changed == 0 {
            return Ok((None, None));
        }
        let delivery = transaction
            .prepare_cached(&format!(
                "SELECT {DELIVERY_COLUMNS} FROM deliveries WHERE id = ?1"
            ))?
            .query_row(params![id], delivery_row)?;
        let event = append_agent_event(
            &transaction,
            agent,
            "delivery.withdrawn",
            json!({"agent": agent, "deliveries": [id]}),
        )?;
        transaction.commit()?;
        Ok((Some(delivery), Some(event)))
    }

    /// Makes a message the user wrote a redirect, if it still waits: the agent's turn is
    /// cancelled and this message is its next prompt, alone. Whether it still waited.
    pub fn redirect(&self, agent: &str, id: &str) -> Result<bool> {
        Ok(self.connection.execute(
            "UPDATE deliveries SET urgency = ?3 \
             WHERE id = ?1 AND agent = ?2 AND kind = 'user' AND state = 'queued'",
            params![id, agent, crate::approval::REDIRECT],
        )? > 0)
    }

    /// Stores a subscription, in place of the agent's own on the same target.
    pub fn subscribe(&mut self, subscription: &Subscription) -> Result<()> {
        let transaction = self.connection.transaction()?;
        let target = serde_json::to_string(&subscription.target)?;
        transaction.execute(
            "DELETE FROM subscriptions WHERE agent = ?1 AND source = ?2 AND target = ?3",
            params![subscription.agent, subscription.source, target],
        )?;
        transaction.execute(
            "INSERT INTO subscriptions (id, agent, source, target, events, from_whom, seen, \
             created_at, expires_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
            params![
                subscription.id,
                subscription.agent,
                subscription.source,
                target,
                serde_json::to_string(&subscription.events)?,
                subscription.from,
                serde_json::to_string(&subscription.seen)?,
                subscription.created_at,
                subscription.expires_at
            ],
        )?;
        transaction.commit()?;
        Ok(())
    }

    /// Every subscription, the oldest first.
    pub fn subscriptions(&self) -> Result<Vec<Subscription>> {
        let mut statement = self.connection.prepare_cached(
            "SELECT id, agent, source, target, events, from_whom, seen, created_at, expires_at \
             FROM subscriptions ORDER BY created_at, rowid",
        )?;
        let rows = statement.query_map([], subscription_row)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Writes what the source of a subscription last saw of its target; whether it was still
    /// there: one ended meanwhile is not written back.
    pub fn set_seen(&self, id: &str, seen: &serde_json::Value) -> Result<bool> {
        Ok(self.connection.execute(
            "UPDATE subscriptions SET seen = ?2 WHERE id = ?1",
            params![id, serde_json::to_string(seen)?],
        )? > 0)
    }

    /// Removes a subscription; whether it was there.
    pub fn unsubscribe(&self, id: &str) -> Result<bool> {
        Ok(self
            .connection
            .execute("DELETE FROM subscriptions WHERE id = ?1", params![id])?
            > 0)
    }

    /// The user lets `writer` write to `session`, with the request it was asked in, and its
    /// `leave.granted` event; `None` when it was given already or either session has ended.
    pub fn grant_leave(
        &mut self,
        writer: &str,
        session: &str,
        request: u64,
    ) -> Result<(Option<Leave>, Option<Event>)> {
        let transaction = self.connection.transaction()?;
        let leave = Leave {
            writer: writer.to_owned(),
            session: session.to_owned(),
            request,
            granted_at: now_ms(),
        };
        // Checked in the same write as `change_agent`'s DELETE, so a session ended between the
        // approval and here never keeps a leave a resume would find.
        let added = transaction.execute(
            "INSERT OR IGNORE INTO session_leaves (writer, session, request, granted_at) \
             SELECT ?1, ?2, ?3, ?4 WHERE (SELECT count(*) FROM agents \
             WHERE id IN (?1, ?2) AND state NOT IN ('ended', 'failed')) = 2",
            params![writer, session, request, leave.granted_at],
        )?;
        if added == 0 {
            return Ok((None, None));
        }
        let event = append_event(&transaction, "leave.granted", leave.to_json())?;
        transaction.commit()?;
        Ok((Some(leave), Some(event)))
    }

    /// Keeps the agent of another machine that calls a session of this one, stood in for by
    /// `agent` (its id `<caller>@<machine's key>`, never one of this machine's): made the first
    /// time, its title, project, mode and machine's name brought up to date after. No event: it
    /// is shown nowhere but on the requests and in the leaves it makes. `None` when it is new and
    /// `most` of that machine's are kept already.
    pub fn keep_stand_in(&mut self, agent: &Agent, most: usize) -> Result<Option<Agent>> {
        if self.agent(&agent.id)?.is_none() {
            if !self.stand_in_fits(&agent.id, most)? {
                return Ok(None);
            }
            self.create_agent(agent, ("agent.stood_in", serde_json::json!({})))?;
        } else {
            self.connection.execute(
                "UPDATE agents SET title = ?2, project = ?3, gate_mode = ?4, brief = ?5, \
                 updated_at = ?6, tools = ?7 WHERE id = ?1",
                params![
                    agent.id,
                    agent.title,
                    agent.project,
                    agent.gate_mode.as_str(),
                    agent.brief,
                    now_ms(),
                    serde_json::to_string(&agent.tools)?,
                ],
            )?;
        }
        Ok(Some(
            self.agent(&agent.id)?.unwrap_or_else(|| agent.clone()),
        ))
    }

    /// Whether the stand-in `id` may count in the cap `most` of its machine, as it does once it
    /// leads a session: its machine's other stand-ins that count leave it room.
    pub fn stand_in_fits(&self, id: &str, most: usize) -> Result<bool> {
        Ok(self.counted_stand_ins(id)? < most as i64)
    }

    /// How many of the stand-ins of the machine of `id` count in its cap, `id` itself not counted.
    /// The pilot of sessions that all ended is kept for them only, never forgotten while they
    /// are: it launches nothing more, and counts no more.
    fn counted_stand_ins(&self, id: &str) -> Result<i64> {
        let machine = id.split_once('@').map_or("", |(_, machine)| machine);
        Ok(self.connection.query_row(
            "SELECT count(*) FROM agents AS s WHERE instr(s.id, '@') > 0 \
             AND substr(s.id, instr(s.id, '@') + 1) = ?1 AND s.id != ?2 \
             AND NOT (EXISTS (SELECT 1 FROM agents WHERE launched_by = s.id \
             OR detached_from = s.id OR parent = s.id) AND NOT EXISTS (SELECT 1 FROM agents \
             WHERE (launched_by = s.id OR detached_from = s.id OR parent = s.id) \
             AND state NOT IN ('ended', 'failed')))",
            params![machine, id],
            |row| row.get(0),
        )?)
    }

    /// Forgets the callers of other machines stood in for here ([`Store::keep_stand_in`]) of a
    /// machine whose key is none of `machines` (it left the members), or idle since before
    /// `idle_before`, with their leaves and requests; and the answers awaited from such a
    /// machine, or since before `idle_before` (never sent). No `machines` is a member list that
    /// was never read: no machine left by it. How many callers went.
    pub fn forget_stand_ins(
        &mut self,
        machines: Option<&[String]>,
        idle_before: u64,
    ) -> Result<usize> {
        let left =
            |machine: &str| machines.is_some_and(|kept| !kept.iter().any(|key| key == machine));
        let transaction = self.connection.transaction()?;
        let stand_ins: Vec<(String, u64)> = {
            let mut statement = transaction
                .prepare("SELECT id, updated_at FROM agents WHERE instr(id, '@') > 0")?;
            let rows = statement.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?;
            rows.collect::<std::result::Result<_, _>>()?
        };
        let mut forgotten = 0;
        for (id, at) in stand_ins {
            let machine = id.split_once('@').map_or("", |(_, machine)| machine);
            // One that leads a session here, or led it before it was detached, or is the parent of
            // a child here, is kept with it.
            if at < idle_before || left(machine) {
                forgotten += transaction.execute(
                    "DELETE FROM agents WHERE id = ?1 AND NOT EXISTS (SELECT 1 FROM agents \
                     WHERE launched_by = ?1 OR detached_from = ?1 OR parent = ?1)",
                    params![id],
                )?;
            }
        }
        let awaited: Vec<(String, i64, u64)> = {
            let mut statement =
                transaction.prepare("SELECT machine, request, at FROM awaited_answers")?;
            let rows =
                statement.query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?;
            rows.collect::<std::result::Result<_, _>>()?
        };
        for (machine, request, at) in awaited {
            if at < idle_before || left(&machine) {
                transaction.execute(
                    "DELETE FROM awaited_answers WHERE machine = ?1 AND request = ?2",
                    params![machine, request],
                )?;
            }
        }
        transaction.commit()?;
        Ok(forgotten)
    }

    /// Records that `agent` of this machine waits for the answer of request `request` of the
    /// machine of key `machine`: that answer alone is taken from it.
    pub fn await_answer(&mut self, machine: &str, request: u64, agent: &str) -> Result<()> {
        self.connection.execute(
            "INSERT OR REPLACE INTO awaited_answers (machine, request, agent, at) \
             VALUES (?1, ?2, ?3, ?4)",
            params![machine, request as i64, agent, now_ms() as i64],
        )?;
        Ok(())
    }

    /// Whether `agent` waits for the answer of request `request` of the machine of key `machine`.
    pub fn awaits(&self, machine: &str, request: u64, agent: &str) -> Result<bool> {
        Ok(self.connection.query_row(
            "SELECT EXISTS (SELECT 1 FROM awaited_answers \
             WHERE machine = ?1 AND request = ?2 AND agent = ?3)",
            params![machine, request as i64, agent],
            |row| row.get(0),
        )?)
    }

    /// The answers `agent` waits for from other machines: the key of each machine, and the number
    /// of the request it holds, the oldest first.
    pub fn awaited_of(&self, agent: &str) -> Result<Vec<(String, u64)>> {
        let mut statement = self.connection.prepare_cached(
            "SELECT machine, request FROM awaited_answers WHERE agent = ?1 ORDER BY at, rowid",
        )?;
        let rows = statement.query_map(params![agent], |row| {
            Ok((row.get(0)?, row.get::<_, i64>(1)? as u64))
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Records that the call `id` of `caller`, an agent of another machine stood in for here, is
    /// played now: `None` when it is new, otherwise what it was answered, if it was.
    pub fn serve_call(&mut self, caller: &str, id: &str) -> Result<Option<Option<String>>> {
        let transaction = self.connection.transaction()?;
        let known = transaction
            .query_row(
                "SELECT answer FROM served_calls WHERE caller = ?1 AND id = ?2",
                params![caller, id],
                |row| row.get(0),
            )
            .optional()?;
        if known.is_none() {
            transaction.execute(
                "INSERT INTO served_calls (caller, id, at) VALUES (?1, ?2, ?3)",
                params![caller, id, now_ms() as i64],
            )?;
        }
        transaction.commit()?;
        Ok(known)
    }

    /// What [`Store::serve_call`] knows of a call, which it records nothing of.
    pub fn call_served(&self, caller: &str, id: &str) -> Result<Option<Option<String>>> {
        Ok(self
            .connection
            .query_row(
                "SELECT answer FROM served_calls WHERE caller = ?1 AND id = ?2",
                params![caller, id],
                |row| row.get(0),
            )
            .optional()?)
    }

    /// What a call its machine asks about was answered, `None` when this daemon stopped before it
    /// was. One that never came is answered `{"never": true}` from now on, and is not played should
    /// it come.
    pub fn call_state(&mut self, caller: &str, id: &str) -> Result<Option<String>> {
        self.connection.execute(
            "INSERT OR IGNORE INTO served_calls (caller, id, answer, at) \
             VALUES (?1, ?2, '{\"never\":true}', ?3)",
            params![caller, id, now_ms() as i64],
        )?;
        Ok(self.call_served(caller, id)?.flatten())
    }

    /// Keeps `call`, about to be sent to its machine.
    pub fn keep_asked(&mut self, call: &AskedCall) -> Result<()> {
        self.connection.execute(
            "INSERT INTO asked_calls (id, machine, name, agent, tool, reads, at, coded) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            params![
                call.id,
                call.machine,
                call.name,
                call.agent,
                call.tool,
                call.reads,
                call.at as i64,
                call.coded
            ],
        )?;
        Ok(())
    }

    /// The calls whose answer was not handed yet, to the machine of key `machine` or to all.
    pub fn asked_calls(&self, machine: Option<&str>) -> Result<Vec<AskedCall>> {
        let mut statement = self.connection.prepare_cached(
            "SELECT id, machine, name, agent, tool, reads, at, coded FROM asked_calls \
             WHERE ?1 IS NULL OR machine = ?1 ORDER BY at, rowid",
        )?;
        let rows = statement.query_map(params![machine], |row| {
            Ok(AskedCall {
                id: row.get(0)?,
                machine: row.get(1)?,
                name: row.get(2)?,
                agent: row.get(3)?,
                tool: row.get(4)?,
                reads: row.get(5)?,
                at: row.get(6)?,
                coded: row.get(7)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Whether the call `id` still waits for its answer to be handed.
    pub fn asked_call(&self, id: &str) -> Result<bool> {
        Ok(self.connection.query_row(
            "SELECT EXISTS (SELECT 1 FROM asked_calls WHERE id = ?1)",
            params![id],
            |row| row.get(0),
        )?)
    }

    pub fn forget_asked(&mut self, id: &str) -> Result<()> {
        self.connection
            .execute("DELETE FROM asked_calls WHERE id = ?1", params![id])?;
        Ok(())
    }

    /// Says the result `id` is that of the call request `request` held.
    pub fn result_for(&self, id: &str, request: u64) -> Result<()> {
        self.connection.execute(
            "UPDATE tool_results SET request = ?2 WHERE id = ?1",
            params![id, request as i64],
        )?;
        Ok(())
    }

    /// The cut result of the call of `agent` request `request` held, if it was cut.
    pub fn result_of_request(&self, request: u64, agent: &str) -> Result<Option<String>> {
        Ok(self
            .connection
            .query_row(
                "SELECT id FROM tool_results WHERE request = ?1 AND agent = ?2",
                params![request as i64, agent],
                |row| row.get(0),
            )
            .optional()?)
    }

    /// Keeps what a call was answered ([`Store::serve_call`]), recorded now when it was not; `None`
    /// for one that was not played after all, forgotten.
    pub fn served_call(&mut self, caller: &str, id: &str, answer: Option<&str>) -> Result<()> {
        match answer {
            Some(answer) => self.connection.execute(
                "INSERT INTO served_calls (caller, id, answer, at) VALUES (?1, ?2, ?3, ?4) \
                 ON CONFLICT (caller, id) DO UPDATE SET answer = ?3",
                params![caller, id, answer, now_ms() as i64],
            )?,
            None => self.connection.execute(
                "DELETE FROM served_calls WHERE caller = ?1 AND id = ?2",
                params![caller, id],
            )?,
        };
        Ok(())
    }

    /// Forgets the calls served before `before`.
    pub fn forget_served_calls(&mut self, before: u64) -> Result<()> {
        self.connection.execute(
            "DELETE FROM served_calls WHERE at < ?1",
            params![before as i64],
        )?;
        Ok(())
    }

    /// Whether `agent` waited for the answer of request `request` of the machine of key
    /// `machine`, which it waits for no more.
    pub fn take_awaited(&mut self, machine: &str, request: u64, agent: &str) -> Result<bool> {
        Ok(self.connection.execute(
            "DELETE FROM awaited_answers WHERE machine = ?1 AND request = ?2 AND agent = ?3",
            params![machine, request as i64, agent],
        )? > 0)
    }

    /// Whether the user let `writer` write to `session`.
    pub fn has_leave(&self, writer: &str, session: &str) -> Result<bool> {
        Ok(self
            .connection
            .query_row(
                "SELECT 1 FROM session_leaves WHERE writer = ?1 AND session = ?2",
                params![writer, session],
                |_| Ok(()),
            )
            .optional()?
            .is_some())
    }

    /// The user lifts `rule` for the session `agent`, for what `scope` covers, with the request
    /// it was asked in, and its `exception.granted` event; `None` when the session has ended. One
    /// the session held for that rule is replaced: the card of the ask said so.
    pub fn grant_exception(
        &mut self,
        agent: &str,
        rule: &str,
        why: &str,
        request: u64,
        scope: &Scope,
    ) -> Result<(Option<Exception>, Option<Event>)> {
        let transaction = self.connection.transaction()?;
        let exception = Exception {
            agent: agent.to_owned(),
            rule: rule.to_owned(),
            why: why.to_owned(),
            request,
            granted_at: now_ms(),
            scope: scope.clone(),
        };
        // Checked in the same write as `change_agent`'s DELETE, so a session ended between the
        // approval and here never keeps an exception a resume would find.
        let added = transaction.execute(
            "INSERT OR REPLACE INTO session_exceptions \
             (agent, rule, why, request, granted_at, repository, branch, pull, head, blocks) \
             SELECT ?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10 WHERE EXISTS (SELECT 1 FROM agents \
             WHERE id = ?1 AND state NOT IN ('ended', 'failed'))",
            params![
                agent,
                rule,
                why,
                request,
                exception.granted_at,
                scope.repository,
                scope.branch,
                scope.pull,
                scope.head,
                scope.blocks
            ],
        )?;
        if added == 0 {
            return Ok((None, None));
        }
        let event = append_agent_event(
            &transaction,
            agent,
            "exception.granted",
            exception.to_json(),
        )?;
        transaction.commit()?;
        Ok((Some(exception), Some(event)))
    }

    /// The exception of `rule` the session `agent` holds, if it holds one.
    pub fn exception(&self, agent: &str, rule: &str) -> Result<Option<Exception>> {
        Ok(self
            .exceptions_of(agent)?
            .into_iter()
            .find(|exception| exception.rule == rule))
    }

    /// The exceptions the session `agent` holds, oldest first.
    pub fn exceptions_of(&self, agent: &str) -> Result<Vec<Exception>> {
        let mut statement = self.connection.prepare_cached(
            "SELECT rule, why, request, granted_at, repository, branch, pull, head, blocks \
             FROM session_exceptions WHERE agent = ?1 ORDER BY granted_at, rowid",
        )?;
        let rows = statement.query_map(params![agent], |row| exception_row(agent, row))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// The user takes the exception back, with its `exception.withdrawn` event; `None` when there
    /// was none.
    pub fn withdraw_exception(
        &mut self,
        agent: &str,
        rule: &str,
    ) -> Result<(Option<Exception>, Option<Event>)> {
        let transaction = self.connection.transaction()?;
        let exception = transaction
            .query_row(
                "DELETE FROM session_exceptions WHERE agent = ?1 AND rule = ?2 \
                 RETURNING rule, why, request, granted_at, repository, branch, pull, head, blocks",
                params![agent, rule],
                |row| exception_row(agent, row),
            )
            .optional()?;
        let Some(exception) = exception else {
            return Ok((None, None));
        };
        let event = append_agent_event(
            &transaction,
            agent,
            "exception.withdrawn",
            exception.to_json(),
        )?;
        transaction.commit()?;
        Ok((Some(exception), Some(event)))
    }

    /// The leaves that name `agent`, as the writer or as the session written to, oldest first.
    pub fn leaves_of(&self, agent: &str) -> Result<Vec<Leave>> {
        let mut statement = self.connection.prepare_cached(
            "SELECT writer, session, request, granted_at FROM session_leaves \
             WHERE writer = ?1 OR session = ?1 ORDER BY granted_at, rowid",
        )?;
        let rows = statement.query_map(params![agent], |row| {
            Ok(Leave {
                writer: row.get(0)?,
                session: row.get(1)?,
                request: row.get(2)?,
                granted_at: row.get(3)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Changes the wait of `agent`, `None` for none, in one write, and its `agent.quota` event when
    /// what is said of it changed (`why`, once it no longer waits): the wait after it.
    pub fn change_quota_wait(
        &mut self,
        agent: &str,
        why: &str,
        change: impl FnOnce(Option<QuotaWait>) -> Option<QuotaWait>,
    ) -> Result<(Option<QuotaWait>, Option<Event>)> {
        let transaction = self.connection.transaction()?;
        let before = quota_wait_in(&transaction, agent)?;
        let after = change(before.clone());
        if after == before {
            return Ok((after, None));
        }
        match &after {
            Some(wait) => transaction.execute(
                "INSERT INTO quota_waits (agent, reset_at, resume, limited_at, stopped, going, \
                 tries, again_at, held) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9) \
                 ON CONFLICT (agent) DO UPDATE SET reset_at = ?2, resume = ?3, limited_at = ?4, \
                 stopped = ?5, going = ?6, tries = ?7, again_at = ?8, held = ?9",
                params![
                    agent,
                    wait.reset_at,
                    wait.resume,
                    wait.limited_at,
                    wait.stopped,
                    wait.going,
                    wait.tries,
                    wait.again_at,
                    wait.held.as_ref().map(|held| json!(held).to_string())
                ],
            )?,
            None => {
                transaction.execute("DELETE FROM quota_waits WHERE agent = ?1", params![agent])?
            }
        };
        let said = |wait: &Option<QuotaWait>| {
            wait.as_ref()
                .filter(|wait| wait.waits())
                .map(QuotaWait::to_json)
        };
        let event = match (said(&before), said(&after)) {
            (before, after) if before == after => None,
            (_, Some(data)) => Some(data),
            (_, None) => Some(json!({"agent": agent, "limited": false, "why": why})),
        }
        // Its conversation keeps the moment.
        .map(|data| append_agent_event(&transaction, agent, "agent.quota", data))
        .transpose()?;
        transaction.commit()?;
        Ok((after, event))
    }

    /// The session's wait for its quota's reset, if it waits.
    pub fn quota_wait(&self, agent: &str) -> Result<Option<QuotaWait>> {
        quota_wait_in(&self.connection, agent)
    }

    /// Every wait for a usage limit, the first stopped first.
    pub fn quota_waits(&self) -> Result<Vec<QuotaWait>> {
        let mut statement = self.connection.prepare_cached(
            "SELECT agent, reset_at, resume, limited_at, stopped, going, tries, again_at, held \
             FROM quota_waits ORDER BY rowid",
        )?;
        let rows = statement.query_map([], QuotaWait::of_row)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// `provider` has accounts, the first of them named `first`: what a build from before it had any
    /// kept of it with no account's name was the first one's.
    pub fn name_first_account(&self, provider: &str, first: &str) -> Result<()> {
        self.connection.execute(
            "UPDATE OR REPLACE quota_limits SET account = ?2 WHERE provider = ?1 AND account = ''",
            params![provider, first],
        )?;
        self.connection.execute(
            "UPDATE agents SET next_account = ?2 WHERE next_account = '' \
             AND coalesce(next_provider, provider) = ?1",
            params![provider, first],
        )?;
        Ok(())
    }

    /// The names the accounts of `provider` are shown by, by the account's own; those shown by their
    /// own are left out.
    pub fn shown_accounts(&self, provider: &str) -> Result<BTreeMap<String, String>> {
        let mut statement = self.connection.prepare_cached(
            "SELECT account, shown FROM provider_accounts \
             WHERE provider = ?1 AND shown IS NOT NULL",
        )?;
        let rows = statement.query_map([provider], |row| Ok((row.get(0)?, row.get(1)?)))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Has `provider`'s `account` shown by the name `shown`, by its own with none.
    pub fn show_account(&self, provider: &str, account: &str, shown: Option<&str>) -> Result<()> {
        self.connection.execute(
            "INSERT INTO provider_accounts (provider, account, shown) VALUES (?1, ?2, ?3) \
             ON CONFLICT (provider, account) DO UPDATE SET shown = ?3",
            params![provider, account, shown],
        )?;
        Ok(())
    }

    /// The windows of the usage limits last said of each account, and when: the provider, the account,
    /// the windows, the instant.
    pub fn account_limits(&self) -> Result<Vec<(String, String, Value, u64)>> {
        let mut statement = self.connection.prepare(
            "SELECT provider, account, limits, limits_at FROM provider_accounts \
             WHERE limits IS NOT NULL AND limits_at IS NOT NULL",
        )?;
        let rows = statement.query_map([], |row| {
            let limits: String = row.get(2)?;
            let limits = serde_json::from_str(&limits).unwrap_or_default();
            Ok((row.get(0)?, row.get(1)?, limits, row.get(3)?))
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Keeps the windows `said` of `provider`'s `account` and when, in place of those before; `None`
    /// forgets them.
    pub fn set_account_limits(
        &self,
        provider: &str,
        account: &str,
        said: Option<(&Value, u64)>,
    ) -> Result<()> {
        let limits = said.map(|(limits, _)| limits.to_string());
        let at = said.map(|(_, at)| at);
        self.connection.execute(
            "INSERT INTO provider_accounts (provider, account, limits, limits_at) \
             VALUES (?1, ?2, ?3, ?4) \
             ON CONFLICT (provider, account) DO UPDATE SET limits = ?3, limits_at = ?4",
            params![provider, account, limits, at],
        )?;
        Ok(())
    }

    /// `provider`'s `account` is gone: nothing kept of it is another's of its name.
    pub fn forget_account(&self, provider: &str, account: &str) -> Result<()> {
        self.connection.execute(
            "DELETE FROM provider_accounts WHERE provider = ?1 AND account = ?2",
            params![provider, account],
        )?;
        Ok(())
    }

    /// The usage limits reached, those over a moment ago included.
    pub fn quota_limits(&self) -> Result<Vec<QuotaLimit>> {
        quota_limits_in(&self.connection)
    }

    /// Changes the limit of `provider`'s `account` and `model`, `None` for none, in one write: its
    /// event `provider.limited` (`said`, with its `since`) when it is reached or its reset is
    /// another, `provider.limit_over` (`why`) when it is over.
    pub fn change_quota_limit(
        &mut self,
        (provider, account, model): (&str, &str, &str),
        said: Value,
        why: &str,
        change: impl FnOnce(Option<QuotaLimit>) -> Option<QuotaLimit>,
    ) -> Result<(Option<QuotaLimit>, Option<Event>)> {
        let transaction = self.connection.transaction()?;
        let before = quota_limits_in(&transaction)?.into_iter().find(|limit| {
            limit.provider == provider && limit.account == account && limit.model == model
        });
        let after = change(before.clone());
        if after == before {
            return Ok((after, None));
        }
        match &after {
            Some(limit) => transaction.execute(
                "INSERT OR REPLACE INTO quota_limits (provider, account, model, reset_at, since, \
                 seq, windows, tries, try_at, over_at, passed_at) \
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
                params![
                    provider,
                    account,
                    model,
                    limit.reset_at,
                    limit.since,
                    limit.seq,
                    limit.windows.to_string(),
                    limit.tries,
                    limit.try_at,
                    limit.over_at,
                    limit.passed_at
                ],
            )?,
            None => transaction.execute(
                "DELETE FROM quota_limits WHERE provider = ?1 AND account = ?2 AND model = ?3",
                params![provider, account, model],
            )?,
        };
        let open = |limit: &Option<QuotaLimit>| {
            limit
                .as_ref()
                .filter(|limit| limit.over_at.is_none())
                .map(|limit| (limit.since, limit.reset_at))
        };
        let event = match (open(&before), open(&after)) {
            (before, after) if before == after => None,
            (_, Some((since, _))) => {
                let mut data = said;
                data["since"] = since.into();
                Some(("provider.limited", data))
            }
            (Some((since, _)), None) => Some((
                "provider.limit_over",
                json!({"provider": provider, "account": account, "model": model,
                    "since": since, "why": why}),
            )),
            (None, None) => None,
        }
        .map(|(name, data)| append_event(&transaction, name, data))
        .transpose()?;
        transaction.commit()?;
        Ok((after, event))
    }

    /// The keys of Flottille's features, by feature.
    pub fn feature_keys(&self) -> Result<Vec<crate::vault::FeatureKey>> {
        let mut statement = self.connection.prepare_cached(
            "SELECT feature, account, updated_at, refused, moved_from, made_from, left \
             FROM feature_keys ORDER BY feature",
        )?;
        let rows = statement.query_map([], |row| {
            Ok(crate::vault::FeatureKey {
                feature: row.get(0)?,
                account: row.get(1)?,
                updated_at: row.get(2)?,
                refused: row.get::<_, i64>(3)? != 0,
                moved_from: row.get(4)?,
                made_from: row.get(5)?,
                left: uses_read(row.get(6)?),
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Keeps `key`, in place of the one of its feature, with its `key.changed` event: the
    /// feature, never a secret.
    pub fn put_feature_key(&mut self, key: &crate::vault::FeatureKey) -> Result<((), Event)> {
        let transaction = self.connection.transaction()?;
        transaction.execute(
            "INSERT INTO feature_keys \
             (feature, account, updated_at, refused, moved_from, made_from, left) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7) ON CONFLICT (feature) DO UPDATE SET \
             account = ?2, updated_at = ?3, refused = ?4, moved_from = ?5, made_from = ?6, \
             left = ?7",
            params![
                key.feature,
                key.account,
                key.updated_at,
                i64::from(key.refused),
                key.moved_from,
                key.made_from,
                uses_kept(&key.left)
            ],
        )?;
        let event = append_event(&transaction, "key.changed", json!({"feature": key.feature}))?;
        transaction.commit()?;
        Ok(((), event))
    }

    /// The features the upgrade to feature keys is done for (#1808).
    pub fn features_upgraded(&self) -> Result<Vec<String>> {
        let mut statement = self
            .connection
            .prepare_cached("SELECT feature FROM features_upgraded")?;
        let rows = statement.query_map([], |row| row.get(0))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// The upgrade is done for `feature`.
    pub fn feature_upgraded(&mut self, feature: &str) -> Result<((), Option<Event>)> {
        self.connection.execute(
            "INSERT OR IGNORE INTO features_upgraded (feature) VALUES (?1)",
            params![feature],
        )?;
        Ok(((), None))
    }

    /// Forgets the key of `feature`, with its `key.changed` event; `None` when there was none.
    pub fn remove_feature_key(&mut self, feature: &str) -> Result<(bool, Option<Event>)> {
        let transaction = self.connection.transaction()?;
        let removed = transaction.execute(
            "DELETE FROM feature_keys WHERE feature = ?1",
            params![feature],
        )?;
        if removed == 0 {
            return Ok((false, None));
        }
        let event = append_event(
            &transaction,
            "key.changed",
            json!({"feature": feature, "removed": true}),
        )?;
        transaction.commit()?;
        Ok((true, Some(event)))
    }

    /// The vault's entries, by name.
    pub fn vault_entries(&self) -> Result<Vec<crate::vault::Entry>> {
        let mut statement = self.connection.prepare_cached(
            "SELECT name, description, url, username, project, updated_at, bound, shared_from, \
             entry_group FROM vault_entries ORDER BY name",
        )?;
        let rows = statement.query_map([], |row| {
            Ok(crate::vault::Entry {
                name: row.get(0)?,
                description: row.get(1)?,
                urls: uses_read(row.get(2)?),
                username: row.get(3)?,
                project: row.get(4)?,
                updated_at: row.get(5)?,
                bound: uses_read(row.get(6)?),
                shared_from: row.get(7)?,
                group: row.get(8)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Keeps `entry`, in place of the one of its name, with its `vault.changed` event: its
    /// metadata, never a secret.
    pub fn put_vault_entry(&mut self, entry: &crate::vault::Entry) -> Result<((), Event)> {
        let transaction = self.connection.transaction()?;
        write_vault_entry(&transaction, entry)?;
        let event = append_event(
            &transaction,
            "vault.changed",
            json!({"name": entry.name, "project": entry.project, "for": entry.bound.first(),
                "uses": entry.bound}),
        )?;
        transaction.commit()?;
        Ok(((), event))
    }

    /// Forgets the entry `name`, with its `vault.changed` event; `None` when there was none.
    pub fn remove_vault_entry(
        &mut self,
        name: &str,
    ) -> Result<(Option<crate::vault::Entry>, Option<Event>)> {
        let transaction = self.connection.transaction()?;
        let removed = transaction
            .query_row(
                "DELETE FROM vault_entries WHERE name = ?1 \
                 RETURNING description, url, username, project, updated_at, bound, shared_from, \
                 entry_group",
                params![name],
                |row| {
                    Ok(crate::vault::Entry {
                        name: name.to_owned(),
                        description: row.get(0)?,
                        urls: uses_read(row.get(1)?),
                        username: row.get(2)?,
                        project: row.get(3)?,
                        updated_at: row.get(4)?,
                        bound: uses_read(row.get(5)?),
                        shared_from: row.get(6)?,
                        group: row.get(7)?,
                    })
                },
            )
            .optional()?;
        let Some(removed) = removed else {
            return Ok((None, None));
        };
        let event = append_event(
            &transaction,
            "vault.changed",
            json!({"name": name, "project": removed.project, "removed": true}),
        )?;
        transaction.commit()?;
        Ok((Some(removed), Some(event)))
    }

    /// Keeps `entry` and forgets the entry `gone` in one write, with one `vault.changed` event: a
    /// rename (`gone` its old name) or a merge (`gone` the entry folded into it) is whole or not
    /// at all (#1935).
    pub fn replace_vault_entry(
        &mut self,
        gone: &str,
        entry: &crate::vault::Entry,
    ) -> Result<((), Event)> {
        let transaction = self.connection.transaction()?;
        transaction.execute("DELETE FROM vault_entries WHERE name = ?1", params![gone])?;
        write_vault_entry(&transaction, entry)?;
        let event = append_event(
            &transaction,
            "vault.changed",
            json!({"name": entry.name, "project": entry.project, "for": entry.bound.first(),
                "uses": entry.bound, "gone": gone}),
        )?;
        transaction.commit()?;
        Ok(((), event))
    }

    /// The draft of the composer `key` (`session:<agent>`, `project:<name>`): its text, the
    /// names of its pictures' files and its quotes; `None` when it holds none.
    pub fn draft(&self, key: &str) -> Result<Option<KeptDraft>> {
        let found = self
            .connection
            .query_row(
                "SELECT text, pictures, quotes FROM drafts WHERE key = ?1",
                params![key],
                |row| {
                    Ok((
                        row.get::<_, String>(0)?,
                        row.get::<_, String>(1)?,
                        row.get::<_, String>(2)?,
                    ))
                },
            )
            .optional()?;
        found
            .map(|(text, pictures, quotes)| {
                Ok(KeptDraft {
                    text,
                    pictures: serde_json::from_str(&pictures)?,
                    quotes: serde_json::from_str(&quotes).unwrap_or_default(),
                })
            })
            .transpose()
    }

    /// Keeps `text` as the draft of `key`, with the files of `pictures` and its `quotes` (the ones
    /// it has when none are given), in place of the draft it had: read and written in one
    /// transaction, so that a second window's write cannot slip between them. Text, pictures and
    /// quotes that are nothing forget the draft. What comes back is whether a draft is kept, and
    /// the names of the pictures the one it had held and this one does not, which the caller
    /// removes once the transaction is over. No event: a draft is the user's own words.
    pub fn set_draft(
        &mut self,
        key: &str,
        text: &str,
        pictures: Option<&[String]>,
        quotes: Option<&[crate::quote::Quote]>,
    ) -> Result<(bool, Vec<String>)> {
        let transaction = self.connection.transaction()?;
        let before: Option<(String, String)> = transaction
            .query_row(
                "SELECT pictures, quotes FROM drafts WHERE key = ?1",
                params![key],
                |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)),
            )
            .optional()?;
        let (before, quotes_before): (Vec<String>, Vec<crate::quote::Quote>) = match before {
            Some((names, quotes)) => (
                serde_json::from_str(&names)?,
                serde_json::from_str(&quotes).unwrap_or_default(),
            ),
            None => (Vec::new(), Vec::new()),
        };
        let names = pictures.map_or_else(|| before.clone(), <[String]>::to_vec);
        let quotes = quotes.map_or(quotes_before, <[crate::quote::Quote]>::to_vec);
        let kept = !(text.trim().is_empty() && names.is_empty() && quotes.is_empty());
        if kept {
            transaction.execute(
                "INSERT INTO drafts (key, text, pictures, quotes, updated_at) \
                 VALUES (?1, ?2, ?3, ?4, ?5) ON CONFLICT (key) DO UPDATE SET text = ?2, \
                 pictures = ?3, quotes = ?4, updated_at = ?5",
                params![
                    key,
                    text,
                    serde_json::to_string(&names)?,
                    serde_json::to_string(&quotes)?,
                    now_ms()
                ],
            )?;
        } else {
            transaction.execute("DELETE FROM drafts WHERE key = ?1", params![key])?;
        }
        transaction.commit()?;
        let gone = before
            .into_iter()
            .filter(|name| !kept || !names.contains(name))
            .collect();
        Ok((kept, gone))
    }

    /// Forgets the draft of `key`: the names of the pictures it had, which the caller removes.
    pub fn forget_draft(&mut self, key: &str) -> Result<Vec<String>> {
        let before = self.draft(key)?.map(|draft| draft.pictures);
        self.connection
            .execute("DELETE FROM drafts WHERE key = ?1", params![key])?;
        Ok(before.unwrap_or_default())
    }

    /// Keeps what travelled, in place of what that repository of that launch was when it
    /// travelled that way with that machine before: a launch whose sending failed is sent again.
    pub fn record_travel(&mut self, travel: &Travel) -> Result<()> {
        self.connection.execute(
            "INSERT OR REPLACE INTO travels (way, machine, launch, repository, project, folder, \
             branch, tip, snapshot, workspace, there, returned, at) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)",
            params![
                travel.way,
                travel.machine,
                travel.launch,
                travel.repository,
                travel.project,
                travel.folder,
                travel.branch,
                travel.tip,
                travel.snapshot,
                travel.workspace,
                travel.there,
                travel.returned,
                travel.at as i64,
            ],
        )?;
        Ok(())
    }

    /// Forgets what travelled `way` for `launch`, with `machine`.
    pub fn forget_travels(&mut self, way: &str, machine: &str, launch: &str) -> Result<()> {
        self.connection.execute(
            "DELETE FROM travels WHERE way = ?1 AND machine = ?2 AND launch = ?3",
            params![way, machine, launch],
        )?;
        Ok(())
    }

    /// What travelled `way` for `launch`, with `machine` or with any, by repository.
    pub fn travels(&self, way: &str, machine: Option<&str>, launch: &str) -> Result<Vec<Travel>> {
        let mut statement = self.connection.prepare_cached(
            "SELECT way, machine, launch, repository, project, folder, branch, tip, snapshot, \
             workspace, there, returned, at FROM travels \
             WHERE way = ?1 AND (?2 IS NULL OR machine = ?2) AND launch = ?3 \
             ORDER BY repository",
        )?;
        let rows = statement.query_map(params![way, machine, launch], |row| {
            Ok(Travel {
                way: row.get(0)?,
                machine: row.get(1)?,
                launch: row.get(2)?,
                repository: row.get(3)?,
                project: row.get(4)?,
                folder: row.get(5)?,
                branch: row.get(6)?,
                tip: row.get(7)?,
                snapshot: row.get(8)?,
                workspace: row.get(9)?,
                there: row.get(10)?,
                returned: row.get(11)?,
                at: row.get::<_, i64>(12)? as u64,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// The workspace made on this machine of what came from `machine` for `launch`, and its
    /// branch, for each of its repositories.
    pub fn set_travel_place(
        &mut self,
        machine: &str,
        launch: &str,
        workspace: &str,
        there: &str,
    ) -> Result<()> {
        self.connection.execute(
            "UPDATE travels SET workspace = ?3, there = ?4 \
             WHERE way = 'in' AND machine = ?1 AND launch = ?2",
            params![machine, launch, workspace, there],
        )?;
        Ok(())
    }

    /// The last commit of a repository of `launch` that came back, or was sent back.
    pub fn set_travel_returned(
        &mut self,
        way: &str,
        machine: &str,
        launch: &str,
        repository: &str,
        commit: &str,
    ) -> Result<()> {
        self.connection.execute(
            "UPDATE travels SET returned = ?5 \
             WHERE way = ?1 AND machine = ?2 AND launch = ?3 AND repository = ?4",
            params![way, machine, launch, repository, commit],
        )?;
        Ok(())
    }

    /// Records a launch, in place of the one of the same name with the same machine; a launch `in`
    /// already recorded keeps its workspace (`place_launch` writes it).
    pub fn record_launch(&mut self, launch: &Launch) -> Result<()> {
        insert_launch(&self.connection, launch)
    }

    /// Records what came of a launch `in` that was recorded: its `state`, `request` and `agent`,
    /// and the workspace `workspace`, as it is in this very write (its name and its id); when
    /// that workspace was removed meanwhile, none, as a later one may take its id. The id
    /// recorded, `None` when the launch is not there (forgotten meanwhile).
    pub fn place_launch(
        &mut self,
        launch: &Launch,
        workspace: Option<i64>,
    ) -> Result<Option<Option<i64>>> {
        Ok(self
            .connection
            .query_row(
                "UPDATE launches SET state = ?4, request = ?5, agent = ?6, \
                 workspace = (SELECT name FROM workspaces WHERE id = ?7), \
                 workspace_id = (SELECT id FROM workspaces WHERE id = ?7) \
                 WHERE way = ?1 AND machine = ?2 AND launch = ?3 RETURNING workspace_id",
                params![
                    launch.way,
                    launch.machine,
                    launch.launch,
                    launch.state,
                    launch.request.map(|n| n as i64),
                    launch.agent,
                    workspace,
                ],
                |row| row.get(0),
            )
            .optional()?)
    }

    /// Settles the launch `launch` of `machine`, held for the user, as `state`: only a launch
    /// still held is settled, so that the user's answer and the end of its agent never overwrite
    /// each other. The id of its workspace, as it is now, when it was; `None` when it was not held.
    pub fn settle_launch(
        &mut self,
        machine: &str,
        launch: &str,
        state: &str,
    ) -> Result<Option<Option<i64>>> {
        Ok(self
            .connection
            .query_row(
                "UPDATE launches SET state = ?3 WHERE way = 'in' AND machine = ?1 AND launch = ?2 \
                 AND state = 'held' RETURNING workspace_id",
                params![machine, launch, state],
                |row| row.get(0),
            )
            .optional()?)
    }

    /// Refuses the launch `launch` of `machine`, which the user allowed (`settle_launch`) but
    /// which cannot start after all: its project's settings could not be laid.
    pub fn refuse_started_launch(&mut self, machine: &str, launch: &str) -> Result<()> {
        self.connection.execute(
            "UPDATE launches SET state = 'refused' WHERE way = 'in' AND machine = ?1 \
             AND launch = ?2 AND state = 'started'",
            params![machine, launch],
        )?;
        Ok(())
    }

    /// Records a new launch `in` from its machine, unless it was asked already or that machine
    /// has `most_waiting` launches waiting for their code, or `most_held` waiting for the user
    /// (when this one is held): counted and recorded in one transaction, so that launches asked at
    /// once never go past them. Why it was not, when it was not.
    pub fn add_launch(
        &mut self,
        launch: &Launch,
        most_waiting: usize,
        most_held: usize,
    ) -> Result<Option<LaunchRefused>> {
        let transaction = self.connection.transaction()?;
        let (known, waiting, held): (i64, i64, i64) = transaction.query_row(
            "SELECT COALESCE(SUM(launch = ?2), 0), \
             COALESCE(SUM(agent IS NULL AND state != 'refused'), 0), \
             COALESCE(SUM(state = 'held'), 0) \
             FROM launches WHERE way = 'in' AND machine = ?1",
            params![launch.machine, launch.launch],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )?;
        let refused = if known > 0 {
            Some(LaunchRefused::Known)
        } else if waiting as usize >= most_waiting {
            Some(LaunchRefused::Waiting)
        } else if launch.state == "held" && held as usize >= most_held {
            Some(LaunchRefused::Held)
        } else {
            None
        };
        if refused.is_none() {
            insert_launch(&transaction, launch)?;
        }
        transaction.commit()?;
        Ok(refused)
    }

    /// The launches `way` with `machine` (any, when `None`) that match `filter`: `launch` the
    /// launch's name, `agent` the agent it started, `request` the user's request.
    pub fn launches(
        &self,
        way: &str,
        machine: Option<&str>,
        filter: LaunchFilter<'_>,
    ) -> Result<Vec<Launch>> {
        let unstopped = matches!(filter, LaunchFilter::Unstopped);
        let caller = match filter {
            LaunchFilter::CalledBy(caller) => Some(caller),
            _ => None,
        };
        let (launch, agent, request, agents, unplaced) = match filter {
            LaunchFilter::All | LaunchFilter::Unstopped | LaunchFilter::CalledBy(_) => {
                (None, None, None, None, None)
            }
            LaunchFilter::Named(launch) => (Some(launch), None, None, None, None),
            LaunchFilter::Agent(agent) => (None, Some(agent), None, None, None),
            LaunchFilter::Agents(agents) => {
                let agents = serde_json::to_string(agents)?;
                (None, None, None, Some(agents), None)
            }
            LaunchFilter::Request(request) => (None, None, Some(request as i64), None, None),
            LaunchFilter::Unplaced(before) => (None, None, None, None, Some(before as i64)),
        };
        let mut statement = self.connection.prepare_cached(
            "SELECT way, machine, launch, caller, kind, project, state, request, agent, \
             workspace, workspace_id, asked, at FROM launches \
             WHERE way = ?1 AND (?2 IS NULL OR machine = ?2) AND (?3 IS NULL OR launch = ?3) \
             AND (?4 IS NULL OR agent = ?4) AND (?5 IS NULL OR request = ?5) \
             AND (?6 IS NULL OR agent IN (SELECT value FROM json_each(?6))) \
             AND (?7 IS NULL OR (agent IS NULL AND at < ?7)) \
             AND (NOT ?8 OR json_type(asked, '$.unstopped') = 'object') \
             AND (?9 IS NULL OR caller = ?9) ORDER BY at, launch",
        )?;
        let rows = statement.query_map(
            params![
                way, machine, launch, agent, request, agents, unplaced, unstopped, caller
            ],
            |row| {
                Ok((
                    Launch {
                        way: row.get(0)?,
                        machine: row.get(1)?,
                        launch: row.get(2)?,
                        caller: row.get(3)?,
                        kind: row.get(4)?,
                        project: row.get(5)?,
                        state: row.get(6)?,
                        request: row.get::<_, Option<i64>>(7)?.map(|n| n as u64),
                        agent: row.get(8)?,
                        workspace: row.get(9)?,
                        workspace_id: row.get(10)?,
                        asked: Value::Null,
                        at: row.get::<_, i64>(12)? as u64,
                    },
                    row.get::<_, String>(11)?,
                ))
            },
        )?;
        rows.map(|row| {
            let (mut launch, asked) = row?;
            launch.asked = serde_json::from_str(&asked)?;
            Ok(launch)
        })
        .collect()
    }

    /// The live children the agents of the machine of key `machine` launched here (`agent` alone,
    /// when given): read from the live agents, never from every launch that machine made.
    pub fn live_children_in(&self, machine: &str, agent: Option<&str>) -> Result<Vec<String>> {
        let mut statement = self.connection.prepare_cached(
            "SELECT a.id FROM agents a CROSS JOIN launches l INDEXED BY launches_by_agent \
             ON l.agent = a.id \
             WHERE a.state NOT IN ('ended', 'failed') AND (?2 IS NULL OR a.id = ?2) \
             AND l.way = 'in' AND l.machine = ?1 AND l.kind = 'child' AND l.state != 'refused' \
             ORDER BY l.at, l.launch",
        )?;
        let rows = statement.query_map(params![machine, agent], |row| row.get::<_, String>(0))?;
        Ok(rows.collect::<std::result::Result<_, _>>()?)
    }

    /// The launches `out` the tree of this machine shows under their pilot, oldest first, each with
    /// the kind and the time of the last delivery it sent its caller here (stored under
    /// `<launch>-…`): those that started a session there, not refused, not handed to the user,
    /// and not ended, unless it ended on a report and the agent that started it lives. In one
    /// read: every launch ever made is never read.
    pub fn launches_shown(&self) -> Result<Vec<(Launch, Option<Heard>)>> {
        self.launches_heard(
            "l.kind != 'handed' AND (l.state != 'ended' OR (h.kind = 'child-report' \
             AND NOT EXISTS (SELECT 1 FROM agents a WHERE a.id = l.caller \
             AND a.state IN ('ended', 'failed'))))",
        )
    }

    /// The children this machine's agents started on others that have not ended, oldest first,
    /// each heard of as [`Store::launches_shown`] says: no delivery is read for any other launch.
    pub fn children_elsewhere(&self) -> Result<Vec<(Launch, Option<Heard>)>> {
        self.launches_heard("l.kind = 'child' AND l.state != 'ended'")
    }

    /// The launches `out` that started an agent there, not refused, that `which` keeps.
    fn launches_heard(&self, which: &str) -> Result<Vec<(Launch, Option<Heard>)>> {
        let mut statement = self.connection.prepare_cached(&format!(
            "SELECT l.way, l.machine, l.launch, l.caller, l.kind, l.project, l.state, l.request, \
             l.agent, l.workspace, l.workspace_id, l.asked, l.at, h.kind, h.created_at \
             FROM launches l LEFT JOIN deliveries h ON h.rowid = (SELECT d.rowid FROM deliveries d \
             WHERE d.agent = l.caller AND substr(d.id, 1, length(l.launch) + 1) = l.launch || '-' \
             ORDER BY d.created_at DESC, d.rowid DESC LIMIT 1) \
             WHERE l.way = 'out' AND l.agent IS NOT NULL AND l.state != 'refused' \
             AND {which} ORDER BY l.at, l.launch",
        ))?;
        let rows = statement.query_map([], |row| {
            Ok((
                Launch {
                    way: row.get(0)?,
                    machine: row.get(1)?,
                    launch: row.get(2)?,
                    caller: row.get(3)?,
                    kind: row.get(4)?,
                    project: row.get(5)?,
                    state: row.get(6)?,
                    request: row.get::<_, Option<i64>>(7)?.map(|n| n as u64),
                    agent: row.get(8)?,
                    workspace: row.get(9)?,
                    workspace_id: row.get(10)?,
                    asked: Value::Null,
                    at: row.get::<_, i64>(12)? as u64,
                },
                row.get::<_, String>(11)?,
                row.get::<_, Option<String>>(13)?
                    .zip(row.get::<_, Option<i64>>(14)?.map(|at| at as u64)),
            ))
        })?;
        rows.map(|row| {
            let (mut launch, asked, heard) = row?;
            launch.asked = serde_json::from_str(&asked)?;
            Ok((launch, heard))
        })
        .collect()
    }

    /// The caller of the launch `launch` on `machine` wrote to its child there at `at`: a question
    /// it had asked by then waits no more.
    pub fn answered_launch(&mut self, machine: &str, launch: &str, at: u64) -> Result<()> {
        self.connection.execute(
            "UPDATE launches SET asked = json_set(asked, '$.answered', ?3) \
             WHERE way = 'out' AND machine = ?1 AND launch = ?2",
            params![machine, launch, at as i64],
        )?;
        Ok(())
    }

    /// What this machine knows of its own launch `launch` to `machine`: `field` is `value` now.
    pub fn note_launch(
        &mut self,
        machine: &str,
        launch: &str,
        field: &str,
        value: &Value,
    ) -> Result<()> {
        self.connection.execute(
            "UPDATE launches SET asked = json_set(asked, '$.' || ?3, json(?4)) \
             WHERE way = 'out' AND machine = ?1 AND launch = ?2",
            params![machine, launch, field, value.to_string()],
        )?;
        Ok(())
    }

    /// The launch `launch` of `machine`, held here, is said otherwise to the user: `fields` of what
    /// it asked are as they are now.
    pub fn reword_launch(
        &mut self,
        machine: &str,
        launch: &str,
        fields: &[(&str, Value)],
    ) -> Result<()> {
        let transaction = self.connection.transaction()?;
        for (field, value) in fields {
            transaction.execute(
                "UPDATE launches SET asked = json_set(asked, '$.' || ?3, json(?4)) \
                 WHERE way = 'in' AND machine = ?1 AND launch = ?2 AND state = 'held'",
                params![machine, launch, field, value.to_string()],
            )?;
        }
        transaction.commit()?;
        Ok(())
    }

    /// The files laid from the vault for the launch `launch` of `machine`, sent here, as they were
    /// just written: never what they hold.
    pub fn note_laid(&mut self, machine: &str, launch: &str, laid: &Value) -> Result<()> {
        self.connection.execute(
            "UPDATE launches SET asked = json_set(asked, '$.laid', json(?3)) \
             WHERE way = 'in' AND machine = ?1 AND launch = ?2",
            params![machine, launch, laid.to_string()],
        )?;
        Ok(())
    }

    /// The led session of the launch `launch` (`way`, with the machine of key `machine`) was
    /// detached by the user: it is theirs, as a session handed over is, and its caller reaches it
    /// no more as the session it started. `asked.detached` tells it from a session handed over at
    /// its launch, which still writes to its launcher as the session it started.
    pub fn hand_launch(&mut self, way: &str, machine: &str, launch: &str) -> Result<()> {
        self.connection.execute(
            "UPDATE launches SET kind = 'handed', asked = json_set(asked, '$.detached', \
             json('true')) WHERE way = ?1 AND machine = ?2 AND launch = ?3 AND kind = 'led'",
            params![way, machine, launch],
        )?;
        Ok(())
    }

    /// The session `id` was launched by a bot that is removed: it records no launcher any more, a
    /// plain session of the user's (`docs/bots.md`, "The sessions it launches").
    pub fn release_session(&mut self, id: &str) -> Result<()> {
        self.connection.execute(
            "UPDATE agents SET launched_by = NULL, led = 0 WHERE id = ?1",
            params![id],
        )?;
        Ok(())
    }

    /// The session `id` records `launched_by` as the agent that started it, `led` by it or not: a
    /// bot takes a session attached to its task, and gives it back (`docs/bots.md`, "Its tasks").
    pub fn set_launcher(&mut self, id: &str, launched_by: Option<&str>, led: bool) -> Result<()> {
        self.connection.execute(
            "UPDATE agents SET launched_by = ?2, led = ?3 WHERE id = ?1",
            params![id, launched_by, led],
        )?;
        Ok(())
    }

    /// The led launch `launch` of `machine` is held while a bot that took its session for a task
    /// leads it (#2127): it leads it no more until `unhold_launch` gives it back.
    pub fn hold_launch(&mut self, machine: &str, launch: &str) -> Result<()> {
        self.connection.execute(
            "UPDATE launches SET kind = 'handed', asked = json_set(asked, '$.held', json('true')) \
             WHERE way = 'in' AND machine = ?1 AND launch = ?2 AND kind = 'led'",
            params![machine, launch],
        )?;
        Ok(())
    }

    /// The launch `launch` of `machine` held by `hold_launch` is held no more: it leads its
    /// session again when `lead`, otherwise it is released as one the user took is.
    pub fn unhold_launch(&mut self, machine: &str, launch: &str, lead: bool) -> Result<()> {
        let set = match lead {
            true => "kind = 'led', asked = json_remove(asked, '$.held')",
            false => {
                "asked = json_set(json_remove(asked, '$.held', '$.asked.bot'), '$.detached', \
                 json('true'))"
            }
        };
        self.connection.execute(
            &format!(
                "UPDATE launches SET {set} WHERE way = 'in' AND machine = ?1 AND launch = ?2 \
                 AND json_extract(asked, '$.held') = 1"
            ),
            params![machine, launch],
        )?;
        Ok(())
    }

    /// The bot of another machine that led the session of the launch `launch` was removed: the
    /// launch no longer leads it nor says a bot, as one the user took is.
    pub fn release_launch(&mut self, machine: &str, launch: &str) -> Result<()> {
        self.connection.execute(
            "UPDATE launches SET kind = 'handed', asked = json_set(json_remove(asked, \
             '$.asked.bot'), '$.detached', json('true')) WHERE way = 'in' AND machine = ?1 AND \
             launch = ?2 AND kind = 'led'",
            params![machine, launch],
        )?;
        Ok(())
    }

    /// Whether the pilot of another machine of the led session of the launch `launch` still
    /// follows it here: `on`, `paused` or `ended`, as that pilot's machine said it.
    pub fn follow_launch(&mut self, machine: &str, launch: &str, following: &str) -> Result<()> {
        self.connection.execute(
            "UPDATE launches SET asked = json_set(asked, '$.following', ?3) WHERE way = 'in' \
             AND machine = ?1 AND launch = ?2",
            params![machine, launch, following],
        )?;
        Ok(())
    }

    /// Ends the launch `out` `launch` to `machine`: the session it started there ended, and counts
    /// in no cap here any more.
    pub fn end_launch(&mut self, machine: &str, launch: &str) -> Result<()> {
        self.connection.execute(
            "UPDATE launches SET state = 'ended' WHERE way = 'out' AND machine = ?1 \
             AND launch = ?2 AND state != 'refused'",
            params![machine, launch],
        )?;
        Ok(())
    }

    /// Settles the launch `out` `launch` to `machine`, held for the user there, as their answer
    /// came: `started` or `refused`. Only a launch not settled yet, still `accepted` when the
    /// answer came before its place was recorded: an answer sent again changes nothing. A launch
    /// started told it is refused ended there: it is `ended`.
    pub fn decide_launch(&mut self, machine: &str, launch: &str, state: &str) -> Result<()> {
        self.connection.execute(
            "UPDATE launches SET state = CASE WHEN state = 'started' THEN 'ended' ELSE ?3 END \
             WHERE way = 'out' AND machine = ?1 AND launch = ?2 \
             AND (state IN ('held', 'accepted') OR (state = 'started' AND ?3 = 'refused'))",
            params![machine, launch, state],
        )?;
        Ok(())
    }

    /// Keeps `list`, the sessions the machine of key `machine` (named `name`) told at `at`, in
    /// place of the one it told before. The projects it told apart (`keep_machine_projects`), and
    /// their pilots and words (`keep_machine_part`), stay.
    pub fn keep_machine_sessions(
        &mut self,
        machine: &str,
        name: &str,
        list: &Value,
        at: u64,
    ) -> Result<()> {
        let transaction = self.connection.transaction()?;
        let mut list = list.clone();
        let before: Option<String> = transaction
            .query_row(
                "SELECT list FROM machine_sessions WHERE machine = ?1",
                params![machine],
                |row| row.get(0),
            )
            .optional()?;
        // What the machine says beside its sessions stays until it says it again: its bots too,
        // which said only when they change would vanish at its next list of sessions (#2105).
        let before = before.and_then(|before| serde_json::from_str::<Value>(&before).ok());
        for part in [
            "projects", "pilots", "routines", "words", "bots", "looks", "cards", "listens",
            "coming", "resting", "takes",
        ] {
            let kept = before.as_ref().and_then(|before| before.get(part).cloned());
            if let (Some(kept), Some(list)) = (kept, list.as_object_mut()) {
                list.entry(part).or_insert(kept);
            }
        }
        transaction.execute(
            "INSERT INTO machine_sessions (machine, name, list, at) VALUES (?1, ?2, ?3, ?4) \
             ON CONFLICT (machine) DO UPDATE SET name = ?2, list = ?3, at = ?4",
            params![machine, name, list.to_string(), at as i64],
        )?;
        transaction.commit()?;
        Ok(())
    }

    /// Keeps `projects`, the projects the machine of key `machine` (named `name`) told at `at`,
    /// beside the sessions it told (none yet when this is the first it says).
    pub fn keep_machine_projects(
        &mut self,
        machine: &str,
        name: &str,
        projects: &Value,
        at: u64,
    ) -> Result<()> {
        self.keep_machine_part(machine, name, "projects", projects, at)
    }

    /// Keeps `value` as the `part` of the list of the machine of key `machine` (named `name`), told
    /// at `at` beside the sessions it told (none yet when this is the first it says): its
    /// `projects`, or the `pilots` of another machine of its led sessions.
    pub fn keep_machine_part(
        &mut self,
        machine: &str,
        name: &str,
        part: &str,
        value: &Value,
        at: u64,
    ) -> Result<()> {
        let transaction = self.connection.transaction()?;
        let before: Option<String> = transaction
            .query_row(
                "SELECT list FROM machine_sessions WHERE machine = ?1",
                params![machine],
                |row| row.get(0),
            )
            .optional()?;
        let mut list = before
            .and_then(|before| serde_json::from_str::<Value>(&before).ok())
            .filter(Value::is_object)
            .unwrap_or_else(|| serde_json::json!({"sessions": []}));
        list[part] = value.clone();
        transaction.execute(
            "INSERT INTO machine_sessions (machine, name, list, at) VALUES (?1, ?2, ?3, ?4) \
             ON CONFLICT (machine) DO UPDATE SET name = ?2, list = ?3",
            params![machine, name, list.to_string(), at as i64],
        )?;
        transaction.commit()?;
        Ok(())
    }

    /// Forgets the list of each machine but those of keys `machines`: the others left the members or
    /// are no runner any more.
    pub fn forget_machine_sessions_except(&mut self, machines: &[String]) -> Result<()> {
        let transaction = self.connection.transaction()?;
        let kept: Vec<String> = {
            let mut statement = transaction.prepare("SELECT machine FROM machine_sessions")?;
            let rows = statement.query_map([], |row| row.get::<_, String>(0))?;
            rows.collect::<std::result::Result<_, _>>()?
        };
        for machine in kept.iter().filter(|machine| !machines.contains(machine)) {
            transaction.execute(
                "DELETE FROM machine_sessions WHERE machine = ?1",
                params![machine],
            )?;
        }
        // The ghosts of its sessions go with it, those of a machine that never listed included.
        transaction.execute(
            "DELETE FROM ghosts WHERE machine NOT IN (SELECT value FROM json_each(?1))",
            params![serde_json::to_string(machines)?],
        )?;
        transaction.commit()?;
        Ok(())
    }

    /// Keeps what the machine of key `machine` sent of its session's ghost (`part`), at `at`:
    /// its events after those kept (the last `most_events` kept), its view, or its end. A view
    /// that leaves its runs out, which that machine could not read, keeps the runs kept (#1981).
    /// A ghost
    /// it holds no row of yet is made only while that machine has fewer than `most_sessions`:
    /// whether it was kept.
    pub fn keep_ghost(
        &mut self,
        machine: &str,
        part: &GhostPart,
        at: u64,
        most_sessions: usize,
        most_events: usize,
    ) -> Result<bool> {
        let transaction = self.connection.transaction()?;
        if part.gone {
            transaction.execute(
                "DELETE FROM ghosts WHERE machine = ?1 AND session = ?2",
                params![machine, part.session],
            )?;
            transaction.commit()?;
            return Ok(true);
        }
        let known: bool = transaction.query_row(
            "SELECT EXISTS (SELECT 1 FROM ghosts WHERE machine = ?1 AND session = ?2)",
            params![machine, part.session],
            |row| row.get(0),
        )?;
        if !known {
            let held: i64 = transaction.query_row(
                "SELECT count(*) FROM ghosts WHERE machine = ?1",
                params![machine],
                |row| row.get(0),
            )?;
            if held as usize >= most_sessions {
                return Ok(false);
            }
        }
        transaction.execute(
            "INSERT INTO ghosts (machine, session, view, earlier, at) VALUES (?1, ?2, ?3, ?4, ?5) \
             ON CONFLICT (machine, session) DO UPDATE SET view = CASE \
             WHEN ?3 IS NULL THEN view \
             WHEN json_type(?3, '$.runs') IS NULL AND json_type(view, '$.runs') IS NOT NULL \
             THEN json_set(?3, '$.runs', json(json_extract(view, '$.runs'))) \
             ELSE ?3 END, \
             earlier = coalesce(?6, earlier), at = ?5",
            params![
                machine,
                part.session,
                part.view.map(Value::to_string),
                part.earlier.unwrap_or(false),
                at as i64,
                part.earlier,
            ],
        )?;
        if part.reset {
            transaction.execute(
                "DELETE FROM ghost_events WHERE machine = ?1 AND session = ?2",
                params![machine, part.session],
            )?;
        }
        for event in part.events {
            transaction.execute(
                "INSERT OR IGNORE INTO ghost_events (machine, session, seq, event) \
                 VALUES (?1, ?2, ?3, ?4)",
                params![
                    machine,
                    part.session,
                    event["seq"].as_u64().unwrap_or_default() as i64,
                    event.to_string()
                ],
            )?;
        }
        let trimmed = transaction.execute(
            "DELETE FROM ghost_events WHERE machine = ?1 AND session = ?2 AND seq <= \
             (SELECT seq FROM ghost_events WHERE machine = ?1 AND session = ?2 \
              ORDER BY seq DESC LIMIT 1 OFFSET ?3)",
            params![machine, part.session, most_events as i64],
        )?;
        if trimmed > 0 {
            transaction.execute(
                "UPDATE ghosts SET earlier = 1 WHERE machine = ?1 AND session = ?2",
                params![machine, part.session],
            )?;
        }
        transaction.commit()?;
        Ok(true)
    }

    /// The ghost of the session `session` of the machine of key `machine`, if this machine holds
    /// one.
    pub fn ghost(&self, machine: &str, session: &str) -> Result<Option<Ghost>> {
        let row: Option<(Option<String>, bool)> = self
            .connection
            .query_row(
                "SELECT view, earlier FROM ghosts WHERE machine = ?1 AND session = ?2",
                params![machine, session],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()?;
        let Some((view, earlier)) = row else {
            return Ok(None);
        };
        let mut statement = self.connection.prepare_cached(
            "SELECT event FROM ghost_events WHERE machine = ?1 AND session = ?2 ORDER BY seq",
        )?;
        let events = statement
            .query_map(params![machine, session], |row| row.get::<_, String>(0))?
            .map(|event| Ok(serde_json::from_str(&event?)?))
            .collect::<Result<Vec<Value>>>()?;
        Ok(Some(Ghost {
            events,
            earlier,
            view: view.map(|view| serde_json::from_str(&view)).transpose()?,
        }))
    }

    /// How many browsers the line of the session `session` says it has open, in the view of its
    /// ghost of the machine of key `machine`: none while it has none. Only that count is read.
    pub fn ghost_browsers(&self, machine: &str, session: &str) -> Result<usize> {
        let browsers: Option<Option<i64>> = self
            .connection
            .query_row(
                "SELECT (SELECT json_extract(e.value, '$.agent.browsers') \
                 FROM json_each(g.view, '$.tree') e \
                 WHERE json_extract(e.value, '$.agent.id') = g.session) \
                 FROM ghosts g WHERE g.machine = ?1 AND g.session = ?2 AND g.view IS NOT NULL",
                params![machine, session],
                |row| row.get(0),
            )
            .optional()?;
        Ok(browsers.flatten().unwrap_or(0).max(0) as usize)
    }

    /// The line the ghost of `session` of the machine of key `machine` gives its session: its
    /// `agent` as that machine's `agent.tree` gives it (its subject, its model); `None` when no
    /// ghost of it is held, or its view has no line of it.
    pub fn ghost_line(&self, machine: &str, session: &str) -> Result<Option<Value>> {
        let line: Option<Option<String>> = self
            .connection
            .query_row(
                "SELECT (SELECT json_extract(e.value, '$.agent') \
                 FROM json_each(g.view, '$.tree') e \
                 WHERE json_extract(e.value, '$.agent.id') = g.session) \
                 FROM ghosts g WHERE g.machine = ?1 AND g.session = ?2 AND g.view IS NOT NULL",
                params![machine, session],
                |row| row.get(0),
            )
            .optional()?;
        Ok(line
            .flatten()
            .and_then(|text| serde_json::from_str::<Value>(&text).ok())
            .filter(Value::is_object))
    }

    /// What the session `session` of the machine of key `machine` holds of its project's work, as
    /// its ghost's view says it (`holds`); `None` from a machine of before.
    pub fn ghost_holds(&self, machine: &str, session: &str) -> Result<Option<Value>> {
        let holds: Option<Option<String>> = self
            .connection
            .query_row(
                "SELECT json_extract(view, '$.holds') FROM ghosts \
                 WHERE machine = ?1 AND session = ?2",
                params![machine, session],
                |row| row.get(0),
            )
            .optional()?;
        Ok(holds
            .flatten()
            .and_then(|text| serde_json::from_str(&text).ok()))
    }

    /// The browsers the children this machine's agents launched on other machines have open
    /// there, as their ghosts' lines say: each one's caller here and its count, those with none
    /// left out. Read from the ghosts held, never from every launch made.
    pub fn browsers_launched_out(&self) -> Result<Vec<(String, usize)>> {
        let mut statement = self.connection.prepare_cached(
            "SELECT l.caller, json_extract(e.value, '$.agent.browsers') FROM ghosts g \
             CROSS JOIN launches l ON l.agent = g.session AND l.machine = g.machine \
             CROSS JOIN json_each(g.view, '$.tree') e \
             WHERE g.view IS NOT NULL AND l.way = 'out' AND l.kind = 'child' \
             AND l.state NOT IN ('refused', 'ended') \
             AND json_extract(e.value, '$.agent.id') = g.session \
             AND json_extract(e.value, '$.agent.browsers') > 0",
        )?;
        let rows = statement.query_map([], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)? as usize))
        })?;
        Ok(rows.collect::<std::result::Result<_, _>>()?)
    }

    /// The view of each ghost of the machine of key `machine` that has one, by its session: what
    /// that machine's window shows of its tree, read without its events.
    pub fn ghost_views(&self, machine: &str) -> Result<Vec<(String, Value)>> {
        let mut statement = self.connection.prepare_cached(
            "SELECT session, view FROM ghosts WHERE machine = ?1 AND view IS NOT NULL \
             ORDER BY session",
        )?;
        let rows = statement.query_map(params![machine], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })?;
        rows.map(|row| {
            let (session, view) = row?;
            Ok((session, serde_json::from_str(&view)?))
        })
        .collect()
    }

    /// The last event this machine holds of each ghost of the machine of key `machine`: where
    /// each catches up from.
    pub fn ghost_cursors(&self, machine: &str) -> Result<Vec<(String, u64)>> {
        let mut statement = self.connection.prepare_cached(
            "SELECT g.session, coalesce(max(e.seq), 0) FROM ghosts g LEFT JOIN ghost_events e \
             ON e.machine = g.machine AND e.session = g.session WHERE g.machine = ?1 \
             GROUP BY g.session ORDER BY g.session",
        )?;
        let rows = statement.query_map(params![machine], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)? as u64))
        })?;
        Ok(rows.collect::<std::result::Result<_, _>>()?)
    }

    /// Each other machine's list as it last told it: its key, its name, the list, and when.
    pub fn machine_sessions(&self) -> Result<Vec<(String, String, Value, u64)>> {
        let mut statement = self
            .connection
            .prepare_cached("SELECT machine, name, list, at FROM machine_sessions ORDER BY name")?;
        let rows = statement.query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, i64>(3)? as u64,
            ))
        })?;
        rows.map(|row| {
            let (machine, name, list, at) = row?;
            Ok((machine, name, serde_json::from_str(&list)?, at))
        })
        .collect()
    }

    /// Keeps a message for another machine, after those kept before it; one of an id kept already
    /// is not kept again.
    pub fn keep_outgoing(&mut self, outgoing: &Outgoing) -> Result<()> {
        insert_outgoing(&self.connection, outgoing)
    }

    /// The messages kept for `machine` (any, when `None`), in the order they are sent.
    pub fn outgoing(&self, machine: Option<&str>) -> Result<Vec<Outgoing>> {
        self.outgoing_named(machine, "")
    }

    /// [`Store::outgoing`], those whose id starts with `prefix` alone: no other is read.
    pub fn outgoing_named(&self, machine: Option<&str>, prefix: &str) -> Result<Vec<Outgoing>> {
        let mut statement = self.connection.prepare_cached(
            "SELECT seq, id, machine, name, launch, message, back, at FROM outbox \
             WHERE (?1 IS NULL OR machine = ?1) AND substr(id, 1, length(?2)) = ?2 ORDER BY seq",
        )?;
        let rows = statement.query_map(params![machine, prefix], |row| {
            Ok((
                Outgoing {
                    seq: row.get(0)?,
                    id: row.get(1)?,
                    machine: row.get(2)?,
                    name: row.get(3)?,
                    launch: row.get(4)?,
                    message: Value::Null,
                    back: row.get(6)?,
                    at: row.get::<_, i64>(7)? as u64,
                },
                row.get::<_, String>(5)?,
            ))
        })?;
        rows.map(|row| {
            let (mut outgoing, message) = row?;
            outgoing.message = serde_json::from_str(&message)?;
            Ok(outgoing)
        })
        .collect()
    }

    /// The message kept as `id` is now `message`, its commits gone back already.
    pub fn sent_back_outgoing(&mut self, id: &str, message: &Value) -> Result<()> {
        self.connection.execute(
            "UPDATE outbox SET message = ?2, back = 0 WHERE id = ?1",
            params![id, message.to_string()],
        )?;
        Ok(())
    }

    /// Forgets the message kept as `id`: the other machine took it.
    pub fn forget_outgoing(&mut self, id: &str) -> Result<()> {
        self.connection
            .execute("DELETE FROM outbox WHERE id = ?1", params![id])?;
        Ok(())
    }

    /// Keeps `outgoing` in the place of the messages kept as `forgotten`, in one transaction: a
    /// keep the store refuses forgets none of them.
    pub fn replace_outgoing(&mut self, forgotten: &[String], outgoing: &Outgoing) -> Result<()> {
        let transaction = self.connection.transaction()?;
        for id in forgotten {
            transaction.execute("DELETE FROM outbox WHERE id = ?1", params![id])?;
        }
        insert_outgoing(&transaction, outgoing)?;
        transaction.commit()?;
        Ok(())
    }

    /// Forgets the messages kept since before `before`, and gives them.
    pub fn drop_outgoing_before(&mut self, before: u64) -> Result<Vec<Outgoing>> {
        let old: Vec<Outgoing> = self
            .outgoing(None)?
            .into_iter()
            .filter(|outgoing| outgoing.at < before)
            .collect();
        for outgoing in &old {
            self.forget_outgoing(&outgoing.id)?;
        }
        Ok(old)
    }

    /// Forgets a launch.
    pub fn forget_launch(&mut self, way: &str, machine: &str, launch: &str) -> Result<()> {
        self.connection.execute(
            "DELETE FROM launches WHERE way = ?1 AND machine = ?2 AND launch = ?3",
            params![way, machine, launch],
        )?;
        Ok(())
    }

    /// Forgets the launch `launch` of `machine` sent here, while it has no agent: whether it had
    /// none.
    pub fn forget_unplaced(&mut self, machine: &str, launch: &str) -> Result<bool> {
        let forgotten = self.connection.execute(
            "DELETE FROM launches WHERE way = 'in' AND machine = ?1 AND launch = ?2 \
             AND agent IS NULL",
            params![machine, launch],
        )?;
        Ok(forgotten > 0)
    }

    /// The keys of the drafts the composers hold.
    pub fn draft_keys(&self) -> Result<Vec<String>> {
        let mut statement = self
            .connection
            .prepare_cached("SELECT key FROM drafts ORDER BY key")?;
        let rows = statement.query_map([], |row| row.get(0))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// The window's own state: each key with its JSON value.
    pub fn window_state(&self) -> Result<Vec<(String, Value)>> {
        let mut statement = self
            .connection
            .prepare_cached("SELECT key, value FROM window_state ORDER BY key")?;
        let rows = statement.query_map([], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })?;
        rows.map(|row| {
            let (key, value) = row?;
            Ok((key, serde_json::from_str(&value)?))
        })
        .collect()
    }

    /// Keeps `value` for `key` of the window's state; `None` forgets it.
    pub fn set_window_state(&mut self, key: &str, value: Option<&Value>) -> Result<()> {
        match value {
            Some(value) => self.connection.execute(
                "INSERT INTO window_state (key, value) VALUES (?1, ?2) \
                 ON CONFLICT (key) DO UPDATE SET value = ?2",
                params![key, value.to_string()],
            )?,
            None => self
                .connection
                .execute("DELETE FROM window_state WHERE key = ?1", params![key])?,
        };
        Ok(())
    }

    /// The user takes the leave back, with its `leave.withdrawn` event; `None` when there was
    /// none.
    pub fn withdraw_leave(
        &mut self,
        writer: &str,
        session: &str,
    ) -> Result<(Option<Leave>, Option<Event>)> {
        let transaction = self.connection.transaction()?;
        let leave = transaction
            .query_row(
                "DELETE FROM session_leaves WHERE writer = ?1 AND session = ?2 \
                 RETURNING request, granted_at",
                params![writer, session],
                |row| {
                    Ok(Leave {
                        writer: writer.to_owned(),
                        session: session.to_owned(),
                        request: row.get(0)?,
                        granted_at: row.get(1)?,
                    })
                },
            )
            .optional()?;
        let Some(leave) = leave else {
            return Ok((None, None));
        };
        let event = append_event(&transaction, "leave.withdrawn", leave.to_json())?;
        transaction.commit()?;
        Ok((Some(leave), Some(event)))
    }

    /// The project's items that `filter` keeps, with their checks, the most recently changed
    /// first.
    pub fn items(&self, project: &str, filter: &Filter) -> Result<Vec<Item>> {
        let mut statement = self.connection.prepare_cached(
            "SELECT project, kind, source, repository, key, title, state, author, assignees, \
             labels, url, updated_at, seen_at, mine, details FROM items WHERE project = ?1 \
             AND (?2 IS NULL OR kind = ?2) AND (?3 IS NULL OR state = ?3) \
             AND (?4 IS NULL OR repository = ?4) AND (?5 = 0 OR mine = 1) \
             AND (?6 IS NULL OR state IN ('open', 'draft') OR updated_at >= ?6) \
             ORDER BY updated_at DESC, kind, repository, key",
        )?;
        let rows = statement.query_map(
            params![
                project,
                filter.kind,
                filter.state,
                filter.repository,
                filter.mine,
                filter.open_or_since
            ],
            item_row,
        )?;
        let mut items: Vec<Item> = rows.collect::<rusqlite::Result<_>>()?;
        let mut checks = self.connection.prepare_cached(
            "SELECT name, state, started_at, ended_at, link, outcome FROM item_checks \
             WHERE project = ?1 AND kind = ?2 AND repository = ?3 AND key = ?4 ORDER BY position",
        )?;
        for item in &mut items {
            item.checks = checks
                .query_map(
                    params![item.project, item.kind, item.repository, item.key],
                    |row| {
                        Ok(Check {
                            name: row.get(0)?,
                            state: row.get(1)?,
                            started_at: row.get(2)?,
                            ended_at: row.get(3)?,
                            link: row.get(4)?,
                            outcome: row.get(5)?,
                        })
                    },
                )?
                .collect::<rusqlite::Result<_>>()?;
        }
        Ok(items)
    }

    /// One item of the project as it is kept, without its checks; none when it is not kept.
    pub fn item(
        &self,
        project: &str,
        kind: &str,
        repository: &str,
        key: &str,
    ) -> Result<Option<Item>> {
        let mut statement = self.connection.prepare_cached(
            "SELECT project, kind, source, repository, key, title, state, author, assignees, \
             labels, url, updated_at, seen_at, mine, details FROM items WHERE project = ?1 \
             AND kind = ?2 AND repository = ?3 AND key = ?4",
        )?;
        Ok(statement
            .query_row(params![project, kind, repository, key], item_row)
            .optional()?)
    }

    /// One item of the project by its kind and key, with its checks: the repository's when one is
    /// named, else the most recently changed of that key.
    pub fn item_by_key(
        &self,
        project: &str,
        kind: &str,
        repository: Option<&str>,
        key: &str,
    ) -> Result<Option<Item>> {
        let item = self
            .connection
            .query_row(
                "SELECT project, kind, source, repository, key, title, state, author, assignees, \
                 labels, url, updated_at, seen_at, mine, details FROM items WHERE project = ?1 \
                 AND kind = ?2 AND key = ?3 AND (?4 IS NULL OR repository = ?4) \
                 ORDER BY updated_at DESC LIMIT 1",
                params![project, kind, key, repository],
                item_row,
            )
            .optional()?;
        self.with_checks(item)
    }

    /// The pull request of `branch` (its `details.head`), not from a fork, in `repositories` when
    /// some are named: an open one first, else the most recently changed.
    pub fn pull_of_branch(
        &self,
        project: &str,
        branch: &str,
        repositories: &[String],
    ) -> Result<Option<Item>> {
        let mut statement = self.connection.prepare_cached(
            "SELECT project, kind, source, repository, key, title, state, author, assignees, \
             labels, url, updated_at, seen_at, mine, details FROM items WHERE project = ?1 \
             AND kind = 'pull' AND json_extract(details, '$.head') = ?2 \
             AND json_extract(details, '$.cross') IS NOT 1 \
             ORDER BY state NOT IN ('open', 'draft'), updated_at DESC",
        )?;
        let found = statement
            .query_map(params![project, branch], item_row)?
            .collect::<rusqlite::Result<Vec<_>>>()?
            .into_iter()
            .find(|item| repositories.is_empty() || repositories.contains(&item.repository));
        self.with_checks(found)
    }

    fn with_checks(&self, item: Option<Item>) -> Result<Option<Item>> {
        let Some(mut item) = item else {
            return Ok(None);
        };
        let mut checks = self.connection.prepare_cached(
            "SELECT name, state, started_at, ended_at, link, outcome FROM item_checks \
             WHERE project = ?1 AND kind = ?2 AND repository = ?3 AND key = ?4 ORDER BY position",
        )?;
        item.checks = checks
            .query_map(
                params![item.project, item.kind, item.repository, item.key],
                |row| {
                    Ok(Check {
                        name: row.get(0)?,
                        state: row.get(1)?,
                        started_at: row.get(2)?,
                        ended_at: row.get(3)?,
                        link: row.get(4)?,
                        outcome: row.get(5)?,
                    })
                },
            )?
            .collect::<rusqlite::Result<_>>()?;
        Ok(Some(item))
    }

    /// What the session took in hand and the subject last said of it (`agent_subjects`).
    pub fn agent_subject(&self, agent: &str) -> Result<(Value, Value)> {
        let found: Option<(String, Option<String>)> = self
            .connection
            .query_row(
                "SELECT held, shown FROM agent_subjects WHERE agent = ?1",
                params![agent],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()?;
        let parse = |text: Option<String>| {
            text.and_then(|text| serde_json::from_str(&text).ok())
                .unwrap_or(Value::Null)
        };
        Ok(match found {
            Some((held, shown)) => (parse(Some(held)), parse(shown)),
            None => (Value::Null, Value::Null),
        })
    }

    /// The title of each of `agents` that has one, in one query: a bot's is its name.
    pub fn agent_titles(&self, agents: &[String]) -> Result<HashMap<String, String>> {
        let mut statement = self.connection.prepare_cached(
            "SELECT id, title FROM agents \
             WHERE id IN (SELECT value FROM json_each(?1)) AND title IS NOT NULL \
             UNION ALL SELECT id, name FROM bots WHERE id IN (SELECT value FROM json_each(?1))",
        )?;
        let rows = statement.query_map(params![serde_json::to_string(agents)?], |row| {
            Ok((row.get(0)?, row.get(1)?))
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// [`Store::agent_subject`] of each of `agents` that has one, in one query.
    pub fn agent_subjects(&self, agents: &[String]) -> Result<HashMap<String, (Value, Value)>> {
        let mut statement = self.connection.prepare_cached(
            "SELECT agent, held, shown FROM agent_subjects \
             WHERE agent IN (SELECT value FROM json_each(?1))",
        )?;
        let parse = |text: Option<String>| {
            text.and_then(|text| serde_json::from_str(&text).ok())
                .unwrap_or(Value::Null)
        };
        let rows = statement.query_map(params![serde_json::to_string(agents)?], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, Option<String>>(2)?,
            ))
        })?;
        rows.map(|row| {
            let (agent, held, shown) = row?;
            Ok((agent, (parse(Some(held)), parse(shown))))
        })
        .collect()
    }

    /// Keeps what the session holds now.
    pub fn set_agent_held(&mut self, agent: &str, held: &Value) -> Result<()> {
        self.connection.execute(
            "INSERT INTO agent_subjects (agent, held) VALUES (?1, ?2) \
             ON CONFLICT (agent) DO UPDATE SET held = excluded.held",
            params![agent, held.to_string()],
        )?;
        Ok(())
    }

    /// Keeps what the session holds now, with the event `name` of `data` that tells it, in one
    /// transaction.
    pub fn set_agent_held_told(
        &mut self,
        agent: &str,
        held: &Value,
        name: &str,
        data: Value,
    ) -> Result<Event> {
        let transaction = self.connection.transaction()?;
        transaction.execute(
            "INSERT INTO agent_subjects (agent, held) VALUES (?1, ?2) \
             ON CONFLICT (agent) DO UPDATE SET held = excluded.held",
            params![agent, held.to_string()],
        )?;
        let event = append_agent_event(&transaction, agent, name, data)?;
        transaction.commit()?;
        Ok(event)
    }

    /// Keeps the subject said now, with its `agent.updated` event, in one transaction.
    pub fn set_agent_subject_shown(&mut self, agent: &str, shown: &Value) -> Result<Event> {
        let transaction = self.connection.transaction()?;
        transaction.execute(
            "INSERT INTO agent_subjects (agent, held, shown) VALUES (?1, 'null', ?2) \
             ON CONFLICT (agent) DO UPDATE SET shown = excluded.shown",
            params![agent, shown.to_string()],
        )?;
        let event = append_agent_event(
            &transaction,
            agent,
            "agent.updated",
            json!({"agent": agent, "subject": shown}),
        )?;
        transaction.commit()?;
        Ok(event)
    }

    /// Stores what a round read, each item in place of the one it was, with its checks, and the
    /// events it gave, in one transaction.
    pub fn put_items(&mut self, items: &[Item], events: Vec<(&str, Value)>) -> Result<Vec<Event>> {
        let transaction = self.connection.transaction()?;
        for item in items {
            let key = params![item.project, item.kind, item.repository, item.key];
            transaction.execute(
                "DELETE FROM item_checks WHERE project = ?1 AND kind = ?2 AND repository = ?3 \
                 AND key = ?4",
                key,
            )?;
            transaction.execute(
                "INSERT OR REPLACE INTO items (project, kind, source, repository, key, title, \
                 state, author, assignees, labels, url, updated_at, seen_at, mine, details) \
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15)",
                params![
                    item.project,
                    item.kind,
                    item.source,
                    item.repository,
                    item.key,
                    item.title,
                    item.state,
                    item.author,
                    serde_json::to_string(&item.assignees)?,
                    serde_json::to_string(&item.labels)?,
                    item.url,
                    item.updated_at,
                    item.seen_at,
                    item.mine,
                    serde_json::to_string(&item.details)?
                ],
            )?;
            for (position, check) in item.checks.iter().enumerate() {
                transaction.execute(
                    "INSERT INTO item_checks (project, kind, repository, key, position, name, \
                     state, started_at, ended_at, link, outcome) \
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
                    params![
                        item.project,
                        item.kind,
                        item.repository,
                        item.key,
                        position,
                        check.name,
                        check.state,
                        check.started_at,
                        check.ended_at,
                        check.link,
                        check.outcome
                    ],
                )?;
            }
        }
        let mut written = Vec::new();
        for (name, data) in events {
            written.push(append_event(&transaction, name, data)?);
        }
        transaction.commit()?;
        Ok(written)
    }

    /// Forgets the items and the cursors of every project but those of `kept`, and of each kept
    /// project those of a source it no longer has. A source is `(kind, target, source,
    /// repository)`: `target` is a repository's path or `tracker`, `source` its forge or tracker,
    /// `repository` the path its items are of (empty for Jira). One `items.forgotten` for each
    /// source whose items went, in the same transaction.
    pub fn retain_items(&mut self, kept: &[(String, Vec<[String; 4]>)]) -> Result<Vec<Event>> {
        let transaction = self.connection.transaction()?;
        let has = |project: &str, kept_one: &dyn Fn(&[String; 4]) -> bool| {
            kept.iter()
                .any(|(name, sources)| name == project && sources.iter().any(kept_one))
        };
        let mut cursors: Vec<[String; 4]> = Vec::new();
        {
            let mut statement =
                transaction.prepare("SELECT project, kind, target, source FROM fetch_cursors")?;
            let rows = statement.query_map([], |row| {
                Ok([row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?])
            })?;
            for row in rows {
                cursors.push(row?);
            }
        }
        for [project, kind, target, source] in cursors {
            if !has(&project, &|[k, t, s, _]| {
                *k == kind && *t == target && *s == source
            }) {
                transaction.execute(
                    "DELETE FROM fetch_cursors WHERE project = ?1 AND kind = ?2 AND target = ?3",
                    params![project, kind, target],
                )?;
            }
        }
        let mut items: Vec<[String; 4]> = Vec::new();
        {
            let mut statement = transaction.prepare(
                "SELECT DISTINCT project, kind, source, repository FROM items \
                 ORDER BY project, kind, source, repository",
            )?;
            let rows = statement.query_map([], |row| {
                Ok([row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?])
            })?;
            for row in rows {
                items.push(row?);
            }
        }
        let mut written = Vec::new();
        for [project, kind, source, repository] in items {
            if !has(&project, &|[k, _, s, r]| {
                *k == kind && *s == source && *r == repository
            }) {
                let gone = transaction.execute(
                    "DELETE FROM items WHERE project = ?1 AND kind = ?2 AND source = ?3 \
                     AND repository = ?4",
                    params![project, kind, source, repository],
                )?;
                let data = json!({"project": project, "kind": kind, "source": source,
                    "repository": repository, "items": gone});
                written.push(append_event(&transaction, "items.forgotten", data)?);
            }
        }
        transaction.commit()?;
        Ok(written)
    }

    /// Where each source of the project stands.
    pub fn cursors(&self, project: &str) -> Result<Vec<Cursor>> {
        let mut statement = self.connection.prepare_cached(
            "SELECT project, kind, target, source, cursor, round_at, failures, problem, \
             first_at, note, cut FROM fetch_cursors WHERE project = ?1 ORDER BY kind, target",
        )?;
        let rows = statement.query_map(params![project], |row| {
            Ok(Cursor {
                project: row.get(0)?,
                kind: row.get(1)?,
                target: row.get(2)?,
                source: row.get(3)?,
                cursor: row.get(4)?,
                round_at: row.get(5)?,
                failures: row.get(6)?,
                problem: row.get(7)?,
                first_at: row.get(8)?,
                note: row.get(9)?,
                cut: row.get(10)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn set_cursor(&self, cursor: &Cursor) -> Result<()> {
        self.connection.execute(
            "INSERT OR REPLACE INTO fetch_cursors (project, kind, target, source, cursor, \
             round_at, failures, problem, first_at, note, cut) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
            params![
                cursor.project,
                cursor.kind,
                cursor.target,
                cursor.source,
                cursor.cursor,
                cursor.round_at,
                cursor.failures,
                cursor.problem,
                cursor.first_at,
                cursor.note,
                cursor.cut
            ],
        )?;
        Ok(())
    }

    /// Records a post that succeeded. An item's own text (`body`) is recorded once: a later post
    /// of it replaces the earlier.
    pub fn add_post(&self, post: &Post) -> Result<()> {
        if post.kind == "body" {
            self.connection.execute(
                "DELETE FROM posts WHERE project = ?1 AND source = ?2 AND repository = ?3 \
                 AND key = ?4 AND kind = 'body'",
                params![post.project, post.source, post.repository, post.key],
            )?;
        }
        self.connection.execute(
            "INSERT INTO posts (project, source, repository, key, kind, comment_id, \
             fingerprint, posted_at, agent) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
            params![
                post.project,
                post.source,
                post.repository,
                post.key,
                post.kind,
                post.comment_id,
                post.fingerprint,
                post.posted_at,
                post.agent
            ],
        )?;
        Ok(())
    }

    /// Forgets the comment `comment_id` of an item: it was deleted, or its record is replaced.
    pub fn drop_comment_posts(
        &self,
        (project, source, repository, key): (&str, &str, &str, &str),
        comment_id: &str,
    ) -> Result<()> {
        self.connection.execute(
            "DELETE FROM posts WHERE project = ?1 AND source = ?2 AND repository = ?3 \
             AND key = ?4 AND kind = 'comment' AND comment_id = ?5",
            params![project, source, repository, key, comment_id],
        )?;
        Ok(())
    }

    /// Records that an agent opened a pull request on `branch` of `repository`, at `at`.
    pub fn add_opened_pull(
        &self,
        (project, repository, branch): (&str, &str, &str),
        at: u64,
    ) -> Result<()> {
        self.connection.execute(
            "INSERT INTO opened_pulls (project, repository, branch, opened_at) \
             VALUES (?1, ?2, ?3, ?4)",
            params![project, repository, branch, at],
        )?;
        Ok(())
    }

    /// Takes the oldest record of a pull request an agent opened on `branch`: whether there was
    /// one, so that the next pull request opened on the branch is not taken for it. Records made
    /// before `since` are too old to count, and are dropped.
    pub fn take_opened_pull(
        &self,
        (project, repository, branch): (&str, &str, &str),
        since: u64,
    ) -> Result<bool> {
        self.connection.execute(
            "DELETE FROM opened_pulls WHERE opened_at < ?1",
            params![since],
        )?;
        let found: Option<i64> = self
            .connection
            .query_row(
                "SELECT id FROM opened_pulls WHERE project = ?1 AND repository = ?2 \
                 AND branch = ?3 ORDER BY id LIMIT 1",
                params![project, repository, branch],
                |row| row.get(0),
            )
            .optional()?;
        if let Some(id) = found {
            self.connection
                .execute("DELETE FROM opened_pulls WHERE id = ?1", params![id])?;
        }
        Ok(found.is_some())
    }

    /// What was posted on one item, oldest first.
    pub fn posts(
        &self,
        project: &str,
        source: &str,
        repository: &str,
        key: &str,
    ) -> Result<Vec<Post>> {
        let mut statement = self.connection.prepare_cached(
            "SELECT kind, comment_id, fingerprint, posted_at, agent FROM posts WHERE project = ?1 \
             AND source = ?2 AND repository = ?3 AND key = ?4 ORDER BY id",
        )?;
        let rows = statement.query_map(params![project, source, repository, key], |row| {
            Ok(Post {
                project: project.to_owned(),
                source: source.to_owned(),
                repository: repository.to_owned(),
                key: key.to_owned(),
                kind: row.get(0)?,
                comment_id: row.get(1)?,
                fingerprint: row.get(2)?,
                posted_at: row.get(3)?,
                agent: row.get(4)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// The agent that wrote the service; `None` writes it as the user's.
    pub fn set_service_writer(&mut self, name: &str, by: Option<&str>) -> Result<()> {
        match by {
            Some(agent) => self.connection.execute(
                "INSERT INTO service_writers (name, agent) VALUES (?1, ?2) \
                 ON CONFLICT (name) DO UPDATE SET agent = ?2",
                params![name, agent],
            )?,
            None => self
                .connection
                .execute("DELETE FROM service_writers WHERE name = ?1", params![name])?,
        };
        Ok(())
    }

    /// The agent that wrote the service; `None` when it is the user's.
    pub fn service_writer(&self, name: &str) -> Result<Option<String>> {
        Ok(self
            .connection
            .query_row(
                "SELECT agent FROM service_writers WHERE name = ?1",
                params![name],
                |row| row.get(0),
            )
            .optional()?)
    }

    /// Records what a turn used, one row per model.
    pub fn record_turn_usage(&mut self, rows: &[TurnUsage]) -> Result<()> {
        let transaction = self.connection.transaction()?;
        {
            let mut statement = transaction.prepare_cached(
                "INSERT INTO turn_usage (agent, title, session, project, workspace, provider, \
                 role, model, started_at, ended_at, stop_reason, input, output, cache_read, \
                 cache_write, reasoning, cost_usd, tuning, effort, purpose, review, \
                 filled_instructions, filled_files, filled_tools, filled_replies, \
                 filled_compaction, account, filled_memory, bot, bot_name) \
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, \
                 ?18, ?19, ?20, ?21, ?22, ?23, ?24, ?25, ?26, ?27, ?28, ?29, ?30)",
            )?;
            for row in rows {
                let used = &row.used;
                statement.execute(params![
                    row.agent,
                    row.title,
                    row.session,
                    row.project,
                    row.workspace,
                    row.provider,
                    row.role,
                    used.model,
                    row.started_at,
                    row.ended_at,
                    row.stop_reason,
                    used.input,
                    used.output,
                    used.cache_read,
                    used.cache_write,
                    used.reasoning,
                    used.cost_usd,
                    row.tuning,
                    row.effort,
                    row.purpose,
                    row.review,
                    row.filled.map(|filled| filled.instructions),
                    row.filled.map(|filled| filled.files),
                    row.filled.map(|filled| filled.tools),
                    row.filled.map(|filled| filled.replies),
                    row.filled.map(|filled| filled.compaction),
                    row.account,
                    row.filled.map(|filled| filled.memory),
                    row.bot,
                    row.bot_name
                ])?;
            }
        }
        transaction.commit()?;
        Ok(())
    }

    /// Every row of the turns' usage, in the order they were recorded.
    pub fn turn_usage(&self) -> Result<Vec<TurnUsage>> {
        self.turn_usage_where("1", params![])
    }

    /// The models of each agent of `provider`, as its turns recorded them: what an alias it
    /// recorded stood for is read from them (`docs/usage.md`, "The model").
    pub fn turn_models(&self, provider: &str) -> Result<Vec<(String, String)>> {
        let mut statement = self.connection.prepare_cached(
            "SELECT DISTINCT agent, model FROM turn_usage \
             WHERE provider = ?1 AND model IS NOT NULL",
        )?;
        let rows = statement.query_map([provider], |row| Ok((row.get(0)?, row.get(1)?)))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// What fills `agent`'s context after its last turn: what its last row recorded at the turn's
    /// end, and the turn's own output, of all its models, among its replies. `None` when it has
    /// none, or one recorded before.
    pub fn last_turn_filled(&self, agent: &str) -> Result<Option<Filled>> {
        Ok(self
            .connection
            .query_row(
                "SELECT u.filled_instructions, u.filled_files, u.filled_tools, u.filled_replies, \
                 u.filled_compaction, (SELECT coalesce(sum(t.output), 0) FROM turn_usage t \
                 WHERE t.agent = u.agent AND t.started_at = u.started_at \
                 AND t.filled_instructions IS NOT NULL), u.filled_memory FROM turn_usage u \
                 WHERE u.agent = ?1 AND u.filled_instructions IS NOT NULL \
                 ORDER BY u.id DESC LIMIT 1",
                [agent],
                |row| {
                    let output: u64 = row.get(5)?;
                    Ok(filled(row, 0, 6)?.map(|filled| Filled {
                        replies: filled.replies + output,
                        ..filled
                    }))
                },
            )
            .optional()?
            .flatten())
    }

    /// The rows of the turns that started in `[since, until)`, of `project` or of every project,
    /// in the order they were recorded.
    pub fn turn_usage_between(
        &self,
        project: Option<&str>,
        since: u64,
        until: u64,
    ) -> Result<Vec<TurnUsage>> {
        self.turn_usage_where(
            "started_at >= ?1 AND started_at < ?2 AND (?3 IS NULL OR project = ?3)",
            params![since, until, project],
        )
    }

    /// When the first turn recorded started; `None` before any was.
    pub fn first_turn_at(&self) -> Result<Option<u64>> {
        Ok(self
            .connection
            .prepare_cached("SELECT min(started_at) FROM turn_usage")?
            .query_row([], |row| row.get(0))?)
    }

    /// The tool calls that ended `refused` or `failed` in `[since, until)` (`agent.tool_served`),
    /// of `project`'s agents or of every agent, in no order: when each was answered and how, its
    /// agent and tool, and the agent's own report of the call that holds what it was told
    /// (`agent.tool_call`), when it gave one.
    pub fn unserved_calls_between(
        &self,
        project: Option<&str>,
        since: u64,
        until: u64,
    ) -> Result<Vec<UnservedCall>> {
        let mut statement = self.connection.prepare_cached(
            "SELECT u.seq, u.at, u.outcome, u.agent, json_extract(s.data, '$.tool'), \
             json_extract(s.data, '$.call_key') FROM unserved_calls u \
             JOIN events s ON s.seq = u.seq \
             LEFT JOIN agents a ON a.id = u.agent \
             WHERE u.at >= ?1 AND u.at < ?2 AND (?3 IS NULL OR a.project = ?3)",
        )?;
        // The report comes after the call was answered, among the agent's next reports: a call
        // whose report is not in them (an agent that sends none) has no answer.
        let mut answer = self.connection.prepare_cached(
            "SELECT data FROM (SELECT e.data AS data FROM agent_events ae \
             JOIN events e ON e.seq = ae.seq \
             WHERE ae.agent = ?1 AND ae.name = 'agent.tool_call' AND ae.seq > ?2 \
             ORDER BY ae.seq LIMIT 50) \
             WHERE json_extract(data, '$.id') = ?3 AND json_extract(data, '$.update') \
             AND (json_type(data, '$.content') IS NOT NULL \
             OR json_type(data, '$.raw_output') IS NOT NULL) LIMIT 1",
        )?;
        let rows = statement
            .query_map(params![since, until, project], |row| {
                Ok((
                    row.get::<_, u64>(0)?,
                    UnservedCall {
                        at: row.get(1)?,
                        outcome: row.get(2)?,
                        agent: row.get(3)?,
                        tool: row.get(4)?,
                        answer: None,
                    },
                    row.get::<_, Option<String>>(5)?,
                ))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        let mut calls = Vec::with_capacity(rows.len());
        for (seq, mut call, key) in rows {
            if let (Some(agent), Some(key)) = (&call.agent, key) {
                call.answer = answer
                    .query_row(params![agent, seq, key], |row| row.get::<_, String>(0))
                    .optional()?
                    .and_then(|data| serde_json::from_str(&data).ok());
            }
            calls.push(call);
        }
        Ok(calls)
    }

    fn turn_usage_where(
        &self,
        filter: &str,
        values: &[&dyn rusqlite::ToSql],
    ) -> Result<Vec<TurnUsage>> {
        let mut statement = self.connection.prepare_cached(&format!(
            "SELECT agent, title, session, project, workspace, provider, role, model, started_at, \
             ended_at, stop_reason, input, output, cache_read, cache_write, reasoning, cost_usd, \
             tuning, effort, purpose, review, filled_instructions, filled_files, filled_tools, \
             filled_replies, filled_compaction, account, filled_memory, bot, bot_name \
             FROM turn_usage \
             WHERE {filter} ORDER BY id"
        ))?;
        let rows = statement.query_map(values, |row| {
            Ok(TurnUsage {
                agent: row.get(0)?,
                title: row.get(1)?,
                session: row.get(2)?,
                project: row.get(3)?,
                workspace: row.get(4)?,
                provider: row.get(5)?,
                role: row.get(6)?,
                started_at: row.get(8)?,
                ended_at: row.get(9)?,
                stop_reason: row.get(10)?,
                used: Used {
                    model: row.get(7)?,
                    input: row.get(11)?,
                    output: row.get(12)?,
                    cache_read: row.get(13)?,
                    cache_write: row.get(14)?,
                    reasoning: row.get(15)?,
                    cost_usd: row.get(16)?,
                },
                tuning: row.get(17)?,
                effort: row.get(18)?,
                purpose: row.get(19)?,
                review: row.get(20)?,
                filled: filled(row, 21, 27)?,
                account: row.get(26)?,
                bot: row.get(28)?,
                bot_name: row.get(29)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// The branch of each workspace of `project` (of every project when `None`), by project and
    /// name, and whether it is still there: a removed one has the last branch its events say, the
    /// one it was created with or the one a switch or a rename gave it since.
    pub fn workspace_branches(
        &self,
        project: Option<&str>,
    ) -> Result<HashMap<(String, String), (String, bool)>> {
        let mut branches = HashMap::new();
        let mut statement = self.connection.prepare_cached(
            "SELECT project, workspace, branch FROM workspace_branches \
             WHERE ?1 IS NULL OR project = ?1",
        )?;
        let rows = statement.query_map(params![project], |row| {
            Ok((row.get(0)?, row.get(1)?, row.get(2)?))
        })?;
        for row in rows {
            let (project, name, branch) = row?;
            branches.insert((project, name), (branch, false));
        }
        let mut statement = self.connection.prepare_cached(
            "SELECT project, name, branch FROM workspaces WHERE ?1 IS NULL OR project = ?1",
        )?;
        let rows = statement.query_map(params![project], |row| {
            Ok((row.get(0)?, row.get(1)?, row.get(2)?))
        })?;
        for row in rows {
            let (project, name, branch) = row?;
            branches.insert((project, name), (branch, true));
        }
        Ok(branches)
    }

    /// The branches of `project` (of every project when `None`) a pull request from them was
    /// merged, as its forge was last read, by project and branch. A pull request from a fork is
    /// no work of a workspace's branch.
    pub fn merged_branches(&self, project: Option<&str>) -> Result<HashSet<(String, String)>> {
        let mut statement = self.connection.prepare_cached(
            "SELECT project, json_extract(details, '$.head') FROM items \
             WHERE kind = 'pull' AND state = 'merged' \
             AND json_extract(details, '$.cross') IS NOT 1 \
             AND (?1 IS NULL OR project = ?1)",
        )?;
        let rows = statement.query_map(params![project], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, Option<String>>(1)?))
        })?;
        let mut merged = HashSet::new();
        for row in rows {
            if let (project, Some(head)) = row? {
                merged.insert((project, head));
            }
        }
        Ok(merged)
    }

    /// The turns of a session, each once whatever the models it used: its agent and its start and
    /// end, in milliseconds. A judgement of its calls, a compaction of its agents or the memory
    /// writer filing their notes is counted in it but is none of its agents' turns.
    pub fn turns_of_session(&self, session: &str) -> Result<Vec<(String, u64, u64)>> {
        let mut statement = self.connection.prepare_cached(
            "SELECT agent, started_at, ended_at FROM turn_usage WHERE session = ?1 \
             AND coalesce(purpose, '') NOT IN ('judge', 'compaction', 'memory') \
             GROUP BY agent, started_at, ended_at ORDER BY started_at",
        )?;
        let rows = statement.query_map(params![session], |row| {
            Ok((row.get(0)?, row.get(1)?, row.get(2)?))
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// The agent's deliveries `sending` become `sent`: the turn that held them ended.
    pub fn deliveries_taken(&self, agent: &str) -> Result<()> {
        self.connection.execute(
            "UPDATE deliveries SET state = 'sent' WHERE agent = ?1 AND state = 'sending'",
            params![agent],
        )?;
        Ok(())
    }

    /// The agent's deliveries `sending` are queued again: the turn that held them failed. Their
    /// `delivery.given_back` event, when there were some.
    pub fn give_back(&mut self, agent: &str) -> Result<Option<Event>> {
        let transaction = self.connection.transaction()?;
        let event = give_back_in(&transaction, agent)?;
        transaction.commit()?;
        Ok(event)
    }

    /// The wakes `wakes`, subscriptions that came due, are told to their agent by `delivery` and end,
    /// in one transaction: a daemon killed meanwhile loses none, and tells none twice. The events
    /// of it; `None`, nothing changed, when the agent has ended.
    pub fn deliver_wakes(
        &mut self,
        wakes: &[String],
        delivery: &Delivery,
    ) -> Result<Option<Vec<Event>>> {
        let transaction = self.connection.transaction()?;
        let Some(queued) = deliver_in(&transaction, delivery)? else {
            return Ok(None);
        };
        let mut events = vec![queued];
        for wake in wakes {
            transaction.execute("DELETE FROM subscriptions WHERE id = ?1", params![wake])?;
            events.push(append_event(
                &transaction,
                "subscription.ended",
                json!({"agent": delivery.agent, "subscription": wake, "why": "delivered"}),
            )?);
        }
        transaction.commit()?;
        Ok(Some(events))
    }

    /// Every delivery of the agent not sent yet is superseded: it stopped. Their
    /// `delivery.superseded` event, when there were some. Those queued whose id starts with `kept`
    /// wait for the agent to come back: no turn was given them.
    pub fn supersede(&mut self, agent: &str, kept: Option<&str>) -> Result<Option<Event>> {
        let transaction = self.connection.transaction()?;
        let ids: Vec<String> = {
            let mut statement = transaction.prepare_cached(
                "UPDATE deliveries SET state = 'superseded' \
                 WHERE agent = ?1 AND state IN ('queued', 'sending') \
                 AND NOT (state = 'queued' AND ?2 IS NOT NULL \
                 AND substr(id, 1, length(?2)) = ?2) RETURNING id",
            )?;
            statement
                .query_map(params![agent, kept], |row| row.get(0))?
                .collect::<rusqlite::Result<_>>()?
        };
        let event = if ids.is_empty() {
            None
        } else {
            Some(append_agent_event(
                &transaction,
                agent,
                "delivery.superseded",
                json!({"agent": agent, "deliveries": ids}),
            )?)
        };
        transaction.commit()?;
        Ok(event)
    }

    /// The agent's deliveries not sent yet whose ids start with one of `prefixes` are
    /// superseded: a fresh one takes their place. Their `delivery.superseded` event, when there
    /// were some.
    pub fn supersede_like(&mut self, agent: &str, prefixes: &[&str]) -> Result<Option<Event>> {
        let transaction = self.connection.transaction()?;
        let event = supersede_like_in(&transaction, agent, prefixes)?;
        transaction.commit()?;
        Ok(event)
    }

    /// The agents a parent launched, the oldest first.
    pub fn children(&self, parent: &str) -> Result<Vec<Agent>> {
        let mut statement = self.connection.prepare_cached(&format!(
            "SELECT {AGENT_COLUMNS}, {OTHER_ACCOUNTS} FROM agents WHERE parent = ?1 ORDER BY created_at, id"
        ))?;
        let rows = statement.query_map(params![parent], agent_row)?;
        rows.map(|row| row?).collect()
    }

    /// The children of the project that have not ended: what its children cap counts.
    pub fn live_children(&self, project: &str) -> Result<usize> {
        // A child another machine launched here has no parent here (one whose code is on its way
        // counts already), and one an agent of this machine launched on another counts while its
        // parent lives, until its end comes back or nobody can say what became of it (`docs/remote.md`, "Starting a session on another
        // machine").
        let count: u64 = self.connection.query_row(
            "SELECT (SELECT count(*) FROM agents WHERE project = ?1 \
             AND state NOT IN ('ended', 'failed') AND (parent IS NOT NULL OR id IN \
             (SELECT agent FROM launches WHERE way = 'in' AND kind = 'child' AND agent IS NOT NULL))) \
             + (SELECT count(*) FROM launches WHERE way = 'in' AND kind = 'child' \
             AND project = ?1 AND agent IS NULL AND state IN ('held', 'accepted')) \
             + (SELECT count(*) FROM launches JOIN agents ON agents.id = launches.caller \
             WHERE launches.way = 'out' AND launches.kind = 'child' AND launches.project = ?1 \
             AND launches.state NOT IN ('refused', 'ended') \
             AND (launches.agent IS NOT NULL \
             OR launches.launch IN (SELECT id FROM asked_calls)) \
             AND agents.state NOT IN ('ended', 'failed'))",
            params![project],
            |row| row.get(0),
        )?;
        Ok(count as usize)
    }

    /// The replacements of the agent since `since` that count against its limit.
    /// The models a provider's agents offered last, with the version they were read from.
    pub fn provider_models(&self, provider: &str) -> Result<Option<(Option<String>, Value)>> {
        let row: Option<(Option<String>, String)> = self
            .connection
            .query_row(
                "SELECT version, models FROM provider_models WHERE provider = ?1",
                params![provider],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()?;
        row.map(|(version, models)| Ok((version, serde_json::from_str(&models)?)))
            .transpose()
    }

    /// What [`Store::provider_models`] answers, of every provider that listed its models.
    pub fn all_provider_models(&self) -> Result<HashMap<String, (Option<String>, Value)>> {
        let mut statement = self
            .connection
            .prepare("SELECT provider, version, models FROM provider_models")?;
        let rows = statement.query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, Option<String>>(1)?,
                row.get::<_, String>(2)?,
            ))
        })?;
        rows.map(|row| {
            let (provider, version, models) = row?;
            Ok((provider, (version, serde_json::from_str(&models)?)))
        })
        .collect()
    }

    /// Keeps what a provider's agent offered, in place of what was kept.
    pub fn set_provider_models(
        &self,
        provider: &str,
        version: Option<&str>,
        models: &Value,
    ) -> Result<()> {
        self.connection.execute(
            "INSERT INTO provider_models (provider, version, models, updated_at) \
             VALUES (?1, ?2, ?3, ?4) ON CONFLICT (provider) DO UPDATE SET version = ?2, \
             models = ?3, updated_at = ?4",
            params![provider, version, models.to_string(), now_ms()],
        )?;
        Ok(())
    }

    pub fn replacements_since(&self, agent: &str, since: u64) -> Result<usize> {
        let count: u64 = self.connection.query_row(
            "SELECT count(*) FROM agent_replacements WHERE agent = ?1 AND at >= ?2 AND counted",
            params![agent, since],
            |row| row.get(0),
        )?;
        Ok(count as usize)
    }

    /// The agent starts again on its own session after its process died: counted against its
    /// limit as a replacement is, its epoch kept.
    pub fn count_new_start(&self, agent: &str, reason: &str) -> Result<()> {
        self.connection.execute(
            "INSERT INTO agent_replacements (agent, at, epoch, reason, counted) \
             SELECT id, ?2, epoch, ?3, 1 FROM agents WHERE id = ?1",
            params![agent, now_ms(), reason],
        )?;
        Ok(())
    }

    /// A new session of the agent replaces the one it had, with its `agent.replaced` event: its
    /// epoch grows, its ACP session is forgotten (the next process opens a new one), and it
    /// starts again. What its last turn did not take is given back, what its old sessions were
    /// still to be given goes, and what the new one starts from is queued: all in this one write,
    /// so that a daemon killed leaves the old session or the new one whole.
    pub fn renew_agent(&mut self, renewal: &Renewal) -> Result<(Agent, Vec<Event>)> {
        let id = renewal.agent;
        let transaction = self.connection.transaction()?;
        let now = now_ms();
        // The user chose another account since, or the one it had: this one is not taken. What was
        // taken for the session it had waits again.
        if let Some(to) = renewal.to
            && next_in(&transaction, id)?.as_ref() != Some(to.next)
        {
            let events = give_back_in(&transaction, id)?.into_iter().collect();
            transaction.commit()?;
            let agent = self
                .agent(id)?
                .ok_or_else(|| Error::Refused(format!("there is no agent {id}")))?;
            return Ok((agent, events));
        }
        let former = former_in(&transaction, id)?;
        // Read before it changes, kept only if it does: one that ended meanwhile keeps its session.
        let had = match (renewal.to.is_some(), &former) {
            (true, former) => had_in(&transaction, id, former.is_some())?,
            (false, _) => None,
        };
        let had = had.map(|had| Former {
            back: renewal.to.and_then(|to| to.back.clone()),
            ..had
        });
        let mut events = Vec::new();
        events.extend(give_back_in(&transaction, id)?);
        events.extend(supersede_like_in(&transaction, id, renewal.superseded)?);
        let changed = transaction.execute(
            "UPDATE agents SET epoch = epoch + 1, native_id = NULL, state = 'starting', \
             state_reason = ?2, reported_at = NULL, \
             quiet_turns = CASE WHEN quiet_turns = ?5 THEN ?5 ELSE 0 END, \
             waiting_on_answer = CASE WHEN ?4 THEN waiting_on_answer ELSE 0 END, \
             updated_at = ?3 WHERE id = ?1 AND state NOT IN ('ended', 'failed')",
            params![
                id,
                renewal.reason,
                now,
                renewal.keeps_questions,
                WAITS_FOR_ITS_LEAD
            ],
        )?;
        if changed > 0 {
            let epoch: u64 = transaction.query_row(
                "SELECT epoch FROM agents WHERE id = ?1",
                params![id],
                |row| row.get(0),
            )?;
            transaction.execute(
                "INSERT INTO agent_replacements (agent, at, epoch, reason, counted) \
                 VALUES (?1, ?2, ?3, ?4, ?5)",
                params![id, now, epoch, renewal.reason, renewal.counted],
            )?;
            let mut data = json!({"agent": id, "epoch": epoch, "reason": renewal.reason,
                "counted": renewal.counted});
            if renewal.keeps_questions {
                data["questions_kept"] = true.into();
            }
            if let Some(to) = renewal.to {
                data["account"] = to.next.account.as_str().into();
                if let Some(provider) = &to.next.provider {
                    data["provider"] = provider.as_str().into();
                }
            }
            events.push(append_agent_event(
                &transaction,
                id,
                "agent.replaced",
                data,
            )?);
            if let Some(to) = renewal.to {
                events.extend(take_next_in(&transaction, id, to)?);
                transaction.execute(
                    "UPDATE agents SET unopened = 1, former = coalesce(?2, former) WHERE id = ?1",
                    params![id, had.map(|had| serde_json::to_string(&had)).transpose()?],
                )?;
            }
            if let Some(former) = former.filter(|_| renewal.back) {
                return_to_in(&transaction, id, &former)?;
            }
            for delivery in renewal.given {
                events.extend(deliver_in(&transaction, delivery)?);
            }
        }
        transaction.commit()?;
        let agent = self
            .agent(id)?
            .ok_or_else(|| Error::Refused(format!("there is no agent {id}")))?;
        Ok((agent, events))
    }

    /// Asks that the agent run on `next` once its turn ended, or nowhere else any more when it is
    /// there: whether it is to change. `next.provider` names another provider than its own.
    pub fn ask_next(&mut self, id: &str, next: &Next) -> Result<bool> {
        let Some((provider, accounts)) = accounts_in(&self.connection, id)? else {
            return Ok(false);
        };
        let first = crate::provider::DEFAULT_ACCOUNT;
        let there = next.provider.is_none()
            && (next.account.is_empty() || accounts.on(&provider).unwrap_or(first) == next.account);
        self.connection.execute(
            "UPDATE agents SET next_provider = ?2, next_account = ?3 WHERE id = ?1",
            params![id, next.provider, (!there).then_some(&next.account)],
        )?;
        Ok(self.next(id)?.is_some())
    }

    /// Whether the session `native` of the agent knows what it was told: it was given a prompt.
    pub fn told(&self, id: &str, native: &str) -> Result<bool> {
        told_in(&self.connection, id, native)
    }

    /// Whether the session of the agent's last change has never opened.
    pub fn unopened(&self, id: &str) -> Result<bool> {
        Ok(self
            .connection
            .prepare_cached("SELECT unopened FROM agents WHERE id = ?1")?
            .query_row(params![id], |row| row.get(0))
            .optional()?
            .unwrap_or(false))
    }

    /// The agent's session opened.
    pub fn opened(&self, id: &str) -> Result<()> {
        self.connection.execute(
            "UPDATE agents SET unopened = 0 WHERE id = ?1 AND unopened",
            params![id],
        )?;
        Ok(())
    }

    /// What the agent had before its last change, while its new session was told nothing.
    pub fn former(&self, id: &str) -> Result<Option<Former>> {
        former_in(&self.connection, id)
    }

    /// The same, which nothing goes back to any more: its new session was told, or it ended.
    pub fn take_former(&mut self, id: &str) -> Result<Option<Former>> {
        let former = former_in(&self.connection, id)?;
        if former.is_some() {
            self.connection
                .execute("UPDATE agents SET former = NULL WHERE id = ?1", params![id])?;
        }
        Ok(former)
    }

    /// Where the agent is about to run, once its turn ended.
    pub fn next(&self, id: &str) -> Result<Option<Next>> {
        next_in(&self.connection, id)
    }

    /// The agents about to run somewhere else.
    pub fn to_change_account(&self) -> Result<Vec<String>> {
        let mut statement = self
            .connection
            .prepare_cached("SELECT id FROM agents WHERE next_account IS NOT NULL")?;
        let rows = statement.query_map([], |row| row.get(0))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// The agent, which said nothing yet, runs on `to` from now on: no session of its is to be
    /// replaced. What a process that never took it was given waits again.
    pub fn take_next(&mut self, id: &str, to: &Move) -> Result<Vec<Event>> {
        let transaction = self.connection.transaction()?;
        let mut events = Vec::new();
        events.extend(give_back_in(&transaction, id)?);
        if next_in(&transaction, id)?.as_ref() == Some(to.next) {
            transaction.execute(
                "UPDATE agents SET state_reason = NULL WHERE id = ?1 AND state = 'idle'",
                params![id],
            )?;
            events.extend(take_next_in(&transaction, id, to)?);
        }
        transaction.commit()?;
        Ok(events)
    }

    /// An ended or failed root starts again on its own session, with its `agent.resumed` event:
    /// idle, its end and its reason forgotten, its epoch and its session kept. `None` when it is
    /// neither.
    pub fn resume_agent(&mut self, id: &str) -> Result<Option<(Agent, Event)>> {
        let transaction = self.connection.transaction()?;
        let changed = transaction.execute(
            "UPDATE agents SET state = 'idle', state_reason = NULL, ended_at = NULL, \
             reported_at = NULL, quiet_turns = 0, waiting_on_answer = 0, updated_at = ?2 \
             WHERE id = ?1 AND state IN ('ended', 'failed')",
            params![id, now_ms()],
        )?;
        if changed == 0 {
            return Ok(None);
        }
        let event = append_agent_event(&transaction, id, "agent.resumed", json!({"agent": id}))?;
        transaction.commit()?;
        let agent = self
            .agent(id)?
            .ok_or_else(|| Error::Refused(format!("there is no agent {id}")))?;
        Ok(Some((agent, event)))
    }

    /// At most `limit` events numbered after `after`, oldest first.
    pub fn events_after(&self, after: u64, limit: usize) -> Result<Vec<Event>> {
        let mut statement = self.connection.prepare_cached(
            "SELECT seq, at, name, data FROM events WHERE seq > ?1 ORDER BY seq LIMIT ?2",
        )?;
        let rows = statement.query_map(params![after, limit as u64], numbered_event_row)?;
        readable_events(rows)
    }

    /// Every event numbered after `after` whose name is one of `names`, oldest first.
    pub fn events_named(&self, names: &[&str], after: u64) -> Result<Vec<Event>> {
        let marks = vec!["?"; names.len()].join(", ");
        let mut statement = self.connection.prepare(&format!(
            "SELECT seq, at, name, data FROM events INDEXED BY events_by_name \
             WHERE seq > ?1 AND name IN ({marks}) ORDER BY seq"
        ))?;
        let values = std::iter::once(rusqlite::types::Value::from(after as i64)).chain(
            names
                .iter()
                .map(|name| rusqlite::types::Value::from((*name).to_owned())),
        );
        let rows = statement.query_map(rusqlite::params_from_iter(values), event_row)?;
        rows.map(|row| row?).collect()
    }

    /// When the reminders of what is unanswered began (`unanswered_since`): what was asked before
    /// is never reminded.
    pub fn unanswered_since(&self) -> Result<u64> {
        Ok(self
            .connection
            .query_row("SELECT at FROM unanswered_since", [], |row| {
                row.get::<_, i64>(0)
            })
            .optional()?
            .unwrap_or(0) as u64)
    }

    /// The seq and time of the newest event of one of `names`, `None` when there is none.
    pub fn newest_event_of(&self, names: &[&str]) -> Result<Option<(u64, u64)>> {
        let marks = vec!["?"; names.len()].join(", ");
        let found = self.connection.query_row(
            &format!("SELECT max(seq), max(at) FROM events WHERE name IN ({marks})"),
            rusqlite::params_from_iter(names.iter()),
            |row| Ok((row.get::<_, Option<i64>>(0)?, row.get::<_, Option<i64>>(1)?)),
        )?;
        Ok(found
            .0
            .zip(found.1)
            .map(|(seq, at)| (seq as u64, at as u64)))
    }

    /// The last event of that name, read from the end.
    pub fn last_event_named(&self, name: &str) -> Result<Option<Event>> {
        self.connection
            .query_row(
                "SELECT seq, at, name, data FROM events WHERE name = ?1 ORDER BY seq DESC LIMIT 1",
                [name],
                event_row,
            )
            .optional()?
            .transpose()
    }

    /// Keeps a notification, unless one is kept for its `source` already: its id, `None` for a
    /// source seen before.
    pub fn add_notification(&self, new: &NewNotification) -> Result<Option<u64>> {
        Ok(self
            .connection
            .query_row(
                "INSERT INTO notifications (at, kind, source, session, project, workspace, title, \
                 excerpt) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8) \
                 ON CONFLICT (source) DO NOTHING RETURNING id",
                params![
                    new.at,
                    new.kind,
                    new.source,
                    new.session,
                    new.project,
                    new.workspace,
                    new.title,
                    new.excerpt
                ],
                |row| row.get(0),
            )
            .optional()?)
    }

    /// The notifications, oldest first: with `after`, the first `limit` numbered after it;
    /// without, the last `limit` of all. `unread` leaves out those read.
    pub fn notifications(
        &self,
        after: Option<u64>,
        limit: usize,
        unread: bool,
    ) -> Result<Vec<Notification>> {
        let filter = if unread { "AND read_at IS NULL" } else { "" };
        let columns =
            "id, at, kind, session, project, workspace, title, excerpt, read_at, resolved, source";
        let found = match after {
            Some(after) => {
                let mut statement = self.connection.prepare(&format!(
                    "SELECT {columns} FROM notifications WHERE id > ?1 {filter} \
                     ORDER BY id LIMIT ?2"
                ))?;
                statement
                    .query_map(params![after, limit as i64], notification_row)?
                    .collect::<rusqlite::Result<Vec<_>>>()?
            }
            None => {
                let mut statement = self.connection.prepare(&format!(
                    "SELECT {columns} FROM notifications WHERE 1 = 1 {filter} \
                     ORDER BY id DESC LIMIT ?1"
                ))?;
                let mut found = statement
                    .query_map(params![limit as i64], notification_row)?
                    .collect::<rusqlite::Result<Vec<_>>>()?;
                found.reverse();
                found
            }
        };
        Ok(found)
    }

    /// The bots with a message the user has not seen, each with when the newest one came.
    pub fn unread_told(&self) -> Result<std::collections::BTreeMap<String, u64>> {
        let mut statement = self.connection.prepare_cached(
            "SELECT session, MAX(at) FROM notifications \
             WHERE kind = 'told' AND read_at IS NULL AND session IS NOT NULL GROUP BY session",
        )?;
        let rows = statement.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// The notifications numbered `ids`, oldest first, each with its `source` (what it is about:
    /// `request:3`), which the rows say no more of.
    pub fn notifications_of(&self, ids: &[u64]) -> Result<Vec<(Notification, String)>> {
        let mut found = Vec::new();
        let mut statement = self.connection.prepare(
            "SELECT id, at, kind, session, project, workspace, title, excerpt, read_at, resolved, \
             source FROM notifications WHERE id = ?1",
        )?;
        for id in ids {
            let row = statement
                .query_row([id], |row| {
                    Ok((notification_row(row)?, row.get::<_, String>(10)?))
                })
                .optional()?;
            found.extend(row);
        }
        found.sort_by_key(|(row, _)| row.id);
        Ok(found)
    }

    /// The source of each notification numbered after `after`, with the notification: what the
    /// desktop is told of the new ones.
    pub fn notifications_since(
        &self,
        after: u64,
        limit: usize,
    ) -> Result<Vec<(Notification, String)>> {
        let mut statement = self.connection.prepare(
            "SELECT id, at, kind, session, project, workspace, title, excerpt, read_at, resolved, \
             source FROM notifications WHERE id > ?1 ORDER BY id LIMIT ?2",
        )?;
        let found = statement
            .query_map(params![after, limit as i64], |row| {
                Ok((notification_row(row)?, row.get::<_, String>(10)?))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(found)
    }

    /// The number of the last notification kept, 0 when none was.
    pub fn last_notification(&self) -> Result<u64> {
        Ok(self.connection.query_row(
            "SELECT coalesce(max(id), 0) FROM notifications",
            [],
            |row| row.get(0),
        )?)
    }

    /// How many notifications are unread: those that wait for the user, and the others.
    pub fn unread_notifications(&self) -> Result<(usize, usize)> {
        let waits = notification::NEEDS_YOU
            .iter()
            .map(|kind| format!("'{kind}'"))
            .collect::<Vec<_>>()
            .join(", ");
        let count = |wait: bool| -> Result<usize> {
            Ok(self.connection.query_row(
                &format!(
                    "SELECT count(*) FROM notifications WHERE read_at IS NULL \
                     AND kind {} IN ({waits})",
                    if wait { "" } else { "NOT" }
                ),
                [],
                |row| row.get(0),
            )?)
        };
        Ok((count(true)?, count(false)?))
    }

    /// Marks notifications read at `now`: the numbers of those that changed.
    pub fn read_notifications(&self, which: notification::Which, now: u64) -> Result<Vec<u64>> {
        // `?1` is the time; what selects the rows numbers its own from `?2`.
        let (condition, mut values): (String, Vec<rusqlite::types::Value>) = match which {
            notification::Which::All => ("1 = 1".into(), Vec::new()),
            notification::Which::Session(session) => {
                ("session = ?2".into(), vec![session.to_owned().into()])
            }
            notification::Which::Ids(ids) => {
                let marks: Vec<String> = (0..ids.len()).map(|n| format!("?{}", n + 2)).collect();
                (
                    format!("id IN ({})", marks.join(", ")),
                    ids.iter().map(|id| (*id as i64).into()).collect(),
                )
            }
        };
        values.insert(0, (now as i64).into());
        let mut statement = self.connection.prepare(&format!(
            "UPDATE notifications SET read_at = ?1 WHERE read_at IS NULL AND {condition} \
             RETURNING id"
        ))?;
        let mut changed = statement
            .query_map(rusqlite::params_from_iter(values), |row| {
                row.get::<_, u64>(0)
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        changed.sort_unstable();
        Ok(changed)
    }

    /// The number of the notification of `source`.
    pub fn notification_of(&self, source: &str) -> Result<Option<u64>> {
        Ok(self
            .connection
            .query_row(
                "SELECT id FROM notifications WHERE source = ?1",
                params![source],
                |row| row.get(0),
            )
            .optional()?)
    }

    /// The notification of `source` is `session`'s from now on: the page it was kept for is gone.
    pub fn move_notification(&self, source: &str, session: &str) -> Result<()> {
        self.connection.execute(
            "UPDATE notifications SET session = ?2 WHERE source = ?1",
            params![source, session],
        )?;
        Ok(())
    }

    /// The notification of `source` says `title` now, waiting and unread again: its number,
    /// `None` when there is no such row or it says so already.
    pub fn renew_notification(&self, source: &str, title: &str) -> Result<Option<u64>> {
        Ok(self
            .connection
            .query_row(
                "UPDATE notifications SET title = ?2, resolved = 0, read_at = NULL \
                 WHERE source = ?1 AND (title <> ?2 OR resolved = 1) RETURNING id",
                params![source, title],
                |row| row.get(0),
            )
            .optional()?)
    }

    /// What answered the notification of `source` resolves it, and reads it: its number, `None`
    /// when there is no such row or it was resolved already.
    pub fn resolve_notification(&self, source: &str, now: u64) -> Result<Option<u64>> {
        Ok(self
            .connection
            .query_row(
                "UPDATE notifications SET resolved = 1, read_at = coalesce(read_at, ?2) \
                 WHERE source = ?1 AND resolved = 0 RETURNING id",
                params![source, now],
                |row| row.get(0),
            )
            .optional()?)
    }

    /// The notification of `source` waits for nothing, and is left as unread as it was: it says
    /// something to the user, and asks nothing.
    pub fn close_notification(&self, source: &str) -> Result<()> {
        self.connection.execute(
            "UPDATE notifications SET resolved = 1 WHERE source = ?1",
            params![source],
        )?;
        Ok(())
    }

    /// The notification of `source` waits for its answer again, read as it was: its number when it
    /// was resolved.
    pub fn reopen_notification(&self, source: &str) -> Result<Option<u64>> {
        Ok(self
            .connection
            .query_row(
                "UPDATE notifications SET resolved = 0 WHERE source = ?1 AND resolved = 1 \
                 RETURNING id",
                [source],
                |row| row.get(0),
            )
            .optional()?)
    }

    /// The sources of the notifications of `kind` still waiting for their answer.
    pub fn unresolved_notifications(&self, kind: &str) -> Result<Vec<String>> {
        let mut statement = self.connection.prepare(
            "SELECT source FROM notifications WHERE kind = ?1 AND resolved = 0 ORDER BY id",
        )?;
        let found = statement
            .query_map([kind], |row| row.get(0))?
            .collect::<rusqlite::Result<Vec<String>>>()?;
        Ok(found)
    }

    /// Forgets the notifications older than 30 days and those read older than a day, but one that
    /// still waits for the user's answer (#2217), then all but
    /// the newest 1,000: how many went.
    pub fn prune_notifications(&self, now: u64) -> Result<usize> {
        let oldest = now.saturating_sub(notification::KEPT_DAYS * 24 * 3_600_000);
        let read = now.saturating_sub(notification::READ_KEPT_MS);
        let old = self.connection.execute(
            &format!(
                "DELETE FROM notifications \
                 WHERE (at < ?1 OR (read_at IS NOT NULL AND at < ?2)) AND NOT ({})",
                still_waits()
            ),
            [oldest, read],
        )?;
        let many = self.connection.execute(
            "DELETE FROM notifications WHERE id NOT IN \
             (SELECT id FROM notifications ORDER BY id DESC LIMIT ?1)",
            [notification::KEPT_ROWS as i64],
        )?;
        Ok(old + many)
    }

    /// The last event the notifications were made of, `None` before the first.
    pub fn notification_cursor(&self) -> Result<Option<u64>> {
        Ok(self
            .connection
            .query_row(
                "SELECT seq FROM notification_cursor WHERE id = 1",
                [],
                |row| row.get(0),
            )
            .optional()?)
    }

    /// Moves the cursor to `seq`, never back: two readers that each read an older cursor leave
    /// the furthest.
    pub fn set_notification_cursor(&self, seq: u64) -> Result<()> {
        self.connection.execute(
            "INSERT INTO notification_cursor (id, seq) VALUES (1, ?1) \
             ON CONFLICT (id) DO UPDATE SET seq = max(seq, excluded.seq)",
            [seq],
        )?;
        Ok(())
    }

    /// One more notification held by the quiet hours or Do not disturb.
    pub fn hold_notification(&self) -> Result<()> {
        self.connection.execute(
            "INSERT INTO notification_held (id, count) VALUES (1, 1) \
             ON CONFLICT (id) DO UPDATE SET count = count + 1",
            [],
        )?;
        Ok(())
    }

    /// How many notifications were held since the last ring, and none from now on.
    pub fn take_held_notifications(&self) -> Result<usize> {
        Ok(self
            .connection
            .query_row(
                "DELETE FROM notification_held WHERE id = 1 RETURNING count",
                [],
                |row| row.get(0),
            )
            .optional()?
            .unwrap_or(0))
    }

    /// Whether the rows of what waited for the user at the upgrade were made.
    pub fn notifications_seeded(&self) -> Result<bool> {
        Ok(self
            .connection
            .query_row(
                "SELECT seeded FROM notification_cursor WHERE id = 1",
                [],
                |row| row.get::<_, bool>(0),
            )
            .optional()?
            .unwrap_or(false))
    }

    pub fn set_notifications_seeded(&self) -> Result<()> {
        self.connection.execute(
            "UPDATE notification_cursor SET seeded = 1 WHERE id = 1 AND seeded = 0",
            [],
        )?;
        Ok(())
    }

    /// Keeps a new finding with its first occurrence: its id.
    pub fn add_finding(
        &mut self,
        kind: finding::Kind,
        title: &str,
        expected: &str,
        first: &finding::NewOccurrence,
    ) -> Result<u64> {
        let transaction = self.connection.transaction()?;
        transaction.execute(
            "INSERT INTO findings (kind, title, expected) VALUES (?1, ?2, ?3)",
            params![kind.name(), title, expected],
        )?;
        let id = transaction.last_insert_rowid() as u64;
        add_occurrence_row(&transaction, id, first)?;
        transaction.commit()?;
        Ok(id)
    }

    /// Adds an occurrence to a finding: `None` when there is no such finding.
    pub fn add_occurrence(
        &mut self,
        finding: u64,
        occurrence: &finding::NewOccurrence,
    ) -> Result<Option<u64>> {
        let transaction = self.connection.transaction()?;
        let known = transaction
            .query_row(
                "SELECT 1 FROM findings WHERE id = ?1",
                [finding],
                |_| Ok(()),
            )
            .optional()?;
        if known.is_none() {
            return Ok(None);
        }
        let id = add_occurrence_row(&transaction, finding, occurrence)?;
        transaction.commit()?;
        Ok(Some(id))
    }

    /// Every finding, the oldest first, each with its occurrences in the order they came.
    pub fn findings(&self) -> Result<Vec<Finding>> {
        let mut found = self
            .connection
            .prepare("SELECT id, title, expected, filed, kind FROM findings ORDER BY id")?;
        let mut all: Vec<Finding> = found
            .query_map([], |row| {
                Ok(Finding {
                    id: row.get(0)?,
                    title: row.get(1)?,
                    expected: row.get(2)?,
                    count: 0,
                    first_at: 0,
                    last_at: 0,
                    filed: row.get(3)?,
                    // Only a kind's own name is ever written.
                    kind: finding::Kind::of(&row.get::<_, String>(4)?).unwrap_or_default(),
                    occurrences: Vec::new(),
                })
            })?
            .collect::<std::result::Result<_, _>>()?;
        let mut rows = self.connection.prepare(
            "SELECT finding, id, at, session, called, happened, differs, task \
             FROM finding_occurrences ORDER BY id",
        )?;
        let occurrences = rows.query_map([], |row| {
            Ok((
                row.get::<_, u64>(0)?,
                finding::Occurrence {
                    id: row.get(1)?,
                    at: row.get(2)?,
                    session: row.get(3)?,
                    called: row.get(4)?,
                    happened: row.get(5)?,
                    differs: row.get(6)?,
                    task: row.get(7)?,
                },
            ))
        })?;
        for row in occurrences {
            let (of, occurrence) = row?;
            if let Some(finding) = all.iter_mut().find(|finding| finding.id == of) {
                finding.occurrences.push(occurrence);
            }
        }
        for finding in &mut all {
            finding.count = finding.occurrences.len();
            finding.first_at = finding.occurrences.first().map_or(0, |o| o.at);
            finding.last_at = finding.occurrences.last().map_or(0, |o| o.at);
        }
        Ok(all)
    }

    /// Marks a finding filed, with the address of its issue: whether there was such a finding.
    pub fn file_finding(&self, id: u64, issue: &str) -> Result<bool> {
        Ok(self.connection.execute(
            "UPDATE findings SET filed = ?2 WHERE id = ?1",
            params![id, issue],
        )? > 0)
    }

    /// Whether `prune_notifications` would forget any: read, so that a keeper with nothing to do
    /// writes nothing.
    pub fn prunable_notifications(&self, now: u64) -> Result<bool> {
        let oldest = now.saturating_sub(notification::KEPT_DAYS * 24 * 3_600_000);
        let read = now.saturating_sub(notification::READ_KEPT_MS);
        Ok(self.connection.query_row(
            &format!(
                "SELECT EXISTS (SELECT 1 FROM notifications \
                 WHERE (at < ?1 OR (read_at IS NOT NULL AND at < ?3)) AND NOT ({})) \
                 OR (SELECT count(*) FROM notifications) > ?2",
                still_waits()
            ),
            params![oldest, notification::KEPT_ROWS as i64, read],
            |row| row.get(0),
        )?)
    }

    /// How many rows were written since the store was opened: what a reader at rest checks
    /// it leaves alone.
    pub fn changes_made(&self) -> u64 {
        self.connection.total_changes()
    }

    /// The number of the last event, 0 when there is none.
    pub fn last_seq(&self) -> Result<u64> {
        let seq: Option<u64> = self
            .connection
            .query_row("SELECT max(seq) FROM events", [], |row| row.get(0))
            .optional()?
            .flatten();
        Ok(seq.unwrap_or(0))
    }

    /// Brings the tables of the extension `name` up to date: `migrations` applied in order, those
    /// already applied never twice, as the store's own are. A migration is never edited once
    /// released.
    pub fn migrate_extension(&mut self, name: &str, migrations: &[&str]) -> Result<()> {
        let prefix = prefix_of(name)?;
        let transaction = self
            .connection
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let applied: usize = transaction
            .query_row(
                "SELECT applied FROM extension_migrations WHERE name = ?1",
                [name],
                |row| row.get(0),
            )
            .optional()?
            .unwrap_or(0);
        if applied > migrations.len() {
            return Err(Error::Refused(format!(
                "the store's tables of {name} are at schema {applied}, made by a newer Flottille \
                 than this one (schema {})",
                migrations.len()
            )));
        }
        {
            let confinement = Confinement::enter(&transaction, &self.confined, prefix)?;
            for migration in &migrations[applied..] {
                transaction.execute_batch(migration)?;
            }
            confinement.check(&transaction)?;
        }
        transaction.execute(
            "INSERT INTO extension_migrations (name, applied) VALUES (?1, ?2) \
             ON CONFLICT (name) DO UPDATE SET applied = excluded.applied",
            params![name, migrations.len()],
        )?;
        transaction.commit()?;
        Ok(())
    }

    /// What `read` reads of the tables of the extension `name`, confined as in its space, in a
    /// transaction that keeps nothing: never a write lock taken to read.
    pub fn read_space<T>(
        &self,
        name: &str,
        read: impl FnOnce(&Connection) -> Result<T>,
    ) -> Result<T> {
        let prefix = prefix_of(name)?;
        let transaction = self.connection.unchecked_transaction()?;
        let confinement = Confinement::enter(&transaction, &self.confined, prefix)?;
        let read = read(&transaction);
        // Before the transaction, rolled back outside the confinement.
        drop(confinement);
        drop(transaction);
        read
    }

    /// The space of the extension `name`: one transaction over its own tables, in which its events
    /// are stored with the change they say. Nothing is kept unless it is committed.
    pub fn space(&mut self, name: &str) -> Result<Space<'_>> {
        let prefix = prefix_of(name)?;
        let transaction = self.connection.transaction()?;
        Ok(Space {
            confinement: Confinement::enter(&transaction, &self.confined, prefix)?,
            transaction,
        })
    }
}

/// The prefix of the tables of the extension `name`. A name is letters and digits only: were `a`
/// and `a_b` both names, `ext_a_b_notes` would be in the space of each.
fn prefix_of(name: &str) -> Result<String> {
    if name.is_empty()
        || !name
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit())
    {
        return Err(Error::Refused(format!(
            "{name:?}: an extension's name is lower-case letters and digits only"
        )));
    }
    Ok(format!("ext_{name}_"))
}

/// What an extension may do while it is confined (`docs/extensions.md`, "Data"): make, change,
/// read and write its own tables, `ext_<name>_…`, and nothing else. The core's tables and another
/// extension's are refused, as are views (SQLite does not check what a view reads when it is made),
/// pragmas, attachments and the end of the transaction.
fn within(prefix: &str, context: &AuthContext<'_>) -> Authorization {
    let own = |name: &str| name.to_ascii_lowercase().starts_with(prefix);
    // Making or dropping a table reads and writes the schema's table, which holds no data and
    // which SQLite never lets a statement write by itself while `writable_schema` is off; pragmas
    // are refused.
    // Renaming one rewrites the temporary schema's table as well.
    let own_or_schema =
        |name: &str| own(name) || name == "sqlite_master" || name == "sqlite_temp_master";
    // Renaming or dropping a table with `AUTOINCREMENT` finds and writes its row of
    // `sqlite_sequence`, which also holds the core's counters: those are checked unchanged before anything is kept
    // (`Confinement::check`).
    let own_or_internal = |name: &str| own_or_schema(name) || name == "sqlite_sequence";
    let allowed = match context.action {
        AuthAction::CreateTable { table_name }
        | AuthAction::DropTable { table_name }
        | AuthAction::AlterTable { table_name, .. } => own(table_name),
        // `ALTER TABLE` checks the table it changed with `pragma_quick_check`.
        AuthAction::Read { table_name, .. } => {
            own_or_internal(table_name) || table_name == "pragma_quick_check"
        }
        AuthAction::Pragma {
            pragma_name: "quick_check",
            pragma_value: Some(table_name),
        } => own(table_name),
        AuthAction::Insert { table_name }
        | AuthAction::Update { table_name, .. }
        | AuthAction::Delete { table_name } => own_or_internal(table_name),
        // The index SQLite makes for a table's own `PRIMARY KEY` or `UNIQUE` is named by it.
        AuthAction::CreateIndex {
            index_name,
            table_name,
        }
        | AuthAction::DropIndex {
            index_name,
            table_name,
        } => {
            own(table_name)
                && (own(index_name)
                    || index_name.starts_with(&format!("sqlite_autoindex_{table_name}_")))
        }
        AuthAction::CreateTrigger {
            trigger_name: name,
            table_name,
        }
        | AuthAction::DropTrigger {
            trigger_name: name,
            table_name,
        } => own(name) && own(table_name),
        // Renaming a table rebuilds its indexes, all of them the space's.
        AuthAction::Reindex { index_name } => own(index_name),
        AuthAction::Select | AuthAction::Function { .. } | AuthAction::Recursive => true,
        _ => false,
    };
    if allowed {
        Authorization::Allow
    } else {
        Authorization::Deny
    }
}

/// Held while the connection is confined to an extension's space; lifted when dropped.
struct Confinement {
    confined: Confined,
    prefix: String,
    /// What is not the extension's, as it was when the core last let go: the schema of every
    /// other table and the counters of `sqlite_sequence`.
    outside: RefCell<Vec<String>>,
}

impl Confinement {
    fn enter(connection: &Connection, confined: &Confined, prefix: String) -> Result<Confinement> {
        // A statement is authorized when it is prepared: none prepared outside the space is kept
        // for it to run.
        connection.flush_prepared_statement_cache();
        let outside = RefCell::new(outside(connection, &prefix)?);
        let confinement = Confinement {
            confined: Arc::clone(confined),
            prefix,
            outside,
        };
        confinement.set(Some(confinement.prefix.clone()));
        Ok(confinement)
    }

    fn set(&self, prefix: Option<String>) {
        *self.confined.lock().unwrap_or_else(PoisonError::into_inner) = prefix;
    }

    /// Refuses what the authorizer cannot see: a table renamed out of the space (it is told the old
    /// name alone), a core counter written, and a table of the space that references one outside
    /// it, which a deletion of the core would cascade into, running its triggers unconfined.
    fn check(&self, connection: &Connection) -> Result<()> {
        self.set(None);
        let found = self.found(connection);
        self.set(Some(self.prefix.clone()));
        found
    }

    fn found(&self, connection: &Connection) -> Result<()> {
        if outside(connection, &self.prefix)? != *self.outside.borrow() {
            return Err(Error::Refused(format!(
                "an extension changed what is not its own: only tables {}… are its",
                self.prefix
            )));
        }
        let references: Vec<(String, String)> = connection
            .prepare(
                "SELECT t.name, f.\"table\" FROM sqlite_master t, pragma_foreign_key_list(t.name) f \
                 WHERE t.type = 'table'",
            )?
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
            .collect::<rusqlite::Result<_>>()?;
        let own = |name: &str| name.to_ascii_lowercase().starts_with(&self.prefix);
        if let Some((table, target)) = references
            .iter()
            .find(|(table, target)| own(table) && !own(target))
        {
            return Err(Error::Refused(format!(
                "{table} references {target}: a table of an extension references its own alone"
            )));
        }
        Ok(())
    }

    /// Runs `f` as the core, outside the confinement, once what the extension did is checked; what
    /// the core changes there is the new state to check against, even when `f` fails after a
    /// write, so that it is never taken for the extension's.
    fn lifted<T>(&self, connection: &Connection, f: impl FnOnce() -> Result<T>) -> Result<T> {
        self.check(connection)?;
        self.set(None);
        let result = f();
        let taken = outside(connection, &self.prefix);
        self.set(Some(self.prefix.clone()));
        *self.outside.borrow_mut() = taken?;
        result
    }
}

/// The schema of every table that is not the space's, its indexes and triggers, and the counters
/// of `sqlite_sequence` that are not the space's, read as the core.
fn outside(connection: &Connection, prefix: &str) -> Result<Vec<String>> {
    let rows: Vec<(String, String)> = connection
        .prepare(
            "SELECT tbl_name, type || ' ' || name || ' ' || ifnull(sql, '') FROM sqlite_master \
             UNION ALL SELECT name, 'sequence ' || name || ' ' || seq FROM sqlite_sequence \
             ORDER BY 2",
        )?
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?;
    Ok(rows
        .into_iter()
        .filter(|(table, _)| !table.to_ascii_lowercase().starts_with(prefix))
        .map(|(_, row)| row)
        .collect())
}

impl Drop for Confinement {
    fn drop(&mut self) {
        self.set(None);
    }
}

/// An extension's change to its own tables and its events, written together or not at all.
pub struct Space<'a> {
    // Declared first, so dropped first: the rollback runs outside the confinement.
    confinement: Confinement,
    transaction: rusqlite::Transaction<'a>,
}

impl Space<'_> {
    /// Its tables, read and written by the extension alone.
    pub fn tables(&self) -> &Connection {
        &self.transaction
    }

    pub fn append_event(&self, name: &str, data: Value) -> Result<Event> {
        self.confinement.lifted(&self.transaction, || {
            append_event(&self.transaction, name, data)
        })
    }

    /// The composer command being run, if one is, did its work with this change: it is not run
    /// again (`Store::take_command`).
    pub fn command_done(&self) -> Result<()> {
        self.confinement
            .lifted(&self.transaction, || commands::done(&self.transaction))
    }

    pub fn commit(self) -> Result<()> {
        let Space {
            confinement,
            transaction,
        } = self;
        let checked = confinement.check(&transaction);
        // Before the transaction, kept or rolled back outside the confinement.
        drop(confinement);
        checked?;
        Ok(transaction.commit()?)
    }
}

/// Keeps `outgoing` after the messages kept before it; one of an id kept already is not kept again.
fn insert_outgoing(connection: &Connection, outgoing: &Outgoing) -> Result<()> {
    connection.execute(
        "INSERT OR IGNORE INTO outbox (id, machine, name, launch, message, back, at) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        params![
            outgoing.id,
            outgoing.machine,
            outgoing.name,
            outgoing.launch,
            outgoing.message.to_string(),
            outgoing.back,
            outgoing.at as i64,
        ],
    )?;
    Ok(())
}

/// Records a launch, in place of the one of the same name with the same machine: a launch `in`
/// already recorded keeps its workspace, its name and its id, as `place_launch` alone writes them.
/// A launch `out` the user's answer settled (`decide_launch`) is never made held again by the
/// record of its place, which may come after that answer.
fn insert_launch(connection: &Connection, launch: &Launch) -> Result<()> {
    connection.execute(
        "INSERT INTO launches (way, machine, launch, caller, kind, project, state, request, \
         agent, workspace, workspace_id, asked, at) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13) \
         ON CONFLICT (way, machine, launch) DO UPDATE SET caller = excluded.caller, \
         kind = excluded.kind, project = excluded.project, \
         state = CASE WHEN launches.way = 'out' AND excluded.state IN ('held', 'accepted') \
         AND launches.state IN ('started', 'refused', 'ended') THEN launches.state \
         ELSE excluded.state END, \
         request = excluded.request, agent = excluded.agent, \
         workspace = CASE WHEN launches.way = 'in' THEN launches.workspace \
         ELSE excluded.workspace END, asked = excluded.asked, at = excluded.at",
        params![
            launch.way,
            launch.machine,
            launch.launch,
            launch.caller,
            launch.kind,
            launch.project,
            launch.state,
            launch.request.map(|n| n as i64),
            launch.agent,
            launch.workspace,
            launch.workspace_id,
            serde_json::to_string(&launch.asked)?,
            launch.at as i64,
        ],
    )?;
    Ok(())
}

/// The launches made of the workspace `workspace`, removed now, no longer name it: a workspace
/// made later may take its name and its id.
fn forget_launches_workspace(connection: &Connection, workspace: i64) -> Result<()> {
    connection.execute(
        "UPDATE launches SET workspace = NULL, workspace_id = NULL WHERE workspace_id = ?1",
        params![workspace],
    )?;
    Ok(())
}

fn append_event(connection: &Connection, name: &str, data: Value) -> Result<Event> {
    let at = now_ms();
    let text = serde_json::to_string(&data)?;
    let seq: u64 = connection.query_row(
        "INSERT INTO events (at, name, data) VALUES (?1, ?2, ?3) RETURNING seq",
        params![at, name, text],
        |row| row.get(0),
    )?;
    served::mark(connection)?;
    Ok(Event {
        seq,
        at,
        name: name.to_owned(),
        data,
    })
}

/// `request` as its event says it: the routine it is asked for beside it, when a run a bot leads
/// asks it ([`Store::asks_for_routine`]).
fn asked_event(connection: &Connection, request: &Request) -> Result<Value> {
    let mut said = request.to_event();
    if let Some(routine) = routines::asks_for_routine(connection, &request.agent)? {
        said["routine"] = routine;
    }
    Ok(said)
}

fn append_agent_event(
    connection: &Connection,
    agent: &str,
    name: &str,
    data: Value,
) -> Result<Event> {
    let event = append_event(connection, name, data)?;
    connection.execute(
        "INSERT INTO agent_events (seq, agent, name) VALUES (?1, ?2, ?3)",
        params![event.seq, agent, name],
    )?;
    if name == "agent.turn_ended" {
        connection.execute(
            "UPDATE agents SET exchanged_at = ?2 WHERE id = ?1",
            params![agent, event.at],
        )?;
    }
    // The turn each delivery went into: the one its prompt starts, or the one that runs when a
    // call's answer brought it.
    if name == "agent.prompted" {
        connection
            .prepare_cached(
                "UPDATE deliveries SET turn = ?2 WHERE agent = ?1 \
                 AND id IN (SELECT value FROM json_each(?3))",
            )?
            .execute(params![
                agent,
                event.seq,
                event.data["deliveries"].to_string()
            ])?;
    } else if name == "delivery.sent" && event.data["how"] != "prompt" {
        connection
            .prepare_cached(
                "UPDATE deliveries SET turn = (SELECT max(seq) FROM agent_events \
                 WHERE agent = ?1 AND name = 'agent.prompted') WHERE agent = ?1 \
                 AND id IN (SELECT value FROM json_each(?2))",
            )?
            .execute(params![agent, event.data["deliveries"].to_string()])?;
    }
    Ok(event)
}

/// An exception of `agent`'s from `rule, why, request, granted_at, repository, branch, pull,
/// head, blocks`.
fn exception_row(agent: &str, row: &rusqlite::Row) -> rusqlite::Result<Exception> {
    Ok(Exception {
        agent: agent.to_owned(),
        rule: row.get(0)?,
        why: row.get(1)?,
        request: row.get(2)?,
        granted_at: row.get(3)?,
        scope: Scope {
            repository: row.get(4)?,
            branch: row.get(5)?,
            pull: row.get(6)?,
            head: row.get(7)?,
            blocks: row.get(8)?,
        },
    })
}

/// The condition of a notification that still waits for the user's answer.
fn still_waits() -> String {
    let kinds: Vec<String> = notification::NEEDS_YOU
        .iter()
        .map(|kind| format!("'{kind}'"))
        .collect();
    format!("resolved = 0 AND kind IN ({})", kinds.join(", "))
}

fn notification_row(row: &rusqlite::Row) -> rusqlite::Result<Notification> {
    let kind: String = row.get(2)?;
    let source: String = row.get(10)?;
    let kind_told = kind == "told";
    Ok(Notification {
        id: row.get(0)?,
        at: row.get(1)?,
        needs_you: notification::NEEDS_YOU.contains(&kind.as_str()),
        kind,
        session: row.get(3)?,
        project: row.get(4)?,
        workspace: row.get(5)?,
        title: row.get(6)?,
        excerpt: row.get(7)?,
        read_at: row.get(8)?,
        resolved: row.get::<_, i64>(9)? != 0,
        request: source
            .strip_prefix("request:")
            .and_then(|number| number.parse().ok()),
        link: source
            .strip_prefix(notification::INCIDENT)
            .map(str::to_owned),
        event: match kind_told {
            true => source
                .strip_prefix("event:")
                .and_then(|seq| seq.parse().ok()),
            false => None,
        },
        question: source
            .strip_prefix("question:")
            .and_then(|of| of.rsplit(':').next()?.parse().ok()),
    })
}

/// The seeds of [`Store::live_tree_agents`]: the agents of this machine not in a final state.
const LIVE_SEEDS: &str = "SELECT id FROM agents WHERE state NOT IN ('ended', 'failed') AND id NOT LIKE '%@%' \
     AND id NOT IN (SELECT id FROM bots)";

/// The query of [`Store::agents_below`]: each step follows the children of what it reached, and
/// the sessions its agents lead.
fn agents_below_sql(seeds: &str) -> String {
    format!(
        "WITH RECURSIVE tree(id) AS ({seeds} UNION \
         SELECT a.id FROM agents a JOIN tree t ON a.parent = t.id \
         OR (a.led = 1 AND a.launched_by = t.id AND a.id NOT LIKE '%@%' \
         AND (a.parent IS NULL OR a.parent LIKE '%@%'))) \
         SELECT {AGENT_COLUMNS}, {OTHER_ACCOUNTS} FROM agents WHERE id IN (SELECT id FROM tree) \
         ORDER BY created_at, id"
    )
}

/// A page of an agent's events. What it says of the page is of the rows read: one that cannot be
/// read is not among its `events`, and counts all the same.
#[derive(Debug, Default)]
pub struct EventPage {
    pub events: Vec<Event>,
    /// Whether there are others past it.
    pub more: bool,
    /// The number of its last row in the order it was read: where the next page starts.
    pub end: Option<u64>,
}

/// An event's row with its number, for [`readable_events`].
fn numbered_event_row(row: &rusqlite::Row) -> rusqlite::Result<(u64, Result<Event>)> {
    Ok((row.get(0)?, event_row(row)?))
}

/// The events of `rows` that can be read: one that cannot is passed, said once by its number, so
/// that the page of the others never fails for it and every client goes on after it (#2143).
fn readable_events(
    rows: impl Iterator<Item = rusqlite::Result<(u64, Result<Event>)>>,
) -> Result<Vec<Event>> {
    let mut events = Vec::new();
    for row in rows {
        match row? {
            (_, Ok(event)) => events.push(event),
            (seq, Err(error)) => {
                eprintln!("flottille: the event {seq} cannot be read, it is passed: {error}")
            }
        }
    }
    Ok(events)
}

/// The first `limit` rows of `rows`, asked with one more: those that can be read, as
/// [`readable_events`], and what the rows say of the page.
fn event_page(
    mut rows: impl Iterator<Item = rusqlite::Result<(u64, Result<Event>)>>,
    limit: usize,
) -> Result<EventPage> {
    let mut end = None;
    let events = readable_events(rows.by_ref().take(limit).inspect(|row| {
        if let Ok((seq, _)) = row {
            end = Some(*seq);
        }
    }))?;
    Ok(EventPage {
        events,
        more: rows.next().transpose()?.is_some(),
        end,
    })
}

fn event_row(row: &rusqlite::Row) -> rusqlite::Result<Result<Event>> {
    let (seq, at, name, data): (u64, u64, String, String) =
        (row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?);
    Ok(serde_json::from_str(&data)
        .map(|data| Event {
            seq,
            at,
            name,
            data,
        })
        .map_err(Error::from))
}

fn run_row(row: &rusqlite::Row) -> rusqlite::Result<Result<Run>> {
    let state: String = row.get(5)?;
    let folder: String = row.get(4)?;
    let Some(state) = RunState::parse(&state) else {
        return Ok(Err(Error::Refused(format!(
            "the store holds a run in an unknown state {state}"
        ))));
    };
    Ok(Ok(Run {
        id: row.get(0)?,
        agent: row.get(1)?,
        name: row.get(2)?,
        line: row.get(3)?,
        folder: folder.into(),
        state,
        exit_code: row.get(6)?,
        signal: row.get(7)?,
        started_at: row.get(8)?,
        ended_at: row.get(9)?,
        output: row.get(10)?,
        dismissed: row.get(11)?,
        project: row.get(12)?,
        ready: row
            .get::<_, Option<String>>(13)?
            .and_then(|ready| Readiness::parse(&ready)),
        url: row.get(14)?,
        url_error: row.get(15)?,
        workspace: row.get(16)?,
        by_user: row.get(17)?,
    }))
}

/// A stored request's JSON columns: arguments, shown, reasons, forwards and says.
type RequestParts = (
    Value,
    Value,
    Vec<String>,
    Vec<Forward>,
    Vec<String>,
    Option<Judgement>,
);

fn request_row(row: &rusqlite::Row) -> rusqlite::Result<Result<Request>> {
    let json = |i| -> rusqlite::Result<Result<Value>> {
        let text: String = row.get(i)?;
        Ok(serde_json::from_str(&text).map_err(Error::from))
    };
    let (state, decision): (String, Option<String>) = (row.get(11)?, row.get(12)?);
    let Some(state) = RequestState::parse(&state) else {
        return Ok(Err(Error::Refused(format!(
            "the store holds a request in an unknown state {state}"
        ))));
    };
    let decision = decision.as_deref().map(Decision::parse);
    if decision == Some(None) {
        return Ok(Err(Error::Refused(
            "the store holds a request with an unknown decision".into(),
        )));
    }
    let kind: String = row.get(15)?;
    let Some(kind) = Kind::parse(&kind) else {
        return Ok(Err(Error::Refused(format!(
            "the store holds a request of an unknown kind {kind}"
        ))));
    };
    let judgement: Option<String> = row.get(17)?;
    let parsed = (|| -> Result<RequestParts> {
        Ok((
            json(4)??,
            json(5)??,
            serde_json::from_value(json(6)??)?,
            serde_json::from_value(json(10)??)?,
            serde_json::from_value(json(16)??)?,
            judgement.as_deref().map(serde_json::from_str).transpose()?,
        ))
    })();
    let (arguments, shown, reasons, forwards, says, judgement) = match parsed {
        Ok(parsed) => parsed,
        Err(error) => return Ok(Err(error)),
    };
    Ok(Ok(Request {
        number: row.get(0)?,
        agent: row.get(1)?,
        call_key: row.get(2)?,
        tool: row.get(3)?,
        arguments,
        shown,
        reasons,
        base: row.get(7)?,
        kind,
        says,
        judgement,
        held_by: row.get(9)?,
        forwards,
        state,
        decision: decision.flatten(),
        created_at: row.get(13)?,
        decided_at: row.get(14)?,
        place: row.get(18)?,
        digest: row.get(19)?,
        does: match row
            .get::<_, Option<String>>(20)?
            .map(|does| serde_json::from_str(&does))
        {
            None => None,
            Some(Ok(does)) => Some(does),
            Some(Err(error)) => return Ok(Err(error.into())),
        },
        deed: match row
            .get::<_, Option<String>>(21)?
            .map(|deed| serde_json::from_str(&deed))
        {
            None => None,
            Some(Ok(deed)) => Some(deed),
            Some(Err(error)) => return Ok(Err(error.into())),
        },
    }))
}

fn subscription_row(row: &rusqlite::Row) -> rusqlite::Result<Subscription> {
    let json = |i| {
        row.get::<_, String>(i)
            .map(|text| serde_json::from_str(&text).unwrap_or_default())
    };
    Ok(Subscription {
        id: row.get(0)?,
        agent: row.get(1)?,
        source: row.get(2)?,
        target: json(3)?,
        events: serde_json::from_value(json(4)?).unwrap_or_default(),
        from: row.get(5)?,
        seen: json(6)?,
        created_at: row.get(7)?,
        expires_at: row.get(8)?,
    })
}

fn item_row(row: &rusqlite::Row) -> rusqlite::Result<Item> {
    let json = |i| {
        row.get::<_, String>(i)
            .map(|text| serde_json::from_str::<Value>(&text).unwrap_or_default())
    };
    let names = |i| json(i).map(|value| serde_json::from_value(value).unwrap_or_default());
    Ok(Item {
        project: row.get(0)?,
        kind: row.get(1)?,
        source: row.get(2)?,
        repository: row.get(3)?,
        key: row.get(4)?,
        title: row.get(5)?,
        state: row.get(6)?,
        author: row.get(7)?,
        assignees: names(8)?,
        labels: names(9)?,
        url: row.get(10)?,
        updated_at: row.get(11)?,
        seen_at: row.get(12)?,
        mine: row.get(13)?,
        details: json(14)?,
        checks: Vec::new(),
    })
}

/// The things a delivery told, from its column: none for one that has none.
fn came_of(kept: Option<String>) -> Vec<Came> {
    kept.and_then(|kept| serde_json::from_str(&kept).ok())
        .unwrap_or_default()
}

/// The column of the things a delivery told, `NULL` for one that has none.
fn came_text(came: &[Came]) -> Result<Option<String>> {
    match came {
        [] => Ok(None),
        came => Ok(Some(serde_json::to_string(came)?)),
    }
}

fn delivery_row(row: &rusqlite::Row) -> rusqlite::Result<Delivery> {
    Ok(Delivery {
        id: row.get(0)?,
        agent: row.get(1)?,
        kind: row.get(2)?,
        body: row.get(3)?,
        urgency: row.get(4)?,
        state: row.get(5)?,
        created_at: row.get(6)?,
        sent_at: row.get(7)?,
        images: serde_json::from_str(&row.get::<_, String>(8)?).unwrap_or_default(),
        typed: row.get(9)?,
        commands: serde_json::from_str(&row.get::<_, String>(10)?).unwrap_or_default(),
        quotes: serde_json::from_str(&row.get::<_, String>(11)?).unwrap_or_default(),
        seen: match row.get::<_, Option<String>>(12)? {
            None => Seen::Before,
            Some(seen) => serde_json::from_str(&seen).map_or(Seen::Unknown, Seen::Asks),
        },
        came: came_of(row.get(13)?),
    })
}

fn agent_row(row: &rusqlite::Row) -> rusqlite::Result<Result<Agent>> {
    let text = |i| row.get::<_, Option<String>>(i);
    let state: String = row.get(6)?;
    let folder: String = row.get(5)?;
    let tools: String = row.get(21)?;
    let Some(state) = AgentState::parse(&state) else {
        return Ok(Err(Error::Refused(format!(
            "the store holds an agent in an unknown state {state}"
        ))));
    };
    let tools = match serde_json::from_str(&tools) {
        Ok(tools) => tools,
        Err(error) => return Ok(Err(error.into())),
    };
    Ok(Ok(Agent {
        id: row.get(0)?,
        provider: row.get(1)?,
        role: row.get(2)?,
        project: row.get(3)?,
        workspace: text(4)?,
        folder: folder.into(),
        state,
        state_reason: text(7)?,
        created_at: row.get(8)?,
        updated_at: row.get(9)?,
        active_at: row.get(10)?,
        ended_at: row.get(11)?,
        chosen: Choices {
            model: text(12)?,
            effort: text(13)?,
            mode: text(14)?,
        },
        taken: Choices {
            model: text(15)?,
            effort: text(16)?,
            mode: text(17)?,
        },
        native_id: text(18)?,
        agent_version: text(19)?,
        instructions: row.get(20)?,
        tools,
        parent: text(22)?,
        depth: row.get(23)?,
        epoch: row.get(24)?,
        title: text(25)?,
        brief: text(26)?,
        reported_at: row.get(27)?,
        quiet_turns: row.get(28)?,
        waiting_on_answer: row.get(29)?,
        reopens: row.get(30)?,
        images: row.get(31)?,
        // A mode the store does not know is the safer one.
        gate_mode: GateMode::parse(&row.get::<_, String>(32)?).unwrap_or(GateMode::Ask),
        launched_by: text(33)?,
        pending: Choices {
            model: text(34)?,
            effort: text(35)?,
            mode: None,
        },
        exchanged_at: row.get(36)?,
        led: row.get(37)?,
        detached_from: text(38)?,
        titled_by: text(39)?,
        account: text(40)?,
        routine: text(41)?,
        pinned: row.get(42)?,
        other_accounts: match serde_json::from_str(&row.get::<_, String>(43)?) {
            Ok(accounts) => accounts,
            Err(error) => return Ok(Err(error.into())),
        },
    }))
}

/// How far the clock was moved ahead, for tests only (`advance_clock`).
static CLOCK_AHEAD_MS: AtomicU64 = AtomicU64::new(0);

/// Milliseconds since the Unix epoch, on the clock every time of Flottille is read from.
pub fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64)
        + CLOCK_AHEAD_MS.load(Ordering::SeqCst)
}

/// Moves the clock of this process ahead, so that a test sees minutes pass without waiting for
/// them: the daemon calls it only when `FLOTTILLE_TEST_CLOCK` is set (`docs/agents.md`).
pub fn advance_clock(ms: u64) {
    CLOCK_AHEAD_MS.fetch_add(ms, Ordering::SeqCst);
}

/// Writes `entry` in place of the one of its name.
fn write_vault_entry(
    transaction: &rusqlite::Transaction,
    entry: &crate::vault::Entry,
) -> Result<()> {
    transaction.execute(
        "INSERT INTO vault_entries \
         (name, description, url, username, project, updated_at, bound, shared_from, \
         entry_group) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9) ON CONFLICT (name) DO \
         UPDATE SET description = ?2, url = ?3, username = ?4, project = ?5, \
         updated_at = ?6, bound = ?7, shared_from = ?8, entry_group = ?9",
        params![
            entry.name,
            entry.description,
            uses_kept(&entry.urls),
            entry.username,
            entry.project,
            entry.updated_at,
            uses_kept(&entry.bound),
            entry.shared_from,
            entry.group
        ],
    )?;
    Ok(())
}

/// The uses or the URLs of a vault entry as its column keeps them: one a line, so that an entry of
/// one reads as it always did, and none is `NULL`.
fn uses_kept(uses: &[String]) -> Option<String> {
    (!uses.is_empty()).then(|| uses.join("\n"))
}

fn uses_read(kept: Option<String>) -> Vec<String> {
    kept.map(|kept| kept.lines().map(str::to_owned).collect())
        .unwrap_or_default()
}

fn path_text(path: &Path) -> Result<&str> {
    path.to_str().ok_or_else(|| {
        Error::Refused(format!(
            "{} is not valid UTF-8: Flottille cannot keep it",
            path.display()
        ))
    })
}

/// [`Store::give_back`], in a transaction.
fn give_back_in(connection: &Connection, agent: &str) -> Result<Option<Event>> {
    let ids: Vec<String> = {
        let mut statement = connection.prepare_cached(
            "UPDATE deliveries SET state = 'queued', sent_at = NULL \
             WHERE agent = ?1 AND state = 'sending' RETURNING id",
        )?;
        statement
            .query_map(params![agent], |row| row.get(0))?
            .collect::<rusqlite::Result<_>>()?
    };
    if ids.is_empty() {
        return Ok(None);
    }
    Ok(Some(append_agent_event(
        connection,
        agent,
        "delivery.given_back",
        json!({"agent": agent, "deliveries": ids}),
    )?))
}

/// [`Store::supersede_like`], in a transaction.
fn supersede_like_in(
    connection: &Connection,
    agent: &str,
    prefixes: &[&str],
) -> Result<Option<Event>> {
    let mut ids: Vec<String> = Vec::new();
    for prefix in prefixes {
        let mut statement = connection.prepare_cached(
            "UPDATE deliveries SET state = 'superseded' \
             WHERE agent = ?1 AND state IN ('queued', 'sending') \
             AND substr(id, 1, length(?2)) = ?2 RETURNING id",
        )?;
        let found = statement
            .query_map(params![agent, prefix], |row| row.get(0))?
            .collect::<rusqlite::Result<Vec<String>>>()?;
        ids.extend(found);
    }
    if ids.is_empty() {
        return Ok(None);
    }
    Ok(Some(append_agent_event(
        connection,
        agent,
        "delivery.superseded",
        json!({"agent": agent, "deliveries": ids}),
    )?))
}

/// [`Store::deliver`], in a transaction.
fn deliver_in(connection: &Connection, delivery: &Delivery) -> Result<Option<Event>> {
    let stored = connection.execute(
        "INSERT OR IGNORE INTO deliveries (id, agent, kind, body, urgency, state, created_at, \
         images, typed, commands, quotes, seen, came) SELECT ?1, ?2, ?3, ?4, ?5, 'queued', ?6, \
         ?7, ?8, ?9, ?10, ?11, ?12 WHERE \
         EXISTS (SELECT 1 FROM agents WHERE id = ?2 AND state NOT IN ('ended', 'failed'))",
        params![
            delivery.id,
            delivery.agent,
            delivery.kind,
            delivery.body,
            delivery.urgency,
            now_ms(),
            serde_json::to_string(&delivery.images)?,
            delivery.typed,
            serde_json::to_string(&delivery.commands)?,
            serde_json::to_string(&delivery.quotes)?,
            match &delivery.seen {
                Seen::Before => None,
                Seen::Unknown => Some("null".to_owned()),
                Seen::Asks(asks) => Some(serde_json::to_string(asks)?),
            },
            came_text(&delivery.came)?
        ],
    )?;
    if stored == 0 {
        return Ok(None);
    }
    Ok(Some(append_agent_event(
        connection,
        &delivery.agent,
        "delivery.queued",
        json!({"agent": delivery.agent, "delivery": delivery.id, "kind": delivery.kind,
            "urgency": delivery.urgency}),
    )?))
}

fn former_in(connection: &Connection, id: &str) -> Result<Option<Former>> {
    let former: Option<Option<String>> = connection
        .prepare_cached("SELECT former FROM agents WHERE id = ?1")?
        .query_row(params![id], |row| row.get(0))
        .optional()?;
    Ok(match former.flatten() {
        Some(former) => Some(serde_json::from_str(&former)?),
        None => None,
    })
}

/// What the agent has now, to go back to: its session when that one knows the conversation; with none
/// that does, where it runs alone, unless something is `kept` already, which stands.
fn had_in(connection: &Connection, id: &str, kept: bool) -> Result<Option<Former>> {
    let agent = connection
        .prepare_cached(&format!(
            "SELECT {AGENT_COLUMNS}, {OTHER_ACCOUNTS} FROM agents WHERE id = ?1"
        ))?
        .query_row(params![id], agent_row)
        .optional()?
        .transpose()?;
    let Some(agent) = agent else {
        return Ok(None);
    };
    let native_id = match &agent.native_id {
        Some(native) if told_in(connection, id, native)? => Some(native.clone()),
        _ if kept => return Ok(None),
        _ => None,
    };
    Ok(Some(Former {
        provider: agent.provider,
        account: agent.account,
        other_accounts: agent.other_accounts,
        native_id,
        agent_version: agent.agent_version,
        images: agent.images,
        chosen: agent.chosen,
        taken: agent.taken,
        tools: agent.tools,
        back: None,
    }))
}

/// Whether the session `native` of the agent was given a prompt since it opened, and did not give it
/// back: it knows what the agent was told then.
fn told_in(connection: &Connection, id: &str, native: &str) -> Result<bool> {
    let opened: Option<u64> = connection
        .prepare_cached(
            "SELECT max(e.seq) FROM agent_events a JOIN events e ON e.seq = a.seq \
             WHERE a.agent = ?1 AND a.name = 'agent.started' \
             AND CASE WHEN json_valid(e.data) THEN json_extract(e.data, '$.opened') END = 'new' \
             AND CASE WHEN json_valid(e.data) THEN json_extract(e.data, '$.native_id') END = ?2",
        )?
        .query_row(params![id, native], |row| row.get(0))?;
    // Opened before that was written: it is an old one.
    let Some(opened) = opened else {
        return Ok(true);
    };
    let (given, back): (u64, u64) = connection
        .prepare_cached(
            "SELECT count(*) FILTER (WHERE a.name = 'agent.prompted'), \
             count(*) FILTER (WHERE a.name = 'agent.turn_ended' \
               AND CASE WHEN json_valid(e.data) \
                 THEN json_extract(e.data, '$.stop_reason') END = 'failed') \
             FROM agent_events a JOIN events e ON e.seq = a.seq \
             WHERE a.agent = ?1 AND a.seq > ?2 \
             AND a.name IN ('agent.prompted', 'agent.turn_ended')",
        )?
        .query_row(params![id, opened], |row| Ok((row.get(0)?, row.get(1)?)))?;
    Ok(given > back)
}

/// The agent has the session `former` again.
fn return_to_in(connection: &Connection, id: &str, former: &Former) -> Result<()> {
    connection.execute(
        "UPDATE agents SET former = NULL, unopened = 0, provider = ?2, account = ?3, native_id = ?4, \
         agent_version = ?5, images = ?6, chosen_model = ?7, chosen_effort = ?8, chosen_mode = ?9, \
         taken_model = ?10, taken_effort = ?11, taken_mode = ?12, tools = ?13 WHERE id = ?1",
        params![
            id,
            former.provider,
            former.account,
            former.native_id,
            former.agent_version,
            former.images,
            former.chosen.model,
            former.chosen.effort,
            former.chosen.mode,
            former.taken.model,
            former.taken.effort,
            former.taken.mode,
            serde_json::to_string(&former.tools)?
        ],
    )?;
    set_other_accounts_in(connection, id, &former.other_accounts)
}

/// The accounts of the agent's tree with the other providers are `accounts`.
fn set_other_accounts_in(
    connection: &Connection,
    id: &str,
    accounts: &BTreeMap<String, String>,
) -> Result<()> {
    connection
        .prepare_cached("DELETE FROM agent_accounts WHERE agent = ?1")?
        .execute(params![id])?;
    for (provider, account) in accounts {
        connection
            .prepare_cached(
                "INSERT INTO agent_accounts (agent, provider, account) VALUES (?1, ?2, ?3)",
            )?
            .execute(params![id, provider, account])?;
    }
    Ok(())
}

/// The provider of the agent and the accounts of its tree.
fn accounts_in(connection: &Connection, id: &str) -> Result<Option<(String, TreeAccounts)>> {
    let read = connection
        .prepare_cached(&format!(
            "SELECT provider, account, {OTHER_ACCOUNTS} FROM agents WHERE id = ?1"
        ))?
        .query_row(params![id], |row| {
            Ok((row.get(0)?, row.get(1)?, row.get::<_, String>(2)?))
        })
        .optional()?;
    let Some((provider, account, others)) = read else {
        return Ok(None);
    };
    let others = serde_json::from_str(&others)?;
    Ok(Some((provider, TreeAccounts { account, others })))
}

/// Its `agent.account_changed` as it is back on `former`, for an agent whose conversation says it.
fn said_back_in(connection: &Connection, id: &str, former: Former) -> Result<Option<Event>> {
    let Some(mut said) = former.back else {
        return Ok(None);
    };
    // Where it was until now, however many places it tried since.
    let from: Option<Option<String>> = connection
        .prepare_cached(
            "SELECT json_extract(e.data, '$.on') FROM agent_events a \
             JOIN events e ON e.seq = a.seq \
             WHERE a.agent = ?1 AND a.name = 'agent.account_changed' \
             ORDER BY a.seq DESC LIMIT 1",
        )?
        .query_row(params![id], |row| row.get(0))
        .optional()?;
    said["from"] = from.flatten().into();
    append_agent_event(connection, id, "agent.account_changed", said).map(Some)
}

fn next_in(connection: &Connection, id: &str) -> Result<Option<Next>> {
    let next = connection
        .prepare_cached("SELECT next_provider, next_account FROM agents WHERE id = ?1")?
        .query_row(params![id], |row| {
            let account: Option<String> = row.get(1)?;
            let provider = row.get(0)?;
            Ok(account.map(|account| Next { provider, account }))
        })
        .optional()?;
    Ok(next.flatten())
}

/// The agent runs on `to` from now on: it no longer waits for the limit of the account it had. With
/// another provider nothing of the old one's session is left in it: its model, its version, the
/// pictures it takes are the new one's to say. The accounts of its tree with the other providers stay
/// as they are, which those it starts take. The events of it.
fn take_next_in(connection: &Connection, id: &str, to: &Move) -> Result<Vec<Event>> {
    if !to.next.account.is_empty()
        && let Some((provider, mut accounts)) = accounts_in(connection, id)?
    {
        let provider = to.next.provider.as_deref().unwrap_or(&provider);
        accounts.set(provider, &to.next.account);
        connection.execute(
            "UPDATE agents SET account = ?2 WHERE id = ?1",
            params![id, accounts.account],
        )?;
        set_other_accounts_in(connection, id, &accounts.others)?;
    }
    connection.execute(
        "UPDATE agents SET next_account = NULL, next_provider = NULL WHERE id = ?1",
        params![id],
    )?;
    if let Some(provider) = &to.next.provider {
        connection.execute(
            "UPDATE agents SET provider = ?2, chosen_model = ?3, chosen_effort = ?4, \
             chosen_mode = ?5, taken_model = NULL, taken_effort = NULL, taken_mode = NULL, \
             pending_model = NULL, pending_effort = NULL, native_id = NULL, \
             agent_version = NULL, images = NULL, tools = ?6 WHERE id = ?1",
            params![
                id,
                provider,
                to.chosen.model,
                to.chosen.effort,
                to.chosen.mode,
                serde_json::to_string(&to.tools)?
            ],
        )?;
    }
    let waited = quota_wait_in(connection, id)?.is_some_and(|wait| wait.waits());
    connection.execute("DELETE FROM quota_waits WHERE agent = ?1", params![id])?;
    let mut events = Vec::new();
    if waited {
        events.push(append_agent_event(
            connection,
            id,
            "agent.quota",
            json!({"agent": id, "limited": false, "why": "its account changed"}),
        )?);
    }
    if let Some(said) = &to.said {
        events.push(append_agent_event(
            connection,
            id,
            "agent.account_changed",
            said.clone(),
        )?);
    }
    Ok(events)
}

fn quota_wait_in(connection: &Connection, agent: &str) -> Result<Option<QuotaWait>> {
    Ok(connection
        .query_row(
            "SELECT agent, reset_at, resume, limited_at, stopped, going, tries, again_at, held \
             FROM quota_waits WHERE agent = ?1",
            params![agent],
            QuotaWait::of_row,
        )
        .optional()?)
}

fn quota_limits_in(connection: &Connection) -> Result<Vec<QuotaLimit>> {
    let mut statement = connection.prepare_cached(
        "SELECT provider, account, model, reset_at, since, seq, windows, tries, try_at, over_at, \
         passed_at FROM quota_limits",
    )?;
    let rows = statement.query_map([], |row| {
        let windows: String = row.get(6)?;
        Ok(QuotaLimit {
            provider: row.get(0)?,
            account: row.get(1)?,
            model: row.get(2)?,
            reset_at: row.get(3)?,
            since: row.get(4)?,
            seq: row.get(5)?,
            windows: serde_json::from_str(&windows).unwrap_or_default(),
            tries: row.get(7)?,
            try_at: row.get(8)?,
            over_at: row.get(9)?,
            passed_at: row.get(10)?,
        })
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

fn add_occurrence_row(
    connection: &Connection,
    finding: u64,
    occurrence: &finding::NewOccurrence,
) -> Result<u64> {
    connection.execute(
        "INSERT INTO finding_occurrences (finding, at, session, called, happened, differs, task) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        params![
            finding,
            occurrence.at,
            occurrence.session,
            occurrence.called,
            occurrence.happened,
            occurrence.differs,
            occurrence.task
        ],
    )?;
    Ok(connection.last_insert_rowid() as u64)
}

fn migrate(connection: &mut Connection, updating: impl FnOnce()) -> Result<()> {
    migrate_with(connection, MIGRATIONS, NAMED_MIGRATIONS, updating)
}

fn migrate_with(
    connection: &mut Connection,
    migrations: &[&str],
    named: &[(&str, &str)],
    updating: impl FnOnce(),
) -> Result<()> {
    let transaction =
        connection.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
    let mut applied: usize =
        transaction.pragma_query_value(None, "user_version", |row| row.get(0))?;
    // The alpha builds of the extensions made their bookkeeping, `extension_schemas`, as the last
    // numbered migration of their day: that number was the core's next, whose migration such a
    // store never ran. The table's name says such a store, and its count is moved over.
    let alpha = transaction
        .query_row(
            "SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'extension_schemas'",
            [],
            |_| Ok(()),
        )
        .optional()?
        .is_some();
    if alpha {
        applied -= 1;
    }
    if applied > migrations.len() {
        return Err(Error::Refused(format!(
            "the store is at schema {applied}, made by a newer Flottille than this one (schema {})",
            migrations.len()
        )));
    }
    // A new store (schema 0) is made in a moment: only one a former build wrote is updated.
    let mut migrated = applied < migrations.len();
    if applied > 0 && migrated {
        updating();
    }
    for migration in &migrations[applied..] {
        transaction.execute_batch(migration)?;
    }
    transaction.execute_batch(EXTENSION_MIGRATIONS)?;
    transaction.execute_batch(AGENT_ACCOUNTS)?;
    transaction.execute_batch(REMOTE_CHILDREN_DEPTH)?;
    transaction.execute_batch(
        "CREATE TABLE IF NOT EXISTS named_migrations (name TEXT PRIMARY KEY) STRICT;",
    )?;
    for (name, migration) in named {
        let done = transaction
            .query_row(
                "SELECT 1 FROM named_migrations WHERE name = ?1",
                [name],
                |_| Ok(()),
            )
            .optional()?
            .is_some();
        if !done {
            transaction.execute_batch(migration)?;
            transaction.execute("INSERT INTO named_migrations (name) VALUES (?1)", [name])?;
            migrated = true;
        }
    }
    if alpha {
        transaction.execute_batch(
            "INSERT INTO extension_migrations (name, applied) \
                 SELECT name, applied FROM extension_schemas;
             DROP TABLE extension_schemas;",
        )?;
    }
    transaction.pragma_update(None, "user_version", migrations.len())?;
    transaction.commit()?;
    // A migration of a large store (an index over millions of events) went through the WAL,
    // which SQLite never shrinks by itself: it is given back once, before anything else runs.
    if migrated {
        connection.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(()))?;
    }
    Ok(())
}

#[cfg(any(test, feature = "generated-store"))]
pub mod generated;

#[cfg(test)]
mod large;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::approval;
    use crate::workspace::{Base, Worktree};
    use serde_json::json;

    fn noted(store: &Store, source: &str, at: u64, session: &str, kind: &str) -> u64 {
        store
            .add_notification(&NewNotification {
                at,
                kind: kind.into(),
                source: source.into(),
                session: Some(session.into()),
                project: Some("app".into()),
                workspace: None,
                title: "Failed".into(),
                excerpt: "it broke".into(),
            })
            .unwrap()
            .unwrap()
    }

    #[test]
    fn a_notification_is_kept_once_for_its_source() {
        let store = Store::open_in_memory().unwrap();
        noted(&store, "event:1", 10, "s1", "failure");
        let again = store
            .add_notification(&NewNotification {
                at: 11,
                kind: "failure".into(),
                source: "event:1".into(),
                session: None,
                project: None,
                workspace: None,
                title: "Failed".into(),
                excerpt: String::new(),
            })
            .unwrap();
        assert_eq!(again, None);
        assert_eq!(store.notifications(None, 10, false).unwrap().len(), 1);
    }

    #[test]
    fn a_request_s_row_names_its_request_and_another_names_none() {
        let store = Store::open_in_memory().unwrap();
        noted(&store, "request:7", 10, "s1", "request");
        noted(&store, "event:2", 11, "s1", "failure");
        let listed = store.notifications(None, 10, false).unwrap();
        assert_eq!(
            listed.iter().map(|row| row.request).collect::<Vec<_>>(),
            [Some(7), None]
        );
        let shown = serde_json::to_value(&listed).unwrap();
        assert_eq!(shown[0]["request"], 7);
        assert!(shown[1].get("request").is_none());
    }

    #[test]
    fn reading_marks_by_ids_by_session_or_all_and_counts_what_waits_apart() {
        let store = Store::open_in_memory().unwrap();
        let a = noted(&store, "request:1", 10, "s1", "request");
        let b = noted(&store, "event:2", 11, "s1", "failure");
        let c = noted(&store, "event:3", 12, "s2", "report");
        assert_eq!(store.unread_notifications().unwrap(), (1, 2));

        assert_eq!(
            store
                .read_notifications(notification::Which::Ids(&[a]), 20)
                .unwrap(),
            [a]
        );
        assert_eq!(store.unread_notifications().unwrap(), (0, 2));
        // Read once: nothing changes again, and the time stays the first one.
        assert!(
            store
                .read_notifications(notification::Which::Session("s1"), 30)
                .unwrap()
                == [b]
        );
        let read = store.notifications(None, 10, false).unwrap();
        assert_eq!(read[0].read_at, Some(20));
        assert_eq!(read[1].read_at, Some(30));
        assert_eq!(
            store
                .read_notifications(notification::Which::All, 40)
                .unwrap(),
            [c]
        );
        assert_eq!(store.unread_notifications().unwrap(), (0, 0));
        assert!(store.notifications(None, 10, true).unwrap().is_empty());
    }

    #[test]
    fn what_still_waits_is_kept_though_read_a_day_ago() {
        let store = Store::open_in_memory().unwrap();
        let waits = noted(&store, "request:1", 10, "s1", "request");
        noted(&store, "event:2", 11, "s1", "failure");
        store
            .read_notifications(notification::Which::All, 20)
            .unwrap();
        let later = notification::READ_KEPT_MS + 1_000;
        store.prune_notifications(later).unwrap();
        let kept = store.notifications(None, 10, false).unwrap();
        assert_eq!(kept.iter().map(|n| n.id).collect::<Vec<_>>(), [waits]);
        store.resolve_notification("request:1", 30).unwrap();
        store.prune_notifications(later).unwrap();
        assert!(store.notifications(None, 10, false).unwrap().is_empty());
    }

    #[test]
    fn resolving_reads_and_happens_once() {
        let store = Store::open_in_memory().unwrap();
        let a = noted(&store, "request:1", 10, "s1", "request");
        assert_eq!(
            store.resolve_notification("request:1", 20).unwrap(),
            Some(a)
        );
        assert_eq!(store.resolve_notification("request:1", 30).unwrap(), None);
        assert_eq!(store.resolve_notification("request:9", 30).unwrap(), None);
        let row = &store.notifications(None, 10, false).unwrap()[0];
        assert!(row.resolved);
        assert_eq!(row.read_at, Some(20));
        assert!(
            store
                .unresolved_notifications("request")
                .unwrap()
                .is_empty()
        );
    }

    #[test]
    fn notifications_are_listed_after_a_number_and_limited() {
        let store = Store::open_in_memory().unwrap();
        let ids: Vec<u64> = (1..=5)
            .map(|n| noted(&store, &format!("event:{n}"), n, "s1", "failure"))
            .collect();
        let last = store.notifications(None, 2, false).unwrap();
        assert_eq!(last.iter().map(|n| n.id).collect::<Vec<_>>(), ids[3..]);
        let next = store.notifications(Some(ids[0]), 2, false).unwrap();
        assert_eq!(next.iter().map(|n| n.id).collect::<Vec<_>>(), ids[1..3]);
    }

    #[test]
    fn notifications_are_kept_thirty_days_or_a_thousand_whichever_is_less() {
        let store = Store::open_in_memory().unwrap();
        let day = 24 * 3_600_000;
        let now = 100 * day;
        noted(&store, "event:old", now - 31 * day, "s1", "failure");
        noted(&store, "event:edge", now - 29 * day, "s1", "failure");
        assert_eq!(store.prune_notifications(now).unwrap(), 1);
        assert_eq!(store.notifications(None, 10, false).unwrap().len(), 1);
        for n in 0..1100 {
            noted(&store, &format!("event:{n}"), now, "s1", "report");
        }
        store.prune_notifications(now).unwrap();
        let kept = store.notifications(None, 5000, false).unwrap();
        assert_eq!(kept.len(), notification::KEPT_ROWS);
        // The newest are the ones kept.
        assert_eq!(kept.last().unwrap().id, 1102);
    }

    #[test]
    fn read_notifications_older_than_a_day_leave_the_centre_and_unread_ones_stay() {
        let store = Store::open_in_memory().unwrap();
        let day = 24 * 3_600_000;
        let now = 100 * day;
        let read_old = noted(&store, "event:1", now - 2 * day, "s1", "told");
        let unread_old = noted(&store, "event:2", now - 2 * day, "s1", "told");
        let read_new = noted(&store, "event:3", now - day / 2, "s1", "told");
        store
            .read_notifications(notification::Which::Ids(&[read_old, read_new]), now)
            .unwrap();
        assert!(store.prunable_notifications(now).unwrap());
        assert_eq!(store.prune_notifications(now).unwrap(), 1);
        let kept: Vec<u64> = store
            .notifications(None, 10, false)
            .unwrap()
            .iter()
            .map(|row| row.id)
            .collect();
        assert_eq!(kept, [unread_old, read_new]);
        assert!(!store.prunable_notifications(now).unwrap());
    }

    #[test]
    fn a_bot_s_message_names_its_event_and_another_row_names_none() {
        let store = Store::open_in_memory().unwrap();
        noted(&store, "event:12", 10, "b1", "told");
        noted(&store, "event:13", 11, "s1", "report");
        let listed = store.notifications(None, 10, false).unwrap();
        assert_eq!(
            listed.iter().map(|row| row.event).collect::<Vec<_>>(),
            [Some(12), None]
        );
        let shown = serde_json::to_value(&listed).unwrap();
        assert_eq!(shown[0]["event"], 12);
        assert!(shown[1].get("event").is_none());
    }

    #[test]
    fn the_notification_cursor_is_kept() {
        let store = Store::open_in_memory().unwrap();
        // The migration starts it at the last event there was: none in a new store.
        assert_eq!(store.notification_cursor().unwrap(), Some(0));
        store.set_notification_cursor(7).unwrap();
        store.set_notification_cursor(9).unwrap();
        assert_eq!(store.notification_cursor().unwrap(), Some(9));
    }

    #[test]
    fn the_notification_cursor_never_goes_back() {
        let store = Store::open_in_memory().unwrap();
        store.set_notification_cursor(9).unwrap();
        store.set_notification_cursor(7).unwrap();
        assert_eq!(store.notification_cursor().unwrap(), Some(9));
    }

    /// The plan of each statement `read` runs, as `EXPLAIN QUERY PLAN` says it.
    fn plans_of(store: &mut Store, read: impl FnOnce(&Store) -> Result<()>) -> Vec<String> {
        use rusqlite::trace::{TraceEvent, TraceEventCodes};
        let ran = Arc::new(Mutex::new(Vec::new()));
        let into = Arc::clone(&ran);
        store
            .connection
            .trace_v2(
                TraceEventCodes::SQLITE_TRACE_PROFILE,
                Some(move |event: TraceEvent<'_>| {
                    if let TraceEvent::Profile(statement, _) = event {
                        let sql = statement
                            .expanded_sql()
                            .unwrap_or_else(|| statement.sql().into_owned());
                        into.lock().unwrap().push(sql);
                    }
                }),
            )
            .unwrap();
        read(store).unwrap();
        store
            .connection
            .trace_v2(TraceEventCodes::empty(), None::<fn(TraceEvent<'_>)>)
            .unwrap();
        let ran = std::mem::take(&mut *ran.lock().unwrap());
        ran.iter()
            .map(|sql| {
                let mut plan = store
                    .connection
                    .prepare(&format!("EXPLAIN QUERY PLAN {sql}"))
                    .unwrap();
                let lines = plan
                    .query_map([], |row| row.get::<_, String>(3))
                    .unwrap()
                    .map(|line| line.unwrap())
                    .collect::<Vec<_>>();
                format!("{sql}\n{}", lines.join("\n"))
            })
            .collect()
    }

    /// #1745: a store written before `usage.stats` kept its refused and failed calls and the
    /// workspaces' branches beside the events finds them there once migrated, the last branch of
    /// a removed workspace included.
    #[test]
    fn a_store_from_before_keeps_its_unserved_calls_and_branches_beside_the_events() {
        let mut connection = Connection::open_in_memory().unwrap();
        let before = MIGRATIONS
            .iter()
            .position(|migration| migration.contains("CREATE TABLE unserved_calls"))
            .unwrap();
        let transaction = connection.transaction().unwrap();
        for migration in &MIGRATIONS[..before] {
            transaction.execute_batch(migration).unwrap();
        }
        transaction
            .pragma_update(None, "user_version", before)
            .unwrap();
        transaction
            .execute_batch(
                r#"INSERT INTO events (at, name, data) VALUES
                 (10, 'agent.tool_served', '{"agent": "a1", "outcome": "refused"}'),
                 (20, 'agent.tool_served', '{"agent": "a1", "outcome": "ok"}'),
                 (30, 'agent.tool_served', '{"agent": "a1", "outcome": "failed"}'),
                 (40, 'workspace.created',
                  '{"project": "app", "workspace": "login", "branch": "feat/login"}'),
                 (50, 'workspace.changed',
                  '{"project": "app", "workspace": "login", "branch": "feat/login-2"}'),
                 (60, 'workspace.changed', '{"project": "app", "workspace": "login"}');"#,
            )
            .unwrap();
        transaction.commit().unwrap();

        let store = Store::prepare(connection, || {}).unwrap();

        let mut calls: Vec<(u64, String)> = store
            .unserved_calls_between(None, 0, 100)
            .unwrap()
            .into_iter()
            .map(|call| (call.at, call.outcome))
            .collect();
        calls.sort();
        assert_eq!(calls, [(10, "refused".into()), (30, "failed".into())]);
        let branches = store.workspace_branches(Some("app")).unwrap();
        assert_eq!(
            branches.get(&("app".into(), "login".into())),
            Some(&("feat/login-2".into(), false))
        );
        // Kept as the events are written from then on.
        store
            .append_event(
                "agent.tool_served",
                json!({"agent": "a1", "outcome": "failed"}),
            )
            .unwrap();
        store
            .append_event(
                "workspace.changed",
                json!({"project": "app", "workspace": "login", "branch": "feat/login-3"}),
            )
            .unwrap();
        assert_eq!(
            store
                .unserved_calls_between(None, 0, i64::MAX as u64)
                .unwrap()
                .len(),
            3
        );
        assert_eq!(
            store.workspace_branches(None).unwrap()[&("app".into(), "login".into())].0,
            "feat/login-3"
        );
    }

    #[test]
    fn the_reads_of_events_by_name_use_an_index() {
        let mut store = Store::open_in_memory().unwrap();
        let plans = plans_of(&mut store, |store| {
            store.events_named(&["vault.asked", "vault.ask_joined"], 0)?;
            store.events_named(&["agent.reported"], 1_000)?;
            store.last_event_named("provider.judge_changed")?;
            Ok(())
        });
        let of_the_log: Vec<_> = plans
            .iter()
            .filter(|plan| plan.contains("FROM events"))
            .collect();
        assert_eq!(of_the_log.len(), 3, "{plans:#?}");
        for plan in of_the_log {
            assert!(plan.contains("USING INDEX events_by_name"), "{plan}");
        }
    }

    /// Only a store a former build wrote is said to be updated (#1677): not a new one, nor one
    /// already at this build's schema.
    #[test]
    fn opening_says_only_a_store_to_migrate_is_updated() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("flottille.db");
        let said = |path: &Path| {
            let mut said = false;
            Store::open_saying(path, || said = true).unwrap();
            said
        };
        assert!(!said(&path), "a new store");
        assert!(!said(&path), "a store at this schema");
        let older = dir.path().join("older.db");
        let mut old = Connection::open(&older).unwrap();
        let transaction = old.transaction().unwrap();
        for migration in &MIGRATIONS[..MIGRATIONS.len() - 1] {
            transaction.execute_batch(migration).unwrap();
        }
        transaction
            .pragma_update(None, "user_version", MIGRATIONS.len() - 1)
            .unwrap();
        transaction.commit().unwrap();
        drop(old);
        assert!(said(&older), "a store at an older schema");
    }

    #[test]
    fn a_store_whose_events_were_indexed_by_hand_is_migrated() {
        let mut connection = Connection::open_in_memory().unwrap();
        let before = MIGRATIONS
            .iter()
            .position(|migration| migration.contains("events_by_name ON events"))
            .unwrap();
        let transaction = connection.transaction().unwrap();
        for migration in &MIGRATIONS[..before] {
            transaction.execute_batch(migration).unwrap();
        }
        transaction
            .pragma_update(None, "user_version", before)
            .unwrap();
        transaction.commit().unwrap();
        connection
            .execute_batch("CREATE INDEX events_by_name ON events (name, seq);")
            .unwrap();
        let store = Store::prepare(connection, || {}).unwrap();
        assert_eq!(store.schema_version().unwrap(), MIGRATIONS.len());
    }

    /// #2155: the Codex agents of a store from before said they take no image, and theirs alone
    /// is forgotten.
    #[test]
    fn a_codex_agent_from_before_is_not_said_to_refuse_images() {
        let mut connection = Connection::open_in_memory().unwrap();
        let before = MIGRATIONS
            .iter()
            .position(|migration| migration.contains("UPDATE agents SET images = NULL"))
            .unwrap();
        let transaction = connection.transaction().unwrap();
        for migration in &MIGRATIONS[..before] {
            transaction.execute_batch(migration).unwrap();
        }
        transaction
            .pragma_update(None, "user_version", before)
            .unwrap();
        transaction
            .execute_batch(
                "INSERT INTO agents (id, provider, role, project, folder, state, created_at, \
                 updated_at, instructions, tools, images) VALUES \
                 ('a1', 'codex', 'lead', 'app', '/data/app', 'ended', 0, 0, '', '[]', 0), \
                 ('a2', 'opencode', 'lead', 'app', '/data/app', 'ended', 0, 0, '', '[]', 0);",
            )
            .unwrap();
        transaction.commit().unwrap();
        let store = Store::prepare(connection, || {}).unwrap();
        assert_eq!(store.agent("a1").unwrap().unwrap().images, None);
        assert_eq!(store.agent("a2").unwrap().unwrap().images, Some(false));
    }

    /// A store edited by hand (`sqlite3` checks no foreign key) may hold an agent's event whose
    /// event is gone: the migration naming the agents' events still goes through, and the store
    /// opens.
    #[test]
    fn a_store_with_an_agent_event_whose_event_is_gone_is_migrated() {
        let mut connection = Connection::open_in_memory().unwrap();
        let before = MIGRATIONS
            .iter()
            .position(|migration| migration.contains("agent_events ADD COLUMN name"))
            .unwrap();
        connection
            .pragma_update(None, "foreign_keys", false)
            .unwrap();
        let transaction = connection.transaction().unwrap();
        for migration in &MIGRATIONS[..before] {
            transaction.execute_batch(migration).unwrap();
        }
        transaction
            .pragma_update(None, "user_version", before)
            .unwrap();
        transaction
            .execute_batch(
                "INSERT INTO agents (id, provider, role, project, folder, state, created_at, \
                 updated_at, instructions, tools) \
                 VALUES ('a1', 'claude', 'lead', 'app', '/data/app', 'ended', 0, 0, '', '[]');
                 INSERT INTO events (seq, at, name, data) VALUES (1, 0, 'agent.message', '{}');
                 INSERT INTO agent_events (seq, agent) VALUES (1, 'a1'), (2, 'a1');",
            )
            .unwrap();
        transaction.commit().unwrap();
        let store = Store::prepare(connection, || {}).unwrap();
        assert_eq!(store.schema_version().unwrap(), MIGRATIONS.len());
        let names: Vec<(u64, String)> = store
            .connection
            .prepare("SELECT seq, name FROM agent_events ORDER BY seq")
            .unwrap()
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
            .unwrap()
            .map(|row| row.unwrap())
            .collect();
        assert_eq!(
            names,
            vec![(1, "agent.message".to_owned()), (2, String::new())]
        );
    }

    #[test]
    fn a_new_store_is_brought_to_the_last_schema() {
        let store = Store::open_in_memory().unwrap();
        assert_eq!(store.schema_version().unwrap(), MIGRATIONS.len());
    }

    #[test]
    fn reopening_a_store_applies_nothing_twice() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("flottille.db");
        Store::open(&path)
            .unwrap()
            .append_event("test.one", json!({}))
            .unwrap();

        let store = Store::open(&path).unwrap();

        assert_eq!(store.schema_version().unwrap(), MIGRATIONS.len());
        assert_eq!(store.last_seq().unwrap(), 1);
    }

    #[test]
    fn a_store_of_the_first_schema_keeps_its_events_and_gains_the_workspaces() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("flottille.db");
        let old = Connection::open(&path).unwrap();
        old.execute_batch(MIGRATIONS[0]).unwrap();
        old.pragma_update(None, "user_version", 1).unwrap();
        append_event(&old, "test.one", json!({})).unwrap();
        drop(old);

        let store = Store::open(&path).unwrap();

        assert_eq!(store.schema_version().unwrap(), MIGRATIONS.len());
        assert_eq!(store.last_seq().unwrap(), 1);
        assert!(store.workspaces(None).unwrap().is_empty());
    }

    #[test]
    fn a_next_versions_migration_holds_when_dev_adds_one_after_it() {
        let dir = tempfile::tempdir().unwrap();
        let mut connection = Connection::open(dir.path().join("flottille.db")).unwrap();
        // A next build ran the routines' migration and kept a routine.
        migrate_with(&mut connection, MIGRATIONS, NAMED_MIGRATIONS, || {}).unwrap();
        connection
            .execute(
                "INSERT INTO routines (id, name, project, prompt, schedule, mode, rings, \
                 missed_hours, created_at, updated_at) \
                 VALUES ('r1', 'Nightly', 'app', 'Read', 'every day 07:00', 'read_only', \
                 'something', 12, 1, 1)",
                [],
            )
            .unwrap();

        // Dev's later migration comes merged forward, numbered after every one of its own.
        let later: Vec<&str> = MIGRATIONS
            .iter()
            .copied()
            .chain(["CREATE TABLE later_of_dev (id INTEGER PRIMARY KEY) STRICT;"])
            .collect();
        migrate_with(&mut connection, &later, NAMED_MIGRATIONS, || {}).unwrap();

        let version: usize = connection
            .pragma_query_value(None, "user_version", |row| row.get(0))
            .unwrap();
        assert_eq!(version, later.len());
        let count = |table: &str| -> i64 {
            connection
                .query_row(&format!("SELECT count(*) FROM {table}"), [], |row| {
                    row.get(0)
                })
                .unwrap()
        };
        assert_eq!(count("later_of_dev"), 0, "dev's migration ran");
        assert_eq!(count("routines"), 1, "the routines' was not run again");
    }

    #[test]
    fn an_old_wait_for_no_known_reset_is_no_limit_of_today() {
        let mut connection = Connection::open_in_memory().unwrap();
        let at = NAMED_MIGRATIONS
            .iter()
            .position(|(name, _)| *name == "quota_limits")
            .unwrap();
        migrate_with(&mut connection, MIGRATIONS, &NAMED_MIGRATIONS[..at], || {}).unwrap();
        let (now, day) = (now_ms(), 86_400_000);
        for (id, account, reset_at, limited_at) in [
            ("unknown", None, None, now - 9 * day),
            ("past", None, Some(now - day), now - 2 * day),
            ("known", None, Some(now + day), now - 3 * day),
            ("work", Some("Work"), Some(now + 2 * day), now),
        ] {
            connection
                .execute(
                    "INSERT INTO agents (id, provider, role, project, folder, state, created_at, \
                     updated_at, instructions, tools, account) \
                     VALUES (?1, 'claude', 'lead', 'app', '/app', 'idle', 0, 0, '', '[]', ?2)",
                    params![id, account],
                )
                .unwrap();
            connection
                .execute(
                    "INSERT INTO quota_waits (agent, reset_at, limited_at) VALUES (?1, ?2, ?3)",
                    params![id, reset_at, limited_at],
                )
                .unwrap();
        }

        let store = Store::prepare(connection, || {}).unwrap();

        let waits = store.quota_waits().unwrap();
        let mut waiting: Vec<&str> = waits.iter().map(|wait| wait.agent.as_str()).collect();
        waiting.sort_unstable();
        assert_eq!(waiting, ["known", "work"]);
        assert!(waits.iter().all(|wait| wait.waits() && wait.stopped));
        let mut limits: Vec<_> = (store.quota_limits().unwrap().into_iter())
            .map(|limit| (limit.account, limit.reset_at))
            .collect();
        limits.sort();
        assert_eq!(
            limits,
            [
                ("Default".to_owned(), Some(now + day)),
                ("Work".to_owned(), Some(now + 2 * day))
            ]
        );
    }

    #[test]
    fn a_store_from_a_newer_flottille_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("flottille.db");
        Connection::open(&path)
            .unwrap()
            .pragma_update(None, "user_version", MIGRATIONS.len() + 1)
            .unwrap();

        let error = Store::open(&path).err().unwrap();

        assert!(error.to_string().contains("newer Flottille"), "{error}");
    }

    #[test]
    fn a_store_opened_read_only_reads_what_the_owner_wrote_and_refuses_to_write() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("flottille.db");
        let owner = Store::open(&path).unwrap();
        owner.append_event("seen", json!({"n": 1})).unwrap();

        let reader = Store::open_read_only(&path).unwrap();

        assert_eq!(reader.events_after(0, 10).unwrap().len(), 1);
        assert!(reader.append_event("again", json!({})).is_err());
        assert_eq!(owner.events_after(0, 10).unwrap().len(), 1);
    }

    #[test]
    fn a_store_never_made_is_not_opened_read_only() {
        let dir = tempfile::tempdir().unwrap();

        assert!(Store::open_read_only(&dir.path().join("none.db")).is_err());
    }

    fn a_post(kind: &str, comment_id: Option<&str>, fingerprint: Option<&str>) -> Post {
        Post {
            project: "app".into(),
            source: "github".into(),
            repository: "acme/app".into(),
            key: "12".into(),
            kind: kind.into(),
            comment_id: comment_id.map(str::to_owned),
            fingerprint: fingerprint.map(str::to_owned),
            posted_at: 7,
            agent: None,
        }
    }

    #[test]
    fn the_posts_of_an_item_are_kept_across_a_restart_and_a_body_is_kept_once() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("flottille.db");
        let store = Store::open(&path).unwrap();
        let comment = a_post("comment", Some("issuecomment-501"), None);
        let by_text = a_post("comment", None, Some("abc"));
        store.add_post(&comment).unwrap();
        store.add_post(&by_text).unwrap();
        store.add_post(&a_post("body", None, Some("one"))).unwrap();
        store.add_post(&a_post("body", None, Some("two"))).unwrap();
        drop(store);

        let store = Store::open(&path).unwrap();

        let posts = store.posts("app", "github", "acme/app", "12").unwrap();
        assert_eq!(posts.len(), 3, "{posts:?}");
        assert_eq!(posts[0], comment);
        assert_eq!(posts[1], by_text);
        assert_eq!(posts[2].fingerprint.as_deref(), Some("two"));
        assert!(
            store
                .posts("app", "github", "acme/app", "13")
                .unwrap()
                .is_empty()
        );
        assert!(
            store
                .posts("other", "github", "acme/app", "12")
                .unwrap()
                .is_empty()
        );
    }

    #[test]
    fn a_change_an_agent_made_is_kept_with_the_agent() {
        let store = Store::open_in_memory().unwrap();
        let change = Post {
            kind: "change".into(),
            fingerprint: Some("state:closed".into()),
            agent: Some("agent-1".into()),
            ..a_post("change", None, None)
        };
        store.add_post(&change).unwrap();
        store.add_post(&change).unwrap();

        let posts = store.posts("app", "github", "acme/app", "12").unwrap();

        assert_eq!(
            posts,
            [change.clone(), change],
            "a change is one record each time"
        );
    }

    #[test]
    fn an_opened_pull_is_taken_once_and_an_old_one_not_at_all() {
        let store = Store::open_in_memory().unwrap();
        let on = ("app", "api", "app/login");
        store.add_opened_pull(on, 1_000).unwrap();
        store.add_opened_pull(on, 5_000).unwrap();
        store
            .add_opened_pull(("app", "web", "app/login"), 5_000)
            .unwrap();

        // Taken one by one, in order; another repository's is its own.
        assert!(store.take_opened_pull(on, 0).unwrap());
        assert!(store.take_opened_pull(on, 0).unwrap());
        assert!(!store.take_opened_pull(on, 0).unwrap());
        assert!(
            store
                .take_opened_pull(("app", "web", "app/login"), 0)
                .unwrap()
        );

        // One that is too old no longer hides a pull request opened another way.
        store.add_opened_pull(on, 1_000).unwrap();
        assert!(!store.take_opened_pull(on, 2_000).unwrap());
    }

    #[test]
    fn a_store_before_the_posts_gains_their_table_and_keeps_its_events() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("flottille.db");
        let old = Connection::open(&path).unwrap();
        let previous = MIGRATIONS
            .iter()
            .position(|m| m.contains("CREATE TABLE posts"))
            .unwrap();
        for migration in &MIGRATIONS[..previous] {
            old.execute_batch(migration).unwrap();
        }
        old.pragma_update(None, "user_version", previous).unwrap();
        append_event(&old, "test.one", json!({})).unwrap();
        drop(old);

        let store = Store::open(&path).unwrap();

        assert_eq!(store.schema_version().unwrap(), MIGRATIONS.len());
        assert_eq!(store.last_seq().unwrap(), 1);
        store.add_post(&a_post("comment", Some("1"), None)).unwrap();
    }

    fn a_workspace() -> Workspace {
        Workspace {
            id: 0,
            project: "app".into(),
            name: "login".into(),
            branch: "app/login".into(),
            folder: "/data/workspaces/app/login".into(),
            project_folder: "/work/app".into(),
            created_at: 1_792_843_730_808,
            variables: [("STORE".to_owned(), "{workspace.path}/.store".to_owned())].into(),
            repositories: vec![Worktree {
                path: ".".into(),
                base: Base {
                    branch: "main".into(),
                    remote: "origin".into(),
                    reference: "refs/remotes/origin/main".into(),
                    commit: "0123abcd".into(),
                    fetched_now: true,
                    fetched_at: Some(1_792_843_730_000),
                    note: None,
                    fetch: None,
                },
                resumed: false,
                resumed_branch: None,
                laid: None,
                brought: None,
            }],
            steps: vec![
                Step {
                    position: 0,
                    repository: Some(".".into()),
                    action: Action::Worktree,
                    state: StepState::Pending,
                    failure: None,
                    started_at: None,
                    ended_at: None,
                    duration_ms: None,
                },
                Step {
                    position: 1,
                    repository: None,
                    action: Action::Run {
                        line: "make".into(),
                        args: Vec::new(),
                        refused: None,
                        task: None,
                        services: Vec::new(),
                        time_limit: 1800,
                    },
                    state: StepState::Pending,
                    failure: None,
                    started_at: None,
                    ended_at: None,
                    duration_ms: None,
                },
            ],
            teardown: Vec::new(),
            ticket: None,
            waits_for_disk: false,
        }
    }

    #[test]
    fn a_workspace_is_written_with_its_event_and_read_back() {
        let mut store = Store::open_in_memory().unwrap();
        let workspace = a_workspace();

        let (id, event) = store
            .create_workspace(&workspace, ("workspace.created", json!({"name": "login"})))
            .unwrap();

        assert_eq!(event.name, "workspace.created");
        let read = store.workspace("app", "login").unwrap().unwrap();
        assert_eq!(read, Workspace { id, ..workspace });
        assert_eq!(
            store.workspaces(Some("app")).unwrap(),
            std::slice::from_ref(&read)
        );
        assert_eq!(store.workspaces(None).unwrap(), [read]);
        assert!(store.workspaces(Some("other")).unwrap().is_empty());
        assert_eq!(store.workspace("app", "other").unwrap(), None);
    }

    #[test]
    fn a_workspace_s_branch_follows_with_its_event() {
        let mut store = Store::open_in_memory().unwrap();
        let (id, _) = store
            .create_workspace(&a_workspace(), ("workspace.created", json!({})))
            .unwrap();

        let event = store
            .set_workspace_branch(
                id,
                "feature/x",
                ("workspace.changed", json!({"branch": "feature/x"})),
            )
            .unwrap();

        assert_eq!(event.name, "workspace.changed");
        assert_eq!(store.workspace_by_id(id).unwrap().branch, "feature/x");
    }

    #[test]
    fn a_workspace_keeps_its_ticket_and_forgets_it_when_unlinked() {
        let mut store = Store::open_in_memory().unwrap();
        let (id, _) = store
            .create_workspace(
                &Workspace {
                    ticket: Some("#12".into()),
                    ..a_workspace()
                },
                ("workspace.created", json!({})),
            )
            .unwrap();
        assert_eq!(
            store.workspace_by_id(id).unwrap().ticket.as_deref(),
            Some("#12")
        );

        let event = store
            .set_ticket(
                id,
                Some("ABC-1"),
                ("workspace.ticket", json!({"ticket": "ABC-1"})),
            )
            .unwrap();
        assert_eq!(event.name, "workspace.ticket");
        assert_eq!(
            store.workspace_by_id(id).unwrap().ticket.as_deref(),
            Some("ABC-1")
        );
        store
            .set_ticket(id, None, ("workspace.ticket", json!({"ticket": null})))
            .unwrap();
        assert_eq!(store.workspace_by_id(id).unwrap().ticket, None);
    }

    #[test]
    fn a_step_naming_worktree_in_its_text_is_replaced_once_not_kept() {
        let mut store = Store::open_in_memory().unwrap();
        let step = |position, action| Step {
            position,
            repository: None,
            action,
            state: StepState::Pending,
            failure: None,
            started_at: None,
            ended_at: None,
            duration_ms: None,
        };
        let mut workspace = a_workspace();
        // Steps whose JSON holds "worktree" without being one.
        workspace.steps.push(step(
            2,
            Action::Copy {
                globs: vec!["worktree".into()],
            },
        ));
        workspace.steps.push(step(
            3,
            Action::Run {
                line: "git worktree prune".into(),
                args: Vec::new(),
                refused: None,
                task: Some("worktree".into()),
                services: Vec::new(),
                time_limit: 60,
            },
        ));
        let (id, _) = store
            .create_workspace(&workspace, ("workspace.created", json!({})))
            .unwrap();
        let laid = [step(
            0,
            Action::Copy {
                globs: vec!["worktree".into()],
            },
        )];

        assert!(store.replace_pending_steps(id, &laid).unwrap());

        let actions: Vec<Action> = store
            .workspace_by_id(id)
            .unwrap()
            .steps
            .into_iter()
            .map(|step| step.action)
            .collect();
        assert_eq!(
            actions,
            [
                Action::Worktree,
                Action::Copy {
                    globs: vec!["worktree".into()]
                }
            ]
        );
    }

    #[test]
    fn a_step_a_creation_left_out_stays_skipped_when_the_setup_is_laid_again() {
        let mut store = Store::open_in_memory().unwrap();
        let step = |position, state| Step {
            position,
            repository: None,
            action: Action::Run {
                line: format!("make {position}"),
                args: Vec::new(),
                refused: None,
                task: None,
                services: Vec::new(),
                time_limit: 60,
            },
            state,
            failure: None,
            started_at: None,
            ended_at: None,
            duration_ms: None,
        };
        let mut workspace = a_workspace();
        workspace.steps.push(step(2, StepState::Skipped));
        let (id, _) = store
            .create_workspace(&workspace, ("workspace.created", json!({})))
            .unwrap();
        assert_eq!(
            store.workspace_by_id(id).unwrap().steps[2].state,
            StepState::Skipped,
            "written as the creation chose"
        );

        // A step skipped is no step started: the setup is laid again, as chosen.
        let laid = [step(0, StepState::Pending), step(1, StepState::Skipped)];
        assert!(store.replace_pending_steps(id, &laid).unwrap());

        let states: Vec<StepState> = store
            .workspace_by_id(id)
            .unwrap()
            .steps
            .into_iter()
            .skip(1)
            .map(|step| step.state)
            .collect();
        assert_eq!(states, [StepState::Pending, StepState::Skipped]);
    }

    #[test]
    fn a_workspace_keeps_when_its_preparation_ended() {
        let mut store = Store::open_in_memory().unwrap();
        let (id, _) = store
            .create_workspace(&a_workspace(), ("workspace.created", json!({})))
            .unwrap();
        assert_eq!(store.workspace_ready_at(id).unwrap(), None);

        let event = store
            .workspace_ready(id, json!({"project": "app", "workspace": "login"}))
            .unwrap();

        assert_eq!(event.name, "workspace.ready");
        assert_eq!(store.workspace_ready_at(id).unwrap(), Some(event.at));
    }

    #[test]
    fn a_store_before_the_merged_tools_gives_its_agents_commands_status_and_agent_status() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("flottille.db");
        let old = Connection::open(&path).unwrap();
        let previous = MIGRATIONS
            .iter()
            .position(|m| m.contains("commands_status"))
            .unwrap();
        for migration in &MIGRATIONS[..previous] {
            old.execute_batch(migration).unwrap();
        }
        old.pragma_update(None, "user_version", previous).unwrap();
        for (id, tools) in [
            // A worker (Claude's names), a lead (opencode's), a stop with no output, an agent
            // already on the new names.
            (
                "000000000001",
                r#"["mcp__flottille__fs_read","mcp__flottille__commands_run","mcp__flottille__commands_output","mcp__flottille__commands_stop","mcp__flottille__report"]"#,
            ),
            (
                "000000000002",
                r#"["flottille_agent_launch","flottille_agent_read","flottille_agent_status","flottille_commands_output","flottille_report"]"#,
            ),
            (
                "000000000003",
                r#"["mcp__flottille__agent_read","mcp__flottille__commands_stop"]"#,
            ),
            (
                "000000000004",
                r#"["mcp__flottille__agent_status","mcp__flottille__commands_status"]"#,
            ),
        ] {
            old.execute(
                "INSERT INTO agents (id, provider, role, project, workspace, folder, state, \
                 created_at, updated_at, instructions, tools) VALUES (?1, 'claude', 'lead', \
                 'app', NULL, '/work/app', 'idle', 1, 1, 'text', ?2)",
                params![id, tools],
            )
            .unwrap();
        }
        drop(old);

        let store = Store::open(&path).unwrap();

        // Renamed again since by tasks (#131): `run` and `run_status`.
        let tools = |id: &str| store.agent(id).unwrap().unwrap().tools;
        assert_eq!(
            tools("000000000001"),
            [
                "mcp__flottille__fs_read",
                "mcp__flottille__run",
                "mcp__flottille__run_status",
                "mcp__flottille__report"
            ]
        );
        assert_eq!(
            tools("000000000002"),
            [
                "flottille_agent_launch",
                "flottille_agent_status",
                "flottille_run_status",
                "flottille_report"
            ]
        );
        assert_eq!(
            tools("000000000003"),
            ["mcp__flottille__agent_status", "mcp__flottille__run_status"]
        );
        assert_eq!(
            tools("000000000004"),
            ["mcp__flottille__agent_status", "mcp__flottille__run_status"]
        );
    }

    #[test]
    fn the_migration_removes_grants_and_families_and_starts_every_session_in_auto() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("flottille.db");
        let old = Connection::open(&path).unwrap();
        let previous = MIGRATIONS
            .iter()
            .position(|m| m.contains("ADD COLUMN gate_mode"))
            .unwrap();
        for migration in &MIGRATIONS[..previous] {
            old.execute_batch(migration).unwrap();
        }
        old.pragma_update(None, "user_version", previous).unwrap();
        drop(old);
        let agent = an_agent();
        // The old schema, with an agent, a grant for its tree and a run with grants.
        let old = Connection::open(&path).unwrap();
        old.execute_batch(&format!(
            "INSERT INTO agents (id, provider, role, project, folder, state, created_at, \
             updated_at, instructions, tools) VALUES ('{}', 'claude', 'lead', 'app', '/w', \
             'idle', 1, 1, 'i', '[]'); \
             INSERT INTO approval_requests (number, agent, tool, arguments, shown, reasons, \
             sensitive, identity, held_by, forwards, state, created_at, decision, kind) VALUES \
             (1, '{0}', 'commands_run', '{{}}', '{{}}', '[]', 0, 'x', 'user', '[]', 'allowed', 1, \
             'tree', 'catalogue'); \
             INSERT INTO approval_grants (tree, identity, request, created_at) VALUES \
             ('{0}', 'x', 1, 1); \
             INSERT INTO procedure_runs (agent, project, workspace, procedure, grants, children, \
             started_at) VALUES ('{0}', 'app', 'login', 'ship', '{{\"push\":\"allow\"}}', 1, 1);",
            agent.id
        ))
        .unwrap();
        drop(old);

        let store = Store::open(&path).unwrap();

        assert_eq!(store.schema_version().unwrap(), MIGRATIONS.len());
        let tables: u64 = store
            .connection
            .query_row(
                "SELECT count(*) FROM sqlite_master WHERE name = 'approval_grants'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(tables, 0);
        assert_eq!(
            store.agent(&agent.id).unwrap().unwrap().gate_mode,
            crate::agent::GateMode::Auto
        );
        let request = store.request(1).unwrap().unwrap();
        assert_eq!(
            (request.kind, request.decision),
            (approval::Kind::Call, Some(Decision::Once))
        );
    }

    #[test]
    fn a_store_before_the_tickets_keeps_its_workspaces_with_no_ticket() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("flottille.db");
        let old = Connection::open(&path).unwrap();
        let previous = MIGRATIONS
            .iter()
            .position(|m| m.contains("ADD COLUMN ticket"))
            .unwrap();
        for migration in &MIGRATIONS[..previous] {
            old.execute_batch(migration).unwrap();
        }
        old.pragma_update(None, "user_version", previous).unwrap();
        old.execute_batch(
            "INSERT INTO workspaces (project, name, branch, folder, project_folder, created_at, \
             variables, repositories) VALUES ('app', 'login', 'app/login', '/w', '/p', 100, '{}', '[]');",
        )
        .unwrap();
        drop(old);

        let store = Store::open(&path).unwrap();

        assert_eq!(store.schema_version().unwrap(), MIGRATIONS.len());
        assert_eq!(
            store.workspace("app", "login").unwrap().unwrap().ticket,
            None
        );
    }

    /// #1762: an entry kept before entries had a group has none, and reads as it did.
    #[test]
    fn an_entry_saved_before_this_has_no_group_and_reads_as_before() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("flottille.db");
        let old = Connection::open(&path).unwrap();
        let previous = MIGRATIONS
            .iter()
            .position(|m| m.contains("ADD COLUMN entry_group"))
            .unwrap();
        for migration in &MIGRATIONS[..previous] {
            old.execute_batch(migration).unwrap();
        }
        old.pragma_update(None, "user_version", previous).unwrap();
        old.execute_batch(
            "INSERT INTO vault_entries (name, description, url, username, project, updated_at) \
             VALUES ('sso', 'The dev sign-on', 'https://sso.example.com/', 'dev', 'app', 100);",
        )
        .unwrap();
        drop(old);

        let store = Store::open(&path).unwrap();

        assert_eq!(store.schema_version().unwrap(), MIGRATIONS.len());
        let entries = store.vault_entries().unwrap();
        assert_eq!(entries.len(), 1);
        let entry = &entries[0];
        assert_eq!(entry.group, None);
        assert_eq!(entry.description.as_deref(), Some("The dev sign-on"));
        assert_eq!(entry.urls, ["https://sso.example.com/"]);
        assert_eq!(entry.username.as_deref(), Some("dev"));
        assert_eq!(entry.project.as_deref(), Some("app"));
        assert!(entry.to_json()["group"].is_null());
    }

    #[test]
    fn a_finding_kept_before_the_kinds_is_a_bug_and_loses_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("flottille.db");
        let old = Connection::open(&path).unwrap();
        // The schema just before the migration that keeps a finding's kind, wherever it sits.
        let previous = MIGRATIONS
            .iter()
            .position(|m| m.contains("ADD COLUMN kind TEXT NOT NULL DEFAULT 'bug'"))
            .unwrap();
        for migration in &MIGRATIONS[..previous] {
            old.execute_batch(migration).unwrap();
        }
        old.pragma_update(None, "user_version", previous).unwrap();
        old.execute_batch(
            "INSERT INTO findings (title, expected, filed) VALUES \
             ('Empty list', 'tickets', NULL), ('Odd refusal', 'a write', 'issue 12');
             INSERT INTO finding_occurrences (finding, at, session, called, happened, differs) \
             VALUES (1, 100, 'a1', 'tickets list', 'empty', NULL), \
             (1, 200, 'a2', 'tickets list', 'empty again', 'after a retry'), \
             (2, 300, 'a1', 'fs_write', 'refused', NULL);",
        )
        .unwrap();
        drop(old);

        let store = Store::open(&path).unwrap();

        assert_eq!(store.schema_version().unwrap(), MIGRATIONS.len());
        let all = serde_json::to_value(store.findings().unwrap()).unwrap();
        assert_eq!(all.as_array().unwrap().len(), 2);
        assert_eq!(all[0]["kind"], "bug");
        assert_eq!(all[1]["kind"], "bug");
        assert_eq!(all[1]["filed"], "issue 12");
        assert_eq!(all[0]["count"], 2);
        assert_eq!(all[0]["occurrences"][1]["differs"], "after a retry");
        assert_eq!(all[0]["occurrences"][1]["task"], serde_json::Value::Null);
    }

    #[test]
    fn a_store_of_the_previous_schema_takes_when_each_workspace_was_ready_from_its_events() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("flottille.db");
        let old = Connection::open(&path).unwrap();
        // The schema just before the migration that keeps `ready_at`, wherever it sits.
        let previous = MIGRATIONS
            .iter()
            .position(|m| m.contains("ADD COLUMN ready_at"))
            .unwrap();
        for migration in &MIGRATIONS[..previous] {
            old.execute_batch(migration).unwrap();
        }
        old.pragma_update(None, "user_version", previous).unwrap();
        old.execute_batch(
            "INSERT INTO workspaces (project, name, branch, folder, project_folder, created_at, \
             variables, repositories) VALUES ('app', 'login', 'app/login', '/w', '/p', 100, '{}', '[]'), \
             ('app', 'docs', 'app/docs', '/d', '/p', 100, '{}', '[]');
             INSERT INTO events (at, name, data) VALUES \
             (50, 'workspace.ready', '{\"project\":\"app\",\"workspace\":\"login\"}'), \
             (150, 'workspace.ready', '{\"project\":\"app\",\"workspace\":\"login\"}'), \
             (160, 'workspace.ready', '{\"project\":\"other\",\"workspace\":\"login\"}');",
        )
        .unwrap();
        drop(old);

        let store = Store::open(&path).unwrap();

        assert_eq!(store.schema_version().unwrap(), MIGRATIONS.len());
        let id = |name: &str| store.workspace("app", name).unwrap().unwrap().id;
        assert_eq!(store.workspace_ready_at(id("login")).unwrap(), Some(150));
        assert_eq!(
            store.workspace_ready_at(id("docs")).unwrap(),
            None,
            "never ready"
        );
    }

    #[test]
    fn a_second_workspace_of_the_same_name_is_refused() {
        let mut store = Store::open_in_memory().unwrap();
        store
            .create_workspace(&a_workspace(), ("workspace.created", json!({})))
            .unwrap();

        let error = store
            .create_workspace(&a_workspace(), ("workspace.created", json!({})))
            .unwrap_err();

        assert_eq!(
            error.to_string(),
            "project app already has a workspace named login"
        );
        assert_eq!(store.last_seq().unwrap(), 1);
    }

    #[test]
    fn a_step_keeps_when_it_started_and_ended_and_forgets_it_when_it_goes_back_to_pending() {
        let mut store = Store::open_in_memory().unwrap();
        let (id, _) = store
            .create_workspace(&a_workspace(), ("workspace.created", json!({})))
            .unwrap();
        let started = store
            .set_step(
                id,
                0,
                StepState::Running,
                None,
                ("workspace.step_started", json!({})),
            )
            .unwrap();
        let running = store.workspace_by_id(id).unwrap();
        let done = store
            .set_step(
                id,
                0,
                StepState::Done,
                None,
                ("workspace.step_done", json!({})),
            )
            .unwrap();
        let ended = store.workspace_by_id(id).unwrap();
        store
            .reset_steps(id, &[0], ("workspace.resumed", json!({})))
            .unwrap();
        let reset = store.workspace_by_id(id).unwrap();

        assert_eq!(running.steps[0].started_at, Some(started.at));
        assert_eq!(running.steps[0].ended_at, None);
        assert_eq!(ended.steps[0].started_at, Some(started.at));
        assert_eq!(ended.steps[0].ended_at, Some(done.at));
        assert_eq!(
            ended.steps[1].started_at, None,
            "a step not started has no time"
        );
        assert_eq!(
            (reset.steps[0].started_at, reset.steps[0].ended_at),
            (None, None)
        );
    }

    #[test]
    fn a_step_keeps_how_long_it_took_and_forgets_it_when_it_goes_back_to_pending() {
        let mut store = Store::open_in_memory().unwrap();
        let (id, _) = store
            .create_workspace(&a_workspace(), ("workspace.created", json!({})))
            .unwrap();

        store.set_step_duration(id, 0, 1_234).unwrap();
        let timed = store.workspace_by_id(id).unwrap();
        store
            .reset_steps(id, &[0], ("workspace.resumed", json!({})))
            .unwrap();
        let reset = store.workspace_by_id(id).unwrap();

        assert_eq!(timed.steps[0].duration_ms, Some(1_234));
        assert_eq!(timed.steps[1].duration_ms, None, "a step that did not end");
        assert_eq!(reset.steps[0].duration_ms, None);
    }

    #[test]
    fn a_step_changes_state_with_its_event_and_goes_back_to_pending() {
        let mut store = Store::open_in_memory().unwrap();
        let (id, _) = store
            .create_workspace(&a_workspace(), ("workspace.created", json!({})))
            .unwrap();
        let failure = Failure {
            doing: "make (in .)".into(),
            output: "make: *** no rule".into(),
        };

        store
            .set_step(
                id,
                0,
                StepState::Done,
                None,
                ("workspace.step_done", json!({})),
            )
            .unwrap();
        store
            .set_step(
                id,
                1,
                StepState::Failed,
                Some(&failure),
                ("workspace.step_failed", json!({})),
            )
            .unwrap();
        let failed = store.workspace_by_id(id).unwrap();
        store
            .reset_steps(id, &[1], ("workspace.resumed", json!({})))
            .unwrap();
        let resumed = store.workspace_by_id(id).unwrap();

        assert_eq!(failed.state(), crate::workspace::State::Failed);
        assert_eq!(failed.steps[0].state, StepState::Done);
        assert_eq!(failed.steps[1].failure, Some(failure));
        assert_eq!(resumed.steps[1].state, StepState::Pending);
        assert_eq!(resumed.steps[1].failure, None);
        assert_eq!(resumed.state(), crate::workspace::State::Preparing);
        let names: Vec<_> = store
            .events_after(1, 10)
            .unwrap()
            .into_iter()
            .map(|e| e.name)
            .collect();
        assert_eq!(
            names,
            [
                "workspace.step_done",
                "workspace.step_failed",
                "workspace.resumed"
            ]
        );
    }

    #[test]
    fn a_removed_workspace_takes_its_steps_with_it() {
        let mut store = Store::open_in_memory().unwrap();
        let (id, _) = store
            .create_workspace(&a_workspace(), ("workspace.created", json!({})))
            .unwrap();

        store
            .remove_workspace(id, ("workspace.removed", json!({})))
            .unwrap();

        assert_eq!(store.workspace("app", "login").unwrap(), None);
        let steps: i64 = store
            .connection
            .query_row("SELECT count(*) FROM workspace_steps", [], |row| row.get(0))
            .unwrap();
        assert_eq!(steps, 0);
    }

    /// An agent written as a store of the agents' first schema (3) did.
    fn insert_old_agent(path: &Path) {
        let old = Connection::open(path).unwrap();
        old.execute(
            "INSERT INTO agents (id, provider, role, project, workspace, folder, state, \
             created_at, updated_at, instructions, tools) VALUES ('0123456789ab', 'claude', \
             'lead', 'app', NULL, '/work/app', 'idle', 1, 1, 'text', '[]')",
            [],
        )
        .unwrap();
    }

    fn an_agent() -> Agent {
        Agent {
            id: "0123456789ab".into(),
            provider: "claude".into(),
            role: "lead".into(),
            project: "app".into(),
            workspace: Some("login".into()),
            folder: "/data/workspaces/app/login".into(),
            state: AgentState::Starting,
            state_reason: None,
            created_at: 1_792_843_730_808,
            updated_at: 1_792_843_730_808,
            active_at: None,
            exchanged_at: None,
            ended_at: None,
            chosen: Choices {
                model: Some("haiku".into()),
                ..Choices::default()
            },
            taken: Choices::default(),
            pending: Choices::default(),
            native_id: None,
            agent_version: None,
            instructions: "shared\n\n__SYSTEM_PROMPT_DYNAMIC_BOUNDARY__\n\nsession".into(),
            tools: vec!["mcp__flottille__fs_read".into()],
            parent: None,
            depth: 0,
            epoch: 0,
            title: None,
            brief: Some("hello".into()),
            reported_at: None,
            quiet_turns: 0,
            waiting_on_answer: false,
            reopens: false,
            images: None,
            gate_mode: GateMode::Auto,
            pinned: false,
            launched_by: None,
            led: false,
            detached_from: None,
            routine: None,
            titled_by: None,
            account: None,
            other_accounts: Default::default(),
        }
    }

    #[test]
    fn an_agent_is_written_with_its_event_and_read_back() {
        let mut store = Store::open_in_memory().unwrap();
        let agent = an_agent();

        let event = store
            .create_agent(&agent, ("agent.created", json!({"agent": agent.id})))
            .unwrap();

        assert_eq!(store.agent(&agent.id).unwrap(), Some(agent.clone()));
        assert_eq!(store.agents().unwrap(), std::slice::from_ref(&agent));
        assert_eq!(store.agent("other").unwrap(), None);
        assert_eq!(store.agent_events(&agent.id, 0, 10).unwrap(), [event]);
    }

    #[test]
    fn a_child_of_a_routine_run_is_one_whatever_its_parent_becomes() {
        let mut store = Store::open_in_memory().unwrap();
        let root = an_agent();
        store
            .create_agent(&root, ("agent.created", json!({})))
            .unwrap();
        assert!(!store.routine_run_session(&root.id).unwrap());
        store.set_routine_run_session_flag(&root.id).unwrap();
        let child = Agent {
            id: "child0000000".into(),
            parent: Some(root.id.clone()),
            ..an_agent()
        };
        store
            .create_agent(&child, ("agent.created", json!({})))
            .unwrap();
        store
            .connection
            .execute("UPDATE agents SET parent = NULL WHERE id = ?1", [&child.id])
            .unwrap();

        assert!(store.routine_run_session(&root.id).unwrap());
        assert!(
            store.routine_run_session(&child.id).unwrap(),
            "its own flag"
        );
        assert!(!store.routine_run_session("gone").unwrap());
    }

    #[test]
    fn a_child_of_a_read_only_session_is_read_only_whatever_its_parent_becomes() {
        let mut store = Store::open_in_memory().unwrap();
        let root = an_agent();
        store
            .create_agent(&root, ("agent.created", json!({})))
            .unwrap();
        assert!(!store.read_only(&root.id).unwrap());
        store.set_read_only(&root.id).unwrap();
        let child = Agent {
            id: "child0000000".into(),
            parent: Some(root.id.clone()),
            ..an_agent()
        };
        store
            .create_agent(&child, ("agent.created", json!({})))
            .unwrap();
        let other = Agent {
            id: "other0000000".into(),
            ..an_agent()
        };
        store
            .create_agent(&other, ("agent.created", json!({})))
            .unwrap();

        store
            .connection
            .execute("UPDATE agents SET parent = NULL WHERE id = ?1", [&child.id])
            .unwrap();

        assert!(store.read_only(&root.id).unwrap());
        assert!(store.read_only(&child.id).unwrap(), "its own flag");
        assert!(!store.read_only(&other.id).unwrap());
        assert!(!store.read_only("gone").unwrap());
    }

    #[test]
    fn the_sweep_reads_the_agents_still_running_and_the_sessions_kept_not_the_whole_history() {
        let mut store = Store::open_in_memory().unwrap();
        let made = |id: &str, parent: Option<&str>, reopens: bool, native: Option<&str>| Agent {
            id: id.into(),
            parent: parent.map(str::to_owned),
            reopens,
            native_id: native.map(str::to_owned),
            ..an_agent()
        };
        let agents = [
            made("running00000", None, true, Some("s1")),
            made("kept00000000", None, true, Some("s2")),
            made("forgotten000", None, false, Some("s3")),
            made("nosession000", None, true, None),
            made("worker000000", Some("kept00000000"), true, Some("s4")),
            made("failed000000", None, true, Some("s5")),
        ];
        for agent in &agents {
            store
                .create_agent(agent, ("agent.created", json!({})))
                .unwrap();
        }
        for (id, state) in [
            ("kept00000000", AgentState::Ended),
            ("forgotten000", AgentState::Ended),
            ("nosession000", AgentState::Ended),
            ("worker000000", AgentState::Ended),
            ("failed000000", AgentState::Failed),
        ] {
            let change = AgentChange {
                state: Some(state),
                ..AgentChange::default()
            };
            store.change_agent(id, change, None).unwrap();
        }
        let ids = |agents: Vec<Agent>| agents.into_iter().map(|a| a.id).collect::<Vec<_>>();

        assert_eq!(ids(store.live_agents().unwrap()), ["running00000"]);
        // A failed root keeps its session too: it can be resumed (#631).
        assert_eq!(
            ids(store.kept_sessions().unwrap()),
            ["failed000000", "kept00000000"]
        );
    }

    #[test]
    fn a_child_that_ends_is_not_kept() {
        let mut store = Store::open_in_memory().unwrap();
        let made = |id: &str, parent: Option<&str>, depth: u32, led: bool| Agent {
            id: id.into(),
            parent: parent.map(str::to_owned),
            depth,
            led,
            launched_by: led.then(|| "root00000000".to_owned()),
            reopens: true,
            native_id: Some(format!("session-{id}")),
            ..an_agent()
        };
        // A root, its local child, a child of an agent of another machine (no parent here,
        // below depth 0) and a session led by an agent (a root: its pilot is not its parent).
        let agents = [
            made("root00000000", None, 0, false),
            made("local0000000", Some("root00000000"), 1, false),
            made("remote000000", None, 1, false),
            made("led000000000", None, 0, true),
        ];
        for agent in &agents {
            store
                .create_agent(agent, ("agent.created", json!({})))
                .unwrap();
        }

        for agent in &agents {
            let ended = AgentChange {
                state: Some(AgentState::Ended),
                ..AgentChange::default()
            };
            store.change_agent(&agent.id, ended, None).unwrap();
        }

        let reopens = |id: &str| store.agent(id).unwrap().unwrap().reopens;
        assert!(!reopens("local0000000"));
        assert!(!reopens("remote000000"));
        assert!(reopens("root00000000"));
        assert!(reopens("led000000000"));
        let kept: Vec<_> = store
            .kept_sessions()
            .unwrap()
            .into_iter()
            .map(|agent| agent.id)
            .collect();
        assert_eq!(kept, ["led000000000", "root00000000"]);
    }

    #[test]
    fn a_leave_is_granted_only_while_both_sessions_are_live() {
        let mut store = Store::open_in_memory().unwrap();
        let writer = an_agent();
        let mut session = an_agent();
        session.id = "session00000".into();
        for agent in [&writer, &session] {
            store
                .create_agent(agent, ("agent.created", json!({})))
                .unwrap();
        }
        let ended = AgentChange {
            state: Some(AgentState::Ended),
            ..AgentChange::default()
        };
        store.change_agent(&session.id, ended, None).unwrap();

        let granted = store.grant_leave(&writer.id, &session.id, 7).unwrap();

        assert_eq!(granted, (None, None));
        store.resume_agent(&session.id).unwrap().unwrap();
        assert!(!store.has_leave(&writer.id, &session.id).unwrap());
        let (leave, event) = store.grant_leave(&writer.id, &session.id, 8).unwrap();
        assert_eq!(leave.map(|l| l.request), Some(8));
        assert_eq!(event.unwrap().name, "leave.granted");
    }

    #[test]
    fn a_store_of_the_alpha_with_exceptions_of_no_scope_migrates_and_grants_one() {
        // `session_exceptions` as the pre-release v0.4.1-alpha.feat-1220-one-off-exception.37
        // made it, its last migration.
        const RELEASED: &str = "
    CREATE TABLE session_exceptions (
        agent      TEXT NOT NULL REFERENCES agents (id) ON DELETE CASCADE,
        rule       TEXT NOT NULL,
        why        TEXT NOT NULL,
        request    INTEGER NOT NULL,
        granted_at INTEGER NOT NULL,
        PRIMARY KEY (agent, rule)
    ) STRICT;
";
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("flottille.db");
        let old = Connection::open(&path).unwrap();
        let previous = MIGRATIONS
            .iter()
            .position(|m| m.contains("CREATE TABLE session_exceptions"))
            .unwrap();
        for migration in &MIGRATIONS[..previous] {
            old.execute_batch(migration).unwrap();
        }
        old.execute_batch(RELEASED).unwrap();
        old.pragma_update(None, "user_version", previous + 1)
            .unwrap();
        drop(old);

        let mut store = Store::open(&path).unwrap();
        let agent = an_agent();
        store
            .create_agent(&agent, ("agent.created", json!({})))
            .unwrap();
        let scope = Scope {
            repository: ".".into(),
            branch: "app/login".into(),
            pull: Some(12),
            head: Some("1111111111111111111111111111111111111111".into()),
            blocks: Some("its checks fail (secrets)".into()),
        };
        let (granted, _) = store
            .grant_exception(&agent.id, "merge-blocked", "a check refuses it", 4, &scope)
            .unwrap();

        assert!(granted.is_some());
        assert_eq!(store.schema_version().unwrap(), MIGRATIONS.len());
        let listed = store.exceptions_of(&agent.id).unwrap();
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].scope, scope);
    }

    #[test]
    fn an_exception_lasts_while_its_session_does_and_is_its_own() {
        let mut store = Store::open_in_memory().unwrap();
        let agent = an_agent();
        let mut other = an_agent();
        other.id = "other0000000".into();
        for agent in [&agent, &other] {
            store
                .create_agent(agent, ("agent.created", json!({})))
                .unwrap();
        }

        let scope = Scope {
            repository: ".".into(),
            branch: "app/login".into(),
            ..Scope::default()
        };
        let (granted, event) = store
            .grant_exception(&agent.id, "force-push", "a check refuses it", 4, &scope)
            .unwrap();
        assert_eq!(granted.map(|e| e.request), Some(4));
        assert_eq!(event.unwrap().name, "exception.granted");
        assert!(store.exception(&agent.id, "force-push").unwrap().is_some());
        assert!(!store.exception(&other.id, "force-push").unwrap().is_some());
        assert!(
            !store
                .exception(&agent.id, "merge-blocked")
                .unwrap()
                .is_some()
        );
        // Given again for that rule, the new one replaces it: its Allow is never lost.
        let wider = Scope {
            branch: "app/other".into(),
            ..scope.clone()
        };
        let (again, event) = store
            .grant_exception(&agent.id, "force-push", "again", 5, &wider)
            .unwrap();
        assert_eq!(again.map(|e| e.request), Some(5));
        assert_eq!(event.unwrap().name, "exception.granted");
        let listed = store.exceptions_of(&agent.id).unwrap();
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].why, "again");
        assert_eq!(listed[0].scope, wider);

        let (withdrawn, event) = store.withdraw_exception(&agent.id, "force-push").unwrap();
        assert_eq!(withdrawn.map(|e| e.rule).as_deref(), Some("force-push"));
        assert_eq!(event.unwrap().name, "exception.withdrawn");
        assert_eq!(
            store.withdraw_exception(&agent.id, "force-push").unwrap(),
            (None, None)
        );

        // The end of the session takes it, even to be resumed; an ended one gets none.
        store
            .grant_exception(
                &agent.id,
                "force-push",
                "a check refuses it",
                6,
                &Scope::default(),
            )
            .unwrap();
        let ended = AgentChange {
            state: Some(AgentState::Ended),
            ..AgentChange::default()
        };
        store.change_agent(&agent.id, ended, None).unwrap();
        assert!(!store.exception(&agent.id, "force-push").unwrap().is_some());
        assert_eq!(
            store
                .grant_exception(&agent.id, "force-push", "x", 7, &Scope::default())
                .unwrap(),
            (None, None)
        );
    }

    #[test]
    fn a_draft_is_replaced_in_one_step_and_says_the_pictures_it_no_longer_holds() {
        let mut store = Store::open_in_memory().unwrap();
        let names = |names: &[&str]| names.iter().map(|n| (*n).to_owned()).collect::<Vec<_>>();
        assert_eq!(
            store
                .set_draft("session:a", "one", Some(&names(&["a.png", "b.png"])), None)
                .unwrap(),
            (true, vec![])
        );
        // No pictures given: it keeps the ones it has.
        assert_eq!(
            store.set_draft("session:a", "two", None, None).unwrap(),
            (true, vec![])
        );
        assert_eq!(
            store.draft("session:a").unwrap(),
            Some(KeptDraft {
                text: "two".into(),
                pictures: names(&["a.png", "b.png"]),
                quotes: Vec::new()
            })
        );
        // Others given: the ones it no longer holds are said, to be removed once this is over.
        assert_eq!(
            store
                .set_draft(
                    "session:a",
                    "three",
                    Some(&names(&["b.png", "c.png"])),
                    None
                )
                .unwrap(),
            (true, names(&["a.png"]))
        );
        // Nothing left to send: the draft is forgotten, with all its pictures.
        assert_eq!(
            store
                .set_draft("session:a", "  ", Some(&names(&[])), None)
                .unwrap(),
            (false, names(&["b.png", "c.png"]))
        );
        assert_eq!(store.draft("session:a").unwrap(), None);
        assert!(store.draft_keys().unwrap().is_empty());
    }

    #[test]
    fn an_ended_or_failed_agent_is_resumed_on_its_session() {
        let mut store = Store::open_in_memory().unwrap();
        let mut agent = an_agent();
        agent.native_id = Some("s1".into());
        let mut failed = an_agent();
        failed.id = "failed000000".into();
        for agent in [&agent, &failed] {
            store
                .create_agent(agent, ("agent.created", json!({})))
                .unwrap();
        }
        assert_eq!(store.resume_agent(&agent.id).unwrap(), None, "not ended");
        for (id, state) in [
            (&agent.id, AgentState::Ended),
            (&failed.id, AgentState::Failed),
        ] {
            let change = AgentChange {
                state: Some(state),
                state_reason: Some("stopped by the user".into()),
                ..AgentChange::default()
            };
            store.change_agent(id, change, None).unwrap();
        }

        let (resumed, event) = store.resume_agent(&agent.id).unwrap().unwrap();

        assert_eq!(resumed.state, AgentState::Idle);
        assert_eq!((resumed.state_reason, resumed.ended_at), (None, None));
        assert_eq!(resumed.native_id.as_deref(), Some("s1"));
        assert_eq!(resumed.epoch, agent.epoch);
        assert_eq!(event.name, "agent.resumed");
        // A failed root too (#631): its session is rarely what failed.
        let (resumed, _) = store.resume_agent(&failed.id).unwrap().unwrap();
        assert_eq!(resumed.state, AgentState::Idle);
        assert_eq!(store.resume_agent(&failed.id).unwrap(), None, "once");
    }

    #[test]
    fn a_pending_change_of_options_is_kept_then_chosen_and_forgotten() {
        let mut store = Store::open_in_memory().unwrap();
        let agent = an_agent();
        store
            .create_agent(&agent, ("agent.created", json!({})))
            .unwrap();
        let pending = Choices {
            model: Some("opus".into()),
            effort: Some("high".into()),
            mode: None,
        };

        let (waiting, event) = store
            .change_agent(
                &agent.id,
                AgentChange {
                    pending: Some(pending.clone()),
                    ..AgentChange::default()
                },
                Some(("agent.options_pending", json!({}))),
            )
            .unwrap();

        assert_eq!(waiting.pending, pending);
        assert_eq!(waiting.chosen.model.as_deref(), Some("haiku"));
        assert_eq!(event.unwrap().name, "agent.options_pending");
        let (taken, _) = store
            .change_agent(
                &agent.id,
                AgentChange {
                    chosen: Some(pending.clone()),
                    pending: Some(Choices::default()),
                    ..AgentChange::default()
                },
                None,
            )
            .unwrap();
        assert_eq!(taken.pending, Choices::default());
        assert_eq!(taken.chosen.model.as_deref(), Some("opus"));
        assert_eq!(taken.chosen.effort.as_deref(), Some("high"));
    }

    #[test]
    fn an_agent_changes_and_a_final_state_is_never_left() {
        let mut store = Store::open_in_memory().unwrap();
        let agent = an_agent();
        store
            .create_agent(&agent, ("agent.created", json!({})))
            .unwrap();
        let taken = Choices {
            model: Some("haiku-4".into()),
            ..Choices::default()
        };

        let (opened, _) = store
            .change_agent(
                &agent.id,
                AgentChange {
                    state: Some(AgentState::Idle),
                    native_id: Some("session-1".into()),
                    agent_version: Some("fake 1.0".into()),
                    taken: Some(taken.clone()),
                    ..AgentChange::default()
                },
                None,
            )
            .unwrap();
        let (failed, event) = store
            .change_agent(
                &agent.id,
                AgentChange {
                    state: Some(AgentState::Failed),
                    state_reason: Some("its process died".into()),
                    ..AgentChange::default()
                },
                Some(("agent.died", json!({}))),
            )
            .unwrap();
        let (still, _) = store
            .change_agent(
                &agent.id,
                AgentChange {
                    state: Some(AgentState::Idle),
                    ..AgentChange::default()
                },
                None,
            )
            .unwrap();

        assert_eq!(opened.state, AgentState::Idle);
        assert_eq!(opened.native_id.as_deref(), Some("session-1"));
        assert_eq!(opened.taken, taken);
        assert_eq!(failed.state, AgentState::Failed);
        assert!(failed.ended_at.is_some());
        assert_eq!(event.unwrap().name, "agent.died");
        assert_eq!(still.state, AgentState::Failed);
        assert_eq!(still.state_reason.as_deref(), Some("its process died"));
    }

    #[test]
    fn only_an_event_of_activity_moves_the_agent_active_time() {
        let mut store = Store::open_in_memory().unwrap();
        let agent = an_agent();
        store
            .create_agent(&agent, ("agent.created", json!({})))
            .unwrap();

        let replayed = store
            .append_agent_event(&agent.id, "agent.message", json!({"replay": true}), false)
            .unwrap();
        let before = store.agent(&agent.id).unwrap().unwrap().active_at;
        let live = store
            .append_agent_event(&agent.id, "agent.message", json!({"replay": false}), true)
            .unwrap();
        store.append_event("daemon.started", json!({})).unwrap();

        assert_eq!(before, None);
        assert_eq!(
            store.agent(&agent.id).unwrap().unwrap().active_at,
            Some(live.at)
        );
        let names: Vec<u64> = store
            .agent_events(&agent.id, replayed.seq - 1, 10)
            .unwrap()
            .into_iter()
            .map(|e| e.seq)
            .collect();
        assert_eq!(names, [replayed.seq, live.seq]);
    }

    #[test]
    fn the_pieces_written_together_keep_their_order_and_their_activity() {
        let mut store = Store::open_in_memory().unwrap();
        let agent = an_agent();
        store
            .create_agent(&agent, ("agent.created", json!({})))
            .unwrap();
        let piece = |text: &str, activity| {
            (
                agent.id.clone(),
                "agent.message".to_owned(),
                json!({"text": text}),
                activity,
            )
        };

        let written = store
            .append_agent_events(&[piece("one ", false), piece("two", true)])
            .unwrap();

        assert_eq!(written.len(), 2);
        let texts: Vec<Value> = store
            .agent_events(&agent.id, written[0].seq - 1, 10)
            .unwrap()
            .into_iter()
            .map(|e| e.data["text"].clone())
            .collect();
        assert_eq!(texts, [json!("one "), json!("two")]);
        assert_eq!(
            store.agent(&agent.id).unwrap().unwrap().active_at,
            Some(written[1].at)
        );
    }

    #[test]
    fn the_last_exchange_moves_with_the_user_s_message_and_the_end_of_a_turn_only() {
        let mut store = Store::open_in_memory().unwrap();
        let agent = an_agent();
        store
            .create_agent(&agent, ("agent.created", json!({})))
            .unwrap();
        let exchanged = |store: &Store| store.agent(&agent.id).unwrap().unwrap().exchanged_at;
        assert_eq!(exchanged(&store), None, "nothing exchanged yet");

        store
            .append_agent_event(&agent.id, "agent.message", json!({"text": "hi"}), true)
            .unwrap();
        store
            .append_agent_event(&agent.id, "agent.tool_call", json!({}), true)
            .unwrap();
        assert_eq!(
            exchanged(&store),
            None,
            "work done during a turn is no exchange"
        );

        let mut brief = a_delivery("brief-1", "brief");
        brief.agent = agent.id.clone();
        store.deliver(&brief).unwrap();
        store
            .move_deliveries(
                &agent.id,
                &[brief.id.clone()],
                "queued",
                "sending",
                "prompt",
            )
            .unwrap();
        assert_eq!(exchanged(&store), None, "a brief is not the user's message");

        let mut note = a_delivery("user-1", "user");
        note.agent = agent.id.clone();
        store.deliver(&note).unwrap();
        store
            .move_deliveries(&agent.id, &[note.id.clone()], "queued", "sending", "prompt")
            .unwrap();
        let written = exchanged(&store).expect("the user's message is an exchange");

        let ended = store
            .append_agent_event(&agent.id, "agent.turn_ended", json!({}), false)
            .unwrap();
        assert_eq!(exchanged(&store), Some(ended.at.max(written)));
    }

    #[test]
    fn processes_are_recorded_with_their_start_time_and_forgotten() {
        let store = Store::open_in_memory().unwrap();
        store.add_process(4242, 77, "a", "b1").unwrap();
        store.add_process(4343, 78, "b", "b1").unwrap();
        store.remove_process(4242).unwrap();
        assert_eq!(store.processes().unwrap(), [(4343, 78, "b1".to_owned())]);
    }

    #[test]
    fn a_store_of_the_workspaces_schema_keeps_them_and_gains_the_agents() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("flottille.db");
        let old = Connection::open(&path).unwrap();
        old.execute_batch(MIGRATIONS[0]).unwrap();
        old.execute_batch(MIGRATIONS[1]).unwrap();
        old.pragma_update(None, "user_version", 2).unwrap();
        old.execute_batch(
            "INSERT INTO workspaces (project, name, branch, folder, project_folder, created_at, \
             variables, repositories) VALUES ('app', 'login', 'app/login', '/w', '/p', 1, '{}', '[]')",
        )
        .unwrap();
        drop(old);

        let store = Store::open(&path).unwrap();

        assert_eq!(store.schema_version().unwrap(), MIGRATIONS.len());
        assert_eq!(store.workspaces(None).unwrap().len(), 1);
        assert!(store.agents().unwrap().is_empty());
    }

    #[test]
    fn the_migration_of_skills_and_commands_renames_the_tools_requests_and_steps() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("flottille.db");
        let old = Connection::open(&path).unwrap();
        let previous = MIGRATIONS
            .iter()
            .position(|m| m.contains("DROP TABLE procedure_runs"))
            .unwrap();
        for migration in &MIGRATIONS[..previous] {
            old.execute_batch(migration).unwrap();
        }
        old.pragma_update(None, "user_version", previous).unwrap();
        let agent = an_agent();
        old.execute_batch(&format!(
            "INSERT INTO agents (id, provider, role, project, folder, state, created_at, \
             updated_at, instructions, tools) VALUES ('{}', 'claude', 'lead', 'app', '/w', \
             'idle', 1, 1, 'i', '[\"mcp__flottille__fs_read\",\"mcp__flottille__reference_read\",\
             \"mcp__flottille__procedure\",\"mcp__flottille__project\"]'); \
             INSERT INTO approval_requests (number, agent, tool, arguments, shown, reasons, \
             sensitive, identity, held_by, forwards, state, created_at, kind) VALUES \
             (1, '{0}', 'procedure', '{{\"action\":\"start\"}}', '{{}}', '[]', 0, 'x', 'user', \
             '[]', 'pending', 1, 'action'); \
             INSERT INTO workspaces (id, project, name, branch, folder, project_folder, \
             created_at, variables, repositories) VALUES (1, 'app', 'login', 'app/login', '/w', \
             '/p', 1, '{{}}', '[]'); \
             INSERT INTO workspace_steps (workspace, position, repository, action, state) VALUES \
             (1, 0, NULL, '{{\"kind\":\"run\",\"line\":\"make\",\"command\":\"build\",\
             \"time_limit\":60}}', 'done');",
            agent.id
        ))
        .unwrap();
        drop(old);

        let store = Store::open(&path).unwrap();

        assert_eq!(
            store.agent(&agent.id).unwrap().unwrap().tools,
            [
                "mcp__flottille__fs_read",
                "mcp__flottille__skill_read",
                "mcp__flottille__commands",
                "mcp__flottille__project"
            ]
        );
        assert_eq!(store.request(1).unwrap().unwrap().tool, "commands");
        let steps = store.workspace("app", "login").unwrap().unwrap().steps;
        assert_eq!(
            steps[0].action,
            Action::Run {
                line: "make".into(),
                args: Vec::new(),
                refused: None,
                task: Some("build".into()),
                services: Vec::new(),
                time_limit: 60
            }
        );
        let tables: u64 = store
            .connection
            .query_row(
                "SELECT count(*) FROM sqlite_master WHERE name = 'procedure_runs'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(tables, 0);
    }

    #[test]
    fn the_migration_of_tasks_renames_the_command_tools_and_keeps_the_runs_with_their_project() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("flottille.db");
        let old = Connection::open(&path).unwrap();
        let previous = MIGRATIONS
            .iter()
            .position(|m| m.contains("CREATE TABLE runs_by_project"))
            .unwrap();
        for migration in &MIGRATIONS[..previous] {
            old.execute_batch(migration).unwrap();
        }
        old.pragma_update(None, "user_version", previous).unwrap();
        let agent = an_agent();
        old.execute_batch(&format!(
            "INSERT INTO agents (id, provider, role, project, folder, state, created_at, \
             updated_at, instructions, tools) VALUES ('{}', 'claude', 'lead', 'app', '/w', \
             'idle', 1, 1, 'i', '[\"mcp__flottille__fs_read\",\"mcp__flottille__commands_list\",\
             \"mcp__flottille__commands_run\",\"mcp__flottille__commands_status\",\
             \"mcp__flottille__skill_read\"]'); \
             INSERT INTO approval_requests (number, agent, tool, arguments, shown, reasons, \
             sensitive, identity, held_by, forwards, state, created_at, kind) VALUES \
             (1, '{0}', 'commands_run', '{{\"command\":\"test\"}}', '{{}}', '[]', 0, 'x', \
             'user', '[]', 'pending', 1, 'call'); \
             INSERT INTO runs (id, agent, name, line, folder, state, started_at, output) VALUES \
             ('r1', '{0}', 'test', 'make test', '/w', 'exited', 5, 'ok');",
            agent.id
        ))
        .unwrap();
        drop(old);

        let store = Store::open(&path).unwrap();

        assert_eq!(
            store.agent(&agent.id).unwrap().unwrap().tools,
            [
                "mcp__flottille__fs_read",
                "mcp__flottille__tasks",
                "mcp__flottille__run",
                "mcp__flottille__run_status",
                "mcp__flottille__skill_read",
            ]
        );
        let request = store.request(1).unwrap().unwrap();
        assert_eq!(request.tool, "run");
        assert_eq!(request.arguments, json!({"task": "test"}));
        let run = store.run("r1").unwrap().unwrap();
        assert_eq!(run.agent.as_deref(), Some(agent.id.as_str()));
        assert_eq!(run.project, "app");
    }

    #[test]
    fn sessions_launched_before_keep_their_relation() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("flottille.db");
        let old = Connection::open(&path).unwrap();
        let previous = MIGRATIONS
            .iter()
            .position(|m| m.contains("ADD COLUMN led INTEGER"))
            .unwrap();
        for migration in &MIGRATIONS[..previous] {
            old.execute_batch(migration).unwrap();
        }
        old.pragma_update(None, "user_version", previous).unwrap();
        // A starter, a session it still follows, one it does not, and a root of the user's.
        for (id, launched_by) in [
            ("000000000001", None),
            ("000000000002", Some("000000000001")),
            ("000000000003", Some("000000000001")),
            ("000000000004", None),
        ] {
            old.execute(
                "INSERT INTO agents (id, provider, role, project, workspace, folder, state, \
                 created_at, updated_at, instructions, tools, launched_by) VALUES (?1, 'claude', \
                 'lead', 'app', NULL, '/work/app', 'idle', 1, 1, 'text', '[]', ?2)",
                params![id, launched_by],
            )
            .unwrap();
        }
        old.execute(
            "INSERT INTO subscriptions (id, agent, source, target, events, from_whom, seen, \
             created_at, expires_at) VALUES ('s1', '000000000001', 'session', \
             '{\"session\":\"000000000002\",\"title\":\"Login\"}', '[\"turn-ended\"]', \
             'anyone', '{}', 1, 9)",
            [],
        )
        .unwrap();
        drop(old);

        let store = Store::open(&path).unwrap();

        let led = |id: &str| store.agent(id).unwrap().unwrap().led;
        assert!(led("000000000002"), "a followed session is led");
        assert!(!led("000000000003"), "an unfollowed one is handed");
        assert!(!led("000000000004"));
        for id in ["000000000002", "000000000003"] {
            assert_eq!(
                store.agent(id).unwrap().unwrap().launched_by.as_deref(),
                Some("000000000001")
            );
        }
        let events: String = store
            .connection
            .query_row(
                "SELECT events FROM subscriptions WHERE id = 's1'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(events, r#"["asked","reported","ended"]"#);
    }

    #[test]
    fn the_migration_of_the_tool_families_renames_the_forge_ticket_and_removal_tools() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("flottille.db");
        let old = Connection::open(&path).unwrap();
        let previous = MIGRATIONS
            .iter()
            .position(|m| m.contains("WHEN 'workspace_remove' THEN 'workspace'"))
            .unwrap();
        for migration in &MIGRATIONS[..previous] {
            old.execute_batch(migration).unwrap();
        }
        old.pragma_update(None, "user_version", previous).unwrap();
        for (id, tools) in [
            // A child (Claude's names), a root that also had the workspace family (opencode's).
            (
                "000000000001",
                r#"["mcp__flottille__fs_read","mcp__flottille__forge_read","mcp__flottille__skill_read","mcp__flottille__ticket_read","mcp__flottille__forge_write","mcp__flottille__workspace_remove","mcp__flottille__report"]"#,
            ),
            (
                "000000000002",
                r#"["flottille_forge_read","flottille_skill_read","flottille_forge_write","flottille_workspace_remove","flottille_agent_launch","flottille_project","flottille_workspace","flottille_report"]"#,
            ),
        ] {
            old.execute(
                "INSERT INTO agents (id, provider, role, project, workspace, folder, state, \
                 created_at, updated_at, instructions, tools) VALUES (?1, 'claude', 'lead', \
                 'app', NULL, '/work/app', 'idle', 1, 1, 'text', ?2)",
                params![id, tools],
            )
            .unwrap();
        }
        for (number, tool, arguments) in [
            (
                1,
                "forge_write",
                r#"{"action":"pr-merge-squash","repository":"api","waive":"ship it"}"#,
            ),
            (2, "forge_read", r#"{"workspace":"login"}"#),
            (3, "ticket_read", r##"{"ticket":"#12"}"##),
            (4, "workspace_remove", r#"{"workspace":"login"}"#),
            (5, "workspace_remove", r#"{}"#),
            (
                6,
                "forge_write",
                r#"{"action":"pr-create","repository":"api","title":"t"}"#,
            ),
            (
                7,
                "forge_write",
                r#"{"action":"pipeline-rerun","repository":"api"}"#,
            ),
        ] {
            old.execute(
                "INSERT INTO approval_requests (number, agent, tool, arguments, shown, reasons, \
                 sensitive, identity, held_by, forwards, state, created_at, kind) VALUES \
                 (?1, '000000000001', ?2, ?3, '{}', '[]', 0, 'x', 'user', '[]', 'pending', 1, \
                 'call')",
                params![number, tool, arguments],
            )
            .unwrap();
        }
        drop(old);

        let store = Store::open(&path).unwrap();

        let tools = |id: &str| store.agent(id).unwrap().unwrap().tools;
        assert_eq!(
            tools("000000000001"),
            [
                "mcp__flottille__fs_read",
                "mcp__flottille__forge",
                "mcp__flottille__skill_read",
                "mcp__flottille__tickets",
                "mcp__flottille__workspace",
                "mcp__flottille__report"
            ]
        );
        assert_eq!(
            tools("000000000002"),
            [
                "flottille_forge",
                "flottille_skill_read",
                "flottille_agent_launch",
                "flottille_project",
                "flottille_workspace",
                "flottille_report"
            ]
        );
        let request = |number: u64| {
            let request = store.request(number).unwrap().unwrap();
            (request.tool, request.arguments)
        };
        assert_eq!(
            request(1),
            (
                "forge".into(),
                json!({"action": "merge", "repository": "api", "waive": "ship it"})
            )
        );
        assert_eq!(
            request(2),
            (
                "forge".into(),
                json!({"action": "show", "workspace": "login"})
            )
        );
        assert_eq!(
            request(3),
            ("tickets".into(), json!({"action": "show", "ticket": "#12"}))
        );
        assert_eq!(
            request(4),
            (
                "workspace".into(),
                json!({"action": "remove", "name": "login"})
            )
        );
        assert_eq!(
            request(5),
            ("workspace".into(), json!({"action": "remove"}))
        );
        assert_eq!(request(6).1["action"], "create");
        // Named `rerun` since #2229: what the user allows runs the failed jobs again.
        assert_eq!(request(7).1["action"], "rerun");
    }

    #[test]
    fn a_task_the_user_ran_is_a_run_of_no_agent_listed_with_its_project() {
        let mut store = Store::open_in_memory().unwrap();
        let run = |id: &str, project: &str, at: u64| Run {
            id: id.into(),
            agent: None,
            name: Some("test".into()),
            line: "make test".into(),
            folder: "/p".into(),
            state: RunState::Running,
            exit_code: None,
            signal: None,
            started_at: at,
            ended_at: None,
            output: String::new(),
            dismissed: false,
            project: project.into(),
            ready: None,
            url: None,
            url_error: None,
            workspace: None,
            by_user: false,
        };
        for (id, project, at) in [("r1", "app", 5), ("r2", "app", 6), ("r3", "other", 7)] {
            store
                .create_run(&run(id, project, at), ("run.started", json!({})))
                .unwrap();
        }
        store
            .end_run(
                "r1",
                RunState::Exited,
                Some(0),
                None,
                "done\n",
                ("run.ended", json!({})),
            )
            .unwrap();
        let ids = |runs: Vec<Run>| runs.into_iter().map(|r| r.id).collect::<Vec<_>>();

        assert_eq!(
            ids(store.user_runs_of("app", 30, 100).unwrap()),
            ["r1", "r2"]
        );
        assert_eq!(ids(store.user_runs_of("other", 30, 100).unwrap()), ["r3"]);
        store
            .dismiss_run("r1", ("run.dismissed", json!({"run": "r1"})))
            .unwrap();
        assert_eq!(ids(store.user_runs_of("app", 30, 100).unwrap()), ["r2"]);
        assert!(store.agents_with_runs().unwrap().is_empty());

        // A task's runs: those running, and those ended since a time, newest first.
        let runs = store.task_runs("app", "test", 0, 5).unwrap();
        assert!(runs.iter().all(|r| r.output.is_empty()), "{runs:?}");
        // Dismissed from the list of commands, it ran all the same.
        assert_eq!(ids(runs), ["r2", "r1"]);
        // The limit is of the ended ones: a running run is always read.
        assert_eq!(
            ids(store.task_runs("app", "test", 0, 1).unwrap()),
            ["r2", "r1"]
        );
        assert_eq!(ids(store.task_runs("app", "test", 0, 0).unwrap()), ["r2"]);
        let later = now_ms() + 60_000;
        assert_eq!(
            ids(store.task_runs("app", "test", later, 5).unwrap()),
            ["r2"]
        );
        assert!(store.task_runs("app", "build", 0, 5).unwrap().is_empty());
        let going = store.running_task_runs("app").unwrap();
        assert_eq!(ids(going), ["r2"]);
    }

    #[test]
    fn the_runs_of_a_task_are_read_by_their_index_and_never_with_their_output() {
        let store = Store::open_in_memory().unwrap();
        assert!(!TASK_RUN_COLUMNS.contains("output"), "{TASK_RUN_COLUMNS}");
        let plan: Vec<String> = store
            .connection
            .prepare(
                "EXPLAIN QUERY PLAN SELECT id FROM runs WHERE project = 'app' AND name = 'test'",
            )
            .unwrap()
            .query_map([], |row| row.get(3))
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap();
        assert!(
            plan.iter().any(|step| step.contains("runs_by_task")),
            "{plan:?}"
        );
    }

    #[test]
    fn a_pending_procedure_request_is_refused_by_the_migration_and_its_agent_told() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("flottille.db");
        let old = Connection::open(&path).unwrap();
        let previous = MIGRATIONS
            .iter()
            .position(|m| m.contains("DROP TABLE procedure_runs"))
            .unwrap();
        for migration in &MIGRATIONS[..previous] {
            old.execute_batch(migration).unwrap();
        }
        old.pragma_update(None, "user_version", previous).unwrap();
        let agent = an_agent();
        old.execute_batch(&format!(
            "INSERT INTO agents (id, provider, role, project, folder, state, created_at, \
             updated_at, instructions, tools) VALUES ('{}', 'claude', 'lead', 'app', '/w', \
             'idle', 1, 1, 'i', '[]'); \
             INSERT INTO approval_requests (number, agent, tool, arguments, shown, reasons, \
             sensitive, identity, held_by, forwards, state, created_at, kind) VALUES \
             (1, '{0}', 'procedure', '{{\"action\":\"start\",\"name\":\"ship\"}}', '{{}}', \
             '[]', 0, 'x', 'user', '[]', 'pending', 1, 'action'), \
             (2, '{0}', 'procedure', '{{\"action\":\"start\",\"name\":\"old\"}}', '{{}}', \
             '[]', 0, 'y', 'user', '[]', 'denied', 1, 'action'), \
             (3, '{0}', 'fs_write', '{{}}', '{{}}', '[]', 0, 'z', 'user', '[]', 'pending', 1, \
             'action');",
            agent.id
        ))
        .unwrap();
        drop(old);

        let store = Store::open(&path).unwrap();

        let refused = store.request(1).unwrap().unwrap();
        assert_eq!(refused.state, RequestState::Denied);
        assert_eq!(
            store.request(2).unwrap().unwrap().state,
            RequestState::Denied
        );
        assert_eq!(
            store.request(3).unwrap().unwrap().state,
            RequestState::Pending
        );
        assert_eq!(
            store
                .pending_requests(approval::USER)
                .unwrap()
                .iter()
                .map(|request| request.number)
                .collect::<Vec<_>>(),
            [3]
        );
        let told = store.deliveries(&agent.id, "queued").unwrap();
        assert_eq!(told.len(), 1, "{told:?}");
        assert_eq!(told[0].id, "approval-1");
        assert_eq!(told[0].kind, "approval");
        assert_eq!(
            told[0].body,
            "Request #1 (procedure) was refused: procedures were replaced by commands; start it \
             again with /ship."
        );
    }

    #[test]
    fn a_provider_s_models_are_kept_with_its_version_and_replaced_whole() {
        let store = Store::open_in_memory().unwrap();
        assert_eq!(store.provider_models("claude").unwrap(), None);

        let models = json!([{"id": "small", "efforts": ["low"]}]);
        store
            .set_provider_models("claude", Some("2.1.295"), &models)
            .unwrap();
        store
            .set_provider_models("opencode", None, &json!([]))
            .unwrap();

        assert_eq!(
            store.provider_models("claude").unwrap(),
            Some((Some("2.1.295".into()), models))
        );
        store
            .set_provider_models("claude", Some("2.1.300"), &json!([]))
            .unwrap();
        assert_eq!(
            store.provider_models("claude").unwrap(),
            Some((Some("2.1.300".into()), json!([])))
        );
        assert_eq!(
            store.provider_models("opencode").unwrap(),
            Some((None, json!([])))
        );
    }

    #[test]
    fn a_store_of_the_agents_schema_keeps_them_and_gains_the_runs() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("flottille.db");
        let old = Connection::open(&path).unwrap();
        for migration in &MIGRATIONS[..3] {
            old.execute_batch(migration).unwrap();
        }
        old.pragma_update(None, "user_version", 3).unwrap();
        drop(old);
        insert_old_agent(&path);

        let store = Store::open(&path).unwrap();

        assert_eq!(store.schema_version().unwrap(), MIGRATIONS.len());
        assert_eq!(store.agents().unwrap().len(), 1);
        assert!(store.running_runs().unwrap().is_empty());
    }

    #[test]
    fn a_store_of_the_runs_schema_keeps_them_and_gains_the_requests() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("flottille.db");
        let old = Connection::open(&path).unwrap();
        for migration in &MIGRATIONS[..4] {
            old.execute_batch(migration).unwrap();
        }
        old.pragma_update(None, "user_version", 4).unwrap();
        drop(old);
        insert_old_agent(&path);

        let store = Store::open(&path).unwrap();

        assert_eq!(store.schema_version().unwrap(), MIGRATIONS.len());
        assert_eq!(store.agents().unwrap().len(), 1);
        assert!(store.pending_requests(approval::USER).unwrap().is_empty());
    }

    #[test]
    fn a_store_of_the_requests_schema_keeps_its_agents_and_deliveries_and_gains_the_tree() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("flottille.db");
        let old = Connection::open(&path).unwrap();
        for migration in &MIGRATIONS[..5] {
            old.execute_batch(migration).unwrap();
        }
        old.pragma_update(None, "user_version", 5).unwrap();
        drop(old);
        insert_old_agent(&path);
        Connection::open(&path)
            .unwrap()
            .execute(
                "INSERT INTO deliveries (id, agent, kind, body, state, created_at) \
                 VALUES ('approval-1', '0123456789ab', 'approval', 'done', 'queued', 1)",
                [],
            )
            .unwrap();

        let store = Store::open(&path).unwrap();

        assert_eq!(store.schema_version().unwrap(), MIGRATIONS.len());
        let agent = store.agent("0123456789ab").unwrap().unwrap();
        assert_eq!((agent.parent, agent.depth, agent.epoch), (None, 0, 0));
        let delivery = store.delivery("approval-1").unwrap().unwrap();
        assert_eq!(delivery.urgency, approval::BETWEEN_TURNS);
        assert_eq!(delivery.state, "queued");
    }

    fn a_delivery(id: &str, kind: &str) -> Delivery {
        Delivery {
            id: id.into(),
            agent: "0123456789ab".into(),
            kind: kind.into(),
            body: "body".into(),
            urgency: approval::BETWEEN_TURNS.into(),
            state: "queued".into(),
            created_at: 0,
            sent_at: None,
            images: Vec::new(),
            typed: None,
            commands: Vec::new(),
            quotes: Vec::new(),
            seen: Seen::Unknown,
            came: Vec::new(),
        }
    }

    #[test]
    fn a_message_keeps_what_the_user_typed_and_the_commands_it_used() {
        let mut store = Store::open_in_memory().unwrap();
        store
            .create_agent(&an_agent(), ("agent.created", json!({})))
            .unwrap();
        let mut said = a_delivery("d1", "user");
        said.typed = Some("test /ship then /deploy".into());
        said.commands = vec!["ship".into(), "deploy".into()];
        store.deliver(&said).unwrap().unwrap();
        store.deliver(&a_delivery("d2", "user")).unwrap().unwrap();

        let read = store.delivery("d1").unwrap().unwrap();
        assert_eq!(read.typed.as_deref(), Some("test /ship then /deploy"));
        assert_eq!(read.commands, ["ship", "deploy"]);
        let plain = store.delivery("d2").unwrap().unwrap();
        assert_eq!((plain.typed, plain.commands), (None, Vec::<String>::new()));
    }

    fn a_quote(text: &str, answer: &str, seq: Option<u64>) -> crate::quote::Quote {
        crate::quote::Quote {
            text: text.into(),
            answer: answer.into(),
            from: seq.map(|seq| crate::quote::Source {
                agent: "0123456789ab".into(),
                seq,
            }),
        }
    }

    #[test]
    fn a_message_keeps_its_quotes_and_where_each_was_written() {
        let mut store = Store::open_in_memory().unwrap();
        store
            .create_agent(&an_agent(), ("agent.created", json!({})))
            .unwrap();
        let mut said = a_delivery("d1", "user");
        said.body = "> q1\n\na1\n\ntext".into();
        said.typed = Some("text".into());
        said.quotes = vec![a_quote("q1", "a1", Some(7)), a_quote("q2", "", None)];
        store.deliver(&said).unwrap().unwrap();
        store.deliver(&a_delivery("d2", "user")).unwrap().unwrap();

        let read = store.delivery("d1").unwrap().unwrap();
        assert_eq!(read.quotes, said.quotes);
        assert_eq!(read.typed.as_deref(), Some("text"));
        assert!(store.delivery("d2").unwrap().unwrap().quotes.is_empty());
    }

    #[test]
    fn a_message_and_a_draft_stored_before_quotes_have_none() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("flottille.db");
        let old = Connection::open(&path).unwrap();
        let previous = MIGRATIONS
            .iter()
            .position(|m| m.contains("ADD COLUMN quotes"))
            .unwrap();
        for migration in &MIGRATIONS[..previous] {
            old.execute_batch(migration).unwrap();
        }
        old.pragma_update(None, "user_version", previous).unwrap();
        old.execute_batch(
            "INSERT INTO agents (id, provider, role, project, folder, state, created_at, \
             updated_at, instructions, tools) VALUES ('a', 'claude', 'lead', 'app', '/w', \
             'idle', 1, 1, 'i', '[]'); \
             INSERT INTO deliveries (id, agent, kind, body, state, created_at) VALUES \
             ('d1', 'a', 'user', 'plain words', 'sent', 1); \
             INSERT INTO drafts (key, text, pictures, updated_at) VALUES \
             ('session:a', 'half a thought', '[]', 1);",
        )
        .unwrap();
        drop(old);

        let store = Store::open(&path).unwrap();

        assert!(store.delivery("d1").unwrap().unwrap().quotes.is_empty());
        let draft = store.draft("session:a").unwrap().unwrap();
        assert_eq!(
            (draft.text.as_str(), draft.quotes.len()),
            ("half a thought", 0)
        );
    }

    #[test]
    fn a_draft_keeps_its_quotes_and_one_of_quotes_alone_is_kept() {
        let mut store = Store::open_in_memory().unwrap();
        let quotes = vec![a_quote("q1", "a1", Some(7)), a_quote("q2", "", None)];
        store
            .set_draft("session:a", "text", None, Some(quotes.as_slice()))
            .unwrap();
        let read = store.draft("session:a").unwrap().unwrap();
        assert_eq!((read.text.as_str(), &read.quotes), ("text", &quotes));
        // Left out, the quotes it has stay, as its pictures do.
        store.set_draft("session:a", "more", None, None).unwrap();
        assert_eq!(store.draft("session:a").unwrap().unwrap().quotes, quotes);
        // No word, but quotes: still a draft.
        let (kept, _) = store
            .set_draft("session:a", "", None, Some(&quotes[..1]))
            .unwrap();
        assert!(kept);
        assert_eq!(store.draft("session:a").unwrap().unwrap().quotes.len(), 1);
        let (kept, _) = store.set_draft("session:a", "", None, Some(&[])).unwrap();
        assert!(!kept, "nothing left: forgotten");
        assert!(store.draft("session:a").unwrap().is_none());
    }

    #[test]
    fn an_old_command_message_reads_with_its_text_and_the_command_its_header_names() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("flottille.db");
        let old = Connection::open(&path).unwrap();
        let previous = MIGRATIONS
            .iter()
            .position(|m| m.contains("ADD COLUMN typed"))
            .unwrap();
        for migration in &MIGRATIONS[..previous] {
            old.execute_batch(migration).unwrap();
        }
        old.pragma_update(None, "user_version", previous).unwrap();
        old.execute_batch(
            "INSERT INTO agents (id, provider, role, project, folder, state, created_at, \
             updated_at, instructions, tools) VALUES ('a', 'claude', 'lead', 'app', '/w', \
             'idle', 1, 1, 'i', '[]'); \
             INSERT INTO deliveries (id, agent, kind, body, state, created_at) VALUES \
             ('d1', 'a', 'user', 'The command open-prs of project app: Open them\n\n---\n\nDo it.', \
              'sent', 1), \
             ('d2', 'a', 'user', 'The command is broken, look', 'sent', 2), \
             ('d3', 'a', 'user', 'plain words', 'sent', 3), \
             ('d4', 'a', 'child-report', 'The command deploy of project app: hi', 'sent', 4), \
             ('d5', 'a', 'user', 'THE COMMAND deploy OF PROJECT app: hi', 'sent', 5), \
             ('d6', 'a', 'parent', 'The command deploy of project app: hi', 'sent', 6);",
        )
        .unwrap();
        drop(old);

        let store = Store::open(&path).unwrap();

        let d1 = store.delivery("d1").unwrap().unwrap();
        assert!(d1.body.ends_with("Do it."), "its text as the agent got it");
        assert_eq!((d1.typed, d1.commands), (None, vec!["open-prs".to_owned()]));
        let d6 = store.delivery("d6").unwrap().unwrap();
        assert_eq!(d6.commands, ["deploy"], "a parent's message is one too");
        for id in ["d2", "d3", "d4", "d5"] {
            let plain = store.delivery(id).unwrap().unwrap();
            assert_eq!(
                (plain.typed, plain.commands),
                (None, Vec::<String>::new()),
                "{id}"
            );
        }
    }

    #[test]
    fn wakes_end_as_they_are_told_and_not_when_their_agent_failed() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = Store::open(&dir.path().join("flottille.db")).unwrap();
        store
            .create_agent(&an_agent(), ("agent.created", json!({})))
            .unwrap();
        let agent = "0123456789ab";
        let wake = |id: &str| Subscription {
            id: id.into(),
            agent: agent.into(),
            source: "timer".into(),
            target: json!({"why": id}),
            events: vec!["wake".into()],
            from: "anyone".into(),
            seen: json!({}),
            created_at: 1,
            expires_at: 2,
        };
        let told = |id: &str| a_delivery(id, "subscription");
        for id in ["w1", "w2", "w3"] {
            store.subscribe(&wake(id)).unwrap();
        }

        let events = store
            .deliver_wakes(&["w1".into(), "w2".into()], &told("wake-due-w1"))
            .unwrap()
            .unwrap();
        let names: Vec<&str> = events.iter().map(|event| event.name.as_str()).collect();
        assert_eq!(
            names,
            [
                "delivery.queued",
                "subscription.ended",
                "subscription.ended"
            ]
        );
        assert_eq!(store.subscriptions().unwrap(), [wake("w3")]);

        // It failed before it read them: what was told waits, and what is due stays due.
        store.deliver(&told("report-1")).unwrap();
        let gone = store.supersede(agent, Some("wake-")).unwrap().unwrap();
        assert_eq!(gone.data["deliveries"], json!(["report-1"]));
        assert_eq!(store.deliveries(agent, "queued").unwrap().len(), 1);
        let failed = AgentChange {
            state: Some(AgentState::Failed),
            ..AgentChange::default()
        };
        store.change_agent(agent, failed, None).unwrap();
        assert!(
            store
                .deliver_wakes(&["w3".into()], &told("wake-due-w3"))
                .unwrap()
                .is_none()
        );
        assert_eq!(store.subscriptions().unwrap(), [wake("w3")]);
    }

    #[test]
    fn a_subscription_is_kept_across_a_reopening_and_replaces_the_agent_s_own_on_its_target() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("flottille.db");
        let mut store = Store::open(&path).unwrap();
        store
            .create_agent(&an_agent(), ("agent.created", json!({})))
            .unwrap();
        let subscription = |id: &str, events: &[&str]| Subscription {
            id: id.into(),
            agent: "0123456789ab".into(),
            source: "forge".into(),
            target: json!({"project": "app", "workspace": "login", "repository": "api"}),
            events: events.iter().map(|e| e.to_string()).collect(),
            from: "anyone".into(),
            seen: json!({"state": "open"}),
            created_at: 1,
            expires_at: 2,
        };
        store.subscribe(&subscription("s1", &["checks"])).unwrap();
        store
            .subscribe(&subscription("s2", &["checks", "review"]))
            .unwrap();
        drop(store);

        let store = Store::open(&path).unwrap();
        let kept = store.subscriptions().unwrap();
        assert_eq!(kept, [subscription("s2", &["checks", "review"])]);
        assert!(store.unsubscribe("s2").unwrap());
        assert!(!store.unsubscribe("s2").unwrap());
        assert!(store.subscriptions().unwrap().is_empty());
    }

    #[test]
    fn a_waiting_message_is_withdrawn_once_and_one_taken_first_cannot_be() {
        let mut store = Store::open_in_memory().unwrap();
        store
            .create_agent(&an_agent(), ("agent.created", json!({})))
            .unwrap();
        let agent = "0123456789ab";
        store.deliver(&a_delivery("d1", "user")).unwrap();
        store.deliver(&a_delivery("d2", "user")).unwrap();
        store.deliver(&a_delivery("d3", "child-report")).unwrap();

        let (taken, event) = store.withdraw(agent, "d1").unwrap();
        assert_eq!(taken.unwrap().id, "d1");
        let event = event.unwrap();
        assert_eq!(event.name, "delivery.withdrawn");
        assert_eq!(event.data["deliveries"], json!(["d1"]));
        assert_eq!(store.delivery("d1").unwrap().unwrap().state, "withdrawn");
        assert!(store.withdraw(agent, "d1").unwrap().0.is_none(), "twice");
        // What the user did not write is not theirs to take back.
        assert!(store.withdraw(agent, "d3").unwrap().0.is_none());
        assert_eq!(store.delivery("d3").unwrap().unwrap().state, "queued");

        // The agent took d2 first: nothing is withdrawn, and the delivery is as it was.
        store
            .move_deliveries(agent, &["d2".into()], "queued", "sending", "prompt")
            .unwrap();
        let (taken, event) = store.withdraw(agent, "d2").unwrap();
        assert!(taken.is_none() && event.is_none());
        assert_eq!(store.delivery("d2").unwrap().unwrap().state, "sending");
    }

    #[test]
    fn a_waiting_message_is_redirected_only_while_it_waits() {
        let mut store = Store::open_in_memory().unwrap();
        store
            .create_agent(&an_agent(), ("agent.created", json!({})))
            .unwrap();
        let agent = "0123456789ab";
        store.deliver(&a_delivery("d1", "user")).unwrap();
        store.deliver(&a_delivery("d2", "child-report")).unwrap();

        assert!(store.redirect(agent, "d1").unwrap());
        assert_eq!(
            store.delivery("d1").unwrap().unwrap().urgency,
            approval::REDIRECT
        );
        assert!(!store.redirect(agent, "d2").unwrap(), "not the user's");
        store
            .move_deliveries(agent, &["d1".into()], "queued", "sending", "prompt")
            .unwrap();
        assert!(!store.redirect(agent, "d1").unwrap(), "taken already");
    }

    #[test]
    fn a_delivery_is_stored_once_sent_given_back_and_superseded() {
        let mut store = Store::open_in_memory().unwrap();
        store
            .create_agent(&an_agent(), ("agent.created", json!({})))
            .unwrap();
        let agent = "0123456789ab";

        let event = store.deliver(&a_delivery("d1", "user")).unwrap().unwrap();
        assert_eq!(event.name, "delivery.queued");
        assert!(store.deliver(&a_delivery("d1", "user")).unwrap().is_none());
        store.deliver(&a_delivery("d2", "brief")).unwrap();
        let queued: Vec<String> = store
            .deliveries(agent, "queued")
            .unwrap()
            .into_iter()
            .map(|d| d.id)
            .collect();
        assert_eq!(queued, ["d1", "d2"]);

        let (moved, event) = store
            .move_deliveries(agent, &queued, "queued", "sending", "prompt")
            .unwrap();
        assert_eq!(moved, ["d1", "d2"]);
        assert_eq!(event.unwrap().name, "delivery.sent");
        // Taken already: moving them again does nothing.
        let (moved, event) = store
            .move_deliveries(agent, &queued, "queued", "sending", "prompt")
            .unwrap();
        assert!(moved.is_empty() && event.is_none());

        assert_eq!(
            store.give_back(agent).unwrap().unwrap().name,
            "delivery.given_back"
        );
        assert_eq!(store.deliveries(agent, "queued").unwrap().len(), 2);
        store
            .move_deliveries(agent, &["d1".into()], "queued", "sending", "prompt")
            .unwrap();
        store.deliveries_taken(agent).unwrap();
        assert_eq!(store.delivery("d1").unwrap().unwrap().state, "sent");

        assert_eq!(
            store.supersede(agent, None).unwrap().unwrap().data["deliveries"],
            json!(["d2"])
        );
        assert!(store.supersede(agent, None).unwrap().is_none());
        assert_eq!(store.last_deliveries(agent, 1).unwrap()[0].id, "d2");
    }

    #[test]
    fn the_user_s_last_messages_are_found_past_any_number_of_other_deliveries() {
        let mut store = Store::open_in_memory().unwrap();
        store
            .create_agent(&an_agent(), ("agent.created", json!({})))
            .unwrap();
        let agent = "0123456789ab";
        for id in ["u1", "u2", "u3"] {
            store.deliver(&a_delivery(id, "user")).unwrap();
        }
        for n in 0..40 {
            store
                .deliver(&a_delivery(&format!("r{n}"), "child-report"))
                .unwrap();
        }

        let ids: Vec<String> = store
            .last_deliveries_of(agent, "user", 2)
            .unwrap()
            .into_iter()
            .map(|delivery| delivery.id)
            .collect();
        assert_eq!(ids, ["u3", "u2"]);
    }

    #[test]
    fn a_fresh_brief_supersedes_the_ones_not_sent_and_an_ended_agent_is_delivered_nothing() {
        let mut store = Store::open_in_memory().unwrap();
        store
            .create_agent(&an_agent(), ("agent.created", json!({})))
            .unwrap();
        let agent = "0123456789ab";
        for id in ["brief-a-0", "resume-a-0", "child-1", "brief-a-1"] {
            store.deliver(&a_delivery(id, "brief")).unwrap();
        }
        store
            .move_deliveries(agent, &["brief-a-0".into()], "queued", "sending", "prompt")
            .unwrap();
        store
            .move_deliveries(agent, &["brief-a-1".into()], "queued", "sent", "prompt")
            .unwrap();

        let event = store
            .supersede_like(agent, &["brief-a-", "resume-a-"])
            .unwrap();

        assert_eq!(
            event.unwrap().data["deliveries"],
            json!(["brief-a-0", "resume-a-0"])
        );
        let queued: Vec<String> = store
            .deliveries(agent, "queued")
            .unwrap()
            .into_iter()
            .map(|d| d.id)
            .collect();
        assert_eq!(queued, ["child-1"]);
        assert_eq!(store.delivery("brief-a-1").unwrap().unwrap().state, "sent");

        store
            .change_agent(
                agent,
                AgentChange {
                    state: Some(AgentState::Ended),
                    ..AgentChange::default()
                },
                None,
            )
            .unwrap();
        assert!(
            store
                .deliver(&a_delivery("late", "child-report"))
                .unwrap()
                .is_none()
        );
        assert!(store.delivery("late").unwrap().is_none());
    }

    fn renewal<'a>(agent: &'a str, reason: &'a str) -> Renewal<'a> {
        Renewal {
            agent,
            reason,
            ..Renewal::default()
        }
    }

    /// Stopped while its change was prepared, it keeps the session it had (#2573).
    #[test]
    fn a_change_of_an_agent_that_ended_keeps_nothing_to_go_back_to() {
        let mut store = Store::open_in_memory().unwrap();
        let mut agent = an_agent();
        agent.native_id = Some("session-1".into());
        store
            .create_agent(&agent, ("agent.created", json!({})))
            .unwrap();
        let next = Next {
            provider: None,
            account: "work".into(),
        };
        store.ask_next(&agent.id, &next).unwrap();
        let ended = AgentChange {
            state: Some(AgentState::Ended),
            ..AgentChange::default()
        };
        store.change_agent(&agent.id, ended, None).unwrap();
        let to = Move {
            next: &next,
            chosen: Choices::default(),
            tools: Vec::new(),
            said: None,
            back: None,
        };
        let (kept, _) = store
            .renew_agent(&Renewal {
                to: Some(&to),
                ..renewal(&agent.id, "its account was changed")
            })
            .unwrap();
        assert_eq!(kept.native_id.as_deref(), Some("session-1"));
        assert_eq!(store.former(&agent.id).unwrap(), None);
    }

    /// However many places did not start, it says that it is back on the one it had (#2573).
    #[test]
    fn a_session_that_ends_after_two_places_did_not_start_says_where_it_is_back() {
        let mut store = Store::open_in_memory().unwrap();
        let mut agent = an_agent();
        agent.native_id = Some("session-1".into());
        store
            .create_agent(&agent, ("agent.created", json!({})))
            .unwrap();
        let on = |title: &str| Some(json!({"agent": agent.id, "on": title}));
        for (provider, title, was) in [
            ("opencode", "OpenCode", "Claude"),
            ("codex", "Codex", "OpenCode"),
        ] {
            let next = Next {
                provider: Some(provider.into()),
                account: String::new(),
            };
            store.ask_next(&agent.id, &next).unwrap();
            let to = Move {
                next: &next,
                chosen: Choices::default(),
                tools: Vec::new(),
                said: on(title),
                back: on(was),
            };
            store
                .renew_agent(&Renewal {
                    to: Some(&to),
                    ..renewal(&agent.id, "its provider was changed")
                })
                .unwrap();
        }
        assert!(store.beside().is_empty());

        let ended = AgentChange {
            state: Some(AgentState::Ended),
            ..AgentChange::default()
        };
        let (back, _) = store.change_agent(&agent.id, ended, None).unwrap();

        assert_eq!(back.native_id.as_deref(), Some("session-1"));
        let said: Vec<Value> = store.beside().into_iter().map(|event| event.data).collect();
        assert_eq!(
            said,
            [json!({"agent": agent.id, "on": "Claude", "from": "Codex"})]
        );
        assert!(store.beside().is_empty());
    }

    /// A daemon killed at any point leaves the old account that waits, or the new one with what
    /// waited (#2574).
    #[test]
    fn a_change_of_account_is_one_write() {
        let mut store = Store::open_in_memory().unwrap();
        let mut agent = an_agent();
        agent.native_id = Some("session-1".into());
        store
            .create_agent(&agent, ("agent.created", json!({})))
            .unwrap();
        store
            .change_quota_wait(&agent.id, "", |_| {
                Some(QuotaWait {
                    agent: agent.id.clone(),
                    reset_at: None,
                    resume: None,
                    limited_at: 1,
                    stopped: true,
                    going: false,
                    tries: 0,
                    again_at: None,
                    held: None,
                })
            })
            .unwrap();
        store
            .deliver(&a_delivery("child-1", "child-report"))
            .unwrap();
        let on = |account: &str| Next {
            provider: None,
            account: account.into(),
        };
        let to = |next| Move {
            next,
            chosen: Choices::default(),
            tools: Vec::new(),
            said: None,
            back: None,
        };
        let (work, home) = (on("work"), on("home"));
        let (to_work, to_home) = (to(&work), to(&home));
        assert!(store.ask_next(&agent.id, &work).unwrap());
        let given = [a_delivery("resume-1", "resume")];
        let change = Renewal {
            to: Some(&to_work),
            given: &given,
            ..renewal(&agent.id, "its account was changed")
        };

        // Stopped before the end of the write: nothing of it is there.
        store
            .connection
            .execute_batch(
                "CREATE TEMP TRIGGER killed BEFORE INSERT ON deliveries \
                 BEGIN SELECT RAISE(ABORT, 'killed'); END",
            )
            .unwrap();
        store.renew_agent(&change).unwrap_err();
        let left = store.agent(&agent.id).unwrap().unwrap();
        assert_eq!((left.epoch, left.account), (0, agent.account.clone()));
        assert_eq!(left.native_id, agent.native_id);
        assert!(store.quota_wait(&agent.id).unwrap().unwrap().waits());
        assert_eq!(store.next(&agent.id).unwrap().as_ref(), Some(&work));

        store
            .connection
            .execute_batch("DROP TRIGGER killed")
            .unwrap();
        let (moved, _) = store.renew_agent(&change).unwrap();
        assert_eq!((moved.epoch, moved.account.as_deref()), (1, Some("work")));
        assert_eq!(store.quota_wait(&agent.id).unwrap(), None);
        assert_eq!(store.next(&agent.id).unwrap(), None);
        let queued = store.deliveries(&agent.id, "queued").unwrap();
        let ids: Vec<&str> = queued.iter().map(|d| d.id.as_str()).collect();
        assert_eq!(ids, ["child-1", "resume-1"]);
        // Asked for the account it is on, nothing is to change; nor is one no longer asked taken.
        assert!(!store.ask_next(&agent.id, &work).unwrap());
        let late = Renewal {
            to: Some(&to_home),
            ..change
        };
        store
            .move_deliveries(
                &agent.id,
                &["child-1".into()],
                "queued",
                "sending",
                "prompt",
            )
            .unwrap();
        let (kept, events) = store.renew_agent(&late).unwrap();
        assert_eq!((kept.epoch, kept.account.as_deref()), (1, Some("work")));
        // What was taken for the session not made waits again.
        let names: Vec<&str> = events.iter().map(|event| event.name.as_str()).collect();
        assert_eq!(names, ["delivery.given_back"]);
        assert_eq!(store.delivery("child-1").unwrap().unwrap().state, "queued");

        // With another provider, nothing of the session it had is left in its record.
        let codex = Next {
            provider: Some("codex".into()),
            account: String::new(),
        };
        let to_codex = Move {
            next: &codex,
            chosen: Choices {
                model: Some("large".into()),
                ..Choices::default()
            },
            tools: vec!["run".into()],
            said: Some(json!({"agent": agent.id, "provider": "codex"})),
            back: None,
        };
        assert!(store.ask_next(&agent.id, &codex).unwrap());
        let (moved, events) = store
            .renew_agent(&Renewal {
                to: Some(&to_codex),
                ..renewal(&agent.id, "its provider was changed")
            })
            .unwrap();
        assert_eq!(moved.provider, "codex");
        assert_eq!(moved.chosen, to_codex.chosen);
        assert_eq!((moved.taken, moved.pending), Default::default());
        assert_eq!(moved.tools, ["run"]);
        assert_eq!(moved.account.as_deref(), Some("work"), "its children's");
        assert_eq!(events.last().unwrap().name, "agent.account_changed");
        // Back to where it is, which has no account to name.
        assert!(store.ask_next(&agent.id, &on("")).is_ok_and(|asked| !asked));

        // An account of that provider's is no other's: the names may be the same.
        let there = on("work");
        assert!(store.ask_next(&agent.id, &there).unwrap());
        let (moved, _) = store
            .renew_agent(&Renewal {
                to: Some(&to(&there)),
                ..renewal(&agent.id, "its account was changed")
            })
            .unwrap();
        assert_eq!(moved.account_on("codex"), Some("work"));
        assert_eq!(moved.account_on("claude"), Some("work"));
        assert!(store.ask_next(&agent.id, &on("Default")).unwrap());
        let first = on("Default");
        store.take_next(&agent.id, &to(&first)).unwrap();
        let now = store.agent(&agent.id).unwrap().unwrap();
        assert_eq!(now.account_on("codex"), None, "the first one");
        assert_eq!(now.account_on("claude"), Some("work"));
    }

    /// What a build from before Codex had accounts kept of it is the first one's.
    #[test]
    fn a_limit_kept_with_no_account_is_the_first_one_s() {
        let mut store = Store::open_in_memory().unwrap();
        let limit = QuotaLimit {
            provider: "codex".into(),
            account: String::new(),
            model: String::new(),
            reset_at: Some(5),
            since: 1,
            seq: 1,
            windows: json!([]),
            tries: 0,
            try_at: None,
            over_at: None,
            passed_at: None,
        };
        let kept = limit.clone();
        store
            .change_quota_limit(("codex", "", ""), json!({}), "", |_| Some(kept))
            .unwrap();
        for _ in 0..2 {
            store.name_first_account("codex", "Default").unwrap();
            let limits = store.quota_limits().unwrap();
            assert_eq!(limits.len(), 1);
            assert_eq!(limits[0].account, "Default");
            assert_eq!(limits[0].reset_at, Some(5));
        }
    }

    #[test]
    fn a_replacement_bumps_the_epoch_forgets_the_session_and_is_counted() {
        let mut store = Store::open_in_memory().unwrap();
        let mut agent = an_agent();
        agent.native_id = Some("session-1".into());
        store
            .create_agent(&agent, ("agent.created", json!({})))
            .unwrap();

        let counted = renewal(&agent.id, "its agent stopped");
        let (replaced, events) = store
            .renew_agent(&Renewal {
                counted: true,
                ..counted
            })
            .unwrap();
        store
            .renew_agent(&renewal(&agent.id, "Flottille restarted"))
            .unwrap();

        assert_eq!(replaced.epoch, 1);
        assert_eq!(replaced.native_id, None);
        assert_eq!(replaced.state, AgentState::Starting);
        assert_eq!(events[0].data["epoch"], 1);
        assert_eq!(store.replacements_since(&agent.id, 0).unwrap(), 1);
        assert_eq!(
            store.replacements_since(&agent.id, now_ms() + 1).unwrap(),
            0
        );
    }

    #[test]
    fn a_replacement_that_keeps_questions_leaves_them_open() {
        let mut store = Store::open_in_memory().unwrap();
        let agent = an_agent();
        store
            .create_agent(&agent, ("agent.created", json!({})))
            .unwrap();
        let (_, closing) = store
            .renew_agent(&renewal(&agent.id, "its agent stopped"))
            .unwrap();
        store
            .change_agent(
                &agent.id,
                AgentChange {
                    waiting_on_answer: Some(true),
                    ..AgentChange::default()
                },
                None,
            )
            .unwrap();

        let (kept, events) = store
            .renew_agent(&Renewal {
                keeps_questions: true,
                ..renewal(&agent.id, "its conversation was compacted")
            })
            .unwrap();

        assert!(kept.waiting_on_answer);
        assert_eq!(events[0].data["questions_kept"], true);
        assert_eq!(
            store.questions_closed_at(&agent.id).unwrap(),
            closing[0].seq
        );
    }

    #[test]
    fn children_are_read_by_parent_and_the_live_ones_counted_per_project() {
        let mut store = Store::open_in_memory().unwrap();
        let lead = an_agent();
        store
            .create_agent(&lead, ("agent.created", json!({})))
            .unwrap();
        for (id, state) in [
            ("child000001", AgentState::Working),
            ("child000002", AgentState::Ended),
        ] {
            let child = Agent {
                id: id.into(),
                parent: Some(lead.id.clone()),
                depth: 1,
                state,
                ..an_agent()
            };
            store
                .create_agent(&child, ("agent.created", json!({})))
                .unwrap();
        }

        let children = store.children(&lead.id).unwrap();

        assert_eq!(children.len(), 2);
        assert_eq!(children[0].parent.as_deref(), Some(lead.id.as_str()));
        assert_eq!(store.live_children("app").unwrap(), 1);
        assert_eq!(store.live_children("other").unwrap(), 0);
    }

    fn a_request(key: Option<&str>) -> Request {
        Request {
            number: 0,
            agent: an_agent().id,
            call_key: key.map(str::to_owned),
            tool: "fs_read".into(),
            arguments: json!({"path": ".env"}),
            shown: json!({"path": ".env"}),
            reasons: vec![".env is a sensitive place (.env)".into()],
            base: true,
            kind: approval::Kind::Call,
            says: Vec::new(),
            judgement: None,
            held_by: approval::USER.into(),
            forwards: Vec::new(),
            state: RequestState::Denied,
            decision: Some(Decision::Once),
            created_at: 0,
            decided_at: None,
            place: None,
            digest: None,
            does: None,
            deed: None,
        }
    }

    #[test]
    fn a_request_asked_again_waits_with_its_new_card_and_rings_again() {
        let mut store = Store::open_in_memory().unwrap();
        store
            .create_agent(&an_agent(), ("agent.created", json!({})))
            .unwrap();
        let (asked, _) = store.ask(&a_request(None)).unwrap();
        assert_eq!(store.ask_again(&asked).unwrap(), None, "not allowed yet");
        let source = format!("request:{}", asked.number);
        let first = noted(&store, &source, 10, &asked.agent, "request");
        let (allowed, _) = store
            .decide(asked.number, Decision::Once, approval::USER)
            .unwrap()
            .unwrap();

        let now = Request {
            says: vec!["Edit it".into()],
            does: Some(vec!["Edit it".into()]),
            deed: Some(json!({"code": "change_file"})),
            digest: Some("d2".into()),
            ..allowed.clone()
        };
        let event = store.ask_again(&now).unwrap().unwrap();

        assert_eq!(event.name, "approval.requested");
        assert_eq!(event.data["number"], asked.number);
        assert_eq!(event.data["state"], "pending");
        let read = store.request(asked.number).unwrap().unwrap();
        assert_eq!(
            read,
            Request {
                state: RequestState::Pending,
                decision: None,
                decided_at: None,
                ..now
            }
        );
        assert_ne!(read.words(), asked.words());
        // Its first notification is answered; another may be made of it.
        assert!(noted(&store, &source, 20, &asked.agent, "request") > first);

        // Once its agent was answered, it is asked no more.
        let (allowed, _) = store
            .decide(asked.number, Decision::Once, approval::USER)
            .unwrap()
            .unwrap();
        store.settle(&allowed, "done", "Done.", &[]).unwrap();
        assert_eq!(store.ask_again(&allowed).unwrap(), None);
    }

    /// A request for a launch in a new workspace, its brief holding `s3same`.
    fn a_launch_asked(key: &str) -> Request {
        let call = json!({"brief": "Sign with s3same.", "kind": "led", "title": "Export",
            "new_workspace": "export"});
        Request {
            tool: "agent_launch".into(),
            arguments: call.clone(),
            shown: call,
            reasons: vec!["it creates a workspace".into()],
            kind: approval::Kind::Action,
            says: vec![
                "Create the workspace export".into(),
                "Its first message: Sign with s3same.".into(),
            ],
            ..a_request(Some(key))
        }
    }

    #[test]
    fn the_events_of_a_request_for_a_launch_leave_its_brief_out_and_say_so() {
        let mut store = Store::open_in_memory().unwrap();
        store
            .create_agent(&an_agent(), ("agent.created", json!({})))
            .unwrap();
        let (asked, first) = store.ask(&a_launch_asked("toolu_01")).unwrap();
        let (allowed, _) = store
            .decide(asked.number, Decision::Once, approval::USER)
            .unwrap()
            .unwrap();
        let again = store.ask_again(&allowed).unwrap();

        for event in [first.unwrap(), again.unwrap()] {
            assert_eq!(event.name, "approval.requested");
            assert_eq!(event.data["call"]["brief"], "‹+17 chars›");
            assert_eq!(event.data["call"]["title"], "Export");
            assert_eq!(
                event.data["says"],
                json!([
                    "Create the workspace export",
                    "Its first message: ‹+17 chars›"
                ])
            );
            // A client offers the rest by it, and answers the words of the request itself.
            assert_eq!(event.data["cut"], json!({"chars": 17, "items": 0}));
            assert_eq!(event.data["words"], asked.words());
        }
        let read = store.request(asked.number).unwrap().unwrap();
        assert_eq!(read.to_json()["call"]["brief"], "Sign with s3same.");
        assert_eq!(read.to_json()["cut"], Value::Null);
    }

    #[test]
    fn what_is_kept_of_a_brief_is_masked_for_its_agent_alone() {
        let mut store = Store::open_in_memory().unwrap();
        store
            .create_agent(&an_agent(), ("agent.created", json!({})))
            .unwrap();
        let started = Agent {
            id: "started00000".into(),
            brief: Some("Sign with s3same.".into()),
            ..an_agent()
        };
        store
            .create_agent(&started, ("agent.created", json!({})))
            .unwrap();
        let (its, _) = store.ask(&a_launch_asked("toolu_01")).unwrap();
        let (other, _) = store.ask(&a_launch_asked("toolu_02")).unwrap();
        let (sent, _) = store.ask(&a_launch_asked("launch-first")).unwrap();
        store.request_started(its.number, &started.id).unwrap();
        let launch = Launch {
            asked: json!({"asked": {"brief": "Sign with s3same.", "branch": "export"},
                "says": ["Its first message: Sign with s3same."], "from": "pc"}),
            ..a_launch_in()
        };
        assert_eq!(store.add_launch(&launch, 8, 4).unwrap(), None);
        let placed = Launch {
            agent: Some(started.id.clone()),
            request: Some(sent.number),
            ..launch
        };
        store.place_launch(&placed, None).unwrap();

        store
            .mask_brief(&started.id, &|text| text.replace("s3same", "[masked]"))
            .unwrap();

        let brief = |id: &str| store.agent(id).unwrap().unwrap().brief.unwrap();
        assert_eq!(brief(&started.id), "Sign with [masked].");
        assert_eq!(brief(&an_agent().id), "hello");
        for number in [its.number, sent.number] {
            let request = store.request(number).unwrap().unwrap();
            assert_eq!(request.arguments["brief"], "Sign with [masked].");
            assert_eq!(request.shown["brief"], "Sign with [masked].");
            assert_eq!(request.says[1], "Its first message: Sign with [masked].");
            assert_eq!(request.arguments["new_workspace"], "export");
        }
        // Another call of the same agent, not played yet, is what the user will allow.
        assert_eq!(store.request(other.number).unwrap(), Some(other));
        let launch = &store.launches("in", None, LaunchFilter::All).unwrap()[0];
        assert_eq!(
            launch.asked,
            json!({"asked": {"brief": "Sign with [masked].", "branch": "export"},
                "says": ["Its first message: Sign with [masked]."], "from": "pc"})
        );
    }

    #[test]
    fn a_request_is_numbered_and_the_same_call_key_gives_the_same_one() {
        let mut store = Store::open_in_memory().unwrap();
        store
            .create_agent(&an_agent(), ("agent.created", json!({})))
            .unwrap();

        let (first, event) = store.ask(&a_request(Some("toolu_01"))).unwrap();
        let (again, none) = store.ask(&a_request(Some("toolu_01"))).unwrap();
        let (other, _) = store.ask(&a_request(Some("toolu_02"))).unwrap();
        let (keyless, _) = store.ask(&a_request(None)).unwrap();
        let (keyless_again, _) = store.ask(&a_request(None)).unwrap();

        assert_eq!(first.state, RequestState::Pending);
        assert_eq!(first.decision, None);
        assert!(first.created_at > 0);
        let event = event.unwrap();
        assert_eq!(event.name, "approval.requested");
        assert_eq!(event.data["number"], first.number);
        assert!(event.data.get("arguments").is_none());
        assert_eq!(again, first);
        assert!(none.is_none());
        assert_ne!(other.number, first.number);
        assert_ne!(keyless.number, keyless_again.number);
        assert_eq!(store.request(first.number).unwrap(), Some(first));
        assert_eq!(store.pending_requests(approval::USER).unwrap().len(), 4);
    }

    #[test]
    fn a_request_keeps_its_kind_what_it_says_its_class_and_the_judge_s_verdict() {
        let mut store = Store::open_in_memory().unwrap();
        let agent = an_agent();
        store
            .create_agent(&agent, ("agent.created", json!({})))
            .unwrap();
        let judgement = Judgement {
            by: "claude haiku".into(),
            verdict: "ask".into(),
            reason: "it pushes to a remote the user did not mention".into(),
        };
        let (made, event) = store
            .ask(&Request {
                kind: approval::Kind::Action,
                says: vec!["Start the procedure ship in workspace login".into()],
                base: false,
                judgement: Some(judgement.clone()),
                ..a_request(None)
            })
            .unwrap();
        assert_eq!(made.kind, approval::Kind::Action);
        let event = event.unwrap();
        assert_eq!(
            event.data["says"][0],
            "Start the procedure ship in workspace login"
        );
        assert_eq!(event.data["class"], "judge");
        assert_eq!(event.data["judgement"]["verdict"], "ask");
        let read = store.request(made.number).unwrap().unwrap();
        assert_eq!(read.says, made.says);
        assert!(!read.base);
        assert_eq!(read.judgement, Some(judgement));
    }

    #[test]
    fn a_request_held_by_an_agent_is_not_the_user_s_until_forwarded() {
        let mut store = Store::open_in_memory().unwrap();
        let agent = an_agent();
        store
            .create_agent(&agent, ("agent.created", json!({})))
            .unwrap();
        let mut asked = a_request(None);
        asked.held_by = "parent0000ab".into();
        let (request, _) = store.ask(&asked).unwrap();

        assert!(store.pending_requests(approval::USER).unwrap().is_empty());
        assert!(
            store
                .decide(request.number, Decision::Once, approval::USER)
                .unwrap()
                .is_none()
        );
        // Only its holder forwards it.
        assert!(
            store
                .forward(request.number, "someone0000", "why", approval::USER)
                .unwrap()
                .is_none()
        );

        let (forwarded, event) = store
            .forward(
                request.number,
                "parent0000ab",
                "it needs the key",
                approval::USER,
            )
            .unwrap()
            .unwrap();

        assert_eq!(event.name, "approval.forwarded");
        assert_eq!(event.data["held_by"], approval::USER);
        assert_eq!(forwarded.held_by, approval::USER);
        assert_eq!(
            forwarded.forwards,
            [Forward {
                by: "parent0000ab".into(),
                why: "it needs the key".into()
            }]
        );
        assert_eq!(store.pending_requests(approval::USER).unwrap().len(), 1);
        assert!(
            store
                .decide(request.number, Decision::Once, approval::USER)
                .unwrap()
                .is_some()
        );
    }

    #[test]
    fn a_decision_is_taken_once() {
        let mut store = Store::open_in_memory().unwrap();
        let agent = an_agent();
        store
            .create_agent(&agent, ("agent.created", json!({})))
            .unwrap();
        let (once, _) = store.ask(&a_request(None)).unwrap();
        let (denied, _) = store.ask(&a_request(None)).unwrap();

        let (decided, event) = store
            .decide(once.number, Decision::Once, approval::USER)
            .unwrap()
            .unwrap();
        assert_eq!(decided.state, RequestState::Allowed);
        assert_eq!(decided.decision, Some(Decision::Once));
        assert!(decided.decided_at.is_some());
        assert_eq!(event.name, "approval.decided");
        assert_eq!(event.data["decision"], "once");
        // Decided once: a second decision changes nothing.
        assert!(
            store
                .decide(once.number, Decision::Deny, approval::USER)
                .unwrap()
                .is_none()
        );

        let (denied, _) = store
            .decide(denied.number, Decision::Deny, approval::USER)
            .unwrap()
            .unwrap();
        assert_eq!(denied.state, RequestState::Denied);
        assert!(store.pending_requests(approval::USER).unwrap().is_empty());
    }

    #[test]
    fn the_last_activity_of_a_tree_is_its_latest_sign_but_for_what_the_daemon_says_alone() {
        let mut store = Store::open_in_memory().unwrap();
        // Created long ago, so that the clock decides what is later.
        let agent = Agent {
            created_at: 1_000,
            updated_at: 1_000,
            ..an_agent()
        };
        assert_eq!(
            store
                .last_activity_of(std::slice::from_ref(&agent.id))
                .unwrap(),
            None
        );
        store
            .create_agent(&agent, ("agent.created", json!({})))
            .unwrap();
        let ids = [agent.id.clone()];
        let created = store.last_activity_of(&ids).unwrap().unwrap();
        assert!(created > agent.created_at);

        // The daemon's own words are no activity.
        std::thread::sleep(std::time::Duration::from_millis(5));
        for name in [
            "agent.tools_outdated",
            "agent.tools_reload",
            "agent.released",
            "agent.quota",
        ] {
            store
                .append_agent_event(&agent.id, name, json!({}), false)
                .unwrap();
        }
        assert_eq!(store.last_activity_of(&ids).unwrap(), Some(created));

        // A message of the conversation, then a request, is.
        let message = store
            .append_agent_event(&agent.id, "agent.message", json!({}), true)
            .unwrap();
        assert_eq!(store.last_activity_of(&ids).unwrap(), Some(message.at));
        std::thread::sleep(std::time::Duration::from_millis(5));
        let (asked, event) = store.ask(&a_request(Some("toolu_01"))).unwrap();
        assert!(asked.created_at > message.at);
        // The request's event reads the clock again, a millisecond later at times.
        assert_eq!(
            store.last_activity_of(&ids).unwrap(),
            Some(event.unwrap().at)
        );
        assert_eq!(
            store.last_activity_of(&["somebody-else".into()]).unwrap(),
            None
        );
    }

    #[test]
    fn the_pending_requests_an_ended_agent_made_or_holds_are_cancelled_with_their_event() {
        let mut store = Store::open_in_memory().unwrap();
        let agent = an_agent();
        store
            .create_agent(&agent, ("agent.created", json!({})))
            .unwrap();
        let (made, _) = store.ask(&a_request(Some("toolu_01"))).unwrap();
        let (held, _) = store
            .ask(&Request {
                held_by: agent.id.clone(),
                ..a_request(Some("toolu_02"))
            })
            .unwrap();
        let (decided, _) = store.ask(&a_request(Some("toolu_03"))).unwrap();
        store
            .decide(decided.number, Decision::Deny, approval::USER)
            .unwrap();

        let events = store.cancel_requests(&agent.id, "its agent ended").unwrap();

        let numbers: Vec<_> = events.iter().map(|e| e.data["number"].clone()).collect();
        assert_eq!(numbers, [json!(made.number), json!(held.number)]);
        assert_eq!(events[0].name, "approval.cancelled");
        assert_eq!(events[0].data["why"], "its agent ended");
        let state = |n| store.request(n).unwrap().unwrap().state;
        assert_eq!(state(made.number), RequestState::Cancelled);
        assert_eq!(state(held.number), RequestState::Cancelled);
        assert_eq!(state(decided.number), RequestState::Denied);
        assert!(store.pending_requests(approval::USER).unwrap().is_empty());
        assert!(
            store
                .cancel_requests(&agent.id, "again")
                .unwrap()
                .is_empty()
        );
    }

    #[test]
    fn a_settled_request_stores_its_delivery_once() {
        let mut store = Store::open_in_memory().unwrap();
        let agent = an_agent();
        store
            .create_agent(&agent, ("agent.created", json!({})))
            .unwrap();
        let (request, _) = store.ask(&a_request(None)).unwrap();
        let (request, _) = store
            .decide(request.number, Decision::Once, approval::USER)
            .unwrap()
            .unwrap();
        assert_eq!(
            store.unsettled_requests().unwrap(),
            std::slice::from_ref(&request)
        );

        let event = store
            .settle(&request, "done", "the result", &[])
            .unwrap()
            .unwrap();
        let again = store.settle(&request, "done", "another", &[]).unwrap();

        assert_eq!(event.name, "approval.settled");
        assert_eq!(event.data["outcome"], "done");
        assert!(again.is_none());
        let id = format!("approval-{}", request.number);
        let delivery = store.delivery(&id).unwrap().unwrap();
        assert_eq!(delivery.agent, agent.id);
        assert_eq!(delivery.kind, "approval");
        assert_eq!(delivery.body, "the result");
        assert_eq!(delivery.state, "queued");
        assert!(store.unsettled_requests().unwrap().is_empty());
    }

    #[test]
    fn a_file_read_keeps_its_fingerprint_per_agent() {
        let mut store = Store::open_in_memory().unwrap();
        for id in ["a", "b"] {
            let mut agent = an_agent();
            agent.id = id.into();
            store
                .create_agent(&agent, ("agent.created", json!({})))
                .unwrap();
        }
        store.set_file_read("a", "/w/f", "one").unwrap();
        store.set_file_read("a", "/w/f", "two").unwrap();

        assert_eq!(
            store.file_read("a", "/w/f").unwrap().as_deref(),
            Some("two")
        );
        assert_eq!(store.file_read("b", "/w/f").unwrap(), None);
    }

    #[test]
    fn a_run_is_written_ended_once_and_read_back() {
        let mut store = Store::open_in_memory().unwrap();
        store
            .create_agent(&an_agent(), ("agent.created", json!({})))
            .unwrap();
        let run = Run {
            id: "r1".into(),
            agent: Some(an_agent().id),
            name: Some("test".into()),
            line: "cargo test".into(),
            folder: "/w".into(),
            state: RunState::Running,
            exit_code: None,
            signal: None,
            started_at: 5,
            ended_at: None,
            output: String::new(),
            dismissed: false,
            project: "app".into(),
            ready: None,
            url: None,
            url_error: None,
            workspace: None,
            by_user: false,
        };
        store.create_run(&run, ("run.started", json!({}))).unwrap();
        assert_eq!(store.run("r1").unwrap().unwrap(), run);
        assert_eq!(store.running_runs().unwrap(), std::slice::from_ref(&run));

        let ended = store
            .end_run(
                "r1",
                RunState::Exited,
                Some(0),
                None,
                "ok\n",
                ("run.ended", json!({})),
            )
            .unwrap();
        let again = store
            .end_run(
                "r1",
                RunState::Stopped,
                None,
                None,
                "",
                ("run.ended", json!({})),
            )
            .unwrap();

        assert!(ended.is_some() && again.is_none());
        let read = store.run("r1").unwrap().unwrap();
        assert_eq!((read.state, read.exit_code), (RunState::Exited, Some(0)));
        assert_eq!(read.output, "ok\n");
        assert!(read.ended_at.is_some());
        assert!(store.running_runs().unwrap().is_empty());
        store.add_run_process(4242, 7, "r1", "b1").unwrap();
        assert_eq!(
            store.run_processes().unwrap(),
            [RunProcess {
                pid: 4242,
                started: 7,
                run: "r1".into(),
                boot: "b1".into()
            }]
        );
        store.remove_run_process(4242).unwrap();
        assert!(store.run_processes().unwrap().is_empty());
    }

    #[test]
    fn a_run_keeps_whether_it_is_ready_and_its_address() {
        let mut store = Store::open_in_memory().unwrap();
        let run = |id: &str| Run {
            id: id.into(),
            agent: None,
            name: Some("web".into()),
            line: "npm run dev".into(),
            folder: "/w".into(),
            state: RunState::Running,
            exit_code: None,
            signal: None,
            started_at: 5,
            ended_at: None,
            output: String::new(),
            dismissed: false,
            project: "app".into(),
            ready: Some(Readiness::Starting),
            url: Some("https://w.app.localhost".into()),
            url_error: None,
            workspace: None,
            by_user: false,
        };
        for id in ["r1", "r2"] {
            store
                .create_run(&run(id), ("run.started", json!({})))
                .unwrap();
        }
        assert_eq!(store.run("r1").unwrap().unwrap(), run("r1"));

        let ready = store.ready_run("r1", ("run.ready", json!({}))).unwrap();
        let again = store.ready_run("r1", ("run.ready", json!({}))).unwrap();
        let end = |store: &mut Store, id| {
            store
                .end_run(
                    id,
                    RunState::Exited,
                    Some(1),
                    None,
                    "",
                    ("run.ended", json!({})),
                )
                .unwrap()
        };
        end(&mut store, "r1");
        end(&mut store, "r2");

        assert!(ready.is_some() && again.is_none());
        let r1 = store.run("r1").unwrap().unwrap();
        assert_eq!(r1.ready, Some(Readiness::Ready), "ready stays once ended");
        assert_eq!(r1.url.as_deref(), Some("https://w.app.localhost"));
        let r2 = store.run("r2").unwrap().unwrap();
        assert_eq!(
            r2.ready,
            Some(Readiness::Missed),
            "it ended before it was ready"
        );
        assert!(
            store
                .ready_run("r2", ("run.ready", json!({})))
                .unwrap()
                .is_none()
        );
    }

    #[test]
    fn a_ready_run_goes_down_and_ready_again_and_stays_down_once_ended() {
        let mut store = Store::open_in_memory().unwrap();
        let run = Run {
            id: "r1".into(),
            agent: None,
            name: Some("web".into()),
            line: "npm run dev".into(),
            folder: "/w".into(),
            state: RunState::Running,
            exit_code: None,
            signal: None,
            started_at: 5,
            ended_at: None,
            output: String::new(),
            dismissed: false,
            project: "app".into(),
            ready: Some(Readiness::Starting),
            url: None,
            url_error: None,
            workspace: None,
            by_user: false,
        };
        store.create_run(&run, ("run.started", json!({}))).unwrap();
        let down = |store: &mut Store| store.down_run("r1", ("run.down", json!({}))).unwrap();
        let ready = |store: &mut Store| store.ready_run("r1", ("run.ready", json!({}))).unwrap();
        let ready_of = |store: &Store| store.run("r1").unwrap().unwrap().ready;

        assert!(down(&mut store).is_none(), "a starting run is not down");
        assert!(ready(&mut store).is_some());
        assert!(down(&mut store).is_some());
        assert_eq!(ready_of(&store), Some(Readiness::Down));
        assert!(down(&mut store).is_none(), "down once");
        assert!(ready(&mut store).is_some(), "ready again");
        assert_eq!(ready_of(&store), Some(Readiness::Ready));
        assert!(down(&mut store).is_some());
        store
            .end_run(
                "r1",
                RunState::Exited,
                Some(3),
                None,
                "",
                ("run.ended", json!({})),
            )
            .unwrap();

        assert_eq!(
            ready_of(&store),
            Some(Readiness::Down),
            "down stays once ended"
        );
        assert!(ready(&mut store).is_none());
    }

    #[test]
    fn a_run_that_ended_is_dismissed_once_and_a_running_one_is_not() {
        let mut store = Store::open_in_memory().unwrap();
        store
            .create_agent(&an_agent(), ("agent.created", json!({})))
            .unwrap();
        let agent = an_agent().id;
        for (id, at) in [("r1", 5), ("r2", 6)] {
            let run = Run {
                id: id.into(),
                agent: Some(agent.clone()),
                name: None,
                line: "sleep 1".into(),
                folder: "/w".into(),
                state: RunState::Running,
                exit_code: None,
                signal: None,
                started_at: at,
                ended_at: None,
                output: String::new(),
                dismissed: false,
                project: "app".into(),
                ready: None,
                url: None,
                url_error: None,
                workspace: None,
                by_user: false,
            };
            store.create_run(&run, ("run.started", json!({}))).unwrap();
        }
        store
            .end_run(
                "r1",
                RunState::Exited,
                Some(0),
                None,
                "",
                ("run.ended", json!({})),
            )
            .unwrap();
        let dismiss = |store: &mut Store, id: &str| {
            store
                .dismiss_run(id, ("run.dismissed", json!({"run": id})))
                .unwrap()
        };

        assert!(dismiss(&mut store, "r2").is_none(), "still running");
        assert!(dismiss(&mut store, "r1").is_some());
        assert!(dismiss(&mut store, "r1").is_none(), "once");

        let agents = std::slice::from_ref(&agent);
        let running = store.running_runs_of(agents).unwrap();
        assert_eq!(
            running.iter().map(|r| r.id.as_str()).collect::<Vec<_>>(),
            ["r2"]
        );
        assert!(store.ended_runs_of(agents, 30, 100).unwrap().is_empty());
        assert!(store.run("r1").unwrap().unwrap().dismissed);
    }

    /// Runs of one agent, each started at its number and ended at `ended` when it did.
    fn runs_of_an_agent(store: &mut Store, runs: &[(&str, u64, Option<u64>, &str)]) -> String {
        let agent = an_agent().id;
        store
            .create_agent(&an_agent(), ("agent.created", json!({})))
            .unwrap();
        for (id, started_at, ended_at, output) in runs {
            let run = Run {
                id: (*id).into(),
                agent: Some(agent.clone()),
                name: None,
                line: "make".into(),
                folder: "/w".into(),
                state: if ended_at.is_some() {
                    RunState::Exited
                } else {
                    RunState::Running
                },
                exit_code: ended_at.map(|_| 0),
                signal: None,
                started_at: *started_at,
                ended_at: *ended_at,
                output: (*output).into(),
                dismissed: false,
                project: "app".into(),
                ready: None,
                url: None,
                url_error: None,
                workspace: None,
                by_user: false,
            };
            store.create_run(&run, ("run.started", json!({}))).unwrap();
        }
        agent
    }

    #[test]
    fn the_ended_runs_listed_are_the_latest_to_end_with_only_the_tail_of_their_output() {
        let mut store = Store::open_in_memory().unwrap();
        let agent = runs_of_an_agent(
            &mut store,
            &[
                // Started first, ended last.
                ("slow", 1, Some(90), "start\nabcdefghij"),
                ("a", 2, Some(10), "a"),
                ("b", 3, Some(20), "b"),
                ("c", 4, Some(30), "c"),
                ("live", 5, None, ""),
            ],
        );
        let agents = std::slice::from_ref(&agent);

        let listed = store.ended_runs_of(agents, 3, 4).unwrap();

        assert_eq!(
            listed.iter().map(|r| r.id.as_str()).collect::<Vec<_>>(),
            ["slow", "b", "c"],
            "the three that ended last, in the order they started"
        );
        assert_eq!(listed[0].output, "ghij", "the last 4 characters of 16");
        assert_eq!(listed[1].output, "b", "a shorter output is whole");
        let running = store.running_runs_of(agents).unwrap();
        assert_eq!(
            running.iter().map(|r| r.id.as_str()).collect::<Vec<_>>(),
            ["live"]
        );
    }

    #[test]
    fn the_runs_that_ended_are_forgotten_and_the_one_that_runs_is_not() {
        let mut store = Store::open_in_memory().unwrap();
        let agent = runs_of_an_agent(
            &mut store,
            &[("done", 1, Some(2), "x"), ("live", 3, None, "")],
        );
        let agents = std::slice::from_ref(&agent);

        assert_eq!(store.forget_runs_of(agents).unwrap(), 1);

        assert!(store.run("done").unwrap().is_none());
        assert!(store.run("live").unwrap().is_some());
    }

    #[test]
    fn a_kept_tool_result_is_read_by_its_agent_alone_and_goes_with_its_session() {
        let mut store = Store::open_in_memory().unwrap();
        let agent = runs_of_an_agent(&mut store, &[]);
        store
            .keep_result("res_1", &agent, "fs_read", "the whole text")
            .unwrap();

        assert_eq!(
            store.kept_result("res_1", &agent).unwrap(),
            Some(Kept::Text("the whole text".to_owned()))
        );
        assert_eq!(store.kept_result("res_1", "another").unwrap(), None);
        assert_eq!(store.kept_result("res_2", &agent).unwrap(), None);
        assert_eq!(
            store.agents_with_runs().unwrap(),
            std::slice::from_ref(&agent)
        );

        store.forget_runs_of(std::slice::from_ref(&agent)).unwrap();

        assert_eq!(store.kept_result("res_1", &agent).unwrap(), None);
        assert!(store.agents_with_runs().unwrap().is_empty());
    }

    #[test]
    fn only_the_latest_results_of_an_agent_are_kept_and_a_dropped_one_says_so() {
        let mut store = Store::open_in_memory().unwrap();
        let agent = runs_of_an_agent(&mut store, &[]);
        let kept = KEPT_RESULTS_PER_AGENT;
        for n in 0..kept + 2 {
            store
                .keep_result(&format!("res_{n}"), &agent, "run_status", "text")
                .unwrap();
        }

        for n in 0..2 {
            assert_eq!(
                store.kept_result(&format!("res_{n}"), &agent).unwrap(),
                Some(Kept::Dropped)
            );
        }
        for n in 2..kept + 2 {
            assert_eq!(
                store.kept_result(&format!("res_{n}"), &agent).unwrap(),
                Some(Kept::Text("text".to_owned()))
            );
        }
        // Another agent's results are its own count.
        assert_eq!(store.kept_result("res_0", "another").unwrap(), None);
    }

    #[test]
    fn the_agents_that_have_runs_are_listed_once() {
        let mut store = Store::open_in_memory().unwrap();
        assert!(store.agents_with_runs().unwrap().is_empty());
        let agent = runs_of_an_agent(&mut store, &[("a", 1, Some(2), ""), ("b", 3, None, "")]);

        assert_eq!(store.agents_with_runs().unwrap(), [agent]);
    }

    /// #2512: a list of runs is found by an index that holds the runs listed only, so that a long
    /// history makes it no slower: no row is read, with all it printed, to be left out.
    #[test]
    fn the_runs_listed_are_found_without_reading_the_others() {
        let mut store = Store::open_in_memory().unwrap();
        let agents = ["a".to_owned()];
        let plans = plans_of(&mut store, |store| {
            store.running_runs()?;
            store.running_runs_of(&agents)?;
            store.ended_runs_of(&agents, 30, 100).map(drop)
        });
        let [all, running, ended] = &plans[..] else {
            panic!("{plans:#?}");
        };
        assert!(all.contains("USING INDEX runs_running"), "{all}");
        assert!(
            running.contains("INDEX runs_running (agent=?)"),
            "{running}"
        );
        assert!(ended.contains("INDEX runs_ended (agent=?)"), "{ended}");
        // In the order of the index: no row past the last one listed is read.
        assert!(!ended.contains("TEMP B-TREE"), "{ended}");
    }

    #[test]
    fn events_are_numbered_in_order_and_read_back_after_a_number() {
        let store = Store::open_in_memory().unwrap();
        assert_eq!(store.last_seq().unwrap(), 0);
        let first = store.append_event("test.one", json!({"n": 1})).unwrap();
        let second = store.append_event("test.two", json!({"n": 2})).unwrap();
        let third = store.append_event("test.three", json!({"n": 3})).unwrap();

        assert!(first.seq < second.seq && second.seq < third.seq);
        assert_eq!(
            store.events_after(first.seq, 10).unwrap(),
            vec![second.clone(), third]
        );
        assert_eq!(store.events_after(0, 1).unwrap(), vec![first]);
        assert_eq!(store.last_seq().unwrap(), 3);
    }

    #[test]
    fn an_event_that_cannot_be_read_is_passed_and_the_others_are_read() {
        let store = Store::open_in_memory().unwrap();
        let first = store.append_event("test.one", json!({"n": 1})).unwrap();
        store
            .connection
            .execute(
                "INSERT INTO events (at, name, data) VALUES (0, 'test.broken', 'not json')",
                [],
            )
            .unwrap();
        let third = store.append_event("test.three", json!({"n": 3})).unwrap();

        assert_eq!(store.events_after(0, 10).unwrap(), vec![first, third]);
    }

    #[test]
    fn two_bots_messages_are_found_behind_any_number_of_another_pair_s() {
        let mut store = Store::open_in_memory().unwrap();
        let agent = an_agent();
        store
            .create_agent(&agent, ("agent.created", json!({"agent": agent.id})))
            .unwrap();
        let id = agent.id.clone();
        let mut talked = |with: &str, n: u64| {
            let data = json!({"agent": id, "with": with, "n": n});
            store
                .append_agent_event(&id, "bot.talked", data, false)
                .unwrap();
        };
        talked("grace", 1);
        talked("grace", 2);
        for n in 1..=100 {
            talked("bea", n);
        }

        let found = store
            .last_agent_events_with(&agent.id, "bot.talked", "grace", 64)
            .unwrap();
        let places: Vec<u64> = found
            .iter()
            .map(|e| e.data["n"].as_u64().unwrap())
            .collect();
        assert_eq!(places, [2, 1]);
    }

    #[test]
    fn a_conversation_with_an_event_that_cannot_be_read_opens() {
        let mut store = Store::open_in_memory().unwrap();
        let agent = an_agent();
        store
            .create_agent(&agent, ("agent.created", json!({"agent": agent.id})))
            .unwrap();
        let id = agent.id.clone();
        let told = |store: &mut Store, text: &str| {
            store
                .append_agent_event(&id, "agent.told", json!({"agent": id, "text": text}), false)
                .unwrap()
        };
        let first = told(&mut store, "one");
        let broken = told(&mut store, "two");
        store
            .connection
            .execute(
                "UPDATE events SET data = 'not json' WHERE seq = ?1",
                [broken.seq],
            )
            .unwrap();
        let third = told(&mut store, "three");

        let all = vec![first, third];
        let created = store.agent_events(&id, 0, 1).unwrap();
        let after = created.first().map_or(0, |event| event.seq);
        assert_eq!(store.agent_events(&id, after, 10).unwrap(), all);
        let before = store.agent_events_before(&id, u64::MAX, 10).unwrap();
        assert_eq!(before[before.len() - 2..], all[..]);
    }

    fn an_item(project: &str, kind: &str, repository: &str, key: &str, state: &str) -> Item {
        Item {
            project: project.into(),
            kind: kind.into(),
            source: "github".into(),
            repository: repository.into(),
            key: key.into(),
            title: format!("#{key}"),
            state: state.into(),
            author: Some("alice".into()),
            assignees: vec!["bob".into()],
            labels: vec!["web".into()],
            url: None,
            updated_at: Some(format!("2026-10-0{key}T00:00:00Z")),
            seen_at: 7,
            mine: key == "1",
            details: json!({"head": "login"}),
            checks: Vec::new(),
        }
    }

    #[test]
    fn items_are_kept_with_their_checks_filtered_and_forgotten_with_their_source() {
        let mut store = Store::open_in_memory().unwrap();
        let mut pull = an_item("app", "pull", "api", "1", "open");
        pull.checks = vec![Check {
            name: "test".into(),
            state: "pending".into(),
            started_at: Some("2026-10-01T00:00:00Z".into()),
            ended_at: None,
            link: Some("https://example.com/1".into()),
            outcome: None,
        }];
        let written = store
            .put_items(
                &[
                    pull.clone(),
                    an_item("app", "pull", "web", "2", "merged"),
                    an_item("app", "ticket", "api", "3", "open"),
                    an_item("other", "pull", "api", "4", "open"),
                ],
                vec![("item.opened", json!({"key": "1"}))],
            )
            .unwrap();
        assert_eq!(written[0].name, "item.opened");
        let all = store.items("app", &Filter::default()).unwrap();
        assert_eq!(all.len(), 3);
        assert_eq!(all.iter().find(|i| i.key == "1").unwrap(), &pull);
        let keys = |store: &Store, filter: Filter| -> Vec<String> {
            let mut keys: Vec<String> = store
                .items("app", &filter)
                .unwrap()
                .into_iter()
                .map(|i| i.key)
                .collect();
            keys.sort();
            keys
        };
        let pulls = Filter {
            kind: Some("pull".into()),
            ..Filter::default()
        };
        assert_eq!(keys(&store, pulls), ["1", "2"]);
        let open = Filter {
            state: Some("open".into()),
            ..Filter::default()
        };
        assert_eq!(keys(&store, open), ["1", "3"]);
        let web = Filter {
            repository: Some("web".into()),
            ..Filter::default()
        };
        assert_eq!(keys(&store, web), ["2"]);
        let mine = Filter {
            mine: true,
            ..Filter::default()
        };
        assert_eq!(keys(&store, mine), ["1"]);

        // The same item again replaces it, its checks with it.
        let mut again = pull.clone();
        again.checks.clear();
        again.title = "Renamed".into();
        store.put_items(&[again], Vec::new()).unwrap();
        let read = store.items("app", &Filter::default()).unwrap();
        let read = read.iter().find(|i| i.key == "1").unwrap();
        assert_eq!(read.title, "Renamed");
        assert!(read.checks.is_empty());

        let cursor = Cursor {
            project: "app".into(),
            kind: "pull".into(),
            target: "web".into(),
            source: "github".into(),
            cursor: Some(5),
            round_at: Some(6),
            failures: 1,
            problem: Some("gh is not signed in".into()),
            first_at: Some(4),
            note: Some("only the newest 1000 are read".into()),
            cut: true,
        };
        store.set_cursor(&cursor).unwrap();
        assert_eq!(store.cursors("app").unwrap(), vec![cursor]);
        // `web` left the project, and `other` is gone: one event for each source forgotten.
        let forgotten = store
            .retain_items(&[(
                "app".into(),
                vec![
                    ["pull", "api", "github", "api"].map(String::from),
                    ["ticket", "tracker", "github", "api"].map(String::from),
                ],
            )])
            .unwrap();
        let said: Vec<(&str, &Value)> = forgotten
            .iter()
            .map(|e| (e.name.as_str(), &e.data))
            .collect();
        assert_eq!(
            said,
            [
                (
                    "items.forgotten",
                    &json!({"project": "app", "kind": "pull", "source": "github",
                        "repository": "web", "items": 1})
                ),
                (
                    "items.forgotten",
                    &json!({"project": "other", "kind": "pull", "source": "github",
                        "repository": "api", "items": 1})
                ),
            ]
        );
        // Nothing more to forget: no event.
        let again = store
            .retain_items(&[(
                "app".into(),
                vec![
                    ["pull", "api", "github", "api"].map(String::from),
                    ["ticket", "tracker", "github", "api"].map(String::from),
                ],
            )])
            .unwrap();
        assert!(again.is_empty());
        assert_eq!(keys(&store, Filter::default()), ["1", "3"]);
        assert!(store.items("other", &Filter::default()).unwrap().is_empty());
        assert!(store.cursors("app").unwrap().is_empty());
    }

    const TABLE: &str =
        "CREATE TABLE ext_test_notes (id INTEGER PRIMARY KEY, text TEXT NOT NULL) STRICT;";
    const COLUMN: &str = "ALTER TABLE ext_test_notes ADD COLUMN at INTEGER;";

    fn notes(store: &mut Store) -> Vec<String> {
        let space = store.space("test").unwrap();
        let mut statement = space
            .tables()
            .prepare("SELECT text FROM ext_test_notes ORDER BY id")
            .unwrap();
        statement
            .query_map([], |row| row.get(0))
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap()
    }

    #[test]
    fn an_extension_s_migrations_run_in_order_once_and_a_later_one_alone() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("flottille.db");
        let mut store = Store::open(&path).unwrap();
        store.migrate_extension("test", &[TABLE]).unwrap();
        let space = store.space("test").unwrap();
        space
            .tables()
            .execute("INSERT INTO ext_test_notes (text) VALUES ('kept')", [])
            .unwrap();
        space.commit().unwrap();
        drop(store);

        let mut store = Store::open(&path).unwrap();
        store.migrate_extension("test", &[TABLE]).unwrap();
        store.migrate_extension("test", &[TABLE, COLUMN]).unwrap();

        assert_eq!(notes(&mut store), ["kept"]);
        let space = store.space("test").unwrap();
        space
            .tables()
            .execute("UPDATE ext_test_notes SET at = 1", [])
            .unwrap();
    }

    #[test]
    fn an_extension_reads_its_own_tables_without_writing_and_nothing_else() {
        let mut store = Store::open_in_memory().unwrap();
        store.migrate_extension("test", &[TABLE]).unwrap();
        let space = store.space("test").unwrap();
        space
            .tables()
            .execute("INSERT INTO ext_test_notes (text) VALUES ('kept')", [])
            .unwrap();
        space.commit().unwrap();

        let read = store.read_space("test", |tables| {
            tables
                .execute("INSERT INTO ext_test_notes (text) VALUES ('not kept')", [])
                .unwrap();
            Ok(
                tables.query_row("SELECT count(*) FROM ext_test_notes", [], |row| {
                    row.get::<_, u64>(0)
                })?,
            )
        });
        let outside = store.read_space("test", |tables| {
            Ok(tables.query_row("SELECT count(*) FROM agents", [], |row| {
                row.get::<_, u64>(0)
            })?)
        });

        assert_eq!(read.unwrap(), 2);
        assert_eq!(notes(&mut store), ["kept"]);
        assert!(outside.is_err());
    }

    fn schema(store: &Store) -> Vec<String> {
        let mut statement = store
            .connection
            .prepare("SELECT ifnull(sql, name) FROM sqlite_master ORDER BY name")
            .unwrap();
        statement
            .query_map([], |row| row.get(0))
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap()
    }

    #[test]
    fn an_extension_migration_cannot_touch_a_core_table() {
        let mut store = Store::open_in_memory().unwrap();
        let before = schema(&store);

        for migration in [
            "CREATE TABLE notes (id INTEGER PRIMARY KEY) STRICT;",
            "ALTER TABLE agents ADD COLUMN note TEXT;",
            "DROP TABLE events;",
            "CREATE INDEX ext_test_index ON agents (id);",
            "CREATE TRIGGER ext_test_trigger AFTER INSERT ON agents BEGIN SELECT 1; END;",
            "CREATE VIEW ext_test_view AS SELECT * FROM agents;",
            "INSERT INTO events (name, data, at) VALUES ('forged', '{}', 0);",
            "DELETE FROM projects;",
            "PRAGMA foreign_keys = OFF;",
        ] {
            let result = store.migrate_extension("test", &[TABLE, migration]);
            assert!(result.is_err(), "{migration}");
        }

        assert_eq!(schema(&store), before);
        assert_eq!(store.last_seq().unwrap(), 0);
    }

    #[test]
    fn an_extension_cannot_write_another_extension_s_tables() {
        let mut store = Store::open_in_memory().unwrap();
        store.migrate_extension("test", &[TABLE]).unwrap();
        store
            .migrate_extension(
                "other",
                &["CREATE TABLE ext_other_notes (id INTEGER PRIMARY KEY, text TEXT) STRICT;"],
            )
            .unwrap();
        let space = store.space("test").unwrap();

        for statement in [
            "INSERT INTO ext_other_notes (text) VALUES ('forged')",
            "UPDATE ext_other_notes SET text = 'forged'",
            "DELETE FROM ext_other_notes",
            "DROP TABLE ext_other_notes",
            "SELECT count(*) FROM ext_other_notes",
            "SELECT count(*) FROM agents",
            "DELETE FROM agents",
            "COMMIT",
        ] {
            assert!(
                space.tables().execute_batch(statement).is_err(),
                "{statement}"
            );
        }
        space
            .tables()
            .execute("INSERT INTO ext_test_notes (text) VALUES ('kept')", [])
            .unwrap();
        space.append_event("test.noted", json!({})).unwrap();
        space.commit().unwrap();

        assert_eq!(notes(&mut store), ["kept"]);
        assert_eq!(store.last_seq().unwrap(), 1);
    }

    #[test]
    fn an_extension_can_drop_and_rename_its_own_tables() {
        let mut store = Store::open_in_memory().unwrap();
        let log =
            "CREATE TABLE ext_test_log (id INTEGER PRIMARY KEY AUTOINCREMENT, text TEXT) STRICT;
                   CREATE INDEX ext_test_log_text ON ext_test_log (text);
                   INSERT INTO ext_test_log (text) VALUES ('kept');";
        // The rebuild SQLite's documentation gives for a change `ALTER TABLE` cannot make.
        let rebuild = "CREATE TABLE ext_test_log_new (
                           id INTEGER PRIMARY KEY AUTOINCREMENT, text TEXT NOT NULL, at INTEGER
                       ) STRICT;
                       INSERT INTO ext_test_log_new (id, text) SELECT id, text FROM ext_test_log;
                       DROP TABLE ext_test_log;
                       ALTER TABLE ext_test_log_new RENAME TO ext_test_log;
                       CREATE INDEX ext_test_log_text ON ext_test_log (text);";
        let gone = "CREATE TABLE ext_test_gone (id INTEGER PRIMARY KEY AUTOINCREMENT) STRICT;
                    INSERT INTO ext_test_gone DEFAULT VALUES;
                    DROP TABLE ext_test_gone;";

        store
            .migrate_extension("test", &[log, rebuild, gone])
            .unwrap();

        let space = store.space("test").unwrap();
        space
            .tables()
            .execute("INSERT INTO ext_test_log (text, at) VALUES ('new', 1)", [])
            .unwrap();
        let texts: Vec<String> = space
            .tables()
            .prepare("SELECT text FROM ext_test_log ORDER BY id")
            .unwrap()
            .query_map([], |row| row.get(0))
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap();
        assert_eq!(texts, ["kept", "new"]);
    }

    #[test]
    fn an_extension_cannot_rename_a_table_out_of_its_space() {
        let mut store = Store::open_in_memory().unwrap();
        store.migrate_extension("test", &[TABLE]).unwrap();
        let before = schema(&store);

        for name in ["notes", "ext_other_notes"] {
            let rename = format!("ALTER TABLE ext_test_notes RENAME TO {name};");
            let error = store
                .migrate_extension("test", &[TABLE, &rename])
                .unwrap_err();
            assert!(
                error.to_string().contains("not its own"),
                "{rename}: {error}"
            );

            let space = store.space("test").unwrap();
            space.tables().execute_batch(&rename).unwrap();
            let error = space.commit().unwrap_err();
            assert!(
                error.to_string().contains("not its own"),
                "{rename}: {error}"
            );
        }

        assert_eq!(schema(&store), before);
    }

    #[test]
    fn an_extension_cannot_reset_a_core_counter() {
        let mut store = Store::open_in_memory().unwrap();
        store.append_event("test.one", json!({})).unwrap();
        store.migrate_extension("test", &[TABLE]).unwrap();
        let reset = "UPDATE sqlite_sequence SET seq = 0 WHERE name = 'events'";

        let space = store.space("test").unwrap();
        space.tables().execute_batch(reset).unwrap();
        assert!(space.append_event("test.noted", json!({})).is_err());
        drop(space);
        let space = store.space("test").unwrap();
        space.tables().execute_batch(reset).unwrap();
        assert!(space.commit().is_err());

        assert_eq!(store.append_event("test.two", json!({})).unwrap().seq, 2);
    }

    #[test]
    fn a_core_write_that_fails_partway_in_a_space_is_not_taken_for_the_extension_s() {
        let mut store = Store::open_in_memory().unwrap();
        store.migrate_extension("test", &[TABLE]).unwrap();

        let space = store.space("test").unwrap();
        let failed = space.confinement.lifted(space.tables(), || {
            append_event(space.tables(), "test.half", json!({}))?;
            Err::<(), _>(Error::Refused("failed partway".into()))
        });

        assert!(failed.unwrap_err().to_string().contains("failed partway"));
        space.commit().unwrap();
    }

    #[test]
    fn an_extension_s_table_cannot_reference_a_core_table() {
        let mut store = Store::open_in_memory().unwrap();

        let result = store.migrate_extension(
            "test",
            &["CREATE TABLE ext_test_owned (
                   id INTEGER PRIMARY KEY, agent TEXT REFERENCES agents (id) ON DELETE CASCADE
               ) STRICT;"],
        );

        assert!(result.is_err());
        store
            .migrate_extension(
                "test",
                &[
                    TABLE,
                    "CREATE TABLE ext_test_tags (note INTEGER REFERENCES ext_test_notes (id)) STRICT;",
                ],
            )
            .unwrap();
    }

    #[test]
    fn an_extension_s_column_cannot_reference_a_core_table_from_its_space() {
        let mut store = Store::open_in_memory().unwrap();
        store.migrate_extension("test", &[TABLE]).unwrap();
        let before = schema(&store);

        let space = store.space("test").unwrap();
        space
            .tables()
            .execute_batch(
                "ALTER TABLE ext_test_notes ADD COLUMN agent TEXT REFERENCES agents (id);",
            )
            .unwrap();
        let error = space.commit().unwrap_err();

        assert!(error.to_string().contains("references agents"), "{error}");
        assert_eq!(schema(&store), before);
    }

    #[test]
    fn renaming_an_extension_s_table_carries_its_trigger_and_stays_in_its_space() {
        let mut store = Store::open_in_memory().unwrap();
        let counted = "CREATE TABLE ext_test_count (n INTEGER NOT NULL) STRICT;
                       INSERT INTO ext_test_count VALUES (0);
                       CREATE TRIGGER ext_test_counted AFTER INSERT ON ext_test_notes
                           BEGIN UPDATE ext_test_count SET n = n + 1; END;";
        let rename = "ALTER TABLE ext_test_notes RENAME TO ext_test_kept;";

        store
            .migrate_extension("test", &[TABLE, counted, rename])
            .unwrap();

        let space = store.space("test").unwrap();
        space
            .tables()
            .execute("INSERT INTO ext_test_kept (text) VALUES ('one')", [])
            .unwrap();
        let n: i64 = space
            .tables()
            .query_row("SELECT n FROM ext_test_count", [], |row| row.get(0))
            .unwrap();
        assert_eq!(n, 1);
        space.commit().unwrap();
        let on: String = store
            .connection
            .query_row(
                "SELECT tbl_name FROM sqlite_master WHERE name = 'ext_test_counted'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(on, "ext_test_kept");
    }

    #[test]
    fn an_extension_whose_name_holds_an_underscore_is_refused() {
        let mut store = Store::open_in_memory().unwrap();

        let error = store.migrate_extension("a_b", &[]).unwrap_err();

        assert!(error.to_string().contains("a_b"), "{error}");
        assert!(store.space("a_b").is_err());
    }

    #[test]
    fn an_extension_whose_name_is_empty_upper_case_or_dashed_is_refused() {
        let mut store = Store::open_in_memory().unwrap();

        for name in ["", "Test", "a-b"] {
            let error = store.migrate_extension(name, &[]).unwrap_err();
            assert!(
                error.to_string().contains("letters and digits"),
                "{name}: {error}"
            );
            assert!(store.space(name).is_err(), "{name}");
        }
        store.migrate_extension("test2", &[]).unwrap();
    }

    #[test]
    fn an_extension_s_tables_from_a_newer_flottille_are_refused() {
        let mut store = Store::open_in_memory().unwrap();
        store.migrate_extension("test", &[TABLE, COLUMN]).unwrap();

        let error = store.migrate_extension("test", &[TABLE]).unwrap_err();

        assert!(error.to_string().contains("newer Flottille"), "{error}");
    }

    #[test]
    fn a_change_of_a_space_and_its_event_are_kept_together_or_not_at_all() {
        let mut store = Store::open_in_memory().unwrap();
        store.migrate_extension("test", &[TABLE]).unwrap();
        let space = store.space("test").unwrap();
        space
            .tables()
            .execute("INSERT INTO ext_test_notes (text) VALUES ('lost')", [])
            .unwrap();
        space.append_event("test.noted", json!({})).unwrap();
        drop(space);
        assert!(notes(&mut store).is_empty());
        assert_eq!(store.last_seq().unwrap(), 0);

        let space = store.space("test").unwrap();
        space
            .tables()
            .execute("INSERT INTO ext_test_notes (text) VALUES ('kept')", [])
            .unwrap();
        space.append_event("test.noted", json!({})).unwrap();
        space.commit().unwrap();
        assert_eq!(notes(&mut store), ["kept"]);
        assert_eq!(store.last_seq().unwrap(), 1);
    }

    /// A store as a build of the core alone leaves it at `version`, with an event.
    ///
    /// Made in one transaction, as `migrate` makes it, and without waiting for the disk: each
    /// statement of each migration in a transaction of its own made the test of every version grow
    /// with the square of the number of migrations, 237 s on a Windows runner at 93 (#2771).
    fn a_core_store(path: &Path, version: usize) {
        let mut old = Connection::open(path).unwrap();
        old.pragma_update(None, "synchronous", "OFF").unwrap();
        let transaction = old.transaction().unwrap();
        for migration in &MIGRATIONS[..version] {
            transaction.execute_batch(migration).unwrap();
        }
        transaction
            .pragma_update(None, "user_version", version)
            .unwrap();
        transaction.commit().unwrap();
        append_event(&old, "test.one", json!({})).unwrap();
    }

    #[test]
    fn a_store_of_the_previous_schema_keeps_its_data_and_gains_the_extensions_tables() {
        // At every schema, not only one: where the extensions' bookkeeping is made must never
        // depend on how many migrations the core has.
        for version in 1..=MIGRATIONS.len() {
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("flottille.db");
            a_core_store(&path, version);

            let mut store = Store::open(&path).unwrap();
            store.migrate_extension("test", &[TABLE]).unwrap();

            assert_eq!(
                store.schema_version().unwrap(),
                MIGRATIONS.len(),
                "{version}"
            );
            assert_eq!(store.last_seq().unwrap(), 1, "{version}");
            assert!(notes(&mut store).is_empty(), "{version}");
        }
    }

    #[test]
    fn a_store_of_dev_s_latest_schema_gains_the_extensions_table_when_opened() {
        // The numbered migrations are the core's alone, so a store of the core's latest is this.
        assert!(!MIGRATIONS.iter().any(|m| m.contains("extension")));
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("flottille.db");
        a_core_store(&path, MIGRATIONS.len());
        Connection::open(&path)
            .unwrap()
            .execute_batch(
                "INSERT INTO workspaces (project, name, branch, folder, project_folder, \
                 created_at, variables, repositories) \
                 VALUES ('app', 'login', 'app/login', '/w', '/p', 100, '{}', '[]');",
            )
            .unwrap();

        let mut store = Store::open(&path).unwrap();
        store.migrate_extension("test", &[TABLE]).unwrap();

        assert_eq!(store.schema_version().unwrap(), MIGRATIONS.len());
        assert!(store.workspace("app", "login").unwrap().is_some());
        assert!(notes(&mut store).is_empty());
        // Opened again, nothing is made twice and the extension's count is kept.
        drop(store);
        let mut store = Store::open(&path).unwrap();
        store.migrate_extension("test", &[TABLE, COLUMN]).unwrap();
        assert!(notes(&mut store).is_empty());
    }

    #[test]
    fn a_store_of_this_branch_opens_under_the_latest_dev_schema() {
        // The alpha builds of the extensions made their bookkeeping as the last numbered
        // migration: at index 27 first, then at 30, each taking the number the core gave its own
        // next migration.
        for core in [27, 30] {
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("flottille.db");
            a_core_store(&path, core);
            let old = Connection::open(&path).unwrap();
            old.execute_batch(
                "CREATE TABLE extension_schemas (
                    name    TEXT PRIMARY KEY,
                    applied INTEGER NOT NULL
                ) STRICT;",
            )
            .unwrap();
            old.execute_batch(TABLE).unwrap();
            old.execute(
                "INSERT INTO extension_schemas (name, applied) VALUES ('test', 1)",
                [],
            )
            .unwrap();
            old.execute("INSERT INTO ext_test_notes (text) VALUES ('kept')", [])
                .unwrap();
            old.pragma_update(None, "user_version", core + 1).unwrap();
            drop(old);

            let mut store = Store::open(&path).unwrap();

            assert_eq!(store.schema_version().unwrap(), MIGRATIONS.len(), "{core}");
            // The core's migrations that took the same numbers are applied.
            for column in [
                "SELECT place FROM approval_requests",
                "SELECT ready FROM runs",
            ] {
                store.connection.prepare(column).unwrap();
            }
            // The extension's count is kept: its first migration is not run again.
            store.migrate_extension("test", &[TABLE, COLUMN]).unwrap();
            assert_eq!(notes(&mut store), ["kept"], "{core}");
            assert_eq!(store.last_seq().unwrap(), 1, "{core}");
            // Opened again, it is a store like any other.
            drop(store);
            assert_eq!(
                Store::open(&path).unwrap().schema_version().unwrap(),
                MIGRATIONS.len()
            );
        }
    }

    #[test]
    fn the_usage_of_a_removed_session_is_kept() {
        let mut store = Store::open_in_memory().unwrap();
        let agent = an_agent();
        store
            .create_agent(&agent, ("agent.created", json!({})))
            .unwrap();
        let row = TurnUsage {
            agent: agent.id.clone(),
            title: None,
            session: agent.id.clone(),
            project: "app".into(),
            workspace: Some("login".into()),
            provider: "claude".into(),
            role: "lead".into(),
            started_at: 1_792_843_730_808,
            ended_at: 1_792_843_731_808,
            stop_reason: "end_turn".into(),
            used: Used {
                model: Some("claude-fake-1".into()),
                input: Some(100),
                output: Some(20),
                cache_read: Some(1000),
                cache_write: Some(50),
                reasoning: None,
                cost_usd: Some(0.0125),
            },
            tuning: "filtered,outline".into(),
            effort: Some("xhigh".into()),
            purpose: Some("review".into()),
            review: Some("p1".into()),
            filled: Some(Filled {
                instructions: 1,
                files: 2,
                tools: 3,
                replies: 4,
                compaction: 5,
                memory: 6,
            }),
            account: Some("Work 1".into()),
            bot: Some("b1".into()),
            bot_name: Some("Ada".into()),
        };
        store.record_turn_usage(std::slice::from_ref(&row)).unwrap();

        // Nothing removes an agent yet: the rows must neither hold its removal nor go with it.
        store
            .connection
            .execute("DELETE FROM agents WHERE id = ?1", params![agent.id])
            .unwrap();

        assert_eq!(store.agent(&agent.id).unwrap(), None);
        assert_eq!(store.turn_usage().unwrap(), [row]);
    }

    /// A store as it was before a turn recorded its bot.
    fn before_the_bot_of_a_turn(mut connection: Connection) -> Connection {
        let at = NAMED_MIGRATIONS
            .iter()
            .position(|(name, _)| *name == "turn_bot")
            .unwrap();
        migrate_with(&mut connection, MIGRATIONS, &NAMED_MIGRATIONS[..at], || {}).unwrap();
        connection
    }

    fn agent_of_before(connection: &Connection, id: &str, parent: Option<&str>, by: Option<&str>) {
        connection
            .execute(
                "INSERT INTO agents (id, provider, role, project, folder, state, created_at, \
                 updated_at, instructions, tools, parent, launched_by, led) \
                 VALUES (?1, 'claude', 'lead', 'app', '/app', 'idle', 0, 0, '', '[]', ?2, ?3, \
                 ?3 IS NOT NULL)",
                params![id, parent, by],
            )
            .unwrap();
    }

    fn turn_of_before(connection: &Connection, agent: &str, session: &str) {
        connection
            .prepare_cached(
                "INSERT INTO turn_usage (agent, session, project, provider, role, started_at, \
                 ended_at, stop_reason, input) \
                 VALUES (?1, ?2, 'app', 'claude', 'lead', 5, 6, 'end_turn', 100)",
            )
            .unwrap()
            .execute(params![agent, session])
            .unwrap();
    }

    fn bot_of_before(connection: &Connection, id: &str, name: &str) {
        connection
            .execute(
                "INSERT INTO bots (id, name, role, look, mode, created_at, updated_at) \
                 VALUES (?1, ?2, '', '{}', 'ask', 0, 0)",
                params![id, name],
            )
            .unwrap();
        agent_of_before(connection, id, None, None);
    }

    #[test]
    fn a_store_of_before_joins_its_turns_to_the_bots_still_known() {
        let connection = before_the_bot_of_a_turn(Connection::open_in_memory().unwrap());
        bot_of_before(&connection, "b1", "Ada");
        agent_of_before(&connection, "s1", None, Some("b1"));
        agent_of_before(&connection, "h1", Some("s1"), None);
        agent_of_before(&connection, "s2", None, Some("s1"));
        agent_of_before(&connection, "mine", None, None);
        // One the user detached: whose it was then is not said any more.
        agent_of_before(&connection, "apart", None, None);
        connection
            .execute(
                "UPDATE agents SET detached_from = 'b1' WHERE id = 'apart'",
                [],
            )
            .unwrap();
        // One a bot of another machine launched here.
        agent_of_before(&connection, "b2@aa", None, None);
        agent_of_before(&connection, "s3", None, Some("b2@aa"));
        connection
            .execute(
                "INSERT INTO launches (way, machine, launch, caller, kind, project, state, agent, \
                 asked, at) VALUES ('in', 'aa', 'l1', 'b2', 'led', 'app', 'started', 's3', \
                 '{\"asked\": {\"bot\": {\"all\": true}}}', 1)",
                [],
            )
            .unwrap();
        connection
            .execute(
                "INSERT INTO machine_sessions (machine, name, list, at) VALUES ('aa', 'server', \
                 '{\"sessions\": [], \"bots\": [{\"id\": \"b2\", \"name\": \"Bo\"}]}', 1)",
                [],
            )
            .unwrap();
        for (agent, session) in [
            ("b1", "b1"),
            ("s1", "s1"),
            ("h1", "s1"),
            ("judge", "s1"),
            ("s2", "s2"),
            ("s3", "s3"),
            ("mine", "mine"),
            ("apart", "apart"),
            ("gone", "gone"),
        ] {
            turn_of_before(&connection, agent, session);
        }

        let store = Store::prepare(connection, || {}).unwrap();

        let rows = store.turn_usage().unwrap();
        let bots: Vec<_> = rows
            .iter()
            .map(|row| {
                (
                    row.agent.as_str(),
                    row.bot.as_deref(),
                    row.bot_name.as_deref(),
                )
            })
            .collect();
        assert_eq!(
            bots,
            [
                ("b1", Some("b1"), Some("Ada")),
                ("s1", Some("b1"), Some("Ada")),
                ("h1", Some("b1"), Some("Ada")),
                ("judge", Some("b1"), Some("Ada")),
                ("s2", Some("b1"), Some("Ada")),
                ("s3", Some("b2"), Some("Bo")),
                ("mine", Some(""), None),
                ("apart", None, None),
                ("gone", None, None),
            ]
        );
    }

    /// What the update costs the start of a daemon on a large store: its time is printed, not
    /// asserted (a debug build).
    #[test]
    fn a_store_of_before_with_200000_turns_is_joined_in_one_update() {
        let dir = tempfile::tempdir().unwrap();
        let connection =
            before_the_bot_of_a_turn(Connection::open(dir.path().join("flottille.db")).unwrap());
        bot_of_before(&connection, "b1", "Ada");
        for n in 0..2_000 {
            let by = (n % 2 == 0).then_some("b1");
            agent_of_before(&connection, &format!("s{n}"), None, by);
        }
        connection.execute_batch("BEGIN").unwrap();
        for n in 0..200_000 {
            let session = format!("s{}", n % 2_000);
            turn_of_before(&connection, &session, &session);
        }
        connection.execute_batch("COMMIT").unwrap();

        let began = std::time::Instant::now();
        let store = Store::prepare(connection, || {}).unwrap();
        println!(
            "200,000 turns joined to their bots in {:?}",
            began.elapsed()
        );

        let of_bot: u64 = store
            .connection
            .query_row(
                "SELECT count(*) FROM turn_usage WHERE bot = 'b1'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(of_bot, 100_000);
    }

    #[test]
    fn a_turn_recorded_before_the_tuning_reads_as_none_on() {
        let store = Store::open_in_memory().unwrap();
        // What the daemon wrote before the column: no tuning named.
        store
            .connection
            .execute(
                "INSERT INTO turn_usage (agent, session, project, provider, role, started_at, \
                 ended_at, stop_reason) VALUES ('a', 'a', 'app', 'claude', 'lead', 5, 6, 'end_turn')",
                [],
            )
            .unwrap();

        let rows = store.turn_usage_between(Some("app"), 0, 10).unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].tuning, "");
        // Nor its effort nor its purpose: unknown, never none.
        assert_eq!(
            (rows[0].effort.as_deref(), rows[0].purpose.as_deref()),
            (None, None)
        );
        assert!(
            store
                .turn_usage_between(Some("app"), 6, 10)
                .unwrap()
                .is_empty()
        );
        assert!(
            store
                .turn_usage_between(Some("other"), 0, 10)
                .unwrap()
                .is_empty()
        );
    }

    #[test]
    fn the_turns_of_a_session_leave_out_its_judgements_and_compactions() {
        let mut store = Store::open_in_memory().unwrap();
        let row = |agent: &str, purpose: &str, at: u64| TurnUsage {
            agent: agent.into(),
            title: None,
            session: "s1".into(),
            project: "app".into(),
            workspace: None,
            provider: "claude".into(),
            role: agent.into(),
            started_at: at,
            ended_at: at + 1,
            stop_reason: "end_turn".into(),
            used: Used::default(),
            tuning: String::new(),
            effort: Some(String::new()),
            purpose: Some(purpose.into()),
            review: None,
            filled: None,
            account: None,
            bot: None,
            bot_name: None,
        };
        store
            .record_turn_usage(&[
                row("s1", "session", 10),
                row("judge", "judge", 11),
                row("compactor", "compaction", 20),
                row("memory writer", "memory", 30),
            ])
            .unwrap();

        assert_eq!(
            store.turns_of_session("s1").unwrap(),
            [("s1".to_owned(), 10, 11)]
        );
    }

    #[test]
    fn the_agent_that_wrote_a_service_is_kept_until_the_user_writes_it() {
        let mut store = Store::open_in_memory().unwrap();
        assert_eq!(store.service_writer("mongo").unwrap(), None);

        store.set_service_writer("mongo", Some("a1b2c3")).unwrap();
        assert_eq!(
            store.service_writer("mongo").unwrap(),
            Some("a1b2c3".to_owned())
        );
        store.set_service_writer("mongo", Some("d4e5f6")).unwrap();
        assert_eq!(
            store.service_writer("mongo").unwrap(),
            Some("d4e5f6".to_owned())
        );

        store.set_service_writer("mongo", None).unwrap();
        assert_eq!(store.service_writer("mongo").unwrap(), None);
    }

    fn a_launch_in() -> Launch {
        Launch {
            way: "in".into(),
            machine: "0123456789ab".into(),
            launch: "first".into(),
            caller: "caller".into(),
            kind: "led".into(),
            project: "app".into(),
            state: "held".into(),
            request: None,
            agent: None,
            workspace: None,
            workspace_id: None,
            asked: json!({}),
            at: 1,
        }
    }

    /// A store at `path` holding `agents` (id, parent, depth) and, for each `(agent, kind, caller
    /// depth)`, a launch `in` that started it: an agent of another machine's, as a release of
    /// before stored it.
    fn stored_tree(
        path: &Path,
        agents: &[(&str, Option<&str>, u32)],
        launched: &[(&str, &str, Option<u32>)],
    ) {
        let mut store = Store::open(path).unwrap();
        for (id, parent, _) in agents {
            let agent = Agent {
                id: (*id).into(),
                parent: parent.map(Into::into),
                ..an_agent()
            };
            store
                .create_agent(&agent, ("agent.created", json!({"agent": id})))
                .unwrap();
        }
        for (number, (agent, kind, depth)) in launched.iter().enumerate() {
            let asked = match depth {
                Some(depth) => json!({"asked": {"depth": depth}}),
                None => json!({"asked": {}}),
            };
            store
                .record_launch(&Launch {
                    launch: format!("launch-{number}"),
                    kind: (*kind).into(),
                    state: "started".into(),
                    agent: Some((*agent).into()),
                    asked,
                    ..a_launch_in()
                })
                .unwrap();
        }
        // The depths as that release left them, which the store's own writes never set so.
        for (id, _, depth) in agents {
            store
                .connection
                .execute(
                    "UPDATE agents SET depth = ?1 WHERE id = ?2",
                    params![depth, id],
                )
                .unwrap();
        }
    }

    fn depths(path: &Path, ids: &[&str]) -> Vec<u32> {
        let store = Store::open(path).unwrap();
        ids.iter()
            .map(|id| store.agent(id).unwrap().unwrap().depth)
            .collect()
    }

    #[test]
    fn a_remote_child_a_beta_moved_alone_takes_its_local_children_one_lower() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("flottille.db");
        // The beta put the remote child at depth 1 and left its local child at 1.
        stored_tree(
            &path,
            &[("remote", None, 1), ("local", Some("remote"), 1)],
            &[("remote", "child", None)],
        );

        assert_eq!(depths(&path, &["remote", "local"]), [1, 2]);
    }

    #[test]
    fn a_remote_child_of_a_caller_below_its_root_takes_the_caller_s_depth_plus_one() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("flottille.db");
        stored_tree(
            &path,
            &[("remote", None, 0), ("local", Some("remote"), 1)],
            &[("remote", "child", Some(2))],
        );

        assert_eq!(depths(&path, &["remote", "local"]), [3, 4]);
    }

    #[test]
    fn the_remote_children_s_depths_never_lower_a_depth() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("flottille.db");
        stored_tree(
            &path,
            &[("remote", None, 3), ("local", Some("remote"), 5)],
            &[("remote", "child", Some(1))],
        );

        assert_eq!(depths(&path, &["remote", "local"]), [3, 5]);
    }

    #[test]
    fn the_remote_children_s_depths_never_move_a_root_of_this_machine() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("flottille.db");
        // A root the user started, its child, and a session another machine's agent led here:
        // roots all but the child, which no launch of a child names.
        stored_tree(
            &path,
            &[
                ("root", None, 0),
                ("child", Some("root"), 1),
                ("led", None, 0),
            ],
            &[("led", "led", Some(0))],
        );

        assert_eq!(depths(&path, &["root", "child", "led"]), [0, 1, 0]);
    }

    #[test]
    fn the_remote_children_s_depths_are_set_once_however_often_the_store_opens() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("flottille.db");
        stored_tree(
            &path,
            &[
                ("remote", None, 0),
                ("local", Some("remote"), 1),
                ("below", Some("local"), 2),
            ],
            &[("remote", "child", None)],
        );

        let first = depths(&path, &["remote", "local", "below"]);
        let second = depths(&path, &["remote", "local", "below"]);

        assert_eq!(first, [1, 2, 3]);
        assert_eq!(second, first);
    }

    #[test]
    fn a_launch_update_never_resurrects_a_workspace_id_cleared_since() {
        let mut store = Store::open_in_memory().unwrap();
        let (id, _) = store
            .create_workspace(&a_workspace(), ("workspace.created", json!({})))
            .unwrap();
        let stale = a_launch_in();
        assert_eq!(store.add_launch(&stale, 8, 4).unwrap(), None);
        store
            .connection
            .execute(
                "UPDATE launches SET workspace = 'login', workspace_id = ?1",
                params![id],
            )
            .unwrap();
        // What a write that read the launch before the removal still holds.
        let stale = Launch {
            workspace: Some("login".into()),
            workspace_id: Some(id),
            state: "started".into(),
            ..stale
        };
        store
            .remove_workspace(id, ("workspace.removed", json!({})))
            .unwrap();

        store.record_launch(&stale).unwrap();

        let read = &store.launches("in", None, LaunchFilter::All).unwrap()[0];
        assert_eq!(read.state, "started");
        assert_eq!((read.workspace.as_deref(), read.workspace_id), (None, None));
    }

    #[test]
    fn a_store_that_shipped_the_launches_table_without_a_workspace_id_gains_it() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("flottille.db");
        let old = Connection::open(&path).unwrap();
        let previous = MIGRATIONS
            .iter()
            .position(|migration| migration.contains("ADD COLUMN workspace_id"))
            .unwrap();
        for migration in &MIGRATIONS[..previous] {
            old.execute_batch(migration).unwrap();
        }
        old.pragma_update(None, "user_version", previous).unwrap();
        // The table as an alpha of this branch made it: no `workspace_id`.
        let columns: i64 = old
            .query_row(
                "SELECT COUNT(*) FROM pragma_table_info('launches') WHERE name = 'workspace_id'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(columns, 0, "the earlier schema already has the column");
        old.execute_batch(
            "INSERT INTO launches (way, machine, launch, caller, kind, project, state, asked, at) \
             VALUES ('in', '0123456789ab', 'first', 'caller', 'led', 'app', 'held', '{}', 1);",
        )
        .unwrap();
        drop(old);

        let store = Store::open(&path).unwrap();

        assert_eq!(store.schema_version().unwrap(), MIGRATIONS.len());
        let read = store.launches("in", None, LaunchFilter::All).unwrap();
        assert_eq!(read.len(), 1);
        assert_eq!(read[0].workspace_id, None);
    }

    fn kept(id: &str, machine: &str, at: u64) -> Outgoing {
        Outgoing {
            seq: 0,
            id: id.into(),
            machine: machine.into(),
            name: "pc".into(),
            launch: "l1".into(),
            message: json!({"deliver": {"id": id}}),
            back: false,
            at,
        }
    }

    #[test]
    fn messages_kept_for_a_machine_are_given_in_order_and_kept_once() {
        let mut store = Store::open_in_memory().unwrap();
        store.keep_outgoing(&kept("b", "m1", 1)).unwrap();
        store.keep_outgoing(&kept("a", "m1", 2)).unwrap();
        store.keep_outgoing(&kept("c", "m2", 3)).unwrap();
        // The same id again: kept once, at its first place.
        store.keep_outgoing(&kept("b", "m1", 4)).unwrap();

        let ids = |store: &Store, machine| {
            store
                .outgoing(machine)
                .unwrap()
                .into_iter()
                .map(|outgoing| outgoing.id)
                .collect::<Vec<_>>()
        };
        assert_eq!(ids(&store, Some("m1")), ["b", "a"]);
        assert_eq!(ids(&store, None), ["b", "a", "c"]);
        store.forget_outgoing("b").unwrap();
        assert_eq!(ids(&store, Some("m1")), ["a"]);
        let dropped = store.drop_outgoing_before(3).unwrap();
        assert_eq!(dropped.len(), 1);
        assert_eq!(dropped[0].id, "a");
        assert_eq!(ids(&store, None), ["c"]);
    }

    #[test]
    fn a_keep_that_the_store_refuses_after_the_forget_leaves_the_waiting_message_in_place() {
        let mut store = Store::open_in_memory().unwrap();
        store.keep_outgoing(&kept("close-a1", "m1", 1)).unwrap();
        // The store refuses every new message, as a full disk or a busy database would.
        store
            .connection
            .execute_batch(
                "CREATE TRIGGER outbox_refused BEFORE INSERT ON outbox \
                 BEGIN SELECT RAISE(ABORT, 'disk full'); END;",
            )
            .unwrap();

        let replaced = store.replace_outgoing(&["close-a1".into()], &kept("close-a1", "m1", 2));

        assert!(replaced.is_err());
        let waiting = store.outgoing(Some("m1")).unwrap();
        assert_eq!(waiting.len(), 1, "{waiting:?}");
        assert_eq!((waiting[0].id.as_str(), waiting[0].at), ("close-a1", 1));
    }

    #[test]
    fn a_launch_records_a_workspace_only_while_it_exists() {
        let mut store = Store::open_in_memory().unwrap();
        let (id, _) = store
            .create_workspace(&a_workspace(), ("workspace.created", json!({})))
            .unwrap();
        let launch = a_launch_in();
        assert_eq!(store.add_launch(&launch, 8, 4).unwrap(), None);
        let placed = Launch {
            agent: Some("agent".into()),
            ..launch.clone()
        };

        assert_eq!(
            store.place_launch(&placed, Some(id)).unwrap(),
            Some(Some(id))
        );
        let read = &store.launches("in", None, LaunchFilter::All).unwrap()[0];
        assert_eq!(
            (read.workspace.as_deref(), read.workspace_id),
            (Some("login"), Some(id))
        );
        assert_eq!(read.agent.as_deref(), Some("agent"));

        // Removed before a write that still names it: nothing is recorded, never a dead id.
        store
            .remove_workspace(id, ("workspace.removed", json!({})))
            .unwrap();
        assert_eq!(store.place_launch(&placed, Some(id)).unwrap(), Some(None));
        let read = &store.launches("in", None, LaunchFilter::All).unwrap()[0];
        assert_eq!((read.workspace.as_deref(), read.workspace_id), (None, None));

        // A launch forgotten meanwhile is not brought back.
        store
            .forget_launch("in", &launch.machine, &launch.launch)
            .unwrap();
        assert_eq!(store.place_launch(&placed, None).unwrap(), None);
        assert!(
            store
                .launches("in", None, LaunchFilter::All)
                .unwrap()
                .is_empty()
        );
    }

    #[test]
    fn a_held_launch_is_settled_once_and_keeps_its_workspace_as_it_is() {
        let mut store = Store::open_in_memory().unwrap();
        let (id, _) = store
            .create_workspace(&a_workspace(), ("workspace.created", json!({})))
            .unwrap();
        let launch = a_launch_in();
        store.add_launch(&launch, 8, 4).unwrap();
        store.place_launch(&launch, Some(id)).unwrap();

        let settled = store.settle_launch(&launch.machine, &launch.launch, "refused");
        assert_eq!(settled.unwrap(), Some(Some(id)));
        // The user's answer after the end of its agent, or the reverse, settles nothing more.
        let again = store.settle_launch(&launch.machine, &launch.launch, "started");
        assert_eq!(again.unwrap(), None);
        let read = &store.launches("in", None, LaunchFilter::All).unwrap()[0];
        assert_eq!(
            (read.state.as_str(), read.workspace_id),
            ("refused", Some(id))
        );
    }

    fn a_launch_out(state: &str) -> Launch {
        Launch {
            way: "out".into(),
            state: state.into(),
            ..a_launch_in()
        }
    }

    #[test]
    fn the_children_elsewhere_are_those_neither_ended_nor_refused_nor_sessions() {
        let mut store = Store::open_in_memory().unwrap();
        for (launch, kind, state) in [
            ("running", "child", "started"),
            ("over", "child", "ended"),
            ("denied", "child", "refused"),
            ("session", "led", "started"),
        ] {
            store
                .record_launch(&Launch {
                    launch: launch.into(),
                    kind: kind.into(),
                    agent: Some(format!("agent-{launch}")),
                    ..a_launch_out(state)
                })
                .unwrap();
        }

        let names = |store: &Store| -> Vec<(String, Value)> {
            store
                .children_elsewhere()
                .unwrap()
                .into_iter()
                .map(|(launch, _)| (launch.launch, launch.asked["answered"].clone()))
                .collect()
        };
        assert_eq!(names(&store), [("running".to_owned(), Value::Null)]);
        let machine = a_launch_out("started").machine;
        store.answered_launch(&machine, "running", 42).unwrap();
        assert_eq!(names(&store), [("running".to_owned(), json!(42))]);
    }

    #[test]
    fn the_launches_that_wait_for_a_stop_are_read_alone() {
        let mut store = Store::open_in_memory().unwrap();
        for launch in ["running", "over", "stopped-since", "to-stop"] {
            store
                .record_launch(&Launch {
                    launch: launch.into(),
                    ..a_launch_out("ended")
                })
                .unwrap();
        }
        let machine = a_launch_out("ended").machine;
        let args = json!({"agent_id": "there", "why": "parent-stopped"});
        for (launch, value) in [
            ("stopped-since", &args),
            ("stopped-since", &Value::Null),
            ("to-stop", &args),
        ] {
            store
                .note_launch(&machine, launch, "unstopped", value)
                .unwrap();
        }

        let waiting = store
            .launches("out", Some(&machine), LaunchFilter::Unstopped)
            .unwrap();

        assert_eq!(waiting.len(), 1, "{waiting:?}");
        assert_eq!(waiting[0].launch, "to-stop");
        assert_eq!(waiting[0].asked["unstopped"], args);
        let elsewhere = store.launches("out", Some("another"), LaunchFilter::Unstopped);
        assert_eq!(elsewhere.unwrap(), []);
    }

    fn state_out(store: &Store) -> String {
        store.launches("out", None, LaunchFilter::All).unwrap()[0]
            .state
            .clone()
    }

    #[test]
    fn a_launch_nobody_can_say_anything_of_counts_in_no_cap() {
        let mut store = Store::open_in_memory().unwrap();
        let mut launch = a_launch_out("accepted");
        launch.kind = "child".into();
        launch.agent = None;
        let parent = Agent {
            id: launch.caller.clone(),
            ..an_agent()
        };
        store
            .create_agent(&parent, ("agent.created", json!({})))
            .unwrap();
        store.record_launch(&launch).unwrap();
        let asked = AskedCall {
            id: launch.launch.clone(),
            machine: launch.machine.clone(),
            name: "server".into(),
            agent: launch.caller.clone(),
            tool: "agent_launch".into(),
            reads: false,
            coded: true,
            at: 1,
        };
        store.keep_asked(&asked).unwrap();
        let counted = |store: &Store| store.live_children(&launch.project).unwrap();
        assert_eq!(
            store.asked_calls(None).unwrap(),
            std::slice::from_ref(&asked)
        );
        assert_eq!(counted(&store), 1);

        // Its caller was told nobody can say: the row stays for a late report, and holds nothing.
        store.forget_asked(&asked.id).unwrap();
        assert_eq!(counted(&store), 0);

        let known = Launch {
            agent: Some("there".into()),
            ..launch.clone()
        };
        store.record_launch(&known).unwrap();
        assert_eq!(counted(&store), 1);
    }

    #[test]
    fn a_held_launch_decided_before_its_second_record_keeps_the_decision() {
        for (first, decided) in [("held", "started"), ("accepted", "refused")] {
            let mut store = Store::open_in_memory().unwrap();
            let launch = a_launch_out(first);
            store.record_launch(&launch).unwrap();
            // The user there answered before the caller recorded what the launch's place said.
            store
                .decide_launch(&launch.machine, &launch.launch, decided)
                .unwrap();
            assert_eq!(state_out(&store), decided);

            store.record_launch(&a_launch_out("held")).unwrap();

            assert_eq!(state_out(&store), decided, "first recorded {first}");
        }
    }

    #[test]
    fn an_end_told_as_an_answer_on_a_started_launch_ends_it() {
        let mut store = Store::open_in_memory().unwrap();
        let launch = a_launch_out("held");
        store.record_launch(&launch).unwrap();
        store
            .decide_launch(&launch.machine, &launch.launch, "started")
            .unwrap();

        store
            .decide_launch(&launch.machine, &launch.launch, "refused")
            .unwrap();

        assert_eq!(state_out(&store), "ended");
    }

    #[test]
    fn a_machine_s_projects_stay_beside_the_sessions_it_lists_again() {
        let mut store = Store::open_in_memory().unwrap();
        let projects = json!([{"name": "app", "remotes": ["github.com/acme/app"]}]);
        // Its projects may come first: its list then holds no session yet.
        let words = json!([{"name": "app", "private": ["Globex"], "keys": [], "branches": []}]);
        store
            .keep_machine_projects("aa", "server", &projects, 1)
            .unwrap();
        store
            .keep_machine_part("aa", "server", "words", &words, 1)
            .unwrap();
        store
            .keep_machine_sessions("aa", "server", &json!({"sessions": [{"id": "s1"}]}), 2)
            .unwrap();
        let kept = store.machine_sessions().unwrap();
        assert_eq!(kept[0].2["projects"], projects);
        assert_eq!(kept[0].2["words"], words, "the words stay too");
        assert_eq!(kept[0].2["sessions"], json!([{"id": "s1"}]));
        assert_eq!(kept[0].3, 2);
        // A machine of before says none: its list holds no projects.
        store
            .keep_machine_sessions("bb", "old", &json!({"sessions": []}), 3)
            .unwrap();
        let old = &store.machine_sessions().unwrap()[0];
        assert_eq!(old.1, "old");
        assert!(old.2.get("projects").is_none());
    }

    #[test]
    fn a_machine_s_bots_stay_beside_the_sessions_it_lists_again() {
        let mut store = Store::open_in_memory().unwrap();
        let bots = json!([{"id": "b1", "name": "Ada"}]);
        store
            .keep_machine_part("aa", "server", "bots", &bots, 1)
            .unwrap();
        let looks = json!([{"bot": "b1", "wears": "{}"}]);
        store
            .keep_machine_part("aa", "server", "looks", &looks, 1)
            .unwrap();
        // A session that needs the user now: the machine lists its sessions again.
        store
            .keep_machine_sessions("aa", "server", &json!({"sessions": [{"id": "s1"}]}), 2)
            .unwrap();
        let kept = store.machine_sessions().unwrap();
        assert_eq!(kept[0].2["bots"], bots, "its bots are not forgotten");
        assert_eq!(kept[0].2["looks"], looks, "nor what they wear");
        assert_eq!(kept[0].2["sessions"], json!([{"id": "s1"}]));
    }

    #[test]
    fn an_allowed_launch_whose_settings_cannot_be_laid_is_refused() {
        let mut store = Store::open_in_memory().unwrap();
        let launch = a_launch_in();
        store.add_launch(&launch, 8, 4).unwrap();
        // Only a started launch: one still held is the user's to answer.
        store
            .refuse_started_launch(&launch.machine, &launch.launch)
            .unwrap();
        let read = &store.launches("in", None, LaunchFilter::All).unwrap()[0];
        assert_eq!(read.state, launch.state);

        store
            .settle_launch(&launch.machine, &launch.launch, "started")
            .unwrap();
        store
            .refuse_started_launch(&launch.machine, &launch.launch)
            .unwrap();
        let read = &store.launches("in", None, LaunchFilter::All).unwrap()[0];
        assert_eq!(read.state, "refused");
    }

    /// A caller of the machine of key `machine` stood in for here.
    fn a_stand_in(caller: &str, machine: &str) -> Agent {
        let mut agent = an_agent();
        agent.id = format!("{caller}@{machine}");
        agent
    }

    #[test]
    fn a_stand_in_is_none_of_this_machine_s_agents() {
        let mut store = Store::open_in_memory().unwrap();
        store.keep_stand_in(&a_stand_in("c0", "aa"), 64).unwrap();

        assert!(store.agents().unwrap().is_empty());
        assert!(store.live_agents().unwrap().is_empty());
        assert!(store.agent("c0@aa").unwrap().is_some());
    }

    #[test]
    fn a_machine_keeps_a_bounded_number_of_stand_ins_and_forgets_the_idle_and_the_removed() {
        let mut store = Store::open_in_memory().unwrap();
        for caller in ["c0", "c1", "c2"] {
            assert!(
                store
                    .keep_stand_in(&a_stand_in(caller, "aa"), 3)
                    .unwrap()
                    .is_some()
            );
        }
        // A fourth caller of that machine is refused; one already kept and another machine's
        // are taken.
        assert!(
            store
                .keep_stand_in(&a_stand_in("c3", "aa"), 3)
                .unwrap()
                .is_none()
        );
        assert!(
            store
                .keep_stand_in(&a_stand_in("c0", "aa"), 3)
                .unwrap()
                .is_some()
        );
        assert!(
            store
                .keep_stand_in(&a_stand_in("c0", "bb"), 3)
                .unwrap()
                .is_some()
        );
        let local = an_agent();
        store
            .create_agent(&local, ("agent.created", json!({})))
            .unwrap();
        store.grant_leave("c0@aa", &local.id, 1).unwrap();
        store.grant_leave("c0@bb", &local.id, 2).unwrap();
        store.await_answer("aa", 5, &local.id).unwrap();
        store.await_answer("bb", 6, &local.id).unwrap();

        // `bb` left the members: its caller goes, with its leave and what is awaited of it.
        assert_eq!(
            store.forget_stand_ins(Some(&["aa".to_owned()]), 0).unwrap(),
            1
        );
        assert!(store.agent("c0@bb").unwrap().is_none());
        assert!(!store.has_leave("c0@bb", &local.id).unwrap());
        assert!(store.has_leave("c0@aa", &local.id).unwrap());
        assert!(!store.take_awaited("bb", 6, &local.id).unwrap());

        // Idle for long: every caller goes, and what is awaited since as long.
        let later = now_ms() + 1;
        assert_eq!(
            store
                .forget_stand_ins(Some(&["aa".to_owned()]), later)
                .unwrap(),
            3
        );
        assert!(store.leaves_of(&local.id).unwrap().is_empty());
        assert!(!store.take_awaited("aa", 5, &local.id).unwrap());
        assert!(store.agent(&local.id).unwrap().is_some());
    }

    #[test]
    fn a_stand_in_that_leads_a_session_is_kept_while_it_does() {
        let mut store = Store::open_in_memory().unwrap();
        store.keep_stand_in(&a_stand_in("c0", "aa"), 3).unwrap();
        store.keep_stand_in(&a_stand_in("c1", "aa"), 3).unwrap();
        let mut led = an_agent();
        led.launched_by = Some("c0@aa".into());
        led.led = true;
        store
            .create_agent(&led, ("agent.created", json!({})))
            .unwrap();

        // Idle for long, or its machine gone: the pilot of a session stays, the other goes.
        assert_eq!(store.forget_stand_ins(Some(&[]), now_ms() + 1).unwrap(), 1);
        assert!(store.agent("c0@aa").unwrap().is_some());
        assert!(store.agent("c1@aa").unwrap().is_none());

        // Detached, the session still names it.
        store
            .change_agent(
                &led.id,
                AgentChange {
                    detached_from: Some("c0@aa".into()),
                    ..AgentChange::default()
                },
                None,
            )
            .unwrap();
        assert_eq!(store.forget_stand_ins(Some(&[]), now_ms() + 1).unwrap(), 0);
        assert!(store.agent("c0@aa").unwrap().is_some());
    }

    #[test]
    fn the_pilot_of_an_ended_session_leaves_the_cap_of_its_machine() {
        let mut store = Store::open_in_memory().unwrap();
        // 65 pilots in turn, each session it led ended before the next one comes.
        for n in 0..65 {
            let pilot = format!("c{n}@aa");
            assert!(
                store
                    .keep_stand_in(&a_stand_in(&format!("c{n}"), "aa"), 64)
                    .unwrap()
                    .is_some(),
                "pilot {n} is refused"
            );
            let mut led = an_agent();
            led.id = format!("led{n}");
            led.launched_by = Some(pilot);
            led.led = true;
            store
                .create_agent(&led, ("agent.created", json!({})))
                .unwrap();
            store
                .change_agent(
                    &led.id,
                    AgentChange {
                        state: Some(AgentState::Ended),
                        ..AgentChange::default()
                    },
                    None,
                )
                .unwrap();
        }
        // A live session's pilot still counts: 64 of them fill the cap.
        let mut store = Store::open_in_memory().unwrap();
        for n in 0..64 {
            store
                .keep_stand_in(&a_stand_in(&format!("c{n}"), "aa"), 64)
                .unwrap();
            let mut led = an_agent();
            led.id = format!("led{n}");
            led.launched_by = Some(format!("c{n}@aa"));
            led.led = true;
            store
                .create_agent(&led, ("agent.created", json!({})))
                .unwrap();
        }
        assert!(
            store
                .keep_stand_in(&a_stand_in("c64", "aa"), 64)
                .unwrap()
                .is_none()
        );
    }

    #[test]
    fn an_ended_pilot_starts_counting_again_only_where_the_cap_has_room() {
        let mut store = Store::open_in_memory().unwrap();
        let lead = |store: &mut Store, name: &str, ended: bool| {
            store.keep_stand_in(&a_stand_in(name, "aa"), 64).unwrap();
            let mut led = an_agent();
            led.id = format!("led-{name}");
            led.launched_by = Some(format!("{name}@aa"));
            led.led = true;
            store
                .create_agent(&led, ("agent.created", json!({})))
                .unwrap();
            if ended {
                store
                    .change_agent(
                        &led.id,
                        AgentChange {
                            state: Some(AgentState::Ended),
                            ..AgentChange::default()
                        },
                        None,
                    )
                    .unwrap();
            }
        };
        // One pilot whose only session ended (it counts no more), then 64 with a live one.
        lead(&mut store, "old", true);
        for n in 0..64 {
            lead(&mut store, &format!("c{n}"), false);
        }
        assert!(
            !store.stand_in_fits("old@aa", 64).unwrap(),
            "the ended pilot takes a place the cap does not have"
        );
        // A live pilot has its place already, and a machine with room takes the ended one.
        assert!(store.stand_in_fits("c0@aa", 64).unwrap());
        assert!(store.stand_in_fits("old@aa", 65).unwrap());
    }

    #[test]
    fn a_member_list_never_read_forgets_no_machine_and_still_the_idle() {
        let mut store = Store::open_in_memory().unwrap();
        store.keep_stand_in(&a_stand_in("c0", "aa"), 3).unwrap();
        let local = an_agent();
        store
            .create_agent(&local, ("agent.created", json!({})))
            .unwrap();
        store.await_answer("aa", 5, &local.id).unwrap();

        // No list: nobody left the members.
        assert_eq!(store.forget_stand_ins(None, 0).unwrap(), 0);
        assert!(store.agent("c0@aa").unwrap().is_some());

        // Idle for long: gone all the same, with what is awaited since as long.
        assert_eq!(store.forget_stand_ins(None, now_ms() + 1).unwrap(), 1);
        assert!(store.agent("c0@aa").unwrap().is_none());
        assert!(!store.take_awaited("aa", 5, &local.id).unwrap());
    }

    #[test]
    fn a_machine_s_list_is_forgotten_when_it_leaves_the_members_or_stops_being_a_runner() {
        let mut store = Store::open_in_memory().unwrap();
        for (machine, name) in [("aa", "pc"), ("bb", "server"), ("cc", "tablet")] {
            store
                .keep_machine_sessions(machine, name, &json!({"sessions": []}), 1)
                .unwrap();
        }
        let kept = |store: &Store| -> Vec<String> {
            store
                .machine_sessions()
                .unwrap()
                .into_iter()
                .map(|(machine, ..)| machine)
                .collect()
        };
        // Only the machines still among the members keep a list.
        store
            .forget_machine_sessions_except(&["aa".to_owned(), "bb".to_owned()])
            .unwrap();
        assert_eq!(kept(&store), ["aa", "bb"]);
        // A machine that is no runner any more is left out of the runners.
        store
            .forget_machine_sessions_except(&["bb".to_owned()])
            .unwrap();
        assert_eq!(kept(&store), ["bb"]);
        store.forget_machine_sessions_except(&[]).unwrap();
        assert!(kept(&store).is_empty());
    }

    fn ghost_event(seq: u64) -> Value {
        json!({"seq": seq, "at": seq, "name": "agent.message", "data": {"agent": "s1"}})
    }

    #[test]
    fn the_views_of_a_machine_s_ghosts_are_read_without_their_events() {
        let mut store = Store::open_in_memory().unwrap();
        let events = [ghost_event(1)];
        let view = json!({"tree": [{"agent": {"id": "s1", "workspace": "login"}}]});
        for (machine, session, view) in [
            ("aa", "s1", Some(&view)),
            ("aa", "s2", None),
            ("bb", "s3", Some(&view)),
        ] {
            let part = GhostPart {
                session,
                events: &events,
                view,
                ..GhostPart::default()
            };
            store.keep_ghost(machine, &part, 1, 10, 10).unwrap();
        }
        // Those of the machine asked, a ghost with no view yet left out.
        assert_eq!(
            store.ghost_views("aa").unwrap(),
            [("s1".to_owned(), view.clone())]
        );
        assert!(store.ghost_views("cc").unwrap().is_empty());
    }

    #[test]
    fn a_view_without_its_runs_keeps_the_runs_kept() {
        let mut store = Store::open_in_memory().unwrap();
        let runs = json!([{"run": "r1", "name": "build", "state": "exited"}]);
        let keep = |store: &mut Store, view: &Value| {
            let part = GhostPart {
                session: "s1",
                view: Some(view),
                ..GhostPart::default()
            };
            store.keep_ghost("aa", &part, 1, 10, 10).unwrap();
        };
        keep(&mut store, &json!({"tree": [], "runs": runs}));
        // Its runs could not be read there: the rest of the view is new, the runs as they were.
        keep(&mut store, &json!({"tree": [{"agent": {"id": "s1"}}]}));
        let view = store.ghost("aa", "s1").unwrap().unwrap().view.unwrap();
        assert_eq!(
            view,
            json!({"tree": [{"agent": {"id": "s1"}}], "runs": runs})
        );
        // Read again, they are replaced, none included.
        keep(&mut store, &json!({"tree": [], "runs": []}));
        let view = store.ghost("aa", "s1").unwrap().unwrap().view.unwrap();
        assert_eq!(view, json!({"tree": [], "runs": []}));
    }

    #[test]
    fn a_ghost_keeps_the_last_events_of_its_session_and_goes_with_it() {
        let mut store = Store::open_in_memory().unwrap();
        let events: Vec<Value> = (1..=5).map(ghost_event).collect();
        let part = GhostPart {
            session: "s1",
            events: &events,
            earlier: Some(false),
            view: Some(&json!({"tree": []})),
            ..GhostPart::default()
        };
        assert!(store.keep_ghost("aa", &part, 1, 2, 3).unwrap());
        let kept = store.ghost("aa", "s1").unwrap().unwrap();
        // The last three, and it says earlier ones were not kept.
        assert_eq!(kept.events, (3..=5).map(ghost_event).collect::<Vec<_>>());
        assert!(kept.earlier);
        assert_eq!(kept.view, Some(json!({"tree": []})));
        assert_eq!(store.ghost_cursors("aa").unwrap(), [("s1".to_owned(), 5)]);
        // An event sent again is kept once; the view stays when none comes.
        let again = [ghost_event(5), ghost_event(6)];
        let part = GhostPart {
            session: "s1",
            events: &again,
            ..GhostPart::default()
        };
        store.keep_ghost("aa", &part, 2, 2, 3).unwrap();
        let kept = store.ghost("aa", "s1").unwrap().unwrap();
        assert_eq!(kept.events, (4..=6).map(ghost_event).collect::<Vec<_>>());
        assert_eq!(kept.view, Some(json!({"tree": []})));
        // A reset drops what was kept.
        let last = [ghost_event(9)];
        let part = GhostPart {
            session: "s1",
            events: &last,
            reset: true,
            earlier: Some(true),
            ..GhostPart::default()
        };
        store.keep_ghost("aa", &part, 3, 2, 3).unwrap();
        assert_eq!(store.ghost("aa", "s1").unwrap().unwrap().events, last);

        // A machine holds as many ghosts as it lists sessions at most.
        for session in ["s2", "s3"] {
            let part = GhostPart {
                session,
                ..GhostPart::default()
            };
            let kept = store.keep_ghost("aa", &part, 4, 2, 3).unwrap();
            assert_eq!(kept, session == "s2");
        }
        // Gone with its session, its list, or its machine.
        let gone = GhostPart {
            session: "s2",
            gone: true,
            ..GhostPart::default()
        };
        store.keep_ghost("aa", &gone, 5, 2, 3).unwrap();
        assert_eq!(store.ghost("aa", "s2").unwrap(), None);
        store
            .keep_ghost(
                "bb",
                &GhostPart {
                    session: "t1",
                    ..GhostPart::default()
                },
                5,
                2,
                3,
            )
            .unwrap();
        let gone = GhostPart {
            session: "s1",
            gone: true,
            ..GhostPart::default()
        };
        store.keep_ghost("aa", &gone, 5, 2, 3).unwrap();
        assert_eq!(store.ghost("aa", "s1").unwrap(), None);
        let events: i64 = store
            .connection
            .query_row("SELECT count(*) FROM ghost_events", [], |row| row.get(0))
            .unwrap();
        assert_eq!(events, 0, "its events went with it");
        assert!(store.ghost("bb", "t1").unwrap().is_some());
        store.forget_machine_sessions_except(&[]).unwrap();
        assert_eq!(store.ghost("bb", "t1").unwrap(), None);
    }

    /// #1744: a tree is read by its own agents, never by a scan of every agent the store holds
    /// for each one it reaches: 20,000 ended agents beside a tree of 1,001 cost it nothing.
    #[test]
    fn a_tree_is_read_without_a_scan_of_every_agent() {
        let store = Store::open_in_memory().unwrap();
        let insert = |id: &str, state: &str, parent: Option<&str>, launched_by: Option<&str>| {
            store
                .connection
                .execute(
                    "INSERT INTO agents (id, provider, role, project, folder, state, created_at, \
                     updated_at, instructions, tools, parent, depth, launched_by, led) \
                     VALUES (?1, 'claude', 'lead', 'app', '/app', ?2, 1, 1, '', '[]', ?3, ?4, ?5, ?6)",
                    params![
                        id,
                        state,
                        parent,
                        u64::from(parent.is_some()),
                        launched_by,
                        launched_by.is_some()
                    ],
                )
                .unwrap();
        };
        store.connection.execute_batch("BEGIN").unwrap();
        for n in 0..20_000 {
            insert(&format!("old{n:05}"), "ended", None, None);
        }
        insert("r1", "idle", None, None);
        for n in 0..999 {
            insert(&format!("c{n:03}"), "ended", Some("r1"), None);
        }
        // A session the root leads, in its tree.
        insert("led1", "ended", None, Some("r1"));
        store.connection.execute_batch("COMMIT").unwrap();

        for (seeds, seed) in [("SELECT ?1", Some("r1")), (LIVE_SEEDS, None)] {
            let mut statement = store.connection.prepare(&agents_below_sql(seeds)).unwrap();
            let read = statement
                .query_map(rusqlite::params_from_iter(seed), |_| Ok(()))
                .unwrap()
                .count();
            assert_eq!(read, 1_001, "{seeds}");
            let scanned = statement.get_status(rusqlite::StatementStatus::FullscanStep);
            assert!(scanned < 5_000, "{seeds}: {scanned} rows scanned");
        }
    }
}
