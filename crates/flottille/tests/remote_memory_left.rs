//! The global memory is gone (`docs/memory.md`, "What was global", #2629), and a machine of a
//! release that has it still keeps it with the hub and writes to this one: the hub goes on holding
//! what it holds, this machine asks it for none and gives it none, and a global entry sent here is
//! refused plainly. A hub served in the test on 127.0.0.1 and daemons, each with its own temporary
//! HOME and XDG folders.

use crate::common;
use crate::remote::{Machine, TestHub, error_of, key_of, pair, pc_and_server, set_up, signed};

use common::User;
use flottille_link::{Authored, MachineKey, ToDevice};
use serde_json::{Value, json};

const HELD: &str = "G-AAAAAAAA";
const LEFT: &str = "G-7Q2MXK4D";

/// The ids of what the hub keeps of the global memory, and those it holds as removed.
fn kept_by(hub: &TestHub) -> (Vec<String>, Vec<String>) {
    let pages = hub.with_hub(|hub| hub.memory_pages(0, ""));
    let (mut kept, mut gone) = (Vec::new(), Vec::new());
    for page in pages {
        if let ToDevice::Memory {
            entries, removed, ..
        } = page
        {
            kept.extend(entries.into_iter().map(|copy| copy.id));
            gone.extend(removed.into_iter().map(|removed| removed.id));
        }
    }
    (kept, gone)
}

fn left(user: &User) -> Vec<String> {
    user.call("memory.list", json!({})).unwrap()["entries"]
        .as_array()
        .unwrap()
        .iter()
        .map(|entry| entry["id"].as_str().unwrap().to_owned())
        .collect()
}

#[test]
fn a_hub_that_holds_global_entries_keeps_them_and_is_asked_and_given_none() {
    let hub = TestHub::new();
    let pc = Machine::of(User::with_fake_agent());
    pc.user
        .left_global(LEFT, "Commits are squashed at the merge only");
    set_up(&hub, &pc);
    pc.wait_until("pc connected", |seen| seen["hub"]["state"] == "connected");
    // Another machine paired, whose list pc takes.
    pair(&hub, &Machine::new(), "server", "runner");
    pc.wait_for_member("server", true);
    // What a machine of a release that has it gave the hub, sealed for this one too.
    let key = MachineKey::load_or_make(&pc.folder()).unwrap();
    let text = json!({"type": "memo", "at": 1, "written_at": 1, "by": "user", "noted_by": [],
        "title": "Answers are short", "body": "", "fields": {}, "state": "current",
        "corrected": false, "outside": [], "pinned": false, "links": []});
    let sealed = Authored::sign(HELD, 7, text.to_string(), &key)
        .seal(&[key_of(&pc)], &key)
        .unwrap();
    hub.with_hub(|hub| hub.remember(sealed)).unwrap();
    // What is left here changes.
    pc.user
        .call("memory.pin", json!({"id": LEFT, "pinned": true}))
        .unwrap();
    std::thread::sleep(std::time::Duration::from_secs(3));

    assert_eq!(kept_by(&hub), (vec![HELD.to_owned()], Vec::new()));
    assert_eq!(left(&pc.user), [LEFT]);
}

#[test]
fn an_older_machine_that_sends_a_global_entry_is_told_there_are_none_any_more() {
    let (_hub, pc, server) = pc_and_server(User::with_fake_agent());
    let sent = json!({"scope": "global", "type": "memo", "title": "Answers are short"});
    let asked = signed(&pc.device(), "1", "server", "memory.write", sent);
    let why = error_of(&pc.raw(&asked));
    assert!(
        why.contains("Flottille has no global memory any more on this machine"),
        "{why}"
    );
    // What it asks for is answered: this machine holds none.
    let asked = signed(
        &pc.device(),
        "2",
        "server",
        "memory.list",
        json!({"scope": "global"}),
    );
    let listed: Value = pc.raw(&asked);
    assert_eq!(listed["result"]["entries"], json!([]), "{listed}");
    assert!(left(&server.user).is_empty());
}
