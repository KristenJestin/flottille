//! The scenarios of #2481: a machine with more sessions than one answer holds shows them all
//! (`docs/protocol.md`, "What one answer holds"). The window's whole read of a machine
//! (`link::read_once`) in front of a real daemon, with its own temporary HOME and XDG folders and
//! the fake agent, whose store is given many sessions made from one it ran. Invented data. No
//! window opens on a screen.

use crate::common;
use crate::remote::{Machine, pc_and_server_on, signed};

use std::collections::HashSet;
use std::io::{BufRead as _, BufReader, Write as _};
use std::os::unix::net::UnixStream;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use common::User;
use flottille_link::DeviceKey;
use flottille_window::link::{self, Connect};
use rusqlite::{Connection, params};
use serde_json::{Value, json};

const WAIT: Duration = Duration::from_secs(60);

fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_millis() as u64
}

fn store(user: &User) -> Connection {
    let store = Connection::open(user.path("state/flottille/flottille.db")).unwrap();
    store.busy_timeout(Duration::from_secs(10)).unwrap();
    store
}

/// A user whose one session in `atlas`, which the fake agent ran, is at rest: its id.
fn with_a_session(user: &User) -> String {
    let folder = user.path("work/atlas");
    user.git_init(&folder);
    user.call("project.add", json!({"folder": folder, "name": "atlas"}))
        .unwrap();
    let id = user
        .call(
            "agent.start",
            json!({"project": "atlas", "message": "Write the notes of the release"}),
        )
        .unwrap()["agent"]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let deadline = Instant::now() + WAIT;
    while user.call("agent.show", json!({"agent": id})).unwrap()["agent"]["state"] != "idle" {
        assert!(Instant::now() < deadline, "its first turn never ended");
        std::thread::sleep(Duration::from_millis(50));
    }
    id
}

/// `count` live sessions more, copies of `of`, each titled by `title` and with `children` of its
/// own that ended: their ids.
fn add(
    user: &User,
    of: &str,
    prefix: &str,
    count: usize,
    children: usize,
    title: impl Fn(usize) -> String,
) -> Vec<String> {
    let mut store = store(user);
    let writing = store.transaction().unwrap();
    writing
        .execute(
            "CREATE TEMP TABLE one AS SELECT * FROM agents WHERE id = ?1",
            [of],
        )
        .unwrap();
    writing
        .execute("UPDATE one SET native_id = NULL, reopens = 0", [])
        .unwrap();
    // Made one after the other, the last one now.
    let created = now() - count as u64;
    let mut ids = Vec::new();
    for n in 0..count {
        let root = format!("{prefix}{n:04}");
        for child in 0..=children {
            let (id, parent) = match child {
                0 => (root.clone(), None),
                child => (format!("{root}c{child}"), Some(root.clone())),
            };
            writing
                .execute(
                    "UPDATE one SET id = ?1, parent = ?2, depth = ?3, state = ?4, ended_at = ?5, \
                     title = ?6, titled_by = 'agent', created_at = ?7, active_at = ?7, \
                     exchanged_at = ?7",
                    params![
                        id,
                        parent,
                        u64::from(child > 0),
                        if child > 0 { "ended" } else { "idle" },
                        (child > 0).then_some(created),
                        title(n),
                        created + n as u64
                    ],
                )
                .unwrap();
            writing
                .execute("INSERT INTO agents SELECT * FROM one", [])
                .unwrap();
        }
        ids.push(root);
    }
    writing.execute("DROP TABLE one", []).unwrap();
    writing.commit().unwrap();
    ids
}

/// A title so long that about 250 sessions fill an answer.
fn long(n: usize) -> String {
    format!("{n} {}", "the notes of the release ".repeat(160))
}

/// What each answer the window read held: its method and its bytes.
type Read = Arc<Mutex<Vec<(String, usize)>>>;

/// Connections to `user`'s daemon that note what is read; `there`, each request is signed for the
/// machine `server`; `released`, that daemon is one of a version before the pages, which knows no
/// `cursor`.
fn connect(user: &User, there: Option<DeviceKey>, released: bool, read: &Read) -> Connect {
    let daemon = user.connector();
    let read = read.clone();
    let there = Arc::new(there);
    Arc::new(move || {
        let daemon = daemon()?;
        let (window, ours) = UnixStream::pair()?;
        let (read, there) = (read.clone(), there.clone());
        std::thread::spawn(move || {
            let mut answers = BufReader::new(daemon.try_clone().unwrap());
            let mut to = &ours;
            for line in BufReader::new(ours.try_clone().unwrap()).lines() {
                let Ok(line) = line else { return };
                let request: Value = serde_json::from_str(&line).unwrap();
                let method = request["method"].as_str().unwrap().to_owned();
                if released && !request["params"]["cursor"].is_null() {
                    let refused = json!({"id": request["id"], "error": {"code": "invalid-params",
                        "message": "unknown field `cursor`, expected one of `project`, `live`, `ended`"}});
                    writeln!(to, "{refused}").unwrap();
                    continue;
                }
                let line = match &*there {
                    None => line,
                    Some(device) => signed(
                        device,
                        request["id"].as_str().unwrap(),
                        "server",
                        &method,
                        request["params"].clone(),
                    ),
                };
                writeln!(&daemon, "{line}").unwrap();
                let mut answer = String::new();
                answers.read_line(&mut answer).unwrap();
                read.lock().unwrap().push((method, answer.len()));
                if released {
                    let mut given: Value = serde_json::from_str(&answer).unwrap();
                    if let Some(result) = given["result"].as_object_mut() {
                        result.remove("cursor");
                    }
                    answer = format!("{given}\n");
                }
                if to.write_all(answer.as_bytes()).is_err() {
                    return;
                }
            }
        });
        Ok(window)
    })
}

fn read_with(connect: &Connect) -> flottille_window::model::Snapshot {
    link::read_once(connect().unwrap()).unwrap()
}

/// The sessions of `ids` the snapshot does not show.
fn missing(shown: &flottille_window::model::Snapshot, ids: &[String]) -> Vec<String> {
    ids.iter()
        .filter(|id| shown.session(id).is_none())
        .cloned()
        .collect()
}

#[test]
fn a_machine_with_more_sessions_than_one_answer_holds_shows_them_all() {
    let user = User::with_fake_agent();
    let first = with_a_session(&user);
    let ids = add(&user, &first, "s", 400, 0, long);
    let read = Read::default();

    let shown = read_with(&connect(&user, None, false, &read));

    assert_eq!(missing(&shown, &ids), Vec::<String>::new());
    assert!(shown.session(&first).is_some());
    assert_eq!(shown.sessions.len(), ids.len() + 1, "none twice");
    assert_eq!(shown.not_read, Vec::<String>::new());
    assert!(
        read.lock()
            .unwrap()
            .iter()
            .all(|(_, bytes)| *bytes < flottille_link::FRAME_LIMIT)
    );
}

#[test]
fn the_rest_of_a_list_is_asked_for_on_another_machine_too() {
    let (_hub, pc, server) = pc_and_server_on(Machine::new(), User::with_fake_agent());
    let first = with_a_session(&server.user);
    let ids = add(&server.user, &first, "s", 300, 0, long);
    let read = Read::default();

    // The connections are this machine's; what is asked on them is the server's.
    let shown = read_with(&connect(&pc.user, Some(pc.device()), false, &read));

    assert_eq!(missing(&shown, &ids), Vec::<String>::new());
    assert_eq!(shown.not_read, Vec::<String>::new());
}

#[test]
fn a_released_daemon_that_cannot_give_the_rest_says_what_is_missing_in_plain_words() {
    let user = User::with_fake_agent();
    let first = with_a_session(&user);
    let ids = add(&user, &first, "s", 400, 0, long);

    let shown = read_with(&connect(&user, None, true, &Read::default()));

    // Read as before: what one answer held is shown, the oldest first.
    let gone = missing(&shown, &ids);
    assert!(!gone.is_empty() && gone.len() < ids.len());
    assert!(!gone.contains(&ids[0]));
    assert_eq!(
        shown.not_read,
        [
            "The sessions started last are not all shown: the Flottille of that machine is too old \
             to give them. Update it there to see them all."
        ]
    );
}

#[test]
fn a_session_that_starts_or_ends_between_two_pages_is_listed_once_and_none_is_missed() {
    let user = User::with_fake_agent();
    let first = with_a_session(&user);
    let mut ids = add(&user, &first, "s", 400, 0, long);
    ids.push(first.clone());
    let store = store(&user);
    let set = |id: &str, state: &str| {
        store
            .execute(
                "UPDATE agents SET state = ?2, ended_at = ?3 WHERE id = ?1",
                params![id, state, (state == "ended").then(now)],
            )
            .unwrap();
    };
    set(&ids[2], "ended");
    let page = |cursor: &str| {
        let answer = user
            .call(
                "agent.list",
                json!({"live": true, "ended": 50, "cursor": cursor}),
            )
            .unwrap();
        let ids: Vec<String> = answer["agents"]
            .as_array()
            .unwrap()
            .iter()
            .map(|agent| agent["id"].as_str().unwrap().to_owned())
            .collect();
        assert_eq!(answer["more"] == true, answer["cursor"].is_string());
        (ids, answer["cursor"].as_str().map(str::to_owned))
    };

    let (mut listed, mut cursor) = page("");
    assert!(cursor.is_some() && !listed.contains(&ids[398]));
    // One given and one not given yet end, one that had ended goes on, and one starts.
    set(&ids[0], "ended");
    set(&ids[398], "ended");
    set(&ids[2], "idle");
    ids.extend(add(&user, &first, "t", 1, 0, long));
    while let Some(after) = cursor {
        let (more, next) = page(&after);
        listed.extend(more);
        cursor = next;
    }

    let once: HashSet<&String> = listed.iter().collect();
    assert_eq!(once.len(), listed.len(), "none twice");
    assert_eq!(once, ids.iter().collect(), "none missing");
}

#[test]
fn the_other_lists_of_a_machine_are_read_whole_too() {
    let user = User::with_fake_agent();
    let agent = with_a_session(&user);
    let heavy = "a line of what it says, as long as they come. ".repeat(150);
    let mut store = store(&user);
    let writing = store.transaction().unwrap();
    for n in 0..200 {
        writing
            .execute(
                "INSERT INTO notifications (at, kind, source, session, project, title, excerpt) \
                 VALUES (?1, 'report', ?2, ?3, 'atlas', ?4, ?5)",
                params![
                    now(),
                    format!("event:9{n:05}"),
                    agent,
                    format!("Report {n}"),
                    heavy
                ],
            )
            .unwrap();
        writing
            .execute(
                "INSERT INTO workspaces (project, name, branch, folder, project_folder, \
                 created_at, variables, repositories, ready_at) \
                 VALUES ('atlas', ?1, ?2, ?3, '/data/atlas', ?4, '{}', '[]', ?4)",
                params![
                    format!("w{n:03}"),
                    format!("feat/{n}-{heavy}"),
                    format!("/data/workspaces/w{n:03}"),
                    now()
                ],
            )
            .unwrap();
        writing
            .execute(
                "INSERT INTO subscriptions (id, agent, source, target, events, from_whom, seen, \
                 created_at, expires_at) \
                 VALUES (?1, ?2, 'timer', ?3, '[]', 'anyone', '{}', ?4, ?5)",
                params![
                    format!("sub{n:03}"),
                    agent,
                    json!({"why": heavy}).to_string(),
                    now(),
                    now() + 86_400_000
                ],
            )
            .unwrap();
    }
    writing.commit().unwrap();
    let read = Read::default();

    let shown = read_with(&connect(&user, None, false, &read));

    assert_eq!(shown.not_read, Vec::<String>::new());
    assert_eq!(shown.workspaces.len(), 200);
    let bell: Vec<u64> = shown.bell.iter().map(|row| row.id).collect();
    assert!(bell.len() >= 200);
    assert!(bell.is_sorted(), "oldest first, as one answer gives them");
    let asked = |method: &str| {
        let read = read.lock().unwrap();
        read.iter().filter(|(asked, _)| asked == method).count()
    };
    for method in ["workspace.list", "notifications.list", "subscription.list"] {
        assert!(asked(method) > 1, "{method} asked for the rest");
    }
}

#[test]
fn the_command_line_lists_every_session_too() {
    let user = User::with_fake_agent();
    let first = with_a_session(&user);
    let ids = add(&user, &first, "s", 400, 0, long);

    let said = user.run(&["agent", "list"]);
    let json = user.run(&["agent", "list", "--json"]);

    let said = String::from_utf8_lossy(&said.stdout).into_owned();
    assert!(ids.iter().all(|id| said.contains(&format!("agent {id}"))));
    let listed: Value = serde_json::from_slice(&json.stdout).unwrap();
    assert_eq!(listed["agents"].as_array().unwrap().len(), ids.len() + 1);
    assert_eq!(listed["more"], false);
    assert!(
        listed["agents"][0]
            .as_object()
            .unwrap()
            .contains_key("workspace")
    );
}

/// The bytes a read of a machine takes, for 50, 200 and 500 live sessions as they come: three
/// children that ended each, a ticket and its pull request in hand. Printed (`--nocapture`).
#[test]
fn a_refresh_of_200_live_sessions_reads_the_list_in_one_answer() {
    for sessions in [50usize, 200, 500] {
        let user = User::with_fake_agent();
        let first = with_a_session(&user);
        let ids = add(&user, &first, "s", sessions, 3, |n| {
            format!("Move the export of the invoices to the new store, part {n}")
        });
        let db = store(&user);
        for id in &ids {
            let subject = json!({"kind": "ticket", "key": "#512", "from": "the workspace's linked ticket",
                "title": "The export of the invoices fails on a long month", "last": null,
                "url": "https://github.com/acme/atlas/issues/512",
                "pull_request": {"key": "#530", "repository": "acme/atlas", "state": "open",
                    "title": "fix(export): read the invoices by pages", "checks": "passing",
                    "url": "https://github.com/acme/atlas/pull/530"}});
            db.execute(
                "INSERT INTO agent_subjects (agent, held, shown) VALUES (?1, '{}', ?2)",
                params![id, subject.to_string()],
            )
            .unwrap();
        }
        let row = |id: &str, params: Value| {
            let listed = user.call("agent.list", params).unwrap();
            let rows = listed["agents"].as_array().unwrap();
            rows.iter()
                .find(|row| row["id"] == id)
                .map_or(0, |row| row.to_string().len())
        };
        println!(
            "{sessions} sessions: a session's row {} bytes, a child's {} bytes",
            row("s0000", json!({"live": true})),
            row("s0000c1", json!({"live": true}))
        );
        if sessions == 50 {
            let listed = user.call("agent.list", json!({"live": true})).unwrap();
            println!("{}", listed["agents"][1]);
        }
        let read = Read::default();
        let connect = connect(&user, None, false, &read);
        let shown = read_with(&connect);
        let read = read.lock().unwrap();
        let mut methods: Vec<&String> = read.iter().map(|(method, _)| method).collect();
        methods.sort();
        methods.dedup();
        for method in methods {
            let answers = || read.iter().filter(|(asked, _)| asked == method);
            println!(
                "{sessions} sessions, {method}: {} answers, {} bytes",
                answers().count(),
                answers().map(|(_, bytes)| bytes).sum::<usize>()
            );
        }
        assert_eq!(missing(&shown, &ids), Vec::<String>::new());
        if sessions == 200 {
            let lists = read.iter().filter(|(asked, _)| asked == "agent.list");
            assert_eq!(lists.count(), 1);
        }
    }
}
