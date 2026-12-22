//! The scenarios of the daemon's skeleton, against the real binary, with temporary XDG folders.

use crate::common;

use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
use std::os::unix::process::CommandExt;
use std::path::PathBuf;
use std::time::Duration;

use common::{User, mode};
use serde_json::json;

#[test]
fn the_first_command_starts_a_daemon() {
    let user = User::new();
    assert!(!user.path("runtime/flottille/daemon.sock").exists());

    user.status();

    assert!(user.path("runtime/flottille/daemon.sock").exists());
    assert!(user.path("state/flottille/flottille.db").exists());
}

#[test]
fn the_folders_are_created_for_the_user_only() {
    let user = User::new();
    user.status();

    assert_eq!(mode(user.path("runtime/flottille")), 0o700);
    assert_eq!(mode(user.path("state/flottille")), 0o700);
}

#[test]
fn a_folder_open_to_others_is_refused() {
    let user = User::new();
    std::fs::DirBuilder::new()
        .mode(0o755)
        .create(user.path("runtime/flottille"))
        .unwrap();
    std::fs::set_permissions(
        user.path("runtime/flottille"),
        PermissionsExt::from_mode(0o755),
    )
    .unwrap();

    let output = user.run(&["daemon"]);

    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("other users"),
        "unexpected refusal: {stderr}"
    );
}

#[test]
fn a_second_daemon_refuses_to_start() {
    let user = User::new();
    let pid = user.status()["pid"].as_u64().unwrap();

    let output = user.run(&["daemon"]);

    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("already running"),
        "unexpected refusal: {stderr}"
    );
    assert!(
        stderr.contains(&pid.to_string()),
        "the refusal names the running daemon: {stderr}"
    );
    assert_eq!(
        user.status()["pid"].as_u64().unwrap(),
        pid,
        "the first daemon still answers"
    );
}

#[test]
fn status_json_answers() {
    let user = User::new();

    let status = user.status();

    assert_eq!(
        status["version"].as_str().unwrap(),
        version_of_the_binary(&user)
    );
    assert!(status["uptime_s"].is_u64());
    assert!(status["pid"].is_u64());
    assert_eq!(status["agents"]["running"], 0);
    assert_eq!(status["agents"]["waiting_for_user"], 0);
    assert_eq!(status["agents"]["failed"], 0);
}

#[test]
fn status_without_json_is_read_by_a_person() {
    let user = User::new();

    let output = user.run(&["status"]);

    assert!(output.status.success());
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        stdout.contains("0 running, 0 waiting for you, 0 failed"),
        "unexpected status: {stdout}"
    );
}

#[test]
fn version_prints_the_full_version() {
    let user = User::new();

    let version = version_of_the_binary(&user);

    assert!(
        version.starts_with(env!("CARGO_PKG_VERSION")),
        "unexpected version: {version}"
    );
}

fn version_of_the_binary(user: &User) -> String {
    let output = user.run(&["--version"]);
    assert!(output.status.success());
    let stdout = String::from_utf8(output.stdout).unwrap();
    stdout.trim().strip_prefix("flottille ").unwrap().to_owned()
}

#[test]
fn watch_prints_an_event_emitted_by_a_request_and_resumes_after_it() {
    let user = User::new();
    let watch = user.watch(&["--after", "0"]);
    let started = watch.next_event();
    assert_eq!(started["name"], "daemon.started");
    let started_seq = started["seq"].as_u64().unwrap();

    // `daemon stop` is a request; the daemon tells it before it goes.
    assert!(user.run(&["daemon", "stop"]).status.success());
    let stopping = watch.next_event();
    assert_eq!(stopping["name"], "daemon.stopping");
    assert_eq!(stopping["data"]["reason"], "request");
    assert!(stopping["seq"].as_u64().unwrap() > started_seq);
    drop(watch);

    // Resuming after the first event gives what came after it, from the store, then what is new.
    let resumed = user.watch(&["--after", &started_seq.to_string()]);
    assert_eq!(resumed.next_event(), stopping);
    let restarted = resumed.next_event();
    assert_eq!(restarted["name"], "daemon.started");
    assert!(restarted["seq"].as_u64().unwrap() > stopping["seq"].as_u64().unwrap());
}

#[test]
fn watch_without_after_prints_only_what_is_new() {
    let user = User::new();
    user.status();
    let watch = user.watch(&[]);
    // The subscription is answered before anything is printed; give it a moment to be in place.
    std::thread::sleep(Duration::from_secs(1));

    assert!(user.run(&["daemon", "stop"]).status.success());

    assert_eq!(watch.next_event()["name"], "daemon.stopping");
}

#[test]
fn a_stopped_daemon_is_restarted_by_the_next_command() {
    let user = User::new();
    let first = user.status()["pid"].as_u64().unwrap();

    let stop = user.run(&["daemon", "stop"]);
    assert!(stop.status.success());
    assert!(!user.path("runtime/flottille/daemon.sock").exists());

    let second = user.status()["pid"].as_u64().unwrap();
    assert_ne!(first, second);
}

#[test]
fn a_daemon_started_while_the_stop_waits_does_not_make_the_stop_fail() {
    let user = User::new();
    let first = user.status()["pid"].as_u64().unwrap();
    let asked = std::time::Instant::now();
    let stop = user
        .command(&["daemon", "stop"])
        .stderr(std::process::Stdio::piped())
        .spawn()
        .unwrap();

    // Another client (the window reconnecting) starts a daemon as soon as the stopped one lets go
    // of the lock: this test stands for it, taking the lock and writing a pid of its own.
    let lock = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(user.path("runtime/flottille/daemon.lock"))
        .unwrap();
    while lock.try_lock().is_err() {
        assert!(
            asked.elapsed() < Duration::from_secs(10),
            "the daemon never stopped"
        );
        std::thread::yield_now();
    }
    lock.set_len(0).unwrap();
    std::io::Write::write_all(&mut &lock, format!("{}\n", std::process::id()).as_bytes()).unwrap();

    let stopped = stop.wait_with_output().unwrap();
    assert!(
        stopped.status.success(),
        "daemon stop failed after {:?}: {}",
        asked.elapsed(),
        String::from_utf8_lossy(&stopped.stderr)
    );
    // The lock is let go of as the daemon exits, before its process is gone and reaped.
    within(10, "the first daemon exits", || !alive(first));
}

#[test]
fn stopping_when_no_daemon_runs_starts_none() {
    let user = User::new();

    let output = user.run(&["daemon", "stop"]);

    assert!(output.status.success());
    assert!(!user.path("runtime/flottille/daemon.sock").exists());
}

fn alive(pid: u64) -> bool {
    std::path::Path::new(&format!("/proc/{pid}")).exists()
}

/// Waits up to `seconds` for `done`, polling.
fn within(seconds: u64, what: &str, done: impl Fn() -> bool) {
    let deadline = std::time::Instant::now() + Duration::from_secs(seconds);
    while !done() {
        assert!(
            std::time::Instant::now() < deadline,
            "not within {seconds} s: {what}"
        );
        std::thread::sleep(Duration::from_millis(50));
    }
}

#[test]
fn a_dropped_user_leaves_no_daemon_and_no_folder_whatever_client_it_handed_out() {
    let user = User::new();
    let folder = user.path("");
    let pid = user.status()["pid"].as_u64().unwrap();
    // A client the test still holds after the user, as the window's link is.
    let connect = user.connector();
    connect().unwrap();

    drop(user);

    assert!(
        connect().is_err(),
        "a client of a dropped user started a daemon again"
    );
    // A daemon started again would have made its folders again.
    assert!(!folder.exists(), "the folder came back");
    within(10, "the daemon exits", || !alive(pid));
}

#[test]
fn a_daemon_whose_runtime_folder_was_removed_exits() {
    let user = User::new();
    let pid = user.status()["pid"].as_u64().unwrap();

    std::fs::remove_dir_all(user.path("runtime")).unwrap();

    within(10, "the daemon exits", || !alive(pid));
}

#[test]
fn a_daemon_whose_socket_leads_to_another_daemon_exits_and_leaves_that_one_alone() {
    let user = User::new();
    let first = user.status()["pid"].as_u64().unwrap();

    // The runtime folder is replaced under it, and a second daemon takes its place.
    std::fs::remove_dir_all(user.path("runtime")).unwrap();
    std::fs::DirBuilder::new()
        .mode(0o700)
        .create(user.path("runtime"))
        .unwrap();
    let second = user.status()["pid"].as_u64().unwrap();
    assert_ne!(first, second);

    within(10, "the first daemon exits", || !alive(first));
    assert!(alive(second));
    assert_eq!(user.status()["pid"].as_u64().unwrap(), second);
}

/// The permission bits of `path`, the sticky bit included.
fn bits(path: PathBuf) -> u32 {
    std::fs::metadata(path).unwrap().permissions().mode() & 0o7777
}

#[test]
fn the_socket_and_the_lock_are_sticky_so_a_cleanup_of_the_runtime_folder_keeps_them() {
    let user = User::new();
    user.status();

    assert_eq!(bits(user.path("runtime/flottille/daemon.sock")), 0o1600);
    assert_eq!(bits(user.path("runtime/flottille/daemon.lock")), 0o1600);
}

#[test]
fn a_daemon_whose_socket_is_removed_records_why_and_stops_its_agents() {
    let user = User::with_fake_agent();
    user.fake_script(json!({"turns": [{"when": "hello", "do": [{"say": "Hello"}]}]}));
    let folder = user.path("work/app");
    user.git_init(&folder);
    std::fs::write(folder.join("README.md"), "app\n").unwrap();
    user.git(&folder, &["add", "."]);
    user.git(&folder, &["commit", "--quiet", "-m", "start"]);
    user.call("project.add", json!({"folder": folder, "name": "app"}))
        .unwrap();
    let started = user
        .call("agent.run", json!({"project": "app", "message": "hello"}))
        .unwrap();
    let id = started["agent"]["id"].as_str().unwrap().to_owned();
    // From the run's own event, so that a turn ended already is not missed. Idle after it, the
    // agent's process stays, waiting for the next message.
    let watch = user.watch(&["--after", &started["after"].to_string()]);
    watch.until(|e| e["name"] == "agent.turn_ended" && e["data"]["agent"] == id.as_str());
    let daemon = user.status()["pid"].as_u64().unwrap();
    let agent = user
        .received()
        .iter()
        .find_map(|e| e["pid"].as_u64())
        .expect("the fake agent recorded its pid");
    assert!(alive(agent));

    std::fs::remove_file(user.path("runtime/flottille/daemon.sock")).unwrap();

    let stopping = watch.until(|e| e["name"] == "daemon.stopping");
    assert_eq!(stopping.last().unwrap()["data"]["reason"], "socket");
    within(20, "the daemon and its agent are gone", || {
        !alive(daemon) && !alive(agent)
    });
}

/// A project `app`, one git repository with one commit.
fn app(user: &User) {
    let folder = user.path("work/app");
    user.git_init(&folder);
    std::fs::write(folder.join("README.md"), "app\n").unwrap();
    user.git(&folder, &["add", "."]);
    user.git(&folder, &["commit", "--quiet", "-m", "start"]);
    user.call("project.add", json!({"folder": folder, "name": "app"}))
        .unwrap();
}

/// The pids of the fake agent's processes, in the order they started.
fn fake_starts(user: &User) -> Vec<u64> {
    user.received()
        .iter()
        .filter(|e| e["started"] == true)
        .filter_map(|e| e["pid"].as_u64())
        .collect()
}

/// An agent that never answers its session's opening: its daemon's task never sees the order to
/// stop, so the daemon stopping waits the whole grace for it, then kills what is left.
fn held_agent(user: &User) -> (String, u64) {
    user.fake_script(json!({"stall": true}));
    let held = user
        .call("agent.run", json!({"project": "app", "message": "hello"}))
        .unwrap()["agent"]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    within(10, "the held agent's process starts", || {
        !fake_starts(user).is_empty()
    });
    // The agents started from now on answer.
    user.fake_script(json!({"turns": [{"when": "hello", "do": [{"say": "Hello"}]}]}));
    (held, fake_starts(user)[0])
}

fn agent_events(user: &User, agent: &str) -> Vec<serde_json::Value> {
    user.call("agent.show", json!({"agent": agent})).unwrap()["events"]
        .as_array()
        .unwrap()
        .clone()
}

#[test]
fn a_daemon_stopping_on_socket_while_a_second_starts_kills_none_of_its_agents_and_keeps_its_states()
{
    let user = User::with_fake_agent();
    app(&user);
    let first = user.status()["pid"].as_u64().unwrap();
    let (held, held_pid) = held_agent(&user);

    // The runtime folder is replaced (a logout), and a client starts a second daemon at once, on
    // the same store, while the first stops on its lost socket.
    std::fs::remove_dir_all(user.path("runtime")).unwrap();
    std::fs::DirBuilder::new()
        .mode(0o700)
        .create(user.path("runtime"))
        .unwrap();
    let second = user.status()["pid"].as_u64().unwrap();
    assert_ne!(first, second);
    let started = user
        .call("agent.run", json!({"project": "app", "message": "hello"}))
        .unwrap();
    let fresh = started["agent"]["id"].as_str().unwrap().to_owned();
    let watch = user.watch(&["--after", &started["after"].to_string()]);
    watch.until(|e| e["name"] == "agent.turn_ended" && e["data"]["agent"] == fresh.as_str());

    within(20, "the first daemon exits", || !alive(first));
    let seconds: Vec<u64> = fake_starts(&user)
        .into_iter()
        .filter(|pid| *pid != held_pid)
        .collect();
    assert!(!seconds.is_empty());
    for pid in seconds {
        assert!(
            alive(pid),
            "the second daemon's agent process {pid} was killed"
        );
    }
    assert_eq!(user.status()["pid"].as_u64().unwrap(), second);
    // The held agent was settled by the second daemon alone: the first one, stopping, wrote
    // nothing over it.
    let events = agent_events(&user, &held);
    let names: Vec<&str> = events.iter().filter_map(|e| e["name"].as_str()).collect();
    assert!(
        events
            .iter()
            .any(|e| e["name"] == "agent.released" && e["data"]["reason"] == "restart"),
        "{names:?}"
    );
    assert!(
        !names.contains(&"agent.died") && !names.contains(&"agent.failed"),
        "{names:?}"
    );
    for agent in [&held, &fresh] {
        let state =
            user.call("agent.show", json!({"agent": agent})).unwrap()["agent"]["state"].clone();
        assert_ne!(state, "failed", "agent {agent}");
    }
}

/// When the process started, in clock ticks after boot (`/proc/<pid>/stat`, field 22).
fn start_time(pid: u32) -> u64 {
    let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).unwrap();
    let rest = stat.rsplit_once(')').unwrap().1;
    rest.split_whitespace().nth(19).unwrap().parse().unwrap()
}

/// This machine's boot, as the daemon records it with each agent process.
fn this_boot() -> String {
    std::fs::read_to_string("/proc/sys/kernel/random/boot_id")
        .unwrap()
        .trim()
        .to_owned()
}

#[test]
fn a_daemon_stopping_kills_only_the_processes_it_started_never_another_s_of_the_table() {
    let user = User::with_fake_agent();
    app(&user);
    let daemon = user.status()["pid"].as_u64().unwrap();
    let (held, held_pid) = held_agent(&user);
    // A process the table says is an agent's, which this daemon did not start.
    let mut other = std::process::Command::new("sleep")
        .arg("60")
        .process_group(0)
        .spawn()
        .unwrap();
    // Written with the daemon running, on purpose: the row is the process of another daemon,
    // which the daemon under test must find in its table and leave alone.
    flottille_core::store::Store::open(&user.path("state/flottille/flottille.db"))
        .unwrap()
        .add_process(other.id(), start_time(other.id()), &held, &this_boot())
        .unwrap();

    user.run(&["daemon", "stop"]);

    within(20, "the daemon and its held agent are gone", || {
        !alive(daemon) && !alive(held_pid)
    });
    let survived = alive(other.id().into()) && other.try_wait().unwrap().is_none();
    let _ = other.kill();
    let _ = other.wait();
    assert!(survived, "the daemon killed a process it did not start");
}

/// Asks the daemon to hold its store's lock for `ms` on its runtime's thread, as a deadlock
/// would (`test.hold`), without waiting for the answer: the connection is kept open.
fn hold(user: &User, ms: u64) -> std::os::unix::net::UnixStream {
    ask(user, "test.hold", ms)
}

/// Sends `method` with `{"ms": ms}` without waiting for its answer.
fn ask(user: &User, method: &str, ms: u64) -> std::os::unix::net::UnixStream {
    ask_with(user, method, json!({"ms": ms}))
}

/// Sends `method` with `params` without waiting for its answer.
fn ask_with(
    user: &User,
    method: &str,
    params: serde_json::Value,
) -> std::os::unix::net::UnixStream {
    let mut stream =
        std::os::unix::net::UnixStream::connect(user.path("runtime/flottille/daemon.sock"))
            .unwrap();
    let request = json!({"id": "hold", "method": method, "params": params});
    std::io::Write::write_all(&mut stream, format!("{request}\n").as_bytes()).unwrap();
    stream
}

/// Whether the process ended: no longer there, or a zombie its new parent has not waited for yet.
fn gone(pid: u64) -> bool {
    std::fs::read_to_string(format!("/proc/{pid}/stat")).map_or(true, |stat| {
        stat.rsplit_once(") ")
            .is_some_and(|(_, rest)| rest.starts_with('Z'))
    })
}

fn log_of(user: &User) -> String {
    std::fs::read_to_string(user.path("state/flottille/daemon.log")).unwrap_or_default()
}

#[test]
fn a_stuck_daemon_is_reported_by_its_watchdog() {
    let user = User::new()
        .with_env("FLOTTILLE_TEST_HOLD", "1")
        .with_env("FLOTTILLE_WATCHDOG_MS", "500");
    let pid = user.status()["pid"].as_u64().unwrap();

    let _held = hold(&user, 3000);

    within(10, "the watchdog says the daemon answers again", || {
        log_of(&user).contains("watchdog: the daemon answers again")
    });
    let log = log_of(&user);
    let said: Vec<&str> = log.lines().filter(|l| l.contains("watchdog:")).collect();
    let line = |start: &str| {
        said.iter()
            .find(|l| l.contains(start))
            .unwrap_or_else(|| panic!("no line {start:?} in {said:#?}"))
            .to_string()
    };
    line("watchdog: the daemon is stuck: the runtime's thread has not run for");
    // The lock, the line that took it, the thread that holds it, and since when.
    let held = line("watchdog: held: store at ");
    assert!(held.contains("src/daemon.rs:"), "{held}");
    assert!(held.contains("by the thread flottille-daemon"), "{held}");
    assert!(held.contains(", for "), "{held}");
    line(&format!("`sudo eu-stack -p {pid}`"));
    // Once for the whole time it was stuck.
    assert_eq!(
        said.iter()
            .filter(|l| l.contains("the daemon is stuck"))
            .count(),
        1,
        "{said:#?}"
    );
    assert!(user.status()["pid"].as_u64() == Some(pid));
}

#[test]
fn a_daemon_that_waits_for_a_lock_it_holds_is_ended_by_its_watchdog_and_starts_again() {
    let user = User::with_fake_agent()
        .with_env("FLOTTILLE_TEST_HOLD", "1")
        .with_env("FLOTTILLE_WATCHDOG_MS", "500");
    app(&user);
    let pid = user.status()["pid"].as_u64().unwrap();
    let (_, agent) = held_agent(&user);

    // Its runtime's thread takes again a lock it holds: it never answers again.
    let _stuck = ask(&user, "test.deadlock", 0);

    within(20, "the daemon is gone", || gone(pid));
    within(5, "its agent's process is gone", || gone(agent));
    let log = log_of(&user);
    assert!(log.contains("it waits for itself"), "{log}");
    assert!(
        log.contains("watchdog: a thread waits for a lock it holds: the daemon is ended"),
        "{log}"
    );
    // The next command starts a new daemon.
    let again = user.status()["pid"].as_u64().unwrap();
    assert_ne!(again, pid);
}

/// A file that never answers, as one of a disk or a network that hangs: a FIFO no one writes.
fn never_answers(file: &std::path::Path) {
    let made = std::process::Command::new("mkfifo").arg(file).status();
    assert!(made.unwrap().success());
}

/// The one line the daemon answers on `stream`.
fn answer_on(stream: &std::os::unix::net::UnixStream) -> serde_json::Value {
    stream
        .set_read_timeout(Some(Duration::from_secs(20)))
        .unwrap();
    let mut line = String::new();
    std::io::BufRead::read_line(&mut std::io::BufReader::new(stream), &mut line).unwrap();
    serde_json::from_str(&line).unwrap()
}

#[test]
fn a_handler_that_waits_for_a_file_leaves_the_others_answered() {
    let user = User::with_fake_agent().with_env("FLOTTILLE_TEST_SYSTEM_WAIT_MS", "4000");
    app(&user);
    let pid = user.status()["pid"].as_u64().unwrap();
    let about = user.path("config/flottille/about.toml");
    never_answers(&about);

    let held = ask_with(&user, "about.show", json!({}));
    std::thread::sleep(Duration::from_millis(300));

    let asked = std::time::Instant::now();
    assert_eq!(user.status()["pid"], pid);
    let listed = user.call("project.list", json!({})).unwrap();
    assert_eq!(listed["projects"][0]["name"], "app");
    assert!(
        asked.elapsed() < Duration::from_millis(3000),
        "the others waited {:?}",
        asked.elapsed()
    );
    // Its own client is told, after the time it is given.
    let answer = answer_on(&held);
    assert_eq!(answer["error"]["code"], "unavailable", "{answer}");
    let why = answer["error"]["message"].as_str().unwrap();
    assert!(why.contains("about.show did not answer within"), "{why}");
    let log = log_of(&user);
    assert!(!log.contains("the daemon is stuck"), "{log}");
    // The file answers: what waits for it ends, and the next request is answered.
    drop(std::fs::OpenOptions::new().write(true).open(&about));
    std::fs::remove_file(&about).unwrap();
    user.call("about.show", json!({})).unwrap();
}

/// A user whose folder `work/far` can be made to never answer (`goes_away`), as one of a network
/// that is gone: what reads it is told after `wait` ms.
fn user_with_a_far_folder(wait: u64) -> User {
    let user = User::with_fake_agent();
    let far = user.path("work/far");
    std::fs::create_dir_all(&far).unwrap();
    user.with_env("FLOTTILLE_TEST_HUNG_FOLDER", far.to_str().unwrap())
        .with_env("FLOTTILLE_TEST_SYSTEM_WAIT_MS", &wait.to_string())
}

fn goes_away(user: &User) {
    never_answers(&user.path("work/far/.hangs"));
}

/// The folder answers again: what waited for it goes on.
fn comes_back(user: &User) {
    let hangs = user.path("work/far/.hangs");
    drop(std::fs::OpenOptions::new().write(true).open(&hangs));
    std::fs::remove_file(&hangs).unwrap();
}

/// The projects are read on the runtime's thread too: a project's folder that never answers,
/// checked before its file is written, holds neither them nor the other changes.
#[test]
fn a_project_s_folder_that_never_answers_holds_no_other_project_nor_change() {
    let user = user_with_a_far_folder(4000);
    app(&user);
    user.status();
    goes_away(&user);

    let far = user.path("work/far/workspaces");
    let held = ask_with(
        &user,
        "workspaces_folder.set",
        json!({"project": "app", "own": far}),
    );
    std::thread::sleep(Duration::from_millis(300));

    let asked = std::time::Instant::now();
    let removal = user.call("project.removal", json!({"name": "app"}));
    assert!(removal.is_ok(), "{removal:?}");
    user.call("about.set", json!({"name": "Alix"})).unwrap();
    user.call(
        "task.add",
        json!({"project": "app", "name": "hello", "line": "echo hello"}),
    )
    .unwrap();
    assert!(
        asked.elapsed() < Duration::from_secs(3),
        "the others waited {:?}",
        asked.elapsed()
    );
    let answer = answer_on(&held);
    assert_eq!(answer["error"]["code"], "unavailable", "{answer}");
    comes_back(&user);
    // Nobody waits for it any more: it changes nothing.
    std::thread::sleep(Duration::from_millis(500));
    let file = std::fs::read_to_string(user.path("config/flottille/projects/app.toml")).unwrap();
    assert!(!file.contains("workspaces_root"), "{file}");
    assert!(file.contains("echo hello"), "{file}");
}

/// A project `far` in the folder that can go away, with a command of its `.claude` imported.
fn a_far_project(user: &User) {
    let far = user.path("work/far");
    user.git_init(&far);
    std::fs::create_dir_all(far.join(".claude/commands")).unwrap();
    std::fs::write(
        far.join(".claude/commands/greet.md"),
        "---\ndescription: Greet\n---\nSay hello.\n",
    )
    .unwrap();
    user.git(&far, &["add", "."]);
    user.git(&far, &["commit", "--quiet", "-m", "start"]);
    user.call("project.add", json!({"folder": far, "name": "far"}))
        .unwrap();
    user.call("command.import", json!({"project": "far"}))
        .unwrap();
}

/// `method`, held by the far project's folder, lets another change go on; its own answer.
fn held_by_the_far_project(
    user: &User,
    method: &str,
    params: serde_json::Value,
) -> serde_json::Value {
    goes_away(user);
    let held = ask_with(user, method, params);
    std::thread::sleep(Duration::from_millis(300));
    let asked = std::time::Instant::now();
    user.call("about.set", json!({"name": "Alix"})).unwrap();
    assert!(
        asked.elapsed() < Duration::from_secs(3),
        "{method} holds the other changes: {:?}",
        asked.elapsed()
    );
    let answer = answer_on(&held);
    assert_eq!(answer["error"]["code"], "unavailable", "{answer}");
    comes_back(user);
    std::thread::sleep(Duration::from_millis(500));
    answer
}

#[test]
fn the_folder_for_other_machines_projects_waits_for_a_project_s_folder_and_holds_no_change() {
    let user = user_with_a_far_folder(4000);
    a_far_project(&user);

    let folder = json!({"folder": user.path("work/others")});
    held_by_the_far_project(&user, "travelled_folder.set", folder);

    // Its client was told: nothing is written afterwards.
    assert!(!user.path("config/flottille/travelled.toml").exists());
}

#[test]
fn an_imported_command_edited_waits_for_its_file_and_holds_no_change() {
    let user = user_with_a_far_folder(4000);
    a_far_project(&user);

    let edit = json!({"project": "far", "name": "greet", "description": "Greet twice"});
    let answer = held_by_the_far_project(&user, "command.edit", edit);

    // The file was written before its instructions were read: the answer never says otherwise.
    let why = answer["error"]["message"].as_str().unwrap();
    assert!(why.contains("may have been done"), "{why}");
    let file = std::fs::read_to_string(user.path("config/flottille/projects/far.toml")).unwrap();
    assert!(file.contains("Greet twice"), "{file}");
}

#[test]
fn a_folder_picker_that_waits_for_a_folder_holds_no_change() {
    let user = user_with_a_far_folder(4000);
    user.status();
    goes_away(&user);

    let far = user.path("work/far");
    let _picking = ask_with(&user, "project.folders", json!({"path": far}));
    std::thread::sleep(Duration::from_millis(300));

    let asked = std::time::Instant::now();
    user.call("about.set", json!({"name": "Alix"})).unwrap();
    assert!(
        asked.elapsed() < Duration::from_secs(3),
        "the change waited {:?}",
        asked.elapsed()
    );
    comes_back(&user);
}

#[test]
fn a_change_that_never_got_its_turn_says_which_one_holds_it() {
    let user = User::new().with_env("FLOTTILLE_TEST_SYSTEM_WAIT_MS", "1500");
    user.status();
    let about = user.path("config/flottille/about.toml");
    never_answers(&about);
    let held = ask_with(&user, "about.set", json!({"name": "Alix"}));
    std::thread::sleep(Duration::from_millis(300));

    let refused = ask_with(&user, "appearance.set", json!({"theme": "flottille"}));

    let answer = answer_on(&refused);
    assert_eq!(answer["error"]["code"], "unavailable", "{answer}");
    let why = answer["error"]["message"].as_str().unwrap();
    assert!(
        why.contains("appearance.set did not get its turn")
            && why.contains("about.set is still being done")
            && why.contains("Nothing was changed"),
        "{why}"
    );
    assert!(log_of(&user).contains("about.set is still being done"));
    assert!(!user.path("config/flottille/appearance.toml").exists());
    answer_on(&held);
    drop(std::fs::OpenOptions::new().write(true).open(&about));
}

/// The user asked again meanwhile: the first one, when it can go on, does not undo the second.
#[test]
fn a_change_whose_client_was_told_it_did_not_answer_does_nothing_afterwards() {
    let user = user_with_a_far_folder(1500);
    let far = user.path("work/far");
    for repository in ["api", "web"] {
        let folder = far.join(repository);
        user.git_init(&folder);
        std::fs::write(folder.join("README.md"), "far\n").unwrap();
        user.git(&folder, &["add", "."]);
        user.git(&folder, &["commit", "--quiet", "-m", "start"]);
    }
    user.call("project.add", json!({"folder": far, "name": "far"}))
        .unwrap();
    let web = json!({"name": "far", "path": "web"});
    user.call("project.remove_repository", web.clone()).unwrap();
    let file = user.path("config/flottille/projects/far.toml");
    let before = std::fs::read_to_string(&file).unwrap();
    goes_away(&user);

    let failed = user.call("project.add_repository", web).unwrap_err();

    assert!(
        format!("{failed:?}").contains("did not answer"),
        "{failed:?}"
    );
    comes_back(&user);
    std::thread::sleep(Duration::from_secs(1));
    assert_eq!(std::fs::read_to_string(&file).unwrap(), before);
}

#[test]
fn a_project_added_while_others_are_listed_is_said_once() {
    let user = User::new();
    user.status();
    let folder = user.path("work/app");
    user.git_init(&folder);
    let watch = user.watch(&["--after", "0"]);
    let done = std::sync::atomic::AtomicBool::new(false);
    std::thread::scope(|scope| {
        for _ in 0..4 {
            scope.spawn(|| {
                while !done.load(std::sync::atomic::Ordering::SeqCst) {
                    user.call("project.list", json!({})).unwrap();
                }
            });
        }
        for n in 0..10 {
            let name = format!("app{n}");
            user.call("project.add", json!({"folder": folder, "name": name}))
                .unwrap();
            user.call("project.remove", json!({"name": name})).unwrap();
        }
        done.store(true, std::sync::atomic::Ordering::SeqCst);
    });
    let mut added: Vec<String> = watch
        .within(Duration::from_secs(2))
        .iter()
        .filter(|event| event["name"] == "project.added")
        .map(|event| event["data"]["name"].as_str().unwrap().to_owned())
        .collect();
    let said = added.len();
    added.sort();
    added.dedup();
    assert_eq!((said, added.len()), (10, 10), "{added:?}");
}

#[test]
fn daemon_status_answers_while_the_system_does_not() {
    let user = User::new();
    let file = user.path("held");
    let user = user
        .with_env("FLOTTILLE_TEST_SANDBOX_FILE", file.to_str().unwrap())
        .with_env("FLOTTILLE_TEST_SYSTEM_WAIT_MS", "1000");
    let before = user.status();
    never_answers(&file);

    let status = user.status();

    assert_eq!(status["pid"], before["pid"]);
    // The last state known, which says it is.
    assert_eq!(
        status["sandbox"]["landlock_abi"],
        before["sandbox"]["landlock_abi"]
    );
    let warnings = status["sandbox"]["warnings"].to_string();
    assert!(warnings.contains("could not be read"), "{warnings}");
    drop(std::fs::OpenOptions::new().write(true).open(&file));
}

#[test]
fn a_daemon_whose_runtime_is_frozen_names_what_it_served_then_ends_and_starts_again() {
    let user = User::with_fake_agent()
        .with_env("FLOTTILLE_TEST_HOLD", "1")
        .with_env("FLOTTILLE_WATCHDOG_MS", "500")
        .with_env("FLOTTILLE_TEST_FROZEN_MS", "3000");
    app(&user);
    let pid = user.status()["pid"].as_u64().unwrap();
    let (_, agent) = held_agent(&user);

    let _held = hold(&user, 600_000);

    within(20, "the daemon is gone", || gone(pid));
    within(5, "its agent's process is gone", || gone(agent));
    let log = log_of(&user);
    let stuck = log
        .lines()
        .find(|line| line.contains("watchdog: the daemon is stuck"))
        .unwrap_or_else(|| panic!("{log}"));
    // The method, its client, since when.
    assert!(
        stuck.contains(&format!(
            "it serves test.hold of cli (pid {}) since ",
            std::process::id()
        )),
        "{stuck}"
    );
    if cfg!(target_os = "linux") {
        assert!(
            log.contains("watchdog: the runtime's thread waits in the kernel at")
                || log.contains("watchdog: the runtime's thread is in the system call"),
            "{log}"
        );
    }
    assert!(
        log.contains("the runtime's thread did not run for 3.0 s: the daemon is ended"),
        "{log}"
    );
    let again = user.status()["pid"].as_u64().unwrap();
    assert_ne!(again, pid);
}

#[test]
fn a_request_that_waits_on_outside_work_is_not_said_stuck() {
    let user = User::new()
        .with_env("FLOTTILLE_TEST_HOLD", "1")
        .with_env("FLOTTILLE_WATCHDOG_MS", "500");
    user.status();

    let mut waiting = ask(&user, "test.wait", 2500);
    let mut answer = String::new();
    std::io::BufRead::read_line(&mut std::io::BufReader::new(&mut waiting), &mut answer).unwrap();

    assert!(answer.contains(r#""id":"hold""#), "{answer}");
    let log = log_of(&user);
    assert!(!log.contains("the daemon is stuck"), "{log}");
}

/// A watch whose events cannot be read ends its connection, never leaving its client waiting on
/// a watch that sends nothing more while its requests are answered (#2143): the client watches
/// again after its last event.
#[test]
fn a_watch_whose_events_cannot_be_read_ends_its_connection() {
    let user = User::new().with_env("FLOTTILLE_TEST_HOLD", "1");
    user.status();
    user.call("test.lose_events", json!({})).unwrap();

    let mut stream =
        std::os::unix::net::UnixStream::connect(user.path("runtime/flottille/daemon.sock"))
            .unwrap();
    let watch = json!({"id": "watch", "method": "events.watch", "params": {"after": 0}});
    std::io::Write::write_all(&mut stream, format!("{watch}\n").as_bytes()).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(10)))
        .unwrap();
    let mut read = std::io::BufReader::new(stream);
    let mut answer = String::new();
    std::io::BufRead::read_line(&mut read, &mut answer).unwrap();
    assert!(answer.contains(r#""id":"watch""#), "{answer}");

    let mut more = String::new();
    let after = std::io::BufRead::read_line(&mut read, &mut more);
    assert!(
        matches!(after, Ok(0)),
        "the connection stays open, silent: {after:?} {more}"
    );
}

/// A client that asks again and again and reads none of its answers, until the daemon, whose
/// answers no longer go, reads nothing more of it.
fn stalled_client(user: &User) -> std::os::unix::net::UnixStream {
    let mut stream =
        std::os::unix::net::UnixStream::connect(user.path("runtime/flottille/daemon.sock"))
            .unwrap();
    stream
        .set_write_timeout(Some(Duration::from_millis(500)))
        .unwrap();
    let request = json!({"id": "again", "method": "daemon.status"});
    let request = format!("{request}\n");
    let full =
        (0..100_000).any(|_| std::io::Write::write_all(&mut stream, request.as_bytes()).is_err());
    assert!(full, "the daemon reads this client for ever");
    stream
}

/// Whether the daemon ends this connection, what it wrote before read and left aside.
fn ends(stream: &mut std::os::unix::net::UnixStream) -> bool {
    stream
        .set_read_timeout(Some(Duration::from_secs(10)))
        .unwrap();
    match std::io::copy(stream, &mut std::io::sink()) {
        Ok(_) => true,
        // Requests it sent and the daemon never read.
        Err(error) => error.kind() == std::io::ErrorKind::ConnectionReset,
    }
}

const DROPPED: &str = "a client stopped reading";

/// 800 KB of stored events, more than a socket and a pipe hold together: their numbers.
fn many_events(user: &User) -> Vec<u64> {
    let store =
        flottille_core::store::Store::open(&user.path("state/flottille/flottille.db")).unwrap();
    (0..100)
        .map(|n| {
            let data = json!({"n": n, "text": "x".repeat(8 * 1024)});
            store.append_event("invented.piece", data).unwrap().seq
        })
        .collect()
}

#[test]
fn a_client_that_stops_reading_is_dropped_and_the_others_answered() {
    let user = User::with_fake_agent().with_env("FLOTTILLE_TEST_CLIENT_WAIT_MS", "2000");
    let pid = user.status()["pid"].as_u64().unwrap();
    let reading = user.watch(&["--after", "0"]);
    assert_eq!(reading.next_event()["name"], "daemon.started");

    let mut stalled = stalled_client(&user);

    // While it holds its connection, then once it is dropped.
    assert_eq!(user.status()["pid"], pid);
    within(10, "the client is dropped", || {
        log_of(&user).contains(DROPPED)
    });
    assert!(ends(&mut stalled), "its connection stays open");
    app(&user);
    reading.until(|event| event["name"] == "project.added");
    assert_eq!(user.status()["pid"], pid);
    let log = log_of(&user);
    // It alone, named with what it asked.
    assert_eq!(log.matches(DROPPED).count(), 1, "{log}");
    let line = log.lines().find(|line| line.contains(DROPPED)).unwrap();
    assert!(
        line.contains(&format!("(pid {})", std::process::id())) && line.contains("daemon.status"),
        "{line}"
    );
}

/// The daemon's clock goes eight hours further while the client does not read: the client that
/// reads is kept, the other one is dropped.
#[test]
fn a_client_that_stops_reading_while_the_clock_jumps_is_dropped_and_the_others_answered() {
    let user = User::with_fake_agent()
        .with_env("FLOTTILLE_TEST_CLOCK", "1")
        .with_env("FLOTTILLE_TEST_CLIENT_WAIT_MS", "3000");
    let pid = user.status()["pid"].as_u64().unwrap();
    let reading = user.watch(&["--after", "0"]);
    assert_eq!(reading.next_event()["name"], "daemon.started");
    let mut stalled = stalled_client(&user);

    user.call("test.advance", json!({"ms": 8 * 60 * 60 * 1000}))
        .unwrap();

    within(10, "the client is dropped", || {
        log_of(&user).contains(DROPPED)
    });
    assert!(ends(&mut stalled), "its connection stays open");
    app(&user);
    reading.until(|event| event["name"] == "project.added");
    assert_eq!(user.status()["pid"], pid);
    let log = log_of(&user);
    assert_eq!(log.matches(DROPPED).count(), 1, "{log}");
}

/// The write of an event is bounded as an answer's: a watch that asks nothing more is dropped too.
#[test]
fn a_watch_that_stops_reading_its_events_is_dropped() {
    let user = User::new().with_env("FLOTTILLE_TEST_CLIENT_WAIT_MS", "1000");
    user.status();
    many_events(&user);

    let mut stream =
        std::os::unix::net::UnixStream::connect(user.path("runtime/flottille/daemon.sock"))
            .unwrap();
    let watch = json!({"id": "watch", "method": "events.watch", "params": {"after": 0}});
    std::io::Write::write_all(&mut stream, format!("{watch}\n").as_bytes()).unwrap();

    within(10, "the watch is dropped", || {
        log_of(&user).contains(DROPPED)
    });
    assert!(ends(&mut stream), "its connection stays open");
    assert!(log_of(&user).contains("events.watch"));
}

/// `flottille watch` in a held terminal or a pager reads nothing for a while: dropped, it goes on
/// after the last event it printed, none missing and none twice.
#[test]
fn a_watch_dropped_while_its_output_was_held_goes_on_after_its_last_event() {
    use std::io::BufRead;
    let user = User::new().with_env("FLOTTILLE_TEST_CLIENT_WAIT_MS", "1000");
    user.status();
    let written = many_events(&user);
    let mut watch = user
        .command(&["watch", "--after", "0"])
        .stdout(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    within(15, "the watch is dropped", || {
        log_of(&user).contains(DROPPED)
    });

    let (send, printed) = std::sync::mpsc::channel();
    let stdout = std::io::BufReader::new(watch.stdout.take().unwrap());
    std::thread::spawn(move || {
        for line in stdout.lines().map_while(std::result::Result::ok) {
            let event: serde_json::Value = serde_json::from_str(&line).unwrap();
            if event["name"] == "invented.piece" && send.send(event["seq"].as_u64()).is_err() {
                break;
            }
        }
    });
    let mut seen = Vec::new();
    while seen.len() < written.len() {
        match printed.recv_timeout(Duration::from_secs(10)) {
            Ok(seq) => seen.push(seq.unwrap()),
            Err(_) => break,
        }
    }
    let _ = watch.kill();
    let _ = watch.wait();
    assert_eq!(seen, written);
}

/// One connection whose answers wait is no stuck daemon: the watchdog says which client, and what
/// it asked.
#[test]
fn the_watchdog_names_the_client_that_does_not_read_and_not_a_stuck_daemon() {
    let user = User::new().with_env("FLOTTILLE_WATCHDOG_MS", "500");
    user.status();

    let _stalled = stalled_client(&user);

    let said = "watchdog: a client does not read its answers";
    within(10, "the watchdog names the client", || {
        log_of(&user).contains(said)
    });
    std::thread::sleep(Duration::from_secs(1));
    let log = log_of(&user);
    let lines: Vec<&str> = log.lines().filter(|line| line.contains(said)).collect();
    assert_eq!(lines.len(), 1, "said once: {log}");
    assert!(
        lines[0].contains(&format!("(pid {})", std::process::id()))
            && lines[0].contains("daemon.status"),
        "{}",
        lines[0]
    );
    assert!(!log.contains("the daemon is stuck"), "{log}");
}

/// A handler that panics still answers its client, an error, and the connection goes on; the log
/// names the method, never what it was asked (#2143).
#[test]
fn a_handler_that_panics_answers_an_error_and_its_connection_goes_on() {
    let user = User::new().with_env("FLOTTILLE_TEST_HOLD", "1");
    user.status();

    let mut stream =
        std::os::unix::net::UnixStream::connect(user.path("runtime/flottille/daemon.sock"))
            .unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(10)))
        .unwrap();
    let panic = json!({"id": "p", "method": "test.panic", "params": {"what": "invented-words-7"}});
    let status = json!({"id": "s", "method": "daemon.status"});
    std::io::Write::write_all(&mut stream, format!("{panic}\n{status}\n").as_bytes()).unwrap();
    let mut read = std::io::BufReader::new(stream);
    let mut answers = Vec::new();
    for _ in 0..2 {
        let mut line = String::new();
        std::io::BufRead::read_line(&mut read, &mut line).unwrap();
        answers.push(serde_json::from_str::<serde_json::Value>(&line).unwrap());
    }
    let of = |id: &str| {
        answers
            .iter()
            .find(|a| a["id"] == id)
            .cloned()
            .unwrap_or_default()
    };
    assert_eq!(of("p")["error"]["code"], "internal", "{answers:?}");
    assert!(of("s")["result"]["pid"].is_u64(), "{answers:?}");
    let log = log_of(&user);
    assert!(log.contains("answering test.panic failed"), "{log}");
    assert!(!log.contains("invented-words-7"), "{log}");
}

#[test]
fn daemon_stop_ends_a_daemon_that_does_not_answer() {
    let user = User::with_fake_agent()
        .with_env("FLOTTILLE_TEST_HOLD", "1")
        .with_env("FLOTTILLE_STOP_WAIT_MS", "1000");
    app(&user);
    let pid = user.status()["pid"].as_u64().unwrap();
    let (_, agent) = held_agent(&user);
    let _held = hold(&user, 600_000);

    let asked = std::time::Instant::now();
    let stop = user.run(&["daemon", "stop"]);

    assert!(
        stop.status.success(),
        "{}",
        String::from_utf8_lossy(&stop.stderr)
    );
    assert!(
        asked.elapsed() < Duration::from_secs(15),
        "{:?}",
        asked.elapsed()
    );
    let said = String::from_utf8_lossy(&stop.stdout);
    assert!(
        said.contains("The daemon did not stop (it did not answer daemon.stop within 1 s): it was ended, with the"),
        "{said}"
    );
    // The daemon and what it ran: its agent's process with it.
    within(5, "the daemon is gone", || gone(pid));
    within(5, "its agent's process is gone", || gone(agent));
    assert!(
        !user.path("runtime/flottille/daemon.lock").exists() || {
            let lock = std::fs::File::open(user.path("runtime/flottille/daemon.lock")).unwrap();
            lock.try_lock().is_ok()
        }
    );
}

/// The first pid the fake agent recorded under `key`.
fn recorded(user: &User, key: &str) -> u64 {
    let pid = || user.received().iter().find_map(|e| e[key].as_u64());
    within(10, "the fake agent records its process", || pid().is_some());
    pid().unwrap()
}

#[test]
fn daemon_stop_spares_a_detached_helper() {
    let user = User::with_fake_agent()
        .with_env("FLOTTILLE_TEST_HOLD", "1")
        .with_env("FLOTTILLE_STOP_WAIT_MS", "1000");
    app(&user);
    let pid = user.status()["pid"].as_u64().unwrap();
    // An agent that starts a process in its group, and a helper that detaches in a session of
    // its own, as an ssh control master does.
    user.fake_script(json!({"stall": true, "child": true, "detached": true}));
    user.call("agent.run", json!({"project": "app", "message": "hello"}))
        .unwrap();
    let child = recorded(&user, "child");
    let helper = recorded(&user, "detached");
    let _held = hold(&user, 600_000);

    let stop = user.run(&["daemon", "stop"]);

    let said = String::from_utf8_lossy(&stop.stdout);
    assert!(said.contains("The daemon did not stop"), "{said}");
    within(5, "the daemon is gone", || gone(pid));
    within(5, "the agent's child is gone", || gone(child));
    let spared = !gone(helper);
    // SAFETY: kill has no memory precondition; the helper is the test's own sleep.
    unsafe { libc::kill(helper as libc::pid_t, libc::SIGKILL) };
    assert!(spared, "daemon stop killed a helper that had detached");
}

#[test]
fn daemon_stop_spares_a_helper_that_daemonized() {
    let user = User::with_fake_agent()
        .with_env("FLOTTILLE_TEST_HOLD", "1")
        .with_env("FLOTTILLE_STOP_WAIT_MS", "1000");
    app(&user);
    let pid = user.status()["pid"].as_u64().unwrap();
    // A helper that detaches the usual way, as git's credential cache does: its parent exits, so
    // it is handed to the daemon, their subreaper, as a child leading a session of its own.
    user.fake_script(json!({"stall": true, "daemonized": true}));
    user.call("agent.run", json!({"project": "app", "message": "hello"}))
        .unwrap();
    let helper = recorded(&user, "daemonized");
    within(5, "the helper is handed to the daemon", || {
        std::fs::read_to_string(format!("/proc/{helper}/stat")).is_ok_and(|stat| {
            stat.rsplit_once(')').unwrap().1.split_whitespace().nth(1) == Some(&pid.to_string())
        })
    });
    let _held = hold(&user, 600_000);

    let stop = user.run(&["daemon", "stop"]);

    let said = String::from_utf8_lossy(&stop.stdout);
    assert!(said.contains("The daemon did not stop"), "{said}");
    within(5, "the daemon is gone", || gone(pid));
    let spared = !gone(helper);
    // SAFETY: kill has no memory precondition; the helper is the test's own sleep.
    unsafe { libc::kill(helper as libc::pid_t, libc::SIGKILL) };
    assert!(spared, "daemon stop killed a helper that daemonized");
}

#[test]
fn daemon_stop_waits_for_a_daemon_that_is_stopping() {
    let user = User::with_fake_agent().with_env("FLOTTILLE_STOP_WAIT_MS", "1000");
    app(&user);
    let pid = user.status()["pid"].as_u64().unwrap();
    // Stuck while it opens its session: the daemon gives it four seconds to stop.
    let (_, agent) = held_agent(&user);

    let asked = std::time::Instant::now();
    let stop = user.run(&["daemon", "stop"]);

    let said = String::from_utf8_lossy(&stop.stdout);
    assert!(said.contains("The daemon stopped."), "{said}");
    assert!(
        asked.elapsed() > Duration::from_secs(2),
        "{:?}",
        asked.elapsed()
    );
    assert!(gone(pid));
    within(5, "its agent's process is gone", || gone(agent));
}

#[test]
fn display_folders_are_cleaned_when_the_daemon_starts() {
    // What a daemon that died left: the folders of the browsers it showed.
    let user = User::new();
    let stale = user.path("runtime/flottille/display/browser");
    std::fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(&stale)
        .unwrap();
    std::fs::write(stale.join("wayland-0"), "").unwrap();

    user.status();

    assert!(!user.path("runtime/flottille/display").exists());
}
