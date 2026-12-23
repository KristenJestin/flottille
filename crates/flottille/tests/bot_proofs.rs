//! What proves a bot's task done (#2224, `docs/bots.md`, "Its tasks"): a link, a file of its scope,
//! kept as it was, the report of a session, or a run that ended well. Against the real daemon with
//! the fake ACP agent, a throwaway project and temporary XDG folders.

use crate::common;

use std::path::PathBuf;
use std::time::{Duration, Instant};

use common::User;
use common::mcp::{Answer, Mcp, server_of};
use serde_json::{Value, json};

fn user() -> User {
    let user = User::with_fake_agent();
    user.fake_script(json!({"turns": [
        {"when": "hello", "do": [{"mcp": {"tool": "tell", "arguments": {"text": "Hello."}}}]},
        {"when": "Check the export.", "do": [
            {"mcp": {"tool": "report", "arguments": {"text": "The export holds every row."}}},
            {"say": "Reported."}
        ]}
    ]}));
    project(&user, "app");
    user
}

/// The project `name`, over a throwaway repository: its folder.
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

fn idle(user: &User, agent: &str) -> bool {
    user.call("agent.show", json!({"agent": agent})).unwrap()["agent"]["state"] == "idle"
}

/// The bot Ada in `mode`, its scope `app`, once it answered: its id, its MCP session, and a task of
/// its own.
fn bot(user: &User, mode: &str) -> (String, Mcp, u64) {
    let made = user
        .call(
            "bot.create",
            json!({"name": "Ada", "look": {"colour": "#3b82f6"}, "mode": mode, "scope": ["app"]}),
        )
        .unwrap();
    let id = made["bot"]["id"].as_str().unwrap().to_owned();
    let opened = user.received_requests("session/new").len();
    user.call("bot.send", json!({"bot": id, "message": "hello"}))
        .unwrap();
    let (url, authorization) = server_of(user, opened);
    eventually("the bot's answer", || idle(user, &id));
    let mcp = Mcp::initialize(&url, &authorization);
    let added = mcp.call(
        "bot_task",
        json!({"action": "add", "title": "Draw the logo"}),
    );
    assert!(!added.error, "{}", added.text);
    let task = user.call("bot.tasks", json!({"bot": id})).unwrap()["open"][0]["id"]
        .as_u64()
        .unwrap();
    (id, mcp, task)
}

fn done(mcp: &Mcp, task: u64, proof: &str) -> Answer {
    mcp.call(
        "bot_task",
        json!({"action": "update", "task": task, "state": "done", "proof": proof}),
    )
}

/// The bot's only task, open or not.
fn task(user: &User, bot: &str) -> Value {
    let listed = user.call("bot.tasks", json!({"bot": bot})).unwrap();
    match listed["open"].as_array().unwrap().first() {
        Some(task) => task.clone(),
        None => listed["history"][0].clone(),
    }
}

/// The file kept of the proof of `task`, as every device reads it.
fn kept(user: &User, bot: &str, task: &Value) -> String {
    use base64::Engine as _;
    let shown = &task["proof_file"]["shown"];
    let answer = user
        .call("agent.file", json!({"agent": bot, "shown": shown}))
        .unwrap_or_else(|why| panic!("{why:?}: {task}"));
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(answer["data"].as_str().unwrap())
        .unwrap();
    String::from_utf8(bytes).unwrap()
}

fn run_id(answer: &Answer) -> String {
    answer
        .text
        .strip_prefix("run ")
        .and_then(|rest| rest.split(':').next())
        .unwrap_or_else(|| panic!("no run in {}", answer.text))
        .to_owned()
}

#[test]
fn a_link_proves_a_task_and_keeps_no_file() {
    let user = user();
    let (bot, mcp, id) = bot(&user, "ask");

    let answer = done(&mcp, id, "https://forge.example/app/pull/7");

    assert!(!answer.error, "{}", answer.text);
    let task = task(&user, &bot);
    assert_eq!(task["proof"], "https://forge.example/app/pull/7");
    assert!(task["proof_file"].is_null(), "{task}");
}

#[test]
fn a_file_of_its_scope_proves_a_task_and_is_kept_as_it_was() {
    let user = user();
    let logo = user.path("work/app/logo.svg");
    std::fs::write(&logo, "<svg>one</svg>").unwrap();
    let (bot, mcp, id) = bot(&user, "ask");

    let answer = done(&mcp, id, logo.to_str().unwrap());

    assert!(!answer.error, "{}", answer.text);
    let done = task(&user, &bot);
    assert_eq!(done["state"], "done");
    assert_eq!(done["proof"], "logo.svg");
    assert_eq!(done["proof_file"]["name"], "logo.svg");
    assert_eq!(kept(&user, &bot, &done), "<svg>one</svg>");
    // Drawn again, then removed: the proof is what it was.
    std::fs::write(&logo, "<svg>two</svg>").unwrap();
    assert_eq!(kept(&user, &bot, &done), "<svg>one</svg>");
    std::fs::remove_file(&logo).unwrap();
    assert_eq!(kept(&user, &bot, &done), "<svg>one</svg>");

    // Reopened, it has no proof, and the copy goes.
    let shown = done["proof_file"]["shown"].clone();
    let again = mcp.call("bot_task", json!({"action": "reopen", "task": id}));
    assert!(!again.error, "{}", again.text);
    let open = task(&user, &bot);
    assert!(
        open["proof"].is_null() && open["proof_file"].is_null(),
        "{open}"
    );
    let gone = user.call("agent.file", json!({"agent": bot, "shown": shown}));
    assert!(gone.is_err(), "{gone:?}");
}

#[test]
fn a_proof_replaced_leaves_no_copy_of_the_former() {
    let user = user();
    let (bot, mcp, id) = bot(&user, "ask");
    let given = |proof: &str| {
        let answer = mcp.call(
            "bot_task",
            json!({"action": "update", "task": id, "proof": proof}),
        );
        assert!(!answer.error, "{}", answer.text);
        task(&user, &bot)
    };
    let gone = |former: &Value| {
        let shown = &former["proof_file"]["shown"];
        user.call("agent.file", json!({"agent": bot, "shown": shown}))
            .is_err()
    };
    let readme = user.path("work/app/README.md").display().to_string();

    let first = given(&readme);
    let second = given(&readme);
    assert!(gone(&first));
    assert_eq!(kept(&user, &bot, &second), "app\n");
    given("https://forge.example/app/pull/7");
    assert!(gone(&second));
}

#[test]
fn a_file_of_a_session_s_workspace_proves_a_task() {
    let user = user();
    let made = user
        .call(
            "workspace.create",
            json!({"project": "app", "name": "logo", "offline": true}),
        )
        .unwrap();
    let folder = made["folder"].as_str().unwrap_or_else(|| panic!("{made}"));
    let logo = PathBuf::from(folder).join("logo.svg");
    std::fs::write(&logo, "<svg>drawn</svg>").unwrap();
    let (bot, mcp, id) = bot(&user, "ask");

    let answer = done(&mcp, id, logo.to_str().unwrap());

    assert!(!answer.error, "{}", answer.text);
    assert_eq!(kept(&user, &bot, &task(&user, &bot)), "<svg>drawn</svg>");
}

#[test]
fn a_file_of_a_workspace_of_a_project_out_of_its_scope_is_refused() {
    let user = user();
    project(&user, "kit");
    let made = user
        .call(
            "workspace.create",
            json!({"project": "kit", "name": "logo", "offline": true}),
        )
        .unwrap();
    let folder = made["folder"].as_str().unwrap_or_else(|| panic!("{made}"));
    let logo = PathBuf::from(folder).join("logo.svg");
    std::fs::write(&logo, "<svg>drawn</svg>").unwrap();
    let (bot, mcp, id) = bot(&user, "ask");

    let answer = done(&mcp, id, logo.to_str().unwrap());

    assert!(answer.error, "{}", answer.text);
    assert!(
        answer.text.contains("outside what this agent may show"),
        "{}",
        answer.text
    );
    assert!(task(&user, &bot)["proof"].is_null());
}

#[test]
fn a_workspace_path_in_a_bot_s_message_opens() {
    use base64::Engine as _;
    let user = user();
    let made = user
        .call(
            "workspace.create",
            json!({"project": "app", "name": "logo", "offline": true}),
        )
        .unwrap();
    let folder = made["folder"].as_str().unwrap_or_else(|| panic!("{made}"));
    let logo = PathBuf::from(folder).join("logo.svg");
    std::fs::write(&logo, "<svg>drawn</svg>").unwrap();
    user.fake_script(json!({"turns": [
        {"when": "hello", "do": [{"say": format!("Drawn: `{}`.", logo.display())}]}
    ]}));
    let (bot, _, _) = bot(&user, "ask");

    let events = user.call("agent.show", json!({"agent": bot})).unwrap()["events"].clone();
    let shown = events
        .as_array()
        .unwrap()
        .iter()
        .find(|event| event["name"] == "agent.path_shown")
        .unwrap_or_else(|| panic!("no path said: {events}"));
    let answer = user
        .call("agent.file", json!({"agent": bot, "shown": shown["seq"]}))
        .unwrap();
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(answer["data"].as_str().unwrap())
        .unwrap();
    assert_eq!(bytes, b"<svg>drawn</svg>");
}

#[test]
fn the_text_of_a_file_is_kept_masked_and_a_binary_as_it_is() {
    use base64::Engine as _;
    let user = user();
    let app = user.path("work/app");
    // Invented values: one shaped as a token, one the project's file of secrets holds.
    let token = format!("ghp_{}", "InventedValue1".repeat(3));
    std::fs::write(app.join(".env"), "DB_PASSWORD=invented-pass-42\n").unwrap();
    std::fs::write(
        app.join("check.log"),
        format!("signed in with {token} and invented-pass-42\nall is well\n"),
    )
    .unwrap();
    let mut binary = b"\x89PNG\xff\x00".to_vec();
    binary.extend(token.as_bytes());
    std::fs::write(app.join("shot.png"), &binary).unwrap();
    let (bot, mcp, id) = bot(&user, "ask");
    let given = |name: &str| {
        let answer = mcp.call(
            "bot_task",
            json!({"action": "update", "task": id, "proof": app.join(name)}),
        );
        assert!(!answer.error, "{}", answer.text);
        task(&user, &bot)
    };

    let text = kept(&user, &bot, &given("check.log"));
    assert!(text.contains("all is well"), "{text}");
    assert!(!text.contains(&token), "{text}");
    assert!(!text.contains("invented-pass-42"), "{text}");

    // A byte that is no UTF-8 leaves it a text; one with no secret is kept as it came.
    let mut accented = b"caf\xe9: signed in with invented-pass-42\n".to_vec();
    std::fs::write(app.join("old.log"), &accented).unwrap();
    let text = kept(&user, &bot, &given("old.log"));
    assert!(text.contains(": signed in with "), "{text}");
    assert!(!text.contains("invented-pass-42"), "{text}");
    accented.truncate(4);
    std::fs::write(app.join("plain.log"), &accented).unwrap();
    let shown = given("plain.log")["proof_file"]["shown"].clone();
    let answer = user
        .call("agent.file", json!({"agent": bot, "shown": shown}))
        .unwrap();
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(answer["data"].as_str().unwrap())
        .unwrap();
    assert_eq!(bytes, accented);

    let shown = given("shot.png")["proof_file"]["shown"].clone();
    let answer = user
        .call("agent.file", json!({"agent": bot, "shown": shown}))
        .unwrap();
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(answer["data"].as_str().unwrap())
        .unwrap();
    assert_eq!(bytes, binary);
}

#[test]
fn a_file_named_by_a_relative_path_is_asked_for_by_its_full_one() {
    let user = user();
    let (_, mcp, id) = bot(&user, "ask");
    let answer = done(&mcp, id, "README.md");
    assert!(answer.error, "{}", answer.text);
    assert!(answer.text.contains("by its full path"), "{}", answer.text);
}

#[test]
fn a_file_outside_its_scope_is_refused() {
    let user = user();
    let other = project(&user, "kit");
    std::fs::write(other.join("logo.svg"), "<svg/>").unwrap();
    std::fs::write(user.path("work/app/.env"), "TOKEN=invented\n").unwrap();
    std::fs::create_dir_all(user.path("work/app/docs")).unwrap();
    let (bot, mcp, id) = bot(&user, "ask");

    for (proof, why) in [
        (other.join("logo.svg"), "outside what this agent may show"),
        (user.path("work/app/.env"), "a file of secrets"),
        (user.path("work/app/docs"), "is a folder"),
        (user.path("work/app/none.svg"), "it is not a file"),
    ] {
        let answer = done(&mcp, id, proof.to_str().unwrap());
        assert!(answer.error, "{}", answer.text);
        assert!(answer.text.starts_with("refused: "), "{}", answer.text);
        assert!(answer.text.contains(why), "{}", answer.text);
        // The user has one machine: no other is spoken of.
        assert!(!answer.text.contains("another machine"), "{}", answer.text);
    }

    let task = task(&user, &bot);
    assert_eq!(task["state"], "to_do");
    assert!(task["proof"].is_null(), "{task}");
    // A proof asks nobody.
    let requests = user.call("approval.list", json!({})).unwrap();
    assert_eq!(requests["requests"], json!([]));
}

#[test]
fn a_session_s_report_proves_a_task() {
    let user = user();
    let (bot, mcp, id) = bot(&user, "ask");
    let started = user
        .call("agent.run", json!({"project": "app", "message": "hello"}))
        .unwrap();
    let session = started["agent"]["id"].as_str().unwrap().to_owned();
    eventually("the session's first turn", || idle(&user, &session));
    user.call("agent.rename", json!({"agent": session, "title": "Export"}))
        .unwrap();

    let early = done(&mcp, id, &session);
    assert!(early.error, "{}", early.text);
    assert!(early.text.contains("has made no report"), "{}", early.text);

    user.call(
        "agent.send",
        json!({"agent": session, "message": "Check the export."}),
    )
    .unwrap();
    eventually("its report", || {
        user.call("agent.show", json!({"agent": session})).unwrap()["events"]
            .as_array()
            .unwrap()
            .iter()
            .any(|event| event["name"] == "agent.reported")
    });
    let answer = done(&mcp, id, &session);

    assert!(!answer.error, "{}", answer.text);
    let done = task(&user, &bot);
    assert_eq!(done["proof"], "Report of «Export»");
    assert_eq!(kept(&user, &bot, &done), "The export holds every row.");
}

#[test]
fn a_session_out_of_its_scope_proves_nothing() {
    let user = user();
    project(&user, "kit");
    let (_, mcp, id) = bot(&user, "full");
    let started = user
        .call(
            "agent.run",
            json!({"project": "kit", "message": "Check the export."}),
        )
        .unwrap();
    let session = started["agent"]["id"].as_str().unwrap().to_owned();
    eventually("the session's turn", || idle(&user, &session));

    let answer = done(&mcp, id, &session);

    assert!(answer.error, "{}", answer.text);
    assert!(
        answer.text.contains("is no session nor run of your scope"),
        "{}",
        answer.text
    );
}

#[test]
fn a_run_that_ended_well_proves_a_task_and_one_that_failed_does_not() {
    let user = user();
    let (bot, mcp, id) = bot(&user, "full");
    let failed = run_id(&mcp.call("run", json!({"line": "false"})));
    let passed = run_id(&mcp.call("run", json!({"line": "echo every row is there"})));

    let refused = done(&mcp, id, &failed);
    assert!(refused.error, "{}", refused.text);
    assert!(
        refused.text.contains("ended with exit code 1"),
        "{}",
        refused.text
    );
    let answer = done(&mcp, id, &passed);

    assert!(!answer.error, "{}", answer.text);
    let done = task(&user, &bot);
    assert_eq!(
        done["proof"],
        "Run of «echo every row is there», exit code 0"
    );
    let text = kept(&user, &bot, &done);
    assert!(text.starts_with("$ echo every row is there\n"), "{text}");
    assert!(text.trim_end().ends_with("\nevery row is there"), "{text}");
}
