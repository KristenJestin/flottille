//! The scenarios of a workspace's teardown (`docs/projects.md`, "The teardown";
//! `docs/workspaces.md`, "Removal"): the steps a project runs when one of its workspaces is
//! removed, chosen at each removal, each warning or blocking on a failure. On a throwaway
//! repository with a local bare remote and temporary XDG folders; the agent's removal through the
//! fake agent's MCP session.

use crate::common;

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use common::User;
use common::mcp::{Answer, Mcp, server_of};
use flottille_core::approval::Delivery;
use flottille_core::store::Store;
use serde_json::{Value, json};

/// A project `app` that is one repository pushed to its remote, added as the user adds it.
fn project(user: &User) -> PathBuf {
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
    user.call("project.add", json!({"folder": folder, "name": "app"}))
        .unwrap();
    folder
}

/// A script outside every repository, run by `sh`.
fn script(user: &User, name: &str, text: &str) -> PathBuf {
    let path = user.path(&format!("tools/{name}"));
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, text).unwrap();
    path
}

/// A fake that writes, for each run, its first argument, the folder it runs in and whether that
/// folder is still a checkout, to `record`.
fn recorder(user: &User) -> (PathBuf, PathBuf) {
    let record = user.path("record.txt");
    let fake = script(
        user,
        "fake.sh",
        &format!(
            "if [ -e .git ]; then there=checkout; else there=gone; fi\n\
             echo \"$1 $PWD $there\" >> {}\n",
            record.display()
        ),
    );
    (fake, record)
}

fn recorded(record: &Path) -> Vec<String> {
    std::fs::read_to_string(record)
        .unwrap_or_default()
        .lines()
        .map(str::to_owned)
        .collect()
}

/// The user adds a teardown step, as in the window.
fn teardown(user: &User, step: Value) {
    user.call(
        "setup.add",
        json!({"project": "app", "teardown": true, "step": step}),
    )
    .unwrap();
}

fn eventually(what: &str, check: impl Fn() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(20);
    while !check() {
        assert!(Instant::now() < deadline, "{what} never happened");
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn workspace(user: &User, name: &str) -> Result<Value, (String, String)> {
    user.call("workspace.show", json!({"project": "app", "name": name}))
}

/// The workspace `name`, ready: its folder.
fn ready(user: &User, name: &str) -> PathBuf {
    let made = user
        .call("workspace.create", json!({"project": "app", "name": name}))
        .unwrap();
    eventually("the setup's end", || {
        workspace(user, name).unwrap()["state"] == "ready"
    });
    PathBuf::from(made["folder"].as_str().unwrap())
}

fn remove(user: &User, params: Value) -> Result<Value, (String, String)> {
    let mut asked = json!({"project": "app", "name": "login"});
    asked
        .as_object_mut()
        .unwrap()
        .extend(params.as_object().unwrap().clone());
    user.call("workspace.remove", asked)
}

fn failing(user: &User) -> PathBuf {
    script(
        user,
        "failing.sh",
        "echo dropping app-login\necho 'cannot reach the database'\nexit 1\n",
    )
}

#[test]
fn a_teardown_step_runs_once_in_the_workspace_before_its_worktrees_are_removed() {
    let user = User::new();
    project(&user);
    let (fake, record) = recorder(&user);
    teardown(
        &user,
        json!({"label": "Drop the database", "run": format!("sh {} drop", fake.display())}),
    );
    let folder = ready(&user, "login");

    let removed = remove(&user, json!({})).unwrap();

    assert_eq!(
        recorded(&record),
        [format!("drop {} checkout", folder.display())],
        "once, in the workspace, while it was still a checkout"
    );
    assert_eq!(
        removed["teardown"],
        json!([{"label": "Drop the database", "outcome": "done"}])
    );
    assert!(!folder.exists());
}

#[test]
fn a_warn_step_that_fails_is_said_and_the_workspace_is_removed() {
    let user = User::new();
    project(&user);
    let failing = failing(&user);
    teardown(
        &user,
        json!({"label": "Drop the database", "run": format!("sh {}", failing.display())}),
    );
    let folder = ready(&user, "login");
    let watch = user.watch(&["--after", "0"]);

    let removed = remove(&user, json!({})).unwrap();

    assert!(!folder.exists());
    let said = json!([{"label": "Drop the database", "outcome": "failed",
        "output": "dropping app-login\ncannot reach the database"}]);
    assert_eq!(removed["teardown"], said);
    let event = watch
        .until(|event| event["name"] == "workspace.removed")
        .pop()
        .unwrap();
    assert_eq!(event["data"]["teardown"], said);
}

#[test]
fn a_block_step_that_fails_keeps_the_workspace_and_names_its_output() {
    let user = User::new();
    project(&user);
    let failing = failing(&user);
    teardown(
        &user,
        json!({"label": "Drop the database", "run": format!("sh {}", failing.display()),
            "on_failure": "block"}),
    );
    let folder = ready(&user, "login");

    let (code, message) = remove(&user, json!({})).unwrap_err();

    assert_eq!(code, "refused");
    assert!(
        message.contains(
            "the workspace login of project app is kept, its copies untouched: its teardown step \
             \"Drop the database\""
        ),
        "{message}"
    );
    assert!(
        message.ends_with("dropping app-login\ncannot reach the database"),
        "{message}"
    );
    assert!(folder.join(".git").exists(), "a worktree was touched");
    assert!(workspace(&user, "login").is_ok());
}

#[test]
fn a_step_past_its_time_limit_is_stopped_then_treated_by_its_on_failure() {
    let user = User::new();
    project(&user);
    let slow = script(&user, "slow.sh", "echo started\nsleep 60\n");
    let line = format!("sh {}", slow.display());
    teardown(
        &user,
        json!({"label": "Slow", "run": line, "time_limit": 1, "on_failure": "block"}),
    );
    let folder = ready(&user, "login");

    let started = Instant::now();
    let (_, message) = remove(&user, json!({})).unwrap_err();

    assert!(started.elapsed() < Duration::from_secs(20));
    assert!(
        message.ends_with("started\nit was stopped after 1 s"),
        "{message}"
    );
    assert!(folder.exists());

    // The same step warning: stopped, said, and the removal goes on.
    user.call(
        "setup.edit",
        json!({"project": "app", "teardown": true, "number": 1,
            "step": {"label": "Slow", "run": line, "time_limit": 1}}),
    )
    .unwrap();
    ready(&user, "other");
    let removed = remove(&user, json!({"name": "other"})).unwrap();
    assert_eq!(removed["teardown"][0]["outcome"], "failed");
    assert_eq!(
        removed["teardown"][0]["output"],
        "started\nit was stopped after 1 s"
    );
}

#[test]
fn a_workspace_created_before_the_teardown_was_added_runs_no_step() {
    let user = User::new();
    project(&user);
    let (fake, record) = recorder(&user);
    let folder = ready(&user, "login");
    teardown(
        &user,
        json!({"label": "Drop the database", "run": format!("sh {} drop", fake.display())}),
    );

    let removed = remove(&user, json!({})).unwrap();

    assert_eq!(recorded(&record), Vec::<String>::new());
    assert_eq!(removed["teardown"], json!([]));
    assert!(!folder.exists());
}

#[test]
fn steps_and_no_steps_choose_the_steps_and_an_unknown_label_is_refused() {
    let user = User::new();
    project(&user);
    let (fake, record) = recorder(&user);
    let run = |word: &str| format!("sh {} {word}", fake.display());
    teardown(&user, json!({"label": "Drop", "run": run("drop")}));
    teardown(
        &user,
        json!({"label": "Free the port", "run": run("port"), "checked": false}),
    );

    // Left out: the defaults.
    ready(&user, "login");
    remove(&user, json!({})).unwrap();
    assert_eq!(recorded(&record).len(), 1);
    assert!(recorded(&record)[0].starts_with("drop "));

    // Named: those alone, in the teardown's order.
    let folder = ready(&user, "login");
    let (code, message) = remove(&user, json!({"steps": ["Free the port", "Nope"]})).unwrap_err();
    assert_eq!(code, "refused");
    assert_eq!(
        message,
        "workspace login of project app has no teardown step \"Nope\", nothing was touched: its \
         teardown steps are \"Drop\", \"Free the port\""
    );
    assert!(folder.exists());
    assert_eq!(recorded(&record).len(), 1, "a step ran before the refusal");
    remove(&user, json!({"steps": ["Free the port"]})).unwrap();
    assert_eq!(recorded(&record).len(), 2);
    assert!(recorded(&record)[1].starts_with("port "));

    // The command line: --step, repeatable, and --no-steps.
    ready(&user, "login");
    let output = user.run(&[
        "workspace",
        "remove",
        "app",
        "login",
        "--step",
        "Drop",
        "--step",
        "Free the port",
    ]);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let text = String::from_utf8_lossy(&output.stdout);
    assert!(
        text.contains("Its teardown step \"Drop\" is done."),
        "{text}"
    );
    assert_eq!(recorded(&record).len(), 4);
    ready(&user, "login");
    let output = user.run(&["workspace", "remove", "app", "login", "--no-steps"]);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(recorded(&record).len(), 4, "--no-steps ran a step");
}

#[test]
fn the_setup_methods_add_edit_move_and_remove_teardown_steps() {
    let user = User::new();
    project(&user);
    teardown(
        &user,
        json!({"label": "Drop", "run": "tools/db own --drop"}),
    );
    teardown(
        &user,
        json!({"label": "Port", "run": "tools/port free", "on_failure": "block", "checked": false}),
    );
    let listed = user
        .call(
            "setup.move",
            json!({"project": "app", "teardown": true, "number": 2, "to": 1}),
        )
        .unwrap();
    assert_eq!(listed["teardown"][0]["label"], "Port");
    assert_eq!(listed["teardown"][0]["checked"], false);
    assert_eq!(listed["teardown"][0]["on_failure"], "block");
    assert_eq!(listed["teardown"][1]["checked"], true);
    assert_eq!(listed["teardown"][1]["on_failure"], "warn");
    let text = std::fs::read_to_string(user.project_file("app")).unwrap();
    assert!(text.contains("[[teardown]]\nlabel = \"Port\""), "{text}");

    let (_, message) = user
        .call(
            "setup.add",
            json!({"project": "app", "teardown": true,
                "step": {"label": "Drop", "run": "make"}}),
        )
        .unwrap_err();
    assert!(
        message.contains("another step is labelled \"Drop\""),
        "{message}"
    );
    let (_, message) = user
        .call(
            "setup.add",
            json!({"project": "app", "teardown": true,
                "step": {"label": "Copy", "copy": [".env"]}}),
        )
        .unwrap_err();
    assert!(
        message.contains("teardown[2].copy: means nothing in a teardown"),
        "{message}"
    );

    let listed = user
        .call(
            "setup.remove",
            json!({"project": "app", "teardown": true, "number": 1}),
        )
        .unwrap();
    assert_eq!(listed["teardown"].as_array().unwrap().len(), 1);
    assert_eq!(listed["steps"], json!([]), "the setup was touched");
}

// The removal an agent asks for.

fn held(answer: Answer) -> u64 {
    assert!(!answer.error, "an error: {}", answer.text);
    let rest = answer
        .text
        .strip_prefix("Waiting for the user's approval, request #")
        .unwrap_or_else(|| panic!("not held: {}", answer.text));
    rest.split('.').next().unwrap().parse().unwrap()
}

fn request(user: &User, number: u64) -> Value {
    user.call("approval.list", json!({})).unwrap()["requests"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["number"] == number)
        .cloned()
        .unwrap_or_else(|| panic!("no pending request #{number}"))
}

/// A root agent the user started in the workspace `login`: its MCP session.
fn root_in_login(user: &User) -> Mcp {
    let opened = user.received_requests("session/new").len();
    user.call(
        "agent.run",
        json!({"project": "app", "workspace": "login", "message": "hello"}),
    )
    .unwrap();
    let (url, authorization) = server_of(user, opened);
    Mcp::initialize(&url, &authorization)
}

/// The user's answer to request `number`, given with `args` on the command line: the agent's
/// delivery.
fn approve(user: &User, number: u64, args: &[&str]) -> Delivery {
    let number_text = number.to_string();
    let output = match args {
        ["--discard"] => user.discard(number),
        args => user.run(&[&["approve", number_text.as_str()][..], args].concat()),
    };
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let id = format!("approval-{number}");
    let store = || Store::open_read_only(&user.path("state/flottille/flottille.db")).unwrap();
    eventually("the answer", || store().delivery(&id).unwrap().is_some());
    store().delivery(&id).unwrap().unwrap()
}

#[test]
fn the_confirmation_checks_each_step_at_its_default_and_unchecking_one_skips_it() {
    let user = User::with_fake_agent().with_fake_escalation();
    project(&user);
    let (fake, record) = recorder(&user);
    let run = |word: &str| format!("sh {} {word}", fake.display());
    teardown(&user, json!({"label": "Drop", "run": run("drop")}));
    teardown(
        &user,
        json!({"label": "Free the port", "run": run("port"), "checked": false}),
    );
    let folder = ready(&user, "login");
    let mcp = root_in_login(&user);

    let number = held(mcp.call("workspace", json!({"action": "remove"})));

    let says: Vec<String> = serde_json::from_value(request(&user, number)["says"].clone()).unwrap();
    assert!(
        says.contains(&format!("Teardown step, checked: “Drop”: {}", run("drop"))),
        "{says:?}"
    );
    assert!(
        says.contains(&format!(
            "Teardown step, unchecked: “Free the port”: {}",
            run("port")
        )),
        "{says:?}"
    );
    // An unknown label is refused, and the request still waits.
    let output = user.run(&["approve", &number.to_string(), "--step", "Nope"]);
    assert!(!output.status.success());
    let error = String::from_utf8_lossy(&output.stderr);
    assert!(error.contains("has no teardown step \"Nope\""), "{error}");
    request(&user, number);

    // The user unchecks Drop and checks the port.
    let body = approve(&user, number, &["--step", "Free the port"]).body;

    assert!(body.contains("has now done it"), "{body}");
    assert!(
        body.contains("Its teardown step \"Free the port\" is done."),
        "{body}"
    );
    let ran = recorded(&record);
    assert_eq!(ran.len(), 1, "{ran:?}");
    assert!(ran[0].starts_with("port "), "{ran:?}");
    assert!(!folder.exists());
}

#[test]
fn an_agent_s_steps_set_the_boxes_of_its_card() {
    let user = User::with_fake_agent().with_fake_escalation();
    project(&user);
    teardown(
        &user,
        json!({"label": "Drop", "run": "tools/db own --drop"}),
    );
    ready(&user, "login");
    let mcp = root_in_login(&user);

    let refused = mcp.call("workspace", json!({"action": "remove", "steps": ["Nope"]}));
    assert!(refused.error, "{}", refused.text);
    assert!(
        refused.text.contains("has no teardown step \"Nope\""),
        "{}",
        refused.text
    );

    let number = held(mcp.call("workspace", json!({"action": "remove", "steps": []})));
    let says = request(&user, number)["says"].to_string();
    assert!(
        says.contains("Teardown step, unchecked: “Drop”: tools/db own --drop"),
        "{says}"
    );
}

#[test]
fn a_forced_removal_runs_a_failing_block_step_and_says_it() {
    let user = User::with_fake_agent().with_fake_escalation();
    project(&user);
    let failing = failing(&user);
    teardown(
        &user,
        json!({"label": "Drop the database", "run": format!("sh {}", failing.display()),
            "on_failure": "block"}),
    );
    let folder = ready(&user, "login");
    std::fs::write(folder.join("notes.txt"), "work in progress\n").unwrap();
    let mcp = root_in_login(&user);

    let number = held(mcp.call("workspace", json!({"action": "remove"})));
    let body = approve(&user, number, &["--discard"]).body;

    assert!(body.contains("has now done it"), "{body}");
    assert!(
        body.contains(
            "Its teardown step \"Drop the database\" failed, and the removal went on: dropping \
             app-login\ncannot reach the database"
        ),
        "{body}"
    );
    assert!(!folder.exists());
}

#[test]
fn a_removal_refused_by_its_checks_runs_no_step() {
    let user = User::new();
    project(&user);
    let (fake, record) = recorder(&user);
    teardown(
        &user,
        json!({"label": "Drop the database", "run": format!("sh {} drop", fake.display())}),
    );
    let folder = ready(&user, "login");
    std::fs::write(folder.join("notes.txt"), "work in progress\n").unwrap();

    let (code, message) = remove(&user, json!({})).unwrap_err();

    assert_eq!(code, "refused");
    assert!(message.contains("notes.txt"), "{message}");
    assert_eq!(recorded(&record), Vec::<String>::new(), "a step ran");
}

#[test]
fn a_step_that_leaves_work_in_the_workspace_refuses_the_removal_before_any_worktree_is_touched() {
    let user = User::new();
    project(&user);
    let other = script(&user, "readme.txt", "changed by the teardown\n");
    // An untracked file, then a tracked file edited: each is work git would not let go.
    for (label, line, left) in [
        (
            "Leave a file",
            "touch leftover.txt".to_owned(),
            "leftover.txt",
        ),
        (
            "Edit a file",
            format!("cp {} README.md", other.display()),
            "README.md",
        ),
    ] {
        user.call(
            "setup.add",
            json!({"project": "app", "teardown": true, "at": 1,
                "step": {"label": label, "run": line}}),
        )
        .unwrap();
        let name = format!("ws-{}", left.replace('.', "-").to_lowercase());
        let folder = ready(&user, &name);

        let (code, message) = remove(&user, json!({"name": name})).unwrap_err();

        assert_eq!(code, "refused", "{message}");
        assert!(
            message.contains(&format!("{left} holds work that is not committed")),
            "the refusal names what the teardown left: {message}"
        );
        assert!(message.contains("its teardown left"), "{message}");
        assert!(folder.join(".git").exists(), "a worktree was touched");
        assert!(
            workspace(&user, &name).is_ok(),
            "the workspace was forgotten"
        );
        user.call(
            "setup.remove",
            json!({"project": "app", "teardown": true, "number": 1}),
        )
        .unwrap();
    }
}

#[test]
fn a_removal_refused_once_its_teardown_ran_is_answered_and_never_asked_again() {
    let user = User::with_fake_agent().with_fake_escalation();
    project(&user);
    let record = user.path("record.txt");
    let drop = script(
        &user,
        "drop.sh",
        &format!("echo drop >> {}\ntouch leftover.txt\n", record.display()),
    );
    teardown(
        &user,
        json!({"label": "Drop", "run": format!("sh {}", drop.display())}),
    );
    ready(&user, "login");
    let mcp = root_in_login(&user);
    let number = held(mcp.call("workspace", json!({"action": "remove"})));

    let body = approve(&user, number, &[]).body;

    // The step ran: the agent is told why the removal stopped, and that it is not undone.
    assert!(body.contains("was not executed"), "{body}");
    assert!(body.contains("its teardown left"), "{body}");
    assert!(body.contains("leftover.txt"), "{body}");
    assert!(body.contains("is not undone"), "{body}");
    assert!(!body.contains("othing was done"), "{body}");
    let waiting = user.call("approval.list", json!({})).unwrap();
    assert_eq!(
        waiting["requests"],
        json!([]),
        "a second Allow would run it"
    );
    assert_eq!(recorded(&record), ["drop"]);
    assert!(workspace(&user, "login").is_ok());
}

/// A project `app` whose folder holds two repositories, `api` depending on `lib`.
fn two_repositories(user: &User) {
    let folder = user.path("work/app");
    for name in ["lib", "api"] {
        let dir = folder.join(name);
        user.git_init(&dir);
        std::fs::write(dir.join("README.md"), format!("{name}\n")).unwrap();
        user.git(&dir, &["add", "."]);
        user.git(&dir, &["commit", "--quiet", "-m", "start"]);
    }
    user.write_project_file(
        "app",
        &format!(
            "folder = \"{}\"\n[[repositories]]\npath = \"lib\"\n[[repositories]]\npath = \"api\"\n\
             depends_on = [\"lib\"]\n",
            folder.display()
        ),
    );
}

#[test]
fn a_step_for_each_repository_runs_in_each_one_dependents_first_with_its_path_filled() {
    let user = User::new();
    two_repositories(&user);
    let (fake, record) = recorder(&user);
    teardown(
        &user,
        json!({"label": "Each", "run": format!("sh {} {{repository}}", fake.display()),
            "for_each_repository": true}),
    );
    let folder = ready(&user, "login");

    let removed = remove(&user, json!({})).unwrap();

    assert_eq!(
        recorded(&record),
        [
            format!("api {} checkout", folder.join("api").display()),
            format!("lib {} checkout", folder.join("lib").display()),
        ],
        "the dependent first, then what it depends on"
    );
    assert_eq!(removed["teardown"][0]["outcome"], "done");
}

#[test]
fn a_step_in_a_repository_the_workspace_does_not_take_is_said_skipped() {
    let user = User::new();
    two_repositories(&user);
    let (fake, record) = recorder(&user);
    teardown(
        &user,
        json!({"label": "Lib only", "run": format!("sh {} lib", fake.display()),
            "repository": "lib"}),
    );
    user.call(
        "workspace.create",
        json!({"project": "app", "name": "login", "repositories": ["api"]}),
    )
    .unwrap();
    eventually("the setup's end", || {
        workspace(&user, "login").unwrap()["state"] == "ready"
    });

    let removed = remove(&user, json!({})).unwrap();

    assert_eq!(recorded(&record), Vec::<String>::new());
    assert_eq!(
        removed["teardown"],
        json!([{"label": "Lib only", "outcome": "skipped"}])
    );
}

#[test]
fn steps_on_a_request_already_decided_say_it_is_decided() {
    let user = User::with_fake_agent().with_fake_escalation();
    project(&user);
    teardown(
        &user,
        json!({"label": "Drop", "run": "tools/db own --drop"}),
    );
    ready(&user, "login");
    let mcp = root_in_login(&user);
    let number = held(mcp.call("workspace", json!({"action": "remove"})));
    user.call("approval.deny", json!({"number": number}))
        .unwrap();

    let (code, message) = user
        .call(
            "approval.approve",
            json!({"number": number, "steps": ["Nope"]}),
        )
        .unwrap_err();

    assert_eq!(code, "refused");
    assert!(message.contains("is already decided"), "{message}");
}

#[test]
fn the_confirmation_shows_each_teardown_step_with_its_values() {
    let user = User::with_fake_agent().with_fake_escalation();
    project(&user);
    let (fake, _) = recorder(&user);
    let file = user.project_file("app");
    let mut text = std::fs::read_to_string(&file).unwrap();
    text.push_str(&format!(
        "\n[tasks.drop]\nline = \"sh {}\"\n\
         params = [{{ name = \"db\", kind = \"string\", pattern = \"^[a-z -]+$\", flag = \"--db\" }}]\n",
        fake.display()
    ));
    std::fs::write(&file, text).unwrap();
    teardown(
        &user,
        json!({"label": "Drop", "task": "drop", "params": {"db": "app login"}}),
    );
    ready(&user, "login");
    let mcp = root_in_login(&user);
    let said = format!(
        "Teardown step, checked: “Drop”: sh {} --db 'app login'",
        fake.display()
    );

    // An agent's request card.
    let number = held(mcp.call("workspace", json!({"action": "remove"})));
    let says = request(&user, number)["says"].to_string();
    assert!(says.contains(&said), "{says}");
    // The command line's.
    let output = user.run(&["approvals"]);
    let listed = String::from_utf8_lossy(&output.stdout);
    assert!(listed.contains(&said), "{listed}");
}
