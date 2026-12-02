//! The scenarios of #1584: an agent proposes a change of About you for all machines
//! (`project {action: set_about, all: true}`, `docs/tools.md`, "The project"). It is held for the
//! user in every mode; the user's Allow is the window's: the device signs `about.share` with what
//! the card says, then the request is approved, and the daemon answers the call only once the
//! values of all machines carry it. Here the test signs as the window does. A hub served in the
//! test on 127.0.0.1 and two daemons, each with its own temporary HOME and XDG folders, the fake
//! agent and no keyring; throwaway repositories, invented people.

use crate::common;
use crate::remote;

use std::time::{Duration, Instant};

use common::User;
use common::mcp::{Answer, Mcp, server_of};
use flottille_core::approval::Delivery;
use flottille_core::store::Store;
use remote::{Machine, TestHub, pc_and_server_on, signed};
use serde_json::{Value, json};

const NOTES: &str = "Backend developer, new to Rust. Answer short and direct.";
const NOTE: &str = "Answer in French.";

fn eventually(what: &str, check: impl Fn() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(60);
    while !check() {
        assert!(Instant::now() < deadline, "{what} never happened");
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// A hub, `pc` and `server`, each with the fake agent and a project `app`.
fn machines() -> (TestHub, Machine, Machine) {
    let (hub, pc, server) = pc_and_server_on(
        Machine::of(User::with_fake_agent()),
        User::with_fake_agent(),
    );
    project(&pc.user);
    project(&server.user);
    (hub, pc, server)
}

fn project(user: &User) {
    let folder = user.path("work/app");
    user.git_init(&folder);
    std::fs::write(folder.join("README.md"), "app\n").unwrap();
    user.git(&folder, &["add", "."]);
    user.git(&folder, &["commit", "--quiet", "-m", "start"]);
    user.call("project.add", json!({"folder": folder, "name": "app"}))
        .unwrap();
}

/// A session of the user's in `app`: its id and its MCP session.
fn root(user: &User) -> (String, Mcp) {
    let opened = user.received_requests("session/new").len();
    let answer = user
        .call("agent.run", json!({"project": "app", "message": "hello"}))
        .unwrap();
    let (url, authorization) = server_of(user, opened);
    (
        answer["agent"]["id"].as_str().unwrap().to_owned(),
        Mcp::initialize(&url, &authorization),
    )
}

/// What the agent `agent` was told, its instructions whole.
fn instructions(user: &User, agent: &str) -> String {
    let shown = user.call("agent.show", json!({"agent": agent})).unwrap();
    shown["agent"]["instructions"].as_str().unwrap().to_owned()
}

/// The request a held call made, as `approval.list` gives it.
fn request(user: &User, answer: Answer) -> Value {
    assert!(!answer.error, "an error: {}", answer.text);
    let number: u64 = answer
        .text
        .strip_prefix("Waiting for the user's approval, request #")
        .unwrap_or_else(|| panic!("not held: {}", answer.text))
        .split('.')
        .next()
        .unwrap()
        .parse()
        .unwrap();
    user.call("approval.list", json!({})).unwrap()["requests"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["number"] == number)
        .cloned()
        .unwrap()
}

fn settled(user: &User, number: u64) -> Delivery {
    let store = || Store::open_read_only(&user.path("state/flottille/flottille.db")).unwrap();
    let id = format!("approval-{number}");
    eventually("the answer", || store().delivery(&id).unwrap().is_some());
    store().delivery(&id).unwrap().unwrap()
}

/// `fields` shared from `machine` as its window does: signed by the user's device.
fn share(machine: &Machine, id: &str, fields: Value) {
    let answer = machine.raw(&signed(&machine.device(), id, "pc", "about.share", fields));
    assert!(answer["error"].is_null(), "{answer}");
}

fn about(machine: &Machine) -> Value {
    machine.user.call("about.show", json!({})).unwrap()
}

fn proposed(pc: &Machine) -> u64 {
    let (_, mcp) = root(&pc.user);
    let asked = request(
        &pc.user,
        mcp.call(
            "project",
            json!({"action": "set_about", "notes": NOTE, "all": true}),
        ),
    );
    asked["number"].as_u64().unwrap()
}

#[test]
fn an_agent_proposes_a_note_for_all_machines() {
    let (_hub, pc, server) = machines();
    share(&pc, "before", json!({"notes": NOTES}));
    let (running, mcp) = root(&pc.user);
    // Held in every mode, Full included.
    pc.user
        .call("agent.mode", json!({"agent": running, "mode": "full"}))
        .unwrap();

    let asked = request(
        &pc.user,
        mcp.call(
            "project",
            json!({"action": "set_about", "notes": NOTE, "all": true}),
        ),
    );
    let number = asked["number"].as_u64().unwrap();
    assert_eq!(asked["class"], "base", "{asked}");
    // The card shows the text before and after, for all machines.
    assert_eq!(
        asked["says"],
        json!([
            "Change what every agent should know, in About you for all machines: every agent started after it reads it, on every project and every machine that does not hold its own.",
            format!("Before: {NOTES}"),
            format!("After: {NOTE}"),
        ])
    );
    // What the window signs is the card's, whole.
    assert_eq!(asked["call"]["notes"], NOTE, "{asked}");
    assert_eq!(asked["call"]["all"], true, "{asked}");
    // Nothing is shared while it waits.
    assert_eq!(about(&pc)["all"]["notes"], NOTES);

    // The window's Allow: the device signs the share, then the request is approved.
    share(&pc, "allow", json!({"notes": NOTE}));
    pc.user
        .call("approval.approve", json!({"number": number}))
        .unwrap();
    let body = settled(&pc.user, number).body;
    assert!(body.contains("Saved for all machines."), "{body}");
    assert!(!pc.user.path("config/flottille/about.toml").exists());

    // The values of all machines carry it, and a new agent on another machine reads it.
    eventually("the server has the note", || {
        about(&server)["all"]["notes"] == NOTE
    });
    let (later, _) = root(&server.user);
    let told = instructions(&server.user, &later);
    assert!(told.contains(NOTE) && !told.contains(NOTES), "{told}");
}

#[test]
fn a_note_for_all_machines_refused_writes_nothing() {
    let (_hub, pc, server) = machines();
    share(&pc, "before", json!({"notes": NOTES}));

    let number = proposed(&pc);
    pc.user
        .call("approval.deny", json!({"number": number}))
        .unwrap();
    let body = settled(&pc.user, number).body;
    assert!(body.contains("was refused by the user"), "{body}");

    // Allowed without the device's signature (the command line, a client): the daemon's
    // approval alone shares nothing, and the call is not executed.
    let number = proposed(&pc);
    pc.user
        .call("approval.approve", json!({"number": number}))
        .unwrap();
    let body = settled(&pc.user, number).body;
    assert!(body.contains("was not executed"), "{body}");
    assert!(body.contains("values of all machines"), "{body}");

    for machine in [&pc, &server] {
        assert_eq!(about(machine)["all"]["notes"], NOTES);
        assert!(!machine.user.path("config/flottille/about.toml").exists());
    }
}

#[test]
fn a_note_for_all_machines_changed_since_the_allow_is_not_executed() {
    let (_hub, pc, _server) = machines();
    share(&pc, "before", json!({"notes": NOTES}));
    let number = proposed(&pc);

    // The device signs the card's note; another change of the user's comes after it, before the
    // approval: the newer one stands, and the call is answered that it was not done.
    share(&pc, "allow", json!({"notes": NOTE}));
    std::thread::sleep(Duration::from_millis(5));
    share(&pc, "other", json!({"notes": "Answer in German."}));
    pc.user
        .call("approval.approve", json!({"number": number}))
        .unwrap();
    let body = settled(&pc.user, number).body;
    assert!(body.contains("was not executed"), "{body}");
    assert_eq!(about(&pc)["all"]["notes"], "Answer in German.");
}

#[test]
fn a_note_for_all_machines_holding_a_masked_value_is_refused_at_once() {
    let (_hub, pc, _server) = machines();
    // A value of the vault, which every card and signed field masks.
    pc.user
        .call(
            "vault.set",
            json!({"name": "staging-db", "secret": "harbour-lantern-2291"}),
        )
        .unwrap();
    let (_, mcp) = root(&pc.user);
    for all in [true, false] {
        let answer = mcp.call(
            "project",
            json!({"action": "set_about", "all": all,
                "notes": "The staging password is harbour-lantern-2291."}),
        );
        assert!(answer.error, "{}", answer.text);
        assert!(
            answer.text.contains("notes hold a value"),
            "{}",
            answer.text
        );
        assert!(!answer.text.contains("harbour-lantern"), "{}", answer.text);
    }
    let requests = pc.user.call("approval.list", json!({})).unwrap();
    assert_eq!(requests["requests"], json!([]), "nothing held");
}

#[test]
fn a_note_holding_invisible_characters_is_refused_at_once() {
    let (_hub, pc, _server) = machines();
    let (_, mcp) = root(&pc.user);
    for (all, field, text) in [
        (true, "notes", "Answer in French.\u{200B}"),
        (true, "name", "Robin\u{202E}nibor"),
        (false, "pronouns", "they\u{2066}/them"),
        (false, "notes", "\u{FEFF}Answer short."),
    ] {
        let mut call = json!({"action": "set_about", "all": all});
        call[field] = json!(text);
        let answer = mcp.call("project", call);
        assert!(answer.error, "{field}: {}", answer.text);
        assert!(
            answer.text.contains("invisible character"),
            "{field}: {}",
            answer.text
        );
    }
    let requests = pc.user.call("approval.list", json!({})).unwrap();
    assert_eq!(requests["requests"], json!([]), "nothing held");
}
