//! What was done is the same from any of the user's machines (#2247, `docs/done.md`, "Machines are
//! one"): each adds the sessions and the bots it alone holds, a bot is asked on its machine, and one
//! that is off is said. A hub served in the test on 127.0.0.1 and two daemons, each with its own
//! temporary HOME and XDG folders and fake agents; a machine "off" is its daemon stopped.

use crate::common::mcp::Mcp;
use crate::remote_bot_scope::{bot, machines_with};
use crate::remote_launch::{Machine, allowing, done, eventually, server_user};

use std::time::Duration;

use serde_json::{Value, json};

fn read(machine: &Machine, params: Value) -> Value {
    machine
        .user
        .call_within("done.show", params, Duration::from_secs(90))
        .unwrap()
}

/// The repository of `app` on each machine leads to the same address: they are one project
/// (`docs/remote.md`, "The same project"), and each knows it of the other.
fn one_project(machines: [&Machine; 2]) {
    for machine in machines {
        machine.git(
            &machine.folder(),
            &["remote", "add", "origin", "git@github.com:acme/app.git"],
        );
    }
    for machine in machines {
        eventually("the other's app listed by its remote", || {
            let lists = machine.user.call("remote.sessions", json!({})).unwrap();
            let projects = lists["machines"][0]["projects"].as_array().cloned();
            projects.is_some_and(|projects| {
                projects
                    .iter()
                    .any(|p| p["name"] == "app" && p["remotes"] == json!(["github.com/acme/app"]))
            })
        });
    }
}

/// A Jira that says ABC-1 was closed today, by Maya.
fn jira() -> String {
    use std::io::{Read as _, Write as _};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { return };
            let mut head = Vec::new();
            let mut byte = [0u8; 1];
            while !head.ends_with(b"\r\n\r\n") && stream.read(&mut byte).unwrap_or(0) == 1 {
                head.push(byte[0]);
            }
            let head = String::from_utf8_lossy(&head).into_owned();
            let path = head.split(' ').nth(1).unwrap_or_default();
            let path = path.split('?').next().unwrap_or_default();
            let now = jiff::Timestamp::now().strftime("%Y-%m-%dT%H:%M:%S.000+0000");
            let body = match path.trim_start_matches("/rest/api/3/") {
                "myself" => json!({"accountId": "k1", "displayName": "Kim Doe"}),
                "search/jql" => json!({"isLast": true, "issues": [
                    {"key": "ABC-1", "fields": {"summary": "Export"}}]}),
                "status" => json!([{"id": "3", "statusCategory": {"key": "done"}}]),
                "issue/ABC-1/changelog" => json!({"isLast": true, "values": [
                    {"created": now.to_string(),
                        "author": {"accountId": "m1", "displayName": "Maya Lind"},
                        "items": [{"field": "status", "from": "1", "fromString": "To Do",
                            "to": "3", "toString": "Done"}]}]}),
                _ => json!({"total": 0, "worklogs": []}),
            };
            let body = body.to_string();
            let _ = stream.write_all(
                format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\
                     Connection: close\r\n\r\n{body}",
                    body.len()
                )
                .as_bytes(),
            );
        }
    });
    base
}

/// A session of `app` on `machine` that reported `text`: its id.
fn reported(machine: &Machine, text: &str) -> String {
    let (id, mcp) = machine.root("full");
    done(&mcp.call("report", json!({"text": text})));
    id
}

/// The lines of `kind`: the id of its agent and its machine, sorted.
fn agents(answer: &Value, kind: &str) -> Vec<(String, Option<String>)> {
    let mut found: Vec<_> = answer["groups"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|group| group["lines"].as_array().unwrap())
        .filter(|line| line["kind"] == kind)
        .map(|line| {
            (
                line["agent"].as_str().unwrap().to_owned(),
                line["machine"].as_str().map(str::to_owned),
            )
        })
        .collect();
    found.sort();
    found
}

/// The task `title` of the bot, done with its proof.
fn task_done(mcp: &Mcp, title: &str) {
    let added = mcp.call("bot_task", json!({"action": "add", "title": title}));
    let id: u64 = done(&added)["Task ".len()..]
        .split_whitespace()
        .next()
        .unwrap()
        .parse()
        .unwrap();
    done(&mcp.call(
        "bot_task",
        json!({"action": "update", "task": id, "state": "done",
            "proof": "https://github.com/acme/app/pull/12"}),
    ));
}

#[test]
fn what_was_done_is_the_same_from_any_machine() {
    let (_hub, pc, server, _, _) = machines_with(server_user(allowing()));
    one_project([&pc, &server]);
    let here = reported(&pc, "The export is in.");
    let there = reported(&server, "The tests pass.");
    let sessions = |first: Option<&str>, second: Option<&str>| {
        let mut both = vec![
            (here.clone(), first.map(str::to_owned)),
            (there.clone(), second.map(str::to_owned)),
        ];
        both.sort();
        both
    };
    let asked = json!({"project": "app"});
    let from_pc = read(&pc, asked.clone());
    assert_eq!(
        agents(&from_pc, "session"),
        sessions(None, Some("server")),
        "{from_pc:#}"
    );
    let from_server = read(&server, asked);
    assert_eq!(
        agents(&from_server, "session"),
        sessions(Some("pc"), None),
        "{from_server:#}"
    );
    // A project only the other machine has.
    let site = read(&pc, json!({"project": "site"}));
    assert_eq!(site["projects"], json!(["site"]), "{site:#}");
    assert_eq!(site["totals"]["commits"], 1, "{site:#}");
}

#[test]
fn a_bot_is_asked_on_its_machine() {
    let (_hub, pc, server, _, _) = machines_with(server_user(allowing()));
    let (ada, mcp) = bot(&pc, "full", json!("all"));
    task_done(&mcp, "Ship the export");
    eventually("the server lists Ada", || {
        server.user.call("bot.list", json!({})).unwrap()["bots"]
            .as_array()
            .unwrap()
            .iter()
            .any(|bot| bot["id"] == ada)
    });
    let from_pc = read(&pc, json!({"bot": "Ada"}));
    assert_eq!(agents(&from_pc, "task"), [(ada.clone(), None)]);
    let from_server = read(&server, json!({"bot": "Ada"}));
    assert_eq!(from_server["totals"], from_pc["totals"], "{from_server:#}");
    // Every project's holds it from the other machine too.
    let every = read(&server, json!({}));
    assert_eq!(agents(&every, "task"), [(ada, Some("pc".to_owned()))]);
}

#[test]
fn a_machine_that_is_off_is_said_in_what_was_done() {
    let (_hub, pc, server, _, _) = machines_with(server_user(allowing()));
    one_project([&pc, &server]);
    let here = reported(&pc, "The export is in.");
    assert!(server.user.run(&["daemon", "stop"]).status.success());
    eventually("server off", || pc.seen("server")["state"] == "offline");
    let answer = read(&pc, json!({"project": "app"}));
    assert_eq!(agents(&answer, "session"), [(here, None)]);
    let off = answer["not_read"]
        .as_array()
        .unwrap()
        .iter()
        .find(|gone| gone["machine"] == "server")
        .unwrap_or_else(|| panic!("server is not said: {answer:#}"));
    assert!(off["why"].as_str().unwrap().contains("offline"), "{off}");
}

#[test]
fn a_move_seen_here_goes_once_the_machine_that_has_the_key_read_it() {
    let base = jira();
    let user = server_user(allowing()).with_env("FLOTTILLE_TEST_JIRA_BASE", &base);
    let (_hub, pc, server, _, _) = machines_with(user);
    one_project([&pc, &server]);
    let tracker = json!({"kind": "jira", "site": "example.atlassian.net", "projects": ["ABC"]});
    for machine in [&pc, &server] {
        machine
            .user
            .call(
                "project.set_settings",
                json!({"name": "app", "tracker": tracker}),
            )
            .unwrap();
    }
    server
        .user
        .call(
            "key.set",
            json!({"feature": "tracker:app", "secret": "never-shown", "account": "k@example.com"}),
        )
        .unwrap();
    // What a round of pc saw of the same closing.
    flottille_core::store::Store::open(&pc.user.path("state/flottille/flottille.db"))
        .unwrap()
        .append_event(
            "item.closed",
            json!({"project": "app", "kind": "ticket", "source": "jira", "repository": "",
                "key": "ABC-1", "title": "Export", "state": "closed",
                "url": "https://example.atlassian.net/browse/ABC-1"}),
        )
        .unwrap();
    let answer = read(&pc, json!({"project": "app"}));
    let closed: Vec<&Value> = answer["groups"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|group| group["lines"].as_array().unwrap())
        .filter(|line| line["kind"] == "ticket_closed")
        .collect();
    assert_eq!(closed.len(), 1, "{answer:#}");
    assert_eq!(closed[0]["who"]["name"], "Maya Lind");
    assert!(
        !answer["not_read"].to_string().contains("tracker key"),
        "{answer:#}"
    );
}

#[test]
fn one_bot_s_tasks_are_its_own_wherever_the_others_are() {
    let (_hub, pc, server, _, _) = machines_with(server_user(allowing()));
    one_project([&pc, &server]);
    let (_, bob) = bot(&server, "full", json!(["app"]));
    task_done(&bob, "Bob's work");
    server
        .user
        .call("bot.set", json!({"bot": "Ada", "name": "Bob"}))
        .unwrap();
    let (ada, mcp) = bot(&pc, "full", json!(["app", "site"]));
    task_done(&mcp, "Ada's work");
    eventually("pc lists Bob", || {
        let bots = pc.user.call("bot.list", json!({})).unwrap();
        bots["bots"]
            .as_array()
            .unwrap()
            .iter()
            .any(|bot| bot["name"] == "Bob")
    });
    let hers = read(&pc, json!({"bot": "Ada"}));
    assert_eq!(agents(&hers, "task"), [(ada, None)], "{hers:#}");
    // Of a project named, those known to be of it alone: hers names no session of one.
    let named = read(&pc, json!({"bot": "Ada", "project": "app"}));
    assert_eq!(agents(&named, "task"), [], "{named:#}");
}

#[test]
fn another_project_of_the_same_name_is_said_not_mixed() {
    let (_hub, pc, server, _, _) = machines_with(server_user(allowing()));
    pc.git(
        &pc.folder(),
        &["remote", "add", "origin", "git@github.com:acme/app.git"],
    );
    let there = reported(&server, "Something else.");
    let answer = read(&pc, json!({"project": "app"}));
    assert_eq!(agents(&answer, "session"), [], "{answer:#}");
    assert!(
        answer["not_read"].as_array().unwrap().iter().any(|gone| {
            gone["machine"] == "server" && gone["why"].as_str().unwrap().contains("same project")
        }),
        "{answer:#}"
    );
    // Every project: it is there, under a name of its own.
    let every = read(&pc, json!({}));
    assert!(
        agents(&every, "session").contains(&(there, Some("server".to_owned()))),
        "{every:#}"
    );
    assert!(every["projects"].to_string().contains("app (server)"));
}
