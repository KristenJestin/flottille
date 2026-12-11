//! An outside service's incident, said when a call to it fails (#1785, `docs/tools.md`, "An
//! outside service's incident"): the failed tool's result carries what the service's status page
//! says, the user is told of an incident in the notification centre, and the page is read again
//! while the incident is open. The tracker is the fake `acli`; the status pages are a server of
//! this machine serving Statuspage's JSON with invented incidents. No test reads a real page.

use crate::common;

use std::time::{Duration, Instant};

use common::User;
use common::mcp::{Mcp, server_of};
use common::status_pages::{KEEP, Page, StatusPages, incident, jira_project};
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
            "Atlassian reports an incident: Degraded performance in EU region, investigating since "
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
            answer.text.contains("Atlassian reports an incident: Down"),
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

    pages.set(Page::Incidents(json!([])));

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
    pages.set(Page::Incidents(json!([])));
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
