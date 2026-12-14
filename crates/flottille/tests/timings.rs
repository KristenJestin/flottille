//! The scenarios of the timings (`docs/developer.md`, "Timings"): while Developer mode records
//! them, the daemon writes one line per request with its waits and sizes, never a text of the
//! user's; `flottille timings` says where the time goes. Temporary XDG folders, a fake agent.

use crate::common;

use std::path::PathBuf;
use std::time::{Duration, Instant};

use common::User;
use serde_json::{Value, json};

fn timings_file(user: &User) -> PathBuf {
    user.path("state/flottille/timings.jsonl")
}

/// The file's lines, each a JSON object.
fn lines(user: &User) -> Vec<Value> {
    std::fs::read_to_string(timings_file(user))
        .unwrap_or_default()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap_or_else(|e| panic!("{e}: {line}")))
        .collect()
}

fn requests_of<'a>(lines: &'a [Value], method: &str) -> Vec<&'a Value> {
    lines
        .iter()
        .filter(|line| line["kind"] == "request" && line["method"] == method)
        .collect()
}

fn eventually(what: &str, check: impl Fn() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(20);
    while !check() {
        assert!(Instant::now() < deadline, "{what} never happened");
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn record(user: &User, on: bool) -> Value {
    user.call("developer.set", json!({"timings": on})).unwrap()
}

#[test]
fn recording_timings_writes_one_line_per_request_with_no_content() {
    let user = User::new();

    let said = record(&user, true);
    assert_eq!(said["timings"], true, "{said}");
    assert_eq!(said["log"], false, "{said}");
    assert_eq!(
        said["timings_file"].as_str(),
        Some(timings_file(&user).to_str().unwrap())
    );
    for _ in 0..3 {
        user.call("project.list", json!({})).unwrap();
    }
    user.call("agent.list", json!({})).unwrap();

    // A line reaches the file after its answer (a thread of its own writes it), each in its turn:
    // every line read below is waited for.
    eventually(
        "the three project.list and the agent.list are written",
        || {
            let lines = lines(&user);
            requests_of(&lines, "project.list").len() >= 3
                && !requests_of(&lines, "agent.list").is_empty()
        },
    );
    let lines = lines(&user);
    assert_eq!(requests_of(&lines, "project.list").len(), 3, "{lines:#?}");
    assert_eq!(requests_of(&lines, "agent.list").len(), 1, "{lines:#?}");
    // Only names, counts, sizes and durations: no other text than the method and the client.
    let fields = [
        "at",
        "kind",
        "method",
        "client",
        "hop",
        "lock_wait_ms",
        "lock_held_ms",
        "store_ms",
        "store_accesses",
        "machine_ms",
        "forge_ms",
        "bytes",
        "total_ms",
        "failed",
    ];
    for line in requests_of(&lines, "project.list") {
        for (key, value) in line.as_object().unwrap() {
            assert!(fields.contains(&key.as_str()), "{key} in {line}");
            if value.is_string() {
                assert!(
                    ["kind", "method", "client"].contains(&key.as_str()),
                    "{line}"
                );
            }
        }
        assert_eq!(line["client"], "cli", "{line}");
        assert!(line["bytes"].as_u64().unwrap() > 0, "{line}");
        assert!(line["total_ms"].as_f64().is_some(), "{line}");
    }
}

#[test]
fn a_request_records_its_lock_wait_and_store_time() {
    let user = User::new().with_env("FLOTTILLE_TEST_HOLD", "1");
    record(&user, true);

    // The store's lock held by another thread than the runtime's, as an agent's thread holds it.
    user.call("test.hold", json!({"ms": 800, "aside": true}))
        .unwrap();
    // Asked on a socket of its own: `call` asks `daemon.status` first, which would wait instead.
    let mut stream =
        std::os::unix::net::UnixStream::connect(user.path("runtime/flottille/daemon.sock"))
            .unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(10)))
        .unwrap();
    let request = json!({"id": "1", "method": "agent.list", "params": {}});
    std::io::Write::write_all(&mut stream, format!("{request}\n").as_bytes()).unwrap();
    common::read_line_patiently(stream);

    eventually("agent.list is written", || {
        !requests_of(&lines(&user), "agent.list").is_empty()
    });
    let lines = lines(&user);
    let line = requests_of(&lines, "agent.list")[0];
    assert!(line["lock_wait_ms"].as_f64().unwrap() >= 300.0, "{line}");
    assert!(line["lock_held_ms"].as_f64().is_some(), "{line}");
    assert!(line["store_accesses"].as_u64().unwrap() >= 1, "{line}");
    assert!(line["store_ms"].as_f64().is_some(), "{line}");
    assert!(
        line["total_ms"].as_f64().unwrap() >= line["lock_wait_ms"].as_f64().unwrap(),
        "{line}"
    );
}

/// `remote.ghost` reads the store on a blocking thread, away from the task that serves it (#1742).
#[test]
fn a_requests_store_time_on_a_blocking_thread_is_in_its_timings() {
    let user = User::new();
    record(&user, true);

    let asked = user.call(
        "remote.ghost",
        json!({"machine": "server", "session": "s1"}),
    );
    assert!(asked.is_err(), "no machine lists s1 here: {asked:?}");

    eventually("remote.ghost is written", || {
        !requests_of(&lines(&user), "remote.ghost").is_empty()
    });
    let lines = lines(&user);
    let line = requests_of(&lines, "remote.ghost")[0];
    assert!(line["store_accesses"].as_u64().unwrap() >= 1, "{line}");
}

#[test]
fn timings_are_off_by_default_and_stop_when_turned_off() {
    let user = User::new();

    let shown = user.call("developer.show", json!({})).unwrap();
    assert_eq!(shown["timings"], false, "{shown}");
    user.call("project.list", json!({})).unwrap();
    std::thread::sleep(Duration::from_millis(300));
    assert!(!timings_file(&user).exists(), "{:?}", lines(&user));

    record(&user, true);
    user.call("project.list", json!({})).unwrap();
    eventually("the request is written", || {
        requests_of(&lines(&user), "project.list").len() == 1
    });
    let off = record(&user, false);
    assert_eq!(off["timings"], false, "{off}");
    user.call("project.list", json!({})).unwrap();
    user.call("project.list", json!({})).unwrap();
    std::thread::sleep(Duration::from_millis(300));

    let lines = lines(&user);
    assert_eq!(requests_of(&lines, "project.list").len(), 1, "{lines:#?}");
    assert!(
        std::fs::read_to_string(user.path("config/flottille/developer.toml"))
            .unwrap()
            .contains("timings = false")
    );
}

/// A line of the file, `minutes` ago.
fn line(minutes: u64, fields: Value) -> String {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_millis() as u64;
    let mut line = fields;
    line["at"] = json!(now - minutes * 60_000);
    line.to_string()
}

#[test]
fn the_summary_names_where_the_time_goes() {
    let user = User::new();
    user.status();
    let mut written = vec![
        // Two hours ago: Settings was slow, outside the last ten minutes.
        line(
            120,
            json!({"kind": "action", "id": 1, "action": "settings", "first_frame_ms": 5000.0,
                "requests": 0}),
        ),
    ];
    for id in [2, 3] {
        written.push(line(
            1,
            json!({"kind": "action", "id": id, "action": "session", "first_frame_ms": 1000.0,
                "requests": 2}),
        ));
        written.push(line(
            1,
            json!({"kind": "round_trip", "action": id, "method": "agent.tree", "ms": 800.0}),
        ));
        written.push(line(
            1,
            json!({"kind": "round_trip", "action": id, "method": "agent.show", "ms": 100.0}),
        ));
        written.push(line(
            1,
            json!({"kind": "request", "method": "agent.tree", "client": "window",
                "lock_wait_ms": 720.0, "lock_held_ms": 20.0, "store_ms": 15.0,
                "store_accesses": 4, "machine_ms": 0.0, "forge_ms": 0.0, "bytes": 2048,
                "total_ms": 800.0, "failed": false}),
        ));
        written.push(line(
            1,
            json!({"kind": "request", "method": "agent.show", "client": "window",
                "lock_wait_ms": 0.0, "lock_held_ms": 30.0, "store_ms": 30.0,
                "store_accesses": 2, "machine_ms": 0.0, "forge_ms": 0.0, "bytes": 90000,
                "total_ms": 100.0, "failed": false}),
        ));
    }
    // One request carried to another machine: all its time there.
    written.push(line(
        1,
        json!({"kind": "request", "method": "agent.list", "client": "window",
            "hop": "0a1b2c3d4e5f6a7b", "lock_wait_ms": 0.0, "lock_held_ms": 0.0,
            "store_ms": 0.0, "store_accesses": 0, "machine_ms": 300.0, "forge_ms": 0.0,
            "bytes": 0, "total_ms": 300.0, "failed": false}),
    ));
    std::fs::create_dir_all(user.path("state/flottille")).unwrap();
    std::fs::write(timings_file(&user), written.join("\n") + "\n").unwrap();

    let output = user.run(&["timings", "--since", "10m", "--json"]);
    assert!(output.status.success(), "{output:?}");
    let summary: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(
        summary["summary"]["where"],
        "72 % of the wait to open a session is `agent.tree` waiting for the lock",
        "{summary:#}"
    );
    let actions = summary["summary"]["actions"].as_array().unwrap();
    assert_eq!(actions.len(), 1, "{summary:#}");
    assert_eq!(actions[0]["action"], "session");
    assert_eq!(actions[0]["count"], 2);
    assert_eq!(actions[0]["p95_ms"], 1000.0);
    let methods = summary["summary"]["methods"].as_array().unwrap();
    assert_eq!(methods[0]["method"], "agent.tree", "{summary:#}");
    assert_eq!(methods[0]["count"], 2);
    assert_eq!(methods[0]["lock_wait_ms"], 1440.0);
    assert_eq!(summary["summary"]["store_accesses"], 12);
    assert_eq!(summary["summary"]["lock_wait_ms"], 1440.0);

    let text = user.run(&["timings", "--since", "10m"]);
    assert!(text.status.success(), "{text:?}");
    let text = String::from_utf8_lossy(&text.stdout);
    assert!(
        text.contains("72 % of the wait to open a session is `agent.tree` waiting for the lock"),
        "{text}"
    );
    assert!(text.contains("agent.tree"), "{text}");
    assert!(
        text.contains(
            "1 requests went to another machine, 300.0 ms there in all: that machine's own \
             lines are in its timings file, under the same hop."
        ),
        "{text}"
    );
    assert!(!text.contains("settings"), "{text}");

    // With no bound, the slow Settings of two hours ago comes first.
    let all = user.run(&["timings", "--json"]);
    let all: Value = serde_json::from_slice(&all.stdout).unwrap();
    assert_eq!(
        all["summary"]["actions"][0]["action"], "settings",
        "{all:#}"
    );
}

#[test]
fn no_title_path_or_message_reaches_the_timings_file() {
    let user = User::with_fake_agent();
    record(&user, true);
    let folder = user.path("work/zebra-orchard-7731");
    user.git_init(&folder);
    std::fs::write(folder.join("README.md"), "quokka\n").unwrap();
    user.git(&folder, &["add", "README.md"]);
    user.git(&folder, &["commit", "--quiet", "-m", "start"]);
    let watch = user.watch(&["--after", "0"]);
    user.call(
        "project.add",
        json!({"folder": folder, "name": "marmalade-heron"}),
    )
    .unwrap();
    let answer = user
        .call(
            "agent.run",
            json!({"project": "marmalade-heron", "message": "paint the quokka lighthouse 4821"}),
        )
        .unwrap();
    let id = answer["agent"]["id"].as_str().unwrap().to_owned();
    user.call(
        "agent.rename",
        json!({"agent": id, "title": "Velvet tangerine expedition"}),
    )
    .unwrap();
    user.call("agent.show", json!({"agent": id})).unwrap();
    user.call("agent.list", json!({})).unwrap();
    user.call("project.list", json!({})).unwrap();
    watch.until(|event| event["name"] == "agent.titled");

    eventually("the requests and events are written", || {
        let lines = lines(&user);
        !requests_of(&lines, "agent.show").is_empty()
            && lines.iter().any(|line| line["kind"] == "event")
    });
    let text = std::fs::read_to_string(timings_file(&user)).unwrap();
    for content in [
        "zebra-orchard-7731",
        "marmalade-heron",
        "quokka",
        "lighthouse",
        "Velvet tangerine",
        &id,
        user.path("").to_str().unwrap(),
    ] {
        assert!(!text.contains(content), "{content} in {text}");
    }
}

#[test]
fn the_switch_repairs_a_developer_file_that_cannot_be_read() {
    let user = User::new();
    user.status();
    std::fs::create_dir_all(user.path("config/flottille")).unwrap();
    std::fs::write(
        user.path("config/flottille/developer.toml"),
        "timings = \"maybe\"\n",
    )
    .unwrap();
    assert_eq!(
        user.call("developer.show", json!({})).unwrap_err().0,
        "invalid-config"
    );

    let said = record(&user, true);

    assert_eq!(said["timings"], true, "{said}");
    assert_eq!(said["log"], false, "{said}");
    assert_eq!(
        user.call("developer.show", json!({})).unwrap()["timings"],
        true
    );
}
