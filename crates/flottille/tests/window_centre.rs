//! The notification centre in the window (#1001, #2625): the window has no list of it, the rows
//! and the pages say what waits, and a toast that stays says what nothing else does; the state read
//! or answered anywhere reaches a second window. On GPUI's test platform in front of a real daemon
//! whose agent is the fake ACP agent, with a throwaway user. No window opens on a screen.

use crate::common;
use crate::window_notifications::{
    BRIEF, eventually, has, held_number, label, lead, notices_said, open_session, project, rect,
    settle, toasts, unread_count, until, user, window,
};

use common::User;
use flottille_core::notification::New;
use flottille_core::store::{Store, now_ms};
use flottille_window::Shell;
use flottille_window::tree::{Part, session_id};
use gpui_kit::test::TestWindowExt;
use gpui_kit::{Entity, TestAppContext, VisualTestContext, px, size};
use serde_json::{Value, json};

/// The request the call `.env` of a session's agent held.
fn hold(mcp: &common::mcp::Mcp) -> u64 {
    held_number(mcp.call("fs_read", json!({"path": ".env"})))
}

/// How many notifications wait for the user, as the window counts them.
fn waiting(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> usize {
    shell.read_with(cx, |s, cx| s.top().read(cx).waiting())
}

fn rows(user: &User) -> Vec<Value> {
    user.call("notifications.list", json!({})).unwrap()["notifications"]
        .as_array()
        .unwrap()
        .clone()
}

#[gpui_kit::test]
fn a_notification_survives_the_window_closing(
    first: &mut TestAppContext,
    second: &mut TestAppContext,
) {
    let user = user().without_reports();
    let (_, mcp) = lead(&user);
    let number = hold(&mcp);

    let (shell, cx) = window(&user, first);
    until(&shell, cx, "the window counts the request", |cx| {
        unread_count(&shell, cx) == 1
    });
    shell.update(cx, |shell, cx| shell.closing(cx));

    // A window opened later, on the same daemon, has it.
    let (shell, cx) = window(&user, second);
    until(&shell, cx, "the new window counts it", |cx| {
        unread_count(&shell, cx) == 1
    });
    assert_eq!(
        notices_said(&shell, cx),
        [(
            format!("Request #{number} waits for you"),
            "Read .env".to_owned(),
            BRIEF.to_owned()
        )]
    );
    assert_eq!(waiting(&shell, cx), 1, "a request needs the user");
}

#[gpui_kit::test]
fn opening_the_session_marks_its_notifications_read(cx: &mut TestAppContext) {
    let user = user().without_reports();
    let (lead, mcp) = lead(&user);
    let number = hold(&mcp);
    let (shell, cx) = window(&user, cx);
    until(&shell, cx, "the window counts the request", |cx| {
        unread_count(&shell, cx) == 1
    });
    until(&shell, cx, "the session is in the tree", |cx| {
        has(session_id(&lead), cx)
    });

    cx.update(|window, cx| window.click(session_id(&lead), cx));

    until(&shell, cx, "nothing is unread", |cx| {
        unread_count(&shell, cx) == 0
    });
    let kept = rows(&user);
    assert_eq!(kept.len(), 1, "it stays in the centre, read: {kept:?}");
    assert!(kept[0]["read_at"].is_number(), "{kept:?}");
    // Reading is not answering: the request still waits in the rail.
    assert_eq!(kept[0]["resolved"], false, "{kept:?}");
    assert_eq!(kept[0]["title"], format!("Request #{number} waits for you"));
}

#[gpui_kit::test]
fn a_request_answered_elsewhere_is_resolved_in_the_centre(cx: &mut TestAppContext) {
    let user = user().without_reports();
    let (_, mcp) = lead(&user);
    let number = hold(&mcp);
    let (shell, cx) = window(&user, cx);
    until(&shell, cx, "the window counts the request", |cx| {
        unread_count(&shell, cx) == 1
    });

    // From the command line, not from this window.
    let output = user.run(&["deny", &number.to_string()]);
    assert!(output.status.success(), "{output:?}");

    until(&shell, cx, "the centre says it is answered", |cx| {
        unread_count(&shell, cx) == 0
            && shell.read_with(cx, |s, _| {
                s.snapshot().bell.iter().all(|item| item.resolved)
            })
    });
    assert_eq!(waiting(&shell, cx), 0, "it is no longer counted");
}

#[gpui_kit::test]
fn a_request_arriving_in_the_open_session_stays_unread(cx: &mut TestAppContext) {
    let user = user().without_reports();
    let (lead, mcp) = lead(&user);
    let (shell, cx) = window(&user, cx);
    open_session(&shell, &lead, cx);

    hold(&mcp);

    until(&shell, cx, "the window has the request", |cx| {
        shell.read_with(cx, |s, _| s.snapshot().bell.len() == 1)
    });
    // Whatever the window would have asked of the daemon, it had the time to.
    settle(cx);
    std::thread::sleep(std::time::Duration::from_millis(500));
    until(&shell, cx, "the window took what the daemon said", |_| true);
    let kept = rows(&user);
    assert!(kept[0]["read_at"].is_null(), "nobody read it: {kept:?}");
    assert_eq!(waiting(&shell, cx), 1, "it needs the user");
}

#[gpui_kit::test]
fn two_clients_see_the_same_read_state(first: &mut TestAppContext, second: &mut TestAppContext) {
    let user = user().without_reports();
    let (lead, mcp) = lead(&user);
    hold(&mcp);
    let (one, cx_one) = window(&user, first);
    let (two, cx_two) = window(&user, second);
    until(&one, cx_one, "the first window counts it", |cx| {
        unread_count(&one, cx) == 1
    });
    until(&two, cx_two, "the second window counts it", |cx| {
        unread_count(&two, cx) == 1
    });

    // Read in the first.
    open_session(&one, &lead, cx_one);

    until(&one, cx_one, "the first window reads it", |cx| {
        unread_count(&one, cx) == 0
    });
    until(&two, cx_two, "the second window reads it too", |cx| {
        unread_count(&two, cx) == 0
    });
}

/// What the window opens with the system's handler, recorded instead of opened.
fn recording_opener(
    shell: &Entity<Shell>,
    cx: &mut VisualTestContext,
) -> std::sync::Arc<std::sync::Mutex<Vec<std::path::PathBuf>>> {
    let opened: std::sync::Arc<std::sync::Mutex<Vec<std::path::PathBuf>>> = Default::default();
    let given = opened.clone();
    shell.update(cx, |s, _| {
        s.set_opener(std::sync::Arc::new(move |path: &std::path::Path| {
            given.lock().unwrap().push(path.to_owned())
        }))
    });
    opened
}

/// The user is in the window: what it says is seen.
fn at_the_window(shell: &Entity<Shell>, cx: &mut VisualTestContext) {
    cx.update(|window, _| window.activate_window());
    settle(cx);
    until(shell, cx, "the window took it", |_| true);
}

#[gpui_kit::test]
fn an_incident_is_said_in_a_toast_that_stays_and_leaves_once_it_is_over(cx: &mut TestAppContext) {
    use common::status_pages::{KEEP, Page, StatusPages, incident, jira_project};
    let pages = StatusPages::start(Page::Incidents(json!([incident(
        "inc1",
        "Degraded performance in EU region"
    )])));
    let user = common::status_pages::user(&pages)
        .with_env(KEEP, "300")
        .without_reports();
    std::fs::write(user.path("os-release"), "NAME=Test\nID=test\n").unwrap();
    jira_project(&user);
    let opened = user.received_requests("session/new").len();
    user.call("agent.run", json!({"project": "app", "message": "hello"}))
        .unwrap();
    let (url, authorization) = common::mcp::server_of(&user, opened);
    let mcp = common::mcp::Mcp::initialize(&url, &authorization);
    let (shell, cx) = window(&user, cx);
    at_the_window(&shell, cx);

    mcp.call("tickets", json!({"action": "show", "ticket": "ABC-9"}));

    until(&shell, cx, "the toast", |cx| !toasts(&shell, cx).is_empty());
    let said = toasts(&shell, cx);
    assert_eq!(said.len(), 1, "{said:?}");
    assert_eq!(said[0].0, "Atlassian reports an incident");
    assert!(
        said[0]
            .1
            .starts_with("Degraded performance in EU region · investigating since "),
        "{said:?}"
    );
    eventually("the daemon has it read", || {
        rows(&user)
            .iter()
            .any(|row| row["kind"] == "incident" && row["read_at"].is_number())
    });
    // It stays, long after a toast that leaves by itself would have left.
    cx.executor()
        .advance_clock(std::time::Duration::from_secs(120));
    settle(cx);
    assert_eq!(toasts(&shell, cx).len(), 1, "still there");

    pages.set(Page::Incidents(json!([])));
    until(&shell, cx, "the toast leaves with the incident", |cx| {
        toasts(&shell, cx).is_empty()
    });
}

/// A notification of the daemon's store, written before the window reads it.
fn kept(user: &User, kind: &str, session: Option<&str>, title: &str, at: u64) {
    let store = Store::open(&user.path("state/flottille/flottille.db")).unwrap();
    store
        .add_notification(&New {
            at,
            kind: kind.into(),
            source: match kind {
                "incident" => format!("incident:https://status.example/{title}"),
                _ => format!("test:{kind}:{title}"),
            },
            session: session.map(str::to_owned),
            project: None,
            workspace: None,
            title: title.into(),
            excerpt: "Why it is said".into(),
        })
        .unwrap()
        .unwrap();
}

#[gpui_kit::test]
fn what_nothing_else_in_the_window_says_is_said_in_a_toast_that_stays(cx: &mut TestAppContext) {
    let user = user();
    let (lead, _) = lead(&user);
    let now = now_ms();
    let said = [
        ("incident", None, "Atlassian reports an incident"),
        ("limit", None, "GitHub's limit is reached until 22:40"),
        ("dropped", None, "A message for another machine was dropped"),
        (
            "unchecked",
            Some(&lead),
            "Agent folders were not all checked",
        ),
        ("put_back", Some(&lead), "Agent folders were put back"),
        ("failure", None, "The workspace login is not removed"),
    ];
    for (kind, session, title) in &said {
        kept(&user, kind, session.map(String::as_str), title, now);
    }
    // What its session's row or page says, and what is older than a day, is said by no toast.
    let not = [
        ("failure", now, "Failed"),
        ("pull_request", now, "Opened a pull request"),
        ("ticket", now, "Commented on a ticket"),
        ("paused", now, "A session stopped waking"),
        ("dropped", now - 2 * 24 * 3_600_000, "An old message"),
    ];
    for (kind, at, title) in not {
        let session = (kind != "dropped").then_some(lead.as_str());
        kept(&user, kind, session, title, at);
    }

    let (shell, cx) = window(&user, cx);
    until(&shell, cx, "the window has them", |cx| {
        notices_said(&shell, cx).len() >= said.len() + not.len()
    });
    settle(cx);
    assert!(toasts(&shell, cx).is_empty(), "nobody is at the window yet");

    at_the_window(&shell, cx);
    until(&shell, cx, "the toasts", |cx| {
        toasts(&shell, cx).len() == said.len()
    });
    let mut titles: Vec<String> = toasts(&shell, cx).into_iter().map(|(t, _)| t).collect();
    titles.sort();
    let mut expected: Vec<&str> = said.iter().map(|(_, _, title)| *title).collect();
    expected.sort_unstable();
    assert_eq!(titles, expected);
    shell.read_with(cx, |s, cx| {
        assert!(s.toasts().read(cx).toasts().all(|toast| toast.is_failure()));
    });

    // Said, they are read, and the others are not: said once, by one window.
    eventually("the daemon has them read", || {
        (rows(&user).iter())
            .filter(|row| !row["read_at"].is_null())
            .count()
            == said.len()
    });
    settle(cx);
    assert_eq!(toasts(&shell, cx).len(), said.len(), "once each");
}

#[gpui_kit::test]
fn the_button_of_an_incident_s_toast_opens_its_status_page(cx: &mut TestAppContext) {
    let user = user();
    project(&user);
    kept(&user, "incident", None, "one", now_ms());
    let (shell, cx) = window(&user, cx);
    let opened = recording_opener(&shell, cx);
    at_the_window(&shell, cx);
    until(&shell, cx, "the toast", |cx| has("toast-1-action", cx));
    settle(cx);
    assert!(opened.lock().unwrap().is_empty(), "nothing opens by itself");

    cx.update(|window, cx| window.click("toast-1-action", cx));
    settle(cx);

    assert_eq!(
        opened.lock().unwrap().clone(),
        [std::path::PathBuf::from("https://status.example/one")]
    );
}

#[gpui_kit::test]
fn a_toast_waits_for_the_end_of_do_not_disturb(cx: &mut TestAppContext) {
    let user = user();
    project(&user);
    let set = |on: bool| {
        user.call(
            "notifications.set_settings",
            json!({"do_not_disturb": {"on": on}}),
        )
        .unwrap()
    };
    set(true);
    kept(&user, "dropped", None, "A message was dropped", now_ms());
    let (shell, cx) = window(&user, cx);
    until(&shell, cx, "the window has it", |cx| {
        !notices_said(&shell, cx).is_empty()
    });
    at_the_window(&shell, cx);
    assert!(toasts(&shell, cx).is_empty(), "nothing is said meanwhile");

    set(false);
    until(&shell, cx, "the toast", |cx| toasts(&shell, cx).len() == 1);
}

#[gpui_kit::test]
fn the_list_has_no_bell(cx: &mut TestAppContext) {
    let user = user();
    let (_, mcp) = lead(&user);
    hold(&mcp);
    let (shell, cx) = window(&user, cx);
    until(&shell, cx, "the request is counted", |cx| {
        waiting(&shell, cx) == 1
    });
    settle(cx);
    assert!(!has("bell", cx) && !has("bell-list", cx));
    // Three places at its foot, side by side in its middle, with no gap where a bell would be.
    let foot = ["settings", "machines", "services"].map(|id| rect(id, cx));
    for pair in foot.windows(2) {
        assert_eq!(pair[1].left() - pair[0].right(), px(2.), "{foot:?}");
    }
}

#[gpui_kit::test]
fn a_narrow_window_counts_what_waits_on_the_button_of_its_sessions(cx: &mut TestAppContext) {
    let user = user();
    let (_, mcp) = lead(&user);
    let (shell, cx) = window(&user, cx);
    cx.simulate_resize(size(px(700.), px(900.)));
    settle(cx);
    let says = |cx: &mut VisualTestContext| label(Part::Sessions.button_id(), cx);
    // Its session works, or is at rest: nothing waits.
    let nothing_waits = |cx: &mut VisualTestContext| {
        says(cx).is_some_and(|said| said.starts_with("Your sessions") && !said.contains("need"))
    };
    until(&shell, cx, "the list is closed", nothing_waits);

    let number = hold(&mcp);
    until(&shell, cx, "the button counts the request", |cx| {
        says(cx).as_deref() == Some("Your sessions · 1 needs you")
    });

    user.call("approval.deny", json!({"number": number}))
        .unwrap();
    until(&shell, cx, "answered, it counts nothing", nothing_waits);
}
