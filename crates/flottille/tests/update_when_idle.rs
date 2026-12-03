//! The scenarios of #1572: with **Install when idle** (`check = "install"` in `updates.toml`) the
//! daemon downloads each new build of its channel as soon as it sees it and restarts to apply it
//! once nothing would be cut: no agent's turn, no run of an agent, no setup step, no download. A
//! session that only waits for its user does not hold it back. `flottille update --when-idle`
//! asks the same restart once, `--auto` writes the setting. The releases are a local server
//! standing for GitHub, the binary a link to the real one in a folder of its own, the agents the
//! fake ACP agent: nothing reaches the network and nothing touches `~/.local/bin`.

use crate::common;
use crate::common::mcp::{Mcp, server_of};
use crate::release::{Releases, installed};
use crate::update_staged::{
    NEWER, newer_stable, requests, runs_from, runs_the_daemon, shown_until, staging, start_through,
    with_a_long_turn,
};

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use common::User;
use serde_json::{Value, json};

/// The setting's file of `user`.
fn updates_toml(user: &User) -> PathBuf {
    user.path("config/flottille/updates.toml")
}

/// A program standing for a newer build that runs the daemon, as `runs_the_daemon`'s does, but
/// that turns the check off first: the build it stands for is the same binary, which would see
/// the newer build again and install it once more.
fn installed_once(user: &User, dir: &Path, marker: &Path) -> PathBuf {
    let path = dir.join("flottille-newer");
    std::fs::write(
        &path,
        format!(
            "#!/bin/sh\necho \"$*\" >> '{}'\nprintf 'check = \"never\"\\n' > '{}'\nexec '{}' \"$@\"\n",
            marker.display(),
            updates_toml(user).display(),
            env!("CARGO_BIN_EXE_flottille")
        ),
    )
    .unwrap();
    std::fs::set_permissions(&path, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
    path
}

fn eventually(what: &str, mut check: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(30);
    while !check() {
        assert!(Instant::now() < deadline, "{what} never happened");
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn add_project(user: &User) {
    user.call(
        "project.add",
        json!({"folder": user.path("work/app"), "name": "app"}),
    )
    .unwrap();
}

/// Turns Install when idle on, as the window's choice does.
fn install_when_idle(user: &User) {
    user.call("update.set", json!({"check": "install"}))
        .unwrap();
}

/// What waits, held back: the build is staged, the restart asked once idle, and nothing has
/// restarted for a while.
fn held_back(user: &User, marker: &Path) {
    let shown = shown_until(user, "the build staged", |shown| shown["staged"] == NEWER);
    assert_eq!(shown["check"], "install", "{shown}");
    assert_eq!(shown["restart"], "idle", "{shown}");
    std::thread::sleep(Duration::from_millis(1500));
    assert!(!marker.exists(), "nothing restarts while work goes on");
}

#[test]
fn install_when_idle_downloads_a_new_build_when_it_is_seen() {
    let releases = Releases::serve();
    let programs = tempfile::tempdir().unwrap();
    let user = User::with_fake_agent().with_env("FLOTTILLE_RELEASES", &releases.api());
    user.fake_script(json!({"turns": [{"when": "work long", "do": [{"wait": 60000}]}]}));
    user.git_init(&user.path("work/app"));
    user.git(
        &user.path("work/app"),
        &["commit", "--quiet", "--allow-empty", "-m", "start"],
    );
    let marker = user.path("started");
    newer_stable(&releases, &installed_once(&user, programs.path(), &marker));
    let binary = installed();
    runs_from(&start_through(&user, &binary), &binary);
    add_project(&user);
    user.call(
        "agent.start",
        json!({"project": "app", "message": "work long"}),
    )
    .unwrap();
    eventually("the agent's turn", || {
        user.status()["agents"]["running"] == 1
    });

    install_when_idle(&user);

    // Downloaded with no click, the same download as Download: staged beside the binary.
    held_back(&user, &marker);
    assert!(
        requests(&releases).iter().any(|p| p.contains("/download/")),
        "{:?}",
        requests(&releases)
    );
    assert!(staging(&binary).join("staged.json").is_file());
}

#[test]
fn install_when_idle_restarts_once_no_turn_and_no_run_goes_on() {
    let releases = Releases::serve();
    let programs = tempfile::tempdir().unwrap();
    let user = with_a_long_turn(&releases);
    // Long enough for the download to end first.
    user.fake_script(
        json!({"turns": [{"when": "work long", "do": [{"wait": 8000}, {"say": "done"}]}]}),
    );
    let marker = user.path("started");
    newer_stable(&releases, &installed_once(&user, programs.path(), &marker));
    let binary = installed();
    runs_from(&start_through(&user, &binary), &binary);
    add_project(&user);
    user.call(
        "agent.start",
        json!({"project": "app", "message": "work long"}),
    )
    .unwrap();
    eventually("the agent's turn", || {
        user.status()["agents"]["running"] == 1
    });

    install_when_idle(&user);

    shown_until(&user, "the build staged", |shown| shown["staged"] == NEWER);
    assert!(!marker.exists(), "nothing restarts while the turn goes on");
    eventually("the restart", || marker.exists());
    assert_eq!(std::fs::read_to_string(&marker).unwrap().trim(), "daemon");
    assert!(!staging(&binary).exists(), "the build was applied");
    assert_eq!(user.status()["agents"]["running"], 0);
}

/// A task `seed` that runs until the test writes `seeded` in its folder, in the project `app`'s
/// workspace `w`, and the session of an agent there, its turn ended: its id, its MCP session,
/// the workspace's folder.
fn seeding(user: &User) -> (String, Mcp, PathBuf) {
    use std::os::unix::fs::PermissionsExt;
    let folder = user.path("work/app");
    user.git_init(&folder);
    std::fs::write(folder.join("README.md"), "app\n").unwrap();
    user.git(&folder, &["add", "."]);
    user.git(&folder, &["commit", "--quiet", "-m", "start"]);
    let remote = user.path("remotes/app.git");
    user.git(
        &user.path(""),
        &["init", "--quiet", "--bare", remote.to_str().unwrap()],
    );
    user.git(
        &folder,
        &["remote", "add", "origin", remote.to_str().unwrap()],
    );
    user.git(&folder, &["push", "--quiet", "origin", "main"]);
    add_project(user);
    let file = user.project_file("app");
    let mut text = std::fs::read_to_string(&file).unwrap();
    text.push_str("\n[commands.seed]\nline = \"./seed.sh\"\n");
    std::fs::write(&file, text).unwrap();
    let workspace = user
        .call("workspace.create", json!({"project": "app", "name": "w"}))
        .unwrap();
    let workspace = PathBuf::from(workspace["folder"].as_str().unwrap());
    eventually("the workspace", || {
        user.call("workspace.show", json!({"project": "app", "name": "w"}))
            .unwrap()["state"]
            == "ready"
    });
    let seed = workspace.join("seed.sh");
    std::fs::write(
        &seed,
        "#!/bin/sh\necho seeding\nwhile [ ! -f seeded ]; do sleep 0.1; done\necho seeded\n",
    )
    .unwrap();
    std::fs::set_permissions(&seed, std::fs::Permissions::from_mode(0o755)).unwrap();
    let opened = user.received_requests("session/new").len();
    let agent = user
        .call(
            "agent.run",
            json!({"project": "app", "workspace": "w", "message": "hello"}),
        )
        .unwrap()["agent"]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let (url, authorization) = server_of(user, opened);
    (agent, Mcp::initialize(&url, &authorization), workspace)
}

#[test]
fn a_running_command_holds_the_update_back() {
    let releases = Releases::serve();
    let programs = tempfile::tempdir().unwrap();
    let user = User::with_fake_agent().with_env("FLOTTILLE_RELEASES", &releases.api());
    let marker = user.path("started");
    newer_stable(&releases, &installed_once(&user, programs.path(), &marker));
    let binary = installed();
    runs_from(&start_through(&user, &binary), &binary);
    let (agent, mcp, workspace) = seeding(&user);
    // The call gives up after a second; the run goes on past it, and its turn ends.
    let answer = mcp.call("run", json!({"task": "seed", "timeout": 1}));
    assert!(answer.text.contains("it keeps going"), "{}", answer.text);
    eventually("the turn's end", || {
        user.call("agent.show", json!({"agent": agent})).unwrap()["agent"]["state"] == "idle"
    });

    install_when_idle(&user);

    held_back(&user, &marker);
    std::fs::write(workspace.join("seeded"), "").unwrap();
    eventually("the restart once the run ended", || marker.exists());
}

#[test]
fn a_session_waiting_for_the_user_does_not_hold_the_update_back() {
    let releases = Releases::serve();
    let programs = tempfile::tempdir().unwrap();
    let user = with_a_long_turn(&releases);
    let marker = user.path("started");
    newer_stable(&releases, &installed_once(&user, programs.path(), &marker));
    let binary = installed();
    runs_from(&start_through(&user, &binary), &binary);
    add_project(&user);
    // Its turn ends at once; its process is kept while it waits for its user.
    let agent = user
        .call("agent.start", json!({"project": "app", "message": "hello"}))
        .unwrap()["agent"]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    eventually("the turn's end", || {
        user.call("agent.show", json!({"agent": agent})).unwrap()["agent"]["state"] == "idle"
    });
    assert_eq!(
        user.call("update.show", json!({})).unwrap()["stops"][0]["id"],
        agent.as_str(),
        "its process is kept"
    );

    install_when_idle(&user);

    eventually("the restart", || marker.exists());
    assert!(!staging(&binary).exists(), "the build was applied");
}

#[test]
fn check_only_downloads_nothing() {
    let releases = Releases::serve();
    let programs = tempfile::tempdir().unwrap();
    let user = User::new().with_env("FLOTTILLE_RELEASES", &releases.api());
    let marker = user.path("started");
    newer_stable(&releases, &runs_the_daemon(programs.path(), &marker));
    let binary = installed();
    runs_from(&start_through(&user, &binary), &binary);

    user.call("update.set", json!({"check": "automatically"}))
        .unwrap();

    let shown = shown_until(&user, "the check", |shown| shown["latest"] == NEWER);
    assert_eq!(shown["check"], "automatically");
    std::thread::sleep(Duration::from_millis(1500));
    let shown = user.call("update.show", json!({})).unwrap();
    assert_eq!(shown["staged"], Value::Null, "{shown}");
    assert_eq!(shown["downloading"], Value::Null, "{shown}");
    assert!(
        !requests(&releases).iter().any(|p| p.contains("/download/")),
        "{:?}",
        requests(&releases)
    );
    assert!(!marker.exists());
}

#[test]
fn update_when_idle_from_the_command_line_restarts_once_idle() {
    let releases = Releases::serve();
    let programs = tempfile::tempdir().unwrap();
    let user = with_a_long_turn(&releases);
    // Long enough for the download to end first.
    user.fake_script(
        json!({"turns": [{"when": "work long", "do": [{"wait": 8000}, {"say": "done"}]}]}),
    );
    let marker = user.path("started");
    newer_stable(&releases, &runs_the_daemon(programs.path(), &marker));
    let binary = installed();
    runs_from(&start_through(&user, &binary), &binary);
    add_project(&user);
    user.call(
        "agent.start",
        json!({"project": "app", "message": "work long"}),
    )
    .unwrap();
    eventually("the agent's turn", || {
        user.status()["agents"]["running"] == 1
    });

    let output = user
        .command_through(&binary, &["update", "--when-idle"])
        .output()
        .unwrap();

    assert!(output.status.success(), "{output:?}");
    let said = String::from_utf8_lossy(&output.stdout);
    assert!(said.contains(&format!("{NEWER} is staged")), "{said}");
    assert!(said.contains("once no agent works"), "{said}");
    assert_eq!(
        user.call("update.show", json!({})).unwrap()["restart"],
        "idle"
    );
    assert!(!marker.exists(), "nothing restarts while the agent works");
    eventually("the restart", || marker.exists());
    assert!(!staging(&binary).exists(), "the build was applied");
    // Once: the setting was not changed.
    assert_eq!(
        std::fs::read_to_string(updates_toml(&user)).unwrap(),
        "check = \"never\"\n"
    );
}

#[test]
fn updates_toml_install_is_read_and_a_bad_value_means_never() {
    let releases = Releases::serve();
    let user = User::new().with_env("FLOTTILLE_RELEASES", &releases.api());
    std::fs::write(updates_toml(&user), "check = \"install\"\n").unwrap();

    assert_eq!(
        user.call("update.show", json!({})).unwrap()["check"],
        "install"
    );

    std::fs::write(updates_toml(&user), "check = \"weekly\"\n").unwrap();
    let shown = user.call("update.show", json!({})).unwrap();
    assert_eq!(shown["check"], "never", "{shown}");
    let why = shown["failed"].as_str().unwrap_or_default();
    assert!(why.contains("\"install\""), "{shown}");
}

#[test]
fn update_auto_writes_the_setting() {
    let releases = Releases::serve();
    let user = User::new().with_env("FLOTTILLE_RELEASES", &releases.api());
    let auto = |value: &str| {
        let output = user.run(&["update", "--auto", value]);
        assert!(output.status.success(), "{output:?}");
        std::fs::read_to_string(updates_toml(&user)).unwrap()
    };

    assert_eq!(auto("install"), "check = \"install\"\n");
    assert_eq!(
        user.call("update.show", json!({})).unwrap()["check"],
        "install"
    );
    assert_eq!(auto("check"), "check = \"automatically\"\n");
    assert_eq!(auto("never"), "check = \"never\"\n");
    assert!(!user.run(&["update", "--auto", "weekly"]).status.success());
}
