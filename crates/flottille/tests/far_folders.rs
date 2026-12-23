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

/// A user whose folder `work/app` can be made to never answer (`goes_away`).
fn user() -> User {
    let user = User::with_fake_agent();
    let app = user.path("work/app");
    user.with_env("FLOTTILLE_TEST_HUNG_FOLDER", app.to_str().unwrap())
        .with_env("FLOTTILLE_TEST_PINS_MS", LIMIT)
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
    let opened = user.received_requests("session/new").len();
    let asked = json!({"project": "app", "message": "hello"});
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
    let wait = Some(Duration::from_secs(20));
    stream.set_read_timeout(wait).unwrap();
    let mut line = String::new();
    BufReader::new(stream).read_line(&mut line).unwrap();
    serde_json::from_str(&line).unwrap()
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
fn an_agent_whose_folder_never_answers_fails_to_start_and_holds_no_other_request() {
    let user = user();
    app(&user);
    let (agent, _mcp) = session(&user);
    user.call("agent.reload_tools", json!({"agent": agent}))
        .unwrap();
    // Its process goes: the next message starts another.
    user.watch(&["--after", "0"])
        .until(|event| event["name"] == "agent.released");
    let hangs = goes_away(&user);

    let sent = held(
        &user,
        "agent.send",
        json!({"agent": agent, "message": "again"}),
    );

    assert!(sent["error"].is_null(), "{sent}");
    eventually("its failure", || state(&user, &agent)["state"] == "failed");
    let why = state(&user, &agent)["state_reason"].to_string();
    assert!(why.contains("does not answer"), "{why}");
    answers_again(&hangs);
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
