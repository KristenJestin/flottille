//! The list at the left (#2679): the bots with their last words, the user's own sessions in one flat
//! list, the projects with their picture, and what is opened from its head and its foot. What a bot
//! launched is in its page; what it leaves behind is the user's. On GPUI's test platform in front of
//! a real daemon with its own temporary HOME and XDG folders, the fake agent and throwaway
//! repositories. No window opens on a screen.

use crate::common;

use std::sync::Arc;
use std::time::{Duration, Instant};

use common::User;
use common::mcp::{Mcp, server_of};
use flottille_window::Shell;
use flottille_window::bots::{bot_row_id, bot_row_line_id, bot_row_when_id, new_bot_id};
use flottille_window::link::Update;
use flottille_window::model::Snapshot;
use flottille_window::shell::Selection;
use flottille_window::state::AgentState;
use flottille_window::tree::{
    PROJECTS_HEADING, SESSIONS_HEADING, bot_ended_id, ended_id, heading_fold_id, project_id,
    project_picture_id, session_id, session_resume_id, sessions_scroll_id,
};
use gpui_design_system::omarchy::Environment;
use gpui_kit::test::{ClickOptions, TestWindowExt};
use gpui_kit::{
    Bounds, ElementId, Entity, MouseButton, Pixels, TestAppContext, VisualTestContext, point, px,
    size,
};
use serde_json::json;

/// A user with the project `app` over a throwaway repository, whose fake agent asks when told to.
fn user() -> User {
    let user = User::with_fake_agent();
    user.fake_script(json!({"turns": [
        {"when": "ask me", "do": [
            {"mcp": {"tool": "ask", "arguments": {"question": "Keep the old export?"}}}]},
        {"when": "report", "do": [
            {"mcp": {"tool": "tell", "arguments": {"text": "The **export** is merged."}}}]}
    ]}));
    std::fs::write(user.path("os-release"), "NAME=Test\nID=test\n").unwrap();
    project(&user, "app");
    user
}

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

fn state(user: &User, agent: &str) -> String {
    user.call("agent.show", json!({"agent": agent})).unwrap()["agent"]["state"]
        .as_str()
        .unwrap()
        .to_owned()
}

/// A session the user starts in `project`, its first turn over: its id.
fn started(user: &User, project: &str, message: &str) -> String {
    let answer = user
        .call(
            "agent.start",
            json!({"project": project, "message": message}),
        )
        .unwrap();
    let id = answer["agent"]["id"].as_str().unwrap().to_owned();
    eventually("its first turn ends", || state(user, &id) == "idle");
    id
}

fn bot(user: &User, name: &str) -> String {
    let made = user
        .call(
            "bot.create",
            json!({"name": name, "look": {"face": {"head": "dome", "colour": "teal"}},
                "mode": "full"}),
        )
        .unwrap();
    made["bot"]["id"].as_str().unwrap().to_owned()
}

/// What the bot `id` calls its tools with, its first turn over.
fn tools_of(user: &User, id: &str) -> Mcp {
    let opened = user.received_requests("session/new").len();
    user.call("bot.send", json!({"bot": id, "message": "hello"}))
        .unwrap();
    let (url, authorization) = server_of(user, opened);
    eventually("the bot's answer", || state(user, id) == "idle");
    Mcp::initialize(&url, &authorization)
}

/// A session the bot launches for a task it adds, its first turn over: its id.
fn launched(user: &User, mcp: &Mcp, title: &str) -> String {
    let added = mcp.call("bot_task", json!({"action": "add", "title": title}));
    assert!(!added.error, "{}", added.text);
    let words = added.text.strip_prefix("Task ").expect("the task's id");
    let task: u64 = words.split_whitespace().next().unwrap().parse().unwrap();
    let answer = mcp.call(
        "agent_launch",
        json!({"kind": "led", "task": task, "title": title, "brief": "Look at the login."}),
    );
    assert!(!answer.error, "{}", answer.text);
    let id = user.call("agent.list", json!({})).unwrap()["agents"]
        .as_array()
        .unwrap()
        .iter()
        .find(|agent| agent["title"] == title)
        .unwrap_or_else(|| panic!("no session {title}"))["id"]
        .as_str()
        .unwrap()
        .to_owned();
    eventually("its first turn ends", || state(user, &id) == "idle");
    id
}

/// No task holds a session, as for those launched before a bot had tasks.
fn no_task_holds_any(user: &User) {
    let store = rusqlite::Connection::open(user.path("state/flottille/flottille.db")).unwrap();
    store.busy_timeout(Duration::from_secs(5)).unwrap();
    let held = store.execute("UPDATE bot_tasks SET sessions = '[]'", []);
    assert!(held.unwrap() > 0);
}

fn window<'a>(
    user: &User,
    cx: &'a mut TestAppContext,
    (width, height): (f32, f32),
) -> (Entity<Shell>, &'a mut VisualTestContext) {
    let env = Environment {
        os_release: user.path("os-release"),
        state_home: user.path("state"),
    };
    cx.update(|cx| flottille_window::init_with(env, cx));
    let connect = Arc::new(user.connector());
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
        window
            .try_find(id)
            .and_then(|found| found.label().map(str::to_owned))
    })
}

fn click(shell: &Entity<Shell>, cx: &mut VisualTestContext, id: impl Into<ElementId>) {
    let id = id.into();
    cx.update(|window, cx| window.click(id, cx));
    settle(shell, cx);
}

/// The ids of the user's sessions as the list has them, top to bottom.
fn own(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> Vec<String> {
    shell.read_with(cx, |s, cx| {
        let own = s.sidebar().read(cx).own().read(cx);
        own.sessions()
            .map(|row| row.read(cx).id().to_owned())
            .collect()
    })
}

/// The sessions the page of the bot `id` lists, those that live then those that ended.
fn of_bot(
    shell: &Entity<Shell>,
    id: &str,
    cx: &mut VisualTestContext,
) -> (Vec<String>, Vec<String>) {
    shell.read_with(cx, |s, cx| {
        let Some(list) = s.sessions_of_bot(id) else {
            return Default::default();
        };
        let list = list.read(cx);
        let ids = |rows: &[Entity<flottille_window::tree::SessionRow>]| {
            rows.iter()
                .map(|row| row.read(cx).id().to_owned())
                .collect()
        };
        (ids(list.rows()), ids(&list.ended().read(cx).sessions(cx)))
    })
}

/// The window's snapshot with `sessions` sessions like `session` in its projects, then `projects`
/// projects and `bots` bots like the first of each.
fn grown(from: &Snapshot, sessions: usize, projects: usize, bots: usize) -> Snapshot {
    let mut grown = from.clone();
    let (session, project) = (&from.sessions[0], &from.projects[0]);
    grown.projects = (0..projects)
        .map(|at| {
            let mut project = project.clone();
            project.name = format!("project-{at:02}");
            project
        })
        .collect();
    grown.sessions = (0..sessions)
        .map(|at| {
            let mut session = session.clone();
            session.id = format!("s{at:03}");
            session.title = format!("The session number {at}");
            session.project = format!("project-{:02}", at % projects);
            session.exchanged_at = (1_000_000 - at) as u64;
            session
        })
        .collect();
    grown.bots = (0..bots)
        .map(|at| {
            let mut bot = from.bots[0].clone();
            bot.id = format!("b{at}");
            bot.name = format!("Bot {at}");
            bot
        })
        .collect();
    grown
}

/// The window with a snapshot of its own making, once it has read the user's.
fn filled<'a>(
    user: &User,
    cx: &'a mut TestAppContext,
    (sessions, projects, bots): (usize, usize, usize),
) -> (Entity<Shell>, &'a mut VisualTestContext) {
    let ada = bot(user, "Ada");
    let first = started(user, "app", "hello");
    let (shell, cx) = window(user, cx, (1280., 900.));
    until(&shell, cx, "its rows", |cx| {
        present(cx, session_id(&first)) && present(cx, bot_row_id(&ada))
    });
    settle(&shell, cx);
    let read = shell.read_with(cx, |s, _| grown(s.snapshot(), sessions, projects, bots));
    shell.read_with(cx, |s, _| s.send_update(Update::Snapshot(read, 0)));
    until(&shell, cx, "the sessions of its own", |cx| {
        own(&shell, cx).len() == sessions
    });
    settle(&shell, cx);
    (shell, cx)
}

#[gpui_kit::test]
fn five_bots_and_twenty_five_sessions_at_900_px_high(cx: &mut TestAppContext) {
    let user = user();
    let (shell, cx) = filled(&user, cx, (25, 4, 5));

    // The bots, both headings and the foot are in sight, one under the other.
    let foot = bounds(cx, "settings").top();
    let last_bot = bounds(cx, bot_row_id("b4"));
    let sessions = bounds(cx, SESSIONS_HEADING);
    let projects = bounds(cx, PROJECTS_HEADING);
    assert_eq!(last_bot.size.height, px(60.));
    assert!(last_bot.bottom() < sessions.top());
    assert!(sessions.bottom() < projects.top());
    assert!(projects.bottom() <= foot, "{projects:?} over {foot:?}");
    // The sessions have a third of the window at least, and scroll in it.
    let block = bounds(cx, sessions_scroll_id());
    assert!(block.size.height >= px(299.), "{block:?}");
    assert!(block.bottom() <= projects.top());
    let first = bounds(cx, session_id("s000"));
    assert_eq!(first.size.height, px(34.), "a line of one line");
    let second = bounds(cx, session_id("s001"));
    assert_eq!(
        second.top() - first.bottom(),
        px(2.),
        "2 px between two lines"
    );
    assert!(
        bounds(cx, session_id("s024")).top() > block.bottom(),
        "further"
    );

    // The last one is reached.
    for _ in 0..12 {
        cx.simulate_event(gpui_kit::ScrollEvent {
            position: block.center(),
            delta: gpui_kit::ScrollDelta::Pixels(point(px(0.), px(-200.))),
            ..Default::default()
        });
        settle(&shell, cx);
    }
    let last = bounds(cx, session_id("s024"));
    assert!(
        last.bottom() <= block.bottom() + px(1.),
        "{last:?} in {block:?}"
    );
}

#[gpui_kit::test]
fn few_sessions_take_their_own_height(cx: &mut TestAppContext) {
    let user = user();
    let (shell, cx) = filled(&user, cx, (3, 2, 1));
    let block = bounds(cx, sessions_scroll_id());
    assert_eq!(block.size.height, px(3. * 34. + 2. * 2.));
    // One that says more is taller, and none of it is cut.
    let read = shell.read_with(cx, |s, _| {
        let mut read = s.snapshot().clone();
        read.sessions[1].waits = "waits for checks of #12".to_owned();
        read
    });
    shell.read_with(cx, |s, _| s.send_update(Update::Snapshot(read, 0)));
    settle(&shell, cx);
    assert_eq!(bounds(cx, session_id("s001")).size.height, px(43.));
    let block = bounds(cx, sessions_scroll_id());
    assert_eq!(block.size.height, px(2. * 34. + 43. + 2. * 2.));
    assert!(bounds(cx, PROJECTS_HEADING).top() - block.bottom() < px(20.));
}

#[gpui_kit::test]
fn two_hundred_sessions_and_forty_projects_scroll_with_no_row_built_out_of_sight(
    cx: &mut TestAppContext,
) {
    let user = user();
    let (shell, cx) = filled(&user, cx, (200, 40, 3));
    let drawn = |cx: &mut VisualTestContext| {
        cx.update(|window, _| {
            (0..200)
                .filter(|at| window.try_find(session_id(&format!("s{at:03}"))).is_some())
                .count()
        })
    };
    let built = drawn(cx);
    assert!((9..60).contains(&built), "{built} of 200 rows are built");
    let renders = |cx: &mut VisualTestContext| {
        shell.read_with(cx, |s, cx| {
            let own = s.sidebar().read(cx).own().read(cx);
            own.sessions()
                .map(|row| row.read(cx).renders())
                .sum::<usize>()
        })
    };
    // At rest no row is drawn again.
    let before = renders(cx);
    settle(&shell, cx);
    assert_eq!(renders(cx), before);

    // Scrolled to its end, a turn of the wheel draws those near what is seen, a few frames of
    // them, never the whole list; and the block moves alone.
    let block = bounds(cx, sessions_scroll_id());
    let (mut most, mut spent) = (0, Duration::ZERO);
    for _ in 0..77 {
        let (before, began) = (renders(cx), Instant::now());
        cx.simulate_event(gpui_kit::ScrollEvent {
            position: block.center(),
            delta: gpui_kit::ScrollDelta::Pixels(point(px(0.), px(-90.))),
            ..Default::default()
        });
        step(&shell, cx);
        spent += began.elapsed();
        most = most.max(renders(cx) - before);
    }
    println!(
        "{built} of 200 rows built, {most} at most by a turn, {:?} a turn",
        spent / 77
    );
    assert!(present(cx, session_id("s199")), "its end is reached");
    assert_eq!(bounds(cx, sessions_scroll_id()), block, "it scrolls alone");
    assert!(most < 150, "{most} rows drawn by a turn of the wheel");
}

#[gpui_kit::test]
fn a_bot_s_line_has_its_last_words_and_when_it_said_them(cx: &mut TestAppContext) {
    let user = user();
    let id = bot(&user, "Ada");
    let (shell, cx) = window(&user, cx, (1280., 900.));
    until(&shell, cx, "its line", |cx| present(cx, bot_row_id(&id)));
    settle(&shell, cx);
    assert!(!present(cx, bot_row_line_id(&id)), "it said nothing yet");

    user.call("bot.send", json!({"bot": id, "message": "report"}))
        .unwrap();
    until(&shell, cx, "its last words", |cx| {
        label(cx, bot_row_line_id(&id)).as_deref() == Some("The export is merged.")
    });
    settle(&shell, cx);
    let when = label(cx, bot_row_when_id(&id)).expect("when");
    assert!(when.contains(':'), "an hour today: {when}");
    let (row, line, time) = (
        bounds(cx, bot_row_id(&id)),
        bounds(cx, bot_row_line_id(&id)),
        bounds(cx, bot_row_when_id(&id)),
    );
    assert!(row.contains(&line.center()) && row.contains(&time.center()));
    assert!(
        time.bottom() <= line.top() + px(2.),
        "over its words, at the right"
    );
    assert!(time.left() > row.center().x);
}

#[gpui_kit::test]
fn a_bot_s_session_with_no_task_is_found_in_its_page_and_no_line_of_the_list(
    cx: &mut TestAppContext,
) {
    let user = user();
    let ada = bot(&user, "Ada");
    let mcp = tools_of(&user, &ada);
    let theirs = launched(&user, &mcp, "Login");
    let mine = started(&user, "app", "hello");
    let over = launched(&user, &mcp, "An old one");
    user.call("agent.stop", json!({"agent": over})).unwrap();
    no_task_holds_any(&user);

    let (shell, cx) = window(&user, cx, (1440., 900.));
    until(&shell, cx, "the user's session", |cx| {
        present(cx, session_id(&mine))
    });
    until(&shell, cx, "the bot's", |cx| {
        of_bot(&shell, &ada, cx) == (vec![theirs.clone()], vec![over.clone()])
    });
    assert_eq!(
        own(&shell, cx),
        std::slice::from_ref(&mine),
        "the user's alone"
    );
    assert!(!present(cx, ended_id()), "nothing of the user's ended");
    assert!(!present(cx, session_id(&theirs)));

    // Its page lists it, and it opens from there; its bot's line is the one of the page open.
    settle(&shell, cx);
    click(&shell, cx, bot_row_id(&ada));
    until(&shell, cx, "its row in the page", |cx| {
        present(cx, session_id(&theirs))
    });
    settle(&shell, cx);
    assert!(present(cx, flottille_window::bots::sessions::HEADING));
    click(&shell, cx, bot_ended_id(&ada));
    assert!(present(cx, session_id(&over)), "the ended one too");
    click(&shell, cx, session_id(&theirs));
    until(&shell, cx, "its page", |cx| {
        shell.read_with(cx, |s, _| {
            s.selected() == Some(&Selection::Session(theirs.clone()))
        })
    });
    let selected = shell.read_with(cx, |s, cx| {
        s.bots_section().read(cx).selected().map(str::to_owned)
    });
    assert_eq!(selected.as_deref(), Some(ada.as_str()));
}

#[gpui_kit::test]
fn the_sessions_of_a_removed_bot_go_to_the_user_s(cx: &mut TestAppContext) {
    let user = user();
    let ada = bot(&user, "Ada");
    let mcp = tools_of(&user, &ada);
    let live = launched(&user, &mcp, "Login");
    let over = launched(&user, &mcp, "An old one");
    user.call("agent.stop", json!({"agent": over})).unwrap();
    let (shell, cx) = window(&user, cx, (1440., 900.));
    until(&shell, cx, "the bot's sessions", |cx| {
        of_bot(&shell, &ada, cx) == (vec![live.clone()], vec![over.clone()])
    });
    assert!(own(&shell, cx).is_empty());

    user.call("bot.remove", json!({"bot": ada})).unwrap();
    until(&shell, cx, "they are the user's", |cx| {
        own(&shell, cx) == [live.clone()] && present(cx, session_id(&live))
    });
    // Found at the foot of theirs, and taken up again from there.
    until(&shell, cx, "the Ended group", |cx| present(cx, ended_id()));
    settle(&shell, cx);
    click(&shell, cx, ended_id());
    assert!(present(cx, session_id(&over)));
    cx.update(|window, cx| {
        window.click_with_options(
            session_id(&over),
            ClickOptions::new().with_button(MouseButton::Right),
            cx,
        )
    });
    settle(&shell, cx);
    click(&shell, cx, session_resume_id(&over));
    until(&shell, cx, "it is back", |cx| {
        own(&shell, cx).contains(&over)
    });
}

#[gpui_kit::test]
fn a_project_has_its_picture_and_a_dot_only_for_a_session_of_the_user_s_that_waits(
    cx: &mut TestAppContext,
) {
    let user = user();
    project(&user, "notes");
    let mine = started(&user, "app", "hello");
    let (shell, cx) = window(&user, cx, (1280., 900.));
    until(&shell, cx, "the projects", |cx| {
        present(cx, project_id("app")) && present(cx, project_id("notes"))
    });
    settle(&shell, cx);
    for name in ["app", "notes"] {
        let (row, picture) = (
            bounds(cx, project_id(name)),
            bounds(cx, project_picture_id(name)),
        );
        assert_eq!(picture.size, size(px(18.), px(18.)));
        assert!(row.contains(&picture.center()) && row.size.height == px(34.));
    }
    let mark = |name: &str, cx: &mut VisualTestContext| {
        shell.read_with(cx, |s, cx| s.project(name).unwrap().read(cx).mark())
    };
    assert_eq!(mark("app", cx), None, "at rest");

    user.call("agent.send", json!({"agent": mine, "message": "ask me"}))
        .unwrap();
    until(&shell, cx, "its dot", |cx| {
        mark("app", cx) == Some(AgentState::NeedsYou)
    });
    assert_eq!(mark("notes", cx), None);
}

#[gpui_kit::test]
fn what_a_bot_s_session_waits_for_is_said_by_the_bot_and_not_by_the_project(
    cx: &mut TestAppContext,
) {
    let user = user();
    let ada = bot(&user, "Ada");
    let mcp = tools_of(&user, &ada);
    let theirs = launched(&user, &mcp, "Login");
    // The user puts it back under their eye: a request of its waits for them.
    user.call("agent.mode", json!({"agent": theirs, "mode": "ask"}))
        .unwrap();
    let (shell, cx) = window(&user, cx, (1280., 900.));
    until(&shell, cx, "the bot's session", |cx| {
        !of_bot(&shell, &ada, cx).0.is_empty()
    });
    let read = shell.read_with(cx, |s, _| {
        let mut read = s.snapshot().clone();
        for session in &mut read.sessions {
            session.mark = Some(AgentState::NeedsYou);
        }
        read
    });
    shell.read_with(cx, |s, _| s.send_update(Update::Snapshot(read, 0)));
    let mark = ElementId::Name(format!("bot-row-{ada}-mark").into());
    until(&shell, cx, "the bot's dot", |cx| present(cx, mark.clone()));
    let project = shell.read_with(cx, |s, cx| s.project("app").unwrap().read(cx).mark());
    assert_eq!(project, None);
}

#[gpui_kit::test]
fn its_head_and_its_foot_open_what_they_say(cx: &mut TestAppContext) {
    let user = user();
    let (shell, cx) = window(&user, cx, (1280., 900.));
    until(&shell, cx, "the project", |cx| {
        present(cx, project_id("app"))
    });
    settle(&shell, cx);
    let list = bounds(cx, "sidebar");
    // Its edge is in its width.
    assert_eq!(list.size.width, px(272. - 1.));
    assert_eq!(list.top(), px(0.), "no bar over it");
    for id in [
        "top-search",
        "settings",
        "machines",
        "services",
        "new-session",
    ] {
        assert!(list.contains(&bounds(cx, id).center()), "{id}");
    }
    assert!(list.contains(&bounds(cx, new_bot_id()).center()));

    click(&shell, cx, "machines");
    let tab = shell.read_with(cx, |s, _| s.selected().cloned());
    assert_eq!(tab, Some(Selection::Settings));
    assert!(present(cx, "machines-blocks"));
    cx.simulate_keystrokes("escape");
    settle(&shell, cx);
    click(&shell, cx, "services");
    let page = shell.read_with(cx, |s, _| s.selected().cloned());
    assert_eq!(page, Some(Selection::Services));
    click(&shell, cx, "top-search");
    assert!(shell.read_with(cx, |s, cx| s.switcher().read(cx).is_open()));
}

#[gpui_kit::test]
fn a_medium_window_has_a_narrower_list_and_a_narrow_one_a_bar_over_its_drawer(
    cx: &mut TestAppContext,
) {
    let user = user();
    let (shell, cx) = window(&user, cx, (1000., 900.));
    until(&shell, cx, "the project", |cx| {
        present(cx, project_id("app"))
    });
    settle(&shell, cx);
    assert_eq!(bounds(cx, "sidebar").size.width, px(236. - 1.));

    cx.simulate_resize(size(px(700.), px(900.)));
    settle(&shell, cx);
    assert!(!present(cx, "sidebar"), "it is a drawer");
    for id in [
        "open-tree",
        "top-search",
        "settings",
        "machines",
        "services",
    ] {
        assert!(bounds(cx, id).bottom() <= px(40.), "{id}");
    }
    assert!(bounds(cx, new_bot_id()).bottom() <= px(40.));
    click(&shell, cx, "open-tree");
    assert!(present(cx, project_id("app")) && present(cx, SESSIONS_HEADING));
}

#[gpui_kit::test]
fn a_section_folds_over_frames_and_comes_back(cx: &mut TestAppContext) {
    let user = user();
    let (shell, cx) = filled(&user, cx, (6, 5, 1));
    for (heading, block) in [
        (SESSIONS_HEADING, sessions_scroll_id()),
        (PROJECTS_HEADING, flottille_window::tree::projects_fold_id()),
    ] {
        let height = |cx: &mut VisualTestContext| {
            let block = block.clone();
            cx.update(|window, _| {
                window
                    .try_find(block)
                    .map_or(0., |found| f32::from(found.bounds().size.height))
            })
        };
        let full = height(cx);
        assert!(full > 100.);
        for open in [false, true] {
            cx.update(|window, cx| window.click(heading_fold_id(heading), cx));
            let mut heights = Vec::new();
            for _ in 0..40 {
                step(&shell, cx);
                heights.push(height(cx));
            }
            assert!(
                heights
                    .iter()
                    .filter(|h| **h > 1. && **h < full - 1.)
                    .count()
                    > 4,
                "{heading} to {open}: {heights:?}"
            );
            let last = *heights.last().unwrap();
            assert_eq!(last, if open { full } else { 0. }, "{heading}: {heights:?}");
        }
    }
}
