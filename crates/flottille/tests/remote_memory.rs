//! The clean check of a global entry across machines (`docs/memory.md`, "Global or project",
//! `docs/remote.md`, "Machines are one"): what is proper to a project of another machine (its
//! private words, its tracker's keys, its workspaces' branches) is told over the link, never in
//! plain text through the hub, so that a global write is refused on any machine as it is on the
//! project's own. A hub served in the test on 127.0.0.1 and two daemons, each with its own
//! temporary HOME and XDG folders; the fake agent plays the memory writer.

use crate::common;
use crate::remote::{Machine, eventually, pc_and_server_on};

use common::User;
use serde_json::json;

const BATCH: &str = "File the notes of this batch";

/// A project `name` over a throwaway repository of `user`.
fn project(user: &User, name: &str) {
    let folder = user.path(&format!("work/{name}"));
    user.git_init(&folder);
    std::fs::write(folder.join("README.md"), "x\n").unwrap();
    user.git(&folder, &["add", "."]);
    user.git(&folder, &["commit", "--quiet", "-m", "start"]);
    user.call("project.add", json!({"folder": folder, "name": name}))
        .unwrap();
}

/// What the tools answered the fake's calls, each as its text, oldest first.
fn answers(user: &User) -> Vec<String> {
    user.received()
        .into_iter()
        .filter_map(|entry| entry.get("mcp").map(|mcp| mcp["body"].to_string()))
        .collect()
}

fn state(user: &User, id: &str) -> String {
    user.call("agent.show", json!({"agent": id})).unwrap()["agent"]["state"]
        .as_str()
        .unwrap_or_default()
        .to_owned()
}

#[test]
fn another_machines_private_word_is_refused_in_a_global_entry() {
    let pc = User::with_fake_agent();
    let config = pc.path("config/flottille");
    std::fs::create_dir_all(&config).unwrap();
    std::fs::write(
        config.join("memory.toml"),
        "[writer]\nprovider = \"claude\"\n",
    )
    .unwrap();
    pc.fake_script(json!({"turns": [
        {"when": BATCH, "do": [
            {"mcp": {"tool": "memory", "arguments": {"action": "write", "type": "lesson",
                "scope": "global", "title": "Weekly reports go to Globex on Fridays",
                "distinct_from": [], "notes": ["N-1"]}}},
            {"mcp": {"tool": "memory", "arguments": {"action": "drop", "notes": ["N-1"],
                "why": "refused"}}}]},
        {"when": "NOTE", "do": [
            {"mcp": {"tool": "memory", "arguments": {"action": "note", "text": "Reports"}}},
            {"say": "ok"}]}
    ]}));
    let server = User::with_fake_agent();
    // Remote on before its daemon first starts, as `Machine::of` would.
    std::fs::create_dir_all(server.path("config/flottille")).unwrap();
    std::fs::write(
        server.path("config/flottille/daemon.toml"),
        "[remote]\non = true\n",
    )
    .unwrap();
    project(&server, "web");
    server
        .call(
            "memory.set",
            json!({"project": "web", "private": ["Globex"]}),
        )
        .unwrap();
    let (_hub, pc, server) = pc_and_server_on(Machine::of(pc), server);
    project(&pc.user, "app");
    eventually("pc keeps server's projects", || {
        let lists = pc.user.call("remote.sessions", json!({})).unwrap();
        lists["machines"]
            .as_array()
            .into_iter()
            .flatten()
            .any(|list| list["name"] == "server" && list["projects"][0]["name"] == "web")
    });
    // No client is told another machine's private words.
    let lists = pc.user.call("remote.sessions", json!({})).unwrap();
    assert!(!lists.to_string().contains("Globex"), "{lists}");

    // The words come in a message of their own, after the projects: a batch is filed again
    // until they have.
    let mut refused = None;
    eventually("a global entry naming Globex refused on pc", || {
        let started = pc
            .user
            .call("agent.run", json!({"project": "app", "message": "NOTE"}))
            .unwrap();
        let id = started["agent"]["id"].as_str().unwrap().to_owned();
        let before = answers(&pc.user).len();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
        while answers(&pc.user).len() < before + 2 && std::time::Instant::now() < deadline {
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
        let _ = state(&pc.user, &id);
        refused = answers(&pc.user)
            .into_iter()
            .find(|answer| answer.contains("refused: names"));
        refused.is_some()
    });
    let refused = refused.unwrap();
    assert!(refused.contains("`Globex` (a private word)"), "{refused}");
    // Nothing says which project, nor which machine, the word is of.
    assert!(!refused.contains("web"), "{refused}");
    assert!(!refused.contains("server"), "{refused}");
    drop(server);
}

/// `pc`, whose memory writer files each note as a global lesson titled `title`, and `server`, a
/// runner holding the project `web`, linked; `pc` holds `app` and keeps `server`'s projects.
fn linked_writing(title: &str) -> (crate::remote::TestHub, Machine, Machine) {
    let pc = User::with_fake_agent();
    let config = pc.path("config/flottille");
    std::fs::create_dir_all(&config).unwrap();
    std::fs::write(
        config.join("memory.toml"),
        "[writer]\nprovider = \"claude\"\n",
    )
    .unwrap();
    pc.fake_script(json!({"turns": [
        {"when": BATCH, "do": [
            {"mcp": {"tool": "memory", "arguments": {"action": "write", "type": "lesson",
                "scope": "global", "title": title, "distinct_from": [], "notes": ["N-1"]}}},
            {"mcp": {"tool": "memory", "arguments": {"action": "drop", "notes": ["N-1"],
                "why": "refused"}}}]},
        {"when": "NOTE", "do": [
            {"mcp": {"tool": "memory", "arguments": {"action": "note", "text": "A note"}}},
            {"say": "ok"}]}
    ]}));
    let server = User::with_fake_agent();
    std::fs::create_dir_all(server.path("config/flottille")).unwrap();
    std::fs::write(
        server.path("config/flottille/daemon.toml"),
        "[remote]\non = true\n",
    )
    .unwrap();
    project(&server, "web");
    let (hub, pc, server) = pc_and_server_on(Machine::of(pc), server);
    project(&pc.user, "app");
    eventually("pc keeps server's projects", || {
        let lists = pc.user.call("remote.sessions", json!({})).unwrap();
        lists["machines"]
            .as_array()
            .into_iter()
            .flatten()
            .any(|list| list["name"] == "server" && list["projects"][0]["name"] == "web")
    });
    (hub, pc, server)
}

/// Asserts that a batch of `pc`'s, filed again and again, is refused naming `said` within a few
/// seconds: told at once, not at the next look every 30 s.
fn refused_at_once(pc: &Machine, said: &str) {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(12);
    loop {
        let before = answers(&pc.user).len();
        pc.user
            .call("agent.run", json!({"project": "app", "message": "NOTE"}))
            .unwrap();
        let wait = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while answers(&pc.user).len() < before + 2 && std::time::Instant::now() < wait {
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
        if answers(&pc.user).iter().any(|answer| answer.contains(said)) {
            return;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "{said} was not told at once: {:?}",
            answers(&pc.user)
        );
        std::thread::sleep(std::time::Duration::from_millis(500));
    }
}

#[test]
fn a_private_word_added_after_the_link_is_up_is_refused_at_once() {
    let (_hub, pc, server) = linked_writing("Invoices go to Initech monthly");
    server
        .user
        .call(
            "memory.set",
            json!({"project": "web", "private": ["Initech"]}),
        )
        .unwrap();
    refused_at_once(&pc, "`Initech` (a private word)");
}

#[test]
fn a_workspaces_branch_made_after_the_link_is_up_is_refused_at_once() {
    let (_hub, pc, server) = linked_writing("Rebased feat/zephyr-sync onto the base first");
    server
        .user
        .call(
            "workspace.create",
            json!({"project": "web", "name": "zephyr", "branch": "feat/zephyr-sync"}),
        )
        .unwrap();
    refused_at_once(&pc, "`feat/zephyr-sync` (a branch)");
}
