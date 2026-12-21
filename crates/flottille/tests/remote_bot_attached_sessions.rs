//! A session of another machine attached to a bot's task works for the bot (#2127, `docs/bots.md`,
//! "Its tasks"; `docs/remote.md`, "Machines are one"): the same as on one machine, its reports
//! waking the bot through the link, and given back when the bot detaches it. A hub served in the
//! test on 127.0.0.1 and two daemons, each with its own temporary HOME and XDG folders and fake
//! agents.

use crate::remote_bot_sessions::task_for;
use crate::remote_deliveries::script;
use crate::remote_launch::{Machine, a_while, allowing, eventually, pc_and_server, server_user};

use crate::common::mcp::{Mcp, server_of};
use flottille_core::store::Store;
use serde_json::json;

/// The bot Ada of `pc`, in Full, once it answered its first message: its id and its MCP session.
fn bot(pc: &Machine) -> (String, Mcp) {
    let made = pc
        .user
        .call(
            "bot.create",
            json!({"name": "Ada", "look": {"colour": "#3b82f6"}, "mode": "full"}),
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

/// The bodies of the deliveries of `kind` stored for `agent` on `machine`, newest first.
fn delivered(machine: &Machine, agent: &str, kind: &str) -> Vec<String> {
    Store::open_read_only(&machine.user.path("state/flottille/flottille.db"))
        .unwrap()
        .last_deliveries(agent, 64)
        .unwrap()
        .into_iter()
        .filter(|delivery| delivery.kind == kind)
        .map(|delivery| delivery.body)
        .collect()
}

fn wakes(machine: &Machine, bot: &str) -> Vec<String> {
    delivered(machine, bot, "session-turn-ended")
}

/// A session the user opens on `server`, in its own checkout of `app`, once its first turn
/// ended: its id.
fn users_session_on(server: &Machine) -> String {
    let folder = server.folder();
    server.user.git_init(&folder);
    std::fs::write(folder.join("README.md"), "app\n").unwrap();
    server.git(&folder, &["add", "."]);
    server.git(&folder, &["commit", "--quiet", "-m", "start"]);
    let id = server
        .user
        .call(
            "agent.run",
            json!({"project": "app", "message": "Cover the logout."}),
        )
        .unwrap()["agent"]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    eventually("its first turn", || server.agent(&id)["state"] == "idle");
    id
}

#[test]
fn a_users_session_on_another_machine_attached_to_a_bots_task_reports_to_the_bot_and_detaching_gives_it_back()
 {
    let (_hub, pc, server) = pc_and_server(server_user(allowing()), Some(""));
    script(
        &server,
        json!([
            {"when": "Cover the logout.", "do": [{"say": "Covered."}]},
            {"when": "Report now.", "do": [
                {"mcp": {"tool": "report", "arguments": {"text": "The logout is covered."}}},
                {"say": "Reported."}
            ]}
        ]),
    );
    let (bot, mcp) = bot(&pc);
    let task = task_for(&mcp, "Cover the logout");
    let session = users_session_on(&server);

    // Attached once this machine lists it.
    eventually("the bot attaches it", || {
        !mcp.call(
            "bot_task",
            json!({"action": "attach", "task": task, "sessions": [session]}),
        )
        .error
    });

    // Led by the bot there, as one it launched there is, and told once.
    eventually("the bot its pilot there", || {
        server.agent(&session)["bot"] == bot.as_str()
    });
    assert!(server.agent(&session)["led_by"].is_string());
    eventually("the session told", || {
        delivered(&server, &session, "pilot").len() == 1
    });
    let told = delivered(&server, &session, "pilot").remove(0);
    assert!(told.contains("You work for the bot Ada now"), "{told}");

    // Its report wakes the bot through the link.
    server
        .user
        .call(
            "agent.send",
            json!({"agent": session, "message": "Report now."}),
        )
        .unwrap();
    eventually("the report's wake", || !wakes(&pc, &bot).is_empty());
    assert!(wakes(&pc, &bot)[0].contains("it reported"));

    let detached = mcp.call(
        "bot_task",
        json!({"action": "detach", "task": task, "sessions": [session]}),
    );

    assert!(!detached.error, "{}", detached.text);
    eventually("given back there", || {
        server.agent(&session)["led_by"].is_null()
    });
    assert!(server.agent(&session)["bot"].is_null());
    eventually("the session told again", || {
        delivered(&server, &session, "pilot").len() == 2
    });
    let told = delivered(&server, &session, "pilot").remove(0);
    assert!(told.contains("no longer work for the bot Ada"), "{told}");
    // Its report is the user's again: the bot is not woken.
    let wakes_before = wakes(&pc, &bot).len();
    eventually("idle again", || server.agent(&session)["state"] == "idle");
    server
        .user
        .call(
            "agent.send",
            json!({"agent": session, "message": "Report now."}),
        )
        .unwrap();
    a_while();
    assert_eq!(wakes(&pc, &bot).len(), wakes_before);
}
