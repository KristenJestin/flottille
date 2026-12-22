//! A bot has no home project (`docs/bots.md`, "Its process" and "Its scope"): it runs in a folder
//! of its own under Flottille's data, never a project's checkout; its scope is free, `all` or a
//! list of one or more projects, none forced; a call that names no project takes the only one of
//! its scope, or is refused with those it may name. The agents are fake ACP agents
//! (`crates/flottille-fake-agent`), in throwaway repositories and temporary XDG folders.

use crate::common;

use std::path::PathBuf;
use std::time::{Duration, Instant};

use common::User;
use common::mcp::{Mcp, server_of};
use serde_json::{Value, json};

/// The sentence a call that names no project is refused with, the scope being `[app, wiki]`.
const NAME_IT: &str = "refused: name the project: one of app, wiki";

fn user() -> User {
    let user = User::with_fake_agent();
    user.fake_script(json!({"turns": [
        {"when": "hello", "do": [{"say": "Hello from the bot."}]},
        {"when": "Read the docs", "times": 1, "do": [{"hold": "release"}]}
    ]}));
    for name in ["app", "wiki"] {
        project(&user, name);
    }
    user
}

/// A project `name` over a throwaway repository with one commit: its folder.
fn project(user: &User, name: &str) -> PathBuf {
    let folder = user.path(&format!("work/{name}"));
    user.git_init(&folder);
    std::fs::write(folder.join("README.md"), format!("{name}\n")).unwrap();
    user.git(&folder, &["add", "."]);
    user.git(&folder, &["commit", "--quiet", "-m", "start"]);
    user.call("project.add", json!({"folder": folder, "name": name}))
        .unwrap();
    folder
}

fn eventually(what: &str, check: impl Fn() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(20);
    while !check() {
        assert!(Instant::now() < deadline, "{what} never happened");
        std::thread::sleep(Duration::from_millis(25));
    }
}

/// The bot Ada in Full, covering `scope`: its id.
fn bot(user: &User, scope: Value) -> String {
    user.call(
        "bot.create",
        json!({"name": "Ada", "look": {"colour": "#3b82f6"}, "mode": "full", "scope": scope}),
    )
    .unwrap()["bot"]["id"]
        .as_str()
        .unwrap()
        .to_owned()
}

fn said(user: &User, id: &str) -> String {
    user.call("agent.show", json!({"agent": id})).unwrap()["events"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|event| event["name"] == "agent.message")
        .filter_map(|event| event["data"]["text"].as_str())
        .collect()
}

/// The bot `id` once it answered a message: its MCP session.
fn talked_to(user: &User, id: &str) -> Mcp {
    let opened = user.received_requests("session/new").len();
    user.call("bot.send", json!({"bot": id, "message": "hello"}))
        .unwrap();
    let (url, authorization) = server_of(user, opened);
    eventually("the bot's answer", || {
        said(user, id).contains("Hello from the bot.")
    });
    Mcp::initialize(&url, &authorization)
}

/// The folder of the bot `id`: its own, under Flottille's data.
fn own_folder(user: &User, id: &str) -> PathBuf {
    user.path(&format!("data/flottille/bots/{id}"))
}

/// The agent id (12 hexadecimal digits) an answer names first.
fn id_in(text: &str) -> String {
    text.split(|c: char| !c.is_ascii_hexdigit())
        .find(|word| word.len() == 12)
        .unwrap_or_else(|| panic!("no agent id in {text}"))
        .to_owned()
}

/// Every session the fake agent opened, new or resumed, oldest first.
fn opened(user: &User) -> Vec<Value> {
    user.received()
        .into_iter()
        .filter(|entry| {
            matches!(
                entry["received"]["method"].as_str(),
                Some("session/new" | "session/resume" | "session/load")
            )
        })
        .map(|entry| entry["received"].clone())
        .collect()
}

/// A task of the bot's, which what it launches serves: its number.
fn task(mcp: &Mcp) -> u64 {
    let added = mcp.call("bot_task", json!({"action": "add", "title": "Docs"}));
    assert!(!added.error, "{}", added.text);
    added.text["Task ".len()..]
        .split_whitespace()
        .next()
        .and_then(|id| id.parse().ok())
        .unwrap()
}

#[test]
fn a_bot_of_scope_wiki_runs_in_its_own_folder_not_in_wikis_checkout() {
    let user = user();
    let id = bot(&user, json!(["wiki"]));
    let folder = own_folder(&user, &id);
    assert!(folder.is_dir(), "{} is not made", folder.display());

    talked_to(&user, &id);

    let opened = user.received_requests("session/new");
    assert_eq!(
        opened.last().unwrap()["params"]["cwd"],
        folder.to_str().unwrap()
    );
    let shown = user.call("bot.show", json!({"bot": id})).unwrap()["bot"].clone();
    assert!(shown.get("home").is_none(), "{shown}");
    assert_eq!(shown["scope"], json!(["wiki"]));
    let listed = user.call("bot.list", json!({})).unwrap()["bots"][0].clone();
    assert!(listed.get("home").is_none(), "{listed}");

    // Removed with the bot.
    user.call("bot.remove", json!({"bot": id})).unwrap();
    assert!(!folder.exists(), "{} stays", folder.display());
}

#[test]
fn every_project_of_the_scope_can_be_left_out_and_an_empty_scope_is_refused() {
    let user = user();
    let id = bot(&user, json!(["app", "wiki"]));

    let set = user
        .call("bot.set", json!({"bot": id, "scope": ["wiki"]}))
        .unwrap();
    assert_eq!(set["bot"]["scope"], json!(["wiki"]));

    let refused = user
        .call("bot.set", json!({"bot": id, "scope": []}))
        .unwrap_err();
    assert!(
        refused
            .1
            .contains("a bot covers at least one project, or all"),
        "{refused:?}"
    );
    let refused = user
        .call(
            "bot.create",
            json!({"name": "Bea", "look": {"colour": "#3b82f6"}, "scope": []}),
        )
        .unwrap_err();
    assert!(
        refused
            .1
            .contains("a bot covers at least one project, or all"),
        "{refused:?}"
    );
}

#[test]
fn a_bot_of_app_and_wiki_is_refused_forge_its_agents_and_agent_launch_naming_no_project() {
    let user = user();
    let id = bot(&user, json!(["app", "wiki"]));
    let mcp = talked_to(&user, &id);
    let task = task(&mcp);

    for (tool, arguments) in [
        (
            "agent_launch",
            json!({"kind": "child", "title": "Read the docs", "brief": "Read the docs."}),
        ),
        (
            "agent_launch",
            json!({"kind": "led", "title": "Docs", "brief": "Write the docs.", "task": task}),
        ),
        ("routine", json!({"action": "list"})),
        ("workspace", json!({"action": "list"})),
    ] {
        let answer = mcp.call(tool, arguments);
        assert!(answer.error, "{tool}: {}", answer.text);
        assert_eq!(answer.text, NAME_IT, "{tool}");
    }
    let refused = user.call("approval.list", json!({})).unwrap()["requests"].clone();
    assert_eq!(refused, json!([]));
}

#[test]
fn a_bot_of_app_and_wiki_is_refused_forge_and_tickets_naming_no_project() {
    let user = User::with_fake_agent().with_fake_gh();
    user.fake_script(json!({"turns": [
        {"when": "hello", "do": [{"say": "Hello from the bot."}]}
    ]}));
    for name in ["app", "wiki"] {
        let folder = project(&user, name);
        user.git(
            &folder,
            &[
                "remote",
                "add",
                "origin",
                &format!("git@github.com:acme/{name}.git"),
            ],
        );
        user.call(
            "project.set_settings",
            json!({"name": name,
                "repositories": [{"path": ".", "forge": {"kind": "github", "repository": format!("acme/{name}")}}],
                "tracker": {"kind": "github", "repository": "."}}),
        )
        .unwrap();
    }
    let id = bot(&user, json!(["app", "wiki"]));
    let mcp = talked_to(&user, &id);

    for (tool, arguments) in [
        ("forge", json!({"action": "list"})),
        ("tickets", json!({"action": "list"})),
    ] {
        let answer = mcp.call(tool, arguments);
        assert!(answer.error, "{tool}: {}", answer.text);
        assert_eq!(answer.text, NAME_IT, "{tool}");
    }

    // Named, it acts there.
    let listed = mcp.call("forge", json!({"action": "list", "project": "wiki"}));
    assert!(!listed.error, "{}", listed.text);
}

#[test]
fn a_bot_of_wiki_alone_takes_wiki_for_its_agents_and_agent_launch_naming_no_project() {
    let user = user();
    let id = bot(&user, json!(["wiki"]));
    let mcp = talked_to(&user, &id);

    let asked = mcp.call(
        "agent_launch",
        json!({"kind": "child", "title": "Read the docs", "brief": "Read the docs."}),
    );
    assert!(!asked.error, "{}", asked.text);
    let helper = user
        .call("agent.show", json!({"agent": id_in(&asked.text)}))
        .unwrap()["agent"]
        .clone();
    assert_eq!(helper["project"], "wiki", "{helper}");
    assert_eq!(
        helper["folder"],
        user.path("work/wiki").to_str().unwrap(),
        "{helper}"
    );

    let task = task(&mcp);
    let launched = mcp.call(
        "agent_launch",
        json!({"kind": "led", "title": "Docs", "brief": "Write the docs.", "task": task}),
    );
    assert!(!launched.error, "{}", launched.text);
    let sessions = user.call("agent.list", json!({})).unwrap()["agents"].clone();
    let session = sessions
        .as_array()
        .unwrap()
        .iter()
        .find(|agent| agent["title"] == "Docs")
        .unwrap_or_else(|| panic!("no session Docs: {sessions:#}"));
    assert_eq!(session["project"], "wiki", "{session}");

    let routines = mcp.call("routine", json!({"action": "list"}));
    assert!(!routines.error, "{}", routines.text);
}

#[test]
fn a_bot_of_all_projects_with_no_project_yet_is_told_to_add_one_first() {
    let user = User::with_fake_agent();
    user.fake_script(json!({"turns": [
        {"when": "hello", "do": [{"say": "Hello from the bot."}]}
    ]}));
    let id = bot(&user, json!("all"));
    let mcp = talked_to(&user, &id);

    let answer = mcp.call(
        "agent_launch",
        json!({"kind": "child", "title": "Read the docs", "brief": "Read the docs."}),
    );

    assert!(answer.error, "{}", answer.text);
    assert_eq!(
        answer.text,
        "refused: there is no project yet: the user adds a project first"
    );
}

#[test]
fn a_bot_of_before_keeps_its_scope_and_starts_in_its_own_folder() {
    let user = user();
    let id = bot(&user, json!(["app", "wiki"]));
    let mcp = talked_to(&user, &id);
    // What it had: its notebook, a task, an entry of its own memory.
    let noted = mcp.call(
        "notebook",
        json!({"action": "write", "text": "Waiting for the docs review."}),
    );
    assert!(!noted.error, "{}", noted.text);
    task(&mcp);
    let written = user.run(&[
        "memory",
        "write",
        "--bot",
        "Ada",
        "--type",
        "memo",
        "--title",
        "Ask before a push",
        "--json",
    ]);
    assert!(
        written.status.success(),
        "{}",
        String::from_utf8_lossy(&written.stderr)
    );
    assert!(user.run(&["daemon", "stop"]).status.success());

    // The store as a build of before kept it: a home, and the bot's record in app's checkout.
    let app = user.path("work/app");
    {
        let store = rusqlite::Connection::open(user.path("state/flottille/flottille.db")).unwrap();
        store.busy_timeout(Duration::from_secs(10)).unwrap();
        store
            .execute_batch(
                "ALTER TABLE bots ADD COLUMN home TEXT NOT NULL DEFAULT 'app';
                 DELETE FROM named_migrations WHERE name = 'bot_no_home';",
            )
            .unwrap();
        store
            .execute(
                "UPDATE agents SET project = 'app', folder = ?2 WHERE id = ?1",
                rusqlite::params![id, app.to_str().unwrap()],
            )
            .unwrap();
    }
    std::fs::remove_dir_all(own_folder(&user, &id)).unwrap();
    user.status();

    let shown = user.call("bot.show", json!({"bot": id})).unwrap()["bot"].clone();
    assert_eq!(shown["scope"], json!(["app", "wiki"]), "{shown}");
    assert!(shown.get("home").is_none(), "{shown}");
    let before = opened(&user).len();
    user.call("bot.send", json!({"bot": id, "message": "hello again"}))
        .unwrap();
    eventually("its next session", || opened(&user).len() > before);
    let last = opened(&user).pop().unwrap();
    let folder = own_folder(&user, &id);
    assert_eq!(last["params"]["cwd"], folder.to_str().unwrap(), "{last}");
    assert!(folder.is_dir());
    // Its conversation, notebook, tasks and memory are untouched.
    assert!(said(&user, &id).contains("Hello from the bot."));
    assert_eq!(
        user.call("bot.notebook", json!({"bot": id})).unwrap()["text"],
        "Waiting for the docs review."
    );
    let tasks = user.call("bot.tasks", json!({"bot": id})).unwrap();
    assert_eq!(tasks["open"][0]["title"], "Docs", "{tasks}");
    let own = user.call("memory.list", json!({"bot": id})).unwrap()["entries"].clone();
    assert_eq!(own[0]["title"], "Ask before a push", "{own}");
}

#[test]
fn bot_create_and_set_have_no_home_on_the_command_line_nor_in_mcp() {
    let user = user();
    let made = user.run(&["bot", "create", "Ada", "--colour", "#3b82f6", "--json"]);
    assert!(
        made.status.success(),
        "{}",
        String::from_utf8_lossy(&made.stderr)
    );
    let made: Value = serde_json::from_slice(&made.stdout).unwrap();
    let id = made["bot"]["id"].as_str().unwrap().to_owned();
    assert!(made["bot"].get("home").is_none(), "{made}");
    let set = user.run(&["bot", "set", &id, "--home", "wiki"]);
    assert!(!set.status.success(), "--home is taken");
    let shown = user.run(&["bot", "show", &id]);
    let text = String::from_utf8_lossy(&shown.stdout);
    assert!(!text.to_lowercase().contains("home"), "{text}");

    let refused = user
        .call(
            "bot.create",
            json!({"name": "Bea", "look": {"colour": "#3b82f6"}, "home": "app"}),
        )
        .unwrap_err();
    assert!(refused.1.contains("home"), "{refused:?}");

    user.call("bot.set", json!({"bot": id, "mode": "full"}))
        .unwrap();
    let mcp = talked_to(&user, &id);
    let tools = mcp.tools();
    let create = tools
        .iter()
        .find(|tool| tool["name"] == "bot_create")
        .unwrap();
    assert!(
        create["inputSchema"]["properties"].get("home").is_none(),
        "{create:#}"
    );
    let launch = tools
        .iter()
        .find(|tool| tool["name"] == "agent_launch")
        .unwrap();
    assert!(
        launch["inputSchema"]["properties"].get("project").is_some(),
        "{launch:#}"
    );
    let answer = mcp.call(
        "bot_create",
        json!({"name": "Iris", "instructions": "Docs.", "home": "wiki"}),
    );
    assert!(answer.error, "{}", answer.text);
    assert!(answer.text.contains("home"), "{}", answer.text);
}
