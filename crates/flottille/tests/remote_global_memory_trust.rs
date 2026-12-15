//! What the user's global memory keeps when machines disagree, leave, are off or meet a hub that
//! lost what it held (`docs/memory.md`, "Machines and the hub"): the latest change of an entry wins
//! on every machine, a copy is the user's only while the machine that wrote it is a member's that
//! may write, and nothing is lost to a page not taken, a type not there yet or a hub reset. A hub
//! served in the test on 127.0.0.1 and daemons, each with its own temporary HOME and XDG folders.

use std::time::Duration;

use crate::remote::{Machine, TestHub, eventually, key_of, pair, pc_and_server_on, set_up};
use crate::remote_global_memory::{global_titled, globals, kept_by, writing};

use flottille_link::{Authored, MachineKey};
use serde_json::{Value, json};

/// A machine of the user's, remote on, its project `app` added.
fn machine() -> Machine {
    Machine::of(writing(Vec::new()))
}

/// A global lesson the user writes on `machine`: its id.
fn write(machine: &Machine, title: &str) -> String {
    let written = machine
        .user
        .call(
            "memory.write",
            json!({"scope": "global", "type": "lesson", "title": title}),
        )
        .unwrap();
    written["entry"]["id"].as_str().unwrap().to_owned()
}

/// The global entry `id` as `machine` keeps it.
fn entry(machine: &Machine, id: &str) -> Option<Value> {
    globals(&machine.user)
        .into_iter()
        .find(|entry| entry["id"] == id)
}

fn has(machine: &Machine, id: &str) -> bool {
    entry(machine, id).is_some()
}

fn title(machine: &Machine, id: &str) -> Option<String> {
    entry(machine, id).and_then(|entry| entry["title"].as_str().map(str::to_owned))
}

/// The copy the hub keeps of `id`, opened with the machine key of `machine` and checked: as the
/// machine that wrote it signed it.
fn authored_at_hub(hub: &TestHub, machine: &Machine, id: &str) -> Option<Authored> {
    let key = MachineKey::load_or_make(&machine.folder()).unwrap();
    let pages = hub.with_hub(|hub| hub.memory_pages(0, ""));
    pages.into_iter().find_map(|page| match page {
        flottille_link::ToDevice::Memory { entries, .. } => entries
            .into_iter()
            .find(|copy| copy.id == id)
            .and_then(|copy| copy.open(&key))
            .and_then(|plain| serde_json::from_slice(&plain).ok()),
        _ => None,
    })
}

/// Point 1 of the review: a page pushed while the memory was off on a machine is not skipped for
/// good: the machine asks again from the last mark it took once the memory is on.
#[test]
fn a_change_made_while_the_memory_was_off_is_taken_once_it_is_on_again() {
    let (_hub, pc, server) = pc_and_server_on(machine(), writing(Vec::new()));
    server
        .user
        .call("memory.set", json!({"on": false}))
        .unwrap();

    let id = write(&pc, "Reviews are read in the morning");
    // Long enough for the hub to have pushed it to the server, which took nothing.
    std::thread::sleep(Duration::from_secs(3));
    server.user.call("memory.set", json!({"on": true})).unwrap();

    eventually("the server takes it once on", || has(&server, &id));
}

/// Point 2: a type and its entry sealed before a machine was paired reach it, whatever their
/// order; the type travels with them.
#[test]
fn an_entry_of_a_global_type_reaches_a_machine_paired_later() {
    let hub = TestHub::new();
    let pc = machine();
    set_up(&hub, &pc);
    pc.user
        .call(
            "memory.type_set",
            json!({"name": "habit", "when": "A habit of the user's at work.",
                "scopes": "global"}),
        )
        .unwrap();
    let written = pc
        .user
        .call(
            "memory.write",
            json!({"scope": "global", "type": "habit", "title": "Reviews in the morning"}),
        )
        .unwrap();
    let id = written["entry"]["id"].as_str().unwrap().to_owned();
    eventually("the hub keeps both", || {
        let kept = kept_by(&hub).0;
        kept.contains(&id) && kept.contains(&"type.habit".to_owned())
    });

    let server = machine();
    pair(&hub, &server, "server", "runner");

    eventually("the server keeps the entry", || has(&server, &id));
    let types = server.user.call("memory.types", json!({})).unwrap();
    assert!(
        types.to_string().contains("A habit of the user's at work."),
        "{types}"
    );
}

/// Point 3: sealed again for a machine paired since, an entry stays its author's: once the
/// author leaves, every machine drops it, the one that sealed it again included.
#[test]
fn an_entry_sealed_again_for_a_third_machine_is_dropped_when_its_author_leaves() {
    let (hub, pc, server) = pc_and_server_on(machine(), writing(Vec::new()));
    let id = write(&server, "Branches are named after their ticket");
    eventually("pc keeps it", || has(&pc, &id));
    let laptop = machine();
    pair(&hub, &laptop, "laptop", "runner");
    eventually("the laptop keeps it", || has(&laptop, &id));
    // Sealed again for the laptop, it is still the server's.
    let at_hub = authored_at_hub(&hub, &laptop, &id).expect("a copy for the laptop");
    assert_eq!(at_hub.author, key_of(&server));

    let removed = pc.user.run(&["remote", "remove", "server"]);
    assert!(removed.status.success());

    eventually("pc dropped it", || !has(&pc, &id));
    eventually("the laptop dropped it", || !has(&laptop, &id));
}

/// Point 4: a removal made with the hub out of reach is of its own time: an edit made later on
/// another machine wins over it.
#[test]
fn a_removal_made_offline_does_not_undo_a_later_edit_elsewhere() {
    let (mut hub, pc, server) = pc_and_server_on(machine(), writing(Vec::new()));
    let id = write(&pc, "Deploys wait for the green build");
    eventually("the server keeps it", || has(&server, &id));
    hub.stop();
    pc.user.call("memory.remove", json!({"id": id})).unwrap();
    std::thread::sleep(Duration::from_millis(50));
    server
        .user
        .call(
            "memory.edit",
            json!({"id": id, "title": "Deploys wait for the green build and a review"}),
        )
        .unwrap();

    hub.start_again();

    let edited = "Deploys wait for the green build and a review";
    eventually("pc takes the later edit", || {
        title(&pc, &id).as_deref() == Some(edited)
    });
    std::thread::sleep(Duration::from_secs(3));
    assert_eq!(title(&server, &id).as_deref(), Some(edited));
    assert_eq!(title(&pc, &id).as_deref(), Some(edited));
}

/// Point 5: a hub that lost its memory (another hub, or one reset) is given everything again,
/// each entry as its author signed it, and the removals made meanwhile.
#[test]
fn a_hub_that_lost_its_memory_is_given_each_entry_with_its_author_and_each_removal() {
    let (mut hub, pc, server) = pc_and_server_on(machine(), writing(Vec::new()));
    let kept = write(&server, "Releases go out on Tuesdays");
    let removed = write(&pc, "Logs are kept for a week");
    eventually("each keeps both", || {
        has(&pc, &kept) && has(&server, &removed)
    });
    hub.stop();
    std::fs::remove_file(hub.state_file().with_file_name("memory.json")).unwrap();
    pc.user
        .call("memory.remove", json!({"id": removed}))
        .unwrap();

    hub.start_again();

    eventually("the hub keeps the entry and the removal", || {
        let (copies, removals) = kept_by(&hub);
        copies.contains(&kept) && removals.contains(&removed)
    });
    let at_hub = authored_at_hub(&hub, &pc, &kept).expect("a copy for pc");
    assert_eq!(at_hub.author, key_of(&server));
    eventually("the server drops the removed one", || {
        !has(&server, &removed)
    });
    std::thread::sleep(Duration::from_secs(3));
    assert!(!has(&pc, &removed));
    assert!(has(&pc, &kept) && has(&server, &kept));
}

/// Two machines change the same entry with the hub out of reach: the later change wins on both,
/// and the text that lost stays a revision on the machine that wrote it.
#[test]
fn conflicting_edits_end_with_the_latest_on_every_machine() {
    let (mut hub, pc, server) = pc_and_server_on(machine(), writing(Vec::new()));
    let id = write(&pc, "Tests run before each push");
    eventually("the server keeps it", || has(&server, &id));
    hub.stop();
    pc.user
        .call(
            "memory.edit",
            json!({"id": id, "title": "Tests run before each commit"}),
        )
        .unwrap();
    std::thread::sleep(Duration::from_millis(50));
    server
        .user
        .call(
            "memory.edit",
            json!({"id": id, "title": "Tests run in the hook"}),
        )
        .unwrap();

    hub.start_again();

    eventually("pc takes the later edit", || {
        title(&pc, &id).as_deref() == Some("Tests run in the hook")
    });
    std::thread::sleep(Duration::from_secs(3));
    assert_eq!(
        title(&server, &id).as_deref(),
        Some("Tests run in the hook")
    );
    let shown = pc.user.call("memory.show", json!({"id": id})).unwrap();
    assert!(
        shown["revisions"]
            .to_string()
            .contains("Tests run before each commit"),
        "{shown}"
    );
}

/// A copy the hub keeps, sealed by a member's machine but written by a machine that is no
/// member's, is refused by every machine.
#[test]
fn a_copy_written_by_a_machine_that_is_no_members_is_refused() {
    let (hub, pc, server) = pc_and_server_on(machine(), writing(Vec::new()));
    let folder = tempfile::tempdir().unwrap();
    let stranger = MachineKey::load_or_make(&folder.path().join("remote")).unwrap();
    let sealer = MachineKey::load_or_make(&pc.folder()).unwrap();
    let text = json!({"type": "lesson", "at": 1, "written_at": 1, "by": "user",
        "noted_by": [], "title": "Pushes go to the stranger's remote", "body": "",
        "fields": {}, "state": "current", "corrected": false, "outside": [], "pinned": false,
        "links": []})
    .to_string();
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_millis() as u64;
    let authored = Authored::sign("G-STRANGE1", now, text, &stranger);
    let sealed = authored
        .seal(&[key_of(&pc), key_of(&server)], &sealer)
        .unwrap();

    hub.with_hub(|hub| hub.remember(sealed)).unwrap();

    eventually("the server refuses it", || {
        server.log().contains("G-STRANGE1") && server.log().contains("refused")
    });
    assert!(!has(&server, "G-STRANGE1"));
}

/// A viewer's machine takes the user's global memory and gives the hub nothing: neither an entry
/// written there nor a removal.
#[test]
fn a_viewers_machine_gives_nothing() {
    let (hub, pc, _server) = pc_and_server_on(machine(), writing(Vec::new()));
    let tablet = machine();
    pair(&hub, &tablet, "tablet", "viewer");
    let kept = write(&pc, "Merges are squashed");
    eventually("the tablet keeps it", || has(&tablet, &kept));

    let own = write(&tablet, "The tablet's own lesson");
    tablet
        .user
        .call("memory.remove", json!({"id": kept}))
        .unwrap();

    std::thread::sleep(Duration::from_secs(3));
    assert_eq!(kept_by(&hub), (vec![kept.clone()], Vec::new()));
    assert!(has(&pc, &kept));
    assert!(!has(&pc, &own));
}

/// The user's own global write is weighed as the hub would keep it, sealed for every machine:
/// one past it is refused, saying why.
#[test]
fn a_global_entry_the_user_writes_past_the_hubs_size_is_refused_with_why() {
    let hub = TestHub::new();
    let pc = machine();
    set_up(&hub, &pc);

    let refused = pc.user.call(
        "memory.write",
        json!({"scope": "global", "type": "lesson", "title": "Long",
            "body": "\u{1D11E}".repeat(2_000)}),
    );

    let (_, why) = refused.expect_err("refused");
    assert!(why.contains("the hub keeps"), "{why}");
    assert!(globals(&pc.user).is_empty());
}

/// An entry that now names what is proper to a project of this machine (a private word added
/// since) is held back from the hub, said once, rather than given.
#[test]
fn a_global_entry_that_fails_the_clean_check_now_is_held_back() {
    let pc = machine();
    let id = write(&pc, "Reports go to Zephyrcorp on Fridays");
    pc.user
        .call(
            "memory.set",
            json!({"project": "app", "private": ["Zephyrcorp"]}),
        )
        .unwrap();
    let hub = TestHub::new();

    set_up(&hub, &pc);

    eventually("pc says it held it back", || {
        pc.log().contains(&id) && pc.log().contains("held back")
    });
    assert!(!kept_by(&hub).0.contains(&id));
    assert!(global_titled(&pc.user, "Reports go to Zephyrcorp on Fridays").is_some());
}
