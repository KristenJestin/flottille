//! All the sessions of a bot (#2689), from its "⋯": over its page, in the panel a session of its opens
//! in, those at work, at rest and finished, with a task or none; one is found by its title, and the one
//! chosen opens there, the way back leading to the list. On GPUI's test platform in front of real
//! daemons whose agents are the fake ACP agent, with throwaway users. No window opens on a screen.

use crate::common;

use std::io::{BufRead as _, BufReader, Write as _};
use std::os::unix::net::UnixStream;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use common::User;
use common::mcp::{Mcp, server_of};
use flottille_window::Shell;
use flottille_window::bots::all_sessions::{AllSessions, CLOSE, FIND, LIST, NONE, Part, line_id};
use flottille_window::bots::{bot_menu_id, bot_sessions_entry_id};
use flottille_window::link::Connect;
use flottille_window::page::Page;
use flottille_window::session::SessionPage;
use flottille_window::shell::Selection;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{
    Bounds, ElementId, Entity, Focusable as _, Pixels, TestAppContext, VisualTestContext, point,
    px, size,
};
use rusqlite::{Connection, params};
use serde_json::{Value, json};

/// The panel, and the page under it.
const PANEL: &str = "session-panel";
/// What leads from a session in it back to the list.
const BACK: &str = "session-panel-back";

fn turns(user: &User) {
    user.fake_script(json!({"turns": [
        {"when": "Fix the login.", "do": [{"hold": "release"}, {"say": "Fixed."}]},
        {"when": "Write the export.", "do": [{"say": "Written."}]}
    ]}));
    std::fs::write(user.path("os-release"), "NAME=Test\nID=test\n").unwrap();
    let folder = user.path("work/app");
    user.git_init(&folder);
    std::fs::write(folder.join("README.md"), "app\n").unwrap();
    user.git(&folder, &["add", "README.md"]);
    user.git(&folder, &["commit", "--quiet", "-m", "start"]);
    user.call("project.add", json!({"folder": folder, "name": "app"}))
        .unwrap();
}

fn user() -> User {
    let user = User::with_fake_agent();
    turns(&user);
    user
}

fn eventually(what: &str, check: impl Fn() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(20);
    while !check() {
        assert!(Instant::now() < deadline, "{what} never happened");
        std::thread::sleep(Duration::from_millis(25));
    }
}

fn is(user: &User, id: &str, state: &str) -> bool {
    user.call("agent.show", json!({"agent": id})).unwrap()["agent"]["state"] == state
}

/// The default bot Ada, in Full, once it answered its first message: its id and its MCP session.
fn ada(user: &User) -> (String, Mcp) {
    let made = user
        .call(
            "bot.create",
            json!({"name": "Ada", "look": {"face": {"head": "dome", "colour": "teal"}},
                "mode": "full", "default": true}),
        )
        .unwrap();
    let id = made["bot"]["id"].as_str().unwrap().to_owned();
    let opened = user.received_requests("session/new").len();
    user.call("bot.send", json!({"bot": id, "message": "Hello there."}))
        .unwrap();
    let (url, authorization) = server_of(user, opened);
    eventually("the bot's answer", || is(user, &id, "idle"));
    (id, Mcp::initialize(&url, &authorization))
}

/// The session `title` the bot launches with `brief`, for the task `task`: its id.
fn launched(user: &User, mcp: &Mcp, title: &str, task: &str, brief: &str) -> String {
    let added = mcp.call("bot_task", json!({"action": "add", "title": task}));
    assert!(!added.error, "{}", added.text);
    let task: u64 = (added.text["Task ".len()..].split_whitespace().next())
        .and_then(|task| task.parse().ok())
        .unwrap();
    let answer = mcp.call(
        "agent_launch",
        json!({"kind": "led", "task": task, "title": title, "brief": brief}),
    );
    assert!(!answer.error, "{}", answer.text);
    let listed = user.call("agent.list", json!({})).unwrap();
    let agents = listed["agents"].as_array().unwrap();
    let found = agents.iter().find(|agent| agent["title"] == title).unwrap();
    let id = found["id"].as_str().unwrap().to_owned();
    // Until it is named, its first message titles it.
    user.call("agent.rename", json!({"agent": id, "title": title}))
        .unwrap();
    id
}

/// One that ended, for the task `The export`.
fn finished(user: &User, mcp: &Mcp, title: &str) -> String {
    let id = launched(user, mcp, title, "The export", "Write the export.");
    eventually("its end of turn", || is(user, &id, "idle"));
    user.call("agent.stop", json!({"agent": id})).unwrap();
    eventually("its end", || is(user, &id, "ended"));
    id
}

fn store(user: &User) -> Connection {
    let store = Connection::open(user.path("state/flottille/flottille.db")).unwrap();
    store.busy_timeout(Duration::from_secs(10)).unwrap();
    store
}

/// `count` sessions more that ended long ago, copies of `of`, for no task: no list of the window's
/// says them. Each one's id and title: `s007`, `Chapter 7`, the last one the last to end.
fn long_ago(user: &User, of: &str, count: u32) {
    let mut store = store(user);
    let writing = store.transaction().unwrap();
    writing
        .execute(
            "CREATE TEMP TABLE one AS SELECT * FROM agents WHERE id = ?1",
            [of],
        )
        .unwrap();
    for n in 0..count {
        writing
            .execute(
                "UPDATE one SET id = ?1, title = ?2, native_id = NULL, reopens = 0, \
                 created_at = ?3, active_at = ?3, exchanged_at = ?3, ended_at = ?3",
                params![
                    format!("s{n:03}"),
                    format!("Chapter {n}"),
                    1_760_000_000_000_u64 + u64::from(n)
                ],
            )
            .unwrap();
        writing
            .execute("INSERT INTO agents SELECT * FROM one", [])
            .unwrap();
    }
    writing.execute("DROP TABLE one", []).unwrap();
    writing.commit().unwrap();
}

fn window<'a>(
    user: &User,
    connect: Connect,
    (width, height): (f32, f32),
    cx: &'a mut TestAppContext,
) -> (Entity<Shell>, &'a mut VisualTestContext) {
    let env = gpui_design_system::omarchy::Environment {
        os_release: user.path("os-release"),
        state_home: user.path("state"),
    };
    cx.update(|cx| flottille_window::init_with(env, cx));
    let (shell, cx) = cx.add_window_view(|window, cx| Shell::new_polled(connect, window, cx));
    cx.simulate_resize(size(px(width), px(height)));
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

fn present(cx: &mut VisualTestContext, id: impl Into<ElementId>) -> bool {
    let id = id.into();
    cx.update(|window, _| window.try_find(id).is_some())
}

fn bounds(cx: &mut VisualTestContext, id: impl Into<ElementId>) -> Bounds<Pixels> {
    let id = id.into();
    cx.update(|window, _| window.find(id).bounds())
}

fn label(cx: &mut VisualTestContext, id: impl Into<ElementId>) -> Option<String> {
    let id = id.into();
    cx.update(|window, _| {
        let found = window.try_find(id)?;
        found.label().map(str::to_owned)
    })
}

fn click(shell: &Entity<Shell>, cx: &mut VisualTestContext, id: impl Into<ElementId>) {
    let id = id.into();
    cx.update(|window, cx| window.click(id, cx));
    step(shell, cx);
}

/// The list in the panel.
fn list(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> Entity<AllSessions> {
    shell
        .read_with(cx, |shell, cx| match shell.main().read(cx).page() {
            Page::BotSessions { list, .. } => Some(list.read(cx).sessions().clone()),
            _ => None,
        })
        .expect("the list of its sessions")
}

/// The titles of the part `part` of the list, in its order.
fn titles(shell: &Entity<Shell>, cx: &mut VisualTestContext, part: Part) -> Vec<String> {
    let list = list(shell, cx);
    list.read_with(cx, |list, _| {
        let lines = list.lines().iter().filter(|line| line.part == part);
        lines.map(|line| line.title.clone()).collect()
    })
}

/// How many sessions the heading of `part` says, `None` while it is not there.
fn count(cx: &mut VisualTestContext, part: Part) -> Option<String> {
    label(
        cx,
        ElementId::Name(format!("{}-count", part.heading()).into()),
    )
}

/// From the bot's page, which opens at start, all its sessions, by its "⋯".
fn opened(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> Entity<AllSessions> {
    until(shell, cx, "the bot's page", |cx| present(cx, "bot-header"));
    settle(shell, cx);
    click(shell, cx, bot_menu_id());
    settle(shell, cx);
    click(shell, cx, bot_sessions_entry_id());
    until(shell, cx, "all its sessions", |cx| {
        present(cx, LIST) && !list(shell, cx).read_with(cx, |list, _| list.lines().is_empty())
    });
    settle(shell, cx);
    list(shell, cx)
}

/// Types `text` in the field of `list`, in place of what it holds.
fn type_in(
    shell: &Entity<Shell>,
    cx: &mut VisualTestContext,
    list: &Entity<AllSessions>,
    text: &str,
) {
    let search = list.read_with(cx, |list, _| list.search().clone());
    if !search.read_with(cx, |search, _| search.value().is_empty()) {
        let clear = ElementId::Name(format!("{FIND}-clear").into());
        click(shell, cx, clear);
    }
    cx.update(|window, cx| {
        let field = search.read(cx).focus_handle(cx);
        window.focus(&field, cx)
    });
    cx.simulate_input(text);
    settle(shell, cx);
}

/// The ids of the page in front and of the one under it.
fn shown(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> (Option<String>, Option<String>) {
    shell.read_with(cx, |shell, cx| {
        let main = shell.main().read(cx);
        let id = |page: &Entity<SessionPage>| page.read(cx).id().to_owned();
        (main.session_page().map(id), main.under_page().map(id))
    })
}

/// The session `session` in the panel, over the page of `bot`.
fn over(shell: &Entity<Shell>, cx: &mut VisualTestContext, session: &str, bot: &str) {
    let both = (Some(session.to_owned()), Some(bot.to_owned()));
    until(shell, cx, "the session over its bot's page", |cx| {
        shown(shell, cx) == both
    });
    settle(shell, cx);
    assert!(present(cx, PANEL) && !present(cx, LIST));
}

// ── How to verify, of the issue ───────────────────────────────────────────────────────────────

#[gpui_kit::test]
fn a_bot_with_a_hundred_sessions(cx: &mut TestAppContext) {
    let user = user();
    let (bot, mcp) = ada(&user);
    let export = finished(&user, &mcp, "Exports");
    long_ago(&user, &export, 100);
    launched(&user, &mcp, "Login", "The login", "Fix the login.");
    let (shell, cx) = window(&user, Arc::new(user.connector()), (1440., 900.), cx);

    opened(&shell, cx);

    assert_eq!(count(cx, Part::AtWork).as_deref(), Some("1"));
    assert_eq!(count(cx, Part::Done).as_deref(), Some("101"));
    assert_eq!(count(cx, Part::AtRest), None, "nothing at rest, no heading");
    let done = titles(&shell, cx, Part::Done);
    assert_eq!(done.len(), 101);
    assert_eq!(done[..3], ["Exports", "Chapter 99", "Chapter 98"]);
    // What it is for, or nothing for one of no task.
    let line = |id: &str| ElementId::Name(format!("{}-line", line_id(id)).into());
    assert_eq!(
        label(cx, line(&export)).as_deref(),
        Some("For “The export”")
    );
    assert!(present(cx, line_id("s099")) && !present(cx, line("s099")));

    // The rows in sight or near are built, never the whole list.
    let built = |cx: &mut VisualTestContext| {
        cx.update(|window, _| {
            (0..100)
                .filter(|n| window.try_find(line_id(&format!("s{n:03}"))).is_some())
                .count()
        })
    };
    let first = built(cx);
    assert!((5..45).contains(&first), "{first} of 100 rows are built");
    // To its end.
    let middle = bounds(cx, PANEL).center();
    for _ in 0..80 {
        cx.simulate_event(gpui_kit::ScrollEvent {
            position: middle,
            delta: gpui_kit::ScrollDelta::Pixels(point(px(0.), px(-120.))),
            ..Default::default()
        });
        step(&shell, cx);
    }
    settle(&shell, cx);
    let (last, panel) = (bounds(cx, line_id("s000")), bounds(cx, PANEL));
    assert!(last.bottom() <= panel.bottom(), "{last:?} in {panel:?}");
    let there = built(cx);
    assert!((5..60).contains(&there), "{there} of 100 rows are built");

    // One no list of the window's says opens in the same place all the same.
    click(&shell, cx, line_id("s000"));
    over(&shell, cx, "s000", &bot);
}

#[gpui_kit::test]
fn find_one_by_its_title(cx: &mut TestAppContext) {
    let user = user();
    let (bot, mcp) = ada(&user);
    let export = finished(&user, &mcp, "Exports");
    long_ago(&user, &export, 30);
    let (shell, cx) = window(&user, Arc::new(user.connector()), (1440., 900.), cx);
    let all = opened(&shell, cx);
    assert!(present(cx, FIND));

    type_in(&shell, cx, &all, "expo");
    assert_eq!(count(cx, Part::Done).as_deref(), Some("1"));
    assert!(present(cx, line_id(&export)) && !present(cx, line_id("s029")));

    type_in(&shell, cx, &all, "no such work");
    assert!(!present(cx, line_id(&export)) && !present(cx, Part::Done.heading()));
    assert!(present(cx, NONE), "why nothing is listed");

    // Chosen, then back: what was typed is still there, and the list as it was.
    type_in(&shell, cx, &all, "chapter 7");
    click(&shell, cx, line_id("s007"));
    over(&shell, cx, "s007", &bot);
    click(&shell, cx, BACK);
    until(&shell, cx, "the list again", |cx| present(cx, LIST));
    settle(&shell, cx);
    assert_eq!(list(&shell, cx), all);
    assert!(present(cx, line_id("s007")) && !present(cx, line_id("s008")));

    type_in(&shell, cx, &all, "");
    assert_eq!(count(cx, Part::Done).as_deref(), Some("31"));
    assert!(!present(cx, NONE));
}

#[gpui_kit::test]
fn take_a_finished_one_up_again(cx: &mut TestAppContext) {
    let user = user();
    let (bot, mcp) = ada(&user);
    let export = finished(&user, &mcp, "Exports");
    let (shell, cx) = window(&user, Arc::new(user.connector()), (1440., 900.), cx);
    opened(&shell, cx);
    assert_eq!(titles(&shell, cx, Part::Done), ["Exports"]);

    click(&shell, cx, line_id(&export));
    over(&shell, cx, &export, &bot);
    until(&shell, cx, "what takes it up again", |cx| {
        present(cx, "session-resume")
    });
    settle(&shell, cx);
    click(&shell, cx, "session-resume");

    until(&shell, cx, "it lives again", |_| is(&user, &export, "idle"));
    click(&shell, cx, BACK);
    until(&shell, cx, "it is no longer done", |cx| {
        present(cx, LIST) && titles(&shell, cx, Part::AtRest) == ["Exports"]
    });
    settle(&shell, cx);
    assert_eq!(count(cx, Part::Done), None);
}

// ── The panel ─────────────────────────────────────────────────────────────────────────────────

#[gpui_kit::test]
fn one_chosen_opens_in_the_same_panel_and_the_cross_closes_both(cx: &mut TestAppContext) {
    let user = user();
    let (bot, mcp) = ada(&user);
    let session = launched(&user, &mcp, "Login", "The login", "Fix the login.");
    let (shell, cx) = window(&user, Arc::new(user.connector()), (1440., 900.), cx);
    opened(&shell, cx);
    let place = bounds(cx, PANEL);
    assert_eq!(shown(&shell, cx), (None, Some(bot.clone())));
    assert_eq!(titles(&shell, cx, Part::AtWork), ["Login"]);

    // What happens there shows at once.
    std::fs::write(user.path("fake").join("release"), "").unwrap();
    until(&shell, cx, "it is at rest", |cx| {
        titles(&shell, cx, Part::AtRest) == ["Login"]
    });
    settle(&shell, cx);
    assert_eq!(count(cx, Part::AtWork), None);

    click(&shell, cx, line_id(&session));
    over(&shell, cx, &session, &bot);
    assert_eq!(bounds(cx, PANEL), place, "one place for both");

    let alone = |cx: &mut VisualTestContext| {
        settle(&shell, cx);
        settle(&shell, cx);
        assert!(!present(cx, PANEL), "the panel is gone");
        assert_eq!(shown(&shell, cx), (Some(bot.clone()), None));
        let on = shell.read_with(cx, |shell, _| shell.selected().cloned());
        assert_eq!(on, Some(Selection::Bot(bot.clone())));
    };
    click(&shell, cx, "session-panel-close");
    alone(cx);

    // The list alone: its cross, and Escape.
    opened(&shell, cx);
    click(&shell, cx, CLOSE);
    alone(cx);
    opened(&shell, cx);
    cx.simulate_keystrokes("escape");
    alone(cx);

    // Opened from elsewhere, the session leads to no list.
    shell.update_in(cx, |shell, window, cx| {
        shell.show_session(&session, window, cx)
    });
    over(&shell, cx, &session, &bot);
    assert!(!present(cx, BACK));
}

// ── Other machines ────────────────────────────────────────────────────────────────────────────

/// Machines are one: the sessions of a bot of another machine are listed as it says them, and one that
/// ended there long ago opens from here.
#[gpui_kit::test]
fn a_finished_session_of_a_bot_of_another_machine_opens_over_it(cx: &mut TestAppContext) {
    use crate::remote::{Machine, pc_and_server_on};
    let (_hub, pc, server) = pc_and_server_on(
        Machine::of(User::with_fake_agent()),
        User::with_fake_agent(),
    );
    turns(&pc.user);
    turns(&server.user);
    let (bot, mcp) = ada(&server.user);
    let first = finished(&server.user, &mcp, "Exports");
    long_ago(&server.user, &first, 3);
    let (shell, cx) = crate::window_bot_conversation::window_signing(&pc, cx);
    cx.simulate_resize(size(px(1440.), px(900.)));
    until(&shell, cx, "the server's bot", |cx| {
        shell.read_with(cx, |shell, _| shell.snapshot().bot(&bot).is_some())
    });
    shell.update_in(cx, |shell, window, cx| {
        shell.show_bot_page(&bot, window, cx)
    });

    opened(&shell, cx);
    assert_eq!(
        titles(&shell, cx, Part::Done),
        ["Exports", "Chapter 2", "Chapter 1", "Chapter 0"]
    );
    click(&shell, cx, line_id("s001"));

    over(&shell, cx, "s001", &bot);
}

/// A daemon of before does not know the list: what the window knows of the bot's sessions is shown.
#[gpui_kit::test]
fn a_machine_of_before_shows_the_sessions_the_window_knows(cx: &mut TestAppContext) {
    let user = user();
    let (_, mcp) = ada(&user);
    finished(&user, &mcp, "Exports");
    launched(&user, &mcp, "Login", "The login", "Fix the login.");
    let daemon = user.connector();
    let connect: Connect = Arc::new(move || {
        let daemon = daemon()?;
        let (window, ours) = UnixStream::pair()?;
        std::thread::spawn(move || of_before(ours, daemon));
        Ok(window)
    });
    let (shell, cx) = window(&user, connect, (1440., 900.), cx);

    opened(&shell, cx);

    assert_eq!(titles(&shell, cx, Part::AtWork), ["Login"]);
    assert_eq!(titles(&shell, cx, Part::Done), ["Exports"]);
}

/// Carries what `ours` asks to `daemon` and back, as a daemon that knows no `bot.sessions`.
fn of_before(ours: UnixStream, daemon: UnixStream) {
    let to = Arc::new(Mutex::new(ours.try_clone().unwrap()));
    let (back, answers) = (to.clone(), daemon.try_clone().unwrap());
    std::thread::spawn(move || {
        for line in BufReader::new(answers).lines() {
            let Ok(line) = line else { break };
            if writeln!(back.lock().unwrap(), "{line}").is_err() {
                break;
            }
        }
        let _ = back.lock().unwrap().shutdown(std::net::Shutdown::Both);
    });
    for line in BufReader::new(ours).lines() {
        let Ok(line) = line else { break };
        let request: Value = serde_json::from_str(&line).unwrap();
        if request["method"] == "bot.sessions" {
            let refused = json!({"id": request["id"], "error": {"code": "unknown-method",
                "message": "unknown method `bot.sessions`"}});
            writeln!(to.lock().unwrap(), "{refused}").unwrap();
        } else if writeln!(&daemon, "{line}").is_err() {
            break;
        }
    }
    let _ = daemon.shutdown(std::net::Shutdown::Both);
}
