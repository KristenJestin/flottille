//! A message the user wrote on a phone for a machine that is off (#2585, `docs/remote.md`, "What the
//! user writes to a machine that is off"): another machine of theirs keeps it, the phone brings it
//! too, and the session reads it once, whichever comes first; taken back, it is never sent. A hub
//! served in the test on 127.0.0.1, two daemons with their own temporary HOME and XDG folders and
//! fake agents, and a phone's keys on its own link.

use crate::common::mcp::server_of;
use crate::remote::{Held, Machine, eventually, signed};
use crate::remote_documents::{off, on_its_own_link, signed_before, with_a_phone};

use serde_json::{Value, json};

/// A session of the server's, at rest: its id.
fn session(server: &Machine) -> String {
    let opened = server.user.received_requests("session/new").len();
    let asked = json!({"project": "app", "message": "Start."});
    let made = server.user.call("agent.run", asked).unwrap();
    server_of(&server.user, opened);
    let id = made["agent"]["id"].as_str().unwrap().to_owned();
    eventually("its first turn ends", || {
        server
            .user
            .call("agent.show", json!({"agent": id}))
            .unwrap()["agent"]["state"]
            == "idle"
    });
    id
}

/// What the session `id` read, in its order.
fn read(server: &Machine, id: &str) -> String {
    let shown = server.user.call("agent.show", json!({"agent": id}));
    let shown = shown.unwrap_or_default();
    let events = shown["events"].as_array().into_iter().flatten();
    events
        .filter(|event| event["name"] == "agent.prompted")
        .filter_map(|event| event["data"]["text"].as_str())
        .collect::<Vec<_>>()
        .join("\n")
}

fn message(phone: &Machine, number: &str, id: &str, text: &str) -> String {
    let params = json!({"agent": id, "message": text, "delivery": format!("user-0{number}")});
    signed(&phone.device(), number, "server", "agent.send", params)
}

fn nonce(line: &str) -> Value {
    let line: Value = serde_json::from_str(line).unwrap();
    line["signed"]["nonce"].clone()
}

/// The phone takes back on pc the message `line` it left there: whether it is.
fn taken_back(phone: &Machine, pc: &Machine, line: &str) -> Value {
    let asked = json!({"nonce": nonce(line)});
    let asked = signed(&phone.device(), "back", "pc", "remote.take_back", asked);
    let said = on_its_own_link(phone, pc, "pc", &[&asked]).remove(0);
    assert!(said["error"].is_null(), "{said}");
    said["result"]["taken_back"].clone()
}

fn left(phone: &Machine, pc: &Machine, lines: &[&str]) {
    for said in on_its_own_link(phone, pc, "pc", lines) {
        assert!(said["result"]["waits"].is_string(), "{said}");
    }
}

#[test]
fn a_message_brought_by_two_machines_is_read_once() {
    let (_hub, pc, server, phone) = with_a_phone();
    let id = session(&server);
    off(&server);
    pc.wait_for("server", "offline");
    let (one, two) = (
        message(&phone, "1", &id, "Ship it."),
        message(&phone, "2", &id, "Then sleep."),
    );
    left(&phone, &pc, &[&one, &two]);
    // pc's is held as it is written there: the phone's comes at the same time.
    Held::Before.hold(&server);
    server.user.status();
    Held::Before.reached(&server);
    // Signed before that daemon started, the phone's are signed again: the same deliveries.
    let (one, two) = (
        message(&phone, "1", &id, "Ship it."),
        message(&phone, "2", &id, "Then sleep."),
    );
    let phones = std::thread::scope(|scope| {
        let phones = scope.spawn(|| on_its_own_link(&phone, &server, "server", &[&one, &two]));
        std::thread::sleep(std::time::Duration::from_millis(500));
        Held::Before.release(&server);
        phones.join().unwrap()
    });
    assert!(
        phones.iter().all(|said| said["error"].is_null()),
        "{phones:?}"
    );

    let last = message(&phone, "3", &id, "Good night.");
    on_its_own_link(&phone, &server, "server", &[&last]);
    eventually("the last is read", || {
        read(&server, &id).contains("Good night.")
    });
    let read = read(&server, &id);
    for text in ["Ship it.", "Then sleep.", "Good night."] {
        assert_eq!(read.matches(text).count(), 1, "{read}");
    }
    assert!(read.find("Ship it.") < read.find("Then sleep."), "{read}");
}

#[test]
fn a_message_brought_again_after_a_restart_or_its_session_s_end_was_taken() {
    let (_hub, _pc, server, phone) = with_a_phone();
    let id = session(&server);
    // Its answer lost: signed again, as the phone does, it names the same delivery.
    let again = || message(&phone, "1", &id, "Ship it.");
    let said = on_its_own_link(&phone, &server, "server", &[&again(), &again()]);
    assert!(said.iter().all(|said| said["error"].is_null()), "{said:?}");
    eventually("it is read", || read(&server, &id).contains("Ship it."));
    off(&server);
    server.user.status();
    let said = on_its_own_link(&phone, &server, "server", &[&again()]).remove(0);
    assert!(said["error"].is_null(), "{said}");

    server
        .user
        .call("agent.stop", json!({"agent": id}))
        .unwrap();
    let said = on_its_own_link(&phone, &server, "server", &[&again()]).remove(0);
    assert!(said["error"].is_null(), "it was read: {said}");
    assert_eq!(read(&server, &id).matches("Ship it.").count(), 1);
    // One that never came is refused.
    let late = message(&phone, "5", &id, "Too late.");
    let said = on_its_own_link(&phone, &server, "server", &[&late]).remove(0);
    assert!(said["error"].is_object(), "{said}");
}

#[test]
fn a_message_taken_back_from_the_machine_that_keeps_it_is_never_sent() {
    let (_hub, pc, server, phone) = with_a_phone();
    let id = session(&server);
    off(&server);
    pc.wait_for("server", "offline");
    let (one, two) = (
        message(&phone, "1", &id, "Drop it."),
        message(&phone, "2", &id, "Ship it."),
    );
    left(&phone, &pc, &[&one, &two]);

    assert_eq!(taken_back(&phone, &pc, &one), true);
    // It is no longer there to take.
    assert_eq!(taken_back(&phone, &pc, &one), false);

    server.user.status();
    eventually("the other is read", || {
        read(&server, &id).contains("Ship it.")
    });
    assert!(!read(&server, &id).contains("Drop it."));
    // Sent, it is not taken back.
    assert_eq!(taken_back(&phone, &pc, &two), false);
}

#[test]
fn a_message_that_left_and_was_not_answered_is_not_said_taken_back() {
    let (mut hub, pc, server, phone) = with_a_phone();
    let id = session(&server);
    off(&server);
    pc.wait_for("server", "offline");
    let params = json!({"agent": id, "message": "Ship it.", "delivery": "user-01"});
    let line = signed_before(&phone.device(), "1", "agent.send", params);
    left(&phone, &pc, &[&line]);
    Held::Before.hold(&server);
    server.user.status();
    Held::Before.reached(&server);

    assert_eq!(taken_back(&phone, &pc, &line), false);
    // Nor once the link that carried it is gone, its answer with it.
    hub.stop();
    pc.wait_for("server", "offline");
    hub.start_again();
    pc.wait_for("server", "online");
    assert_eq!(taken_back(&phone, &pc, &line), false);

    Held::Before.release(&server);
    eventually("it is read", || read(&server, &id).contains("Ship it."));
}
