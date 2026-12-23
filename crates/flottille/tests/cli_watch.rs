//! What a program that follows Flottille from outside its window relies on (`docs/cli.md`,
//! "A program that follows Flottille"): `watch --hello` says from where it listens, and
//! `--no-start` never starts a daemon, against the real daemon with temporary XDG folders.

use crate::common;

use std::io::{BufRead, BufReader};
use std::os::unix::fs::DirBuilderExt;
use std::process::{Child, Output, Stdio};
use std::time::{Duration, Instant};

use common::User;
use serde_json::{Value, json};

/// The exit code of `--no-start` when no daemon runs (`docs/cli.md`).
const NOT_RUNNING: i32 = 3;

fn add_project(user: &User, name: &str) {
    let folder = user.path(&format!("work/{name}"));
    user.git_init(&folder);
    user.call("project.add", json!({"folder": folder, "name": name}))
        .unwrap();
}

/// The exit code of `child`, which ends within 20 s.
fn code_of(child: &mut Child) -> Option<i32> {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        if let Some(status) = child.try_wait().unwrap() {
            return status.code();
        }
        if Instant::now() > deadline {
            let _ = child.kill();
            let _ = child.wait();
            panic!("the command did not end");
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// It ended because no daemon runs, said so on the standard error alone, and started none.
fn refused_with_no_daemon(user: &User, what: &str, output: &Output) {
    let said = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(NOT_RUNNING), "{what}: {said}");
    assert!(said.contains("no daemon is running"), "{what}: {said}");
    assert!(output.stdout.is_empty(), "{what}");
    assert!(
        !user.path("runtime/flottille/daemon.sock").exists(),
        "{what} started a daemon"
    );
    assert!(
        !user.path("state/flottille/daemon.log").exists(),
        "{what} started a daemon"
    );
}

#[test]
fn watch_says_from_where_it_listens_before_any_event() {
    let user = User::new();
    user.status();
    let watch = user.watch(&["--hello"]);
    let hello = watch.next_event();
    let from = hello["data"]["seq"].as_u64().unwrap();
    assert_eq!(
        hello,
        json!({"name": "watch.started", "data": {"seq": from}})
    );

    // Said right after that line: printed, with nothing between the two lost.
    add_project(&user, "app");
    let seen = watch.until(|event| event["name"] == "project.added");
    let stored = user
        .watch(&["--after", &from.to_string()])
        .until(|event| event["name"] == "project.added");
    assert_eq!(seen, stored);

    // With `--after`, it listens from there: the stored events follow the line.
    let resumed = user.watch(&["--hello", "--after", "0"]);
    assert_eq!(
        resumed.next_event(),
        json!({"name": "watch.started", "data": {"seq": 0}})
    );
    assert_eq!(resumed.next_event()["name"], "daemon.started");
}

#[test]
fn watch_without_the_option_prints_what_it_did() {
    let user = User::new();
    user.status();
    let stored = user.watch(&["--after", "0"]);
    assert_eq!(stored.next_event()["name"], "daemon.started");
    let new = user.watch(&[]);
    // The subscription is answered before anything is printed; give it a moment to be in place.
    std::thread::sleep(Duration::from_secs(1));
    add_project(&user, "app");
    let seen = new.until(|event| event["name"] == "project.added");
    assert!(
        seen.iter()
            .all(|event| event["seq"].is_u64() && event["name"] != "watch.started"),
        "{seen:?}"
    );
}

#[test]
fn no_start_never_starts_the_daemon() {
    let user = User::new();
    for line in [
        &["bot", "list", "--no-start"][..],
        &["watch", "--no-start"],
        &["watch", "--hello", "--no-start"],
        &["bot", "face", "Ada", "--no-start"],
        &["--no-start", "status"],
        &["daemon", "stop", "--no-start"],
    ] {
        refused_with_no_daemon(&user, &line.join(" "), &user.run(line));
    }

    // The daemon it would start itself is the one command it makes no sense of.
    let refused = user.run(&["daemon", "--no-start"]);
    assert_eq!(refused.status.code(), Some(1));

    // With a daemon, a command does what it does without the option.
    user.status();
    let listed = user.run(&["bot", "list", "--json", "--no-start"]);
    assert!(listed.status.success());
    let listed: Value = serde_json::from_slice(&listed.stdout).unwrap();
    assert_eq!(listed["bots"], json!([]));
}

/// A daemon that finishes before it goes is one the user stopped: another is not waited for.
#[test]
fn no_start_does_not_wait_for_a_daemon_that_is_finishing() {
    let user = User::new();
    let runtime = user.path("runtime/flottille");
    std::fs::DirBuilder::new()
        .mode(0o700)
        .create(&runtime)
        .unwrap();
    let pid = format!("{}\n", std::process::id());
    std::fs::write(runtime.join("daemon.lock"), &pid).unwrap();
    std::fs::write(runtime.join("daemon.finishing"), &pid).unwrap();
    let lock = std::fs::File::open(runtime.join("daemon.lock")).unwrap();
    lock.try_lock().unwrap();

    let asked = Instant::now();
    let output = user.run(&["bot", "list", "--no-start"]);

    refused_with_no_daemon(&user, "bot list", &output);
    assert!(asked.elapsed() < Duration::from_secs(5), "it waited");
}

#[test]
fn watch_no_start_ends_with_its_exit_code_when_the_daemon_stops() {
    let user = User::new();
    user.status();
    let mut watch = user
        .command(&["watch", "--hello", "--no-start"])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut lines = BufReader::new(watch.stdout.take().unwrap()).lines();
    let hello: Value = serde_json::from_str(&lines.next().unwrap().unwrap()).unwrap();
    assert_eq!(hello["name"], "watch.started");

    assert!(user.run(&["daemon", "stop"]).status.success());

    assert_eq!(code_of(&mut watch), Some(NOT_RUNNING));
    // It was told the stop first, as any watch.
    let last: Value = serde_json::from_str(&lines.last().unwrap().unwrap()).unwrap();
    assert_eq!(last["name"], "daemon.stopping");
    let said = std::io::read_to_string(watch.stderr.take().unwrap()).unwrap();
    assert!(said.contains("no daemon is running"), "{said}");
    assert!(!user.path("runtime/flottille/daemon.sock").exists());
}
