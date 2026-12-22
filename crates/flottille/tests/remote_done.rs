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
