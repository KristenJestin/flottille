//! A daemon started on a store as a long use leaves it (#1659): how long it takes to answer, its
//! migrations and its passes at start included, and how long the window's first load takes, each
//! request it makes timed as the window makes it.

use std::io::Write;
use std::os::unix::fs::DirBuilderExt;
use std::os::unix::net::UnixStream;
use std::time::{Duration, Instant};

use flottille_core::store::generated::{self, LARGE, SMALL, Sizes};
use serde_json::{Value, json};

use crate::common;

/// One request on a connection of its own, as the window's link sends it: its result, timed.
fn timed(user: &common::User, method: &str, params: Value) -> (Value, Duration) {
    let began = Instant::now();
    let mut stream = UnixStream::connect(user.path("runtime/flottille/daemon.sock")).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(120)))
        .unwrap();
    writeln!(
        stream,
        "{}",
        json!({"id": "1", "method": method, "params": params})
    )
    .unwrap();
    let answer: Value = serde_json::from_str(&common::read_line_patiently(stream)).unwrap();
    assert!(answer.get("error").is_none(), "{method}: {answer}");
    (answer["result"].clone(), began.elapsed())
}

/// The daemon's start on a generated store of `sizes`, and the window's first load (`read` of
/// its link): each step and how long it took.
fn start_and_load(sizes: &Sizes) -> (common::User, Vec<(String, Duration)>) {
    let user = common::User::new();
    let state = user.path("state/flottille");
    std::fs::DirBuilder::new()
        .mode(0o700)
        .recursive(true)
        .create(&state)
        .unwrap();
    // Every agent ended: the daemon resumes none.
    generated::write(&state.join("flottille.db"), &Sizes { idle: 0, ..*sizes });
    let mut steps = Vec::new();
    let began = Instant::now();
    // The command waits for the daemon as long as it migrates the store (#1677).
    user.status();
    steps.push((
        "the daemon's start, until it answers".to_owned(),
        began.elapsed(),
    ));
    // Then as every start after the first: the store migrated already.
    assert!(user.run(&["daemon", "stop"]).status.success());
    let began = Instant::now();
    user.status();
    steps.push((
        "the daemon's start again, migrated".to_owned(),
        began.elapsed(),
    ));
    let load = Instant::now();
    for method in [
        "project.list",
        "workspace.list",
        "agent.list",
        "approval.list",
        "vault.asks",
        "run.list",
        "subscription.list",
    ] {
        let (_, took) = timed(&user, method, json!({}));
        steps.push((method.to_owned(), took));
    }
    let (_, took) = timed(&user, "notifications.list", json!({"limit": 1000}));
    steps.push(("notifications.list".to_owned(), took));
    let (mut before, mut pages, mut trees) = (Value::Null, 0, Duration::ZERO);
    loop {
        let (page, took) = timed(&user, "agent.trees", json!({"before": before}));
        (pages, trees) = (pages + 1, trees + took);
        before = page["trees"]
            .as_array()
            .and_then(|trees| trees.last())
            .map_or(Value::Null, |tree| tree["status"]["agent"]["id"].clone());
        if page["more"] != true || before.is_null() {
            break;
        }
    }
    steps.push((format!("agent.trees, {pages} pages"), trees));
    let (agents, _) = timed(&user, "agent.list", json!({}));
    let roots: Vec<String> = agents["agents"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|agent| agent["parent"].is_null())
        .map(|agent| agent["id"].as_str().unwrap().to_owned())
        .collect();
    // As the window asks for a root's brief: after the last event it saw, no page of events.
    let (watched, _) = timed(&user, "events.watch", json!({}));
    let now = watched["after"].as_u64().unwrap();
    let mut shown = Duration::ZERO;
    for root in &roots {
        shown += timed(&user, "agent.show", json!({"agent": root, "after": now})).1;
    }
    steps.push((
        format!("agent.show of each of {} roots", roots.len()),
        shown,
    ));
    steps.push(("the window's first load".to_owned(), load.elapsed()));
    (user, steps)
}

fn table(steps: &[(String, Duration)]) -> String {
    let mut out = String::from("| step | ms |\n|---|---:|\n");
    for (step, took) in steps {
        out.push_str(&format!(
            "| {step} | {:.0} |\n",
            took.as_secs_f64() * 1000.0
        ));
    }
    out
}

/// The maintainer's size, measured: run on demand (`cargo test -p flottille --test group_daemon
/// large_store::the_daemon_s_start_and_the_window_s_first_load_on_a_large_store -- --ignored
/// --nocapture`), it writes the table the pull request gives.
#[test]
#[ignore = "builds a 2 M-event store: a measure, run on demand"]
fn the_daemon_s_start_and_the_window_s_first_load_on_a_large_store() {
    let (_user, steps) = start_and_load(&LARGE);
    println!("{}", table(&steps));
}

/// On a store of 200,000 events the daemon answers within 10 seconds of its first start, its
/// migrations included, within 5 seconds of a later one, and the window's first load takes less
/// than 5 seconds. A guard against a start or a load that walks the log; the reads themselves are
/// held by the store's own tests.
#[test]
fn the_daemon_starts_and_the_window_loads_quickly_on_a_large_store() {
    let (_user, steps) = start_and_load(&SMALL);
    println!("{}", table(&steps));
    let took = |name: &str| steps.iter().find(|(step, _)| step == name).unwrap().1;
    assert!(
        took("the daemon's start, until it answers") < Duration::from_secs(10),
        "{}",
        table(&steps)
    );
    assert!(
        took("the daemon's start again, migrated") < Duration::from_secs(5),
        "{}",
        table(&steps)
    );
    assert!(
        took("the window's first load") < Duration::from_secs(5),
        "{}",
        table(&steps)
    );
}

/// A daemon whose migrations take longer than a command waits for a daemon to start (#1677): the
/// command that started it waits for it, says once that the store is being updated, and answers.
#[test]
fn a_command_waits_for_a_daemon_that_migrates_a_large_store() {
    let slow = tempfile::tempdir().unwrap();
    let slow = slow.path().join("slow");
    std::fs::write(&slow, "").unwrap();
    let user =
        common::User::new().with_env("FLOTTILLE_TEST_SLOW_MIGRATION_FILE", slow.to_str().unwrap());
    let state = user.path("state/flottille");
    std::fs::DirBuilder::new()
        .mode(0o700)
        .recursive(true)
        .create(&state)
        .unwrap();
    // A store of before #1659, small: the daemon plays a migration of a large one.
    generated::write(
        &state.join("flottille.db"),
        &Sizes {
            events: 2_000,
            agents: 20,
            runs: 20,
            deliveries: 20,
            workspaces: 20,
            idle: 0,
            ..SMALL
        },
    );

    let began = Instant::now();
    let output = user.run(&["status", "--json"]);
    let said = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "the command gave up: {said}");
    assert!(
        began.elapsed() > Duration::from_secs(10),
        "the migration was not slow: {:?}",
        began.elapsed()
    );
    assert_eq!(said.matches("Updating the store…").count(), 1, "{said}");
    let status: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert!(status.is_object(), "{status}");
}

/// `status --json` with a mark of the daemon updating its store already in the runtime folder,
/// naming `pid`: its output, or `None` when it had not ended within 20 seconds.
fn status_beside_a_mark(pid: u32) -> Option<std::process::Output> {
    let user = common::User::new();
    let runtime = user.path("runtime/flottille");
    std::fs::DirBuilder::new()
        .mode(0o700)
        .recursive(true)
        .create(&runtime)
        .unwrap();
    std::fs::write(runtime.join("daemon.updating"), format!("{pid}\n")).unwrap();
    let mut command = user
        .command(&["status", "--json"])
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(20);
    let ended = loop {
        if command.try_wait().unwrap().is_some() {
            break true;
        }
        if Instant::now() > deadline {
            let _ = command.kill();
            break false;
        }
        std::thread::sleep(Duration::from_millis(50));
    };
    let output = command.wait_with_output().unwrap();
    // Gone before the user's folder stops its daemon, which a command that waits would not.
    let _ = std::fs::remove_file(runtime.join("daemon.updating"));
    ended.then_some(output)
}

/// A mark a daemon killed while it migrated left, whose pid was taken since by a process that is
/// no daemon (#1677): a command does not wait for it, it starts the daemon and answers.
#[test]
fn a_stale_mark_with_a_live_foreign_pid_does_not_make_a_command_wait() {
    let mut foreign = std::process::Command::new("sleep")
        .arg("60")
        .spawn()
        .unwrap();
    let output = status_beside_a_mark(foreign.id());
    let _ = foreign.kill();
    let _ = foreign.wait();
    let output = output.expect("the command waited for a daemon that is not there");
    let said = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "{said}");
    assert!(!said.contains("Updating the store…"), "{said}");
}

/// A mark whose daemon is gone is ignored: the command starts the daemon and answers.
#[test]
fn a_mark_whose_daemon_is_gone_is_ignored() {
    let mut gone = std::process::Command::new("true").spawn().unwrap();
    let pid = gone.id();
    gone.wait().unwrap();
    let output = status_beside_a_mark(pid).expect("the command waited for a daemon that is gone");
    let said = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "{said}");
    assert!(!said.contains("Updating the store…"), "{said}");
}

/// The `run.list` requests the daemon recorded, in order: each line of its timings file.
fn run_lists(user: &common::User) -> Vec<Value> {
    std::fs::read_to_string(user.path("state/flottille/timings.jsonl"))
        .unwrap_or_default()
        .lines()
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .filter(|line| line["kind"] == "request" && line["method"] == "run.list")
        .collect()
}

/// `run.list` on a store of 1,000 ended agents (#1743): each of its forms makes a bounded number
/// of store accesses, never one or more per agent or per run listed.
#[test]
fn run_list_makes_a_bounded_number_of_store_calls_with_1000_ended_agents() {
    let user = common::User::new();
    let state = user.path("state/flottille");
    std::fs::DirBuilder::new()
        .mode(0o700)
        .recursive(true)
        .create(&state)
        .unwrap();
    generated::write(
        &state.join("flottille.db"),
        &Sizes {
            events: 2_000,
            agents: 1_000,
            runs: 2_000,
            deliveries: 0,
            workspaces: 20,
            idle: 0,
            ..SMALL
        },
    );
    user.status();
    user.call("developer.set", json!({"timings": true}))
        .unwrap();
    let asked = [
        json!({}),
        json!({"ended": true}),
        json!({"project": "app", "ended": true}),
        json!({"tree": generated::agent_id(5), "ended": true}),
    ];
    let mut listed = Vec::new();
    for params in &asked {
        let (answer, took) = timed(&user, "run.list", params.clone());
        listed.push((params, answer["commands"].as_array().unwrap().len(), took));
    }
    // The ended runs of the whole daemon and of the project are listed, the last 30.
    assert_eq!(listed[1].1, 30, "{listed:?}");
    assert_eq!(listed[2].1, 30, "{listed:?}");

    let deadline = Instant::now() + Duration::from_secs(20);
    while run_lists(&user).len() < asked.len() {
        assert!(Instant::now() < deadline, "the timings of run.list");
        std::thread::sleep(Duration::from_millis(50));
    }
    let lines = run_lists(&user);
    for ((params, count, took), line) in listed.iter().zip(&lines) {
        println!(
            "run.list {params}: {count} commands, {} store accesses, {} ms in the store, {:.0} ms",
            line["store_accesses"],
            line["store_ms"],
            took.as_secs_f64() * 1000.0
        );
    }
    for (params, line) in asked.iter().zip(&lines) {
        assert!(
            line["store_accesses"].as_u64().unwrap() <= 6,
            "run.list {params}: {line}"
        );
    }
}

/// The requests of `method` the daemon recorded, in order: each line of its timings file.
fn requests_of(user: &common::User, method: &str) -> Vec<Value> {
    std::fs::read_to_string(user.path("state/flottille/timings.jsonl"))
        .unwrap_or_default()
        .lines()
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .filter(|line| line["kind"] == "request" && line["method"] == method)
        .collect()
}

/// A daemon on a store of 1,000 ended agents, timings recorded.
fn with_1000_ended_agents() -> common::User {
    let user = common::User::new();
    let state = user.path("state/flottille");
    std::fs::DirBuilder::new()
        .mode(0o700)
        .recursive(true)
        .create(&state)
        .unwrap();
    generated::write(
        &state.join("flottille.db"),
        &Sizes {
            events: 2_000,
            agents: 1_000,
            runs: 200,
            deliveries: 0,
            workspaces: 20,
            idle: 0,
            ..SMALL
        },
    );
    user.status();
    user.call("developer.set", json!({"timings": true}))
        .unwrap();
    user
}

/// The store accesses of each of the `count` requests of `method` the daemon served, printed
/// with what was asked.
fn store_accesses(
    user: &common::User,
    method: &str,
    asked: &[Value],
    took: &[Duration],
) -> Vec<u64> {
    let deadline = Instant::now() + Duration::from_secs(20);
    while requests_of(user, method).len() < asked.len() {
        assert!(Instant::now() < deadline, "the timings of {method}");
        std::thread::sleep(Duration::from_millis(50));
    }
    let lines = requests_of(user, method);
    for ((params, took), line) in asked.iter().zip(took).zip(&lines) {
        println!(
            "{method} {params}: {} store accesses, {} ms in the store, {:.0} ms",
            line["store_accesses"],
            line["store_ms"],
            took.as_secs_f64() * 1000.0
        );
    }
    lines
        .iter()
        .map(|line| line["store_accesses"].as_u64().unwrap())
        .collect()
}

/// `agent.list` on a store of 1,000 ended agents (#1744): the live trees, as the window asks for
/// them, are listed in a bounded number of store accesses, the ended sessions that ended last
/// with them when asked for; never one or more per agent the store holds.
#[test]
fn agent_list_makes_a_bounded_number_of_store_calls_with_1000_ended_agents() {
    let user = with_1000_ended_agents();
    let asked = [
        json!({"live": true}),
        json!({"live": true, "project": "app"}),
        json!({"live": true, "ended": 30}),
        json!({}),
    ];
    let mut listed = Vec::new();
    let mut took = Vec::new();
    for params in &asked {
        let (answer, spent) = timed(&user, "agent.list", params.clone());
        listed.push(answer["agents"].as_array().unwrap().len());
        took.push(spent);
    }
    // No tree is live: the ended sessions alone, the 30 that ended last when asked, every agent
    // when nothing is asked, as before.
    assert_eq!(listed, [0, 0, 30, 1_000]);
    for (params, accesses) in asked
        .iter()
        .zip(store_accesses(&user, "agent.list", &asked, &took))
    {
        assert!(
            accesses <= 6,
            "agent.list {params}: {accesses} store accesses"
        );
    }
}
