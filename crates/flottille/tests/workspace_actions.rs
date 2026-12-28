//! The scenarios of the `workspace` family (`docs/tools.md`, "The workspace"): a root reads the
//! project's workspaces at once; creating one, resuming its preparation and linking its ticket go
//! through the gate, creating and resuming judged as running each setup step they play (held for
//! the user in Ask, judged in Auto); a child has none of it; `agent_launch` with `new_workspace`
//! is judged the same. The agents are the fake agent's sessions, driven through their MCP server,
//! on throwaway repositories and temporary XDG folders; a fake of each escalating program stands
//! first on the runs' `PATH`.

use crate::common;

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use common::User;
use common::mcp::{Answer, Mcp, server_of};
use flottille_core::approval::Delivery;
use flottille_core::store::Store;
use serde_json::{Value, json};

fn user() -> User {
    User::with_fake_agent().with_fake_escalation()
}

/// A user whose sessions start in Auto with a judge that allows every call to judge: what is
/// still held is base.
fn judged_user() -> User {
    User::with_fake_agent()
        .with_fake_escalation()
        .with_allowing_judge()
}

/// A project `app` that is one repository holding `flaky.sh`, which fails until the file `ok`
/// of the user's folder exists, and `.env` left out of git.
fn project(user: &User) -> PathBuf {
    let folder = user.path("work/app");
    user.git_init(&folder);
    let flaky = folder.join("flaky.sh");
    std::fs::write(
        &flaky,
        format!("#!/bin/sh\ntest -f {}\n", user.path("ok").display()),
    )
    .unwrap();
    std::fs::set_permissions(&flaky, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
    std::fs::write(folder.join(".gitignore"), ".env\n").unwrap();
    user.git(&folder, &["add", "."]);
    user.git(&folder, &["commit", "--quiet", "-m", "start"]);
    std::fs::write(folder.join(".env"), "TOKEN=invented\n").unwrap();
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

/// The user adds a step to the project's setup, as in the window.
fn step(user: &User, step: Value) {
    user.call("setup.add", json!({"project": "app", "step": step}))
        .unwrap();
}

/// A root agent the user started in the project folder: its id and MCP session.
fn root(user: &User) -> (String, Mcp) {
    let opened = user.received_requests("session/new").len();
    let answer = user
        .call("agent.run", json!({"project": "app", "message": "hello"}))
        .unwrap();
    let (url, authorization) = server_of(user, opened);
    (
        answer["agent"]["id"].as_str().unwrap().to_owned(),
        Mcp::initialize(&url, &authorization),
    )
}

fn eventually(what: &str, check: impl Fn() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(20);
    while !check() {
        assert!(Instant::now() < deadline, "{what} never happened");
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn held(answer: Answer) -> u64 {
    assert!(!answer.error, "an error: {}", answer.text);
    let rest = answer
        .text
        .strip_prefix("Waiting for the user's approval, request #")
        .unwrap_or_else(|| panic!("not held: {}", answer.text));
    rest.split('.').next().unwrap().parse().unwrap()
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

fn request(user: &User, number: u64) -> Value {
    user.call("approval.list", json!({})).unwrap()["requests"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["number"] == number)
        .cloned()
        .unwrap_or_else(|| panic!("no pending request #{number}"))
}

fn no_request(user: &User) -> bool {
    user.call("approval.list", json!({})).unwrap()["requests"]
        .as_array()
        .unwrap()
        .is_empty()
}

/// The user answers request `number` with `answer` (`approve` or `deny`): the agent's delivery.
fn answer(user: &User, answer: &str, number: u64) -> Delivery {
    let output = user.run(&[answer, &number.to_string()]);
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

fn workspace(user: &User, name: &str) -> Result<Value, (String, String)> {
    user.call("workspace.show", json!({"project": "app", "name": name}))
}

/// The prompts the judge was given, in order.
fn judge_prompts(user: &User) -> Vec<String> {
    user.judge_received()
        .iter()
        .filter(|e| e["received"]["method"] == "session/prompt")
        .map(|e| {
            e["received"]["params"]["prompt"][0]["text"]
                .as_str()
                .unwrap()
                .to_owned()
        })
        .collect()
}

#[test]
fn the_workspaces_are_listed_and_shown_at_once() {
    let user = user();
    project(&user);
    step(&user, json!({"copy": [".env"]}));
    let (_, mcp) = root(&user);

    let none = done(mcp.call("workspace", json!({"action": "list"})));
    assert!(none.contains("no workspace"), "{none}");
    user.call(
        "workspace.create",
        json!({"project": "app", "name": "login"}),
    )
    .unwrap();
    eventually("the setup's end", || {
        workspace(&user, "login").unwrap()["state"] == "ready"
    });

    let listed = done(mcp.call("workspace", json!({"action": "list"})));
    assert!(listed.contains("- login: ready"), "{listed}");
    let shown = done(mcp.call("workspace", json!({"action": "show", "name": "login"})));
    assert!(shown.contains("Workspace login: ready"), "{shown}");
    assert!(shown.contains("copy .env"), "{shown}");
    assert!(
        shown.contains(": done · "),
        "a step done says how long it took: {shown}"
    );
    assert!(
        shown.contains("Ready in "),
        "and the workspace its total: {shown}"
    );
    let unknown = refused(mcp.call("workspace", json!({"action": "show", "name": "nope"})));
    assert!(unknown.contains("login"), "{unknown}");
    assert!(no_request(&user));
}

#[test]
fn create_is_held_in_ask_done_on_approval_and_not_on_refusal() {
    let user = user();
    project(&user);
    step(&user, json!({"copy": [".env.example"]}));
    let (_, mcp) = root(&user);

    let number = held(mcp.call("workspace", json!({"action": "create", "name": "login"})));
    let asked = request(&user, number);
    assert_eq!(asked["kind"], "action", "{asked}");
    assert_eq!(asked["class"], "judge", "{asked}");
    let says = asked["says"].to_string();
    assert!(says.contains("Create the workspace login"), "{says}");
    assert!(
        says.contains("Setup step, checked: “copy .env.example”: copy .env.example"),
        "{says}"
    );
    assert!(workspace(&user, "login").is_err(), "made before the answer");
    let body = answer(&user, "deny", number).body;
    assert!(!body.contains("has now done it"), "{body}");
    assert!(workspace(&user, "login").is_err(), "made on a refusal");

    let number = held(mcp.call("workspace", json!({"action": "create", "name": "login"})));
    let body = answer(&user, "approve", number).body;
    assert!(body.contains("Workspace login created"), "{body}");
    eventually("the setup's end", || {
        workspace(&user, "login").unwrap()["state"] == "ready"
    });
    assert_eq!(user.escalations(), Vec::<String>::new(), "a call ran");
}

#[test]
fn create_is_judged_in_auto_with_the_setup_s_lines_in_the_judge_s_input() {
    let user = judged_user();
    project(&user);
    step(&user, json!({"run": "./flaky.sh --setup-line"}));
    std::fs::write(user.path("ok"), "").unwrap();
    let (_, mcp) = root(&user);

    let text = done(mcp.call("workspace", json!({"action": "create", "name": "login"})));
    assert!(text.contains("Workspace login created"), "{text}");
    let prompts = judge_prompts(&user);
    let prompt = prompts.last().expect("the judge was asked");
    let setup = prompt
        .split("<setup>")
        .nth(1)
        .and_then(|rest| rest.split("</setup>").next())
        .unwrap_or_else(|| panic!("no setup block: {prompt}"));
    assert!(
        setup.contains("1. run `./flaky.sh --setup-line`"),
        "{prompt}"
    );
    eventually("the setup's end", || {
        workspace(&user, "login").unwrap()["state"] == "ready"
    });
}

#[test]
fn a_setup_holding_a_base_line_makes_create_base() {
    let user = judged_user();
    project(&user);
    step(&user, json!({"copy": [".env.example"]}));
    step(&user, json!({"run": "sudo make install"}));
    let (_, mcp) = root(&user);

    let number = held(mcp.call("workspace", json!({"action": "create", "name": "login"})));
    let asked = request(&user, number);
    assert_eq!(asked["class"], "base", "{asked}");
    let reasons = asked["reasons"].to_string();
    assert!(reasons.contains("step 2 of the setup"), "{reasons}");
    assert!(reasons.contains("sudo"), "{reasons}");
    assert!(workspace(&user, "login").is_err(), "made before the answer");
    assert_eq!(user.escalations(), Vec::<String>::new(), "a call ran");
}

#[test]
fn a_setup_s_own_link_and_secret_copy_steps_do_not_make_create_base() {
    let user = judged_user();
    project(&user);
    step(&user, json!({"copy": [".env"]}));
    step(&user, json!({"root_entries": true}));
    let (_, mcp) = root(&user);

    let text = done(mcp.call("workspace", json!({"action": "create", "name": "login"})));
    assert!(text.contains("Workspace login created"), "{text}");
    assert!(no_request(&user));
    let prompts = judge_prompts(&user);
    let prompt = prompts.last().expect("the judge was asked");
    let setup = prompt
        .split("<setup>")
        .nth(1)
        .and_then(|rest| rest.split("</setup>").next())
        .unwrap_or_else(|| panic!("no setup block: {prompt}"));
    assert!(setup.contains("1. copy .env"), "{prompt}");
    assert!(setup.contains("2. link"), "{prompt}");
    assert!(prompt.contains("sensitive name"), "{prompt}");
    assert!(prompt.contains("user's checkout"), "{prompt}");
    eventually("the setup's end", || {
        workspace(&user, "login").unwrap()["state"] == "ready"
    });
}

#[test]
fn prepare_resumes_a_failed_preparation() {
    let user = user();
    project(&user);
    step(&user, json!({"run": "./flaky.sh"}));
    user.call(
        "workspace.create",
        json!({"project": "app", "name": "login"}),
    )
    .unwrap();
    eventually("the setup's failure", || {
        workspace(&user, "login").unwrap()["state"] == "failed"
    });
    let (_, mcp) = root(&user);

    let number = held(mcp.call("workspace", json!({"action": "prepare", "name": "login"})));
    let asked = request(&user, number);
    assert_eq!(asked["kind"], "action", "{asked}");
    let says = asked["says"].to_string();
    assert!(says.contains("run `./flaky.sh`"), "{says}");
    std::fs::write(user.path("ok"), "").unwrap();
    let body = answer(&user, "approve", number).body;
    assert!(body.contains("has now done it"), "{body}");
    eventually("the setup's end", || {
        workspace(&user, "login").unwrap()["state"] == "ready"
    });
    let ready = refused(mcp.call("workspace", json!({"action": "prepare", "name": "login"})));
    assert!(ready.contains("nothing to resume"), "{ready}");
}

#[test]
fn link_ticket_links_a_ticket() {
    let user = user().with_fake_acli();
    project(&user);
    user.call(
        "project.set_settings",
        json!({"name": "app", "repositories": [],
            "tracker": {"kind": "jira", "site": "example.atlassian.net", "projects": ["ABC"]}}),
    )
    .unwrap();
    user.call(
        "workspace.create",
        json!({"project": "app", "name": "login"}),
    )
    .unwrap();
    let (_, mcp) = root(&user);

    let wrong = refused(mcp.call(
        "workspace",
        json!({"action": "link_ticket", "name": "login", "ticket": "#12"}),
    ));
    assert!(wrong.contains("Jira"), "{wrong}");
    let number = held(mcp.call(
        "workspace",
        json!({"action": "link_ticket", "name": "login", "ticket": "ABC-12"}),
    ));
    let asked = request(&user, number);
    assert_eq!(asked["class"], "judge", "{asked}");
    assert!(asked["says"].to_string().contains("ABC-12"), "{asked}");
    answer(&user, "approve", number);
    assert_eq!(workspace(&user, "login").unwrap()["ticket"], "ABC-12");
}

#[test]
fn a_child_reads_the_workspaces_and_is_refused_the_root_s_writes() {
    let user = user();
    project(&user);
    let (_, lead) = root(&user);
    let opened = user.received_requests("session/new").len();
    let launched = lead.call(
        "agent_launch",
        json!({"kind": "child", "title": "worker", "brief": "Write the tests."}),
    );
    assert!(!launched.error, "{}", launched.text);
    let (url, authorization) = server_of(&user, opened);
    let child = Mcp::initialize(&url, &authorization);

    // Since #141 every agent has the family: a child reads it, and its writes are refused.
    assert!(child.names().contains(&"workspace".to_owned()));
    let listed = child.call("workspace", json!({"action": "list"}));
    assert!(!listed.error, "{}", listed.text);
    for action in ["create", "prepare", "link_ticket", "remove"] {
        let text = refused(child.call(
            "workspace",
            json!({"action": action, "name": "x", "ticket": "#1"}),
        ));
        assert!(text.contains("ask your parent (ask)"), "{text}");
    }
    assert!(no_request(&user));
}

#[test]
fn agent_launch_with_new_workspace_is_judged_the_same() {
    let user = judged_user();
    project(&user);
    step(&user, json!({"run": "sudo make install"}));
    let (_, mcp) = root(&user);

    let created = held(mcp.call("workspace", json!({"action": "create", "name": "a"})));
    let launched = held(mcp.call(
        "agent_launch",
        json!({"title": "worker", "brief": "Write the tests.", "base": "base branch", "new_workspace": "a", "kind": "handed"}),
    ));
    let (created, launched) = (request(&user, created), request(&user, launched));
    assert_eq!(launched["class"], "base", "{launched}");
    assert_eq!(launched["kind"], "action", "{launched}");
    for reason in created["reasons"].as_array().unwrap() {
        assert!(
            launched["reasons"].as_array().unwrap().contains(reason),
            "{launched}"
        );
    }
    assert!(
        launched["says"]
            .to_string()
            .contains("run `sudo make install`"),
        "{launched}"
    );
    assert!(workspace(&user, "a").is_err(), "made before the answer");
    assert_eq!(user.escalations(), Vec::<String>::new(), "a call ran");
}

#[test]
fn an_agent_s_create_in_a_repository_with_no_remote_starts_from_the_local_branch() {
    let user = judged_user();
    let folder = project(&user);
    user.git(&folder, &["remote", "remove", "origin"]);
    let (_, mcp) = root(&user);

    let text = done(mcp.call("workspace", json!({"action": "create", "name": "login"})));

    assert!(text.contains("Workspace login created"), "{text}");
    assert!(
        text.contains(" In the project folder, no remote origin: started from the local main."),
        "{text}"
    );
    let made = workspace(&user, "login").unwrap();
    assert_eq!(
        made["repositories"][0]["base"]["note"],
        "no remote origin: started from the local main"
    );
    eventually("the setup's end", || {
        workspace(&user, "login").unwrap()["state"] == "ready"
    });
    assert_eq!(user.escalations(), Vec::<String>::new(), "a call ran");
}

// An agent removes its own workspace (#375), in its session's mode (#1921); once allowed, the tree's
// commands in it are stopped, the removal checks as the user's does, and the session goes on in
// `main`.

/// The ready workspace `login` of the project.
fn login(user: &User) -> PathBuf {
    let made = user
        .call(
            "workspace.create",
            json!({"project": "app", "name": "login"}),
        )
        .unwrap();
    eventually("the setup's end", || {
        workspace(user, "login").unwrap()["state"] == "ready"
    });
    PathBuf::from(made["folder"].as_str().unwrap())
}

/// A root agent the user started in the workspace `login`: its id and MCP session.
fn root_in_login(user: &User) -> (String, Mcp) {
    let opened = user.received_requests("session/new").len();
    let answer = user
        .call(
            "agent.run",
            json!({"project": "app", "workspace": "login", "message": "hello"}),
        )
        .unwrap();
    let (url, authorization) = server_of(user, opened);
    (
        answer["agent"]["id"].as_str().unwrap().to_owned(),
        Mcp::initialize(&url, &authorization),
    )
}

fn agent(user: &User, id: &str) -> Value {
    user.call("agent.show", json!({"agent": id})).unwrap()["agent"].clone()
}

fn store(user: &User) -> Store {
    Store::open_read_only(&user.path("state/flottille/flottille.db")).unwrap()
}

#[test]
fn an_agent_removes_its_own_workspace_once_the_user_allows_it() {
    let user = user();
    project(&user);
    let folder = login(&user);
    let (_, mcp) = root_in_login(&user);

    let number = held(mcp.call("workspace", json!({"action": "remove"})));

    let says = request(&user, number)["says"].to_string();
    assert!(says.contains("Remove the workspace login"), "{says}");
    assert!(says.contains("Nothing would be lost"), "{says}");
    assert!(
        says.contains("This session then goes on in the project's folder (main)"),
        "{says}"
    );
    assert!(folder.exists(), "removed before the answer");
    let body = answer(&user, "approve", number).body;
    assert!(body.contains("has now done it"), "{body}");
    assert!(
        body.contains(
            "The workspace login is removed; you now work in the project's folder (main)"
        ),
        "{body}"
    );
    assert!(!folder.exists());
    assert_eq!(workspace(&user, "login").unwrap_err().0, "not-found");
    assert_eq!(user.escalations(), Vec::<String>::new(), "a call ran");
}

#[test]
fn an_agent_removing_its_workspace_of_a_moved_project_goes_on_in_the_folder_of_now() {
    let user = user();
    let app = project(&user);
    let folder = login(&user);
    let (id, mcp) = root_in_login(&user);
    let moved = user.path("work/moved");
    std::fs::rename(&app, &moved).unwrap();
    let text = std::fs::read_to_string(user.project_file("app")).unwrap();
    let edited = text.replace(app.to_str().unwrap(), moved.to_str().unwrap());
    user.write_project_file("app", &edited);
    user.git(&moved, &["worktree", "repair"]);

    let number = held(mcp.call("workspace", json!({"action": "remove"})));
    let body = answer(&user, "approve", number).body;

    let said = format!("the project's folder (main), {}:", moved.display());
    assert!(body.contains(&said), "{body}");
    assert!(!folder.exists());
    assert_eq!(agent(&user, &id)["folder"], json!(moved));
}

#[test]
fn its_running_commands_are_stopped_first_and_the_card_names_them() {
    let user = user();
    project(&user);
    let folder = login(&user);
    let (id, mcp) = root_in_login(&user);
    let number = held(mcp.call("run", json!({"line": "sleep 300", "timeout": 1})));
    answer(&user, "approve", number);
    let running = || {
        store(&user)
            .running_runs()
            .unwrap()
            .into_iter()
            .filter(|run| run.agent.as_deref() == Some(id.as_str()))
            .collect::<Vec<_>>()
    };
    eventually("the run", || running().len() == 1);
    let run = running()[0].id.clone();

    let number = held(mcp.call("workspace", json!({"action": "remove"})));

    let says = request(&user, number)["says"].to_string();
    assert!(
        says.contains("Stop the commands of this session running in it: sleep 300"),
        "{says}"
    );
    let body = answer(&user, "approve", number).body;
    assert!(body.contains("has now done it"), "{body}");
    assert!(running().is_empty());
    assert_eq!(
        store(&user).run(&run).unwrap().unwrap().state,
        flottille_core::run::RunState::Stopped
    );
    assert!(!folder.exists());
}

/// Stopped by the removal its agent asked for, not by the user: its result says so, and the
/// agent that removed it is not told as if the user had stopped it.
#[test]
fn its_commands_stopped_by_the_removal_say_so() {
    let user = user();
    project(&user);
    login(&user);
    let (id, mcp) = root_in_login(&user);
    let number = held(mcp.call("run", json!({"line": "sleep 300", "timeout": 1})));
    answer(&user, "approve", number);
    let running = || {
        store(&user)
            .running_runs()
            .unwrap()
            .into_iter()
            .filter(|run| run.agent.as_deref() == Some(id.as_str()))
            .collect::<Vec<_>>()
    };
    eventually("the run", || running().len() == 1);
    let run = running()[0].id.clone();

    let number = held(mcp.call("workspace", json!({"action": "remove"})));
    answer(&user, "approve", number);

    let shown = user.call("run.output", json!({"run": run})).unwrap();
    assert_eq!(shown["stopped_by"], "workspace", "{shown}");
    let said = done(mcp.call("run_status", json!({"run": run})));
    assert!(
        said.contains("was stopped because its workspace was removed"),
        "{said}"
    );
    std::thread::sleep(Duration::from_millis(800));
    let prompts = user.received_requests("session/prompt");
    assert!(
        !prompts
            .iter()
            .any(|p| p.to_string().contains("stopped by the user")),
        "{prompts:?}"
    );
}

#[test]
fn the_session_goes_on_in_main_after_the_removal() {
    let user = user();
    let main = project(&user);
    login(&user);
    let (id, mcp) = root_in_login(&user);
    let number = held(mcp.call("workspace", json!({"action": "remove"})));
    answer(&user, "approve", number);

    // The same session, its place now the project's folder.
    let moved = agent(&user, &id);
    assert_eq!(moved["workspace"], Value::Null, "{moved}");
    assert_eq!(moved["folder"], main.to_str().unwrap(), "{moved}");
    let events = store(&user).events_after(0, 100_000).unwrap();
    let event = events
        .iter()
        .find(|e| e.name == "agent.moved")
        .expect("agent.moved");
    assert_eq!(event.data["agent"], id.as_str());
    assert_eq!(event.data["from"], "login");
    assert_eq!(event.data["to"], Value::Null);
    let instructions = store(&user).agent(&id).unwrap().unwrap().instructions;
    assert!(
        instructions.contains(&format!(", in main: the folder {}.", main.display())),
        "{instructions}"
    );
    // Its grant works in main: the project folder's own files, at the top.
    let listed = done(mcp.call("fs_list", json!({"path": "."})));
    assert!(listed.contains("flaky.sh"), "{listed}");
    let shown = done(mcp.call("workspace", json!({"action": "list"})));
    assert!(shown.contains("no workspace"), "{shown}");
    // Its next process opens the session in the project's folder.
    user.call("agent.stop", json!({"agent": id})).unwrap();
    user.resume(&id);
    user.call("agent.send", json!({"agent": id, "message": "go on"}))
        .unwrap();
    eventually("the session reopened", || {
        ["session/resume", "session/load"]
            .iter()
            .any(|method| !user.received_requests(method).is_empty())
    });
    let reopened: Vec<Value> = ["session/resume", "session/load"]
        .iter()
        .flat_map(|method| user.received_requests(method))
        .collect();
    assert_eq!(reopened[0]["params"]["cwd"], main.to_str().unwrap());
}

#[test]
fn nothing_is_removed_when_work_would_be_lost_unless_discarded() {
    let user = user();
    project(&user);
    let folder = login(&user);
    std::fs::write(folder.join("notes.txt"), "notes\n").unwrap();
    let (id, mcp) = root_in_login(&user);

    let number = held(mcp.call("workspace", json!({"action": "remove"})));
    let says = request(&user, number)["says"].to_string();
    assert!(
        says.contains("notes.txt holds work that is not committed"),
        "{says}"
    );
    // A plain Allow would remove nothing and be asked again: it is refused, and the request waits.
    let output = user.run(&["approve", &number.to_string()]);
    assert!(!output.status.success());
    let said = String::from_utf8_lossy(&output.stderr);
    assert!(said.contains("--discard"), "{said}");
    assert_eq!(request(&user, number)["state"], "pending");
    let listed = user.run(&["approvals"]);
    let listed = String::from_utf8_lossy(&listed.stdout);
    assert!(
        listed.contains("        notes.txt\n")
            && listed.contains(&format!("`flottille approve {number} --discard --read ")),
        "{listed}"
    );
    assert!(folder.join("notes.txt").exists());
    assert_eq!(agent(&user, &id)["workspace"], "login");
    let listed = done(mcp.call("fs_list", json!({"path": "."})));
    assert!(listed.contains("notes.txt"), "{listed}");

    // Without the words read, the losses and the command that answers them, and nothing else.
    let unread = user.run(&["approve", &number.to_string(), "--discard"]);
    assert!(!unread.status.success());
    let said = String::from_utf8_lossy(&unread.stdout);
    assert!(
        said.contains("Lost for good\n  Not committed\n    notes.txt\n"),
        "{said}"
    );
    let said = String::from_utf8_lossy(&unread.stderr);
    assert!(said.contains("--discard --read "), "{said}");
    assert_eq!(request(&user, number)["state"], "pending");
    assert!(folder.join("notes.txt").exists());

    let output = user.discard(number);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let id_of = format!("approval-{number}");
    eventually("the answer", || {
        store(&user).delivery(&id_of).unwrap().is_some()
    });
    let body = store(&user).delivery(&id_of).unwrap().unwrap().body;
    assert!(body.contains("it was discarded"), "{body}");
    assert!(!folder.exists());
    assert_eq!(agent(&user, &id)["workspace"], Value::Null);
}

#[test]
fn what_a_removal_loses_is_grouped_by_folder() {
    let user = user();
    project(&user);
    let folder = login(&user);
    // A build folder git does not ignore, a file of a tracked folder's own, one changed.
    let build = folder.join("target-x/debug/deps");
    std::fs::create_dir_all(&build).unwrap();
    for n in 0..15_000 {
        std::fs::write(build.join(format!("object-{n}")), "").unwrap();
    }
    std::fs::create_dir_all(folder.join("src")).unwrap();
    std::fs::write(folder.join("src/lib.rs"), "one\n").unwrap();
    user.git(&folder, &["add", "src/lib.rs"]);
    user.git(&folder, &["commit", "--quiet", "-m", "add the library"]);
    std::fs::write(folder.join("src/lib.rs"), "two\n").unwrap();
    std::fs::write(folder.join("src/new.rs"), "new\n").unwrap();
    let (_, mcp) = root_in_login(&user);

    let number = held(mcp.call("workspace", json!({"action": "remove"})));
    let asked = request(&user, number);
    let says: Vec<&str> = asked["says"]
        .as_array()
        .unwrap()
        .iter()
        .map(|said| said.as_str().unwrap())
        .collect();
    let at = |said: &str| {
        says.iter()
            .position(|line| line.starts_with(said))
            .unwrap_or_else(|| panic!("no {said} in {says:#?}"))
    };
    let changed = at("src/lib.rs holds work that is not committed");
    let commits = at(". has commits on no remote");
    let new = at("src/new.rs holds work that is not committed");
    let build = at("target-x/: 15,000 files hold work that is not committed");
    assert!(
        commits < changed && changed < new && new < build,
        "{says:#?}"
    );
    assert!(asked.to_string().len() < 4_000, "{asked}");
    assert_eq!(asked["cut"], Value::Null);

    // Discarded as its card said it.
    let output = user.discard(number);
    assert!(output.status.success());
    let body = answer_of(&user, number).body;
    assert!(body.contains("it was discarded"), "{body}");
    assert!(!folder.exists());
}

#[test]
fn a_repository_standing_in_the_workspace_goes_whole_and_its_program_never_runs() {
    let user = user();
    project(&user);
    let folder = login(&user);
    std::fs::write(folder.join("notes.txt"), "notes\n").unwrap();
    let kit = folder.join("tools/kit");
    user.git_init(&kit);
    std::fs::write(kit.join("a.txt"), "a\n").unwrap();
    user.git(&kit, &["add", "."]);
    user.git(&kit, &["commit", "--quiet", "-m", "the kit"]);
    // Settings an agent may write, each naming its program, and a commit whose signature git
    // would have it check.
    let ran = user.path("ran");
    let program = user.path("program.sh");
    std::fs::write(
        &program,
        format!("#!/bin/sh\necho ran >> {}\nexit 1\n", ran.display()),
    )
    .unwrap();
    std::fs::set_permissions(
        &program,
        std::os::unix::fs::PermissionsExt::from_mode(0o755),
    )
    .unwrap();
    let raw = user.git_output(&kit, &["cat-file", "commit", "HEAD"]);
    let (head, message) = raw.split_once("\n\n").unwrap();
    let signed = user.path("signed");
    std::fs::write(
        &signed,
        format!(
            "{head}\ngpgsig -----BEGIN PGP SIGNATURE-----\n \n aaaa\n -----END PGP \
             SIGNATURE-----\n\n{message}"
        ),
    )
    .unwrap();
    let signed = user.git_output(
        &kit,
        &[
            "hash-object",
            "-t",
            "commit",
            "-w",
            signed.to_str().unwrap(),
        ],
    );
    user.git(&kit, &["update-ref", "HEAD", signed.trim()]);
    for (key, value) in [
        ("log.showSignature", "true"),
        ("gpg.program", program.to_str().unwrap()),
        ("core.fsmonitor", program.to_str().unwrap()),
        ("core.pager", program.to_str().unwrap()),
    ] {
        user.git(&kit, &["config", key, value]);
    }
    // The settings do run it when git reads the repository with them.
    user.git(&kit, &["log", "-1"]);
    assert!(ran.exists(), "the program is one git would run");
    std::fs::remove_file(&ran).unwrap();

    let (_, mcp) = root_in_login(&user);
    let number = held(mcp.call("workspace", json!({"action": "remove"})));
    let says: Vec<String> = serde_json::from_value(request(&user, number)["says"].clone()).unwrap();
    let lost = flottille_protocol::words::losses(&says);
    assert_eq!(
        lost,
        [
            format!("tools/kit/ {}", flottille_protocol::words::NESTED),
            "notes.txt holds work that is not committed".to_owned()
        ]
    );
    let output = user.discard(number);
    assert!(output.status.success());
    let body = answer_of(&user, number).body;
    assert!(body.contains("it was discarded"), "{body}");
    assert!(!folder.exists());
    assert!(!ran.exists(), "its program ran");
}

#[test]
fn a_commit_in_an_ignored_repository_since_the_card_stops_its_discard() {
    let user = user();
    let app = project(&user);
    std::fs::write(app.join(".git/info/exclude"), "cache/\n").unwrap();
    let folder = login(&user);
    let kit = folder.join("cache/kit");
    user.git_init(&kit);
    std::fs::write(kit.join("a.txt"), "a\n").unwrap();
    user.git(&kit, &["add", "."]);
    user.git(&kit, &["commit", "--quiet", "-m", "the kit"]);

    let (_, mcp) = root_in_login(&user);
    let number = held(mcp.call("workspace", json!({"action": "remove"})));
    let says: Vec<String> = serde_json::from_value(request(&user, number)["says"].clone()).unwrap();
    assert_eq!(
        flottille_protocol::words::losses(&says),
        [format!("cache/kit/ {}", flottille_protocol::words::NESTED)]
    );
    user.git(
        &kit,
        &["commit", "--quiet", "--allow-empty", "-m", "more work"],
    );

    user.discard(number);

    let again = user.asked_again(number);
    let why = again["reasons"].to_string();
    assert!(why.contains("it changed since it was shown"), "{why}");
    assert!(kit.exists());
}

#[test]
fn the_command_line_says_every_loss_before_the_command_that_answers_them() {
    let user = user();
    project(&user);
    let folder = login(&user);
    for n in 0..150 {
        std::fs::write(folder.join(format!("note-{n}.txt")), "n\n").unwrap();
    }
    std::fs::write(folder.join("‹+notes"), "n\n").unwrap();
    let (_, mcp) = root_in_login(&user);
    let number = held(mcp.call("workspace", json!({"action": "remove"})));
    let unread = user.run(&["approve", &number.to_string(), "--discard"]);
    assert!(!unread.status.success());
    let said = String::from_utf8_lossy(&unread.stdout);
    for n in 0..150 {
        assert!(said.contains(&format!("    note-{n}.txt\n")), "{n}: {said}");
    }
    assert!(said.contains("    ‹+notes\n"), "{said}");
    assert!(folder.exists());
}

#[test]
fn a_request_is_read_whole_by_parts_that_each_fit_a_frame() {
    let user = user();
    project(&user);
    let (_, mcp) = root(&user);
    let content = format!("first line\n{}\nthe last line", "é\"\u{1}x".repeat(500_000));
    let number = held(mcp.call(
        "fs_write",
        json!({"path": ".env.local", "content": content}),
    ));

    let listed = request(&user, number);
    assert!(listed.to_string().len() < 128 * 1024);
    assert!(
        listed["cut"]["chars"].as_u64().unwrap() > 1_900_000,
        "{}",
        listed["cut"]
    );
    let (mut whole, mut from, mut parts) = (String::new(), Some(0), 0);
    while let Some(at) = from {
        let part = user
            .call("approval.show", json!({"number": number, "from": at}))
            .unwrap();
        assert!(part.to_string().len() < 1_048_576);
        whole.push_str(part["text"].as_str().unwrap());
        from = part["next"].as_u64();
        parts += 1;
    }
    assert!(parts > 1);
    assert!(whole.contains("path: .env.local\n"));
    assert!(whole.contains(&content), "its input, whole");

    let said = user.run(&["approvals"]);
    let said = String::from_utf8_lossy(&said.stdout);
    assert!(
        said.contains(" more characters: `flottille approvals ") && said.len() < 128 * 1024,
        "{} bytes",
        said.len()
    );
    let shown = user.run(&["approvals", &number.to_string()]);
    assert_eq!(String::from_utf8_lossy(&shown.stdout), whole);
    let (code, _) = user
        .call("approval.show", json!({"number": number + 1}))
        .unwrap_err();
    assert_eq!(code, "not-found");
}

#[test]
fn a_removal_that_waits_across_an_update_is_said_in_the_new_words_and_discarded() {
    let user = user();
    project(&user);
    let folder = login(&user);
    std::fs::create_dir_all(folder.join("target-x")).unwrap();
    for n in 0..3 {
        std::fs::write(folder.join(format!("target-x/object-{n}")), "o\n").unwrap();
    }
    let (_, mcp) = root_in_login(&user);
    let number = held(mcp.call("workspace", json!({"action": "remove"})));
    let new = request(&user, number)["says"].clone();
    assert!(user.run(&["daemon", "stop"]).status.success());

    // As the version before said it: a sentence a file.
    let mut old: Vec<Value> = new.as_array().unwrap().clone();
    let at = old
        .iter()
        .position(|said| said.as_str().unwrap().starts_with("target-x/: 3 files"))
        .unwrap();
    old.splice(
        at..=at,
        (0..3).map(|n| format!("target-x/object-{n} holds work that is not committed").into()),
    );
    let store = rusqlite::Connection::open(user.path("state/flottille/flottille.db")).unwrap();
    store
        .execute(
            "UPDATE approval_requests SET says = ?2 WHERE number = ?1",
            rusqlite::params![number, json!(old).to_string()],
        )
        .unwrap();
    drop(store);
    let read = Store::open_read_only(&user.path("state/flottille/flottille.db"))
        .unwrap()
        .request(number)
        .unwrap()
        .unwrap()
        .words();

    eventually("its card in the new words", || {
        request(&user, number)["says"] == new
    });
    // The phone still shows the old one: an answer to it discards nothing, nor does one of a
    // client that names no words.
    for words in [json!({"words": read}), json!({})] {
        let mut asked = json!({"number": number, "discard": true});
        asked
            .as_object_mut()
            .unwrap()
            .extend(words.as_object().unwrap().clone());
        let (code, why) = user.call("approval.approve", asked).unwrap_err();
        assert_eq!(code, "refused", "{why}");
    }
    assert_eq!(request(&user, number)["state"], "pending");
    assert!(folder.join("target-x/object-0").exists());
    let output = user.discard(number);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let body = answer_of(&user, number).body;
    assert!(body.contains("it was discarded"), "{body}");
    assert!(!folder.exists());
}

#[test]
fn a_card_of_before_that_names_its_loose_files_is_kept() {
    use sha2::Digest as _;
    let user = user();
    let folder = user.path("work/app");
    for repository in ["api", "web"] {
        let repository = folder.join(repository);
        user.git_init(&repository);
        std::fs::write(repository.join("README.md"), "read me\n").unwrap();
        user.git(&repository, &["add", "."]);
        user.git(&repository, &["commit", "--quiet", "-m", "start"]);
    }
    user.call(
        "project.add",
        json!({"folder": folder, "name": "app", "repositories": ["api", "web"]}),
    )
    .unwrap();
    let there = login(&user);
    std::fs::write(there.join("notes.txt"), "notes\n").unwrap();
    let (_, mcp) = root(&user);
    let number = held(mcp.call("workspace", json!({"action": "remove", "name": "login"})));
    let says = request(&user, number)["says"].clone();
    assert!(
        says.to_string().contains("notes.txt is in no repository"),
        "{says}"
    );
    let repositories = workspace(&user, "login").unwrap()["repositories"].clone();
    assert!(user.run(&["daemon", "stop"]).status.success());

    // The state as the version before named it: the repositories alone, both clean.
    let mut state = String::new();
    for repository in repositories.as_array().unwrap() {
        let path = repository["path"].as_str().unwrap();
        let head = user.git_output(&there.join(path), &["rev-parse", "HEAD"]);
        state.push_str(&format!("{path}\0{}\n\0\0\0", head.trim()));
    }
    let before: String = sha2::Sha256::digest(state.as_bytes())
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    let stored = || {
        Store::open_read_only(&user.path("state/flottille/flottille.db"))
            .unwrap()
            .request(number)
            .unwrap()
            .unwrap()
            .digest
            .unwrap()
    };
    let now = stored();
    rusqlite::Connection::open(user.path("state/flottille/flottille.db"))
        .unwrap()
        .execute(
            "UPDATE approval_requests SET digest = ?2 WHERE number = ?1",
            rusqlite::params![number, before],
        )
        .unwrap();

    // Any command starts the daemon again.
    assert!(!no_request(&user));
    eventually("its state as it is named now", || stored() == now);
    let output = user.discard(number);
    assert!(output.status.success());
    let body = answer_of(&user, number).body;
    assert!(body.contains("it was discarded"), "{body}");
    assert!(!there.exists());
}

#[test]
fn a_waiting_request_is_listed_before_the_decided_ones() {
    let user = user();
    project(&user);
    let (id, mcp) = root(&user);
    // More decided requests than one answer holds, each with the largest input one keeps.
    let store = rusqlite::Connection::open(user.path("state/flottille/flottille.db")).unwrap();
    store.busy_timeout(Duration::from_secs(5)).unwrap();
    let says = json!(vec!["x".repeat(900); 2_000]).to_string();
    for n in 0..30 {
        store
            .execute(
                "INSERT INTO approval_requests (agent, call_key, tool, arguments, shown, reasons, \
                 sensitive, identity, held_by, forwards, state, decision, created_at, says) \
                 VALUES (?1, ?2, 'run', '{}', '{}', '[]', 0, ?2, 'user', '[]', 'denied', 'deny', \
                 1790000000000, ?3)",
                rusqlite::params![id, format!("old-{n}"), says],
            )
            .unwrap();
    }
    let number = held(mcp.call("fs_read", json!({"path": ".env"})));

    let listed = user.call("approval.list", json!({"tree": id})).unwrap();
    assert!(listed.to_string().len() < 1_048_576);
    assert_eq!(listed["more"], true);
    let requests = listed["requests"].as_array().unwrap();
    assert_eq!(requests[0]["number"], number);
    assert_eq!(requests[0]["state"], "pending");
    let decided: Vec<u64> = requests[1..]
        .iter()
        .map(|request| request["number"].as_u64().unwrap())
        .collect();
    assert!(decided.len() > 5, "{decided:?}");
    assert!(decided.is_sorted());
    assert_eq!(*decided.last().unwrap(), 30, "the latest of them");
    assert!(requests[1]["cut"]["items"].as_u64().unwrap() > 0);
}

#[test]
fn an_approved_removal_keeps_a_workspace_whose_dirty_file_changed_after_the_card() {
    let user = user();
    project(&user);
    let folder = login(&user);
    std::fs::write(folder.join("notes.txt"), "notes\n").unwrap();
    let (id, mcp) = root_in_login(&user);

    let number = held(mcp.call("workspace", json!({"action": "remove"})));
    let says = request(&user, number)["says"].to_string();
    assert!(
        says.contains("notes.txt holds work that is not committed"),
        "{says}"
    );
    // Written after the card: the same sentence, work the user never saw.
    std::fs::write(folder.join("notes.txt"), "notes\nmore notes\n").unwrap();
    let output = user.discard(number);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let again = user.asked_again(number);
    assert_eq!(again["says"].to_string(), says, "it reads the same");
    // Its last reason says why, and no call to make for a request that waits.
    let why = again["reasons"].as_array().unwrap().last().unwrap();
    let why = why.as_str().unwrap();
    assert!(why.contains("it changed since it was shown"), "{why}");
    assert!(!why.contains("call workspace remove again"), "{why}");
    assert_eq!(
        std::fs::read_to_string(folder.join("notes.txt")).unwrap(),
        "notes\nmore notes\n"
    );
    assert_eq!(agent(&user, &id)["workspace"], "login");
}

#[test]
fn a_child_still_removes_no_workspace() {
    let user = user();
    project(&user);
    let folder = login(&user);
    let (_, lead) = root_in_login(&user);
    let opened = user.received_requests("session/new").len();
    let launched = lead.call(
        "agent_launch",
        json!({"kind": "child", "title": "worker", "brief": "Write the tests."}),
    );
    assert!(!launched.error, "{}", launched.text);
    let (url, authorization) = server_of(&user, opened);
    let child = Mcp::initialize(&url, &authorization);
    let child_id = launched
        .text
        .split(|c: char| !c.is_ascii_alphanumeric())
        .find(|w| w.len() == 12 && w.chars().all(|c| c.is_ascii_hexdigit()))
        .unwrap_or_else(|| panic!("no agent id in {}", launched.text))
        .to_owned();

    let text = refused(child.call("workspace", json!({"action": "remove"})));
    assert!(text.contains("ask your parent (ask)"), "{text}");
    assert!(no_request(&user));

    // Its root's removal waits for it: nothing is touched while it works there.
    let number = held(lead.call("workspace", json!({"action": "remove"})));
    let body = answer(&user, "approve", number).body;
    assert!(body.contains("of this agent's tree, works in it"), "{body}");
    assert!(body.contains(&child_id), "{body}");
    assert!(folder.exists());
}

/// The agent's delivery answering request `number`, once there is one.
fn answer_of(user: &User, number: u64) -> Delivery {
    let id = format!("approval-{number}");
    eventually("the answer", || {
        store(user).delivery(&id).unwrap().is_some()
    });
    store(user).delivery(&id).unwrap().unwrap()
}

/// The request `number` as the store holds it, whatever its state.
fn stored_request(user: &User, number: u64) -> flottille_core::approval::Request {
    store(user).request(number).unwrap().unwrap()
}

#[test]
fn a_request_held_before_the_move_is_not_run_in_main() {
    let user = user();
    let main = project(&user);
    login(&user);
    let (_, mcp) = root_in_login(&user);
    // Work of main's own, not committed: a reset run there would discard it.
    std::fs::write(main.join("flaky.sh"), "changed in main\n").unwrap();
    let reset = held(mcp.call("run", json!({"line": "git reset --hard"})));
    let removal = held(mcp.call("workspace", json!({"action": "remove"})));

    let body = answer(&user, "approve", removal).body;
    assert!(body.contains("has now done it"), "{body}");

    // Never performed after the move: answered to the agent, and the user has nothing to allow.
    let body = answer_of(&user, reset).body;
    assert!(
        body.contains(
            "not run: you moved from the workspace login to the project's folder (main); ask \
             again if it is still needed"
        ),
        "{body}"
    );
    assert_eq!(
        stored_request(&user, reset).state,
        flottille_core::approval::RequestState::Cancelled
    );
    let output = user.run(&["approve", &reset.to_string()]);
    assert!(!output.status.success(), "allowed after the move");
    std::thread::sleep(Duration::from_millis(500));
    assert_eq!(
        std::fs::read_to_string(main.join("flaky.sh")).unwrap(),
        "changed in main\n"
    );
    assert!(
        store(&user)
            .events_after(0, 100_000)
            .unwrap()
            .iter()
            .any(|e| e.name == "approval.cancelled" && e.data["number"] == reset),
        "no approval.cancelled for the window"
    );
}

#[test]
fn a_held_write_with_a_relative_path_is_not_run_after_the_move() {
    let user = user();
    let main = project(&user);
    let folder = login(&user);
    let (_, mcp) = root_in_login(&user);
    let write = held(mcp.call("fs_write", json!({"path": "../y", "content": "y"})));
    let removal = held(mcp.call("workspace", json!({"action": "remove"})));

    answer(&user, "approve", removal);

    let body = answer_of(&user, write).body;
    assert!(body.contains("not run: you moved"), "{body}");
    let output = user.run(&["approve", &write.to_string()]);
    assert!(!output.status.success(), "allowed after the move");
    std::thread::sleep(Duration::from_millis(500));
    assert!(
        !main.parent().unwrap().join("y").exists(),
        "written by main"
    );
    assert!(!folder.parent().unwrap().join("y").exists());
}

#[test]
fn a_run_started_while_the_workspace_is_removed_is_refused() {
    let user = user();
    let main = project(&user);
    // A command that does not stop at once: the removal waits for it, and meanwhile the
    // session tries to start another.
    let stubborn = main.join("stubborn.sh");
    std::fs::write(
        &stubborn,
        "#!/bin/sh\ntrap '' TERM\nwhile true; do sleep 0.1; done\n",
    )
    .unwrap();
    std::fs::set_permissions(
        &stubborn,
        std::os::unix::fs::PermissionsExt::from_mode(0o755),
    )
    .unwrap();
    user.git(&main, &["add", "stubborn.sh"]);
    user.git(&main, &["commit", "--quiet", "-m", "stubborn"]);
    // A workspace starts from the remote's branch.
    user.git(&main, &["push", "--quiet", "origin", "main"]);
    let folder = login(&user);
    let (_, mcp) = root_in_login(&user);
    let number = held(mcp.call("run", json!({"line": "./stubborn.sh", "timeout": 1})));
    answer(&user, "approve", number);
    let removal = held(mcp.call("workspace", json!({"action": "remove"})));

    let output = user.run(&["approve", &removal.to_string()]);
    assert!(output.status.success());
    // The removal stops it first, which takes its whole grace (5 s).
    std::thread::sleep(Duration::from_secs(1));

    let text = refused(mcp.call("run", json!({"line": "true"})));
    assert!(
        text.contains("the workspace login is being removed"),
        "{text}"
    );
    // A line that only prints a file is a run until the checks are made, not a read that
    // slips past them.
    let text = refused(mcp.call("run", json!({"line": "cat stubborn.sh"})));
    assert!(
        text.contains("the workspace login is being removed"),
        "{text}"
    );
    let text = refused(mcp.call("fs_write", json!({"path": "x", "content": "x"})));
    assert!(
        text.contains("the workspace login is being removed"),
        "{text}"
    );
    let body = answer_of(&user, removal).body;
    assert!(body.contains("has now done it"), "{body}");
    assert!(!folder.exists(), "recreated by a write");
}

/// What comes before a run (its checks, its services) takes its time, and the removal of its
/// workspace may begin meanwhile.
#[test]
fn a_run_allowed_before_a_removal_does_not_start_once_it_has_begun() {
    let user = user();
    project(&user);
    // Each says it was reached, then waits until the test lets it go.
    let waiting = |name: &str| {
        let at = user.path(name);
        let script = user.path(&format!("{name}.sh"));
        let text = format!(
            "touch {0}.reached\nwhile [ ! -e {0}.go ]; do sleep 0.1; done\n",
            at.display()
        );
        std::fs::write(&script, text).unwrap();
        format!("sh {}", script.display())
    };
    let reached = |name: &str| user.path(&format!("{name}.reached")).exists();
    let go = |name: &str| std::fs::write(user.path(&format!("{name}.go")), "").unwrap();
    let check = format!("{} {{message}}", waiting("check"));
    user.call(
        "project.set_message_checks",
        json!({"name": "app", "checks": [check]}),
    )
    .unwrap();
    let step = json!({"label": "Wait", "run": waiting("teardown")});
    user.call(
        "setup.add",
        json!({"project": "app", "teardown": true, "step": step}),
    )
    .unwrap();
    let folder = login(&user);
    let (_, mcp) = root_in_login(&user);
    let commit = held(mcp.call("run", json!({"line": "git commit --allow-empty -m late"})));
    let removal = held(mcp.call("workspace", json!({"action": "remove"})));

    assert!(user.run(&["approve", &commit.to_string()]).status.success());
    eventually("the check of the commit", || reached("check"));
    assert!(
        user.run(&["approve", &removal.to_string()])
            .status
            .success()
    );
    eventually("the teardown", || reached("teardown"));
    go("check");

    let body = answer_of(&user, commit).body;
    assert!(
        body.contains("the workspace login is being removed"),
        "{body}"
    );
    assert!(folder.exists(), "the removal was over already");
    go("teardown");
    let body = answer_of(&user, removal).body;
    assert!(body.contains("has now done it"), "{body}");
    assert!(!folder.exists());
}

/// The deletion of the workspace `login` hangs, once begun, until [`deletion_ends`]; its limit is
/// 5 s.
fn hanging_deletion() -> User {
    let user = user();
    let deleted = user.path("data/flottille/workspaces/app/login.deleted");
    let user = user
        .with_env("FLOTTILLE_TEST_HUNG_FOLDER", deleted.to_str().unwrap())
        .with_env("FLOTTILLE_TEST_WALK_MS", "5000");
    project(&user);
    let folder = login(&user);
    assert_eq!(folder.with_extension("deleted"), deleted);
    std::fs::create_dir_all(&deleted).unwrap();
    let pipe = deleted.join(".hangs");
    let made = std::process::Command::new("mkfifo").arg(&pipe).status();
    assert!(made.unwrap().success());
    user
}

fn deletion_ends(user: &User) {
    let pipe = user.path("data/flottille/workspaces/app/login.deleted/.hangs");
    let mut open = std::fs::OpenOptions::new();
    let writer = open.read(true).write(true).open(&pipe).unwrap();
    std::fs::remove_file(&pipe).unwrap();
    drop(writer);
}

/// A deletion that outlasts its limit goes on: what is written there meanwhile would go with it.
#[test]
fn a_workspace_still_being_deleted_past_the_limit_is_held_until_it_is() {
    let user = hanging_deletion();
    let (_, mcp) = root_in_login(&user);

    let removal = held(mcp.call("workspace", json!({"action": "remove"})));
    let body = answer(&user, "approve", removal).body;

    assert!(body.contains("has begun and goes on"), "{body}");
    assert!(!body.contains("nothing was done"), "{body}");
    // Neither its own agent nor another works there while it is deleted.
    let write = || mcp.call("fs_write", json!({"path": "x", "content": "x"}));
    let text = refused(write());
    assert!(
        text.contains("the workspace login is being removed"),
        "{text}"
    );
    let another = json!({"project": "app", "workspace": "login", "message": "hello"});
    let (_, why) = user.call("agent.run", another).unwrap_err();
    assert!(why.contains("is being removed"), "{why}");
    let login = json!({"project": "app", "name": "login"});
    let (_, why) = user.call("workspace.prepare", login.clone()).unwrap_err();
    assert!(why.contains("is being removed"), "{why}");

    // It ends: the workspace is let go.
    deletion_ends(&user);
    eventually("the end of the deletion", || {
        !write().text.contains("is being removed")
    });
}

#[test]
fn a_deletion_past_its_limit_finishes_the_removal_once_it_ends() {
    let user = hanging_deletion();
    let (id, mcp) = root_in_login(&user);
    let removal = held(mcp.call("workspace", json!({"action": "remove"})));
    let body = answer(&user, "approve", removal).body;
    assert!(body.contains("nothing more to ask"), "{body}");
    assert!(
        body.contains("this session goes on in the project's folder (main)"),
        "{body}"
    );
    assert!(workspace(&user, "login").is_ok(), "gone before its folder");

    deletion_ends(&user);

    // Nothing asked again: it is not listed as ready with no folder.
    eventually("the end of the removal", || {
        workspace(&user, "login").is_err()
    });
    assert_eq!(workspace(&user, "login").unwrap_err().0, "not-found");
    let moved = agent(&user, &id);
    assert_eq!(moved["workspace"], Value::Null, "{moved:#}");
    assert_eq!(moved["folder"], user.path("work/app").to_str().unwrap());
    eventually("its branch deleted", || {
        user.git_output(&user.path("work/app"), &["branch", "--list", "*login*"])
            .is_empty()
    });
}

/// The daemon of `user` killed, as by a crash.
fn killed(user: &User) {
    let daemon = user.status()["pid"].as_u64().unwrap();
    // SAFETY: kill has no memory precondition.
    unsafe { libc::kill(daemon as i32, libc::SIGKILL) };
    eventually("the daemon gone", || {
        // SAFETY: as above; signal 0 only asks whether it is there.
        let there = unsafe { libc::kill(daemon as i32, 0) } == 0;
        let state = std::fs::read_to_string(format!("/proc/{daemon}/stat")).unwrap_or_default();
        !there || state.contains(") Z ")
    });
}

/// The workspace `login`, half deleted, whose agent removes it, and the daemon is killed: the
/// agent, and the workspace's folder.
fn cut_removal(user: &User) -> (String, PathBuf) {
    let (id, mcp) = root_in_login(user);
    let folder = PathBuf::from(agent(user, &id)["folder"].as_str().unwrap());
    let removal = held(mcp.call("workspace", json!({"action": "remove"})));
    let body = answer(user, "approve", removal).body;
    assert!(body.contains("nothing more to ask"), "{body}");
    killed(user);
    // What it hung on is gone when it starts again.
    deletion_ends(user);
    (id, folder)
}

/// The removal that was cut began now: what is there was there before it. Git deletes the whole
/// folder before the deletion that hangs, so a test that needs something left makes it after.
fn begun_now(user: &User) {
    // The clock that dates files moves by steps of a few milliseconds.
    std::thread::sleep(Duration::from_millis(50));
    let now = std::time::UNIX_EPOCH.elapsed().unwrap().as_millis();
    // Made again by the test, the folder is not the one recorded.
    removal_kept(
        user,
        &format!("json_remove(json_set(removal, '$.since', {now}), '$.own')"),
    );
    std::thread::sleep(Duration::from_millis(50));
}

/// What the store keeps of the removal that was cut, made `value`, while no daemon runs.
fn removal_kept(user: &User, value: &str) {
    let changed = rusqlite::Connection::open(user.path("state/flottille/flottille.db"))
        .unwrap()
        .execute(
            &format!("UPDATE workspaces SET removal = {value} WHERE removal IS NOT NULL"),
            [],
        )
        .unwrap();
    assert_eq!(changed, 1);
}

#[test]
fn a_removal_cut_by_a_restart_is_finished() {
    let user = hanging_deletion();
    let (id, folder) = cut_removal(&user);
    // Its folder half gone: what was there before the removal, not deleted yet, in a folder the
    // deletion took a file from.
    std::fs::create_dir_all(folder.join("target")).unwrap();
    std::fs::write(folder.join("target/old.o"), "old\n").unwrap();
    std::fs::write(folder.join("target/gone.o"), "gone\n").unwrap();
    begun_now(&user);
    std::fs::remove_file(folder.join("target/gone.o")).unwrap();

    user.status();

    eventually("the end of the removal", || {
        workspace(&user, "login").is_err()
    });
    assert!(!folder.exists());
    let moved = agent(&user, &id);
    assert_eq!(moved["workspace"], Value::Null, "{moved:#}");
    assert_eq!(moved["folder"], user.path("work/app").to_str().unwrap());
    eventually("its branch deleted", || {
        user.git_output(&user.path("work/app"), &["branch", "--list", "*login*"])
            .is_empty()
    });
}

/// The agent `id` is told, with `why`, that a removal did not finish.
fn told_unfinished(user: &User, id: &str, why: &str) {
    let told = || {
        store(user)
            .last_deliveries_of(id, "workspace-removal", 9)
            .unwrap()
    };
    eventually("the agent told", || !told().is_empty());
    let body = &told()[0].body;
    assert!(body.contains("did not finish"), "{body}");
    assert!(body.contains(why), "{body}");
}

#[test]
fn a_removal_cut_by_a_restart_keeps_what_was_written_since() {
    let user = hanging_deletion();
    let (id, folder) = cut_removal(&user);
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("mine.txt"), "mine\n").unwrap();

    user.status();

    told_unfinished(&user, &id, "mine.txt was put there since the removal began");
    assert!(folder.join("mine.txt").exists());
    assert!(workspace(&user, "login").is_ok());
}

#[test]
fn a_file_restored_with_its_old_date_since_a_cut_removal_is_kept() {
    let user = hanging_deletion();
    let (id, folder) = cut_removal(&user);
    std::fs::create_dir_all(&folder).unwrap();
    begun_now(&user);
    // As `rsync -a`, `cp -p` or `tar` puts it back.
    let mine = std::fs::File::create(folder.join("mine.txt")).unwrap();
    let before = std::time::SystemTime::now() - Duration::from_secs(3600);
    mine.set_modified(before).unwrap();

    user.status();

    told_unfinished(&user, &id, "mine.txt was put there since the removal began");
    assert!(folder.join("mine.txt").exists());
}

#[test]
fn a_folder_moved_in_since_a_cut_removal_is_kept() {
    let user = hanging_deletion();
    let (id, folder) = cut_removal(&user);
    std::fs::create_dir_all(&folder).unwrap();
    // Its files are as old as they were: only the folder itself says it was moved.
    let saved = user.path("saved");
    std::fs::create_dir(&saved).unwrap();
    std::fs::write(saved.join("mine.txt"), "mine\n").unwrap();
    begun_now(&user);
    std::fs::rename(&saved, folder.join("saved")).unwrap();

    user.status();

    told_unfinished(&user, &id, "saved was put there since the removal began");
    assert!(folder.join("saved/mine.txt").exists());
}

/// The removal of `login` cut, and the daemon started again while the disk that holds the
/// workspaces is not mounted: that folder is not there until [`Away::back`].
struct Away {
    /// The agent whose workspace it was.
    agent: String,
    folder: PathBuf,
}

impl Away {
    fn of(user: &User) -> Away {
        let (agent, folder) = cut_removal(user);
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("old.o"), "old\n").unwrap();
        begun_now(user);
        let away = Away { agent, folder };
        std::fs::rename(away.disk(), away.disk().with_extension("unmounted")).unwrap();
        user.status();
        eventually("the agent told", || !away.told(user).is_empty());
        away
    }

    fn disk(&self) -> &Path {
        self.folder.parent().unwrap()
    }

    fn back(&self) {
        assert!(!self.disk().exists(), "made again");
        std::fs::rename(self.disk().with_extension("unmounted"), self.disk()).unwrap();
    }

    fn told(&self, user: &User) -> Vec<Delivery> {
        store(user)
            .last_deliveries_of(&self.agent, "workspace-removal", 9)
            .unwrap()
    }

    /// The disk back, nothing of the folder is deleted: its removal is forgotten.
    fn stays(&self, user: &User) {
        self.back();
        std::thread::sleep(Duration::from_secs(7));
        assert!(self.folder.join("old.o").exists());
        let kept = user.git_output(&user.path("work/app"), &["branch", "--list", "*login*"]);
        assert!(!kept.is_empty(), "its branch is kept");
    }
}

/// What the user is told of the workspace `login`, not removed.
fn notified(user: &User) -> Vec<String> {
    user.call("notifications.list", json!({})).unwrap()["notifications"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|row| row["title"] == "The workspace login is not removed")
        .map(|row| row["excerpt"].as_str().unwrap().to_owned())
        .collect()
}

#[test]
fn a_removal_waits_for_a_disk_that_is_not_mounted_and_goes_on_once_it_is() {
    let user = hanging_deletion();
    let away = Away::of(&user);
    // A restart tells nothing again, once that it was told is kept.
    eventually("that it was told kept", || {
        let removals = store(&user).removals().unwrap();
        removals.values().any(|removal| removal["told"] == true)
    });
    killed(&user);
    user.status();
    std::thread::sleep(Duration::from_secs(7));
    let told = away.told(&user);
    assert_eq!(told.len(), 1);
    let body = &told[0].body;
    assert!(body.contains("disk, which is not mounted"), "{body}");
    assert!(!body.contains("did not finish"), "{body}");
    // An agent mounts no disk: the way out is said to the user.
    assert!(body.contains("nothing for you to do"), "{body}");
    assert!(!body.contains("again"), "{body}");
    assert!(workspace(&user, "login").is_ok());
    let login = json!({"project": "app", "name": "login"});
    let (_, why) = user.call("workspace.prepare", login).unwrap_err();
    assert!(why.contains("remove the workspace again"), "{why}");

    away.back();

    eventually("the end of the removal", || {
        workspace(&user, "login").is_err()
    });
    assert!(!away.folder.exists());
    assert_eq!(agent(&user, &away.agent)["workspace"], Value::Null);
    assert_eq!(away.told(&user).len(), 1);
}

#[test]
fn the_user_is_told_of_the_wait_an_agent_s_removal_makes() {
    let user = hanging_deletion();
    let _away = Away::of(&user);

    eventually("the user told", || !notified(&user).is_empty());

    let told = notified(&user);
    assert_eq!(told.len(), 1, "{told:?}");
    assert!(told[0].contains("disk that is not mounted"), "{told:?}");
    assert!(told[0].contains("remove it again"), "{told:?}");
}

#[test]
fn a_disk_that_gives_no_creation_date_is_known_by_its_folder() {
    for made in ["null", "0"] {
        let user = hanging_deletion();
        let (_, folder) = cut_removal(&user);
        std::fs::create_dir_all(&folder).unwrap();
        begun_now(&user);
        // As a network folder: another number at each mount, and no date.
        removal_kept(
            &user,
            &format!("json_set(removal, '$.disk.device', 1, '$.disk.made', json('{made}'))"),
        );

        user.status();

        eventually("the end of the removal", || {
            workspace(&user, "login").is_err()
        });
        assert!(!folder.exists());
    }
}

#[test]
fn a_folder_that_took_the_place_of_the_removed_one_is_kept() {
    let user = hanging_deletion();
    let (id, folder) = cut_removal(&user);
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("mine.txt"), "mine\n").unwrap();
    std::thread::sleep(Duration::from_millis(50));
    let now = std::time::UNIX_EPOCH.elapsed().unwrap().as_millis();
    removal_kept(&user, &format!("json_set(removal, '$.since', {now})"));

    user.status();

    told_unfinished(&user, &id, "is not the folder that was being removed");
    assert!(folder.join("mine.txt").exists());
    assert!(workspace(&user, "login").is_ok());
}

#[test]
fn removing_it_again_from_the_command_line_ends_the_wait() {
    let user = hanging_deletion();
    let away = Away::of(&user);

    let output = user.run(&["workspace", "remove", "app", "login"]);

    let said = String::from_utf8_lossy(&output.stdout);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(said.contains("its files stay in"), "{said}");
    assert!(said.contains(away.folder.to_str().unwrap()), "{said}");
    assert!(workspace(&user, "login").is_err());
    assert_eq!(agent(&user, &away.agent)["workspace"], Value::Null);
    away.stays(&user);
}

#[test]
fn ending_a_wait_leaves_the_other_worktrees_on_that_disk_whole() {
    let user = hanging_deletion();
    // The user's own, beside the workspaces: a file is staged there.
    let mine = user.path("data/flottille/workspaces/app/mine");
    let add = [
        "worktree",
        "add",
        "--quiet",
        "-b",
        "mine",
        mine.to_str().unwrap(),
    ];
    user.git(&user.path("work/app"), &add);
    std::fs::write(mine.join("staged.txt"), "staged\n").unwrap();
    user.git(&mine, &["add", "staged.txt"]);
    let away = Away::of(&user);

    let login = json!({"project": "app", "name": "login"});
    user.call("workspace.remove", login).unwrap();

    away.stays(&user);
    let status = user.git_output(&mine, &["status", "--porcelain"]);
    assert!(status.contains("A  staged.txt"), "{status}");
}

#[test]
fn a_removal_asked_again_once_the_disk_is_back_goes_on() {
    let user = hanging_deletion();
    let away = Away::of(&user);
    away.back();

    // Before the next look of the wait: the disk is there, nothing is forgotten without it.
    let login = json!({"project": "app", "name": "login"});
    let (_, why) = user.call("workspace.remove", login).unwrap_err();

    assert!(why.contains("goes on"), "{why}");
    eventually("the end of the removal", || {
        workspace(&user, "login").is_err()
    });
    assert!(!away.folder.exists());
}

#[test]
fn removing_the_project_ends_the_wait() {
    let user = hanging_deletion();
    let away = Away::of(&user);
    let shown = user
        .call("project.removal", json!({"name": "app"}))
        .unwrap();
    assert_eq!(
        shown["workspaces"][0]["left"],
        away.folder.to_str().unwrap(),
        "{shown:#}"
    );

    let removed = user.call("project.remove", json!({"name": "app"})).unwrap();

    assert_eq!(removed["removed"], "app", "{removed:#}");
    assert_eq!(
        removed["workspaces"]["removed"][0]["left"],
        away.folder.to_str().unwrap(),
        "{removed:#}"
    );
    away.stays(&user);
}

/// The MCP session of the agent `id`, whose process a daemon started again has resumed.
fn resumed(user: &User, id: &str) -> Mcp {
    user.call("agent.send", json!({"agent": id, "message": "again"}))
        .unwrap();
    let resumes = || user.received_requests("session/resume");
    eventually("its session resumed", || !resumes().is_empty());
    let server = resumes().pop().unwrap()["params"]["mcpServers"][0].clone();
    let authorization = server["headers"]
        .as_array()
        .unwrap()
        .iter()
        .find(|header| header["name"] == "Authorization")
        .unwrap();
    Mcp::initialize(
        server["url"].as_str().unwrap(),
        authorization["value"].as_str().unwrap(),
    )
}

#[test]
fn an_agent_is_not_held_by_its_waiting_removal_and_may_end_it() {
    let user = hanging_deletion();
    let away = Away::of(&user);
    eventually("the agent in the project's folder", || {
        agent(&user, &away.agent)["workspace"].is_null()
    });
    let body = &away.told(&user)[0].body;
    assert!(
        body.contains("You now work in the project's folder (main)"),
        "{body}"
    );
    let mcp = resumed(&user, &away.agent);
    held(mcp.call("fs_write", json!({"path": "x", "content": "x"})));

    let asked = mcp.call("workspace", json!({"action": "remove", "name": "login"}));
    let removal = held(asked);
    let card = request(&user, removal)["says"].to_string();
    assert!(card.contains("stay in"), "{card}");
    assert!(card.contains(away.folder.to_str().unwrap()), "{card}");
    let body = answer(&user, "approve", removal).body;

    assert!(body.contains("its files stay in"), "{body}");
    assert!(workspace(&user, "login").is_err());
    away.stays(&user);
}

#[test]
fn a_cut_removal_on_a_disk_that_does_not_answer_is_told_at_the_start() {
    let user = hanging_deletion();
    user.call(
        "workspace.create",
        json!({"project": "app", "name": "other"}),
    )
    .unwrap();
    eventually("the other's setup", || {
        workspace(&user, "other").unwrap()["state"] == "ready"
    });
    let (id, folder) = cut_removal(&user);
    let user = user
        .with_env("FLOTTILLE_TEST_HUNG_FOLDER", folder.to_str().unwrap())
        .with_env("FLOTTILLE_TEST_PINS_MS", "500");
    std::fs::create_dir_all(&folder).unwrap();
    let pipe = folder.join(".hangs");
    let made = std::process::Command::new("mkfifo").arg(&pipe).status();
    assert!(made.unwrap().success());

    user.status();

    let other = workspace(&user, "other").unwrap();
    assert_eq!(other["repositories"][0]["uncommitted"], 0, "{other}");
    told_unfinished(&user, &id, "does not answer");
    assert!(folder.exists());
    // It is let go: only its agent is in the way of another removal.
    let login = json!({"project": "app", "name": "login"});
    let (_, why) = user.call("workspace.remove", login).unwrap_err();
    assert!(
        why.contains(&format!("the agent {id} works in it")),
        "{why}"
    );
    // It answers again: nothing is left waiting.
    let mut open = std::fs::OpenOptions::new();
    drop(open.read(true).write(true).open(&pipe).unwrap());
}

#[test]
fn a_cut_removal_still_deleting_past_the_limit_is_told_then_finished() {
    let user = hanging_deletion();
    let (id, mcp) = root_in_login(&user);
    let removal = held(mcp.call("workspace", json!({"action": "remove"})));
    answer(&user, "approve", removal);
    killed(&user);

    // It hangs again.
    user.status();

    let told = || {
        store(&user)
            .last_deliveries_of(&id, "workspace-removal", 9)
            .unwrap()
    };
    eventually("the agent told", || !told().is_empty());
    let body = &told()[0].body;
    assert!(body.contains("goes on"), "{body}");
    assert!(!body.contains("did not finish"), "{body}");
    let login = json!({"project": "app", "name": "login"});
    let (_, why) = user.call("workspace.prepare", login).unwrap_err();
    assert!(why.contains("is being removed"), "{why}");

    deletion_ends(&user);

    eventually("the end of the removal", || {
        workspace(&user, "login").is_err()
    });
    assert_eq!(agent(&user, &id)["workspace"], Value::Null);
    assert_eq!(told().len(), 1);
}

/// The deletion that hangs ends on a folder it cannot delete.
fn deletion_fails(user: &User) {
    use std::os::unix::fs::PermissionsExt as _;
    let locked = user.path("data/flottille/workspaces/app/login/locked");
    std::fs::create_dir_all(&locked).unwrap();
    std::fs::write(locked.join("x"), "x\n").unwrap();
    std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o555)).unwrap();
    deletion_ends(user);
}

/// The test's folder can be deleted again.
fn unlocked(user: &User) {
    use std::os::unix::fs::PermissionsExt as _;
    let locked = user.path("data/flottille/workspaces/app/login/locked");
    std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o755)).unwrap();
}

#[test]
fn a_late_removal_that_fails_is_told() {
    let user = hanging_deletion();
    let (id, mcp) = root_in_login(&user);
    let removal = held(mcp.call("workspace", json!({"action": "remove"})));
    answer(&user, "approve", removal);

    deletion_fails(&user);

    told_unfinished(&user, &id, "cannot remove");
    unlocked(&user);
    // It is let go: its removal may be asked again.
    assert!(workspace(&user, "login").is_ok());
    assert!(store(&user).removals().unwrap().is_empty());
}

#[test]
fn a_late_removal_the_user_asked_that_fails_is_told_to_them() {
    let user = hanging_deletion();
    let (_, said) = user
        .call(
            "workspace.remove",
            json!({"project": "app", "name": "login"}),
        )
        .unwrap_err();
    assert!(said.contains("nothing more to ask"), "{said}");

    deletion_fails(&user);

    let told = || {
        user.call("notifications.list", json!({})).unwrap()["notifications"]
            .as_array()
            .unwrap()
            .iter()
            .any(|row| row["title"] == "The workspace login is not removed")
    };
    eventually("the user told", told);
    unlocked(&user);
}

#[test]
fn a_command_ending_before_the_answer_does_not_refuse_the_removal() {
    let user = user();
    project(&user);
    let folder = login(&user);
    let (id, mcp) = root_in_login(&user);
    let number = held(mcp.call("run", json!({"line": "sleep 2", "timeout": 1})));
    answer(&user, "approve", number);
    let running = || {
        store(&user)
            .running_runs()
            .unwrap()
            .into_iter()
            .any(|run| run.agent.as_deref() == Some(id.as_str()))
    };
    eventually("the run", running);
    let removal = held(mcp.call("workspace", json!({"action": "remove"})));
    let says = request(&user, removal)["says"].to_string();
    assert!(says.contains("sleep 2"), "{says}");
    eventually("the run's end", || !running());

    let body = answer(&user, "approve", removal).body;
    assert!(body.contains("has now done it"), "{body}");
    assert!(!folder.exists());
}

#[test]
fn in_ask_the_removal_is_held_as_today() {
    let user = judged_user();
    project(&user);
    let folder = login(&user);
    let (id, mcp) = root_in_login(&user);
    user.call("agent.mode", json!({"agent": id, "mode": "ask"}))
        .unwrap();

    let number = held(mcp.call("workspace", json!({"action": "remove"})));

    assert_eq!(request(&user, number)["class"], "judge");
    assert!(
        judge_prompts(&user).is_empty(),
        "{:?}",
        judge_prompts(&user)
    );
    assert!(folder.exists(), "removed without the user");
}

#[test]
fn in_full_a_root_removes_its_own_finished_workspace_with_nothing_to_lose() {
    let user = user();
    project(&user);
    let folder = login(&user);
    let (id, mcp) = root_in_login(&user);
    user.call("agent.mode", json!({"agent": id, "mode": "full"}))
        .unwrap();

    let text = done(mcp.call("workspace", json!({"action": "remove"})));

    assert!(no_request(&user), "a request was held");
    assert!(
        text.contains(
            "The workspace login is removed; you now work in the project's folder (main)"
        ),
        "{text}"
    );
    assert!(
        text.contains("Workspace login of project app is removed"),
        "{text}"
    );
    assert!(!folder.exists());
    assert_eq!(workspace(&user, "login").unwrap_err().0, "not-found");
    assert_eq!(agent(&user, &id)["workspace"], Value::Null);
}

#[test]
fn in_full_a_workspace_with_commits_on_no_remote_is_held_until_the_discard() {
    let user = user();
    project(&user);
    let folder = login(&user);
    std::fs::write(folder.join("login.ts"), "login\n").unwrap();
    user.git(&folder, &["add", "."]);
    user.git(&folder, &["commit", "--quiet", "-m", "add the login"]);
    let (id, mcp) = root_in_login(&user);
    user.call("agent.mode", json!({"agent": id, "mode": "full"}))
        .unwrap();

    let number = held(mcp.call("workspace", json!({"action": "remove"})));

    let asked = request(&user, number);
    assert_eq!(asked["class"], "base", "{asked}");
    let says = asked["says"].to_string();
    assert!(says.contains("has commits on no remote"), "{says}");
    assert!(says.contains("add the login"), "{says}");
    assert!(folder.exists(), "removed without the user's discard");
    let output = user.discard(number);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    // The folder goes first, and then the session is in `main`.
    eventually("the session in main", || {
        agent(&user, &id)["workspace"].is_null()
    });
    assert!(!folder.exists());
}

// A pull request merged by squash, whose branch the forge deleted: what it holds is not lost.

/// `login` of a project on GitHub, with one commit pushed: its project's folder, its own, its
/// branch and that commit.
fn pushed(user: &User) -> (PathBuf, PathBuf, String, String) {
    let project = project(user);
    let folder = login(user);
    let branch = branch_of(user);
    std::fs::write(folder.join("login.ts"), "login\n").unwrap();
    user.git(&folder, &["add", "."]);
    user.git(&folder, &["commit", "--quiet", "-m", "add the login"]);
    user.git(&folder, &["push", "--quiet", "origin", &branch]);
    let head = user.git_output(&folder, &["rev-parse", "HEAD"]);
    (project, folder, branch, head.trim().to_owned())
}

/// The forge merges `branch` at `head` by squash and deletes it, and a fetch prunes it.
fn squash_merged(user: &User, project: &Path, branch: &str, head: &str) {
    std::fs::write(project.join("login.ts"), "login\n").unwrap();
    user.git(project, &["add", "."]);
    user.git(project, &["commit", "--quiet", "-m", "add the login (#12)"]);
    user.git(project, &["push", "--quiet", "origin", "main"]);
    user.git(project, &["push", "--quiet", "origin", "--delete", branch]);
    user.git(project, &["fetch", "--quiet", "--prune", "origin"]);
    // From here on, reached as GitHub is: through the fake `ssh`.
    user.git(
        project,
        &["remote", "set-url", "origin", "git@github.com:acme/app.git"],
    );
    user.call(
        "project.set_settings",
        json!({"name": "app", "repositories": [
            {"path": ".", "forge": {"kind": "github", "repository": "acme/app"}}]}),
    )
    .unwrap();
    user.gh_script(json!({"pulls": {"acme/app": {branch: {
        "number": 12, "title": "Add the login", "state": "MERGED", "headRefName": branch,
        "headRefOid": head, "baseRefName": "main", "url": "https://github.com/acme/app/pull/12"
    }}}}));
}

/// A commit the forge added to `branch` (its base merged into it), which the user's clone never
/// fetched: the forge keeps it as the head of the pull request.
fn brought_up_to_date(user: &User, branch: &str) -> String {
    let there = user.path("forge-side");
    let remote = user.path("remotes/app.git");
    user.git(
        &user.path(""),
        &[
            "clone",
            "--quiet",
            "--branch",
            branch,
            remote.to_str().unwrap(),
            there.to_str().unwrap(),
        ],
    );
    let said = "bring it up to date";
    user.git(&there, &["commit", "--quiet", "--allow-empty", "-m", said]);
    user.git(
        &there,
        &["push", "--quiet", "origin", "HEAD:refs/pull/12/head"],
    );
    let head = user.git_output(&there, &["rev-parse", "HEAD"]);
    head.trim().to_owned()
}

fn commit_after_the_merge(user: &User, folder: &Path) {
    std::fs::write(folder.join("later.ts"), "later\n").unwrap();
    user.git(folder, &["add", "."]);
    user.git(folder, &["commit", "--quiet", "-m", "after the merge"]);
}

/// The removal a root in Full asks of its own workspace.
fn asked_in_full(user: &User) -> Answer {
    let (id, mcp) = root_in_login(user);
    user.call("agent.mode", json!({"agent": id, "mode": "full"}))
        .unwrap();
    mcp.call("workspace", json!({"action": "remove"}))
}

fn user_on_github() -> User {
    user().with_fake_gh().with_fake_ssh(&[])
}

#[test]
fn a_workspace_squash_merged_is_removed_without_asking() {
    let user = user_on_github();
    let (project, folder, branch, head) = pushed(&user);
    squash_merged(&user, &project, &branch, &head);

    done(asked_in_full(&user));

    assert!(no_request(&user), "a request was held");
    assert!(!folder.exists());
}

#[test]
fn a_workspace_squash_merged_then_switched_to_its_base_is_removed_without_asking() {
    let user = user_on_github();
    let (project, folder, branch, head) = pushed(&user);
    squash_merged(&user, &project, &branch, &head);
    user.git(
        &folder,
        &[
            "switch",
            "--quiet",
            "-c",
            "next",
            "--no-track",
            "origin/main",
        ],
    );

    done(asked_in_full(&user));

    assert!(no_request(&user), "a request was held");
    assert!(!folder.exists());
}

#[test]
fn a_workspace_whose_branch_the_forge_brought_up_to_date_is_removed_once_merged() {
    let user = user_on_github();
    let (project, folder, branch, _) = pushed(&user);
    let head = brought_up_to_date(&user, &branch);
    squash_merged(&user, &project, &branch, &head);

    done(asked_in_full(&user));

    assert!(no_request(&user), "a request was held");
    assert!(!folder.exists());
}

#[test]
fn a_commit_made_after_the_merge_is_still_held() {
    // On its branch, on its branch left by a switch, and after a merge of a commit only the forge
    // has.
    for (switched, updated) in [(false, false), (true, false), (false, true)] {
        let user = user_on_github();
        let (project, folder, branch, mut head) = pushed(&user);
        if updated {
            head = brought_up_to_date(&user, &branch);
        }
        squash_merged(&user, &project, &branch, &head);
        commit_after_the_merge(&user, &folder);
        if switched {
            user.git(
                &folder,
                &[
                    "switch",
                    "--quiet",
                    "-c",
                    "next",
                    "--no-track",
                    "origin/main",
                ],
            );
        }

        let number = held(asked_in_full(&user));

        let says = request(&user, number)["says"].to_string();
        assert!(says.contains("has commits on no remote"), "{says}");
        assert!(says.contains("after the merge"), "{says}");
        assert!(folder.join("flaky.sh").exists());
    }
}

#[test]
fn in_auto_the_removal_goes_to_the_judge() {
    let user = judged_user();
    project(&user);
    let folder = login(&user);
    let (id, mcp) = root_in_login(&user);

    let text = done(mcp.call("workspace", json!({"action": "remove"})));

    assert!(no_request(&user), "a request was held");
    let prompts = judge_prompts(&user);
    assert_eq!(prompts.len(), 1, "{prompts:?}");
    assert!(prompts[0].contains("Tool: workspace"), "{prompts:?}");
    assert!(
        text.contains(
            "The workspace login is removed; you now work in the project's folder (main)"
        ),
        "{text}"
    );
    assert!(!folder.exists());
    assert_eq!(agent(&user, &id)["workspace"], Value::Null);
}

#[test]
fn a_removal_held_because_it_would_lose_something_names_it_to_the_agent() {
    let user = user();
    project(&user);
    let folder = login(&user);
    for n in 0..12 {
        std::fs::write(folder.join(format!("notes-{n:02}.txt")), "notes\n").unwrap();
    }
    let (_, mcp) = root_in_login(&user);

    let answered = mcp.call("workspace", json!({"action": "remove"}));

    let text = answered.text.clone();
    // As the card's short form: its first lines, then how many more.
    assert!(
        text.contains("Lost for good\n  Not committed\n    notes-00.txt\n"),
        "{text}"
    );
    assert!(text.contains("(4 more"), "{text}");
    assert!(!text.contains("notes-11.txt"), "{text}");
    assert!(text.contains("Commit and push"), "{text}");
    held(answered);
}

#[test]
fn in_auto_a_removal_that_would_lose_work_is_held_without_the_judge() {
    let user = judged_user();
    project(&user);
    let folder = login(&user);
    std::fs::write(folder.join("notes.txt"), "notes\n").unwrap();
    let (_, mcp) = root_in_login(&user);

    let number = held(mcp.call("workspace", json!({"action": "remove"})));

    let asked = request(&user, number);
    assert_eq!(asked["class"], "base", "{asked}");
    assert!(
        asked["says"]
            .to_string()
            .contains("notes.txt holds work that is not committed"),
        "{asked}"
    );
    assert!(
        judge_prompts(&user).is_empty(),
        "{:?}",
        judge_prompts(&user)
    );
    assert!(folder.join("notes.txt").exists());
}

#[test]
fn a_request_asked_while_its_agent_leaves_is_not_run_in_main() {
    // A judge that answers "ask" only once the file `go` of its folder exists: the call it judges
    // is decided after its agent moved.
    let user = User::with_fake_agent()
        .with_fake_escalation()
        .with_judge(json!([
            {"hold": "go"},
            {"say": "{\"verdict\": \"ask\", \"reason\": \"The user decides.\"}"}
        ]));
    let main = project(&user);
    let folder = login(&user);
    let opened = user.received_requests("session/new").len();
    user.call(
        "agent.run",
        json!({"project": "app", "workspace": "login", "message": "hello"}),
    )
    .unwrap();
    let (url, authorization) = server_of(&user, opened);
    let mcp = Mcp::initialize(&url, &authorization);
    let removal = held(mcp.call("workspace", json!({"action": "remove"})));
    let writing = std::thread::spawn(move || {
        let other = Mcp::initialize(&url, &authorization);
        other.call("run", json!({"line": "touch made.txt"}))
    });
    eventually("the judgement", || !judge_prompts(&user).is_empty());

    let body = answer(&user, "approve", removal).body;
    assert!(body.contains("has now done it"), "{body}");
    std::fs::write(user.path("fake-judge/go"), "").unwrap();
    let written = writing.join().unwrap();

    // Refused when it is asked, or not run when it is allowed: never written from main.
    if written.text.starts_with("Waiting for") {
        let number = held(written);
        let output = user.run(&["approve", &number.to_string()]);
        if output.status.success() {
            let body = answer_of(&user, number).body;
            assert!(
                body.contains("asked in the workspace login, which you have left"),
                "{body}"
            );
        }
    } else {
        let text = refused(written);
        assert!(
            text.contains("asked in the workspace login, which you have left"),
            "{text}"
        );
    }
    std::thread::sleep(Duration::from_millis(500));
    assert!(!main.join("made.txt").exists(), "run in main");
    assert!(!folder.exists());
}

/// The branch of the workspace `login`, as the daemon shows it.
fn branch_of(user: &User) -> String {
    workspace(user, "login").unwrap()["branch"]
        .as_str()
        .unwrap()
        .to_owned()
}

fn ready_workspace(user: &User) {
    user.call(
        "workspace.create",
        json!({"project": "app", "name": "login"}),
    )
    .unwrap();
    eventually("the setup's end", || {
        workspace(user, "login").unwrap()["state"] == "ready"
    });
}

#[test]
fn rename_branch_is_held_in_ask_done_on_approval_and_not_on_refusal() {
    let user = user();
    project(&user);
    ready_workspace(&user);
    let (_, mcp) = root(&user);
    let rename = json!({"action": "rename_branch", "name": "login", "branch": "fix/ABC-12-login"});

    let number = held(mcp.call("workspace", rename.clone()));
    let asked = request(&user, number);
    assert_eq!(asked["kind"], "action", "{asked}");
    let says = asked["says"].to_string();
    assert!(
        says.contains(
            "Rename the branch of the workspace login from app/login to fix/ABC-12-login in ."
        ),
        "{says}"
    );
    assert_eq!(branch_of(&user), "app/login", "renamed before the answer");
    answer(&user, "deny", number);
    assert_eq!(branch_of(&user), "app/login", "renamed on a refusal");

    let number = held(mcp.call("workspace", rename));
    let body = answer(&user, "approve", number).body;
    assert!(body.contains("has now done it"), "{body}");
    assert!(body.contains("fix/ABC-12-login"), "{body}");
    assert_eq!(branch_of(&user), "fix/ABC-12-login");
}

#[test]
fn rename_branch_is_judged_in_auto() {
    let user = judged_user();
    project(&user);
    ready_workspace(&user);
    let (_, mcp) = root(&user);

    let text = done(mcp.call(
        "workspace",
        json!({"action": "rename_branch", "name": "login", "branch": "fix/ABC-12-login"}),
    ));

    assert!(text.contains("fix/ABC-12-login"), "{text}");
    assert_eq!(branch_of(&user), "fix/ABC-12-login");
    let prompts = judge_prompts(&user);
    let prompt = prompts.last().expect("the judge was asked");
    assert!(
        prompt.contains("it renames the branch of a workspace"),
        "{prompt}"
    );
    assert!(no_request(&user));
}

#[test]
fn a_rename_that_cannot_be_done_is_refused_before_anything_is_asked() {
    let user = user();
    let folder = project(&user);
    ready_workspace(&user);
    let made = workspace(&user, "login").unwrap()["folder"].clone();
    user.git(
        std::path::Path::new(made.as_str().unwrap()),
        &["push", "--quiet", "origin", "app/login"],
    );
    let (_, mcp) = root(&user);

    let pushed = refused(mcp.call(
        "workspace",
        json!({"action": "rename_branch", "name": "login", "branch": "fix/ABC-12-login"}),
    ));
    assert!(pushed.contains("is on origin in ."), "{pushed}");
    let missing = refused(mcp.call(
        "workspace",
        json!({"action": "rename_branch", "name": "login"}),
    ));
    assert!(missing.contains("needs branch"), "{missing}");
    assert!(no_request(&user));
    assert_eq!(branch_of(&user), "app/login");
    assert!(folder.exists());
}

// A session's new workspace on the branch the launch names (#466): the card says the branch, and
// that is the branch made.

/// A session for the user in the new workspace `login`, with `more` arguments.
fn launch_in_login(mcp: &Mcp, more: Value) -> Answer {
    let mut asked = json!({"title": "Pickup dashboard", "brief": "Build it.", "kind": "handed",
        "base": "base branch", "new_workspace": "login"});
    asked
        .as_object_mut()
        .unwrap()
        .extend(more.as_object().unwrap().clone());
    mcp.call("agent_launch", asked)
}

#[test]
fn agent_launch_with_new_workspace_makes_the_branch_named() {
    let user = judged_user();
    project(&user);
    let (_, mcp) = root(&user);

    let text = done(launch_in_login(
        &mcp,
        json!({"branch": "feat/ABC-8-pickup-dashboard", "base": {".": "main"}}),
    ));

    assert!(text.contains("login"), "{text}");
    let made = workspace(&user, "login").unwrap();
    assert_eq!(made["branch"], "feat/ABC-8-pickup-dashboard", "{made}");
    assert_eq!(made["repositories"][0]["base"]["branch"], "main", "{made}");
    eventually("the setup's end", || {
        workspace(&user, "login").unwrap()["state"] == "ready"
    });
    let folder = PathBuf::from(made["folder"].as_str().unwrap());
    assert_eq!(
        user.git_output(&folder, &["branch", "--show-current"])
            .trim(),
        "feat/ABC-8-pickup-dashboard"
    );

    // A branch or a base without new_workspace is refused, naming the field to use.
    for more in [
        json!({"branch": "fix/ABC-9-x"}),
        json!({"base": {".": "main"}}),
    ] {
        let mut asked = json!({"title": "t", "brief": "b", "kind": "handed",
            "workspace": "login"});
        asked
            .as_object_mut()
            .unwrap()
            .extend(more.as_object().unwrap().clone());
        let text = refused(mcp.call("agent_launch", asked));
        assert!(text.contains("new_workspace"), "{text}");
    }
}

#[test]
fn the_launch_card_shows_the_branch_that_will_be_made() {
    let user = user();
    project(&user);
    let (_, mcp) = root(&user);

    let number = held(launch_in_login(
        &mcp,
        json!({"branch": "feat/ABC-8-pickup-dashboard"}),
    ));
    let says = request(&user, number)["says"].to_string();
    assert!(
        says.contains("Create the workspace login on the branch feat/ABC-8-pickup-dashboard"),
        "{says}"
    );
    let body = answer(&user, "approve", number).body;
    assert!(body.contains("has now done it"), "{body}");
    assert_eq!(
        workspace(&user, "login").unwrap()["branch"],
        "feat/ABC-8-pickup-dashboard"
    );

    // Without branch, the card says the default, and that is the branch made.
    let number = held(mcp.call(
        "agent_launch",
        json!({"title": "Other", "brief": "Build it.", "kind": "handed",
            "base": "base branch", "new_workspace": "other"}),
    ));
    let says = request(&user, number)["says"].to_string();
    assert!(
        says.contains("Create the workspace other on the branch app/other"),
        "{says}"
    );
    answer(&user, "approve", number);
    assert_eq!(workspace(&user, "other").unwrap()["branch"], "app/other");
}

#[test]
fn agent_launch_refuses_a_branch_outside_the_format_naming_the_pattern() {
    let user = user();
    project(&user);
    let format = "^(feat|fix)/[A-Z]+-[0-9]+-[a-z0-9-]+$";
    user.call(
        "project.set_conventions",
        json!({"name": "app", "branch_format": format}),
    )
    .unwrap();
    let (_, mcp) = root(&user);

    // Named, or the default app/login: refused before the user is asked.
    for more in [json!({"branch": "feature/login"}), json!({})] {
        let text = refused(launch_in_login(&mcp, more));
        assert!(text.contains(format), "{text}");
    }
    assert!(no_request(&user));
    assert!(workspace(&user, "login").is_err());

    // Within the format, the user is asked.
    held(launch_in_login(&mcp, json!({"branch": "fix/ABC-12-login"})));
}

#[test]
fn the_launch_card_shows_the_base_chosen_and_refuses_one_the_workspace_cannot_use() {
    let user = user();
    project(&user);
    let (_, mcp) = root(&user);

    let number = held(launch_in_login(&mcp, json!({"base": {".": "main"}})));
    let says = request(&user, number)["says"].to_string();
    assert!(
        says.contains("It starts from main as origin has it, fetched once allowed"),
        "{says}"
    );
    answer(&user, "deny", number);

    // A repository the workspace does not take, or a name git refuses: before the user is asked.
    for (base, why) in [
        (
            json!({"api": "main"}),
            "api is not a repository of project app",
        ),
        (
            json!({".": "main..x"}),
            "main..x is not a branch name git accepts",
        ),
    ] {
        let text = refused(launch_in_login(&mcp, json!({"base": base})));
        assert!(text.contains(why), "{text}");
    }
    assert!(no_request(&user));
}
