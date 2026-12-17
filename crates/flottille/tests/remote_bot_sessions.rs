//! The sessions a bot launches on another machine (`docs/bots.md`, "The sessions it launches";
//! `docs/remote.md`, "Machines are one"): `agent_launch` with `machine`, a session led by the bot
//! there, which wakes it through the link as one of its machine does: when it reports, never at a
//! plain end of a turn. A hub served in the test on 127.0.0.1 and two daemons, each with its own
//! temporary HOME and XDG folders and fake agents.

use crate::remote_deliveries::script;
use crate::remote_launch::{
    Machine, a_while, allowing, done, eventually, id_in, launched, pc_and_server, prompted,
    server_user,
};

use crate::common::mcp::{Mcp, server_of};
use flottille_core::store::Store;
use serde_json::json;

/// The bot Ada of `pc`, at home in `app`, in Full, once it answered its first message: its id and
/// its MCP session.
fn bot(pc: &Machine) -> (String, Mcp) {
    let made = pc
        .user
        .call(
            "bot.create",
            json!({"name": "Ada", "look": {"colour": "#3b82f6"}, "home": "app", "mode": "full"}),
        )
        .unwrap();
    let id = made["bot"]["id"].as_str().unwrap().to_owned();
    let opened = pc.user.received_requests("session/new").len();
    pc.user
        .call("bot.send", json!({"bot": id, "message": "hello"}))
        .unwrap();
    let (url, authorization) = server_of(&pc.user, opened);
    eventually("the bot's answer", || pc.agent(&id)["state"] == "idle");
    (id, Mcp::initialize(&url, &authorization))
}

/// The wakes stored for `agent` on `machine`.
fn wakes(machine: &Machine, agent: &str) -> Vec<String> {
    Store::open_read_only(&machine.user.path("state/flottille/flottille.db"))
        .unwrap()
        .last_deliveries(agent, 64)
        .unwrap()
        .into_iter()
        .filter(|delivery| delivery.kind == "session-turn-ended")
        .map(|delivery| delivery.body)
        .collect()
}

/// The bot of `pc` launches a session on the server, led by it, started with `brief`: the bot's
/// id and the session's id there.
fn launched_by_bot(pc: &Machine, server: &Machine, brief: &str) -> (String, String) {
    pc.wait_for_offer("server", 12);
    let (bot, mcp) = bot(pc);
    let answer = launched(
        &mcp,
        json!({"kind": "led", "machine": "server", "title": "Finish the export", "brief": brief}),
    );
    let session = id_in(done(&answer));
    prompted(server, brief);
    (bot, session)
}

#[test]
fn a_bot_launches_on_another_machine_and_its_session_s_report_wakes_it_through_the_link() {
    let (_hub, pc, server) = pc_and_server(server_user(allowing()), Some(""));
    script(
        &server,
        json!([{"when": "Finish the export.", "times": 1, "do": [
            {"mcp": {"tool": "report", "arguments": {"text": "The export is finished."}}},
            {"say": "The export is finished, CSV and JSON."}
        ]}]),
    );

    let (bot, session) = launched_by_bot(&pc, &server, "Finish the export.");

    eventually("the report's wake", || !wakes(&pc, &bot).is_empty());
    let woken = wakes(&pc, &bot).remove(0);
    assert!(woken.contains("it reported"), "{woken}");
    assert!(woken.contains(&session), "{woken}");
    // A root of the server's project there, led by the bot.
    let there = server.agent(&session);
    assert!(there["parent"].is_null(), "{there}");
    assert!(there["led_by"].is_string(), "{there}");
    assert_eq!(there["bot"], bot.as_str(), "{there}");
}

#[test]
fn a_plain_turn_of_a_bot_s_session_on_another_machine_does_not_wake_it() {
    let (_hub, pc, server) = pc_and_server(server_user(allowing()), Some(""));
    script(
        &server,
        json!([{"when": "Finish the export.", "times": 1, "do": [{"say": "Working on it."}]}]),
    );

    let (bot, session) = launched_by_bot(&pc, &server, "Finish the export.");

    eventually("its first turn there", || {
        server.agent(&session)["state"] == "idle"
    });
    a_while();
    assert!(wakes(&pc, &bot).is_empty(), "{:?}", wakes(&pc, &bot));
}
