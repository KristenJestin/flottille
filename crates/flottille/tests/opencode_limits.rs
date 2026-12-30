//! What OpenCode's model refuses is said (#2749, `docs/agents.md`, "Bare mode for OpenCode", "Limits
//! and errors"): OpenCode's ACP agent says nothing while it tries a refused request again, so the
//! daemon listens to OpenCode's own server. The fake ACP agent plays what OpenCode 1.19.0 sends: the
//! `session.status` and `session.error` events of its server, and the error it answers a prompt with.
//! No real OpenCode runs, and nothing here waits for a reset: the clock is the tests'.

use crate::common;

use std::time::{Duration, Instant};

use common::User;
use common::mcp::Mcp;
use serde_json::{Value, json};

const MINUTE: u64 = 60_000;
const HOUR: u64 = 60 * MINUTE;
/// The model a session runs on when none is named, and another model provider's.
const FREE: &str = "opencode/big-pickle";
const PAID: &str = "invented/large";

/// OpenCode tries again in `next_in` ms a request its model refused, `action` said with it.
fn retry(message: &str, next_in: u64, action: Value) -> Value {
    json!({"server_event": {"type": "session.status", "properties": {"status":
        {"type": "retry", "attempt": 1, "message": message, "next_in": next_in, "action": action}}}})
}

/// The free models' limit, as OpenCode says it, which then waits in silence.
fn free_limit(next_in: u64) -> Value {
    let action = json!({"reason": "free_tier_limit", "provider": "opencode",
        "title": "Free limit reached", "message": "Subscribe to OpenCode Go", "label": "subscribe",
        "link": "https://opencode.ai/go"});
    json!([retry("Free usage exceeded, subscribe to Go", next_in, action), {"hang": true}])
}

/// A turn OpenCode gives up on, its model's provider answering `status`.
fn given_up(when: &str, status: u64, message: &str) -> Value {
    json!({"when": when, "times": 1, "do": [{"server_event": {"type": "session.error",
        "properties": {"error": {"name": "APIError",
            "data": {"message": message, "statusCode": status, "isRetryable": false}}}}}],
        "error": format!("Internal error: {message}"),
        "error_data": {"service": "session", "errorName": "APIError"}})
}

/// A project `app` whose agents run on OpenCode.
fn user() -> User {
    let user = User::with_fake_providers().with_env("FLOTTILLE_TEST_CLOCK", "1");
    user.write_providers("[claude]\nenabled = false\n[opencode]\nenabled = true\n");
    user.provider_script(
        "opencode",
        json!({"models": [FREE, PAID], "turns": [
            {"when": "soon", "times": 1, "do": free_limit(2 * HOUR)},
            {"when": "unknown", "times": 1, "do": free_limit(2_300)},
            {"when": "overloaded", "do": [
                retry("Provider is overloaded", 4_000, Value::Null),
                {"hold": "release"}, {"say": "Done."}]},
            given_up("refused", 403, "The key sk-ant-api03-invented0invented0invented0 is refused"),
            given_up("too many", 429, "Too many requests"),
        ]}),
    );
    std::fs::create_dir_all(user.path("data/opencode")).unwrap();
    std::fs::write(user.path("data/opencode/auth.json"), "invented").unwrap();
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
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn started(user: &User, model: &str, message: &str) -> String {
    let asked = json!({"project": "app", "model": model, "message": message, "gate_mode": "full"});
    let answer = user.call("agent.start", asked).unwrap();
    answer["agent"]["id"].as_str().unwrap().to_owned()
}

fn show(user: &User, id: &str) -> Value {
    user.call("agent.show", json!({"agent": id})).unwrap()
}

fn agent(user: &User, id: &str) -> Value {
    show(user, id)["agent"].clone()
}

/// The data of the events `name` of the agent, the oldest first.
fn events(user: &User, id: &str, name: &str) -> Vec<Value> {
    let shown = show(user, id);
    let all = shown["events"].as_array().unwrap().iter();
    all.filter(|event| event["name"] == name)
        .map(|event| event["data"].clone())
        .collect()
}

fn ended(user: &User, id: &str) -> bool {
    !events(user, id, "agent.turn_ended").is_empty() && agent(user, id)["state"] == "idle"
}

fn advance(user: &User, ms: u64) -> u64 {
    let moved = user.call("test.advance", json!({"ms": ms})).unwrap();
    moved["now"].as_u64().unwrap()
}

/// The prompts OpenCode took that hold `text`.
fn prompts(user: &User, text: &str) -> usize {
    let received = user.provider_received("opencode");
    let sent = received
        .iter()
        .filter(|entry| entry["received"]["method"] == "session/prompt");
    sent.filter(|entry| {
        entry["received"]["params"]["prompt"]
            .to_string()
            .contains(text)
    })
    .count()
}

fn send(user: &User, id: &str, message: &str) {
    user.call("agent.send", json!({"agent": id, "message": message}))
        .unwrap();
}

/// Six minutes with no sign of it: past the five after which a silent turn is stuck.
fn not_replaced_when_silent(user: &User, id: &str) {
    advance(user, 6 * MINUTE);
    std::thread::sleep(Duration::from_millis(500));
    for name in ["agent.stuck", "agent.replaced", "agent.died"] {
        assert_eq!(events(user, id, name), Vec::<Value>::new(), "{name}");
    }
}

/// The notifications of the usage limits.
fn told(user: &User) -> Vec<Value> {
    let listed = user.call("notifications.list", json!({})).unwrap();
    let rows = listed["notifications"].as_array().unwrap().iter();
    rows.filter(|row| row["kind"] == "usage_limit")
        .cloned()
        .collect()
}

#[test]
fn a_limit_in_the_middle_of_a_turn_is_said_at_once_and_nothing_is_replaced() {
    let user = user();
    let id = started(&user, FREE, "work soon");

    eventually("the end of its turn", || ended(&user, &id));

    let said = events(&user, &id, "agent.provider_limit");
    assert_eq!(said.len(), 1, "{said:?}");
    assert_eq!(said[0]["message"], "Free usage exceeded, subscribe to Go");
    let turn = &events(&user, &id, "agent.turn_ended")[0];
    assert_eq!(
        turn["stop_reason"], "end_turn",
        "as another's limit ends it"
    );
    assert!(agent(&user, &id)["quota"].is_object(), "it waits");
    not_replaced_when_silent(&user, &id);
    assert_eq!(prompts(&user, ""), 1, "it is not asked again");
}

#[test]
fn a_limit_with_a_reset_goes_on_at_the_reset() {
    let user = user();
    let before = advance(&user, 0);
    let id = started(&user, FREE, "work soon");
    eventually("its wait", || agent(&user, &id)["quota"].is_object());

    let wait = agent(&user, &id)["quota"].clone();

    let reset = wait["reset_at"].as_u64().expect("a reset");
    let now = advance(&user, 0);
    assert!(
        reset >= before + 2 * HOUR && reset <= now + 2 * HOUR,
        "{wait}"
    );
    advance(&user, HOUR);
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(prompts(&user, "Your quota has reset"), 0, "not before");
    advance(&user, HOUR + 2 * MINUTE);
    eventually("it goes on", || prompts(&user, "Your quota has reset") == 1);
    eventually("it waits no more", || agent(&user, &id)["quota"].is_null());
}

#[test]
fn a_limit_without_a_reset_says_that_it_is_not_known_and_is_tried_later() {
    let user = user();
    let id = started(&user, FREE, "work unknown");
    eventually("its wait", || agent(&user, &id)["quota"].is_object());

    let wait = agent(&user, &id)["quota"].clone();

    assert_eq!(wait["reset_at"], Value::Null, "{wait}");
    assert_eq!(
        wait["again_at"],
        Value::Null,
        "a usage limit, not a refusal"
    );
    assert_eq!(wait["sentence"], "Free usage exceeded, subscribe to Go");
    advance(&user, 16 * MINUTE);
    eventually("a try", || prompts(&user, "may answer now") == 1);
    eventually("it waits no more", || agent(&user, &id)["quota"].is_null());
}

#[test]
fn a_limit_holds_the_sessions_of_its_model_alone() {
    let user = user();
    let id = started(&user, FREE, "work soon");
    eventually("its wait", || agent(&user, &id)["quota"].is_object());

    // Another model provider of the same OpenCode answers.
    let other = started(&user, PAID, "hello");

    eventually("the other's turn", || ended(&user, &other));
    assert!(agent(&user, &other)["quota"].is_null());
    assert!(agent(&user, &id)["quota"].is_object(), "it still holds");
    let rows = told(&user);
    assert_eq!(rows.len(), 1, "{rows:?}");
    let title = rows[0]["title"].as_str().unwrap();
    assert!(
        title.starts_with("OpenCode's usage limit of opencode/big-pickle is reached, it resets "),
        "{title}"
    );
}

#[test]
fn a_retry_that_succeeds_is_said_while_it_lasts_and_the_turn_goes_on() {
    let user = user();
    let id = started(&user, FREE, "work overloaded");

    eventually("the retry", || {
        !events(&user, &id, "agent.provider_wait").is_empty()
    });

    let said = &events(&user, &id, "agent.provider_wait")[0];
    assert_eq!(
        said["message"],
        "the provider is retrying (attempt 1): Provider is overloaded"
    );
    not_replaced_when_silent(&user, &id);
    std::fs::write(user.path("fake-opencode/release"), "").unwrap();
    eventually("the end of its turn", || ended(&user, &id));
    assert_eq!(events(&user, &id, "agent.message")[0]["text"], "Done.");
    assert!(events(&user, &id, "agent.provider_limit").is_empty());
    assert!(agent(&user, &id)["quota"].is_null());
}

#[test]
fn an_error_opencode_gives_up_on_is_said_in_its_words_and_the_session_goes_on() {
    let user = user();
    let id = started(&user, FREE, "work refused");

    eventually("the end of its turn", || ended(&user, &id));

    let said = events(&user, &id, "agent.provider_error");
    assert_eq!(said.len(), 1, "{said:?}");
    let words = said[0]["message"].as_str().unwrap();
    assert!(words.starts_with("The key "), "{words}");
    assert!(words.ends_with(" is refused"), "{words}");
    assert!(!words.contains("invented0"), "masked: {words}");
    assert!(events(&user, &id, "agent.failed").is_empty());
    send(&user, &id, "and now");
    eventually("its next turn", || {
        events(&user, &id, "agent.turn_ended").len() == 2
    });
}

#[test]
fn a_rate_limit_opencode_gives_up_on_holds_its_session_alone_a_few_minutes() {
    let user = user();
    let id = started(&user, FREE, "too many");

    eventually("its wait", || agent(&user, &id)["quota"].is_object());

    let said = events(&user, &id, "agent.provider_limit");
    assert_eq!(said[0]["message"], "Too many requests");
    assert!(agent(&user, &id)["quota"]["again_at"].is_u64());
    assert!(told(&user).is_empty(), "no usage limit");
    advance(&user, 4 * MINUTE);
    eventually("it tries again", || prompts(&user, "may answer now") == 1);
    eventually("it waits no more", || agent(&user, &id)["quota"].is_null());
}

#[test]
fn a_helper_at_its_limit_is_told_once_to_its_parent() {
    let user = user();
    let id = started(&user, PAID, "hello");
    eventually("its first turn", || ended(&user, &id));
    let received = user.provider_received("opencode");
    let opened = received
        .iter()
        .find(|entry| entry["received"]["method"] == "session/new")
        .unwrap();
    let server = &opened["received"]["params"]["mcpServers"][0];
    let headers = server["headers"].as_array().unwrap();
    let authorization = headers.iter().find(|h| h["name"] == "Authorization");
    let mcp = Mcp::initialize(
        server["url"].as_str().unwrap(),
        authorization.unwrap()["value"].as_str().unwrap(),
    );

    let launched = mcp.call(
        "agent_launch",
        json!({"kind": "child", "title": "Export", "brief": "work soon", "model": FREE}),
    );

    assert!(!launched.error, "{}", launched.text);
    let words = "reached its account's usage limit, which resets";
    eventually("its parent told", || prompts(&user, words) == 1);
    advance(&user, 30 * MINUTE);
    std::thread::sleep(Duration::from_millis(500));
    assert_eq!(prompts(&user, words), 1, "once");
    assert_eq!(prompts(&user, "work soon"), 1, "it is not asked again");
    assert_eq!(told(&user).len(), 1);
}

#[test]
fn a_bot_at_its_limit_waits_and_the_user_is_told_once() {
    let user = user();
    let made = user
        .call(
            "bot.create",
            json!({"name": "Ada", "look": {"colour": "#3b82f6"}, "mode": "full",
                "models": {"bot_provider": "opencode", "bot": FREE}}),
        )
        .unwrap();
    let id = made["bot"]["id"].as_str().unwrap().to_owned();

    user.call("bot.send", json!({"bot": id, "message": "work soon"}))
        .unwrap();

    eventually("its wait", || agent(&user, &id)["quota"].is_object());
    not_replaced_when_silent(&user, &id);
    assert_eq!(events(&user, &id, "agent.provider_limit").len(), 1);
    assert_eq!(told(&user).len(), 1);
    assert_eq!(prompts(&user, "work soon"), 1, "it is not asked again");
}
