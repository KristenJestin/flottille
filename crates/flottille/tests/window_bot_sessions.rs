//! The sessions a bot launches, in the window (`docs/bots.md`, "The sessions it launches"): a
//! real session with the same page as any, in the sidebar, nothing on its row saying who launched
//! it (#2042); the bot's row counts those that are open. Nothing in its header says who leads it,
//! and its menu has no Detach. On GPUI's test platform in front of a real daemon whose
//! agents are the fake ACP agent, with a throwaway user. No window opens on a screen.

use crate::common;

use std::sync::Arc;
use std::time::{Duration, Instant};

use common::User;
use common::mcp::{Mcp, server_of};
use flottille_window::Shell;
use flottille_window::conversation::Block;
use flottille_window::tree::{session_detach_id, session_id, session_pin_id};
use gpui_kit::test::{ClickOptions, TestQueryExt as _, TestWindowExt};
use gpui_kit::{Entity, MouseButton, TestAppContext, VisualTestContext, point, px, size};
use serde_json::json;

fn user() -> User {
    let user = User::with_fake_agent();
    user.fake_script(json!({"turns": [
        {"when": "Fix the login.", "do": [{"say": "On it."}]},
        {"when": "Keep at it.", "do": [{"hold": "release"}, {"say": "Done."}]}
    ]}));
    std::fs::write(user.path("os-release"), "NAME=Test\nID=test\n").unwrap();
    let folder = user.path("work/app");
    user.git_init(&folder);
    std::fs::write(folder.join("README.md"), "app\n").unwrap();
    user.git(&folder, &["add", "README.md"]);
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

/// The bot Ada, in Full, once it answered its first message: its id and its MCP
/// session.
fn bot(user: &User) -> (String, Mcp) {
    bot_made(
        user,
        json!({"name": "Ada", "look": {"colour": "#4f8cf7"}, "mode": "full"}),
    )
}

/// The bot `made` asks for, once it answered its first message: its id and its MCP session.
fn bot_made(user: &User, made: serde_json::Value) -> (String, Mcp) {
    let made = user.call("bot.create", made).unwrap();
    let id = made["bot"]["id"].as_str().unwrap().to_owned();
    let opened = user.received_requests("session/new").len();
    user.call("bot.send", json!({"bot": id, "message": "hello"}))
        .unwrap();
    let (url, authorization) = server_of(user, opened);
    eventually("the bot's answer", || {
        user.call("agent.show", json!({"agent": id})).unwrap()["agent"]["state"] == "idle"
    });
    (id, Mcp::initialize(&url, &authorization))
}

/// The session "Login" the bot launches and leads, its first turn ended: its id.
fn launched(user: &User, mcp: &Mcp) -> String {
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
    let answer = mcp.call(
        "agent_launch",
        json!({"kind": "led", "task": task, "title": "Login", "brief": "Fix the login."}),
    );
    assert!(!answer.error, "{}", answer.text);
    let id = user.call("agent.list", json!({})).unwrap()["agents"]
        .as_array()
        .unwrap()
        .iter()
        .find(|agent| agent["title"] == "Login")
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_owned();
    eventually("its first turn", || {
        user.call("agent.show", json!({"agent": id})).unwrap()["agent"]["state"] == "idle"
    });
    id
}

fn window<'a>(
    user: &User,
    cx: &'a mut TestAppContext,
) -> (Entity<Shell>, &'a mut VisualTestContext) {
    let env = gpui_design_system::omarchy::Environment {
        os_release: user.path("os-release"),
        state_home: user.path("state"),
    };
    cx.update(|cx| flottille_window::init_with(env, cx));
    let connect: flottille_window::link::Connect = Arc::new(user.connector());
    let (shell, cx) = cx.add_window_view(|window, cx| Shell::new_polled(connect, window, cx));
    cx.simulate_resize(size(px(1280.), px(1600.)));
    (shell, cx)
}

fn step(shell: &Entity<Shell>, cx: &mut VisualTestContext) {
    shell.update_in(cx, |shell, window, cx| shell.poll(window, cx));
    cx.executor().advance_clock(Duration::from_millis(16));
    cx.run_until_parked();
    cx.update(|window, cx| window.simulate_next_frame(cx));
    cx.run_until_parked();
}

fn until(
    shell: &Entity<Shell>,
    cx: &mut VisualTestContext,
    what: &str,
    check: impl Fn(&mut VisualTestContext) -> bool,
) {
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        step(shell, cx);
        if check(cx) {
            return;
        }
        assert!(Instant::now() < deadline, "{what} never happened");
        std::thread::sleep(Duration::from_millis(25));
    }
}

fn settle(shell: &Entity<Shell>, cx: &mut VisualTestContext) {
    for _ in 0..40 {
        step(shell, cx);
    }
}

fn present(cx: &mut VisualTestContext, id: impl Into<gpui_kit::ElementId>) -> bool {
    let id = id.into();
    cx.update(|window, _| window.try_find(id).is_some())
}

fn height(cx: &mut VisualTestContext, id: impl Into<gpui_kit::ElementId>) -> f32 {
    let id = id.into();
    cx.update(|window, _| {
        window
            .try_find(id)
            .map_or(0., |found| f32::from(found.bounds().size.height))
    })
}

fn label(cx: &mut VisualTestContext, id: impl Into<gpui_kit::ElementId>) -> Option<String> {
    let id = id.into();
    cx.update(|window, _| {
        window
            .try_find(id)
            .and_then(|found| found.label().map(str::to_owned))
    })
}

/// Opens the page of the bot `id`, whose rail lists the sessions it launched.
fn on_its_page(shell: &Entity<Shell>, id: &str, cx: &mut VisualTestContext) {
    let row = flottille_window::bots::bot_row_id(id);
    until(shell, cx, "its line", |cx| present(cx, row.clone()));
    settle(shell, cx);
    cx.update(|window, cx| window.click(row, cx));
}

#[gpui_kit::test]
fn a_row_of_a_session_a_bot_launched_has_no_avatar(cx: &mut TestAppContext) {
    let user = user();
    let (shell, cx) = window(&user, cx);
    let (ada, mcp) = bot(&user);

    let session = launched(&user, &mcp);

    on_its_page(&shell, &ada, cx);
    until(&shell, cx, "its row", |cx| {
        present(cx, session_id(&session))
    });
    settle(&shell, cx);
    assert!(!present(cx, format!("session-bot-{session}")), "no avatar");
}

#[gpui_kit::test]
fn a_bot_whose_machine_says_none_of_its_words_counts_its_open_sessions_on_its_row(
    cx: &mut TestAppContext,
) {
    let user = user();
    let (bot, mcp) = bot(&user);
    let session = launched(&user, &mcp);
    let (shell, cx) = window(&user, cx);
    until(&shell, cx, "the session is known", |cx| {
        present(cx, flottille_window::bots::bot_row_id(&bot))
            && shell.read_with(cx, |s, _| s.snapshot().session(&session).is_some())
    });
    settle(&shell, cx);
    let line = flottille_window::bots::bot_row_line_id(&bot);
    let block = gpui_kit::ElementId::Name(format!("bot-row-line-block-{bot}").into());
    // As a machine of before 0.8 lists it, with no last words.
    let mut read = shell.read_with(cx, |s, _| s.snapshot().clone());
    read.bots[0].last = None;
    let mut ended = read.clone();
    ended.sessions.retain(|s| s.id != session);
    let shows = |read, cx: &mut VisualTestContext| {
        shell.read_with(cx, |s, _| {
            s.send_update(flottille_window::link::Update::Snapshot(read, 0))
        })
    };

    shows(read, cx);
    until(&shell, cx, "a session counted", |cx| {
        label(cx, line.clone()).as_deref() == Some("1 session")
    });
    settle(&shell, cx);
    let full = height(cx, block.clone());
    assert!(full > 0.);

    // The line folds away with the last.
    shows(ended, cx);
    let mut heights = Vec::new();
    for _ in 0..60 {
        step(&shell, cx);
        heights.push(height(cx, block.clone()));
    }
    assert!(
        heights.iter().any(|h| *h > 0. && *h < full),
        "it folds away: {heights:?}"
    );
    assert!(!present(cx, line), "none open");
}

#[gpui_kit::test]
fn a_bot_whose_request_waits_after_its_turn_asks_in_its_row_header_and_switcher(
    cx: &mut TestAppContext,
) {
    let user = user();
    let (bot, mcp) = bot_made(
        &user,
        json!({"name": "Ada", "look": {"face": {"head": "dome", "colour": "teal"}},
            "mode": "ask"}),
    );
    user.left_on(&bot);
    let (shell, cx) = window(&user, cx);
    let faces = [
        flottille_window::bots::row_face_id(&bot),
        flottille_window::bots::page_face_id(&bot),
    ];
    let both = |cx: &mut VisualTestContext, said: &str| {
        faces
            .iter()
            .all(|face| label(cx, face.clone()).as_deref() == Some(said))
    };
    until(&shell, cx, "its faces awake", |cx| both(cx, "Awake"));

    // In Ask, its launch is held for the user, its turn long over: its faces ask.
    let added = mcp.call(
        "bot_task",
        json!({"action": "add", "title": "Fix the login"}),
    );
    let task: u64 = added.text["Task ".len()..]
        .split_whitespace()
        .next()
        .unwrap()
        .parse()
        .unwrap();
    let held = mcp.call(
        "agent_launch",
        json!({"kind": "led", "task": task, "title": "Login", "brief": "Fix the login."}),
    );
    assert!(held.text.starts_with("Waiting for"), "{}", held.text);
    until(&shell, cx, "its faces asking", |cx| {
        both(cx, "Asking a question")
    });
    // The switcher's avatar draws the bot as the daemon says it: asking.
    let said = shell.read_with(cx, |shell, _| {
        shell
            .snapshot()
            .bot(&bot)
            .and_then(|bot| bot.expression.clone())
    });
    assert_eq!(said.as_deref(), Some("asking"));
    assert_eq!(
        user.call("bot.show", json!({"bot": bot})).unwrap()["bot"]["state"],
        "at_rest"
    );
}

#[gpui_kit::test]
fn a_bot_at_rest_while_a_session_it_launched_works_shows_busy(cx: &mut TestAppContext) {
    let user = user();
    let (bot, mcp) = bot(&user);
    user.call(
        "bot.set",
        json!({"bot": bot, "look": {"face": {"head": "dome", "colour": "teal"}}}),
    )
    .unwrap();
    user.left_on(&bot);
    let session = launched(&user, &mcp);
    let (shell, cx) = window(&user, cx);
    // Its row's face and its page's, which opens at start.
    let faces = [
        flottille_window::bots::row_face_id(&bot),
        flottille_window::bots::page_face_id(&bot),
    ];
    let both = |cx: &mut VisualTestContext, said: &str| {
        faces
            .iter()
            .all(|face| label(cx, face.clone()).as_deref() == Some(said))
    };
    until(&shell, cx, "its faces awake", |cx| both(cx, "Awake"));

    // The session it launched works, the bot at rest: its faces wait, as the daemon says it to every client.
    user.call(
        "agent.send",
        json!({"agent": session, "message": "Keep at it."}),
    )
    .unwrap();
    until(&shell, cx, "its faces waiting", |cx| {
        both(cx, "Waiting for its sessions")
    });
    let shown = user.call("bot.show", json!({"bot": bot})).unwrap();
    assert_eq!(shown["bot"]["state"], "at_rest");
    assert_eq!(shown["bot"]["expression"], "waiting");

    std::fs::write(user.path("fake").join("release"), "").unwrap();
    until(&shell, cx, "its faces awake again", |cx| both(cx, "Awake"));
}

#[gpui_kit::test]
fn a_bot_s_session_page_says_nothing_of_who_leads_it_and_its_menu_has_no_detach(
    cx: &mut TestAppContext,
) {
    let user = user();
    let (ada, mcp) = bot(&user);
    let session = launched(&user, &mcp);
    let (shell, cx) = window(&user, cx);
    on_its_page(&shell, &ada, cx);
    until(&shell, cx, "its row", |cx| {
        present(cx, session_id(&session))
    });
    settle(&shell, cx);

    cx.update(|window, cx| window.click(session_id(&session), cx));
    until(&shell, cx, "its page", |cx| {
        shell.read_with(cx, |s, cx| {
            s.main()
                .read(cx)
                .session_page()
                .is_some_and(|page| page.read(cx).id() == session)
        })
    });
    settle(&shell, cx);
    assert!(!present(cx, "session-led-by"));
    assert!(!present(cx, "session-started-by"));
    assert!(!present(cx, "session-led-note"));

    // Its row is in its bot's page.
    on_its_page(&shell, &ada, cx);
    until(&shell, cx, "its row", |cx| {
        present(cx, session_id(&session))
    });
    settle(&shell, cx);
    cx.update(|window, cx| {
        window.click_with_options(
            session_id(&session),
            ClickOptions::new()
                .with_button(MouseButton::Right)
                .with_offset(point(px(40.), px(10.))),
            cx,
        )
    });
    settle(&shell, cx);
    assert!(present(cx, session_pin_id(&session)), "the menu is open");
    assert!(!present(cx, session_detach_id(&session)));
}
#[gpui_kit::test]
fn the_bot_s_message_in_its_session_reads_from_the_bot(cx: &mut TestAppContext) {
    let user = user();
    let (ada, mcp) = bot(&user);
    let session = launched(&user, &mcp);
    let sent = mcp.call(
        "session_send",
        json!({"session": session, "text": "Use the new token store."}),
    );
    assert!(!sent.error, "{}", sent.text);
    let (shell, cx) = window(&user, cx);
    on_its_page(&shell, &ada, cx);
    until(&shell, cx, "its row", |cx| {
        present(cx, session_id(&session))
    });
    settle(&shell, cx);
    cx.update(|window, cx| window.click(session_id(&session), cx));

    let relayed = |cx: &mut VisualTestContext| {
        shell.read_with(cx, |s, cx| {
            s.main().read(cx).session_page().and_then(|page| {
                page.read(cx)
                    .conversation()
                    .read(cx)
                    .blocks()
                    .iter()
                    .position(|b| matches!(b, Block::Relayed { sent: false, .. }))
            })
        })
    };
    until(&shell, cx, "the bot's message on its page", |cx| {
        relayed(cx).is_some()
    });
    settle(&shell, cx);
    let at = relayed(cx).unwrap();
    assert_eq!(
        label(cx, format!("row-{at}-relayed-from")).as_deref(),
        Some("from Ada")
    );
}

#[gpui_kit::test]
fn a_users_session_attached_to_a_bot_s_task_says_in_one_line_that_the_bot_leads_it_and_when_it_is_back(
    cx: &mut TestAppContext,
) {
    let user = user();
    let (_, mcp) = bot(&user);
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
    let session = user
        .call(
            "agent.run",
            json!({"project": "app", "message": "Fix the login."}),
        )
        .unwrap()["agent"]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    eventually("its first turn", || {
        user.call("agent.show", json!({"agent": session})).unwrap()["agent"]["state"] == "idle"
    });
    let (shell, cx) = window(&user, cx);
    until(&shell, cx, "its row", |cx| {
        present(cx, session_id(&session))
    });
    cx.update(|window, cx| window.click(session_id(&session), cx));
    settle(&shell, cx);

    let attached = mcp.call(
        "bot_task",
        json!({"action": "attach", "task": task, "sessions": [session]}),
    );
    assert!(!attached.error, "{}", attached.text);

    let line = "This session is the child of Ada now, for its task \"Fix the login\": its reports and \
        questions go to Ada.";
    until(&shell, cx, "the line saying the bot leads it", |cx| {
        cx.update(|window, _| window.try_find_by_label(line).is_some())
    });

    let detached = mcp.call(
        "bot_task",
        json!({"action": "detach", "task": task, "sessions": [session]}),
    );
    assert!(!detached.error, "{}", detached.text);

    until(&shell, cx, "the line saying it is back", |cx| {
        cx.update(|window, _| {
            window
                .try_find_by_label(
                    "This session is no longer the child of Ada: it is the user's again.",
                )
                .is_some()
        })
    });
}

/// #2691: Ctrl K tells the session of a bot from one of the user's by the bot, its face and its
/// name.
#[gpui_kit::test]
fn a_bot_s_session_is_found_with_its_bot_s_face_and_name(cx: &mut TestAppContext) {
    let user = user();
    let (_, mcp) = bot(&user);
    let session = launched(&user, &mcp);
    let (shell, cx) = window(&user, cx);
    until(&shell, cx, "the session is known", |cx| {
        shell.read_with(cx, |shell, _| {
            let read = shell.snapshot();
            read.sessions.iter().any(|known| known.id == session) && !read.bots.is_empty()
        })
    });
    settle(&shell, cx);
    cx.simulate_keystrokes("ctrl-k");
    settle(&shell, cx);
    // Its bot's name finds it, as its title does.
    cx.simulate_input("ada");
    settle(&shell, cx);
    let key = flottille_window::shell::switcher::session_key(&session);
    assert_eq!(
        label(cx, format!("switcher-row-{key}-line")).as_deref(),
        Some("Ada · app")
    );
    assert!(present(cx, format!("switcher-face-{key}")));
}
