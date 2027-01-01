//! The dates a bot keeps, and what is coming for it (#2752, `docs/bots.md`, "What is coming"):
//! its wakes, by date, then its routines, each with its next run, which the user reads
//! (`bot.coming`, `flottille bot coming`); a wake is theirs to set, change and remove. A wake ends with none of its
//! tasks, nor with what starts its agent again. Against the real daemon with the fake ACP agent,
//! the clock the daemon's tests move, throwaway projects and temporary XDG folders.

use crate::bot_compaction;
use crate::common;

use std::time::{Duration, Instant};

use common::User;
use common::mcp::{Mcp, server_of};
use flottille_core::store::Store;
use jiff::Timestamp;
use jiff::tz::TimeZone;
use serde_json::{Value, json};

const DAY: u64 = 24 * 3_600_000;

fn user() -> User {
    let user = User::with_fake_agent()
        .with_env("FLOTTILLE_TEST_CLOCK", "1")
        .with_env("FLOTTILLE_BOT_BACK_MS", "1500");
    user.fake_script(json!({"turns": [
        {"when": "crash", "do": [{"die": 3}]},
        {"when": "List them", "do": [{"mcp": {"tool": "routine_result",
            "arguments": {"summary": "2 to review"}}}]},
        {"when": "", "do": [{"mcp": {"tool": "tell", "arguments": {"text": "Noted."}}}]}
    ]}));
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

fn send(user: &User, bot: &str, message: &str) {
    user.call("bot.send", json!({"bot": bot, "message": message}))
        .unwrap();
}

/// The bot Ada, in Full, once it answered: its id and its MCP session.
fn ada(user: &User) -> (String, Mcp) {
    let made = user
        .call(
            "bot.create",
            json!({"name": "Ada", "look": {"colour": "#3b82f6"}, "mode": "full"}),
        )
        .unwrap();
    let id = made["bot"]["id"].as_str().unwrap().to_owned();
    let opened = user.received_requests("session/new").len();
    send(user, &id, "hello");
    let (url, authorization) = server_of(user, opened);
    eventually("the bot's answer", || rests(user, &id));
    (id, Mcp::initialize(&url, &authorization))
}

fn rests(user: &User, bot: &str) -> bool {
    let shown = user.call("agent.show", json!({"agent": bot})).unwrap();
    shown["agent"]["state"] == "idle"
}

fn now(user: &User) -> u64 {
    user.call("test.advance", json!({"ms": 0})).unwrap()["now"]
        .as_u64()
        .unwrap()
}

/// `ms` as `wake` takes a time, on the machine's clocks.
fn clock(ms: u64) -> String {
    Timestamp::from_millisecond(ms as i64)
        .unwrap()
        .to_zoned(TimeZone::system())
        .strftime("%Y-%m-%d %H:%M")
        .to_string()
}

fn passed(mcp: &Mcp, tool: &str, args: Value) -> String {
    let answer = mcp.call(tool, args);
    assert!(!answer.error, "{}", answer.text);
    answer.text
}

/// What `bot.coming` gives of `part`, `wakes` or `routines`.
fn coming(user: &User, bot: &str, part: &str) -> Vec<Value> {
    user.call("bot.coming", json!({"bot": bot})).unwrap()[part]
        .as_array()
        .unwrap()
        .clone()
}

/// What each wake of the bot is for, the next one first.
fn whys(user: &User, bot: &str) -> Vec<String> {
    coming(user, bot, "wakes")
        .iter()
        .map(|wake| wake["why"].as_str().unwrap().to_owned())
        .collect()
}

/// What `flottille bot coming Ada` with `args` printed, once it succeeded.
fn cli(user: &User, args: &[&str]) -> String {
    let mut whole = vec!["bot", "coming", "Ada"];
    whole.extend(args);
    let out = user.run(&whole);
    assert!(out.status.success(), "{args:?}: {out:?}");
    String::from_utf8_lossy(&out.stdout).into_owned()
}

/// What it refused `args` with.
fn cli_refused(user: &User, args: &[&str]) -> String {
    let mut whole = vec!["bot", "coming", "Ada"];
    whole.extend(args);
    let out = user.run(&whole);
    assert!(!out.status.success(), "{args:?}: {out:?}");
    String::from_utf8_lossy(&out.stderr).into_owned()
}

fn prompts(user: &User) -> Vec<String> {
    user.received_requests("session/prompt")
        .iter()
        .map(|request| request["params"]["prompt"].to_string())
        .collect()
}

fn holds(user: &User, text: &str) -> bool {
    prompts(user).iter().any(|prompt| prompt.contains(text))
}

/// The bot keeps two dates, around the next run of its routine.
fn two_dates_and_a_routine(user: &User, mcp: &Mcp) {
    let start = now(user);
    passed(
        mcp,
        "wake",
        json!({"at": clock(start + 9 * DAY), "why": "the demo: read notes/demo.md"}),
    );
    passed(
        mcp,
        "wake",
        json!({"minutes": 1, "why": "look at the export"}),
    );
    passed(
        mcp,
        "routine",
        json!({"action": "create", "name": "Reviews", "prompt": "List the reviews",
            "schedule": "every day 07:00", "zone": "UTC", "project": "app"}),
    );
}

#[test]
fn what_is_coming_is_its_wakes_by_date_then_its_routines_with_their_next_run() {
    let user = user();
    let (id, mcp) = ada(&user);
    assert!(coming(&user, &id, "wakes").is_empty());
    assert!(cli(&user, &[]).contains("Nothing is coming"));
    two_dates_and_a_routine(&user, &mcp);
    // One the user made is not the bot's.
    user.call(
        "routine.add",
        json!({"name": "Mine", "project": "app", "prompt": "Mine", "schedule": "every day 07:00"}),
    )
    .unwrap();

    assert_eq!(
        whys(&user, &id),
        ["look at the export", "the demo: read notes/demo.md"]
    );
    assert_eq!(coming(&user, &id, "wakes")[1]["number"], 1);
    let routines = coming(&user, &id, "routines");
    assert_eq!(routines.len(), 1, "{routines:#?}");
    assert_eq!(routines[0]["name"], "Reviews");
    assert_eq!(routines[0]["schedule"], "every day 07:00");
    assert!(routines[0]["at"].as_u64().unwrap() > now(&user));

    // The command line says the same.
    let listed = cli(&user, &[]);
    let places: Vec<usize> = [
        "look at the export",
        "the demo: read notes/demo.md",
        "Comes back",
        "Reviews: every day 07:00",
    ]
    .iter()
    .map(|said| listed.find(said).unwrap_or_else(|| panic!("{listed}")))
    .collect();
    assert!(places.is_sorted(), "{listed}");

    // Paused, a routine has no next run, and is still the bot's.
    user.call("routine.pause", json!({"routine": "Reviews"}))
        .unwrap();
    let paused = coming(&user, &id, "routines");
    assert!(
        paused[0]["paused"] == true && paused[0]["at"].is_null(),
        "{paused:#?}"
    );
    assert!(cli(&user, &[]).contains("  Reviews: every day 07:00, paused"));
}

#[test]
fn a_routine_the_user_makes_for_a_bot_is_the_bots_and_wakes_it() {
    let user = user();
    let (id, _mcp) = ada(&user);
    let made = |name: &str, bot: &str, more: Value| {
        let mut asked = json!({"name": name, "project": "app", "prompt": "List them", "bot": bot});
        for (key, value) in more.as_object().unwrap() {
            asked[key] = value.clone();
        }
        user.call("routine.add", asked)
    };
    made(
        "Nightly",
        &id,
        json!({"event": {"kind": "workflow_run", "outcome": "failed"}}),
    )
    .unwrap();
    made("Evening", "Ada", json!({"schedule": "every day 18:00"})).unwrap();
    made("Morning", "ada", json!({"schedule": "every day 07:00"})).unwrap();
    user.call("routine.pause", json!({"routine": "Evening"}))
        .unwrap();

    // The next run first, then the one on an event, then the one paused.
    let listed = coming(&user, &id, "routines");
    let names: Vec<&str> = listed.iter().map(|r| r["name"].as_str().unwrap()).collect();
    assert_eq!(names, ["Morning", "Nightly", "Evening"], "{listed:#?}");
    assert_eq!(listed[1]["event"]["kind"], "workflow_run");
    assert!(listed[1]["at"].is_null());

    // Its run wakes the bot with its result.
    let before = prompts(&user).len();
    user.call("routine.run", json!({"routine": "Morning"}))
        .unwrap();
    eventually("the bot woken by its routine", || {
        prompts(&user)[before..]
            .iter()
            .any(|prompt| prompt.contains("Your routine") && prompt.contains("Morning"))
    });

    // None that is not, nor a project that is not the bot's.
    let other = || json!({"schedule": "every day 08:00"});
    assert_eq!(made("Other", "Bob", other()).unwrap_err().0, "not-found");
    let site = user.path("work/site");
    user.git_init(&site);
    user.call("project.add", json!({"folder": site, "name": "site"}))
        .unwrap();
    user.call(
        "bot.create",
        json!({"name": "Bob", "look": {"colour": "#3b82f6"}, "mode": "ask", "scope": ["site"]}),
    )
    .unwrap();
    let refused = made("Other", "Bob", other()).unwrap_err();
    assert!(
        refused.1.contains("app is no project of Bob's (site)"),
        "{refused:?}"
    );
}

/// The bot's next prompt, once the user wrote to it: nothing was given to it before.
fn next_turn(user: &User, bot: &str, before: usize) -> String {
    std::thread::sleep(Duration::from_millis(700));
    assert_eq!(prompts(user).len(), before, "nobody is woken");
    send(user, bot, "how are things?");
    eventually("its next turn", || holds(user, "how are things?"));
    prompts(user)[before..].concat()
}

#[test]
fn one_removed_by_the_user_is_read_by_the_bot_at_its_next_turn_and_wakes_nobody() {
    let user = user();
    let (id, mcp) = ada(&user);
    two_dates_and_a_routine(&user, &mcp);
    let before = prompts(&user).len();

    // It asks first, naming it and its date.
    let asked = cli_refused(&user, &["--remove", "1"]);
    let date = clock(coming(&user, &id, "wakes")[1]["at"].as_u64().unwrap());
    assert!(
        asked.contains("the demo") && asked.contains(&date) && asked.contains("--yes"),
        "{asked}"
    );
    assert_eq!(whys(&user, &id).len(), 2, "nothing is removed yet");
    let removed = cli(&user, &["--remove", "1", "--yes"]);
    assert!(removed.contains("the demo"), "{removed}");
    assert_eq!(whys(&user, &id), ["look at the export"]);
    cli_refused(&user, &["--remove", "1", "--yes"]);

    let given = next_turn(&user, &id, before);
    assert!(given.contains("The user removed your wake 1"), "{given}");
    assert!(given.contains("the demo"), "{given}");
}

#[test]
fn one_set_then_changed_by_the_user_wakes_the_bot_which_is_told_at_its_next_turn() {
    let user = user();
    let (id, _mcp) = ada(&user);
    let before = prompts(&user).len();
    let start = now(&user);
    let (first, second) = (clock(start + 2 * DAY), clock(start + 3 * DAY));

    cli(&user, &["--add", "--at", &first, "--why", "call Maya"]);
    let changed = cli(&user, &["--change", "1", "--at", &second]);
    assert!(
        changed.contains(&second) && changed.contains("call Maya"),
        "{changed}"
    );
    cli(
        &user,
        &["--change", "1", "--why", "call Maya about the plan"],
    );
    assert_eq!(whys(&user, &id), ["call Maya about the plan"]);

    let given = next_turn(&user, &id, before);
    assert!(given.contains("The user set you a wake 1"), "{given}");
    assert!(given.contains("The user changed your wake"), "{given}");
    assert!(given.contains(&second), "{given}");

    user.call("test.advance", json!({"ms": 3 * DAY})).unwrap();
    eventually("the wake", || {
        holds(&user, "Woken by the timer: call Maya about the plan")
    });
}

#[test]
fn what_the_user_sets_is_held_to_the_limits_of_the_tool() {
    let user = user();
    let (id, _mcp) = ada(&user);
    let start = now(&user);
    let add = |at: &str, why: &str| {
        user.call("wake.add", json!({"agent": id, "at": at, "why": why}))
            .map(|answer| answer["wake"]["id"].as_str().unwrap().to_owned())
            .map_err(|(_, why)| why)
    };
    let past = add(&clock(start - DAY), "late").unwrap_err();
    assert!(past.contains("past"), "{past}");
    let far = add(&clock(start + 370 * DAY), "far").unwrap_err();
    assert!(far.contains("a year ahead"), "{far}");
    let long = add(&clock(start + DAY), &"x".repeat(601)).unwrap_err();
    assert!(long.contains("600"), "{long}");
    let wake = add(&clock(start + DAY), "call Maya").unwrap();
    let past = user
        .call(
            "wake.change",
            json!({"wake": wake, "at": clock(start - DAY)}),
        )
        .unwrap_err();
    assert!(past.1.contains("past"), "{past:?}");
    assert_eq!(whys(&user, &id), ["call Maya"]);
    for number in 2..=20 {
        add(&clock(start + number * DAY), "one more").unwrap();
    }
    let full = add(&clock(start + 30 * DAY), "too many").unwrap_err();
    assert!(full.contains("20"), "{full}");
    // One that is gone is changed no more.
    user.call("wake.remove", json!({"wake": wake})).unwrap();
    assert!(
        user.call("wake.change", json!({"wake": wake, "why": "again"}))
            .is_err()
    );
}

#[test]
fn a_date_the_bot_sets_is_in_its_conversation_under_an_id_it_keeps_once_moved() {
    let user = user();
    let (id, mcp) = ada(&user);
    let start = now(&user);
    let set = || -> Vec<Value> {
        let shown = user.call("agent.show", json!({"agent": id})).unwrap();
        let events = shown["events"].as_array().unwrap();
        let set = events
            .iter()
            .filter(|event| event["name"] == "bot.date_set");
        set.map(|event| event["data"].clone()).collect()
    };
    // Some minutes it leaves something are no date the user gave it.
    passed(&mcp, "wake", json!({"minutes": 20, "why": "the checks"}));
    assert!(set().is_empty());
    passed(
        &mcp,
        "wake",
        json!({"at": clock(start + 2 * DAY), "why": "Call Maya. Her number is in notes.md."}),
    );
    let said = set();
    assert_eq!(said.len(), 1, "{said:#?}");
    let wake = coming(&user, &id, "wakes")[1].clone();
    assert_eq!(wake["first"], wake["wake"]);
    assert_eq!(said[0]["wake"], wake["wake"]);
    assert_eq!(said[0]["at"], wake["at"]);
    assert_eq!(said[0]["why"], "Call Maya. Her number is in notes.md.");

    // The user moves it: another id, the same first one, and nothing more is said.
    user.call(
        "wake.change",
        json!({"wake": wake["wake"], "at": clock(start + 3 * DAY)}),
    )
    .unwrap();
    let moved = coming(&user, &id, "wakes")[1].clone();
    assert_ne!(moved["wake"], wake["wake"]);
    assert_eq!(moved["first"], wake["wake"]);
    assert_eq!(set().len(), 1);
    // The bot moves it: said where it did.
    passed(
        &mcp,
        "wake",
        json!({"number": wake["number"], "at": clock(start + 4 * DAY)}),
    );
    let said = set();
    assert_eq!(said.len(), 2, "{said:#?}");
    assert_eq!(said[1]["wake"], wake["wake"]);
}

#[test]
fn a_date_that_came_late_is_said_while_the_bot_is_at_it() {
    let user = user();
    let tell = |text: &str| json!({"mcp": {"tool": "tell", "arguments": {"text": text}}});
    user.fake_script(json!({"turns": [
        {"when": "Woken by the timer", "do": [{"hold": "release"}, tell("Called.")]},
        {"when": "", "do": [tell("Noted.")]}
    ]}));
    let (id, mcp) = ada(&user);
    let at = now(&user) + DAY;
    passed(
        &mcp,
        "wake",
        json!({"at": clock(at), "why": "Call Maya. Her number is in notes.md."}),
    );
    let due = coming(&user, &id, "wakes")[0]["at"].clone();
    assert!(coming(&user, &id, "late").is_empty());
    // Nothing could wake it at its hour.
    user.call("test.advance", json!({"ms": 2 * DAY})).unwrap();
    eventually("the wake", || holds(&user, "Woken by the timer: Call Maya"));
    eventually("the late date", || !coming(&user, &id, "late").is_empty());
    let late = coming(&user, &id, "late");
    assert_eq!(late.len(), 1, "{late:#?}");
    assert_eq!(late[0]["at"], due);
    assert!(late[0]["why"].as_str().unwrap().starts_with("Call Maya."));
    assert!(coming(&user, &id, "wakes").is_empty());

    std::fs::write(user.path("fake").join("release"), "").unwrap();
    eventually("it is done", || coming(&user, &id, "late").is_empty());

    // One that came at its hour is not late.
    std::fs::remove_file(user.path("fake").join("release")).unwrap();
    passed(&mcp, "wake", json!({"minutes": 1, "why": "the checks"}));
    user.call("test.advance", json!({"ms": 61_000})).unwrap();
    eventually("the wake", || {
        holds(&user, "Woken by the timer: the checks")
    });
    assert!(coming(&user, &id, "late").is_empty());
    std::fs::write(user.path("fake").join("release"), "").unwrap();
}

#[test]
fn its_task_ends_and_the_wake_stays() {
    let user = user();
    let (id, mcp) = ada(&user);
    let added = passed(
        &mcp,
        "bot_task",
        json!({"action": "add", "title": "The demo"}),
    );
    let task: u64 = added
        .split_whitespace()
        .nth(1)
        .and_then(|number| number.parse().ok())
        .unwrap_or_else(|| panic!("{added}"));
    let start = now(&user);
    passed(
        &mcp,
        "wake",
        json!({"at": clock(start + 2 * DAY), "why": "the demo: say how it went"}),
    );

    passed(
        &mcp,
        "bot_task",
        json!({"action": "update", "task": task, "state": "dropped",
            "reason": "nothing left to do"}),
    );

    assert_eq!(whys(&user, &id), ["the demo: say how it went"]);
    user.call("test.advance", json!({"ms": 2 * DAY})).unwrap();
    eventually("the wake", || holds(&user, "Woken by the timer: the demo"));
}

#[test]
fn a_bot_whose_agent_failed_keeps_its_wakes_and_is_woken_once_back() {
    let user = user();
    let (id, mcp) = ada(&user);
    let start = now(&user);
    passed(
        &mcp,
        "wake",
        json!({"at": clock(start + 2 * DAY), "why": "the demo"}),
    );
    let failed = || {
        Store::open_read_only(&user.path("state/flottille/flottille.db"))
            .unwrap()
            .agent(&id)
            .unwrap()
            .is_some_and(|agent| agent.state.is_final())
    };
    // Each death is a new start; past the limit its agent fails.
    let deadline = Instant::now() + Duration::from_secs(60);
    while !failed() {
        assert!(Instant::now() < deadline, "its agent never failed");
        let _ = user.call("bot.send", json!({"bot": id, "message": "crash"}));
        std::thread::sleep(Duration::from_millis(300));
    }

    assert_eq!(whys(&user, &id), ["the demo"]);
    eventually("the bot back", || rests(&user, &id));
    user.call("test.advance", json!({"ms": 2 * DAY})).unwrap();
    eventually("the wake", || holds(&user, "Woken by the timer: the demo"));
}

/// Its program cannot start at the hour, `broken` saying how: its agent fails, and comes back once
/// the program does. The wake waits for it, and comes once.
fn due_while_its_program_cannot_start(broken: &str, value: Value) {
    let user = user();
    let (id, mcp) = ada(&user);
    let start = now(&user);
    passed(
        &mcp,
        "wake",
        json!({"at": clock(start + 2 * DAY), "why": "the demo"}),
    );
    drop(mcp);
    assert!(user.run(&["daemon", "stop"]).status.success());
    let file = user.path("fake/script.json");
    let played = std::fs::read_to_string(&file).unwrap();
    let mut script: Value = serde_json::from_str(&played).unwrap();
    script[broken] = value;
    std::fs::write(&file, script.to_string()).unwrap();
    user.status();

    user.call("test.advance", json!({"ms": 2 * DAY})).unwrap();
    eventually("its agent failed", || {
        Store::open_read_only(&user.path("state/flottille/flottille.db"))
            .unwrap()
            .last_agent_events(&id, "agent.failed", 1)
            .unwrap()
            .len()
            == 1
    });
    assert!(!holds(&user, "Woken by the timer"));

    std::fs::write(&file, &played).unwrap();
    eventually("the wake", || {
        user.call("test.advance", json!({"ms": 2_000})).unwrap();
        holds(&user, "Woken by the timer: the demo")
    });
    eventually("the bot at rest", || rests(&user, &id));
    user.call("test.advance", json!({"ms": 60_000})).unwrap();
    std::thread::sleep(Duration::from_millis(700));
    let told = prompts(&user).concat();
    assert_eq!(told.matches("Woken by the timer").count(), 1, "{told}");
    assert!(whys(&user, &id).is_empty());
}

#[test]
fn a_wake_due_as_the_bot_s_program_refuses_to_open_reaches_it_once_it_is_back() {
    due_while_its_program_cannot_start("open_error", json!("overloaded"));
}

#[test]
fn a_wake_due_as_the_bot_s_program_dies_as_it_starts_reaches_it_once_it_is_back() {
    due_while_its_program_cannot_start("die_on_open", json!(3));
}

/// The hour is the one of the bot's machine: a user whose clocks are others is told whose it is.
#[test]
fn the_command_line_names_the_zone_of_the_bot_s_machine_when_it_is_another() {
    let user = user().with_env("TZ", "Etc/UTC");
    assert!(user.run(&["daemon", "stop"]).status.success());
    user.status();
    let (_, _mcp) = ada(&user);
    let day = Timestamp::from_millisecond((now(&user) + 2 * DAY) as i64)
        .unwrap()
        .to_zoned(TimeZone::UTC)
        .strftime("%Y-%m-%d")
        .to_string();
    let hour = format!("{day} 14:00");
    // On the same clocks, there is nothing to name.
    let set = cli(&user, &["--add", "--at", &hour, "--why", "the demo"]);
    assert!(set.contains(&hour) && !set.contains("UTC"), "{set}");

    // The daemon stays where it is; the user's terminal is in Tokyo.
    let user = user.with_env("TZ", "Asia/Tokyo");
    for said in [
        cli(&user, &[]),
        cli(&user, &["--change", "1", "--why", "the demo again"]),
        cli_refused(&user, &["--remove", "1"]),
    ] {
        assert!(said.contains(&hour), "{said}");
        assert!(said.contains("UTC+00:00"), "{said}");
    }
}

/// Twelve days ahead, through a compaction and a restart; a change of program is
/// `bot_provider.rs`'s.
#[test]
fn a_date_twelve_days_ahead_is_kept_through_a_compaction_and_a_restart() {
    let user = bot_compaction::user();
    let id = bot_compaction::bot(&user);
    let mcp = bot_compaction::talked_to(&user, &id);
    let start = flottille_core::store::now_ms();
    let at = clock(start + 12 * DAY);
    passed(
        &mcp,
        "wake",
        json!({"at": at, "why": "the demo: read notes/demo.md"}),
    );

    bot_compaction::send(&user, &id, "FULL");
    bot_compaction::compacted(&user, &id);
    assert_eq!(whys(&user, &id).len(), 1);
    // Its new context says the dates it keeps.
    let context = prompts(&user)
        .into_iter()
        .find(|prompt| prompt.contains("<checkpoint>"))
        .unwrap();
    assert!(context.contains(&at), "{context}");
    drop(mcp);

    assert!(user.run(&["daemon", "stop"]).status.success());
    let user = user.with_env("FLOTTILLE_TEST_CLOCK", "1");
    user.status();
    assert_eq!(whys(&user, &id).len(), 1);
    user.call("test.advance", json!({"ms": 12 * DAY - 120_000}))
        .unwrap();
    std::thread::sleep(Duration::from_millis(500));
    assert!(!holds(&user, "Woken by the timer"));
    user.call("test.advance", json!({"ms": 120_000})).unwrap();
    eventually("the wake", || holds(&user, "Woken by the timer: the demo"));
}
