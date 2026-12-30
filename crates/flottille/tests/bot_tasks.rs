//! A bot's tasks (`docs/bots.md`, "Its tasks"; `docs/tools.md`, "A bot's tasks"): its own
//! tracking of the work under way, made and moved with `bot_task`, each session it launches
//! attached to the task it serves, read by the user with `bot.tasks`, never managed by them. Done
//! only with a proof, dropped only with a reason said in its conversation. Against the real daemon
//! with the fake ACP agent, throwaway projects and temporary XDG folders.

use crate::common;

use std::time::{Duration, Instant};

use common::User;
use common::mcp::{Answer, Mcp, server_of};
use flottille_core::store::Store;
use serde_json::{Value, json};

const BOUNDARY: &str = "__SYSTEM_PROMPT_DYNAMIC_BOUNDARY__";

fn user() -> User {
    let user = User::with_fake_agent().with_env("FLOTTILLE_TEST_CLOCK", "1");
    user.fake_script(json!({"turns": [
        {"when": "Fix the login.", "do": [{"say": "On it."}]},
        {"when": "Cover the logout.", "do": [{"say": "Covered."}]},
        // The bot answers the user with `tell` (#2048): no reminder comes after.
        {"when": "hello", "do": [{"mcp": {"tool": "tell", "arguments": {"text": "Hello."}}}]}
    ]}));
    let folder = user.path("work/app");
    user.git_init(&folder);
    std::fs::write(folder.join("README.md"), "app\n").unwrap();
    user.git(&folder, &["add", "."]);
    user.git(&folder, &["commit", "--quiet", "-m", "start"]);
    user.call("project.add", json!({"folder": folder, "name": "app"}))
        .unwrap();
    user
}

fn eventually(what: &str, check: impl Fn() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(20);
    while !check() {
        assert!(Instant::now() < deadline, "{what} never happened");
        std::thread::sleep(Duration::from_millis(25));
    }
}

fn store(user: &User) -> Store {
    Store::open_read_only(&user.path("state/flottille/flottille.db")).unwrap()
}

fn turns(user: &User, agent: &str) -> usize {
    store(user)
        .last_agent_events(agent, "agent.turn_ended", 200)
        .unwrap()
        .len()
}

/// The bot `name`, in Full, once it answered its first message: its id and its
/// MCP session.
fn bot(user: &User, name: &str) -> (String, Mcp) {
    let made = user
        .call(
            "bot.create",
            json!({"name": name, "look": {"colour": "#3b82f6"}, "mode": "full"}),
        )
        .unwrap();
    let id = made["bot"]["id"].as_str().unwrap().to_owned();
    let opened = user.received_requests("session/new").len();
    user.call("bot.send", json!({"bot": id, "message": "hello"}))
        .unwrap();
    let (url, authorization) = server_of(user, opened);
    eventually("the bot's answer", || turns(user, &id) >= 1);
    (id, Mcp::initialize(&url, &authorization))
}

/// The task `title` the bot adds: its id.
fn add(mcp: &Mcp, title: &str) -> u64 {
    let added = mcp.call("bot_task", json!({"action": "add", "title": title}));
    assert!(!added.error, "{}", added.text);
    tasks_of(&added.text)
}

/// The id an answer of `bot_task` names first (`Task 3 "…"`).
fn tasks_of(text: &str) -> u64 {
    text.strip_prefix("Task ")
        .and_then(|rest| rest.split_whitespace().next())
        .and_then(|id| id.parse().ok())
        .unwrap_or_else(|| panic!("no task id in {text}"))
}

fn tasks(user: &User, bot: &str) -> Value {
    user.call("bot.tasks", json!({"bot": bot})).unwrap()
}

fn open(user: &User, bot: &str) -> Vec<Value> {
    tasks(user, bot)["open"].as_array().unwrap().clone()
}

fn history(user: &User, bot: &str) -> Vec<Value> {
    tasks(user, bot)["history"].as_array().unwrap().clone()
}

fn task(user: &User, bot: &str, id: u64) -> Value {
    let listed = tasks(user, bot);
    listed["open"]
        .as_array()
        .unwrap()
        .iter()
        .chain(listed["history"].as_array().unwrap())
        .find(|task| task["id"] == id)
        .cloned()
        .unwrap_or_else(|| panic!("no task {id} in {listed}"))
}

/// The session `title` the bot launches and leads for `task`: the answer, and its id once started.
fn launch(
    user: &User,
    mcp: &Mcp,
    title: &str,
    brief: &str,
    task: Option<u64>,
) -> (Answer, Option<String>) {
    let mut arguments = json!({"kind": "led", "title": title, "brief": brief});
    if let Some(task) = task {
        arguments["task"] = task.into();
    }
    let answer = mcp.call("agent_launch", arguments);
    if answer.error {
        return (answer, None);
    }
    let id = user.call("agent.list", json!({})).unwrap()["agents"]
        .as_array()
        .unwrap()
        .iter()
        .find(|agent| agent["title"] == title)
        .map(|agent| agent["id"].as_str().unwrap().to_owned());
    (answer, id)
}

/// The events of the bot's conversation named `name`, oldest first.
fn said(user: &User, bot: &str, name: &str) -> Vec<Value> {
    user.call("agent.show", json!({"agent": bot})).unwrap()["events"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|event| event["name"] == name)
        .map(|event| event["data"].clone())
        .collect()
}

#[test]
fn bot_task_add_makes_a_task_to_do_update_moves_it_and_bot_tasks_gives_it() {
    let user = user();
    let (bot, mcp) = bot(&user, "Ada");

    let id = add(&mcp, "Fix the login");

    let listed = open(&user, &bot);
    assert_eq!(listed.len(), 1, "{listed:?}");
    assert_eq!(listed[0]["title"], "Fix the login");
    assert_eq!(listed[0]["state"], "to_do");
    assert!(history(&user, &bot).is_empty());

    let moved = mcp.call(
        "bot_task",
        json!({"action": "update", "task": id, "state": "in_progress"}),
    );
    assert!(!moved.error, "{}", moved.text);
    assert_eq!(task(&user, &bot, id)["state"], "in_progress");
    // Each change is told to the window.
    let changed = store(&user).events_named(&["bot_task.changed"], 0).unwrap();
    assert_eq!(changed.len(), 2, "{changed:?}");
    assert_eq!(changed[1].data["bot"], bot.as_str());
    assert_eq!(changed[1].data["task"]["state"], "in_progress");
}

#[test]
fn the_task_s_card_is_posted_once_when_work_starts() {
    let user = user();
    let (bot, mcp) = bot(&user, "Ada");
    let id = add(&mcp, "Fix the login");
    assert!(said(&user, &bot, "bot.task_card").is_empty());

    for state in ["in_progress", "waiting_for_you", "in_progress"] {
        let moved = mcp.call(
            "bot_task",
            json!({"action": "update", "task": id, "state": state}),
        );
        assert!(!moved.error, "{}", moved.text);
    }

    let cards = said(&user, &bot, "bot.task_card");
    assert_eq!(cards.len(), 1, "{cards:?}");
    assert_eq!(cards[0]["task"], id);
}

#[test]
fn a_launch_with_the_task_attaches_the_session_and_attach_attaches_a_second() {
    let user = user();
    let (bot, mcp) = bot(&user, "Ada");
    let id = add(&mcp, "Fix the login");

    let (answer, first) = launch(&user, &mcp, "Login", "Fix the login.", Some(id));
    assert!(!answer.error, "{}", answer.text);
    let first = first.unwrap();
    let attached = task(&user, &bot, id);
    assert_eq!(
        attached["sessions"].as_array().unwrap().len(),
        1,
        "{attached}"
    );
    assert_eq!(attached["sessions"][0]["id"], first.as_str());
    assert_eq!(attached["sessions"][0]["title"], "Login");
    // Work started: its card is posted.
    assert_eq!(said(&user, &bot, "bot.task_card").len(), 1);

    // A session of the user's it works with.
    let other = user
        .call(
            "agent.run",
            json!({"project": "app", "message": "Cover the logout."}),
        )
        .unwrap()["agent"]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let attach = mcp.call(
        "bot_task",
        json!({"action": "attach", "task": id, "sessions": [other]}),
    );
    assert!(!attach.error, "{}", attach.text);

    let sessions: Vec<Value> = task(&user, &bot, id)["sessions"]
        .as_array()
        .unwrap()
        .clone();
    let ids: Vec<&str> = sessions.iter().map(|s| s["id"].as_str().unwrap()).collect();
    assert_eq!(ids, [first.as_str(), other.as_str()]);
    // An unknown session is refused.
    let unknown = mcp.call(
        "bot_task",
        json!({"action": "attach", "task": id, "sessions": ["nope"]}),
    );
    assert!(unknown.error, "{}", unknown.text);
}

#[test]
fn a_bot_s_launch_without_a_task_is_refused() {
    let user = user();
    let (_, mcp) = bot(&user, "Ada");

    let (answer, session) = launch(&user, &mcp, "Login", "Fix the login.", None);

    assert!(answer.error, "{}", answer.text);
    assert!(answer.text.contains("task"), "{}", answer.text);
    assert!(answer.text.contains("bot_task add"), "{}", answer.text);
    assert!(session.is_none());
    // Its tool says a session takes one: its own agents take none (#2125).
    let listed = mcp.tools();
    let launch = listed
        .iter()
        .find(|tool| tool["name"] == "agent_launch")
        .unwrap();
    let said = launch["description"].as_str().unwrap();
    assert!(said.contains("task (required for session)"), "{launch}");
}

#[test]
fn a_launch_for_a_task_done_or_another_bot_s_is_refused() {
    let user = user();
    let (_, ada) = bot(&user, "Ada");
    let (_, bea) = bot(&user, "Bea");
    let hers = add(&bea, "Add the export");
    let (answer, _) = launch(&user, &ada, "Export", "Add the export.", Some(hers));
    assert!(answer.error, "{}", answer.text);
    assert!(answer.text.contains("another bot's"), "{}", answer.text);

    let id = add(&ada, "Fix the login");
    let done = ada.call(
        "bot_task",
        json!({"action": "update", "task": id, "state": "done",
            "proof": "https://forge.example/app/pull/7"}),
    );
    assert!(!done.error, "{}", done.text);
    let (answer, _) = launch(&user, &ada, "Login", "Fix the login.", Some(id));
    assert!(answer.error, "{}", answer.text);
    assert!(answer.text.contains("reopen"), "{}", answer.text);
}

#[test]
fn done_without_proof_is_refused_with_its_sentence_and_with_a_merged_pull_request_s_link_it_passes()
{
    let user = user();
    let (bot, mcp) = bot(&user, "Ada");
    let id = add(&mcp, "Fix the login");

    let refused = mcp.call(
        "bot_task",
        json!({"action": "update", "task": id, "state": "done"}),
    );
    assert!(refused.error, "{}", refused.text);
    assert!(
        refused
            .text
            .contains("a task is done only with its proof: the link of what proves it"),
        "{}",
        refused.text
    );
    assert_eq!(task(&user, &bot, id)["state"], "to_do");

    let proof = "https://forge.example/app/pull/7";
    let done = mcp.call(
        "bot_task",
        json!({"action": "update", "task": id, "state": "done", "proof": proof}),
    );
    assert!(!done.error, "{}", done.text);
    assert!(open(&user, &bot).is_empty());
    let kept = history(&user, &bot);
    assert_eq!(kept.len(), 1);
    assert_eq!(kept[0]["state"], "done");
    assert_eq!(kept[0]["proof"], proof);
}

#[test]
fn dropped_without_reason_is_refused_and_with_one_it_leaves_the_list_its_reason_kept_and_said() {
    let user = user();
    let (bot, mcp) = bot(&user, "Ada");
    let id = add(&mcp, "Add the export");

    let refused = mcp.call(
        "bot_task",
        json!({"action": "update", "task": id, "state": "dropped"}),
    );
    assert!(refused.error, "{}", refused.text);
    assert!(refused.text.contains("reason"), "{}", refused.text);
    assert_eq!(open(&user, &bot).len(), 1);

    let reason = "the ticket was closed as a duplicate";
    let dropped = mcp.call(
        "bot_task",
        json!({"action": "update", "task": id, "state": "dropped", "reason": reason}),
    );
    assert!(!dropped.error, "{}", dropped.text);

    assert!(open(&user, &bot).is_empty());
    let kept = history(&user, &bot);
    assert_eq!(kept[0]["state"], "dropped");
    assert_eq!(kept[0]["reason"], reason);
    let lines = said(&user, &bot, "bot.task_dropped");
    assert_eq!(lines.len(), 1, "{lines:?}");
    assert_eq!(
        lines[0]["line"],
        format!("Dropped \"Add the export\": {reason}")
    );
}

#[test]
fn reopen_puts_a_dropped_task_back_in_the_list() {
    let user = user();
    let (bot, mcp) = bot(&user, "Ada");
    let id = add(&mcp, "Add the export");
    let dropped = mcp.call(
        "bot_task",
        json!({"action": "update", "task": id, "state": "dropped", "reason": "not now"}),
    );
    assert!(!dropped.error, "{}", dropped.text);
    // A task closed is changed only by reopening it.
    let moved = mcp.call(
        "bot_task",
        json!({"action": "update", "task": id, "state": "in_progress"}),
    );
    assert!(moved.error, "{}", moved.text);

    let reopened = mcp.call("bot_task", json!({"action": "reopen", "task": id}));

    assert!(!reopened.error, "{}", reopened.text);
    let listed = open(&user, &bot);
    assert_eq!(listed.len(), 1, "{listed:?}");
    assert_eq!(listed[0]["id"], id);
    assert_eq!(listed[0]["state"], "to_do");
    assert!(history(&user, &bot).is_empty());
}

#[test]
fn a_bot_cannot_update_another_bot_s_task() {
    let user = user();
    let (ada, ada_mcp) = bot(&user, "Ada");
    let (bea, bea_mcp) = bot(&user, "Bea");
    let id = add(&ada_mcp, "Fix the login");

    for call in [
        json!({"action": "update", "task": id, "state": "in_progress"}),
        json!({"action": "attach", "task": id, "sessions": [ada]}),
        json!({"action": "reopen", "task": id}),
    ] {
        let refused = bea_mcp.call("bot_task", call);
        assert!(refused.error, "{}", refused.text);
        assert!(refused.text.contains("another bot's"), "{}", refused.text);
    }
    assert_eq!(task(&user, &ada, id)["state"], "to_do");
    // It is shown on its bot's page and nowhere else.
    assert!(open(&user, &bea).is_empty());
}

#[test]
fn the_attached_session_ends_its_line_says_it_and_the_task_s_state_does_not_change() {
    let user = user();
    let (bot, mcp) = bot(&user, "Ada");
    let id = add(&mcp, "Fix the login");
    let moved = mcp.call(
        "bot_task",
        json!({"action": "update", "task": id, "state": "in_progress"}),
    );
    assert!(!moved.error, "{}", moved.text);
    let (answer, session) = launch(&user, &mcp, "Login", "Fix the login.", Some(id));
    assert!(!answer.error, "{}", answer.text);
    let session = session.unwrap();
    eventually("its first turn", || turns(&user, &session) >= 1);

    user.call("agent.stop", json!({"agent": session})).unwrap();

    eventually("its line saying it ended", || {
        task(&user, &bot, id)["sessions"][0]["state"] == "ended"
    });
    assert_eq!(task(&user, &bot, id)["state"], "in_progress");
}

#[test]
fn only_a_bot_has_bot_task() {
    let user = user();
    let (_, mcp) = bot(&user, "Ada");
    let id = add(&mcp, "Fix the login");
    let (_, session) = launch(&user, &mcp, "Login", "Fix the login.", Some(id));
    let session = session.unwrap();
    eventually("its first turn", || turns(&user, &session) >= 1);

    let names: Vec<String> = mcp
        .tools()
        .iter()
        .filter_map(|tool| tool["name"].as_str().map(str::to_owned))
        .collect();
    assert!(names.iter().any(|name| name == "bot_task"), "{names:?}");
    let agent = store(&user).agent(&session).unwrap().unwrap();
    assert!(
        !agent.tools.iter().any(|tool| tool.ends_with("bot_task")),
        "{:?}",
        agent.tools
    );
}

#[test]
fn the_role_s_fixed_part_holds_what_a_task_is_and_that_what_waits_long_is_no_task() {
    let user = user();
    let (bot, _) = bot(&user, "Ada");

    let record = store(&user).agent(&bot).unwrap().unwrap();
    let (fixed, _) = record.instructions.split_once(BOUNDARY).unwrap();
    assert!(fixed.contains("A task is work under way"), "{fixed}");
    assert!(fixed.contains("blocked a few days at most"), "{fixed}");
    assert!(fixed.contains("What is meant to wait long"), "{fixed}");
    assert!(fixed.contains("is no task"), "{fixed}");
    assert!(
        fixed.contains("Split what the user asks into tasks"),
        "{fixed}"
    );
    assert!(fixed.contains("only with its proof"), "{fixed}");
    assert!(fixed.contains("only with its reason"), "{fixed}");
    // Whom it waits for is said by the task, never by its title (#2614).
    assert!(
        fixed.contains("says whom and why (`waits_for`), never in its title"),
        "{fixed}"
    );
    assert!(
        fixed.contains("Tell the user only what finishes or needs them"),
        "{fixed}"
    );
}

/// A user with the fake `gh`, the project `app` of one repository `api` on GitHub `acme/api`, its
/// issues the tracker, its workspace `login` on `app/login` linked to the issue #5, whose pull
/// request #12 is open: a round of the items read them.
fn with_a_pull_request() -> User {
    let user = User::with_fake_agent().with_fake_gh();
    user.fake_script(json!({"turns": [
        {"when": "Fix the login.", "do": [{"say": "On it."}]}
    ]}));
    let folder = user.path("work/app");
    let dir = folder.join("api");
    user.git_init(&dir);
    std::fs::write(dir.join("README.md"), "api\n").unwrap();
    user.git(&dir, &["add", "."]);
    user.git(&dir, &["commit", "--quiet", "-m", "start"]);
    let remote = user.path("remotes/api.git");
    user.git(
        &user.path(""),
        &["init", "--quiet", "--bare", remote.to_str().unwrap()],
    );
    user.git(&dir, &["remote", "add", "origin", remote.to_str().unwrap()]);
    user.git(&dir, &["push", "--quiet", "origin", "main"]);
    user.git(
        &dir,
        &["remote", "set-url", "origin", "git@github.com:acme/api.git"],
    );
    user.call("project.add", json!({"folder": folder, "name": "app"}))
        .unwrap();
    let workspace = user
        .call(
            "workspace.create",
            json!({"project": "app", "name": "login", "offline": true}),
        )
        .unwrap();
    assert_eq!(workspace["state"], "ready", "{workspace}");
    user.call(
        "project.set_settings",
        json!({"name": "app",
            "repositories": [{"path": "api", "forge": {"kind": "github", "repository": "acme/api"}}],
            "tracker": {"kind": "github", "repository": "api"}}),
    )
    .unwrap();
    user.gh_script(json!({
        "issues": {"acme/api": {"5": {
            "number": 5, "title": "The login fails", "state": "OPEN", "body": "What it is.",
            "url": "https://github.com/acme/api/issues/5",
            "createdAt": "2026-10-01T10:00:00Z", "updatedAt": "2999-01-01T00:00:00Z",
            "comments": []
        }}},
        "pulls": {"acme/api": {"app/login": {
            "number": 12, "title": "Add the login page", "state": "OPEN", "isDraft": false,
            "headRefName": "app/login", "headRefOid": "aaaaaaa1", "baseRefName": "main",
            "url": "https://github.com/acme/api/pull/12", "statusCheckRollup": [],
            "comments": [], "reviews": [], "updatedAt": "2999-01-01T00:00:01Z"
        }}}
    }));
    user.call("items.refresh", json!({"project": "app"}))
        .unwrap();
    user.call(
        "workspace.link_ticket",
        json!({"project": "app", "name": "login", "ticket": "#5"}),
    )
    .unwrap();
    user
}

#[test]
fn an_attached_session_s_pull_request_is_drawn_from_what_flottille_knows() {
    let user = with_a_pull_request();
    let (bot, mcp) = bot(&user, "Ada");
    let id = add(&mcp, "Fix the login");

    let answer = mcp.call(
        "agent_launch",
        json!({"kind": "led", "task": id, "title": "Login", "brief": "Fix the login.",
            "workspace": "login"}),
    );
    assert!(!answer.error, "{}", answer.text);

    // What the session is about is said once the items are read with it.
    user.call("items.refresh", json!({"project": "app"}))
        .unwrap();
    eventually("its pull request", || {
        task(&user, &bot, id)["sessions"][0]["pull_request"]["key"] == "#12"
    });
    let session = &task(&user, &bot, id)["sessions"][0];
    assert_eq!(
        session["pull_request"]["url"],
        "https://github.com/acme/api/pull/12"
    );
}

#[test]
fn in_ask_a_bot_s_launch_without_a_task_is_refused_before_the_gate_with_no_request() {
    let user = user();
    let made = user
        .call(
            "bot.create",
            json!({"name": "Ada", "look": {"colour": "#3b82f6"}, "mode": "ask"}),
        )
        .unwrap();
    let bot = made["bot"]["id"].as_str().unwrap().to_owned();
    let opened = user.received_requests("session/new").len();
    user.call("bot.send", json!({"bot": bot, "message": "hello"}))
        .unwrap();
    let (url, authorization) = server_of(&user, opened);
    eventually("the bot's answer", || turns(&user, &bot) >= 1);
    let mcp = Mcp::initialize(&url, &authorization);
    // In Ask, a launch with a task is held for the user: the gate sees it.
    let id = add(&mcp, "Fix the login");
    let held = mcp.call(
        "agent_launch",
        json!({"kind": "led", "task": id, "title": "Login", "brief": "Fix the login."}),
    );
    assert!(held.text.starts_with("Waiting for"), "{}", held.text);
    let before = user.call("approval.list", json!({})).unwrap()["requests"]
        .as_array()
        .unwrap()
        .len();

    let (answer, session) = launch(&user, &mcp, "Logout", "Cover the logout.", None);

    assert!(answer.error, "{}", answer.text);
    assert!(answer.text.contains("bot_task add"), "{}", answer.text);
    assert!(session.is_none());
    let after = user.call("approval.list", json!({})).unwrap()["requests"]
        .as_array()
        .unwrap()
        .len();
    assert_eq!(after, before, "no request was made for it");
}

// Tasks that do not move (`docs/bots.md`, "Tasks that do not move").

/// What Flottille's watch of open tasks delivers to the bot.
const STALE: &str = "task-stale";
const DAY: u64 = 24 * 60 * 60 * 1000;

fn delivered(user: &User, agent: &str, kind: &str) -> Vec<String> {
    store(user)
        .last_deliveries(agent, 64)
        .unwrap()
        .into_iter()
        .filter(|delivery| delivery.kind == kind)
        .map(|delivery| delivery.body)
        .collect()
}

fn advance(user: &User, ms: u64) {
    user.call("test.advance", json!({"ms": ms})).unwrap();
}

fn stale_wakes(user: &User, bot: &str) -> Vec<String> {
    delivered(user, bot, STALE)
}

/// The bot's task `title`, moved to `state`: its id.
fn moved_to(mcp: &Mcp, title: &str, state: &str) -> u64 {
    let id = add(mcp, title);
    let moved = mcp.call(
        "bot_task",
        json!({"action": "update", "task": id, "state": state}),
    );
    assert!(!moved.error, "{}", moved.text);
    id
}

const SENTENCE_3: &str = "\"Add the export\" has not moved for 3 days: carry it on with a \
    concrete next step, or drop it with its reason";

#[test]
fn a_task_in_progress_with_no_movement_for_3_days_wakes_its_bot_once_with_the_sentence() {
    let user = user();
    let (bot, mcp) = bot(&user, "Ada");
    let id = moved_to(&mcp, "Add the export", "in_progress");

    advance(&user, 3 * DAY - 60_000);
    assert!(stale_wakes(&user, &bot).is_empty());
    assert!(task(&user, &bot, id)["stuck_days"].is_null());

    advance(&user, 60_000);
    let woken = stale_wakes(&user, &bot);
    assert_eq!(woken.len(), 1, "{woken:?}");
    assert!(woken[0].contains(SENTENCE_3), "{}", woken[0]);
    assert_eq!(task(&user, &bot, id)["stuck_days"], 3);

    // Once in the period: the sweeps of the next hours say nothing more.
    advance(&user, 60 * 60 * 1000);
    advance(&user, 60 * 60 * 1000);
    assert_eq!(stale_wakes(&user, &bot).len(), 1);
}

#[test]
fn a_turn_of_a_session_attached_to_it_counts_as_movement() {
    let user = user();
    let (bot, mcp) = bot(&user, "Ada");
    let id = moved_to(&mcp, "Add the export", "in_progress");
    let session = user
        .call(
            "agent.run",
            json!({"project": "app", "message": "Fix the login."}),
        )
        .unwrap()["agent"]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    eventually("its first turn", || turns(&user, &session) == 1);
    let attach = mcp.call(
        "bot_task",
        json!({"action": "attach", "task": id, "sessions": [session]}),
    );
    assert!(!attach.error, "{}", attach.text);
    // It is told once that it works for the bot now (#2127): a turn of its own.
    eventually("its turn told it works for the bot", || {
        turns(&user, &session) == 2
    });

    advance(&user, 2 * DAY);
    user.call(
        "agent.send",
        json!({"agent": session, "message": "Cover the logout."}),
    )
    .unwrap();
    eventually("its third turn", || turns(&user, &session) == 3);
    advance(&user, DAY + 60_000);

    assert!(stale_wakes(&user, &bot).is_empty());
    assert!(task(&user, &bot, id)["stuck_days"].is_null());
    // Three days after its turn, it has not moved.
    advance(&user, 2 * DAY);
    assert_eq!(stale_wakes(&user, &bot).len(), 1);
}

#[test]
fn three_more_days_without_movement_wake_it_again_and_it_reads_stuck_for_6_days() {
    let user = user();
    let (bot, mcp) = bot(&user, "Ada");
    let id = moved_to(&mcp, "Add the export", "in_progress");

    advance(&user, 3 * DAY);
    assert_eq!(stale_wakes(&user, &bot).len(), 1);
    advance(&user, 3 * DAY - 60_000);
    assert_eq!(stale_wakes(&user, &bot).len(), 1);
    advance(&user, 60_000);

    let woken = stale_wakes(&user, &bot);
    assert_eq!(woken.len(), 2, "{woken:?}");
    // The latest first.
    assert!(
        woken[0].contains("\"Add the export\" has not moved for 6 days"),
        "{}",
        woken[0]
    );
    assert_eq!(task(&user, &bot, id)["stuck_days"], 6);
}

#[test]
fn the_bot_updating_the_task_starts_the_count_again() {
    let user = user();
    let (bot, mcp) = bot(&user, "Ada");
    let id = moved_to(&mcp, "Add the export", "in_progress");
    advance(&user, 3 * DAY);
    assert_eq!(stale_wakes(&user, &bot).len(), 1);

    let moved = mcp.call(
        "bot_task",
        json!({"action": "update", "task": id, "ticket": "APP-12"}),
    );
    assert!(!moved.error, "{}", moved.text);
    assert!(task(&user, &bot, id)["stuck_days"].is_null());

    advance(&user, 3 * DAY - 60_000);
    assert_eq!(stale_wakes(&user, &bot).len(), 1);
    advance(&user, 60_000);
    let woken = stale_wakes(&user, &bot);
    assert_eq!(woken.len(), 2, "{woken:?}");
    assert!(woken[0].contains(SENTENCE_3), "{}", woken[0]);
}

#[test]
fn a_task_waiting_for_you_is_not_woken_by_this_watch() {
    let user = user();
    let (bot, mcp) = bot(&user, "Ada");
    let id = moved_to(&mcp, "Add the export", "waiting_for_you");

    advance(&user, 3 * DAY);
    advance(&user, 3 * DAY);

    assert!(stale_wakes(&user, &bot).is_empty());
    assert!(task(&user, &bot, id)["stuck_days"].is_null());
}

#[test]
fn the_setting_at_5_days_wakes_at_5_not_at_3() {
    let user = user();
    let (bot, mcp) = bot(&user, "Ada");
    assert_eq!(
        user.call("bot.show", json!({"bot": bot})).unwrap()["bot"]["stale_days"],
        3
    );
    let set = user
        .call("bot.set", json!({"bot": bot, "stale_days": 5}))
        .unwrap();
    assert_eq!(set["bot"]["stale_days"], 5);
    let refused = user.call("bot.set", json!({"bot": bot, "stale_days": 0}));
    assert!(refused.is_err(), "{refused:?}");
    let id = moved_to(&mcp, "Add the export", "in_progress");

    advance(&user, 3 * DAY);
    assert!(stale_wakes(&user, &bot).is_empty());
    assert!(task(&user, &bot, id)["stuck_days"].is_null());
    advance(&user, 2 * DAY);

    let woken = stale_wakes(&user, &bot);
    assert_eq!(woken.len(), 1, "{woken:?}");
    assert!(
        woken[0].contains("\"Add the export\" has not moved for 5 days"),
        "{}",
        woken[0]
    );
    assert_eq!(task(&user, &bot, id)["stuck_days"], 5);
}

#[test]
fn no_task_is_ever_dropped_by_flottille_and_nothing_reaches_the_inbox_for_it() {
    let user = user();
    let (bot, mcp) = bot(&user, "Ada");
    let id = moved_to(&mcp, "Add the export", "in_progress");
    let to_do = add(&mcp, "Cover the logout");

    for _ in 0..4 {
        advance(&user, 3 * DAY);
    }

    // A task to do is watched as every open one.
    assert_eq!(stale_wakes(&user, &bot).len(), 8);
    for task_id in [id, to_do] {
        let kept = task(&user, &bot, task_id);
        assert!(kept["state"] != "dropped", "{kept}");
        assert_eq!(kept["stuck_days"], 12, "{kept}");
    }
    assert_eq!(open(&user, &bot).len(), 2);
    assert!(said(&user, &bot, "bot.task_dropped").is_empty());
    let inbox = user.call("inbox.list", json!({})).unwrap();
    assert!(inbox["entries"].as_array().unwrap().is_empty(), "{inbox}");
    let notifications = user.call("notifications.list", json!({})).unwrap();
    // What the bot told the user of its own (#2048) is its message, not a task's.
    assert!(
        notifications["notifications"]
            .as_array()
            .unwrap()
            .iter()
            .all(|row| row["kind"] == "told"),
        "{notifications}"
    );
}

// Whom a task waits for, other than the user (#2614).

/// The bot's task `title`, which waits for `by` for a review: its id.
fn waiting(mcp: &Mcp, title: &str, by: &[&str]) -> u64 {
    let id = add(mcp, title);
    let said = change(mcp, id, json!({"waits_for": by, "why": "review of #12"}));
    assert!(!said.error, "{}", said.text);
    id
}

fn change(mcp: &Mcp, id: u64, change: Value) -> Answer {
    let mut call = json!({"action": "update", "task": id});
    for (key, value) in change.as_object().unwrap() {
        call[key] = value.clone();
    }
    mcp.call("bot_task", call)
}

#[test]
fn a_task_that_waits_for_someone_says_whom_and_not_in_progress() {
    let user = user();
    let (bot, mcp) = bot(&user, "Ada");
    let id = add(&mcp, "Ship the export");
    let said = change(
        &mcp,
        id,
        json!({"waits_for": ["Maya", " Noor ", "Maya"], "why": "review of #12"}),
    );
    assert!(
        said.text
            .contains("waits for Maya and Noor · review of #12."),
        "{}",
        said.text
    );
    let wait = task(&user, &bot, id)["waits_for"].clone();
    assert_eq!(wait["by"], json!(["Maya", "Noor"]));
    assert_eq!(wait["why"], "review of #12");
    let since = wait["since"].as_u64().unwrap();

    // Said again a day later, it still lasts since it was first said; someone else is a new wait.
    advance(&user, DAY);
    let again = json!({"waits_for": ["Maya", "Noor"], "why": "review of #12"});
    assert!(!change(&mcp, id, again).error);
    assert_eq!(task(&user, &bot, id)["waits_for"]["since"], since);
    let other = json!({"waits_for": ["Sam"], "why": "an answer on the colours"});
    assert!(!change(&mcp, id, other).error);
    assert!(
        task(&user, &bot, id)["waits_for"]["since"]
            .as_u64()
            .unwrap()
            > since
    );

    // The command line says it in the same words, before what is in progress.
    moved_to(&mcp, "Fix the login", "in_progress");
    let ran = user.run(&["bot", "tasks", "Ada"]);
    let out = String::from_utf8_lossy(&ran.stdout).into_owned();
    let lines: Vec<&str> = out.lines().collect();
    assert!(lines[1].ends_with("Fix the login: In progress"), "{out}");
    assert!(
        lines[0].contains("Ship the export: Waits for Sam · an answer on the colours, since "),
        "{out}"
    );
}

#[test]
fn it_goes_on_as_the_bot_says_so() {
    let user = user();
    let (bot, mcp) = bot(&user, "Ada");
    let id = waiting(&mcp, "Ship the export", &["Maya"]);
    // Another change of it leaves the wait.
    assert!(!change(&mcp, id, json!({"ticket": "ABC-12"})).error);
    assert_eq!(task(&user, &bot, id)["waits_for"]["by"], json!(["Maya"]));

    let said = change(&mcp, id, json!({"state": "in_progress"}));
    assert!(
        said.text
            .contains("is in progress. It waits for Maya no more"),
        "{}",
        said.text
    );
    let now = task(&user, &bot, id);
    assert!(now["waits_for"].is_null(), "{now}");
    assert_eq!(now["state"], "in_progress");

    // With no name, it waits for nobody any more, its state left as it is.
    let id = waiting(&mcp, "Fix the login", &["Noor"]);
    assert!(
        change(&mcp, id, json!({"pull": "#13"}))
            .text
            .contains("Noor")
    );
    assert!(!change(&mcp, id, json!({"waits_for": []})).error);
    let now = task(&user, &bot, id);
    assert!(now["waits_for"].is_null(), "{now}");
    assert_eq!(now["state"], "in_progress");
}

#[test]
fn done_or_dropped_it_waits_for_nobody() {
    let user = user();
    let (bot, mcp) = bot(&user, "Ada");
    let done = waiting(&mcp, "Ship the export", &["Maya"]);
    let proof = json!({"state": "done", "proof": "https://forge.example/app/pull/12"});
    assert!(!change(&mcp, done, proof).error);
    let dropped = waiting(&mcp, "Fix the login", &["Maya"]);
    let reason = json!({"state": "dropped", "reason": "a duplicate"});
    assert!(!change(&mcp, dropped, reason).error);
    for id in [done, dropped] {
        let ended = task(&user, &bot, id);
        assert!(ended["waits_for"].is_null(), "{ended}");
        let back = mcp.call("bot_task", json!({"action": "reopen", "task": id}));
        assert!(!back.error, "{}", back.text);
        assert!(task(&user, &bot, id)["waits_for"].is_null());
    }
}

#[test]
fn a_task_that_waits_for_someone_is_not_stuck_but_asked_again_once() {
    let user = user();
    let (bot, mcp) = bot(&user, "Ada");
    let id = waiting(&mcp, "Ship the export", &["Maya"]);
    advance(&user, 3 * DAY - 60_000);
    assert!(stale_wakes(&user, &bot).is_empty());

    advance(&user, 60_000);
    let woken = stale_wakes(&user, &bot);
    assert_eq!(woken.len(), 1, "{woken:?}");
    assert!(
        woken[0].contains(
            "\"Ship the export\" has waited for Maya · review of #12 for 3 days: ask again, or \
             go on otherwise"
        ),
        "{}",
        woken[0]
    );
    assert!(task(&user, &bot, id)["stuck_days"].is_null());

    // Not at each period after.
    advance(&user, 3 * DAY);
    advance(&user, 3 * DAY);
    assert_eq!(stale_wakes(&user, &bot).len(), 1);
    assert!(task(&user, &bot, id)["stuck_days"].is_null());

    // Once it goes on, it is watched as any other, from then.
    assert!(!change(&mcp, id, json!({"state": "in_progress"})).error);
    advance(&user, 3 * DAY - 60_000);
    assert_eq!(stale_wakes(&user, &bot).len(), 1);
    advance(&user, 60_000);
    assert_eq!(stale_wakes(&user, &bot).len(), 2);
    assert_eq!(task(&user, &bot, id)["stuck_days"], 3);
}

#[test]
fn the_user_s_wait_comes_before_someone_else_s() {
    let user = user();
    let (bot, mcp) = bot(&user, "Ada");
    let id = waiting(&mcp, "Ship the export", &["Maya"]);
    let said = change(&mcp, id, json!({"state": "waiting_for_you"}));
    assert!(
        said.text
            .contains("is waiting for you, waits for Maya · review of #12."),
        "{}",
        said.text
    );
    let both = task(&user, &bot, id);
    assert_eq!(both["state"], "waiting_for_you");
    assert_eq!(both["waits_for"]["by"], json!(["Maya"]));
    let ran = user.run(&["bot", "tasks", "Ada"]);
    let out = String::from_utf8_lossy(&ran.stdout).into_owned();
    assert!(
        out.contains(": Waiting for you. Waits for Maya · review of #12"),
        "{out}"
    );
}

#[test]
fn a_client_of_before_reads_it_in_progress() {
    let user = user();
    let (bot, mcp) = bot(&user, "Ada");
    let id = waiting(&mcp, "Ship the export", &["Maya"]);
    // The state it knows, as `bot.tasks` and the store say it.
    let said = task(&user, &bot, id);
    assert_eq!(said["state"], "in_progress");
    assert!(said["waits_for"].is_object());
    let kept = store(&user).bot_task(id).unwrap().unwrap();
    assert_eq!(kept.state.as_str(), "in_progress");
}

#[test]
fn whom_it_waits_for_is_names_with_what_for_and_never_ends_a_task() {
    let user = user();
    let (bot, mcp) = bot(&user, "Ada");
    let id = add(&mcp, "Ship the export");
    let long = "x".repeat(61);
    for refused in [
        json!({"waits_for": ["Maya"]}),
        json!({"why": "review of #12"}),
        json!({"waits_for": ["Maya"], "why": "review of #12", "state": "done",
            "proof": "https://forge.example/app/pull/12"}),
        json!({"waits_for": ["Maya"], "why": "review of #12", "state": "to_do"}),
        json!({"waits_for": [long], "why": "review of #12"}),
        json!({"waits_for": ["Maya\nNoor"], "why": "review of #12"}),
        json!({"waits_for": ["a", "b", "c", "d", "e", "f"], "why": "review of #12"}),
        json!({"waits_for": ["Maya"], "why": "x".repeat(121)}),
    ] {
        let answer = change(&mcp, id, refused.clone());
        assert!(answer.error, "{refused}: {}", answer.text);
        assert!(answer.text.contains("refused: "), "{}", answer.text);
    }
    let kept = task(&user, &bot, id);
    assert_eq!(kept["state"], "to_do");
    assert!(kept["waits_for"].is_null(), "{kept}");
}

// Each session whole on its task (#2044).

#[test]
fn an_attached_session_says_its_project_its_model_and_its_ticket() {
    let user = with_a_pull_request();
    let (bot, mcp) = bot(&user, "Ada");
    let id = add(&mcp, "Fix the login");
    let answer = mcp.call(
        "agent_launch",
        json!({"kind": "led", "task": id, "title": "Login", "brief": "Fix the login.",
            "workspace": "login"}),
    );
    assert!(!answer.error, "{}", answer.text);
    user.call("items.refresh", json!({"project": "app"}))
        .unwrap();
    eventually("its ticket", || {
        task(&user, &bot, id)["sessions"][0]["ticket"]["key"] == "#5"
    });

    let session = &task(&user, &bot, id)["sessions"][0];
    assert_eq!(session["project"], "app");
    assert_eq!(
        session["ticket"]["url"],
        "https://github.com/acme/api/issues/5"
    );
    // The model by name, as its line in `agent.list` says it.
    let listed = user.call("agent.list", json!({})).unwrap()["agents"]
        .as_array()
        .unwrap()
        .iter()
        .find(|agent| agent["id"] == session["id"])
        .unwrap()
        .clone();
    assert_eq!(session["model"], listed["runs_on"]["model"]);
    assert!(session["model"].is_string(), "{session}");
    assert_eq!(session["needs_you"], false);
}

#[test]
fn a_session_whose_request_waits_for_the_user_says_it_needs_them() {
    let user = user();
    user.fake_script(json!({"turns": [
        {"when": "Fix the login.", "do": [
            {"mcp": {"tool": "run", "arguments": {"line": "touch made.txt"}}}
        ]}
    ]}));
    let made = user
        .call(
            "bot.create",
            json!({"name": "Ada", "look": {"colour": "#3b82f6"}, "mode": "ask"}),
        )
        .unwrap();
    let bot = made["bot"]["id"].as_str().unwrap().to_owned();
    let opened = user.received_requests("session/new").len();
    user.call("bot.send", json!({"bot": bot, "message": "hello"}))
        .unwrap();
    let (url, authorization) = server_of(&user, opened);
    eventually("the bot's answer", || turns(&user, &bot) >= 1);
    let mcp = Mcp::initialize(&url, &authorization);
    let id = add(&mcp, "Fix the login");
    // In Ask, its launch is held for the user, who allows it.
    let held = mcp.call(
        "agent_launch",
        json!({"kind": "led", "task": id, "title": "Login", "brief": "Fix the login."}),
    );
    assert!(held.text.starts_with("Waiting for"), "{}", held.text);
    let pending = |user: &User| -> Vec<Value> {
        user.call("approval.list", json!({})).unwrap()["requests"]
            .as_array()
            .unwrap()
            .clone()
    };
    eventually("its launch held", || !pending(&user).is_empty());
    let number = pending(&user)[0]["number"].clone();
    user.call("approval.approve", json!({"number": number}))
        .unwrap();
    eventually("the session attached", || {
        task(&user, &bot, id)["sessions"]
            .as_array()
            .is_some_and(|all| !all.is_empty())
    });

    // Its `run` is held for the user: the task's line says it waits for them.
    eventually("its line saying it needs the user", || {
        task(&user, &bot, id)["sessions"][0]["needs_you"] == true
    });
}

// A task's tickets, pull requests and watches (#2126).

/// The bot's subscriptions, as the store keeps them.
fn watches_of(user: &User, bot: &str) -> Vec<flottille_core::subscription::Subscription> {
    store(user)
        .subscriptions()
        .unwrap()
        .into_iter()
        .filter(|subscription| subscription.agent == bot)
        .collect()
}

/// The bot's watch of the issue #5 and of the pull request #12 for its task `task`.
fn watch_both(mcp: &Mcp, task: u64) {
    let ticket = mcp.call(
        "tickets",
        json!({"action": "subscribe", "in_project": "app", "ticket": "#5", "task": task,
            "events": ["commented"]}),
    );
    assert!(!ticket.error, "{}", ticket.text);
    let pull = mcp.call(
        "forge",
        json!({"action": "subscribe", "project": "app", "repository": "api", "number": 12,
            "task": task, "events": ["checks"]}),
    );
    assert!(!pull.error, "{}", pull.text);
}

#[test]
fn a_task_with_two_tickets_and_two_watches() {
    let user = with_a_pull_request();
    let (bot, mcp) = bot(&user, "Ada");
    let id = add(&mcp, "Admin dashboards");
    for change in [
        json!({"ticket": "#5"}),
        json!({"ticket": "#6"}),
        json!({"pull": "#12"}),
        json!({"pull": "https://github.com/acme/api/pull/13"}),
    ] {
        let mut call = json!({"action": "update", "task": id});
        call.as_object_mut()
            .unwrap()
            .extend(change.as_object().unwrap().clone());
        let answer = mcp.call("bot_task", call);
        assert!(!answer.error, "{}", answer.text);
    }

    watch_both(&mcp, id);

    let shown = task(&user, &bot, id);
    assert_eq!(shown["tickets"], json!(["#5", "#6"]), "{shown}");
    assert_eq!(
        shown["pulls"],
        json!(["#12", "https://github.com/acme/api/pull/13"]),
        "{shown}"
    );
    let watches = shown["watches"].as_array().unwrap();
    assert_eq!(watches.len(), 2, "{shown}");
    let named: Vec<&str> = watches
        .iter()
        .map(|watch| watch["named"].as_str().unwrap())
        .collect();
    assert!(named.iter().any(|named| named.contains("#5")), "{named:?}");
    assert!(named.iter().any(|named| named.contains("#12")), "{named:?}");
    // Each says what it follows, which the window opens (#2124).
    let mut items: Vec<(&str, &str, &str)> = watches
        .iter()
        .map(|watch| {
            (
                watch["project"].as_str().unwrap(),
                watch["kind"].as_str().unwrap(),
                watch["key"].as_str().unwrap(),
            )
        })
        .collect();
    items.sort();
    assert_eq!(items, [("app", "pull", "#12"), ("app", "ticket", "#5")]);
    // Each is the bot's, labelled with its task.
    let kept = watches_of(&user, &bot);
    assert_eq!(kept.len(), 2);
    assert!(kept.iter().all(|watch| watch.seen["task"] == id));

    // remove takes one off, the others stay.
    let removed = mcp.call(
        "bot_task",
        json!({"action": "update", "task": id, "remove": "#6"}),
    );
    assert!(!removed.error, "{}", removed.text);
    assert_eq!(task(&user, &bot, id)["tickets"], json!(["#5"]));
}

#[test]
fn a_bot_s_subscription_without_a_task_is_refused() {
    let user = with_a_pull_request();
    let (bot, mcp) = bot(&user, "Ada");

    for (tool, call) in [
        (
            "tickets",
            json!({"action": "subscribe", "in_project": "app", "ticket": "#5"}),
        ),
        (
            "forge",
            json!({"action": "subscribe", "project": "app", "repository": "api", "number": 12}),
        ),
    ] {
        let answer = mcp.call(tool, call);
        assert!(answer.error, "{tool}: {}", answer.text);
        assert_eq!(
            answer.text, "refused: a watch of yours belongs to a task: name it, or create one",
            "{tool}"
        );
    }
    // A task done takes no watch either.
    let id = add(&mcp, "Admin dashboards");
    let done = mcp.call(
        "bot_task",
        json!({"action": "update", "task": id, "state": "done",
            "proof": "https://github.com/acme/api/pull/12"}),
    );
    assert!(!done.error, "{}", done.text);
    let answer = mcp.call(
        "tickets",
        json!({"action": "subscribe", "in_project": "app", "ticket": "#5", "task": id,
            "events": ["commented"]}),
    );
    assert!(answer.error, "{}", answer.text);
    assert!(answer.text.contains("reopen it"), "{}", answer.text);
    assert!(watches_of(&user, &bot).is_empty());
}

#[test]
fn ending_a_task_ends_its_watches() {
    let user = with_a_pull_request();
    // A second issue, #6, which the other task watches.
    let issue = |number: u64, title: &str| {
        json!({"number": number, "title": title, "state": "OPEN", "body": "What it is.",
            "url": format!("https://github.com/acme/api/issues/{number}"),
            "createdAt": "2026-10-01T10:00:00Z", "updatedAt": "2999-01-01T00:00:00Z",
            "comments": []})
    };
    user.gh_script(json!({
        "issues": {"acme/api": {"5": issue(5, "The login fails"), "6": issue(6, "The export")}},
        "pulls": {"acme/api": {"app/login": {
            "number": 12, "title": "Add the login page", "state": "OPEN", "isDraft": false,
            "headRefName": "app/login", "headRefOid": "aaaaaaa1", "baseRefName": "main",
            "url": "https://github.com/acme/api/pull/12", "statusCheckRollup": [],
            "comments": [], "reviews": [], "updatedAt": "2999-01-01T00:00:01Z"
        }}}
    }));
    let (bot, mcp) = bot(&user, "Ada");
    let id = add(&mcp, "Admin dashboards");
    let other = add(&mcp, "Export the reports");
    watch_both(&mcp, id);
    let kept = mcp.call(
        "tickets",
        json!({"action": "subscribe", "in_project": "app", "ticket": "#6", "task": other,
            "events": ["closed"]}),
    );
    assert!(!kept.error, "{}", kept.text);
    assert_eq!(watches_of(&user, &bot).len(), 3);

    let dropped = mcp.call(
        "bot_task",
        json!({"action": "update", "task": id, "state": "dropped",
            "reason": "the team took it"}),
    );
    assert!(!dropped.error, "{}", dropped.text);

    // Only the other task's watch is left.
    let left = watches_of(&user, &bot);
    assert_eq!(left.len(), 1, "{left:?}");
    assert_eq!(left[0].seen["task"], other);
    assert_eq!(task(&user, &bot, id)["watches"], json!([]));
}

#[test]
fn a_ticket_is_refused_in_a_second_open_task_with_the_first_named() {
    let user = user();
    let (bot, mcp) = bot(&user, "Ada");
    let first = add(&mcp, "Admin dashboards");
    let linked = mcp.call(
        "bot_task",
        json!({"action": "update", "task": first, "ticket": "ABC-12", "pull": "#7"}),
    );
    assert!(!linked.error, "{}", linked.text);

    let second = add(&mcp, "Export the reports");
    let refused = mcp.call(
        "bot_task",
        json!({"action": "update", "task": second, "ticket": "ABC-12"}),
    );
    assert!(refused.error, "{}", refused.text);
    assert_eq!(
        refused.text,
        "refused: ABC-12 is in \"Admin dashboards\": add to it"
    );
    // A pull request alike, and a new task that names it is not made.
    let refused = mcp.call(
        "bot_task",
        json!({"action": "add", "title": "Review the dashboards", "pull": "#7"}),
    );
    assert_eq!(
        refused.text,
        "refused: #7 is in \"Admin dashboards\": add to it"
    );
    assert_eq!(open(&user, &bot).len(), 2);
    assert_eq!(task(&user, &bot, second)["tickets"], json!([]));

    // Once the first is done, the ticket may go to another.
    let done = mcp.call(
        "bot_task",
        json!({"action": "update", "task": first, "state": "done",
            "proof": "https://forge.example/app/pull/7"}),
    );
    assert!(!done.error, "{}", done.text);
    let taken = mcp.call(
        "bot_task",
        json!({"action": "update", "task": second, "ticket": "ABC-12"}),
    );
    assert!(!taken.error, "{}", taken.text);
}

#[test]
fn the_role_s_fixed_part_says_to_reuse_a_subject_s_task_and_that_a_watch_belongs_to_one() {
    let user = user();
    let (bot, _) = bot(&user, "Ada");

    let record = store(&user).agent(&bot).unwrap().unwrap();
    let (fixed, _) = record.instructions.split_once(BOUNDARY).unwrap();
    assert!(fixed.contains("reuse its task"), "{fixed}");
    assert!(fixed.contains("each watch to a task"), "{fixed}");
}

// One pull request or ticket, whatever name the bot gives it (#2622).

const PAGE: &str = "https://github.com/acme/api/pull/12";

/// What a client shows of what the task holds: the words of each, and its page.
fn refs(user: &User, bot: &str, id: u64) -> Vec<(String, Option<String>)> {
    task(user, bot, id)["refs"]
        .as_array()
        .unwrap()
        .iter()
        .map(|one| {
            let said = one["said"].as_str().unwrap().to_owned();
            (said, one["url"].as_str().map(str::to_owned))
        })
        .collect()
}

fn read(said: &str, page: Option<&str>) -> (String, Option<String>) {
    (said.to_owned(), page.map(str::to_owned))
}

#[test]
fn a_task_s_pull_request_reads_as_its_number_whatever_was_given() {
    let user = with_a_pull_request();
    let (bot, mcp) = bot(&user, "Ada");
    let id = add(&mcp, "Add the login page");
    for given in [
        json!({"pull": PAGE}),
        json!({"pull": "#14", "ticket": "https://github.com/acme/api/issues/5"}),
        json!({"ticket": "https://acme.example.net/browse/ABC-12"}),
    ] {
        let answer = change(&mcp, id, given);
        assert!(!answer.error, "{}", answer.text);
    }
    let issue = "https://github.com/acme/api/issues/5";
    let ticket = "https://acme.example.net/browse/ABC-12";
    assert_eq!(
        refs(&user, &bot, id),
        [
            read("#5", Some(issue)),
            read("ABC-12", Some(ticket)),
            read("#12", Some(PAGE)),
            read("#14", None),
        ]
    );
    // What the bot gave stays as it gave it, for it and for a client of before.
    assert_eq!(task(&user, &bot, id)["pulls"], json!([PAGE, "#14"]));
    let ran = user.run(&["bot", "tasks", "Ada"]);
    let out = String::from_utf8_lossy(&ran.stdout).into_owned();
    assert!(
        out.contains("Add the login page (#5, ABC-12, #12, #14): To do"),
        "{out}"
    );

    // The project has a second repository: each is said with its own.
    let web = user.path("work/app/web");
    user.git_init(&web);
    std::fs::write(web.join("README.md"), "web\n").unwrap();
    user.git(&web, &["add", "."]);
    user.git(&web, &["commit", "--quiet", "-m", "start"]);
    let origin = "git@github.com:acme/web.git";
    user.git(&web, &["remote", "add", "origin", origin]);
    user.call(
        "project.add_repository",
        json!({"name": "app", "path": "web"}),
    )
    .unwrap();
    user.call(
        "project.set_settings",
        json!({"name": "app", "repositories": [
            {"path": "api", "forge": {"kind": "github", "repository": "acme/api"}},
            {"path": "web", "forge": {"kind": "github", "repository": "acme/web"}}]}),
    )
    .unwrap();
    let said: Vec<String> = refs(&user, &bot, id).into_iter().map(|r| r.0).collect();
    assert_eq!(said, ["api #5", "ABC-12", "api #12", "#14"]);
}

#[test]
fn the_address_and_the_number_of_a_pull_request_are_one() {
    let user = with_a_pull_request();
    let (bot, mcp) = bot(&user, "Ada");
    let first = add(&mcp, "Add the login page");
    // In one task: the number then the address is one, whose address is kept for the click.
    for pull in ["#12", PAGE, "12", "acme/api#12"] {
        let answer = change(&mcp, first, json!({"pull": pull}));
        assert!(!answer.error, "{}", answer.text);
    }
    assert_eq!(task(&user, &bot, first)["pulls"], json!([PAGE]));
    // In two: refused under either name, and the same number of another repository is another.
    let second = add(&mcp, "Review the login page");
    for pull in ["#12", "https://github.com/acme/api/pull/12/files"] {
        let refused = change(&mcp, second, json!({"pull": pull}));
        assert_eq!(
            refused.text,
            format!("refused: {pull} is in \"Add the login page\": add to it")
        );
    }
    let other = json!({"pull": "https://github.com/acme/other/pull/12"});
    let answer = change(&mcp, second, other);
    assert!(!answer.error, "{}", answer.text);
    // It is taken off by its number too.
    let answer = change(&mcp, first, json!({"remove": "#12"}));
    assert!(!answer.error, "{}", answer.text);
    assert_eq!(task(&user, &bot, first)["pulls"], json!([]));
}

#[test]
fn the_key_and_the_address_of_a_ticket_are_one() {
    let user = user();
    let (bot, mcp) = bot(&user, "Ada");
    let first = add(&mcp, "Admin dashboards");
    let page = "https://acme.example.net/browse/ABC-12";
    for ticket in ["ABC-12", page] {
        let answer = change(&mcp, first, json!({"ticket": ticket}));
        assert!(!answer.error, "{}", answer.text);
    }
    assert_eq!(refs(&user, &bot, first), [read("ABC-12", Some(page))]);
    let second = add(&mcp, "Export the reports");
    let refused = change(&mcp, second, json!({"ticket": "abc-12"}));
    assert_eq!(
        refused.text,
        "refused: abc-12 is in \"Admin dashboards\": add to it"
    );
}

#[test]
fn two_tasks_that_hold_one_since_before_keep_it() {
    let user = with_a_pull_request();
    let (bot, mcp) = bot(&user, "Ada");
    let first = add(&mcp, "Add the login page");
    let second = add(&mcp, "Review the login page");
    // As a version of before kept them, which told the two names apart.
    let kept = rusqlite::Connection::open(user.path("state/flottille/flottille.db")).unwrap();
    kept.busy_timeout(Duration::from_secs(5)).unwrap();
    for (id, pulls) in [(first, json!(["#12", PAGE])), (second, json!([PAGE]))] {
        let changed = kept
            .execute(
                "UPDATE bot_tasks SET pull = ?1 WHERE id = ?2",
                rusqlite::params![pulls.to_string(), id],
            )
            .unwrap();
        assert_eq!(changed, 1);
    }
    for id in [first, second] {
        assert_eq!(refs(&user, &bot, id), [read("#12", Some(PAGE))]);
        // Each goes on.
        let answer = change(&mcp, id, json!({"state": "in_progress"}));
        assert!(!answer.error, "{}", answer.text);
    }
    // The next one is refused.
    let refused = mcp.call(
        "bot_task",
        json!({"action": "add", "title": "Merge it", "pull": "#12"}),
    );
    assert!(
        refused.text.starts_with("refused: #12 is in "),
        "{}",
        refused.text
    );
}

// What a task is doing, said by the daemon in a sentence (#2678).

/// The forge now has the pull request #12 with `checks` (each its status, `COMPLETED` once ended)
/// and a review asked of `asked`: a round of the items reads it.
fn forge_has(user: &User, checks: &[&str], asked: Value) {
    static CHANGES: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let n = CHANGES.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    let rollup: Vec<Value> = checks
        .iter()
        .enumerate()
        .map(|(at, status)| {
            let conclusion = if *status == "COMPLETED" {
                "SUCCESS"
            } else {
                ""
            };
            json!({"__typename": "CheckRun", "name": format!("check {at}"), "status": status,
                "conclusion": conclusion,
                "detailsUrl": format!("https://github.com/acme/api/actions/runs/900/job/{at}")})
        })
        .collect();
    user.gh_script(json!({
        "issues": {"acme/api": {"5": {
            "number": 5, "title": "The login fails", "state": "OPEN", "body": "What it is.",
            "url": "https://github.com/acme/api/issues/5",
            "createdAt": "2026-10-01T10:00:00Z", "updatedAt": "2999-01-01T00:00:00Z",
            "comments": []
        }}},
        "pulls": {"acme/api": {"app/login": {
            "number": 12, "title": "Add the login page", "state": "OPEN", "isDraft": false,
            "headRefName": "app/login", "headRefOid": "aaaaaaa1", "baseRefName": "main",
            "url": "https://github.com/acme/api/pull/12", "statusCheckRollup": rollup,
            "reviewRequests": asked, "comments": [], "reviews": [],
            "updatedAt": format!("2999-02-01T{:02}:{:02}:00Z", n / 60 % 24, n % 60)
        }}}
    }));
    user.call("items.refresh", json!({"project": "app"}))
        .unwrap();
}

/// The bot watches the pull request #12 for its task `task`, for `events`.
fn watch_pull(mcp: &Mcp, task: u64, events: &[&str]) {
    let watch = mcp.call(
        "forge",
        json!({"action": "subscribe", "project": "app", "repository": "api", "number": 12,
            "task": task, "events": events}),
    );
    assert!(!watch.error, "{}", watch.text);
}

/// What the task is doing, once its code is `code`.
fn doing(user: &User, bot: &str, id: u64, code: &str) -> Value {
    eventually(&format!("the task said by {code}"), || {
        task(user, bot, id)["doing"]["code"] == code
    });
    task(user, bot, id)["doing"].clone()
}

const RUN: &str = "IN_PROGRESS";
const ENDED: &str = "COMPLETED";

#[test]
fn a_task_says_it_waits_for_the_user() {
    let user = user();
    let (bot, mcp) = bot(&user, "Ada");
    let id = moved_to(&mcp, "Pick the colours", "waiting_for_you");

    assert_eq!(
        task(&user, &bot, id)["doing"],
        json!({"code": "you", "says": "Waits for you"})
    );
}

#[test]
fn a_task_says_it_waits_for_someone_since_a_day() {
    let user = user();
    let (bot, mcp) = bot(&user, "Ada");
    let id = waiting(&mcp, "Ship the export", &["Maya"]);

    let said = task(&user, &bot, id);
    let doing = &said["doing"];
    assert_eq!(doing["code"], "someone", "{doing}");
    assert_eq!(doing["by"], json!(["Maya"]), "{doing}");
    assert_eq!(doing["why"], "review of #12", "{doing}");
    assert_eq!(doing["since"], said["waits_for"]["since"], "{doing}");
    assert!(
        doing["says"]
            .as_str()
            .unwrap()
            .starts_with("Waits for Maya · review of #12, since "),
        "{doing}"
    );
}

#[test]
fn a_task_says_it_waits_for_the_checks_3_of_4() {
    let user = with_a_pull_request();
    let (bot, mcp) = bot(&user, "Ada");
    let id = moved_to(&mcp, "Fix the login", "in_progress");
    watch_pull(&mcp, id, &["checks"]);

    forge_has(&user, &[ENDED, ENDED, ENDED, RUN], json!([]));

    assert_eq!(
        doing(&user, &bot, id, "checks"),
        json!({"code": "checks", "pull": "#12", "ended": 3, "of": 4,
            "says": "Waits for the checks, 3 of 4"})
    );
    // The command line says it in place of its state.
    let ran = user.run(&["bot", "tasks", "Ada"]);
    let out = String::from_utf8_lossy(&ran.stdout).into_owned();
    assert!(
        out.contains("Fix the login: Waits for the checks, 3 of 4"),
        "{out}"
    );
}

#[test]
fn a_task_says_it_waits_for_the_checks_of_its_session_s_pull_request() {
    let user = with_a_pull_request();
    let (bot, mcp) = bot(&user, "Ada");
    let id = add(&mcp, "Fix the login");
    let launched = mcp.call(
        "agent_launch",
        json!({"kind": "led", "task": id, "title": "Login", "brief": "Fix the login.",
            "workspace": "login"}),
    );
    assert!(!launched.error, "{}", launched.text);

    forge_has(&user, &[ENDED, RUN, RUN], json!([]));

    let said = doing(&user, &bot, id, "checks");
    assert_eq!(said["says"], "Waits for the checks, 1 of 3", "{said}");
}

#[test]
fn a_task_says_it_waits_for_a_review() {
    let user = with_a_pull_request();
    let (bot, mcp) = bot(&user, "Ada");
    let id = moved_to(&mcp, "Fix the login", "in_progress");
    watch_pull(&mcp, id, &["review"]);

    // Asked after the watch, which no event of the pull request says.
    let maya = json!([{"__typename": "User", "login": "maya", "name": "Maya"}]);
    forge_has(&user, &[ENDED], maya);

    let said = doing(&user, &bot, id, "review");
    assert_eq!(said["by"], json!(["Maya"]), "{said}");
    assert_eq!(said["pull"], "#12", "{said}");
    assert!(said["since"].as_u64().is_some(), "{said}");
    assert!(
        said["says"]
            .as_str()
            .unwrap()
            .starts_with("Waits for Maya · review of #12, since "),
        "{said}"
    );
}

#[test]
fn a_task_says_a_session_works_on_it() {
    let user = user();
    user.fake_script(json!({"turns": [
        {"when": "Fix the login.", "do": [{"hold": "release"}, {"say": "On it."}]},
        {"when": "hello", "do": [{"mcp": {"tool": "tell", "arguments": {"text": "Hello."}}}]}
    ]}));
    let (bot, mcp) = bot(&user, "Ada");
    let id = add(&mcp, "Fix the login");

    let (answer, session) = launch(&user, &mcp, "Login", "Fix the login.", Some(id));
    assert!(!answer.error, "{}", answer.text);

    assert_eq!(
        doing(&user, &bot, id, "session"),
        json!({"code": "session", "session": session.unwrap(), "says": "A session works on it"})
    );
    // At rest with nothing it waits for: nothing is sure any more.
    std::fs::write(user.path("fake/release"), "").unwrap();
    eventually("the task said by nothing", || {
        task(&user, &bot, id)["doing"].is_null()
    });
}

#[test]
fn a_task_says_nothing_when_nothing_is_sure() {
    let user = with_a_pull_request();
    let (bot, mcp) = bot(&user, "Ada");
    let to_do = add(&mcp, "Speed up the search");
    let id = moved_to(&mcp, "Fix the login", "in_progress");
    watch_pull(&mcp, id, &["checks", "review"]);
    forge_has(&user, &[ENDED, ENDED], json!([]));
    std::thread::sleep(Duration::from_millis(500));

    for id in [to_do, id] {
        let said = task(&user, &bot, id);
        assert_eq!(said.get("doing"), Some(&Value::Null), "{said}");
    }
}

#[test]
fn the_sentence_changes_when_its_cause_does_with_no_reload() {
    let user = with_a_pull_request();
    let (_bot, mcp) = bot(&user, "Ada");
    let id = moved_to(&mcp, "Fix the login", "in_progress");
    watch_pull(&mcp, id, &["checks"]);
    let watch = user.watch(&["--after", "0"]);
    watch.within(Duration::from_secs(1));
    let told = |events: Vec<Value>| -> Vec<Value> {
        events
            .into_iter()
            .filter(|event| event["name"] == "bot_task.changed")
            .map(|event| event["data"]["task"]["doing"]["says"].clone())
            .collect()
    };

    // Each change of its cause is told, once.
    forge_has(&user, &[ENDED, ENDED, RUN, RUN], json!([]));
    let said = told(watch.within(Duration::from_secs(3)));
    assert_eq!(said, [json!("Waits for the checks, 2 of 4")]);
    forge_has(&user, &[ENDED, ENDED, ENDED, RUN], json!([]));
    let said = told(watch.within(Duration::from_secs(3)));
    assert_eq!(said, [json!("Waits for the checks, 3 of 4")]);
    // What changes nothing of it is not: a round that finds the same.
    forge_has(&user, &[ENDED, ENDED, ENDED, RUN], json!([]));
    let said = told(watch.within(Duration::from_secs(3)));
    assert!(said.is_empty(), "{said:?}");
    forge_has(&user, &[ENDED; 4], json!([]));
    let said = told(watch.within(Duration::from_secs(3)));
    assert_eq!(said, [Value::Null]);
}
