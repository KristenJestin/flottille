//! The scenarios of a bot (`docs/bots.md`): someone the user talks to, its own object and not a
//! session, whose agent process runs through the runner of every agent, in a folder of its own,
//! under the gate in its mode, always on. The agents are fake ACP agents
//! (`crates/flottille-fake-agent`), in throwaway repositories and temporary XDG folders.

use crate::common;

use std::path::PathBuf;
use std::time::{Duration, Instant};

use common::User;
use common::mcp::{Mcp, server_of};
use flottille_core::store::Store;
use serde_json::{Value, json};

/// What the boundary between the shared part of the instructions and the agent's own is.
const BOUNDARY: &str = "__SYSTEM_PROMPT_DYNAMIC_BOUNDARY__";

fn user() -> User {
    let user = User::with_fake_agent().with_env("FLOTTILLE_BOT_BACK_MS", "1500");
    user.fake_script(json!({"turns": [
        {"when": "hello", "do": [{"say": "Hello from the bot."}],
            "answer_usage": {"totalTokens": 710, "inputTokens": 700, "outputTokens": 10}},
        {"when": "what did I say", "do": [{"recall": true}]},
        {"when": "crash", "do": [{"die": 3}]}
    ]}));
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

/// A bot named `name`, of a colour and an empty role: its id.
fn bot(user: &User, name: &str) -> String {
    let made = user
        .call(
            "bot.create",
            json!({"name": name, "look": {"colour": "#3b82f6"}, "role": ""}),
        )
        .unwrap();
    made["bot"]["id"].as_str().unwrap().to_owned()
}

fn listed(user: &User) -> Vec<Value> {
    user.call("bot.list", json!({})).unwrap()["bots"]
        .as_array()
        .unwrap()
        .clone()
}

fn state(user: &User, id: &str) -> String {
    listed(user)
        .into_iter()
        .find(|bot| bot["id"] == id)
        .map(|bot| bot["state"].as_str().unwrap().to_owned())
        .unwrap_or_default()
}

/// What the bot said in its conversation, every piece joined.
fn said(user: &User, id: &str) -> String {
    user.call("agent.show", json!({"agent": id})).unwrap()["events"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|event| event["name"] == "agent.message")
        .filter_map(|event| event["data"]["text"].as_str())
        .collect()
}

fn send(user: &User, id: &str, message: &str) {
    user.call("bot.send", json!({"bot": id, "message": message}))
        .unwrap();
}

fn store(user: &User) -> Store {
    Store::open_read_only(&user.path("state/flottille/flottille.db")).unwrap()
}

/// The bot `id` once it answered its first message: its MCP session.
fn talked_to(user: &User, id: &str) -> Mcp {
    let opened = user.received_requests("session/new").len();
    send(user, id, "hello");
    let (url, authorization) = server_of(user, opened);
    eventually("the bot's answer", || {
        said(user, id).contains("Hello from the bot.")
    });
    Mcp::initialize(&url, &authorization)
}

#[test]
fn a_bot_made_with_a_name_a_colour_and_an_empty_role_covers_all_projects_in_the_new_session_mode() {
    let user = user();
    project(&user, "zeta");
    std::thread::sleep(Duration::from_millis(20));
    project(&user, "alpha");
    user.call("provider.set_new_session_mode", json!({"mode": "ask"}))
        .unwrap();

    let id = bot(&user, "Ada");

    let bots = listed(&user);
    assert_eq!(bots.len(), 1, "{bots:#?}");
    assert_eq!(bots[0]["id"], id.as_str());
    assert_eq!(bots[0]["name"], "Ada");
    assert_eq!(bots[0]["role"], "");
    assert_eq!(bots[0]["look"], json!({"colour": "#3b82f6"}));
    assert_eq!(bots[0]["scope"], "all");
    assert!(bots[0].get("home").is_none(), "{:#}", bots[0]);
    assert_eq!(bots[0]["mode"], "ask");
    assert_eq!(bots[0]["machine"], Value::Null);
    assert_eq!(bots[0]["state"], "at_rest");
}

#[test]
fn a_message_to_the_bot_is_answered_in_its_conversation_from_its_own_folder_and_no_session_is_made()
{
    let user = user();
    project(&user, "app");
    let id = bot(&user, "Ada");
    let folder = user.path(&format!("data/flottille/bots/{id}"));

    talked_to(&user, &id);

    let opened = user.received_requests("session/new");
    assert_eq!(
        opened.last().unwrap()["params"]["cwd"],
        folder.to_str().unwrap()
    );
    let sessions = user.call("agent.list", json!({})).unwrap()["agents"].clone();
    assert_eq!(sessions, json!([]));
    let trees = user.call("agent.list", json!({"live": true})).unwrap()["agents"].clone();
    assert_eq!(trees, json!([]));
    assert!(store(&user).agents().unwrap().is_empty());
}

#[test]
fn the_bots_fs_read_fs_write_and_run_go_through_the_gate_in_its_mode() {
    let user = user();
    project(&user, "app");
    let made = user
        .call(
            "bot.create",
            json!({"name": "Ada", "look": {"colour": "#3b82f6"}, "mode": "ask"}),
        )
        .unwrap();
    let id = made["bot"]["id"].as_str().unwrap().to_owned();
    // Its own folder, where its file tools and its runs are.
    let folder = user.path(&format!("data/flottille/bots/{id}"));
    std::fs::write(folder.join("README.md"), "app\n").unwrap();
    let mcp = talked_to(&user, &id);

    // Ask: reading is the gate's to judge, writing a card for the user.
    let read = mcp.call("fs_read", json!({"path": "README.md"}));
    assert!(!read.error, "{}", read.text);
    assert!(read.text.contains("app"), "{}", read.text);
    let written = mcp.call("fs_write", json!({"path": "NOTES.md", "content": "a\n"}));
    assert!(written.text.starts_with("Waiting for"), "{}", written.text);
    let requests = user.call("approval.list", json!({})).unwrap()["requests"].clone();
    let requests = requests.as_array().unwrap();
    assert_eq!(requests.len(), 1, "{requests:#?}");
    assert_eq!(requests[0]["agent"], id.as_str());
    assert_eq!(requests[0]["tool"], "fs_write");
    assert!(!folder.join("NOTES.md").exists());
    let ran = mcp.call("run", json!({"line": "ls"}));
    assert!(!ran.error, "{}", ran.text);

    // Full: it passes.
    user.call("bot.set", json!({"bot": id, "mode": "full"}))
        .unwrap();
    let written = mcp.call("fs_write", json!({"path": "TODO.md", "content": "b\n"}));
    assert!(!written.error, "{}", written.text);
    assert!(!written.text.starts_with("Waiting for"), "{}", written.text);
    assert_eq!(
        std::fs::read_to_string(folder.join("TODO.md")).unwrap(),
        "b\n"
    );
}

#[test]
fn the_bots_instructions_hold_its_fixed_part_before_the_boundary_and_its_role_after() {
    let user = user();
    project(&user, "app");
    let id = bot(&user, "Ada");
    user.call(
        "bot.set",
        json!({"bot": id, "role": "Merge once the checks are green."}),
    )
    .unwrap();

    let record = store(&user).agent(&id).unwrap().unwrap();
    let (before, after) = record.instructions.split_once(BOUNDARY).unwrap();
    assert!(before.contains("# Your role: bot"), "{before}");
    assert!(!before.contains("Merge once"));
    assert!(
        after.contains("Merge once the checks are green."),
        "{after}"
    );
}

#[test]
fn an_empty_role_adds_nothing_to_the_bots_instructions() {
    let user = user();
    project(&user, "app");
    let id = bot(&user, "Ada");
    let folder = user.path(&format!("data/flottille/bots/{id}"));

    let record = store(&user).agent(&id).unwrap().unwrap();
    let (_, after) = record.instructions.split_once(BOUNDARY).unwrap();
    assert!(
        after.trim().starts_with(&format!(
            "You work for no project: your own folder is {}.",
            folder.display()
        )),
        "{after}"
    );
    assert!(
        !after.contains("# Your role, as the user wrote it"),
        "{after}"
    );
}

#[test]
fn the_bots_process_killed_is_offline_then_comes_back_and_answers_in_the_same_conversation() {
    let user = user();
    project(&user, "app");
    let id = bot(&user, "Ada");
    talked_to(&user, &id);
    let pid = user
        .received()
        .iter()
        .rev()
        .find(|record| record["started"] == true)
        .and_then(|record| record["pid"].as_i64())
        .unwrap();

    unsafe { libc::kill(pid as i32, libc::SIGKILL) };

    eventually("the bot offline", || state(&user, &id) == "offline");
    eventually("the bot back", || state(&user, &id) == "at_rest");
    send(&user, &id, "what did I say");
    let recalled = || {
        let said = said(&user, &id);
        said.contains("earlier you said:")
            && said
                .split("earlier you said:")
                .nth(1)
                .is_some_and(|rest| rest.contains("hello"))
    };
    let deadline = Instant::now() + Duration::from_secs(20);
    while !recalled() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(
        recalled(),
        "{}",
        user.call("agent.show", json!({"agent": id})).unwrap()
    );
}

#[test]
fn after_a_daemon_restart_the_bot_and_its_conversation_are_there_at_rest() {
    let user = user();
    project(&user, "app");
    let id = bot(&user, "Ada");
    talked_to(&user, &id);

    assert!(user.run(&["daemon", "stop"]).status.success());
    user.status();

    eventually("the bot listed", || state(&user, &id) == "at_rest");
    assert!(said(&user, &id).contains("Hello from the bot."));
    let record = store(&user).agent(&id).unwrap().unwrap();
    assert!(!record.state.is_final(), "{:?}", record.state);
}

#[test]
fn a_bot_has_no_stop_and_its_removal_takes_its_conversation_and_settings() {
    let user = user();
    project(&user, "app");
    let id = bot(&user, "Ada");
    talked_to(&user, &id);

    let (code, _) = user.call("bot.stop", json!({"bot": id})).unwrap_err();
    assert_eq!(code, "unknown-method");
    let (code, said_why) = user.call("agent.stop", json!({"agent": id})).unwrap_err();
    assert_eq!(code, "not-found", "{said_why}");
    assert_eq!(state(&user, &id), "at_rest");

    user.call("bot.remove", json!({"bot": id})).unwrap();

    assert!(listed(&user).is_empty());
    assert!(user.call("agent.show", json!({"agent": id})).is_err());
    assert!(store(&user).agent(&id).unwrap().is_none());
    assert!(store(&user).bot(&id).unwrap().is_none());
}

/// A PNG of `width` by `height` pixels, in base64.
fn png(width: u32, height: u32) -> String {
    use base64::Engine as _;
    let picture = image::RgbImage::from_pixel(width, height, image::Rgb([200, 40, 90]));
    let mut bytes = std::io::Cursor::new(Vec::new());
    picture
        .write_to(&mut bytes, image::ImageFormat::Png)
        .unwrap();
    base64::engine::general_purpose::STANDARD.encode(bytes.into_inner())
}

#[test]
fn a_picture_look_is_kept_as_a_128_px_square_and_never_given_to_the_agent() {
    use base64::Engine as _;
    let user = user();
    project(&user, "app");
    let picture = png(300, 200);
    let made = user
        .call(
            "bot.create",
            json!({"name": "Ada", "look": {"picture": true}, "picture": picture}),
        )
        .unwrap();
    let id = made["bot"]["id"].as_str().unwrap().to_owned();

    let shown = user.call("bot.show", json!({"bot": id})).unwrap()["bot"].clone();
    let kept = base64::engine::general_purpose::STANDARD
        .decode(shown["picture"].as_str().unwrap())
        .unwrap();
    let kept = image::load_from_memory(&kept).unwrap();
    assert_eq!((kept.width(), kept.height()), (128, 128));
    assert!(listed(&user)[0].get("picture").is_none());

    talked_to(&user, &id);
    let given = std::fs::read_to_string(user.path("fake/received.jsonl")).unwrap();
    let kept_text = shown["picture"].as_str().unwrap();
    assert!(!given.contains(&kept_text[..64]));
    assert!(!given.contains(&picture[..64]));
}

#[test]
fn a_default_bot_a_client_of_before_says_is_read_and_ignored() {
    let user = user();
    project(&user, "app");
    let made = user
        .call(
            "bot.create",
            json!({"name": "Ada", "look": {"colour": "#3b82f6"}, "default": true}),
        )
        .unwrap();
    for default in [json!(true), json!(false)] {
        user.call(
            "bot.set",
            json!({"bot": made["bot"]["id"], "default": default, "role": "Keeps the app."}),
        )
        .unwrap();
    }
    let listed = listed(&user);
    assert_eq!(listed[0]["role"], "Keeps the app.");
    assert!(listed[0].get("default").is_none(), "{}", listed[0]);

    // The command says that it is gone, and changes nothing.
    for flag in ["--default", "--not-default"] {
        let why = refused(&user, &["bot", "set", "Ada", "--role", "Another.", flag]);
        assert!(why.contains("the page it was left on"), "{why}");
    }
    assert_eq!(self::listed(&user)[0]["role"], "Keeps the app.");
}

/// What the page greets the user with: the facts its first event holds.
fn greeting(user: &User, id: &str) -> Value {
    let shown = user.call("agent.show", json!({"agent": id})).unwrap();
    let first = shown["events"][0].clone();
    assert_eq!(first["name"], "bot.created");
    first["data"]["greeting"].clone()
}

#[test]
fn a_bot_made_says_hello_with_no_model_run_and_the_agent_is_never_sent_it() {
    let user = user();
    project(&user, "app");
    let routine = "Every Friday, say what changed in the greenhouse.";
    let made = user
        .call(
            "bot.create",
            json!({"name": "Ada", "look": {"colour": "#3b82f6"}, "scope": ["app"],
                "role": format!("Keeps the greenhouse. {routine}")}),
        )
        .unwrap();
    let id = made["bot"]["id"].as_str().unwrap().to_owned();
    assert_eq!(
        greeting(&user, &id),
        json!({"role": true, "scope": ["app"], "routine": routine})
    );
    assert_eq!(
        greeting(&user, &bot(&user, "Grace")),
        json!({"role": false, "scope": "all", "routine": null})
    );
    // No model was run for it.
    assert!(user.received_requests("session/new").is_empty());

    talked_to(&user, &id);
    // All its agent was ever sent: its role is there as its instructions, the greeting nowhere.
    let sent = std::fs::read_to_string(user.path("fake/received.jsonl")).unwrap();
    assert!(sent.contains("Keeps the greenhouse."));
    for word in [
        "greeting",
        "Hello, I am",
        "Where do we start",
        "What would you do first",
    ] {
        assert!(!sent.contains(word), "the agent was sent {word:?}");
    }
    // Nor is it kept as something it said.
    let shown = user.call("agent.show", json!({"agent": id})).unwrap();
    let said = shown["events"].as_array().unwrap();
    let held = |event: &&Value| event.to_string().contains("\"greeting\"");
    assert_eq!(said.iter().filter(held).count(), 1);
}

#[test]
fn the_usage_tab_shows_each_bot_as_a_part_of_its_own() {
    let user = user();
    project(&user, "app");
    let id = bot(&user, "Ada");
    talked_to(&user, &id);

    let until = (std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_millis() as u64)
        + 3_600_000;
    let stats = |by: &str| {
        user.call(
            "usage.stats",
            json!({"since": until - 24 * 3_600_000, "until": until, "by": by}),
        )
        .unwrap()["groups"]
            .as_array()
            .unwrap()
            .clone()
    };
    eventually("the bot's turn counted", || !stats("session").is_empty());
    let sessions = stats("session");
    let part = sessions
        .iter()
        .find(|part| part["key"] == id.as_str())
        .unwrap();
    assert_eq!(part["title"], "Ada", "{sessions:#?}");
    let purposes = stats("purpose");
    assert!(
        purposes.iter().any(|part| part["key"] == "bot"),
        "{purposes:#?}"
    );
}

/// The tools a root of `app` has, by their names as Flottille says them.
fn tool_names(tools: &[String]) -> std::collections::BTreeSet<String> {
    tools
        .iter()
        .map(|tool| tool.rsplit("__").next().unwrap_or(tool).to_owned())
        .collect()
}

#[test]
fn the_bots_tools_are_a_roots_but_those_it_has_no_use_of() {
    let user = user();
    project(&user, "app");
    let session = user
        .call("agent.run", json!({"project": "app", "message": "hi"}))
        .unwrap()["agent"]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let id = bot(&user, "Ada");

    let root = tool_names(&store(&user).agent(&session).unwrap().unwrap().tools);
    let bots = tool_names(&store(&user).agent(&id).unwrap().unwrap().tools);
    let left_out = [
        "agent_status",
        "approval_answer",
        "session_title",
        "report",
        // They act on the agent's own project, which a bot has not (#2173).
        "tasks",
        "setup",
        "skills",
        "commands",
        "skill_read",
    ];
    // It ends a session of its scope and lists them; its `tell`, notebook, tasks, history
    // and the bots it creates no root has.
    let expected: std::collections::BTreeSet<String> = root
        .iter()
        .filter(|tool| !left_out.contains(&tool.as_str()))
        .cloned()
        .chain([
            "sessions".to_owned(),
            "tell".to_owned(),
            "notebook".to_owned(),
            "bot_task".to_owned(),
            "history".to_owned(),
            "bot_create".to_owned(),
            "bots".to_owned(),
            "bot_send".to_owned(),
            "listen".to_owned(),
        ])
        .collect();
    assert_eq!(bots, expected);
    assert!(!bots.contains("approval_answer"));
    assert!(bots.contains("fs_edit") && bots.contains("run"), "{bots:?}");
}

#[test]
fn the_bots_fs_edit_is_held_for_the_user_in_ask() {
    let user = user();
    project(&user, "app");
    let made = user
        .call(
            "bot.create",
            json!({"name": "Ada", "look": {"colour": "#3b82f6"}, "mode": "ask"}),
        )
        .unwrap();
    let id = made["bot"]["id"].as_str().unwrap().to_owned();
    let folder = user.path(&format!("data/flottille/bots/{id}"));
    std::fs::write(folder.join("README.md"), "app\n").unwrap();
    let mcp = talked_to(&user, &id);
    assert!(!mcp.call("fs_read", json!({"path": "README.md"})).error);

    let edited = mcp.call(
        "fs_edit",
        json!({"path": "README.md", "edits": [{"old": "app", "new": "the app"}]}),
    );

    assert!(edited.text.starts_with("Waiting for"), "{}", edited.text);
    let requests = user.call("approval.list", json!({})).unwrap()["requests"].clone();
    assert_eq!(requests[0]["agent"], id.as_str(), "{requests}");
    assert_eq!(requests[0]["tool"], "fs_edit");
    assert_eq!(
        std::fs::read_to_string(folder.join("README.md")).unwrap(),
        "app\n"
    );
}

#[test]
fn a_bot_failed_past_the_restart_limit_comes_back_by_itself() {
    let user = user();
    project(&user, "app");
    let id = bot(&user, "Ada");
    talked_to(&user, &id);

    // Each death is a new start; past the limit its agent fails.
    let failed = || {
        store(&user)
            .agent(&id)
            .unwrap()
            .is_some_and(|record| record.state == flottille_core::agent::AgentState::Failed)
    };
    let deadline = Instant::now() + Duration::from_secs(60);
    while !failed() {
        assert!(Instant::now() < deadline, "its agent never failed");
        if state(&user, &id) != "working" {
            let _ = user.call("bot.send", json!({"bot": id, "message": "crash"}));
        }
        std::thread::sleep(Duration::from_millis(300));
    }
    assert_eq!(state(&user, &id), "offline");

    eventually("the bot back", || state(&user, &id) == "at_rest");
    send(&user, &id, "hello again");
    eventually("its answer after it came back", || {
        said(&user, &id).matches("Hello from the bot.").count() >= 2
    });
}

#[test]
fn a_question_of_the_bot_counts_as_waiting_for_the_user() {
    let user = user();
    project(&user, "app");
    let id = bot(&user, "Ada");
    let mcp = talked_to(&user, &id);
    let waiting = |user: &User| {
        user.call("daemon.status", json!({})).unwrap()["agents"]["waiting_for_user"].clone()
    };
    assert_eq!(waiting(&user), 0);

    let asked = mcp.call("ask", json!({"question": "Merge now?"}));
    assert!(!asked.error, "{}", asked.text);

    eventually("the question counted", || waiting(&user) == 1);
}

#[test]
fn a_change_of_a_project_of_its_scope_gives_a_live_bot_its_tools_now() {
    let user = user();
    let folder = project(&user, "app");
    let id = bot(&user, "Ada");
    talked_to(&user, &id);
    let tools = |user: &User| tool_names(&store(user).agent(&id).unwrap().unwrap().tools);
    assert!(!tools(&user).contains("tickets"));

    // A tracker declared in the project: its sessions get `tickets`, and so does the bot.
    user.git(
        &folder,
        &["remote", "add", "origin", "git@github.com:acme/app.git"],
    );
    user.call(
        "project.set_settings",
        json!({"name": "app",
            "repositories": [{"path": ".", "forge": {"kind": "github", "repository": "acme/app"}}],
            "tracker": {"kind": "github", "repository": "."}}),
    )
    .unwrap();

    eventually("the bot's tools follow its project", || {
        tools(&user).contains("tickets")
    });
    assert!(!tools(&user).contains("approval_answer"));
}

#[test]
fn bot_set_look_gives_a_bot_a_face_of_a_head_and_a_colour_of_the_palette() {
    let user = user();
    project(&user, "app");
    let made = user.run(&["bot", "create", "Ada", "--look", "face:dome:teal", "--json"]);
    assert!(
        made.status.success(),
        "{}",
        String::from_utf8_lossy(&made.stderr)
    );
    let made: Value = serde_json::from_slice(&made.stdout).unwrap();
    assert_eq!(
        made["bot"]["look"],
        json!({"face": {"head": "dome", "colour": "teal", "eyes": "round", "top": "none",
            "mark": "none", "temper": "calm"}})
    );

    let set = user.run(&["bot", "set", "Ada", "--look", "face:cloud:purple"]);
    assert!(
        set.status.success(),
        "{}",
        String::from_utf8_lossy(&set.stderr)
    );
    let shown = user.call("bot.show", json!({"bot": "Ada"})).unwrap();
    assert_eq!(
        shown["bot"]["look"],
        json!({"face": {"head": "cloud", "colour": "purple", "eyes": "round", "top": "none",
            "mark": "none", "temper": "calm"}})
    );
    assert_eq!(
        listed(&user)[0]["look"],
        json!({"face": {"head": "cloud", "colour": "purple", "eyes": "round", "top": "none",
            "mark": "none", "temper": "calm"}}),
        "the list says it as the bot does"
    );

    // A head that is not one of the ten, a colour that is not one: refused, with the reason,
    // unchanged.
    for refused in ["face:star:teal", "face:dome:#39c5b", "face:dome"] {
        let set = user.run(&["bot", "set", "Ada", "--look", refused]);
        assert!(!set.status.success(), "{refused} is refused");
        assert!(
            String::from_utf8_lossy(&set.stderr).contains("face"),
            "{refused}: {}",
            String::from_utf8_lossy(&set.stderr)
        );
    }
    let refused = user.call(
        "bot.set",
        json!({"bot": "Ada", "look": {"face": {"head": "dome", "colour": "pink"}}}),
    );
    assert!(
        refused.is_err(),
        "the daemon refuses a colour off the palette"
    );
    let shown = user.call("bot.show", json!({"bot": "Ada"})).unwrap();
    assert_eq!(
        shown["bot"]["look"],
        json!({"face": {"head": "cloud", "colour": "purple", "eyes": "round", "top": "none",
            "mark": "none", "temper": "calm"}})
    );
}

#[test]
fn bot_set_look_gives_a_face_any_hex_colour_from_the_cli_and_the_daemon() {
    let user = user();
    project(&user, "app");
    let made = user.run(&[
        "bot",
        "create",
        "Ada",
        "--look",
        "face:egg:#12AB34",
        "--json",
    ]);
    assert!(
        made.status.success(),
        "{}",
        String::from_utf8_lossy(&made.stderr)
    );
    let made: Value = serde_json::from_slice(&made.stdout).unwrap();
    assert_eq!(
        made["bot"]["look"],
        json!({"face": {"head": "egg", "colour": "#12ab34", "eyes": "round", "top": "none",
            "mark": "none", "temper": "calm"}})
    );
    user.call(
        "bot.set",
        json!({"bot": "Ada", "look": {"face": {"head": "dome", "colour": "#a0c4ff", "mouth": true}}}),
    )
    .unwrap();
    let shown = user.call("bot.show", json!({"bot": "Ada"})).unwrap();
    assert_eq!(
        shown["bot"]["look"],
        json!({"face": {"head": "dome", "colour": "#a0c4ff", "mouth": true, "eyes": "round", "top": "none",
            "mark": "none", "temper": "calm"}})
    );
    for refused in ["face:egg:#12ab3", "face:egg:pink"] {
        let set = user.run(&["bot", "set", "Ada", "--look", refused]);
        assert!(!set.status.success(), "{refused} is refused");
        let said = String::from_utf8_lossy(&set.stderr);
        assert!(said.contains("#rrggbb"), "{refused}: {said}");
    }
}

#[test]
fn a_bot_runs_on_its_own_model_and_a_new_one_is_taken_by_its_next_process() {
    let user = user();
    user.fake_script(json!({"models": ["fake-small", "fake-large"], "turns": [
        {"when": "hello", "do": [{"say": "Hello from the bot."}]}
    ]}));
    project(&user, "app");
    let made = user
        .call(
            "bot.create",
            json!({"name": "Ada", "look": {"colour": "#3b82f6"},
                "models": {"bot": "fake-large", "sessions": "fake-small"}}),
        )
        .unwrap();
    let id = made["bot"]["id"].as_str().unwrap().to_owned();
    assert_eq!(made["bot"]["models"]["bot"], "fake-large", "{made:#}");
    send(&user, &id, "hello");
    eventually("the bot's answer", || {
        said(&user, &id).contains("Hello from the bot.")
    });
    let shown = user.call("agent.show", json!({"agent": id})).unwrap();
    assert_eq!(shown["agent"]["chosen"]["model"], "fake-large", "{shown:#}");

    // Its own model changed: the others stay, and its next turn opens on the new one.
    user.call(
        "bot.set",
        json!({"bot": id, "models": {"bot": "fake-small", "sessions": "fake-small"}}),
    )
    .unwrap();
    let shown = user.call("bot.show", json!({"bot": id})).unwrap();
    assert_eq!(shown["bot"]["models"]["bot"], "fake-small");
    assert_eq!(shown["bot"]["models"]["sessions"], "fake-small");
    let agent = user.call("agent.show", json!({"agent": id})).unwrap();
    assert_eq!(agent["agent"]["chosen"]["model"], "fake-small", "{agent:#}");
}

#[test]
fn a_bot_made_with_no_model_of_its_own_runs_on_its_providers_default() {
    let user = user();
    project(&user, "app");
    let id = bot(&user, "Ada");
    let shown = user.call("bot.show", json!({"bot": id})).unwrap();
    assert_eq!(shown["bot"]["models"]["bot"], Value::Null, "{shown:#}");
    let agent = user.call("agent.show", json!({"agent": id})).unwrap();
    assert_eq!(agent["agent"]["chosen"]["model"], Value::Null, "{agent:#}");
}

#[test]
fn a_bot_keeps_the_effort_of_its_own_model() {
    let user = user();
    user.fake_script(
        json!({"models": ["fake-small", "fake-large"], "efforts": ["low", "high"],
        "turns": [{"when": "hello", "do": [{"say": "Hello from the bot."}]}]}),
    );
    project(&user, "app");
    let made = user
        .call(
            "bot.create",
            json!({"name": "Ada", "look": {"colour": "#3b82f6"},
                "models": {"bot": "fake-large", "bot_effort": "high", "helpers_effort": "low"}}),
        )
        .unwrap();
    let id = made["bot"]["id"].as_str().unwrap().to_owned();
    assert_eq!(made["bot"]["models"]["bot_effort"], "high", "{made:#}");
    assert_eq!(made["bot"]["models"]["helpers_effort"], "low", "{made:#}");
    let agent = user.call("agent.show", json!({"agent": id})).unwrap();
    assert_eq!(agent["agent"]["chosen"]["effort"], "high", "{agent:#}");
}

/// The user with a fake agent offering two models, each with two efforts, and a project.
fn user_with_models() -> User {
    let user = user();
    user.fake_script(
        json!({"models": ["fake-small", "fake-large"], "efforts": ["low", "high"],
        "turns": [{"when": "hello", "do": [{"say": "Hello from the bot."}]}]}),
    );
    project(&user, "app");
    user
}

/// The answer of `flottille <args> --json`, which must succeed.
fn ran(user: &User, args: &[&str]) -> Value {
    let mut args = args.to_vec();
    args.push("--json");
    let output = user.run(&args);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).unwrap()
}

/// What `flottille <args>` says on its error output, which must fail.
fn refused(user: &User, args: &[&str]) -> String {
    let output = user.run(args);
    assert!(!output.status.success(), "{args:?} is refused");
    String::from_utf8_lossy(&output.stderr).into_owned()
}

/// A bot that answered once, so that the provider's models are known: its id.
fn models_known(user: &User) -> String {
    let id = bot(user, "Scout");
    send(user, &id, "hello");
    eventually("the bot's answer", || {
        said(user, &id).contains("Hello from the bot.")
    });
    id
}

#[test]
fn bot_create_gives_the_bot_its_own_model_and_effort() {
    let user = user_with_models();
    let made = ran(
        &user,
        &[
            "bot",
            "create",
            "Ada",
            "--model",
            "fake-large",
            "--effort",
            "high",
        ],
    );
    assert_eq!(made["bot"]["models"]["bot"], "fake-large", "{made:#}");
    assert_eq!(made["bot"]["models"]["bot_effort"], "high", "{made:#}");
    let id = made["bot"]["id"].as_str().unwrap();
    let agent = user.call("agent.show", json!({"agent": id})).unwrap();
    assert_eq!(agent["agent"]["chosen"]["model"], "fake-large", "{agent:#}");
    assert_eq!(agent["agent"]["chosen"]["effort"], "high", "{agent:#}");
}

#[test]
fn bot_set_changes_the_bots_own_model_and_keeps_its_other_models() {
    let user = user_with_models();
    let made = ran(&user, &["bot", "create", "Ada", "--model", "fake-large"]);
    let id = made["bot"]["id"].as_str().unwrap();
    ran(
        &user,
        &["bot", "set", "Ada", "--sessions-model", "fake-large"],
    );
    ran(
        &user,
        &[
            "bot",
            "set",
            "Ada",
            "--model",
            "fake-small",
            "--effort",
            "low",
        ],
    );
    let shown = user.call("bot.show", json!({"bot": id})).unwrap();
    let models = &shown["bot"]["models"];
    assert_eq!(models["bot"], "fake-small", "{shown:#}");
    assert_eq!(models["bot_effort"], "low", "{shown:#}");
    assert_eq!(models["sessions"], "fake-large", "{shown:#}");
    let agent = user.call("agent.show", json!({"agent": id})).unwrap();
    assert_eq!(agent["agent"]["chosen"]["model"], "fake-small", "{agent:#}");
}

#[test]
fn bot_show_says_the_model_the_bot_runs_on() {
    let user = user_with_models();
    ran(
        &user,
        &[
            "bot",
            "create",
            "Ada",
            "--model",
            "fake-small",
            "--effort",
            "low",
        ],
    );
    let shown = user.run(&["bot", "show", "Ada"]);
    let text = String::from_utf8_lossy(&shown.stdout);
    assert!(
        text.contains("Runs on: Claude · fake-small (low)"),
        "{text}"
    );
}

#[test]
fn bot_create_refuses_a_model_its_provider_does_not_offer() {
    let user = user_with_models();
    models_known(&user);
    let said = refused(&user, &["bot", "create", "Ada", "--model", "bogus"]);
    assert!(said.contains("offers no model bogus"), "{said}");
    let said = refused(
        &user,
        &[
            "bot",
            "create",
            "Ada",
            "--model",
            "fake-small",
            "--effort",
            "ultra",
        ],
    );
    assert!(said.contains("ultra"), "{said}");
    assert!(
        listed(&user).iter().all(|bot| bot["name"] != "Ada"),
        "nothing is made"
    );
}

#[test]
fn bot_set_refuses_an_effort_its_model_does_not_offer() {
    let user = user_with_models();
    let id = models_known(&user);
    ran(
        &user,
        &[
            "bot",
            "set",
            "Scout",
            "--model",
            "fake-small",
            "--effort",
            "low",
        ],
    );
    let said = refused(&user, &["bot", "set", "Scout", "--effort", "ultra"]);
    assert!(said.contains("ultra"), "{said}");
    let said = refused(&user, &["bot", "set", "Scout", "--model", "bogus"]);
    assert!(said.contains("offers no model bogus"), "{said}");
    let shown = user.call("bot.show", json!({"bot": id})).unwrap();
    assert_eq!(shown["bot"]["models"]["bot"], "fake-small", "{shown:#}");
    assert_eq!(shown["bot"]["models"]["bot_effort"], "low", "{shown:#}");
}

/// A face in teal of `head`, with what it wears.
fn face(head: &str, eyes: &str, top: &str, mark: &str, temper: &str) -> Value {
    json!({"face": {"head": head, "colour": "teal", "eyes": eyes, "top": top, "mark": mark,
        "temper": temper}})
}

#[test]
fn a_look_keeps_its_eyes_its_hat_its_mark_and_its_temper() {
    let user = user();
    let made = ran(
        &user,
        &[
            "bot",
            "create",
            "Ada",
            "--look",
            "face:dome:teal",
            "--eyes",
            "iris",
            "--top",
            "wizard",
            "--mark",
            "freckles",
            "--temper",
            "shy",
        ],
    );
    let worn = face("dome", "iris", "wizard", "freckles", "shy");
    assert_eq!(made["bot"]["look"], worn);
    assert_eq!(
        made["bot"]["appearance"],
        json!({"kind": "face", "head": "dome", "colour": "teal", "mouth": false,
            "eyes": "iris", "top": "wizard", "mark": "freckles", "temper": "shy"})
    );

    // One of them changed alone; what is taken off is written as such.
    let set = ran(&user, &["bot", "set", "Ada", "--top", "none"]);
    let bare = face("dome", "iris", "none", "freckles", "shy");
    assert_eq!(set["bot"]["look"], bare);

    // As the store keeps it: the same once the daemon started again.
    assert!(user.run(&["daemon", "stop"]).status.success());
    assert_eq!(listed(&user)[0]["look"], bare);
}

#[test]
fn a_client_of_before_that_saves_a_head_keeps_the_rest() {
    let user = user();
    user.call(
        "bot.create",
        json!({"name": "Ada", "look": face("dome", "iris", "wizard", "freckles", "shy")}),
    )
    .unwrap();
    // What the window of 0.7.3 sends for another head.
    let set = user
        .call(
            "bot.set",
            json!({"bot": "Ada", "look": {"face": {"head": "egg", "colour": "teal"}}}),
        )
        .unwrap();
    assert_eq!(
        set["bot"]["look"],
        face("egg", "iris", "wizard", "freckles", "shy")
    );
    // And for a mouth, then for none, which it says by leaving it out.
    for (look, mouth) in [
        (
            json!({"head": "egg", "colour": "teal", "mouth": true}),
            true,
        ),
        (json!({"head": "egg", "colour": "teal"}), false),
    ] {
        let set = user
            .call("bot.set", json!({"bot": "Ada", "look": {"face": look}}))
            .unwrap();
        assert_eq!(set["bot"]["appearance"]["mouth"], mouth);
        assert_eq!(set["bot"]["appearance"]["top"], "wizard");
    }
}

#[test]
fn a_value_of_a_later_version_is_kept_and_draws_nothing() {
    let user = user();
    let id = bot(&user, "Ada");
    assert!(user.run(&["daemon", "stop"]).status.success());
    // The store as a later version left it.
    {
        let mut store = Store::open(&user.path("state/flottille/flottille.db")).unwrap();
        let mut ada = store.bot(&id).unwrap().unwrap();
        ada.look =
            serde_json::from_value(face("dome", "round", "halo", "none", "jealous")).unwrap();
        store.update_bot(&ada, None).unwrap();
    }
    assert_eq!(
        listed(&user)[0]["look"],
        face("dome", "round", "halo", "none", "jealous")
    );
    let still = user.run(&["bot", "face", "Ada"]);
    assert!(still.status.success());
    let plain = flottille_window::face::Still::named("dome", "teal", "awake", 128, false).unwrap();
    assert_eq!(String::from_utf8(still.stdout).unwrap(), plain.svg());

    // Another head, other eyes: the hat no one here knows stays.
    let set = ran(
        &user,
        &[
            "bot",
            "set",
            "Ada",
            "--look",
            "face:egg:teal",
            "--eyes",
            "tall",
        ],
    );
    assert_eq!(
        set["bot"]["look"],
        face("egg", "tall", "halo", "none", "jealous")
    );

    // One a later version says with a name this one keeps for itself draws nothing either.
    let sailor = face("dome", "round", "sea-dog", "dandy", "deckhand");
    assert!(user.run(&["daemon", "stop"]).status.success());
    {
        let mut store = Store::open(&user.path("state/flottille/flottille.db")).unwrap();
        let mut ada = store.bot(&id).unwrap().unwrap();
        ada.look = serde_json::from_value(sailor.clone()).unwrap();
        store.update_bot(&ada, None).unwrap();
    }
    assert_eq!(listed(&user)[0]["look"], sailor);
    let still = user.run(&["bot", "face", "Ada"]);
    assert_eq!(String::from_utf8(still.stdout).unwrap(), plain.svg());
}

#[test]
fn a_sailors_pieces_are_kept_and_drawn() {
    let user = user();
    bot(&user, "Ada");
    let plain = flottille_window::face::Still::named("dome", "teal", "awake", 128, false).unwrap();
    for (eyes, top, mark) in [
        ("far-sighted", "sailor", "sea-beard"),
        ("round", "white-cap", "neckerchief"),
        ("round", "oilskin", "stubble"),
        ("round", "none", "jersey"),
        ("round", "none", "sunburn"),
    ] {
        let set = ran(
            &user,
            &[
                "bot",
                "set",
                "Ada",
                "--look",
                "face:dome:teal",
                "--eyes",
                eyes,
                "--top",
                top,
                "--mark",
                mark,
            ],
        );
        assert_eq!(
            set["bot"]["look"],
            face("dome", eyes, top, mark, "calm"),
            "{mark}"
        );
        let still = user.run(&["bot", "face", "Ada"]);
        assert!(still.status.success());
        assert_ne!(still.stdout, plain.svg().as_bytes(), "{mark}");
    }
}

#[test]
fn a_name_that_does_not_exist_is_refused_with_those_that_do() {
    let user = user();
    let worn = face("dome", "iris", "wizard", "freckles", "shy");
    user.call("bot.create", json!({"name": "Ada", "look": worn}))
        .unwrap();
    for (flag, one) in [
        ("--eyes", "half"),
        ("--top", "captain"),
        ("--mark", "whiskers"),
        ("--temper", "grumpy"),
    ] {
        for args in [
            &["bot", "set", "Ada", flag, "nope"][..],
            &[
                "bot",
                "create",
                "Bo",
                "--look",
                "face:egg:red",
                flag,
                "nope",
            ][..],
        ] {
            let why = refused(&user, args);
            assert!(why.contains(one) && why.contains("nope"), "{args:?}: {why}");
        }
    }
    // The three sailors are no choice of a bot: nothing of theirs is taken.
    for sailor in ["deckhand", "sea-dog", "dandy"] {
        for flag in ["--top", "--mark", "--temper"] {
            let why = refused(&user, &["bot", "set", "Ada", flag, sailor]);
            assert!(why.contains(sailor), "{flag} {sailor}: {why}");
        }
        let head = format!("face:{sailor}:red");
        refused(&user, &["bot", "set", "Ada", "--look", &head]);
    }
    let bots = listed(&user);
    assert_eq!(bots.len(), 1, "{bots:?}");
    assert_eq!(bots[0]["look"], worn);

    // They are a face's: a bot that has none says how to give it one.
    bot(&user, "Cy");
    let why = refused(&user, &["bot", "set", "Cy", "--top", "cat"]);
    assert!(
        why.contains("--look") && why.contains("--surprise"),
        "{why}"
    );
}

#[test]
fn a_surprise_gives_another_face_and_keeps_what_is_kept() {
    let user = user();
    let made = ran(&user, &["bot", "create", "Ada", "--surprise"]);
    let first = made["bot"]["look"]["face"].clone();
    for family in ["head", "colour", "eyes", "top", "mark", "temper"] {
        assert!(first[family].is_string(), "{family}: {first}");
    }
    let set = ran(
        &user,
        &["bot", "set", "Ada", "--surprise", "--keep", "head,colour"],
    );
    let second = &set["bot"]["look"]["face"];
    assert_eq!(second["head"], first["head"]);
    assert_eq!(second["colour"], first["colour"]);
    assert_ne!(*second, first);
}

#[test]
fn bot_looks_lists_every_family_and_its_names() {
    let user = user();
    let looks = ran(&user, &["bot", "looks"]);
    let families: Vec<&String> = looks.as_object().unwrap().keys().collect();
    assert_eq!(families.len(), 14, "{families:?}");
    let said = user.run(&["bot", "looks"]);
    let said = String::from_utf8(said.stdout).unwrap();
    for (family, name) in [
        ("head", "squircle"),
        ("colour", "purple"),
        ("eyes", "half"),
        ("top", "oilskin-hood"),
        ("hair", "curls"),
        ("outfit", "watch-jacket"),
        ("temper", "grumpy"),
    ] {
        let names = looks[family].as_array().unwrap();
        assert!(names.contains(&json!(name)), "{family}: {names:?}");
        let line = said.lines().find(|line| line.starts_with(family)).unwrap();
        assert!(line.contains(name), "{line}");
    }
}

#[test]
fn a_bot_of_before_gets_its_own_face_once_at_the_update() {
    let user = user();
    let make = |name: &str, role: &str, look: Value| {
        user.call(
            "bot.create",
            json!({"name": name, "role": role, "look": look}),
        )
        .unwrap();
    };
    let plain = json!({"face": {"head": "egg", "colour": "#12ab34", "mouth": true}});
    make("Ada", "Keeps the recipes.", plain.clone());
    make(
        "Bo",
        "Keeps the recipes.",
        json!({"icon": {"name": "key", "colour": "blue"}}),
    );
    make(
        "Cy",
        "",
        json!({"face": {"head": "dome", "colour": "teal", "top": "none"}}),
    );
    let look = |user: &User, name: &str| {
        let bots = listed(user);
        bots.iter().find(|bot| bot["name"] == name).unwrap()["look"].clone()
    };
    let again = |user: &User| assert!(user.run(&["daemon", "stop"]).status.success());

    // A face chosen since the update is not one of before, whoever chose it.
    again(&user);
    assert_eq!(look(&user, "Ada"), plain);
    let icon = look(&user, "Bo");

    again(&user);
    of_before(&user);
    let own = look(&user, "Ada");
    for (key, kept) in [
        ("head", "egg"),
        ("colour", "#12ab34"),
        ("top", "cook"),
        ("mark", "none"),
    ] {
        assert_eq!(own["face"][key], kept, "{own}");
    }
    assert_eq!(own["face"]["mouth"], true);
    assert!(own["face"]["eyes"].is_string() && own["face"]["temper"].is_string());
    assert_eq!(look(&user, "Bo"), icon, "no face: left alone");
    assert_eq!(
        look(&user, "Cy")["face"]["top"],
        "none",
        "what was chosen stays"
    );
    assert_eq!(look(&user, "Cy")["face"]["temper"], "calm");

    // Once: what the user takes off after it stays off.
    ran(&user, &["bot", "set", "Ada", "--top", "none"]);
    let bare = look(&user, "Ada");
    again(&user);
    assert_eq!(look(&user, "Ada"), bare);

    // Nor after a former build ran, which knows a head, a colour and a mouth, and drops the rest.
    again(&user);
    let db = rusqlite::Connection::open(user.path("state/flottille/flottille.db")).unwrap();
    db.execute(
        "UPDATE bots SET look = ?1 WHERE name = 'Ada'",
        [json!({"face": {"head": "dome", "colour": "red", "mouth": true}}).to_string()],
    )
    .unwrap();
    drop(db);
    let back = look(&user, "Ada");
    assert_eq!(back["face"]["head"], "dome");
    for family in ["eyes", "top", "mark", "temper"] {
        assert_eq!(back["face"][family], bare["face"][family], "{back}");
    }
}

/// Has every bot be one of before, whose face was never chosen nor given: its daemon is stopped.
fn of_before(user: &User) {
    let db = rusqlite::Connection::open(user.path("state/flottille/flottille.db")).unwrap();
    db.execute("UPDATE bots SET worn = NULL", []).unwrap();
}

#[test]
fn a_bot_that_exists_is_moved_to_the_new_pieces_once_and_has_its_former_look_in_the_version_before()
{
    let user = user();
    let before = face("cloud", "iris", "bun", "freckles", "shy");
    for (name, look) in [
        ("Ada", before.clone()),
        ("Bo", json!({"icon": {"name": "key", "colour": "blue"}})),
        ("Cy", face("dome", "tall", "cook", "none", "calm")),
    ] {
        user.call("bot.create", json!({"name": name, "look": look}))
            .unwrap();
    }
    let looks = |user: &User| -> Vec<Value> {
        let bots = listed(user);
        let named =
            |name: &str| bots.iter().find(|bot| bot["name"] == name).unwrap()["look"].clone();
        ["Ada", "Bo", "Cy"].map(named).to_vec()
    };
    let again = || assert!(user.run(&["daemon", "stop"]).status.success());
    let store = || {
        let path = user.path("state/flottille/flottille.db");
        rusqlite::Connection::open(path).unwrap()
    };
    // The look a build of before reads and draws.
    let kept = || -> Value {
        let kept = "SELECT look FROM bots WHERE name = 'Ada' OR name = 'Eve'";
        let kept: String = store().query_row(kept, [], |row| row.get(0)).unwrap();
        serde_json::from_str(&kept).unwrap()
    };
    let was = looks(&user);
    again();
    assert_eq!(looks(&user), was, "one made by this version is never moved");

    // As a version before left them.
    again();
    store()
        .execute("UPDATE bots SET moved_from = NULL", [])
        .unwrap();
    let moved = looks(&user);
    let new = with(
        face("circle", "round", "none", "none", "shy"),
        &json!({"hair": "tied-back"}),
    );
    assert_eq!(moved, [new.clone(), was[1].clone(), was[2].clone()]);
    assert_eq!(kept(), before, "its former look, beside");
    // Another change leaves it there, and a start does not move it again.
    ran(&user, &["bot", "set", "Ada", "--role", "Keeps the maps."]);
    again();
    assert_eq!(looks(&user)[0], new);
    assert_eq!(kept(), before);

    // Gone back to the version before: renamed there, it is the same face, and here the new one.
    again();
    store()
        .execute("UPDATE bots SET name = 'Eve' WHERE name = 'Ada'", [])
        .unwrap();
    assert_eq!(kept(), before);
    let eve = |user: &User| {
        let bots = listed(user);
        bots.iter().find(|bot| bot["name"] == "Eve").unwrap()["look"].clone()
    };
    assert_eq!(eve(&user), new);

    // A face chosen since is the bot's in both, and is not moved.
    ran(&user, &["bot", "set", "Eve", "--top", "captain"]);
    let mut chosen = new;
    chosen["face"]["top"] = "captain".into();
    assert_eq!(kept(), chosen);
    again();
    assert_eq!(eve(&user), chosen);
}

#[test]
fn a_bot_that_is_no_face_for_a_while_wears_again_what_it_wore() {
    let user = user();
    let worn = json!({"face": {"head": "egg", "colour": "teal", "eyes": "iris", "top": "cook",
        "mark": "freckles", "temper": "shy"}});
    let set = |look: Value| {
        user.call("bot.set", json!({"bot": "Ada", "look": look}))
            .unwrap()["bot"]["look"]
            .clone()
    };
    user.call("bot.create", json!({"name": "Ada", "look": worn}))
        .unwrap();
    set(json!({"icon": {"name": "key", "colour": "blue"}}));
    let shown = user.call("bot.show", json!({"bot": "Ada"})).unwrap();
    assert_eq!(shown["bot"]["worn"]["top"], "cook", "a form shows it");
    // As a client of before says it.
    let again = set(json!({"face": {"head": "egg", "colour": "teal"}}));
    assert_eq!(again, worn);
    assert!(user.run(&["daemon", "stop"]).status.success());
    assert_eq!(listed(&user)[0]["look"], worn, "it is not dressed again");

    // And from the command line, which says a head and a colour.
    set(json!({"icon": {"name": "key", "colour": "blue"}}));
    let again = ran(&user, &["bot", "set", "Ada", "--look", "face:egg:teal"]);
    assert_eq!(again["bot"]["look"], worn, "shy still");
}

#[test]
fn a_part_of_a_face_is_set_alone() {
    let user = user();
    let worn = json!({"face": {"head": "egg", "colour": "teal", "mouth": true, "eyes": "iris",
        "top": "cook", "mark": "freckles", "temper": "shy"}});
    user.call("bot.create", json!({"name": "Ada", "look": worn}))
        .unwrap();
    let set = |look: Value| user.call("bot.set", json!({"bot": "Ada", "look": look}));
    let kept = set(json!({"face": {"top": "none"}})).unwrap()["bot"]["look"].clone();
    let mut bare = worn.clone();
    bare["face"]["top"] = "none".into();
    assert_eq!(kept, bare, "its mouth too");
    // A mouth that is null beside a head and a colour is the one it has.
    let kept = set(json!({"face": {"head": "dome", "colour": "red", "mouth": null}}));
    assert_eq!(kept.unwrap()["bot"]["look"]["face"]["mouth"], true);
    bot(&user, "Bo");
    let refused = user.call(
        "bot.set",
        json!({"bot": "Bo", "look": {"face": {"top": "cat"}}}),
    );
    assert!(refused.is_err(), "no face to change a part of");
}

/// What a face has beside what the faces of before have, a piece of each family.
fn new_pieces() -> Value {
    json!({"hair": "fringe", "hair_colour": "blond", "beard": "stubble", "glasses": "round",
        "brows": "brows", "lashes": "lashes", "spacing": "close", "outfit": "jersey"})
}

/// `look`, a face, with `pieces` too.
fn with(mut look: Value, pieces: &Value) -> Value {
    let face = look["face"].as_object_mut().unwrap();
    face.extend(pieces.as_object().unwrap().clone());
    look
}

#[test]
fn each_new_piece_is_set_by_the_command_line() {
    let user = user();
    ran(&user, &["bot", "create", "Ada", "--look", "face:dome:teal"]);
    let mut look = face("dome", "round", "none", "none", "calm");
    for (family, name) in new_pieces().as_object().unwrap() {
        let flag = format!("--{}", family.replace('_', "-"));
        let set = ran(&user, &["bot", "set", "Ada", &flag, name.as_str().unwrap()]);
        look["face"][family.as_str()] = name.clone();
        assert_eq!(set["bot"]["look"], look, "{flag}");
        // Another is refused with those that exist, in the making of a bot too.
        for args in [
            &["bot", "set", "Ada", &flag, "nope"][..],
            &[
                "bot",
                "create",
                "Bo",
                "--look",
                "face:egg:red",
                &flag,
                "nope",
            ][..],
        ] {
            let why = refused(&user, args);
            assert!(why.contains(name.as_str().unwrap()), "{args:?}: {why}");
        }
    }
    assert_eq!(
        look,
        with(face("dome", "round", "none", "none", "calm"), &new_pieces())
    );
    // A new name of a family of before.
    for (flag, family, name) in [
        ("--eyes", "eyes", "calm"),
        ("--eyes", "eyes", "half"),
        ("--top", "top", "cap"),
        ("--top", "top", "oilskin-hood"),
        ("--temper", "temper", "gloomy"),
    ] {
        let set = ran(&user, &["bot", "set", "Ada", flag, name]);
        look["face"][family] = name.into();
        assert_eq!(set["bot"]["look"], look, "{name}");
    }
    let set = ran(
        &user,
        &["bot", "set", "Ada", "--look", "face:tall-pill:teal"],
    );
    look["face"]["head"] = "tall-pill".into();
    assert_eq!(set["bot"]["look"], look, "another head keeps the rest");

    // What is taken off is written as such, alone; the store keeps it all.
    let set = ran(&user, &["bot", "set", "Ada", "--glasses", "none"]);
    look["face"]["glasses"] = "none".into();
    assert_eq!(set["bot"]["look"], look);
    assert_eq!(set["bot"]["appearance"]["glasses"], "none");
    assert_eq!(set["bot"]["appearance"]["hair"], "fringe");
    assert!(user.run(&["daemon", "stop"]).status.success());
    assert_eq!(listed(&user)[0]["look"], look);
}

#[test]
fn a_client_of_before_that_saves_a_face_loses_none_of_the_new_pieces() {
    let user = user();
    let look = with(
        face("dome", "iris", "wizard", "freckles", "shy"),
        &new_pieces(),
    );
    user.call("bot.create", json!({"name": "Ada", "look": look}))
        .unwrap();
    for (said, kept) in [
        // The window of 0.8: what changed alone, then a whole face.
        (
            json!({"face": {"top": "cook"}}),
            face("dome", "iris", "cook", "freckles", "shy"),
        ),
        (
            face("egg", "tall", "none", "none", "calm"),
            face("egg", "tall", "none", "none", "calm"),
        ),
        // The one of 0.7.3.
        (
            json!({"face": {"head": "tv", "colour": "teal"}}),
            face("tv", "tall", "none", "none", "calm"),
        ),
    ] {
        let set = user
            .call("bot.set", json!({"bot": "Ada", "look": said}))
            .unwrap();
        assert_eq!(set["bot"]["look"], with(kept, &new_pieces()), "{said}");
    }
}

#[test]
fn a_former_build_that_ran_meanwhile_takes_off_none_of_the_new_pieces() {
    let user = user();
    let look = with(
        face("dome", "iris", "wizard", "freckles", "shy"),
        &new_pieces(),
    );
    user.call("bot.create", json!({"name": "Ada", "look": look}))
        .unwrap();
    // What the former build wrote as the bot was given another hat: the names it knows.
    for (worn, known) in [
        (true, face("dome", "iris", "cook", "freckles", "shy")),
        // And one of before any of them.
        (false, json!({"face": {"head": "dome", "colour": "teal"}})),
    ] {
        assert!(user.run(&["daemon", "stop"]).status.success());
        let db = rusqlite::Connection::open(user.path("state/flottille/flottille.db")).unwrap();
        db.execute("UPDATE bots SET look = ?1", [known.to_string()])
            .unwrap();
        if worn {
            let mut wears = known["face"].clone();
            wears.as_object_mut().unwrap().remove("head");
            wears.as_object_mut().unwrap().remove("colour");
            db.execute("UPDATE bots SET worn = ?1", [wears.to_string()])
                .unwrap();
        }
        drop(db);
        let back = with(
            face("dome", "iris", "cook", "freckles", "shy"),
            &new_pieces(),
        );
        assert_eq!(listed(&user)[0]["look"], back);
    }
}

#[test]
fn a_new_piece_of_a_later_version_is_kept_and_draws_nothing() {
    use flottille_window::face::{Still, Style, Temper};
    let user = user();
    let id = bot(&user, "Ada");
    assert!(user.run(&["daemon", "stop"]).status.success());
    let later = with(
        face("dome", "round", "none", "none", "calm"),
        &json!({"hair": "wings", "outfit": "cape"}),
    );
    {
        let mut store = Store::open(&user.path("state/flottille/flottille.db")).unwrap();
        let mut ada = store.bot(&id).unwrap().unwrap();
        ada.look = serde_json::from_value(later.clone()).unwrap();
        store.update_bot(&ada, None).unwrap();
    }
    assert_eq!(listed(&user)[0]["look"], later);
    let still = user.run(&["bot", "face", "Ada"]);
    let calm = Style {
        temper: Some(Temper::Calm),
        ..Style::default()
    };
    let plain = Still::named_dressed("dome", "teal", "awake", 128, false, calm).unwrap();
    assert_eq!(String::from_utf8(still.stdout).unwrap(), plain.svg());
    // Said again beside another change, it is no one's mistake; set on another bot, it is.
    let again = with(
        json!({"face": {"beard": "short"}}),
        &json!({"hair": "wings"}),
    );
    let set = user
        .call("bot.set", json!({"bot": "Ada", "look": again}))
        .unwrap();
    assert_eq!(
        set["bot"]["look"],
        with(later.clone(), &json!({"beard": "short"}))
    );
    user.call("bot.create", json!({"name": "Bo", "look": later}))
        .unwrap_err();
}

#[test]
fn a_new_piece_is_drawn_and_offered_and_one_of_before_is_the_nearest_to_it() {
    let user = user();
    ran(
        &user,
        &["bot", "create", "Ada", "--look", "face:squircle:teal"],
    );
    let drawn = |user: &User, look: &Value| {
        let look = json!({"bot": "Ada", "look": look});
        user.call("bot.set", look).unwrap();
        let still = user.run(&["bot", "face", "Ada"]);
        assert!(still.status.success());
        String::from_utf8(still.stdout).unwrap()
    };
    let mut before = drawn(&user, &json!({"face": {"top": "none"}}));
    for (family, name) in new_pieces().as_object().unwrap() {
        // The colour of the hair shows on the hair, which comes before it.
        let now = drawn(&user, &json!({"face": {family: name}}));
        assert!(now != before || family == "hair_colour", "{family}");
        before = now;
    }
    let sprout = drawn(&user, &face("circle", "round", "sprout", "none", "calm"));
    let leaves = drawn(&user, &face("cloud", "dots", "leaves", "freckles", "calm"));
    assert_eq!(leaves, sprout);

    let looks = ran(&user, &["bot", "looks"]);
    for (family, name) in new_pieces().as_object().unwrap() {
        assert!(looks[family].as_array().unwrap().contains(name), "{family}");
    }
    assert!(!looks["top"].as_array().unwrap().contains(&json!("wizard")));
    let why = refused(&user, &["bot", "set", "Ada", "--top", "halo"]);
    assert!(
        !why.contains("wizard") && why.contains("oilskin-hood"),
        "{why}"
    );
    let help = user.run(&["bot", "set", "--help"]);
    let help = String::from_utf8(help.stdout).unwrap();
    assert!(help.contains("--mark") && help.contains("--hair"), "{help}");
}
