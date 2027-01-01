//! The window at rest (#444): once a page has settled, with every agent idle, no run and nothing
//! moving, the window draws no frame and asks for none, on GPUI's test platform in front of a
//! real daemon whose agents are the fake ACP agent. No window opens on a screen.

use crate::common;

use std::sync::Arc;
use std::time::{Duration, Instant};

use common::User;
use common::mcp::{Mcp, server_of};
use flottille_window::Shell;
use flottille_window::shell::Selection;
use flottille_window::state::PULSE_SPAN;
use flottille_window::tree::{Part, session_id};
use gpui_design_system::omarchy::Environment;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{Entity, Focusable as _, TestAppContext, VisualTestContext, px, size};
use serde_json::json;

/// A user whose fake agent answers "ok", with the project `app` over a throwaway repository and
/// a session in it whose first turn ended: the session's id.
fn idle_session(user: &User) -> String {
    std::fs::write(user.path("os-release"), "NAME=Test\nID=test\n").unwrap();
    let folder = user.path("work/app");
    user.git_init(&folder);
    std::fs::write(folder.join("README.md"), "app\n").unwrap();
    user.git(&folder, &["add", "README.md"]);
    user.git(&folder, &["commit", "--quiet", "-m", "start"]);
    user.call("project.add", json!({"folder": folder, "name": "app"}))
        .unwrap();
    let answer = user
        .call("agent.start", json!({"project": "app", "message": "hello"}))
        .unwrap();
    let id = answer["agent"]["id"].as_str().unwrap().to_owned();
    eventually("the first turn ends", || {
        user.call("agent.show", json!({"agent": id})).unwrap()["agent"]["state"] == "idle"
    });
    id
}

fn eventually(what: &str, check: impl Fn() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(20);
    while !check() {
        assert!(Instant::now() < deadline, "{what} never happened");
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn window<'a>(
    user: &User,
    cx: &'a mut TestAppContext,
) -> (Entity<Shell>, &'a mut VisualTestContext) {
    let env = Environment {
        os_release: user.path("os-release"),
        state_home: user.path("state"),
    };
    cx.update(|cx| flottille_window::init_with(env, cx));
    let connect = Arc::new(user.connector());
    let (shell, cx) = cx.add_window_view(|window, cx| Shell::new_polled(connect, window, cx));
    cx.simulate_resize(size(px(1280.), px(800.)));
    (shell, cx)
}

/// One step of the window as the platform would run it: what the link sent, a frame if one was
/// asked, what it started. How many animation frames were asked.
fn step(shell: &Entity<Shell>, by: Duration, cx: &mut VisualTestContext) -> usize {
    shell.update_in(cx, |shell, window, cx| shell.poll(window, cx));
    cx.executor().advance_clock(by);
    cx.run_until_parked();
    let asked = cx.update(|window, cx| window.simulate_next_frame(cx));
    cx.run_until_parked();
    asked
}

fn until(
    shell: &Entity<Shell>,
    cx: &mut VisualTestContext,
    what: &str,
    check: impl Fn(&mut VisualTestContext) -> bool,
) {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        step(shell, Duration::from_millis(16), cx);
        if check(cx) {
            return;
        }
        assert!(Instant::now() < deadline, "{what} never happened");
        std::thread::sleep(Duration::from_millis(25));
    }
}

/// Lets the page's entrance, every motion and every read it started end: the window runs until it
/// has asked for no animation frame over a second of its own clock and over two seconds of real
/// time, so that what the daemon answers late has come, and starts again from zero when a frame
/// is asked. How much of its clock a real second holds is the machine's (a loaded one draws
/// fewer frames in it), so the wait is for the quiet, not for a number of steps.
fn settle(shell: &Entity<Shell>, cx: &mut VisualTestContext) {
    const STEP: Duration = Duration::from_millis(16);
    let began = Instant::now();
    let mut last_asked = began;
    let mut quiet = Duration::ZERO;
    while quiet < Duration::from_secs(1) || last_asked.elapsed() < Duration::from_secs(2) {
        assert!(
            began.elapsed() < Duration::from_secs(60),
            "the window never stopped asking for animation frames"
        );
        // The sea of a window with no bot moves for a while on the window's clock, by design.
        let sea = shell.read_with(cx, |shell, cx| {
            let page = shell.main().read(cx).no_bot_page();
            page.is_some_and(|page| page.read(cx).sea().read(cx).moves())
        });
        if step(shell, STEP, cx) == 0 && !sea {
            quiet += STEP;
        } else {
            quiet = Duration::ZERO;
            last_asked = Instant::now();
        }
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// Lets the pulse of a wait for the user end (`PULSE_SPAN`): it moves, by design, while the wait
/// is new and draws no animation frame, so `settle` does not wait for it; the window's clock is
/// moved past it, and the page settles on the still dot.
fn past_the_pulse(shell: &Entity<Shell>, cx: &mut VisualTestContext) {
    step(shell, PULSE_SPAN, cx);
    settle(shell, cx);
}

/// What the window drew and asked for over ten seconds of its clock (and a few of the daemon's):
/// the frames drawn, the animation frames asked.
fn frames_at_rest(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> (u64, usize) {
    cx.update(|window, _| window.reset_layout_stats());
    let mut asked = 0;
    let mut gone = Duration::ZERO;
    while gone < Duration::from_secs(10) {
        asked += step(shell, Duration::from_millis(16), cx);
        gone += Duration::from_millis(16);
    }
    let drawn = cx.update(|window, _| window.layout_stats().frames);
    (drawn, asked)
}

#[gpui_kit::test]
fn the_window_draws_no_frame_at_rest_on_the_session_page(cx: &mut TestAppContext) {
    let user = User::with_fake_agent();
    let id = idle_session(&user);
    let (shell, cx) = window(&user, cx);
    until(&shell, cx, "the session is in the tree", |cx| {
        cx.update(|window, _| window.try_find(session_id(&id)).is_some())
    });
    settle(&shell, cx);
    cx.update(|window, cx| window.click(session_id(&id), cx));
    until(
        &shell,
        cx,
        "the session's page shows its conversation",
        |cx| {
            shell.read_with(cx, |s, cx| {
                s.main()
                    .read(cx)
                    .session_page()
                    .is_some_and(|page| !page.read(cx).conversation().read(cx).rows().is_empty())
            })
        },
    );
    settle(&shell, cx);

    assert_eq!(
        frames_at_rest(&shell, cx),
        (0, 0),
        "(frames drawn, frames asked)"
    );
}

#[gpui_kit::test]
fn the_window_draws_no_frame_at_rest_on_a_session_s_steps_with_its_change_beside_the_talk(
    cx: &mut TestAppContext,
) {
    let user = User::with_fake_agent();
    let id = idle_session(&user);
    let (shell, cx) = window(&user, cx);
    cx.simulate_resize(gpui_kit::size(gpui_kit::px(1440.), gpui_kit::px(900.)));
    until(&shell, cx, "the session is in the tree", |cx| {
        cx.update(|window, _| window.try_find(session_id(&id)).is_some())
    });
    settle(&shell, cx);
    cx.update(|window, cx| window.click(session_id(&id), cx));
    until(&shell, cx, "the session's conversation", |cx| {
        shell.read_with(cx, |s, cx| {
            s.main()
                .read(cx)
                .session_page()
                .is_some_and(|page| !page.read(cx).conversation().read(cx).rows().is_empty())
        })
    });
    let page = shell
        .read_with(cx, |s, cx| s.main().read(cx).session_page().cloned())
        .unwrap();
    let call = |seq: u64, data: serde_json::Value| flottille_protocol::Event {
        seq,
        at: seq,
        name: "agent.tool_call".into(),
        data,
    };
    page.update(cx, |page, cx| {
        let token = page.token().unwrap();
        page.apply(
            token,
            flottille_window::session_link::SessionUpdate::History {
                events: vec![
                    call(
                        10_000,
                        json!({"id": "e", "title": "fs_edit", "status": "in_progress",
                            "raw_input": {"path": "a.rs", "edits": [{"old": "a", "new": "b"}]}}),
                    ),
                    call(
                        10_001,
                        json!({"id": "e", "update": true, "status": "completed"}),
                    ),
                ],
                earlier: false,
            },
            cx,
        );
        page.open_change(Some("a.rs"), cx);
    });
    settle(&shell, cx);
    cx.update(|window, _| {
        assert!(window.try_find("session-change").is_some());
        assert!(window.try_find("change-a.rs-lines").is_some());
    });
    assert_eq!(
        frames_at_rest(&shell, cx),
        (0, 0),
        "(frames drawn, frames asked)"
    );
}

#[gpui_kit::test]
fn the_window_draws_no_frame_at_rest_on_a_bots_page_with_its_question_waiting(
    cx: &mut TestAppContext,
) {
    let user = User::with_fake_agent();
    user.fake_script(json!({"turns": [
        {"when": "ship it", "do": [
            {"mcp": {"tool": "ask", "arguments": {"questions": [
                {"question": "Merge now?", "options": [{"label": "Merge"}, {"label": "Wait"}]}
            ]}}},
            {"say": "Asked."}]}
    ]}));
    idle_session(&user);
    let bot =
        user.bot_opened(json!({"name": "Ada", "look": {"colour": "#4f8cf7"}}), true)["bot"]["id"]
            .as_str()
            .unwrap()
            .to_owned();
    user.call("bot.send", json!({"bot": bot, "message": "ship it"}))
        .unwrap();
    let (shell, cx) = window(&user, cx);
    let dot = gpui_kit::ElementId::Name(format!("bot-row-{bot}-mark").into());
    until(&shell, cx, "its row says it needs you", |cx| {
        cx.update(|window, _| window.try_find(dot.clone()).is_some())
    });
    until(&shell, cx, "its card on its page", |cx| {
        shell.read_with(cx, |s, cx| {
            s.main()
                .read(cx)
                .session_page()
                .is_some_and(|page| page.read(cx).ask_dock().read(cx).shown().is_some())
        })
    });
    settle(&shell, cx);
    past_the_pulse(&shell, cx);

    assert_eq!(
        frames_at_rest(&shell, cx),
        (0, 0),
        "(frames drawn, frames asked)"
    );
}

#[gpui_kit::test]
fn the_window_draws_no_frame_at_rest_on_a_new_bots_page_saying_what_to_write(
    cx: &mut TestAppContext,
) {
    let user = User::with_fake_agent();
    idle_session(&user);
    user.bot_opened(json!({"name": "Ada", "look": {"colour": "#4f8cf7"}}), true);
    let (shell, cx) = window(&user, cx);
    until(&shell, cx, "its empty state", |cx| {
        cx.update(|window, _| window.try_find("bot-greeting").is_some())
    });
    settle(&shell, cx);
    past_the_pulse(&shell, cx);

    assert_eq!(
        frames_at_rest(&shell, cx),
        (0, 0),
        "(frames drawn, frames asked)"
    );
}

/// #2679: 200 sessions and 40 projects, scrolled, then at rest.
/// The sea moves for eight seconds and a half as the page comes, by design.
#[gpui_kit::test]
fn the_window_draws_no_frame_at_rest_on_the_page_with_no_bot_once_the_sea_is_flat(
    cx: &mut TestAppContext,
) {
    let user = User::with_fake_agent();
    std::fs::write(user.path("os-release"), "NAME=Test\nID=test\n").unwrap();
    let (shell, cx) = window(&user, cx);
    until(&shell, cx, "the page with no bot", |cx| {
        cx.update(|window, _| window.try_find("first-bot").is_some())
    });
    let (drawn, _) = frames_at_rest(&shell, cx);
    assert!(drawn > 100, "the sea moves as the page comes: {drawn}");
    settle(&shell, cx);

    assert_eq!(
        frames_at_rest(&shell, cx),
        (0, 0),
        "(frames drawn, frames asked)"
    );
}

#[gpui_kit::test]
fn the_window_draws_no_frame_at_rest_with_a_list_of_200_sessions_scrolled(cx: &mut TestAppContext) {
    let user = User::with_fake_agent();
    let id = idle_session(&user);
    let (shell, cx) = window(&user, cx);
    until(&shell, cx, "its row", |cx| {
        cx.update(|window, _| window.try_find(session_id(&id)).is_some())
    });
    settle(&shell, cx);
    let read = shell.read_with(cx, |s, _| {
        let mut read = s.snapshot().clone();
        let (session, project) = (read.sessions[0].clone(), read.projects[0].clone());
        read.projects.extend((0..40).map(|at| {
            let name = format!("project-{at}");
            flottille_window::model::Project {
                name,
                ..project.clone()
            }
        }));
        read.sessions.extend((0..200).map(|at| {
            let id = format!("s{at}");
            flottille_window::model::Session {
                id,
                project: format!("project-{}", at % 40),
                ..session.clone()
            }
        }));
        read
    });
    shell.read_with(cx, |s, _| {
        s.send_update(flottille_window::link::Update::Snapshot(read, 0))
    });
    until(&shell, cx, "the 200 rows", |cx| {
        shell.read_with(cx, |s, cx| s.sidebar().read(cx).own().read(cx).count()) == 201
    });
    settle(&shell, cx);
    let at = cx.update(|window, _| {
        let rows = flottille_window::tree::sessions_scroll_id();
        window.find(rows).bounds().center()
    });
    for _ in 0..10 {
        cx.simulate_event(gpui_kit::ScrollEvent {
            position: at,
            delta: gpui_kit::ScrollDelta::Pixels(gpui_kit::point(px(0.), px(-300.))),
            ..Default::default()
        });
        step(&shell, Duration::from_millis(16), cx);
    }
    settle(&shell, cx);

    assert_eq!(
        frames_at_rest(&shell, cx),
        (0, 0),
        "(frames drawn, frames asked)"
    );
}

#[gpui_kit::test]
fn the_window_draws_no_frame_at_rest_on_a_bots_session(cx: &mut TestAppContext) {
    let user = User::with_fake_agent();
    idle_session(&user);
    let bot = user
        .call(
            "bot.create",
            json!({"name": "Ada", "look": {"colour": "#4f8cf7"}, "mode": "full"}),
        )
        .unwrap()["bot"]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let opened = user.received_requests("session/new").len();
    user.call("bot.send", json!({"bot": bot, "message": "hello"}))
        .unwrap();
    let (url, authorization) = server_of(&user, opened);
    eventually("the bot's answer", || {
        user.call("agent.show", json!({"agent": bot})).unwrap()["agent"]["state"] == "idle"
    });
    let mcp = Mcp::initialize(&url, &authorization);
    let added = mcp.call(
        "bot_task",
        json!({"action": "add", "title": "Fix the login"}),
    );
    assert!(!added.error, "{}", added.text);
    let task: u64 = added.text["Task ".len()..]
        .split_whitespace()
        .next()
        .unwrap()
        .parse()
        .unwrap();
    let launched = mcp.call(
        "agent_launch",
        json!({"kind": "led", "task": task, "title": "Login", "brief": "Fix the login."}),
    );
    assert!(!launched.error, "{}", launched.text);
    let id = user.call("agent.list", json!({})).unwrap()["agents"]
        .as_array()
        .unwrap()
        .iter()
        .find(|agent| agent["title"] == "Login")
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_owned();
    eventually("its first turn ends", || {
        user.call("agent.show", json!({"agent": id})).unwrap()["agent"]["state"] == "idle"
    });
    let (shell, cx) = window(&user, cx);
    // Its work at the right of its talk.
    cx.simulate_resize(size(px(1400.), px(800.)));
    // Its row is in its bot's page.
    let line = flottille_window::bots::bot_row_id(&bot);
    until(&shell, cx, "the bot's line", |cx| {
        cx.update(|window, _| window.try_find(line.clone()).is_some())
    });
    settle(&shell, cx);
    cx.update(|window, cx| window.click(line, cx));
    until(&shell, cx, "its row", |cx| {
        cx.update(|window, _| window.try_find(session_id(&id)).is_some())
    });
    settle(&shell, cx);
    cx.update(|window, cx| window.click(session_id(&id), cx));
    settle(&shell, cx);
    past_the_pulse(&shell, cx);

    assert_eq!(
        frames_at_rest(&shell, cx),
        (0, 0),
        "(frames drawn, frames asked)"
    );
}

#[gpui_kit::test]
fn the_window_draws_no_frame_at_rest_on_a_bots_page_with_its_tasks_and_a_card(
    cx: &mut TestAppContext,
) {
    let user = User::with_fake_agent().with_env("FLOTTILLE_TEST_CLOCK", "1");
    idle_session(&user);
    let bot = user.bot_opened(
        json!({"name": "Ada", "look": {"colour": "#4f8cf7"}, "mode": "full"}),
        true,
    )["bot"]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let opened = user.received_requests("session/new").len();
    user.call("bot.send", json!({"bot": bot, "message": "hello"}))
        .unwrap();
    let (url, authorization) = server_of(&user, opened);
    eventually("the bot's answer", || {
        user.call("agent.show", json!({"agent": bot})).unwrap()["agent"]["state"] == "idle"
    });
    let mcp = Mcp::initialize(&url, &authorization);
    // A task in progress, its card posted, and one still to do.
    for (title, state) in [
        ("Fix the login", "in_progress"),
        ("Add the export", "to_do"),
    ] {
        let added = mcp.call(
            "bot_task",
            json!({"action": "add", "title": title, "state": state}),
        );
        assert!(!added.error, "{}", added.text);
    }
    // What is to do is unfolded.
    user.call(
        "window.set",
        json!({"key": format!("rail-section:{bot}:tasks-to-do"), "value": true}),
    )
    .unwrap();
    // The first holds a ticket and a pull request, a row each on its card.
    let linked = mcp.call(
        "bot_task",
        json!({"action": "update", "task": 1, "ticket": "ABC-12", "pull": "#7"}),
    );
    assert!(!linked.error, "{}", linked.text);
    // Neither moved for 3 days: each says how long.
    user.call("test.advance", json!({"ms": 3 * 24 * 60 * 60 * 1000}))
        .unwrap();
    let (shell, cx) = window(&user, cx);
    // Its work at the right of its talk.
    cx.simulate_resize(size(px(1400.), px(800.)));
    // Its rail's sections are unfolded (#2251).
    until(&shell, cx, "its tasks, the card and how long", |cx| {
        cx.update(|window, _| {
            window
                .try_find(flottille_window::bot_tasks::task_line_id(2))
                .is_some()
                && window
                    .try_find(flottille_window::bot_tasks::card_id(1))
                    .is_some()
                && window
                    .try_find(flottille_window::bot_tasks::task_state_id(1))
                    .and_then(|found| found.label().map(str::to_owned))
                    .is_some_and(|said| said.starts_with("Stuck"))
                && window
                    .try_find(flottille_window::bot_tasks::card_ticket_id(1, "ABC-12"))
                    .is_some()
        })
    });
    settle(&shell, cx);
    past_the_pulse(&shell, cx);

    assert_eq!(
        frames_at_rest(&shell, cx),
        (0, 0),
        "(frames drawn, frames asked)"
    );
}

#[gpui_kit::test]
fn the_window_draws_no_frame_at_rest_on_a_bots_page_with_what_it_listens_to(
    cx: &mut TestAppContext,
) {
    use flottille_window::listens::{Listens, part_id};
    use flottille_window::session_link::SessionUpdate;
    let user = User::with_fake_agent();
    idle_session(&user);
    let bot = user.bot_opened(
        json!({"name": "Ada", "look": {"colour": "#4f8cf7"}, "mode": "ask"}),
        true,
    )["bot"]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let opened = user.received_requests("session/new").len();
    user.call("bot.send", json!({"bot": bot, "message": "hello"}))
        .unwrap();
    let (url, authorization) = server_of(&user, opened);
    eventually("the bot's answer", || {
        user.call("agent.show", json!({"agent": bot})).unwrap()["agent"]["state"] == "idle"
    });
    let mcp = Mcp::initialize(&url, &authorization);
    let added = mcp.call(
        "listen",
        json!({"action": "add", "title": "Every print", "program": "app.printer",
            "events": "all", "note": "Only say when a print is done."}),
    );
    assert!(!added.error, "{}", added.text);
    // And a date it keeps.
    let woken = mcp.call("wake", json!({"minutes": 2880, "why": "call Maya"}));
    assert!(!woken.error, "{}", woken.text);
    let (shell, cx) = window(&user, cx);
    // Its work at the right of its talk.
    cx.simulate_resize(size(px(1400.), px(800.)));
    until(&shell, cx, "its row", |cx| {
        let coming = flottille_window::coming::HEADING;
        cx.update(|window, _| {
            window.try_find(part_id(1, "line")).is_some() && window.try_find(coming).is_some()
        })
    });
    // Something was heard two days ago, and one of them held back.
    let at = flottille_window::shell::now_ms() - 2 * 24 * 60 * 60 * 1000 - 60_000;
    let mut said = user.call("bot.listens", json!({})).unwrap();
    said["listens"][0]["last"] = json!([
        {"name": "Finished", "data": "", "value": null, "at": at, "machine": "server",
            "held": null, "count": 1},
        {"name": "Started", "data": "", "value": null, "at": at, "machine": null,
            "held": "condition", "count": 1}
    ]);
    let page = shell
        .read_with(cx, |s, cx| s.main().read(cx).session_page().cloned())
        .unwrap();
    page.update(cx, |page, cx| {
        let token = page.token().unwrap();
        page.apply(token, SessionUpdate::BotListens(Listens::of(&said)), cx)
    });
    settle(&shell, cx);
    cx.update(|window, cx| window.click(part_id(1, "line"), cx));
    settle(&shell, cx);
    past_the_pulse(&shell, cx);

    assert_eq!(
        frames_at_rest(&shell, cx),
        (0, 0),
        "(frames drawn, frames asked)"
    );
}

#[gpui_kit::test]
fn the_window_draws_no_frame_at_rest_on_a_bots_settings_with_its_routines(cx: &mut TestAppContext) {
    let user = User::with_fake_agent();
    idle_session(&user);
    let bot = user.bot_opened(
        json!({"name": "Ada", "look": {"colour": "#4f8cf7"}, "mode": "full"}),
        true,
    )["bot"]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let opened = user.received_requests("session/new").len();
    user.call("bot.send", json!({"bot": bot, "message": "hello"}))
        .unwrap();
    let (url, authorization) = server_of(&user, opened);
    eventually("the bot's answer", || {
        user.call("agent.show", json!({"agent": bot})).unwrap()["agent"]["state"] == "idle"
    });
    let mcp = Mcp::initialize(&url, &authorization);
    let made = mcp.call(
        "routine",
        json!({"action": "create", "name": "Reviews", "prompt": "List my reviews",
            "schedule": "weekdays 08:30"}),
    );
    assert!(!made.error, "{}", made.text);
    let (shell, cx) = window(&user, cx);
    until(&shell, cx, "the bot's page", |cx| {
        cx.update(|window, _| window.try_find("bot-header").is_some())
    });
    // Tall enough for the whole form: what is under "More" is at its end.
    cx.simulate_resize(size(px(1280.), px(2400.)));
    settle(&shell, cx);
    shell.update_in(cx, |shell, window, cx| {
        shell.open_bot_settings(&bot, window, cx)
    });
    until(&shell, cx, "its settings", |cx| {
        cx.update(|window, _| window.try_find("bot-settings-more").is_some())
    });
    settle(&shell, cx);
    cx.update(|window, cx| window.click("bot-settings-more", cx));
    until(&shell, cx, "its routine in its settings", |cx| {
        cx.update(|window, _| window.try_find("bot-routine-Reviews").is_some())
    });
    settle(&shell, cx);

    assert_eq!(
        frames_at_rest(&shell, cx),
        (0, 0),
        "(frames drawn, frames asked)"
    );
}

#[gpui_kit::test]
fn the_window_draws_no_frame_at_rest_on_a_session_at_its_usage_limit(cx: &mut TestAppContext) {
    let user = User::with_fake_agent();
    user.fake_script(json!({"turns": [{"when": "hello", "do": [
        {"update": {"sessionUpdate": "session_info_update", "_meta": {"jetbrains": {"air":
            {"sessionFailure": {"severity": "error", "category": "limit",
                "message": "You've hit your weekly limit · resets whenever"}}}}}}]}]}));
    let id = idle_session(&user);
    let (shell, cx) = window(&user, cx);
    until(&shell, cx, "the session is in the tree", |cx| {
        cx.update(|window, _| window.try_find(session_id(&id)).is_some())
    });
    settle(&shell, cx);
    cx.update(|window, cx| window.click(session_id(&id), cx));
    until(&shell, cx, "the bar says it", |cx| {
        cx.update(|window, _| window.try_find("limit-bar").is_some())
    });
    settle(&shell, cx);

    assert_eq!(
        frames_at_rest(&shell, cx),
        (0, 0),
        "(frames drawn, frames asked)"
    );
}

#[gpui_kit::test]
fn the_window_draws_no_frame_at_rest_on_a_pinned_session(cx: &mut TestAppContext) {
    let user = User::with_fake_agent();
    let id = idle_session(&user);
    user.call("agent.pin", json!({"agent": id, "pinned": true}))
        .unwrap();
    let (shell, cx) = window(&user, cx);
    until(&shell, cx, "the session's pin is in the tree", |cx| {
        cx.update(|window, _| {
            window
                .try_find(flottille_window::tree::session_pinned_id(&id))
                .is_some()
        })
    });
    settle(&shell, cx);
    cx.update(|window, cx| window.click(session_id(&id), cx));
    until(&shell, cx, "the rail says the session stays open", |cx| {
        cx.update(|window, _| window.try_find("rail-pinned").is_some())
    });
    settle(&shell, cx);

    assert_eq!(
        frames_at_rest(&shell, cx),
        (0, 0),
        "(frames drawn, frames asked)"
    );
}

#[gpui_kit::test]
fn the_window_draws_no_frame_at_rest_on_the_session_page_with_quotes_and_a_quoted_message(
    cx: &mut TestAppContext,
) {
    let user = User::with_fake_agent();
    let id = idle_session(&user);
    // A message sent with a quote, and a draft that quotes twice, one answered: chips in the field.
    user.call(
        "agent.send",
        json!({"agent": id, "message": "and restart it", "quotes": [
            {"text": "hello", "answer": "8080", "from": {"agent": id, "seq": 1}}
        ]}),
    )
    .unwrap();
    eventually("the quoted message's turn ends", || {
        let shown = user.call("agent.show", json!({"agent": id})).unwrap();
        shown["agent"]["state"] == "idle"
            && shown["events"]
                .as_array()
                .unwrap()
                .iter()
                .filter(|e| e["name"] == "agent.turn_ended")
                .count()
                == 2
    });
    user.call(
        "draft.set",
        json!({"kind": "session", "target": id, "text": "half a thought", "quotes": [
            {"text": "hello", "answer": "yes"}, {"text": "and restart it"}
        ]}),
    )
    .unwrap();
    let (shell, cx) = window(&user, cx);
    until(&shell, cx, "the session is in the tree", |cx| {
        cx.update(|window, _| window.try_find(session_id(&id)).is_some())
    });
    settle(&shell, cx);
    cx.update(|window, cx| window.click(session_id(&id), cx));
    until(&shell, cx, "the composer holds the draft's quotes", |cx| {
        shell.read_with(cx, |s, cx| {
            s.reply_of(&id)
                .is_some_and(|reply| reply.read(cx).quoted(cx).len() == 2)
        })
    });
    settle(&shell, cx);
    let text = shell.read_with(cx, |s, cx| {
        s.reply_of(&id)
            .map(|reply| reply.read(cx).message_text(cx))
            .unwrap_or_default()
    });
    assert_eq!(
        text, "[Quote 1] yes\n[Quote 2]\nhalf a thought",
        "its chips in the field first, each answer after its chip"
    );

    assert_eq!(
        frames_at_rest(&shell, cx),
        (0, 0),
        "(frames drawn, frames asked)"
    );
}

#[gpui_kit::test]
fn the_window_draws_no_frame_at_rest_on_the_project_page(cx: &mut TestAppContext) {
    let user = User::with_fake_agent();
    idle_session(&user);
    let (shell, cx) = window(&user, cx);
    until(&shell, cx, "the project is known", |cx| {
        shell.read_with(cx, |s, _| !s.snapshot().projects.is_empty())
    });
    shell.update_in(cx, |s, window, cx| {
        s.open(Selection::Project("app".into()), window, cx)
    });
    until(&shell, cx, "the project's page is shown", |cx| {
        shell.read_with(cx, |s, cx| s.main().read(cx).project_page().is_some())
    });
    settle(&shell, cx);

    assert_eq!(
        frames_at_rest(&shell, cx),
        (0, 0),
        "(frames drawn, frames asked)"
    );
}

#[gpui_kit::test]
fn the_window_draws_no_frame_at_rest_on_each_tab_of_the_project_page(cx: &mut TestAppContext) {
    let user = User::with_fake_agent();
    idle_session(&user);
    user.call(
        "workspace.create",
        json!({"project": "app", "name": "login"}),
    )
    .unwrap();
    eventually("the workspace is ready", || {
        user.call("workspace.show", json!({"project": "app", "name": "login"}))
            .unwrap()["state"]
            == "ready"
    });
    let (shell, cx) = window(&user, cx);
    until(&shell, cx, "the project is known", |cx| {
        shell.read_with(cx, |s, _| !s.snapshot().projects.is_empty())
    });
    shell.update_in(cx, |s, window, cx| {
        s.open(Selection::Project("app".into()), window, cx)
    });
    until(&shell, cx, "Work shows the workspace", |cx| {
        cx.update(|window, _| window.try_find("place-login").is_some())
    });
    settle(&shell, cx);
    assert_eq!(
        frames_at_rest(&shell, cx),
        (0, 0),
        "Work: (frames drawn, frames asked)"
    );

    for tab in ["pulls", "tickets", "work"] {
        let id = format!("project-tabs-{tab}");
        cx.update(|window, cx| window.click(id, cx));
        settle(&shell, cx);
        assert_eq!(
            frames_at_rest(&shell, cx),
            (0, 0),
            "{tab}: (frames drawn, frames asked)"
        );
    }
}

#[gpui_kit::test]
fn the_window_draws_no_frame_at_rest_on_the_memory_tab_with_an_entry_unfolded(
    cx: &mut TestAppContext,
) {
    let user = User::with_fake_agent();
    idle_session(&user);
    let id = user
        .call(
            "memory.write",
            json!({"scope": "project", "project": "app", "type": "decision",
                "title": "A fixed backoff of 20 s for the upload retry",
                "fields": {"why": "the storage API limits each key to 30 requests a minute"}}),
        )
        .unwrap()["entry"]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let (shell, cx) = window(&user, cx);
    until(&shell, cx, "the project is known", |cx| {
        shell.read_with(cx, |s, _| !s.snapshot().projects.is_empty())
    });
    shell.update_in(cx, |s, window, cx| {
        s.open(Selection::Project("app".into()), window, cx)
    });
    until(&shell, cx, "the Memory tab shows", |cx| {
        cx.update(|window, _| window.try_find("project-tabs-memory").is_some())
    });
    settle(&shell, cx);
    cx.update(|window, cx| window.click("project-tabs-memory", cx));
    let row = format!("memory-entry-{id}");
    until(&shell, cx, "the entry's row shows", |cx| {
        cx.update(|window, _| window.try_find(row.clone()).is_some())
    });
    settle(&shell, cx);
    assert_eq!(frames_at_rest(&shell, cx), (0, 0), "the list");
    cx.update(|window, cx| window.click(row.clone(), cx));
    until(&shell, cx, "the entry unfolds", |cx| {
        cx.update(|window, _| window.try_find(format!("{row}-pin")).is_some())
    });
    settle(&shell, cx);
    assert_eq!(frames_at_rest(&shell, cx), (0, 0), "an entry unfolded");
}

/// #2247: what was done, once read, leaves the window at rest, its lines and its two dates shown.
#[gpui_kit::test]
fn the_window_draws_no_frame_at_rest_on_the_done_tab(cx: &mut TestAppContext) {
    let user = User::with_fake_agent();
    idle_session(&user);
    let (shell, cx) = window(&user, cx);
    until(&shell, cx, "the project is known", |cx| {
        shell.read_with(cx, |s, _| !s.snapshot().projects.is_empty())
    });
    shell.update_in(cx, |s, window, cx| {
        s.open(Selection::Project("app".into()), window, cx)
    });
    until(&shell, cx, "the Done tab shows", |cx| {
        cx.update(|window, _| window.try_find("project-tabs-done").is_some())
    });
    settle(&shell, cx);
    cx.update(|window, cx| window.click("project-tabs-done", cx));
    until(&shell, cx, "it is read", |cx| {
        cx.update(|window, _| window.try_find("done-totals").is_some())
    });
    settle(&shell, cx);
    past_the_pulse(&shell, cx);
    assert_eq!(frames_at_rest(&shell, cx), (0, 0), "the lines");
    cx.update(|window, cx| window.click("done-period-dates", cx));
    settle(&shell, cx);
    assert_eq!(frames_at_rest(&shell, cx), (0, 0), "the dates");
}

/// #1893: a project's routine result not opened, and once it is, leaves the window at rest; the
/// sidebar says nothing of it (#2111).
#[gpui_kit::test]
fn the_window_draws_no_frame_at_rest_with_and_without_a_project_s_unread_routine_result(
    cx: &mut TestAppContext,
) {
    let user = User::with_fake_agent().with_env("FLOTTILLE_TEST_CLOCK", "1");
    user.fake_script(json!({"turns": [
        {"when": "List the tickets waiting for my review", "do": [
            {"mcp": {"tool": "routine_result", "arguments": {"summary": "4 to review"}}}]},
    ]}));
    idle_session(&user);
    user.call(
        "routine.add",
        json!({"name": "Tickets to review", "project": "app",
            "prompt": "List the tickets waiting for my review",
            "schedule": "weekdays 08:30"}),
    )
    .unwrap();
    let run = user
        .call("routine.run", json!({"routine": "Tickets to review"}))
        .unwrap()["run"]["id"]
        .clone();
    eventually("the run ends", || {
        user.call("routine.show", json!({"routine": "Tickets to review"}))
            .unwrap()["runs"][0]["outcome"]
            == "something"
    });
    let (shell, cx) = window(&user, cx);
    let present = |cx: &mut VisualTestContext, id: &str| {
        cx.update(|window, _| window.try_find(id.to_owned()).is_some())
    };
    until(&shell, cx, "the project's row shows", |cx| {
        present(cx, "project-app")
    });
    settle(&shell, cx);
    assert_eq!(frames_at_rest(&shell, cx), (0, 0), "with the result");

    user.call("routine.open", json!({"run": run})).unwrap();
    eventually("the result is opened", || {
        user.call("routine.show", json!({"routine": "Tickets to review"}))
            .unwrap()["routine"]["unread"]
            == 0
    });
    settle(&shell, cx);
    assert_eq!(frames_at_rest(&shell, cx), (0, 0), "once it is opened");
}

#[gpui_kit::test]
fn the_window_draws_no_frame_at_rest_on_the_routines_tab_its_page_and_a_result(
    cx: &mut TestAppContext,
) {
    let user = User::with_fake_agent().with_env("FLOTTILLE_TEST_CLOCK", "1");
    user.fake_script(json!({"turns": [
        {"when": "List the tickets waiting for my review", "do": [
            {"say": "Four tickets wait."},
            {"mcp": {"tool": "routine_result", "arguments": {"summary": "4 to review",
                "items": [
                    {"id": "ABC-1", "title": "Login fails", "text": "Twice this week.",
                     "tags": ["urgent"], "group": "Blocking", "link": "https://tracker.example/1"},
                    {"id": "ABC-2", "title": "Slow start"}]}}}]},
    ]}));
    idle_session(&user);
    user.call(
        "routine.add",
        json!({"name": "Tickets to review", "project": "app",
            "prompt": "List the tickets waiting for my review",
            "schedule": "weekdays 08:30"}),
    )
    .unwrap();
    let run = user
        .call("routine.run", json!({"routine": "Tickets to review"}))
        .unwrap();
    let run = run["run"]["id"].clone();
    eventually("the run ends", || {
        user.call("routine.show", json!({"routine": "Tickets to review"}))
            .unwrap()["runs"][0]["outcome"]
            == "something"
    });
    let (shell, cx) = window(&user, cx);
    until(&shell, cx, "the project is known", |cx| {
        shell.read_with(cx, |s, _| !s.snapshot().projects.is_empty())
    });
    shell.update_in(cx, |s, window, cx| {
        s.open(Selection::Project("app".into()), window, cx)
    });
    until(&shell, cx, "the project's page is shown", |cx| {
        cx.update(|window, _| window.try_find("project-tabs-routines").is_some())
    });
    let present = |cx: &mut VisualTestContext, id: &str| {
        cx.update(|window, _| window.try_find(id.to_owned()).is_some())
    };

    cx.update(|window, cx| window.click("project-tabs-routines", cx));
    until(&shell, cx, "the routine is listed", |cx| {
        present(cx, "routine-Tickets to review-dot")
    });
    settle(&shell, cx);
    assert_eq!(frames_at_rest(&shell, cx), (0, 0), "the list, with its dot");

    cx.update(|window, cx| window.click("routine-Tickets to review", cx));
    until(&shell, cx, "the routine's page shows", |cx| {
        present(cx, &format!("routine-run-{run}"))
    });
    settle(&shell, cx);
    assert_eq!(frames_at_rest(&shell, cx), (0, 0), "the routine's page");

    cx.update(|window, cx| window.click(format!("routine-run-{run}"), cx));
    until(&shell, cx, "the result shows", |cx| {
        present(cx, "result-item-ABC-1")
    });
    settle(&shell, cx);
    assert_eq!(
        frames_at_rest(&shell, cx),
        (0, 0),
        "the result page, with its items"
    );
}

#[gpui_kit::test]
fn the_window_draws_no_frame_at_rest_on_a_prepared_workspace_s_page_with_its_time_to_ready(
    cx: &mut TestAppContext,
) {
    let user = User::with_fake_agent();
    idle_session(&user);
    // A step that takes a little time, so that the workspace has a total to say.
    let script = user.path("tools/slow.sh");
    std::fs::create_dir_all(script.parent().unwrap()).unwrap();
    std::fs::write(&script, "sleep 0.3\n").unwrap();
    let file = user.project_file("app");
    let mut text = std::fs::read_to_string(&file).unwrap();
    text.push_str(&format!("\n[[setup]]\nrun = \"sh {}\"\n", script.display()));
    std::fs::write(file, text).unwrap();
    user.call(
        "workspace.create",
        json!({"project": "app", "name": "login"}),
    )
    .unwrap();
    eventually("the workspace is ready", || {
        user.call("workspace.show", json!({"project": "app", "name": "login"}))
            .unwrap()["state"]
            == "ready"
    });
    let (shell, cx) = window(&user, cx);
    until(&shell, cx, "the project is known", |cx| {
        shell.read_with(cx, |s, _| !s.snapshot().projects.is_empty())
    });
    shell.update_in(cx, |s, window, cx| {
        s.open(Selection::Project("app".into()), window, cx)
    });
    let said = |id: &str, cx: &mut VisualTestContext| {
        let id = id.to_owned();
        cx.update(|window, _| {
            window
                .try_find(id)
                .and_then(|found| found.label().map(str::to_owned))
        })
    };
    until(&shell, cx, "the place says how long it took", |cx| {
        said("place-total-login", cx).is_some()
    });
    settle(&shell, cx);

    assert!(
        said("place-total-login", cx).is_some_and(|total| total.starts_with("ready in ")),
        "{:?}",
        said("place-total-login", cx)
    );
    // It comes in through an entrance (with its separator), and its steps' times are one folded,
    // labelled line away.
    assert!(
        said("place-total-enter-login", cx).is_some()
            || cx.update(|window, _| window.try_find("place-total-enter-login").is_some()),
        "the total enters"
    );
    assert_eq!(
        said("place-times-login", cx).as_deref(),
        Some("How long it took")
    );
    assert_eq!(
        frames_at_rest(&shell, cx),
        (0, 0),
        "(frames drawn, frames asked)"
    );
}

#[gpui_kit::test]
fn the_window_draws_no_frame_at_rest_on_add_a_project_with_its_folder_detected(
    cx: &mut TestAppContext,
) {
    let user = User::with_fake_agent();
    idle_session(&user);
    let folder = user.path("work/other");
    user.git_init(&folder);
    std::fs::write(folder.join("README.md"), "other\n").unwrap();
    user.git(&folder, &["add", "README.md"]);
    user.git(&folder, &["commit", "--quiet", "-m", "start"]);
    let (shell, cx) = window(&user, cx);
    until(&shell, cx, "the project is known", |cx| {
        shell.read_with(cx, |s, _| !s.snapshot().projects.is_empty())
    });
    shell.update_in(cx, |s, window, cx| s.add_project(window, cx));
    let form = shell.read_with(cx, |s, _| s.add_project_form().clone());
    cx.update(|window, cx| form.update(cx, |f, cx| f.set_folder(folder.clone(), window, cx)));
    until(&shell, cx, "the folder is detected", |cx| {
        form.read_with(cx, |f, _| f.detected().is_some())
    });
    settle(&shell, cx);

    assert_eq!(
        frames_at_rest(&shell, cx),
        (0, 0),
        "(frames drawn, frames asked)"
    );
}

#[gpui_kit::test]
fn the_window_draws_no_frame_at_rest_on_a_new_session_with_a_picture_attached(
    cx: &mut TestAppContext,
) {
    let user = User::with_fake_agent();
    // Its agent takes images, so that the composer attaches the picture.
    user.fake_script(json!({"images": true}));
    idle_session(&user);
    let (shell, cx) = window(&user, cx);
    until(&shell, cx, "the project is known", |cx| {
        shell.read_with(cx, |s, _| !s.snapshot().projects.is_empty())
    });
    shell.update_in(cx, |s, window, cx| {
        s.open(Selection::Project("app".into()), window, cx)
    });
    until(&shell, cx, "the project's page is shown", |cx| {
        shell.read_with(cx, |s, cx| s.main().read(cx).project_page().is_some())
    });
    let composer = shell
        .read_with(cx, |s, _| s.composer_of("app").cloned())
        .expect("the page has a composer");
    // The dialog gives the caret to its field: only a window in front is told when it leaves it.
    cx.update(|window, _| window.activate_window());
    cx.run_until_parked();
    shell.update_in(cx, |s, window, cx| s.new_session_in("app", window, cx));
    let mut picture = std::io::Cursor::new(Vec::new());
    image::RgbImage::from_pixel(8, 8, image::Rgb([200, 80, 40]))
        .write_to(&mut picture, image::ImageFormat::Png)
        .unwrap();
    composer.update_in(cx, |composer, _, cx| {
        composer.attach(
            gpui_kit::Image::from_bytes(gpui_kit::ImageFormat::Png, picture.into_inner()),
            cx,
        )
    });
    until(&shell, cx, "the thumbnail is there", |cx| {
        cx.update(|window, _| window.try_find("attachment-0").is_some())
    });
    settle(&shell, cx);
    // The caret blinks in a field that has the focus: the dialog at rest has none.
    cx.update(|window, cx| window.blur(cx));
    settle(&shell, cx);

    assert_eq!(
        frames_at_rest(&shell, cx),
        (0, 0),
        "(frames drawn, frames asked)"
    );
}

#[gpui_kit::test]
fn the_window_draws_no_frame_at_rest_on_a_project_s_rules_and_message_checks(
    cx: &mut TestAppContext,
) {
    let user = User::with_fake_agent();
    idle_session(&user);
    let (shell, cx) = window(&user, cx);
    until(&shell, cx, "the project is known", |cx| {
        shell.read_with(cx, |s, _| !s.snapshot().projects.is_empty())
    });
    shell.update_in(cx, |s, window, cx| {
        s.open(Selection::ProjectSettings("app".into()), window, cx)
    });
    until(&shell, cx, "the project's settings are read", |cx| {
        shell.read_with(cx, |s, cx| {
            s.main()
                .read(cx)
                .project_settings_page()
                .is_some_and(|page| page.read(cx).is_loaded())
        })
    });
    cx.update(|window, cx| window.click("project-settings-tabs-instructions", cx));
    until(&shell, cx, "the message checks are shown", |cx| {
        cx.update(|window, _| window.try_find("message-checks-value-app").is_some())
    });
    settle(&shell, cx);

    assert_eq!(
        frames_at_rest(&shell, cx),
        (0, 0),
        "(frames drawn, frames asked)"
    );
}

#[gpui_kit::test]
fn the_window_draws_no_frame_at_rest_on_a_project_s_commit_checks_and_their_proposals(
    cx: &mut TestAppContext,
) {
    let user = User::with_fake_agent();
    idle_session(&user);
    let husky = user.path("work/app/.husky");
    std::fs::create_dir_all(&husky).unwrap();
    std::fs::write(husky.join("pre-commit"), "lint-staged\nlint && test\n").unwrap();
    let (shell, cx) = window(&user, cx);
    until(&shell, cx, "the project is known", |cx| {
        shell.read_with(cx, |s, _| !s.snapshot().projects.is_empty())
    });
    shell.update_in(cx, |s, window, cx| {
        s.open(Selection::ProjectSettings("app".into()), window, cx)
    });
    until(&shell, cx, "the project's settings are read", |cx| {
        shell.read_with(cx, |s, cx| {
            s.main()
                .read(cx)
                .project_settings_page()
                .is_some_and(|page| page.read(cx).is_loaded())
        })
    });
    cx.update(|window, cx| window.click("project-settings-tabs-instructions", cx));
    until(&shell, cx, "the proposals are shown", |cx| {
        cx.update(|window, _| window.try_find("commit-checks-proposed-app-.").is_some())
    });
    settle(&shell, cx);

    assert_eq!(
        frames_at_rest(&shell, cx),
        (0, 0),
        "(frames drawn, frames asked)"
    );
}

#[gpui_kit::test]
fn the_window_draws_no_frame_at_rest_on_settings_with_a_hidden_project(cx: &mut TestAppContext) {
    let user = User::with_fake_agent();
    idle_session(&user);
    user.call("project.hide", json!({"name": "app"})).unwrap();
    let (shell, cx) = window(&user, cx);
    until(&shell, cx, "the project is known", |cx| {
        shell.read_with(cx, |s, _| !s.snapshot().projects.is_empty())
    });
    cx.update(|window, cx| window.click("settings", cx));
    until(&shell, cx, "the settings page is shown", |cx| {
        shell.read_with(cx, |s, cx| s.main().read(cx).settings_page().is_some())
    });
    settle(&shell, cx);
    cx.update(|window, cx| window.click("settings-tabs-general", cx));
    until(&shell, cx, "the hidden project is listed", |cx| {
        cx.update(|window, _| window.try_find("hidden-project-row-app").is_some())
    });
    settle(&shell, cx);

    assert_eq!(
        frames_at_rest(&shell, cx),
        (0, 0),
        "(frames drawn, frames asked)"
    );
}

#[gpui_kit::test]
fn the_window_draws_no_frame_at_rest_on_the_settings_of_the_crew_and_what_rings(
    cx: &mut TestAppContext,
) {
    let user = User::with_fake_agent();
    idle_session(&user);
    cx.update(|cx| cx.set_global(flottille_window::settings::frame::SettingsAsPage(true)));
    let (shell, cx) = window(&user, cx);
    let shown = |cx: &mut VisualTestContext, id: &str| {
        let id = id.to_owned();
        cx.update(|window, _| window.try_find(id).is_some())
    };
    until(&shell, cx, "the settings may be opened", |cx| {
        shown(cx, "settings")
    });
    cx.update(|window, cx| window.click("settings", cx));
    until(&shell, cx, "the subjects are listed", |cx| {
        shown(cx, "settings-subject-approvals")
    });
    settle(&shell, cx);
    for (subject, drawn) in [
        ("general", "about-edit"),
        ("notifications", "notify-report-heard"),
        ("bots", "bot-starts-model"),
        ("sessions", "sessions-days"),
        ("reviews", "review-switch"),
        ("approvals", "judge-switch"),
    ] {
        let line = format!("settings-subject-{subject}");
        cx.update(|window, cx| window.click(line, cx));
        until(&shell, cx, subject, |cx| shown(cx, drawn));
        settle(&shell, cx);
        assert_eq!(frames_at_rest(&shell, cx), (0, 0), "{subject}");
    }
}

#[gpui_kit::test]
fn the_window_draws_no_frame_at_rest_on_the_settings_of_a_project(cx: &mut TestAppContext) {
    let user = User::with_fake_agent();
    idle_session(&user);
    cx.update(|cx| cx.set_global(flottille_window::settings::frame::SettingsAsPage(true)));
    let (shell, cx) = window(&user, cx);
    let shown = |cx: &mut VisualTestContext, id: &str| {
        let id = id.to_owned();
        cx.update(|window, _| window.try_find(id).is_some())
    };
    until(&shell, cx, "the settings may be opened", |cx| {
        shown(cx, "settings")
    });
    shell.update_in(cx, |shell, window, cx| {
        let project = flottille_window::shell::Selection::ProjectSettings("app".into());
        shell.open(project, window, cx)
    });
    until(&shell, cx, "the subjects are listed", |cx| {
        shown(cx, "project-settings-subject-memory")
    });
    settle(&shell, cx);
    for (subject, drawn) in [
        ("overview", "notify-project-report-ring"),
        ("repositories", "repository-base-choice-."),
        ("tickets", "tracker-choice"),
        ("works", "project-model"),
        ("told", "rules-edit-app"),
        ("workspaces", "add-teardown"),
        ("runs", "add-task"),
        ("ends", "project-reviewers-edit"),
        ("vault", "project-vault-add"),
        ("memory", "project-memory-on"),
    ] {
        let line = format!("project-settings-subject-{subject}");
        cx.update(|window, cx| window.click(line, cx));
        until(&shell, cx, subject, |cx| shown(cx, drawn));
        settle(&shell, cx);
        assert_eq!(frames_at_rest(&shell, cx), (0, 0), "{subject}");
    }
}

#[gpui_kit::test]
fn the_window_draws_no_frame_at_rest_on_the_usage_of_a_year(cx: &mut TestAppContext) {
    let user = User::with_fake_agent();
    idle_session(&user);
    let path = user.path("state/flottille/flottille.db");
    let mut store = rusqlite::Connection::open(path).unwrap();
    store.busy_timeout(Duration::from_secs(10)).unwrap();
    let now = jiff::Timestamp::now().as_millisecond();
    let writing = store.transaction().unwrap();
    for n in 0..2_000 {
        let at = now - n * 365 * 24 * 3_600_000 / 2_000;
        writing
            .prepare_cached(
                "INSERT INTO turn_usage (agent, session, project, provider, role, started_at, \
                 ended_at, stop_reason, input) \
                 VALUES ('s1', 's1', 'app', 'claude', 'lead', ?1, ?1, 'end_turn', 900)",
            )
            .unwrap()
            .execute([at])
            .unwrap();
    }
    writing.commit().unwrap();
    cx.update(|cx| cx.set_global(flottille_window::settings::frame::SettingsAsPage(true)));
    let (shell, cx) = window(&user, cx);
    let shown = |cx: &mut VisualTestContext, id: &'static str| {
        cx.update(|window, _| window.try_find(id).is_some())
    };
    until(&shell, cx, "the settings may be opened", |cx| {
        shown(cx, "settings")
    });
    cx.update(|window, cx| window.click("settings", cx));
    until(&shell, cx, "the subjects are listed", |cx| {
        shown(cx, "settings-subject-usage")
    });
    settle(&shell, cx);
    cx.update(|window, cx| window.click("settings-subject-usage", cx));
    until(&shell, cx, "the usage is read", |cx| {
        shown(cx, "used-total")
    });
    // By the hour over ninety days, the most the chart ever holds.
    settle(&shell, cx);
    cx.update(|window, cx| window.click("used-period-90", cx));
    settle(&shell, cx);
    cx.update(|window, cx| window.click("used-grain-hour", cx));
    settle(&shell, cx);

    assert_eq!(
        frames_at_rest(&shell, cx),
        (0, 0),
        "(frames drawn, frames asked)"
    );
}

/// A project's page as its work, a piece of it open in the panel over it (#2711).
#[gpui_kit::test]
fn the_window_draws_no_frame_at_rest_on_a_project_s_work_with_a_piece_open(
    cx: &mut TestAppContext,
) {
    use flottille_window::project::{piece, work};
    use flottille_window::shell::Selection;
    let user = User::with_fake_agent();
    let session = idle_session(&user);
    cx.update(|cx| cx.set_global(work::ProjectAsPage(true)));
    let (shell, cx) = window(&user, cx);
    let shown = |cx: &mut VisualTestContext, id: gpui_kit::ElementId| {
        cx.update(|window, _| window.try_find(id).is_some())
    };
    until(&shell, cx, "the project is listed", |cx| {
        shell.read_with(cx, |shell, _| !shell.snapshot().projects.is_empty())
    });
    let project = shell.read_with(cx, |shell, _| shell.snapshot().projects[0].name.clone());
    shell.update_in(cx, |shell, window, cx| {
        shell.open(Selection::Project(project), window, cx)
    });
    let line = work::piece_id(&format!("session {session}"));
    until(&shell, cx, "the piece of its session", |cx| {
        shown(cx, line.clone())
    });
    settle(&shell, cx);
    cx.update(|window, cx| window.click(line.clone(), cx));
    until(&shell, cx, "the piece over the page", |cx| {
        shown(cx, piece::CLOSE.into())
    });
    settle(&shell, cx);

    assert_eq!(
        frames_at_rest(&shell, cx),
        (0, 0),
        "(frames drawn, frames asked)"
    );
}

#[gpui_kit::test]
fn the_window_draws_no_frame_at_rest_on_settings_with_an_account_s_limits(cx: &mut TestAppContext) {
    let user = User::with_fake_codex();
    user.write_providers("[claude]\nenabled = false\n[codex]\nenabled = true\n");
    user.codex_script(json!({"limits": {"limitId": "codex",
        "primary": {"usedPercent": 67, "windowDurationMins": 300, "resetsAt": null}}}));
    idle_session(&user);
    let (shell, cx) = window(&user, cx);
    cx.update(|window, cx| window.click("settings", cx));
    until(&shell, cx, "the limits are shown", |cx| {
        cx.update(|window, _| window.try_find("account-limit-codex-Default-0").is_some())
    });
    settle(&shell, cx);

    assert_eq!(
        frames_at_rest(&shell, cx),
        (0, 0),
        "(frames drawn, frames asked)"
    );
}

#[gpui_kit::test]
fn the_window_draws_no_frame_at_rest_on_settings_with_a_hidden_bot(cx: &mut TestAppContext) {
    let user = User::with_fake_agent();
    idle_session(&user);
    let made = user
        .call(
            "bot.create",
            json!({"name": "Ada", "look": {"colour": "#4f8cf7"}}),
        )
        .unwrap();
    let id = made["bot"]["id"].as_str().unwrap().to_owned();
    user.call("bot.hide", json!({"bot": id})).unwrap();
    let (shell, cx) = window(&user, cx);
    until(&shell, cx, "the bot is known", |cx| {
        shell.read_with(cx, |s, _| !s.snapshot().bots.is_empty())
    });
    cx.update(|window, cx| window.click("settings", cx));
    until(&shell, cx, "the settings page is shown", |cx| {
        shell.read_with(cx, |s, cx| s.main().read(cx).settings_page().is_some())
    });
    settle(&shell, cx);
    cx.update(|window, cx| window.click("settings-tabs-general", cx));
    let row = format!("hidden-bot-row-{id}");
    until(&shell, cx, "the hidden bot is listed", |cx| {
        cx.update(|window, _| window.try_find(row.clone()).is_some())
    });
    settle(&shell, cx);

    assert_eq!(
        frames_at_rest(&shell, cx),
        (0, 0),
        "(frames drawn, frames asked)"
    );
}

#[gpui_kit::test]
fn the_window_draws_no_frame_at_rest_on_the_findings_with_their_kinds(cx: &mut TestAppContext) {
    let user = User::with_fake_agent();
    assert!(user.run(&["developer", "on"]).status.success());
    idle_session(&user);
    let (url, authorization) = server_of(&user, 0);
    let mcp = Mcp::initialize(&url, &authorization);
    for kind in ["bug", "friction", "idea"] {
        let answer = mcp.call(
            "services",
            json!({"action": "report", "kind": kind, "title": format!("A {kind} of Flottille"),
                "task": "Reading the tickets.", "called": "tickets show",
                "expected": "one call", "happened": "five calls"}),
        );
        assert!(!answer.error, "{}", answer.text);
    }
    let (shell, cx) = window(&user, cx);
    until(&shell, cx, "the project is known", |cx| {
        shell.read_with(cx, |s, _| !s.snapshot().projects.is_empty())
    });
    cx.update(|window, cx| window.click("settings", cx));
    until(&shell, cx, "the settings page is shown", |cx| {
        shell.read_with(cx, |s, cx| s.main().read(cx).settings_page().is_some())
    });
    settle(&shell, cx);
    cx.update(|window, cx| window.click("settings-tabs-general", cx));
    until(&shell, cx, "the findings are listed", |cx| {
        cx.update(|window, _| window.try_find("finding-3-tag-0").is_some())
    });
    settle(&shell, cx);

    assert_eq!(
        frames_at_rest(&shell, cx),
        (0, 0),
        "(frames drawn, frames asked)"
    );
}

#[gpui_kit::test]
fn the_window_draws_no_frame_at_rest_on_settings_with_claude_accounts(cx: &mut TestAppContext) {
    let user = User::with_fake_agent();
    idle_session(&user);
    // Two accounts: one signed in, one whose sign-in command shows, and the choice between them.
    for (name, signed_in) in [("Work", true), ("Client", false)] {
        let folder = user.path(&format!("claude-{name}"));
        std::fs::create_dir_all(&folder).unwrap();
        if signed_in {
            std::fs::write(folder.join(".credentials.json"), "{}").unwrap();
        }
        user.call(
            "provider.add_account",
            json!({"provider": "claude", "name": name, "folder": folder}),
        )
        .unwrap();
    }
    let (shell, cx) = window(&user, cx);
    until(&shell, cx, "the project is known", |cx| {
        shell.read_with(cx, |s, _| !s.snapshot().projects.is_empty())
    });
    cx.update(|window, cx| window.click("settings", cx));
    until(&shell, cx, "the accounts are listed", |cx| {
        cx.update(|window, _| {
            window.try_find("account-claude-Client").is_some()
                && window.try_find("account-sign-in-claude-Client").is_some()
                && window.try_find("account-default-claude-Work").is_some()
        })
    });
    settle(&shell, cx);

    assert_eq!(
        frames_at_rest(&shell, cx),
        (0, 0),
        "(frames drawn, frames asked)"
    );
}

#[gpui_kit::test]
fn the_window_draws_no_frame_at_rest_on_settings_usage(cx: &mut TestAppContext) {
    // The session's turn is a row of the usage: the tab has a day, a model and a tuning to show.
    let user = User::with_fake_agent();
    idle_session(&user);
    let (shell, cx) = window(&user, cx);
    until(&shell, cx, "the project is known", |cx| {
        shell.read_with(cx, |s, _| !s.snapshot().projects.is_empty())
    });
    cx.update(|window, cx| window.click("settings", cx));
    until(&shell, cx, "the settings page is shown", |cx| {
        shell.read_with(cx, |s, cx| s.main().read(cx).settings_page().is_some())
    });
    settle(&shell, cx);
    cx.update(|window, cx| window.click("settings-tabs-usage", cx));
    until(&shell, cx, "the usage is read", |cx| {
        cx.update(|window, _| {
            window.try_find("usage-summary-cost-value").is_some()
                // The turn records what was on (#998): filters and outline, on by default.
                && window.try_find("usage-tuning-filters,outline").is_some()
        })
    });
    settle(&shell, cx);

    assert_eq!(
        frames_at_rest(&shell, cx),
        (0, 0),
        "(frames drawn, frames asked)"
    );
}

#[gpui_kit::test]
fn the_window_draws_no_frame_at_rest_on_a_week_s_refusal_reasons(cx: &mut TestAppContext) {
    let user = User::with_fake_agent();
    let session = idle_session(&user);
    // A call of the session refused a minute ago, as the daemon and the agent record it.
    let store = rusqlite::Connection::open(user.path("state/flottille/flottille.db")).unwrap();
    store.busy_timeout(Duration::from_secs(10)).unwrap();
    let at = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_millis() as u64
        - 60_000;
    for (name, data) in [
        (
            "agent.tool_served",
            json!({"agent": session, "tool": "run", "call_key": "k1", "outcome": "refused"}),
        ),
        (
            "agent.tool_call",
            json!({"agent": session, "id": "k1", "update": true, "status": "failed",
                "content": [{"type": "content", "content": {"type": "text",
                    "text": "refused: shell syntax is not allowed: `|`."}}]}),
        ),
    ] {
        store
            .execute(
                "INSERT INTO events (at, name, data) VALUES (?1, ?2, ?3)",
                rusqlite::params![at, name, data.to_string()],
            )
            .unwrap();
        store
            .execute(
                "INSERT INTO agent_events (seq, agent, name) VALUES (last_insert_rowid(), ?1, ?2)",
                rusqlite::params![session, name],
            )
            .unwrap();
    }
    let week = user.call("usage.stats", json!({})).unwrap()["calls"][0]["week"]
        .as_str()
        .unwrap()
        .to_owned();
    let (shell, cx) = window(&user, cx);
    // Tall enough for the calls, below the trend, where the tokens go, the costliest tasks and
    // the split by account (#1772), to be on screen.
    cx.simulate_resize(size(px(1280.), px(5200.)));
    until(&shell, cx, "the project is known", |cx| {
        shell.read_with(cx, |s, _| !s.snapshot().projects.is_empty())
    });
    cx.update(|window, cx| window.click("settings", cx));
    until(&shell, cx, "the settings page is shown", |cx| {
        shell.read_with(cx, |s, cx| s.main().read(cx).settings_page().is_some())
    });
    settle(&shell, cx);
    cx.update(|window, cx| window.click("settings-tabs-usage", cx));
    let fold = format!("usage-calls-{week}-reasons");
    until(&shell, cx, "the week's reasons are listed", |cx| {
        cx.update(|window, _| window.try_find(fold.clone()).is_some())
    });
    settle(&shell, cx);
    cx.update(|window, cx| window.click(fold.clone(), cx));
    settle(&shell, cx);

    assert_eq!(
        frames_at_rest(&shell, cx),
        (0, 0),
        "(frames drawn, frames asked)"
    );
}

#[gpui_kit::test]
fn the_window_draws_no_frame_at_rest_on_a_task_s_copy_dialog(cx: &mut TestAppContext) {
    let user = User::with_fake_agent();
    idle_session(&user);
    user.call(
        "task.add",
        json!({"project": "app", "name": "check", "line": "cargo test"}),
    )
    .unwrap();
    let (shell, cx) = window(&user, cx);
    until(&shell, cx, "the project is known", |cx| {
        shell.read_with(cx, |s, _| !s.snapshot().projects.is_empty())
    });
    shell.update_in(cx, |s, window, cx| {
        s.open(Selection::ProjectSettings("app".into()), window, cx)
    });
    until(&shell, cx, "the project's settings are read", |cx| {
        shell.read_with(cx, |s, cx| {
            s.main()
                .read(cx)
                .project_settings_page()
                .is_some_and(|page| page.read(cx).is_loaded())
        })
    });
    cx.update(|window, cx| window.click("project-settings-tabs-tasks", cx));
    until(&shell, cx, "the task is listed", |cx| {
        cx.update(|window, _| window.try_find("task-more-check").is_some())
    });
    settle(&shell, cx);
    cx.update(|window, cx| window.click("task-more-check", cx));
    settle(&shell, cx);
    cx.update(|window, cx| window.click("copy-task-check", cx));
    until(
        &shell,
        cx,
        "the dialog says there is no other project",
        |cx| cx.update(|window, _| window.try_find("task-copy-none-line").is_some()),
    );
    settle(&shell, cx);

    assert_eq!(
        frames_at_rest(&shell, cx),
        (0, 0),
        "(frames drawn, frames asked)"
    );
}

#[gpui_kit::test]
fn the_window_draws_no_frame_at_rest_on_a_project_s_branch_format(cx: &mut TestAppContext) {
    let user = User::with_fake_agent();
    idle_session(&user);
    let (shell, cx) = window(&user, cx);
    until(&shell, cx, "the project is known", |cx| {
        shell.read_with(cx, |s, _| !s.snapshot().projects.is_empty())
    });
    shell.update_in(cx, |s, window, cx| {
        s.open(Selection::ProjectSettings("app".into()), window, cx)
    });
    until(&shell, cx, "the project's settings are read", |cx| {
        shell.read_with(cx, |s, cx| {
            s.main()
                .read(cx)
                .project_settings_page()
                .is_some_and(|page| page.read(cx).is_loaded())
        })
    });
    cx.update(|window, cx| window.click("project-settings-tabs-workspaces", cx));
    until(&shell, cx, "the branch format is shown", |cx| {
        cx.update(|window, _| window.try_find("branch-format-value-app").is_some())
    });
    settle(&shell, cx);

    assert_eq!(
        frames_at_rest(&shell, cx),
        (0, 0),
        "(frames drawn, frames asked)"
    );
}

#[gpui_kit::test]
fn the_window_draws_no_frame_at_rest_on_a_project_s_repositories_and_tracker(
    cx: &mut TestAppContext,
) {
    let user = User::with_fake_agent();
    idle_session(&user);
    let (shell, cx) = window(&user, cx);
    until(&shell, cx, "the project is known", |cx| {
        shell.read_with(cx, |s, _| !s.snapshot().projects.is_empty())
    });
    shell.update_in(cx, |s, window, cx| {
        s.open(Selection::ProjectSettings("app".into()), window, cx)
    });
    until(&shell, cx, "the project's settings are read", |cx| {
        shell.read_with(cx, |s, cx| {
            s.main()
                .read(cx)
                .project_settings_page()
                .is_some_and(|page| page.read(cx).is_loaded())
        })
    });
    until(&shell, cx, "the tracker is shown", |cx| {
        cx.update(|window, _| window.try_find("tracker-row").is_some())
    });
    settle(&shell, cx);

    assert_eq!(
        frames_at_rest(&shell, cx),
        (0, 0),
        "(frames drawn, frames asked)"
    );
}

#[gpui_kit::test]
fn the_window_draws_no_frame_at_rest_once_the_repositories_were_read_again_on_focus(
    cx: &mut TestAppContext,
) {
    let user = User::with_fake_agent();
    idle_session(&user);
    let (shell, cx) = window(&user, cx);
    until(&shell, cx, "the project is known", |cx| {
        shell.read_with(cx, |s, _| !s.snapshot().projects.is_empty())
    });
    shell.update_in(cx, |s, window, cx| {
        s.open(Selection::ProjectSettings("app".into()), window, cx)
    });
    let page = |cx: &mut VisualTestContext| {
        shell.read_with(cx, |s, cx| {
            s.main().read(cx).project_settings_page().cloned()
        })
    };
    until(&shell, cx, "the tracker is shown", |cx| {
        cx.update(|window, _| window.try_find("tracker-row").is_some())
    });
    settle(&shell, cx);
    let checks = page(cx)
        .unwrap()
        .read_with(cx, |page, _| page.programs().clone());
    let before = checks.read_with(cx, |checks, _| checks.last_request());

    // The window goes away and comes back: both reads are made, and nothing keeps moving.
    cx.deactivate_window();
    cx.update(|window, _| window.activate_window());
    until(&shell, cx, "the programs are read again", |cx| {
        checks.read_with(cx, |checks, _| {
            checks.last_request() > before && !checks.is_checking()
        })
    });
    settle(&shell, cx);

    assert_eq!(
        frames_at_rest(&shell, cx),
        (0, 0),
        "(frames drawn, frames asked)"
    );
}

#[gpui_kit::test]
fn the_window_draws_no_frame_at_rest_on_a_project_s_features(cx: &mut TestAppContext) {
    let user = User::with_fake_agent();
    idle_session(&user);
    let (shell, cx) = window(&user, cx);
    until(&shell, cx, "the project is known", |cx| {
        shell.read_with(cx, |s, _| !s.snapshot().projects.is_empty())
    });
    shell.update_in(cx, |s, window, cx| {
        s.open(Selection::ProjectSettings("app".into()), window, cx)
    });
    until(&shell, cx, "the project's settings are read", |cx| {
        shell.read_with(cx, |s, cx| {
            s.main()
                .read(cx)
                .project_settings_page()
                .is_some_and(|page| page.read(cx).is_loaded())
        })
    });
    cx.update(|window, cx| window.click("project-settings-tabs-features", cx));
    until(&shell, cx, "the features are listed", |cx| {
        cx.update(|window, _| window.try_find("project-features-list").is_some())
    });
    settle(&shell, cx);

    assert_eq!(
        frames_at_rest(&shell, cx),
        (0, 0),
        "(frames drawn, frames asked)"
    );
}

#[gpui_kit::test]
fn the_window_draws_no_frame_at_rest_on_a_project_feature_s_page_with_a_value_set_here(
    cx: &mut TestAppContext,
) {
    let user = User::with_fake_agent();
    idle_session(&user);
    user.call(
        "extension.set",
        json!({"name": "review", "project": "app",
            "settings": {"agents_start": false, "auto_on_pull_request": true}}),
    )
    .unwrap();
    user.call("extension.set", json!({"name": "review", "enabled": true}))
        .unwrap();
    let (shell, cx) = window(&user, cx);
    until(&shell, cx, "the project is known", |cx| {
        shell.read_with(cx, |s, _| !s.snapshot().projects.is_empty())
    });
    shell.update_in(cx, |s, window, cx| {
        s.open(Selection::ProjectSettings("app".into()), window, cx)
    });
    until(&shell, cx, "the project's settings are read", |cx| {
        shell.read_with(cx, |s, cx| {
            s.main()
                .read(cx)
                .project_settings_page()
                .is_some_and(|page| page.read(cx).is_loaded())
        })
    });
    cx.update(|window, cx| window.click("project-settings-tabs-features", cx));
    until(&shell, cx, "Review is listed", |cx| {
        cx.update(|window, _| window.try_find("project-features-review").is_some())
    });
    cx.update(|window, cx| window.click("project-features-review", cx));
    until(&shell, cx, "the values say they are set here", |cx| {
        cx.update(|window, _| {
            ["agents_start", "auto_on_pull_request"].iter().all(|key| {
                window
                    .try_find(format!("project-review-door-{key}-set"))
                    .is_some()
            })
        })
    });
    settle(&shell, cx);

    assert_eq!(
        frames_at_rest(&shell, cx),
        (0, 0),
        "(frames drawn, frames asked)"
    );
}

#[gpui_kit::test]
fn the_window_draws_no_frame_at_rest_with_something_that_waits_counted(cx: &mut TestAppContext) {
    let user = User::with_fake_agent();
    // The agent asks a question and ends its turn: one notification that needs the user.
    user.fake_script(json!({"turns": [{"when": "hello", "do": [
        {"mcp": {"tool": "ask_user", "arguments": {"question": "Which database?"}}},
        {"say": "Waiting."}]}]}));
    idle_session(&user);
    let (shell, cx) = window(&user, cx);
    // Its list closed, the button of its sessions has the count.
    cx.simulate_resize(gpui_kit::size(px(700.), px(900.)));
    until(&shell, cx, "the question is counted", |cx| {
        shell.read_with(cx, |s, cx| s.top().read(cx).waiting()) == 1
    });
    settle(&shell, cx);
    past_the_pulse(&shell, cx);
    assert_eq!(
        frames_at_rest(&shell, cx),
        (0, 0),
        "(frames drawn, frames asked)"
    );
}

#[gpui_kit::test]
fn the_window_draws_no_frame_at_rest_with_the_list_closed_and_a_panel_beside_it(
    cx: &mut TestAppContext,
) {
    let user = User::with_fake_agent();
    let id = idle_session(&user);
    let (shell, cx) = window(&user, cx);
    until(&shell, cx, "the session is known", |cx| {
        shell.read_with(cx, |s, _| s.session(&id).is_some())
    });
    settle(&shell, cx);
    cx.simulate_keystrokes("ctrl-b");
    settle(&shell, cx);
    let still = "(frames drawn, frames asked)";
    assert_eq!(frames_at_rest(&shell, cx), (0, 0), "{still}, closed");

    cx.update(|window, cx| window.click(Part::Sessions.button_id(), cx));
    settle(&shell, cx);
    assert!(cx.update(|window, _| window.try_find(session_id(&id)).is_some()));
    assert_eq!(
        frames_at_rest(&shell, cx),
        (0, 0),
        "{still}, its sessions open"
    );
    cx.simulate_keystrokes("escape");
    settle(&shell, cx);
    assert_eq!(frames_at_rest(&shell, cx), (0, 0), "{still}, closed again");
}

#[gpui_kit::test]
fn the_window_draws_no_frame_at_rest_on_a_project_s_notifications_tab(cx: &mut TestAppContext) {
    let user = User::with_fake_agent();
    idle_session(&user);
    let (shell, cx) = window(&user, cx);
    until(&shell, cx, "the project is known", |cx| {
        shell.read_with(cx, |s, _| !s.snapshot().projects.is_empty())
    });
    shell.update_in(cx, |s, window, cx| {
        s.open(Selection::ProjectSettings("app".into()), window, cx)
    });
    until(&shell, cx, "the project's settings are read", |cx| {
        shell.read_with(cx, |s, cx| {
            s.main()
                .read(cx)
                .project_settings_page()
                .is_some_and(|page| page.read(cx).is_loaded())
        })
    });
    cx.update(|window, cx| window.click("project-settings-tabs-notifications", cx));
    until(&shell, cx, "the project's levels are shown", |cx| {
        cx.update(|window, _| window.try_find("notify-project-report").is_some())
    });
    settle(&shell, cx);

    assert_eq!(
        frames_at_rest(&shell, cx),
        (0, 0),
        "(frames drawn, frames asked)"
    );
}

#[gpui_kit::test]
fn the_window_draws_no_frame_at_rest_on_do_not_disturb_on_and_off(cx: &mut TestAppContext) {
    let user = User::with_fake_agent();
    idle_session(&user);
    let (shell, cx) = window(&user, cx);
    let dnd = |shell: &Entity<Shell>, cx: &mut VisualTestContext| {
        shell.read_with(cx, |s, cx| {
            let page = s.main().read(cx).settings_page()?.read(cx);
            page.notifications().read(cx).shown().map(|s| s.dnd_on)
        })
    };
    shell.update_in(cx, |s, window, cx| s.open(Selection::Settings, window, cx));
    settle(&shell, cx);
    cx.update(|window, cx| window.click("settings-tabs-notifications", cx));
    until(&shell, cx, "the tab shows Do not disturb", |cx| {
        dnd(&shell, cx).is_some()
            && cx.update(|window, _| window.try_find("notify-dnd-switch").is_some())
    });
    settle(&shell, cx);
    past_the_pulse(&shell, cx);
    assert_eq!(frames_at_rest(&shell, cx), (0, 0), "off");

    cx.update(|window, cx| window.click("notify-dnd-switch", cx));
    until(&shell, cx, "the tab says it is on", |cx| {
        dnd(&shell, cx) == Some(true)
    });
    settle(&shell, cx);
    assert_eq!(frames_at_rest(&shell, cx), (0, 0), "on");

    cx.update(|window, cx| window.click("notify-dnd-switch", cx));
    until(&shell, cx, "the tab says it is off", |cx| {
        dnd(&shell, cx) == Some(false)
    });
    settle(&shell, cx);
    assert_eq!(frames_at_rest(&shell, cx), (0, 0), "off again");
}

#[gpui_kit::test]
fn the_window_draws_no_frame_at_rest_on_settings(cx: &mut TestAppContext) {
    let user = User::with_fake_agent();
    idle_session(&user);
    let (shell, cx) = window(&user, cx);
    until(&shell, cx, "the project is known", |cx| {
        shell.read_with(cx, |s, _| !s.snapshot().projects.is_empty())
    });
    cx.update(|window, cx| window.click("settings", cx));
    until(&shell, cx, "the settings page is shown", |cx| {
        shell.read_with(cx, |s, cx| s.main().read(cx).settings_page().is_some())
    });
    settle(&shell, cx);

    assert_eq!(
        frames_at_rest(&shell, cx),
        (0, 0),
        "(frames drawn, frames asked)"
    );
}

#[gpui_kit::test]
fn the_window_draws_no_frame_at_rest_on_each_tab_of_settings_and_a_feature_s_page(
    cx: &mut TestAppContext,
) {
    let user = User::with_fake_agent();
    idle_session(&user);
    user.call("provider.set_judge", json!({"provider": "claude"}))
        .unwrap();
    user.call("extension.set", json!({"name": "review", "enabled": true}))
        .unwrap();
    let (shell, cx) = window(&user, cx);
    until(&shell, cx, "the project is known", |cx| {
        shell.read_with(cx, |s, _| !s.snapshot().projects.is_empty())
    });
    cx.update(|window, cx| window.click("settings", cx));
    until(&shell, cx, "the providers are shown", |cx| {
        cx.update(|window, _| window.try_find("providers-title").is_some())
    });
    settle(&shell, cx);
    assert_eq!(frames_at_rest(&shell, cx), (0, 0), "agents");

    // The other tabs, each shown by one of its parts.
    for (tab, shown) in [
        ("approvals", "judge-model"),
        ("features", "features-review"),
        // The memory of the work (#1906): its sections and its types.
        ("memory", "memory-types-title"),
        ("vault", "vault-title"),
        // Remote has a tab of its own: off, its notice and its button are all it shows.
        ("machines", "remote-notice"),
        ("general", "about-title"),
        ("general", "appearance-title"),
        // What rings and when (#1003): the kinds, the sound and the quiet hours.
        ("notifications", "notifications-kinds-title"),
        ("notifications", "notifications-quiet-title"),
    ] {
        cx.update(|window, cx| window.click(format!("settings-tabs-{tab}"), cx));
        until(&shell, cx, "the tab is shown", |cx| {
            cx.update(|window, _| window.try_find(shown).is_some())
        });
        settle(&shell, cx);
        assert_eq!(frames_at_rest(&shell, cx), (0, 0), "{tab}");
    }

    // A feature's page, drawn from its declaration, and the compaction's.
    cx.update(|window, cx| window.click("settings-tabs-features", cx));
    settle(&shell, cx);
    for (row, shown) in [
        ("review", "review-checks"),
        ("compaction", "compaction-switch"),
        ("web", "web-key-field-label"),
    ] {
        cx.update(|window, cx| window.click(format!("features-{row}"), cx));
        until(&shell, cx, "the page is shown", |cx| {
            cx.update(|window, _| window.try_find(shown).is_some())
        });
        settle(&shell, cx);
        assert_eq!(frames_at_rest(&shell, cx), (0, 0), "{row}");
        cx.update(|window, cx| window.click("features-back", cx));
        settle(&shell, cx);
    }
}

#[gpui_kit::test]
fn the_window_draws_no_frame_at_rest_on_review_s_page_with_a_check_s_instructions_open(
    cx: &mut TestAppContext,
) {
    let user = User::with_fake_agent();
    idle_session(&user);
    user.call("extension.set", json!({"name": "review", "enabled": true}))
        .unwrap();
    user.call(
        "review.set",
        json!({"part": "bugs", "text": "Look at the retries first."}),
    )
    .unwrap();
    let (shell, cx) = window(&user, cx);
    cx.simulate_resize(size(px(1280.), px(3200.)));
    cx.update(|window, cx| window.click("settings", cx));
    until(&shell, cx, "the settings page is shown", |cx| {
        cx.update(|window, _| window.try_find("settings-tabs-features").is_some())
    });
    cx.update(|window, cx| window.click("settings-tabs-features", cx));
    until(&shell, cx, "Review is a row", |cx| {
        cx.update(|window, _| window.try_find("features-review").is_some())
    });
    settle(&shell, cx);
    cx.update(|window, cx| window.click("features-review", cx));
    until(&shell, cx, "the check's instructions are read", |cx| {
        cx.update(|window, _| {
            window
                .try_find("review-check-bugs-instructions-summary")
                .and_then(|found| found.label().map(str::to_owned))
                .is_some_and(|said| said.starts_with("Look at"))
        })
    });
    settle(&shell, cx);
    assert_eq!(frames_at_rest(&shell, cx), (0, 0), "folded");

    cx.update(|window, cx| window.click("review-check-bugs-instructions", cx));
    settle(&shell, cx);
    assert_eq!(frames_at_rest(&shell, cx), (0, 0), "unfolded");
}

#[gpui_kit::test]
fn the_window_draws_no_frame_at_rest_on_the_vault(cx: &mut TestAppContext) {
    let user = User::new();
    user.call(
        "vault.set",
        json!({"name": "jira", "secret": "at-rest-s3cret", "description": "Logs time"}),
    )
    .unwrap();
    // #1762: an entry under a group of the user's, in its fold.
    user.call(
        "vault.set",
        json!({"name": "acme-dev-sso", "secret": "at-rest-s3cret", "group": "Dev SSO"}),
    )
    .unwrap();
    let (shell, cx) = window(&user, cx);
    cx.update(|window, cx| window.click("settings", cx));
    until(&shell, cx, "the settings page is shown", |cx| {
        shell.read_with(cx, |s, cx| s.main().read(cx).settings_page().is_some())
    });
    settle(&shell, cx);
    cx.update(|window, cx| window.click("settings-tabs-vault", cx));
    until(&shell, cx, "the entry is listed", |cx| {
        cx.update(|window, _| window.try_find("vault-jira").is_some())
    });
    settle(&shell, cx);

    assert_eq!(
        frames_at_rest(&shell, cx),
        (0, 0),
        "(frames drawn, frames asked)"
    );
}

/// #1936: an entry's dialog open, its use a row and its two URLs each with its Remove.
#[gpui_kit::test]
fn the_window_draws_no_frame_at_rest_on_a_vault_entry_s_dialog(cx: &mut TestAppContext) {
    let user = User::new();
    user.call(
        "vault.set",
        json!({"name": "sso", "secret": "at-rest-s3cret", "for": "connection:notes",
            "url": ["https://sso.example.com/dev/", "https://sso.example.com/staging/"]}),
    )
    .unwrap();
    let (shell, cx) = window(&user, cx);
    cx.update(|window, cx| window.click("settings", cx));
    until(&shell, cx, "the settings page is shown", |cx| {
        shell.read_with(cx, |s, cx| s.main().read(cx).settings_page().is_some())
    });
    settle(&shell, cx);
    cx.update(|window, cx| window.click("settings-tabs-vault", cx));
    until(&shell, cx, "the entry is listed", |cx| {
        cx.update(|window, _| window.try_find("vault-sso").is_some())
    });
    settle(&shell, cx);
    cx.update(|window, cx| window.click("vault-sso", cx));
    until(&shell, cx, "the dialog shows the URLs", |cx| {
        cx.update(|window, _| window.try_find("vault-url-remove-1").is_some())
    });
    settle(&shell, cx);

    assert_eq!(
        frames_at_rest(&shell, cx),
        (0, 0),
        "(frames drawn, frames asked)"
    );
}

/// #1808: the vault's "Feature keys" unfolded, the tracker's key in it.
#[gpui_kit::test]
fn the_window_draws_no_frame_at_rest_on_the_vault_s_feature_keys(cx: &mut TestAppContext) {
    let user = User::with_fake_agent();
    idle_session(&user);
    user.call(
        "project.set_settings",
        json!({"name": "app",
            "tracker": {"kind": "jira", "site": "example.atlassian.net", "projects": ["ABC"]}}),
    )
    .unwrap();
    user.call(
        "key.set",
        json!({"feature": "tracker:app", "account": "dev@example.com",
            "secret": "at-rest-tr4cker-key"}),
    )
    .unwrap();
    let (shell, cx) = window(&user, cx);
    cx.update(|window, cx| window.click("settings", cx));
    until(&shell, cx, "the settings page is shown", |cx| {
        shell.read_with(cx, |s, cx| s.main().read(cx).settings_page().is_some())
    });
    settle(&shell, cx);
    cx.update(|window, cx| window.click("settings-tabs-vault", cx));
    until(&shell, cx, "the keys are listed", |cx| {
        cx.update(|window, _| window.try_find("vault-keys").is_some())
    });
    settle(&shell, cx);
    assert_eq!(frames_at_rest(&shell, cx), (0, 0), "folded");
    cx.update(|window, cx| window.click("vault-keys", cx));
    settle(&shell, cx);
    assert_eq!(frames_at_rest(&shell, cx), (0, 0), "unfolded");
}

/// #1185: the forges' section of Settings, Agents, and a program's sign-in dialog open on its
/// address and its code.
#[gpui_kit::test]
fn the_window_draws_no_frame_at_rest_on_a_sign_in_dialog(cx: &mut TestAppContext) {
    let user = User::new().with_sign_in_programs(&["gh"]);
    user.sign_in_script("gh", json!({"signed_in": false}));
    let (shell, cx) = window(&user, cx);
    // Tall enough for the forges' section in Settings' modal.
    cx.simulate_resize(size(px(1280.), px(1600.)));
    cx.update(|window, cx| window.click("settings", cx));
    until(&shell, cx, "gh's row offers to sign in", |cx| {
        cx.update(|window, _| window.try_find("sign-in-gh").is_some_and(|f| f.visible()))
    });
    settle(&shell, cx);
    assert_eq!(
        frames_at_rest(&shell, cx),
        (0, 0),
        "(frames drawn, frames asked) on the section"
    );
    cx.update(|window, cx| window.click("sign-in-gh", cx));
    until(&shell, cx, "the dialog shows the code", |cx| {
        cx.update(|window, _| window.try_find("sign-in-code").is_some_and(|f| f.visible()))
    });
    settle(&shell, cx);

    assert_eq!(
        frames_at_rest(&shell, cx),
        (0, 0),
        "(frames drawn, frames asked) on the dialog"
    );
    cx.update(|window, cx| window.click("sign-in-modal-cancel", cx));
}

#[gpui_kit::test]
fn the_window_draws_no_frame_at_rest_on_the_vault_form_opened_from_an_ask(cx: &mut TestAppContext) {
    let user = User::new();
    let (shell, cx) = window(&user, cx);
    // As the card of an ask opens it: for a connection's server, whose entry is every project's,
    // the line under "Seen by agents of" says why.
    let entry = flottille_window::vault::VaultEntry {
        name: "notes-key".to_owned(),
        bound: vec!["connection:notes".to_owned()],
        ..Default::default()
    };
    shell.update_in(cx, |shell, window, cx| {
        shell.add_asked_vault_entry(
            entry,
            "to read the notes".to_owned(),
            None,
            Some("notes".to_owned()),
            window,
            cx,
        )
    });
    until(&shell, cx, "the form says why", |cx| {
        cx.update(|window, _| window.try_find("vault-connection-note").is_some())
    });
    settle(&shell, cx);
    assert_eq!(frames_at_rest(&shell, cx), (0, 0), "opened");

    // A refused Add: its error, at rest too.
    cx.update(|window, cx| window.click("save-vault-entry", cx));
    until(&shell, cx, "the refusal is said", |cx| {
        cx.update(|window, _| window.try_find("vault-error").is_some())
    });
    settle(&shell, cx);
    assert_eq!(frames_at_rest(&shell, cx), (0, 0), "refused");
}

#[gpui_kit::test]
fn the_window_draws_no_frame_at_rest_on_a_session_with_a_leave(cx: &mut TestAppContext) {
    let user = User::with_fake_agent();
    let x = idle_session(&user);
    let opened = user.received_requests("session/new").len();
    let answer = user
        .call("agent.start", json!({"project": "app", "message": "hello"}))
        .unwrap();
    let writer = answer["agent"]["id"].as_str().unwrap().to_owned();
    let (url, authorization) = common::mcp::server_of(&user, opened);
    let idle = |id: &str| {
        user.call("agent.show", json!({"agent": id})).unwrap()["agent"]["state"] == "idle"
    };
    eventually("the writer's first turn ends", || idle(&writer));
    let mcp = common::mcp::Mcp::initialize(&url, &authorization);
    let held = mcp.call("session_send", json!({"session": x, "text": "Hello."}));
    let number: u64 = held
        .text
        .strip_prefix("Waiting for the user's approval, request #")
        .and_then(|rest| rest.split_once('.'))
        .map(|(number, _)| number.parse().unwrap())
        .unwrap_or_else(|| panic!("not held: {}", held.text));
    user.call("approval.approve", json!({"number": number}))
        .unwrap();
    eventually("the leave", || {
        user.call("leave.list", json!({"session": x})).unwrap()["leaves"] != json!([])
    });
    let (shell, cx) = window(&user, cx);
    until(&shell, cx, "the session is in the tree", |cx| {
        cx.update(|window, _| window.try_find(session_id(&x)).is_some())
    });
    eventually("both sessions idle", || idle(&x) && idle(&writer));
    settle(&shell, cx);
    cx.update(|window, cx| window.click(session_id(&x), cx));
    until(&shell, cx, "the rail lists the leave", |cx| {
        shell.read_with(cx, |s, cx| {
            s.main()
                .read(cx)
                .session_page()
                .is_some_and(|page| !page.read(cx).leaves(cx).read(cx).rows().is_empty())
        })
    });
    settle(&shell, cx);

    assert_eq!(
        frames_at_rest(&shell, cx),
        (0, 0),
        "(frames drawn, frames asked)"
    );
}

#[gpui_kit::test]
fn the_services_page_is_still_at_rest(cx: &mut TestAppContext) {
    let user = User::with_fake_agent();
    idle_session(&user);
    // The fake server, from the test's own folder: one ready, one that failed, one stopped.
    std::fs::create_dir_all(user.path("bin")).unwrap();
    let server = user.path("bin/fake-server");
    std::os::unix::fs::symlink(common::fake_server(), &server).unwrap();
    let folder = user.path("home/tools");
    std::fs::create_dir_all(&folder).unwrap();
    let service = |name: &str, args: &str, ready: &str| {
        format!(
            "[services.{name}]\nfolder = \"{}\"\nline = \"{} {args}\"\n{ready}",
            folder.display(),
            server.display()
        )
    };
    std::fs::write(
        user.path("config/flottille/services.toml"),
        [
            service(
                "mongo",
                "--listen 0",
                "ready = { line = \"listening on\" }\n",
            ),
            service("relay", "--print port-in-use --exit 3", ""),
            service("redis", "--listen 0", ""),
        ]
        .concat(),
    )
    .unwrap();
    user.call("service.start", json!({"name": "mongo"}))
        .unwrap();
    user.call("service.start", json!({"name": "relay"}))
        .unwrap();
    eventually("mongo is ready and relay failed", || {
        let listed = user.call("service.list", json!({})).unwrap();
        let state = |name: &str| {
            listed["services"]
                .as_array()
                .unwrap()
                .iter()
                .find(|s| s["name"] == name)
                .unwrap()["state"]
                .clone()
        };
        state("mongo") == "ready" && state("relay") == "failed"
    });
    let (shell, cx) = window(&user, cx);
    until(&shell, cx, "the project is known", |cx| {
        shell.read_with(cx, |s, _| !s.snapshot().projects.is_empty())
    });
    cx.update(|window, cx| window.click("services", cx));
    until(&shell, cx, "the services are listed", |cx| {
        shell.read_with(cx, |s, cx| {
            s.main()
                .read(cx)
                .services_page()
                .is_some_and(|page| page.read(cx).services().is_some_and(|l| l.len() == 3))
        })
    });
    settle(&shell, cx);

    assert_eq!(
        frames_at_rest(&shell, cx),
        (0, 0),
        "(frames drawn, frames asked)"
    );
}

#[gpui_kit::test]
fn the_window_draws_no_frame_at_rest_on_a_service_dialog_with_chips(cx: &mut TestAppContext) {
    let user = User::with_fake_agent();
    idle_session(&user);
    std::fs::create_dir_all(user.path("bin")).unwrap();
    let server = user.path("bin/fake-server");
    std::os::unix::fs::symlink(common::fake_server(), &server).unwrap();
    let folder = user.path("home/tools");
    std::fs::create_dir_all(&folder).unwrap();
    let service = |name: &str| {
        format!(
            "[services.{name}]\nfolder = \"{}\"\nline = \"{} --listen 0\"\n",
            folder.display(),
            server.display()
        )
    };
    std::fs::write(
        user.path("config/flottille/services.toml"),
        ["mongo", "redis", "relay"].map(service).concat(),
    )
    .unwrap();
    let (shell, cx) = window(&user, cx);
    until(&shell, cx, "the project is known", |cx| {
        shell.read_with(cx, |s, _| !s.snapshot().projects.is_empty())
    });
    cx.update(|window, cx| window.click("services", cx));
    until(&shell, cx, "the services are listed", |cx| {
        shell.read_with(cx, |s, cx| {
            s.main()
                .read(cx)
                .services_page()
                .is_some_and(|page| page.read(cx).services().is_some_and(|l| l.len() == 3))
        })
    });
    settle(&shell, cx);

    // The dialog opened and two needs chosen with the picker.
    cx.update(|window, cx| window.click("add-service", cx));
    settle(&shell, cx);
    let search = shell.read_with(cx, |s, cx| {
        let page = s.main().read(cx).services_page().unwrap().clone();
        let form = page.read(cx).form().clone();
        form.read(cx).needs_field().unwrap().clone()
    });
    for name in ["mongo", "redis"] {
        cx.update(|window, cx| window.blur(cx));
        settle(&shell, cx);
        cx.update(|window, cx| {
            let focus = search.focus_handle(cx);
            window.focus(&focus, cx);
        });
        settle(&shell, cx);
        cx.update(|window, cx| window.click(format!("service-needs-item-{name}"), cx));
        settle(&shell, cx);
    }
    // A click outside the menu closes it; no field keeps the caret, which would blink.
    cx.update(|window, cx| window.click("service-modal-title", cx));
    settle(&shell, cx);
    cx.update(|window, cx| window.blur(cx));
    settle(&shell, cx);
    cx.update(|window, _| {
        assert!(window.find("service-needs-chip-mongo").visible());
        assert!(window.find("service-needs-chip-redis").visible());
    });

    assert_eq!(
        frames_at_rest(&shell, cx),
        (0, 0),
        "(frames drawn, frames asked)"
    );
}

#[gpui_kit::test]
fn leaving_the_services_page_with_an_output_open_leaves_the_window_at_rest(
    cx: &mut TestAppContext,
) {
    let user = User::with_fake_agent();
    idle_session(&user);
    std::fs::create_dir_all(user.path("bin")).unwrap();
    let server = user.path("bin/fake-server");
    std::os::unix::fs::symlink(common::fake_server(), &server).unwrap();
    std::fs::write(
        user.path("config/flottille/services.toml"),
        format!(
            "[services.mongo]\nline = \"{} --listen 0\"\nready = {{ line = \"listening on\" }}\n",
            server.display()
        ),
    )
    .unwrap();
    user.call("service.start", json!({"name": "mongo"}))
        .unwrap();
    let (shell, cx) = window(&user, cx);
    until(&shell, cx, "the project is known", |cx| {
        shell.read_with(cx, |s, _| !s.snapshot().projects.is_empty())
    });
    cx.update(|window, cx| window.click("services", cx));
    until(&shell, cx, "mongo is listed with its run", |cx| {
        shell.read_with(cx, |s, cx| {
            s.main().read(cx).services_page().is_some_and(|page| {
                page.read(cx)
                    .services()
                    .is_some_and(|l| l.iter().any(|s| s.run.is_some()))
            })
        })
    });
    settle(&shell, cx);
    cx.update(|window, cx| window.click("service-output-mongo", cx));
    let page = shell.read_with(cx, |s, cx| {
        s.main().read(cx).services_page().cloned().unwrap()
    });
    until(&shell, cx, "its output is followed", |cx| {
        page.read_with(cx, |p, _| p.follows_output())
    });

    shell.update_in(cx, |s, window, cx| {
        s.open(Selection::Project("app".into()), window, cx)
    });
    settle(&shell, cx);

    assert!(
        !page.read_with(cx, |p, _| p.follows_output()),
        "no more run.output is asked"
    );
    assert_eq!(
        frames_at_rest(&shell, cx),
        (0, 0),
        "(frames drawn, frames asked)"
    );
}

#[gpui_kit::test]
fn the_window_draws_no_frame_at_rest_on_a_session_with_a_folded_sub_agents_card(
    cx: &mut TestAppContext,
) {
    let user = User::with_fake_agent();
    user.fake_script(json!({"turns": [
        {"when": "launch a worker", "do": [{"mcp": {"tool": "agent_launch",
            "arguments": {"kind": "child", "title": "write the docs", "brief": "REPORT and write the docs"}}}]},
        {"when": "REPORT", "do": [{"mcp": {"tool": "report", "arguments": {"text": "done"}}}]}
    ]}));
    let id = idle_session(&user);
    user.call(
        "agent.send",
        json!({"agent": id, "message": "launch a worker"}),
    )
    .unwrap();
    eventually("the worker reported and the lead is idle again", || {
        let agents = user.call("agent.list", json!({})).unwrap()["agents"].clone();
        let agents = agents.as_array().unwrap();
        agents.len() == 2
            && agents
                .iter()
                .all(|a| a["state"] == "idle" || a["state"] == "ended")
    });
    let (shell, cx) = window(&user, cx);
    until(&shell, cx, "the session is in the tree", |cx| {
        cx.update(|window, _| window.try_find(session_id(&id)).is_some())
    });
    settle(&shell, cx);
    cx.update(|window, cx| window.click(session_id(&id), cx));
    until(&shell, cx, "the sub-agents card is there", |cx| {
        shell.read_with(cx, |s, cx| {
            s.main().read(cx).session_page().is_some_and(|page| {
                page.read(cx)
                    .conversation()
                    .read(cx)
                    .rows()
                    .iter()
                    .any(|row| !row.read(cx).sub_agents().is_empty())
            })
        })
    });
    settle(&shell, cx);

    assert_eq!(
        frames_at_rest(&shell, cx),
        (0, 0),
        "(frames drawn, frames asked)"
    );
}

#[gpui_kit::test]
fn the_window_draws_no_frame_at_rest_on_a_session_with_a_card_of_links_and_a_thumbnail(
    cx: &mut TestAppContext,
) {
    let user = User::with_fake_agent();
    user.fake_script(json!({"turns": [
        {"when": "show the results", "do": [
            {"mcp": {"tool": "web", "arguments": {"action": "show_link", "path": "shot.png"}}},
            {"mcp": {"tool": "web", "arguments": {"action": "show_link", "path": "other.png"}}},
            {"mcp": {"tool": "web", "arguments": {"action": "show_link",
                "url": "https://example.org/t/42", "title": "Ticket 42"}}}]}
    ]}));
    let id = idle_session(&user);
    // A picture of 1 pixel by 1.
    let picture = [
        0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x48, 0x44,
        0x52, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00, 0x00, 0x1f,
        0x15, 0xc4, 0x89, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x44, 0x41, 0x54, 0x78, 0xda, 0x63, 0x64,
        0x60, 0xf8, 0x5f, 0x0f, 0x00, 0x02, 0x87, 0x01, 0x80, 0xeb, 0x47, 0xba, 0x92, 0x00, 0x00,
        0x00, 0x00, 0x49, 0x45, 0x4e, 0x44, 0xae, 0x42, 0x60, 0x82,
    ];
    std::fs::write(user.path("work/app/shot.png"), picture).unwrap();
    std::fs::write(user.path("work/app/other.png"), picture).unwrap();
    user.call(
        "agent.send",
        json!({"agent": id, "message": "show the results"}),
    )
    .unwrap();
    eventually("the lead showed its links and is idle again", || {
        let shown = user.call("agent.show", json!({"agent": id})).unwrap();
        shown["agent"]["state"] == "idle"
            && shown["events"]
                .as_array()
                .unwrap()
                .iter()
                .filter(|event| event["name"] == "agent.link_shown")
                .count()
                == 3
    });
    let (shell, cx) = window(&user, cx);
    until(&shell, cx, "the session is in the tree", |cx| {
        cx.update(|window, _| window.try_find(session_id(&id)).is_some())
    });
    settle(&shell, cx);
    cx.update(|window, cx| window.click(session_id(&id), cx));
    until(
        &shell,
        cx,
        "the card of links and its pictures are there",
        |cx| {
            cx.update(|window, _| {
                (0..12).any(|at| window.try_find(format!("row-{at}-link-0-thumb")).is_some())
            })
        },
    );
    settle(&shell, cx);

    assert_eq!(
        frames_at_rest(&shell, cx),
        (0, 0),
        "(frames drawn, frames asked)"
    );
}

/// A session that asked three questions (one choice, words, several choices) and waits for the
/// answers: the user, the session's id and the window.
fn asked_three(cx: &mut TestAppContext) -> (User, String, Entity<Shell>, &mut VisualTestContext) {
    let user = User::with_fake_agent();
    user.fake_script(json!({"turns": [
        {"when": "ship it", "do": [
            {"mcp": {"tool": "ask", "arguments": {"questions": [
                {"question": "Push `feat/42-export` and open the pull request?",
                 "options": [{"label": "Yes"},
                             {"label": "Not yet", "description": "Keep it local"}]},
                {"question": "Title of the pull request?"},
                {"question": "Who reviews it?", "multiple": true,
                 "options": [{"label": "Alice"}, {"label": "Bob"}, {"label": "Carol"}]}
            ]}}},
            {"say": "Asked."}]},
        {"when": "Export orders", "do": [{"say": "Shipping."}]}
    ]}));
    let id = idle_session(&user);
    user.call("agent.send", json!({"agent": id, "message": "ship it"}))
        .unwrap();
    eventually("the lead asked and is idle again", || {
        let shown = user.call("agent.show", json!({"agent": id})).unwrap();
        shown["agent"]["state"] == "idle"
            && shown["events"]
                .as_array()
                .unwrap()
                .iter()
                .any(|event| event["name"] == "agent.asked")
    });
    let (shell, cx) = window(&user, cx);
    // Tall enough for the whole card: the conversation draws the rows in sight.
    cx.simulate_resize(size(px(1280.), px(1800.)));
    until(&shell, cx, "the session is in the tree", |cx| {
        cx.update(|window, _| window.try_find(session_id(&id)).is_some())
    });
    settle(&shell, cx);
    (user, id, shell, cx)
}

/// The number of the ask that waits in the session `id`, as the daemon's tree says it.
fn asked_seq(user: &User, id: &str) -> u64 {
    let trees = user.call("agent.trees", json!({})).unwrap();
    trees["trees"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|tree| tree["agents"].as_array().unwrap().clone())
        .find(|entry| entry["agent"]["id"] == id)
        .unwrap()["questions"][0]["seq"]
        .as_u64()
        .unwrap()
}

#[gpui_kit::test]
fn the_window_draws_no_frame_at_rest_on_a_question_card_open_with_three_questions(
    cx: &mut TestAppContext,
) {
    let (user, id, shell, cx) = asked_three(cx);
    cx.update(|window, cx| window.click(session_id(&id), cx));
    // Docked above the composer, one question at a time (#777).
    let seq = asked_seq(&user, &id);
    until(&shell, cx, "the card of the questions is there", |cx| {
        cx.update(|window, _| {
            window
                .try_find(format!("ask-{seq}-question-0-option-1"))
                .is_some()
                && window
                    .try_find(format!("ask-{seq}-question-dots"))
                    .is_some()
        })
    });
    // The row of a session that needs the user pulses, by design, while the wait is new: the card
    // is measured once the pulse is over.
    past_the_pulse(&shell, cx);
    let (frames, asked) = frames_at_rest(&shell, cx);
    assert_eq!(asked, 0, "no animation frame asked");
    assert_eq!(frames, 0, "the open card draws no frame at rest");
}

#[gpui_kit::test]
fn the_window_draws_no_frame_at_rest_on_a_question_card_folded_to_its_header(
    cx: &mut TestAppContext,
) {
    let (user, id, shell, cx) = asked_three(cx);
    cx.update(|window, cx| window.click(session_id(&id), cx));
    let seq = asked_seq(&user, &id);
    until(&shell, cx, "the card of the questions is there", |cx| {
        cx.update(|window, _| {
            window
                .try_find(format!("ask-{seq}-question-0-option-1"))
                .is_some()
        })
    });
    settle(&shell, cx);
    cx.update(|window, cx| window.click(format!("ask-{seq}-question-fold"), cx));
    until(&shell, cx, "the card folds to its header", |cx| {
        cx.update(|window, _| {
            window
                .try_find(format!("ask-{seq}-question-0-option-1"))
                .is_none()
                && window
                    .try_find(format!("ask-{seq}-question-fold"))
                    .is_some()
        })
    });
    settle(&shell, cx);
    let (with_card, asked) = frames_at_rest(&shell, cx);
    assert_eq!(asked, 0, "no animation frame asked");

    // The row of a session that needs the user pulses, by design, on every page: the folded
    // card adds nothing to what the pulse alone draws.
    shell.update_in(cx, |s, window, cx| {
        s.open(Selection::Project("app".into()), window, cx)
    });
    until(&shell, cx, "the project's page is shown", |cx| {
        shell.read_with(cx, |s, cx| s.main().read(cx).project_page().is_some())
    });
    settle(&shell, cx);
    let (pulse, _) = frames_at_rest(&shell, cx);
    assert!(
        with_card <= pulse + 5,
        "the folded card adds no frame to the pulse of the row: {with_card} against {pulse}"
    );
}

#[gpui_kit::test]
fn the_window_draws_no_frame_at_rest_on_a_question_card_folded_to_its_answers(
    cx: &mut TestAppContext,
) {
    let (user, id, shell, cx) = asked_three(cx);
    cx.update(|window, cx| window.click(session_id(&id), cx));
    // Docked above the composer, one question at a time (#777).
    let seq = asked_seq(&user, &id);
    until(&shell, cx, "the card of the questions is there", |cx| {
        cx.update(|window, _| {
            window
                .try_find(format!("ask-{seq}-question-0-option-1"))
                .is_some()
                && window
                    .try_find(format!("ask-{seq}-question-dots"))
                    .is_some()
        })
    });
    user.call(
        "agent.answer",
        json!({"agent": id, "question": seq, "answers": [
            {"choices": ["Yes"], "text": "Squash it first."},
            {"text": "Export orders as CSV"},
            {"choices": ["Alice", "Carol"]}
        ]}),
    )
    .unwrap();
    until(&shell, cx, "the card folds to its answers", |cx| {
        cx.update(|window, _| {
            window
                .try_find(format!("ask-{seq}-answered-2-answer"))
                .is_some()
        })
    });
    settle(&shell, cx);

    assert_eq!(
        frames_at_rest(&shell, cx),
        (0, 0),
        "(frames drawn, frames asked)"
    );
}

/// The lead `idle_session` started launches a session it leads, titled `title`, allowed by the
/// user when it is held: the session's id.
fn led_by_lead(user: &User, mcp: &common::mcp::Mcp, title: &str) -> String {
    let answer = mcp.call(
        "agent_launch",
        json!({"kind": "led", "title": title, "brief": format!("{title} now.")}),
    );
    assert!(!answer.error, "{}", answer.text);
    if let Some(number) = answer
        .text
        .strip_prefix("Waiting for the user's approval, request #")
        .and_then(|rest| rest.split_once('.'))
        .map(|(number, _)| number.parse::<u64>().unwrap())
    {
        user.call("approval.approve", json!({"number": number}))
            .unwrap();
    }
    let found = || {
        user.call("agent.list", json!({})).unwrap()["agents"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["title"] == title)
            .map(|a| a["id"].as_str().unwrap().to_owned())
    };
    eventually("the led session", || found().is_some());
    let id = found().unwrap();
    eventually("its first turn ends", || {
        user.call("agent.show", json!({"agent": id})).unwrap()["agent"]["state"] == "idle"
    });
    id
}

#[gpui_kit::test]
fn the_window_draws_no_frame_at_rest_with_a_pilot_and_two_led_sessions(cx: &mut TestAppContext) {
    let user = User::with_fake_agent();
    let lead = idle_session(&user);
    let (url, authorization) = common::mcp::server_of(&user, 0);
    let mcp = common::mcp::Mcp::initialize(&url, &authorization);
    let first = led_by_lead(&user, &mcp, "Docs");
    let second = led_by_lead(&user, &mcp, "Tests");
    let (shell, cx) = window(&user, cx);
    // The led sessions are in the pilot's Agents panel, no rows of the sidebar (#1537).
    until(
        &shell,
        cx,
        "the pilot's row and both led sessions known",
        |cx| {
            cx.update(|window, _| window.try_find(session_id(&lead)).is_some())
                && common::known(&shell, &first, cx)
                && common::known(&shell, &second, cx)
        },
    );
    settle(&shell, cx);

    assert_eq!(
        frames_at_rest(&shell, cx),
        (0, 0),
        "(frames drawn, frames asked)"
    );
}

#[gpui_kit::test]
fn the_window_draws_no_frame_at_rest_on_a_pilot_s_page_with_its_led_rows(cx: &mut TestAppContext) {
    let user = User::with_fake_agent();
    let lead = idle_session(&user);
    let (url, authorization) = common::mcp::server_of(&user, 0);
    let mcp = common::mcp::Mcp::initialize(&url, &authorization);
    let docs = led_by_lead(&user, &mcp, "Docs");
    let tests = led_by_lead(&user, &mcp, "Tests");
    let (shell, cx) = window(&user, cx);
    until(&shell, cx, "the pilot's row", |cx| {
        cx.update(|window, _| window.try_find(session_id(&lead)).is_some())
    });
    settle(&shell, cx);
    cx.update(|window, cx| window.click(session_id(&lead), cx));
    until(&shell, cx, "its Agents list both", |cx| {
        cx.update(|window, _| {
            [&docs, &tests].into_iter().all(|led| {
                window
                    .try_find(flottille_window::leads::led_row_id(led))
                    .is_some()
            })
        })
    });
    settle(&shell, cx);

    assert_eq!(
        frames_at_rest(&shell, cx),
        (0, 0),
        "(frames drawn, frames asked)"
    );
}

#[gpui_kit::test]
fn the_window_draws_no_frame_at_rest_on_a_reply_with_code_blocks(cx: &mut TestAppContext) {
    let user = User::with_fake_agent();
    user.fake_script(json!({"turns": [
        {"when": "show the blocks", "do": [{"say":
            "Run this:\n\n```sh\ncargo test\n```\n\nThen, as it is:\n\n```\nfirst line\n```"}]}
    ]}));
    let id = idle_session(&user);
    user.call(
        "agent.send",
        json!({"agent": id, "message": "show the blocks"}),
    )
    .unwrap();
    eventually("the lead answered and is idle again", || {
        let shown = user.call("agent.show", json!({"agent": id})).unwrap();
        shown["agent"]["state"] == "idle" && shown.to_string().contains("first line")
    });
    let (shell, cx) = window(&user, cx);
    until(&shell, cx, "the session is in the tree", |cx| {
        cx.update(|window, _| window.try_find(session_id(&id)).is_some())
    });
    settle(&shell, cx);
    cx.update(|window, cx| window.click(session_id(&id), cx));
    until(
        &shell,
        cx,
        "the code blocks' Copy buttons are there",
        |cx| {
            cx.update(|window, _| {
                (0..80).any(|at| window.try_find(format!("copy-code-{at}")).is_some())
            })
        },
    );
    settle(&shell, cx);

    assert_eq!(
        frames_at_rest(&shell, cx),
        (0, 0),
        "(frames drawn, frames asked)"
    );
}

#[gpui_kit::test]
fn the_window_draws_no_frame_at_rest_on_connections_page_and_its_review(cx: &mut TestAppContext) {
    let user = User::with_fake_agent();
    std::fs::write(user.path("os-release"), "NAME=Test\nID=test\n").unwrap();
    let fake =
        std::path::Path::new(env!("CARGO_BIN_EXE_flottille")).with_file_name("flottille-fake-mcp");
    let script = user.path("notes-script.json");
    // Added while its server cannot start (its script is not written yet), it waits for its
    // first review, which shows its actions.
    user.call(
        "extension.set",
        json!({"name": "connections", "enabled": true}),
    )
    .unwrap();
    user.call(
        "connection.add",
        json!({"name": "notes", "about": "A notes server.",
            "command": [fake.display().to_string(), "--script", script.display().to_string()]}),
    )
    .unwrap();
    std::fs::write(
        &script,
        json!({"server": {"name": "notes", "version": "1.0.0"}, "instructions": "Be brief.",
            "tools": [{"name": "search", "description": "Finds notes.",
                "inputSchema": {"type": "object", "properties": {"query": {"type": "string"}}}}],
            "answers": {"search": {"text": "found"}}})
        .to_string(),
    )
    .unwrap();
    let (shell, cx) = window(&user, cx);
    cx.update(|window, cx| window.click("settings", cx));
    until(&shell, cx, "the settings page is shown", |cx| {
        cx.update(|window, _| window.try_find("settings-tabs-features").is_some())
    });
    cx.update(|window, cx| window.click("settings-tabs-features", cx));
    until(&shell, cx, "Connections is a row", |cx| {
        cx.update(|window, _| window.try_find("features-connections").is_some())
    });
    settle(&shell, cx);
    cx.update(|window, cx| window.click("features-connections", cx));
    until(&shell, cx, "the server is listed", |cx| {
        cx.update(|window, _| window.try_find("connection-notes").is_some())
    });
    settle(&shell, cx);
    assert_eq!(frames_at_rest(&shell, cx), (0, 0), "the list");

    cx.update(|window, cx| window.click("connection-more-notes", cx));
    settle(&shell, cx);
    cx.update(|window, cx| window.click("review-connection-notes", cx));
    until(&shell, cx, "the review is read", |cx| {
        cx.update(|window, _| window.try_find("connection-review-row-3-search").is_some())
    });
    settle(&shell, cx);
    assert_eq!(frames_at_rest(&shell, cx), (0, 0), "the review");
}

/// #1015: the form of a URL connection with a plain header and a secret of each place, open.
#[gpui_kit::test]
fn the_window_draws_no_frame_at_rest_on_the_connection_form_with_secrets(cx: &mut TestAppContext) {
    let user = User::with_fake_agent();
    std::fs::write(user.path("os-release"), "NAME=Test\nID=test\n").unwrap();
    user.call(
        "extension.set",
        json!({"name": "connections", "enabled": true}),
    )
    .unwrap();
    for name in ["notes-plain", "notes-key", "notes-query"] {
        user.call(
            "vault.set",
            json!({"name": name, "secret": "s3cret-at-rest"}),
        )
        .unwrap();
    }
    user.call(
        "connection.add",
        json!({"name": "remote", "about": "A notes server elsewhere.",
        "url": "https://notes.example.com/mcp",
        "headers": {"X-Plain": {"vault": "notes-plain"}},
        "secrets": [
            {"in": "header", "name": "Authorization", "prefix": "Bearer ", "entry": "notes-key"},
            {"in": "query", "name": "workspace", "entry": "notes-query"},
        ]}),
    )
    .unwrap();
    let (shell, cx) = window(&user, cx);
    cx.update(|window, cx| window.click("settings", cx));
    until(&shell, cx, "the settings page is shown", |cx| {
        cx.update(|window, _| window.try_find("settings-tabs-features").is_some())
    });
    cx.update(|window, cx| window.click("settings-tabs-features", cx));
    until(&shell, cx, "Connections is a row", |cx| {
        cx.update(|window, _| window.try_find("features-connections").is_some())
    });
    settle(&shell, cx);
    cx.update(|window, cx| window.click("features-connections", cx));
    until(&shell, cx, "the server is listed", |cx| {
        cx.update(|window, _| window.try_find("connection-remote").is_some())
    });
    settle(&shell, cx);
    cx.update(|window, cx| window.click("connection-more-remote", cx));
    settle(&shell, cx);
    cx.update(|window, cx| window.click("edit-connection-remote", cx));
    until(&shell, cx, "its secrets are in the form", |cx| {
        cx.update(|window, _| window.try_find("connection-secret-2-name").is_some())
    });
    settle(&shell, cx);
    // The caret blinks in a field that has the focus: the form at rest has none.
    cx.update(|window, cx| window.blur(cx));
    settle(&shell, cx);
    assert_eq!(
        frames_at_rest(&shell, cx),
        (0, 0),
        "(frames drawn, frames asked)"
    );
}

/// #773 and #846: the composer holding a picture's chip and a command's, and a message that shows
/// its chips in the conversation, at rest.
#[gpui_kit::test]
fn the_window_draws_no_frame_at_rest_with_chips_in_the_composer_and_a_message(
    cx: &mut TestAppContext,
) {
    let user = User::with_fake_agent();
    user.fake_script(json!({"images": true}));
    let id = idle_session(&user);
    user.call(
        "command.add",
        json!({"project": "app", "name": "ship", "description": "Ship it",
            "instructions": "Push the branch."}),
    )
    .unwrap();
    let mut picture = std::io::Cursor::new(Vec::new());
    image::RgbImage::from_pixel(8, 8, image::Rgb([200, 80, 40]))
        .write_to(&mut picture, image::ImageFormat::Png)
        .unwrap();
    let picture = picture.into_inner();
    let data = {
        use base64::Engine as _;
        base64::engine::general_purpose::STANDARD.encode(&picture)
    };
    user.call(
        "agent.send",
        json!({"agent": id, "message": "see [Image 1: a.png] then /ship",
            "images": [{"mime": "image/png", "data": data}]}),
    )
    .unwrap();
    let (shell, cx) = window(&user, cx);
    until(&shell, cx, "the session is in the tree", |cx| {
        cx.update(|window, _| window.try_find(session_id(&id)).is_some())
    });
    settle(&shell, cx);
    cx.update(|window, cx| window.click(session_id(&id), cx));
    until(&shell, cx, "the message shows with its picture", |cx| {
        shell.read_with(cx, |s, cx| {
            s.main().read(cx).session_page().is_some_and(|page| {
                page.read(cx)
                    .conversation()
                    .read(cx)
                    .blocks()
                    .iter()
                    .any(|b| {
                        matches!(b, flottille_window::conversation::Block::Message { images, .. }
                        if images.len() == 1)
                    })
            })
        })
    });
    let reply = shell
        .read_with(cx, |s, _| s.reply_of(&id).cloned())
        .expect("the session has a composer");
    until(&shell, cx, "the composer knows the commands", |cx| {
        reply.read_with(cx, |r, _| r.knows_commands())
    });
    reply.update_in(cx, |reply, window, cx| {
        reply.restore("/ship ", Vec::new(), Vec::new(), window, cx)
    });
    reply.update_in(cx, |reply, _, cx| {
        reply.attach(
            gpui_kit::Image::from_bytes(gpui_kit::ImageFormat::Png, picture.clone()),
            cx,
        )
    });
    until(&shell, cx, "both chips are in the composer", |cx| {
        reply.read_with(cx, |r, cx| {
            r.tokens()
                .read(cx)
                .value(cx)
                .iter()
                .filter(|p| matches!(p, gpui_design_system::Piece::Token(_)))
                .count()
                == 2
        })
    });
    // The caret blinks in a field that has the focus: the page at rest has none.
    cx.update(|window, cx| window.blur(cx));
    settle(&shell, cx);

    assert_eq!(
        frames_at_rest(&shell, cx),
        (0, 0),
        "(frames drawn, frames asked)"
    );
}

/// #1000: a message's pictures opened in the viewer, zoomed and back, at rest each time.
#[gpui_kit::test]
fn the_window_draws_no_frame_at_rest_on_the_picture_viewer_open_zoomed_and_back(
    cx: &mut TestAppContext,
) {
    let user = User::with_fake_agent();
    user.fake_script(json!({"images": true}));
    let id = idle_session(&user);
    let pictures: Vec<_> = [(900, 600), (300, 200)]
        .into_iter()
        .map(|(w, h)| {
            let mut out = std::io::Cursor::new(Vec::new());
            image::RgbImage::from_pixel(w, h, image::Rgb([200, 80, 40]))
                .write_to(&mut out, image::ImageFormat::Png)
                .unwrap();
            use base64::Engine as _;
            let data = base64::engine::general_purpose::STANDARD.encode(out.into_inner());
            json!({"mime": "image/png", "data": data})
        })
        .collect();
    user.call(
        "agent.send",
        json!({"agent": id, "message": "look at these", "images": pictures}),
    )
    .unwrap();
    let (shell, cx) = window(&user, cx);
    until(&shell, cx, "the session is in the tree", |cx| {
        cx.update(|window, _| window.try_find(session_id(&id)).is_some())
    });
    settle(&shell, cx);
    cx.update(|window, cx| window.click(session_id(&id), cx));
    let message = |shell: &Entity<Shell>, cx: &mut VisualTestContext| {
        shell.read_with(cx, |s, cx| {
            s.main().read(cx).session_page().and_then(|page| {
                page.read(cx)
                    .conversation()
                    .read(cx)
                    .blocks()
                    .iter()
                    .position(|b| {
                        matches!(b, flottille_window::conversation::Block::Message { images, .. }
                        if images.len() == 2)
                    })
            })
        })
    };
    until(&shell, cx, "the message shows with its pictures", |cx| {
        message(&shell, cx).is_some()
    });
    settle(&shell, cx);
    let at = message(&shell, cx).unwrap();
    cx.update(|window, cx| window.blur(cx));
    cx.update(|window, cx| window.click(format!("row-{at}-image-0"), cx));
    settle(&shell, cx);
    assert!(cx.update(|window, _| window.try_find("picture-modal").is_some()));
    assert_eq!(
        frames_at_rest(&shell, cx),
        (0, 0),
        "open: (frames drawn, frames asked)"
    );

    cx.simulate_keystrokes("+ +");
    settle(&shell, cx);
    assert_eq!(
        frames_at_rest(&shell, cx),
        (0, 0),
        "zoomed: (frames drawn, frames asked)"
    );

    cx.simulate_keystrokes("right");
    settle(&shell, cx);
    assert_eq!(
        frames_at_rest(&shell, cx),
        (0, 0),
        "on the next picture: (frames drawn, frames asked)"
    );

    cx.simulate_keystrokes("0");
    settle(&shell, cx);
    assert_eq!(
        frames_at_rest(&shell, cx),
        (0, 0),
        "back to fit: (frames drawn, frames asked)"
    );

    cx.simulate_keystrokes("escape");
    settle(&shell, cx);
    assert!(cx.update(|window, _| window.try_find("picture-modal").is_none()));
    assert_eq!(
        frames_at_rest(&shell, cx),
        (0, 0),
        "closed: (frames drawn, frames asked)"
    );
}

#[gpui_kit::test]
fn the_window_draws_no_frame_at_rest_on_a_project_page_s_progress_tab(cx: &mut TestAppContext) {
    let user = User::with_fake_agent().with_fake_gh();
    idle_session(&user);
    let folder = user.path("work/app");
    user.git(
        &folder,
        &["remote", "add", "origin", "git@github.com:acme/app.git"],
    );
    user.call(
        "project.set_settings",
        json!({"name": "app",
            "repositories": [{"path": ".", "forge": {"kind": "github", "repository": "acme/app"}}],
            "tracker": {"kind": "github", "repository": "."}}),
    )
    .unwrap();
    let issue = |number: u64, state: &str| {
        json!({"number": number, "title": format!("Ticket {number}"), "state": state,
            "body": "", "url": format!("https://github.com/acme/app/issues/{number}"),
            "author": {"login": "someone"}, "assignees": [], "labels": [],
            "milestone": {"number": 1, "title": "v0.1"},
            "updatedAt": "2020-01-01T00:00:00Z", "comments": []})
    };
    user.gh_script(json!({
        "milestones": {"acme/app": [{"number": 1, "title": "v0.1", "state": "open",
            "due_on": null, "open_issues": 1, "closed_issues": 1,
            "html_url": "https://github.com/acme/app/milestone/1"}]},
        "issues": {"acme/app": {"1": issue(1, "OPEN"), "2": issue(2, "CLOSED")}},
    }));
    user.call("items.refresh", json!({"project": "app"}))
        .unwrap();
    let (shell, cx) = window(&user, cx);
    until(&shell, cx, "the project is known", |cx| {
        shell.read_with(cx, |s, _| !s.snapshot().projects.is_empty())
    });
    shell.update_in(cx, |s, window, cx| {
        s.open(Selection::Project("app".into()), window, cx)
    });
    until(&shell, cx, "the Progress tab shows", |cx| {
        cx.update(|window, _| window.try_find("project-tabs-progress").is_some())
    });
    cx.update(|window, cx| window.click("project-tabs-progress", cx));
    until(&shell, cx, "the milestones show", |cx| {
        cx.update(|window, _| window.try_find("progress-milestone-github-1").is_some())
    });
    settle(&shell, cx);
    cx.update(|window, cx| window.click("progress-milestone-github-1", cx));
    until(&shell, cx, "its tickets show", |cx| {
        cx.update(|window, _| window.try_find("progress-github-1-0-1").is_some())
    });
    cx.update(|window, cx| window.blur(cx));
    settle(&shell, cx);

    assert_eq!(
        frames_at_rest(&shell, cx),
        (0, 0),
        "(frames drawn, frames asked)"
    );
}

#[gpui_kit::test]
fn the_window_draws_no_frame_at_rest_on_the_session_page_with_a_pasted_text(
    cx: &mut TestAppContext,
) {
    let user = User::with_fake_agent();
    std::fs::write(user.path("os-release"), "NAME=Test\nID=test\n").unwrap();
    let folder = user.path("work/app");
    user.git_init(&folder);
    std::fs::write(folder.join("README.md"), "app\n").unwrap();
    user.git(&folder, &["add", "README.md"]);
    user.git(&folder, &["commit", "--quiet", "-m", "start"]);
    user.call("project.add", json!({"folder": folder, "name": "app"}))
        .unwrap();
    let log: String = (1..=120)
        .map(|n| format!("2026-11-15 INFO request {n} served\n"))
        .collect();
    // The first message carries a pasted text: the conversation shows its chip.
    let id = user
        .call(
            "agent.start",
            json!({"project": "app", "message": "see [Pasted text 1: pasted-text.txt]",
                "texts": [{"name": "pasted-text.txt", "text": log}]}),
        )
        .unwrap()["agent"]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    eventually("the first turn ends", || {
        user.call("agent.show", json!({"agent": id})).unwrap()["agent"]["state"] == "idle"
    });
    let (shell, cx) = window(&user, cx);
    until(&shell, cx, "the session is in the tree", |cx| {
        cx.update(|window, _| window.try_find(session_id(&id)).is_some())
    });
    settle(&shell, cx);
    cx.update(|window, cx| window.click(session_id(&id), cx));
    let message = |cx: &mut VisualTestContext| {
        shell.read_with(cx, |s, cx| {
            s.main().read(cx).session_page().and_then(|page| {
                page.read(cx)
                    .conversation()
                    .read(cx)
                    .blocks()
                    .iter()
                    .position(|b| {
                        matches!(b, flottille_window::conversation::Block::Message { text, .. }
                        if text.contains("read it at"))
                    })
            })
        })
    };
    until(&shell, cx, "the message is shown", |cx| {
        message(cx).is_some()
    });
    let at = message(cx).unwrap();
    let chip =
        gpui_kit::ElementId::NamedInteger(format!("row-{at}-message-tokens-token").into(), 0);
    until(&shell, cx, "the message shows its chip", |cx| {
        cx.update(|window, _| window.try_find(chip.clone()).is_some())
    });
    settle(&shell, cx);

    // The viewer opened, then closed.
    cx.update(|window, cx| window.click(chip.clone(), cx));
    until(&shell, cx, "the text is opened", |cx| {
        cx.update(|window, _| window.try_find("pasted-text-modal").is_some())
    });
    settle(&shell, cx);
    cx.simulate_keystrokes("escape");
    until(&shell, cx, "the viewer is closed", |cx| {
        cx.update(|window, _| window.try_find("pasted-text-modal").is_none())
    });
    // A large paste in the reply field: a chip there too. Attached as a paste attaches it,
    // without the field's focus, whose caret blinks.
    let reply = shell
        .read_with(cx, |s, _| s.reply_of(&id).cloned())
        .expect("the session has a reply field");
    reply.update_in(cx, |reply, _, cx| reply.attach_text(log, cx));
    until(&shell, cx, "the reply holds the chip", |cx| {
        reply.read_with(cx, |r, cx| {
            r.tokens()
                .read(cx)
                .value(cx)
                .iter()
                .any(|piece| matches!(piece, gpui_design_system::Piece::Token(_)))
        })
    });
    // The toast that says it once goes away on its own: the rest is after it.
    let deadline = Instant::now() + Duration::from_secs(30);
    while shell.read_with(cx, |s, cx| s.toasts().read(cx).toasts().count() > 0) {
        assert!(Instant::now() < deadline, "the toast never went");
        step(&shell, Duration::from_millis(100), cx);
    }
    settle(&shell, cx);

    assert_eq!(
        frames_at_rest(&shell, cx),
        (0, 0),
        "(frames drawn, frames asked)"
    );
}

#[gpui_kit::test]
fn the_services_page_is_at_rest_with_the_stop_dialog_open_then_closed(cx: &mut TestAppContext) {
    let user = User::with_fake_agent();
    idle_session(&user);
    std::fs::create_dir_all(user.path("bin")).unwrap();
    let server = user.path("bin/fake-server");
    std::os::unix::fs::symlink(common::fake_server(), &server).unwrap();
    std::fs::write(
        user.path("config/flottille/services.toml"),
        format!(
            "[services.db]\nline = \"{} --listen 0\"\nready = {{ line = \"listening on\" }}\n",
            server.display()
        ),
    )
    .unwrap();
    // A task that runs and needs it: Stop asks first.
    user.call(
        "task.add",
        json!({"project": "app", "name": "api", "line": format!("{} --listen 0", server.display()),
            "serve": true, "needs": ["db"]}),
    )
    .unwrap();
    user.call("task.run", json!({"project": "app", "name": "api"}))
        .unwrap();
    let (shell, cx) = window(&user, cx);
    until(&shell, cx, "the project is known", |cx| {
        shell.read_with(cx, |s, _| !s.snapshot().projects.is_empty())
    });
    cx.update(|window, cx| window.click("services", cx));
    until(
        &shell,
        cx,
        "db is listed, needed by the running api",
        |cx| {
            cx.update(|window, _| {
                window
                    .try_find("service-needed-db")
                    .and_then(|found| found.label().map(str::to_owned))
                    .is_some_and(|label| label.contains("api running"))
            })
        },
    );
    settle(&shell, cx);

    cx.update(|window, cx| window.click("service-stop-db", cx));
    settle(&shell, cx);
    assert!(cx.update(|window, _| window.try_find("service-stopping").is_some()));
    assert_eq!(
        frames_at_rest(&shell, cx),
        (0, 0),
        "open: (frames drawn, frames asked)"
    );
    cx.update(|window, cx| window.click("service-stopping-cancel", cx));
    settle(&shell, cx);

    assert_eq!(
        frames_at_rest(&shell, cx),
        (0, 0),
        "closed: (frames drawn, frames asked)"
    );
}

/// A project `app` with the connections extension on, a vault entry of its own, and a lead
/// session whose turn ended (a session at work moves): the user, the lead's id and its MCP.
fn lead_for_connections() -> (User, String, common::mcp::Mcp) {
    let user = User::with_fake_agent();
    user.fake_script(json!({"turns": [{"when": "", "do": [{"say": "ready"}]}]}));
    std::fs::write(user.path("os-release"), "NAME=Test\nID=test\n").unwrap();
    user.call(
        "extension.set",
        json!({"name": "connections", "enabled": true}),
    )
    .unwrap();
    let folder = user.path("work/app");
    user.git_init(&folder);
    std::fs::write(folder.join("README.md"), "app\n").unwrap();
    user.git(&folder, &["add", "README.md"]);
    user.git(&folder, &["commit", "--quiet", "-m", "start"]);
    user.call("project.add", json!({"folder": folder, "name": "app"}))
        .unwrap();
    user.call(
        "vault.set",
        json!({"name": "hippocampe-key", "secret": "hippocampe-k3y-at-rest", "project": "app"}),
    )
    .unwrap();
    let opened = user.received_requests("session/new").len();
    let lead = user
        .call("agent.run", json!({"project": "app", "message": "start"}))
        .unwrap()["agent"]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let (url, authorization) = common::mcp::server_of(&user, opened);
    let mcp = common::mcp::Mcp::initialize(&url, &authorization);
    // Its turn ended, as in every scenario at rest: a session at work moves.
    eventually("the first turn ends", || {
        user.call("agent.show", json!({"agent": lead})).unwrap()["agent"]["state"] == "idle"
    });
    (user, lead, mcp)
}

/// The number of the request the daemon holds for the user, from the tool's answer.
fn held_number(answer: &common::mcp::Answer) -> u64 {
    answer
        .text
        .strip_prefix("Waiting for the user's approval, request #")
        .and_then(|rest| rest.split_once('.'))
        .map(|(number, _)| number.parse().unwrap())
        .unwrap_or_else(|| panic!("not held: {}", answer.text))
}

/// Opens the session `lead` and waits for its request `number`'s card, then for the page to rest.
fn open_with_request_card(
    shell: &Entity<Shell>,
    lead: &str,
    number: u64,
    cx: &mut VisualTestContext,
) {
    until(shell, cx, "the session is in the tree", |cx| {
        cx.update(|window, _| window.try_find(session_id(lead)).is_some())
    });
    cx.update(|window, cx| window.click(session_id(lead), cx));
    until(shell, cx, "the request's card", |cx| {
        cx.update(|window, _| window.try_find(format!("open-request-{number}")).is_some())
    });
    settle(shell, cx);
    past_the_pulse(shell, cx);
}

/// #1036: a session page alone, its conversation shown, at rest.
#[gpui_kit::test]
fn a_session_page_at_rest_draws_no_frame(cx: &mut TestAppContext) {
    let (user, lead, _mcp) = lead_for_connections();
    let (shell, cx) = window(&user, cx);
    until(&shell, cx, "the session is in the tree", |cx| {
        cx.update(|window, _| window.try_find(session_id(&lead)).is_some())
    });
    cx.update(|window, cx| window.click(session_id(&lead), cx));
    until(&shell, cx, "the conversation", |cx| {
        shell.read_with(cx, |s, cx| {
            s.main()
                .read(cx)
                .session_page()
                .is_some_and(|page| !page.read(cx).conversation().read(cx).rows().is_empty())
        })
    });
    settle(&shell, cx);
    assert_eq!(frames_at_rest(&shell, cx), (0, 0), "(drawn, asked)");
}

/// #1036: a plain request (no entry to widen), pending, no dialog open: the card is shown and
/// nothing moves.
#[gpui_kit::test]
fn a_session_with_a_pending_connection_request_draws_no_frame_at_rest(cx: &mut TestAppContext) {
    let (user, lead, mcp) = lead_for_connections();
    let answer = mcp.call(
        "connections",
        json!({"action": "add", "name": "notes", "about": "The user's notes.",
            "url": "http://127.0.0.1:7468/mcp"}),
    );
    let number = held_number(&answer);
    let (shell, cx) = window(&user, cx);
    open_with_request_card(&shell, &lead, number, cx);
    assert_eq!(frames_at_rest(&shell, cx), (0, 0), "(drawn, asked)");
}

/// #1036: the reply box's caret blinks while its field has the focus and stops when it loses it:
/// the focus leaves for the page, and the window rests. The window is active, as a window in use
/// is: an inactive one is sent no focus event, and so no blur.
#[gpui_kit::test]
fn the_caret_stops_when_its_field_loses_the_focus(cx: &mut TestAppContext) {
    let (user, lead, _mcp) = lead_for_connections();
    let (shell, cx) = window(&user, cx);
    cx.update(|window, _| window.activate_window());
    until(&shell, cx, "the session is in the tree", |cx| {
        cx.update(|window, _| window.try_find(session_id(&lead)).is_some())
    });
    cx.update(|window, cx| window.click(session_id(&lead), cx));
    until(&shell, cx, "the reply box", |cx| {
        cx.update(|window, _| window.try_find("reply-field").is_some())
    });
    settle(&shell, cx);
    cx.update(|window, cx| window.click("reply-field", cx));
    let (drawn, _) = frames_at_rest(&shell, cx);
    assert!(drawn > 0, "the focused caret blinks");
    let focus = shell.read_with(cx, |shell, _| shell.focus_handle());
    cx.update(|window, cx| window.focus(&focus, cx));
    settle(&shell, cx);
    assert_eq!(
        frames_at_rest(&shell, cx),
        (0, 0),
        "the field lost the focus: (drawn, asked)"
    );
}

/// #1019: an agent's request for a connection whose entry is one project's and has no address,
/// its dialog open on the lines that offer to share and to bind it, at rest.
#[gpui_kit::test]
fn the_window_draws_no_frame_at_rest_on_a_connection_request_with_entries_to_widen(
    cx: &mut TestAppContext,
) {
    let (user, lead, mcp) = lead_for_connections();
    let answer = mcp.call(
        "connections",
        json!({"action": "add", "name": "hippocampe", "about": "The user's memory.",
            "url": "http://127.0.0.1:7468/mcp",
            "secrets": [{"in": "header", "name": "Authorization", "prefix": "Bearer ",
                "entry": "hippocampe-key"}]}),
    );
    let number = held_number(&answer);

    let (shell, cx) = window(&user, cx);
    open_with_request_card(&shell, &lead, number, cx);
    cx.update(|window, cx| window.click(format!("open-request-{number}"), cx));
    until(&shell, cx, "the lines to share and bind", |cx| {
        cx.update(|window, _| {
            window
                .try_find("connection-request-share-hippocampe-key-action")
                .is_some()
                && window
                    .try_find("connection-request-bind-hippocampe-key-action")
                    .is_some()
        })
    });
    settle(&shell, cx);
    assert_eq!(frames_at_rest(&shell, cx), (0, 0), "the dialog");
}

/// #1031: a session whose agent's accepted edit left a connection waiting for the user's review:
/// the card of that review, open, then folded away once it is reviewed.
#[gpui_kit::test]
fn the_window_draws_no_frame_at_rest_on_a_session_with_the_card_of_a_connection_waiting_for_its_review(
    cx: &mut TestAppContext,
) {
    let user = User::with_fake_agent();
    let opened = user.received_requests("session/new").len();
    let id = idle_session(&user);
    let (url, authorization) = common::mcp::server_of(&user, opened);
    let mcp = common::mcp::Mcp::initialize(&url, &authorization);
    user.call(
        "extension.set",
        json!({"name": "connections", "enabled": true}),
    )
    .unwrap();
    let fake =
        std::path::Path::new(env!("CARGO_BIN_EXE_flottille")).with_file_name("flottille-fake-mcp");
    let script = user.path("notes-script.json");
    let listing = |more: bool| {
        let mut tools = vec![json!({"name": "search", "description": "Finds notes.",
            "inputSchema": {"type": "object"}})];
        if more {
            tools.push(json!({"name": "link", "description": "Links two notes.",
                "inputSchema": {"type": "object"}}));
        }
        json!({"server": {"name": "notes", "version": "1.0.0"}, "instructions": "Be brief.",
            "tools": tools, "answers": {"search": {"text": "found"}}})
        .to_string()
    };
    std::fs::write(&script, listing(false)).unwrap();
    let command = format!("{} --script {}", fake.display(), script.display());
    user.call(
        "connection.add",
        json!({"name": "notes", "about": "A notes server.",
            "command": flottille_core::command::split_line(&command).unwrap()}),
    )
    .unwrap();
    // The server now announces one more action: the agent's edit is held, and accepted.
    std::fs::write(&script, listing(true)).unwrap();
    let held = mcp.call(
        "connections",
        json!({"action": "edit", "name": "notes", "command": format!("{command} --verbose")}),
    );
    let number: u64 = held
        .text
        .strip_prefix("Waiting for the user's approval, request #")
        .and_then(|rest| rest.split('.').next())
        .unwrap_or_else(|| panic!("not held: {}", held.text))
        .parse()
        .unwrap();
    user.call("approval.approve", json!({"number": number}))
        .unwrap();

    let (shell, cx) = window(&user, cx);
    cx.simulate_resize(size(px(1280.), px(1800.)));
    until(&shell, cx, "the session is in the tree", |cx| {
        cx.update(|window, _| window.try_find(session_id(&id)).is_some())
    });
    cx.update(|window, cx| window.click(session_id(&id), cx));
    let card = |shell: &Entity<Shell>, cx: &mut VisualTestContext| {
        shell.read_with(cx, |s, cx| {
            s.main().read(cx).session_page().and_then(|page| {
                page.read(cx)
                    .conversation()
                    .read(cx)
                    .blocks()
                    .iter()
                    .position(|block| {
                        matches!(
                            block,
                            flottille_window::conversation::Block::ConnectionReview(_)
                        )
                    })
            })
        })
    };
    until(&shell, cx, "the card of the review", |cx| {
        card(&shell, cx).is_some_and(|at| {
            cx.update(|window, _| window.try_find(format!("row-{at}-review-open")).is_some())
        })
    });
    settle(&shell, cx);
    assert_eq!(frames_at_rest(&shell, cx), (0, 0), "the card, open");

    // Reviewed: the card folds away, and the window rests again.
    user.call("connection.review", json!({"name": "notes"}))
        .unwrap();
    user.call("connection.accept", json!({"name": "notes"}))
        .unwrap();
    until(&shell, cx, "the card folds away", |cx| {
        card(&shell, cx).is_some_and(|at| {
            cx.update(|window, _| {
                window
                    .try_find(format!("row-{at}-review-open"))
                    .is_none_or(|found| !found.visible())
            })
        })
    });
    settle(&shell, cx);
    assert_eq!(frames_at_rest(&shell, cx), (0, 0), "the card, folded away");
}

/// #1018: a dialog opens over the session it is asked from: the vault's form, from an agent's
/// request for an entry, at rest with the session behind it.
#[gpui_kit::test]
fn the_window_draws_no_frame_at_rest_on_the_vault_form_over_a_session(cx: &mut TestAppContext) {
    let user = User::with_fake_agent();
    let id = idle_session(&user);
    let (shell, cx) = window(&user, cx);
    until(&shell, cx, "the session is in the tree", |cx| {
        cx.update(|window, _| window.try_find(session_id(&id)).is_some())
    });
    cx.update(|window, cx| window.click(session_id(&id), cx));
    until(&shell, cx, "the conversation", |cx| {
        shell.read_with(cx, |s, cx| {
            s.main()
                .read(cx)
                .session_page()
                .is_some_and(|page| !page.read(cx).conversation().read(cx).rows().is_empty())
        })
    });
    let entry = flottille_window::vault::VaultEntry {
        name: "notes-key".to_owned(),
        ..Default::default()
    };
    shell.update_in(cx, |shell, window, cx| {
        shell.add_asked_vault_entry(
            entry,
            "to read the notes".to_owned(),
            None,
            None,
            window,
            cx,
        )
    });
    until(&shell, cx, "the form is drawn", |cx| {
        cx.update(|window, _| window.try_find("vault-modal").is_some_and(|f| f.visible()))
    });
    settle(&shell, cx);
    assert_eq!(
        shell.read_with(cx, |s, _| s.selected().cloned()),
        Some(Selection::Session(id)),
        "the form is over the session"
    );
    cx.update(|window, cx| window.blur(cx));
    settle(&shell, cx);
    assert_eq!(frames_at_rest(&shell, cx), (0, 0), "(drawn, asked)");
}

/// #1018: the connection's form, from Edit on an agent's request, over the session, at rest.
#[gpui_kit::test]
fn the_window_draws_no_frame_at_rest_on_the_connection_form_over_a_session(
    cx: &mut TestAppContext,
) {
    let (user, lead, mcp) = lead_for_connections();
    let answer = mcp.call(
        "connections",
        json!({"action": "add", "name": "notes", "about": "The user's notes.",
            "url": "http://127.0.0.1:7468/mcp"}),
    );
    let number = held_number(&answer);
    let (shell, cx) = window(&user, cx);
    open_with_request_card(&shell, &lead, number, cx);
    cx.update(|window, cx| window.click(format!("open-request-{number}"), cx));
    until(&shell, cx, "the request's dialog", |cx| {
        cx.update(|window, _| {
            window
                .try_find("connection-request-edit")
                .is_some_and(|f| f.visible())
        })
    });
    settle(&shell, cx);
    cx.update(|window, cx| window.click("connection-request-edit", cx));
    until(&shell, cx, "the form is drawn", |cx| {
        cx.update(|window, _| {
            window
                .try_find("connection-modal")
                .is_some_and(|f| f.visible())
        })
    });
    settle(&shell, cx);
    assert_eq!(
        shell.read_with(cx, |s, _| s.selected().cloned()),
        Some(Selection::Session(lead)),
        "the form is over the session"
    );
    cx.update(|window, cx| window.blur(cx));
    settle(&shell, cx);
    assert_eq!(frames_at_rest(&shell, cx), (0, 0), "(drawn, asked)");
}

#[gpui_kit::test]
fn the_window_draws_no_frame_at_rest_on_a_session_whose_rail_holds_a_vault_ask(
    cx: &mut TestAppContext,
) {
    let user = User::with_fake_agent().with_fake_acli();
    user.fake_script(json!({"turns": [
        {"when": "hello", "do": [{"say": "ok"}]},
        {"when": "log my time", "do": [
            {"mcp": {"tool": "vault", "arguments":
                {"action": "ask", "name": "hippocampe-key", "why": "to read the notes"}}},
            {"say": "Asked."}]}
    ]}));
    let id = idle_session(&user);
    // The project sees an entry: its agent has the `vault` tool, and may ask for another.
    user.call(
        "vault.set",
        json!({"name": "seen", "secret": "s33n-by-the-project", "project": "app"}),
    )
    .unwrap();
    user.call("agent.send", json!({"agent": id, "message": "log my time"}))
        .unwrap();
    eventually("the ask is open", || {
        !user.call("vault.asks", json!({})).unwrap()["asks"]
            .as_array()
            .unwrap()
            .is_empty()
    });
    let number = user.call("vault.asks", json!({})).unwrap()["asks"][0]["ask"]
        .as_u64()
        .unwrap();
    let (shell, cx) = window(&user, cx);
    until(&shell, cx, "the session is in the tree", |cx| {
        cx.update(|window, _| window.try_find(session_id(&id)).is_some())
    });
    cx.update(|window, cx| window.click(session_id(&id), cx));
    // The card of "Waiting for you", and the line that records it in the conversation.
    until(&shell, cx, "the card is above the field", |cx| {
        cx.update(|window, _| window.try_find(format!("vault-ask-{number}-add")).is_some())
    });
    past_the_pulse(&shell, cx);
    let (frames, asked) = frames_at_rest(&shell, cx);
    assert_eq!(asked, 0, "no animation frame asked");
    assert_eq!(frames, 0, "the card and the line draw no frame at rest");
}

#[gpui_kit::test]
fn what_is_new_and_its_mark_are_still_at_rest(cx: &mut TestAppContext) {
    let user = User::new();
    let this = std::process::Command::new(env!("CARGO_BIN_EXE_flottille"))
        .arg("--version")
        .output()
        .unwrap();
    let this = String::from_utf8_lossy(&this.stdout)
        .split_whitespace()
        .nth(1)
        .unwrap()
        .to_owned();
    let folder = user.path("state/flottille");
    std::os::unix::fs::DirBuilderExt::mode(std::fs::DirBuilder::new().recursive(true), 0o700)
        .create(&folder)
        .unwrap();
    std::fs::write(
        folder.join("whats-new.json"),
        json!({"version": this, "since": "0.4.0-beta.103", "seen": false, "notes": [{
            "version": this, "published_at": "2026-11-10T10:00:00Z",
            "body": "### Features\n\n- **gui**: a mark (#1)\n\n### Fixes\n\n- **cli**: a fix (#2)"
        }]})
        .to_string(),
    )
    .unwrap();
    let (shell, cx) = window(&user, cx);
    let found = |cx: &mut VisualTestContext, id: &'static str| {
        cx.update(|window, _| window.try_find(id.to_owned()).is_some_and(|f| f.visible()))
    };
    until(&shell, cx, "the button appears", |cx| found(cx, "update"));
    settle(&shell, cx);
    assert_eq!(
        frames_at_rest(&shell, cx),
        (0, 0),
        "the top bar's button, (frames drawn, frames asked)"
    );

    cx.update(|window, cx| window.click("update", cx));
    settle(&shell, cx);
    assert_eq!(
        frames_at_rest(&shell, cx),
        (0, 0),
        "the popover, (frames drawn, frames asked)"
    );
    cx.update(|window, cx| window.click("update-whats-new", cx));
    until(&shell, cx, "the page lists the changes", |cx| {
        found(cx, "whats-new-change-1")
    });
    settle(&shell, cx);
    assert_eq!(
        frames_at_rest(&shell, cx),
        (0, 0),
        "the page, (frames drawn, frames asked)"
    );
}

#[gpui_kit::test]
fn the_window_draws_no_frame_at_rest_on_the_version_section_with_a_download_s_bar_at_a_share(
    cx: &mut TestAppContext,
) {
    let user = User::with_fake_agent();
    idle_session(&user);
    let (shell, cx) = window(&user, cx);
    until(&shell, cx, "the update is read", |cx| {
        shell.read_with(cx, |s, cx| s.version().read(cx).shown().is_some())
    });
    shell.update_in(cx, |shell, window, cx| {
        shell.open_settings_at(flottille_window::settings::Reveal::Version, window, cx)
    });
    settle(&shell, cx);
    shell.update(cx, |shell, cx| {
        let downloading = flottille_window::version::Shown::of(&json!({
            "latest": "99.0.0",
            "downloading": {"done": 69_700_000, "total": 93_100_000},
        }));
        shell
            .version()
            .update(cx, |section, cx| section.set_shown(downloading, cx))
    });
    until(&shell, cx, "the bar is shown", |cx| {
        cx.update(|window, _| window.try_find("version-bar-1").is_some())
    });
    settle(&shell, cx);

    // A bar at a share draws nothing more: its fill reached it and stays.
    assert_eq!(
        frames_at_rest(&shell, cx),
        (0, 0),
        "(frames drawn, frames asked)"
    );
}

#[gpui_kit::test]
fn the_window_draws_no_frame_at_rest_on_the_new_sessions_settings_with_full_chosen(
    cx: &mut TestAppContext,
) {
    let user = User::with_fake_agent();
    idle_session(&user);
    user.call("provider.set_new_session_mode", json!({"mode": "full"}))
        .unwrap();
    let (shell, cx) = window(&user, cx);
    until(&shell, cx, "the project is known", |cx| {
        shell.read_with(cx, |s, _| !s.snapshot().projects.is_empty())
    });
    cx.update(|window, cx| window.click("settings", cx));
    until(&shell, cx, "the note of Full is shown", |cx| {
        cx.update(|window, _| window.try_find("new-sessions-full-note").is_some())
    });
    settle(&shell, cx);

    assert_eq!(
        frames_at_rest(&shell, cx),
        (0, 0),
        "(frames drawn, frames asked)"
    );
}

/// #1330: Settings with a hub, a machine's About you holding a field of its own (its edge and its
/// mark drawn), then All machines, each at rest once settled.
#[gpui_kit::test]
fn the_window_draws_no_frame_at_rest_on_settings_of_all_machines(cx: &mut TestAppContext) {
    let (_hub, pc, _server) = crate::remote::pc_and_server(User::new());
    pc.user
        .call("about.set", json!({"name": "Samuel"}))
        .unwrap();
    let env = Environment {
        os_release: pc.user.path("os-release"),
        state_home: pc.user.path("state"),
    };
    cx.update(|cx| flottille_window::init_with(env, cx));
    let connect: flottille_window::link::Connect = Arc::new(pc.user.connector());
    let device = Some(flottille_window::device::Device::in_folder(pc.folder()));
    let (shell, cx) =
        cx.add_window_view(|window, cx| Shell::new_polled_with(connect, device, window, cx));
    cx.simulate_resize(size(px(1280.), px(800.)));
    until(&shell, cx, "the server is read", |cx| {
        shell.read_with(cx, |s, cx| {
            s.machines()
                .read(cx)
                .machines()
                .and_then(|read| read.machine("server"))
                .is_some_and(|server| server.online())
        })
    });
    cx.update(|window, cx| window.click("settings", cx));
    until(&shell, cx, "the settings page is shown", |cx| {
        shell.read_with(cx, |s, cx| s.main().read(cx).settings_page().is_some())
    });
    cx.update(|window, cx| window.click("settings-tabs-general", cx));
    until(&shell, cx, "the name is this machine's own", |cx| {
        cx.update(|window, _| window.try_find("about-name-reset").is_some())
    });
    settle(&shell, cx);
    assert_eq!(
        frames_at_rest(&shell, cx),
        (0, 0),
        "a machine's Settings: (frames drawn, frames asked)"
    );

    cx.update(|window, cx| window.click("settings-machine", cx));
    settle(&shell, cx);
    cx.update(|window, cx| window.click("settings-machine-all", cx));
    settle(&shell, cx);
    assert!(cx.update(|window, _| window.try_find("about-title").is_some()));
    assert_eq!(
        frames_at_rest(&shell, cx),
        (0, 0),
        "All machines: (frames drawn, frames asked)"
    );
}

/// #1462: a machine's Settings with a section it changed itself (its mark drawn), at rest once
/// settled.
#[gpui_kit::test]
fn the_window_draws_no_frame_at_rest_on_a_section_a_machine_changed(cx: &mut TestAppContext) {
    let (_hub, pc, _server) = crate::remote::pc_and_server(User::new());
    let signed = crate::remote::signed(
        &pc.device(),
        "rest",
        "pc",
        "settings.share",
        json!({"values": {"sessions.end_inactive_days": "30"}}),
    );
    assert!(pc.raw(&signed)["error"].is_null());
    pc.user.call("sessions.set", json!({"days": 3})).unwrap();
    let env = Environment {
        os_release: pc.user.path("os-release"),
        state_home: pc.user.path("state"),
    };
    cx.update(|cx| flottille_window::init_with(env, cx));
    let connect: flottille_window::link::Connect = Arc::new(pc.user.connector());
    let device = Some(flottille_window::device::Device::in_folder(pc.folder()));
    let (shell, cx) =
        cx.add_window_view(|window, cx| Shell::new_polled_with(connect, device, window, cx));
    cx.simulate_resize(size(px(1280.), px(800.)));
    until(&shell, cx, "the server is read", |cx| {
        shell.read_with(cx, |s, cx| {
            s.machines()
                .read(cx)
                .machines()
                .and_then(|read| read.machine("server"))
                .is_some_and(|server| server.online())
        })
    });
    cx.update(|window, cx| window.click("settings", cx));
    until(&shell, cx, "the settings page is shown", |cx| {
        shell.read_with(cx, |s, cx| s.main().read(cx).settings_page().is_some())
    });
    cx.update(|window, cx| window.click("settings-tabs-agents", cx));
    until(&shell, cx, "the section is this machine's own", |cx| {
        cx.update(|window, _| window.try_find("shared-sessions-reset").is_some())
    });
    settle(&shell, cx);
    assert_eq!(
        frames_at_rest(&shell, cx),
        (0, 0),
        "a section changed here: (frames drawn, frames asked)"
    );
}

/// #1525: a machine's Agents with rules of its own over all machines' (their mark drawn), then All
/// machines with its last sections (Review, the subscriptions, a default said under each
/// value), each at rest once settled.
#[gpui_kit::test]
fn the_window_draws_no_frame_at_rest_on_the_guidance_of_all_machines(cx: &mut TestAppContext) {
    let (_hub, pc, _server) = crate::remote::pc_and_server(User::new());
    let signed = crate::remote::signed(
        &pc.device(),
        "rest-rules",
        "pc",
        "settings.share",
        json!({"values": {"rules": "Small commits, tests first."}}),
    );
    assert!(pc.raw(&signed)["error"].is_null());
    pc.user
        .call("rules.set", json!({"text": "Rules of this machine alone."}))
        .unwrap();
    let env = Environment {
        os_release: pc.user.path("os-release"),
        state_home: pc.user.path("state"),
    };
    cx.update(|cx| flottille_window::init_with(env, cx));
    let connect: flottille_window::link::Connect = Arc::new(pc.user.connector());
    let device = Some(flottille_window::device::Device::in_folder(pc.folder()));
    let (shell, cx) =
        cx.add_window_view(|window, cx| Shell::new_polled_with(connect, device, window, cx));
    cx.simulate_resize(size(px(1280.), px(800.)));
    until(&shell, cx, "the server is read", |cx| {
        shell.read_with(cx, |s, cx| {
            s.machines()
                .read(cx)
                .machines()
                .and_then(|read| read.machine("server"))
                .is_some_and(|server| server.online())
        })
    });
    cx.update(|window, cx| window.click("settings", cx));
    until(&shell, cx, "the settings page is shown", |cx| {
        shell.read_with(cx, |s, cx| s.main().read(cx).settings_page().is_some())
    });
    cx.update(|window, cx| window.click("settings-tabs-agents", cx));
    until(&shell, cx, "the rules are this machine's own", |cx| {
        cx.update(|window, _| window.try_find("shared-rules-reset").is_some())
    });
    settle(&shell, cx);
    assert_eq!(
        frames_at_rest(&shell, cx),
        (0, 0),
        "rules changed here: (frames drawn, frames asked)"
    );

    cx.update(|window, cx| window.click("settings-machine", cx));
    settle(&shell, cx);
    cx.update(|window, cx| window.click("settings-machine-all", cx));
    until(&shell, cx, "All machines' last section is drawn", |cx| {
        cx.update(|window, _| window.try_find("all-appearance-title").is_some())
    });
    settle(&shell, cx);
    assert!(cx.update(|window, _| window.try_find("all-appearance-shade-default").is_some()));
    assert_eq!(
        frames_at_rest(&shell, cx),
        (0, 0),
        "All machines' last sections: (frames drawn, frames asked)"
    );
}

/// #1516: a connection of all machines on Connections' page (its tag drawn), then All machines
/// saying which connection it does not offer, each at rest once settled.
#[gpui_kit::test]
fn the_window_draws_no_frame_at_rest_on_connections_of_all_machines(cx: &mut TestAppContext) {
    let (_hub, pc, _server) = crate::remote::pc_and_server(User::new());
    let shared = json!([{"name": "almanac", "about": "Notes of the team.",
        "url": "https://almanac.invalid/mcp"}]);
    let signed = crate::remote::signed(
        &pc.device(),
        "rest-connections",
        "pc",
        "settings.share",
        json!({"values": {"connections": shared.to_string()}}),
    );
    assert!(pc.raw(&signed)["error"].is_null());
    // The entry's name only: no secret is anywhere in this test.
    pc.user
        .call(
            "connection.add",
            json!({"name": "tracker", "about": "Tickets.", "url": "https://tracker.invalid/mcp",
                "secrets": [{"in": "header", "name": "Authorization", "entry": "tracker-token"}]}),
        )
        .unwrap();
    pc.user
        .call(
            "extension.set",
            json!({"name": "connections", "enabled": true}),
        )
        .unwrap();
    let env = Environment {
        os_release: pc.user.path("os-release"),
        state_home: pc.user.path("state"),
    };
    cx.update(|cx| flottille_window::init_with(env, cx));
    let connect: flottille_window::link::Connect = Arc::new(pc.user.connector());
    let device = Some(flottille_window::device::Device::in_folder(pc.folder()));
    let (shell, cx) =
        cx.add_window_view(|window, cx| Shell::new_polled_with(connect, device, window, cx));
    cx.simulate_resize(size(px(1280.), px(2400.)));
    cx.update(|window, cx| window.click("settings", cx));
    until(&shell, cx, "the settings page is shown", |cx| {
        cx.update(|window, _| window.try_find("settings-tabs-features").is_some())
    });
    settle(&shell, cx);
    cx.update(|window, cx| window.click("settings-tabs-features", cx));
    until(&shell, cx, "Connections is a row", |cx| {
        cx.update(|window, _| window.try_find("features-connections").is_some())
    });
    settle(&shell, cx);
    cx.update(|window, cx| window.click("features-connections", cx));
    until(&shell, cx, "the shared connection says so", |cx| {
        cx.update(|window, _| window.try_find("connection-from-all-almanac").is_some())
    });
    settle(&shell, cx);
    assert_eq!(
        frames_at_rest(&shell, cx),
        (0, 0),
        "Connections: (frames drawn, frames asked)"
    );

    cx.update(|window, cx| window.click("settings-tabs-general", cx));
    settle(&shell, cx);
    cx.update(|window, cx| window.click("settings-machine", cx));
    settle(&shell, cx);
    cx.update(|window, cx| window.click("settings-machine-all", cx));
    until(&shell, cx, "what is not offered is said", |cx| {
        cx.update(|window, _| window.try_find("all-connections-kept").is_some())
    });
    settle(&shell, cx);
    assert_eq!(
        frames_at_rest(&shell, cx),
        (0, 0),
        "All machines: (frames drawn, frames asked)"
    );
}

#[gpui_kit::test]
fn the_window_draws_no_frame_at_rest_on_a_launched_session_with_its_composer(
    cx: &mut TestAppContext,
) {
    // A pilot whose launch of the session `Docs` the user allowed; both end their turns.
    let user = User::with_fake_agent();
    user.fake_script(json!({"turns": [
        {"when": "begin the docs session", "do": [{"mcp": {"tool": "agent_launch",
            "arguments": {"title": "Docs", "brief": "Write the docs", "kind": "led"}}}]},
        {"when": "Write the docs", "do": [{"say": "Started."}]}
    ]}));
    let pilot = idle_session(&user);
    user.call(
        "agent.send",
        json!({"agent": pilot, "message": "begin the docs session"}),
    )
    .unwrap();
    let held = || user.call("approval.list", json!({})).unwrap()["requests"][0]["number"].as_u64();
    eventually("the launch is held", || held().is_some());
    user.call("approval.approve", json!({"number": held().unwrap()}))
        .unwrap();
    let agents = || {
        user.call("agent.list", json!({})).unwrap()["agents"]
            .as_array()
            .unwrap()
            .clone()
    };
    eventually("the launched session exists", || {
        agents().iter().any(|a| a["led_by"] == pilot.as_str())
    });
    let led = agents()
        .into_iter()
        .find(|a| a["led_by"] == pilot.as_str())
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_owned();
    eventually("every agent is idle", || {
        agents().iter().all(|a| a["state"] == "idle")
    });

    let (shell, cx) = window(&user, cx);
    until(&shell, cx, "the pilot is in the tree", |cx| {
        cx.update(|window, _| window.try_find(session_id(&pilot)).is_some())
    });
    settle(&shell, cx);
    cx.update(|window, cx| window.click(session_id(&pilot), cx));
    let row = gpui_kit::ElementId::Name(format!("rail-row-{led}").into());
    until(&shell, cx, "the launched session among its Agents", |cx| {
        let row = row.clone();
        cx.update(move |window, _| window.try_find(row).is_some())
    });
    settle(&shell, cx);
    let click = row.clone();
    cx.update(move |window, cx| window.click(click, cx));
    until(&shell, cx, "its conversation with its composer", |cx| {
        cx.update(|window, _| window.try_find("reply-field").is_some())
    });
    past_the_pulse(&shell, cx);

    assert_eq!(
        frames_at_rest(&shell, cx),
        (0, 0),
        "(frames drawn, frames asked)"
    );
}

#[gpui_kit::test]
fn the_window_draws_no_frame_at_rest_on_a_session_whose_browser_has_two_tabs(
    cx: &mut TestAppContext,
) {
    // The rail's browser, its line and a card per tab (#1801), each with its picture.
    let fake_mcp =
        std::path::Path::new(env!("CARGO_BIN_EXE_flottille")).with_file_name("flottille-fake-mcp");
    let user = User::with_fake_agent().with_fake_playwright(&fake_mcp);
    user.fake_script(json!({"turns": [{"when": "", "do": [{"say": "ready"}]}]}));
    let tool = |name: &str| {
        json!({"name": name, "description": format!("{name} of the browser."),
            "inputSchema": {"type": "object", "properties": {
                "url": {"type": "string"}, "action": {"type": "string"}}}})
    };
    let script = json!({
        "server": {"name": "Playwright", "version": "1.66.0-alpha-2026-11-18"},
        "instructions": "Navigate, then snapshot.",
        "tools": [tool("browser_navigate"), tool("browser_tabs")],
        "pages": {"https://shop.example.com/": {"title": "Delivery · Invented shop"},
            "https://shop.example.com/help": {"title": "Help · Invented shop"}},
    });
    std::fs::write(user.path("browser-script.json"), script.to_string()).unwrap();
    user.call(
        "extension.set",
        json!({"name": "connections", "enabled": true}),
    )
    .unwrap();
    user.call(
        "connection.add",
        json!({"name": "browser", "about": "A browser for the tests.",
            "command": ["playwright-mcp"]}),
    )
    .unwrap();
    user.call(
        "connection.accept",
        json!({"name": "browser", "actions": {"browser_navigate": "passes",
            "browser_tabs": "passes"}}),
    )
    .unwrap();
    let opened = user.received_requests("session/new").len();
    let id = idle_session(&user);
    let (url, authorization) = server_of(&user, opened);
    user.call("agent.mode", json!({"agent": id, "mode": "full"}))
        .unwrap();
    let mcp = Mcp::initialize(&url, &authorization);
    for (action, arguments) in [
        (
            "browser_navigate",
            json!({"url": "https://shop.example.com/"}),
        ),
        (
            "browser_tabs",
            json!({"action": "new", "url": "https://shop.example.com/help"}),
        ),
    ] {
        let answer = mcp.call(
            "conn_browser",
            json!({"action": action, "arguments": arguments}),
        );
        assert!(!answer.error, "{action}: {}", answer.text);
    }
    eventually("the browser's two tabs are pictured", || {
        user.call("connection.browsers", json!({"tree": id}))
            .unwrap()["browsers"][0]["tabs"]
            .as_array()
            .is_some_and(|tabs| {
                tabs.len() == 2 && tabs.iter().all(|tab| tab["picture"].is_string())
            })
    });
    let (shell, cx) = window(&user, cx);
    until(&shell, cx, "the session is in the tree", |cx| {
        cx.update(|window, _| window.try_find(session_id(&id)).is_some())
    });
    cx.update(|window, cx| window.click(session_id(&id), cx));
    until(&shell, cx, "the rail has the two tabs", |cx| {
        cx.update(|window, _| window.try_find("browser-tab-browser/default#2").is_some())
    });
    settle(&shell, cx);

    assert_eq!(
        frames_at_rest(&shell, cx),
        (0, 0),
        "(frames drawn, frames asked)"
    );
}

#[gpui_kit::test]
fn the_window_draws_no_frame_at_rest_on_a_bots_notebook(cx: &mut TestAppContext) {
    let user = User::with_fake_agent();
    idle_session(&user);
    let id =
        user.bot_opened(json!({"name": "Ada", "look": {"colour": "#4f8cf7"}}), true)["bot"]["id"]
            .as_str()
            .unwrap()
            .to_owned();
    let opened = user.received_requests("session/new").len();
    user.call("bot.send", json!({"bot": id, "message": "hello"}))
        .unwrap();
    let (url, authorization) = server_of(&user, opened);
    let written = Mcp::initialize(&url, &authorization).call(
        "notebook",
        json!({"action": "write", "text": "Waiting for the checks of #12."}),
    );
    assert!(!written.error, "{}", written.text);
    eventually("the bot at rest", || {
        user.call("agent.show", json!({"agent": id})).unwrap()["agent"]["state"] == "idle"
    });
    let (shell, cx) = window(&user, cx);
    until(&shell, cx, "the bot's page", |cx| {
        cx.update(|window, _| window.try_find("bot-header").is_some())
    });
    settle(&shell, cx);
    shell.update_in(cx, |s, _, cx| s.open_bot_notebook(&id, cx));
    until(&shell, cx, "the notebook", |cx| {
        cx.update(|window, _| window.try_find("bot-notebook-text").is_some())
    });
    settle(&shell, cx);

    assert_eq!(
        frames_at_rest(&shell, cx),
        (0, 0),
        "(frames drawn, frames asked)"
    );
}

#[gpui_kit::test]
fn the_window_draws_no_frame_at_rest_on_a_bots_memory_open(cx: &mut TestAppContext) {
    let user = User::with_fake_agent();
    idle_session(&user);
    let bot =
        user.bot_opened(json!({"name": "Ada", "look": {"colour": "#4f8cf7"}}), true)["bot"]["id"]
            .as_str()
            .unwrap()
            .to_owned();
    let id = user
        .call(
            "memory.write",
            json!({"scope": "bot", "bot": bot, "type": "memo",
                "title": "Report to the user in three lines"}),
        )
        .unwrap()["entry"]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let (shell, cx) = window(&user, cx);
    until(&shell, cx, "the bot's page", |cx| {
        cx.update(|window, _| window.try_find("bot-header").is_some())
    });
    settle(&shell, cx);
    for button in [
        flottille_window::bots::bot_menu_id(),
        flottille_window::bots::bot_memory_entry_id(),
    ] {
        cx.update(|window, cx| window.click(button, cx));
        settle(&shell, cx);
    }
    let row = format!("memory-entry-{id}");
    until(&shell, cx, "its entry in its memory", |cx| {
        cx.update(|window, _| window.try_find(row.clone()).is_some())
    });
    settle(&shell, cx);
    past_the_pulse(&shell, cx);

    assert_eq!(
        frames_at_rest(&shell, cx),
        (0, 0),
        "(frames drawn, frames asked)"
    );
}

/// A bot with a face, in the project of `idle_session`, whose "hello" holds its turn until the
/// file `release` is in the fake agent's folder: its id.
fn face_bot(user: &User, opens: bool) -> String {
    user.fake_script(json!({"turns": [
        // It answers the user with `tell` (#2048): no reminder wakes it again.
        {"when": "hello", "do": [{"say": "Reading."}, {"hold": "release"},
            {"mcp": {"tool": "tell", "arguments": {"text": "Done."}}}, {"say": "Done."}]},
        {"when": "ship it", "do": [
            {"mcp": {"tool": "ask", "arguments": {"question": "Merge the export pull request now?"}}},
            {"say": "Asked."}]}
    ]}));
    user.bot_opened(
        json!({"name": "Ada", "look": {"face": {"head": "dome", "colour": "blue"}},
            "mode": "full"}),
        opens,
    )["bot"]["id"]
        .as_str()
        .unwrap()
        .to_owned()
}

/// How many times the shell and the pages shown, a session's and its bot's under it, were rendered.
fn shell_and_page_renders(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> (usize, usize) {
    shell.read_with(cx, |shell, cx| {
        let main = shell.main().read(cx);
        let pages = main.session_page().into_iter().chain(main.under_page());
        let pages = pages.map(|page| page.read(cx).renders()).sum();
        (shell.renders(), pages)
    })
}

/// Lets the page come and what the daemon answers late arrive, with a bot's face on it, which is
/// never quiet for long (`settle` waits for no frame at all): past the pulse of a wait, steps of
/// the window's clock until the shell (and the page, with `page`) was not rendered for two seconds
/// of it and one second of real time, which the daemon answers in. It waits only as long as they
/// come.
fn the_page_comes(shell: &Entity<Shell>, page: bool, cx: &mut VisualTestContext) {
    let watched = |cx: &mut VisualTestContext| {
        let (shell, shown) = shell_and_page_renders(shell, cx);
        (shell, if page { shown } else { 0 })
    };
    step(shell, PULSE_SPAN, cx);
    let began = Instant::now();
    let (mut last, mut quiet, mut since) = (watched(cx), 0, Instant::now());
    while quiet < 125 || since.elapsed() < Duration::from_secs(1) {
        assert!(
            began.elapsed() < Duration::from_secs(30),
            "the shell or the page never stopped rendering"
        );
        step(shell, Duration::from_millis(16), cx);
        std::thread::sleep(Duration::from_millis(2));
        let now = watched(cx);
        if now == last {
            quiet += 1;
        } else {
            (quiet, since) = (0, Instant::now());
        }
        last = now;
    }
}

/// Ten seconds of a window at rest but for the bot's faces `faces` (their element ids), which
/// live (#2047, #2381): a frame is drawn only while one of them moves (a blink, an act), on the
/// window's clock (#2426), so that about each one draws a face again; awake, each moves about a third of the time, so there are
/// steps with none; and neither the shell nor the page is rendered for them, its messages
/// included (`text_scope.rs`): each face redraws itself alone.
fn only_the_faces_frames(shell: &Entity<Shell>, faces: &[String], cx: &mut VisualTestContext) {
    use flottille_window::face::seen::seen;
    let built = || -> f32 {
        faces
            .iter()
            .filter_map(|face| seen(format!("{face}-builds")))
            .sum()
    };
    let (before, first) = (shell_and_page_renders(shell, cx), built());
    let mut rendered = Vec::new();
    cx.update(|window, _| window.reset_layout_stats());
    for i in 0..625 {
        step(shell, Duration::from_millis(16), cx);
        let now = shell_and_page_renders(shell, cx);
        if now != rendered.last().map_or(before, |&(_, r)| r) {
            rendered.push((i, now));
        }
    }
    let total = cx.update(|window, _| window.layout_stats().frames) as usize;
    let moved = (built() - first) as usize;
    assert!(moved > 10, "the faces live: {moved}");
    // Thirty ticks a second at most.
    assert!(
        total * 2 <= moved * 3 && total < 300 * 9 / 10,
        "{total} frames for {moved} moves of the faces"
    );
    let after = shell_and_page_renders(shell, cx);
    assert_eq!(
        after.0, before.0,
        "the shell is not rendered again for a face: rendered at {rendered:?}"
    );
    assert_eq!(after.1, before.1, "nor the page: rendered at {rendered:?}");
}

#[gpui_kit::test]
fn a_face_bot_s_session_at_rest_is_drawn_for_the_face_under_it_alone(cx: &mut TestAppContext) {
    let user = User::with_fake_agent();
    idle_session(&user);
    let bot = face_bot(&user, false);
    let opened = user.received_requests("session/new").len();
    // Its session launched while its turn holds: its row is drawn with the bot working.
    user.call("bot.send", json!({"bot": bot, "message": "hello"}))
        .unwrap();
    let (url, authorization) = server_of(&user, opened);
    let mcp = Mcp::initialize(&url, &authorization);
    let added = mcp.call(
        "bot_task",
        json!({"action": "add", "title": "Fix the login"}),
    );
    assert!(!added.error, "{}", added.text);
    let task: u64 = added.text["Task ".len()..]
        .split_whitespace()
        .next()
        .unwrap()
        .parse()
        .unwrap();
    let launched = mcp.call(
        "agent_launch",
        json!({"kind": "led", "task": task, "title": "Login", "brief": "Fix the login."}),
    );
    assert!(!launched.error, "{}", launched.text);
    let id = user.call("agent.list", json!({})).unwrap()["agents"]
        .as_array()
        .unwrap()
        .iter()
        .find(|agent| agent["title"] == "Login")
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let (shell, cx) = window(&user, cx);
    // Its work at the right of its talk.
    cx.simulate_resize(size(px(1400.), px(800.)));
    // Its row is in the page of its bot.
    let row = flottille_window::bots::bot_row_id(&bot);
    until(&shell, cx, "its bot's line", |cx| {
        cx.update(|window, _| window.try_find(row.clone()).is_some())
    });
    the_page_comes(&shell, false, cx);
    cx.update(|window, cx| window.click(row, cx));
    until(&shell, cx, "its session's row", |cx| {
        cx.update(|window, _| window.try_find(session_id(&id)).is_some())
    });
    the_page_comes(&shell, false, cx);
    cx.update(|window, cx| window.click(session_id(&id), cx));

    // Its turn ends: the bot rests, and the face on the row is awake.
    std::fs::write(user.path("fake").join("release"), "").unwrap();
    // Its turn ended, not only its answer told: what it tells comes before the turn's end.
    eventually("the bot's turn over", || {
        let shown = user.call("agent.show", json!({"agent": bot})).unwrap();
        shown["agent"]["state"] == "idle"
            && shown["events"]
                .as_array()
                .is_some_and(|events| events.iter().any(|e| e["name"] == "agent.turn_ended"))
    });
    eventually("the bot at rest", || {
        user.call("bot.list", json!({})).unwrap()["bots"][0]["state"] == "at_rest"
    });
    // The user saw what it told: its face is awake, and no longer calls for them.
    eventually("the bot awake", || {
        user.call("notifications.read", json!({"session": bot}))
            .unwrap();
        user.call("bot.list", json!({})).unwrap()["bots"][0]["expression"] == "awake"
    });
    the_page_comes(&shell, false, cx);
    cx.update(|window, _| window.activate_window());
    the_page_comes(&shell, false, cx);

    // Its face in the sidebar's Bots is a picture (#2681); the one beside its field lives, under the
    // session's panel (#2685).
    only_the_faces_frames(&shell, &[format!("bot-page-face-{bot}")], cx);
}

#[gpui_kit::test]
fn a_face_bots_page_at_rest_renders_neither_shell_nor_page_across_its_blinks(
    cx: &mut TestAppContext,
) {
    let user = User::with_fake_agent();
    idle_session(&user);
    let bot = face_bot(&user, true);
    let (shell, cx) = window(&user, cx);
    let face = flottille_window::bots::page_face_id(&bot);
    until(&shell, cx, "its page and its face", |cx| {
        cx.update(|window, _| window.try_find(face.clone()).is_some())
    });
    the_page_comes(&shell, true, cx);
    cx.update(|window, _| window.activate_window());
    the_page_comes(&shell, true, cx);

    // Its face beside its field, awake; the one of its row is a picture (#2681).
    only_the_faces_frames(&shell, &[format!("bot-page-face-{bot}")], cx);
}

#[gpui_kit::test]
fn a_face_s_frame_renders_neither_the_shell_nor_the_dialog_while_one_is_open(
    cx: &mut TestAppContext,
) {
    const DIALOG: &str = "vault-modal";
    let user = User::with_fake_agent();
    idle_session(&user);
    let bot = face_bot(&user, true);
    let (shell, cx) = window(&user, cx);
    let face = flottille_window::bots::page_face_id(&bot);
    until(&shell, cx, "its page and its face", |cx| {
        cx.update(|window, _| window.try_find(face.clone()).is_some())
    });
    the_page_comes(&shell, true, cx);
    cx.update(|window, _| window.activate_window());
    the_page_comes(&shell, true, cx);
    // Any dialog: this one has no face of its own.
    let entry = flottille_window::vault::VaultEntry {
        name: "notes-key".to_owned(),
        ..Default::default()
    };
    shell.update_in(cx, |shell, window, cx| {
        shell.add_asked_vault_entry(
            entry,
            "to read the notes".to_owned(),
            None,
            None,
            window,
            cx,
        )
    });
    until(&shell, cx, "the form is drawn", |cx| {
        cx.update(|window, _| window.try_find(DIALOG).is_some_and(|f| f.visible()))
    });
    // No caret blinks in its first field.
    cx.update(|window, cx| window.blur(cx));
    // Its entrance, and what the daemon answers to it: never quiet while the shell is rendered for
    // the faces, so a while and not a wait.
    for _ in 0..200 {
        step(&shell, Duration::from_millis(16), cx);
        std::thread::sleep(Duration::from_millis(5));
    }

    let draws = |cx: &mut VisualTestContext| {
        shell.read_with(cx, |shell, cx| shell.dialog_draws(DIALOG, cx))
    };
    let before = draws(cx);
    assert!(before > 0, "the dialog is counted");
    only_the_faces_frames(&shell, &[format!("bot-page-face-{bot}")], cx);
    assert_eq!(draws(cx), before, "nor the dialog");
}

#[gpui_kit::test]
fn a_face_bots_page_is_drawn_again_only_for_its_faces_moves(cx: &mut TestAppContext) {
    let user = User::with_fake_agent();
    idle_session(&user);
    let bot = face_bot(&user, true);
    // Its question waits, its turn over: the page at rest but for its face, asking, which
    // blinks and glances.
    user.call("bot.send", json!({"bot": bot, "message": "ship it"}))
        .unwrap();
    let (shell, cx) = window(&user, cx);
    let face = flottille_window::bots::page_face_id(&bot);
    until(&shell, cx, "its face asking", |cx| {
        cx.update(|window, _| {
            window
                .try_find(face.clone())
                .and_then(|found| found.label().map(str::to_owned))
        })
        .as_deref()
            == Some("Asking a question")
    });
    for _ in 0..300 {
        step(&shell, Duration::from_millis(16), cx);
        std::thread::sleep(Duration::from_millis(2));
    }
    // The wait's pulse is over: what moves after is the face.
    step(&shell, PULSE_SPAN, cx);
    for _ in 0..60 {
        step(&shell, Duration::from_millis(16), cx);
    }

    let renders = |cx: &mut VisualTestContext| {
        shell.read_with(cx, |shell, cx| {
            let page = shell
                .main()
                .read(cx)
                .session_page()
                .map(|page| page.read(cx).renders());
            (shell.renders(), page.unwrap_or(0))
        })
    };
    let before = renders(cx);
    cx.update(|window, _| window.reset_layout_stats());
    for _ in 0..625 {
        step(&shell, Duration::from_millis(16), cx);
    }
    let drawn = cx.update(|window, _| window.layout_stats().frames) as usize;
    let after = renders(cx);
    // What share of the ticks a still face is drawn on is its own scenarios' (`window_face`):
    // here, what those frames redraw.
    assert!(drawn > 0, "the face moves now and then");
    assert_eq!(after.0, before.0, "the shell is not rendered again");
    assert!(
        after.1 - before.1 <= drawn + 1,
        "the page only for the face's frames: {} renders for {drawn} frames",
        after.1 - before.1
    );
}

#[gpui_kit::test]
fn a_bots_page_at_rest_asks_for_no_frame_wherever_its_work_stands(cx: &mut TestAppContext) {
    let user = User::with_fake_agent();
    idle_session(&user);
    user.bot_opened(json!({"name": "Ada", "look": {"colour": "#4f8cf7"}}), true);
    // More than its page lists beside the talk.
    for n in 1..=6 {
        let asked = json!({"agent": "Ada", "minutes": n * 2880, "why": "Call Maya. Then Noor."});
        user.call("wake.add", asked).unwrap();
    }
    let (shell, cx) = window(&user, cx);
    until(&shell, cx, "the bot's page", |cx| {
        cx.update(|window, _| window.try_find("bot-header").is_some())
    });
    // At the right of its talk, over it, and in its bubble, open.
    for (place, wide, high) in [
        ("beside", 1440., 900.),
        ("over", 1240., 1300.),
        ("bubble", 1240., 900.),
    ] {
        cx.simulate_resize(size(px(wide), px(high)));
        settle(&shell, cx);
        if place == "bubble" {
            cx.update(|window, cx| {
                window.click(flottille_window::bots::rail_toggle_id(), cx);
            });
            settle(&shell, cx);
        }
        let shown = cx.update(|window, _| window.try_find("rail-tasks-heading").is_some());
        assert!(shown, "its work is in sight, {place}");
        let more = cx.update(|window, _| window.try_find(flottille_window::coming::MORE).is_some());
        assert!(more, "what is coming too, {place}");
        assert_eq!(
            frames_at_rest(&shell, cx),
            (0, 0),
            "(frames drawn, frames asked) {place}"
        );
    }
}

/// Two pages at once (#2685), beside each other then one over the other.
#[gpui_kit::test]
fn a_session_over_its_bot_s_page_at_rest_asks_for_no_frame(cx: &mut TestAppContext) {
    let user = User::with_fake_agent();
    idle_session(&user);
    let made = json!({"name": "Ada", "look": {"colour": "#4f8cf7"}, "mode": "full"});
    let bot = user.bot_opened(made, true)["bot"]["id"].clone();
    let opened = user.received_requests("session/new").len();
    user.call("bot.send", json!({"bot": bot, "message": "hello"}))
        .unwrap();
    let (url, authorization) = server_of(&user, opened);
    let mcp = Mcp::initialize(&url, &authorization);
    let added = mcp.call("bot_task", json!({"action": "add", "title": "Login"}));
    assert!(!added.error, "{}", added.text);
    let session = led_by_bot(&user, &mcp, "Login");
    eventually("both at rest", || {
        [bot.as_str().unwrap(), &session].iter().all(|agent| {
            let shown = user.call("agent.show", json!({"agent": agent})).unwrap();
            shown["agent"]["state"] == "idle"
        })
    });
    let (shell, cx) = window(&user, cx);
    until(&shell, cx, "the bot's page", |cx| {
        let known = shell.read_with(cx, |shell, _| shell.session(&session).is_some());
        known && cx.update(|window, _| window.try_find("bot-header").is_some())
    });
    shell.update_in(cx, |shell, window, cx| {
        shell.show_session(&session, window, cx)
    });
    for (place, wide) in [("beside", 1920.), ("over", 1440.)] {
        cx.simulate_resize(size(px(wide), px(900.)));
        settle(&shell, cx);
        let (panel, under) = cx
            .update(|window, _| {
                ["session-panel", "session-under"].map(|id| window.find(id).bounds())
            })
            .into();
        assert_eq!(panel.left() < under.right(), place == "over", "{place}");
        assert_eq!(
            frames_at_rest(&shell, cx),
            (0, 0),
            "(frames drawn, frames asked) {place}"
        );
    }
    // All its sessions, in the same place (#2689).
    shell.update_in(cx, |shell, window, cx| {
        shell.open_bot_sessions(bot.as_str().unwrap(), window, cx)
    });
    let line = flottille_window::bots::all_sessions::line_id(&session);
    until(&shell, cx, "all its sessions", |cx| {
        cx.update(|window, _| window.try_find(line.clone()).is_some())
    });
    settle(&shell, cx);
    assert_eq!(
        frames_at_rest(&shell, cx),
        (0, 0),
        "(frames drawn, frames asked) all its sessions"
    );
}

/// The session `title` a bot launches for its first task: its id.
fn led_by_bot(user: &User, mcp: &Mcp, title: &str) -> String {
    let asked = json!({"kind": "led", "task": 1, "title": title, "brief": "Say it."});
    let answer = mcp.call("agent_launch", asked);
    assert!(!answer.error, "{}", answer.text);
    let listed = user.call("agent.list", json!({})).unwrap();
    let agents = listed["agents"].as_array().unwrap();
    let found = agents.iter().find(|agent| agent["title"] == title).unwrap();
    found["id"].as_str().unwrap().to_owned()
}
