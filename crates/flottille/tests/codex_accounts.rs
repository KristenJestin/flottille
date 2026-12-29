//! Several Codex accounts (#2652, `docs/agents.md`, "Accounts"), by the rule and the code of
//! Claude's: each a folder of the user's where Codex keeps its sign-in, linked in a `CODEX_HOME` of
//! Flottille's of its own. The daemon drives Flottille's Codex bridge in front of the fake `codex`,
//! which says which login its `CODEX_HOME` holds. No real Codex runs, and every login is invented.

use crate::common;

use std::path::PathBuf;
use std::time::{Duration, Instant};

use common::User;
use common::mcp::Mcp;
use serde_json::{Value, json};

const WEEK: u64 = 10_080;

fn eventually(what: &str, check: impl Fn() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(30);
    while !check() {
        assert!(Instant::now() < deadline, "{what} never happened");
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// A user signed in to Codex on the first account, and a project `app`: Codex alone is enabled.
fn user() -> User {
    of(User::with_fake_codex())
}

fn of(user: User) -> User {
    user.write_providers("[claude]\nenabled = false\n[codex]\nenabled = true\n");
    login(&user, "home/.codex", "first");
    let folder = user.path("work/app");
    user.git_init(&folder);
    std::fs::write(folder.join("README.md"), "app\n").unwrap();
    user.git(&folder, &["add", "."]);
    user.git(&folder, &["commit", "--quiet", "-m", "start"]);
    user.call("project.add", json!({"folder": folder, "name": "app"}))
        .unwrap();
    user
}

/// A folder of Codex's signed in with an invented login, which holds `login`.
fn login(user: &User, folder: &str, login: &str) -> PathBuf {
    let folder = user.path(folder);
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("auth.json"), login).unwrap();
    folder
}

/// Another Codex account of the user's, signed in: its folder.
fn account(user: &User, name: &str) -> PathBuf {
    let folder = login(user, &format!("codex-{name}"), name);
    user.call(
        "provider.add_account",
        json!({"provider": "codex", "name": name, "folder": folder}),
    )
    .unwrap();
    folder
}

fn activate(user: &User, provider: &str, name: &str) {
    user.call(
        "provider.set_account",
        json!({"provider": provider, "name": name}),
    )
    .unwrap();
}

fn agent(user: &User, id: &str) -> Value {
    user.call("agent.show", json!({"agent": id})).unwrap()["agent"].clone()
}

fn at_rest(user: &User, id: &str) {
    eventually("its turn", || {
        let shown = user.call("agent.show", json!({"agent": id})).unwrap();
        let events = shown["events"].as_array().unwrap();
        shown["agent"]["state"] == "idle"
            && events
                .iter()
                .any(|event| event["name"] == "agent.turn_ended")
    });
}

/// A session of `app` in Full, at rest after `message`.
fn session(user: &User, message: &str) -> String {
    let asked = json!({"project": "app", "message": message, "gate_mode": "full"});
    let started = user.call("agent.start", asked).unwrap();
    let id = started["agent"]["id"].as_str().unwrap().to_owned();
    at_rest(user, &id);
    id
}

/// The messages the fake `codex` read, of one method, each with the pid that read it.
fn sent(user: &User, method: &str) -> Vec<(Value, Value)> {
    let read = user.codex_received().into_iter();
    read.filter(|entry| entry["received"]["method"] == method)
        .map(|entry| (entry["pid"].clone(), entry["received"]["params"].clone()))
        .collect()
}

/// The `CODEX_HOME` of the fake `codex` of that pid, and the sign-in linked there.
fn home_of(user: &User, pid: &Value) -> (PathBuf, PathBuf) {
    let received = user.codex_received();
    let started = received
        .iter()
        .find(|entry| entry["pid"] == *pid && entry["started"].is_object())
        .unwrap();
    let home = PathBuf::from(started["started"]["env"]["CODEX_HOME"].as_str().unwrap());
    let link = std::fs::read_link(home.join("auth.json")).unwrap();
    (home, link)
}

/// The home and the sign-in of the turn whose prompt holds `text`.
fn ran(user: &User, text: &str) -> (PathBuf, PathBuf) {
    let turns = sent(user, "turn/start");
    let (pid, _) = turns
        .iter()
        .rfind(|(_, turn)| turn["input"].to_string().contains(text))
        .unwrap_or_else(|| panic!("no turn holds {text}"));
    home_of(user, pid)
}

/// The tools of the session whose thread is the last one started.
fn tools(user: &User) -> Mcp {
    let (_, thread) = sent(user, "thread/start").pop().unwrap();
    let server = &thread["config"]["mcp_servers"]["flottille"];
    let authorization = server["http_headers"]["Authorization"].as_str().unwrap();
    Mcp::initialize(server["url"].as_str().unwrap(), authorization)
}

fn accounts(user: &User) -> Value {
    let listed = user.call("provider.list", json!({})).unwrap();
    let providers = listed["providers"].as_array().unwrap();
    let codex = providers.iter().find(|p| p["name"] == "codex").unwrap();
    codex["accounts"].clone()
}

#[test]
fn a_codex_account_is_added_listed_and_removed_by_the_rule_of_claude_s() {
    let user = user();
    let work = user.path("codex-Work");
    std::fs::create_dir_all(&work).unwrap();
    let add = |provider: &str, name: &str, folder: &PathBuf| {
        user.call(
            "provider.add_account",
            json!({"provider": provider, "name": name, "folder": folder}),
        )
    };
    add("codex", "Work", &work).unwrap();
    let first = user.path("home/.codex");
    assert_eq!(
        accounts(&user),
        json!([
            {"name": "Default", "folder": first, "signed_in": true, "active": true},
            {"name": "Work", "folder": work, "signed_in": false, "active": false},
        ])
    );

    // The same name with another program, but never the same folder.
    let (_, why) = add("claude", "Work", &work).unwrap_err();
    assert!(why.contains("the account Work of Codex already"), "{why}");
    let claude = user.path("claude-work");
    std::fs::create_dir_all(&claude).unwrap();
    add("claude", "Work", &claude).unwrap();
    let (_, why) = add("opencode", "Work", &user.path("elsewhere")).unwrap_err();
    assert!(why.contains("OpenCode has a single account"), "{why}");

    // Not signed in, it starts nothing, and the command to sign in is Codex's own.
    activate(&user, "codex", "Work");
    let asked = json!({"project": "app", "message": "hello"});
    let started = user.call("agent.start", asked).unwrap();
    let id = started["agent"]["id"].as_str().unwrap();
    eventually("it fails", || agent(&user, id)["state"] == "failed");
    let why = agent(&user, id)["state_reason"].to_string();
    let command = format!("CODEX_HOME={} codex login", work.display());
    assert!(
        why.contains("this machine's Codex account Work is not signed in")
            && why.contains(&command),
        "{why}"
    );

    std::fs::write(work.join("auth.json"), "Work").unwrap();
    let id = session(&user, "good morning");
    let remove = |provider: &str| {
        user.call(
            "provider.remove_account",
            json!({"provider": provider, "name": "Work"}),
        )
    };
    let (_, why) = remove("codex").unwrap_err();
    assert!(why.contains(&format!("in use by {id}")), "{why}");
    remove("claude").unwrap();
    user.call("agent.stop", json!({"agent": id})).unwrap();
    eventually("it ends", || agent(&user, &id)["state"] == "ended");
    remove("codex").unwrap();
    assert_eq!(accounts(&user).as_array().unwrap().len(), 1);
    let text = std::fs::read_to_string(user.path("config/flottille/providers.toml")).unwrap();
    assert!(text.contains("removed_folders"), "{text}");
}

#[test]
fn a_codex_session_and_its_child_run_on_the_account_chosen_while_a_bot_runs_on_the_other() {
    let user = user();
    let work = account(&user, "Work");
    activate(&user, "codex", "Work");

    let id = session(&user, "hello");
    assert_eq!(agent(&user, &id)["account"], "Work");
    let (home, login) = ran(&user, "hello");
    assert_eq!(login, work.join("auth.json"));

    let asked = json!({"kind": "child", "title": "Columns", "brief": "Name the columns."});
    let launched = tools(&user).call("agent_launch", asked);
    assert!(!launched.error, "{}", launched.text);
    eventually("its child's turn", || {
        sent(&user, "turn/start")
            .iter()
            .any(|(_, turn)| turn.to_string().contains("Name the columns."))
    });
    assert_eq!(ran(&user, "Name the columns."), (home.clone(), login));

    // A bot of the user's on the first account, at the same time.
    let made = user
        .call(
            "bot.create",
            json!({"name": "Ada", "look": {"colour": "#3b82f6"}}),
        )
        .unwrap();
    let bot = made["bot"]["id"].as_str().unwrap().to_owned();
    let offered = user.call("bot.show", json!({"bot": bot})).unwrap()["bot"]["accounts"].clone();
    assert_eq!(offered.as_array().unwrap().len(), 2, "{offered}");
    user.call("bot.set", json!({"bot": bot, "account": "Default"}))
        .unwrap();
    user.call("bot.send", json!({"bot": bot, "message": "good evening"}))
        .unwrap();
    at_rest(&user, &bot);
    let (first, login) = ran(&user, "good evening");
    assert_eq!(login, user.path("home/.codex/auth.json"));
    assert_eq!(first, user.path("data/flottille/agents/codex/codex"));
    assert_ne!(first, home);

    // Each turn is counted on its account, by its name alone: no other program has one.
    let stats = user.call("usage.stats", json!({"by": "account"})).unwrap();
    let groups = stats["groups"].as_array().unwrap();
    let keys: Vec<&str> = groups.iter().map(|g| g["key"].as_str().unwrap()).collect();
    assert_eq!(keys, ["Default", "Work"], "{stats}");
}

#[test]
fn each_account_is_given_with_its_own_limits_and_its_program_with_how_to_sign_in() {
    let user = user();
    account(&user, "Work");
    let resets = seconds_ahead(3600);
    user.codex_script(json!({"accounts": {
        "first": {"limits": limits(67, 300, resets)},
        "Work": {"limits": limits(12, WEEK, resets)},
    }}));
    let codex = || {
        let listed = user.call("provider.list", json!({})).unwrap();
        let providers = listed["providers"].as_array().unwrap();
        providers
            .iter()
            .find(|p| p["name"] == "codex")
            .unwrap()
            .clone()
    };
    assert_eq!(
        codex()["sign_in"],
        json!({"variable": "CODEX_HOME", "command": "codex login", "then": ""})
    );
    assert!(
        codex()["accounts"][0].get("limits").is_none(),
        "not said yet"
    );

    session(&user, "hello");
    activate(&user, "codex", "Work");
    session(&user, "good morning");

    let said = |at: usize| {
        let window = &codex()["accounts"][at]["limits"][0];
        (window["minutes"].clone(), window["used_percent"].clone())
    };
    eventually("each says its own", || {
        said(0) == (json!(300), json!(67)) && said(1) == (json!(WEEK), json!(12))
    });
}

#[test]
fn the_folder_of_an_account_is_made_when_it_is_not_there() {
    use std::os::unix::fs::PermissionsExt as _;
    let user = user();
    // Codex signs in to no folder that is not there.
    let folder = user.path("accounts/codex-work");
    let add = |name: &str, folder: &PathBuf| {
        user.call(
            "provider.add_account",
            json!({"provider": "codex", "name": name, "folder": folder}),
        )
    };
    add("Work", &folder).unwrap();
    let mode = std::fs::metadata(&folder).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o700);

    // What cannot be made is refused, and what is refused makes nothing.
    std::fs::write(user.path("a-file"), "").unwrap();
    let (_, why) = add("Home", &user.path("a-file/codex")).unwrap_err();
    assert!(why.contains("could not be made"), "{why}");
    let elsewhere = user.path("elsewhere");
    add("Work", &elsewhere).unwrap_err();
    assert!(!elsewhere.exists());
    assert_eq!(accounts(&user).as_array().unwrap().len(), 2);
}

/// The limits of an account as Codex says them, and the turn it refuses at its limit.
fn limits(used: u64, minutes: u64, resets: u64) -> Value {
    json!({"limitId": "codex", "primary": {"usedPercent": used, "windowDurationMins": minutes,
        "resetsAt": resets}, "secondary": null})
}

fn refuses(text: &str) -> Value {
    json!([{"when": text, "do": [], "error": {"message": "You've hit your usage limit.",
        "codexErrorInfo": "usageLimitExceeded"}}])
}

/// Seconds since the epoch, `ahead` from now, as Codex says a reset.
fn seconds_ahead(ahead: u64) -> u64 {
    let now = std::time::SystemTime::now();
    now.duration_since(std::time::UNIX_EPOCH).unwrap().as_secs() + ahead
}

#[test]
fn a_codex_account_at_its_limit_stops_its_sessions_alone_and_one_goes_on_on_the_other() {
    let user = user();
    account(&user, "Work");
    let resets = seconds_ahead(3600);
    user.codex_script(json!({"accounts": {
        "first": {"limits": limits(100, 300, resets), "turns": refuses("ship the export")},
        "Work": {"limits": limits(12, 300, resets)},
    }}));
    let limited = session(&user, "hello");
    activate(&user, "codex", "Work");
    let other = session(&user, "good morning");
    let places = || agent(&user, &limited)["places"].clone();
    eventually("how much of each is used is known", || {
        places()[0]["used"] == 100 && places()[1]["used"] == 12
    });

    for id in [&limited, &other] {
        user.call(
            "agent.send",
            json!({"agent": id, "message": "ship the export"}),
        )
        .unwrap();
    }
    eventually("its limit", || agent(&user, &limited)["quota"].is_object());
    at_rest(&user, &other);
    assert_eq!(agent(&user, &other)["quota"], Value::Null);
    assert_eq!(agent(&user, &limited)["quota"]["account"], "Codex");
    let there = places();
    assert_eq!(there[1]["title"], "Codex · Work", "{there}");

    // Several: the one it goes on is named.
    let go_on = |asked: Value| user.call("agent.account", asked);
    let (_, why) = go_on(json!({"agent": limited, "provider": "codex"})).unwrap_err();
    assert!(why.contains("it can continue on Codex · Work"), "{why}");
    let native = agent(&user, &limited)["native_id"].clone();
    go_on(json!({"agent": limited, "provider": "codex", "account": "Work"})).unwrap();
    eventually("it goes on there", || {
        let now = agent(&user, &limited);
        now["account"] == "Work" && now["quota"].is_null() && now["state"] == "idle"
    });
    let (home, _) = ran(&user, "ship the export");
    assert_ne!(home, user.path("data/flottille/agents/codex/codex"));

    // The thread it had is deleted where it is: in the folder of the account it ran on.
    let deleted = || {
        sent(&user, "thread/delete")
            .into_iter()
            .find(|(_, asked)| asked["threadId"] == native)
    };
    eventually("its first thread is deleted", || deleted().is_some());
    let (home, _) = home_of(&user, &deleted().unwrap().0);
    assert_eq!(home, user.path("data/flottille/agents/codex/codex"));
}

/// Some plans have the week alone, which Codex gives first.
#[test]
fn an_account_whose_only_limit_is_the_week_waits_for_its_reset_and_resumes() {
    let user = of(User::with_fake_codex().with_env("FLOTTILLE_TEST_CLOCK", "1"));
    let days = 5 * 86_400;
    let resets = seconds_ahead(days);
    user.codex_script(json!({"limits": limits(100, WEEK, resets), "turns": refuses("ship it")}));
    let id = session(&user, "hello");
    let listed = || {
        let listed = user.call("provider.list", json!({})).unwrap();
        let providers = listed["providers"].as_array().unwrap().clone();
        let codex = providers.into_iter().find(|p| p["name"] == "codex");
        codex.unwrap()["limits"].clone()
    };
    let week = json!([{"minutes": WEEK, "used_percent": 100, "resets_at": resets * 1000}]);
    eventually("its limit is listed", || listed() == week);
    let said = String::from_utf8(user.run(&["provider", "list"]).stdout).unwrap();
    assert!(said.contains("Weekly limit: 100% used, resets "), "{said}");
    assert!(!said.contains("5-hour"), "{said}");

    user.call("agent.send", json!({"agent": id, "message": "ship it"}))
        .unwrap();
    eventually("the limit", || agent(&user, &id)["quota"].is_object());
    let quota = agent(&user, &id)["quota"].clone();
    assert_eq!(quota["limit"], "Weekly", "{quota}");
    assert_eq!(quota["reset_at"], resets * 1000);

    user.codex_script(json!({"limits": limits(0, WEEK, resets + 7 * 86_400)}));
    user.call("test.advance", json!({"ms": (days + 600) * 1000}))
        .unwrap();
    eventually("it goes on", || {
        sent(&user, "turn/start")
            .iter()
            .any(|(_, turn)| turn.to_string().contains("Your quota has reset"))
    });
    eventually("it no longer waits", || {
        agent(&user, &id)["quota"].is_null()
    });
}

/// The account a Codex session of before keeps is the one of Claude its children take: never taken
/// for a Codex account of that name.
#[test]
fn a_codex_session_of_before_goes_on_where_it_was_whatever_claude_s_accounts() {
    let user = user();
    let claude = user.path("claude-work");
    std::fs::create_dir_all(&claude).unwrap();
    std::fs::write(claude.join(".credentials.json"), "not even JSON").unwrap();
    user.call(
        "provider.add_account",
        json!({"provider": "claude", "name": "Work", "folder": claude}),
    )
    .unwrap();
    activate(&user, "claude", "Work");
    let id = session(&user, "hello");
    assert_eq!(agent(&user, &id)["account"], "Default");
    let native = agent(&user, &id)["native_id"].clone();

    account(&user, "Work");
    activate(&user, "codex", "Work");
    assert!(user.run(&["daemon", "stop"]).status.success());
    // As a build of before leaves its store: it made no such table, and named Claude's account.
    let store = rusqlite::Connection::open(user.path("state/flottille/flottille.db")).unwrap();
    let named: String = store
        .query_row("SELECT account FROM agents WHERE id = ?1", [&id], |row| {
            row.get(0)
        })
        .unwrap();
    assert_eq!(named, "Work");
    store.execute_batch("DROP TABLE agent_accounts;").unwrap();
    drop(store);
    user.status();

    user.call(
        "agent.send",
        json!({"agent": id, "message": "good evening"}),
    )
    .unwrap();
    eventually("it goes on", || {
        sent(&user, "turn/start")
            .iter()
            .any(|(_, turn)| turn.to_string().contains("good evening"))
    });
    let now = agent(&user, &id);
    assert_eq!(
        (&now["native_id"], &now["account"]),
        (&native, &json!("Default"))
    );
    let (home, login) = ran(&user, "good evening");
    assert_eq!(home, user.path("data/flottille/agents/codex/codex"));
    assert_eq!(login, user.path("home/.codex/auth.json"));
}

/// How many start checks were made to their end: the last process of one has an API key.
fn checks(user: &User) -> usize {
    let made = std::fs::read_to_string(user.path("codex/checks.jsonl")).unwrap_or_default();
    made.lines().filter(|line| line.contains("apikey")).count()
}

#[test]
fn two_codex_accounts_with_two_catalogues_are_not_checked_again_in_turn() {
    let user = user();
    account(&user, "Work");
    let served = |model: &str| json!({"models": [{"slug": model, "visibility": "list"}]});
    user.codex_script(json!({"accounts": {
        "first": {"catalogue": served("gpt-first")},
        "Work": {"catalogue": served("gpt-work")},
    }}));
    session(&user, "apricot");
    activate(&user, "codex", "Work");
    session(&user, "bramble");
    let made = checks(&user);

    let mut ran_there = Vec::new();
    for (account, message) in [
        ("Default", "cherry"),
        ("Work", "damson"),
        ("Default", "elderberry"),
    ] {
        activate(&user, "codex", account);
        let id = session(&user, message);
        let shown = agent(&user, &id);
        assert_eq!(shown["account"], account);
        let turns = sent(&user, "turn/start");
        let of_it = turns
            .iter()
            .find(|(_, turn)| turn["threadId"] == shown["native_id"]);
        ran_there.push(home_of(&user, &of_it.unwrap().0).0);
    }

    assert_eq!(checks(&user), made);
    for (home, model) in ran_there.iter().zip(["gpt-first", "gpt-work", "gpt-first"]) {
        let models = home.parent().unwrap().join("models.json");
        let text = std::fs::read_to_string(&models).unwrap();
        assert!(text.contains(model), "{}: {text}", models.display());
    }
}

#[test]
fn a_key_in_the_environment_goes_over_every_codex_account() {
    let user = of(User::with_fake_codex().with_env("CODEX_ACCESS_TOKEN", "an-invented-token"));
    std::fs::remove_file(user.path("home/.codex/auth.json")).unwrap();

    let id = session(&user, "hello");

    assert_eq!(agent(&user, &id)["account"], "Default");
}

/// Two programs' accounts of one name are two accounts, and what Codex spent before it had several
/// was the first one's.
#[test]
fn the_usage_of_two_programs_accounts_of_one_name_is_not_summed() {
    let user = user();
    let store = rusqlite::Connection::open(user.path("state/flottille/flottille.db")).unwrap();
    store.busy_timeout(Duration::from_secs(10)).unwrap();
    let at = seconds_ahead(0) * 1000 - 3_600_000;
    for (provider, account, input) in [
        ("claude", "Default", 1),
        ("claude", "Work", 10),
        ("codex", "Work", 100),
        ("codex", "Home", 1_000),
        ("codex", "", 10_000),
        ("opencode", "", 100_000),
    ] {
        store
            .execute(
                "INSERT INTO turn_usage (agent, session, project, provider, role, model, \
                 started_at, ended_at, stop_reason, input, output, cache_read, cache_write, \
                 account) VALUES ('a1', 'a1', 'app', ?1, 'lead', 'm', ?2, ?2, 'end_turn', ?3, 0, \
                 0, NULL, ?4)",
                rusqlite::params![provider, at, input, account],
            )
            .unwrap();
    }

    let stats = user.call("usage.stats", json!({"by": "account"})).unwrap();

    let said: Vec<(&str, u64)> = stats["groups"]
        .as_array()
        .unwrap()
        .iter()
        .map(|g| (g["key"].as_str().unwrap(), g["input"].as_u64().unwrap()))
        .collect();
    assert_eq!(
        said,
        [
            ("", 100_000),
            ("Claude · Default", 1),
            ("Claude · Work", 10),
            ("Codex · Default", 10_000),
            ("Codex · Work", 100),
            ("Home", 1_000),
        ]
    );
}

/// What the start check found of one account's catalogue is nothing of the other's.
#[test]
fn an_account_whose_catalogue_is_refused_stops_no_session_of_the_other() {
    let user = user();
    account(&user, "Work");
    account(&user, "Home");
    let served = |model: &str| json!({"models": [{"slug": model, "visibility": "list"}]});
    user.codex_script(json!({
        "accounts": {"Work": {"catalogue": served("gpt-bad")}},
        "check": {"tools": ["shell_of_tomorrow"], "when": {"model": "gpt-bad"}},
    }));
    let id = session(&user, "hello");
    let made = user
        .call(
            "bot.create",
            json!({"name": "Ada", "look": {"colour": "#3b82f6"}}),
        )
        .unwrap();
    let bot = made["bot"]["id"].as_str().unwrap().to_owned();
    user.call("bot.set", json!({"bot": bot, "account": "Default"}))
        .unwrap();
    activate(&user, "codex", "Work");
    let asked = json!({"project": "app", "message": "good morning"});
    let started = user.call("agent.start", asked).unwrap();
    assert_eq!(
        started["agent"]["account"], "Work",
        "as `agent.show` says it"
    );
    let refused = started["agent"]["id"].as_str().unwrap();
    eventually("its catalogue is refused", || {
        agent(&user, refused)["state"] == "failed"
    });

    user.call("bot.send", json!({"bot": bot, "message": "good evening"}))
        .unwrap();
    at_rest(&user, &bot);
    ran(&user, "good evening");
    let places = agent(&user, &id)["places"].clone();
    let titles: Vec<&str> = places
        .as_array()
        .unwrap()
        .iter()
        .map(|place| place["title"].as_str().unwrap())
        .collect();
    assert_eq!(titles, ["Codex", "Codex · Home"]);
}

#[test]
fn an_expired_sign_in_names_its_account_and_its_own_command() {
    let user = user();
    let work = account(&user, "Work");
    user.codex_script(json!({"accounts": {"Work": {"account": null}}}));
    activate(&user, "codex", "Work");
    let asked = json!({"project": "app", "message": "hello"});
    let started = user.call("agent.start", asked).unwrap();
    let id = started["agent"]["id"].as_str().unwrap().to_owned();

    let line = format!(
        "Codex's login expired on the account Work: sign in again (run CODEX_HOME={} codex login)",
        work.display()
    );
    eventually("its line", || agent(&user, &id)["state_reason"] == *line);
    assert_eq!(agent(&user, &id)["state"], "idle", "it waits for the user");
}

#[test]
fn the_models_are_read_again_for_the_account_made_active() {
    let user = of(User::with_fake_codex().with_env("FLOTTILLE_TEST_LIST_MODELS", "1"));
    account(&user, "Work");
    let model = |name: &str| {
        json!([{"id": name, "model": name, "displayName": name, "description": "",
            "hidden": false, "isDefault": true, "defaultReasoningEffort": "low",
            "supportedReasoningEfforts": [{"reasoningEffort": "low", "description": ""}]}])
    };
    user.codex_script(json!({"models": model("gpt-first"),
        "accounts": {"Work": {"models": model("gpt-work")}}}));
    let reads = |name: &str| {
        let listed = user.call("provider.list", json!({})).unwrap();
        let providers = listed["providers"].as_array().unwrap();
        let codex = providers.iter().find(|p| p["name"] == "codex").unwrap();
        codex["models"].to_string().contains(name) && codex["models_outdated"] == false
    };
    activate(&user, "codex", "Work");
    eventually("Work's models", || reads("gpt-work"));

    activate(&user, "codex", "Default");
    eventually("the first one's models", || reads("gpt-first"));
}

/// A bot's settings name the account of its own program: with the others it follows the active one.
#[test]
fn a_bot_follows_the_active_account_of_the_programs_it_does_not_run_on() {
    let user = User::with_fake_providers().with_allowing_judge();
    let file = user.path("config/flottille/providers.toml");
    let before = std::fs::read_to_string(&file).unwrap();
    user.write_providers(&format!("{before}\n[codex]\nenabled = true\n"));
    for folder in ["home/.claude", "claude-work"] {
        std::fs::create_dir_all(user.path(folder)).unwrap();
        std::fs::write(user.path(folder).join(".credentials.json"), "{}").unwrap();
    }
    login(&user, "home/.codex", "first");
    account(&user, "Work");
    account(&user, "Home");
    activate(&user, "codex", "Work");
    let made = user
        .call(
            "bot.create",
            json!({"name": "Ada", "look": {"colour": "#3b82f6"}, "mode": "full"}),
        )
        .unwrap();
    let bot = made["bot"]["id"].as_str().unwrap().to_owned();
    activate(&user, "codex", "Home");
    let folder = user.path("work/app");
    user.git_init(&folder);
    std::fs::write(folder.join("README.md"), "app\n").unwrap();
    user.git(&folder, &["add", "."]);
    user.git(&folder, &["commit", "--quiet", "-m", "start"]);
    user.call("project.add", json!({"folder": folder, "name": "app"}))
        .unwrap();

    // Of Codex's `Work`, active when it was made, it keeps nothing.
    let removed = json!({"provider": "codex", "name": "Work"});
    user.call("provider.remove_account", removed).unwrap();
    user.call("bot.send", json!({"bot": bot, "message": "hello"}))
        .unwrap();
    at_rest(&user, &bot);
    let opened = user.provider_received("claude");
    let opened = opened
        .iter()
        .rfind(|entry| entry["received"]["method"] == "session/new")
        .unwrap();
    let server = &opened["received"]["params"]["mcpServers"][0];
    let headers = server["headers"].as_array().unwrap();
    let authorization = headers.iter().find(|h| h["name"] == "Authorization");
    let authorization = authorization.unwrap()["value"].as_str().unwrap();
    let mcp = Mcp::initialize(server["url"].as_str().unwrap(), authorization);
    let launched = mcp.call(
        "agent_launch",
        json!({"kind": "child", "title": "Columns", "brief": "Name the columns.",
            "provider": "codex"}),
    );
    assert!(!launched.error, "{}", launched.text);
    let tree = user.call("agent.tree", json!({"agent": bot})).unwrap();
    let child = &tree["agents"][1]["agent"];
    assert_eq!(
        (&child["provider"], &child["account"]),
        (&json!("codex"), &json!("Home"))
    );
}
