//! The memory's store and the work Flottille records in it (`docs/memory.md`, "The order of the
//! work" 1, #1899): the five recorded types made from the core's events, the switches, the
//! methods `memory.list` and `memory.show`, `flottille memory`, and the last 30 days filled in at
//! the first start. The fake ACP agent, a fake `gh`, temporary folders, never a real agent.

use crate::common;

use std::time::{Duration, Instant};

use common::User;
use serde_json::{Value, json};

const DAY: u64 = 24 * 3_600_000;
/// A time long past: what the incremental reads of the items never ask again.
const OLD: &str = "2020-01-01T00:00:00Z";
/// A time ahead of any cursor: what changed since the last round.
const NEW: &str = "2999-01-01T00:00:00Z";
/// A token shaped as GitHub's: what the masking knows for a secret wherever it stands.
const SECRET: &str = "ghp_ABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789";

fn script() -> Value {
    json!({"turns": [
        {"when": "REPORT-NOW", "do": [
            {"mcp": {"tool": "report", "arguments": {"text": "The upload retry is merged."}}}]},
        {"when": "LAUNCH-CHILD", "do": [
            {"mcp": {"tool": "agent_launch", "arguments": {"kind": "child", "title": "worker one",
                "brief": "GREET"}}},
            {"say": "launched"}]},
        {"when": "ASK-USER", "do": [
            {"mcp": {"tool": "ask_user", "arguments": {"question": "Keep the old endpoint?"}}},
            {"say": "Waiting."}]},
        {"when": "ASK-FILE", "do": [
            {"mcp": {"tool": "fs_read", "arguments": {"path": ".env"}}},
            {"say": "waiting for the user's answer"}]},
        {"when": "REPORT-SECRET", "do": [
            {"mcp": {"tool": "report", "arguments": {"text":
                "Done; the token was ghp_ABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789, rotate it."}}}]},
        {"when": "ASK-SECRET-FILE", "do": [
            {"mcp": {"tool": "fs_read", "arguments": {
                "path": ".env.ghp_ABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789"}}},
            {"say": "waiting for the user's answer"}]},
        {"when": "SET-ABOUT", "do": [
            {"mcp": {"tool": "project", "arguments": {"action": "set_about",
                "notes": "Answer in French."}}},
            {"say": "asked"}]},
        {"when": "LAUNCH-LED", "do": [
            {"mcp": {"tool": "agent_launch", "arguments": {"kind": "led", "title": "Login page",
                "brief": "GREET"}}},
            {"say": "launched"}]},
        {"when": "LAUNCH-HANDED", "do": [
            {"mcp": {"tool": "agent_launch", "arguments": {"kind": "handed", "title": "Docs pass",
                "brief": "GREET"}}},
            {"say": "launched"}]},
        {"when": "DIE", "do": [{"die": 4}]},
        {"when": "your last turn was cut", "do": [{"die": 4}]},
        {"when": "GREET", "do": [{"say": "hello from the fake"}]}
    ]})
}

fn user() -> User {
    let user = User::with_fake_agent();
    user.fake_script(script());
    user
}

/// A project `name` over a throwaway repository.
fn project(user: &User, name: &str) {
    let folder = user.path(&format!("work/{name}"));
    user.git_init(&folder);
    std::fs::write(folder.join("README.md"), "app\n").unwrap();
    user.git(&folder, &["add", "."]);
    user.git(&folder, &["commit", "--quiet", "-m", "start"]);
    user.call("project.add", json!({"folder": folder, "name": name}))
        .unwrap();
}

fn eventually(what: &str, mut check: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(20);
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

/// The entries `memory.list` answers for `params`.
fn entries(user: &User, params: Value) -> Vec<Value> {
    user.call("memory.list", params).unwrap()["entries"]
        .as_array()
        .unwrap()
        .clone()
}

/// The entries of the project `app` of the type `kind`.
fn of_type(user: &User, kind: &str) -> Vec<Value> {
    entries(user, json!({"project": "app", "type": kind}))
}

/// The one entry of `kind` once `check` holds of it.
fn entry_once(user: &User, kind: &str, check: impl Fn(&Value) -> bool) -> Value {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        let listed = of_type(user, kind);
        if let Some(entry) = listed.iter().find(|entry| check(entry)) {
            return entry.clone();
        }
        assert!(
            Instant::now() < deadline,
            "no such entry {kind} among {listed:?}"
        );
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn sources_of(entry: &Value) -> Vec<Value> {
    entry["sources"].as_array().unwrap().clone()
}

/// The stored events named `name`.
fn events_named(user: &User, name: &str) -> Vec<Value> {
    user.watch(&["--after", "0"])
        .within(Duration::from_millis(1500))
        .into_iter()
        .filter(|event| event["name"] == name)
        .collect()
}

#[test]
fn a_root_session_is_recorded_as_it_starts_reports_and_ends() {
    let user = user();
    project(&user, "app");
    let id = root(&user, "app", "Retry the uploads");

    let started = entry_once(&user, "session", |entry| {
        entry["title"] == "\"Retry the uploads\" started"
    });
    assert_eq!(started["scope"], "project", "{started}");
    assert_eq!(started["project"], "app", "{started}");
    assert_eq!(started["by"], "flottille", "{started}");
    assert_eq!(started["state"], "current", "{started}");
    assert_eq!(started["filled"], false, "{started}");
    let id_of_entry = started["id"].as_str().unwrap().to_owned();
    assert!(id_of_entry.starts_with("M-"), "{started}");
    assert!(
        sources_of(&started)
            .iter()
            .any(|source| source["kind"] == "session" && source["value"] == id.as_str()),
        "{started}"
    );

    send(&user, &id, "REPORT-NOW");
    let reported = entry_once(&user, "session", |entry| {
        entry["title"] == "\"Retry the uploads\" reported"
    });
    assert_eq!(reported["id"], id_of_entry.as_str(), "one entry, updated");
    assert!(
        reported["body"]
            .as_str()
            .unwrap()
            .contains("The upload retry is merged."),
        "{reported}"
    );

    user.call("agent.stop", json!({"agent": id})).unwrap();
    let ended = entry_once(&user, "session", |entry| {
        entry["title"] == "\"Retry the uploads\" ended"
    });
    assert_eq!(ended["id"], id_of_entry.as_str());
    assert!(
        ended["body"]
            .as_str()
            .unwrap()
            .contains("stopped by the user"),
        "{ended}"
    );
    assert_eq!(of_type(&user, "session").len(), 1);

    let written = events_named(&user, "memory.written");
    assert_eq!(written.len(), 1, "{written:?}");
    assert_eq!(
        written[0]["data"],
        json!({"id": id_of_entry, "project": "app", "scope": "project", "type": "session",
            "by": "flottille"})
    );
    let changed = events_named(&user, "memory.changed");
    assert!(
        changed
            .iter()
            .all(|event| event["data"]["id"] == id_of_entry.as_str()
                && event["data"]["change"] == "updated"),
        "{changed:?}"
    );
    assert!(changed.len() >= 2, "{changed:?}");
}

#[test]
fn a_failed_session_is_recorded_with_its_reason() {
    let user = user();
    project(&user, "app");
    let id = root(&user, "app", "DIE at once");
    eventually("its failure", || state(&user, &id) == "failed");

    let failed = entry_once(&user, "session", |entry| {
        entry["title"] == "\"DIE at once\" failed"
    });
    assert!(
        failed["body"].as_str().unwrap().contains("Failed:"),
        "{failed}"
    );
}

#[test]
fn a_child_session_is_not_recorded() {
    let user = user();
    project(&user, "app");
    let id = root(&user, "app", "LAUNCH-CHILD now");
    eventually("its child", || {
        user.call("agent.list", json!({})).unwrap()["agents"]
            .as_array()
            .unwrap()
            .iter()
            .any(|agent| agent["parent"] == id.as_str())
    });
    entry_once(&user, "session", |entry| {
        entry["title"] == "\"LAUNCH-CHILD now\" started"
    });
    std::thread::sleep(Duration::from_millis(500));

    let sessions = of_type(&user, "session");
    assert_eq!(sessions.len(), 1, "{sessions:?}");
}

#[test]
fn a_request_the_user_denied_is_recorded() {
    let user = user();
    project(&user, "app");
    let id = root(&user, "app", "ASK-FILE please");
    let mut number = 0;
    eventually("the request", || {
        let listed = user.call("approval.list", json!({})).unwrap();
        match listed["requests"].as_array().unwrap().first() {
            Some(request) => {
                number = request["number"].as_u64().unwrap();
                true
            }
            None => false,
        }
    });

    user.call("approval.deny", json!({"number": number}))
        .unwrap();

    let denied = entry_once(&user, "request", |_| true);
    let title = denied["title"].as_str().unwrap();
    assert_eq!(title, "Denied: fs_read .env", "{denied}");
    assert!(
        sources_of(&denied)
            .iter()
            .any(|source| source["kind"] == "session" && source["value"] == id.as_str()),
        "{denied}"
    );
    assert!(
        sources_of(&denied)
            .iter()
            .any(|source| source["kind"] == "request"
                && source["value"].as_str() == Some(number.to_string().as_str())),
        "{denied}"
    );
}

/// The number of the open question of the root `id`.
fn question_of(user: &User, id: &str) -> Option<u64> {
    user.call("agent.trees", json!({})).unwrap()["trees"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|tree| tree["agents"].as_array().unwrap().clone())
        .find(|entry| entry["agent"]["id"] == id)
        .and_then(|entry| entry["questions"][0]["seq"].as_u64())
}

#[test]
fn an_answer_to_an_ask_is_recorded() {
    let user = user();
    project(&user, "app");
    let id = root(&user, "app", "ASK-USER now");
    eventually("the question", || question_of(&user, &id).is_some());
    let asked = question_of(&user, &id).unwrap();

    user.call(
        "agent.answer",
        json!({"agent": id, "question": asked, "answers": [{"text": "No, the app moved in October"}]}),
    )
    .unwrap();

    let answer = entry_once(&user, "answer", |_| true);
    assert_eq!(answer["title"], "Keep the old endpoint?", "{answer}");
    let body = answer["body"].as_str().unwrap();
    assert!(body.contains("Keep the old endpoint?"), "{answer}");
    assert!(body.contains("No, the app moved in October"), "{answer}");
    std::thread::sleep(Duration::from_millis(500));
    assert_eq!(
        of_type(&user, "answer").len(),
        1,
        "one entry for one answer"
    );
}

#[test]
fn an_ask_closed_by_its_cross_is_not_recorded() {
    let user = user();
    project(&user, "app");
    let id = root(&user, "app", "ASK-USER now");
    eventually("the question", || question_of(&user, &id).is_some());

    user.call(
        "agent.answer",
        json!({"agent": id, "question": question_of(&user, &id).unwrap(),
            "answers": [{"text": flottille_core::question::CLOSED}]}),
    )
    .unwrap();

    eventually("closed", || question_of(&user, &id).is_none());
    std::thread::sleep(Duration::from_millis(500));
    assert!(of_type(&user, "answer").is_empty());
}

#[test]
fn an_ask_answered_by_a_message_is_recorded() {
    let user = user();
    project(&user, "app");
    let id = root(&user, "app", "ASK-USER now");
    eventually("the question", || question_of(&user, &id).is_some());

    // Its card in front of the user as they wrote it.
    user.call(
        "agent.send",
        json!({"agent": id, "message": "Yes, keep it until March",
            "seen": [question_of(&user, &id).unwrap()]}),
    )
    .unwrap();

    let answer = entry_once(&user, "answer", |_| true);
    assert_eq!(answer["title"], "Keep the old endpoint?", "{answer}");
    assert!(
        answer["body"]
            .as_str()
            .unwrap()
            .contains("Yes, keep it until March"),
        "{answer}"
    );
}

/// A user whose daemon keeps the items of a project `app` whose repository's forge is GitHub's
/// `acme/app`, with the fake agent and the fake `gh`.
fn forge_user() -> User {
    let user = User::with_fake_agent()
        .with_fake_gh()
        .with_fetcher()
        .with_env("FLOTTILLE_TEST_CLOCK", "1");
    user.fake_script(script());
    let folder = user.path("work/app");
    user.git_init(&folder);
    std::fs::write(folder.join("README.md"), "app\n").unwrap();
    user.git(&folder, &["add", "."]);
    user.git(&folder, &["commit", "--quiet", "-m", "start"]);
    user.git(
        &folder,
        &["remote", "add", "origin", "git@github.com:acme/app.git"],
    );
    user.call("project.add", json!({"folder": folder, "name": "app"}))
        .unwrap();
    user
}

fn declare_github(user: &User, tracker: Value) {
    let repository = user
        .call("project.settings", json!({"name": "app"}))
        .unwrap()["repositories"][0]["path"]
        .clone();
    user.call(
        "project.set_settings",
        json!({"name": "app", "repositories": [{"path": repository,
            "forge": {"kind": "github", "repository": "acme/app"}}], "tracker": tracker}),
    )
    .unwrap();
}

/// What `gh pr list --json` answers of a pull request of `acme/app` from `branch`.
fn pull(number: u64, branch: &str, title: &str, state: &str, updated: &str) -> Value {
    json!({
        "number": number, "title": title, "state": state, "isDraft": false,
        "headRefName": branch, "baseRefName": "main",
        "headRefOid": "0123456789abcdef0123456789abcdef01234567",
        "url": format!("https://github.com/acme/app/pull/{number}"),
        "author": {"login": "someone"}, "assignees": [], "labels": [],
        "updatedAt": updated, "mergeable": "MERGEABLE", "reviewDecision": "REVIEW_REQUIRED",
        "statusCheckRollup": [], "comments": [], "reviews": []
    })
}

fn issue(number: u64, title: &str, state: &str, updated: &str) -> Value {
    json!({
        "number": number, "title": title, "state": state, "body": "",
        "url": format!("https://github.com/acme/app/issues/{number}"),
        "author": {"login": "other"}, "assignees": [], "labels": [],
        "updatedAt": updated, "comments": []
    })
}

fn refresh(user: &User) {
    user.call("items.refresh", json!({"project": "app"}))
        .unwrap();
}

#[test]
fn a_merged_pull_request_is_recorded_with_its_base_and_branch() {
    let user = forge_user();
    user.gh_script(json!({"pulls": {"acme/app": {}}}));
    declare_github(&user, Value::Null);
    refresh(&user);
    user.gh_script(json!({"pulls": {"acme/app": {
        "fix/208-retry": pull(212, "fix/208-retry", "Retry failed uploads", "OPEN", NEW)}}}));
    refresh(&user);

    let opened = entry_once(&user, "pull", |_| true);
    assert_eq!(
        opened["title"], "Opened #212 \"Retry failed uploads\"",
        "{opened}"
    );
    assert_eq!(opened["outside"], json!(["title"]), "{opened}");

    user.gh_script(json!({"pulls": {"acme/app": {
        "fix/208-retry": pull(212, "fix/208-retry", "Retry failed uploads", "MERGED", NEW)}}}));
    user.call("test.advance", json!({"ms": 1000})).unwrap();
    refresh(&user);

    let merged = entry_once(&user, "pull", |entry| {
        entry["title"]
            .as_str()
            .is_some_and(|title| title.starts_with("Merged"))
    });
    assert_eq!(merged["id"], opened["id"], "one entry per pull request");
    assert_eq!(
        merged["title"], "Merged #212 \"Retry failed uploads\" into main",
        "{merged}"
    );
    let body = merged["body"].as_str().unwrap();
    assert!(body.contains("fix/208-retry"), "{merged}");
    assert!(body.contains("0123456789abcdef"), "{merged}");
    assert!(
        sources_of(&merged)
            .iter()
            .any(|source| source["kind"] == "pull" && source["value"] == "#212"),
        "{merged}"
    );
    assert_eq!(of_type(&user, "pull").len(), 1);
}

#[test]
fn a_pull_request_closed_unmerged_is_recorded() {
    let user = forge_user();
    user.gh_script(json!({"pulls": {"acme/app": {}}}));
    declare_github(&user, Value::Null);
    refresh(&user);
    user.gh_script(json!({"pulls": {"acme/app": {
        "spike/cache": pull(214, "spike/cache", "Try a cache", "OPEN", NEW)}}}));
    refresh(&user);
    entry_once(&user, "pull", |_| true);

    user.gh_script(json!({"pulls": {"acme/app": {
        "spike/cache": pull(214, "spike/cache", "Try a cache", "CLOSED", NEW)}}}));
    user.call("test.advance", json!({"ms": 1000})).unwrap();
    refresh(&user);

    let closed = entry_once(&user, "pull", |entry| {
        entry["title"]
            .as_str()
            .is_some_and(|title| title.starts_with("Closed"))
    });
    assert_eq!(
        closed["title"], "Closed #214 \"Try a cache\" unmerged",
        "{closed}"
    );
    assert_eq!(of_type(&user, "pull").len(), 1);
}

#[test]
fn a_pull_request_first_seen_merged_is_recorded_as_merged() {
    let user = forge_user();
    user.gh_script(json!({"pulls": {"acme/app": {}}}));
    declare_github(&user, Value::Null);
    refresh(&user);

    user.gh_script(json!({"pulls": {"acme/app": {
        "fix/208-retry": pull(212, "fix/208-retry", "Retry failed uploads", "MERGED", NEW)}}}));
    refresh(&user);

    let merged = entry_once(&user, "pull", |_| true);
    assert_eq!(
        merged["title"], "Merged #212 \"Retry failed uploads\" into main",
        "{merged}"
    );
}

#[test]
fn a_secret_in_a_pull_request_title_is_masked_in_its_entry() {
    let user = forge_user();
    user.gh_script(json!({"pulls": {"acme/app": {}}}));
    declare_github(&user, Value::Null);
    refresh(&user);

    user.gh_script(json!({"pulls": {"acme/app": {
        "fix/keys": pull(215, "fix/keys", &format!("Drop the key {SECRET}"), "OPEN", NEW)}}}));
    refresh(&user);

    let opened = entry_once(&user, "pull", |_| true);
    no_secret_in(&opened);
}

#[test]
fn a_secret_in_a_ticket_title_is_masked_in_its_entry() {
    let user = forge_user();
    let title = format!("The key {SECRET} leaked");
    user.gh_script(json!({"pulls": {"acme/app": {}},
        "issues": {"acme/app": {"209": issue(209, &title, "OPEN", OLD)}}}));
    declare_github(&user, json!({"kind": "github", "repository": "."}));
    refresh(&user);

    user.gh_script(json!({"pulls": {"acme/app": {}},
        "issues": {"acme/app": {"209": issue(209, &title, "CLOSED", NEW)}}}));
    refresh(&user);

    let closed = entry_once(&user, "ticket", |_| true);
    no_secret_in(&closed);
}

#[test]
fn a_pull_request_names_the_session_of_its_branch() {
    let user = forge_user();
    user.gh_script(json!({"pulls": {"acme/app": {}}}));
    declare_github(&user, Value::Null);
    refresh(&user);
    user.call(
        "workspace.create",
        json!({"project": "app", "name": "retry", "branch": "fix/208-retry", "offline": true}),
    )
    .unwrap();
    let answer = user
        .call(
            "agent.run",
            json!({"project": "app", "workspace": "retry", "message": "GREET"}),
        )
        .unwrap();
    let session = answer["agent"]["id"].as_str().unwrap().to_owned();

    user.gh_script(json!({"pulls": {"acme/app": {
        "fix/208-retry": pull(212, "fix/208-retry", "Retry failed uploads", "OPEN", NEW)}}}));
    refresh(&user);

    let opened = entry_once(&user, "pull", |_| true);
    assert!(
        sources_of(&opened)
            .iter()
            .any(|source| source["kind"] == "session" && source["value"] == session.as_str()),
        "{opened}"
    );
}

#[test]
fn a_closed_ticket_is_recorded_and_its_reopening_too() {
    let user = forge_user();
    user.gh_script(json!({"pulls": {"acme/app": {}},
        "issues": {"acme/app": {"208": issue(208, "Uploads fail on a slow network", "OPEN", OLD)}}}));
    declare_github(&user, json!({"kind": "github", "repository": "."}));
    refresh(&user);

    user.gh_script(json!({"pulls": {"acme/app": {}},
        "issues": {"acme/app": {"208": issue(208, "Uploads fail on a slow network", "CLOSED", NEW)}}}));
    refresh(&user);
    let closed = entry_once(&user, "ticket", |_| true);
    assert_eq!(
        closed["title"], "Closed #208 \"Uploads fail on a slow network\"",
        "{closed}"
    );

    user.gh_script(json!({"pulls": {"acme/app": {}},
        "issues": {"acme/app": {"208": issue(208, "Uploads fail on a slow network", "OPEN", NEW)}}}));
    user.call("test.advance", json!({"ms": 1000})).unwrap();
    refresh(&user);
    let reopened = entry_once(&user, "ticket", |entry| {
        entry["title"]
            .as_str()
            .is_some_and(|title| title.starts_with("Reopened"))
    });
    assert_eq!(reopened["id"], closed["id"], "one entry per ticket");
}

#[test]
fn with_memory_off_globally_nothing_is_recorded_until_it_is_on_again() {
    let user = user();
    project(&user, "app");
    let set = user.call("memory.set", json!({"on": false})).unwrap();
    assert_eq!(set["on"], false, "{set}");
    assert_eq!(
        user.call("memory.settings", json!({})).unwrap()["on"],
        false
    );
    let config = std::fs::read_to_string(user.path("config/flottille/memory.toml")).unwrap();
    assert!(config.contains("on = false"), "{config}");

    root(&user, "app", "While it was off");
    user.call("memory.set", json!({"on": true})).unwrap();
    root(&user, "app", "Once it is on");

    entry_once(&user, "session", |entry| {
        entry["title"] == "\"Once it is on\" started"
    });
    std::thread::sleep(Duration::from_millis(500));
    let sessions = of_type(&user, "session");
    assert_eq!(
        sessions.len(),
        1,
        "what happened while it was off: {sessions:?}"
    );
}

#[test]
fn with_memory_off_in_a_project_nothing_is_recorded_there() {
    let user = user();
    project(&user, "app");
    project(&user, "site");
    let set = user
        .call("memory.set", json!({"project": "app", "on": false}))
        .unwrap();
    assert_eq!(
        set["project"],
        json!({"name": "app", "on": false, "private": []}),
        "{set}"
    );
    let file = std::fs::read_to_string(user.project_file("app")).unwrap();
    assert!(file.contains("[memory]"), "{file}");

    root(&user, "app", "In app");
    root(&user, "site", "In site");

    entries_once(&user, "site");
    std::thread::sleep(Duration::from_millis(500));
    assert!(of_type(&user, "session").is_empty(), "app records nothing");
    // The entries stay, and it records again once on.
    user.call("memory.set", json!({"project": "app", "on": true}))
        .unwrap();
    let file = std::fs::read_to_string(user.project_file("app")).unwrap();
    assert!(!file.contains("on = false"), "{file}");
    root(&user, "app", "Back in app");
    entry_once(&user, "session", |entry| {
        entry["title"] == "\"Back in app\" started"
    });
}

fn entries_once(user: &User, project: &str) -> Vec<Value> {
    let mut found = Vec::new();
    eventually(&format!("an entry of {project}"), || {
        found = entries(user, json!({"project": project}));
        !found.is_empty()
    });
    found
}

#[test]
fn memory_list_filters_by_type_words_dates_and_session() {
    let user = user();
    project(&user, "app");
    let first = root(&user, "app", "Retry the uploads");
    let second = root(&user, "app", "Speed up the thumbnails");
    entry_once(&user, "session", |entry| {
        entry["title"] == "\"Speed up the thumbnails\" started"
    });
    entry_once(&user, "session", |entry| {
        entry["title"] == "\"Retry the uploads\" started"
    });

    let all = entries(&user, json!({"project": "app"}));
    assert_eq!(all.len(), 2, "{all:?}");
    assert!(
        all[0]["at"].as_u64() >= all[1]["at"].as_u64(),
        "newest first: {all:?}"
    );
    let found = entries(&user, json!({"project": "app", "words": "thumbnails"}));
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(found[0]["title"], "\"Speed up the thumbnails\" started");
    let of_first = entries(&user, json!({"project": "app", "session": first}));
    assert_eq!(of_first.len(), 1, "{of_first:?}");
    assert_eq!(of_first[0]["title"], "\"Retry the uploads\" started");
    let _ = second;
    assert!(entries(&user, json!({"project": "app", "type": "pull"})).is_empty());
    let tomorrow = entries(&user, json!({"project": "app", "since": "2999-01-01"}));
    assert!(tomorrow.is_empty(), "{tomorrow:?}");
    let until = entries(&user, json!({"project": "app", "until": "2000-01-01"}));
    assert!(until.is_empty(), "{until:?}");
    // No project: the global entries alone, none yet.
    assert!(entries(&user, json!({})).is_empty());
    let refused = user
        .call("memory.list", json!({"project": "nowhere"}))
        .unwrap_err();
    assert_eq!(refused.0, "not-found", "{refused:?}");
}

#[test]
fn memory_list_pages_with_a_cursor() {
    let user = user();
    project(&user, "app");
    for n in 0..3 {
        root(&user, "app", &format!("Session {n}"));
    }
    eventually("three entries", || of_type(&user, "session").len() == 3);

    let page = user
        .call("memory.list", json!({"project": "app", "limit": 2}))
        .unwrap();
    assert_eq!(page["entries"].as_array().unwrap().len(), 2, "{page}");
    let cursor = page["cursor"].clone();
    assert!(cursor.is_string(), "{page}");
    let next = user
        .call(
            "memory.list",
            json!({"project": "app", "limit": 2, "cursor": cursor}),
        )
        .unwrap();
    let rest = next["entries"].as_array().unwrap();
    assert_eq!(rest.len(), 1, "{next}");
    assert!(next["cursor"].is_null(), "{next}");
    let ids: std::collections::BTreeSet<_> = page["entries"]
        .as_array()
        .unwrap()
        .iter()
        .chain(rest)
        .map(|entry| entry["id"].as_str().unwrap().to_owned())
        .collect();
    assert_eq!(ids.len(), 3);
}

#[test]
fn memory_show_gives_one_entry_whole_and_refuses_an_unknown_id() {
    let user = user();
    project(&user, "app");
    root(&user, "app", "Retry the uploads");
    let listed = entry_once(&user, "session", |_| true);

    let shown = user
        .call("memory.show", json!({"id": listed["id"]}))
        .unwrap();
    assert_eq!(shown["entry"]["id"], listed["id"], "{shown}");
    assert_eq!(shown["entry"]["title"], listed["title"], "{shown}");
    assert!(shown["entry"]["links"].is_array(), "{shown}");
    assert!(shown["entry"]["written_at"].is_u64(), "{shown}");

    let refused = user
        .call("memory.show", json!({"id": "M-999999"}))
        .unwrap_err();
    assert_eq!(refused.0, "not-found", "{refused:?}");
}

#[test]
fn the_command_line_lists_and_shows_the_memory() {
    let user = user();
    project(&user, "app");
    root(&user, "app", "Retry the uploads");
    let entry = entry_once(&user, "session", |_| true);
    let id = entry["id"].as_str().unwrap();

    let listed = user.run(&["memory", "list", "--project", "app"]);
    assert!(listed.status.success(), "{listed:?}");
    let text = String::from_utf8(listed.stdout).unwrap();
    assert!(text.contains(id), "{text}");
    assert!(text.contains("session"), "{text}");
    assert!(text.contains("\"Retry the uploads\" started"), "{text}");

    let json_listed = user.run(&["memory", "list", "--project", "app", "--json"]);
    let parsed: Value = serde_json::from_slice(&json_listed.stdout).unwrap();
    assert_eq!(parsed["entries"][0]["id"], id);

    let shown = user.run(&["memory", "show", id]);
    assert!(shown.status.success(), "{shown:?}");
    let text = String::from_utf8(shown.stdout).unwrap();
    assert!(text.contains("by flottille"), "{text}");
    assert!(text.contains("Started"), "{text}");

    let by_file = user.run(&[
        "memory",
        "list",
        "--project",
        "app",
        "--file",
        "src/upload",
        "--json",
    ]);
    assert!(by_file.status.success(), "{by_file:?}");
    let parsed: Value = serde_json::from_slice(&by_file.stdout).unwrap();
    assert_eq!(
        parsed["entries"],
        json!([]),
        "no entry is about that folder"
    );

    let off = user.run(&["memory", "set", "--project", "app", "--off"]);
    assert!(off.status.success(), "{off:?}");
    assert_eq!(
        user.call("memory.settings", json!({"project": "app"}))
            .unwrap()["project"]["on"],
        false
    );
}

#[test]
fn the_last_30_days_are_filled_in_at_the_first_start() {
    let user = user();
    project(&user, "app");
    let old = root(&user, "app", "Work of last spring");
    let recent = root(&user, "app", "Work of this week");
    eventually("both recorded", || of_type(&user, "session").len() == 2);
    assert!(user.run(&["daemon", "stop"]).status.success());
    // The store as the version before the memory left it: no entry, no cursor, and the first
    // session forty days back.
    let store = rusqlite::Connection::open(user.path("state/flottille/flottille.db")).unwrap();
    store.execute("DELETE FROM memory_entries", []).unwrap();
    store.execute("DELETE FROM memory_cursor", []).unwrap();
    store
        .execute(
            "UPDATE events SET at = at - ?1 WHERE json_extract(data, '$.agent') = ?2",
            rusqlite::params![40 * DAY, old],
        )
        .unwrap();
    drop(store);

    user.status();

    let filled = entry_once(&user, "session", |entry| {
        entry["title"] == "\"Work of this week\" started"
    });
    assert_eq!(filled["filled"], true, "{filled}");
    assert!(
        sources_of(&filled)
            .iter()
            .any(|source| source["value"] == recent.as_str())
    );
    std::thread::sleep(Duration::from_millis(500));
    let sessions = of_type(&user, "session");
    assert_eq!(
        sessions.len(),
        1,
        "nothing older than 30 days: {sessions:?}"
    );
    // Filled once: a restart fills nothing again, and writes nothing of what it filled.
    let written = events_named(&user, "memory.written").len();
    assert!(user.run(&["daemon", "stop"]).status.success());
    let (filled_upto, before) = memory_rows(&user);
    user.status();
    std::thread::sleep(Duration::from_millis(500));
    assert!(user.run(&["daemon", "stop"]).status.success());
    let (filled_upto_after, after) = memory_rows(&user);
    assert_eq!(filled_upto_after, filled_upto, "the fill's end is kept");
    assert_eq!(after, before, "no entry made nor changed");
    user.status();
    assert_eq!(events_named(&user, "memory.written").len(), written);
    assert_eq!(of_type(&user, "session").len(), 1);
}

/// The end of the first start's fill, and every entry as `(id, updated_at, title)`, read from the
/// store of a stopped daemon.
fn memory_rows(user: &User) -> (u64, Vec<(String, u64, String)>) {
    let store = rusqlite::Connection::open(user.path("state/flottille/flottille.db")).unwrap();
    let filled_upto = store
        .query_row("SELECT filled_upto FROM memory_cursor", [], |row| {
            row.get(0)
        })
        .unwrap();
    let mut statement = store
        .prepare("SELECT id, updated_at, title FROM memory_entries ORDER BY n")
        .unwrap();
    let rows = statement
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    (filled_upto, rows)
}

/// The whole entry as text: what a secret must never be in.
fn no_secret_in(entry: &Value) {
    let text = entry.to_string();
    assert!(!text.contains(SECRET), "{text}");
    assert!(text.contains("[masked]"), "{text}");
}

#[test]
fn a_secret_in_a_report_is_masked_in_its_entry() {
    let user = user();
    project(&user, "app");
    let id = root(&user, "app", "Rotate the keys");
    send(&user, &id, "REPORT-SECRET");

    let reported = entry_once(&user, "session", |entry| {
        entry["title"] == "\"Rotate the keys\" reported"
    });
    no_secret_in(&reported);
}

#[test]
fn a_secret_in_a_session_s_place_is_masked_in_its_entry() {
    let user = user();
    project(&user, "app");
    user.call(
        "workspace.create",
        json!({"project": "app", "name": "keys", "branch": format!("fix/{SECRET}"),
            "offline": true}),
    )
    .unwrap();
    user.call(
        "agent.run",
        json!({"project": "app", "workspace": "keys", "message": "GREET"}),
    )
    .unwrap();

    let started = entry_once(&user, "session", |_| true);
    no_secret_in(&started);
}

#[test]
fn a_secret_in_an_answer_is_masked_in_its_entry() {
    let user = user();
    project(&user, "app");
    let id = root(&user, "app", "ASK-USER now");
    eventually("the question", || question_of(&user, &id).is_some());
    let asked = question_of(&user, &id).unwrap();

    user.call(
        "agent.answer",
        json!({"agent": id, "question": asked,
            "answers": [{"text": format!("Keep it, the key is {SECRET}")}]}),
    )
    .unwrap();

    let answer = entry_once(&user, "answer", |_| true);
    no_secret_in(&answer);
}

#[test]
fn a_secret_in_a_message_that_answers_is_masked_in_its_entry() {
    let user = user();
    project(&user, "app");
    let id = root(&user, "app", "ASK-USER now");
    eventually("the question", || question_of(&user, &id).is_some());

    user.call(
        "agent.send",
        json!({"agent": id, "message": format!("Keep it, the key is {SECRET}"),
            "seen": [question_of(&user, &id).unwrap()]}),
    )
    .unwrap();

    let answer = entry_once(&user, "answer", |_| true);
    no_secret_in(&answer);
}

#[test]
fn a_secret_in_a_request_s_reasons_is_masked_in_its_entry() {
    let user = user();
    project(&user, "app");
    root(&user, "app", "ASK-SECRET-FILE please");
    let number = pending_request(&user);

    user.call("approval.deny", json!({"number": number}))
        .unwrap();

    let denied = entry_once(&user, "request", |_| true);
    no_secret_in(&denied);
}

/// The number of the first request waiting for the user, once there is one.
fn pending_request(user: &User) -> u64 {
    let mut number = 0;
    eventually("the request", || {
        let listed = user.call("approval.list", json!({})).unwrap();
        match listed["requests"].as_array().unwrap().first() {
            Some(request) => {
                number = request["number"].as_u64().unwrap();
                true
            }
            None => false,
        }
    });
    number
}

#[test]
fn a_request_allowed_against_the_strong_warning_is_recorded() {
    let user = user();
    project(&user, "app");
    root(&user, "app", "SET-ABOUT please");
    let number = pending_request(&user);
    let listed = user.call("approval.list", json!({})).unwrap();
    assert_eq!(listed["requests"][0]["class"], "base", "{listed}");

    user.call("approval.approve", json!({"number": number}))
        .unwrap();

    let allowed = entry_once(&user, "request", |_| true);
    let title = allowed["title"].as_str().unwrap();
    assert!(
        title.starts_with("Allowed against the strong warning: "),
        "{allowed}"
    );
}

#[test]
fn a_led_session_is_recorded_as_a_root_with_its_launcher_among_its_sources() {
    let user = user();
    project(&user, "app");
    let lead = root(&user, "app", "LAUNCH-LED now");
    // A led session is judged: with no judge, the user allows it.
    let number = pending_request(&user);
    user.call("approval.approve", json!({"number": number}))
        .unwrap();

    let led = entry_once(&user, "session", |entry| {
        entry["title"] == "\"Login page\" started"
    });
    let sources = sources_of(&led);
    assert!(
        sources
            .iter()
            .any(|source| source["kind"] == "session" && source["value"] == lead.as_str()),
        "{led}"
    );
    assert!(
        sources
            .iter()
            .any(|source| source["kind"] == "session" && source["value"] != lead.as_str()),
        "its own session: {led}"
    );
}

#[test]
fn a_handed_session_is_recorded_as_a_root_with_its_launcher_among_its_sources() {
    let user = user();
    project(&user, "app");
    let launcher = root(&user, "app", "LAUNCH-HANDED now");
    let number = pending_request(&user);
    user.call("approval.approve", json!({"number": number}))
        .unwrap();

    let handed = entry_once(&user, "session", |entry| {
        entry["title"] == "\"Docs pass\" started"
    });
    assert!(
        sources_of(&handed)
            .iter()
            .any(|source| source["kind"] == "session" && source["value"] == launcher.as_str()),
        "{handed}"
    );
}
