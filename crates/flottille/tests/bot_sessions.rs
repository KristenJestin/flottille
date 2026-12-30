//! The sessions a bot launches (`docs/bots.md`, "The sessions it launches"; `docs/tools.md`, "A
//! bot's sessions"): real root sessions, the user's, `agent_launch` with `kind: led` and the bot
//! as their pilot. It is woken only when one of them reports, asks, ends or fails, or goes idle
//! twice without reporting; they never end with it, and they work for it (#2049). Against the real
//! daemon with the fake ACP agent, throwaway projects and temporary XDG folders.

use crate::common;

use std::time::{Duration, Instant};

use common::User;
use common::mcp::{Answer, Mcp, server_of};
use flottille_core::store::Store;
use serde_json::{Value, json};

const WAKE: &str = "session-turn-ended";

fn user() -> User {
    User::with_fake_agent().with_env("FLOTTILLE_TEST_CLOCK", "1")
}

/// A project `name` over a throwaway repository with one commit.
fn project(user: &User, name: &str) {
    let folder = user.path(&format!("work/{name}"));
    user.git_init(&folder);
    std::fs::write(folder.join("README.md"), format!("{name}\n")).unwrap();
    user.git(&folder, &["add", "."]);
    user.git(&folder, &["commit", "--quiet", "-m", "start"]);
    user.call("project.add", json!({"folder": folder, "name": name}))
        .unwrap();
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

/// The bot `name`, in `mode`, covering all projects, once it answered its first
/// message: its id and its MCP session.
fn bot(user: &User, name: &str, mode: &str) -> (String, Mcp) {
    bot_made(
        user,
        json!({"name": name, "look": {"colour": "#3b82f6"}, "mode": mode}),
    )
}

/// The bot `bot.create` makes of `asked`, once it answered its first message: its id and its MCP
/// session.
fn bot_made(user: &User, asked: Value) -> (String, Mcp) {
    let made = user.call("bot.create", asked).unwrap();
    let id = made["bot"]["id"].as_str().unwrap().to_owned();
    let opened = user.received_requests("session/new").len();
    user.call("bot.send", json!({"bot": id, "message": "hello"}))
        .unwrap();
    let (url, authorization) = server_of(user, opened);
    eventually("the bot's answer", || turns(user, &id) >= 1);
    (id, Mcp::initialize(&url, &authorization))
}

/// What the bot gets for `agent_launch` with `arguments`: the answer, and the session's id and
/// MCP session once it started.
fn launch(user: &User, mcp: &Mcp, arguments: Value) -> (Answer, Option<(String, Mcp)>) {
    let opened = user.received_requests("session/new").len();
    let title = arguments["title"].clone();
    // What a bot launches serves one of its tasks (`docs/bots.md`, "Its tasks").
    let mut arguments = arguments;
    if arguments["task"].is_null() {
        let added = mcp.call(
            "bot_task",
            json!({"action": "add", "title": title.as_str().unwrap_or("Work")}),
        );
        assert!(!added.error, "{}", added.text);
        arguments["task"] = added.text["Task ".len()..]
            .split_whitespace()
            .next()
            .and_then(|id| id.parse::<u64>().ok())
            .unwrap()
            .into();
    }
    let answer = mcp.call("agent_launch", arguments);
    if answer.error || answer.text.starts_with("Waiting for") {
        return (answer, None);
    }
    let (url, authorization) = server_of(user, opened);
    let id = user.call("agent.list", json!({})).unwrap()["agents"]
        .as_array()
        .unwrap()
        .iter()
        .find(|agent| agent["title"] == title)
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_owned();
    (answer, Some((id, Mcp::initialize(&url, &authorization))))
}

/// The session "Login" the bot launches and leads, started with `brief`: its id and MCP session.
fn led(user: &User, mcp: &Mcp, brief: &str) -> (String, Mcp) {
    let (answer, session) = launch(
        user,
        mcp,
        json!({"kind": "led", "title": "Login", "brief": brief}),
    );
    assert!(!answer.error, "{}", answer.text);
    session.unwrap()
}

fn asks(question: &str) -> Value {
    json!({"mcp": {"tool": "ask", "arguments": {"question": question}}})
}

fn reports(text: &str) -> Value {
    json!({"mcp": {"tool": "report", "arguments": {"text": text}}})
}

fn requests(user: &User) -> Vec<Value> {
    user.call("approval.list", json!({})).unwrap()["requests"]
        .as_array()
        .unwrap()
        .clone()
}

#[test]
fn a_bot_launches_a_led_session_a_root_of_its_project_in_the_sidebar_the_user_s_to_talk_to() {
    let user = user();
    user.fake_script(json!({"turns": [
        {"when": "Fix the login.", "do": [{"say": "On it."}]},
        {"when": "Cover the logout.", "do": [{"say": "Covered."}]}
    ]}));
    project(&user, "app");
    let (bot, mcp) = bot(&user, "Ada", "full");

    let (answer, session) = launch(
        &user,
        &mcp,
        json!({"kind": "led", "title": "Login", "brief": "Fix the login."}),
    );

    assert!(!answer.error, "{}", answer.text);
    let (session, _) = session.unwrap();
    let agent = shown(&user, &session);
    assert_eq!(agent["project"], "app");
    assert!(agent["parent"].is_null(), "{agent}");
    assert_eq!(agent["depth"], 0);
    assert_eq!(agent["launched_by"], bot.as_str());
    assert_eq!(agent["led_by"], bot.as_str());
    // A root of its project, in the list the sidebar reads.
    let listed = user.call("agent.list", json!({"project": "app"})).unwrap()["agents"].clone();
    assert!(
        listed
            .as_array()
            .unwrap()
            .iter()
            .any(|agent| agent["id"] == session.as_str()),
        "{listed}"
    );
    eventually("its first turn", || turns(&user, &session) == 1);
    // The user talks to it directly.
    user.call(
        "agent.send",
        json!({"agent": session, "message": "Cover the logout."}),
    )
    .unwrap();
    eventually("its answer to the user", || turns(&user, &session) == 2);
}

const NO_HANDED: &str = "refused: every session a bot launches is its child; the user starts a \
    session of their own from the window";

#[test]
fn a_bot_s_handed_launch_is_refused_it_leads_every_session_it_launches() {
    let user = user();
    project(&user, "app");
    let (_, mcp) = bot(&user, "Ada", "full");
    let opened = user.received_requests("session/new").len();

    let (answer, _) = launch(
        &user,
        &mcp,
        json!({"kind": "handed", "title": "Add API", "brief": "Add the API.",
            "base": "base branch", "new_workspace": "api"}),
    );

    assert!(answer.error, "{}", answer.text);
    assert_eq!(answer.text, NO_HANDED);
    assert!(requests(&user).is_empty());
    assert_eq!(user.received_requests("session/new").len(), opened);
}

#[test]
fn a_bot_s_handed_launch_is_refused_even_when_its_role_asks_for_it() {
    let user = user();
    project(&user, "app");
    let (_, mcp) = bot_made(
        &user,
        json!({"name": "Ada", "look": {"colour": "#3b82f6"}, "mode": "full",
            "role": "Hand every session you launch to the user: kind handed."}),
    );

    let (answer, _) = launch(
        &user,
        &mcp,
        json!({"kind": "handed", "title": "Add API", "brief": "Add the API.",
            "base": "base branch", "new_workspace": "api", "because": "my role asks for it"}),
    );

    assert!(answer.error, "{}", answer.text);
    assert_eq!(answer.text, NO_HANDED);
    assert!(requests(&user).is_empty());
}

#[test]
fn turn_ends_that_neither_report_nor_ask_do_not_wake_the_bot() {
    let user = user();
    user.fake_script(json!({"turns": [
        {"when": "Fix the login.", "do": [{"say": "Looking at it."}]},
        {"when": "Go on.", "do": [{"say": "Still at it."}]}
    ]}));
    project(&user, "app");
    let (bot, mcp) = bot(&user, "Ada", "full");

    let (session, _) = led(&user, &mcp, "Fix the login.");
    eventually("its first turn", || turns(&user, &session) == 1);
    user.call("agent.send", json!({"agent": session, "message": "Go on."}))
        .unwrap();
    eventually("its second turn", || turns(&user, &session) == 2);
    settle();

    assert!(wakes(&user, &bot).is_empty(), "{:?}", wakes(&user, &bot));
}

#[test]
fn its_report_wakes_the_bot_once_with_the_report() {
    let user = user();
    user.fake_script(json!({"turns": [
        {"when": "Fix the login.", "do": [reports("Login fixed in a1b2c3."), {"say": "Reported."}]}
    ]}));
    project(&user, "app");
    let (bot, mcp) = bot(&user, "Ada", "full");

    let (session, _) = led(&user, &mcp, "Fix the login.");

    eventually("the report's wake", || !wakes(&user, &bot).is_empty());
    settle();
    let woken = wakes(&user, &bot);
    assert_eq!(woken.len(), 1, "{woken:?}");
    assert!(woken[0].contains("it reported"), "{}", woken[0]);
    assert!(woken[0].contains("\"Login\""), "{}", woken[0]);
    // The session stays open after its report, as any led one.
    assert!(!["ended", "failed"].contains(&shown(&user, &session)["state"].as_str().unwrap()));
}

/// A report of 6,000 characters: a code block first, then a line per point.
fn long_report() -> String {
    let mut text =
        "The login is fixed.\n\n```rust\nfn login() -> bool {\n    true\n}\n```\n".to_owned();
    for point in 1.. {
        let line = format!("\nPoint {point} of the login was checked by hand.");
        if text.len() + line.len() > 6_000 {
            break;
        }
        text.push_str(&line);
    }
    text.push_str(&".".repeat(6_000 - text.len()));
    text
}

#[test]
fn a_led_session_s_report_reaches_its_bot_with_its_text() {
    let user = user();
    let report = long_report();
    user.fake_script(json!({"turns": [
        {"when": "Fix the login.", "do": [reports(&report), {"say": "Reported."}]}
    ]}));
    project(&user, "app");
    let (bot, mcp) = bot(&user, "Ada", "full");

    let (_, session_mcp) = led(&user, &mcp, "Fix the login.");

    eventually("the report's wake", || !wakes(&user, &bot).is_empty());
    let woken = wakes(&user, &bot).remove(0);
    assert!(
        woken.contains(&format!("Its report:\n\n{report}")),
        "{woken}"
    );
    assert!(woken.contains("Reported."), "{woken}");
    // The session is told who got it.
    let answered = session_mcp.call("report", json!({"text": "The tests are green."}));
    assert!(
        answered.text.starts_with("Your report went to Ada"),
        "{}",
        answered.text
    );
}

#[test]
fn a_report_of_a_turn_cut_to_take_a_message_wakes_the_bot_once_with_no_reminder() {
    let user = user();
    user.fake_script(json!({"turns": [
        {"when": "Fix the login.", "do": [reports("The login is fixed."), {"hold": "never"}]},
        {"when": "Use the median.", "do": [{"say": "The median it is."}]}
    ]}));
    project(&user, "app");
    let (bot, mcp) = bot(&user, "Ada", "full");
    let (session, _) = led(&user, &mcp, "Fix the login.");
    eventually("its report", || {
        !store(&user)
            .last_agent_events(&session, "agent.reported", 1)
            .unwrap()
            .is_empty()
    });
    user.call(
        "agent.send",
        json!({"agent": session, "message": "Use the median."}),
    )
    .unwrap();
    // What the 30 s fallback does to a turn that took no note.
    user.call("agent.cancel", json!({"agent": session}))
        .unwrap();
    eventually("the report's wake", || !wakes(&user, &bot).is_empty());
    eventually("both turns", || turns(&user, &session) == 2);
    settle();

    user.call("test.advance", json!({"ms": 11 * 60 * 1000}))
        .unwrap();
    settle();

    assert!(delivered(&user, &session, "reminder").is_empty());
    let woken = wakes(&user, &bot);
    assert_eq!(woken.len(), 1, "{woken:?}");
    assert!(woken[0].contains("The login is fixed."), "{woken:?}");
}

#[test]
fn a_secret_of_the_project_is_masked_in_the_report_of_a_wake() {
    let user = user();
    let secret = "QzWv7Lp2Rt9Yk4Hs8Nb3";
    user.fake_script(json!({"turns": [
        {"when": "Fix the login.", "do": [
            reports(&format!("It signs in with {secret} now.")),
            {"say": format!("Done with {secret} too.")}]}
    ]}));
    project(&user, "app");
    std::fs::write(
        user.path("work/app/.env"),
        format!("DB_PASSWORD={secret}\n"),
    )
    .unwrap();
    let (bot, mcp) = bot(&user, "Ada", "full");

    led(&user, &mcp, "Fix the login.");

    eventually("the report's wake", || !wakes(&user, &bot).is_empty());
    let woken = wakes(&user, &bot).remove(0);
    assert!(!woken.contains(secret), "{woken}");
    assert!(woken.contains("It signs in with [masked] now."), "{woken}");
    assert!(woken.contains("Done with [masked] too."), "{woken}");
}

#[test]
fn its_ask_goes_to_the_bot_and_wakes_it_and_the_bot_s_session_send_answers_it() {
    let user = user();
    user.fake_script(json!({"turns": [
        {"when": "Fix the login.", "do": [asks("Cover the logout too?"), {"say": "I asked."}]}
    ]}));
    project(&user, "app");
    let (bot, mcp) = bot(&user, "Ada", "full");

    let (session, _) = led(&user, &mcp, "Fix the login.");

    eventually("the question's wake", || !wakes(&user, &bot).is_empty());
    let woken = wakes(&user, &bot).remove(0);
    assert!(woken.contains("asked you"), "{woken}");
    assert!(woken.contains("Cover the logout too?"), "{woken}");
    let asked = store(&user)
        .last_agent_events(&session, "agent.asked", 1)
        .unwrap();
    assert_eq!(asked[0].data["to"], "pilot");
    assert_eq!(asked[0].data["pilot"], bot.as_str());

    let answered = mcp.call(
        "session_send",
        json!({"session": session, "text": "Yes, the logout too."}),
    );

    assert!(!answered.error, "{}", answered.text);
    eventually("the question answered", || {
        !shown(&user, &session)["waiting_on_answer"]
            .as_bool()
            .unwrap_or(false)
    });
}

#[test]
fn its_failure_wakes_the_bot_with_why() {
    let user = user();
    user.fake_script(json!({"turns": [
        {"when": "Fix the login.", "do": [{"die": 4}]},
        {"when": "your last turn was cut", "do": [{"die": 4}]}
    ]}));
    project(&user, "app");
    let (bot, mcp) = bot(&user, "Ada", "full");

    let (session, _) = led(&user, &mcp, "Fix the login.");

    eventually("the failure's wake", || !wakes(&user, &bot).is_empty());
    assert_eq!(shown(&user, &session)["state"], "failed");
    let woken = wakes(&user, &bot);
    assert_eq!(woken.len(), 1, "{woken:?}");
    assert!(woken[0].contains("failed:"), "{}", woken[0]);
}

#[test]
fn an_idle_turn_is_reminded_once_after_ten_minutes_and_a_second_wakes_the_bot() {
    let user = user();
    user.fake_script(json!({"turns": [
        {"when": "Fix the login.", "do": [{"say": "Looking at it."}]},
        {"when": "Check the logout too.", "do": [{"say": "Checking."}]}
    ]}));
    project(&user, "app");
    let (bot, mcp) = bot(&user, "Ada", "full");
    let (session, _) = led(&user, &mcp, "Fix the login.");
    eventually("its first turn", || turns(&user, &session) == 1);
    // The user's own message meanwhile, which the wake says.
    user.call(
        "agent.send",
        json!({"agent": session, "message": "Check the logout too."}),
    )
    .unwrap();
    eventually("its second turn", || turns(&user, &session) == 2);

    // Not yet ten minutes: nothing.
    user.call("test.advance", json!({"ms": 9 * 60 * 1000}))
        .unwrap();
    settle();
    assert!(delivered(&user, &session, "reminder").is_empty());

    user.call("test.advance", json!({"ms": 60 * 1000})).unwrap();

    eventually("the reminder", || {
        delivered(&user, &session, "reminder").len() == 1
    });
    let reminder = delivered(&user, &session, "reminder").remove(0);
    assert!(reminder.contains("report"), "{reminder}");
    assert!(reminder.contains("ask"), "{reminder}");
    // It names the bot it works for.
    assert!(
        reminder.contains("the bot Ada hears of your work only then"),
        "{reminder}"
    );
    assert!(!reminder.contains("this session's parent"), "{reminder}");
    eventually("the reminded turn", || turns(&user, &session) == 3);
    eventually("the bot woken", || !wakes(&user, &bot).is_empty());
    let woken = wakes(&user, &bot);
    assert_eq!(woken.len(), 1, "{woken:?}");
    assert!(
        woken[0].contains("went idle without reporting"),
        "{}",
        woken[0]
    );
    assert!(woken[0].contains("Check the logout too."), "{}", woken[0]);
    // Reminded once: ten more minutes say nothing more.
    user.call("test.advance", json!({"ms": 11 * 60 * 1000}))
        .unwrap();
    settle();
    assert_eq!(delivered(&user, &session, "reminder").len(), 1);
    assert_eq!(wakes(&user, &bot).len(), 1);
}

// A session that waits for something is not idle (#2231): no reminder, no wake, and its row for
// the bot says what it waits for.

/// The line of `session` in what the bot's `sessions` lists.
fn row(mcp: &Mcp, session: &str) -> String {
    let listed = mcp.call("sessions", json!({}));
    assert!(!listed.error, "{}", listed.text);
    listed
        .text
        .lines()
        .find(|line| line.contains(session))
        .unwrap_or_else(|| panic!("no {session} in {}", listed.text))
        .to_owned()
}

fn eleven_minutes(user: &User) {
    user.call("test.advance", json!({"ms": 11 * 60 * 1000}))
        .unwrap();
    settle();
}

/// The session `session` ended its turns waiting for `what`: after a while, and after one more
/// plain turn of it on the user's message, it was neither reminded nor said idle, and its row
/// says what it waits for.
fn waits_and_is_not_idle(user: &User, bot: &str, mcp: &Mcp, session: &str, what: &str) {
    let woken = wakes(user, bot).len();
    eleven_minutes(user);
    let before = turns(user, session);
    user.call("agent.send", json!({"agent": session, "message": "Go on."}))
        .unwrap();
    eventually("its turn on the user's message", || {
        turns(user, session) > before
    });
    eleven_minutes(user);
    eleven_minutes(user);

    let reminded = delivered(user, session, "reminder");
    assert!(reminded.is_empty(), "{reminded:?}");
    assert_eq!(wakes(user, bot).len(), woken, "{:?}", wakes(user, bot));
    let row = row(mcp, session);
    assert!(row.contains(&format!("waiting for {what}")), "{row}");
}

/// The project `app` on GitHub `acme/app`, its pull request #12 with a check running and its run
/// 78 going.
fn on_github(user: &User) {
    project(user, "app");
    let folder = user.path("work/app");
    let bare = user.path("remotes/app.git");
    user.git(
        &user.path(""),
        &["init", "--quiet", "--bare", bare.to_str().unwrap()],
    );
    user.git(
        &folder,
        &["remote", "add", "origin", bare.to_str().unwrap()],
    );
    user.git(&folder, &["push", "--quiet", "origin", "--all"]);
    user.git(
        &folder,
        &["remote", "set-url", "origin", "git@github.com:acme/app.git"],
    );
    user.call(
        "project.set_settings",
        json!({"name": "app", "repositories": [{"path": ".",
            "forge": {"kind": "github", "repository": "acme/app"}}]}),
    )
    .unwrap();
    user.gh_script(json!({
        "pulls": {"acme/app": {"app/login": {
            "number": 12, "title": "Fix the login", "state": "OPEN", "isDraft": false,
            "headRefName": "app/login", "baseRefName": "main",
            "headRefOid": "0123456789abcdef0123456789abcdef01234567",
            "url": "https://github.com/acme/app/pull/12",
            "statusCheckRollup": [{"__typename": "CheckRun", "name": "test",
                "status": "IN_PROGRESS", "conclusion": "",
                "detailsUrl": "https://github.com/acme/app/actions/runs/900/job/456"}],
            "comments": [], "reviews": [], "updatedAt": "2999-01-01T00:00:00Z"
        }}},
        "runs": {"acme/app": [{"databaseId": 78, "number": 3, "workflowName": "E2E",
            "displayTitle": "E2E", "status": "in_progress", "conclusion": "",
            "headBranch": "app/login", "event": "workflow_dispatch",
            "headSha": "0123456789abcdef0123456789abcdef01234567",
            "createdAt": "2026-11-01T11:00:00Z", "updatedAt": "2026-11-01T11:00:00Z",
            "startedAt": "2026-11-01T11:00:00Z",
            "url": "https://github.com/acme/app/actions/runs/78"}]},
        "run_views": {"acme/app": {"78": {"databaseId": 78, "number": 3, "workflowName": "E2E",
            "displayTitle": "E2E", "status": "in_progress", "conclusion": "",
            "headBranch": "app/login", "event": "workflow_dispatch",
            "headSha": "0123456789abcdef0123456789abcdef01234567",
            "createdAt": "2026-11-01T11:00:00Z", "updatedAt": "2026-11-01T11:00:00Z",
            "startedAt": "2026-11-01T11:00:00Z", "jobs": [],
            "url": "https://github.com/acme/app/actions/runs/78"}}}
    }));
}

/// A session of the bot Ada on GitHub's project, its first turn ended, which called `forge` with
/// `call`: the user, the bot's id and MCP session, and the session's id.
fn following(call: Value) -> (User, String, Mcp, String) {
    let user = User::with_fake_agent()
        .with_fake_gh()
        .with_env("FLOTTILLE_TEST_CLOCK", "1");
    on_github(&user);
    let (bot, mcp) = bot(&user, "Ada", "full");
    let (session, there) = led(&user, &mcp, "Fix the login.");
    eventually("its first turn", || turns(&user, &session) == 1);
    let answer = there.call("forge", call);
    assert!(!answer.error, "{}", answer.text);
    (user, bot, mcp, session)
}

#[test]
fn a_session_that_follows_a_pull_request_is_not_idle() {
    let (user, bot, mcp, session) =
        following(json!({"action": "subscribe", "number": 12, "events": ["checks"]}));

    waits_and_is_not_idle(&user, &bot, &mcp, &session, "#12: checks");
}

#[test]
fn a_session_that_follows_a_run_is_not_idle() {
    let (user, bot, mcp, session) = following(json!({"action": "follow_run", "run": 78}));

    waits_and_is_not_idle(&user, &bot, &mcp, &session, "run 78");
}

#[test]
fn a_session_whose_followed_pull_request_the_user_let_go_is_reminded() {
    let (user, _, _, session) =
        following(json!({"action": "subscribe", "number": 12, "events": ["checks"]}));
    user.call("agent.send", json!({"agent": session, "message": "Go on."}))
        .unwrap();
    eventually("its second turn", || turns(&user, &session) == 2);
    eleven_minutes(&user);
    assert!(delivered(&user, &session, "reminder").is_empty());
    let open = user.call("subscription.list", json!({})).unwrap()["subscriptions"].clone();
    let followed = open
        .as_array()
        .unwrap()
        .iter()
        .find(|open| open["agent"] == session.as_str())
        .unwrap()["id"]
        .clone();

    user.call("subscription.cancel", json!({"subscription": followed}))
        .unwrap();
    // Looked at twice: the news that ends a wait may be on its way.
    eleven_minutes(&user);
    eleven_minutes(&user);

    eventually("the reminder", || {
        delivered(&user, &session, "reminder").len() == 1
    });
}

#[test]
fn a_session_that_asked_to_be_woken_is_not_idle() {
    let user = user();
    user.fake_script(json!({"turns": [
        {"when": "Fix the login.", "do": [
            {"mcp": {"tool": "wake", "arguments": {"minutes": 120, "why": "the nightly build"}}},
            {"say": "I wait for the build."}]}
    ]}));
    project(&user, "app");
    let (bot, mcp) = bot(&user, "Ada", "full");
    let (session, _) = led(&user, &mcp, "Fix the login.");
    eventually("its first turn", || turns(&user, &session) == 1);

    waits_and_is_not_idle(&user, &bot, &mcp, &session, "its wake in");
}

#[test]
fn a_session_with_a_question_open_is_not_idle() {
    let user = user();
    user.fake_script(json!({"turns": [
        {"when": "Fix the login.", "do": [asks("Cover the logout too?"), {"say": "I asked."}]}
    ]}));
    project(&user, "app");
    let (bot, mcp) = bot(&user, "Ada", "full");
    let (session, _) = led(&user, &mcp, "Fix the login.");
    eventually("the question's wake", || wakes(&user, &bot).len() == 1);

    eleven_minutes(&user);
    eleven_minutes(&user);

    assert!(delivered(&user, &session, "reminder").is_empty());
    assert_eq!(wakes(&user, &bot).len(), 1);
    let row = row(&mcp, &session);
    assert!(row.contains("waiting for its bot's answer"), "{row}");
}

#[test]
fn a_session_with_a_held_request_is_not_idle() {
    let user = user();
    project(&user, "app");
    let outside = user.path("elsewhere/notes.md");
    std::fs::create_dir_all(outside.parent().unwrap()).unwrap();
    std::fs::write(&outside, "kept elsewhere\n").unwrap();
    let (bot, mcp) = bot(&user, "Ada", "full");
    let (session, there) = led(&user, &mcp, "Fix the login.");
    eventually("its first turn", || turns(&user, &session) == 1);
    user.call("agent.mode", json!({"agent": session, "mode": "ask"}))
        .unwrap();
    let read = there.call("fs_read", json!({"path": outside}));
    assert!(read.text.starts_with("Waiting for"), "{}", read.text);

    waits_and_is_not_idle(&user, &bot, &mcp, &session, "approval #");
}

#[test]
fn a_session_whose_agents_still_work_is_not_idle() {
    let user = user();
    user.fake_script(json!({"turns": [
        {"when": "Fix the login.", "do": [
            {"mcp": {"tool": "agent_launch", "arguments": {"kind": "child",
                "title": "Its tests", "brief": "Run the login tests now."}}},
            {"say": "My agent runs the tests."}]},
        // Its command runs, so that it is not taken for stuck as the clock moves.
        {"when": "Run the login tests now", "times": 1, "do": [
            {"mcp": {"tool": "run", "arguments": {"line": "sleep 300", "timeout": 1}}},
            {"hold": "release"}]}
    ]}));
    project(&user, "app");
    let (bot, mcp) = bot(&user, "Ada", "full");
    let (session, _) = led(&user, &mcp, "Fix the login.");
    eventually("its first turn", || turns(&user, &session) == 1);

    waits_and_is_not_idle(&user, &bot, &mcp, &session, "its agents: Its tests");
}

/// The project `app`, with a task that ends, `build`, and a server, `web`.
fn with_tasks(user: &User) {
    project(user, "app");
    let file = user.project_file("app");
    let mut text = std::fs::read_to_string(&file).unwrap();
    text.push_str(
        "\n[tasks.build]\nline = \"sleep 300\"\n\n[tasks.web]\nline = \"sleep 300\"\nserve = true\n",
    );
    std::fs::write(&file, text).unwrap();
}

#[test]
fn a_session_whose_command_still_runs_is_not_idle() {
    let user = user();
    with_tasks(&user);
    let (bot, mcp) = bot(&user, "Ada", "full");
    let (session, there) = led(&user, &mcp, "Fix the login.");
    eventually("its first turn", || turns(&user, &session) == 1);
    let run = there.call("run", json!({"task": "build", "timeout": 1}));
    assert!(run.text.contains("it keeps going"), "{}", run.text);

    waits_and_is_not_idle(&user, &bot, &mcp, &session, "its command `build`");
}

/// A session that left `run` going, which is no wait: it is reminded, then the bot is told it went
/// idle, and that `what` still runs.
fn is_told_idle_with(run: Value, what: &str) {
    let user = user();
    with_tasks(&user);
    let (bot, mcp) = bot(&user, "Ada", "full");
    let (session, there) = led(&user, &mcp, "Fix the login.");
    eventually("its first turn", || turns(&user, &session) == 1);
    let run = there.call("run", run);
    assert!(!run.error, "{}", run.text);

    eleven_minutes(&user);
    eleven_minutes(&user);

    eventually("the bot woken", || !wakes(&user, &bot).is_empty());
    let woken = wakes(&user, &bot).remove(0);
    assert!(
        woken.contains(&format!(
            "went idle without reporting ({what} still running)"
        )),
        "{woken}"
    );
    assert!(!row(&mcp, &session).contains("waiting for"));
}

#[test]
fn a_session_whose_server_runs_is_idle_and_its_bot_is_told_what_runs() {
    is_told_idle_with(json!({"task": "web"}), "its server `web`");
}

#[test]
fn a_line_whose_end_is_not_known_counts_for_a_time_only() {
    is_told_idle_with(
        json!({"line": "sleep 300", "timeout": 1}),
        "its command `sleep 300`",
    );
}

#[test]
fn a_task_that_never_ends_is_waited_for_six_hours() {
    let user = user();
    with_tasks(&user);
    let (bot, mcp) = bot(&user, "Ada", "full");
    let (session, there) = led(&user, &mcp, "Fix the login.");
    eventually("its first turn", || turns(&user, &session) == 1);
    there.call("run", json!({"task": "build", "timeout": 1}));
    eleven_minutes(&user);
    assert!(wakes(&user, &bot).is_empty());

    user.call("test.advance", json!({"ms": 6 * 60 * 60 * 1000}))
        .unwrap();
    settle();
    eleven_minutes(&user);

    eventually("the bot woken", || !wakes(&user, &bot).is_empty());
    let woken = wakes(&user, &bot).remove(0);
    assert!(
        woken.contains("(its command `build` still running)"),
        "{woken}"
    );
}

#[test]
fn a_notice_queued_that_wakes_nobody_is_no_wait() {
    let user = user();
    project(&user, "app");
    let (bot, mcp) = bot(&user, "Ada", "full");
    let (session, _) = led(&user, &mcp, "Fix the login.");
    eventually("its first turn", || turns(&user, &session) == 1);
    user.call("agent.mode", json!({"agent": session, "mode": "ask"}))
        .unwrap();
    let queued = store(&user).deliveries(&session, "queued").unwrap();
    assert!(
        queued.iter().any(|notice| notice.kind == "mode"),
        "{queued:?}"
    );

    eleven_minutes(&user);

    eventually("the bot woken", || !wakes(&user, &bot).is_empty());
    assert_eq!(delivered(&user, &session, "reminder").len(), 1);
}

#[test]
fn a_session_whose_agent_sits_idle_is_told_idle() {
    let user = user();
    user.fake_script(json!({"turns": [
        {"when": "Fix the login.", "do": [
            {"mcp": {"tool": "agent_launch", "arguments": {"kind": "child",
                "title": "Its tests", "brief": "Run the login tests now."}}},
            {"say": "My agent runs the tests."}]}
    ]}));
    project(&user, "app");
    let (bot, mcp) = bot(&user, "Ada", "full");
    let (session, _) = led(&user, &mcp, "Fix the login.");
    // Its agent ends two turns with no report: the session is told, and does nothing of it.
    eventually("the session told its agent is idle", || {
        delivered(&user, &session, "child-idle").len() == 1
    });
    eventually("its turn on it", || turns(&user, &session) >= 2);
    assert!(!row(&mcp, &session).contains("waiting for"));

    eleven_minutes(&user);
    eleven_minutes(&user);

    eventually("the bot woken", || !wakes(&user, &bot).is_empty());
    assert_eq!(delivered(&user, &session, "reminder").len(), 1);
}

#[test]
fn a_session_whose_agent_at_rest_itself_waits_is_not_idle() {
    let user = user();
    user.fake_script(json!({"turns": [
        {"when": "Fix the login.", "do": [
            {"mcp": {"tool": "agent_launch", "arguments": {"kind": "child",
                "title": "Its build", "brief": "Build the login now."}}},
            {"say": "My agent builds it."}]},
        {"when": "Build the login now", "times": 1, "do": [
            {"mcp": {"tool": "run", "arguments": {"task": "build", "timeout": 1}}}]}
    ]}));
    with_tasks(&user);
    let (bot, mcp) = bot(&user, "Ada", "full");
    let (session, _) = led(&user, &mcp, "Fix the login.");
    eventually("its agent reminded, at rest", || {
        let agents = user.call("agent.list", json!({})).unwrap()["agents"].clone();
        agents.as_array().unwrap().iter().any(|agent| {
            agent["title"] == "Its build"
                && agent["state"] == "idle"
                && turns(&user, agent["id"].as_str().unwrap()) >= 1
        })
    });

    waits_and_is_not_idle(&user, &bot, &mcp, &session, "its agents: Its build");
}

#[test]
fn a_session_that_leads_one_that_waits_is_not_idle() {
    let user = user();
    user.fake_script(json!({"turns": [
        {"when": "Cover the logout.", "do": [
            {"mcp": {"tool": "wake", "arguments": {"minutes": 600, "why": "the nightly build"}}},
            {"say": "I wait for the build."}]}
    ]}));
    project(&user, "app");
    let (bot, mcp) = bot(&user, "Ada", "full");
    let (session, there) = led(&user, &mcp, "Fix the login.");
    eventually("its first turn", || turns(&user, &session) == 1);
    let launched = there.call(
        "agent_launch",
        json!({"kind": "led", "title": "Logout", "brief": "Cover the logout."}),
    );
    assert!(!launched.error, "{}", launched.text);
    for request in requests(&user) {
        user.call("approval.approve", json!({"number": request["number"]}))
            .unwrap();
    }
    eventually("the one it leads waits", || {
        user.call("subscription.list", json!({})).unwrap()["subscriptions"]
            .as_array()
            .unwrap()
            .iter()
            .any(|open| open["source"] == "timer")
    });

    waits_and_is_not_idle(&user, &bot, &mcp, &session, "its agents: Logout");
}

#[test]
fn a_session_that_asked_for_a_vault_entry_is_not_idle() {
    let user = user();
    project(&user, "app");
    user.call(
        "vault.set",
        json!({"name": "seen", "secret": "s33n-by-the-project", "project": "app"}),
    )
    .unwrap();
    let (bot, mcp) = bot(&user, "Ada", "full");
    let (session, there) = led(&user, &mcp, "Fix the login.");
    eventually("its first turn", || turns(&user, &session) == 1);
    let asked = there.call(
        "vault",
        json!({"action": "ask", "name": "staging-login", "why": "to try the login"}),
    );
    assert!(!asked.error, "{}", asked.text);

    waits_and_is_not_idle(&user, &bot, &mcp, &session, "the vault entry staging-login");
}

/// GitHub cannot be read for `acme/app`, or can again.
fn unreadable(user: &User, on: bool) {
    let file = user.path("gh/script.json");
    let mut script: Value = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
    match on {
        true => script["fail"] = json!({"acme/app": "HTTP 401: Bad credentials"}),
        false => drop(script.as_object_mut().unwrap().remove("fail")),
    }
    user.gh_script(script);
    let _ = user.call("items.refresh", json!({"project": "app"}));
}

#[test]
fn a_followed_pull_request_that_can_no_longer_be_read_is_told_once_and_is_no_wait() {
    let (user, bot, mcp, session) =
        following(json!({"action": "subscribe", "number": 12, "events": ["checks"]}));
    assert!(row(&mcp, &session).contains("waiting for #12: checks"));

    let told = || delivered(&user, &session, "subscription");
    unreadable(&user, true);
    user.call("test.advance", json!({"ms": 29 * 60 * 1000}))
        .unwrap();
    unreadable(&user, true);
    settle();
    assert!(told().is_empty(), "a blip is no news: {:?}", told());
    user.call("test.advance", json!({"ms": 60 * 1000})).unwrap();
    unreadable(&user, true);
    unreadable(&user, true);

    eventually("the session told", || !told().is_empty());
    assert_eq!(told().len(), 1, "{:?}", told());
    assert!(told()[0].contains("It cannot be read now"), "{:?}", told());
    assert!(!row(&mcp, &session).contains("waiting for"));
    eventually("its turn on it", || turns(&user, &session) == 2);
    eleven_minutes(&user);
    eleven_minutes(&user);
    eventually("the bot woken", || wakes(&user, &bot).len() == 1);

    // Read again, it is a wait again, and nothing more is said.
    unreadable(&user, false);
    assert!(row(&mcp, &session).contains("waiting for #12: checks"));
    assert_eq!(told().len(), 1, "{:?}", told());
}

#[test]
fn a_followed_run_that_can_no_longer_be_read_is_told_after_the_same_thirty_minutes() {
    let (user, _, mcp, session) = following(json!({"action": "follow_run", "run": 78}));

    let told = || delivered(&user, &session, "subscription");
    unreadable(&user, true);
    user.call("test.advance", json!({"ms": 29 * 60 * 1000}))
        .unwrap();
    unreadable(&user, true);
    settle();
    assert!(told().is_empty(), "a blip is no news: {:?}", told());
    assert!(row(&mcp, &session).contains("waiting for run 78"));
    user.call("test.advance", json!({"ms": 60 * 1000})).unwrap();
    unreadable(&user, true);
    unreadable(&user, true);

    eventually("the session told", || !told().is_empty());
    assert_eq!(told().len(), 1, "{:?}", told());
    assert!(told()[0].contains("It cannot be read now"), "{:?}", told());
    assert!(!row(&mcp, &session).contains("waiting for"));

    unreadable(&user, false);
    assert!(row(&mcp, &session).contains("waiting for run 78"));
    assert_eq!(told().len(), 1, "{:?}", told());
}

#[test]
fn a_followed_pull_request_of_a_repository_no_longer_declared_is_told_once() {
    let user = User::with_fake_agent()
        .with_fake_gh()
        .with_fetcher()
        .with_env("FLOTTILLE_TEST_CLOCK", "1");
    on_github(&user);
    let (_, mcp) = bot(&user, "Ada", "full");
    let (session, there) = led(&user, &mcp, "Fix the login.");
    eventually("its first turn", || turns(&user, &session) == 1);
    let answer = there.call(
        "forge",
        json!({"action": "subscribe", "number": 12, "events": ["checks"]}),
    );
    assert!(!answer.error, "{}", answer.text);

    user.call(
        "project.set_settings",
        json!({"name": "app", "repositories": [{"path": "."}]}),
    )
    .unwrap();

    let told = || delivered(&user, &session, "subscription");
    eventually("the session told", || !told().is_empty());
    eleven_minutes(&user);
    assert_eq!(told().len(), 1, "{:?}", told());
    assert!(told()[0].contains("no longer declared"), "{:?}", told());
    assert!(!row(&mcp, &session).contains("waiting for #12"));
}

/// The daemon killed and started again, as a crash and the next command do.
fn restart(user: &User) {
    let daemon = user.status()["pid"].as_u64().unwrap();
    // SAFETY: kill has no memory precondition.
    unsafe { libc::kill(daemon as i32, libc::SIGKILL) };
    eventually("the daemon's death", || {
        !std::path::Path::new(&format!("/proc/{daemon}")).exists()
    });
    user.status();
}

/// What `session` waits for, as the lists of the clients say it.
fn waits_for(user: &User, session: &str) -> Value {
    let listed = user.call("agent.list", json!({})).unwrap();
    listed["agents"]
        .as_array()
        .unwrap()
        .iter()
        .find(|agent| agent["id"] == session)
        .unwrap()["waits_for"]
        .clone()
}

#[test]
fn a_session_that_waits_is_not_idle_after_a_restart() {
    let (user, bot, _, session) =
        following(json!({"action": "subscribe", "number": 12, "events": ["checks"]}));

    restart(&user);
    eleven_minutes(&user);
    eleven_minutes(&user);

    assert!(delivered(&user, &session, "reminder").is_empty());
    assert!(wakes(&user, &bot).is_empty());
    assert_eq!(waits_for(&user, &session), "waiting for #12: checks");
}

/// A report of a session done but for its bot's own act.
fn reports_waiting(text: &str, act: &str) -> Value {
    json!({"mcp": {"tool": "report", "arguments": {"text": text, "waits_for": act}}})
}

#[test]
fn a_session_done_that_waits_for_its_bot_s_own_act_says_it_once() {
    let user = user();
    user.fake_script(json!({"turns": [
        {"when": "Fix the login.", "do": [
            reports_waiting("Pull request #12 is green.", "merge #12"), {"say": "Reported."}]}
    ]}));
    project(&user, "app");
    let (bot, mcp) = bot(&user, "Ada", "full");
    let (session, _) = led(&user, &mcp, "Fix the login.");
    eventually("the report's wake", || wakes(&user, &bot).len() == 1);
    let woken = wakes(&user, &bot).remove(0);
    assert!(
        woken.contains("It is done and waits for you: merge #12."),
        "{woken}"
    );

    waits_and_is_not_idle(&user, &bot, &mcp, &session, "its bot: merge #12");

    // The bot did it and says so: the session waits for nothing more, and is told idle as any.
    let before = turns(&user, &session);
    let sent = mcp.call(
        "session_send",
        json!({"session": session, "text": "Merged."}),
    );
    assert!(!sent.error, "{}", sent.text);
    eventually("its turn on the bot's message", || {
        turns(&user, &session) == before + 1
    });
    assert!(!row(&mcp, &session).contains("waiting for"));
    eleven_minutes(&user);
    eventually("the reminder", || {
        delivered(&user, &session, "reminder").len() == 1
    });
}

#[test]
fn a_session_that_waits_for_its_bot_s_own_act_still_does_after_a_compaction_and_a_restart() {
    let user = user();
    user.fake_script(json!({"turns": [
        {"when": "Fix the login.", "times": 1, "do": [
            {"say": "The form posts to the API and shows its errors. ".repeat(60)},
            reports_waiting("Pull request #12 is green.", "merge #12"),
            {"usage": {"used": 60_000, "size": 200_000}}]}
    ]}));
    let user = user.with_compactor(json!([{"say": "## Goal\nFix the login."}]), "");
    project(&user, "app");
    let (bot, mcp) = bot(&user, "Ada", "full");
    let (session, _) = led(&user, &mcp, "Fix the login.");
    eventually("the report's wake", || wakes(&user, &bot).len() == 1);

    user.call("agent.compact", json!({"agent": session}))
        .unwrap();
    eventually("the compaction", || {
        !store(&user)
            .last_agent_events(&session, "agent.compacted", 1)
            .unwrap()
            .is_empty()
    });
    waits_and_is_not_idle(&user, &bot, &mcp, &session, "its bot: merge #12");
    restart(&user);
    eleven_minutes(&user);
    eleven_minutes(&user);

    assert_eq!(waits_for(&user, &session), "waiting for its bot: merge #12");
    assert!(delivered(&user, &session, "reminder").is_empty());
    assert_eq!(wakes(&user, &bot).len(), 1);
}

#[test]
fn a_report_that_waits_for_a_bot_is_refused_where_no_bot_leads() {
    let user = user();
    project(&user, "app");
    let opened = user.received_requests("session/new").len();
    user.call("agent.run", json!({"project": "app", "message": "hello"}))
        .unwrap();
    let (url, authorization) = server_of(&user, opened);
    let mcp = Mcp::initialize(&url, &authorization);

    let refused = mcp.call("report", json!({"text": "Done.", "waits_for": "merge #12"}));

    assert!(refused.error, "{}", refused.text);
    assert!(
        refused.text.contains("a bot's child session"),
        "{}",
        refused.text
    );
}

#[test]
fn a_session_that_waits_for_nothing_is_still_told_once() {
    let user = user();
    project(&user, "app");
    let (bot, mcp) = bot(&user, "Ada", "full");
    let (session, _) = led(&user, &mcp, "Fix the login.");
    eventually("its first turn", || turns(&user, &session) == 1);
    assert!(!row(&mcp, &session).contains("waiting for"));

    eleven_minutes(&user);
    eventually("the bot woken", || !wakes(&user, &bot).is_empty());
    eleven_minutes(&user);
    eleven_minutes(&user);

    assert_eq!(delivered(&user, &session, "reminder").len(), 1);
    let woken = wakes(&user, &bot);
    assert_eq!(woken.len(), 1, "{woken:?}");
    assert!(
        woken[0].contains("went idle without reporting"),
        "{}",
        woken[0]
    );
}

#[test]
fn the_bot_removed_its_session_stays_at_rest_unchanged() {
    let user = user();
    user.fake_script(json!({"turns": [
        {"when": "Fix the login.", "do": [{"say": "On it."}]}
    ]}));
    project(&user, "app");
    let (bot, mcp) = bot(&user, "Ada", "full");
    let (session, _) = led(&user, &mcp, "Fix the login.");
    eventually("its first turn", || turns(&user, &session) == 1);
    let before = turns(&user, &session);

    user.call("bot.remove", json!({"bot": bot})).unwrap();

    settle();
    let agent = shown(&user, &session);
    assert_eq!(agent["state"], "idle", "{agent}");
    assert_eq!(agent["title"], "Login");
    assert_eq!(turns(&user, &session), before);
    // Nothing is said to it: it stays as it was.
    assert!(delivered(&user, &session, "unfollowed").is_empty());
}

#[test]
fn a_bot_s_session_has_no_detach() {
    let user = user();
    project(&user, "app");
    let (_, mcp) = bot(&user, "Ada", "full");
    let (session, _) = led(&user, &mcp, "Fix the login.");

    let refused = user.call("agent.detach", json!({"agent": session}));

    let (_, failure) = refused.unwrap_err();
    assert!(failure.contains("bot"), "{failure}");
    assert!(shown(&user, &session)["led_by"].is_string());
}

#[test]
fn a_session_the_bot_did_not_launch_in_its_scope_never_wakes_it() {
    let user = user();
    user.fake_script(json!({"turns": [
        {"when": "hello", "do": [reports("Done."), asks("Anything else?"), {"say": "ok"}]}
    ]}));
    project(&user, "app");
    let (bot, _) = bot(&user, "Ada", "full");
    let wakes_before = wakes(&user, &bot).len();

    let started = user
        .call("agent.run", json!({"project": "app", "message": "hello"}))
        .unwrap();
    let id = started["agent"]["id"].as_str().unwrap().to_owned();
    eventually("its turn", || turns(&user, &id) == 1);
    settle();

    assert_eq!(wakes(&user, &bot).len(), wakes_before);
}

#[test]
fn a_led_session_restarted_gets_a_byte_identical_system_prompt() {
    let user = user().with_env("FLOTTILLE_IDLE_RELEASE_MS", "300");
    user.fake_script(json!({"turns": [
        {"when": "Fix the login.", "do": [{"say": "On it."}]},
        {"when": "Go on.", "do": [{"say": "Going on."}]}
    ]}));
    project(&user, "app");
    let (_, mcp) = bot(&user, "Ada", "full");
    let bots_folder = user.received_requests("session/new")[0]["params"]["cwd"].clone();
    let (session, _) = led(&user, &mcp, "Fix the login.");
    eventually("its release", || {
        !store(&user)
            .last_agent_events(&session, "agent.released", 10)
            .unwrap()
            .is_empty()
    });

    user.call("agent.send", json!({"agent": session, "message": "Go on."}))
        .unwrap();
    eventually("its second turn", || turns(&user, &session) == 2);

    let opened: Vec<String> = user
        .received()
        .into_iter()
        .map(|entry| entry["received"].clone())
        .filter(|request| {
            matches!(
                request["method"].as_str(),
                Some("session/new" | "session/resume" | "session/load")
            ) && request["params"]["cwd"] != bots_folder
        })
        .map(|request| request["params"]["_meta"].to_string())
        .collect();
    assert_eq!(opened.len(), 2, "{opened:#?}");
    assert_eq!(opened[0], opened[1]);
}

#[test]
fn two_bots_write_to_one_session_in_order_and_each_reads_the_other_s_framed_as_its() {
    let user = user();
    user.fake_script(json!({"turns": [
        {"when": "Fix the login.", "do": [{"say": "On it."}]}
    ]}));
    project(&user, "app");
    let (ada, ada_mcp) = bot(&user, "Ada", "full");
    let (bea, bea_mcp) = bot(&user, "Bea", "full");
    let (session, _) = led(&user, &ada_mcp, "Fix the login.");
    eventually("its first turn", || turns(&user, &session) == 1);

    let first = ada_mcp.call(
        "session_send",
        json!({"session": session, "text": "Use the new token store."}),
    );
    let second = bea_mcp.call(
        "session_send",
        json!({"session": session, "text": "Keep the old cookie name."}),
    );

    assert!(!first.error, "{}", first.text);
    assert!(!second.error, "{}", second.text);
    let mut written = delivered(&user, &session, "session");
    written.reverse();
    assert_eq!(written.len(), 2, "{written:?}");
    assert!(
        written[0].starts_with("Ada wrote to this session:"),
        "{written:?}"
    );
    assert!(written[0].contains("Use the new token store."));
    assert!(
        written[1].starts_with("Bea wrote to this session:"),
        "{written:?}"
    );
    assert!(written[1].contains("Keep the old cookie name."));
    // The session works for Ada, not for Bea: it is told once who Bea is.
    assert!(!written[0].contains(BOT_IS), "{written:?}");
    assert!(
        written[1].contains(&format!("Bea{BOT_IS} it manages work for them.")),
        "{written:?}"
    );
    eventually("both taken", || turns(&user, &session) >= 2);

    let read = ada_mcp.call("session_read", json!({"session": session}));
    assert!(!read.error, "{}", read.text);
    let theirs = read
        .text
        .find("Keep the old cookie name.")
        .expect("Bea's message in Ada's read");
    // Bea's words, without the line Flottille added for the session.
    assert!(!read.text.contains(BOT_IS), "{}", read.text);
    let mine = read
        .text
        .find("Use the new token store.")
        .expect("Ada's own message in her read");
    assert!(mine < theirs, "{}", read.text);
    assert!(
        read.text.contains(&format!(
            "said by the bot Bea (agent {bea}), with session_send"
        )),
        "{}",
        read.text
    );
    let read = bea_mcp.call("session_read", json!({"session": session}));
    assert!(
        read.text.contains(&format!(
            "said by the bot Ada (agent {ada}), with session_send"
        )),
        "{}",
        read.text
    );
    assert!(
        read.text.contains("said by you, with session_send"),
        "{}",
        read.text
    );
}

const SAM: &str = "Sam";
const NOTES: &str = "Talk to me in French, short and direct.";

/// What the user says of themselves, which a session a bot launched is never told.
fn about(user: &User) {
    user.call(
        "about.set",
        json!({"name": SAM, "pronouns": "he/him", "notes": NOTES}),
    )
    .unwrap();
}

fn instructions(user: &User, id: &str) -> String {
    store(user).agent(id).unwrap().unwrap().instructions
}

#[test]
fn a_session_a_bot_launched_works_for_the_bot_and_is_never_told_about_the_user() {
    let user = user();
    user.fake_script(json!({"turns": [
        {"when": "Fix the login.", "do": [{"say": "On it."}]}
    ]}));
    project(&user, "app");
    about(&user);
    let (bot, mcp) = bot(&user, "Zephyrine", "full");

    let (answer, session) = launch(
        &user,
        &mcp,
        json!({"kind": "led", "title": "Login", "brief": "Fix the login.",
            "base": "base branch", "new_workspace": "login"}),
    );

    assert!(!answer.error, "{}", answer.text);
    let (session, _) = session.unwrap();
    let told = instructions(&user, &session);
    assert!(!told.contains("# About the user"), "{told}");
    assert!(!told.contains(SAM) && !told.contains(NOTES), "{told}");
    for said in [
        "You work for the bot Zephyrine",
        "your result goes to Zephyrine with report",
        "your questions to Zephyrine with ask",
        // The user may look in and write to it, but it does not address them.
        "the user may look in or write to you, but you do not address them",
        "a short work log",
        "When the user writes to you, answer them",
        // It owns its workspace, its sub-agents and its cleanup.
        "The workspace login is yours",
        "your own helpers",
        "once your work is merged, remove it",
    ] {
        assert!(told.contains(said), "lacks {said:?}: {told}");
    }
    assert!(!told.contains("you never talk to the user"), "{told}");
    // The bot keeps About you: it is the one that talks to the user.
    let its_own = instructions(&user, &bot);
    assert!(its_own.contains("# About the user") && its_own.contains(NOTES));
}

#[test]
fn a_session_the_user_opened_is_still_told_about_the_user_and_works_for_no_bot() {
    let user = user();
    user.fake_script(json!({"turns": [
        {"when": "Fix the login.", "do": [{"say": "On it."}]}
    ]}));
    project(&user, "app");
    about(&user);
    let (_, _) = bot(&user, "Zephyrine", "full");

    let opened = user
        .call(
            "agent.run",
            json!({"project": "app", "message": "Fix the login."}),
        )
        .unwrap();

    let told = instructions(&user, opened["agent"]["id"].as_str().unwrap());
    assert!(told.contains("# About the user"), "{told}");
    assert!(told.contains(SAM) && told.contains(NOTES), "{told}");
    assert!(
        !told.contains("Zephyrine") && !told.contains("work for the bot"),
        "{told}"
    );
}

#[test]
fn a_session_led_by_another_session_not_a_bot_is_unchanged() {
    let user = user();
    user.fake_script(json!({"turns": [
        {"when": "Lead it.", "do": [{"say": "Leading."}]},
        {"when": "Fix the login.", "do": [{"say": "On it."}]}
    ]}));
    project(&user, "app");
    about(&user);
    let opened = user.received_requests("session/new").len();
    let lead = user
        .call(
            "agent.run",
            json!({"project": "app", "message": "Lead it."}),
        )
        .unwrap()["agent"]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let (url, authorization) = server_of(&user, opened);
    user.call("agent.mode", json!({"agent": lead, "mode": "full"}))
        .unwrap();
    eventually("its first turn", || turns(&user, &lead) == 1);
    let mcp = Mcp::initialize(&url, &authorization);

    let answer = mcp.call(
        "agent_launch",
        json!({"kind": "led", "title": "Login", "brief": "Fix the login."}),
    );
    assert!(!answer.error, "{}", answer.text);
    let session = user.call("agent.list", json!({})).unwrap()["agents"]
        .as_array()
        .unwrap()
        .iter()
        .find(|agent| agent["title"] == "Login")
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_owned();
    eventually("its first message", || {
        !delivered(&user, &session, "launched").is_empty()
    });

    let told = instructions(&user, &session);
    assert!(
        told.contains("# About the user") && told.contains(NOTES),
        "{told}"
    );
    assert!(told.contains("you never talk to the user"), "{told}");
    assert!(!told.contains("work for the bot"), "{told}");
    let (_, first) = store(&user)
        .last_deliveries(&session, 64)
        .unwrap()
        .into_iter()
        .map(|delivery| (delivery.kind, delivery.body))
        .find(|(kind, _)| kind == "launched")
        .unwrap();
    assert!(
        first.contains(&format!("the parent of this session is agent {lead}")),
        "{first}"
    );
    assert!(!first.contains("the bot"), "{first}");
}

#[test]
fn the_bot_s_messages_in_its_session_name_the_bot() {
    let user = user();
    user.fake_script(json!({"turns": [
        {"when": "Fix the login.", "do": [{"say": "On it."}]}
    ]}));
    project(&user, "app");
    let (bot, mcp) = bot(&user, "Zephyrine", "full");
    let (session, _) = led(&user, &mcp, "Fix the login.");
    eventually("its first turn", || turns(&user, &session) == 1);

    let sent = mcp.call(
        "session_send",
        json!({"session": session, "text": "Use the new token store."}),
    );

    assert!(!sent.error, "{}", sent.text);
    // A session does not write to a bot: the one it leads answers by its ask and its report.
    assert!(sent.text.contains("as its ask"), "{}", sent.text);
    assert!(!sent.text.contains("[flottille:session]"), "{}", sent.text);
    let named = "Zephyrine";
    let written = delivered(&user, &session, "session");
    // By its name alone, as one names someone: never an agent id, and never told who it is to
    // the session that works for it.
    assert!(!written[0].contains(&bot), "{written:?}");
    assert!(!written[0].contains(BOT_IS), "{written:?}");
    assert!(
        written[0].starts_with(&format!("{named} wrote to this session:")),
        "{written:?}"
    );
    let first = delivered(&user, &session, "launched");
    assert!(
        first[0].starts_with(&format!("{named} started")),
        "{first:?}"
    );
    // Where its questions go names the bot too.
    assert!(
        first[0].contains("the parent of this session is the bot Zephyrine"),
        "{first:?}"
    );
}

/// What follows a bot's name in the line that says once who it is.
const BOT_IS: &str = " is the user's bot:";

/// The bot `bot` writes `text` to `session` with `session_send`, allowed by the user when it is
/// held, until it is delivered: what the bot was answered, at once or once it was allowed.
fn bot_writes(user: &User, bot: &str, mcp: &Mcp, session: &str, text: &str) -> String {
    let sent = mcp.call("session_send", json!({"session": session, "text": text}));
    assert!(!sent.error, "{}", sent.text);
    let held = sent
        .text
        .split_once("request #")
        .and_then(|(_, rest)| rest.split(|c: char| !c.is_ascii_digit()).next())
        .and_then(|number| number.parse::<u64>().ok());
    if let Some(number) = held {
        user.call("approval.approve", json!({"number": number}))
            .unwrap();
    }
    eventually("the message delivered", || {
        delivered(user, session, "session")
            .iter()
            .any(|body| body.contains(text))
    });
    if held.is_none() {
        return sent.text;
    }
    let done = || {
        store(user)
            .last_deliveries(bot, 64)
            .unwrap()
            .into_iter()
            .map(|delivery| delivery.body)
            .find(|body| body.contains("Sent to "))
    };
    eventually("the bot told it was sent", || done().is_some());
    done().unwrap()
}

#[test]
fn a_bot_s_message_to_a_session_the_user_opened_says_once_who_the_bot_is() {
    let user = user();
    user.fake_script(json!({"turns": [
        {"when": "hello", "do": [{"say": "Hi."}]}
    ]}));
    project(&user, "app");
    let (bot, mcp) = bot(&user, "Ada", "full");
    let started = user
        .call("agent.run", json!({"project": "app", "message": "hello"}))
        .unwrap();
    let session = started["agent"]["id"].as_str().unwrap().to_owned();
    eventually("its turn", || turns(&user, &session) == 1);

    let mut answers = Vec::new();
    for text in ["The release is on Friday.", "And the freeze on Thursday."] {
        answers.push(bot_writes(&user, &bot, &mcp, &session, text));
    }

    let mut written = delivered(&user, &session, "session");
    written.reverse();
    assert!(
        written[0].starts_with("Ada wrote to this session:"),
        "{written:?}"
    );
    assert!(!written[0].contains(&bot), "{written:?}");
    assert!(
        written[0].contains("Ada is the user's bot: it manages work for them."),
        "{written:?}"
    );
    assert!(
        written[1].starts_with("Ada wrote to this session:"),
        "{written:?}"
    );
    assert!(!written[1].contains(BOT_IS), "told once: {written:?}");
    // How an answer reaches a bot it does not write to and does not wake.
    assert!(
        written[0].contains("answer here, in your turn")
            && written[0].contains("Ada reads it with session_read"),
        "{written:?}"
    );
    // The bot is told no answer comes to it by itself, never a [flottille:session] message.
    for answer in &answers {
        assert!(
            answer.contains("read its answer with session_read")
                && !answer.contains("[flottille:session]"),
            "{answer}"
        );
    }
}

#[test]
fn a_session_send_to_a_bot_s_name_is_refused_as_a_bot_s_never_as_no_session() {
    let user = user();
    user.fake_script(json!({"turns": [
        {"when": "Fix the login.", "do": [{"say": "On it."}]}
    ]}));
    project(&user, "app");
    let (_, mcp) = bot(&user, "Ada", "full");
    let (_, session_mcp) = led(&user, &mcp, "Fix the login.");

    let refused = session_mcp.call(
        "session_send",
        json!({"session": "Ada", "text": "Done, the token store is in."}),
    );

    assert!(refused.error, "{}", refused.text);
    assert!(
        refused
            .text
            .contains("Ada is the user's bot, not a session"),
        "{}",
        refused.text
    );
    assert!(!refused.text.contains("no session"), "{}", refused.text);
    // Ada leads it: its answers reach her by its report and its ask, which wake her.
    assert!(
        refused.text.contains("report your result with report")
            && refused.text.contains("ask what you need with ask"),
        "{}",
        refused.text
    );
}

#[test]
fn a_session_send_to_the_id_of_the_bot_that_leads_it_is_told_to_report_or_ask() {
    let user = user();
    user.fake_script(json!({"turns": [
        {"when": "Fix the login.", "do": [{"say": "On it."}]}
    ]}));
    project(&user, "app");
    let (ada, mcp) = bot(&user, "Ada", "full");
    let (_, session_mcp) = led(&user, &mcp, "Fix the login.");

    let refused = session_mcp.call("session_send", json!({"session": ada, "text": "Done."}));

    assert!(refused.error, "{}", refused.text);
    assert!(
        refused.text.contains("is a bot, not a session")
            && refused.text.contains("report your result with report")
            && refused.text.contains("ask what you need with ask"),
        "{}",
        refused.text
    );
}

/// A session the user opened in `app`, once it ended its first turn: its id.
fn user_session(user: &User) -> String {
    let started = user
        .call("agent.run", json!({"project": "app", "message": "hello"}))
        .unwrap();
    let session = started["agent"]["id"].as_str().unwrap().to_owned();
    eventually("its turn", || turns(user, &session) >= 1);
    session
}

/// The messages written to `session` that end with the line saying who the bot `name` is.
fn told_who(user: &User, session: &str, name: &str) -> usize {
    let line = format!("\n\n{}", flottille_protocol::words::who_the_bot_is(name));
    delivered(user, session, "session")
        .iter()
        .filter(|body| body.ends_with(&line))
        .count()
}

#[test]
fn a_send_to_a_bot_s_name_gives_the_id_of_the_session_titled_so() {
    let user = user();
    user.fake_script(json!({"turns": [
        {"when": "Fix the login.", "do": [{"say": "On it."}]},
        {"when": "hello", "do": [{"say": "Hi."}]}
    ]}));
    project(&user, "app");
    let (_, mcp) = bot(&user, "Ada", "full");
    let (_, session_mcp) = led(&user, &mcp, "Fix the login.");
    let titled = user_session(&user);
    user.call("agent.rename", json!({"agent": titled, "title": "Ada"}))
        .unwrap();

    let refused = session_mcp.call("session_send", json!({"session": "Ada", "text": "Done."}));

    assert!(refused.error, "{}", refused.text);
    assert!(
        refused
            .text
            .contains("Ada is the user's bot, not a session"),
        "{}",
        refused.text
    );
    assert!(
        refused.text.contains(&format!(
            "The session titled so is named by its id: {titled}."
        )),
        "{}",
        refused.text
    );
}

#[test]
fn bots_named_bot_and_release_bot_are_each_told_once() {
    let user = user();
    user.fake_script(json!({"turns": [
        {"when": "hello", "do": [{"say": "Hi."}]}
    ]}));
    project(&user, "app");
    let (release, release_mcp) = bot(&user, "Release Bot", "full");
    let (plain, plain_mcp) = bot(&user, "Bot", "full");
    let session = user_session(&user);

    bot_writes(
        &user,
        &release,
        &release_mcp,
        &session,
        "The release is on Friday.",
    );
    bot_writes(
        &user,
        &plain,
        &plain_mcp,
        &session,
        "The freeze is on Thursday.",
    );
    bot_writes(
        &user,
        &plain,
        &plain_mcp,
        &session,
        "And the tag on Monday.",
    );

    assert_eq!(told_who(&user, &session, "Release Bot"), 1);
    assert_eq!(told_who(&user, &session, "Bot"), 1);
}

#[test]
fn a_bot_renamed_is_told_once_under_its_new_name() {
    let user = user();
    user.fake_script(json!({"turns": [
        {"when": "hello", "do": [{"say": "Hi."}]}
    ]}));
    project(&user, "app");
    let (bot, mcp) = bot(&user, "Ada", "full");
    let session = user_session(&user);
    bot_writes(&user, &bot, &mcp, &session, "The release is on Friday.");

    user.call("bot.set", json!({"bot": bot, "name": "Eve"}))
        .unwrap();
    bot_writes(&user, &bot, &mcp, &session, "The freeze is on Thursday.");
    bot_writes(&user, &bot, &mcp, &session, "And the tag on Monday.");

    assert_eq!(told_who(&user, &session, "Ada"), 1);
    assert_eq!(told_who(&user, &session, "Eve"), 1);
    let last = delivered(&user, &session, "session").remove(0);
    assert!(last.starts_with("Eve wrote to this session:"), "{last}");
}

#[test]
fn a_session_the_bot_wrote_to_before_it_was_told_who_the_bot_is_is_told_once_now() {
    let user = user();
    user.fake_script(json!({"turns": [
        {"when": "hello", "do": [{"say": "Hi."}]}
    ]}));
    project(&user, "app");
    let (bot, mcp) = bot(&user, "Ada", "full");
    let started = user
        .call("agent.run", json!({"project": "app", "message": "hello"}))
        .unwrap();
    let session = started["agent"]["id"].as_str().unwrap().to_owned();
    eventually("its turn", || turns(&user, &session) == 1);
    // A message Ada wrote before sessions were told who a bot is, as it was then said.
    Store::open(&user.path("state/flottille/flottille.db"))
        .unwrap()
        .deliver(&flottille_core::approval::Delivery {
            id: format!("session-{bot}-before"),
            agent: session.clone(),
            kind: "session".into(),
            body: format!("\"Ada\" (agent {bot}) wrote to this session:\n\nHello."),
            urgency: flottille_core::approval::URGENT.into(),
            state: "sent".into(),
            created_at: 1,
            sent_at: Some(1),
            images: Vec::new(),
            typed: None,
            commands: Vec::new(),
            quotes: Vec::new(),
            seen: Default::default(),
            came: Vec::new(),
        })
        .unwrap();

    bot_writes(&user, &bot, &mcp, &session, "The release is on Friday.");
    bot_writes(&user, &bot, &mcp, &session, "And the freeze on Thursday.");

    let written: Vec<String> = delivered(&user, &session, "session")
        .into_iter()
        .filter(|body| body.contains(BOT_IS))
        .collect();
    assert_eq!(written.len(), 1, "{written:?}");
    assert!(
        written[0].contains("The release is on Friday."),
        "{written:?}"
    );
}

#[test]
fn a_launch_in_another_project_of_its_scope_is_judged_in_its_mode_not_held() {
    let user = user();
    project(&user, "app");
    project(&user, "site");
    let (_, mcp) = bot(&user, "Ada", "ask");

    let (answer, _) = launch(
        &user,
        &mcp,
        json!({"kind": "led", "project": "site", "title": "Fonts", "brief": "Make the fonts settable."}),
    );

    assert!(
        answer.text.starts_with("Waiting for the user's approval"),
        "{}",
        answer.text
    );
    let requests = requests(&user);
    assert_eq!(requests.len(), 1, "{requests:#?}");
    assert_eq!(requests[0]["tool"], "agent_launch");
    // A card of its mode, Ask, as a launch in a project of its scope: no request held for the user every time.
    assert_eq!(requests[0]["class"], "judge", "{:#?}", requests[0]);
}

#[test]
fn a_launch_in_another_project_of_its_scope_passes_in_full() {
    let user = user();
    user.fake_script(json!({"turns": [
        {"when": "Make the fonts settable.", "do": [{"say": "On it."}]}
    ]}));
    project(&user, "app");
    project(&user, "site");
    let (bot, mcp) = bot(&user, "Ada", "full");

    let (answer, session) = launch(
        &user,
        &mcp,
        json!({"kind": "led", "project": "site", "title": "Fonts", "brief": "Make the fonts settable."}),
    );

    assert!(!answer.error, "{}", answer.text);
    let (session, _) = session.unwrap();
    let agent = shown(&user, &session);
    assert_eq!(agent["project"], "site");
    assert_eq!(agent["led_by"], bot.as_str());
    assert!(requests(&user).is_empty());
}

#[test]
fn a_launch_in_a_project_out_of_its_scope_is_refused_before_the_gate() {
    let user = user();
    project(&user, "app");
    project(&user, "kit");
    let (bot, mcp) = bot(&user, "Ada", "ask");
    user.call("bot.set", json!({"bot": bot, "scope": ["app"]}))
        .unwrap();

    let (answer, _) = launch(
        &user,
        &mcp,
        json!({"kind": "led", "project": "kit", "title": "Fonts", "brief": "Make the fonts settable."}),
    );

    assert!(answer.error, "{}", answer.text);
    assert_eq!(
        answer.text,
        "refused: kit is not in this bot's scope (app): the user changes it in the bot's settings"
    );
    assert!(requests(&user).is_empty());
}

#[test]
fn a_bot_s_session_runs_on_the_session_model_of_its_settings() {
    let user = user();
    user.fake_script(json!({"models": ["fake-large", "fake-small"], "turns": [
        {"when": "Fix the login.", "do": [{"say": "On it."}]}
    ]}));
    project(&user, "app");
    let (bot, mcp) = bot(&user, "Ada", "full");
    user.call(
        "bot.set",
        json!({"bot": bot, "models": {"sessions": "fake-small"}}),
    )
    .unwrap();

    let (session, _) = led(&user, &mcp, "Fix the login.");

    let shown = user.call("agent.show", json!({"agent": session})).unwrap();
    assert_eq!(shown["agent"]["chosen"]["model"], "fake-small", "{shown:#}");
}

#[test]
fn a_bot_s_agent_launch_offers_sessions_that_wake_it_when_their_work_ends_and_its_agents() {
    let user = user();
    project(&user, "app");
    let (_, mcp) = bot(&user, "Ada", "full");

    let tool = mcp
        .tools()
        .into_iter()
        .find(|tool| tool["name"] == "agent_launch")
        .unwrap();

    let description = tool["description"].as_str().unwrap();
    assert!(
        !description.contains("wakes you at each end"),
        "{description}"
    );
    assert!(
        description.contains("never at each end of its turns"),
        "{description}"
    );
    assert!(!description.contains("held for the user"), "{description}");
    assert!(
        description.contains("project: one of your scope"),
        "{description}"
    );
    assert_eq!(
        tool["inputSchema"]["properties"]["kind"]["enum"],
        json!(["session", "helper"])
    );
    // It leads every session it launches: nothing offers it to let one go.
    assert!(!tool.to_string().contains("handed"), "{tool}");
}

/// The bot each turn recorded was for, by its agent: its id and its name then.
fn bots_of_turns(user: &User) -> Vec<(String, Option<String>, Option<String>)> {
    let rows = store(user).turn_usage().unwrap();
    rows.into_iter()
        .map(|row| (row.agent, row.bot, row.bot_name))
        .collect()
}

/// #2706: what a bot, the session it launched and that session's helper used is the bot's, and
/// stays so once the bot is removed; the user's own session is no bot's.
#[test]
fn a_bot_its_session_and_that_session_s_helper_count_for_the_bot() {
    let user = user();
    user.fake_script(json!({"turns": [
        {"when": "Fix the login.", "times": 1, "do": [
            {"mcp": {"tool": "agent_launch", "arguments": {"kind": "child", "title": "Tests",
                "brief": "Run the login tests."}}},
            {"say": "Handed to a helper."}]},
        {"when": "Run the login tests.", "times": 1, "do": [
            {"mcp": {"tool": "report", "arguments": {"text": "Green."}}}, {"say": "Green."}]}
    ]}));
    project(&user, "app");
    let (bot, mcp) = bot(&user, "Ada", "full");
    let (session, _) = led(&user, &mcp, "Fix the login.");
    let mine = user
        .call("agent.run", json!({"project": "app", "message": "Hello."}))
        .unwrap()["agent"]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let recorded = |agent: &str| {
        bots_of_turns(&user)
            .into_iter()
            .find(|(of, _, _)| of == agent)
    };
    eventually("a turn of each", || {
        let turns = bots_of_turns(&user);
        let known = [&bot, &session, &mine];
        known
            .iter()
            .all(|id| turns.iter().any(|(of, _, _)| of == *id))
            && turns.iter().any(|(of, _, _)| !known.contains(&of))
    });

    let turns = bots_of_turns(&user);
    for (agent, of, name) in &turns {
        let expected = match *agent == mine {
            true => (Some(""), None),
            false => (Some(bot.as_str()), Some("Ada")),
        };
        assert_eq!((of.as_deref(), name.as_deref()), expected, "{turns:#?}");
    }

    user.call("bot.remove", json!({"bot": bot})).unwrap();
    assert_eq!(
        recorded(&session).unwrap().1.as_deref(),
        Some(bot.as_str()),
        "{turns:#?}"
    );
    let stats = user.call("usage.stats", json!({"by": "bot"})).unwrap();
    let groups = stats["groups"].as_array().unwrap();
    assert!(
        groups
            .iter()
            .any(|group| group["key"] == bot.as_str() && group["title"] == "Ada"),
        "{stats}"
    );
}
