//! The scenarios of #2140: a command of an agent's message the user runs (`run.start`,
//! `docs/tools.md`, "Tasks and runs"). It is a run of the conversation's agent, which reads it and
//! is told of its end, in the user's own environment, with no card and no shell. The agents are
//! fake ACP agents, in throwaway repositories and temporary XDG folders.

use crate::common;

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use common::User;
use common::mcp::{Mcp, server_of};
use serde_json::{Value, json};

/// The display the user's desktop session would give the daemon: no socket is behind it.
const DISPLAY: &str = "wayland-of-the-test";

fn user() -> User {
    User::with_fake_agent().with_env("WAYLAND_DISPLAY", DISPLAY)
}

fn eventually(what: &str, mut check: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(20);
    while !check() {
        assert!(Instant::now() < deadline, "{what} never happened");
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn script(folder: &Path, name: &str, text: &str) {
    let path = folder.join(name);
    std::fs::write(&path, text).unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
}

/// The project `app` over a throwaway repository, its workspace `w` holding the scripts, and an
/// agent's session there, idle: its id, its MCP session and the workspace's folder.
fn session(user: &User) -> (String, Mcp, PathBuf) {
    let folder = user.path("work/app");
    user.git_init(&folder);
    std::fs::write(folder.join("README.md"), "app\n").unwrap();
    user.git(&folder, &["add", "."]);
    user.git(&folder, &["commit", "--quiet", "-m", "start"]);
    user.call("project.add", json!({"folder": folder, "name": "app"}))
        .unwrap();
    let workspace = user
        .call(
            "workspace.create",
            json!({"project": "app", "name": "w", "offline": true}),
        )
        .unwrap();
    assert_eq!(workspace["state"], "ready", "{workspace}");
    let workspace = PathBuf::from(workspace["folder"].as_str().unwrap());
    // Named as the desktop's opener, which the gate refuses an agent: it says what it sees.
    script(
        &workspace,
        "xdg-open",
        "#!/bin/sh\necho \"opened $1 on $WAYLAND_DISPLAY\"\n",
    );
    script(
        &workspace,
        "leaves.sh",
        "#!/bin/sh\n(while :; do echo still here; sleep 0.1; done) &\necho $! > left.pid\n",
    );
    script(
        &workspace,
        "server.sh",
        "#!/bin/sh\necho listening\nexec sleep 300\n",
    );
    let opened = user.received_requests("session/new").len();
    let answer = user
        .call(
            "agent.run",
            json!({"project": "app", "workspace": "w", "message": "hello"}),
        )
        .unwrap();
    let id = answer["agent"]["id"].as_str().unwrap().to_owned();
    let (url, authorization) = server_of(user, opened);
    eventually("the first turn", || {
        user.call("agent.show", json!({"agent": id})).unwrap()["agent"]["state"] == "idle"
    });
    (id, Mcp::initialize(&url, &authorization), workspace)
}

fn started(user: &User, agent: &str, line: &str) -> Value {
    user.call("run.start", json!({"agent": agent, "line": line}))
        .unwrap()["run"]
        .clone()
}

/// The first prompt the agent was sent that holds every part.
fn prompted(user: &User, parts: &[&str]) -> String {
    let mut found = None;
    eventually(&format!("a prompt with {parts:?}"), || {
        found = user
            .received_requests("session/prompt")
            .iter()
            .map(|request| request["params"]["prompt"][0]["text"].to_string())
            .find(|prompt| parts.iter().all(|part| prompt.contains(part)));
        found.is_some()
    });
    found.unwrap()
}

fn output(user: &User, run: &str) -> Value {
    user.call("run.output", json!({"run": run})).unwrap()
}

fn alive(pid: &str) -> bool {
    std::fs::read_to_string(format!("/proc/{pid}/stat")).is_ok_and(|stat| {
        !stat
            .rsplit_once(')')
            .unwrap()
            .1
            .trim_start()
            .starts_with('Z')
    })
}

#[test]
fn a_line_the_user_runs_is_a_run_of_the_agent_which_is_told_of_its_end() {
    let user = user();
    let (agent, mcp, workspace) = session(&user);

    let run = started(&user, &agent, "./xdg-open proto.html");

    let id = run["run"].as_str().unwrap();
    assert_eq!(run["agent"], agent.as_str(), "{run}");
    assert_eq!(run["by_user"], true, "{run}");
    assert_eq!(
        Path::new(run["folder"].as_str().unwrap()),
        workspace.canonicalize().unwrap()
    );
    prompted(
        &user,
        &[
            "[flottille:command-ended]",
            &format!("The user ran `./xdg-open proto.html` (run {id})"),
            "exited with code 0",
            "opened proto.html",
        ],
    );
    let read = mcp.call("run_status", json!({"run": id}));
    assert!(
        !read.error && read.text.contains("opened proto.html"),
        "{}",
        read.text
    );
    let list = mcp.call("run_status", json!({}));
    assert!(list.text.contains("run by the user"), "{}", list.text);
    let listed = user
        .call("run.list", json!({"tree": agent, "ended": true}))
        .unwrap();
    assert_eq!(listed["commands"][0]["run"], id, "{listed}");
    assert_eq!(listed["commands"][0]["by_user"], true, "{listed}");
}

#[test]
fn a_line_the_user_runs_is_in_their_desktop_session_with_no_card() {
    let user = user();
    let (agent, ..) = session(&user);

    let run = started(&user, &agent, "./xdg-open proto.html");

    let id = run["run"].as_str().unwrap();
    eventually("its end", || output(&user, id)["state"] == "exited");
    assert_eq!(
        output(&user, id)["output"],
        format!("opened proto.html on {DISPLAY}")
    );
    let asked = user.call("approval.list", json!({})).unwrap();
    assert_eq!(asked["requests"], json!([]), "{asked}");
}

#[test]
fn a_line_with_shell_syntax_is_refused_and_nothing_runs() {
    let user = user();
    let (agent, ..) = session(&user);

    for line in [
        "./xdg-open a | cat",
        "./xdg-open a && ./xdg-open b",
        "./xdg-open a\n./xdg-open b",
        "./xdg-open $HOME",
        "sh -c './xdg-open a | cat'",
        "",
    ] {
        let (code, why) = user
            .call("run.start", json!({"agent": agent, "line": line}))
            .unwrap_err();
        assert_eq!(code, "refused", "{line:?}: {why}");
    }
    let listed = user.call("run.list", json!({"ended": true})).unwrap();
    assert_eq!(listed["commands"], json!([]));
}

#[test]
fn a_command_that_shows_a_masked_secret_is_refused() {
    let user = user();
    let (agent, ..) = session(&user);

    let (code, why) = user
        .call(
            "run.start",
            json!({"agent": agent, "line": "./xdg-open [masked]"}),
        )
        .unwrap_err();

    assert_eq!(code, "refused");
    assert!(why.contains("secret"), "{why}");
}

#[test]
fn what_a_line_of_the_user_left_open_stays_once_it_ended() {
    let user = user();
    let (agent, _, workspace) = session(&user);

    let run = started(&user, &agent, "./leaves.sh");

    let id = run["run"].as_str().unwrap();
    eventually("its end", || output(&user, id)["state"] == "exited");
    let pid = std::fs::read_to_string(workspace.join("left.pid")).unwrap();
    // It goes on writing: a closed pipe would end it.
    std::thread::sleep(Duration::from_millis(600));
    let left = alive(pid.trim());
    let _ = std::process::Command::new("kill").arg(pid.trim()).status();
    assert!(left, "what the user opened was ended with the line");
}

#[test]
fn a_line_of_the_user_is_stopped_and_restarted_as_theirs() {
    let user = user();
    let (agent, ..) = session(&user);
    let run = started(&user, &agent, "./server.sh");
    let first = run["run"].as_str().unwrap();

    let new = user.call("run.restart", json!({"run": first})).unwrap()["run"].clone();

    assert_eq!(new["by_user"], true, "{new}");
    assert_eq!(new["agent"], agent.as_str(), "{new}");
    let second = new["run"].as_str().unwrap();
    let stopped = user.call("run.stop", json!({"run": second})).unwrap();
    assert_eq!(stopped["run"]["state"], "stopped", "{stopped}");
    prompted(
        &user,
        &[
            &format!("(run {second})"),
            "The user ran",
            "stopped by the user",
        ],
    );
}

#[test]
fn a_line_is_not_run_in_a_session_that_ended() {
    let user = user();
    let (agent, ..) = session(&user);
    user.call("agent.stop", json!({"agent": agent})).unwrap();
    eventually("its end", || {
        user.call("agent.show", json!({"agent": agent})).unwrap()["agent"]["state"] == "ended"
    });

    let (code, why) = user
        .call("run.start", json!({"agent": agent, "line": "./xdg-open a"}))
        .unwrap_err();

    assert_eq!(code, "refused");
    assert!(why.contains("ended"), "{why}");
}

#[test]
fn a_line_of_a_bot_s_message_runs_in_the_user_s_home_and_wakes_the_bot() {
    let user = user();
    let bot = user
        .call(
            "bot.create",
            json!({"name": "Ada", "look": {"colour": "#4f8cf7"}, "mode": "ask"}),
        )
        .unwrap()["bot"]["id"]
        .as_str()
        .unwrap()
        .to_owned();

    let run = started(&user, &bot, "pwd");

    let id = run["run"].as_str().unwrap();
    assert_eq!(run["agent"], bot.as_str(), "{run}");
    eventually("its end", || output(&user, id)["state"] == "exited");
    let home = user.path("home").canonicalize().unwrap();
    assert_eq!(output(&user, id)["output"], home.to_str().unwrap());
    prompted(&user, &["The user ran `pwd`", "exited with code 0"]);
    let again = user.call("run.restart", json!({"run": id})).unwrap();
    assert_eq!(again["run"]["by_user"], true, "{again}");
}
