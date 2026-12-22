//! The mode of a tree is one wherever its agents run (#2262, `docs/remote.md`, "Machines are
//! one"): the user's change of a session's or a bot's mode reaches its agents on the other
//! machines, before anything else that waits for them. A hub served in the test on 127.0.0.1 and
//! two daemons, each with its own temporary HOME and XDG folders and fake agents; a machine "off"
//! is its daemon stopped.

use crate::common::mcp::Mcp;
use crate::remote_asks::offline;
use crate::remote_bot_reads::machines;
use crate::remote_bot_scope::{bot, passed};
use crate::remote_bot_writes::store;
use crate::remote_deliveries::{off, on, prompts_with, script};
use crate::remote_launch::{
    Machine, allowing, eventually, folder_of, id_in, launched, pc_and_server, prompted,
    server_user, titled,
};

use serde_json::{Value, json};

const BRIEF: &str = "Prepare the settings of the export.";

/// The server's agent asks what is next, and writes the file each message names: one Ask and Auto
/// hold, and Full lets through.
fn writes(server: &Machine) {
    let next = json!({"mcp": {"tool": "ask", "arguments": {"question": "What is next?"}}});
    let write = |file: &str| json!({"mcp": {"tool": "fs_write", "arguments": {"path": file, "content": "A=1\n"}}});
    script(
        server,
        json!([
            {"when": BRIEF, "times": 1, "do": [next, {"say": "Waiting."}]},
            {"when": "Write the first file.", "times": 1,
                "do": [write(".env.first"), next, {"say": "Waiting."}]},
            {"when": "Write the second file.", "times": 1,
                "do": [write(".env.second"), next, {"say": "Waiting."}]}
        ]),
    );
}

/// A session of `pc` in `mode` with a child on the server that waits for its next message: the
/// session, its MCP session and the child.
fn session(pc: &Machine, server: &Machine, mode: &str) -> (String, Mcp, String) {
    writes(server);
    pc.wait_for_offer("server", 12);
    let (root, mcp) = pc.root(mode);
    let answer = launched(
        &mcp,
        json!({"kind": "child", "machine": "server", "title": "Prepare the export",
            "brief": BRIEF}),
    );
    let child = id_in(passed(&answer));
    waiting(pc, server, &child);
    (root, mcp, child)
}

/// The same of a bot of `pc`, its agent in a project of the server.
fn a_bot(pc: &Machine, server: &Machine, mode: &str) -> (String, Mcp, String) {
    writes(server);
    let (ada, mcp) = bot(pc, mode, json!(["app", "site"]));
    let answer = mcp.call(
        "agent_launch",
        json!({"kind": "child", "project": "site", "title": "Prepare the export",
            "brief": BRIEF}),
    );
    let child = id_in(passed(&answer));
    waiting(pc, server, &child);
    (ada, mcp, child)
}

fn waiting(pc: &Machine, server: &Machine, child: &str) {
    prompted(pc, "What is next?");
    at_rest(server, child);
}

fn at_rest(server: &Machine, child: &str) {
    eventually("the agent at rest", || {
        store(server).agent(child).unwrap().unwrap().state.as_str() == "idle"
    });
}

fn session_mode(pc: &Machine, root: &str, mode: &str) {
    pc.user
        .call("agent.mode", json!({"agent": root, "mode": mode}))
        .unwrap();
}

fn bot_mode(pc: &Machine, bot: &str, mode: &str) {
    pc.user
        .call("bot.set", json!({"bot": bot, "mode": mode}))
        .unwrap();
}

fn tell(mcp: &Mcp, child: &str, message: &str) {
    passed(&mcp.call("agent_send", json!({"agent_id": child, "message": message})));
}

fn mode_of(server: &Machine, child: &str) -> Value {
    server.agent(child)["gate_mode"].clone()
}

/// The cards the server's agent waits for, by the file each would write.
fn cards(server: &Machine, child: &str) -> Vec<String> {
    store(server)
        .pending_requests_of(child)
        .unwrap()
        .iter()
        .map(|request| request.arguments["path"].as_str().unwrap().to_owned())
        .collect()
}

fn wrote(server: &Machine, child: &str, file: &str) -> bool {
    folder_of(&server.agent(child)).join(file).exists()
}

/// `root`'s tree goes from Full to Ask, then back, `change` the user's change of its mode: its
/// agent on the server writes on a card, then with none.
fn followed(
    pc: &Machine,
    server: &Machine,
    (root, mcp, child): (String, Mcp, String),
    change: fn(&Machine, &str, &str),
) {
    assert_eq!(mode_of(server, &child), "full");

    change(pc, &root, "ask");
    // Taken there by the time the user is answered.
    assert_eq!(mode_of(server, &child), "ask");
    tell(&mcp, &child, "Write the first file.");
    eventually("the card", || cards(server, &child) == [".env.first"]);
    assert!(!wrote(server, &child, ".env.first"));
    prompted(server, "switched this session out of Full mode, to Ask");
    at_rest(server, &child);

    change(pc, &root, "full");
    assert_eq!(mode_of(server, &child), "full");
    tell(&mcp, &child, "Write the second file.");
    eventually("the write", || wrote(server, &child, ".env.second"));
    assert_eq!(cards(server, &child), [".env.first"]);
    prompted(server, "switched this session to Full mode");
}

/// The same with the server off during each change, and a message kept for its agent before it.
fn followed_once_back(
    pc: &Machine,
    server: &Machine,
    (root, mcp, child): (String, Mcp, String),
    change: fn(&Machine, &str, &str),
) {
    let away = |message: &str, mode: &str| {
        off(server);
        offline(pc, "server");
        tell(&mcp, &child, message);
        change(pc, &root, mode);
        on(server);
        prompted(server, message);
    };

    away("Write the first file.", "ask");
    eventually("the card", || cards(server, &child) == [".env.first"]);
    assert!(!wrote(server, &child, ".env.first"));
    at_rest(server, &child);

    away("Write the second file.", "full");
    eventually("the write", || wrote(server, &child, ".env.second"));
    assert_eq!(cards(server, &child), [".env.first"]);
}

#[test]
fn a_session_s_agent_on_another_machine_follows_its_mode_both_ways() {
    let (_hub, pc, server) = pc_and_server(server_user(allowing()), Some(""));
    let tree = session(&pc, &server, "full");
    followed(&pc, &server, tree, session_mode);
}

#[test]
fn a_bot_s_agent_on_another_machine_follows_its_mode_both_ways() {
    let (_hub, pc, server) = machines();
    let tree = a_bot(&pc, &server, "full");
    followed(&pc, &server, tree, bot_mode);
}

#[test]
fn a_machine_off_takes_a_session_s_mode_before_what_waited_for_it() {
    let (_hub, pc, server) = pc_and_server(server_user(allowing()), Some(""));
    let tree = session(&pc, &server, "full");
    followed_once_back(&pc, &server, tree, session_mode);
}

#[test]
fn a_machine_off_takes_a_bot_s_mode_before_what_waited_for_it() {
    let (_hub, pc, server) = machines();
    let tree = a_bot(&pc, &server, "full");
    followed_once_back(&pc, &server, tree, bot_mode);
}

#[test]
fn a_mode_changed_while_an_agent_starts_on_another_machine_reaches_it() {
    let (_hub, pc, server) = pc_and_server(server_user(allowing()), Some(""));
    writes(&server);
    pc.wait_for_offer("server", 12);
    let (root, mcp) = pc.root("full");
    let slow = pc.user.path("slow-call");
    std::fs::write(&slow, "").unwrap();

    let child = std::thread::scope(|scope| {
        let launching = scope.spawn(|| {
            let answer = launched(
                &mcp,
                json!({"kind": "child", "machine": "server", "title": "Prepare the export",
                    "brief": BRIEF}),
            );
            id_in(passed(&answer))
        });
        prompted(&server, BRIEF);
        // Started there, and not yet known here.
        session_mode(&pc, &root, "ask");
        std::fs::remove_file(&slow).unwrap();
        launching.join().unwrap()
    });

    assert_eq!(titled(&server, "Prepare the export")["id"], child.as_str());
    eventually("the mode taken", || mode_of(&server, &child) == "ask");
}

#[test]
fn the_user_is_told_that_an_agent_keeps_its_mode_on_a_machine_of_before() {
    let before = server_user(allowing()).with_env("FLOTTILLE_TEST_NO_TREE_MODE", "1");
    let (_hub, pc, server) = pc_and_server(before, Some(""));
    let (root, mcp, child) = session(&pc, &server, "full");

    session_mode(&pc, &root, "ask");

    let said = format!(
        "\"Prepare the export\" (agent {child}) on server keeps the mode it had: server runs an \
         older Flottille: update it, then set the mode again."
    );
    eventually("the user told", || {
        pc.user.call("inbox.list", json!({})).unwrap()["entries"]
            .as_array()
            .unwrap()
            .iter()
            .any(|entry| entry["text"] == said.as_str())
    });
    assert_eq!(mode_of(&server, &child), "full");
    // Nothing else changes there: its parent still writes to it, and it goes on.
    tell(&mcp, &child, "Write the first file.");
    eventually("the write", || wrote(&server, &child, ".env.first"));
    assert_eq!(prompts_with(&server, "out of Full mode"), 0);
}
