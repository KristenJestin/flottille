//! The mode of a tree is one wherever its agents run (#2262, `docs/remote.md`, "Machines are
//! one"): the user's change of a session's or a bot's mode reaches its agents on the other
//! machines, before anything else that waits for them. A hub served in the test on 127.0.0.1 and
//! two daemons (three in one), each with its own temporary HOME and XDG folders and fake agents; a
//! machine "off" is its daemon stopped, a link down with both running is the hub stopped.

use crate::common::mcp::Mcp;
use crate::remote_asks::offline;
use crate::remote_bot_reads::machines;
use crate::remote_bot_scope::{bot, passed};
use crate::remote_bot_writes::{cut_the_next_call, store, was_cut};
use crate::remote_deliveries::{off, on, prompts_with, script};
use crate::remote_launch::{
    Machine, allowing, eventually, folder_of, id_in, launched, pair, pc_and_server, prompted,
    sent_with, server_user, titled,
};

use flottille_link::{Call, MachineMessage};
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

/// The child of a session of pc started on `machine`.
fn start_on(mcp: &Mcp, machine: &str) -> String {
    let answer = launched(
        mcp,
        json!({"kind": "child", "machine": machine, "title": "Prepare the export",
            "brief": BRIEF}),
    );
    id_in(passed(&answer))
}

/// The agent of a bot of pc started in the server's project.
fn start_in_site(mcp: &Mcp) -> String {
    let answer = mcp.call(
        "agent_launch",
        json!({"kind": "child", "project": "site", "title": "Prepare the export",
            "brief": BRIEF}),
    );
    id_in(passed(&answer))
}

/// A session of `pc` in `mode` with a child on the server that waits for its next message: the
/// session, its MCP session and the child.
fn session(pc: &Machine, server: &Machine, mode: &str) -> (String, Mcp, String) {
    writes(server);
    pc.wait_for_offer("server", 12);
    let (root, mcp) = pc.root(mode);
    let child = start_on(&mcp, "server");
    waiting(pc, server, &child);
    (root, mcp, child)
}

/// The same of a bot of `pc`, its agent in a project of the server.
fn a_bot(pc: &Machine, server: &Machine, mode: &str) -> (String, Mcp, String) {
    writes(server);
    let (ada, mcp) = bot(pc, mode, json!(["app", "site"]));
    let child = start_in_site(&mcp);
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

/// `start` launches the server's agent, its answer slow to come back, and `change` leaves Full
/// meanwhile: the agent takes it.
fn followed_while_it_starts(
    pc: &Machine,
    server: &Machine,
    start: impl FnOnce() -> String + Send,
    change: impl FnOnce(),
) {
    let slow = pc.user.path("slow-call");
    std::fs::write(&slow, "").unwrap();
    let child = std::thread::scope(|scope| {
        let starting = scope.spawn(start);
        prompted(server, BRIEF);
        // Started there, and not yet known here.
        change();
        std::fs::remove_file(&slow).unwrap();
        starting.join().unwrap()
    });
    assert_eq!(titled(server, "Prepare the export")["id"], child.as_str());
    eventually("the mode taken", || mode_of(server, &child) == "ask");
}

#[test]
fn a_mode_changed_while_a_session_s_agent_starts_on_another_machine_reaches_it() {
    let (_hub, pc, server) = pc_and_server(server_user(allowing()), Some(""));
    writes(&server);
    pc.wait_for_offer("server", 12);
    let (root, mcp) = pc.root("full");
    followed_while_it_starts(
        &pc,
        &server,
        || start_on(&mcp, "server"),
        || session_mode(&pc, &root, "ask"),
    );
}

#[test]
fn a_mode_changed_while_a_bot_s_agent_starts_on_another_machine_reaches_it() {
    let (_hub, pc, server) = machines();
    writes(&server);
    let (ada, mcp) = bot(&pc, "full", json!(["app", "site"]));
    followed_while_it_starts(
        &pc,
        &server,
        || start_in_site(&mcp),
        || bot_mode(&pc, &ada, "ask"),
    );
}

/// What the user of `pc` was told of agents that kept their mode: each text of the inbox, and
/// whether it is over.
fn told(pc: &Machine) -> Vec<(String, bool)> {
    pc.user.call("inbox.list", json!({})).unwrap()["entries"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|entry| {
            let text = entry["text"].as_str().unwrap_or_default();
            text.contains("is still in")
        })
        .map(|entry| {
            (
                entry["text"].as_str().unwrap().to_owned(),
                entry["resolved"] == true,
            )
        })
        .collect()
}

/// The same in the notification centre: how many wait, and how many are over.
fn notices(pc: &Machine) -> (usize, usize) {
    let listed = pc.user.call("notifications.list", json!({})).unwrap();
    let rows: Vec<bool> = listed["notifications"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|row| row["title"] == "An agent on another machine keeps its mode")
        .map(|row| row["resolved"] == true)
        .collect();
    let over = rows.iter().filter(|over| **over).count();
    (rows.len() - over, over)
}

fn until_back(child: &str, machine: &str) -> String {
    format!(
        "\"Prepare the export\" (agent {child}) on {machine} is still in Full until {machine} is \
         back."
    )
}

#[test]
fn an_agent_left_in_full_by_a_link_down_is_said_once_then_follows() {
    let (mut hub, pc, server) = pc_and_server(server_user(allowing()), Some(""));
    let (root, _mcp, child) = session(&pc, &server, "full");
    hub.stop();
    offline(&pc, "server");

    session_mode(&pc, &root, "ask");
    // Told by the time the user is answered, and once however often the mode changes.
    assert_eq!(told(&pc), [(until_back(&child, "server"), false)]);
    session_mode(&pc, &root, "auto");
    assert_eq!(told(&pc).len(), 1);
    eventually("the notice", || notices(&pc) == (1, 0));
    assert_eq!(mode_of(&server, &child), "full");

    hub.start_again();
    eventually("the mode taken", || mode_of(&server, &child) == "auto");
    eventually("the notice over", || notices(&pc) == (0, 1));
    let said = format!("{} This is over since.", until_back(&child, "server"));
    assert_eq!(told(&pc), [(said, true)]);
}

#[test]
fn a_mode_whose_link_is_cut_as_it_is_sent_is_followed() {
    let (_hub, pc, server) = pc_and_server(server_user(allowing()), Some(""));
    let (root, _mcp, child) = session(&pc, &server, "full");
    cut_the_next_call(&server, "before");

    session_mode(&pc, &root, "ask");

    assert!(was_cut(&server));
    // As soon as they are linked again, and nothing is left said.
    eventually("the mode taken", || mode_of(&server, &child) == "ask");
    eventually("nothing said to wait", || {
        told(&pc).iter().all(|(_, over)| *over) && notices(&pc).0 == 0
    });
}

#[test]
fn a_machine_restarted_after_the_change_keeps_the_mode_and_says_it_once() {
    let (_hub, pc, server) = pc_and_server(server_user(allowing()), Some(""));
    let (root, mcp, child) = session(&pc, &server, "full");
    session_mode(&pc, &root, "ask");

    off(&server);
    offline(&pc, "server");
    on(&server);
    pc.wait_for("server");

    tell(&mcp, &child, "Write the first file.");
    eventually("the card", || cards(&server, &child) == [".env.first"]);
    assert_eq!(mode_of(&server, &child), "ask");
    // The mode sent again at the link is no change there.
    let changes = store(&server)
        .events_named(&["agent.gate_mode_changed"], 0)
        .unwrap()
        .into_iter()
        .filter(|event| event.data["agent"] == child.as_str())
        .count();
    assert_eq!(changes, 1);
    assert_eq!(told(&pc), []);
}

#[test]
fn two_changes_at_once_leave_the_same_mode_on_both_machines() {
    let (_hub, pc, server) = pc_and_server(server_user(allowing()), Some(""));
    let (root, _mcp, child) = session(&pc, &server, "full");

    for _ in 0..3 {
        std::thread::scope(|scope| {
            for mode in ["ask", "full"] {
                let (pc, root) = (&pc, &root);
                scope.spawn(move || session_mode(pc, root, mode));
            }
        });
        assert_eq!(mode_of(&server, &child), mode_of(&pc, &root));
    }
}

#[test]
fn the_agents_of_a_session_on_two_machines_follow_each_when_it_can() {
    let (hub, pc, server) = pc_and_server(server_user(allowing()), Some(""));
    let laptop = Machine::of(server_user(allowing()));
    pair(&hub, &laptop, "laptop", "runner");
    laptop.register("");
    writes(&laptop);
    let (root, mcp, child) = session(&pc, &server, "full");
    pc.wait_for_offer("laptop", 12);
    let other = start_on(&mcp, "laptop");
    prompted(&laptop, BRIEF);
    at_rest(&laptop, &other);
    off(&laptop);
    offline(&pc, "laptop");

    session_mode(&pc, &root, "ask");

    assert_eq!(mode_of(&server, &child), "ask");
    assert_eq!(told(&pc), [(until_back(&other, "laptop"), false)]);
    on(&laptop);
    eventually("the mode taken", || mode_of(&laptop, &other) == "ask");
    eventually("the notice over", || notices(&pc) == (0, 1));
}

#[test]
fn a_mode_for_an_agent_that_is_not_there_says_it_is_gone() {
    let (_hub, pc, server) = pc_and_server(server_user(allowing()), Some(""));
    let (root, _mcp, child) = session(&pc, &server, "auto");
    let call = MachineMessage::Call(Box::new(Call {
        id: "mode-1".into(),
        launch: "none".into(),
        caller: root,
        agent: child.clone(),
        tool: "tree-mode".into(),
        arguments: "{}".into(),
        project: "app".into(),
        mode: "full".into(),
        ..Call::default()
    }));

    let answers = sent_with(&pc.stand_in(), &server, vec![call]);

    assert_eq!(answers[0].as_ref().unwrap()["gone"], true, "{answers:?}");
    assert_eq!(mode_of(&server, &child), "auto");
}

#[test]
fn an_agent_on_a_machine_of_before_keeps_its_mode_until_it_is_updated() {
    let (_hub, pc, server) = pc_and_server(server_user(allowing()), Some(""));
    let before = server.user.path("no-tree-mode");
    std::fs::write(&before, "").unwrap();
    let (root, mcp, child) = session(&pc, &server, "full");
    let again = || {
        off(&server);
        offline(&pc, "server");
        on(&server);
        pc.wait_for("server");
    };

    session_mode(&pc, &root, "ask");

    let said = format!(
        "\"Prepare the export\" (agent {child}) on server is still in Full: server runs an older \
         Flottille. It follows once server is updated."
    );
    assert_eq!(told(&pc), [(said.clone(), false)]);
    assert_eq!(mode_of(&server, &child), "full");
    // Nothing else changes there: its parent still writes to it, and it goes on.
    tell(&mcp, &child, "Write the first file.");
    eventually("the write", || wrote(&server, &child, ".env.first"));
    assert_eq!(prompts_with(&server, "out of Full mode"), 0);
    at_rest(&server, &child);
    // Linked again, still of before: not said twice.
    again();
    tell(&mcp, &child, "Write the second file.");
    eventually("the write", || wrote(&server, &child, ".env.second"));
    assert_eq!(told(&pc), [(said, false)]);
    at_rest(&server, &child);

    std::fs::remove_file(&before).unwrap();
    again();
    eventually("the mode taken", || mode_of(&server, &child) == "ask");
    eventually("the notice over", || notices(&pc) == (0, 1));
}
