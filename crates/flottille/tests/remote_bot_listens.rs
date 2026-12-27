//! What a program announces on one machine wakes a bot of another (#2365, #2397, `docs/bots.md`,
//! "What it listens to"; `docs/remote.md`, "Machines are one"): through the code of one machine,
//! kept while the bot's is off. A hub served in the test on 127.0.0.1 and two daemons, each with
//! its own temporary HOME and XDG folders and fake agents; the server alone has a session bus, a
//! private `dbus-daemon` of the test's own.

use std::time::Duration;

use crate::common::desktop::Bus;
use crate::common::mcp::Mcp;
use crate::remote_asks::offline;
use crate::remote_bot_reads::machines;
use crate::remote_bot_scope::{bot, passed};
use crate::remote_deliveries::{off, on, prompts_with};
use crate::remote_launch::{Machine, a_while, eventually, prompted};

use serde_json::{Value, json};

const WAKE: &str = "[flottille:announced]";

fn announce(bus: &Bus, name: &str, data: Value) {
    let connection = zbus::blocking::connection::Builder::address(bus.address())
        .unwrap()
        .build()
        .unwrap();
    connection
        .emit_signal(
            None::<&str>,
            "/app/timer",
            "app.timer",
            name,
            &data.to_string(),
        )
        .unwrap();
}

/// Ada of pc listens to `events` of app.timer that meet `condition`, and the server hears them for it.
fn listening(bus: &Bus, pc: &Machine, events: Value, condition: Value) -> Mcp {
    let (_, mcp) = bot(pc, "ask", json!("all"));
    passed(&mcp.call(
        "listen",
        json!({"action": "add", "title": "Practice", "program": "app.timer", "events": events,
            "condition": condition}),
    ));
    passed(&mcp.call(
        "listen",
        json!({"action": "add", "title": "Probe", "program": "app.timer", "events": ["Probe"],
            "condition": {"field": "never", "is": "equal", "value": 1}}),
    ));
    eventually("the server hears for pc", || {
        announce(bus, "Probe", json!(null));
        std::thread::sleep(Duration::from_millis(500));
        listen(pc, "Probe")["last"] != json!([])
    });
    mcp
}

fn listen(machine: &Machine, title: &str) -> Value {
    let listed = machine.user.call("bot.listens", json!({})).unwrap();
    listed["listens"]
        .as_array()
        .unwrap()
        .iter()
        .find(|listen| listen["title"] == title)
        .cloned()
        .unwrap_or(Value::Null)
}

fn woken(pc: &Machine) -> String {
    pc.prompts()
        .into_iter()
        .find(|prompt| prompt.contains(WAKE))
        .unwrap()
}

#[test]
fn an_event_of_another_program_wakes_the_bot_that_follows_it() {
    let (_hub, pc, server) = machines();
    let Some(bus) = Bus::start(&server.user) else {
        return;
    };
    listening(&bus, &pc, json!(["Finished"]), json!("none"));

    announce(&bus, "Started", json!({"id": 41}));
    announce(&bus, "Finished", json!({"id": 42, "score": 51}));

    prompted(&pc, WAKE);
    a_while();
    assert_eq!(prompts_with(&pc, WAKE), 1);
    let prompt = woken(&pc);
    assert!(prompt.contains("on server"), "{prompt}");
    assert!(prompt.contains("id\\\":42"), "{prompt}");
    assert!(!prompt.contains("id\\\":41"), "{prompt}");
    let shown = listen(&pc, "Practice");
    assert_eq!(shown["last"][0]["machine"], "server", "{shown}");
    assert_eq!(listen(&server, "Practice"), Value::Null, "it is pc's");
}

#[test]
fn an_event_for_a_bot_whose_machine_is_off_waits_for_it() {
    let (_hub, pc, server) = machines();
    let Some(bus) = Bus::start(&server.user) else {
        return;
    };
    listening(&bus, &pc, json!(["Finished"]), json!("none"));
    off(&pc);
    offline(&server, "pc");
    let token = "ghp_0123456789abcdefghijABCDEFGHIJ012345";

    let waiting = || -> Vec<Value> {
        let store =
            rusqlite::Connection::open(server.user.path("state/flottille/flottille.db")).unwrap();
        store
            .prepare("SELECT message FROM outbox WHERE id LIKE 'announced-%'")
            .unwrap()
            .query_map([], |row| row.get::<_, String>(0))
            .unwrap()
            .map(|message| serde_json::from_str(&message.unwrap()).unwrap())
            .collect()
    };
    let kept = || {
        let events = |message: &Value| message["announced"]["events"].as_array().unwrap().len();
        waiting().iter().map(events).sum::<usize>()
    };
    for score in 1..=3 {
        announce(&bus, "Finished", json!({"score": score, "key": token}));
        eventually("it is kept", || kept() == score);
    }
    let waits = waiting();
    assert_eq!(waits.len(), 1, "one message: {waits:?}");
    assert!(!waits[0].to_string().contains("ghp_0123"), "{waits:?}");

    on(&pc);
    prompted(&pc, WAKE);
    a_while();
    assert_eq!(prompts_with(&pc, WAKE), 1, "told together");
    let prompt = woken(&pc);
    for score in 1..=3 {
        assert!(prompt.contains(&format!("score\\\":{score}")), "{prompt}");
    }
    assert!(waiting().is_empty(), "each was taken");
}

#[test]
fn a_bot_finds_the_name_of_a_program_of_another_machine() {
    let (_hub, pc, server) = machines();
    let Some(bus) = Bus::start(&server.user) else {
        return;
    };
    let (_, mcp) = bot(&pc, "ask", json!("all"));

    eventually("found from pc", || {
        let heard = mcp.call("listen", json!({"action": "heard"}));
        announce(&bus, "Finished", json!({"score": 51}));
        std::thread::sleep(Duration::from_millis(500));
        heard.text.contains("app.timer Finished") && heard.text.contains("on server")
    });
}

#[test]
fn a_night_of_others_never_hides_the_event_a_bot_that_is_off_waits_for() {
    let (_hub, pc, server) = machines();
    let Some(bus) = Bus::start(&server.user) else {
        return;
    };
    let under = json!({"field": "score", "is": "less", "value": 60});
    listening(&bus, &pc, json!("all"), under);
    // One it holds back is on its page all the same, while the machines are linked.
    announce(&bus, "Finished", json!({"score": 99}));
    eventually("held back on pc", || {
        let shown = listen(&pc, "Practice");
        shown["last"][0]["value"] == "99" && shown["last"][0]["held"] == "condition"
    });
    off(&pc);
    offline(&server, "pc");

    announce(&bus, "Finished", json!({"score": 51}));
    for score in 100..160 {
        announce(&bus, "Finished", json!({"score": score}));
        announce(&bus, "Progress", json!({"score": score}));
    }
    std::thread::sleep(Duration::from_secs(12));

    on(&pc);
    prompted(&pc, WAKE);
    a_while();
    assert_eq!(prompts_with(&pc, WAKE), 1);
    let prompt = woken(&pc);
    assert!(prompt.contains("score\\\":51"), "{prompt}");
    assert!(!prompt.contains("score\\\":1"), "{prompt}");
}
