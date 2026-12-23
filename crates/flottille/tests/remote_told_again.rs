//! What Flottille tells an agent of a session it leads on another machine reaches it, as of one it
//! leads on its own (#2358; `docs/remote.md`, "Machines are one"): the same scenarios as
//! `told_again.rs`, across the link. A hub served in the test on 127.0.0.1 and two daemons, each
//! with its own temporary HOME and XDG folders and fake agents.

use crate::remote_bot_sessions::{launched_by_bot, wakes};
use crate::remote_deliveries::script;
use crate::remote_launch::{
    Machine, TestHub, a_while, allowing, eventually, pc_and_server, prompted, server_user,
};
use crate::remote_led::led_on_server;

use flottille_core::store::Store;
use serde_json::{Value, json};

const LEADERS: [&str; 2] = ["pilot", "bot"];

/// A session of the server led by a `pilot` or a `bot` of pc, briefed `Finish the export.`: the
/// machines, the leader's id and the session's. What the fake agents of each play is theirs.
fn led(which: &str, on_pc: Value, on_server: Value) -> (TestHub, Machine, Machine, String, String) {
    let (hub, pc, server) = pc_and_server(
        server_user(allowing()).with_env("FLOTTILLE_TEST_CLOCK", "1"),
        Some(""),
    );
    script(&pc, on_pc);
    script(&server, on_server);
    let (leader, session) = match which {
        "bot" => launched_by_bot(&pc, &server, "Finish the export."),
        _ => {
            let (session, root, _, _) = led_on_server(&pc, &server, "Finish the export.", "full");
            (root, session)
        }
    };
    (hub, pc, server, leader, session)
}

/// A session that reports in the middle of its turn, which ends once `release` is there.
fn middle_of_a_turn() -> Value {
    json!([{"when": "Finish the export.", "times": 1, "do": [
        {"mcp": {"tool": "report", "arguments": {"text": "The CSV is finished."}}},
        {"hold": "release"},
        {"say": "All of it is pushed."}]}])
}

#[test]
fn a_report_made_in_the_middle_of_a_turn_on_another_machine_reaches_its_leader_within_the_minute() {
    for which in LEADERS {
        let (_hub, pc, server, leader, session) = led(which, json!([]), middle_of_a_turn());

        eventually("its report", || {
            Store::open_read_only(&server.user.path("state/flottille/flottille.db"))
                .unwrap()
                .last_agent_events(&session, "agent.reported", 1)
                .unwrap()
                .len()
                == 1
        });
        a_while();
        assert!(wakes(&pc, &leader).is_empty(), "{which}: too soon");
        server
            .user
            .call("test.advance", json!({"ms": 61_000}))
            .unwrap();
        eventually("the report told", || wakes(&pc, &leader).len() == 1);
        let told = wakes(&pc, &leader).remove(0);
        assert!(
            told.contains("goes on with its turn: it reported."),
            "{which}: {told}"
        );
        assert!(
            told.contains("Its report:\n\nThe CSV is finished."),
            "{which}: {told}"
        );
        assert_eq!(server.agent(&session)["state"], "working", "{which}");

        // The end of that turn says that it ended, and not the report again.
        std::fs::write(server.user.path("fake/release"), "").unwrap();
        eventually("the end told", || wakes(&pc, &leader).len() == 2);
        a_while();
        let told = wakes(&pc, &leader);
        assert_eq!(told.len(), 2, "{which}: {told:?}");
        let end = &told[0];
        assert!(end.contains("ended a turn"), "{which}: {end}");
        assert!(end.contains("All of it is pushed."), "{which}: {end}");
        assert!(!end.contains("it reported"), "{which}: {end}");
        assert!(!end.contains("The CSV is finished."), "{which}: {end}");
    }
}

#[test]
fn the_end_of_a_session_of_another_machine_too() {
    for which in LEADERS {
        let (_hub, pc, server, _, session) = led(
            which,
            json!([
                {"when": "your last turn was cut", "do": [{"say": "Read."}]},
                {"when": "Your following of it is over.", "times": 1, "do": [{"die": 3}]}
            ]),
            json!([]),
        );

        server
            .user
            .call("agent.stop", json!({"agent": session}))
            .unwrap();

        prompted(&pc, "your last turn was cut");
        let resumed = pc
            .prompts()
            .into_iter()
            .find(|prompt| prompt.contains("your last turn was cut"))
            .unwrap();
        assert!(resumed.contains("is given again"), "{which}: {resumed}");
        assert!(
            resumed.contains("Your following of it is over."),
            "{which}: {resumed}"
        );
        assert!(resumed.contains(&session), "{which}: {resumed}");
    }
}
