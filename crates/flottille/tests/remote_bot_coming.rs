//! What is coming for a bot of another machine (#2752, `docs/bots.md`, "What is coming"): seen
//! and removed from here as on its own machine, and the runs of a routine it made on a third
//! machine are its own there too. A hub served in the test on 127.0.0.1 and two daemons, each
//! with its own temporary HOME and XDG folders and fake agents.

use crate::common::mcp::Mcp;
use crate::remote_bot_reads::machines;
use crate::remote_bot_scope::{bot, passed};
use crate::remote_deliveries::{off, on};
use crate::remote_launch::{Machine, eventually};

use serde_json::{Value, json};

/// What is coming for Ada, bot of `machine`: of `part`, `wakes` or `routines`.
fn coming(machine: &Machine, bot: &str, part: &str) -> Vec<Value> {
    machine
        .user
        .call("bot.coming", json!({"bot": bot}))
        .unwrap()[part]
        .as_array()
        .unwrap()
        .clone()
}

fn two_days(mcp: &Mcp) {
    passed(&mcp.call(
        "wake",
        json!({"minutes": 2880, "why": "the demo: read notes/demo.md"}),
    ));
    passed(&mcp.call("wake", json!({"minutes": 1440, "why": "call the plumber"})));
}

#[test]
fn a_bot_of_another_machine_is_seen_and_a_wake_of_its_removed_from_here() {
    let (_hub, pc, server) = machines();
    let (ada, mcp) = bot(&pc, "ask", json!("all"));
    two_days(&mcp);
    // The user's own command, which the server's daemon sends to pc.
    let from_here = |args: &[&str]| {
        let mut whole = vec!["--machine", "pc", "bot", "coming", "Ada"];
        whole.extend(args);
        let out = server.user.run(&whole);
        assert!(out.status.success(), "{out:?}\n{}", pc.log());
        String::from_utf8_lossy(&out.stdout).into_owned()
    };

    let listed = from_here(&[]);
    assert!(
        listed.contains("the demo") && listed.contains("call the plumber"),
        "{listed}"
    );
    from_here(&["--remove", "1", "--yes"]);

    let left = coming(&pc, &ada, "wakes");
    assert_eq!(left.len(), 1, "{left:#?}");
    assert_eq!(left[0]["why"], "call the plumber");
    pc.user
        .call("bot.send", json!({"bot": ada, "message": "and now?"}))
        .unwrap();
    eventually("the bot told", || {
        pc.prompts()
            .iter()
            .any(|prompt| prompt.contains("The user removed your wake 1"))
    });
}

#[test]
fn a_routine_a_bot_made_on_another_machine_is_among_what_is_coming() {
    let (_hub, pc, server) = machines();
    let (ada, mcp) = bot(&pc, "full", json!(["app", "site"]));
    passed(&mcp.call(
        "routine",
        json!({"action": "create", "project": "site", "name": "pages",
            "schedule": "every day 07:00", "prompt": "List the pages to review"}),
    ));

    let there = || coming(&pc, &ada, "routines").pop();
    eventually("the routine of the server said here", || there().is_some());
    let row = there().unwrap();
    assert_eq!(row["name"], "pages", "{row:#}");
    assert_eq!(row["machine"], "server", "{row:#}");

    // Off, its machine still has it to run.
    off(&server);
    assert!(there().is_some());
}

/// The machine that holds the routine restarted since it last said it, and the routine was paused
/// before it said anything again.
#[test]
fn a_routine_paused_after_a_restart_of_its_machine_is_no_longer_coming() {
    let (_hub, pc, server) = machines();
    let (ada, mcp) = bot(&pc, "full", json!(["app", "site"]));
    passed(&mcp.call(
        "routine",
        json!({"action": "create", "project": "site", "name": "pages",
            "schedule": "every day 07:00", "prompt": "List the pages to review"}),
    ));
    eventually("the routine said here", || {
        coming(&pc, &ada, "routines").len() == 1
    });

    off(&pc);
    off(&server);
    on(&server);
    server
        .user
        .call("routine.pause", json!({"routine": "pages"}))
        .unwrap();
    on(&pc);

    eventually("nothing comes back", || {
        coming(&pc, &ada, "routines").is_empty()
    });
}

#[test]
fn a_routine_paused_on_another_machine_is_no_longer_coming() {
    let (_hub, pc, server) = machines();
    let (ada, mcp) = bot(&pc, "full", json!(["app", "site"]));
    passed(&mcp.call(
        "routine",
        json!({"action": "create", "project": "site", "name": "pages",
            "schedule": "every day 07:00", "prompt": "List the pages to review"}),
    ));
    eventually("the routine said here", || {
        coming(&pc, &ada, "routines").len() == 1
    });

    server
        .user
        .call("routine.pause", json!({"routine": "pages"}))
        .unwrap();

    eventually("nothing coming", || {
        coming(&pc, &ada, "routines").is_empty()
    });
}
