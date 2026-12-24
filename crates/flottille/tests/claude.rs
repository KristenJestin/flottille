//! The scenarios of agents run over ACP, end to end: the daemon starts Flottille's Claude bridge,
//! which drives the fake `claude` (`crates/flottille-fake-claude`). No real agent ever runs here.

use crate::common;

use std::os::unix::fs::DirBuilderExt;
use std::path::PathBuf;

use common::User;
use serde_json::{Value, json};

/// A project `app` over a throwaway repository with one commit.
fn project(user: &User) -> PathBuf {
    let folder = user.path("work/app");
    user.git_init(&folder);
    std::fs::write(folder.join("README.md"), "app\n").unwrap();
    user.git(&folder, &["add", "."]);
    user.git(&folder, &["commit", "--quiet", "-m", "start"]);
    user.call("project.add", json!({"folder": folder, "name": "app"}))
        .unwrap();
    folder
}

fn run(user: &User, message: &str) -> (String, u64) {
    let answer = user
        .call("agent.run", json!({"project": "app", "message": message}))
        .unwrap();
    (
        answer["agent"]["id"].as_str().unwrap().to_owned(),
        answer["after"].as_u64().unwrap(),
    )
}

fn of(agent: &str) -> impl Fn(&Value) -> bool + '_ {
    move |event: &Value| event["data"]["agent"] == agent
}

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

fn argv(start: &Value) -> Vec<&str> {
    start["argv"]
        .as_array()
        .unwrap()
        .iter()
        .map(|a| a.as_str().unwrap())
        .collect()
}

#[test]
fn through_the_bridge_a_session_is_opened_and_a_prompt_gets_its_reply() {
    let user = User::with_fake_claude();
    user.claude_script(json!({"turns": [{"when": "hello", "do": [
        {"think": "a greeting"},
        {"say": "Hello", "message": "msg_a"}, {"say": " there!", "message": "msg_a"}
    ]}]}));
    let folder = project(&user);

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
    let agent = &shown["agent"];
    assert_eq!(agent["state"], "idle");
    let events: Vec<Value> = shown["events"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|e| !e["name"].as_str().unwrap().starts_with("delivery."))
        .cloned()
        .collect();
    let names = names(&events);
    assert_eq!(
        names[..6],
        [
            "agent.created",
            "agent.started",
            "agent.prompted",
            "agent.thought",
            // The thought is a message of the model: the context in use is said after it.
            "agent.usage",
            "agent.message",
        ]
    );
    assert_eq!(names.last(), Some(&"agent.turn_ended"));
    assert!(names.contains(&"agent.usage"), "{names:?}");
    assert_eq!(events[1]["data"]["opened"], "new");
    // Its two pieces, short enough to be held back whole until the message ends.
    assert_eq!(events[5]["data"]["text"], "Hello there!");
    assert_eq!(events.last().unwrap()["data"]["stop_reason"], "end_turn");
    // The session the daemon knows is the one `claude` was started on, in the project's folder.
    let start = &user.claude_starts()[0];
    let native = agent["native_id"].as_str().unwrap();
    assert!(argv(start).contains(&format!("--session-id={native}").as_str()));
    assert_eq!(start["cwd"], folder.to_str().unwrap());
    let config = &start["mcp_config"]["mcpServers"]["flottille"];
    assert_eq!(config["type"], "http");
    assert!(
        config["headers"]["Authorization"]
            .as_str()
            .unwrap()
            .starts_with("Bearer ")
    );
    let tools = argv(start)
        .into_iter()
        .find_map(|a| a.strip_prefix("--allowedTools="))
        .unwrap()
        .split(',')
        .map(str::to_owned)
        .collect::<Vec<_>>();
    assert_eq!(json!(tools), agent["tools"]);
}

#[test]
fn through_the_bridge_claude_gets_the_sign_in_and_none_of_the_daemon_s_secrets_or_settings() {
    let user = User::with_fake_claude()
        .with_env("GH_TOKEN", "forge-secret-1")
        .with_env("DEPLOY_PASSWORD", "forge-secret-2")
        .with_env("ANTHROPIC_MODEL", "some-model")
        .with_env("CLAUDE_CODE_PROMPT_CACHE_TTL", "5m")
        .with_env("FORCE_PROMPT_CACHING_5M", "1")
        .with_env("ANTHROPIC_API_KEY", "sign-in-key")
        .with_env("HTTPS_PROXY", "http://proxy.invalid:3128");
    project(&user);

    let (id, after) = run(&user, "hello");
    events_until(&user, &id, after, "agent.turn_ended");

    let env = &user.claude_starts()[0]["env"];
    for gone in [
        "GH_TOKEN",
        "DEPLOY_PASSWORD",
        "ANTHROPIC_MODEL",
        "CLAUDE_CODE_PROMPT_CACHE_TTL",
        "FORCE_PROMPT_CACHING_5M",
    ] {
        assert!(env.get(gone).is_none(), "{gone} reached claude");
    }
    assert_eq!(env["ANTHROPIC_API_KEY"], "sign-in-key");
    assert_eq!(env["HTTPS_PROXY"], "http://proxy.invalid:3128");
    assert_eq!(env["CLAUDE_CODE_DISABLE_AUTO_MEMORY"], "1");
}

#[test]
fn through_the_bridge_a_second_prompt_after_the_idle_release_resumes_the_session() {
    let user = User::with_fake_claude().with_env("FLOTTILLE_IDLE_RELEASE_MS", "300");
    user.claude_script(json!({"turns": [{"when": "again", "do": [{"say": "Back."}]}]}));
    project(&user);
    let (id, after) = run(&user, "hello");
    events_until(&user, &id, after, "agent.released");

    let resent = user
        .call("agent.send", json!({"agent": id, "message": "again"}))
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
    assert_eq!(started["data"]["opened"], "resumed");
    assert!(second.iter().any(|e| e["data"]["text"] == "Back."));
    let native = show(&user, &id)["agent"]["native_id"]
        .as_str()
        .unwrap()
        .to_owned();
    let starts = user.claude_starts();
    assert_eq!(starts.len(), 2);
    assert!(argv(&starts[1]).contains(&format!("--resume={native}").as_str()));
}

#[test]
fn through_the_bridge_a_load_replays_history_that_is_not_recorded_again() {
    let user = User::with_fake_claude()
        .with_env("FLOTTILLE_IDLE_RELEASE_MS", "300")
        .with_env("FLOTTILLE_BRIDGE_NO_RESUME", "1");
    user.claude_script(json!({"turns": [
        {"when": "hello", "do": [{"say": "Hello!"}]},
        {"when": "quiet", "do": []}
    ]}));
    project(&user);
    let (id, after) = run(&user, "hello");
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
    assert_eq!(
        show(&user, &id)["agent"]["active_at"].as_u64().unwrap(),
        active,
        "the replay is no sign of activity"
    );
}

#[test]
fn through_the_bridge_a_cancel_ends_the_turn_with_cancelled() {
    let user = User::with_fake_claude();
    user.claude_script(
        // Long enough for its start to be shown before the turn ends.
        json!({"turns": [{"when": "long", "do": [{"say": "Working on it. ".repeat(20)}, {"hang": true}]}]}),
    );
    project(&user);
    let (id, after) = run(&user, "a long task");
    events_until(&user, &id, after, "agent.message");

    let cancelled = user.call("agent.cancel", json!({"agent": id})).unwrap();

    assert_eq!(cancelled["cancelled"], true);
    let events = events_until(&user, &id, after, "agent.turn_ended");
    assert_eq!(events.last().unwrap()["data"]["stop_reason"], "cancelled");
    assert_eq!(show(&user, &id)["agent"]["state"], "idle");
}

#[test]
fn through_the_bridge_a_permission_request_for_a_tool_that_is_not_flottille_s_is_refused() {
    let user = User::with_fake_claude();
    user.claude_script(json!({"turns": [{"when": "ask", "do": [
        {"permission": {"tool": "Bash", "input": {"command": "ls"}}},
        {"permission": {"tool": "mcp__flottille__fs_list", "input": {"path": "."}}},
        {"permission": {"tool": "mcp__other__fs_list", "input": {}}}
    ]}]}));
    project(&user);
    let (id, after) = run(&user, "ask");

    let events = events_until(&user, &id, after, "agent.turn_ended");

    let behaviours: Vec<Value> = user
        .claude_received()
        .into_iter()
        .filter_map(|e| e.get("permission").cloned())
        .map(|answer| answer["response"]["behavior"].clone())
        .collect();
    assert_eq!(behaviours, [json!("deny"), json!("allow"), json!("deny")]);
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
fn through_the_bridge_a_death_of_claude_is_the_agent_s_death() {
    let user = User::with_fake_claude();
    user.claude_script(json!({"turns": [{"when": "die", "do": [{"say": "Bye"}, {"die": 3}]}]}));
    project(&user);
    let (id, after) = run(&user, "die now");

    let events = events_until(&user, &id, after, "agent.failed");

    let died: Vec<&Value> = events
        .iter()
        .filter(|e| e["name"] == "agent.died")
        .collect();
    assert_eq!(died.len(), 3);
    assert_eq!(died[0]["data"]["code"], 3);
    assert_eq!(died[0]["data"]["during_turn"], true);
    let agent = &show(&user, &id)["agent"];
    assert_eq!(agent["state"], "failed");
    assert!(
        agent["state_reason"]
            .as_str()
            .unwrap()
            .contains("exit code 3")
    );
}

#[test]
fn through_the_bridge_a_provider_limit_is_reported_and_the_agent_lives_on() {
    let user = User::with_fake_claude();
    user.claude_script(json!({"turns": [{"when": "work", "do": [{"limit": "five_hour"}]}]}));
    project(&user);
    let (id, after) = run(&user, "work");

    let events = events_until(&user, &id, after, "agent.turn_ended");

    let limit = events
        .iter()
        .find(|e| e["name"] == "agent.provider_limit")
        .expect("an agent.provider_limit");
    assert!(
        limit["data"]["message"]
            .as_str()
            .unwrap()
            .contains("hit your limit"),
        "{limit}"
    );
    assert_eq!(events.last().unwrap()["data"]["stop_reason"], "end_turn");
    assert_eq!(show(&user, &id)["agent"]["state"], "idle");
}

#[test]
fn through_the_bridge_a_provider_error_is_reported_and_the_agent_lives_on() {
    let user = User::with_fake_claude();
    user.claude_script(
        json!({"turns": [{"when": "work", "do": [], "error": "API Error: 500 the provider failed"}]}),
    );
    project(&user);
    let (id, after) = run(&user, "work");

    let events = events_until(&user, &id, after, "agent.turn_ended");

    let error = events
        .iter()
        .find(|e| e["name"] == "agent.provider_error")
        .expect("an agent.provider_error");
    assert!(
        error["data"]["message"]
            .as_str()
            .unwrap()
            .contains("the provider failed"),
        "{error}"
    );
    assert_eq!(show(&user, &id)["agent"]["state"], "idle");
}

#[test]
fn through_the_bridge_an_agent_takes_the_model_and_the_effort_asked() {
    let user = User::with_fake_claude();
    project(&user);
    let answer = user
        .call(
            "agent.start",
            json!({"project": "app", "message": "hello", "model": "fable", "effort": "max"}),
        )
        .unwrap();
    let id = answer["agent"]["id"].as_str().unwrap().to_owned();

    events_until(
        &user,
        &id,
        answer["after"].as_u64().unwrap(),
        "agent.turn_ended",
    );

    let taken = &show(&user, &id)["agent"]["taken"];
    assert_eq!(taken["model"], "fable");
    assert_eq!(taken["effort"], "max");
    let asked: Vec<Value> = user
        .claude_received()
        .into_iter()
        .filter_map(|e| e.get("received").cloned())
        .filter(|m| m["type"] == "control_request")
        .map(|m| m["request"].clone())
        .filter(|r| r["subtype"] != "initialize")
        .collect();
    assert_eq!(
        asked,
        [
            json!({"subtype": "set_model", "model": "fable"}),
            json!({"subtype": "apply_flag_settings", "settings": {"effortLevel": "max"}})
        ]
    );
}

#[test]
fn through_the_bridge_claude_s_models_are_listed_by_their_names_once_a_session_opened() {
    let user = User::with_fake_claude();
    project(&user);
    let (id, after) = run(&user, "hello");
    events_until(&user, &id, after, "agent.turn_ended");

    let listed = user.call("provider.list", Value::Null).unwrap();
    let claude = listed["providers"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["name"] == "claude")
        .unwrap()
        .clone();
    let models = claude["models"].as_array().unwrap();
    let named: Vec<(&str, &str)> = models
        .iter()
        .map(|m| (m["id"].as_str().unwrap(), m["name"].as_str().unwrap()))
        .collect();
    assert_eq!(
        named,
        [("default", "Fable"), ("fable", "Fable"), ("haiku", "Haiku")]
    );
    assert_eq!(claude["models_outdated"], false);
}

#[test]
fn through_the_bridge_claude_s_default_alias_is_listed_as_the_model_it_stands_for() {
    let user = User::with_fake_claude();
    project(&user);
    let (id, after) = run(&user, "hello");
    events_until(&user, &id, after, "agent.turn_ended");

    let listed = user.call("provider.list", Value::Null).unwrap();
    let claude = listed["providers"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["name"] == "claude")
        .unwrap()
        .clone();
    let models = claude["models"].as_array().unwrap();
    // The alias stays listed, `--model default` is still offered, but it is not the default:
    // the model it stands for is, and, the session being set on it by its name, with its own
    // efforts.
    assert_eq!(models[0]["id"], "default");
    assert_eq!(models[0]["stands_for"], "fable");
    assert_eq!(models[0].get("default"), None);
    assert_eq!(models[1]["id"], "fable");
    assert_eq!(models[1]["default"], true);
    assert_eq!(
        models[1]["efforts"],
        json!(["default", "low", "medium", "high", "xhigh", "max"])
    );
    // Claude does not say which effort it runs with when none is asked.
    assert!(
        models.iter().all(|m| m.get("default_effort").is_none()),
        "{models:?}"
    );
    // The agent is said to run on the model, not on the alias.
    assert_eq!(show(&user, &id)["agent"]["taken"]["model"], "fable");
}

/// The control requests the bridge sent `claude` after `initialize`.
fn asked(user: &User) -> Vec<Value> {
    user.claude_received()
        .into_iter()
        .filter_map(|e| e.get("received").cloned())
        .filter(|m| m["type"] == "control_request")
        .map(|m| m["request"].clone())
        .filter(|r| r["subtype"] != "initialize")
        .collect()
}

/// The provider `claude` as `provider.list` gives it.
fn listed_claude(user: &User) -> Value {
    let listed = user.call("provider.list", Value::Null).unwrap();
    listed["providers"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["name"] == "claude")
        .unwrap()
        .clone()
}

/// The models of `claude` 2.1.295's answer to `initialize` for a subscriber whose default is the
/// 1M-context model, as its source builds them (`Ore`): each row's `resolvedModel` is the row's
/// value resolved (`Dt`), the `default` row's the default setting resolved (`Dt(B_())`), and for a
/// subscriber that setting is the model with its `[1m]` suffix (`Pv`: `YB(cg())`), while the `opus`
/// row resolves to the model alone. The description names the model with its context (`Mi`:
/// "Use the default model (currently …)"); the rows are named as the model catalogue names them.
fn subscriber_models() -> Value {
    let efforts = json!(["low", "medium", "high", "xhigh", "max"]);
    json!([
        {"value": "default", "resolvedModel": "claude-opus-5-5[1m]",
            "displayName": "Default (recommended)",
            "description": "Use the default model (currently Opus 5.5 (1M context))",
            "supportsEffort": true, "supportedEffortLevels": efforts},
        {"value": "fable", "resolvedModel": "claude-fable-5", "displayName": "Claude Fable 5",
            "description": "Most capable for your hardest and longest-running tasks",
            "supportsEffort": true, "supportedEffortLevels": efforts},
        {"value": "opus", "resolvedModel": "claude-opus-5-5", "displayName": "Claude Opus 5.5",
            "description": "Best for everyday, complex tasks",
            "supportsEffort": true, "supportedEffortLevels": efforts},
        {"value": "haiku", "resolvedModel": "claude-haiku-5-5", "displayName": "Claude Haiku 5.5",
            "description": "Fastest for quick answers"}
    ])
}

#[test]
fn claudes_default_alias_is_shown_and_applied_as_its_model() {
    let user = User::with_fake_claude();
    user.claude_script(json!({ "models": subscriber_models() }));
    project(&user);
    let (id, after) = run(&user, "hello");
    events_until(&user, &id, after, "agent.turn_ended");

    // Its `default` resolves to the 1M-context model, which no row resolves to: the bare `opus`
    // row runs the standard context, a smaller model. The default is applied by its own value
    // and shown by the model its description names.
    let claude = listed_claude(&user);
    let models = claude["models"].as_array().unwrap();
    let defaults: Vec<&Value> = models.iter().filter(|m| m["default"] == true).collect();
    assert_eq!(defaults.len(), 1, "{models:?}");
    assert_eq!(defaults[0]["id"], "default");
    assert_eq!(defaults[0]["name"], "Opus 5.5 (1M context)");
    assert_eq!(defaults[0].get("stands_for"), None, "{models:?}");
    // The session is started on the default by its value, and the effort it runs with: Claude
    // does not say one, so the middle of the levels the model offers.
    assert_eq!(
        asked(&user),
        [
            json!({"subtype": "set_model"}),
            json!({"subtype": "apply_flag_settings", "settings": {"effortLevel": "high"}})
        ]
    );
    let taken = &show(&user, &id)["agent"]["taken"];
    assert_eq!(taken["model"], "default");
    assert_eq!(taken["effort"], "high");
}

#[test]
fn a_provider_with_no_usable_default_gets_its_first_model_applied() {
    let user = User::with_fake_claude();
    // Its `default` resolves to nothing listed, and its description names no model.
    user.claude_script(json!({ "models": [
        {"value": "default", "displayName": "Default (recommended)",
            "description": "The model Claude Code picks"},
        {"value": "haiku", "resolvedModel": "claude-haiku-5", "displayName": "Haiku",
            "description": "h"},
        {"value": "fable", "resolvedModel": "claude-fable-5", "displayName": "Fable",
            "description": "f"}
    ]}));
    project(&user);
    let (id, after) = run(&user, "hello");
    events_until(&user, &id, after, "agent.turn_ended");

    let claude = listed_claude(&user);
    let models = claude["models"].as_array().unwrap();
    let defaults: Vec<&Value> = models.iter().filter(|m| m["default"] == true).collect();
    assert_eq!(defaults.len(), 1, "{models:?}");
    assert_eq!(defaults[0]["id"], "haiku");
    assert_eq!(
        asked(&user),
        [json!({"subtype": "set_model", "model": "haiku"})]
    );
    assert_eq!(show(&user, &id)["agent"]["taken"]["model"], "haiku");
}

#[test]
fn a_model_keeps_its_own_efforts_after_a_default_session() {
    let user = User::with_fake_claude();
    project(&user);
    // A session on the model itself records its efforts, `max` among them.
    let answer = user
        .call(
            "agent.start",
            json!({"project": "app", "message": "hello", "model": "fable"}),
        )
        .unwrap();
    let id = answer["agent"]["id"].as_str().unwrap().to_owned();
    events_until(
        &user,
        &id,
        answer["after"].as_u64().unwrap(),
        "agent.turn_ended",
    );
    // Then a session on the provider's default, whose alias lists fewer efforts.
    let (id, after) = run(&user, "again");
    events_until(&user, &id, after, "agent.turn_ended");

    let listed = user.call("provider.list", Value::Null).unwrap();
    let claude = listed["providers"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["name"] == "claude")
        .unwrap()
        .clone();
    let models = claude["models"].as_array().unwrap();
    let fable = models.iter().find(|m| m["id"] == "fable").unwrap();
    assert!(
        fable["efforts"].as_array().unwrap().contains(&json!("max")),
        "{fable:?}"
    );
    // The alias keeps its own list.
    let alias = models.iter().find(|m| m["id"] == "default").unwrap();
    assert!(!alias["efforts"].as_array().unwrap().contains(&json!("max")));
    // So the model can still be asked with `max`.
    let answer = user
        .call(
            "agent.start",
            json!({"project": "app", "message": "hello", "model": "fable", "effort": "max"}),
        )
        .unwrap();
    assert!(answer["agent"]["id"].is_string());
}

#[test]
fn an_agent_asked_for_a_mode_is_refused_with_a_sentence() {
    let user = User::with_fake_claude();
    project(&user);

    let refused = user
        .call(
            "agent.start",
            json!({"project": "app", "message": "hello", "mode": "plan"}),
        )
        .unwrap_err();

    assert_eq!(refused.0, "refused");
    assert!(refused.1.contains("mode"), "{}", refused.1);
    let listed = user.call("agent.list", Value::Null).unwrap();
    assert_eq!(listed["agents"], json!([]), "an agent was created");
    assert!(user.claude_starts().is_empty());
}

/// The bridge's history of the agent's session, once its session is open.
fn history(user: &User, agent: &str) -> PathBuf {
    let native = show(user, agent)["agent"]["native_id"]
        .as_str()
        .unwrap()
        .to_owned();
    user.path(&format!("state/flottille/bridge/claude/{native}.jsonl"))
}

/// Whether `gone` comes true within 10 s.
fn within_10_s(gone: impl Fn() -> bool) -> bool {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while !gone() && std::time::Instant::now() < deadline {
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    gone()
}

#[test]
fn through_the_bridge_a_session_s_history_goes_with_its_replacement() {
    let user = User::with_fake_claude();
    // A session it left cannot be resumed: each death is followed by a new session.
    user.claude_script(
        json!({"resume_error": true, "turns": [{"when": "boom", "do": [{"die": 3}]}]}),
    );
    // No compactor: the one Flottille would pick is this fake `claude`, which the transcript kills.
    std::fs::create_dir_all(user.path("config/flottille")).unwrap();
    std::fs::write(
        user.path("config/flottille/compaction.toml"),
        "compactor = \"none\"\n",
    )
    .unwrap();
    project(&user);
    let (id, after) = run(&user, "hello");
    events_until(&user, &id, after, "agent.turn_ended");
    let first = history(&user, &id);
    assert!(first.exists());

    // Among its latest messages, the message kills each new session too, until the agent fails.
    let sent = user
        .call("agent.send", json!({"agent": id, "message": "boom"}))
        .unwrap();
    let after = sent["after"].as_u64().unwrap();
    events_until(&user, &id, after, "agent.replaced");
    assert!(!first.exists(), "the replaced session's history is removed");
    events_until(&user, &id, after, "agent.failed");

    // The failed root keeps its last session, to be resumed on (#631): the others went.
    let last = history(&user, &id);
    let folder = user.path("state/flottille/bridge/claude");
    assert!(within_10_s(|| std::fs::read_dir(&folder)
        .unwrap()
        .filter_map(|entry| entry.ok())
        .filter(|entry| entry.path().extension().is_some_and(|e| e == "jsonl"))
        .all(|entry| entry.path() == last)));
}

#[test]
fn a_load_that_fails_for_another_reason_keeps_the_session() {
    let user = User::with_fake_claude();
    user.claude_script(json!({"turns": [{"when": "boom", "times": 1, "do": [{"die": 3}]}]}));
    project(&user);
    let (id, after) = run(&user, "hello");
    events_until(&user, &id, after, "agent.turn_ended");
    let native = show(&user, &id)["agent"]["native_id"].clone();
    let history = history(&user, &id);

    // It dies, and the next `claude` ends as it resumes the session, saying nothing of it: a
    // broken update, not a session gone.
    user.claude_script(json!({"resume_crash": true}));
    let sent = user
        .call("agent.send", json!({"agent": id, "message": "boom"}))
        .unwrap();
    let events = events_until(&user, &id, sent["after"].as_u64().unwrap(), "agent.failed");

    let failed = &events.iter().find(|e| e["name"] == "agent.failed").unwrap()["data"];
    assert!(
        failed
            .to_string()
            .contains("claude ended as the session opened"),
        "{failed}"
    );
    assert!(events.iter().all(|e| e["name"] != "agent.replaced"));
    let shown = show(&user, &id);
    assert_eq!(shown["agent"]["native_id"], native);
    assert_eq!(shown["agent"]["epoch"], 0);
    assert!(
        !within_10_s(|| !history.exists()),
        "the session's history is kept"
    );
}

#[test]
fn through_the_bridge_a_stopped_root_keeps_its_history_and_resumes_on_it() {
    let user = User::with_fake_claude();
    project(&user);
    let (id, after) = run(&user, "hello");
    events_until(&user, &id, after, "agent.turn_ended");
    let history = history(&user, &id);
    assert!(history.exists());

    user.call("agent.stop", json!({"agent": id})).unwrap();
    events_until(&user, &id, after, "agent.ended");
    // Its process is gone, and what would have removed the history ran with it.
    assert!(!within_10_s(|| !history.exists()), "kept to be resumed");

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
    assert_eq!(started["data"]["opened"], "resumed");
}

#[test]
fn an_ended_root_s_kept_session_is_forgotten_7_days_after_it_ended() {
    let user = User::with_fake_claude().with_env("FLOTTILLE_TEST_CLOCK", "1");
    project(&user);
    let (id, after) = run(&user, "hello");
    events_until(&user, &id, after, "agent.turn_ended");
    let history = history(&user, &id);
    user.call("agent.stop", json!({"agent": id})).unwrap();
    events_until(&user, &id, after, "agent.released");
    let resumable = || {
        user.call("agent.list", json!({})).unwrap()["agents"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["id"] == id.as_str())
            .unwrap()["resumable"]
            .clone()
    };
    const DAY_MS: u64 = 24 * 3_600_000;

    user.call("test.advance", json!({"ms": 7 * DAY_MS - 60_000}))
        .unwrap();
    assert!(history.exists(), "kept for 7 days");
    assert_eq!(resumable(), true);
    user.call("test.advance", json!({"ms": 120_000})).unwrap();

    assert!(within_10_s(|| !history.exists()), "forgotten after");
    assert_eq!(resumable(), false);
    let refused = user.call("agent.resume", json!({"agent": id})).unwrap_err();
    assert_eq!(refused.0, "refused");
    assert!(refused.1.contains("it was forgotten"), "{}", refused.1);
}

#[test]
fn through_the_bridge_an_agent_runs_on_a_path_of_claude_and_git_alone() {
    let user = User::with_fake_claude();
    // No `node`, `npm` or anything else of the machine's: what runs needs nothing more.
    std::os::unix::fs::symlink(common::program("git"), user.path("bin/git")).unwrap();
    let path = user.path("bin");
    let user = user.with_env("PATH", path.to_str().unwrap());
    user.claude_script(json!({"turns": [{"when": "hello", "do": [{"say": "Hello!"}]}]}));
    project(&user);
    let (id, after) = run(&user, "hello");

    let events = events_until(&user, &id, after, "agent.turn_ended");

    assert!(events.iter().any(|e| e["data"]["text"] == "Hello!"));
    assert_eq!(events.last().unwrap()["data"]["stop_reason"], "end_turn");
    assert_eq!(
        user.claude_starts()[0]["env"]["PATH"],
        path.to_str().unwrap()
    );
}

/// The MCP configuration files of the bridges, with the token each holds.
fn token_files(user: &User) -> Vec<PathBuf> {
    match std::fs::read_dir(user.path("runtime/flottille/bridge")) {
        Ok(entries) => entries.map(|e| e.unwrap().path()).collect(),
        Err(_) => Vec::new(),
    }
}

#[test]
fn through_the_bridge_the_token_file_of_a_killed_bridge_is_removed() {
    let user = User::with_fake_claude();
    user.claude_script(json!({"turns": [{"when": "long", "do": [{"hang": true}]}]}));
    project(&user);
    let (id, after) = run(&user, "a long task");
    events_until(&user, &id, after, "agent.prompted");
    let files = token_files(&user);
    assert_eq!(files.len(), 1, "{files:?}");
    let pid: i32 = files[0]
        .file_name()
        .unwrap()
        .to_str()
        .unwrap()
        .strip_suffix(".mcp.json")
        .unwrap()
        .parse()
        .unwrap();

    // SAFETY: a signal to the bridge this test's daemon started.
    unsafe { libc::kill(pid, libc::SIGKILL) };

    events_until(&user, &id, after, "agent.died");
    assert!(within_10_s(|| !files[0].exists()));
}

#[test]
fn a_token_file_a_bridge_left_is_removed_when_the_daemon_starts() {
    let user = User::with_fake_claude();
    std::fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(user.path("runtime/flottille/bridge"))
        .unwrap();
    let left = user.path("runtime/flottille/bridge/4242.mcp.json");
    std::fs::write(&left, "{}").unwrap();

    user.status();

    assert!(!left.exists());
}

#[test]
fn an_agent_is_refused_while_claude_is_not_on_path() {
    let user = User::new();
    // `git` alone: whatever else the machine has, no `claude` can be found.
    std::fs::create_dir(user.path("bin")).unwrap();
    std::os::unix::fs::symlink(common::program("git"), user.path("bin/git")).unwrap();
    let path = user.path("bin");
    let user = user.with_env("PATH", path.to_str().unwrap());
    project(&user);

    let refused = user
        .call("agent.run", json!({"project": "app", "message": "hello"}))
        .unwrap_err();

    assert_eq!(refused.0, "refused");
    assert!(refused.1.contains("claude"), "{}", refused.1);
    assert!(
        !refused.1.contains("flottille agent install"),
        "{}",
        refused.1
    );
}

#[test]
fn through_the_bridge_a_reply_split_by_a_tool_served_reads_as_one_line() {
    // The first piece ends on the start of a secret, which is held back: what came before it is
    // recorded, then the tool, then the rest.
    let user = User::with_fake_claude().with_env("API_TOKEN", "s3cr3t-token-value");
    user.claude_script(json!({"turns": [{"when": "go", "do": [
        {"say": "I will look at the files now, the token is s3cr3t-", "message": "msg_a"},
        {"mcp": {"tool": "fs_list", "arguments": {}}},
        {"say": "token-value, keep it quiet", "message": "msg_a"}
    ]}]}));
    project(&user);
    let (id, after) = run(&user, "go");
    events_until(&user, &id, after, "agent.turn_ended");

    let page = user
        .call("agent.read", json!({"agent": id, "after": 0}))
        .unwrap();

    let lines: Vec<&str> = page["lines"]
        .as_array()
        .unwrap()
        .iter()
        .map(|line| line.as_str().unwrap())
        .collect();
    let text = lines.join("\n");
    // The tool was served between the two pieces, and they are still one line.
    assert!(lines.iter().any(|l| l.contains("fs_list (")), "{text}");
    let replies: Vec<&str> = lines
        .iter()
        .filter_map(|line| Some(line.split_once(" said: ")?.1))
        .collect();
    assert_eq!(
        replies,
        ["I will look at the files now, the token is [masked], keep it quiet"],
        "{text}"
    );
}

#[test]
fn the_context_use_shows_during_the_first_turn() {
    let user = User::with_fake_claude();
    user.claude_script(json!({"turns": [{"when": "long", "do": [
        {"context": 45000}, {"say": "First."}, {"tool": {"id": "t1", "name": "mcp__flottille__fs_list", "input": {}, "result": "x"}}, {"wait": 1300},
        {"context": 60000}, {"say": "Second."}, {"tool": {"id": "t1", "name": "mcp__flottille__fs_list", "input": {}, "result": "x"}}, {"wait": 2500}
    ]}]}));
    project(&user);
    let (id, after) = run(&user, "long");

    // Before the turn ends, the first answer says what the context holds.
    let first = events_until(&user, &id, after, "agent.usage");
    let seen_names = names(&first);
    assert!(!seen_names.contains(&"agent.turn_ended"), "{seen_names:?}");
    let usage = first.last().unwrap();
    assert_eq!(usage["data"]["used"], 46070);
    // And it follows the turn: the next message, a second later, moves it.
    let seen = usage["seq"].as_u64().unwrap();
    let second = events_until(&user, &id, seen, "agent.usage");
    let seen_names = names(&second);
    assert!(!seen_names.contains(&"agent.turn_ended"), "{seen_names:?}");
    assert_eq!(second.last().unwrap()["data"]["used"], 61070);
}

#[test]
fn before_the_window_is_known_the_usage_carries_the_tokens_used_alone() {
    let user = User::with_fake_claude();
    user.claude_script(json!({"turns": [{"when": "long", "do": [
        {"context": 45000}, {"say": "First."}, {"tool": {"id": "t1", "name": "mcp__flottille__fs_list", "input": {}, "result": "x"}}, {"wait": 2500}
    ]}]}));
    project(&user);
    let (id, after) = run(&user, "long");

    let first = events_until(&user, &id, after, "agent.usage");

    let data = &first.last().unwrap()["data"];
    assert_eq!(data["used"], 46070);
    assert!(
        data["size"].is_null(),
        "no result gave the window yet: {data}"
    );
}

#[test]
fn the_usage_updates_of_a_turn_are_at_most_one_a_second() {
    let user = User::with_fake_claude();
    user.claude_script(json!({"turns": [{"when": "chatty", "do": [
        {"say": "a"}, {"say": "b"}, {"say": "c"}, {"say": "d"}, {"tool": {"id": "t1", "name": "mcp__flottille__fs_list", "input": {}, "result": "x"}}, {"wait": 300}
    ]}]}));
    project(&user);
    let started = std::time::Instant::now();
    let (id, after) = run(&user, "chatty");

    let events = events_until(&user, &id, after, "agent.turn_ended");

    // The first message's, one a second at most while the turn plays, and the turn's end (which
    // has the window): what the wall time allows, so a loaded machine does not break it.
    let count = events.iter().filter(|e| e["name"] == "agent.usage").count();
    let most = started.elapsed().as_secs() as usize + 2;
    assert!(
        (2..=most).contains(&count),
        "{count} of at most {most}: {:?}",
        names(&events)
    );
}

#[test]
fn a_restarted_process_keeps_the_window_size() {
    let user = User::with_fake_claude().with_env("FLOTTILLE_IDLE_RELEASE_MS", "300");
    user.claude_script(json!({"turns": [
        {"when": "hello", "do": [{"say": "Hi."}]},
        {"when": "long", "do": [{"context": 45000}, {"say": "Working."}, {"tool": {"id": "t1", "name": "mcp__flottille__fs_list", "input": {}, "result": "x"}}, {"hang": true}]}
    ]}));
    project(&user);
    let (id, after) = run(&user, "hello");
    let released = events_until(&user, &id, after, "agent.released");
    assert!(released.iter().any(|e| e["data"]["size"] == 200000));

    let resent = user
        .call("agent.send", json!({"agent": id, "message": "long"}))
        .unwrap();
    // The turn hangs until it is cancelled: a usage seen is one said during it, not at its end.
    let second = events_until(&user, &id, resent["after"].as_u64().unwrap(), "agent.usage");

    // The new process knows no window yet; the agent knows it.
    assert!(!names(&second).contains(&"agent.turn_ended"));
    assert_eq!(user.claude_starts().len(), 2);
    let usage = second.last().unwrap();
    assert_eq!(usage["data"]["used"], 46070);
    assert_eq!(usage["data"]["size"], 200000);
}

#[test]
fn a_model_change_does_not_keep_the_old_window_size() {
    let user = User::with_fake_claude();
    user.claude_script(json!({"turns": [
        {"when": "hello", "do": [{"say": "Hi."}]},
        {"when": "long", "do": [{"context": 45000}, {"say": "Working."}, {"tool": {"id": "t1", "name": "mcp__flottille__fs_list", "input": {}, "result": "x"}}, {"hang": true}]}
    ]}));
    project(&user);
    let (id, after) = run(&user, "hello");
    events_until(&user, &id, after, "agent.turn_ended");
    let changed = user
        .call("agent.options", json!({"agent": id, "model": "haiku"}))
        .unwrap();
    events_until(
        &user,
        &id,
        changed["after"].as_u64().unwrap(),
        "agent.options_taken",
    );

    let resent = user
        .call("agent.send", json!({"agent": id, "message": "long"}))
        .unwrap();
    let second = events_until(&user, &id, resent["after"].as_u64().unwrap(), "agent.usage");

    // The window of the old model is not the new one's: the tokens alone, until a result says it.
    let usage = second.last().unwrap();
    assert_eq!(usage["data"]["used"], 46070);
    assert!(
        usage["data"]["size"].is_null(),
        "the old model's window: {usage}"
    );
}

#[test]
fn a_model_change_while_released_does_not_keep_the_old_window_size() {
    let user = User::with_fake_claude().with_env("FLOTTILLE_IDLE_RELEASE_MS", "300");
    user.claude_script(json!({"turns": [
        {"when": "hello", "do": [{"say": "Hi."}]},
        {"when": "long", "do": [{"context": 45000}, {"say": "Working."}, {"tool": {"id": "t1", "name": "mcp__flottille__fs_list", "input": {}, "result": "x"}}, {"hang": true}]}
    ]}));
    project(&user);
    let (id, after) = run(&user, "hello");
    events_until(&user, &id, after, "agent.released");
    user.call("agent.options", json!({"agent": id, "model": "haiku"}))
        .unwrap();

    let resent = user
        .call("agent.send", json!({"agent": id, "message": "long"}))
        .unwrap();
    let second = events_until(&user, &id, resent["after"].as_u64().unwrap(), "agent.usage");

    let usage = second.last().unwrap();
    assert!(
        usage["data"]["size"].is_null(),
        "the old model's window: {usage}"
    );
}

#[test]
fn the_last_usage_of_a_turn_is_said_at_its_end_even_with_no_window() {
    let user = User::with_fake_claude();
    // The second message comes within the second of the first: its usage is held back.
    user.claude_script(
        json!({"turns": [{"when": "chatty", "no_window": true, "do": [
            {"context": 45000}, {"say": "a"}, {"context": 60000}, {"say": "b"}
        ]}]}),
    );
    project(&user);
    let (id, after) = run(&user, "chatty");

    let events = events_until(&user, &id, after, "agent.turn_ended");

    let last = events.iter().rfind(|e| e["name"] == "agent.usage").unwrap();
    assert_eq!(last["data"]["used"], 61070, "{:?}", names(&events));
    assert!(last["data"]["size"].is_null(), "{last}");
}

#[test]
fn the_bridge_reports_a_named_effort_never_default() {
    let user = User::with_fake_claude();
    project(&user);
    let (id, after) = run(&user, "hello");
    events_until(&user, &id, after, "agent.turn_ended");
    // Claude's own levels are low, medium, high, xhigh: the one Flottille names is the upper middle.
    assert_eq!(show(&user, &id)["agent"]["taken"]["effort"], "high");

    // Its process opens again on Claude's own effort (`default`): the session reopened runs with a
    // named one.
    user.call("agent.stop", json!({"agent": id})).unwrap();
    events_until(&user, &id, after, "agent.ended");
    user.resume(&id);
    let sent = user
        .call("agent.send", json!({"agent": id, "message": "again"}))
        .unwrap();
    events_until(
        &user,
        &id,
        sent["after"].as_u64().unwrap(),
        "agent.turn_ended",
    );
    assert_eq!(show(&user, &id)["agent"]["taken"]["effort"], "high");
    let efforts: Vec<Value> = asked(&user)
        .into_iter()
        .filter(|r| r["subtype"] == "apply_flag_settings")
        .map(|r| r["settings"].clone())
        .collect();
    assert_eq!(
        efforts,
        [
            json!({"effortLevel": "high"}),
            json!({"effortLevel": "high"})
        ],
        "each process of the session runs with the named effort"
    );
}

#[test]
fn a_model_switch_the_effort_does_not_survive_names_the_new_effort() {
    let user = User::with_fake_claude();
    project(&user);
    // `max` is fable's alone: the default model's levels stop at xhigh.
    let answer = user
        .call(
            "agent.start",
            json!({"project": "app", "message": "hello", "model": "fable", "effort": "max"}),
        )
        .unwrap();
    let id = answer["agent"]["id"].as_str().unwrap().to_owned();
    events_until(
        &user,
        &id,
        answer["after"].as_u64().unwrap(),
        "agent.turn_ended",
    );

    let asked_now = user
        .call("agent.options", json!({"agent": id, "model": "default"}))
        .unwrap();
    events_until(
        &user,
        &id,
        asked_now["after"].as_u64().unwrap(),
        "agent.options_taken",
    );

    let taken = &show(&user, &id)["agent"]["taken"];
    // The default stands for fable, which has `max`; the default's own levels stop at xhigh.
    assert_eq!(taken["model"], "fable");
    assert_eq!(taken["effort"], "high", "{taken}");
    let last = asked(&user).pop().unwrap();
    assert_eq!(
        last,
        json!({"subtype": "apply_flag_settings", "settings": {"effortLevel": "high"}}),
        "Claude runs with the effort it is said to"
    );
}

/// The limits of Claude's account, as `provider.list` gives them.
fn limits(user: &User) -> Value {
    let listed = user.call("provider.list", json!({})).unwrap();
    listed["providers"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["name"] == "claude")
        .unwrap()["limits"]
        .clone()
}

/// Seconds since the epoch, `ahead` from now, as Claude Code says a reset.
fn seconds_ahead(ahead: u64) -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs()
        + ahead
}

/// The step of a `rate_limit_event` with these `unifiedWindows`, as Claude Code 2.1.332 sends it.
fn windows(unified: Value) -> Value {
    json!({"rate_limit": {"status": "allowed", "rateLimitType": "seven_day",
        "isUsingOverage": false, "unifiedWindows": unified}})
}

/// A turn of the session `id` with `message`, to its end.
fn turn(user: &User, id: &str, message: &str) {
    let sent = user
        .call("agent.send", json!({"agent": id, "message": message}))
        .unwrap();
    events_until(
        user,
        id,
        sent["after"].as_u64().unwrap(),
        "agent.turn_ended",
    );
}

#[test]
fn claudes_usage_windows_are_shown_as_codexs() {
    let user = User::with_fake_claude();
    let (soon, later) = (seconds_ahead(3600), seconds_ahead(5 * 86_400));
    let said = |five_hour: f64| {
        windows(json!({
            "five_hour": {"utilization": five_hour, "resetsAt": soon, "status": "allowed"},
            "seven_day": {"utilization": 0.11, "resetsAt": later, "status": "allowed"},
            // The bucket of one model, no window of the account's.
            "seven_day_overage_included": {"utilization": 0.9, "resetsAt": later},
        }))
    };
    user.claude_script(json!({"turns": [
        {"when": "hello", "do": [said(0.67), {"say": "Hello"}]},
        {"when": "again", "do": [{"say": "Do"}, said(1.02), {"say": "ne"}]},
        // A plan with the weekly window alone.
        {"when": "weekly", "do": [windows(json!({"seven_day":
            {"utilization": 0.55, "resetsAt": later, "status": "allowed"}})), {"say": "Done"}]},
    ]}));
    project(&user);
    assert_eq!(limits(&user), Value::Null, "none before a session");

    let (id, after) = run(&user, "hello");
    events_until(&user, &id, after, "agent.turn_ended");

    let weekly =
        |used: u64| json!({"minutes": 10_080, "used_percent": used, "resets_at": later * 1000});
    let five_hour =
        |used: u64| json!({"minutes": 300, "used_percent": used, "resets_at": soon * 1000});
    assert_eq!(limits(&user), json!([five_hour(67), weekly(11)]));
    let output = user.run(&["provider", "list"]);
    let text = String::from_utf8(output.stdout).unwrap();
    assert!(
        text.lines()
            .any(|line| line.starts_with("  5-hour limit: 67% used, resets ")
                && line.contains(" · Weekly limit: 11% used, resets on ")),
        "{text}"
    );

    turn(&user, &id, "again");
    assert_eq!(limits(&user), json!([five_hour(102), weekly(11)]));

    turn(&user, &id, "weekly");
    assert_eq!(limits(&user), json!([weekly(55)]));
}

#[test]
fn a_claude_that_gives_no_windows_shows_none() {
    let user = User::with_fake_claude();
    let later = seconds_ahead(86_400);
    let none = json!({"rate_limit": {"status": "allowed", "isUsingOverage": false}});
    user.claude_script(json!({"turns": [
        {"when": "hello", "do": [none, {"say": "Hello"}]},
        {"when": "known", "do": [
            windows(json!({"seven_day": {"utilization": 0.55, "resetsAt": later}})),
            none, {"say": "Done"}]},
    ]}));
    project(&user);

    let (id, after) = run(&user, "hello");
    events_until(&user, &id, after, "agent.turn_ended");

    assert_eq!(limits(&user), Value::Null);
    let output = user.run(&["provider", "list"]);
    let text = String::from_utf8(output.stdout).unwrap();
    assert!(!text.contains("limit"), "{text}");

    // One that says nothing of them leaves those known.
    turn(&user, &id, "known");
    assert_eq!(
        limits(&user),
        json!([{"minutes": 10_080, "used_percent": 55, "resets_at": later * 1000}])
    );
}

#[test]
fn an_unknown_shape_of_its_windows_is_ignored() {
    let user = User::with_fake_claude();
    let later = seconds_ahead(86_400);
    let mut steps: Vec<Value> = [
        json!("spent"),
        json!([{"utilization": 0.5, "resetsAt": later}]),
        json!({}),
        json!({"monthly": {"utilization": 0.5, "resetsAt": later}}),
        json!({"five_hour": 0.5, "seven_day": null}),
        json!({"five_hour": {"utilization": "half", "resetsAt": later}}),
        json!({"five_hour": {"utilization": -1, "resetsAt": later}}),
        json!({"five_hour": {"utilization": 0.5, "resetsAt": "tomorrow"}}),
        json!({"five_hour": {"utilization": 0.5, "resetsAt": u64::MAX}}),
        json!({"five_hour": {"utilization": 0.5}}),
    ]
    .into_iter()
    .map(windows)
    .collect();
    steps.push(json!({"rate_limit": "none"}));
    steps.push(json!({"say": "Hello"}));
    user.claude_script(json!({"turns": [
        {"when": "hello", "do": steps},
        {"when": "half", "do": [windows(json!({
            "five_hour": {"used": 12},
            "seven_day": {"utilization": 0.55, "resetsAt": later, "new": true}})),
            {"say": "Done"}]},
    ]}));
    project(&user);

    let (id, after) = run(&user, "hello");
    let events = events_until(&user, &id, after, "agent.turn_ended");

    assert_eq!(limits(&user), Value::Null);
    let names = names(&events);
    assert!(names.contains(&"agent.message"), "{names:?}");
    assert!(!names.contains(&"agent.provider_error"), "{names:?}");

    // The window it knows is shown, beside one it does not.
    turn(&user, &id, "half");
    assert_eq!(
        limits(&user),
        json!([{"minutes": 10_080, "used_percent": 55, "resets_at": later * 1000}])
    );
}

#[test]
fn a_sign_in_of_claude_forgets_the_limits_of_the_account_before() {
    let user = User::with_fake_claude().with_sign_in_programs(&["claude"]);
    let later = seconds_ahead(86_400);
    // The fake's folder is the sign-in's there, its script with it.
    user.sign_in_script(
        "claude",
        json!({"turns": [{"when": "hello", "do": [
            windows(json!({"seven_day": {"utilization": 0.55, "resetsAt": later}})),
            {"say": "Hello"}]}]}),
    );
    project(&user);
    let (id, after) = run(&user, "hello");
    events_until(&user, &id, after, "agent.turn_ended");
    assert!(limits(&user).is_array());

    user.call("signin.sign_out", json!({"program": "claude"}))
        .unwrap();

    assert_eq!(limits(&user), Value::Null);
}

#[test]
fn a_sign_in_of_claude_lifts_the_limit_of_its_account() {
    let user = User::with_fake_claude().with_sign_in_programs(&["claude"]);
    user.sign_in_script(
        "claude",
        json!({"sign_in": {"accepts": "abc123"},
            "turns": [{"when": "hello", "do": [{"limit": "five_hour"}]}]}),
    );
    project(&user);
    let (id, after) = run(&user, "hello");
    events_until(&user, &id, after, "agent.turn_ended");
    let waits = || show(&user, &id)["agent"]["quota"].is_object();
    assert!(waits());

    user.call("signin.start", json!({"program": "claude"}))
        .unwrap();
    user.call(
        "signin.code",
        json!({"program": "claude", "code": "abc123"}),
    )
    .unwrap();

    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    while waits() {
        assert!(std::time::Instant::now() < deadline, "it waits on");
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
}
