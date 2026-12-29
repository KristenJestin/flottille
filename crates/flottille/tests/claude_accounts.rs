//! Several Claude accounts, the user choosing the active one (#1772, `docs/agents.md`, "Accounts"):
//! each account is a folder Claude Code keeps its sign-in in (`CLAUDE_CONFIG_DIR`), checked for the
//! presence of its sign-in only. The daemon drives Flottille's Claude bridge in front of the fake
//! `claude`, which records the environment it was started with. No real agent runs, and no
//! folder is the user's: each is a temporary one.

use crate::common;

use std::path::PathBuf;
use std::time::{Duration, Instant};

use common::User;
use serde_json::{Value, json};

/// A project `app` over a throwaway repository with one commit.
fn project(user: &User) {
    let folder = user.path("work/app");
    user.git_init(&folder);
    std::fs::write(folder.join("README.md"), "app\n").unwrap();
    user.git(&folder, &["add", "."]);
    user.git(&folder, &["commit", "--quiet", "-m", "start"]);
    user.call("project.add", json!({"folder": folder, "name": "app"}))
        .unwrap();
}

fn eventually(what: &str, mut check: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(20);
    while !check() {
        assert!(Instant::now() < deadline, "{what} never happened");
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// A folder of Claude Code's, signed in: its sign-in file is there (what it holds is never read).
fn signed_in(user: &User, name: &str) -> PathBuf {
    let folder = user.path(name);
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join(".credentials.json"), "not even JSON").unwrap();
    folder
}

fn add(user: &User, name: &str, folder: &std::path::Path) {
    user.call(
        "provider.add_account",
        json!({"provider": "claude", "name": name, "folder": folder}),
    )
    .unwrap();
}

fn activate(user: &User, name: &str) {
    user.call(
        "provider.set_account",
        json!({"provider": "claude", "name": name}),
    )
    .unwrap();
}

/// Claude's accounts, as `provider.list` gives them.
fn accounts(user: &User) -> Value {
    let listed = user.call("provider.list", json!({})).unwrap();
    listed["providers"]
        .as_array()
        .unwrap()
        .iter()
        .find(|provider| provider["name"] == "claude")
        .unwrap()["accounts"]
        .clone()
}

fn agent(user: &User, id: &str) -> Value {
    user.call("agent.show", json!({"agent": id})).unwrap()["agent"].clone()
}

/// A session started with `message`, its first turn ended: its id.
fn session(user: &User, message: &str) -> String {
    let started = user
        .call("agent.run", json!({"project": "app", "message": message}))
        .unwrap();
    let id = started["agent"]["id"].as_str().unwrap().to_owned();
    eventually("the first turn", || agent(user, &id)["state"] == "idle");
    id
}

/// The `CLAUDE_CONFIG_DIR` each start of the fake `claude` had, in order: `None` where it had
/// none, Claude Code's own default.
fn folders(user: &User) -> Vec<Option<String>> {
    user.claude_starts()
        .iter()
        .map(|start| {
            start["env"]["CLAUDE_CONFIG_DIR"]
                .as_str()
                .map(str::to_owned)
        })
        .collect()
}

#[test]
fn an_account_added_with_its_folder_is_listed_with_its_sign_in_state() {
    let user = User::with_fake_claude();
    let work = user.path("claude-work");
    std::fs::create_dir_all(&work).unwrap();

    add(&user, "Work 1", &work);

    // The first account is the folder Claude Code uses by default, active while none is chosen.
    let default = user.path("home/.claude");
    assert_eq!(
        accounts(&user),
        json!([
            {"name": "Default", "folder": default, "signed_in": true, "active": true},
            {"name": "Work 1", "folder": work, "signed_in": false, "active": false},
        ])
    );
    // Signed in in a terminal: its sign-in file is there, never opened.
    std::fs::write(work.join(".credentials.json"), "not even JSON").unwrap();
    assert_eq!(accounts(&user)[1]["signed_in"], true);

    // Two accounts of one name, a folder that is not absolute, another program: refused, and
    // nothing changes.
    for (asked, said) in [
        (
            json!({"provider": "claude", "name": "Work 1", "folder": user.path("elsewhere")}),
            "there is an account named Work 1 already",
        ),
        (
            json!({"provider": "claude", "name": "Default", "folder": user.path("elsewhere")}),
            "there is an account named Default already",
        ),
        (
            json!({"provider": "claude", "name": "Work 2", "folder": "claude-work"}),
            "the folder of an account is a full path",
        ),
        (
            json!({"provider": "claude", "name": "  ", "folder": user.path("elsewhere")}),
            "an account has a name",
        ),
        (
            json!({"provider": "opencode", "name": "Work 2", "folder": user.path("elsewhere")}),
            "OpenCode has a single account in Flottille",
        ),
    ] {
        let (_, message) = user.call("provider.add_account", asked).unwrap_err();
        assert!(message.contains(said), "{message}");
    }
    assert_eq!(accounts(&user).as_array().unwrap().len(), 2);

    // Removed, it is no longer listed; the first one cannot be.
    user.call(
        "provider.remove_account",
        json!({"provider": "claude", "name": "Work 1"}),
    )
    .unwrap();
    assert_eq!(accounts(&user).as_array().unwrap().len(), 1);
    let (_, message) = user
        .call(
            "provider.remove_account",
            json!({"provider": "claude", "name": "Default"}),
        )
        .unwrap_err();
    assert!(message.contains("the first account stays"), "{message}");
}

#[test]
fn the_active_account_chosen_by_the_user_is_the_one_new_sessions_start_on() {
    let user = User::with_fake_claude();
    project(&user);
    let work = signed_in(&user, "claude-work");
    add(&user, "Work 1", &work);
    let before = session(&user, "hello");

    activate(&user, "Work 1");
    let after = session(&user, "hello");

    assert_eq!(accounts(&user)[1]["active"], true);
    assert_eq!(accounts(&user)[0]["active"], false);
    // The first account is Claude Code's own folder: nothing is set for it.
    assert_eq!(
        folders(&user),
        [None, Some(work.to_str().unwrap().to_owned())]
    );
    assert_eq!(agent(&user, &before)["account"], "Default");
    assert_eq!(agent(&user, &after)["account"], "Work 1");
    // The choice is the user's, kept by the machine.
    let text = std::fs::read_to_string(user.path("config/flottille/providers.toml")).unwrap();
    assert!(text.contains("account = \"Work 1\""), "{text}");
}

#[test]
fn a_running_session_keeps_its_account_when_the_active_one_changes() {
    let user = User::with_fake_claude().with_env("FLOTTILLE_IDLE_RELEASE_MS", "300");
    project(&user);
    let work = signed_in(&user, "claude-work");
    add(&user, "Work 1", &work);
    activate(&user, "Work 1");
    let id = session(&user, "hello");
    let released = || {
        let events = user.call("agent.show", json!({"agent": id})).unwrap()["events"].clone();
        events
            .as_array()
            .unwrap()
            .iter()
            .any(|event| event["name"] == "agent.released")
    };
    eventually("the process released", released);

    activate(&user, "Default");
    user.call("agent.send", json!({"agent": id, "message": "again"}))
        .unwrap();

    eventually("its second process", || user.claude_starts().len() == 2);
    let work = Some(work.to_str().unwrap().to_owned());
    assert_eq!(folders(&user), [work.clone(), work]);
    assert_eq!(agent(&user, &id)["account"], "Work 1");
}

#[test]
fn a_child_session_takes_its_root_s_account() {
    let user = User::with_fake_claude();
    user.claude_script(json!({"turns": [
        {"when": "LEAD", "do": [{"mcp": {"tool": "agent_launch", "arguments": {"kind": "child",
            "title": "tests", "brief": "CHILD write the tests"}}}]}
    ]}));
    project(&user);
    let work = signed_in(&user, "claude-work");
    add(&user, "Work 1", &work);
    activate(&user, "Work 1");
    let root = session(&user, "hello");

    // The active account changes before the root launches its child.
    activate(&user, "Default");
    user.call("agent.send", json!({"agent": root, "message": "LEAD go"}))
        .unwrap();

    let child = || {
        user.call("agent.list", json!({})).unwrap()["agents"]
            .as_array()
            .unwrap()
            .iter()
            .find(|agent| agent["parent"] == root.as_str())
            .cloned()
    };
    eventually("the child", || child().is_some());
    let child = child().unwrap()["id"].as_str().unwrap().to_owned();
    assert_eq!(agent(&user, &child)["account"], "Work 1");
    eventually("the child's process", || user.claude_starts().len() == 2);
    let work = Some(work.to_str().unwrap().to_owned());
    assert_eq!(folders(&user), [work.clone(), work]);
}

#[test]
fn the_usage_page_splits_by_account() {
    let user = User::with_fake_claude();
    project(&user);
    let work = signed_in(&user, "claude-work");
    add(&user, "Work 1", &work);
    session(&user, "hello");
    activate(&user, "Work 1");
    session(&user, "hello");
    session(&user, "hello");

    let stats = user.call("usage.stats", json!({"by": "account"})).unwrap();

    assert_eq!(stats["by"], "account", "{stats}");
    let input: Vec<(String, u64)> = stats["groups"]
        .as_array()
        .unwrap()
        .iter()
        .map(|group| {
            (
                group["key"].as_str().unwrap().to_owned(),
                group["input"].as_u64().unwrap(),
            )
        })
        .collect();
    // Each turn of the fake used 100 input tokens: one on the first account, two on the other.
    assert_eq!(input, [("Default".into(), 100), ("Work 1".into(), 200)]);
}

#[test]
fn a_session_whose_account_is_not_signed_in_here_says_so_instead_of_starting() {
    let user = User::with_fake_claude();
    project(&user);
    let work = user.path("claude-work");
    std::fs::create_dir_all(&work).unwrap();
    add(&user, "Work 1", &work);
    activate(&user, "Work 1");

    let started = user
        .call("agent.run", json!({"project": "app", "message": "hello"}))
        .unwrap();

    let id = started["agent"]["id"].as_str().unwrap().to_owned();
    eventually("the session failed", || {
        agent(&user, &id)["state"] == "failed"
    });
    let why = agent(&user, &id)["state_reason"]
        .as_str()
        .unwrap()
        .to_owned();
    assert!(
        why.contains("this machine's Claude account Work 1 is not signed in"),
        "{why}"
    );
    assert!(user.claude_starts().is_empty());
}

/// Why adding an account of `folder` is refused.
fn refused_folder(user: &User, folder: &std::path::Path) -> String {
    let (_, message) = user
        .call(
            "provider.add_account",
            json!({"provider": "claude", "name": "Other", "folder": folder}),
        )
        .unwrap_err();
    message
}

#[test]
fn a_folder_in_a_project_a_workspace_or_flottille_s_own_or_another_account_s_is_refused() {
    let user = User::with_fake_claude();
    project(&user);
    // The project's workspaces in a folder of the user's, not in Flottille's data folder.
    let file = user.project_file("app");
    let text = std::fs::read_to_string(&file).unwrap();
    std::fs::write(
        &file,
        format!(
            "workspaces_root = \"{}\"\n{text}",
            user.path("work/app-work").display()
        ),
    )
    .unwrap();
    user.call("project.list", json!({})).unwrap();
    let made = user
        .call("workspace.create", json!({"project": "app", "name": "w"}))
        .unwrap();
    let workspace = PathBuf::from(made["folder"].as_str().unwrap());
    let work = signed_in(&user, "claude-work");
    add(&user, "Work 1", &work);

    for (folder, said) in [
        (user.path("work/app/.claude-work"), "is in the project app"),
        (
            workspace.join("claude"),
            "the workspaces of the project app",
        ),
        (
            user.path("data/flottille/claude"),
            "a folder of Flottille's own",
        ),
        (
            user.path("state/flottille/claude"),
            "a folder of Flottille's own",
        ),
        (work.clone(), "is the folder of the account Work 1 already"),
        // A folder holding a project or Flottille's own: the home, say.
        (user.path(""), "holds"),
        (user.path("work"), "holds the project app"),
        (
            user.path("home/.claude"),
            "is the folder of the account Default already",
        ),
    ] {
        let message = refused_folder(&user, &folder);
        assert!(message.contains(said), "{}: {message}", folder.display());
    }
    // A link is followed: to another account's folder, or into a project.
    std::os::unix::fs::symlink(&work, user.path("work-link")).unwrap();
    let message = refused_folder(&user, &user.path("work-link"));
    assert!(message.contains("account Work 1 already"), "{message}");
    std::os::unix::fs::symlink(user.path("work/app"), user.path("app-link")).unwrap();
    let message = refused_folder(&user, &user.path("app-link/claude"));
    assert!(message.contains("is in the project app"), "{message}");
    assert_eq!(accounts(&user).as_array().unwrap().len(), 2);

    // A folder through a link is kept where it leads.
    let real = signed_in(&user, "elsewhere/claude-other");
    std::os::unix::fs::symlink(user.path("elsewhere"), user.path("other-link")).unwrap();
    add(&user, "Other", &user.path("other-link/claude-other"));
    assert_eq!(accounts(&user)[2]["folder"], json!(real));
}

#[test]
fn a_sign_in_file_that_is_a_link_to_nothing_is_no_sign_in() {
    let user = User::with_fake_claude();
    let work = user.path("claude-work");
    std::fs::create_dir_all(&work).unwrap();
    std::os::unix::fs::symlink(user.path("nowhere"), work.join(".credentials.json")).unwrap();

    add(&user, "Work 1", &work);

    assert_eq!(accounts(&user)[1]["signed_in"], false);
}

#[test]
fn a_child_of_an_agent_of_before_the_accounts_stays_on_the_first_account() {
    let user = User::with_fake_claude();
    user.claude_script(json!({"turns": [
        {"when": "LEAD", "do": [{"mcp": {"tool": "agent_launch", "arguments": {"kind": "child",
            "title": "tests", "brief": "CHILD write the tests"}}}]}
    ]}));
    project(&user);
    let root = session(&user, "hello");
    // The root as a daemon of before kept it: no account.
    let store = rusqlite::Connection::open(user.path("state/flottille/flottille.db")).unwrap();
    store.busy_timeout(Duration::from_secs(10)).unwrap();
    store
        .execute(
            "UPDATE agents SET account = NULL WHERE id = ?1",
            rusqlite::params![root],
        )
        .unwrap();
    let work = signed_in(&user, "claude-work");
    add(&user, "Work 1", &work);
    activate(&user, "Work 1");

    user.call("agent.send", json!({"agent": root, "message": "LEAD go"}))
        .unwrap();

    let child = || {
        user.call("agent.list", json!({})).unwrap()["agents"]
            .as_array()
            .unwrap()
            .iter()
            .find(|agent| agent["parent"] == root.as_str())
            .cloned()
    };
    eventually("the child", || child().is_some());
    let child = child().unwrap()["id"].as_str().unwrap().to_owned();
    assert_eq!(agent(&user, &child)["account"], "Default");
}

#[test]
fn the_judge_runs_on_the_active_account() {
    let user = User::with_fake_claude();
    user.write_providers("[judge]\nprovider = \"claude\"\nmodel = \"haiku\"\n");
    user.claude_script(json!({"turns": [
        {"when": "WRITE", "do": [{"mcp": {"tool": "fs_write",
            "arguments": {"path": "notes.txt", "content": "made-up notes"}}}]}
    ]}));
    project(&user);
    let work = signed_in(&user, "claude-work");
    add(&user, "Work 1", &work);
    activate(&user, "Work 1");

    session(&user, "WRITE the notes");

    // The judge's own `claude`, in its folder of the state, not the project's.
    let judged = || {
        user.claude_starts().into_iter().find(|start| {
            start["cwd"]
                .as_str()
                .unwrap_or_default()
                .ends_with("/judge")
        })
    };
    eventually("the judge's start", || judged().is_some());
    assert_eq!(
        judged().unwrap()["env"]["CLAUDE_CONFIG_DIR"],
        work.to_str().unwrap()
    );
}

#[test]
fn an_account_in_use_cannot_be_removed_and_says_by_which_session() {
    let user = User::with_fake_claude();
    project(&user);
    let work = signed_in(&user, "claude-work");
    add(&user, "Work 1", &work);
    activate(&user, "Work 1");
    let id = session(&user, "hello");

    let (_, message) = user
        .call(
            "provider.remove_account",
            json!({"provider": "claude", "name": "Work 1"}),
        )
        .unwrap_err();

    assert!(message.contains("in use by"), "{message}");
    assert!(message.contains(&id), "{message}");
    assert_eq!(accounts(&user).as_array().unwrap().len(), 2);
    // Once the session ended, it goes.
    user.call("agent.stop", json!({"agent": id})).unwrap();
    eventually("the session ended", || {
        agent(&user, &id)["state"] == "ended"
    });
    user.call(
        "provider.remove_account",
        json!({"provider": "claude", "name": "Work 1"}),
    )
    .unwrap();
}

#[test]
fn the_compactor_and_the_reading_of_the_models_run_on_the_active_account() {
    // The sessions on OpenCode, the compactor and the reading of Claude's models on Claude,
    // each standing on a fake ACP agent that records the folder it was given.
    // The daemon of a test reads the models only where the test asks for it.
    let user = User::with_fake_providers().with_env("FLOTTILLE_TEST_LIST_MODELS", "1");
    let work = signed_in(&user, "claude-work");
    // Chosen before the daemon starts: its first reading of the models already runs on it.
    user.write_providers(&format!(
        "[opencode]\nenabled = true\n\n[claude]\naccount = \"Work 1\"\n\n\
         [[claude.accounts]]\nname = \"Work 1\"\nfolder = \"{}\"\n",
        work.display()
    ));
    std::fs::write(
        user.path("config/flottille/compaction.toml"),
        "[compactor]\nprovider = \"claude\"\n",
    )
    .unwrap();
    let details = "the form posts to the API and shows its errors. ".repeat(60);
    user.provider_script(
        "opencode",
        json!({"turns": [{"when": "FULL", "times": 1, "do": [{"say": details},
            {"usage": {"used": 150_000, "size": 200_000}}]}]}),
    );
    user.provider_script(
        "claude",
        json!({"turns": [{"when": "", "do": [{"say": "## Goal\nThe form."}]}]}),
    );
    project(&user);
    eventually("Claude's models read", || {
        user.call("provider.list", json!({})).unwrap()["providers"][0]["models"].is_array()
    });

    let id = user
        .call(
            "agent.run",
            json!({"project": "app", "provider": "opencode", "message": "add the form FULL"}),
        )
        .unwrap()["agent"]["id"]
        .as_str()
        .unwrap()
        .to_owned();

    eventually("the compaction", || {
        user.call("agent.show", json!({"agent": id})).unwrap()["events"]
            .as_array()
            .unwrap()
            .iter()
            .any(|event| event["name"] == "agent.compacted")
    });
    let folders: Vec<Value> = user
        .provider_received("claude")
        .iter()
        .filter(|entry| entry["started"] == true)
        .map(|entry| entry["env"]["CLAUDE_CONFIG_DIR"].clone())
        .collect();
    // The reading of the models, then the compactor: each on the active account.
    assert!(folders.len() >= 2, "{folders:?}");
    for folder in &folders {
        assert_eq!(folder, work.to_str().unwrap(), "{folders:?}");
    }
}

#[test]
fn an_account_a_bot_runs_on_cannot_be_removed() {
    let user = User::with_fake_claude();
    project(&user);
    let work = signed_in(&user, "claude-work");
    add(&user, "Work 1", &work);
    activate(&user, "Work 1");
    let made = user
        .call(
            "bot.create",
            json!({"name": "Ada", "look": {"colour": "#3b82f6"}}),
        )
        .unwrap();
    let id = made["bot"]["id"].as_str().unwrap().to_owned();

    let (_, message) = user
        .call(
            "provider.remove_account",
            json!({"provider": "claude", "name": "Work 1"}),
        )
        .unwrap_err();

    assert!(message.contains("in use by"), "{message}");
    assert!(message.contains(&id), "{message}");
}

/// The limits `provider.list` gives of Claude's account.
fn limits(user: &User) -> Value {
    let listed = user.call("provider.list", json!({})).unwrap();
    listed["providers"]
        .as_array()
        .unwrap()
        .iter()
        .find(|provider| provider["name"] == "claude")
        .unwrap()["limits"]
        .clone()
}

#[test]
fn the_usage_windows_shown_are_the_active_account_s() {
    let user = User::with_fake_claude();
    let resets = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs()
        + 86_400;
    let used = |share: f64| {
        json!({"rate_limit": {"status": "allowed",
            "unifiedWindows": {"seven_day": {"utilization": share, "resetsAt": resets}}}})
    };
    user.claude_script(json!({"turns": [
        {"when": "first-account", "do": [used(0.2), {"say": "Done"}]},
        {"when": "second-account", "do": [used(0.8), {"say": "Done"}]},
    ]}));
    project(&user);
    let of = |percent: u64| json!([{"minutes": 10_080, "used_percent": percent, "resets_at": resets * 1000}]);
    let folder = signed_in(&user, "claude-work");
    add(&user, "Work 1", &folder);
    session(&user, "first-account");
    assert_eq!(limits(&user), of(20));

    // Another account chosen: the first one's are not its own.
    activate(&user, "Work 1");
    assert_eq!(limits(&user), Value::Null);
    let work = session(&user, "second-account");
    assert_eq!(limits(&user), of(80));
    activate(&user, "Default");
    assert_eq!(limits(&user), of(20));

    // An account removed, then another added under its name: the limits were the first's.
    user.call("agent.stop", json!({"agent": work})).unwrap();
    eventually("the session is stopped", || {
        user.call(
            "provider.remove_account",
            json!({"provider": "claude", "name": "Work 1"}),
        )
        .is_ok()
    });
    add(&user, "Work 1", &signed_in(&user, "claude-other"));
    activate(&user, "Work 1");
    assert_eq!(limits(&user), Value::Null);
}

#[test]
fn the_limit_of_one_account_holds_no_session_of_another() {
    let user = User::with_fake_claude();
    user.claude_script(json!({"turns": [
        {"when": "first-account", "do": [{"limit": "five_hour"}]},
        {"when": "second-account", "do": [{"say": "Done"}]},
    ]}));
    project(&user);
    let folder = signed_in(&user, "claude-work");
    add(&user, "Work 1", &folder);
    let shown = |id: &str| user.call("agent.show", json!({"agent": id})).unwrap()["agent"].clone();
    let limited = session(&user, "first-account");
    eventually("its limit", || shown(&limited)["quota"].is_object());

    activate(&user, "Work 1");
    let other = session(&user, "second-account");
    eventually("its turn", || shown(&other)["state"] == "idle");

    std::thread::sleep(Duration::from_secs(6));
    assert!(shown(&other)["quota"].is_null());
    assert!(shown(&limited)["quota"].is_object(), "nor lifts it");
}
