//! A client that finds a daemon starting waits for it instead of starting another (#1741): the
//! daemon holds its lock before it listens, which a store's migration makes long, and every client
//! that spawned `flottille daemon` meanwhile only added a line, "a daemon is already running", to
//! the log. The starting daemon is played by the test: it holds the lock, and listens later.

use std::fs::{File, OpenOptions};
use std::io::{BufRead, BufReader, Write};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::os::unix::net::UnixListener;
use std::process::{Child, Output, Stdio};
use std::time::{Duration, Instant};

use serde_json::Value;

use crate::common;

fn runtime(user: &common::User) -> std::path::PathBuf {
    let runtime = user.path("runtime/flottille");
    std::fs::DirBuilder::new()
        .mode(0o700)
        .recursive(true)
        .create(&runtime)
        .unwrap();
    runtime
}

/// The lock of a daemon that is starting, held by this test with its pid in it.
fn hold_lock(user: &common::User) -> File {
    let mut lock = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .mode(0o600)
        .open(runtime(user).join("daemon.lock"))
        .unwrap();
    lock.try_lock().unwrap();
    writeln!(lock, "{}", std::process::id()).unwrap();
    lock
}

/// The daemon's log, which a client that starts a daemon creates.
fn log(user: &common::User) -> String {
    std::fs::read_to_string(user.path("state/flottille/daemon.log")).unwrap_or_default()
}

fn status(user: &common::User) -> Child {
    user.command(&["status", "--json"])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap()
}

/// The daemon is listening at last: answers every request with an empty result, until the test ends.
fn listen(user: &common::User) {
    let listener = UnixListener::bind(runtime(user).join("daemon.sock")).unwrap();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(stream) = stream else { return };
            std::thread::spawn(move || {
                let mut writer = stream.try_clone().unwrap();
                for line in BufReader::new(stream).lines() {
                    let Ok(line) = line else { return };
                    let request: Value = serde_json::from_str(&line).unwrap();
                    let answer =
                        serde_json::json!({"id": request["id"], "result": {"listening": true}});
                    if writeln!(writer, "{answer}").is_err() {
                        return;
                    }
                }
            });
        }
    });
}

/// The output of `command` if it ended within `wait`, else `None`.
fn ended_within(mut command: Child, wait: Duration) -> Option<Output> {
    let deadline = Instant::now() + wait;
    while command.try_wait().unwrap().is_none() {
        if Instant::now() > deadline {
            let _ = command.kill();
            let _ = command.wait();
            return None;
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    Some(command.wait_with_output().unwrap())
}

/// While a starting daemon holds the lock and does not listen, the client waits for its socket:
/// it started no daemon (its log, which starting one creates, is not there), then it answers once
/// the daemon listens.
#[test]
fn a_client_waits_while_a_starting_daemon_holds_the_lock_and_spawns_none() {
    let user = common::User::new();
    let lock = hold_lock(&user);
    let mut client = status(&user);

    std::thread::sleep(Duration::from_secs(2));
    assert!(client.try_wait().unwrap().is_none(), "the client gave up");
    assert_eq!(log(&user), "", "the client started a daemon");
    assert!(!user.path("state/flottille/daemon.log").exists());

    listen(&user);
    let output = ended_within(client, Duration::from_secs(10)).expect("the client did not answer");
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let answer: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(answer["listening"], true, "{answer}");
    drop(lock);
}

/// Clients that start at once start one daemon between them: none of the others finds, in its
/// log, a daemon refusing to run beside the first.
#[test]
fn several_clients_starting_at_once_spawn_one_daemon() {
    let user = common::User::new();
    let clients: Vec<Child> = (0..8).map(|_| status(&user)).collect();
    for client in clients {
        let output =
            ended_within(client, Duration::from_secs(30)).expect("a client did not answer");
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
    }
    let log = log(&user);
    assert!(!log.contains("already running"), "{log}");
}

/// A client that waits for a daemon that migrates its store says so once, not at every poll.
#[test]
fn the_wait_is_said_once() {
    let user = common::User::new();
    let lock = hold_lock(&user);
    std::fs::write(
        runtime(&user).join("daemon.updating"),
        format!("{}\n", std::process::id()),
    )
    .unwrap();
    let client = status(&user);

    std::thread::sleep(Duration::from_secs(2));
    assert!(!user.path("state/flottille/daemon.log").exists());
    let _ = std::fs::remove_file(runtime(&user).join("daemon.updating"));
    listen(&user);
    let output = ended_within(client, Duration::from_secs(10)).expect("the client did not answer");
    let said = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "{said}");
    assert_eq!(said.matches("Updating the store…").count(), 1, "{said}");
    drop(lock);
}

/// A lock no live process holds, its pid left in the file by a daemon that crashed, is taken
/// over as before: the client starts a daemon and it answers.
#[test]
fn a_lock_held_by_no_live_process_is_taken_over() {
    let user = common::User::new();
    std::fs::write(runtime(&user).join("daemon.lock"), "999999\n").unwrap();
    let client = status(&user);
    let output = ended_within(client, Duration::from_secs(30)).expect("the client did not answer");
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let answer: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert!(answer.is_object(), "{answer}");
}
