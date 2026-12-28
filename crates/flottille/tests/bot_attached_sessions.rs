//! A session attached to a bot's task works for the bot (#2127, `docs/bots.md`, "Its tasks"): a
//! session the bot did not launch, attached with `bot_task attach`, is led by the bot as if it had
//! launched it, its reports and questions going to the bot; it is told once, and its previous
//! launcher in one line. Detached, or its task ended, it goes back to that launcher, told the same
//! way. Against the real daemon with the fake ACP agent, a throwaway project and temporary XDG
//! folders.

use crate::common;

use std::time::{Duration, Instant};

use common::User;
use common::mcp::{Mcp, server_of};
use flottille_core::store::Store;
use serde_json::{Value, json};

const WAKE: &str = "session-turn-ended";

fn user() -> User {
    let user = User::with_fake_agent().with_env("FLOTTILLE_TEST_CLOCK", "1");
    let folder = user.path("work/app");
    user.git_init(&folder);
    std::fs::write(folder.join("README.md"), "app\n").unwrap();
    user.git(&folder, &["add", "."]);
    user.git(&folder, &["commit", "--quiet", "-m", "start"]);
    user.call("project.add", json!({"folder": folder, "name": "app"}))
        .unwrap();
    user
}

/// The turns the fake agents play: the bot answers its first message, the user's session answers
/// what it is told, and reports and asks when the user says so.
fn script(user: &User) {
    user.fake_script(json!({"turns": [
        {"when": "hello", "do": [{"mcp": {"tool": "tell", "arguments": {"text": "Hello."}}}]},
        {"when": "Cover the logout.", "do": [{"say": "Covered."}]},
        {"when": "Report now.", "do": [
            {"mcp": {"tool": "report", "arguments": {"text": "The logout is covered."}}},
            {"say": "Reported."}
        ]},
        {"when": "Ask now.", "do": [
            {"mcp": {"tool": "ask", "arguments": {"question": "Cover the timeout too?"}}},
            {"say": "I asked."}
        ]}
    ]}));
}

fn eventually(what: &str, check: impl Fn() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(20);
    while !check() {
        assert!(Instant::now() < deadline, "{what} never happened");
        std::thread::sleep(Duration::from_millis(25));
    }
}

/// A pause long enough for a wake that was going to come to have come.
fn settle() {
    std::thread::sleep(Duration::from_millis(800));
}

fn store(user: &User) -> Store {
    Store::open_read_only(&user.path("state/flottille/flottille.db")).unwrap()
}

fn shown(user: &User, id: &str) -> Value {
    user.call("agent.show", json!({"agent": id})).unwrap()["agent"].clone()
}

fn turns(user: &User, agent: &str) -> usize {
    store(user)
        .last_agent_events(agent, "agent.turn_ended", 200)
        .unwrap()
        .len()
}

/// The bodies of the deliveries of `kind` stored for `agent`, newest first.
fn delivered(user: &User, agent: &str, kind: &str) -> Vec<String> {
    store(user)
        .last_deliveries(agent, 64)
        .unwrap()
        .into_iter()
        .filter(|delivery| delivery.kind == kind)
        .map(|delivery| delivery.body)
        .collect()
}

fn wakes(user: &User, bot: &str) -> Vec<String> {
    delivered(user, bot, WAKE)
}

/// The lines of the session's conversation that say who leads it, oldest first.
fn lines(user: &User, session: &str) -> Vec<String> {
    user.call("agent.show", json!({"agent": session})).unwrap()["events"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|event| event["name"] == "bot.took" || event["name"] == "bot.gave_back")
        .map(|event| {
            event["data"]["line"]
                .as_str()
                .unwrap_or_default()
                .to_owned()
        })
        .collect()
}

/// The bot Ada, in Full, once it answered its first message: its id and its MCP session.
fn bot(user: &User) -> (String, Mcp) {
    bot_named(user, "Ada")
}

/// The bot `name`, in Full, once it answered its first message: its id and its MCP session.
fn bot_named(user: &User, name: &str) -> (String, Mcp) {
    let made = user
        .call(
            "bot.create",
            json!({"name": name, "look": {"colour": "#3b82f6"}, "mode": "full"}),
        )
        .unwrap();
    let id = made["bot"]["id"].as_str().unwrap().to_owned();
    let opened = user.received_requests("session/new").len();
    user.call("bot.send", json!({"bot": id, "message": "hello"}))
        .unwrap();
    let (url, authorization) = server_of(user, opened);
    eventually("the bot's answer", || turns(user, &id) >= 1);
    (id, Mcp::initialize(&url, &authorization))
}

/// The task "Cover the logout" the bot adds: its id.
fn task(mcp: &Mcp) -> u64 {
    let added = mcp.call(
        "bot_task",
        json!({"action": "add", "title": "Cover the logout"}),
    );
    assert!(!added.error, "{}", added.text);
    added.text["Task ".len()..]
        .split_whitespace()
        .next()
        .and_then(|id| id.parse().ok())
        .unwrap_or_else(|| panic!("no task id in {}", added.text))
}

/// A session the user opens, once its first turn ended: its id.
fn users_session(user: &User) -> String {
    let id = user
        .call(
            "agent.run",
            json!({"project": "app", "message": "Cover the logout."}),
        )
        .unwrap()["agent"]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    eventually("its first turn", || turns(user, &id) >= 1);
    id
}

fn attach(mcp: &Mcp, task: u64, session: &str) {
    let attached = mcp.call(
        "bot_task",
        json!({"action": "attach", "task": task, "sessions": [session]}),
    );
    assert!(!attached.error, "{}", attached.text);
}

fn send(user: &User, session: &str, text: &str) {
    let turns_before = turns(user, session);
    user.call("agent.send", json!({"agent": session, "message": text}))
        .unwrap();
    eventually("its turn", || turns(user, session) > turns_before);
}

#[test]
fn a_users_session_attached_to_a_bots_task_reports_to_the_bot_and_not_to_the_user() {
    let user = user();
    script(&user);
    let (bot, mcp) = bot(&user);
    let task = task(&mcp);
    let session = users_session(&user);

    attach(&mcp, task, &session);

    // The bot leads it, as if it had launched it.
    eventually("the bot its pilot", || {
        shown(&user, &session)["led_by"] == bot.as_str()
    });
    assert_eq!(shown(&user, &session)["bot"], bot.as_str());
    // It is told once that it works for the bot now.
    let told = delivered(&user, &session, "pilot");
    assert_eq!(told.len(), 1, "{told:?}");
    assert!(
        told[0].contains("You work for the bot Ada now"),
        "{}",
        told[0]
    );
    assert!(told[0].contains("Cover the logout"), "{}", told[0]);
    // The user, who opened it, is told in one line of its conversation.
    let said = lines(&user, &session);
    assert_eq!(said.len(), 1, "{said:?}");
    assert!(
        said[0].contains("Ada leads this session now"),
        "{}",
        said[0]
    );

    // Its report wakes the bot.
    let wakes_before = wakes(&user, &bot).len();
    send(&user, &session, "Report now.");
    eventually("the report's wake", || {
        wakes(&user, &bot).len() > wakes_before
    });
    assert!(wakes(&user, &bot)[0].contains("it reported"));
    // Its question goes to the bot, not to the user.
    send(&user, &session, "Ask now.");
    let asked = store(&user)
        .last_agent_events(&session, "agent.asked", 1)
        .unwrap();
    assert_eq!(asked[0].data["to"], "pilot", "{:?}", asked[0].data);
    assert_eq!(asked[0].data["pilot"], bot.as_str());
}

/// The questions of the session the user has still to answer, in the bell and on its page alike.
fn open(user: &User, session: &str) -> Vec<u64> {
    let tree = user.call("agent.tree", json!({"agent": session})).unwrap();
    let mut open: Vec<u64> = tree["agents"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|entry| entry["agent"]["id"] == session)
        .flat_map(|entry| entry["questions"].as_array().cloned().unwrap_or_default())
        .filter_map(|question| question["seq"].as_u64())
        .collect();
    open.sort_unstable();
    open
}

fn in_the_bell(user: &User, session: &str) -> usize {
    user.call("notifications.list", json!({})).unwrap()["notifications"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|row| {
            row["kind"] == "question" && row["session"] == session && row["resolved"] == false
        })
        .count()
}

fn writes(mcp: &Mcp, arguments: Value) -> String {
    let sent = mcp.call("session_send", arguments);
    assert!(!sent.error, "{}", sent.text);
    sent.text
}

/// The user's session once it asked them `asks` questions, the last in the bell too: the number
/// of that one.
fn asks_the_user(user: &User, session: &str, asks: usize) -> u64 {
    send(user, session, "Ask now.");
    eventually("the question in the bell", || {
        open(user, session).len() == asks && in_the_bell(user, session) == asks
    });
    *open(user, session).last().unwrap()
}

#[test]
fn an_answer_passed_on_closes_the_question_in_the_bell() {
    let user = user();
    script(&user);
    let (_, mcp) = bot(&user);
    let task = task(&mcp);
    // The user's own session asks them, then the bot takes it.
    let session = users_session(&user);
    let asked = asks_the_user(&user, &session, 1);
    attach(&mcp, task, &session);
    let read = mcp.call("session_read", json!({"session": session}));
    assert!(
        read.text.contains(&format!("Open question #{asked}")),
        "{}",
        read.text
    );

    writes(
        &mcp,
        json!({"session": session, "text": "Yes, the timeout too.", "answers": asked}),
    );

    eventually("no longer in the bell", || {
        in_the_bell(&user, &session) == 0
    });
    assert!(open(&user, &session).is_empty());
    assert_eq!(shown(&user, &session)["waiting_on_answer"], false);

    // The bot lets the session go, which asks again: what was answered stays so.
    detach(&mcp, task, &session);
    let second = asks_the_user(&user, &session, 1);
    assert_ne!(second, asked);
}

#[test]
fn attaching_a_session_with_a_question_open_to_the_user_says_it_and_how_to_answer_it() {
    let user = user();
    script(&user);
    let (_, mcp) = bot(&user);
    let task = task(&mcp);
    let session = users_session(&user);
    let quiet = users_session(&user);
    let asked = asks_the_user(&user, &session, 1);

    let attached = mcp.call(
        "bot_task",
        json!({"action": "attach", "task": task, "sessions": [session, quiet]}),
    );

    assert!(!attached.error, "{}", attached.text);
    let said = &attached.text;
    assert!(
        said.contains(&format!("#{asked}: Cover the timeout too?")),
        "{said}"
    );
    assert!(
        said.contains(&format!(
            "Session {session} has 1 question open to the user"
        )),
        "{said}"
    );
    assert!(
        said.contains("session_send") && said.contains("answers"),
        "{said}"
    );
    assert!(!said.contains(&format!("Session {quiet} has")), "{said}");
}

#[test]
fn a_message_of_the_bot_s_that_answers_nothing_leaves_the_question_open() {
    let user = user();
    script(&user);
    let (_, mcp) = bot(&user);
    let task = task(&mcp);
    let session = users_session(&user);
    let asked = asks_the_user(&user, &session, 1);
    attach(&mcp, task, &session);

    let said = writes(&mcp, json!({"session": session, "text": "Rebase on dev."}));

    assert!(
        said.contains(&format!("question #{asked} to the user still waits")),
        "{said}"
    );
    eventually("the message read", || {
        store(&user)
            .last_deliveries(&session, 16)
            .unwrap()
            .iter()
            .any(|d| d.kind == "session" && d.state == "sent")
    });
    settle();
    assert_eq!(open(&user, &session), [asked]);
    assert_eq!(in_the_bell(&user, &session), 1);
    // A question that waits no more: the words go all the same, and the bot is told.
    let said = writes(
        &mcp,
        json!({"session": session, "text": "Yes, both.", "answers": asked + 1000}),
    );
    assert!(said.contains("waited for no answer any more"), "{said}");
    eventually("the words delivered", || {
        delivered(&user, &session, "session")
            .iter()
            .any(|body| body.contains("Yes, both."))
    });
    assert_eq!(open(&user, &session), [asked]);
}

#[test]
fn a_question_to_the_user_stays_theirs_once_the_session_asked_its_bot_another() {
    let user = user();
    script(&user);
    let (_, mcp) = bot(&user);
    let task = task(&mcp);
    let session = users_session(&user);
    let first = asks_the_user(&user, &session, 1);
    attach(&mcp, task, &session);
    let seen = |when: &str| {
        assert_eq!(open(&user, &session), [first], "its card, {when}");
        let tree = user.call("agent.tree", json!({"agent": session})).unwrap();
        assert_eq!(tree["agents"][0]["needs_user"], true, "{when}: {tree}");
        let read = mcp.call("session_read", json!({"session": session}));
        assert!(
            read.text
                .contains(&format!("Open question #{first}, asked"))
                && read.text.contains("waits for the user"),
            "{when}: {}",
            read.text
        );
    };

    send(&user, &session, "Ask now.");
    eventually("the question to its bot", || {
        store(&user)
            .last_agent_events(&session, "agent.asked", 1)
            .unwrap()[0]
            .data["to"]
            == "pilot"
    });
    seen("while its bot has one to answer");

    // The bot answers its own.
    let said = writes(
        &mcp,
        json!({"session": session, "text": "Yes, the timeout."}),
    );
    assert!(
        said.contains(&format!("question #{first} to the user")),
        "{said}"
    );
    eventually("the bot's answered", || {
        !mcp.call("session_read", json!({"session": session}))
            .text
            .contains("waits for its pilot")
    });
    seen("once its bot answered its own");
}

#[test]
fn what_a_bot_wrote_before_it_took_the_session_answers_nothing() {
    let user = user();
    script(&user);
    let (_, mcp) = bot(&user);
    let task = task(&mcp);
    let session = users_session(&user);
    let asked = asks_the_user(&user, &session, 1);
    writes(&mcp, json!({"session": session, "text": "Rebase on dev."}));

    attach(&mcp, task, &session);
    settle();

    assert_eq!(open(&user, &session), [asked]);
    assert_eq!(in_the_bell(&user, &session), 1);
}

#[test]
fn attaching_it_again_tells_it_nothing_more() {
    let user = user();
    script(&user);
    let (_, mcp) = bot(&user);
    let task = task(&mcp);
    let session = users_session(&user);

    attach(&mcp, task, &session);
    attach(&mcp, task, &session);
    settle();

    assert_eq!(delivered(&user, &session, "pilot").len(), 1);
    assert_eq!(lines(&user, &session).len(), 1);
}

#[test]
fn detaching_it_gives_it_back_to_the_user_told_the_same_way() {
    let user = user();
    script(&user);
    let (bot, mcp) = bot(&user);
    let task = task(&mcp);
    let session = users_session(&user);
    attach(&mcp, task, &session);
    eventually("the bot its pilot", || {
        shown(&user, &session)["led_by"] == bot.as_str()
    });

    let detached = mcp.call(
        "bot_task",
        json!({"action": "detach", "task": task, "sessions": [session]}),
    );

    assert!(!detached.error, "{}", detached.text);
    let agent = shown(&user, &session);
    assert!(agent["led_by"].is_null(), "{agent}");
    assert!(agent["bot"].is_null(), "{agent}");
    let sessions = user.call("bot.tasks", json!({"bot": bot})).unwrap()["open"][0]["sessions"]
        .as_array()
        .unwrap()
        .len();
    assert_eq!(sessions, 0);
    let told = delivered(&user, &session, "pilot");
    assert_eq!(told.len(), 2, "{told:?}");
    assert!(
        told[0].contains("no longer work for the bot Ada"),
        "{}",
        told[0]
    );
    let said = lines(&user, &session);
    assert_eq!(said.len(), 2, "{said:?}");
    assert!(
        said[1].contains("Ada no longer leads this session"),
        "{}",
        said[1]
    );

    // Its report is the user's again: the bot is not woken.
    let wakes_before = wakes(&user, &bot).len();
    send(&user, &session, "Report now.");
    settle();
    assert_eq!(wakes(&user, &bot).len(), wakes_before);
}

#[test]
fn the_task_ending_gives_it_back_to_the_user() {
    let user = user();
    script(&user);
    let (bot, mcp) = bot(&user);
    let task = task(&mcp);
    let session = users_session(&user);
    attach(&mcp, task, &session);
    eventually("the bot its pilot", || {
        shown(&user, &session)["led_by"] == bot.as_str()
    });

    let done = mcp.call(
        "bot_task",
        json!({"action": "update", "task": task, "state": "done",
            "proof": "https://github.com/acme/app/pull/12"}),
    );

    assert!(!done.error, "{}", done.text);
    assert!(shown(&user, &session)["led_by"].is_null());
    assert_eq!(delivered(&user, &session, "pilot").len(), 2);
}

#[test]
fn a_session_attached_to_two_tasks_stays_the_bot_s_until_the_last_lets_it_go() {
    let user = user();
    script(&user);
    let (bot, mcp) = bot(&user);
    let first = task(&mcp);
    let second = task(&mcp);
    let session = users_session(&user);
    attach(&mcp, first, &session);
    attach(&mcp, second, &session);

    let detached = mcp.call(
        "bot_task",
        json!({"action": "detach", "task": first, "sessions": [session]}),
    );
    assert!(!detached.error, "{}", detached.text);
    assert_eq!(shown(&user, &session)["led_by"], bot.as_str());

    let detached = mcp.call(
        "bot_task",
        json!({"action": "detach", "task": second, "sessions": [session]}),
    );
    assert!(!detached.error, "{}", detached.text);
    assert!(shown(&user, &session)["led_by"].is_null());
}

#[test]
fn a_session_the_bot_launched_detached_from_its_task_stays_led_by_it() {
    let user = user();
    script(&user);
    let (bot, mcp) = bot(&user);
    let task = task(&mcp);
    let launched = mcp.call(
        "agent_launch",
        json!({"kind": "led", "title": "Logout", "brief": "Cover the logout.", "task": task}),
    );
    assert!(!launched.error, "{}", launched.text);
    let session = user.call("agent.list", json!({})).unwrap()["agents"]
        .as_array()
        .unwrap()
        .iter()
        .find(|agent| agent["title"] == "Logout")
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_owned();

    let detached = mcp.call(
        "bot_task",
        json!({"action": "detach", "task": task, "sessions": [session]}),
    );

    assert!(!detached.error, "{}", detached.text);
    assert_eq!(shown(&user, &session)["led_by"], bot.as_str());
    assert!(delivered(&user, &session, "pilot").is_empty());
}

#[test]
fn detaching_a_session_the_task_does_not_hold_is_refused() {
    let user = user();
    script(&user);
    let (_, mcp) = bot(&user);
    let task = task(&mcp);
    let session = users_session(&user);

    let detached = mcp.call(
        "bot_task",
        json!({"action": "detach", "task": task, "sessions": [session]}),
    );

    assert!(detached.error, "{}", detached.text);
    assert!(
        detached.text.contains("is not attached to task"),
        "{}",
        detached.text
    );
}

#[test]
fn a_session_another_session_handed_goes_back_to_it_each_move_told_it_in_one_line() {
    let user = user();
    script(&user);
    let (bot, mcp) = bot(&user);
    let task = task(&mcp);
    let opened = user.received_requests("session/new").len();
    let launcher = users_session(&user);
    let (url, authorization) = server_of(&user, opened);
    user.call("agent.mode", json!({"agent": launcher, "mode": "full"}))
        .unwrap();
    let launcher_mcp = Mcp::initialize(&url, &authorization);
    let launched = launcher_mcp.call(
        "agent_launch",
        json!({"kind": "handed", "title": "Docs", "brief": "Cover the logout."}),
    );
    assert!(!launched.error, "{}", launched.text);
    let session = user.call("agent.list", json!({})).unwrap()["agents"]
        .as_array()
        .unwrap()
        .iter()
        .find(|agent| agent["title"] == "Docs")
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_owned();

    attach(&mcp, task, &session);

    assert_eq!(shown(&user, &session)["led_by"], bot.as_str());
    let told = delivered(&user, &launcher, "pilot-changed");
    assert_eq!(told.len(), 1, "{told:?}");
    assert!(
        told[0].contains("the bot Ada leads the session \"Docs\""),
        "{}",
        told[0]
    );

    let detached = mcp.call(
        "bot_task",
        json!({"action": "detach", "task": task, "sessions": [session]}),
    );

    assert!(!detached.error, "{}", detached.text);
    // Handed, it is the user's to talk to again, its launcher recorded as before.
    assert!(shown(&user, &session)["led_by"].is_null());
    let told = delivered(&user, &launcher, "pilot-changed");
    assert_eq!(told.len(), 2, "{told:?}");
    assert!(
        told[0].contains("the bot Ada let the session \"Docs\""),
        "{}",
        told[0]
    );
    let launched_by: Option<String> = store(&user).agent(&session).unwrap().unwrap().launched_by;
    assert_eq!(launched_by.as_deref(), Some(launcher.as_str()));
}

fn detach(mcp: &Mcp, task: u64, session: &str) {
    let detached = mcp.call(
        "bot_task",
        json!({"action": "detach", "task": task, "sessions": [session]}),
    );
    assert!(!detached.error, "{}", detached.text);
}

#[test]
fn a_second_bot_takes_it_and_gives_it_back_to_the_first_which_gives_it_back_to_the_user() {
    let user = user();
    script(&user);
    let (ada, ada_mcp) = bot(&user);
    let (bea, bea_mcp) = bot_named(&user, "Bea");
    let ada_task = task(&ada_mcp);
    let bea_task = task(&bea_mcp);
    let session = users_session(&user);
    attach(&ada_mcp, ada_task, &session);

    attach(&bea_mcp, bea_task, &session);

    assert_eq!(shown(&user, &session)["led_by"], bea.as_str());
    let told = delivered(&user, &ada, "pilot-changed");
    assert_eq!(told.len(), 1, "{told:?}");
    assert!(
        told[0].contains("the bot Bea leads the session"),
        "{}",
        told[0]
    );

    detach(&bea_mcp, bea_task, &session);

    assert_eq!(shown(&user, &session)["led_by"], ada.as_str());
    let told = delivered(&user, &ada, "pilot-changed");
    assert_eq!(told.len(), 2, "{told:?}");
    assert!(
        told[0].contains("the bot Bea let the session"),
        "{}",
        told[0]
    );
    // Ada leads it again: its report wakes Ada.
    let wakes_before = wakes(&user, &ada).len();
    send(&user, &session, "Report now.");
    eventually("the report's wake", || {
        wakes(&user, &ada).len() > wakes_before
    });

    detach(&ada_mcp, ada_task, &session);

    assert!(shown(&user, &session)["led_by"].is_null());
}

#[test]
fn the_first_bot_letting_it_go_while_the_second_leads_it_never_gets_it_back() {
    let user = user();
    script(&user);
    let (_, ada_mcp) = bot(&user);
    let (bea, bea_mcp) = bot_named(&user, "Bea");
    let ada_task = task(&ada_mcp);
    let bea_task = task(&bea_mcp);
    let session = users_session(&user);
    attach(&ada_mcp, ada_task, &session);
    attach(&bea_mcp, bea_task, &session);

    detach(&ada_mcp, ada_task, &session);

    assert_eq!(shown(&user, &session)["led_by"], bea.as_str());
    detach(&bea_mcp, bea_task, &session);
    assert!(shown(&user, &session)["led_by"].is_null());
}

#[test]
fn a_question_open_to_the_bot_goes_to_whoever_leads_it_again() {
    let user = user();
    script(&user);
    let (ada, ada_mcp) = bot(&user);
    let (bea, bea_mcp) = bot_named(&user, "Bea");
    let ada_task = task(&ada_mcp);
    let bea_task = task(&bea_mcp);
    let session = users_session(&user);
    attach(&ada_mcp, ada_task, &session);
    attach(&bea_mcp, bea_task, &session);
    send(&user, &session, "Ask now.");
    eventually("its question to Bea", || {
        store(&user)
            .last_agent_events(&session, "agent.asked", 1)
            .unwrap()
            .first()
            .is_some_and(|asked| asked.data["pilot"] == bea.as_str())
    });
    let asks = |wake: &String| wake.contains("Cover the timeout too?");
    assert!(!wakes(&user, &ada).iter().any(asks));

    detach(&bea_mcp, bea_task, &session);

    let asked = store(&user)
        .last_agent_events(&session, "agent.asked", 1)
        .unwrap();
    assert_eq!(asked[0].data["to"], "pilot", "{:?}", asked[0].data);
    assert_eq!(asked[0].data["pilot"], ada.as_str());
    assert_eq!(asked[0].data["moved_from"], bea.as_str());
    // The session's next turn, told whom it works for, ends and wakes Ada too, before or after.
    eventually("Ada woken by it", || wakes(&user, &ada).iter().any(asks));
}
