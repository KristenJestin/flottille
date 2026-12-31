//! A bot's face outside the window (#2060): its look and the expression the window draws, as
//! data (`bot list --json`, `bot show --json`, `bot.state`), and its resting frame as an SVG or a
//! PNG drawn by the window's own geometry (`flottille bot face`). The agents are fake ACP agents,
//! in temporary XDG folders.

use crate::common;

use std::time::{Duration, Instant};

use common::User;
use common::mcp::{Mcp, server_of};
use flottille_core::store::now_ms;
use flottille_window::face::{Still, Style, Temper};
use serde_json::{Value, json};

/// What the bridge says of a turn its provider cut.
fn failure(category: &str, message: &str) -> Value {
    json!({"update": {"sessionUpdate": "session_info_update", "_meta": {"jetbrains": {"air":
        {"sessionFailure": {"severity": "error", "category": category, "message": message}}}}}})
}

fn user() -> User {
    let user = User::with_fake_agent().with_env("FLOTTILLE_BOT_BACK_MS", "1500");
    user.fake_script(json!({"turns": [
        {"when": "hello", "do": [
            {"mcp": {"tool": "tell", "arguments": {"text": "Hello from the bot."}}}]},
        {"when": "hold on", "do": [{"hold": "release"}, {"say": "Released."}]},
        {"when": "ponder", "do": [{"think": "Which file first?"}, {"hold": "thought"},
            {"say": "Reading the export."}, {"hold": "release"}, {"say": "Done."}]},
        {"when": "break", "do": [
            {"mcp": {"tool": "tell", "arguments": {"text": "On it."}}},
            failure("service", "The service is overloaded.")]},
        {"when": "spend", "do": [
            {"mcp": {"tool": "tell", "arguments": {"text": "On it."}}},
            failure("limit", &common::weekly_limit_ahead())]},
        // Its words say no reset: the windows of its account do.
        {"when": "drain", "do": [
            {"mcp": {"tool": "tell", "arguments": {"text": "On it."}}},
            {"update": {"sessionUpdate": "session_info_update", "_meta": {"flottille": {"limits": [
                {"minutes": 300, "used_percent": 100, "resets_at": now_ms() + 3_600_000},
                {"minutes": 10_080, "used_percent": 40, "resets_at": now_ms() + 90 * 3_600_000}]}}}},
            failure("limit", "You've hit your limit · resets whenever")]},
        {"when": "Fail for good.", "do": [], "error": "its session is broken"},
        {"when": "Fix the login.", "do": [{"hold": "release"}, {"say": "Fixed."}]},
        // A session that hands its work to a sub-agent and rests while it works.
        {"when": "Fix the signup.", "do": [
            {"mcp": {"tool": "agent_launch", "arguments": {"kind": "child", "title": "Tests",
                "brief": "Run the signup tests."}}},
            {"say": "Handed to a helper."}]},
        {"when": "Run the signup tests.", "do": [{"hold": "release"},
            {"mcp": {"tool": "report", "arguments": {"text": "Green."}}}, {"say": "Green."}]}
    ]}));
    user
}

/// [`user`], on a clock the test moves.
fn clocked() -> User {
    user().with_env("FLOTTILLE_TEST_CLOCK", "1")
}

fn project(user: &User) {
    let folder = user.path("work/app");
    user.git_init(&folder);
    std::fs::write(folder.join("README.md"), "app\n").unwrap();
    user.git(&folder, &["add", "."]);
    user.git(&folder, &["commit", "--quiet", "-m", "start"]);
    user.call("project.add", json!({"folder": folder, "name": "app"}))
        .unwrap();
}

fn eventually(what: &str, check: impl Fn() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(20);
    while !check() {
        assert!(Instant::now() < deadline, "{what} never happened");
        std::thread::sleep(Duration::from_millis(25));
    }
}

/// `flottille <args>`, which must succeed: its standard output.
fn ran(user: &User, args: &[&str]) -> Vec<u8> {
    let output = user.run(args);
    assert!(
        output.status.success(),
        "{args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    output.stdout
}

/// A bot made by `flottille bot create <name> <look…>`: its id.
fn bot(user: &User, name: &str, look: &[&str]) -> String {
    let made: Value = serde_json::from_slice(&ran(
        user,
        &[&["bot", "create", name, "--json"], look].concat(),
    ))
    .unwrap();
    made["bot"]["id"].as_str().unwrap().to_owned()
}

/// The bot `id` as `flottille bot list --json` gives it.
fn listed(user: &User, id: &str) -> Value {
    let listed: Value = serde_json::from_slice(&ran(user, &["bot", "list", "--json"])).unwrap();
    listed["bots"]
        .as_array()
        .unwrap()
        .iter()
        .find(|bot| bot["id"] == id)
        .cloned()
        .unwrap_or_else(|| panic!("{id} is not listed: {listed}"))
}

fn expression(user: &User, id: &str) -> String {
    listed(user, id)["expression"]
        .as_str()
        .unwrap_or_default()
        .to_owned()
}

/// The user saw what the bot `id` told them.
fn sees(user: &User, id: &str) {
    user.call("notifications.read", json!({"session": id}))
        .unwrap();
}

/// Until the bot `id` is awake, the user seeing what it tells them meanwhile.
fn awake(user: &User, id: &str) {
    eventually("the bot awake", || {
        sees(user, id);
        listed(user, id)["state"] == "at_rest" && expression(user, id) == "awake"
    });
}

/// The bot `id` once it answered its first message, which the user saw: its MCP session.
fn talked_to(user: &User, id: &str) -> Mcp {
    let opened = user.received_requests("session/new").len();
    user.call("bot.send", json!({"bot": id, "message": "hello"}))
        .unwrap();
    let (url, authorization) = server_of(user, opened);
    eventually("the bot's answer", || {
        user.call("bot.show", json!({"bot": id})).unwrap()["bot"]["state"] == "at_rest"
            && user.call("agent.show", json!({"agent": id})).unwrap()["events"]
                .as_array()
                .unwrap()
                .iter()
                .any(|event| event["name"] == "agent.told")
    });
    awake(user, id);
    Mcp::initialize(&url, &authorization)
}

/// The numbers of the path `id` of an SVG, as pairs.
fn path_points(svg: &str, id: &str) -> Vec<[f64; 2]> {
    let start = svg
        .find(&format!("id=\"{id}\""))
        .unwrap_or_else(|| panic!("no path {id} in {svg}"));
    let tag = &svg[svg[..start].rfind('<').unwrap()..];
    let tag = &tag[..tag.find('>').unwrap()];
    let d = tag.split(" d=\"").nth(1).unwrap();
    let d = &d[..d.find('"').unwrap()];
    let numbers: Vec<f64> = d
        .split(|c: char| c.is_ascii_alphabetic() || c == ' ' || c == ',')
        .filter(|word| !word.is_empty())
        .map(|word| word.parse().unwrap())
        .collect();
    numbers.chunks(2).map(|p| [p[0], p[1]]).collect()
}

fn assert_same_outline(ours: &[[f64; 2]], window: &[[f64; 2]], what: &str) {
    assert_eq!(ours.len(), window.len(), "{what}: its number of points");
    for (a, b) in ours.iter().zip(window) {
        assert!(
            (a[0] - b[0]).abs() < 1e-3 && (a[1] - b[1]).abs() < 1e-3,
            "{what}: {a:?}, the window draws {b:?}"
        );
    }
}

#[test]
fn bot_list_json_gives_a_faces_head_colour_and_mouth_and_each_looks_kind() {
    let user = user();
    project(&user);
    let face = bot(&user, "Ada", &["--look", "face:dome:teal:mouth"]);
    let plain = bot(&user, "Bo", &["--look", "face:cloud:purple"]);
    let colour = bot(&user, "Cy", &["--colour", "#3b82f6"]);
    let icon = bot(&user, "Di", &["--icon", "terminal"]);

    assert_eq!(
        listed(&user, &face)["appearance"],
        json!({"kind": "face", "head": "dome", "colour": "teal", "mouth": true,
                "eyes": "round", "top": "none", "mark": "none", "temper": "calm"})
    );
    // A face without a mouth says so: nothing is left to guess.
    assert_eq!(
        listed(&user, &plain)["appearance"],
        json!({"kind": "face", "head": "cloud", "colour": "purple", "mouth": false,
                "eyes": "round", "top": "none", "mark": "none", "temper": "calm"})
    );
    assert_eq!(
        listed(&user, &colour)["appearance"],
        json!({"kind": "colour", "colour": "#3b82f6"})
    );
    assert_eq!(
        listed(&user, &icon)["appearance"],
        json!({"kind": "icon", "icon": "terminal", "colour": null})
    );
    let shown: Value =
        serde_json::from_slice(&ran(&user, &["bot", "show", "Ada", "--json"])).unwrap();
    assert_eq!(
        shown["bot"]["appearance"],
        listed(&user, &face)["appearance"]
    );
    assert_eq!(shown["bot"]["expression"], "awake");
}

#[test]
fn a_bot_at_rest_shows_awake() {
    let user = user();
    project(&user);
    let id = bot(&user, "Ada", &["--look", "face:dome:teal"]);
    talked_to(&user, &id);

    assert_eq!(listed(&user, &id)["state"], "at_rest");
    assert_eq!(expression(&user, &id), "awake");
}

#[test]
fn a_bot_in_a_turn_shows_busy() {
    let user = user();
    project(&user);
    let id = bot(&user, "Ada", &["--look", "face:dome:teal"]);
    talked_to(&user, &id);

    user.call("bot.send", json!({"bot": id, "message": "hold on"}))
        .unwrap();
    eventually("the bot in a turn", || {
        listed(&user, &id)["state"] == "working"
    });
    assert_eq!(expression(&user, &id), "busy");

    std::fs::write(user.path("fake").join("release"), "").unwrap();
    awake(&user, &id);
}

/// The `expression` of each `bot.state` said of the bot `id`, from the first event on, until
/// `last` is said after `first`.
fn said_until(user: &User, id: &str, first: &str, last: &str) -> Vec<String> {
    let began = std::cell::Cell::new(false);
    let watch = user.watch(&["--after", "0"]);
    let events = watch.until(|event| {
        let said = match event["name"] == "bot.state" && event["data"]["bot"] == id {
            true => event["data"]["expression"].as_str().unwrap_or_default(),
            false => "",
        };
        began.set(began.get() || said == first);
        began.get() && said == last
    });
    events
        .into_iter()
        .filter(|event| event["name"] == "bot.state" && event["data"]["bot"] == id)
        .filter_map(|event| event["data"]["expression"].as_str().map(str::to_owned))
        .collect()
}

#[test]
fn a_bot_that_thinks_in_its_turn_is_busy_all_along() {
    let user = user();
    project(&user);
    let id = bot(&user, "Ada", &["--look", "face:dome:teal"]);
    talked_to(&user, &id);
    user.call("bot.send", json!({"bot": id, "message": "ponder"}))
        .unwrap();
    eventually("the bot in its turn", || expression(&user, &id) == "busy");
    std::fs::write(user.path("fake").join("thought"), "").unwrap();
    std::fs::write(user.path("fake").join("release"), "").unwrap();
    awake(&user, &id);
    let said = said_until(&user, &id, "busy", "awake");
    assert!(!said.iter().any(|said| said == "thinking"), "{said:?}");
}

/// The bot tells the user something, its turn over.
fn tells(mcp: &Mcp, text: &str) {
    let told = mcp.call("tell", json!({"text": text}));
    assert!(!told.error, "{}", told.text);
}

#[test]
fn a_bot_is_listed_with_the_last_thing_it_said_to_the_user() {
    let user = user();
    project(&user);
    let id = bot(&user, "Ada", &["--look", "face:dome:teal"]);
    assert_eq!(listed(&user, &id)["last"], Value::Null, "it said nothing");
    let mcp = talked_to(&user, &id);
    assert_eq!(listed(&user, &id)["last"]["text"], "Hello from the bot.");

    // The Markdown reduced to its words, on one line, cut at a word.
    let long = format!(
        "**Merged**: `export.rs`.\n\n- {}",
        "one more line ".repeat(40)
    );
    tells(&mcp, &long);
    let last = listed(&user, &id)["last"].clone();
    let text = last["text"].as_str().unwrap();
    assert!(
        text.starts_with("Merged: export.rs. one more line"),
        "{text}"
    );
    assert!(text.ends_with('…') && text.chars().count() <= 120, "{text}");
    assert!(last["at"].as_u64().is_some_and(|at| at > 0), "{last}");
    said_state_until(&user, &id, |data| data["last"] == last);

    // Seen, it stays the last thing said.
    sees(&user, &id);
    awake(&user, &id);
    assert_eq!(listed(&user, &id)["last"]["text"], text);

    // A question of its is said as its message is.
    let asked = mcp.call("ask", json!({"question": "Do people still need it?"}));
    assert!(!asked.error, "{}", asked.text);
    eventually("its question", || {
        listed(&user, &id)["last"]["text"] == "Do people still need it?"
    });
}

#[test]
fn a_bot_whose_message_the_user_has_not_seen_shows_unread_until_it_is() {
    let user = user();
    project(&user);
    let id = bot(&user, "Ada", &["--look", "face:dome:teal"]);
    let mcp = talked_to(&user, &id);
    assert_eq!(listed(&user, &id)["unread_since"], Value::Null);

    tells(&mcp, "The export is merged.");
    eventually("unread", || expression(&user, &id) == "unread");
    let shown = listed(&user, &id);
    assert_eq!(shown["state"], "at_rest");
    let rows = user.call("notifications.list", json!({})).unwrap();
    let row = rows["notifications"].as_array().unwrap().last().unwrap();
    assert_eq!(shown["unread_since"], row["at"], "{shown}");

    // Its own turn is over it, and it is back after.
    user.call("bot.send", json!({"bot": id, "message": "hold on"}))
        .unwrap();
    eventually("busy", || expression(&user, &id) == "busy");
    std::fs::write(user.path("fake").join("release"), "").unwrap();
    eventually("unread again", || expression(&user, &id) == "unread");

    user.call("notifications.read", json!({"session": id}))
        .unwrap();
    awake(&user, &id);
    // Each said to the clients.
    said_until(&user, &id, "unread", "awake");
}

/// The bot `id` in a turn that holds until `release`: busy.
fn in_a_turn(user: &User, id: &str) {
    user.call("bot.send", json!({"bot": id, "message": "hold on"}))
        .unwrap();
    eventually("the bot in its turn", || {
        listed(user, id)["state"] == "working" && expression(user, id) == "busy"
    });
}

/// When the newest message the bots told the user came.
fn newest_told(user: &User) -> Value {
    let rows = user.call("notifications.list", json!({})).unwrap();
    rows["notifications"].as_array().unwrap().last().unwrap()["at"].clone()
}

/// Each `bot.state` said of the bot `id` from the first event on, until `done` accepts one.
fn said_state_until(user: &User, id: &str, done: impl Fn(&Value) -> bool) -> Vec<Value> {
    let watch = user.watch(&["--after", "0"]);
    let events = watch.until(|event| {
        event["name"] == "bot.state" && event["data"]["bot"] == id && done(&event["data"])
    });
    states_of(events, id)
}

/// Every `bot.state` said of the bot `id` from the first event on, the daemon at rest.
fn states_said(user: &User, id: &str) -> Vec<Value> {
    let watch = user.watch(&["--after", "0"]);
    states_of(watch.within(Duration::from_secs(1)), id)
}

fn states_of(events: Vec<Value>, id: &str) -> Vec<Value> {
    events
        .into_iter()
        .filter(|event| event["name"] == "bot.state" && event["data"]["bot"] == id)
        .map(|event| event["data"].clone())
        .collect()
}

#[test]
fn a_message_told_in_the_middle_of_a_turn_is_said_at_once() {
    let user = user();
    project(&user);
    let id = bot(&user, "Ada", &["--look", "face:dome:teal"]);
    let mcp = talked_to(&user, &id);
    in_a_turn(&user, &id);
    assert_eq!(listed(&user, &id)["unread_since"], Value::Null);

    tells(&mcp, "The export is merged.");
    eventually("its message said in its turn", || {
        listed(&user, &id)["unread_since"].is_number()
    });
    let at = newest_told(&user);
    // The list, `bot.show` and the event say the same, the turn not over.
    let listed = listed(&user, &id);
    assert_eq!(listed["state"], "working", "{listed}");
    assert_eq!(listed["expression"], "busy", "{listed}");
    assert_eq!(listed["unread_since"], at, "{listed}");
    let shown = user.call("bot.show", json!({"bot": id})).unwrap();
    assert_eq!(shown["bot"]["state"], "working", "{shown}");
    assert_eq!(shown["bot"]["expression"], "busy", "{shown}");
    assert_eq!(shown["bot"]["unread_since"], at, "{shown}");
    let said = said_state_until(&user, &id, |data| data["unread_since"] == at);
    let last = said.last().unwrap();
    assert_eq!(
        (&last["state"], &last["expression"]),
        (&json!("working"), &json!("busy"))
    );

    std::fs::write(user.path("fake").join("release"), "").unwrap();
    awake(&user, &id);
}

#[test]
fn a_new_turn_keeps_the_message_unread() {
    let user = user();
    project(&user);
    let id = bot(&user, "Ada", &["--look", "face:dome:teal"]);
    let mcp = talked_to(&user, &id);
    tells(&mcp, "The export is merged.");
    eventually("unread", || expression(&user, &id) == "unread");
    let at = listed(&user, &id)["unread_since"].clone();
    assert!(at.is_number(), "{at}");

    in_a_turn(&user, &id);
    let busy = listed(&user, &id);
    assert_eq!(busy["unread_since"], at, "{busy}");
    let said = said_state_until(&user, &id, |data| {
        data["expression"] == "busy" && data["unread_since"] == at
    });
    assert_eq!(said.last().unwrap()["unread_since"], at, "{said:?}");

    // The turn over, its own answer is the newest message: the time never goes back.
    std::fs::write(user.path("fake").join("release"), "").unwrap();
    eventually("unread again", || expression(&user, &id) == "unread");
    let over = listed(&user, &id)["unread_since"].as_u64().unwrap();
    assert!(over >= at.as_u64().unwrap(), "{over} before {at}");
    sees(&user, &id);
    awake(&user, &id);
}

#[test]
fn a_message_seen_in_the_middle_of_a_turn_is_said_at_once() {
    let user = user();
    project(&user);
    let id = bot(&user, "Ada", &["--look", "face:dome:teal"]);
    let mcp = talked_to(&user, &id);
    in_a_turn(&user, &id);
    tells(&mcp, "The export is merged.");
    eventually("its message said in its turn", || {
        listed(&user, &id)["unread_since"].is_number()
    });

    let at = newest_told(&user);
    said_state_until(&user, &id, |data| data["unread_since"] == at);
    sees(&user, &id);
    eventually("its message seen, the turn not over", || {
        let bot = listed(&user, &id);
        bot["unread_since"].is_null() && bot["state"] == "working" && bot["expression"] == "busy"
    });
    // Said to the clients: its message, then its message seen, the bot busy all along.
    let said = states_said(&user, &id);
    let told = said.iter().rposition(|data| data["unread_since"] == at);
    assert!(
        told.is_some_and(|told| said[told + 1..].iter().any(|data| {
            data["state"] == "working"
                && data["expression"] == "busy"
                && data["unread_since"].is_null()
        })),
        "{said:?}"
    );

    std::fs::write(user.path("fake").join("release"), "").unwrap();
    awake(&user, &id);
}

#[test]
fn a_message_told_while_the_user_is_on_the_bots_page_is_never_said_unread() {
    let user = user();
    project(&user);
    let id = bot(&user, "Ada", &["--look", "face:dome:teal"]);
    // The page in front, the user at it.
    let _window = common::desktop::Window::open(&user, true, Some(&id));
    let mcp = talked_to(&user, &id);
    assert_eq!(listed(&user, &id)["unread_since"], Value::Null);

    // At rest.
    tells(&mcp, "The export is merged.");
    let rows = user.call("notifications.list", json!({})).unwrap();
    let row = rows["notifications"].as_array().unwrap().last().unwrap();
    assert!(row["read_at"].is_number(), "{row}");
    assert_eq!(listed(&user, &id)["unread_since"], Value::Null);
    assert_eq!(expression(&user, &id), "awake");

    // In a turn.
    in_a_turn(&user, &id);
    tells(&mcp, "The export is merged again.");
    let rows = user.call("notifications.list", json!({})).unwrap();
    let row = rows["notifications"].as_array().unwrap().last().unwrap();
    assert!(row["read_at"].is_number(), "{row}");
    assert_eq!(listed(&user, &id)["unread_since"], Value::Null);
    std::fs::write(user.path("fake").join("release"), "").unwrap();
    eventually("awake", || {
        listed(&user, &id)["state"] == "at_rest" && expression(&user, &id) == "awake"
    });

    // Nothing said to a client was ever unread, from the first event on.
    let said = states_said(&user, &id);
    assert!(
        said.iter().any(|data| data["expression"] == "busy"),
        "{said:?}"
    );
    for data in &said {
        assert!(data["unread_since"].is_null(), "{said:?}");
        assert_ne!(data["expression"], "unread", "{said:?}");
    }
}

#[test]
fn a_bot_at_rest_for_ten_minutes_dozes_and_wakes_with_a_message() {
    let user = clocked();
    project(&user);
    let id = bot(&user, "Ada", &["--look", "face:dome:teal"]);
    talked_to(&user, &id);
    assert_eq!(expression(&user, &id), "awake");

    user.call("test.advance", json!({"ms": 9 * 60_000}))
        .unwrap();
    assert_eq!(expression(&user, &id), "awake");
    user.call("test.advance", json!({"ms": 2 * 60_000}))
        .unwrap();
    // Said by the daemon, with nobody asking.
    said_until(&user, &id, "awake", "asleep");
    assert_eq!(expression(&user, &id), "asleep");

    user.call("bot.send", json!({"bot": id, "message": "hold on"}))
        .unwrap();
    eventually("busy", || expression(&user, &id) == "busy");
    std::fs::write(user.path("fake").join("release"), "").unwrap();
    awake(&user, &id);
}

#[test]
fn a_bot_whose_turn_failed_or_whose_limit_is_reached_shows_it_until_it_works_again() {
    let user = clocked();
    project(&user);
    let id = bot(&user, "Ada", &["--look", "face:dome:teal"]);
    talked_to(&user, &id);

    for (message, shows) in [("break", "error"), ("spend", "blocked")] {
        user.call("bot.send", json!({"bot": id, "message": message}))
            .unwrap();
        eventually(shows, || {
            listed(&user, &id)["state"] == "at_rest" && expression(&user, &id) == shows
        });
        user.call("bot.send", json!({"bot": id, "message": "hello"}))
            .unwrap();
        awake(&user, &id);
    }
}

/// The reactions said of the bot `id` within `time`, each with when.
fn reactions(user: &User, id: &str, time: Duration) -> Vec<(String, u64)> {
    let watch = user.watch(&["--after", "0"]);
    watch
        .within(time)
        .iter()
        .filter(|event| event["name"] == "bot.reaction" && event["data"]["bot"] == id)
        .map(|event| {
            let said = event["data"]["reaction"].as_str().unwrap().to_owned();
            (said, event["at"].as_u64().unwrap())
        })
        .collect()
}

/// The bot closes the task `title`, with its proof.
fn closes(mcp: &Mcp, title: &str) {
    let done = mcp.call(
        "bot_task",
        json!({"action": "update", "task": task(mcp, title), "state": "done",
            "proof": "https://forge.example/app/pull/7"}),
    );
    assert!(!done.error, "{}", done.text);
}

#[test]
fn reactions_are_thirty_seconds_apart() {
    // Two seconds stand for the thirty.
    assert_eq!(flottille_core::bot::REACTIONS_APART_MS, 30_000);
    let user = user().with_env("FLOTTILLE_REACTIONS_APART_MS", "2000");
    project(&user);
    let id = bot(&user, "Ada", &["--look", "face:dome:teal"]);
    let mcp = talked_to(&user, &id);
    for title in ["Fix the login", "Fix the export", "Fix the signup"] {
        closes(&mcp, title);
    }
    let said = reactions(&user, &id, Duration::from_secs(5));
    let [(first, at), (last, then)] = &said[..] else {
        panic!("the first at once, the last of the others after: {said:?}")
    };
    assert_eq!((first.as_str(), last.as_str()), ("done", "done"));
    assert!(then - at >= 1900, "{said:?}");
}

#[test]
fn no_reaction_plays_over_a_bot_that_asks() {
    let user = user();
    project(&user);
    let id = bot(&user, "Ada", &["--look", "face:dome:teal"]);
    let mcp = talked_to(&user, &id);
    let asked = mcp.call("ask", json!({"question": "Merge now?"}));
    assert!(!asked.error, "{}", asked.text);
    eventually("asking", || expression(&user, &id) == "asking");
    closes(&mcp, "Fix the login");
    let said = reactions(&user, &id, Duration::from_secs(2));
    assert!(said.is_empty(), "{said:?}");
}

#[test]
fn a_long_turn_that_ends_well_is_a_reaction_and_a_short_one_is_none() {
    let user = clocked();
    project(&user);
    let id = bot(&user, "Ada", &["--look", "face:dome:teal"]);
    talked_to(&user, &id);
    user.call("bot.send", json!({"bot": id, "message": "hold on"}))
        .unwrap();
    eventually("busy", || expression(&user, &id) == "busy");
    user.call("test.advance", json!({"ms": 3 * 60_000}))
        .unwrap();
    std::fs::write(user.path("fake").join("release"), "").unwrap();
    eventually("at rest", || listed(&user, &id)["state"] == "at_rest");
    let said = reactions(&user, &id, Duration::from_secs(2));
    assert_eq!(said.len(), 1, "of the long turn alone: {said:?}");
    assert_eq!(said[0].0, "done");
}

#[test]
fn a_command_that_fails_inside_a_call_is_no_reaction_and_one_it_waits_for_is() {
    let user = user();
    project(&user);
    let app = user.path("work/app");
    for (name, body) in [("nothing", "exit 1"), ("slow", "sleep 2; exit 3")] {
        let file = app.join(name);
        std::fs::write(&file, format!("#!/bin/sh\n{body}\n")).unwrap();
        let mode = std::os::unix::fs::PermissionsExt::from_mode(0o755);
        std::fs::set_permissions(&file, mode).unwrap();
    }
    let (id, mcp) = face_bot_in(&user, "full");
    let run = |line: &str| {
        let args = json!({"line": line, "project": "app", "timeout": 1});
        mcp.call("run", args).text
    };

    // As a search that finds nothing: the call's answer says it.
    let answer = run("./nothing");
    assert!(answer.contains('1'), "{answer}");
    let said = reactions(&user, &id, Duration::from_secs(2));
    assert!(said.is_empty(), "{said:?} for {answer}");

    // Left in the background, its end is waited for.
    let answer = run("./slow");
    let watch = user.watch(&["--after", "0"]);
    let said = watch.until(|event| event["name"] == "bot.reaction");
    let said = &said.last().unwrap()["data"];
    assert_eq!(said["reaction"], "error", "{said} for {answer}");
}

#[test]
fn a_bot_at_its_limit_is_blocked_until_its_reset() {
    let user = clocked();
    project(&user);
    let id = bot(&user, "Ada", &["--look", "face:dome:teal"]);
    talked_to(&user, &id);
    user.call("bot.send", json!({"bot": id, "message": "spend"}))
        .unwrap();
    eventually("blocked", || {
        sees(&user, &id);
        expression(&user, &id) == "blocked"
    });
    // Its reset is within a day.
    user.call("test.advance", json!({"ms": 25 * 3_600_000_u64}))
        .unwrap();
    eventually("no longer blocked past its reset", || {
        expression(&user, &id) != "blocked"
    });
}

#[test]
fn a_bot_whose_limit_says_no_reset_is_blocked_until_the_one_its_provider_gives() {
    let user = clocked();
    project(&user);
    let id = bot(&user, "Ada", &["--look", "face:dome:teal"]);
    talked_to(&user, &id);
    user.call("bot.send", json!({"bot": id, "message": "drain"}))
        .unwrap();
    eventually("blocked", || {
        sees(&user, &id);
        expression(&user, &id) == "blocked"
    });
    user.call("test.advance", json!({"ms": 30 * 60_000}))
        .unwrap();
    assert_eq!(expression(&user, &id), "blocked", "half an hour in");
    user.call("test.advance", json!({"ms": 40 * 60_000}))
        .unwrap();
    // Said with nobody asking.
    said_until(&user, &id, "blocked", "awake");
}

#[test]
fn a_session_it_launched_that_fails_is_a_reaction() {
    let user = user();
    project(&user);
    let (id, mcp) = face_bot_in(&user, "full");
    let answer = launch(&mcp, "Broken", "Fail for good.");
    assert!(!answer.error, "{}", answer.text);
    let watch = user.watch(&["--after", "0"]);
    let said = watch.until(|event| event["name"] == "bot.reaction");
    let said = &said.last().unwrap()["data"];
    assert_eq!(said["bot"], id.as_str());
    assert_eq!(said["reaction"], "error");
}

/// The bot Ada with a face, in `mode`, once it answered: its id and its MCP session.
fn face_bot_in(user: &User, mode: &str) -> (String, Mcp) {
    let made = user
        .call(
            "bot.create",
            json!({"name": "Ada", "look": {"face": {"head": "dome", "colour": "teal"}},
                "mode": mode}),
        )
        .unwrap();
    let id = made["bot"]["id"].as_str().unwrap().to_owned();
    let mcp = talked_to(user, &id);
    (id, mcp)
}

/// The bot's task `title`, which a launch serves: its number.
fn task(mcp: &Mcp, title: &str) -> u64 {
    let added = mcp.call("bot_task", json!({"action": "add", "title": title}));
    assert!(!added.error, "{}", added.text);
    added.text["Task ".len()..]
        .split_whitespace()
        .next()
        .unwrap()
        .parse()
        .unwrap()
}

/// The bot launches the session `title` that leads `brief`, for a task of its.
fn launch(mcp: &Mcp, title: &str, brief: &str) -> common::mcp::Answer {
    let task = task(mcp, title);
    mcp.call(
        "agent_launch",
        json!({"kind": "led", "task": task, "title": title, "brief": brief}),
    )
}

#[test]
fn a_bot_whose_request_waits_for_the_user_after_its_turn_shows_asking() {
    let user = user();
    project(&user);
    let (id, mcp) = face_bot_in(&user, "ask");
    assert_eq!(expression(&user, &id), "awake");

    // In Ask, its launch is held for the user, its turn long over: asking.
    let held = launch(&mcp, "Login", "Fix the login.");
    assert!(held.text.starts_with("Waiting for"), "{}", held.text);
    eventually("asking while its request waits", || {
        expression(&user, &id) == "asking"
    });
    assert_eq!(listed(&user, &id)["state"], "at_rest");

    // Allowed: no longer asking, waiting while the session it launched works.
    let pending = user.call("approval.list", json!({})).unwrap()["requests"][0]["number"].clone();
    user.call("approval.approve", json!({"number": pending}))
        .unwrap();
    eventually("waiting once allowed, its session working", || {
        expression(&user, &id) == "waiting"
    });
    std::fs::write(user.path("fake").join("release"), "").unwrap();
    awake(&user, &id);
}

#[test]
fn a_bot_whose_session_rests_while_its_sub_agent_works_shows_waiting() {
    let user = user();
    project(&user);
    let (id, mcp) = face_bot_in(&user, "full");
    let answer = launch(&mcp, "Signup", "Fix the signup.");
    assert!(!answer.error, "{}", answer.text);

    // The session handed its work to a sub-agent (held until `release`) and rests: its tree
    // works, the bot waits.
    let session_state = |user: &User| {
        user.call("agent.list", json!({})).unwrap()["agents"]
            .as_array()
            .unwrap()
            .iter()
            .find(|agent| agent["title"] == "Signup")
            .map(|agent| agent["state"].as_str().unwrap_or_default().to_owned())
    };
    eventually(
        "the session at rest, the bot waiting for its sub-agent",
        || session_state(&user).as_deref() == Some("idle") && expression(&user, &id) == "waiting",
    );
    assert_eq!(listed(&user, &id)["state"], "at_rest");

    std::fs::write(user.path("fake").join("release"), "").unwrap();
    awake(&user, &id);
}

#[test]
fn a_bot_at_rest_while_a_session_it_launched_works_shows_waiting() {
    let user = user();
    project(&user);
    let (id, mcp) = face_bot_in(&user, "full");
    let answer = launch(&mcp, "Login", "Fix the login.");
    assert!(!answer.error, "{}", answer.text);

    // Its session works, the bot at rest: waiting, as the daemon says it to every client.
    eventually("the bot waiting while its session works", || {
        expression(&user, &id) == "waiting"
    });
    assert_eq!(listed(&user, &id)["state"], "at_rest");

    std::fs::write(user.path("fake").join("release"), "").unwrap();
    awake(&user, &id);
}

#[test]
fn a_bot_whose_process_died_shows_error_until_it_is_back() {
    let user = user();
    project(&user);
    let id = bot(&user, "Ada", &["--look", "face:dome:teal"]);
    talked_to(&user, &id);
    let pid = user
        .received()
        .iter()
        .rev()
        .find(|record| record["started"] == true)
        .and_then(|record| record["pid"].as_i64())
        .unwrap();

    unsafe { libc::kill(pid as i32, libc::SIGKILL) };

    eventually("the bot offline", || {
        listed(&user, &id)["state"] == "offline"
    });
    assert_eq!(expression(&user, &id), "error");
    awake(&user, &id);
}

#[test]
fn a_bot_whose_process_does_not_run_at_rest_is_awake_never_offline() {
    let user = user();
    project(&user);
    let id = bot(&user, "Ada", &["--look", "face:dome:teal"]);
    // Made and never written to: no process yet.
    assert_eq!(expression(&user, &id), "awake");
    talked_to(&user, &id);
    // Flottille started again: none either.
    assert!(user.run(&["daemon", "stop"]).status.success());
    assert_eq!(expression(&user, &id), "awake");
    assert_eq!(listed(&user, &id)["state"], "at_rest");
}

#[test]
fn a_bot_whose_question_waits_for_the_user_shows_asking() {
    let user = user();
    project(&user);
    let id = bot(&user, "Ada", &["--look", "face:dome:teal"]);
    let mcp = talked_to(&user, &id);

    let asked = mcp.call("ask", json!({"question": "Merge now?"}));
    assert!(!asked.error, "{}", asked.text);

    eventually("the bot asking", || expression(&user, &id) == "asking");
    assert_eq!(listed(&user, &id)["state"], "at_rest");
}

#[test]
fn a_change_of_expression_is_a_bot_state_event_that_says_it() {
    let user = user();
    project(&user);
    let id = bot(&user, "Ada", &["--look", "face:dome:teal"]);
    let mcp = talked_to(&user, &id);

    // The state does not change: the expression does, and the event says it.
    let asked = mcp.call("ask", json!({"question": "Merge now?"}));
    assert!(!asked.error, "{}", asked.text);

    // From the first event: what the bot said is stored, whenever the watch starts.
    let watch = user.watch(&["--after", "0"]);
    let said: Vec<Value> = watch
        .until(|event| {
            event["name"] == "bot.state"
                && event["data"]["bot"] == id
                && event["data"]["expression"] == "asking"
        })
        .into_iter()
        .filter(|event| event["name"] == "bot.state" && event["data"]["bot"] == id)
        .map(|event| event["data"].clone())
        .collect();
    let [.., before, asking] = &said[..] else {
        panic!("{said:?}")
    };
    assert_eq!(
        (&before["state"], &before["expression"]),
        (&json!("at_rest"), &json!("awake")),
        "{said:?}"
    );
    assert_eq!(asking["state"], "at_rest", "{said:?}");
}

#[test]
fn bot_face_svg_draws_the_windows_head_and_eyes_for_that_frame() {
    let user = user();
    project(&user);
    bot(&user, "Ada", &["--look", "face:dome:teal:mouth"]);

    let svg =
        String::from_utf8(ran(&user, &["bot", "face", "Ada", "--svg", "--size", "40"])).unwrap();

    assert!(svg.starts_with("<svg "), "{svg}");
    assert!(svg.trim_end().ends_with("</svg>"), "{svg}");
    assert!(
        svg.contains("width=\"40\"") && svg.contains("height=\"40\""),
        "{svg}"
    );
    let style = Style {
        temper: Some(Temper::Calm),
        ..Style::default()
    };
    let window = Still::named_dressed("dome", "teal", "awake", 40, true, style).unwrap();
    assert_same_outline(&path_points(&svg, "head"), &window.head, "the head");
    assert_same_outline(&path_points(&svg, "eye-0"), &window.eyes[0], "the left eye");
    assert_same_outline(
        &path_points(&svg, "eye-1"),
        &window.eyes[1],
        "the right eye",
    );
    assert_same_outline(&path_points(&svg, "mouth"), &window.mouth, "the mouth");
    // Teal, the window's shade of it.
    assert!(svg.contains("fill=\"#39c5bb\""), "{svg}");
}

#[test]
fn bot_face_draws_a_free_colour_in_the_rules_shade() {
    let user = user();
    project(&user);
    bot(&user, "Ada", &["--look", "face:egg:#1a1a2e"]);

    let svg =
        String::from_utf8(ran(&user, &["bot", "face", "Ada", "--svg", "--size", "40"])).unwrap();

    // #1a1a2e is too dark for the eyes: the rule lifts it, its hue kept.
    assert!(!svg.contains("fill=\"#1a1a2e\""), "{svg}");
    assert!(svg.contains("fill=\"#535393\""), "{svg}");
}

#[test]
fn bot_face_draws_at_22_and_at_128_each_with_its_own_detail() {
    let user = user();
    project(&user);
    bot(&user, "Ada", &["--look", "face:cloud:purple"]);

    let small = String::from_utf8(ran(&user, &["bot", "face", "Ada", "--size", "22"])).unwrap();
    let large = String::from_utf8(ran(&user, &["bot", "face", "Ada", "--size", "128"])).unwrap();

    assert!(small.contains("width=\"22\""), "{small}");
    assert!(large.contains("width=\"128\""), "{large}");
    // One glint an eye, whatever the size.
    let glints = |svg: &str| svg.matches("id=\"glint-").count();
    assert_eq!(glints(&small), 2, "{small}");
    assert_eq!(glints(&large), 2, "{large}");
}

#[test]
fn bot_face_png_is_a_picture_of_the_asked_size() {
    let user = user();
    project(&user);
    bot(&user, "Ada", &["--look", "face:pill:orange"]);

    let png = ran(&user, &["bot", "face", "Ada", "--png", "--size", "64"]);

    let picture = image::load_from_memory_with_format(&png, image::ImageFormat::Png)
        .unwrap()
        .to_rgba8();
    assert_eq!(picture.dimensions(), (64, 64));
    // The head's orange at its middle, below the eyes; the corners clear.
    let [r, g, b, a] = picture.get_pixel(32, 50).0;
    assert!(
        a > 250 && r > 200 && g > 100 && b < 100,
        "{:?}",
        [r, g, b, a]
    );
    assert_eq!(picture.get_pixel(0, 0).0[3], 0);
}

#[test]
fn bot_face_draws_the_expression_asked_and_refuses_one_it_does_not_know() {
    let user = user();
    project(&user);
    bot(&user, "Ada", &["--look", "face:dome:teal"]);

    let asleep = String::from_utf8(ran(
        &user,
        &[
            "bot",
            "face",
            "Ada",
            "--size",
            "40",
            "--expression",
            "asleep",
        ],
    ))
    .unwrap();
    let window = Still::named("dome", "teal", "asleep", 40, false).unwrap();
    assert_same_outline(
        &path_points(&asleep, "eye-0"),
        &window.eyes[0],
        "an asleep eye",
    );

    let refused = user.run(&["bot", "face", "Ada", "--expression", "grumpy"]);
    assert!(!refused.status.success());
    let said = String::from_utf8_lossy(&refused.stderr);
    assert!(said.contains("grumpy") && said.contains("unread"), "{said}");
}

#[test]
fn bot_face_draws_each_of_the_three_sailors_with_no_bot_and_no_daemon() {
    let user = user();
    let mut drawn = Vec::new();
    for look in ["deckhand", "sea-dog", "dandy"] {
        let svg = String::from_utf8(ran(&user, &["bot", "face", "--look", look])).unwrap();
        // All it wears is in it: what is on its head and its mark, over the head.
        assert!(svg.contains("id=\"over-3\""), "{look}: {svg}");
        assert!(svg.contains("id=\"mouth\""), "{look}");
        let asks = ["bot", "face", "--look", look, "--expression", "asking"];
        assert_ne!(ran(&user, &asks), svg.as_bytes(), "{look}");
        drawn.push(svg);
    }
    assert!(drawn[0] != drawn[1] && drawn[1] != drawn[2] && drawn[0] != drawn[2]);
    let png = ran(&user, &["bot", "face", "--look", "dandy", "--png"]);
    assert!(png.starts_with(b"\x89PNG"));

    for args in [
        &["bot", "face"][..],
        &["bot", "face", "Ada", "--look", "dandy"],
        &["bot", "face", "--look", "pirate"],
        &["bot", "face", "--look", "dandy", "--expression", "grumpy"],
        &["bot", "face", "--look", "dandy", "--size", "4"],
    ] {
        assert!(!user.run(args).status.success(), "{args:?}");
    }
    assert!(!user.path("state/flottille/flottille.db").exists());
}

#[test]
fn bot_face_of_a_bot_without_a_face_says_it_has_none() {
    let user = user();
    project(&user);
    bot(&user, "Cy", &["--colour", "#3b82f6"]);

    let refused = user.run(&["bot", "face", "Cy"]);

    assert!(!refused.status.success());
    let said = String::from_utf8_lossy(&refused.stderr);
    assert!(said.contains("Cy has no face"), "{said}");
}

/// What `flottille bot face <args> --sheet <file> --json` answers, and the picture it writes.
fn sheet_of(user: &User, args: &[&str]) -> (Value, Vec<u8>) {
    let file = user.path("sheet.png");
    let to = ["--sheet", file.to_str().unwrap(), "--json"];
    let answer = ran(user, &[&["bot", "face"], args, &to[..]].concat());
    (
        serde_json::from_slice(&answer).unwrap(),
        std::fs::read(file).unwrap(),
    )
}

#[test]
fn the_sheet_wears_what_the_bot_wears() {
    let user = user();
    project(&user);
    let look = "face:dome:teal:mouth";
    bot(&user, "Ada", &["--look", look]);
    bot(
        &user,
        "Bo",
        &["--look", look, "--top", "cook", "--mark", "round-glasses"],
    );

    let asks = ["--expression", "asking", "--size", "76"];
    let (plain, bare) = sheet_of(&user, &[&["Ada"], &asks[..]].concat());
    let (said, png) = sheet_of(&user, &[&["Bo"], &asks[..]].concat());
    assert!(png != bare, "{plain}");

    // Its cells are the pictures the window's code draws of that very look, the first at rest.
    assert_eq!((&said["width"], &said["height"]), (&json!(76), &json!(76)));
    assert_eq!(said["loops"], true, "{said}");
    assert_eq!(said["expression"], "asking", "{said}");
    let (columns, frames) = (
        said["columns"].as_u64().unwrap(),
        said["frames"].as_u64().unwrap(),
    );
    let sheet = image::load_from_memory(&png).unwrap().to_rgba8();
    let rows = frames.div_ceil(columns);
    assert_eq!(
        sheet.dimensions(),
        (columns as u32 * 76, rows as u32 * 76),
        "{said}"
    );
    let still = ran(
        &user,
        &[&["bot", "face", "Bo", "--png"], &asks[..]].concat(),
    );
    let still = image::load_from_memory(&still).unwrap().to_rgba8();
    let first = image::imageops::crop_imm(&sheet, 0, 0, 76, 76).to_image();
    assert!(first == still, "the first picture is the resting face");
    // How it is played: its scenes, the one it comes with first, and what is drawn by chance.
    let scenes = said["scenes"].as_array().unwrap();
    assert_eq!(scenes[0]["name"], "asks", "{said}");
    for scene in scenes {
        assert!(scene["weight"].as_u64().unwrap() > 0, "{scene}");
        let play = scene["play"].as_array().unwrap();
        let shown = play.iter().map(|shown| shown["image"].as_u64().unwrap());
        let shown: Vec<u64> = shown.collect();
        assert_eq!((shown[0], shown[shown.len() - 1]), (0, 0), "{scene}");
        assert!(shown.iter().all(|image| *image < frames), "{scene}");
    }
    for bounds in ["pause", "tempo"] {
        let [from, to] = &said[bounds].as_array().unwrap()[..] else {
            panic!("{said}")
        };
        assert!(from.as_f64() < to.as_f64(), "{said}");
    }

    // Its size and its scale: more pixels, the same face.
    let (twice, _) = sheet_of(&user, &[&["Bo"], &asks[..], &["--scale", "2"]].concat());
    assert_eq!(twice["width"], 152, "{twice}");

    // What only a sheet has is refused without one.
    for args in [&["--scale", "2"][..], &["--json"]] {
        let refused = user.run(&[&["bot", "face", "Bo"], args].concat());
        assert!(!refused.status.success(), "{args:?}");
    }
}

#[test]
fn a_look_that_changes_changes_its_sheet_and_says_bot_updated() {
    let user = user();
    project(&user);
    let id = bot(&user, "Ada", &["--look", "face:dome:teal"]);
    let asks = ["Ada", "--expression", "unread", "--size", "32"];
    let before = sheet_of(&user, &asks);
    assert!(sheet_of(&user, &asks) == before, "the same look, the same");

    ran(&user, &["bot", "set", "Ada", "--top", "rabbit"]);

    user.watch(&["--after", "0"]).until(|event| {
        event["name"] == "bot.updated"
            && event["data"]["bot"]["id"] == id
            && event["data"]["bot"]["look"]["face"]["top"] == "rabbit"
    });
    assert!(sheet_of(&user, &asks).1 != before.1);
}

#[test]
fn a_bot_asleep_breathes_in_another_program() {
    let user = user();
    project(&user);
    bot(&user, "Ada", &["--look", "face:dome:teal"]);
    let told = |expression: &str| {
        let asks = ["Ada", "--expression", expression, "--size", "32"];
        sheet_of(&user, &asks).0
    };
    let asleep = told("asleep");
    assert_eq!(asleep["loops"], true, "{asleep}");
    assert_eq!(asleep["scenes"][0]["name"], "breathes", "{asleep}");
    assert!(asleep["frames"].as_u64().unwrap() > 20, "{asleep}");
    // One that is still in the window is played as any other: its one picture, once.
    let offline = told("offline");
    assert_eq!(offline["frames"], 1, "{offline}");
    assert_eq!(offline["loops"], false, "{offline}");
    assert_eq!(offline["scenes"][0]["play"][0]["image"], 0, "{offline}");

    // A name nobody knows, a folder that is not there: nothing is written.
    let file = user.path("none.png");
    let to = file.to_str().unwrap();
    let inside = format!("{to}/in/it.png");
    for (expression, to) in [("grumpy", to), ("asking", &inside)] {
        let asks = ["bot", "face", "Ada", "--expression", expression, "--sheet"];
        let refused = user.run(&[&asks[..], &[to]].concat());
        assert_eq!(refused.status.code(), Some(1), "{expression}");
    }
    assert!(!file.exists());
}

#[test]
fn a_sheet_replaces_its_file_whole_or_leaves_it() {
    use std::os::unix::fs::{MetadataExt, PermissionsExt};
    let user = user();
    let folder = user.path("sheets");
    std::fs::create_dir(&folder).unwrap();
    let (file, kept) = (folder.join("ada.png"), folder.join("kept.png"));
    let draws = |file: &std::path::Path| {
        let asks = ["bot", "face", "--look", "dandy", "--size", "16", "--sheet"];
        user.run(&[&asks[..], &[file.to_str().unwrap()]].concat())
    };
    std::fs::write(&file, "the last good one").unwrap();
    // One who reads it meanwhile keeps the old one, whole: another file takes its place.
    let mut reads = std::fs::File::open(&file).unwrap();
    let was = file.metadata().unwrap();
    assert!(draws(&file).status.success());
    let mut old = String::new();
    std::io::Read::read_to_string(&mut reads, &mut old).unwrap();
    assert_eq!(old, "the last good one");
    assert_ne!(file.metadata().unwrap().ino(), was.ino());
    // It is as open to others as a file the user makes.
    assert_eq!(file.metadata().unwrap().mode(), was.mode());

    // A link is replaced itself.
    std::fs::rename(&file, &kept).unwrap();
    std::fs::write(&kept, "elsewhere").unwrap();
    std::os::unix::fs::symlink(&kept, &file).unwrap();
    assert!(draws(&file).status.success());
    assert!(!file.is_symlink());
    assert_eq!(std::fs::read(&kept).unwrap(), b"elsewhere");
    // Nothing is left beside them.
    assert_eq!(std::fs::read_dir(&folder).unwrap().count(), 2);

    // What cannot be written leaves the last good one.
    let good = std::fs::read(&file).unwrap();
    std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(0o500)).unwrap();
    let refused = draws(&file);
    std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(0o700)).unwrap();
    assert_eq!(refused.status.code(), Some(1));
    assert_eq!(std::fs::read(&file).unwrap(), good);
}

#[test]
fn a_sailor_has_a_sheet_with_no_bot_and_no_daemon() {
    let user = user();
    let (said, png) = sheet_of(&user, &["--look", "deckhand", "--size", "32"]);
    assert!(png.starts_with(b"\x89PNG"));
    assert!(said["frames"].as_u64().unwrap() > 1, "{said}");
    let (done, _) = sheet_of(&user, &["--look", "dandy", "--expression", "done"]);
    assert_eq!(done["loops"], false, "{done}");
    assert_eq!(done["scenes"].as_array().unwrap().len(), 1, "{done}");
    assert!(!user.path("state/flottille/flottille.db").exists());
}

#[test]
fn a_bot_at_its_usage_limit_says_until_when_and_takes_the_user_s_choice() {
    let user = clocked();
    let id = bot(&user, "Ada", &[]);
    awake(&user, &id);
    assert_eq!(listed(&user, &id)["quota"], Value::Null);

    user.call("bot.send", json!({"bot": id, "message": "spend"}))
        .unwrap();
    eventually("it waits", || listed(&user, &id)["quota"].is_object());
    let quota = listed(&user, &id)["quota"].clone();
    assert_eq!(quota["limit"], "Weekly", "{quota}");
    assert_eq!(quota["resume"], true);

    // Its page's bar acts on it as on a session.
    user.call("agent.quota_resume", json!({"agent": id, "resume": false}))
        .unwrap();
    assert_eq!(listed(&user, &id)["quota"]["resume"], false);
    // The provider answers this time: nothing waits any more.
    user.call("agent.quota_try", json!({"agent": id})).unwrap();
    eventually("it went on", || {
        let bot = listed(&user, &id);
        bot["quota"].is_null() && bot["state"] == "at_rest"
    });
}

// A bot's face as a file of its own folder (#2800).

/// The file a bot's folder keeps of its face.
fn face_file(user: &User, id: &str) -> std::path::PathBuf {
    user.path(&format!("data/flottille/bots/{id}/face.png"))
}

/// What `flottille bot face` draws of `name` at rest, 256 px.
fn drawn_at_rest(user: &User, name: &str) -> Vec<u8> {
    ran(
        user,
        &[
            "bot",
            "face",
            name,
            "--png",
            "--size",
            "256",
            "--expression",
            "awake",
        ],
    )
}

#[test]
fn a_bots_folder_has_its_face_the_bytes_of_the_command_and_it_goes_with_the_bot() {
    let user = user();
    let id = bot(&user, "Ada", &["--look", "face:dome:teal:mouth"]);

    let kept = std::fs::read(face_file(&user, &id)).unwrap();
    assert_eq!(kept, drawn_at_rest(&user, "Ada"));
    let picture = image::load_from_memory(&kept).unwrap().to_rgba8();
    assert_eq!((picture.width(), picture.height()), (256, 256));
    assert_eq!(picture.get_pixel(0, 0)[3], 0, "transparent around the face");

    user.call("bot.remove", json!({"bot": id})).unwrap();
    assert!(!face_file(&user, &id).exists());
}

#[test]
fn its_look_changes_its_face_file_and_its_expression_alone_does_not() {
    let user = user();
    project(&user);
    let id = bot(&user, "Ada", &["--look", "face:dome:teal"]);
    talked_to(&user, &id);
    let before = std::fs::read(face_file(&user, &id)).unwrap();

    // Busy: its expression changes, its file does not.
    user.call("bot.send", json!({"bot": id, "message": "hold on"}))
        .unwrap();
    eventually("the bot busy", || expression(&user, &id) == "busy");
    assert_eq!(std::fs::read(face_file(&user, &id)).unwrap(), before);
    std::fs::write(user.path("fake").join("release"), "").unwrap();
    awake(&user, &id);

    ran(&user, &["bot", "set", "Ada", "--look", "face:egg:purple"]);
    let after = std::fs::read(face_file(&user, &id)).unwrap();
    assert_ne!(after, before);
    assert_eq!(after, drawn_at_rest(&user, "Ada"));
}

#[test]
fn a_face_file_missing_or_no_longer_its_looks_is_written_again_when_the_daemon_starts() {
    let user = user();
    let id = bot(&user, "Ada", &["--look", "face:dome:teal"]);
    let kept = std::fs::read(face_file(&user, &id)).unwrap();

    assert!(user.run(&["daemon", "stop"]).status.success());
    std::fs::remove_file(face_file(&user, &id)).unwrap();
    user.status();
    eventually("the file given back", || face_file(&user, &id).exists());
    assert_eq!(std::fs::read(face_file(&user, &id)).unwrap(), kept);

    assert!(user.run(&["daemon", "stop"]).status.success());
    std::fs::write(face_file(&user, &id), b"of a look before").unwrap();
    user.status();
    eventually("the file the look's", || {
        std::fs::read(face_file(&user, &id)).is_ok_and(|bytes| bytes == kept)
    });
}

#[test]
fn a_bot_whose_look_is_a_picture_a_colour_or_an_icon_has_the_picture_or_no_file() {
    use base64::Engine as _;
    let user = user();
    let given = image::RgbImage::from_pixel(300, 200, image::Rgb([200, 40, 90]));
    let mut bytes = std::io::Cursor::new(Vec::new());
    given.write_to(&mut bytes, image::ImageFormat::Png).unwrap();
    let made = user
        .call(
            "bot.create",
            json!({"name": "Pia", "look": {"picture": true},
                "picture": base64::engine::general_purpose::STANDARD.encode(bytes.into_inner())}),
        )
        .unwrap();
    let picture = made["bot"]["id"].as_str().unwrap().to_owned();
    let shown = user.call("bot.show", json!({"bot": picture})).unwrap()["bot"].clone();
    let kept = base64::engine::general_purpose::STANDARD
        .decode(shown["picture"].as_str().unwrap())
        .unwrap();
    assert_eq!(std::fs::read(face_file(&user, &picture)).unwrap(), kept);

    let colour = bot(&user, "Cy", &["--colour", "#3b82f6"]);
    let icon = bot(&user, "Di", &["--icon", "terminal"]);
    assert!(!face_file(&user, &colour).exists());
    assert!(!face_file(&user, &icon).exists());

    // A face turned into a colour leaves no file of the face it had.
    let face = bot(&user, "Ada", &["--look", "face:dome:teal"]);
    assert!(face_file(&user, &face).exists());
    ran(&user, &["bot", "set", "Ada", "--colour", "#3b82f6"]);
    assert!(!face_file(&user, &face).exists());
}

#[test]
fn a_bot_s_own_agent_in_auto_reads_its_face_file_with_a_command_and_with_a_tool() {
    let user = user();
    project(&user);
    let (id, bot) = face_bot_in(&user, "auto");
    let file = face_file(&user, &id);
    let size = std::fs::metadata(&file).unwrap().len();

    let opened = user.received_requests("session/new").len();
    let launched = bot.call(
        "agent_launch",
        json!({"kind": "child", "title": "Face", "brief": "hold on"}),
    );
    assert!(!launched.error, "{}", launched.text);
    let (url, authorization) = server_of(&user, opened);
    let helper = Mcp::initialize(&url, &authorization);

    let counted = helper.call("run", json!({"line": format!("wc -c {}", file.display())}));
    assert!(!counted.error, "{}", counted.text);
    assert!(counted.text.contains(&size.to_string()), "{}", counted.text);
    let read = helper.call("fs_read", json!({"path": file}));
    assert!(!read.error, "{}", read.text);
    assert!(!read.text.starts_with("Waiting for"), "{}", read.text);
    assert!(
        user.call("approval.list", json!({})).unwrap()["requests"]
            .as_array()
            .unwrap()
            .is_empty()
    );
}

#[test]
fn a_session_that_is_not_the_bots_is_held_when_it_reads_the_bots_face_file() {
    let user = user();
    project(&user);
    let (id, _) = face_bot_in(&user, "auto");
    let file = face_file(&user, &id);

    let opened = user.received_requests("session/new").len();
    user.call(
        "agent.run",
        json!({"project": "app", "message": "start", "gate_mode": "auto"}),
    )
    .unwrap();
    let (url, authorization) = server_of(&user, opened);
    let other = Mcp::initialize(&url, &authorization);

    let read = other.call("fs_read", json!({"path": file}));
    assert!(read.text.starts_with("Waiting for"), "{}", read.text);
}
