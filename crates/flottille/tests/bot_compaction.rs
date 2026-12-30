//! The scenarios of a bot's compaction (`docs/bots.md`, "Its compaction"): at rest past the
//! threshold of `docs/design.md` §5.8, a memory-first turn of its own that nobody sees, a
//! checkpoint in fixed sections, the user's most recent messages kept word for word, the whole
//! conversation searchable with `history`, and nothing of it in the conversation. The agents are
//! fake ACP agents (`crates/flottille-fake-agent`), in throwaway repositories and temporary XDG
//! folders.

use crate::common;

use std::time::{Duration, Instant};

use common::User;
use common::mcp::{Mcp, server_of};
use serde_json::{Value, json};

/// What the memory-first message starts with: the fake bot answers it with its checkpoint.
pub(crate) const MEMORY_FIRST: &str = "Before Flottille compacts your conversation";

/// The checkpoint the fake bot writes: one section of the six, the others left to Flottille, and
/// one of before #2442, which holds what the bot wrote under it.
pub(crate) const WRITTEN: &str =
    "## Goal\nShip the CSV export.\n\n## Next\nMerge the pull request #12.";

/// The fixed sections of a checkpoint, in order.
const SECTIONS: [&str; 6] = [
    "## Goal",
    "## Done",
    "## Decisions",
    "## Constraints",
    "## Exact names and identifiers",
    "## Not verified",
];

/// A value of the daemon's environment, which every text an agent stores is masked of.
const SECRET: &str = "s3cr3t-history-value-7341";

/// The bot's turns. The new session's first prompt (`<checkpoint>`) comes first, before those its
/// kept messages would match; `FULL` reports a context past 70 % of its window and under 75 %, `BIG` and `HUGE` one under and over one and a half times
/// its ceiling in a large window, `HOLD` does too
/// and waits for the test, `MORE` passes it again in a new session, `READ` reads the README,
/// whose word only its tool result holds, `QUESTION` asks the user and passes the threshold,
/// `WARM` reports a context worth compacting below the threshold (80k, past a third of 140k) and
/// `SMALL` one that is not (30k). Each answers the user with `tell`.
fn script(memory: Value) -> Value {
    // The bot answers the user with `tell` (#2048): no reminder comes after.
    let told = || json!({"mcp": {"tool": "tell", "arguments": {"text": "On it."}}});
    json!({"turns": [
        {"when": "<checkpoint>", "do": [{"say": "Picking up."},
            {"usage": {"used": 25_000, "size": 200_000}}]},
        {"when": MEMORY_FIRST, "do": memory},
        {"when": "hello", "do": [told(), {"say": "Hello from the bot."}]},
        {"when": "READ", "do": [told(), {"mcp": {"tool": "fs_read", "arguments": {"path": "README.md"}}},
            {"say": "Read it."}]},
        {"when": "HOLD", "do": [told(), {"usage": {"used": 190_000, "size": 200_000}},
            {"hold": "release"}, {"say": "Done holding."}]},
        {"when": "QUESTION", "do": [
            {"mcp": {"tool": "ask", "arguments": {"question": "Which column comes first?"}}},
            {"usage": {"used": 145_000, "size": 200_000}}]},
        {"when": "MORE", "do": [told(), {"say": "More work."},
            {"usage": {"used": 180_000, "size": 200_000}}]},
        {"when": "BIG", "do": [told(), {"say": "Wide."},
            {"usage": {"used": 170_000, "size": 1_000_000}}]},
        {"when": "HUGE", "do": [told(), {"say": "Wider."},
            {"usage": {"used": 181_000, "size": 1_000_000}}]},
        {"when": "FULL", "do": [told(), {"say": "A long piece of work."},
            {"usage": {"used": 145_000, "size": 200_000}}]},
        {"when": "WARM", "do": [told(), {"say": "A fair piece of work."},
            {"usage": {"used": 80_000, "size": 200_000}}]},
        {"when": "SMALL", "do": [told(), {"say": "A small piece of work."},
            {"usage": {"used": 30_000, "size": 200_000}}]},
        {"when": "again", "do": [told(), {"say": "Here again."}]},
        // The brief of the session the bot launches for a task.
        {"when": "Fix the login.", "do": [{"say": "On the login."}]},
        // Any other message of the user's.
        {"when": "[flottille:user]", "do": [told(), {"say": "ok"}]}
    ]})
}

/// What the fake bot does in its memory-first turn by default: it updates its notebook, then
/// answers with its checkpoint.
fn remembers() -> Value {
    json!([
        {"mcp": {"tool": "notebook", "arguments": {"action": "write", "text": "Next: merge #12."}}},
        {"say": WRITTEN}
    ])
}

pub(crate) fn user() -> User {
    user_with(remembers(), "")
}

/// A user with a project `app`, a bot's fake agent
/// playing `script(memory)`, and `settings` as `compaction.toml`.
fn user_with(memory: Value, settings: &str) -> User {
    user_with_env(memory, settings, &[])
}

/// `user_with`, its daemon given `env` too.
fn user_with_env(memory: Value, settings: &str, env: &[(&str, &str)]) -> User {
    // A secret of the daemon's environment, which `history` masks.
    let mut user = User::with_fake_agent().with_env("HISTORY_SECRET", SECRET);
    for (name, value) in env {
        user = user.with_env(name, value);
    }
    user.fake_script(script(memory));
    std::fs::create_dir_all(user.path("config/flottille")).unwrap();
    std::fs::write(user.path("config/flottille/compaction.toml"), settings).unwrap();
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

/// The bot Ada, its own folder holding a README with a word nothing else says: its id.
pub(crate) fn bot(user: &User) -> String {
    let id = user
        .call(
            "bot.create",
            json!({"name": "Ada", "look": {"colour": "#3b82f6"}, "role": ""}),
        )
        .unwrap()["bot"]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    std::fs::write(
        user.path(&format!("data/flottille/bots/{id}/README.md")),
        "app: the zebracorn importer\n",
    )
    .unwrap();
    id
}

pub(crate) fn send(user: &User, bot: &str, message: &str) {
    user.call("bot.send", json!({"bot": bot, "message": message}))
        .unwrap();
}

/// Every event of the bot's conversation as `agent.show` gives it, page after page.
fn shown(user: &User, bot: &str) -> Vec<Value> {
    let mut events = Vec::new();
    let mut after = 0;
    loop {
        let page = user
            .call("agent.show", json!({"agent": bot, "after": after}))
            .unwrap();
        let got = page["events"].as_array().unwrap().clone();
        if let Some(last) = got.last() {
            after = last["seq"].as_u64().unwrap();
        }
        events.extend(got);
        if page["more"] != true {
            return events;
        }
    }
}

fn said(user: &User, bot: &str) -> String {
    shown(user, bot)
        .iter()
        .filter(|event| event["name"] == "agent.message")
        .filter_map(|event| event["data"]["text"].as_str())
        .collect()
}

fn turns_ended(user: &User, bot: &str) -> usize {
    shown(user, bot)
        .iter()
        .filter(|event| event["name"] == "agent.turn_ended")
        .count()
}

/// The texts of the prompts the fake agent received, in order.
fn prompts(user: &User) -> Vec<String> {
    user.received_requests("session/prompt")
        .iter()
        .map(|prompt| {
            prompt["params"]["prompt"][0]["text"]
                .as_str()
                .unwrap_or_default()
                .to_owned()
        })
        .collect()
}

fn sessions_opened(user: &User) -> usize {
    user.received_requests("session/new").len()
}

/// When the bot was last compacted, as `bot.show` says it.
fn compacted_at(user: &User, bot: &str) -> Value {
    user.call("bot.show", json!({"bot": bot})).unwrap()["bot"]["compacted_at"].clone()
}

/// The bot `id` once it answered `hello`: its MCP session, the first the fake agent opened.
pub(crate) fn talked_to(user: &User, id: &str) -> Mcp {
    let opened = sessions_opened(user);
    send(user, id, "hello");
    let (url, authorization) = server_of(user, opened);
    eventually("the bot's answer", || {
        said(user, id).contains("Hello from the bot.")
    });
    Mcp::initialize(&url, &authorization)
}

/// The bot compacted: its new session opened and took its first prompt.
pub(crate) fn compacted(user: &User, bot: &str) {
    eventually("the compaction", || !compacted_at(user, bot).is_null());
    eventually("the new session's first turn", || {
        prompts(user).iter().any(|p| p.contains("<checkpoint>"))
    });
}

/// The first prompt of the bot's new session.
fn new_context(user: &User) -> String {
    prompts(user)
        .into_iter()
        .find(|p| p.contains("<checkpoint>"))
        .unwrap()
}

/// #2132: a scan the user gave a bot is shown to it once: its past messages, given again after a
/// compaction, name it and show nothing of it.
#[test]
fn a_scan_is_not_shown_again_to_a_bot_once_compacted() {
    let user = user();
    let mut script = script(remembers());
    script["pdf"] = json!(true);
    user.fake_script(script);
    let id = bot(&user);
    use base64::Engine as _;
    let scan = base64::engine::general_purpose::STANDARD.encode(common::files::scan(2));
    user.call(
        "bot.send",
        json!({"bot": id, "message": "FULL, sum up [File 1: plan.pdf]",
            "files": [{"name": "plan.pdf", "data": scan}]}),
    )
    .unwrap();
    compacted(&user, &id);
    send(&user, &id, "again");
    eventually("the next answer", || {
        said(&user, &id).contains("Here again.")
    });

    let shown: usize = user
        .received_requests("session/prompt")
        .iter()
        .flat_map(|prompt| prompt["params"]["prompt"].as_array().unwrap().clone())
        .filter(|block| block["type"] == "resource")
        .count();
    assert_eq!(shown, 1);
}

#[test]
fn a_bot_past_the_threshold_is_not_compacted_during_a_turn_but_once_at_rest() {
    // Even with the sessions' own handoff, which cuts a turn far past the threshold.
    let user = user_with(remembers(), "summary = \"agent\"");
    let id = bot(&user);
    talked_to(&user, &id);

    send(&user, &id, "HOLD");
    eventually("the turn past the threshold", || {
        shown(&user, &id)
            .iter()
            .any(|e| e["name"] == "agent.usage" && e["data"]["used"].as_u64() == Some(190_000))
    });
    std::thread::sleep(Duration::from_millis(1_500));
    assert!(
        !prompts(&user).iter().any(|p| p.contains(MEMORY_FIRST)),
        "asked to remember during its turn"
    );
    assert!(
        !prompts(&user).iter().any(|p| p.contains("handoff")),
        "asked for a session's handoff"
    );
    assert!(compacted_at(&user, &id).is_null());
    assert_eq!(sessions_opened(&user), 1);

    std::fs::write(user.path("fake").join("release"), "").unwrap();
    eventually("the end of its turn", || {
        said(&user, &id).contains("Done holding.")
    });
    compacted(&user, &id);
    assert_eq!(sessions_opened(&user), 2);
    // Its turn was not cut.
    let cut = shown(&user, &id)
        .iter()
        .any(|e| e["name"] == "agent.turn_ended" && e["data"]["stop_reason"] == "cancelled");
    assert!(!cut);
}

#[test]
fn before_compacting_the_bot_is_sent_its_memory_first_turn_and_the_window_shows_no_message_for_it()
{
    let user = user();
    let id = bot(&user);
    talked_to(&user, &id);
    let watched = user.watch(&[]);

    send(&user, &id, "FULL");
    compacted(&user, &id);

    let all = prompts(&user);
    let memory = all
        .iter()
        .position(|p| p.contains(MEMORY_FIRST))
        .expect("the memory-first turn");
    let first = all.iter().position(|p| p.contains("<checkpoint>")).unwrap();
    assert!(memory < first, "{all:#?}");
    let asked = &all[memory];
    for word in [
        "memory",
        "notebook",
        "bot_task",
        "## Goal",
        "## Not verified",
    ] {
        assert!(asked.contains(word), "{word}: {asked}");
    }
    // Its turn wrote the notebook, and it was the old session's.
    assert_eq!(
        user.call("bot.notebook", json!({"bot": id})).unwrap()["text"],
        "Next: merge #12."
    );

    // Nothing of it is in the conversation, nor in what a window following it was sent.
    let conversation = shown(&user, &id);
    let text = serde_json::to_string(&conversation).unwrap();
    for hidden in [
        MEMORY_FIRST,
        "Ship the CSV export.",
        "Picking up.",
        "<checkpoint>",
        "Next: merge #12.",
    ] {
        assert!(!text.contains(hidden), "{hidden} in {text}");
    }
    assert!(said(&user, &id).contains("A long piece of work."));
    send(&user, &id, "again");
    eventually("its answer after the compaction", || {
        said(&user, &id).contains("Here again.")
    });
    let streamed = watched.until(|event| event.to_string().contains("Here again."));
    let streamed = serde_json::to_string(&streamed).unwrap();
    for hidden in [MEMORY_FIRST, "Ship the CSV export.", "Picking up."] {
        assert!(!streamed.contains(hidden), "{hidden} streamed: {streamed}");
    }
}

#[test]
fn the_checkpoint_holds_every_fixed_section_empty_ones_said_empty() {
    let user = user();
    let id = bot(&user);
    talked_to(&user, &id);

    send(&user, &id, "FULL");
    compacted(&user, &id);

    let first = new_context(&user);
    let start = first.find("<checkpoint>").unwrap();
    let end = first.find("</checkpoint>").unwrap();
    let checkpoint = &first[start..end];
    let mut at = 0;
    for section in SECTIONS {
        let found = checkpoint[at..]
            .find(section)
            .unwrap_or_else(|| panic!("{section} missing or out of order: {checkpoint}"));
        at += found + section.len();
    }
    assert!(
        checkpoint.contains("## Goal\nShip the CSV export."),
        "{checkpoint}"
    );
    assert!(
        checkpoint.contains("## Next\nMerge the pull request #12."),
        "{checkpoint}"
    );
    for empty in ["## Decisions\nNone.", "## Not verified\nNone."] {
        assert!(checkpoint.contains(empty), "{empty}: {checkpoint}");
    }
}

/// What is between `<tag>` and `</tag>` in `text`.
fn block<'a>(text: &'a str, tag: &str) -> &'a str {
    text.split_once(&format!("<{tag}>"))
        .and_then(|(_, rest)| rest.split_once(&format!("</{tag}>")))
        .map(|(block, _)| block)
        .unwrap_or_else(|| panic!("no {tag} in {text}"))
}

/// The memory-first messages the bot was sent, in order.
fn memory_asks(user: &User) -> Vec<String> {
    prompts(user)
        .into_iter()
        .filter(|p| p.contains(MEMORY_FIRST))
        .collect()
}

#[test]
fn the_memory_turn_asks_for_each_fact_once() {
    let user = user();
    let id = bot(&user);
    talked_to(&user, &id);

    send(&user, &id, "FULL");
    compacted(&user, &id);

    let asked = memory_asks(&user).remove(0);
    for section in SECTIONS {
        assert_eq!(asked.matches(section).count(), 1, "{section}: {asked}");
    }
    // The tasks, what waits for the user and what is next are the tasks' and the notebook's.
    // Next is there only for what the notebook refuses.
    for section in ["## Waiting for the user", "## Open tasks"] {
        assert!(!asked.contains(section), "{section}: {asked}");
    }
    assert!(
        asked.contains("if your notebook refuses them, write them under `## Next`"),
        "{asked}"
    );
    assert_eq!(asked.matches("## Next").count(), 1, "{asked}");
    // What binds the work under way stays in the checkpoint, noted or not.
    assert!(
        asked.contains("every one that still binds the work under way, noted in memory or not"),
        "{asked}"
    );
    assert_eq!(asked.matches("your next steps").count(), 1, "{asked}");
    // The notebook is corrected, not written whole.
    assert!(asked.contains("notebook edit"), "{asked}");
}

#[test]
fn a_new_session_starts_with_the_tasks_and_what_waits_for_the_user_though_the_checkpoint_does_not_hold_them()
 {
    let user = user_with(json!([{"say": "## Goal\nShip the CSV export."}]), "");
    let id = bot(&user);
    let mcp = talked_to(&user, &id);
    let task = |arguments: Value| {
        let answer = mcp.call("bot_task", arguments);
        assert!(!answer.error, "{}", answer.text);
        answer
            .text
            .strip_prefix("Task ")
            .and_then(|rest| rest.split_whitespace().next())
            .and_then(|task| task.parse::<u64>().ok())
            .unwrap_or_else(|| panic!("no task in {}", answer.text))
    };
    let open = task(json!({"action": "add", "title": "Add the export"}));
    task(
        json!({"action": "update", "task": open, "state": "waiting_for_you",
        "pull": "https://forge.example/app/pull/12", "ticket": "ABC-12"}),
    );
    let ended = task(json!({"action": "add", "title": "Fix the login"}));
    task(json!({"action": "update", "task": ended, "state": "done",
        "proof": "https://forge.example/app/pull/11"}));

    send(&user, &id, "QUESTION");
    compacted(&user, &id);

    let first = new_context(&user);
    let (state, checkpoint) = (
        block(&first, "flottille_state"),
        block(&first, "checkpoint"),
    );
    for held in [
        "\"Add the export\": waiting_for_you",
        "https://forge.example/app/pull/12",
        "ABC-12",
        "\"Fix the login\": done",
        "https://forge.example/app/pull/11",
        "Which column comes first?",
    ] {
        assert!(state.contains(held), "{held}: {first}");
        assert!(!checkpoint.contains(held), "{held}: {checkpoint}");
    }
}

/// The bot past the threshold after its notebook said `Next: the old step.`, its memory-first turn
/// played by `memory`: the first message of its new session.
fn after_an_old_step(memory: Value) -> String {
    let user = user_with(memory, "");
    let id = bot(&user);
    let mcp = talked_to(&user, &id);
    let written = mcp.call(
        "notebook",
        json!({"action": "write", "text": "Next: the old step."}),
    );
    assert!(!written.error, "{}", written.text);
    send(&user, &id, "FULL");
    compacted(&user, &id);
    new_context(&user)
}

/// The step that corrects `old` in the notebook.
fn corrects(old: &str) -> Value {
    json!({"mcp": {"tool": "notebook", "arguments": {"action": "edit",
        "edits": [{"old": old, "new": "merge #12"}]}}})
}

const NOTEBOOK_WINS: &str = "Your notebook is the more recent";
const CHECKPOINT_WINS: &str = "Your notebook was not changed when you wrote it";

#[test]
fn a_notebook_corrected_in_the_memory_turn_wins_over_the_checkpoint() {
    let first = after_an_old_step(json!([
        corrects("the old step"),
        {"say": "## Goal\nShip the CSV export."}
    ]));
    assert!(first.contains("Next: merge #12."), "{first}");
    assert!(first.contains(NOTEBOOK_WINS), "{first}");
}

#[test]
fn the_next_steps_reach_the_new_session_when_the_notebook_refused_the_edit() {
    let first = after_an_old_step(json!([
        corrects("no such text"),
        {"say": "## Goal\nShip the CSV export.\n\n## Next\nMerge #12."}
    ]));
    assert!(
        block(&first, "checkpoint").contains("## Next\nMerge #12."),
        "{first}"
    );
    assert!(first.contains(CHECKPOINT_WINS), "{first}");
    assert!(
        first.contains("Its section Next holds next steps"),
        "{first}"
    );
}

#[test]
fn a_notebook_the_memory_turn_left_alone_is_said_to_be_the_older() {
    let first = after_an_old_step(json!([{"say": "## Goal\nShip the CSV export."}]));
    assert!(first.contains("Next: the old step."), "{first}");
    assert!(first.contains(CHECKPOINT_WINS), "{first}");
    assert!(
        first.contains("The next steps in your notebook may be old"),
        "{first}"
    );
}

#[test]
fn a_bot_whose_session_is_lost_starts_with_its_tasks() {
    let user = losing(false);
    let id = bot(&user);
    let mcp = talked_to(&user, &id);
    let added = mcp.call(
        "bot_task",
        json!({"action": "add", "title": "Add the export"}),
    );
    assert!(!added.error, "{}", added.text);
    send(&user, &id, "FULL");
    compacted(&user, &id);

    let first = lost(&user, &id);

    let state = block(&first, "flottille_state");
    assert!(state.contains("\"Add the export\": to_do"), "{first}");
}

#[test]
fn a_checkpoint_of_before_keeps_its_next_steps_and_the_bot_is_asked_to_move_them() {
    // The fake bot writes a section a checkpoint no longer has.
    let user = user();
    let id = bot(&user);
    talked_to(&user, &id);
    send(&user, &id, "FULL");
    compacted(&user, &id);
    let first = new_context(&user);
    assert!(
        block(&first, "checkpoint").contains("## Next\nMerge the pull request #12."),
        "{first}"
    );
    assert!(!memory_asks(&user)[0].contains("no longer has"));

    send(&user, &id, "MORE");
    eventually("the second memory-first turn", || {
        memory_asks(&user).len() == 2
    });

    let second = memory_asks(&user).remove(1);
    assert!(second.contains("no longer has: Next."), "{second}");
    assert!(
        block(&second, "previous_checkpoint").contains("Merge the pull request #12."),
        "{second}"
    );
}

#[test]
fn a_second_compaction_gives_the_previous_checkpoint_to_update() {
    let user = user();
    let id = bot(&user);
    talked_to(&user, &id);
    send(&user, &id, "FULL");
    compacted(&user, &id);
    // The new session's context grows past the threshold again.
    send(&user, &id, "MORE");
    eventually("the second memory-first turn", || {
        prompts(&user)
            .iter()
            .filter(|p| p.contains(MEMORY_FIRST))
            .count()
            == 2
    });

    let second = prompts(&user)
        .into_iter()
        .filter(|p| p.contains(MEMORY_FIRST))
        .nth(1)
        .unwrap();
    assert!(second.contains("<previous_checkpoint>"), "{second}");
    assert!(second.contains("Ship the CSV export."), "{second}");
    let first = prompts(&user)
        .into_iter()
        .find(|p| p.contains(MEMORY_FIRST))
        .unwrap();
    assert!(!first.contains("<previous_checkpoint>"), "{first}");
}

#[test]
fn every_message_the_user_wrote_is_in_the_new_context_word_for_word() {
    let user = user();
    let id = bot(&user);
    talked_to(&user, &id);
    let long = format!(
        "Keep the export's columns in this order: {}",
        "date, amount, payee, note; ".repeat(40)
    );
    send(&user, &id, &long);
    eventually("its answer", || turns_ended(&user, &id) == 2);
    send(&user, &id, "again, and never touch the legacy importer");
    eventually("its answer", || turns_ended(&user, &id) == 3);

    send(&user, &id, "FULL now");
    compacted(&user, &id);

    let first = new_context(&user);
    for message in [
        "hello",
        long.as_str(),
        "again, and never touch the legacy importer",
        "FULL now",
    ] {
        assert!(first.contains(message), "{message}: {first}");
    }
    let messages = first.find("<user_messages>").expect("the user's messages");
    let checkpoint = first.find("<checkpoint>").unwrap();
    assert!(checkpoint < messages, "{first}");
}

#[test]
fn a_message_that_quotes_is_in_the_new_context_with_its_passage_where_it_was() {
    let user = user();
    let id = bot(&user);
    talked_to(&user, &id);
    user.call(
        "bot.send",
        json!({"bot": id, "message": "keep [Quote 1] as it is", "quotes": [
            {"text": "the zebracorn columns stay in this order"}
        ]}),
    )
    .unwrap();
    eventually("its answer", || turns_ended(&user, &id) == 2);
    send(&user, &id, "FULL now");
    compacted(&user, &id);

    let first = new_context(&user);
    assert!(
        first.contains("keep\n> the zebracorn columns stay in this order\n\nas it is"),
        "the passage where it was quoted: {first}"
    );
    assert!(!first.contains("[Quote 1]"), "never its marker: {first}");
}

#[test]
fn past_their_budget_the_new_context_keeps_the_most_recent_user_messages_and_history_finds_older() {
    // Nothing of the latest messages is given again: only the user's messages block holds them.
    // The fake bot's window is 200k tokens: a tenth of it, the budget, is 80k characters.
    let user = user_with(remembers(), "kept = 0");
    let id = bot(&user);
    talked_to(&user, &id);
    send(&user, &id, "never ship on a Friday, the quokka rule");
    eventually("its answer", || turns_ended(&user, &id) == 2);
    let long = |n: usize| format!("Notes {n}: {}", "date, amount, payee, note; ".repeat(1_400));
    for n in 1..=3 {
        send(&user, &id, &long(n));
        eventually("its answer", || turns_ended(&user, &id) == 2 + n);
    }

    send(&user, &id, "FULL now");
    compacted(&user, &id);

    let first = new_context(&user);
    let start = first.find("<user_messages>").expect("the user's messages");
    let end = first.find("</user_messages>").unwrap();
    let messages = &first[start..end];
    // The most recent, word for word, within the budget.
    for kept in ["FULL now", long(3).as_str(), long(2).as_str()] {
        assert!(messages.contains(kept), "{kept}: {messages}");
    }
    assert!(messages.len() <= 20_000 * 4, "{}", messages.len());
    // The older ones are left to history, and the new context says so.
    for left in [long(1).as_str(), "the quokka rule", "\nhello\n"] {
        assert!(!first.contains(left), "{left} kept");
    }
    assert!(first.contains("history"), "{first}");
    assert!(first.contains("earlier messages"), "{first}");

    let (url, authorization) = server_of(&user, 1);
    let mcp = Mcp::initialize(&url, &authorization);
    let found = mcp.call(
        "history",
        json!({"action": "search", "words": "quokka rule"}),
    );
    assert!(!found.error, "{}", found.text);
    assert!(
        found
            .text
            .contains("never ship on a Friday, the quokka rule"),
        "{}",
        found.text
    );
}

#[test]
fn after_compaction_history_search_finds_a_word_of_an_early_tool_result() {
    let user = user();
    let id = bot(&user);
    talked_to(&user, &id);
    send(&user, &id, "READ the README");
    eventually("its read", || said(&user, &id).contains("Read it."));
    send(&user, &id, &format!("the key is {SECRET}, zebracorn too"));
    eventually("its answer", || turns_ended(&user, &id) == 3);
    send(&user, &id, "FULL");
    compacted(&user, &id);
    let first = new_context(&user);
    assert!(
        !first.contains("the zebracorn importer"),
        "the tool result is not in the new context: {first}"
    );

    let (url, authorization) = server_of(&user, 1);
    let mcp = Mcp::initialize(&url, &authorization);
    let found = mcp.call(
        "history",
        json!({"action": "search", "words": "ZEBRACORN importer"}),
    );

    assert!(!found.error, "{}", found.text);
    assert!(
        found.text.contains("the zebracorn importer"),
        "{}",
        found.text
    );
    assert!(found.text.contains("<history>"), "{}", found.text);
    // Masked, as every text it gives.
    let secret = mcp.call("history", json!({"action": "search", "words": "key"}));
    assert!(!secret.text.contains(SECRET), "{}", secret.text);
    assert!(secret.text.contains("[masked]"), "{}", secret.text);
    // Bounded in time.
    let before = mcp.call(
        "history",
        json!({"action": "search", "words": "zebracorn", "until": "2000-01-01"}),
    );
    assert!(!before.error, "{}", before.text);
    assert!(
        !before.text.contains("the zebracorn importer"),
        "{}",
        before.text
    );
    let nothing = mcp.call("history", json!({"action": "search", "words": "quokka"}));
    assert!(nothing.text.contains("Nothing"), "{}", nothing.text);
    let wrong = mcp.call(
        "history",
        json!({"action": "search", "words": "zebracorn", "since": "yesterday"}),
    );
    assert!(wrong.error, "{}", wrong.text);
}

#[test]
fn only_a_bot_has_history() {
    let user = user();
    let id = bot(&user);
    let mcp = talked_to(&user, &id);
    assert!(mcp.names().iter().any(|name| name == "history"));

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
        !tools.iter().any(|tool| tool.ends_with("__history")),
        "{tools:?}"
    );
}

#[test]
fn the_conversation_shows_no_line_for_the_compaction_and_bot_show_says_when_it_last_happened() {
    let user = user();
    let id = bot(&user);
    talked_to(&user, &id);
    assert!(compacted_at(&user, &id).is_null());
    let before = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_millis() as u64;

    send(&user, &id, "FULL");
    compacted(&user, &id);

    let at = compacted_at(&user, &id).as_u64().unwrap();
    assert!(at >= before, "{at} < {before}");
    let names: Vec<String> = shown(&user, &id)
        .iter()
        .map(|e| e["name"].as_str().unwrap().to_owned())
        .collect();
    for name in [
        "agent.compacting",
        "agent.compacted",
        "agent.compaction_failed",
    ] {
        assert!(!names.iter().any(|n| n == name), "{name} in {names:?}");
    }
    // One prompt of the user's per turn shown: none of the compaction's.
    let prompted = names.iter().filter(|n| *n == "agent.prompted").count();
    assert_eq!(prompted, 2, "{names:?}");
    // The bot reads at rest once it is done.
    eventually("the bot at rest", || {
        user.call("bot.show", json!({"bot": id})).unwrap()["bot"]["state"] == "at_rest"
    });
}

#[test]
fn a_failed_compaction_changes_nothing_the_bot_goes_on_in_its_context() {
    // Its memory-first turn writes no checkpoint.
    let user = user_with(json!([{"think": "nothing to say"}]), "");
    let id = bot(&user);
    talked_to(&user, &id);

    send(&user, &id, "FULL");
    eventually("the memory-first turn", || {
        prompts(&user).iter().any(|p| p.contains(MEMORY_FIRST))
    });
    std::thread::sleep(Duration::from_millis(1_500));
    send(&user, &id, "again");
    eventually("its answer", || said(&user, &id).contains("Here again."));

    assert_eq!(sessions_opened(&user), 1, "a new session was opened");
    assert!(compacted_at(&user, &id).is_null());
    let last = prompts(&user).pop().unwrap();
    assert!(
        last.contains("again") && !last.contains("<checkpoint>"),
        "{last}"
    );
    let names: Vec<String> = shown(&user, &id)
        .iter()
        .map(|e| e["name"].as_str().unwrap().to_owned())
        .collect();
    assert!(
        !names.iter().any(|n| n.starts_with("agent.compact")),
        "{names:?}"
    );
    // Not asked again at the next end of a turn that did not grow.
    assert_eq!(
        prompts(&user)
            .iter()
            .filter(|p| p.contains(MEMORY_FIRST))
            .count(),
        1
    );
}

#[test]
fn history_never_gives_a_place_secret_cut_by_a_passage_nor_finds_it() {
    let user = user();
    // A secret of the project's own files, which Flottille masks out of what it shows.
    let place = "pl4ce-s3cr3t-zz-91827364";
    let id = bot(&user);
    // A secret of its place, its own folder.
    std::fs::write(
        user.path(&format!("data/flottille/bots/{id}/.env")),
        format!("API_TOKEN={place}\n"),
    )
    .unwrap();
    talked_to(&user, &id);
    // The passage around `zebracorn` ends 290 characters after it, inside the secret.
    let message = format!(
        "{} zebracorn {} {place} {}",
        "a ".repeat(600),
        "b".repeat(280),
        "c ".repeat(600)
    );
    send(&user, &id, &message);
    eventually("its answer", || turns_ended(&user, &id) == 2);

    let (url, authorization) = server_of(&user, 0);
    let mcp = Mcp::initialize(&url, &authorization);
    let found = mcp.call("history", json!({"action": "search", "words": "zebracorn"}));
    assert!(!found.error, "{}", found.text);
    assert!(found.text.contains("zebracorn"), "{}", found.text);
    // Not even the part of it the passage would cut.
    assert!(!found.text.contains("pl4ce"), "{}", found.text);
    assert!(found.text.contains("[masked]"), "{}", found.text);
    let guessed = mcp.call("history", json!({"action": "search", "words": place}));
    assert!(!guessed.text.contains("zebracorn"), "{}", guessed.text);
    assert!(guessed.text.contains("Nothing"), "{}", guessed.text);
}

#[test]
fn the_bots_tree_reads_idle_during_its_memory_first_turn() {
    let user = user_with(json!([{"hold": "release"}, {"say": WRITTEN}]), "");
    let id = bot(&user);
    talked_to(&user, &id);

    send(&user, &id, "FULL");
    eventually("the memory-first turn", || {
        prompts(&user).iter().any(|p| p.contains(MEMORY_FIRST))
    });
    std::thread::sleep(Duration::from_millis(500));

    let tree = user.call("agent.tree", json!({"agent": id})).unwrap();
    let node = tree["agents"]
        .as_array()
        .unwrap()
        .iter()
        .map(|entry| entry["agent"].clone())
        .find(|node| node["id"] == id.as_str())
        .unwrap();
    assert_eq!(node["state"], "idle", "{node:#}");
    assert_eq!(node["compacting"], false, "{node:#}");
    std::fs::write(user.path("fake").join("release"), "").unwrap();
    compacted(&user, &id);
}

/// The questions of the bot that wait for the user, as `agent.tree` gives them.
fn open(user: &User, bot: &str) -> Vec<Value> {
    user.call("agent.tree", json!({"agent": bot})).unwrap()["agents"]
        .as_array()
        .unwrap()
        .iter()
        .find(|entry| entry["agent"]["id"] == bot)
        .map(|entry| entry["questions"].as_array().cloned().unwrap_or_default())
        .unwrap_or_default()
}

/// The bot `id` asked the user past the threshold, and was compacted while the question waits.
fn compacted_while_asking(user: &User, id: &str) {
    talked_to(user, id);
    send(user, id, "QUESTION");
    eventually("its question", || !open(user, id).is_empty());
    compacted(user, id);
}

#[test]
fn a_bot_whose_question_waits_for_the_user_is_compacted_at_rest() {
    let user = user();
    let id = bot(&user);

    // Asked, it rests past the threshold: compacted, with no message of the user's to answer it.
    compacted_while_asking(&user, &id);
}

#[test]
fn after_its_compaction_the_bots_new_session_still_waits_on_its_question() {
    let user = user();
    let id = bot(&user);
    compacted_while_asking(&user, &id);
    // Its new session took its first prompt (`compacted`): let its turn end.
    std::thread::sleep(Duration::from_millis(500));

    let open = open(&user, &id);
    assert_eq!(open.len(), 1, "{open:?}");
    assert_eq!(open[0]["question"], "Which column comes first?", "{open:?}");
    let tree = user.call("agent.tree", json!({"agent": id})).unwrap();
    let node = tree["agents"]
        .as_array()
        .unwrap()
        .iter()
        .map(|entry| entry["agent"].clone())
        .find(|node| node["id"] == id.as_str())
        .unwrap();
    assert_eq!(node["waiting_on_answer"], true, "{node:#}");
    // Its notification still needs the user.
    let listed = user.call("notifications.list", json!({})).unwrap();
    let row = listed["notifications"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["kind"] == "question")
        .cloned()
        .unwrap();
    assert_eq!(row["resolved"], false, "{row}");
}

#[test]
fn the_users_answer_after_its_compaction_reaches_the_bots_new_session() {
    let user = user();
    let id = bot(&user);
    compacted_while_asking(&user, &id);
    let seq = open(&user, &id)[0]["seq"].as_u64().unwrap();

    user.call(
        "agent.answer",
        json!({"agent": id, "question": seq, "answers": [{"text": "The date column."}]}),
    )
    .unwrap();

    eventually("the new session took the answer", || {
        prompts(&user)
            .iter()
            .any(|p| p.contains("The date column."))
    });
    // Taken by the new session, after its first prompt: one opened before the compaction, one
    // after.
    let all = prompts(&user);
    let started = all.iter().position(|p| p.contains("<checkpoint>")).unwrap();
    let answer = all
        .iter()
        .position(|p| p.contains("The date column."))
        .unwrap();
    assert!(started < answer, "{all:#?}");
    assert_eq!(sessions_opened(&user), 2);
    eventually("no longer open", || open(&user, &id).is_empty());
}

#[test]
fn a_bot_is_never_compacted_by_hand() {
    let user = user();
    let id = bot(&user);
    talked_to(&user, &id);

    // Its page has no compaction control, and agent.compact drives sessions, not bots.
    let (_, refused) = user
        .call("agent.compact", json!({"agent": id}))
        .unwrap_err();
    assert!(refused.contains("it is a bot"), "{refused}");
    assert!(user.call("bot.compact", json!({"bot": id})).is_err());
}

/// What the first prompt of a bot's session that replaces a lost one says.
const STARTED_AGAIN: &str = "Flottille started you again in a new session";

/// A user whose bot's sessions cannot be loaded once its process is gone, with a compaction model
/// set when `compactor`, which a bot's lost session never goes through. `BACK`, the message that
/// starts the bot again, comes first: the new session's opening is given in the same prompt.
fn losing(compactor: bool) -> User {
    let mut script = script(remembers());
    script["load_error"] = "the session file is gone".into();
    script["turns"].as_array_mut().unwrap().insert(
        0,
        json!({"when": "BACK", "do": [{"say": "Back with you."}]}),
    );
    let user = User::with_fake_agent().with_env("FLOTTILLE_BOT_BACK_MS", "500");
    user.fake_script(script);
    let user = match compactor {
        true => user.with_compactor(json!([{"say": "A compactor's summary."}]), ""),
        false => user,
    };
    let folder = user.path("work/app");
    user.git_init(&folder);
    std::fs::write(folder.join("README.md"), "app\n").unwrap();
    user.git(&folder, &["add", "."]);
    user.git(&folder, &["commit", "--quiet", "-m", "start"]);
    user.call("project.add", json!({"folder": folder, "name": "app"}))
        .unwrap();
    user
}

fn bot_state(user: &User, bot: &str) -> Value {
    user.call("bot.show", json!({"bot": bot})).unwrap()["bot"]["state"].clone()
}

/// The bot's process is killed and its session file gone: once it is back at rest, `BACK` starts
/// it again, on a new session. The first prompt of that session.
fn lost(user: &User, bot: &str) -> String {
    let pid = user
        .received()
        .iter()
        .rev()
        .find(|record| record["started"] == true)
        .and_then(|record| record["pid"].as_i64())
        .unwrap();
    unsafe { libc::kill(pid as i32, libc::SIGKILL) };
    eventually("the bot offline", || bot_state(user, bot) == "offline");
    eventually("the bot back", || bot_state(user, bot) == "at_rest");
    send(user, bot, "BACK");
    eventually("its answer in its new session", || {
        said(user, bot).contains("Back with you.")
    });
    prompts(user)
        .into_iter()
        .find(|p| p.contains(STARTED_AGAIN))
        .unwrap_or_else(|| panic!("no new session's opening: {:#?}", prompts(user)))
}

/// The bot's conversation as its readers show it: a prompt without the sections a new session is
/// given again (`flottille_core::prompt::without_replay`), which nobody said.
fn read_as_shown(user: &User, bot: &str) -> String {
    let mut events = shown(user, bot);
    for event in events.iter_mut().filter(|e| e["name"] == "agent.prompted") {
        event["data"]["text"] = flottille_core::prompt::without_replay(&event["data"]).into();
    }
    serde_json::to_string(&events).unwrap()
}

/// The part after the cache boundary of the instructions the last session was opened with.
fn last_own_part(user: &User) -> String {
    let opened = user.received_requests("session/new");
    let prompt = &opened.last().unwrap()["params"]["_meta"]["claudeCode"]["options"]["systemPrompt"]
        ["prompt"];
    prompt[2].as_str().unwrap_or_default().to_owned()
}

#[test]
fn a_bot_whose_session_is_lost_restarts_from_its_last_checkpoint_and_its_notebook() {
    let user = losing(true);
    let id = bot(&user);
    talked_to(&user, &id);
    send(&user, &id, "FULL");
    compacted(&user, &id);
    send(&user, &id, "again, and keep the legacy importer");
    eventually("its answer", || said(&user, &id).contains("Here again."));
    let sessions = sessions_opened(&user);

    let first = lost(&user, &id);

    assert_eq!(sessions_opened(&user), sessions + 1);
    assert!(first.contains("its session is gone"), "{first}");
    assert!(first.contains("<checkpoint>"), "{first}");
    assert!(first.contains("## Goal\nShip the CSV export."), "{first}");
    let messages = first.find("<user_messages>").expect("the user's messages");
    assert!(first.find("<checkpoint>").unwrap() < messages, "{first}");
    for message in ["hello", "FULL", "again, and keep the legacy importer"] {
        assert!(first[messages..].contains(message), "{message}: {first}");
    }
    // Its notebook, the one its memory-first turn wrote: in its first prompt, never in its
    // instructions.
    assert!(first.contains("Next: merge #12."), "{first}");
    assert!(
        !last_own_part(&user).contains("Next: merge #12."),
        "{}",
        last_own_part(&user)
    );
    // The compactor of sessions is never asked for a bot.
    assert!(
        user.compactor_received().is_empty(),
        "{:#?}",
        user.compactor_received()
    );
    assert!(!first.contains("A compactor's summary."), "{first}");
}

#[test]
fn a_bot_whose_session_is_lost_shows_nothing_of_it_in_its_conversation() {
    let user = losing(true);
    let id = bot(&user);
    talked_to(&user, &id);
    send(&user, &id, "FULL");
    compacted(&user, &id);
    let at = compacted_at(&user, &id);

    lost(&user, &id);

    let conversation = shown(&user, &id);
    let names: Vec<&str> = conversation
        .iter()
        .map(|e| e["name"].as_str().unwrap())
        .collect();
    assert!(
        !names.iter().any(|n| n.starts_with("agent.compact")),
        "{names:?}"
    );
    let text = read_as_shown(&user, &id);
    // The message that started it again shows, with its answer.
    assert!(text.contains("BACK"), "{text}");
    assert!(text.contains("Back with you."), "{text}");
    for hidden in [
        STARTED_AGAIN,
        "<checkpoint>",
        "<user_messages>",
        "Ship the CSV export.",
        "A compactor's summary.",
    ] {
        assert!(!text.contains(hidden), "{hidden} in {text}");
    }
    // Not a compaction: when it was last compacted is unchanged.
    assert_eq!(compacted_at(&user, &id), at);
    eventually("the bot at rest", || bot_state(&user, &id) == "at_rest");
}

#[test]
fn a_bot_never_compacted_whose_session_is_lost_restarts_with_every_message_the_user_wrote() {
    let user = losing(false);
    let id = bot(&user);
    talked_to(&user, &id);
    send(&user, &id, "again, and keep the legacy importer");
    eventually("its answer", || said(&user, &id).contains("Here again."));

    let first = lost(&user, &id);

    assert!(!first.contains("<checkpoint>"), "{first}");
    assert!(first.contains("no checkpoint yet"), "{first}");
    let messages = first.find("<user_messages>").expect("the user's messages");
    for message in ["hello", "again, and keep the legacy importer"] {
        assert!(first[messages..].contains(message), "{message}: {first}");
    }
    let text = read_as_shown(&user, &id);
    for hidden in [STARTED_AGAIN, "<user_messages>"] {
        assert!(!text.contains(hidden), "{hidden} in {text}");
    }
}

#[test]
fn a_bot_whose_session_is_lost_restarts_with_the_most_recent_user_messages_within_the_budget() {
    // Nothing of the latest messages is given again: only the user's messages block holds them.
    // The window is not known yet: the budget is 20k tokens, 80k characters.
    let user = losing(false);
    std::fs::create_dir_all(user.path("config/flottille")).unwrap();
    std::fs::write(user.path("config/flottille/compaction.toml"), "kept = 0").unwrap();
    let id = bot(&user);
    talked_to(&user, &id);
    send(&user, &id, "never ship on a Friday, the quokka rule");
    eventually("its answer", || turns_ended(&user, &id) == 2);
    let long = |n: usize| format!("Notes {n}: {}", "date, amount, payee, note; ".repeat(1_400));
    for n in 1..=3 {
        send(&user, &id, &long(n));
        eventually("its answer", || turns_ended(&user, &id) == 2 + n);
    }

    let first = lost(&user, &id);

    let start = first.find("<user_messages>").expect("the user's messages");
    let end = first.find("</user_messages>").unwrap();
    let messages = &first[start..end];
    for kept in [long(3).as_str(), long(2).as_str()] {
        assert!(messages.contains(kept), "{kept}: {messages}");
    }
    assert!(messages.len() <= 20_000 * 4, "{}", messages.len());
    for left in [long(1).as_str(), "the quokka rule", "\nhello\n"] {
        assert!(!first.contains(left), "{left} kept");
    }
    assert!(first.contains("earlier messages"), "{first}");
}

// Around its cache's expiry and when the daemon stops (`docs/bots.md`, "Its compaction"): a bot
// whose context is worth it, a third of the size that compacts it, compacts before its cache goes
// cold. The fake bot stands for Claude signed in without an API key: its cache lives an hour. The
// daemon's clock is moved ahead (`test.advance`).

const MINUTE: u64 = 60_000;

/// A user whose daemon's clock the test moves.
fn clocked() -> User {
    user_with_env(remembers(), "", &[("FLOTTILLE_TEST_CLOCK", "1")])
}

fn advance(user: &User, ms: u64) {
    user.call("test.advance", json!({"ms": ms})).unwrap();
}

/// The bot `id` after a turn that reported `turn`'s context, at rest.
fn worked(user: &User, id: &str, turn: &str) {
    talked_to(user, id);
    send(user, id, turn);
    eventually("the turn's end", || turns_ended(user, id) == 2);
}

/// Whether the fake bot was asked for its memory-first turn.
fn asked_to_remember(user: &User) -> bool {
    prompts(user).iter().any(|p| p.contains(MEMORY_FIRST))
}

/// Whether the store holds a compaction of the bot's, read once the daemon stopped.
fn stored_compactions(user: &User, id: &str) -> usize {
    let store =
        flottille_core::store::Store::open_read_only(&user.path("state/flottille/flottille.db"))
            .unwrap();
    store
        .last_agent_events(id, "agent.compacted", 10)
        .unwrap()
        .len()
}

#[test]
fn a_bot_at_rest_compacts_before_its_cache_expires() {
    let user = clocked();
    let id = bot(&user);
    worked(&user, &id, "WARM");

    advance(&user, 50 * MINUTE);
    std::thread::sleep(Duration::from_millis(1_500));
    assert!(
        !asked_to_remember(&user),
        "compacted while its cache was far from cold"
    );
    advance(&user, 5 * MINUTE);
    compacted(&user, &id);
    assert_eq!(sessions_opened(&user), 2);
    // Once: its new session, small, is not compacted again.
    advance(&user, 61 * MINUTE);
    std::thread::sleep(Duration::from_millis(1_500));
    let asked = prompts(&user)
        .iter()
        .filter(|p| p.contains(MEMORY_FIRST))
        .count();
    assert_eq!(asked, 1);
}

#[test]
fn a_process_started_for_a_memory_first_turn_gives_the_bot_its_notebook_in_that_turn() {
    let user = user_with_env(
        remembers(),
        "",
        &[
            ("FLOTTILLE_TEST_CLOCK", "1"),
            ("FLOTTILLE_IDLE_RELEASE_MS", "300"),
        ],
    );
    let id = bot(&user);
    let mcp = talked_to(&user, &id);
    let written = mcp.call(
        "notebook",
        json!({"action": "write", "text": "Waiting for the zebra review."}),
    );
    assert!(!written.error, "{}", written.text);
    send(&user, &id, "WARM");
    eventually("the turn's end", || turns_ended(&user, &id) == 2);
    // Its process released: the memory-first turn starts a new one.
    eventually("its release", || {
        shown(&user, &id)
            .iter()
            .any(|event| event["name"] == "agent.released")
    });

    advance(&user, 55 * MINUTE);
    eventually("its memory-first turn", || asked_to_remember(&user));

    let asked = prompts(&user)
        .into_iter()
        .find(|p| p.contains(MEMORY_FIRST))
        .unwrap();
    assert!(asked.contains("Waiting for the zebra review."), "{asked}");
    assert!(
        asked.find("</notebook>") < asked.find(MEMORY_FIRST),
        "{asked}"
    );
}

#[test]
fn a_bot_with_a_small_context_is_not_compacted_before_its_cache_expires() {
    let user = clocked();
    let id = bot(&user);
    worked(&user, &id, "SMALL");

    advance(&user, 55 * MINUTE);
    std::thread::sleep(Duration::from_millis(1_500));
    assert!(!asked_to_remember(&user));
    assert!(compacted_at(&user, &id).is_null());
    assert_eq!(sessions_opened(&user), 1);
}

#[test]
fn a_daemon_stop_compacts_a_bot_then_exits() {
    let user = user();
    let id = bot(&user);
    worked(&user, &id, "WARM");

    assert!(user.run(&["daemon", "stop"]).status.success());
    assert!(asked_to_remember(&user));
    assert_eq!(stored_compactions(&user, &id), 1);
    assert!(prompts(&user).iter().any(|p| p.contains("<checkpoint>")));
}

#[test]
fn a_bot_with_a_small_context_is_not_compacted_at_a_daemon_stop() {
    let user = user();
    let id = bot(&user);
    worked(&user, &id, "SMALL");

    assert!(user.run(&["daemon", "stop"]).status.success());
    assert!(!asked_to_remember(&user));
    assert_eq!(stored_compactions(&user, &id), 0);
}

#[test]
fn a_compaction_past_the_cap_does_not_hold_the_daemon_stop() {
    // Its memory-first turn never ends: the stop goes on past the cap, shortened here.
    let held = json!([{"hold": "release"}, {"say": WRITTEN}]);
    let user = user_with_env(held, "", &[("FLOTTILLE_STOP_COMPACTION_MS", "2000")]);
    let id = bot(&user);
    worked(&user, &id, "WARM");

    let started = Instant::now();
    assert!(user.run(&["daemon", "stop"]).status.success());
    assert!(asked_to_remember(&user));
    assert!(
        started.elapsed() < Duration::from_secs(20),
        "{:?}",
        started.elapsed()
    );
    assert_eq!(stored_compactions(&user, &id), 0);
    // It starts again in the session it had, nothing lost.
    send(&user, &id, "again");
    eventually("its answer", || said(&user, &id).contains("Here again."));
    assert!(said(&user, &id).contains("A fair piece of work."));
}

/// What the bot's conversation draws: its prompts, what it says and does, its turns' ends and any
/// line of a compaction. What it is delivered and its processes are not drawn.
fn lines(user: &User, bot: &str) -> Vec<Value> {
    const DRAWN: [&str; 8] = [
        "agent.prompted",
        "agent.message",
        "agent.tool_call",
        "agent.tool_result",
        "agent.turn_ended",
        "agent.compacting",
        "agent.compacted",
        "agent.compaction_failed",
    ];
    shown(user, bot)
        .into_iter()
        .filter(|event| DRAWN.iter().any(|name| event["name"] == *name))
        .collect()
}

#[test]
fn neither_compaction_adds_anything_visible_to_the_bots_conversation() {
    let user = clocked();
    let id = bot(&user);
    worked(&user, &id, "WARM");
    let before = lines(&user, &id);

    advance(&user, 55 * MINUTE);
    compacted(&user, &id);
    eventually("the bot at rest", || {
        user.call("bot.show", json!({"bot": id})).unwrap()["bot"]["state"] == "at_rest"
    });
    assert_eq!(lines(&user, &id), before);

    // Worth it again: from its new session's 25k to 80k.
    send(&user, &id, "WARM");
    // Its prompt, its `tell`'s call, its message and its end.
    eventually("the next turn", || {
        let now = lines(&user, &id);
        now.len() > before.len() && now.last().is_some_and(|l| l["name"] == "agent.turn_ended")
    });
    let worked = lines(&user, &id);
    assert!(user.run(&["daemon", "stop"]).status.success());
    assert_eq!(stored_compactions(&user, &id), 2);
    assert_eq!(lines(&user, &id), worked);
    let text = serde_json::to_string(&shown(&user, &id)).unwrap();
    for hidden in [
        MEMORY_FIRST,
        "Ship the CSV export.",
        "Picking up.",
        "<checkpoint>",
    ] {
        assert!(!text.contains(hidden), "{hidden} in {text}");
    }
}

// The daemon's stop around its bots' compaction: everything else stops first, a client that finds
// it meanwhile waits for it, told why, and a signal ends it.

/// What the fake bot does in a memory-first turn that waits for the test (`fake/release`).
fn held() -> Value {
    json!([{"hold": "release"}, {"say": WRITTEN}])
}

fn release(user: &User) {
    std::fs::write(user.path("fake").join("release"), "").unwrap();
}

/// The seq of the first stored event of `name` that `matches`.
fn stored_seq(user: &User, name: &str, matches: impl Fn(&Value) -> bool) -> Option<u64> {
    let store =
        flottille_core::store::Store::open_read_only(&user.path("state/flottille/flottille.db"))
            .unwrap();
    store
        .events_after(0, 100_000)
        .unwrap()
        .into_iter()
        .find(|event| event.name == name && matches(&event.data))
        .map(|event| event.seq)
}

fn alive(pid: &Value) -> bool {
    std::path::Path::new(&format!("/proc/{pid}")).exists()
}

fn signal(pid: &Value) {
    let killed = std::process::Command::new("kill")
        .args(["-TERM", &pid.to_string()])
        .status()
        .unwrap();
    assert!(killed.success());
}

#[test]
fn everything_else_stops_before_the_bots_compact() {
    let user = user();
    let id = bot(&user);
    worked(&user, &id, "WARM");

    assert!(user.run(&["daemon", "stop"]).status.success());
    let stopping = stored_seq(&user, "daemon.stopping", |_| true).expect("said it stops");
    let asked = stored_seq(&user, "delivery.queued", |data| {
        data["kind"] == "remember" && data["agent"] == id.as_str()
    })
    .expect("the memory-first message");
    assert!(stopping < asked, "{stopping} >= {asked}");
    assert_eq!(stored_compactions(&user, &id), 1);
}

#[test]
fn a_stop_during_a_bots_turn_does_not_compact_it_and_ends_at_once() {
    let user = user();
    let id = bot(&user);
    worked(&user, &id, "WARM");
    send(&user, &id, "HOLD");
    eventually("its turn under way", || {
        prompts(&user).iter().any(|p| p.contains("HOLD"))
    });

    let started = Instant::now();
    let stopped = user.run(&["daemon", "stop"]);
    assert!(stopped.status.success(), "{stopped:?}");
    assert!(
        started.elapsed() < Duration::from_secs(20),
        "{:?}",
        started.elapsed()
    );
    assert!(!asked_to_remember(&user));
    assert_eq!(stored_compactions(&user, &id), 0);
}

#[test]
fn a_restart_to_update_compacts_the_bots_and_a_command_meanwhile_waits_for_the_new_daemon() {
    let user = user_with_env(held(), "", &[("FLOTTILLE_TEST_CLOCK", "1")]);
    let id = bot(&user);
    worked(&user, &id, "WARM");
    user.call("test.restart", json!({})).unwrap();
    eventually("the memory-first turn", || asked_to_remember(&user));
    // The daemon finishes: a command waits for it, says why, and reaches the new one.
    let waiting = std::thread::scope(|scope| {
        let command = scope.spawn(|| user.run(&["status", "--json"]));
        std::thread::sleep(Duration::from_millis(1_500));
        release(&user);
        command.join().unwrap()
    });
    assert!(waiting.status.success(), "{waiting:?}");
    let told = String::from_utf8_lossy(&waiting.stderr);
    assert!(
        told.contains("Flottille is finishing, starting in a moment"),
        "{told}"
    );
    // A daemon of the same binary runs again: the restarted one, or the command's when it took
    // the lock first.
    assert_ne!(user.status()["pid"], Value::Null);
    assert_eq!(stored_compactions(&user, &id), 1);
    send(&user, &id, "again");
    eventually("its answer", || said(&user, &id).contains("Here again."));
}

#[test]
fn a_sigterm_with_a_hung_compaction_exits_within_the_cap() {
    let user = user_with_env(held(), "", &[("FLOTTILLE_STOP_COMPACTION_MS", "3000")]);
    let id = bot(&user);
    worked(&user, &id, "WARM");
    let pid = user.status()["pid"].clone();

    let started = Instant::now();
    signal(&pid);
    eventually("the memory-first turn", || asked_to_remember(&user));
    let deadline = Instant::now() + Duration::from_secs(20);
    while alive(&pid) {
        assert!(Instant::now() < deadline, "the daemon did not exit");
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(
        started.elapsed() >= Duration::from_secs(3),
        "{:?}",
        started.elapsed()
    );
    assert_eq!(stored_compactions(&user, &id), 0);
    // Cut mid-way, said quietly: its next start resumes the session it had.
    assert!(
        stored_seq(&user, "agent.compaction_failed", |data| data["quiet"]
            == true)
        .is_some()
    );
    send(&user, &id, "again");
    eventually("its answer", || said(&user, &id).contains("Here again."));
    assert!(said(&user, &id).contains("A fair piece of work."));
    assert!(!said(&user, &id).contains("Ship the CSV export."));
}

#[test]
fn a_second_signal_during_the_bots_compaction_ends_the_stop_at_once() {
    let user = user_with(held(), "");
    let id = bot(&user);
    worked(&user, &id, "WARM");
    let pid = user.status()["pid"].clone();

    signal(&pid);
    eventually("the memory-first turn", || asked_to_remember(&user));
    let again = Instant::now();
    signal(&pid);
    while alive(&pid) {
        // Far from the cap of 90 s.
        assert!(
            again.elapsed() < Duration::from_secs(20),
            "the daemon did not exit"
        );
        std::thread::sleep(Duration::from_millis(50));
    }
    assert_eq!(stored_compactions(&user, &id), 0);
}

/// What the daemon's log holds.
fn log_of(user: &User) -> String {
    std::fs::read_to_string(user.path("state/flottille/daemon.log")).unwrap_or_default()
}

/// The line the daemon's named locks write when a thread takes a lock it holds (#2102).
const WAITS_FOR_ITSELF: &str = "it waits for itself";

#[test]
fn a_bot_due_for_compaction_with_a_session_on_a_task_goes_into_remember_without_waiting_for_itself()
{
    let user = user();
    // In Full, so that its launch is not held for the user.
    let id = user
        .call(
            "bot.create",
            json!({"name": "Ada", "look": {"colour": "#3b82f6"}, "role": "", "mode": "full"}),
        )
        .unwrap()["bot"]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let mcp = talked_to(&user, &id);
    // An open task with a session of its own: the memory-first message says where it stands,
    // which reads whether that session compacts.
    let added = mcp.call(
        "bot_task",
        json!({"action": "add", "title": "Fix the login"}),
    );
    assert!(!added.error, "{}", added.text);
    let task: u64 = added
        .text
        .strip_prefix("Task ")
        .and_then(|rest| rest.split_whitespace().next())
        .and_then(|task| task.parse().ok())
        .unwrap_or_else(|| panic!("no task in {}", added.text));
    let launched = mcp.call(
        "agent_launch",
        json!({"kind": "led", "title": "Login fix", "brief": "Fix the login.", "task": task}),
    );
    assert!(!launched.error, "{}", launched.text);
    eventually("the session attached to its task", || {
        user.call("bot.tasks", json!({"bot": id})).unwrap()["open"][0]["sessions"]
            .as_array()
            .is_some_and(|sessions| !sessions.is_empty())
    });

    send(&user, &id, "FULL");
    eventually(
        "the memory-first turn, or the daemon waiting for itself",
        || {
            log_of(&user).contains(WAITS_FOR_ITSELF)
                || prompts(&user).iter().any(|p| p.contains(MEMORY_FIRST))
        },
    );
    let log = log_of(&user);
    assert!(!log.contains(WAITS_FOR_ITSELF), "{log}");
    compacted(&user, &id);
    let asked = prompts(&user)
        .into_iter()
        .find(|p| p.contains(MEMORY_FIRST))
        .unwrap();
    assert!(asked.contains("session"), "{asked}");
    assert!(asked.contains("Login fix"), "{asked}");
    assert!(!log_of(&user).contains(WAITS_FOR_ITSELF));
}

#[test]
fn the_memory_first_turn_lists_the_agents_that_wait_for_the_bot() {
    let user = user();
    let mut script = script(remembers());
    script["turns"].as_array_mut().unwrap().insert(
        0,
        json!({"when": "Read the export code.", "times": 1, "do": [
            {"mcp": {"tool": "ask", "arguments": {"question": "Which export?"}}},
            {"say": "Waiting."}]}),
    );
    user.fake_script(script);
    let id = bot(&user);
    let mcp = talked_to(&user, &id);
    let launched = mcp.call(
        "agent_launch",
        json!({"kind": "child", "title": "Find the CSV writer", "brief": "Read the export code."}),
    );
    assert!(!launched.error, "{}", launched.text);
    eventually("the bot asked", || {
        prompts(&user).iter().any(|p| p.contains("Which export?"))
    });

    send(&user, &id, "FULL");
    compacted(&user, &id);

    let asked = prompts(&user)
        .into_iter()
        .find(|p| p.contains(MEMORY_FIRST))
        .unwrap();
    assert!(asked.contains("Find the CSV writer"), "{asked}");
    assert!(asked.contains("waiting for its parent's answer"), "{asked}");
}

// The user comes first (#2436): the memory-first turn waits until they are quiet, and what they
// write during it cuts it, unless the bot's context nearly fills its window.

/// A user whose bot waits for the user to be quiet for three minutes before it compacts, by the
/// clock the test moves, and whose memory-first turn files its notebook, then waits for the test.
fn patient() -> User {
    let files = json!([
        {"mcp": {"tool": "notebook", "arguments": {"action": "write", "text": "Next: merge #12."}}},
        {"hold": "release"},
        {"say": WRITTEN}
    ]);
    patient_with(files)
}

fn patient_with(memory: Value) -> User {
    user_with_env(
        memory,
        "",
        &[
            ("FLOTTILLE_TEST_CLOCK", "1"),
            ("FLOTTILLE_BOT_QUIET_MS", "180000"),
            // Its daemon stopped as the test ends, a turn that waits for the test is cut at once.
            ("FLOTTILLE_STOP_COMPACTION_MS", "500"),
        ],
    )
}

/// How many times the bot was asked for its memory-first turn.
fn times_asked(user: &User) -> usize {
    prompts(user)
        .iter()
        .filter(|p| p.contains(MEMORY_FIRST))
        .count()
}

/// What `agent.tree` says of the bot tidying its memory.
fn tidying(user: &User, bot: &str) -> Value {
    user.call("agent.tree", json!({"agent": bot})).unwrap()["agents"]
        .as_array()
        .unwrap()
        .iter()
        .find(|entry| entry["agent"]["id"] == bot)
        .unwrap()["agent"]["tidying"]
        .clone()
}

/// The bot at rest past its ceiling after `turn`, in its memory-first turn, its notebook filed.
fn filing(user: &User, id: &str, turn: &str) {
    worked(user, id, turn);
    advance(user, 4 * MINUTE);
    eventually("its memory-first turn", || asked_to_remember(user));
    eventually("its notebook filed", || {
        user.call("bot.notebook", json!({"bot": id})).unwrap()["text"] == "Next: merge #12."
    });
}

#[test]
fn a_message_during_the_memory_turn_of_a_bot_is_taken_at_once() {
    let user = patient();
    let id = bot(&user);
    let watch = user.watch(&[]);
    filing(&user, &id, "FULL");
    assert_eq!(tidying(&user, &id), json!({"holds": false}));

    // Its memory-first turn would last until the test lets it end.
    let sent = user
        .call("bot.send", json!({"bot": id, "message": "again"}))
        .unwrap();
    assert!(sent["waits_for"].is_null(), "{sent}");
    eventually("its answer", || said(&user, &id).contains("Here again."));

    assert_eq!(user.received_requests("session/cancel").len(), 1);
    assert_eq!(sessions_opened(&user), 1, "in the conversation it has");
    let last = prompts(&user).pop().unwrap();
    assert!(
        last.contains("again") && !last.contains(MEMORY_FIRST) && !last.contains("<checkpoint>"),
        "{last}"
    );
    assert_eq!(tidying(&user, &id), Value::Null);
    assert!(compacted_at(&user, &id).is_null());
    // What it filed is kept, and nothing of the turn shows.
    assert_eq!(
        user.call("bot.notebook", json!({"bot": id})).unwrap()["text"],
        "Next: merge #12."
    );
    let text = serde_json::to_string(&shown(&user, &id)).unwrap();
    for hidden in [MEMORY_FIRST, "Next: merge #12.", "agent.compaction"] {
        assert!(!text.contains(hidden), "{hidden} in {text}");
    }
    // Its clients were told when it began and when it was over.
    let said = watch.until(|e| e["name"] == "bot.tidying" && e["data"]["tidying"] == false);
    let began = said.iter().find(|e| e["name"] == "bot.tidying").unwrap();
    assert_eq!(
        began["data"],
        json!({"bot": id, "agent": id, "tidying": true, "holds": false})
    );
}

#[test]
fn an_answer_during_the_memory_turn_is_taken_at_once() {
    let user = patient();
    let id = bot(&user);
    talked_to(&user, &id);
    send(&user, &id, "QUESTION");
    eventually("its question", || !open(&user, &id).is_empty());
    eventually("the turn's end", || turns_ended(&user, &id) == 2);
    advance(&user, 4 * MINUTE);
    eventually("its memory-first turn", || asked_to_remember(&user));
    let seq = open(&user, &id)[0]["seq"].as_u64().unwrap();

    user.call(
        "agent.answer",
        json!({"agent": id, "question": seq, "answers": [{"text": "The date column."}]}),
    )
    .unwrap();

    eventually("the answer read", || {
        prompts(&user)
            .iter()
            .any(|p| p.contains("The date column."))
    });
    assert_eq!(sessions_opened(&user), 1);
    assert!(compacted_at(&user, &id).is_null());
}

#[test]
fn a_memory_turn_that_was_cut_starts_again_at_rest_and_files_nothing_twice() {
    let user = patient();
    let mut script = script(json!([
        {"mcp": {"tool": "notebook", "arguments": {"action": "write", "text": "Next: merge #12."}}},
        {"hold": "release"}
    ]));
    // Told what it filed, it only writes its checkpoint.
    script["turns"].as_array_mut().unwrap().insert(
        1,
        json!({"when": "You began this already", "do": [{"say": WRITTEN}]}),
    );
    user.fake_script(script);
    let id = bot(&user);
    filing(&user, &id, "FULL");
    send(&user, &id, "again");
    eventually("its answer", || said(&user, &id).contains("Here again."));
    eventually("the turn's end", || turns_ended(&user, &id) == 3);

    // Not while the user may write again, then once they are quiet, twice as long as before,
    // though its context did not grow.
    advance(&user, 4 * MINUTE);
    std::thread::sleep(Duration::from_millis(500));
    assert_eq!(times_asked(&user), 1);
    advance(&user, 3 * MINUTE);
    compacted(&user, &id);

    assert_eq!(times_asked(&user), 2);
    let second = prompts(&user)
        .into_iter()
        .rfind(|p| p.contains(MEMORY_FIRST))
        .unwrap();
    let filed = second
        .split_once("<filed>")
        .and_then(|(_, rest)| rest.split_once("</filed>"))
        .map(|(filed, _)| filed)
        .unwrap_or_else(|| panic!("{second}"));
    assert!(
        filed.contains("notebook") && filed.contains("Next: merge #12."),
        "{filed}"
    );
    assert_eq!(sessions_opened(&user), 2);
}

#[test]
fn a_bot_cut_again_and_again_waits_longer_each_time_up_to_twelve_minutes() {
    let user = patient();
    let id = bot(&user);
    filing(&user, &id, "FULL");
    // The quiet minutes that do not start its next memory-first turn, then the ones that do.
    for (cut, still_waits) in [(1, 5), (2, 11), (3, 11)] {
        send(&user, &id, "again");
        eventually("the turn's end", || turns_ended(&user, &id) == 2 + cut);
        advance(&user, still_waits * MINUTE);
        std::thread::sleep(Duration::from_millis(500));
        assert_eq!(times_asked(&user), cut, "after {cut} cuts");
        advance(&user, 2 * MINUTE);
        eventually("its next memory-first turn", || {
            times_asked(&user) == cut + 1
        });
    }
}

#[test]
fn a_cut_memory_turn_keeps_the_prefix_the_prompt_cache_holds() {
    let user = patient();
    let id = bot(&user);
    filing(&user, &id, "FULL");
    send(&user, &id, "again");
    eventually("the turn's end", || turns_ended(&user, &id) == 3);

    // The cached prefix is the tools, the instructions, then the conversation: from the
    // memory-first prompt on, its one process was sent a cancel and the next prompt of the same
    // session, and nothing that opens one, sets it or lists its tools again.
    let received = user.received();
    let methods = |from: usize| -> Vec<(String, Value)> {
        received[from..]
            .iter()
            .filter_map(|entry| {
                let message = &entry["received"];
                Some((
                    message["method"].as_str()?.to_owned(),
                    message["params"]["sessionId"].clone(),
                ))
            })
            .collect()
    };
    let asked = received
        .iter()
        .position(|entry| entry["received"].to_string().contains(MEMORY_FIRST))
        .unwrap();
    let after = methods(asked);
    let session = after[0].1.clone();
    assert_eq!(
        after,
        ["session/prompt", "session/cancel", "session/prompt"]
            .map(|method| (method.to_owned(), session.clone()))
    );
    let opened: Vec<String> = methods(0)
        .into_iter()
        .map(|(method, _)| method)
        .filter(|method| ["session/new", "session/load", "session/resume"].contains(&&**method))
        .collect();
    assert_eq!(opened, ["session/new"]);
}

#[test]
fn the_memory_turn_waits_until_the_user_has_been_quiet() {
    let user = patient_with(remembers());
    let id = bot(&user);
    worked(&user, &id, "FULL");
    std::thread::sleep(Duration::from_millis(500));
    assert!(!asked_to_remember(&user), "as its answer ended");
    advance(&user, 2 * MINUTE);
    send(&user, &id, "again");
    eventually("the turn's end", || turns_ended(&user, &id) == 3);
    // Two minutes after they wrote again, four after its long turn.
    advance(&user, 2 * MINUTE);
    std::thread::sleep(Duration::from_millis(500));
    assert!(!asked_to_remember(&user), "the user had just written");

    advance(&user, 2 * MINUTE);
    compacted(&user, &id);
}

#[test]
fn a_bot_near_its_window_compacts_and_the_message_says_what_it_waits_for() {
    let user = patient();
    let id = bot(&user);
    talked_to(&user, &id);
    // 180,000 tokens of 200,000, past 75 %: at once, with no quiet time.
    send(&user, &id, "MORE");
    eventually("its memory-first turn", || asked_to_remember(&user));
    assert_eq!(tidying(&user, &id), json!({"holds": true}));

    let sent = user
        .call("bot.send", json!({"bot": id, "message": "again"}))
        .unwrap();
    assert_eq!(sent["waits_for"], "memory", "{sent}");
    let sent = user.run(&["bot", "send", &id, "and the tests"]);
    let said = String::from_utf8_lossy(&sent.stdout).into_owned();
    assert!(
        said.contains("Tidying its memory, reads this right after"),
        "{said}"
    );
    std::thread::sleep(Duration::from_millis(1_000));
    assert!(user.received_requests("session/cancel").is_empty());
    assert!(!prompts(&user).iter().any(|p| p.contains("and the tests")));

    release(&user);
    compacted(&user, &id);
    eventually("both read", || {
        prompts(&user)
            .iter()
            .any(|p| p.contains("again") && p.contains("and the tests"))
    });
    eventually("its memory tidied", || tidying(&user, &id).is_null());
}

#[test]
fn a_bot_written_to_without_pause_compacts_before_its_window_is_full() {
    let user = patient_with(remembers());
    let id = bot(&user);
    talked_to(&user, &id);
    // 145,000 tokens of 200,000, and the user goes on: it waits.
    for turn in ["FULL", "again"] {
        send(&user, &id, turn);
    }
    eventually("its answer", || said(&user, &id).contains("Here again."));
    assert!(!asked_to_remember(&user));

    // 190,000: the user's next message, which cuts its turn, finds it nearly full.
    send(&user, &id, "HOLD");
    eventually("its long turn", || {
        shown(&user, &id)
            .iter()
            .any(|e| e["name"] == "agent.usage" && e["data"]["used"].as_u64() == Some(190_000))
    });
    send(&user, &id, "and the tests");
    compacted(&user, &id);
    assert_eq!(times_asked(&user), 1);
    assert_eq!(sessions_opened(&user), 2);
    eventually("the message read", || {
        prompts(&user).iter().any(|p| p.contains("and the tests"))
    });
}

#[test]
fn a_message_as_the_process_of_a_memory_turn_starts_is_read_alone_with_the_notebook() {
    let user = user_with_env(
        json!([{"hold": "release"}, {"say": WRITTEN}]),
        "",
        &[
            ("FLOTTILLE_TEST_CLOCK", "1"),
            ("FLOTTILLE_BOT_QUIET_MS", "180000"),
            ("FLOTTILLE_STOP_COMPACTION_MS", "500"),
            ("FLOTTILLE_IDLE_RELEASE_MS", "300"),
        ],
    );
    let id = bot(&user);
    let mcp = talked_to(&user, &id);
    let written = mcp.call(
        "notebook",
        json!({"action": "write", "text": "Waiting for the zebra review."}),
    );
    assert!(!written.error, "{}", written.text);
    send(&user, &id, "FULL");
    eventually("the turn's end", || turns_ended(&user, &id) == 2);
    eventually("its release", || {
        shown(&user, &id)
            .iter()
            .any(|event| event["name"] == "agent.released")
    });

    // Written as its process starts for its memory-first turn: before that turn or during it, the
    // bot answers without waiting for its end.
    advance(&user, 4 * MINUTE);
    send(&user, &id, "again");
    eventually("its answer", || said(&user, &id).contains("Here again."));
    let read = prompts(&user)
        .into_iter()
        .rfind(|p| p.contains("again"))
        .unwrap();
    assert!(!read.contains(MEMORY_FIRST), "{read}");
    assert!(
        prompts(&user)
            .iter()
            .any(|p| p.contains("Waiting for the zebra review.")),
        "the notebook was lost"
    );
    assert_eq!(sessions_opened(&user), 1);
}

#[test]
fn a_message_cuts_a_bot_s_memory_turn_while_its_folder_is_silent() {
    let user = User::with_fake_agent();
    let bots = user.path("data/flottille/bots");
    let user = user
        .with_env("FLOTTILLE_TEST_HUNG_FOLDER", bots.to_str().unwrap())
        .with_env("FLOTTILLE_TEST_PINS_MS", "20000")
        .with_env("FLOTTILLE_TEST_CLOCK", "1")
        .with_env("FLOTTILLE_BOT_QUIET_MS", "180000")
        .with_env("FLOTTILLE_STOP_COMPACTION_MS", "500")
        .with_env("FLOTTILLE_IDLE_RELEASE_MS", "300");
    user.fake_script(script(json!([{"hold": "release"}, {"say": WRITTEN}])));
    let id = bot(&user);
    worked(&user, &id, "FULL");
    eventually("its release", || {
        shown(&user, &id)
            .iter()
            .any(|event| event["name"] == "agent.released")
    });
    // Its folder never answers: a FIFO no one writes.
    let hangs = bots.join(".hangs");
    let made = std::process::Command::new("mkfifo").arg(&hangs).status();
    assert!(made.unwrap().success());
    advance(&user, 4 * MINUTE);
    eventually("its memory-first turn", || {
        tidying(&user, &id) == json!({"holds": false})
    });
    // Its process waits for the folder.
    std::thread::sleep(Duration::from_millis(500));

    send(&user, &id, "again");

    assert_eq!(tidying(&user, &id), Value::Null, "cut at once");
    assert!(!prompts(&user).iter().any(|p| p.contains("again")));
    let mut open = std::fs::OpenOptions::new();
    drop(open.read(true).write(true).open(&hangs).unwrap());
    std::fs::remove_file(&hangs).unwrap();
    eventually("its answer", || said(&user, &id).contains("Here again."));
    assert!(!asked_to_remember(&user), "it was asked all the same");
    assert!(compacted_at(&user, &id).is_null());
    assert_eq!(sessions_opened(&user), 1, "in the conversation it has");
}

#[test]
fn a_bot_on_a_large_window_compacts_at_one_and_a_half_times_its_ceiling() {
    let user = patient_with(remembers());
    let id = bot(&user);
    // 170,000 tokens of a million, its ceiling 120,000: past it, it waits for the user.
    worked(&user, &id, "BIG");
    std::thread::sleep(Duration::from_millis(500));
    assert!(!asked_to_remember(&user));

    send(&user, &id, "HUGE");
    compacted(&user, &id);
}

#[test]
fn a_memory_turn_that_failed_past_the_most_is_tried_again_at_the_next_turn_s_end() {
    // It files its notebook, then writes no checkpoint.
    let user = patient_with(json!([
        {"mcp": {"tool": "notebook", "arguments": {"action": "write", "text": "Next: merge #12."}}}
    ]));
    let id = bot(&user);
    talked_to(&user, &id);
    send(&user, &id, "MORE");
    eventually("its memory-first turn", || times_asked(&user) == 1);
    eventually("it failed", || {
        tidying(&user, &id).is_null() && turns_ended(&user, &id) == 2
    });

    // Its context did not grow.
    send(&user, &id, "again");
    eventually("it is tried again", || times_asked(&user) == 2);
    let second = prompts(&user)
        .into_iter()
        .rfind(|p| p.contains(MEMORY_FIRST))
        .unwrap();
    assert!(
        second.contains("<filed>") && second.contains("Next: merge #12."),
        "{second}"
    );
}

#[test]
fn what_a_memory_turn_the_daemon_s_stop_cut_filed_is_listed_to_the_next() {
    let user = patient();
    let id = bot(&user);
    filing(&user, &id, "FULL");
    // The stop waits for it, then cuts it past its cap.
    assert!(user.run(&["daemon", "stop"]).status.success());

    send(&user, &id, "MORE");
    eventually("its next memory-first turn", || times_asked(&user) == 2);
    let second = prompts(&user)
        .into_iter()
        .rfind(|p| p.contains(MEMORY_FIRST))
        .unwrap();
    assert!(
        second.contains("<filed>") && second.contains("Next: merge #12."),
        "{second}"
    );
}

#[test]
fn two_messages_in_a_row_during_the_memory_turn_are_both_answered() {
    let user = patient();
    let mut script = script(json!([{"hold": "release"}, {"say": WRITTEN}]));
    // Slow enough that a cancel left over would find its turn running.
    script["turns"].as_array_mut().unwrap().insert(
        0,
        json!({"when": "the second", "do": [{"wait": 700}, {"say": "Both answered."}]}),
    );
    user.fake_script(script);
    let id = bot(&user);
    worked(&user, &id, "FULL");
    advance(&user, 4 * MINUTE);
    eventually("its memory-first turn", || asked_to_remember(&user));

    send(&user, &id, "the first");
    send(&user, &id, "the second");

    eventually("its answer", || said(&user, &id).contains("Both answered."));
    let all = prompts(&user);
    for message in ["the first", "the second"] {
        assert!(all.iter().any(|p| p.contains(message)), "{all:#?}");
    }
    eventually("the turn's end", || {
        shown(&user, &id)
            .iter()
            .rfind(|e| e["name"] == "agent.turn_ended")
            .is_some_and(|e| e["data"]["stop_reason"] == "end_turn")
    });
}
