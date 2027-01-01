//! A bot runs on any provider, chosen with its model (#2667, `docs/bots.md`, "Its provider"): the
//! same bot on another one, in a new session there, by the change of place every session has; and a
//! model of its own taken by its next turn. Each provider is a fake ACP agent of its own, the
//! accounts temporary folders: no sign-in is ever read.

use crate::common;

use std::time::{Duration, Instant};

use common::User;
use flottille_core::store::Store;
use serde_json::{Value, json};

const PROVIDERS: [&str; 3] = ["claude", "opencode", "codex"];

/// The models of the provider, small then large.
fn models(provider: &str) -> [String; 2] {
    ["small", "large"].map(|size| format!("{provider}-{size}"))
}

/// What each fake agent does, whichever its provider: a bot's work in one turn, and what it launches.
fn turns() -> Value {
    let tell = json!({"mcp": {"tool": "tell", "arguments": {"text": "Noted."}}});
    let mcp = |tool: &str, arguments: Value| json!({"mcp": {"tool": tool, "arguments": arguments}});
    json!([
        {"when": "Read the export code.", "do": [
            mcp("report", json!({"text": "The export is in csv.rs."}))]},
        {"when": "Fix the login.", "do": [
            mcp("report", json!({"text": "The login is fixed."}))]},
        {"when": "do the work now", "times": 1, "do": [
            mcp("notebook", json!({"action": "write", "text": "The login first."})),
            mcp("bot_task", json!({"action": "add", "title": "Login"})),
            mcp("agent_launch", json!({"kind": "child", "title": "Find the export",
                "brief": "Read the export code.", "project": "app"})),
            mcp("agent_launch", json!({"kind": "led", "title": "Login", "project": "app",
                "brief": "Fix the login.", "task": 1})),
            tell]},
        {"when": "make a bot", "times": 1, "do": [
            mcp("bot_create", json!({"name": "Nova", "instructions": "Watch the forge.",
                "provider": "opencode", "model": "opencode-large"})),
            tell]},
        {"when": "every morning", "times": 1, "do": [
            mcp("notebook", json!({"action": "write", "text": "The login first."})),
            mcp("bot_task", json!({"action": "add", "title": "Login"})),
            mcp("routine", json!({"action": "create", "name": "morning", "prompt": "Look.",
                "schedule": "every day 07:00", "zone": "UTC", "project": "app"})),
            tell]},
        {"when": "ship the export", "times": 1, "do": [
            {"update": {"sessionUpdate": "session_info_update", "_meta": {"jetbrains": {"air":
                {"sessionFailure": {"severity": "error", "category": "limit",
                    "message": "You've hit your weekly limit · resets soon"}}}}}}]},
        {"when": "think long", "times": 1, "do": [{"hold": "release"}, tell]},
        {"when": "", "do": [tell]}
    ])
}

/// The three providers enabled, each a fake agent, new sessions set to Claude.
fn user() -> User {
    ready(User::with_fake_providers())
}

/// A machine where OpenCode is on the `PATH` as the user's own is, and keeps no sign-in file and no
/// key: no override stands for it, so what a session checks of it is what is checked (a script
/// answers its version and, for the rest, is the fake agent).
fn user_with_no_opencode_sign_in() -> User {
    let user = User::with_fake_providers().with_clean_environment();
    let bin = user.path("bin");
    std::fs::create_dir(&bin).unwrap();
    user.opencode_of_version(&bin.join("opencode"), "1.19.0");
    let path = format!(
        "{}:{}",
        bin.display(),
        std::env::var("PATH").unwrap_or_default()
    );
    let user = user
        .with_env("PATH", &path)
        .with_env("FLOTTILLE_AGENT_COMMAND_OPENCODE", "");
    assert!(!user.path("data/opencode/auth.json").exists());
    ready(user)
}

fn ready(user: User) -> User {
    let user = user
        .with_env("FLOTTILLE_TEST_LIST_MODELS", "1")
        .with_env("FLOTTILLE_TEST_CLOCK", "1")
        .with_env("FLOTTILLE_BOT_BACK_MS", "1500");
    for provider in PROVIDERS {
        let script = json!({"models": models(provider), "turns": turns()});
        user.provider_script(provider, script);
    }
    enable(&user, &PROVIDERS);
    signed_in(&user, "home/.claude");
    let folder = user.path("work/app");
    user.git_init(&folder);
    std::fs::write(folder.join("README.md"), "app\n").unwrap();
    user.git(&folder, &["add", "."]);
    user.git(&folder, &["commit", "--quiet", "-m", "start"]);
    user.call("project.add", json!({"folder": folder, "name": "app"}))
        .unwrap();
    user
}

fn enable(user: &User, providers: &[&str]) {
    let mut text = String::new();
    for provider in PROVIDERS {
        let enabled = providers.contains(&provider);
        text.push_str(&format!("[{provider}]\nenabled = {enabled}\n"));
    }
    user.write_providers(&format!("{text}[new_session]\nprovider = \"claude\"\n"));
}

fn signed_in(user: &User, folder: &str) {
    let folder = user.path(folder);
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join(".credentials.json"), "not even JSON").unwrap();
}

/// Another Claude account of the user's, signed in.
fn account(user: &User, name: &str) {
    signed_in(user, &format!("claude-{name}"));
    let folder = user.path(&format!("claude-{name}"));
    user.call(
        "provider.add_account",
        json!({"provider": "claude", "name": name, "folder": folder}),
    )
    .unwrap();
}

fn eventually(what: &str, check: impl Fn() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(30);
    while !check() {
        assert!(Instant::now() < deadline, "{what} never happened");
        std::thread::sleep(Duration::from_millis(25));
    }
}

/// Every provider's models were listed, so that one it does not offer is refused.
fn models_known(user: &User) {
    eventually("the models listed", || {
        let listed = user.call("provider.list", json!({})).unwrap();
        let providers = listed["providers"].as_array().unwrap().clone();
        providers
            .iter()
            .all(|provider| provider["models"].is_array())
    });
}

fn made(user: &User, models: Value) -> Result<String, (String, String)> {
    let made = user.call(
        "bot.create",
        json!({"name": "Ada", "look": {"colour": "#3b82f6"}, "mode": "full", "models": models}),
    )?;
    Ok(made["bot"]["id"].as_str().unwrap().to_owned())
}

fn on(user: &User, provider: &str) -> String {
    made(user, json!({"bot_provider": provider})).unwrap()
}

fn show(user: &User, id: &str) -> Value {
    user.call("bot.show", json!({"bot": id})).unwrap()["bot"].clone()
}

fn agent(user: &User, id: &str) -> Value {
    user.call("agent.show", json!({"agent": id})).unwrap()["agent"].clone()
}

/// The models of the bot `id` with `changes`, as its settings send them.
fn set(user: &User, id: &str, changes: Value) -> Result<Value, (String, String)> {
    let mut models = show(user, id)["models"].clone();
    for (key, value) in changes.as_object().unwrap() {
        models[key] = value.clone();
    }
    user.call("bot.set", json!({"bot": id, "models": models}))
}

fn moved(user: &User, id: &str, provider: &str) {
    let to = json!({"bot_provider": provider, "bot": null, "bot_effort": null});
    set(user, id, to).unwrap();
}

fn send(user: &User, id: &str, message: &str) {
    user.call("bot.send", json!({"bot": id, "message": message}))
        .unwrap();
}

/// The prompts the fake agent of that provider was sent.
fn prompts(user: &User, provider: &str) -> Vec<String> {
    let received = user.provider_received(provider);
    let sent = received
        .iter()
        .filter(|entry| entry["received"]["method"] == "session/prompt");
    sent.map(|entry| entry["received"]["params"]["prompt"].to_string())
        .collect()
}

fn holds(prompts: &[String], text: &str) -> usize {
    prompts
        .iter()
        .filter(|prompt| prompt.contains(text))
        .count()
}

fn ended(user: &User, id: &str) -> usize {
    Store::open_read_only(&user.path("state/flottille/flottille.db"))
        .unwrap()
        .last_agent_events(id, "agent.turn_ended", 200)
        .unwrap()
        .len()
}

fn rests(user: &User, id: &str) -> bool {
    agent(user, id)["state"] == "idle"
}

/// The bot `id` wrote to with `message`, its turn ended.
fn answered(user: &User, id: &str, message: &str) {
    let before = ended(user, id);
    send(user, id, message);
    let deadline = Instant::now() + Duration::from_secs(30);
    while !(ended(user, id) > before && rests(user, id)) {
        if Instant::now() > deadline {
            let shown = user.call("agent.show", json!({"agent": id}));
            let all = user.call("agent.list", json!({}));
            let providers = user.call("provider.list", json!({}));
            let log = std::fs::read_to_string(user.path("state/flottille/daemon.log"));
            let mut got: Vec<String> = user
                .provider_received("opencode")
                .iter()
                .map(|e| {
                    let text = e.to_string();
                    text.chars().take(400).collect()
                })
                .collect();
            got.truncate(60);
            panic!(
                "DIAG before {before} ended {} \nSHOWN {shown:#?}\nALL {all:#?}\nPROV {providers:#?}\nLOG {log:?}\nGOT {got:#?}",
                ended(user, id)
            );
        }
        std::thread::sleep(Duration::from_millis(25));
    }
}

/// The bot does its work on `provider`, is given its helper's report, and is woken by the end of its
/// session.
fn worked(user: &User, provider: &str, id: &str) {
    send(user, id, "do the work now");
    let deadline = Instant::now() + Duration::from_secs(30);
    let woken = || {
        let prompts = prompts(user, provider);
        // Its helper's report comes with the answer of its next call while its turn runs, else wakes it.
        let answers = user.provider_received(provider).into_iter();
        let told = answers.map(|entry| entry["mcp"]["body"].to_string());
        let told: Vec<String> = told.chain(prompts.iter().cloned()).collect();
        holds(&told, "The export is in csv.rs.") > 0
            && holds(&prompts, "The login is fixed.") > 0
            && rests(user, id)
    };
    while !woken() {
        // What every call was answered says what went wrong.
        let answers: Vec<String> = PROVIDERS
            .iter()
            .flat_map(|provider| user.provider_received(provider))
            .filter(|entry| !entry["mcp"].is_null())
            .map(|entry| entry["mcp"]["body"].to_string())
            .collect();
        assert!(
            Instant::now() < deadline,
            "the bot on {provider} was not told of both: {answers:#?}, {:#?}",
            prompts(user, provider)
        );
        std::thread::sleep(Duration::from_millis(50));
    }
}

#[test]
fn a_bot_is_made_on_codex_and_on_opencode_while_new_sessions_are_set_to_claude() {
    let user = user();
    for provider in ["codex", "opencode"] {
        let large = &models(provider)[1];
        let id = made(&user, json!({"bot_provider": provider, "bot": large})).unwrap();
        let shown = show(&user, &id);
        assert_eq!(shown["models"]["bot_provider"], provider, "{shown:#}");
        assert_eq!(shown["models"]["bot"], large.as_str(), "{shown:#}");
        assert_eq!(shown["runs_on"]["provider"], provider, "{shown:#}");
        answered(&user, &id, "good morning");
        assert_eq!(holds(&prompts(&user, provider), "good morning"), 1);
        let runs = agent(&user, &id);
        assert_eq!(runs["provider"], provider);
        assert_eq!(runs["taken"]["model"], large.as_str(), "{runs:#}");
        user.call("bot.remove", json!({"bot": id})).unwrap();
    }
    assert_eq!(holds(&prompts(&user, "claude"), "good morning"), 0);
    // One that names none is made on what is set for new sessions, as ever.
    let id = made(&user, json!({})).unwrap();
    assert_eq!(show(&user, &id)["models"]["bot_provider"], "claude");
}

#[test]
fn a_bot_on_each_provider_answers_uses_its_tools_launches_and_is_woken() {
    for provider in PROVIDERS {
        let user = user();
        let id = on(&user, provider);

        worked(&user, provider, &id);

        let events = user.call("agent.show", json!({"agent": id})).unwrap()["events"].clone();
        let told = events.as_array().unwrap().iter();
        assert!(
            told.clone().any(|event| event["name"] == "agent.told"),
            "{provider}: {events:#}"
        );
        let notebook = user.call("bot.notebook", json!({"bot": id})).unwrap();
        assert_eq!(notebook["text"], "The login first.", "{provider}");
        let tasks = user.call("bot.tasks", json!({"bot": id})).unwrap();
        assert_eq!(tasks["open"][0]["title"], "Login", "{provider}: {tasks:#}");
        // What it launched runs where it does, since its settings leave them alone.
        let sessions = user.call("agent.list", json!({})).unwrap()["agents"].clone();
        assert_eq!(sessions[0]["title"], "Login", "{provider}: {sessions:#}");
        assert_eq!(sessions[0]["provider"], provider);
        assert_eq!(
            tasks["open"][0]["sessions"][0]["id"], sessions[0]["id"],
            "{tasks:#}"
        );
        assert_eq!(
            holds(&prompts(&user, provider), "Read the export code."),
            1,
            "{provider}: its helper's brief"
        );
    }
}

#[test]
fn another_model_of_the_same_provider_is_taken_by_the_next_turn_in_the_same_conversation() {
    for provider in PROVIDERS {
        let user = user();
        let [small, large] = models(provider);
        let id = made(&user, json!({"bot_provider": provider, "bot": small})).unwrap();
        answered(&user, &id, "good morning");
        let session = agent(&user, &id)["native_id"].clone();

        set(&user, &id, json!({"bot": large})).unwrap();

        let shown = show(&user, &id);
        assert_eq!(shown["models"]["bot"], large.as_str());
        assert_eq!(shown["runs_on"]["model"], small.as_str(), "not yet");
        answered(&user, &id, "good evening");
        let runs = agent(&user, &id);
        assert_eq!(runs["taken"]["model"], large.as_str(), "{provider}");
        assert_eq!(runs["native_id"], session, "{provider}: its conversation");
        assert_eq!(show(&user, &id)["runs_on"]["model"], large.as_str());
        let last = prompts(&user, provider).pop().unwrap();
        assert!(!last.contains("good morning"), "nothing told again: {last}");
        // Left alone again, it is on the one its provider recommends, not on the one it had.
        set(&user, &id, json!({"bot": null})).unwrap();
        answered(&user, &id, "good night");
        assert_eq!(agent(&user, &id)["taken"]["model"], small.as_str());
    }
}

#[test]
fn a_model_changed_during_a_turn_is_taken_by_the_very_next_turn() {
    let user = user();
    let [small, large] = models("claude");
    let id = made(&user, json!({"bot": small})).unwrap();
    send(&user, &id, "think long");
    eventually("its turn", || prompts(&user, "claude").len() == 1);

    set(&user, &id, json!({"bot": large})).unwrap();
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(agent(&user, &id)["state"], "working", "its turn is not cut");
    assert_eq!(agent(&user, &id)["taken"]["model"], small.as_str());

    std::fs::write(user.path("fake-claude/release"), "").unwrap();
    eventually("its turn ended", || ended(&user, &id) == 1);
    answered(&user, &id, "good evening");
    let runs = agent(&user, &id);
    assert_eq!(runs["taken"]["model"], large.as_str(), "{runs:#}");
}

#[test]
fn another_provider_keeps_the_bot_its_memory_its_tasks_its_routines_and_its_conversation() {
    let user = user();
    let id = on(&user, "claude");
    answered(&user, &id, "every morning, look at the forge");
    answered(&user, &id, "my lucky number is 12");
    let events = |user: &User| {
        user.call("agent.show", json!({"agent": id})).unwrap()["events"]
            .as_array()
            .unwrap()
            .len()
    };
    let said = events(&user);

    moved(&user, &id, "codex");

    // Nobody is woken: it goes there with its next turn, and its settings say it already.
    std::thread::sleep(Duration::from_millis(600));
    assert_eq!(prompts(&user, "codex"), Vec::<String>::new());
    let shown = show(&user, &id);
    assert_eq!(shown["models"]["bot_provider"], "codex", "{shown:#}");
    assert_eq!(shown["runs_on"]["provider"], "claude", "{shown:#}");

    answered(&user, &id, "good evening");
    let given = prompts(&user, "codex").remove(0);
    assert!(given.contains("the user changed the provider"), "{given}");
    assert!(given.contains("my lucky number is 12"), "{given}");
    assert!(given.contains("good evening"), "{given}");
    let runs = agent(&user, &id);
    assert_eq!(runs["provider"], "codex");
    // None of its old provider's is left.
    assert!(!runs["taken"].to_string().contains("claude"), "{runs:#}");
    assert_eq!(show(&user, &id)["runs_on"]["provider"], "codex");
    assert!(events(&user) > said, "its conversation goes on");
    let notebook = user.call("bot.notebook", json!({"bot": id})).unwrap();
    assert_eq!(notebook["text"], "The login first.");
    let tasks = user.call("bot.tasks", json!({"bot": id})).unwrap();
    assert_eq!(tasks["open"][0]["title"], "Login");
    let routines = user.call("routine.list", json!({})).unwrap();
    assert_eq!(routines["routines"][0]["bot"]["id"], id.as_str());
    // Restarted, it is there still.
    assert!(user.run(&["daemon", "stop"]).status.success());
    user.status();
    answered(&user, &id, "good night");
    assert_eq!(holds(&prompts(&user, "codex"), "good night"), 1);
}

/// #2752: a date is Flottille's to keep, whatever program the bot runs on.
#[test]
fn a_wake_twelve_days_ahead_is_kept_through_a_change_of_program() {
    const MINUTES: u64 = 12 * 24 * 60;
    let user = user();
    let mut script = json!({"models": models("claude"), "turns": turns()});
    script["turns"].as_array_mut().unwrap().insert(
        0,
        json!({"when": "the demo is on Monday", "times": 1, "do": [
            {"mcp": {"tool": "wake", "arguments":
                {"minutes": MINUTES, "why": "the demo: read notes/demo.md"}}},
            {"mcp": {"tool": "tell", "arguments": {"text": "Noted."}}}]}),
    );
    user.provider_script("claude", script);
    let id = on(&user, "claude");
    answered(&user, &id, "the demo is on Monday");

    moved(&user, &id, "codex");
    answered(&user, &id, "good evening");
    let coming = user.call("bot.coming", json!({"bot": id})).unwrap();
    assert_eq!(coming["wakes"][0]["why"], "the demo: read notes/demo.md");

    user.call("test.advance", json!({"ms": (MINUTES + 1) * 60_000}))
        .unwrap();
    eventually("the wake", || {
        holds(&prompts(&user, "codex"), "Woken by the timer: the demo") == 1
    });
}

#[test]
fn a_bot_in_a_turn_goes_to_another_provider_once_it_ended() {
    let user = user();
    let id = on(&user, "claude");
    send(&user, &id, "think long");
    eventually("its turn", || prompts(&user, "claude").len() == 1);

    let large = &models("opencode")[1];
    let to = json!({"bot_provider": "opencode", "bot": large});
    set(&user, &id, to).unwrap();
    std::thread::sleep(Duration::from_millis(500));
    assert_eq!(agent(&user, &id)["state"], "working", "its turn is not cut");
    assert_eq!(prompts(&user, "opencode"), Vec::<String>::new());

    // The new session is told what was said, which this fake plays again.
    for provider in ["claude", "opencode"] {
        std::fs::write(user.path(&format!("fake-{provider}/release")), "").unwrap();
    }
    eventually("its turn ended", || ended(&user, &id) == 1);
    answered(&user, &id, "good evening");
    assert_eq!(holds(&prompts(&user, "opencode"), "good evening"), 1);
    assert_eq!(holds(&prompts(&user, "claude"), "good evening"), 0);
    assert_eq!(agent(&user, &id)["taken"]["model"], large.as_str());
}

#[test]
fn a_limited_bot_goes_on_at_once_with_another_provider() {
    let user = user();
    let id = on(&user, "claude");
    answered(&user, &id, "good morning");
    send(&user, &id, "ship the export");
    eventually("its limit", || show(&user, &id)["quota"].is_object());
    // Which is Claude's: the other provider answers the same message.
    let script = json!({"models": models("opencode"), "turns": [{"when": "", "do": [
        {"mcp": {"tool": "tell", "arguments": {"text": "Shipped."}}}]}]});
    user.provider_script("opencode", script);

    moved(&user, &id, "opencode");

    eventually("it goes on there", || {
        holds(&prompts(&user, "opencode"), "ship the export") > 0 && rests(&user, &id)
    });
    assert_eq!(show(&user, &id)["quota"], Value::Null);
}

#[test]
fn a_change_of_provider_given_up_leaves_the_bot_where_it_is() {
    let user = user();
    let [small, large] = models("claude");
    let id = made(&user, json!({"bot": large})).unwrap();
    answered(&user, &id, "good morning");
    moved(&user, &id, "codex");
    set(&user, &id, json!({"bot_provider": "claude", "bot": small})).unwrap();
    assert_eq!(show(&user, &id)["models"]["bot_provider"], "claude");
    answered(&user, &id, "good evening");
    assert_eq!(prompts(&user, "codex"), Vec::<String>::new());
    let runs = agent(&user, &id);
    assert_eq!(runs["provider"], "claude");
    assert_eq!(runs["taken"]["model"], small.as_str(), "{runs:#}");
}

#[test]
fn the_account_of_a_bot_is_not_carried_to_another_provider() {
    let user = user();
    account(&user, "work");
    let id = on(&user, "claude");
    user.call("bot.set", json!({"bot": id, "account": "work"}))
        .unwrap();
    answered(&user, &id, "good morning");
    assert_eq!(agent(&user, &id)["account"], "work");
    let offered = show(&user, &id)["accounts_by_provider"].clone();
    assert_eq!(offered["claude"].as_array().unwrap().len(), 2);
    assert_eq!(offered["codex"], json!([]), "one account: none to choose");

    moved(&user, &id, "codex");

    let shown = show(&user, &id);
    assert_eq!(shown["account"], Value::Null, "{shown:#}");
    assert_eq!(shown["accounts"], json!([]), "{shown:#}");
    answered(&user, &id, "good evening");
    assert_eq!(agent(&user, &id)["account"], "Default");
    // Back there, it is on the active one: nothing is remembered of the other.
    moved(&user, &id, "claude");
    answered(&user, &id, "good night");
    let runs = agent(&user, &id);
    assert_eq!(
        (&runs["provider"], &runs["account"]),
        (&json!("claude"), &json!("Default"))
    );
}

#[test]
fn a_provider_that_is_not_ready_is_refused_with_its_reason() {
    let user = user();
    enable(&user, &["claude", "opencode"]);
    models_known_of(&user, &["claude", "opencode"]);
    let id = on(&user, "claude");
    let before = show(&user, &id)["models"].clone();
    for (changes, why) in [
        (json!({"bot_provider": "codex"}), "codex is not enabled"),
        (
            json!({"bot_provider": "gemini"}),
            "there is no provider gemini",
        ),
        (
            json!({"bot_provider": "opencode", "bot": "claude-large"}),
            "opencode offers no model claude-large",
        ),
        (
            json!({"sessions_provider": "codex"}),
            "codex is not enabled",
        ),
        (
            json!({"helpers_provider": "opencode", "helpers": "claude-large"}),
            "opencode offers no model claude-large",
        ),
    ] {
        let (_, said) = set(&user, &id, changes.clone()).unwrap_err();
        assert!(said.contains(why), "{changes}: {said}");
        assert_eq!(show(&user, &id)["models"], before, "{changes}");
    }
    let (_, said) = made(&user, json!({"bot_provider": "codex"})).unwrap_err();
    assert!(said.contains("codex is not enabled"), "{said}");
    let bots = user.call("bot.list", json!({})).unwrap();
    assert_eq!(bots["bots"].as_array().unwrap().len(), 1, "none is made");
    answered(&user, &id, "good evening");
    assert_eq!(agent(&user, &id)["provider"], "claude");
}

fn models_known_of(user: &User, providers: &[&str]) {
    eventually("their models listed", || {
        let listed = user.call("provider.list", json!({})).unwrap();
        let listed = listed["providers"].as_array().unwrap().clone();
        listed
            .iter()
            .filter(|provider| providers.iter().any(|name| provider["name"] == *name))
            .all(|provider| provider["models"].is_array())
    });
}

#[test]
fn a_session_and_a_helper_start_on_the_provider_their_choice_names() {
    let user = user();
    models_known(&user);
    let large = &models("opencode")[1];
    let id = made(
        &user,
        json!({"sessions_provider": "opencode", "sessions": large,
            "helpers_provider": "codex"}),
    )
    .unwrap();

    worked(&user, "claude", &id);

    assert_eq!(holds(&prompts(&user, "opencode"), "Fix the login."), 1);
    assert_eq!(holds(&prompts(&user, "codex"), "Read the export code."), 1);
    let session = user.call("agent.list", json!({})).unwrap()["agents"][0].clone();
    assert_eq!(session["provider"], "opencode", "{session:#}");
    assert_eq!(session["model"], large.as_str(), "{session:#}");
}

#[test]
fn a_bot_stored_before_keeps_its_provider_its_models_and_its_account() {
    let user = user();
    account(&user, "work");
    // As a released client says them: no provider.
    let [small, large] = models("claude");
    let id = made(
        &user,
        json!({"bot": large, "sessions": small, "helpers": null}),
    )
    .unwrap();
    user.call("bot.set", json!({"bot": id, "account": "work"}))
        .unwrap();
    enable_new_sessions_on(&user, "codex");
    assert!(user.run(&["daemon", "stop"]).status.success());
    user.status();

    let shown = show(&user, &id);
    let kept = &shown["models"];
    assert_eq!(kept["bot_provider"], "claude", "{shown:#}");
    assert_eq!(kept["bot"], large.as_str());
    assert_eq!(kept["sessions"], small.as_str());
    assert_eq!(kept["sessions_provider"], Value::Null);
    assert_eq!(shown["account"], "work");
    answered(&user, &id, "good morning");
    let runs = agent(&user, &id);
    assert_eq!(
        (&runs["provider"], &runs["account"]),
        (&json!("claude"), &json!("work"))
    );

    // Its sessions' model was one of the provider it had: it stays that one.
    moved(&user, &id, "opencode");
    let kept = show(&user, &id)["models"].clone();
    assert_eq!(kept["sessions"], small.as_str());
    assert_eq!(kept["sessions_provider"], "claude", "{kept:#}");
    assert_eq!(kept["helpers_provider"], Value::Null, "left alone");
}

fn enable_new_sessions_on(user: &User, provider: &str) {
    user.call("provider.set_new_session", json!({"provider": provider}))
        .unwrap();
}

#[test]
fn a_released_client_that_names_no_provider_changes_none() {
    let user = user();
    let id = made(
        &user,
        json!({"bot_provider": "opencode", "sessions_provider": "codex",
            "helpers_provider": "claude"}),
    )
    .unwrap();
    answered(&user, &id, "good morning");

    // The models whole, as 0.7.8 sends them.
    let large = &models("opencode")[1];
    user.call(
        "bot.set",
        json!({"bot": id, "models": {"bot": large, "bot_effort": null, "sessions": null,
            "sessions_effort": null, "helpers": null, "helpers_effort": null}}),
    )
    .unwrap();

    let kept = show(&user, &id)["models"].clone();
    assert_eq!(kept["bot"], large.as_str());
    assert_eq!(kept["bot_provider"], "opencode", "{kept:#}");
    assert_eq!(kept["sessions_provider"], "codex", "{kept:#}");
    assert_eq!(kept["helpers_provider"], "claude", "{kept:#}");
    // Said as null by one that knows them, they are the bot's own again.
    set(&user, &id, json!({"sessions_provider": null})).unwrap();
    let kept = show(&user, &id)["models"].clone();
    assert_eq!(kept["sessions_provider"], Value::Null);
}

#[test]
fn the_command_line_chooses_a_bots_provider_and_says_it() {
    let user = user();
    models_known(&user);
    let ran = |args: &[&str]| {
        let output = user.run(args);
        let error = String::from_utf8_lossy(&output.stderr).into_owned();
        assert!(output.status.success(), "{args:?}: {error}");
        String::from_utf8_lossy(&output.stdout).into_owned()
    };
    ran(&[
        "bot",
        "create",
        "Ada",
        "--provider",
        "codex",
        "--model",
        "codex-large",
    ]);
    let said = ran(&["bot", "show", "Ada"]);
    assert!(said.contains("Runs on: Codex · codex-large"), "{said}");
    assert!(said.contains("Sessions on: Codex · "), "{said}");

    // Another provider, on the model it recommends.
    ran(&["bot", "set", "Ada", "--provider", "opencode"]);
    let shown = show(&user, "Ada");
    assert_eq!(shown["models"]["bot_provider"], "opencode", "{shown:#}");
    assert_eq!(shown["models"]["bot"], Value::Null, "{shown:#}");
    let refused = user.run(&["bot", "set", "Ada", "--provider", "gemini"]);
    assert!(!refused.status.success());
    let why = String::from_utf8_lossy(&refused.stderr).into_owned();
    assert!(why.contains("there is no provider gemini"), "{why}");
}

#[test]
fn a_bot_makes_a_bot_on_the_provider_it_names() {
    let user = user();
    let id = on(&user, "claude");
    answered(&user, &id, "make a bot");
    let nova = show(&user, "Nova");
    assert_eq!(nova["models"]["bot_provider"], "opencode", "{nova:#}");
    assert_eq!(nova["models"]["bot"], "opencode-large", "{nova:#}");
}

/// What a bot is told when its provider's account is refused.
fn refused(result: Result<impl std::fmt::Debug, (String, String)>) -> String {
    result.unwrap_err().1
}

#[test]
fn a_bot_is_made_on_opencode_and_moved_to_it_with_no_sign_in_file_and_no_key() {
    let user = user_with_no_opencode_sign_in();

    // Made on it, as a session is started there.
    let made_there = on(&user, "opencode");
    let shown = show(&user, &made_there);
    assert_eq!(shown["models"]["bot_provider"], "opencode", "{shown:#}");
    assert_eq!(shown["runs_on"]["provider"], "opencode", "{shown:#}");
    answered(&user, &made_there, "good morning");
    assert_eq!(holds(&prompts(&user, "opencode"), "good morning"), 1);
    assert_eq!(agent(&user, &made_there)["provider"], "opencode");

    // Moved to it: the very change of place every session has.
    let moved_there = on(&user, "claude");
    answered(&user, &moved_there, "good morning");
    moved(&user, &moved_there, "opencode");
    answered(&user, &moved_there, "good evening");
    assert_eq!(holds(&prompts(&user, "opencode"), "good evening"), 1);
    assert_eq!(agent(&user, &moved_there)["provider"], "opencode");
}

#[test]
fn the_provider_of_its_sessions_and_of_its_helpers_needs_no_sign_in_file_either() {
    let user = user_with_no_opencode_sign_in();

    let id = made(
        &user,
        json!({"sessions_provider": "opencode", "helpers_provider": "opencode"}),
    )
    .unwrap();
    let shown = show(&user, &id);
    assert_eq!(
        shown["models"]["sessions_provider"], "opencode",
        "{shown:#}"
    );
    assert_eq!(shown["models"]["helpers_provider"], "opencode", "{shown:#}");

    // And changed later, on a bot that has them elsewhere.
    let other = on(&user, "claude");
    set(&user, &other, json!({"sessions_provider": "opencode"})).unwrap();
    set(&user, &other, json!({"helpers_provider": "opencode"})).unwrap();
    let shown = show(&user, &other);
    assert_eq!(
        shown["models"]["sessions_provider"], "opencode",
        "{shown:#}"
    );
    assert_eq!(shown["models"]["helpers_provider"], "opencode", "{shown:#}");
}

#[test]
fn an_added_account_with_no_sign_in_file_is_refused_as_before() {
    let user = user_with_no_opencode_sign_in();
    let folder = user.path("opencode-work");
    std::fs::create_dir_all(&folder).unwrap();
    user.call(
        "provider.add_account",
        json!({"provider": "opencode", "name": "Work", "folder": folder}),
    )
    .unwrap();
    let id = on(&user, "claude");
    let mut models = show(&user, &id)["models"].clone();
    models["bot_provider"] = json!("opencode");

    let said = refused(user.call(
        "bot.set",
        json!({"bot": id, "models": models, "account": "Work"}),
    ));

    assert!(
        said.contains("OpenCode account Work is not signed in") && said.contains("choose it again"),
        "{said}"
    );
    assert_eq!(show(&user, &id)["models"]["bot_provider"], "claude");
    // Signed in, it is taken.
    std::fs::create_dir_all(folder.join("opencode")).unwrap();
    std::fs::write(folder.join("opencode/auth.json"), "invented").unwrap();
    user.call(
        "bot.set",
        json!({"bot": id, "models": models, "account": "Work"}),
    )
    .unwrap();
}

#[test]
fn a_session_a_bot_and_bot_show_say_the_same_of_the_same_machine() {
    let user = user_with_no_opencode_sign_in();

    // A session starts on OpenCode without a word.
    let started = user
        .call(
            "agent.start",
            json!({"project": "app", "message": "hello", "provider": "opencode"}),
        )
        .unwrap();
    assert_eq!(started["agent"]["provider"], "opencode", "{started:#}");
    // A bot is made on it, and its settings say where it runs.
    let id = on(&user, "opencode");
    let shown = show(&user, &id);
    assert_eq!(shown["runs_on"]["provider"], "opencode", "{shown:#}");
    answered(&user, &id, "good morning");
    assert_eq!(agent(&user, &id)["provider"], "opencode");
    assert_eq!(agent(&user, &id)["state_reason"], Value::Null);
}
