//! The mode of a tree is one wherever its agents run (#2262, `docs/remote.md`, "Machines are
//! one"): the user's change of a session's or a bot's mode reaches its agents on the other
//! machines, before anything else that waits for them. A hub served in the test on 127.0.0.1 and
//! two daemons (three in one), each with its own temporary HOME and XDG folders and fake agents; a
//! machine "off" is its daemon stopped, a link down with both running is the hub stopped.

use crate::common::mcp::Mcp;
use crate::remote_asks::offline;
use crate::remote_bot_reads::machines;
use crate::remote_bot_scope::{bot, passed};
use crate::remote_bot_writes::{
    asked, cut_the_next_call, hold_the_next_write, is_held, release, store, waiting_no_time,
    was_cut,
};
use crate::remote_deliveries::{off, on, prompts_with, script};
use crate::remote_launch::{
    Machine, a_while, allowing, done, eventually, folder_of, id_in, launch_ask, launched, pair,
    pc_and_server, prompted, refused, sent_with, server_user, titled,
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
            text.contains("is still in") || text.contains("was still in")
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

// A launch whose answer is lost is found again (#2282).

/// A session of `pc` in `mode` whose next child starts on the server.
fn launcher(pc: &Machine, server: &Machine, mode: &str) -> (String, Mcp) {
    writes(server);
    pc.wait_for_offer("server", 12);
    pc.root(mode)
}

/// What a session of pc asks for a child on the server.
fn on_server() -> Value {
    json!({"kind": "child", "machine": "server", "title": "Prepare the export", "brief": BRIEF})
}

/// The child on the server `pc` knows, once it knows it started.
fn found(pc: &Machine) -> String {
    let started = || {
        let known = store(pc).children_elsewhere().unwrap();
        assert!(known.len() < 2, "started twice: {known:?}");
        let (launch, _) = known.into_iter().next()?;
        (asked(pc) == 0 && launch.state == "started").then(|| launch.agent.unwrap())
    };
    eventually("the launch known", || started().is_some());
    started().unwrap()
}

/// How many launches `pc` holds, whatever became of them.
fn launches(pc: &Machine) -> usize {
    store(pc)
        .launches("out", None, flottille_core::store::LaunchFilter::All)
        .unwrap()
        .len()
}

#[test]
fn a_launch_whose_answer_is_lost_is_answered_as_ever_and_takes_the_mode() {
    let (_hub, pc, server) = pc_and_server(server_user(allowing()), Some(""));
    let (root, mcp) = launcher(&pc, &server, "full");
    cut_the_next_call(&server, "after");

    let child = start_on(&mcp, "server");

    assert!(was_cut(&server));
    assert_eq!(titled(&server, "Prepare the export")["id"], child.as_str());
    assert_eq!(found(&pc), child);
    session_mode(&pc, &root, "ask");
    eventually("the mode taken", || mode_of(&server, &child) == "ask");
    pc.user.call("agent.stop", json!({"agent": root})).unwrap();
    eventually("the child ended", || {
        server.agent(&child)["state"] == "ended"
    });
}

#[test]
fn a_bot_s_launch_whose_answer_is_lost_takes_the_mode() {
    let (_hub, pc, server) = machines();
    writes(&server);
    let (ada, mcp) = bot(&pc, "full", json!(["app", "site"]));
    cut_the_next_call(&server, "after");

    let child = start_in_site(&mcp);

    assert!(was_cut(&server));
    assert_eq!(found(&pc), child);
    bot_mode(&pc, &ada, "ask");
    eventually("the mode taken", || mode_of(&server, &child) == "ask");
}

#[test]
fn a_launch_cut_while_it_starts_is_handed_later_with_the_mode_changed_meanwhile() {
    let (_hub, pc, server) = pc_and_server(server_user(allowing()), Some(""));
    let (root, mcp) = launcher(&pc, &server, "full");
    waiting_no_time(&pc);
    hold_the_next_write(&server);
    cut_the_next_call(&server, "during");

    let answer = launched(&mcp, on_server());
    let text = done(&answer);
    assert!(text.contains("was cut before it answered"), "{text}");
    session_mode(&pc, &root, "ask");
    eventually("the launch under way", || is_held(&server));
    release(&server);

    let child = found(&pc);
    eventually("the mode taken", || mode_of(&server, &child) == "ask");
    prompted(&pc, "Its answer:");
    prompted(&pc, "Launched");
}

/// Its place comes just as this machine asks what became of it (#2292).
#[test]
fn a_launch_that_starts_as_it_is_asked_about_is_running_and_known() {
    let (_hub, pc, server) = pc_and_server(server_user(allowing()), Some(""));
    let (_root, mcp) = launcher(&pc, &server, "full");
    waiting_no_time(&pc);
    let look = server.user.path("held-state");
    std::fs::write(&look, "").unwrap();
    hold_the_next_write(&server);
    cut_the_next_call(&server, "late");

    let answer = launched(&mcp, on_server());
    let text = done(&answer);
    assert!(text.contains("was cut before it answered"), "{text}");
    // The server looked, found nothing played, and the place started before it read its record.
    eventually("the launch under way", || is_held(&server));
    std::fs::remove_file(&look).unwrap();
    a_while();
    release(&server);

    let child = found(&pc);
    assert_eq!(titled(&server, "Prepare the export")["id"], child.as_str());
    prompted(&server, BRIEF);
    prompted(&pc, "Launched");
}

/// This machine is told that its launch never came while its code is still being taken there
/// (#2292).
#[test]
fn a_launch_said_never_come_while_its_code_is_taken_leaves_nothing_there() {
    let (_hub, pc, server) = pc_and_server(server_user(allowing()), Some(""));
    let (_root, mcp) = launcher(&pc, &server, "full");
    let taking = server.user.path("held-receive");
    std::fs::write(&taking, "").unwrap();
    mcp.call_given_up("agent_launch", on_server(), || {
        server.log().contains("holds the code of launch")
    });
    let launch = store(&pc).asked_calls(None).unwrap().remove(0).id;

    // A crash: a daemon that stops takes its launch back as its link closes.
    let daemon = pc.user.status()["pid"].as_u64().unwrap();
    // SAFETY: kill has no memory precondition.
    unsafe { libc::kill(daemon as i32, libc::SIGKILL) };
    offline(&server, "pc");
    on(&pc);
    eventually("the launch said never come", || asked(&pc) == 0);
    std::fs::remove_file(&taking).unwrap();

    eventually("the code taken", || {
        server.log().contains("received . of project app from pc")
    });
    eventually("the launch forgotten", || waiting_there(&server) == 0);
    let refs = || {
        let kept = ["for-each-ref", "refs/flottille/incoming"];
        server.git(&server.folder(), &kept)
    };
    eventually("its code gone", || refs().is_empty());
    let travels = || store(&server).travels("in", None, &launch).unwrap();
    eventually("its record gone", || travels().is_empty());
}

/// The end of a transfer looks at every launch of that machine, not only at the one whose code came
/// (#2311).
#[test]
fn a_launch_never_come_frees_its_slot_after_another_transfer() {
    let (_hub, pc, server) = pc_and_server(server_user(allowing()), Some(""));
    let (_root, mcp) = launcher(&pc, &server, "full");
    let taking = server.user.path("held-receive");
    std::fs::write(&taking, "").unwrap();
    mcp.call_given_up("agent_launch", on_server(), || {
        server.log().contains("holds the code of launch")
    });
    // Another launch of pc's, which it was told never came while that code is taken.
    let db = rusqlite::Connection::open(server.user.path("state/flottille/flottille.db")).unwrap();
    db.busy_timeout(std::time::Duration::from_secs(10)).unwrap();
    db.execute_batch(
        "INSERT INTO launches (way, machine, launch, caller, kind, project, state, asked, at) \
             SELECT way, machine, 'lost1', caller, kind, project, state, asked, at FROM launches \
             WHERE way = 'in';
         INSERT INTO served_calls (caller, id, answer, at) \
             SELECT caller || '@' || machine, launch, '{\"never\":true}', at FROM launches \
             WHERE launch = 'lost1';",
    )
    .unwrap();
    drop(db);
    assert_eq!(waiting_there(&server), 2);

    std::fs::remove_file(&taking).unwrap();

    eventually("the other started", || {
        server
            .agents()
            .iter()
            .any(|agent| agent["title"] == "Prepare the export")
    });
    eventually("the lost one forgotten", || waiting_there(&server) == 0);
}

#[test]
fn a_launch_is_known_after_this_machine_restarts_before_it_is_recorded() {
    let (_hub, pc, server) = pc_and_server(server_user(allowing()), Some(""));
    let (root, mcp) = launcher(&pc, &server, "full");
    hold_the_next_write(&server);
    mcp.call_given_up("agent_launch", on_server(), || is_held(&server));

    off(&pc);
    offline(&server, "pc");
    release(&server);
    let there = titled(&server, "Prepare the export")["id"].clone();
    on(&pc);

    let child = found(&pc);
    assert_eq!(there, child.as_str());
    session_mode(&pc, &root, "ask");
    eventually("the mode taken", || mode_of(&server, &child) == "ask");
    pc.user.call("agent.stop", json!({"agent": root})).unwrap();
    eventually("the child ended", || {
        server.agent(&child)["state"] == "ended"
    });
}

#[test]
fn a_launch_cut_before_it_arrives_starts_nothing_and_can_be_made_again() {
    let (_hub, pc, server) = pc_and_server(server_user(allowing()), Some(""));
    let (_root, mcp) = launcher(&pc, &server, "full");
    cut_the_next_call(&server, "before");

    let answer = launched(&mcp, on_server());

    let text = refused(&answer);
    assert!(text.contains("it was not done"), "{text}");
    assert_eq!(asked(&pc), 0);
    assert_eq!(launches(&pc), 0);
    // Forgotten there too: it holds no slot.
    assert_eq!(waiting_there(&server), 0);
    pc.wait_for_offer("server", 12);
    let child = start_on(&mcp, "server");
    assert_eq!(found(&pc), child);
    let started = server.agents();
    let named = |agent: &&Value| agent["title"] == "Prepare the export";
    assert_eq!(started.iter().filter(named).count(), 1);
}

#[test]
fn a_held_launch_whose_answer_is_lost_waits_for_the_user_there_and_starts() {
    // No judge on server: the launch is held for its user.
    let (_hub, pc, server) = pc_and_server(server_user(None), Some(""));
    let (_root, mcp) = launcher(&pc, &server, "auto");
    cut_the_next_call(&server, "after");

    let answer = launched(&mcp, on_server());

    let text = done(&answer);
    assert!(was_cut(&server));
    assert!(text.contains("once allowed"), "{text}");
    let (launch, _) = store(&pc).children_elsewhere().unwrap().remove(0);
    assert_eq!(launch.state, "held");
    let request = server.requests()[0]["number"].clone();
    assert_eq!(launch.request, request.as_u64());
    server
        .user
        .call("approval.approve", json!({"number": request}))
        .unwrap();
    assert_eq!(found(&pc), launch.agent.unwrap());
}

#[test]
fn a_launch_lost_on_a_machine_of_before_is_said_to_be_checked() {
    let (_hub, pc, server) = pc_and_server(server_user(allowing()), Some(""));
    pc.register("max_children = 1");
    let (_root, mcp) = launcher(&pc, &server, "full");
    std::fs::write(server.user.path("no-tree-mode"), "").unwrap();
    hold_the_next_write(&server);
    cut_the_next_call(&server, "during");
    waiting_no_time(&pc);
    done(&launched(&mcp, on_server()));
    eventually("the launch under way", || is_held(&server));
    // It keeps no answer of a launch: what it is asked next, it says never came.
    off(&server);
    release(&server);
    rusqlite::Connection::open(server.user.path("state/flottille/flottille.db"))
        .unwrap()
        .execute("DELETE FROM served_calls", [])
        .unwrap();
    on(&server);

    prompted(&pc, "it may have been done");
    assert_eq!(asked(&pc), 0);
    assert_eq!(launches(&pc), 1);
    // The row stays for a late report, and holds no slot of the project here.
    pc.wait_for("server");
    eventually("another child started", || {
        !launched(&mcp, on_server()).text.starts_with("refused")
    });
}

/// How many launches sent to `server` wait there for their code.
fn waiting_there(server: &Machine) -> usize {
    store(server)
        .launches("in", None, flottille_core::store::LaunchFilter::All)
        .unwrap()
        .iter()
        .filter(|launch| launch.agent.is_none())
        .count()
}

#[test]
fn a_launch_whose_code_never_comes_is_forgotten_with_no_other_sent() {
    let (_hub, pc, server) = pc_and_server(server_user(None), Some(""));
    let message = MachineMessage::Launch(Box::new(launch_ask("w1", "0123456789ab")));
    let answers = sent_with(&pc.stand_in(), &server, vec![message]);
    assert!(answers[0].is_ok(), "{answers:?}");
    a_while();
    assert_eq!(waiting_there(&server), 1);

    changed(&server, "UPDATE launches SET at = 0");

    eventually("the launch forgotten", || waiting_there(&server) == 0);
}

/// `change` made in the store of `machine` while its daemon is off.
fn changed(machine: &Machine, change: &str) {
    off(machine);
    rusqlite::Connection::open(machine.user.path("state/flottille/flottille.db"))
        .unwrap()
        .execute_batch(change)
        .unwrap();
    on(machine);
}

#[test]
fn a_notice_ends_with_its_machine_s_removal_saying_nothing_more_reaches_it() {
    let (_hub, pc, server) = pc_and_server(server_user(allowing()), Some(""));
    let (root, _mcp, child) = session(&pc, &server, "full");
    off(&server);
    offline(&pc, "server");
    session_mode(&pc, &root, "ask");
    eventually("the notice", || notices(&pc) == (1, 0));

    let removed = pc.user.run(&["remote", "remove", "server"]);
    assert!(removed.status.success(), "{removed:?}");

    eventually("the notices over", || notices(&pc) == (0, 2));
    let last = format!(
        "\"Prepare the export\" (agent {child}) was still in Full when server was removed from \
         your machines: nothing more reaches it."
    );
    let before = format!("{} This is over since.", until_back(&child, "server"));
    let mut said = told(&pc);
    said.sort();
    let mut expected = [(before, true), (last, true)];
    expected.sort();
    assert_eq!(said, expected);
    // The last word is the user's to read.
    let listed = pc.user.call("notifications.list", json!({})).unwrap();
    let rows = listed["notifications"].as_array().unwrap();
    let read = |words: &str| {
        let row = rows
            .iter()
            .find(|row| row["excerpt"].as_str().unwrap().contains(words))
            .unwrap();
        !row["read_at"].is_null()
    };
    assert!(!read("was still in Full"), "{rows:#?}");
    assert!(read("is still in Full"), "{rows:#?}");
    // Nothing is said of it again.
    session_mode(&pc, &root, "full");
    session_mode(&pc, &root, "ask");
    a_while();
    assert_eq!(told(&pc).len(), 2);
}

#[test]
fn a_notice_stays_until_the_stop_of_its_agent_arrives() {
    let (mut hub, pc, server) = pc_and_server(server_user(allowing()), Some(""));
    let (root, _mcp, child) = session(&pc, &server, "full");
    hub.stop();
    offline(&pc, "server");
    session_mode(&pc, &root, "ask");
    eventually("the notice", || notices(&pc) == (1, 0));

    pc.user.call("agent.stop", json!({"agent": root})).unwrap();
    eventually("the session ended", || pc.agent(&root)["state"] == "ended");
    a_while();

    // It goes on there, in Full.
    assert_ne!(server.agent(&child)["state"], "ended");
    assert_eq!(told(&pc), [(until_back(&child, "server"), false)]);
    assert_eq!(notices(&pc), (1, 0));

    hub.start_again();
    eventually("the child ended", || {
        server.agent(&child)["state"] == "ended"
    });
    eventually("the notice over", || notices(&pc) == (0, 1));
}

#[test]
fn a_stop_dropped_after_thirty_days_is_said_and_sent_once_its_machine_is_back() {
    let (mut hub, pc, server) = pc_and_server(server_user(allowing()), Some(""));
    let (root, _mcp, child) = session(&pc, &server, "full");
    hub.stop();
    offline(&pc, "server");
    session_mode(&pc, &root, "ask");
    pc.user.call("agent.stop", json!({"agent": root})).unwrap();
    let kept = || store(&pc).outgoing(None).unwrap();
    eventually("the stop kept", || {
        kept().iter().any(|kept| kept.id.starts_with("stop-"))
    });

    changed(&pc, "UPDATE outbox SET at = 0");

    let last = format!(
        "\"Prepare the export\" (agent {child}) on server is still in Full: the stop kept for \
         server was dropped after 30 days, and nothing stops this agent any more until server is \
         back."
    );
    let before = format!("{} This is over since.", until_back(&child, "server"));
    eventually("the stop dropped", || {
        kept().is_empty() && told(&pc) == [(before.clone(), true), (last.clone(), false)]
    });
    assert_eq!(server.agent(&child)["gate_mode"], "full");
    eventually("one notice open", || notices(&pc) == (1, 1));

    hub.start_again();
    eventually("the child ended", || {
        server.agent(&child)["state"] == "ended"
    });
    eventually("the notice over", || notices(&pc) == (0, 2));
}
