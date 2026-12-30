//! A session another machine starts here takes the Claude account of its tree by its name (#1772,
//! `docs/remote.md`, "Machines are one"): each machine has its own sign-in folders, and a session
//! there starts on the account of that name (one it has not: `launch_accounts.rs`).
//! A hub served in the test on 127.0.0.1 and two daemons, each with its own temporary HOME and XDG
//! folders and fake agents; throwaway repositories.

use crate::common;
use crate::remote_launch::{
    Machine, allowing, done, eventually, launched, pc_and_server, server_user, titled,
};

use common::User;
use common::mcp::Mcp;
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
    launched_by_the_pc(pc, server, "auto").0
}

/// The same, and the tools of the pc's root that leads it, in `mode`.
fn launched_by_the_pc(pc: &Machine, server: &Machine, mode: &str) -> (serde_json::Value, Mcp) {
    pc.wait_for_offer("server", 12);
    let pc_folder = account(&pc.user, "Work 1");
    activate(&pc.user, "Work 1");
    let (_root, mcp) = pc.root(mode);
    assert_eq!(folders(pc).last().cloned().flatten(), Some(pc_folder));
    // Its own from now on, not only its machine's default one, which that machine would not follow.
    activate(&pc.user, "Default");

    done(&launched(
        &mcp,
        json!({"kind": "led", "base": "as it is", "machine": "server", "title": "On work", "brief": "Work."}),
    ));

    (titled(server, "On work"), mcp)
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

/// #2652: a Codex helper takes the Codex account of its launcher's tree there too, whatever the Claude
/// account of that tree is named.
#[test]
fn a_codex_session_on_another_machine_starts_there_on_the_codex_account_of_that_name() {
    let there = server_user(allowing());
    let file = there.path("config/flottille/providers.toml");
    let before = std::fs::read_to_string(&file).unwrap_or_default();
    there.write_providers(&format!("{before}\n[codex]\nenabled = true\n"));
    let team = |user: &User| {
        for folder in ["home/.codex", "codex-team"] {
            std::fs::create_dir_all(user.path(folder)).unwrap();
            std::fs::write(user.path(folder).join("auth.json"), "invented").unwrap();
        }
        let folder = user.path("codex-team");
        let named = json!({"provider": "codex", "name": "Team", "folder": folder});
        user.call("provider.add_account", named).unwrap();
    };
    std::fs::create_dir_all(there.path("home/.codex")).unwrap();
    std::fs::write(there.path("home/.codex/auth.json"), "invented").unwrap();
    let (_hub, pc, server) = pc_and_server(there, Some(""));
    pc.wait_for_offer("server", 12);
    team(&pc.user);
    team(&server.user);
    let chosen = json!({"provider": "codex", "name": "Team"});
    let program = chosen["provider"].clone();
    pc.user.call("provider.set_account", chosen).unwrap();
    let (_root, mcp) = pc.root("auto");
    let default = json!({"provider": program, "name": "Default"});
    pc.user.call("provider.set_account", default).unwrap();

    done(&launched(
        &mcp,
        json!({"kind": "led", "base": "as it is", "machine": "server", "title": "On team", "brief": "Team.", "provider": "codex"}),
    ));

    let session = titled(&server, "On team");
    assert_eq!(session["provider"], "codex");
    assert_eq!(session["account"], "Team");
}

/// A machine of 0.7.8 knows no account but Claude's, and refuses a launch that names another one: it
/// is given those of a launch it can run, where that starts kept, and says what to do of the other.
#[test]
fn a_machine_of_before_runs_the_launches_that_need_no_codex_account_and_refuses_the_others() {
    let there =
        server_user(allowing()).with_env("FLOTTILLE_TEST_UNKNOWN_MESSAGES", "launch.accounts");
    let file = there.path("config/flottille/providers.toml");
    let before = std::fs::read_to_string(&file).unwrap_or_default();
    there.write_providers(&format!("{before}\n[codex]\nenabled = true\n"));
    std::fs::create_dir_all(there.path("home/.codex")).unwrap();
    std::fs::write(there.path("home/.codex/auth.json"), "invented").unwrap();
    let (_hub, pc, server) = pc_and_server(there, Some(""));
    pc.wait_for_offer("server", 12);
    let folder = pc.user.path("codex-team");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("auth.json"), "invented").unwrap();
    let named = json!({"provider": "codex", "name": "Team", "folder": folder});
    pc.user.call("provider.add_account", named).unwrap();
    let chosen = json!({"provider": "codex", "name": "Team"});
    let program = chosen["provider"].clone();
    pc.user.call("provider.set_account", chosen).unwrap();
    let (_root, mcp) = pc.root("auto");
    let default = json!({"provider": program, "name": "Default"});
    pc.user.call("provider.set_account", default).unwrap();

    done(&launched(
        &mcp,
        json!({"kind": "led", "base": "as it is", "machine": "server", "title": "On work", "brief": "Work."}),
    ));
    titled(&server, "On work");
    let store = rusqlite::Connection::open(server.user.path("state/flottille/flottille.db"));
    let asked: String = store
        .unwrap()
        .query_row("SELECT asked FROM launches WHERE way = 'in'", [], |row| {
            row.get(0)
        })
        .unwrap();
    let asked: serde_json::Value = serde_json::from_str(&asked).unwrap();
    let starts = asked["asked"]["starts"].as_array();
    assert!(starts.is_some_and(|starts| !starts.is_empty()), "{asked}");

    let refused = mcp.call(
        "agent_launch",
        json!({"kind": "led", "base": "as it is", "machine": "server", "title": "On team", "brief": "Team.", "provider": "codex"}),
    );
    assert!(
        refused
            .text
            .contains("too old to run a session on Codex · Team: update it"),
        "{}",
        refused.text
    );
}

/// #2702: the name an account is shown by is its machine's own: every other one, of before or not, is
/// told its first name.
#[test]
fn a_machine_of_before_knows_an_account_by_its_first_name() {
    let there =
        server_user(allowing()).with_env("FLOTTILLE_TEST_UNKNOWN_MESSAGES", "launch.accounts");
    let (_hub, pc, server) = pc_and_server(there, Some(""));
    let server_folder = account(&server.user, "Work 1");
    pc.wait_for_offer("server", 12);
    account(&pc.user, "Work 1");
    activate(&pc.user, "Work 1");
    let shown = json!({"provider": "claude", "name": "Work 1", "shown": "Studio"});
    let answer = pc.user.call("provider.rename_account", shown).unwrap();
    assert_eq!(answer["accounts"][1]["shown"], "Studio", "{answer}");
    let (_root, mcp) = pc.root("auto");
    activate(&pc.user, "Default");

    done(&launched(
        &mcp,
        json!({"kind": "led", "base": "as it is", "machine": "server", "title": "On work", "brief": "Work."}),
    ));

    let session = titled(&server, "On work");
    assert_eq!(session["account"], "Work 1");
    let id = session["id"].as_str().unwrap().to_owned();
    eventually("the session's first turn", || {
        server.agent(&id)["state"] == "idle"
    });
    assert_eq!(folders(&server), [Some(server_folder)]);
    let listed = server.user.call("provider.list", json!({})).unwrap();
    assert!(!listed.to_string().contains("Studio"), "{listed}");
}

/// #2653: an OpenCode session takes the OpenCode account of its launcher's tree there too.
#[test]
fn an_opencode_session_on_another_machine_starts_there_on_the_opencode_account_of_that_name() {
    let there = server_user(allowing());
    let login = |user: &User, folder: &str| {
        let folder = user.path(folder);
        std::fs::create_dir_all(folder.join("opencode")).unwrap();
        std::fs::write(folder.join("opencode/auth.json"), "invented").unwrap();
        folder
    };
    let team = |user: &User| {
        let folder = login(user, "opencode-team");
        let named = json!({"provider": "opencode", "name": "Team", "folder": folder});
        user.call("provider.add_account", named).unwrap();
    };
    login(&there, "data");
    let (_hub, pc, server) = pc_and_server(there, Some(""));
    team(&pc.user);
    team(&server.user);
    pc.wait_for_offer("server", 12);
    let chosen = json!({"provider": "opencode", "name": "Team"});
    let program = chosen["provider"].clone();
    pc.user.call("provider.set_account", chosen).unwrap();
    let (_root, mcp) = pc.root("auto");
    let default = json!({"provider": program, "name": "Default"});
    pc.user.call("provider.set_account", default).unwrap();

    done(&launched(
        &mcp,
        json!({"kind": "led", "base": "as it is", "machine": "server", "title": "On team", "brief": "Team.", "provider": "opencode"}),
    ));

    let session = titled(&server, "On team");
    assert_eq!(session["provider"], "opencode");
    assert_eq!(session["account"], "Team");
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

/// A session led from another machine changes its account on its own, by the same call, and stays led
/// (#2573).
#[test]
fn a_session_led_from_another_machine_goes_on_there_on_another_account() {
    let (_hub, pc, server) = pc_and_server(server_user(allowing()), Some(""));
    server.user.fake_script(json!({"turns": [
        {"when": "Mind the header", "do": [{"say": "Minded."}]},
        {"when": "Work.", "times": 1, "do": [
        {"update": {"sessionUpdate": "session_info_update", "_meta": {"jetbrains": {"air":
            {"sessionFailure": {"severity": "error", "category": "limit",
                "message": "You've hit your weekly limit · resets soon"}}}}}}]}]}));
    account(&server.user, "Work 1");
    let home = account(&server.user, "Home");
    let (session, mcp) = launched_by_the_pc(&pc, &server, "full");
    let id = session["id"].as_str().unwrap().to_owned();
    eventually("it waits there", || server.agent(&id)["quota"].is_object());
    let from = server.agent(&id)["launched_from"].clone();

    server
        .user
        .call(
            "agent.account",
            json!({"agent": id, "provider": "claude", "account": "Home"}),
        )
        .unwrap();

    eventually("it goes on there", || {
        let now = server.agent(&id);
        now["account"] == "Home" && now["quota"].is_null() && now["state"] == "idle"
    });
    assert_eq!(folders(&server).last(), Some(&Some(home)));
    assert_eq!(server.agent(&id)["launched_from"], from);
    // The one that leads it reaches it as before.
    let sent = mcp.call(
        "session_send",
        json!({"session": id, "text": "Mind the header row."}),
    );
    done(&sent);
    eventually("it reads it", || {
        server
            .prompts()
            .iter()
            .any(|p| p.contains("Mind the header row."))
    });
}
