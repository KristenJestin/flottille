//! The scenarios of running commands (`docs/tools.md`, "Running commands the user sees"): the
//! agent woken when a command that outlived its call ends, the commands of a session listed,
//! stopped and dismissed by the user, and `flottille commands`. The agent is the fake ACP agent,
//! in a throwaway repository and temporary XDG folders.

use crate::common;

use std::path::PathBuf;
use std::time::{Duration, Instant};

use common::mcp::{Answer, Mcp, server_of};
use common::{User, fake_pnpm};
use serde_json::{Value, json};

/// The tasks the scenarios run: scripts of the workspace, written by `session`.
const CATALOGUE: &str = "\n[commands.ends]\nline = \"./ends.sh\"\n\
    [commands.quick]\nline = \"./quick.sh\"\n\
    [commands.server]\nline = \"./server.sh\"\nserve = true\n\
    [commands.stubborn]\nline = \"./stubborn.sh\"\nserve = true\n\
    [commands.leak]\nline = \"./leak.sh\"\n\
    [commands.pnpm]\nline = \"./pnpm.sh\"\n\
    [commands.pnpm-brief]\nline = \"./pnpm-brief.sh\"\n\
    [commands.pnpm-waits]\nline = \"./pnpm-waits.sh\"\n\
    [commands.seed]\nline = \"./seed.sh\"\n\
    [commands.victim]\nline = \"./victim.sh\"\n\
    [commands.noisy]\nline = \"./noisy.sh\"\n\
    [commands.loud]\nline = \"./loud.sh\"\n";

const SCRIPTS: [(&str, &str); 9] = [
    // Outlives a call that waits 1 s, then fails with a coloured last line.
    (
        "ends.sh",
        "#!/bin/sh\necho start\nsleep 2\nprintf '\\033[31mred\\033[0m tail-line\\n'\nexit 3\n",
    ),
    ("quick.sh", "#!/bin/sh\necho quick\n"),
    // A server: its child is in its group, and its pid is kept for the test.
    (
        "server.sh",
        "#!/bin/sh\necho listening on 8080\nsleep 300 &\necho $! > child.pid\nwait\n",
    ),
    // Ignores the stop's first signal: stopping it takes the whole grace period.
    (
        "stubborn.sh",
        "#!/bin/sh\ntrap '' TERM\necho stubborn\nwhile :; do sleep 1; done\n",
    ),
    (
        "leak.sh",
        "#!/bin/sh\nsleep 2\necho token ghp_fakefakefakefakefakefakefake0002\n",
    ),
    // Minutes long, as a database's seed: it ends once the test writes `seeded`.
    (
        "seed.sh",
        "#!/bin/sh\necho seeding\nwhile [ ! -f seeded ]; do sleep 0.1; done\necho seeded\n",
    ),
    // Writes 15 lines of 1,500 characters, then waits as the seed does: its answer is long.
    (
        "noisy.sh",
        "#!/bin/sh\nfor i in 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15; do \
         head -c 1500 /dev/zero | tr '\\0' n; echo; done\n\
         while [ ! -f seeded ]; do sleep 0.1; done\n",
    ),
    // Outlives a call that waits 1 s, its last lines 20 of 1,500 characters: its end is a long note.
    // Each line differs, so that no filter takes them for a run of identical lines.
    (
        "loud.sh",
        "#!/bin/sh\nsleep 2\nfor i in 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 19 20; do \
         printf '%s ' $i; head -c 1500 /dev/zero | tr '\\0' l; echo; done\n",
    ),
    // Says its pid, for a signal from outside Flottille.
    (
        "victim.sh",
        "#!/bin/sh\necho $$ > victim.pid\nwhile :; do sleep 1; done\n",
    ),
];

/// A project `app` over a throwaway repository, its workspace `w` with the scripts, and the
/// session of an agent working there: the agent's id, its MCP session, the workspace's folder.
fn session(user: &User) -> (String, Mcp, PathBuf) {
    session_of(user, false)
}

/// `session`, the project holding a second repository `web` when `with_web`.
fn session_of(user: &User, with_web: bool) -> (String, Mcp, PathBuf) {
    use std::os::unix::fs::PermissionsExt;
    let folder = user.path("work/app");
    user.git_init(&folder);
    if with_web {
        let web = folder.join("web");
        user.git_init(&web);
        std::fs::write(web.join("README.md"), "web\n").unwrap();
        user.git(&web, &["add", "."]);
        user.git(&web, &["commit", "--quiet", "-m", "start"]);
        std::fs::write(folder.join(".gitignore"), "web/\n").unwrap();
        user.git(&folder, &["add", ".gitignore"]);
    }
    std::fs::write(folder.join("README.md"), "app\n").unwrap();
    user.git(&folder, &["add", "."]);
    user.git(&folder, &["commit", "--quiet", "-m", "start"]);
    let remote = user.path("remotes/app.git");
    user.git(
        &user.path(""),
        &["init", "--quiet", "--bare", remote.to_str().unwrap()],
    );
    user.git(
        &folder,
        &["remote", "add", "origin", remote.to_str().unwrap()],
    );
    user.git(&folder, &["push", "--quiet", "origin", "main"]);
    user.call("project.add", json!({"folder": folder, "name": "app"}))
        .unwrap();
    let file = user.project_file("app");
    let mut text = std::fs::read_to_string(&file).unwrap();
    text.push_str(CATALOGUE);
    std::fs::write(&file, text).unwrap();
    let workspace = user
        .call("workspace.create", json!({"project": "app", "name": "w"}))
        .unwrap();
    let workspace = PathBuf::from(workspace["folder"].as_str().unwrap());
    eventually("the workspace", || {
        user.call("workspace.show", json!({"project": "app", "name": "w"}))
            .unwrap()["state"]
            == "ready"
    });
    for (name, script) in SCRIPTS {
        let path = workspace.join(name);
        std::fs::write(&path, script).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    let opened = user.received_requests("session/new").len();
    let answer = user
        .call(
            "agent.run",
            json!({"project": "app", "workspace": "w", "message": "hello"}),
        )
        .unwrap();
    let id = answer["agent"]["id"].as_str().unwrap().to_owned();
    let (url, authorization) = server_of(user, opened);
    (id, Mcp::initialize(&url, &authorization), workspace)
}

fn eventually(what: &str, mut check: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(20);
    while !check() {
        assert!(Instant::now() < deadline, "{what} never happened");
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn ok(answer: Answer) -> String {
    assert!(!answer.error, "an error: {}", answer.text);
    answer.text
}

/// The id of the run an answer of `run` names.
fn run_id(text: &str) -> String {
    text.strip_prefix("run ")
        .and_then(|rest| rest.split(':').next())
        .unwrap_or_else(|| panic!("no run in {text}"))
        .to_owned()
}

/// Runs a task, leaving the call after one second: its run's id.
fn start(mcp: &Mcp, command: &str) -> String {
    run_id(&ok(mcp.call("run", json!({"task": command, "timeout": 1}))))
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

/// The first prompt holding every one of `parts`, once one was sent.
fn prompted(user: &User, parts: &[&str]) -> String {
    let mut found = None;
    eventually(&format!("a prompt with {parts:?}"), || {
        found = prompts(user)
            .into_iter()
            .find(|p| parts.iter().all(|part| p.contains(part)));
        found.is_some()
    });
    found.unwrap()
}

fn never_prompted(user: &User, part: &str) {
    std::thread::sleep(Duration::from_millis(800));
    let all = prompts(user);
    assert!(!all.iter().any(|p| p.contains(part)), "{part} in {all:?}");
}

/// The commands `run.list` gives for a session.
fn listed(user: &User, root: &str) -> Vec<Value> {
    user.call("run.list", json!({"tree": root, "ended": true}))
        .unwrap()["commands"]
        .as_array()
        .unwrap()
        .clone()
}

fn alive(pid: u64) -> bool {
    // A zombie is gone for this purpose: it runs nothing.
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

fn cli(user: &User, args: &[&str]) -> Result<String, String> {
    let output = user.run(args);
    if output.status.success() {
        Ok(String::from_utf8_lossy(&output.stdout).into_owned())
    } else {
        Err(String::from_utf8_lossy(&output.stderr).into_owned())
    }
}

#[test]
fn a_long_command_delivers_command_ended_with_its_code_and_tail() {
    let user = User::with_fake_agent();
    let (_, mcp, _) = session(&user);

    let run = start(&mcp, "ends");

    let prompt = prompted(&user, &["[flottille:command-ended]", &run]);
    assert!(prompt.contains("./ends.sh"), "{prompt}");
    assert!(prompt.contains("exited with code 3"), "{prompt}");
    assert!(prompt.contains("tail-line"), "{prompt}");
    assert!(prompt.contains("start"), "{prompt}");
    // The generic filter takes the colour codes out of what an agent reads (the window turns
    // them into colours from the run's own lines, which stay as written).
    assert!(prompt.contains("\nred tail-line"), "{prompt:?}");
    assert!(!prompt.contains('\u{1b}'), "{prompt:?}");
}

#[test]
fn a_command_that_ended_within_its_call_delivers_nothing() {
    let user = User::with_fake_agent();
    let (_, mcp, _) = session(&user);

    let answer = ok(mcp.call("run", json!({"task": "quick"})));

    assert!(answer.contains("exited with code 0"), "{answer}");
    never_prompted(&user, "[flottille:command-ended]");
}

#[test]
fn the_output_a_delivery_holds_is_masked() {
    let user = User::with_fake_agent();
    let (_, mcp, _) = session(&user);

    let run = start(&mcp, "leak");

    let prompt = prompted(&user, &["[flottille:command-ended]", &run]);
    assert!(!prompt.contains("ghp_fake"), "{prompt}");
    assert!(prompt.contains("exited with code 0"), "{prompt}");
}

#[test]
fn a_server_stopped_from_the_window_delivers_and_says_so() {
    let user = User::with_fake_agent();
    let (_, mcp, _) = session(&user);
    let run = start(&mcp, "server");

    user.call("run.stop", json!({"run": run})).unwrap();

    let prompt = prompted(&user, &["[flottille:command-ended]", &run]);
    assert!(prompt.contains("stopped by the user"), "{prompt}");
    assert!(prompt.contains("listening on 8080"), "{prompt}");
}

#[test]
fn a_command_the_agent_stops_itself_delivers_nothing() {
    let user = User::with_fake_agent();
    let (_, mcp, _) = session(&user);
    let run = start(&mcp, "server");

    ok(mcp.call("run_status", json!({"run": run, "action": "stop"})));

    never_prompted(&user, "[flottille:command-ended]");
}

#[test]
fn stop_stops_the_whole_process_group() {
    let user = User::with_fake_agent();
    let (_, mcp, workspace) = session(&user);
    let run = start(&mcp, "server");
    eventually("the child's pid", || workspace.join("child.pid").exists());
    let child: u64 = std::fs::read_to_string(workspace.join("child.pid"))
        .unwrap()
        .trim()
        .parse()
        .unwrap();
    assert!(alive(child));

    user.call("run.stop", json!({"run": run})).unwrap();

    eventually("the child to be gone", || !alive(child));
}

#[test]
fn the_session_lists_a_running_command_and_its_last_line() {
    let user = User::with_fake_agent();
    let (agent, mcp, _) = session(&user);
    let run = start(&mcp, "server");

    let commands = listed(&user, &agent);

    assert_eq!(commands.len(), 1, "{commands:?}");
    let command = &commands[0];
    assert_eq!(command["run"], run);
    assert_eq!(command["agent"], agent);
    assert_eq!(command["state"], "running");
    assert_eq!(command["name"], "server");
    assert_eq!(command["line"], "./server.sh");
    assert_eq!(command["project"], "app");
    assert_eq!(command["last_line"], "listening on 8080");
    assert!(command["started_at"].as_u64().unwrap() > 0);
    // By project, the same.
    let by_project = user.call("run.list", json!({"project": "app"})).unwrap();
    assert_eq!(by_project["commands"][0]["run"], run);
    ok(mcp.call("run_status", json!({"run": run, "action": "stop"})));
}

#[test]
fn stop_stops_a_command_and_it_stays_listed_with_its_end_until_dismissed() {
    let user = User::with_fake_agent();
    let (agent, mcp, _) = session(&user);
    let run = start(&mcp, "server");

    user.call("run.stop", json!({"run": run})).unwrap();

    let commands = listed(&user, &agent);
    assert_eq!(commands.len(), 1, "{commands:?}");
    assert_eq!(commands[0]["state"], "stopped");
    assert!(commands[0]["ended_at"].as_u64().is_some());
    assert_eq!(commands[0]["last_line"], "listening on 8080");

    user.call("run.dismiss", json!({"run": run})).unwrap();

    assert!(listed(&user, &agent).is_empty());
}

#[test]
fn a_command_that_ended_by_itself_stays_listed_with_its_exit_code() {
    let user = User::with_fake_agent();
    let (agent, mcp, _) = session(&user);
    let run = start(&mcp, "ends");
    prompted(&user, &["[flottille:command-ended]", &run]);

    let commands = listed(&user, &agent);

    assert_eq!(commands[0]["state"], "exited");
    assert_eq!(commands[0]["exit_code"], 3);
    assert_eq!(
        commands[0]["last_line"], "\u{1b}[31mred\u{1b}[0m tail-line",
        "what the program wrote, for the window to colour"
    );
}

#[test]
fn a_dismissed_command_is_refused_while_it_runs_and_a_stranger_is_not_found() {
    let user = User::with_fake_agent();
    let (_, mcp, _) = session(&user);
    let run = start(&mcp, "server");

    let refused = user.call("run.dismiss", json!({"run": run})).unwrap_err();
    assert_eq!(refused.0, "refused", "{refused:?}");
    let missing = user
        .call("run.stop", json!({"run": "nothing"}))
        .unwrap_err();
    assert_eq!(missing.0, "not-found", "{missing:?}");
    ok(mcp.call("run_status", json!({"run": run, "action": "stop"})));
}

#[test]
fn the_ended_commands_of_a_session_that_ended_are_no_longer_listed() {
    let user = User::with_fake_agent();
    let (agent, mcp, _) = session(&user);
    let run = start(&mcp, "server");
    user.call("run.stop", json!({"run": run})).unwrap();
    assert_eq!(listed(&user, &agent).len(), 1);

    user.call("agent.stop", json!({"agent": agent})).unwrap();

    assert!(listed(&user, &agent).is_empty());
}

#[test]
fn the_output_of_a_run_is_read_masked_and_whole() {
    let user = User::with_fake_agent();
    let (_, mcp, _) = session(&user);
    let run = start(&mcp, "server");

    let read = user.call("run.output", json!({"run": run})).unwrap();

    assert_eq!(read["run"], run);
    assert_eq!(read["state"], "running");
    assert_eq!(read["output"], "listening on 8080");
    ok(mcp.call("run_status", json!({"run": run, "action": "stop"})));
}

#[test]
fn flottille_runs_lists_the_running_commands_of_a_project_and_stops_one_and_commands_still_does() {
    let user = User::with_fake_agent();
    let (_, mcp, _) = session(&user);
    let run = start(&mcp, "server");

    let text = cli(&user, &["runs", "list", "app"]).unwrap();
    assert!(text.contains(&run), "{text}");
    assert!(text.contains("./server.sh"), "{text}");
    assert!(text.contains("listening on 8080"), "{text}");
    let json: Value =
        serde_json::from_str(&cli(&user, &["runs", "list", "app", "--json"]).unwrap()).unwrap();
    assert_eq!(json["commands"][0]["run"], run);

    let said = cli(&user, &["runs", "stop", &run]).unwrap();
    assert!(said.contains("stopped"), "{said}");
    let after = cli(&user, &["commands", "list", "app"]).unwrap();
    assert!(after.contains("No command is running"), "{after}");
}

#[test]
fn a_command_is_listed_with_the_tail_of_its_output() {
    let user = User::with_fake_agent();
    let (agent, mcp, _) = session(&user);
    let run = start(&mcp, "ends");
    prompted(&user, &["[flottille:command-ended]", &run]);

    let commands = listed(&user, &agent);

    assert_eq!(
        commands[0]["tail"],
        json!(["start", "\u{1b}[31mred\u{1b}[0m tail-line"]),
        "the lines the card of the window folds"
    );
    // A command that runs has its tail too: the card of its call follows it.
    let live = start(&mcp, "server");
    let running = listed(&user, &agent);
    let running = running.iter().find(|c| c["run"] == live).unwrap();
    assert_eq!(running["tail"], json!(["listening on 8080"]), "{running}");
    ok(mcp.call("run_status", json!({"run": live, "action": "stop"})));
}

#[test]
fn an_agent_lists_its_own_running_commands() {
    let user = User::with_fake_agent();
    let (_, mcp, workspace) = session(&user);
    let server = start(&mcp, "server");
    let quick = run_id(&ok(mcp.call("run", json!({"task": "quick"}))));

    // After a compaction the agent holds no id: the list gives them back.
    let text = ok(mcp.call("run_status", json!({})));

    let line_of = |id: &str| {
        text.lines()
            .find(|line| line.contains(id))
            .unwrap_or_else(|| panic!("{id} is not listed in {text}"))
    };
    let running = line_of(&server);
    for part in [
        "./server.sh",
        workspace.to_str().unwrap(),
        "is running",
        "started",
        "listening on 8080",
    ] {
        assert!(running.contains(part), "{part} is missing in {running}");
    }
    let ended = line_of(&quick);
    for part in ["./quick.sh", "exited with code 0", "quick"] {
        assert!(ended.contains(part), "{part} is missing in {ended}");
    }
    // The id it reads there stops the server.
    let stopped = ok(mcp.call("run_status", json!({"run": server, "action": "stop"})));
    assert!(
        stopped.contains("was stopped by the agent that started it after"),
        "{stopped}"
    );
}

#[test]
fn a_list_of_commands_takes_no_action_tail_or_start() {
    let user = User::with_fake_agent();
    let (_, mcp, _) = session(&user);
    let nothing = ok(mcp.call("run_status", json!({})));
    assert!(nothing.contains("No command"), "{nothing}");

    for args in [
        json!({"action": "stop"}),
        json!({"tail": 5}),
        json!({"start": 2}),
        json!({"when": "ready"}),
    ] {
        let answer = mcp.call("run_status", args.clone());
        assert!(answer.error, "{args} was answered: {}", answer.text);
        assert!(answer.text.contains("without run"), "{}", answer.text);
    }
}

#[test]
fn a_user_stop_while_the_call_waits_is_told_in_the_call_s_answer() {
    let user = User::with_fake_agent();
    let (agent, mcp, _) = session(&user);

    let answer = std::thread::scope(|scope| {
        let call = scope.spawn(|| mcp.call("run", json!({"task": "ends", "timeout": 30})));
        eventually("the command to run", || !listed(&user, &agent).is_empty());
        let run = listed(&user, &agent)[0]["run"].as_str().unwrap().to_owned();
        user.call("run.stop", json!({"run": run})).unwrap();
        call.join().unwrap()
    });

    assert!(!answer.error, "{}", answer.text);
    assert!(
        answer.text.contains("was stopped by the user"),
        "{}",
        answer.text
    );
    // The agent's own stop says what it is: its own.
    let run = start(&mcp, "server");
    let own = ok(mcp.call("run_status", json!({"run": run, "action": "stop"})));
    assert!(
        own.contains("was stopped by the agent that started it after"),
        "{own}"
    );
}

#[test]
fn the_runs_of_a_session_are_pruned_when_it_is_forgotten_for_good() {
    let user = User::with_fake_agent().with_env("FLOTTILLE_TEST_CLOCK", "1");
    let (agent, mcp, _) = session(&user);
    let quick = run_id(&ok(mcp.call("run", json!({"task": "quick"}))));
    let server = start(&mcp, "server");
    user.call("run.stop", json!({"run": server})).unwrap();
    assert!(user.call("run.output", json!({"run": quick})).is_ok());

    user.call("agent.stop", json!({"agent": agent})).unwrap();
    user.call("test.advance", json!({"ms": 60_000})).unwrap();
    assert!(
        user.call("run.output", json!({"run": quick})).is_ok(),
        "the session can be resumed: its runs are kept"
    );
    // A session kept to be resumed is forgotten after 7 days.
    user.call("test.advance", json!({"ms": 7 * 24 * 3_600_000_u64}))
        .unwrap();

    for run in [&quick, &server] {
        let gone = user.call("run.output", json!({"run": run})).unwrap_err();
        assert_eq!(gone.0, "not-found", "{gone:?}");
    }
}

// Restarting a command (`run.restart`).

/// The run an answer of `run.restart` names.
fn restarted(user: &User, run: &str) -> Value {
    user.call("run.restart", json!({"run": run})).unwrap()["run"].clone()
}

#[test]
fn restart_runs_the_same_line_in_the_same_place() {
    let user = User::with_fake_agent().with_fake_escalation();
    let (agent, mcp, workspace) = session(&user);
    let first = run_id(&ok(mcp.call("run", json!({"task": "quick"}))));

    let new = restarted(&user, &first);

    let second = new["run"].as_str().unwrap();
    assert_ne!(second, first);
    assert_eq!(new["line"], "./quick.sh");
    assert_eq!(new["name"], "quick", "a task restarts as the same task");
    assert_eq!(new["project"], "app");
    assert_eq!(new["agent"], agent);
    assert_eq!(
        PathBuf::from(new["folder"].as_str().unwrap())
            .canonicalize()
            .unwrap(),
        workspace.canonicalize().unwrap(),
        "in the workspace it ran in"
    );
    eventually("its output", || {
        user.call("run.output", json!({"run": second})).unwrap()["output"] == "quick"
    });
    assert!(user.escalations().is_empty());
}

#[test]
fn restart_runs_a_task_the_user_ran_as_the_same_task_in_the_project_folder() {
    use std::os::unix::fs::PermissionsExt;
    let user = User::with_fake_agent().with_fake_escalation();
    session(&user);
    let script = user.path("work/app/quick.sh");
    std::fs::write(&script, "#!/bin/sh\necho in the project\n").unwrap();
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
    let first = user
        .call("task.run", json!({"project": "app", "name": "quick"}))
        .unwrap()["run"]
        .as_str()
        .unwrap()
        .to_owned();

    let new = restarted(&user, &first);

    assert_ne!(new["run"], first.as_str());
    assert_eq!(new["name"], "quick");
    assert_eq!(new["agent"], Value::Null, "the user's run stays the user's");
    assert_eq!(
        PathBuf::from(new["folder"].as_str().unwrap())
            .canonicalize()
            .unwrap(),
        user.path("work/app").canonicalize().unwrap()
    );
    let second = new["run"].as_str().unwrap().to_owned();
    eventually("its output", || {
        user.call("run.output", json!({"run": second})).unwrap()["output"] == "in the project"
    });
    assert!(user.escalations().is_empty());
}

#[test]
fn restart_stops_a_running_command_first() {
    let user = User::with_fake_agent().with_fake_escalation();
    let (_, mcp, workspace) = session(&user);
    let first = start(&mcp, "server");
    eventually("the child's pid", || workspace.join("child.pid").exists());
    let child: u64 = std::fs::read_to_string(workspace.join("child.pid"))
        .unwrap()
        .trim()
        .parse()
        .unwrap();

    let new = restarted(&user, &first);

    let before = user.call("run.output", json!({"run": first})).unwrap();
    assert_eq!(before["state"], "stopped", "{before}");
    assert_eq!(new["state"], "running");
    eventually("the old group to be gone", || !alive(child));
    user.call("run.stop", json!({"run": new["run"]})).unwrap();
}

#[test]
fn an_agent_s_restarted_command_stays_the_agent_s_and_it_is_told() {
    let user = User::with_fake_agent().with_fake_escalation();
    let (agent, mcp, _) = session(&user);
    let first = start(&mcp, "server");

    let new = restarted(&user, &first);

    let second = new["run"].as_str().unwrap().to_owned();
    assert_eq!(new["agent"], agent, "it stays the agent's");
    let prompt = prompted(&user, &["[flottille:command-ended]", &first, &second]);
    assert!(prompt.contains("restarted by the user"), "{prompt}");
    // The agent reads the new run like its own.
    let status = ok(mcp.call("run_status", json!({"run": second})));
    assert!(status.contains("is running"), "{status}");
    // The new run's end wakes it as the first one's did.
    user.call("run.stop", json!({"run": second})).unwrap();
    prompted(
        &user,
        &["[flottille:command-ended]", &second, "stopped by the user"],
    );
}

#[test]
fn restart_of_a_stranger_is_not_found() {
    let user = User::with_fake_agent().with_fake_escalation();
    session(&user);

    let missing = user
        .call("run.restart", json!({"run": "nothing"}))
        .unwrap_err();

    assert_eq!(missing.0, "not-found", "{missing:?}");
}

#[test]
fn the_command_line_restarts_a_run() {
    let user = User::with_fake_agent().with_fake_escalation();
    let (agent, mcp, _) = session(&user);
    let first = run_id(&ok(mcp.call("run", json!({"task": "quick"}))));

    let said = cli(&user, &["runs", "restart", &first]).unwrap();

    let all = listed(&user, &agent);
    let new = all.iter().find(|c| c["run"] != first.as_str()).unwrap();
    assert!(said.contains(new["run"].as_str().unwrap()), "{said}");
}

#[test]
fn an_agent_is_told_when_its_ended_command_is_restarted() {
    let user = User::with_fake_agent().with_fake_escalation();
    let (_, mcp, _) = session(&user);
    let first = start(&mcp, "server");
    // The agent was already told of the end of this very run.
    user.call("run.stop", json!({"run": first})).unwrap();
    prompted(
        &user,
        &["[flottille:command-ended]", &first, "stopped by the user"],
    );

    let new = restarted(&user, &first);

    let second = new["run"].as_str().unwrap().to_owned();
    let prompt = prompted(&user, &["[flottille:command-ended]", &second]);
    assert!(prompt.contains("restarted by the user"), "{prompt}");
    user.call("run.stop", json!({"run": second})).unwrap();
}

#[test]
fn a_second_restart_of_the_same_run_is_told_too() {
    let user = User::with_fake_agent().with_fake_escalation();
    let (_, mcp, _) = session(&user);
    let first = start(&mcp, "server");

    let once = restarted(&user, &first)["run"].as_str().unwrap().to_owned();
    let twice = restarted(&user, &first)["run"].as_str().unwrap().to_owned();

    assert_ne!(once, twice);
    for second in [&once, &twice] {
        let prompt = prompted(&user, &["[flottille:command-ended]", &first, second]);
        assert!(prompt.contains("restarted by the user"), "{prompt}");
    }
    for second in [once, twice] {
        user.call("run.stop", json!({"run": second})).unwrap();
    }
}

#[test]
fn a_task_run_in_a_repository_restarts_in_that_repository() {
    use std::os::unix::fs::PermissionsExt;
    let user = User::with_fake_agent().with_fake_escalation();
    let (_, mcp, workspace) = session_of(&user, true);
    let script = workspace.join("web/quick.sh");
    std::fs::write(&script, "#!/bin/sh\necho in web\n").unwrap();
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
    let first = run_id(&ok(
        mcp.call("run", json!({"task": "quick", "repository": "web"}))
    ));

    let new = restarted(&user, &first);

    assert_eq!(new["name"], "quick");
    assert_eq!(
        PathBuf::from(new["folder"].as_str().unwrap())
            .canonicalize()
            .unwrap(),
        workspace.join("web").canonicalize().unwrap(),
        "in the repository it ran in"
    );
    let second = new["run"].as_str().unwrap().to_owned();
    eventually("its output", || {
        user.call("run.output", json!({"run": second})).unwrap()["output"] == "in web"
    });
}

#[test]
fn a_double_restart_starts_one_run() {
    // The stop's grace is two seconds, not five.
    let user = User::with_fake_agent()
        .with_fake_escalation()
        .with_env("FLOTTILLE_TEST_RUN_GRACE_MS", "2000");
    let (agent, mcp, _) = session(&user);
    let first = start(&mcp, "stubborn");

    let (one, other) = std::thread::scope(|scope| {
        let one = scope.spawn(|| user.call("run.restart", json!({"run": first})));
        // The first restart waits for the stop's grace period: the second comes during it.
        std::thread::sleep(Duration::from_millis(700));
        let other = user.call("run.restart", json!({"run": first}));
        (one.join().unwrap(), other)
    });

    let refused = other.unwrap_err();
    assert_eq!(refused.0, "refused", "{refused:?}");
    assert!(refused.1.contains("is being restarted"), "{refused:?}");
    let new = one.unwrap()["run"].clone();
    let all = listed(&user, &agent);
    assert_eq!(all.len(), 2, "the first and one new run: {all:?}");
    user.call("run.stop", json!({"run": new["run"]})).unwrap();
}

#[test]
fn a_restart_that_fails_after_the_stop_tells_the_agent() {
    let user = User::with_fake_agent().with_fake_escalation();
    let (_, mcp, workspace) = session(&user);
    let first = start(&mcp, "server");
    std::fs::remove_file(workspace.join("server.sh")).unwrap();

    let failed = user.call("run.restart", json!({"run": first})).unwrap_err();

    assert_eq!(failed.0, "refused", "{failed:?}");
    let before = user.call("run.output", json!({"run": first})).unwrap();
    assert_eq!(before["state"], "stopped", "the stop happened: {before}");
    let prompt = prompted(&user, &["[flottille:command-ended]", &first, "restart"]);
    assert!(prompt.contains("stopped by the user"), "{prompt}");
    assert!(prompt.contains("could not"), "{prompt}");
    assert!(prompt.contains("./server.sh"), "{prompt}");
}

#[test]
fn a_command_of_an_ended_agent_restarts_as_the_user_s() {
    let user = User::with_fake_agent().with_fake_escalation();
    let (agent, mcp, workspace) = session(&user);
    let first = run_id(&ok(mcp.call("run", json!({"task": "quick"}))));
    user.call("agent.stop", json!({"agent": agent})).unwrap();

    let answer = user.call("run.restart", json!({"run": first})).unwrap();

    let new = &answer["run"];
    assert_eq!(new["agent"], Value::Null, "it is the user's now");
    assert_eq!(new["name"], "quick");
    assert_eq!(
        PathBuf::from(new["folder"].as_str().unwrap())
            .canonicalize()
            .unwrap(),
        workspace.canonicalize().unwrap()
    );
    let said = answer["notice"].as_str().unwrap_or_default();
    assert!(said.contains(&agent) && said.contains("ended"), "{answer}");
    let second = new["run"].as_str().unwrap().to_owned();
    eventually("its output", || {
        user.call("run.output", json!({"run": second})).unwrap()["output"] == "quick"
    });
}

#[test]
fn a_restarted_command_that_ends_at_once_tells_its_agent_its_end() {
    let user = User::with_fake_agent().with_fake_escalation();
    let (_, mcp, _) = session(&user);
    let first = run_id(&ok(mcp.call("run", json!({"task": "quick"}))));

    let new = restarted(&user, &first);

    let second = new["run"].as_str().unwrap().to_owned();
    let prompt = prompted(
        &user,
        &["[flottille:command-ended]", &second, "exited with code 0"],
    );
    assert!(!prompt.contains("restarted by the user"), "{prompt}");
}

// Tasks that say when they are ready and where they answer (`docs/projects.md`, "Tasks").

/// Adds `tasks` (TOML) to the project `app`, and each script to the workspace's folder.
fn with_tasks(user: &User, workspace: &std::path::Path, tasks: &str, scripts: &[(&str, &str)]) {
    use std::os::unix::fs::PermissionsExt;
    let file = user.project_file("app");
    let mut text = std::fs::read_to_string(&file).unwrap();
    text.push_str(tasks);
    std::fs::write(&file, text).unwrap();
    for (name, script) in scripts {
        let path = workspace.join(name);
        std::fs::write(&path, script).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
}

/// The run as `run.list` gives it for the session of `agent`.
fn listed_run(user: &User, agent: &str, run: &str) -> Value {
    listed(user, agent)
        .into_iter()
        .find(|c| c["run"] == run)
        .unwrap_or_else(|| panic!("{run} is not listed"))
}

/// A port nothing listens on, for the fake server to take.
fn free_port() -> u16 {
    std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port()
}

/// A server that prints a line, then a second one a second later, and keeps running.
const BOOTING: (&str, &str) = (
    "booting.sh",
    "#!/bin/sh\necho booting\nsleep 1\necho 'ready in 12 ms'\nexec sleep 300\n",
);

#[test]
fn a_task_is_ready_on_its_line() {
    let user = User::with_fake_agent();
    let (agent, mcp, workspace) = session(&user);
    with_tasks(
        &user,
        &workspace,
        "\n[tasks.web]\nline = \"./booting.sh\"\nserve = true\nready = { line = \"ready in\" }\n",
        &[BOOTING],
    );

    let answer = ok(mcp.call("run", json!({"task": "web"})));

    let run = run_id(&answer);
    assert!(answer.contains("starting"), "{answer}");
    assert_eq!(listed_run(&user, &agent, &run)["ready"], "starting");
    eventually("ready", || {
        listed_run(&user, &agent, &run)["ready"] == "ready"
    });
    let status = ok(mcp.call("run_status", json!({"run": run})));
    assert!(status.contains("ready"), "{status}");
    assert!(!status.contains("starting"), "{status}");
}

#[test]
fn a_task_is_ready_when_its_url_answers() {
    let user = User::with_fake_agent();
    let (agent, mcp, workspace) = session(&user);
    let port = free_port();
    let server = common::fake_server();
    with_tasks(
        &user,
        &workspace,
        &format!(
            "\n[tasks.api]\nline = \"./api.sh\"\nserve = true\n\
             ready = {{ url = \"http://127.0.0.1:{port}/health\" }}\n"
        ),
        &[(
            "api.sh",
            &format!(
                "#!/bin/sh\nexec {} --print booting --wait 1500 --listen {port}\n",
                server.display()
            ),
        )],
    );

    let run = run_id(&ok(mcp.call("run", json!({"task": "api"}))));

    assert_eq!(listed_run(&user, &agent, &run)["ready"], "starting");
    eventually("ready", || {
        listed_run(&user, &agent, &run)["ready"] == "ready"
    });
}

#[test]
fn a_task_is_ready_when_its_command_exits_0() {
    let user = User::with_fake_agent();
    let (agent, mcp, workspace) = session(&user);
    with_tasks(
        &user,
        &workspace,
        "\n[tasks.db]\nline = \"./db.sh\"\nserve = true\nready = { command = \"./ping.sh {workspace}\" }\n",
        &[
            (
                "db.sh",
                "#!/bin/sh\nrm -f up\nsleep 1\ntouch up\nexec sleep 300\n",
            ),
            // Fails until the server is up, and says for which workspace it was asked.
            ("ping.sh", "#!/bin/sh\necho \"$1\" > pinged\ntest -f up\n"),
        ],
    );

    let run = run_id(&ok(mcp.call("run", json!({"task": "db"}))));

    assert_eq!(listed_run(&user, &agent, &run)["ready"], "starting");
    eventually("ready", || {
        listed_run(&user, &agent, &run)["ready"] == "ready"
    });
    assert_eq!(
        std::fs::read_to_string(workspace.join("pinged")).unwrap(),
        "w\n"
    );
}

#[test]
fn a_task_without_ready_has_no_ready_state() {
    let user = User::with_fake_agent();
    let (agent, mcp, _) = session(&user);

    let answer = ok(mcp.call("run", json!({"task": "server"})));

    let run = run_id(&answer);
    let listed = listed_run(&user, &agent, &run);
    assert_eq!(listed["ready"], Value::Null);
    assert_eq!(listed["url"], Value::Null);
    assert!(answer.contains("is running"), "{answer}");
    assert!(!answer.contains("starting"), "{answer}");
    assert!(!answer.contains("ready"), "{answer}");
}

#[test]
fn a_run_ending_before_ready_says_so() {
    let user = User::with_fake_agent();
    let (agent, mcp, workspace) = session(&user);
    with_tasks(
        &user,
        &workspace,
        "\n[tasks.web]\nline = \"./crash.sh\"\nserve = true\nready = { line = \"ready in\" }\n",
        &[(
            "crash.sh",
            "#!/bin/sh\necho booting\nsleep 1\necho 'port taken'\nexit 2\n",
        )],
    );

    let run = run_id(&ok(mcp.call("run", json!({"task": "web"}))));

    let prompt = prompted(&user, &["[flottille:command-ended]", &run]);
    assert!(prompt.contains("ended before it was ready"), "{prompt}");
    assert!(prompt.contains("exited with code 2"), "{prompt}");
    assert_eq!(listed_run(&user, &agent, &run)["ready"], "missed");
    let status = ok(mcp.call("run_status", json!({"run": run})));
    assert!(status.contains("ended before it was ready"), "{status}");
}

#[test]
fn a_templated_url_names_the_workspace() {
    let user = User::with_fake_agent();
    let (agent, mcp, workspace) = session(&user);
    with_tasks(
        &user,
        &workspace,
        "\n[tasks.web]\nline = \"./booting.sh\"\nserve = true\n\
         url = \"https://{workspace}.{project}.localhost\"\n",
        &[BOOTING],
    );

    let answer = ok(mcp.call("run", json!({"task": "web"})));

    let run = run_id(&answer);
    assert!(answer.contains("https://w.app.localhost"), "{answer}");
    let listed = listed_run(&user, &agent, &run);
    assert_eq!(listed["url"], "https://w.app.localhost");
    assert_eq!(
        listed["ready"],
        Value::Null,
        "no ready said, no ready state"
    );
}

#[test]
fn a_url_command_gives_the_address() {
    let user = User::with_fake_agent();
    let (agent, mcp, workspace) = session(&user);
    with_tasks(
        &user,
        &workspace,
        "\n[tasks.web]\nline = \"./booting.sh\"\nserve = true\n\
         url = { command = \"./where.sh {workspace}\" }\nready = { line = \"ready in\" }\n",
        &[
            BOOTING,
            (
                "where.sh",
                "#!/bin/sh\necho\necho \"https://$1.web.localhost\"\necho more\n",
            ),
        ],
    );

    let answer = ok(mcp.call("run", json!({"task": "web", "notify": "ready"})));

    let run = run_id(&answer);
    assert_eq!(
        listed_run(&user, &agent, &run)["url"],
        "https://w.web.localhost"
    );
    let prompt = prompted(&user, &["[flottille:command-ready]", &run]);
    assert!(
        prompt.contains("is ready at https://w.web.localhost"),
        "{prompt}"
    );
}

#[test]
fn a_failing_url_command_says_why() {
    let user = User::with_fake_agent();
    let (agent, mcp, workspace) = session(&user);
    with_tasks(
        &user,
        &workspace,
        "\n[tasks.web]\nline = \"./booting.sh\"\nserve = true\nurl = { command = \"./where.sh\" }\n\
         [tasks.odd]\nline = \"./booting.sh\"\nserve = true\nurl = { command = \"./odd.sh\" }\n",
        &[
            BOOTING,
            (
                "where.sh",
                "#!/bin/sh\necho 'no route for this worktree' >&2\nexit 1\n",
            ),
            ("odd.sh", "#!/bin/sh\necho 'localhost:3000'\n"),
        ],
    );

    let answer = ok(mcp.call("run", json!({"task": "web"})));
    let odd = run_id(&ok(mcp.call("run", json!({"task": "odd"}))));

    let run = run_id(&answer);
    let listed = listed_run(&user, &agent, &run);
    assert_eq!(listed["url"], Value::Null);
    let why = listed["url_error"].as_str().unwrap();
    assert!(why.contains("exited with code 1"), "{why}");
    assert!(why.contains("no route for this worktree"), "{why}");
    assert!(answer.contains(why), "{answer}");
    assert_eq!(listed_run(&user, &agent, &run)["state"], "running");
    let odd = listed_run(&user, &agent, &odd);
    assert!(
        odd["url_error"]
            .as_str()
            .unwrap()
            .contains("not an http:// or https:// address"),
        "{odd}"
    );
}

#[test]
fn notify_ready_tells_the_agent_when_ready() {
    let user = User::with_fake_agent();
    let (_, mcp, workspace) = session(&user);
    with_tasks(
        &user,
        &workspace,
        "\n[tasks.web]\nline = \"./booting.sh\"\nserve = true\nready = { line = \"ready in\" }\n\
         url = \"http://{workspace}.localhost:5173\"\n",
        &[BOOTING],
    );

    let answer = ok(mcp.call("run", json!({"task": "web", "notify": "ready"})));

    let run = run_id(&answer);
    assert!(answer.contains("starting"), "{answer}");
    let prompt = prompted(&user, &["[flottille:command-ready]", &run]);
    assert!(
        prompt.contains(&format!(
            "run {run}: web is ready at http://w.localhost:5173"
        )),
        "{prompt}"
    );
    never_prompted(&user, "[flottille:command-ended]");
}

#[test]
fn a_served_task_called_twice_is_answered_with_its_run() {
    let user = User::with_fake_agent();
    let (agent, mcp, workspace) = session(&user);
    with_tasks(
        &user,
        &workspace,
        "\n[tasks.web]\nline = \"./gated.sh\"\nserve = true\nready = { line = \"ready in\" }\n",
        &[(
            "gated.sh",
            "#!/bin/sh\necho booting\nwhile [ ! -f go ]; do sleep 0.1; done\n\
             echo 'ready in 12 ms'\nexec sleep 300\n",
        )],
    );
    let run = run_id(&ok(mcp.call("run", json!({"task": "web"}))));

    // Each call has a limit of its own: a daemon that waits on itself never answers it.
    let mcp = std::sync::Arc::new(mcp);
    for arguments in [
        json!({"task": "web"}),
        json!({"task": "web", "notify": "ready"}),
    ] {
        let (answers, answered) = std::sync::mpsc::channel();
        let (caller, given) = (mcp.clone(), arguments.clone());
        std::thread::spawn(move || {
            let _ = answers.send(caller.call("run", given));
        });
        let answer = answered
            .recv_timeout(Duration::from_secs(15))
            .unwrap_or_else(|_| panic!("the daemon never answered run {arguments}"));
        assert_eq!(run_id(&ok(answer)), run);
    }

    // The daemon still answers, and the server was not started again.
    let web: Vec<_> = listed(&user, &agent)
        .into_iter()
        .filter(|c| c["name"] == "web")
        .collect();
    assert_eq!(web.len(), 1, "{web:?}");
    assert_eq!(web[0]["run"], run.as_str());
    std::fs::write(workspace.join("go"), "").unwrap();
    prompted(&user, &["[flottille:command-ready]", &run]);
}

#[test]
fn notify_on_a_task_without_ready_is_refused() {
    let user = User::with_fake_agent();
    let (_, mcp, _) = session(&user);

    let refused = mcp.call("run", json!({"task": "server", "notify": "ready"}));
    let line = mcp.call("run", json!({"line": "./quick.sh", "notify": "ready"}));
    let run = start(&mcp, "server");
    let later = mcp.call(
        "run_status",
        json!({"run": run, "action": "notify", "when": "ready"}),
    );

    for answer in [refused, line, later] {
        assert!(answer.error, "{}", answer.text);
        assert!(answer.text.contains("says no ready"), "{}", answer.text);
    }
}

#[test]
fn run_status_notify_on_a_started_run() {
    let user = User::with_fake_agent();
    let (_, mcp, workspace) = session(&user);
    with_tasks(
        &user,
        &workspace,
        "\n[tasks.web]\nline = \"./booting.sh\"\nserve = true\nready = { line = \"ready in\" }\n",
        &[BOOTING],
    );
    let run = run_id(&ok(mcp.call("run", json!({"task": "web"}))));

    let answer = ok(mcp.call(
        "run_status",
        json!({"run": run, "action": "notify", "when": "ready"}),
    ));

    assert!(answer.contains("starting"), "{answer}");
    let prompt = prompted(&user, &["[flottille:command-ready]", &run]);
    assert!(
        prompt.contains(&format!("run {run}: web is ready")),
        "{prompt}"
    );
    let again = ok(mcp.call(
        "run_status",
        json!({"run": run, "action": "notify", "when": "ready"}),
    ));
    assert!(again.contains("is ready"), "{again}");
}

#[test]
fn a_failed_address_stops_a_ready_url_that_uses_it() {
    let user = User::with_fake_agent();
    let (agent, mcp, workspace) = session(&user);
    with_tasks(
        &user,
        &workspace,
        "\n[tasks.api]\nline = \"./booting.sh\"\nserve = true\nurl = { command = \"./where.sh\" }\n\
         ready = { url = \"{url}/health\" }\n",
        &[
            BOOTING,
            (
                "where.sh",
                "#!/bin/sh\necho 'no route for TOKEN=ghp_abcdefghijklmnopqrstuvwxyz0123456789' >&2\nexit 1\n",
            ),
        ],
    );

    let answer = ok(mcp.call("run", json!({"task": "api"})));

    let run = run_id(&answer);
    let listed = listed_run(&user, &agent, &run);
    assert_eq!(listed["ready"], Value::Null, "{listed}");
    assert_eq!(listed["state"], "running");
    let why = listed["url_error"].as_str().unwrap();
    assert!(why.contains("cannot tell when it is ready"), "{why}");
    assert!(why.contains("no route"), "{why}");
    assert!(!why.contains("ghp_abcdef"), "{why}");
    assert!(answer.contains("cannot tell when it is ready"), "{answer}");
    assert!(!answer.contains("starting"), "{answer}");
}

#[test]
fn the_address_is_masked() {
    let user = User::with_fake_agent();
    let (agent, mcp, workspace) = session(&user);
    with_tasks(
        &user,
        &workspace,
        "\n[tasks.web]\nline = \"./booting.sh\"\nserve = true\nurl = { command = \"./where.sh\" }\n",
        &[
            BOOTING,
            (
                "where.sh",
                "#!/bin/sh\necho 'https://dev:hunter2pass@w.localhost/?t=ghp_abcdefghijklmnopqrstuvwxyz0123456789'\n",
            ),
        ],
    );

    let answer = ok(mcp.call("run", json!({"task": "web"})));

    let run = run_id(&answer);
    let url = listed_run(&user, &agent, &run)["url"].to_string();
    for shown in [&url, &answer] {
        assert!(shown.contains("w.localhost"), "{shown}");
        assert!(!shown.contains("hunter2pass"), "{shown}");
        assert!(!shown.contains("ghp_abcdef"), "{shown}");
    }
}

#[test]
fn a_restarted_server_still_tells_its_agent_when_ready() {
    let user = User::with_fake_agent().with_fake_escalation();
    let (_, mcp, workspace) = session(&user);
    with_tasks(
        &user,
        &workspace,
        "\n[tasks.web]\nline = \"./booting.sh\"\nserve = true\nready = { line = \"ready in\" }\n",
        &[BOOTING],
    );
    let first = run_id(&ok(
        mcp.call("run", json!({"task": "web", "notify": "ready"}))
    ));

    let new = restarted(&user, &first);

    let second = new["run"].as_str().unwrap().to_owned();
    let prompt = prompted(&user, &["[flottille:command-ready]", &second]);
    assert!(
        prompt.contains(&format!("run {second}: web is ready")),
        "{prompt}"
    );
}

#[test]
fn a_probe_s_children_are_killed_when_the_run_ends() {
    let user = User::with_fake_agent();
    let (_, mcp, workspace) = session(&user);
    with_tasks(
        &user,
        &workspace,
        "\n[tasks.db]\nline = \"./db.sh\"\nserve = true\nready = { command = \"./ping.sh\" }\n",
        &[
            ("db.sh", "#!/bin/sh\nexec sleep 300\n"),
            // A probe that leaves a child of its own behind and waits for it.
            (
                "ping.sh",
                "#!/bin/sh\nsh -c 'echo $$ > child.pid; exec sleep 300' &\nwait\n",
            ),
        ],
    );
    let run = run_id(&ok(mcp.call("run", json!({"task": "db"}))));
    let pid = workspace.join("child.pid");
    eventually("the probe's child", || {
        std::fs::read_to_string(&pid).is_ok_and(|pid| pid.trim().parse().is_ok_and(alive))
    });
    let child: u64 = std::fs::read_to_string(&pid)
        .unwrap()
        .trim()
        .parse()
        .unwrap();

    ok(mcp.call("run_status", json!({"run": run, "action": "stop"})));

    // Well before the probe's own limit (5 s) would have killed it.
    let deadline = Instant::now() + Duration::from_millis(2500);
    while alive(child) {
        assert!(
            Instant::now() < deadline,
            "the probe's child {child} still runs"
        );
        std::thread::sleep(Duration::from_millis(50));
    }
}

// A ready run that stops answering, its process still there (#1840).

/// A server whose reloader stays when it crashes: it prints `up`, then, once the test created
/// `crash`, a crash and `crashed`, then, once it created `again`, `up` again; it ends with code 3
/// once the test created `end`.
const FLAKY: (&str, &str) = (
    "flaky.sh",
    "#!/bin/sh\necho up\nwhile [ ! -e crash ]; do sleep 0.1; done\n\
     echo \"Error: Cannot find module './images/a.png'\"\necho 'Waiting for file changes: crashed'\n\
     while [ ! -e again ] && [ ! -e end ]; do sleep 0.1; done\n\
     if [ -e end ]; then exit 3; fi\necho up\nexec sleep 300\n",
);

const FLAKY_TASK: &str = "\n[tasks.web]\nline = \"./flaky.sh\"\nserve = true\n\
    ready = { line = \"up\" }\ndown = { line = \"crashed\" }\n\
    url = \"http://{workspace}.localhost:5173\"\n";

/// Every prompt sent to the fake agent, as one text, oldest first.
fn all_prompts(user: &User) -> String {
    prompts(user).join("\n")
}

/// How many deliveries of `kind` about `run` the agent was sent.
fn told(user: &User, kind: &str, run: &str) -> usize {
    let heading = format!("[flottille:{kind}]");
    all_prompts(user)
        .split(&heading)
        .skip(1)
        .filter(|told| told.contains(&format!("run {run}")))
        .count()
}

#[test]
fn a_down_line_makes_a_ready_run_down_then_ready_again() {
    let user = User::with_fake_agent();
    let (agent, mcp, workspace) = session(&user);
    with_tasks(&user, &workspace, FLAKY_TASK, &[FLAKY]);
    let run = run_id(&ok(
        mcp.call("run", json!({"task": "web", "notify": "ready"}))
    ));
    prompted(&user, &["[flottille:command-ready]", &run]);
    let status = ok(mcp.call("run_status", json!({"run": run})));
    assert!(
        status.contains("it is ready at http://w.localhost:5173"),
        "{status}"
    );

    std::fs::write(workspace.join("crash"), "").unwrap();

    let down = prompted(&user, &["[flottille:command-down]", &run]);
    assert!(
        down.contains(&format!(
            "run {run}: web stopped answering at http://w.localhost:5173 (it still runs): \
             Waiting for file changes: crashed. Its last lines: run_status {{\"run\": \"{run}\"}}"
        )),
        "{down}"
    );
    assert_eq!(listed_run(&user, &agent, &run)["ready"], "down");
    let status = ok(mcp.call("run_status", json!({"run": run})));
    assert!(status.contains("it is down since "), "{status}");
    assert!(
        status.contains(": Waiting for file changes: crashed"),
        "{status}"
    );
    assert!(
        status.contains("address: http://w.localhost:5173"),
        "{status}"
    );

    std::fs::write(workspace.join("again"), "").unwrap();

    let again = prompted(&user, &["[flottille:command-ready]", &run, "ready again"]);
    assert!(
        again.contains(&format!(
            "run {run}: web is ready again at http://w.localhost:5173"
        )),
        "{again}"
    );
    assert_eq!(listed_run(&user, &agent, &run)["ready"], "ready");
    let status = ok(mcp.call("run_status", json!({"run": run})));
    assert!(status.contains("it is ready at"), "{status}");
    assert!(!status.contains("down"), "{status}");
    never_prompted(&user, "[flottille:command-ended]");
    assert_eq!(told(&user, "command-ready", &run), 2, "ready, then again");
    assert_eq!(told(&user, "command-down", &run), 1);
    let said = all_prompts(&user);
    let first = said.find("[flottille:command-ready]").unwrap();
    let down = said.find("[flottille:command-down]").unwrap();
    let again = said.find("ready again").unwrap();
    assert!(
        first < down && down < again,
        "ready, down, ready again: {said}"
    );
}

#[test]
fn a_ready_url_that_stops_answering_is_down_then_ready_again() {
    let user = User::with_fake_agent().with_env("FLOTTILLE_TEST_READY_PROBE_MS", "300");
    let (agent, mcp, workspace) = session(&user);
    let port = free_port();
    let server = common::fake_server();
    with_tasks(
        &user,
        &workspace,
        &format!(
            "\n[tasks.api]\nline = \"./api.sh\"\nserve = true\n\
             ready = {{ url = \"http://127.0.0.1:{port}/health\" }}\n\
             url = \"http://127.0.0.1:{port}\"\n"
        ),
        // Answers one request and closes its listener, its process staying; listens again once
        // the test created `again`.
        &[(
            "api.sh",
            &format!(
                "#!/bin/sh\n{server} --listen {port} --serve 1 &\n\
                 while [ ! -e again ]; do sleep 0.1; done\nexec {server} --listen {port}\n",
                server = server.display()
            ),
        )],
    );

    let run = run_id(&ok(
        mcp.call("run", json!({"task": "api", "notify": "ready"}))
    ));

    prompted(&user, &["[flottille:command-ready]", &run]);
    let down = prompted(&user, &["[flottille:command-down]", &run]);
    assert!(
        down.contains(&format!(
            "run {run}: api stopped answering at http://127.0.0.1:{port} (it still runs): "
        )),
        "{down}"
    );
    assert!(down.contains("did not answer"), "{down}");
    assert_eq!(listed_run(&user, &agent, &run)["ready"], "down");
    assert_eq!(listed_run(&user, &agent, &run)["state"], "running");
    let status = ok(mcp.call("run_status", json!({"run": run})));
    assert!(status.contains("it is down since "), "{status}");

    std::fs::write(workspace.join("again"), "").unwrap();

    let again = prompted(&user, &["[flottille:command-ready]", &run, "ready again"]);
    assert!(
        again.contains(&format!(
            "run {run}: api is ready again at http://127.0.0.1:{port}"
        )),
        "{again}"
    );
    assert_eq!(listed_run(&user, &agent, &run)["ready"], "ready");
    assert_eq!(told(&user, "command-down", &run), 1);
    ok(mcp.call("run_status", json!({"run": run, "action": "stop"})));
}

/// A served task `api` ready by its address, on a fake server answering what the file `status`
/// of the workspace says (`204` while it is missing): its run, started with `notify`, and port.
fn status_server(user: &User, mcp: &Mcp, workspace: &std::path::Path) -> (String, u16) {
    let port = free_port();
    with_tasks(
        user,
        workspace,
        &format!(
            "\n[tasks.api]\nline = \"./api.sh\"\nserve = true\n\
             ready = {{ url = \"http://127.0.0.1:{port}/health\" }}\n\
             url = \"http://127.0.0.1:{port}\"\n"
        ),
        &[(
            "api.sh",
            &format!(
                "#!/bin/sh\nexec {} --listen {port} --status-file {}\n",
                common::fake_server().display(),
                workspace.join("status").display()
            ),
        )],
    );
    let run = run_id(&ok(
        mcp.call("run", json!({"task": "api", "notify": "ready"}))
    ));
    (run, port)
}

/// Has the fake server answer `statuses`, one line each, whole at once.
fn answer_with(workspace: &std::path::Path, statuses: &str) {
    let written = workspace.join("status.new");
    std::fs::write(&written, statuses).unwrap();
    std::fs::rename(&written, workspace.join("status")).unwrap();
}

#[test]
fn a_ready_url_answering_5xx_is_down_then_ready_again() {
    let user = User::with_fake_agent().with_env("FLOTTILLE_TEST_READY_PROBE_MS", "300");
    let (agent, mcp, workspace) = session(&user);
    let watch = user.watch(&["--after", "0"]);
    let (run, port) = status_server(&user, &mcp, &workspace);
    prompted(&user, &["[flottille:command-ready]", &run]);

    answer_with(&workspace, "502");

    let down = prompted(&user, &["[flottille:command-down]", &run]);
    assert!(
        down.contains(&format!(
            "run {run}: api stopped answering at http://127.0.0.1:{port} (it still runs): "
        )),
        "{down}"
    );
    assert!(down.contains("HTTP 502"), "{down}");
    assert_eq!(listed_run(&user, &agent, &run)["ready"], "down");
    assert_eq!(listed_run(&user, &agent, &run)["state"], "running");
    let status = ok(mcp.call("run_status", json!({"run": run})));
    assert!(status.contains("it is down since "), "{status}");
    assert!(status.contains("HTTP 502"), "{status}");
    let event = watch.until(|e| e["name"] == "run.down").pop().unwrap();
    assert_eq!(event["data"]["run"], run);
    assert!(
        event["data"]["why"].as_str().unwrap().contains("HTTP 502"),
        "{event}"
    );

    answer_with(&workspace, "200");

    let again = prompted(&user, &["[flottille:command-ready]", &run, "ready again"]);
    assert!(
        again.contains(&format!(
            "run {run}: api is ready again at http://127.0.0.1:{port}"
        )),
        "{again}"
    );
    assert_eq!(listed_run(&user, &agent, &run)["ready"], "ready");
    assert_eq!(told(&user, "command-down", &run), 1);
    ok(mcp.call("run_status", json!({"run": run, "action": "stop"})));
}

#[test]
fn a_url_answering_5xx_while_it_starts_is_ready() {
    let user = User::with_fake_agent();
    let (agent, mcp, workspace) = session(&user);
    answer_with(&workspace, "503");

    let (run, _) = status_server(&user, &mcp, &workspace);

    prompted(&user, &["[flottille:command-ready]", &run]);
    assert_ne!(listed_run(&user, &agent, &run)["ready"], "starting");
    ok(mcp.call("run_status", json!({"run": run, "action": "stop"})));
}

#[test]
fn one_5xx_between_two_answers_below_500_is_not_down() {
    let user = User::with_fake_agent().with_env("FLOTTILLE_TEST_READY_PROBE_MS", "300");
    let (agent, mcp, workspace) = session(&user);
    let (run, _) = status_server(&user, &mcp, &workspace);
    prompted(&user, &["[flottille:command-ready]", &run]);

    answer_with(&workspace, "502\n200");

    eventually("the 502 answered", || {
        std::fs::read_to_string(workspace.join("status")).is_ok_and(|left| left == "200")
    });
    // Three more probes, each answered 200.
    std::thread::sleep(Duration::from_millis(1000));
    never_prompted(&user, "[flottille:command-down]");
    assert_eq!(listed_run(&user, &agent, &run)["ready"], "ready");
    ok(mcp.call("run_status", json!({"run": run, "action": "stop"})));
}

#[test]
fn a_ready_command_that_fails_is_down_then_ready_again() {
    let user = User::with_fake_agent().with_env("FLOTTILLE_TEST_READY_PROBE_MS", "300");
    let (agent, mcp, workspace) = session(&user);
    with_tasks(
        &user,
        &workspace,
        "\n[tasks.db]\nline = \"./db.sh\"\nserve = true\nready = { command = \"./ping.sh\" }\n",
        &[
            ("db.sh", "#!/bin/sh\ntouch up\nexec sleep 300\n"),
            ("ping.sh", "#!/bin/sh\ntest -f up\n"),
        ],
    );
    let run = run_id(&ok(
        mcp.call("run", json!({"task": "db", "notify": "ready"}))
    ));
    prompted(&user, &["[flottille:command-ready]", &run]);

    std::fs::remove_file(workspace.join("up")).unwrap();

    let down = prompted(&user, &["[flottille:command-down]", &run]);
    assert!(
        down.contains(&format!(
            "run {run}: db stopped answering (it still runs): `./ping.sh` failed twice in a row"
        )),
        "{down}"
    );
    assert_eq!(listed_run(&user, &agent, &run)["ready"], "down");
    std::fs::write(workspace.join("up"), "").unwrap();
    let again = prompted(&user, &["[flottille:command-ready]", &run, "ready again"]);
    assert!(
        again.contains(&format!("run {run}: db is ready again")),
        "{again}"
    );
    assert_eq!(listed_run(&user, &agent, &run)["ready"], "ready");
    ok(mcp.call("run_status", json!({"run": run, "action": "stop"})));
}

#[test]
fn a_down_line_not_ended_yet_is_told_once() {
    let user = User::with_fake_agent();
    let (agent, mcp, workspace) = session(&user);
    let port = free_port();
    let server = common::fake_server();
    with_tasks(
        &user,
        &workspace,
        &format!(
            "\n[tasks.api]\nline = \"./api.sh\"\nserve = true\n\
             ready = {{ url = \"http://127.0.0.1:{port}\" }}\ndown = {{ line = \"crashed\" }}\n"
        ),
        // Says `crashed` without ending its line while it still answers, so that a probe makes
        // it ready again; then more of that same line once the test created `more`.
        &[(
            "api.sh",
            &format!(
                "#!/bin/sh\n{server} --listen {port} > /dev/null &\n\
                 while [ ! -e crash ]; do sleep 0.1; done\nprintf 'crashed'\n\
                 while [ ! -e more ]; do sleep 0.1; done\nprintf ', still the same line'\n\
                 exec sleep 300\n",
                server = server.display()
            ),
        )],
    );
    let run = run_id(&ok(
        mcp.call("run", json!({"task": "api", "notify": "ready"}))
    ));
    prompted(&user, &["[flottille:command-ready]", &run]);

    std::fs::write(workspace.join("crash"), "").unwrap();
    prompted(&user, &["[flottille:command-down]", &run]);
    prompted(&user, &["[flottille:command-ready]", &run, "ready again"]);
    std::fs::write(workspace.join("more"), "").unwrap();

    eventually("the rest of the line in its output", || {
        ok(mcp.call("run_status", json!({"run": run}))).contains("still the same line")
    });
    // What a second down would take to be delivered.
    std::thread::sleep(Duration::from_millis(800));
    assert_eq!(told(&user, "command-down", &run), 1);
    assert_eq!(listed_run(&user, &agent, &run)["ready"], "ready");
    ok(mcp.call("run_status", json!({"run": run, "action": "stop"})));
}

#[test]
fn a_run_that_ends_while_down_is_told_by_its_end_alone() {
    let user = User::with_fake_agent();
    let (agent, mcp, workspace) = session(&user);
    with_tasks(&user, &workspace, FLAKY_TASK, &[FLAKY]);
    let run = run_id(&ok(
        mcp.call("run", json!({"task": "web", "notify": "ready"}))
    ));
    prompted(&user, &["[flottille:command-ready]", &run]);
    std::fs::write(workspace.join("crash"), "").unwrap();
    prompted(&user, &["[flottille:command-down]", &run]);

    std::fs::write(workspace.join("end"), "").unwrap();

    let ended = prompted(&user, &["[flottille:command-ended]", &run]);
    assert!(ended.contains("exited with code 3"), "{ended}");
    assert!(!ended.contains("before it was ready"), "{ended}");
    never_prompted(&user, "ready again");
    assert_eq!(told(&user, "command-ended", &run), 1);
    assert_eq!(told(&user, "command-down", &run), 1);
    assert_eq!(told(&user, "command-ready", &run), 1);
    assert_eq!(listed_run(&user, &agent, &run)["state"], "exited");
}

#[test]
fn a_task_without_down_whose_ready_is_a_line_is_never_down() {
    let user = User::with_fake_agent().with_env("FLOTTILLE_TEST_READY_PROBE_MS", "300");
    let (agent, mcp, workspace) = session(&user);
    with_tasks(
        &user,
        &workspace,
        "\n[tasks.web]\nline = \"./flaky.sh\"\nserve = true\nready = { line = \"up\" }\n",
        &[FLAKY],
    );
    let run = run_id(&ok(
        mcp.call("run", json!({"task": "web", "notify": "ready"}))
    ));
    prompted(&user, &["[flottille:command-ready]", &run]);

    std::fs::write(workspace.join("crash"), "").unwrap();

    eventually("the crash in its output", || {
        ok(mcp.call("run_status", json!({"run": run}))).contains("crashed")
    });
    never_prompted(&user, "[flottille:command-down]");
    assert_eq!(listed_run(&user, &agent, &run)["ready"], "ready");
    let status = ok(mcp.call("run_status", json!({"run": run})));
    assert!(!status.contains("down since"), "{status}");
    ok(mcp.call("run_status", json!({"run": run, "action": "stop"})));
}

// What a launcher like pnpm leaves: a `sh` in a process group of its own, which it never waits
// for, taken in by the daemon once the launcher ended.

/// Writes the scripts of the tasks that go through the fake pnpm in the workspace: `pnpm` leaves
/// a `sleep 300` behind and ends, `pnpm-brief` leaves one that ends by itself at once, and
/// `pnpm-waits` leaves a `sleep 300` behind and runs 3 s more. Each writes the left shell's pid
/// to `grandchild.<its own pid>`.
fn launcher_scripts(workspace: &std::path::Path) {
    use std::os::unix::fs::PermissionsExt;
    let launcher = fake_pnpm();
    for (name, left, then) in [
        ("pnpm.sh", "sleep 300", ""),
        ("pnpm-brief.sh", "sleep 0.2", ""),
        ("pnpm-waits.sh", "sleep 300", "sleep 3\n"),
    ] {
        let path = workspace.join(name);
        std::fs::write(
            &path,
            format!(
                "#!/bin/sh\n{} \"grandchild.$$\" '{left}'\n{then}",
                launcher.display()
            ),
        )
        .unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
}

/// The pids of the shells the fake pnpm left in the workspace, one per run, once `count` were.
fn grandchildren(workspace: &std::path::Path, count: usize) -> Vec<u64> {
    let mut pids = Vec::new();
    eventually("the left shells' pids", || {
        pids = std::fs::read_dir(workspace)
            .unwrap()
            .filter_map(|entry| {
                let entry = entry.ok()?;
                let name = entry.file_name().into_string().ok()?;
                let rest = name.strip_prefix("grandchild.")?;
                rest.parse::<u64>().ok()?;
                std::fs::read_to_string(entry.path())
                    .ok()?
                    .trim()
                    .parse()
                    .ok()
            })
            .collect();
        pids.len() == count
    });
    pids
}

/// The pid of the process's parent, from its `stat` (`ppid` comes after the name).
fn parent_of(stat: &str) -> u64 {
    let (_, after) = stat.rsplit_once(')').unwrap();
    after.split_whitespace().nth(1).unwrap().parse().unwrap()
}

/// The daemon's children that ended and that nobody waited for.
fn zombies_of(daemon: u64) -> Vec<u64> {
    std::fs::read_dir("/proc")
        .unwrap()
        .filter_map(|entry| entry.ok()?.file_name().to_str()?.parse::<u64>().ok())
        .filter(|pid| {
            std::fs::read_to_string(format!("/proc/{pid}/stat")).is_ok_and(|stat| {
                let state = stat.rsplit_once(')').unwrap().1.trim_start();
                state.starts_with('Z') && parent_of(&stat) == daemon
            })
        })
        .collect()
}

#[test]
fn a_grandchild_in_its_own_group_is_reaped() {
    let user = User::with_fake_agent();
    let (_, mcp, workspace) = session(&user);
    launcher_scripts(&workspace);
    let daemon = user.status()["pid"].as_u64().unwrap();

    let answer = ok(mcp.call("run", json!({"task": "pnpm-brief"})));

    assert!(answer.contains("exited with code 0"), "{answer}");
    let left = grandchildren(&workspace, 1)[0];
    eventually("the left shell to be waited for", || {
        !alive(left) && !zombies_of(daemon).contains(&left)
    });
}

#[test]
fn a_grandchild_left_outside_any_run_is_reaped() {
    use std::os::unix::fs::PermissionsExt;
    // A `gh --version` that leaves a shell behind through the launcher: started in a group of its own in
    // the daemon's session, as every command line the daemon runs outside a run is, so the shell
    // it leaves is in a group of its own in the daemon's session too.
    let user = User::new();
    let bin = user.path("left-bin");
    let left = user.path("left");
    std::fs::create_dir_all(&left).unwrap();
    std::fs::create_dir_all(&bin).unwrap();
    std::fs::write(
        bin.join("gh"),
        format!(
            "#!/bin/sh\n[ \"$1\" = --version ] || exit 1\ncd '{}'\n\
             {} \"grandchild.$$\" 'sleep 0.2'\necho 'gh version 2.60.0'\n",
            left.display(),
            fake_pnpm().display()
        ),
    )
    .unwrap();
    std::fs::set_permissions(bin.join("gh"), std::fs::Permissions::from_mode(0o755)).unwrap();
    let path = format!(
        "{}:{}",
        bin.display(),
        std::env::var("PATH").unwrap_or_default()
    );
    let user = user.with_env("PATH", &path);
    let folder = user.path("work/shop");
    std::fs::create_dir_all(&folder).unwrap();
    user.write_project_file(
        "shop",
        &format!(
            "folder = \"{}\"\n\n[[repositories]]\npath = \"api\"\n\
             forge = {{ kind = \"github\", repository = \"acme/api\" }}\n",
            folder.display()
        ),
    );
    let daemon = user.status()["pid"].as_u64().unwrap();

    user.call("project.programs", json!({"name": "shop"}))
        .unwrap();

    let shells = grandchildren(&left, 1);
    eventually("the left shell to be waited for", || {
        let zombies = zombies_of(daemon);
        shells
            .iter()
            .all(|pid| !alive(*pid) && !zombies.contains(pid))
    });
}

#[test]
fn a_grandchild_in_its_own_group_is_ended_with_its_run() {
    let user = User::with_fake_agent();
    let (_, mcp, workspace) = session(&user);
    launcher_scripts(&workspace);

    let answer = ok(mcp.call("run", json!({"task": "pnpm"})));

    assert!(answer.contains("exited with code 0"), "{answer}");
    let left = grandchildren(&workspace, 1)[0];
    eventually("the left shell to be ended", || !alive(left));
}

/// What a run left in a session of its own, or the test started: ended with the test.
struct Left(u64);

impl Drop for Left {
    fn drop(&mut self) {
        if alive(self.0) {
            // SAFETY: kill has no memory precondition; the process is one the test had started.
            unsafe { libc::kill(self.0 as libc::pid_t, libc::SIGKILL) };
        }
    }
}

/// The pid a script wrote in `file`, once it did.
fn written_pid(file: &std::path::Path) -> u64 {
    let mut pid = None;
    eventually(&format!("a pid in {}", file.display()), || {
        pid = std::fs::read_to_string(file)
            .ok()
            .and_then(|text| text.trim().parse().ok());
        pid.is_some()
    });
    pid.unwrap()
}

/// A task `tests` that starts a server in a session of its own, as a test runner does, on `port`,
/// its pid written to `preview.pid`, then does `then`.
fn with_a_preview(user: &User, workspace: &std::path::Path, port: u16, then: &str) {
    with_tasks(
        user,
        workspace,
        "\n[tasks.tests]\nline = \"./tests.sh\"\nserve = true\n",
        &[
            (
                "tests.sh",
                &format!("#!/bin/sh\nsetsid ./preview.sh &\n{then}\n"),
            ),
            (
                "preview.sh",
                &format!(
                    "#!/bin/sh\necho $$ > preview.pid\nexec {} --listen {port}\n",
                    common::fake_server().display()
                ),
            ),
        ],
    );
}

fn session_id(pid: u64) -> u64 {
    let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).unwrap();
    let (_, after) = stat.rsplit_once(')').unwrap();
    after.split_whitespace().nth(3).unwrap().parse().unwrap()
}

#[test]
fn a_stopped_run_ends_a_child_of_another_session() {
    let user = User::with_fake_agent();
    let (_, mcp, workspace) = session(&user);
    let port = free_port();
    with_a_preview(&user, &workspace, port, "exec sleep 300");
    let run = run_id(&ok(mcp.call("run", json!({"task": "tests"}))));
    let preview = written_pid(&workspace.join("preview.pid"));
    let _left = Left(preview);
    assert_eq!(session_id(preview), preview, "it leads no session");
    eventually("the port taken", || {
        std::net::TcpStream::connect(("127.0.0.1", port)).is_ok()
    });

    ok(mcp.call("run_status", json!({"run": run, "action": "stop"})));

    eventually("the server to be ended", || !alive(preview));
    std::net::TcpListener::bind(("127.0.0.1", port)).expect("the port is still taken");
}

/// A task `tests` that starts `script` in a session of its own, still its launcher when it is
/// stopped, `with` before it.
fn with_a_script(user: &User, workspace: &std::path::Path, with: &str, script: &str) {
    with_tasks(
        user,
        workspace,
        "\n[tasks.tests]\nline = \"./tests.sh\"\nserve = true\n",
        &[
            (
                "tests.sh",
                &format!("#!/bin/sh\n{with}setsid ./left.sh &\nexec sleep 300\n"),
            ),
            ("left.sh", &format!("#!/bin/sh\n{script}\n")),
        ],
    );
}

#[test]
fn a_daemonized_helper_that_listens_stays_when_its_run_is_stopped() {
    use std::os::unix::fs::PermissionsExt;
    let user = User::with_fake_agent();
    let (_, mcp, workspace) = session(&user);
    let port = free_port();
    // As the first call of a build tool starts its daemon: `setsid -f` ends once it forked it.
    with_a_script(
        &user,
        &workspace,
        "setsid -f ./helper.sh\n",
        "echo $$ > left.pid; exec sleep 300",
    );
    let helper = workspace.join("helper.sh");
    std::fs::write(
        &helper,
        format!(
            "#!/bin/sh\necho $$ > helper.pid\nexec {} --listen {port}\n",
            common::fake_server().display()
        ),
    )
    .unwrap();
    std::fs::set_permissions(&helper, std::fs::Permissions::from_mode(0o755)).unwrap();
    let run = run_id(&ok(mcp.call("run", json!({"task": "tests"}))));
    let helper = written_pid(&workspace.join("helper.pid"));
    let left = written_pid(&workspace.join("left.pid"));
    let _left = (Left(helper), Left(left));
    let listens = || std::net::TcpStream::connect(("127.0.0.1", port)).is_ok();
    eventually("the helper listens", listens);

    ok(mcp.call("run_status", json!({"run": run, "action": "stop"})));

    eventually("what the run still held to be ended", || !alive(left));
    assert!(alive(helper) && listens(), "the detached helper was ended");
}

#[test]
fn a_server_a_stopped_run_left_is_asked_to_close_before_it_is_killed() {
    let user = User::with_fake_agent().with_env("FLOTTILLE_TEST_RUN_GRACE_MS", "2000");
    let (_, mcp, workspace) = session(&user);
    // It closes on `SIGTERM`; the one it started ignores it.
    with_a_script(
        &user,
        &workspace,
        "",
        "trap 'echo closed > closed; exit' TERM\n\
         (trap '' TERM; exec setsid sh -c 'echo $$ > deaf.pid; while :; do sleep 0.2; done') &\n\
         echo $$ > left.pid\nwhile :; do sleep 0.1; done",
    );
    let run = run_id(&ok(mcp.call("run", json!({"task": "tests"}))));
    let left = written_pid(&workspace.join("left.pid"));
    let deaf = written_pid(&workspace.join("deaf.pid"));
    let _left = (Left(left), Left(deaf));

    ok(mcp.call("run_status", json!({"run": run, "action": "stop"})));

    assert!(workspace.join("closed").exists(), "killed before it closed");
    eventually("both to be ended", || !alive(left) && !alive(deaf));
}

#[test]
fn a_process_of_the_user_s_with_the_same_name_stays_when_a_run_is_stopped() {
    let user = User::with_fake_agent();
    let (_, mcp, workspace) = session(&user);
    with_a_preview(&user, &workspace, 0, "exec sleep 300");
    let run = run_id(&ok(mcp.call("run", json!({"task": "tests"}))));
    let preview = written_pid(&workspace.join("preview.pid"));
    let _left = Left(preview);
    // The same program, started by the user: with no marker, and with another run's.
    let mut own: Vec<_> = [None, Some("0123456789ab")]
        .into_iter()
        .map(|marker| {
            let mut command = std::process::Command::new(common::fake_server());
            command
                .args(["--listen", "0"])
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .env_remove("FLOTTILLE_RUN");
            if let Some(marker) = marker {
                command.env("FLOTTILLE_RUN", marker);
            }
            command.spawn().unwrap()
        })
        .collect();
    let _own: Vec<Left> = own.iter().map(|child| Left(child.id() as u64)).collect();

    ok(mcp.call("run_status", json!({"run": run, "action": "stop"})));
    eventually("the run's server to be ended", || !alive(preview));

    let stayed: Vec<bool> = own.iter().map(|child| alive(child.id() as u64)).collect();
    for child in &mut own {
        let _ = child.kill();
        let _ = child.wait();
    }
    assert_eq!(stayed, [true, true], "a process of the user's was ended");
}

#[test]
fn a_run_that_ends_by_itself_leaves_what_it_detached() {
    let user = User::with_fake_agent();
    let (_, mcp, workspace) = session(&user);
    with_a_preview(
        &user,
        &workspace,
        0,
        "while [ ! -s preview.pid ]; do sleep 0.1; done",
    );

    let run = run_id(&ok(mcp.call("run", json!({"task": "tests"}))));
    let preview = written_pid(&workspace.join("preview.pid"));
    let _left = Left(preview);
    eventually("the run's end", || {
        ok(mcp.call("run_status", json!({"run": run}))).contains("exited with code 0")
    });

    std::thread::sleep(Duration::from_millis(500));
    assert!(alive(preview), "what the run detached was ended");
}

#[test]
fn the_daemon_leaves_no_zombie_after_runs_end_stop_and_time_out() {
    let user = User::with_fake_agent();
    let (agent, mcp, workspace) = session(&user);
    launcher_scripts(&workspace);
    let daemon = user.status()["pid"].as_u64().unwrap();

    // Ends by itself within its call.
    let ended = ok(mcp.call("run", json!({"task": "pnpm"})));
    assert!(ended.contains("exited with code 0"), "{ended}");
    // Stopped by the user.
    let stopped = start(&mcp, "pnpm-waits");
    grandchildren(&workspace, 2);
    user.call("run.stop", json!({"run": stopped})).unwrap();
    // Past its call's time, then ending by itself.
    let timed_out = start(&mcp, "pnpm-waits");
    prompted(&user, &["[flottille:command-ended]", &timed_out]);

    let left = grandchildren(&workspace, 3);
    let commands = listed(&user, &agent);
    assert!(
        commands.iter().all(|command| command["state"] != "running"),
        "{commands:?}"
    );
    eventually("every left shell ended and waited for", || {
        left.iter().all(|pid| !alive(*pid)) && zombies_of(daemon).is_empty()
    });
}

#[test]
fn a_child_the_daemon_waits_itself_is_not_reaped_by_the_sweep() {
    let user = User::with_fake_agent();
    let (_, mcp, workspace) = session(&user);
    launcher_scripts(&workspace);

    // Each run's own end is read by its owner, while the strays the launcher leaves end around
    // it and the daemon sweeps for them.
    for _ in 0..15 {
        let brief = ok(mcp.call("run", json!({"task": "pnpm-brief"})));
        assert!(brief.contains("exited with code 0"), "{brief}");
        let quick = ok(mcp.call("run", json!({"task": "quick"})));
        assert!(quick.contains("exited with code 0"), "{quick}");
    }
}

// A run is never stopped by no one, and says who stopped it (#1548).

/// The state `run.list` gives the session's run `run`.
fn state_of(user: &User, agent: &str, run: &str) -> String {
    listed(user, agent)
        .iter()
        .find(|listed| listed["run"] == run)
        .unwrap_or_else(|| panic!("run {run} is not listed"))["state"]
        .as_str()
        .unwrap()
        .to_owned()
}

/// The seed the session started runs on after what interrupted its call, to its own end, which
/// the agent is told.
fn the_seed_goes_on_to_its_end(user: &User, agent: &str, workspace: &std::path::Path) {
    eventually("the seed to run", || !listed(user, agent).is_empty());
    let run = listed(user, agent)[0]["run"].as_str().unwrap().to_owned();
    std::thread::sleep(Duration::from_millis(1500));
    assert_eq!(
        state_of(user, agent, &run),
        "running",
        "the run was stopped"
    );

    std::fs::write(workspace.join("seeded"), "").unwrap();

    eventually("the seed's end", || state_of(user, agent, &run) == "exited");
    let prompt = prompted(user, &["[flottille:command-ended]", &run]);
    assert!(prompt.contains("exited with code 0"), "{prompt}");
    assert!(prompt.contains("seeded"), "{prompt}");
    // Once: neither the call given up nor a second delivery says it again.
    std::thread::sleep(Duration::from_millis(800));
    let told = prompts(user)
        .iter()
        .filter(|p| p.contains("[flottille:command-ended]") && p.contains(&run))
        .count();
    assert_eq!(told, 1, "{:?}", prompts(user));
}

/// A session whose first turn runs the seed through Flottille's MCP server, as Claude Code
/// does: a cancel of the turn while the call waits gives the call up.
fn seeding_session(user: &User) -> (String, Mcp, PathBuf) {
    user.fake_script(json!({"turns": [
        {"when": "hello", "do": [{"mcp": {"tool": "run",
            "arguments": {"task": "seed", "timeout": 600}, "keyed": true,
            "cancellable": true}}]}
    ]}));
    session(user)
}

#[test]
fn a_run_past_its_call_timeout_goes_on_to_its_end() {
    let user = User::with_fake_agent();
    let (agent, mcp, workspace) = session(&user);

    let answer = ok(mcp.call("run", json!({"task": "seed", "timeout": 1})));

    assert!(answer.contains("it keeps going"), "{answer}");
    the_seed_goes_on_to_its_end(&user, &agent, &workspace);
}

#[test]
fn a_cancelled_call_does_not_stop_its_run() {
    let user = User::with_fake_agent();
    let (agent, mcp, workspace) = session(&user);

    mcp.call_given_up("run", json!({"task": "seed", "timeout": 600}), || {
        !listed(&user, &agent).is_empty()
    });

    the_seed_goes_on_to_its_end(&user, &agent, &workspace);
}

#[test]
fn a_delivery_that_interrupts_the_agent_s_turn_does_not_stop_its_runs() {
    let user = User::with_fake_agent();
    let (agent, _mcp, workspace) = seeding_session(&user);
    eventually("the seed to run", || !listed(&user, &agent).is_empty());
    let delivery = user
        .call(
            "agent.send",
            json!({"agent": agent, "message": "Look at this first."}),
        )
        .unwrap()["delivery"]
        .as_str()
        .unwrap()
        .to_owned();

    // The message sent at once cancels the turn, and the agent gives its call up.
    user.call(
        "agent.send_now",
        json!({"agent": agent, "delivery": delivery}),
    )
    .unwrap();

    eventually("the call given up", || {
        user.received()
            .iter()
            .any(|record| record["mcp"]["cancelled"] == true)
    });
    the_seed_goes_on_to_its_end(&user, &agent, &workspace);
}

#[test]
fn a_stopped_run_says_who_stopped_it() {
    let user = User::with_fake_agent();
    let (agent, mcp, workspace) = session(&user);
    let said = |run: &str| ok(mcp.call("run_status", json!({"run": run})));

    // Its agent.
    let own = start(&mcp, "server");
    ok(mcp.call("run_status", json!({"run": own, "action": "stop"})));
    assert!(
        said(&own).contains("was stopped by the agent that started it"),
        "{}",
        said(&own)
    );

    // The user.
    let users = start(&mcp, "server");
    user.call("run.stop", json!({"run": users})).unwrap();
    eventually("the user's stop", || {
        state_of(&user, &agent, &users) == "stopped"
    });
    assert!(
        said(&users).contains("was stopped by the user"),
        "{}",
        said(&users)
    );

    // A signal from outside Flottille: the system's, or someone's kill.
    let victim = start(&mcp, "victim");
    let pid = workspace.join("victim.pid");
    eventually("the victim's pid", || pid.exists());
    let pid = std::fs::read_to_string(&pid).unwrap();
    let killed = std::process::Command::new("kill")
        .args(["-9", pid.trim()])
        .status()
        .unwrap();
    assert!(killed.success());
    eventually("the kill", || state_of(&user, &agent, &victim) == "exited");
    assert!(
        said(&victim)
            .contains("was killed by signal 9 (SIGKILL) from outside Flottille: the system's out-of-memory killer, or a kill"),
        "{}",
        said(&victim)
    );

    // Its session ending: what the window and the logs read say so.
    let watch = user.watch(&[]);
    let session_s = start(&mcp, "server");
    user.call("agent.stop", json!({"agent": agent})).unwrap();
    let events = watch
        .until(|event| event["name"] == "run.ended" && event["data"]["run"] == session_s.as_str());
    let ended = events.last().unwrap();
    assert_eq!(ended["data"]["stopped_by"], "session", "{ended}");
    // Read back by its session once the user resumed it.
    let mcp = resumed(&user, &agent);
    assert!(
        said_by(&mcp, &session_s).contains("was stopped because its session ended"),
        "{}",
        said_by(&mcp, &session_s)
    );
}

fn said_by(mcp: &Mcp, run: &str) -> String {
    ok(mcp.call("run_status", json!({"run": run})))
}

/// The session resumed by the user: its MCP session, the one its new process was given.
fn resumed(user: &User, agent: &str) -> Mcp {
    let reopened = || {
        ["session/resume", "session/load"]
            .iter()
            .flat_map(|method| user.received_requests(method))
            .collect::<Vec<Value>>()
    };
    user.resume(agent);
    user.call("agent.send", json!({"agent": agent, "message": "go on"}))
        .unwrap();
    eventually("the session reopened", || !reopened().is_empty());
    let server = &reopened()[0]["params"]["mcpServers"][0];
    let authorization = server["headers"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|h| h["name"] == "Authorization")
        .and_then(|h| h["value"].as_str())
        .unwrap_or_default()
        .to_owned();
    Mcp::initialize(server["url"].as_str().unwrap(), &authorization)
}

/// What the daemon gives the user of a run: `run.output`, which reads an ended one from the store.
fn shown(user: &User, run: &str) -> Value {
    user.call("run.output", json!({"run": run})).unwrap()
}

#[test]
fn a_stopped_run_says_who_stopped_it_to_the_user() {
    let user = User::with_fake_agent();
    let (agent, mcp, _) = session(&user);

    let own = start(&mcp, "server");
    ok(mcp.call("run_status", json!({"run": own, "action": "stop"})));
    let users = start(&mcp, "server");
    user.call("run.stop", json!({"run": users})).unwrap();
    let running = start(&mcp, "server");

    assert_eq!(shown(&user, &own)["stopped_by"], "agent");
    assert_eq!(shown(&user, &users)["stopped_by"], "user");
    assert_eq!(listed_run(&user, &agent, &users)["stopped_by"], "user");
    assert_eq!(shown(&user, &running)["stopped_by"], Value::Null);
}

#[test]
fn the_user_s_stop_on_a_turn_stops_the_run_it_waits_on() {
    let user = User::with_fake_agent();
    let (agent, _mcp, _) = seeding_session(&user);
    eventually("the seed to run", || !listed(&user, &agent).is_empty());
    let run = listed(&user, &agent)[0]["run"].as_str().unwrap().to_owned();

    user.call("agent.cancel", json!({"agent": agent})).unwrap();

    eventually("the seed stopped", || {
        state_of(&user, &agent, &run) == "stopped"
    });
    assert_eq!(shown(&user, &run)["stopped_by"], "user");
    // The user stopped the agent: no turn starts by itself to tell it.
    never_prompted(&user, &run);
}

#[test]
fn a_run_stopped_by_flottille_stopping_says_so() {
    let user = User::with_fake_agent();
    let (_, mcp, _) = session(&user);
    let run = start(&mcp, "server");

    let stop = user.run(&["daemon", "stop"]);
    assert!(
        stop.status.success(),
        "{}",
        String::from_utf8_lossy(&stop.stderr)
    );

    // Read through the daemon the next command starts.
    let shown = shown(&user, &run);
    assert_eq!(shown["state"], "interrupted", "{shown}");
    assert_eq!(shown["stopped_by"], "daemon", "{shown}");
}

/// A note pinned while the session's run call waits, and a message sent at once: the call answers
/// early with the note (#1558), or is given up first and the note goes in a prompt (#1548). Either
/// way it reaches the agent, once.
#[test]
fn a_note_reaches_an_agent_once_when_its_run_call_is_given_up() {
    let user = User::with_fake_agent();
    let (agent, mcp, _) = seeding_session_that_goes_on(&user);
    eventually("the seed to run", || !listed(&user, &agent).is_empty());
    let other = start(&mcp, "ends");
    eventually("the other command's end", || {
        state_of(&user, &agent, &other) == "exited"
    });
    let delivery = user
        .call(
            "agent.send",
            json!({"agent": agent, "message": "Look at this first."}),
        )
        .unwrap()["delivery"]
        .as_str()
        .unwrap()
        .to_owned();

    user.call(
        "agent.send_now",
        json!({"agent": agent, "delivery": delivery}),
    )
    .unwrap();

    prompted(&user, &["Look at this first."]);
    std::thread::sleep(Duration::from_millis(800));
    let in_answer = user
        .received()
        .iter()
        .filter(|record| record["mcp"]["status"].is_u64())
        .filter(|record| record["mcp"]["body"].to_string().contains(&other))
        .count();
    let in_prompts = prompts(&user)
        .iter()
        .filter(|p| p.contains("[flottille:command-ended]") && p.contains(&other))
        .count();
    assert_eq!(in_answer + in_prompts, 1, "{:?}", prompts(&user));
}

// A run call that waits answers early for an urgent note (#1558).

/// `seeding_session`, its turn going on for a while after the call answered, as an agent's turn
/// does: the fallback has a turn to cancel.
fn seeding_session_that_goes_on(user: &User) -> (String, Mcp, PathBuf) {
    user.fake_script(json!({"turns": [
        {"when": "hello", "do": [{"mcp": {"tool": "run",
            "arguments": {"task": "seed", "timeout": 600}, "keyed": true,
            "cancellable": true}}, {"wait": 4000}]}
    ]}));
    session(user)
}

/// The text the fake agent's own call was answered with, once it was.
fn the_call_s_answer(user: &User) -> String {
    let answered = || {
        user.received()
            .iter()
            .find(|record| record["mcp"]["status"].is_u64())
            .map(|record| {
                record["mcp"]["body"]["result"]["content"][0]["text"]
                    .as_str()
                    .unwrap_or_default()
                    .to_owned()
            })
    };
    eventually("the call's answer", || answered().is_some());
    answered().unwrap()
}

/// The seed runs under the session's call, and the session's own `ends` ended meanwhile: its end
/// is pinned as an urgent note while the call waits. The seed's id and `ends`'s.
fn a_note_pinned_while_the_seed_waits(user: &User, agent: &str, mcp: &Mcp) -> (String, String) {
    eventually("the seed to run", || !listed(user, agent).is_empty());
    let seed = listed(user, agent)[0]["run"].as_str().unwrap().to_owned();
    let other = start(mcp, "ends");
    eventually("the other command's end", || {
        state_of(user, agent, &other) == "exited"
    });
    (seed, other)
}

fn no_cancel(user: &User) {
    assert!(
        user.received_requests("session/cancel").is_empty(),
        "the turn was cancelled"
    );
    assert!(
        !user
            .received()
            .iter()
            .any(|record| record["mcp"]["cancelled"] == true),
        "the call was given up"
    );
}

#[test]
fn a_run_call_answers_early_when_an_urgent_note_is_pinned() {
    let user = User::with_fake_agent();
    let (agent, mcp, _) = seeding_session_that_goes_on(&user);

    let (seed, _) = a_note_pinned_while_the_seed_waits(&user, &agent, &mcp);

    let answer = the_call_s_answer(&user);
    assert!(answer.starts_with(&format!("run {seed}")), "{answer}");
    assert!(answer.contains("is running"), "{answer}");
    assert!(answer.contains("it keeps going"), "{answer}");
    assert_eq!(state_of(&user, &agent, &seed), "running");
}

#[test]
fn the_note_is_in_the_run_call_s_answer_and_the_turn_is_kept() {
    let user = User::with_fake_agent();
    let (agent, mcp, _) = seeding_session_that_goes_on(&user);

    let (_, other) = a_note_pinned_while_the_seed_waits(&user, &agent, &mcp);

    let answer = the_call_s_answer(&user);
    assert!(answer.contains("<flottille-note"), "{answer}");
    assert!(answer.contains("[flottille:command-ended]"), "{answer}");
    assert!(answer.contains(&other), "{answer}");
    assert!(answer.contains("exited with code 3"), "{answer}");
    no_cancel(&user);
    // Read once, in the answer: no prompt says it again.
    never_prompted(&user, &other);
}

#[test]
fn the_fallback_does_not_cancel_a_turn_whose_run_call_took_the_note() {
    let user = User::with_fake_agent().with_env("FLOTTILLE_TEST_CLOCK", "1");
    let (agent, mcp, _) = seeding_session_that_goes_on(&user);
    let (_, other) = a_note_pinned_while_the_seed_waits(&user, &agent, &mcp);
    assert!(the_call_s_answer(&user).contains(&other));

    // Past the fallback, while the turn still goes on.
    user.call("test.advance", json!({"ms": 31_000})).unwrap();
    std::thread::sleep(Duration::from_millis(1500));

    no_cancel(&user);
    never_prompted(&user, &other);
}

#[test]
fn a_run_detached_for_a_note_still_delivers_its_end_once() {
    let user = User::with_fake_agent();
    let (agent, mcp, workspace) = seeding_session_that_goes_on(&user);
    a_note_pinned_while_the_seed_waits(&user, &agent, &mcp);
    assert!(the_call_s_answer(&user).contains("it keeps going"));

    the_seed_goes_on_to_its_end(&user, &agent, &workspace);
}

#[test]
fn another_agent_s_note_does_not_answer_the_run_call() {
    let user = User::with_fake_agent();
    user.fake_script(json!({"turns": [
        {"when": "hello", "do": [{"mcp": {"tool": "run",
            "arguments": {"task": "seed", "timeout": 600}, "keyed": true,
            "cancellable": true}}]},
        {"when": "meanwhile", "do": [{"wait": 6000}]}
    ]}));
    let (agent, _, workspace) = session(&user);
    eventually("the seed to run", || !listed(&user, &agent).is_empty());
    let opened = user.received_requests("session/new").len();
    let answer = user
        .call(
            "agent.run",
            json!({"project": "app", "workspace": "w", "message": "meanwhile"}),
        )
        .unwrap();
    let second = answer["agent"]["id"].as_str().unwrap().to_owned();
    let (url, authorization) = server_of(&user, opened);
    let second_mcp = Mcp::initialize(&url, &authorization);

    // The second agent's command ends while its turn goes on: its note is its own.
    let other = start(&second_mcp, "ends");
    eventually("the other command's end", || {
        state_of(&user, &second, &other) == "exited"
    });
    std::thread::sleep(Duration::from_millis(1000));

    assert!(
        !user
            .received()
            .iter()
            .any(|record| record["mcp"]["status"].is_u64()),
        "the first agent's call answered"
    );
    std::fs::write(workspace.join("seeded"), "").unwrap();
    assert!(the_call_s_answer(&user).contains("exited with code 0"));
}

/// A note that would not fit in what the waiting call's answer leaves of a result does not answer
/// it early: the call goes on waiting, and the fallback handles the note as before (#1558).
#[test]
fn a_note_too_long_for_the_answer_leaves_the_run_call_waiting() {
    let user = User::with_fake_agent().with_env("FLOTTILLE_TEST_CLOCK", "1");
    user.fake_script(json!({"turns": [
        {"when": "hello", "do": [{"mcp": {"tool": "run",
            "arguments": {"task": "noisy", "timeout": 600}, "keyed": true,
            "cancellable": true}}]}
    ]}));
    let (agent, mcp, _) = session(&user);
    eventually("the noisy command to run", || {
        !listed(&user, &agent).is_empty()
    });
    let loud = start(&mcp, "loud");
    eventually("the loud command's end", || {
        state_of(&user, &agent, &loud) == "exited"
    });
    std::thread::sleep(Duration::from_millis(1500));

    assert!(
        !user
            .received()
            .iter()
            .any(|record| record["mcp"]["status"].is_u64()),
        "the call answered for a note it has no room for"
    );
    user.call("test.advance", json!({"ms": 31_000})).unwrap();
    eventually("the call given up", || {
        user.received()
            .iter()
            .any(|record| record["mcp"]["cancelled"] == true)
    });
    let prompt = prompted(&user, &["[flottille:command-ended]", &loud]);
    assert!(prompt.contains("exited with code 0"), "{prompt}");
}

#[test]
fn no_address_error_line_holds_part_of_a_secret() {
    let user = User::with_fake_agent();
    let (_, mcp, workspace) = session(&user);
    // A failing command's last line keeps 300 characters, a printed non-address 200: each token
    // starts 14 before.
    let line = |kept: usize| {
        format!(
            "{} ghp_fakefakefakefakefakefakefake0008 tail",
            "a".repeat(kept - 15)
        )
    };
    let fails = format!("#!/bin/sh\necho '{}' >&2\nexit 3\n", line(300));
    let odd = format!("#!/bin/sh\necho '{}'\n", line(200));
    with_tasks(
        &user,
        &workspace,
        "\n[tasks.web]\nline = \"./booting.sh\"\nserve = true\nurl = { command = \"./where.sh\" }\n\
         [tasks.odd]\nline = \"./booting.sh\"\nserve = true\nurl = { command = \"./odd.sh\" }\n",
        &[BOOTING, ("where.sh", &fails), ("odd.sh", &odd)],
    );

    for task in ["web", "odd"] {
        let answer = ok(mcp.call("run", json!({"task": task})));
        assert!(answer.contains("a [masked]"), "{answer}");
        assert!(!answer.contains("ghp_"), "{answer}");
    }
}
