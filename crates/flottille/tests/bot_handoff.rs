//! A stopped task's handoff (#2077; `docs/bots.md`, "Its tasks"): a session its bot stops before
//! the work of its task is done writes a short handoff with `report` in its last turn, kept on
//! the task; the
//! bot's next session for the task is a new one, given that handoff in its brief; what comes back
//! for the task's pull request while no session holds it reaches the bot about that task; a session
//! that cannot write it leaves none, and the task says so. Against the real daemon with the fake
//! ACP agent and the fake `gh`, throwaway projects and temporary XDG folders.

use crate::common;

use std::time::{Duration, Instant};

use common::User;
use common::mcp::{Mcp, server_of};
use flottille_core::store::Store;
use serde_json::{Value, json};

/// What the session writes when it is asked for its handoff.
const HANDOFF: &str = "Done: the form. Left: the error message. Branch app/login, pull request \
    #12 open, CI running. Trap: the fixture clock. Next: make the test pass.";

fn user_with(user: User, handoff: Value) -> User {
    user.fake_script(json!({"turns": [
        // The session is asked for its handoff by Flottille, as its bot stops it.
        {"when": "Write your handoff", "do": handoff},
        {"when": "Fix the login.", "do": [
            {"mcp": {"tool": "forge", "arguments": {"action": "subscribe", "events": ["checks"]}}},
            {"say": "Waiting on CI."}
        ]},
        {"when": "Take the login up again.", "do": [{"say": "Going on."}]},
        {"when": "Work long.", "do": [{"hang": true}]},
        {"when": "Report and stay.", "do": [
            {"mcp": {"tool": "report", "arguments": {"text": "The form is fixed."}}},
            {"hang": true}
        ]},
        {"when": "hello", "do": [{"mcp": {"tool": "tell", "arguments": {"text": "Hello."}}}]}
    ]}));
    fixture(&user);
    user
}

/// The steps of a session that reports `text` as its handoff.
fn reporting(text: &str) -> Value {
    json!([
        {"mcp": {"tool": "report", "arguments": {"text": text}}},
        {"say": "Handed off."}
    ])
}

fn plain() -> User {
    User::with_fake_agent()
        .with_fake_gh()
        .with_env("FLOTTILLE_TEST_CLOCK", "1")
}

/// A user whose sessions report `HANDOFF` when asked for it.
fn user() -> User {
    user_with(plain(), reporting(HANDOFF))
}

/// A project `app` of one repository, `api` on GitHub `acme/api`, declared, and its ready
/// workspace `login` on the branch `app/login`.
fn fixture(user: &User) {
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
        json!({"name": "app", "repositories": [
            {"path": "api", "forge": {"kind": "github", "repository": "acme/api"}}
        ]}),
    )
    .unwrap();
    script(user, pull());
}

fn check(name: &str, status: &str, conclusion: &str, job: u64) -> Value {
    json!({"__typename": "CheckRun", "name": name, "status": status, "conclusion": conclusion,
        "detailsUrl": format!("https://github.com/acme/api/actions/runs/900/job/{job}")})
}

/// The pull request #12 of `app/login`, its checks running.
fn pull() -> Value {
    json!({
        "number": 12,
        "title": "Add the login page",
        "state": "OPEN",
        "isDraft": false,
        "headRefOid": "aaaaaaa1",
        "baseRefName": "main",
        "url": "https://github.com/acme/api/pull/12",
        "statusCheckRollup": [
            check("build", "COMPLETED", "SUCCESS", 1),
            check("test", "IN_PROGRESS", "", 456)
        ],
        "comments": [],
        "reviews": []
    })
}

/// The fake `gh` answers `pull` for `app/login`, changed now.
fn script(user: &User, mut pull: Value) {
    static CHANGES: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let n = CHANGES.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    pull["updatedAt"] = format!("2999-01-01T{:02}:{:02}:00Z", n / 60 % 24, n % 60).into();
    let log = "test\tRun cargo test\t2026-01-01T00:00:00.1234567Z test login::form ... FAILED\n";
    user.gh_script(json!({
        "pulls": {"acme/api": {"app/login": pull}},
        "logs": {"acme/api": {"456": log}}
    }));
}

/// A round of the project's items, as the daemon makes every few minutes.
fn a_round(user: &User) {
    user.call("items.refresh", json!({"project": "app"}))
        .unwrap();
    std::thread::sleep(Duration::from_millis(300));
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

fn state(user: &User, agent: &str) -> String {
    user.call("agent.show", json!({"agent": agent})).unwrap()["agent"]["state"]
        .as_str()
        .unwrap()
        .to_owned()
}

/// The bot `Ada`, in Full, once it answered its first message.
fn bot(user: &User) -> (String, Mcp) {
    a_round(user);
    let made = user
        .call(
            "bot.create",
            json!({"name": "Ada", "look": {"colour": "#3b82f6"}, "mode": "full"}),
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

fn add(mcp: &Mcp, title: &str) -> u64 {
    let added = mcp.call("bot_task", json!({"action": "add", "title": title}));
    assert!(!added.error, "{}", added.text);
    added
        .text
        .strip_prefix("Task ")
        .and_then(|rest| rest.split_whitespace().next())
        .and_then(|id| id.parse().ok())
        .unwrap()
}

/// The session `title` the bot launches in `login` for `task`, once its first turn ended.
fn launch(user: &User, mcp: &Mcp, title: &str, brief: &str, task: u64) -> String {
    let answer = mcp.call(
        "agent_launch",
        json!({"kind": "led", "title": title, "brief": brief, "project": "app",
            "workspace": "login", "task": task}),
    );
    assert!(!answer.error, "{}", answer.text);
    let id = user.call("agent.list", json!({})).unwrap()["agents"]
        .as_array()
        .unwrap()
        .iter()
        .find(|agent| agent["title"] == title)
        .map(|agent| agent["id"].as_str().unwrap().to_owned())
        .unwrap();
    eventually("its first turn", || turns(user, &id) >= 1);
    id
}

fn task(user: &User, bot: &str, id: u64) -> Value {
    let listed = user.call("bot.tasks", json!({"bot": bot})).unwrap();
    listed["open"]
        .as_array()
        .unwrap()
        .iter()
        .chain(listed["history"].as_array().unwrap())
        .find(|task| task["id"] == id)
        .cloned()
        .unwrap_or_else(|| panic!("no task {id} in {listed}"))
}

/// The texts of the prompts the session `native` was sent, oldest first.
fn prompts_of(user: &User, native: &str) -> Vec<String> {
    user.received_requests("session/prompt")
        .iter()
        .filter(|p| p["params"]["sessionId"] == native)
        .map(|p| {
            p["params"]["prompt"]
                .as_array()
                .unwrap()
                .iter()
                .filter_map(|block| block["text"].as_str())
                .collect()
        })
        .collect()
}

fn native(user: &User, agent: &str) -> String {
    store(user)
        .agent(agent)
        .unwrap()
        .unwrap()
        .native_id
        .unwrap()
}

/// The bot stops the session it leads for its task, and its handoff is written: the stop's answer.
fn stopped(user: &User, mcp: &Mcp, session: &str) -> String {
    let stop = mcp.call("agent_stop", json!({"agent_id": session}));
    assert!(!stop.error, "{}", stop.text);
    eventually("the session's end", || state(user, session) == "ended");
    stop.text
}

#[test]
fn a_stopped_led_session_writes_a_handoff_kept_on_its_task() {
    let user = user();
    let (bot, mcp) = bot(&user);
    let id = add(&mcp, "Fix the login");
    let session = launch(&user, &mcp, "Login", "Fix the login.", id);

    let answer = stopped(&user, &mcp, &session);

    assert!(answer.contains("handoff"), "{answer}");
    let asked = prompts_of(&user, &native(&user, &session));
    let last = asked.last().unwrap();
    assert!(last.contains("Write your handoff"), "{asked:?}");
    assert!(last.contains("2,000 characters"), "{last}");
    let kept = task(&user, &bot, id);
    assert_eq!(kept["handoff"]["state"], "written", "{kept}");
    assert_eq!(kept["handoff"]["text"], HANDOFF, "{kept}");
    assert_eq!(kept["handoff"]["session"], session.as_str(), "{kept}");
    assert_eq!(kept["handoff"]["title"], "Login", "{kept}");
    // The task is the bot's to move: a stop leaves it open.
    assert_eq!(kept["state"], "to_do", "{kept}");
    let ended = user.call("agent.show", json!({"agent": session})).unwrap();
    assert_eq!(
        ended["agent"]["state_reason"], "ended by the bot Ada, its handoff kept on its task",
        "{ended}"
    );
}

#[test]
fn a_report_of_the_turn_its_bot_stops_the_session_in_reaches_the_bot() {
    let user = user();
    let (bot, mcp) = bot(&user);
    let id = add(&mcp, "Fix the login");
    let answer = mcp.call(
        "agent_launch",
        json!({"kind": "led", "title": "Login", "brief": "Report and stay.", "project": "app",
            "workspace": "login", "task": id}),
    );
    assert!(!answer.error, "{}", answer.text);
    let session = user.call("agent.list", json!({})).unwrap()["agents"]
        .as_array()
        .unwrap()
        .iter()
        .find(|agent| agent["title"] == "Login")
        .map(|agent| agent["id"].as_str().unwrap().to_owned())
        .unwrap();
    eventually("its report", || {
        !store(&user)
            .last_agent_events(&session, "agent.reported", 1)
            .unwrap()
            .is_empty()
    });

    stopped(&user, &mcp, &session);

    let told = || -> Vec<String> {
        store(&user)
            .last_deliveries(&bot, 64)
            .unwrap()
            .into_iter()
            .filter(|delivery| delivery.kind == "session-turn-ended")
            .map(|delivery| delivery.body)
            .collect()
    };
    eventually("the bot told of the end", || !told().is_empty());
    let told = told();
    assert!(
        told.iter()
            .any(|told| told.contains("Its report:\n\nThe form is fixed.")),
        "{told:?}"
    );
    assert_eq!(task(&user, &bot, id)["handoff"]["text"], HANDOFF);
}

#[test]
fn the_next_session_for_the_task_gets_the_handoff_in_its_brief_and_is_a_new_session() {
    let user = user();
    let (bot, mcp) = bot(&user);
    let id = add(&mcp, "Fix the login");
    let first = launch(&user, &mcp, "Login", "Fix the login.", id);
    stopped(&user, &mcp, &first);
    let loaded = user.received_requests("session/load").len()
        + user.received_requests("session/resume").len();

    let second = launch(&user, &mcp, "Login again", "Take the login up again.", id);

    assert_ne!(second, first);
    assert_ne!(native(&user, &second), native(&user, &first));
    let brief = &prompts_of(&user, &native(&user, &second))[0];
    assert!(brief.contains("Take the login up again."), "{brief}");
    assert!(brief.contains("<handoff"), "{brief}");
    assert!(brief.contains(HANDOFF), "{brief}");
    assert!(brief.contains("Login"), "{brief}");
    // The old session is neither loaded nor resumed: it stays ended.
    assert_eq!(
        user.received_requests("session/load").len()
            + user.received_requests("session/resume").len(),
        loaded
    );
    assert_eq!(state(&user, &first), "ended");
    // The handoff stays on the task, shown on its card.
    let kept = task(&user, &bot, id);
    assert_eq!(kept["handoff"]["text"], HANDOFF, "{kept}");
    assert_eq!(kept["sessions"].as_array().unwrap().len(), 2, "{kept}");
}

#[test]
fn a_ci_ending_on_a_stopped_task_s_pull_request_reaches_the_bot_about_that_task() {
    let user = user();
    let (bot, mcp) = bot(&user);
    let id = add(&mcp, "Fix the login");
    let session = launch(&user, &mcp, "Login", "Fix the login.", id);
    stopped(&user, &mcp, &session);
    let bot_native = native(&user, &bot);
    let before = prompts_of(&user, &bot_native).len();

    let mut ended = pull();
    ended["statusCheckRollup"][1] = check("test", "COMPLETED", "FAILURE", 456);
    script(&user, ended);
    a_round(&user);

    eventually("the bot's delivery", || {
        prompts_of(&user, &bot_native)[before..]
            .iter()
            .any(|p| p.contains("[flottille:subscription]"))
    });
    let delivered: Vec<String> = prompts_of(&user, &bot_native)[before..]
        .iter()
        .filter(|p| p.contains("[flottille:subscription]"))
        .cloned()
        .collect();
    assert_eq!(delivered.len(), 1, "{delivered:?}");
    let about = format!("task {id} \"Fix the login\"");
    for part in [
        about.as_str(),
        "pull request #12",
        "checks ended: 1 passed, 1 failed",
    ] {
        assert!(delivered[0].contains(part), "{part} in {}", delivered[0]);
    }
}

#[test]
fn a_session_killed_without_a_handoff_leaves_the_task_saying_so() {
    let user = user_with(
        User::with_fake_agent()
            .with_fake_gh()
            .with_env("FLOTTILLE_TEST_CLOCK", "1"),
        json!([{"die": 3}]),
    );
    let (bot, mcp) = bot(&user);
    let id = add(&mcp, "Fix the login");
    let first = launch(&user, &mcp, "Login", "Fix the login.", id);

    let stop = mcp.call("agent_stop", json!({"agent_id": first}));
    assert!(!stop.error, "{}", stop.text);
    eventually("no handoff", || {
        task(&user, &bot, id)["handoff"]["state"] == "none"
    });

    let kept = task(&user, &bot, id);
    assert!(kept["handoff"]["text"].is_null(), "{kept}");
    assert!(
        kept["handoff"]["why"]
            .as_str()
            .is_some_and(|why| !why.is_empty()),
        "{kept}"
    );
    eventually("the session's end", || {
        matches!(state(&user, &first).as_str(), "ended" | "failed")
    });
    // The next session starts from the ticket and the branch, told that none was left.
    let second = launch(&user, &mcp, "Login again", "Take the login up again.", id);
    let brief = &prompts_of(&user, &native(&user, &second))[0];
    assert!(!brief.contains("<handoff"), "{brief}");
    assert!(brief.contains("left no handoff"), "{brief}");
}

#[test]
fn a_handoff_not_written_within_its_time_is_none_and_the_session_ends() {
    let user = user_with(
        User::with_fake_agent()
            .with_fake_gh()
            .with_env("FLOTTILLE_TEST_CLOCK", "1")
            .with_env("FLOTTILLE_HANDOFF_TIMEOUT_MS", "500"),
        json!([{"hang": true}]),
    );
    let (bot, mcp) = bot(&user);
    let id = add(&mcp, "Fix the login");
    let session = launch(&user, &mcp, "Login", "Fix the login.", id);

    stopped(&user, &mcp, &session);

    let kept = task(&user, &bot, id);
    assert_eq!(kept["handoff"]["state"], "none", "{kept}");
    assert!(
        kept["handoff"]["why"]
            .as_str()
            .is_some_and(|why| why.contains("time")),
        "{kept}"
    );
}

#[test]
fn a_session_whose_task_is_done_ends_at_once_with_no_handoff() {
    let user = user();
    let (bot, mcp) = bot(&user);
    let id = add(&mcp, "Fix the login");
    let session = launch(&user, &mcp, "Login", "Fix the login.", id);
    let done = mcp.call(
        "bot_task",
        json!({"action": "update", "task": id, "state": "done",
            "proof": "https://github.com/acme/api/pull/12"}),
    );
    assert!(!done.error, "{}", done.text);

    stopped(&user, &mcp, &session);

    let asked = prompts_of(&user, &native(&user, &session));
    assert!(
        !asked.iter().any(|p| p.contains("Write your handoff")),
        "{asked:?}"
    );
    assert!(task(&user, &bot, id)["handoff"].is_null());
}

#[test]
fn a_handoff_over_2000_characters_is_cut_to_its_bound() {
    let long = "The form is done and the error message is left. ".repeat(60);
    assert!(long.chars().count() > 2_000);
    let user = user_with(plain(), reporting(&long));
    let (bot, mcp) = bot(&user);
    let id = add(&mcp, "Fix the login");
    let session = launch(&user, &mcp, "Login", "Fix the login.", id);

    stopped(&user, &mcp, &session);

    let kept = task(&user, &bot, id);
    let text = kept["handoff"]["text"].as_str().unwrap();
    assert!(text.chars().count() <= 2_000, "{}", text.chars().count());
    assert!(long.starts_with(&text[..1_000]), "{text}");
    assert!(text.contains("chars›"), "the cut is said: {text}");
}

#[test]
fn a_turn_under_way_is_cut_for_the_handoff() {
    let user = user();
    let (bot, mcp) = bot(&user);
    let id = add(&mcp, "Fix the login");
    let answer = mcp.call(
        "agent_launch",
        json!({"kind": "led", "title": "Login", "brief": "Work long.", "project": "app",
            "workspace": "login", "task": id}),
    );
    assert!(!answer.error, "{}", answer.text);
    let session = user.call("agent.list", json!({})).unwrap()["agents"]
        .as_array()
        .unwrap()
        .iter()
        .find(|agent| agent["title"] == "Login")
        .map(|agent| agent["id"].as_str().unwrap().to_owned())
        .unwrap();
    eventually("its turn under way", || state(&user, &session) == "working");

    stopped(&user, &mcp, &session);

    let cut = store(&user)
        .last_agent_events(&session, "agent.turn_ended", 10)
        .unwrap();
    assert!(
        cut.iter()
            .any(|event| event.data["stop_reason"] == "cancelled"),
        "{cut:?}"
    );
    assert_eq!(task(&user, &bot, id)["handoff"]["text"], HANDOFF);
}

#[test]
fn a_session_serving_two_tasks_labels_what_it_waited_for_with_each() {
    let user = user();
    let (_, mcp) = bot(&user);
    let id = add(&mcp, "Fix the login");
    let other = add(&mcp, "Cover the logout");
    let session = launch(&user, &mcp, "Login", "Fix the login.", id);
    let attached = mcp.call(
        "bot_task",
        json!({"action": "attach", "task": other, "sessions": [session]}),
    );
    assert!(!attached.error, "{}", attached.text);
    stopped(&user, &mcp, &session);
    let handed = store(&user).subscriptions().unwrap();
    let checks = handed
        .iter()
        .find(|s| s.source == "forge")
        .unwrap_or_else(|| panic!("the checks handed to the bot: {handed:?}"));
    let labelled: Vec<u64> = checks.target["tasks"]
        .as_array()
        .unwrap()
        .iter()
        .map(|task| task["id"].as_u64().unwrap())
        .collect();
    assert_eq!(labelled, vec![id, other]);
}

/// The task `id` as the store holds it, read once the daemon stopped.
fn stored_task(user: &User, id: u64) -> flottille_core::bot::BotTask {
    store(user).bot_task(id).unwrap().unwrap()
}

#[test]
fn a_daemon_stop_lets_a_session_write_its_handoff_before_it_goes() {
    let user = user_with(
        plain(),
        json!([
            {"wait": 1500},
            {"mcp": {"tool": "report", "arguments": {"text": HANDOFF}}},
            {"say": "Handed off."}
        ]),
    );
    let (_, mcp) = bot(&user);
    let id = add(&mcp, "Fix the login");
    let session = launch(&user, &mcp, "Login", "Fix the login.", id);
    let stop = mcp.call("agent_stop", json!({"agent_id": session}));
    assert!(!stop.error, "{}", stop.text);

    assert!(user.run(&["daemon", "stop"]).status.success());

    let handoff = stored_task(&user, id).handoff.expect("a handoff");
    assert_eq!(handoff.text.as_deref(), Some(HANDOFF), "{handoff:?}");
}

#[test]
fn a_daemon_stop_past_its_cap_leaves_no_handoff_and_says_why() {
    let user = user_with(
        plain().with_env("FLOTTILLE_STOP_COMPACTION_MS", "1000"),
        json!([{"hang": true}]),
    );
    let (_, mcp) = bot(&user);
    let id = add(&mcp, "Fix the login");
    let session = launch(&user, &mcp, "Login", "Fix the login.", id);
    let stop = mcp.call("agent_stop", json!({"agent_id": session}));
    assert!(!stop.error, "{}", stop.text);

    assert!(user.run(&["daemon", "stop"]).status.success());

    let handoff = stored_task(&user, id).handoff.expect("a handoff");
    assert_eq!(
        handoff.state,
        flottille_core::bot::HandoffState::None,
        "{handoff:?}"
    );
    assert!(
        handoff
            .why
            .as_deref()
            .is_some_and(|why| why.contains("daemon stopped")),
        "{handoff:?}"
    );
}

/// The daemon killed and started again, as a crash and the next command do.
fn restart(user: &User) {
    let daemon = user.status()["pid"].as_u64().unwrap();
    // SAFETY: kill has no memory precondition.
    unsafe { libc::kill(daemon as i32, libc::SIGKILL) };
    eventually("the daemon's death", || {
        !std::path::Path::new(&format!("/proc/{daemon}")).exists()
    });
    user.status();
}

/// A session asked for its handoff plays `cut` until the daemon is killed, once the handoff on its
/// task is `at`, then `taken_up` in the turn that takes the cut one up: the session ends with that
/// turn, its handoff kept on its task.
fn ends_once_taken_up(cut: Value, at: &str, taken_up: Value) {
    let user = user_with(plain(), json!([]));
    user.fake_script(json!({"turns": [
        {"when": "Write your handoff", "times": 1, "do": cut},
        {"when": "your last turn was cut", "do": taken_up},
        {"when": "Fix the login.", "do": [{"say": "Waiting on CI."}]},
        {"when": "hello", "do": [{"mcp": {"tool": "tell", "arguments": {"text": "Hello."}}}]}
    ]}));
    let (bot, mcp) = bot(&user);
    let id = add(&mcp, "Fix the login");
    let session = launch(&user, &mcp, "Login", "Fix the login.", id);
    let stop = mcp.call("agent_stop", json!({"agent_id": session}));
    assert!(!stop.error, "{}", stop.text);
    let native = native(&user, &session);
    eventually("the turn of its handoff", || {
        prompts_of(&user, &native)
            .iter()
            .any(|prompt| prompt.contains("Write your handoff"))
            && task(&user, &bot, id)["handoff"]["state"] == at
    });

    restart(&user);

    eventually("the session's end", || state(&user, &session) == "ended");
    let last = prompts_of(&user, &native).pop().unwrap();
    assert!(last.contains("your last turn was cut"), "{last}");
    let kept = task(&user, &bot, id);
    assert_eq!(kept["handoff"]["state"], "written", "{kept}");
    assert_eq!(kept["handoff"]["text"], HANDOFF, "{kept}");
    let ended = user.call("agent.show", json!({"agent": session})).unwrap();
    assert_eq!(
        ended["agent"]["state_reason"], "ended by the bot Ada, its handoff kept on its task",
        "{ended}"
    );
}

#[test]
fn a_session_whose_handoff_turn_a_restart_cut_ends_once_it_wrote_it() {
    ends_once_taken_up(json!([{"hold": "never"}]), "asked", reporting(HANDOFF));
}

#[test]
fn a_session_that_wrote_its_handoff_before_a_restart_cut_its_turn_ends_with_the_next() {
    ends_once_taken_up(
        json!([
            {"mcp": {"tool": "report", "arguments": {"text": HANDOFF}}},
            {"hold": "never"}
        ]),
        "written",
        json!([{"say": "Done."}]),
    );
}

const SECRET: &str = "hunter2-hunter2";
const SAID: &str = "Done: the form, signed with hunter2-hunter2.";
const SHOWN: &str = "Done: the form, signed with [masked].";

/// The workspace `login` holds [`SECRET`] in its `.env`: its folder.
fn with_a_secret(user: &User) -> std::path::PathBuf {
    let shown = user.call("workspace.show", json!({"project": "app", "name": "login"}));
    let folder = std::path::PathBuf::from(shown.unwrap()["folder"].as_str().unwrap());
    readable(&folder);
    folder
}

/// The read of the secrets of `folder` fails: its `.env` is a link to itself, until [`readable`].
fn unreadable(folder: &std::path::Path) {
    std::fs::remove_file(folder.join(".env")).unwrap();
    std::os::unix::fs::symlink(".env", folder.join(".env")).unwrap();
}

fn readable(folder: &std::path::Path) {
    // In one step: never seen missing.
    let written = folder.join("written");
    std::fs::write(&written, format!("WHERE={SECRET}\n")).unwrap();
    std::fs::rename(written, folder.join(".env")).unwrap();
}

/// Nothing an agent was given, nor what is kept of the task, holds the secret.
fn nothing_in_clear(user: &User, bot: &str, task_id: u64) {
    for request in user.received_requests("session/prompt") {
        assert!(!request["params"]["prompt"].to_string().contains(SECRET));
    }
    assert!(!task(user, bot, task_id).to_string().contains(SECRET));
}

/// A user whose place is asked again often, whose sessions hand off with `handoff`.
fn often(handoff: Value) -> User {
    user_with(plain().with_env("FLOTTILLE_TEST_AGAIN_MS", "300"), handoff)
}

#[test]
fn a_handoff_shows_no_secret_of_its_session_s_place_to_the_next_one() {
    // Reported, or its last message.
    for handoff in [reporting(SAID), json!([{"say": SAID}])] {
        let user = often(handoff);
        with_a_secret(&user);
        let (bot, mcp) = bot(&user);
        let id = add(&mcp, "Fix the login");
        let first = launch(&user, &mcp, "Login", "Fix the login.", id);

        stopped(&user, &mcp, &first);

        assert_eq!(task(&user, &bot, id)["handoff"]["text"], SHOWN);
        let second = launch(&user, &mcp, "Login again", "Take the login up again.", id);
        let brief = &prompts_of(&user, &native(&user, &second))[0];
        assert!(brief.contains(SHOWN), "{brief}");
        nothing_in_clear(&user, &bot, id);
    }
}

#[test]
fn a_handoff_written_in_a_silent_place_waits_and_reaches_the_session_that_started_without_it() {
    for handoff in [reporting(SAID), json!([{"say": SAID}])] {
        let user = often(handoff);
        let folder = with_a_secret(&user);
        let (bot, mcp) = bot(&user);
        let id = add(&mcp, "Fix the login");
        let first = launch(&user, &mcp, "Login", "Fix the login.", id);
        unreadable(&folder);

        stopped(&user, &mcp, &first);

        let kept = task(&user, &bot, id);
        assert_eq!(kept["handoff"]["state"], "written", "{kept}");
        let text = kept["handoff"]["text"].as_str().unwrap();
        assert!(text.contains("cannot be shown yet"), "{text}");
        assert!(text.contains("its words are lost"), "{text}");
        // The next session starts without waiting for them.
        let second = launch(&user, &mcp, "Login again", "Take the login up again.", id);
        let prompts = || prompts_of(&user, &native(&user, &second));
        assert!(prompts()[0].contains("cannot be shown yet"));
        assert!(!prompts()[0].contains("Done: the form"));
        nothing_in_clear(&user, &bot, id);

        readable(&folder);

        eventually("its words given to the session", || {
            prompts().iter().any(|prompt| prompt.contains(SHOWN))
        });
        assert_eq!(task(&user, &bot, id)["handoff"]["text"], SHOWN);
        nothing_in_clear(&user, &bot, id);
    }
}

#[test]
fn a_handoff_whose_words_come_after_the_next_session_ended_is_kept_for_the_one_after() {
    let user = often(reporting(SAID));
    let folder = with_a_secret(&user);
    let (bot, mcp) = bot(&user);
    let id = add(&mcp, "Fix the login");
    let first = launch(&user, &mcp, "Login", "Fix the login.", id);
    unreadable(&folder);
    stopped(&user, &mcp, &first);
    let second = launch(&user, &mcp, "Login again", "Take the login up again.", id);
    user.call("agent.stop", json!({"agent": second})).unwrap();

    readable(&folder);

    eventually("its words kept", || {
        task(&user, &bot, id)["handoff"]["text"] == SHOWN
    });
    let third = launch(&user, &mcp, "Login at last", "Take the login up again.", id);
    let brief = &prompts_of(&user, &native(&user, &third))[0];
    assert!(brief.contains(SHOWN), "{brief}");
    nothing_in_clear(&user, &bot, id);
}

#[test]
fn a_handoff_whose_words_come_after_another_one_goes_to_the_bot() {
    let user = often(reporting(SAID));
    user.fake_script(json!({"turns": [
        {"when": "Write your handoff", "times": 1, "do": reporting(SAID)},
        {"when": "Write your handoff", "do": reporting("")},
        {"when": "hello", "do": [{"mcp": {"tool": "tell", "arguments": {"text": "Hello."}}}]}
    ]}));
    let folder = with_a_secret(&user);
    let (bot, mcp) = bot(&user);
    let id = add(&mcp, "Fix the login");
    let first = launch(&user, &mcp, "Login", "Fix the login.", id);
    unreadable(&folder);
    stopped(&user, &mcp, &first);
    let second = launch(&user, &mcp, "Login again", "Take the login up again.", id);
    stopped(&user, &mcp, &second);
    let kept = task(&user, &bot, id)["handoff"].clone();
    assert_eq!(kept["session"], second.as_str(), "{kept}");

    readable(&folder);

    eventually("the bot told its words", || {
        prompts_of(&user, &native(&user, &bot))
            .iter()
            .any(|prompt| prompt.contains(SHOWN))
    });
    assert_eq!(task(&user, &bot, id)["handoff"]["session"], second.as_str());
    nothing_in_clear(&user, &bot, id);
}

#[test]
fn a_handoff_whose_place_never_answers_is_said_lost() {
    let user = user_with(
        plain()
            .with_env("FLOTTILLE_TEST_AGAIN_MS", "300")
            .with_env("FLOTTILLE_TEST_WORDS_MS", "1500"),
        reporting(SAID),
    );
    let folder = with_a_secret(&user);
    let (bot, mcp) = bot(&user);
    let id = add(&mcp, "Fix the login");
    let first = launch(&user, &mcp, "Login", "Fix the login.", id);
    unreadable(&folder);

    stopped(&user, &mcp, &first);

    eventually("its words said lost", || {
        task(&user, &bot, id)["handoff"]["state"] == "none"
    });
    let kept = task(&user, &bot, id);
    let why = kept["handoff"]["why"].as_str().unwrap();
    assert!(why.contains("its words are lost"), "{why}");
    nothing_in_clear(&user, &bot, id);
}

#[test]
fn the_words_of_a_handoff_are_not_given_to_a_session_that_writes_its_own() {
    let user = often(json!([]));
    user.fake_script(json!({"turns": [
        {"when": "Write your handoff", "times": 1, "do": reporting(SAID)},
        {"when": "Write your handoff", "do": [
            {"hold": "release"},
            {"mcp": {"tool": "report", "arguments": {"text": HANDOFF}}}
        ]},
        {"when": "hello", "do": [{"mcp": {"tool": "tell", "arguments": {"text": "Hello."}}}]}
    ]}));
    let folder = with_a_secret(&user);
    let (bot, mcp) = bot(&user);
    let id = add(&mcp, "Fix the login");
    let first = launch(&user, &mcp, "Login", "Fix the login.", id);
    unreadable(&folder);
    stopped(&user, &mcp, &first);
    let second = launch(&user, &mcp, "Login again", "Take the login up again.", id);
    let stop = mcp.call("agent_stop", json!({"agent_id": second}));
    assert!(!stop.error, "{}", stop.text);
    let prompts = |agent: &str| prompts_of(&user, &native(&user, agent));
    eventually("the turn of its handoff", || {
        let prompts = prompts(&second);
        prompts.last().unwrap().contains("Write your handoff")
    });

    readable(&folder);

    eventually("the bot told the words", || {
        prompts(&bot).iter().any(|prompt| prompt.contains(SHOWN))
    });
    let given = store(&user).last_deliveries(&second, 64).unwrap();
    assert!(!given.iter().any(|given| given.kind == "handoff-words"));
    std::fs::write(user.path("fake/release"), "").unwrap();
    eventually("the second session's end", || {
        state(&user, &second) == "ended"
    });
    let kept = task(&user, &bot, id);
    assert_eq!(kept["handoff"]["text"], HANDOFF, "{kept}");
    nothing_in_clear(&user, &bot, id);
}

#[test]
fn a_handoff_whose_words_a_stop_of_flottille_lost_is_said_lost_as_it_starts() {
    let user = often(reporting(SAID));
    let folder = with_a_secret(&user);
    let (bot, mcp) = bot(&user);
    let id = add(&mcp, "Fix the login");
    let first = launch(&user, &mcp, "Login", "Fix the login.", id);
    unreadable(&folder);
    stopped(&user, &mcp, &first);
    let second = launch(&user, &mcp, "Login again", "Take the login up again.", id);

    restart(&user);

    eventually("its words said lost", || {
        task(&user, &bot, id)["handoff"]["state"] == "none"
    });
    let kept = task(&user, &bot, id);
    let why = kept["handoff"]["why"].as_str().unwrap();
    assert!(why.contains("Flottille stopped before"), "{why}");
    eventually("the session started since told", || {
        prompts_of(&user, &native(&user, &second))
            .iter()
            .any(|prompt| prompt.contains("does not come: Flottille stopped before"))
    });
    nothing_in_clear(&user, &bot, id);
}

#[test]
fn a_refused_launch_then_another_one_gives_the_words_of_a_handoff_once() {
    let user = often(reporting(SAID));
    let folder = with_a_secret(&user);
    let (bot, mcp) = bot(&user);
    let id = add(&mcp, "Fix the login");
    let first = launch(&user, &mcp, "Login", "Fix the login.", id);
    unreadable(&folder);
    stopped(&user, &mcp, &first);
    let refused = mcp.call(
        "agent_launch",
        json!({"kind": "led", "title": "Login again", "brief": "Take it up.", "project": "app",
            "workspace": "nowhere", "task": id}),
    );
    assert!(refused.error, "{}", refused.text);
    readable(&folder);
    eventually("its words kept", || {
        task(&user, &bot, id)["handoff"]["text"] == SHOWN
    });

    let second = launch(&user, &mcp, "Login again", "Take the login up again.", id);

    std::thread::sleep(Duration::from_millis(500));
    let prompts = prompts_of(&user, &native(&user, &second));
    let given: usize = prompts.iter().map(|p| p.matches(SHOWN).count()).sum();
    assert_eq!(given, 1, "{prompts:?}");
    let told = store(&user).last_deliveries(&second, 64).unwrap();
    assert!(!told.iter().any(|told| told.kind == "handoff-words"));
}
