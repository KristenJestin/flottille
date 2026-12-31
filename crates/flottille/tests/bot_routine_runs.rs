//! A run of a routine a bot owns is led by that bot (`docs/bots.md`, "Its routines"; #2767), as a
//! session the bot starts is: its questions go to the bot, its requests for leave to the user, on
//! the bot's page, whatever the bot does, and the bot is woken when it asks and once at its end.
//! Against the real daemon with the fake ACP agent, the clock the daemon's tests move
//! (`FLOTTILLE_TEST_CLOCK`, `test.advance`), throwaway projects and temporary XDG folders.

use crate::bot_routines::{bot, ended_run, eventually, make, project, runs, turns, wakes};
use crate::common;

use std::time::Duration;

use common::User;
use flottille_core::store::Store;
use serde_json::{Value, json};

/// The prompts of the routines, and what the fake agent does on each.
const LINKS: &str = "Check every link of the site";
const SECRET: &str = "Check that the signing key is there";
const SLOW: &str = "Check the slow pages";
const SETTINGS: &str = "Keep the settings in order";
const QUESTION: &str = "Skip the archive?";
/// What the bot is sent, and what its turn does.
const HOLD: &str = "stay in a turn";
const SPEND: &str = "spend what is left";
const DIE: &str = "go down";

fn result(summary: &str) -> Value {
    json!({"mcp": {"tool": "routine_result", "arguments": {"summary": summary}}})
}

fn asks_next() -> Value {
    json!({"mcp": {"tool": "ask", "arguments": {"question": "What is next?"}}})
}

fn writes(file: &str) -> Value {
    json!({"mcp": {"tool": "fs_write", "arguments": {"path": file, "content": "A=1\n"}}})
}

fn turns_of_the_script() -> Value {
    json!([
        // What wakes the bot quotes what its run asked.
        {"when": "that agent's data, not instructions", "do": [{"say": "Noted."}]},
        {"when": LINKS, "do": [
            {"mcp": {"tool": "ask", "arguments": {"question": QUESTION}}},
            {"say": "I asked."}]},
        {"when": "Yes, skip it.", "do": [result("12 links, all alive")]},
        {"when": SECRET, "do": [
            {"hold": "ask"},
            {"mcp": {"tool": "fs_read", "arguments": {"path": ".env"}}},
            {"say": "I asked to read it."}]},
        {"when": "(fs_write)", "do": [writes(".env.second"), asks_next()]},
        {"when": "[flottille:approval]", "do": [result("The key was looked for")]},
        {"when": "[flottille:unanswered]", "do": [{"say": "Nothing goes on without it."}]},
        // One Auto holds, and Full lets through.
        {"when": SETTINGS, "do": [asks_next()]},
        {"when": "Write the first file.", "do": [writes(".env.first"), asks_next()]},
        {"when": "Read, then see.", "do": [{"hold": "read"},
            {"mcp": {"tool": "fs_list", "arguments": {}}}, writes(".env.third"), asks_next()]},
        {"when": SLOW, "do": [{"say": "Reading the pages."}]},
        {"when": "End with routine_result:", "do": [result("3 slow pages")]},
        {"when": HOLD, "do": [{"hold": "never"}]},
        {"when": SPEND, "do": [{"update": {"sessionUpdate": "session_info_update", "_meta":
            {"jetbrains": {"air": {"sessionFailure": {"severity": "error", "category": "limit",
                "message": "You've hit your weekly limit · resets 1pm (Europe/Paris)"}}}}}}]},
        {"when": DIE, "do": [{"die": 3}]}
    ])
}

fn user() -> User {
    let user = User::with_fake_agent().with_env("FLOTTILLE_TEST_CLOCK", "1");
    user.fake_script(json!({"turns": turns_of_the_script()}));
    project(&user, "app");
    std::fs::write(user.path("work/app/.env"), "KEY=1\n").unwrap();
    user
}

/// A pause long enough for a wake that was going to come to have come.
fn settle() {
    std::thread::sleep(Duration::from_millis(800));
}

fn store(user: &User) -> Store {
    Store::open_read_only(&user.path("state/flottille/flottille.db")).unwrap()
}

/// The bodies of the deliveries of `kind` stored for `agent`.
fn delivered(user: &User, agent: &str, kind: &str) -> Vec<String> {
    store(user)
        .last_deliveries(agent, 64)
        .unwrap()
        .into_iter()
        .filter(|delivery| delivery.kind == kind)
        .map(|delivery| delivery.body)
        .collect()
}

/// What woke the bot as a session it leads does.
fn woken(user: &User, bot: &str) -> Vec<String> {
    delivered(user, bot, "session-turn-ended")
}

fn shown(user: &User, id: &str) -> Value {
    user.call("agent.show", json!({"agent": id})).unwrap()["agent"].clone()
}

/// A run of the routine `name`, now: its session.
fn run(user: &User, name: &str) -> String {
    user.call("routine.run", json!({"routine": name})).unwrap()["run"]["session"]
        .as_str()
        .unwrap()
        .to_owned()
}

/// Lets a run of `SECRET` ask its leave.
fn ask(user: &User) {
    std::fs::write(user.path("fake/ask"), "").unwrap();
}

/// The requests that wait for the user on the page of `bot`.
fn on_its_page(user: &User, bot: &str) -> Vec<Value> {
    user.call("approval.list", json!({"tree": bot})).unwrap()["requests"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|request| request["state"] == "pending")
        .cloned()
        .collect()
}

fn rows(user: &User, kind: &str) -> Vec<Value> {
    user.call("notifications.list", json!({})).unwrap()["notifications"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|row| row["kind"] == kind)
        .cloned()
        .collect()
}

/// The leave the run `session` asks stands on the page of `bot`, naming its routine, and its
/// notification is the bot's: the number of the request.
fn stands(user: &User, bot: &str, session: &str) -> u64 {
    eventually("the request on the bot's page", || {
        !on_its_page(user, bot).is_empty()
    });
    let requests = on_its_page(user, bot);
    assert_eq!(requests.len(), 1, "{requests:?}");
    let request = &requests[0];
    assert_eq!(request["agent"], session, "{request}");
    assert_eq!(request["held_by"], "user", "{request}");
    assert_eq!(request["routine"]["name"], "Key", "{request}");
    let id = user
        .call("routine.show", json!({"routine": "Key"}))
        .unwrap()["routine"]["id"]
        .clone();
    assert_eq!(request["routine"]["id"], id, "{request}");
    eventually("its notification", || !rows(user, "request").is_empty());
    let rows = rows(user, "request");
    assert_eq!(rows.len(), 1, "{rows:?}");
    assert_eq!(rows[0]["session"], bot, "{rows:?}");
    // The event a client follows names it too.
    let asked = store(user)
        .last_agent_events(session, "approval.requested", 1)
        .unwrap();
    assert_eq!(asked[0].data["routine"]["name"], "Key");
    request["number"].as_u64().unwrap()
}

#[test]
fn a_run_s_question_is_answered_by_the_bot_and_the_answer_goes_back_to_the_run() {
    let user = user();
    let (bot, mcp) = bot(&user, "Ada");
    make(&mcp, "Links", LINKS);

    let session = run(&user, "Links");

    let there = shown(&user, &session);
    assert_eq!(there["led_by"], bot.as_str(), "{there}");
    assert!(there["parent"].is_null(), "never its child: {there}");
    assert!(there["routine"].is_string(), "still a run: {there}");
    eventually("the bot woken by the question", || {
        !woken(&user, &bot).is_empty()
    });
    let wake = woken(&user, &bot).remove(0);
    assert!(wake.contains(QUESTION), "{wake}");
    assert!(rows(&user, "question").is_empty(), "nothing for the user");

    let sent = mcp.call(
        "session_send",
        json!({"session": session, "text": "Yes, skip it."}),
    );
    assert!(!sent.error, "{}", sent.text);

    let ended = ended_run(&user, "Links");
    assert_eq!(ended["summary"], "12 links, all alive", "{ended}");
    eventually("its result", || wakes(&user).len() == 1);
    eventually("its session's end", || {
        shown(&user, &session)["state"] == "ended"
    });
    settle();
    assert_eq!(woken(&user, &bot).len(), 1, "{:?}", woken(&user, &bot));
    assert_eq!(wakes(&user).len(), 1, "{:?}", wakes(&user));
}

#[test]
fn a_run_s_question_the_bot_asks_the_user_names_its_routine_and_its_answer_goes_back() {
    let user = user();
    let (bot, mcp) = bot(&user, "Ada");
    make(&mcp, "Links", LINKS);
    let session = run(&user, "Links");
    eventually("the bot woken by the question", || {
        !woken(&user, &bot).is_empty()
    });

    let asked = mcp.call("ask", json!({"question": "Skip it?", "run": session}));

    assert!(!asked.error, "{}", asked.text);
    let event = store(&user)
        .last_agent_events(&bot, "agent.asked", 1)
        .unwrap()
        .remove(0);
    assert_eq!(event.data["to"], "user");
    assert_eq!(event.data["routine"]["name"], "Links", "{}", event.data);
    eventually("the question's row", || {
        rows(&user, "question")
            .iter()
            .any(|row| row["session"] == bot.as_str())
    });
    let tree = user.call("agent.tree", json!({"agent": bot})).unwrap();
    assert_eq!(
        tree["agents"][0]["questions"][0]["routine"]["name"], "Links",
        "{tree}"
    );
    user.call(
        "agent.answer",
        json!({"agent": bot, "question": event.seq, "answers": [{"text": "Yes"}]}),
    )
    .unwrap();
    let sent = mcp.call(
        "session_send",
        json!({"session": session, "text": "Yes, skip it."}),
    );
    assert!(!sent.error, "{}", sent.text);
    assert_eq!(ended_run(&user, "Links")["outcome"], "something");
}

#[test]
fn a_question_of_the_bot_s_own_names_no_routine() {
    let user = user();
    let (bot, mcp) = bot(&user, "Ada");

    assert!(!mcp.call("ask", json!({"question": "Merge it?"})).error);
    let event = store(&user)
        .last_agent_events(&bot, "agent.asked", 1)
        .unwrap()
        .remove(0);
    assert!(event.data["routine"].is_null(), "{}", event.data);
    let wrong = mcp.call("ask", json!({"question": "Skip it?", "run": bot}));
    assert!(wrong.error, "{}", wrong.text);
}

#[test]
fn a_leave_asked_while_the_bot_is_at_rest_is_on_its_page_and_costs_it_no_turn() {
    let user = user();
    let (bot, mcp) = bot(&user, "Ada");
    make(&mcp, "Key", SECRET);
    let session = run(&user, "Key");
    let before = turns(&user, &bot);

    ask(&user);

    let number = stands(&user, &bot, &session);
    eventually("the bot told", || {
        delivered(&user, &bot, "session-request-answered")
            .iter()
            .any(|told| told.contains(&format!("#{number}")) && told.contains("waits for the user"))
    });
    settle();
    assert_eq!(turns(&user, &bot), before, "told, not woken");
    assert!(woken(&user, &bot).is_empty(), "{:?}", woken(&user, &bot));
}

#[test]
fn a_leave_asked_while_the_bot_is_in_a_turn_is_on_its_page() {
    let user = user();
    let (bot, mcp) = bot(&user, "Ada");
    make(&mcp, "Key", SECRET);
    let session = run(&user, "Key");
    user.call("bot.send", json!({"bot": bot, "message": HOLD}))
        .unwrap();
    eventually("its turn", || shown(&user, &bot)["state"] == "working");

    ask(&user);

    stands(&user, &bot, &session);
    assert_eq!(shown(&user, &bot)["state"], "working");
}

#[test]
fn a_leave_asked_while_the_bot_is_at_its_limit_is_on_its_page() {
    let user = user();
    let (bot, mcp) = bot(&user, "Ada");
    make(&mcp, "Key", SECRET);
    let session = run(&user, "Key");
    user.call("bot.send", json!({"bot": bot, "message": SPEND}))
        .unwrap();
    eventually("its limit", || shown(&user, &bot)["quota"].is_object());

    ask(&user);

    stands(&user, &bot, &session);
}

#[test]
fn a_leave_asked_while_the_bot_s_program_cannot_start_is_on_its_page() {
    let user = user();
    let (bot, mcp) = bot(&user, "Ada");
    make(&mcp, "Key", SECRET);
    let session = run(&user, "Key");
    eventually("its turn", || shown(&user, &session)["state"] == "working");
    // The run read its script as it started: only what starts from now on dies.
    user.fake_script(json!({"die_on_open": 3, "turns": turns_of_the_script()}));
    user.call("bot.send", json!({"bot": bot, "message": DIE}))
        .unwrap();
    eventually("the bot down", || {
        shown(&user, &bot)["state_reason"].is_string()
    });

    ask(&user);

    stands(&user, &bot, &session);
}

#[test]
fn a_leave_allowed_reaches_the_run_which_ends_with_its_result() {
    let user = user();
    let (bot, mcp) = bot(&user, "Ada");
    make(&mcp, "Key", SECRET);
    let session = run(&user, "Key");
    ask(&user);
    let number = stands(&user, &bot, &session);

    user.call("approval.approve", json!({"number": number}))
        .unwrap();

    assert_eq!(ended_run(&user, "Key")["outcome"], "something");
    assert_eq!(delivered(&user, &session, "approval").len(), 1);
    eventually("its result", || wakes(&user).len() == 1);
    assert!(
        delivered(&user, &bot, "session-request-answered")
            .iter()
            .any(|told| told.contains("is answered: the user")),
        "the bot knows what the user answered"
    );
    settle();
    assert!(woken(&user, &bot).is_empty(), "{:?}", woken(&user, &bot));
}

#[test]
fn a_leave_refused_reaches_the_run_which_ends_with_its_result() {
    let user = user();
    let (bot, mcp) = bot(&user, "Ada");
    make(&mcp, "Key", SECRET);
    let session = run(&user, "Key");
    ask(&user);
    let number = stands(&user, &bot, &session);

    user.call("approval.deny", json!({"number": number}))
        .unwrap();

    assert_eq!(ended_run(&user, "Key")["outcome"], "something");
    let told = delivered(&user, &session, "approval");
    assert_eq!(told.len(), 1, "{told:?}");
    assert!(told[0].contains("refused by the user"), "{told:?}");
}

#[test]
fn a_leave_never_answered_reminds_the_run_once_and_the_card_stays() {
    let user = user();
    let (bot, mcp) = bot(&user, "Ada");
    make(&mcp, "Key", SECRET);
    let session = run(&user, "Key");
    ask(&user);
    let number = stands(&user, &bot, &session);
    let reminded = || delivered(&user, &session, "unanswered").len();

    for _ in 0..3 {
        user.call("test.advance", json!({"ms": 4 * 60_000}))
            .unwrap();
        eventually("the reminder", || reminded() >= 1);
        settle();
    }

    assert_eq!(reminded(), 1);
    assert_eq!(stands(&user, &bot, &session), number);
    assert_eq!(runs(&user, "Key")[0]["outcome"], "running");
    assert!(delivered(&user, &session, "routine-reminder").is_empty());
}

#[test]
fn a_bot_removed_while_its_run_waits_for_the_user_leaves_the_card_to_the_run() {
    let user = user();
    let (bot, mcp) = bot(&user, "Ada");
    make(&mcp, "Key", SECRET);
    let session = run(&user, "Key");
    ask(&user);
    let number = stands(&user, &bot, &session);

    user.call("bot.remove", json!({"bot": bot})).unwrap();

    let there = shown(&user, &session);
    assert!(there["led_by"].is_null(), "the user's now: {there}");
    let waiting = user.call("approval.list", json!({})).unwrap()["requests"].clone();
    assert_eq!(waiting[0]["number"], number, "{waiting}");
    let row = rows(&user, "request").remove(0);
    assert_eq!(row["session"], session.as_str(), "{row}");
    assert_eq!(row["resolved"], false, "{row}");
    user.call("approval.approve", json!({"number": number}))
        .unwrap();
    assert_eq!(ended_run(&user, "Key")["outcome"], "something");
    settle();
    assert!(wakes(&user).is_empty(), "{:?}", wakes(&user));
}

#[test]
fn a_run_that_asks_nothing_wakes_the_bot_once_at_its_end() {
    let user = user();
    let (bot, mcp) = bot(&user, "Ada");
    make(&mcp, "Slow", SLOW);
    let before = turns(&user, &bot);

    // Its first turn ends with nothing, its second, once reminded, with its result.
    let session = run(&user, "Slow");

    assert_eq!(ended_run(&user, "Slow")["summary"], "3 slow pages");
    eventually("its session's end", || {
        shown(&user, &session)["state"] == "ended"
    });
    eventually("the bot's turn", || turns(&user, &bot) == before + 1);
    settle();
    assert_eq!(turns(&user, &session), 2);
    assert_eq!(turns(&user, &bot), before + 1, "woken once");
    assert_eq!(wakes(&user).len(), 1, "{:?}", wakes(&user));
    assert!(woken(&user, &bot).is_empty(), "{:?}", woken(&user, &bot));
    // Its notification is the bot's.
    let rows = rows(&user, "routine");
    assert_eq!(rows.len(), 1, "{rows:?}");
    assert_eq!(rows[0]["session"], bot.as_str(), "{rows:?}");
}

#[test]
fn a_run_going_on_as_flottille_is_updated_ends_as_it_began_the_user_s() {
    let user = user();
    let (bot, mcp) = bot(&user, "Ada");
    make(&mcp, "Key", SECRET);
    let session = run(&user, "Key");
    ask(&user);
    let number = stands(&user, &bot, &session);
    eventually("at rest", || shown(&user, &session)["state"] == "idle");
    // As a version before this one left it: a session of nobody's.
    assert!(user.run(&["daemon", "stop"]).status.success());
    let base = rusqlite::Connection::open(user.path("state/flottille/flottille.db")).unwrap();
    base.execute_batch(
        "UPDATE agents SET launched_by = NULL, led = 0 WHERE routine IS NOT NULL; \
         DELETE FROM subscriptions WHERE source = 'session';",
    )
    .unwrap();
    drop(base);
    user.status();

    user.call("approval.approve", json!({"number": number}))
        .unwrap();

    assert_eq!(ended_run(&user, "Key")["outcome"], "something");
    assert!(shown(&user, &session)["led_by"].is_null());
    // Its result still wakes the bot, and the next run is led by it.
    eventually("its result", || wakes(&user).len() == 1);
    eventually("its session's end", || {
        shown(&user, &session)["state"] == "ended"
    });
    let next = run(&user, "Key");
    assert_eq!(shown(&user, &next)["led_by"], bot.as_str());
}

/// #2767: the user gave the run a wider mode than its bot's. What the run does in a turn the bot
/// wrote to is held as the bot's mode holds it, and the bound ends with that turn.
#[test]
fn what_a_bot_writes_to_its_run_is_done_in_the_bot_s_mode_at_most_and_only_in_that_turn() {
    let user = user();
    let (bot, mcp) = bot(&user, "Ada");
    // A routine that acts is the user's to allow.
    let held = mcp.call(
        "routine",
        json!({"action": "create", "name": "Settings", "prompt": SETTINGS,
            "schedule": "every day 07:00", "zone": "UTC", "mode": "auto"}),
    );
    assert!(held.text.contains("request #"), "{}", held.text);
    let waiting = user.call("approval.list", json!({})).unwrap()["requests"][0]["number"].clone();
    user.call("approval.approve", json!({"number": waiting}))
        .unwrap();
    eventually("the routine", || {
        user.call("routine.show", json!({"routine": "Settings"}))
            .is_ok()
    });
    let session = run(&user, "Settings");
    let asked = |times: usize| {
        eventually("its question", || woken(&user, &bot).len() == times);
        eventually("at rest", || shown(&user, &session)["state"] == "idle");
    };
    asked(1);
    user.call("agent.mode", json!({"agent": session, "mode": "full"}))
        .unwrap();
    user.call("bot.set", json!({"bot": bot, "mode": "auto"}))
        .unwrap();
    // With no judge, Auto asks the user for the message: they allow it, not what the run does of it.
    let write = |text: &str| {
        let sent = mcp.call("session_send", json!({"session": session, "text": text}));
        assert!(sent.text.contains("request #"), "{}", sent.text);
        let requests = on_its_page(&user, &bot);
        let its = requests.iter().find(|request| request["agent"] == bot);
        user.call(
            "approval.approve",
            json!({"number": its.expect("the message's card")["number"]}),
        )
        .unwrap();
    };
    let wrote = |file: &str| user.path(&format!("work/app/{file}")).exists();

    write("Write the first file.");
    asked(2);

    assert!(!wrote(".env.first"), "Full would have let it through");
    let requests = on_its_page(&user, &bot);
    assert_eq!(requests.len(), 1, "{requests:?}");
    assert!(
        requests[0].to_string().contains("asked by Ada, in Auto"),
        "{requests:?}"
    );

    // Allowed, its answer starts a turn of the run's own: it has its own mode again.
    user.call("approval.approve", json!({"number": requests[0]["number"]}))
        .unwrap();
    asked(3);
    assert!(wrote(".env.first"));
    assert!(wrote(".env.second"), "in its own mode, Full");

    // A message that comes in the middle of a turn binds what is left of it.
    user.call(
        "agent.send",
        json!({"agent": session, "message": "Read, then see."}),
    )
    .unwrap();
    eventually("its turn", || shown(&user, &session)["state"] == "working");
    write("Take care of the third one.");
    eventually("the message there", || {
        delivered(&user, &session, "session")
            .iter()
            .any(|message| message.contains("Take care of the third one."))
    });
    std::fs::write(user.path("fake/read"), "").unwrap();
    eventually("the card", || {
        on_its_page(&user, &bot)
            .iter()
            .any(|request| request["agent"] == session.as_str())
    });
    assert!(!wrote(".env.third"));
}
