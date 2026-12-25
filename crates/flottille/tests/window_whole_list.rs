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
use flottille_window::state::AgentState;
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

/// What is said of a released daemon's cut list.
const TOO_OLD: &str = "Some sessions are not shown: the Flottille of that machine is too old to \
                       give them all. Update it there to see them.";

/// What each answer the window read held: its method and its bytes.
pub(crate) type Read = Arc<Mutex<Vec<(String, usize)>>>;

/// Connections to `user`'s daemon that note what is read; `there`, each request is signed for the
/// machine `server`; `released`, that daemon is one of a version before the pages, which knows no
/// `cursor`, and before #2485, which knows no `needs_user`.
pub(crate) fn connect(
    user: &User,
    there: Option<DeviceKey>,
    released: bool,
    read: &Read,
) -> Connect {
    let daemon = user.connector();
    let read = read.clone();
    let there = Arc::new(there);
    Arc::new(move || {
        let daemon = daemon()?;
        let (window, ours) = UnixStream::pair()?;
        let (read, there) = (read.clone(), there.clone());
        std::thread::spawn(move || carry(ours, daemon, (*there).as_ref(), released, &read));
        Ok(window)
    })
}

/// Carries each request `ours` sends to `daemon`, and its answer back, as [`connect`] says.
fn carry(
    ours: UnixStream,
    daemon: UnixStream,
    there: Option<&DeviceKey>,
    released: bool,
    read: &Read,
) {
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
        if released && !request["params"]["needs_user"].is_null() {
            let refused = json!({"id": request["id"], "error": {"code": "invalid-params",
                "message": "unknown field `needs_user`, expected one of `project`, `ended`, `before`"}});
            writeln!(to, "{refused}").unwrap();
            continue;
        }
        let line = match there {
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
}

pub(crate) fn read_with(connect: &Connect) -> flottille_window::model::Snapshot {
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
    assert_eq!(shown.not_read, [TOO_OLD]);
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

/// A user with `sessions` live sessions as they come: three children that ended each, a ticket and
/// its pull request in hand. The ids of the sessions.
fn as_they_come(sessions: usize) -> (User, Vec<String>) {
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
    (user, ids)
}

/// The bytes a read of a machine takes, for 50, 200 and 500 live sessions as they come: three
/// children that ended each, a ticket and its pull request in hand. Printed (`--nocapture`).
#[test]
fn a_refresh_of_200_live_sessions_reads_the_list_in_one_answer() {
    for sessions in [50usize, 200, 500] {
        let (user, ids) = as_they_come(sessions);
        let row = |id: &str, params: Value| {
            let listed = user.call("agent.list", params).unwrap();
            let rows = listed["agents"].as_array().unwrap();
            rows.iter()
                .find(|row| row["id"] == id)
                .map_or(0, |row| row.to_string().len())
        };
        // A row says what it shows, no more: the fields that are null are left out of the pages.
        let short = |id: &str| row(id, json!({"live": true, "cursor": ""}));
        assert!(short("s0000") < 1_000, "{} bytes", short("s0000"));
        assert!(short("s0000c1") < 650, "{} bytes", short("s0000c1"));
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

/// The ids of the list `method`, its items under `key`, read page by page from the daemon, and how
/// many pages it took.
fn walked(user: &User, method: &str, key: &str, id: &str) -> (Vec<Value>, usize) {
    let (mut ids, mut pages, mut params) = (Vec::new(), 0, json!({}));
    loop {
        let answer = user.call(method, params).unwrap();
        pages += 1;
        ids.extend(
            answer[key]
                .as_array()
                .unwrap()
                .iter()
                .map(|item| item[id].clone()),
        );
        if answer["more"] == false {
            return (ids, pages);
        }
        params = json!({"cursor": answer["cursor"]});
    }
}

#[test]
fn the_requests_the_vault_asks_the_runs_and_the_bots_are_given_by_pages() {
    let user = User::with_fake_agent();
    let agent = with_a_session(&user);
    let bot = user
        .call(
            "bot.create",
            json!({"name": "Bea", "look": {"colour": "#3b82f6"}, "role": ""}),
        )
        .unwrap()["bot"]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let heavy = "a line of what it says, as long as they come. ".repeat(150);
    let mut store = store(&user);
    let writing = store.transaction().unwrap();
    writing
        .execute(
            "CREATE TEMP TABLE one AS SELECT * FROM bots WHERE id = ?1",
            [&bot],
        )
        .unwrap();
    for n in 0..200 {
        writing
            .execute(
                "INSERT INTO approval_requests (agent, tool, arguments, shown, reasons, sensitive, \
                 identity, held_by, forwards, state, created_at) \
                 VALUES (?1, 'run', '{}', '{}', ?2, 0, ?3, 'user', '[]', 'pending', ?4)",
                params![agent, json!([heavy]).to_string(), format!("run {n}"), now()],
            )
            .unwrap();
        writing
            .execute(
                "INSERT INTO events (at, name, data) VALUES (?1, 'vault.asked', ?2)",
                params![
                    now(),
                    json!({"agent": agent, "project": "atlas", "name": format!("key-{n}"),
                        "why": heavy})
                    .to_string()
                ],
            )
            .unwrap();
        writing
            .execute(
                "INSERT INTO runs (id, agent, line, folder, state, started_at, output, project) \
                 VALUES (?1, ?2, ?3, '/data/atlas', 'running', ?4, '', 'atlas')",
                params![format!("r{n:03}"), agent, heavy, now()],
            )
            .unwrap();
        writing
            .execute(
                "UPDATE one SET id = ?1, name = ?2, role = ?3, is_default = 0",
                params![format!("b{n:03}"), format!("Bot {n}"), heavy],
            )
            .unwrap();
        writing
            .execute("INSERT INTO bots SELECT * FROM one", [])
            .unwrap();
    }
    writing.execute("DROP TABLE one", []).unwrap();
    writing.commit().unwrap();

    for (method, key, id, count) in [
        ("approval.list", "requests", "number", 200),
        ("vault.asks", "asks", "ask", 200),
        ("run.list", "commands", "run", 200),
        ("bot.list", "bots", "id", 201),
    ] {
        let (ids, pages) = walked(&user, method, key, id);
        assert!(pages > 1, "{method} gave its rest");
        let once: HashSet<String> = ids.iter().map(Value::to_string).collect();
        assert_eq!((ids.len(), once.len()), (count, count), "{method}");
    }
}

#[test]
fn a_cursor_that_is_no_place_of_a_list_is_refused_in_words() {
    let user = User::with_fake_agent();
    for method in [
        "agent.list",
        "approval.list",
        "bot.list",
        "notifications.list",
        "run.list",
        "subscription.list",
        "vault.asks",
        "workspace.list",
    ] {
        let (code, why) = user
            .call(method, json!({"cursor": "the rest"}))
            .unwrap_err();
        assert_eq!(code, "invalid-params", "{method}");
        assert_eq!(
            why, "there is no page after `the rest`: give the `cursor` of the answer before",
            "{method}"
        );
    }
}

/// A user with 300 live sessions, then 60 that ended one after the other: the ids of those.
fn with_many_ended(user: &User) -> Vec<String> {
    let first = with_a_session(user);
    add(user, &first, "s", 300, 0, long);
    let ended = add(user, &first, "t", 60, 0, |n| format!("Notes, part {n}"));
    let store = store(user);
    for (n, id) in ended.iter().enumerate() {
        store
            .execute(
                "UPDATE agents SET state = 'ended', ended_at = ?2 WHERE id = ?1",
                params![id, now() + n as u64],
            )
            .unwrap();
    }
    ended
}

#[test]
fn the_ended_group_of_another_machine_holds_the_latest_whatever_runs_there() {
    let user = User::with_fake_agent();
    let ended = with_many_ended(&user);

    let read = link::read_ended(&connect(&user, None, false, &Read::default()), WAIT).unwrap();
    assert_eq!(read.not_read, Vec::<String>::new());
    assert_eq!(read.sessions.len(), link::ENDED_THERE);
    assert_eq!(missing(&read, &ended[10..]), Vec::<String>::new());

    // A released daemon gives the newest of every agent, and the group says it may not be all.
    let read = link::read_ended(&connect(&user, None, true, &Read::default()), WAIT).unwrap();
    assert_eq!(read.not_read, [TOO_OLD]);
    assert_eq!(missing(&read, &ended[10..]), Vec::<String>::new());
}

#[test]
fn the_command_line_says_what_a_released_daemon_cannot_give() {
    let user = User::with_fake_agent();
    let first = with_a_session(&user);
    let ids = add(&user, &first, "s", 400, 0, long);
    // A daemon of before the pages in the place of this one's socket.
    let socket = user.path("runtime/flottille/daemon.sock");
    let behind = user.path("runtime/flottille/behind.sock");
    std::fs::rename(&socket, &behind).unwrap();
    let listener = std::os::unix::net::UnixListener::bind(&socket).unwrap();
    let daemon = behind.clone();
    std::thread::spawn(move || {
        for client in listener.incoming() {
            let (Ok(client), Ok(daemon)) = (client, UnixStream::connect(&daemon)) else {
                return;
            };
            std::thread::spawn(move || carry(client, daemon, None, true, &Read::default()));
        }
    });

    let listed = user.run(&["agent", "list"]);
    std::fs::rename(&behind, &socket).unwrap();

    let said = String::from_utf8_lossy(&listed.stdout).into_owned();
    assert!(listed.status.success());
    // The newest, as before.
    assert!(said.contains(&format!("agent {}", ids[399])));
    assert!(!said.contains(&format!("agent {}", ids[0])));
    assert_eq!(
        String::from_utf8_lossy(&listed.stderr).trim(),
        format!("flottille: {TOO_OLD}")
    );
}

#[test]
fn a_long_history_is_listed_whole_by_the_command_line() {
    let user = User::with_fake_agent();
    let first = with_a_session(&user);
    // More than a page reads of the store at once.
    let ids = add(&user, &first, "s", 1_100, 1, |n| format!("Notes {n}"));

    let listed = user.run(&["agent", "list", "--project", "atlas", "--json"]);

    let listed: Value = serde_json::from_slice(&listed.stdout).unwrap();
    let once: HashSet<&str> = listed["agents"]
        .as_array()
        .unwrap()
        .iter()
        .map(|agent| agent["id"].as_str().unwrap())
        .collect();
    assert_eq!(
        listed["agents"].as_array().unwrap().len(),
        2 * ids.len() + 1
    );
    assert_eq!(once.len(), 2 * ids.len() + 1);
}

/// The session `id` asked the user a question that waits for its answer.
fn asks_the_user(user: &User, id: &str) {
    let store = store(user);
    let asked = json!({"agent": id, "to": "user", "question": "Which port does it take?"});
    store
        .execute(
            "INSERT INTO events (at, name, data) VALUES (?1, 'agent.asked', ?2)",
            params![now(), asked.to_string()],
        )
        .unwrap();
    store
        .execute(
            "INSERT INTO agent_events (seq, agent, name) VALUES (?1, ?2, 'agent.asked')",
            params![store.last_insert_rowid(), id],
        )
        .unwrap();
    store
        .execute(
            "UPDATE agents SET waiting_on_answer = 1 WHERE id = ?1",
            [id],
        )
        .unwrap();
}

/// The sessions the window marks as needing the user, in the order of their ids.
fn needing(shown: &flottille_window::model::Snapshot) -> Vec<String> {
    let mut ids: Vec<String> = shown
        .sessions
        .iter()
        .filter(|session| session.mark == Some(AgentState::NeedsYou))
        .map(|session| session.id.clone())
        .collect();
    ids.sort();
    ids
}

/// The answers to `agent.trees` among what was read, and their bytes.
fn trees_read(read: &Read) -> (usize, usize) {
    let read = read.lock().unwrap();
    let trees = read.iter().filter(|(method, _)| method == "agent.trees");
    trees.fold((0, 0), |(count, bytes), (_, one)| (count + 1, bytes + one))
}

/// What the daemon spent on the `agent.trees` it answered, once its timings hold `count` of them
/// (a line is written after its answer): their store accesses, and in ms the lock held and the
/// whole of it.
fn spent(user: &User, count: usize) -> (u64, f64, f64) {
    let file = user.path("state/flottille/timings.jsonl");
    let deadline = Instant::now() + WAIT;
    loop {
        let lines: Vec<Value> = std::fs::read_to_string(&file)
            .unwrap_or_default()
            .lines()
            .filter_map(|line| serde_json::from_str(line).ok())
            .filter(|line: &Value| line["method"] == "agent.trees")
            .collect();
        if lines.len() >= count {
            let sum = |key: &str| -> f64 { lines.iter().filter_map(|l| l[key].as_f64()).sum() };
            return (
                sum("store_accesses") as u64,
                sum("lock_held_ms"),
                sum("total_ms"),
            );
        }
        assert!(Instant::now() < deadline, "{count} lines never came");
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// #2485: what a refresh reads to know who needs the user, for 50, 200 and 500 live sessions, one
/// in ten asking: as a released window or daemon reads it, then as it is read now. The bytes and
/// what the daemon spends are printed (`--nocapture`).
#[test]
fn a_refresh_of_200_live_sessions_reads_what_needs_the_user_in_one_answer() {
    for sessions in [50usize, 200, 500] {
        let (user, ids) = as_they_come(sessions);
        let mut asking: Vec<String> = ids.iter().step_by(10).cloned().collect();
        asking.sort();
        for id in &asking {
            asks_the_user(&user, id);
        }
        user.call("developer.set", json!({"timings": true}))
            .unwrap();

        let (before, after) = (Read::default(), Read::default());
        let shown = read_with(&connect(&user, None, true, &before));
        // Such a daemon's list is cut at one answer, before the 500 (#2481).
        let mut listed = asking.clone();
        listed.retain(|id| shown.session(id).is_some());
        assert_eq!(needing(&shown), listed);
        let (pages, bytes) = trees_read(&before);
        let was = spent(&user, pages);
        println!(
            "{sessions} sessions, before: {pages} answers, {bytes} bytes; the daemon: {} store \
             accesses, lock held {:.1} ms, {:.1} ms in all",
            was.0, was.1, was.2
        );

        let shown = read_with(&connect(&user, None, false, &after));
        assert_eq!(needing(&shown), asking, "the marks do not change");
        let (count, bytes) = trees_read(&after);
        let now = spent(&user, pages + count);
        println!(
            "{sessions} sessions, after: {count} answers, {bytes} bytes; the daemon: {} store \
             accesses, lock held {:.1} ms, {:.1} ms in all",
            now.0 - was.0,
            now.1 - was.1,
            now.2 - was.2
        );
        assert_eq!(count, 1);
        assert!(bytes < 100 + 20 * asking.len(), "{bytes} bytes");
    }
}

/// A session whose child, which ended, leads another that asks the user (`l0000`); one led by a
/// session that ended, which asks too (`n0000`); one whose live child's request waits for the user
/// (`q0000`); and others that need nothing. Those that need the user.
fn with_led_sessions(user: &User) -> [&'static str; 4] {
    let first = with_a_session(user);
    for (prefix, children) in [("e", 0), ("l", 0), ("m", 0), ("n", 0), ("q", 1), ("s", 1)] {
        add(user, &first, prefix, 1, children, |_| {
            format!("Session {prefix}")
        });
    }
    let store = store(user);
    let leads = |launcher: &str, led: &str| {
        store
            .execute(
                "UPDATE agents SET led = 1, launched_by = ?1 WHERE id = ?2",
                [launcher, led],
            )
            .unwrap();
    };
    leads("s0000c1", "l0000");
    leads("s0000", "m0000");
    leads("e0000", "n0000");
    store
        .execute(
            "UPDATE agents SET state = 'ended', ended_at = ?1 WHERE id = 'e0000'",
            [now()],
        )
        .unwrap();
    store
        .execute(
            "UPDATE agents SET state = 'idle', ended_at = NULL WHERE id = 'q0000c1'",
            [],
        )
        .unwrap();
    store
        .execute(
            "INSERT INTO approval_requests (agent, tool, arguments, shown, reasons, sensitive, \
             identity, held_by, forwards, state, created_at) \
             VALUES ('q0000c1', 'run', '{}', '{}', '[]', 0, 'run 1', 'user', '[]', 'pending', ?1)",
            [now()],
        )
        .unwrap();
    asks_the_user(user, "l0000");
    asks_the_user(user, "n0000");
    ["l0000", "n0000", "q0000", "s0000"]
}

/// The rows the window marks for [`with_led_sessions`]: those, and the row of the session that
/// ended, which carries the mark of the one it launched.
const MARKED: [&str; 5] = ["e0000", "l0000", "n0000", "q0000", "s0000"];

#[test]
fn a_led_session_that_asks_the_user_is_still_said() {
    let user = User::with_fake_agent();
    with_led_sessions(&user);

    let shown = read_with(&connect(&user, None, false, &Read::default()));
    let before = read_with(&connect(&user, None, true, &Read::default()));

    // The session, and the one whose agents lead it.
    assert_eq!(needing(&shown), MARKED);
    assert_eq!(needing(&before), MARKED, "as the whole trees say it");
    assert_eq!(shown.not_read, Vec::<String>::new());
}

#[test]
fn what_needs_the_user_is_read_the_same_on_another_machine() {
    let (_hub, pc, server) = pc_and_server_on(Machine::new(), User::with_fake_agent());
    with_led_sessions(&server.user);
    let read = Read::default();

    let shown = read_with(&connect(&pc.user, Some(pc.device()), false, &read));

    assert_eq!(needing(&shown), MARKED);
    assert_eq!(trees_read(&read).0, 1);
}

#[test]
fn a_released_daemon_is_asked_for_its_trees_as_before() {
    let user = User::with_fake_agent();
    let first = with_a_session(&user);
    let ids = add(&user, &first, "s", 45, 0, |n| format!("Notes, part {n}"));
    // One of the first page of trees and one of the last.
    let asking = [ids[0].clone(), ids[44].clone()];
    for id in &asking {
        asks_the_user(&user, id);
    }
    let read = Read::default();

    let shown = read_with(&connect(&user, None, true, &read));

    assert_eq!(needing(&shown), asking);
    assert_eq!(trees_read(&read).0, 3, "46 roots, 20 a page");
    assert_eq!(shown.not_read, Vec::<String>::new());
}

#[test]
fn what_needs_the_user_is_asked_of_the_live_sessions_of_a_project_alone() {
    let user = User::with_fake_agent();
    let asking = with_led_sessions(&user);
    let ask = |params: Value| user.call("agent.trees", params);

    let atlas = ask(json!({"needs_user": true, "project": "atlas"})).unwrap();
    assert_eq!(atlas, json!({"sessions": asking}));
    let other = ask(json!({"needs_user": true, "project": "other"})).unwrap();
    assert_eq!(other, json!({"sessions": []}));
    for more in [json!({"ended": true}), json!({"before": "s0000"})] {
        let mut params = more;
        params["needs_user"] = true.into();
        assert_eq!(ask(params).unwrap_err().0, "invalid-params");
    }
}
