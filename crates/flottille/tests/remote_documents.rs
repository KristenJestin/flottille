//! The documents of the user's other machines (#2403, `docs/documents.md`, "Machines are one"):
//! the last copy of each is kept here, read while its machine is off, and a correction written
//! meanwhile waits for it, merged there as it is on one machine. A hub served in the test on
//! 127.0.0.1 and two daemons, each with its own temporary HOME and XDG folders and fake agents; a
//! machine "off" is its daemon stopped, one out of reach the hub's.

use crate::common::User;
use crate::common::mcp::{Mcp, server_of};
use crate::remote::{Machine, TestHub, eventually, pc_and_server_on};

use serde_json::{Value, json};

const WATCHED: std::time::Duration = std::time::Duration::from_secs(2);

const PLAN: &str = "# Plan\n\nWe build it on Monday.\n\nWe ship it on Friday.\n";

fn pc_and_server() -> (TestHub, Machine, Machine) {
    let server = User::with_fake_agent();
    server.fake_script(json!({"turns": [{"when": "", "do": [{"say": "Ready."}]}]}));
    let (hub, pc, server) = pc_and_server_on(Machine::of(User::with_fake_agent()), server);
    let folder = server.user.path("work/app");
    server.user.git_init(&folder);
    std::fs::write(folder.join("README.md"), "app\n").unwrap();
    server.user.git(&folder, &["add", "README.md"]);
    server
        .user
        .git(&folder, &["commit", "--quiet", "-m", "start"]);
    server
        .user
        .call("project.add", json!({"folder": folder, "name": "app"}))
        .unwrap();
    (hub, pc, server)
}

/// A session of the server's that handed `PLAN`: its MCP session, and the document's id.
fn handed(server: &Machine) -> (Mcp, String) {
    let opened = server.user.received_requests("session/new").len();
    server
        .user
        .call("agent.run", json!({"project": "app", "message": "Start."}))
        .unwrap();
    let (url, authorization) = server_of(&server.user, opened);
    let mcp = Mcp::initialize(&url, &authorization);
    let answer = mcp.call(
        "document",
        json!({"action": "hand", "title": "Plan", "kind": "plan", "text": PLAN}),
    );
    assert!(!answer.error, "{}", answer.text);
    let listed = server.user.call("document.list", json!({})).unwrap();
    let id = listed["documents"][0]["id"].as_str().unwrap().to_owned();
    (mcp, id)
}

fn change(mcp: &Mcp, id: &str, text: &str) {
    let answer = mcp.call(
        "document",
        json!({"action": "change", "document": id, "text": text, "changed": "The days"}),
    );
    assert!(!answer.error, "{}", answer.text);
}

/// What `machine` says the document reads as, from its own store or its copy.
fn text(machine: &Machine, id: &str) -> Option<String> {
    let shown = machine
        .user
        .call("document.show", json!({"document": id}))
        .ok()?;
    shown["text"].as_str().map(str::to_owned)
}

fn listed(machine: &Machine) -> Vec<Value> {
    machine.user.call("document.list", json!({})).unwrap()["documents"]
        .as_array()
        .unwrap()
        .clone()
}

fn off(machine: &Machine) {
    let stopped = machine.user.run(&["daemon", "stop"]);
    assert!(stopped.status.success(), "{}", machine.log());
}

/// What `flottille <args>` prints on `machine`, and whether it succeeded.
fn run(machine: &Machine, args: &[&str]) -> (bool, String) {
    let output = machine.user.run(args);
    let said = [output.stdout, output.stderr].concat();
    (output.status.success(), String::from_utf8(said).unwrap())
}

/// `text` as the user's correction from pc, of the version `since`, from a file.
fn correct(pc: &Machine, id: &str, text: &str, since: &str) -> (bool, String) {
    let file = pc.user.path("mine.md");
    std::fs::write(&file, text).unwrap();
    let file = file.to_str().unwrap();
    run(
        pc,
        &["document", "edit", id, "--file", file, "--since", since],
    )
}

#[test]
fn a_document_of_a_machine_that_is_off_is_read_from_its_last_copy() {
    let (_hub, pc, server) = pc_and_server();
    let (_mcp, id) = handed(&server);
    eventually("pc's copy", || text(&pc, &id).as_deref() == Some(PLAN));
    off(&server);
    pc.wait_for("server", "offline");

    let (ok, said) = run(&pc, &["document", "show", &id]);

    assert!(ok && said.contains("We ship it on Friday."), "{said}");
    assert!(said.contains("its last copy here"), "{said}");
    // Kept in pc's store: a restart keeps it.
    off(&pc);
    pc.user.status();
    assert_eq!(text(&pc, &id).as_deref(), Some(PLAN));
    // What is done to it is done there.
    let (ok, said) = run(&pc, &["document", "remove", &id]);
    assert!(!ok, "{said}");
    assert_eq!(listed(&pc).len(), 1);
}

#[test]
fn a_document_of_a_machine_that_is_off_is_corrected_and_merged() {
    let (mut hub, pc, server) = pc_and_server();
    let (mcp, id) = handed(&server);
    eventually("pc's copy", || text(&pc, &id).as_deref() == Some(PLAN));
    // Out of reach of each other: the agent goes on there while the user corrects it here.
    hub.stop();
    pc.wait_for("server", "offline");
    change(&mcp, &id, &PLAN.replace("on Monday", "on Sunday"));

    let mine = PLAN.replace("on Friday", "on Thursday");
    let (ok, said) = correct(&pc, &id, &mine, "1");
    assert!(
        ok && said.contains("Kept here until its machine is back"),
        "{said}"
    );
    // The copy reads as corrected meanwhile, and says a correction waits.
    assert_eq!(text(&pc, &id).as_deref(), Some(mine.as_str()));
    assert_eq!(listed(&pc)[0]["waiting"], 1);
    // The clients that watch pc learn it.
    let said = pc.user.watch(&["--after", "0"]).within(WATCHED);
    assert!(
        said.iter().any(|event| {
            let document = &event["data"]["document"];
            event["name"] == "document.changed"
                && document["machine"] == "server"
                && document["waiting"] == 1
        }),
        "{said:?}"
    );
    // Another one, written from what the first made.
    let more = mine.replace("# Plan", "# Our plan");
    let (ok, said) = correct(&pc, &id, &more, "1");
    assert!(ok, "{said}");
    assert_eq!(text(&pc, &id).as_deref(), Some(more.as_str()));
    assert_eq!(listed(&pc)[0]["waiting"], 2);

    hub.start_again();

    let both = "# Our plan\n\nWe build it on Sunday.\n\nWe ship it on Thursday.\n";
    eventually("the server's document is corrected", || {
        text(&server, &id).as_deref() == Some(both)
    });
    eventually("pc's copy follows", || {
        let listed = listed(&pc);
        text(&pc, &id).as_deref() == Some(both) && listed[0]["waiting"] == 0
    });
    let shown = server
        .user
        .call("document.show", json!({"document": id}))
        .unwrap();
    assert_eq!(shown["choices"], json!([]));
}

#[test]
fn the_last_copy_follows_the_document_and_goes_with_it() {
    let (_hub, pc, server) = pc_and_server();
    let (mcp, id) = handed(&server);
    eventually("pc's copy", || text(&pc, &id).as_deref() == Some(PLAN));

    let next = PLAN.replace("on Monday", "on Sunday");
    change(&mcp, &id, &next);
    eventually("the new version", || {
        text(&pc, &id).as_deref() == Some(next.as_str())
    });
    // Corrected from pc while it is linked: there, at once.
    let mine = next.replace("on Friday", "on Thursday");
    let (ok, said) = correct(&pc, &id, &mine, "2");
    assert!(ok, "{said}");
    assert_eq!(text(&server, &id).as_deref(), Some(mine.as_str()));
    // What it missed while it was off comes when it is back.
    off(&pc);
    server
        .user
        .call("document.remove", json!({"document": id}))
        .unwrap();
    pc.user.status();
    eventually("the copy goes", || listed(&pc).is_empty());
}

#[test]
fn the_documents_of_every_machine_are_listed() {
    let (_hub, pc, server) = pc_and_server();
    let (_mcp, id) = handed(&server);
    eventually("the server's document in pc's list", || {
        listed(&pc)
            .iter()
            .any(|document| document["id"] == id.as_str() && document["machine"] == "server")
    });
    let (ok, said) = run(&pc, &["document", "list"]);
    assert!(ok && said.contains("on server"), "{said}");
    // On its own machine it is no other's.
    assert!(listed(&server)[0]["machine"].is_null());
}
