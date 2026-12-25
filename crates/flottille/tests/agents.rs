//! The scenarios of agents run over ACP, against the fake agent (`crates/flottille-fake-agent`),
//! with throwaway repositories and temporary XDG folders. No real agent ever runs here.

use crate::common;

use std::path::PathBuf;
use std::time::{Duration, Instant};

use common::User;
use serde_json::{Value, json};

/// A project `app` over a throwaway repository with one commit, pushed to a bare remote.
fn project(user: &User) -> PathBuf {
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
    folder
}

/// Starts an agent in `app` with a first message; its id and the event number to follow it from.
fn run(user: &User, params: Value) -> (String, u64) {
    let mut params = params;
    params["project"] = "app".into();
    let answer = user.call("agent.run", params).unwrap();
    (
        answer["agent"]["id"].as_str().unwrap().to_owned(),
        answer["after"].as_u64().unwrap(),
    )
}

fn of(agent: &str) -> impl Fn(&Value) -> bool + '_ {
    move |event: &Value| event["data"]["agent"] == agent
}

/// The agent's events from `after`, up to the first one named `name`.
fn events_until(user: &User, agent: &str, after: u64, name: &str) -> Vec<Value> {
    let watch = user.watch(&["--after", &after.to_string()]);
    watch
        .until(|e| of(agent)(e) && e["name"] == name)
        .into_iter()
        .filter(of(agent))
        .collect()
}

fn names(events: &[Value]) -> Vec<&str> {
    events.iter().map(|e| e["name"].as_str().unwrap()).collect()
}

fn show(user: &User, agent: &str) -> Value {
    user.call("agent.show", json!({"agent": agent})).unwrap()
}

#[test]
fn a_session_is_opened_and_a_prompt_gets_its_reply_recorded_as_events() {
    let user = User::with_fake_agent();
    user.fake_script(json!({"turns": [{"when": "hello", "do": [{"think": "a greeting"}, {"say": "Hello"}, {"say": " there!"}]}]}));
    project(&user);

    let output = user.run(&["agent", "run", "app", "hello"]);

    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        output.status.success(),
        "{stdout}{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(stdout.contains("Hello there!"), "{stdout}");
    let id = stdout
        .split_whitespace()
        .nth(1)
        .unwrap()
        .trim_end_matches(',');
    let shown = show(&user, id);
    assert_eq!(shown["agent"]["state"], "idle");
    // The message was a delivery: stored, then sent.
    let all = shown["events"].as_array().unwrap();
    let deliveries: Vec<&str> = names(all)
        .into_iter()
        .filter(|n| n.starts_with("delivery."))
        .collect();
    assert_eq!(deliveries, ["delivery.queued", "delivery.sent"]);
    let events: Vec<Value> = all
        .iter()
        .filter(|e| !e["name"].as_str().unwrap().starts_with("delivery."))
        .cloned()
        .collect();
    assert_eq!(
        names(&events),
        [
            "agent.created",
            "agent.started",
            "agent.prompted",
            "agent.thought",
            "agent.message",
            "agent.turn_ended"
        ]
    );
    assert_eq!(events[1]["data"]["opened"], "new");
    assert_eq!(events[2]["data"]["text"], "[flottille:user]\nhello");
    // Its two pieces, short enough to be held back whole until the turn's end (`docs/agents.md`).
    assert_eq!(events[4]["data"]["text"], "Hello there!");
    assert_eq!(events[4]["data"]["replay"], false);
    assert_eq!(events[5]["data"]["stop_reason"], "end_turn");
    let opened = user.received_requests("session/new");
    assert_eq!(opened.len(), 1);
    assert_eq!(
        opened[0]["params"]["cwd"],
        user.path("work/app").to_str().unwrap()
    );
    assert_eq!(
        shown["agent"]["native_id"],
        user.received()
            .iter()
            .rev()
            .find_map(|e| e["received"]["params"]["sessionId"]
                .as_str()
                .map(str::to_owned))
            .unwrap()
    );
}

#[test]
fn the_exact_claude_code_options_are_sent() {
    let user = User::with_fake_agent();
    project(&user);

    let (id, after) = run(&user, json!({"message": "hello"}));
    events_until(&user, &id, after, "agent.turn_ended");

    let agent = &show(&user, &id)["agent"];
    let instructions = agent["instructions"].as_str().unwrap();
    let (before, after) = instructions
        .split_once("\n\n__SYSTEM_PROMPT_DYNAMIC_BOUNDARY__\n\n")
        .expect("the instructions keep the cache boundary");
    assert!(after.contains("app"), "the session part names the project");
    let tools = [
        "fs_read",
        "fs_list",
        "search",
        "fs_write",
        "fs_edit",
        "tasks",
        "run",
        "run_status",
        "skill_read",
        "workspace",
        "web",
        "services",
        "connections",
        "agent_launch",
        "agent_send",
        "agent_status",
        "agent_stop",
        "skills",
        "commands",
        "setup",
        "project",
        "routine",
        "document",
        "wake",
        "report",
        "ask",
        "session_send",
        "session_read",
        "session_title",
        "approval_answer",
        // The memory's, while it is on in the project (`docs/memory.md`).
        "memory",
    ]
    .map(|tool| format!("mcp__flottille__{tool}"));
    let opened = &user.received_requests("session/new")[0]["params"];
    assert_eq!(
        opened["_meta"],
        json!({"claudeCode": {"options": {
            "tools": [],
            "allowedTools": tools,
            "settingSources": [],
            "strictMcpConfig": true,
            "systemPrompt": {
                "type": "custom",
                "prompt": [before, "__SYSTEM_PROMPT_DYNAMIC_BOUNDARY__", after],
                "snapshot": true
            },
            "env": {
                "CLAUDE_CODE_DISABLE_AUTO_MEMORY": "1",
                "ENABLE_CLAUDEAI_MCP_SERVERS": "false",
                "ENABLE_TOOL_SEARCH": "false",
                "MCP_TOOL_TIMEOUT": "600000",
                "CLAUDE_CODE_MCP_TOOL_IDLE_TIMEOUT": "600000"
            }
        }}})
    );
    assert_eq!(agent["tools"], json!(tools));
    let servers = opened["mcpServers"].as_array().unwrap();
    assert_eq!(servers.len(), 1, "only Flottille's MCP server: {servers:?}");
    assert_eq!(servers[0]["name"], "flottille");
    assert_eq!(servers[0]["type"], "http");
    let initialize = &user.received_requests("initialize")[0]["params"];
    assert_eq!(initialize["protocolVersion"], 1);
    let capabilities = &initialize["clientCapabilities"];
    let none = |key: &str, off: Value| capabilities.get(key).is_none_or(|v| v == &off);
    assert!(
        none("fs", json!({"readTextFile": false, "writeTextFile": false})),
        "{capabilities}"
    );
    assert!(none("terminal", json!(false)), "{capabilities}");
    assert!(capabilities.get("subagents").is_none(), "{capabilities}");
}

#[test]
fn a_second_prompt_after_the_idle_release_restarts_the_process_and_resumes_the_session() {
    let user = User::with_fake_agent().with_env("FLOTTILLE_IDLE_RELEASE_MS", "300");
    user.fake_script(json!({"turns": [{"when": "again", "do": [{"say": "Back."}]}]}));
    project(&user);
    let (id, after) = run(&user, json!({"message": "hello"}));
    let first = events_until(&user, &id, after, "agent.released");
    assert_eq!(first.last().unwrap()["data"]["reason"], "idle");
    assert_eq!(show(&user, &id)["agent"]["state"], "idle");

    let resent = user
        .call("agent.send", json!({"agent": id, "message": "again"}))
        .unwrap();

    let second = events_until(
        &user,
        &id,
        resent["after"].as_u64().unwrap(),
        "agent.turn_ended",
    );
    let started: Vec<&Value> = second
        .iter()
        .filter(|e| e["name"] == "agent.started")
        .collect();
    assert_eq!(started.len(), 1);
    assert_eq!(started[0]["data"]["opened"], "resumed");
    let pids: Vec<u64> = user
        .received()
        .iter()
        .filter(|e| e["started"] == true)
        .map(|e| e["pid"].as_u64().unwrap())
        .collect();
    assert_eq!(pids.len(), 2);
    assert_ne!(pids[0], pids[1]);
    let native = show(&user, &id)["agent"]["native_id"].clone();
    let resumed = user.received_requests("session/resume");
    assert_eq!(resumed.len(), 1);
    assert_eq!(resumed[0]["params"]["sessionId"], native);
    assert!(user.received_requests("session/load").is_empty());
    assert_eq!(user.received_requests("session/new").len(), 1);
    assert!(second.iter().any(|e| e["data"]["text"] == "Back."));
}

#[test]
fn a_users_session_restarted_gets_a_byte_identical_system_prompt() {
    let user = User::with_fake_agent().with_env("FLOTTILLE_IDLE_RELEASE_MS", "300");
    user.fake_script(json!({"turns": [{"when": "again", "do": [{"say": "Back."}]}]}));
    project(&user);
    let (id, after) = run(&user, json!({"message": "hello"}));
    events_until(&user, &id, after, "agent.released");

    let resent = user
        .call("agent.send", json!({"agent": id, "message": "again"}))
        .unwrap();
    events_until(
        &user,
        &id,
        resent["after"].as_u64().unwrap(),
        "agent.turn_ended",
    );

    let new = user.received_requests("session/new");
    let resumed = user.received_requests("session/resume");
    assert_eq!((new.len(), resumed.len()), (1, 1));
    assert_eq!(
        new[0]["params"]["_meta"].to_string(),
        resumed[0]["params"]["_meta"].to_string()
    );
}

#[test]
fn a_load_replays_history_that_is_held_already_and_not_recorded_again() {
    let user = User::with_fake_agent().with_env("FLOTTILLE_IDLE_RELEASE_MS", "300");
    user.fake_script(json!({"resume": false, "turns": [
        {"when": "hello", "do": [{"say": "Hello!"}]},
        {"when": "quiet", "do": []}
    ]}));
    project(&user);
    let (id, after) = run(&user, json!({"message": "hello"}));
    events_until(&user, &id, after, "agent.released");
    let active = show(&user, &id)["agent"]["active_at"].as_u64().unwrap();

    let resent = user
        .call("agent.send", json!({"agent": id, "message": "quiet"}))
        .unwrap();
    let second = events_until(
        &user,
        &id,
        resent["after"].as_u64().unwrap(),
        "agent.turn_ended",
    );

    let started = second
        .iter()
        .find(|e| e["name"] == "agent.started")
        .unwrap();
    assert_eq!(started["data"]["opened"], "loaded");
    // The fake agent replayed its history; Flottille holds it already, as it happened.
    assert!(
        !second.iter().any(|e| e["data"]["replay"] == true
            || ["agent.user_message", "agent.message"].contains(&e["name"].as_str().unwrap())),
        "{second:?}"
    );
    let messages = show(&user, &id)["events"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|e| e["name"] == "agent.message")
        .count();
    assert_eq!(messages, 1, "Hello! once");
    assert_eq!(user.received_requests("session/load").len(), 1);
    assert_eq!(
        show(&user, &id)["agent"]["active_at"].as_u64().unwrap(),
        active,
        "the replay is no sign of activity"
    );
}

#[test]
fn a_cancel_ends_the_turn_with_cancelled() {
    let user = User::with_fake_agent();
    user.fake_script(
        // Long enough for its start to be shown before the turn ends.
        json!({"turns": [{"when": "long", "do": [{"say": "Working on it. ".repeat(20)}, {"hang": true}]}]}),
    );
    project(&user);
    let (id, after) = run(&user, json!({"message": "a long task"}));
    events_until(&user, &id, after, "agent.message");

    let cancelled = user.call("agent.cancel", json!({"agent": id})).unwrap();

    assert_eq!(cancelled["cancelled"], true);
    let events = events_until(&user, &id, after, "agent.turn_ended");
    assert_eq!(events.last().unwrap()["data"]["stop_reason"], "cancelled");
    let cancels = user.received_requests("session/cancel");
    assert_eq!(cancels.len(), 1);
    assert!(cancels[0].get("id").is_none(), "a cancel is a notification");
    assert_eq!(show(&user, &id)["agent"]["state"], "idle");
}

#[test]
fn a_permission_request_for_a_tool_that_is_not_flottille_s_is_rejected() {
    let user = User::with_fake_agent();
    user.fake_script(json!({"turns": [{"when": "ask", "do": [
        {"permission": {"tool": "Bash", "title": "ls"}},
        {"permission": {"tool": "mcp__flottille__fs_list", "title": "fs_list"}},
        {"permission": {"tool": "mcp__other__fs_list", "title": "fs_list"}}
    ]}]}));
    project(&user);
    let (id, after) = run(&user, json!({"message": "ask"}));

    let events = events_until(&user, &id, after, "agent.turn_ended");

    let answers: Vec<Value> = user
        .received()
        .into_iter()
        .filter_map(|e| e.get("permission").cloned())
        .collect();
    assert_eq!(
        answers,
        [
            json!({"outcome": {"outcome": "selected", "optionId": "reject"}}),
            json!({"outcome": {"outcome": "selected", "optionId": "allow"}}),
            json!({"outcome": {"outcome": "selected", "optionId": "reject"}}),
        ]
    );
    let answered: Vec<(&str, bool)> = events
        .iter()
        .filter(|e| e["name"] == "agent.permission_answered")
        .map(|e| {
            (
                e["data"]["tool"].as_str().unwrap(),
                e["data"]["allowed"].as_bool().unwrap(),
            )
        })
        .collect();
    assert_eq!(
        answered,
        [
            ("Bash", false),
            ("mcp__flottille__fs_list", true),
            ("mcp__other__fs_list", false)
        ]
    );
}

#[test]
fn a_permission_request_with_only_a_title_shaped_like_a_flottille_tool_is_rejected() {
    let user = User::with_fake_agent();
    user.fake_script(json!({"turns": [{"when": "ask", "do": [
        {"permission": {"title": "mcp__flottille__fs_list", "untyped": true}}
    ]}]}));
    project(&user);
    let (id, after) = run(&user, json!({"message": "ask"}));

    let events = events_until(&user, &id, after, "agent.turn_ended");

    let answers: Vec<Value> = user
        .received()
        .into_iter()
        .filter_map(|e| e.get("permission").cloned())
        .collect();
    assert_eq!(
        answers,
        [json!({"outcome": {"outcome": "selected", "optionId": "reject"}})]
    );
    let answered = events
        .iter()
        .find(|e| e["name"] == "agent.permission_answered")
        .unwrap();
    assert_eq!(answered["data"]["allowed"], false);
}

#[test]
fn a_death_is_detected_and_published() {
    let user = User::with_fake_agent();
    user.fake_script(json!({"turns": [{"when": "die", "do": [{"say": "Bye"}, {"die": 3}]}]}));
    project(&user);
    let (id, after) = run(&user, json!({"message": "die now"}));

    let events = events_until(&user, &id, after, "agent.failed");

    let died: Vec<&Value> = events
        .iter()
        .filter(|e| e["name"] == "agent.died")
        .collect();
    assert_eq!(died.len(), 3);
    assert_eq!(died[0]["data"]["code"], 3);
    assert_eq!(died[0]["data"]["during_turn"], true);
    // Each goes on in its session, whose next prompt says it died: the third fails the agent.
    assert_eq!(
        events
            .iter()
            .filter(|e| e["name"] == "agent.replaced")
            .count(),
        0
    );
    let ended = events
        .iter()
        .find(|e| e["name"] == "agent.turn_ended")
        .unwrap();
    assert_eq!(ended["data"]["stop_reason"], "interrupted");
    let agent = &show(&user, &id)["agent"];
    assert_eq!(agent["state"], "failed");
    assert!(
        agent["state_reason"]
            .as_str()
            .unwrap()
            .contains("exit code 3")
    );
    let refused = user
        .call("agent.send", json!({"agent": id, "message": "again"}))
        .unwrap_err();
    assert_eq!(refused.0, "refused");
}

/// The texts the fake agents were prompted with, in order.
fn prompts(user: &User) -> Vec<String> {
    user.received_requests("session/prompt")
        .iter()
        .map(|request| {
            request["params"]["prompt"]
                .as_array()
                .unwrap()
                .iter()
                .filter_map(|block| block["text"].as_str())
                .collect()
        })
        .collect()
}

/// Waits until the agent said something holding `text`: what it said.
fn said(user: &User, agent: &str, text: &str) -> String {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        let found = show(user, agent)["events"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|e| e["data"]["text"].as_str().map(str::to_owned))
            .find(|said| said.contains(text));
        if let Some(found) = found {
            return found;
        }
        assert!(Instant::now() < deadline, "the agent never said {text}");
        std::thread::sleep(Duration::from_millis(50));
    }
}

#[test]
fn a_dead_agent_goes_on_in_its_own_session() {
    let user = User::with_fake_agent();
    // Loaded, not resumed: a load is what replays the history the fake agent kept.
    user.fake_script(json!({"resume": false, "turns": [
        {"when": "die", "times": 1, "do": [{"say": "On it."}, {"die": 0}]},
        {"when": "what did I say", "do": [{"recall": true}]}
    ]}));
    project(&user);
    let (id, after) = run(&user, json!({"message": "the colour is teal"}));
    events_until(&user, &id, after, "agent.turn_ended");
    let native = show(&user, &id)["agent"]["native_id"].clone();

    let sent = user
        .call("agent.send", json!({"agent": id, "message": "die now"}))
        .unwrap();
    let died = events_until(&user, &id, sent["after"].as_u64().unwrap(), "agent.died");
    assert_eq!(died.last().unwrap()["data"]["code"], 0);
    user.call(
        "agent.send",
        json!({"agent": id, "message": "what did I say"}),
    )
    .unwrap();

    let recalled = said(&user, &id, "earlier you said");
    assert!(recalled.contains("the colour is teal"), "{recalled}");
    let loaded = user.received_requests("session/load");
    assert_eq!(loaded.len(), 1);
    assert_eq!(loaded[0]["params"]["sessionId"], native);
    assert_eq!(user.received_requests("session/new").len(), 1);
    let agent = show(&user, &id);
    assert_eq!(agent["agent"]["native_id"], native);
    assert_eq!(agent["agent"]["epoch"], 0);
    assert!(
        !agent["events"]
            .as_array()
            .unwrap()
            .iter()
            .any(|e| e["name"] == "agent.replaced")
    );
    let prompts = prompts(&user);
    let told = prompts
        .iter()
        .find(|p| p.contains("[flottille:resume]"))
        .expect("told why it starts again");
    assert!(
        told.contains("Your process died (exit code 0), and your last turn was cut"),
        "{told}"
    );
    assert_eq!(
        prompts
            .iter()
            .filter(|p| p.contains("the colour is teal"))
            .count(),
        1,
        "its first message is not given again: {prompts:?}"
    );
}

#[test]
fn the_agent_is_never_told_about_a_brief() {
    let user = User::with_fake_agent();
    let turns = json!([
        {"when": "die", "times": 1, "do": [{"die": 0}]},
        {"when": "crash", "times": 1, "do": [{"die": 0}]}
    ]);
    user.fake_script(json!({"resume": false, "turns": turns}));
    project(&user);
    let (id, after) = run(&user, json!({"message": "hello"}));
    events_until(&user, &id, after, "agent.turn_ended");
    // It dies and goes on in its session.
    let sent = user
        .call("agent.send", json!({"agent": id, "message": "die now"}))
        .unwrap();
    events_until(
        &user,
        &id,
        sent["after"].as_u64().unwrap(),
        "agent.released",
    );
    let deadline = Instant::now() + Duration::from_secs(20);
    while !(prompts(&user)
        .iter()
        .any(|p| p.contains("last turn was cut"))
        && show(&user, &id)["agent"]["state"] == "idle")
    {
        assert!(Instant::now() < deadline, "{:?}", prompts(&user));
        std::thread::sleep(Duration::from_millis(50));
    }
    let before = prompts(&user).len();
    // It dies again, and its session can no longer be loaded (the next process reads that): a
    // new one starts.
    user.fake_script(
        json!({"resume": false, "load_error": "the session is corrupt", "turns": turns}),
    );
    let sent = user
        .call("agent.send", json!({"agent": id, "message": "crash now"}))
        .unwrap();
    events_until(
        &user,
        &id,
        sent["after"].as_u64().unwrap(),
        "agent.replaced",
    );
    let deadline = Instant::now() + Duration::from_secs(20);
    while !prompts(&user).iter().any(|p| p.contains("session is gone")) {
        assert!(Instant::now() < deadline, "{:?}", prompts(&user));
        std::thread::sleep(Duration::from_millis(50));
    }

    let after_the_death = prompts(&user)[1..].join("\n");
    assert!(
        after_the_death.contains("your last turn was cut"),
        "{after_the_death}"
    );
    // The message that killed it, then the new session's first prompt.
    assert_eq!(prompts(&user).len() - before, 2, "{:?}", prompts(&user));
    // A root's first message is the user's, and said so.
    assert!(
        !after_the_death.to_lowercase().contains("brief"),
        "{after_the_death}"
    );
    assert!(
        after_the_death.contains("[flottille:user]\nhello"),
        "{after_the_death}"
    );
}

#[test]
fn a_login_refused_by_an_agent_that_exits_says_sign_in() {
    let user = User::with_fake_agent();
    user.fake_script(json!({"resume": false, "turns": [
        {"when": "hello", "do": [{"say": "Hi"}]},
        {"when": "die", "do": [{"die": 0}]}
    ]}));
    project(&user);
    let (id, after) = run(&user, json!({"message": "hello"}));
    events_until(&user, &id, after, "agent.turn_ended");
    // Its process dies; the next one refuses the login on `session/load`, then exits.
    user.fake_script(json!({"resume": false,
        "open_error": "Not logged in · Please run /login",
        "exit_after_open_error": 1,
        "turns": [{"when": "die", "do": [{"die": 0}]}]}));
    let died = user
        .call("agent.send", json!({"agent": id, "message": "die now"}))
        .unwrap();

    let deadline = Instant::now() + Duration::from_secs(20);
    while show(&user, &id)["agent"]["state_reason"]
        .as_str()
        .is_none_or(|reason| !reason.contains("sign in again"))
    {
        assert!(
            Instant::now() < deadline,
            "{:?} {}",
            show(&user, &id)["agent"]["state"],
            user.received_requests("session/load").len()
        );
        std::thread::sleep(Duration::from_millis(50));
    }

    let agent = &show(&user, &id)["agent"];
    assert_eq!(agent["state"], "idle", "the session stays: {agent}");
    assert!(
        agent["state_reason"]
            .as_str()
            .unwrap()
            .starts_with("Claude's login expired"),
        "{agent}"
    );
    // The refused login is no death, and nothing starts the agent again before the user writes.
    std::thread::sleep(Duration::from_millis(500));
    assert_eq!(user.received_requests("session/load").len(), 1);
    assert_eq!(show(&user, &id)["agent"]["state"], "idle");

    // What it was given, the note of the death, goes back to the queue instead of being lost.
    let events = user
        .call(
            "agent.show",
            json!({"agent": id, "after": died["after"].as_u64().unwrap()}),
        )
        .unwrap()["events"]
        .as_array()
        .unwrap()
        .clone();
    let resume = events
        .iter()
        .find(|e| e["name"] == "delivery.queued" && e["data"]["kind"] == "resume")
        .unwrap_or_else(|| panic!("the death is told to it: {events:?}"))["data"]["delivery"]
        .clone();
    let given_back = events
        .iter()
        .find(|e| e["name"] == "delivery.given_back")
        .unwrap_or_else(|| panic!("given back: {events:?}"));
    assert!(
        given_back["data"]["deliveries"]
            .as_array()
            .unwrap()
            .contains(&resume),
        "{given_back}"
    );
    let cut = |prompts: &[String]| {
        prompts
            .iter()
            .filter(|p| p.contains("your last turn was cut"))
            .count()
    };
    assert_eq!(cut(&prompts(&user)), 0, "it was refused, not sent");

    // The user writes: the login works again, and the note comes in one prompt, with the message.
    user.fake_script(json!({"resume": false,
        "turns": [{"when": "signed in", "do": [{"say": "Back"}]}]}));
    let before = prompts(&user).len();
    let sent = user
        .call("agent.send", json!({"agent": id, "message": "signed in"}))
        .unwrap();
    events_until(
        &user,
        &id,
        sent["after"].as_u64().unwrap(),
        "agent.turn_ended",
    );
    let later = prompts(&user)[before..].to_vec();
    assert_eq!(later.len(), 1, "{later:?}");
    assert_eq!(cut(&later), 1, "{later:?}");
    assert!(later[0].contains("signed in"), "{later:?}");
}

#[test]
fn a_child_left_by_an_adapter_that_died_does_not_outlive_it() {
    let user = User::with_fake_agent();
    user.fake_script(json!({"turns": [{"when": "die", "do": [{"child": true}, {"die": 3}]}]}));
    project(&user);
    let (id, after) = run(&user, json!({"message": "die now"}));

    events_until(&user, &id, after, "agent.died");

    let child = user
        .received()
        .iter()
        .find_map(|e| e["child"].as_u64())
        .expect("the fake agent started a child");
    let deadline = Instant::now() + Duration::from_secs(10);
    while alive(child) {
        assert!(
            Instant::now() < deadline,
            "the child of the dead adapter still runs (pid {child})"
        );
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn a_daemon_stopping_does_not_leave_the_group_of_an_agent_that_would_not_stop() {
    let user = User::with_fake_agent();
    // Stuck while it opens its session, it never sees the order to stop.
    user.fake_script(json!({"stall": true, "child": true}));
    project(&user);
    let daemon = {
        let (id, after) = run(&user, json!({"message": "hello"}));
        events_until(&user, &id, after, "agent.created");
        user.status()["pid"].as_u64().unwrap()
    };
    let deadline = Instant::now() + Duration::from_secs(10);
    let child = loop {
        if let Some(pid) = user.received().iter().find_map(|e| e["child"].as_u64()) {
            break pid;
        }
        assert!(Instant::now() < deadline, "the fake agent did not start");
        std::thread::sleep(Duration::from_millis(20));
    };
    assert!(alive(child));

    user.run(&["daemon", "stop"]);

    let deadline = Instant::now() + Duration::from_secs(20);
    while alive(daemon) || alive(child) {
        assert!(
            Instant::now() < deadline,
            "the daemon ({daemon}) or the agent's child ({child}) still runs"
        );
        std::thread::sleep(Duration::from_millis(50));
    }
}

#[test]
fn a_model_and_an_effort_are_set_and_checked_and_a_model_not_offered_runs_on_the_default() {
    let user = User::with_fake_agent();
    user.fake_script(json!({"models": ["fake-small", "fake-large"], "efforts": ["low", "high"]}));
    project(&user);

    // Before any session of the provider its models are not known: a model it does not offer
    // is replaced by its default once its session says so, and said (#1076; once known, it is
    // refused at start: `tests/providers.rs`).
    let (missing, missing_after) = run(&user, json!({"message": "hello", "model": "fake-huge"}));
    let replaced = events_until(&user, &missing, missing_after, "agent.turn_ended");
    let (id, after) = run(
        &user,
        json!({"message": "hello", "model": "fake-large", "effort": "high"}),
    );
    events_until(&user, &id, after, "agent.turn_ended");

    let agent = &show(&user, &id)["agent"];
    assert_eq!(agent["chosen"]["model"], "fake-large");
    assert_eq!(agent["taken"]["model"], "fake-large");
    assert_eq!(agent["taken"]["effort"], "high");
    let set: Vec<(String, String)> = user
        .received_requests("session/set_config_option")
        .iter()
        .map(|r| {
            (
                r["params"]["configId"].as_str().unwrap().to_owned(),
                r["params"]["value"].as_str().unwrap().to_owned(),
            )
        })
        .collect();
    assert!(
        set.windows(2).any(|w| w
            == [
                ("model".into(), "fake-large".into()),
                ("effort".into(), "high".into())
            ]),
        "{set:?}"
    );
    let reasons: Vec<&str> = replaced
        .iter()
        .filter(|e| e["name"] == "agent.options_replaced")
        .filter_map(|e| e["data"]["reason"].as_str())
        .collect();
    assert_eq!(
        reasons,
        ["the agent does not offer the model fake-huge: running fake-small, its default"]
    );
    let missing = &show(&user, &missing)["agent"];
    assert_eq!(missing["state"], "idle");
    assert_eq!(missing["chosen"]["model"], "fake-small");
}

#[test]
fn an_agent_in_short_says_the_model_it_took_else_the_one_asked() {
    let user = User::with_fake_agent();
    user.fake_script(json!({"models": ["fake-small", "fake-large"]}));
    project(&user);

    let (asked, after) = run(&user, json!({"message": "hello", "model": "fake-large"}));
    events_until(&user, &asked, after, "agent.turn_ended");
    let (default, after) = run(&user, json!({"message": "hello"}));
    events_until(&user, &default, after, "agent.turn_ended");

    let listed = user.call("agent.list", json!({})).unwrap();
    let model_of = |id: &str| {
        listed["agents"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["id"] == id)
            .map(|a| a["model"].clone())
            .unwrap()
    };
    assert_eq!(model_of(&asked), "fake-large");
    assert_eq!(model_of(&default), "fake-small", "the model the agent took");
    let tree = user.call("agent.tree", json!({"agent": asked})).unwrap();
    assert_eq!(tree["agents"][0]["agent"]["model"], "fake-large");
}

#[test]
fn an_agent_in_a_workspace_works_in_its_folder() {
    let user = User::with_fake_agent();
    project(&user);
    let workspace = user
        .call(
            "workspace.create",
            json!({"project": "app", "name": "login"}),
        )
        .unwrap();

    let (id, after) = run(&user, json!({"message": "hello", "workspace": "login"}));
    events_until(&user, &id, after, "agent.turn_ended");

    assert_eq!(
        user.received_requests("session/new")[0]["params"]["cwd"],
        workspace["folder"]
    );
    assert_eq!(show(&user, &id)["agent"]["workspace"], "login");
    let missing = user
        .call(
            "agent.run",
            json!({"project": "app", "workspace": "nope", "message": "hi"}),
        )
        .unwrap_err();
    assert_eq!(missing.0, "not-found");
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

#[test]
fn orphan_processes_are_killed_at_daemon_start() {
    let user = User::with_fake_agent();
    user.fake_script(json!({"linger": true}));
    project(&user);
    let (id, after) = run(&user, json!({"message": "hello"}));
    events_until(&user, &id, after, "agent.turn_ended");
    let fake = user
        .received()
        .iter()
        .find(|e| e["started"] == true)
        .unwrap()["pid"]
        .as_u64()
        .unwrap();
    let daemon = user.status()["pid"].as_u64().unwrap();

    // A crash: the daemon goes without stopping its agents, which linger.
    // SAFETY: kill has no memory precondition.
    unsafe { libc::kill(daemon as i32, libc::SIGKILL) };
    let deadline = Instant::now() + Duration::from_secs(10);
    while alive(daemon) {
        assert!(Instant::now() < deadline, "the daemon did not die");
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(alive(fake), "the fake agent lingers as an orphan");
    user.status();

    let deadline = Instant::now() + Duration::from_secs(10);
    while alive(fake) {
        assert!(Instant::now() < deadline, "the orphan was not killed");
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn agent_show_prints_the_conversation() {
    let user = User::with_fake_agent();
    user.fake_script(json!({"turns": [{"when": "hello", "do": [{"say": "Hello there!"}]}]}));
    project(&user);
    let (id, after) = run(&user, json!({"message": "hello"}));
    events_until(&user, &id, after, "agent.turn_ended");

    let output = user.run(&["agent", "show", &id]);

    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(output.status.success(), "{stdout}");
    assert!(stdout.contains("app"), "{stdout}");
    assert!(stdout.contains("hello"), "{stdout}");
    assert!(stdout.contains("Hello there!"), "{stdout}");
    let json: Value =
        serde_json::from_slice(&user.run(&["agent", "show", &id, "--json"]).stdout).unwrap();
    assert_eq!(json["agent"]["id"], id.as_str());
}

#[test]
fn agent_send_answers_with_the_id_of_the_delivery_it_stored() {
    let user = User::with_fake_agent();
    project(&user);
    let (agent, first) = run(&user, json!({"message": "hello"}));
    events_until(&user, &agent, first, "agent.turn_ended");

    let sent = user
        .call("agent.send", json!({"agent": agent, "message": "again"}))
        .unwrap();
    let again = user
        .call(
            "agent.send",
            json!({"agent": agent, "message": "and again"}),
        )
        .unwrap();

    let after = sent["after"].as_u64().unwrap();
    // Both are stored by the time their answers came.
    let shown = user
        .call("agent.show", json!({"agent": agent, "after": after}))
        .unwrap();
    let queued: Vec<&Value> = shown["events"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|e| e["name"] == "delivery.queued")
        .collect();
    assert_eq!(queued.len(), 2, "{queued:?}");
    assert!(sent["delivery"].is_string(), "a delivery id: {sent}");
    assert_ne!(sent["delivery"], again["delivery"], "one per message");
    assert_eq!(queued[0]["data"]["delivery"], sent["delivery"]);
    assert_eq!(queued[0]["data"]["kind"], "user");
    assert_eq!(queued[1]["data"]["delivery"], again["delivery"]);
}

#[test]
fn agent_show_pages_from_either_end_and_says_when_more_remain() {
    let user = User::with_fake_agent();
    let says: Vec<Value> = (0..1200).map(|n| json!({"say": format!("{n} ")})).collect();
    user.fake_script(json!({"turns": [{"when": "talk", "do": says}]}));
    project(&user);
    let (id, after) = run(&user, json!({"message": "talk"}));
    events_until(&user, &id, after, "agent.turn_ended");
    let page = |params: Value| {
        let mut params = params;
        params["agent"] = id.clone().into();
        let shown = user.call("agent.show", params).unwrap();
        let seqs: Vec<u64> = shown["events"]
            .as_array()
            .unwrap()
            .iter()
            .map(|e| e["seq"].as_u64().unwrap())
            .collect();
        (seqs, shown["more"].clone())
    };

    let (first, more) = page(json!({}));
    assert_eq!(
        (first.len(), more),
        (1000, json!(true)),
        "newer ones remain"
    );
    let (rest, more) = page(json!({"after": first.last()}));
    assert_eq!(more, json!(false));
    let all: Vec<u64> = first.iter().chain(&rest).copied().collect();
    assert!(all.len() > 1100);
    assert!(all.windows(2).all(|w| w[0] < w[1]), "oldest first");

    let (last, more) = page(json!({"before": u64::MAX}));
    assert_eq!(more, json!(true), "older ones remain");
    assert_eq!(
        last,
        all[all.len() - 1000..],
        "the newest page, oldest first"
    );
    let (earlier, more) = page(json!({"before": last[0]}));
    assert_eq!(more, json!(false));
    assert_eq!(earlier, all[..all.len() - 1000]);
}

#[test]
fn a_page_with_an_event_that_cannot_be_read_still_says_more_remain() {
    let user = User::with_fake_agent();
    let says: Vec<Value> = (0..1200).map(|n| json!({"say": format!("{n} ")})).collect();
    user.fake_script(json!({"turns": [{"when": "talk", "do": says}]}));
    project(&user);
    let (id, after) = run(&user, json!({"message": "talk"}));
    events_until(&user, &id, after, "agent.turn_ended");
    let page = |params: Value| {
        let mut params = params;
        params["agent"] = id.clone().into();
        let shown = user.call("agent.show", params).unwrap();
        let seqs: Vec<u64> = shown["events"]
            .as_array()
            .unwrap()
            .iter()
            .map(|e| e["seq"].as_u64().unwrap())
            .collect();
        (seqs, shown["more"].clone())
    };
    let (first, _) = page(json!({}));
    let (rest, _) = page(json!({"after": first.last()}));
    let store = rusqlite::Connection::open(user.path("state/flottille/flottille.db")).unwrap();
    store
        .busy_timeout(std::time::Duration::from_secs(10))
        .unwrap();
    let broken = |up_to: u64, from: u64| {
        store
            .execute(
                "UPDATE events SET data = 'not json' WHERE seq IN \
                 (SELECT seq FROM agent_events WHERE agent = ?1 AND seq BETWEEN ?2 AND ?3)",
                rusqlite::params![id, from, up_to],
            )
            .unwrap();
    };

    // One of a full page, read from either end.
    broken(first[500], first[500]);
    let (read, more) = page(json!({}));
    assert_eq!((read.len(), more), (999, json!(true)), "newer ones remain");
    let (read, more) = page(json!({"before": u64::MAX}));
    assert_eq!((read.len(), more), (999, json!(true)), "older ones remain");

    // A whole page: the next one is read.
    broken(first[999], first[0]);
    let (read, more) = page(json!({}));
    assert_eq!((read, more), (rest.clone(), json!(false)));
    broken(*rest.last().unwrap(), first[1]);
    store
        .execute(
            "UPDATE events SET data = '{}' WHERE seq = ?1",
            rusqlite::params![first[0]],
        )
        .unwrap();
    let (read, more) = page(json!({"before": u64::MAX}));
    assert_eq!((read, more), (vec![first[0]], json!(false)));
}

// Ending and resuming a root (#109): a root the user stopped keeps its session, and `agent.resume`
// opens it again, as a released agent's process does.

fn in_short(user: &User, agent: &str) -> Value {
    user.call("agent.list", json!({})).unwrap()["agents"]
        .as_array()
        .unwrap()
        .iter()
        .find(|a| a["id"] == agent)
        .cloned()
        .unwrap()
}

#[test]
fn an_ended_root_resumes_its_own_session_and_takes_messages_again() {
    let user = User::with_fake_agent();
    user.fake_script(json!({"turns": [{"when": "recall", "do": [{"recall": true}]}]}));
    project(&user);
    let (id, after) = run(&user, json!({"message": "hello"}));
    events_until(&user, &id, after, "agent.turn_ended");
    let before = show(&user, &id)["agent"].clone();
    user.call("agent.stop", json!({"agent": id})).unwrap();
    assert_eq!(in_short(&user, &id)["resumable"], true);
    let refused = user
        .call("agent.send", json!({"agent": id, "message": "recall"}))
        .unwrap_err();
    assert_eq!(refused.0, "refused");

    let resumed = user.resume(&id);

    let agent = &resumed["agent"];
    assert_eq!(agent["state"], "idle");
    assert_eq!(agent["state_reason"], Value::Null);
    assert_eq!(agent["ended_at"], Value::Null);
    assert_eq!(agent["native_id"], before["native_id"], "its own session");
    assert_eq!(
        agent["epoch"], before["epoch"],
        "the same session, not a new one"
    );
    assert_eq!(in_short(&user, &id)["resumable"], false, "it runs");
    let sent = user
        .call("agent.send", json!({"agent": id, "message": "recall"}))
        .unwrap();
    let events = events_until(
        &user,
        &id,
        sent["after"].as_u64().unwrap(),
        "agent.turn_ended",
    );
    let started = events
        .iter()
        .find(|e| e["name"] == "agent.started")
        .unwrap();
    assert_eq!(started["data"]["opened"], "resumed");
    let resumes = user.received_requests("session/resume");
    assert_eq!(resumes.len(), 1);
    assert_eq!(resumes[0]["params"]["sessionId"], before["native_id"]);
    let said: String = events
        .iter()
        .filter(|e| e["name"] == "agent.message")
        .filter_map(|e| e["data"]["text"].as_str())
        .collect();
    assert!(
        said.starts_with("earlier you said:") && said.contains("hello"),
        "the session kept its history: {said}"
    );
    let resumed_events: Vec<Value> = show(&user, &id)["events"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|e| e["name"] == "agent.resumed")
        .cloned()
        .collect();
    assert_eq!(resumed_events.len(), 1);
}

#[test]
fn an_ended_root_whose_agent_loads_is_resumed_through_a_load() {
    let user = User::with_fake_agent();
    user.fake_script(json!({"resume": false}));
    project(&user);
    let (id, after) = run(&user, json!({"message": "hello"}));
    events_until(&user, &id, after, "agent.turn_ended");
    user.call("agent.stop", json!({"agent": id})).unwrap();
    assert_eq!(in_short(&user, &id)["resumable"], true);

    user.resume(&id);
    let sent = user
        .call("agent.send", json!({"agent": id, "message": "again"}))
        .unwrap();

    let events = events_until(
        &user,
        &id,
        sent["after"].as_u64().unwrap(),
        "agent.turn_ended",
    );
    let started = events
        .iter()
        .find(|e| e["name"] == "agent.started")
        .unwrap();
    assert_eq!(started["data"]["opened"], "loaded");
}

#[test]
fn an_ended_root_whose_agent_can_neither_resume_nor_load_is_not_resumable() {
    let user = User::with_fake_agent();
    user.fake_script(json!({"resume": false, "load": false}));
    project(&user);
    let (id, after) = run(&user, json!({"message": "hello"}));
    events_until(&user, &id, after, "agent.turn_ended");
    user.call("agent.stop", json!({"agent": id})).unwrap();

    assert_eq!(in_short(&user, &id)["resumable"], false);
    let refused = user.call("agent.resume", json!({"agent": id})).unwrap_err();
    assert_eq!(refused.0, "refused");
    assert!(refused.1.contains("cannot resume"), "{}", refused.1);
    assert_eq!(show(&user, &id)["agent"]["state"], "ended");
}

#[test]
fn an_agent_that_did_not_end_is_not_resumed() {
    let user = User::with_fake_agent();
    project(&user);
    let (id, after) = run(&user, json!({"message": "hello"}));
    events_until(&user, &id, after, "agent.turn_ended");

    assert_eq!(in_short(&user, &id)["resumable"], false);
    let refused = user.call("agent.resume", json!({"agent": id})).unwrap_err();
    assert_eq!(refused.0, "refused");
    assert!(refused.1.contains("has not ended"), "{}", refused.1);
}

#[test]
fn resume_is_refused_while_the_stopped_process_is_still_stopping() {
    // An agent slow to stop: deaf to SIGTERM and running on once its input closes, it is killed
    // 2 s after the stop.
    let user = User::with_fake_agent();
    let slow = user.path("slow-agent");
    std::fs::write(
        &slow,
        format!(
            "#!/bin/sh\ntrap '' TERM\nexec '{}' \"$@\"\n",
            common::fake_agent().display()
        ),
    )
    .unwrap();
    std::fs::set_permissions(&slow, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
    let user = user.with_env("FLOTTILLE_AGENT_COMMAND", slow.to_str().unwrap());
    user.fake_script(json!({"linger": true}));
    project(&user);
    let (id, after) = run(&user, json!({"message": "hello"}));
    events_until(&user, &id, after, "agent.turn_ended");
    user.call("agent.stop", json!({"agent": id})).unwrap();

    let refused = user.call("agent.resume", json!({"agent": id})).unwrap_err();

    assert_eq!(refused.0, "refused");
    assert!(
        refused.1.contains("still stopping, try again in a moment"),
        "{}",
        refused.1
    );
    let listed = in_short(&user, &id);
    assert_eq!(
        (listed["resumable"].clone(), listed["stopping"].clone()),
        (json!(true), json!(true))
    );
    let released = events_until(&user, &id, after, "agent.released");
    assert_eq!(released.last().unwrap()["data"]["reason"], "stopped");
    assert_eq!(in_short(&user, &id)["stopping"], false);
    user.call("agent.resume", json!({"agent": id})).unwrap();
    let sent = user
        .call("agent.send", json!({"agent": id, "message": "again"}))
        .unwrap();
    let events = events_until(
        &user,
        &id,
        sent["after"].as_u64().unwrap(),
        "agent.turn_ended",
    );
    let started = events
        .iter()
        .find(|e| e["name"] == "agent.started")
        .unwrap();
    assert_eq!(started["data"]["opened"], "resumed");
}

#[test]
fn resume_is_refused_when_the_project_is_gone() {
    let user = User::with_fake_agent();
    project(&user);
    let (id, after) = run(&user, json!({"message": "hello"}));
    events_until(&user, &id, after, "agent.turn_ended");
    user.call("agent.stop", json!({"agent": id})).unwrap();
    events_until(&user, &id, after, "agent.released");
    assert_eq!(in_short(&user, &id)["resumable"], true);

    user.call("project.remove", json!({"name": "app"})).unwrap();

    assert_eq!(in_short(&user, &id)["resumable"], false);
    let refused = user.call("agent.resume", json!({"agent": id})).unwrap_err();
    assert_eq!(refused.0, "refused");
    assert!(refused.1.contains("its project is gone"), "{}", refused.1);
}

#[test]
fn resume_is_refused_when_the_workspace_is_gone_even_made_again_under_its_name() {
    let user = User::with_fake_agent();
    project(&user);
    let workspace = json!({"project": "app", "name": "login"});
    user.call("workspace.create", workspace.clone()).unwrap();
    let (id, after) = run(&user, json!({"message": "hello", "workspace": "login"}));
    events_until(&user, &id, after, "agent.turn_ended");
    user.call("agent.stop", json!({"agent": id})).unwrap();
    events_until(&user, &id, after, "agent.released");
    assert_eq!(in_short(&user, &id)["resumable"], true);

    user.call("workspace.remove", workspace.clone()).unwrap();
    assert_eq!(in_short(&user, &id)["resumable"], false);
    // Its branch stays in the repository: the new one takes another.
    let again = json!({"project": "app", "name": "login", "branch": "app/login-again"});
    user.call("workspace.create", again).unwrap();

    assert_eq!(
        in_short(&user, &id)["resumable"],
        false,
        "another workspace"
    );
    let refused = user.call("agent.resume", json!({"agent": id})).unwrap_err();
    assert_eq!(refused.0, "refused");
    assert!(refused.1.contains("its workspace is gone"), "{}", refused.1);
}

#[test]
fn a_resumed_root_reads_first_that_the_user_stopped_it_and_which_requests_were_cancelled() {
    let user = User::with_fake_agent();
    user.fake_script(json!({"turns": [
        {"when": "secret", "do": [{"mcp": {"tool": "fs_read", "arguments": {"path": ".env"}}}]}
    ]}));
    let folder = project(&user);
    std::fs::write(folder.join(".env"), "TOKEN=x\n").unwrap();
    let (id, after) = run(&user, json!({"message": "read the secret"}));
    events_until(&user, &id, after, "agent.turn_ended");
    let held = user.call("approval.list", json!({})).unwrap()["requests"].clone();
    let number = held[0]["number"]
        .as_u64()
        .expect("a request held for the user");
    user.call("agent.stop", json!({"agent": id})).unwrap();

    user.resume(&id);
    let sent = user
        .call("agent.send", json!({"agent": id, "message": "go on"}))
        .unwrap();
    events_until(
        &user,
        &id,
        sent["after"].as_u64().unwrap(),
        "agent.turn_ended",
    );

    let prompts = user.received_requests("session/prompt");
    let last = prompts.last().unwrap()["params"]["prompt"][0]["text"]
        .as_str()
        .unwrap()
        .to_owned();
    assert!(last.starts_with("[flottille:resume]"), "{last}");
    assert!(last.contains("The user stopped you"), "{last}");
    assert!(last.contains(&format!("#{number} (fs_read)")), "{last}");
    assert!(last.contains("go on"), "{last}");
    assert_eq!(
        user.received_requests("session/prompt").len(),
        2,
        "the resume woke nothing"
    );
}
