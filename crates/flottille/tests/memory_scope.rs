//! Global or project (`docs/memory.md`, "Global or project", "The order of the work" 3, #1901):
//! the memory writer writes a global entry only in general words, the clean check refusing one
//! that names what is proper to a project the machine knows, each project's private words
//! included; a global entry keeps nothing of the project it was learned in and is read in every
//! project. The fake ACP agent plays the sessions and the writer; temporary folders, never a
//! real agent.

use crate::common;

use std::time::{Duration, Instant};

use common::User;
use serde_json::{Value, json};

/// What the writer's prompt starts with: the turns of the fake that play the writer match it.
const BATCH: &str = "File the notes of this batch";

/// A user whose agents and memory writer are the fake agent, the writer on Claude.
fn user(script: Value) -> User {
    let user = User::with_fake_agent();
    user.fake_script(script);
    let config = user.path("config/flottille");
    std::fs::create_dir_all(&config).unwrap();
    std::fs::write(
        config.join("memory.toml"),
        "[writer]\nprovider = \"claude\"\n",
    )
    .unwrap();
    user
}

/// A project `name` over a throwaway repository holding `src/upload.rs`.
fn project(user: &User, name: &str) {
    let folder = user.path(&format!("work/{name}"));
    user.git_init(&folder);
    std::fs::create_dir_all(folder.join("src")).unwrap();
    std::fs::write(folder.join("src/upload.rs"), "fn main() {}\n").unwrap();
    user.git(&folder, &["add", "."]);
    user.git(&folder, &["commit", "--quiet", "-m", "start"]);
    user.call("project.add", json!({"folder": folder, "name": name}))
        .unwrap();
}

fn eventually(what: &str, mut check: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(30);
    while !check() {
        assert!(Instant::now() < deadline, "{what} never happened");
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn state(user: &User, id: &str) -> String {
    user.call("agent.show", json!({"agent": id})).unwrap()["agent"]["state"]
        .as_str()
        .unwrap()
        .to_owned()
}

/// A root of `project` told `message`, once its first turn ended: its id.
fn root(user: &User, project: &str, message: &str) -> String {
    let answer = user
        .call("agent.run", json!({"project": project, "message": message}))
        .unwrap();
    let id = answer["agent"]["id"].as_str().unwrap().to_owned();
    eventually("its first turn", || {
        matches!(state(user, &id).as_str(), "idle" | "failed")
    });
    id
}

fn send(user: &User, id: &str, message: &str) {
    user.call("agent.send", json!({"agent": id, "message": message}))
        .unwrap();
}

/// A note of the agent's turn.
fn note(text: &str) -> Value {
    json!({"mcp": {"tool": "memory", "arguments": {"action": "note", "text": text}}})
}

/// A call of the writer's `memory`.
fn writes(arguments: Value) -> Value {
    json!({"mcp": {"tool": "memory", "arguments": arguments}})
}

/// What the tools answered the fake's calls, each as its text, oldest first.
fn answers(user: &User) -> Vec<String> {
    user.received()
        .into_iter()
        .filter_map(|entry| entry.get("mcp").map(|mcp| mcp["body"].to_string()))
        .collect()
}

/// The answer that holds `text`.
fn answer_with(user: &User, text: &str) -> String {
    let answers = answers(user);
    answers
        .iter()
        .find(|answer| answer.contains(text))
        .cloned()
        .unwrap_or_else(|| panic!("no answer says {text}: {answers:?}"))
}

/// The stored events named `name`.
fn events_named(user: &User, name: &str) -> Vec<Value> {
    user.watch(&["--after", "0"])
        .within(Duration::from_millis(1500))
        .into_iter()
        .filter(|event| event["name"] == name)
        .collect()
}

/// The batches filed, once there are `count`.
fn batches_filed(user: &User, count: usize) {
    eventually(&format!("{count} batches filed"), || {
        events_named(user, "memory.filed").len() >= count
    });
}

/// The global entries, the replaced ones too.
fn global(user: &User) -> Vec<Value> {
    user.call("memory.list", json!({"state": "all"})).unwrap()["entries"]
        .as_array()
        .unwrap()
        .clone()
}

/// The entries of project `app` alone.
fn of_app(user: &User) -> Vec<Value> {
    user.call(
        "memory.list",
        json!({"project": "app", "scope": "project", "state": "all"}),
    )
    .unwrap()["entries"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|entry| entry["by"] == "writer")
        .cloned()
        .collect()
}

const CLEAN: &str = "Rebase on the base branch before pushing, never merge it in";

#[test]
fn a_global_write_naming_a_project_is_refused_with_why() {
    let user = user(json!({"turns": [
        {"when": BATCH, "do": [
            writes(json!({"action": "write", "type": "lesson", "scope": "global",
                "title": "The retry in app/src/upload.rs waits for #212",
                "notes": ["N-1"]})),
            writes(json!({"action": "write", "type": "lesson", "scope": "global",
                "title": CLEAN, "notes": ["N-1"]}))]},
        {"when": "NOTE", "do": [note("Rebase, never merge the base in"), {"say": "ok"}]}
    ]}));
    project(&user, "app");
    root(&user, "app", "NOTE");
    batches_filed(&user, 1);

    let refused = answer_with(&user, "refused");
    for said in [
        "`app/src/upload.rs`",
        "`#212`",
        "(a path of a project)",
        "a global entry is read in every project",
        "scope project",
        "general words",
    ] {
        assert!(refused.contains(said), "{said}: {refused}");
    }
    let global = global(&user);
    assert_eq!(global.len(), 1, "{global:?}");
    assert_eq!(global[0]["title"], CLEAN);
    assert!(of_app(&user).is_empty(), "nothing written in the project");
}

#[test]
fn a_global_entry_is_g_and_eight_characters_and_keeps_nothing_of_its_project() {
    let user = user(json!({"turns": [
        {"when": BATCH, "do": [
            writes(json!({"action": "write", "type": "lesson", "scope": "global",
                "title": CLEAN, "notes": ["N-1"]}))]},
        {"when": "NOTE", "do": [{"mcp": {"tool": "memory", "arguments": {"action": "note",
            "text": "Rebase, never merge the base in",
            "sources": [{"kind": "ticket", "value": "#212"},
                {"kind": "file", "value": "src/upload.rs"}]}}}, {"say": "ok"}]}
    ]}));
    project(&user, "app");
    root(&user, "app", "NOTE");
    batches_filed(&user, 1);

    let global = global(&user);
    assert_eq!(global.len(), 1, "{global:?}");
    let entry = &global[0];
    let id = entry["id"].as_str().unwrap();
    assert!(
        id.len() == 10
            && id.starts_with("G-")
            && id[2..]
                .chars()
                .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit()),
        "{id}"
    );
    assert_eq!(entry["scope"], "global");
    assert_eq!(entry["project"], Value::Null);
    assert_eq!(entry["sources"], json!([]));
    assert_eq!(entry["files"], json!({}));
    let noted_by = entry["noted_by"].to_string();
    for kept_out in [
        "src/upload.rs",
        "#212",
        "place",
        "branch",
        "title",
        "session",
    ] {
        assert!(!noted_by.contains(kept_out), "{kept_out}: {noted_by}");
    }
    assert_eq!(entry["noted_by"][0]["role"], "lead");
    let written = events_named(&user, "memory.written")
        .into_iter()
        .find(|event| event["data"]["id"] == id)
        .expect("its memory.written");
    assert_eq!(written["data"]["project"], Value::Null);
    assert_eq!(written["data"]["scope"], "global");
}

#[test]
fn a_global_entry_is_read_in_every_project() {
    let user = user(json!({"turns": [
        {"when": BATCH, "do": [
            writes(json!({"action": "write", "type": "lesson", "scope": "global",
                "title": CLEAN, "notes": ["N-1"]}))]},
        {"when": "NOTE", "do": [note("Rebase, never merge the base in"), {"say": "ok"}]},
        {"when": "RECALL", "do": [
            {"mcp": {"tool": "memory", "arguments": {"action": "recall", "scope": "global"}}},
            {"say": "read"}]}
    ]}));
    project(&user, "app");
    project(&user, "orbit");
    root(&user, "app", "NOTE");
    batches_filed(&user, 1);

    root(&user, "orbit", "RECALL");
    let recalled = answer_with(&user, "flottille_memory project=\\\"orbit\\\"");
    assert!(recalled.contains(CLEAN), "{recalled}");
    assert!(recalled.contains("· global ·"), "{recalled}");
}

#[test]
fn a_global_write_naming_another_project_or_a_vault_entry_is_refused() {
    let user = user(json!({"turns": [
        {"when": BATCH, "do": [
            writes(json!({"action": "write", "type": "lesson", "scope": "global",
                "title": "Keep the deploy-key out of Orbit's logs",
                "notes": ["N-1"]})),
            writes(json!({"action": "drop", "notes": ["N-1"], "why": "refused"}))]},
        {"when": "NOTE", "do": [note("Keep keys out of logs"), {"say": "ok"}]}
    ]}));
    project(&user, "app");
    project(&user, "orbit");
    user.call(
        "vault.set",
        json!({"name": "deploy-key", "secret": "an-invented-secret"}),
    )
    .unwrap();
    root(&user, "app", "NOTE");
    batches_filed(&user, 1);

    let refused = answer_with(&user, "refused");
    for said in [
        "`Orbit`",
        "(a project's name)",
        "`deploy-key`",
        "a vault entry",
    ] {
        assert!(refused.contains(said), "{said}: {refused}");
    }
    assert!(global(&user).is_empty());
}

#[test]
fn a_projects_private_words_refuse_a_global_write() {
    let user = user(json!({"turns": [
        {"when": BATCH, "do": [
            writes(json!({"action": "write", "type": "lesson", "scope": "global",
                "title": "Weekly reports go to globex on Fridays",
                "notes": ["N-1"]})),
            writes(json!({"action": "write", "type": "preference", "scope": "global",
                "title": "Weekly reports go out on Fridays",
                "fields": {"user_said": "the acme corp people read them on Fridays"},
                "notes": ["N-1"]})),
            writes(json!({"action": "drop", "notes": ["N-1"], "why": "refused"}))]},
        {"when": "NOTE", "do": [note("Reports on Fridays"), {"say": "ok"}]}
    ]}));
    project(&user, "app");
    let set = user
        .call(
            "memory.set",
            json!({"project": "app", "private": ["Globex", "Acme Corp"]}),
        )
        .unwrap();
    assert_eq!(set["project"]["private"], json!(["Globex", "Acme Corp"]));
    let file = std::fs::read_to_string(user.path("config/flottille/projects/app.toml"))
        .unwrap_or_default();
    assert!(file.contains("private"), "{file}");
    root(
        &user,
        "app",
        "NOTE: the acme corp people read them on Fridays",
    );
    batches_filed(&user, 1);

    let answers = answers(&user);
    let refusals: Vec<&String> = answers.iter().filter(|a| a.contains("refused")).collect();
    assert_eq!(refusals.len(), 2, "{answers:?}");
    assert!(refusals[0].contains("`globex`"), "{}", refusals[0]);
    assert!(refusals[1].contains("`acme corp`"), "{}", refusals[1]);
    assert!(refusals[0].contains("(a private word)"), "{}", refusals[0]);
    assert!(global(&user).is_empty());
}

#[test]
fn private_words_are_set_from_the_command_line() {
    let user = user(json!({}));
    project(&user, "app");
    let output = user.run(&[
        "memory",
        "set",
        "--project",
        "app",
        "--private",
        "Globex",
        "--private",
        "Acme Corp",
    ]);
    assert!(output.status.success(), "{output:?}");
    let text = String::from_utf8_lossy(&output.stdout);
    assert!(text.contains("Private words: Globex, Acme Corp."), "{text}");
    let settings = user
        .call("memory.settings", json!({"project": "app"}))
        .unwrap();
    assert_eq!(
        settings["project"]["private"],
        json!(["Globex", "Acme Corp"])
    );

    let output = user.run(&["memory", "set", "--project", "app", "--no-private"]);
    assert!(output.status.success(), "{output:?}");
    let settings = user
        .call("memory.settings", json!({"project": "app"}))
        .unwrap();
    assert_eq!(settings["project"]["private"], json!([]));
    // Private words are a project's, never this machine's.
    assert!(
        user.call("memory.set", json!({"private": ["Globex"]}))
            .is_err()
    );
}

#[test]
fn an_update_of_a_global_entry_is_checked_and_stays_global() {
    let user = user(json!({"turns": [
        {"when": "N-1 ·", "do": [
            writes(json!({"action": "write", "type": "lesson", "scope": "global",
                "title": CLEAN, "notes": ["N-1"]}))]},
        {"when": "NOTE-ONE", "do": [note("Rebase, never merge"), {"say": "ok"}]},
        {"when": "NOTE-TWO", "do": [note("Rebase, again"), {"say": "ok"}]}
    ]}));
    project(&user, "app");
    let agent = root(&user, "app", "NOTE-ONE");
    batches_filed(&user, 1);
    let id = global(&user)[0]["id"].as_str().unwrap().to_owned();

    user.fake_script(json!({"turns": [
        {"when": "N-2 ·", "do": [
            writes(json!({"action": "write", "type": "lesson", "scope": "global",
                "update": id, "title": "Rebase before pushing, as #212 showed",
                "notes": ["N-2"]})),
            writes(json!({"action": "write", "type": "lesson", "scope": "project",
                "update": id, "title": CLEAN, "notes": ["N-2"]})),
            writes(json!({"action": "write", "type": "lesson", "scope": "global",
                "update": id, "title": "Rebase before pushing; seen again with a release",
                "notes": ["N-2"]}))]},
        {"when": "NOTE-TWO", "do": [note("Rebase, again"), {"say": "ok"}]}
    ]}));
    send(&user, &agent, "NOTE-TWO");
    batches_filed(&user, 2);

    assert!(answer_with(&user, "`#212`").contains("refused"));
    answer_with(&user, &format!("there is no entry {id} in this project"));
    let global = global(&user);
    assert_eq!(global.len(), 1, "{global:?}");
    assert_eq!(global[0]["id"], id.as_str());
    assert_eq!(
        global[0]["title"],
        "Rebase before pushing; seen again with a release"
    );
}

#[test]
fn a_global_type_is_defined_under_the_clean_check() {
    let user = user(json!({"turns": [
        {"when": BATCH, "do": [
            writes(json!({"action": "types"})),
            writes(json!({"action": "define_type", "name": "app_habit", "scopes": "global",
                "when": "A habit of the user's."})),
            writes(json!({"action": "define_type", "name": "habit", "scopes": "both",
                "when": "A habit of the user's, as seen in src/upload.rs."})),
            writes(json!({"action": "define_type", "name": "habit", "scopes": "global",
                "when": "A habit of the user's that holds in any project."})),
            writes(json!({"action": "define_type", "name": "benchmark", "scopes": "project",
                "when": "A measure of speed."})),
            writes(json!({"action": "write", "type": "benchmark", "scope": "global",
                "title": "Uploads of 1 GB take 41 s", "notes": ["N-1"]})),
            writes(json!({"action": "write", "type": "habit", "scope": "global",
                "title": "Reviews in the morning", "notes": ["N-1"]}))]},
        {"when": "NOTE", "do": [note("Reviews in the morning"), {"say": "ok"}]}
    ]}));
    project(&user, "app");
    root(&user, "app", "NOTE");
    batches_filed(&user, 1);

    assert!(answer_with(&user, "names `app`").contains("refused"));
    assert!(answer_with(&user, "`src/upload.rs`").contains("refused"));
    answer_with(&user, "benchmark is a type of the project");
    answer_with(&user, "defined the type habit");
    let global = global(&user);
    assert_eq!(global.len(), 1, "{global:?}");
    assert_eq!(global[0]["type"], "habit");
}

/// A batch whose writer tries each of `writes_of` (each a `(title, body, fields)`) as a global
/// lesson, a decision when it has a `why`, then drops the note: the answers of the writes, in
/// order.
fn global_writes(user: &User, project: &str, writes_of: &[(&str, &str, Value)]) -> Vec<String> {
    let mut steps: Vec<Value> = writes_of
        .iter()
        .map(|(title, body, fields)| {
            // A `why` is a decision's field.
            let kind = match fields.get("why") {
                Some(_) => "decision",
                None => "lesson",
            };
            writes(json!({"action": "write", "type": kind, "scope": "global",
                "title": title, "body": body, "fields": fields, "distinct_from": [],
                "notes": ["N-1"]}))
        })
        .collect();
    steps.push(writes(
        json!({"action": "drop", "notes": ["N-1"], "why": "tried"}),
    ));
    user.fake_script(json!({"turns": [
        {"when": BATCH, "do": steps},
        {"when": "NOTE", "do": [note("Something learned"), {"say": "ok"}]}
    ]}));
    root(user, project, "NOTE");
    batches_filed(user, 1);
    let answers = answers(user);
    let start = answers
        .iter()
        .position(|answer| answer.contains("noted (N-1)"))
        .expect("the note");
    answers[start + 1..start + 1 + writes_of.len()].to_vec()
}

#[test]
fn a_name_after_a_character_whose_case_changes_its_length_is_found_and_nothing_panics() {
    let user = user(json!({}));
    project(&user, "app");
    user.call(
        "memory.set",
        json!({"project": "app", "private": ["Globex"]}),
    )
    .unwrap();
    let answers = global_writes(
        &user,
        "app",
        &[
            ("\u{23a} GLOBEX reports \u{212a}\u{23a}", "", json!({})),
            (
                "Straße, \u{130}stanbul and \u{1e9e} glyphs",
                "\u{212a}elvin",
                json!({}),
            ),
        ],
    );
    assert!(
        answers[0].contains("`GLOBEX` (a private word)"),
        "{}",
        answers[0]
    );
    assert!(answers[1].contains("filed G-"), "{}", answers[1]);
}

#[test]
fn joins_plurals_zero_width_and_full_width_letters_are_caught() {
    let user = user(json!({}));
    project(&user, "app");
    user.call(
        "memory.set",
        json!({"project": "app", "private": ["Orbit Web", "Globex"]}),
    )
    .unwrap();
    let answers = global_writes(
        &user,
        "app",
        &[
            ("Notes on orbit_web", "", json!({})),
            ("Notes on OrbitWeb", "", json!({})),
            ("Two Globexes a week", "", json!({})),
            ("Reports weekly", "Glo\u{200b}bex reads them", json!({})),
            (
                "Reports weekly",
                "",
                json!({"why": "\u{ff27}\u{ff4c}\u{ff4f}\u{ff42}\u{ff45}\u{ff58} asked"}),
            ),
        ],
    );
    for (n, answer) in answers.iter().enumerate() {
        assert!(answer.contains("(a private word)"), "{n}: {answer}");
    }
}

#[test]
fn commits_private_hosts_and_windows_home_paths_are_caught() {
    let user = user(json!({}));
    project(&user, "app");
    let answers = global_writes(
        &user,
        "app",
        &[
            ("Fixed in 3F9A2C1D", "", json!({})),
            ("The cache runs on 192.168.1.20:8080", "", json!({})),
            ("Backups go to nas.local", "", json!({})),
            ("Builds run on devbox.lan:8443", "", json!({})),
            ("Notes are in C:\\Users\\someone\\notes.txt", "", json!({})),
            ("A 16:9 screen at 10:30, version 1.2.3", "", json!({})),
        ],
    );
    for (n, answer) in answers[..5].iter().enumerate() {
        assert!(answer.contains("refused: names"), "{n}: {answer}");
    }
    assert!(answers[5].contains("filed G-"), "{}", answers[5]);
}

#[test]
fn the_main_branch_in_a_global_entry_passes() {
    let user = user(json!({}));
    project(&user, "dev");
    let answers = global_writes(
        &user,
        "dev",
        &[(
            "Rebase on the main branch, and never on dev or develop",
            "",
            json!({}),
        )],
    );
    assert!(answers[0].contains("filed G-"), "{}", answers[0]);
}

#[test]
fn a_refusal_names_the_kind_found_never_another_project() {
    let user = user(json!({}));
    project(&user, "app");
    project(&user, "orbit");
    let answers = global_writes(
        &user,
        "app",
        &[("Orbit's retry lives in src/upload.rs", "", json!({}))],
    );
    let refused = &answers[0];
    assert!(refused.contains("`Orbit` (a project's name)"), "{refused}");
    assert!(
        refused.contains("`src/upload.rs` (a path of a project)"),
        "{refused}"
    );
    assert!(!refused.contains("project orbit"), "{refused}");
    assert!(!refused.contains("project app"), "{refused}");
}

#[test]
fn a_global_entry_links_no_project_entry_and_the_reverse() {
    let user = user(json!({"turns": [
        {"when": "N-1 ·", "do": [
            writes(json!({"action": "write", "type": "lesson", "scope": "global",
                "title": CLEAN, "notes": ["N-1"]})),
            writes(json!({"action": "write", "type": "lesson", "scope": "project",
                "title": "The upload retry waits 20 s", "notes": ["N-1"]}))]},
        {"when": "NOTE-ONE", "do": [note("Rebase, never merge"), {"say": "ok"}]},
        {"when": "NOTE-TWO", "do": [note("Squash"), {"say": "ok"}]}
    ]}));
    project(&user, "app");
    let agent = root(&user, "app", "NOTE-ONE");
    batches_filed(&user, 1);
    let global_id = global(&user)[0]["id"].as_str().unwrap().to_owned();
    let project_id = of_app(&user)[0]["id"].as_str().unwrap().to_owned();

    let mut steps = Vec::new();
    for link in ["related", "distinct_from"] {
        steps.push(writes(
            json!({"action": "write", "type": "lesson", "scope": "global",
            "title": "Squash at the merge", link: [project_id], "notes": ["N-2"]}),
        ));
        steps.push(writes(
            json!({"action": "write", "type": "lesson", "scope": "project",
            "title": "The upload retry backs off", link: [global_id], "notes": ["N-2"]}),
        ));
    }
    steps.push(writes(
        json!({"action": "write", "type": "decision", "scope": "global",
        "title": "Squash at the merge", "fields": {"why": "one commit a change"},
        "replaces": project_id, "notes": ["N-2"]}),
    ));
    steps.push(writes(
        json!({"action": "write", "type": "decision", "scope": "project",
        "title": "Retry with a backoff", "fields": {"why": "rate limits"},
        "replaces": global_id, "notes": ["N-2"]}),
    ));
    steps.push(writes(
        json!({"action": "drop", "notes": ["N-2"], "why": "tried"}),
    ));
    user.fake_script(json!({"turns": [
        {"when": "N-2 ·", "do": steps},
        {"when": "NOTE-TWO", "do": [note("Squash"), {"say": "ok"}]}
    ]}));
    send(&user, &agent, "NOTE-TWO");
    batches_filed(&user, 2);

    let answers = answers(&user);
    let to_project = format!("there is no global entry {project_id}");
    let to_global = format!("there is no entry {global_id} in this project");
    assert_eq!(
        answers.iter().filter(|a| a.contains(&to_project)).count(),
        3,
        "{answers:?}"
    );
    assert_eq!(
        answers.iter().filter(|a| a.contains(&to_global)).count(),
        3,
        "{answers:?}"
    );
}

/// Each of `titles`, written as a global lesson in project `zeta` (beside `others`), is filed.
fn all_filed(others: &[&str], titles: &[&str]) {
    let user = user(json!({}));
    project(&user, "zeta");
    for other in others {
        project(&user, other);
    }
    let tried: Vec<(&str, &str, Value)> = titles.iter().map(|t| (*t, "", json!({}))).collect();
    let answers = global_writes(&user, "zeta", &tried);
    for (title, answer) in titles.iter().zip(&answers) {
        assert!(answer.contains("filed G-"), "{title}: {answer}");
    }
}

#[test]
fn a_global_lesson_naming_a_file_and_its_line_passes() {
    all_filed(
        &[],
        &[
            "The panic is at file.rs:42 when a test runs alone",
            "Clippy points at lib.rs:120 and Cargo.toml:12 by line:42",
            "A proxy on port:8080 hides the real address",
        ],
    );
}

#[test]
fn a_name_split_by_a_space_or_a_dash_passes() {
    all_filed(
        &["frontend", "webapp", "homepage"],
        &[
            "The front end waits for the back-end before it renders",
            "A web app keeps one connection per tab",
            "A home page loads in one request",
        ],
    );
}

#[test]
fn code_words_ending_in_home_or_local_pass() {
    all_filed(
        &[],
        &[
            "Java reads user.home for the folder, never HOME",
            "In JavaScript this.local is not a variable",
        ],
    );
}

#[test]
fn a_colour_is_no_commit() {
    all_filed(&[], &["Dark themes use #1e1e2e80 for an overlay"]);
}
