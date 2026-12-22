//! A task says its recent runs, and where it runs now (`docs/tools.md`, "Tasks and runs"): what
//! `tasks` and `run` tell an agent of the runs of the other sessions and of the user. The agents are
//! the fake ACP agent, in a throwaway repository and temporary XDG folders.

use crate::common;

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use common::User;
use common::mcp::{Mcp, server_of};
use serde_json::json;

const TASKS: &str = "\n[tasks.quick]\nline = \"./quick.sh\"\n\
    [tasks.seed]\nline = \"./seed.sh\"\n\
    [tasks.say]\nline = \"./say.sh --label argument-in-the-line\"\n";

const SCRIPTS: [(&str, &str); 3] = [
    ("quick.sh", "#!/bin/sh\necho quick\n"),
    // Minutes long, as a database's seed: it ends once the test writes `seeded`.
    (
        "seed.sh",
        "#!/bin/sh\necho seeding\nwhile [ ! -f seeded ]; do sleep 0.1; done\n",
    ),
    ("say.sh", "#!/bin/sh\necho said-in-the-output\n"),
];

/// The line said to an agent of the workspace `w` of a task running now in the workspace `x`.
const RUNS_IN_X: &str = "It runs now in workspace x too, apart from any run of yours in \
    workspace w: what it changes there may change under you until it ends.";

/// A project `app` over a throwaway repository holding the scripts, and its workspaces `w`, `x`.
fn project(user: &User) {
    let folder = user.path("work/app");
    user.git_init(&folder);
    for (name, script) in SCRIPTS {
        let path = folder.join(name);
        std::fs::write(&path, script).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    user.git(&folder, &["add", "."]);
    user.git(&folder, &["commit", "--quiet", "-m", "start"]);
    user.call("project.add", json!({"folder": folder, "name": "app"}))
        .unwrap();
    let file = user.project_file("app");
    let mut text = std::fs::read_to_string(&file).unwrap();
    text.push_str(TASKS);
    std::fs::write(&file, text).unwrap();
    for name in ["w", "x"] {
        user.call("workspace.create", json!({"project": "app", "name": name}))
            .unwrap();
        eventually("the workspace", || {
            user.call("workspace.show", json!({"project": "app", "name": name}))
                .unwrap()["state"]
                == "ready"
        });
    }
}

fn workspace_folder(user: &User, name: &str) -> PathBuf {
    let shown = user
        .call("workspace.show", json!({"project": "app", "name": name}))
        .unwrap();
    PathBuf::from(shown["folder"].as_str().unwrap())
}

/// A session in the workspace, named `title`: its agent's id and its MCP session.
fn session(user: &User, workspace: &str, title: &str) -> (String, Mcp) {
    let opened = user.received_requests("session/new").len();
    let answer = user
        .call(
            "agent.run",
            json!({"project": "app", "workspace": workspace, "message": "hello"}),
        )
        .unwrap();
    let id = answer["agent"]["id"].as_str().unwrap().to_owned();
    let (url, authorization) = server_of(user, opened);
    let mcp = Mcp::initialize(&url, &authorization);
    user.call("agent.rename", json!({"agent": id, "title": title}))
        .unwrap();
    (id, mcp)
}

fn eventually(what: &str, mut check: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(20);
    while !check() {
        assert!(Instant::now() < deadline, "{what} never happened");
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn call(mcp: &Mcp, tool: &str, args: serde_json::Value) -> String {
    let answer = mcp.call(tool, args);
    assert!(!answer.error, "an error: {}", answer.text);
    answer.text
}

fn run(mcp: &Mcp, task: &str) -> String {
    call(mcp, "run", json!({"task": task, "timeout": 20}))
}

/// Starts the seed, which keeps running until [`end_seed`]: its run's id.
fn start_seed(mcp: &Mcp) -> String {
    let text = call(mcp, "run", json!({"task": "seed", "timeout": 1}));
    let id = text
        .split_once("run ")
        .and_then(|(_, rest)| rest.split_once(':'))
        .unwrap_or_else(|| panic!("no run in {text}"))
        .0;
    id.to_owned()
}

fn end_seed(mcp: &Mcp, folder: &Path, id: &str) {
    std::fs::write(folder.join("seeded"), "").unwrap();
    eventually("the seed's end", || {
        call(mcp, "run_status", json!({"run": id})).contains("exited with code 0")
    });
    std::fs::remove_file(folder.join("seeded")).unwrap();
}

fn show(mcp: &Mcp, task: &str) -> String {
    call(mcp, "tasks", json!({"action": "show", "name": task}))
}

fn list(mcp: &Mcp) -> String {
    call(mcp, "tasks", json!({"action": "list"}))
}

fn line_of<'a>(list: &'a str, task: &str) -> &'a str {
    list.lines()
        .find(|line| line.starts_with(&format!("- {task}: ")))
        .unwrap_or_else(|| panic!("no {task} in {list}"))
}

/// `text` with each time of day (`14:02`) written `T`.
fn untimed(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::new();
    let mut at = 0;
    while at < chars.len() {
        let time = chars.get(at..at + 5).is_some_and(|five| {
            five.iter().enumerate().all(|(i, c)| match i {
                2 => *c == ':',
                _ => c.is_ascii_digit(),
            })
        });
        if time {
            out.push('T');
            at += 5;
        } else {
            out.push(chars[at]);
            at += 1;
        }
    }
    out
}

/// The `Last runs` of a task shown, its lines.
fn history(shown: &str) -> Vec<String> {
    let (_, runs) = shown
        .split_once("\nLast runs:\n")
        .unwrap_or_else(|| panic!("no last runs in {shown}"));
    runs.lines().map(untimed).collect()
}

#[test]
fn tasks_show_says_the_last_runs_of_a_task_in_every_workspace() {
    let user = User::with_fake_agent();
    project(&user);
    let (_, here) = session(&user, "w", "Fix the sign-in");
    let (_, there) = session(&user, "x", "Login retries");
    assert!(
        !show(&here, "quick").contains("Last runs"),
        "a task never run has none"
    );
    run(&here, "quick");
    run(&there, "quick");
    let by_user = user
        .call("task.run", json!({"project": "app", "name": "quick"}))
        .unwrap()["run"]
        .as_str()
        .unwrap()
        .to_owned();
    eventually("the user's run's end", || {
        user.call("run.output", json!({"run": by_user})).unwrap()["state"] == "exited"
    });
    assert_eq!(
        history(&show(&here, "quick")),
        [
            "- T, exited with code 0, in main (the user)",
            "- T, exited with code 0, in workspace x (session \"Login retries\")",
            "- T, exited with code 0, in workspace w (you)",
        ]
    );
    // Five at most, the newest.
    for _ in 0..4 {
        run(&there, "quick");
    }
    let runs = history(&show(&here, "quick"));
    assert_eq!(runs.len(), 5, "{runs:?}");
    assert_eq!(
        runs[4], "- T, exited with code 0, in main (the user)",
        "{runs:?}"
    );
}

#[test]
fn tasks_list_says_a_task_running_now_elsewhere() {
    let user = User::with_fake_agent();
    project(&user);
    let (_, here) = session(&user, "w", "Fix the sign-in");
    let (_, there) = session(&user, "x", "Login retries");
    run(&there, "quick");
    let seed = start_seed(&there);
    let listed = list(&here);
    assert!(
        untimed(line_of(&listed, "seed"))
            .ends_with("; running now in workspace x for session \"Login retries\" since T"),
        "{listed}"
    );
    // Only what runs now: not what ended.
    assert_eq!(line_of(&listed, "quick"), "- quick: `./quick.sh`");
    // Elsewhere: not what runs in the agent's own workspace.
    assert!(!list(&there).contains("running now"), "{}", list(&there));
    end_seed(&there, &workspace_folder(&user, "x"), &seed);
    assert!(!list(&here).contains("running now"), "{}", list(&here));
}

#[test]
fn a_task_running_now_in_another_workspace_says_what_it_changes_may_change_under_you() {
    let user = User::with_fake_agent();
    project(&user);
    let (_, here) = session(&user, "w", "Fix the sign-in");
    let (_, there) = session(&user, "x", "Login retries");
    let seed = start_seed(&there);
    let shown = show(&here, "seed");
    assert!(shown.lines().any(|line| line == RUNS_IN_X), "{shown}");
    assert_eq!(
        history(&shown),
        ["- T, is running, in workspace x (session \"Login retries\")"]
    );
    assert!(!show(&there, "seed").contains("may change under you"));
    end_seed(&there, &workspace_folder(&user, "x"), &seed);
    let shown = show(&here, "seed");
    assert!(!shown.contains("may change under you"), "{shown}");
}

#[test]
fn the_run_answer_of_a_task_another_workspace_runs_says_it() {
    let user = User::with_fake_agent();
    project(&user);
    let (_, here) = session(&user, "w", "Fix the sign-in");
    let (_, there) = session(&user, "x", "Login retries");
    // No one else ran it: the answer is as it always was.
    let alone = run(&here, "quick");
    assert!(alone.starts_with("run "), "{alone}");
    let again = run(&here, "quick");
    assert!(again.starts_with("run "), "{again}");

    let seed = start_seed(&there);
    let mine = call(&here, "run", json!({"task": "seed", "timeout": 1}));
    assert!(mine.starts_with(&format!("{RUNS_IN_X}\nrun ")), "{mine}");

    // Ran there in the last 10 minutes: said too, as ended.
    run(&there, "quick");
    let after = run(&here, "quick");
    let (said, rest) = after.split_once('\n').unwrap();
    assert_eq!(
        untimed(said),
        "It ran in workspace x until T: what it changed may have changed under you."
    );
    assert!(rest.starts_with("run "), "{after}");
    end_seed(&there, &workspace_folder(&user, "x"), &seed);
}

#[test]
fn the_history_holds_no_output_and_no_argument() {
    let user = User::with_fake_agent();
    project(&user);
    let (_, here) = session(&user, "w", "Fix the sign-in");
    let (_, there) = session(&user, "x", "Login retries");
    let ran = run(&there, "say");
    assert!(ran.contains("said-in-the-output"), "{ran}");
    let shown = show(&here, "say");
    assert_eq!(
        history(&shown),
        ["- T, exited with code 0, in workspace x (session \"Login retries\")"]
    );
    assert!(!shown.contains("said-in-the-output"), "{shown}");
    // The task's own line is the project's, said once, above its runs.
    let answered = run(&here, "say");
    let (said, _) = answered.split_once('\n').unwrap();
    assert!(
        said.starts_with("It ran in workspace x until "),
        "{answered}"
    );
    assert!(!said.contains("argument-in-the-line"), "{answered}");
    assert!(!said.contains("say.sh"), "{answered}");
}

#[test]
fn a_run_of_the_agent_s_own_is_you() {
    let user = User::with_fake_agent();
    project(&user);
    let (_, here) = session(&user, "w", "Fix the sign-in");
    run(&here, "quick");
    assert_eq!(
        history(&show(&here, "quick")),
        ["- T, exited with code 0, in workspace w (you)"]
    );
}
