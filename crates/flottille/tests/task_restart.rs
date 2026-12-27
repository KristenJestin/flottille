//! The scenarios of a task that restarts the served tasks depending on it (`docs/projects.md`,
//! "Tasks", `then`): once a run of it exits with 0, every run of each served task it names that
//! still runs in the same place (a workspace, or `main`) is stopped and started again, as the
//! user's `run.restart` does. The agent's runs go through the fake agent's MCP session, the user's
//! through `task.run`, on a throwaway repository and temporary XDG folders. The fake `tools/api`
//! is a server that says when it listens; the fake `tools/db` exits 0, or 1 when told to fail.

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

[tasks.db-own]
line = "tools/db own"
then = { restart = ["api:dev"] }

[tasks.db-fail]
line = "tools/db fail"
then = { restart = ["api:dev"] }

[tasks.db-slow]
line = "tools/db slow"
then = { restart = ["api:dev"] }

[tasks.seed]
line = "tools/db seed"

[tasks.ping]
line = "tools/wait ping"
serve = true
then = { restart = ["pong"] }

[tasks.pong]
line = "tools/wait pong"
serve = true
then = { restart = ["ping"] }
"#;

/// A project `app`, one repository holding the fakes, with the tasks of `TASKS`: its folder.
fn project(user: &User) -> PathBuf {
    let folder = user.path("work/app");
    user.git_init(&folder);
    // Keeps running until the test writes `go`, then exits with 0.
    let wait = format!(
        "#!/bin/sh\necho \"waiting $1\"\nwhile [ ! -f {} ]; do sleep 0.05; done\n",
        user.path("go").display()
    );
    for (name, script) in [
        ("tools/wait", wait.as_str()),
        (
            "tools/api",
            "#!/bin/sh\necho \"listening $*\"\nexec sleep 300\n",
        ),
        (
            "tools/db",
            "#!/bin/sh\ncase \"$1\" in fail) exit 1 ;; slow) sleep 2 ;; esac\necho \"db $1\"\n",
        ),
    ] {
        let path = folder.join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, script).unwrap();
        std::fs::set_permissions(&path, std::os::unix::fs::PermissionsExt::from_mode(0o755))
            .unwrap();
    }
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

fn workspace_of(user: &User, name: &str) -> Value {
    user.call("workspace.show", json!({"project": "app", "name": name}))
        .unwrap()
}

/// The workspace `name`, its setup done.
fn ready(user: &User, name: &str) {
    user.call("workspace.create", json!({"project": "app", "name": name}))
        .unwrap();
    eventually("the setup's end", || {
        workspace_of(user, name)["state"] != "preparing"
    });
    let workspace = workspace_of(user, name);
    assert_eq!(workspace["state"], "ready", "{workspace}");
}

/// An agent working in the workspace `w`: its MCP session.
fn agent(user: &User) -> Mcp {
    ready(user, "w");
    session_in(user, Some("w")).1
}

/// A new session working in `workspace` (`None`: the project folder): its id and MCP session.
fn session_in(user: &User, workspace: Option<&str>) -> (String, Mcp) {
    let opened = user.received_requests("session/new").len();
    let mut asked = json!({"project": "app", "message": "hello"});
    if let Some(workspace) = workspace {
        asked["workspace"] = workspace.into();
    }
    let answer = user.call("agent.run", asked).unwrap();
    let id = answer["agent"]["id"].as_str().unwrap().to_owned();
    let (url, authorization) = server_of(user, opened);
    // At rest: what it is told next comes as a prompt.
    eventually("its first turn", || {
        let shown = user.call("agent.show", json!({"agent": id})).unwrap();
        shown["agent"]["state"] == "idle"
    });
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

/// The runs of `api:dev` going on.
fn servers(user: &User) -> Vec<Value> {
    runs(user)
        .into_iter()
        .filter(|run| run["name"] == "api:dev" && run["state"] == "running")
        .collect()
}

/// The first prompt the fake agent was sent holding every one of `parts`, once one was.
fn prompted(user: &User, parts: &[&str]) -> String {
    let mut found = None;
    eventually(&format!("a prompt with {parts:?}"), || {
        found = user
            .received_requests("session/prompt")
            .iter()
            .filter_map(|p| p["params"]["prompt"][0]["text"].as_str().map(str::to_owned))
            .find(|p| parts.iter().all(|part| p.contains(part)));
        found.is_some()
    });
    found.unwrap()
}

/// What the agent was told holding every one of `parts`: with `answer`, the call's own, when it was
/// in a turn then (a delivery goes beside the next result), else as a prompt.
fn told(user: &User, answer: &str, parts: &[&str]) -> String {
    let mut notes = answer.split("<flottille-note").skip(1);
    match notes.find(|note| parts.iter().all(|part| note.contains(part))) {
        Some(note) => note.to_owned(),
        None => prompted(user, parts),
    }
}

/// The user's run of a task, in a workspace or in `main`: its id.
fn user_runs(user: &User, task: &str, workspace: Option<&str>) -> String {
    let mut asked = json!({"project": "app", "name": task});
    if let Some(workspace) = workspace {
        asked["workspace"] = workspace.into();
    }
    user.call("task.run", asked).unwrap()["run"]
        .as_str()
        .unwrap()
        .to_owned()
}

/// The restarted run an answer names: `Restarted api:dev (run <id>), as db-own asks`.
fn restarted_in(text: &str) -> String {
    let (_, after) = text
        .split_once("Restarted api:dev (run ")
        .unwrap_or_else(|| panic!("no restart in {text}"));
    after.split(')').next().unwrap().to_owned()
}

#[test]
fn a_task_that_exits_0_restarts_the_served_task_running_in_its_workspace() {
    let user = User::with_fake_agent();
    project(&user);
    let mcp = agent(&user);
    let started = done(mcp.call("run", json!({"task": "api:dev", "notify": "ready"})));
    let first = run_id(&started);
    told(&user, &started, &["[flottille:command-ready]", &first]);

    let answer = done(mcp.call("run", json!({"task": "db-own"})));

    assert!(answer.contains("exited with code 0"), "{answer}");
    let second = restarted_in(&answer);
    assert!(
        answer.contains(&format!("Restarted api:dev (run {second}), as db-own asks")),
        "{answer}"
    );
    assert_ne!(second, first);
    let old = run_of(&user, &first);
    assert_eq!(old["state"], "stopped");
    // Its end says the task restarted it, not the user.
    assert_eq!(old["stopped_by"], "restart", "{old}");
    let new = run_of(&user, &second);
    assert_eq!(new["state"], "running", "{new}");
    assert_eq!(new["name"], "api:dev");
    // Its starter still hears when it is ready, and that the task restarted it.
    told(&user, &answer, &["[flottille:command-ready]", &second]);
    let said = told(&user, &answer, &[&format!("now runs as run {second}")]);
    assert!(said.contains("as db-own asks"), "{said}");
    assert!(!said.contains("by the user"), "{said}");
}

#[test]
fn a_restarted_server_runs_with_its_own_values() {
    let user = User::with_fake_agent();
    project(&user);
    let mcp = agent(&user);
    let first = run_id(&done(mcp.call(
        "run",
        json!({"task": "api:dev", "params": {"mode": "slow"}}),
    )));

    let answer = done(mcp.call("run", json!({"task": "db-own"})));

    let second = restarted_in(&answer);
    assert_ne!(second, first);
    assert_eq!(run_of(&user, &second)["line"], "tools/api --mode slow");
}

#[test]
fn a_task_that_fails_restarts_nothing() {
    let user = User::with_fake_agent();
    project(&user);
    let mcp = agent(&user);
    let first = run_id(&done(mcp.call("run", json!({"task": "api:dev"}))));

    let answer = done(mcp.call("run", json!({"task": "db-fail"})));

    assert!(answer.contains("exited with code 1"), "{answer}");
    assert!(!answer.contains("Restarted"), "{answer}");
    assert!(!answer.contains("nothing restarted"), "{answer}");
    let going = servers(&user);
    assert_eq!(going.len(), 1, "{going:?}");
    assert_eq!(going[0]["run"], first);
}

#[test]
fn a_served_task_running_in_another_workspace_only_is_not_restarted() {
    let user = User::with_fake_agent();
    project(&user);
    ready(&user, "other");
    let elsewhere = user_runs(&user, "api:dev", Some("other"));
    let mcp = agent(&user);

    let answer = done(mcp.call("run", json!({"task": "db-own"})));

    assert!(
        answer.contains("api:dev was not running here: nothing restarted"),
        "{answer}"
    );
    assert!(!answer.contains("Restarted"), "{answer}");
    let going = servers(&user);
    assert_eq!(going.len(), 1, "{going:?}");
    assert_eq!(going[0]["run"], elsewhere);
}

#[test]
fn the_command_ended_delivery_says_the_restart() {
    let user = User::with_fake_agent();
    project(&user);
    let mcp = agent(&user);
    let first = run_id(&done(mcp.call("run", json!({"task": "api:dev"}))));
    let slow = run_id(&done(
        mcp.call("run", json!({"task": "db-slow", "timeout": 1})),
    ));

    let told = prompted(&user, &["[flottille:command-ended]", &slow]);

    assert!(told.contains("exited with code 0"), "{told}");
    let second = restarted_in(&told);
    assert!(told.contains("as db-slow asks"), "{told}");
    assert_ne!(second, first);
    assert_eq!(run_of(&user, &second)["state"], "running");
}

#[test]
fn the_user_s_task_in_main_restarts_the_server_running_in_main() {
    let user = User::with_fake_agent();
    project(&user);
    let first = user_runs(&user, "api:dev", None);

    let own = user_runs(&user, "db-own", None);

    eventually("db-own's end", || run_of(&user, &own)["state"] != "running");
    let output = user.call("run.output", json!({"run": own})).unwrap()["output"]
        .as_str()
        .unwrap()
        .to_owned();
    let second = restarted_in(&output);
    assert_ne!(second, first);
    assert_eq!(run_of(&user, &first)["state"], "stopped");
    let going = servers(&user);
    assert_eq!(going.len(), 1, "{going:?}");
    assert_eq!(going[0]["run"], second);
}

#[test]
fn a_setup_step_running_such_a_task_restarts_nothing_the_new_workspace_does_not_run() {
    let user = User::with_fake_agent();
    project(&user);
    let main = user_runs(&user, "api:dev", None);
    user.call(
        "setup.add",
        json!({"project": "app", "step": {"task": "db-own"}}),
    )
    .unwrap();

    ready(&user, "fresh");

    let going = servers(&user);
    assert_eq!(going.len(), 1, "{going:?}");
    assert_eq!(going[0]["run"], main);
}

#[test]
fn a_restart_naming_an_unknown_or_non_served_task_is_refused_at_write() {
    let user = User::with_fake_agent();
    project(&user);

    // Settings: the task methods.
    let unknown = user
        .call(
            "task.add",
            json!({"project": "app", "name": "db-reset", "line": "tools/db reset",
                "then": {"restart": ["api:prod"]}}),
        )
        .unwrap_err();
    assert!(unknown.1.contains("no task \"api:prod\""), "{unknown:?}");
    let unserved = user
        .call(
            "task.edit",
            json!({"project": "app", "name": "db-own", "then": {"restart": ["seed"]}}),
        )
        .unwrap_err();
    assert!(
        unserved.1.contains("the task \"seed\" is not a server"),
        "{unserved:?}"
    );
    // What is allowed is written as the user writes it, and shown.
    let added = user
        .call(
            "task.add",
            json!({"project": "app", "name": "db-reset", "line": "tools/db reset",
                "then": {"restart": ["api:dev"]}}),
        )
        .unwrap();
    assert_eq!(added["then"], json!({"restart": ["api:dev"]}));
    let file = std::fs::read_to_string(user.project_file("app")).unwrap();
    assert!(
        file.contains("then = { restart = [\"api:dev\"] }"),
        "{file}"
    );
    let edited = user
        .call(
            "task.edit",
            json!({"project": "app", "name": "db-reset", "then": null}),
        )
        .unwrap();
    assert_eq!(edited["then"], Value::Null);
    // A served task that another restarts cannot stop being one, nor be removed.
    let unserving = user
        .call(
            "task.edit",
            json!({"project": "app", "name": "api:dev", "serve": false}),
        )
        .unwrap_err();
    assert!(
        unserving.1.contains("the task \"api:dev\" is not a server"),
        "{unserving:?}"
    );
    let removal = user
        .call("task.remove", json!({"project": "app", "name": "api:dev"}))
        .unwrap_err();
    assert!(
        removal.1.contains("restarts api:dev: change it first"),
        "{removal:?}"
    );

    // The `tasks` tool of a root agent.
    let opened = user.received_requests("session/new").len();
    user.call("agent.run", json!({"project": "app", "message": "hello"}))
        .unwrap();
    let (url, authorization) = server_of(&user, opened);
    let mcp = Mcp::initialize(&url, &authorization);
    let answer = mcp.call(
        "tasks",
        json!({"action": "add", "name": "db-wipe", "line": "tools/db wipe",
            "then": {"restart": ["seed"]}}),
    );
    assert!(answer.error, "not refused: {}", answer.text);
    assert!(
        answer.text.contains("the task \"seed\" is not a server"),
        "{}",
        answer.text
    );

    // The file read.
    let path = user.project_file("app");
    let mut text = std::fs::read_to_string(&path).unwrap();
    text.push_str(
        "\n[tasks.db-drop]\nline = \"tools/db drop\"\nthen = { restart = [\"web:dev\"] }\n",
    );
    std::fs::write(&path, text).unwrap();
    let read = user
        .call("task.list", json!({"project": "app"}))
        .unwrap_err();
    assert!(
        read.1
            .contains("tasks.db-drop.then.restart: the project has no task \"web:dev\""),
        "{read:?}"
    );
}

#[test]
fn a_task_run_by_one_agent_restarts_a_server_another_agent_owns() {
    let user = User::with_fake_agent();
    project(&user);
    ready(&user, "w");
    let (owner, server) = session_in(&user, Some("w"));
    let started = done(server.call("run", json!({"task": "api:dev", "notify": "ready"})));
    let first = run_id(&started);
    told(&user, &started, &["[flottille:command-ready]", &first]);
    let (_, other) = session_in(&user, Some("w"));

    let answer = done(other.call("run", json!({"task": "db-own"})));

    let second = restarted_in(&answer);
    let new = run_of(&user, &second);
    assert_eq!(new["agent"], owner, "still its owner's: {new}");
    assert_eq!(new["state"], "running");
    // Its owner hears it is ready again, and why it was restarted.
    prompted(&user, &["[flottille:command-ready]", &second]);
    let told = prompted(&user, &[&format!("now runs as run {second}")]);
    assert!(told.contains("as db-own asks"), "{told}");
}

#[test]
fn two_served_tasks_restarting_each_other_that_end_at_once_never_wait_on_each_other() {
    let user = User::with_fake_agent();
    project(&user);
    let ping = user_runs(&user, "ping", None);
    let pong = user_runs(&user, "pong", None);
    eventually("both wait", || {
        [&ping, &pong].iter().all(|run| {
            user.call("run.output", json!({"run": run})).unwrap()["output"]
                .as_str()
                .is_some_and(|output| output.contains("waiting"))
        })
    });

    std::fs::write(user.path("go"), "").unwrap();

    // Neither waits on the other: both end, and any run one restarted, which finds `go` at
    // once, ends too, with nothing left running.
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        let all = runs(&user);
        let going: Vec<&Value> = all.iter().filter(|r| r["state"] == "running").collect();
        let ended = [&ping, &pong].iter().all(|id| {
            all.iter()
                .any(|r| r["run"] == **id && r["state"] != "running")
        });
        if ended && going.is_empty() {
            break;
        }
        assert!(Instant::now() < deadline, "still running: {all:#?}");
        std::thread::sleep(Duration::from_millis(50));
    }
}

#[test]
fn a_task_s_restart_written_by_an_agent_is_held_for_the_user() {
    let user = User::with_fake_agent();
    project(&user);
    let (_, mcp) = session_in(&user, None);
    let before = std::fs::read_to_string(user.project_file("app")).unwrap();

    let answer = mcp.call(
        "tasks",
        json!({"action": "edit", "name": "seed", "then": {"restart": ["api:dev"]}}),
    );

    assert!(!answer.error, "{}", answer.text);
    let requests = user.call("approval.list", json!({})).unwrap()["requests"].clone();
    assert!(
        requests
            .to_string()
            .contains("restart the servers it names"),
        "{requests}"
    );
    assert_eq!(
        std::fs::read_to_string(user.project_file("app")).unwrap(),
        before,
        "nothing written before the user allows it"
    );
}

#[test]
fn a_task_edited_since_is_not_run_by_the_restart_of_another() {
    let user = User::with_fake_agent();
    project(&user);
    let mcp = agent(&user);
    let first = run_id(&done(mcp.call("run", json!({"task": "api:dev"}))));
    user.call(
        "task.edit",
        json!({"project": "app", "name": "api:dev", "line": "tools/api edited"}),
    )
    .unwrap();

    let answer = done(mcp.call("run", json!({"task": "db-own"})));

    assert!(!answer.contains("Restarted"), "{answer}");
    let said = format!("api:dev (run {first}) was not restarted: what the task api:dev runs");
    assert!(answer.contains(&said), "{answer}");
    let going = servers(&user);
    assert_eq!(going.len(), 1, "{going:?}");
    assert_eq!(going[0]["run"], first);
    // Its agent is told which task changed, and how to run it as it is now.
    let told = prompted(
        &user,
        &[
            "[flottille:command-ended]",
            "was not restarted, though db-own asks it",
        ],
    );
    assert!(told.contains("what the task api:dev runs"), "{told}");
    assert!(told.contains(r#"run {"task": "api:dev"}"#), "{told}");

    // Once for each line it takes, not at every success.
    let count = || {
        user.received_requests("session/prompt")
            .iter()
            .filter(|p| p.to_string().contains("was not restarted, though db-own"))
            .count()
    };
    done(mcp.call("run", json!({"task": "db-own"})));
    done(mcp.call("run", json!({"task": "db-own"})));
    std::thread::sleep(Duration::from_millis(1500));
    assert_eq!(count(), 1);
    user.call(
        "task.edit",
        json!({"project": "app", "name": "api:dev", "line": "tools/api again"}),
    )
    .unwrap();
    done(mcp.call("run", json!({"task": "db-own"})));
    eventually("told of the other line", || count() == 2);
}
