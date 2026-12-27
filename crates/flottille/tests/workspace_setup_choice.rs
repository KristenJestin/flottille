//! The scenarios of a setup chosen at each creation (`docs/projects.md`, "The setup";
//! `docs/workspaces.md`, "Preparation"): each step has a label and a default, and a creation runs
//! the steps it chooses, the others shown skipped and never run. On a throwaway repository with a
//! local bare remote and temporary XDG folders; the agents' creations through the fake agent's
//! MCP session.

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
    std::fs::write(folder.join(".gitignore"), ".env\n").unwrap();
    user.git(&folder, &["add", "."]);
    user.git(&folder, &["commit", "--quiet", "-m", "start"]);
    std::fs::write(folder.join(".env"), "NAME=invented\n").unwrap();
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

/// A fake outside every repository that writes, for each run, its first argument to `.record`
/// in the folder it runs in: a setup step writes in its workspace only.
fn recorder(user: &User) -> PathBuf {
    let fake = user.path("tools/fake.sh");
    std::fs::create_dir_all(fake.parent().unwrap()).unwrap();
    std::fs::write(&fake, "echo \"$1\" >> .record\n").unwrap();
    fake
}

/// What the steps of the workspace `name` recorded in its `folder` (`.` its own folder).
fn recorded_in(user: &User, name: &str, folder: &str) -> Vec<String> {
    let Ok(shown) = workspace(user, name) else {
        return Vec::new();
    };
    let at = Path::new(shown["folder"].as_str().unwrap()).join(folder);
    std::fs::read_to_string(at.join(".record"))
        .unwrap_or_default()
        .lines()
        .map(str::to_owned)
        .collect()
}

fn recorded(user: &User, name: &str) -> Vec<String> {
    recorded_in(user, name, ".")
}

/// The user adds a setup step, as in the window.
fn step(user: &User, step: Value) {
    user.call("setup.add", json!({"project": "app", "step": step}))
        .unwrap();
}

/// Three steps: `Install` (checked), `Own database` (unchecked) and `Seed` (checked), each
/// recording its word.
fn three_steps(user: &User) {
    let fake = recorder(user);
    let run = |word: &str| format!("sh {} {word}", fake.display());
    step(user, json!({"label": "Install", "run": run("install")}));
    step(
        user,
        json!({"label": "Own database", "run": run("own"), "checked": false}),
    );
    step(user, json!({"label": "Seed", "run": run("seed")}));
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

/// The workspace `name` made with `more` parameters, once ready.
fn ready(user: &User, name: &str, more: Value) -> Value {
    let mut asked = json!({"project": "app", "name": name});
    asked
        .as_object_mut()
        .unwrap()
        .extend(more.as_object().unwrap().clone());
    user.call("workspace.create", asked).unwrap();
    eventually("the setup's end", || {
        workspace(user, name).unwrap()["state"] != "preparing"
    });
    let shown = workspace(user, name).unwrap();
    assert_eq!(shown["state"], "ready", "{shown}");
    shown
}

/// The states of the steps of the setup, the worktrees left out.
fn states(shown: &Value) -> Vec<String> {
    shown["steps"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|step| step["kind"] != "worktree")
        .map(|step| step["state"].as_str().unwrap().to_owned())
        .collect()
}

#[test]
fn a_step_checked_false_does_not_run_when_none_is_chosen_and_is_shown_skipped() {
    let user = User::new();
    project(&user);
    three_steps(&user);

    let shown = ready(&user, "login", json!({}));

    assert_eq!(recorded(&user, "login"), ["install", "seed"]);
    assert_eq!(states(&shown), ["done", "skipped", "done"]);
    let output = user.run(&["workspace", "show", "app", "login"]);
    let text = String::from_utf8_lossy(&output.stdout);
    assert!(text.contains("skipped"), "{text}");
}

#[test]
fn step_runs_an_unchecked_step_in_order() {
    let user = User::new();
    project(&user);
    three_steps(&user);

    let output = user.run(&[
        "workspace",
        "create",
        "app",
        "login",
        "--step",
        "Seed",
        "--step",
        "Own database",
    ]);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    eventually("the setup's end", || {
        workspace(&user, "login").unwrap()["state"] == "ready"
    });

    assert_eq!(
        recorded(&user, "login"),
        ["own", "seed"],
        "in the setup's order"
    );
    let shown = workspace(&user, "login").unwrap();
    assert_eq!(states(&shown), ["skipped", "done", "done"]);
}

#[test]
fn a_checked_step_left_out_of_steps_does_not_run() {
    let user = User::new();
    project(&user);
    three_steps(&user);

    let shown = ready(&user, "login", json!({"steps": ["Install"]}));

    assert_eq!(recorded(&user, "login"), ["install"]);
    assert_eq!(states(&shown), ["done", "skipped", "skipped"]);
}

#[test]
fn no_steps_makes_only_the_worktrees() {
    let user = User::new();
    project(&user);
    three_steps(&user);

    let output = user.run(&["workspace", "create", "app", "login", "--no-steps"]);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    eventually("the setup's end", || {
        workspace(&user, "login").unwrap()["state"] == "ready"
    });

    assert_eq!(recorded(&user, "login"), Vec::<String>::new());
    let shown = workspace(&user, "login").unwrap();
    assert_eq!(states(&shown), ["skipped", "skipped", "skipped"]);
    let worktree = &shown["steps"][0];
    assert_eq!(worktree["kind"], "worktree");
    assert_eq!(worktree["state"], "done");
}

#[test]
fn an_unknown_label_is_refused_naming_the_steps() {
    let user = User::new();
    project(&user);
    three_steps(&user);

    let (code, message) = user
        .call(
            "workspace.create",
            json!({"project": "app", "name": "login", "steps": ["Seed", "Nope"]}),
        )
        .unwrap_err();

    assert_eq!(code, "refused");
    assert_eq!(
        message,
        "project app has no setup step \"Nope\", nothing was made: its setup steps are \
         \"Install\", \"Own database\", \"Seed\""
    );
    assert!(workspace(&user, "login").is_err(), "a workspace was made");
}

#[test]
fn a_project_file_without_label_or_checked_runs_every_step() {
    let user = User::new();
    let folder = project(&user);
    let fake = recorder(&user);
    user.write_project_file(
        "app",
        &format!(
            "folder = \"{}\"\n[[repositories]]\npath = \".\"\n\
             [[setup]]\ncopy = [\".env\"]\n\
             [[setup]]\nrun = \"sh {} install\"\n",
            folder.display(),
            fake.display()
        ),
    );

    let shown = ready(&user, "login", json!({}));

    assert_eq!(states(&shown), ["done", "done"]);
    assert_eq!(recorded(&user, "login"), ["install"]);
    // Named by its kind and target, a step without a label is chosen as any other.
    let listed = user.call("setup.list", json!({"project": "app"})).unwrap();
    assert_eq!(listed["steps"][0]["name"], "copy .env", "{listed}");
    assert_eq!(listed["steps"][0]["checked"], true, "{listed}");
    let shown = ready(&user, "only-copy", json!({"steps": ["copy .env"]}));
    assert_eq!(states(&shown), ["done", "skipped"]);
    assert_eq!(recorded(&user, "only-copy"), Vec::<String>::new());
}

#[test]
fn prepare_never_runs_a_step_left_out() {
    let user = User::new();
    project(&user);
    three_steps(&user);
    ready(&user, "login", json!({"steps": ["Install"]}));

    user.call(
        "workspace.prepare",
        json!({"project": "app", "name": "login"}),
    )
    .ok();
    eventually("the setup's end", || {
        workspace(&user, "login").unwrap()["state"] == "ready"
    });

    assert_eq!(recorded(&user, "login"), ["install"]);
    assert_eq!(
        states(&workspace(&user, "login").unwrap()),
        ["done", "skipped", "skipped"]
    );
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
fn a_step_for_each_repository_is_one_choice_for_all_its_repositories() {
    let user = User::new();
    two_repositories(&user);
    let fake = recorder(&user);
    step(
        &user,
        json!({"label": "Each", "run": format!("sh {} {{repository}}", fake.display()),
            "for_each_repository": true}),
    );
    step(
        &user,
        json!({"label": "Once", "run": format!("sh {} once", fake.display())}),
    );

    let shown = ready(&user, "login", json!({"steps": ["Each"]}));

    assert_eq!(recorded_in(&user, "login", "lib"), ["lib"]);
    assert_eq!(recorded_in(&user, "login", "api"), ["api"]);
    assert_eq!(states(&shown), ["done", "done", "skipped"]);
    let shown = ready(&user, "other", json!({"steps": ["Once"]}));
    assert_eq!(states(&shown), ["skipped", "skipped", "done"]);
}

#[test]
fn two_steps_alike_in_two_repositories_are_two_choices() {
    let user = User::new();
    two_repositories(&user);
    let fake = recorder(&user);
    let line = format!("sh {} install", fake.display());
    for repository in ["lib", "api"] {
        step(&user, json!({"run": line, "repository": repository}));
    }
    let listed = user.call("setup.list", json!({"project": "app"})).unwrap();
    let names: Vec<&str> = listed["steps"]
        .as_array()
        .unwrap()
        .iter()
        .map(|step| step["name"].as_str().unwrap())
        .collect();
    assert_eq!(
        names,
        [format!("run {line} in lib"), format!("run {line} in api")]
    );

    let shown = ready(
        &user,
        "login",
        json!({"steps": [format!("run {line} in api")]}),
    );

    assert_eq!(states(&shown), ["skipped", "done"]);
    assert_eq!(recorded_in(&user, "login", "lib"), Vec::<String>::new());
    assert_eq!(recorded_in(&user, "login", "api"), ["install"]);
}

#[test]
fn the_setup_methods_write_label_and_checked() {
    let user = User::new();
    project(&user);
    step(
        &user,
        json!({"label": "Own database", "run": "tools/db own", "checked": false}),
    );
    step(&user, json!({"copy": [".env"]}));
    let file = user.path("config/flottille/projects/app.toml");
    let text = std::fs::read_to_string(&file).unwrap();
    assert!(
        text.contains("label = \"Own database\"\nchecked = false\nrun = \"tools/db own\""),
        "{text}"
    );

    user.call(
        "setup.edit",
        json!({"project": "app", "number": 1, "step": {"label": "Own db", "run": "tools/db own"}}),
    )
    .unwrap();
    let listed = user.call("setup.list", json!({"project": "app"})).unwrap();
    assert_eq!(listed["steps"][0]["label"], "Own db", "{listed}");
    assert_eq!(listed["steps"][0]["checked"], true, "{listed}");

    // Two steps one label: a creation names a step by it.
    let (code, message) = user
        .call(
            "setup.add",
            json!({"project": "app", "step": {"label": "Own db", "run": "make"}}),
        )
        .unwrap_err();
    assert_eq!(code, "refused");
    assert_eq!(
        message,
        "setup[2].label: another step is named \"Own db\": a creation names a step by its \
         label or, without one, by its kind and target"
    );
}

// The creations an agent asks for.

fn held(answer: Answer) -> u64 {
    assert!(!answer.error, "an error: {}", answer.text);
    let rest = answer
        .text
        .strip_prefix("Waiting for the user's approval, request #")
        .unwrap_or_else(|| panic!("not held: {}", answer.text));
    rest.split('.').next().unwrap().parse().unwrap()
}

fn says(user: &User, number: u64) -> Vec<String> {
    let request = user.call("approval.list", json!({})).unwrap()["requests"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["number"] == number)
        .cloned()
        .unwrap_or_else(|| panic!("no pending request #{number}"));
    serde_json::from_value(request["says"].clone()).unwrap()
}

/// A root agent the user started in the project folder: its MCP session.
fn root(user: &User) -> Mcp {
    let opened = user.received_requests("session/new").len();
    user.call("agent.run", json!({"project": "app", "message": "hello"}))
        .unwrap();
    let (url, authorization) = server_of(user, opened);
    Mcp::initialize(&url, &authorization)
}

/// The user's answer to request `number`, given with `args` on the command line: the agent's
/// delivery.
fn approve(user: &User, number: u64, args: &[&str]) -> Delivery {
    let number_text = number.to_string();
    let output = user.run(&[&["approve", number_text.as_str()][..], args].concat());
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
fn the_workspace_tool_s_create_chooses_the_steps_and_its_card_shows_them() {
    let user = User::with_fake_agent().with_fake_escalation();
    project(&user);
    three_steps(&user);
    let mcp = root(&user);

    let refused = mcp.call(
        "workspace",
        json!({"action": "create", "name": "login", "steps": ["Nope"]}),
    );
    assert!(refused.error, "{}", refused.text);
    assert!(
        refused.text.contains("has no setup step \"Nope\""),
        "{}",
        refused.text
    );

    let number = held(mcp.call(
        "workspace",
        json!({"action": "create", "name": "login", "steps": ["Own database"]}),
    ));
    let said = says(&user, number);
    let fake = user.path("tools/fake.sh");
    for line in [
        format!(
            "Setup step, unchecked: “Install”: run `sh {} install`",
            fake.display()
        ),
        format!(
            "Setup step, checked: “Own database”: run `sh {} own`",
            fake.display()
        ),
        format!(
            "Setup step, unchecked: “Seed”: run `sh {} seed`",
            fake.display()
        ),
    ] {
        assert!(
            said.iter().any(|said| said.starts_with(&line)),
            "{line} in {said:?}"
        );
    }
    // An unknown label in the answer is refused, and the request still waits.
    let output = user.run(&["approve", &number.to_string(), "--step", "Nope"]);
    assert!(!output.status.success());
    let error = String::from_utf8_lossy(&output.stderr);
    assert!(error.contains("has no setup step \"Nope\""), "{error}");
    says(&user, number);

    // The user chooses again: the seed alone.
    let body = approve(&user, number, &["--step", "Seed"]).body;

    assert!(body.contains("Workspace login created"), "{body}");
    eventually("the setup's end", || {
        workspace(&user, "login").unwrap()["state"] == "ready"
    });
    assert_eq!(recorded(&user, "login"), ["seed"]);
}

#[test]
fn a_step_the_user_checks_on_the_card_is_judged_and_a_refused_line_stays_refused() {
    let user = User::with_fake_agent().with_fake_escalation();
    project(&user);
    three_steps(&user);
    step(
        &user,
        json!({"label": "Read the passwords", "run": "cat /etc/shadow", "checked": false}),
    );
    let mcp = root(&user);
    let number = held(mcp.call("workspace", json!({"action": "create", "name": "login"})));

    let body = approve(
        &user,
        number,
        &["--step", "Install", "--step", "Read the passwords"],
    )
    .body;

    assert!(body.contains("was not executed"), "{body}");
    assert!(body.contains("login's place"), "{body}");
    assert!(workspace(&user, "login").is_err(), "the workspace was made");
}

#[test]
fn a_setup_task_rewritten_while_the_creation_is_held_is_a_change_of_situation() {
    let user = User::with_fake_agent().with_fake_escalation();
    project(&user);
    let file = user.project_file("app");
    let text = std::fs::read_to_string(&file).unwrap();
    std::fs::write(&file, format!("{text}\n[tasks.db]\nline = \"make db\"\n")).unwrap();
    step(&user, json!({"task": "db"}));
    let mcp = root(&user);
    let number = held(mcp.call("workspace", json!({"action": "create", "name": "login"})));

    // The task the step runs is rewritten while the request waits.
    let text = std::fs::read_to_string(&file).unwrap();
    std::fs::write(&file, text.replace("\"make db\"", "\"sudo make db\"")).unwrap();
    user.call("approval.approve", json!({"number": number}))
        .unwrap();
    let again = user.asked_again(number);

    assert!(again["reasons"].to_string().contains("sudo"), "{again}");
    assert!(workspace(&user, "login").is_err(), "the workspace was made");
}

#[test]
fn a_task_of_the_setup_edited_after_the_request_is_not_run_by_its_allow() {
    let user = User::with_fake_agent();
    project(&user);
    let fake = recorder(&user);
    let line = |word: &str| format!("sh {} {word}", fake.display());
    user.call(
        "task.add",
        json!({"project": "app", "name": "seed", "line": line("first")}),
    )
    .unwrap();
    step(&user, json!({"task": "seed"}));
    let mcp = root(&user);
    let create = held(mcp.call("workspace", json!({"action": "create", "name": "login"})));
    let launch = held(mcp.call(
        "agent_launch",
        json!({"title": "worker", "brief": "Write the tests.", "kind": "handed",
            "base": "base branch", "new_workspace": "search"}),
    ));
    for number in [create, launch] {
        let said = says(&user, number).join("\n");
        let runs = format!("It runs `{}` in the workspace folder", line("first"));
        assert!(said.contains(&runs), "{said}");
    }

    user.call(
        "task.edit",
        json!({"project": "app", "name": "seed", "line": line("another")}),
    )
    .unwrap();
    for (number, name) in [(create, "login"), (launch, "search")] {
        user.call("approval.approve", json!({"number": number}))
            .unwrap();

        let again = user.asked_again(number);
        assert!(again["says"].to_string().contains("another"), "{again}");
        assert!(
            again["reasons"]
                .to_string()
                .contains("what a task of its setup runs"),
            "{again}"
        );
        assert!(workspace(&user, name).is_err(), "{name} was made");
    }
}

#[test]
fn agent_launch_with_new_workspace_and_steps_runs_those_and_its_card_lists_them() {
    let user = User::with_fake_agent().with_fake_escalation();
    project(&user);
    three_steps(&user);
    let mcp = root(&user);

    let number = held(mcp.call(
        "agent_launch",
        json!({"title": "worker", "brief": "Write the tests.", "kind": "handed",
            "base": "base branch", "new_workspace": "login", "steps": ["Own database", "Seed"]}),
    ));
    let said = says(&user, number);
    assert!(
        said.iter()
            .any(|said| said.starts_with("Setup step, unchecked: “Install”")),
        "{said:?}"
    );
    assert!(
        said.iter()
            .any(|said| said.starts_with("Setup step, checked: “Own database”")),
        "{said:?}"
    );
    assert!(
        said.iter()
            .any(|said| said.starts_with("Setup step, checked: “Seed”")),
        "{said:?}"
    );

    approve(&user, number, &[]);
    eventually("the setup's end", || {
        workspace(&user, "login").is_ok_and(|shown| shown["state"] == "ready")
    });
    assert_eq!(recorded(&user, "login"), ["own", "seed"]);
}

#[test]
fn a_task_of_the_setup_edited_while_its_creation_with_a_base_is_checked_is_not_run() {
    // A `git` that waits in the check of the base's name, once the test arms it.
    let user = User::with_fake_agent();
    let real = std::process::Command::new("sh")
        .args(["-c", "command -v git"])
        .output()
        .unwrap();
    let real = String::from_utf8(real.stdout).unwrap().trim().to_owned();
    let [armed, waits, release] = ["armed", "waits", "release"].map(|name| user.path(name));
    let script = user.path("fake-git");
    std::fs::write(
        &script,
        format!(
            "#!/bin/sh\ncase \"$*\" in *check-ref-format*)\n  if [ -e '{}' ]; then touch '{}'; \
             while [ ! -e '{}' ]; do sleep 0.05; done; fi;;\nesac\nexec '{real}' \"$@\"\n",
            armed.display(),
            waits.display(),
            release.display()
        ),
    )
    .unwrap();
    std::fs::set_permissions(&script, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
    let user = user.with_env("FLOTTILLE_TEST_GIT", script.to_str().unwrap());
    project(&user);
    let task = |method: &str, line: &str| {
        user.call(
            method,
            json!({"project": "app", "name": "seed", "line": line}),
        )
        .unwrap();
    };
    task("task.add", "touch first.txt");
    step(&user, json!({"task": "seed"}));
    let mcp = root(&user);
    let number = held(mcp.call(
        "workspace",
        json!({"action": "create", "name": "login", "base": {".": "main"}}),
    ));

    std::fs::write(&armed, "").unwrap();
    user.call("approval.approve", json!({"number": number}))
        .unwrap();
    eventually("the base checked", || waits.exists());
    task("task.edit", "touch another.txt");
    std::fs::write(&release, "").unwrap();

    let again = user.asked_again(number);
    assert!(again["says"].to_string().contains("another.txt"), "{again}");
    assert!(workspace(&user, "login").is_err(), "the workspace was made");
}
