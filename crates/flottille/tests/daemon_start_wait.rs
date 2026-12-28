//! A client that finds a daemon starting waits for it instead of starting another (#1741): the
//! daemon holds its lock before it listens, which a store's migration makes long, and every client
//! that spawned `flottille daemon` meanwhile only added a line, "a daemon is already running", to
//! the log. The starting daemon is played by the test: it holds the lock, and listens later. One
//! whose disk is slow is waited for as long as it lives, one that died is said at once (#2562).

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

fn second_daemon(user: &common::User, wait_ms: &str) -> Child {
    user.command(&["daemon"])
        .env("FLOTTILLE_START_WAIT_MS", wait_ms)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap()
}

/// A held lock is no daemon that serves: one that stops, or an update, holds it. The daemon
/// started meanwhile waits for it, then runs.
#[test]
fn a_daemon_started_while_another_stops_runs_once_the_lock_is_free() {
    let user = common::User::new();
    let lock = hold_lock(&user);
    let mut daemon = second_daemon(&user, "60000");

    std::thread::sleep(Duration::from_secs(1));
    let early = daemon.try_wait().unwrap();
    drop(lock);

    assert!(early.is_none(), "it ended while nothing served: {early:?}");
    // Not asked before it listens: a client that finds the lock free starts a daemon of its own.
    let deadline = Instant::now() + Duration::from_secs(30);
    while !runtime(&user).join("daemon.sock").exists() {
        assert!(Instant::now() < deadline, "it never listened");
        std::thread::sleep(Duration::from_millis(25));
    }
    assert_eq!(user.status()["pid"], daemon.id());
    assert!(user.run(&["daemon", "stop"]).status.success());
    let output = ended_within(daemon, Duration::from_secs(10)).expect("it did not stop");
    assert!(output.status.success(), "{output:?}");
}

#[test]
fn a_daemon_started_while_another_starts_ends_cleanly_once_that_one_listens() {
    let user = common::User::new();
    let _lock = hold_lock(&user);
    let mut daemon = second_daemon(&user, "60000");
    std::thread::sleep(Duration::from_secs(1));
    let early = daemon.try_wait().unwrap();

    listen(&user);

    assert!(early.is_none(), "it ended while nothing served: {early:?}");
    let output = ended_within(daemon, Duration::from_secs(10)).expect("it did not end");
    assert!(output.status.success(), "{output:?}");
    let said = String::from_utf8_lossy(&output.stdout);
    assert!(said.contains("already running"), "{said}");
}

#[test]
fn a_daemon_that_waited_too_long_for_the_lock_fails_saying_so() {
    let user = common::User::new();
    let _lock = hold_lock(&user);
    let daemon = second_daemon(&user, "500");

    let output = ended_within(daemon, Duration::from_secs(10)).expect("it did not give up");

    assert!(!output.status.success(), "{output:?}");
    let said = String::from_utf8_lossy(&output.stderr);
    assert!(said.contains("holds the lock"), "{said}");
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

/// Until the daemon a client started holds its lock.
fn until_locked(user: &common::User) {
    let lock = runtime(user).join("daemon.lock");
    let deadline = Instant::now() + Duration::from_secs(20);
    while !File::open(&lock).is_ok_and(|lock| lock.try_lock_shared().is_err()) {
        assert!(Instant::now() < deadline, "no daemon took its lock");
        std::thread::sleep(Duration::from_millis(25));
    }
}

/// The disk stalls as the daemon opens its store, for longer than a client once waited (10 s):
/// the client that started it and one that never starts any wait for it, say once that Flottille
/// is starting, and are answered by that very daemon.
#[test]
fn a_daemon_slow_to_open_its_store_is_waited_for() {
    let slow = tempfile::tempdir().unwrap();
    let slow = slow.path().join("slow");
    std::fs::write(&slow, "").unwrap();
    let user =
        common::User::new().with_env("FLOTTILLE_TEST_SLOW_DISK_FILE", slow.to_str().unwrap());
    let mut client = status(&user);
    until_locked(&user);
    let mut other = user
        .command(&["status", "--json", "--no-start"])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();

    std::thread::sleep(Duration::from_secs(12));
    let early = (client.try_wait().unwrap(), other.try_wait().unwrap());
    let daemon = std::fs::read_to_string(runtime(&user).join("daemon.lock")).unwrap();
    std::fs::remove_file(&slow).unwrap();

    assert_eq!(early, (None, None), "a client gave up");
    for client in [client, other] {
        let output = ended_within(client, Duration::from_secs(30)).expect("it did not answer");
        let said = String::from_utf8_lossy(&output.stderr);
        assert!(output.status.success(), "{said}");
        assert_eq!(said.matches("Flottille is starting…").count(), 1, "{said}");
        let answer: Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(answer["pid"].to_string(), daemon.trim(), "{answer}");
    }
}

/// A store that cannot be opened ends the daemon: the client says so at once, with why, rather
/// than start it again and again.
#[test]
fn a_daemon_that_dies_as_it_starts_is_said_at_once() {
    let user = common::User::new();
    let state = user.path("state/flottille");
    std::fs::DirBuilder::new()
        .mode(0o700)
        .create(&state)
        .unwrap();
    std::fs::write(
        state.join("flottille.db"),
        "no database at all\n".repeat(400),
    )
    .unwrap();

    let began = Instant::now();
    let output = ended_within(status(&user), Duration::from_secs(30)).expect("it did not end");
    let took = began.elapsed();

    let said = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(1), "{said}");
    assert!(said.contains("did not start"), "{said}");
    assert!(
        said.contains("not a database"),
        "it does not say why: {said}"
    );
    assert!(took < Duration::from_secs(8), "said after {took:?}");
    assert_eq!(log(&user).matches("not a database").count(), 1);
}

/// A daemon that waits for another one, which still holds the store, is not slow: it is said at
/// once, with why, and is there once the other one went.
#[test]
fn a_daemon_that_waits_for_another_one_s_store_is_said() {
    let user = common::User::new();
    let state = user.path("state/flottille");
    std::fs::DirBuilder::new()
        .mode(0o700)
        .create(&state)
        .unwrap();
    std::fs::write(state.join("store.lock"), "4242\n").unwrap();
    let store = File::open(state.join("store.lock")).unwrap();
    store.try_lock().unwrap();

    let output = ended_within(status(&user), Duration::from_secs(30)).expect("it did not end");

    let said = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(1), "{said}");
    assert!(said.contains("Waiting for another Flottille"), "{said}");
    assert!(said.contains("(pid 4242)"), "{said}");
    assert!(!said.contains("Flottille is starting"), "{said}");
    drop(store);
    assert!(user.status()["pid"].is_u64());
}

/// A daemon that holds its lock and never answers is not waited for without an end.
#[test]
fn a_daemon_that_never_answers_is_said_in_the_end() {
    let user = common::User::new();
    let _lock = hold_lock(&user);
    for (line, code) in [
        (&["status", "--json"][..], 1),
        (&["status", "--json", "--no-start"], 3),
    ] {
        let client = user
            .command(line)
            .env("FLOTTILLE_START_WAIT_MS", "4000")
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let output = ended_within(client, Duration::from_secs(9)).expect("it did not end");
        let said = String::from_utf8_lossy(&output.stderr);
        assert_eq!(output.status.code(), Some(code), "{said}");
        assert_eq!(said.matches("Flottille is starting…").count(), 1, "{said}");
        assert_eq!(said.contains("within 4 s"), code == 1, "{said}");
    }
}
