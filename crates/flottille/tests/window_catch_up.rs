//! The window catches a conversation up after the daemon restarts (#2103): a page open while the
//! daemon is killed and started again shows what was said meanwhile, without being opened again.
//! On GPUI's test platform in front of a real daemon whose agent is the fake ACP agent, with a
//! throwaway user. No window opens on a screen.

use crate::common;

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use common::User;
use flottille_window::Shell;
use flottille_window::conversation::Block;
use flottille_window::session::SessionPage;
use flottille_window::shell::{RECONNECTING, Selection};
use gpui_kit::test::TestWindowExt;
use gpui_kit::{Entity, TestAppContext, VisualTestContext, px, size};
use serde_json::json;

const HELLO: &str = "Hello, I am Ada.";
const AGAIN: &str = "Still here after the restart.";
/// What a session says, before the restart and after it.
const STARTED: &str = "Started the work.";
const GONE_ON: &str = "Went on with the work.";

fn user() -> User {
    user_of(User::with_fake_agent())
}

/// `user`, its project and the fake agent's script: what starts its daemon.
fn user_of(user: User) -> User {
    user.fake_script(json!({"turns": [
        {"when": "hello", "do": [
            {"mcp": {"tool": "tell", "arguments": {"text": HELLO}}},
            {"say": "Greeted the user."}]},
        {"when": "again", "do": [
            {"mcp": {"tool": "tell", "arguments": {"text": AGAIN}}},
            {"say": "Answered the user."}]},
        {"when": "start the work", "do": [{"say": STARTED}]},
        {"when": "go on", "do": [{"say": GONE_ON}]}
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

/// How many times the agent told the user something.
fn told(user: &User, id: &str) -> usize {
    let shown = user.call("agent.show", json!({"agent": id})).unwrap();
    shown["events"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|event| event["name"] == "agent.told")
        .count()
}

fn idle(user: &User, id: &str) -> bool {
    user.call("agent.show", json!({"agent": id})).unwrap()["agent"]["state"] == "idle"
}

/// The bot Ada, the default one, once it greeted the user: its id.
fn greeted(user: &User) -> String {
    let made = user
        .call(
            "bot.create",
            json!({"name": "Ada", "look": {"colour": "#4f8cf7"}, "mode": "full",
                "default": true}),
        )
        .unwrap();
    let id = made["bot"]["id"].as_str().unwrap().to_owned();
    user.call("bot.send", json!({"bot": id, "message": "hello"}))
        .unwrap();
    eventually("its greeting", || idle(user, &id) && told(user, &id) == 1);
    id
}

fn window<'a>(
    user: &User,
    cx: &'a mut TestAppContext,
) -> (Entity<Shell>, &'a mut VisualTestContext) {
    window_through(user, Arc::new(user.connector()), cx)
}

fn window_through<'a>(
    user: &User,
    connect: flottille_window::link::Connect,
    cx: &'a mut TestAppContext,
) -> (Entity<Shell>, &'a mut VisualTestContext) {
    let env = gpui_design_system::omarchy::Environment {
        os_release: user.path("os-release"),
        state_home: user.path("state"),
    };
    cx.update(|cx| flottille_window::init_with(env, cx));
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

fn present(cx: &mut VisualTestContext, id: &str) -> bool {
    let id = id.to_owned();
    cx.update(|window, _| window.try_find(id).is_some())
}

fn label(cx: &mut VisualTestContext, id: &str) -> Option<String> {
    let id = id.to_owned();
    cx.update(|window, _| {
        window
            .try_find(id)
            .and_then(|found| found.label().map(str::to_owned))
    })
}

fn says(page: &Entity<SessionPage>, cx: &mut VisualTestContext, said: &str) -> bool {
    page.read_with(cx, |page, cx| {
        page.conversation()
            .read(cx)
            .blocks()
            .iter()
            .any(|b| matches!(b, Block::Text { text } if text == said))
    })
}

/// Kills the daemon as a crash would, and waits until it is gone.
fn kill_daemon(user: &User) {
    let pid = user.status()["pid"].as_u64().unwrap() as i32;
    // SAFETY: kill has no memory precondition.
    unsafe { libc::kill(pid, libc::SIGKILL) };
    // SAFETY: as above; signal 0 only asks whether the process is there.
    eventually("the daemon gone", || unsafe { libc::kill(pid, 0) != 0 });
}

#[gpui_kit::test]
fn a_bot_page_shows_what_the_bot_told_after_the_daemon_restarts(cx: &mut TestAppContext) {
    let user = user();
    let id = greeted(&user);
    let (shell, cx) = window(&user, cx);
    let page = bot_page(&shell, cx);

    kill_daemon(&user);
    // A call starts it again; the bot answers the user's message with `tell`.
    user.call("bot.send", json!({"bot": id, "message": "again"}))
        .unwrap();
    eventually("its answer", || told(&user, &id) == 2);

    until(&shell, cx, "its answer in the window", |cx| {
        says(&page, cx, AGAIN)
    });
}

#[gpui_kit::test]
fn a_bot_page_shows_what_the_bot_told_after_a_stuck_daemon_is_killed_and_started_again(
    cx: &mut TestAppContext,
) {
    let user = user_of(User::with_fake_agent().with_env("FLOTTILLE_TEST_HOLD", "1"));
    let id = greeted(&user);
    let (shell, cx) = window(&user, cx);
    let page = bot_page(&shell, cx);

    // The daemon waits for itself, as in #2102: the window's links wait on it.
    let pid = user.status()["pid"].as_u64().unwrap() as i32;
    let mut stuck =
        std::os::unix::net::UnixStream::connect(user.path("runtime/flottille/daemon.sock"))
            .unwrap();
    std::io::Write::write_all(
        &mut stuck,
        b"{\"id\":\"stuck\",\"method\":\"test.deadlock\",\"params\":{\"ms\":0}}\n",
    )
    .unwrap();
    let held = Instant::now() + Duration::from_secs(3);
    while Instant::now() < held {
        step(&shell, cx);
        std::thread::sleep(Duration::from_millis(25));
    }
    // SAFETY: kill has no memory precondition.
    unsafe { libc::kill(pid, libc::SIGKILL) };
    // SAFETY: as above; signal 0 only asks whether the process is there.
    eventually("the daemon gone", || unsafe { libc::kill(pid, 0) != 0 });
    drop(stuck);
    user.call("bot.send", json!({"bot": id, "message": "again"}))
        .unwrap();
    eventually("its answer", || told(&user, &id) == 2);

    until(&shell, cx, "its answer in the window", |cx| {
        says(&page, cx, AGAIN)
    });
}

/// Sends `text` from the composer of the bot's page.
fn send(shell: &Entity<Shell>, id: &str, text: &str, cx: &mut VisualTestContext) {
    let reply = shell
        .read_with(cx, |shell, _| shell.reply_of(id).cloned())
        .expect("the page's composer");
    let field = reply.read_with(cx, |reply, _| reply.field().clone());
    field.update_in(cx, |field, window, cx| field.set_value(text, window, cx));
    reply.update_in(cx, |reply, window, cx| reply.send(window, cx));
}

#[gpui_kit::test]
fn a_message_written_in_the_window_after_the_daemon_restarts_shows_the_bots_answer(
    cx: &mut TestAppContext,
) {
    let user = user();
    let id = greeted(&user);
    let (shell, cx) = window(&user, cx);
    let page = bot_page(&shell, cx);

    kill_daemon(&user);
    // The window starts it again as it reconnects, and says it is back.
    until(&shell, cx, "the window back online", |cx| {
        !present(cx, "offline")
    });
    send(&shell, &id, "again", cx);
    until(&shell, cx, "its answer told", |_| told(&user, &id) == 2);

    until(&shell, cx, "its answer in the window", |cx| {
        says(&page, cx, AGAIN)
    });
}

/// The bot's page, open at start as the default one, its greeting shown.
fn bot_page(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> Entity<SessionPage> {
    until(shell, cx, "the bot's page", |cx| present(cx, "bot-header"));
    let page = shell
        .read_with(cx, |s, cx| s.main().read(cx).session_page().cloned())
        .unwrap();
    until(shell, cx, "its greeting", |cx| says(&page, cx, HELLO));
    page
}

#[gpui_kit::test]
fn a_session_page_shows_what_the_session_said_after_the_daemon_restarts(cx: &mut TestAppContext) {
    let user = user();
    let id = user
        .call(
            "agent.run",
            json!({"project": "app", "message": "start the work"}),
        )
        .unwrap()["agent"]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    eventually("its first turn", || idle(&user, &id));
    let (shell, cx) = window(&user, cx);
    until(&shell, cx, "the session is known", |cx| {
        shell.read_with(cx, |s, _| s.snapshot().session(&id).is_some())
    });
    shell.update_in(cx, |s, window, cx| {
        s.open(Selection::Session(id.clone()), window, cx)
    });
    let page = shell
        .read_with(cx, |s, cx| s.main().read(cx).session_page().cloned())
        .unwrap();
    until(&shell, cx, "what it said", |cx| says(&page, cx, STARTED));

    kill_daemon(&user);
    user.call("agent.send", json!({"agent": id, "message": "go on"}))
        .unwrap();

    until(&shell, cx, "what it said after the restart", |cx| {
        says(&page, cx, GONE_ON)
    });
}

/// Every sign the window has that Flottille is out of reach: the top bar's, the main area's
/// banner, a bot's machine that is off.
const OFFLINE_SIGNS: [&str; 3] = ["offline", "not-answering-banner", "bot-off"];

#[gpui_kit::test]
fn while_the_daemon_is_cut_exactly_one_offline_sign_shows_then_the_page_catches_up(
    cx: &mut TestAppContext,
) {
    let user = user();
    let id = greeted(&user);
    // The window's connections, which the test cuts: nothing starts the daemon while it is.
    let down = Arc::new(AtomicBool::new(false));
    let connect: flottille_window::link::Connect = {
        let (inner, down) = (user.connector(), down.clone());
        Arc::new(move || match down.load(Ordering::SeqCst) {
            true => Err(std::io::Error::other("cut by the test")),
            false => inner(),
        })
    };
    let (shell, cx) = window_through(&user, connect, cx);
    let page = bot_page(&shell, cx);
    let signs = |cx: &mut VisualTestContext| -> Vec<&str> {
        OFFLINE_SIGNS
            .into_iter()
            .filter(|sign| present(cx, sign))
            .collect()
    };
    assert!(signs(cx).is_empty(), "a window that follows says nothing");

    down.store(true, Ordering::SeqCst);
    kill_daemon(&user);
    // Never a stale conversation shown as live: the top bar says it, once, for every page.
    until(&shell, cx, "the window says it is offline", |cx| {
        present(cx, "offline")
    });
    for _ in 0..40 {
        step(&shell, cx);
    }
    assert_eq!(signs(cx), ["offline"], "one sign, the top bar's");
    assert_eq!(label(cx, "offline").as_deref(), Some(RECONNECTING));
    // While the window cannot reach it, the bot answers.
    user.call("bot.send", json!({"bot": id, "message": "again"}))
        .unwrap();
    eventually("its answer", || told(&user, &id) == 2);
    assert!(!says(&page, cx, AGAIN));
    assert_eq!(signs(cx), ["offline"], "still one sign");

    down.store(false, Ordering::SeqCst);
    until(&shell, cx, "its answer caught up", |cx| {
        says(&page, cx, AGAIN)
    });
    until(&shell, cx, "the sign folded away", |cx| {
        signs(cx).is_empty()
    });
}
