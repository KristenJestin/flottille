//! A bot compacts at a ceiling of its own (#2078, `docs/bots.md`, "Its compaction"): in tokens,
//! whatever its window, 120,000 until the user says another, a setting of the bot. A session's
//! own threshold is left as it is. The agents are fake ACP agents
//! (`crates/flottille-fake-agent`), in throwaway repositories and temporary XDG folders.

use crate::common;

use std::time::{Duration, Instant};

use common::User;
use serde_json::{Value, json};

/// What the memory-first message starts with: the fake bot answers it with its checkpoint.
const MEMORY_FIRST: &str = "Before Flottille compacts your conversation";

/// A window of a million tokens: 70 % of it is 700,000.
const WINDOW: u64 = 1_000_000;

/// The agents' turns: `BIG` reports 150,000 tokens of the window, past the bot's ceiling and far
/// under 70 %; `UNDER` 100,000, under it. A bot answers the user with `tell`.
fn script() -> Value {
    let told = || json!({"mcp": {"tool": "tell", "arguments": {"text": "On it."}}});
    json!({"turns": [
        {"when": "<checkpoint>", "do": [{"say": "Picking up."},
            {"usage": {"used": 25_000, "size": WINDOW}}]},
        {"when": MEMORY_FIRST, "do": [{"say": "## Goal\nShip the CSV export."}]},
        {"when": "flottille:handoff", "do": [{"say": "## Task\nThe export."}]},
        {"when": "BIG", "do": [told(), {"say": "A long piece of work."},
            {"usage": {"used": 150_000, "size": WINDOW}}]},
        {"when": "UNDER", "do": [told(), {"say": "A fair piece of work."},
            {"usage": {"used": 100_000, "size": WINDOW}}]},
        {"when": "[flottille:user]", "do": [told(), {"say": "ok"}]}
    ]})
}

/// A user with a project `app` whose agents play `script()`, and whose sessions write their own
/// handoff (`summary = "agent"`): a session needs no compactor to compact.
fn user() -> User {
    let user = User::with_fake_agent();
    user.fake_script(script());
    std::fs::create_dir_all(user.path("config/flottille")).unwrap();
    std::fs::write(
        user.path("config/flottille/compaction.toml"),
        "summary = \"agent\"\n",
    )
    .unwrap();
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

/// The bot Ada: its id.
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

fn events(user: &User, agent: &str, name: &str) -> Vec<Value> {
    let mut found = Vec::new();
    let mut after = 0;
    loop {
        let page = user
            .call("agent.show", json!({"agent": agent, "after": after}))
            .unwrap();
        let got = page["events"].as_array().unwrap().clone();
        if let Some(last) = got.last() {
            after = last["seq"].as_u64().unwrap();
        }
        found.extend(got.into_iter().filter(|e| e["name"] == name));
        if page["more"] != true {
            return found;
        }
    }
}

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

fn asked_to_remember(user: &User) -> bool {
    prompts(user).iter().any(|p| p.contains(MEMORY_FIRST))
}

/// The bot `id` after a turn of `message`, at rest.
fn worked(user: &User, id: &str, message: &str) {
    user.call("bot.send", json!({"bot": id, "message": message}))
        .unwrap();
    eventually("the turn's end", || {
        !events(user, id, "agent.turn_ended").is_empty()
    });
}

/// When the bot was last compacted, as `bot.show` says it: its compaction is quiet.
fn compacted_at(user: &User, id: &str) -> Value {
    user.call("bot.show", json!({"bot": id})).unwrap()["bot"]["compacted_at"].clone()
}

fn ceiling(user: &User, id: &str) -> Value {
    user.call("bot.show", json!({"bot": id})).unwrap()["bot"]["ceiling"].clone()
}

#[test]
fn a_bot_past_its_ceiling_at_rest_compacts_far_under_70_percent_of_its_window() {
    let user = user();
    let id = bot(&user);
    worked(&user, &id, "BIG");
    // 150,000 of a million: 15 % of its window, past its ceiling of 120,000.
    eventually("the compaction", || !compacted_at(&user, &id).is_null());
    assert!(asked_to_remember(&user));
}

#[test]
fn a_bot_under_its_ceiling_is_not_compacted() {
    let user = user();
    let id = bot(&user);
    worked(&user, &id, "UNDER");
    std::thread::sleep(Duration::from_millis(1_500));
    assert!(!asked_to_remember(&user));
    assert!(compacted_at(&user, &id).is_null());
}

#[test]
fn the_ceiling_is_a_setting_of_the_bot_and_changes_when_it_compacts() {
    let user = user();
    let id = bot(&user);
    assert_eq!(ceiling(&user, &id), 120_000);

    let set = user
        .call("bot.set", json!({"bot": id, "ceiling": 200_000}))
        .unwrap();
    assert_eq!(set["bot"]["ceiling"], 200_000);
    assert_eq!(ceiling(&user, &id), 200_000);
    worked(&user, &id, "BIG");
    std::thread::sleep(Duration::from_millis(1_500));
    assert!(!asked_to_remember(&user), "compacted under its ceiling");

    // The command line sets it too.
    let set = user.run(&["bot", "set", "Ada", "--ceiling", "100000"]);
    assert!(
        set.status.success(),
        "{}",
        String::from_utf8_lossy(&set.stderr)
    );
    assert_eq!(ceiling(&user, &id), 100_000);
}

#[test]
fn a_ceiling_out_of_bounds_is_refused() {
    let user = user();
    let id = bot(&user);
    // The sessions' ceiling's bounds: from 20,000 tokens.
    for refused in [0, 19_999] {
        let answer = user.call("bot.set", json!({"bot": id, "ceiling": refused}));
        let (code, message) = answer.unwrap_err();
        assert_eq!(code, "invalid-params", "{refused}: {message}");
        assert!(message.contains("20000"), "{refused}: {message}");
    }
    let set = user.run(&["bot", "set", "Ada", "--ceiling", "10000"]);
    assert!(!set.status.success());
    assert!(
        String::from_utf8_lossy(&set.stderr).contains("20000"),
        "{}",
        String::from_utf8_lossy(&set.stderr)
    );
    assert_eq!(ceiling(&user, &id), 120_000, "unchanged");
    assert!(
        user.call("bot.set", json!({"bot": id, "ceiling": 20_000}))
            .is_ok()
    );
}

#[test]
fn a_sessions_own_threshold_is_unchanged() {
    let user = user();
    // A bot exists, whose ceiling is not the session's.
    bot(&user);
    let agent = user
        .call("agent.run", json!({"project": "app", "message": "BIG"}))
        .unwrap()["agent"]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    eventually("the session's turn", || {
        !events(&user, &agent, "agent.turn_ended").is_empty()
    });
    std::thread::sleep(Duration::from_millis(1_500));
    // 150,000 of a million is far under its threshold of 70 %: no handoff.
    assert!(
        !prompts(&user)
            .iter()
            .any(|p| p.contains("flottille:handoff")),
        "a session compacted at the bot's ceiling"
    );
    assert!(events(&user, &agent, "agent.compacted").is_empty());
}
