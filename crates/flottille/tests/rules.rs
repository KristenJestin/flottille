//! The scenarios of how agents are told to work (`docs/projects.md`, "Rules"): the user's rules
//! for all projects and a project's own, what an agent reads and proposes of them, the text that
//! says what the gate enforces, and the server's explanation of Flottille. The agents are the fake
//! agent's sessions, driven through their MCP server as their client would, on throwaway
//! repositories and temporary XDG folders.

use crate::common;

use std::path::PathBuf;
use std::time::{Duration, Instant};

use common::User;
use common::mcp::{Answer, Mcp, server_of};
use flottille_core::approval::Delivery;
use flottille_core::store::Store;
use serde_json::{Value, json};

const BOUNDARY: &str = "\n\n__SYSTEM_PROMPT_DYNAMIC_BOUNDARY__\n\n";

/// A project `app` that is one repository, its file starting with a comment, and its ready
/// workspace `login`.
pub(crate) fn project(user: &User) -> PathBuf {
    let folder = user.path("work/app");
    user.git_init(&folder);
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
    let text = std::fs::read_to_string(&file).unwrap();
    std::fs::write(&file, format!("# The user's own words.\n{text}")).unwrap();
    let workspace = user
        .call(
            "workspace.create",
            json!({"project": "app", "name": "login"}),
        )
        .unwrap();
    assert_eq!(workspace["state"], "ready", "{workspace}");
    folder
}

/// A root agent the user started, in `login` or in the project folder: its id and MCP session.
pub(crate) fn root(user: &User, workspace: Option<&str>) -> (String, Mcp) {
    let opened = user.received_requests("session/new").len();
    let mut params = json!({"project": "app", "message": "hello"});
    if let Some(workspace) = workspace {
        params["workspace"] = workspace.into();
    }
    let answer = user.call("agent.run", params).unwrap();
    let (url, authorization) = server_of(user, opened);
    (
        answer["agent"]["id"].as_str().unwrap().to_owned(),
        Mcp::initialize(&url, &authorization),
    )
}

/// The instructions of an agent, split at the cache boundary.
pub(crate) fn instructions(user: &User, agent: &str) -> (String, String) {
    let shown = user.call("agent.show", json!({"agent": agent})).unwrap();
    let text = shown["agent"]["instructions"].as_str().unwrap();
    let (before, after) = text.split_once(BOUNDARY).expect("the cache boundary");
    (before.to_owned(), after.to_owned())
}

fn default_rules(user: &User) -> String {
    user.call("rules.show", json!({})).unwrap()["default"]
        .as_str()
        .unwrap()
        .to_owned()
}

fn eventually(what: &str, check: impl Fn() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(20);
    while !check() {
        assert!(Instant::now() < deadline, "{what} never happened");
        std::thread::sleep(Duration::from_millis(50));
    }
}

pub(crate) fn held(answer: Answer) -> u64 {
    assert!(!answer.error, "an error: {}", answer.text);
    let rest = answer
        .text
        .strip_prefix("Waiting for the user's approval, request #")
        .unwrap_or_else(|| panic!("not held: {}", answer.text));
    rest.split('.').next().unwrap().parse().unwrap()
}

pub(crate) fn done(answer: Answer) -> String {
    assert!(!answer.error, "an error: {}", answer.text);
    assert!(
        !answer.text.starts_with("Waiting for"),
        "held: {}",
        answer.text
    );
    answer.text
}

fn store(user: &User) -> Store {
    Store::open_read_only(&user.path("state/flottille/flottille.db")).unwrap()
}

pub(crate) fn cli(user: &User, args: &[&str]) {
    let output = user.run(args);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

pub(crate) fn settled(user: &User, number: u64) -> Delivery {
    let id = format!("approval-{number}");
    eventually("the answer", || {
        store(user).delivery(&id).unwrap().is_some()
    });
    store(user).delivery(&id).unwrap().unwrap()
}

#[test]
fn the_edited_global_rules_reach_a_new_session() {
    let user = User::with_fake_agent();
    project(&user);
    let (earlier, _) = root(&user, None);
    let default = default_rules(&user);
    let (before, _) = instructions(&user, &earlier);
    assert!(before.contains("# How to work\n\n"), "{before}");
    assert!(before.contains(default.trim()), "{before}");

    let shown = user
        .call("rules.set", json!({"text": "Answer in French.\n"}))
        .unwrap();
    assert_eq!(shown["source"], "global");
    assert_eq!(shown["text"], "Answer in French.\n");
    let (later, _) = root(&user, None);

    // The cache holds: the rules ride in the shared part, before the boundary, and a session
    // already running keeps the ones it started with.
    let (before, after) = instructions(&user, &later);
    assert!(
        before.contains("# How to work\n\nAnswer in French.\n\n---"),
        "{before}"
    );
    assert!(!before.contains(default.trim()) && !after.contains("French"));
    let (kept, _) = instructions(&user, &earlier);
    assert!(kept.contains(default.trim()) && !kept.contains("French"));
    // The user's file in Flottille's configuration folder is the rules.
    assert_eq!(
        std::fs::read_to_string(user.path("config/flottille/rules.md")).unwrap(),
        "Answer in French.\n"
    );
}

/// Sets the user's rules for all projects and the project `app`'s own, as the user would.
fn both(user: &User, global: &str, own: &str) {
    user.call("rules.set", json!({"text": global})).unwrap();
    user.call("rules.set", json!({"project": "app", "text": own}))
        .unwrap();
}

#[test]
fn a_project_s_rules_come_after_the_global_ones() {
    let user = User::with_fake_agent();
    project(&user);
    user.call("rules.set", json!({"text": "Answer in French."}))
        .unwrap();
    let shown = user
        .call(
            "rules.set",
            json!({"project": "app", "text": "Name branches feat/<n>-<topic>."}),
        )
        .unwrap();
    // The editor of the project holds the project's own text, not the global one.
    assert_eq!(shown["source"], "project");
    assert_eq!(shown["text"], "Name branches feat/<n>-<topic>.");
    assert_eq!(shown["global"], "Answer in French.");
    assert_eq!(shown["alone"], false);

    let (agent, _) = root(&user, None);
    let (before, after) = instructions(&user, &agent);

    // The global rules first, shared by every project; the project's own after, under their
    // own heading, so that a project's rule can narrow a global one.
    assert!(
        before.contains("# How to work\n\nAnswer in French."),
        "{before}"
    );
    assert!(!before.contains("feat/"), "{before}");
    assert!(
        after.contains("# This project's rules\n\nName branches feat/<n>-<topic>."),
        "{after}"
    );
    assert!(!after.contains("French"), "{after}");
    let file = std::fs::read_to_string(user.project_file("app")).unwrap();
    assert!(file.starts_with("# The user's own words.\n"), "{file}");
    assert!(file.contains("rules ="), "{file}");
    assert!(!file.contains("rules_alone"), "{file}");
}

#[test]
fn a_project_with_rules_alone_gets_only_its_own() {
    let user = User::with_fake_agent();
    project(&user);
    both(&user, "Answer in French.", "Answer in Spanish.");
    let shown = user
        .call("rules.set", json!({"project": "app", "alone": true}))
        .unwrap();
    assert_eq!(shown["alone"], true, "{shown}");
    // Only the switch changed: the text is kept.
    assert_eq!(shown["text"], "Answer in Spanish.");
    let file = std::fs::read_to_string(user.project_file("app")).unwrap();
    assert!(file.contains("rules_alone = true"), "{file}");

    let (agent, mcp) = root(&user, None);
    let (before, after) = instructions(&user, &agent);

    assert!(
        !before.contains("How to work") && !before.contains("French"),
        "{before}"
    );
    assert!(
        after.contains("# This project's rules\n\nAnswer in Spanish."),
        "{after}"
    );
    assert!(!after.contains("French"), "{after}");
    // The agent is told what the next ones get: the project's alone.
    let read = done(mcp.call("project", json!({"action": "rules"})));
    assert!(read.contains("only this project's own rules"), "{read}");
    assert!(!read.contains("French"), "{read}");
}

#[test]
fn a_project_without_rules_gets_the_global_ones() {
    let user = User::with_fake_agent();
    project(&user);
    user.call("rules.set", json!({"text": "Answer in French."}))
        .unwrap();
    let shown = user.call("rules.show", json!({"project": "app"})).unwrap();
    assert_eq!(shown["source"], "global");
    assert_eq!(shown["text"], "");
    assert_eq!(shown["global"], "Answer in French.");

    let (agent, _) = root(&user, None);
    let (before, after) = instructions(&user, &agent);

    assert!(
        before.contains("# How to work\n\nAnswer in French."),
        "{before}"
    );
    assert!(!after.contains("This project's rules"), "{after}");
}

#[test]
fn a_project_repeating_the_global_rules_gets_them_once() {
    let user = User::with_fake_agent();
    project(&user);
    // As the doc once advised: the global text copied by hand, then the project's own.
    let shown = user
        .call("rules.set", json!({"text": "Answer in French."}))
        .unwrap();
    assert_eq!(shown["repeats"], false);
    let shown = user
        .call(
            "rules.set",
            json!({"project": "app", "text": "Answer in French.\n\nName branches feat/<n>."}),
        )
        .unwrap();
    assert_eq!(shown["repeats"], true, "{shown}");

    let (agent, _) = root(&user, None);
    let (before, after) = instructions(&user, &agent);

    let all = format!("{before}{after}");
    assert_eq!(all.matches("Answer in French.").count(), 1, "{all}");
    assert!(
        before.contains("# How to work\n\nAnswer in French."),
        "{before}"
    );
    assert!(
        after.contains("# This project's rules\n\nName branches feat/<n>."),
        "{after}"
    );
    // No file is rewritten: the project keeps what the user wrote.
    let file = std::fs::read_to_string(user.project_file("app")).unwrap();
    assert!(file.contains("Answer in French."), "{file}");

    // A project that is only the copy has nothing of its own to add.
    user.call(
        "rules.set",
        json!({"project": "app", "text": "Answer in French.\n"}),
    )
    .unwrap();
    let (agent, mcp) = root(&user, None);
    let (before, after) = instructions(&user, &agent);
    assert_eq!(
        format!("{before}{after}")
            .matches("Answer in French.")
            .count(),
        1
    );
    assert!(!after.contains("This project's rules"), "{after}");
    let read = done(mcp.call("project", json!({"action": "rules"})));
    assert!(read.contains("repeat"), "{read}");

    // Alone, nothing is left out: the project's text is all it gets.
    user.call("rules.set", json!({"project": "app", "alone": true}))
        .unwrap();
    let (agent, _) = root(&user, None);
    let (before, after) = instructions(&user, &agent);
    assert!(!before.contains("French"), "{before}");
    assert!(
        after.contains("# This project's rules\n\nAnswer in French."),
        "{after}"
    );
}

#[test]
fn set_rules_takes_rules_alone() {
    let user = User::with_fake_agent();
    project(&user);
    let (_, mcp) = root(&user, None);

    // The switch alone, or with the text; at least one of them.
    let nothing = mcp.call("project", json!({"action": "set_rules"}));
    assert!(
        nothing.error && nothing.text.contains("rules_alone"),
        "{}",
        nothing.text
    );
    let asked = request(
        &user,
        mcp.call(
            "project",
            json!({"action": "set_rules", "text": "Answer in Spanish.", "rules_alone": true}),
        ),
    );
    let number = asked["number"].as_u64().unwrap();
    let says = asked["says"].to_string();
    assert!(
        says.contains("only its own rules") && says.contains("Answer in Spanish."),
        "{says}"
    );
    // Nothing is written while it waits.
    assert!(
        !std::fs::read_to_string(user.project_file("app"))
            .unwrap()
            .contains("rules_alone")
    );
    cli(&user, &["approve", &number.to_string()]);
    let body = settled(&user, number).body;
    assert!(body.contains("Saved."), "{body}");
    let file = std::fs::read_to_string(user.project_file("app")).unwrap();
    assert!(file.contains("rules_alone = true"), "{file}");
    assert!(file.contains("Answer in Spanish."), "{file}");

    // The switch back, alone: the text is kept and the key is gone.
    let number = held(mcp.call(
        "project",
        json!({"action": "set_rules", "rules_alone": false}),
    ));
    cli(&user, &["approve", &number.to_string()]);
    settled(&user, number);
    let file = std::fs::read_to_string(user.project_file("app")).unwrap();
    assert!(!file.contains("rules_alone"), "{file}");
    assert!(file.contains("Answer in Spanish."), "{file}");
}

#[test]
fn reset_to_default_restores_the_text() {
    let user = User::with_fake_agent();
    project(&user);
    let default = default_rules(&user);
    user.call("rules.set", json!({"text": "Answer in French."}))
        .unwrap();
    user.call(
        "rules.set",
        json!({"project": "app", "text": "Answer in Spanish.", "alone": true}),
    )
    .unwrap();

    // The project goes back to following the user's rules, then the user's go back to Flottille's.
    let shown = user.call("rules.reset", json!({"project": "app"})).unwrap();
    assert_eq!(
        (shown["source"].as_str(), shown["text"].as_str()),
        (Some("global"), Some(""))
    );
    assert_eq!(shown["global"], "Answer in French.");
    let file = std::fs::read_to_string(user.project_file("app")).unwrap();
    assert!(!file.contains("rules"), "{file}");
    assert!(file.starts_with("# The user's own words.\n"), "{file}");
    let shown = user.call("rules.reset", json!({})).unwrap();
    assert_eq!(shown["source"], "default");
    assert_eq!(shown["text"], default);
    assert!(!user.path("config/flottille/rules.md").exists());

    let (agent, _) = root(&user, None);
    let (before, _) = instructions(&user, &agent);
    assert!(before.contains(default.trim()) && !before.contains("French"));
    // Resetting what was never set is no error.
    user.call("rules.reset", json!({})).unwrap();
}

#[test]
fn rules_longer_than_the_limit_are_refused() {
    let user = User::with_fake_agent();
    project(&user);
    let (_, mcp) = root(&user, None);

    let error = user
        .call("rules.set", json!({"text": "x".repeat(8_001)}))
        .unwrap_err();
    assert!(error.1.contains("8000"), "{error:?}");
    let refused = mcp.call(
        "project",
        json!({"action": "set_rules", "text": "x".repeat(8_001)}),
    );
    assert!(
        refused.error && refused.text.contains("8000"),
        "{}",
        refused.text
    );
    let nothing = mcp.call("project", json!({"action": "set_rules"}));
    assert!(
        nothing.error && nothing.text.contains("needs text or rules_alone"),
        "{}",
        nothing.text
    );
    assert!(!user.path("config/flottille/rules.md").exists());
}

#[test]
fn rules_md_edited_by_hand_beyond_the_limit_is_cut_and_the_cut_is_said() {
    let user = User::with_fake_agent();
    project(&user);
    let long = format!("{}TAIL", "x".repeat(8_000));
    std::fs::create_dir_all(user.path("config/flottille")).unwrap();
    std::fs::write(user.path("config/flottille/rules.md"), &long).unwrap();

    let (agent, _) = root(&user, None);
    let (before, _) = instructions(&user, &agent);
    assert!(
        before.contains(&"x".repeat(8_000)),
        "the first 8000 are given"
    );
    assert!(!before.contains("TAIL"), "past the limit is cut");
    let shown = user.call("rules.show", json!({})).unwrap();
    let cut = shown["cut"].as_str().unwrap_or_else(|| panic!("{shown}"));
    assert!(
        cut.contains("8004 characters") && cut.contains("8000") && cut.contains("rules.md"),
        "{cut}"
    );
    // The file is the user's: it is read, never rewritten.
    assert_eq!(
        std::fs::read_to_string(user.path("config/flottille/rules.md")).unwrap(),
        long
    );
}

#[test]
fn a_project_rules_key_edited_by_hand_beyond_the_limit_is_cut_and_the_cut_is_said() {
    let user = User::with_fake_agent();
    project(&user);
    let file = user.project_file("app");
    let text = std::fs::read_to_string(&file).unwrap();
    std::fs::write(
        &file,
        format!("rules = \"{}TAIL\"\n{text}", "y".repeat(8_000)),
    )
    .unwrap();

    let (agent, mcp) = root(&user, None);
    let (_, after) = instructions(&user, &agent);
    assert!(
        after.contains(&"y".repeat(8_000)),
        "the first 8000 are given"
    );
    assert!(!after.contains("TAIL"), "past the limit is cut");
    let shown = user.call("rules.show", json!({"project": "app"})).unwrap();
    let cut = shown["cut"].as_str().unwrap_or_else(|| panic!("{shown}"));
    assert!(
        cut.contains("project app") && cut.contains("8004 characters") && cut.contains("8000"),
        "{cut}"
    );
    // The agent reading them is told too.
    let read = done(mcp.call("project", json!({"action": "rules"})));
    assert!(read.contains(cut), "{read}");
    assert!(!read.contains("TAIL"), "{read}");
    // Within the limit, nothing is said.
    let fine = user.call("rules.show", json!({})).unwrap();
    assert!(fine["cut"].is_null(), "{fine}");
}

#[test]
fn an_agent_reads_the_rules_and_its_set_rules_is_held_and_applied_on_approval() {
    let user = User::with_fake_agent();
    project(&user);
    let (running, mcp) = root(&user, None);
    let default = default_rules(&user);

    let read = done(mcp.call("project", json!({"action": "rules"})));
    assert!(read.contains("Flottille's default rules"), "{read}");
    assert!(read.contains(default.trim()), "{read}");

    let number = held(mcp.call(
        "project",
        json!({"action": "set_rules", "text": "Answer in French.\nCommit when asked."}),
    ));
    let asked = user.call("approval.list", json!({})).unwrap()["requests"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["number"] == number)
        .cloned()
        .unwrap();
    assert_eq!(asked["kind"], "action");
    assert_eq!(
        asked["says"],
        json!([
            "Set the rules of project app, which agents get after the global ones, to:",
            "Answer in French.\nCommit when asked."
        ])
    );
    // Nothing is written while it waits.
    assert!(
        !std::fs::read_to_string(user.project_file("app"))
            .unwrap()
            .contains("rules")
    );
    cli(&user, &["approve", &number.to_string()]);
    let body = settled(&user, number).body;
    assert!(
        body.contains("Saved. The new rules reach the agents created from now on"),
        "{body}"
    );

    let text = std::fs::read_to_string(user.project_file("app")).unwrap();
    assert!(text.starts_with("# The user's own words.\n"), "{text}");
    let read = done(mcp.call("project", json!({"action": "rules"})));
    assert!(read.contains("this project's own rules"), "{read}");
    assert!(read.contains("Commit when asked."), "{read}");
    assert!(read.contains(default.trim()), "{read}");
    // Frozen per session: the one that asked keeps its rules, the next one gets the new ones.
    let (kept, _) = instructions(&user, &running);
    assert!(kept.contains(default.trim()));
    let (next, _) = root(&user, None);
    let (next_before, after) = instructions(&user, &next);
    assert!(next_before.contains(default.trim()));
    assert!(
        after.contains("Answer in French.\nCommit when asked."),
        "{after}"
    );
}

#[test]
fn a_child_has_the_rules_in_its_instructions_but_no_tool_to_change_them() {
    let user = User::with_fake_agent();
    project(&user);
    user.call(
        "rules.set",
        json!({"project": "app", "text": "Answer in Spanish."}),
    )
    .unwrap();
    let (_, mcp) = root(&user, None);
    let opened = user.received_requests("session/new").len();
    let launched = mcp.call(
        "agent_launch",
        json!({"kind": "child", "title": "t", "brief": "Do it."}),
    );
    assert!(!launched.error, "{}", launched.text);
    let id = launched
        .text
        .split(|c: char| !c.is_ascii_alphanumeric())
        .find(|w| w.len() == 12 && w.chars().all(|c| c.is_ascii_hexdigit()))
        .unwrap_or_else(|| panic!("no agent id in {}", launched.text))
        .to_owned();
    let (url, authorization) = server_of(&user, opened);
    let child = Mcp::initialize(&url, &authorization);

    assert!(!child.names().contains(&"project".to_owned()));
    let (_, after) = instructions(&user, &id);
    assert!(after.contains("Answer in Spanish."), "{after}");
}

/// The request a held call made, as `approval.list` gives it.
pub(crate) fn request(user: &User, answer: Answer) -> Value {
    no_escalation(user);
    let number = held(answer);
    user.call("approval.list", json!({})).unwrap()["requests"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["number"] == number)
        .cloned()
        .unwrap()
}

/// No fake `sudo`, `doas`, `pkexec`, `run0` or `su` ran: the gate held the call.
fn no_escalation(user: &User) {
    assert_eq!(user.escalations(), Vec::<String>::new(), "a call ran");
}

/// The requests waiting for the user.
fn pending(user: &User) -> usize {
    user.call("approval.list", json!({})).unwrap()["requests"]
        .as_array()
        .unwrap()
        .len()
}

/// How many prompts the judge was given.
fn judged(user: &User) -> usize {
    user.judge_received()
        .iter()
        .filter(|e| e["received"]["method"] == "session/prompt")
        .count()
}

fn set_mode(user: &User, agent: &str, mode: &str) {
    let output = user.run(&["agent", "mode", agent, mode]);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn the_enforced_text_matches_the_gate_s_rules() {
    let user = User::with_fake_agent()
        .with_fake_escalation()
        .with_allowing_judge();
    project(&user);
    let (agent, mcp) = root(&user, Some("login"));
    let (before, _) = instructions(&user, &agent);
    let workspace = user
        .call("workspace.show", json!({"project": "app", "name": "login"}))
        .unwrap()["folder"]
        .as_str()
        .map(PathBuf::from)
        .unwrap();
    std::fs::write(workspace.join(".env"), "TOKEN=abc\n").unwrap();

    // Each sentence of the text, with the calls the gate answers it by.
    let claim = |sentence: &str| {
        assert!(
            before.contains(sentence),
            "the text no longer says: {sentence}"
        );
    };

    claim(
        "Harmless calls pass: reading where you work, writing in a workspace, commands known to only read",
    );
    for mode in ["ask", "auto"] {
        set_mode(&user, &agent, mode);
        done(mcp.call("fs_read", json!({"path": "README.md"})));
        done(mcp.call(
            "fs_write",
            json!({"path": "README.md", "content": "app, edited\n"}),
        ));
        done(mcp.call("run", json!({"line": "git status"})));
    }
    assert_eq!(judged(&user), 0, "a harmless call reached the judge");

    claim("Read files with `fs_read`, never with `sed`, `cat`, `head` or `tail`");
    for line in [
        "sed -n 1,1p README.md",
        "head -n 1 README.md",
        "cat README.md",
    ] {
        for mode in ["ask", "auto"] {
            set_mode(&user, &agent, mode);
            let text = done(mcp.call("run", json!({ "line": line })));
            assert!(text.starts_with("read with fs_read "), "{line}: {text}");
        }
    }
    assert_eq!(judged(&user), 0, "a read through run reached the judge");

    claim("Calls to judge are everything else");
    claim("In Ask a call to judge is held for the user.");
    set_mode(&user, &agent, "ask");
    let asked = request(&user, mcp.call("run", json!({"line": "touch made.txt"})));
    assert_eq!(asked["class"], "judge", "{asked}");
    assert_eq!(judged(&user), 0, "Ask reached the judge");

    claim("In Auto a judge model allows it or holds it for the user; it never refuses.");
    set_mode(&user, &agent, "auto");
    done(mcp.call("run", json!({"line": "touch made.txt"})));
    assert!(workspace.join("made.txt").exists());
    assert_eq!(judged(&user), 1);

    claim("one mode for the whole tree, and only the user sets it");
    assert!(
        !mcp.names()
            .iter()
            .any(|n| n.contains("mode") || n.contains("judge")),
        "{:?}",
        mcp.names()
    );

    claim("Base calls are always held for the user in Ask and Auto, and never reach the judge");
    claim("a sensitive place (`.env` files");
    for mode in ["ask", "auto"] {
        set_mode(&user, &agent, mode);
        let base = request(&user, mcp.call("fs_read", json!({"path": ".env"})));
        assert_eq!(base["class"], "base", "{base}");
        let forced = request(
            &user,
            mcp.call("run", json!({"line": "git push --force origin login"})),
        );
        assert_eq!(forced["class"], "base", "{forced}");
        for line in ["git gc --prune=now", "git -c pager.log=./x log", "sudo ls"] {
            let base = request(&user, mcp.call("run", json!({ "line": line })));
            assert_eq!(base["class"], "base", "{line}: {base}");
        }
        let rules = request(
            &user,
            mcp.call("project", json!({"action": "set_rules", "text": "Push."})),
        );
        assert_eq!(rules["class"], "base", "{rules}");
        for (tool, args) in [
            (
                "tasks",
                json!({"action": "add", "name": "up", "line": "sudo make install"}),
            ),
            (
                "setup",
                json!({"action": "add", "step": {"link": "node_modules"}}),
            ),
            (
                "setup",
                json!({"action": "add", "step": {"copy": [".env"]}}),
            ),
            (
                "tasks",
                json!({"action": "add", "name": "ro", "line": "make", "read_only": true}),
            ),
        ] {
            let base = request(&user, mcp.call(tool, args));
            assert_eq!(base["class"], "base", "{tool}: {base}");
        }
    }
    user.call(
        "setup.add",
        json!({"project": "app", "step": {"run": "sudo make install"}}),
    )
    .unwrap();
    let made = request(
        &user,
        mcp.call("workspace", json!({"action": "create", "name": "up"})),
    );
    assert_eq!(made["class"], "base", "{made}");
    claim(
        "a task or setup step whose later run would be base, a workspace made ready by a setup line that would be base to run",
    );
    claim("a setup step that links the user's checkout into workspaces or copies a secret");
    claim("a task's asking turned off or its check and read-only flags set");
    claim("a forced push");
    claim("removing git's reflog or unreachable objects");
    claim("git settings that run programs");
    claim("`sudo` and its like");
    claim("a change of the project's tracker or rules");
    assert_eq!(judged(&user), 1, "a base call reached the judge");
    no_escalation(&user);

    claim(
        "In Full nothing is held: every call to judge and every base call passes at once, and is recorded; what is refused stays refused.",
    );
    set_mode(&user, &agent, "full");
    let held = pending(&user);
    done(mcp.call("run", json!({"line": "touch full.txt"})));
    assert!(workspace.join("full.txt").exists());
    done(mcp.call("fs_read", json!({"path": ".env"})));
    assert_eq!(pending(&user), held, "Full held a call");
    assert_eq!(judged(&user), 1, "Full reached the judge");
    claim(
        "In Full, code you run (an interpreter's inline code, a script you wrote) runs as the user, confined in no way, and the gate does not see what it touches: nothing is held back from it",
    );

    claim("What is refused is a call that cannot be made as it is: a command with shell syntax");
    let refused = mcp.call("run", json!({"line": "ls | cat"}));
    assert!(
        refused.error && refused.text.contains("shell syntax"),
        "{}",
        refused.text
    );
    claim("a malformed call");
    let malformed = mcp.call("fs_read", json!({"path": "README.md", "unknown": 1}));
    assert!(
        malformed.error && malformed.text.starts_with("refused: "),
        "{}",
        malformed.text
    );
    claim("a command that prints a login");
    let login = mcp.call("run", json!({"line": "gh auth token"}));
    assert!(
        login.error && login.text.starts_with("refused: "),
        "{}",
        login.text
    );
    claim("`flottille` run as a command");
    let daemon = mcp.call("run", json!({"line": "flottille approvals"}));
    assert!(
        daemon.error && daemon.text.starts_with("refused: "),
        "{}",
        daemon.text
    );
    claim(
        "a login's place (`~/.ssh`, `~/.config/gh`, `~/.git-credentials`, an agent's login, `/etc/shadow`…), read or written",
    );
    let key = user.path("home/.ssh/id_ed25519");
    let login = mcp.call("run", json!({"line": format!("cat {}", key.display())}));
    assert!(
        login.error && login.text.starts_with("refused: "),
        "{}",
        login.text
    );
    claim("a write in or above Flottille's own folders");
    claim("a write of a startup file");
    let startup = mcp.call(
        "fs_write",
        json!({"path": user.path("home/.profile"), "content": "x\n"}),
    );
    assert!(
        startup.error && startup.text.starts_with("refused: "),
        "{}",
        startup.text
    );
    claim("any write through a process's folder in `/proc`");
    let through = mcp.call(
        "fs_write",
        json!({
            "path": format!("/proc/self/cwd{}", user.path("home/.profile").display()),
            "content": "x\n",
        }),
    );
    assert!(
        through.error && through.text.starts_with("refused: "),
        "{}",
        through.text
    );
    claim("a git setting that runs a program later");
    let later = mcp.call("run", json!({"line": "git config core.hooksPath hooks"}));
    assert!(
        later.error && later.text.starts_with("refused: "),
        "{}",
        later.text
    );
    claim("a launcher that runs a program outside Flottille's tree, later or on a host");
    let launcher = mcp.call("run", json!({"line": "setsid -f touch away.txt"}));
    assert!(
        launcher.error && launcher.text.starts_with("refused: "),
        "{}",
        launcher.text
    );
    assert_eq!(judged(&user), 1, "a refused call reached the judge");

    claim("A held call has not happened: you are told at once that request #n waits");
    claim(
        "A refusal or a held request is an answer: do not retry it, and do not reach the same effect with another tool or another line.",
    );
}

#[test]
fn the_server_explains_flottille_on_both_protocol_revisions() {
    let user = User::with_fake_agent();
    project(&user);
    let opened = user.received_requests("session/new").len();
    user.call("agent.run", json!({"project": "app", "message": "hello"}))
        .unwrap();
    let (url, authorization) = server_of(&user, opened);

    let initialize = common::mcp::post(
        &url,
        &[("Authorization", &authorization)],
        &json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {
            "protocolVersion": "2025-11-25", "capabilities": {},
            "clientInfo": {"name": "test", "version": "1"}}}),
    );
    let initialized: Value = serde_json::from_str(&initialize.1).unwrap();
    let text = initialized["result"]["instructions"].as_str().unwrap();
    assert!(text.starts_with("# How Flottille works"), "{text}");
    assert!(text.contains("a tool you do not see is work your role does not do"));
    assert!(text.split_whitespace().count() < 400);

    let meta = json!({
        "io.modelcontextprotocol/protocolVersion": "2026-07-28",
        "io.modelcontextprotocol/clientInfo": {"name": "test", "version": "1"},
        "io.modelcontextprotocol/clientCapabilities": {}
    });
    let discover = common::mcp::post(
        &url,
        &[
            ("Authorization", &authorization),
            ("MCP-Protocol-Version", "2026-07-28"),
            ("Mcp-Method", "server/discover"),
        ],
        &json!({"jsonrpc": "2.0", "id": 1, "method": "server/discover",
            "params": {"_meta": meta}}),
    );
    let discovered: Value = serde_json::from_str(&discover.1).unwrap();
    assert_eq!(discovered["result"]["instructions"], text, "{discovered}");
}

/// A second project `docs`, with no rules of its own.
fn other_project(user: &User) {
    let folder = user.path("work/docs");
    user.git_init(&folder);
    std::fs::write(folder.join("README.md"), "docs\n").unwrap();
    user.git(&folder, &["add", "."]);
    user.git(&folder, &["commit", "--quiet", "-m", "start"]);
    user.call("project.add", json!({"folder": folder, "name": "docs"}))
        .unwrap();
}

#[test]
fn a_project_entry_copied_to_the_rules_goes_to_that_project_alone() {
    let user = User::with_fake_agent();
    project(&user);
    other_project(&user);
    user.call(
        "rules.append",
        json!({"project": "app", "text": "Uploads retry with a fixed backoff."}),
    )
    .unwrap();

    let app = user.call("rules.show", json!({"project": "app"})).unwrap();
    assert_eq!(app["added"], "Uploads retry with a fixed backoff.");
    assert_eq!(app["text"], "", "its own text is untouched");
    let docs = user.call("rules.show", json!({"project": "docs"})).unwrap();
    assert_eq!(docs["added"], "", "{docs}");
    assert_eq!(user.call("rules.show", json!({})).unwrap()["added"], "");
    assert!(!user.path("config/flottille/rules-added.md").exists());

    // The project's agents get it after the rules that apply; the user's file stays absent.
    let (agent, _) = root(&user, None);
    let (before, after) = instructions(&user, &agent);
    let all = format!("{before}{after}");
    assert!(all.contains(default_rules(&user).trim()), "{all}");
    assert!(all.contains("Uploads retry with a fixed backoff."), "{all}");
    assert!(!user.path("config/flottille/rules.md").exists());
}

#[test]
fn an_entry_added_with_no_rules_file_keeps_the_default_followed() {
    let user = User::with_fake_agent();
    project(&user);
    let shown = user
        .call(
            "rules.append",
            json!({"text": "Commits are squashed at the merge only."}),
        )
        .unwrap();
    // The default is still what applies, and the file holds the entry alone.
    assert_eq!(shown["source"], "default", "{shown}");
    assert_eq!(shown["added"], "Commits are squashed at the merge only.");
    assert!(!user.path("config/flottille/rules.md").exists());
    assert_eq!(
        std::fs::read_to_string(user.path("config/flottille/rules-added.md")).unwrap(),
        "Commits are squashed at the merge only."
    );
    let (agent, _) = root(&user, None);
    let (before, _) = instructions(&user, &agent);
    let default = default_rules(&user);
    assert!(before.contains(default.trim()), "{before}");
    let at_default = before.find(default.trim()).unwrap();
    let at_added = before.find("Commits are squashed").expect("added");
    assert!(at_default < at_added, "after the default: {before}");

    // The user's own rules, written later, replace the default; the addition follows them.
    user.call("rules.set", json!({"text": "Answer in French."}))
        .unwrap();
    let (later, _) = root(&user, None);
    let (before, _) = instructions(&user, &later);
    assert!(
        before.contains("Answer in French.\n\nCommits are squashed at the merge only."),
        "{before}"
    );
}

#[test]
fn two_additions_at_once_keep_both() {
    let user = User::with_fake_agent();
    project(&user);
    std::thread::scope(|scope| {
        for text in ["First rule.", "Second rule."] {
            let user = &user;
            scope.spawn(move || user.call("rules.append", json!({"text": text})).unwrap());
        }
    });
    let added = user.call("rules.show", json!({})).unwrap()["added"]
        .as_str()
        .unwrap()
        .to_owned();
    assert!(
        added.contains("First rule.") && added.contains("Second rule."),
        "{added}"
    );
    // Edited away, nothing is added any more.
    user.call("rules.set", json!({"added": ""})).unwrap();
    assert!(!user.path("config/flottille/rules-added.md").exists());
}
