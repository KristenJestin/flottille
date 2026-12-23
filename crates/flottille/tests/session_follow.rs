//! The scenarios of following a session (`docs/tools.md`, "Following a session", "Sessions that
//! talk to each other"): the pilot of a led session is woken when a turn of it asks or reports,
//! and when it ends, and two sessions that write to each other without the user pause. The fake
//! ACP agent, temporary folders, no real agent.
use crate::common;

use std::time::{Duration, Instant};

use common::User;
use common::mcp::{Answer, Mcp, server_of};
use flottille_core::store::Store;
use serde_json::{Value, json};

/// The kind of the delivery that wakes a starting agent.
const WAKE: &str = "session-turn-ended";

/// A project `app` on GitHub over a throwaway repository, and a root of it in Full (nothing is judged
/// here), its first turn ended: its id and its MCP session.
fn lead(user: &User) -> (String, Mcp) {
    on_github(user);
    let opened = user.received_requests("session/new").len();
    let answer = user
        .call("agent.run", json!({"project": "app", "message": "hello"}))
        .unwrap();
    let id = answer["agent"]["id"].as_str().unwrap().to_owned();
    let (url, authorization) = server_of(user, opened);
    user.call("agent.mode", json!({"agent": id, "mode": "full"}))
        .unwrap();
    eventually("its first turn", || turns(user, &id) == 1);
    (id, Mcp::initialize(&url, &authorization))
}

/// The project on GitHub (the forge of its one repository, `acme/app`), its remote a throwaway
/// bare repository.
fn on_github(user: &User) {
    let folder = user.path("work/app");
    user.git_init(&folder);
    std::fs::write(folder.join("README.md"), "app\n").unwrap();
    user.git(&folder, &["add", "."]);
    user.git(&folder, &["commit", "--quiet", "-m", "start"]);
    let remote = user.path("remotes/app.git");
    user.git(
        &user.path(""),
        &["init", "--quiet", "--bare", remote.to_str().unwrap()],
    );
    user.git(
        &folder,
        &["remote", "add", "origin", remote.to_str().unwrap()],
    );
    user.git(&folder, &["push", "--quiet", "origin", "main"]);
    user.git(
        &folder,
        &["remote", "set-url", "origin", "git@github.com:acme/app.git"],
    );
    user.call("project.add", json!({"folder": folder, "name": "app"}))
        .unwrap();
    user.call(
        "project.set_settings",
        json!({"name": "app",
            "repositories": [{"path": ".", "forge": {"kind": "github", "repository": "acme/app"}}]}),
    )
    .unwrap();
}

/// What the fake `gh` knows: a pull request, so that `forge show` has something to read.
fn pulls(user: &User) {
    user.gh_script(json!({"pulls": {"acme/app": {"app/login": {
        "number": 12, "title": "Add the login page", "state": "OPEN", "isDraft": false,
        "baseRefName": "main", "url": "https://github.com/acme/app/pull/12",
        "statusCheckRollup": [], "comments": [], "reviews": []}}}}));
}

fn store(user: &User) -> Store {
    Store::open_read_only(&user.path("state/flottille/flottille.db")).unwrap()
}

fn eventually(what: &str, check: impl Fn() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(20);
    while !check() {
        assert!(Instant::now() < deadline, "{what} never happened");
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// How many turns of the agent ended.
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

fn wakes(user: &User, agent: &str) -> Vec<String> {
    delivered(user, agent, WAKE)
}

/// A pause long enough for a wake that was going to come to have come.
fn settle() {
    std::thread::sleep(Duration::from_millis(600));
}

/// What the lead gets when it starts a session titled `title` of `kind`: the answer, and the
/// session's id and MCP session once it started.
fn launch(
    user: &User,
    mcp: &Mcp,
    title: &str,
    brief: &str,
    kind: &str,
) -> (Answer, Option<(String, Mcp)>) {
    let opened = user.received_requests("session/new").len();
    let arguments = json!({"kind": kind, "title": title, "brief": brief});
    let answer = mcp.call("agent_launch", arguments);
    if answer.error {
        return (answer, None);
    }
    let (url, authorization) = server_of(user, opened);
    let id = agents(user)
        .into_iter()
        .find(|a| a["title"] == title)
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_owned();
    (answer, Some((id, Mcp::initialize(&url, &authorization))))
}

fn agents(user: &User) -> Vec<Value> {
    user.call("agent.list", json!({})).unwrap()["agents"]
        .as_array()
        .unwrap()
        .clone()
}

fn ask(question: &str) -> Value {
    json!({"mcp": {"tool": "ask", "arguments": {"question": question}}})
}

/// What the agents play: a led session asks at each turn of its own, so that each wake says it
/// asked its pilot; the lead's own turns ask nothing.
fn asking() -> Value {
    json!({"turns": [
        {"when": "Fix the login.", "do": [ask("Which scope?"), {"say": "I asked."}]},
        {"when": "wrote to this session", "do": [ask("Which scope now?"), {"say": "Asked again."}]},
        {"when": "Go on.", "do": [ask("Go on how?"), {"say": "Asked how."}]}
    ]})
}

/// A followed session whose first turn ended and woke its starter: the lead's id and MCP session,
/// the session's id and MCP session.
fn followed(user: &User, brief: &str) -> (String, Mcp, String, Mcp) {
    let (lead, mcp) = lead(user);
    let (answer, session) = launch(user, &mcp, "Login", brief, "led");
    assert!(!answer.error, "{}", answer.text);
    let (session, second) = session.unwrap();
    eventually("the first wake", || wakes(user, &lead).len() == 1);
    (lead, mcp, session, second)
}

fn subscriptions(user: &User, agent: &str) -> Vec<Value> {
    user.call("subscription.list", json!({})).unwrap()["subscriptions"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|s| s["agent"] == agent)
        .cloned()
        .collect()
}

fn inbox(user: &User) -> Vec<Value> {
    user.call("inbox.list", json!({})).unwrap()["entries"]
        .as_array()
        .unwrap()
        .clone()
}

#[test]
fn a_led_session_wakes_its_pilot_at_each_question_with_its_last_message() {
    let user = User::with_fake_agent();
    user.fake_script(json!({"turns": [
        {"when": "Fix the login.", "do": [ask("Scope?"), {"say": "Should the logout be covered too?"}]},
        {"when": "Yes, cover it.", "do": [ask("Push?"), {"say": "Logout covered."}]}
    ]}));
    let (lead, _, session, _) = followed(&user, "Fix the login.");

    let woken = wakes(&user, &lead).remove(0);
    for word in [
        "\"Login\"",
        session.as_str(),
        "asked you",
        "Should the logout be covered too?",
    ] {
        assert!(woken.contains(word), "{word}: {woken}");
    }
    user.call(
        "agent.send",
        json!({"agent": session, "message": "Yes, cover it."}),
    )
    .unwrap();
    eventually("the second wake", || wakes(&user, &lead).len() == 2);
    let woken = wakes(&user, &lead).remove(0);
    assert!(woken.contains("Logout covered."), "{woken}");
    assert!(!woken.contains("Should the logout"), "{woken}");
}

#[test]
fn a_lead_is_woken_when_its_led_session_ends_a_turn_without_asking() {
    let user = User::with_fake_agent();
    user.fake_script(json!({"turns": [
        {"when": "Fix the login.", "do": [{"say": "Login fixed, nothing left to ask."}]}
    ]}));
    let (lead, mcp) = lead(&user);

    let (answer, session) = launch(&user, &mcp, "Login", "Fix the login.", "led");

    assert!(!answer.error, "{}", answer.text);
    let (session, _) = session.unwrap();
    eventually("the session's turn", || turns(&user, &session) == 1);
    eventually("the wake", || wakes(&user, &lead).len() == 1);
    let woken = wakes(&user, &lead).remove(0);
    for word in [
        "\"Login\"",
        session.as_str(),
        "ended a turn",
        "Login fixed, nothing left to ask.",
    ] {
        assert!(woken.contains(word), "{word}: {woken}");
    }
    assert!(!woken.contains("asked you"), "{woken}");
    assert!(!woken.contains("it reported"), "{woken}");
}

#[test]
fn a_lead_is_woken_once_when_the_turn_asks_and_ends() {
    let user = User::with_fake_agent();
    user.fake_script(json!({"turns": [
        {"when": "Fix the login.", "do": [ask("Scope?"), {"say": "Should the logout be covered too?"}]}
    ]}));
    let (lead, _, _, _) = followed(&user, "Fix the login.");

    settle();

    let woken = wakes(&user, &lead);
    assert_eq!(woken.len(), 1, "{woken:?}");
    assert!(woken[0].contains("asked you"), "{}", woken[0]);
}

#[test]
fn a_long_last_message_is_cut_and_the_cut_is_said() {
    let user = User::with_fake_agent();
    user.fake_script(json!({"turns": [
        {"when": "Fix the login.", "do": [ask("Scope?"), {"say": "word ".repeat(2_000)}]}
    ]}));

    let (lead, _, _, _) = followed(&user, "Fix the login.");

    let woken = wakes(&user, &lead).remove(0);
    assert!(woken.chars().count() < 4_000, "{}", woken.chars().count());
    assert!(woken.contains("cut"), "{woken}");
}

#[test]
fn a_turn_that_ends_with_a_question_or_a_report_says_so() {
    let user = User::with_fake_agent();
    user.fake_script(json!({"turns": [
        {"when": "Ask it.", "do": [
            {"mcp": {"tool": "ask_user", "arguments": {"question": "Commit now?"}}},
            {"say": "I asked."}]},
        {"when": "Report it.", "do": [
            {"mcp": {"tool": "report", "arguments": {"text": "All done."}}},
            {"say": "Reported."}]}
    ]}));
    let (lead, mcp) = lead(&user);
    let (_, asking) = launch(&user, &mcp, "Asking", "Ask it.", "led");
    let (_, reporting) = launch(&user, &mcp, "Reporting", "Report it.", "led");
    assert!(asking.is_some() && reporting.is_some());

    eventually("the question's wake, the report's and its end's", || {
        wakes(&user, &lead).len() == 3
    });

    let woken = wakes(&user, &lead).join("\n---\n");
    assert!(woken.contains("asked you"), "{woken}");
    assert!(woken.contains("reported"), "{woken}");
}

#[test]
fn an_unfollowed_session_wakes_nobody() {
    let user = User::with_fake_agent();
    let (lead, mcp) = lead(&user);

    let (answer, session) = launch(&user, &mcp, "Login", "Fix the login.", "handed");

    assert!(!answer.error, "{}", answer.text);
    assert!(answer.text.contains("handed over"), "{}", answer.text);
    let (session, _) = session.unwrap();
    eventually("the session's turn", || turns(&user, &session) == 1);
    settle();
    assert!(wakes(&user, &lead).is_empty());
    assert!(subscriptions(&user, &lead).is_empty());
}

#[test]
fn the_starter_answers_a_followed_session_with_session_send() {
    let user = User::with_fake_agent();
    user.fake_script(asking());
    let (lead, mcp, session, _) = followed(&user, "Fix the login.");

    let sent = mcp.call(
        "session_send",
        json!({"session": session, "text": "The brief says: no push."}),
    );

    assert!(!sent.error, "{}", sent.text);
    eventually("the answer in the session", || {
        delivered(&user, &session, "session")
            .iter()
            .any(|body| body.contains("The brief says: no push."))
    });
    let body = delivered(&user, &session, "session").remove(0);
    assert!(
        body.starts_with(&format!(
            "the session (agent {lead}) wrote to this session:"
        )),
        "{body}"
    );
    // The turn the answer started is followed too.
    eventually("the wake of the answered turn", || {
        wakes(&user, &lead).len() == 2
    });
}

#[test]
fn the_following_shows_in_the_starters_subscriptions_and_in_show() {
    let user = User::with_fake_agent().with_fake_gh();
    user.fake_script(asking());
    pulls(&user);
    let (lead, mcp, session, _) = followed(&user, "Fix the login.");

    let listed = subscriptions(&user, &lead);

    assert_eq!(listed.len(), 1, "{listed:?}");
    assert_eq!(listed[0]["source"], "session");
    let named = listed[0]["named"].as_str().unwrap();
    assert!(
        named.contains("Login") && named.contains(&session),
        "{named}"
    );
    let shown = mcp.call("forge", json!({"action": "show", "number": 12}));
    assert!(shown.text.contains("Login"), "{}", shown.text);
    assert!(shown.text.contains(&session), "{}", shown.text);
}

#[test]
fn a_pilot_that_unsubscribes_with_a_question_open_hands_it_to_the_user() {
    let user = User::with_fake_agent().with_fake_gh();
    user.fake_script(asking());
    pulls(&user);
    let (_, mcp, session, _) = followed(&user, "Fix the login.");
    let questions = || -> Vec<Value> {
        inbox(&user)
            .into_iter()
            .filter(|e| e["kind"] == "question" && e["agent"] == session.as_str())
            .collect()
    };
    assert!(questions().is_empty());

    let ended = mcp.call(
        "forge",
        json!({"action": "unsubscribe", "session": session}),
    );

    assert!(!ended.error, "{}", ended.text);
    eventually("the question in the inbox", || questions().len() == 1);
    assert_eq!(questions()[0]["text"], "Which scope?");
    eventually("the session told", || {
        !delivered(&user, &session, "unfollowed").is_empty()
    });
    settle();
    let told = delivered(&user, &session, "unfollowed");
    assert_eq!(told.len(), 1, "{told:?}");
    assert!(told[0].contains("went to the user"), "{}", told[0]);
}

#[test]
fn unsubscribe_ends_the_following() {
    let user = User::with_fake_agent().with_fake_gh();
    user.fake_script(asking());
    pulls(&user);
    let (lead, mcp, session, _) = followed(&user, "Fix the login.");

    let ended = mcp.call(
        "forge",
        json!({"action": "unsubscribe", "session": session}),
    );

    assert!(!ended.error, "{}", ended.text);
    assert!(subscriptions(&user, &lead).is_empty());
    user.call("agent.send", json!({"agent": session, "message": "Go on."}))
        .unwrap();
    eventually("the session's next turn", || turns(&user, &session) == 2);
    settle();
    assert_eq!(wakes(&user, &lead).len(), 1);
    let again = mcp.call(
        "forge",
        json!({"action": "unsubscribe", "session": session}),
    );
    assert!(again.error, "{}", again.text);
}

#[test]
fn the_following_ends_with_the_session() {
    let user = User::with_fake_agent();
    user.fake_script(asking());
    let (lead, _, session, _) = followed(&user, "Fix the login.");

    user.call("agent.stop", json!({"agent": session})).unwrap();

    eventually("the following over", || {
        subscriptions(&user, &lead).is_empty()
    });
    eventually("the wake that says it ended", || {
        wakes(&user, &lead).len() == 2
    });
    let woken = wakes(&user, &lead).remove(0);
    assert!(woken.contains("Your following of it is over"), "{woken}");
    assert!(!woken.contains("ended a turn"), "{woken}");
}

#[test]
fn the_following_ends_with_the_starter() {
    let user = User::with_fake_agent();
    user.fake_script(asking());
    let (lead, _, _, _) = followed(&user, "Fix the login.");

    user.call("agent.stop", json!({"agent": lead})).unwrap();

    eventually("the following over", || {
        subscriptions(&user, &lead).is_empty()
    });
}

/// Both sides write once more: the lead to the session when `to_session`, else the session to the
/// lead. It returns once the receiver's turn ended.
fn write(user: &User, from: &Mcp, to: &str, text: &str) {
    let before = turns(user, to);
    let sent = from.call("session_send", json!({"session": to, "text": text}));
    assert!(!sent.error, "{}", sent.text);
    eventually("the receiver's turn", || turns(user, to) > before);
}

/// The exchanges after which a following pauses (`EXCHANGES` of the daemon, which a test cannot
/// reach: the daemon is a binary).
const EXCHANGES: usize = 50;

/// `count` exchanges more, starting with the session's message to the lead and alternating, so
/// that the last of an even number is the lead's: the one a pause leaves without its wake.
fn exchange(user: &User, mcp: &Mcp, session: &str, second: &Mcp, lead: &str, count: usize) {
    for i in 0..count {
        match i % 2 {
            0 => write(user, second, lead, "from the session"),
            _ => write(user, mcp, session, "from the lead"),
        }
    }
}

#[test]
fn fifty_exchanges_without_the_user_pause_the_following_and_say_so() {
    let user = User::with_fake_agent();
    user.fake_script(asking());
    let (lead, mcp, session, second) = followed(&user, "Fix the login.");

    exchange(&user, &mcp, &session, &second, &lead, EXCHANGES - 1);
    settle();
    assert!(
        inbox(&user).iter().all(|e| e["kind"] != "paused"),
        "paused before the fiftieth"
    );
    // The wake of the first question, and one for each message of the lead's.
    eventually("the wakes", || {
        wakes(&user, &lead).len() == 1 + EXCHANGES / 2 - 1
    });
    write(&user, &mcp, &session, "the fiftieth");

    eventually("the inbox says it", || {
        inbox(&user).iter().any(|e| e["kind"] == "paused")
    });
    settle();
    assert_eq!(
        wakes(&user, &lead).len(),
        EXCHANGES / 2,
        "a paused following woke"
    );
    let entry = inbox(&user)
        .into_iter()
        .find(|e| e["kind"] == "paused")
        .unwrap();
    let text = entry["text"].as_str().unwrap();
    assert!(text.contains(&session) && text.contains(&lead), "{text}");
    assert!(text.contains("without you"), "{text}");
    assert!(text.contains("message"), "{text}");
}

#[test]
fn a_user_message_resumes_a_paused_following() {
    let user = User::with_fake_agent();
    user.fake_script(asking());
    let (lead, mcp, session, second) = followed(&user, "Fix the login.");
    pause(&user, &mcp, &session, &second, &lead);
    settle();
    let paused = wakes(&user, &lead).len();

    user.call("agent.send", json!({"agent": session, "message": "Go on."}))
        .unwrap();

    eventually("a wake again", || wakes(&user, &lead).len() == paused + 1);
    // The count starts again: three more exchanges do not pause it.
    write(&user, &mcp, &session, "six");
    write(&user, &second, &lead, "seven");
    write(&user, &mcp, &session, "eight");
    eventually("a wake again", || wakes(&user, &lead).len() == paused + 3);
}

#[test]
fn the_descriptions_say_where_a_question_goes() {
    let user = User::with_fake_agent();
    user.fake_script(asking());
    let (lead, mcp, session, second) = followed(&user, "Fix the login.");
    let opened = user.received_requests("session/new").len();
    let child = mcp.call(
        "agent_launch",
        json!({"kind": "child", "title": "worker", "brief": "Write the tests."}),
    );
    assert!(!child.error, "{}", child.text);
    let (url, authorization) = server_of(&user, opened);
    let worker = Mcp::initialize(&url, &authorization);
    let description = |tools: &[Value], name: &str| -> String {
        tools
            .iter()
            .find(|t| t["name"] == name)
            .unwrap_or_else(|| panic!("no tool {name}"))["description"]
            .as_str()
            .unwrap()
            .to_owned()
    };

    let tools = mcp.tools();
    for name in ["ask", "report", "session_send"] {
        let said = description(&tools, name);
        assert!(said.chars().count() < 2_048, "{name}: {said}");
        assert!(name == "ask" || said.contains("ask"), "{name}: {said}");
        assert!(said.contains("follow-up"), "{name}: {said}");
    }
    let tools = second.tools();
    let ask = description(&tools, "ask");
    assert!(ask.contains("goes to the agent that leads"), "{ask}");
    assert!(ask.contains("session_send"), "{ask}");
    let launched = delivered(&user, &session, "launched").remove(0);
    assert!(launched.contains("ask"), "{launched}");
    assert!(
        launched.contains(&format!("led by agent {lead}")),
        "{launched}"
    );
    assert!(launched.contains("follow-up"), "{launched}");
    assert!(launched.contains("Fix the login."), "{launched}");
    // A child's goes to its parent.
    let tools = worker.tools();
    for name in ["ask", "report"] {
        let said = description(&tools, name);
        assert!(said.chars().count() < 2_048, "{name}: {said}");
        assert!(said.contains("follow-up"), "{name}: {said}");
    }
    assert!(description(&tools, "ask").contains("goes to your parent"));
}

/// The fifty exchanges that pause the following of the session by the lead.
fn pause(user: &User, mcp: &Mcp, session: &str, second: &Mcp, lead: &str) {
    exchange(user, mcp, session, second, lead, EXCHANGES);
    eventually("the inbox says it", || {
        inbox(user).iter().any(|e| e["kind"] == "paused")
    });
}

/// What a `session_send` of `from` to `to` is answered, the receiver's turns unchanged.
fn refused_write(user: &User, from: &Mcp, to: &str) -> String {
    let before = turns(user, to);
    let sent = from.call("session_send", json!({"session": to, "text": "again"}));
    assert!(sent.error, "{}", sent.text);
    settle();
    assert_eq!(turns(user, to), before, "a refused message started a turn");
    sent.text
}

#[test]
fn a_session_send_between_a_paused_pair_is_refused_naming_why() {
    let user = User::with_fake_agent();
    user.fake_script(asking());
    let (lead, mcp, session, second) = followed(&user, "Fix the login.");
    pause(&user, &mcp, &session, &second, &lead);

    for refused in [
        refused_write(&user, &mcp, &session),
        refused_write(&user, &second, &lead),
    ] {
        assert!(
            refused.starts_with(
                "refused: paused: you two wrote to each other fifty times without the user; \
                 wait for their message"
            ),
            "{refused}"
        );
    }

    user.call("agent.send", json!({"agent": lead, "message": "Go on."}))
        .unwrap();
    eventually("the lead's turn", || turns(&user, &lead) >= 2);
    write(&user, &mcp, &session, "six");
    write(&user, &second, &lead, "seven");
}

#[test]
fn the_last_message_is_of_the_turn_that_ended() {
    let user = User::with_fake_agent();
    user.fake_script(json!({"turns": [
        {"when": "Fix the login.", "do": [ask("Scope?"), {"say": "Should the logout be covered too?"}]},
        {"when": "Report it.", "do": [
            {"mcp": {"tool": "report", "arguments": {"text": "All done."}}}]}
    ]}));
    let (lead, _, session, _) = followed(&user, "Fix the login.");

    user.call(
        "agent.send",
        json!({"agent": session, "message": "Report it."}),
    )
    .unwrap();

    eventually("the report's wake, then the end's", || {
        wakes(&user, &lead).len() == 3
    });
    assert!(wakes(&user, &lead)[1].contains("it reported"));
    let woken = wakes(&user, &lead).remove(0);
    assert!(woken.contains("(no message this turn)"), "{woken}");
    assert!(!woken.contains("Should the logout"), "{woken}");
}

#[test]
fn it_asked_you_only_in_the_turn_that_asked() {
    let user = User::with_fake_agent();
    user.fake_script(json!({"turns": [
        {"when": "Ask it.", "do": [ask("Commit now?"), {"say": "I asked."}]},
        {"when": "The brief says", "do": [
            {"mcp": {"tool": "report", "arguments": {"text": "Done."}}},
            {"say": "Understood."}]}
    ]}));
    let (lead, mcp, session, _) = followed(&user, "Ask it.");
    assert!(wakes(&user, &lead)[0].contains("asked you"));

    write(&user, &mcp, &session, "The brief says: no push.");

    eventually("the report's wake, then the end's", || {
        wakes(&user, &lead).len() == 3
    });
    assert!(wakes(&user, &lead)[1].contains("it reported"));
    let woken = wakes(&user, &lead).remove(0);
    assert!(!woken.contains("asked you"), "{woken}");
    assert!(!woken.contains("Commit now?"), "{woken}");
}

#[test]
fn a_turn_that_wrote_to_its_starter_does_not_wake_it_again() {
    let user = User::with_fake_agent();
    let (lead, mcp) = lead(&user);
    user.fake_script(json!({"turns": [
        {"when": "Fix the login.", "do": [
            {"mcp": {"tool": "session_send",
                "arguments": {"session": lead, "text": "Which branch?"}}},
            {"say": "I asked my starter."}]}
    ]}));

    let (answer, session) = launch(&user, &mcp, "Login", "Fix the login.", "led");

    assert!(!answer.error, "{}", answer.text);
    let (session, _) = session.unwrap();
    eventually("the session's turn", || turns(&user, &session) == 1);
    eventually("its message to the lead", || {
        delivered(&user, &lead, "session")
            .iter()
            .any(|body| body.contains("Which branch?"))
    });
    settle();
    assert!(wakes(&user, &lead).is_empty(), "{:?}", wakes(&user, &lead));
}

#[test]
fn a_secret_in_the_last_message_is_masked() {
    let user = User::with_fake_agent();
    user.fake_script(json!({"turns": [
        {"when": "Fix the login.", "do": [
            ask("Scope?"),
            {"say": "The token is ghp_fakefakefakefakefakefakefakefake0001 here."}]}
    ]}));

    let (lead, _, _, _) = followed(&user, "Fix the login.");

    let woken = wakes(&user, &lead).remove(0);
    assert!(woken.contains("The token is"), "{woken}");
    assert!(!woken.contains("ghp_fake"), "{woken}");
}

#[test]
fn the_pause_and_the_count_survive_a_restart() {
    let user = User::with_fake_agent();
    user.fake_script(asking());
    let (lead, mcp, session, second) = followed(&user, "Fix the login.");
    pause(&user, &mcp, &session, &second, &lead);

    assert!(user.run(&["daemon", "stop"]).status.success());

    let listed = subscriptions(&user, &lead);
    assert_eq!(listed.len(), 1, "{listed:?}");
    assert_eq!(listed[0]["paused"], true, "{listed:?}");
    let kept = store(&user).subscriptions().unwrap();
    assert_eq!(kept[0].seen["exchanges"], EXCHANGES, "{:?}", kept[0].seen);
}

#[test]
fn an_agent_cannot_resume_a_paused_following() {
    let user = User::with_fake_agent();
    user.fake_script(asking());
    let (lead, mcp, session, second) = followed(&user, "Fix the login.");
    pause(&user, &mcp, &session, &second, &lead);

    refused_write(&user, &mcp, &session);
    refused_write(&user, &second, &lead);
    for tools in [mcp.tools(), second.tools()] {
        assert!(
            tools
                .iter()
                .all(|t| !t["name"].as_str().unwrap().contains("resume")),
            "{tools:?}"
        );
    }
    assert_eq!(subscriptions(&user, &lead)[0]["paused"], true);

    // The user's Resume does what a message of theirs does, and the inbox says it resumed.
    let id = subscriptions(&user, &lead)[0]["id"].clone();
    user.call("subscription.resume", json!({"subscription": id}))
        .unwrap();
    assert_eq!(subscriptions(&user, &lead)[0]["paused"], false);
    let entry = inbox(&user)
        .into_iter()
        .find(|e| e["kind"] == "paused")
        .unwrap();
    assert_eq!(entry["resolved"], true, "{entry}");
    assert!(
        entry["text"].as_str().unwrap().contains("resumed since"),
        "{entry}"
    );
    write(&user, &mcp, &session, "six");
    assert!(
        user.call("subscription.resume", json!({"subscription": id}))
            .is_err(),
        "a following that is not paused is not resumed"
    );
}

#[test]
fn a_following_holds_neither_the_inactivity_sweep_nor_waiting_for() {
    let user = User::with_fake_agent().with_env("FLOTTILLE_TEST_CLOCK", "1");
    user.fake_script(asking());
    let (lead, _, _, _) = followed(&user, "Fix the login.");

    let tree = user.call("agent.tree", json!({"agent": lead})).unwrap();
    let entry = &tree["agents"][0];
    assert_eq!(entry["agent"]["id"], lead.as_str(), "{tree}");
    assert!(entry["waiting_on"].is_null(), "{tree}");
    assert!(
        entry["doing"].as_str().unwrap().starts_with("idle for"),
        "{tree}"
    );
    user.call("sessions.set", json!({"days": 3})).unwrap();
    user.call("test.advance", json!({"ms": 10 * 24 * 3_600_000u64}))
        .unwrap();

    eventually("the lead ended as inactive", || {
        user.call("agent.show", json!({"agent": lead})).unwrap()["agent"]["state"] == "ended"
    });
}

#[test]
fn unsubscribe_takes_the_followed_session_s_title() {
    let user = User::with_fake_agent().with_fake_gh();
    user.fake_script(asking());
    pulls(&user);
    let (lead, mcp, _, _) = followed(&user, "Fix the login.");

    let ended = mcp.call(
        "forge",
        json!({"action": "unsubscribe", "session": " LOGIN "}),
    );

    assert!(!ended.error, "{}", ended.text);
    assert!(subscriptions(&user, &lead).is_empty());
    let unknown = mcp.call(
        "forge",
        json!({"action": "unsubscribe", "session": "Nothing of the kind"}),
    );
    assert!(
        unknown.error
            && unknown.text.starts_with(
                "refused: no session of your project has the id or the title \"Nothing of the kind\": forge unsubscribe"
            ),
        "{}",
        unknown.text
    );
}

/// A call of the tool `tool` with `arguments`, in a turn of the fake agent.
fn call(tool: &str, arguments: Value) -> Value {
    json!({"mcp": {"tool": tool, "arguments": arguments}})
}

/// Connections on: a root may then propose entries, and so has the tool `vault` to ask for one
/// though its project sees no entry yet.
fn with_vault(user: &User) {
    user.call(
        "extension.set",
        json!({"name": "connections", "enabled": true}),
    )
    .unwrap();
}

/// The led session asks the user for the vault entry `staging-login`.
fn vault_ask() -> Value {
    call(
        "vault",
        json!({"action": "ask", "name": "staging-login", "why": "to sign in to staging"}),
    )
}

/// The requests for a vault entry that wait for the user.
fn vault_asks(user: &User) -> Vec<Value> {
    user.call("vault.asks", json!({})).unwrap()["asks"]
        .as_array()
        .unwrap()
        .clone()
}

/// The requests of `agent` held for the user.
fn held_for_the_user(user: &User, agent: &str) -> Vec<Value> {
    user.call("approval.list", json!({})).unwrap()["requests"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|request| request["agent"] == agent)
        .cloned()
        .collect()
}

/// The deliveries of `kind` stored for `agent`, newest first: their body and their id.
fn delivered_with_id(user: &User, agent: &str, kind: &str) -> Vec<(String, String)> {
    store(user)
        .last_deliveries(agent, 64)
        .unwrap()
        .into_iter()
        .filter(|delivery| delivery.kind == kind)
        .map(|delivery| (delivery.body, delivery.id))
        .collect()
}

/// The delivery `id` rings nobody: it waits, queued, for what wakes `agent` next, and is played
/// in that prompt beside it, never alone. The session told of the answer plays a turn, whose end
/// wakes the lead: that wake takes it.
fn taken_with_the_next_wake(user: &User, agent: &str, id: &str) {
    let delivery = store(user).delivery(id).unwrap().unwrap();
    assert_eq!(delivery.urgency, "between-turns", "{}", delivery.body);
    eventually("the next wake takes it", || {
        store(user).delivery(id).unwrap().unwrap().state == "sent"
    });
    let prompts = store(user)
        .last_agent_events(agent, "agent.prompted", 64)
        .unwrap();
    let with = prompts
        .iter()
        .find(|prompt| {
            prompt.data["deliveries"]
                .as_array()
                .is_some_and(|ids| ids.iter().any(|i| i == id))
        })
        .unwrap_or_else(|| panic!("no prompt took {id}"));
    let ids = with.data["deliveries"].as_array().unwrap();
    assert!(ids.len() > 1, "played alone: {ids:?}");
}

/// The kind of the delivery that tells a lead how the user answered its led session's request.
const ANSWERED: &str = "session-request-answered";

#[test]
fn a_lead_is_woken_with_the_question_its_led_session_asks_its_number_and_its_text() {
    let user = User::with_fake_agent();
    user.fake_script(json!({"turns": [
        {"when": "Fix the login.", "do": [ask("Which scope?"), {"say": "I asked."}]}
    ]}));

    let (lead, _, session, _) = followed(&user, "Fix the login.");

    let number = store(&user)
        .last_agent_events(&session, "agent.asked", 1)
        .unwrap()[0]
        .seq;
    let woken = wakes(&user, &lead).remove(0);
    for word in [
        "asked you",
        &format!("Its question to you (#{number}):"),
        "Which scope?",
    ] {
        assert!(woken.contains(word), "{word}: {woken}");
    }
}

#[test]
fn a_lead_is_woken_with_the_vault_entry_its_led_session_asks_its_number_and_its_reason() {
    let user = User::with_fake_agent();
    with_vault(&user);
    user.fake_script(json!({"turns": [
        {"when": "Fix the login.", "do": [vault_ask(),
            {"say": "Waiting for the user's answer on the vault entry."}]}
    ]}));

    let (lead, _, session, _) = followed(&user, "Fix the login.");

    let asks = vault_asks(&user);
    assert_eq!(asks.len(), 1, "{asks:?}");
    assert_eq!(asks[0]["agent"], session.as_str());
    let number = asks[0]["ask"].as_u64().unwrap();
    let woken = wakes(&user, &lead).remove(0);
    for word in [
        "ended a turn: it waits for the user.",
        "It waits for the user",
        &format!("request #{number}, a vault entry asked: staging-login: to sign in to staging"),
        "Waiting for the user's answer on the vault entry.",
    ] {
        assert!(woken.contains(word), "{word}: {woken}");
    }
}

#[test]
fn a_lead_is_woken_with_the_call_of_its_led_session_held_for_approval_its_number_and_its_reasons() {
    let user = User::with_fake_agent();
    user.fake_script(json!({"turns": [
        {"when": "Fix the login.", "do": [{"say": "Ready."}]},
        {"when": "Read the env.", "do": [call("fs_read", json!({"path": ".env"})),
            {"say": "Waiting for the user's approval."}]}
    ]}));
    let (lead, _, session, _) = followed(&user, "Fix the login.");
    user.call("agent.mode", json!({"agent": session, "mode": "ask"}))
        .unwrap();

    user.call(
        "agent.send",
        json!({"agent": session, "message": "Read the env."}),
    )
    .unwrap();

    eventually("the second wake", || wakes(&user, &lead).len() == 2);
    let held = held_for_the_user(&user, &session);
    assert_eq!(held.len(), 1, "{held:?}");
    let number = held[0]["number"].as_u64().unwrap();
    let reason = held[0]["reasons"][0].as_str().unwrap().to_owned();
    let woken = wakes(&user, &lead).remove(0);
    for word in [
        "ended a turn: it waits for the user.",
        &format!("request #{number}, a call held for approval: fs_read"),
        reason.as_str(),
    ] {
        assert!(woken.contains(word), "{word}: {woken}");
    }
}

#[test]
fn a_lead_is_woken_with_the_connection_its_led_session_asks_its_number_and_its_reason() {
    let user = User::with_fake_agent();
    user.call(
        "extension.set",
        json!({"name": "connections", "enabled": true}),
    )
    .unwrap();
    user.fake_script(json!({"turns": [
        {"when": "Fix the login.", "do": [
            call("connections", json!({"action": "add", "name": "notes", "about": "Notes.",
                "url": "https://notes.example.com/mcp"})),
            {"say": "Waiting for the user to accept the connection."}]}
    ]}));

    let (lead, _, session, _) = followed(&user, "Fix the login.");

    let held = held_for_the_user(&user, &session);
    assert_eq!(held.len(), 1, "{held:?}");
    let number = held[0]["number"].as_u64().unwrap();
    let woken = wakes(&user, &lead).remove(0);
    for word in [
        "ended a turn: it waits for the user.",
        &format!("request #{number}, a connection asked"),
        "Add the connection notes",
    ] {
        assert!(woken.contains(word), "{word}: {woken}");
    }
}

#[test]
fn a_session_with_no_lead_wakes_nobody_with_its_requests() {
    let user = User::with_fake_agent();
    with_vault(&user);
    on_github(&user);
    user.fake_script(json!({"turns": [
        {"when": "hello", "do": [vault_ask(), {"say": "Waiting for you."}]}
    ]}));

    let answer = user
        .call("agent.run", json!({"project": "app", "message": "hello"}))
        .unwrap();

    let id = answer["agent"]["id"].as_str().unwrap().to_owned();
    eventually("its turn", || turns(&user, &id) == 1);
    assert_eq!(vault_asks(&user).len(), 1);
    settle();
    for agent in agents(&user) {
        let agent = agent["id"].as_str().unwrap();
        assert!(wakes(&user, agent).is_empty(), "{agent} was woken");
        assert!(delivered(&user, agent, ANSWERED).is_empty(), "{agent}");
    }
}

#[test]
fn a_turn_that_wrote_to_its_starter_and_waits_for_the_user_wakes_it_with_the_request() {
    let user = User::with_fake_agent();
    with_vault(&user);
    let (lead, mcp) = lead(&user);
    user.fake_script(json!({"turns": [
        {"when": "Fix the login.", "do": [
            call("session_send", json!({"session": lead, "text": "I need a login."})),
            vault_ask(),
            {"say": "Waiting for the vault entry."}]}
    ]}));

    let (answer, session) = launch(&user, &mcp, "Login", "Fix the login.", "led");

    assert!(!answer.error, "{}", answer.text);
    eventually("the wake", || wakes(&user, &lead).len() == 1);
    let woken = wakes(&user, &lead).remove(0);
    assert!(
        woken.contains("a vault entry asked: staging-login"),
        "{woken}"
    );
    settle();
    assert_eq!(wakes(&user, &lead).len(), 1);
    drop(session);
}

#[test]
fn each_request_is_said_once_in_the_turn_that_asked_it() {
    let user = User::with_fake_agent();
    with_vault(&user);
    user.fake_script(json!({"turns": [
        {"when": "Fix the login.", "do": [vault_ask(), {"say": "Waiting."}]},
        {"when": "Go on.", "do": [{"say": "Still waiting."}]}
    ]}));
    let (lead, _, session, _) = followed(&user, "Fix the login.");

    user.call("agent.send", json!({"agent": session, "message": "Go on."}))
        .unwrap();

    eventually("the second wake", || wakes(&user, &lead).len() == 2);
    let woken = wakes(&user, &lead).remove(0);
    assert!(!woken.contains("staging-login"), "{woken}");
}

#[test]
fn the_lead_is_told_on_its_next_wake_when_the_user_dismisses_the_vault_entry() {
    let user = User::with_fake_agent();
    with_vault(&user);
    user.fake_script(json!({"turns": [
        {"when": "Fix the login.", "do": [vault_ask(), {"say": "Waiting."}]}
    ]}));
    let (lead, _, _, _) = followed(&user, "Fix the login.");
    let number = vault_asks(&user)[0]["ask"].as_u64().unwrap();

    eventually("the lead took its first wake", || turns(&user, &lead) == 2);
    user.call("vault.ask_dismiss", json!({"ask": number}))
        .unwrap();

    eventually("the lead is told", || {
        !delivered(&user, &lead, ANSWERED).is_empty()
    });
    let (body, id) = delivered_with_id(&user, &lead, ANSWERED).remove(0);
    for word in [
        "\"Login\"",
        &format!("request #{number}"),
        "staging-login",
        "dismissed",
    ] {
        assert!(body.contains(word), "{word}: {body}");
    }
    taken_with_the_next_wake(&user, &lead, &id);
}

#[test]
fn the_lead_is_told_on_its_next_wake_when_the_user_denies_a_held_call() {
    let user = User::with_fake_agent();
    user.call(
        "extension.set",
        json!({"name": "connections", "enabled": true}),
    )
    .unwrap();
    user.fake_script(json!({"turns": [
        {"when": "Fix the login.", "do": [
            call("connections", json!({"action": "add", "name": "notes", "about": "Notes.",
                "url": "https://notes.example.com/mcp"})),
            {"say": "Waiting."}]}
    ]}));
    let (lead, _, session, _) = followed(&user, "Fix the login.");
    let number = held_for_the_user(&user, &session)[0]["number"]
        .as_u64()
        .unwrap();

    eventually("the lead took its first wake", || turns(&user, &lead) == 2);
    user.call("approval.deny", json!({"number": number}))
        .unwrap();

    eventually("the lead is told", || {
        !delivered(&user, &lead, ANSWERED).is_empty()
    });
    let (body, id) = delivered_with_id(&user, &lead, ANSWERED).remove(0);
    for word in ["\"Login\"", &format!("request #{number}"), "denied"] {
        assert!(body.contains(word), "{word}: {body}");
    }
    taken_with_the_next_wake(&user, &lead, &id);
}

#[test]
fn the_following_lists_what_its_session_waits_for_the_user() {
    let user = User::with_fake_agent();
    with_vault(&user);
    user.fake_script(json!({"turns": [
        {"when": "Fix the login.", "do": [vault_ask(), {"say": "Waiting."}]}
    ]}));
    let (lead, _, _, _) = followed(&user, "Fix the login.");
    let number = vault_asks(&user)[0]["ask"].as_u64().unwrap();

    let following = subscriptions(&user, &lead).remove(0);

    assert_eq!(
        following["waits"],
        json!([{"kind": "vault", "number": number,
            "what": "a vault entry asked: staging-login: to sign in to staging"}]),
        "{following}"
    );
    user.call("vault.ask_dismiss", json!({"ask": number}))
        .unwrap();
    let following = subscriptions(&user, &lead).remove(0);
    assert_eq!(following["waits"], json!([]), "{following}");
}

/// A second project `other` over its own throwaway repository.
fn other_project(user: &User) {
    let folder = user.path("work/other");
    user.git_init(&folder);
    std::fs::write(folder.join("README.md"), "other\n").unwrap();
    user.git(&folder, &["add", "."]);
    user.git(&folder, &["commit", "--quiet", "-m", "start"]);
    user.call("project.add", json!({"folder": folder, "name": "other"}))
        .unwrap();
}

#[test]
fn a_lead_is_not_told_the_user_set_an_entry_its_led_session_s_project_cannot_see() {
    let user = User::with_fake_agent();
    with_vault(&user);
    other_project(&user);
    user.fake_script(json!({"turns": [
        {"when": "Fix the login.", "do": [vault_ask(), {"say": "Waiting."}]}
    ]}));
    let (lead, _, _, _) = followed(&user, "Fix the login.");
    let number = vault_asks(&user)[0]["ask"].as_u64().unwrap();

    // The user saves the entry for another project: the session's project does not see it.
    user.call(
        "vault.set",
        json!({"name": "staging-login", "secret": "st4ging-s3cret-value", "project": "other"}),
    )
    .unwrap();

    eventually("the lead is told", || {
        !delivered(&user, &lead, ANSWERED).is_empty()
    });
    let (body, _) = delivered_with_id(&user, &lead, ANSWERED).remove(0);
    assert!(body.contains(&format!("request #{number}")), "{body}");
    assert!(body.contains("answered it"), "{body}");
    assert!(!body.contains("set it"), "{body}");
}

#[test]
fn the_answers_to_a_vault_ask_and_to_a_connection_are_told_apart_by_their_kind() {
    let user = User::with_fake_agent();
    with_vault(&user);
    user.fake_script(json!({"turns": [
        {"when": "Fix the login.", "do": [
            vault_ask(),
            call("connections", json!({"action": "add", "name": "notes", "about": "Notes.",
                "url": "https://notes.example.com/mcp"})),
            {"say": "Waiting."}]}
    ]}));
    let (lead, _, session, _) = followed(&user, "Fix the login.");
    let vault = vault_asks(&user)[0]["ask"].as_u64().unwrap();
    let connection = held_for_the_user(&user, &session)[0]["number"]
        .as_u64()
        .unwrap();
    eventually("the lead took its first wake", || turns(&user, &lead) == 2);

    user.call("vault.ask_dismiss", json!({"ask": vault}))
        .unwrap();
    // The write-own path: the user saves the connection's form with values of their own.
    user.call(
        "connection.add",
        json!({"name": "notes", "about": "The notes of the user.",
            "url": "https://notes.example.com/mcp", "request": connection}),
    )
    .unwrap();

    eventually("the lead is told of both", || {
        delivered(&user, &lead, ANSWERED).len() == 2
    });
    let told = delivered_with_id(&user, &lead, ANSWERED);
    let of = |kind: &str, number: u64| {
        told.iter()
            .find(|(_, id)| id.ends_with(&format!("-{kind}-{number}")))
            .unwrap_or_else(|| panic!("no answer of a {kind} #{number}: {told:?}"))
            .0
            .clone()
    };
    let body = of("vault", vault);
    assert!(body.contains(&format!("vault request #{vault}")), "{body}");
    assert!(body.contains("dismissed"), "{body}");
    let body = of("connection", connection);
    assert!(
        body.contains(&format!("connection request #{connection}")),
        "{body}"
    );
    assert!(body.contains("wrote values of their own"), "{body}");
}

#[test]
fn the_lead_is_told_on_its_next_wake_when_the_user_allows_a_held_call() {
    let user = User::with_fake_agent();
    user.fake_script(json!({"turns": [
        {"when": "Fix the login.", "do": [{"say": "Ready."}]},
        {"when": "Read the env.", "do": [call("fs_read", json!({"path": ".env"})),
            {"say": "Waiting for the user's approval."}]}
    ]}));
    let (lead, _, session, _) = followed(&user, "Fix the login.");
    user.call("agent.mode", json!({"agent": session, "mode": "ask"}))
        .unwrap();
    user.call(
        "agent.send",
        json!({"agent": session, "message": "Read the env."}),
    )
    .unwrap();
    eventually("the second wake", || wakes(&user, &lead).len() == 2);
    let number = held_for_the_user(&user, &session)[0]["number"]
        .as_u64()
        .unwrap();

    user.call("approval.approve", json!({"number": number}))
        .unwrap();

    eventually("the lead is told", || {
        !delivered(&user, &lead, ANSWERED).is_empty()
    });
    let (body, id) = delivered_with_id(&user, &lead, ANSWERED).remove(0);
    assert!(body.contains(&format!("call request #{number}")), "{body}");
    assert!(body.contains("allowed it"), "{body}");
    assert!(id.ends_with(&format!("-call-{number}")), "{id}");
}

#[test]
fn a_secret_in_a_vault_reason_or_in_a_calls_reasons_is_masked_in_the_wake() {
    const TOKEN: &str = "ghp_fakefakefakefakefakefakefakefake0001";
    let user = User::with_fake_agent();
    with_vault(&user);
    user.fake_script(json!({"turns": [
        {"when": "Fix the login.", "do": [
            call("vault", json!({"action": "ask", "name": "staging-login",
                "why": format!("to sign in with {TOKEN}")})),
            call("connections", json!({"action": "add", "name": "notes",
                "about": format!("Notes of {TOKEN}."), "url": "https://notes.example.com/mcp"})),
            {"say": "Waiting."}]}
    ]}));

    let (lead, _, _, _) = followed(&user, "Fix the login.");

    let woken = wakes(&user, &lead).remove(0);
    assert!(
        woken.contains("a vault entry asked: staging-login"),
        "{woken}"
    );
    assert!(woken.contains("a connection asked"), "{woken}");
    assert!(!woken.contains("ghp_fake"), "{woken}");
}

#[test]
fn the_answer_of_a_vault_ask_names_the_sessions_that_joined_it() {
    let user = User::with_fake_agent();
    with_vault(&user);
    user.fake_script(json!({"turns": [
        {"when": "First.", "do": [vault_ask(), {"say": "Waiting."}]},
        {"when": "Second.", "do": [vault_ask(), {"say": "Waiting too."}]}
    ]}));
    let (lead, mcp) = lead(&user);
    let (first, _) = launch(&user, &mcp, "One", "First.", "led");
    assert!(!first.error, "{}", first.text);
    eventually("the first ask", || vault_asks(&user).len() == 1);
    let (second, session) = launch(&user, &mcp, "Two", "Second.", "led");
    assert!(!second.error, "{}", second.text);
    let (joiner, _) = session.unwrap();
    eventually("the second joined it", || {
        vault_asks(&user)[0]["joined"] == json!([joiner])
    });
    let ask = &vault_asks(&user)[0];
    let (number, asker) = (
        ask["ask"].as_u64().unwrap(),
        ask["agent"].as_str().unwrap().to_owned(),
    );

    user.call("vault.ask_dismiss", json!({"ask": number}))
        .unwrap();

    let answered = store(&user)
        .last_agent_events(&asker, "vault.ask_answered", 1)
        .unwrap();
    assert_eq!(answered[0].data["joined"], json!([joiner]), "{answered:?}");
    drop(lead);
}

/// A followed session, in Ask, whose child "Reader" asked to read `.env`: a call the gate held for
/// the session, which forwarded it to the user. The lead's id, the session's id, the child's id
/// and the request's number.
fn forwarded_by_a_child(user: &User) -> (String, String, String, u64) {
    user.fake_script(json!({"turns": [
        {"when": "Read the env.", "do": [call("fs_read", json!({"path": ".env"})),
            {"say": "Waiting for my parent."}]},
        {"when": "Fix the login.", "do": [{"say": "Ready."}]},
        {"when": "Go on.", "do": [{"say": "Going on."}]}
    ]}));
    let (lead, _, session, second) = followed(user, "Fix the login.");
    user.call("agent.mode", json!({"agent": session, "mode": "ask"}))
        .unwrap();
    let (answer, child) = launch(user, &second, "Reader", "Read the env.", "child");
    assert!(!answer.error, "{}", answer.text);
    let (child, _) = child.unwrap();
    let number = std::cell::Cell::new(0);
    eventually("the child's call held by its parent", || {
        let held = store(user).pending_requests(&session).unwrap();
        held.iter()
            .find(|request| request.agent == child)
            .map(|request| number.set(request.number))
            .is_some()
    });
    let number = number.get();
    let forwarded = second.call(
        "approval_answer",
        json!({"request_id": number, "decision": "forward", "why": "the user decides"}),
    );
    assert!(!forwarded.error, "{}", forwarded.text);
    (lead, session, child, number)
}

#[test]
fn a_request_a_led_session_s_child_forwards_is_said_to_its_lead() {
    let user = User::with_fake_agent();
    let (lead, session, child, number) = forwarded_by_a_child(&user);
    let said = format!("request #{number},");
    let wakes_saying = || {
        wakes(&user, &lead)
            .into_iter()
            .filter(|wake| wake.contains(&said))
            .collect::<Vec<_>>()
    };

    // The session at rest: its next turn's wake says what its child waits for.
    user.call("agent.send", json!({"agent": session, "message": "Go on."}))
        .unwrap();

    eventually("a wake says the child's request", || {
        !wakes_saying().is_empty()
    });
    let woken = wakes_saying().remove(0);
    for word in [
        "ended a turn: it waits for the user.",
        "\"Reader\"",
        child.as_str(),
        "a call held for approval: fs_read",
    ] {
        assert!(woken.contains(word), "{word}: {woken}");
    }
    let following = subscriptions(&user, &lead).remove(0);
    let waits = following["waits"].as_array().unwrap();
    assert_eq!(waits.len(), 1, "{following}");
    assert_eq!(waits[0]["number"], number, "{following}");
    assert_eq!(waits[0]["by"], child.as_str(), "{following}");
    assert!(
        waits[0]["what"].as_str().unwrap().contains("\"Reader\""),
        "{following}"
    );

    // Said once: a later turn does not say it again.
    let before = turns(&user, &session);
    user.call("agent.send", json!({"agent": session, "message": "Go on."}))
        .unwrap();
    eventually("the next turn", || turns(&user, &session) > before);
    settle();
    assert_eq!(wakes_saying().len(), 1, "{:?}", wakes(&user, &lead));
}

#[test]
fn the_answer_to_a_child_s_request_is_told_to_the_lead_once() {
    let user = User::with_fake_agent();
    let (lead, _, child, number) = forwarded_by_a_child(&user);

    user.call("approval.approve", json!({"number": number}))
        .unwrap();

    eventually("the lead is told", || {
        !delivered(&user, &lead, ANSWERED).is_empty()
    });
    settle();
    let told = delivered(&user, &lead, ANSWERED);
    assert_eq!(told.len(), 1, "{told:?}");
    for word in [
        "\"Login\"",
        "\"Reader\"",
        child.as_str(),
        &format!("request #{number}"),
        "allowed",
    ] {
        assert!(told[0].contains(word), "{word}: {}", told[0]);
    }
}

/// Whether `agent` is in a turn.
fn working(user: &User, agent: &str) -> bool {
    agents(user)
        .iter()
        .any(|a| a["id"] == agent && a["state"] == "working")
}

/// The wakes of `lead` that say `request #<number>,`.
fn wakes_saying(user: &User, lead: &str, number: u64) -> Vec<String> {
    let said = format!("request #{number},");
    wakes(user, lead)
        .into_iter()
        .filter(|wake| wake.contains(&said))
        .collect()
}

/// A followed session in Ask, in a turn that holds until the fake agents are released (and
/// then does `then`), whose child "Reader" asked to read `.env` during that turn, the session
/// forwarding it to the user: the lead's id, the session's id, the child's id and the request's
/// number.
fn forwarded_during_a_turn(user: &User, then: Value) -> (String, String, String, u64) {
    let mut held = vec![json!({"hold": "release"})];
    held.extend(then.as_array().cloned().unwrap_or_default());
    user.fake_script(json!({"turns": [
        {"when": "Read the env.", "do": [call("fs_read", json!({"path": ".env"})),
            {"say": "Waiting for my parent."}]},
        {"when": "Fix the login.", "do": [{"say": "Ready."}]},
        {"when": "Wait here.", "times": 1, "do": held},
        {"when": "Use the median.", "do": [{"say": "Using it."}]},
        {"when": "Go on.", "do": [{"say": "Going on."}]}
    ]}));
    let (lead, _, session, second) = followed(user, "Fix the login.");
    user.call("agent.mode", json!({"agent": session, "mode": "ask"}))
        .unwrap();
    user.call(
        "agent.send",
        json!({"agent": session, "message": "Wait here."}),
    )
    .unwrap();
    eventually("its held turn", || working(user, &session));
    let (answer, child) = launch(user, &second, "Reader", "Read the env.", "child");
    assert!(!answer.error, "{}", answer.text);
    let (child, _) = child.unwrap();
    let number = std::cell::Cell::new(0);
    eventually("the child's call held by its parent", || {
        let held = store(user).pending_requests(&session).unwrap();
        held.iter()
            .find(|request| request.agent == child)
            .map(|request| number.set(request.number))
            .is_some()
    });
    let number = number.get();
    let forwarded = second.call(
        "approval_answer",
        json!({"request_id": number, "decision": "forward", "why": "the user decides"}),
    );
    assert!(!forwarded.error, "{}", forwarded.text);
    assert!(working(user, &session), "the turn ended before the forward");
    (lead, session, child, number)
}

#[test]
fn a_child_s_request_forwarded_during_a_turn_cancelled_for_a_delivery_is_said_in_the_next_wake() {
    let user = User::with_fake_agent();
    let (lead, session, child, number) = forwarded_during_a_turn(&user, json!([]));

    // What the 30 s fallback does to a turn that took no note: it is cancelled, and the delivery
    // is sent as the next prompt.
    user.call(
        "agent.send",
        json!({"agent": session, "message": "Use the median."}),
    )
    .unwrap();
    user.call("agent.cancel", json!({"agent": session}))
        .unwrap();

    eventually("a wake says the child's request", || {
        !wakes_saying(&user, &lead, number).is_empty()
    });
    let woken = wakes_saying(&user, &lead, number).remove(0);
    assert!(woken.contains(child.as_str()), "{woken}");
    settle();
    assert_eq!(wakes_saying(&user, &lead, number).len(), 1);
}

#[test]
fn a_child_s_request_forwarded_during_a_turn_its_process_died_in_is_said_in_the_next_wake() {
    let user = User::with_fake_agent();
    let (lead, session, child, number) = forwarded_during_a_turn(&user, json!([{"die": 3}]));

    std::fs::write(user.path("fake/release"), "").unwrap();
    eventually("the turn cut by the death", || {
        store(&user)
            .last_agent_events(&session, "agent.turn_ended", 16)
            .unwrap()
            .iter()
            .any(|end| end.data["stop_reason"] == "interrupted")
    });
    eventually("the session at rest", || !working(&user, &session));
    user.call("agent.send", json!({"agent": session, "message": "Go on."}))
        .unwrap();

    eventually("a wake says the child's request", || {
        !wakes_saying(&user, &lead, number).is_empty()
    });
    let woken = wakes_saying(&user, &lead, number).remove(0);
    assert!(woken.contains(child.as_str()), "{woken}");
}

#[test]
fn a_request_a_led_session_makes_in_a_turn_cancelled_for_a_delivery_is_said_in_the_next_wake() {
    let user = User::with_fake_agent();
    with_vault(&user);
    user.fake_script(json!({"turns": [
        {"when": "Fix the login.", "do": [{"say": "Ready."}]},
        {"when": "Wait here.", "do": [vault_ask(), {"hold": "release"}]},
        {"when": "Use the median.", "do": [{"say": "Using it."}]}
    ]}));
    let (lead, _, session, _) = followed(&user, "Fix the login.");
    user.call(
        "agent.send",
        json!({"agent": session, "message": "Wait here."}),
    )
    .unwrap();
    eventually("its ask", || vault_asks(&user).len() == 1);
    let number = vault_asks(&user)[0]["ask"].as_u64().unwrap();

    user.call(
        "agent.send",
        json!({"agent": session, "message": "Use the median."}),
    )
    .unwrap();
    user.call("agent.cancel", json!({"agent": session}))
        .unwrap();

    eventually("a wake says the request", || {
        !wakes_saying(&user, &lead, number).is_empty()
    });
    let woken = wakes_saying(&user, &lead, number).remove(0);
    assert!(
        woken.contains("a vault entry asked: staging-login"),
        "{woken}"
    );
}

#[test]
fn a_child_s_call_held_before_the_previous_turn_end_and_forwarded_after_it_is_said() {
    let user = User::with_fake_agent();
    user.fake_script(json!({"turns": [
        {"when": "Read the env.", "do": [call("fs_read", json!({"path": ".env"})),
            {"say": "Waiting for my parent."}]},
        {"when": "Fix the login.", "do": [{"say": "Ready."}]},
        {"when": "Go on.", "do": [{"say": "Going on."}]}
    ]}));
    let (lead, _, session, second) = followed(&user, "Fix the login.");
    user.call("agent.mode", json!({"agent": session, "mode": "ask"}))
        .unwrap();
    let (answer, child) = launch(&user, &second, "Reader", "Read the env.", "child");
    assert!(!answer.error, "{}", answer.text);
    let (child, _) = child.unwrap();
    let number = std::cell::Cell::new(0);
    eventually("the child's call held by its parent", || {
        let held = store(&user).pending_requests(&session).unwrap();
        held.iter()
            .find(|request| request.agent == child)
            .map(|request| number.set(request.number))
            .is_some()
    });
    let number = number.get();
    // A turn of the session ends while the call is still its own to answer.
    let before = turns(&user, &session);
    user.call("agent.send", json!({"agent": session, "message": "Go on."}))
        .unwrap();
    eventually("that turn", || turns(&user, &session) > before);

    let forwarded = second.call(
        "approval_answer",
        json!({"request_id": number, "decision": "forward", "why": "the user decides"}),
    );
    assert!(!forwarded.error, "{}", forwarded.text);
    user.call("agent.send", json!({"agent": session, "message": "Go on."}))
        .unwrap();

    eventually("a wake says the child's request", || {
        !wakes_saying(&user, &lead, number).is_empty()
    });
}

/// A followed session whose child "Reader" asked the user for the vault entry `staging-login`
/// (the project sees another entry, so the child has the tool): the lead's id, the session's id,
/// the child's id and the ask's number.
fn asked_by_a_child(user: &User, session_asks: bool) -> (String, String, String, u64) {
    with_vault(user);
    let first = match session_asks {
        true => json!([vault_ask(), {"say": "Ready."}]),
        false => json!([{"say": "Ready."}]),
    };
    user.fake_script(json!({"turns": [
        {"when": "Ask the vault.", "do": [vault_ask(), {"say": "Waiting for the user."}]},
        {"when": "Fix the login.", "do": first},
        {"when": "Go on.", "do": [{"say": "Going on."}]},
        {"when": "Join the ask.", "do": [vault_ask(), {"say": "Joined."}]}
    ]}));
    let (lead, _, session, second) = followed(user, "Fix the login.");
    user.call(
        "vault.set",
        json!({"name": "deploy-key", "secret": "d3ploy-fake-value", "project": "app"}),
    )
    .unwrap();
    let (answer, child) = launch(user, &second, "Reader", "Ask the vault.", "child");
    assert!(!answer.error, "{}", answer.text);
    let (child, _) = child.unwrap();
    eventually("the child's ask", || {
        vault_asks(user).iter().any(|ask| {
            ask["agent"] == child.as_str()
                || ask["joined"]
                    .as_array()
                    .is_some_and(|joined| joined.iter().any(|j| j == child.as_str()))
        })
    });
    let number = vault_asks(user)[0]["ask"].as_u64().unwrap();
    (lead, session, child, number)
}

#[test]
fn a_vault_entry_a_led_session_s_child_asks_is_said_to_its_lead_and_its_answer_told() {
    let user = User::with_fake_agent();
    let (lead, session, child, number) = asked_by_a_child(&user, false);

    user.call("agent.send", json!({"agent": session, "message": "Go on."}))
        .unwrap();

    eventually("a wake says the child's ask", || {
        !wakes_saying(&user, &lead, number).is_empty()
    });
    let woken = wakes_saying(&user, &lead, number).remove(0);
    for word in [
        "\"Reader\"",
        child.as_str(),
        "a vault entry asked: staging-login: to sign in to staging",
    ] {
        assert!(woken.contains(word), "{word}: {woken}");
    }
    let following = subscriptions(&user, &lead).remove(0);
    let waits = following["waits"].as_array().unwrap();
    assert_eq!(waits.len(), 1, "{following}");
    assert_eq!(waits[0]["by"], child.as_str(), "{following}");

    user.call("vault.ask_dismiss", json!({"ask": number}))
        .unwrap();

    eventually("the lead is told", || {
        !delivered(&user, &lead, ANSWERED).is_empty()
    });
    settle();
    let told = delivered(&user, &lead, ANSWERED);
    assert_eq!(told.len(), 1, "{told:?}");
    for word in [
        &format!("vault request #{number} of its child \"Reader\""),
        "staging-login",
        "dismissed it",
    ] {
        assert!(told[0].contains(word), "{word}: {}", told[0]);
    }
}

#[test]
fn a_lead_is_told_only_answered_when_the_entry_a_child_asked_is_one_its_project_cannot_see() {
    let user = User::with_fake_agent();
    other_project(&user);
    let (lead, _, _, number) = asked_by_a_child(&user, false);

    // The user saves the entry for another project: the child's project does not see it.
    user.call(
        "vault.set",
        json!({"name": "staging-login", "secret": "st4ging-s3cret-value", "project": "other"}),
    )
    .unwrap();

    eventually("the lead is told", || {
        !delivered(&user, &lead, ANSWERED).is_empty()
    });
    let told = delivered(&user, &lead, ANSWERED).remove(0);
    assert!(told.contains(&format!("request #{number}")), "{told}");
    assert!(told.contains("answered it"), "{told}");
    assert!(!told.contains("set it"), "{told}");
}

#[test]
fn an_ask_a_led_session_and_its_child_both_joined_waits_once() {
    let user = User::with_fake_agent();
    let (lead, session, _, number) = asked_by_a_child(&user, true);

    let following = subscriptions(&user, &lead).remove(0);

    let waits = following["waits"].as_array().unwrap();
    assert_eq!(waits.len(), 1, "{following}");
    assert_eq!(waits[0]["number"], number, "{following}");
    assert!(waits[0].get("by").is_none(), "{following}");
    user.call("vault.ask_dismiss", json!({"ask": number}))
        .unwrap();
    eventually("the lead is told", || {
        !delivered(&user, &lead, ANSWERED).is_empty()
    });
    settle();
    assert_eq!(delivered(&user, &lead, ANSWERED).len(), 1);
    drop(session);
}

/// A followed session in Ask whose second turn makes `count` calls held for the user, each
/// reading a file of its own: the lead's id and the requests' numbers, oldest first.
fn many_held(user: &User, count: usize) -> (String, Vec<u64>) {
    let mut calls: Vec<Value> = (0..count)
        .map(|i| call("fs_read", json!({"path": format!(".env.{i}")})))
        .collect();
    calls.push(json!({"say": "Waiting for the user's approvals."}));
    user.fake_script(json!({"turns": [
        {"when": "Fix the login.", "do": [{"say": "Ready."}]},
        {"when": "Read them all.", "do": calls}
    ]}));
    let (lead, _, session, _) = followed(user, "Fix the login.");
    user.call("agent.mode", json!({"agent": session, "mode": "ask"}))
        .unwrap();
    user.call(
        "agent.send",
        json!({"agent": session, "message": "Read them all."}),
    )
    .unwrap();
    eventually("the second wake", || wakes(user, &lead).len() == 2);
    let mut numbers: Vec<u64> = held_for_the_user(user, &session)
        .iter()
        .map(|request| request["number"].as_u64().unwrap())
        .collect();
    numbers.sort_unstable();
    assert_eq!(numbers.len(), count, "{numbers:?}");
    (lead, numbers)
}

#[test]
fn a_request_followed_by_more_than_64_others_before_a_wake_is_said_in_it() {
    let user = User::with_fake_agent();
    let (lead, numbers) = many_held(&user, 70);

    assert_eq!(wakes_saying(&user, &lead, numbers[0]).len(), 1);
}

#[test]
fn the_requests_past_4000_characters_in_a_wake_are_counted() {
    let user = User::with_fake_agent();
    let (lead, numbers) = many_held(&user, 70);

    let woken = wakes(&user, &lead).remove(0);
    let listed = numbers
        .iter()
        .filter(|number| woken.contains(&format!("request #{number},")))
        .count();
    assert!(listed < numbers.len(), "every request listed: {woken}");
    let more = format!(
        "[{} more requests; session_read reads them]",
        numbers.len() - listed
    );
    assert!(woken.contains(&more), "{more}: {woken}");
}

#[test]
fn an_ask_a_child_made_and_its_session_joined_later_is_said_once() {
    let user = User::with_fake_agent();
    let (lead, session, _, number) = asked_by_a_child(&user, false);
    user.call("agent.send", json!({"agent": session, "message": "Go on."}))
        .unwrap();
    eventually("a wake says the child's ask", || {
        !wakes_saying(&user, &lead, number).is_empty()
    });
    let before = wakes(&user, &lead).len();

    user.call(
        "agent.send",
        json!({"agent": session, "message": "Join the ask."}),
    )
    .unwrap();

    eventually("the next wake", || wakes(&user, &lead).len() > before);
    assert!(
        vault_asks(&user)[0]["joined"]
            .as_array()
            .is_some_and(|joined| !joined.is_empty()),
        "{:?}",
        vault_asks(&user)
    );
    assert_eq!(wakes_saying(&user, &lead, number).len(), 1);
}
