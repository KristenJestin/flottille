//! A store as a long use leaves it (#1659): millions of events, most of them agents'
//! conversations, hundreds of agents, thousands of runs and workspaces, all invented. The reads
//! the window's common actions cause are timed on it, each statement with its plan.

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use rusqlite::trace::{TraceEvent, TraceEventCodes};

use super::*;

/// How much a generated store holds.
pub(super) struct Sizes {
    /// Every event, the agents' included.
    pub events: usize,
    /// The share of `events` that are agents' conversations, in thousandths.
    pub of_agents: usize,
    pub agents: usize,
    pub runs: usize,
    pub deliveries: usize,
    /// Workspaces ever made; one in ten is still there.
    pub workspaces: usize,
}

/// The maintainer's store, in round numbers: 2 M events, 1.9 M of them agents'.
pub(super) const LARGE: Sizes = Sizes {
    events: 2_000_000,
    of_agents: 960,
    agents: 400,
    runs: 15_000,
    deliveries: 10_000,
    workspaces: 2_000,
};

/// A tenth of it, for a test that runs at every build.
pub(super) const SMALL: Sizes = Sizes {
    events: 200_000,
    of_agents: 960,
    agents: 400,
    runs: 1_500,
    deliveries: 1_000,
    workspaces: 200,
};

/// The migrations a store had before #1659: the generated store is written at that schema, and
/// opening it applies what came since, as the maintainer's store will.
const BEFORE: usize = 69;

/// The session the user opens: the longest, a tenth of every conversation, whose rare events
/// (its one question, its first prompt) are at its very start.
pub(super) const OPENED: &str = "s0000";

fn agent_id(n: usize) -> String {
    format!("s{n:04}")
}

/// Writes the store at `path` and opens it: the time `open` took, its migrations included.
pub(super) fn generate(path: &Path, sizes: &Sizes) -> (Store, Duration) {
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
    drop(connection);
    let began = Instant::now();
    let store = Store::open(path).unwrap();
    (store, began.elapsed())
}

fn fill(connection: &Connection, sizes: &Sizes) {
    let start: u64 = 1_780_000_000_000;
    let projects = ["app", "site", "docs", "tools"];
    for n in 0..sizes.agents {
        let id = agent_id(n);
        // One in four is a child of the root before it.
        let parent = (n % 4 != 0).then(|| agent_id(n - n % 4));
        let state = if n < 10 { "idle" } else { "ended" };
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
                    if n % 1000 == 0 { "running" } else { "ended" },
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

/// One read: what it is, how long it took, and each statement it ran with its plan.
pub(super) struct Measured {
    pub action: &'static str,
    pub read: String,
    pub took: Duration,
    pub statements: Vec<(String, Duration, String)>,
}

impl Measured {
    /// Whether one of its statements scans `events` or `agent_events` whole.
    pub fn scans_the_log(&self) -> bool {
        self.statements
            .iter()
            .any(|(_, _, plan)| scans_the_log(plan))
    }

    /// Its slowest statement, as SQLite timed it: a read of every agent is one per agent.
    pub fn slowest(&self) -> Duration {
        self.statements
            .iter()
            .map(|(_, took, _)| *took)
            .max()
            .unwrap_or_default()
    }
}

type Traced = Arc<Mutex<Vec<(String, Duration)>>>;

/// Times `read`, with the statements it ran and their plans.
fn measure<T>(
    store: &mut Store,
    traced: &Traced,
    action: &'static str,
    read: String,
    run: impl FnOnce(&Store) -> Result<T>,
) -> Measured {
    traced.lock().unwrap().clear();
    let began = Instant::now();
    run(store).unwrap();
    let took = began.elapsed();
    let ran = std::mem::take(&mut *traced.lock().unwrap());
    let statements = ran
        .into_iter()
        .map(|(sql, took)| {
            let plan = plan_of(&store.connection, &sql);
            (sql, took, plan)
        })
        .collect();
    // The plans' own statements are not the read's.
    traced.lock().unwrap().clear();
    Measured {
        action,
        read,
        took,
        statements,
    }
}

/// `EXPLAIN QUERY PLAN` of one statement, a line per step.
pub(super) fn plan_of(connection: &Connection, sql: &str) -> String {
    let Ok(mut statement) = connection.prepare(&format!("EXPLAIN QUERY PLAN {sql}")) else {
        return String::new();
    };
    statement
        .query_map([], |row| row.get::<_, String>(3))
        .unwrap()
        .map(|detail| detail.unwrap())
        .collect::<Vec<_>>()
        .join("\n")
}

/// Records each statement `store` runs from now on, with its time.
fn trace(store: &mut Store) -> Traced {
    let traced = Traced::default();
    let into = Arc::clone(&traced);
    store
        .connection
        .trace_v2(
            TraceEventCodes::SQLITE_TRACE_PROFILE,
            Some(move |event: TraceEvent<'_>| {
                if let TraceEvent::Profile(statement, took) = event {
                    let sql = statement
                        .expanded_sql()
                        .unwrap_or_else(|| statement.sql().into_owned());
                    into.lock().unwrap().push((sql, took));
                }
            }),
        )
        .unwrap();
    traced
}

fn untrace(store: &mut Store) {
    store
        .connection
        .trace_v2(TraceEventCodes::empty(), None::<fn(TraceEvent<'_>)>)
        .unwrap();
}

/// Each statement `run` ran, with its plan.
fn plans_of(store: &mut Store, run: impl FnOnce(&Store) -> Result<()>) -> Vec<(String, String)> {
    let traced = trace(store);
    run(store).unwrap();
    untrace(store);
    let ran = std::mem::take(&mut *traced.lock().unwrap());
    ran.into_iter()
        .map(|(sql, _)| {
            let plan = plan_of(&store.connection, &sql);
            (sql, plan)
        })
        .collect()
}

fn scans_the_log(plan: &str) -> bool {
    plan.lines().any(|line| {
        let mut words = line.split_whitespace();
        words.next() == Some("SCAN")
            && matches!(words.next(), Some("e" | "events" | "a" | "agent_events"))
    })
}

/// Every read the window's common actions cause, on `store`, timed.
pub(super) fn measure_all(store: &mut Store) -> Vec<Measured> {
    let traced = trace(store);
    let mut all = Vec::new();
    let mut m = |action, read: String, run: &dyn Fn(&Store) -> Result<()>| {
        all.push(measure(store, &traced, action, read, run));
    };
    let ids: Vec<String> = (0..LARGE.agents).map(agent_id).collect();
    let open = "open a session";
    m(open, "agent".into(), &|s| s.agent(OPENED).map(drop));
    m(open, "agent_events_before (a page)".into(), &|s| {
        s.agent_events_before(OPENED, u64::MAX, 101).map(drop)
    });
    m(open, "agent_events (from the start)".into(), &|s| {
        s.agent_events(OPENED, 0, 101).map(drop)
    });
    for (name, limit) in [
        ("agent.usage", 1),
        ("agent.turn_ended", 1),
        ("agent.prompted", 1),
        ("agent.prompted", 50),
        ("agent.asked", 1),
        ("agent.asked", 50),
        ("agent.reported", 1),
        ("agent.pilot_told", 1),
        ("agent.resumed", 1),
        ("agent.message", 200),
    ] {
        m(open, format!("last_agent_events {name} {limit}"), &|s| {
            s.last_agent_events(OPENED, name, limit).map(drop)
        });
    }
    m(open, "last_request_event".into(), &|s| {
        s.last_request_event(OPENED, "agent.requested", 7, None)
            .map(drop)
    });
    m(open, "last_run_end".into(), &|s| {
        s.last_run_end(OPENED).map(drop)
    });
    m(open, "running_runs_of".into(), &|s| {
        s.running_runs_of(&[OPENED.to_owned()]).map(drop)
    });
    let sidebar = "the sidebar";
    m(sidebar, "agents".into(), &|s| s.agents().map(drop));
    m(
        sidebar,
        "last_agent_events agent.asked 1, of every agent".into(),
        &|s| {
            for id in &ids {
                s.last_agent_events(id, "agent.asked", 1)?;
            }
            Ok(())
        },
    );
    m(
        sidebar,
        "last_agent_events agent.usage 1, of every agent".into(),
        &|s| {
            for id in &ids {
                s.last_agent_events(id, "agent.usage", 1)?;
            }
            Ok(())
        },
    );
    m(
        sidebar,
        "last_agent_events agent.reported 1, of every agent".into(),
        &|s| {
            for id in &ids {
                s.last_agent_events(id, "agent.reported", 1)?;
            }
            Ok(())
        },
    );
    m(sidebar, "last_activity_of (the opened tree)".into(), &|s| {
        s.last_activity_of(&ids[..4]).map(drop)
    });
    m(sidebar, "running_runs".into(), &|s| {
        s.running_runs().map(drop)
    });
    let inbox = "the inbox and notifications";
    m(
        inbox,
        "events_named (the inbox's names, from 0)".into(),
        &|s| {
            s.events_named(
                &[
                    "agent.reported",
                    "agent.asked",
                    "agent.failed",
                    "session.following_paused",
                    "vault.asked",
                    "run.agent_folders_unchecked",
                    "run.agent_folders_put_back",
                    "remote.delivery_dropped",
                ],
                0,
            )
            .map(drop)
        },
    );
    m(
        inbox,
        "events_named (session.following_resumed)".into(),
        &|s| s.events_named(&["session.following_resumed"], 0).map(drop),
    );
    m(
        inbox,
        "events_named (approvals and asks, from 0)".into(),
        &|s| {
            s.events_named(
                &[
                    "approval.requested",
                    "approval.forwarded",
                    "vault.asked",
                    "vault.ask_answered",
                    "agent.asked",
                ],
                0,
            )
            .map(drop)
        },
    );
    m(inbox, "events_named (from the last 1000)".into(), &|s| {
        let last = s.last_seq()?;
        s.events_named(&["agent.reported", "agent.failed"], last - 1000)
            .map(drop)
    });
    let settings = "Settings and the vault";
    m(
        settings,
        "last_event_named provider.judge_changed".into(),
        &|s| s.last_event_named("provider.judge_changed").map(drop),
    );
    m(settings, "events_named (vault asks)".into(), &|s| {
        s.events_named(
            &["vault.asked", "vault.ask_joined", "vault.ask_answered"],
            0,
        )
        .map(drop)
    });
    m(settings, "events_named (connection reviews)".into(), &|s| {
        s.events_named(&["connection.review_waits", "connection.review_done"], 0)
            .map(drop)
    });
    let usage = "Usage";
    m(usage, "workspace_branches (every project)".into(), &|s| {
        s.workspace_branches(None).map(drop)
    });
    m(usage, "workspace_branches (one project)".into(), &|s| {
        s.workspace_branches(Some("app")).map(drop)
    });
    let watch = "a window reconnecting";
    m(watch, "last_seq".into(), &|s| s.last_seq().map(drop));
    m(watch, "events_after (the last 100)".into(), &|s| {
        let last = s.last_seq()?;
        s.events_after(last - 100, 500).map(drop)
    });
    untrace(store);
    all
}

/// The measures as a table, each statement's plan beneath its read.
pub(super) fn table(measured: &[Measured]) -> String {
    let mut out = String::from(
        "| action | read | ms | slowest statement, ms | scans |\n|---|---|---:|---:|---|\n",
    );
    for one in measured {
        out.push_str(&format!(
            "| {} | {} | {:.1} | {:.1} | {} |\n",
            one.action,
            one.read,
            one.took.as_secs_f64() * 1000.0,
            one.slowest().as_secs_f64() * 1000.0,
            if one.scans_the_log() { "yes" } else { "" }
        ));
    }
    out.push_str("\nPlans:\n");
    for one in measured {
        let mut seen = HashSet::new();
        for (sql, _, plan) in &one.statements {
            if seen.insert(plan.clone()) {
                let sql: String = sql.split_whitespace().collect::<Vec<_>>().join(" ");
                out.push_str(&format!("- {}: `{}`\n", one.read, sql));
                for line in plan.lines() {
                    out.push_str(&format!("    {line}\n"));
                }
            }
        }
    }
    out
}

/// A user's message sent while the window reads, both through one lock around the store. The
/// daemon runs its requests on one thread (`locks.rs`): a request answering the window holds
/// that thread, and the store, for all its reads, and a message sent meanwhile waits for it to
/// end. How long the message waited, how long its write took, and what the WAL did meanwhile.
pub(super) struct Sent {
    pub waits: Vec<Duration>,
    pub writes: Vec<Duration>,
    pub refreshes: usize,
    pub wal_before: u64,
    pub wal_after: u64,
    pub checkpoint: Duration,
}

fn percentile(sorted: &[Duration], p: usize) -> f64 {
    sorted[(sorted.len() - 1) * p / 100].as_secs_f64() * 1000.0
}

impl Sent {
    pub fn line(&self) -> String {
        let mut waits = self.waits.clone();
        let mut writes = self.writes.clone();
        waits.sort();
        writes.sort();
        format!(
            "{} messages while the window refreshed {} times: waited p50 {:.1} ms, p95 {:.1} ms, \
             max {:.1} ms; write p50 {:.1} ms, p95 {:.1} ms, max {:.1} ms; WAL {} KiB before, \
             {} KiB after; a passive checkpoint then {:.1} ms",
            writes.len(),
            self.refreshes,
            percentile(&waits, 50),
            percentile(&waits, 95),
            percentile(&waits, 100),
            percentile(&writes, 50),
            percentile(&writes, 95),
            percentile(&writes, 100),
            self.wal_before / 1024,
            self.wal_after / 1024,
            self.checkpoint.as_secs_f64() * 1000.0,
        )
    }
}

/// `messages` user's messages to the opened session, one every 20 ms, while the window refreshes
/// what it shows: the opened session's page, the sidebar's marks, the inbox, the judge, Usage,
/// all read in one hold of the store, then the window's quiet of 40 ms (`QUIET` of its link)
/// before the next.
pub(super) fn send_while_reading(store: Store, path: &Path, messages: usize) -> Sent {
    use std::sync::atomic::{AtomicBool, AtomicUsize};
    let wal = || std::fs::metadata(path.with_extension("db-wal")).map_or(0, |m| m.len());
    let wal_before = wal();
    let store = Arc::new(Mutex::new(store));
    let done = Arc::new(AtomicBool::new(false));
    let refreshes = Arc::new(AtomicUsize::new(0));
    let reader = {
        let (store, done, refreshes) = (
            Arc::clone(&store),
            Arc::clone(&done),
            Arc::clone(&refreshes),
        );
        std::thread::spawn(move || {
            let ids: Vec<String> = (0..LARGE.agents).map(agent_id).collect();
            let refresh = |s: &Store| -> Result<()> {
                s.agent_events_before(OPENED, u64::MAX, 101)?;
                for name in [
                    "agent.usage",
                    "agent.asked",
                    "agent.reported",
                    "agent.prompted",
                ] {
                    s.last_agent_events(OPENED, name, 1)?;
                }
                for id in ids.iter().step_by(8) {
                    s.last_agent_events(id, "agent.asked", 1)?;
                }
                s.last_activity_of(&ids[..4])?;
                s.events_named(&["agent.reported", "vault.asked"], 0)?;
                s.last_event_named("provider.judge_changed")?;
                s.workspace_branches(None)?;
                Ok(())
            };
            while !done.load(Ordering::Relaxed) {
                refresh(&store.lock().unwrap()).unwrap();
                refreshes.fetch_add(1, Ordering::Relaxed);
                std::thread::sleep(Duration::from_millis(40));
            }
        })
    };
    let (mut waits, mut writes) = (Vec::new(), Vec::new());
    for n in 0..messages {
        std::thread::sleep(Duration::from_millis(20));
        let asked = Instant::now();
        let mut held = store.lock().unwrap();
        let locked = Instant::now();
        let delivery = crate::approval::Delivery {
            id: format!("sent-{n}"),
            agent: OPENED.into(),
            kind: "user".into(),
            body: "Please look at the failing step again.".into(),
            urgency: crate::approval::BETWEEN_TURNS.into(),
            state: "queued".into(),
            created_at: 0,
            sent_at: None,
            images: Vec::new(),
            typed: None,
            commands: Vec::new(),
        };
        held.deliver(&delivery).unwrap().unwrap();
        drop(held);
        waits.push(locked - asked);
        writes.push(locked.elapsed());
    }
    done.store(true, Ordering::Relaxed);
    reader.join().unwrap();
    let wal_after = wal();
    let store = store.lock().unwrap();
    let began = Instant::now();
    store
        .connection
        .query_row("PRAGMA wal_checkpoint(PASSIVE)", [], |_| Ok(()))
        .unwrap();
    Sent {
        waits,
        writes,
        refreshes: refreshes.load(Ordering::Relaxed),
        wal_before,
        wal_after,
        checkpoint: began.elapsed(),
    }
}

/// The large store, measured: run on demand (`cargo test -p flottille-core --lib
/// large_store_measures -- --ignored --nocapture`), it writes the table the pull request gives.
#[test]
#[ignore = "builds a 2 M-event store: a measure, run on demand"]
fn large_store_measures() {
    let dir = tempfile::tempdir().unwrap();
    let began = Instant::now();
    let (mut store, opened) = generate(&dir.path().join("flottille.db"), &LARGE);
    println!(
        "generated in {:.1} s, opened (migrations) in {:.1} s",
        (began.elapsed() - opened).as_secs_f64(),
        opened.as_secs_f64()
    );
    let measured = measure_all(&mut store);
    println!("{}", table(&measured));
    let sent = send_while_reading(store, &dir.path().join("flottille.db"), 50);
    println!("{}", sent.line());
}

/// Each statement the window's common actions run (opening a session first) stays under 10 ms
/// on a store of 200,000 events, as it does on one of millions: none walks the log.
#[test]
fn opening_a_session_s_reads_stay_fast_on_a_large_store() {
    let dir = tempfile::tempdir().unwrap();
    let (mut store, _) = generate(&dir.path().join("flottille.db"), &SMALL);
    let measured = measure_all(&mut store);
    let slow: Vec<_> = measured
        .iter()
        .filter(|one| one.scans_the_log() || one.slowest() > Duration::from_millis(10))
        .map(|one| format!("{} / {}: {:?}", one.action, one.read, one.slowest()))
        .collect();
    assert!(slow.is_empty(), "{}\n{}", slow.join("\n"), table(&measured));
}

/// Each statement of `plans` reads the log through an index, never whole.
fn assert_indexed(plans: &[(String, String)], count: usize) {
    assert_eq!(plans.len(), count, "{plans:#?}");
    for (sql, plan) in plans {
        assert!(
            plan.contains("USING INDEX") || plan.contains("USING COVERING INDEX"),
            "{sql}\n{plan}"
        );
        assert!(!scans_the_log(plan), "{sql}\n{plan}");
    }
}

#[test]
fn the_reads_of_an_agent_s_events_by_name_use_an_index() {
    let mut store = Store::open_in_memory().unwrap();
    let plans = plans_of(&mut store, |store| {
        store.last_agent_events(OPENED, "agent.asked", 50)?;
        store.last_request_event(OPENED, "agent.requested", 7, None)?;
        Ok(())
    });
    assert_indexed(&plans, 2);
    for (sql, plan) in &plans {
        assert!(plan.contains("agent_events_by_name"), "{sql}\n{plan}");
    }
}

#[test]
fn workspace_branches_reads_no_json_from_the_whole_log() {
    let mut store = Store::open_in_memory().unwrap();
    let plans = plans_of(&mut store, |store| {
        store.workspace_branches(None)?;
        store.workspace_branches(Some("app"))?;
        Ok(())
    });
    let of_events: Vec<_> = plans
        .into_iter()
        .filter(|(sql, _)| sql.contains("FROM events"))
        .collect();
    assert_indexed(&of_events, 2);
    for (sql, plan) in &of_events {
        assert!(plan.contains("events_by_name"), "{sql}\n{plan}");
    }
}

#[test]
fn a_store_from_before_names_its_agent_events() {
    let dir = tempfile::tempdir().unwrap();
    let tiny = Sizes {
        events: 2_000,
        of_agents: 960,
        agents: 8,
        runs: 4,
        deliveries: 4,
        workspaces: 4,
    };
    let (store, _) = generate(&dir.path().join("flottille.db"), &tiny);
    let unnamed: u64 = store
        .connection
        .query_row(
            "SELECT count(*) FROM agent_events a JOIN events e ON e.seq = a.seq \
             WHERE a.name != e.name",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(unnamed, 0);
    let asked = store.last_agent_events(OPENED, "agent.asked", 5).unwrap();
    assert_eq!(asked.len(), 1);
    assert_eq!(asked[0].name, "agent.asked");
}

/// A user's message waits for no slow read of the window: on a store of 200,000 events, nineteen
/// in twenty wait less than 50 ms for the window's refresh to end.
#[test]
fn a_message_sent_while_the_window_reads_waits_for_no_slow_read() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("flottille.db");
    let (store, _) = generate(&path, &SMALL);
    let sent = send_while_reading(store, &path, 50);
    let mut waits = sent.waits.clone();
    waits.sort();
    assert!(percentile(&waits, 95) < 50.0, "{}", sent.line());
}
