//! The documents of the user's other machines (#2403, `docs/documents.md`, "Machines are one"):
//! the last copy of each is kept here, read while its machine is off, and a correction written
//! meanwhile waits for it, merged there as it is on one machine. A hub served in the test on
//! 127.0.0.1 and two daemons, each with its own temporary HOME and XDG folders and fake agents; a
//! machine "off" is its daemon stopped, one out of reach the hub's.

use crate::common::User;
use crate::common::mcp::{Mcp, server_of};
use crate::remote::{
    self, Held, Machine, TestHub, eventually, holding, killed_at, pair, set_up, signed,
};

use flottille_link::{Message, PublicKey, Role, Traffic};
use serde_json::{Value, json};

const WATCHED: std::time::Duration = std::time::Duration::from_secs(2);

const PLAN: &str = "# Plan\n\nWe build it on Monday.\n\nWe ship it on Friday.\n";

fn pc_and_server() -> (TestHub, Machine, Machine) {
    pc_of(User::with_fake_agent())
}

/// pc, the machine of `user`, and the server.
fn pc_of(user: User) -> (TestHub, Machine, Machine) {
    linked(user, "runner")
}

/// pc, the machine of `user`, and the server, paired as `role`.
fn linked(user: User, role: &str) -> (TestHub, Machine, Machine) {
    linked_to(user, User::with_fake_agent(), role)
}

/// [`linked`], the server being the machine of `server`.
fn linked_to(user: User, server: User, role: &str) -> (TestHub, Machine, Machine) {
    let server = holding(server);
    server.fake_script(json!({"turns": [{"when": "", "do": [{"say": "Ready."}]}]}));
    let (hub, pc, server) = (TestHub::new(), Machine::of(user), Machine::of(server));
    set_up(&hub, &pc);
    pair(&hub, &server, "server", role);
    pc.wait_for("server", "online");
    server.wait_for("pc", "online");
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
fn a_document_of_another_machine_says_that_its_session_is_closed() {
    let (_hub, pc, server) = pc_and_server();
    let (_mcp, id) = handed(&server);
    let said = |key: &str| {
        let listed = listed(&pc);
        let found = listed.into_iter().find(|one| one["id"] == id.as_str());
        found.map_or(Value::Null, |one| one[key].clone())
    };
    eventually("its session listed", || said("closed") == false);
    assert_eq!(said("line"), "We build it on Monday.");

    let there = server.user.call("document.list", json!({})).unwrap();
    let agent = there["documents"][0]["agent"].clone();
    server
        .user
        .call("agent.stop", json!({"agent": agent}))
        .unwrap();

    eventually("its end", || said("closed") == true);
    off(&server);
    pc.wait_for("server", "offline");
    assert_eq!(said("closed"), true);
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

/// The hub's host makes the machine `name` a `role`, its link staying up.
fn made(hub: &TestHub, name: &str, role: Role) {
    hub.with_hub(|hub| hub.change_role(name, role).unwrap());
}

#[test]
fn the_documents_of_a_machine_known_as_a_runner_after_its_link_are_copied() {
    let user = User::with_fake_agent();
    // pc cannot read its member list as the link is made.
    let unread = user.path("unread-list");
    std::fs::write(&unread, "").unwrap();
    let user = user.with_env("FLOTTILLE_TEST_UNREAD_LIST_FILE", unread.to_str().unwrap());
    let (hub, pc, server) = pc_of(user);
    let reached = unread.with_extension("reached");
    eventually("the list is looked at", || reached.exists());
    let (_mcp, id) = handed(&server);
    assert!(listed(&pc).is_empty());

    // It can again, and another list comes on the same link.
    std::fs::remove_file(&unread).unwrap();
    made(&hub, "pc", Role::Controller);

    eventually("pc's copy", || text(&pc, &id).as_deref() == Some(PLAN));
}

#[test]
fn a_machine_made_a_runner_while_linked_has_its_documents_copied() {
    let (hub, pc, server) = linked(User::with_fake_agent(), "viewer");
    let (_mcp, id) = handed(&server);
    assert!(listed(&pc).is_empty());

    made(&hub, "server", Role::Runner);

    eventually("pc's copy", || text(&pc, &id).as_deref() == Some(PLAN));
    off(&server);
    pc.wait_for("server", "offline");
    assert_eq!(text(&pc, &id).as_deref(), Some(PLAN));
}

#[test]
fn a_machine_made_a_runner_again_while_linked_has_its_documents_copied_again() {
    let (hub, pc, server) = pc_and_server();
    let (_mcp, id) = handed(&server);
    eventually("pc's copy", || text(&pc, &id).as_deref() == Some(PLAN));
    made(&hub, "server", Role::Viewer);
    eventually("the copy goes with the role", || listed(&pc).is_empty());

    made(&hub, "server", Role::Runner);

    eventually("pc's copy again", || {
        text(&pc, &id).as_deref() == Some(PLAN)
    });
}

#[test]
fn two_changes_of_a_document_close_together_are_copied_in_order() {
    let user = User::with_fake_agent();
    let held = user.path("held-copy");
    std::fs::write(&held, "").unwrap();
    let user = user.with_env("FLOTTILLE_TEST_HELD_COPY_FILE", held.to_str().unwrap());
    let (_hub, pc, server) = pc_of(user);
    // How many times pc said that its copy changed.
    let said = |within| {
        let events = pc.user.watch(&["--after", "0"]).within(within);
        let copies = events.iter().filter(|event| {
            event["name"] == "document.changed" && event["data"]["document"]["machine"] == "server"
        });
        copies.count()
    };
    // pc is slow to keep the first version, and the next one comes meanwhile.
    let (mcp, id) = handed(&server);
    let reached = held.with_extension("reached");
    eventually("the first version is being kept", || reached.exists());
    let next = PLAN.replace("on Monday", "on Sunday");
    change(&mcp, &id, &next);
    assert_eq!(said(WATCHED), 0, "the next one waits for the first");

    std::fs::remove_file(&held).unwrap();

    eventually("both are kept", || said(WATCHED) == 2);
    assert_eq!(text(&pc, &id).as_deref(), Some(next.as_str()));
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

/// The correction `text`, written from `from`, as the window sends it while the server is off: the
/// `number`th of the test.
fn wrote(pc: &Machine, id: &str, number: usize, from: &str, text: &str) {
    let answer = pc.raw(&signed(
        &pc.device(),
        &number.to_string(),
        "server",
        "document.edit",
        json!({"document": id, "from": from, "text": text}),
    ));
    assert!(answer["result"]["waits"].is_string(), "{answer}");
}

/// The versions of the document on `machine`, its own: who wrote each, and what it says.
fn versions(machine: &Machine, id: &str) -> Vec<(String, String)> {
    let call = |method: &str, params: Value| machine.user.call(method, params).unwrap();
    let history = call("document.history", json!({"document": id}));
    let versions = history["versions"].as_array().unwrap();
    versions
        .iter()
        .map(|version| {
            let asked = json!({"document": id, "version": version["number"]});
            let text = call("document.show", asked)["text"].clone();
            (
                version["by"].as_str().unwrap().to_owned(),
                text.as_str().unwrap().to_owned(),
            )
        })
        .collect()
}

fn version(by: &str, text: &str) -> (String, String) {
    (by.to_owned(), text.to_owned())
}

#[test]
fn two_corrections_written_from_the_same_text_are_a_version_each() {
    let (mut hub, pc, server) = pc_and_server();
    let (_mcp, id) = handed(&server);
    eventually("pc's copy", || text(&pc, &id).as_deref() == Some(PLAN));
    hub.stop();
    pc.wait_for("server", "offline");
    // Two clients, neither of which read what the other wrote.
    let first = PLAN.replace("on Friday", "on Thursday");
    wrote(&pc, &id, 1, PLAN, &first);
    wrote(&pc, &id, 2, PLAN, &PLAN.replace("on Monday", "on Sunday"));
    assert_eq!(listed(&pc)[0]["waiting"], 2);

    hub.start_again();

    all_taken(&pc);
    let both = first.replace("on Monday", "on Sunday");
    assert_eq!(
        versions(&server, &id),
        [
            version("agent", PLAN),
            version("user", &first),
            version("user", &both)
        ]
    );
}

#[test]
fn an_hour_of_corrections_for_a_machine_that_is_off_is_one_version_there() {
    let (mut hub, pc, server) = pc_and_server();
    let (mcp, id) = handed(&server);
    eventually("pc's copy", || text(&pc, &id).as_deref() == Some(PLAN));
    hub.stop();
    pc.wait_for("server", "offline");
    let next = PLAN.replace("on Monday", "on Sunday");
    change(&mcp, &id, &next);

    // One at each pause, each written from the one before: more than may wait for a machine.
    let mut last = PLAN.to_owned();
    for number in 1..=120 {
        let now = PLAN.replace("on Friday", &format!("on Friday, draft {number}"));
        wrote(&pc, &id, number, &last, &now);
        last = now;
    }
    assert_eq!(text(&pc, &id).as_deref(), Some(last.as_str()));
    assert_eq!(listed(&pc)[0]["waiting"], 1);

    hub.start_again();

    all_taken(&pc);
    let both = last.replace("on Monday", "on Sunday");
    assert_eq!(
        versions(&server, &id),
        [
            version("agent", PLAN),
            version("agent", &next),
            version("user", &both)
        ]
    );
}

#[test]
fn a_choice_between_two_corrections_keeps_its_order() {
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
    let choice = shown["choices"][0]["id"].to_string();
    hub.stop();
    pc.wait_for("server", "offline");

    let first = mine.replace("# Plan", "# Our plan");
    wrote(&pc, &id, 1, mine, &first);
    let (ok, said) = run(&pc, &["document", "edit", &id, "--take", &choice]);
    assert!(ok, "{said}");
    let chosen = first.replace("on Tuesday", "on Sunday");
    assert_eq!(text(&pc, &id).as_deref(), Some(chosen.as_str()));
    let second = chosen.replace("# Our plan", "# Our own plan");
    wrote(&pc, &id, 2, &chosen, &second);
    let third = second.replace("# Our own plan", "# Our very own plan");
    wrote(&pc, &id, 3, &second, &third);
    assert_eq!(listed(&pc)[0]["waiting"], 3);

    hub.start_again();

    all_taken(&pc);
    // After the three written before the server was off.
    assert_eq!(
        versions(&server, &id)[3..],
        [
            version("user", &first),
            version("user", &chosen),
            version("user", &third)
        ]
    );
}

#[test]
fn a_correction_on_its_way_is_not_replaced() {
    let (mut hub, pc, server) = pc_and_server();
    let (_mcp, id) = handed(&server);
    eventually("pc's copy", || text(&pc, &id).as_deref() == Some(PLAN));
    hub.stop();
    pc.wait_for("server", "offline");
    let first = PLAN.replace("on Friday", "on Thursday");
    wrote(&pc, &id, 1, PLAN, &first);
    Held::Done.hold(&server);
    hub.start_again();
    Held::Done.reached(&server);
    // Cut before its answer: pc does not know whether it is there.
    hub.stop();
    pc.wait_for("server", "offline");

    let second = first.replace("on Thursday", "on Saturday");
    wrote(&pc, &id, 2, &first, &second);
    let third = second.replace("on Monday", "on Sunday");
    wrote(&pc, &id, 3, &second, &third);
    assert_eq!(listed(&pc)[0]["waiting"], 2);
    Held::Done.release(&server);
    hub.start_again();

    all_taken(&pc);
    assert_eq!(
        versions(&server, &id),
        [
            version("agent", PLAN),
            version("user", &first),
            version("user", &third)
        ]
    );
}

#[test]
fn corrections_of_a_daemon_killed_between_two_are_one_version_and_none_is_lost() {
    let (mut hub, pc, server) = pc_and_server();
    let (_mcp, id) = handed(&server);
    eventually("pc's copy", || text(&pc, &id).as_deref() == Some(PLAN));
    hub.stop();
    pc.wait_for("server", "offline");
    let first = PLAN.replace("on Friday", "on Thursday");
    wrote(&pc, &id, 1, PLAN, &first);
    // Made there, its answer lost: it is sent again, and is never what a later one replaces.
    Held::Done.hold(&server);
    hub.start_again();
    killed_at(Held::Done, &mut hub, &pc, &server);
    let second = first.replace("on Thursday", "on Saturday");
    wrote(&pc, &id, 2, &first, &second);

    let pid = pc.user.status()["pid"].as_u64().unwrap();
    // SAFETY: kill has no memory precondition; the process is the daemon this test started.
    unsafe { libc::kill(pid as i32, libc::SIGKILL) };
    eventually("pc's daemon started again", || {
        let started = pc.user.run(&["status", "--json"]);
        started.status.success() && pc.user.status()["pid"] != pid
    });
    pc.wait_for("server", "offline");
    assert_eq!(text(&pc, &id).as_deref(), Some(second.as_str()));
    let third = second.replace("on Monday", "on Sunday");
    wrote(&pc, &id, 3, &second, &third);
    assert_eq!(listed(&pc)[0]["waiting"], 2);

    hub.start_again();

    all_taken(&pc);
    assert_eq!(
        versions(&server, &id),
        [
            version("agent", PLAN),
            version("user", &first),
            version("user", &third)
        ]
    );
}

#[test]
fn a_correction_that_drops_most_of_the_one_that_waits_is_a_version_of_its_own() {
    let (mut hub, pc, server) = pc_and_server();
    let (_mcp, id) = handed(&server);
    eventually("pc's copy", || text(&pc, &id).as_deref() == Some(PLAN));
    hub.stop();
    pc.wait_for("server", "offline");
    let first = PLAN.replace("on Friday", "on Thursday");
    wrote(&pc, &id, 1, PLAN, &first);
    let short = "# Plan\n";
    wrote(&pc, &id, 2, &first, short);
    assert_eq!(listed(&pc)[0]["waiting"], 2);

    hub.start_again();

    all_taken(&pc);
    assert_eq!(
        versions(&server, &id),
        [
            version("agent", PLAN),
            version("user", &first),
            version("user", short)
        ]
    );
}

#[test]
fn corrections_dropped_together_leave_the_last_words_in_a_file() {
    let (mut hub, pc, server) = pc_and_server();
    let (_mcp, id) = handed(&server);
    eventually("pc's copy", || text(&pc, &id).as_deref() == Some(PLAN));
    hub.stop();
    pc.wait_for("server", "offline");
    server
        .user
        .call("document.remove", json!({"document": id}))
        .unwrap();
    let first = PLAN.replace("on Friday", "on Thursday");
    wrote(&pc, &id, 1, PLAN, &first);
    let last = first.replace("on Monday", "on Sunday");
    wrote(&pc, &id, 2, &first, &last);

    hub.start_again();

    assert_eq!(left_in_a_file(&pc), last);
    let corrections = pc.user.path("data/flottille/corrections");
    assert_eq!(std::fs::read_dir(corrections).unwrap().count(), 1);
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

/// What a device of the user's that is no machine of theirs (a phone) is answered on its own link
/// to `machine`, for each of `lines` in turn; `laptop` holds its keys, its own daemon stopped.
fn on_its_own_link(laptop: &Machine, machine: &Machine, name: &str, lines: &[&str]) -> Vec<Value> {
    let key: PublicKey = serde_json::from_value(machine.remote()["this"]["key"].clone()).unwrap();
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    runtime.block_on(async {
        let endpoint = remote::endpoint_of(&laptop.folder()).await;
        let link = remote::dial(&endpoint, key, Traffic::Client, name)
            .await
            .unwrap();
        let mut said = Vec::new();
        for line in lines {
            let request = Message::Client(serde_json::from_str(line).unwrap());
            let mut answers = link.ask(&request).await.unwrap();
            said.push(answers.next().await.unwrap().unwrap());
        }
        endpoint.close().await;
        said
    })
}

#[test]
fn a_correction_sent_again_after_its_answer_was_lost_is_made_once() {
    let (_hub, pc, server) = pc_and_server();
    let (_mcp, id) = handed(&server);
    let mine = PLAN.replace("on Friday", "on Thursday");
    let params = json!({"document": id, "from": PLAN, "text": mine});
    let line = signed(&pc.device(), "1", "server", "document.edit", params);
    assert_eq!(pc.raw(&line)["result"]["changed"], true);
    // Written over since, from another client.
    let newer = PLAN.replace("on Friday", "on Saturday");
    let write = json!({"document": id, "text": newer});
    server.user.call("document.edit", write).unwrap();

    let again = pc.raw(&line);
    assert!(again["error"].is_null(), "{again}");
    assert_eq!(text(&server, &id).as_deref(), Some(newer.as_str()));

    // The daemon that took it started again since: it knows it still.
    off(&server);
    server.user.status();
    pc.wait_for("server", "online");
    let again = pc.raw(&line);
    assert!(again["error"].is_null(), "{again}");
    assert_eq!(text(&server, &id).as_deref(), Some(newer.as_str()));
    let shown = json!({"document": id});
    let shown = server.user.call("document.show", shown).unwrap();
    assert_eq!(shown["choices"], json!([]));

    // Removed since: it was made, and is not said lost.
    let gone = json!({"document": id});
    server.user.call("document.remove", gone).unwrap();
    assert!(pc.raw(&line)["error"].is_null());
}

#[test]
fn a_version_put_back_or_a_choice_sent_again_is_made_once() {
    let (_hub, pc, server) = pc_and_server();
    let (mcp, id) = handed(&server);
    let mine = json!({"document": id, "text": PLAN.replace("on Friday", "on Thursday")});
    server.user.call("document.edit", mine).unwrap();
    change(&mcp, &id, &PLAN.replace("on Friday", "on Sunday"));
    let shown = || {
        let asked = json!({"document": id});
        server.user.call("document.show", asked).unwrap()
    };
    let choice = shown()["choices"][0]["id"].clone();
    let line = |number: &str, method: &str, params: Value| {
        signed(&pc.device(), number, "server", method, params)
    };
    let params = json!({"document": id, "choice": choice, "take": false});
    let kept = line("1", "document.choose", params);
    let params = json!({"document": id, "version": 1});
    let restored = line("2", "document.restore", params);
    for sent in [&kept, &restored] {
        assert!(pc.raw(sent)["error"].is_null());
        let made = shown();
        let again = pc.raw(sent);
        assert!(again["error"].is_null(), "{again}");
        assert_eq!(shown()["document"], made["document"]);
    }
}

#[test]
fn what_a_phone_writes_for_a_machine_that_is_off_waits_on_another_and_is_made_once() {
    let (_hub, pc, server, phone) = with_a_phone();
    let (_mcp, id) = handed(&server);
    eventually("pc's copy", || text(&pc, &id).as_deref() == Some(PLAN));
    off(&server);
    pc.wait_for("server", "offline");
    let mine = PLAN.replace("on Friday", "on Thursday");
    let params = json!({"document": id, "from": PLAN, "text": mine});
    let line = signed(&phone.device(), "1", "server", "document.edit", params);
    // What is no writing of theirs, and what no member signed, is for no other machine.
    let read = json!({"document": id});
    let read = signed(&phone.device(), "2", "server", "document.show", read);
    let forged = line.replace("on Thursday", "on Sunday");

    // Sent twice, its answer lost.
    let said = on_its_own_link(&phone, &pc, "pc", &[&line, &line, &read, &forged]);
    for waits in &said[..2] {
        let why = waits["result"]["waits"].as_str().unwrap_or_default();
        assert!(why.contains("server is offline"), "{waits}");
    }
    for refused in &said[2..] {
        assert!(refused["error"].is_object(), "{refused}");
    }
    assert_eq!(text(&pc, &id).as_deref(), Some(mine.as_str()));
    assert_eq!(listed(&pc)[0]["waiting"], 1);

    server.user.status();
    eventually("the correction is there", || {
        text(&server, &id).as_deref() == Some(mine.as_str())
    });
    // The phone brings it too, once it reaches that machine: it is made already.
    let newer = json!({"document": id, "text": PLAN.replace("on Friday", "on Saturday")});
    server.user.call("document.edit", newer).unwrap();
    let said = on_its_own_link(&phone, &server, "server", &[&line]);
    assert!(said[0]["error"].is_null(), "{said:?}");
    assert!(text(&server, &id).unwrap().contains("on Saturday"));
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

#[test]
fn what_is_written_as_its_machine_comes_back_goes_after_what_waits() {
    let (mut hub, pc, server) = pc_and_server();
    let (_mcp, id) = handed(&server);
    eventually("pc's copy", || text(&pc, &id).as_deref() == Some(PLAN));
    hub.stop();
    pc.wait_for("server", "offline");
    // Each written from the one before, all in the same passage.
    let made = |count: usize| PLAN.replace("on Friday", &format!("on Friday{}", "!".repeat(count)));
    let write = |count: usize| {
        // The first ones each a version of its own: not one that the next takes the place of.
        let params = json!({"document": id, "from": made(count - 1), "text": made(count),
            "apart": count <= 20});
        let number = count.to_string();
        pc.raw(&signed(
            &pc.device(),
            &number,
            "server",
            "document.edit",
            params,
        ))
    };
    for count in 1..=20 {
        let answer = write(count);
        assert!(answer["result"]["waits"].is_string(), "{answer}");
    }

    hub.start_again();

    // Written without a pause while they are being taken.
    let mut count = 20;
    let mut there = 0;
    while there < 5 {
        count += 1;
        assert!(count < 300, "its machine never took it itself");
        let answer = write(count);
        assert!(answer["error"].is_null(), "{answer}");
        there += usize::from(answer["result"]["waits"].is_null());
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    let last = made(count);
    eventually("all of it is there, in its order", || {
        text(&server, &id).as_deref() == Some(last.as_str())
    });
    let shown = server
        .user
        .call("document.show", json!({"document": id}))
        .unwrap();
    assert_eq!(shown["choices"], json!([]), "none of it against another");
}

#[test]
fn a_correction_just_made_there_is_in_the_copy_before_its_text_is_back() {
    let user = User::with_fake_agent();
    let held = user.path("held-copy");
    let user = user.with_env("FLOTTILLE_TEST_HELD_COPY_FILE", held.to_str().unwrap());
    let (mut hub, pc, server) = pc_of(user);
    let (_mcp, id) = handed(&server);
    eventually("pc's copy", || text(&pc, &id).as_deref() == Some(PLAN));
    std::fs::write(&held, "").unwrap();
    let mine = PLAN.replace("on Friday", "on Thursday");
    let params = json!({"document": id, "from": PLAN, "text": mine});

    let line = signed(&pc.device(), "1", "server", "document.edit", params);

    let answer = pc.raw(&line);

    assert!(answer["result"]["waits"].is_null(), "{answer}");
    assert_eq!(text(&pc, &id).as_deref(), Some(mine.as_str()));
    let on_its_way = |document: &Value| (document["waiting"].clone(), document["taken"].clone());
    assert_eq!(on_its_way(&listed(&pc)[0]), (json!(1), json!(1)));
    // By the number of its request too, which a phone looks for.
    let request: flottille_link::Request = serde_json::from_str(&line).unwrap();
    let number: String = (request.signed.nonce.0.iter())
        .map(|byte| format!("{byte:02x}"))
        .collect();
    let shown = pc.user.call("document.show", json!({"document": id}));
    assert_eq!(shown.unwrap()["holds"], json!([number]));
    // The machine goes off before its text came: the copy still says it.
    hub.stop();
    pc.wait_for("server", "offline");
    assert_eq!(text(&pc, &id).as_deref(), Some(mine.as_str()));

    std::fs::remove_file(&held).unwrap();
    hub.start_again();

    all_taken(&pc);
    assert_eq!(text(&pc, &id).as_deref(), Some(mine.as_str()));
}

#[test]
fn a_correction_sent_again_is_not_gathered_with_the_next() {
    let (mut hub, pc, server) = pc_and_server();
    let (_mcp, id) = handed(&server);
    eventually("pc's copy", || text(&pc, &id).as_deref() == Some(PLAN));
    // Made there, its answer lost: its client does not know it.
    let first = PLAN.replace("on Friday", "on Thursday");
    server
        .user
        .call("document.edit", json!({"document": id, "text": first}))
        .unwrap();
    eventually("pc's copy", || {
        text(&pc, &id).as_deref() == Some(first.as_str())
    });
    hub.stop();
    pc.wait_for("server", "offline");
    let again = json!({"document": id, "from": PLAN, "text": first, "apart": true});
    let answer = pc.raw(&signed(&pc.device(), "1", "server", "document.edit", again));
    assert!(answer["result"]["waits"].is_string(), "{answer}");
    let second = first.replace("on Thursday", "on Thursday at noon");
    wrote(&pc, &id, 2, &first, &second);
    assert_eq!(listed(&pc)[0]["waiting"], 2);

    hub.start_again();

    all_taken(&pc);
    assert_eq!(text(&server, &id).as_deref(), Some(second.as_str()));
    assert_eq!(listed(&server)[0]["choices"], 0, "none against their own");
}

/// `method` for the server, signed by `key` ten minutes ago: past what a request of now may be.
fn signed_before(key: &flottille_link::DeviceKey, id: &str, method: &str, params: Value) -> String {
    let at = std::time::SystemTime::now() - std::time::Duration::from_secs(600);
    let request = flottille_link::Request::sign(key, id, "server", method, &params, at).unwrap();
    serde_json::to_string(&request).unwrap()
}

/// pc, the server and a phone of the user's, paired as `laptop`, its own daemon stopped.
fn with_a_phone() -> (TestHub, Machine, Machine, Machine) {
    let (hub, pc, server) = pc_and_server();
    let phone = Machine::new();
    pair(&hub, &phone, "laptop", "controller");
    pc.wait_for_member("laptop", true);
    server.wait_for_member("laptop", true);
    off(&phone);
    (hub, pc, server, phone)
}

#[test]
fn a_correction_refused_is_refused_again_whoever_brings_it() {
    let (_hub, pc, server, phone) = with_a_phone();
    let (_mcp, id) = handed(&server);
    eventually("pc's copy", || text(&pc, &id).as_deref() == Some(PLAN));
    // Refused for now, its answer lost: asked again once why it was is no longer so.
    let params = json!({"document": id, "version": 1});
    let direct = signed(
        &phone.device(),
        "1",
        "server",
        "document.restore",
        params.clone(),
    );
    let refused = on_its_own_link(&phone, &server, "server", &[&direct]).remove(0);
    let why = refused["error"]["message"].as_str().unwrap().to_owned();
    assert!(why.contains("says already"), "{refused}");
    let since = PLAN.replace("on Friday", "on Saturday");
    let write = json!({"document": id, "text": since});
    server.user.call("document.edit", write).unwrap();
    let again = on_its_own_link(&phone, &server, "server", &[&direct]).remove(0);
    assert_eq!(again["error"], refused["error"]);

    // Refused as pc brought it, then sent by the phone, ten minutes after it was signed.
    off(&server);
    pc.wait_for("server", "offline");
    let restored = json!({"document": id, "version": 9});
    let late = signed_before(&phone.device(), "2", "document.restore", restored);
    let kept = on_its_own_link(&phone, &pc, "pc", &[&late]).remove(0);
    assert!(kept["result"]["waits"].is_string(), "{kept}");
    server.user.status();
    eventually("pc says it was refused", || {
        let said = pc.user.watch(&["--after", "0"]).within(WATCHED);
        said.iter()
            .any(|event| event["name"] == "remote.delivery_dropped")
    });
    let again = on_its_own_link(&phone, &server, "server", &[&late]).remove(0);
    let why = again["error"]["message"].as_str().unwrap_or_default();
    assert!(why.contains("has no version 9"), "{again}");
    assert_eq!(text(&server, &id).as_deref(), Some(since.as_str()));
}

#[test]
fn a_correction_refused_for_a_document_removed_says_it_is_gone_each_time() {
    let (_hub, _pc, server, phone) = with_a_phone();
    let (_mcp, id) = handed(&server);
    let gone = json!({"document": id});
    server.user.call("document.remove", gone).unwrap();
    let params = json!({"document": id, "from": PLAN, "text": "# Plan, mine\n"});
    let line = signed(&phone.device(), "1", "server", "document.edit", params);
    for said in on_its_own_link(&phone, &server, "server", &[&line, &line]) {
        assert_eq!(said["error"]["code"], "not-found", "{said}");
    }
}

#[test]
fn corrections_a_phone_left_are_not_made_one_and_it_may_bring_them_after() {
    let (_hub, pc, server, phone) = with_a_phone();
    let (_mcp, id) = handed(&server);
    eventually("pc's copy", || text(&pc, &id).as_deref() == Some(PLAN));
    off(&server);
    pc.wait_for("server", "offline");
    let first = PLAN.replace("on Friday", "on Thursday");
    let second = first.replace("on Thursday", "on Saturday");
    let third = second.replace("on Monday", "on Sunday");
    let line = |number: &str, from: &str, text: &str| {
        let params = json!({"document": id, "from": from, "text": text});
        signed_before(&phone.device(), number, "document.edit", params)
    };
    let (one, two) = (line("1", PLAN, &first), line("2", &first, &second));
    let left = on_its_own_link(&phone, &pc, "pc", &[&one, &two, &one]);
    assert!(left.iter().all(|said| said["result"]["waits"].is_string()));
    // One written on pc after them does not take their place either.
    wrote(&pc, &id, 3, &second, &third);
    assert_eq!(listed(&pc)[0]["waiting"], 3);

    server.user.status();
    all_taken(&pc);
    let made = [
        version("agent", PLAN),
        version("user", &first),
        version("user", &second),
        version("user", &third),
    ];
    assert_eq!(versions(&server, &id), made);
    // The phone brings both: they are there.
    for said in on_its_own_link(&phone, &server, "server", &[&one, &two]) {
        assert!(said["error"].is_null(), "{said}");
    }
    assert_eq!(versions(&server, &id), made);
}

#[test]
fn a_correction_that_waited_on_its_device_leaves_what_was_written_since_a_version() {
    let (_hub, _pc, server, phone) = with_a_phone();
    let (_mcp, id) = handed(&server);
    let there = PLAN.replace("on Monday", "on Sunday");
    let write = json!({"document": id, "text": there});
    server.user.call("document.edit", write).unwrap();
    let mine = PLAN.replace("on Friday", "on Thursday");
    // As the phone says it, and as it is signed when it is known not to have waited.
    let apart = json!({"document": id, "from": PLAN, "text": mine, "apart": true});
    let line = signed(&phone.device(), "1", "server", "document.edit", apart);
    let said = on_its_own_link(&phone, &server, "server", &[&line]).remove(0);
    assert_eq!(said["result"]["masked"], false, "answered whole: {said}");
    let both = there.replace("on Friday", "on Thursday");
    assert_eq!(
        versions(&server, &id),
        [
            version("agent", PLAN),
            version("user", &there),
            version("user", &both)
        ]
    );
}

#[test]
fn a_document_of_another_machine_is_sent_by_it_with_its_own_sign_in() {
    let pc = User::with_fake_agent().with_fake_gh();
    let server = User::with_fake_agent().with_fake_gh();
    let (_hub, pc, server) = linked_to(pc, server, "runner");
    let origin = ["remote", "add", "origin", "git@github.com:acme/app.git"];
    server.user.git(&server.user.path("work/app"), &origin);
    server
        .user
        .call(
            "project.set_settings",
            json!({"name": "app", "repositories": [{"path": ".",
                "forge": {"kind": "github", "repository": "acme/app"}}],
                "tracker": {"kind": "github", "repository": "."}}),
        )
        .unwrap();
    server
        .user
        .gh_script(json!({"issues": {"acme/app": {"21": {"number": 21,
        "title": "Keep the old export?", "state": "OPEN", "body": "", "comments": []}}}}));
    let (_mcp, id) = handed(&server);
    eventually("pc's copy", || text(&pc, &id).is_some());

    let (ok, said) = run(&pc, &["document", "send", &id, "--ticket", "21", "--post"]);

    assert!(ok && said.contains("Sent to ticket #21 of app"), "{said}");
    let comments = |machine: &Machine| {
        let calls = machine.user.gh_received();
        let comments = calls.iter().filter(|call| call["args"][1] == "comment");
        comments.count()
    };
    assert_eq!((comments(&server), comments(&pc)), (1, 0));
}
