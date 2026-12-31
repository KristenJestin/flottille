//! A model an agent names goes with its provider (#2786, `docs/tools.md`, "A model goes with its
//! provider"): named alone, it is looked for in the provider the user chose for what a bot launches,
//! else in the agent's own, and the refusal names those that offer it, with the arguments to call
//! again with; here and in a project of another machine, whose own providers are looked at. Each
//! provider is a fake ACP agent of its own; no real agent runs and no sign-in is ever read.

use crate::common;
use crate::remote_bot_scope::{bot, machines_of, passed};
use crate::remote_bot_sessions::task_for;
use crate::remote_launch::{
    Machine, done, eventually, id_in, refused, runner_user, server_user, sign_in,
};

use common::User;
use common::mcp::Mcp;
use serde_json::{Value, json};

const CLAUDE: &str = "{\"provider\": \"claude\", \"model\": \"sonnet\"}";
const OPENCODE: &str = "{\"provider\": \"opencode\", \"model\": \"anthropic/claude-sonnet-5\"}";

pub(crate) fn models(provider: &str) -> Value {
    match provider {
        "claude" => json!(["opus", "sonnet"]),
        "opencode" => json!(["anthropic/claude-sonnet-5", "openai/gpt-5.5"]),
        _ => json!(["gpt-5.5", "gpt-5.5-mini"]),
    }
}

/// The providers of `providers.toml`, new sessions on Codex.
fn enable(user: &User, enabled: &[&str]) {
    let mut text = "[new_session]\nprovider = \"codex\"\n".to_owned();
    for provider in ["claude", "opencode", "codex"] {
        let on = enabled.contains(&provider);
        text.push_str(&format!("[{provider}]\nenabled = {on}\n"));
    }
    user.write_providers(&text);
}

/// A user of those providers, each with its models known, and the project `app`.
fn ready(user: User, enabled: &[&str]) -> User {
    let user = user
        .with_env("FLOTTILLE_TEST_LIST_MODELS", "1")
        .with_env("FLOTTILLE_TEST_CLOCK", "1");
    let tell = json!({"mcp": {"tool": "tell", "arguments": {"text": "Noted."}}});
    for provider in ["claude", "opencode", "codex"] {
        let turns = json!([{"when": "", "do": [tell]}]);
        user.provider_script(
            provider,
            json!({"models": models(provider), "turns": turns,
                "model_rows": {"sonnet": {"name": "Sonnet", "description": "Small, clear tasks"}}}),
        );
    }
    enable(&user, enabled);
    let folder = user.path("work/app");
    user.git_init(&folder);
    std::fs::write(folder.join("README.md"), "app\n").unwrap();
    user.git(&folder, &["add", "."]);
    user.git(&folder, &["commit", "--quiet", "-m", "start"]);
    user.call("project.add", json!({"folder": folder, "name": "app"}))
        .unwrap();
    eventually("their models listed", || {
        let listed = user.call("provider.list", json!({})).unwrap();
        let mut listed = listed["providers"].as_array().unwrap().iter();
        listed.all(|of| of["enabled"] != true || of["models"].is_array())
    });
    user
}

pub(crate) fn user(enabled: &[&str]) -> User {
    ready(User::with_fake_providers(), enabled)
}

/// The bot Ada on Codex, in Full, with `models` in its settings, once it answered: its MCP session.
pub(crate) fn on_codex(user: &User, models: Value) -> Mcp {
    let mut models = models;
    models["bot_provider"] = "codex".into();
    let made = user
        .call(
            "bot.create",
            json!({"name": "Ada", "look": {"colour": "#3b82f6"}, "mode": "full",
                "models": models}),
        )
        .unwrap();
    let id = made["bot"]["id"].clone();
    user.call("bot.send", json!({"bot": id, "message": "hello"}))
        .unwrap();
    // The session of its process alone is given Flottille's tools: none is, to list models.
    let server = || {
        user.provider_received("codex")
            .iter()
            .rev()
            .find_map(|entry| {
                let new = &entry["received"];
                let server = &new["params"]["mcpServers"][0];
                (new["method"] == "session/new" && server["url"].is_string())
                    .then(|| server.clone())
            })
    };
    eventually("its session", || server().is_some());
    eventually("its answer", || {
        user.call("agent.show", json!({"agent": id})).unwrap()["agent"]["state"] == "idle"
    });
    let server = server().unwrap();
    let mut headers = server["headers"].as_array().unwrap().iter();
    let header = headers.find(|header| header["name"] == "Authorization");
    Mcp::initialize(
        server["url"].as_str().unwrap(),
        header.unwrap()["value"].as_str().unwrap(),
    )
}

pub(crate) fn with(mut args: Value, more: Value) -> Value {
    let more = more.as_object().unwrap().clone();
    args.as_object_mut().unwrap().extend(more);
    args
}

/// The launch of a session for a task of the bot of `mcp`, with `more`.
pub(crate) fn session(mcp: &Mcp, more: Value) -> Value {
    let args = json!({"kind": "session", "project": "app", "task": task_for(mcp, "Login"),
        "title": "Login", "brief": "Fix the login."});
    with(args, more)
}

pub(crate) fn helper(more: Value) -> Value {
    let args = json!({"kind": "helper", "project": "app", "title": "Read the export",
        "brief": "Read the export code."});
    with(args, more)
}

/// What the agent the answer names was started on: its provider and its model.
pub(crate) fn started_on(user: &User, answer: &common::mcp::Answer) -> (Value, Value) {
    let id = id_in(done(answer));
    let agent = user.call("agent.show", json!({"agent": id})).unwrap()["agent"].clone();
    (agent["provider"].clone(), agent["chosen"]["model"].clone())
}

pub(crate) fn sessions(user: &User) -> usize {
    let listed = user.call("agent.list", json!({})).unwrap();
    listed["agents"].as_array().unwrap().len()
}

#[test]
fn a_bot_on_codex_that_names_sonnet_alone_is_told_the_arguments_that_start_it() {
    let user = user(&["claude", "codex"]);
    let mcp = on_codex(&user, json!({}));

    let answer = mcp.call("agent_launch", session(&mcp, json!({"model": "sonnet"})));

    let why = refused(&answer);
    for said in [
        "provider codex offers no model sonnet",
        &format!("Name the provider with it: {CLAUDE}. Call again at once"),
        "ask the user only if neither says",
    ] {
        assert!(why.contains(said), "{said}: {why}");
    }
    assert_eq!(sessions(&user), 0);
    let named: Value = serde_json::from_str(CLAUDE).unwrap();
    let answer = mcp.call("agent_launch", session(&mcp, named));
    assert_eq!(
        started_on(&user, &answer),
        (json!("claude"), json!("sonnet"))
    );
}

#[test]
fn two_providers_that_offer_it_are_both_named_and_none_is_chosen() {
    let user = user(&["claude", "opencode", "codex"]);
    let mcp = on_codex(&user, json!({}));

    let answer = mcp.call("agent_launch", session(&mcp, json!({"model": "sonnet"})));

    let why = refused(&answer);
    assert!(why.contains(&format!("{CLAUDE} or {OPENCODE}")), "{why}");
    assert_eq!(sessions(&user), 0);
}

#[test]
fn a_provider_that_offers_it_but_is_turned_off_is_said_to_be_so() {
    let user = user(&["claude", "opencode", "codex"]);
    let mcp = on_codex(&user, json!({}));
    enable(&user, &["claude", "codex"]);

    let answer = mcp.call("agent_launch", session(&mcp, json!({"model": "sonnet"})));

    let why = refused(&answer);
    assert!(
        why.contains("opencode offers it, but is not enabled"),
        "{why}"
    );
    assert!(why.contains(CLAUDE) && !why.contains(OPENCODE), "{why}");
}

/// OpenCode on the `PATH` as the user's own is, with no sign-in file and no key.
#[test]
fn a_provider_that_offers_it_but_is_signed_out_is_said_to_be_so() {
    let user = User::with_fake_providers().with_clean_environment();
    let bin = user.path("bin");
    std::fs::create_dir(&bin).unwrap();
    let program = bin.join("opencode");
    let script = format!(
        "#!/bin/sh\ncase \"$1\" in --version) echo 1.19.0; exit 0;; esac\n\
         FLOTTILLE_FAKE_AGENT_DIR='{}' exec '{}' \"$@\"\n",
        user.path("fake-opencode").display(),
        common::fake_agent().display()
    );
    std::fs::write(&program, script).unwrap();
    let mode = std::os::unix::fs::PermissionsExt::from_mode(0o755);
    std::fs::set_permissions(&program, mode).unwrap();
    let path = std::env::var("PATH").unwrap_or_default();
    let user = user
        .with_env("PATH", &format!("{}:{path}", bin.display()))
        .with_env("FLOTTILLE_AGENT_COMMAND_OPENCODE", "");
    let user = ready(user, &["claude", "opencode", "codex"]);
    let mcp = on_codex(&user, json!({}));

    let answer = mcp.call("agent_launch", session(&mcp, json!({"model": "sonnet"})));

    let why = refused(&answer);
    assert!(
        why.contains(&format!("with it: {CLAUDE}. Call again")),
        "{why}"
    );
    assert!(
        why.contains("opencode offers it, but is not signed in"),
        "{why}"
    );
}

#[test]
fn a_model_nobody_offers_is_refused_with_what_each_ready_provider_offers() {
    let user = user(&["claude", "opencode", "codex"]);
    let mcp = on_codex(&user, json!({}));

    let answer = mcp.call("agent_launch", session(&mcp, json!({"model": "bogus"})));

    let why = refused(&answer);
    for said in [
        "provider codex offers no model bogus: it offers gpt-5.5, gpt-5.5-mini",
        "claude offers opus, sonnet",
        "opencode offers anthropic/claude-sonnet-5, openai/gpt-5.5",
    ] {
        assert!(why.contains(said), "{said}: {why}");
    }
}

#[test]
fn a_helper_a_bot_made_by_a_bot_and_a_routine_are_refused_with_the_same_way_out() {
    let user = user(&["claude", "codex"]);
    let mcp = on_codex(&user, json!({}));
    let bot = json!({"name": "Nova", "instructions": "Watch the forge."});
    let routine = json!({"action": "create", "name": "morning", "prompt": "Look.",
        "schedule": "every day 07:00", "zone": "UTC", "project": "app"});

    for (tool, args) in [
        ("agent_launch", helper(json!({}))),
        ("bot_create", bot),
        ("routine", routine),
    ] {
        let alone = mcp.call(tool, with(args.clone(), json!({"model": "sonnet"})));
        let why = refused(&alone);
        assert!(why.contains(&format!("with it: {CLAUDE}")), "{tool}: {why}");
        let named: Value = serde_json::from_str(CLAUDE).unwrap();
        done(&mcp.call(tool, with(args, named)));
    }
}

#[test]
fn a_model_the_bot_s_own_provider_offers_starts_on_it_even_when_another_offers_it_too() {
    let user = user(&["claude", "opencode", "codex"]);
    let mcp = on_codex(&user, json!({}));

    let answer = mcp.call("agent_launch", session(&mcp, json!({"model": "gpt-5.5"})));

    assert_eq!(
        started_on(&user, &answer),
        (json!("codex"), json!("gpt-5.5"))
    );
}

/// The settings of a bot whose sessions and helpers the user put on Claude, with Opus.
fn on_opus() -> Value {
    json!({"sessions_provider": "claude", "sessions": "opus",
        "helpers_provider": "claude", "helpers": "opus"})
}

/// The settings of one that may use Sonnet too, for both.
fn on_opus_or_sonnet() -> Value {
    let lines = json!([{"provider": "claude", "model": "opus"},
        {"provider": "claude", "model": "sonnet"}]);
    json!({"sessions_models": lines, "helpers_models": lines})
}

#[test]
fn a_model_named_alone_is_looked_for_in_the_provider_the_settings_give() {
    let user = user(&["claude", "opencode", "codex"]);
    let mcp = on_codex(&user, on_opus_or_sonnet());

    for args in [
        session(&mcp, json!({"model": "sonnet"})),
        helper(json!({"model": "sonnet"})),
    ] {
        let answer = mcp.call("agent_launch", args);
        assert_eq!(
            started_on(&user, &answer),
            (json!("claude"), json!("sonnet"))
        );
    }
}

#[test]
fn with_no_model_named_the_settings_are_followed_and_the_guide_says_them() {
    let user = user(&["claude", "opencode", "codex"]);
    let mcp = on_codex(&user, on_opus());

    let (answer, guide) = mcp.call_with_guide("agent_launch", session(&mcp, json!({})));
    assert_eq!(started_on(&user, &answer), (json!("claude"), json!("opus")));
    let answer = mcp.call("agent_launch", helper(json!({})));
    assert_eq!(started_on(&user, &answer), (json!("claude"), json!("opus")));

    let guide = guide.expect("the first call brings the guide");
    let said = "left out, the user's choice now: a session on Claude · ";
    assert!(guide.contains(said), "{guide}");
}

/// The bot Ada of `pc`, on Codex, and the server, which has `site` and Claude alone.
pub(crate) fn there() -> (impl Sized, Machine, Machine, String, Mcp) {
    let (pc, server) = (runner_user(), server_user(None));
    sign_in(&pc);
    enable(&pc, &["claude", "codex"]);
    for user in [&pc, &server] {
        user.fake_script(json!({"models": models("claude")}));
    }
    let (hub, pc, server, _, _) = machines_of(pc, server);
    let (id, mcp) = bot(&pc, "full", json!(["app", "site"]));
    assert_eq!(pc.agent(&id)["provider"], "codex");
    (hub, pc, server, id, mcp)
}

pub(crate) fn there_on(server: &Machine, text: &str) -> (Value, Value) {
    let agent = server.agent(&id_in(text));
    (agent["provider"].clone(), agent["chosen"]["model"].clone())
}

#[test]
fn on_another_machine_the_providers_of_that_machine_are_named() {
    let (_hub, _pc, server, _, mcp) = there();
    eventually("the server's models", || {
        let text = done(&mcp.call("project", json!({"action": "machines"}))).to_owned();
        let of = text.split("\n- ").find(|of| of.starts_with("server"));
        of.is_some_and(|of| of.contains("\n  models of claude: opus, sonnet"))
    });

    // Its project is there, or the launch names the machine.
    let machine = json!({"machine": "server", "base": "as it is"});
    for place in [json!({"project": "site"}), machine] {
        let args = with(session(&mcp, json!({"model": "sonnet"})), place);
        let answer = mcp.call("agent_launch", args.clone());
        let why = refused(&answer);
        assert!(why.contains(&format!("with it: {CLAUDE}")), "{why}");
        let named: Value = serde_json::from_str(CLAUDE).unwrap();
        let answer = mcp.call("agent_launch", with(args, named));
        let on = there_on(&server, passed(&answer));
        assert_eq!(on, (json!("claude"), json!("sonnet")));
    }
}

#[test]
fn on_another_machine_a_model_named_alone_is_looked_for_in_the_provider_the_settings_give() {
    let (_hub, pc, server, id, mcp) = there();
    let mut models = pc.user.call("bot.show", json!({"bot": id})).unwrap()["bot"]["models"].clone();
    models = with(models, on_opus_or_sonnet());
    pc.user
        .call("bot.set", json!({"bot": id, "models": models}))
        .unwrap();

    let args = json!({"project": "site", "model": "sonnet"});
    let answer = mcp.call("agent_launch", session(&mcp, args));

    let on = there_on(&server, passed(&answer));
    assert_eq!(on, (json!("claude"), json!("sonnet")));
}
