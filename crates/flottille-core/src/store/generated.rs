//! A store as a long use leaves it (#1659), written with invented data: millions of events,
//! most of them agents' conversations, hundreds of agents, thousands of runs and workspaces. The
//! store's own tests time its reads on it; the daemon's (`generated-store`) start a daemon on it.

use std::path::Path;
use std::time::{Duration, Instant};

use rusqlite::{Connection, params};
use serde_json::json;

use super::{MIGRATIONS, Store};

/// How much a generated store holds.
pub struct Sizes {
    /// Every event, the agents' included.
    pub events: usize,
    /// The share of `events` that are agents' conversations, in thousandths.
    pub of_agents: usize,
    pub agents: usize,
    pub runs: usize,
    pub deliveries: usize,
    /// Workspaces ever made; one in ten is still there.
    pub workspaces: usize,
    /// How many of the agents are idle rather than ended: a daemon started on the store resumes
    /// none, with 0.
    pub idle: usize,
}

/// The maintainer's store, in round numbers: 2 M events, 1.9 M of them agents'.
pub const LARGE: Sizes = Sizes {
    events: 2_000_000,
    of_agents: 960,
    agents: 400,
    runs: 15_000,
    deliveries: 10_000,
    workspaces: 2_000,
    idle: 10,
};

/// A tenth of it, for a test that runs at every build.
pub const SMALL: Sizes = Sizes {
    events: 200_000,
    of_agents: 960,
    agents: 400,
    runs: 1_500,
    deliveries: 1_000,
    workspaces: 200,
    idle: 10,
};

/// The migrations a store had before #1659: the generated store is written at that schema, and
/// opening it applies what came since, as the maintainer's store will.
const BEFORE: usize = 69;

/// The session the user opens: the longest, a tenth of every conversation, whose rare events
/// (its one question, its first prompt) are at its very start.
pub const OPENED: &str = "s0000";

pub fn agent_id(n: usize) -> String {
    format!("s{n:04}")
}

/// Writes the store at `path` and opens it: the time `open` took, its migrations included.
pub fn generate(path: &Path, sizes: &Sizes) -> (Store, Duration) {
    write(path, sizes);
    let began = Instant::now();
    let store = Store::open(path).unwrap();
    (store, began.elapsed())
}

/// Writes the store at `path`, at the schema of before #1659, its last event now.
pub fn write(path: &Path, sizes: &Sizes) {
    let mut connection = Connection::open(path).unwrap();
    connection
        .pragma_update(None, "journal_mode", "WAL")
        .unwrap();
    connection
        .pragma_update(None, "synchronous", "OFF")
        .unwrap();
    let transaction = connection.transaction().unwrap();
    for migration in &MIGRATIONS[..BEFORE] {
        transaction.execute_batch(migration).unwrap();
    }
    transaction
        .pragma_update(None, "user_version", BEFORE)
        .unwrap();
    fill(&transaction, sizes);
    transaction.commit().unwrap();
}

fn fill(connection: &Connection, sizes: &Sizes) {
    // The last event is now: every session is recent enough to be shown.
    let start = super::now_ms() - sizes.events as u64 * 50;
    let projects = ["app", "site", "docs", "tools"];
    for n in 0..sizes.agents {
        let id = agent_id(n);
        // One in four is a child of the root before it.
        let parent = (n % 4 != 0).then(|| agent_id(n - n % 4));
        let state = if n < sizes.idle { "idle" } else { "ended" };
        connection
            .execute(
                "INSERT INTO agents (id, provider, role, project, workspace, folder, state, \
                 created_at, updated_at, instructions, tools, parent, depth, title) \
                 VALUES (?1, 'claude', 'lead', ?2, ?3, ?4, ?5, ?6, ?6, '', '[]', ?7, ?8, ?9)",
                params![
                    id,
                    projects[n % projects.len()],
                    format!("w{:04}", n % sizes.workspaces),
                    format!("/data/workspaces/w{n:04}"),
                    state,
                    start + n as u64,
                    parent,
                    u64::from(parent.is_some()),
                    format!("Session {n}"),
                ],
            )
            .unwrap();
    }
    let text = "a line of an answer, long enough to weigh what a real message weighs. ".repeat(4);
    let mut event = connection
        .prepare("INSERT INTO events (at, name, data) VALUES (?1, ?2, ?3)")
        .unwrap();
    let mut agent_event = connection
        .prepare("INSERT INTO agent_events (seq, agent) VALUES (?1, ?2)")
        .unwrap();
    let names = [
        "agent.message",
        "agent.message",
        "agent.message",
        "agent.tool_call",
        "agent.tool_served",
        "agent.thought",
        "agent.usage",
        "agent.turn_ended",
    ];
    let globals = [
        "item.changed",
        "run.output",
        "run.started",
        "run.ended",
        "notifications.changed",
    ];
    let mut workspaces = 0;
    // The opened session takes a tenth of the conversations, the others share the rest.
    let opened_every = 10;
    let mut said = vec![0usize; sizes.agents];
    for n in 0..sizes.events {
        let at = start + n as u64 * 50;
        let of_agent = n % 1000 < sizes.of_agents;
        if of_agent {
            let agent = if n % opened_every == 0 {
                0
            } else {
                1 + n % (sizes.agents - 1)
            };
            let id = agent_id(agent);
            // Each conversation starts with its prompt and its one question: rare names are far
            // from the end.
            let name = match said[agent] {
                0 => "agent.prompted",
                1 => "agent.asked",
                k => names[k % names.len()],
            };
            said[agent] += 1;
            event
                .execute(params![
                    at,
                    name,
                    json!({"agent": id, "text": text, "number": n}).to_string()
                ])
                .unwrap();
            agent_event
                .execute(params![connection.last_insert_rowid(), id])
                .unwrap();
        } else if workspaces < sizes.workspaces && n % 7 == 1 {
            let (project, workspace) = (projects[workspaces % 4], format!("w{workspaces:04}"));
            let branch = format!("feat/{workspace}");
            event
                .execute(params![
                    at,
                    "workspace.created",
                    json!({"project": project, "workspace": workspace, "branch": branch})
                        .to_string()
                ])
                .unwrap();
            event
                .execute(params![
                    at,
                    "workspace.changed",
                    json!({"project": project, "workspace": workspace,
                        "branch": format!("{branch}-2")})
                    .to_string()
                ])
                .unwrap();
            // One in ten is still there.
            if workspaces % 10 == 0 {
                connection
                    .execute(
                        "INSERT INTO workspaces (project, name, branch, folder, project_folder, \
                         created_at, variables, repositories) \
                         VALUES (?1, ?2, ?3, ?4, '/data/app', ?5, '{}', '[]')",
                        params![
                            project,
                            workspace,
                            format!("{branch}-2"),
                            format!("/data/workspaces/{workspace}"),
                            at
                        ],
                    )
                    .unwrap();
            }
            workspaces += 1;
        } else {
            event
                .execute(params![
                    at,
                    globals[n % globals.len()],
                    json!({"project": projects[n % 4], "text": text}).to_string()
                ])
                .unwrap();
        }
    }
    let output = "the end of what a command printed\n".repeat(120);
    for n in 0..sizes.runs {
        let agent = agent_id(n % sizes.agents);
        let at = start + n as u64 * 1000;
        connection
            .execute(
                "INSERT INTO runs (id, agent, name, line, folder, state, exit_code, started_at, \
                 ended_at, output, project) \
                 VALUES (?1, ?2, NULL, 'cargo test', '/data/app', ?3, 0, ?4, ?5, ?6, 'app')",
                params![
                    format!("r{n:06}"),
                    agent,
                    if n % 1000 == 0 { "running" } else { "exited" },
                    at,
                    at + 500,
                    output
                ],
            )
            .unwrap();
    }
    for n in 0..sizes.deliveries {
        let agent = agent_id(n % sizes.agents);
        let at = start + n as u64 * 1000;
        connection
            .execute(
                "INSERT INTO deliveries (id, agent, kind, body, state, created_at, sent_at) \
                 VALUES (?1, ?2, 'user', ?3, 'sent', ?4, ?4)",
                params![format!("d{n:06}"), agent, text, at],
            )
            .unwrap();
    }
}
