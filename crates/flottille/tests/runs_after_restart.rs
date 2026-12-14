//! The scenarios of #1886: the runs a daemon stopped when it stopped, or that its cleanup marked
//! interrupted after a crash, are told at the next start to the agents that started them, and
//! those of a task that asks (`restart_after_stop`) are started again (`docs/tools.md`, "Runs are
//! records"; `docs/projects.md`, "Tasks"). The agent's runs go through the fake agent's MCP
//! session, the user's through `task.run`, on a throwaway repository and temporary XDG folders.

use crate::common;

use std::path::PathBuf;
use std::time::{Duration, Instant};

use common::User;
use common::mcp::{Answer, Mcp, server_of};
use serde_json::{Value, json};

const TASKS: &str = r#"
[tasks."api:dev"]
line = "tools/api"
serve = true
ready = { line = "listening" }
params = [{ name = "mode", kind = "choice", values = ["fast", "slow"], flag = "--mode", optional = true }]

[tasks."web:dev"]
line = "tools/api web"
serve = true
restart_after_stop = true
ready = { line = "listening" }
params = [{ name = "mode", kind = "choice", values = ["fast", "slow"], flag = "--mode", optional = true }]
"#;

/// A project `app`, one repository holding the fake server, with the tasks of `TASKS`.
fn project(user: &User) -> PathBuf {
    let folder = user.path("work/app");
    user.git_init(&folder);
    let path = folder.join("tools/api");
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, "#!/bin/sh\necho \"listening $*\"\nexec sleep 300\n").unwrap();
    std::fs::set_permissions(&path, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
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
    user.call("project.add", json!({"folder": folder, "name": "app"}))
        .unwrap();
    let file = user.project_file("app");
    let mut text = std::fs::read_to_string(&file).unwrap();
    text.push_str(TASKS);
    std::fs::write(&file, text).unwrap();
    folder
}

fn eventually(what: &str, mut check: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(20);
    while !check() {
        assert!(Instant::now() < deadline, "{what} never happened");
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// A session working in the workspace `w`, its setup done: its id and MCP session. An agent's
/// server in `main` would be held for the user.
fn session(user: &User) -> (String, Mcp) {
    user.call("workspace.create", json!({"project": "app", "name": "w"}))
        .unwrap();
    eventually("the setup's end", || {
        user.call("workspace.show", json!({"project": "app", "name": "w"}))
            .unwrap()["state"]
            != "preparing"
    });
    let opened = user.received_requests("session/new").len();
    let answer = user
        .call(
            "agent.run",
            json!({"project": "app", "workspace": "w", "message": "hello"}),
        )
        .unwrap();
    let id = answer["agent"]["id"].as_str().unwrap().to_owned();
    let (url, authorization) = server_of(user, opened);
    (id, Mcp::initialize(&url, &authorization))
}

fn done(answer: Answer) -> String {
    assert!(!answer.error, "an error: {}", answer.text);
    answer.text
}

/// The id of the run an answer of `run` names.
fn run_id(text: &str) -> String {
    text.strip_prefix("run ")
        .and_then(|rest| rest.split(':').next())
        .unwrap_or_else(|| panic!("no run in {text}"))
        .to_owned()
}

/// The runs of the project, every agent's and the user's, those that ended too.
fn runs(user: &User) -> Vec<Value> {
    user.call("run.list", json!({"project": "app", "ended": true}))
        .unwrap()["commands"]
        .as_array()
        .unwrap()
        .clone()
}

fn run_of(user: &User, id: &str) -> Value {
    runs(user)
        .into_iter()
        .find(|run| run["run"] == id)
        .unwrap_or_else(|| panic!("{id} is not listed"))
}

/// The runs of `task` going on.
fn going(user: &User, task: &str) -> Vec<Value> {
    runs(user)
        .into_iter()
        .filter(|run| run["name"] == task && run["state"] == "running")
        .collect()
}

fn prompts(user: &User) -> Vec<String> {
    user.received_requests("session/prompt")
        .iter()
        .filter_map(|p| p["params"]["prompt"][0]["text"].as_str().map(str::to_owned))
        .collect()
}

/// The first prompt the fake agent was sent holding every one of `parts`, once one was.
fn prompted(user: &User, parts: &[&str]) -> String {
    let mut found = None;
    eventually(&format!("a prompt with {parts:?}"), || {
        found = prompts(user)
            .into_iter()
            .find(|p| parts.iter().all(|part| p.contains(part)));
        found.is_some()
    });
    found.unwrap()
}

/// How many prompts hold `part`.
fn told(user: &User, part: &str) -> usize {
    prompts(user).iter().filter(|p| p.contains(part)).count()
}

/// The user's run of a task in `main`: its id.
fn user_runs(user: &User, task: &str) -> String {
    user.call("task.run", json!({"project": "app", "name": task}))
        .unwrap()["run"]
        .as_str()
        .unwrap()
        .to_owned()
}

/// Stops the daemon as the user does; the next call starts another.
fn stop_daemon(user: &User) {
    let stop = user.run(&["daemon", "stop"]);
    assert!(
        stop.status.success(),
        "{}",
        String::from_utf8_lossy(&stop.stderr)
    );
}

/// Kills the daemon, as a crash would, and waits for it to be gone.
fn kill_daemon(user: &User) {
    let daemon = user.status()["pid"].as_u64().unwrap();
    // SAFETY: kill has no memory precondition.
    unsafe { libc::kill(daemon as i32, libc::SIGKILL) };
    let deadline = Instant::now() + Duration::from_secs(10);
    while std::path::Path::new(&format!("/proc/{daemon}")).exists() {
        assert!(Instant::now() < deadline, "the daemon did not die");
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// The new run a delivery names: `… was started again as run <id>`.
fn started_again_in(text: &str) -> String {
    let (_, after) = text
        .split_once("was started again as run ")
        .unwrap_or_else(|| panic!("not started again: {text}"));
    after
        .split(|c: char| !c.is_ascii_alphanumeric() && c != '-' && c != '_')
        .next()
        .unwrap()
        .to_owned()
}

#[test]
fn a_served_task_s_run_stopped_by_flottille_is_told_to_its_agent_with_how_to_start_it_again() {
    let user = User::with_fake_agent();
    project(&user);
    let (_, mcp) = session(&user);
    let run = run_id(&done(mcp.call(
        "run",
        json!({"task": "api:dev", "params": {"mode": "slow"}}),
    )));

    stop_daemon(&user);
    user.status();

    let delivery = prompted(
        &user,
        &["[flottille:command-ended]", &format!("run {run}:")],
    );
    assert!(
        delivery.contains("api:dev was stopped when Flottille stopped (stopped), at "),
        "{delivery}"
    );
    assert!(
        delivery.contains(r#"Start it again: run {"task": "api:dev", "params": {"mode": "slow"}}"#),
        "{delivery}"
    );
    assert_eq!(run_of(&user, &run)["state"], "interrupted");
    assert!(going(&user, "api:dev").is_empty(), "not started again");
    // Once, however many times the daemon starts again.
    stop_daemon(&user);
    user.status();
    std::thread::sleep(Duration::from_millis(800));
    assert_eq!(
        told(&user, &format!("run {run}:")),
        1,
        "{:?}",
        prompts(&user)
    );
}

#[test]
fn a_task_that_asks_is_started_again_for_its_agent_with_its_values_and_notify() {
    let user = User::with_fake_agent();
    project(&user);
    let (agent, mcp) = session(&user);
    let first = run_id(&done(mcp.call(
        "run",
        json!({"task": "web:dev", "params": {"mode": "slow"}, "notify": "ready"}),
    )));
    prompted(&user, &["[flottille:command-ready]", &first]);

    stop_daemon(&user);
    user.status();

    let delivery = prompted(&user, &[&format!("run {first}:"), "was started again"]);
    assert!(
        delivery.contains("web:dev was stopped when Flottille stopped (stopped), at "),
        "{delivery}"
    );
    let second = started_again_in(&delivery);
    assert_ne!(second, first);
    let new = run_of(&user, &second);
    assert_eq!(new["state"], "running", "{new}");
    assert_eq!(new["agent"], agent, "still its agent's: {new}");
    assert_eq!(new["line"], "tools/api web --mode slow");
    // It asked to hear when it is ready: it hears it of the new run.
    prompted(&user, &["[flottille:command-ready]", &second]);
    assert_eq!(going(&user, "web:dev").len(), 1);
}

#[test]
fn the_user_s_run_is_started_again_if_its_task_asks_and_tells_nobody_otherwise() {
    let user = User::with_fake_agent();
    project(&user);
    session(&user);
    let asks = user_runs(&user, "web:dev");
    let plain = user_runs(&user, "api:dev");
    let before = prompts(&user).len();

    stop_daemon(&user);
    user.status();

    eventually("web:dev started again", || {
        going(&user, "web:dev")
            .iter()
            .any(|run| run["run"] != asks.as_str())
    });
    let again = &going(&user, "web:dev")[0];
    assert_eq!(again["agent"], Value::Null, "still the user's: {again}");
    assert_eq!(run_of(&user, &plain)["state"], "interrupted");
    assert!(going(&user, "api:dev").is_empty());
    std::thread::sleep(Duration::from_millis(800));
    let after = prompts(&user);
    assert!(
        !after[before..]
            .iter()
            .any(|p| p.contains(&asks) || p.contains(&plain)),
        "nobody is told of the user's runs: {after:?}"
    );
}

#[test]
fn a_task_removed_meanwhile_is_not_started_and_its_agent_is_told_why() {
    let user = User::with_fake_agent();
    project(&user);
    let (_, mcp) = session(&user);
    let run = run_id(&done(mcp.call("run", json!({"task": "web:dev"}))));

    stop_daemon(&user);
    let file = user.project_file("app");
    let text = std::fs::read_to_string(&file).unwrap();
    let (kept, _) = text.split_once("[tasks.\"web:dev\"]").unwrap();
    std::fs::write(&file, kept).unwrap();
    user.status();

    let delivery = prompted(
        &user,
        &["[flottille:command-ended]", &format!("run {run}:")],
    );
    assert!(
        delivery.contains("web:dev was stopped when Flottille stopped (stopped), at "),
        "{delivery}"
    );
    assert!(
        delivery.contains("the project has no task web:dev any more"),
        "{delivery}"
    );
    assert!(!delivery.contains("was started again"), "{delivery}");
    assert!(going(&user, "web:dev").is_empty());
}

#[test]
fn a_daemon_that_crashed_does_the_same_for_the_runs_its_cleanup_interrupts() {
    let user = User::with_fake_agent();
    project(&user);
    let (_, mcp) = session(&user);
    let plain = run_id(&done(mcp.call("run", json!({"task": "api:dev"}))));
    let asks = run_id(&done(mcp.call("run", json!({"task": "web:dev"}))));

    kill_daemon(&user);
    user.status();

    let told_plain = prompted(&user, &[&format!("run {plain}:")]);
    assert!(
        told_plain.contains(r#"Start it again: run {"task": "api:dev"}"#),
        "{told_plain}"
    );
    let told_asks = prompted(&user, &[&format!("run {asks}:"), "was started again"]);
    let second = started_again_in(&told_asks);
    assert_eq!(run_of(&user, &second)["state"], "running");
    assert_eq!(run_of(&user, &plain)["state"], "interrupted");
}

#[test]
fn the_delivery_says_the_update_that_stopped_it() {
    let user = User::with_fake_agent();
    project(&user);
    let (_, mcp) = session(&user);
    let run = run_id(&done(mcp.call("run", json!({"task": "api:dev"}))));
    // `0.5.0 (local, <commit>)`: the number is what an update says.
    let version = user.status()["version"].as_str().unwrap().to_owned();
    let version = version.split(' ').next().unwrap().to_owned();

    stop_daemon(&user);
    // The version that ran before this one, as the daemon keeps it: an update.
    std::fs::write(
        user.path("state/flottille/whats-new.json"),
        json!({"version": "0.0.1", "since": null, "seen": true, "notes": null}).to_string(),
    )
    .unwrap();
    user.status();

    let delivery = prompted(&user, &[&format!("run {run}:")]);
    assert!(
        delivery.contains(&format!(
            "api:dev was stopped when Flottille stopped (updated to {version}), at "
        )),
        "{delivery}"
    );
}

#[test]
fn restart_after_stop_is_written_by_the_task_methods_and_held_when_an_agent_sets_it() {
    let user = User::with_fake_agent();
    project(&user);

    let added = user
        .call(
            "task.add",
            json!({"project": "app", "name": "docs:dev", "line": "tools/api docs",
                "serve": true, "restart_after_stop": true}),
        )
        .unwrap();
    assert_eq!(added["restart_after_stop"], true, "{added}");
    let file = std::fs::read_to_string(user.project_file("app")).unwrap();
    assert!(file.contains("restart_after_stop = true"), "{file}");
    let edited = user
        .call(
            "task.edit",
            json!({"project": "app", "name": "docs:dev", "restart_after_stop": false}),
        )
        .unwrap();
    assert_eq!(edited["restart_after_stop"], false, "{edited}");
    let file = std::fs::read_to_string(user.project_file("app")).unwrap();
    assert_eq!(file.matches("restart_after_stop").count(), 1, "{file}");

    let (_, mcp) = session(&user);
    let before = std::fs::read_to_string(user.project_file("app")).unwrap();
    let answer = mcp.call(
        "tasks",
        json!({"action": "edit", "name": "api:dev", "restart_after_stop": true}),
    );
    assert!(!answer.error, "{}", answer.text);
    let requests = user.call("approval.list", json!({})).unwrap()["requests"].clone();
    assert!(
        requests.to_string().contains("starts its runs again"),
        "{requests}"
    );
    assert_eq!(
        std::fs::read_to_string(user.project_file("app")).unwrap(),
        before,
        "nothing written before the user allows it"
    );
}
