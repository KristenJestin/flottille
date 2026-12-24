//! A signal said on one machine wakes a bot of another (#2365, `docs/remote.md`, "Machines are
//! one"): through the same code as on one machine, kept while that machine is off. A hub served in
//! the test on 127.0.0.1 and two daemons, each with its own temporary HOME and XDG folders and
//! fake agents.

use crate::remote_asks::offline;
use crate::remote_bot_reads::machines;
use crate::remote_bot_scope::bot;
use crate::remote_deliveries::{off, on, prompts_with};
use crate::remote_launch::{Machine, a_while, eventually, prompted};

use serde_json::{Value, json};

const COACH: &str = "Read the exercise and say what to work on";

/// What the server keeps of what the other machines list.
fn lists(server: &Machine) -> String {
    let store =
        rusqlite::Connection::open(server.user.path("state/flottille/flottille.db")).unwrap();
    store
        .prepare("SELECT list FROM machine_sessions")
        .unwrap()
        .query_map([], |row| row.get::<_, String>(0))
        .unwrap()
        .collect::<rusqlite::Result<Vec<_>>>()
        .unwrap()
        .join("\n")
}

/// Ada of pc follows what trainer says; the server knows it once it is told.
fn followed(pc: &Machine, server: &Machine) {
    bot(pc, "full", json!("all"));
    pc.user
        .call(
            "routine.add",
            json!({"name": "Coach", "bot": "Ada", "prompt": COACH,
                "event": {"kind": "signal", "source": "trainer", "name": "exercise-ended"}}),
        )
        .unwrap();
    eventually("the server told what is followed", || {
        lists(server).contains("trainer")
    });
}

fn say(machine: &Machine, name: &str, data: Value) -> Value {
    machine
        .user
        .call(
            "signal.say",
            json!({"source": "trainer", "name": name, "data": data}),
        )
        .unwrap()
}

#[test]
fn a_signal_wakes_the_bot_that_follows_it_in_its_own_conversation() {
    let (_hub, pc, server) = machines();
    followed(&pc, &server);
    // The program is described where it is installed.
    let folder = server.user.path("data/flottille/signals");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(
        folder.join("trainer.json"),
        r#"{"about": "A training app"}"#,
    )
    .unwrap();

    let said = say(&server, "exercise-ended", json!({"exercise": 42}));

    let followed = &said["followed"][0];
    assert_eq!(followed["bot"], "Ada", "{said}");
    assert_eq!(followed["machine"], "pc", "{said}");
    assert_eq!(followed["state"], "woken", "{said}");
    prompted(&pc, "[flottille:routine-woke]");
    let prompt = pc
        .prompts()
        .into_iter()
        .find(|p| p.contains("[flottille:routine-woke]"))
        .unwrap();
    assert!(prompt.contains(COACH), "{prompt}");
    assert!(prompt.contains("trainer exercise-ended"), "{prompt}");
    assert!(prompt.contains("on server"), "{prompt}");
    assert!(prompt.contains("A training app"), "{prompt}");
    // One nobody follows is heard there too: a routine is made from it on any machine.
    assert_eq!(
        say(&server, "exercise-left", json!(null))["followed"],
        json!([])
    );
    eventually("heard on pc", || {
        let heard = pc.user.call("signal.list", json!({})).unwrap();
        heard.to_string().contains("exercise-left")
    });
}

#[test]
fn a_signal_for_a_bot_whose_machine_is_off_waits_for_it() {
    let (_hub, pc, server) = machines();
    followed(&pc, &server);
    off(&pc);
    offline(&server, "pc");

    for exercise in 1..=3 {
        let said = say(&server, "exercise-ended", json!({"exercise": exercise}));
        let followed = &said["followed"][0];
        assert_eq!(followed["bot"], "Ada", "{said}");
        assert_eq!(followed["state"], "waits", "{said}");
    }
    let nobody = say(&server, "exercise-left", json!(null));
    assert_eq!(nobody["followed"], json!([]), "{nobody}");

    on(&pc);
    prompted(&pc, "[flottille:routine-woke]");
    a_while();
    assert_eq!(
        prompts_with(&pc, "[flottille:routine-woke]"),
        1,
        "told together"
    );
    let prompt = pc
        .prompts()
        .into_iter()
        .find(|p| p.contains("[flottille:routine-woke]"))
        .unwrap();
    for exercise in 1..=3 {
        assert!(
            prompt.contains(&format!("exercise\\\":{exercise}")),
            "{prompt}"
        );
    }
}

#[test]
fn what_leaves_for_another_machine_is_masked_and_each_one_dropped_is_counted() {
    let (_hub, pc, server) = machines();
    followed(&pc, &server);
    pc.user
        .call(
            "routine.edit",
            json!({"routine": "Coach", "event": {"kind": "signal", "source": "trainer"}}),
        )
        .unwrap();
    // Every signal of it: the server is told before pc goes.
    eventually("the server told", || {
        !lists(&server).contains("exercise-ended")
    });
    off(&pc);
    offline(&server, "pc");
    let token = "ghp_0123456789abcdefghijABCDEFGHIJ012345";

    for n in 0..25 {
        let said = say(
            &server,
            &format!("kind-{}", n % 5),
            json!({"exercise": n, "token": token}),
        );
        assert_eq!(said["followed"][0]["state"], "waits", "{said}");
    }

    let store =
        rusqlite::Connection::open(server.user.path("state/flottille/flottille.db")).unwrap();
    let waiting: Vec<String> = store
        .prepare("SELECT message FROM outbox WHERE id LIKE 'signal-%' ORDER BY seq")
        .unwrap()
        .query_map([], |row| row.get(0))
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap();
    assert_eq!(waiting.len(), 20);
    assert!(
        waiting.iter().all(|message| !message.contains("ghp_0123")),
        "{waiting:#?}"
    );
    let counted: u64 = waiting
        .iter()
        .map(|message| {
            let message: Value = serde_json::from_str(message).unwrap();
            message["signal"]["earlier"].as_u64().unwrap() + 1
        })
        .sum();
    assert_eq!(counted, 25, "{waiting:#?}");
}
