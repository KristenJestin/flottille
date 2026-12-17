//! Quotes across machines (#1933, `docs/remote.md`, "Machines are one"): a message with quotes
//! sent to a session of another machine goes there through the same `agent.send`, its agent reads
//! the same Markdown as on its own machine, and the ghost this machine keeps of the session says
//! the quotes as the event there does. A hub served in the test on 127.0.0.1 and two daemons, each
//! with its own temporary HOME and XDG folders and fake agents; throwaway repositories.

use crate::common;
use crate::remote::{Machine, eventually, pc_and_server_on, signed};

use common::User;
use serde_json::{Value, json};

/// The project `app` on `user`'s machine, over a throwaway repository.
fn add_app(user: &User) {
    let folder = user.path("work/app");
    user.git_init(&folder);
    std::fs::write(folder.join("README.md"), "app\n").unwrap();
    user.git(&folder, &["add", "README.md"]);
    user.git(&folder, &["commit", "--quiet", "-m", "start"]);
    user.call("project.add", json!({"folder": folder, "name": "app"}))
        .unwrap();
}

fn idle(machine: &Machine, agent: &str) -> bool {
    machine
        .user
        .call("agent.show", json!({"agent": agent}))
        .is_ok_and(|shown| shown["agent"]["state"] == "idle")
}

/// The texts of the prompts the server's fake agent received.
fn prompts(machine: &Machine) -> Vec<String> {
    machine
        .user
        .received_requests("session/prompt")
        .iter()
        .filter_map(|p| p["params"]["prompt"][0]["text"].as_str().map(str::to_owned))
        .collect()
}

/// The `agent.prompted` events of pc's ghost of the server's session `agent`.
fn ghost_prompted(pc: &Machine, agent: &str) -> Vec<Value> {
    pc.user
        .call(
            "remote.ghost",
            json!({"machine": "server", "session": agent}),
        )
        .ok()
        .and_then(|kept| kept["events"].as_array().cloned())
        .unwrap_or_default()
        .into_iter()
        .filter(|event| event["name"] == "agent.prompted")
        .collect()
}

#[test]
fn quotes_sent_to_a_session_of_another_machine_reach_its_agent_and_come_back_to_the_ghost() {
    let (_hub, pc, server) = pc_and_server_on(Machine::new(), User::with_fake_agent());
    add_app(&server.user);
    let started = server
        .user
        .call("agent.run", json!({"project": "app", "message": "hello"}))
        .unwrap();
    let agent = started["agent"]["id"].as_str().unwrap().to_owned();
    eventually("the first turn ends", || idle(&server, &agent));

    // From the pc, signed and carried to the server, as the window sends it.
    let quotes = json!([
        {"text": "Which port?", "answer": "8080", "from": {"agent": agent, "seq": 4}},
        {"text": "Restart it?"}
    ]);
    let sent = pc.raw(&signed(
        &pc.device(),
        "q1",
        "server",
        "agent.send",
        json!({"agent": agent, "message": "and the docs", "quotes": quotes}),
    ));
    assert!(sent["result"]["delivery"].is_string(), "{sent}");

    eventually("the server's agent reads the quotes", || {
        prompts(&server).contains(
            &"[flottille:user]\n> Which port?\n\n8080\n\n> Restart it?\n\nand the docs".to_owned(),
        )
    });
    eventually("pc's ghost says the quotes", || {
        ghost_prompted(&pc, &agent)
            .iter()
            .any(|event| event["data"]["typed"][0]["quotes"] == quotes)
    });
    let event = ghost_prompted(&pc, &agent)
        .into_iter()
        .find(|event| event["data"]["typed"][0]["quotes"] == quotes)
        .unwrap();
    assert_eq!(event["data"]["typed"][0]["text"], "and the docs", "{event}");
}
