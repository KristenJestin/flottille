//! A session changes its account, or its provider, in place (#2573, `docs/design.md` §5.9,
//! `docs/agents.md`, "A change of account"): at once at its usage limit, with what waited, else with
//! its next turn. It stays the same session: its runs, its helpers, its pilot, its requests and its
//! questions are its own still, and nothing is done twice. The agents are fake ACP agents, the
//! accounts temporary folders: no sign-in is ever read.

use crate::common;

use std::path::PathBuf;
use std::time::{Duration, Instant};

use common::User;
use common::mcp::{Mcp, server_of};
use serde_json::{Value, json};

const PNG: &str = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==";
const DAY: u64 = 24 * 60 * 60_000;
const SUMMARY: &str = "## Goal\nShip the export.";

/// The step in which the provider reports a spent limit.
fn limit() -> Value {
    json!({"update": {"sessionUpdate": "session_info_update", "_meta": {"jetbrains": {"air":
        {"sessionFailure": {"severity": "error", "category": "limit",
            "message": "You've hit your weekly limit · resets soon"}}}}}})
}

/// What a session refused at its limit is given again there: it answers. Another turn that ships the
/// export is refused.
fn script(turns: Value) -> Value {
    let mut turns = turns.as_array().unwrap().clone();
    let known = json!([
        {"when": "<cut_message", "do": [{"say": "I go on."}]},
        {"when": "ship the export", "do": [limit()]},
        {"when": "think long", "do": [{"hold": "release"}]},
    ]);
    turns.extend(known.as_array().unwrap().clone());
    json!({"images": true, "turns": turns})
}

fn user() -> User {
    user_with(json!([]))
}

/// The same, whose agents play `turns` first.
fn user_with(turns: Value) -> User {
    let user = User::with_fake_agent().with_env("FLOTTILLE_TEST_CLOCK", "1");
    user.fake_script(script(turns));
    signed_in(&user);
    user
}

/// The first account's sign-in.
fn signed_in(user: &User) {
    let claude = user.path("home/.claude");
    std::fs::create_dir_all(&claude).unwrap();
    std::fs::write(claude.join(".credentials.json"), "not even JSON").unwrap();
}

fn eventually(what: &str, check: impl Fn() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(20);
    while !check() {
        assert!(Instant::now() < deadline, "{what} never happened");
        std::thread::sleep(Duration::from_millis(25));
    }
}

/// Another Claude account of the user's, signed in: its folder.
fn account(user: &User, name: &str) -> String {
    let folder = user.path(&format!("claude-{name}"));
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join(".credentials.json"), "not even JSON").unwrap();
    user.call(
        "provider.add_account",
        json!({"provider": "claude", "name": name, "folder": folder}),
    )
    .unwrap();
    folder.to_str().unwrap().to_owned()
}

/// The project `app` over a throwaway repository, its folder.
fn app(user: &User) -> PathBuf {
    let folder = user.path("work/app");
    if folder.exists() {
        return folder;
    }
    user.git_init(&folder);
    std::fs::write(folder.join("README.md"), "app\n").unwrap();
    user.git(&folder, &["add", "README.md"]);
    user.git(&folder, &["commit", "--quiet", "-m", "start"]);
    user.call("project.add", json!({"folder": folder, "name": "app"}))
        .unwrap();
    folder
}

/// A session of `app` in Full, idle after `message`: its id and its tools.
fn session(user: &User, message: &str) -> (String, Mcp) {
    app(user);
    let opened = user.received_requests("session/new").len();
    let asked = json!({"project": "app", "message": message, "gate_mode": "full"});
    let started = user.call("agent.start", asked).unwrap();
    let id = started["agent"]["id"].as_str().unwrap().to_owned();
    let (url, authorization) = server_of(user, opened);
    eventually("its first turn", || {
        events(user, &id, "agent.turn_ended").len() == 1 && show(user, &id)["state"] == "idle"
    });
    (id, Mcp::initialize(&url, &authorization))
}

fn show(user: &User, id: &str) -> Value {
    user.call("agent.show", json!({"agent": id})).unwrap()["agent"].clone()
}

/// The data of the events `name` of the agent.
fn events(user: &User, id: &str, name: &str) -> Vec<Value> {
    let shown = user.call("agent.show", json!({"agent": id})).unwrap();
    let events = shown["events"].as_array().unwrap().clone();
    let named = events.into_iter().filter(|event| event["name"] == name);
    named.map(|event| event["data"].clone()).collect()
}

fn send(user: &User, id: &str, message: &str) {
    user.call("agent.send", json!({"agent": id, "message": message}))
        .unwrap();
}

/// The session `id` refused at its usage limit as it is asked to ship the export, with a picture.
fn refused(user: &User, id: &str) {
    user.call(
        "agent.send",
        json!({"agent": id, "message": "ship the export",
            "images": [{"mime": "image/png", "data": PNG}]}),
    )
    .unwrap();
    eventually("its limit", || show(user, id)["quota"].is_object());
}

/// A session at its usage limit, a message with a picture refused, and a wake that came since.
fn limited(user: &User) -> (String, Mcp) {
    let (id, mcp) = session(user, "hello");
    let wake = mcp.call("wake", json!({"minutes": 5, "why": "look at the import"}));
    assert!(!wake.error, "{}", wake.text);
    refused(user, &id);
    user.call("test.advance", json!({"ms": 6 * 60_000}))
        .unwrap();
    eventually("the wake waits", || {
        show(user, &id)["quota"]["waiting"] == 1
    });
    (id, mcp)
}

fn go_on(user: &User, id: &str, account: &str) -> Result<Value, (String, String)> {
    user.call(
        "agent.account",
        json!({"agent": id, "provider": "claude", "account": account}),
    )
}

/// It runs on `account`, at rest.
fn on(user: &User, id: &str, account: &str) {
    eventually(&format!("it is on {account}"), || {
        let agent = show(user, id);
        !events(user, id, "agent.account_changed").is_empty()
            && agent["account"] == account
            && agent["state"] == "idle"
            && agent["quota"].is_null()
    });
}

/// The texts of the prompts the fake agents took.
fn prompts(user: &User) -> Vec<String> {
    let received = user.received_requests("session/prompt");
    let said = |request: &Value| request["params"]["prompt"].to_string();
    received.iter().map(said).collect()
}

fn prompted_with(user: &User, text: &str) -> usize {
    let prompts = prompts(user);
    prompts.iter().filter(|p| p.contains(text)).count()
}

/// The `CLAUDE_CONFIG_DIR` each start of the fake agents had: `None` for the first account.
fn folders(user: &User) -> Vec<Option<String>> {
    let folder = |entry: &Value| {
        let folder = entry["env"]["CLAUDE_CONFIG_DIR"].as_str();
        folder.map(str::to_owned)
    };
    let received = user.received();
    let started = received.iter().filter(|entry| entry["started"] == true);
    started.map(folder).collect()
}

/// The titles of the places the session may go to.
fn offered(user: &User, id: &str) -> Vec<String> {
    let places = show(user, id)["places"].clone();
    let places = places.as_array().cloned().unwrap_or_default();
    let offered = places.iter().filter(|place| place["continues"] == true);
    offered
        .map(|place| place["title"].as_str().unwrap().to_owned())
        .collect()
}

#[test]
fn a_limited_session_goes_on_at_once_on_another_account_with_what_waited() {
    let user = user();
    let home = account(&user, "home");
    let (id, _) = limited(&user);
    let before = prompts(&user).len();

    let answer = go_on(&user, &id, "home").unwrap();

    assert_eq!(
        answer,
        json!({"on": "Claude · home", "changes": true, "now": true})
    );
    on(&user, &id, "home");
    assert_eq!(folders(&user).last(), Some(&Some(home)));
    // One prompt: what was said, the message refused with its picture, and what waited.
    let after = prompts(&user).split_off(before);
    assert_eq!(after.len(), 1, "{after:?}");
    let given = &after[0];
    assert!(given.contains("the user changed the account"), "{given}");
    assert_eq!(given.matches("<cut_message").count(), 1, "{given}");
    assert!(given.contains("\"type\":\"image\""), "{given}");
    assert!(given.contains("look at the import"), "{given}");
    // The same session: its conversation goes on, and says it.
    let changed = &events(&user, &id, "agent.account_changed")[0];
    assert_eq!(changed["on"], "Claude · home");
    assert_eq!(changed["from"], "Claude");
    assert_eq!(show(&user, &id)["epoch"], 1);
    assert_eq!(events(&user, &id, "agent.turn_ended").len(), 3);
}

#[test]
fn nothing_the_new_account_took_is_done_again_at_the_reset() {
    let user = user();
    account(&user, "home");
    let (id, _) = limited(&user);
    go_on(&user, &id, "home").unwrap();
    on(&user, &id, "home");
    let taken = prompts(&user).len();
    for refused in [
        user.call("agent.quota_try", json!({"agent": id})),
        user.call("agent.quota_resume", json!({"agent": id, "resume": true})),
    ] {
        assert_eq!(refused.unwrap_err().0, "refused");
    }

    assert!(user.run(&["daemon", "stop"]).status.success());
    user.status();
    user.call("test.advance", json!({"ms": 7 * DAY})).unwrap();
    std::thread::sleep(Duration::from_secs(1));

    assert_eq!(prompts(&user).len(), taken);
}

#[test]
fn a_session_s_runs_helpers_and_pilot_stay_with_it_as_its_account_changes() {
    let user = user();
    account(&user, "home");
    let folder = app(&user);
    std::fs::write(
        folder.join("seed.sh"),
        "#!/bin/sh\nwhile [ ! -f seeded ]; do sleep 0.1; done\necho all seeded\n",
    )
    .unwrap();
    std::fs::set_permissions(
        folder.join("seed.sh"),
        std::os::unix::fs::PermissionsExt::from_mode(0o755),
    )
    .unwrap();
    let mut file = std::fs::read_to_string(user.project_file("app")).unwrap();
    file.push_str("\n[commands.seed]\nline = \"./seed.sh\"\n");
    std::fs::write(user.project_file("app"), file).unwrap();
    let (pilot, pilot_mcp) = session(&user, "hello");
    let opened = user.received_requests("session/new").len();
    let led = pilot_mcp.call(
        "agent_launch",
        json!({"kind": "led", "title": "Export", "brief": "Prepare it."}),
    );
    assert!(!led.error, "{}", led.text);
    let (url, authorization) = server_of(&user, opened);
    let mcp = Mcp::initialize(&url, &authorization);
    let titled = |title: &str| {
        let list = user.call("agent.list", json!({})).unwrap();
        let agents = list["agents"].as_array().unwrap().clone();
        let found = agents.into_iter().find(|agent| agent["title"] == title);
        found.unwrap()["id"].as_str().unwrap().to_owned()
    };
    let id = titled("Export");
    let run = mcp.call("run", json!({"task": "seed", "timeout": 1}));
    assert!(!run.error, "{}", run.text);
    let run = run.text.strip_prefix("run ").unwrap();
    let run = run.split(':').next().unwrap().to_owned();
    let child = mcp.call(
        "agent_launch",
        json!({"kind": "child", "title": "Columns", "brief": "Name the columns."}),
    );
    assert!(!child.error, "{}", child.text);
    let child = titled("Columns");
    eventually("they are at rest", || {
        show(&user, &id)["state"] == "idle" && show(&user, &child)["state"] == "idle"
    });
    refused(&user, &id);

    go_on(&user, &id, "home").unwrap();
    on(&user, &id, "home");

    let now = show(&user, &id);
    assert_eq!(now["led_by"], json!(pilot));
    assert_eq!(show(&user, &child)["parent"], json!(id));
    assert_eq!(
        show(&user, &child)["account"],
        "Default",
        "where it started"
    );
    // Its run goes on, is its own to read, and its end is told to it.
    let opened = user.received_requests("session/new").len();
    let (url, authorization) = server_of(&user, opened - 1);
    let mcp = Mcp::initialize(&url, &authorization);
    let read = mcp.call("run_status", json!({"run": run, "action": "output"}));
    assert!(!read.error, "{}", read.text);
    std::fs::write(folder.join("seeded"), "").unwrap();
    eventually("it is told of its end", || {
        prompted_with(&user, "all seeded") == 1
    });
    // Its pilot writes to it, and its helper too.
    let sent = pilot_mcp.call(
        "session_send",
        json!({"session": id, "text": "Mind the header row."}),
    );
    assert!(!sent.error, "{}", sent.text);
    eventually("its pilot reaches it", || {
        prompted_with(&user, "Mind the header row.") == 1
    });
    // One started from now on takes the account it is on.
    let child = mcp.call(
        "agent_launch",
        json!({"kind": "child", "title": "Rows", "brief": "Name the rows."}),
    );
    assert!(!child.error, "{}", child.text);
    assert_eq!(show(&user, &titled("Rows"))["account"], "home");
}

#[test]
fn an_approval_granted_after_the_change_reaches_the_session() {
    let user = user();
    account(&user, "home");
    let (id, mcp) = session(&user, "hello");
    user.call("agent.mode", json!({"agent": id, "mode": "ask"}))
        .unwrap();
    let outside = user.path("outside.txt");
    let held = mcp.call("fs_write", json!({"path": outside, "content": "written"}));
    let number: u64 = held
        .text
        .strip_prefix("Waiting for the user's approval, request #")
        .and_then(|rest| rest.split_once('.'))
        .unwrap_or_else(|| panic!("not held: {}", held.text))
        .0
        .parse()
        .unwrap();
    refused(&user, &id);
    go_on(&user, &id, "home").unwrap();
    on(&user, &id, "home");
    let before = prompts(&user).len();

    let approved = user.run(&["approve", &number.to_string()]);

    assert!(approved.status.success(), "{approved:?}");
    eventually("it is told", || prompts(&user).len() > before);
    let told = prompts(&user).pop().unwrap();
    assert!(told.contains(&format!("#{number}")), "{told}");
    assert_eq!(std::fs::read_to_string(outside).unwrap(), "written");
}

#[test]
fn a_question_asked_before_the_change_is_answered_after_it() {
    let ask = json!({"mcp": {"tool": "ask", "arguments": {"question": "Which colour?"}}});
    let user = user_with(json!([{"when": "hello", "times": 1, "do": [ask]}]));
    account(&user, "home");
    let (id, _) = session(&user, "hello");
    refused(&user, &id);
    go_on(&user, &id, "home").unwrap();
    on(&user, &id, "home");
    // What it reads is whole: the question it does not remember asking, then its answer.
    let told = prompts(&user).pop().unwrap();
    assert!(told.contains("wait for the answer"), "{told}");
    assert!(told.contains("Which colour?"), "{told}");
    let open = user.call("agent.status", json!({"agent": id})).unwrap()["questions"].clone();
    let seq = open[0]["seq"].as_u64().expect("it is open still");

    user.call(
        "agent.answer",
        json!({"agent": id, "question": seq, "answers": [{"text": "Blue."}]}),
    )
    .unwrap();

    eventually("the answer", || prompted_with(&user, "Blue.") == 1);
    let told = prompts(&user).pop().unwrap();
    assert!(told.contains("> Which colour?\\n\\nBlue."), "{told}");
}

#[test]
fn a_routine_s_run_ends_on_its_new_account() {
    let user = user_with(json!([
        {"when": "Read the backlog", "times": 1, "do": [limit()]},
        {"when": "Read the backlog", "do": [{"mcp": {"tool": "routine_result",
            "arguments": {"summary": "Two tickets."}}}]},
    ]));
    account(&user, "home");
    app(&user);
    user.call(
        "routine.add",
        json!({"name": "Backlog", "project": "app", "prompt": "Read the backlog",
            "schedule": "every day 07:00", "zone": "UTC", "mode": "auto"}),
    )
    .unwrap();
    let started = user
        .call("routine.run", json!({"routine": "Backlog"}))
        .unwrap();
    let id = started["run"]["session"].as_str().unwrap().to_owned();
    eventually("its limit", || show(&user, &id)["quota"].is_object());

    go_on(&user, &id, "home").unwrap();

    eventually("its result", || {
        let shown = user.call("routine.show", json!({"routine": "Backlog"}));
        shown.unwrap()["runs"][0]
            .to_string()
            .contains("Two tickets.")
    });
}

#[test]
fn a_session_s_account_changes_with_its_next_turn() {
    let user = user();
    let home = account(&user, "home");
    let (id, _) = session(&user, "my lucky number is 12");

    go_on(&user, &id, "home").unwrap();

    // Nothing waits: it is not woken, and its page says where it goes.
    let pending = &events(&user, &id, "agent.account_pending")[0];
    assert_eq!(pending["on"], "Claude · home");
    let places = show(&user, &id)["places"].clone();
    assert_eq!(places[0]["runs"], true, "{places}");
    assert_eq!(places[1]["next"], true, "{places}");
    std::thread::sleep(Duration::from_millis(500));
    assert_eq!(prompts(&user).len(), 1);
    // Given up, then asked again: the same line, twice.
    assert_eq!(offered(&user, &id), ["Claude"]);
    let back = go_on(&user, &id, "Default").unwrap();
    assert_eq!(back["changes"], false);
    assert_eq!(offered(&user, &id), ["Claude · home"]);
    go_on(&user, &id, "home").unwrap();

    send(&user, &id, "good evening");

    on(&user, &id, "home");
    assert_eq!(folders(&user).last(), Some(&Some(home)));
    let told = prompts(&user).pop().unwrap();
    assert!(told.contains("my lucky number is 12"), "{told}");
    assert!(told.contains("good evening"), "{told}");
    assert!(!told.contains("<cut_message"), "{told}");
}

#[test]
fn a_session_in_a_turn_changes_its_account_once_it_ended() {
    let user = user();
    account(&user, "home");
    let (id, _) = session(&user, "hello");
    send(&user, &id, "think long");
    eventually("its turn", || prompts(&user).len() == 2);

    go_on(&user, &id, "home").unwrap();
    std::thread::sleep(Duration::from_millis(500));
    assert_eq!(folders(&user).len(), 1, "its turn is not cut");

    send(&user, &id, "good evening");
    std::fs::write(user.path("fake/release"), "").unwrap();
    on(&user, &id, "home");
    assert_eq!(prompted_with(&user, "good evening"), 1);
}

#[test]
fn only_an_account_or_a_provider_that_can_run_is_offered() {
    let user = user();
    let (id, _) = session(&user, "hello");
    assert!(
        show(&user, &id)["places"].is_null(),
        "one account: no choice"
    );
    account(&user, "home");
    account(&user, "away");
    account(&user, "old");
    std::fs::remove_file(user.path("claude-old/.credentials.json")).unwrap();
    assert_eq!(offered(&user, &id), ["Claude · home", "Claude · away"]);

    let ask = |asked: Value| {
        let refused = user.call("agent.account", asked).unwrap_err();
        assert_eq!(refused.0, "refused", "{refused:?}");
        refused.1
    };
    // Named, never taken: with none, what there is is said.
    let unnamed = ask(json!({"agent": id, "provider": "claude"}));
    assert!(
        unnamed.contains("Claude · home, Claude · away"),
        "{unnamed}"
    );
    for (provider, account) in [("claude", "old"), ("claude", "Default"), ("codex", "")] {
        ask(json!({"agent": id, "provider": provider, "account": account}));
    }
    // A provider the user enables is one more place.
    user.write_providers(&format!(
        "{}\n[opencode]\nenabled = true\n",
        std::fs::read_to_string(user.path("config/flottille/providers.toml")).unwrap()
    ));
    assert_eq!(
        offered(&user, &id),
        ["Claude · home", "Claude · away", "OpenCode"]
    );

    // One whose own limit is reached is no place to go, and says that it is spent.
    refused(&user, &id);
    go_on(&user, &id, "home").unwrap();
    on(&user, &id, "home");
    assert_eq!(offered(&user, &id), ["Claude · away", "OpenCode"]);
    let spent = ask(json!({"agent": id, "provider": "claude", "account": "Default"}));
    assert!(spent.contains("usage limit is reached"), "{spent}");
    let places = show(&user, &id)["places"].clone();
    assert_eq!(places[0]["title"], "Claude · home");
    assert_eq!(places[1]["used"], 100, "{places}");
    assert_eq!(places[2]["used"], Value::Null, "nobody ran there");
    // The list says it as the session does.
    let listed = user.call("agent.list", json!({})).unwrap();
    assert_eq!(listed["agents"][0]["places"], places);
}

#[test]
fn a_child_and_a_bot_choose_no_place_of_their_own() {
    let user = user();
    account(&user, "home");
    let (id, mcp) = session(&user, "hello");
    let launched = mcp.call(
        "agent_launch",
        json!({"kind": "child", "title": "Columns", "brief": "Name the columns."}),
    );
    assert!(!launched.error, "{}", launched.text);
    let tree = user.call("agent.tree", json!({"agent": id})).unwrap();
    let child = tree["agents"][1]["agent"].clone();
    assert!(child["places"].is_null());
    let (_, why) = go_on(&user, child["id"].as_str().unwrap(), "home").unwrap_err();
    assert!(why.contains("is a helper of agent"), "{why}");
    let look = json!({"colour": "#3b82f6"});
    let bot = user
        .call("bot.create", json!({"name": "Ada", "look": look}))
        .unwrap();
    let (code, why) = go_on(&user, bot["bot"]["id"].as_str().unwrap(), "home").unwrap_err();
    assert_eq!(code, "not-found", "{why}");
}

#[test]
fn what_waits_for_a_limited_session_is_listed() {
    let user = user();
    let (id, _) = limited(&user);

    let answer = user.call("agent.waiting", json!({"agent": id})).unwrap();

    let waiting = answer["waiting"].as_array().unwrap();
    assert_eq!(waiting.len(), 1, "{answer}");
    let text = waiting[0]["text"].as_str().unwrap();
    assert!(text.contains("look at the import"), "{answer}");
    let shown = user.run(&["agent", "waiting", &id]).stdout;
    let shown = String::from_utf8(shown).unwrap();
    assert!(shown.contains("News: "), "{shown}");
}

#[test]
fn the_command_line_chooses_a_session_s_account() {
    let user = user();
    account(&user, "home");
    let (id, _) = session(&user, "hello");
    let said = |args: &[&str]| {
        let output = user.run(args);
        let said = [output.stdout, output.stderr].concat();
        (output.status.success(), String::from_utf8(said).unwrap())
    };
    let (_, shown) = said(&["agent", "show", &id]);
    let command = format!("flottille agent account {id} --provider claude --account \"home\"");
    assert!(shown.contains(&command), "{shown}");

    let (done, answer) = said(&["agent", "account", &id, "--account", "home"]);

    assert!(done, "{answer}");
    assert!(answer.contains("Claude · home"), "{answer}");
    let (done, answer) = said(&["agent", "account", &id, "--account", "nowhere"]);
    assert!(!done && answer.contains("cannot run on"), "{answer}");
}

#[test]
fn an_account_a_session_leaves_can_be_removed() {
    let user = user();
    account(&user, "home");
    account(&user, "away");
    let (id, _) = session(&user, "hello");
    go_on(&user, &id, "home").unwrap();
    let remove = |name: &str| {
        let asked = json!({"provider": "claude", "name": name});
        user.call("provider.remove_account", asked)
    };
    // About to run there, it uses it already.
    let (_, why) = remove("home").unwrap_err();
    assert!(why.contains("in use by"), "{why}");
    send(&user, &id, "good evening");
    on(&user, &id, "home");

    go_on(&user, &id, "away").unwrap();

    remove("home").unwrap();
}

#[test]
fn what_goes_to_another_account_is_masked_of_the_secrets_of_its_place() {
    let user = user();
    account(&user, "home");
    let secret = "invented-token-4417-value";
    std::fs::write(app(&user).join(".env"), format!("API_TOKEN={secret}\n")).unwrap();
    let (id, _) = session(&user, &format!("the token is {secret}"));
    send(&user, &id, &format!("ship the export with {secret}"));
    eventually("its limit", || show(&user, &id)["quota"].is_object());

    go_on(&user, &id, "home").unwrap();
    on(&user, &id, "home");

    let given = prompts(&user).pop().unwrap();
    assert!(given.contains("ship the export with"), "{given}");
    assert!(!given.contains(secret), "{given}");
}

#[test]
fn a_session_whose_secrets_cannot_be_read_waits_on_the_account_it_has() {
    let user = user()
        .with_env("FLOTTILLE_TEST_PINS_MS", "1000")
        .with_env("FLOTTILLE_TEST_AGAIN_MS", "500");
    account(&user, "home");
    let (id, _) = session(&user, "hello");
    refused(&user, &id);
    let secrets = app(&user).join(".env");
    let made = std::process::Command::new("mkfifo").arg(&secrets).status();
    assert!(made.unwrap().success());
    let before = prompts(&user).len();

    go_on(&user, &id, "home").unwrap();

    eventually("it says why", || {
        let why = show(&user, &id)["state_reason"].to_string();
        why.contains("the account was not changed yet") && why.contains(".env")
    });
    let agent = show(&user, &id);
    assert!(agent["quota"].is_object(), "it waits still: {agent}");
    assert_eq!(prompts(&user).len(), before);

    // It can be read again: nothing of what was refused is lost.
    let mut open = std::fs::OpenOptions::new();
    drop(open.read(true).write(true).open(&secrets).unwrap());
    std::fs::remove_file(&secrets).unwrap();
    on(&user, &id, "home");
    let given = prompts(&user).pop().unwrap();
    assert_eq!(given.matches("<cut_message").count(), 1, "{given}");
    assert!(given.contains("\"type\":\"image\""), "{given}");
}

/// A user whose sessions run on Claude and whose compactor is another model of Claude's too, or
/// OpenCode's, each of the three providers a fake agent of its own.
fn user_of_providers(compactor: &str) -> User {
    let user = User::with_fake_providers().with_env("FLOTTILLE_TEST_CLOCK", "1");
    for provider in ["claude", "opencode"] {
        let mut script = script(json!([
            {"when": "Write the summary now.", "do": [{"say": SUMMARY}]},
        ]));
        script["models"] = match provider {
            "claude" => json!(["fake-small", "fake-large"]),
            _ => json!(["open-small", "open-large"]),
        };
        user.provider_script(provider, script);
    }
    signed_in(&user);
    if !compactor.is_empty() {
        std::fs::write(
            user.path("config/flottille/compaction.toml"),
            format!("automatic = false\n[compactor]\nprovider = \"{compactor}\"\n"),
        )
        .unwrap();
    }
    user
}

/// The prompts the fake agent of that provider was sent.
fn prompts_of(user: &User, provider: &str) -> Vec<String> {
    let received = user.provider_received(provider);
    let sent = received
        .iter()
        .filter(|entry| entry["received"]["method"] == "session/prompt");
    sent.map(|entry| entry["received"]["params"]["prompt"].to_string())
        .collect()
}

/// A session on Claude at its limit: its id.
fn limited_on_claude(user: &User) -> String {
    app(user);
    let started = user
        .call(
            "agent.start",
            json!({"project": "app", "message": "my lucky number is 12", "provider": "claude",
                "model": "fake-large"}),
        )
        .unwrap();
    let id = started["agent"]["id"].as_str().unwrap().to_owned();
    eventually("its first turn", || {
        events(user, &id, "agent.turn_ended").len() == 1 && show(user, &id)["state"] == "idle"
    });
    refused(user, &id);
    id
}

#[test]
fn a_session_goes_on_with_another_provider() {
    let user = user_of_providers("");
    let id = limited_on_claude(&user);
    assert_eq!(offered(&user, &id), ["OpenCode"]);

    let asked = json!({"agent": id, "provider": "opencode"});
    user.call("agent.account", asked).unwrap();

    eventually("it goes on there", || {
        prompts_of(&user, "opencode").len() == 1 && show(&user, &id)["state"] == "idle"
    });
    let given = &prompts_of(&user, "opencode")[0];
    assert!(given.contains("the user changed the provider"), "{given}");
    assert!(given.contains("my lucky number is 12"), "{given}");
    assert_eq!(given.matches("<cut_message").count(), 1, "{given}");
    assert!(given.contains("\"type\":\"image\""), "{given}");
    let now = show(&user, &id);
    assert_eq!(now["provider"], "opencode");
    assert_eq!(now["quota"], Value::Null);
    // Its model is its provider's, the one it proposes: none of Claude's is left.
    assert!(!now.to_string().contains("fake-large"), "{now}");
    let changed = &events(&user, &id, "agent.account_changed")[0];
    assert_eq!(changed["on"], "OpenCode");
    assert_eq!(changed["provider"], "opencode");
    // No tool changed: they have that provider's names.
    assert_eq!(
        events(&user, &id, "agent.tools_changed"),
        Vec::<Value>::new()
    );

    // Restarted, it is there still, and it can come back to an account with room.
    assert!(user.run(&["daemon", "stop"]).status.success());
    user.status();
    account(&user, "home");
    send(&user, &id, "good evening");
    eventually("it answers there", || {
        prompts_of(&user, "opencode").len() == 2 && show(&user, &id)["state"] == "idle"
    });
    go_on(&user, &id, "home").unwrap();
    send(&user, &id, "good night");
    eventually("it is back", || {
        let now = show(&user, &id);
        now["provider"] == "claude" && now["account"] == "home" && now["state"] == "idle"
    });
    assert!(
        prompts_of(&user, "claude")
            .pop()
            .unwrap()
            .contains("good night")
    );
}

#[test]
fn the_summary_is_written_where_the_session_goes_when_the_compactor_is_spent_too() {
    let user = user_of_providers("claude");
    let home = account(&user, "home");
    let id = limited_on_claude(&user);

    go_on(&user, &id, "home").unwrap();
    on(&user, &id, "home");

    let given = prompts_of(&user, "claude").pop().unwrap();
    assert!(given.contains("<earlier_conversation_summary>"), "{given}");
    assert!(given.contains("Ship the export."), "{given}");
    let received = user.provider_received("claude");
    let started: Vec<_> = received
        .iter()
        .filter(|entry| entry["started"] == true)
        .map(|entry| entry["env"]["CLAUDE_CONFIG_DIR"].as_str())
        .collect();
    let there = Some(home.as_str());
    assert_eq!(started[started.len() - 2..], [there, there], "{started:?}");
}

#[test]
fn a_daemon_stopped_while_the_summary_is_written_goes_on_there_once() {
    let user = user_of_providers("opencode");
    account(&user, "home");
    let id = limited_on_claude(&user);
    user.provider_script(
        "opencode",
        json!({"turns": [{"when": "", "do": [{"hold": "release"}, {"say": SUMMARY}]}]}),
    );
    go_on(&user, &id, "home").unwrap();
    eventually("it is asked", || prompts_of(&user, "opencode").len() == 1);
    assert_eq!(show(&user, &id)["account"], "home", "chosen");
    assert!(show(&user, &id)["quota"].is_object(), "and it waits still");

    assert!(user.run(&["daemon", "stop"]).status.success());
    std::fs::write(user.path("fake-opencode/release"), "").unwrap();
    user.status();

    on(&user, &id, "home");
    let refused = prompts_of(&user, "claude");
    let again = refused.iter().filter(|p| p.contains("<cut_message"));
    assert_eq!(again.count(), 1);
}

const DETAILS: &str = "the header row is bold, the dates are in ISO";

/// A session on Claude, at rest after its first turn, its summaries written as `compaction` says.
fn at_rest(user: &User, compaction: &str, turns: Value) -> String {
    std::fs::write(user.path("config/flottille/compaction.toml"), compaction).unwrap();
    let mut played = script(turns);
    played["models"] = json!(["fake-small", "fake-large"]);
    user.provider_script("claude", played);
    app(user);
    let started = user
        .call(
            "agent.start",
            json!({"project": "app", "message": "my lucky number is 12", "provider": "claude"}),
        )
        .unwrap();
    let id = started["agent"]["id"].as_str().unwrap().to_owned();
    turns_ended(user, &id, 1);
    id
}

fn turns_ended(user: &User, id: &str, count: usize) {
    eventually(&format!("{count} turns"), || {
        events(user, id, "agent.turn_ended").len() >= count && show(user, id)["state"] == "idle"
    });
}

const COMPACTOR: &str = "[compactor]\nprovider = \"opencode\"\n";

/// A context past what compacts it, in the turn that says [`DETAILS`].
fn long_turn() -> Value {
    json!({"when": "long turn", "times": 1, "do": [{"hold": "release"},
        {"say": format!("{DETAILS}. ").repeat(20)},
        {"usage": {"used": 150_000, "size": 200_000}}]})
}

#[test]
fn a_session_about_to_change_is_summarised_once() {
    let user = user_of_providers("opencode");
    account(&user, "home");
    let id = at_rest(&user, COMPACTOR, json!([long_turn()]));
    send(&user, &id, "long turn");
    eventually("its turn", || prompts_of(&user, "claude").len() == 2);
    go_on(&user, &id, "home").unwrap();
    std::fs::write(user.path("fake-claude/release"), "").unwrap();
    turns_ended(&user, &id, 2);
    std::thread::sleep(Duration::from_millis(700));
    assert_eq!(
        prompts_of(&user, "opencode").len(),
        0,
        "not compacted first"
    );

    send(&user, &id, "good evening");
    on(&user, &id, "home");

    assert_eq!(prompts_of(&user, "opencode").len(), 1);
    let given = prompts_of(&user, "claude").pop().unwrap();
    assert!(given.contains("Ship the export."), "{given}");
    assert!(given.contains(DETAILS), "{given}");
    assert!(given.contains("good evening"), "{given}");
}

/// The session `id` compacted by hand, its new session started.
fn compacted(user: &User, id: &str) {
    let turns = events(user, id, "agent.turn_ended").len();
    user.call("agent.compact", json!({"agent": id})).unwrap();
    eventually("its compaction", || {
        !events(user, id, "agent.compacted").is_empty()
    });
    turns_ended(user, id, turns + 1);
}

#[test]
fn a_summary_that_fails_leaves_the_one_before() {
    let user = user_of_providers("opencode");
    account(&user, "home");
    let id = at_rest(&user, COMPACTOR, json!([]));
    send(&user, &id, DETAILS);
    turns_ended(&user, &id, 2);
    compacted(&user, &id);
    user.provider_script("opencode", json!({"open_error": "overloaded"}));
    go_on(&user, &id, "home").unwrap();

    send(&user, &id, "good evening");
    on(&user, &id, "home");

    let given = prompts_of(&user, "claude").pop().unwrap();
    assert!(given.contains("Ship the export."), "the last one: {given}");
    assert!(given.contains(DETAILS), "what was kept with it: {given}");
    assert!(given.contains("good evening"), "{given}");
}

#[test]
fn a_session_that_wrote_its_own_handoff_keeps_it_with_no_compactor() {
    let user = user_of_providers("");
    account(&user, "home");
    let handoff = "## Task\nShip the export by Friday.";
    let turns = json!([{"when": "flottille:handoff", "do": [{"say": handoff}]}]);
    let own = "summary = \"agent\"\ncompactor = \"none\"\n";
    let id = at_rest(&user, own, turns);
    send(&user, &id, DETAILS);
    turns_ended(&user, &id, 2);
    compacted(&user, &id);
    go_on(&user, &id, "home").unwrap();

    send(&user, &id, "good evening");
    on(&user, &id, "home");

    let given = prompts_of(&user, "claude").pop().unwrap();
    assert!(given.contains("Ship the export by Friday."), "{given}");
    assert!(given.contains(DETAILS), "{given}");
}

#[test]
fn two_changes_with_nothing_said_between_keep_the_summary() {
    let user = user_of_providers("opencode");
    account(&user, "home");
    account(&user, "away");
    let id = limited_on_claude(&user);
    let file = user.path("fake-claude/script.json");
    let mut slow: Value = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
    slow["init_wait"] = json!(2500);
    user.provider_script("claude", slow);
    go_on(&user, &id, "home").unwrap();
    eventually("it starts there", || {
        let now = show(&user, &id);
        now["epoch"] == 1 && now["state"] == "starting"
    });

    go_on(&user, &id, "away").unwrap();
    eventually("it is on the second", || {
        let now = show(&user, &id);
        now["account"] == "away" && now["epoch"] == 2 && now["state"] == "idle"
    });

    assert_eq!(
        prompts_of(&user, "opencode").len(),
        1,
        "nothing to add to it"
    );
    eventually("its first turn there", || {
        prompts_of(&user, "claude").len() == 3
    });
    let given = prompts_of(&user, "claude").pop().unwrap();
    assert!(given.contains("Ship the export."), "{given}");
    assert!(given.contains("my lucky number is 12"), "{given}");
    assert_eq!(given.matches("<cut_message").count(), 1, "{given}");
}

#[test]
fn the_message_that_made_it_change_is_in_the_next_hand_over() {
    let user = user();
    account(&user, "home");
    account(&user, "away");
    let (id, _) = session(&user, "hello");
    go_on(&user, &id, "home").unwrap();
    send(&user, &id, "mind the header row");
    on(&user, &id, "home");

    go_on(&user, &id, "away").unwrap();
    send(&user, &id, "good night");
    on(&user, &id, "away");

    let given = prompts(&user).pop().unwrap();
    assert!(given.contains("mind the header row"), "{given}");
}

/// The requests `method` the fake agent of Claude took.
fn asked_of_claude(user: &User, method: &str) -> Vec<Value> {
    let received = user.provider_received("claude");
    let asked = received
        .into_iter()
        .filter(|entry| entry["received"]["method"] == method);
    asked.collect()
}

/// It is at rest, its line saying that it did not start on `on`.
fn did_not_start(user: &User, id: &str, on: &str) {
    eventually("it says it did not start", || {
        let now = show(user, id);
        let line = now["state_reason"].to_string();
        now["state"] == "idle" && line.contains(&format!("did not start on {on}"))
    });
}

#[test]
fn a_session_whose_new_place_does_not_start_is_at_rest_with_what_waits() {
    for broken in [
        json!({"open_error": "no such model"}),
        json!({"die_on_open": 3}),
    ] {
        let user = user_of_providers("");
        let opened = std::fs::read_to_string(user.path("fake-opencode/script.json")).unwrap();
        user.provider_script("opencode", broken.clone());
        let id = limited_on_claude(&user);
        user.call(
            "agent.account",
            json!({"agent": id, "provider": "opencode"}),
        )
        .unwrap();
        did_not_start(&user, &id, "OpenCode");
        std::thread::sleep(Duration::from_millis(700));
        did_not_start(&user, &id, "OpenCode");
        assert_eq!(offered(&user, &id), ["Claude"], "{broken}");

        // A restart leaves it so; it starts once the user writes, with all that waited.
        assert!(user.run(&["daemon", "stop"]).status.success());
        user.status();
        std::fs::write(user.path("fake-opencode/script.json"), &opened).unwrap();
        send(&user, &id, "good evening");
        eventually("it is there", || {
            !prompts_of(&user, "opencode").is_empty() && show(&user, &id)["state"] == "idle"
        });
        let given = prompts_of(&user, "opencode").concat();
        assert!(given.contains("my lucky number is 12"), "{given}");
        assert_eq!(given.matches("<cut_message").count(), 1, "{given}");
        assert_eq!(given.matches("good evening").count(), 1, "{given}");
    }
}

#[test]
fn a_session_goes_back_to_the_session_it_had_when_the_new_one_never_opened() {
    let user = user_of_providers("");
    user.provider_script("opencode", json!({"open_error": "no such model"}));
    let id = limited_on_claude(&user);
    let before = show(&user, &id);
    let asked = json!({"agent": id, "provider": "opencode"});
    user.call("agent.account", asked).unwrap();
    did_not_start(&user, &id, "OpenCode");

    go_on(&user, &id, "Default").unwrap();
    eventually("it is back", || show(&user, &id)["provider"] == "claude");
    send(&user, &id, "good evening");

    eventually("it goes on", || {
        let prompts = prompts_of(&user, "claude");
        prompts.last().unwrap().contains("good evening") && show(&user, &id)["state"] == "idle"
    });
    let now = show(&user, &id);
    assert_eq!(now["native_id"], before["native_id"], "the same session");
    assert_eq!(now["chosen"], before["chosen"], "with its model");
    assert_eq!(asked_of_claude(&user, "session/new").len(), 1);
    let given = prompts_of(&user, "claude").pop().unwrap();
    assert!(!given.contains("started you again"), "it knows: {given}");
}

#[test]
fn a_session_stays_where_it_is_when_the_new_place_cannot_run_after_all() {
    let user = user_of_providers("opencode");
    account(&user, "home");
    let id = limited_on_claude(&user);
    let native = show(&user, &id)["native_id"].clone();
    user.provider_script(
        "opencode",
        json!({"turns": [{"when": "", "do": [{"hold": "release"}, {"say": SUMMARY}]}]}),
    );
    go_on(&user, &id, "home").unwrap();
    eventually("its summary", || prompts_of(&user, "opencode").len() == 1);

    // Signed out while the summary is written.
    std::fs::remove_file(user.path("claude-home/.credentials.json")).unwrap();
    std::fs::write(user.path("fake-opencode/release"), "").unwrap();

    eventually("it says why", || {
        let line = show(&user, &id)["state_reason"].to_string();
        line.contains("the account was not changed yet") && line.contains("not signed in")
    });
    let now = show(&user, &id);
    assert_eq!((&now["epoch"], &now["native_id"]), (&json!(0), &native));
    assert!(now["quota"].is_object(), "it waits as before: {now}");

    // Given up, its line says nothing of it any more.
    go_on(&user, &id, "Default").unwrap();
    assert_eq!(show(&user, &id)["state_reason"], Value::Null);
}

#[test]
fn a_codex_nobody_looked_at_is_looked_at_before_the_session_goes_there() {
    let user = user_of_providers("").with_env("FLOTTILLE_AGENT_COMMAND_CODEX", "");
    std::fs::create_dir_all(user.path("bin")).unwrap();
    let codex = user.path("bin/codex");
    std::fs::write(&codex, "#!/bin/sh\nexit 1\n").unwrap();
    let runs = std::os::unix::fs::PermissionsExt::from_mode(0o755);
    std::fs::set_permissions(&codex, runs).unwrap();
    let path = format!(
        "{}:{}",
        user.path("bin").display(),
        std::env::var("PATH").unwrap_or_default()
    );
    let user = user.with_env("PATH", &path);
    std::fs::create_dir_all(user.path("home/.codex")).unwrap();
    std::fs::write(user.path("home/.codex/auth.json"), "not even JSON").unwrap();
    user.write_providers("[opencode]\nenabled = false\n[codex]\nenabled = true\n");
    let id = limited_on_claude(&user);
    let native = show(&user, &id)["native_id"].clone();
    // Nobody asked its version yet: it may be ready, or be known not to be.
    if user
        .call("agent.account", json!({"agent": id, "provider": "codex"}))
        .is_ok()
    {
        eventually("it says why", || {
            let line = show(&user, &id)["state_reason"].to_string();
            line.contains("the account was not changed yet")
        });
    }
    let now = show(&user, &id);
    assert_eq!(now["state"], "idle");
    assert_eq!(
        (&now["provider"], &now["native_id"]),
        (&json!("claude"), &native)
    );
    assert!(now["quota"].is_object(), "{now}");
}

#[test]
fn a_place_chosen_that_is_signed_out_is_shown_and_given_up() {
    let user = user();
    account(&user, "home");
    let (id, _) = session(&user, "hello");
    go_on(&user, &id, "home").unwrap();
    std::fs::remove_file(user.path("claude-home/.credentials.json")).unwrap();

    let places = show(&user, &id)["places"].clone();
    let home = &places[1];
    assert_eq!(
        (&home["account"], &home["next"]),
        (&json!("home"), &json!(true))
    );
    assert_eq!(home["waits"], "not signed in", "{places}");
    assert_eq!(offered(&user, &id), ["Claude"], "to stay");
    let shown = user.run(&["agent", "show", &id]).stdout;
    let shown = String::from_utf8(shown).unwrap();
    assert!(shown.contains("Claude · home · not signed in"), "{shown}");

    let answer = go_on(&user, &id, "Default").unwrap();
    assert_eq!(
        answer,
        json!({"on": "Claude", "changes": false, "now": false})
    );
    let given_up = events(&user, &id, "agent.account_pending").pop().unwrap();
    assert_eq!(given_up["on"], Value::Null);
    assert!(show(&user, &id)["places"].is_null(), "one account again");
}

#[test]
fn a_change_given_up_while_its_summary_is_written_says_so() {
    let user = user_of_providers("opencode");
    account(&user, "home");
    account(&user, "away");
    let id = limited_on_claude(&user);
    let native = show(&user, &id)["native_id"].clone();
    user.provider_script(
        "opencode",
        json!({"turns": [
            {"when": "", "times": 2, "do": [{"hold": "release"}, {"say": SUMMARY}]},
            {"when": "", "do": [{"say": SUMMARY}]},
        ]}),
    );
    let ended = || events(&user, &id, "agent.compaction_failed");

    go_on(&user, &id, "home").unwrap();
    eventually("its summary", || prompts_of(&user, "opencode").len() == 1);
    go_on(&user, &id, "Default").unwrap();

    eventually("it is over", || ended().len() == 1);
    assert_eq!(ended()[0]["reason"], "you stayed on Claude");
    assert_eq!(ended()[0]["given_up"], true);
    let now = show(&user, &id);
    assert_eq!((&now["epoch"], &now["native_id"]), (&json!(0), &native));
    assert!(now["quota"].is_object(), "it waits as before: {now}");

    // Another place chosen meanwhile: it goes there, and there alone.
    go_on(&user, &id, "home").unwrap();
    eventually("its summary", || prompts_of(&user, "opencode").len() == 2);
    go_on(&user, &id, "away").unwrap();
    on(&user, &id, "away");
    assert_eq!(ended()[1]["reason"], "you chose Claude · away meanwhile");
    assert_eq!(show(&user, &id)["epoch"], 1);
}

/// Has the session go on with OpenCode.
fn to_opencode(user: &User, id: &str) {
    let asked = json!({"agent": id, "provider": "opencode"});
    user.call("agent.account", asked).unwrap();
}

/// The script of the fake agent of Claude, `slow` ms to open.
fn claude_opens_in(user: &User, slow: u64) {
    let file = user.path("fake-claude/script.json");
    let text = std::fs::read_to_string(file).unwrap();
    let mut played: Value = serde_json::from_str(&text).unwrap();
    played["init_wait"] = json!(slow);
    user.provider_script("claude", played);
}

#[test]
fn a_change_right_after_a_compaction_ends_nothing_when_the_new_place_does_not_start() {
    let user = user_of_providers("");
    let opened = std::fs::read_to_string(user.path("fake-opencode/script.json")).unwrap();
    user.provider_script("opencode", json!({"open_error": "no such model"}));
    let compactor = "[compactor]\nprovider = \"claude\"\n";
    let id = at_rest(
        &user,
        compactor,
        json!([
        {"when": "Write the summary now.", "do": [{"wait": 1500}, {"say": SUMMARY}]}]),
    );
    send(&user, &id, DETAILS);
    turns_ended(&user, &id, 2);
    user.call("agent.compact", json!({"agent": id})).unwrap();

    // Chosen while the summary is written: it goes there before its new session ever opened.
    to_opencode(&user, &id);

    did_not_start(&user, &id, "OpenCode");
    std::fs::write(user.path("fake-opencode/script.json"), &opened).unwrap();
    send(&user, &id, "good evening");
    eventually("it is there", || {
        !prompts_of(&user, "opencode").is_empty() && show(&user, &id)["state"] == "idle"
    });
    let given = prompts_of(&user, "opencode").concat();
    assert!(given.contains("Ship the export."), "{given}");
    assert!(given.contains(DETAILS), "{given}");
}

#[test]
fn a_session_stopped_where_it_did_not_start_is_resumed_on_the_one_it_had() {
    let user = user_of_providers("");
    user.provider_script("opencode", json!({"open_error": "no such model"}));
    let id = limited_on_claude(&user);
    let native = show(&user, &id)["native_id"].clone();
    to_opencode(&user, &id);
    did_not_start(&user, &id, "OpenCode");
    let watch = user.watch(&[]);

    user.call("agent.stop", json!({"agent": id})).unwrap();

    // Its conversation says where it is back, as it happens.
    let seen = watch.until(|event| event["name"] == "agent.ended");
    let back = json!({"agent": id, "provider": "claude", "account": "Default", "on": "Claude",
        "from": "OpenCode"});
    let said = |event: &&Value| event["name"] == "agent.account_changed";
    let told = seen.iter().find(said).map(|event| &event["data"]);
    assert_eq!(told, Some(&back), "{seen:?}");
    assert_eq!(events(&user, &id, "agent.account_changed").len(), 2);
    eventually("it is resumed", || {
        user.call("agent.resume", json!({"agent": id})).is_ok()
    });

    let now = show(&user, &id);
    assert_eq!(
        (&now["provider"], &now["native_id"]),
        (&json!("claude"), &native)
    );
    send(&user, &id, "good evening");
    eventually("it goes on", || {
        prompts_of(&user, "claude")
            .pop()
            .unwrap()
            .contains("good evening")
    });
    assert_eq!(asked_of_claude(&user, "session/new").len(), 1);
}

#[test]
fn a_restart_starts_an_unopened_session_that_waited_for_something_else() {
    let user = user_of_providers("");
    let opened = std::fs::read_to_string(user.path("fake-opencode/script.json")).unwrap();
    user.provider_script("opencode", json!({"stall": true}));
    let id = limited_on_claude(&user);
    to_opencode(&user, &id);
    eventually("it opens there", || {
        let now = show(&user, &id);
        now["provider"] == "opencode" && now["state"] == "starting"
    });
    assert!(user.run(&["daemon", "stop"]).status.success());
    // As its folder that did not answer leaves it.
    let mut store =
        flottille_core::store::Store::open(&user.path("state/flottille/flottille.db")).unwrap();
    let change = flottille_core::store::AgentChange {
        state: Some(flottille_core::agent::AgentState::Idle),
        state_reason: Some("its folder does not answer".into()),
        ..Default::default()
    };
    store.change_agent(&id, change, None).unwrap();
    drop(store);
    std::fs::write(user.path("fake-opencode/script.json"), &opened).unwrap();

    user.status();

    eventually("it starts by itself", || {
        !prompts_of(&user, "opencode").is_empty() && show(&user, &id)["state"] == "idle"
    });
}

#[test]
fn a_session_never_goes_back_to_one_that_was_told_nothing() {
    let user = user_of_providers("opencode");
    let id = at_rest(&user, COMPACTOR, json!([]));
    send(&user, &id, DETAILS);
    turns_ended(&user, &id, 2);
    claude_opens_in(&user, 2500);
    user.call("agent.compact", json!({"agent": id})).unwrap();
    eventually("its new session opens", || {
        let now = show(&user, &id);
        now["epoch"] == 1 && now["state"] == "starting"
    });
    // Before its first prompt, it goes where nothing starts.
    user.provider_script("opencode", json!({"open_error": "no such model"}));
    to_opencode(&user, &id);
    did_not_start(&user, &id, "OpenCode");
    claude_opens_in(&user, 0);

    go_on(&user, &id, "Default").unwrap();
    send(&user, &id, "good evening");

    eventually("it goes on", || {
        prompts_of(&user, "claude")
            .last()
            .unwrap()
            .contains("good evening")
            && show(&user, &id)["state"] == "idle"
    });
    let given = prompts_of(&user, "claude").concat();
    let after = given.rsplit("started you again").next().unwrap();
    assert!(after.contains("Ship the export."), "{given}");
    assert!(after.contains(DETAILS), "{given}");
}
