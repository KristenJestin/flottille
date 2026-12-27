//! The scenarios of a bot's notebook (`docs/bots.md`, "Its notebook"): its own free-text working
//! state, one text of at most 8,000 characters, written and read with `notebook`, given back in the
//! first prompt after its process starts (never in its system prompt, which stays the same), and
//! read by the user with `bot.notebook` alone. The agents are fake ACP agents
//! (`crates/flottille-fake-agent`), in throwaway repositories and temporary XDG folders.

use crate::common;

use std::time::{Duration, Instant};

use common::User;
use common::mcp::{Mcp, server_of};
use serde_json::{Value, json};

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
fn the_notebook_is_corrected_without_being_written_whole() {
    let user = user();
    let id = bot(&user);
    let mcp = talked_to(&user, &id);
    // Written whole, as before.
    let text = "Waiting for the checks of #12.\nWhy: the export needs it.\nNext: merge it.";
    let written = mcp.call("notebook", json!({"action": "write", "text": text}));
    assert!(!written.error, "{}", written.text);

    let edited = mcp.call(
        "notebook",
        json!({"action": "edit", "edits": [
            {"old": "Waiting for the checks of #12.\n", "new": ""},
            {"old": "Next: merge it.", "new": "Next: the importer."}]}),
    );

    assert!(!edited.error, "{}", edited.text);
    let kept = "Why: the export needs it.\nNext: the importer.";
    let size = format!("{} of 8000 characters", kept.chars().count());
    assert!(edited.text.contains(&size), "{}", edited.text);
    assert_eq!(
        user.call("bot.notebook", json!({"bot": id})).unwrap()["text"],
        kept
    );
}

#[test]
fn an_edit_of_the_notebook_that_does_not_fit_changes_nothing_of_it() {
    let user = user();
    let id = bot(&user);
    let mcp = talked_to(&user, &id);
    let text = "Next: merge #12.\nNext: the export.";
    let written = mcp.call("notebook", json!({"action": "write", "text": text}));
    assert!(!written.error, "{}", written.text);

    let good = json!({"old": "the export", "new": "the importer"});
    for (edits, why) in [
        (
            json!([good, {"old": "no such text", "new": "x"}]),
            "edit 2 appears 0 time(s)",
        ),
        (
            json!([{"old": "Next: ", "new": "x"}]),
            "edit 1 appears 2 time(s)",
        ),
        (json!([{"old": "", "new": "x"}]), "edit 1 is empty"),
        (
            json!([{"old": "#12", "new": "é".repeat(8_000)}]),
            "8000 at most",
        ),
        (json!([]), "1 to 50 edits"),
    ] {
        let refused = mcp.call("notebook", json!({"action": "edit", "edits": edits}));
        assert!(refused.error, "{}", refused.text);
        assert!(refused.text.contains(why), "{why}: {}", refused.text);
    }
    let missing = mcp.call("notebook", json!({"action": "edit", "text": "x"}));
    assert!(missing.error, "{}", missing.text);
    assert_eq!(
        user.call("bot.notebook", json!({"bot": id})).unwrap()["text"],
        text
    );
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

/// The bot `id`, which wrote `text` to its notebook through `mcp`, restarted (its process killed)
/// and sent "again": the sessions it opened, oldest first.
fn restarted_after_writing(user: &User, id: &str, mcp: &Mcp, text: &str) -> Vec<Value> {
    let written = mcp.call("notebook", json!({"action": "write", "text": text}));
    assert!(!written.error, "{}", written.text);
    let pid = user
        .received()
        .iter()
        .rev()
        .find(|record| record["started"] == true)
        .and_then(|record| record["pid"].as_i64())
        .unwrap();

    unsafe { libc::kill(pid as i32, libc::SIGKILL) };
    eventually("the bot offline", || state(user, id) == "offline");
    eventually("the bot back", || state(user, id) == "at_rest");
    user.call("bot.send", json!({"bot": id, "message": "again"}))
        .unwrap();
    eventually("its answer", || said(user, id).contains("Here again."));
    opened(user)
}

#[test]
fn a_bot_whose_notebook_changed_between_two_starts_gets_a_byte_identical_system_prompt() {
    let user = user();
    let id = bot(&user);
    let mcp = talked_to(&user, &id);

    let sessions = restarted_after_writing(&user, &id, &mcp, "Remember the zebra migration.");

    assert_eq!(sessions.len(), 2, "{sessions:#?}");
    let meta = |opened: &Value| opened["params"]["_meta"].to_string();
    assert_eq!(meta(&sessions[0]), meta(&sessions[1]));
    assert!(!meta(&sessions[1]).contains("zebra migration"));
}

#[test]
fn the_bots_first_prompt_after_a_restart_carries_its_current_notebook() {
    let user = user();
    let id = bot(&user);
    let mcp = talked_to(&user, &id);

    restarted_after_writing(&user, &id, &mcp, "Remember the zebra migration.");

    let last = prompts(&user).pop().unwrap();
    assert!(last.contains("<notebook>"), "{last}");
    assert!(last.contains("Remember the zebra migration."), "{last}");
    // The notebook goes before what woke the process.
    assert!(
        last.find("</notebook>") < last.find("[flottille:user]"),
        "{last}"
    );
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
fn after_a_compaction_the_bots_first_prompt_carries_its_notebook_and_its_system_prompt_is_unchanged()
 {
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
    assert_eq!(sessions[1]["method"], "session/new", "{:#}", sessions[1]);
    let meta = |opened: &Value| opened["params"]["_meta"].to_string();
    assert_eq!(meta(&sessions[0]), meta(&sessions[1]));
    let first = prompts(&user)
        .into_iter()
        .find(|prompt| prompt.contains("<checkpoint>"))
        .unwrap();
    assert!(first.contains("<notebook>"), "{first}");
    assert!(first.contains("Remember the zebra migration."), "{first}");
}
