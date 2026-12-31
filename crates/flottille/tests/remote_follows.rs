//! A followed address of one machine and the agents of another (#2780, `docs/follows.md`, "Machines are
//! one"): one machine reads it, and a bot of any other follows it, reads it and is told of it as if it
//! were its own. A hub served in the test on 127.0.0.1 and two daemons, each with its own temporary
//! HOME and XDG folders and fake agents, and a small web server on loopback.

use std::time::Duration;

use crate::common::calendars::{Calendars, day, meeting, said};
use crate::remote_asks::offline;
use crate::remote_bot_reads::machines;
use crate::remote_bot_scope::{bot, passed};
use crate::remote_deliveries::{off, on, prompts_with};
use crate::remote_launch::{Machine, a_while, eventually, prompted};

use serde_json::{Value, json};

const WAKE: &str = "Work changed, a calendar you follow";

fn follow(server: &Machine, web: &Calendars) -> Value {
    let asked = json!({"name": "Work", "link": web.link("Work")});
    server.user.call("follow.add", asked).unwrap()["follow"].clone()
}

fn read(server: &Machine) -> Value {
    let asked = json!({"follow": "Work"});
    let read = server
        .user
        .call_within("follow.read", asked, Duration::from_secs(40));
    read.unwrap()
}

fn asks(machine: &Machine) -> Vec<Value> {
    let asks = machine.user.call("vault.asks", json!({})).unwrap()["asks"].clone();
    asks.as_array().unwrap().clone()
}

fn who(server: &Machine) -> Vec<Value> {
    let listed = server.user.call("follow.list", json!({})).unwrap();
    listed["follows"][0]["who"].as_array().unwrap().clone()
}

/// The link of an address outlives its daemon as in a real keyring, which the tests' is not.
fn keyring_keeps(machine: &Machine, id: &Value, link: &str) {
    let file = machine.user.path("config/flottille/keyring.toml");
    let kept = std::fs::read_to_string(&file).unwrap();
    let id = id.as_str().unwrap();
    std::fs::write(
        &file,
        format!("{kept}[kept]\n\"follow:{id}\" = \"{link}\"\n"),
    )
    .unwrap();
}

#[test]
fn a_bot_asks_on_its_own_machine_for_an_address_another_reads_and_is_told_of_it() {
    let (_hub, pc, server) = machines();
    let web = Calendars::start();
    web.publish("Work", &[meeting("a", "Talk", day(3), 9, "")]);
    follow(&server, &web);
    let (ada, mcp) = bot(&pc, "ask", json!("all"));

    let call = |args: Value| mcp.call("follow", args);
    let listed = call(json!({"action": "list"}));
    assert!(
        passed(&listed).contains("Work, a calendar, read on server"),
        "{}",
        listed.text
    );
    passed(&call(
        json!({"action": "start", "name": "Work", "why": "to prepare each meeting"}),
    ));
    assert!(
        asks(&server).is_empty(),
        "it waits on the machine of who asks"
    );
    let ask = asks(&pc)[0].clone();
    assert_eq!(ask["agent"], ada.as_str(), "{ask}");
    assert_eq!(ask["follow"]["on"], "server", "{ask}");
    pc.user
        .call("vault.ask_accept", json!({"ask": ask["ask"]}))
        .unwrap();
    prompted(&pc, "the user lets you follow Work");
    eventually("the server takes it", || !who(&server).is_empty());
    assert_eq!(who(&server)[0]["name"], "Ada", "{:?}", who(&server));
    assert_eq!(who(&server)[0]["machine"], "pc");

    let whole = call(json!({"action": "read", "name": "Work"}));
    assert!(passed(&whole).contains("Talk"), "{}", whole.text);
    web.publish("Work", &[meeting("a", "Talk", day(3), 14, "")]);
    assert_eq!(read(&server)["outcome"], "changed");
    let line = format!("Moved: Talk, {}, ", said(day(3)));
    prompted(&pc, &line);
    a_while();
    assert_eq!(prompts_with(&pc, WAKE), 1);

    // Its leave stays there as it does on one machine.
    passed(&call(json!({"action": "stop", "name": "Work"})));
    assert!(who(&server).is_empty());
    passed(&call(json!({"action": "start", "name": "Work"})));
    assert!(asks(&pc).is_empty() && asks(&server).is_empty());
    assert_eq!(who(&server).len(), 1);
}

#[test]
fn the_user_has_a_bot_of_another_machine_follow_an_address_and_takes_it_off() {
    let (_hub, pc, server) = machines();
    let web = Calendars::start();
    web.publish("Work", &[meeting("a", "Talk", day(3), 9, "")]);
    follow(&server, &web);
    let (ada, mcp) = bot(&pc, "ask", json!("all"));
    let set = |method: &str| {
        server
            .user
            .call(method, json!({"follow": "Work", "bot": "Ada"}))
    };
    eventually("the server knows her", || set("follow.allow").is_ok());
    let read_it = json!({"action": "read", "name": "Work"});
    assert!(passed(&mcp.call("follow", read_it.clone())).contains("Talk"));
    a_while();
    // What reminds her of the user's first message may bring it.
    let woken = |prompt: &String| {
        prompt.contains("has you follow Work") && !prompt.contains("tell-reminder")
    };
    assert!(!pc.prompts().iter().any(woken), "she is not woken for it");
    pc.user
        .call("bot.send", json!({"bot": ada, "message": "and now?"}))
        .unwrap();
    prompted(&pc, "The user has you follow Work");
    set("follow.stop").unwrap();
    assert!(mcp.call("follow", read_it).error);
}

#[test]
fn what_changed_while_the_machine_that_reads_was_off_for_a_day_is_told_in_one_message() {
    let (_hub, pc, server) = machines();
    let web = Calendars::start();
    let events = [
        meeting("a", "Talk", day(3), 9, ""),
        meeting("b", "Review", day(4), 9, ""),
    ];
    web.publish("Work", &events);
    let id = follow(&server, &web)["id"].clone();
    let (_, mcp) = bot(&pc, "ask", json!("all"));
    let allow = json!({"follow": "Work", "bot": "Ada"});
    eventually("the server knows her", || {
        server.user.call("follow.allow", allow.clone()).is_ok()
    });

    off(&server);
    offline(&pc, "server");
    let listed = mcp.call("follow", json!({"action": "list"}));
    assert!(
        listed.text.contains("What server reads is not known now"),
        "{}",
        listed.text
    );
    keyring_keeps(&server, &id, &web.link("Work"));
    // It was read last a day ago.
    let store =
        rusqlite::Connection::open(server.user.path("state/flottille/flottille.db")).unwrap();
    let before =
        "UPDATE follows SET read = json_set(read, '$.at', json_extract(read, '$.at') - 86400000)";
    assert_eq!(store.execute(before, []).unwrap(), 1);
    drop(store);
    web.publish(
        "Work",
        &[
            meeting("a", "Talk", day(3), 11, ""),
            meeting("c", "Lunch", day(5), 12, ""),
        ],
    );
    on(&server);

    prompted(&pc, WAKE);
    a_while();
    assert_eq!(prompts_with(&pc, WAKE), 1, "one message");
    let prompts = pc.prompts();
    let told = prompts.iter().find(|prompt| prompt.contains(WAKE)).unwrap();
    for line in ["Moved: Talk", "Cancelled: Review", "New: Lunch"] {
        assert!(told.contains(line), "{told}");
    }
}

#[test]
fn of_two_addresses_of_one_name_an_agent_reads_and_stops_the_one_it_follows() {
    let (_hub, pc, server) = machines();
    let (hers, its) = (Calendars::start(), Calendars::start());
    hers.publish("Work", &[meeting("a", "Hers", day(3), 9, "")]);
    its.publish("Work", &[meeting("a", "Of the server", day(3), 9, "")]);
    follow(&pc, &hers);
    follow(&server, &its);
    let (_, mcp) = bot(&pc, "ask", json!("all"));
    let allow = json!({"follow": "Work", "bot": "Ada"});
    eventually("the server knows her", || {
        server.user.call("follow.allow", allow.clone()).is_ok()
    });
    let read = mcp.call("follow", json!({"action": "read", "name": "Work"}));
    assert!(passed(&read).contains("Of the server"), "{}", read.text);
    passed(&mcp.call("follow", json!({"action": "stop", "name": "Work"})));
    assert!(who(&server).is_empty());
    // Its leave is there still.
    passed(&mcp.call("follow", json!({"action": "start", "name": "Work"})));
    assert_eq!(who(&server).len(), 1);
}

#[test]
fn what_changed_while_the_machine_of_a_follower_was_off_is_told_in_one_message() {
    let (_hub, pc, server) = machines();
    let web = Calendars::start();
    web.publish("Work", &[meeting("a", "Talk", day(3), 9, "")]);
    follow(&server, &web);
    bot(&pc, "ask", json!("all"));
    let allow = json!({"follow": "Work", "bot": "Ada"});
    eventually("the server knows her", || {
        server.user.call("follow.allow", allow.clone()).is_ok()
    });
    off(&pc);
    offline(&server, "pc");
    let mut events = vec![meeting("a", "Talk", day(3), 9, "")];
    for (uid, title) in [("b", "Review"), ("c", "Lunch"), ("d", "Dinner")] {
        events.push(meeting(uid, title, day(4), 9, ""));
        web.publish("Work", &events);
        assert_eq!(read(&server)["outcome"], "changed");
    }
    on(&pc);
    prompted(&pc, WAKE);
    a_while();
    assert_eq!(prompts_with(&pc, WAKE), 1, "one message");
    let prompts = pc.prompts();
    let told = prompts.iter().find(|prompt| prompt.contains(WAKE)).unwrap();
    for line in ["New: Review", "New: Lunch", "New: Dinner"] {
        assert!(told.contains(line), "{told}");
    }
    // It took it: what comes after is told alone.
    events.push(meeting("e", "Walk", day(5), 9, ""));
    web.publish("Work", &events);
    read(&server);
    prompted(&pc, "New: Walk");
    assert_eq!(prompts_with(&pc, "New: Lunch"), 1);
}

#[test]
fn a_follower_of_a_machine_that_left_follows_nothing_any_more() {
    let (_hub, pc, server) = machines();
    let web = Calendars::start();
    web.publish("Work", &[meeting("a", "Talk", day(3), 9, "")]);
    follow(&server, &web);
    bot(&pc, "ask", json!("all"));
    let allow = json!({"follow": "Work", "bot": "Ada"});
    eventually("the server knows her", || {
        server.user.call("follow.allow", allow.clone()).is_ok()
    });
    let removed = server.user.run(&["remote", "remove", "pc"]);
    assert!(removed.status.success(), "{removed:?}");
    web.publish("Work", &[meeting("a", "Talk", day(3), 14, "")]);
    assert_eq!(read(&server)["outcome"], "changed");
    eventually("it follows no more", || who(&server).is_empty());
}
