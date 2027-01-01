//! Every session of a bot (#2689, `docs/bots.md`, "All its sessions"): `bot.sessions` lists those at
//! work, those that wait for the user, those at rest and those that ended, each with the task it is for
//! or none. Against the real daemon with the fake ACP agent and temporary XDG folders.

use crate::common;

use std::time::{Duration, Instant};

use common::User;
use common::mcp::{Mcp, server_of};
use rusqlite::{Connection, params};
use serde_json::{Value, json};

fn user() -> User {
    let user = User::with_fake_agent();
    user.fake_script(json!({"turns": [
        {"when": "Fix the login.", "do": [{"hold": "release"}, {"say": "Fixed."}]},
        {"when": "Write the export.", "do": [{"say": "Written."}]}
    ]}));
    let folder = user.path("work/app");
    user.git_init(&folder);
    std::fs::write(folder.join("README.md"), "app\n").unwrap();
    user.git(&folder, &["add", "."]);
    user.git(&folder, &["commit", "--quiet", "-m", "start"]);
    user.call("project.add", json!({"folder": folder, "name": "app"}))
        .unwrap();
    user
}

fn eventually(what: &str, check: impl Fn() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(20);
    while !check() {
        assert!(Instant::now() < deadline, "{what} never happened");
        std::thread::sleep(Duration::from_millis(25));
    }
}

fn is(user: &User, id: &str, state: &str) -> bool {
    user.call("agent.show", json!({"agent": id})).unwrap()["agent"]["state"] == state
}

/// The bot Ada, in Full, once it answered its first message: its id and its MCP session.
fn ada(user: &User) -> (String, Mcp) {
    let made = user
        .call(
            "bot.create",
            json!({"name": "Ada", "look": {"colour": "#3b82f6"}, "mode": "full"}),
        )
        .unwrap();
    let id = made["bot"]["id"].as_str().unwrap().to_owned();
    let opened = user.received_requests("session/new").len();
    user.call("bot.send", json!({"bot": id, "message": "hello"}))
        .unwrap();
    let (url, authorization) = server_of(user, opened);
    eventually("the bot's answer", || is(user, &id, "idle"));
    (id, Mcp::initialize(&url, &authorization))
}

/// The session `title` the bot launches with `brief`, for a task of the same title: its id.
fn launched(user: &User, mcp: &Mcp, title: &str, brief: &str) -> String {
    let added = mcp.call("bot_task", json!({"action": "add", "title": title}));
    assert!(!added.error, "{}", added.text);
    let task: u64 = (added.text["Task ".len()..].split_whitespace().next())
        .and_then(|task| task.parse().ok())
        .unwrap();
    let answer = mcp.call(
        "agent_launch",
        json!({"kind": "led", "task": task, "title": title, "brief": brief}),
    );
    assert!(!answer.error, "{}", answer.text);
    let listed = user.call("agent.list", json!({})).unwrap();
    let agents = listed["agents"].as_array().unwrap();
    let found = agents.iter().find(|agent| agent["title"] == title).unwrap();
    let id = found["id"].as_str().unwrap().to_owned();
    // Until it is named, its first message titles it.
    user.call("agent.rename", json!({"agent": id, "title": title}))
        .unwrap();
    id
}

fn store(user: &User) -> Connection {
    let store = Connection::open(user.path("state/flottille/flottille.db")).unwrap();
    store.busy_timeout(Duration::from_secs(10)).unwrap();
    store
}

fn listed(user: &User) -> Value {
    user.call("bot.sessions", json!({"bot": "Ada"})).unwrap()
}

/// What the list says of each session in its order: its title, its part and the title of its task.
fn said(listed: &Value) -> Vec<(String, String, Option<String>)> {
    let text = |value: &Value| value.as_str().map(str::to_owned);
    (listed["sessions"].as_array().unwrap().iter())
        .map(|one| {
            (
                text(&one["title"]).unwrap(),
                text(&one["group"]).unwrap(),
                text(&one["task"]["title"]),
            )
        })
        .collect()
}

#[test]
fn a_bot_s_sessions_at_work_waiting_at_rest_and_finished_with_a_task_or_none() {
    let user = user();
    let (bot, mcp) = ada(&user);
    let over = launched(&user, &mcp, "An old one", "Write the export.");
    eventually("its end of turn", || is(&user, &over, "idle"));
    user.call("agent.stop", json!({"agent": over})).unwrap();
    // No task holds that one any more.
    let freed = store(&user).execute("UPDATE bot_tasks SET sessions = '[]'", []);
    assert_eq!(freed.unwrap(), 1);
    let rests = launched(&user, &mcp, "Export", "Write the export.");
    eventually("its end of turn", || is(&user, &rests, "idle"));
    let waits = launched(&user, &mcp, "Files", "Write the export.");
    launched(&user, &mcp, "Login", "Fix the login.");
    // A request of its own, held for the user.
    store(&user)
        .execute(
            "INSERT INTO approval_requests (agent, tool, arguments, shown, reasons, sensitive, \
             identity, held_by, forwards, state, created_at) \
             VALUES (?1, 'run', '{}', '{}', '[]', 0, 'run 1', 'user', '[]', 'pending', 1)",
            params![waits],
        )
        .unwrap();

    let all = listed(&user);

    let line = |title: &str, group: &str, task: Option<&str>| {
        (title.to_owned(), group.to_owned(), task.map(str::to_owned))
    };
    assert_eq!(
        said(&all),
        [
            line("Files", "waiting_for_you", Some("Files")),
            line("Login", "at_work", Some("Login")),
            line("Export", "at_rest", Some("Export")),
            line("An old one", "done", None),
        ],
        "{all:#}"
    );
    assert_eq!(
        all["counts"],
        json!({"waiting_for_you": 1, "at_work": 1, "at_rest": 1, "done": 1})
    );
    assert_eq!((&all["bot"], &all["more"]), (&json!(bot), &json!(false)));
    let old = &all["sessions"][3];
    assert_eq!(
        (&old["id"], &old["state"], &old["project"], &old["machine"]),
        (&json!(over), &json!("ended"), &json!("app"), &Value::Null)
    );
    assert!(old["at"].as_u64().unwrap() > 0, "{old:#}");
}

#[test]
fn a_bot_with_a_hundred_sessions_has_them_all_listed_the_last_finished_first() {
    let user = user();
    let (_, mcp) = ada(&user);
    let first = launched(&user, &mcp, "Export", "Write the export.");
    eventually("its end of turn", || is(&user, &first, "idle"));
    user.call("agent.stop", json!({"agent": first})).unwrap();
    let store = store(&user);
    store
        .execute(
            "CREATE TEMP TABLE one AS SELECT * FROM agents WHERE id = ?1",
            [&first],
        )
        .unwrap();
    // The last of them is the run of a routine, which its routine shows.
    for n in 0..101 {
        store
            .execute(
                "UPDATE one SET id = ?1, title = ?2, native_id = NULL, reopens = 0, \
                 created_at = ?3, ended_at = ?3, routine = ?4",
                params![
                    format!("s{n:03}"),
                    format!("Chapter {n}"),
                    1_000 + n,
                    (n == 100).then_some("rt1")
                ],
            )
            .unwrap();
        store
            .execute("INSERT INTO agents SELECT * FROM one", [])
            .unwrap();
    }

    let all = listed(&user);

    let titles: Vec<String> = said(&all).into_iter().map(|(title, ..)| title).collect();
    let mut expected = vec!["Export".to_owned()];
    expected.extend((0..100).rev().map(|n| format!("Chapter {n}")));
    assert_eq!(titles, expected);
    assert_eq!(all["counts"]["done"], 101);
}
