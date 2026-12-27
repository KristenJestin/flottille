//! The scenarios of a task's parameters (`docs/projects.md`, "Parameters"): typed, bounded values
//! that become whole arguments of the task's line, never through a shell, checked before anything
//! starts or is asked, the task judged as it is declared. The agent's runs through the fake
//! agent's MCP session, the user's through `task.run`, the setup's and the teardown's through a
//! workspace's creation and removal, on a throwaway repository and temporary XDG folders. The
//! fake `tools/db` writes each argument it is given, one per line between brackets, to its output
//! and to a record, which the user's setup and teardown read; an agent's run is read by its output.

use crate::common;

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use common::User;
use common::mcp::{Answer, Mcp, server_of};
use serde_json::{Value, json};

/// The parameters of the issue's example.
const DB_OWN: &str = r#"
[tasks.db-own]
line = "tools/db own"
params = [
  { name = "name",    kind = "string",  pattern = "^[a-z0-9-]{1,40}$", position = 1, optional = true },
  { name = "from",    kind = "string",  pattern = "^app(-[a-z0-9-]+)?$", flag = "--from", optional = true },
  { name = "no_seed", kind = "boolean", flag = "--no-seed" },
]

[tasks.migrate]
line = "tools/db migrate"
params = [
  { name = "migration", kind = "string", pattern = "^[0-9]{4}_[a-z_]+$", position = 1 },
  { name = "apply",     kind = "boolean", flag = "--apply" },
]

[tasks.e2e]
line = "tools/db e2e"
params = [{ name = "scenario", kind = "choice", values = ["login", "checkout"], flag = "--scenario" }]

[tasks.plain]
line = "tools/db plain"
"#;

/// A project `app`, one repository holding the fake `tools/db`, with the tasks of `DB_OWN`: its
/// folder and the record the fake writes to.
fn project(user: &User) -> (PathBuf, PathBuf) {
    let folder = user.path("work/app");
    let record = user.path("record.txt");
    // Made first: a run's guard keeps its folder from being written to while it runs.
    std::fs::write(&record, "").unwrap();
    user.git_init(&folder);
    let db = folder.join("tools/db");
    std::fs::create_dir_all(db.parent().unwrap()).unwrap();
    std::fs::write(
        &db,
        format!(
            "#!/bin/sh\nfor word in \"$@\"; do echo \"[$word]\"; done\n\
             echo \"$*\" >> {} || true\n",
            record.display()
        ),
    )
    .unwrap();
    std::fs::set_permissions(&db, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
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
    text.push_str(DB_OWN);
    std::fs::write(&file, text).unwrap();
    (folder, record)
}

fn recorded(record: &Path) -> Vec<String> {
    std::fs::read_to_string(record)
        .unwrap_or_default()
        .lines()
        .map(str::to_owned)
        .collect()
}

fn eventually(what: &str, check: impl Fn() -> bool) {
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
    let opened = user.received_requests("session/new").len();
    user.call(
        "agent.run",
        json!({"project": "app", "message": "hello", "workspace": "w"}),
    )
    .unwrap();
    let (url, authorization) = server_of(user, opened);
    Mcp::initialize(&url, &authorization)
}

fn done(answer: Answer) -> String {
    assert!(!answer.error, "an error: {}", answer.text);
    assert!(
        !answer.text.starts_with("Waiting for"),
        "held: {}",
        answer.text
    );
    answer.text
}

fn refused(answer: Answer) -> String {
    assert!(answer.error, "not refused: {}", answer.text);
    assert!(answer.text.starts_with("refused: "), "{}", answer.text);
    answer.text
}

/// The runs of the project, every agent's and the user's, those that ended too.
fn runs(user: &User) -> Vec<Value> {
    user.call("run.list", json!({"project": "app", "ended": true}))
        .unwrap()["commands"]
        .as_array()
        .unwrap()
        .clone()
}

fn no_request(user: &User) -> bool {
    user.call("approval.list", json!({})).unwrap()["requests"]
        .as_array()
        .unwrap()
        .is_empty()
}

#[test]
fn each_value_becomes_whole_arguments_of_the_task_s_line() {
    let user = User::with_fake_agent();
    project(&user);
    let mcp = agent(&user);

    for (params, words) in [
        (json!({}), "[own]"),
        (json!({"name": "login"}), "[own]\n[login]"),
        (json!({"from": "app"}), "[own]\n[--from]\n[app]"),
        (json!({"no_seed": true}), "[own]\n[--no-seed]"),
        (json!({"no_seed": false}), "[own]"),
        (
            json!({"no_seed": true, "from": "app-staging", "name": "login"}),
            "[own]\n[login]\n[--from]\n[app-staging]\n[--no-seed]",
        ),
    ] {
        let mut call = json!({"task": "db-own"});
        if params != json!({}) {
            call["params"] = params.clone();
        }
        let answer = done(mcp.call("run", call));
        assert!(answer.contains("exited with code 0"), "{params}: {answer}");
        assert!(answer.contains(words), "{params}: {answer}");
    }
    let answer = done(mcp.call(
        "run",
        json!({"task": "e2e", "params": {"scenario": "checkout"}}),
    ));
    assert!(
        answer.contains("[e2e]\n[--scenario]\n[checkout]"),
        "{answer}"
    );
    // Each run's line is the line with its values, as it was run.
    let lines: Vec<String> = runs(&user)
        .iter()
        .filter_map(|run| run["line"].as_str().map(str::to_owned))
        .collect();
    for line in [
        "tools/db own",
        "tools/db own login",
        "tools/db own --from app",
        "tools/db own --no-seed",
        "tools/db own login --from app-staging --no-seed",
        "tools/db e2e --scenario checkout",
    ] {
        assert!(lines.iter().any(|l| l == line), "{line}: {lines:?}");
    }
    assert!(no_request(&user));
}

#[test]
fn a_value_with_shell_syntax_or_outside_its_bounds_is_refused_before_start_with_no_request() {
    let user = User::with_fake_agent();
    project(&user);
    let mcp = agent(&user);

    for (task, params, said) in [
        (
            "db-own",
            json!({"from": "app; rm -rf ~"}),
            "refused: from must match ^app(-[a-z0-9-]+)?$",
        ),
        (
            "db-own",
            json!({"from": "$(whoami)"}),
            "refused: from must match ^app(-[a-z0-9-]+)?$",
        ),
        (
            "db-own",
            json!({"name": "Login"}),
            "refused: name must match ^[a-z0-9-]{1,40}$",
        ),
        (
            "db-own",
            json!({"no_seed": "yes"}),
            "refused: no_seed must be true or false",
        ),
        (
            "db-own",
            json!({"seed": true}),
            "refused: task db-own has no parameter seed: its parameters are name, from, no_seed",
        ),
        (
            "e2e",
            json!({"scenario": "signup"}),
            "refused: scenario must be one of login, checkout",
        ),
    ] {
        let text = refused(mcp.call("run", json!({"task": task, "params": params})));
        assert!(text.starts_with(said), "{params}: {text}");
    }
    assert!(no_request(&user), "a request was made");
    assert_eq!(runs(&user), Vec::<Value>::new(), "something ran");
}

#[test]
fn params_on_a_task_without_parameters_are_refused() {
    let user = User::with_fake_agent();
    project(&user);
    let mcp = agent(&user);

    let text = refused(mcp.call("run", json!({"task": "plain", "params": {"name": "login"}})));
    assert!(
        text.starts_with("refused: task plain takes no parameters"),
        "{text}"
    );
    let text = refused(mcp.call(
        "run",
        json!({"line": "tools/db plain", "params": {"name": "login"}}),
    ));
    assert!(text.contains("params"), "{text}");
    assert!(no_request(&user), "a request was made");
    assert_eq!(runs(&user), Vec::<Value>::new(), "something ran");
}

#[test]
fn a_missing_required_parameter_is_refused_and_named() {
    let user = User::with_fake_agent();
    project(&user);
    let mcp = agent(&user);

    let text = refused(mcp.call("run", json!({"task": "migrate"})));
    assert!(
        text.starts_with(
            "refused: task migrate needs migration (a string matching ^[0-9]{4}_[a-z_]+$, argument 1)"
        ),
        "{text}"
    );
    let text = refused(mcp.call("run", json!({"task": "migrate", "params": {"apply": true}})));
    assert!(text.contains("needs migration"), "{text}");
    assert!(no_request(&user), "a request was made");
    assert_eq!(runs(&user), Vec::<Value>::new(), "something ran");

    let answer = done(mcp.call(
        "run",
        json!({"task": "migrate", "params": {"migration": "0042_users", "apply": true}}),
    ));
    assert!(
        answer.contains("[migrate]\n[0042_users]\n[--apply]"),
        "{answer}"
    );
}

#[test]
fn the_tasks_tool_and_task_list_show_each_parameter_with_its_bounds() {
    let user = User::with_fake_agent();
    project(&user);
    let mcp = agent(&user);

    let listed = done(mcp.call("tasks", json!({"action": "list"})));
    for said in [
        "name: a string matching ^[a-z0-9-]{1,40}$, argument 1, optional",
        "from: a string matching ^app(-[a-z0-9-]+)?$, as --from <value>, optional",
        "no_seed: true or false, as --no-seed",
        "scenario: one of login, checkout, as --scenario <value>",
        "migration: a string matching ^[0-9]{4}_[a-z_]+$, argument 1",
    ] {
        assert!(listed.contains(said), "{said}: {listed}");
    }
    let shown = done(mcp.call("tasks", json!({"action": "show", "name": "db-own"})));
    assert!(
        shown.contains("run {\"task\": \"db-own\", \"params\": {"),
        "{shown}"
    );

    let tasks = user.call("task.list", json!({"project": "app"})).unwrap();
    let own = tasks["tasks"]
        .as_array()
        .unwrap()
        .iter()
        .find(|task| task["name"] == "db-own")
        .unwrap()
        .clone();
    assert_eq!(
        own["params"],
        json!([
            {"name": "name", "kind": "string", "pattern": "^[a-z0-9-]{1,40}$", "position": 1, "optional": true},
            {"name": "from", "kind": "string", "pattern": "^app(-[a-z0-9-]+)?$", "flag": "--from", "optional": true},
            {"name": "no_seed", "kind": "boolean", "flag": "--no-seed"},
        ])
    );
}

#[test]
fn the_user_writes_a_task_s_parameters_and_runs_it_with_them() {
    let user = User::with_fake_agent();
    project(&user);

    let params = json!([
        {"name": "scenario", "kind": "choice", "values": ["login", "checkout"], "position": 1},
        {"name": "headed", "kind": "boolean", "flag": "--headed"},
    ]);
    let added = user
        .call(
            "task.add",
            json!({"project": "app", "name": "suite", "line": "tools/db suite", "params": params}),
        )
        .unwrap();
    assert_eq!(added["params"], params);
    let file = std::fs::read_to_string(user.project_file("app")).unwrap();
    assert!(
        file.contains(
            "params = [{ name = \"scenario\", kind = \"choice\", values = [\"login\", \"checkout\"], position = 1 }, { name = \"headed\", kind = \"boolean\", flag = \"--headed\" }]"
        ),
        "{file}"
    );

    let refused = user
        .call(
            "task.run",
            json!({"project": "app", "name": "suite", "params": {"scenario": "signup"}}),
        )
        .unwrap_err();
    assert!(
        refused
            .1
            .contains("scenario must be one of login, checkout"),
        "{refused:?}"
    );
    let missing = user
        .call("task.run", json!({"project": "app", "name": "suite"}))
        .unwrap_err();
    assert!(missing.1.contains("needs scenario"), "{missing:?}");

    let run = user
        .call(
            "task.run",
            json!({"project": "app", "name": "suite", "params": {"scenario": "login", "headed": true}}),
        )
        .unwrap()["run"]
        .as_str()
        .unwrap()
        .to_owned();
    let ended = |run: &str| {
        eventually("the run's end", || {
            runs(&user)
                .iter()
                .any(|r| r["run"] == run && r["state"] != "running")
        })
    };
    ended(&run);
    let output = user.call("run.output", json!({"run": run})).unwrap();
    assert_eq!(output["output"], "[suite]\n[login]\n[--headed]", "{output}");
    // A restart runs it again with the same values.
    let restarted = user.call("run.restart", json!({"run": run})).unwrap();
    let again = restarted["run"]["run"].as_str().unwrap().to_owned();
    assert_eq!(restarted["run"]["line"], "tools/db suite login --headed");
    ended(&again);
    let output = user.call("run.output", json!({"run": again})).unwrap();
    assert_eq!(output["output"], "[suite]\n[login]\n[--headed]", "{output}");

    // An edit that gives none removes them; a bad declaration is refused, naming it.
    let bad = user
        .call(
            "task.edit",
            json!({"project": "app", "name": "suite", "params": [{"name": "x", "kind": "string", "position": 1}]}),
        )
        .unwrap_err();
    assert!(bad.1.contains("pattern"), "{bad:?}");
    let edited = user
        .call(
            "task.edit",
            json!({"project": "app", "name": "suite", "params": []}),
        )
        .unwrap();
    assert_eq!(edited["params"], json!([]));
}

#[test]
fn an_agent_writes_a_task_s_parameters_with_the_tasks_tool() {
    let user = User::with_fake_agent();
    project(&user);
    let opened = user.received_requests("session/new").len();
    user.call("agent.run", json!({"project": "app", "message": "hello"}))
        .unwrap();
    let (url, authorization) = server_of(&user, opened);
    let mcp = Mcp::initialize(&url, &authorization);

    let text = refused(mcp.call(
        "tasks",
        json!({"action": "add", "name": "seed", "line": "tools/db seed", "params": [
            {"name": "size", "kind": "choice", "values": [], "flag": "--size"}
        ]}),
    ));
    assert!(text.contains("values"), "{text}");
    assert!(no_request(&user), "a request was made");

    let answer = mcp.call(
        "tasks",
        json!({"action": "add", "name": "seed", "line": "tools/db seed", "params": [
            {"name": "size", "kind": "choice", "values": ["small", "large"], "flag": "--size"}
        ]}),
    );
    assert!(!answer.error, "{}", answer.text);
    let requests = user.call("approval.list", json!({})).unwrap()["requests"].clone();
    assert!(
        requests
            .to_string()
            .contains("size: one of small, large, as --size <value>"),
        "{requests}"
    );
    let number = requests[0]["number"].as_u64().unwrap();
    let output = user.run(&["approve", &number.to_string()]);
    assert!(output.status.success());
    eventually("the task written", || {
        std::fs::read_to_string(user.project_file("app"))
            .unwrap()
            .contains("values = [\"small\", \"large\"]")
    });
}

#[test]
fn a_setup_step_and_a_teardown_step_run_their_task_with_their_params() {
    let user = User::new();
    let (_, record) = project(&user);
    user.call(
        "setup.add",
        json!({"project": "app", "step": {"task": "db-own", "params": {"name": "login", "from": "app"}}}),
    )
    .unwrap();
    user.call(
        "setup.add",
        json!({"project": "app", "teardown": true, "step": {"label": "Drop the database", "task": "db-own", "params": {"no_seed": true}}}),
    )
    .unwrap();
    let file = std::fs::read_to_string(user.project_file("app")).unwrap();
    assert!(
        file.contains("params = { name = \"login\", from = \"app\" }"),
        "{file}"
    );
    let bad = user
        .call(
            "setup.add",
            json!({"project": "app", "step": {"task": "db-own", "params": {"from": "prod"}}}),
        )
        .unwrap_err();
    assert!(
        bad.1.contains("from must match ^app(-[a-z0-9-]+)?$"),
        "{bad:?}"
    );
    let bad = user
        .call(
            "setup.add",
            json!({"project": "app", "step": {"run": "tools/db own", "params": {"from": "app"}}}),
        )
        .unwrap_err();
    assert!(bad.1.contains("params"), "{bad:?}");

    ready(&user, "login");
    let steps = workspace_of(&user, "login")["steps"].clone();
    let run = steps
        .as_array()
        .unwrap()
        .iter()
        .find(|step| step["kind"] == "run")
        .unwrap_or_else(|| panic!("no run step: {steps}"))
        .clone();
    assert_eq!(run["args"], json!(["login", "--from", "app"]), "{run}");
    let step = user
        .call(
            "workspace.step_output",
            json!({"project": "app", "name": "login", "position": run["position"]}),
        )
        .unwrap();
    assert_eq!(
        step["line"], "tools/db own login --from app (in .)",
        "{step}"
    );
    assert_eq!(step["output"], "[own]\n[login]\n[--from]\n[app]", "{step}");
    assert_eq!(recorded(&record), ["own login --from app"]);
    let removed = user
        .call(
            "workspace.remove",
            json!({"project": "app", "name": "login"}),
        )
        .unwrap();
    assert_eq!(removed["teardown"][0]["outcome"], "done", "{removed}");
    assert_eq!(recorded(&record), ["own login --from app", "own --no-seed"]);
}

/// More tasks in the project's file, as the user writes them.
fn more_tasks(user: &User, toml: &str) {
    let file = user.project_file("app");
    let mut text = std::fs::read_to_string(&file).unwrap();
    text.push_str(toml);
    std::fs::write(&file, text).unwrap();
}

#[test]
fn a_value_starting_with_a_dash_or_holding_a_control_character_is_refused_before_anything() {
    let user = User::with_fake_agent();
    project(&user);
    more_tasks(
        &user,
        r#"
[tasks.push]
line = "git push origin"
params = [{ name = "branch", kind = "string", pattern = ".+", position = 1 }]
"#,
    );
    let mcp = agent(&user);

    for (branch, said) in [
        ("--mirror", "refused: branch must not start with a dash"),
        (
            "--upload-pack=touch pwned",
            "refused: branch must not start with a dash",
        ),
        (
            "main\n--mirror",
            "refused: branch must not hold a control character",
        ),
    ] {
        let text = refused(mcp.call("run", json!({"task": "push", "params": {"branch": branch}})));
        assert!(text.starts_with(said), "{branch:?}: {text}");
    }
    assert!(no_request(&user), "a request was made");
    assert_eq!(runs(&user), Vec::<Value>::new(), "something ran");
}

#[test]
fn a_value_naming_a_login_file_or_a_launcher_is_refused_by_the_gate_s_fixed_checks() {
    let user = User::with_fake_agent();
    project(&user);
    more_tasks(
        &user,
        r#"
[tasks.show]
line = "cat"
params = [{ name = "file", kind = "string", pattern = ".+", position = 1 }]

[tasks.launch]
line = "cargo run --"
params = [{ name = "program", kind = "string", pattern = ".+", position = 1 }]
"#,
    );
    let mcp = agent(&user);

    let text = refused(mcp.call(
        "run",
        json!({"task": "show", "params": {"file": "/etc/shadow"}}),
    ));
    assert!(text.contains("login's place"), "{text}");
    let text = refused(mcp.call(
        "run",
        json!({"task": "launch", "params": {"program": "tmux"}}),
    ));
    assert!(text.contains("tmux"), "{text}");
    assert!(no_request(&user), "a request was made");
    assert_eq!(runs(&user), Vec::<Value>::new(), "something ran");
}

#[test]
fn values_that_make_a_never_listed_line_are_held_for_the_user() {
    let user = User::with_fake_agent().with_allowing_judge();
    project(&user);
    let file = user.project_file("app");
    let text: String = std::fs::read_to_string(&file)
        .unwrap()
        .lines()
        .filter(|line| !line.starts_with("never"))
        .map(|line| format!("{line}\n"))
        .collect();
    std::fs::write(&file, format!("never = [[\"git\", \"push\"]]\n{text}")).unwrap();
    more_tasks(
        &user,
        r#"
[tasks.git]
line = "git"
params = [
  { name = "command", kind = "string", pattern = "[a-z]+", position = 1 },
  { name = "remote", kind = "string", pattern = "[a-z]+", position = 2, optional = true },
]
"#,
    );
    let mcp = agent(&user);

    let answer = mcp.call(
        "run",
        json!({"task": "git", "params": {"command": "push", "remote": "origin"}}),
    );
    assert!(!answer.error, "{}", answer.text);
    assert!(
        answer.text.starts_with("Waiting for the user's approval"),
        "{}",
        answer.text
    );
    let requests = user.call("approval.list", json!({})).unwrap()["requests"].clone();
    assert_eq!(requests[0]["class"], "base", "{requests}");
    assert!(requests.to_string().contains("git push"), "{requests}");
    assert_eq!(runs(&user), Vec::<Value>::new(), "something ran");
}

#[test]
fn an_agent_setting_a_task_s_parameters_is_the_user_s_word() {
    let user = User::with_fake_agent().with_allowing_judge();
    project(&user);
    let opened = user.received_requests("session/new").len();
    user.call("agent.run", json!({"project": "app", "message": "hello"}))
        .unwrap();
    let (url, authorization) = server_of(&user, opened);
    let mcp = Mcp::initialize(&url, &authorization);

    let params = json!([{"name": "x", "kind": "string", "pattern": ".+", "position": 1}]);
    for call in [
        json!({"action": "add", "name": "broad", "line": "tools/db plain", "params": params}),
        json!({"action": "edit", "name": "plain", "params": params}),
        json!({"action": "edit", "name": "db-own", "params": []}),
    ] {
        let answer = mcp.call("tasks", call.clone());
        assert!(
            !answer.error && answer.text.starts_with("Waiting for the user's approval"),
            "{call}: {}",
            answer.text
        );
        let requests = user.call("approval.list", json!({})).unwrap()["requests"].clone();
        let asked = requests.as_array().unwrap().last().unwrap().clone();
        assert_eq!(asked["class"], "base", "{call}: {asked}");
        assert!(
            asked["reasons"].to_string().contains("parameters"),
            "{call}: {asked}"
        );
    }
}

/// A root agent of `app` the user started in the project folder: its MCP session.
fn root(user: &User) -> Mcp {
    let opened = user.received_requests("session/new").len();
    user.call("agent.run", json!({"project": "app", "message": "hello"}))
        .unwrap();
    let (url, authorization) = server_of(user, opened);
    Mcp::initialize(&url, &authorization)
}

/// A task reading the file its value names, within a pattern that takes any path.
const SHOW: &str = r#"
[tasks.show]
line = "cat"
params = [{ name = "file", kind = "string", pattern = ".+", position = 1 }]
"#;

#[test]
fn an_agent_setting_a_step_s_values_is_the_user_s_word_for_the_setup_and_the_teardown() {
    let user = User::with_fake_agent().with_allowing_judge();
    project(&user);
    let mcp = root(&user);

    for call in [
        json!({"action": "add", "step": {"task": "db-own", "params": {"from": "app"}}}),
        json!({"action": "add", "teardown": true,
            "step": {"label": "Drop", "task": "db-own", "params": {"no_seed": true}}}),
    ] {
        let answer = mcp.call("setup", call.clone());
        assert!(
            !answer.error && answer.text.starts_with("Waiting for the user's approval"),
            "{call}: {}",
            answer.text
        );
        let requests = user.call("approval.list", json!({})).unwrap()["requests"].clone();
        let asked = requests.as_array().unwrap().last().unwrap().clone();
        assert_eq!(asked["class"], "base", "{call}: {asked}");
        assert!(
            asked["reasons"].to_string().contains("parameters"),
            "{call}: {asked}"
        );
    }
}

#[test]
fn a_step_whose_values_name_a_login_file_is_refused_for_the_setup_and_the_teardown() {
    let user = User::with_fake_agent().with_allowing_judge();
    project(&user);
    more_tasks(&user, SHOW);
    let mcp = root(&user);

    for call in [
        json!({"action": "add", "step": {"task": "show", "params": {"file": "/etc/shadow"}}}),
        json!({"action": "add", "teardown": true,
            "step": {"label": "Show", "task": "show", "params": {"file": "/etc/shadow"}}}),
    ] {
        let text = refused(mcp.call("setup", call.clone()));
        assert!(text.contains("login's place"), "{call}: {text}");
    }
    assert!(no_request(&user), "a request was made");
}

#[test]
fn the_steps_a_new_workspace_plays_are_judged_with_their_values() {
    let user = User::with_fake_agent().with_allowing_judge();
    project(&user);
    more_tasks(&user, SHOW);
    // Written by hand, as the user may: the user's own step, which an agent's workspace plays.
    more_tasks(
        &user,
        "\n[[setup]]\ntask = \"show\"\nparams = { file = \"/etc/shadow\" }\n",
    );
    let mcp = root(&user);

    let text = refused(mcp.call("workspace", json!({"action": "create", "name": "a"})));
    assert!(text.contains("login's place"), "{text}");
    let text = refused(mcp.call(
        "agent_launch",
        json!({"title": "worker", "brief": "Write the tests.", "base": "base branch", "new_workspace": "b", "kind": "handed"}),
    ));
    assert!(text.contains("login's place"), "{text}");
    assert!(no_request(&user), "a request was made");
    assert_eq!(runs(&user), Vec::<Value>::new(), "something ran");
}

#[test]
fn a_chosen_step_is_judged_with_its_values_and_a_step_left_out_is_not() {
    let user = User::with_fake_agent().with_allowing_judge();
    project(&user);
    more_tasks(&user, SHOW);
    // The user's own step, unchecked by default: chosen, it is judged with its values.
    more_tasks(
        &user,
        "\n[[setup]]\nlabel = \"Show\"\nchecked = false\ntask = \"show\"\n\
         params = { file = \"/etc/shadow\" }\n",
    );
    let mcp = root(&user);

    let text = refused(mcp.call(
        "workspace",
        json!({"action": "create", "name": "a", "steps": ["Show"]}),
    ));
    assert!(text.contains("login's place"), "{text}");
    let text = refused(mcp.call(
        "agent_launch",
        json!({"title": "worker", "brief": "Write the tests.", "base": "base branch", "new_workspace": "b",
            "kind": "handed", "steps": ["Show"]}),
    ));
    assert!(text.contains("login's place"), "{text}");
    assert!(no_request(&user), "a request was made");

    // Left out, it plays nothing and is not judged.
    let answer = mcp.call("workspace", json!({"action": "create", "name": "c"}));
    assert!(!answer.error, "{}", answer.text);
    assert_eq!(runs(&user), Vec::<Value>::new(), "something ran");
}

#[test]
fn a_chosen_step_with_values_plays_by_its_run_not_as_a_new_value() {
    // Its values are the project's, the user's word already: a creation judges the line they
    // make (above), never the values as an agent's new ones (#1868).
    let user = User::with_fake_agent().with_allowing_judge();
    project(&user);
    user.call(
        "setup.add",
        json!({"project": "app", "step": {"label": "Own database", "checked": false,
            "task": "db-own", "params": {"from": "app"}}}),
    )
    .unwrap();
    let mcp = root(&user);

    for call in [
        (
            "workspace",
            json!({"action": "create", "name": "a", "steps": ["Own database"]}),
        ),
        (
            "agent_launch",
            json!({"title": "worker", "brief": "Write the tests.", "base": "base branch", "new_workspace": "b",
                "kind": "handed", "steps": ["Own database"]}),
        ),
    ] {
        let answer = mcp.call(call.0, call.1.clone());
        assert!(!answer.error, "{}: {}", call.1, answer.text);
    }
    let requests = user.call("approval.list", json!({})).unwrap()["requests"].clone();
    for asked in requests.as_array().unwrap() {
        assert!(
            !asked["reasons"].to_string().contains("the user's word"),
            "{asked}"
        );
    }
}

#[test]
fn the_user_s_own_step_with_values_plays_without_being_held() {
    let user = User::with_fake_agent().with_allowing_judge();
    project(&user);
    user.call(
        "setup.add",
        json!({"project": "app", "step": {"task": "db-own", "params": {"from": "app"}}}),
    )
    .unwrap();
    let mcp = root(&user);

    let answer = mcp.call("workspace", json!({"action": "create", "name": "a"}));
    assert!(!answer.error, "{}", answer.text);
    let requests = user.call("approval.list", json!({})).unwrap()["requests"].clone();
    for asked in requests.as_array().unwrap() {
        assert!(
            !asked["reasons"].to_string().contains("the user's word"),
            "{asked}"
        );
    }
}

#[test]
fn an_agent_s_prepare_judges_the_steps_it_plays_again_with_their_values() {
    let user = User::with_fake_agent().with_allowing_judge();
    project(&user);
    more_tasks(&user, SHOW);
    // The user's own step, whose run fails: `cat` cannot read below a file.
    user.call(
        "setup.add",
        json!({"project": "app", "step": {"task": "show", "params": {"file": "/etc/shadow/none"}}}),
    )
    .unwrap();
    user.call(
        "workspace.create",
        json!({"project": "app", "name": "login"}),
    )
    .unwrap();
    eventually("the setup's end", || {
        workspace_of(&user, "login")["state"] != "preparing"
    });
    assert_eq!(workspace_of(&user, "login")["state"], "failed");
    let mcp = root(&user);

    let text = refused(mcp.call("workspace", json!({"action": "prepare", "name": "login"})));
    assert!(text.contains("login's place"), "{text}");
    assert!(no_request(&user), "a request was made");
}

#[test]
fn an_agent_s_edit_that_keeps_a_step_s_values_is_not_held_for_them() {
    let user = User::with_fake_agent().with_allowing_judge();
    project(&user);
    user.call(
        "setup.add",
        json!({"project": "app", "step": {"task": "db-own", "params": {"from": "app"}}}),
    )
    .unwrap();
    let mcp = root(&user);

    let answer = mcp.call(
        "setup",
        json!({"action": "edit", "number": 1,
            "step": {"task": "db-own", "params": {"from": "app"}, "time_limit": 60}}),
    );
    assert!(!answer.error, "{}", answer.text);
    let requests = user.call("approval.list", json!({})).unwrap()["requests"].clone();
    assert!(
        !requests.to_string().contains("the user's word"),
        "{requests}"
    );
    // Other values are the user's word again.
    let answer = mcp.call(
        "setup",
        json!({"action": "edit", "number": 1,
            "step": {"task": "db-own", "params": {"from": "app-x"}}}),
    );
    assert!(!answer.error, "{}", answer.text);
    let requests = user.call("approval.list", json!({})).unwrap()["requests"].clone();
    assert!(
        requests.to_string().contains("the user's word"),
        "{requests}"
    );
}

#[test]
fn an_agent_s_edit_moving_a_step_s_values_to_another_task_is_held_for_them() {
    let user = User::with_fake_agent().with_allowing_judge();
    project(&user);
    // A second task taking the same values.
    more_tasks(
        &user,
        r#"
[tasks.db-copy]
line = "tools/db copy"
params = [{ name = "from", kind = "string", pattern = "^app(-[a-z0-9-]+)?$", flag = "--from", optional = true }]
"#,
    );
    user.call(
        "setup.add",
        json!({"project": "app", "step": {"task": "db-own", "params": {"from": "app"}}}),
    )
    .unwrap();
    user.call(
        "setup.add",
        json!({"project": "app", "teardown": true,
            "step": {"label": "Drop", "task": "db-own", "params": {"from": "app"}}}),
    )
    .unwrap();
    let mcp = root(&user);

    for call in [
        json!({"action": "edit", "number": 1,
            "step": {"task": "db-copy", "params": {"from": "app"}}}),
        json!({"action": "edit", "number": 1, "teardown": true,
            "step": {"label": "Drop", "task": "db-copy", "params": {"from": "app"}}}),
    ] {
        let before = user.call("approval.list", json!({})).unwrap()["requests"]
            .as_array()
            .unwrap()
            .len();
        let answer = mcp.call("setup", call.clone());
        assert!(!answer.error, "{call}: {}", answer.text);
        let requests = user.call("approval.list", json!({})).unwrap()["requests"].clone();
        let requests = requests.as_array().unwrap();
        assert_eq!(
            requests.len(),
            before + 1,
            "{call}: not held: {}",
            answer.text
        );
        let asked = requests.last().unwrap();
        assert!(
            asked["reasons"].to_string().contains("the user's word"),
            "{call}: {asked}"
        );
    }
}
