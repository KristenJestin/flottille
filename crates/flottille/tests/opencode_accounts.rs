//! Several OpenCode accounts (#2653, `docs/agents.md`, "Accounts"), by the rule and the code of the
//! other programs': each a data folder of the user's (`$XDG_DATA_HOME`), whose
//! `opencode/auth.json` OpenCode reads and writes back itself. The daemon drives a fake ACP agent
//! that records the folders it was started with. No real OpenCode runs, and every login is invented.

use crate::common;

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use common::User;
use common::mcp::Mcp;
use serde_json::{Value, json};

fn eventually(what: &str, check: impl Fn() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(30);
    while !check() {
        assert!(Instant::now() < deadline, "{what} never happened");
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// A user signed in to OpenCode on the first account, and a project `app`: OpenCode alone is
/// enabled.
fn user() -> User {
    of(User::with_fake_providers())
}

fn of(user: User) -> User {
    user.write_providers("[claude]\nenabled = false\n[opencode]\nenabled = true\n");
    login(&user, "data");
    let folder = user.path("work/app");
    user.git_init(&folder);
    std::fs::write(folder.join("README.md"), "app\n").unwrap();
    user.git(&folder, &["add", "."]);
    user.git(&folder, &["commit", "--quiet", "-m", "start"]);
    user.call("project.add", json!({"folder": folder, "name": "app"}))
        .unwrap();
    user
}

/// A data folder signed in with an invented login, as OpenCode keeps it there.
fn login(user: &User, folder: &str) -> PathBuf {
    let folder = user.path(folder);
    std::fs::create_dir_all(folder.join("opencode")).unwrap();
    std::fs::write(folder.join("opencode/auth.json"), "invented").unwrap();
    folder
}

fn add(user: &User, provider: &str, name: &str, folder: &Path) -> Result<Value, String> {
    let asked = json!({"provider": provider, "name": name, "folder": folder});
    user.call("provider.add_account", asked)
        .map_err(|(_, why)| why)
}

/// Another OpenCode account of the user's, signed in: its folder.
fn account(user: &User, name: &str) -> PathBuf {
    let folder = login(user, &format!("opencode-{name}"));
    add(user, "opencode", name, &folder).unwrap();
    folder
}

fn activate(user: &User, name: &str) {
    let asked = json!({"provider": "opencode", "name": name});
    user.call("provider.set_account", asked).unwrap();
}

fn agent(user: &User, id: &str) -> Value {
    user.call("agent.show", json!({"agent": id})).unwrap()["agent"].clone()
}

fn start(user: &User, message: &str) -> String {
    let asked = json!({"project": "app", "message": message, "gate_mode": "full"});
    let started = user.call("agent.start", asked).unwrap();
    started["agent"]["id"].as_str().unwrap().to_owned()
}

/// A session of `app` in Full, at rest after `message`.
fn session(user: &User, message: &str) -> String {
    let id = start(user, message);
    eventually("its turn", || {
        prompted(user, message).is_some() && agent(user, &id)["state"] == "idle"
    });
    id
}

/// The pid of the fake agent whose prompt holds `text`.
fn prompted(user: &User, text: &str) -> Option<Value> {
    let received = user.provider_received("opencode");
    let prompt = received.iter().rfind(|entry| {
        entry["received"]["method"] == "session/prompt"
            && entry["received"]["params"].to_string().contains(text)
    });
    prompt.map(|entry| entry["pid"].clone())
}

/// The environment of the fake agent whose prompt holds `text`.
fn environment(user: &User, text: &str) -> Value {
    let pid = prompted(user, text).unwrap_or_else(|| panic!("no prompt holds {text}"));
    let received = user.provider_received("opencode");
    let started = received
        .iter()
        .find(|entry| entry["pid"] == pid && entry["started"] == true);
    started.unwrap()["env"].clone()
}

/// The data folder it ran on.
fn data(user: &User, text: &str) -> PathBuf {
    let environment = environment(user, text);
    PathBuf::from(environment["XDG_DATA_HOME"].as_str().unwrap())
}

fn listed(user: &User) -> Value {
    let listed = user.call("provider.list", json!({})).unwrap();
    let providers = listed["providers"].as_array().unwrap();
    let found = providers.iter().find(|p| p["name"] == "opencode");
    found.unwrap().clone()
}

/// The tools of the session last opened.
fn tools(user: &User) -> Mcp {
    let received = user.provider_received("opencode");
    let opened = received
        .iter()
        .rfind(|entry| entry["received"]["method"] == "session/new")
        .unwrap();
    let server = &opened["received"]["params"]["mcpServers"][0];
    let headers = server["headers"].as_array().unwrap();
    let authorization = headers.iter().find(|h| h["name"] == "Authorization");
    Mcp::initialize(
        server["url"].as_str().unwrap(),
        authorization.unwrap()["value"].as_str().unwrap(),
    )
}

#[test]
fn an_opencode_account_is_added_listed_and_removed_by_the_rule_of_the_others() {
    let user = user();
    // Made when it is not there, as every program's.
    let work = user.path("opencode-Work");
    add(&user, "opencode", "Work", &work).unwrap();
    let now = listed(&user);
    assert_eq!(
        now["accounts"],
        json!([
            {"name": "Default", "folder": user.path("data/opencode"), "signed_in": true,
                "active": true},
            {"name": "Work", "folder": work, "signed_in": false, "active": false},
        ])
    );
    assert_eq!(
        now["sign_in"],
        json!({"variable": "XDG_DATA_HOME", "command": "opencode auth login", "then": "",
            "key_overrides": false})
    );
    // A folder is one account's, the first one's too.
    let why = add(&user, "claude", "Work", &work).unwrap_err();
    assert!(
        why.contains("the account Work of OpenCode already"),
        "{why}"
    );
    let why = add(&user, "opencode", "Home", &user.path("data/opencode")).unwrap_err();
    assert!(why.contains("the account Default already"), "{why}");

    // Not signed in, it starts nothing, and the command to sign in is OpenCode's own.
    activate(&user, "Work");
    let id = start(&user, "hello");
    eventually("it fails", || agent(&user, &id)["state"] == "failed");
    let why = agent(&user, &id)["state_reason"].to_string();
    let command = format!("XDG_DATA_HOME={} opencode auth login", work.display());
    assert!(
        why.contains("this machine's OpenCode account Work is not signed in")
            && why.contains(&command),
        "{why}"
    );

    login(&user, "opencode-Work");
    let id = session(&user, "good morning");
    let remove = || {
        let asked = json!({"provider": "opencode", "name": "Work"});
        user.call("provider.remove_account", asked)
    };
    let (_, why) = remove().unwrap_err();
    assert!(why.contains(&format!("in use by {id}")), "{why}");
    user.call("agent.stop", json!({"agent": id})).unwrap();
    eventually("it ends", || agent(&user, &id)["state"] == "ended");
    remove().unwrap();
    assert_eq!(listed(&user)["accounts"].as_array().unwrap().len(), 1);
}

#[test]
fn each_session_runs_with_the_sign_in_of_its_own_account_and_the_first_as_before() {
    let user = user();
    let work = account(&user, "Work");
    let first = session(&user, "hello");
    assert_eq!(agent(&user, &first)["account"], "Default");
    // The first one's folder is the one OpenCode finds on its own.
    let one = environment(&user, "hello");
    assert_eq!(one["XDG_DATA_HOME"], user.path("data").to_str().unwrap());
    activate(&user, "Work");
    let id = session(&user, "good morning");
    assert_eq!(agent(&user, &id)["account"], "Work");

    // Its child too.
    let asked = json!({"kind": "child", "title": "Columns", "brief": "Name the columns."});
    let launched = tools(&user).call("agent_launch", asked);
    assert!(!launched.error, "{}", launched.text);
    eventually("its child's turn", || {
        prompted(&user, "Name the columns.").is_some()
    });

    assert_eq!(data(&user, "good morning"), work);
    assert_eq!(data(&user, "Name the columns."), work);
    // Nothing else of its bare mode changes, its sessions' database included.
    let other = environment(&user, "good morning");
    let database = user.path("data/flottille/agents/opencode/own-sessions.db");
    assert_eq!(one["OPENCODE_DB"], database.to_str().unwrap());
    for (name, value) in one.as_object().unwrap() {
        if !["XDG_DATA_HOME", "OPENCODE_CONFIG_CONTENT"].contains(&name.as_str()) {
            assert_eq!(other[name], *value, "{name}");
        }
    }

    // A session keeps its account when another becomes active, and each is counted on its own.
    let asked = json!({"agent": first, "message": "good evening"});
    user.call("agent.send", asked).unwrap();
    eventually("its turn", || prompted(&user, "good evening").is_some());
    assert_eq!(data(&user, "good evening"), user.path("data"));
    // Every prompt of a session goes to its own account's process, none to the other's.
    let received = user.provider_received("opencode");
    for (id, folder) in [(&first, user.path("data")), (&id, work)] {
        let native = agent(&user, id)["native_id"].clone();
        let of_it = received.iter().filter(|entry| {
            entry["received"]["method"] == "session/prompt"
                && entry["received"]["params"]["sessionId"] == native
        });
        let pids: Vec<&Value> = of_it.map(|entry| &entry["pid"]).collect();
        assert!(!pids.is_empty(), "{id} was sent nothing");
        for started in received.iter().filter(|entry| entry["started"] == true) {
            if pids.contains(&&started["pid"]) {
                assert_eq!(started["env"]["XDG_DATA_HOME"], folder.to_str().unwrap());
            }
        }
    }
    eventually("each account's turns", || {
        let stats = user.call("usage.stats", json!({"by": "account"})).unwrap();
        let groups = stats["groups"].as_array().unwrap().clone();
        let keys: Vec<&Value> = groups.iter().map(|group| &group["key"]).collect();
        keys == ["Default", "Work"]
    });
}

#[test]
fn a_bot_on_opencode_is_offered_its_accounts_and_runs_on_the_one_chosen() {
    let user = user();
    let work = account(&user, "Work");
    let asked = json!({"name": "Ada", "look": {"colour": "#3b82f6"}});
    let made = user.call("bot.create", asked).unwrap();
    let bot = made["bot"]["id"].as_str().unwrap().to_owned();
    let shown = user.call("bot.show", json!({"bot": bot})).unwrap()["bot"].clone();
    let offered = shown["accounts"].as_array().unwrap();
    let names: Vec<&Value> = offered.iter().map(|account| &account["name"]).collect();
    assert_eq!(names, ["Default", "Work"]);

    user.call("bot.set", json!({"bot": bot, "account": "Work"}))
        .unwrap();
    user.call("bot.send", json!({"bot": bot, "message": "good evening"}))
        .unwrap();

    eventually("its turn", || prompted(&user, "good evening").is_some());
    assert_eq!(data(&user, "good evening"), work);
}

#[test]
fn a_session_goes_on_on_another_opencode_account_in_place() {
    let user = user();
    let work = account(&user, "Work");
    let id = session(&user, "my lucky number is 12");
    let places = agent(&user, &id)["places"].clone();
    let titles: Vec<&Value> = places
        .as_array()
        .unwrap()
        .iter()
        .map(|place| &place["title"])
        .collect();
    assert_eq!(titles, ["OpenCode", "OpenCode · Work"], "{places}");

    let asked = json!({"agent": id, "provider": "opencode", "account": "Work"});
    user.call("agent.account", asked).unwrap();
    user.call(
        "agent.send",
        json!({"agent": id, "message": "good evening"}),
    )
    .unwrap();

    eventually("it goes on there", || {
        prompted(&user, "good evening").is_some() && agent(&user, &id)["account"] == "Work"
    });
    assert_eq!(data(&user, "good evening"), work);
}

/// OpenCode reads a key of the environment for its model provider alone, and an account's own sign-in
/// goes over it: the accounts stay several.
#[test]
fn a_key_in_the_environment_takes_no_opencode_account_s_place() {
    let user = of(User::with_fake_providers().with_env("OPENAI_API_KEY", "an-invented-key"));
    let work = account(&user, "Work");
    let unsigned = user.path("opencode-Home");
    add(&user, "opencode", "Home", &unsigned).unwrap();
    activate(&user, "Work");
    let id = session(&user, "hello");
    assert_eq!(data(&user, "hello"), work);
    let places = agent(&user, &id)["places"].clone();
    let titles = places.as_array().unwrap().iter();
    let titles: Vec<&Value> = titles.map(|place| &place["title"]).collect();
    // Its own first.
    assert_eq!(titles, ["OpenCode · Work", "OpenCode"], "{places}");

    // It signs no added account in.
    activate(&user, "Home");
    let id = start(&user, "good morning");
    eventually("it fails", || agent(&user, &id)["state"] == "failed");
}

#[test]
fn the_models_offered_are_those_of_the_active_opencode_account() {
    let user = User::with_fake_providers().with_env("FLOTTILLE_TEST_LIST_MODELS", "1");
    user.provider_script("opencode", json!({"models": ["open-small"]}));
    let user = of(user);
    let work = account(&user, "Work");
    let ids = || {
        let models = listed(&user)["models"].clone();
        let models = models.as_array().cloned().unwrap_or_default();
        models
            .iter()
            .map(|model| model["id"].clone())
            .collect::<Vec<_>>()
    };
    eventually("the first one's", || ids() == ["open-small"]);

    user.provider_script("opencode", json!({"models": ["open-large"]}));
    activate(&user, "Work");

    eventually("the other's", || ids() == ["open-large"]);
    let received = user.provider_received("opencode");
    let last = received.iter().rfind(|entry| entry["started"] == true);
    assert_eq!(
        last.unwrap()["env"]["XDG_DATA_HOME"],
        work.to_str().unwrap()
    );
}
