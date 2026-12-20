//! The scenarios of a bot's notebook (`docs/bots.md`, "Its notebook"): its own free-text working
//! state, one text of at most 8,000 characters, written and read with `notebook`, given back in its
//! own part of its context only when its process starts, and read by the user with `bot.notebook`
//! alone. The agents are fake ACP agents (`crates/flottille-fake-agent`), in throwaway
//! repositories and temporary XDG folders.

use crate::common;

use std::time::{Duration, Instant};

use common::User;
use common::mcp::{Mcp, server_of};
use serde_json::{Value, json};

/// What the boundary between the shared part of the instructions and the agent's own is.
const BOUNDARY: &str = "__SYSTEM_PROMPT_DYNAMIC_BOUNDARY__";

/// A value of the daemon's environment, which every text an agent stores is masked of.
const SECRET: &str = "s3cr3t-notebook-value-5150";

/// The checkpoint the bot writes in the memory-first turn of its compaction.
const CHECKPOINT: &str = "## Goal\nAnswer the user.\n## Next\nWait for their next message.";

/// The bot's `tell` of `text`.
fn told(text: &str) -> Value {
    json!({"mcp": {"tool": "tell", "arguments": {"text": text}}})
}

fn user() -> User {
    with_app(base())
}

/// A bot's fake agent: `FULL` reports a context past 70 % of its window, which
/// Flottille's compaction takes at rest after the turn, first asking the bot for its checkpoint.
fn base() -> User {
    let user = User::with_fake_agent().with_env("FLOTTILLE_BOT_BACK_MS", "1500");
    // The new session after a compaction opens on the checkpoint and the latest messages: its
    // turn comes first, before those the latest messages would match.
    user.fake_script(json!({"turns": [
        {"when": "<checkpoint>", "do": [{"say": "Picking up."},
            {"usage": {"used": 25_000, "size": 200_000}}]},
        {"when": "Before Flottille compacts your conversation", "do": [{"say": CHECKPOINT}]},
        // The bot answers the user with `tell` (#2048): no reminder comes after.
        {"when": "hello", "do": [told("Hello."), {"say": "Hello from the bot."}]},
        {"when": "again", "do": [told("Again."), {"say": "Here again."}]},
        {"when": "FULL", "do": [told("Working."), {"say": "A long piece of work."},
            {"usage": {"used": 150_000, "size": 200_000}}]}
    ]}));
    user
}

/// `user` with a project `app` over a throwaway repository.
fn with_app(user: User) -> User {
    let folder = user.path("work/app");
    user.git_init(&folder);
    std::fs::write(folder.join("README.md"), "app\n").unwrap();
    user.git(&folder, &["add", "."]);
    user.git(&folder, &["commit", "--quiet", "-m", "start"]);
    user.call("project.add", json!({"folder": folder, "name": "app"}))
        .unwrap();
    user
}

fn eventually(what: &str, check: impl Fn() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(20);
    while !check() {
        assert!(Instant::now() < deadline, "{what} never happened");
        std::thread::sleep(Duration::from_millis(25));
    }
}

fn bot(user: &User) -> String {
    user.call(
        "bot.create",
        json!({"name": "Ada", "look": {"colour": "#3b82f6"}, "role": ""}),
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

fn state(user: &User, id: &str) -> String {
    user.call("bot.list", json!({})).unwrap()["bots"]
        .as_array()
        .unwrap()
        .iter()
        .find(|bot| bot["id"] == id)
        .and_then(|bot| bot["state"].as_str())
        .unwrap_or_default()
        .to_owned()
}

/// The bot `id` once it answered its first message: its MCP session.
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

/// The part after the boundary of the system prompt a session was opened or resumed with.
fn own_part(opened: &Value) -> String {
    let prompt = &opened["params"]["_meta"]["claudeCode"]["options"]["systemPrompt"]["prompt"];
    assert_eq!(prompt[1], BOUNDARY, "{opened:#}");
    prompt[2].as_str().unwrap_or_default().to_owned()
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

fn prompts(user: &User) -> Vec<String> {
    user.received_requests("session/prompt")
        .iter()
        .map(|prompt| prompt["params"]["prompt"].to_string())
        .collect()
}

#[test]
fn notebook_write_stores_the_text_and_read_gives_it_back() {
    let user = user();
    let id = bot(&user);
    let mcp = talked_to(&user, &id);

    let text = "Waiting for the checks of #12.\nNext: merge it, then the export.";
    let written = mcp.call("notebook", json!({"action": "write", "text": text}));
    assert!(!written.error, "{}", written.text);
    let read = mcp.call("notebook", json!({"action": "read"}));
    assert!(!read.error, "{}", read.text);
    assert!(read.text.contains(text), "{}", read.text);
}

#[test]
fn a_text_over_8000_characters_is_refused_with_the_sizes_and_the_stored_text_is_unchanged() {
    let user = user();
    let id = bot(&user);
    let mcp = talked_to(&user, &id);
    let kept = mcp.call("notebook", json!({"action": "write", "text": "Keep this."}));
    assert!(!kept.error, "{}", kept.text);

    let refused = mcp.call(
        "notebook",
        json!({"action": "write", "text": "é".repeat(8_001)}),
    );

    assert!(refused.error, "{}", refused.text);
    assert!(refused.text.contains("8001"), "{}", refused.text);
    assert!(refused.text.contains("8000"), "{}", refused.text);
    let read = mcp.call("notebook", json!({"action": "read"}));
    assert!(read.text.contains("Keep this."), "{}", read.text);
    // Exactly the cap is taken.
    let full = mcp.call(
        "notebook",
        json!({"action": "write", "text": "é".repeat(8_000)}),
    );
    assert!(!full.error, "{}", full.text);
}

#[test]
fn after_a_write_the_bots_next_prompt_does_not_repeat_the_notebook() {
    let user = user();
    let id = bot(&user);
    let mcp = talked_to(&user, &id);
    let sessions = opened(&user).len();
    let written = mcp.call(
        "notebook",
        json!({"action": "write", "text": "Remember the zebra migration."}),
    );
    assert!(!written.error, "{}", written.text);

    user.call("bot.send", json!({"bot": id, "message": "again"}))
        .unwrap();
    eventually("its second answer", || {
        said(&user, &id).contains("Here again.")
    });

    // The same process and session: what was given when it opened is untouched.
    assert_eq!(opened(&user).len(), sessions);
    let last = prompts(&user).pop().unwrap();
    assert!(last.contains("again"), "{last}");
    assert!(!last.contains("zebra migration"), "{last}");
}

#[test]
fn the_bots_process_restarted_holds_the_notebook_after_the_cache_boundary() {
    let user = user();
    let id = bot(&user);
    let mcp = talked_to(&user, &id);
    // Its first process opened with an empty notebook: nothing of one is in it.
    assert!(!own_part(&opened(&user)[0]).contains("<notebook>"));
    let written = mcp.call(
        "notebook",
        json!({"action": "write", "text": "Remember the zebra migration."}),
    );
    assert!(!written.error, "{}", written.text);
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
    user.call("bot.send", json!({"bot": id, "message": "again"}))
        .unwrap();
    eventually("its answer", || said(&user, &id).contains("Here again."));

    let sessions = opened(&user);
    assert_eq!(sessions.len(), 2, "{sessions:#?}");
    let opened = &sessions[1];
    let prompt = &opened["params"]["_meta"]["claudeCode"]["options"]["systemPrompt"]["prompt"];
    assert!(
        !prompt[0]
            .as_str()
            .unwrap()
            .contains("Remember the zebra migration."),
        "the shared part holds no notebook"
    );
    let own = own_part(opened);
    assert!(own.contains("Remember the zebra migration."), "{own}");
}

#[test]
fn bot_notebook_gives_the_text_and_no_method_writes_it_for_the_user() {
    let user = user();
    let id = bot(&user);
    assert_eq!(
        user.call("bot.notebook", json!({"bot": id})).unwrap()["text"],
        ""
    );
    let mcp = talked_to(&user, &id);
    mcp.call(
        "notebook",
        json!({"action": "write", "text": "Next: the export."}),
    );

    let shown = user.call("bot.notebook", json!({"bot": "Ada"})).unwrap();
    assert_eq!(shown["bot"], id.as_str());
    assert_eq!(shown["text"], "Next: the export.");
    // Nothing writes it but the bot.
    assert!(
        user.call("bot.set", json!({"bot": id, "notebook": "x"}))
            .is_err()
    );
    for method in ["bot.notebook_set", "bot.write_notebook", "bot.set_notebook"] {
        assert!(
            user.call(method, json!({"bot": id, "text": "x"})).is_err(),
            "{method}"
        );
    }
    assert_eq!(
        user.call("bot.notebook", json!({"bot": id})).unwrap()["text"],
        "Next: the export."
    );
}

#[test]
fn only_a_bot_has_the_notebook() {
    let user = user();
    let id = bot(&user);
    let mcp = talked_to(&user, &id);
    assert!(mcp.names().iter().any(|name| name == "notebook"));

    let session = user
        .call("agent.run", json!({"project": "app", "message": "hello"}))
        .unwrap()["agent"]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let store =
        flottille_core::store::Store::open_read_only(&user.path("state/flottille/flottille.db"))
            .unwrap();
    let tools = store.agent(&session).unwrap().unwrap().tools;
    assert!(
        !tools.iter().any(|tool| tool.ends_with("__notebook")),
        "{tools:?}"
    );
}

#[test]
fn a_secret_in_the_bots_environment_written_to_its_notebook_comes_back_masked_from_bot_notebook() {
    let user = with_app(base().with_env("NOTEBOOK_SECRET", SECRET));
    let id = bot(&user);
    let mcp = talked_to(&user, &id);

    let written = mcp.call(
        "notebook",
        json!({"action": "write", "text": format!("The deploy key is {SECRET}.")}),
    );
    assert!(!written.error, "{}", written.text);

    let shown = user.call("bot.notebook", json!({"bot": id})).unwrap();
    let text = shown["text"].as_str().unwrap();
    assert!(!text.contains(SECRET), "{text}");
    assert!(text.contains("The deploy key is [masked]."), "{text}");
    let read = mcp.call("notebook", json!({"action": "read"}));
    assert!(!read.text.contains(SECRET), "{}", read.text);
}

#[test]
fn the_size_in_a_writes_answer_is_counted_after_masking() {
    let user = with_app(base().with_env("NOTEBOOK_SECRET", SECRET));
    let id = bot(&user);
    let mcp = talked_to(&user, &id);
    let text = format!("The deploy key is {SECRET}.");
    let kept = "The deploy key is [masked].";
    assert_ne!(text.chars().count(), kept.chars().count());

    let written = mcp.call("notebook", json!({"action": "write", "text": text}));

    assert!(!written.error, "{}", written.text);
    let counted = format!("{} of 8000 characters", kept.chars().count());
    assert!(written.text.contains(&counted), "{}", written.text);
    let read = mcp.call("notebook", json!({"action": "read"}));
    assert!(read.text.contains(&counted), "{}", read.text);
}

#[test]
fn after_a_compaction_the_bots_new_process_opens_with_its_notebook_after_the_boundary() {
    let user = user();
    let id = bot(&user);
    let mcp = talked_to(&user, &id);
    let written = mcp.call(
        "notebook",
        json!({"action": "write", "text": "Remember the zebra migration."}),
    );
    assert!(!written.error, "{}", written.text);
    assert_eq!(opened(&user).len(), 1);

    user.call("bot.send", json!({"bot": id, "message": "FULL"}))
        .unwrap();
    eventually("the compaction", || {
        !user.call("bot.show", json!({"bot": id})).unwrap()["bot"]["compacted_at"].is_null()
    });
    user.call("bot.send", json!({"bot": id, "message": "again"}))
        .unwrap();
    eventually("its answer after the compaction", || {
        said(&user, &id).contains("Here again.")
    });

    let sessions = opened(&user);
    assert_eq!(sessions.len(), 2, "{sessions:#?}");
    let after = &sessions[1];
    assert_eq!(after["method"], "session/new", "{after:#}");
    let prompt = &after["params"]["_meta"]["claudeCode"]["options"]["systemPrompt"]["prompt"];
    assert!(
        !prompt[0]
            .as_str()
            .unwrap()
            .contains("Remember the zebra migration."),
        "the shared part holds no notebook"
    );
    let own = own_part(after);
    assert!(own.contains("<notebook>"), "{own}");
    assert!(own.contains("Remember the zebra migration."), "{own}");
}
