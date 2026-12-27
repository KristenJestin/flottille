//! A session another machine starts here takes the Claude account of its tree by its name (#1772,
//! `docs/remote.md`, "Machines are one"): each machine has its own sign-in folders, and a session
//! there starts on the account of that name, or says that machine has none instead of starting.
//! A hub served in the test on 127.0.0.1 and two daemons, each with its own temporary HOME and XDG
//! folders and fake agents; throwaway repositories.

use crate::common;
use crate::remote_launch::{
    Machine, allowing, done, eventually, launched, pc_and_server, server_user, titled,
};

use common::User;
use serde_json::json;

/// The account `name` of `user`'s machine, signed in, in a folder of that machine's own.
fn account(user: &User, name: &str) -> String {
    let folder = user.path(&format!("claude-{}", name.replace(' ', "-")));
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join(".credentials.json"), "{}").unwrap();
    user.call(
        "provider.add_account",
        json!({"provider": "claude", "name": name, "folder": folder}),
    )
    .unwrap();
    folder.to_str().unwrap().to_owned()
}

fn activate(user: &User, name: &str) {
    user.call(
        "provider.set_account",
        json!({"provider": "claude", "name": name}),
    )
    .unwrap();
}

/// The `CLAUDE_CONFIG_DIR` each start of `machine`'s fake agents had.
fn folders(machine: &Machine) -> Vec<Option<String>> {
    machine
        .user
        .received()
        .iter()
        .filter(|entry| entry["started"] == true)
        .map(|entry| {
            entry["env"]["CLAUDE_CONFIG_DIR"]
                .as_str()
                .map(str::to_owned)
        })
        .collect()
}

/// A session on Work 1 the pc's root starts on the server: the session there.
fn launched_on_server(pc: &Machine, server: &Machine) -> serde_json::Value {
    pc.wait_for_offer("server", 12);
    let pc_folder = account(&pc.user, "Work 1");
    activate(&pc.user, "Work 1");
    let (_root, mcp) = pc.root("auto");
    assert_eq!(folders(pc).last().cloned().flatten(), Some(pc_folder));

    done(&launched(
        &mcp,
        json!({"kind": "led", "base": "as it is", "machine": "server", "title": "On work", "brief": "Work."}),
    ));

    titled(server, "On work")
}

#[test]
fn a_session_on_another_machine_starts_there_on_the_account_of_that_name() {
    let (_hub, pc, server) = pc_and_server(server_user(allowing()), Some(""));
    let server_folder = account(&server.user, "Work 1");

    let session = launched_on_server(&pc, &server);

    assert_eq!(session["account"], "Work 1");
    let id = session["id"].as_str().unwrap().to_owned();
    eventually("the session's first turn", || {
        server.agent(&id)["state"] == "idle"
    });
    // The server's own folder of that name, whichever account is active there.
    assert_eq!(folders(&server), [Some(server_folder)]);
}

#[test]
fn a_session_on_another_machine_without_that_account_signed_in_says_so() {
    let (_hub, pc, server) = pc_and_server(server_user(allowing()), Some(""));

    let session = launched_on_server(&pc, &server);

    let id = session["id"].as_str().unwrap().to_owned();
    eventually("the session failed", || {
        server.agent(&id)["state"] == "failed"
    });
    let why = server.agent(&id)["state_reason"]
        .as_str()
        .unwrap()
        .to_owned();
    assert!(
        why.contains("this machine has no Claude account named Work 1"),
        "{why}"
    );
    assert!(folders(&server).is_empty(), "{:?}", folders(&server));
}

#[test]
fn a_session_on_another_machine_waits_for_its_limit_and_resumes_there() {
    let server_user = server_user(allowing()).with_env("FLOTTILLE_TEST_CLOCK", "1");
    let (_hub, pc, server) = pc_and_server(server_user, Some(""));
    server
        .user
        .fake_script(json!({"turns": [{"when": "Work.", "do": [
        {"update": {"sessionUpdate": "session_info_update", "_meta": {"jetbrains": {"air":
            {"sessionFailure": {"severity": "error", "category": "limit",
                "message": "You've hit your weekly limit · resets soon"}}}}}}]}]}));
    account(&server.user, "Work 1");
    let id = launched_on_server(&pc, &server)["id"]
        .as_str()
        .unwrap()
        .to_owned();
    eventually("it waits there", || server.agent(&id)["quota"].is_object());

    server
        .user
        .call("test.advance", json!({"ms": 16 * 60_000}))
        .unwrap();

    eventually("it resumes there", || {
        server
            .prompts()
            .iter()
            .any(|prompt| prompt.contains("continue where you stopped"))
    });
    eventually("it waits no more", || server.agent(&id)["quota"].is_null());
}
