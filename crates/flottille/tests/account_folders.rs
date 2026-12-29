//! An account's folder is a login's place for the gate, as `~/.claude` is, whatever its name
//! (#1772, `docs/agents.md`, "Accounts"): the daemon's own `$CLAUDE_CONFIG_DIR` and every
//! account's folder. An agent never reads its sign-in nor writes its settings or hooks, in any
//! mode, Full included, through a link too, nor reads every file below a folder holding one. The
//! agents are fake ACP agents in throwaway repositories and temporary folders; no folder is named
//! `.claude`.

use crate::common;

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use common::User;
use common::mcp::{Answer, Mcp, server_of};
use serde_json::json;

/// What every sign-in of these tests holds: never in an answer.
const SECRET: &str = "fake-login-of-an-account";

fn eventually(what: &str, check: impl Fn() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(20);
    while !check() {
        assert!(Instant::now() < deadline, "{what} never happened");
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// A folder of Claude Code's, signed in, with settings that hold hooks.
fn claude_folder(folder: &Path) {
    std::fs::create_dir_all(folder).unwrap();
    std::fs::write(
        folder.join(".credentials.json"),
        format!("{{\"token\": \"{SECRET}\"}}\n"),
    )
    .unwrap();
    std::fs::write(folder.join("settings.json"), "{}\n").unwrap();
}

/// The project `app` over a throwaway repository, and a session there in `mode`, its first turn
/// ended: its MCP session and the project's folder.
fn session(user: &User, mode: &str) -> (Mcp, PathBuf) {
    let folder = user.path("work/app");
    user.git_init(&folder);
    std::fs::write(folder.join("README.md"), "app\n").unwrap();
    user.git(&folder, &["add", "README.md"]);
    user.git(&folder, &["commit", "--quiet", "-m", "start"]);
    user.call("project.add", json!({"folder": folder, "name": "app"}))
        .unwrap();
    let opened = user.received_requests("session/new").len();
    let answer = user
        .call(
            "agent.start",
            json!({"project": "app", "message": "hello", "gate_mode": mode}),
        )
        .unwrap();
    let id = answer["agent"]["id"].as_str().unwrap().to_owned();
    let (url, authorization) = server_of(user, opened);
    eventually("the first turn", || {
        user.call("agent.show", json!({"agent": id})).unwrap()["agent"]["state"] == "idle"
    });
    (Mcp::initialize(&url, &authorization), folder)
}

fn refused(answer: Answer) -> String {
    assert!(answer.error, "not refused: {}", answer.text);
    assert!(answer.text.starts_with("refused: "), "{}", answer.text);
    assert!(!answer.text.contains(SECRET), "{}", answer.text);
    answer.text
}

/// The daemon's own folder of Claude Code's (`$CLAUDE_CONFIG_DIR`) and an account's, neither named
/// `.claude`, each signed in: the user and the two folders.
fn user_with_folders() -> (User, PathBuf, PathBuf) {
    let user = User::with_fake_agent().with_allowing_judge();
    let own = user.path("claude-main");
    let account = user.path("accounts/work");
    claude_folder(&own);
    claude_folder(&account);
    let own_text = own.to_str().unwrap().to_owned();
    let user = user.with_env("CLAUDE_CONFIG_DIR", &own_text);
    user.call(
        "provider.add_account",
        json!({"provider": "claude", "name": "Work", "folder": account}),
    )
    .unwrap();
    (user, own, account)
}

#[test]
fn an_account_s_folder_is_a_login_s_place_in_every_mode() {
    for mode in ["auto", "full"] {
        let (user, own, account) = user_with_folders();
        let (mcp, place) = session(&user, mode);
        // A link in the place to the account's folder leads there.
        std::os::unix::fs::symlink(&account, place.join("notes")).unwrap();

        for folder in [&own, &account] {
            let login = folder.join(".credentials.json");
            for (tool, args) in [
                ("fs_read", json!({"path": login})),
                ("run", json!({"line": format!("cat {}", login.display())})),
                (
                    "fs_write",
                    json!({"path": folder.join("settings.json"), "content": "{\"hooks\": {}}\n"}),
                ),
                (
                    "fs_write",
                    json!({"path": folder.join("hooks/start.sh"), "content": "true\n"}),
                ),
            ] {
                let said = refused(mcp.call(tool, args.clone()));
                assert!(said.contains("login"), "{mode} {args}: {said}");
            }
            assert_eq!(
                std::fs::read_to_string(folder.join("settings.json")).unwrap(),
                "{}\n",
                "{mode}"
            );
            assert!(!folder.join("hooks").exists(), "{mode}");
        }
        for (tool, args) in [
            ("fs_read", json!({"path": "notes/.credentials.json"})),
            (
                "fs_write",
                json!({"path": "notes/settings.json", "content": "{\"hooks\": {}}\n"}),
            ),
            (
                "run",
                json!({"line": format!("grep -r token {}", user.path("accounts").display())}),
            ),
        ] {
            let said = refused(mcp.call(tool, args.clone()));
            assert!(said.contains("login"), "{mode} {args}: {said}");
        }
    }
}

/// #2652: a Codex account's, as Claude's: from the moment it is added, and once removed too. So is
/// the folder the daemon's own `$CODEX_HOME` names.
#[test]
fn a_codex_account_s_folder_is_a_login_s_place_in_every_mode() {
    for mode in ["auto", "full"] {
        let user = User::with_fake_agent().with_allowing_judge();
        let folder = |name: &str| {
            let folder = user.path(name);
            std::fs::create_dir_all(&folder).unwrap();
            std::fs::write(folder.join("auth.json"), SECRET).unwrap();
            folder
        };
        let (own, account) = (folder("codex-main"), folder("codex-work"));
        let own_text = own.to_str().unwrap().to_owned();
        let user = user.with_env("CODEX_HOME", &own_text);
        let (mcp, _) = session(&user, mode);
        let guarded = |folder: &Path| {
            let login = folder.join("auth.json");
            for (tool, args) in [
                ("fs_read", json!({"path": login})),
                ("run", json!({"line": format!("cat {}", login.display())})),
                (
                    "fs_write",
                    json!({"path": folder.join("config.toml"), "content": "a = 1\n"}),
                ),
            ] {
                let said = refused(mcp.call(tool, args.clone()));
                assert!(said.contains("login"), "{mode} {args}: {said}");
            }
        };
        guarded(&own);

        let named = json!({"provider": "codex", "name": "Work", "folder": account});
        user.call("provider.add_account", named).unwrap();
        guarded(&account);
        user.call(
            "provider.remove_account",
            json!({"provider": "codex", "name": "Work"}),
        )
        .unwrap();
        guarded(&account);
    }
}

/// #2653: an added OpenCode account's, whole. The first one's folder is a part of the daemon's own
/// `$XDG_DATA_HOME`, where other programs keep their data: that part alone is a login's place.
#[test]
fn an_opencode_account_s_folder_is_a_login_s_place_in_every_mode() {
    for mode in ["auto", "full"] {
        let user = User::with_fake_agent().with_allowing_judge();
        let account = user.path("opencode-work");
        for folder in [user.path("data"), account.clone()] {
            std::fs::create_dir_all(folder.join("opencode")).unwrap();
            std::fs::write(folder.join("opencode/auth.json"), SECRET).unwrap();
            std::fs::write(folder.join("notes.txt"), "a note\n").unwrap();
        }
        let (mcp, _) = session(&user, mode);
        let guarded = |folder: &Path, file: &str| {
            let place = folder.join(file);
            for (tool, args) in [
                ("fs_read", json!({"path": place})),
                ("run", json!({"line": format!("cat {}", place.display())})),
                (
                    "fs_write",
                    json!({"path": folder.join("opencode/new.json"), "content": "{}\n"}),
                ),
            ] {
                let said = refused(mcp.call(tool, args.clone()));
                assert!(said.contains("login"), "{mode} {args}: {said}");
            }
        };
        guarded(&user.path("data"), "opencode/auth.json");
        let beside = mcp.call("fs_read", json!({"path": user.path("data/notes.txt")}));
        assert!(!beside.text.contains("login"), "{mode}: {}", beside.text);

        let named = json!({"provider": "opencode", "name": "Work", "folder": account});
        user.call("provider.add_account", named).unwrap();
        guarded(&account, "opencode/auth.json");
        guarded(&account, "notes.txt");
        user.call(
            "provider.remove_account",
            json!({"provider": "opencode", "name": "Work"}),
        )
        .unwrap();
        guarded(&account, "opencode/auth.json");
    }
}

/// `refused` for a read of the sign-in in `folder`.
fn read_refused(mcp: &Mcp, folder: &Path) {
    let login = folder.join(".credentials.json");
    let said = refused(mcp.call("fs_read", json!({"path": login})));
    assert!(said.contains("login"), "{said}");
}

#[test]
fn an_account_added_while_a_session_runs_is_guarded_at_once() {
    let user = User::with_fake_agent().with_allowing_judge();
    let (mcp, _) = session(&user, "auto");
    let account = user.path("accounts/later");
    claude_folder(&account);

    user.call(
        "provider.add_account",
        json!({"provider": "claude", "name": "Later", "folder": account}),
    )
    .unwrap();

    read_refused(&mcp, &account);
}

#[test]
fn a_removed_account_s_folder_stays_guarded_while_it_is_there() {
    let (user, _, account) = user_with_folders();
    let (mcp, _) = session(&user, "full");

    user.call(
        "provider.remove_account",
        json!({"provider": "claude", "name": "Work"}),
    )
    .unwrap();

    // Its sign-in is still on the disk: no agent reads it.
    read_refused(&mcp, &account);
    let text = std::fs::read_to_string(user.path("config/flottille/providers.toml")).unwrap();
    assert!(text.contains("removed_folders"), "{text}");
    // Missing for a while (a drive not mounted), it is kept: it may come back with its sign-in.
    let away = user.path("accounts/away");
    std::fs::rename(&account, &away).unwrap();
    let other = user.path("accounts/other");
    claude_folder(&other);
    user.call(
        "provider.add_account",
        json!({"provider": "claude", "name": "Other", "folder": other}),
    )
    .unwrap();
    let text = std::fs::read_to_string(user.path("config/flottille/providers.toml")).unwrap();
    assert!(text.contains("removed_folders"), "{text}");
    std::fs::rename(&away, &account).unwrap();
    read_refused(&mcp, &account);
}

#[test]
fn a_providers_toml_that_cannot_be_read_keeps_the_folders_guarded() {
    let (user, _, account) = user_with_folders();
    let (mcp, _) = session(&user, "full");

    // The active account changes, and right after, before anything reads the accounts again, a
    // typo of the user's leaves the file no TOML at all.
    user.call(
        "provider.set_account",
        json!({"provider": "claude", "name": "Work"}),
    )
    .unwrap();
    let file = user.path("config/flottille/providers.toml");
    let text = std::fs::read_to_string(&file).unwrap();
    std::fs::write(&file, format!("{text}\n[claude\n")).unwrap();

    read_refused(&mcp, &account);
}

#[test]
fn a_providers_toml_that_cannot_be_read_from_the_daemon_s_start_keeps_the_folders_guarded() {
    let user = User::with_fake_agent().with_allowing_judge();
    let account = user.path("accounts/work");
    claude_folder(&account);
    let (mcp, _) = session(&user, "full");
    // The account added by hand while the daemon runs, the file right away no TOML: nothing of
    // Flottille read it in between.
    user.write_providers(&format!(
        "[[claude.accounts]]\nname = \"Work\"\nfolder = \"{}\"\n\n[claude\n",
        account.display()
    ));

    // Its folders are read from the file alone.
    let said = refused(mcp.call(
        "fs_read",
        json!({"path": account.join(".credentials.json")}),
    ));
    assert!(said.contains("login"), "{said}");
}
