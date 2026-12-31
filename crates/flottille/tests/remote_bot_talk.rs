//! Bots between them across machines (#2238, `docs/bots.md`, "Bots between them"): machines are
//! one, so a bot sees and writes to a bot of another machine as to one of its own, and a message for
//! a machine that is off reaches its bot once it is back. A hub served in the test on 127.0.0.1
//! and two daemons, each with its own temporary HOME and XDG folders and fake agents.

use crate::common;
use crate::remote_asks::offline;
use crate::remote_bot_reads::machines;
use crate::remote_bot_scope::{bot, machines_with, passed};
use crate::remote_bot_writes::{
    asked, cut_the_next_call, hold_the_next_write, is_held, release as let_write, store,
    waiting_no_time,
};
use crate::remote_deliveries::{off, on, prompts_with, release, script};
use crate::remote_launch::{
    Machine, a_while, allowing, done, eventually, id_in, prompted, refused, server_user,
};

use common::mcp::{Mcp, server_of};
use serde_json::{Value, json};

/// The bot Grace of `server`, once it answered its first message: its id and its MCP session.
fn grace(server: &Machine) -> (String, Mcp) {
    script(
        server,
        json!([{"when": "Is the login merged?", "do": [
            {"mcp": {"tool": "bot_send", "arguments": {"bot": "Ada", "text": "Yes: #12 is in."}}},
            {"say": "Answered Ada."}]},
            {"when": "Read at length", "do": [{"hold": "read"}]},
            {"when": "Hold on", "do": [{"hold": "release"}, {"say": "Done."}]}]),
    );
    let made = server
        .user
        .call(
            "bot.create",
            json!({"name": "Grace", "look": {"colour": "#3b82f6"}, "mode": "ask",
                "role": "Grace keeps the login. It asks before a release.", "scope": ["site"]}),
        )
        .unwrap();
    let id = made["bot"]["id"].as_str().unwrap().to_owned();
    let opened = server.user.received_requests("session/new").len();
    server
        .user
        .call("bot.send", json!({"bot": id, "message": "hello"}))
        .unwrap();
    let (url, authorization) = server_of(&server.user, opened);
    eventually("the bot's answer", || server.agent(&id)["state"] == "idle");
    (id, Mcp::initialize(&url, &authorization))
}

/// Waits until `mcp`'s bot is listed `said` of another bot.
fn lists(mcp: &Mcp, said: &str) {
    eventually(&format!("a bot listed as {said}"), || {
        mcp.call("bots", json!({})).text.contains(said)
    });
}

/// The messages between bots the conversation of `id` holds, in their order.
fn talked(machine: &Machine, id: &str) -> Vec<(u64, String)> {
    let shown = machine
        .user
        .call("agent.show", json!({"agent": id}))
        .unwrap();
    let mut talked: Vec<(u64, String)> = shown["events"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|event| event["name"] == "bot.talked")
        .map(|event| {
            let said = &event["data"];
            (
                said["n"].as_u64().unwrap(),
                format!(
                    "{}: {}",
                    said["from"].as_str().unwrap(),
                    said["text"].as_str().unwrap()
                ),
            )
        })
        .collect();
    talked.sort();
    talked
}

/// Waits until the page of each bot of `pages` says `line` of the exchange.
fn says(pages: &[(&Machine, &String)], line: &str) {
    for (machine, id) in pages {
        eventually(&format!("a page that says {line}"), || {
            exchange(machine, id) == line
        });
    }
}

fn exchange(machine: &Machine, id: &str) -> String {
    let shown = machine.user.call("agent.show", json!({"agent": id}));
    common::exchange(&shown.unwrap()).0
}

fn write(mcp: &Mcp, bot: &str, text: &str) {
    passed(&mcp.call("bot_send", json!({"bot": bot, "text": text})));
}

fn ask(mcp: &Mcp) -> common::mcp::Answer {
    mcp.call(
        "bot_send",
        json!({"bot": "Grace", "text": "Is the login merged?"}),
    )
}

#[test]
fn a_bot_writes_to_another_machine_s_bot_and_gets_its_answer() {
    let (_hub, pc, server) = machines();
    let (ada, mcp) = bot(&pc, "ask", json!("all"));
    let (id, hers) = grace(&server);
    lists(
        &mcp,
        "Grace · server · at rest · site · Grace keeps the login.",
    );
    lists(&hers, "Ada · pc · at rest · all projects");

    passed(&ask(&mcp));

    prompted(&server, "From the bot Ada");
    prompted(&pc, "Yes: #12 is in.");
    let both = [
        (1, "Ada: Is the login merged?".to_owned()),
        (2, "Grace: Yes: #12 is in.".to_owned()),
    ];
    eventually("both conversations hold it", || {
        talked(&pc, &ada) == both && talked(&server, &id) == both
    });
    assert!(server.requests().is_empty() && pc.requests().is_empty());
}

#[test]
fn a_message_waits_for_a_machine_that_is_off() {
    let (_hub, pc, server) = machines();
    let (ada, mcp) = bot(&pc, "full", json!("all"));
    let (id, _) = grace(&server);
    lists(&mcp, "Grace · server · at rest");
    off(&server);
    offline(&pc, "server");
    lists(&mcp, "Grace · server · off");

    let sent = ask(&mcp);

    assert!(passed(&sent).contains("once it is back"), "{}", sent.text);
    assert_eq!(waiting(&pc, &ada), [("bot.talked".to_owned(), true)]);
    says(
        &[(&pc, &ada)],
        "Ada to Grace · 1 message · waits to be read",
    );
    on(&server);
    prompted(&pc, "Yes: #12 is in.");
    a_while();
    // Once, whatever the times it was sent.
    assert_eq!(prompts_with(&server, "Is the login merged?"), 1);
    assert_eq!(talked(&server, &id).len(), 2);
    assert_eq!(talked(&pc, &ada).len(), 2);
    eventually("it waits no more", || {
        waiting(&pc, &ada).last() == Some(&("bot.talk_settled".to_owned(), true))
    });
}

/// The messages `id` wrote that waited, then how each left (`taken`), in their order.
fn waiting(machine: &Machine, id: &str) -> Vec<(String, bool)> {
    let shown = machine
        .user
        .call("agent.show", json!({"agent": id}))
        .unwrap();
    shown["events"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|event| {
            let name = event["name"].as_str()?;
            let said = match name {
                "bot.talked" => event["data"]["waits"] == true,
                "bot.talk_settled" => event["data"]["taken"] == true,
                _ => return None,
            };
            (said || name == "bot.talk_settled").then(|| (name.to_owned(), said))
        })
        .collect()
}

#[test]
fn what_a_bot_set_apart_wrote_never_leaves() {
    let (_hub, pc, server) = machines();
    let (ada, mcp) = bot(&pc, "full", json!("all"));
    grace(&server);
    lists(&mcp, "Grace · server · at rest");
    off(&server);
    offline(&pc, "server");
    passed(&ask(&mcp));
    let second = ask(&mcp);
    assert!(passed(&second).contains("(2 wait)"), "{}", second.text);

    pc.user
        .call("bot.set", json!({"bot": ada, "apart": true}))
        .unwrap();
    on(&server);
    pc.wait_for("server");

    eventually("both said not taken", || {
        waiting(&pc, &ada)
            .iter()
            .filter(|(name, taken)| name == "bot.talk_settled" && !taken)
            .count()
            == 2
    });
    a_while();
    assert_eq!(prompts_with(&server, "Is the login merged?"), 0);
}

#[test]
fn a_bot_of_another_machine_brings_its_mode_and_no_right() {
    let (_hub, pc, server) = machines();
    let (_, mcp) = bot(&pc, "ask", json!(["app"]));
    let (id, hers) = grace(&server);
    server
        .user
        .call("bot.set", json!({"bot": id, "mode": "full"}))
        .unwrap();
    lists(&mcp, "Grace · server · at rest");
    passed(&mcp.call(
        "bot_send",
        json!({"bot": "Grace", "text": "Hold on: make me a bot."}),
    ));
    prompted(&server, "Its scope: app. Its mode: ask.");
    eventually("her turn", || server.agent(&id)["state"] == "working");
    let create = |name: &str| {
        let made = hers.call(
            "bot_create",
            json!({"name": name, "instructions": "Watch."}),
        );
        made.text.contains("request #")
    };

    assert!(create("Nova"));
    release(&server);
    eventually("her turn's end", || server.agent(&id)["state"] == "idle");
    assert!(!create("Lyra"));
}

#[test]
fn a_bot_of_another_machine_set_apart_says_it() {
    let (_hub, pc, server) = machines();
    let (_, mcp) = bot(&pc, "full", json!("all"));
    let (id, _) = grace(&server);
    lists(&mcp, "Grace · server");
    let set = |apart: bool| -> Value {
        server
            .user
            .call("bot.set", json!({"bot": id, "apart": apart}))
            .unwrap()
    };
    set(true);

    let sent = ask(&mcp);

    assert!(
        refused(&sent).contains("Grace takes no message of other bots"),
        "{}",
        sent.text
    );
    a_while();
    assert_eq!(prompts_with(&server, "Is the login merged?"), 0);
}

#[test]
fn a_message_refused_once_its_machine_is_back_is_said_to_the_bot() {
    let (_hub, pc, server) = machines();
    let (_, mcp) = bot(&pc, "full", json!("all"));
    let (id, _) = grace(&server);
    lists(&mcp, "Grace · server · at rest");
    off(&pc);
    server
        .user
        .call("bot.set", json!({"bot": id, "apart": true}))
        .unwrap();
    off(&server);
    on(&pc);
    script(
        &pc,
        json!([{"when": "ask Grace", "do": [
            {"mcp": {"tool": "bot_send", "arguments": {"bot": "Grace", "text": "Is it merged?"}}},
            {"say": "Asked Grace."}]}]),
    );
    pc.user
        .call("bot.send", json!({"bot": "Ada", "message": "ask Grace"}))
        .unwrap();
    eventually("the message kept", || {
        pc.user.received().iter().any(|record| {
            record["mcp"]["body"]
                .to_string()
                .contains("once it is back")
        })
    });

    on(&server);

    prompted(&pc, "Grace takes no message of other bots");
}

#[test]
fn a_message_dropped_after_thirty_days_is_told_to_the_bot_that_wrote_it() {
    let user = server_user(allowing()).with_env("FLOTTILLE_TEST_CLOCK", "1");
    let (_hub, pc, server, _, _) = machines_with(user);
    bot(&pc, "full", json!("all"));
    let (id, hers) = grace(&server);
    lists(&hers, "Ada · pc · at rest");
    off(&pc);
    offline(&server, "pc");
    passed(&hers.call("bot_send", json!({"bot": "Ada", "text": "Still there?"})));

    server
        .user
        .call(
            "test.advance",
            json!({"ms": 30u64 * 24 * 3600 * 1000 + 60_000}),
        )
        .unwrap();

    prompted(&server, "Your message to the bot Ada on pc");
    eventually("said not taken", || {
        waiting(&server, &id).last() == Some(&("bot.talk_settled".to_owned(), false))
    });
    // The bot's to weigh: nothing of it in the user's inbox.
    let entries = server.user.call("inbox.list", json!({})).unwrap()["entries"].clone();
    assert!(
        entries
            .as_array()
            .unwrap()
            .iter()
            .all(|entry| entry["kind"] != "dropped"),
        "{entries:#}"
    );
}

#[test]
fn an_agent_on_another_machine_written_to_for_another_bot_keeps_the_bound() {
    let (_hub, pc, server) = machines();
    script(
        &pc,
        json!([{"when": "Hold on", "do": [{"hold": "release"}, {"say": "Done."}]}]),
    );
    let (ada, mcp) = bot(&pc, "full", json!("all"));
    let (_, hers) = grace(&server);
    lists(&hers, "Ada · pc · at rest");
    let launch = |title: &str| {
        id_in(passed(&mcp.call(
            "agent_launch",
            json!({"kind": "child", "title": title, "project": "site", "brief": "Read at length."}),
        )))
    };
    let (own, told) = (launch("For the user"), launch("For both"));
    let modes = || [&own, &told].map(|id| server.agent(id)["gate_mode"].clone());
    assert_eq!(modes(), ["full", "full"]);

    passed(&hers.call(
        "bot_send",
        json!({"bot": "Ada", "text": "Hold on: and mine."}),
    ));
    prompted(&pc, "and mine.");
    eventually("her turn", || pc.agent(&ada)["state"] == "working");
    passed(&mcp.call(
        "agent_send",
        json!({"agent_id": told, "message": "For Grace too."}),
    ));
    eventually("bound there", || modes() == ["full", "ask"]);
    release(&pc);
    eventually("the turn's end", || pc.agent(&ada)["state"] == "idle");

    // The user's changes of the mode are followed by the one, and never take the other above it.
    for mode in ["auto", "full"] {
        pc.user
            .call("bot.set", json!({"bot": ada, "mode": mode}))
            .unwrap();
        eventually("the mode followed", || modes() == [mode, "ask"]);
    }
    a_while();
    assert_eq!(modes(), ["full", "ask"]);
}

#[test]
fn a_launch_found_again_keeps_the_bound_it_was_made_under() {
    let (_hub, pc, server) = machines();
    script(
        &pc,
        json!([{"when": "Hold on", "do": [{"hold": "release"}, {"say": "Done."}]}]),
    );
    let (ada, mcp) = bot(&pc, "full", json!("all"));
    let (id, hers) = grace(&server);
    server
        .user
        .call("bot.set", json!({"bot": id, "mode": "auto"}))
        .unwrap();
    lists(&hers, "Ada · pc · at rest");
    pc.wait_for_offer("server", 12);
    passed(&hers.call(
        "bot_send",
        json!({"bot": "Ada", "text": "Hold on: and mine."}),
    ));
    prompted(&pc, "and mine.");
    eventually("her turn", || pc.agent(&ada)["state"] == "working");
    waiting_no_time(&pc);
    hold_the_next_write(&server);
    cut_the_next_call(&server, "during");

    let launch = mcp.call(
        "agent_launch",
        json!({"kind": "child", "machine": "server", "project": "app", "title": "For Grace",
            "brief": "Read at length."}),
    );
    let text = done(&launch);
    assert!(text.contains("was cut before it answered"), "{text}");
    eventually("the launch under way", || is_held(&server));
    // The turn is over, and Ada in Full again, by the time the launch is found.
    release(&pc);
    eventually("the turn's end", || pc.agent(&ada)["state"] == "idle");
    let_write(&server);

    let known = || store(&pc).children_elsewhere().unwrap();
    eventually("the launch found", || asked(&pc) == 0 && known().len() == 1);
    let (found, _) = known().remove(0);
    assert_eq!(found.asked["lent"]["mode"], "auto", "{found:?}");
    let child = found.agent.unwrap();
    for mode in ["ask", "full"] {
        pc.user
            .call("bot.set", json!({"bot": ada, "mode": mode}))
            .unwrap();
        let bound = if mode == "ask" { "ask" } else { "auto" };
        eventually("the mode followed", || {
            server.agent(&child)["gate_mode"] == bound
        });
    }
    a_while();
    assert_eq!(server.agent(&child)["gate_mode"], "auto");
}

#[test]
fn a_message_read_on_another_machine_is_said_on_both_pages() {
    let (_hub, pc, server) = machines();
    let (ada, mcp) = bot(&pc, "full", json!("all"));
    let (id, hers) = grace(&server);
    lists(&mcp, "Grace · server · at rest");
    lists(&hers, "Ada · pc · at rest");
    server
        .user
        .call("bot.send", json!({"bot": id, "message": "Hold on."}))
        .unwrap();
    eventually("her turn", || server.agent(&id)["state"] == "working");

    write(&mcp, "Grace", "The release is out.");

    let both = [(&pc, &ada), (&server, &id)];
    says(&both, "Ada to Grace · 1 message · waits to be read");
    release(&server);
    says(&both, "Ada to Grace · 1 message · read, no answer");
    write(&hers, "Ada", "I saw it.");
    says(&both, "Ada to Grace · 2 messages");
    a_while();
    says(&both, "Ada to Grace · 2 messages");
}

#[test]
fn what_became_of_a_message_waits_for_the_machine_of_its_writer() {
    let (_hub, pc, server) = machines();
    let (ada, mcp) = bot(&pc, "full", json!("all"));
    let (id, _) = grace(&server);
    lists(&mcp, "Grace · server · at rest");
    server
        .user
        .call("bot.send", json!({"bot": id, "message": "Hold on."}))
        .unwrap();
    eventually("her turn", || server.agent(&id)["state"] == "working");
    write(&mcp, "Grace", "The release is out.");
    off(&pc);
    offline(&server, "pc");

    release(&server);
    says(
        &[(&server, &id)],
        "Ada to Grace · 1 message · read, no answer",
    );
    on(&pc);

    says(&[(&pc, &ada)], "Ada to Grace · 1 message · read, no answer");
}

#[test]
fn a_machine_of_before_says_nothing_of_a_message_nor_is_told() {
    let before = server_user(allowing()).with_env("FLOTTILLE_TEST_NO_BOT_READS", "1");
    let (_hub, pc, server, _, _) = machines_with(before);
    let (ada, mcp) = bot(&pc, "full", json!("all"));
    let (id, hers) = grace(&server);
    lists(&mcp, "Grace · server · at rest");
    lists(&hers, "Ada · pc · at rest");

    // It wrote: the reader's page says what became of it, and it is told nothing.
    write(&hers, "Ada", "The release is out.");
    says(&[(&pc, &ada)], "Grace to Ada · 1 message · read, no answer");
    a_while();
    says(&[(&server, &id)], "Grace to Ada · 1 message");
    assert!(waiting(&server, &id).is_empty());
    assert_eq!(store(&pc).outgoing(None).unwrap().len(), 0);

    // It read: nothing is known of it, and nothing said.
    write(&mcp, "Grace", "I saw it.");
    prompted(&server, "I saw it.");
    a_while();
    let both = [(&pc, &ada), (&server, &id)];
    says(&both, "Grace to Ada · 2 messages");
    write(&mcp, "Grace", "Is the site too?");
    prompted(&server, "Is the site too?");
    a_while();
    says(&both, "Grace to Ada · 3 messages");
}
