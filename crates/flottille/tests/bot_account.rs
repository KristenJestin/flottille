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

const PNG: &str = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==";

fn user() -> User {
    user_with(json!([]))
}

/// The same, whose agents play `turns` first.
fn user_with(turns: Value) -> User {
    let user = User::with_fake_agent()
        .with_env("FLOTTILLE_TEST_CLOCK", "1")
        .with_env("FLOTTILLE_BOT_BACK_MS", "1500");
    // It tells the user something each time: a turn that tells nothing is reminded in another.
    let tell = json!({"mcp": {"tool": "tell", "arguments": {"text": "Noted."}}});
    let mut turns = turns.as_array().unwrap().clone();
    let known = json!([
        {"when": "<cut_message", "do": [tell]},
        {"when": "may answer now", "do": [{"hold": "release"}, tell]},
        {"when": "Check the totals", "do": [{"hold": "child"}]},
        {"when": "ship the export", "do": [limit()]},
        {"when": "think long", "do": [{"hold": "release"}, tell]},
        {"when": "", "do": [tell]},
    ]);
    turns.extend(known.as_array().unwrap().clone());
    user.fake_script(
        json!({"images": true, "turns": turns, "models": ["fake-small", "fake-large"]}),
    );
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

    // Nothing waits for it: it is not woken, and its page already names the account chosen.
    on(&user, &id, "work");
    std::thread::sleep(Duration::from_millis(500));
    assert_eq!(folders(&user).len(), 1, "no turn for a change alone");

    answered(&user, &id, "good evening");
    assert_eq!(folders(&user).len(), 2);
    assert_eq!(folders(&user)[1].as_deref(), Some(work.as_str()));
    // The same bot: its conversation goes on, in a session that is told what was said.
    let told = &prompts(&user)[1];
    assert!(told.contains("the user changed the account"), "{told}");
    assert!(told.contains("my lucky number is 12"), "{told}");
    assert!(told.contains("good evening"), "{told}");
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
    let work = account(&user, "work");
    let follows = bot(&user, "Ada");
    let named = bot(&user, "Grace");
    set(&user, &named, json!("Default")).unwrap();
    answered(&user, &follows, "good morning");

    let taken = user
        .call(
            "provider.set_account",
            json!({"provider": "claude", "name": "work"}),
        )
        .unwrap();

    assert_eq!(taken["bots"], 1, "{taken}");
    on(&user, &follows, "work");
    assert_eq!(agent(&user, &named)["account"], "Default");
    answered(&user, &follows, "good evening");
    assert_eq!(folders(&user).last(), Some(&Some(work)));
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

    send(&user, &id, "good evening");
    std::fs::write(user.path("fake/release"), "").unwrap();
    eventually("its first turn there", || prompts(&user).len() == 2);
    on(&user, &id, "work");
    assert_eq!(folders(&user).last(), Some(&Some(work)));
    // Its turn ended well: it is not given again.
    assert!(!prompts(&user)[1].contains("<cut_message"));
}

/// Ada at her usage limit, a message of the user's with a picture refused, and one of another bot
/// waiting for her.
fn limited(user: &User) -> String {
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
    assert_eq!(prompts(&user).len(), 5);
}

/// The blocks of what is given again, in every prompt taken: each as many times as it was given.
fn given_again(user: &User) -> Vec<String> {
    let prompts = prompts(user).concat();
    let blocks = prompts.split("<cut_message").skip(1);
    blocks
        .map(|block| block.split("</cut_message>").next().unwrap().to_owned())
        .collect()
}

/// How many of the prompts taken had a picture.
fn pictured(user: &User) -> usize {
    let has = |prompt: &&String| prompt.contains("\"type\":\"image\"");
    prompts(user).iter().filter(has).count()
}

fn times(blocks: &[String], text: &str) -> usize {
    blocks.iter().filter(|block| block.contains(text)).count()
}

/// The agents started from now on take `ms` to open: what a prompt taken waits for.
fn slow_to_open(user: &User, ms: u64) {
    let file = user.path("fake/script.json");
    let text = std::fs::read_to_string(&file).unwrap();
    let mut script: Value = serde_json::from_str(&text).unwrap();
    script["init_wait"] = json!(ms);
    std::fs::write(&file, script.to_string()).unwrap();
}

#[test]
fn an_account_saved_with_a_model_and_a_role_is_taken() {
    let user = user();
    let work = account(&user, "work");
    let ada = limited(&user);

    user.call(
        "bot.set",
        json!({"bot": ada, "account": "work", "role": "Ship what I name.",
            "models": {"bot": "fake-large"}}),
    )
    .unwrap();

    eventually("she goes on there", || {
        folders(&user).last() == Some(&Some(work.clone())) && prompts(&user).len() == 5
    });
    assert_eq!(times(&given_again(&user), "ship the export"), 1);
    assert_eq!(show(&user, &ada)["quota"], Value::Null);
}

#[test]
fn two_changes_in_a_row_give_the_refused_message_once() {
    let user = user();
    let work = account(&user, "work");
    let home = account(&user, "home");
    let ada = limited(&user);
    slow_to_open(&user, 1500);

    set(&user, &ada, json!("work")).unwrap();
    eventually("the first one starts", || {
        folders(&user).last() == Some(&Some(work.clone()))
    });
    set(&user, &ada, json!("home")).unwrap();

    eventually("she goes on on the second", || {
        folders(&user).last() == Some(&Some(home.clone())) && prompts(&user).len() == 5
    });
    assert_eq!(times(&given_again(&user), "ship the export"), 1);
    assert_eq!(pictured(&user), 2, "refused, then given again");
}

#[test]
fn the_active_account_changed_twice_gives_the_refused_message_once() {
    let user = user();
    let work = account(&user, "work");
    let home = account(&user, "home");
    limited(&user);
    slow_to_open(&user, 1500);

    activate(&user, "work");
    eventually("the first one starts", || {
        folders(&user).last() == Some(&Some(work.clone()))
    });
    activate(&user, "home");

    eventually("she goes on on the second", || {
        folders(&user).last() == Some(&Some(home.clone())) && prompts(&user).len() == 5
    });
    assert_eq!(times(&given_again(&user), "ship the export"), 1);
    assert_eq!(pictured(&user), 2);
}

#[test]
fn a_message_written_just_before_the_change_loses_nothing() {
    let user = user();
    account(&user, "work");
    let ada = limited(&user);
    // Its process let go, the next takes a while to open: the message is taken, not yet read.
    user.call("bot.set", json!({"bot": ada, "role": "Ship what I name."}))
        .unwrap();
    std::thread::sleep(Duration::from_millis(500));
    slow_to_open(&user, 1500);
    send(&user, &ada, "and its header");
    eventually("it starts", || agent(&user, &ada)["state"] == "starting");

    set(&user, &ada, json!("work")).unwrap();

    eventually("it goes on", || prompts(&user).len() == 5);
    let first = &prompts(&user)[3];
    assert!(first.contains("and its header"), "{first}");
    assert_eq!(times(&given_again(&user), "ship the export"), 1);
    assert_eq!(pictured(&user), 2);
}

#[test]
fn a_message_written_while_the_new_session_is_prepared_loses_nothing() {
    let user = user();
    account(&user, "work");
    let ada = limited(&user);
    slow_to_open(&user, 1500);

    set(&user, &ada, json!("work")).unwrap();
    send(&user, &ada, "and its header");

    eventually("it goes on", || prompts(&user).len() >= 5);
    std::thread::sleep(Duration::from_millis(500));
    let after = prompts(&user).split_off(3).concat();
    assert!(after.contains("and its header"), "{after}");
    assert_eq!(times(&given_again(&user), "ship the export"), 1);
    assert_eq!(pictured(&user), 2);
}

/// Ada, limited, with an agent of hers whose report waits for her: her id.
fn limited_with_a_report(user: &User) -> String {
    let folder = user.path("work/app");
    user.git_init(&folder);
    std::fs::write(folder.join("README.md"), "app\n").unwrap();
    user.git(&folder, &["add", "."]);
    user.git(&folder, &["commit", "--quiet", "-m", "start"]);
    user.call("project.add", json!({"folder": folder, "name": "app"}))
        .unwrap();
    let ada = bot(user, "Ada");
    user.call("bot.set", json!({"bot": ada, "mode": "full"}))
        .unwrap();
    let opened = user.received_requests("session/new").len();
    answered(user, &ada, "good morning");
    let (url, authorization) = server_of(user, opened);
    let mcp = Mcp::initialize(&url, &authorization);
    let opened = user.received_requests("session/new").len();
    let launched = mcp.call(
        "agent_launch",
        json!({"kind": "child", "title": "Totals", "brief": "Check the totals.",
            "project": "app"}),
    );
    assert!(!launched.error, "{}", launched.text);
    let (url, authorization) = server_of(user, opened);
    let child = Mcp::initialize(&url, &authorization);
    eventually("its first turn", || {
        prompts(user)
            .iter()
            .any(|p| p.contains("Check the totals."))
    });
    user.call(
        "bot.send",
        json!({"bot": ada, "message": "ship the export",
            "images": [{"mime": "image/png", "data": PNG}]}),
    )
    .unwrap();
    eventually("her limit", || show(user, &ada)["quota"].is_object());
    let told = child.call("report", json!({"text": "The totals are right."}));
    assert!(!told.error, "{}", told.text);
    ada
}

#[test]
fn a_daemon_killed_in_a_try_after_the_change_gives_nothing_twice() {
    let user = user();
    account(&user, "work");
    let ada = limited_with_a_report(&user);
    // She tries, with the report, and the user changes her account meanwhile.
    user.call("agent.quota_try", json!({"agent": ada})).unwrap();
    let tries = |p: &String| p.contains("The totals are right.") && p.contains("may answer now");
    eventually("the try", || prompts(&user).iter().any(tries));
    set(&user, &ada, json!("work")).unwrap();
    let pid = user.status()["pid"].as_u64().unwrap();
    // SAFETY: kill has no memory precondition.
    unsafe { libc::kill(pid as i32, libc::SIGKILL) };
    let gone = || !std::path::Path::new(&format!("/proc/{pid}")).exists();
    eventually("the daemon is gone", gone);
    user.status();

    eventually("she goes on", || {
        times(&given_again(&user), "The totals are right.") > 0
    });
    std::thread::sleep(Duration::from_secs(1));
    let given = given_again(&user);
    assert_eq!(times(&given, "The totals are right."), 1, "{given:#?}");
    assert_eq!(times(&given, "ship the export"), 1, "{given:#?}");
}

#[test]
fn no_bot_is_moved_to_an_account_that_is_not_signed_in() {
    let user = user();
    let work = account(&user, "work");
    let sign_in = user.path("claude-work/.credentials.json");
    std::fs::remove_file(&sign_in).unwrap();
    let id = bot(&user, "Ada");
    answered(&user, &id, "good morning");

    activate(&user, "work");
    answered(&user, &id, "good evening");
    assert!(folders(&user).iter().all(Option::is_none), "it stays");
    assert_eq!(agent(&user, &id)["state_reason"], Value::Null);

    // Signed in: nothing says it, and it moves with its next turn.
    std::fs::write(&sign_in, "not even JSON").unwrap();
    answered(&user, &id, "good night");
    assert_eq!(folders(&user).last(), Some(&Some(work)));
}

#[test]
fn a_limited_bot_goes_on_once_the_account_it_waits_for_is_signed_in() {
    let user = user();
    let work = account(&user, "work");
    let sign_in = user.path("claude-work/.credentials.json");
    std::fs::remove_file(&sign_in).unwrap();
    let ada = limited(&user);
    activate(&user, "work");
    std::thread::sleep(Duration::from_millis(500));
    assert_eq!(prompts(&user).len(), 3, "it waits where it is");
    assert!(show(&user, &ada)["quota"].is_object());

    std::fs::write(&sign_in, "not even JSON").unwrap();
    user.call("test.advance", json!({"ms": 1000})).unwrap();

    eventually("she goes on", || prompts(&user).len() == 5);
    assert_eq!(folders(&user).last(), Some(&Some(work)));
    assert_eq!(times(&given_again(&user), "ship the export"), 1);
}

#[test]
fn a_change_of_account_wakes_no_bot_and_lets_the_one_it_leaves_be_removed() {
    let user = user();
    account(&user, "work");
    activate(&user, "work");
    let id = bot(&user, "Ada");
    answered(&user, &id, "good morning");

    activate(&user, "Default");
    std::thread::sleep(Duration::from_millis(500));

    assert_eq!(prompts(&user).len(), 1, "it is not woken");
    assert_eq!(agent(&user, &id)["account"], "Default");
    user.call(
        "provider.remove_account",
        json!({"provider": "claude", "name": "work"}),
    )
    .unwrap();
    // Nor does a restart wake it.
    assert!(user.run(&["daemon", "stop"]).status.success());
    user.status();
    std::thread::sleep(Duration::from_millis(500));
    assert_eq!(prompts(&user).len(), 1);
    answered(&user, &id, "good evening");
    assert_eq!(folders(&user).last(), Some(&None));
}

#[test]
fn what_goes_to_another_account_is_masked_of_the_secrets_of_its_place() {
    let user = user();
    account(&user, "work");
    let ada = bot(&user, "Ada");
    let secret = "invented-token-4417-value";
    std::fs::write(
        user.path(&format!("data/flottille/bots/{ada}/.env")),
        format!("API_TOKEN={secret}\n"),
    )
    .unwrap();
    send(&user, &ada, &format!("ship the export with {secret}"));
    eventually("her limit", || show(&user, &ada)["quota"].is_object());

    set(&user, &ada, json!("work")).unwrap();

    eventually("she goes on", || prompts(&user).len() == 2);
    let given = &prompts(&user)[1];
    assert_eq!(times(&given_again(&user), "ship the export"), 1);
    assert!(!given.contains(secret), "{given}");
}

#[test]
fn a_bot_whose_new_account_is_limited_too_keeps_what_waits_for_a_third() {
    let user = user();
    let work = account(&user, "work");
    let home = account(&user, "home");
    let ada = limited(&user);
    let tell = json!({"mcp": {"tool": "tell", "arguments": {"text": "Noted."}}});
    user.fake_script(json!({"images": true, "turns": [
        {"when": "<cut_message", "times": 1, "do": [limit()]},
        {"when": "", "do": [tell]},
    ]}));

    set(&user, &ada, json!("work")).unwrap();
    eventually("she is refused there too", || {
        show(&user, &ada)["quota"]["account"] == "Claude · work"
    });
    assert_eq!(folders(&user).last(), Some(&Some(work)));
    std::thread::sleep(Duration::from_millis(500));
    assert_eq!(prompts(&user).len(), 4, "the other bot's message waits");

    set(&user, &ada, json!("home")).unwrap();
    eventually("she goes on", || prompts(&user).len() == 6);
    std::thread::sleep(Duration::from_millis(500));
    assert_eq!(prompts(&user).len(), 6);
    assert_eq!(folders(&user).last(), Some(&Some(home)));
    // Once to each account that had it to do.
    assert_eq!(times(&given_again(&user), "ship the export"), 2);
    assert_eq!(pictured(&user), 3);
    assert!(prompts(&user)[5].contains("The import is merged."));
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

/// The step in which the provider's service fails, no limit in it.
fn broken() -> Value {
    json!({"update": {"sessionUpdate": "session_info_update", "_meta": {"jetbrains": {"air":
        {"sessionFailure": {"severity": "error", "category": "service",
            "message": "API Error: connection refused"}}}}}})
}

/// Ada tries again, and is stopped again.
fn tries_in_vain(user: &User, ada: &str) {
    let before = prompts(user).len();
    user.call("agent.quota_try", json!({"agent": ada})).unwrap();
    eventually("the try stopped", || {
        prompts(user).len() > before && show(user, ada)["quota"].is_object()
    });
    eventually("she is at rest", || agent(user, ada)["state"] == "idle");
}

/// Ada goes on on another account, with what was refused and the report, each once.
fn goes_on_with_all(user: &User, ada: &str) {
    account(user, "work");
    set(user, ada, json!("work")).unwrap();
    eventually("she goes on", || {
        times(&given_again(user), "ship the export") > 0
    });
    std::thread::sleep(Duration::from_millis(500));
    let given = given_again(user);
    assert_eq!(times(&given, "ship the export"), 1, "{given:#?}");
    assert_eq!(times(&given, "The totals are right."), 1, "{given:#?}");
    assert_eq!(pictured(user), 2, "refused, then given again");
}

#[test]
fn a_try_that_failed_on_the_network_loses_no_refused_message() {
    let user = user_with(json!([{"when": "may answer now", "times": 1, "do": [broken()]}]));
    let ada = limited_with_a_report(&user);
    tries_in_vain(&user, &ada);
    goes_on_with_all(&user, &ada);
}

#[test]
fn a_message_refused_again_after_a_failed_try_is_given_whole() {
    let user = user_with(json!([
        {"when": "may answer now", "times": 1, "do": [broken()]},
        {"when": "may answer now", "times": 1, "do": [limit()]},
    ]));
    let ada = limited_with_a_report(&user);
    tries_in_vain(&user, &ada);
    tries_in_vain(&user, &ada);
    goes_on_with_all(&user, &ada);
}

#[test]
fn a_limit_tried_many_times_loses_no_refused_message() {
    let user = user_with(json!([{"when": "may answer now", "do": [limit()]}]));
    let ada = limited_with_a_report(&user);
    for _ in 0..22 {
        tries_in_vain(&user, &ada);
    }
    goes_on_with_all(&user, &ada);
}

#[test]
fn a_bot_the_user_does_not_resume_is_not_woken_by_the_active_account() {
    let known = json!({"update": {"sessionUpdate": "session_info_update", "_meta": {"jetbrains":
        {"air": {"sessionFailure": {"severity": "error", "category": "limit",
            "message": common::weekly_limit_ahead()}}}}}});
    let user = user_with(json!([
        {"when": "<cut_message", "do": [
            {"mcp": {"tool": "tell", "arguments": {"text": "Noted."}}}]},
        {"when": "ship the export", "do": [known]},
    ]));
    let work = account(&user, "work");
    let ada = bot(&user, "Ada");
    send(&user, &ada, "ship the export");
    eventually("her limit", || {
        show(&user, &ada)["quota"]["reset_at"].is_u64()
    });
    user.call("agent.quota_resume", json!({"agent": ada, "resume": false}))
        .unwrap();
    // Days after the reset.
    for _ in 0..3 {
        user.call("test.advance", json!({"ms": 24 * 60 * 60_000}))
            .unwrap();
    }
    eventually("the limit is over", || show(&user, &ada)["quota"].is_null());

    activate(&user, "work");
    user.call("test.advance", json!({"ms": 1000})).unwrap();
    std::thread::sleep(Duration::from_millis(700));
    assert_eq!(prompts(&user).len(), 1, "she is not woken");

    answered(&user, &ada, "and its header");
    assert_eq!(folders(&user).last(), Some(&Some(work)));
    assert_eq!(prompts(&user).len(), 2, "in one turn");
    assert!(prompts(&user)[1].contains("and its header"));
    assert_eq!(times(&given_again(&user), "ship the export"), 1);
}

#[test]
fn a_role_and_a_mode_saved_together_start_no_turn() {
    let user = user();
    let id = bot(&user, "Ada");
    answered(&user, &id, "good morning");

    user.call(
        "bot.set",
        json!({"bot": id, "role": "Ship what I name.", "mode": "full"}),
    )
    .unwrap();
    std::thread::sleep(Duration::from_secs(1));

    assert_eq!(prompts(&user).len(), 1);
    assert_eq!(folders(&user).len(), 1);
    // It reads its new mode with what the user writes next.
    answered(&user, &id, "good evening");
    assert_eq!(prompts(&user).len(), 2);
}

#[test]
fn a_mode_and_an_account_saved_together_start_no_session() {
    let user = user().with_env("FLOTTILLE_IDLE_RELEASE_MS", "800");
    let work = account(&user, "work");
    let id = bot(&user, "Ada");
    answered(&user, &id, "good morning");

    user.call(
        "bot.set",
        json!({"bot": id, "account": "work", "mode": "full"}),
    )
    .unwrap();
    std::thread::sleep(Duration::from_secs(2));

    assert_eq!(prompts(&user).len(), 1);
    assert_eq!(folders(&user).len(), 1);
    answered(&user, &id, "good evening");
    assert_eq!(folders(&user).last(), Some(&Some(work)));
}

#[test]
fn a_bot_whose_accounts_are_both_gone_says_the_one_it_was_to_take() {
    let user = user();
    account(&user, "work");
    account(&user, "home");
    let id = bot(&user, "Ada");
    set(&user, &id, json!("work")).unwrap();
    answered(&user, &id, "good morning");
    set(&user, &id, json!("home")).unwrap();
    user.call(
        "provider.remove_account",
        json!({"provider": "claude", "name": "work"}),
    )
    .unwrap();
    std::fs::remove_file(user.path("claude-home/.credentials.json")).unwrap();
    // Its process may still run on the first one: let go.
    user.call("bot.set", json!({"bot": id, "role": "Ship what I name."}))
        .unwrap();
    std::thread::sleep(Duration::from_millis(500));

    send(&user, &id, "good evening");

    eventually("it says so", || {
        agent(&user, &id)["state_reason"]
            .as_str()
            .is_some_and(|why| why.contains("account home is not signed in"))
    });
}

#[test]
fn a_bot_whose_new_account_does_not_start_comes_back_by_itself() {
    let user = user();
    let work = account(&user, "work");
    let id = bot(&user, "Ada");
    answered(&user, &id, "good morning");
    let file = user.path("fake/script.json");
    let played = std::fs::read_to_string(&file).unwrap();
    let mut broken: Value = serde_json::from_str(&played).unwrap();
    broken["open_error"] = json!("overloaded");
    std::fs::write(&file, broken.to_string()).unwrap();
    set(&user, &id, json!("work")).unwrap();
    send(&user, &id, "good evening");
    eventually("its face says it", || {
        show(&user, &id)["state"] == "offline"
    });

    std::fs::write(&file, &played).unwrap();

    // Nobody writes to it: it tries again.
    eventually("it is back", || {
        user.call("test.advance", json!({"ms": 2000})).unwrap();
        folders(&user).last() == Some(&Some(work.clone())) && show(&user, &id)["state"] == "at_rest"
    });
    send(&user, &id, "good night");
    eventually("it answers", || {
        prompts(&user)
            .iter()
            .any(|prompt| prompt.contains("good night"))
    });
    let told = prompts(&user).concat();
    assert!(told.contains("good morning"), "{told}");
}

#[test]
fn a_request_given_again_on_another_account_keeps_the_mode_of_who_asked() {
    let user = user_with(json!([
        {"when": "<cut_message", "do": [{"hold": "refuse"}, limit()]},
    ]));
    account(&user, "work");
    let mcp_of = |id: &str, opened: usize| {
        answered(&user, id, "good morning");
        let (url, authorization) = server_of(&user, opened);
        Mcp::initialize(&url, &authorization)
    };
    let (ada, grace) = (bot(&user, "Ada"), bot(&user, "Grace"));
    for (id, mode) in [(&ada, "ask"), (&grace, "full")] {
        user.call("bot.set", json!({"bot": id, "mode": mode}))
            .unwrap();
    }
    let his = mcp_of(&ada, 0);
    mcp_of(&grace, 1);
    let sent = his.call(
        "bot_send",
        json!({"bot": "Grace", "text": "ship the export"}),
    );
    assert!(!sent.error, "{}", sent.text);
    eventually("her limit", || {
        show(&user, &grace)["quota"].is_object() && agent(&user, &grace)["state"] == "idle"
    });

    set(&user, &grace, json!("work")).unwrap();
    let (url, authorization) = server_of(&user, 2);
    let hers = Mcp::initialize(&url, &authorization);
    let held = |name: &str| {
        let made = hers.call(
            "bot_create",
            json!({"name": name, "instructions": "Watch.", "scope": "all"}),
        );
        made.text.contains("request #")
    };
    eventually("it is given again", || !given_again(&user).is_empty());
    assert!(held("Vega"));

    // Refused there too, then tried again.
    std::fs::write(user.path("fake/refuse"), "").unwrap();
    eventually("her limit there", || {
        show(&user, &grace)["quota"].is_object() && agent(&user, &grace)["state"] == "idle"
    });
    user.call("agent.quota_try", json!({"agent": grace}))
        .unwrap();
    eventually("the try", || {
        prompts(&user)
            .last()
            .is_some_and(|last| last.contains("may answer now"))
    });
    assert!(held("Lyra"));
    let requests = user.call("approval.list", json!({})).unwrap()["requests"].to_string();
    assert_eq!(
        requests.matches("asked by Ada, in Ask").count(),
        2,
        "{requests}"
    );
}
