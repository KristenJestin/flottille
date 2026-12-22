//! A bot's face outside the window (#2060): its look and the expression the window draws, as
//! data (`bot list --json`, `bot show --json`, `bot.state`), and its resting frame as an SVG or a
//! PNG drawn by the window's own geometry (`flottille bot face`). The agents are fake ACP agents,
//! in temporary XDG folders.

use crate::common;

use std::time::{Duration, Instant};

use common::User;
use common::mcp::{Mcp, server_of};
use flottille_window::face::Still;
use serde_json::{Value, json};

fn user() -> User {
    let user = User::with_fake_agent().with_env("FLOTTILLE_BOT_BACK_MS", "1500");
    user.fake_script(json!({"turns": [
        {"when": "hello", "do": [{"say": "Hello from the bot."}]},
        {"when": "hold on", "do": [{"hold": "release"}, {"say": "Released."}]},
        {"when": "ponder", "do": [{"think": "Which file first?"}, {"hold": "thought"},
            {"say": "Reading the export."}, {"hold": "release"}, {"say": "Done."}]},
        {"when": "fifty", "do": fifty_steps()},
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

/// A turn that thinks and acts fifty times, then holds until `release`.
fn fifty_steps() -> Value {
    let mut steps: Vec<Value> = (0..50)
        .flat_map(|step| {
            [
                json!({"think": format!("Step {step}?")}),
                json!({"say": format!("Step {step}.")}),
            ]
        })
        .collect();
    steps.push(json!({"hold": "release"}));
    steps.push(json!({"say": "Done."}));
    Value::Array(steps)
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

/// The bot `id` once it answered its first message: its MCP session.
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
                .any(|event| event["data"]["text"] == "Hello from the bot.")
    });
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
        json!({"kind": "face", "head": "dome", "colour": "teal", "mouth": true})
    );
    // A face without a mouth says so: nothing is left to guess.
    assert_eq!(
        listed(&user, &plain)["appearance"],
        json!({"kind": "face", "head": "cloud", "colour": "purple", "mouth": false})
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
    eventually("the bot back at rest, awake", || {
        expression(&user, &id) == "awake"
    });
}

#[test]
fn a_bot_streaming_a_thought_shows_thinking_then_busy_when_it_acts() {
    let user = user();
    project(&user);
    let id = bot(&user, "Ada", &["--look", "face:dome:teal"]);
    talked_to(&user, &id);
    user.call("bot.send", json!({"bot": id, "message": "ponder"}))
        .unwrap();
    eventually("the bot thinking in its turn", || {
        expression(&user, &id) == "thinking"
    });
    let shown = user.call("bot.show", json!({"bot": id})).unwrap();
    assert_eq!(shown["bot"]["expression"], "thinking");

    // It acts again: busy, its thought behind it.
    std::fs::write(user.path("fake").join("thought"), "").unwrap();
    eventually("the bot busy once it speaks", || {
        expression(&user, &id) == "busy"
    });
    // From the first event: each change is a `bot.state` that says it.
    let watch = user.watch(&["--after", "0"]);
    let thought = std::cell::Cell::new(false);
    let said: Vec<Value> = watch
        .until(|event| {
            let its = event["name"] == "bot.state" && event["data"]["bot"] == id;
            if its && event["data"]["expression"] == "thinking" {
                thought.set(true);
            }
            its && thought.get() && event["data"]["expression"] == "busy"
        })
        .into_iter()
        .filter(|event| event["name"] == "bot.state" && event["data"]["bot"] == id)
        .map(|event| event["data"].clone())
        .collect();
    let [.., thought, acted] = &said[..] else {
        panic!("{said:?}")
    };
    assert_eq!(thought["expression"], "thinking", "{said:?}");
    assert_eq!(acted["state"], "working", "{said:?}");

    std::fs::write(user.path("fake").join("release"), "").unwrap();
    eventually("the bot back at rest, awake", || {
        expression(&user, &id) == "awake"
    });
}

#[test]
fn a_turn_that_thinks_and_acts_fifty_times_says_its_face_a_few_times() {
    let user = user();
    project(&user);
    let id = bot(&user, "Ada", &["--look", "face:dome:teal"]);
    talked_to(&user, &id);

    user.call("bot.send", json!({"bot": id, "message": "fifty"}))
        .unwrap();
    // Its last message is held back until the turn goes on: the one before it, which the last
    // thought ended, says the steps are through.
    eventually("its fifty steps", || {
        user.call("agent.show", json!({"agent": id})).unwrap()["events"]
            .as_array()
            .unwrap()
            .iter()
            .any(|event| event["data"]["text"] == "Step 48.")
    });
    // Each change held about a second, the last winning: what is said settles.
    std::thread::sleep(Duration::from_millis(1500));
    std::fs::write(user.path("fake").join("release"), "").unwrap();
    eventually("the bot back at rest", || expression(&user, &id) == "awake");
    let watch = user.watch(&["--after", "0"]);
    // Every event stored since the daemon started, the turn's included.
    let said: Vec<Value> = watch
        .within(Duration::from_secs(3))
        .into_iter()
        .filter(|event| event["name"] == "bot.state" && event["data"]["bot"] == id)
        .collect();
    // From its first turn: awake, busy, awake; this one: busy, maybe a thought or two, awake.
    assert!(
        said.len() <= 10,
        "a turn of fifty thoughts says its face {} times: {said:?}",
        said.len()
    );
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

    // Allowed: no longer asking, busy while the session it launched works.
    let pending = user.call("approval.list", json!({})).unwrap()["requests"][0]["number"].clone();
    user.call("approval.approve", json!({"number": pending}))
        .unwrap();
    eventually("busy once allowed, its session working", || {
        expression(&user, &id) == "busy"
    });
    std::fs::write(user.path("fake").join("release"), "").unwrap();
    eventually("awake once its session rests", || {
        expression(&user, &id) == "awake"
    });
}

#[test]
fn a_bot_whose_session_rests_while_its_sub_agent_works_shows_busy() {
    let user = user();
    project(&user);
    let (id, mcp) = face_bot_in(&user, "full");
    let answer = launch(&mcp, "Signup", "Fix the signup.");
    assert!(!answer.error, "{}", answer.text);

    // The session handed its work to a sub-agent (held until `release`) and rests: its tree
    // works, the bot is busy.
    let session_state = |user: &User| {
        user.call("agent.list", json!({})).unwrap()["agents"]
            .as_array()
            .unwrap()
            .iter()
            .find(|agent| agent["title"] == "Signup")
            .map(|agent| agent["state"].as_str().unwrap_or_default().to_owned())
    };
    eventually(
        "the session at rest, the bot busy for its sub-agent",
        || session_state(&user).as_deref() == Some("idle") && expression(&user, &id) == "busy",
    );
    assert_eq!(listed(&user, &id)["state"], "at_rest");

    std::fs::write(user.path("fake").join("release"), "").unwrap();
    eventually("awake once its sub-agent is done", || {
        expression(&user, &id) == "awake"
    });
}

#[test]
fn a_bot_at_rest_while_a_session_it_launched_works_shows_busy() {
    let user = user();
    project(&user);
    let (id, mcp) = face_bot_in(&user, "full");
    let answer = launch(&mcp, "Login", "Fix the login.");
    assert!(!answer.error, "{}", answer.text);

    // Its session works, the bot at rest: busy, as the daemon says it to every client.
    eventually("the bot busy while its session works", || {
        expression(&user, &id) == "busy"
    });
    assert_eq!(listed(&user, &id)["state"], "at_rest");

    std::fs::write(user.path("fake").join("release"), "").unwrap();
    eventually("the bot awake once its session rests", || {
        expression(&user, &id) == "awake"
    });
}

#[test]
fn an_offline_bot_shows_offline() {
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
    assert_eq!(expression(&user, &id), "offline");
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
    let window = Still::named("dome", "teal", "awake", 40, true).unwrap();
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
    // One glint an eye at 22 px, a second from 40 px: the window's tuning of each size.
    let glints = |svg: &str| svg.matches("id=\"glint-").count();
    assert_eq!(glints(&small), 2, "{small}");
    assert_eq!(glints(&large), 4, "{large}");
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
    assert!(
        said.contains("grumpy") && said.contains("thinking"),
        "{said}"
    );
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
