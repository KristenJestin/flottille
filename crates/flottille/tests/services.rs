//! The scenarios of the services of the machine (`docs/projects.md`, "Services"): one instance on
//! the machine, started on demand by the user, an agent or a task that needs it, waited for until
//! it is ready, refused naming the service that failed, stopped by the user or with the daemon,
//! and an agent's stop held for the user every time. The services are the fake development
//! server, run in temporary folders of a temporary home; the agents are the fake agent's sessions.

use crate::common;

use std::io::{BufRead, BufReader};
use std::net::TcpStream;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use common::User;
use common::mcp::{Answer, Mcp, server_of};
use flottille_core::store::Store;
use serde_json::{Value, json};

fn eventually(what: &str, check: impl Fn() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(20);
    while !check() {
        assert!(Instant::now() < deadline, "{what} never happened");
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// A folder of the home a service runs in.
fn folder(user: &User, name: &str) -> PathBuf {
    let folder = user.path(&format!("home/tools/{name}"));
    std::fs::create_dir_all(&folder).unwrap();
    folder
}

/// The fake server's line: waits `wait` ms, then listens on a free port and says so.
fn server(wait: u64) -> String {
    format!(
        "{} --wait {wait} --listen 0",
        common::fake_server().display()
    )
}

/// `services.toml`, as the user writes it.
fn services_file(user: &User, text: &str) {
    std::fs::write(user.path("config/flottille/services.toml"), text).unwrap();
}

/// A service that listens once started and is ready when it says so.
fn listening(user: &User, name: &str, wait: u64, needs: &[&str]) -> String {
    format!(
        "[services.{name}]\nfolder = \"{}\"\nline = \"{}\"\nneeds = {}\nready = {{ line = \"listening on\" }}\n",
        folder(user, name).display(),
        server(wait),
        json!(needs)
    )
}

fn show(user: &User, name: &str) -> Value {
    user.call("service.show", json!({"name": name})).unwrap()
}

/// The service runs the daemon runs now, by service.
fn service_runs(user: &User, name: &str) -> usize {
    Store::open_read_only(&user.path("state/flottille/flottille.db"))
        .unwrap()
        .running_runs()
        .unwrap()
        .into_iter()
        .filter(|run| run.project.is_empty() && run.name.as_deref() == Some(name))
        .count()
}

/// The address a listening service printed.
fn address(user: &User, name: &str) -> String {
    let output = user.call("service.output", json!({"name": name})).unwrap();
    let text = output["output"].as_str().unwrap();
    text.lines()
        .find_map(|line| line.strip_prefix("listening on "))
        .unwrap_or_else(|| panic!("no address in {text:?}"))
        .to_owned()
}

fn answers(address: &str) -> bool {
    let host = address.trim_start_matches("http://");
    TcpStream::connect(host).is_ok()
}

/// A project `app` over a throwaway repository, its task `api` needing `needs`.
fn project(user: &User, needs: &[&str]) -> PathBuf {
    let folder = user.path("work/app");
    user.git_init(&folder);
    std::fs::write(folder.join("README.md"), "app\n").unwrap();
    user.git(&folder, &["add", "."]);
    user.git(&folder, &["commit", "--quiet", "-m", "start"]);
    user.call("project.add", json!({"folder": folder, "name": "app"}))
        .unwrap();
    user.call(
        "task.add",
        json!({"project": "app", "name": "api", "line": "git status --short", "needs": needs}),
    )
    .unwrap();
    folder
}

/// A root agent the user started, in the project folder or a workspace: its id and MCP session.
fn root(user: &User, workspace: Option<&str>) -> (String, Mcp) {
    let opened = user.received_requests("session/new").len();
    let answer = user
        .call(
            "agent.run",
            json!({"project": "app", "workspace": workspace, "message": "hello"}),
        )
        .unwrap();
    let (url, authorization) = server_of(user, opened);
    (
        answer["agent"]["id"].as_str().unwrap().to_owned(),
        Mcp::initialize(&url, &authorization),
    )
}

fn set_mode(user: &User, agent: &str, mode: &str) {
    let output = user.run(&["agent", "mode", agent, mode]);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

fn held(answer: &Answer) -> u64 {
    assert!(!answer.error, "an error: {}", answer.text);
    let rest = answer
        .text
        .strip_prefix("Waiting for the user's approval, request #")
        .unwrap_or_else(|| panic!("not held: {}", answer.text));
    rest.split('.').next().unwrap().parse().unwrap()
}

fn done(answer: Answer) -> String {
    assert!(!answer.error, "an error: {}", answer.text);
    assert!(
        !answer.text.starts_with("Waiting for"),
        "held: {}",
        answer.text
    );
    answer.text
}

fn request(user: &User, number: u64) -> Value {
    user.call("approval.list", json!({})).unwrap()["requests"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["number"] == number)
        .cloned()
        .unwrap_or_else(|| panic!("no pending request #{number}"))
}

fn approve(user: &User, number: u64) {
    let output = user.run(&["approve", &number.to_string()]);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn a_service_with_a_bad_key_is_refused_naming_its_file_and_its_key() {
    let user = User::new();
    services_file(&user, "[services.db]\nlines = \"redis-server\"\n");

    let (code, message) = user.call("service.list", json!({})).unwrap_err();

    assert_eq!(code, "invalid-config");
    assert!(
        message.starts_with("services.toml: services.db"),
        "{message}"
    );
    assert!(message.contains("lines"), "{message}");
}

#[test]
fn starting_a_running_service_starts_nothing() {
    let user = User::new();
    services_file(&user, &listening(&user, "db", 0, &[]));

    let first = user.call("service.start", json!({"name": "db"})).unwrap();
    assert_eq!(first["started"], json!(["db"]), "{first}");
    let second = user.call("service.start", json!({"name": "db"})).unwrap();

    assert_eq!(second["started"], json!([]), "{second}");
    assert!(
        ["starting", "ready"].contains(&second["service"]["state"].as_str().unwrap()),
        "{second}"
    );
    assert_eq!(service_runs(&user, "db"), 1);
}

#[test]
fn a_service_already_answering_is_running_outside_flottille_and_is_not_started() {
    let user = User::new();
    // Started by hand, before Flottille.
    let mut by_hand = Command::new(common::fake_server())
        .args(["--listen", "0"])
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut said = String::new();
    BufReader::new(by_hand.stdout.take().unwrap())
        .read_line(&mut said)
        .unwrap();
    let address = said
        .trim()
        .strip_prefix("listening on ")
        .unwrap()
        .to_owned();
    services_file(
        &user,
        &format!(
            "[services.db]\nfolder = \"{}\"\nline = \"{}\"\nready = {{ url = \"{address}\" }}\n",
            folder(&user, "db").display(),
            server(0)
        ),
    );

    let started = user.call("service.start", json!({"name": "db"})).unwrap();
    let _ = by_hand.kill();
    let _ = by_hand.wait();

    assert_eq!(started["started"], json!([]), "{started}");
    assert_eq!(started["service"]["state"], "outside", "{started}");
    assert_eq!(service_runs(&user, "db"), 0);
}

#[test]
fn a_task_that_needs_a_service_starts_it_and_waits_until_it_is_ready() {
    let user = User::with_fake_agent();
    services_file(&user, &listening(&user, "db", 1500, &[]));
    project(&user, &["db"]);
    let (agent, mcp) = root(&user, None);
    set_mode(&user, &agent, "full");

    let ran = done(mcp.call("run", json!({"task": "api"})));

    assert!(
        ran.starts_with("started the services it needs: db\n"),
        "{ran}"
    );
    assert_eq!(show(&user, "db")["state"], "ready");
    // The user's Run of it finds it ready, and starts nothing.
    user.call("task.run", json!({"project": "app", "name": "api"}))
        .unwrap();
    assert_eq!(service_runs(&user, "db"), 1);
}

#[test]
fn a_task_whose_service_fails_is_refused_naming_it() {
    let user = User::with_fake_agent();
    services_file(
        &user,
        &format!(
            "[services.db]\nfolder = \"{}\"\nline = \"{} --print 'port 27017 is already in use' --exit 1\"\nready = {{ line = \"listening on\" }}\n",
            folder(&user, "db").display(),
            common::fake_server().display()
        ),
    );
    project(&user, &["db"]);

    let (code, message) = user
        .call("task.run", json!({"project": "app", "name": "api"}))
        .unwrap_err();

    assert_eq!(code, "refused");
    assert!(message.contains("the service db failed"), "{message}");
    assert!(
        message.contains("port 27017 is already in use"),
        "{message}"
    );
    assert_eq!(show(&user, "db")["state"], "failed");
}

#[test]
fn two_workspaces_running_a_task_that_needs_a_service_share_one_instance() {
    let user = User::with_fake_agent();
    services_file(&user, &listening(&user, "db", 1500, &[]));
    project(&user, &["db"]);
    let mut sessions = Vec::new();
    for name in ["one", "two"] {
        user.call("workspace.create", json!({"project": "app", "name": name}))
            .unwrap();
        eventually("the workspace", || {
            user.call("workspace.show", json!({"project": "app", "name": name}))
                .unwrap()["state"]
                == "ready"
        });
        sessions.push(root(&user, Some(name)).1);
    }

    // At the same moment, from each workspace.
    let ran: Vec<Answer> = std::thread::scope(|scope| {
        let calls: Vec<_> = sessions
            .iter()
            .map(|mcp| scope.spawn(move || mcp.call("run", json!({"task": "api"}))))
            .collect();
        calls.into_iter().map(|call| call.join().unwrap()).collect()
    });

    let said: Vec<bool> = ran
        .into_iter()
        .map(|answer| done(answer).starts_with("started the services it needs: db\n"))
        .collect();
    assert_eq!(
        said.iter().filter(|started| **started).count(),
        1,
        "one start, told once: {said:?}"
    );
    assert_eq!(service_runs(&user, "db"), 1);
    assert_eq!(show(&user, "db")["state"], "ready");
}

#[test]
fn starting_a_service_starts_what_it_needs_first() {
    let user = User::new();
    services_file(
        &user,
        &format!(
            "{}{}",
            listening(&user, "mongo", 1000, &[]),
            listening(&user, "auth", 0, &["mongo"])
        ),
    );
    let watch = user.watch(&[]);

    let started = user.call("service.start", json!({"name": "auth"})).unwrap();

    assert_eq!(started["started"], json!(["mongo", "auth"]), "{started}");
    let events = watch.until(|e| e["name"] == "service.started" && e["data"]["service"] == "auth");
    let ready = events
        .iter()
        .position(|e| e["name"] == "service.ready" && e["data"]["service"] == "mongo");
    let auth = events.len() - 1;
    assert!(ready.is_some_and(|ready| ready < auth), "{events:?}");
}

#[test]
fn a_service_says_the_projects_tasks_that_need_it() {
    let user = User::with_fake_agent();
    services_file(
        &user,
        &format!(
            "{}{}{}",
            listening(&user, "mongo", 0, &[]),
            listening(&user, "auth", 0, &["mongo"]),
            listening(&user, "redis", 0, &[])
        ),
    );
    project(&user, &["auth"]);

    let listed = user.call("service.list", json!({})).unwrap();
    let needed = |name: &str| {
        listed["services"]
            .as_array()
            .unwrap()
            .iter()
            .find(|s| s["name"] == name)
            .unwrap()["needed_by"]
            .clone()
    };

    // None of them runs now.
    let app = json!([{"project": "app", "tasks": ["api"], "running": []}]);
    assert_eq!(needed("auth"), app);
    // Through what auth needs, the task needs mongo too.
    assert_eq!(needed("mongo"), app);
    assert_eq!(needed("redis"), json!([]));
}

#[test]
fn a_task_s_needs_are_followed_through_its_services_needs() {
    let user = User::with_fake_agent();
    services_file(
        &user,
        &format!(
            "{}{}",
            listening(&user, "mongo", 0, &[]),
            listening(&user, "auth", 0, &["mongo"])
        ),
    );
    project(&user, &["auth"]);

    user.call("task.run", json!({"project": "app", "name": "api"}))
        .unwrap();

    assert_eq!(show(&user, "mongo")["state"], "ready");
    assert_eq!(show(&user, "auth")["state"], "ready");
}

#[test]
fn an_agent_lists_the_services_with_their_state() {
    let user = User::with_fake_agent();
    services_file(
        &user,
        &format!(
            "{}{}",
            listening(&user, "mongo", 0, &[]),
            listening(&user, "auth", 0, &["mongo"])
        ),
    );
    project(&user, &[]);
    user.call("service.start", json!({"name": "mongo"}))
        .unwrap();
    eventually("mongo ready", || show(&user, "mongo")["state"] == "ready");
    let (_, mcp) = root(&user, None);

    let listed = done(mcp.call("services", json!({"action": "list"})));

    let mongo = format!("- mongo: ready in {}", folder(&user, "mongo").display());
    assert!(listed.contains(&mongo), "{listed}");
    let auth = format!("- auth: stopped in {}", folder(&user, "auth").display());
    assert!(listed.contains(&auth), "{listed}");
    let shown = done(mcp.call("services", json!({"action": "show", "name": "mongo"})));
    assert!(shown.contains("listening on http://127.0.0.1:"), "{shown}");
}

#[test]
fn an_agent_s_stop_of_a_service_is_held_for_the_user_every_time_even_in_full() {
    let user = User::with_fake_agent();
    services_file(&user, &listening(&user, "db", 0, &[]));
    project(&user, &["db"]);
    let (agent, mcp) = root(&user, None);
    set_mode(&user, &agent, "full");
    user.call("service.start", json!({"name": "db"})).unwrap();

    let first = mcp.call("services", json!({"action": "stop", "name": "db"}));
    let number = held(&first);
    let asked = request(&user, number);
    assert_eq!(asked["class"], "base", "{asked}");
    let says = asked["says"].to_string();
    assert!(says.contains("Stop the service db"), "{says}");
    assert!(says.contains("app (api)"), "{says}");
    assert_ne!(show(&user, "db")["state"], "stopped");
    approve(&user, number);
    eventually("the stop", || show(&user, "db")["state"] == "stopped");

    user.call("service.start", json!({"name": "db"})).unwrap();
    let again = mcp.call("services", json!({"action": "stop", "name": "db"}));
    let number = held(&again);
    assert_ne!(show(&user, "db")["state"], "stopped");
    assert_eq!(request(&user, number)["class"], "base");
}

#[test]
fn an_agent_s_service_write_is_judged_as_a_task_write() {
    let user = User::with_fake_agent();
    project(&user, &[]);
    let file =
        || std::fs::read_to_string(user.path("config/flottille/services.toml")).unwrap_or_default();
    let (agent, mcp) = root(&user, None);
    let line = server(0);
    let db = folder(&user, "db");

    let number = held(&mcp.call(
        "services",
        json!({"action": "add", "name": "db", "line": line, "folder": db}),
    ));
    let asked = request(&user, number);
    assert_eq!(asked["kind"], "action", "{asked}");
    assert!(
        asked["says"].to_string().contains("Add the service db"),
        "{asked}"
    );
    assert!(!file().contains("[services.db]"));
    approve(&user, number);
    eventually("the write", || file().contains("[services.db]"));

    // In Full, a write passes as a task's does.
    set_mode(&user, &agent, "full");
    done(mcp.call(
        "services",
        json!({"action": "edit", "name": "db", "ready": {"line": "listening on"}}),
    ));
    assert!(
        file().contains("ready = { line = \"listening on\" }"),
        "{}",
        file()
    );
}

#[test]
fn a_child_s_service_write_is_refused() {
    let user = User::with_fake_agent();
    services_file(&user, &listening(&user, "db", 0, &[]));
    project(&user, &[]);
    let (_, lead) = root(&user, None);
    let opened = user.received_requests("session/new").len();
    let launched = lead.call(
        "agent_launch",
        json!({"kind": "child", "title": "worker", "brief": "Write the tests."}),
    );
    assert!(!launched.error, "{}", launched.text);
    let (url, authorization) = server_of(&user, opened);
    let child = Mcp::initialize(&url, &authorization);

    let listed = done(child.call("services", json!({"action": "list"})));
    assert!(listed.contains("- db: stopped"), "{listed}");
    let write = child.call("services", json!({"action": "remove", "name": "db"}));

    assert!(write.error, "not refused: {}", write.text);
    assert!(
        write.text.contains("ask your parent (ask)"),
        "{}",
        write.text
    );
    assert!(
        user.call("approval.list", json!({})).unwrap()["requests"]
            .as_array()
            .unwrap()
            .is_empty()
    );
}

#[test]
fn services_stop_with_the_daemon() {
    let user = User::new();
    services_file(&user, &listening(&user, "db", 0, &[]));
    user.call("service.start", json!({"name": "db"})).unwrap();
    eventually("db ready", || show(&user, "db")["state"] == "ready");
    let address = address(&user, "db");
    assert!(answers(&address));

    assert!(user.run(&["daemon", "stop"]).status.success());

    eventually("db stopped", || !answers(&address));
}

#[test]
fn the_cli_lists_starts_and_stops_a_service() {
    let user = User::new();
    let db = folder(&user, "db");
    let line = server(0);
    let ran = |args: &[&str]| {
        let output = user.run(args);
        assert!(
            output.status.success(),
            "{args:?}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8(output.stdout).unwrap()
    };

    ran(&[
        "service",
        "add",
        "db",
        "--line",
        &line,
        "--folder",
        db.to_str().unwrap(),
        "--ready-line",
        "listening on",
    ]);
    let listed = ran(&["service", "list"]);
    assert_eq!(listed, format!("db stopped ({})\n", db.display()));
    let started = ran(&["service", "start", "db"]);
    assert!(started.starts_with("Started db.\n"), "{started}");
    eventually("db ready", || show(&user, "db")["state"] == "ready");
    let listed: Value = serde_json::from_str(&ran(&["service", "list", "--json"])).unwrap();
    assert_eq!(listed["services"][0]["state"], "ready", "{listed}");
    let output = ran(&["service", "output", "db"]);
    assert!(
        output.contains("listening on http://127.0.0.1:"),
        "{output}"
    );

    let stopped = ran(&["service", "stop", "db"]);

    assert_eq!(stopped, format!("db stopped ({})\n", db.display()));
}

/// A ready command that answers once `file` exists.
fn ready_once(file: &std::path::Path) -> String {
    format!("ready = {{ command = \"test -e {}\" }}\n", file.display())
}

/// A service that listens once started and is ready once `ok` exists.
fn ready_on(user: &User, name: &str, ok: &std::path::Path) -> String {
    format!(
        "[services.{name}]\nfolder = \"{}\"\nline = \"{}\"\n{}",
        folder(user, name).display(),
        server(0),
        ready_once(ok)
    )
}

/// The runs of the project's task, going on now.
fn task_runs(user: &User, name: &str) -> usize {
    Store::open_read_only(&user.path("state/flottille/flottille.db"))
        .unwrap()
        .running_runs()
        .unwrap()
        .into_iter()
        .filter(|run| run.project == "app" && run.name.as_deref() == Some(name))
        .count()
}

/// A workspace `name` of `app`, ready.
fn workspace(user: &User, name: &str) -> PathBuf {
    user.call("workspace.create", json!({"project": "app", "name": name}))
        .unwrap();
    let show = || {
        user.call("workspace.show", json!({"project": "app", "name": name}))
            .unwrap()
    };
    eventually("the workspace", || show()["state"] != "preparing");
    let shown = show();
    assert_eq!(shown["state"], "ready", "{shown}");
    PathBuf::from(shown["folder"].as_str().unwrap())
}

#[test]
fn an_agent_s_start_of_a_service_outside_its_place_is_held_in_ask() {
    let user = User::with_fake_agent();
    services_file(&user, &listening(&user, "db", 0, &[]));
    project(&user, &[]);
    let (agent, mcp) = root(&user, None);
    set_mode(&user, &agent, "ask");

    let number = held(&mcp.call("services", json!({"action": "start", "name": "db"})));

    let asked = request(&user, number).to_string();
    assert!(asked.contains("outside this agent's place"), "{asked}");
    assert_eq!(show(&user, "db")["state"], "stopped");
}

#[test]
fn an_agent_s_start_of_a_service_in_a_login_s_place_is_refused() {
    let user = User::with_fake_agent();
    let ssh = user.path("home/.ssh");
    std::fs::create_dir_all(&ssh).unwrap();
    services_file(
        &user,
        &format!(
            "[services.db]\nfolder = \"{}\"\nline = \"{}\"\n",
            ssh.display(),
            server(0)
        ),
    );
    project(&user, &[]);
    let (agent, mcp) = root(&user, None);
    set_mode(&user, &agent, "full");

    let answer = mcp.call("services", json!({"action": "start", "name": "db"}));

    assert!(answer.error, "not refused: {}", answer.text);
    assert!(answer.text.contains(".ssh"), "{}", answer.text);
    assert_eq!(service_runs(&user, "db"), 0);
}

#[test]
fn an_agent_s_start_of_a_service_marked_to_ask_is_held_even_when_its_line_alone_would_pass() {
    let user = User::with_fake_agent();
    let app = project(&user, &[]);
    let service = |name: &str, ask: bool| {
        format!(
            "[services.{name}]\nfolder = \"{}\"\nline = \"git status --short\"\nask_before_running = {ask}\n",
            app.display()
        )
    };
    services_file(
        &user,
        &format!("{}{}", service("plain", false), service("asked", true)),
    );
    let (agent, mcp) = root(&user, None);
    set_mode(&user, &agent, "ask");

    done(mcp.call("services", json!({"action": "start", "name": "plain"})));
    let number = held(&mcp.call("services", json!({"action": "start", "name": "asked"})));

    let asked = request(&user, number).to_string();
    assert!(
        asked.contains("the service asked is marked to ask before it runs"),
        "{asked}"
    );
    assert!(!asked.contains("project folder (main)"), "{asked}");
}

#[test]
fn a_need_marked_to_ask_holds_an_agent_s_run_of_the_task() {
    let user = User::with_fake_agent();
    services_file(
        &user,
        &format!(
            "{}{}ask_before_running = true\n",
            listening(&user, "cache", 0, &[]),
            listening(&user, "mongo", 0, &[])
        ),
    );
    project(&user, &["mongo"]);
    user.call(
        "task.add",
        json!({"project": "app", "name": "web", "line": "git status --short", "needs": ["cache"]}),
    )
    .unwrap();
    workspace(&user, "one");
    let (agent, mcp) = root(&user, Some("one"));
    set_mode(&user, &agent, "ask");

    let ran = done(mcp.call("run", json!({"task": "web"})));
    assert!(
        ran.starts_with("started the services it needs: cache\n"),
        "{ran}"
    );
    let number = held(&mcp.call("run", json!({"task": "api"})));

    let asked = request(&user, number).to_string();
    assert!(
        asked.contains("the service mongo is marked to ask before it runs"),
        "{asked}"
    );
    assert_eq!(show(&user, "mongo")["state"], "stopped");
}

#[test]
fn a_need_marked_to_ask_holds_an_agent_s_start_of_the_service_that_needs_it() {
    let user = User::with_fake_agent();
    project(&user, &[]);
    let one = workspace(&user, "one");
    services_file(
        &user,
        &format!(
            "{}ask_before_running = true\n[services.auth]\nfolder = \"{}\"\nline = \"git status --short\"\nneeds = [\"mongo\"]\n",
            listening(&user, "mongo", 0, &[]),
            one.display()
        ),
    );
    let (agent, mcp) = root(&user, Some("one"));
    set_mode(&user, &agent, "ask");

    let number = held(&mcp.call("services", json!({"action": "start", "name": "auth"})));

    let asked = request(&user, number).to_string();
    assert!(
        asked.contains("the service mongo is marked to ask before it runs"),
        "{asked}"
    );
    assert_eq!(show(&user, "mongo")["state"], "stopped");
}

#[test]
fn a_service_an_agent_wrote_started_as_a_need_by_an_ask_agent_is_held() {
    let user = User::with_fake_agent();
    project(&user, &[]);
    workspace(&user, "one");
    let (agent, mcp) = root(&user, Some("one"));
    set_mode(&user, &agent, "full");
    let mongo = folder(&user, "mongo");
    done(mcp.call(
        "services",
        json!({"action": "add", "name": "mongo", "line": server(0), "folder": mongo}),
    ));
    user.call(
        "task.edit",
        json!({"project": "app", "name": "api", "needs": ["mongo"]}),
    )
    .unwrap();
    set_mode(&user, &agent, "ask");

    let number = held(&mcp.call("run", json!({"task": "api"})));

    let asked = request(&user, number).to_string();
    assert!(asked.contains("the service mongo"), "{asked}");
    assert!(asked.contains("outside this agent's place"), "{asked}");
    assert_eq!(show(&user, "mongo")["state"], "stopped");
}

#[test]
fn a_service_the_user_wrote_started_as_a_need_is_not_judged_again() {
    let user = User::with_fake_agent();
    services_file(&user, &listening(&user, "mongo", 0, &[]));
    project(&user, &["mongo"]);
    workspace(&user, "one");
    let (agent, mcp) = root(&user, Some("one"));
    set_mode(&user, &agent, "ask");

    let ran = done(mcp.call("run", json!({"task": "api"})));

    assert!(
        ran.starts_with("started the services it needs: mongo\n"),
        "{ran}"
    );
}

#[test]
fn a_run_stopped_while_its_services_start_starts_nothing_after_them() {
    let user = User::with_fake_agent();
    let ok = user.path("db-ok");
    services_file(&user, &ready_on(&user, "db", &ok));
    project(&user, &[]);
    user.call(
        "task.edit",
        json!({"project": "app", "name": "api", "line": server(0), "needs": ["db"]}),
    )
    .unwrap();
    let (agent, mcp) = root(&user, None);
    set_mode(&user, &agent, "full");
    let watch = user.watch(&[]);

    mcp.call_given_up("run", json!({"task": "api"}), || {
        show(&user, "db")["state"] == "starting"
    });
    std::fs::write(&ok, "").unwrap();
    eventually("db ready", || show(&user, "db")["state"] == "ready");

    let events = watch.within(Duration::from_millis(800));
    let api = events
        .iter()
        .find(|e| e["name"] == "run.started" && e["data"]["name"] == "api");
    assert!(
        api.is_none(),
        "the task ran after its call was stopped: {api:?}"
    );
}

#[test]
fn two_runs_of_a_serving_task_while_its_services_start_start_it_once() {
    let user = User::with_fake_agent();
    let ok = user.path("db-ok");
    services_file(&user, &ready_on(&user, "db", &ok));
    project(&user, &[]);
    user.call(
        "task.edit",
        json!({"project": "app", "name": "api", "line": server(0), "serve": true, "needs": ["db"]}),
    )
    .unwrap();

    let ran: Vec<Value> = std::thread::scope(|scope| {
        let runs: Vec<_> = (0..2)
            .map(|_| {
                scope.spawn(|| {
                    user.call("task.run", json!({"project": "app", "name": "api"}))
                        .unwrap()
                })
            })
            .collect();
        eventually("db starting", || show(&user, "db")["state"] == "starting");
        std::thread::sleep(Duration::from_millis(300));
        std::fs::write(&ok, "").unwrap();
        runs.into_iter().map(|run| run.join().unwrap()).collect()
    });

    assert_eq!(ran[0], ran[1], "one run, joined by the other");
    assert_eq!(task_runs(&user, "api"), 1);
}

/// The fake server, started by hand outside Flottille: its process and its address.
fn by_hand() -> (std::process::Child, String) {
    let mut by_hand = Command::new(common::fake_server())
        .args(["--listen", "0"])
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut said = String::new();
    BufReader::new(by_hand.stdout.take().unwrap())
        .read_line(&mut said)
        .unwrap();
    let address = said
        .trim()
        .strip_prefix("listening on ")
        .unwrap()
        .to_owned();
    (by_hand, address)
}

#[test]
fn a_service_that_ran_outside_and_stopped_is_shown_stopped() {
    let user = User::new();
    let (mut by_hand, address) = by_hand();
    services_file(
        &user,
        &format!(
            "[services.db]\nfolder = \"{}\"\nline = \"{}\"\nready = {{ url = \"{address}\" }}\n",
            folder(&user, "db").display(),
            server(0)
        ),
    );
    let started = user.call("service.start", json!({"name": "db"})).unwrap();
    assert_eq!(started["service"]["state"], "outside", "{started}");

    let _ = by_hand.kill();
    let _ = by_hand.wait();

    assert_eq!(show(&user, "db")["state"], "stopped");
    let listed = user.call("service.list", json!({})).unwrap();
    assert_eq!(listed["services"][0]["state"], "stopped", "{listed}");
}

#[test]
fn two_starts_at_once_start_one_instance_since_the_second_waits_for_the_first() {
    let user = User::new();
    let marks = user.path("marks");
    std::fs::create_dir_all(&marks).unwrap();
    // Its first probe holds until the test releases it; it never answers.
    let probe = marks.join("probe.sh");
    std::fs::write(
        &probe,
        format!(
            "if [ ! -e {m}/probing ]; then\n  touch {m}/probing\n  while [ ! -e {m}/release ]; do sleep 0.05; done\nfi\nexit 1\n",
            m = marks.display()
        ),
    )
    .unwrap();
    let serve = marks.join("serve.sh");
    std::fs::write(
        &serve,
        format!(
            "echo started >> {}/starts.txt\nexec {} --listen 0\n",
            marks.display(),
            common::fake_server().display()
        ),
    )
    .unwrap();
    services_file(
        &user,
        &format!(
            "[services.db]\nfolder = \"{}\"\nline = \"sh {}\"\nready = {{ command = \"sh {}\" }}\n",
            folder(&user, "db").display(),
            serve.display(),
            probe.display()
        ),
    );

    std::thread::scope(|scope| {
        let first = scope.spawn(|| user.call("service.start", json!({"name": "db"})).unwrap());
        eventually("the first probe", || marks.join("probing").exists());
        let second = scope.spawn(|| user.call("service.start", json!({"name": "db"})).unwrap());
        std::thread::sleep(Duration::from_millis(200));
        std::fs::write(marks.join("release"), "").unwrap();
        first.join().unwrap();
        second.join().unwrap();
    });

    eventually("the start", || marks.join("starts.txt").exists());
    std::thread::sleep(Duration::from_millis(300));
    let starts = std::fs::read_to_string(marks.join("starts.txt")).unwrap();
    assert_eq!(starts.lines().count(), 1, "{starts}");
}

#[test]
fn a_setup_step_running_a_task_starts_the_services_it_needs() {
    let user = User::with_fake_agent();
    services_file(&user, &listening(&user, "db", 0, &[]));
    project(&user, &["db"]);
    user.call(
        "setup.add",
        json!({"project": "app", "step": {"task": "api"}}),
    )
    .unwrap();

    workspace(&user, "one");

    assert_eq!(show(&user, "db")["state"], "ready");
}

#[test]
fn a_setup_step_whose_service_fails_fails_naming_it() {
    let user = User::with_fake_agent();
    services_file(
        &user,
        &format!(
            "[services.db]\nfolder = \"{}\"\nline = \"{} --print 'port 27017 is already in use' --exit 1\"\nready = {{ line = \"listening on\" }}\n",
            folder(&user, "db").display(),
            common::fake_server().display()
        ),
    );
    project(&user, &["db"]);
    user.call(
        "setup.add",
        json!({"project": "app", "step": {"task": "api"}}),
    )
    .unwrap();

    user.call("workspace.create", json!({"project": "app", "name": "one"}))
        .unwrap();
    let show_one = || {
        user.call("workspace.show", json!({"project": "app", "name": "one"}))
            .unwrap()
    };
    eventually("the setup's end", || show_one()["state"] != "preparing");

    let shown = show_one();
    assert_eq!(shown["state"], "failed", "{shown}");
    let said = shown.to_string();
    assert!(said.contains("the service db failed"), "{said}");
    assert!(said.contains("port 27017 is already in use"), "{said}");
}

#[test]
fn a_restart_of_a_task_starts_the_services_it_needs() {
    let user = User::with_fake_agent();
    services_file(&user, &listening(&user, "db", 0, &[]));
    project(&user, &[]);
    user.call(
        "task.edit",
        json!({"project": "app", "name": "api", "line": server(0), "serve": true, "needs": ["db"]}),
    )
    .unwrap();
    let run = user
        .call("task.run", json!({"project": "app", "name": "api"}))
        .unwrap();
    // The task runs and needs it: stopping it is said, then forced.
    user.call("service.stop", json!({"name": "db", "force": true}))
        .unwrap();
    eventually("db stopped", || show(&user, "db")["state"] == "stopped");

    user.call("run.restart", json!({"run": run["run"]}))
        .unwrap();

    assert_eq!(show(&user, "db")["state"], "ready");
}

#[test]
fn a_held_run_says_the_services_it_starts() {
    let user = User::with_fake_agent();
    services_file(&user, &listening(&user, "db", 0, &[]));
    project(&user, &["db"]);
    let (agent, mcp) = root(&user, None);
    set_mode(&user, &agent, "ask");

    let number = held(&mcp.call("run", json!({"task": "api"})));

    let says = request(&user, number)["says"].to_string();
    assert!(says.contains("the service db"), "{says}");
    assert!(says.contains(&server(0)), "{says}");
    assert!(
        says.contains(&folder(&user, "db").display().to_string()),
        "{says}"
    );
}

#[test]
fn a_service_started_meanwhile_voids_no_allow_of_what_needs_it() {
    let user = User::with_fake_agent();
    services_file(
        &user,
        &format!(
            "{}{}",
            listening(&user, "db", 0, &[]),
            listening(&user, "auth", 0, &["db"])
        ),
    );
    project(&user, &["db"]);
    user.call(
        "setup.add",
        json!({"project": "app", "step": {"task": "api"}}),
    )
    .unwrap();
    let (agent, mcp) = root(&user, None);
    set_mode(&user, &agent, "ask");
    let start = held(&mcp.call("services", json!({"action": "start", "name": "auth"})));
    let create = held(&mcp.call("workspace", json!({"action": "create", "name": "one"})));
    for number in [start, create] {
        let says = request(&user, number)["says"].to_string();
        assert!(says.contains("the service db"), "{says}");
    }

    // Another session starts it before the user answers: each call does less.
    user.call("service.start", json!({"name": "db"})).unwrap();
    eventually("db", || show(&user, "db")["state"] == "ready");
    for number in [start, create] {
        user.call("approval.approve", json!({"number": number}))
            .unwrap();
        let path = user.path("state/flottille/flottille.db");
        let answer = || {
            flottille_core::store::Store::open_read_only(&path)
                .unwrap()
                .delivery(&format!("approval-{number}"))
                .unwrap()
        };
        eventually("the answer", || answer().is_some());
        let body = answer().unwrap().body;
        assert!(body.contains("and Flottille has now done it"), "{body}");
    }
}

#[test]
fn an_agent_s_stop_of_a_service_that_does_not_run_is_refused_at_once() {
    let user = User::with_fake_agent();
    services_file(&user, &listening(&user, "db", 0, &[]));
    project(&user, &[]);
    let (_, mcp) = root(&user, None);

    let answer = mcp.call("services", json!({"action": "stop", "name": "db"}));

    assert!(answer.error, "not refused: {}", answer.text);
    assert!(answer.text.contains("not running"), "{}", answer.text);
    assert!(
        user.call("approval.list", json!({})).unwrap()["requests"]
            .as_array()
            .unwrap()
            .is_empty()
    );
}

#[test]
fn a_service_an_agent_wrote_seen_outside_then_stopped_is_judged_when_an_ask_agent_s_run_needs_it() {
    let user = User::with_fake_agent();
    project(&user, &[]);
    workspace(&user, "one");
    let (agent, mcp) = root(&user, Some("one"));
    set_mode(&user, &agent, "full");
    let (mut by_hand, address) = by_hand();
    let mongo = folder(&user, "mongo");
    done(mcp.call(
        "services",
        json!({"action": "add", "name": "mongo", "line": server(0), "folder": mongo,
            "ready": {"url": address}}),
    ));
    done(mcp.call("services", json!({"action": "start", "name": "mongo"})));
    assert_eq!(show(&user, "mongo")["state"], "outside");
    user.call(
        "task.edit",
        json!({"project": "app", "name": "api", "needs": ["mongo"]}),
    )
    .unwrap();
    set_mode(&user, &agent, "ask");
    let _ = by_hand.kill();
    let _ = by_hand.wait();

    let number = held(&mcp.call("run", json!({"task": "api"})));

    let asked = request(&user, number).to_string();
    assert!(asked.contains("the service mongo"), "{asked}");
    assert!(asked.contains("outside this agent's place"), "{asked}");
    assert_eq!(service_runs(&user, "mongo"), 0);
}

#[test]
fn a_service_that_stops_between_the_judgement_of_an_agent_s_run_and_its_start_is_refused() {
    let user = User::with_fake_agent();
    let ok = user.path("slow-ok");
    services_file(
        &user,
        &format!(
            "{}{}",
            listening(&user, "db", 0, &[]),
            ready_on(&user, "slow", &ok)
        ),
    );
    project(&user, &[]);
    user.call(
        "task.edit",
        json!({"project": "app", "name": "api", "line": server(0), "serve": true,
            "needs": ["db", "slow"]}),
    )
    .unwrap();
    user.call("service.start", json!({"name": "db"})).unwrap();
    let (agent, mcp) = root(&user, None);
    set_mode(&user, &agent, "full");

    let (first, second) = std::thread::scope(|scope| {
        // The first holds the task's lock while slow starts; the second is judged with db and
        // slow running, then waits for it.
        let first = scope.spawn(|| mcp.call("run", json!({"task": "api"})));
        eventually("slow starting", || {
            show(&user, "slow")["state"] == "starting"
        });
        let second = scope.spawn(|| mcp.call("run", json!({"task": "api"})));
        std::thread::sleep(Duration::from_millis(500));
        user.call("service.stop", json!({"name": "db"})).unwrap();
        eventually("db stopped", || show(&user, "db")["state"] == "stopped");
        user.call("service.stop", json!({"name": "slow"})).unwrap();
        std::fs::write(&ok, "").unwrap();
        (first.join().unwrap(), second.join().unwrap())
    });

    assert!(first.error, "the first ran: {}", first.text);
    assert!(second.error, "the second ran: {}", second.text);
    assert!(
        second
            .text
            .contains("the service db stopped since the call was judged"),
        "{}",
        second.text
    );
    assert_eq!(service_runs(&user, "db"), 0);
}

#[test]
fn a_list_of_the_services_runs_none_of_their_commands() {
    let user = User::new();
    let marks = user.path("marks");
    std::fs::create_dir_all(&marks).unwrap();
    let marker = marks.join("probed");
    let probe = marks.join("probe.sh");
    std::fs::write(&probe, format!("touch {}\nexit 0\n", marker.display())).unwrap();
    services_file(
        &user,
        &format!(
            "[services.db]\nfolder = \"{}\"\nline = \"{}\"\nready = {{ command = \"sh {}\" }}\n",
            folder(&user, "db").display(),
            server(0),
            probe.display()
        ),
    );
    let started = user.call("service.start", json!({"name": "db"})).unwrap();
    assert_eq!(started["service"]["state"], "outside", "{started}");
    std::fs::remove_file(&marker).unwrap();

    user.call("service.list", json!({})).unwrap();
    show(&user, "db");

    assert!(!marker.exists(), "a list ran the service's ready command");
}

/// A root agent in `one` that wrote the service mongo in Full, which the task api needs and a
/// setup step runs.
fn agent_s_mongo_for_a_setup(user: &User) -> (String, Mcp) {
    project(user, &[]);
    workspace(user, "one");
    let (agent, mcp) = root(user, Some("one"));
    set_mode(user, &agent, "full");
    let mongo = folder(user, "mongo");
    done(mcp.call(
        "services",
        json!({"action": "add", "name": "mongo", "line": server(0), "folder": mongo}),
    ));
    user.call(
        "task.edit",
        json!({"project": "app", "name": "api", "needs": ["mongo"]}),
    )
    .unwrap();
    user.call(
        "setup.add",
        json!({"project": "app", "step": {"task": "api"}}),
    )
    .unwrap();
    (agent, mcp)
}

#[test]
fn a_setup_step_whose_task_needs_an_agent_s_service_with_a_refused_line_is_refused() {
    let user = User::with_fake_agent();
    let (_, mcp) = agent_s_mongo_for_a_setup(&user);
    let ssh = user.path("home/.ssh");
    std::fs::create_dir_all(&ssh).unwrap();
    let file = user.path("config/flottille/services.toml");
    let text = std::fs::read_to_string(&file).unwrap();
    let mongo = folder(&user, "mongo").display().to_string();
    std::fs::write(&file, text.replace(&mongo, &ssh.display().to_string())).unwrap();

    let answer = mcp.call("workspace", json!({"action": "create", "name": "two"}));

    assert!(answer.error, "not refused: {}", answer.text);
    assert!(answer.text.contains(".ssh"), "{}", answer.text);
    assert!(answer.text.contains("the service mongo"), "{}", answer.text);
}

#[test]
fn a_setup_step_whose_task_needs_an_agent_s_service_is_held_naming_it_in_ask() {
    let user = User::with_fake_agent();
    let (agent, mcp) = agent_s_mongo_for_a_setup(&user);
    set_mode(&user, &agent, "ask");

    let number = held(&mcp.call("workspace", json!({"action": "create", "name": "two"})));

    let asked = request(&user, number);
    let reasons = asked["reasons"].to_string();
    assert!(reasons.contains("the service mongo"), "{asked}");
    assert!(reasons.contains("outside this agent's place"), "{asked}");
    let says = asked["says"].to_string();
    assert!(says.contains("the service mongo"), "{says}");
}

// What a daemon that was killed left, and what a running task needs (#1006, #1005).

/// A loopback port nothing listens on now.
fn free_port() -> u16 {
    std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port()
}

/// A service whose server starts a child in its session (`--child`), the child listening on
/// `port`, ready once its address answers.
fn with_a_child(user: &User, name: &str, port: u16) -> String {
    format!(
        "[services.{name}]\nfolder = \"{}\"\nline = \"{} --child --listen {port}\"\nready = {{ url = \"http://127.0.0.1:{port}\" }}\n",
        folder(user, name).display(),
        common::fake_server().display()
    )
}

/// The pid a `--child` server printed after `what`, `leader` or `child`.
fn printed_pid(user: &User, name: &str, what: &str) -> u32 {
    let found = std::cell::Cell::new(None);
    eventually(&format!("{name}'s {what}"), || {
        let output = user.call("service.output", json!({"name": name})).unwrap();
        found.set(output["output"].as_str().unwrap().lines().find_map(|line| {
            line.strip_prefix(&format!("{what} "))
                .and_then(|pid| pid.parse().ok())
        }));
        found.get().is_some()
    });
    found.get().unwrap()
}

fn kill(pid: u32) {
    // SAFETY: kill has no memory precondition.
    unsafe { libc::kill(pid as i32, libc::SIGKILL) };
}

fn alive(pid: u32) -> bool {
    // A zombie runs nothing.
    match std::fs::read_to_string(format!("/proc/{pid}/stat")) {
        Ok(stat) => !stat
            .rsplit_once(')')
            .unwrap()
            .1
            .trim_start()
            .starts_with('Z'),
        Err(_) => false,
    }
}

/// When the process started, in clock ticks since boot (field 22 of `/proc/<pid>/stat`): what a
/// pid taken by another program later does not share.
fn started_at(pid: u32) -> Option<u64> {
    let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    stat.rsplit_once(')')?
        .1
        .split_whitespace()
        .nth(19)?
        .parse()
        .ok()
}

/// Kills what a failing test would leave running: a process that is still the one it was, never
/// one that took its pid after it ended.
struct Left(Vec<(u32, Option<u64>)>);

fn left(pids: &[u32]) -> Left {
    Left(pids.iter().map(|pid| (*pid, started_at(*pid))).collect())
}

impl Drop for Left {
    fn drop(&mut self) {
        for (pid, started) in &self.0 {
            if started.is_some() && started_at(*pid) == *started && alive(*pid) {
                kill(*pid);
            }
        }
    }
}

/// Kills the daemon as a crash would, waits until it is gone, then kills `leader`: what it
/// started in its session goes on, nobody's.
fn killed_daemon_and(user: &User, leader: u32) {
    let daemon = user.status()["pid"].as_u64().unwrap() as u32;
    kill(daemon);
    eventually("the daemon is gone", || !alive(daemon));
    kill(leader);
    eventually("the leader is gone", || !alive(leader));
}

/// Every prompt the fake agent was sent, oldest first.
fn prompts(user: &User) -> Vec<String> {
    user.received_requests("session/prompt")
        .iter()
        .map(|p| {
            p["params"]["prompt"][0]["text"]
                .as_str()
                .unwrap()
                .to_owned()
        })
        .collect()
}

/// The prompts holding every one of `parts`, once one was sent within `seconds`.
fn prompted_within(user: &User, seconds: u64, parts: &[&str]) -> Vec<String> {
    let deadline = Instant::now() + Duration::from_secs(seconds);
    loop {
        let found: Vec<String> = prompts(user)
            .into_iter()
            .filter(|p| parts.iter().all(|part| p.contains(part)))
            .collect();
        if !found.is_empty() {
            return found;
        }
        assert!(
            Instant::now() < deadline,
            "no prompt with {parts:?} in {:?}",
            prompts(user)
        );
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// The run id an answer of `run` starts with, after the services it started.
fn run_of(answer: &str) -> String {
    answer
        .lines()
        .find_map(|line| line.strip_prefix("run "))
        .and_then(|rest| rest.split(':').next())
        .unwrap_or_else(|| panic!("no run in {answer}"))
        .to_owned()
}

/// The task `api` keeps running (a server) and needs `needs`.
fn serving_api(user: &User, needs: &[&str]) {
    user.call(
        "task.edit",
        json!({"project": "app", "name": "api", "line": server(0), "serve": true, "needs": needs}),
    )
    .unwrap();
}

#[test]
fn a_service_left_by_a_daemon_that_was_killed_is_ended_and_started_again() {
    let user = User::new();
    let port = free_port();
    services_file(&user, &with_a_child(&user, "db", port));
    project(&user, &["db"]);
    let started = user.call("service.start", json!({"name": "db"})).unwrap();
    assert_eq!(started["started"], json!(["db"]), "{started}");
    let (leader, child) = (
        printed_pid(&user, "db", "leader"),
        printed_pid(&user, "db", "child"),
    );
    let _left = left(&[leader, child]);
    let address = format!("http://127.0.0.1:{port}");
    eventually("db answers", || answers(&address));

    // The daemon dies without stopping it, then the server's leader: its child still listens,
    // in the session the run started.
    killed_daemon_and(&user, leader);
    assert!(alive(child) && answers(&address));
    user.call("task.run", json!({"project": "app", "name": "api"}))
        .unwrap();

    assert!(!alive(child), "the child the killed daemon left still runs");
    let shown = show(&user, "db");
    assert_eq!(shown["state"], "ready", "started, not outside: {shown}");
    assert_eq!(service_runs(&user, "db"), 1);
}

/// This machine's boot, as the daemon records it with each run process.
fn this_boot() -> String {
    std::fs::read_to_string("/proc/sys/kernel/random/boot_id")
        .unwrap()
        .trim()
        .to_owned()
}

/// The process's start, in clock ticks after boot.
fn start_ticks(pid: u32) -> u64 {
    let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).unwrap();
    let fields: Vec<&str> = stat
        .rsplit_once(')')
        .unwrap()
        .1
        .split_whitespace()
        .collect();
    fields[19].parse().unwrap()
}

/// `line` run by `sh` in a session of its own, with `env` added: its pid, which is its session's.
fn in_a_session(line: &str, env: &[(&str, &str)]) -> std::process::Child {
    let mut command = Command::new("sh");
    command
        .args(["-c", line])
        .envs(env.iter().copied())
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    // SAFETY: setsid is async-signal-safe, which is all a pre_exec closure may call.
    unsafe {
        std::os::unix::process::CommandExt::pre_exec(&mut command, || {
            if libc::setsid() == -1 {
                return Err(std::io::Error::last_os_error());
            }
            Ok(())
        })
    };
    command.spawn().unwrap()
}

/// Kills the daemon as a crash would, writes the record of a run process into its store, as a
/// daemon that died leaves it, then starts it again and waits until it settled the records.
fn started_again_with_a_record(user: &User, pid: u32, started: u64, run: &str, boot: &str) {
    let daemon = user.status()["pid"].as_u64().unwrap() as u32;
    kill(daemon);
    eventually("the daemon is gone", || !alive(daemon));
    let store = rusqlite::Connection::open(user.path("state/flottille/flottille.db")).unwrap();
    store
        .execute(
            "INSERT INTO run_processes (pid, started, run, boot) VALUES (?1, ?2, ?3, ?4)",
            rusqlite::params![pid, started, run, boot],
        )
        .unwrap();
    drop(store);
    user.status();
    eventually("the records settled", || {
        let store = rusqlite::Connection::open(user.path("state/flottille/flottille.db")).unwrap();
        store
            .query_row("SELECT count(*) FROM run_processes", [], |row| {
                row.get::<_, i64>(0)
            })
            .unwrap()
            == 0
    });
}

#[test]
fn a_session_with_a_recorded_sid_that_is_not_ours_stays_alive() {
    let user = User::new();
    user.status();
    // A program of the user's own, started by its desktop in a session whose leader is gone.
    let mut leader = in_a_session("sleep 60 & echo $!", &[]);
    let session = leader.id();
    let mut line = String::new();
    BufReader::new(leader.stdout.take().unwrap())
        .read_line(&mut line)
        .unwrap();
    let program: u32 = line.trim().parse().unwrap();
    let _left = left(&[program]);
    leader.wait().unwrap();
    assert!(alive(program));

    // A record of a run whose leader had the pid of that session's, from this boot.
    started_again_with_a_record(&user, session, 0, "r1", &this_boot());

    assert!(alive(program), "the user's own program was killed");
}

#[test]
fn records_of_another_boot_are_dropped_unsignalled() {
    let user = User::new();
    user.status();
    // Everything of a leftover run, its marker and start included, but its boot.
    let mut process = in_a_session("exec sleep 60", &[("FLOTTILLE_RUN", "r1")]);
    let pid = process.id();
    let _left = left(&[pid]);

    started_again_with_a_record(&user, pid, start_ticks(pid), "r1", "another-boot");

    assert!(alive(pid), "a process of another boot's record was killed");
    let _ = process.kill();
    let _ = process.wait();
}

/// A process left alone in a session of its own, with `env`, the session's leader gone: the
/// session's id, the leader's start, and the process's pid.
fn left_in_a_session(env: &[(&str, &str)]) -> (u32, u64, u32) {
    let mut leader = in_a_session("sleep 60 & echo $!", env);
    let session = leader.id();
    let started = start_ticks(session);
    let mut line = String::new();
    BufReader::new(leader.stdout.take().unwrap())
        .read_line(&mut line)
        .unwrap();
    leader.wait().unwrap();
    (session, started, line.trim().parse().unwrap())
}

#[test]
fn a_member_marked_with_another_run_is_not_ended() {
    let user = User::new();
    user.status();
    // Started by the run r2, in a session whose leader had the pid r1's leader had.
    let (session, started, member) = left_in_a_session(&[("FLOTTILLE_RUN", "r2")]);
    let _left = left(&[member]);
    assert!(alive(member));

    started_again_with_a_record(&user, session, started, "r1", &this_boot());

    assert!(alive(member), "a process of another run was killed");
}

#[test]
fn a_marked_member_started_before_the_recorded_leader_is_not_ended() {
    let user = User::new();
    user.status();
    let (session, _, member) = left_in_a_session(&[("FLOTTILLE_RUN", "r1")]);
    let _left = left(&[member]);
    assert!(alive(member));

    // The recorded leader started after it: it is not what that leader started.
    started_again_with_a_record(&user, session, start_ticks(member) + 1, "r1", &this_boot());

    assert!(
        alive(member),
        "a process older than the recorded leader was killed"
    );
}

#[test]
fn a_resumed_setup_step_starts_its_services_after_the_leftovers_are_ended() {
    let user = User::with_fake_agent();
    let port = free_port();
    services_file(&user, &with_a_child(&user, "db", port));
    project(&user, &["db"]);
    // The step runs a while: the daemon is killed while the workspace is being prepared.
    user.call(
        "task.edit",
        json!({"project": "app", "name": "api",
            "line": format!("{} --wait 3000 --exit 0", common::fake_server().display())}),
    )
    .unwrap();
    user.call(
        "setup.add",
        json!({"project": "app", "step": {"task": "api"}}),
    )
    .unwrap();
    user.call("service.start", json!({"name": "db"})).unwrap();
    let (leader, child) = (
        printed_pid(&user, "db", "leader"),
        printed_pid(&user, "db", "child"),
    );
    let _left = left(&[leader, child]);
    eventually("db answers", || {
        answers(&format!("http://127.0.0.1:{port}"))
    });
    user.call("workspace.create", json!({"project": "app", "name": "one"}))
        .unwrap();

    killed_daemon_and(&user, leader);
    let show_one = || {
        user.call("workspace.show", json!({"project": "app", "name": "one"}))
            .unwrap()
    };
    eventually("the setup's end", || show_one()["state"] != "preparing");

    assert_eq!(show_one()["state"], "ready", "{}", show_one());
    assert!(!alive(child), "the child the killed daemon left still runs");
    let shown = show(&user, "db");
    assert_eq!(shown["state"], "ready", "started, not outside: {shown}");
    assert_eq!(service_runs(&user, "db"), 1);
}

#[test]
fn a_task_s_agent_is_told_when_a_service_it_needs_stops() {
    let user = User::with_fake_agent().with_env("FLOTTILLE_TEST_FOLLOW_MS", "200");
    let port = free_port();
    services_file(&user, &with_a_child(&user, "db", port));
    project(&user, &[]);
    serving_api(&user, &["db"]);
    let (agent, mcp) = root(&user, None);
    set_mode(&user, &agent, "full");
    let run = run_of(&done(mcp.call("run", json!({"task": "api"}))));
    let (leader, child) = (
        printed_pid(&user, "db", "leader"),
        printed_pid(&user, "db", "child"),
    );
    let _left = left(&[leader, child]);

    // The service ends on its own, not by the user's hand.
    kill(leader);

    let told = prompted_within(
        &user,
        20,
        &[
            "[flottille:service-stopped]",
            "db, which api needs, stopped",
        ],
    );
    assert!(told[0].contains(&run), "{told:?}");
    let status = done(mcp.call("run_status", json!({"run": run})));
    assert!(status.contains("needs db, stopped"), "{status}");
    let listed = user
        .call("run.list", json!({"tree": agent}))
        .unwrap()
        .to_string();
    assert!(listed.contains("\"needs_stopped\":[\"db\"]"), "{listed}");
    // Told once, after many more turns of the follower than one.
    std::thread::sleep(Duration::from_secs(2));
    let all = prompted_within(&user, 1, &["[flottille:service-stopped]"]);
    assert_eq!(all.len(), 1, "{all:?}");
}

#[test]
fn a_service_goes_on_when_the_run_that_started_it_is_stopped() {
    let user = User::with_fake_agent();
    services_file(&user, &listening(&user, "db", 0, &[]));
    project(&user, &[]);
    serving_api(&user, &["db"]);
    let (agent, mcp) = root(&user, None);
    set_mode(&user, &agent, "full");
    let run = run_of(&done(mcp.call("run", json!({"task": "api"}))));
    let address = address(&user, "db");

    done(mcp.call("run_status", json!({"run": run, "action": "stop"})));

    assert!(answers(&address), "the service was ended with the run");
    assert_eq!(service_runs(&user, "db"), 1);
}

#[test]
fn an_outside_service_that_stops_answering_is_said_to_what_needs_it() {
    let user = User::with_fake_agent().with_env("FLOTTILLE_TEST_FOLLOW_MS", "200");
    let (mut outside, address) = by_hand();
    services_file(
        &user,
        &format!(
            "[services.db]\nfolder = \"{}\"\nline = \"{}\"\nready = {{ url = \"{address}\" }}\n",
            folder(&user, "db").display(),
            server(0)
        ),
    );
    project(&user, &[]);
    serving_api(&user, &["db"]);
    let (agent, mcp) = root(&user, None);
    set_mode(&user, &agent, "full");
    let run = run_of(&done(mcp.call("run", json!({"task": "api"}))));
    assert_eq!(show(&user, "db")["state"], "outside");

    let _ = outside.kill();
    let _ = outside.wait();

    // Tried at every turn of the follower (15 s, 200 ms here), then told once.
    let told = prompted_within(
        &user,
        5,
        &[
            "[flottille:service-stopped]",
            "db, which api needs, stopped",
        ],
    );
    assert!(told[0].contains(&run), "{told:?}");
    let status = done(mcp.call("run_status", json!({"run": run})));
    assert!(status.contains("needs db, stopped"), "{status}");
    std::thread::sleep(Duration::from_secs(2));
    let all = prompted_within(&user, 1, &["[flottille:service-stopped]"]);
    assert_eq!(all.len(), 1, "{all:?}");
}

#[test]
fn an_outside_service_that_answers_again_is_said_back() {
    let user = User::with_fake_agent().with_env("FLOTTILLE_TEST_FOLLOW_MS", "200");
    // Ended with the test, whatever fails before it is killed by hand.
    let (outside, address) = by_hand();
    let mut outside = Ended(outside);
    services_file(
        &user,
        &format!(
            "[services.db]\nfolder = \"{}\"\nline = \"{}\"\nready = {{ url = \"{address}\" }}\n",
            folder(&user, "db").display(),
            server(0)
        ),
    );
    project(&user, &[]);
    serving_api(&user, &["db"]);
    let (agent, mcp) = root(&user, None);
    set_mode(&user, &agent, "full");
    let run = run_of(&done(mcp.call("run", json!({"task": "api"}))));
    let _ = outside.0.kill();
    let _ = outside.0.wait();
    prompted_within(&user, 5, &["[flottille:service-stopped]"]);

    // The user starts their own again, at the same address.
    let port = address.rsplit_once(':').unwrap().1;
    let _again = Ended(
        Command::new(common::fake_server())
            .args(["--listen", port])
            .stdout(Stdio::null())
            .spawn()
            .unwrap(),
    );

    let told = prompted_within(
        &user,
        5,
        &[
            "[flottille:service-back]",
            "db, which api needs, runs again",
        ],
    );
    assert!(told[0].contains(&run), "{told:?}");
    assert_eq!(show(&user, "db")["state"], "outside");
    let status = done(mcp.call("run_status", json!({"run": run})));
    assert!(!status.contains("needs db, stopped"), "{status}");
    std::thread::sleep(Duration::from_secs(2));
    let all = prompted_within(&user, 1, &["[flottille:service-back]"]);
    assert_eq!(all.len(), 1, "{all:?}");
}

#[test]
fn a_service_that_flaps_leaves_the_agent_told_its_last_state() {
    let user = User::with_fake_agent().with_env("FLOTTILLE_TEST_FOLLOW_MS", "200");
    // The agent's turn lasts until the test says so: nothing it is told is read before.
    user.fake_script(json!({"turns": [
        {"when": "hello", "times": 1, "do": [{"hold": "release"}]}
    ]}));
    let (outside, address) = by_hand();
    let mut outside = Ended(outside);
    services_file(
        &user,
        &format!(
            "[services.db]\nfolder = \"{}\"\nline = \"{}\"\nready = {{ url = \"{address}\" }}\n",
            folder(&user, "db").display(),
            server(0)
        ),
    );
    project(&user, &[]);
    serving_api(&user, &["db"]);
    let (agent, mcp) = root(&user, None);
    set_mode(&user, &agent, "full");
    let run = run_of(&done(mcp.call("run", json!({"task": "api"}))));
    // Asked of the daemon, not of the agent's tools: a tool's answer would carry what waits.
    let stopped = || {
        user.call("run.list", json!({"tree": agent}))
            .unwrap()
            .to_string()
            .contains("\"needs_stopped\":[\"db\"]")
    };

    // Stopped, back, stopped again, all in the one turn.
    let _ = outside.0.kill();
    let _ = outside.0.wait();
    eventually("db seen stopped", stopped);
    let port = address.rsplit_once(':').unwrap().1;
    let mut again = Ended(
        Command::new(common::fake_server())
            .args(["--listen", port])
            .stdout(Stdio::null())
            .spawn()
            .unwrap(),
    );
    eventually("db seen back", || !stopped());
    let _ = again.0.kill();
    let _ = again.0.wait();
    eventually("db seen stopped again", stopped);

    std::fs::write(user.path("fake/release"), "").unwrap();
    let told = prompted_within(&user, 10, &["[flottille:service-stopped]"]);
    assert!(told[0].contains(&run), "{told:?}");
    std::thread::sleep(Duration::from_secs(2));
    let all = prompts(&user).join("\n");
    assert_eq!(
        all.matches("[flottille:service-stopped]").count(),
        1,
        "{all}"
    );
    assert_eq!(all.matches("[flottille:service-back]").count(), 0, "{all}");
}

/// A child of the test's, killed and waited for when the test ends, passed or not.
struct Ended(std::process::Child);

impl Drop for Ended {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// The error the daemon answers `method` with, whole.
fn error_of(user: &User, method: &str, params: Value) -> Value {
    let mut stream =
        std::os::unix::net::UnixStream::connect(user.path("runtime/flottille/daemon.sock"))
            .unwrap();
    let request = json!({"id": "1", "method": method, "params": params});
    std::io::Write::write_all(&mut stream, format!("{request}\n").as_bytes()).unwrap();
    let answer: Value = serde_json::from_str(&common::read_line_patiently(stream)).unwrap();
    answer["error"].clone()
}

#[test]
fn a_need_through_another_service_counts() {
    let user = User::new();
    services_file(
        &user,
        &format!(
            "{}{}",
            listening(&user, "mongo", 0, &[]),
            listening(&user, "file", 0, &["mongo"])
        ),
    );
    project(&user, &[]);
    serving_api(&user, &["file"]);
    user.call("task.run", json!({"project": "app", "name": "api"}))
        .unwrap();

    let (code, why) = user
        .call("service.stop", json!({"name": "mongo"}))
        .unwrap_err();

    assert_eq!(code, "needed", "{why}");
    assert!(why.contains("app's api"), "{why}");
    assert!(why.contains("the service file"), "{why}");
    // What needs it, as data too: a client draws it without reading the sentence.
    let error = error_of(&user, "service.stop", json!({"name": "mongo"}));
    assert_eq!(
        error["data"]["needed_by"],
        json!(["app's api", "the service file"]),
        "{error}"
    );
    assert_eq!(show(&user, "mongo")["state"], "ready");
    let now = show(&user, "mongo")["needed_now"].to_string();
    assert!(now.contains("app's api"), "{now}");
    let needed = show(&user, "mongo")["needed_by"].to_string();
    assert!(needed.contains("\"running\":[\"api\"]"), "{needed}");
}

#[test]
fn the_cli_refuses_without_force_and_names_what_needs_it() {
    let user = User::new();
    services_file(&user, &listening(&user, "db", 0, &[]));
    project(&user, &[]);
    serving_api(&user, &["db"]);
    user.call("task.run", json!({"project": "app", "name": "api"}))
        .unwrap();

    let refused = user.run(&["service", "stop", "db"]);

    assert!(!refused.status.success());
    let said = String::from_utf8_lossy(&refused.stderr);
    assert!(
        said.contains("app's api needs it and is running: it goes on without it"),
        "{said}"
    );
    assert!(said.contains("--force"), "{said}");
    assert_eq!(show(&user, "db")["state"], "ready");
    let forced = user.run(&["service", "stop", "db", "--force"]);
    assert!(
        forced.status.success(),
        "{}",
        String::from_utf8_lossy(&forced.stderr)
    );
    assert_eq!(show(&user, "db")["state"], "stopped");
}

#[test]
fn an_agent_stopping_a_service_another_session_s_run_needs_is_held() {
    let user = User::with_fake_agent();
    services_file(&user, &listening(&user, "db", 0, &[]));
    project(&user, &[]);
    serving_api(&user, &["db"]);
    let (runner, runs) = root(&user, None);
    set_mode(&user, &runner, "full");
    done(runs.call("run", json!({"task": "api"})));
    let (other, mcp) = root(&user, None);
    set_mode(&user, &other, "full");

    let number = held(&mcp.call("services", json!({"action": "stop", "name": "db"})));

    let says = request(&user, number)["says"].to_string();
    assert!(
        says.contains("app's api needs it and is running: it goes on without it"),
        "{says}"
    );
    assert_eq!(show(&user, "db")["state"], "ready");
}

#[test]
fn the_agent_running_the_task_is_told_its_service_was_stopped() {
    let user = User::with_fake_agent();
    services_file(&user, &listening(&user, "db", 0, &[]));
    project(&user, &[]);
    serving_api(&user, &["db"]);
    let (agent, mcp) = root(&user, None);
    set_mode(&user, &agent, "full");
    let run = run_of(&done(mcp.call("run", json!({"task": "api"}))));

    user.call("service.stop", json!({"name": "db", "force": true}))
        .unwrap();

    let told = prompted_within(
        &user,
        20,
        &[
            "[flottille:service-stopped]",
            "db, which api needs, was stopped by the user",
        ],
    );
    assert!(told[0].contains(&run), "{told:?}");
    let status = done(mcp.call("run_status", json!({"run": run})));
    assert!(status.contains("needs db, stopped"), "{status}");
}

// What a request names is held to as it was read (#2382).

fn edit_task(user: &User, line: &str) {
    user.call(
        "task.edit",
        json!({"project": "app", "name": "api", "line": line}),
    )
    .unwrap();
}

/// The answer the agent is given once the request is settled.
fn answered(user: &User, number: u64) -> String {
    let path = user.path("state/flottille/flottille.db");
    let answer = || {
        Store::open_read_only(&path)
            .unwrap()
            .delivery(&format!("approval-{number}"))
            .unwrap()
    };
    eventually("the answer", || answer().is_some());
    answer().unwrap().body
}

#[test]
fn the_card_of_a_task_says_its_line() {
    let user = User::with_fake_agent();
    services_file(&user, &listening(&user, "db", 0, &[]));
    project(&user, &["db"]);
    let (agent, mcp) = root(&user, None);
    set_mode(&user, &agent, "ask");

    let run = held(&mcp.call("run", json!({"task": "api"})));
    let start = held(&mcp.call("services", json!({"action": "start", "name": "db"})));

    let card = request(&user, run);
    assert_eq!(
        card["says"][0],
        "It runs the task api: `git status --short` (in the project folder, needs db)",
        "{card}"
    );
    assert!(card["says"][1].to_string().contains(&server(0)), "{card}");
    // Every client shows an action's words in place of the bare name.
    assert_eq!(card["kind"], "action", "{card}");
    let started = request(&user, start)["says"][0].to_string();
    assert!(
        started.contains(&format!("It starts the service db: `{}`", server(0))),
        "{started}"
    );
    let listed = user.run(&["approvals"]);
    let listed = String::from_utf8_lossy(&listed.stdout);
    assert!(listed.contains("`git status --short`"), "{listed}");
}

#[test]
fn a_task_edited_after_the_request_is_not_run_by_its_allow() {
    let user = User::with_fake_agent();
    let app = project(&user, &[]);
    let (agent, mcp) = root(&user, None);
    set_mode(&user, &agent, "ask");

    // By either name of the argument.
    for (key, made) in [("task", "one.txt"), ("command", "two.txt")] {
        edit_task(&user, "git status --short");
        let number = held(&mcp.call("run", json!({key: "api"})));
        edit_task(&user, &format!("touch {made}"));
        approve(&user, number);

        let again = user.asked_again(number);
        assert!(!app.join(made).exists(), "the new line ran");
        assert!(again["says"].to_string().contains(made), "{again}");
        assert!(
            again["reasons"].to_string().contains(
                "what the task api runs (its line, its folder, its variables or what it needs) \
                 changed since the user allowed it"
            ),
            "{again}"
        );

        // Allowed as it is now, it runs, and the agent is told that it changed.
        user.call(
            "approval.approve",
            json!({"number": number, "words": again["words"]}),
        )
        .unwrap();
        let body = answered(&user, number);
        assert!(
            body.contains("as it is now, changed since they first allowed it"),
            "{body}"
        );
        assert!(app.join(made).exists(), "{body}");
    }
}

#[test]
fn a_task_whose_service_was_edited_after_the_request_is_not_run_by_its_allow() {
    let user = User::with_fake_agent();
    // The one it needs through another.
    let services = |wait: u64| {
        services_file(
            &user,
            &format!(
                "{}{}",
                listening(&user, "db", wait, &[]),
                listening(&user, "auth", 0, &["db"])
            ),
        );
    };
    services(0);
    project(&user, &["auth"]);
    let (agent, mcp) = root(&user, None);
    set_mode(&user, &agent, "ask");
    let number = held(&mcp.call("run", json!({"task": "api"})));

    services(1);
    approve(&user, number);

    let again = user.asked_again(number);
    assert!(again["says"].to_string().contains(&server(1)), "{again}");
    assert_eq!(service_runs(&user, "db"), 0);
    assert_eq!(service_runs(&user, "auth"), 0);
}

#[test]
fn a_service_already_up_edited_after_the_request_voids_no_allow_of_what_needs_it() {
    let user = User::with_fake_agent();
    services_file(&user, &listening(&user, "db", 0, &[]));
    project(&user, &["db"]);
    let (agent, mcp) = root(&user, None);
    set_mode(&user, &agent, "ask");
    let number = held(&mcp.call("run", json!({"task": "api"})));

    user.call("service.start", json!({"name": "db"})).unwrap();
    eventually("db", || show(&user, "db")["state"] == "ready");
    services_file(&user, &listening(&user, "db", 1, &[]));
    approve(&user, number);

    let body = answered(&user, number);
    assert!(body.contains("and Flottille has now done it"), "{body}");
    assert_eq!(service_runs(&user, "db"), 1);
}

/// An agent whose task needs the services `db` and `cache`, `up` running if it names one.
fn needs_two(user: &User, up: &str) -> Mcp {
    let both = ["db", "cache"].map(|name| listening(user, name, 0, &[]));
    services_file(user, &both.concat());
    project(user, &["db", "cache"]);
    if !up.is_empty() {
        user.call("service.start", json!({"name": up})).unwrap();
        eventually(up, || show(user, up)["state"] == "ready");
    }
    let (agent, mcp) = root(user, None);
    set_mode(user, &agent, "ask");
    mcp
}

#[test]
fn one_of_two_services_come_up_meanwhile_voids_no_allow_of_what_needs_both() {
    let user = User::with_fake_agent();
    let mcp = needs_two(&user, "");
    let number = held(&mcp.call("run", json!({"task": "api"})));
    assert_eq!(
        request(&user, number)["deed"]["starts"],
        json!(["db", "cache"])
    );

    user.call("service.start", json!({"name": "db"})).unwrap();
    eventually("db", || show(&user, "db")["state"] == "ready");
    approve(&user, number);

    let body = answered(&user, number);
    assert!(body.contains("and Flottille has now done it"), "{body}");
    assert_eq!(service_runs(&user, "db"), 1);
    assert_eq!(service_runs(&user, "cache"), 1);
}

#[test]
fn another_service_now_started_first_is_asked_again() {
    let user = User::with_fake_agent();
    let mcp = needs_two(&user, "cache");
    let number = held(&mcp.call("run", json!({"task": "api"})));
    assert_eq!(request(&user, number)["deed"]["starts"], json!(["db"]));

    // As many as before, and not the same.
    user.call("service.start", json!({"name": "db"})).unwrap();
    eventually("db", || show(&user, "db")["state"] == "ready");
    user.call("service.stop", json!({"name": "cache"})).unwrap();
    eventually("cache stopped", || {
        show(&user, "cache")["state"] == "stopped"
    });
    approve(&user, number);

    let again = user.asked_again(number);
    assert_eq!(again["deed"]["starts"], json!(["cache"]), "{again}");
    assert_eq!(service_runs(&user, "cache"), 0);
}

#[test]
fn a_service_edited_after_the_request_is_not_started_by_its_allow() {
    let user = User::with_fake_agent();
    services_file(&user, &listening(&user, "db", 0, &[]));
    project(&user, &[]);
    let (agent, mcp) = root(&user, None);
    set_mode(&user, &agent, "ask");
    let number = held(&mcp.call("services", json!({"action": "start", "name": "db"})));

    services_file(&user, &listening(&user, "db", 1, &[]));
    approve(&user, number);

    let again = user.asked_again(number);
    assert!(again["says"].to_string().contains(&server(1)), "{again}");
    assert!(
        again["reasons"]
            .to_string()
            .contains("what the service db runs"),
        "{again}"
    );
    assert_eq!(service_runs(&user, "db"), 0);
}

/// There is no "always allow" (`docs/tools.md`).
#[test]
fn the_call_after_an_allowed_one_asks_again_with_the_task_s_line_of_then() {
    let user = User::with_fake_agent();
    let app = project(&user, &[]);
    let (agent, mcp) = root(&user, None);
    set_mode(&user, &agent, "ask");
    let first = held(&mcp.call("run", json!({"task": "api"})));
    approve(&user, first);
    let body = answered(&user, first);
    assert!(body.contains("and Flottille has now done it"), "{body}");

    edit_task(&user, "touch made.txt");
    let second = held(&mcp.call("run", json!({"task": "api"})));

    assert_ne!(first, second);
    let card = request(&user, second);
    assert!(
        card["says"].to_string().contains("touch made.txt"),
        "{card}"
    );
    assert!(!app.join("made.txt").exists());
}

#[test]
fn a_secret_of_a_task_s_line_is_masked_on_its_card_and_its_change_asks_again() {
    let user = User::with_fake_agent();
    let app = project(&user, &[]);
    let (agent, mcp) = root(&user, None);
    set_mode(&user, &agent, "ask");
    let token = |end: &str| format!("ghp_fakefakefakefakefakefakefakefake{end}");
    edit_task(&user, &format!("touch {}", token("0001")));
    let number = held(&mcp.call("run", json!({"task": "api"})));
    let card = request(&user, number).to_string();
    assert!(card.contains("touch [masked]"), "{card}");
    assert!(!card.contains("ghp_"), "{card}");

    edit_task(&user, &format!("touch {}", token("0002")));
    approve(&user, number);

    let again = user.asked_again(number).to_string();
    assert!(!again.contains("ghp_"), "{again}");
    assert!(!app.join(token("0002")).exists(), "the new line ran");
}

#[test]
fn a_task_s_request_of_a_version_that_kept_no_line_is_asked_again() {
    let user = User::with_fake_agent();
    let app = project(&user, &[]);
    edit_task(&user, "touch made.txt");
    let (agent, mcp) = root(&user, None);
    set_mode(&user, &agent, "ask");
    let known = held(&mcp.call("run", json!({"task": "api"})));
    // As 0.7.3 wrote it.
    let mut store = Store::open(&user.path("state/flottille/flottille.db")).unwrap();
    let mut before = store.request(known).unwrap().unwrap();
    before.call_key = None;
    before.kind = flottille_core::approval::Kind::Call;
    before.says = Vec::new();
    before.does = Some(Vec::new());
    before.digest = None;
    let number = store.ask(&before).unwrap().0.number;
    drop(store);

    approve(&user, number);

    let again = user.asked_again(number);
    assert!(
        again["says"].to_string().contains("touch made.txt"),
        "{again}"
    );
    // The clients show its words, not the bare name.
    assert_eq!(again["kind"], "action", "{again}");
    assert!(!app.join("made.txt").exists(), "it ran");
}

#[test]
fn a_setup_s_task_with_a_required_value_has_its_service_judged_in_auto() {
    let user = User::with_fake_agent().with_allowing_judge();
    project(&user, &[]);
    let (agent, mcp) = root(&user, None);
    set_mode(&user, &agent, "full");
    // Only the user's word lets this line run, never the judge's.
    done(mcp.call(
        "services",
        json!({"action": "add", "name": "mongo", "folder": folder(&user, "mongo"),
            "line": "git push --force origin main"}),
    ));
    user.call(
        "task.edit",
        json!({"project": "app", "name": "api", "needs": ["mongo"],
            "params": [{"name": "path", "kind": "string", "pattern": "[a-z.]+", "position": 1}]}),
    )
    .unwrap();
    user.call(
        "setup.add",
        json!({"project": "app", "step": {"task": "api", "params": {"path": "src"}}}),
    )
    .unwrap();
    set_mode(&user, &agent, "auto");

    let number = held(&mcp.call("workspace", json!({"action": "create", "name": "two"})));

    let asked = request(&user, number);
    assert_eq!(asked["class"], "base", "{asked}");
    assert!(
        asked["reasons"].to_string().contains("the service mongo"),
        "{asked}"
    );
}

#[test]
fn a_service_up_at_the_request_and_stopped_since_is_not_started_by_its_allow() {
    let user = User::with_fake_agent();
    services_file(&user, &listening(&user, "db", 0, &[]));
    project(&user, &["db"]);
    user.call("service.start", json!({"name": "db"})).unwrap();
    let (agent, mcp) = root(&user, None);
    set_mode(&user, &agent, "ask");
    let number = held(&mcp.call("run", json!({"task": "api"})));
    let says = request(&user, number)["says"].to_string();
    assert!(!says.contains(&server(0)), "{says}");

    user.call("service.stop", json!({"name": "db"})).unwrap();
    eventually("db stopped", || show(&user, "db")["state"] == "stopped");
    approve(&user, number);

    let again = user.asked_again(number);
    assert!(again["says"].to_string().contains(&server(0)), "{again}");
    assert_eq!(service_runs(&user, "db"), 0);
}

#[test]
fn a_variable_of_the_project_changed_after_the_request_asks_again() {
    let user = User::with_fake_agent();
    let app = project(&user, &[]);
    edit_task(&user, "touch made.txt");
    let (agent, mcp) = root(&user, None);
    set_mode(&user, &agent, "ask");
    let number = held(&mcp.call("run", json!({"task": "api"})));

    let file = user.project_file("app");
    let text = std::fs::read_to_string(&file).unwrap();
    std::fs::write(
        &file,
        format!("{text}\n[variables]\nTARGET = \"elsewhere\"\n"),
    )
    .unwrap();
    approve(&user, number);

    let again = user.asked_again(number);
    assert!(
        again["reasons"].to_string().contains("its variables"),
        "{again}"
    );
    assert!(!app.join("made.txt").exists(), "it ran");
}

#[test]
fn the_card_of_a_task_shows_what_its_line_hides_and_what_it_restarts() {
    let user = User::with_fake_agent();
    project(&user, &[]);
    user.call(
        "task.add",
        json!({"project": "app", "name": "web", "line": "sleep 60", "serve": true}),
    )
    .unwrap();
    user.call(
        "task.edit",
        json!({"project": "app", "name": "api", "line": "touch a\u{202e}b",
            "then": {"restart": ["web"]}}),
    )
    .unwrap();
    let (agent, mcp) = root(&user, None);
    set_mode(&user, &agent, "ask");

    let number = held(&mcp.call("run", json!({"task": "api"})));

    let card = request(&user, number);
    assert_eq!(
        card["says"][0],
        "It runs the task api: `touch a[U+202E]b` (in the project folder); once it exits with 0, \
         it restarts web where it ran",
        "{card}"
    );
}

// What a setup step starts first is held to as it was read (#2391).

fn setup_step(user: &User, step: Value) {
    user.call("setup.add", json!({"project": "app", "step": step}))
        .unwrap();
}

fn workspace_named(user: &User, name: &str) -> Value {
    user.call("workspace.show", json!({"project": "app", "name": name}))
        .unwrap()
}

fn prepared(user: &User, name: &str) -> Value {
    eventually("the setup's end", || {
        workspace_named(user, name)["state"] != "preparing"
    });
    workspace_named(user, name)
}

/// The project's setup: a step that fails until the file it gives is there, then the task `api`,
/// which needs `db`; the workspace `one` made of it, its first step failed.
fn stopped_before_its_task(user: &User) -> PathBuf {
    let ok = user.path("ok");
    setup_step(user, json!({"run": format!("test -e {}", ok.display())}));
    setup_step(user, json!({"task": "api"}));
    user.call("workspace.create", json!({"project": "app", "name": "one"}))
        .unwrap();
    assert_eq!(prepared(user, "one")["state"], "failed");
    ok
}

#[test]
fn a_service_edited_before_a_setup_step_plays_is_not_started() {
    // Its line edited, then a need added.
    for added in [false, true] {
        let user = User::with_fake_agent();
        services_file(&user, &listening(&user, "db", 0, &[]));
        project(&user, if added { &[] } else { &["db"] });
        setup_step(&user, json!({"run": "sleep 3"}));
        setup_step(&user, json!({"task": "api"}));
        user.call("workspace.create", json!({"project": "app", "name": "one"}))
            .unwrap();

        match added {
            true => drop(
                user.call(
                    "task.edit",
                    json!({"project": "app", "name": "api", "needs": ["db"]}),
                )
                .unwrap(),
            ),
            false => services_file(&user, &listening(&user, "db", 1, &[])),
        }

        let shown = prepared(&user, "one");
        assert_eq!(shown["state"], "failed", "{shown}");
        let why = match added {
            true => "the service db was not read when this was allowed",
            false => "the service db changed since this was allowed",
        };
        assert!(shown.to_string().contains(why), "{shown}");
        assert!(
            shown
                .to_string()
                .contains("prepare the workspace again to start it as it is now"),
            "{shown}"
        );
        assert_eq!(service_runs(&user, "db"), 0);

        // Prepared again by the user, it is started as it is now.
        user.call(
            "workspace.prepare",
            json!({"project": "app", "name": "one"}),
        )
        .unwrap();
        let shown = prepared(&user, "one");
        assert_eq!(shown["state"], "ready", "{shown}");
        assert_eq!(service_runs(&user, "db"), 1);
    }
}

#[test]
fn a_service_already_up_edited_before_a_setup_step_plays_fails_nothing() {
    let user = User::with_fake_agent();
    services_file(&user, &listening(&user, "db", 0, &[]));
    project(&user, &["db"]);
    setup_step(&user, json!({"run": "sleep 3"}));
    setup_step(&user, json!({"task": "api"}));
    user.call("workspace.create", json!({"project": "app", "name": "one"}))
        .unwrap();

    user.call("service.start", json!({"name": "db"})).unwrap();
    services_file(&user, &listening(&user, "db", 1, &[]));

    let shown = prepared(&user, "one");
    assert_eq!(shown["state"], "ready", "{shown}");
    assert_eq!(service_runs(&user, "db"), 1);
}

#[test]
fn a_service_up_on_the_card_of_a_creation_and_stopped_before_its_step_is_not_started() {
    let user = User::with_fake_agent();
    services_file(&user, &listening(&user, "db", 0, &[]));
    project(&user, &["db"]);
    setup_step(&user, json!({"run": "sleep 3"}));
    setup_step(&user, json!({"task": "api"}));
    user.call("service.start", json!({"name": "db"})).unwrap();
    let (agent, mcp) = root(&user, None);
    set_mode(&user, &agent, "ask");
    let number = held(&mcp.call("workspace", json!({"action": "create", "name": "one"})));
    let says = request(&user, number)["says"].to_string();
    assert!(!says.contains(&server(0)), "{says}");

    approve(&user, number);
    // Made: what the Allow compares was compared with db up.
    eventually("the workspace", || {
        user.call("workspace.show", json!({"project": "app", "name": "one"}))
            .is_ok()
    });
    user.call("service.stop", json!({"name": "db"})).unwrap();

    let shown = prepared(&user, "one");
    assert_eq!(shown["state"], "failed", "{shown}");
    assert!(
        shown
            .to_string()
            .contains("the service db ran when this was allowed, and stopped since"),
        "{shown}"
    );
    assert_eq!(service_runs(&user, "db"), 0);
}

#[test]
fn the_card_of_a_prepare_says_the_services_its_steps_start() {
    let user = User::with_fake_agent();
    services_file(&user, &listening(&user, "db", 0, &[]));
    project(&user, &["db"]);
    let ok = stopped_before_its_task(&user);
    std::fs::write(ok, "").unwrap();
    let (agent, mcp) = root(&user, None);
    set_mode(&user, &agent, "ask");

    let number = held(&mcp.call("workspace", json!({"action": "prepare", "name": "one"})));

    let says = request(&user, number)["says"].to_string();
    assert!(says.contains("It starts first what it needs"), "{says}");
    assert!(says.contains(&server(0)), "{says}");

    // Edited since, it is asked again, and starts as it was read then.
    services_file(&user, &listening(&user, "db", 1, &[]));
    approve(&user, number);
    let again = user.asked_again(number);
    assert!(again["says"].to_string().contains(&server(1)), "{again}");
    assert_eq!(service_runs(&user, "db"), 0);
    user.call(
        "approval.approve",
        json!({"number": number, "words": again["words"]}),
    )
    .unwrap();
    answered(&user, number);
    let shown = prepared(&user, "one");
    assert_eq!(shown["state"], "ready", "{shown}");
    assert_eq!(service_runs(&user, "db"), 1);
}

#[test]
fn a_prepare_has_the_services_of_its_steps_judged() {
    let user = User::with_fake_agent().with_allowing_judge();
    project(&user, &[]);
    let (agent, mcp) = root(&user, None);
    set_mode(&user, &agent, "full");
    // Only the user's word lets this line run, never the judge's.
    done(mcp.call(
        "services",
        json!({"action": "add", "name": "mongo", "folder": folder(&user, "mongo"),
            "line": "git push --force origin main"}),
    ));
    user.call(
        "task.edit",
        json!({"project": "app", "name": "api", "needs": ["mongo"]}),
    )
    .unwrap();
    stopped_before_its_task(&user);
    set_mode(&user, &agent, "auto");

    let number = held(&mcp.call("workspace", json!({"action": "prepare", "name": "one"})));

    let asked = request(&user, number);
    assert_eq!(asked["class"], "base", "{asked}");
    assert!(
        asked["reasons"].to_string().contains("the service mongo"),
        "{asked}"
    );
}

// What a restart runs is what its run was allowed to (#2392).

/// The task `api` as a server of the line `sleep <seconds>`.
fn sleeping(user: &User, seconds: u64) {
    user.call(
        "task.edit",
        json!({"project": "app", "name": "api", "line": format!("sleep {seconds}"),
            "serve": true}),
    )
    .unwrap();
}

fn state_of(user: &User, run: &Value) -> Value {
    user.call("run.output", json!({"run": run})).unwrap()["state"].clone()
}

#[test]
fn a_restart_of_a_run_whose_task_changed_says_its_new_line() {
    let user = User::with_fake_agent();
    project(&user, &[]);
    workspace(&user, "one");
    let (_, mcp) = root(&user, Some("one"));
    sleeping(&user, 301);
    let agents = run_of(&done(mcp.call("run", json!({"task": "api"}))));
    let users = user
        .call("task.run", json!({"project": "app", "name": "api"}))
        .unwrap()["run"]
        .clone();
    // Unchanged, it is started again at once, as often as asked.
    let users = user.call("run.restart", json!({"run": users})).unwrap()["run"]["run"].clone();
    let users = user.call("run.restart", json!({"run": users})).unwrap()["run"]["run"].clone();

    for (run, seconds) in [(json!(agents), 302), (users, 303)] {
        sleeping(&user, seconds);

        let refused = error_of(&user, "run.restart", json!({"run": run}));

        assert_eq!(refused["code"], "changed", "{refused}");
        let line = format!("It runs the task api: `sleep {seconds}`");
        assert!(refused["message"].to_string().contains(&line), "{refused}");
        assert_eq!(state_of(&user, &run), "running", "left as it was");
        // The command line says how to run it all the same.
        let id = run.as_str().unwrap();
        let said = user.run(&["runs", "restart", id]);
        assert!(!said.status.success());
        let said = String::from_utf8_lossy(&said.stderr).into_owned();
        let read = refused["data"]["read"].as_str().unwrap();
        assert!(
            said.contains(&format!("runs restart {id} --read {read}")),
            "{said}"
        );

        // Edited again since it was read, that word is for another line.
        sleeping(&user, seconds + 100);
        let again = error_of(&user, "run.restart", json!({"run": run, "read": read}));
        assert_eq!(again["code"], "changed", "{again}");
        let read = again["data"]["read"].clone();
        let new = user
            .call("run.restart", json!({"run": run, "read": read}))
            .unwrap()["run"]
            .clone();
        assert_eq!(new["line"], format!("sleep {}", seconds + 100), "{new}");
        assert_eq!(state_of(&user, &run), "stopped");
        // Read once, it is what the new run is allowed to.
        user.call("run.restart", json!({"run": new["run"]}))
            .unwrap();
    }
}

#[test]
fn a_restart_whose_service_changed_says_its_new_line_and_one_already_up_compares_nothing() {
    let user = User::with_fake_agent();
    services_file(&user, &listening(&user, "db", 0, &[]));
    project(&user, &["db"]);
    sleeping(&user, 301);
    let run = user
        .call("task.run", json!({"project": "app", "name": "api"}))
        .unwrap()["run"]
        .clone();
    services_file(&user, &listening(&user, "db", 1, &[]));

    let run = user.call("run.restart", json!({"run": run})).unwrap()["run"]["run"].clone();

    user.call("service.stop", json!({"name": "db", "force": true}))
        .unwrap();
    eventually("db stopped", || show(&user, "db")["state"] == "stopped");
    let refused = error_of(&user, "run.restart", json!({"run": run}));
    assert_eq!(refused["code"], "changed", "{refused}");
    assert!(
        refused["message"].to_string().contains(&server(1)),
        "{refused}"
    );
    assert_eq!(service_runs(&user, "db"), 0);
    let read = refused["data"]["read"].clone();
    user.call("run.restart", json!({"run": run, "read": read}))
        .unwrap();
    assert_eq!(service_runs(&user, "db"), 1);
}

#[test]
fn a_service_edited_while_it_is_up_is_not_started_on_its_new_line_after_a_stop() {
    let user = User::with_fake_agent();
    services_file(&user, &listening(&user, "db", 0, &[]));
    project(&user, &["db"]);
    sleeping(&user, 301);
    user.call(
        "task.edit",
        json!({"project": "app", "name": "api", "restart_after_stop": true}),
    )
    .unwrap();
    user.call("service.start", json!({"name": "db"})).unwrap();
    services_file(&user, &listening(&user, "db", 1, &[]));
    let run = user
        .call("task.run", json!({"project": "app", "name": "api"}))
        .unwrap()["run"]
        .clone();

    assert!(user.run(&["daemon", "stop"]).status.success());

    // The user has no agent to be told by: the run says it, where they see it.
    eventually("the run says why", || {
        let output = user.call("run.output", json!({"run": run})).unwrap();
        let output = output["output"].to_string();
        output.contains("flottille: not started again: what the task api runs")
            && output.contains("Restart it to read and run it as it is now")
    });
    assert_eq!(service_runs(&user, "db"), 0);
}

#[test]
fn a_restart_after_a_variable_changed_names_it_and_never_its_value() {
    let user = User::with_fake_agent();
    project(&user, &[]);
    sleeping(&user, 301);
    let file = user.project_file("app");
    let text = std::fs::read_to_string(&file).unwrap();
    let variables = |target: &str| {
        let variables = format!("\n[variables]\nTARGET = \"{target}\"\nKEPT = \"same\"\n");
        std::fs::write(&file, format!("{text}{variables}")).unwrap();
    };
    variables("here");
    let run = user
        .call("task.run", json!({"project": "app", "name": "api"}))
        .unwrap()["run"]
        .clone();
    variables("elsewhere");

    let refused = error_of(&user, "run.restart", json!({"run": run}));

    assert_eq!(refused["code"], "changed", "{refused}");
    let said = refused.to_string();
    assert!(
        said.contains("Variables of its place changed: TARGET"),
        "{said}"
    );
    assert!(!said.contains("KEPT"), "{said}");
    assert!(!said.contains("elsewhere"), "{said}");
}
