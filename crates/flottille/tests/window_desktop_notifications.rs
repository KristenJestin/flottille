//! #1002 in the window: while it is focused, what the daemon would have told the desktop is a
//! toast of the kit at the top (the same title and excerpt, Allow and Deny for a request, a
//! click opening the session), unless the session is the one open; the window tells the daemon
//! its presence. On GPUI's test platform in front of a real daemon, a private bus with a fake
//! notification server, a fake audio sink. No window opens on a screen.

use crate::common;
use crate::window_notifications::{
    eventually, has, held_number, label, project, rect, session, settle, until, user, window,
    window_through,
};

use std::io::{BufRead as _, BufReader, Write as _};
use std::os::unix::net::UnixStream;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use common::desktop::{self, Bus, Notifications};
use flottille_window::link::Connect;
use serde_json::{Value, json};

use gpui_kit::TestAppContext;
use gpui_kit::test::TestWindowExt;

fn pending(user: &common::User) -> Vec<Value> {
    user.call("approval.list", json!({})).unwrap()["requests"]
        .as_array()
        .unwrap()
        .clone()
}

/// The state of request `number` of the tree of `root`: `pending`, `allowed`, `denied`.
fn state_of(user: &common::User, root: &str, number: u64) -> String {
    let requests = user.call("approval.list", json!({"tree": root})).unwrap()["requests"].clone();
    requests
        .as_array()
        .unwrap()
        .iter()
        .find(|request| request["number"] == number)
        .and_then(|request| request["state"].as_str())
        .unwrap_or_else(|| panic!("no request #{number}: {requests}"))
        .to_owned()
}

/// What the daemon knows of the window: `{"focused", "session"}`, or null without one.
fn presence(user: &common::User) -> Value {
    user.call("notifications.status", json!({})).unwrap()["window"].clone()
}

/// `until`, with the clock moving: a toast folds away as time passes, and leaves the tree then.
fn until_folded(
    shell: &gpui_kit::Entity<flottille_window::Shell>,
    cx: &mut gpui_kit::VisualTestContext,
    what: &str,
    check: impl Fn(&mut gpui_kit::VisualTestContext) -> bool,
) {
    until(shell, cx, what, |cx| {
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(16));
        check(cx)
    });
}

fn frames_pending(cx: &mut gpui_kit::VisualTestContext) -> usize {
    cx.update(|window, cx| window.simulate_next_frame(cx))
}

/// Connects to the user's daemon through a relay that keeps what the window asks from its
/// `events.watch` on, until `follows` is set: a window whose other connections are up first.
fn following_late(user: &common::User, follows: &Arc<AtomicBool>) -> Connect {
    let (connect, follows) = (user.connector(), follows.clone());
    Arc::new(move || {
        let daemon = connect()?;
        let (window_side, relay_side) = UnixStream::pair()?;
        let (mut to_daemon, from_window) = (daemon.try_clone()?, relay_side.try_clone()?);
        let follows = follows.clone();
        std::thread::spawn(move || {
            for line in BufReader::new(from_window).lines() {
                let Ok(line) = line else { break };
                let deadline = Instant::now() + Duration::from_secs(60);
                while line.contains("\"events.watch\"")
                    && !follows.load(Ordering::SeqCst)
                    && Instant::now() < deadline
                {
                    std::thread::sleep(Duration::from_millis(5));
                }
                if writeln!(to_daemon, "{line}").is_err() {
                    break;
                }
            }
            let _ = to_daemon.shutdown(std::net::Shutdown::Both);
        });
        let mut to_window = relay_side;
        std::thread::spawn(move || {
            let _ = std::io::copy(&mut &daemon, &mut to_window);
            let _ = to_window.shutdown(std::net::Shutdown::Both);
        });
        Ok(window_side)
    })
}

#[gpui_kit::test]
fn what_rings_before_the_window_follows_the_events_is_the_desktop_s(cx: &mut TestAppContext) {
    let user = user().without_reports();
    let Some(bus) = Bus::start(&user) else {
        return;
    };
    let server = Notifications::start(&bus, &["actions", "body"]);
    project(&user);
    let (_, mcp) = session(&user, "hello");
    let follows = Arc::new(AtomicBool::new(false));
    let (shell, cx) = window_through(&user, following_late(&user, &follows), cx);
    cx.update(|window, _| window.activate_window());
    // Its presence is known, and has had the time to say more.
    until(&shell, cx, "the daemon knows of the window", |_| {
        presence(&user)["focused"].is_boolean()
    });
    let since = Instant::now();
    until(&shell, cx, "a moment", |_| {
        since.elapsed() > Duration::from_millis(500)
    });

    held_number(mcp.call("fs_read", json!({"path": ".env"})));

    // The window would never hear of it: it is on the desktop.
    let told = server.wait_for(1);
    assert_eq!(told[0].summary, "Read “.env”?");

    // Once it follows them, what rings is its toast's.
    follows.store(true, Ordering::SeqCst);
    until(&shell, cx, "the window says it is focused", |_| {
        presence(&user)["focused"] == true
    });
    held_number(mcp.call("fs_read", json!({"path": ".env"})));
    until(&shell, cx, "its toast", |cx| {
        label("toast-1", cx).is_some_and(|said| said.starts_with("Read “.env”?"))
    });
    assert_eq!(server.notified().len(), 1);
}

#[gpui_kit::test]
fn the_window_tells_the_daemon_when_it_is_focused_and_what_it_shows(cx: &mut TestAppContext) {
    let user = user();
    let Some(_bus) = Bus::start(&user) else {
        return;
    };
    project(&user);
    let (lead, _) = session(&user, "hello");
    let (shell, cx) = window(&user, cx);
    cx.update(|window, _| window.activate_window());
    until(&shell, cx, "the window says it is focused", |_| {
        presence(&user)["focused"] == true
    });

    cx.deactivate_window();

    until(&shell, cx, "the window says it lost the focus", |_| {
        presence(&user)["focused"] == false
    });
    cx.update(|window, _| window.activate_window());
    crate::window_notifications::open_session(&shell, &lead, cx);
    until(&shell, cx, "the window says which session is open", |_| {
        presence(&user)["session"] == lead
    });
}

#[gpui_kit::test]
fn with_the_window_focused_the_notification_is_a_toast_not_a_system_one(cx: &mut TestAppContext) {
    let user = user().without_reports();
    let Some(bus) = Bus::start(&user) else {
        return;
    };
    let server = Notifications::start(&bus, &["actions", "body"]);
    let played = desktop::with_fake_audio(&user);
    project(&user);
    let (lead, mcp) = session(&user, "hello");
    let (shell, cx) = window(&user, cx);
    cx.update(|window, _| window.activate_window());
    until(&shell, cx, "the window says it is focused", |_| {
        presence(&user)["focused"] == true
    });
    settle(cx);

    let number = held_number(mcp.call("fs_read", json!({"path": ".env"})));
    until(&shell, cx, "the toast", |cx| has("toast-1", cx));

    // It comes down into place with the title and the excerpt of the notification.
    cx.update(|window, cx| window.simulate_next_frame(cx));
    cx.run_until_parked();
    let first = rect("toast-1", cx);
    settle(cx);
    let rested = rect("toast-1", cx);
    assert!(
        first.origin.y < rested.origin.y,
        "it comes down: {first:?} to {rested:?}"
    );
    // The call whole, and why the gate held it: what Allow allows is what the toast says.
    let said = label("toast-1", cx).unwrap_or_default();
    assert!(
        said.starts_with("Read “.env”?") && said.contains(".env"),
        "{said}"
    );
    let reasons = pending(&user)[0]["reasons"].clone();
    for reason in reasons.as_array().unwrap() {
        let reason = reason.as_str().unwrap();
        assert!(said.contains(reason), "{reason}: {said}");
    }
    assert_eq!(label("toast-1-action", cx).as_deref(), Some("No"));
    assert_eq!(
        label("toast-1-action-2", cx).as_deref(),
        Some("Let it read")
    );
    // The desktop is told nothing, and the sound plays, once, in the daemon.
    eventually("the sound", || desktop::played(&played) == ["double-tap"]);
    assert!(server.notified().is_empty(), "{:?}", server.notified());

    // It waits for its answer, however long.
    cx.executor().advance_clock(Duration::from_secs(60));
    settle(cx);
    assert!(has("toast-1", cx), "it stays");

    // Allow answers the request, and the toast folds away; nothing is drawn at rest.
    cx.update(|window, cx| window.click("toast-1-action-2", cx));
    until(&shell, cx, "the request was decided", |_| {
        pending(&user).is_empty()
    });
    assert_eq!(state_of(&user, &lead, number), "allowed");
    // Its button answers, and opens nothing.
    settle(cx);
    let opened = shell.read_with(cx, |s, cx| s.main().read(cx).session_page().is_some());
    assert!(!opened, "Allow opened the session");
    until_folded(&shell, cx, "the toast left", |cx| !has("toast-1", cx));
    settle(cx);
    assert_eq!(frames_pending(cx), 0, "at rest after the toast left");
    assert!(server.notified().is_empty());
}

#[gpui_kit::test]
fn the_toast_of_a_request_too_long_to_read_whole_offers_deny_and_open_only(
    cx: &mut TestAppContext,
) {
    let user = user();
    let Some(_bus) = Bus::start(&user) else {
        return;
    };
    project(&user);
    let (lead, mcp) = session(&user, "hello");
    let (shell, cx) = window(&user, cx);
    cx.update(|window, _| window.activate_window());
    until(&shell, cx, "the window says it is focused", |_| {
        presence(&user)["focused"] == true
    });
    settle(cx);

    let path = format!("{}/.env", ["folder"; 24].join("/"));
    let number = held_number(mcp.call("fs_read", json!({"path": path})));
    until(&shell, cx, "the toast", |cx| has("toast-1", cx));
    settle(cx);

    assert_eq!(label("toast-1-action", cx).as_deref(), Some("No"));
    assert!(!has("toast-1-action-2", cx), "no Allow beside Deny");
    assert!(has("toast-1-open", cx), "a click opens the session");
    cx.update(|window, cx| window.click("toast-1-action", cx));
    until(&shell, cx, "the request was denied", |_| {
        state_of(&user, &lead, number) == "denied"
    });
}

#[gpui_kit::test]
fn the_toast_of_a_question_has_a_button_for_each_choice_which_answers_it(cx: &mut TestAppContext) {
    let user = user();
    let Some(_bus) = Bus::start(&user) else {
        return;
    };
    user.fake_script(json!({"turns": [
        {"when": "choose", "do": [
            {"mcp": {"tool": "ask", "arguments": {"questions": [{"question": "Which branch?",
                "options": [{"label": "main"}, {"label": "dev"}]}]}}},
            {"say": "Asked."}]}
    ]}));
    project(&user);
    let (shell, cx) = window(&user, cx);
    cx.update(|window, _| window.activate_window());
    until(&shell, cx, "the window says it is focused", |_| {
        presence(&user)["focused"] == true
    });
    settle(cx);

    let (lead, _) = session(&user, "choose");
    until(&shell, cx, "the toast", |cx| has("toast-1-action-2", cx));
    settle(cx);
    assert_eq!(label("toast-1-action", cx).as_deref(), Some("main"));
    assert_eq!(label("toast-1-action-2", cx).as_deref(), Some("dev"));
    cx.update(|window, cx| window.click("toast-1-action-2", cx));

    until(&shell, cx, "the question was answered", |_| {
        let shown = user.call("agent.show", json!({"agent": lead})).unwrap();
        let events = shown["events"].as_array().unwrap();
        events.iter().any(|event| {
            event["name"] == "agent.answered"
                && event["data"]["answers"] == json!([{"choices": ["dev"]}])
        })
    });
    until_folded(&shell, cx, "the toast left", |cx| !has("toast-1", cx));
}

#[gpui_kit::test]
fn a_toast_opens_its_session_on_a_click(cx: &mut TestAppContext) {
    let user = user().without_reports();
    let Some(_bus) = Bus::start(&user) else {
        return;
    };
    project(&user);
    let (_, mcp) = session(&user, "hello");
    let (shell, cx) = window(&user, cx);
    cx.update(|window, _| window.activate_window());
    until(&shell, cx, "the window says it is focused", |_| {
        presence(&user)["focused"] == true
    });
    settle(cx);

    let number = held_number(mcp.call("fs_read", json!({"path": ".env"})));
    until(&shell, cx, "the toast", |cx| has("toast-1-open", cx));
    settle(cx);
    cx.update(|window, cx| window.click("toast-1-open", cx));

    until(&shell, cx, "the session's page opens on its card", |cx| {
        shell.read_with(cx, |s, cx| {
            let page = s.main().read(cx).session_page().cloned();
            page.is_some_and(|page| page.read(cx).waiting().read(cx).pointed() == Some(number))
        })
    });
    until(&shell, cx, "the card", |cx| {
        has(format!("allow-{number}"), cx)
    });
    until_folded(&shell, cx, "the toast left", |cx| !has("toast-1", cx));
}

#[gpui_kit::test]
fn the_toast_of_a_request_answered_elsewhere_is_withdrawn(cx: &mut TestAppContext) {
    let user = user();
    let Some(_bus) = Bus::start(&user) else {
        return;
    };
    project(&user);
    let (_, mcp) = session(&user, "hello");
    let (shell, cx) = window(&user, cx);
    cx.update(|window, _| window.activate_window());
    until(&shell, cx, "the window says it is focused", |_| {
        presence(&user)["focused"] == true
    });
    settle(cx);
    let number = held_number(mcp.call("fs_read", json!({"path": ".env"})));
    until(&shell, cx, "the toast", |cx| has("toast-1", cx));

    user.call("approval.deny", json!({"number": number}))
        .unwrap();

    until_folded(&shell, cx, "the toast folded away", |cx| {
        !has("toast-1", cx)
    });
    settle(cx);
    assert_eq!(frames_pending(cx), 0);
}

#[gpui_kit::test]
fn a_request_of_another_machine_is_a_toast_answered_there(cx: &mut TestAppContext) {
    use crate::remote::{Machine, pc_and_server_on};
    let (_hub, pc, server) =
        pc_and_server_on(Machine::of(common::User::new()), user().without_reports());
    project(&server.user);
    let (lead, mcp) = session(&server.user, "hello");
    let (other, other_mcp) = session(&server.user, "hello again");
    let (shell, cx) = crate::window_bots::window_signing(&pc, cx);
    cx.update(|window, _| window.activate_window());
    until(&shell, cx, "the window lists the server's sessions", |cx| {
        shell.read_with(cx, |s, _| {
            [&lead, &other].iter().all(|id| {
                let row = format!("{id}@server");
                s.snapshot().elsewhere(&row).is_some()
            })
        })
    });
    // Any input says the user is at it.
    let middle = cx.update(|window, _| window.find("sidebar").bounds().center());
    cx.simulate_event(gpui_kit::ScrollEvent {
        position: middle,
        delta: gpui_kit::ScrollDelta::Pixels(gpui_kit::point(gpui_kit::px(0.), gpui_kit::px(-20.))),
        ..Default::default()
    });
    until(&shell, cx, "the server knows where the user is", |_| {
        let status = server.user.call("notifications.status", json!({}));
        status.unwrap()["at"] == "pc" && presence(&pc.user)["focused"] == true
    });

    // The toast a request of this machine would be, answered on the server.
    let number = held_number(mcp.call("fs_read", json!({"path": ".env"})));
    until(&shell, cx, "the toast", |cx| has("toast-1", cx));
    let said = label("toast-1", cx).unwrap_or_default();
    assert!(said.starts_with("Read “.env”? · server"), "{said}");
    assert_eq!(label("toast-1-action", cx).as_deref(), Some("No"));
    assert_eq!(
        label("toast-1-action-2", cx).as_deref(),
        Some("Let it read")
    );
    settle(cx);
    cx.update(|window, cx| window.click("toast-1-action", cx));
    until(&shell, cx, "the request was denied", |_| {
        state_of(&server.user, &lead, number) == "denied"
    });

    // One of the other session, answered on the server, folds its toast away.
    let number = held_number(other_mcp.call("fs_read", json!({"path": "other/.env"})));
    until(&shell, cx, "the second toast", |cx| has("toast-2", cx));
    server
        .user
        .call("approval.deny", json!({"number": number}))
        .unwrap();
    until_folded(&shell, cx, "the second toast left", |cx| {
        !has("toast-2", cx)
    });

    // And a click opens the server's session here.
    held_number(other_mcp.call("fs_read", json!({"path": "third/.env"})));
    until(&shell, cx, "the third toast", |cx| has("toast-3-open", cx));
    settle(cx);
    cx.update(|window, cx| window.click("toast-3-open", cx));
    until(&shell, cx, "the server's session opens", |cx| {
        shell.read_with(cx, |s, cx| {
            let page = s.main().read(cx).session_page().cloned();
            page.is_some_and(|page| page.read(cx).id() == other)
        })
    });
}

#[gpui_kit::test]
fn nothing_is_toasted_for_the_session_the_window_shows(cx: &mut TestAppContext) {
    let user = user();
    let Some(_bus) = Bus::start(&user) else {
        return;
    };
    project(&user);
    let (open, open_mcp) = session(&user, "hello");
    let (_, other_mcp) = session(&user, "hello again");
    let (shell, cx) = window(&user, cx);
    cx.update(|window, _| window.activate_window());
    crate::window_notifications::open_session(&shell, &open, cx);
    until(&shell, cx, "the window says which session is open", |_| {
        presence(&user)["session"] == open
    });

    held_number(open_mcp.call("fs_read", json!({"path": ".env"})));
    held_number(other_mcp.call("fs_read", json!({"path": ".env"})));

    // The other's toast is the first the window drew: the open session's rang nothing.
    until(&shell, cx, "the toast", |cx| has("toast-1", cx));
    let said = label("toast-1", cx).unwrap_or_default();
    assert!(said.starts_with("Read “.env”?"), "{said}");
    assert!(!has("toast-2", cx));
}

#[gpui_kit::test]
fn settings_say_when_this_desktop_shows_no_notifications(cx: &mut TestAppContext) {
    // The harness's bus is a path nobody listens on: no session bus.
    let user = user();
    project(&user);
    let (_, mcp) = session(&user, "hello");
    let (shell, cx) = window(&user, cx);
    cx.update(|window, _| window.activate_window());
    held_number(mcp.call("fs_read", json!({"path": ".env"})));
    eventually("the daemon knows it has no desktop", || {
        user.call("notifications.status", json!({})).unwrap()["desktop"]["shows"] == false
    });

    cx.update(|window, cx| window.click("settings", cx));
    until(&shell, cx, "the settings page is shown", |cx| {
        shell.read_with(cx, |s, cx| s.main().read(cx).settings_page().is_some())
    });
    cx.update(|window, cx| window.click("settings-tabs-notifications", cx));

    until(&shell, cx, "the line of the desktop", |cx| {
        has("desktop-notifications", cx)
    });
    assert_eq!(
        label("desktop-notifications", cx).as_deref(),
        Some("This desktop shows no notifications")
    );
    settle(cx);
    settle(cx);
    assert_eq!(frames_pending(cx), 0, "at rest with the line shown");
}

/// The bot Ada, in Ask, once it answered its first message: its id and its MCP
/// session.
fn bot(user: &common::User) -> (String, common::mcp::Mcp) {
    let made = user
        .call(
            "bot.create",
            json!({"name": "Ada", "look": {"colour": "#4f8cf7"}, "mode": "ask"}),
        )
        .unwrap();
    let id = made["bot"]["id"].as_str().unwrap().to_owned();
    let opened = user.received_requests("session/new").len();
    user.call("bot.send", json!({"bot": id, "message": "hello"}))
        .unwrap();
    let (url, authorization) = common::mcp::server_of(user, opened);
    eventually("the bot's answer", || {
        user.call("agent.show", json!({"agent": id})).unwrap()["agent"]["state"] == "idle"
    });
    (id, common::mcp::Mcp::initialize(&url, &authorization))
}

/// The Allow of the card of request `number` in the rail, whichever origin keys it.
fn allow_of(number: u64, cx: &mut gpui_kit::VisualTestContext) -> Option<String> {
    [format!("allow-{number}"), format!("allow-here-{number}")]
        .into_iter()
        .find(|id| has(id.clone(), cx))
}

#[gpui_kit::test]
fn a_bot_s_held_session_read_is_a_card_with_allow_in_the_rail_and_no_toast(
    cx: &mut TestAppContext,
) {
    let user = user();
    let Some(_bus) = Bus::start(&user) else {
        return;
    };
    project(&user);
    let (target, _) = session(&user, "hello");
    let (id, mcp) = bot(&user);
    let (shell, cx) = window(&user, cx);
    cx.update(|window, _| window.activate_window());
    until(&shell, cx, "the bot listed", |cx| {
        has(flottille_window::bots::bot_row_id(&id), cx)
    });
    settle(cx);
    cx.update(|window, cx| window.click(flottille_window::bots::bot_row_id(&id), cx));
    until(&shell, cx, "the window says the bot's page is open", |_| {
        presence(&user)["focused"] == true
            && presence(&user)["session"] == id
            && presence(&user)["active"] == true
    });

    let number = held_number(mcp.call("session_read", json!({"session": target, "last": 6})));

    // Its card is in the rail, Deny and the action, which answers it. A bot with nothing has its
    // work closed: it opens for the request, which takes some frames.
    until(&shell, cx, "the card's Allow", |cx| {
        settle(cx);
        allow_of(number, cx).is_some()
    });
    settle(cx);
    assert!(!has("toast-1", cx), "the page in sight rings no toast");
    let allow = allow_of(number, cx).unwrap();
    assert_eq!(label(allow.clone(), cx).as_deref(), Some("Let it read"));
    assert!(has(allow.replace("allow-", "deny-"), cx), "Deny beside it");
    cx.update(|window, cx| window.click(allow, cx));
    until(&shell, cx, "the request was allowed", |_| {
        state_of(&user, &id, number) == "allowed"
    });
}

#[gpui_kit::test]
fn a_session_s_held_session_read_is_a_card_with_allow_in_the_rail_and_no_toast(
    cx: &mut TestAppContext,
) {
    let user = user();
    let Some(_bus) = Bus::start(&user) else {
        return;
    };
    project(&user);
    let (target, _) = session(&user, "hello");
    let (open, mcp) = session(&user, "hello again");
    let (shell, cx) = window(&user, cx);
    cx.update(|window, _| window.activate_window());
    crate::window_notifications::open_session(&shell, &open, cx);
    until(&shell, cx, "the window says which session is open", |_| {
        presence(&user)["session"] == open && presence(&user)["active"] == true
    });

    let number = held_number(mcp.call("session_read", json!({"session": target, "last": 6})));

    until(&shell, cx, "the card's Allow", |cx| {
        allow_of(number, cx).is_some()
    });
    settle(cx);
    assert!(!has("toast-1", cx), "the page in sight rings no toast");
    let allow = allow_of(number, cx).unwrap();
    assert_eq!(label(allow.clone(), cx).as_deref(), Some("Let it read"));
    assert!(has(allow.replace("allow-", "deny-"), cx), "Deny beside it");
    cx.update(|window, cx| window.click(allow, cx));
    until(&shell, cx, "the request was allowed", |_| {
        state_of(&user, &open, number) == "allowed"
    });
}
