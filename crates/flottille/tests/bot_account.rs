//! The account a bot runs on, chosen in its settings (#2574, `docs/bots.md`, "Its account"): a
//! change starts a new session there by the replacement every agent has, its limit left behind and
//! what waited gone on with, once. The agents are fake ACP agents, the accounts temporary folders:
//! no sign-in is ever read.

use crate::common;

use std::time::{Duration, Instant};

use common::User;
use common::mcp::{Mcp, server_of};
use serde_json::{Value, json};

/// The step in which the provider reports a spent limit.
fn limit() -> Value {
    json!({"update": {"sessionUpdate": "session_info_update", "_meta": {"jetbrains": {"air":
        {"sessionFailure": {"severity": "error", "category": "limit",
            "message": "You've hit your weekly limit · resets soon"}}}}}})
}

fn user() -> User {
    let user = User::with_fake_agent()
        .with_env("FLOTTILLE_TEST_CLOCK", "1")
        .with_env("FLOTTILLE_BOT_BACK_MS", "1500");
    // It tells the user something each time: a turn that tells nothing is reminded in another.
    let tell = json!({"mcp": {"tool": "tell", "arguments": {"text": "Noted."}}});
    user.fake_script(json!({"images": true, "turns": [
        {"when": "<cut_message", "do": [tell]},
        {"when": "ship the export", "do": [limit()]},
        {"when": "think long", "do": [{"hold": "release"}, tell]},
        {"when": "", "do": [tell]},
    ]}));
    // The first account's sign-in.
    let claude = user.path("home/.claude");
    std::fs::create_dir_all(&claude).unwrap();
    std::fs::write(claude.join(".credentials.json"), "not even JSON").unwrap();
    user
}

fn eventually(what: &str, check: impl Fn() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(20);
    while !check() {
        assert!(Instant::now() < deadline, "{what} never happened");
        std::thread::sleep(Duration::from_millis(25));
    }
}

/// Another Claude account of the user's, signed in: its folder.
fn account(user: &User, name: &str) -> String {
    let folder = user.path(&format!("claude-{name}"));
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join(".credentials.json"), "not even JSON").unwrap();
    user.call(
        "provider.add_account",
        json!({"provider": "claude", "name": name, "folder": folder}),
    )
    .unwrap();
    folder.to_str().unwrap().to_owned()
}

fn activate(user: &User, name: &str) {
    user.call(
        "provider.set_account",
        json!({"provider": "claude", "name": name}),
    )
    .unwrap();
}

fn bot(user: &User, name: &str) -> String {
    let made = user
        .call(
            "bot.create",
            json!({"name": name, "look": {"colour": "#3b82f6"}}),
        )
        .unwrap();
    made["bot"]["id"].as_str().unwrap().to_owned()
}

fn send(user: &User, id: &str, message: &str) {
    user.call("bot.send", json!({"bot": id, "message": message}))
        .unwrap();
}

fn set(user: &User, id: &str, account: Value) -> Result<Value, (String, String)> {
    user.call("bot.set", json!({"bot": id, "account": account}))
}

fn show(user: &User, id: &str) -> Value {
    user.call("bot.show", json!({"bot": id})).unwrap()["bot"].clone()
}

fn agent(user: &User, id: &str) -> Value {
    user.call("agent.show", json!({"agent": id})).unwrap()["agent"].clone()
}

/// The texts of the prompts the fake agents took.
fn prompts(user: &User) -> Vec<String> {
    user.received_requests("session/prompt")
        .iter()
        .map(|request| request["params"]["prompt"].to_string())
        .collect()
}

/// The `CLAUDE_CONFIG_DIR` each start of the fake agents had: `None` for the first account.
fn folders(user: &User) -> Vec<Option<String>> {
    user.received()
        .iter()
        .filter(|entry| entry["started"] == true)
        .map(|entry| {
            entry["env"]["CLAUDE_CONFIG_DIR"]
                .as_str()
                .map(str::to_owned)
        })
        .collect()
}

/// The bot `id` wrote to with `message`, its turn ended.
fn answered(user: &User, id: &str, message: &str) {
    let before = prompts(user).len();
    send(user, id, message);
    eventually("its turn", || {
        prompts(user).len() > before && agent(user, id)["state"] == "idle"
    });
}

fn on(user: &User, id: &str, account: &str) {
    eventually(&format!("it is on {account}"), || {
        let agent = agent(user, id);
        agent["account"] == account && agent["state"] == "idle"
    });
}

#[test]
fn a_bot_runs_on_the_account_its_settings_say() {
    let user = user();
    let id = bot(&user, "Ada");
    // One account: nothing to choose.
    assert_eq!(show(&user, &id)["accounts"], json!([]));
    let work = account(&user, "work");
    answered(&user, &id, "my lucky number is 12");
    assert_eq!(show(&user, &id)["account"], Value::Null);

    set(&user, &id, json!("work")).unwrap();

    on(&user, &id, "work");
    eventually("its new session", || folders(&user).len() == 2);
    assert_eq!(folders(&user)[1].as_deref(), Some(work.as_str()));
    // The same bot: its conversation goes on, in a session that is told what was said.
    eventually("its first turn there", || prompts(&user).len() == 2);
    let told = &prompts(&user)[1];
    assert!(told.contains("the user changed the account"), "{told}");
    assert!(told.contains("my lucky number is 12"), "{told}");
    let shown = show(&user, &id);
    assert_eq!(shown["account"], "work");
    let offered: Vec<_> = shown["accounts"].as_array().unwrap().iter().collect();
    assert_eq!(offered.len(), 2, "{offered:?}");
    assert_eq!(offered[1]["name"], "work");
    assert_eq!(offered[1]["signed_in"], true);
    assert_eq!(offered[1]["used"], Value::Null);

    // One there is not, and one signed out, are refused: nothing changes.
    let (_, why) = set(&user, &id, json!("home")).unwrap_err();
    assert!(why.contains("no Claude account named home"), "{why}");
    account(&user, "spare");
    std::fs::remove_file(user.path("claude-spare/.credentials.json")).unwrap();
    let (_, why) = set(&user, &id, json!("spare")).unwrap_err();
    assert!(why.contains("account spare is not signed in"), "{why}");
    assert!(why.ends_with("then choose it again"), "{why}");
    assert_eq!(show(&user, &id)["account"], "work");
}

#[test]
fn a_bot_on_the_active_account_follows_it() {
    let user = user();
    account(&user, "work");
    let follows = bot(&user, "Ada");
    let named = bot(&user, "Grace");
    set(&user, &named, json!("Default")).unwrap();
    answered(&user, &follows, "good morning");

    activate(&user, "work");

    on(&user, &follows, "work");
    assert_eq!(agent(&user, &named)["account"], "Default");
    // Given back to the active one, a bot is on it at once, though it never spoke.
    set(&user, &named, Value::Null).unwrap();
    on(&user, &named, "work");
    let (_, why) = user
        .call(
            "provider.remove_account",
            json!({"provider": "claude", "name": "work"}),
        )
        .unwrap_err();
    assert!(
        why.contains("choose another one in their settings"),
        "{why}"
    );
}

#[test]
fn a_bot_in_a_turn_changes_its_account_once_it_ended() {
    let user = user();
    let work = account(&user, "work");
    let id = bot(&user, "Ada");
    send(&user, &id, "think long");
    eventually("its turn", || prompts(&user).len() == 1);

    set(&user, &id, json!("work")).unwrap();
    std::thread::sleep(Duration::from_millis(500));
    assert_eq!(folders(&user).len(), 1, "its turn is not cut");
    assert_eq!(agent(&user, &id)["account"], "Default");

    std::fs::write(user.path("fake/release"), "").unwrap();
    on(&user, &id, "work");
    eventually("its new session", || {
        folders(&user).last() == Some(&Some(work.clone()))
    });
    // Its turn ended well: it is not given again.
    eventually("its first turn there", || prompts(&user).len() == 2);
    assert!(!prompts(&user)[1].contains("<cut_message"));
}

/// Ada at her usage limit, a message of the user's with a picture refused, and one of another bot
/// waiting for her.
fn limited(user: &User) -> String {
    const PNG: &str = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==";
    let grace = bot(user, "Grace");
    let opened = user.received_requests("session/new").len();
    answered(user, &grace, "good morning");
    let (url, authorization) = server_of(user, opened);
    let mcp = Mcp::initialize(&url, &authorization);
    let ada = bot(user, "Ada");
    answered(user, &ada, "good morning");
    user.call(
        "bot.send",
        json!({"bot": ada, "message": "ship the export",
            "images": [{"mime": "image/png", "data": PNG}]}),
    )
    .unwrap();
    eventually("her limit", || show(user, &ada)["quota"].is_object());
    let sent = mcp.call(
        "bot_send",
        json!({"bot": "Ada", "text": "The import is merged."}),
    );
    assert!(!sent.error, "{}", sent.text);
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(prompts(user).len(), 3, "what came for her waits");
    ada
}

#[test]
fn a_limited_bot_goes_on_when_its_account_changes() {
    let user = user();
    let work = account(&user, "work");
    let ada = limited(&user);
    assert_eq!(show(&user, &ada)["accounts"][0]["used"], 100);

    set(&user, &ada, json!("work")).unwrap();

    eventually("she goes on", || prompts(&user).len() == 5);
    on(&user, &ada, "work");
    assert_eq!(show(&user, &ada)["quota"], Value::Null);
    assert_eq!(folders(&user).last(), Some(&Some(work)));
    let after = prompts(&user).split_off(3);
    // The message refused is given again with its picture, once; then the other bot's, a turn of
    // its own as ever.
    let (first, second) = (&after[0], &after[1]);
    assert_eq!(first.matches("<cut_message").count(), 1, "{first}");
    assert!(first.contains("\"type\":\"image\""), "{first}");
    assert!(!first.contains("continue where you stopped"), "{first}");
    assert!(second.contains("The import is merged."), "{second}");
    assert!(!second.contains("<cut_message"), "{second}");

    // Nothing is done twice: neither the reset of the old account nor a restart sends it again.
    user.call("test.advance", json!({"ms": 24 * 60 * 60_000}))
        .unwrap();
    std::thread::sleep(Duration::from_millis(500));
    assert!(user.run(&["daemon", "stop"]).status.success());
    user.status();
    std::thread::sleep(Duration::from_secs(1));
    let ada_s = |prompt: &&String| !prompt.contains("continue where you stopped");
    assert_eq!(prompts(&user).iter().filter(ada_s).count(), 5);
}

#[test]
fn a_daemon_killed_before_the_change_makes_it_when_it_is_back() {
    let user = user();
    account(&user, "work");
    let id = bot(&user, "Ada");
    send(&user, &id, "think long");
    eventually("its turn", || prompts(&user).len() == 1);
    set(&user, &id, json!("work")).unwrap();

    let pid = user.status()["pid"].as_u64().unwrap();
    // SAFETY: kill has no memory precondition.
    unsafe { libc::kill(pid as i32, libc::SIGKILL) };
    let gone = || !std::path::Path::new(&format!("/proc/{pid}")).exists();
    eventually("the daemon is gone", gone);
    user.status();

    on(&user, &id, "work");
    eventually("its first turn there", || prompts(&user).len() == 2);
    std::thread::sleep(Duration::from_millis(500));
    let prompts = prompts(&user);
    assert_eq!(prompts.len(), 2, "once, on the new account alone");
    assert_eq!(prompts[1].matches("<cut_message").count(), 1);
}

#[test]
fn a_bot_whose_account_is_signed_out_says_so() {
    let user = user();
    account(&user, "work");
    let id = bot(&user, "Ada");
    set(&user, &id, json!("work")).unwrap();
    on(&user, &id, "work");
    std::fs::remove_file(user.path("claude-work/.credentials.json")).unwrap();

    send(&user, &id, "good morning");

    let reason = || {
        agent(&user, &id)["state_reason"]
            .as_str()
            .unwrap_or_default()
            .to_owned()
    };
    eventually("it says so", || {
        reason().contains("this machine's Claude account work is not signed in")
    });
    let shown = show(&user, &id);
    assert_eq!(shown["expression"], "error");
    // Its settings show it, and it does not go back to the active one in silence.
    assert_eq!(shown["account"], "work");
    assert_eq!(shown["accounts"][1]["signed_in"], false);
    assert!(folders(&user).is_empty());

    // What the user wrote waits for them: another account, and it goes there.
    set(&user, &id, json!("Default")).unwrap();
    eventually("it answers", || {
        prompts(&user)
            .iter()
            .any(|prompt| prompt.contains("good morning"))
    });
    on(&user, &id, "Default");
    assert_eq!(prompts(&user).len(), 1);
}

#[test]
fn a_bot_whose_account_is_removed_says_so() {
    let user = user();
    account(&user, "work");
    let id = bot(&user, "Ada");
    set(&user, &id, json!("work")).unwrap();
    on(&user, &id, "work");
    // Refused while it runs on it; the user takes it out of the file.
    let (_, why) = user
        .call(
            "provider.remove_account",
            json!({"provider": "claude", "name": "work"}),
        )
        .unwrap_err();
    assert!(
        why.contains("(Ada): choose another one in its settings"),
        "{why}"
    );
    std::fs::write(user.path("config/flottille/providers.toml"), "").unwrap();

    send(&user, &id, "good morning");

    eventually("it says so", || {
        agent(&user, &id)["state_reason"]
            .as_str()
            .is_some_and(|why| why.contains("no Claude account named work"))
    });
    let shown = show(&user, &id);
    assert_eq!(shown["accounts"][1]["name"], "work", "{shown}");
    assert_eq!(shown["accounts"][1]["here"], false);
}

#[test]
fn a_bot_never_chooses_an_account() {
    let user = user();
    account(&user, "work");
    let id = bot(&user, "Ada");
    // In Full, no request holds the call: what refuses it is the tool.
    user.call("bot.set", json!({"bot": id, "mode": "full"}))
        .unwrap();
    let opened = user.received_requests("session/new").len();
    answered(&user, &id, "good morning");
    let (url, authorization) = server_of(&user, opened);
    let mcp = Mcp::initialize(&url, &authorization);

    let asked = mcp.call(
        "bot_create",
        json!({"name": "Grace", "instructions": "Help.", "account": "work"}),
    );

    assert!(asked.error, "{}", asked.text);
    assert!(asked.text.contains("account"), "{}", asked.text);
}

#[test]
fn the_command_line_chooses_a_bot_s_account() {
    let user = user();
    account(&user, "work");
    let id = bot(&user, "Ada");
    let said = |args: &[&str]| {
        let output = user.run(args);
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8(output.stdout).unwrap()
    };

    said(&["bot", "set", "Ada", "--account", "work"]);
    on(&user, &id, "work");
    let shown = said(&["bot", "show", "Ada"]);
    assert!(
        shown.contains("  The active one (Default · not known yet)"),
        "{shown}"
    );
    assert!(shown.contains("* work (not known yet)"), "{shown}");

    said(&["bot", "set", "Ada", "--active-account"]);
    on(&user, &id, "Default");
    assert!(said(&["bot", "show", "Ada"]).contains("* The active one"));
}
