//! The scenarios of #2658, on every system the daemon runs on (Linux and macOS): it starts, a
//! project is added, an agent takes a turn, reads and writes files, asks a permission, and the
//! daemon stops clean; a command that must be confined runs confined or not at all, and one in Full
//! runs; what a killed daemon left running is ended by the next one; a secret is kept and masked. The
//! agents are the fake ACP agent, in throwaway repositories and temporary XDG folders, with the
//! keyring in the daemon's memory, never the machine's.

use crate::common;

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use common::User;
use common::mcp::{Answer, Mcp, server_of};
use flottille_system::processes;
use serde_json::{Value, json};

/// What a command that must be confined is answered where nothing is.
const CANNOT: &str = "This machine cannot confine a command yet: it runs in Full only";
const SECRET: &str = "s3cr3t-jira-token";

/// Whether this system confines a command: Linux alone does.
const CONFINES: bool = cfg!(target_os = "linux");

/// A project `app` over a throwaway repository; its folder.
fn project(user: &User) -> PathBuf {
    let folder = user.path("work/app");
    user.git_init(&folder);
    std::fs::write(folder.join("README.md"), "app\n").unwrap();
    user.git(&folder, &["add", "README.md"]);
    user.git(&folder, &["commit", "--quiet", "-m", "start"]);
    user.call("project.add", json!({"folder": folder, "name": "app"}))
        .unwrap();
    folder
}

/// An agent of `app` that was sent `message`: its id, and the session of its tools.
fn agent(user: &User, message: &str) -> (String, Mcp) {
    let opened = user.received_requests("session/new").len();
    let answer = user
        .call("agent.run", json!({"project": "app", "message": message}))
        .unwrap();
    let id = answer["agent"]["id"].as_str().unwrap().to_owned();
    let (url, authorization) = server_of(user, opened);
    (id, Mcp::initialize(&url, &authorization))
}

fn cli(user: &User, args: &[&str]) -> String {
    let output = user.run(args);
    let said = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "{args:?}: {said}");
    String::from_utf8(output.stdout).unwrap()
}

fn done(answer: Answer) -> String {
    assert!(!answer.error, "an error: {}", answer.text);
    assert!(!answer.text.starts_with("Waiting for"), "{}", answer.text);
    answer.text
}

fn eventually(what: &str, check: impl Fn() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(20);
    while !check() {
        assert!(Instant::now() < deadline, "{what} never happened");
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// Whether the process runs: one that ended and waits for its parent runs nothing.
fn runs(pid: u32) -> bool {
    processes::read(pid).is_some_and(|process| !process.ended)
}

fn pid_in(file: &Path) -> Option<u32> {
    std::fs::read_to_string(file).ok()?.trim().parse().ok()
}

fn daemon_pid(user: &User) -> u32 {
    user.status()["pid"].as_u64().unwrap() as u32
}

/// The line of a shell script that writes its process id to `file`, then stays.
fn stays(folder: &Path, file: &Path) -> &'static str {
    let script = format!(
        "#!/bin/sh\necho $$ > '{}'\nexec sleep 300\n",
        file.display()
    );
    std::fs::write(folder.join("stays.sh"), script).unwrap();
    "sh stays.sh"
}

#[test]
fn a_daemon_starts_an_agent_works_through_its_tools_asks_a_permission_and_the_daemon_stops_clean() {
    let user = User::with_fake_agent();
    user.fake_script(json!({"turns": [{"when": "hello", "do": [{"say": "Hello there!"}]}]}));
    let folder = project(&user);
    let (id, mcp) = agent(&user, "hello");
    eventually("the end of the turn", || {
        cli(&user, &["agent", "show", &id]).contains("Hello there!")
    });

    assert!(done(mcp.call("fs_read", json!({"path": "README.md"}))).contains("app"));
    // In Ask, a write is a card the user answers.
    let notes = folder.join("notes.txt");
    let held = mcp.call(
        "fs_write",
        json!({"path": "notes.txt", "content": "written\n"}),
    );
    let number = held
        .text
        .strip_prefix("Waiting for the user's approval, request #")
        .and_then(|rest| rest.split_once('.'))
        .unwrap_or_else(|| panic!("not held: {}", held.text))
        .0;
    assert!(!notes.exists());
    cli(&user, &["approve", number]);
    eventually("the file the user allowed", || {
        std::fs::read_to_string(&notes).is_ok_and(|text| text == "written\n")
    });

    let pids: Vec<u32> = user
        .received()
        .iter()
        .filter(|record| record["started"] == true)
        .filter_map(|record| record["pid"].as_u64())
        .map(|pid| pid as u32)
        .chain([daemon_pid(&user)])
        .collect();
    assert!(pids.len() > 1, "{pids:?}");
    cli(&user, &["daemon", "stop"]);
    eventually("the end of all it ran", || {
        !pids.iter().any(|pid| runs(*pid))
    });
    assert!(!user.path("runtime/flottille/daemon.sock").exists());
}

#[test]
fn a_command_that_must_be_confined_is_confined_or_refused_whole_and_in_full_it_runs() {
    let user = User::with_fake_agent().with_allowing_judge();
    let folder = project(&user);
    let (id, mcp) = agent(&user, "hello");
    for mode in ["ask", "auto"] {
        cli(&user, &["agent", "mode", &id, mode]);
        let made = folder.join(format!("made-in-{mode}"));
        let answer = mcp.call("run", json!({"line": format!("touch {}", made.display())}));
        match CONFINES {
            true => assert!(!answer.text.contains(CANNOT), "{}", answer.text),
            false => {
                assert!(answer.error, "{}", answer.text);
                assert!(answer.text.contains(CANNOT), "{}", answer.text);
                std::thread::sleep(Duration::from_millis(500));
                assert!(!made.exists(), "it ran in {mode}");
            }
        }
    }
    // Refused, not held for an answer that could not make it run.
    if !CONFINES {
        let asked: Value = serde_json::from_str(&cli(&user, &["approvals", "--json"])).unwrap();
        assert_eq!(asked["requests"], json!([]));
    }

    cli(&user, &["agent", "mode", &id, "full"]);
    let made = folder.join("made-in-full");
    let answer = done(mcp.call("run", json!({"line": format!("touch {}", made.display())})));
    assert!(answer.contains("exited with code 0"), "{answer}");
    assert!(made.exists());
}

#[test]
fn a_task_and_a_service_of_the_users_are_confined_or_refused_whole() {
    let user = User::with_fake_agent();
    let folder = project(&user);
    let file = user.project_file("app");
    let mut text = std::fs::read_to_string(&file).unwrap();
    let made = folder.join("made-by-a-task");
    text.push_str(&format!(
        "\n[tasks.make]\nline = \"touch {}\"\n",
        made.display()
    ));
    std::fs::write(&file, text).unwrap();

    let ran = user.call("task.run", json!({"project": "app", "name": "make"}));

    match CONFINES {
        true => {
            ran.unwrap();
            eventually("the task", || made.exists());
        }
        false => {
            assert!(ran.unwrap_err().1.contains(CANNOT));
            std::thread::sleep(Duration::from_millis(500));
            assert!(!made.exists());
        }
    }
}

#[test]
fn what_flottille_says_of_its_sandbox_is_what_it_does() {
    let user = User::new();
    user.status();

    let report: Value = serde_json::from_slice(&user.run(&["doctor", "--json"]).stdout).unwrap();

    let warnings = report["sandbox"]["warnings"].to_string();
    assert_eq!(warnings.contains(CANNOT), !CONFINES, "{warnings}");
}

#[test]
fn what_a_killed_daemon_left_running_is_ended_by_the_next_one() {
    let user = User::with_fake_agent();
    user.fake_script(json!({"linger": true}));
    let folder = project(&user);
    let (id, mcp) = agent(&user, "hello");
    cli(&user, &["agent", "mode", &id, "full"]);
    let file = user.path("stays.pid");
    let line = stays(&folder, &file);
    done(mcp.call("run", json!({"line": line, "timeout": 1})));
    eventually("the command", || pid_in(&file).is_some());
    let command = pid_in(&file).unwrap();
    let started = user.received();
    let agent = started.iter().find(|record| record["started"] == true);
    let agent = agent.unwrap()["pid"].as_u64().unwrap() as u32;
    let daemon = daemon_pid(&user);

    // SAFETY: kill has no memory precondition.
    unsafe { libc::kill(daemon as i32, libc::SIGKILL) };
    eventually("the daemon's end", || !runs(daemon));
    assert!(runs(agent) && runs(command), "they outlive it");
    let next = daemon_pid(&user);

    assert_ne!(next, daemon);
    eventually("the end of the agent", || !runs(agent));
    eventually("the end of the command", || !runs(command));
}

#[test]
fn a_secret_is_kept_and_masked_with_the_keyring_of_the_tests() {
    let user = User::with_fake_agent();
    user.fake_script(json!({"turns": [
        {"when": "tell", "do": [{"say": format!("the token is {SECRET}, keep it")}]}
    ]}));
    project(&user);
    user.call(
        "vault.set",
        json!({"name": "jira", "secret": SECRET, "description": "Logs time"}),
    )
    .unwrap();

    let (id, _) = agent(&user, "tell");

    eventually("the masked words", || {
        cli(&user, &["agent", "show", &id]).contains("the token is [masked], keep it")
    });
    let listed = user.call("vault.list", json!({})).unwrap();
    assert_eq!(listed["entries"][0]["name"], "jira");
    assert!(!listed.to_string().contains(SECRET), "{listed}");
    user.call("vault.remove", json!({"name": "jira"})).unwrap();
    let listed = user.call("vault.list", json!({})).unwrap();
    assert_eq!(listed["entries"], json!([]));
}

#[test]
fn a_client_an_agent_started_is_refused() {
    let user = User::with_fake_agent();
    project(&user);
    let (id, mcp) = agent(&user, "hello");
    cli(&user, &["agent", "mode", &id, "full"]);

    let line = format!("{} daemon stop", env!("CARGO_BIN_EXE_flottille"));
    let answer = mcp.call("run", json!({"line": line}));

    assert!(
        !answer.text.contains("exited with code 0"),
        "{}",
        answer.text
    );
    assert!(runs(daemon_pid(&user)));
}
