//! A session of another machine attached to a bot's task works for the bot (#2127, `docs/bots.md`,
//! "Its tasks"; `docs/remote.md`, "Machines are one"): the same as on one machine, its reports
//! waking the bot through the link, and given back when the bot detaches it. A hub served in the
//! test on 127.0.0.1 and two daemons, each with its own temporary HOME and XDG folders and fake
//! agents.

use crate::remote_bot_sessions::task_for;
use crate::remote_deliveries::script;
use crate::remote_launch::{
    Machine, a_while, allowing, done, eventually, id_in, launched, pc_and_server, server_user,
};

use crate::common::mcp::{Mcp, server_of};
use flottille_core::store::Store;
use serde_json::json;

/// The bot Ada of `pc`, in Full, once it answered its first message: its id and its MCP session.
fn bot(pc: &Machine) -> (String, Mcp) {
    bot_named(pc, "Ada")
}

/// The bot `name` of `machine`, in Full, once it answered its first message: its id and its MCP
/// session.
fn bot_named(pc: &Machine, name: &str) -> (String, Mcp) {
    let made = pc
        .user
        .call(
            "bot.create",
            json!({"name": name, "look": {"colour": "#3b82f6"}, "mode": "full"}),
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

/// What the server's fake agents play: the user's session answers, and reports, asks or fails
/// when told to.
fn server_script(server: &Machine) {
    script(
        server,
        json!([
            {"when": "Cover the logout.", "do": [{"say": "Covered."}]},
            {"when": "Report now.", "do": [
                {"mcp": {"tool": "report", "arguments": {"text": "The logout is covered."}}},
                {"say": "Reported."}
            ]},
            {"when": "Ask now.", "do": [
                {"mcp": {"tool": "ask", "arguments": {"question": "Cover the timeout too?"}}},
                {"say": "I asked."}
            ]},
            {"when": "Fail now.", "do": [{"die": 4}]},
            {"when": "your last turn was cut", "do": [{"die": 4}]}
        ]),
    );
}

/// The bot of `pc` attaches `session` of `server` to its task, once `pc` lists it, and leads it
/// there.
fn attached_there(pc: &Machine, server: &Machine, mcp: &Mcp, bot: &str, task: u64, session: &str) {
    eventually("the bot attaches it", || {
        !mcp.call(
            "bot_task",
            json!({"action": "attach", "task": task, "sessions": [session]}),
        )
        .error
    });
    eventually("the bot its pilot there", || {
        server.agent(session)["bot"] == bot
    });
    let _ = pc;
}

/// A session of the user's on the server, attached to the task of the bot Ada of `pc`.
fn taken_there() -> (
    crate::remote_launch::TestHub,
    Machine,
    Machine,
    String,
    Mcp,
    u64,
    String,
) {
    let (hub, pc, server) = pc_and_server(server_user(allowing()), Some(""));
    server_script(&server);
    let (bot, mcp) = bot(&pc);
    let task = task_for(&mcp, "Cover the logout");
    let session = users_session_on(&server);
    attached_there(&pc, &server, &mcp, &bot, task, &session);
    (hub, pc, server, bot, mcp, task, session)
}

fn send_there(server: &Machine, session: &str, text: &str) {
    server
        .user
        .call("agent.send", json!({"agent": session, "message": text}))
        .unwrap();
}

/// The questions of `session` the user of its machine has still to answer.
fn open_there(server: &Machine, session: &str) -> Vec<u64> {
    server
        .user
        .call("agent.tree", json!({"agent": session}))
        .unwrap()["agents"][0]["questions"]
        .as_array()
        .cloned()
        .unwrap_or_default()
        .iter()
        .filter_map(|question| question["seq"].as_u64())
        .collect()
}

#[test]
fn what_another_machine_says_of_a_bots_answer_is_told_to_the_bot() {
    let (_hub, pc, server) = pc_and_server(server_user(allowing()), Some(""));
    server_script(&server);
    let (bot, mcp) = bot(&pc);
    let task = task_for(&mcp, "Cover the logout");
    let session = users_session_on(&server);
    send_there(&server, &session, "Ask now.");
    eventually("the question", || open_there(&server, &session).len() == 1);
    let asked = open_there(&server, &session)[0];
    attached_there(&pc, &server, &mcp, &bot, task, &session);
    // Attaching it says its open question, as on one machine, once this machine holds it.
    eventually("the open question said", || {
        mcp.call(
            "bot_task",
            json!({"action": "attach", "task": task, "sessions": [session]}),
        )
        .text
        .contains(&format!("#{asked}: Cover the timeout too?"))
    });
    let writes = |arguments: serde_json::Value| {
        let sent = mcp.call("session_send", arguments);
        assert!(!sent.error, "{}", sent.text);
        sent.text
    };
    let reads = |text: &str| {
        eventually("the words there", || {
            delivered(&server, &session, "session")
                .iter()
                .any(|body| body.contains(text))
        });
    };

    // An unrelated message, answered as on one machine.
    let said = writes(json!({"session": session, "text": "Rebase on dev."}));
    assert!(
        said.contains(&format!("question #{asked} to the user still waits")),
        "{said}"
    );
    reads("Rebase on dev.");
    assert_eq!(open_there(&server, &session), [asked]);

    // Kept while that machine is off: told once it took it.
    crate::remote_deliveries::off(&server);
    crate::remote_asks::offline(&pc, "server");
    let said = writes(json!({"session": session, "text": "And run the tests."}));
    assert!(said.contains("is kept"), "{said}");
    crate::remote_deliveries::on(&server);
    pc.wait_for("server");
    reads("And run the tests.");
    eventually("the bot told", || {
        delivered(&pc, &bot, "call-answered")
            .iter()
            .any(|body| body.contains(&format!("question #{asked} to the user still waits")))
    });

    // Said to answer it: closed there.
    writes(json!({"session": session, "text": "Yes, the timeout too.", "answers": asked}));
    eventually("closed there", || open_there(&server, &session).is_empty());

    // Said again, too late: the words arrive, and the bot is told.
    let said = writes(json!({"session": session, "text": "Yes, really.", "answers": asked}));
    assert!(said.contains("waited for no answer any more"), "{said}");
    reads("Yes, really.");
}

#[test]
fn its_ask_on_another_machine_goes_to_the_bot_through_the_link() {
    let (_hub, pc, server, bot, _, _, session) = taken_there();

    send_there(&server, &session, "Ask now.");

    eventually("the question's wake", || !wakes(&pc, &bot).is_empty());
    let woken = wakes(&pc, &bot).remove(0);
    assert!(woken.contains("asked you"), "{woken}");
    assert!(woken.contains("Cover the timeout too?"), "{woken}");
    let asked = Store::open_read_only(&server.user.path("state/flottille/flottille.db"))
        .unwrap()
        .last_agent_events(&session, "agent.asked", 1)
        .unwrap();
    assert_eq!(asked[0].data["to"], "pilot", "{:?}", asked[0].data);
}

#[test]
fn its_end_on_another_machine_wakes_the_bot() {
    let (_hub, pc, server, bot, _, _, session) = taken_there();
    eventually("idle there", || server.agent(&session)["state"] == "idle");

    server
        .user
        .call("agent.stop", json!({"agent": session}))
        .unwrap();

    eventually("the end's wake", || {
        wakes(&pc, &bot).iter().any(|woken| woken.contains("ended"))
    });
}

#[test]
fn its_failure_on_another_machine_wakes_the_bot_with_why() {
    let (_hub, pc, server, bot, _, _, session) = taken_there();
    eventually("idle there", || server.agent(&session)["state"] == "idle");

    send_there(&server, &session, "Fail now.");

    eventually("the failure's wake", || {
        wakes(&pc, &bot)
            .iter()
            .any(|woken| woken.contains("failed"))
    });
}

#[test]
fn the_task_ending_gives_a_session_of_another_machine_back() {
    let (_hub, _pc, server, _, mcp, task, session) = taken_there();

    let done = mcp.call(
        "bot_task",
        json!({"action": "update", "task": task, "state": "done",
            "proof": "https://forge.example/app/pull/12"}),
    );

    assert!(!done.error, "{}", done.text);
    eventually("given back there", || {
        server.agent(&session)["led_by"].is_null()
    });
    eventually("the session told", || {
        delivered(&server, &session, "pilot").len() == 2
    });
}

#[test]
fn a_session_another_machine_s_agent_handed_tells_that_agent_each_time_through_its_launch() {
    let (_hub, pc, server) = pc_and_server(server_user(allowing()), Some(""));
    server_script(&server);
    pc.wait_for_offer("server", 12);
    let (root, root_mcp) = pc.root("full");
    let answer = launched(
        &root_mcp,
        json!({"kind": "handed", "base": "as it is", "machine": "server", "title": "Logout",
            "brief": "Cover the logout."}),
    );
    let session = id_in(done(&answer));
    eventually("its first turn there", || {
        server.agent(&session)["state"] == "idle"
    });
    let (bot, mcp) = bot(&pc);
    let task = task_for(&mcp, "Cover the logout");

    attached_there(&pc, &server, &mcp, &bot, task, &session);

    eventually("its launcher told", || {
        delivered(&pc, &root, "pilot-changed").len() == 1
    });
    let told = delivered(&pc, &root, "pilot-changed").remove(0);
    assert!(
        told.contains("the bot Ada leads the session \"Logout\""),
        "{told}"
    );

    let detached = mcp.call(
        "bot_task",
        json!({"action": "detach", "task": task, "sessions": [session]}),
    );

    assert!(!detached.error, "{}", detached.text);
    eventually("its launcher told again", || {
        delivered(&pc, &root, "pilot-changed").len() == 2
    });
    let told = delivered(&pc, &root, "pilot-changed").remove(0);
    assert!(
        told.contains("the bot Ada let the session \"Logout\""),
        "{told}"
    );
}

#[test]
fn a_session_another_machine_s_bot_led_goes_back_to_that_bot() {
    let (_hub, pc, server) = pc_and_server(server_user(allowing()), Some(""));
    server_script(&server);
    pc.wait_for_offer("server", 12);
    let (ada, ada_mcp) = bot(&pc);
    let ada_task = task_for(&ada_mcp, "Cover the logout");
    let answer = launched(
        &ada_mcp,
        json!({"kind": "led", "base": "as it is", "machine": "server", "task": ada_task, "title": "Logout",
            "brief": "Cover the logout."}),
    );
    let session = id_in(done(&answer));
    eventually("its first turn there", || {
        server.agent(&session)["state"] == "idle"
    });
    // Bea, a bot of the server, attaches it to a task of hers.
    let (bea, bea_mcp) = bot_named(&server, "Bea");
    let bea_task = task_for(&bea_mcp, "Review the logout");
    let attached = bea_mcp.call(
        "bot_task",
        json!({"action": "attach", "task": bea_task, "sessions": [session]}),
    );
    assert!(!attached.error, "{}", attached.text);
    assert_eq!(server.agent(&session)["bot"], bea.as_str());
    eventually("Ada told on her machine", || {
        delivered(&pc, &ada, "pilot-changed").len() == 1
    });
    // Its report wakes Bea, not Ada.
    send_there(&server, &session, "Report now.");
    eventually("Bea woken", || !wakes(&server, &bea).is_empty());
    a_while();
    assert!(wakes(&pc, &ada).is_empty(), "{:?}", wakes(&pc, &ada));

    let detached = bea_mcp.call(
        "bot_task",
        json!({"action": "detach", "task": bea_task, "sessions": [session]}),
    );

    assert!(!detached.error, "{}", detached.text);
    // Ada leads it again, through her launch there, and is told so.
    assert_eq!(server.agent(&session)["bot"], ada.as_str());
    eventually("Ada told again", || {
        delivered(&pc, &ada, "pilot-changed").len() == 2
    });
    eventually("idle there", || server.agent(&session)["state"] == "idle");
    send_there(&server, &session, "Report now.");
    eventually("Ada woken through the link", || {
        !wakes(&pc, &ada).is_empty()
    });
    assert!(wakes(&pc, &ada)[0].contains("it reported"));
}
