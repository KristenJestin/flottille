//! The scenarios of #2259 for the requests about agents, approvals, runs, services and a project's
//! removal: a folder of the user's that never answers, as one of a disk or a network that is gone,
//! holds the one request that reads it. The others are answered meanwhile, and that one is told so
//! at the limit. What never answers is a FIFO no one writes, in the place of a file it reads.

use crate::common;

use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use common::User;
use common::mcp::{Mcp, server_of};
use flottille_core::store::Store;
use serde_json::{Value, json};

/// How long the daemon waits for a folder here, in ms: long enough to see the others answered.
const LIMIT: &str = "3000";
/// The same where the folder answers again in time, something having changed meanwhile.
const LONG: &str = "20000";

/// A user whose folder `work/app` can be made to never answer (`goes_away`).
fn user() -> User {
    user_waiting(LIMIT)
}

fn user_waiting(limit: &str) -> User {
    let user = User::with_fake_agent();
    let app = user.path("work/app");
    user.with_env("FLOTTILLE_TEST_HUNG_FOLDER", app.to_str().unwrap())
        .with_env("FLOTTILLE_TEST_PINS_MS", limit)
}

/// The project `app` over a throwaway repository, its folder.
fn app(user: &User) -> PathBuf {
    let folder = user.path("work/app");
    user.git_init(&folder);
    std::fs::create_dir_all(folder.join(".claude/commands")).unwrap();
    std::fs::write(
        folder.join(".claude/commands/greet.md"),
        "---\ndescription: Greet\n---\nSay hello.\n",
    )
    .unwrap();
    user.git(&folder, &["add", "."]);
    user.git(&folder, &["commit", "--quiet", "-m", "start"]);
    user.call("project.add", json!({"folder": folder, "name": "app"}))
        .unwrap();
    folder
}

fn eventually(what: &str, mut check: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(20);
    while !check() {
        assert!(Instant::now() < deadline, "{what} never happened");
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// A session of `app` in its main checkout, idle: its id and its tools.
fn session(user: &User) -> (String, Mcp) {
    session_in(user, "auto")
}

fn session_in(user: &User, mode: &str) -> (String, Mcp) {
    let opened = user.received_requests("session/new").len();
    let asked = json!({"project": "app", "message": "hello", "gate_mode": mode});
    let started = user.call("agent.start", asked).unwrap();
    let id = started["agent"]["id"].as_str().unwrap().to_owned();
    let (url, authorization) = server_of(user, opened);
    idle(user, &id);
    (id, Mcp::initialize(&url, &authorization))
}

fn state(user: &User, agent: &str) -> Value {
    user.call("agent.show", json!({"agent": agent})).unwrap()["agent"].clone()
}

fn idle(user: &User, agent: &str) {
    eventually("the end of its turn", || {
        state(user, agent)["state"] == "idle"
    });
}

fn store(user: &User) -> Store {
    Store::open_read_only(&user.path("state/flottille/flottille.db")).unwrap()
}

/// `file` never answers: a FIFO no one writes.
fn never_answers(file: &Path) {
    let made = std::process::Command::new("mkfifo").arg(file).status();
    assert!(made.unwrap().success());
}

/// It answers again: what waits for it goes on.
fn answers_again(file: &Path) {
    let mut open = std::fs::OpenOptions::new();
    drop(open.read(true).write(true).open(file).unwrap());
    std::fs::remove_file(file).unwrap();
}

/// The folder of `app` never answers, whatever is read there.
fn goes_away(user: &User) -> PathBuf {
    let hangs = user.path("work/app/.hangs");
    never_answers(&hangs);
    hangs
}

/// Asks `method` on a connection of its own, its answer not waited for.
fn ask(user: &User, method: &str, params: Value) -> UnixStream {
    let mut stream = UnixStream::connect(user.path("runtime/flottille/daemon.sock")).unwrap();
    let request = json!({"id": "held", "method": method, "params": params});
    stream.write_all(format!("{request}\n").as_bytes()).unwrap();
    stream
}

/// The other requests are answered while one waits for the folder.
fn others_are_answered(user: &User) {
    std::thread::sleep(Duration::from_millis(300));
    let asked = Instant::now();
    user.call("daemon.status", json!({})).unwrap();
    user.call("agent.list", json!({})).unwrap();
    user.call("run.list", json!({})).unwrap();
    assert!(
        asked.elapsed() < Duration::from_secs(2),
        "the others waited {:?}",
        asked.elapsed()
    );
}

/// `method`, which reads what never answers, holds none of the others: its own answer.
fn held(user: &User, method: &str, params: Value) -> Value {
    let stream = ask(user, method, params);
    others_are_answered(user);
    answer_on(stream)
}

fn answer_on(stream: UnixStream) -> Value {
    let wait = Some(Duration::from_secs(20));
    stream.set_read_timeout(wait).unwrap();
    let mut line = String::new();
    BufReader::new(stream).read_line(&mut line).unwrap();
    serde_json::from_str(&line).unwrap()
}

/// `method` waits for `file`, which answers again once `meanwhile` is done: its answer.
fn answered_after(
    user: &User,
    file: &Path,
    method: &str,
    params: Value,
    meanwhile: impl FnOnce(),
) -> Value {
    let stream = ask(user, method, params);
    others_are_answered(user);
    meanwhile();
    answers_again(file);
    answer_on(stream)
}

/// The same for a call of an agent's tool: what it is answered.
fn called_after(
    user: &User,
    mcp: Mcp,
    file: &Path,
    (tool, args): (&'static str, Value),
    meanwhile: impl FnOnce(),
) -> String {
    let calling = std::thread::spawn(move || mcp.call(tool, args).text);
    others_are_answered(user);
    meanwhile();
    answers_again(file);
    // An agent stopped meanwhile may have lost its connection.
    calling.join().unwrap_or_default()
}

/// The processes of the fake agent started so far.
fn starts(user: &User) -> usize {
    let received = user.received();
    received.iter().filter(|e| e["started"] == true).count()
}

fn prompted(user: &User, said: &str) -> bool {
    user.received_requests("session/prompt")
        .iter()
        .any(|request| request["params"]["prompt"].to_string().contains(said))
}

/// The process of the agent goes: the next message starts another.
fn let_go(user: &User, agent: &str) {
    user.call("agent.reload_tools", json!({"agent": agent}))
        .unwrap();
    user.watch(&["--after", "0"]).until(|event| {
        event["name"] == "agent.released" && event["data"]["agent"].as_str() == Some(agent)
    });
}

/// What `held` was refused with, which says the folder.
fn refused(user: &User, method: &str, params: Value) -> String {
    let answer = held(user, method, params);
    let why = answer["error"]["message"].as_str();
    let why = why.unwrap_or_else(|| panic!("not refused: {answer}"));
    assert!(why.contains("does not answer"), "{why}");
    why.to_owned()
}

/// `method` once its folder answers again: it is asked of it again, not refused for ever.
fn once_it_answers(user: &User, method: &str, params: &Value) -> Value {
    let mut answer = None;
    eventually("the folder answering again", || {
        answer = user.call(method, params.clone()).ok();
        answer.is_some()
    });
    answer.unwrap()
}

#[test]
fn an_agent_started_where_the_rules_never_answer_holds_no_other_request() {
    let user = user();
    let rules = app(&user).join("CLAUDE.md");
    never_answers(&rules);
    let asked = json!({"project": "app", "message": "hello"});

    refused(&user, "agent.start", asked.clone());

    let listed = user.call("agent.list", json!({})).unwrap();
    assert_eq!(listed["agents"], json!([]), "a session was left: {listed}");
    answers_again(&rules);
    std::fs::write(&rules, "Write tests first.\n").unwrap();
    let started = once_it_answers(&user, "agent.start", &asked);
    let id = started["agent"]["id"].as_str().unwrap();
    let agent = store(&user).agent(id).unwrap().unwrap();
    assert!(agent.instructions.contains("Write tests first."));
}

#[test]
fn a_message_with_a_command_whose_file_never_answers_holds_no_other_request() {
    let user = user();
    app(&user);
    user.call("command.import", json!({"project": "app"}))
        .unwrap();
    let (agent, _mcp) = session(&user);
    let hangs = goes_away(&user);
    let asked = json!({"agent": agent, "message": "/greet everyone"});

    refused(&user, "agent.send", asked.clone());

    // One that reads no file goes, whatever the folder does.
    user.call("agent.send", json!({"agent": agent, "message": "plain"}))
        .unwrap();
    let sent = |said: &str| {
        user.received_requests("session/prompt")
            .iter()
            .any(|request| request["params"]["prompt"].to_string().contains(said))
    };
    eventually("the plain message", || sent("plain"));
    assert!(!sent("everyone"), "the refused message was sent");
    answers_again(&hangs);
    once_it_answers(&user, "agent.send", &asked);
    eventually("the command", || sent("Say hello."));
}

#[test]
fn an_agent_whose_folder_does_not_answer_keeps_its_message_and_its_tree_and_goes_on_by_itself() {
    let user = user();
    app(&user);
    let (agent, mcp) = session_in(&user, "full");
    let brief = json!({"kind": "child", "title": "worker", "brief": "Wait for me."});
    let launched = mcp.call("agent_launch", brief);
    assert!(!launched.error, "{}", launched.text);
    let agents = store(&user).agents().unwrap();
    let child = agents.iter().find(|child| child.id != agent);
    let child = child.unwrap().id.clone();
    idle(&user, &child);
    idle(&user, &agent);
    let_go(&user, &agent);
    let hangs = goes_away(&user);

    let message = json!({"agent": agent, "message": "again"});
    let sent = held(&user, "agent.send", message);

    assert!(sent["error"].is_null(), "{sent}");
    let waits = |said: &str| {
        let now = state(&user, &agent);
        now["state"] == "idle" && now["state_reason"].to_string().contains(said)
    };
    eventually("its wait", || waits("does not answer"));
    assert!(!prompted(&user, "again"));
    let of_the_child = state(&user, &child)["state"].clone();
    assert!(
        of_the_child != "ended" && of_the_child != "failed",
        "{of_the_child}"
    );
    // Rung while its folder is gone, it waits on.
    user.call("agent.send", json!({"agent": agent, "message": "and more"}))
        .unwrap();
    std::thread::sleep(Duration::from_millis(500));
    eventually("its wait again", || waits("does not answer"));

    // Nobody writes to it: its folder answering is enough.
    answers_again(&hangs);
    eventually("the message kept", || prompted(&user, "again"));
    eventually("the one after", || prompted(&user, "and more"));
    idle(&user, &agent);
    assert_eq!(state(&user, &agent)["state_reason"], Value::Null);
}

#[test]
fn a_task_where_the_secrets_never_answer_holds_no_other_request() {
    let user = user();
    let secrets = app(&user).join(".env");
    let task = json!({"project": "app", "name": "hello", "line": "echo hello"});
    user.call("task.add", task).unwrap();
    never_answers(&secrets);
    let asked = json!({"project": "app", "name": "hello"});

    refused(&user, "task.run", asked.clone());

    let ran = user.call("run.list", json!({"project": "app", "ended": true}));
    assert_eq!(ran.unwrap()["commands"], json!([]), "it ran all the same");
    answers_again(&secrets);
    once_it_answers(&user, "task.run", &asked);
}

#[test]
fn a_run_restarted_where_the_secrets_never_answer_goes_on_and_holds_no_other_request() {
    let user = user();
    let secrets = app(&user).join(".env");
    let task = json!({"project": "app", "name": "wait", "line": "sleep 300"});
    user.call("task.add", task).unwrap();
    let run = user.call("task.run", json!({"project": "app", "name": "wait"}));
    let run = json!({"run": run.unwrap()["run"]});
    never_answers(&secrets);

    refused(&user, "run.restart", run.clone());

    let output = user.call("run.output", run.clone()).unwrap();
    assert_eq!(output["state"], "running", "it was stopped: {output}");
    answers_again(&secrets);
    let again = once_it_answers(&user, "run.restart", &run);
    assert_ne!(again["run"]["run"], run["run"], "{again}");
}

#[test]
fn a_line_the_user_runs_where_the_secrets_never_answer_holds_no_other_request() {
    let user = user();
    let folder = app(&user);
    let (agent, _mcp) = session(&user);
    let line = json!({"agent": agent, "line": "echo hello"});
    let read = user.call("run.check", line.clone()).unwrap();
    assert_eq!(read["refused"], Value::Null, "{read}");
    let mut asked = line.clone();
    asked["read"] = json!({"words": read["words"], "folder": read["folder"],
        "machine": read["machine"]});
    let secrets = folder.join(".env");
    never_answers(&secrets);

    refused(&user, "run.start", asked.clone());

    answers_again(&secrets);
    once_it_answers(&user, "run.start", &asked);
    // Read for its dialog too, before anything runs.
    let hangs = goes_away(&user);
    refused(&user, "run.check", line);
    answers_again(&hangs);
}

#[test]
fn a_service_whose_secrets_never_answer_holds_no_other_request() {
    let user = user();
    user.status();
    let folder = user.path("home/tools/db");
    std::fs::create_dir_all(&folder).unwrap();
    let service = json!({"name": "db", "folder": folder, "line": "sleep 300"});
    user.call("service.add", service).unwrap();
    let secrets = folder.join(".env");
    never_answers(&secrets);

    refused(&user, "service.start", json!({"name": "db"}));

    answers_again(&secrets);
    once_it_answers(&user, "service.start", &json!({"name": "db"}));
}

#[test]
fn a_call_allowed_where_the_secrets_never_answer_is_not_done_and_holds_no_other_request() {
    let user = user();
    let folder = app(&user);
    let (_, mcp) = session(&user);
    let elsewhere = user.path("elsewhere/note.txt");
    let write = json!({"path": elsewhere, "content": "written\n"});
    let waits = mcp.call("fs_write", write).text;
    let (_, number) = waits.split_once("request #").expect(&waits);
    let number: u64 = number.split_once('.').unwrap().0.parse().unwrap();
    let secrets = folder.join(".env");
    never_answers(&secrets);

    let allowed = held(&user, "approval.approve", json!({"number": number}));

    assert!(allowed["error"].is_null(), "{allowed}");
    let id = format!("approval-{number}");
    let mut told = None;
    eventually("the agent's answer", || {
        others_are_answered(&user);
        told = store(&user).delivery(&id).unwrap();
        told.is_some()
    });
    let told = told.unwrap().body;
    assert!(told.contains("was not executed"), "{told}");
    assert!(told.contains("does not answer"), "{told}");
    assert!(!elsewhere.exists(), "it was done, and said not to be");
    answers_again(&secrets);
}

#[test]
fn a_project_whose_disk_is_gone_is_removed_and_holds_no_other_request() {
    let user = user();
    app(&user);
    let hangs = goes_away(&user);

    let removed = held(&user, "project.remove", json!({"name": "app"}));

    assert_eq!(removed["result"]["removed"], "app", "{removed}");
    let listed = user.call("project.list", json!({})).unwrap();
    assert_eq!(listed["projects"], json!([]), "{listed}");
    answers_again(&hangs);
}

// What changes while a folder is waited for: what was decided before is decided again.

#[test]
fn a_child_of_an_agent_stopped_while_its_rules_are_read_is_not_started() {
    let user = user_waiting(LONG);
    let rules = app(&user).join("CLAUDE.md");
    let (agent, mcp) = session_in(&user, "full");
    never_answers(&rules);
    let launch = json!({"kind": "child", "title": "worker", "brief": "Do it."});

    called_after(&user, mcp, &rules, ("agent_launch", launch), || {
        user.call("agent.stop", json!({"agent": agent})).unwrap();
    });

    std::thread::sleep(Duration::from_millis(500));
    let agents = store(&user).agents().unwrap();
    let ids: Vec<&str> = agents.iter().map(|agent| agent.id.as_str()).collect();
    assert_eq!(ids, [agent.as_str()], "a child was left");
}

#[test]
fn a_session_led_from_a_tree_that_leaves_full_while_its_rules_are_read_is_not_in_full() {
    let user = user_waiting(LONG);
    let rules = app(&user).join("CLAUDE.md");
    let (agent, mcp) = session_in(&user, "full");
    never_answers(&rules);
    let launch = json!({"kind": "led", "title": "Another", "brief": "Do it."});

    let said = called_after(&user, mcp, &rules, ("agent_launch", launch), || {
        user.call("agent.mode", json!({"agent": agent, "mode": "ask"}))
            .unwrap();
    });

    let agents = store(&user).agents().unwrap();
    let led = agents.iter().find(|led| led.id != agent);
    let led = led.unwrap_or_else(|| panic!("not started: {said}"));
    assert_eq!(led.gate_mode.as_str(), "ask");
}

#[test]
fn a_session_started_while_its_project_is_edited_has_what_the_project_says_now() {
    let user = user_waiting(LONG);
    let rules = app(&user).join("CLAUDE.md");
    never_answers(&rules);
    let asked = json!({"project": "app", "message": "hello"});

    let started = answered_after(&user, &rules, "agent.start", asked, || {
        let file = user.project_file("app");
        let text = std::fs::read_to_string(&file).unwrap();
        let skill = "[skills.guide]\ndescription = \"The zebra guide\"\npath = \"docs\"\n";
        std::fs::write(&file, format!("{text}\n{skill}")).unwrap();
    });

    let id = started["result"]["agent"]["id"].as_str();
    let id = id.unwrap_or_else(|| panic!("not started: {started}"));
    let agent = store(&user).agent(id).unwrap().unwrap();
    assert!(agent.instructions.contains("The zebra guide"));
}

#[test]
fn nothing_starts_in_a_project_removed_while_its_folder_is_read() {
    let user = user_waiting(LONG);
    let folder = app(&user);
    let rules = folder.join("CLAUDE.md");
    never_answers(&rules);
    let gone = || {
        let removed = user.call("project.remove", json!({"name": "app"})).unwrap();
        assert_eq!(removed["removed"], "app", "{removed}");
    };
    let asked = json!({"project": "app", "message": "hello"});
    let started = answered_after(&user, &rules, "agent.start", asked, gone);
    assert!(started["result"].is_null(), "{started}");
    assert!(store(&user).agents().unwrap().is_empty());

    user.call("project.add", json!({"folder": folder, "name": "app"}))
        .unwrap();
    let task = json!({"project": "app", "name": "hello", "line": "touch made"});
    user.call("task.add", task).unwrap();
    let secrets = folder.join(".env");
    never_answers(&secrets);
    let asked = json!({"project": "app", "name": "hello"});
    let ran = answered_after(&user, &secrets, "task.run", asked, gone);
    assert!(ran["result"].is_null(), "{ran}");
    std::thread::sleep(Duration::from_millis(500));
    assert!(!folder.join("made").exists(), "it ran");
}

#[test]
fn a_task_edited_while_an_allowed_run_of_it_waits_is_asked_again() {
    let user = user_waiting(LONG);
    let folder = app(&user);
    let task = json!({"project": "app", "name": "deploy", "line": "touch first",
        "ask_before_running": true});
    user.call("task.add", task).unwrap();
    let (_, mcp) = session(&user);
    let waits = mcp.call("run", json!({"task": "deploy"})).text;
    let (_, number) = waits.split_once("request #").expect(&waits);
    let number: u64 = number.split_once('.').unwrap().0.parse().unwrap();
    let secrets = folder.join(".env");
    never_answers(&secrets);

    let allow = json!({"number": number});
    answered_after(&user, &secrets, "approval.approve", allow, || {
        // It says the command it was allowed for, not this one.
        let edited = json!({"project": "app", "name": "deploy", "line": "touch second"});
        user.call("task.edit", edited).unwrap();
    });

    eventually("the end of what was allowed", || {
        let pending = user.call("approval.list", json!({})).unwrap()["waiting"] == 1;
        let told = store(&user)
            .delivery(&format!("approval-{number}"))
            .unwrap();
        pending || told.is_some()
    });
    std::thread::sleep(Duration::from_millis(500));
    assert!(!folder.join("second").exists(), "a line nobody allowed ran");
    let waiting = user.call("approval.list", json!({})).unwrap();
    assert_eq!(waiting["waiting"], 1, "not asked again: {waiting}");
}

#[test]
fn a_run_made_ready_while_its_session_leaves_full_is_not_run_as_the_user_s_own() {
    let user = user_waiting(LONG);
    let folder = app(&user);
    // Its address is said by a command, which waits: it is between the mode read and the start.
    let script = folder.join("address.sh");
    std::fs::write(
        &script,
        "#!/bin/sh\ntouch asked\nwhile [ ! -e go ]; do sleep 0.05; done\necho http://localhost:1\n",
    )
    .unwrap();
    let mode = std::os::unix::fs::PermissionsExt::from_mode(0o755);
    std::fs::set_permissions(&script, mode).unwrap();
    let task = json!({"project": "app", "name": "web", "line": "touch made",
        "url": {"command": "./address.sh"}});
    user.call("task.add", task).unwrap();
    let (agent, mcp) = session_in(&user, "full");

    let calling = std::thread::spawn(move || mcp.call("run", json!({"task": "web"})).text);
    eventually("its address asked", || folder.join("asked").exists());
    user.call("agent.mode", json!({"agent": agent, "mode": "auto"}))
        .unwrap();
    std::fs::write(folder.join("go"), "").unwrap();

    let said = calling.join().unwrap();
    assert!(said.contains("left Full"), "{said}");
    assert!(!folder.join("made").exists(), "it ran");
}

#[test]
fn a_project_added_again_while_a_removal_waits_for_the_old_folder_is_kept_whole() {
    let user = user_waiting(LONG);
    app(&user);
    let other = user.path("work/other");
    user.git_init(&other);
    let hangs = goes_away(&user);

    // All of the old one is forgotten by then: its name is free.
    let removing = json!({"name": "app"});
    let removed = answered_after(&user, &hangs, "project.remove", removing, || {
        let again = json!({"folder": other, "name": "app"});
        user.call("project.add", again).unwrap();
        let task = json!({"project": "app", "name": "hello", "line": "echo hello"});
        user.call("task.add", task).unwrap();
    });

    assert_eq!(removed["result"]["removed"], "app", "{removed}");
    let shown = user.call("project.show", json!({"name": "app"})).unwrap();
    assert_eq!(Path::new(shown["folder"].as_str().unwrap()), other);
    user.call("task.run", json!({"project": "app", "name": "hello"}))
        .unwrap();
}

#[test]
fn a_run_stopped_while_its_restart_waits_does_not_start_again() {
    let user = user_waiting(LONG);
    let folder = app(&user);
    let task = json!({"project": "app", "name": "wait", "line": "sleep 300"});
    user.call("task.add", task).unwrap();
    let ran = user.call("task.run", json!({"project": "app", "name": "wait"}));
    let run = json!({"run": ran.unwrap()["run"]});
    let secrets = folder.join(".env");
    never_answers(&secrets);

    let again = answered_after(&user, &secrets, "run.restart", run.clone(), || {
        user.call("run.stop", run.clone()).unwrap();
    });

    let why = again["error"]["message"].as_str().unwrap_or_default();
    assert!(why.contains("asked to stop"), "{again}");
    assert!(store(&user).running_runs().unwrap().is_empty());
}

#[test]
fn a_run_stopped_as_its_restart_ends_it_says_that_it_no_longer_runs() {
    let user = user_waiting(LONG);
    let folder = app(&user);
    let script = folder.join("slow.sh");
    // Its end takes a second: the user's stop comes meanwhile.
    std::fs::write(
        &script,
        "#!/bin/sh\ntrap 'touch ending; sleep 1; exit' TERM\ntouch up\nwhile :; do sleep 0.1; done\n",
    )
    .unwrap();
    let mode = std::os::unix::fs::PermissionsExt::from_mode(0o755);
    std::fs::set_permissions(&script, mode).unwrap();
    let task = json!({"project": "app", "name": "slow", "line": "./slow.sh"});
    user.call("task.add", task).unwrap();
    let ran = user.call("task.run", json!({"project": "app", "name": "slow"}));
    let run = json!({"run": ran.unwrap()["run"]});
    eventually("its start", || folder.join("up").exists());

    let restart = ask(&user, "run.restart", run.clone());
    eventually("its end", || folder.join("ending").exists());
    user.call("run.stop", run).unwrap();

    let again = answer_on(restart);
    let why = again["error"]["message"].as_str().unwrap_or_default();
    assert!(why.contains("asked to stop"), "{again}");
    assert!(why.contains("is no longer running"), "{again}");
    assert!(store(&user).running_runs().unwrap().is_empty());
}

#[test]
fn an_agent_stopped_while_its_folder_is_waited_for_is_given_no_process() {
    let user = user_waiting(LONG);
    app(&user);
    let (agent, _mcp) = session(&user);
    let_go(&user, &agent);
    let before = starts(&user);
    let hangs = goes_away(&user);

    let message = json!({"agent": agent, "message": "again"});
    answered_after(&user, &hangs, "agent.send", message, || {
        user.call("agent.stop", json!({"agent": agent})).unwrap();
    });

    std::thread::sleep(Duration::from_secs(1));
    assert_eq!(starts(&user), before, "a process for an agent that ended");
    assert_eq!(state(&user, &agent)["state"], "ended");
}

#[test]
fn a_message_whose_agent_ends_while_its_command_is_read_is_refused() {
    let user = user_waiting(LONG);
    app(&user);
    user.call("command.import", json!({"project": "app"}))
        .unwrap();
    let (agent, _mcp) = session(&user);
    let hangs = goes_away(&user);

    let message = json!({"agent": agent, "message": "/greet everyone"});
    let sent = answered_after(&user, &hangs, "agent.send", message, || {
        user.call("agent.stop", json!({"agent": agent})).unwrap();
    });

    assert_eq!(sent["error"]["code"], "refused", "{sent}");
}

#[test]
fn a_launch_refused_at_the_limit_says_that_its_workspace_stays() {
    let user = user();
    let folder = app(&user);
    let remote = user.path("remotes/app.git");
    let remote = remote.to_str().unwrap();
    user.git(&user.path(""), &["init", "--quiet", "--bare", remote]);
    user.git(&folder, &["remote", "add", "origin", remote]);
    user.git(&folder, &["push", "--quiet", "origin", "main"]);
    let rules = folder.join("CLAUDE.md");
    let (_, mcp) = session_in(&user, "full");
    never_answers(&rules);

    let launch = json!({"kind": "led", "title": "worker", "brief": "Do it.",
        "base": "base branch", "new_workspace": "fresh"});
    let said = mcp.call("agent_launch", launch).text;

    assert!(said.contains("does not answer"), "{said}");
    assert!(
        said.contains("workspace fresh was made and stays"),
        "{said}"
    );
    user.call("workspace.show", json!({"project": "app", "name": "fresh"}))
        .unwrap();
    answers_again(&rules);
}

#[test]
fn a_project_s_file_with_a_typo_stops_no_command_of_a_session_in_full() {
    let user = user();
    let folder = app(&user);
    let (_, mcp) = session_in(&user, "full");
    let file = user.project_file("app");
    let text = std::fs::read_to_string(&file).unwrap();
    std::fs::write(&file, format!("{text}\nmax_children = \n")).unwrap();

    let ran = mcp.call("run", json!({"line": "touch made"}));

    assert!(!ran.error, "{}", ran.text);
    assert!(folder.join("made").exists(), "{}", ran.text);
}

/// A user whose silent folders are asked again after a second.
fn user_asking_again() -> User {
    user_waiting("1000").with_env("FLOTTILLE_TEST_AGAIN_MS", "1000")
}

/// The agent, let go, is sent `message` while its folder does not answer, and waits for it: the
/// message's id.
fn made_to_wait(user: &User, agent: &str, message: &str) -> String {
    let sent = user
        .call("agent.send", json!({"agent": agent, "message": message}))
        .unwrap();
    eventually("its wait", || {
        let now = state(user, agent);
        now["state"] == "idle" && now["state_reason"].to_string().contains("does not answer")
    });
    sent["delivery"].as_str().unwrap().to_owned()
}

#[test]
fn an_agent_goes_on_once_its_folder_is_mounted_again_though_the_first_read_never_ends() {
    let user = user_asking_again();
    app(&user);
    let (agent, _mcp) = session(&user);
    let_go(&user, &agent);
    let hangs = goes_away(&user);
    made_to_wait(&user, &agent, "again");

    // Another mount in its place: what waits for the pipe waits for ever.
    std::fs::remove_file(&hangs).unwrap();

    eventually("the message kept", || prompted(&user, "again"));
}

#[test]
fn an_agent_with_nothing_left_to_read_says_no_more_of_its_folder_once_it_answers() {
    let user = user_asking_again();
    app(&user);
    let (agent, _mcp) = session(&user);
    let_go(&user, &agent);
    let hangs = goes_away(&user);
    let delivery = made_to_wait(&user, &agent, "again");
    let withdrawn = json!({"agent": agent, "delivery": delivery});
    user.call("agent.unqueue", withdrawn).unwrap();

    answers_again(&hangs);

    eventually("its line cleared", || {
        state(&user, &agent)["state_reason"].is_null()
    });
    assert!(!prompted(&user, "again"));
}

#[test]
fn the_leader_of_a_session_whose_folder_does_not_answer_is_told_once() {
    let user = user_asking_again();
    app(&user);
    let (leader, mcp) = session_in(&user, "full");
    let launch = json!({"kind": "led", "title": "Another", "brief": "Do it."});
    let launched = mcp.call("agent_launch", launch);
    assert!(!launched.error, "{}", launched.text);
    let agents = store(&user).agents().unwrap();
    let led = agents.iter().find(|led| led.id != leader).unwrap();
    let led = led.id.clone();
    idle(&user, &led);
    idle(&user, &leader);
    let_go(&user, &led);
    let hangs = goes_away(&user);

    made_to_wait(&user, &led, "again");

    let told = || {
        user.received_requests("session/prompt")
            .iter()
            .filter(|request| {
                let said = request["params"]["prompt"].to_string();
                said.contains("cannot work: its folder does not answer")
            })
            .count()
    };
    eventually("its leader told", || told() == 1);
    made_to_wait(&user, &led, "and more");
    std::thread::sleep(Duration::from_secs(1));
    assert_eq!(told(), 1);
    answers_again(&hangs);
}

#[test]
fn a_pipe_nobody_writes_is_said_by_its_name_and_its_folder_goes_on() {
    let user = user();
    let folder = app(&user);
    let secrets = folder.join(".env");
    let task = json!({"project": "app", "name": "hello", "line": "echo hello"});
    user.call("task.add", task).unwrap();
    never_answers(&secrets);
    let run = json!({"project": "app", "name": "hello"});

    let why = refused(&user, "task.run", run.clone());

    assert!(why.contains(".env is a pipe"), "{why}");
    // The folder answers: a session starts there at once.
    let start = json!({"project": "app", "message": "hello"});
    user.call("agent.start", start).unwrap();
    // A file in its place is read at once too, whatever waited for the pipe.
    std::fs::remove_file(&secrets).unwrap();
    std::fs::write(&secrets, "TOKEN=hunter2-hunter2\n").unwrap();
    user.call("task.run", run).unwrap();
}

#[test]
fn a_task_whose_folder_goes_silent_as_it_is_judged_is_refused_for_that() {
    let user = user_waiting("1000").with_judge(json!([
        {"wait": 3000},
        {"say": "{\"verdict\": \"allow\", \"reason\": \"It fits the task.\"}"}
    ]));
    let folder = app(&user);
    let task = json!({"project": "app", "name": "touch", "line": "touch made"});
    user.call("task.add", task).unwrap();
    let (_, mcp) = session(&user);

    let calling = std::thread::spawn(move || mcp.call("run", json!({"task": "touch"})).text);
    eventually("the judge asked", || !user.judge_received().is_empty());
    let hangs = goes_away(&user);

    let said = calling.join().unwrap();
    answers_again(&hangs);
    assert!(said.contains("does not answer"), "{said}");
    assert!(!said.contains("changed since"), "{said}");
    assert!(!folder.join("made").exists(), "it ran");
}

/// A user whose folder `disk`, of no project, can be made to never answer: that folder.
fn user_with_a_disk(limit: &str) -> (User, PathBuf) {
    let user = User::with_fake_agent();
    let disk = user.path("disk");
    std::fs::create_dir_all(&disk).unwrap();
    let user = user
        .with_env("FLOTTILLE_TEST_HUNG_FOLDER", disk.to_str().unwrap())
        .with_env("FLOTTILLE_TEST_PINS_MS", limit);
    (user, disk)
}

/// The block `line` of a message of `agent`, as `run.check` takes it.
fn block(agent: &str, line: &str) -> Value {
    json!({"agent": agent, "line": line, "language": "sh"})
}

/// Runs `line` as its dialog read it: the run's id.
fn ran_block(user: &User, agent: &str, line: &str) -> String {
    let mut asked = block(agent, line);
    let read = user.call("run.check", asked.clone()).unwrap();
    assert_eq!(read["refused"], Value::Null, "{read}");
    asked["read"] = json!({"words": read["words"], "folder": read["folder"],
        "machine": read["machine"]});
    if read["commands"].as_array().is_some_and(|all| all.len() > 1) {
        asked["read"]["commands"] = read["commands"].clone();
    }
    let started = user.call("run.start", asked).unwrap();
    started["run"]["run"].as_str().unwrap().to_owned()
}

/// A block whose second command runs in `disk`, which never answers once the first command, in
/// the folder of `app`, has started: the run, the first command having just ended well.
fn gone_before_its_second_command(user: &User, agent: &str, disk: &Path) -> (String, PathBuf) {
    let folder = user.path("work/app");
    let first = folder.join("first.sh");
    std::fs::write(
        &first,
        "#!/bin/sh\ntouch up\nwhile [ ! -e go ]; do sleep 0.05; done\ntouch over\n",
    )
    .unwrap();
    let mode = std::os::unix::fs::PermissionsExt::from_mode(0o755);
    std::fs::set_permissions(&first, mode).unwrap();
    let line = format!("./first.sh\ncd {}\ntouch made", disk.display());
    let run = ran_block(user, agent, &line);
    eventually("the first command", || folder.join("up").exists());
    let hangs = disk.join(".hangs");
    never_answers(&hangs);
    std::fs::write(folder.join("go"), "").unwrap();
    eventually("its end", || folder.join("over").exists());
    (run, hangs)
}

#[test]
fn a_cd_of_a_block_to_a_dead_disk_holds_only_that_block() {
    let (user, disk) = user_with_a_disk(LIMIT);
    let folder = app(&user);
    let (agent, _mcp) = session(&user);
    let hangs = disk.join(".hangs");
    never_answers(&hangs);
    let there = block(&agent, &format!("cd {}\ntouch made", disk.display()));

    let why = refused(&user, "run.check", there.clone());

    // The disk is said silent, never the project's folder, where a block runs at once.
    assert!(why.contains(disk.to_str().unwrap()), "{why}");
    let asked = Instant::now();
    ran_block(&user, &agent, "touch here");
    assert!(asked.elapsed() < Duration::from_secs(2), "it waited too");
    eventually("the other block", || folder.join("here").exists());
    answers_again(&hangs);
    once_it_answers(&user, "run.check", &there);
}

#[test]
fn a_later_command_of_a_block_whose_folder_goes_silent_is_said_not_to_have_run() {
    let (user, disk) = user_with_a_disk(LIMIT);
    app(&user);
    let (agent, _mcp) = session(&user);

    let (run, hangs) = gone_before_its_second_command(&user, &agent, &disk);

    others_are_answered(&user);
    let run = json!({"run": run});
    let mut ended = Value::Null;
    eventually("its end", || {
        ended = user.call("run.output", run.clone()).unwrap();
        ended["state"] != "running"
    });
    answers_again(&hangs);
    assert_eq!(ended["exit_code"], 127, "{ended}");
    let output = ended["output"].as_str().unwrap();
    assert!(output.contains("does not answer"), "{output}");
    // The first one ended well: the run is at the one that could not start.
    assert_eq!(ended["begun"], 2, "{ended}");
    eventually("what its agent is told", || {
        prompted(
            &user,
            "Ran, in order: `./first.sh`, `touch made`, which failed.",
        )
    });
    assert!(!disk.join("made").exists(), "it ran");
}

#[test]
fn stop_ends_a_block_that_waits_for_the_folder_of_its_next_command() {
    let (user, disk) = user_with_a_disk(LONG);
    app(&user);
    let (agent, _mcp) = session(&user);
    let (run, hangs) = gone_before_its_second_command(&user, &agent, &disk);
    std::thread::sleep(Duration::from_millis(500));

    let asked = Instant::now();
    let stopped = user.call("run.stop", json!({"run": run})).unwrap();

    assert!(
        asked.elapsed() < Duration::from_secs(5),
        "it stopped after {:?}",
        asked.elapsed()
    );
    assert_eq!(stopped["run"]["state"], "stopped", "{stopped}");
    assert_eq!(stopped["run"]["stopped_by"], "user", "{stopped}");
    eventually("what its agent is told", || {
        prompted(&user, "Ran, in order: `./first.sh`. Not run: `touch made`.")
    });
    answers_again(&hangs);
    std::thread::sleep(Duration::from_millis(500));
    assert!(!disk.join("made").exists(), "it ran");
}
