//! A bot and the user's other machines (`docs/bots.md`, "Machines are one"): a bot runs on its
//! machine; every machine lists every bot, as a session of another machine is shown; the user's
//! requests for it go to its machine through the same code (signed, carried); with that machine
//! off it shows `offline`, and it comes back by itself. A hub served in the test on 127.0.0.1 and
//! two daemons, each with its own temporary HOME and XDG folders and fake agents; a machine "off"
//! is its daemon stopped, then started again on the same folders; throwaway repositories.

use crate::common;
use crate::remote::{
    Held, Machine, TestHub, eventually, holding, json_of, killed_at, pc_and_server_on, signed,
};

use common::User;
use common::mcp::{Mcp, server_of};
use serde_json::{Value, json};

fn add_app(user: &User) {
    let folder = user.path("work/app");
    user.git_init(&folder);
    std::fs::write(folder.join("README.md"), "app\n").unwrap();
    user.git(&folder, &["add", "README.md"]);
    user.git(&folder, &["commit", "--quiet", "-m", "start"]);
    user.call("project.add", json!({"folder": folder, "name": "app"}))
        .unwrap();
}

fn agent_user() -> User {
    let user = User::with_fake_agent();
    user.fake_script(json!({"turns": [
        {"when": "hello", "do": [{"say": "Hello from the server's bot."}]}
    ]}));
    user
}

/// The bot of this id as `machine` lists it.
fn listed(machine: &Machine, id: &str) -> Option<Value> {
    machine.user.call("bot.list", json!({})).ok()?["bots"]
        .as_array()?
        .iter()
        .find(|bot| bot["id"] == id)
        .cloned()
}

/// What an agent said in the conversation `shown` gives, its pieces joined.
fn said(shown: &Value) -> String {
    shown["events"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|event| event["name"] == "agent.message")
        .filter_map(|event| event["data"]["text"].as_str())
        .collect()
}

#[test]
fn a_bot_runs_on_its_machine_is_listed_everywhere_and_is_offline_while_its_machine_is() {
    let (_hub, pc, server) = pc_and_server_on(Machine::of(agent_user()), agent_user());
    add_app(&pc.user);
    add_app(&server.user);

    // Made on the server from the pc's command line: carried there, through the same code.
    let made = json_of(pc.on(
        "server",
        &["bot", "create", "Ada", "--colour", "#4f8cf7", "--json"],
    ));
    let id = made["bot"]["id"].as_str().unwrap().to_owned();
    assert!(listed(&server, &id).is_some_and(|bot| bot["machine"].is_null()));
    assert!(pc.user.call("bot.show", json!({"bot": id})).is_err());

    eventually("pc lists the server's bot", || {
        listed(&pc, &id).is_some_and(|bot| bot["machine"] == "server" && bot["state"] == "at_rest")
    });

    // Written to from the pc: its machine answers in its conversation.
    let sent = pc.on("server", &["bot", "send", "Ada", "hello", "--json"]);
    assert!(
        sent.status.success(),
        "{}",
        String::from_utf8_lossy(&sent.stderr)
    );
    let answered = || {
        server
            .user
            .call("agent.show", json!({"agent": id}))
            .is_ok_and(|shown| said(&shown).contains("Hello from the server"))
    };
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
    while !answered() && std::time::Instant::now() < deadline {
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    assert!(
        answered(),
        "sent: {}\n{}\n{}",
        String::from_utf8_lossy(&sent.stdout),
        server
            .user
            .call("agent.show", json!({"agent": id}))
            .unwrap(),
        server.log()
    );

    // Its machine off: offline everywhere it is shown; back with its machine.
    assert!(server.user.run(&["daemon", "stop"]).status.success());
    eventually("the bot offline on the pc", || {
        listed(&pc, &id).is_some_and(|bot| bot["state"] == "offline")
    });
    server.user.status();
    eventually("the bot back on the pc", || {
        listed(&pc, &id).is_some_and(|bot| bot["state"] == "at_rest")
    });
}

#[test]
fn a_message_waiting_for_the_bot_while_its_machine_is_off_is_answered_once_it_is_back() {
    let server_user = agent_user();
    server_user.fake_script(json!({"turns": [
        {"when": "think long", "do": [{"hold": "release"}]},
        {"when": "hello", "do": [{"say": "Hello from the server's bot."}]}
    ]}));
    let (_hub, pc, server) = pc_and_server_on(Machine::of(agent_user()), server_user);
    add_app(&pc.user);
    add_app(&server.user);
    let made = server
        .user
        .call(
            "bot.create",
            json!({"name": "Ada", "look": {"colour": "#4f8cf7"}, "default": true}),
        )
        .unwrap();
    let id = made["bot"]["id"].as_str().unwrap().to_owned();
    eventually("pc lists the server's default bot", || {
        listed(&pc, &id).is_some_and(|bot| bot["default"] == true)
    });

    // A long turn, and a message that waits behind it on the bot's machine.
    let sent = pc.on("server", &["bot", "send", "Ada", "think long"]);
    assert!(
        sent.status.success(),
        "{}",
        String::from_utf8_lossy(&sent.stderr)
    );
    eventually("the long turn", || {
        listed(&server, &id).is_some_and(|bot| bot["state"] == "working")
    });
    let sent = pc.on("server", &["bot", "send", "Ada", "hello"]);
    assert!(
        sent.status.success(),
        "{}",
        String::from_utf8_lossy(&sent.stderr)
    );

    // Its machine off: it waits there.
    assert!(server.user.run(&["daemon", "stop"]).status.success());
    eventually("the bot offline on the pc", || {
        listed(&pc, &id).is_some_and(|bot| bot["state"] == "offline")
    });
    server.user.status();

    eventually("the message answered once its machine is back", || {
        server
            .user
            .call("agent.show", json!({"agent": id}))
            .is_ok_and(|shown| said(&shown).contains("Hello from the server"))
    });
    eventually("the bot back on the pc", || {
        listed(&pc, &id).is_some_and(|bot| bot["state"] != "offline")
    });
}

#[test]
fn a_message_written_to_a_bot_whose_machine_is_off_waits_here_and_reaches_it_once_it_is_back() {
    let (_hub, pc, server) = pc_and_server_on(Machine::of(agent_user()), agent_user());
    add_app(&pc.user);
    add_app(&server.user);
    let made = server
        .user
        .call(
            "bot.create",
            json!({"name": "Ada", "look": {"colour": "#4f8cf7"}}),
        )
        .unwrap();
    let id = made["bot"]["id"].as_str().unwrap().to_owned();
    eventually("pc lists the server's bot", || listed(&pc, &id).is_some());

    // Its machine off: what the user writes to it is kept on the machine that sends it.
    assert!(server.user.run(&["daemon", "stop"]).status.success());
    pc.wait_for("server", "offline");
    let device = pc.device();
    let kept = pc.raw(&signed(
        &device,
        "write-1",
        "server",
        "bot.send",
        json!({"bot": id, "message": "hello", "delivery": "user-0123456789abcdef"}),
    ));
    let waits = kept["result"]["waits"].as_str().unwrap_or_default();
    assert!(
        waits.starts_with("server is offline since "),
        "{kept}\n{}",
        pc.log()
    );
    let sent = pc.on("server", &["bot", "send", &id, "hello again"]);
    let said = String::from_utf8_lossy(&sent.stdout);
    assert!(
        sent.status.success() && said.starts_with("Kept here until its machine is back: "),
        "{said}{}",
        String::from_utf8_lossy(&sent.stderr)
    );

    // Back, both reach it, in order, each once, the first by the delivery it named.
    server.user.status();
    eventually("the messages reach the bot", || {
        server
            .user
            .call("agent.show", json!({"agent": id}))
            .is_ok_and(|shown| said_to(&shown).contains("hello again"))
    });
    let shown = server
        .user
        .call("agent.show", json!({"agent": id}))
        .unwrap();
    let told = said_to(&shown);
    assert_eq!(told.matches("hello").count(), 2, "{told}");
    assert!(told.find("hello") < told.find("hello again"), "{told}");
    // The delivery it named is the one its prompt says.
    assert!(
        shown["events"]
            .as_array()
            .into_iter()
            .flatten()
            .any(|event| event["data"]["deliveries"]
                .as_array()
                .is_some_and(|ids| ids.iter().any(|id| id == "user-0123456789abcdef"))),
        "{shown}"
    );
}

/// A bot of the server's, out of pc's reach, and what pc wrote to it meanwhile, each message naming
/// no delivery, as a client that does not: its id.
fn written_out_of_reach(messages: &[&str]) -> (TestHub, Machine, Machine, String) {
    let server = holding(agent_user());
    let (mut hub, pc, server) = pc_and_server_on(Machine::of(agent_user()), server);
    add_app(&pc.user);
    add_app(&server.user);
    let made = server
        .user
        .call(
            "bot.create",
            json!({"name": "Ada", "look": {"colour": "#4f8cf7"}}),
        )
        .unwrap();
    let id = made["bot"]["id"].as_str().unwrap().to_owned();
    eventually("pc lists the server's bot", || listed(&pc, &id).is_some());
    hub.stop();
    pc.wait_for("server", "offline");
    let device = pc.device();
    for (number, message) in messages.iter().enumerate() {
        let params = json!({"bot": id, "message": message});
        let number = number.to_string();
        let kept = pc.raw(&signed(&device, &number, "server", "bot.send", params));
        assert!(kept["result"]["waits"].is_string(), "{kept}");
    }
    (hub, pc, server, id)
}

/// What was told to the bot `id` once `last`, the last message kept, reached it; pc said that none
/// was dropped.
fn told_up_to(pc: &Machine, server: &Machine, id: &str, last: &str) -> String {
    let told = || {
        let shown = server.user.call("agent.show", json!({"agent": id}));
        said_to(&shown.unwrap())
    };
    eventually("the last message reaches the bot", || told().contains(last));
    let said = pc
        .user
        .watch(&["--after", "0"])
        .within(std::time::Duration::from_secs(2));
    assert!(
        !said
            .iter()
            .any(|event| event["name"] == "remote.delivery_dropped"),
        "{said:?}"
    );
    told()
}

#[test]
fn a_message_to_a_bot_sent_again_after_a_restart_is_told_once() {
    // The second says when both came.
    let (mut hub, pc, server, id) = written_out_of_reach(&["hello once", "hello last"]);
    Held::Done.hold(&server);
    hub.start_again();
    // Told and answered: the restart cuts no turn, whose message would be told again.
    eventually("the first message answered", || {
        let shown = server.user.call("agent.show", json!({"agent": id}));
        said(&shown.unwrap()).contains("Hello from the server")
            && listed(&server, &id).is_some_and(|bot| bot["state"] == "at_rest")
    });
    killed_at(Held::Done, &mut hub, &pc, &server);

    hub.start_again();

    let told = told_up_to(&pc, &server, &id, "hello last");
    assert_eq!(told.matches("hello once").count(), 1, "{told}");
}

#[test]
fn a_message_whose_daemon_stopped_before_it_was_told_is_sent_again() {
    let (mut hub, pc, server, id) = written_out_of_reach(&["hello once"]);
    Held::Before.hold(&server);
    hub.start_again();
    Held::Before.reached(&server);

    // The link stays: the daemon says what it can of it as it stops.
    assert!(server.user.run(&["daemon", "stop"]).status.success());
    Held::Before.release(&server);
    server.user.status();

    let told = told_up_to(&pc, &server, &id, "hello once");
    assert_eq!(told.matches("hello once").count(), 1, "{told}");
}

#[test]
fn a_message_a_busy_store_could_not_take_is_sent_again() {
    let (mut hub, pc, server, id) = written_out_of_reach(&["hello once"]);
    Held::Before.hold(&server);
    hub.start_again();
    Held::Before.reached(&server);
    // Another program writes in the store, for longer than the daemon waits.
    let store =
        rusqlite::Connection::open(server.user.path("state/flottille/flottille.db")).unwrap();
    store.execute_batch("BEGIN IMMEDIATE").unwrap();
    Held::Before.release(&server);
    eventually("the server says later", || {
        server.log().contains("from another machine is taken later")
    });
    store.execute_batch("ROLLBACK").unwrap();

    // At once on a new link, not in half a minute.
    hub.stop();
    pc.wait_for("server", "offline");
    hub.start_again();

    let told = told_up_to(&pc, &server, &id, "hello once");
    assert_eq!(told.matches("hello once").count(), 1, "{told}");
}

/// A bot of the server's, which is off since pc listed it, and two messages two commands of pc's
/// wrote to it: its id.
fn written_twice(pc: &Machine, server: &Machine) -> String {
    add_app(&pc.user);
    add_app(&server.user);
    let made = server
        .user
        .call(
            "bot.create",
            json!({"name": "Ada", "look": {"colour": "#4f8cf7"}}),
        )
        .unwrap();
    let id = made["bot"]["id"].as_str().unwrap().to_owned();
    eventually("pc lists the server's bot", || listed(pc, &id).is_some());
    assert!(server.user.run(&["daemon", "stop"]).status.success());
    pc.wait_for("server", "offline");
    // Each command numbers its requests from 1.
    for message in ["hello first", "hello second"] {
        let sent = pc.on("server", &["bot", "send", &id, message]);
        let said = String::from_utf8_lossy(&sent.stdout);
        assert!(
            sent.status.success() && said.starts_with("Kept here until its machine is back: "),
            "{said}{}",
            String::from_utf8_lossy(&sent.stderr)
        );
    }
    id
}

/// Both messages of [`written_twice`] reach the bot once its machine is back, in order, each once.
fn both_told(server: &Machine, id: &str) {
    server.user.status();
    let told = || {
        let shown = server.user.call("agent.show", json!({"agent": id}));
        shown.map(|shown| said_to(&shown)).unwrap_or_default()
    };
    eventually("the last message reaches the bot", || {
        told().contains("hello second")
    });
    let told = told();
    assert_eq!(told.matches("hello first").count(), 1, "{told}");
    assert_eq!(told.matches("hello second").count(), 1, "{told}");
    assert!(
        told.find("hello first") < told.find("hello second"),
        "{told}"
    );
}

#[test]
fn two_messages_of_two_commands_to_a_bot_of_a_machine_that_is_off_are_both_told() {
    let (_hub, pc, server) = pc_and_server_on(Machine::of(agent_user()), agent_user());
    let id = written_twice(&pc, &server);
    both_told(&server, &id);
}

#[test]
fn a_message_an_earlier_version_kept_for_a_machine_that_is_off_is_still_sent() {
    let (_hub, pc, server) = pc_and_server_on(Machine::of(agent_user()), agent_user());
    let id = written_twice(&pc, &server);
    // The first as an earlier version named it: by its request's number.
    assert!(pc.user.run(&["daemon", "stop"]).status.success());
    let store = rusqlite::Connection::open(pc.user.path("state/flottille/flottille.db")).unwrap();
    let renamed = store
        .execute(
            "UPDATE outbox SET id = 'write-' || substr(machine, 1, 16) || '-1' \
             WHERE seq = (SELECT min(seq) FROM outbox WHERE id LIKE 'write-%')",
            [],
        )
        .unwrap();
    assert_eq!(renamed, 1);
    drop(store);
    pc.user.status();
    both_told(&server, &id);
}

/// What the user wrote to an agent, as the conversation `shown` gives it.
fn said_to(shown: &Value) -> String {
    shown["events"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|event| event["name"] == "agent.prompted")
        .filter_map(|event| event["data"]["text"].as_str())
        .collect::<Vec<_>>()
        .join("\n")
}

#[test]
fn the_notebook_of_a_bot_on_another_machine_is_read_on_that_machine() {
    let (_hub, pc, server) = pc_and_server_on(Machine::of(agent_user()), agent_user());
    add_app(&pc.user);
    add_app(&server.user);
    let made = server
        .user
        .call(
            "bot.create",
            json!({"name": "Ada", "look": {"colour": "#4f8cf7"}}),
        )
        .unwrap();
    let id = made["bot"]["id"].as_str().unwrap().to_owned();
    // The bot writes its notebook on its machine.
    let opened = server.user.received_requests("session/new").len();
    server
        .user
        .call("bot.send", json!({"bot": id, "message": "hello"}))
        .unwrap();
    let (url, authorization) = server_of(&server.user, opened);
    let written = Mcp::initialize(&url, &authorization).call(
        "notebook",
        json!({"action": "write", "text": "Waiting for the checks of #12."}),
    );
    assert!(!written.error, "{}", written.text);
    eventually("pc lists the server's bot", || listed(&pc, &id).is_some());

    // Read from the pc: carried to the server, which reads its own store.
    let read = pc.raw(&signed(
        &pc.device(),
        "n",
        "server",
        "bot.notebook",
        json!({"bot": id}),
    ));
    assert_eq!(read["result"]["bot"], id.as_str(), "{read}");
    assert_eq!(
        read["result"]["text"], "Waiting for the checks of #12.",
        "{read}"
    );
    // The pc holds no notebook of it: the text came from the bot's machine.
    assert!(pc.user.call("bot.notebook", json!({"bot": id})).is_err());
}

#[test]
fn a_bot_on_another_machine_notes_and_recalls_through_the_same_code() {
    let (_hub, pc, server) = pc_and_server_on(Machine::of(agent_user()), agent_user());
    add_app(&pc.user);
    add_app(&server.user);
    let made = server
        .user
        .call(
            "bot.create",
            json!({"name": "Ada", "look": {"colour": "#4f8cf7"}}),
        )
        .unwrap();
    let id = made["bot"]["id"].as_str().unwrap().to_owned();
    eventually("pc lists the server's bot", || listed(&pc, &id).is_some());

    // The user writes in the bot's own memory from the pc: carried to the server, which keeps it.
    let written = pc.raw(&signed(
        &pc.device(),
        "w",
        "server",
        "memory.write",
        json!({"scope": "bot", "bot": id, "type": "memo",
            "title": "Report to the user in three lines"}),
    ));
    assert_eq!(written["result"]["entry"]["scope"], "bot", "{written}");
    let listed_there = pc.raw(&signed(
        &pc.device(),
        "l",
        "server",
        "memory.list",
        json!({"bot": id}),
    ));
    assert_eq!(
        listed_there["result"]["entries"][0]["title"], "Report to the user in three lines",
        "{listed_there}"
    );
    // The pc keeps nothing of it.
    assert!(pc.user.call("memory.list", json!({"bot": id})).is_err());

    // On its machine, the bot notes and recalls as it would on any.
    let opened = server.user.received_requests("session/new").len();
    server
        .user
        .call("bot.send", json!({"bot": id, "message": "hello"}))
        .unwrap();
    let (url, authorization) = server_of(&server.user, opened);
    let mcp = Mcp::initialize(&url, &authorization);
    let noted = mcp.call(
        "memory",
        json!({"action": "note", "text": "The user reads reports on the phone"}),
    );
    assert!(!noted.error, "{}", noted.text);
    let recalled = mcp.call("memory", json!({"action": "recall", "scope": "bot"}));
    assert!(!recalled.error, "{}", recalled.text);
    assert!(
        recalled.text.contains("Report to the user in three lines"),
        "{}",
        recalled.text
    );
}

#[test]
fn the_memory_of_a_bot_on_another_machine_is_listed_written_and_moved_into_from_the_command_line() {
    let (_hub, pc, server) = pc_and_server_on(Machine::of(agent_user()), agent_user());
    add_app(&server.user);
    let made = server
        .user
        .call(
            "bot.create",
            json!({"name": "Ada", "look": {"colour": "#4f8cf7"}}),
        )
        .unwrap();
    let id = made["bot"]["id"].as_str().unwrap().to_owned();
    eventually("pc lists the server's bot", || listed(&pc, &id).is_some());

    // From the pc's command line, with no --machine: the bot's machine is asked.
    let written = json_of(pc.user.run(&[
        "memory",
        "write",
        "--bot",
        "Ada",
        "--type",
        "memo",
        "--title",
        "Report to the user in three lines",
        "--json",
    ]));
    assert_eq!(written["entry"]["scope"], "bot", "{written}");
    assert_eq!(written["entry"]["bot"], id.as_str());
    let on_server = server.user.call("memory.list", json!({"bot": id})).unwrap();
    assert_eq!(
        on_server["entries"][0]["title"], "Report to the user in three lines",
        "{on_server}"
    );

    let listed_from_pc = json_of(pc.user.run(&["memory", "list", "--bot", "Ada", "--json"]));
    assert_eq!(
        listed_from_pc["entries"][0]["title"], "Report to the user in three lines",
        "{listed_from_pc}"
    );

    // An entry of the server's project moves into the bot's memory, on the server.
    let entry = server
        .user
        .call(
            "memory.write",
            json!({"scope": "project", "project": "app", "type": "memo",
                "title": "Ada reports on Fridays"}),
        )
        .unwrap()["entry"]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let moved = json_of(
        pc.user
            .run(&["memory", "move", &entry, "--to-bot", "Ada", "--json"]),
    );
    assert_eq!(moved["entry"]["scope"], "bot", "{moved}");
    let own = server.user.call("memory.list", json!({"bot": id})).unwrap();
    assert_eq!(own["entries"].as_array().unwrap().len(), 2, "{own}");

    // The pc keeps nothing of it.
    assert!(pc.user.call("memory.list", json!({"bot": id})).is_err());
}

#[test]
fn a_face_look_is_the_same_on_another_machine() {
    let (_hub, pc, server) = pc_and_server_on(Machine::of(agent_user()), agent_user());
    add_app(&pc.user);
    add_app(&server.user);

    // Made on the server from the pc's command line, with a face.
    let made = json_of(pc.on(
        "server",
        &[
            "bot",
            "create",
            "Ada",
            "--look",
            "face:egg:orange",
            "--json",
        ],
    ));
    let id = made["bot"]["id"].as_str().unwrap().to_owned();
    let face = |head: &str, colour: &str| {
        json!({"face": {"head": head, "colour": colour, "eyes": "round", "top": "none",
            "mark": "none", "temper": "calm"}})
    };
    assert_eq!(listed(&server, &id).unwrap()["look"], face("egg", "orange"));
    eventually("the pc lists the server's bot with its face", || {
        listed(&pc, &id).is_some_and(|bot| bot["look"] == face("egg", "orange"))
    });

    // Changed from the pc: on its machine, and the pc's list follows.
    let set = pc.on(
        "server",
        &["bot", "set", "Ada", "--look", "face:bean:green"],
    );
    assert!(
        set.status.success(),
        "{}",
        String::from_utf8_lossy(&set.stderr)
    );
    assert_eq!(listed(&server, &id).unwrap()["look"], face("bean", "green"));
    eventually("the pc lists the new face", || {
        listed(&pc, &id).is_some_and(|bot| bot["look"] == face("bean", "green"))
    });
}

/// A server whose bots ponder: a thought held until `thought`, then a message held until
/// `release`.
fn pondering_user() -> User {
    let user = User::with_fake_agent();
    user.fake_script(json!({"turns": [
        {"when": "hello", "do": [{"say": "Hello from the server's bot."}]},
        {"when": "ponder", "do": [{"think": "Which export first?"}, {"hold": "thought"},
            {"say": "Reading the export."}, {"hold": "release"}, {"say": "Done."}]}
    ]}));
    user
}

/// The server's bot Ada with a face, listed on the pc: its id.
fn face_bot(pc: &Machine, server: &Machine) -> String {
    let made = server
        .user
        .call(
            "bot.create",
            json!({"name": "Ada", "look": {"face": {"head": "dome", "colour": "teal"}}}),
        )
        .unwrap();
    let id = made["bot"]["id"].as_str().unwrap().to_owned();
    eventually("pc lists the server's bot", || listed(pc, &id).is_some());
    id
}

#[test]
fn a_bot_s_face_is_the_one_its_machine_says_on_another_machine() {
    let (_hub, pc, server) = pc_and_server_on(Machine::of(agent_user()), pondering_user());
    add_app(&pc.user);
    add_app(&server.user);
    let id = face_bot(&pc, &server);
    let face_on = |machine: &Machine| {
        listed(machine, &id).map(|bot| bot["expression"].as_str().unwrap_or_default().to_owned())
    };
    eventually("awake on the pc", || {
        face_on(&pc).as_deref() == Some("awake")
    });

    server
        .user
        .call("bot.send", json!({"bot": id, "message": "ponder"}))
        .unwrap();
    eventually("busy on the server and on the pc", || {
        face_on(&server).as_deref() == Some("busy") && face_on(&pc).as_deref() == Some("busy")
    });
    std::fs::write(server.user.path("fake").join("thought"), "").unwrap();
    std::fs::write(server.user.path("fake").join("release"), "").unwrap();
    eventually("awake on the pc after its turn", || {
        // What it told is seen.
        let read = json!({"session": id});
        server.user.call("notifications.read", read).unwrap();
        face_on(&pc).as_deref() == Some("awake")
    });
}

#[test]
fn a_machine_that_knows_no_face_still_lists_the_bots_of_another_while_one_works() {
    // The pc refuses the faces as a machine that does not know them does.
    let before = agent_user().with_env("FLOTTILLE_TEST_UNKNOWN_MESSAGES", "faces");
    let (_hub, pc, server) = pc_and_server_on(Machine::of(before), pondering_user());
    add_app(&pc.user);
    add_app(&server.user);
    let id = face_bot(&pc, &server);

    server
        .user
        .call("bot.send", json!({"bot": id, "message": "ponder"}))
        .unwrap();
    eventually("busy on the server", || {
        listed(&server, &id).is_some_and(|bot| bot["expression"] == "busy")
    });
    // Its list still comes while the bot works: its state; no face said, which a client gives by
    // its state and what its bell counts.
    eventually("the pc lists it working", || {
        listed(&pc, &id).is_some_and(|bot| bot["state"] == "working" && bot["expression"].is_null())
    });
    std::fs::write(server.user.path("fake").join("thought"), "").unwrap();
    std::fs::write(server.user.path("fake").join("release"), "").unwrap();
    eventually("the pc lists it at rest again", || {
        listed(&pc, &id).is_some_and(|bot| bot["state"] == "at_rest" && bot["expression"].is_null())
    });
    // A bot made after it is listed too: the list was never refused.
    let made = server
        .user
        .call(
            "bot.create",
            json!({"name": "Bea", "look": {"colour": "#4f8cf7"}}),
        )
        .unwrap();
    let bea = made["bot"]["id"].as_str().unwrap().to_owned();
    eventually("the pc lists the new bot", || listed(&pc, &bea).is_some());
}

/// The bot of the server that tells the user something, nobody at its page: what the pc shows of it.
fn told_there(pc: &Machine, server: &Machine) -> String {
    let id = face_bot(pc, server);
    server
        .user
        .call("bot.send", json!({"bot": id, "message": "status"}))
        .unwrap();
    eventually("unread on the server", || {
        listed(server, &id).is_some_and(|bot| bot["expression"] == "unread")
    });
    id
}

/// A server whose bots tell the user where the export is.
fn telling_user() -> User {
    let user = User::with_fake_agent();
    user.fake_script(json!({"turns": [{"when": "status", "do": [
        {"mcp": {"tool": "tell", "arguments": {"text": "The export is merged."}}},
        {"say": "Told the user."}]}]}));
    user
}

/// A server whose bots tell the user where the export is, then work on until `release`.
fn telling_in_its_turn() -> User {
    let user = User::with_fake_agent();
    user.fake_script(json!({"turns": [{"when": "status", "do": [
        {"mcp": {"tool": "tell", "arguments": {"text": "The export is merged."}}},
        {"hold": "release"},
        {"say": "Told the user."}]}]}));
    user
}

#[test]
fn a_message_told_in_a_turn_is_said_on_another_machine_and_seen_there() {
    let (_hub, pc, server) = pc_and_server_on(Machine::of(agent_user()), telling_in_its_turn());
    add_app(&server.user);
    let id = face_bot(&pc, &server);
    server
        .user
        .call("bot.send", json!({"bot": id, "message": "status"}))
        .unwrap();
    // Said at once, the turn not over: on the server and on the pc.
    eventually("busy with its message on the server and on the pc", || {
        let on = |machine: &Machine| {
            listed(machine, &id).map(|bot| (bot["expression"].clone(), bot["unread_since"].clone()))
        };
        on(&server).is_some_and(|(expression, since)| expression == "busy" && since.is_number())
            && on(&pc) == on(&server)
    });

    // Its page comes in front on the pc: seen for every machine, the bot still at work.
    let row = format!("{id}@server");
    let _window = common::desktop::Window::open(&pc.user, true, Some(&row));
    for machine in [&server, &pc] {
        eventually("busy with nothing unread once it is seen", || {
            listed(machine, &id)
                .is_some_and(|bot| bot["expression"] == "busy" && bot["unread_since"].is_null())
        });
    }
    std::fs::write(server.user.path("fake").join("release"), "").unwrap();
}

#[test]
fn a_message_seen_on_any_machine_takes_the_unread_face_away() {
    let (_hub, pc, server) = pc_and_server_on(Machine::of(agent_user()), telling_user());
    add_app(&server.user);
    let id = told_there(&pc, &server);
    eventually("unread on the pc, since the message came", || {
        listed(&pc, &id).is_some_and(|bot| {
            bot["expression"] == "unread"
                && bot["unread_since"] == listed(&server, &id).unwrap()["unread_since"]
        })
    });

    // Its page comes in front on the pc: seen for every machine.
    let row = format!("{id}@server");
    let _window = common::desktop::Window::open(&pc.user, true, Some(&row));
    for machine in [&server, &pc] {
        eventually("awake once it is seen", || {
            listed(machine, &id).is_some_and(|bot| bot["expression"] == "awake")
        });
    }
}

#[test]
fn a_machine_of_before_is_told_a_face_it_knows() {
    // The pc says it is a 0.7.3.
    let before = agent_user().with_env(
        "FLOTTILLE_TEST_LINK_HELLO",
        &json!({"flottille": "0.7.3", "protocols": [flottille_protocol::PROTOCOL]}).to_string(),
    );
    let (_hub, pc, server) = pc_and_server_on(Machine::of(before), telling_user());
    add_app(&server.user);
    let id = told_there(&pc, &server);
    eventually("the pc told it is at rest", || {
        listed(&pc, &id).is_some_and(|bot| bot["expression"] == "awake")
    });
    assert_eq!(listed(&pc, &id).unwrap()["unread_since"], Value::Null);
}

#[test]
fn a_client_of_before_served_over_a_link_is_told_a_face_it_knows() {
    // The client's build is its link's: here the pc's command line, of 0.7.3, reads the server as a
    // phone does.
    let before = agent_user().with_env(
        "FLOTTILLE_TEST_LINK_HELLO",
        &json!({"flottille": "0.7.3", "protocols": [flottille_protocol::PROTOCOL]}).to_string(),
    );
    let (_hub, pc, server) = pc_and_server_on(Machine::of(before), telling_user());
    add_app(&server.user);
    let id = told_there(&pc, &server);

    // Each answer that says a bot.
    let shown = json_of(pc.on("server", &["bot", "show", &id, "--json"]));
    assert_eq!(shown["bot"]["expression"], "awake", "{shown}");
    assert!(shown["bot"].get("unread_since").is_none(), "{shown}");
    let bots = json_of(pc.on("server", &["bot", "list", "--json"]));
    let ada = bots["bots"].as_array().unwrap().iter();
    let ada = ada.clone().find(|bot| bot["id"] == id.as_str()).unwrap();
    assert_eq!(ada["expression"], "awake", "{ada}");

    // And its events, from the first.
    let watch = pc.user.watch(&["--machine", "server", "--after", "0"]);
    let worked = std::cell::Cell::new(false);
    let said = watch.until(|event| {
        let its = event["name"] == "bot.state" && event["data"]["bot"] == id.as_str();
        worked.set(worked.get() || its && event["data"]["expression"] == "busy");
        its && worked.get() && event["data"]["state"] == "at_rest"
    });
    for event in said.iter().filter(|event| event["name"] == "bot.state") {
        assert_ne!(event["data"]["expression"], "unread", "{event}");
        assert!(event["data"].get("unread_since").is_none(), "{event}");
    }
    // The server's own clients are told all of it.
    assert_eq!(listed(&server, &id).unwrap()["expression"], "unread");
}

#[test]
fn a_reaction_is_played_on_every_machine() {
    let (_hub, pc, server) = pc_and_server_on(Machine::of(agent_user()), agent_user());
    add_app(&server.user);
    let id = face_bot(&pc, &server);
    let opened = server.user.received_requests("session/new").len();
    server
        .user
        .call("bot.send", json!({"bot": id, "message": "hello"}))
        .unwrap();
    let (url, authorization) = server_of(&server.user, opened);
    eventually("at rest", || {
        listed(&server, &id).is_some_and(|bot| bot["state"] == "at_rest")
    });
    let mcp = Mcp::initialize(&url, &authorization);
    let added = mcp.call(
        "bot_task",
        json!({"action": "add", "title": "Fix the login"}),
    );
    let task: u64 = added.text["Task ".len()..]
        .split_whitespace()
        .next()
        .unwrap()
        .parse()
        .unwrap();
    let done = mcp.call(
        "bot_task",
        json!({"action": "update", "task": task, "state": "done",
            "proof": "https://forge.example/app/pull/7"}),
    );
    assert!(!done.error, "{}", done.text);
    let watch = pc.user.watch(&["--after", "0"]);
    let said = watch.until(|event| event["name"] == "bot.reaction");
    let mut said = said.last().unwrap()["data"].clone();
    said.as_object_mut()
        .unwrap()
        .retain(|key, _| key != "device");
    assert_eq!(
        said,
        json!({"bot": id, "machine": "server", "reaction": "done"})
    );
}

/// The bot `name` made on `machine` with `look`: its id.
fn made_with(machine: &Machine, name: &str, look: Value) -> String {
    machine
        .user
        .call("bot.create", json!({"name": name, "look": look}))
        .unwrap()["bot"]["id"]
        .as_str()
        .unwrap()
        .to_owned()
}

#[test]
fn a_bot_of_another_machine_has_its_appearance_in_the_list() {
    let (_hub, pc, server) = pc_and_server_on(Machine::of(agent_user()), agent_user());
    add_app(&pc.user);
    add_app(&server.user);
    let looks = [
        (
            json!({"face": {"head": "dome", "colour": "teal", "mouth": true}}),
            json!({"kind": "face", "head": "dome", "colour": "teal", "mouth": true,
                "eyes": "round", "top": "none", "mark": "none", "temper": null}),
        ),
        (
            json!({"face": {"head": "cloud", "colour": "#1a1a2e"}}),
            json!({"kind": "face", "head": "cloud", "colour": "#1a1a2e", "mouth": false,
                "eyes": "round", "top": "none", "mark": "none", "temper": null}),
        ),
        (
            json!({"icon": {"name": "terminal", "colour": "blue"}}),
            json!({"kind": "icon", "icon": "terminal", "colour": "blue"}),
        ),
        (
            json!({"icon": "terminal"}),
            json!({"kind": "icon", "icon": "terminal", "colour": null}),
        ),
        (
            json!({"colour": "#4f8cf7"}),
            json!({"kind": "colour", "colour": "#4f8cf7"}),
        ),
    ];
    for (number, (look, appearance)) in looks.into_iter().enumerate() {
        let id = made_with(&server, &format!("Bot {number}"), look);
        eventually("the pc lists the server's bot", || {
            listed(&pc, &id).is_some()
        });
        let there = listed(&pc, &id).unwrap();
        assert_eq!(there["machine"], "server", "{there}");
        assert_eq!(there["appearance"], appearance, "{there}");
        // As its own machine says it.
        assert_eq!(listed(&server, &id).unwrap()["appearance"], appearance);
    }
}

#[test]
fn a_bot_of_a_machine_that_is_off_has_its_appearance() {
    let (_hub, pc, server) = pc_and_server_on(Machine::of(agent_user()), agent_user());
    add_app(&pc.user);
    add_app(&server.user);
    let id = face_bot(&pc, &server);

    assert!(server.user.run(&["daemon", "stop"]).status.success());
    eventually("the bot offline on the pc", || {
        listed(&pc, &id).is_some_and(|bot| bot["state"] == "offline")
    });

    let off = listed(&pc, &id).unwrap();
    assert_eq!(
        off["appearance"],
        json!({"kind": "face", "head": "dome", "colour": "teal", "mouth": false,
                "eyes": "round", "top": "none", "mark": "none", "temper": null}),
        "{off}"
    );
    assert_eq!(off["expression"], "offline", "{off}");
}

/// What `flottille bot face <args>` draws on `machine`.
fn drawn(machine: &Machine, args: &[&str]) -> String {
    let output = machine.user.run(&[&["bot", "face"], args].concat());
    assert!(
        output.status.success(),
        "{args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap()
}

/// A face as the window draws it, at the size `bot face` has unless given.
fn still(head: &str, colour: &str, expression: &str) -> String {
    flottille_window::face::Still::named(head, colour, expression, 128, false)
        .unwrap()
        .svg()
}

#[test]
fn bot_face_draws_a_bot_of_another_machine() {
    let (_hub, pc, server) = pc_and_server_on(Machine::of(agent_user()), agent_user());
    add_app(&pc.user);
    add_app(&server.user);
    let id = face_bot(&pc, &server);
    eventually("awake on the pc", || {
        listed(&pc, &id).is_some_and(|bot| bot["expression"] == "awake")
    });

    // By its name and by its id, with no `--machine`.
    assert_eq!(drawn(&pc, &["ada"]), still("dome", "teal", "awake"));
    assert_eq!(drawn(&pc, &[&id]), still("dome", "teal", "awake"));
    // Alive too, from its look.
    let file = pc.user.path("sheet.png");
    let to = file.to_str().unwrap();
    let said = drawn(&pc, &[&id, "--size", "32", "--sheet", to, "--json"]);
    let said: Value = serde_json::from_str(&said).unwrap();
    assert_eq!((&said["width"], &said["loops"]), (&json!(32), &json!(true)));
    assert!(std::fs::read(file).unwrap().starts_with(b"\x89PNG"));

    // A bot of the machine asked goes first by its name; the other one is drawn by its id.
    made_with(
        &pc,
        "Ada",
        json!({"face": {"head": "egg", "colour": "orange"}}),
    );
    assert_eq!(drawn(&pc, &["Ada"]), still("egg", "orange", "awake"));
    assert_eq!(drawn(&pc, &[&id]), still("dome", "teal", "awake"));

    // Its machine off: its face still, offline.
    assert!(server.user.run(&["daemon", "stop"]).status.success());
    eventually("the bot offline on the pc", || {
        listed(&pc, &id).is_some_and(|bot| bot["state"] == "offline")
    });
    assert_eq!(drawn(&pc, &[&id]), still("dome", "teal", "offline"));

    let refused = pc.user.run(&["bot", "face", "Nobody"]);
    assert!(!refused.status.success());
    let said = String::from_utf8_lossy(&refused.stderr);
    assert!(said.contains("there is no bot Nobody"), "{said}");
}

#[test]
fn a_change_of_a_bot_elsewhere_names_it() {
    let (_hub, pc, server) = pc_and_server_on(Machine::of(agent_user()), agent_user());
    add_app(&pc.user);
    add_app(&server.user);
    let ada = face_bot(&pc, &server);
    let bo = made_with(&server, "Bo", json!({"colour": "#4f8cf7"}));
    eventually("the pc lists the second bot", || listed(&pc, &bo).is_some());
    // The last the pc said of the server's bots.
    let last = || {
        pc.user
            .watch(&["--after", "0"])
            .within(std::time::Duration::from_secs(2))
            .into_iter()
            .rfind(|event| event["name"] == "bot.updated" && event["data"]["machine"] == "server")
            .map(|event| event["data"].clone())
    };

    server
        .user
        .call(
            "bot.set",
            json!({"bot": ada, "look": {"face": {"head": "egg", "colour": "orange"}}}),
        )
        .unwrap();
    eventually("the pc lists the new look", || {
        listed(&pc, &ada).is_some_and(|bot| bot["look"]["face"]["head"] == "egg")
    });
    assert_eq!(last(), Some(json!({"machine": "server", "bot": ada})));

    server.user.call("bot.remove", json!({"bot": bo})).unwrap();
    eventually("the pc lists the removed bot no more", || {
        listed(&pc, &bo).is_none()
    });
    assert_eq!(last(), Some(json!({"machine": "server", "bot": bo})));
}

#[test]
fn the_messages_of_a_bot_of_another_machine() {
    let server_user = agent_user();
    server_user.fake_script(json!({"turns": [
        {"when": "hello", "do": [
            {"mcp": {"tool": "tell", "arguments": {"text": "Hello from the **server**."}}},
            {"say": "Greeted."}]}
    ]}));
    let (_hub, pc, server) = pc_and_server_on(Machine::of(agent_user()), server_user);
    add_app(&server.user);
    server
        .user
        .call(
            "bot.create",
            json!({"name": "Ada", "look": {"colour": "#4f8cf7"}}),
        )
        .unwrap();
    let sent = pc.on("server", &["bot", "send", "Ada", "hello", "--json"]);
    assert!(
        sent.status.success(),
        "{}",
        String::from_utf8_lossy(&sent.stderr)
    );

    let read = || json_of(pc.on("server", &["agent", "messages", "Ada", "--json"]));
    eventually("its answer", || {
        read()["messages"].as_array().unwrap().len() == 2
    });

    let page = read();
    assert_eq!(page["messages"][0]["from"], "user", "{page}");
    assert_eq!(page["messages"][0]["text"], "hello", "{page}");
    assert_eq!(page["messages"][1]["from"], "agent", "{page}");
    assert_eq!(
        page["messages"][1]["text"], "Hello from the **server**.",
        "{page}"
    );
}

/// #2436: what the user writes from another machine is taken at once too, while the bot files its
/// memory: that turn is cut.
#[test]
fn a_message_from_another_machine_during_the_memory_turn_of_a_bot_is_taken_at_once() {
    // Its daemon stopped as the test ends, the turn that hangs is cut at once.
    let server = User::with_fake_agent().with_env("FLOTTILLE_STOP_COMPACTION_MS", "500");
    server.fake_script(json!({"turns": [
        {"when": "Before Flottille compacts your conversation", "do": [{"hang": true}]},
        {"when": "FULL", "do": [{"say": "A long piece of work."},
            {"usage": {"used": 145_000, "size": 200_000}}]},
        {"when": "again", "do": [{"say": "Here again."}]}
    ]}));
    let (_hub, pc, server) = pc_and_server_on(Machine::of(agent_user()), server);
    add_app(&server.user);
    let made = json_of(pc.on(
        "server",
        &["bot", "create", "Ada", "--colour", "#4f8cf7", "--json"],
    ));
    let id = made["bot"]["id"].as_str().unwrap().to_owned();
    pc.on("server", &["bot", "send", &id, "FULL"]);
    let prompted = |words: &str| {
        server
            .user
            .received_requests("session/prompt")
            .iter()
            .any(|prompt| prompt.to_string().contains(words))
    };
    eventually("its memory-first turn", || {
        prompted("Before Flottille compacts your conversation")
    });

    pc.on("server", &["bot", "send", &id, "again"]);
    eventually("its answer", || {
        said(
            &server
                .user
                .call("agent.show", json!({"agent": id}))
                .unwrap(),
        )
        .contains("Here again.")
    });
    assert_eq!(server.user.received_requests("session/new").len(), 1);
}

/// The look of a face that wears something of each family.
fn worn_look() -> Value {
    json!({"face": {"head": "squircle", "colour": "#12ab34", "mouth": true, "eyes": "glossy",
        "top": "scientist", "mark": "moustache", "temper": "dreamy"}})
}

#[test]
fn a_look_keeps_its_eyes_its_hat_its_mark_and_its_temper() {
    let (_hub, pc, server) = pc_and_server_on(Machine::of(agent_user()), agent_user());
    add_app(&server.user);
    let id = made_with(&server, "Ada", worn_look());
    eventually("the pc lists it with all it wears", || {
        listed(&pc, &id).is_some_and(|bot| bot["look"] == worn_look())
    });
    assert_eq!(
        listed(&pc, &id).unwrap()["appearance"],
        listed(&server, &id).unwrap()["appearance"]
    );
    assert_eq!(
        drawn(&pc, &[&id, "--expression", "busy"]),
        drawn(&server, &[&id, "--expression", "busy"])
    );

    // One of them changed from the pc, on its machine: the pc follows.
    let set = pc.on("server", &["bot", "set", "Ada", "--top", "none"]);
    assert!(
        set.status.success(),
        "{}",
        String::from_utf8_lossy(&set.stderr)
    );
    let mut bare = worn_look();
    bare["face"]["top"] = "none".into();
    eventually("the hat taken off on the pc", || {
        listed(&pc, &id).is_some_and(|bot| bot["look"] == bare)
    });

    // Its machine off, it is drawn as it was.
    assert!(server.user.run(&["daemon", "stop"]).status.success());
    eventually("the bot offline on the pc", || {
        listed(&pc, &id).is_some_and(|bot| bot["state"] == "offline")
    });
    assert_eq!(listed(&pc, &id).unwrap()["look"], bare);
}

#[test]
fn a_machine_of_before_draws_the_head_and_the_colour_it_knows() {
    // The pc refuses what the faces wear as a machine that does not know it does, and its list of
    // bots has the bound of a look every released machine has.
    let before = agent_user().with_env("FLOTTILLE_TEST_UNKNOWN_MESSAGES", "looks");
    let (_hub, pc, server) = pc_and_server_on(Machine::of(before), agent_user());
    add_app(&server.user);
    let id = made_with(&server, "Ada", worn_look());
    let known = json!({"face": {"head": "squircle", "colour": "#12ab34", "mouth": true}});
    eventually("the pc lists it by what it knows", || {
        listed(&pc, &id).is_some_and(|bot| bot["look"] == known)
    });
    // And goes on: its list was never refused.
    let bea = made_with(&server, "Bea", json!({"colour": "#4f8cf7"}));
    eventually("the pc lists the next one", || listed(&pc, &bea).is_some());
}

#[test]
fn a_bot_of_another_machine_takes_an_account_of_that_machine() {
    let (_hub, pc, server) = pc_and_server_on(Machine::of(agent_user()), agent_user());
    let folder = server.user.path("claude-work");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join(".credentials.json"), "{}").unwrap();
    server
        .user
        .call(
            "provider.add_account",
            json!({"provider": "claude", "name": "work", "folder": folder}),
        )
        .unwrap();
    let ask = |args: &[&str]| json_of(pc.on("server", args));
    let id = ask(&["bot", "create", "Ada", "--json"])["bot"]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let offered = ask(&["bot", "show", "Ada", "--json"])["bot"]["accounts"].clone();
    assert_eq!(offered[1]["name"], "work", "{offered}");

    ask(&["bot", "set", "Ada", "--account", "work", "--json"]);
    ask(&["bot", "send", "Ada", "hello", "--json"]);

    eventually("it runs there on it", || {
        server.user.received().iter().any(|entry| {
            entry["started"] == true
                && entry["env"]["CLAUDE_CONFIG_DIR"] == folder.to_str().unwrap()
        })
    });
    let shown = server
        .user
        .call("agent.show", json!({"agent": id}))
        .unwrap();
    assert_eq!(shown["agent"]["account"], "work");
}

#[test]
fn a_bots_new_pieces_reach_another_machine_and_its_list_stays_one_of_before_reads() {
    let mut look = worn_look();
    // The longest head, with a free colour and a mouth: what `bots` says of a look is bounded.
    look["face"]["head"] = "tall-pill".into();
    for (family, name) in [
        ("hair", "tied-back"),
        ("hair_colour", "black"),
        ("beard", "stubble"),
        ("glasses", "square"),
        ("brows", "brows"),
        ("lashes", "lashes"),
        ("spacing", "normal"),
        ("outfit", "watch-jacket"),
    ] {
        look["face"][family] = name.into();
    }
    let known = json!({"face": {"head": "tall-pill", "colour": "#12ab34", "mouth": true}});
    let before = agent_user().with_env("FLOTTILLE_TEST_UNKNOWN_MESSAGES", "looks");
    for (pc, seen) in [(agent_user(), &look), (before, &known)] {
        let (_hub, pc, server) = pc_and_server_on(Machine::of(pc), agent_user());
        add_app(&server.user);
        let id = made_with(&server, "Ada", look.clone());
        eventually("the pc lists it with what it knows", || {
            listed(&pc, &id).is_some_and(|bot| bot["look"] == *seen)
        });
        // Its list was never refused.
        let bea = made_with(&server, "Bea", json!({"colour": "#4f8cf7"}));
        eventually("the pc lists the next one", || listed(&pc, &bea).is_some());
    }
}

#[test]
fn another_machine_s_tasks_say_what_they_are_doing() {
    let (_hub, pc, server) = pc_and_server_on(Machine::of(agent_user()), agent_user());
    add_app(&pc.user);
    add_app(&server.user);
    let made = server
        .user
        .call(
            "bot.create",
            json!({"name": "Ada", "look": {"colour": "#4f8cf7"}}),
        )
        .unwrap();
    let id = made["bot"]["id"].as_str().unwrap().to_owned();
    let opened = server.user.received_requests("session/new").len();
    server
        .user
        .call("bot.send", json!({"bot": id, "message": "hello"}))
        .unwrap();
    let (url, authorization) = server_of(&server.user, opened);
    let added = Mcp::initialize(&url, &authorization).call(
        "bot_task",
        json!({"action": "add", "title": "Pick the colours", "state": "waiting_for_you"}),
    );
    assert!(!added.error, "{}", added.text);
    eventually("pc lists the server's bot", || listed(&pc, &id).is_some());

    let read = json_of(pc.on("server", &["bot", "tasks", "Ada", "--json"]));

    assert_eq!(
        read["open"][0]["doing"],
        json!({"code": "you", "says": "Waits for you"}),
        "{read}"
    );
}
