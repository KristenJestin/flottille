//! An outside service's incident, said when a call to it fails (#1785, `docs/tools.md`, "An
//! outside service's incident"): the failed tool's result carries what the service's status page
//! says, the user is told of an incident in the notification centre, and the page is read again
//! while the incident is open. The tracker is the fake `acli`; the status pages are a server of
//! this machine serving Statuspage's JSON with invented incidents. No test reads a real page.

use crate::common;

use std::time::{Duration, Instant};

use common::User;
use common::mcp::{Mcp, server_of};
use common::status_pages::{
    KEEP, Page, StatusPages, incident, incident_on, jira_project, resolved,
};
use serde_json::{Value, json};

fn user(pages: &StatusPages) -> User {
    common::status_pages::user(pages)
}

fn root_in(user: &User) -> Mcp {
    let opened = user.received_requests("session/new").len();
    user.call("agent.run", json!({"project": "app", "message": "hello"}))
        .unwrap();
    let (url, authorization) = server_of(user, opened);
    Mcp::initialize(&url, &authorization)
}

fn show(mcp: &Mcp, key: &str) -> common::mcp::Answer {
    mcp.call("tickets", json!({"action": "show", "ticket": key}))
}

fn eventually(what: &str, check: impl Fn() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(15);
    while !check() {
        assert!(Instant::now() < deadline, "{what} never happened");
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn incidents_notified(user: &User) -> Vec<Value> {
    user.call("notifications.list", json!({})).unwrap()["notifications"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|row| row["kind"] == "incident")
        .cloned()
        .collect()
}

#[test]
fn a_failed_call_to_a_service_with_an_open_incident_carries_the_incident() {
    let pages = StatusPages::start(Page::Incidents(json!([incident(
        "inc1",
        "Degraded performance in EU region"
    )])));
    let user = user(&pages);
    jira_project(&user);
    let mcp = root_in(&user);

    let answer = show(&mcp, "ABC-9");

    assert!(answer.error, "{}", answer.text);
    assert!(
        answer.text.contains("503 Service Unavailable"),
        "{}",
        answer.text
    );
    assert!(
        answer.text.contains(
            "Atlassian reports an incident on what this call reaches: \"Degraded performance in \
             EU region\", investigating since "
        ),
        "{}",
        answer.text
    );
    assert!(
        answer.text.contains("not this machine nor its connection"),
        "{}",
        answer.text
    );
    assert_eq!(pages.reads(), 1);
}

#[test]
fn a_failed_call_with_no_incident_declared_says_so() {
    let pages = StatusPages::start(Page::Incidents(json!([])));
    let user = user(&pages);
    jira_project(&user);
    let mcp = root_in(&user);

    let answer = show(&mcp, "ABC-9");

    assert!(answer.error, "{}", answer.text);
    assert!(
        answer.text.contains(
            "Atlassian declares no incident: the cause may be here, or there without an \
             announcement"
        ),
        "{}",
        answer.text
    );
    assert!(incidents_notified(&user).is_empty());
}

#[test]
fn calls_that_succeed_read_no_status_page() {
    let pages = StatusPages::start(Page::Incidents(json!([incident("inc1", "Down")])));
    let user = user(&pages);
    jira_project(&user);
    let mcp = root_in(&user);

    let read = show(&mcp, "ABC-1");
    // A failure that is the tracker's answer, not its service's, reads none either.
    let missing = show(&mcp, "ABC-404");

    assert!(!read.error, "{}", read.text);
    assert!(!read.text.contains("incident"), "{}", read.text);
    assert!(missing.error, "{}", missing.text);
    assert!(!missing.text.contains("incident"), "{}", missing.text);
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(pages.reads(), 0);
}

#[test]
fn five_failures_within_5_minutes_read_the_status_page_once() {
    let pages = StatusPages::start(Page::Incidents(json!([incident("inc1", "Down")])));
    let user = user(&pages);
    jira_project(&user);
    let mcp = root_in(&user);

    for _ in 0..5 {
        let answer = show(&mcp, "ABC-9");
        assert!(
            answer
                .text
                .contains("Atlassian reports an incident on what this call reaches: \"Down\""),
            "{}",
            answer.text
        );
    }

    assert_eq!(pages.reads(), 1);
}

#[test]
fn the_user_is_notified_of_an_incident_and_the_notification_leaves_when_it_is_resolved() {
    let pages = StatusPages::start(Page::Incidents(json!([incident(
        "inc1",
        "Degraded performance in EU region"
    )])));
    let user = user(&pages).with_env(KEEP, "300");
    jira_project(&user);
    let mcp = root_in(&user);

    show(&mcp, "ABC-9");

    eventually("the incident's notification", || {
        !incidents_notified(&user).is_empty()
    });
    let notified = incidents_notified(&user);
    assert_eq!(notified.len(), 1, "{notified:?}");
    let row = &notified[0];
    assert_eq!(row["title"], "Atlassian reports an incident");
    assert!(
        row["excerpt"]
            .as_str()
            .unwrap()
            .starts_with("Degraded performance in EU region · investigating since "),
        "{row}"
    );
    assert_eq!(
        row["link"],
        "https://jira-software.status.atlassian.com/incidents/inc1"
    );
    assert_eq!(row["resolved"], false);
    assert_eq!(row["session"], Value::Null);

    // Over: `incidents.json` still lists it, resolved.
    pages.set(Page::Incidents(json!([resolved(
        "inc1",
        "Degraded performance in EU region"
    )])));

    eventually("the incident resolved", || {
        incidents_notified(&user)[0]["resolved"] == true
    });
    assert_eq!(incidents_notified(&user).len(), 1);
}

#[test]
fn the_page_is_read_again_every_5_minutes_while_an_incident_is_open_never_otherwise() {
    let pages = StatusPages::start(Page::Incidents(json!([])));
    let user = user(&pages).with_env(KEEP, "300");
    jira_project(&user);
    let mcp = root_in(&user);

    // No incident: the one read the failure made, none after.
    show(&mcp, "ABC-9");
    std::thread::sleep(Duration::from_millis(1200));
    assert_eq!(pages.reads(), 1);

    // An incident: read again every period while it is open.
    pages.set(Page::Incidents(json!([incident("inc2", "Down")])));
    show(&mcp, "ABC-9");
    eventually("the page read again", || pages.reads() >= 4);

    // Resolved: no read after the one that saw it end.
    pages.set(Page::Incidents(json!([resolved("inc2", "Down")])));
    eventually("the incident resolved", || {
        incidents_notified(&user)
            .iter()
            .all(|row| row["resolved"] == true)
            && !incidents_notified(&user).is_empty()
    });
    let settled = pages.reads();
    std::thread::sleep(Duration::from_millis(1200));
    assert_eq!(pages.reads(), settled);
}

#[test]
fn a_status_page_that_does_not_answer_is_not_an_incident() {
    let pages = StatusPages::start(Page::Silent);
    let user = user(&pages);
    jira_project(&user);
    let mcp = root_in(&user);

    let answer = show(&mcp, "ABC-9");

    assert!(answer.error, "{}", answer.text);
    assert!(
        answer.text.contains(
            "Atlassian's status page did not answer: whether it has an incident is not known"
        ),
        "{}",
        answer.text
    );
    assert!(
        !answer.text.contains("reports an incident"),
        "{}",
        answer.text
    );
    std::thread::sleep(Duration::from_millis(300));
    assert!(incidents_notified(&user).is_empty());
}

#[test]
fn an_incident_the_page_lists_as_resolved_is_not_open() {
    let pages = StatusPages::start(Page::Incidents(json!([resolved("old1", "Yesterday's")])));
    let user = user(&pages);
    jira_project(&user);
    let mcp = root_in(&user);

    let answer = show(&mcp, "ABC-9");

    assert!(
        answer.text.contains("Atlassian declares no incident"),
        "{}",
        answer.text
    );
    std::thread::sleep(Duration::from_millis(300));
    assert!(incidents_notified(&user).is_empty());
}

#[test]
fn an_incident_on_another_component_is_said_as_one_that_may_be_the_cause() {
    let pages = StatusPages::start(Page::Incidents(json!([incident_on(
        "inc1",
        "Marketplace apps load slowly",
        "Marketplace"
    )])));
    let user = user(&pages);
    jira_project(&user);
    let mcp = root_in(&user);

    let answer = show(&mcp, "ABC-9");

    assert!(
        answer.text.contains(
            "Atlassian reports an incident that may be the cause: \"Marketplace apps load \
             slowly\", investigating since "
        ),
        "{}",
        answer.text
    );
    assert!(
        !answer.text.contains("Do not call this again"),
        "{}",
        answer.text
    );
}

#[test]
fn the_incidents_open_before_a_restart_are_followed_and_resolved_after_it() {
    let pages = StatusPages::start(Page::Incidents(json!([incident("inc1", "Down")])));
    let user = user(&pages).with_env(KEEP, "300");
    jira_project(&user);
    let mcp = root_in(&user);
    show(&mcp, "ABC-9");
    eventually("the incident's notification", || {
        !incidents_notified(&user).is_empty()
    });

    assert!(user.run(&["daemon", "stop"]).status.success());
    pages.set(Page::Incidents(json!([resolved("inc1", "Down")])));
    let before = pages.reads();
    // The next request starts another daemon; no call fails there.
    user.status();

    eventually("the incident resolved after the restart", || {
        incidents_notified(&user)[0]["resolved"] == true
    });
    assert!(pages.reads() > before);
}

/// A user whose agent is the fake Claude, its provider's page on `pages`.
fn claude_user(pages: &StatusPages) -> User {
    User::with_fake_claude().with_env(common::status_pages::BASE, &pages.base)
}

fn claude_project(user: &User) {
    let folder = user.path("work/app");
    user.git_init(&folder);
    std::fs::write(folder.join("README.md"), "app\n").unwrap();
    user.git(&folder, &["add", "."]);
    user.git(&folder, &["commit", "--quiet", "-m", "start"]);
    user.call("project.add", json!({"folder": folder, "name": "app"}))
        .unwrap();
}

/// Runs a turn of the fake Claude saying `message` until it ends.
fn turn(user: &User, message: &str) {
    let answer = user
        .call("agent.run", json!({"project": "app", "message": message}))
        .unwrap();
    let agent = answer["agent"]["id"].as_str().unwrap().to_owned();
    let after = answer["after"].as_u64().unwrap();
    user.watch(&["--after", &after.to_string()])
        .until(|e| e["data"]["agent"] == agent.as_str() && e["name"] == "agent.turn_ended");
}

#[test]
fn a_provider_overloaded_has_its_vendor_s_page_read_and_its_incident_told() {
    let pages = StatusPages::start(Page::Incidents(json!([])));
    pages.set_of(
        "anthropic",
        Page::Incidents(json!([incident_on("cl1", "Elevated errors", "Claude API")])),
    );
    let user = claude_user(&pages);
    user.claude_script(
        json!({"turns": [{"when": "busy", "do": [{"retry": true}, {"say": "Done"}]}]}),
    );
    claude_project(&user);

    turn(&user, "busy day");

    eventually("the provider's incident told", || {
        incidents_notified(&user)
            .iter()
            .any(|row| row["title"] == "Anthropic reports an incident")
    });
    assert_eq!(pages.reads_of("anthropic"), 1);
}

#[test]
fn a_provider_s_rate_limit_reads_no_page() {
    let pages = StatusPages::start(Page::Incidents(json!([])));
    let user = claude_user(&pages);
    user.claude_script(json!({"turns": [{"when": "busy", "do": [
        {"retry": "rate_limit"}, {"say": "Done"}]}]}));
    claude_project(&user);

    turn(&user, "busy day");

    std::thread::sleep(Duration::from_millis(500));
    assert_eq!(pages.reads_of("anthropic"), 0);
}

// A session whose call failed during an incident is woken when it ends (#1786).

const WOKEN: &str = "[flottille:incident]";

/// The session of a root agent in `app`, idle once its first turn ended: its id and its MCP
/// session.
fn session(user: &User) -> (String, Mcp) {
    let opened = user.received_requests("session/new").len();
    let answer = user
        .call("agent.run", json!({"project": "app", "message": "hello"}))
        .unwrap();
    let id = answer["agent"]["id"].as_str().unwrap().to_owned();
    let (url, authorization) = server_of(user, opened);
    let mcp = Mcp::initialize(&url, &authorization);
    eventually("the first turn", || state(user, &id) == "idle");
    (id, mcp)
}

fn state(user: &User, agent: &str) -> String {
    user.call("agent.show", json!({"agent": agent})).unwrap()["agent"]["state"]
        .as_str()
        .unwrap()
        .to_owned()
}

/// The prompts the fake agents were sent that wake one for an incident's end.
fn wakes(user: &User) -> Vec<String> {
    user.received_requests("session/prompt")
        .iter()
        .filter_map(|p| p["params"]["prompt"][0]["text"].as_str())
        .filter(|text| text.contains(WOKEN))
        .map(str::to_owned)
        .collect()
}

/// Jira's incident `inc1` ends, and the daemon has read it so.
fn resolve(user: &User, pages: &StatusPages) {
    pages.set(Page::Incidents(json!([resolved(
        "inc1",
        "Degraded performance in EU region"
    )])));
    eventually("the incident resolved", || {
        incidents_notified(user)
            .first()
            .is_some_and(|row| row["resolved"] == true)
    });
}

fn open_incident() -> StatusPages {
    StatusPages::start(Page::Incidents(json!([incident(
        "inc1",
        "Degraded performance in EU region"
    )])))
}

#[test]
fn a_session_whose_call_failed_during_an_incident_is_woken_when_it_is_resolved() {
    let pages = open_incident();
    let user = user(&pages).with_env(KEEP, "300");
    jira_project(&user);
    let (_id, mcp) = session(&user);

    assert!(show(&mcp, "ABC-9").error);
    resolve(&user, &pages);

    eventually("the session woken", || !wakes(&user).is_empty());
    let woken = wakes(&user);
    assert_eq!(woken.len(), 1, "{woken:#?}");
    assert!(
        woken[0].contains(
            "Atlassian answers again: the incident \"Degraded performance in EU region\" is \
             resolved"
        ),
        "{}",
        woken[0]
    );
}

#[test]
fn a_session_is_woken_once_for_one_incident_however_many_calls_failed() {
    let pages = open_incident();
    let user = user(&pages).with_env(KEEP, "300");
    jira_project(&user);
    let (_id, mcp) = session(&user);

    for _ in 0..3 {
        assert!(show(&mcp, "ABC-9").error);
    }
    resolve(&user, &pages);

    eventually("the session woken", || !wakes(&user).is_empty());
    std::thread::sleep(Duration::from_millis(1200));
    assert_eq!(wakes(&user).len(), 1, "{:#?}", wakes(&user));
}

#[test]
fn a_session_that_ended_is_not_woken() {
    let pages = open_incident();
    let user = user(&pages).with_env(KEEP, "300");
    jira_project(&user);
    let (id, mcp) = session(&user);
    assert!(show(&mcp, "ABC-9").error);
    user.call("agent.stop", json!({"agent": id})).unwrap();
    eventually("the end", || state(&user, &id) == "ended");

    resolve(&user, &pages);

    std::thread::sleep(Duration::from_millis(600));
    assert!(wakes(&user).is_empty(), "{:#?}", wakes(&user));
}

#[test]
fn a_session_whose_user_wrote_meanwhile_is_not_woken() {
    let pages = open_incident();
    let user = user(&pages).with_env(KEEP, "300");
    jira_project(&user);
    let (id, mcp) = session(&user);
    assert!(show(&mcp, "ABC-9").error);
    user.call(
        "agent.send",
        json!({"agent": id, "message": "go on with the docs"}),
    )
    .unwrap();
    eventually("the user's turn", || {
        user.received_requests("session/prompt").len() >= 2 && state(&user, &id) == "idle"
    });

    resolve(&user, &pages);

    std::thread::sleep(Duration::from_millis(600));
    assert!(wakes(&user).is_empty(), "{:#?}", wakes(&user));
}

#[test]
fn an_incident_still_open_wakes_no_one() {
    let pages = open_incident();
    let user = user(&pages).with_env(KEEP, "300");
    jira_project(&user);
    let (_id, mcp) = session(&user);
    assert!(show(&mcp, "ABC-9").error);

    // The page is read again several times while the incident is open.
    let before = pages.reads();
    eventually("the page read again", || pages.reads() >= before + 3);

    assert!(wakes(&user).is_empty(), "{:#?}", wakes(&user));
}

#[test]
fn a_session_whose_user_answered_its_question_meanwhile_is_not_woken() {
    let pages = open_incident();
    let user = user(&pages).with_env(KEEP, "300");
    jira_project(&user);
    let (id, mcp) = session(&user);
    assert!(show(&mcp, "ABC-9").error);
    let asked = mcp.call("ask", json!({"question": "Shall I wait for Jira?"}));
    assert!(!asked.error, "{}", asked.text);
    let question = |user: &User| {
        user.call("agent.trees", json!({})).unwrap()["trees"]
            .as_array()
            .unwrap()
            .iter()
            .flat_map(|tree| tree["agents"].as_array().unwrap().clone())
            .find(|entry| entry["agent"]["id"] == id.as_str())
            .and_then(|entry| entry["questions"][0]["seq"].as_u64())
    };
    eventually("the question", || question(&user).is_some());
    user.call(
        "agent.answer",
        json!({"agent": id, "question": question(&user).unwrap(),
            "answers": [{"text": "No, work on the docs."}]}),
    )
    .unwrap();
    eventually("the answer taken", || {
        user.received_requests("session/prompt")
            .iter()
            .any(|p| p.to_string().contains("work on the docs"))
            && state(&user, &id) == "idle"
    });

    resolve(&user, &pages);

    std::thread::sleep(Duration::from_millis(600));
    assert!(wakes(&user).is_empty(), "{:#?}", wakes(&user));
}

#[test]
fn a_session_waiting_on_two_incidents_is_woken_once_both_end_naming_both() {
    let pages = StatusPages::start(Page::Incidents(json!([
        incident("inc1", "Degraded performance in EU region"),
        incident("inc2", "Search is slow"),
    ])));
    let user = user(&pages).with_env(KEEP, "300");
    jira_project(&user);
    let (_id, mcp) = session(&user);
    assert!(show(&mcp, "ABC-9").error);
    eventually("both notified", || incidents_notified(&user).len() == 2);

    // One ends: the other is still open, and wakes no one.
    pages.set(Page::Incidents(json!([
        resolved("inc1", "Degraded performance in EU region"),
        incident("inc2", "Search is slow"),
    ])));
    eventually("the first resolved", || {
        incidents_notified(&user)
            .iter()
            .any(|row| row["resolved"] == true)
    });
    std::thread::sleep(Duration::from_millis(600));
    assert!(wakes(&user).is_empty(), "{:#?}", wakes(&user));

    pages.set(Page::Incidents(json!([
        resolved("inc1", "Degraded performance in EU region"),
        resolved("inc2", "Search is slow"),
    ])));

    eventually("the session woken", || !wakes(&user).is_empty());
    std::thread::sleep(Duration::from_millis(600));
    let woken = wakes(&user);
    assert_eq!(woken.len(), 1, "{woken:#?}");
    assert!(
        woken[0].contains(
            "Atlassian answers again: the incidents \"Degraded performance in EU region\" and \
             \"Search is slow\" are resolved"
        ),
        "{}",
        woken[0]
    );
}
