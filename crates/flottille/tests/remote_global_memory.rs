//! The user's global memory across machines (`docs/memory.md`, "Machines and the hub"): a global
//! entry written on one machine is sealed for every machine and kept by the hub, which reads none
//! of it; each machine opens, checks and keeps the copies of the others, and a removal follows. A
//! project's entry never leaves its machine. A hub served in the test on 127.0.0.1 and daemons,
//! each with its own temporary HOME and XDG folders; the fake agent plays the memory writer.

use crate::common;
use crate::remote::{Machine, TestHub, eventually, pair, pc_and_server_on, set_up};

use common::User;
use serde_json::{Value, json};

pub(crate) const BATCH: &str = "File the notes of this batch";
pub(crate) const LESSON: &str = "Commits are squashed at the merge only";

/// A project `name` over a throwaway repository of `user`.
pub(crate) fn project(user: &User, name: &str) {
    let folder = user.path(&format!("work/{name}"));
    user.git_init(&folder);
    std::fs::write(folder.join("README.md"), "x\n").unwrap();
    user.git(&folder, &["add", "."]);
    user.git(&folder, &["commit", "--quiet", "-m", "start"]);
    user.call("project.add", json!({"folder": folder, "name": name}))
        .unwrap();
}

/// A user whose memory writer files each batch with `writes` (each a `write` of the memory's tool,
/// the batch's note named), and whose agents note what they are told after `NOTE`, or recall what
/// they are told after `RECALL`. Remote on, its project `app` added.
pub(crate) fn writing(writes: Vec<Value>) -> User {
    let user = User::with_fake_agent();
    let config = user.path("config/flottille");
    std::fs::create_dir_all(&config).unwrap();
    std::fs::write(
        config.join("memory.toml"),
        "[writer]\nprovider = \"claude\"\n",
    )
    .unwrap();
    std::fs::write(config.join("daemon.toml"), "[remote]\non = true\n").unwrap();
    let mut batch: Vec<Value> = writes
        .into_iter()
        .map(|mut write| {
            write["action"] = json!("write");
            write["distinct_from"] = json!([]);
            write["notes"] = json!(["N-1"]);
            json!({"mcp": {"tool": "memory", "arguments": write}})
        })
        .collect();
    batch.push(json!({"say": "filed"}));
    user.fake_script(json!({"turns": [
        {"when": BATCH, "do": batch},
        {"when": "NOTE", "do": [
            {"mcp": {"tool": "memory", "arguments": {"action": "note", "text": "A note"}}},
            {"say": "ok"}]},
        {"when": "RECALL", "do": [
            {"mcp": {"tool": "memory", "arguments": {"action": "recall", "words": "squashed"}}},
            {"say": "ok"}]}
    ]}));
    project(&user, "app");
    user
}

fn global_lesson() -> Value {
    json!({"type": "lesson", "scope": "global", "title": LESSON})
}

/// The global entries `user` keeps.
pub(crate) fn globals(user: &User) -> Vec<Value> {
    user.call("memory.list", json!({"scope": "global"}))
        .unwrap()["entries"]
        .as_array()
        .cloned()
        .unwrap_or_default()
}

/// The id of the global entry titled `title` that `user` keeps.
pub(crate) fn global_titled(user: &User, title: &str) -> Option<String> {
    globals(user)
        .into_iter()
        .find(|entry| entry["title"] == title)
        .and_then(|entry| entry["id"].as_str().map(str::to_owned))
}

/// Has an agent of `user` note something, and waits until its memory writer filed `title`.
fn note_until_filed(user: &User, title: &str) -> String {
    user.call("agent.run", json!({"project": "app", "message": "NOTE"}))
        .unwrap();
    let mut id = None;
    eventually(&format!("{title} filed"), || {
        id = global_titled(user, title);
        id.is_some()
    });
    id.unwrap()
}

/// The ids of what the hub keeps of the user's memory, and those it holds as removed.
pub(crate) fn kept_by(hub: &TestHub) -> (Vec<String>, Vec<String>) {
    let pages = hub.with_hub(|hub| hub.memory_pages(0, ""));
    let (mut kept, mut removed) = (Vec::new(), Vec::new());
    for page in pages {
        if let flottille_link::ToDevice::Memory {
            entries,
            removed: gone,
            ..
        } = page
        {
            kept.extend(entries.into_iter().map(|copy| copy.id));
            removed.extend(gone.into_iter().map(|gone| gone.id));
        }
    }
    (kept, removed)
}

/// What the tools answered the fake's calls, each as its text, oldest first.
pub(crate) fn answers(user: &User) -> Vec<String> {
    user.received()
        .into_iter()
        .filter_map(|entry| entry.get("mcp").map(|mcp| mcp["body"].to_string()))
        .collect()
}

#[test]
fn a_global_entry_written_on_one_machine_is_recalled_on_the_other() {
    let pc = writing(vec![global_lesson()]);
    let (hub, pc, server) = pc_and_server_on(Machine::of(pc), writing(Vec::new()));

    let id = note_until_filed(&pc.user, LESSON);

    eventually("the server keeps the entry", || {
        global_titled(&server.user, LESSON).as_deref() == Some(id.as_str())
    });
    server
        .user
        .call("agent.run", json!({"project": "app", "message": "RECALL"}))
        .unwrap();
    eventually("the server's agent recalls it", || {
        answers(&server.user)
            .iter()
            .any(|answer| answer.contains(LESSON) && answer.contains(&id))
    });
    // The hub keeps it sealed: its id, never a word of it.
    assert_eq!(kept_by(&hub).0, vec![id]);
    let kept = std::fs::read_to_string(hub.state_file().with_file_name("memory.json")).unwrap();
    assert!(!kept.contains("squashed"), "{kept}");
}

#[test]
fn a_global_entry_removed_on_one_machine_is_gone_on_the_other() {
    let pc = writing(vec![global_lesson()]);
    let (hub, pc, server) = pc_and_server_on(Machine::of(pc), writing(Vec::new()));
    let id = note_until_filed(&pc.user, LESSON);
    eventually("the server keeps the entry", || {
        global_titled(&server.user, LESSON).is_some()
    });

    pc.user.call("memory.remove", json!({"id": id})).unwrap();

    eventually("the server no longer keeps it", || {
        global_titled(&server.user, LESSON).is_none()
    });
    assert_eq!(kept_by(&hub), (Vec::new(), vec![id]));
}

#[test]
fn a_removed_global_entry_does_not_come_back_from_a_machine_that_was_off() {
    let pc = writing(vec![global_lesson()]);
    let (hub, pc, server) = pc_and_server_on(Machine::of(pc), writing(Vec::new()));
    let id = note_until_filed(&pc.user, LESSON);
    eventually("the server keeps the entry", || {
        global_titled(&server.user, LESSON).is_some()
    });
    assert!(server.user.run(&["daemon", "stop"]).status.success());
    pc.wait_for("server", "offline");

    pc.user.call("memory.remove", json!({"id": id})).unwrap();
    eventually("the hub holds it as removed", || {
        kept_by(&hub).1.contains(&id)
    });
    server.user.status();
    pc.wait_for("server", "online");

    eventually("the server no longer keeps it", || {
        global_titled(&server.user, LESSON).is_none()
    });
    // Long enough for the server to have given it again, had it.
    std::thread::sleep(std::time::Duration::from_secs(3));
    assert_eq!(kept_by(&hub), (Vec::new(), vec![id]));
    assert!(global_titled(&pc.user, LESSON).is_none());
}

#[test]
fn a_project_entry_never_reaches_the_hub() {
    let pc = writing(vec![
        json!({"type": "lesson", "scope": "project", "title": "Uploads retry on a fixed backoff"}),
        global_lesson(),
    ]);
    let (hub, pc, server) = pc_and_server_on(Machine::of(pc), writing(Vec::new()));

    let id = note_until_filed(&pc.user, LESSON);
    eventually("the server keeps the global entry", || {
        global_titled(&server.user, LESSON).is_some()
    });

    // The project's entries are there, on pc: the one the writer filed, and those Flottille
    // recorded of the session.
    let all = pc
        .user
        .call("memory.list", json!({"project": "app", "scope": "project"}))
        .unwrap();
    let project: Vec<&Value> = all["entries"].as_array().unwrap().iter().collect();
    assert!(
        project
            .iter()
            .any(|entry| entry["title"] == "Uploads retry on a fixed backoff"),
        "{all}"
    );
    assert_eq!(kept_by(&hub), (vec![id], Vec::new()));
    let server_all = server
        .user
        .call("memory.list", json!({"scope": "global"}))
        .unwrap();
    assert!(!server_all.to_string().contains("backoff"), "{server_all}");
}

#[test]
fn a_hub_of_before_is_asked_nothing() {
    let hub = TestHub::new();
    hub.with_hub(|hub| hub.keep_as_before(flottille_link::SHARED_NAMES_BEFORE));
    let pc = Machine::of(writing(vec![global_lesson()]));
    set_up(&hub, &pc);
    pc.wait_until("pc connected", |seen| seen["hub"]["state"] == "connected");

    note_until_filed(&pc.user, LESSON);

    std::thread::sleep(std::time::Duration::from_secs(3));
    assert_eq!(kept_by(&hub), (Vec::new(), Vec::new()));
    assert!(!pc.log().contains("keeps no global memory"), "{}", pc.log());
    pc.wait_until("pc still connected", |seen| {
        seen["hub"]["state"] == "connected"
    });
}

#[test]
fn global_entries_kept_before_the_hub_are_given_at_its_first_session_and_to_a_machine_paired_later()
{
    let pc = Machine::of(writing(vec![global_lesson()]));
    let id = note_until_filed(&pc.user, LESSON);
    let hub = TestHub::new();

    set_up(&hub, &pc);
    eventually("the hub keeps the entry", || {
        kept_by(&hub).0 == vec![id.clone()]
    });
    let server = Machine::of(writing(Vec::new()));
    pair(&hub, &server, "server", "runner");

    eventually("the server keeps the entry", || {
        global_titled(&server.user, LESSON).as_deref() == Some(id.as_str())
    });
}

#[test]
fn a_global_entry_sealed_by_a_machine_that_left_is_dropped() {
    let server = writing(vec![global_lesson()]);
    let (_hub, pc, server) = pc_and_server_on(Machine::of(writing(Vec::new())), server);
    note_until_filed(&server.user, LESSON);
    eventually("pc keeps the server's entry", || {
        global_titled(&pc.user, LESSON).is_some()
    });

    let removed = pc.user.run(&["remote", "remove", "server"]);
    assert!(
        removed.status.success(),
        "{}",
        String::from_utf8_lossy(&removed.stderr)
    );

    eventually("pc dropped it", || {
        global_titled(&pc.user, LESSON).is_none()
    });
    assert!(pc.log().contains("dropped"), "{}", pc.log());
}

#[test]
fn a_global_entry_larger_than_the_hub_keeps_is_refused_to_the_writer_with_why() {
    // 2,000 characters of four bytes each: within a body's length, past what the hub keeps
    // sealed.
    let body = "\u{1D11E}".repeat(2_000);
    let pc = Machine::of(writing(vec![
        json!({"type": "lesson", "scope": "global", "title": LESSON, "body": body}),
    ]));
    let hub = TestHub::new();
    set_up(&hub, &pc);

    pc.user
        .call("agent.run", json!({"project": "app", "message": "NOTE"}))
        .unwrap();

    let mut refused = None;
    eventually("the write refused", || {
        refused = answers(&pc.user)
            .into_iter()
            .find(|answer| answer.contains("the hub keeps"));
        refused.is_some()
    });
    let refused = refused.unwrap();
    assert!(refused.contains("refused"), "{refused}");
    assert!(refused.contains("shorten it"), "{refused}");
    assert!(global_titled(&pc.user, LESSON).is_none());
    assert_eq!(kept_by(&hub), (Vec::new(), Vec::new()));
}

#[test]
fn a_global_entry_says_whether_the_hub_has_it() {
    let pc = Machine::of(writing(Vec::new()));
    let write = |title: &str| {
        pc.user
            .call(
                "memory.write",
                json!({"scope": "global", "type": "memo", "title": title}),
            )
            .unwrap()["entry"]["id"]
            .as_str()
            .unwrap()
            .to_owned()
    };
    let kept = write(LESSON);
    let held_back = write("Answers name Orbit first");
    let state = |id: &str| {
        globals(&pc.user)
            .into_iter()
            .find(|entry| entry["id"] == id)
            .map(|entry| entry["hub"].clone())
            .unwrap()
    };
    // No hub: nothing to say.
    assert_eq!(state(&kept), Value::Null);

    // A word that is a project's own now: that entry is held back, the other is kept.
    pc.user
        .call(
            "memory.set",
            json!({"project": "app", "private": ["Orbit"]}),
        )
        .unwrap();
    let hub = TestHub::new();
    set_up(&hub, &pc);
    eventually("the hub has the entry", || state(&kept)["state"] == "held");
    // The window is told as the hub takes it.
    let shared: Vec<Value> = pc
        .user
        .watch(&["--after", "0"])
        .within(std::time::Duration::from_millis(1500))
        .into_iter()
        .filter(|event| event["name"] == "memory.shared")
        .collect();
    assert!(
        shared
            .iter()
            .any(|event| event["data"]["id"] == kept.as_str()),
        "{shared:?}"
    );
    eventually("the other is held back", || {
        state(&held_back)["state"] == "not_shared"
    });
    let why = state(&held_back)["why"]
        .as_str()
        .unwrap_or_default()
        .to_owned();
    assert!(why.contains("held back"), "{why}");
    assert!(!kept_by(&hub).0.contains(&held_back));
}
