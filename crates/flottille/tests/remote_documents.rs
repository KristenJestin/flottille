//! The documents of the user's other machines (#2403, `docs/documents.md`, "Machines are one"):
//! the last copy of each is kept here, read while its machine is off, and a correction written
//! meanwhile waits for it, merged there as it is on one machine. A hub served in the test on
//! 127.0.0.1 and two daemons, each with its own temporary HOME and XDG folders and fake agents; a
//! machine "off" is its daemon stopped, one out of reach the hub's.

use crate::common::User;
use crate::common::mcp::{Mcp, server_of};
use crate::remote::{
    Held, Machine, TestHub, eventually, holding, killed_at, pc_and_server_on, signed,
};

use serde_json::{Value, json};

const WATCHED: std::time::Duration = std::time::Duration::from_secs(2);

const PLAN: &str = "# Plan\n\nWe build it on Monday.\n\nWe ship it on Friday.\n";

fn pc_and_server() -> (TestHub, Machine, Machine) {
    pc_of(User::with_fake_agent())
}

/// pc, the machine of `user`, and the server.
fn pc_of(user: User) -> (TestHub, Machine, Machine) {
    let server = holding(User::with_fake_agent());
    server.fake_script(json!({"turns": [{"when": "", "do": [{"say": "Ready."}]}]}));
    let (hub, pc, server) = pc_and_server_on(Machine::of(user), server);
    let folder = server.user.path("work/app");
    server.user.git_init(&folder);
    std::fs::write(folder.join("README.md"), "app\n").unwrap();
    server.user.git(&folder, &["add", "README.md"]);
    server
        .user
        .git(&folder, &["commit", "--quiet", "-m", "start"]);
    server
        .user
        .call("project.add", json!({"folder": folder, "name": "app"}))
        .unwrap();
    (hub, pc, server)
}

/// A session of the server's that handed `PLAN`: its MCP session, and the document's id.
fn handed(server: &Machine) -> (Mcp, String) {
    let opened = server.user.received_requests("session/new").len();
    server
        .user
        .call("agent.run", json!({"project": "app", "message": "Start."}))
        .unwrap();
    let (url, authorization) = server_of(&server.user, opened);
    let mcp = Mcp::initialize(&url, &authorization);
    let answer = mcp.call(
        "document",
        json!({"action": "hand", "title": "Plan", "kind": "plan", "text": PLAN}),
    );
    assert!(!answer.error, "{}", answer.text);
    let listed = server.user.call("document.list", json!({})).unwrap();
    let id = listed["documents"][0]["id"].as_str().unwrap().to_owned();
    (mcp, id)
}

fn change(mcp: &Mcp, id: &str, text: &str) {
    let answer = mcp.call(
        "document",
        json!({"action": "change", "document": id, "text": text, "changed": "The days"}),
    );
    assert!(!answer.error, "{}", answer.text);
}

/// What `machine` says the document reads as, from its own store or its copy.
fn text(machine: &Machine, id: &str) -> Option<String> {
    let shown = machine
        .user
        .call("document.show", json!({"document": id}))
        .ok()?;
    shown["text"].as_str().map(str::to_owned)
}

fn listed(machine: &Machine) -> Vec<Value> {
    machine.user.call("document.list", json!({})).unwrap()["documents"]
        .as_array()
        .unwrap()
        .clone()
}

fn off(machine: &Machine) {
    let stopped = machine.user.run(&["daemon", "stop"]);
    assert!(stopped.status.success(), "{}", machine.log());
}

/// What `flottille <args>` prints on `machine`, and whether it succeeded.
fn run(machine: &Machine, args: &[&str]) -> (bool, String) {
    let output = machine.user.run(args);
    let said = [output.stdout, output.stderr].concat();
    (output.status.success(), String::from_utf8(said).unwrap())
}

/// `text` as the user's correction from pc, of the version `since`, from a file.
fn correct(pc: &Machine, id: &str, text: &str, since: &str) -> (bool, String) {
    let file = pc.user.path("mine.md");
    std::fs::write(&file, text).unwrap();
    let file = file.to_str().unwrap();
    run(
        pc,
        &["document", "edit", id, "--file", file, "--since", since],
    )
}

#[test]
fn a_document_of_a_machine_that_is_off_is_read_from_its_last_copy() {
    let (_hub, pc, server) = pc_and_server();
    let (_mcp, id) = handed(&server);
    eventually("pc's copy", || text(&pc, &id).as_deref() == Some(PLAN));
    off(&server);
    pc.wait_for("server", "offline");

    let (ok, said) = run(&pc, &["document", "show", &id]);

    assert!(ok && said.contains("We ship it on Friday."), "{said}");
    assert!(said.contains("its last copy here"), "{said}");
    // Kept in pc's store: a restart keeps it.
    off(&pc);
    pc.user.status();
    assert_eq!(text(&pc, &id).as_deref(), Some(PLAN));
    // What is done to it is done there.
    let (ok, said) = run(&pc, &["document", "remove", &id]);
    assert!(!ok, "{said}");
    assert_eq!(listed(&pc).len(), 1);
}

#[test]
fn a_document_of_a_machine_that_is_off_is_corrected_and_merged() {
    let (mut hub, pc, server) = pc_and_server();
    let (mcp, id) = handed(&server);
    eventually("pc's copy", || text(&pc, &id).as_deref() == Some(PLAN));
    // Out of reach of each other: the agent goes on there while the user corrects it here.
    hub.stop();
    pc.wait_for("server", "offline");
    change(&mcp, &id, &PLAN.replace("on Monday", "on Sunday"));

    let mine = PLAN.replace("on Friday", "on Thursday");
    let (ok, said) = correct(&pc, &id, &mine, "1");
    assert!(
        ok && said.contains("Kept here until its machine is back"),
        "{said}"
    );
    // The copy reads as corrected meanwhile, and says a correction waits.
    assert_eq!(text(&pc, &id).as_deref(), Some(mine.as_str()));
    assert_eq!(listed(&pc)[0]["waiting"], 1);
    // The clients that watch pc learn it.
    let said = pc.user.watch(&["--after", "0"]).within(WATCHED);
    assert!(
        said.iter().any(|event| {
            let document = &event["data"]["document"];
            event["name"] == "document.changed"
                && document["machine"] == "server"
                && document["waiting"] == 1
        }),
        "{said:?}"
    );
    // Another one, written from what the first made.
    let more = mine.replace("# Plan", "# Our plan");
    let (ok, said) = correct(&pc, &id, &more, "1");
    assert!(ok, "{said}");
    assert_eq!(text(&pc, &id).as_deref(), Some(more.as_str()));
    assert_eq!(listed(&pc)[0]["waiting"], 2);

    hub.start_again();

    let both = "# Our plan\n\nWe build it on Sunday.\n\nWe ship it on Thursday.\n";
    eventually("the server's document is corrected", || {
        text(&server, &id).as_deref() == Some(both)
    });
    eventually("pc's copy follows", || {
        // Taken there, it reads as corrected until the new text is here.
        let now = text(&pc, &id).unwrap();
        assert!(now.contains("on Thursday"), "{now}");
        let listed = listed(&pc);
        text(&pc, &id).as_deref() == Some(both) && listed[0]["waiting"] == 0
    });
    let shown = server
        .user
        .call("document.show", json!({"document": id}))
        .unwrap();
    assert_eq!(shown["choices"], json!([]));
}

#[test]
fn the_last_copy_follows_the_document_and_goes_with_it() {
    let (_hub, pc, server) = pc_and_server();
    let (mcp, id) = handed(&server);
    eventually("pc's copy", || text(&pc, &id).as_deref() == Some(PLAN));

    let next = PLAN.replace("on Monday", "on Sunday");
    change(&mcp, &id, &next);
    eventually("the new version", || {
        text(&pc, &id).as_deref() == Some(next.as_str())
    });
    // Corrected from pc while it is linked: there, at once.
    let mine = next.replace("on Friday", "on Thursday");
    let (ok, said) = correct(&pc, &id, &mine, "2");
    assert!(ok, "{said}");
    assert_eq!(text(&server, &id).as_deref(), Some(mine.as_str()));
    // What it missed while it was off comes when it is back.
    off(&pc);
    server
        .user
        .call("document.remove", json!({"document": id}))
        .unwrap();
    pc.user.status();
    eventually("the copy goes", || listed(&pc).is_empty());
}

#[test]
fn the_documents_of_every_machine_are_listed() {
    let (_hub, pc, server) = pc_and_server();
    let (_mcp, id) = handed(&server);
    eventually("the server's document in pc's list", || {
        listed(&pc)
            .iter()
            .any(|document| document["id"] == id.as_str() && document["machine"] == "server")
    });
    let (ok, said) = run(&pc, &["document", "list"]);
    assert!(ok && said.contains("on server"), "{said}");
    // On its own machine it is no other's.
    assert!(listed(&server)[0]["machine"].is_null());
}

/// The text of the user's a dropped correction left in a file, as the notice on `pc` names it: the
/// document and that file.
fn left_in_a_file(pc: &Machine) -> String {
    let mut dropped = Vec::new();
    eventually("the notice of the dropped correction", || {
        let mut said = pc.user.watch(&["--after", "0"]).within(WATCHED);
        said.retain(|event| event["name"] == "remote.delivery_dropped");
        dropped = said;
        !dropped.is_empty()
    });
    let file = dropped[0]["data"]["file"]
        .as_str()
        .unwrap_or_default()
        .to_owned();
    let entries = pc.user.call("inbox.list", json!({})).unwrap()["entries"].clone();
    let entry = entries
        .as_array()
        .unwrap()
        .iter()
        .find(|entry| entry["kind"] == "dropped")
        .unwrap_or_else(|| panic!("no entry of a dropped correction: {entries:#}"))
        .clone();
    let said = entry["text"].as_str().unwrap();
    assert!(said.contains("\"Plan\""), "{said}");
    assert!(!file.is_empty() && said.contains(&file), "{said}");
    // Flottille's own data, as Markdown.
    assert!(
        file.contains("/flottille/") && file.ends_with(".md"),
        "{file}"
    );
    std::fs::read_to_string(file).unwrap()
}

#[test]
fn a_correction_of_a_document_removed_there_meanwhile_is_left_in_a_file() {
    let (mut hub, pc, server) = pc_and_server();
    let (_mcp, id) = handed(&server);
    eventually("pc's copy", || text(&pc, &id).as_deref() == Some(PLAN));
    hub.stop();
    pc.wait_for("server", "offline");
    server
        .user
        .call("document.remove", json!({"document": id}))
        .unwrap();
    let mine = PLAN.replace("on Friday", "on Thursday");
    let (ok, said) = correct(&pc, &id, &mine, "1");
    assert!(ok, "{said}");

    hub.start_again();

    assert_eq!(left_in_a_file(&pc), mine);
}

#[test]
fn a_correction_kept_thirty_days_is_left_in_a_file() {
    let (_hub, pc, server) = pc_of(User::with_fake_agent().with_env("FLOTTILLE_TEST_CLOCK", "1"));
    let (_mcp, id) = handed(&server);
    eventually("pc's copy", || text(&pc, &id).as_deref() == Some(PLAN));
    off(&server);
    pc.wait_for("server", "offline");
    let mine = PLAN.replace("on Friday", "on Thursday");
    let (ok, said) = correct(&pc, &id, &mine, "1");
    assert!(ok, "{said}");

    pc.user
        .call(
            "test.advance",
            json!({"ms": 30u64 * 24 * 3600 * 1000 + 60_000}),
        )
        .unwrap();

    assert_eq!(left_in_a_file(&pc), mine);
}

#[test]
fn the_documents_of_a_machine_that_left_are_no_longer_listed() {
    let (_hub, pc, server) = pc_and_server();
    let (_mcp, id) = handed(&server);
    eventually("pc's copy", || text(&pc, &id).as_deref() == Some(PLAN));
    let (ok, said) = run(&pc, &["remote", "remove", "server"]);
    assert!(ok, "{said}");

    eventually("the copy goes with its machine", || {
        listed(&pc).is_empty() && text(&pc, &id).is_none()
    });
}

#[test]
fn a_machine_that_leaves_the_hub_keeps_no_document_of_the_others() {
    let (_hub, pc, server) = pc_and_server();
    let (_mcp, id) = handed(&server);
    eventually("pc's copy", || text(&pc, &id).as_deref() == Some(PLAN));
    let (ok, said) = run(&server, &["remote", "remove", "pc"]);
    assert!(ok, "{said}");

    eventually("the copy goes", || {
        listed(&pc).is_empty() && text(&pc, &id).is_none()
    });
}

#[test]
fn each_correction_that_waited_is_a_version_of_its_own() {
    let (mut hub, pc, server) = pc_and_server();
    let (_mcp, id) = handed(&server);
    eventually("pc's copy", || text(&pc, &id).as_deref() == Some(PLAN));
    hub.stop();
    pc.wait_for("server", "offline");
    // As a client that does not ask it writes them.
    let first = PLAN.replace("on Friday", "on Thursday");
    let second = first.replace("on Thursday", "on Saturday");
    for (number, from, text) in [("1", PLAN, &first), ("2", &first, &second)] {
        let params = json!({"document": id, "from": from, "text": text});
        let answer = pc.raw(&signed(
            &pc.device(),
            number,
            "server",
            "document.edit",
            params,
        ));
        assert!(answer["result"]["waits"].is_string(), "{answer}");
    }

    hub.start_again();

    eventually("both are there", || {
        text(&server, &id).as_deref() == Some(second.as_str())
    });
    let of_the_first = server
        .user
        .call("document.show", json!({"document": id, "version": 2}))
        .unwrap();
    assert_eq!(of_the_first["text"], first.as_str());
}

#[test]
fn a_choice_made_while_its_machine_is_off_waits_for_it() {
    let (mut hub, pc, server) = pc_and_server();
    let (mcp, id) = handed(&server);
    // Both wrote both lines: two passages to choose.
    let mine = "# Plan\n\nWe build it on Tuesday.\n\nWe ship it on Thursday.\n";
    server
        .user
        .call("document.edit", json!({"document": id, "text": mine}))
        .unwrap();
    change(
        &mcp,
        &id,
        "# Plan\n\nWe build it on Sunday.\n\nWe ship it on Saturday.\n",
    );
    eventually("pc's copy with what is left to choose", || {
        listed(&pc)
            .first()
            .is_some_and(|document| document["choices"] == 2)
    });
    let shown = pc
        .user
        .call("document.show", json!({"document": id}))
        .unwrap();
    let numbers: Vec<String> = shown["choices"]
        .as_array()
        .unwrap()
        .iter()
        .map(|choice| choice["id"].to_string())
        .collect();
    hub.stop();
    pc.wait_for("server", "offline");

    for (way, number) in [("--take", &numbers[0]), ("--keep", &numbers[1])] {
        let (ok, said) = run(&pc, &["document", "edit", &id, way, number]);
        assert!(
            ok && said.contains("Kept here until its machine is back"),
            "{said}"
        );
    }

    // The copy reads as chosen meanwhile.
    let chosen = "# Plan\n\nWe build it on Sunday.\n\nWe ship it on Thursday.\n";
    assert_eq!(text(&pc, &id).as_deref(), Some(chosen));
    let listing = listed(&pc);
    assert_eq!(
        (&listing[0]["choices"], &listing[0]["waiting"]),
        (&json!(0), &json!(2))
    );
    // One it does not have is refused at once.
    let (ok, said) = run(&pc, &["document", "edit", &id, "--keep", "77"]);
    assert!(!ok && said.contains("nothing to choose as 77"), "{said}");

    hub.start_again();

    eventually("it is chosen there", || {
        let listing = listed(&server);
        listing[0]["choices"] == 0 && text(&server, &id).as_deref() == Some(chosen)
    });
    eventually("nothing waits any more", || {
        listed(&pc)[0]["waiting"] == 0 && text(&pc, &id).as_deref() == Some(chosen)
    });
}

#[test]
fn a_version_restored_while_its_machine_is_off_waits_for_it() {
    let (mut hub, pc, server) = pc_and_server();
    let (mcp, id) = handed(&server);
    let next = PLAN.replace("on Monday", "on Sunday");
    change(&mcp, &id, &next);
    eventually("pc's copy", || {
        text(&pc, &id).as_deref() == Some(next.as_str())
    });
    hub.stop();
    pc.wait_for("server", "offline");

    let (ok, said) = run(&pc, &["document", "restore", &id, "1"]);
    assert!(
        ok && said.contains("Kept here until its machine is back"),
        "{said}"
    );
    // The older version is on its machine alone: the copy says that it waits.
    assert_eq!(text(&pc, &id).as_deref(), Some(next.as_str()));
    assert_eq!(listed(&pc)[0]["waiting"], 1);

    hub.start_again();

    eventually("it is restored there, then here", || {
        text(&server, &id).as_deref() == Some(PLAN)
            && text(&pc, &id).as_deref() == Some(PLAN)
            && listed(&pc)[0]["waiting"] == 0
    });
}

/// Nothing waits on pc any more, and it said that nothing was dropped.
fn all_taken(pc: &Machine) {
    eventually("nothing waits any more", || listed(pc)[0]["waiting"] == 0);
    let said = pc.user.watch(&["--after", "0"]).within(WATCHED);
    assert!(
        !said
            .iter()
            .any(|event| event["name"] == "remote.delivery_dropped"),
        "{said:?}"
    );
}

#[test]
fn a_correction_sent_again_after_a_restart_changes_nothing_written_since() {
    let (mut hub, pc, server) = pc_and_server();
    let (_mcp, id) = handed(&server);
    eventually("pc's copy", || text(&pc, &id).as_deref() == Some(PLAN));
    hub.stop();
    pc.wait_for("server", "offline");
    let mine = PLAN.replace("on Friday", "on Thursday");
    let (ok, said) = correct(&pc, &id, &mine, "1");
    assert!(ok, "{said}");
    Held::Done.hold(&server);
    hub.start_again();
    killed_at(Held::Done, &mut hub, &pc, &server);
    assert_eq!(text(&server, &id).as_deref(), Some(mine.as_str()));
    // Written there since, in the same passage.
    let since = PLAN.replace("on Friday", "on Saturday");
    server
        .user
        .call("document.edit", json!({"document": id, "text": since}))
        .unwrap();

    hub.start_again();

    all_taken(&pc);
    assert_eq!(text(&server, &id).as_deref(), Some(since.as_str()));
    eventually("pc's copy follows", || {
        text(&pc, &id).as_deref() == Some(since.as_str())
    });
}

#[test]
fn a_correction_that_changed_nothing_sent_again_after_a_restart_changes_nothing() {
    let (mut hub, pc, server) = pc_and_server();
    let (_mcp, id) = handed(&server);
    eventually("pc's copy", || text(&pc, &id).as_deref() == Some(PLAN));
    hub.stop();
    pc.wait_for("server", "offline");
    let mine = PLAN.replace("on Friday", "on Thursday");
    // The same correction was made there meanwhile.
    server
        .user
        .call("document.edit", json!({"document": id, "text": mine}))
        .unwrap();
    let (ok, said) = correct(&pc, &id, &mine, "1");
    assert!(ok, "{said}");
    Held::Answer.hold(&server);
    hub.start_again();
    killed_at(Held::Answer, &mut hub, &pc, &server);
    let since = PLAN.replace("on Friday", "on Saturday");
    server
        .user
        .call("document.edit", json!({"document": id, "text": since}))
        .unwrap();

    hub.start_again();

    all_taken(&pc);
    assert_eq!(text(&server, &id).as_deref(), Some(since.as_str()));
}

#[test]
fn a_choice_sent_again_after_a_restart_is_not_said_dropped() {
    let (mut hub, pc, server) = pc_and_server();
    let (mcp, id) = handed(&server);
    let mine = "# Plan\n\nWe build it on Tuesday.\n\nWe ship it on Thursday.\n";
    server
        .user
        .call("document.edit", json!({"document": id, "text": mine}))
        .unwrap();
    change(
        &mcp,
        &id,
        "# Plan\n\nWe build it on Sunday.\n\nWe ship it on Saturday.\n",
    );
    eventually("pc's copy with what is left to choose", || {
        listed(&pc)
            .first()
            .is_some_and(|document| document["choices"] == 2)
    });
    let shown = pc
        .user
        .call("document.show", json!({"document": id}))
        .unwrap();
    let number = |at: usize| shown["choices"][at]["id"].to_string();
    hub.stop();
    pc.wait_for("server", "offline");
    for (way, number) in [("--keep", number(1)), ("--take", number(0))] {
        let (ok, said) = run(&pc, &["document", "edit", &id, way, &number]);
        assert!(ok, "{said}");
    }
    Held::Done.hold(&server);
    hub.start_again();
    // The first alone is served: the second is sent once the first is answered.
    killed_at(Held::Done, &mut hub, &pc, &server);
    assert_eq!(listed(&server)[0]["choices"], 1);

    hub.start_again();

    all_taken(&pc);
    let chosen = "# Plan\n\nWe build it on Sunday.\n\nWe ship it on Thursday.\n";
    assert_eq!(text(&server, &id).as_deref(), Some(chosen));
    assert_eq!(listed(&server)[0]["choices"], 0);
}

#[test]
fn a_version_restored_sent_again_after_a_restart_is_not_said_dropped() {
    let (mut hub, pc, server) = pc_and_server();
    let (mcp, id) = handed(&server);
    let next = PLAN.replace("on Monday", "on Sunday");
    change(&mcp, &id, &next);
    eventually("pc's copy", || {
        text(&pc, &id).as_deref() == Some(next.as_str())
    });
    hub.stop();
    pc.wait_for("server", "offline");
    let (ok, said) = run(&pc, &["document", "restore", &id, "1"]);
    assert!(ok, "{said}");
    Held::Answer.hold(&server);
    hub.start_again();
    killed_at(Held::Answer, &mut hub, &pc, &server);
    assert_eq!(text(&server, &id).as_deref(), Some(PLAN));

    hub.start_again();

    all_taken(&pc);
    assert_eq!(text(&server, &id).as_deref(), Some(PLAN));
}

#[test]
fn a_refusal_sent_again_after_a_restart_is_said_with_its_words() {
    let (mut hub, pc, server) = pc_and_server();
    let (_mcp, id) = handed(&server);
    eventually("pc's copy", || text(&pc, &id).as_deref() == Some(PLAN));
    hub.stop();
    pc.wait_for("server", "offline");
    let params = json!({"document": id, "version": 1});
    let kept = signed(&pc.device(), "1", "server", "document.restore", params);
    assert!(pc.raw(&kept)["result"]["waits"].is_string());
    Held::Answer.hold(&server);
    hub.start_again();
    killed_at(Held::Answer, &mut hub, &pc, &server);
    // Why it was refused is no longer so: served again, it would go over this.
    let since = PLAN.replace("on Friday", "on Saturday");
    server
        .user
        .call("document.edit", json!({"document": id, "text": since}))
        .unwrap();

    hub.start_again();

    let mut refused = String::new();
    eventually("pc says it was refused", || {
        let said = pc.user.watch(&["--after", "0"]).within(WATCHED);
        let dropped = said
            .iter()
            .find(|event| event["name"] == "remote.delivery_dropped");
        refused = dropped.map_or_else(String::new, |event| event["data"]["refused"].to_string());
        dropped.is_some()
    });
    assert!(
        refused.contains("the document says what version 1 says already"),
        "{refused}"
    );
    assert_eq!(text(&server, &id).as_deref(), Some(since.as_str()));
}

#[test]
fn a_correction_sent_again_while_it_is_served_is_answered_later() {
    let (mut hub, pc, server) = pc_and_server();
    let (_mcp, id) = handed(&server);
    eventually("pc's copy", || text(&pc, &id).as_deref() == Some(PLAN));
    hub.stop();
    pc.wait_for("server", "offline");
    let mine = PLAN.replace("on Friday", "on Thursday");
    let (ok, said) = correct(&pc, &id, &mine, "1");
    assert!(ok, "{said}");
    Held::Done.hold(&server);
    hub.start_again();
    Held::Done.reached(&server);
    // Its link is made again while the server still serves the first.
    hub.stop();
    pc.wait_for("server", "offline");

    hub.start_again();

    eventually("the server says later", || {
        pc.log().contains("the message is being served")
    });
    assert_eq!(listed(&pc)[0]["waiting"], 1);
    Held::Done.release(&server);
    // At once on a new link, not in half a minute.
    hub.stop();
    pc.wait_for("server", "offline");
    hub.start_again();
    all_taken(&pc);
    assert_eq!(text(&server, &id).as_deref(), Some(mine.as_str()));
}
