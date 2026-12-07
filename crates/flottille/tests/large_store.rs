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
    // A command waits 10 seconds for a daemon to answer; the daemon migrating a large store goes
    // on after it gives up, and a later one finds it.
    while !user.run(&["status", "--json"]).status.success() {
        assert!(
            began.elapsed() < Duration::from_secs(300),
            "the daemon never answered"
        );
    }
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
