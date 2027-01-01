//! The scenarios of the window's shell (#11), on GPUI's test platform in front of a real daemon
//! whose agents are the fake ACP agent, with a throwaway user (temporary home and XDG folders).
//! No window opens on a screen.

use crate::common;

use flottille_window::state::AgentState;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use common::User;
use common::mcp::Mcp;
use flottille_core::workspace::StepState;
use flottille_window::Shell;
use flottille_window::actions::Changes;
use flottille_window::commands::ShellOf;
use flottille_window::composer::{Choice, Composer, PlaceChoice};
use flottille_window::conversation::Block;
use flottille_window::link::{self, Connect};
use flottille_window::model::{Place, Preparation};
use flottille_window::opening::{For, Opened, Unread, forget_edit};
use flottille_window::project::{NewWorkspace, PlaceBlock, ProjectPage};
use flottille_window::project_settings::{
    Dialog, ForgeKind, ProjectSettingsPage, Reveal, SECTIONS, TrackerKind,
};
use flottille_window::providers::next_read;
use flottille_window::session::{RailRow, Reply, SessionPage};
use flottille_window::settings::SettingsPage;
use flottille_window::shell::{Layout, Selection};
use flottille_window::state::{Mark, icon_id, mark_id};
use flottille_window::tree::{Part, project_id, session_id};
use gpui_design_system::Icon;
use gpui_design_system::omarchy::Environment;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{
    Bounds, Entity, Focusable as _, Pixels, TestAppContext, VisualTestContext, px, size,
};
use serde_json::json;

/// A user whose fake agent answers "ok", reads `.env` when asked to (a call the gate holds for
/// the user), asks the user a question when asked to, and works a few seconds when asked to.
fn user() -> User {
    let user = User::with_fake_agent();
    user.fake_script(json!({"turns": [
        {"when": "read the env", "do": [{"mcp": {"tool": "fs_read", "arguments": {"path": ".env"}}}]},
        {"when": "ask me", "do": [{"mcp": {"tool": "ask_user", "arguments": {"question": "Which database?"}}}]},
        {"when": "work a while", "do": [{"wait": 4000}, {"say": "done"}]},
        {"when": "work briefly", "do": [{"wait": 1000}, {"say": "done"}]},
        {"when": "work long", "do": [{"wait": 30000}, {"say": "done"}]}
    ]}));
    std::fs::write(user.path("os-release"), "NAME=Test\nID=test\n").unwrap();
    user
}

/// A project over a throwaway repository with a remote and a `.env`.
fn project(user: &User, name: &str) -> PathBuf {
    let folder = user.path(&format!("work/{name}"));
    user.git_init(&folder);
    std::fs::write(folder.join("README.md"), format!("{name}\n")).unwrap();
    std::fs::write(folder.join(".gitignore"), ".env\n").unwrap();
    std::fs::write(folder.join(".env"), "TOKEN=made-up-made-up\n").unwrap();
    user.git(&folder, &["add", "README.md", ".gitignore"]);
    user.git(&folder, &["commit", "--quiet", "-m", "start"]);
    let remote = user.path(&format!("remotes/{name}.git"));
    user.git(
        &user.path(""),
        &["init", "--quiet", "--bare", remote.to_str().unwrap()],
    );
    user.git(
        &folder,
        &["remote", "add", "origin", remote.to_str().unwrap()],
    );
    user.git(&folder, &["push", "--quiet", "origin", "main"]);
    user.call("project.add", json!({"folder": folder, "name": name}))
        .unwrap();
    folder
}

fn workspace(user: &User, project: &str, name: &str) {
    user.call(
        "workspace.create",
        json!({"project": project, "name": name}),
    )
    .unwrap();
    eventually("the workspace is ready", || {
        user.call("workspace.show", json!({"project": project, "name": name}))
            .unwrap()["state"]
            == "ready"
    });
}

/// Starts a session: a root agent with its first message. Its id.
fn start(user: &User, project: &str, workspace: Option<&str>, message: &str) -> String {
    let mut params = json!({"project": project, "message": message});
    if let Some(workspace) = workspace {
        params["workspace"] = json!(workspace);
    }
    let answer = user.call("agent.start", params).unwrap();
    let id = answer["agent"]["id"].as_str().unwrap().to_owned();
    eventually("the first turn ends", || {
        user.call("agent.list", json!({})).unwrap()["agents"]
            .as_array()
            .unwrap()
            .iter()
            .any(|a| a["id"] == id.as_str() && a["state"] == "idle")
    });
    id
}

fn send(user: &User, agent: &str, message: &str) {
    user.call("agent.send", json!({"agent": agent, "message": message}))
        .unwrap();
}

fn eventually(what: &str, check: impl Fn() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(20);
    while !check() {
        assert!(Instant::now() < deadline, "{what} never happened");
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// The window's shell in a test window of `width` × 800, following the user's daemon through
/// `connect`.
fn window<'a>(
    user: &User,
    connect: Connect,
    width: f32,
    cx: &'a mut TestAppContext,
) -> (Entity<Shell>, &'a mut VisualTestContext) {
    let env = Environment {
        os_release: user.path("os-release"),
        state_home: user.path("state"),
    };
    cx.update(|cx| flottille_window::init_with(env, cx));
    let (shell, cx) = cx.add_window_view(|window, cx| Shell::new_polled(connect, window, cx));
    cx.simulate_resize(size(px(width), px(800.)));
    (shell, cx)
}

/// Runs the window until `check` holds: takes what the link sent, then draws what changed
/// (nothing else), as a real frame would.
fn until(
    shell: &Entity<Shell>,
    cx: &mut VisualTestContext,
    what: &str,
    check: impl Fn(&mut VisualTestContext) -> bool,
) {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        shell.update_in(cx, |shell, window, cx| shell.poll(window, cx));
        cx.run_until_parked();
        // A frame as the platform asks for one: `Window::draw` alone builds again every view an
        // update touched, even one not notified.
        cx.update(|window, cx| window.simulate_next_frame(cx));
        cx.run_until_parked();
        if check(cx) {
            return;
        }
        assert!(Instant::now() < deadline, "{what} never happened");
        std::thread::sleep(Duration::from_millis(25));
    }
}

/// [`until`] for a wait that has no length of its own, only the end of what it is made while:
/// `going` is asked once a second, and a wait that comes to its end fails there, not on a clock
/// that a loaded machine overruns with nothing wrong.
fn until_while(
    shell: &Entity<Shell>,
    cx: &mut VisualTestContext,
    what: &str,
    going: impl Fn() -> bool,
    check: impl Fn(&mut VisualTestContext) -> bool,
) {
    let mut asked = Instant::now();
    loop {
        shell.update_in(cx, |shell, window, cx| shell.poll(window, cx));
        cx.run_until_parked();
        cx.update(|window, cx| window.simulate_next_frame(cx));
        cx.run_until_parked();
        if check(cx) {
            return;
        }
        if asked.elapsed() >= Duration::from_secs(1) {
            assert!(going(), "{what} never happened: what it waited in is over");
            asked = Instant::now();
        }
        std::thread::sleep(Duration::from_millis(25));
    }
}

/// [`until`] for what the window reads on a timer of its own (the page's runs, each second): the
/// test clock does not follow real time while the window is drawn, so the time that passes in
/// each wait passes on it too, as it would in a real window.
fn until_time_passes(
    shell: &Entity<Shell>,
    cx: &mut VisualTestContext,
    what: &str,
    check: impl Fn(&mut VisualTestContext) -> bool,
) {
    const STEP: Duration = Duration::from_millis(25);
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        shell.update_in(cx, |shell, window, cx| shell.poll(window, cx));
        cx.run_until_parked();
        cx.update(|window, cx| window.simulate_next_frame(cx));
        cx.run_until_parked();
        if check(cx) {
            return;
        }
        assert!(Instant::now() < deadline, "{what} never happened");
        std::thread::sleep(STEP);
        cx.executor().advance_clock(STEP);
    }
}

/// A fresh read of what the shell shows, on a connection of its own.
fn fresh(user: &User) -> flottille_window::model::Snapshot {
    link::read_once((user.connector())().unwrap()).unwrap()
}

/// Whether the window shows what a fresh read gives, whenever each was made (`bots_read_at`).
fn as_fresh(shell: &Shell, user: &User) -> bool {
    let fresh = flottille_window::model::Snapshot {
        bots_read_at: shell.snapshot().bots_read_at,
        ..fresh(user)
    };
    shell.snapshot() == &fresh
}

fn mark_of(shell: &Entity<Shell>, id: &str, cx: &mut VisualTestContext) -> Option<AgentState> {
    shell.read_with(cx, |shell, cx| {
        shell.session(id).and_then(|row| row.read(cx).mark())
    })
}

#[test]
fn a_session_whose_first_message_is_hello_is_not_titled_hello() {
    let user = user();
    project(&user, "atlas");
    let lead = start(&user, "atlas", None, "Hello");

    let title = fresh(&user).session(&lead).unwrap().title.clone();

    assert_ne!(title, "Hello");
    assert_eq!(title, format!("agent {lead}"), "the neutral title");
}

#[test]
fn the_title_of_a_session_that_began_with_a_greeting_follows_the_first_message_that_is_more_than_one()
 {
    let user = user();
    project(&user, "atlas");
    let lead = start(&user, "atlas", None, "Hello");
    send(&user, &lead, "thanks");
    send(&user, &lead, "Fix the login form\nit loses its focus");
    eventually("the turns end", || {
        user.call("agent.list", json!({})).unwrap()["agents"]
            .as_array()
            .unwrap()
            .iter()
            .any(|a| a["id"] == lead.as_str() && a["state"] == "idle")
            && user.call("agent.show", json!({"agent": lead})).unwrap()["events"]
                .as_array()
                .unwrap()
                .iter()
                .filter(|e| e["name"] == "agent.turn_ended")
                .count()
                == 3
    });

    // Read from scratch, as a window just opened does.
    assert_eq!(
        fresh(&user).session(&lead).unwrap().title,
        "Fix the login form"
    );
}

#[gpui_kit::test]
fn two_projects_with_their_sessions_in_one_list_each_appear_in_the_tree(cx: &mut TestAppContext) {
    let user = user();
    project(&user, "atlas");
    project(&user, "notes");
    workspace(&user, "atlas", "export-csv");
    let in_main = start(&user, "atlas", None, "Release notes for 2.4");
    let in_workspace = start(&user, "atlas", Some("export-csv"), "CSV export by tenant");
    let in_notes = start(&user, "notes", None, "Offline sync spike");
    let (shell, cx) = window(&user, Arc::new(user.connector()), 1280., cx);

    until(&shell, cx, "the three sessions are shown", |cx| {
        cx.update(|window, _| {
            [&in_main, &in_workspace, &in_notes]
                .iter()
                .all(|id| window.try_find(session_id(id)).is_some())
        })
    });
    cx.update(|window, _| {
        for id in [project_id("atlas"), project_id("notes")] {
            assert!(window.try_find(id.clone()).is_some(), "{id:?} is not shown");
        }
        // The sessions of every project are one list, over the projects.
        let x = |id| window.find(id).bounds().origin.x;
        let y = |id| window.find(id).bounds().origin.y;
        assert_eq!(x(session_id(&in_main)), x(project_id("atlas")));
        assert!(y(session_id(&in_notes)) < y(project_id("atlas")));
        assert_eq!(
            x(session_id(&in_main)),
            x(session_id(&in_workspace)),
            "main's sessions and a workspace's sit at the same level"
        );
    });
    let sessions_of = |project: &str, cx: &mut VisualTestContext| {
        shell.read_with(cx, |shell, cx| {
            shell
                .sessions_in(project, cx)
                .iter()
                .map(|row| row.read(cx).title().to_owned())
                .collect::<Vec<_>>()
        })
    };
    // The one that moved last first: the workspace's, started after main's.
    assert_eq!(
        sessions_of("atlas", cx),
        ["CSV export by tenant", "Release notes for 2.4"]
    );
    assert_eq!(sessions_of("notes", cx), ["Offline sync spike"]);
}

#[gpui_kit::test]
fn a_session_that_starts_waiting_marks_its_row_and_its_folded_project_and_the_count_goes_up(
    cx: &mut TestAppContext,
) {
    let user = user();
    project(&user, "atlas");
    let id = start(&user, "atlas", None, "Sessions expire too early");
    let (shell, cx) = window(&user, Arc::new(user.connector()), 1280., cx);
    until(&shell, cx, "the session is shown", |cx| {
        cx.update(|window, _| window.try_find(session_id(&id)).is_some())
    });
    assert_eq!(shell.read_with(cx, |s, cx| s.top().read(cx).waiting()), 0);

    let project = shell.read_with(cx, |shell, _| shell.project("atlas").unwrap().clone());
    assert_eq!(project.read_with(cx, |p, _| p.mark()), None);

    send(&user, &id, "read the env");
    // The mark and the count come from two answers: one snapshot can hold the first alone.
    until(&shell, cx, "the session waits for the user", |cx| {
        mark_of(&shell, &id, cx) == Some(AgentState::NeedsYou)
            && shell.read_with(cx, |s, cx| s.top().read(cx).waiting()) == 1
    });
    assert_eq!(
        project.read_with(cx, |p, _| p.mark()),
        Some(AgentState::NeedsYou),
        "its project has a dot"
    );
    assert_eq!(shell.read_with(cx, |s, cx| s.top().read(cx).waiting()), 1);
    cx.update(|window, cx| window.render_frame(cx));
    let shown = cx.update(|window, _| window.find_all(icon_id(AgentState::NeedsYou)).len());
    assert_eq!(
        shown, 3,
        "the row and the project show the mark, and the session's row on the project page"
    );
}

#[gpui_kit::test]
fn a_root_s_question_marks_its_session_and_is_counted_until_the_user_writes(
    cx: &mut TestAppContext,
) {
    let user = user();
    project(&user, "atlas");
    let id = start(&user, "atlas", None, "Sessions expire too early");
    let (shell, cx) = window(&user, Arc::new(user.connector()), 1280., cx);
    until(&shell, cx, "the session is shown", |cx| {
        cx.update(|window, _| window.try_find(session_id(&id)).is_some())
    });

    send(&user, &id, "ask me");
    // That its first turn is done is in the bell too, and waits for nothing.
    let asked = |s: &Shell| {
        let mut waiting = s.snapshot().bell.iter().filter(|item| item.needs_you);
        waiting.next().cloned()
    };
    // The mark comes from `agent.trees` and the count from `agent.list` and the question's own
    // read: one snapshot can hold the first and not yet the others.
    until(&shell, cx, "the question waits for the user", |cx| {
        mark_of(&shell, &id, cx) == Some(AgentState::NeedsYou)
            && shell.read_with(cx, |s, cx| {
                s.top().read(cx).waiting() == 1
                    && asked(s).is_some_and(|item| item.detail == "Which database?")
            })
    });
    assert_eq!(shell.read_with(cx, |s, cx| s.top().read(cx).waiting()), 1);
    let item = shell.read_with(cx, |s, _| asked(s)).unwrap();
    assert_eq!(item.session.as_deref(), Some(id.as_str()));
    assert_eq!(item.detail, "Which database?");

    // Written with its card in front of the user (#2219).
    let tree = user.call("agent.tree", json!({"agent": id})).unwrap();
    let asked = tree["agents"][0]["questions"][0]["seq"].clone();
    user.call(
        "agent.send",
        json!({"agent": id, "message": "postgres", "seen": [asked]}),
    )
    .unwrap();
    until(&shell, cx, "the answer is taken", |cx| {
        shell.read_with(cx, |s, cx| s.top().read(cx).waiting()) == 0
            && mark_of(&shell, &id, cx) != Some(AgentState::NeedsYou)
    });
}

#[gpui_kit::test]
fn one_session_changing_state_redraws_its_row_and_not_the_others(cx: &mut TestAppContext) {
    let user = user();
    project(&user, "atlas");
    workspace(&user, "atlas", "login");
    let quiet = [
        start(&user, "atlas", None, "First"),
        start(&user, "atlas", None, "Second"),
        start(&user, "atlas", Some("login"), "Third"),
    ];
    let busy = start(&user, "atlas", Some("login"), "Fourth");
    let (shell, cx) = window(&user, Arc::new(user.connector()), 1280., cx);
    until(&shell, cx, "the sessions are shown", |cx| {
        cx.update(|window, _| window.try_find(session_id(&busy)).is_some())
    });
    // Atlas's page is open, its details and its lists read: an answer that lands later draws it.
    until(&shell, cx, "the page has its details", |cx| {
        page_of(&shell, cx).read_with(cx, |page, cx| {
            page.chips() == ["atlas · main"]
                && page.repositories().read(cx).repositories().is_some()
                && page.tasks().read(cx).tasks().is_some()
        })
    });
    let renders = |id: &str, cx: &mut VisualTestContext| {
        shell.read_with(cx, |s, cx| s.session(id).unwrap().read(cx).renders())
    };
    let page = page_of(&shell, cx);
    let composer = composer_of(&shell, "atlas", cx);
    let page_and_composer = |cx: &mut VisualTestContext| {
        (
            page.read_with(cx, |p, _| p.renders()),
            composer.read_with(cx, |c, _| c.renders()),
        )
    };
    // At rest: the window is polled for longer than the details' period and nothing is drawn
    // again. What the daemon still tells the page when the machine is slow is drawn before the
    // counts are taken, not between them.
    let everything = |cx: &mut VisualTestContext| {
        let rows: Vec<usize> = quiet.iter().map(|id| renders(id, cx)).collect();
        (rows, renders(&busy, cx), page_and_composer(cx))
    };
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        assert!(Instant::now() < deadline, "the window never came to rest");
        settle(cx);
        let counted = everything(cx);
        let until_then = Instant::now() + Duration::from_millis(1200);
        until(&shell, cx, "a period of the details passes", |_| {
            Instant::now() >= until_then
        });
        settle(cx);
        if everything(cx) == counted {
            break;
        }
    }
    let before: Vec<usize> = quiet.iter().map(|id| renders(id, cx)).collect();
    let busy_before = renders(&busy, cx);
    let page_and_composer_before = page_and_composer(cx);

    send(&user, &busy, "work a while");
    until(&shell, cx, "the session runs", |cx| {
        mark_of(&shell, &busy, cx) == Some(AgentState::Running)
    });
    until(&shell, cx, "the session is at rest again", |cx| {
        mark_of(&shell, &busy, cx).is_none()
    });

    assert!(renders(&busy, cx) > busy_before, "its row is drawn again");
    let after: Vec<usize> = quiet.iter().map(|id| renders(id, cx)).collect();
    assert_eq!(after, before, "the other rows are not drawn again");
    assert_eq!(
        page_and_composer(cx),
        page_and_composer_before,
        "nor the project's page, nor its composer"
    );
}

#[gpui_kit::test]
fn the_shell_drawn_again_leaves_the_project_s_composer_as_it_is(cx: &mut TestAppContext) {
    let user = user();
    project(&user, "atlas");
    let (shell, cx) = window(&user, Arc::new(user.connector()), 1280., cx);
    until(&shell, cx, "the page has its details", |cx| {
        shell.read_with(cx, |s, cx| {
            s.main().read(cx).project_page().is_some_and(|page| {
                let page = page.read(cx);
                page.chips() == ["atlas · main"] && page.tasks().read(cx).tasks().is_some()
            })
        })
    });
    shell.update_in(cx, |s, window, cx| s.new_session_in("atlas", window, cx));
    let composer = composer_of(&shell, "atlas", cx);
    let renders = |cx: &mut VisualTestContext| composer.read_with(cx, |c, _| c.renders());
    // At rest first: what the daemon still says is drawn before the count is taken.
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        assert!(Instant::now() < deadline, "the window never came to rest");
        settle(cx);
        let counted = renders(cx);
        let until_then = Instant::now() + Duration::from_millis(1200);
        until(&shell, cx, "a period of the details passes", |_| {
            Instant::now() >= until_then
        });
        settle(cx);
        if renders(cx) == counted {
            break;
        }
    }
    // An answer that came late (a draft that is none, places that are the same) updates the composer
    // and changes nothing of it: the next frame of the shell builds it once for that, and is drawn
    // before the count.
    composer.update(cx, |_, _| {});
    shell.update(cx, |_, cx| cx.notify());
    settle(cx);
    let before = renders(cx);

    // The shell is drawn again at each change of the sessions, its sidebar's rows: the composer
    // inside the project's page reads nothing of it while it draws.
    shell.update(cx, |_, cx| cx.notify());
    settle(cx);

    assert_eq!(renders(cx), before, "the composer is not drawn again");
}

#[gpui_kit::test]
fn when_the_daemon_is_restarted_the_window_reconnects_and_catches_up_without_a_gap(
    cx: &mut TestAppContext,
) {
    let user = user();
    project(&user, "atlas");
    let first = start(&user, "atlas", None, "Before the restart");
    // The window's way to the daemon, which the test closes while it changes things.
    let closed = Arc::new(AtomicBool::new(false));
    let connector = user.connector();
    let gate = closed.clone();
    let connect: Connect = Arc::new(move || {
        if gate.load(Ordering::SeqCst) {
            return Err(std::io::Error::other("closed by the test"));
        }
        connector()
    });
    let (shell, cx) = window(&user, connect, 1280., cx);
    until(&shell, cx, "the session is shown", |cx| {
        cx.update(|window, _| window.try_find(session_id(&first)).is_some())
    });

    closed.store(true, Ordering::SeqCst);
    let stopped = user.run(&["daemon", "stop"]);
    assert!(
        stopped.status.success(),
        "daemon stop failed: {}\nthe daemon's log:\n{}",
        String::from_utf8_lossy(&stopped.stderr),
        std::fs::read_to_string(user.path("state/flottille/daemon.log")).unwrap_or_default()
    );
    until(&shell, cx, "the window sees the daemon gone", |cx| {
        !shell.read_with(cx, |s, cx| s.top().read(cx).online())
    });
    // A new daemon, and changes the window has not seen.
    project(&user, "notes");
    let second = start(&user, "notes", None, "After the restart");
    send(&user, &second, "read the env");
    eventually("the request is held", || {
        !user.call("approval.list", json!({})).unwrap()["requests"]
            .as_array()
            .unwrap()
            .is_empty()
    });
    closed.store(false, Ordering::SeqCst);

    until(&shell, cx, "the window catches up", |cx| {
        shell.read_with(cx, |s, _| as_fresh(s, &user))
    });
    assert!(shell.read_with(cx, |s, cx| s.top().read(cx).online()));
    assert_eq!(mark_of(&shell, &second, cx), Some(AgentState::NeedsYou));
    let seen = shell.read_with(cx, |s, _| s.seen().clone());
    assert_eq!(seen.gaps.load(Ordering::SeqCst), 0, "no event was missed");
    let latest = (user.connector())().unwrap();
    let mut conn = std::io::BufReader::new(latest.try_clone().unwrap());
    use std::io::{BufRead, Write};
    writeln!(
        &latest,
        r#"{{"id":"1","method":"events.watch","params":{{}}}}"#
    )
    .unwrap();
    let mut line = String::new();
    conn.read_line(&mut line).unwrap();
    let answer: serde_json::Value = serde_json::from_str(&line).unwrap();
    assert_eq!(
        seen.last_seq.load(Ordering::SeqCst),
        answer["result"]["after"].as_u64().unwrap(),
        "the window saw every event up to the last"
    );
}

#[gpui_kit::test]
fn a_narrow_window_has_its_list_closed_to_its_faces_and_its_rail_a_drawer(cx: &mut TestAppContext) {
    let user = user();
    project(&user, "atlas");
    let id = start(&user, "atlas", None, "On a portrait screen");
    let (shell, cx) = window(&user, Arc::new(user.connector()), 720., cx);
    until(&shell, cx, "the session is known", |cx| {
        shell.read_with(cx, |s, _| s.session(&id).is_some())
    });
    settle(cx);
    assert_eq!(shell.read_with(cx, |s, _| s.layout()), Layout::Narrow);
    assert!(
        cx.update(|window, _| window.try_find(session_id(&id)).is_none()),
        "the rows are not drawn beside the page"
    );
    let button = Part::Sessions.button_id();
    cx.update(|window, cx| window.click(button.clone(), cx));
    settle(cx);
    cx.update(|window, cx| window.click(session_id(&id), cx));
    settle(cx);
    assert_eq!(
        shell.read_with(cx, |s, _| s.selected().cloned()),
        Some(Selection::Session(id.clone()))
    );
    assert!(
        cx.update(|window, _| window.try_find(session_id(&id)).is_none()),
        "a choice closes the panel"
    );

    // Wider again: the list is open beside the page, the rail of a session a drawer.
    cx.simulate_resize(size(px(1000.), px(800.)));
    until(&shell, cx, "the layout follows the width", |cx| {
        shell.read_with(cx, |s, _| s.layout()) == Layout::Medium
    });
    settle(cx);
    assert!(cx.update(|window, _| window.try_find(session_id(&id)).is_some()));
    assert!(cx.update(|window, _| window.try_find(button).is_none()));
    assert!(cx.update(|window, _| window.try_find("open-rail").is_some()));
    cx.simulate_resize(size(px(1300.), px(800.)));
    until(&shell, cx, "three columns", |cx| {
        shell.read_with(cx, |s, _| s.layout()) == Layout::Wide
    });
    cx.update(|window, cx| window.render_frame(cx));
    assert!(cx.update(|window, _| window.try_find("open-rail").is_none()));
}

#[gpui_kit::test]
fn the_narrow_session_opens_its_rail_with_a_panel_icon_labelled_session_details(
    cx: &mut TestAppContext,
) {
    let user = user();
    project(&user, "atlas");
    let id = start(&user, "atlas", None, "On a portrait screen");
    let (shell, cx) = window(&user, Arc::new(user.connector()), 720., cx);
    until(&shell, cx, "the session is known", |cx| {
        shell.read_with(cx, |s, _| s.session(&id).is_some())
    });
    settle(cx);
    cx.update(|window, cx| window.click(Part::Sessions.button_id(), cx));
    settle(cx);
    cx.update(|window, cx| window.click(session_id(&id), cx));
    until(&shell, cx, "the session's page is open", |cx| {
        session_page(&shell, cx).read_with(cx, |page, cx| {
            !page.conversation().read(cx).rows().is_empty()
        })
    });
    let page = session_page(&shell, cx);
    cx.update(|window, cx| window.render_frame(cx));

    assert!(
        cx.update(|window, _| window.try_find(Icon::PanelRight.glyph_id()).is_some()),
        "the rail button draws the panel icon"
    );
    assert!(
        !page.read_with(cx, |p, cx| p.drawer().read(cx).is_open()),
        "the rail is closed at first"
    );

    cx.update(|window, cx| window.hover("open-rail", cx));
    settle(cx);
    settle(cx);
    let tip = cx.update(|window, _| {
        window
            .try_find("open-rail-tooltip")
            .and_then(|found| found.label().map(str::to_owned))
    });
    assert_eq!(tip.as_deref(), Some("Session details"));

    cx.update(|window, cx| window.click("open-rail", cx));
    settle(cx);
    assert!(
        page.read_with(cx, |p, cx| p.drawer().read(cx).is_open()),
        "a click opens the rail"
    );
}

// The project page (#12).

/// A recipe step for every new workspace of `project`: `sh <script>`, the script holding `body`.
fn recipe(user: &User, project: &str, body: &str) {
    let script = user.path(&format!("tools/{project}-recipe.sh"));
    std::fs::create_dir_all(script.parent().unwrap()).unwrap();
    std::fs::write(&script, body).unwrap();
    let file = user.project_file(project);
    let mut text = std::fs::read_to_string(&file).unwrap();
    text.push_str(&format!(
        "\n[[recipe]]\nrun = \"sh {}\"\n",
        script.display()
    ));
    std::fs::write(file, text).unwrap();
}

/// A place's ▶ Run a task here, then the task picked in its list, as the user does.
fn run_here(place: &str, task: &str, cx: &mut VisualTestContext) {
    let row = format!("place-row-{place}");
    cx.update(|window, cx| window.hover(row, cx));
    settle(cx);
    let menu = format!("place-run-{place}");
    cx.update(|window, cx| window.click(menu, cx));
    settle(cx);
    let entry = format!("place-run-{place}-{task}");
    cx.update(|window, cx| window.click(entry, cx));
}

/// Unfolds Work's `N ended runs`.
fn unfold_ended_runs(cx: &mut VisualTestContext) {
    cx.update(|window, cx| window.click("project-ended-runs", cx));
    settle(cx);
}

fn page_of(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> Entity<ProjectPage> {
    shell
        .read_with(cx, |s, cx| s.main().read(cx).project_page().cloned())
        .expect("a project's page is open")
}

fn card_of(
    shell: &Entity<Shell>,
    place: Option<&str>,
    cx: &mut VisualTestContext,
) -> Option<Entity<PlaceBlock>> {
    let page = shell.read_with(cx, |s, cx| s.main().read(cx).project_page().cloned())?;
    page.read_with(cx, |page, cx| page.block(&place.map(str::to_owned), cx))
}

/// Lets the page's entrance and every other motion end, then draws.
/// Unfolds the group that holds the row `at`, when it is folded: its rows are drawn.
fn unfold(page: &Entity<SessionPage>, at: usize, cx: &mut VisualTestContext) {
    let groups = page.read_with(cx, |page, cx| page.conversation().read(cx).groups());
    let Some(group) = groups.into_iter().find(|group| group.contains(&at)) else {
        return;
    };
    let line = page
        .read_with(cx, |page, cx| page.conversation().read(cx).group_id(&group))
        .expect("a group's line");
    if cx.update(|window, _| window.find(line.clone()).expanded()) == Some(false) {
        cx.update(|window, cx| window.click(line, cx));
        settle(cx);
    }
}

/// Unfolds the group that holds the line of the request `number`, once the page has read the
/// conversation that holds it: a page knows a decision (an answer taken) before its conversation.
fn unfold_request(shell: &Entity<Shell>, number: u64, cx: &mut VisualTestContext) {
    let page = session_page(shell, cx);
    let line = Block::Approval { number };
    until(
        shell,
        cx,
        "the request's line is in the conversation",
        |cx| blocks(&page, cx).contains(&line),
    );
    let at = blocks(&page, cx).iter().position(|b| *b == line).unwrap();
    unfold(&page, at, cx);
}

fn settle(cx: &mut VisualTestContext) {
    for _ in 0..90 {
        cx.executor().advance_clock(Duration::from_millis(16));
        cx.update(|window, cx| window.simulate_next_frame(cx));
        cx.run_until_parked();
    }
    cx.update(|window, cx| window.draw(cx).clear(cx));
}

/// Moves the window's clock on by `by`, drawing a frame.
fn advance(cx: &mut VisualTestContext, by: Duration) {
    cx.executor().advance_clock(by);
    cx.update(|window, cx| window.simulate_next_frame(cx));
    cx.run_until_parked();
}

/// Types `text` in the field of a new session's dialog, opened by the page's button when it is not,
/// given the focus by a click as a user would.
fn type_task(text: &str, cx: &mut VisualTestContext) {
    if cx.update(|window, _| window.try_find("composer-field").is_none()) {
        cx.update(|window, cx| window.click("project-new-session", cx));
        settle(cx);
    }
    cx.update(|window, cx| window.click("composer-field", cx));
    cx.simulate_input(text);
}

fn titles_in(card: &Entity<PlaceBlock>, cx: &mut VisualTestContext) -> Vec<String> {
    card.read_with(cx, |card, _| {
        card.data()
            .sessions
            .iter()
            .map(|s| s.title.clone())
            .collect()
    })
}

#[gpui_kit::test]
fn the_page_lists_main_and_two_workspaces_with_their_sessions(cx: &mut TestAppContext) {
    let user = user();
    project(&user, "atlas");
    workspace(&user, "atlas", "export-csv");
    workspace(&user, "atlas", "login");
    start(&user, "atlas", None, "Release notes for 2.4");
    start(&user, "atlas", Some("export-csv"), "CSV export by tenant");
    start(&user, "atlas", Some("login"), "Sessions expire too early");
    start(&user, "atlas", Some("login"), "Review the refresh flow");
    let login = PathBuf::from(
        user.call(
            "workspace.show",
            json!({"project": "atlas", "name": "login"}),
        )
        .unwrap()["folder"]
            .as_str()
            .unwrap(),
    );
    std::fs::write(login.join("NOTES.md"), "one\ntwo\nthree\n").unwrap();
    // More new files than the daemon reads: the card says "at least".
    let generated = login.with_file_name("export-csv").join("generated");
    std::fs::create_dir_all(&generated).unwrap();
    for at in 0..1001 {
        std::fs::write(generated.join(format!("{at}.txt")), "x\n").unwrap();
    }
    let (shell, cx) = window(&user, Arc::new(user.connector()), 1280., cx);
    // The page is taller than 800 px: the last card stays in the window.
    cx.simulate_resize(size(px(1280.), px(1000.)));

    until(&shell, cx, "the page shows the lines changed", |cx| {
        card_of(&shell, Some("login"), cx).is_some_and(|card| {
            card.read_with(cx, |c, _| c.changes())
                == Some(Changes {
                    added: 3,
                    removed: 0,
                    capped: false,
                })
        })
    });
    assert_eq!(
        card_of(&shell, Some("export-csv"), cx).map(|card| card.read_with(cx, |c, _| c.changes())),
        Some(Some(Changes {
            added: 1000,
            removed: 0,
            capped: true
        }))
    );
    let page = page_of(&shell, cx);
    let places: Vec<Place> = page.read_with(cx, |page, cx| {
        page.blocks()
            .iter()
            .map(|card| card.read(cx).data().place.clone())
            .collect()
    });
    assert_eq!(
        places,
        [None, Some("login".into()), Some("export-csv".into())],
        "main first, then each workspace from the newest"
    );
    let cards = page.read_with(cx, |page, _| page.blocks().to_vec());
    assert_eq!(titles_in(&cards[0], cx), ["Release notes for 2.4"]);
    assert_eq!(titles_in(&cards[2], cx), ["CSV export by tenant"]);
    assert_eq!(
        titles_in(&cards[1], cx),
        ["Review the refresh flow", "Sessions expire too early"]
    );
    assert_eq!(
        cards[2].read_with(cx, |c, _| c.data().meta.clone()),
        Some("from main".to_owned())
    );
    assert_eq!(cards[0].read_with(cx, |c, _| c.data().meta.clone()), None);
    assert_eq!(
        page.read_with(cx, |page, _| page.chips()),
        ["atlas · main"],
        "a chip per repository with its branch"
    );
    settle(cx);
    cx.update(|window, _| {
        for id in [
            "place-main",
            "place-export-csv",
            "place-login",
            "place-new-session-login",
        ] {
            assert!(window.try_find(id).is_some(), "{id} is not shown");
        }
        let (main, workspace) = (
            window.find("place-main").bounds(),
            window.find("place-export-csv").bounds(),
        );
        assert_eq!(workspace.origin.x, main.origin.x, "one column");
        assert!(workspace.origin.y > main.origin.y);
    });

    // "New session here" on login points the composer there.
    cx.update(|window, cx| window.click("place-new-session-login", cx));
    let composer = composer_of(&shell, "atlas", cx);
    assert_eq!(
        composer.read_with(cx, |c, _| c.choice().clone()),
        Choice::Workspace("login".into())
    );
}

#[gpui_kit::test]
fn a_failing_recipe_shows_its_output_on_the_card(cx: &mut TestAppContext) {
    let user = user();
    project(&user, "atlas");
    recipe(
        &user,
        "atlas",
        "echo 'npm ERR! made-up failure in the install'\nexit 3\n",
    );
    let (shell, cx) = window(&user, Arc::new(user.connector()), 1280., cx);
    until(&shell, cx, "the page is shown", |cx| {
        shell.read_with(cx, |s, cx| s.main().read(cx).project_page().is_some())
    });
    settle(cx);

    cx.update(|window, cx| window.click("new-workspace", cx));
    cx.simulate_input("broken");
    cx.simulate_keystrokes("enter");

    until(&shell, cx, "the card shows the failure", |cx| {
        card_of(&shell, Some("broken"), cx).is_some_and(|card| {
            matches!(
                card.read_with(cx, |c, _| c.data().preparation.clone()),
                Preparation::Failed { .. }
            )
        })
    });
    let page = page_of(&shell, cx);
    let card = page.read_with(cx, |page, cx| {
        page.block(&Some("broken".into()), cx).unwrap()
    });
    let Preparation::Failed { output, .. } =
        card.read_with(cx, |c, _| c.data().preparation.clone())
    else {
        unreachable!()
    };
    assert!(
        output.contains("npm ERR! made-up failure in the install"),
        "{output}"
    );
    settle(cx);
    assert!(cx.update(|window, _| window.try_find("failure-output-broken").is_some()));
    let agents = user.call("agent.list", json!({})).unwrap();
    assert_eq!(agents["agents"], json!([]), "no session started");
    assert_eq!(
        shell.read_with(cx, |s, _| s.selected().cloned()),
        Some(Selection::Project("atlas".into())),
        "the page stays open"
    );
}

#[gpui_kit::test]
fn the_project_page_has_no_running_agents_tab(cx: &mut TestAppContext) {
    let user = user();
    project(&user, "atlas");
    let running = start(&user, "atlas", None, "CSV export by tenant");
    send(&user, &running, "work long");
    let (shell, cx) = window(&user, Arc::new(user.connector()), 1280., cx);
    until(&shell, cx, "a session runs", |cx| {
        mark_of(&shell, &running, cx) == Some(AgentState::Running)
    });
    open_project(&shell, "atlas", cx);
    cx.update(|window, _| {
        assert!(window.try_find("project-new-session").is_some());
        for gone in ["tab-task", "tab-running", "running-list"] {
            assert!(window.try_find(gone).is_none(), "{gone} is shown");
        }
        assert!(window.try_find(format!("running-{running}")).is_none());
    });
}

#[gpui_kit::test]
fn new_workspace_opens_a_modal_and_escape_closes_it(cx: &mut TestAppContext) {
    let user = user();
    project(&user, "atlas");
    start(&user, "atlas", None, "Release notes");
    user.call(
        "project.set_settings",
        json!({"name": "atlas",
            "tracker": {"kind": "jira", "site": "example.atlassian.net", "projects": ["ABC"]}}),
    )
    .unwrap();
    let (shell, cx) = window(&user, Arc::new(user.connector()), 1280., cx);
    open_project(&shell, "atlas", cx);
    until(&shell, cx, "main's card lists the session", |cx| {
        card_of(&shell, None, cx).is_some_and(|card| !titles_in(&card, cx).is_empty())
    });
    let form = shell
        .read_with(cx, |s, _| s.new_workspace_of("atlas").cloned())
        .unwrap();

    cx.update(|window, cx| window.click("new-workspace", cx));
    settle(cx);
    cx.update(|window, _| {
        let modal = window.find("new-workspace-modal").bounds();
        let viewport = window.viewport_size();
        assert!(
            (modal.center().x - viewport.width / 2.).abs() < px(1.),
            "centred"
        );
        assert!(window.find("new-workspace-modal-name").visible());
        assert!(window.find("new-workspace-modal-cancel").visible());
        assert!(window.find("create-workspace").visible());
    });
    // The caret is in the name: what is typed goes there.
    cx.simulate_input("login");
    assert_eq!(
        form.read_with(cx, |f, cx| f.name_field().read(cx).value().to_string()),
        "login"
    );
    cx.simulate_keystrokes("escape");
    assert!(!form.read_with(cx, |f, _| f.is_open()));
    cx.update(|window, cx| {
        window.render_frame(cx);
        assert!(
            window.try_find("new-workspace-modal").is_some()
                && window.try_find("new-workspace-modal-scrim").is_some(),
            "the modal and its backdrop leave before they go"
        );
    });
    settle(cx);
    cx.update(|window, _| {
        assert!(window.try_find("new-workspace-modal").is_none());
        assert!(window.try_find("new-workspace-modal-scrim").is_none());
        assert!(
            window.try_find("new-workspace-card").is_none(),
            "no dashed card"
        );
    });

    // The header's action opens it again, and Cancel closes it.
    cx.update(|window, cx| window.click("new-workspace", cx));
    settle(cx);
    assert!(form.read_with(cx, |f, _| f.is_open()));
    cx.update(|window, cx| window.click("new-workspace-modal-cancel", cx));
    assert!(!form.read_with(cx, |f, _| f.is_open()));
    assert!(
        user.call("workspace.list", json!({"project": "atlas"}))
            .unwrap()["workspaces"]
            .as_array()
            .unwrap()
            .is_empty(),
        "nothing was made"
    );
}

#[gpui_kit::test]
fn the_composer_has_no_new_task_row(cx: &mut TestAppContext) {
    let user = user();
    project(&user, "atlas");
    let (shell, cx) = window(&user, Arc::new(user.connector()), 1280., cx);
    open_composer(&shell, "atlas", cx);

    cx.update(|window, _| {
        let composer = window.find("composer-area").bounds();
        let field = window.find("composer-field").bounds();
        // Its border, and nothing above the field.
        assert!(
            field.origin.y - composer.origin.y <= px(10.),
            "a row sits above the field: {:?} below the composer's top",
            field.origin.y - composer.origin.y
        );
    });
}

#[gpui_kit::test]
fn main_has_no_second_line_and_a_workspace_keeps_where_it_comes_from(cx: &mut TestAppContext) {
    let user = user();
    project(&user, "atlas");
    workspace(&user, "atlas", "login");
    let (shell, cx) = window(&user, Arc::new(user.connector()), 1280., cx);
    until(&shell, cx, "the page shows both places", |cx| {
        card_of(&shell, Some("login"), cx).is_some()
    });
    settle(cx);

    cx.update(|window, _| assert!(window.try_find("place-main").is_some()));
    // `main` says what it is by its name and its icon; a workspace says where it starts from.
    assert_eq!(text_of("place-facts-main", cx), None);
    assert!(
        text_of("place-facts-login", cx).is_some_and(|line| line.starts_with("from main")),
        "{:?}",
        text_of("place-facts-login", cx)
    );
}

#[gpui_kit::test]
fn the_place_picker_s_new_workspace_opens_the_same_modal_as_the_page_s_action(
    cx: &mut TestAppContext,
) {
    let user = user();
    project(&user, "atlas");
    let (shell, cx) = window(&user, Arc::new(user.connector()), 1280., cx);
    open_project(&shell, "atlas", cx);
    let form = shell
        .read_with(cx, |s, _| s.new_workspace_of("atlas").cloned())
        .unwrap();
    let composer = composer_of(&shell, "atlas", cx);

    cx.update(|window, cx| window.click("new-workspace", cx));
    settle(cx);
    let from_page = cx.update(|window, _| window.find("new-workspace-modal").bounds());
    cx.simulate_keystrokes("escape");
    settle(cx);
    assert!(!form.read_with(cx, |f, _| f.is_open()));

    shell.update_in(cx, |s, window, cx| s.new_session_in("atlas", window, cx));
    settle(cx);
    cx.update(|window, cx| window.click("place-picker", cx));
    cx.update(|window, cx| window.click("place-choice-new", cx));
    settle(cx);
    assert!(
        form.read_with(cx, |f, _| f.is_open()),
        "the page's form is open"
    );
    cx.update(|window, _| {
        assert_eq!(
            window.find("new-workspace-modal").bounds(),
            from_page,
            "the same modal"
        );
        assert!(
            window.try_find("new-workspace-name").is_none(),
            "no inline input is left in the picker"
        );
    });
    assert_eq!(
        composer.read_with(cx, |c, _| c.choice().clone()),
        Choice::Main,
        "the picker keeps its place"
    );
    // The caret is in the modal's name, and Enter makes the workspace there.
    cx.simulate_input("from-picker");
    cx.simulate_keystrokes("enter");
    until(
        &shell,
        cx,
        "the workspace is made and the modal closes",
        |cx| !form.read_with(cx, |f, _| f.is_open()),
    );
    assert_eq!(
        user.call("workspace.list", json!({"project": "atlas"}))
            .unwrap()["workspaces"][0]["name"],
        "from-picker"
    );
}

#[gpui_kit::test]
fn a_workspace_made_from_the_composer_s_picker_becomes_its_place(cx: &mut TestAppContext) {
    let user = user();
    project(&user, "atlas");
    let (shell, cx) = window(&user, Arc::new(user.connector()), 1280., cx);
    open_project(&shell, "atlas", cx);
    let form = shell
        .read_with(cx, |s, _| s.new_workspace_of("atlas").cloned())
        .unwrap();
    let composer = composer_of(&shell, "atlas", cx);

    shell.update_in(cx, |s, window, cx| s.new_session_in("atlas", window, cx));
    settle(cx);
    cx.update(|window, cx| window.click("place-picker", cx));
    cx.update(|window, cx| window.click("place-choice-new", cx));
    settle(cx);
    cx.simulate_input("from-picker");
    cx.simulate_keystrokes("enter");
    until(
        &shell,
        cx,
        "the composer's place is the workspace it asked for",
        |cx| {
            composer.read_with(cx, |c, _| c.choice().clone())
                == Choice::Workspace("from-picker".into())
        },
    );
    assert!(!form.read_with(cx, |f, _| f.is_open()), "the modal closed");
}

#[gpui_kit::test]
fn a_workspace_made_from_the_page_s_action_leaves_the_composer_s_place(cx: &mut TestAppContext) {
    let user = user();
    project(&user, "atlas");
    let (shell, cx) = window(&user, Arc::new(user.connector()), 1280., cx);
    open_project(&shell, "atlas", cx);
    let form = shell
        .read_with(cx, |s, _| s.new_workspace_of("atlas").cloned())
        .unwrap();
    let composer = composer_of(&shell, "atlas", cx);

    // Opened from the picker first, then closed: the page's own action must not inherit it.
    shell.update_in(cx, |s, window, cx| s.new_session_in("atlas", window, cx));
    settle(cx);
    cx.update(|window, cx| window.click("place-picker", cx));
    cx.update(|window, cx| window.click("place-choice-new", cx));
    settle(cx);
    // The form first, then the dialog it was asked from.
    for _ in 0..2 {
        cx.simulate_keystrokes("escape");
        settle(cx);
    }
    cx.update(|window, cx| window.click("new-workspace", cx));
    settle(cx);
    cx.simulate_input("from-page");
    cx.simulate_keystrokes("enter");
    until(&shell, cx, "the workspace is made", |cx| {
        !form.read_with(cx, |f, _| f.is_open())
    });
    until(&shell, cx, "the place of the workspace is shown", |cx| {
        cx.update(|window, _| window.try_find("place-from-page").is_some())
    });
    assert_eq!(
        composer.read_with(cx, |c, _| c.choice().clone()),
        Choice::Main,
        "the composer's place did not move"
    );
}

/// The height of the composer's field once its text is `text`.
fn field_height(composer: &Entity<Composer>, text: &str, cx: &mut VisualTestContext) -> f32 {
    let field = composer.read_with(cx, |c, _| c.field().clone());
    field.update_in(cx, |field, window, cx| field.set_value(text, window, cx));
    for _ in 0..4 {
        cx.update(|window, cx| window.render_frame(cx));
        cx.run_until_parked();
    }
    cx.update(|window, _| f32::from(window.find("composer-field").bounds().size.height))
}

#[gpui_kit::test]
fn the_composer_grows_line_by_line_up_to_a_limit_then_scrolls(cx: &mut TestAppContext) {
    let user = user();
    project(&user, "atlas");
    let (shell, cx) = window(&user, Arc::new(user.connector()), 1280., cx);
    open_composer(&shell, "atlas", cx);
    let composer = composer_of(&shell, "atlas", cx);
    let lines = |n: usize| vec!["a line of the task"; n].join("\n");

    // Padding 12 above and below; a line is 23 px; three lines at least, eight at most.
    let heights: Vec<f32> = [1, 2, 3, 4, 8, 9, 40]
        .map(|n| field_height(&composer, &lines(n), cx))
        .into();
    assert_eq!(
        heights,
        [93., 93., 93., 116., 208., 208., 208.],
        "one, two, three, four, eight, nine and forty lines"
    );
    let back = field_height(&composer, &lines(3), cx);
    assert_eq!(back, 93., "it shrinks with the text");

    // Typed, as a user does: a line at a time, with no gap left under the last one.
    field_height(&composer, "", cx);
    type_task("one", cx);
    let mut typed = Vec::new();
    for line in ["two", "three", "four"] {
        cx.simulate_keystrokes("shift-enter");
        cx.simulate_input(line);
        typed.push(field_height(&composer, &field_of(&composer, cx), cx));
    }
    assert_eq!(typed, [93., 93., 116.], "two, three and four typed lines");
}

#[gpui_kit::test]
fn the_project_pages_empty_composer_is_three_lines_high_and_the_replys_input_is_not_changed(
    cx: &mut TestAppContext,
) {
    let user = user();
    project(&user, "atlas");
    let (shell, cx) = window(&user, Arc::new(user.connector()), 1280., cx);
    open_composer(&shell, "atlas", cx);
    let composer = composer_of(&shell, "atlas", cx);
    // Padding 12 above and below, three lines of 23 px.
    assert_eq!(field_height(&composer, "", cx), 93., "no text");

    // The session's reply input keeps the height it had.
    cx.simulate_keystrokes("escape");
    settle(cx);
    let lead = start(&user, "atlas", None, "Release notes for 2.4");
    until(&shell, cx, "the session is in the tree", |cx| {
        cx.update(|window, _| window.try_find(session_id(&lead)).is_some())
    });
    cx.update(|window, cx| window.click(session_id(&lead), cx));
    until(&shell, cx, "the session's page is open", |cx| {
        cx.update(|window, _| window.try_find("reply-field").is_some())
    });
    settle(cx);
    let reply = cx.update(|window, _| f32::from(window.find("reply-field").bounds().size.height));
    assert_eq!(reply, REPLY_FIELD_HEIGHT, "the reply input, empty");
}

/// The height of the session's reply input with no text, as it was before the project page's
/// composer changed.
const REPLY_FIELD_HEIGHT: f32 = 60.;

#[gpui_kit::test]
fn typing_in_the_composer_does_not_redraw_the_page(cx: &mut TestAppContext) {
    let user = user();
    project(&user, "atlas");
    workspace(&user, "atlas", "login");
    start(&user, "atlas", None, "Release notes for 2.4");
    start(&user, "atlas", Some("login"), "Sessions expire too early");
    let (shell, cx) = window(&user, Arc::new(user.connector()), 1280., cx);
    until(&shell, cx, "the page shows its cards", |cx| {
        card_of(&shell, Some("login"), cx).is_some()
    });
    shell.update_in(cx, |s, window, cx| s.new_session_in("atlas", window, cx));
    settle(cx);
    // A click gives the field the focus, and a first key puts the window in keyboard mode: GPUI
    // draws the whole window again for each, once, which is not typing.
    cx.update(|window, cx| window.click("composer-field", cx));
    cx.simulate_keystrokes("right");
    settle(cx);
    let page = page_of(&shell, cx);
    let composer = composer_of(&shell, "atlas", cx);
    let cards = page.read_with(cx, |page, _| page.blocks().to_vec());
    let renders = |cx: &mut VisualTestContext| {
        (
            page.read_with(cx, |p, _| p.renders()),
            cards
                .iter()
                .map(|c| c.read_with(cx, |c, _| c.renders()))
                .collect::<Vec<_>>(),
            composer.read_with(cx, |c, _| c.renders()),
        )
    };
    let (page_before, cards_before, composer_before) = renders(cx);

    // Each key is drawn as the platform draws it, when the update is flushed.
    cx.simulate_input("Fix the timeout");
    cx.simulate_keystrokes("shift-enter");
    cx.simulate_input("and its test");
    // The second line made the field taller, so what is below it moved: drawn once more for that,
    // and once for the send button waking up in the composer.
    let (page_grown, cards_grown, composer_grown) = renders(cx);
    assert!(
        page_grown <= page_before + 1,
        "{page_grown} after {page_before}"
    );
    for (grown, before) in cards_grown.iter().zip(&cards_before) {
        assert!(grown <= &(before + 1), "{grown} after {before}");
    }
    assert!(
        composer_grown <= composer_before + 2,
        "DIAG {composer_grown} after {composer_before}"
    );
    cx.simulate_input(" and every other detail of it");

    let field = composer.read_with(cx, |c, cx| c.field().read(cx).value().to_string());
    assert_eq!(
        field, "Fix the timeout\nand its test and every other detail of it",
        "Shift+Enter makes a new line"
    );
    assert!(
        !composer.read_with(cx, |c, _| c.is_sending()),
        "nothing was sent"
    );
    let (page_after, cards_after, composer_after) = renders(cx);
    assert_eq!(
        page_after, page_grown,
        "the page is not drawn once a letter"
    );
    assert_eq!(cards_after, cards_grown, "nor its cards");
    assert_eq!(composer_after, composer_grown, "nor the composer");
}

fn composer_of(
    shell: &Entity<Shell>,
    project: &str,
    cx: &mut VisualTestContext,
) -> Entity<Composer> {
    shell
        .read_with(cx, |s, _| s.composer_of(project).cloned())
        .unwrap_or_else(|| panic!("{project}'s page has a composer"))
}

fn field_of(composer: &Entity<Composer>, cx: &mut VisualTestContext) -> String {
    composer.read_with(cx, |c, cx| c.field().read(cx).value().to_string())
}

/// Opens `project`'s page, as a click in the tree would, and lets its entrance end.
fn open_project(shell: &Entity<Shell>, project: &str, cx: &mut VisualTestContext) {
    shell.update_in(cx, |s, window, cx| {
        s.open(Selection::Project(project.into()), window, cx)
    });
    until(shell, cx, "the project's page is shown", |cx| {
        shell.read_with(cx, |s, cx| {
            s.main()
                .read(cx)
                .project_page()
                .is_some_and(|page| page.read(cx).name() == project)
        })
    });
    settle(cx);
}

/// Opens the dialog that starts a session of `project`, over its page.
fn open_composer(shell: &Entity<Shell>, project: &str, cx: &mut VisualTestContext) {
    open_project(shell, project, cx);
    shell.update_in(cx, |s, window, cx| s.new_session_in(project, window, cx));
    settle(cx);
}

/// Connects to the user's daemon through a relay that holds back the answer to every
/// `agent.start` for `delay`, then gives it as it came, or as a refusal saying `refuse`.
fn slow_start(user: &User, delay: Duration, refuse: Option<&'static str>) -> Connect {
    use std::collections::HashSet;
    use std::io::{BufRead, BufReader, Write};
    use std::os::unix::net::UnixStream;
    use std::sync::Mutex;
    let connect = user.connector();
    Arc::new(move || {
        let daemon = connect()?;
        let (window_side, relay_side) = UnixStream::pair()?;
        let starts: Arc<Mutex<HashSet<String>>> = Arc::default();
        let (mut to_daemon, from_window) = (daemon.try_clone()?, relay_side.try_clone()?);
        let marks = starts.clone();
        std::thread::spawn(move || {
            for line in BufReader::new(from_window).lines() {
                let Ok(line) = line else { return };
                let request: serde_json::Value = serde_json::from_str(&line).unwrap_or_default();
                if request["method"] == "agent.start" {
                    marks.lock().unwrap().insert(request["id"].to_string());
                }
                if writeln!(to_daemon, "{line}").is_err() {
                    return;
                }
            }
        });
        let mut to_window = relay_side;
        std::thread::spawn(move || {
            for line in BufReader::new(daemon).lines() {
                let Ok(line) = line else { return };
                let answer: serde_json::Value = serde_json::from_str(&line).unwrap_or_default();
                let mut line = line;
                if starts.lock().unwrap().remove(&answer["id"].to_string()) {
                    std::thread::sleep(delay);
                    if let Some(why) = refuse {
                        line = json!({"id": answer["id"], "error": {"code": "refused", "message": why}})
                            .to_string();
                    }
                }
                if writeln!(to_window, "{line}").is_err() {
                    return;
                }
            }
        });
        Ok(window_side)
    })
}

/// The methods whose answers a relay of [`holding_answers`] keeps from the window.
type Held = Arc<std::sync::Mutex<std::collections::HashSet<&'static str>>>;

/// Connects to the user's daemon through a relay that keeps the answers to the `methods` from the
/// window for as long as the test holds them: the daemon has answered, the window has not been
/// told. All are held at first; the test lets a method through by removing it from the set.
fn holding_answers(user: &User, methods: &[&'static str]) -> (Connect, Held) {
    use std::collections::HashMap;
    use std::io::{BufRead, BufReader, Write};
    use std::os::unix::net::UnixStream;
    use std::sync::Mutex;
    let connect = user.connector();
    let held: Held = Arc::new(Mutex::new(methods.iter().copied().collect()));
    let gates = held.clone();
    let relay: Connect = Arc::new(move || {
        let daemon = connect()?;
        let (window_side, relay_side) = UnixStream::pair()?;
        let asked: Arc<Mutex<HashMap<String, String>>> = Arc::default();
        let (mut to_daemon, from_window) = (daemon.try_clone()?, relay_side.try_clone()?);
        let marks = asked.clone();
        std::thread::spawn(move || {
            for line in BufReader::new(from_window).lines() {
                let Ok(line) = line else { return };
                let request: serde_json::Value = serde_json::from_str(&line).unwrap_or_default();
                if let Some(method) = request["method"].as_str() {
                    marks
                        .lock()
                        .unwrap()
                        .insert(request["id"].to_string(), method.to_owned());
                }
                if writeln!(to_daemon, "{line}").is_err() {
                    return;
                }
            }
        });
        let (mut to_window, gates) = (relay_side, gates.clone());
        std::thread::spawn(move || {
            for line in BufReader::new(daemon).lines() {
                let Ok(line) = line else { return };
                let answer: serde_json::Value = serde_json::from_str(&line).unwrap_or_default();
                let method = asked.lock().unwrap().remove(&answer["id"].to_string());
                let deadline = Instant::now() + Duration::from_secs(60);
                while let Some(method) = &method
                    && gates.lock().unwrap().contains(method.as_str())
                    && Instant::now() < deadline
                {
                    std::thread::sleep(Duration::from_millis(5));
                }
                if writeln!(to_window, "{line}").is_err() {
                    return;
                }
            }
        });
        Ok(window_side)
    });
    (relay, held)
}

/// Sends `task` from atlas's composer, to main.
fn send_to_main(task: &str, cx: &mut VisualTestContext) {
    type_task(task, cx);
    cx.update(|window, cx| window.click("send", cx));
}

#[gpui_kit::test]
fn a_session_started_after_switching_project_stays_with_its_project(cx: &mut TestAppContext) {
    let user = user();
    project(&user, "atlas");
    project(&user, "borealis");
    let (shell, cx) = window(
        &user,
        slow_start(&user, Duration::from_secs(2), None),
        1280.,
        cx,
    );
    open_project(&shell, "atlas", cx);
    send_to_main("Fix the login", cx);
    let atlas = composer_of(&shell, "atlas", cx);
    assert!(atlas.read_with(cx, |c, _| c.is_sending()));

    open_project(&shell, "borealis", cx);
    let borealis = composer_of(&shell, "borealis", cx);
    assert!(
        !borealis.read_with(cx, |c, _| c.is_sending()),
        "another project's send is not this one's"
    );
    assert_eq!(field_of(&borealis, cx), "", "nor its draft");
    type_task("A draft for borealis", cx);
    until(&shell, cx, "atlas's session started", |cx| {
        !atlas.read_with(cx, |c, _| c.is_sending())
    });

    assert_eq!(
        shell.read_with(cx, |s, _| s.selected().cloned()),
        Some(Selection::Project("borealis".into())),
        "the user is not pulled away from the page they opened"
    );
    assert_eq!(field_of(&borealis, cx), "A draft for borealis");
    assert!(borealis.read_with(cx, |c, _| c.error().is_none() && !c.is_sending()));
    let agents = user.call("agent.list", json!({})).unwrap();
    assert_eq!(agents["agents"].as_array().map(Vec::len), Some(1));
    assert_eq!(field_of(&atlas, cx), "", "atlas's field is emptied");
    cx.simulate_keystrokes("escape");
    settle(cx);
    open_composer(&shell, "atlas", cx);
    assert_eq!(
        shell.read_with(cx, |s, cx| s
            .new_session_form()
            .read(cx)
            .composer()
            .cloned()),
        Some(atlas),
        "atlas's dialog shows atlas's composer"
    );
}

#[gpui_kit::test]
fn a_send_that_fails_after_switching_project_says_so_on_its_project(cx: &mut TestAppContext) {
    let user = user();
    project(&user, "atlas");
    project(&user, "borealis");
    let slow = slow_start(&user, Duration::from_secs(2), Some("made-up failure"));
    let (shell, cx) = window(&user, slow, 1280., cx);
    open_project(&shell, "atlas", cx);
    send_to_main("Try the broken start", cx);
    let atlas = composer_of(&shell, "atlas", cx);

    open_project(&shell, "borealis", cx);
    let borealis = composer_of(&shell, "borealis", cx);
    type_task("A draft for borealis", cx);
    until(&shell, cx, "atlas's send failed", |cx| {
        atlas.read_with(cx, |c, _| c.error().is_some())
    });

    assert!(
        borealis.read_with(cx, |c, _| c.error().is_none() && !c.is_sending()),
        "the failure is not shown on another project"
    );
    assert_eq!(field_of(&borealis, cx), "A draft for borealis");
    assert_eq!(
        shell.read_with(cx, |s, _| s.selected().cloned()),
        Some(Selection::Project("borealis".into()))
    );
    open_project(&shell, "atlas", cx);
    assert_eq!(
        field_of(&atlas, cx),
        "Try the broken start",
        "atlas keeps its task, to send again"
    );
}

#[gpui_kit::test]
fn a_new_workspace_made_in_one_project_does_not_close_another_project_s_form(
    cx: &mut TestAppContext,
) {
    let user = user();
    project(&user, "atlas");
    project(&user, "borealis");
    workspace(&user, "borealis", "login");
    let (shell, cx) = window(&user, Arc::new(user.connector()), 1280., cx);
    open_project(&shell, "atlas", cx);
    let form_of = |project: &str, cx: &mut VisualTestContext| {
        shell
            .read_with(cx, |s, _| s.new_workspace_of(project).cloned())
            .unwrap()
    };
    let create = |form: &Entity<NewWorkspace>, cx: &mut VisualTestContext| {
        form.update_in(cx, |form, window, cx| form.open(window, cx));
        cx.simulate_input("login");
        cx.simulate_keystrokes("enter");
    };
    let atlas = form_of("atlas", cx);
    create(&atlas, cx);
    // Atlas's answer is not taken before borealis asks the same name.
    open_project(&shell, "borealis", cx);
    let borealis = form_of("borealis", cx);
    create(&borealis, cx);
    until(&shell, cx, "both were answered", |cx| {
        atlas.read_with(cx, |f, _| f.creating().is_none())
            && borealis.read_with(cx, |f, _| f.creating().is_none())
    });

    assert!(
        !atlas.read_with(cx, |f, _| f.is_open()),
        "atlas's workspace was made"
    );
    let (open, error) = borealis.read_with(cx, |f, _| (f.is_open(), f.error().map(str::to_owned)));
    assert!(open, "borealis's form stays open");
    assert!(
        error.is_some_and(|e| e.contains("login")),
        "and says why it was refused"
    );
}

#[gpui_kit::test]
fn a_turn_ending_in_another_project_does_not_ask_for_details(cx: &mut TestAppContext) {
    let user = user();
    project(&user, "atlas");
    project(&user, "borealis");
    let here = start(&user, "atlas", None, "Release notes for 2.4");
    let there = start(&user, "borealis", None, "Tidy the aliases");
    let (shell, cx) = window(&user, Arc::new(user.connector()), 1280., cx);
    open_project(&shell, "atlas", cx);
    until(&shell, cx, "the page has its details", |cx| {
        page_of(&shell, cx).read_with(cx, |page, _| page.chips()) == ["atlas · main"]
    });
    let asked = |cx: &mut VisualTestContext| shell.read_with(cx, |s, _| s.details_asked());
    let before = asked(cx);

    let turn = |id: &str, cx: &mut VisualTestContext| {
        send(&user, id, "work briefly");
        until(&shell, cx, "the session runs", |cx| {
            mark_of(&shell, id, cx) == Some(AgentState::Running)
        });
        until(&shell, cx, "its turn ended", |cx| {
            mark_of(&shell, id, cx).is_none()
        });
    };
    turn(&there, cx);
    assert_eq!(
        asked(cx),
        before,
        "borealis's work changes nothing on atlas's page"
    );

    turn(&here, cx);
    assert!(
        asked(cx) > before,
        "atlas's own work may have changed its lines"
    );
}

#[gpui_kit::test]
fn a_chosen_workspace_that_stops_being_ready_cannot_take_the_task(cx: &mut TestAppContext) {
    let user = user();
    project(&user, "atlas");
    workspace(&user, "atlas", "login");
    let (shell, cx) = window(&user, Arc::new(user.connector()), 1280., cx);
    until(&shell, cx, "the page shows login", |cx| {
        card_of(&shell, Some("login"), cx).is_some()
    });
    settle(cx);
    cx.update(|window, cx| window.click("place-new-session-login", cx));
    cx.simulate_input("Fix the timeout");
    let composer = composer_of(&shell, "atlas", cx);
    let places = |login_ready: bool| {
        vec![
            PlaceChoice {
                workspace: None,
                ready: true,
            },
            PlaceChoice {
                workspace: Some("login".into()),
                ready: login_ready,
            },
        ]
    };

    // What the next read says when login is prepared again.
    composer.update(cx, |c, cx| c.set_places(places(false), cx));
    cx.update(|window, cx| window.draw(cx).clear(cx));
    cx.update(|window, cx| window.click("send", cx));
    cx.simulate_keystrokes("enter");

    assert!(
        !composer.read_with(cx, |c, _| c.is_sending()),
        "nothing is sent to it, nor to main in its place"
    );
    assert_eq!(
        composer.read_with(cx, |c, _| (
            c.choice().clone(),
            c.blocked().map(str::to_owned)
        )),
        (
            Choice::Workspace("login".into()),
            Some("login is not ready: a session starts there once it is prepared".into())
        )
    );
    composer.update(cx, |c, cx| c.set_places(places(true), cx));
    assert_eq!(
        composer.read_with(cx, |c, _| c.blocked().map(str::to_owned)),
        None
    );
}

// The session page (#13): a lead and its workers, driven through their own MCP sessions as the
// fake agent would (`tests/tree.rs`), while the fake agent plays the turns (`HANG` keeps a worker
// mid-turn).

/// A user whose fake agent keeps a worker mid-turn when its brief says `HANG`, has it report when
/// the brief says `REPORT` (it then ends), and answers "ok" otherwise.
fn team_user() -> User {
    let user = User::with_fake_agent();
    user.fake_script(json!({"turns": [
        {"when": "HANG", "do": [{"hang": true}]},
        {"when": "REPORT", "do": [{"mcp": {"tool": "report", "arguments": {"text": "done"}}}]}
    ]}));
    std::fs::write(user.path("os-release"), "NAME=Test\nID=test\n").unwrap();
    user
}

/// The project `app`, its `.env` copied into its ready workspace `w`, and a lead the user started
/// there, its first turn ended: the lead's id, its MCP session and the workspace's folder.
fn lead_in_w(user: &User) -> (String, Mcp, PathBuf) {
    project(user, "app");
    let file = user.project_file("app");
    let mut text = std::fs::read_to_string(&file).unwrap();
    text.push_str("\n[[recipe]]\ncopy = [\".env\"]\n");
    std::fs::write(&file, text).unwrap();
    workspace(user, "app", "w");
    let folder = user
        .call("workspace.show", json!({"project": "app", "name": "w"}))
        .unwrap()["folder"]
        .as_str()
        .unwrap()
        .to_owned();
    let answer = user
        .call(
            "agent.run",
            json!({"project": "app", "workspace": "w", "message": "lead the work"}),
        )
        .unwrap();
    let id = answer["agent"]["id"].as_str().unwrap().to_owned();
    let mcp = mcp_session(user, |prompt| prompt.contains("You are the root"));
    eventually("the lead's first turn", || {
        user.call("agent.show", json!({"agent": id})).unwrap()["agent"]["state"] == "idle"
    });
    (id, mcp, PathBuf::from(folder))
}

/// The MCP session of the last agent session opened whose instructions `which` accepts.
fn mcp_session(user: &User, which: impl Fn(&str) -> bool) -> Mcp {
    let found = || {
        user.received_requests("session/new")
            .into_iter()
            .rev()
            .find(|opened| {
                which(
                    opened["params"]["_meta"]["claudeCode"]["options"]["systemPrompt"]["prompt"][2]
                        .as_str()
                        .unwrap_or_default(),
                )
            })
    };
    eventually("the session", || found().is_some());
    let server = found().unwrap()["params"]["mcpServers"][0].clone();
    Mcp::initialize(
        server["url"].as_str().unwrap(),
        server["headers"][0]["value"].as_str().unwrap(),
    )
}

/// Launches a worker of the lead's in `w`, kept mid-turn: its id and its MCP session.
fn worker(user: &User, lead: &Mcp, title: &str) -> (String, Mcp) {
    let id = worker_doing(lead, "HANG", title);
    let task = format!("Your task: {title}.");
    (id, mcp_session(user, |prompt| prompt.contains(&task)))
}

/// Launches a worker of the lead's in `w` whose brief starts with `what`: its id.
fn worker_doing(lead: &Mcp, what: &str, title: &str) -> String {
    let answer = lead.call(
        "agent_launch",
        json!({"kind": "child", "title": title, "brief": format!("{what} and {title}"), "workspace": "w"}),
    );
    assert!(!answer.error, "{}", answer.text);
    answer
        .text
        .split(|c: char| !c.is_ascii_alphanumeric())
        .find(|w| w.len() == 12 && w.chars().all(|c| c.is_ascii_hexdigit()))
        .unwrap()
        .to_owned()
}

/// The number of the request a held call's answer names.
fn held_number(answer: common::mcp::Answer) -> u64 {
    assert!(!answer.error, "{}", answer.text);
    let rest = answer
        .text
        .split_once("request #")
        .unwrap_or_else(|| panic!("not held: {}", answer.text))
        .1
        .to_owned();
    rest.split(|c: char| !c.is_ascii_digit())
        .next()
        .unwrap()
        .parse()
        .unwrap()
}

/// Opens the session of `lead` as a click on its row in the tree would, and waits for its page to
/// show its first rows.
fn open_session<'a>(
    user: &User,
    lead: &str,
    width: f32,
    cx: &'a mut TestAppContext,
) -> (Entity<Shell>, &'a mut VisualTestContext) {
    open_session_through(user, Arc::new(user.connector()), lead, width, cx)
}

/// [`open_session`], the window following the daemon through `connect`.
fn open_session_through<'a>(
    user: &User,
    connect: Connect,
    lead: &str,
    width: f32,
    cx: &'a mut TestAppContext,
) -> (Entity<Shell>, &'a mut VisualTestContext) {
    let (shell, cx) = window(user, connect, width, cx);
    until(&shell, cx, "the session is in the tree", |cx| {
        shell.read_with(cx, |s, _| s.session(lead).is_some())
    });
    // Its row unfolds into the tree: it is there to be clicked once it has.
    settle(cx);
    if width < flottille_window::shell::CLOSES {
        cx.update(|window, cx| window.click(Part::Sessions.button_id(), cx));
        settle(cx);
    }
    cx.update(|window, cx| window.click(session_id(lead), cx));
    until(
        &shell,
        cx,
        "the session's page shows its conversation",
        |cx| {
            session_page(&shell, cx).read_with(cx, |page, cx| {
                !page.conversation().read(cx).rows().is_empty() && !page.tree().is_empty()
            })
        },
    );
    (shell, cx)
}

fn session_page(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> Entity<SessionPage> {
    shell
        .read_with(cx, |s, cx| s.main().read(cx).session_page().cloned())
        .expect("a session's page is open")
}

fn rail_ids(page: &Entity<SessionPage>, cx: &mut VisualTestContext) -> Vec<String> {
    page.read_with(cx, |page, cx| {
        page.rail()
            .read(cx)
            .agents()
            .iter()
            .map(|a| a.id.clone())
            .collect()
    })
}

fn blocks(page: &Entity<SessionPage>, cx: &mut VisualTestContext) -> Vec<Block> {
    page.read_with(cx, |page, cx| {
        page.conversation().read(cx).blocks().to_vec()
    })
}

#[gpui_kit::test]
fn the_rail_shows_a_lead_and_two_workers(cx: &mut TestAppContext) {
    let user = team_user();
    let (lead, mcp, _) = lead_in_w(&user);
    let (first, _a) = worker(&user, &mcp, "build the form");
    let (second, _b) = worker(&user, &mcp, "write the tests");
    let (shell, cx) = open_session(&user, &lead, 1280., cx);
    let page = session_page(&shell, cx);

    until(&shell, cx, "the rail shows the three agents", |cx| {
        rail_ids(&page, cx).len() == 3
    });
    settle(cx);
    assert_eq!(
        rail_ids(&page, cx),
        [lead.clone(), first.clone(), second.clone()],
        "the lead first"
    );
    cx.update(|window, _| {
        let x = |id: &str| window.find(format!("rail-row-{id}")).bounds().origin.x;
        assert!(
            x(&first) > x(&lead),
            "a worker sits below its lead, indented"
        );
        assert_eq!(x(&first), x(&second));
        assert!(window.try_find(format!("elbow-{first}")).is_some());
    });
    let (names, states) = page.read_with(cx, |page, cx| {
        let rail = page.rail().read(cx);
        (
            rail.agents()
                .iter()
                .map(|a| a.name.clone())
                .collect::<Vec<_>>(),
            rail.agents()
                .iter()
                .map(|a| a.status.read(cx).state())
                .collect::<Vec<_>>(),
        )
    });
    assert_eq!(names, ["lead", "build the form", "write the tests"]);
    assert_eq!(
        states,
        [AgentState::Idle, AgentState::Running, AgentState::Running]
    );
}

/// The names over the agents' replies of the conversation shown, `None` where there is none.
fn authors(page: &Entity<SessionPage>, cx: &mut VisualTestContext) -> Vec<Option<String>> {
    page.read_with(cx, |page, cx| {
        page.conversation()
            .read(cx)
            .rows()
            .iter()
            .map(|row| row.read(cx))
            .filter(|row| matches!(row.block(), Block::Text { .. }))
            .map(|row| row.author().map(str::to_owned))
            .collect()
    })
}

#[gpui_kit::test]
fn a_root_agent_s_reply_has_no_label_while_a_child_s_has_its_name(cx: &mut TestAppContext) {
    let user = team_user();
    let (lead, mcp, _) = lead_in_w(&user);
    let answer = mcp.call(
        "agent_launch",
        json!({"kind": "child", "title": "draft the notes", "brief": "draft the notes", "workspace": "w"}),
    );
    assert!(!answer.error, "{}", answer.text);
    let child = answer
        .text
        .split(|c: char| !c.is_ascii_alphanumeric())
        .find(|w| w.len() == 12 && w.chars().all(|c| c.is_ascii_hexdigit()))
        .unwrap()
        .to_owned();
    eventually("the child replied", || {
        user.call("agent.show", json!({"agent": child})).unwrap()["agent"]["state"] == "idle"
    });
    let (shell, cx) = open_session(&user, &lead, 1280., cx);
    let page = session_page(&shell, cx);
    until(&shell, cx, "the child is in the rail", |cx| {
        rail_ids(&page, cx).contains(&child)
    });
    settle(cx);

    let root = authors(&page, cx);
    assert!(!root.is_empty(), "the root replied");
    assert!(root.iter().all(Option::is_none), "{root:?}");
    cx.update(|window, _| {
        assert!(
            window.try_find(format!("rail-name-{lead}")).is_none(),
            "no name on the root"
        );
        assert!(window.try_find(format!("rail-runs-on-{lead}")).is_some());
        assert!(
            window.try_find(format!("rail-name-{child}")).is_some(),
            "a child keeps its name"
        );
    });
    let providers = shell.read_with(cx, |s, _| s.providers().clone());
    let runs_on = page.read_with(cx, |p, cx| {
        let agent = &p.rail().read(cx).agents()[0];
        flottille_window::session::runs_on(&providers, &agent.provider, agent.model.as_deref())
    });
    assert!(runs_on.starts_with("claude · "), "{runs_on}");

    cx.update(|window, cx| window.click(format!("rail-row-{child}"), cx));
    until(&shell, cx, "the child's reply is shown", |cx| {
        session_page(&shell, cx).read_with(cx, |p, _| p.shown() == child)
            && !authors(&page, cx).is_empty()
    });
    assert!(
        authors(&page, cx)
            .iter()
            .all(|name| name.as_deref() == Some("draft the notes")),
        "{:?}",
        authors(&page, cx)
    );
}

#[gpui_kit::test]
fn a_message_arriving_appends_without_rebuilding_other_rows(cx: &mut TestAppContext) {
    let user = team_user();
    let (lead, _mcp, _) = lead_in_w(&user);
    send(&user, &lead, "and the docs");
    let (shell, cx) = open_session(&user, &lead, 1280., cx);
    let page = session_page(&shell, cx);
    until(&shell, cx, "both turns are shown", |cx| {
        blocks(&page, cx).len() == 4
    });
    settle(cx);
    let rows = page.read_with(cx, |p, cx| p.conversation().read(cx).rows().to_vec());
    let renders = |cx: &mut VisualTestContext| {
        rows.iter()
            .map(|row| row.read_with(cx, |row, _| row.renders()))
            .collect::<Vec<_>>()
    };
    let before = renders(cx);
    assert!(before.iter().all(|r| *r >= 1), "every row was drawn");

    send(&user, &lead, "and the changelog");
    until(
        &shell,
        cx,
        "the new message and its answer are shown",
        |cx| blocks(&page, cx).len() == 6,
    );
    settle(cx);

    assert_eq!(
        blocks(&page, cx)[4],
        Block::Message {
            from: "you".into(),
            text: "and the changelog".into(),
            images: Vec::new(),
            commands: None,
            quotes: Vec::new(),
        }
    );
    assert_eq!(renders(cx), before, "no row already there is drawn again");

    // Nor when the page alone is, whatever changed in it.
    page.update(cx, |_, cx| cx.notify());
    settle(cx);
    assert_eq!(renders(cx), before, "the page drawn again draws no row");
}

#[gpui_kit::test]
fn replying_delivers_to_the_lead(cx: &mut TestAppContext) {
    let user = team_user();
    let (lead, _mcp, _) = lead_in_w(&user);
    let (shell, cx) = open_session(&user, &lead, 1280., cx);
    settle(cx);

    cx.update(|window, cx| window.click("reply-field", cx));
    cx.simulate_input("Use the staging database");
    cx.simulate_keystrokes("shift-enter");
    cx.simulate_input("and say when done");
    cx.simulate_keystrokes("enter");

    let reply = shell
        .read_with(cx, |s, _| s.reply_of(&lead).cloned())
        .unwrap();
    until(&shell, cx, "the daemon took the message", |cx| {
        reply.read_with(cx, |r, cx| {
            !r.is_sending() && r.field().read(cx).value().is_empty()
        })
    });
    assert_eq!(
        toasts(&shell, cx),
        Vec::<String>::new(),
        "nothing was refused"
    );
    let delivered = user
        .received_requests("session/prompt")
        .iter()
        .filter_map(|p| p["params"]["prompt"][0]["text"].as_str().map(str::to_owned))
        .any(|text| text.contains("Use the staging database\nand say when done"));
    assert!(
        delivered,
        "the lead was sent the message, its new line kept"
    );
    let page = session_page(&shell, cx);
    until(&shell, cx, "the message is in the conversation", |cx| {
        blocks(&page, cx).contains(&Block::Message {
            from: "you".into(),
            text: "Use the staging database\nand say when done".into(),
            images: Vec::new(),
            commands: None,
            quotes: Vec::new(),
        })
    });
}

#[gpui_kit::test]
fn selecting_a_worker_shows_its_conversation_with_no_composer_and_nothing_can_send_to_it(
    cx: &mut TestAppContext,
) {
    let user = team_user();
    let (lead, mcp, _) = lead_in_w(&user);
    let (worker_id, _worker) = worker(&user, &mcp, "build the form");
    let (shell, cx) = open_session(&user, &lead, 1280., cx);
    let page = session_page(&shell, cx);
    until(&shell, cx, "the worker is in the rail", |cx| {
        rail_ids(&page, cx).contains(&worker_id)
    });
    settle(cx);
    // The lead's field has the focus when the worker is selected.
    cx.update(|window, cx| window.click("reply-field", cx));

    cx.update(|window, cx| window.click(format!("rail-row-{worker_id}"), cx));
    until(&shell, cx, "the worker's brief is shown", |cx| {
        session_page(&shell, cx).read_with(cx, |p, _| p.shown() == worker_id)
            && !blocks(&page, cx).is_empty()
    });
    settle(cx);

    match &blocks(&page, cx)[0] {
        Block::Message { from, text, .. } => {
            assert_eq!(from, "the conversation to build the form");
            assert!(text.contains("HANG and build the form"), "{text}");
        }
        other => panic!("the brief comes first, not {other:?}"),
    }
    cx.update(|window, _| {
        for id in ["reply", "reply-field", "reply-send"] {
            assert!(window.try_find(id).is_none(), "{id} is shown");
        }
        assert!(window.try_find("read-only").is_some());
    });
    // No way to send to it: no composer of its own, and the only composer writes to the lead.
    assert!(page.read_with(cx, |p, _| p.reply().is_none()));
    assert!(shell.read_with(cx, |s, _| s.reply_of(&worker_id).is_none()));
    let to = shell.read_with(cx, |s, cx| {
        s.reply_of(&lead).map(|r| r.read(cx).session().to_owned())
    });
    assert_eq!(to.as_deref(), Some(lead.as_str()));
    // Typed while the worker is read, Enter pressed, and everything that follows run.
    cx.simulate_input("are you there?");
    cx.simulate_keystrokes("enter");
    let deadline = Instant::now() + Duration::from_millis(500);
    until(&shell, cx, "half a second has passed", |_| {
        Instant::now() > deadline
    });
    let reply = shell
        .read_with(cx, |s, _| s.reply_of(&lead).cloned())
        .unwrap();
    assert!(
        !reply.read_with(cx, |r, _| r.is_sending()),
        "nothing was sent"
    );
    let delivered = user.call("agent.show", json!({"agent": lead})).unwrap();
    let prompts = user.received_requests("session/prompt");
    assert!(
        !prompts
            .iter()
            .any(|p| p.to_string().contains("are you there?"))
            && !delivered.to_string().contains("are you there?"),
        "nothing typed reached an agent"
    );

    // Back to the lead: its conversation and its composer.
    cx.update(|window, cx| window.click("back-to-root", cx));
    until(&shell, cx, "the lead's conversation is back", |cx| {
        session_page(&shell, cx).read_with(cx, |p, _| p.shown() == lead)
    });
    settle(cx);
    cx.update(|window, _| assert!(window.try_find("reply").is_some()));
}

#[gpui_kit::test]
fn a_worker_s_request_held_by_the_lead_waits_on_it_then_forwarded_needs_me_with_its_card(
    cx: &mut TestAppContext,
) {
    let user = team_user();
    let (lead, mcp, _) = lead_in_w(&user);
    let (worker_id, worker) = worker(&user, &mcp, "read the settings");
    let (shell, cx) = open_session(&user, &lead, 1280., cx);
    let page = session_page(&shell, cx);

    // The worker hits an ask: its lead holds it.
    let number = held_number(worker.call("fs_read", json!({"path": ".env"})));
    until(&shell, cx, "the worker waits on its lead", |cx| {
        page.read_with(cx, |p, cx| p.state(&worker_id, cx)) == Some(AgentState::Waiting)
    });
    settle(cx);
    assert_ne!(
        page.read_with(cx, |p, cx| p.state(&lead, cx)),
        Some(AgentState::NeedsYou)
    );
    assert_ne!(mark_of(&shell, &lead, cx), Some(AgentState::NeedsYou));
    cx.update(|window, _| {
        assert!(window.try_find(format!("approval-{number}")).is_none());
    });

    // The lead forwards it: it is the user's now.
    let answer = mcp.call(
        "approval_answer",
        json!({"request_id": number, "decision": "forward", "why": "the form needs the database name"}),
    );
    assert!(!answer.error, "{}", answer.text);
    until(
        &shell,
        cx,
        "the lead and the session need me, with the card",
        |cx| {
            page.read_with(cx, |p, cx| p.state(&lead, cx)) == Some(AgentState::NeedsYou)
                && mark_of(&shell, &lead, cx) == Some(AgentState::NeedsYou)
                && cx.update(|window, _| window.try_find(format!("allow-{number}")).is_some())
        },
    );
    assert_eq!(
        page.read_with(cx, |p, cx| p.state(&worker_id, cx)),
        Some(AgentState::Waiting),
        "only the root needs me: its worker still waits, in grey"
    );
    let card = page
        .read_with(cx, |p, cx| {
            p.conversation()
                .read(cx)
                .rows()
                .iter()
                .find_map(|row| row.read(cx).card().cloned())
        })
        .unwrap();
    assert_eq!(card.asked.as_deref(), Some("Read .env"));
    let why = card.why.unwrap();
    assert!(
        why.contains("The conversation forwards it: the form needs the database name."),
        "{why}"
    );
    assert_eq!(
        card.source.as_deref(),
        Some(
            format!("asked by read the settings · forwarded by the conversation · #{number}")
                .as_str()
        )
    );
}

#[gpui_kit::test]
fn approving_once_from_the_card_performs_the_call_and_leaves_the_record(cx: &mut TestAppContext) {
    let user = team_user();
    let (lead, mcp, _) = lead_in_w(&user);
    let (shell, cx) = open_session(&user, &lead, 1280., cx);
    let number = held_number(mcp.call("fs_read", json!({"path": ".env"})));
    until(&shell, cx, "the card is shown", |cx| {
        cx.update(|window, _| window.try_find(format!("allow-{number}")).is_some())
    });
    settle(cx);

    cx.update(|window, cx| window.click(format!("allow-{number}"), cx));
    until(&shell, cx, "the card leaves", |cx| {
        moving(cx);
        cx.update(|window, _| window.try_find(format!("allow-{number}")).is_none())
    });
    // Answered, it folds into the group of the work, where its record is.
    settle(cx);
    unfold_request(&shell, number, cx);
    assert!(cx.update(|window, _| {
        window
            .try_find(format!("approval-record-{number}"))
            .is_some()
    }));
    let record = session_page(&shell, cx).read_with(cx, |p, cx| {
        p.conversation()
            .read(cx)
            .rows()
            .iter()
            .find_map(|row| row.read(cx).card().and_then(|c| c.record()))
    });
    assert_eq!(
        record.as_deref(),
        Some("Allowed · Read .env · the conversation")
    );
    assert!(
        user.call("approval.list", json!({})).unwrap()["requests"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    // The call was made: its result wakes the idle lead, masked.
    let result = || {
        user.received_requests("session/prompt")
            .iter()
            .filter_map(|p| p["params"]["prompt"][0]["text"].as_str().map(str::to_owned))
            .find(|text| {
                text.contains(&format!(
                    "Request #{number} (fs_read) was approved by the user"
                ))
            })
    };
    eventually("the result", || result().is_some());
    let seen = result().unwrap();
    assert!(seen.contains("TOKEN"), "{seen}");
    assert!(!seen.contains("made-up-made-up"), "{seen}");
}

/// The card of a request, once the session page shows it.
fn card_for(
    shell: &Entity<Shell>,
    number: u64,
    cx: &mut VisualTestContext,
) -> flottille_window::session::ApprovalCard {
    until(shell, cx, "the card is shown", |cx| {
        cx.update(|window, _| window.try_find(format!("allow-{number}")).is_some())
    });
    settle(cx);
    session_page(shell, cx)
        .read_with(cx, |p, cx| {
            p.conversation()
                .read(cx)
                .rows()
                .iter()
                .find_map(|row| row.read(cx).card().filter(|c| c.number == number).cloned())
        })
        .unwrap()
}

#[gpui_kit::test]
fn the_card_of_a_command_an_agent_adds_says_what_it_writes_and_is_confirmed_once(
    cx: &mut TestAppContext,
) {
    let user = team_user();
    let (lead, mcp, _) = lead_in_w(&user);
    let (shell, cx) = open_session(&user, &lead, 1280., cx);

    let number = held_number(mcp.call(
        "commands",
        json!({"action": "add", "name": "ship", "description": "Ship the workspace",
            "instructions": "Push the branch."}),
    ));
    let card = card_for(&shell, number, cx);

    assert_eq!(card.asked.as_deref(), Some("Add the command ship"));
    assert_eq!(
        card.says,
        [
            "Add the command /ship: Ship the workspace",
            "Its instructions: Push the branch.",
        ]
    );
    // Its instructions are in its details.
    cx.update(|window, cx| window.click(format!("approval-details-{number}"), cx));
    settle(cx);
    cx.update(|window, _| {
        assert!(window.find(format!("approval-says-{number}-1")).visible());
    });
    cx.update(|window, cx| window.click(format!("allow-{number}"), cx));
    until(&shell, cx, "the card folds into its record", |cx| {
        cx.update(|window, _| {
            window
                .try_find(format!("approval-record-{number}"))
                .is_some()
        })
    });
    eventually("the command is written", || {
        user.call("command.show", json!({"project": "app", "name": "ship"}))
            .is_ok_and(|shown| shown["instructions"] == "Push the branch.")
    });
}

#[gpui_kit::test]
fn a_workspace_an_agent_creates_shows_its_setup_on_the_card_then_is_created(
    cx: &mut TestAppContext,
) {
    let user = team_user();
    let (lead, mcp, _) = lead_in_w(&user);
    let (shell, cx) = open_session(&user, &lead, 1280., cx);

    let number = held_number(mcp.call("workspace", json!({"action": "create", "name": "login"})));
    let card = card_for(&shell, number, cx);
    assert_eq!(card.asked.as_deref(), Some("Create the workspace login"));
    assert_eq!(
        card.says[1..],
        [
            "Its setup then runs, without the gate, the steps checked:",
            "Setup step, checked: “copy .env”: copy .env in the workspace folder",
        ]
    );
    // The setup's own copy of a secret is what the user configured: to judge, not base.
    assert!(!card.base);
    let created = |cx: &mut VisualTestContext| {
        shell.read_with(cx, |s, _| s.snapshot().workspace("app", "login").is_some())
    };
    assert!(!created(cx));
    cx.update(|window, cx| window.click(format!("allow-{number}"), cx));
    until(&shell, cx, "the workspace is created", |cx| created(cx));
}

#[gpui_kit::test]
fn the_card_of_a_settings_change_or_a_skill_says_what_changes(cx: &mut TestAppContext) {
    let user = team_user();
    let (lead, mcp, _) = lead_in_w(&user);
    let (shell, cx) = open_session(&user, &lead, 1280., cx);

    let tracker = held_number(mcp.call(
        "project",
        json!({"action": "set_settings", "tracker": {"kind": "jira", "site": "acme.atlassian.net",
            "projects": ["ABC"]}}),
    ));
    let card = card_for(&shell, tracker, cx);
    assert_eq!(card.asked.as_deref(), Some("Change the project's settings"));
    assert_eq!(
        card.says,
        ["Set the tracker to Jira on acme.atlassian.net (ABC)"]
    );
    let skill = held_number(mcp.call(
        "skills",
        json!({"action": "add", "name": "readme", "description": "What the app is",
            "path": "README.md"}),
    ));
    let card = card_for(&shell, skill, cx);
    assert_eq!(card.asked.as_deref(), Some("Add the skill readme"));
    assert_eq!(
        card.says,
        ["Add the skill readme (README.md): What the app is"]
    );
    cx.update(|window, _| {
        assert!(window.find(format!("approval-says-{skill}-0")).visible());
    });
}

/// A lead in the project folder of `app`, its MCP session, and its session open in the window.
fn lead_in_main<'a>(
    user: &User,
    cx: &'a mut TestAppContext,
) -> (String, Mcp, Entity<Shell>, &'a mut VisualTestContext) {
    project(user, "app");
    let answer = user
        .call(
            "agent.run",
            json!({"project": "app", "message": "lead the work"}),
        )
        .unwrap();
    let lead = answer["agent"]["id"].as_str().unwrap().to_owned();
    let mcp = mcp_session(user, |prompt| prompt.contains("You are the root"));
    eventually("the lead's first turn", || {
        user.call("agent.show", json!({"agent": lead})).unwrap()["agent"]["state"] == "idle"
    });
    let (shell, cx) = open_session(user, &lead, 1280., cx);
    (lead, mcp, shell, cx)
}

#[gpui_kit::test]
fn writing_in_main_in_ask_makes_a_card_to_judge_with_allow_and_deny_only(cx: &mut TestAppContext) {
    let user = team_user();
    let (lead, mcp, shell, cx) = lead_in_main(&user, cx);
    user.call("agent.mode", json!({"agent": lead, "mode": "ask"}))
        .unwrap();

    let number = held_number(mcp.call(
        "fs_write",
        json!({"path": "notes.txt", "content": "made-up notes"}),
    ));
    let card = card_for(&shell, number, cx);

    assert!(!card.base);
    assert_eq!(card.judgement, None, "in Ask, no judge is asked");
    let class = cx.update(|window, _| {
        window
            .try_find(format!("approval-class-{number}"))
            .is_some()
    });
    assert!(!class, "its class is not said");
    cx.update(|window, _| {
        assert!(window.find(format!("allow-{number}")).visible());
        assert!(window.find(format!("deny-{number}")).visible());
        assert!(window.try_find(format!("approval-base-{number}")).is_none());
    });
    cx.update(|window, cx| window.click(format!("allow-{number}"), cx));
    until(&shell, cx, "the card folds into its record", |cx| {
        cx.update(|window, _| {
            window
                .try_find(format!("approval-record-{number}"))
                .is_some()
        })
    });
    eventually("the file is written", || {
        std::fs::read_to_string(user.path("work/app/notes.txt")).is_ok_and(|t| t == "made-up notes")
    });
}

/// What the mode control of the open session's composer shows, and whether the no-judge warning
/// is there.
fn mode_shown(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> (Option<String>, bool) {
    let page = session_page(shell, cx);
    page.read_with(cx, |page, cx| {
        let mode = page.reply().unwrap().read(cx).mode.read(cx);
        (mode.mode().map(str::to_owned), mode.no_judge())
    })
}

#[gpui_kit::test]
fn the_mode_is_a_compact_select_with_a_warning_icon_when_auto_has_no_judge(
    cx: &mut TestAppContext,
) {
    let user = team_user();
    let (lead, _mcp, shell, cx) = lead_in_main(&user, cx);
    until(
        &shell,
        cx,
        "a new session shows Auto, without a judge",
        |cx| mode_shown(&shell, cx) == (Some("auto".into()), true),
    );
    settle(cx);
    cx.update(|window, _| {
        assert_eq!(window.find("reply-mode").label(), Some("Auto"));
        // No sentence: the long line is gone, a small icon with a tooltip stands for it.
        assert!(window.try_find("reply-mode-said").is_none());
        let warning = window.find("reply-mode-warning");
        assert_eq!(warning.label(), Some(flottille_window::mode::NO_JUDGE));
        assert!(
            warning.bounds().size.width <= px(32.),
            "an icon, not a sentence"
        );
        let control = window.find("reply-mode").bounds();
        // One short word, in a pill.
        assert!(
            control.size.width < px(170.),
            "a compact control: {control:?}"
        );
    });

    // The icon leads to Settings.
    cx.update(|window, cx| window.click("reply-mode-warning", cx));
    until(&shell, cx, "Settings opens", |cx| {
        shell.read_with(cx, |s, _| s.selected() == Some(&Selection::Settings))
    });
    settle(cx);
    assert_eq!(
        settings_shown(cx),
        ["judge", "guidance"],
        "the warning leads to the judge"
    );
    shell.update_in(cx, |shell, window, cx| {
        shell.open(Selection::Session(lead.clone()), window, cx)
    });
    settle(cx);

    // Choosing Ask puts the session in Ask: no judge is needed, no warning.
    cx.update(|window, cx| window.click("reply-mode", cx));
    settle(cx);
    cx.update(|window, cx| window.click("reply-mode-ask", cx));
    eventually("the daemon puts the session in Ask", || {
        user.call("agent.show", json!({"agent": lead})).unwrap()["agent"]["gate_mode"] == "ask"
    });
    until(&shell, cx, "the control shows Ask, with no warning", |cx| {
        mode_shown(&shell, cx) == (Some("ask".into()), false)
    });
    settle(cx);
    cx.update(|window, _| {
        assert_eq!(window.find("reply-mode").label(), Some("Ask"));
        assert!(window.try_find("reply-mode-warning").is_none());
    });

    // The command line changes it too, and the window follows.
    user.call("agent.mode", json!({"agent": lead, "mode": "auto"}))
        .unwrap();
    until(&shell, cx, "the control follows the daemon", |cx| {
        mode_shown(&shell, cx).0.as_deref() == Some("auto")
    });
}

#[gpui_kit::test]
fn the_composer_shows_full_in_the_alarm_colour(cx: &mut TestAppContext) {
    let user = team_user();
    let (lead, _mcp, shell, cx) = lead_in_main(&user, cx);
    until(&shell, cx, "a new session shows Auto", |cx| {
        mode_shown(&shell, cx).0.as_deref() == Some("auto")
    });
    settle(cx);
    // Open, the select says each mode in a line, Full among them.
    cx.update(|window, cx| window.click("reply-mode", cx));
    settle(cx);
    cx.update(|window, _| {
        assert_eq!(window.find("reply-mode-full").selected(), Some(false));
        assert_eq!(window.find("reply-mode-full").label(), Some("Full"));
        assert!(window.find("reply-mode-full-line").label().is_some());
    });
    cx.update(|window, cx| window.click("reply-mode", cx));
    settle(cx);
    let alarm = |cx: &mut VisualTestContext| {
        let page = session_page(&shell, cx);
        page.read_with(cx, |page, cx| {
            page.reply().unwrap().read(cx).mode.read(cx).alarm()
        })
    };
    assert!(!alarm(cx), "Auto is not drawn in the alarm colour");

    // The user chooses Full: the session is in Full, drawn in the alarm colour.
    cx.update(|window, cx| window.click("reply-mode", cx));
    settle(cx);
    cx.update(|window, cx| window.click("reply-mode-full", cx));
    eventually("the daemon puts the session in Full", || {
        user.call("agent.show", json!({"agent": lead})).unwrap()["agent"]["gate_mode"] == "full"
    });
    until(&shell, cx, "the control shows Full", |cx| {
        mode_shown(&shell, cx) == (Some("full".into()), false)
    });
    settle(cx);
    cx.update(|window, _| {
        assert_eq!(window.find("reply-mode").label(), Some("Full"));
        let control = window.find("reply-mode").bounds();
        assert!(
            control.size.width < px(170.),
            "a compact control: {control:?}"
        );
    });
    assert!(alarm(cx), "Full is drawn in the alarm colour");

    // Back to Ask, from the command line: the alarm goes.
    user.call("agent.mode", json!({"agent": lead, "mode": "ask"}))
        .unwrap();
    until(&shell, cx, "the control follows the daemon", |cx| {
        mode_shown(&shell, cx).0.as_deref() == Some("ask")
    });
    assert!(!alarm(cx));
}

#[gpui_kit::test]
fn the_auto_judge_is_chosen_in_settings_which_say_it_uses_the_quota(cx: &mut TestAppContext) {
    let user = providers_user();
    project(&user, "atlas");
    learn_models(&user, "atlas", "opencode", "open/small");
    user.call("provider.set_judge", json!({"provider": "opencode"}))
        .unwrap();
    let (shell, cx) = window(&user, Arc::new(user.connector()), 1280., cx);
    let page = open_settings(&shell, cx);
    choose_settings_tab("approvals", cx);
    until(&shell, cx, "the judge is shown", |cx| {
        page.read_with(cx, |page, _| page.judge_shown().0 == "OpenCode")
    });
    settle(cx);
    // One select of the models, the cost said once under it.
    assert_eq!(
        text_of("judge-model", cx).as_deref(),
        Some("OpenCode · small")
    );
    assert_eq!(
        text_of("judge-cost", cx).as_deref(),
        Some(flottille_window::settings::judge_quota())
    );
    cx.update(|window, cx| window.click("judge-model", cx));
    settle(cx);
    cx.update(|window, cx| window.click("judge-model-opencode-open-medium", cx));
    until(&shell, cx, "the page shows the judge chosen", |cx| {
        page.read_with(cx, |page, _| {
            page.judge_shown() == ("OpenCode".into(), Some("open/medium".into()))
        })
    });
    let file = std::fs::read_to_string(user.path("config/flottille/providers.toml")).unwrap();
    assert!(
        file.contains("provider = \"opencode\"") && file.contains("model = \"open/medium\""),
        "{file}"
    );
}

#[gpui_kit::test]
fn the_judge_is_turned_off_by_its_switch_and_writes_none(cx: &mut TestAppContext) {
    let user = providers_user();
    user.call("provider.set_judge", json!({"provider": "opencode"}))
        .unwrap();
    let (shell, cx) = window(&user, Arc::new(user.connector()), 1280., cx);
    let page = open_settings(&shell, cx);
    choose_settings_tab("approvals", cx);
    until(&shell, cx, "the judge is shown", |cx| {
        page.read_with(cx, |page, _| page.judge_shown().0 == "OpenCode")
    });
    settle(cx);
    assert_eq!(
        text_of("judge-switch-label", cx).as_deref(),
        Some("Let a model decide in Auto")
    );
    cx.update(|window, _| assert!(window.find("judge-model").visible()));
    cx.update(|window, cx| window.click("judge-switch", cx));
    until(&shell, cx, "the page shows no judge", |cx| {
        page.read_with(cx, |page, _| page.providers().judge.is_none())
    });
    let file = std::fs::read_to_string(user.path("config/flottille/providers.toml")).unwrap();
    assert!(
        !file.contains("[judge]") && file.contains("judge = \"none\""),
        "{file}"
    );
    // The model folds away with the switch: no select says "none".
    settle(cx);
    cx.update(|window, _| assert!(window.try_find("judge-model").is_none()));
}

#[gpui_kit::test]
fn turning_the_judge_on_picks_one_as_for_a_new_user(cx: &mut TestAppContext) {
    // Claude installed (the fake `claude`) and signed in: its smallest model is the one picked.
    let user = User::with_fake_claude();
    user.call("provider.set_judge", json!({"provider": null}))
        .unwrap();
    let (shell, cx) = window(&user, Arc::new(user.connector()), 1280., cx);
    let page = open_settings(&shell, cx);
    choose_settings_tab("approvals", cx);
    until(&shell, cx, "the providers are read", |cx| {
        page.read_with(cx, |page, _| page.providers().known)
    });
    settle(cx);
    cx.update(|window, _| assert!(window.try_find("judge-model").is_none()));
    cx.update(|window, cx| window.click("judge-switch", cx));
    until(&shell, cx, "the judge picked is shown", |cx| {
        page.read_with(cx, |page, _| {
            page.providers().judge == Some(("claude".into(), Some("haiku".into())))
        })
    });
    settle(cx);
    let shown = text_of("judge-model", cx).unwrap();
    assert!(shown.starts_with("Claude · "), "{shown}");
    let file = std::fs::read_to_string(user.path("config/flottille/providers.toml")).unwrap();
    assert!(
        file.contains("[judge]") && !file.contains("picked"),
        "{file}"
    );
}

#[gpui_kit::test]
fn the_judge_section_edits_the_judge_s_guidance_and_resets_it_to_the_default(
    cx: &mut TestAppContext,
) {
    use flottille_window::rules::Source;
    let user = user();
    let default = user.call("judge.show", json!({})).unwrap()["default"]
        .as_str()
        .unwrap()
        .to_owned();
    let (shell, cx) = window(&user, Arc::new(user.connector()), 1280., cx);
    // Tall enough to show the whole page: a click reaches only what is on screen.
    cx.simulate_resize(size(px(1280.), px(2400.)));
    let page = open_settings(&shell, cx);
    choose_settings_tab("approvals", cx);
    let editor = page.read_with(cx, |page, _| page.judge_guidance().clone());
    until(&shell, cx, "the default guidance is shown", |cx| {
        editor.read_with(cx, |e, _| e.shown().is_some())
    });
    settle(cx);

    assert_eq!(
        editor.read_with(cx, |e, cx| e.typed(cx)),
        Some(default.clone())
    );
    editor.read_with(cx, |e, _| {
        assert!(e.is_judge());
        assert_eq!(e.shown().unwrap().source, Source::Default);
        assert!(!e.is_own());
    });
    cx.update(|window, _| {
        for id in [
            "judge-guidance-text",
            "judge-guidance-reach",
            "judge-guidance-reset",
        ] {
            assert!(window.find(id).visible(), "{id}");
        }
        assert!(
            window.try_find("judge-guidance-save").is_none(),
            "no Save at rest"
        );
    });
    assert!(flottille_window::rules::JUDGE_REACH.contains("reaches the next judgement"));

    type_rules(&editor, "Ask about every migration.", cx);
    settle(cx);
    cx.update(|window, cx| window.click("judge-guidance-save", cx));
    until(&shell, cx, "the guidance is saved", |cx| {
        editor.read_with(cx, |e, _| e.is_own())
    });
    assert_eq!(
        std::fs::read_to_string(user.path("config/flottille/judge.md")).unwrap(),
        "Ask about every migration."
    );
    assert_eq!(
        user.call("judge.show", json!({})).unwrap()["text"],
        "Ask about every migration."
    );
    // The rules are another text, untouched.
    assert!(!user.path("config/flottille/rules.md").exists());

    cx.update(|window, cx| window.click("judge-guidance-reset", cx));
    until(&shell, cx, "the guidance is reset", |cx| {
        editor.read_with(cx, |e, _| !e.is_own())
    });
    assert_eq!(editor.read_with(cx, |e, cx| e.typed(cx)), Some(default));
    assert!(!user.path("config/flottille/judge.md").exists());
}

#[gpui_kit::test]
fn the_judge_section_shows_a_guidance_it_cannot_follow_and_follows_an_edit_made_elsewhere(
    cx: &mut TestAppContext,
) {
    use flottille_window::rules::Source;
    let user = user();
    // Edited by hand past the limit: the judge cannot follow it, and the section says so.
    std::fs::create_dir_all(user.path("config/flottille")).unwrap();
    std::fs::write(user.path("config/flottille/judge.md"), "a".repeat(4_001)).unwrap();
    // The link follows the daemon's events only some time after the page has read the guidance
    // (its own connection answers first, and on a loaded machine the link's takes longer): an
    // edit made in between is no event of the link's.
    let slow = {
        let connector = user.connector();
        let first = AtomicBool::new(true);
        move || {
            let stream = connector();
            if first.swap(false, Ordering::SeqCst) {
                std::thread::sleep(Duration::from_millis(1500));
            }
            stream
        }
    };
    let (shell, cx) = window(&user, Arc::new(slow), 1280., cx);
    cx.simulate_resize(size(px(1280.), px(2400.)));
    let page = open_settings(&shell, cx);
    choose_settings_tab("approvals", cx);
    let editor = page.read_with(cx, |page, _| page.judge_guidance().clone());
    let rules = page.read_with(cx, |page, _| page.rules().clone());
    until(&shell, cx, "the error is shown", |cx| {
        editor.read_with(cx, |e, _| {
            e.shown().is_some_and(|shown| shown.error.is_some())
        })
    });
    settle(cx);
    cx.update(|window, _| assert!(window.find("judge-guidance-error").visible()));
    let said = text_of("judge-guidance-error", cx).unwrap();
    assert!(
        said.contains("judge.md") && said.contains("4001 characters"),
        "{said}"
    );

    // From the command line, while the page stays open and once the window follows the events.
    let seen = shell.read_with(cx, |shell, _| shell.seen().clone());
    until(&shell, cx, "the window follows the daemon's events", |_| {
        seen.snapshots.load(Ordering::SeqCst) > 0
    });
    user.call("judge.set", json!({"text": "Ask about every migration."}))
        .unwrap();
    user.call("rules.set", json!({"text": "Write tests first."}))
        .unwrap();

    until(&shell, cx, "the guidance shows the new text", |cx| {
        editor.read_with(cx, |e, cx| {
            e.typed(cx).as_deref() == Some("Ask about every migration.")
        })
    });
    // An editor is drawn only on its own tab: the rules follow the edit once it is shown.
    choose_settings_tab("agents", cx);
    until(&shell, cx, "the rules show the new text", |cx| {
        rules.read_with(cx, |e, cx| {
            e.typed(cx).as_deref() == Some("Write tests first.")
        })
    });
    choose_settings_tab("approvals", cx);
    editor.read_with(cx, |e, _| {
        assert_eq!(e.shown().unwrap().source, Source::Global);
        assert_eq!(e.shown().unwrap().error, None);
    });
    settle(cx);
    cx.update(|window, _| assert!(window.try_find("judge-guidance-error").is_none()));
}

/// A connector whose first connection by the window's link waits until `release` is set, as a
/// loaded machine makes it wait: the pages read on connections of their own meanwhile.
fn link_held_until(user: &User, release: Arc<AtomicBool>) -> Connect {
    let connector = user.connector();
    let first = AtomicBool::new(true);
    Arc::new(move || {
        let is_link = std::thread::current().name() == Some("flottille-link");
        if is_link && first.swap(false, Ordering::SeqCst) {
            let until = Instant::now() + Duration::from_secs(20);
            while !release.load(Ordering::SeqCst) && Instant::now() < until {
                std::thread::sleep(Duration::from_millis(10));
            }
        }
        connector()
    })
}

#[gpui_kit::test]
fn an_edit_made_before_the_link_listens_is_shown(cx: &mut TestAppContext) {
    let user = user();
    let release = Arc::new(AtomicBool::new(false));
    let (shell, cx) = window(&user, link_held_until(&user, release.clone()), 1280., cx);
    cx.simulate_resize(size(px(1280.), px(2400.)));
    let page = open_settings(&shell, cx);
    choose_settings_tab("approvals", cx);
    let judge = page.read_with(cx, |page, _| page.judge_guidance().clone());
    let rules = page.read_with(cx, |page, _| page.rules().clone());
    until(&shell, cx, "the page read the texts", |cx| {
        judge.read_with(cx, |e, _| e.shown().is_some())
            && rules.read_with(cx, |e, _| e.shown().is_some())
    });
    let seen = shell.read_with(cx, |shell, _| shell.seen().clone());
    assert_eq!(
        seen.connections.load(Ordering::SeqCst),
        0,
        "the link has not connected yet"
    );

    // From the command line: no event of the link's, which does not listen yet.
    user.call("judge.set", json!({"text": "Ask about every migration."}))
        .unwrap();
    user.call("rules.set", json!({"text": "Write tests first."}))
        .unwrap();
    release.store(true, Ordering::SeqCst);

    until(&shell, cx, "the window follows the events", |cx| {
        shell.read_with(cx, |shell, _| as_fresh(shell, &user))
    });
    until(&shell, cx, "the guidance shows the edit", |cx| {
        judge.read_with(cx, |e, cx| {
            e.typed(cx).as_deref() == Some("Ask about every migration.")
        })
    });
    // An editor is drawn only on its own tab: the rules follow the edit once it is shown.
    choose_settings_tab("agents", cx);
    until(&shell, cx, "the rules show the edit", |cx| {
        rules.read_with(cx, |e, cx| {
            e.typed(cx).as_deref() == Some("Write tests first.")
        })
    });
}

#[gpui_kit::test]
fn the_judge_s_model_picker_names_the_provider_s_default_model_once_it_is_known(
    cx: &mut TestAppContext,
) {
    let user = providers_user();
    project(&user, "atlas");
    // A session of OpenCode says its models, and the one it takes.
    learn_models(&user, "atlas", "opencode", "open/small");
    // The judge on the provider's default, by no model.
    user.call("provider.set_judge", json!({"provider": "opencode"}))
        .unwrap();
    let (shell, cx) = window(&user, Arc::new(user.connector()), 1280., cx);
    let page = open_settings(&shell, cx);
    choose_settings_tab("approvals", cx);
    until(
        &shell,
        cx,
        "the page shows the judge's model by its name",
        |cx| {
            page.read_with(cx, |page, _| {
                page.judge_shown() == ("OpenCode".into(), Some("open/small".into()))
            })
        },
    );
    settle(cx);
    // The recommended model's entry is the chosen one, marked, never a second entry of the provider's own.
    assert_eq!(
        text_of("judge-model", cx).as_deref(),
        Some("OpenCode · small")
    );
    cx.update(|window, cx| window.click("judge-model", cx));
    settle(cx);
    cx.update(|window, _| {
        assert_eq!(
            window.find("judge-model-opencode-open-small").selected(),
            Some(true)
        );
        assert!(
            window
                .try_find("judge-model-opencode-default-own")
                .is_none()
        );
    });
}

#[test]
fn a_line_that_says_what_an_agent_runs_on_never_says_default_model() {
    let listed = |models: serde_json::Value| {
        flottille_window::providers::Providers::of(Ok(&json!({"providers": [
            {"name": "claude", "title": "Claude", "enabled": true, "ready": true,
                "models": models}
        ]})))
    };
    let runs_on = flottille_window::session::runs_on;
    let known = listed(json!([
        {"id": "default", "name": "Default (recommended)", "stands_for": "fable"},
        {"id": "fable", "name": "Fable", "default": true},
        {"id": "haiku", "name": "Haiku"}
    ]));
    // No model named, or the provider's own `default`: the real one, by its name.
    assert_eq!(runs_on(&known, "claude", None), "claude · Fable");
    assert_eq!(runs_on(&known, "claude", Some("default")), "claude · Fable");
    assert_eq!(runs_on(&known, "claude", Some("haiku")), "claude · haiku");
    // Not known: said so, never that another chooses.
    let unknown = listed(serde_json::Value::Null);
    assert_eq!(
        runs_on(&unknown, "claude", None),
        "claude · model not known yet"
    );
    assert_eq!(
        runs_on(&unknown, "claude", Some("default")),
        "claude · model not known yet"
    );
    // A `default` that says nothing of what it stands for, and no model marked: the first
    // concrete model, the one Flottille applies.
    let unsaid = listed(json!([
        {"id": "default", "name": "Default (recommended)"},
        {"id": "haiku", "name": "Haiku"},
        {"id": "fable", "name": "Fable"}
    ]));
    assert_eq!(runs_on(&unsaid, "claude", None), "claude · Haiku");
    assert_eq!(
        runs_on(&unsaid, "claude", Some("default")),
        "claude · Haiku"
    );
    // The notice of a judge Flottille picked leaves the model out rather than say it twice.
    assert_eq!(known.model_said("claude", None).as_deref(), Some("Fable"));
    assert_eq!(unknown.model_said("claude", None), None);
}

#[gpui_kit::test]
fn a_judge_flottille_picked_is_said_once_in_a_notice_that_opens_settings(cx: &mut TestAppContext) {
    // Claude installed (the fake `claude`) and signed in: the daemon picks its smallest model.
    let user = User::with_fake_claude();
    let (shell, cx) = window(&user, Arc::new(user.connector()), 1280., cx);
    until(&shell, cx, "the notice is shown", |cx| {
        shell.read_with(cx, |s, _| s.judge_notice().is_some())
    });
    settle(cx);
    cx.update(|window, _| {
        assert!(window.find("judge-notice").visible());
        assert!(window.find("judge-notice-open").visible());
        assert!(window.find("judge-notice-dismiss").visible());
    });
    let said = text_of("judge-notice-text", cx).unwrap();
    assert!(said.contains("Flottille chose Claude haiku"), "{said}");

    cx.update(|window, cx| window.click("judge-notice-open", cx));
    until(&shell, cx, "the settings show the judge picked", |cx| {
        shell.read_with(cx, |s, cx| {
            s.main().read(cx).settings_page().is_some_and(|page| {
                page.read(cx).judge_shown() == ("Claude".into(), Some("haiku".into()))
            })
        })
    });
    until(&shell, cx, "the notice is gone", |cx| {
        shell.read_with(cx, |s, _| s.judge_notice().is_none())
    });
    // It folds away and fades out: still drawn a frame after, gone once settled.
    cx.executor().advance_clock(Duration::from_millis(16));
    cx.update(|window, cx| window.simulate_next_frame(cx));
    cx.run_until_parked();
    cx.update(|window, _| assert!(window.try_find("judge-notice").is_some(), "folding away"));
    settle(cx);
    cx.update(|window, _| assert!(window.try_find("judge-notice").is_none()));
    assert_eq!(
        settings_shown(cx),
        ["judge", "guidance"],
        "the notice leads to the judge"
    );
    // Seen once, said no more: the daemon keeps the judge and drops the notice. The window hides
    // the notice at once and tells the daemon after, so the daemon's answer is waited for.
    until(&shell, cx, "the daemon dropped the notice", |cx| {
        shell.read_with(cx, |s, _| !s.providers().judge_picked)
    });
    let listed = user.call("provider.list", json!({})).unwrap();
    assert_eq!(
        listed["judge"],
        json!({"provider": "claude", "model": "haiku"})
    );
}

#[gpui_kit::test]
fn a_base_card_in_auto_is_distinct_and_says_why_it_always_comes_back(cx: &mut TestAppContext) {
    let user = team_user();
    let (_lead, mcp, shell, cx) = lead_in_main(&user, cx);

    let number = held_number(mcp.call("run", json!({"line": "cat .env"})));
    let card = card_for(&shell, number, cx);

    assert!(card.base);
    assert_eq!(
        text_of(&format!("approval-class-{number}"), cx).as_deref(),
        Some("Always asks")
    );
    // Why it always comes back is in its details.
    cx.update(|window, cx| window.click(format!("approval-details-{number}"), cx));
    settle(cx);
    assert_eq!(
        text_of(&format!("approval-base-{number}"), cx).as_deref(),
        Some(flottille_window::session::BASE_SAYS)
    );
    cx.update(|window, _| {
        assert!(window.find(format!("approval-base-{number}")).visible());
        assert!(window.find(format!("allow-{number}")).visible());
        assert!(window.find(format!("deny-{number}")).visible());
    });
}

#[gpui_kit::test]
fn a_child_appearing_adds_its_row_to_the_rail_and_the_sub_agents_list(cx: &mut TestAppContext) {
    let user = team_user();
    let (lead, mcp, _) = lead_in_w(&user);
    let (shell, cx) = open_session(&user, &lead, 1280., cx);
    let page = session_page(&shell, cx);
    settle(cx);
    assert_eq!(rail_ids(&page, cx), std::slice::from_ref(&lead));
    assert!(!blocks(&page, cx).contains(&Block::SubAgents));

    let (child, _worker) = worker(&user, &mcp, "build the form");
    until(
        &shell,
        cx,
        "the child is in the rail and in the list",
        |cx| {
            rail_ids(&page, cx) == [lead.clone(), child.clone()]
                && blocks(&page, cx).contains(&Block::SubAgents)
        },
    );
    // The list is a step of the lead's work, in its group.
    settle(cx);
    let at = blocks(&page, cx)
        .iter()
        .position(|b| *b == Block::SubAgents)
        .unwrap();
    unfold(&page, at, cx);
    // The card starts folded: a click on its title lists the sub-agents.
    cx.update(|window, cx| window.click(format!("row-{at}-sub-agents-toggle"), cx));
    settle(cx);
    assert!(cx.update(|window, _| window.try_find(format!("sub-agent-{child}")).is_some()));
    let listed = page.read_with(cx, |p, cx| {
        p.conversation()
            .read(cx)
            .rows()
            .iter()
            .flat_map(|row| row.read(cx).sub_agents().to_vec())
            .map(|a| (a.id, a.name))
            .collect::<Vec<_>>()
    });
    assert_eq!(listed, [(child.clone(), "build the form".to_owned())]);

    // Selecting it from the list shows its conversation.
    settle(cx);
    cx.update(|window, cx| window.click(format!("sub-agent-{child}"), cx));
    until(&shell, cx, "the child's conversation", |cx| {
        session_page(&shell, cx).read_with(cx, |p, _| p.shown() == child)
    });
}

#[gpui_kit::test]
fn the_header_has_no_editor_button_and_the_workspace_menu_opens_the_place_s_folder_and_closes_on_escape(
    cx: &mut TestAppContext,
) {
    let user = team_user();
    let (lead, _mcp, folder) = lead_in_w(&user);
    let (shell, cx) = window(&user, Arc::new(user.connector()), 1280., cx);
    let given: Arc<std::sync::Mutex<Vec<PathBuf>>> = Arc::default();
    let opened = given.clone();
    shell.update(cx, |s, _| {
        s.set_opener(Arc::new(move |path: &std::path::Path| {
            opened.lock().unwrap().push(path.to_owned())
        }))
    });
    until(&shell, cx, "the session is in the tree", |cx| {
        cx.update(|window, _| window.try_find(session_id(&lead)).is_some())
    });
    cx.update(|window, cx| window.click(session_id(&lead), cx));
    settle(cx);

    cx.update(|window, _| {
        assert!(window.try_find("session-header").is_some());
        assert!(
            window.try_find("open-in-editor").is_none(),
            "no editor button, in the header or anywhere while the menu is shut"
        );
        assert!(window.try_find("workspace-menu").is_some(), "the ⋯ button");
    });

    // It opens animated: it starts below its place and rises into it.
    cx.update(|window, cx| window.click("workspace-menu", cx));
    let entering = cx.update(|window, _| window.find("workspace-menu-menu").bounds().origin.y);
    settle(cx);
    let at_rest = cx.update(|window, _| window.find("workspace-menu-menu").bounds().origin.y);
    assert!(entering > at_rest, "{entering:?} then {at_rest:?}");
    cx.update(|window, _| assert!(window.find("open-in-editor").visible()));

    // Escape closes it, animated too, and nothing was opened.
    cx.simulate_keystrokes("escape");
    cx.update(|window, _| {
        assert!(
            window.try_find("open-in-editor").is_some(),
            "still on its way out"
        )
    });
    settle(cx);
    cx.update(|window, _| assert!(window.try_find("open-in-editor").is_none()));
    assert!(given.lock().unwrap().is_empty());

    // A click outside it closes it too.
    cx.update(|window, cx| window.click("workspace-menu", cx));
    settle(cx);
    cx.update(|window, cx| window.click("session-header", cx));
    settle(cx);
    cx.update(|window, _| assert!(window.try_find("open-in-editor").is_none()));

    // The entry opens the place's folder with the system's handler, and shuts the menu.
    cx.update(|window, cx| window.click("workspace-menu", cx));
    settle(cx);
    cx.update(|window, cx| window.click("open-in-editor", cx));
    settle(cx);
    assert_eq!(*given.lock().unwrap(), [folder]);
    cx.update(|window, _| assert!(window.try_find("open-in-editor").is_none()));
}

#[gpui_kit::test]
fn ended_children_leave_the_panel(cx: &mut TestAppContext) {
    let user = team_user();
    let (lead, mcp, _) = lead_in_w(&user);
    let done = worker_doing(&mcp, "REPORT", "write the notes");
    let (stopped, _s) = worker(&user, &mcp, "try the idea");
    let (running, _r) = worker(&user, &mcp, "build the form");
    let stop = mcp.call("agent_stop", json!({"agent_id": stopped}));
    assert!(!stop.error, "{}", stop.text);
    eventually("both have ended", || {
        [&done, &stopped].iter().all(|id| {
            user.call("agent.show", json!({"agent": id})).unwrap()["agent"]["state"] == "ended"
        })
    });
    let (shell, cx) = open_session(&user, &lead, 1280., cx);
    let page = session_page(&shell, cx);
    until(&shell, cx, "the rail knows the three children", |cx| {
        rail_ids(&page, cx).len() == 4
            && page.read_with(cx, |p, cx| {
                [&done, &stopped].iter().all(|id| {
                    matches!(
                        p.state(id, cx),
                        Some(AgentState::Completed | AgentState::Stopped)
                    )
                })
            })
    });
    settle(cx);

    // The running child keeps its place; the ended ones have no row, and no `N ended` (#1537).
    cx.update(|window, _| {
        assert!(window.try_find(format!("rail-row-{lead}")).is_some());
        assert!(window.try_find(format!("rail-row-{running}")).is_some());
        assert!(window.try_find(format!("rail-row-{done}")).is_none());
        assert!(window.try_find(format!("rail-row-{stopped}")).is_none());
        assert!(window.try_find(format!("rail-ended-{lead}")).is_none());
    });
    assert_eq!(
        page.read_with(cx, |p, cx| p.rail().read(cx).rows(cx)),
        [
            RailRow::Agent(lead.clone()),
            RailRow::Agent(running.clone())
        ]
    );
}

/// Runs the clock `by` forward, a frame at a time, as the platform would.
fn run_for(by: Duration, cx: &mut VisualTestContext) {
    let step = Duration::from_millis(16);
    let mut gone = Duration::ZERO;
    while gone < by {
        cx.executor().advance_clock(step);
        cx.update(|window, cx| window.simulate_next_frame(cx));
        cx.run_until_parked();
        gone += step;
    }
}

fn row_ids(page: &Entity<SessionPage>, cx: &mut VisualTestContext) -> Vec<gpui_kit::EntityId> {
    page.read_with(cx, |p, cx| {
        p.conversation()
            .read(cx)
            .rows()
            .iter()
            .map(|row| row.entity_id())
            .collect()
    })
}

#[gpui_kit::test]
fn a_session_whose_workspace_is_removed_keeps_its_page_without_its_facts_and_reads_nothing_again(
    cx: &mut TestAppContext,
) {
    let user = team_user();
    let (lead, _mcp, _) = lead_in_w(&user);
    let (shell, cx) = open_session(&user, &lead, 1280., cx);
    let page = session_page(&shell, cx);
    until(&shell, cx, "the workspace's facts", |cx| {
        page.read_with(cx, |p, cx| {
            p.rail()
                .read(cx)
                .place()
                .is_some_and(|place| !place.repositories.is_empty())
        })
    });
    // A workspace is removed once nothing works in it: the lead ends first.
    user.call("agent.stop", json!({"agent": lead})).unwrap();
    until(&shell, cx, "the session ended", |cx| {
        shell.read_with(cx, |s, _| {
            s.snapshot()
                .session(&lead)
                .is_some_and(|session| session.ended)
        })
    });
    let rows = row_ids(&page, cx);
    assert_eq!(page.read_with(cx, |p, _| p.histories()), 1);

    user.call("workspace.remove", json!({"project": "app", "name": "w"}))
        .unwrap();
    until(&shell, cx, "the facts are gone", |cx| {
        page.read_with(cx, |p, cx| p.rail().read(cx).place().is_none())
    });
    let deadline = Instant::now() + Duration::from_secs(1);
    until(&shell, cx, "a second has passed", |_| {
        Instant::now() > deadline
    });

    assert!(page.read_with(cx, |p, cx| p.rail().read(cx).place().is_none()));
    assert_eq!(
        page.read_with(cx, |p, _| p.histories()),
        1,
        "the conversation was read once"
    );
    assert_eq!(
        row_ids(&page, cx)[..rows.len()],
        rows[..],
        "the rows already there were kept"
    );
}

#[test]
fn a_daemon_that_answers_after_the_read_timeout_is_waited_for() {
    use std::io::Write;
    let (client, mut daemon) = std::os::unix::net::UnixStream::pair().unwrap();
    client
        .set_read_timeout(Some(Duration::from_millis(50)))
        .unwrap();
    let answering = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(400));
        // The line comes in two parts, the second after another timeout.
        daemon.write_all(b"{\"id\":\"1\",").unwrap();
        std::thread::sleep(Duration::from_millis(200));
        daemon.write_all(b"\"result\":{}}\n").unwrap();
    });

    assert_eq!(
        common::read_line_patiently(client),
        "{\"id\":\"1\",\"result\":{}}\n"
    );
    answering.join().unwrap();
}

#[test]
fn a_daemon_that_is_gone_ends_the_wait_at_once() {
    let (client, daemon) = std::os::unix::net::UnixStream::pair().unwrap();
    client
        .set_read_timeout(Some(Duration::from_millis(50)))
        .unwrap();
    drop(daemon);

    assert_eq!(common::read_line_patiently(client), "");
}

#[gpui_kit::test]
#[should_panic(expected = "what it waited in is over")]
fn a_wait_made_while_a_stream_goes_fails_when_the_stream_ends(cx: &mut TestAppContext) {
    let user = team_user();
    let (shell, cx) = window(&user, Arc::new(user.connector()), 1280., cx);
    let began = Instant::now();
    until_while(
        &shell,
        cx,
        "a card that never comes",
        || began.elapsed() < Duration::from_millis(1500),
        |_| false,
    );
}

#[gpui_kit::test]
fn a_card_appears_while_another_session_streams_without_pause(cx: &mut TestAppContext) {
    let user = team_user();
    let pieces: Vec<serde_json::Value> = (0..3000)
        .flat_map(|n| [json!({"say": format!("{n} ")}), json!({"wait": 10})])
        .collect();
    user.fake_script(json!({"turns": [
        {"when": "HANG", "do": [{"hang": true}]},
        {"when": "STREAM", "do": pieces}
    ]}));
    let (lead, mcp, _) = lead_in_w(&user);
    let streamer = user
        .call(
            "agent.run",
            json!({"project": "app", "message": "STREAM for a while"}),
        )
        .unwrap()["agent"]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    eventually("the other session streams", || {
        user.call("agent.show", json!({"agent": streamer})).unwrap()["events"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|e| e["name"] == "agent.message")
            .count()
            > 20
    });
    let (shell, cx) = open_session(&user, &lead, 1280., cx);

    let number = held_number(mcp.call("fs_read", json!({"path": ".env"})));
    // The stream is thirty seconds of pieces at the least, and the card must come before its end:
    // it does not wait for a pause. No time is asked of the card: how long it takes is the
    // machine's, so the wait ends with the stream, not on a clock.
    let streams = || {
        user.call("agent.show", json!({"agent": streamer})).unwrap()["agent"]["state"] == "working"
    };
    until_while(&shell, cx, "the card is shown", streams, |cx| {
        cx.update(|window, _| window.try_find(format!("allow-{number}")).is_some())
    });
    assert!(streams(), "the other session still streams");
}

/// Events of the shown agent made up for the page, numbered from `seq`.
fn made_up(seq: u64, name: &str, data: serde_json::Value) -> flottille_core::protocol::Event {
    flottille_core::protocol::Event {
        seq,
        at: seq,
        name: name.into(),
        data,
    }
}

/// Gives the page a conversation of `turns` messages and replies, as its link would.
fn read_turns(page: &Entity<SessionPage>, turns: u64, cx: &mut VisualTestContext) {
    let events = (0..turns)
        .flat_map(|n| {
            [
                made_up(
                    2 * n + 1,
                    "agent.prompted",
                    json!({"text": format!("[flottille:user]\nmessage {n}")}),
                ),
                made_up(
                    2 * n + 2,
                    "agent.message",
                    json!({"text": format!("reply {n}")}),
                ),
            ]
        })
        .collect();
    page.update(cx, |p, cx| {
        let token = p.token().unwrap();
        p.apply(
            token,
            flottille_window::session_link::SessionUpdate::History {
                events,
                earlier: false,
            },
            cx,
        )
    });
}

#[gpui_kit::test]
fn a_streamed_piece_costs_one_row_however_long_the_conversation(cx: &mut TestAppContext) {
    let user = team_user();
    let (lead, _mcp, _) = lead_in_w(&user);
    let (shell, cx) = open_session(&user, &lead, 1280., cx);
    let page = session_page(&shell, cx);
    settle(cx);
    let mut costs = Vec::new();
    for turns in [5, 500] {
        read_turns(&page, turns, cx);
        cx.update(|window, cx| window.simulate_next_frame(cx));
        cx.run_until_parked();
        let rows = row_ids(&page, cx).len();
        assert_eq!(rows as u64, 2 * turns);
        let touched = |cx: &mut VisualTestContext| {
            page.read_with(cx, |p, cx| p.conversation().read(cx).touched())
        };
        let (before, started) = (touched(cx), Instant::now());
        let mut drawn = Duration::ZERO;
        for piece in 0..100 {
            page.update(cx, |p, cx| {
                let token = p.token().unwrap();
                p.apply(
                    token,
                    flottille_window::session_link::SessionUpdate::Live(made_up(
                        10_000 + piece,
                        "agent.message",
                        json!({"text": " more"}),
                    )),
                    cx,
                );
                // At the next tick, which nothing turns here.
                p.take_pieces(cx);
            });
            let frame = Instant::now();
            cx.update(|window, cx| window.simulate_next_frame(cx));
            drawn += frame.elapsed();
        }
        let applied = started.elapsed() - drawn;
        assert_eq!(
            touched(cx) - before,
            100,
            "one row per piece, with {rows} rows"
        );
        costs.push((rows, applied / 100, drawn / 100));
    }
    for (rows, applied, drawn) in costs {
        eprintln!("{rows} rows: {applied:?} to apply a piece, {drawn:?} to draw its frame");
    }
}

#[gpui_kit::test]
fn a_call_left_running_shows_interrupted_when_the_conversation_is_read(cx: &mut TestAppContext) {
    let user = team_user();
    let (lead, _mcp, _) = lead_in_w(&user);
    let (shell, cx) = open_session(&user, &lead, 1280., cx);
    let page = session_page(&shell, cx);
    page.update(cx, |p, cx| {
        let token = p.token().unwrap();
        p.apply(
            token,
            flottille_window::session_link::SessionUpdate::History {
                events: vec![
                    made_up(1, "agent.thought", json!({"text": "Let me look"})),
                    made_up(
                        2,
                        "agent.tool_call",
                        json!({"id": "t", "title": "fs_read", "status": "in_progress"}),
                    ),
                    made_up(9, "agent.turn_ended", json!({"stop_reason": "cancelled"})),
                ],
                earlier: false,
            },
            cx,
        )
    });
    settle(cx);

    let blocks = blocks(&page, cx);
    let Block::Steps { calls } = &blocks[1] else {
        panic!("{blocks:?}");
    };
    assert_eq!(
        calls[0].state,
        flottille_window::conversation::CallState::Interrupted
    );
    assert!(matches!(blocks[0], Block::Thought { until: Some(_), .. }));
    let marks = page.read_with(cx, |p, cx| {
        p.conversation().read(cx).rows()[1].read(cx).marks(cx)
    });
    assert_eq!(marks, [AgentState::Stopped], "no spinner at rest");
    unfold(&page, 1, cx);
    cx.update(|window, cx| {
        assert_eq!(
            window.find("row-1-steps-toggle").label(),
            Some("1 step · fs_read")
        );
        assert!(window.try_find("step-1-0").is_none(), "folded");
        window.click("row-1-steps-toggle", cx);
    });
    frame(cx);
    cx.update(|window, _| assert!(window.try_find("step-1-0").is_some()));
}

#[gpui_kit::test]
fn an_answered_request_keeps_its_record_when_the_page_is_opened_again(cx: &mut TestAppContext) {
    let user = team_user();
    let (lead, mcp, _) = lead_in_w(&user);
    let (_worker_id, worker) = worker(&user, &mcp, "read the settings");
    let forwarded = held_number(worker.call("fs_read", json!({"path": ".env"})));
    let answer = mcp.call(
        "approval_answer",
        json!({"request_id": forwarded, "decision": "forward", "why": "it needs the name"}),
    );
    assert!(!answer.error, "{}", answer.text);
    user.call("approval.deny", json!({"number": forwarded}))
        .unwrap();
    let own = held_number(mcp.call("fs_read", json!({"path": ".env"})));
    user.call("approval.approve", json!({"number": own}))
        .unwrap();

    let (shell, cx) = open_session(&user, &lead, 1280., cx);
    let recorded = |cx: &mut VisualTestContext| {
        session_page(&shell, cx).read_with(cx, |p, cx| {
            p.conversation()
                .read(cx)
                .rows()
                .iter()
                .filter(|row| row.read(cx).card().and_then(|c| c.record()).is_some())
                .count()
        })
    };
    until(&shell, cx, "both records are read", |cx| recorded(cx) == 2);
    settle(cx);
    // Answered, they are steps of the work, in its group.
    unfold_request(&shell, forwarded, cx);
    unfold_request(&shell, own, cx);
    cx.update(|window, _| {
        assert!(
            window
                .try_find(format!("approval-record-{forwarded}"))
                .is_some()
        );
        assert!(window.try_find(format!("approval-record-{own}")).is_some());
    });
    let records = session_page(&shell, cx).read_with(cx, |p, cx| {
        p.conversation()
            .read(cx)
            .rows()
            .iter()
            .filter_map(|row| row.read(cx).card().and_then(|c| c.record()))
            .collect::<Vec<_>>()
    });
    assert_eq!(
        records,
        [
            "Denied · Read .env · read the settings",
            "Allowed · Read .env · the conversation"
        ]
    );
}

#[gpui_kit::test]
fn a_long_conversation_shows_its_last_page_and_earlier_ones_as_the_user_scrolls_up(
    cx: &mut TestAppContext,
) {
    let user = team_user();
    let pieces: Vec<serde_json::Value> =
        (0..1100).map(|n| json!({"say": format!("{n} ")})).collect();
    user.fake_script(json!({"turns": [
        {"when": "HANG", "do": [{"hang": true}]},
        {"when": "talk", "do": pieces}
    ]}));
    let (lead, mcp, _) = lead_in_w(&user);
    let (child, _worker) = worker(&user, &mcp, "build the form");
    send(&user, &lead, "talk at length");
    eventually("the long turn ends", || {
        user.call("agent.show", json!({"agent": lead, "before": u64::MAX}))
            .unwrap()["events"]
            .as_array()
            .unwrap()
            .last()
            .is_some_and(|e| e["name"] == "agent.turn_ended")
    });
    let (shell, cx) = open_session(&user, &lead, 1280., cx);
    let page = session_page(&shell, cx);
    until(&shell, cx, "the sub-agents' list", |cx| {
        blocks(&page, cx).contains(&Block::SubAgents)
    });
    settle(cx);

    assert!(page.read_with(cx, |p, cx| p.conversation().read(cx).has_earlier()));
    let shown = blocks(&page, cx);
    assert_eq!(
        shown[0],
        Block::SubAgents,
        "launched before the page read: first, not where the tree came"
    );
    let groups = page.read_with(cx, |p, cx| p.conversation().read(cx).groups());
    assert!(
        !groups.iter().any(|group| group.contains(&0)),
        "the list stays in sight: {groups:?}"
    );
    assert!(
        !shown.contains(&Block::Message {
            from: "you".into(),
            text: "lead the work".into(),
            images: Vec::new(),
            commands: None,
            quotes: Vec::new(),
        }),
        "the first message is on an earlier page"
    );
    assert!(matches!(shown.last(), Some(Block::Text { text }) if text.ends_with("1099 ")));

    // Scrolled up to the start of what is shown, as a reader would.
    let middle = cx.update(|window, _| {
        window
            .find(format!("conversation-{lead}"))
            .bounds()
            .center()
    });
    for _ in 0..20 {
        cx.simulate_event(gpui_kit::ScrollEvent {
            position: middle,
            delta: gpui_kit::ScrollDelta::Pixels(gpui_kit::point(px(0.), px(2000.))),
            ..Default::default()
        });
        settle(cx);
    }
    assert!(
        cx.update(|window, _| window.try_find("row-0-sub-agents").is_some()),
        "drawn, not folded under a group"
    );
    // The scroll to the start asked for the earlier page by itself.
    until(&shell, cx, "the earlier page", |cx| {
        blocks(&page, cx)[0]
            == Block::Message {
                from: "you".into(),
                text: "lead the work".into(),
                images: Vec::new(),
                commands: None,
                quotes: Vec::new(),
            }
    });
    settle(cx);
    assert!(!page.read_with(cx, |p, cx| p.conversation().read(cx).has_earlier()));
    let listed = page.read_with(cx, |p, cx| {
        p.conversation()
            .read(cx)
            .rows()
            .iter()
            .flat_map(|row| row.read(cx).sub_agents().to_vec())
            .map(|a| a.id)
            .collect::<Vec<_>>()
    });
    assert_eq!(listed, [child]);
}

#[gpui_kit::test]
fn an_answer_given_on_one_session_s_page_is_not_applied_to_another(cx: &mut TestAppContext) {
    let user = team_user();
    let (lead, mcp, _) = lead_in_w(&user);
    let other = start(&user, "app", None, "another task");
    let (shell, cx) = open_session(&user, &lead, 1280., cx);
    let number = held_number(mcp.call("fs_read", json!({"path": ".env"})));
    until(&shell, cx, "the card is shown", |cx| {
        cx.update(|window, _| window.try_find(format!("allow-{number}")).is_some())
    });
    settle(cx);

    // Answered, then another session opened before the daemon's answer is taken.
    cx.update(|window, cx| window.click(format!("allow-{number}"), cx));
    cx.update(|window, cx| window.click(session_id(&other), cx));
    eventually("the request is decided", || {
        user.call("approval.list", json!({})).unwrap()["requests"]
            .as_array()
            .unwrap()
            .is_empty()
    });
    until(&shell, cx, "the other session's page", |cx| {
        session_page(&shell, cx).read_with(cx, |p, _| p.id() == other)
    });
    settle(cx);
    let page = session_page(&shell, cx);
    assert_eq!(
        page.read_with(cx, |p, _| p.decision(number).map(str::to_owned)),
        None
    );

    cx.update(|window, cx| window.click(session_id(&lead), cx));
    until(&shell, cx, "the decision on its own page", |cx| {
        session_page(&shell, cx)
            .read_with(cx, |p, _| p.id() == lead && p.decision(number).is_some())
    });
    // Answered, it is a step of the work, in its group.
    settle(cx);
    unfold_request(&shell, number, cx);
    until(&shell, cx, "the record on its own page", |cx| {
        cx.update(|window, _| {
            window
                .try_find(format!("approval-record-{number}"))
                .is_some()
        })
    });
}

#[gpui_kit::test]
fn an_answer_taken_before_a_page_has_read_its_conversation_finds_the_request_in_it(
    cx: &mut TestAppContext,
) {
    let user = team_user();
    let (lead, mcp, _) = lead_in_w(&user);
    let other = start(&user, "app", None, "another task");
    let third = start(&user, "app", None, "a third task");
    // The daemon's answer to the click, and what a page reads of the conversation, reach the
    // window when the test lets them.
    let (connect, held) = holding_answers(&user, &["approval.approve", "agent.show"]);
    held.lock().unwrap().remove("agent.show");
    let (shell, cx) = open_session_through(&user, connect, &lead, 1280., cx);
    let number = held_number(mcp.call("fs_read", json!({"path": ".env"})));
    until(&shell, cx, "the card is shown", |cx| {
        cx.update(|window, _| window.try_find(format!("allow-{number}")).is_some())
    });
    settle(cx);
    cx.update(|window, cx| window.click(format!("allow-{number}"), cx));
    eventually("the request is decided", || {
        user.call("approval.list", json!({})).unwrap()["requests"]
            .as_array()
            .unwrap()
            .is_empty()
    });

    // The session's page is opened again, its conversation not read yet; then the daemon's answer
    // to the click reaches the window. Two other sessions shown meanwhile, the window no longer
    // keeps its page.
    for session in [&other, &third] {
        cx.update(|window, cx| window.click(session_id(session), cx));
        until(&shell, cx, "another session's page", |cx| {
            session_page(&shell, cx).read_with(cx, |p, _| p.id() == *session)
        });
        settle(cx);
    }
    held.lock().unwrap().insert("agent.show");
    cx.update(|window, cx| window.click(session_id(&lead), cx));
    until(&shell, cx, "the session's page, not read", |cx| {
        session_page(&shell, cx).read_with(cx, |p, _| p.id() == lead)
    });
    held.lock().unwrap().remove("approval.approve");
    until(&shell, cx, "the decision on its own page", |cx| {
        session_page(&shell, cx).read_with(cx, |p, _| p.decision(number).is_some())
    });
    let page = session_page(&shell, cx);
    assert!(blocks(&page, cx).is_empty(), "the conversation is not read");

    // Its conversation arrives, and the request's line is a step of the work, in its group.
    held.lock().unwrap().remove("agent.show");
    settle(cx);
    unfold_request(&shell, number, cx);
    until(&shell, cx, "the record on its own page", |cx| {
        cx.update(|window, _| {
            window
                .try_find(format!("approval-record-{number}"))
                .is_some()
        })
    });
}

#[gpui_kit::test]
fn text_typed_while_a_reply_sends_is_kept(cx: &mut TestAppContext) {
    let user = team_user();
    let (lead, _mcp, _) = lead_in_w(&user);
    let (shell, cx) = open_session(&user, &lead, 1280., cx);
    settle(cx);
    cx.update(|window, cx| window.click("reply-field", cx));
    cx.simulate_input("first");
    cx.simulate_keystrokes("enter");
    let reply = shell
        .read_with(cx, |s, _| s.reply_of(&lead).cloned())
        .unwrap();
    assert!(reply.read_with(cx, |r, _| r.is_sending()));

    cx.simulate_input(" and then");
    until(&shell, cx, "the daemon took the message", |cx| {
        reply.read_with(cx, |r, _| !r.is_sending())
    });

    // The field emptied as the message was sent: what was typed after it is all it holds.
    assert_eq!(
        reply.read_with(cx, |r, cx| r.field().read(cx).value().to_string()),
        " and then"
    );
    let prompts = user.received_requests("session/prompt");
    assert!(prompts.iter().any(|p| p.to_string().contains("first")));
}

// Providers (#27).

/// A user whose Claude and OpenCode each stand on a fake ACP agent, both enabled. OpenCode's lead
/// launches a helper on Claude when told to.
fn providers_user() -> User {
    let user = User::with_fake_providers();
    user.provider_script(
        "claude",
        json!({"models": ["fake-small", "fake-large"], "efforts": ["low", "high"]}),
    );
    user.provider_script(
        "opencode",
        json!({"models": ["open/small", "open/medium"], "efforts": ["low", "high"], "turns": [
            {"when": "launch a helper", "do": [{"mcp": {"tool": "agent_launch", "arguments": {"kind": "child",
                "title": "helper", "brief": "check the docs", "provider": "claude",
                "model": "fake-large"}}}]}
        ]}),
    );
    std::fs::write(user.path("os-release"), "NAME=Test\nID=test\n").unwrap();
    user
}

fn composer_offers(composer: &Entity<Composer>, cx: &mut VisualTestContext) -> Vec<String> {
    composer.read_with(cx, |c, _| c.offered())
}

fn open_settings(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> Entity<SettingsPage> {
    // Tall enough for every section to be in sight.
    cx.simulate_resize(size(px(1280.), px(2400.)));
    cx.update(|window, cx| window.click("settings", cx));
    until(shell, cx, "the settings page is shown", |cx| {
        shell.read_with(cx, |s, cx| s.main().read(cx).settings_page().is_some())
    });
    settle(cx);
    shell
        .read_with(cx, |s, cx| s.main().read(cx).settings_page().cloned())
        .unwrap()
}

/// The sections of the global Settings page, by key.
fn settings_keys() -> Vec<&'static str> {
    flottille_window::settings::SECTIONS
        .iter()
        .map(|(key, _)| *key)
        .collect()
}

/// The sections of Settings that are drawn, by their keys, in the order of the tabs.
fn settings_shown(cx: &mut VisualTestContext) -> Vec<&'static str> {
    cx.update(|window, _| {
        [
            "providers",
            "accounts",
            "rules",
            "tool-results",
            "sessions",
            "judge",
            "guidance",
            "vault",
            "appearance",
            "workspaces",
            "developer",
            "usage-summary",
            "notifications-kinds",
            "notifications-sound",
            "notifications-quiet",
            "memory-given",
            "memory-keep",
            "memory-writer",
            "memory-types",
        ]
        .into_iter()
        .filter(|key| {
            window
                .try_find(format!("{key}-title"))
                .is_some_and(|found| found.visible())
        })
        .collect()
    })
}

/// The sections of Settings' Agents tab, in order: Claude's accounts after the providers (#1772).
const AGENTS_SECTIONS: [&str; 5] = ["providers", "accounts", "rules", "tool-results", "sessions"];

/// Scrolls Settings' page, up or down, until the element `id` is in view, as the user scrolls
/// to it: the Agents tab is taller than the window.
fn scroll_settings_to(shell: &Entity<Shell>, cx: &mut VisualTestContext, id: &str) {
    until(shell, cx, &format!("{id} is drawn"), |cx| {
        cx.update(|window, _| window.try_find(id.to_owned()).is_some())
    });
    for _ in 0..40 {
        let (page, title) = cx.update(|window, _| {
            (
                window.find("settings-page").bounds(),
                window.find(id.to_owned()).bounds(),
            )
        });
        let delta = if title.bottom() > page.bottom() {
            -200.
        } else if title.top() < page.top() {
            200.
        } else {
            break;
        };
        cx.simulate_event(gpui_kit::ScrollEvent {
            position: page.center(),
            delta: gpui_kit::ScrollDelta::Pixels(gpui_kit::point(px(0.), px(delta))),
            ..Default::default()
        });
        settle(cx);
    }
    until(shell, cx, &format!("{id} scrolled into view"), |cx| {
        cx.update(|window, _| window.find(id.to_owned()).visible())
    });
}

/// Settings shows its Agents tab alone: scrolled through, each of its sections comes into view
/// in turn, and nothing of another tab ever does.
fn assert_agents_alone(shell: &Entity<Shell>, cx: &mut VisualTestContext) {
    for key in AGENTS_SECTIONS {
        scroll_settings_to(shell, cx, &format!("{key}-title"));
        let shown = settings_shown(cx);
        assert!(
            shown.iter().all(|key| AGENTS_SECTIONS.contains(key)),
            "{shown:?}"
        );
    }
}

/// Clicks the tab of the section `key` in Settings and lets its section arrive.
fn choose_settings_tab(key: &str, cx: &mut VisualTestContext) {
    let id = format!("settings-tabs-{key}");
    // The tabs scroll sideways once they are more than their row holds: the tab is brought into
    // view first, as the user would.
    for _ in 0..20 {
        let (row, tab) = cx.update(|window, _| {
            (
                window.find("settings-tabs").bounds(),
                window.find(id.clone()).bounds(),
            )
        });
        let delta = if tab.right() > row.right() {
            -200.
        } else if tab.left() < row.left() {
            200.
        } else {
            break;
        };
        cx.simulate_event(gpui_kit::ScrollEvent {
            position: row.center(),
            delta: gpui_kit::ScrollDelta::Pixels(gpui_kit::point(px(delta), px(0.))),
            ..Default::default()
        });
        settle(cx);
    }
    cx.update(|window, cx| window.click(id, cx));
    settle(cx);
}

#[gpui_kit::test]
fn opening_settings_shows_the_agents_tab_alone(cx: &mut TestAppContext) {
    let user = providers_user();
    let (shell, cx) = window(&user, Arc::new(user.connector()), 1280., cx);
    let page = open_settings(&shell, cx);
    until(&shell, cx, "the providers are read", |cx| {
        page.read_with(cx, |p, _| p.providers().known)
    });
    settle(cx);
    assert_eq!(page.read_with(cx, |p, _| p.tab()), 0);
    assert_eq!(settings_shown(cx)[0], "providers", "it opens at its top");
    assert_agents_alone(&shell, cx);
    cx.update(|window, _| {
        assert_eq!(
            window.find("settings-tabs-agents").selected(),
            Some(true),
            "the first tab is the chosen one"
        );
        assert_eq!(
            window.find("settings-tabs-approvals").selected(),
            Some(false)
        );
    });
}

#[gpui_kit::test]
fn settings_has_nine_tabs_in_order(cx: &mut TestAppContext) {
    assert_eq!(
        flottille_window::settings::SECTIONS[..],
        [
            ("agents", "Agents"),
            ("approvals", "Approvals"),
            ("features", "Features"),
            ("memory", "Memory"),
            ("notifications", "Notifications"),
            ("vault", "Vault"),
            ("machines", "Machines"),
            ("usage", "Usage"),
            ("general", "General"),
        ]
    );
    let user = providers_user();
    let (shell, cx) = window(&user, Arc::new(user.connector()), 1280., cx);
    let page = open_settings(&shell, cx);
    until(&shell, cx, "the providers are read", |cx| {
        page.read_with(cx, |p, _| p.providers().known)
    });
    settle(cx);
    cx.update(|window, _| {
        let lefts: Vec<_> = settings_keys()
            .iter()
            .map(|key| window.find(format!("settings-tabs-{key}")).bounds().left())
            .collect();
        assert_eq!(lefts.len(), 9);
        assert!(lefts.windows(2).all(|pair| pair[0] < pair[1]), "{lefts:?}");
        assert!(
            window.try_find("settings-tabs-guidance").is_none(),
            "the guidance has no tab of its own"
        );
    });
}

/// Whether Settings' modal is drawn open.
fn settings_modal_open(cx: &mut VisualTestContext) -> bool {
    cx.update(|window, _| {
        window
            .try_find("settings-dialog-title")
            .is_some_and(|title| title.visible())
    })
}

#[gpui_kit::test]
fn settings_open_as_a_modal_over_the_session_that_stays_behind(cx: &mut TestAppContext) {
    let user = user();
    project(&user, "atlas");
    let lead = start(&user, "atlas", None, "Hello");
    let (shell, cx) = open_session(&user, &lead, 1280., cx);
    settle(cx);
    let before = session_page(&shell, cx);

    // The top bar's Settings: a modal over the session, which is still drawn behind it.
    cx.update(|window, cx| window.click("settings", cx));
    until(&shell, cx, "Settings is open", |cx| {
        shell.read_with(cx, |s, cx| s.main().read(cx).settings_page().is_some())
    });
    settle(cx);
    assert!(settings_modal_open(cx), "Settings is a modal");
    assert!(
        cx.update(|window, _| window.find("settings-dialog-scrim").visible()),
        "over a scrim"
    );
    assert_eq!(
        session_page(&shell, cx).entity_id(),
        before.entity_id(),
        "the session stays behind it"
    );
    cx.update(|window, _| {
        assert!(window.find("settings-tabs-agents").visible());
        assert!(window.find(session_id(&lead)).visible(), "the sidebar too");
    });

    // Escape closes it: the session is where it was, the same page.
    cx.simulate_keystrokes("escape");
    settle(cx);
    assert!(!settings_modal_open(cx), "Escape closes it");
    assert!(shell.read_with(cx, |s, cx| s.main().read(cx).settings_page().is_none()));
    assert_eq!(session_page(&shell, cx).entity_id(), before.entity_id());
    assert_eq!(
        shell.read_with(cx, |s, _| s.selected().cloned()),
        Some(Selection::Session(lead.clone())),
        "the session is the page again"
    );

    // Its close button closes it too.
    cx.update(|window, cx| window.click("settings", cx));
    settle(cx);
    assert!(settings_modal_open(cx));
    cx.update(|window, cx| window.click("settings-dialog-close", cx));
    settle(cx);
    assert!(!settings_modal_open(cx), "the close button closes it");
    assert_eq!(session_page(&shell, cx).entity_id(), before.entity_id());
}

#[gpui_kit::test]
fn an_edit_opens_its_dialog_above_settings_and_escape_closes_that_dialog_alone(
    cx: &mut TestAppContext,
) {
    let user = providers_user();
    let (shell, cx) = window(&user, Arc::new(user.connector()), 1280., cx);
    let page = open_settings(&shell, cx);
    choose_settings_tab("general", cx);
    let editor = page.read_with(cx, |p, _| p.about().clone());
    until(&shell, cx, "About you is read", |cx| {
        editor.read_with(cx, |e, _| e.shown().is_some())
    });
    settle(cx);
    cx.update(|window, cx| window.click("about-edit", cx));
    settle(cx);
    let (dialog, settings) = cx.update(|window, _| {
        (
            window.find("about-dialog").bounds(),
            window.find("settings-dialog").bounds(),
        )
    });
    assert!(settings_modal_open(cx));
    assert!(
        dialog.size.width < settings.size.width,
        "the dialog is over Settings"
    );
    let about_open = |cx: &mut VisualTestContext| {
        cx.update(|window, _| {
            window
                .try_find("about-dialog-title")
                .is_some_and(|title| title.visible())
        })
    };
    assert!(about_open(cx), "About you's dialog is open");

    // Escape closes the dialog on top, and Settings stays.
    cx.simulate_keystrokes("escape");
    settle(cx);
    assert!(!about_open(cx), "the dialog closed");
    assert!(settings_modal_open(cx), "Settings is still open");
    // Then Settings.
    cx.simulate_keystrokes("escape");
    settle(cx);
    assert!(!settings_modal_open(cx));
}

#[gpui_kit::test]
fn each_edit_dialog_of_general_gives_its_first_field_the_focus(cx: &mut TestAppContext) {
    let user = user();
    let (shell, cx) = window(&user, Arc::new(user.connector()), 1280., cx);
    cx.simulate_resize(size(px(1280.), px(3200.)));
    let page = open_settings(&shell, cx);
    choose_settings_tab("general", cx);
    let (about, travelled, workspaces) = page.read_with(cx, |p, _| {
        (
            p.about().clone(),
            p.travelled_folder().clone(),
            p.workspaces_folder().clone(),
        )
    });
    until(&shell, cx, "General is read", |cx| {
        about.read_with(cx, |e, _| e.shown().is_some())
            && travelled.read_with(cx, |s, _| s.shown().is_some())
            && workspaces.read_with(cx, |s, _| s.shown().is_some())
    });
    settle(cx);
    let focused = |field: gpui_kit::FocusHandle, cx: &mut VisualTestContext| {
        cx.update(|window, _| field.is_focused(window))
    };

    // About you: its name.
    cx.update(|window, cx| window.click("about-edit", cx));
    settle(cx);
    let name = about.read_with(cx, |e, cx| {
        e.name_field().unwrap().read(cx).focus_handle(cx)
    });
    assert!(focused(name, cx), "About you's name has the focus");
    cx.simulate_keystrokes("escape");
    settle(cx);

    // Projects from other machines: its folder.
    cx.update(|window, cx| window.click("travelled-folder-change", cx));
    settle(cx);
    let folder = travelled.read_with(cx, |s, cx| s.field().unwrap().read(cx).focus_handle(cx));
    assert!(focused(folder, cx), "the folder has the focus");
    cx.simulate_keystrokes("escape");
    settle(cx);

    // A workspaces folder of one's own: its folder.
    cx.update(|window, cx| window.click("workspaces-choice-default-own", cx));
    settle(cx);
    let own = workspaces.read_with(cx, |s, cx| s.field().unwrap().read(cx).focus_handle(cx));
    assert!(focused(own, cx), "the workspaces folder has the focus");
    // Escape closes the dialog, and Settings stays.
    cx.simulate_keystrokes("escape");
    settle(cx);
    assert!(settings_modal_open(cx));
}

#[gpui_kit::test]
fn each_way_into_settings_opens_the_modal_on_its_tab(cx: &mut TestAppContext) {
    use flottille_window::settings::Reveal as At;
    let user = providers_user();
    let (shell, cx) = window(&user, Arc::new(user.connector()), 1280., cx);
    let tab_of = |key: &str| settings_keys().iter().position(|k| *k == key).unwrap();
    let close = |cx: &mut VisualTestContext| {
        cx.simulate_keystrokes("escape");
        settle(cx);
        assert!(!settings_modal_open(cx));
    };
    let shown_tab = |cx: &mut VisualTestContext| {
        shell.read_with(cx, |s, cx| {
            s.main()
                .read(cx)
                .settings_page()
                .map(|page| page.read(cx).tab())
        })
    };
    // A link to a section: Machines, the version (General), the judge (Approvals).
    for (at, key) in [
        (At::Machines, "machines"),
        (At::Version, "general"),
        (At::Judge, "approvals"),
    ] {
        shell.update_in(cx, |s, window, cx| s.open_settings_at(at, window, cx));
        settle(cx);
        assert!(settings_modal_open(cx), "{key}");
        assert_eq!(shown_tab(cx), Some(tab_of(key)), "{key}");
        close(cx);
    }
    // A tab asked by its place (Usage).
    shell.update_in(cx, |s, window, cx| {
        s.open_settings_tab(tab_of("usage"), window, cx)
    });
    settle(cx);
    assert!(settings_modal_open(cx));
    assert_eq!(shown_tab(cx), Some(tab_of("usage")));
    close(cx);
    // The top bar's button opens it on its first tab.
    cx.update(|window, cx| window.click("settings", cx));
    settle(cx);
    assert!(settings_modal_open(cx));
    assert_eq!(shown_tab(cx), Some(0));
}

#[gpui_kit::test]
fn general_starts_with_about_you_and_ends_with_developer_mode(cx: &mut TestAppContext) {
    let user = providers_user();
    let (shell, cx) = window(&user, Arc::new(user.connector()), 1280., cx);
    // Tall enough for every section of General to be laid out in view.
    cx.simulate_resize(size(px(1280.), px(4000.)));
    let page = open_settings(&shell, cx);
    choose_settings_tab("general", cx);
    until(
        &shell,
        cx,
        "the developer mode and the version are read",
        |cx| {
            page.read_with(cx, |p, _| p.developer().is_some())
                && cx.update(|window, _| window.try_find("version-title").is_some())
        },
    );
    settle(cx);
    let tops: Vec<_> = cx.update(|window, _| {
        [
            "about-title",
            "appearance-title",
            "workspaces-title",
            "check-flottille-title",
            "version-title",
            "developer-title",
        ]
        .map(|id| (id, window.find(id).bounds().top()))
        .to_vec()
    });
    assert!(
        tops.windows(2).all(|pair| pair[0].1 < pair[1].1),
        "About you first, the version and the update, then Developer mode last: {tops:?}"
    );
}

#[gpui_kit::test]
fn the_approvals_tab_holds_the_auto_judge_and_what_it_is_told(cx: &mut TestAppContext) {
    let user = providers_user();
    let (shell, cx) = window(&user, Arc::new(user.connector()), 1280., cx);
    let page = open_settings(&shell, cx);
    choose_settings_tab("approvals", cx);
    let editor = page.read_with(cx, |page, _| page.judge_guidance().clone());
    until(&shell, cx, "the judge and its guidance are read", |cx| {
        page.read_with(cx, |p, _| p.providers().known)
            && editor.read_with(cx, |e, _| e.shown().is_some())
    });
    settle(cx);
    // Both are on it, each under its own heading.
    assert_eq!(page.read_with(cx, |p, _| p.tab()), 1);
    assert_eq!(text_of("judge-title", cx).as_deref(), Some("Auto judge"));
    assert_eq!(
        text_of("guidance-title", cx).as_deref(),
        Some("What the judge is told")
    );
    cx.update(|window, _| {
        for id in [
            "judge-switch",
            "judge-usage",
            "judge-guidance-text",
            "judge-guidance-reach",
            "judge-guidance-reset",
        ] {
            assert!(window.find(id).visible(), "{id}");
        }
        // One after the other: the Auto judge first, then its guidance.
        let judge = window.find("judge").bounds();
        let guidance = window.find("guidance-title").bounds();
        assert!(window.find("judge-title").bounds().top() < judge.top());
        assert!(
            judge.bottom() <= guidance.top(),
            "the guidance comes after the judge"
        );
        assert!(guidance.bottom() <= window.find("judge-guidance-text").bounds().top());
    });
    assert_eq!(
        cx.update(|window, cx| window.simulate_next_frame(cx)),
        0,
        "nothing moves once both sections are there"
    );
}

#[gpui_kit::test]
fn a_link_to_the_guidance_opens_the_approvals_tab(cx: &mut TestAppContext) {
    use flottille_window::settings::Reveal as At;
    let user = providers_user();
    let (shell, cx) = window(&user, Arc::new(user.connector()), 1280., cx);
    let page = open_settings(&shell, cx);
    let editor = page.read_with(cx, |page, _| page.judge_guidance().clone());
    until(&shell, cx, "the judge and its guidance are read", |cx| {
        page.read_with(cx, |p, _| p.providers().known)
            && editor.read_with(cx, |e, _| e.shown().is_some())
    });
    // A window too short for both: the guidance is below the fold unless something brings it in.
    cx.simulate_resize(size(px(1280.), px(520.)));
    let follow = |at: At, cx: &mut VisualTestContext| {
        cx.update(|window, cx| {
            shell.update(cx, |shell, cx| shell.open_settings_at(at, window, cx))
        });
        settle(cx);
    };
    let in_sight = |cx: &mut VisualTestContext| {
        cx.update(|window, _| {
            let text = window.find("judge-guidance-text").bounds();
            text.top() >= px(0.) && text.bottom() <= window.viewport_size().height
        })
    };
    let judge_in_sight = |cx: &mut VisualTestContext| {
        cx.update(|window, _| {
            let picker = window.find("judge-switch").bounds();
            picker.top() >= px(0.) && picker.bottom() <= window.viewport_size().height
        })
    };

    // The judge's own link (the warning, the notice) shows the judge, from the top.
    choose_settings_tab("general", cx);
    follow(At::Judge, cx);
    assert_eq!(page.read_with(cx, |p, _| p.tab()), 1);
    assert!(judge_in_sight(cx), "the judge is in sight");
    assert!(!in_sight(cx), "the guidance is further down");

    // A link to the guidance opens the same tab with the guidance in view.
    choose_settings_tab("general", cx);
    follow(At::Guidance, cx);
    assert_eq!(page.read_with(cx, |p, _| p.tab()), 1);
    cx.update(|window, _| {
        assert_eq!(
            window.find("settings-tabs-approvals").selected(),
            Some(true)
        );
        assert!(window.find("guidance-title").visible());
    });
    assert!(in_sight(cx), "the guidance is in view");

    // The judge's link after it, with Approvals already chosen (the guidance link, then the
    // mode's warning): the page goes back up to the judge.
    follow(At::Judge, cx);
    assert_eq!(page.read_with(cx, |p, _| p.tab()), 1);
    assert!(judge_in_sight(cx), "the judge is in sight again");
    assert!(!in_sight(cx), "the guidance is further down again");
}

#[gpui_kit::test]
fn choosing_each_settings_tab_shows_its_section_alone(cx: &mut TestAppContext) {
    let user = providers_user();
    let (shell, cx) = window(&user, Arc::new(user.connector()), 1280., cx);
    let page = open_settings(&shell, cx);
    until(&shell, cx, "the providers are read", |cx| {
        page.read_with(cx, |p, _| p.providers().known)
    });
    settle(cx);
    // Forwards, then backwards: each one alone, whichever one it comes from.
    let keys = settings_keys();
    for (at, key) in keys
        .iter()
        .enumerate()
        .skip(1)
        .chain(keys.iter().enumerate().rev())
    {
        choose_settings_tab(key, cx);
        assert_eq!(page.read_with(cx, |p, _| p.tab()), at, "{key}");
        let wanted: &[&str] = match *key {
            // Taller than the window: scrolled through from its top.
            "agents" => {
                assert_eq!(settings_shown(cx)[0], "providers", "agents at its top");
                assert_agents_alone(&shell, cx);
                continue;
            }
            "approvals" => &["judge", "guidance"],
            // Machines, remote off: a notice and a button, no section title (`window_machines.rs`).
            "features" | "machines" => &[],
            "vault" => &["vault"],
            "usage" => &["usage-summary"],
            "memory" => &[
                "memory-given",
                "memory-keep",
                "memory-writer",
                "memory-types",
            ],
            "notifications" => &[
                "notifications-kinds",
                "notifications-sound",
                "notifications-quiet",
            ],
            _ => &["appearance", "workspaces", "developer"],
        };
        assert_eq!(settings_shown(cx), wanted, "{key} alone");
        cx.update(|window, _| {
            assert_eq!(
                window.find(format!("settings-tabs-{key}")).selected(),
                Some(true),
                "{key} is marked"
            );
        });
    }
}

#[gpui_kit::test]
fn choosing_a_settings_tab_slides_the_marker_and_brings_the_section_in(cx: &mut TestAppContext) {
    let user = providers_user();
    let (shell, cx) = window(&user, Arc::new(user.connector()), 1280., cx);
    let page = open_settings(&shell, cx);
    until(&shell, cx, "the providers are read", |cx| {
        page.read_with(cx, |p, _| p.providers().known)
    });
    settle(cx);
    let before = cx.update(|window, _| window.find("settings-tabs-marker").bounds());
    cx.update(|window, cx| window.click("settings-tabs-general", cx));
    cx.update(|window, cx| window.render_frame(cx));
    assert!(
        cx.update(|window, cx| window.simulate_next_frame(cx)) > 0,
        "the marker moves and the section arrives"
    );
    settle(cx);
    let after = cx.update(|window, _| window.find("settings-tabs-marker").bounds());
    let tab = cx.update(|window, _| window.find("settings-tabs-general").bounds());
    assert!(after.left() > before.left());
    assert_eq!(after.left(), tab.left(), "under the chosen tab");
    assert_eq!(
        cx.update(|window, cx| window.simulate_next_frame(cx)),
        0,
        "nothing moves once it is there"
    );
}

#[gpui_kit::test]
fn the_providers_heading_counts_the_providers_in_use_not_the_rows(cx: &mut TestAppContext) {
    let user = providers_user();
    let (shell, cx) = window(&user, Arc::new(user.connector()), 1280., cx);
    let page = open_settings(&shell, cx);
    until(&shell, cx, "the providers are listed", |cx| {
        page.read_with(cx, |p, _| p.providers().known)
    });
    settle(cx);
    let listed = page.read_with(cx, |p, _| p.providers().list.len());
    assert!(listed > 1, "the daemon lists several providers");
    let in_use = page.read_with(cx, |p, _| p.providers().offered().count());
    assert_eq!(text_of("providers-count", cx), Some(in_use.to_string()));
    // No tab counts them: Agents holds more than the providers.
    assert_eq!(text_of("settings-tabs-agents-count", cx), None);
    // One switched off: the heading counts one fewer, the rows stay as many.
    cx.update(|window, cx| window.click("provider-switch-opencode", cx));
    until(&shell, cx, "the heading counts the one left", |cx| {
        text_of("providers-count", cx) == Some((in_use - 1).to_string())
    });
    assert_eq!(page.read_with(cx, |p, _| p.providers().list.len()), listed);
}

#[gpui_kit::test]
fn a_provider_s_switch_keeps_the_provider_s_name_whether_it_is_on_or_off(cx: &mut TestAppContext) {
    let user = providers_user();
    let (shell, cx) = window(&user, Arc::new(user.connector()), 1280., cx);
    let page = open_settings(&shell, cx);
    choose_settings_tab("agents", cx);
    until(&shell, cx, "the providers are listed", |cx| {
        page.read_with(cx, |p, _| p.switch_on("opencode"))
    });
    settle(cx);
    assert_eq!(
        text_of("provider-switch-opencode-label", cx).as_deref(),
        Some("OpenCode")
    );
    cx.update(|window, cx| window.click("provider-switch-opencode", cx));
    until(&shell, cx, "the switch is off", |cx| {
        !page.read_with(cx, |p, _| {
            p.switch_on("opencode") || p.is_pending("opencode")
        })
    });
    settle(cx);
    assert_eq!(
        text_of("provider-switch-opencode-label", cx).as_deref(),
        Some("OpenCode"),
        "an off switch keeps its name and never reads Enabled"
    );
}

#[gpui_kit::test]
fn a_disabled_provider_s_row_says_not_used_and_never_the_config_file(cx: &mut TestAppContext) {
    let user = providers_user();
    let (shell, cx) = window(&user, Arc::new(user.connector()), 1280., cx);
    let page = open_settings(&shell, cx);
    choose_settings_tab("agents", cx);
    until(&shell, cx, "the providers are listed", |cx| {
        page.read_with(cx, |p, _| p.switch_on("opencode"))
    });
    settle(cx);
    assert_eq!(
        text_of("provider-state-opencode", cx).as_deref(),
        Some("Ready")
    );
    cx.update(|window, cx| window.click("provider-switch-opencode", cx));
    until(&shell, cx, "the row says it is not used", |cx| {
        text_of("provider-state-opencode", cx).as_deref()
            == Some("Off: sessions that run keep running")
    });
    for line in said_of(&page, "opencode", cx) {
        assert!(!line.contains("providers.toml"), "{line}");
        assert!(!line.contains("enabled ="), "{line}");
    }
}

#[gpui_kit::test]
fn settings_keep_the_chosen_tab_while_open_and_open_afresh_on_the_first(cx: &mut TestAppContext) {
    let user = providers_user();
    project(&user, "atlas");
    let (shell, cx) = window(&user, Arc::new(user.connector()), 1280., cx);
    let page = open_settings(&shell, cx);
    until(&shell, cx, "the providers are read", |cx| {
        page.read_with(cx, |p, _| p.providers().known)
    });
    choose_settings_tab("general", cx);
    // Asked again while open (the daemon's events, a link, the switcher): the tab stays.
    shell.update_in(cx, |s, window, cx| s.open(Selection::Settings, window, cx));
    settle(cx);
    assert_eq!(
        settings_shown(cx),
        ["appearance", "workspaces", "developer"]
    );
    // Closed and opened again, it opens afresh.
    cx.simulate_keystrokes("escape");
    settle(cx);
    open_project(&shell, "atlas", cx);
    cx.update(|window, cx| window.click("settings", cx));
    settle(cx);
    assert_eq!(page.read_with(cx, |p, _| p.tab()), 0);
    assert_eq!(settings_shown(cx)[0], "providers", "it opens at its top");
    assert_agents_alone(&shell, cx);
}

/// What the settings page says of a provider, line by line.
fn said_of(page: &Entity<SettingsPage>, name: &str, cx: &mut VisualTestContext) -> Vec<String> {
    page.read_with(cx, |page, _| page.said_of(name))
}

#[gpui_kit::test]
fn disabling_one_in_settings_removes_it_from_the_composer_s_picker(cx: &mut TestAppContext) {
    let user = providers_user();
    project(&user, "atlas");
    let (shell, cx) = window(&user, Arc::new(user.connector()), 1280., cx);
    open_project(&shell, "atlas", cx);
    let composer = composer_of(&shell, "atlas", cx);
    until(&shell, cx, "both providers are offered", |cx| {
        composer_offers(&composer, cx) == ["claude", "opencode"]
    });

    let page = open_settings(&shell, cx);
    choose_settings_tab("agents", cx);
    assert!(said_of(&page, "opencode", cx).contains(&"Ready".to_owned()));
    cx.update(|window, cx| window.click("provider-switch-opencode", cx));
    until(&shell, cx, "the page shows it disabled", |cx| {
        said_of(&page, "opencode", cx)
            .iter()
            .any(|line| line == "Off: sessions that run keep running")
    });

    let file = std::fs::read_to_string(user.path("config/flottille/providers.toml")).unwrap();
    assert!(file.contains("enabled = false"), "{file}");
    open_project(&shell, "atlas", cx);
    until(&shell, cx, "only claude is offered", |cx| {
        composer_offers(&composer, cx) == ["claude"]
    });
}

#[gpui_kit::test]
fn choosing_the_other_and_a_model_starts_the_session_on_them_and_the_tree_shows_each_agent_s_provider_and_model(
    cx: &mut TestAppContext,
) {
    let user = providers_user();
    project(&user, "atlas");
    // A first session of OpenCode says its models.
    let first = user
        .call(
            "agent.start",
            json!({"project": "atlas", "provider": "opencode", "message": "hello"}),
        )
        .unwrap()["agent"]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    eventually("its first turn ends", || {
        user.call("agent.show", json!({"agent": first})).unwrap()["agent"]["state"] == "idle"
    });
    let (shell, cx) = window(&user, Arc::new(user.connector()), 1280., cx);
    open_composer(&shell, "atlas", cx);
    let composer = composer_of(&shell, "atlas", cx);
    until(&shell, cx, "the composer starts on the first ready", |cx| {
        composer.read_with(cx, |c, _| c.pick().provider.as_deref() == Some("claude"))
    });

    // One picker: the provider, then its model, then its effort, in one menu.
    cx.update(|window, cx| window.click("agent-picker", cx));
    cx.update(|window, cx| window.click("agent-picker-provider-opencode", cx));
    cx.update(|window, cx| window.click("agent-picker-model-opencode-open-small", cx));
    // The efforts' section opens as the model's efforts come.
    settle(cx);
    cx.update(|window, cx| window.click("agent-picker-effort-high", cx));
    close_picker(cx);
    type_task("Please launch a helper", cx);
    cx.simulate_keystrokes("enter");
    until(&shell, cx, "the session's page opens", |cx| {
        shell.read_with(cx, |s, cx| {
            s.main().read(cx).session_page().is_some_and(|p| {
                !p.read(cx)
                    .id()
                    .starts_with(flottille_window::shell::STARTING)
            })
        })
    });

    let page = session_page(&shell, cx);
    let lead = page.read_with(cx, |p, _| p.id().to_owned());
    let shown = || user.call("agent.show", json!({"agent": lead})).unwrap()["agent"].clone();
    until(&shell, cx, "the agent took its model", |_| {
        shown()["taken"]["model"].is_string()
    });
    let shown = shown();
    assert_eq!(shown["provider"], "opencode");
    // open/small is OpenCode's default: picked, it is asked by its name.
    assert_eq!(shown["chosen"]["model"], "open/small");
    assert_eq!(shown["taken"]["model"], "open/small");
    assert_eq!(shown["chosen"]["effort"], "high");
    until(&shell, cx, "the rail shows both agents", |cx| {
        page.read_with(cx, |p, cx| p.rail().read(cx).agents().len() == 2)
    });
    let rail: Vec<(String, String, Option<String>)> = page.read_with(cx, |p, cx| {
        p.rail()
            .read(cx)
            .agents()
            .iter()
            .map(|a| (a.name.clone(), a.provider.clone(), a.model.clone()))
            .collect()
    });
    assert_eq!(rail[0].1, "opencode");
    assert_eq!(rail[0].2.as_deref(), Some("open/small"));
    assert_eq!(rail[1].1, "claude");
    assert_eq!(rail[1].2.as_deref(), Some("fake-large"));
    let reply = shell
        .read_with(cx, |s, _| s.reply_of(&lead).cloned())
        .unwrap();
    assert_eq!(
        reply.read_with(cx, |r, cx| r.options().read(cx).shown()),
        "opencode · open/small"
    );
}

/// A user whose `opencode` on PATH offers a tool of its own, which its start check finds; Claude stands
/// on the fake agent.
fn unready_opencode_user() -> User {
    let user = User::new();
    for dir in ["bin", "fake-claude"] {
        std::fs::create_dir(user.path(dir)).unwrap();
    }
    std::os::unix::fs::symlink(common::fake_agent(), user.path("fake-claude/agent")).unwrap();
    std::os::unix::fs::symlink(common::program("git"), user.path("bin/git")).unwrap();
    user.opencode_of_version(&user.path("bin/opencode"), "9.9.9");
    user.provider_script(
        "opencode",
        json!({"check": {"tools": ["shell_of_tomorrow"]}}),
    );
    let (claude, bin) = (user.path("fake-claude/agent"), user.path("bin"));
    let user = user
        .with_env("FLOTTILLE_AGENT_COMMAND_CLAUDE", claude.to_str().unwrap())
        .with_env("PATH", bin.to_str().unwrap());
    user.write_providers("[opencode]\nenabled = true\n");
    std::fs::write(user.path("os-release"), "NAME=Test\nID=test\n").unwrap();
    user
}

#[gpui_kit::test]
fn an_unready_provider_shows_its_reason_in_settings_and_is_not_offered(cx: &mut TestAppContext) {
    let user = unready_opencode_user();
    project(&user, "atlas");
    let (shell, cx) = window(&user, Arc::new(user.connector()), 1280., cx);
    let page = open_settings(&shell, cx);
    until(&shell, cx, "the reason is shown", |cx| {
        said_of(&page, "opencode", cx).iter().any(|line| {
            line.starts_with("Not ready: OpenCode offers `shell_of_tomorrow`")
                && !line.contains("providers.toml")
        })
    });
    assert!(said_of(&page, "claude", cx).contains(&"Ready".to_owned()));

    open_composer(&shell, "atlas", cx);
    let composer = composer_of(&shell, "atlas", cx);
    until(&shell, cx, "the composer knows the providers", |cx| {
        !composer_offers(&composer, cx).is_empty()
    });
    assert_eq!(composer_offers(&composer, cx), ["claude"]);
}

#[gpui_kit::test]
fn when_nothing_is_ready_the_composer_says_why_and_links_to_the_settings_page(
    cx: &mut TestAppContext,
) {
    let user = providers_user();
    user.write_providers("[claude]\nenabled = false\n[opencode]\nenabled = false\n");
    project(&user, "atlas");
    let (shell, cx) = window(&user, Arc::new(user.connector()), 1280., cx);
    open_composer(&shell, "atlas", cx);
    let composer = composer_of(&shell, "atlas", cx);
    until(&shell, cx, "the composer says why", |cx| {
        composer.read_with(cx, |c, _| !c.not_ready().is_empty())
    });
    let why = composer.read_with(cx, |c, _| c.not_ready().to_vec());
    assert!(why[0].starts_with("claude is not enabled"), "{why:?}");
    assert!(why[1].starts_with("opencode is not enabled"), "{why:?}");

    type_task("Fix the login", cx);
    cx.simulate_keystrokes("enter");
    settle(cx);
    assert!(!composer.read_with(cx, |c, _| c.is_sending()));
    assert!(
        user.call("agent.list", json!({})).unwrap()["agents"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    cx.update(|window, cx| window.click("open-settings", cx));
    until(&shell, cx, "the settings page opens", |cx| {
        shell.read_with(cx, |s, _| s.selected() == Some(&Selection::Settings))
    });
    settle(cx);
    assert_eq!(
        settings_shown(cx)[0],
        "providers",
        "the composer leads to the providers"
    );
}

#[gpui_kit::test]
fn the_settings_page_never_says_a_key_s_value_nor_the_variable_that_holds_it(
    cx: &mut TestAppContext,
) {
    let user = providers_user().with_env("OPENAI_API_KEY", "made-up-key-value");
    let (shell, cx) = window(&user, Arc::new(user.connector()), 1280., cx);
    let page = open_settings(&shell, cx);
    until(&shell, cx, "the providers are shown", |cx| {
        !said_of(&page, "opencode", cx).is_empty()
    });

    let opencode = said_of(&page, "opencode", cx);
    let everything = format!("{opencode:?}{:?}", said_of(&page, "claude", cx));
    assert!(!everything.contains("made-up-key-value"), "{everything}");
    assert!(!everything.contains("OPENAI_API_KEY"), "{everything}");
}

#[gpui_kit::test]
fn the_pickers_start_on_the_project_s_default_then_on_the_last_ones_used(cx: &mut TestAppContext) {
    let user = providers_user();
    project(&user, "atlas");
    project(&user, "borealis");
    let file = user.project_file("atlas");
    let text = std::fs::read_to_string(&file).unwrap();
    std::fs::write(
        &file,
        format!("provider = \"opencode\"\nmodel = \"open/medium\"\n{text}"),
    )
    .unwrap();
    let (shell, cx) = window(&user, Arc::new(user.connector()), 1280., cx);
    open_composer(&shell, "atlas", cx);
    let atlas = composer_of(&shell, "atlas", cx);
    until(&shell, cx, "atlas starts on its own default", |cx| {
        atlas.read_with(cx, |c, _| {
            let pick = c.pick();
            pick.provider.as_deref() == Some("opencode")
                && pick.model.as_deref() == Some("open/medium")
        })
    });

    type_task("A first task", cx);
    cx.simulate_keystrokes("enter");
    until(&shell, cx, "the session's page opens", |cx| {
        shell.read_with(cx, |s, cx| {
            s.main().read(cx).session_page().is_some_and(|p| {
                !p.read(cx)
                    .id()
                    .starts_with(flottille_window::shell::STARTING)
            })
        })
    });
    open_project(&shell, "borealis", cx);
    let borealis = composer_of(&shell, "borealis", cx);
    until(&shell, cx, "borealis starts on the last ones used", |cx| {
        borealis.read_with(cx, |c, _| {
            let pick = c.pick();
            pick.provider.as_deref() == Some("opencode")
                && pick.model.as_deref() == Some("open/medium")
        })
    });
}

/// The scenario of #1202: the provider, the model, the effort and the mode, each chosen in the
/// one picker and the one select, are what the session starts with.
#[gpui_kit::test]
fn choosing_provider_model_effort_and_mode_in_the_new_controls_starts_the_session_with_them(
    cx: &mut TestAppContext,
) {
    let user = providers_user();
    project(&user, "atlas");
    learn_models(&user, "atlas", "opencode", "open/small");
    let (shell, cx) = window(&user, Arc::new(user.connector()), 1280., cx);
    open_composer(&shell, "atlas", cx);
    let composer = composer_of(&shell, "atlas", cx);
    until(&shell, cx, "the composer starts on the first ready", |cx| {
        composer.read_with(cx, |c, _| c.pick().provider.as_deref() == Some("claude"))
    });

    // The picker: the provider, its model, its effort, in one menu; the label says them.
    open_picker(cx);
    cx.update(|window, cx| window.click("agent-picker-provider-opencode", cx));
    cx.update(|window, cx| window.click("agent-picker-model-opencode-open-small", cx));
    settle(cx);
    cx.update(|window, cx| window.click("agent-picker-effort-high", cx));
    settle(cx);
    assert_eq!(picker_said(cx), "OpenCode · small · High");
    close_picker(cx);
    // The select: the mode, with its line.
    cx.update(|window, cx| window.click("start-mode", cx));
    settle(cx);
    cx.update(|window, cx| window.click("start-mode-ask", cx));
    settle(cx);
    cx.update(|window, _| assert_eq!(window.find("start-mode").label(), Some("Ask")));

    type_task("Look around", cx);
    cx.simulate_keystrokes("enter");
    until(&shell, cx, "the session's page opens", |cx| {
        shell.read_with(cx, |s, cx| {
            s.main().read(cx).session_page().is_some_and(|p| {
                !p.read(cx)
                    .id()
                    .starts_with(flottille_window::shell::STARTING)
            })
        })
    });
    let page = session_page(&shell, cx);
    let lead = page.read_with(cx, |p, _| p.id().to_owned());
    let shown = user.call("agent.show", json!({"agent": lead})).unwrap()["agent"].clone();
    assert_eq!(shown["provider"], "opencode");
    assert_eq!(shown["chosen"]["model"], "open/small");
    assert_eq!(shown["chosen"]["effort"], "high");
    assert_eq!(shown["gate_mode"], "ask");
}

// Providers' follow-ups (#48).

/// The efforts the fake agents offer, in the order a label ends on one of them.
const EFFORTS: [&str; 5] = ["Low", "Medium", "High", "Very high", "Max"];

/// What the composer's one agent picker says closed: `Provider · Model · effort`.
fn picker_said(cx: &mut VisualTestContext) -> String {
    cx.update(|window, _| {
        window
            .try_find("agent-picker")
            .and_then(|found| found.label().map(str::to_owned))
            .unwrap_or_default()
    })
}

/// The model the picker names: its label less the provider and the effort.
fn model_shown(cx: &mut VisualTestContext) -> String {
    let said = picker_said(cx);
    let mut parts: Vec<&str> = said.split(" · ").skip(1).collect();
    if parts.len() > 1 && parts.last().is_some_and(|last| EFFORTS.contains(last)) {
        parts.pop();
    }
    parts.join(" · ")
}

/// The effort the picker names, none when its label has none.
fn effort_shown(cx: &mut VisualTestContext) -> String {
    let said = picker_said(cx);
    said.rsplit(" · ")
        .next()
        .filter(|last| EFFORTS.contains(last))
        .unwrap_or_default()
        .to_owned()
}

/// Whether the picker already names a model (it says the models are to be learnt before).
fn models_known(cx: &mut VisualTestContext) -> bool {
    let said = picker_said(cx);
    !said.is_empty() && !said.contains("learnt")
}

/// Opens the picker's menu.
fn open_picker(cx: &mut VisualTestContext) {
    cx.update(|window, cx| window.click("agent-picker", cx));
    settle(cx);
}

/// Closes the picker's menu when it is open (a model with efforts leaves it open).
fn close_picker(cx: &mut VisualTestContext) {
    if cx.update(|window, _| window.try_find("agent-picker-backdrop").is_some()) {
        cx.update(|window, cx| {
            window.click_at("agent-picker-backdrop", gpui_kit::point(px(4.), px(4.)), cx)
        });
        settle(cx);
    }
}

/// Whether the entry of the open menu is the one chosen.
fn chosen_in_menu(id: &str, cx: &mut VisualTestContext) -> Option<bool> {
    let id = id.to_owned();
    cx.update(|window, _| window.try_find(id).and_then(|found| found.selected()))
}

/// Starts a session on that provider and model and waits for its first turn: its sessions then
/// say the models they offer, and that model's efforts.
fn learn_models(user: &User, project: &str, provider: &str, model: &str) {
    let id = user
        .call(
            "agent.start",
            json!({"project": project, "provider": provider, "model": model, "message": "hello"}),
        )
        .unwrap()["agent"]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    eventually("its first turn ends", || {
        user.call("agent.show", json!({"agent": id})).unwrap()["agent"]["state"] == "idle"
    });
}

#[gpui_kit::test]
fn a_project_with_a_model_and_no_provider_shows_that_model_and_its_efforts_and_starts_on_it(
    cx: &mut TestAppContext,
) {
    let user = providers_user();
    project(&user, "atlas");
    learn_models(&user, "atlas", "claude", "fake-large");
    let file = user.project_file("atlas");
    let text = std::fs::read_to_string(&file).unwrap();
    std::fs::write(&file, format!("model = \"fake-large\"\n{text}")).unwrap();
    let (shell, cx) = window(&user, Arc::new(user.connector()), 1280., cx);
    open_composer(&shell, "atlas", cx);
    let composer = composer_of(&shell, "atlas", cx);
    until(
        &shell,
        cx,
        "the composer starts on the project's model",
        |cx| {
            composer.read_with(cx, |c, _| {
                let pick = c.pick();
                pick.provider.as_deref() == Some("claude")
                    && pick.model.as_deref() == Some("fake-large")
            })
        },
    );
    assert_eq!(model_shown(cx), "fake-large · the project's");
    open_picker(cx);
    cx.update(|window, _| {
        assert!(
            window
                .try_find("agent-picker-model-claude-fake-large")
                .is_some()
        );
    });
    cx.update(|window, cx| window.click("agent-picker-model-claude-fake-large", cx));
    // The efforts' section opens as the model's efforts come.
    settle(cx);
    cx.update(|window, cx| window.click("agent-picker-effort-high", cx));

    // Another provider is not the one the project's model goes to: its own default there.
    cx.update(|window, cx| window.click("agent-picker-provider-opencode", cx));
    settle(cx);
    let learnt = "agent-picker-model-opencode-recommended";
    cx.update(|window, cx| window.click(learnt, cx));
    settle(cx);
    assert_eq!(model_shown(cx), "models learnt at its first session");
    cx.update(|window, cx| window.click("agent-picker-provider-claude", cx));
    settle(cx);
    cx.update(|window, cx| window.click("agent-picker-model-claude-fake-large", cx));
    settle(cx);
    assert_eq!(model_shown(cx), "fake-large · the project's");
    close_picker(cx);

    type_task("A first task", cx);
    cx.simulate_keystrokes("enter");
    until(&shell, cx, "the session's page opens", |cx| {
        shell.read_with(cx, |s, cx| {
            s.main().read(cx).session_page().is_some_and(|p| {
                !p.read(cx)
                    .id()
                    .starts_with(flottille_window::shell::STARTING)
            })
        })
    });
    let page = session_page(&shell, cx);
    let lead = page.read_with(cx, |p, _| p.id().to_owned());
    let shown = user.call("agent.show", json!({"agent": lead})).unwrap()["agent"].clone();
    assert_eq!(shown["provider"], "claude");
    assert_eq!(shown["chosen"]["model"], "fake-large");
}

/// A project's model the agent's list dropped (#1076): the composer picks the model of its family
/// a session starts on, its row is the one picked and the project's, and nothing is refused.
#[gpui_kit::test]
fn a_project_model_the_list_dropped_is_picked_as_the_model_of_its_family(cx: &mut TestAppContext) {
    let user = providers_user();
    project(&user, "atlas");
    learn_models(&user, "atlas", "claude", "fake-large");
    let file = user.project_file("atlas");
    let text = std::fs::read_to_string(&file).unwrap();
    std::fs::write(&file, format!("model = \"large\"\n{text}")).unwrap();
    let (shell, cx) = window(&user, Arc::new(user.connector()), 1280., cx);
    open_composer(&shell, "atlas", cx);
    let composer = composer_of(&shell, "atlas", cx);
    until(
        &shell,
        cx,
        "the composer starts on the model of the family",
        |cx| {
            composer.read_with(cx, |c, _| c.pick().model.as_deref() == Some("fake-large"))
                && models_known(cx)
        },
    );
    assert_eq!(model_shown(cx), "fake-large · the project's");
    assert!(composer.read_with(cx, |c, _| c.model_refused()).is_none());
    open_picker(cx);
    assert_eq!(
        chosen_in_menu("agent-picker-model-claude-fake-large", cx),
        Some(true),
        "the row of the model it runs on is picked"
    );
    close_picker(cx);

    // A pick the list dropped is the model of its family too.
    composer.update(cx, |c, cx| c.pick_model(Some("small".into()), cx));
    assert_eq!(
        composer
            .read_with(cx, |c, _| c.pick().model.clone())
            .as_deref(),
        Some("fake-small")
    );
    composer.update(cx, |c, cx| c.pick_model(Some("large".into()), cx));
    let shown = start_from_composer(&shell, &user, cx);
    assert_eq!(shown["chosen"]["model"], "fake-large");
}

/// A window on atlas whose composer starts on what the new-session setting `chosen` gives,
/// Claude's models and efforts known.
fn composer_on_setting<'a>(
    user: &User,
    chosen: serde_json::Value,
    cx: &'a mut TestAppContext,
) -> (Entity<Shell>, Entity<Composer>, &'a mut VisualTestContext) {
    project(user, "atlas");
    learn_models(user, "atlas", "claude", "fake-small");
    let model = chosen["model"].as_str().map(str::to_owned);
    user.call("provider.set_new_session", chosen).unwrap();
    let (shell, cx) = window(user, Arc::new(user.connector()), 1280., cx);
    open_composer(&shell, "atlas", cx);
    let composer = composer_of(&shell, "atlas", cx);
    until(&shell, cx, "the composer starts on the setting", |cx| {
        composer.read_with(cx, |c, _| {
            c.pick().provider.as_deref() == Some("claude") && c.pick().model == model
        }) && models_known(cx)
    });
    settle(cx);
    (shell, composer, cx)
}

/// Waits for the element to be drawn, then clicks it and lets the window settle: a click on an
/// element not drawn yet is lost, or panics.
fn click_when_drawn(shell: &Entity<Shell>, cx: &mut VisualTestContext, id: &str) {
    until(shell, cx, &format!("{id} is drawn"), |cx| {
        cx.update(|window, _| window.try_find(id.to_owned()).is_some())
    });
    let id = id.to_owned();
    cx.update(|window, cx| window.click(id, cx));
    settle(cx);
}

/// Sends a task from the composer: what the session started on, as the daemon shows it once the
/// agent took it (its page opens before).
fn start_from_composer(
    shell: &Entity<Shell>,
    user: &User,
    cx: &mut VisualTestContext,
) -> serde_json::Value {
    type_task("A first task", cx);
    cx.simulate_keystrokes("enter");
    until(shell, cx, "the session's page opens", |cx| {
        shell.read_with(cx, |s, cx| {
            s.main().read(cx).session_page().is_some_and(|p| {
                !p.read(cx)
                    .id()
                    .starts_with(flottille_window::shell::STARTING)
            })
        })
    });
    let page = session_page(shell, cx);
    let lead = page.read_with(cx, |p, _| p.id().to_owned());
    let shown = || user.call("agent.show", json!({"agent": lead})).unwrap()["agent"].clone();
    until(shell, cx, "the agent took its model", |_| {
        shown()["taken"]["model"].is_string()
    });
    shown()
}

#[gpui_kit::test]
fn picking_the_recommended_model_in_the_composer_wins_over_the_setting(cx: &mut TestAppContext) {
    let user = providers_user();
    let setting = json!({"provider": "claude", "model": "fake-large", "effort": "low"});
    let (shell, composer, cx) = composer_on_setting(&user, setting, cx);
    assert_eq!(
        composer
            .read_with(cx, |c, _| c.pick().model.clone())
            .as_deref(),
        Some("fake-large")
    );
    // Claude's recommended model, picked: the session starts on it, not on the setting's.
    click_when_drawn(&shell, cx, "agent-picker");
    click_when_drawn(&shell, cx, "agent-picker-model-claude-fake-small");
    until(&shell, cx, "the composer shows the model", |cx| {
        model_shown(cx) == "fake-small"
    });
    close_picker(cx);
    let shown = start_from_composer(&shell, &user, cx);
    assert_eq!(shown["taken"]["model"], "fake-small");
}

#[gpui_kit::test]
fn picking_the_recommended_effort_in_the_composer_wins_over_the_setting(cx: &mut TestAppContext) {
    let user = providers_user();
    // The setting's effort is the one the model does not run with by itself.
    let (shell, _composer, cx) = composer_on_setting(
        &user,
        json!({"provider": "claude", "model": "fake-small", "effort": "high"}),
        cx,
    );
    // The middle of the two efforts the fake offers is what its model runs with by itself.
    let own = "low";
    assert_eq!(
        effort_shown(cx),
        "High",
        "the composer starts on the setting's effort"
    );
    click_when_drawn(&shell, cx, "agent-picker");
    click_when_drawn(&shell, cx, &format!("agent-picker-effort-{own}"));
    until(&shell, cx, "the composer shows the effort", |cx| {
        effort_shown(cx) == "Low"
    });
    close_picker(cx);
    let shown = start_from_composer(&shell, &user, cx);
    assert_eq!(shown["taken"]["model"], "fake-small");
    assert_eq!(shown["chosen"]["effort"], own);
}

#[gpui_kit::test]
fn a_project_model_its_provider_is_known_not_to_offer_is_said_instead_of_dropped(
    cx: &mut TestAppContext,
) {
    let user = providers_user();
    project(&user, "atlas");
    learn_models(&user, "atlas", "opencode", "open/small");
    let file = user.project_file("atlas");
    let text = std::fs::read_to_string(&file).unwrap();
    std::fs::write(
        &file,
        format!("provider = \"opencode\"\nmodel = \"open/huge\"\n{text}"),
    )
    .unwrap();
    let (shell, cx) = window(&user, Arc::new(user.connector()), 1280., cx);
    open_composer(&shell, "atlas", cx);
    let composer = composer_of(&shell, "atlas", cx);
    until(
        &shell,
        cx,
        "the composer says the model is not offered",
        |cx| composer.read_with(cx, |c, _| c.model_refused().is_some()),
    );
    assert_eq!(
        composer.read_with(cx, |c, _| c.model_refused()).unwrap(),
        "provider opencode offers no model open/huge, the project's: it offers open/small, \
         open/medium"
    );
    assert_eq!(
        composer
            .read_with(cx, |c, _| c.pick().model.clone())
            .as_deref(),
        Some("open/huge")
    );
    type_task("A first task", cx);
    cx.simulate_keystrokes("enter");
    settle(cx);
    assert!(!composer.read_with(cx, |c, _| c.is_sending()));

    // Another model picked, it starts.
    open_picker(cx);
    cx.update(|window, cx| window.click("agent-picker-model-opencode-open-medium", cx));
    close_picker(cx);
    assert!(composer.read_with(cx, |c, _| c.model_refused()).is_none());
    cx.update(|window, cx| window.click("composer-field", cx));
    cx.simulate_keystrokes("enter");
    until(&shell, cx, "the session's page opens", |cx| {
        shell.read_with(cx, |s, cx| {
            s.main().read(cx).session_page().is_some_and(|p| {
                !p.read(cx)
                    .id()
                    .starts_with(flottille_window::shell::STARTING)
            })
        })
    });
    let page = session_page(&shell, cx);
    let lead = page.read_with(cx, |p, _| p.id().to_owned());
    let shown = user.call("agent.show", json!({"agent": lead})).unwrap()["agent"].clone();
    assert_eq!(shown["provider"], "opencode");
    assert_eq!(shown["chosen"]["model"], "open/medium");
}

/// What the relay of [`holding_provider_lists`] saw of the `provider.list` requests.
#[derive(Default)]
struct Relayed {
    /// Asked by the window, over every connection.
    asked: AtomicUsize,
    /// Held answers the relay received from the daemon, as soon as they came.
    answered: AtomicUsize,
    /// Held answers let through to the window, after their delay.
    released: AtomicUsize,
    /// Asked and not yet let through to the window, and the most there were at once.
    pending: AtomicUsize,
    peak: AtomicUsize,
}

/// Connects to the user's daemon through a relay that holds back the answer to the `n`th
/// `provider.list` asked (from 0, over every connection) for `hold(n)`.
fn holding_provider_lists(
    user: &User,
    hold: impl Fn(usize) -> Option<Duration> + Send + Sync + 'static,
) -> (Connect, Arc<Relayed>) {
    use std::collections::HashMap;
    use std::io::{BufRead, BufReader, Write};
    use std::os::unix::net::UnixStream;
    use std::sync::Mutex;
    let connect = user.connector();
    let relayed = Arc::new(Relayed::default());
    let hold = Arc::new(hold);
    let seen = relayed.clone();
    let relay: Connect = Arc::new(move || {
        let daemon = connect()?;
        let (window_side, relay_side) = UnixStream::pair()?;
        let held: Arc<Mutex<HashMap<String, Option<Duration>>>> = Arc::default();
        let (mut to_daemon, from_window) = (daemon.try_clone()?, relay_side.try_clone()?);
        let (relayed, hold, marks) = (seen.clone(), hold.clone(), held.clone());
        std::thread::spawn(move || {
            for line in BufReader::new(from_window).lines() {
                let Ok(line) = line else { return };
                let request: serde_json::Value = serde_json::from_str(&line).unwrap_or_default();
                if request["method"] == "provider.list" {
                    let n = relayed.asked.fetch_add(1, Ordering::SeqCst);
                    let now = relayed.pending.fetch_add(1, Ordering::SeqCst) + 1;
                    relayed.peak.fetch_max(now, Ordering::SeqCst);
                    marks
                        .lock()
                        .unwrap()
                        .insert(request["id"].to_string(), hold(n));
                }
                if writeln!(to_daemon, "{line}").is_err() {
                    return;
                }
            }
        });
        let (mut to_window, relayed) = (relay_side, seen.clone());
        std::thread::spawn(move || {
            for line in BufReader::new(daemon).lines() {
                let Ok(line) = line else { return };
                let answer: serde_json::Value = serde_json::from_str(&line).unwrap_or_default();
                let listed = held.lock().unwrap().remove(&answer["id"].to_string());
                let delay = listed.flatten();
                if let Some(delay) = delay {
                    relayed.answered.fetch_add(1, Ordering::SeqCst);
                    std::thread::sleep(delay);
                }
                if writeln!(to_window, "{line}").is_err() {
                    return;
                }
                if delay.is_some() {
                    relayed.released.fetch_add(1, Ordering::SeqCst);
                }
                if listed.is_some() {
                    relayed.pending.fetch_sub(1, Ordering::SeqCst);
                }
            }
        });
        Ok(window_side)
    });
    (relay, relayed)
}

#[gpui_kit::test]
fn a_slow_provider_list_answer_that_arrives_after_a_newer_one_changes_nothing(
    cx: &mut TestAppContext,
) {
    let user = providers_user();
    project(&user, "atlas");
    // The link's first read is held: what it answers is the file as it was then.
    let (connect, relayed) =
        holding_provider_lists(&user, |n| (n == 0).then_some(Duration::from_secs(3)));
    let (shell, cx) = window(&user, connect, 1280., cx);
    until(&shell, cx, "the link asked for the providers", |_| {
        relayed.asked.load(Ordering::SeqCst) >= 1
    });
    // The daemon's answer is in the relay's hands, held, before the file is rewritten: it is the
    // older state, not just a slow answer.
    until(&shell, cx, "the daemon answered the held read", |_| {
        relayed.answered.load(Ordering::SeqCst) >= 1
    });
    assert_eq!(relayed.released.load(Ordering::SeqCst), 0);
    user.write_providers("[opencode]\nenabled = false\n");
    let page = open_settings(&shell, cx);
    until(&shell, cx, "the newer read shows opencode disabled", |cx| {
        said_of(&page, "opencode", cx)
            .iter()
            .any(|line| line == "Off: sessions that run keep running")
    });

    until(&shell, cx, "the held answer arrived", |_| {
        relayed.released.load(Ordering::SeqCst) == 1
    });
    for _ in 0..10 {
        until(&shell, cx, "a frame", |_| true);
    }
    assert!(
        said_of(&page, "opencode", cx)
            .iter()
            .any(|line| line == "Off: sessions that run keep running"),
        "{:?}",
        said_of(&page, "opencode", cx)
    );
}

#[gpui_kit::test]
fn many_events_while_a_provider_read_is_held_give_one_read_at_a_time_and_a_last_one_after_them(
    cx: &mut TestAppContext,
) {
    let user = providers_user();
    project(&user, "atlas");
    // Every answer is held: a read lasts, and the sessions open meanwhile.
    let (connect, relayed) = holding_provider_lists(&user, |_| Some(Duration::from_secs(4)));
    let (shell, cx) = window(&user, connect, 1280., cx);
    until(&shell, cx, "the link asked for the providers", |_| {
        relayed.asked.load(Ordering::SeqCst) >= 1
    });
    let sessions: Vec<String> = (0..6)
        .map(|n| start(&user, "atlas", None, &format!("hello {n}")))
        .collect();
    until(&shell, cx, "every session is shown", |cx| {
        shell.read_with(cx, |s, _| sessions.iter().all(|id| s.session(id).is_some()))
    });
    // A read is still held when one more session opens: it is the one to be read after.
    let asked = relayed.asked.load(Ordering::SeqCst);
    let released = relayed.released.load(Ordering::SeqCst);
    start(&user, "atlas", None, "the last one");
    assert_eq!(
        (
            relayed.asked.load(Ordering::SeqCst),
            relayed.released.load(Ordering::SeqCst)
        ),
        (asked, released),
        "the read held at the start of the last session ended before it: too slow to prove"
    );
    until(&shell, cx, "a read follows the last session", |_| {
        relayed.asked.load(Ordering::SeqCst) > asked
    });
    until(&shell, cx, "every read is answered", |_| {
        relayed.pending.load(Ordering::SeqCst) == 0
            && relayed.released.load(Ordering::SeqCst) == relayed.asked.load(Ordering::SeqCst)
    });
    assert_eq!(
        relayed.peak.load(Ordering::SeqCst),
        1,
        "two provider.list were pending at once"
    );
}

#[gpui_kit::test]
fn the_providers_read_after_a_session_opened_does_not_hold_the_link_s_events(
    cx: &mut TestAppContext,
) {
    let user = providers_user();
    project(&user, "atlas");
    let (connect, relayed) = holding_provider_lists(&user, |_| Some(Duration::from_secs(15)));
    let (shell, cx) = window(&user, connect, 1280., cx);
    until(&shell, cx, "the project is shown", |cx| {
        shell.read_with(cx, |s, _| s.project("atlas").is_some())
    });
    until(&shell, cx, "the link asked for the providers", |_| {
        relayed.asked.load(Ordering::SeqCst) >= 1
    });
    // The first read is held for longer than the test: the sessions below mark that another is
    // due, which waits for it (one read at a time) and must not hold the events.
    let first = start(&user, "atlas", None, "hello");

    let begun = Instant::now();
    let second = start(&user, "atlas", None, "hello again");
    until(&shell, cx, "both sessions are shown", |cx| {
        shell.read_with(cx, |s, _| {
            s.session(&first).is_some() && s.session(&second).is_some()
        })
    });
    assert!(
        begun.elapsed() < Duration::from_secs(8),
        "{:?}",
        begun.elapsed()
    );
}

/// Whether the settings page's switch of that provider shows it on.
fn switch_on(page: &Entity<SettingsPage>, name: &str, cx: &mut VisualTestContext) -> bool {
    page.read_with(cx, |page, _| page.switch_on(name))
}

#[gpui_kit::test]
fn a_switch_the_daemon_refuses_goes_back_and_shows_the_daemon_s_sentence(cx: &mut TestAppContext) {
    let user = providers_user();
    let (shell, cx) = window(&user, Arc::new(user.connector()), 1280., cx);
    let page = open_settings(&shell, cx);
    choose_settings_tab("agents", cx);
    until(&shell, cx, "opencode is shown on", |cx| {
        switch_on(&page, "opencode", cx)
    });
    // The file can be read, not written: the daemon refuses the switch.
    let config = user.path("config/flottille");
    let mode = |mode| std::os::unix::fs::PermissionsExt::from_mode(mode);
    std::fs::set_permissions(&config, mode(0o500)).unwrap();
    settle(cx);

    cx.update(|window, cx| window.click("provider-switch-opencode", cx));
    until(&shell, cx, "the daemon's sentence is shown", |cx| {
        said_of(&page, "opencode", cx)
            .iter()
            .any(|line| line.starts_with("providers.toml: Permission denied"))
    });
    std::fs::set_permissions(&config, mode(0o700)).unwrap();
    assert!(switch_on(&page, "opencode", cx), "the switch went back");
    assert!(!page.read_with(cx, |page, _| page.is_pending("opencode")));
}

#[gpui_kit::test]
fn a_switch_to_what_the_file_already_says_ends_without_an_event_and_without_a_pending_state(
    cx: &mut TestAppContext,
) {
    let user = providers_user();
    let (shell, cx) = window(&user, Arc::new(user.connector()), 1280., cx);
    let page = open_settings(&shell, cx);
    choose_settings_tab("agents", cx);
    until(&shell, cx, "opencode is shown on", |cx| {
        switch_on(&page, "opencode", cx)
    });
    settle(cx);
    // Disabled by hand: the page does not know yet.
    user.write_providers("[opencode]\nenabled = false\n");

    cx.update(|window, cx| window.click("provider-switch-opencode", cx));
    until(&shell, cx, "the page shows it off, nothing pending", |cx| {
        !switch_on(&page, "opencode", cx)
            && !page.read_with(cx, |page, _| page.is_pending("opencode"))
            && said_of(&page, "opencode", cx)
                .iter()
                .any(|line| line == "Off: sessions that run keep running")
    });
    // A change after it, to read every event up to it.
    user.call("provider.disable", json!({"name": "claude"}))
        .unwrap();
    let watch = user.watch(&["--after", "0"]);
    let events = watch.until(|e| e["name"] == "provider.changed" && e["data"]["name"] == "claude");
    assert!(
        events
            .iter()
            .all(|e| !(e["name"] == "provider.changed" && e["data"]["name"] == "opencode")),
        "{events:?}"
    );
}

#[gpui_kit::test]
fn an_open_dropdown_is_above_the_elements_under_it_and_inside_the_window(cx: &mut TestAppContext) {
    let user = providers_user();
    // Three efforts: a list tall enough to reach the cards under it.
    user.provider_script(
        "claude",
        json!({"models": ["fake-small", "fake-large"], "efforts": ["low", "medium", "high"]}),
    );
    project(&user, "atlas");
    workspace(&user, "atlas", "login");
    learn_models(&user, "atlas", "claude", "fake-small");
    let (shell, cx) = window(&user, Arc::new(user.connector()), 1280., cx);
    cx.simulate_resize(size(px(1280.), px(760.)));
    open_composer(&shell, "atlas", cx);
    let composer = composer_of(&shell, "atlas", cx);
    until(&shell, cx, "the efforts are known", |cx| {
        !effort_shown(cx).is_empty()
    });
    settle(cx);

    for (picker, menu) in [
        ("place-picker", "place-picker-menu"),
        ("agent-picker", "agent-picker-menu"),
    ] {
        cx.update(|window, cx| window.click(picker, cx));
        settle(cx);
        cx.update(|window, _| {
            let list = window.find(menu).bounds();
            let viewport = window.viewport_size();
            assert!(
                list.left() >= px(0.)
                    && list.top() >= px(0.)
                    && list.right() <= viewport.width
                    && list.bottom() <= viewport.height,
                "{menu} {list:?} inside {viewport:?}"
            );
        });
        // A click outside closes it.
        cx.update(|window, cx| {
            window.click_at(
                format!("{picker}-backdrop"),
                gpui_kit::point(px(4.), px(4.)),
                cx,
            )
        });
        settle(cx);
        cx.update(|window, _| assert!(window.try_find(menu).is_none(), "{menu} stays open"));
    }

    // The effort's list opens over the dialog's other fields: what is under the pointer is the
    // entry, not the field.
    cx.update(|window, cx| window.click("agent-picker", cx));
    settle(cx);
    let covers = cx.update(|window, _| {
        let list = window.find("agent-picker-menu").bounds();
        [
            "new-session-project-atlas",
            "place-picker",
            "start-mode",
            "send",
        ]
        .iter()
        .any(|field| {
            window
                .try_find(*field)
                .is_some_and(|found| found.bounds().intersects(&list))
        })
    });
    assert!(covers, "the list is drawn over a field");
    cx.update(|window, cx| window.click("agent-picker-effort-high", cx));
    assert_eq!(
        composer
            .read_with(cx, |c, _| c.pick().effort.clone())
            .as_deref(),
        Some("high")
    );
    let form = shell
        .read_with(cx, |s, _| s.new_workspace_of("atlas").cloned())
        .unwrap();
    assert!(
        !form.read_with(cx, |f, _| f.is_open()),
        "no field took the click"
    );
}

/// No "default model" nor "default effort" in what the picker says, in its label or in the
/// entries of its open menu.
fn no_default_wording(cx: &mut VisualTestContext) {
    assert!(!picker_said(cx).to_lowercase().contains("default"));
    open_picker(cx);
    for id in [
        "agent-picker-model-claude-default",
        "agent-picker-effort-default",
    ] {
        assert!(!has_element(id, cx), "{id}");
    }
    close_picker(cx);
}

/// Whether an element of that id is drawn.
fn has_element(id: &str, cx: &mut VisualTestContext) -> bool {
    let id = id.to_owned();
    cx.update(|window, _| window.try_find(id).is_some())
}

#[gpui_kit::test]
fn a_provider_s_default_alias_shows_as_the_model_it_stands_for_selected_with_a_recommended_note(
    cx: &mut TestAppContext,
) {
    let user = User::with_fake_claude();
    std::fs::write(user.path("os-release"), "NAME=Test\nID=test\n").unwrap();
    project(&user, "atlas");
    // A session opened before the window: its models are what the picker offers.
    start(&user, "atlas", None, "hello");
    let (shell, cx) = window(&user, Arc::new(user.connector()), 1280., cx);
    open_composer(&shell, "atlas", cx);
    let composer = composer_of(&shell, "atlas", cx);
    until(&shell, cx, "claude's models are known", models_known);

    assert_eq!(model_shown(cx), "Fable");
    open_picker(cx);
    cx.update(|window, _| {
        assert_eq!(
            window.find("agent-picker-model-claude-fable").label(),
            Some("Fable")
        );
        assert_eq!(
            window.find("agent-picker-model-claude-haiku").label(),
            Some("Haiku")
        );
    });
    assert_eq!(
        chosen_in_menu("agent-picker-model-claude-fable", cx),
        Some(true),
        "the default model's row is the selected one"
    );
    close_picker(cx);
    no_default_wording(cx);

    // Another model, then the default's row again: that is picking none.
    open_picker(cx);
    cx.update(|window, cx| window.click("agent-picker-model-claude-haiku", cx));
    settle(cx);
    assert_eq!(model_shown(cx), "Haiku");
    cx.update(|window, cx| window.click("agent-picker-model-claude-fable", cx));
    settle(cx);
    assert_eq!(model_shown(cx), "Fable");
    assert_eq!(composer.read_with(cx, |c, _| c.pick().model.clone()), None);
    close_picker(cx);

    type_task("A first task", cx);
    cx.simulate_keystrokes("enter");
    until(&shell, cx, "the session's page opens", |cx| {
        shell.read_with(cx, |s, cx| {
            s.main().read(cx).session_page().is_some_and(|p| {
                !p.read(cx)
                    .id()
                    .starts_with(flottille_window::shell::STARTING)
            })
        })
    });
    let page = session_page(&shell, cx);
    let lead = page.read_with(cx, |p, _| p.id().to_owned());
    until(&shell, cx, "the session runs on the model shown", |_| {
        user.call("agent.show", json!({"agent": lead})).unwrap()["agent"]["taken"]["model"]
            == "fable"
    });
}

#[gpui_kit::test]
fn a_session_started_with_nothing_picked_names_the_model_shown(cx: &mut TestAppContext) {
    let user = User::with_fake_claude();
    std::fs::write(user.path("os-release"), "NAME=Test\nID=test\n").unwrap();
    project(&user, "atlas");
    start(&user, "atlas", None, "hello");
    let before = user.claude_received().len();
    let (shell, cx) = window(&user, Arc::new(user.connector()), 1280., cx);
    open_composer(&shell, "atlas", cx);
    let composer = composer_of(&shell, "atlas", cx);
    until(&shell, cx, "claude's models are known", models_known);
    assert_eq!(composer.read_with(cx, |c, _| c.pick().model.clone()), None);
    assert_eq!(model_shown(cx), "Fable");

    type_task("A first task", cx);
    cx.simulate_keystrokes("enter");
    until(&shell, cx, "the session's page opens", |cx| {
        shell.read_with(cx, |s, cx| {
            s.main().read(cx).session_page().is_some_and(|p| {
                !p.read(cx)
                    .id()
                    .starts_with(flottille_window::shell::STARTING)
            })
        })
    });
    let page = session_page(&shell, cx);
    let lead = page.read_with(cx, |p, _| p.id().to_owned());
    until(&shell, cx, "the session runs on the model shown", |_| {
        user.call("agent.show", json!({"agent": lead})).unwrap()["agent"]["taken"]["model"]
            == "fable"
    });
    // Named to `claude`, not left to its `default`.
    let named: Vec<serde_json::Value> = user.claude_received()[before..]
        .iter()
        .filter_map(|e| e.get("received").cloned())
        .filter(|m| m["type"] == "control_request" && m["request"]["subtype"] == "set_model")
        .map(|m| m["request"].clone())
        .collect();
    assert_eq!(named, [json!({"subtype": "set_model", "model": "fable"})]);
}

#[gpui_kit::test]
fn the_project_s_model_still_wins_and_is_marked(cx: &mut TestAppContext) {
    let user = User::with_fake_claude();
    std::fs::write(user.path("os-release"), "NAME=Test\nID=test\n").unwrap();
    project(&user, "atlas");
    start(&user, "atlas", None, "hello");
    let file = user.project_file("atlas");
    let text = std::fs::read_to_string(&file).unwrap();
    std::fs::write(&file, format!("model = \"haiku\"\n{text}")).unwrap();
    let before = user.claude_received().len();
    let (shell, cx) = window(&user, Arc::new(user.connector()), 1280., cx);
    open_composer(&shell, "atlas", cx);
    let composer = composer_of(&shell, "atlas", cx);
    until(
        &shell,
        cx,
        "the composer starts on the project's model",
        |cx| composer.read_with(cx, |c, _| c.pick().model.as_deref() == Some("haiku")),
    );

    assert_eq!(model_shown(cx), "Haiku · the project's");
    // Haiku has no effort: the label says none.
    assert_eq!(effort_shown(cx), "");
    open_picker(cx);
    assert_eq!(
        chosen_in_menu("agent-picker-model-claude-haiku", cx),
        Some(true)
    );
    assert_eq!(
        chosen_in_menu("agent-picker-model-claude-fable", cx),
        Some(false)
    );
    close_picker(cx);

    type_task("A first task", cx);
    cx.simulate_keystrokes("enter");
    until(&shell, cx, "the session's page opens", |cx| {
        shell.read_with(cx, |s, cx| {
            s.main().read(cx).session_page().is_some_and(|p| {
                !p.read(cx)
                    .id()
                    .starts_with(flottille_window::shell::STARTING)
            })
        })
    });
    let page = session_page(&shell, cx);
    let lead = page.read_with(cx, |p, _| p.id().to_owned());
    until(
        &shell,
        cx,
        "the session runs on the project's model",
        |_| {
            user.call("agent.show", json!({"agent": lead})).unwrap()["agent"]["taken"]["model"]
                == "haiku"
        },
    );
    let named: Vec<serde_json::Value> = user.claude_received()[before..]
        .iter()
        .filter_map(|e| e.get("received").cloned())
        .filter(|m| m["type"] == "control_request" && m["request"]["subtype"] == "set_model")
        .map(|m| m["request"].clone())
        .collect();
    assert_eq!(named, [json!({"subtype": "set_model", "model": "haiku"})]);
}

#[gpui_kit::test]
fn no_picker_ever_says_chosen_by(cx: &mut TestAppContext) {
    let never = |said: &[String]| {
        for said in said {
            assert!(!said.to_lowercase().contains("chosen by"), "{said:?}");
        }
    };
    let all = |cx: &mut VisualTestContext| vec![picker_said(cx)];
    // Before any session said the models.
    let user = providers_user();
    project(&user, "atlas");
    let (shell, cx) = window(&user, Arc::new(user.connector()), 1280., cx);
    open_composer(&shell, "atlas", cx);
    let composer = composer_of(&shell, "atlas", cx);
    until(&shell, cx, "the composer starts on claude", |cx| {
        composer.read_with(cx, |c, _| c.pick().provider.as_deref() == Some("claude"))
    });
    never(&all(cx));
    // Once they are known, a `default` that says nothing of what it stands for included.
    learn_models(&user, "atlas", "claude", "fake-small");
    until(&shell, cx, "the models are known", models_known);
    never(&all(cx));
    // A model picked whose efforts no session said yet.
    open_picker(cx);
    cx.update(|window, cx| window.click("agent-picker-model-claude-fake-large", cx));
    settle(cx);
    never(&all(cx));
}

#[gpui_kit::test]
fn picking_the_default_model_s_row_while_the_project_has_its_own_model_names_the_default_model(
    cx: &mut TestAppContext,
) {
    let user = User::with_fake_claude();
    std::fs::write(user.path("os-release"), "NAME=Test\nID=test\n").unwrap();
    project(&user, "atlas");
    start(&user, "atlas", None, "hello");
    let file = user.project_file("atlas");
    let text = std::fs::read_to_string(&file).unwrap();
    std::fs::write(&file, format!("model = \"haiku\"\n{text}")).unwrap();
    let (shell, cx) = window(&user, Arc::new(user.connector()), 1280., cx);
    open_composer(&shell, "atlas", cx);
    let composer = composer_of(&shell, "atlas", cx);
    until(
        &shell,
        cx,
        "the composer starts on the project's model",
        |cx| composer.read_with(cx, |c, _| c.pick().model.as_deref() == Some("haiku")),
    );
    assert_eq!(model_shown(cx), "Haiku · the project's");

    // The default's row names its model: left unnamed, the project's would be taken instead.
    open_picker(cx);
    cx.update(|window, cx| window.click("agent-picker-model-claude-fable", cx));
    settle(cx);
    assert_eq!(model_shown(cx), "Fable");
    assert_eq!(
        composer
            .read_with(cx, |c, _| c.pick().model.clone())
            .as_deref(),
        Some("fable")
    );
    close_picker(cx);

    type_task("A first task", cx);
    cx.simulate_keystrokes("enter");
    until(&shell, cx, "the session's page opens", |cx| {
        shell.read_with(cx, |s, cx| {
            s.main().read(cx).session_page().is_some_and(|p| {
                !p.read(cx)
                    .id()
                    .starts_with(flottille_window::shell::STARTING)
            })
        })
    });
    let page = session_page(&shell, cx);
    let lead = page.read_with(cx, |p, _| p.id().to_owned());
    let shown = user.call("agent.show", json!({"agent": lead})).unwrap()["agent"].clone();
    assert_eq!(shown["chosen"]["model"], "fable");
}

#[gpui_kit::test]
fn the_effort_shown_is_the_one_the_model_runs_with(cx: &mut TestAppContext) {
    let user = User::with_fake_claude();
    std::fs::write(user.path("os-release"), "NAME=Test\nID=test\n").unwrap();
    project(&user, "atlas");
    start(&user, "atlas", None, "hello");
    let (shell, cx) = window(&user, Arc::new(user.connector()), 1280., cx);
    open_composer(&shell, "atlas", cx);
    until(&shell, cx, "the efforts are known", |cx| {
        !effort_shown(cx).is_empty()
    });

    // Claude does not say which effort a model runs with: the middle of those it offers, the one
    // Flottille applies.
    assert_eq!(effort_shown(cx), "High");
    open_picker(cx);
    for level in ["low", "medium", "high", "xhigh", "max"] {
        assert_eq!(
            chosen_in_menu(&format!("agent-picker-effort-{level}"), cx),
            Some(level == "high"),
            "{level}"
        );
    }
    close_picker(cx);
    no_default_wording(cx);
}

#[gpui_kit::test]
fn the_effort_a_model_runs_with_is_shown_selected_with_a_recommended_note(cx: &mut TestAppContext) {
    let user = providers_user();
    project(&user, "atlas");
    learn_models(&user, "atlas", "claude", "fake-small");
    let (shell, cx) = window(&user, Arc::new(user.connector()), 1280., cx);
    open_composer(&shell, "atlas", cx);
    let composer = composer_of(&shell, "atlas", cx);
    until(&shell, cx, "the efforts are known", |cx| {
        !effort_shown(cx).is_empty()
    });
    settle(cx);

    assert_eq!(effort_shown(cx), "Low");
    open_picker(cx);
    assert_eq!(chosen_in_menu("agent-picker-effort-low", cx), Some(true));
    assert_eq!(chosen_in_menu("agent-picker-effort-high", cx), Some(false));
    close_picker(cx);
    no_default_wording(cx);

    open_picker(cx);
    cx.update(|window, cx| window.click("agent-picker-effort-high", cx));
    settle(cx);
    assert_eq!(effort_shown(cx), "High");
    cx.update(|window, cx| window.click("agent-picker-effort-low", cx));
    settle(cx);
    assert_eq!(composer.read_with(cx, |c, _| c.pick().effort.clone()), None);
    assert_eq!(effort_shown(cx), "Low");
}

#[gpui_kit::test]
fn before_a_session_said_its_models_the_picker_says_they_are_learnt_at_the_first(
    cx: &mut TestAppContext,
) {
    let user = providers_user();
    project(&user, "atlas");
    let (shell, cx) = window(&user, Arc::new(user.connector()), 1280., cx);
    open_composer(&shell, "atlas", cx);
    let composer = composer_of(&shell, "atlas", cx);
    until(&shell, cx, "the composer starts on claude", |cx| {
        composer.read_with(cx, |c, _| c.pick().provider.as_deref() == Some("claude"))
    });

    assert_eq!(model_shown(cx), "models learnt at its first session");
    no_default_wording(cx);
}

/// A secret the daemon knows through its environment (#63).
const SECRET: &str = "s3cr3t-token-value";

#[gpui_kit::test]
fn a_token_streamed_over_three_pieces_never_shows_in_clear_in_the_window_s_conversation(
    cx: &mut TestAppContext,
) {
    let user = User::with_fake_agent().with_env("API_TOKEN", SECRET);
    user.fake_script(json!({"turns": [{"when": "tell", "do": [
        {"say": "the token is s3cr3t-"}, {"say": "token-"}, {"say": "value, keep it quiet"}
    ]}]}));
    std::fs::write(user.path("os-release"), "NAME=Test\nID=test\n").unwrap();
    project(&user, "app");
    let lead = start(&user, "app", None, "hello");
    let (shell, cx) = open_session(&user, &lead, 1280., cx);
    let page = session_page(&shell, cx);
    settle(cx);

    // Streamed live to the open page.
    send(&user, &lead, "tell");
    let texts = |cx: &mut VisualTestContext| -> Vec<String> {
        blocks(&page, cx)
            .into_iter()
            .filter_map(|block| match block {
                Block::Text { text } => Some(text),
                _ => None,
            })
            .collect()
    };
    until(&shell, cx, "the reply is shown whole", |cx| {
        texts(cx).iter().any(|t| t.ends_with("keep it quiet"))
    });
    settle(cx);

    let shown = texts(cx);
    assert!(
        shown.iter().all(|t| !t.contains(SECRET)),
        "{}",
        shown.join("|").replace(SECRET, "<clear>")
    );
    assert!(
        shown.contains(&"the token is [masked], keep it quiet".to_owned()),
        "{shown:?}"
    );
}

// The conversation as it reads (#68): Markdown replies, no "you" or "lead" on screen, folded
// reports, and no empty thought.

/// Gives the open page these events of the shown agent, as its link would have read them.
fn read_events(
    page: &Entity<SessionPage>,
    events: Vec<flottille_core::protocol::Event>,
    cx: &mut VisualTestContext,
) {
    page.update(cx, |p, cx| {
        let token = p.token().unwrap();
        p.apply(
            token,
            flottille_window::session_link::SessionUpdate::History {
                events,
                earlier: false,
            },
            cx,
        )
    });
}

/// Gives the open page one event of the shown agent, live.
fn live(
    page: &Entity<SessionPage>,
    event: flottille_core::protocol::Event,
    cx: &mut VisualTestContext,
) {
    page.update(cx, |p, cx| {
        let token = p.token().unwrap();
        p.apply(
            token,
            flottille_window::session_link::SessionUpdate::Live(event),
            cx,
        );
        // At the next tick, which nothing turns here.
        p.take_pieces(cx);
    });
}

/// The text the row `at` shows, its Markdown drawn.
fn rendered(page: &Entity<SessionPage>, at: usize, cx: &mut VisualTestContext) -> String {
    page.read_with(cx, |p, cx| {
        p.conversation().read(cx).rows()[at]
            .read(cx)
            .rendered(cx)
            .unwrap_or_default()
    })
}

/// The lines drawn over the rows of the conversation shown.
fn labels(page: &Entity<SessionPage>, cx: &mut VisualTestContext) -> Vec<String> {
    page.read_with(cx, |p, cx| {
        p.conversation()
            .read(cx)
            .rows()
            .iter()
            .filter_map(|row| row.read(cx).label())
            .collect()
    })
}

/// Draws a frame and runs what it started, the Markdown parsed in the background included.
fn frame(cx: &mut VisualTestContext) {
    cx.run_until_parked();
    cx.update(|window, cx| window.simulate_next_frame(cx));
    cx.run_until_parked();
}

/// How many frames the window still asks for: none at rest.
fn pending_frames(cx: &mut VisualTestContext) -> usize {
    cx.update(|window, cx| window.simulate_next_frame(cx))
}

const MARKDOWN: &str = "Here is **the plan**:\n\n- read the form\n- write the tests\n\n```rust\nfn main() {}\n```\n\nSee `cargo test` and [the docs](https://example.com/docs).";

#[gpui_kit::test]
fn a_reply_with_bold_a_list_and_a_code_block_renders_them_not_their_marks(cx: &mut TestAppContext) {
    let user = team_user();
    let (lead, _mcp, _) = lead_in_w(&user);
    let (shell, cx) = open_session(&user, &lead, 1280., cx);
    let page = session_page(&shell, cx);
    settle(cx);

    read_events(
        &page,
        vec![
            made_up(
                1,
                "agent.prompted",
                json!({"text": "[flottille:user]\nplan it"}),
            ),
            made_up(2, "agent.message", json!({"text": MARKDOWN})),
        ],
        cx,
    );
    frame(cx);

    let shown = rendered(&page, 1, cx);
    for said in [
        "the plan",
        "read the form",
        "write the tests",
        "fn main() {}",
        "cargo test",
        "the docs",
    ] {
        assert!(shown.contains(said), "{said} in {shown:?}");
    }
    for mark in ["**", "```", "- read", "`cargo", "](https"] {
        assert!(!shown.contains(mark), "{mark} in {shown:?}");
    }

    // A reply still streamed renders as it grows.
    for (seq, piece) in [(3, "\n\nThen **ship"), (4, " it**.")] {
        live(
            &page,
            made_up(seq, "agent.message", json!({"text": piece})),
            cx,
        );
        frame(cx);
    }
    let shown = rendered(&page, 1, cx);
    assert!(shown.trim_end().ends_with("Then ship it."), "{shown:?}");
    assert!(!shown.contains("**"), "{shown:?}");
}

#[gpui_kit::test]
fn a_message_s_text_is_one_text_cursor_region_from_its_first_line_to_its_last(
    cx: &mut TestAppContext,
) {
    let user = team_user();
    let (lead, _mcp, _) = lead_in_w(&user);
    let (shell, cx) = open_session(&user, &lead, 1280., cx);
    let page = session_page(&shell, cx);
    settle(cx);
    read_events(
        &page,
        vec![
            made_up(
                1,
                "agent.prompted",
                json!({"text": "[flottille:user]\nplan it\n\nthen do it"}),
            ),
            made_up(2, "agent.message", json!({"text": MARKDOWN})),
        ],
        cx,
    );
    frame(cx);
    settle(cx);

    // The user's own message and the reply: each is one region, so that the pointer crossing the
    // gap between two paragraphs, or the space beside a list, stays the I-beam.
    for (at, region, within) in [
        (0, "row-0-message-region", "row-0-message-text"),
        (1, "row-1-text-region", "row-1-text"),
    ] {
        let (region, within) =
            cx.update(|window, _| (window.find(region).bounds(), window.find(within).bounds()));
        assert!(
            region.left() >= within.left()
                && region.top() >= within.top()
                && region.right() <= within.right()
                && region.bottom() <= within.bottom(),
            "row {at}: the region {region:?} is inside its text {within:?}"
        );
        assert!(
            region.size.height >= within.size.height - px(60.),
            "row {at}: and spans the text, not a part of it: {region:?} in {within:?}"
        );
    }
    // The line with the time and Copy is not text: it is outside the reply's region.
    let (region, meta) = cx.update(|window, cx| {
        window.hover("row-1-said", cx);
        (
            window.find("row-1-text-region").bounds(),
            window.find("row-1-meta").bounds(),
        )
    });
    assert!(region.bottom() <= meta.top(), "{region:?} above {meta:?}");
}

const TABLE: &str = "A table:\n\n| Tool | Result |\n| --- | --- |\n| `cargo test` | passes |\n| clippy | clean |\n\nAfter it.";

/// Opens a session whose reply holds a table, in a window of the palette `colors` describes (the
/// default dark one when `None`), and gives the solid backgrounds drawn, with the palette.
fn drawn_table(
    colors: Option<&str>,
    cx: &mut TestAppContext,
) -> (gpui_design_system::Palette, Vec<gpui_kit::Hsla>) {
    let user = team_user();
    if let Some(colors) = colors {
        std::fs::write(user.path("os-release"), "NAME=Test\nID=omarchy\n").unwrap();
        let file = user.path("state/omarchy/current/theme/colors.toml");
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, colors).unwrap();
    }
    let (lead, _mcp, _) = lead_in_w(&user);
    let (shell, cx) = open_session(&user, &lead, 1280., cx);
    let page = session_page(&shell, cx);
    settle(cx);
    read_events(
        &page,
        vec![
            made_up(
                1,
                "agent.prompted",
                json!({"text": "[flottille:user]\nlist them"}),
            ),
            made_up(2, "agent.message", json!({"text": TABLE})),
        ],
        cx,
    );
    frame(cx);
    settle(cx);
    let palette = cx.update(|_, cx| gpui_design_system::palette(cx));
    // The page alone: a project's picture, in the list, has colours of its own.
    let quads = cx.update(|window, _| {
        let list = window.find("sidebar").bounds().scale(window.scale_factor());
        window
            .painted_quads()
            .iter()
            .filter(|q| q.bounds.center().x > list.right())
            .filter_map(|q| q.background.as_solid())
            .collect()
    });
    (palette, quads)
}

/// The table's frame is on the palette's card and its header on the quiet surface: no quad of the
/// kit's own (white) surface is left.
fn assert_table_in_palette(p: &gpui_design_system::Palette, quads: &[gpui_kit::Hsla]) {
    assert!(
        quads.contains(&p.card),
        "the table's frame is the card colour"
    );
    assert!(
        quads.contains(&p.card2),
        "the table's header is the quiet surface"
    );
    assert!(
        !quads.contains(&gpui_kit::white()),
        "no white quad is drawn"
    );
}

#[gpui_kit::test]
fn a_markdown_table_is_drawn_with_the_palette_on_the_dark_theme(cx: &mut TestAppContext) {
    let (p, quads) = drawn_table(None, cx);
    assert_table_in_palette(&p, &quads);
    assert!(
        quads
            .iter()
            .all(|bg| bg.a < 1.0 || bg.l < 0.9 || *bg == p.acc_ink()),
        "nothing light is under the cells on a dark theme"
    );
}

#[gpui_kit::test]
fn a_markdown_table_is_drawn_with_the_palette_on_a_light_theme(cx: &mut TestAppContext) {
    let (p, quads) = drawn_table(
        Some("background = \"#fafafa\"\nforeground = \"#1c1c1c\"\naccent = \"#2f5fd0\"\n"),
        cx,
    );
    assert!(p.bg.l > 0.9, "the theme is light: {:?}", p.bg);
    assert_table_in_palette(&p, &quads);
}

#[gpui_kit::test]
fn a_user_message_has_no_you_label(cx: &mut TestAppContext) {
    let user = team_user();
    let (lead, _mcp, _) = lead_in_w(&user);
    let (shell, cx) = open_session(&user, &lead, 1280., cx);
    let page = session_page(&shell, cx);
    settle(cx);

    assert_eq!(
        blocks(&page, cx)[0],
        Block::Message {
            from: "you".into(),
            text: "lead the work".into(),
            images: Vec::new(),
            commands: None,
            quotes: Vec::new(),
        }
    );
    assert_eq!(
        page.read_with(cx, |p, cx| p.conversation().read(cx).rows()[0]
            .read(cx)
            .label()),
        None
    );
    cx.update(|window, _| {
        assert!(window.try_find("row-0-message").is_some());
        assert!(window.try_find("row-0-message-from").is_none());
    });
}

#[gpui_kit::test]
fn a_report_is_folded_until_clicked(cx: &mut TestAppContext) {
    let user = team_user();
    let (lead, _mcp, _) = lead_in_w(&user);
    let (shell, cx) = open_session(&user, &lead, 1280., cx);
    let page = session_page(&shell, cx);
    settle(cx);

    read_events(
        &page,
        vec![made_up(
            1,
            "agent.prompted",
            json!({"text": "[flottille:child-report]\nThe form is **built**; the tests were not run."}),
        )],
        cx,
    );
    frame(cx);

    assert_eq!(labels(&page, cx), ["Report from a helper"]);
    unfold(&page, 0, cx);
    cx.update(|window, _| {
        assert!(window.try_find("row-0-report-toggle").is_some());
        assert!(window.try_find("row-0-report-text").is_none(), "folded");
    });

    // It unfolds and folds over a moment, and is drawn until it has.
    cx.update(|window, cx| window.click("row-0-report-toggle", cx));
    frame(cx);
    cx.update(|window, _| assert!(window.try_find("row-0-report-text").is_some()));
    settle(cx);

    cx.update(|window, cx| window.click("row-0-report-toggle", cx));
    frame(cx);
    cx.update(|window, _| assert!(window.try_find("row-0-report-text").is_some(), "folding"));
    settle(cx);
    cx.update(|window, _| assert!(window.try_find("row-0-report-text").is_none()));
}

/// A report whose text holds inline code, which the kit draws as a chip.
const REPORT: &str = "[flottille:child-report]\nBoth `forge show` and `forge list` failed:\n\n- **PR**: see `sh test.sh`";

/// Opens a session with an unfolded report, in a window of the palette `colors` describes (the
/// default dark one when `None`): the solid backgrounds drawn inside the report's text, and the
/// palette.
fn drawn_report(
    colors: Option<&str>,
    cx: &mut TestAppContext,
) -> (gpui_design_system::Palette, Vec<gpui_kit::Hsla>) {
    let user = team_user();
    if let Some(colors) = colors {
        std::fs::write(user.path("os-release"), "NAME=Test\nID=omarchy\n").unwrap();
        let file = user.path("state/omarchy/current/theme/colors.toml");
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, colors).unwrap();
    }
    let (lead, _mcp, _) = lead_in_w(&user);
    let (shell, cx) = open_session(&user, &lead, 1280., cx);
    let page = session_page(&shell, cx);
    settle(cx);
    read_events(
        &page,
        vec![made_up(1, "agent.prompted", json!({"text": REPORT}))],
        cx,
    );
    frame(cx);
    unfold(&page, 0, cx);
    cx.update(|window, cx| window.click("row-0-report-toggle", cx));
    frame(cx);
    settle(cx);
    assert_eq!(pending_frames(cx), 0, "nothing is redrawn at rest");
    let palette = cx.update(|_, cx| gpui_design_system::palette(cx));
    let quads = cx.update(|window, _| {
        let body = window.find("row-0-report-text").bounds();
        let (left, top) = (f32::from(body.origin.x), f32::from(body.origin.y));
        let (right, bottom) = (
            left + f32::from(body.size.width) + 1.,
            top + f32::from(body.size.height) + 1.,
        );
        let scale = window.scale_factor();
        window
            .painted_quads()
            .iter()
            .filter(|q| {
                let (x, y) = (q.bounds.origin.x.0 / scale, q.bounds.origin.y.0 / scale);
                let (w, h) = (
                    q.bounds.size.width.0 / scale,
                    q.bounds.size.height.0 / scale,
                );
                x >= left && y >= top && x + w <= right && y + h <= bottom
            })
            .filter_map(|q| q.background.as_solid())
            .collect()
    });
    (palette, quads)
}

/// The inline code's chips in the report are on a veil of the palette's text: none of the
/// kit's own (white) surface is left.
fn assert_report_in_palette(p: &gpui_design_system::Palette, quads: &[gpui_kit::Hsla]) {
    assert!(
        quads.contains(&p.text.opacity(0.08)),
        "the code chips are a veil of the text: {quads:?}"
    );
    assert!(
        quads.iter().all(|bg| *bg == p.card2 || bg.a < 1.0),
        "nothing but the palette is drawn under the report's text: {quads:?}"
    );
}

#[gpui_kit::test]
fn the_report_card_is_drawn_with_the_palette_on_the_dark_theme(cx: &mut TestAppContext) {
    let (p, quads) = drawn_report(None, cx);
    assert_report_in_palette(&p, &quads);
    assert!(
        quads.iter().all(|bg| bg.a < 1.0 || bg.l < 0.9),
        "no light chip on a dark theme: {quads:?}"
    );
}

#[gpui_kit::test]
fn the_report_card_is_drawn_with_the_palette_on_a_light_theme(cx: &mut TestAppContext) {
    let (p, quads) = drawn_report(
        Some("background = \"#fafafa\"\nforeground = \"#1c1c1c\"\naccent = \"#2f5fd0\"\n"),
        cx,
    );
    assert!(p.bg.l > 0.9, "the theme is light: {:?}", p.bg);
    assert_report_in_palette(&p, &quads);
}

#[gpui_kit::test]
fn an_edit_s_diff_is_folded_until_clicked(cx: &mut TestAppContext) {
    let user = team_user();
    let (lead, _mcp, _) = lead_in_w(&user);
    let (shell, cx) = open_session(&user, &lead, 1280., cx);
    let page = session_page(&shell, cx);
    settle(cx);

    read_events(
        &page,
        vec![
            made_up(
                1,
                "agent.tool_call",
                json!({"id": "e", "title": "fs_edit", "status": "in_progress",
                    "raw_input": {"path": "src/a.rs", "edits": [{"old": "a\nb", "new": "c"}]}}),
            ),
            made_up(
                2,
                "agent.tool_call",
                json!({"id": "e", "update": true, "status": "completed"}),
            ),
        ],
        cx,
    );
    frame(cx);
    let at = blocks(&page, cx)
        .iter()
        .position(|b| matches!(b, Block::Diff { .. }))
        .expect("the edit's diff is a block");
    unfold(&page, at, cx);
    let (toggle, lines) = (
        format!("row-{at}-diff-toggle"),
        format!("row-{at}-diff-lines"),
    );

    // The card is there, with its path and its count; its lines are not.
    cx.update(|window, _| {
        assert!(
            window.try_find(toggle.clone()).is_some(),
            "the card is there"
        );
        assert!(window.try_find(lines.clone()).is_none(), "folded");
    });

    // It unfolds and folds over a moment, and is drawn until it has.
    cx.update(|window, cx| window.click(toggle.clone(), cx));
    frame(cx);
    cx.update(|window, _| assert!(window.try_find(lines.clone()).is_some()));
    settle(cx);
    cx.update(|window, _| assert!(window.find(lines.clone()).visible(), "unfolded"));

    cx.update(|window, cx| window.click(toggle.clone(), cx));
    frame(cx);
    cx.update(|window, _| assert!(window.try_find(lines.clone()).is_some(), "folding"));
    settle(cx);
    cx.update(|window, _| assert!(window.try_find(lines.clone()).is_none()));
    assert_eq!(pending_frames(cx), 0, "nothing is redrawn at rest");
}

const DEEP_PATH: &str = "apps/front/src/app/pages/(dashboard)/settings/components/mail-recipient-sheet/mail-recipient-sheet.html";

/// A session whose agent edited `path`, in a window `width` wide: the edit's row.
fn edit_of<'a>(
    path: &str,
    width: f32,
    cx: &'a mut TestAppContext,
) -> (Entity<SessionPage>, usize, &'a mut VisualTestContext) {
    edit_with(path, "c\nd\ne", width, cx)
}

/// [`edit_of`] where the agent wrote `new` in place of `a\nb`.
fn edit_with<'a>(
    path: &str,
    new: &str,
    width: f32,
    cx: &'a mut TestAppContext,
) -> (Entity<SessionPage>, usize, &'a mut VisualTestContext) {
    let user = team_user();
    let (lead, _mcp, _) = lead_in_w(&user);
    let (shell, cx) = open_session(&user, &lead, 1280., cx);
    let page = session_page(&shell, cx);
    settle(cx);
    // The tree is a drawer in a narrow window: the session is opened first, then the window narrows.
    cx.simulate_resize(size(px(width), px(800.)));
    settle(cx);
    read_events(
        &page,
        vec![
            made_up(
                1,
                "agent.tool_call",
                json!({"id": "e", "title": "fs_edit", "status": "in_progress",
                    "raw_input": {"path": path, "edits": [
                        {"old": "a\nb", "new": new}]}}),
            ),
            made_up(
                2,
                "agent.tool_call",
                json!({"id": "e", "update": true, "status": "completed"}),
            ),
        ],
        cx,
    );
    frame(cx);
    let at = blocks(&page, cx)
        .iter()
        .position(|b| matches!(b, Block::Diff { .. }))
        .expect("the edit's diff is a block");
    unfold(&page, at, cx);
    settle(cx);
    (page, at, cx)
}

fn edit_bounds(at: usize, part: &str, cx: &mut VisualTestContext) -> Bounds<Pixels> {
    cx.update(|window, _| window.find(format!("row-{at}-{part}")).bounds())
}

#[gpui_kit::test]
fn a_long_path_keeps_the_count_inside_the_edit_card(cx: &mut TestAppContext) {
    let (_page, at, cx) = edit_of(DEEP_PATH, 420., cx);
    let (card, chevron, count) = (
        edit_bounds(at, "diff", cx),
        edit_bounds(at, "diff-chevron", cx),
        edit_bounds(at, "diff-card-meta", cx),
    );
    assert!(card.size.width < px(420.), "the card is narrow: {card:?}");
    assert!(chevron.right() <= card.right(), "{chevron:?} in {card:?}");
    assert!(count.right() <= card.right(), "{count:?} in {card:?}");
    assert!(
        chevron.right() <= count.left(),
        "the chevron comes before the count"
    );
}

#[gpui_kit::test]
fn the_file_name_stays_whole_when_the_folder_is_cut(cx: &mut TestAppContext) {
    let (_page, at, cx) = edit_of("mail-recipient-sheet.html", 420., cx);
    let alone = edit_bounds(at, "diff-path-name", cx).size.width;
    let (_page, at, cx) = edit_of(DEEP_PATH, 420., cx);
    let (name, folder) = (
        edit_bounds(at, "diff-path-name", cx),
        edit_bounds(at, "diff-path-folder", cx),
    );
    assert_eq!(name.size.width, alone, "the name is whole: {name:?}");
    assert!(
        folder.size.width < px(DEEP_PATH.len() as f32 * 6.),
        "the folder is cut: {folder:?}"
    );
    assert!(folder.right() <= name.left() + px(0.5));
}

#[gpui_kit::test]
fn the_whole_path_is_in_the_tooltip(cx: &mut TestAppContext) {
    let (_page, at, cx) = edit_of(DEEP_PATH, 420., cx);
    let line = format!("row-{at}-diff-path");
    cx.update(|window, cx| window.hover(line.clone(), cx));
    cx.executor()
        .advance_clock(gpui_design_system::motion::TOOLTIP + gpui_design_system::motion::HOVER * 2);
    cx.run_until_parked();
    frame(cx);
    cx.update(|window, _| {
        assert_eq!(
            window.find(format!("{line}-tooltip")).label(),
            Some(DEEP_PATH)
        );
    });
}

#[gpui_kit::test]
fn a_cut_diff_line_shows_its_whole_text_in_a_tooltip(cx: &mut TestAppContext) {
    let long = "let recipients = sheet.recipients().filter(|recipient| recipient.is_active()).collect::<Vec<_>>();";
    let (_page, at, cx) = edit_with("src/sheet.rs", long, 420., cx);
    cx.update(|window, cx| window.click(format!("row-{at}-diff-toggle"), cx));
    settle(cx);
    let rest_on = |line: usize, cx: &mut VisualTestContext| {
        cx.update(|window, cx| window.hover(format!("row-{at}-diff-line-{line}"), cx));
        cx.executor().advance_clock(
            gpui_design_system::motion::TOOLTIP + gpui_design_system::motion::HOVER * 2,
        );
        cx.run_until_parked();
        frame(cx);
    };
    // The removed `a` fits; the added line does not, and its padding is not room.
    rest_on(0, cx);
    cx.update(|window, _| {
        assert!(
            window
                .try_find(format!("row-{at}-diff-line-0-tooltip"))
                .is_none()
        );
    });
    rest_on(2, cx);
    cx.update(|window, _| {
        assert_eq!(
            window.find(format!("row-{at}-diff-line-2-tooltip")).label(),
            Some(format!("+ {long}").as_str())
        );
    });
}

/// A session whose agent read `path`, in a window `width` wide: the read's row, its steps open.
fn read_of<'a>(
    path: &str,
    width: f32,
    cx: &'a mut TestAppContext,
) -> (Entity<SessionPage>, usize, &'a mut VisualTestContext) {
    let user = team_user();
    let (lead, _mcp, _) = lead_in_w(&user);
    let (shell, cx) = open_session(&user, &lead, 1280., cx);
    let page = session_page(&shell, cx);
    settle(cx);
    cx.simulate_resize(size(px(width), px(800.)));
    settle(cx);
    read_events(
        &page,
        vec![
            made_up(
                1,
                "agent.tool_call",
                json!({"id": "r", "title": "fs_read", "status": "in_progress",
                    "raw_input": {"path": path}}),
            ),
            made_up(
                2,
                "agent.tool_call",
                json!({"id": "r", "update": true, "status": "completed"}),
            ),
        ],
        cx,
    );
    frame(cx);
    let at = blocks(&page, cx)
        .iter()
        .position(|b| matches!(b, Block::Steps { .. }))
        .expect("the read is a step");
    unfold(&page, at, cx);
    cx.update(|window, cx| window.click(format!("row-{at}-steps-toggle"), cx));
    settle(cx);
    (page, at, cx)
}

#[gpui_kit::test]
fn a_long_path_read_stays_inside_its_step(cx: &mut TestAppContext) {
    let (_page, at, cx) = read_of(DEEP_PATH, 420., cx);
    let (step, folder, name) = cx.update(|window, _| {
        (
            window.find(format!("step-{at}-0")).bounds(),
            window.find(format!("step-{at}-0-path-folder")).bounds(),
            window.find(format!("step-{at}-0-path-name")).bounds(),
        )
    });
    assert!(name.right() <= step.right(), "{name:?} in {step:?}");
    assert!(folder.right() <= name.left() + px(0.5));
    assert!(
        folder.size.width < px(DEEP_PATH.len() as f32 * 6.),
        "{folder:?}"
    );
}

/// What the clipboard holds.
fn copied(cx: &mut VisualTestContext) -> Option<String> {
    cx.read_from_clipboard().and_then(|item| item.text())
}

/// What the newest toast says.
fn newest_toast(cx: &mut VisualTestContext) -> Option<String> {
    cx.update(|window, _| {
        window
            .try_find("toast-1")
            .and_then(|toast| toast.label().map(str::to_owned))
    })
}

#[gpui_kit::test]
fn a_path_can_be_copied_whole(cx: &mut TestAppContext) {
    // The edit card, in a window narrow enough to cut the path.
    let (_page, at, cx) = edit_of(DEEP_PATH, 420., cx);
    let shown = cx.update(|window, _| window.find(format!("row-{at}-diff-path")).bounds());
    assert!(shown.size.width < px(DEEP_PATH.len() as f32 * 6.), "cut");
    cx.update(|window, cx| window.click(format!("row-{at}-diff-copy"), cx));
    settle(cx);
    assert_eq!(copied(cx).as_deref(), Some(DEEP_PATH));
    let toast = newest_toast(cx).expect("a toast says it was copied");
    assert!(toast.contains("Path copied"), "{toast}");
    cx.update(|window, _| {
        assert!(
            window.try_find(format!("row-{at}-diff-lines")).is_none(),
            "the click on Copy did not open the edit"
        );
    });
}

#[gpui_kit::test]
fn a_file_step_s_path_can_be_copied_whole(cx: &mut TestAppContext) {
    let (_page, at, cx) = read_of(DEEP_PATH, 420., cx);
    cx.update(|window, cx| window.click(format!("step-{at}-0-copy"), cx));
    settle(cx);
    assert_eq!(copied(cx).as_deref(), Some(DEEP_PATH));
    assert!(newest_toast(cx).is_some_and(|toast| toast.contains("Path copied")));
}

#[gpui_kit::test]
fn a_typed_url_is_drawn_as_typed_without_a_backslash(cx: &mut TestAppContext) {
    let user = team_user();
    let (lead, _mcp, _) = lead_in_w(&user);
    let (shell, cx) = open_session(&user, &lead, 1280., cx);
    let page = session_page(&shell, cx);
    settle(cx);

    let typed = "see https://bitbucket.org/krinestt/flottille-sandbox/pull-requests/1, *as* a_b.";
    read_events(
        &page,
        vec![made_up(
            1,
            "agent.prompted",
            json!({"text": format!("[flottille:user]\n{typed}")}),
        )],
        cx,
    );
    frame(cx);

    assert_eq!(rendered(&page, 0, cx).trim(), typed);
}

#[gpui_kit::test]
fn no_visible_text_of_a_session_holds_lead(cx: &mut TestAppContext) {
    let user = team_user();
    let (lead, mcp, _) = lead_in_w(&user);
    let (worker_id, _worker) = worker(&user, &mcp, "build the form");
    let (shell, cx) = open_session(&user, &lead, 1280., cx);
    let page = session_page(&shell, cx);
    until(&shell, cx, "the worker is in the rail", |cx| {
        rail_ids(&page, cx).contains(&worker_id)
    });
    settle(cx);
    let mut said = labels(&page, cx);
    assert!(
        said.contains(&"launched by the conversation".to_owned()),
        "{said:?}"
    );
    said.push(flottille_window::session::REPLY_PLACEHOLDER.to_owned());
    said.push(flottille_window::session::SEND.to_owned());
    assert_eq!(page.read_with(cx, |p, _| p.read_only_text()), None);

    cx.update(|window, cx| window.click(format!("rail-row-{worker_id}"), cx));
    until(&shell, cx, "the worker's brief is shown", |cx| {
        session_page(&shell, cx).read_with(cx, |p, _| p.shown() == worker_id)
            && !blocks(&page, cx).is_empty()
    });
    settle(cx);
    let child = labels(&page, cx);
    assert_eq!(child[0], "the conversation to build the form");
    said.extend(child);
    let (bar, back) = page.read_with(cx, |p, _| p.read_only_text()).unwrap();
    assert_eq!(
        bar,
        "Launched by the conversation, which talks to it. You can answer its questions or stop \
         it."
    );
    assert_eq!(back, "Back");
    said.extend([bar, back]);

    assert!(said.iter().all(|text| !text.contains("lead")), "{said:?}");
    assert!(said.contains(&"Reply…".to_owned()) && said.contains(&"Send".to_owned()));
}

#[gpui_kit::test]
fn a_thought_s_text_reaches_the_window_and_one_claude_sent_without_text_shows_nothing(
    cx: &mut TestAppContext,
) {
    let user = User::with_fake_claude();
    user.claude_script(json!({"turns": [{"when": "hello", "do": [
        {"think_hidden": true},
        {"say": "Looking."},
        {"think": "weighing **two** options"},
        {"say": "Done."}
    ]}]}));
    std::fs::write(user.path("os-release"), "NAME=Test\nID=test\n").unwrap();
    project(&user, "app");
    let lead = start(&user, "app", None, "hello");
    let (shell, cx) = open_session(&user, &lead, 1280., cx);
    let page = session_page(&shell, cx);
    until(&shell, cx, "the reply is shown", |cx| {
        blocks(&page, cx).iter().any(|b| {
            *b == Block::Text {
                text: "Done.".into(),
            }
        })
    });
    settle(cx);

    let thoughts: Vec<(usize, String)> = blocks(&page, cx)
        .into_iter()
        .enumerate()
        .filter_map(|(at, block)| match block {
            Block::Thought { text, .. } => Some((at, text)),
            _ => None,
        })
        .collect();
    assert_eq!(thoughts.len(), 1, "{thoughts:?}");
    let (at, text) = &thoughts[0];
    assert_eq!(text, "weighing **two** options");

    unfold(&page, *at, cx);
    cx.update(|window, cx| window.click(format!("row-{at}-thought-toggle"), cx));
    frame(cx);
    cx.update(|window, _| assert!(window.try_find(format!("row-{at}-thought-text")).is_some()));
    assert_eq!(rendered(&page, *at, cx).trim_end(), "weighing two options");
}

#[gpui_kit::test]
fn a_thought_with_no_text_shows_its_duration_and_opens_on_nothing(cx: &mut TestAppContext) {
    let user = team_user();
    let (lead, _mcp, _) = lead_in_w(&user);
    let (shell, cx) = open_session(&user, &lead, 1280., cx);
    let page = session_page(&shell, cx);
    settle(cx);

    read_events(
        &page,
        vec![
            made_up(1, "agent.thought", json!({"text": ""})),
            made_up(2, "agent.message", json!({"text": "ok"})),
        ],
        cx,
    );
    frame(cx);

    assert!(matches!(
        blocks(&page, cx)[0],
        Block::Thought { until: Some(_), .. }
    ));
    unfold(&page, 0, cx);
    cx.update(|window, _| {
        assert!(window.try_find("row-0-thought").is_some(), "its duration");
        assert!(
            window.try_find("row-0-thought-toggle").is_none(),
            "nothing to open"
        );
    });
}

/// What the head of the thought row at `at` says: its label, then its time when it has one.
fn thought_head(page: &Entity<SessionPage>, at: usize, cx: &mut VisualTestContext) -> String {
    page.read_with(cx, |p, cx| {
        p.conversation().read(cx).rows()[at]
            .read(cx)
            .thought_head(cx)
            .expect("a thought")
    })
}

#[gpui_kit::test]
fn a_turn_that_thinks_for_a_scripted_time_shows_that_time(cx: &mut TestAppContext) {
    let user = User::with_fake_claude();
    // As Claude does, the summary of the thought comes whole once the thinking is over.
    user.claude_script(json!({"turns": [{"when": "ponder", "do": [
        {"wait": 700},
        {"think": "weighing two options"},
        {"say": "Done."}
    ]}]}));
    std::fs::write(user.path("os-release"), "NAME=Test\nID=test\n").unwrap();
    project(&user, "app");
    let lead = start(&user, "app", None, "ponder it over");
    let (shell, cx) = open_session(&user, &lead, 1280., cx);
    let page = session_page(&shell, cx);
    until(&shell, cx, "the reply is shown", |cx| {
        blocks(&page, cx).iter().any(|b| {
            *b == Block::Text {
                text: "Done.".into(),
            }
        })
    });
    settle(cx);

    let (at, since, until) = blocks(&page, cx)
        .into_iter()
        .enumerate()
        .find_map(|(at, block)| match block {
            Block::Thought { since, until, .. } => Some((at, since, until.expect("it ended"))),
            _ => None,
        })
        .expect("a thought");
    assert!(
        until - since >= 600,
        "{since}..{until}: the thinking lasted 700 ms"
    );
    assert_eq!(
        thought_head(&page, at, cx),
        format!(
            "Thought for {}",
            flottille_window::session::seconds(until - since)
        )
    );
}

#[gpui_kit::test]
fn a_thought_whose_duration_is_not_known_shows_none(cx: &mut TestAppContext) {
    let user = team_user();
    let (lead, _mcp, _) = lead_in_w(&user);
    let (shell, cx) = open_session(&user, &lead, 1280., cx);
    let page = session_page(&shell, cx);
    settle(cx);
    let at = |seq: u64, name: &str, data: serde_json::Value| flottille_core::protocol::Event {
        seq,
        at: 5_000,
        name: name.into(),
        data,
    };

    read_events(
        &page,
        vec![
            at(1, "agent.thought", json!({"text": "Hm."})),
            at(2, "agent.message", json!({"text": "ok"})),
        ],
        cx,
    );
    frame(cx);

    assert_eq!(thought_head(&page, 0, cx), "Thought");
}

#[gpui_kit::test]
fn a_reply_of_thousands_of_lines_streams_in_pieces_that_stay_cheap(cx: &mut TestAppContext) {
    let user = team_user();
    let (lead, _mcp, _) = lead_in_w(&user);
    let (shell, cx) = open_session(&user, &lead, 1280., cx);
    let page = session_page(&shell, cx);
    settle(cx);
    read_events(
        &page,
        vec![made_up(
            1,
            "agent.message",
            json!({"text": "# A long reply\n"}),
        )],
        cx,
    );
    frame(cx);

    // 3,000 lines in 100 pieces of 30: a list item with bold and code on each. What a piece
    // costs is counted in the work done, never timed: the bytes the parser is handed again and
    // the pieces of Markdown drawn in the frame, which a busy machine cannot change.
    let counts = |cx: &mut VisualTestContext| {
        page.read_with(cx, |p, cx| {
            let row = p.conversation().read(cx).rows()[0].clone();
            let row = row.read(cx);
            (row.parsed(), row.pieces_drawn(cx))
        })
    };
    let (mut parsed, mut drawn) = (Vec::new(), Vec::new());
    for piece in 0..100u64 {
        let text: String = (0..30)
            .map(|line| {
                let n = piece * 30 + line;
                format!("- line **{n}** of the reply, with `code {n}`\n")
            })
            .collect();
        let (before, drawn_before) = counts(cx);
        live(
            &page,
            made_up(2 + piece, "agent.message", json!({"text": text})),
            cx,
        );
        let (after, _) = counts(cx);
        // The bound is on the cost of a piece at the start and at the end alike: the parser is
        // handed the last Markdown piece of the reply again (cut at 4,096 bytes) and the piece
        // streamed, never the reply, which is over 150,000 bytes when the last piece comes.
        assert!(
            after - before <= 4096 + 30 * 50,
            "the parser is handed the last piece again, not the reply: {} bytes for piece {piece}",
            after - before
        );
        parsed.push(after - before);
        // The parse, in the background in the window, runs here before the frame.
        frame(cx);
        drawn.push(counts(cx).1 - drawn_before);
    }

    let shown = rendered(&page, 0, cx);
    assert!(
        shown.contains("line 2999 of the reply, with code 2999"),
        "the last line is drawn"
    );
    assert!(!shown.contains("**"));
    eprintln!(
        "a piece of 30 lines: {:?} bytes parsed again at the start, {:?} past 2,700 lines; \
         {:?} Markdown pieces drawn at the start, {:?} past 2,700 lines",
        &parsed[..3],
        &parsed[97..],
        &drawn[..3],
        &drawn[97..]
    );
    // What matters is that the cost does not grow with the reply (4.8 s a piece past 2,700
    // lines when the reply was one view). The frame draws the pieces in view and no more: four
    // is the tail of the reply and the one before it, which the list draws half of.
    assert!(
        drawn.iter().all(|pieces| *pieces <= 4),
        "a frame draws the pieces in view, not more as the reply grows: {drawn:?}"
    );
}

// Forges (#75): each repository's pull request in the session's WORKSPACE section and on the
// place's card, read through the fake `gh`.

/// Declares `app`'s forge, GitHub's `acme/app`, and its tracker, the issues of it, as the user
/// does in the project's settings.
fn declare_on_github(user: &User) {
    user.call(
        "project.set_settings",
        json!({"name": "app",
            "repositories": [{"path": ".", "forge": {"kind": "github", "repository": "acme/app"}}],
            "tracker": {"kind": "github", "repository": "."}}),
    )
    .unwrap();
}

#[gpui_kit::test]
fn the_workspace_section_shows_the_pull_request_and_its_checks_mark_and_opens_it_on_a_click(
    cx: &mut TestAppContext,
) {
    let user = team_user().with_fake_gh();
    let (lead, _mcp, _) = lead_in_w(&user);
    user.git(
        &user.path("work/app"),
        &["remote", "set-url", "origin", "git@github.com:acme/app.git"],
    );
    declare_on_github(&user);
    let url = "https://github.com/acme/app/pull/7";
    user.gh_script(json!({"pulls": {"acme/app": {"app/w": {
        "number": 7, "title": "Add the form", "state": "OPEN", "isDraft": false,
        "baseRefName": "main", "url": url, "reviewDecision": null,
        "statusCheckRollup": [
            {"__typename": "CheckRun", "name": "build", "status": "COMPLETED", "conclusion": "FAILURE"}
        ],
        "comments": [], "reviews": []
    }}}}));
    let (shell, cx) = window(&user, Arc::new(user.connector()), 1280., cx);
    let given: Arc<std::sync::Mutex<Vec<PathBuf>>> = Arc::default();
    let opened = given.clone();
    shell.update(cx, |s, _| {
        s.set_opener(Arc::new(move |path: &std::path::Path| {
            opened.lock().unwrap().push(path.to_owned())
        }))
    });
    until(&shell, cx, "the session is in the tree", |cx| {
        cx.update(|window, _| window.try_find(session_id(&lead)).is_some())
    });
    cx.update(|window, cx| window.click(session_id(&lead), cx));

    until(&shell, cx, "the pull request in the rail", |cx| {
        cx.update(|window, _| window.try_find("rail-pull-.").is_some())
    });
    let page = session_page(&shell, cx);
    let pulls = page.read_with(cx, |p, cx| p.rail().read(cx).place().unwrap().pulls.clone());
    assert_eq!(pulls.len(), 1);
    assert_eq!(pulls[0].label(), "#7 open");
    assert_eq!(pulls[0].mark.as_deref(), Some("failing"));
    // The session page watches the workspace while it is open: the daemon reads it again.
    settle(cx);
    cx.update(|window, cx| window.click("rail-pull-.", cx));
    settle(cx);
    assert_eq!(*given.lock().unwrap(), [PathBuf::from(url)]);

    // The place's card on the project page shows it too, and opens it the same way.
    open_project(&shell, "app", cx);
    until(&shell, cx, "the pull request on the card", |cx| {
        card_of(&shell, Some("w"), cx)
            .is_some_and(|card| card.read_with(cx, |c, _| !c.pulls().is_empty()))
    });
    settle(cx);
    cx.update(|window, cx| window.click("pull-w-.", cx));
    settle(cx);
    assert_eq!(given.lock().unwrap().len(), 2);
}

// Tickets (#79): the workspace's ticket in the session's WORKSPACE section, linked and unlinked
// there, and linked from the form that makes a workspace, read through the fake `gh`.

#[gpui_kit::test]
fn the_workspace_section_shows_the_ticket_opens_it_on_a_click_and_links_and_unlinks_it(
    cx: &mut TestAppContext,
) {
    let user = team_user().with_fake_gh();
    let (lead, _mcp, _) = lead_in_w(&user);
    user.git(
        &user.path("work/app"),
        &["remote", "set-url", "origin", "git@github.com:acme/app.git"],
    );
    declare_on_github(&user);
    let issue = |number: u64, title: &str| {
        json!({"number": number, "title": title, "state": "OPEN", "body": "", "comments": [],
               "url": format!("https://github.com/acme/app/issues/{number}")})
    };
    user.gh_script(json!({"issues": {"acme/app": {
        "12": issue(12, "The form fails"), "13": issue(13, "The menu fails")
    }}}));
    user.call(
        "workspace.link_ticket",
        json!({"project": "app", "name": "w", "ticket": "#12"}),
    )
    .unwrap();
    let (shell, cx) = window(&user, Arc::new(user.connector()), 1280., cx);
    let given: Arc<std::sync::Mutex<Vec<PathBuf>>> = Arc::default();
    let opened = given.clone();
    shell.update(cx, |s, _| {
        s.set_opener(Arc::new(move |path: &std::path::Path| {
            opened.lock().unwrap().push(path.to_owned())
        }))
    });
    until(&shell, cx, "the session is in the tree", |cx| {
        cx.update(|window, _| window.try_find(session_id(&lead)).is_some())
    });
    cx.update(|window, cx| window.click(session_id(&lead), cx));

    until(&shell, cx, "the ticket in the rail", |cx| {
        cx.update(|window, _| window.try_find("rail-ticket").is_some())
    });
    let page = session_page(&shell, cx);
    let ticket = page
        .read_with(cx, |p, cx| {
            p.rail().read(cx).place().unwrap().ticket.clone()
        })
        .unwrap();
    assert_eq!(ticket.reference, "#12");
    assert_eq!(ticket.title.as_deref(), Some("The form fails"));
    assert_eq!(ticket.state.as_deref(), Some("open"));
    settle(cx);
    cx.update(|window, cx| window.click("rail-ticket", cx));
    settle(cx);
    assert_eq!(
        *given.lock().unwrap(),
        [PathBuf::from("https://github.com/acme/app/issues/12")]
    );

    // Unlinked from the section's menu: the daemon forgets it and the row goes.
    cx.update(|window, cx| window.click("workspace-menu", cx));
    settle(cx);
    cx.update(|window, cx| window.click("workspace-unlink-ticket", cx));
    until(&shell, cx, "the ticket forgotten by the rail", |cx| {
        session_page(&shell, cx).read_with(cx, |p, cx| {
            p.rail().read(cx).place().unwrap().ticket.is_none()
        })
    });
    // The row folds away, then it is gone.
    settle(cx);
    assert!(cx.update(|window, _| window.try_find("rail-ticket").is_none()));
    let shown = user
        .call("workspace.show", json!({"project": "app", "name": "w"}))
        .unwrap();
    assert_eq!(shown["ticket"], serde_json::Value::Null);

    // Linked from the field "Link a ticket…" opens: Enter links what is typed.
    cx.update(|window, cx| window.click("workspace-menu", cx));
    settle(cx);
    cx.update(|window, cx| window.click("workspace-link-ticket", cx));
    settle(cx);
    let field = page
        .read_with(cx, |p, cx| p.rail().read(cx).ticket_field().cloned())
        .expect("the rail has its field");
    cx.update(|window, cx| {
        let focus = field.read(cx).focus_handle(cx);
        window.focus(&focus, cx)
    });
    cx.simulate_input("13");
    cx.simulate_keystrokes("enter");
    until(&shell, cx, "the new ticket in the rail", |cx| {
        cx.update(|window, _| window.try_find("rail-ticket").is_some())
    });
    let ticket = page
        .read_with(cx, |p, cx| {
            p.rail().read(cx).place().unwrap().ticket.clone()
        })
        .unwrap();
    assert_eq!(ticket.reference, "#13");
    assert_eq!(ticket.title.as_deref(), Some("The menu fails"));
    assert_eq!(field.read_with(cx, |f, _| f.value().to_string()), "");

    // A reference that is no ticket is refused, and the rail says why.
    cx.update(|window, cx| {
        let focus = field.read(cx).focus_handle(cx);
        window.focus(&focus, cx)
    });
    cx.simulate_input("nope");
    cx.simulate_keystrokes("enter");
    until(&shell, cx, "the refusal in the rail", |cx| {
        page.read_with(cx, |p, cx| p.rail().read(cx).ticket_error().is_some())
    });
    let said = page.read_with(cx, |p, cx| {
        p.rail().read(cx).ticket_error().unwrap().to_owned()
    });
    assert!(said.contains("is not a ticket"), "{said}");
}

#[gpui_kit::test]
fn the_form_that_makes_a_workspace_links_the_ticket_typed_in_it(cx: &mut TestAppContext) {
    let user = user();
    project(&user, "atlas");
    user.call(
        "project.set_settings",
        json!({"name": "atlas",
            "tracker": {"kind": "jira", "site": "example.atlassian.net", "projects": ["ABC"]}}),
    )
    .unwrap();
    let (shell, cx) = window(&user, Arc::new(user.connector()), 1280., cx);
    open_project(&shell, "atlas", cx);
    let form = shell
        .read_with(cx, |s, _| s.new_workspace_of("atlas").cloned())
        .unwrap();

    cx.update(|window, cx| window.click("new-workspace", cx));
    settle(cx);
    assert!(cx.update(|window, _| window.find("new-workspace-modal-ticket").visible()));
    form.update_in(cx, |form, window, cx| {
        form.ticket_field()
            .update(cx, |ticket, cx| ticket.set_value("abc-5", window, cx))
    });
    cx.simulate_input("with-ticket");
    cx.simulate_keystrokes("enter");
    until(&shell, cx, "the workspace is made", |cx| {
        !form.read_with(cx, |f, _| f.is_open())
    });

    let shown = user
        .call(
            "workspace.show",
            json!({"project": "atlas", "name": "with-ticket"}),
        )
        .unwrap();
    assert_eq!(shown["ticket"], "ABC-5");
    assert_eq!(
        form.read_with(cx, |f, cx| f.ticket_field().read(cx).value().to_string()),
        "",
        "the field is empty for the next one"
    );
}

// The window's history (#73): the mouse's back and forward buttons and Alt+Left / Alt+Right.

/// A press of the mouse's back or forward button with the pointer at `(x, 400)`: the pointer
/// is wherever it happens to be, over the tree or the page.
fn navigate_at(direction: gpui_kit::NavigationDirection, x: f32, cx: &mut VisualTestContext) {
    let at = gpui_kit::point(px(x), px(400.));
    let button = gpui_kit::MouseButton::Navigate(direction);
    cx.simulate_mouse_down(at, button, gpui_kit::Modifiers::default());
    cx.simulate_mouse_up(at, button, gpui_kit::Modifiers::default());
    settle(cx);
}

fn back(cx: &mut VisualTestContext) {
    navigate_at(gpui_kit::NavigationDirection::Back, 700., cx);
}

fn forward(cx: &mut VisualTestContext) {
    navigate_at(gpui_kit::NavigationDirection::Forward, 700., cx);
}

fn selected(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> Option<Selection> {
    shell.read_with(cx, |s, _| s.selected().cloned())
}

/// Opens `id`'s page with a click on its row, as a user would, and lets the entrance end.
fn open_row(shell: &Entity<Shell>, id: &str, cx: &mut VisualTestContext) {
    cx.update(|window, cx| window.click(session_id(id), cx));
    until(shell, cx, "the session's page is shown", |cx| {
        selected(shell, cx) == Some(Selection::Session(id.into()))
            && shell.read_with(cx, |s, cx| {
                s.main().read(cx).session_page().is_some_and(|p| {
                    !p.read(cx)
                        .id()
                        .starts_with(flottille_window::shell::STARTING)
                })
            })
    });
    settle(cx);
}

/// A window on the user's daemon with `atlas` open and the sessions started in it listed.
fn atlas_with_sessions<'a>(
    user: &User,
    titles: &[&str],
    cx: &'a mut TestAppContext,
) -> (Entity<Shell>, &'a mut VisualTestContext, Vec<String>) {
    project(user, "atlas");
    let ids: Vec<String> = titles
        .iter()
        .map(|title| start(user, "atlas", None, title))
        .collect();
    let (shell, cx) = window(user, Arc::new(user.connector()), 1280., cx);
    until(&shell, cx, "the sessions are in the tree", |cx| {
        ids.iter()
            .all(|id| cx.update(|window, _| window.try_find(session_id(id)).is_some()))
            && selected(&shell, cx) == Some(Selection::Project("atlas".into()))
    });
    settle(cx);
    (shell, cx, ids)
}

#[gpui_kit::test]
fn back_from_a_session_shows_the_project_page_and_forward_shows_the_session_again(
    cx: &mut TestAppContext,
) {
    let user = user();
    let (shell, cx, ids) = atlas_with_sessions(&user, &["Sessions expire too early"], cx);
    open_row(&shell, &ids[0], cx);

    back(cx);
    assert_eq!(
        selected(&shell, cx),
        Some(Selection::Project("atlas".into()))
    );
    assert!(
        shell.read_with(cx, |s, cx| s.main().read(cx).project_page().is_some()),
        "the project's page is shown"
    );
    forward(cx);
    assert_eq!(
        selected(&shell, cx),
        Some(Selection::Session(ids[0].clone()))
    );
    assert!(
        shell.read_with(cx, |s, cx| s.main().read(cx).session_page().is_some_and(
            |p| !p
                .read(cx)
                .id()
                .starts_with(flottille_window::shell::STARTING)
        ))
    );
    // Nothing is left to go forward to, nor back before the first page.
    forward(cx);
    assert_eq!(
        selected(&shell, cx),
        Some(Selection::Session(ids[0].clone()))
    );
    back(cx);
    back(cx);
    assert_eq!(
        selected(&shell, cx),
        Some(Selection::Project("atlas".into()))
    );
}

#[gpui_kit::test]
fn the_buttons_work_wherever_the_pointer_is(cx: &mut TestAppContext) {
    let user = user();
    let (shell, cx, ids) = atlas_with_sessions(&user, &["Tidy the aliases"], cx);
    open_row(&shell, &ids[0], cx);

    // Over the tree, then over the top bar.
    navigate_at(gpui_kit::NavigationDirection::Back, 100., cx);
    assert_eq!(
        selected(&shell, cx),
        Some(Selection::Project("atlas".into()))
    );
    cx.simulate_mouse_down(
        gpui_kit::point(px(900.), px(10.)),
        gpui_kit::MouseButton::Navigate(gpui_kit::NavigationDirection::Forward),
        gpui_kit::Modifiers::default(),
    );
    assert_eq!(
        selected(&shell, cx),
        Some(Selection::Session(ids[0].clone()))
    );
}

#[gpui_kit::test]
fn alt_left_and_alt_right_do_what_the_mouse_buttons_do(cx: &mut TestAppContext) {
    let user = user();
    let (shell, cx, ids) = atlas_with_sessions(&user, &["Tidy the aliases"], cx);
    open_row(&shell, &ids[0], cx);

    cx.simulate_keystrokes("alt-left");
    assert_eq!(
        selected(&shell, cx),
        Some(Selection::Project("atlas".into()))
    );
    cx.simulate_keystrokes("alt-right");
    assert_eq!(
        selected(&shell, cx),
        Some(Selection::Session(ids[0].clone()))
    );
}

#[gpui_kit::test]
fn alt_left_works_with_the_caret_in_a_composer(cx: &mut TestAppContext) {
    let user = user();
    project(&user, "atlas");
    project(&user, "bravo");
    let (shell, cx) = window(&user, Arc::new(user.connector()), 1280., cx);
    open_project(&shell, "atlas", cx);
    open_project(&shell, "bravo", cx);
    type_task("Fix the timeout", cx);
    assert_eq!(
        field_of(&composer_of(&shell, "bravo", cx), cx),
        "Fix the timeout"
    );

    // The dialog first, then the page.
    cx.simulate_keystrokes("alt-left");
    settle(cx);
    assert_eq!(
        selected(&shell, cx),
        Some(Selection::Project("bravo".into()))
    );
    cx.simulate_keystrokes("alt-left");
    assert_eq!(
        selected(&shell, cx),
        Some(Selection::Project("atlas".into()))
    );
}

#[gpui_kit::test]
fn a_child_shown_in_a_session_is_a_place_back_shows_the_conversation(cx: &mut TestAppContext) {
    let user = team_user();
    let (lead, mcp, _) = lead_in_w(&user);
    let child = worker_doing(&mcp, "WRITE", "draft the notes");
    eventually("the child replied", || {
        user.call("agent.show", json!({"agent": child})).unwrap()["agent"]["state"] == "idle"
    });
    let (shell, cx) = open_session(&user, &lead, 1280., cx);
    let page = session_page(&shell, cx);
    until(&shell, cx, "the child is in the rail", |cx| {
        rail_ids(&page, cx).contains(&child)
    });
    settle(cx);

    cx.update(|window, cx| window.click(format!("rail-row-{child}"), cx));
    until(&shell, cx, "the child is shown", |cx| {
        session_page(&shell, cx).read_with(cx, |p, _| p.shown() == child)
    });

    back(cx);
    let page = session_page(&shell, cx);
    assert_eq!(
        selected(&shell, cx),
        Some(Selection::Session(lead.clone())),
        "still the same session"
    );
    assert_eq!(page.read_with(cx, |p, _| p.shown().to_owned()), lead);
    forward(cx);
    let page = session_page(&shell, cx);
    assert_eq!(page.read_with(cx, |p, _| p.shown().to_owned()), child);
    // Back past the session reaches the first project's page.
    back(cx);
    back(cx);
    assert_eq!(selected(&shell, cx), Some(Selection::Project("app".into())));
}

#[gpui_kit::test]
fn going_back_to_a_session_shows_the_agent_that_was_shown_there(cx: &mut TestAppContext) {
    let user = team_user();
    let (lead, mcp, _) = lead_in_w(&user);
    let child = worker_doing(&mcp, "WRITE", "draft the notes");
    eventually("the child replied", || {
        user.call("agent.show", json!({"agent": child})).unwrap()["agent"]["state"] == "idle"
    });
    let (shell, cx) = open_session(&user, &lead, 1280., cx);
    let page = session_page(&shell, cx);
    until(&shell, cx, "the child is in the rail", |cx| {
        rail_ids(&page, cx).contains(&child)
    });
    settle(cx);
    cx.update(|window, cx| window.click(format!("rail-row-{child}"), cx));
    until(&shell, cx, "the child is shown", |cx| {
        session_page(&shell, cx).read_with(cx, |p, _| p.shown() == child)
    });

    // Leave the session for its project, then come back to it.
    cx.update(|window, cx| window.click(project_id("app"), cx));
    settle(cx);
    assert!(shell.read_with(cx, |s, cx| s.main().read(cx).session_page().is_none()));
    back(cx);
    assert_eq!(selected(&shell, cx), Some(Selection::Session(lead.clone())));
    let page = session_page(&shell, cx);
    assert_eq!(
        page.read_with(cx, |p, _| p.shown().to_owned()),
        child,
        "the child that was shown"
    );
    until(&shell, cx, "the child's conversation is read", |cx| {
        !blocks(&page, cx).is_empty()
    });
}

#[gpui_kit::test]
fn back_from_the_settings_closes_them_where_the_user_was(cx: &mut TestAppContext) {
    let user = user();
    let (shell, cx, ids) = atlas_with_sessions(&user, &["Tidy the aliases"], cx);
    open_row(&shell, &ids[0], cx);
    open_settings(&shell, cx);

    // Settings is a modal over the session, no place of the history: Back closes it.
    back(cx);
    assert_eq!(
        selected(&shell, cx),
        Some(Selection::Session(ids[0].clone()))
    );
    assert!(shell.read_with(cx, |s, cx| s.main().read(cx).settings_page().is_none()));
    forward(cx);
    assert_eq!(
        selected(&shell, cx),
        Some(Selection::Session(ids[0].clone())),
        "nothing ahead"
    );
}

#[gpui_kit::test]
fn showing_a_new_page_cuts_what_was_ahead_and_the_same_page_again_adds_nothing(
    cx: &mut TestAppContext,
) {
    let user = user();
    let (shell, cx, ids) = atlas_with_sessions(&user, &["Tidy the aliases", "Fix the login"], cx);
    // The newest is listed first, so `ids[1]` is the second started.
    open_row(&shell, &ids[0], cx);
    cx.update(|window, cx| window.click(session_id(&ids[0]), cx));
    settle(cx);

    // The same session again added nothing: one step back is the project's page.
    back(cx);
    assert_eq!(
        selected(&shell, cx),
        Some(Selection::Project("atlas".into()))
    );
    // A new page cuts the session that was ahead.
    open_row(&shell, &ids[1], cx);
    forward(cx);
    assert_eq!(
        selected(&shell, cx),
        Some(Selection::Session(ids[1].clone())),
        "nothing ahead"
    );
    back(cx);
    assert_eq!(
        selected(&shell, cx),
        Some(Selection::Project("atlas".into()))
    );
}

/// Connects to the user's daemon through a relay that leaves out of every `agent.list` and
/// `agent.tree` answer the agents named in `hidden`: a session the daemon forgot, an agent that
/// left a tree.
fn forgetting(
    user: &User,
    hidden: Arc<std::sync::Mutex<std::collections::HashSet<String>>>,
) -> Connect {
    use std::collections::HashSet;
    use std::io::{BufRead, BufReader, Write};
    use std::os::unix::net::UnixStream;
    use std::sync::Mutex;
    let connect = user.connector();
    Arc::new(move || {
        let daemon = connect()?;
        let (window_side, relay_side) = UnixStream::pair()?;
        let lists: Arc<Mutex<HashSet<String>>> = Arc::default();
        let (mut to_daemon, from_window) = (daemon.try_clone()?, relay_side.try_clone()?);
        let marks = lists.clone();
        std::thread::spawn(move || {
            for line in BufReader::new(from_window).lines() {
                let Ok(line) = line else { return };
                let request: serde_json::Value = serde_json::from_str(&line).unwrap_or_default();
                if request["method"] == "agent.list" || request["method"] == "agent.tree" {
                    marks.lock().unwrap().insert(request["id"].to_string());
                }
                if writeln!(to_daemon, "{line}").is_err() {
                    return;
                }
            }
        });
        let mut to_window = relay_side;
        let hidden = hidden.clone();
        std::thread::spawn(move || {
            for line in BufReader::new(daemon).lines() {
                let Ok(line) = line else { return };
                let mut answer: serde_json::Value = serde_json::from_str(&line).unwrap_or_default();
                let mut line = line;
                if lists.lock().unwrap().remove(&answer["id"].to_string()) {
                    let hidden = hidden.lock().unwrap();
                    if let Some(agents) = answer["result"]["agents"].as_array_mut() {
                        // `agent.list` gives the agents, `agent.tree` an entry holding each.
                        agents.retain(|a| {
                            let id = a["id"].as_str().or(a["agent"]["id"].as_str());
                            !hidden.contains(id.unwrap_or_default())
                        });
                    }
                    line = answer.to_string();
                }
                if writeln!(to_window, "{line}").is_err() {
                    return;
                }
            }
        });
        Ok(window_side)
    })
}

#[gpui_kit::test]
fn a_forgotten_session_is_skipped_going_back_and_forward(cx: &mut TestAppContext) {
    let user = user();
    project(&user, "atlas");
    let first = start(&user, "atlas", None, "Tidy the aliases");
    let second = start(&user, "atlas", None, "Fix the login");
    let third = start(&user, "atlas", None, "Sessions expire too early");
    let hidden: Arc<std::sync::Mutex<std::collections::HashSet<String>>> = Arc::default();
    let (shell, cx) = window(&user, forgetting(&user, hidden.clone()), 1280., cx);
    until(&shell, cx, "the sessions are in the tree", |cx| {
        [&first, &second, &third]
            .iter()
            .all(|id| cx.update(|window, _| window.try_find(session_id(id)).is_some()))
    });
    open_row(&shell, &second, cx);
    open_row(&shell, &third, cx);

    // The daemon forgets the second one; something happening makes the window read again.
    hidden.lock().unwrap().insert(second.clone());
    send(&user, &first, "hello");
    until(&shell, cx, "the second session leaves the tree", |cx| {
        shell.read_with(cx, |s, _| s.snapshot().session(&second).is_none())
    });

    back(cx);
    assert_eq!(
        selected(&shell, cx),
        Some(Selection::Project("atlas".into())),
        "the forgotten session is skipped"
    );
    forward(cx);
    assert_eq!(
        selected(&shell, cx),
        Some(Selection::Session(third.clone())),
        "and skipped again going forward"
    );
}

#[gpui_kit::test]
fn a_removed_project_is_skipped_going_back(cx: &mut TestAppContext) {
    let user = user();
    for name in ["atlas", "bravo", "charlie"] {
        project(&user, name);
    }
    let (shell, cx) = window(&user, Arc::new(user.connector()), 1280., cx);
    open_project(&shell, "atlas", cx);
    open_project(&shell, "bravo", cx);
    open_project(&shell, "charlie", cx);

    user.call("project.remove", json!({"name": "bravo"}))
        .unwrap();
    until(&shell, cx, "bravo leaves the tree", |cx| {
        shell.read_with(cx, |s, _| s.project("bravo").is_none())
    });
    back(cx);
    assert_eq!(
        selected(&shell, cx),
        Some(Selection::Project("atlas".into()))
    );
}

#[gpui_kit::test]
fn back_with_a_dropdown_open_closes_it_and_goes_nowhere(cx: &mut TestAppContext) {
    let user = user();
    project(&user, "atlas");
    project(&user, "bravo");
    let (shell, cx) = window(&user, Arc::new(user.connector()), 1280., cx);
    open_project(&shell, "atlas", cx);
    open_composer(&shell, "bravo", cx);
    cx.update(|window, cx| window.click("agent-picker", cx));
    settle(cx);
    assert!(cx.update(|window, _| window.try_find("agent-picker-menu").is_some()));

    back(cx);
    assert!(cx.update(|window, _| window.try_find("agent-picker-menu").is_none()));
    assert_eq!(
        selected(&shell, cx),
        Some(Selection::Project("bravo".into())),
        "the button only closed the list"
    );
    // Then the dialog the list is in.
    back(cx);
    settle(cx);
    assert_eq!(
        selected(&shell, cx),
        Some(Selection::Project("bravo".into()))
    );
    back(cx);
    assert_eq!(
        selected(&shell, cx),
        Some(Selection::Project("atlas".into()))
    );
}

#[gpui_kit::test]
fn forward_with_a_modal_open_closes_it_and_goes_nowhere(cx: &mut TestAppContext) {
    let user = user();
    project(&user, "atlas");
    project(&user, "bravo");
    let (shell, cx) = window(&user, Arc::new(user.connector()), 1280., cx);
    open_project(&shell, "atlas", cx);
    open_project(&shell, "bravo", cx);
    back(cx);
    let form = shell
        .read_with(cx, |s, _| s.new_workspace_of("atlas").cloned())
        .unwrap();
    cx.update(|window, cx| window.click("new-workspace", cx));
    settle(cx);
    assert!(form.read_with(cx, |f, _| f.is_open()));

    forward(cx);
    assert!(!form.read_with(cx, |f, _| f.is_open()));
    assert_eq!(
        selected(&shell, cx),
        Some(Selection::Project("atlas".into())),
        "the button only closed the modal"
    );
    forward(cx);
    assert_eq!(
        selected(&shell, cx),
        Some(Selection::Project("bravo".into()))
    );
}

/// Whether the projects are open beside the closed list.
fn panel_is_open(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> bool {
    shell.read_with(cx, |s, cx| {
        s.sidebar().read(cx).panel_is_open(Part::Projects, cx)
    })
}

#[gpui_kit::test]
fn back_with_a_panel_of_the_closed_list_open_closes_it_and_goes_nowhere(cx: &mut TestAppContext) {
    let user = user();
    project(&user, "atlas");
    project(&user, "bravo");
    let (shell, cx) = window(&user, Arc::new(user.connector()), 700., cx);
    open_project(&shell, "atlas", cx);
    open_project(&shell, "bravo", cx);
    cx.update(|window, cx| window.click(Part::Projects.button_id(), cx));
    settle(cx);
    assert!(panel_is_open(&shell, cx));

    navigate_at(gpui_kit::NavigationDirection::Back, 500., cx);
    assert!(!panel_is_open(&shell, cx));
    assert_eq!(
        selected(&shell, cx),
        Some(Selection::Project("bravo".into()))
    );
}

/// A key press of the window's history with a list, modal or drawer open: it closes that
/// first and goes nowhere, as the mouse's buttons do.
#[gpui_kit::test]
fn alt_left_with_a_dropdown_open_closes_it_and_goes_nowhere(cx: &mut TestAppContext) {
    let user = user();
    project(&user, "atlas");
    project(&user, "bravo");
    let (shell, cx) = window(&user, Arc::new(user.connector()), 1280., cx);
    open_project(&shell, "atlas", cx);
    open_composer(&shell, "bravo", cx);
    cx.update(|window, cx| window.click("agent-picker", cx));
    settle(cx);
    assert!(cx.update(|window, _| window.try_find("agent-picker-menu").is_some()));

    cx.simulate_keystrokes("alt-left");
    settle(cx);
    assert!(cx.update(|window, _| window.try_find("agent-picker-menu").is_none()));
    assert_eq!(
        selected(&shell, cx),
        Some(Selection::Project("bravo".into())),
        "the key only closed the list"
    );
    // Then the dialog the list is in.
    cx.simulate_keystrokes("alt-left");
    settle(cx);
    assert_eq!(
        selected(&shell, cx),
        Some(Selection::Project("bravo".into()))
    );
    cx.simulate_keystrokes("alt-left");
    assert_eq!(
        selected(&shell, cx),
        Some(Selection::Project("atlas".into()))
    );
}

#[gpui_kit::test]
fn alt_right_with_a_modal_open_closes_it_and_goes_nowhere(cx: &mut TestAppContext) {
    let user = user();
    project(&user, "atlas");
    project(&user, "bravo");
    let (shell, cx) = window(&user, Arc::new(user.connector()), 1280., cx);
    open_project(&shell, "atlas", cx);
    open_project(&shell, "bravo", cx);
    back(cx);
    let form = shell
        .read_with(cx, |s, _| s.new_workspace_of("atlas").cloned())
        .unwrap();
    cx.update(|window, cx| window.click("new-workspace", cx));
    settle(cx);
    assert!(form.read_with(cx, |f, _| f.is_open()));

    cx.simulate_keystrokes("alt-right");
    assert!(!form.read_with(cx, |f, _| f.is_open()));
    assert_eq!(
        selected(&shell, cx),
        Some(Selection::Project("atlas".into())),
        "the key only closed the modal"
    );
    cx.simulate_keystrokes("alt-right");
    assert_eq!(
        selected(&shell, cx),
        Some(Selection::Project("bravo".into()))
    );
}

#[gpui_kit::test]
fn alt_left_with_a_panel_of_the_closed_list_open_closes_it_and_goes_nowhere(
    cx: &mut TestAppContext,
) {
    let user = user();
    project(&user, "atlas");
    project(&user, "bravo");
    let (shell, cx) = window(&user, Arc::new(user.connector()), 700., cx);
    open_project(&shell, "atlas", cx);
    open_project(&shell, "bravo", cx);
    cx.update(|window, cx| window.click(Part::Projects.button_id(), cx));
    settle(cx);
    assert!(panel_is_open(&shell, cx));

    cx.simulate_keystrokes("alt-left");
    assert!(!panel_is_open(&shell, cx));
    assert_eq!(
        selected(&shell, cx),
        Some(Selection::Project("bravo".into()))
    );
}

#[gpui_kit::test]
fn going_back_to_an_agent_that_left_the_tree_shows_the_conversation(cx: &mut TestAppContext) {
    let user = team_user();
    let (lead, mcp, _) = lead_in_w(&user);
    let other = start(&user, "app", None, "another task");
    let child = worker_doing(&mcp, "WRITE", "draft the notes");
    eventually("the child replied", || {
        user.call("agent.show", json!({"agent": child})).unwrap()["agent"]["state"] == "idle"
    });
    let hidden: Arc<std::sync::Mutex<std::collections::HashSet<String>>> = Arc::default();
    let (shell, cx) = window(&user, forgetting(&user, hidden.clone()), 1280., cx);
    until(&shell, cx, "the session is in the tree", |cx| {
        cx.update(|window, _| window.try_find(session_id(&lead)).is_some())
    });
    open_row(&shell, &lead, cx);
    let page = session_page(&shell, cx);
    until(&shell, cx, "the child is in the rail", |cx| {
        rail_ids(&page, cx).contains(&child)
    });
    settle(cx);
    cx.update(|window, cx| window.click(format!("rail-row-{child}"), cx));
    until(&shell, cx, "the child is shown", |cx| {
        session_page(&shell, cx).read_with(cx, |p, _| p.shown() == child)
    });

    // The child leaves the tree while the user is elsewhere, long enough for the window not to
    // keep the session's page: another session was shown since.
    cx.update(|window, cx| window.click(project_id("app"), cx));
    settle(cx);
    hidden.lock().unwrap().insert(child.clone());
    cx.update(|window, cx| window.click(session_id(&other), cx));
    until(&shell, cx, "the other session's page", |cx| {
        session_page(&shell, cx).read_with(cx, |p, _| p.id() == other)
    });
    settle(cx);
    back(cx);
    settle(cx);
    back(cx);
    assert_eq!(selected(&shell, cx), Some(Selection::Session(lead.clone())));
    let page = session_page(&shell, cx);
    until(&shell, cx, "the tree is read", |cx| {
        !page.read_with(cx, |p, _| p.tree().is_empty())
    });
    assert_eq!(
        page.read_with(cx, |p, _| p.shown().to_owned()),
        lead,
        "the session's conversation, not `agent <id>`"
    );
}

#[gpui_kit::test]
fn alt_left_with_a_menu_open_closes_it_and_goes_nowhere(cx: &mut TestAppContext) {
    let user = user();
    let (shell, cx, ids) = atlas_with_sessions(&user, &["Tidy the aliases"], cx);
    open_row(&shell, &ids[0], cx);
    cx.update(|window, cx| window.click("workspace-menu", cx));
    settle(cx);
    assert!(cx.update(|window, _| window.try_find("workspace-menu-menu").is_some()));

    cx.simulate_keystrokes("alt-left");
    settle(cx);
    assert!(cx.update(|window, _| window.try_find("workspace-menu-menu").is_none()));
    assert_eq!(
        selected(&shell, cx),
        Some(Selection::Session(ids[0].clone())),
        "the key only closed the menu"
    );
}

// Stopping, ending and resuming (#100, #109): the composer's Stop and Escape interrupt the turn
// that runs, the agent staying alive and the conversation going on; "End session" in the root's
// menu ends the tree after a confirmation that counts the agents, moves the session to its
// project's "Ended" group and puts a line in place of the composer; Resume, when the agent can,
// brings the composer back.

fn tree_states(user: &User, lead: &str) -> Vec<(String, String)> {
    user.call("agent.tree", json!({"agent": lead})).unwrap()["agents"]
        .as_array()
        .unwrap()
        .iter()
        .map(|entry| {
            (
                entry["agent"]["id"].as_str().unwrap().to_owned(),
                entry["agent"]["state"].as_str().unwrap().to_owned(),
            )
        })
        .collect()
}

/// A lead with two workers kept mid-turn, and the window on its session.
fn lead_with_two_workers<'a>(
    user: &User,
    cx: &'a mut TestAppContext,
) -> (String, Entity<Shell>, &'a mut VisualTestContext) {
    let (lead, mcp, _) = lead_in_w(user);
    worker(user, &mcp, "first");
    worker(user, &mcp, "second");
    let (shell, cx) = open_session(user, &lead, 1280., cx);
    let page = session_page(&shell, cx);
    until(&shell, cx, "the rail shows the three agents", |cx| {
        rail_ids(&page, cx).len() == 3
    });
    settle(cx);
    (lead, shell, cx)
}

/// The sessions a place of the left tree lists.
fn listed_in(shell: &Entity<Shell>, place: Place, cx: &mut VisualTestContext) -> Vec<String> {
    shell.read_with(cx, |s, cx| {
        s.sessions_in("app", cx)
            .iter()
            .filter(|row| row.read(cx).place() == &place)
            .map(|row| row.read(cx).id().to_owned())
            .collect()
    })
}

/// The sessions the "Ended" group of `app` lists, and whether it is open.
fn ended_in_app(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> (Vec<String>, bool) {
    shell.read_with(cx, |s, cx| {
        s.ended()
            .map(|node| {
                let node = node.read(cx);
                let ids = node
                    .sessions(cx)
                    .iter()
                    .map(|row| row.read(cx).id().to_owned())
                    .collect();
                (ids, node.is_open())
            })
            .unwrap_or_default()
    })
}

/// Opens an ended session from its project's "Ended" group, as a user would.
fn open_ended<'a>(
    user: &User,
    lead: &str,
    cx: &'a mut TestAppContext,
) -> (Entity<Shell>, &'a mut VisualTestContext) {
    let (shell, cx) = window(user, Arc::new(user.connector()), 1280., cx);
    until(&shell, cx, "the Ended group is in the tree", |cx| {
        cx.update(|window, _| window.try_find("ended").is_some())
    });
    cx.update(|window, cx| window.click("ended", cx));
    settle(cx);
    cx.update(|window, cx| window.click(session_id(lead), cx));
    until(
        &shell,
        cx,
        "the ended session's page, its process gone",
        |cx| {
            session_page(&shell, cx).read_with(cx, |page, cx| {
                !page.conversation().read(cx).rows().is_empty()
                    && page.tree().first().is_some_and(|root| !root.stopping)
            })
        },
    );
    settle(cx);
    (shell, cx)
}

#[gpui_kit::test]
fn stop_during_a_turn_cancels_it_and_the_next_message_is_taken(cx: &mut TestAppContext) {
    let user = team_user();
    let (lead, _mcp, _) = lead_in_w(&user);
    let (shell, cx) = open_session(&user, &lead, 1280., cx);
    let reply = shell
        .read_with(cx, |s, _| s.reply_of(&lead).cloned())
        .unwrap();
    settle(cx);
    cx.update(|window, _| {
        assert!(
            window.try_find("session-stop").is_none(),
            "nothing on the page ends the agent but End session"
        )
    });

    send(&user, &lead, "HANG");
    until(&shell, cx, "the turn runs", |cx| {
        reply.read_with(cx, |r, _| r.is_running())
    });
    // Stop fades in, in Send's place.
    settle(cx);
    cx.update(|window, _| assert!(window.try_find("reply-stop").is_some(), "Stop is offered"));
    cx.update(|window, _| {
        assert!(
            window
                .within("reply-stop")
                .try_find(flottille_window::glyphs::STOP.glyph_id())
                .is_some(),
            "the composer's Stop draws the filled square"
        )
    });
    cx.update(|window, cx| window.click("reply-stop", cx));
    until(&shell, cx, "the turn ends", |cx| {
        !reply.read_with(cx, |r, _| r.is_running())
    });
    settle(cx);

    cx.update(|window, cx| window.click("reply-field", cx));
    cx.simulate_input("go on with the plan");
    cx.simulate_keystrokes("enter");
    until(&shell, cx, "the daemon took the message", |cx| {
        reply.read_with(cx, |r, cx| {
            !r.is_sending() && r.field().read(cx).value().is_empty()
        })
    });
    assert_eq!(
        toasts(&shell, cx),
        Vec::<String>::new(),
        "nothing was refused"
    );
    eventually("the message is played as a new turn", || {
        user.received_requests("session/prompt")
            .iter()
            .filter_map(|p| p["params"]["prompt"][0]["text"].as_str().map(str::to_owned))
            .any(|text| text.contains("go on with the plan"))
    });
    let agent = user.call("agent.show", json!({"agent": lead})).unwrap();
    assert_ne!(agent["agent"]["state"], "ended", "the agent stays");
}

#[gpui_kit::test]
fn end_session_asks_ends_the_tree_moves_it_to_ended_and_replaces_the_composer(
    cx: &mut TestAppContext,
) {
    let user = team_user();
    let (lead, shell, cx) = lead_with_two_workers(&user, cx);
    let page = session_page(&shell, cx);
    assert_eq!(page.read_with(cx, |p, _| p.end_question()), None);
    assert_eq!(
        listed_in(&shell, Some("w".into()), cx),
        std::slice::from_ref(&lead)
    );

    common::open_rail_menu(cx);
    settle(cx);
    cx.update(|window, cx| window.click("rail-agent-end", cx));
    settle(cx);
    let asked = page.read_with(cx, |p, _| p.end_question()).unwrap();
    assert!(asked.contains("3 agents"), "{asked}");
    cx.update(|window, _| assert!(window.find("session-end-confirm").visible()));

    // Cancel ends nothing.
    cx.update(|window, cx| window.click("session-end-modal-cancel", cx));
    settle(cx);
    assert_eq!(page.read_with(cx, |p, _| p.end_question()), None);
    assert!(
        tree_states(&user, &lead).iter().all(|(_, s)| s != "ended"),
        "nothing ended"
    );

    // Confirmed: the root and its children end.
    common::open_rail_menu(cx);
    settle(cx);
    cx.update(|window, cx| window.click("rail-agent-end", cx));
    settle(cx);
    cx.update(|window, cx| window.click("session-end-confirm", cx));
    until(&shell, cx, "the tree ended", |cx| {
        page.read_with(cx, |p, cx| {
            p.tree().len() == 3
                && p.tree()
                    .iter()
                    .all(|a| p.state(&a.id, cx) == Some(AgentState::Stopped))
        })
    });
    let states = tree_states(&user, &lead);
    assert!(states.iter().all(|(_, s)| s == "ended"), "{states:?}");

    // A line in place of the composer, with Resume: the fake agent resumes its sessions.
    settle(cx);
    assert_eq!(
        page.read_with(cx, |p, _| p.ended_line()),
        Some(("This session ended: stopped by you.".to_owned(), true))
    );
    cx.update(|window, _| {
        assert!(window.try_find("session-ended").is_some());
        assert!(window.try_find("session-resume").is_some());
        assert!(window.try_find("reply-field").is_none(), "no composer");
    });
    assert!(
        !common::rail_menu_offered(cx),
        "an ended session has nothing to end"
    );

    // It left its place's list for its project's "Ended" group, folded, and opens from there.
    until(&shell, cx, "the session moved to Ended", |cx| {
        listed_in(&shell, Some("w".into()), cx).is_empty()
            && ended_in_app(&shell, cx).0 == [lead.clone()]
    });
    assert!(!ended_in_app(&shell, cx).1, "the group is folded");
    settle(cx);
    cx.update(|window, cx| window.click("ended", cx));
    settle(cx);
    assert!(ended_in_app(&shell, cx).1);
    cx.update(|window, _| assert!(window.find(session_id(&lead)).visible()));
}

#[gpui_kit::test]
fn resume_on_an_ended_session_brings_the_composer_back_and_a_message_is_answered(
    cx: &mut TestAppContext,
) {
    let user = team_user();
    let (lead, _mcp, _) = lead_in_w(&user);
    user.call("agent.stop", json!({"agent": lead})).unwrap();
    let (shell, cx) = open_ended(&user, &lead, cx);
    cx.update(|window, _| assert!(window.try_find("reply-field").is_none()));

    cx.update(|window, cx| window.click("session-resume", cx));
    until(&shell, cx, "the composer is back", |cx| {
        cx.update(|window, _| {
            window.try_find("reply-field").is_some() && window.try_find("session-ended").is_none()
        })
    });
    settle(cx);
    cx.update(|window, cx| window.click("reply-field", cx));
    cx.simulate_input("carry on");
    cx.simulate_keystrokes("enter");
    let reply = shell
        .read_with(cx, |s, _| s.reply_of(&lead).cloned())
        .unwrap();
    until(&shell, cx, "the daemon took the message", |cx| {
        reply.read_with(cx, |r, cx| {
            !r.is_sending() && r.field().read(cx).value().is_empty()
        })
    });
    assert_eq!(
        toasts(&shell, cx),
        Vec::<String>::new(),
        "nothing was refused"
    );
    eventually("the message is answered on the same session", || {
        let shown = user.call("agent.show", json!({"agent": lead})).unwrap();
        shown["agent"]["state"] == "idle"
            && shown["events"]
                .as_array()
                .unwrap()
                .iter()
                .any(|e| e["name"] == "agent.started" && e["data"]["opened"] == "resumed")
            && shown["events"].as_array().unwrap().last().unwrap()["name"] == "agent.turn_ended"
    });
    let native =
        user.call("agent.show", json!({"agent": lead})).unwrap()["agent"]["native_id"].clone();
    let resumes = user.received_requests("session/resume");
    assert_eq!(resumes.len(), 1);
    assert_eq!(resumes[0]["params"]["sessionId"], native);
    until(&shell, cx, "the session is back in its place", |cx| {
        listed_in(&shell, Some("w".into()), cx) == [lead.clone()]
            && ended_in_app(&shell, cx).0.is_empty()
    });
}

#[gpui_kit::test]
fn no_resume_when_the_agent_can_neither_resume_nor_load(cx: &mut TestAppContext) {
    let user = team_user();
    user.fake_script(json!({"resume": false, "load": false}));
    let (lead, _mcp, _) = lead_in_w(&user);
    user.call("agent.stop", json!({"agent": lead})).unwrap();

    let (shell, cx) = open_ended(&user, &lead, cx);

    let page = session_page(&shell, cx);
    assert_eq!(
        page.read_with(cx, |p, _| p.ended_line()),
        Some(("This session ended: stopped by you.".to_owned(), false))
    );
    cx.update(|window, _| {
        assert!(window.try_find("session-ended").is_some());
        assert!(window.try_find("session-resume").is_none());
        assert!(window.try_find("reply-field").is_none());
    });
}

fn the_composer_is_back(shell: &Entity<Shell>, cx: &mut VisualTestContext) {
    until(shell, cx, "the composer is back", |cx| {
        cx.update(|window, _| {
            window.try_find("reply-field").is_some() && window.try_find("session-ended").is_none()
        })
    });
}

#[gpui_kit::test]
fn a_refused_resume_s_error_goes_when_the_session_is_resumed_and_stays_gone_at_its_next_end(
    cx: &mut TestAppContext,
) {
    let user = team_user();
    let (lead, _mcp, _) = lead_in_w(&user);
    user.call("agent.stop", json!({"agent": lead})).unwrap();
    let (shell, cx) = open_ended(&user, &lead, cx);
    let page = session_page(&shell, cx);
    // Taken, Resume stays disabled until the tree shows the root going again.
    page.update(cx, |p, cx| p.resumed(None, cx));
    assert!(!page.read_with(cx, |p, _| p.can_resume()));
    page.update(cx, |p, cx| {
        p.resumed(Some("refused: it is still stopping".into()), cx)
    });
    settle(cx);
    assert!(
        page.read_with(cx, |p, _| p.can_resume()),
        "refused, it can be asked again"
    );
    cx.update(|window, _| assert!(window.try_find("session-resume-error").is_some()));

    // Resumed from elsewhere (the command line), then ended again.
    user.resume(&lead);
    the_composer_is_back(&shell, cx);
    assert_eq!(
        page.read_with(cx, |p, _| p.resume_error().map(str::to_owned)),
        None
    );
    user.call("agent.stop", json!({"agent": lead})).unwrap();
    until(&shell, cx, "the session ended again", |cx| {
        cx.update(|window, _| window.try_find("session-ended").is_some())
    });

    assert_eq!(
        page.read_with(cx, |p, _| p.resume_error().map(str::to_owned)),
        None
    );
    cx.update(|window, _| assert!(window.try_find("session-resume-error").is_none()));
}

#[gpui_kit::test]
fn resume_waits_for_the_ended_process_to_be_gone(cx: &mut TestAppContext) {
    // An agent slow to stop: deaf to SIGTERM and running on once its input closes, it is killed
    // 2 s after the stop.
    let user = team_user();
    let slow = user.path("slow-agent");
    std::fs::write(
        &slow,
        format!(
            "#!/bin/sh\ntrap '' TERM\nexec '{}' \"$@\"\n",
            common::fake_agent().display()
        ),
    )
    .unwrap();
    std::fs::set_permissions(&slow, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
    let user = user.with_env("FLOTTILLE_AGENT_COMMAND", slow.to_str().unwrap());
    user.fake_script(json!({"linger": true}));
    let (lead, _mcp, _) = lead_in_w(&user);
    let (shell, cx) = open_session(&user, &lead, 1280., cx);
    let page = session_page(&shell, cx);

    user.call("agent.stop", json!({"agent": lead})).unwrap();
    until(
        &shell,
        cx,
        "the session ended, its process stopping",
        |cx| {
            page.read_with(cx, |p, _| {
                p.ended_line().is_some() && p.tree().first().is_some_and(|root| root.stopping)
            })
        },
    );
    settle(cx);
    cx.update(|window, _| assert!(window.find("session-resume").visible()));
    assert!(!page.read_with(cx, |p, _| p.can_resume()), "disabled");

    until(&shell, cx, "its process is gone", |cx| {
        page.read_with(cx, |p, _| p.can_resume())
    });
    settle(cx);
    cx.update(|window, cx| window.click("session-resume", cx));
    the_composer_is_back(&shell, cx);
}

#[gpui_kit::test]
fn the_conversation_says_the_session_ended_then_was_resumed(cx: &mut TestAppContext) {
    let user = team_user();
    let (lead, _mcp, _) = lead_in_w(&user);
    user.call("agent.stop", json!({"agent": lead})).unwrap();
    let (shell, cx) = open_ended(&user, &lead, cx);
    let page = session_page(&shell, cx);

    cx.update(|window, cx| window.click("session-resume", cx));
    the_composer_is_back(&shell, cx);

    until(&shell, cx, "the resumed notice", |cx| {
        let kinds: Vec<String> = blocks(&page, cx)
            .iter()
            .filter_map(|block| match block {
                Block::Notice { kind, .. } => Some(kind.clone()),
                _ => None,
            })
            .collect();
        kinds.ends_with(&["ended".to_owned(), "resumed".to_owned()])
    });
}

#[gpui_kit::test]
fn a_sub_agent_has_no_stop_of_its_own(cx: &mut TestAppContext) {
    let user = team_user();
    let (_lead, shell, cx) = lead_with_two_workers(&user, cx);
    let page = session_page(&shell, cx);
    let worker = rail_ids(&page, cx)[1].clone();
    cx.update(|window, cx| window.click(format!("rail-row-{worker}"), cx));
    settle(cx);
    cx.update(|window, _| {
        assert!(
            window
                .try_find(format!("rail-agent-menu-{worker}"))
                .is_none()
                && window.try_find("reply-stop").is_none(),
            "only the root is stopped, and the daemon refuses a child"
        )
    });
}

#[gpui_kit::test]
fn stop_and_escape_cancel_the_turn_that_runs_and_the_agent_stays_alive(cx: &mut TestAppContext) {
    let user = team_user();
    let (lead, _mcp, _) = lead_in_w(&user);
    let (shell, cx) = open_session(&user, &lead, 1280., cx);
    let reply = shell
        .read_with(cx, |s, _| s.reply_of(&lead).cloned())
        .unwrap();
    settle(cx);
    cx.update(|window, _| {
        assert!(
            window.try_find("reply-stop").is_none(),
            "no Stop while no turn runs"
        )
    });
    let cancels = |user: &User| user.received_requests("session/cancel").len();

    // Escape with no turn running does nothing.
    cx.update(|window, cx| window.click("reply-field", cx));
    cx.simulate_keystrokes("escape");
    settle(cx);
    assert_eq!(cancels(&user), 0);

    // The Stop button.
    send(&user, &lead, "HANG");
    until(&shell, cx, "the turn runs", |cx| {
        reply.read_with(cx, |r, _| r.is_running())
    });
    // Stop fades in, in Send's place.
    settle(cx);
    cx.update(|window, _| {
        assert!(
            window.try_find("reply-stop").is_some(),
            "the composer offers Stop"
        )
    });
    cx.update(|window, cx| window.click("reply-stop", cx));
    until(&shell, cx, "the turn ends", |cx| {
        !reply.read_with(cx, |r, _| r.is_running())
    });
    assert_eq!(cancels(&user), 1);
    let agent = user.call("agent.show", json!({"agent": lead})).unwrap();
    assert_eq!(agent["agent"]["state"], "idle", "the agent stays alive");

    // Escape in the composer.
    send(&user, &lead, "HANG");
    until(&shell, cx, "the second turn runs", |cx| {
        reply.read_with(cx, |r, _| r.is_running())
    });
    cx.update(|window, cx| window.click("reply-field", cx));
    cx.simulate_keystrokes("escape");
    until(&shell, cx, "the second turn ends", |cx| {
        !reply.read_with(cx, |r, _| r.is_running())
    });
    assert_eq!(cancels(&user), 2);
    let agent = user.call("agent.show", json!({"agent": lead})).unwrap();
    assert_eq!(agent["agent"]["state"], "idle");
    settle(cx);
    cx.update(|window, _| assert!(window.try_find("reply-stop").is_none()));
}

// The WORKSPACE section names each repository's forge as the daemon reads it.

#[gpui_kit::test]
fn the_workspace_section_has_no_line_for_a_repository_with_its_forge(cx: &mut TestAppContext) {
    let user = team_user().with_fake_gh();
    let (lead, _mcp, _) = lead_in_w(&user);
    user.git(
        &user.path("work/app"),
        &["remote", "set-url", "origin", "git@github.com:acme/app.git"],
    );
    declare_on_github(&user);
    let (shell, cx) = open_session(&user, &lead, 1280., cx);
    let page = session_page(&shell, cx);
    until(&shell, cx, "the forge in the rail", |cx| {
        page.read_with(cx, |p, cx| {
            p.rail()
                .read(cx)
                .place()
                .is_some_and(|p| !p.forges.is_empty())
        })
    });
    let forges = page.read_with(cx, |p, cx| {
        p.rail().read(cx).place().unwrap().forges.clone()
    });
    assert_eq!(forges, [(".".to_owned(), "github · acme/app".to_owned())]);
    settle(cx);
    // The forge is the project's setting: the workspace section has no line for it.
    cx.update(|window, _| assert!(window.try_find("rail-no-forge").is_none()));
}

#[gpui_kit::test]
fn a_repository_with_no_forge_says_why_in_the_workspace_section(cx: &mut TestAppContext) {
    let user = team_user();
    let (lead, _mcp, _) = lead_in_w(&user);
    let (shell, cx) = open_session(&user, &lead, 1280., cx);
    let page = session_page(&shell, cx);
    until(&shell, cx, "the forge in the rail", |cx| {
        page.read_with(cx, |p, cx| {
            p.rail()
                .read(cx)
                .place()
                .is_some_and(|p| !p.forges.is_empty())
        })
    });
    let forges = page.read_with(cx, |p, cx| {
        p.rail().read(cx).place().unwrap().forges.clone()
    });
    assert_eq!(
        forges,
        [(
            ".".to_owned(),
            "no forge set for this repository: choose it in the project's Settings (the \
             window), or write its `forge` in the project's file; Flottille never guesses it"
                .to_owned()
        )]
    );
    settle(cx);
    assert_eq!(
        text_of("rail-no-forge", cx).as_deref(),
        Some("No forge set for app: choose it in the project's Settings")
    );
}

// ── Commands and skills in the project's settings (#127) ──────────────────────────────────────

/// The project's settings open in a window tall enough to show a section whole, on the tab of
/// the section `tab`.
fn sections_of(shell: &Entity<Shell>, project: &str, tab: &str, cx: &mut VisualTestContext) {
    cx.simulate_resize(size(px(1280.), px(3200.)));
    open_project_settings(shell, project, cx);
    choose_tab(tab, cx);
}

fn commands_section(
    shell: &Entity<Shell>,
    cx: &mut VisualTestContext,
) -> Entity<flottille_window::commands::CommandsSection> {
    settings_of(shell, cx)
        .expect("the project's settings")
        .read_with(cx, |page, _| page.commands().clone())
}

fn skills_section(
    shell: &Entity<Shell>,
    cx: &mut VisualTestContext,
) -> Entity<flottille_window::skills::SkillsSection> {
    settings_of(shell, cx)
        .expect("the project's settings")
        .read_with(cx, |page, _| page.skills().clone())
}

fn commands_listed(
    shell: &Entity<Shell>,
    cx: &mut VisualTestContext,
) -> Vec<flottille_window::commands::CommandInfo> {
    commands_section(shell, cx).read_with(cx, |section, _| {
        section.commands().unwrap_or_default().to_vec()
    })
}

fn skills_listed(
    shell: &Entity<Shell>,
    cx: &mut VisualTestContext,
) -> Vec<flottille_window::skills::SkillInfo> {
    skills_section(shell, cx).read_with(cx, |section, _| {
        section.skills().unwrap_or_default().to_vec()
    })
}

fn text_of(id: &str, cx: &mut VisualTestContext) -> Option<String> {
    let id = id.to_owned();
    cx.update(|window, _| {
        window
            .try_find(id)
            .and_then(|found| found.label().map(str::to_owned))
    })
}

/// How many agents the daemon has, started or not.
fn agents_started(user: &User) -> usize {
    user.call("agent.list", json!({})).unwrap()["agents"]
        .as_array()
        .unwrap()
        .len()
}

#[gpui_kit::test]
fn a_command_added_from_a_template_appears_in_the_project_s_settings(cx: &mut TestAppContext) {
    let user = user();
    project(&user, "atlas");
    let (shell, cx) = window(&user, Arc::new(user.connector()), 1280., cx);
    sections_of(&shell, "atlas", "commands", cx);
    until(&shell, cx, "the empty list is shown", |cx| {
        cx.update(|window, _| window.try_find("no-commands").is_some())
    });

    cx.update(|window, cx| window.click("add-command", cx));
    settle(cx);
    cx.update(|window, _| {
        for template in ["open-prs", "merge-stack", "close"] {
            assert!(window.find(format!("template-{template}")).visible());
        }
        assert!(window.find("blank-command").visible());
    });
    cx.update(|window, cx| window.click("template-open-prs", cx));
    until(&shell, cx, "the command is listed", |cx| {
        !commands_listed(&shell, cx).is_empty()
    });
    settle(cx);

    let listed = commands_listed(&shell, cx);
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].name, "open-prs");
    assert!(
        text_of("command-open-prs-line", cx)
            .unwrap()
            .contains("pull requests")
    );
    // The daemon wrote it into the project's file, as the command line does.
    assert!(
        std::fs::read_to_string(user.project_file("atlas"))
            .unwrap()
            .contains("[commands.open-prs]")
    );
}

#[gpui_kit::test]
fn a_blank_command_is_written_from_the_form_and_a_refusal_says_why(cx: &mut TestAppContext) {
    let user = user();
    project(&user, "atlas");
    let (shell, cx) = window(&user, Arc::new(user.connector()), 1280., cx);
    sections_of(&shell, "atlas", "commands", cx);
    let section = commands_section(&shell, cx);

    cx.update(|window, cx| window.click("add-command", cx));
    settle(cx);
    cx.update(|window, cx| window.click("blank-command", cx));
    settle(cx);
    // Nothing typed: the daemon refuses and the form says why, staying open.
    cx.update(|window, cx| window.click("save-command", cx));
    until(&shell, cx, "the refusal is shown", |cx| {
        section.read_with(cx, |s, _| s.form_error().is_some())
    });
    assert!(section.read_with(cx, |s, _| s.is_open()));

    cx.simulate_input("tidy");
    let description = section.read_with(cx, |s, _| s.description_field().unwrap().clone());
    cx.update(|window, cx| {
        description.update(cx, |f, cx| f.set_value("Tidy the branch", window, cx))
    });
    let instructions = section.read_with(cx, |s, _| s.instructions_field().unwrap().clone());
    cx.update(|window, cx| {
        instructions.update(cx, |f, cx| f.set_value("Remove the dead code.", window, cx))
    });
    cx.update(|window, cx| window.click("save-command", cx));
    until(&shell, cx, "the command is listed", |cx| {
        !commands_listed(&shell, cx).is_empty()
    });

    let listed = commands_listed(&shell, cx);
    assert_eq!(listed[0].name, "tidy");
    assert_eq!(listed[0].description, "Tidy the branch");
    assert!(
        !section.read_with(cx, |s, _| s.is_open()),
        "the modal closed"
    );
}

#[gpui_kit::test]
fn editing_a_command_in_the_modal_writes_the_project_s_file_and_a_removal_asks_twice(
    cx: &mut TestAppContext,
) {
    let user = user();
    project(&user, "atlas");
    user.call(
        "command.add",
        json!({"project": "atlas", "template": "close"}),
    )
    .unwrap();
    let (shell, cx) = window(&user, Arc::new(user.connector()), 1280., cx);
    sections_of(&shell, "atlas", "commands", cx);
    until(&shell, cx, "the command is listed", |cx| {
        !commands_listed(&shell, cx).is_empty()
    });
    settle(cx);

    // The row's "⋯" holds Edit.
    cx.update(|window, cx| window.click("command-more-close", cx));
    settle(cx);
    cx.update(|window, cx| window.click("edit-command-close", cx));
    let section = commands_section(&shell, cx);
    until(&shell, cx, "the form is open on it", |cx| {
        section.read_with(cx, |s, _| s.is_open() && s.description_field().is_some())
    });
    settle(cx);
    let description = section.read_with(cx, |s, _| s.description_field().unwrap().clone());
    cx.update(|window, cx| description.update(cx, |f, cx| f.set_value("Close it all", window, cx)));
    cx.update(|window, cx| window.click("save-command", cx));
    until(&shell, cx, "the file says so", |_| {
        std::fs::read_to_string(user.project_file("atlas"))
            .unwrap()
            .contains("description = \"Close it all\"")
    });
    until(&shell, cx, "the list follows", |cx| {
        commands_listed(&shell, cx)
            .first()
            .is_some_and(|c| c.description == "Close it all")
    });
    settle(cx);

    // A removal needs a second click.
    cx.update(|window, cx| window.click("command-more-close", cx));
    settle(cx);
    cx.update(|window, cx| window.click("remove-command-close", cx));
    settle(cx);
    assert!(
        std::fs::read_to_string(user.project_file("atlas"))
            .unwrap()
            .contains("[commands.close]")
    );
    cx.update(|window, cx| window.click("command-removal-action", cx));
    until(&shell, cx, "the list is empty", |cx| {
        commands_listed(&shell, cx).is_empty()
    });
    assert!(
        !std::fs::read_to_string(user.project_file("atlas"))
            .unwrap()
            .contains("commands.close")
    );
}

/// A project with a ready workspace `login` and the commands `open-prs` and `close`.
fn user_with_commands() -> User {
    let user = user();
    project(&user, "atlas");
    workspace(&user, "atlas", "login");
    for template in ["open-prs", "close"] {
        user.call(
            "command.add",
            json!({"project": "atlas", "template": template}),
        )
        .unwrap();
    }
    user
}

/// The reply of the session open now.
fn reply_open(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> Entity<Reply> {
    let page = session_page(shell, cx);
    page.read_with(cx, |page, _| page.reply().cloned())
        .expect("the session's composer")
}

/// The labels of the chips in the reply's text, in order.
fn chips_of(reply: &Entity<Reply>, cx: &mut VisualTestContext) -> Vec<String> {
    reply.read_with(cx, |r, cx| {
        r.tokens()
            .read(cx)
            .value(cx)
            .into_iter()
            .filter_map(|piece| match piece {
                gpui_design_system::Piece::Token(token) => Some(token.look.label.to_string()),
                gpui_design_system::Piece::Text(_) => None,
            })
            .collect()
    })
}

/// The names the `/` list offers now.
fn slash_offered(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> Vec<String> {
    let reply = reply_open(shell, cx);
    reply.read_with(cx, |reply, _| {
        reply
            .slash_entries()
            .into_iter()
            .map(|(name, _)| name)
            .collect()
    })
}

/// What the session's root was sent, in order.
fn prompts(user: &User) -> Vec<String> {
    user.received_requests("session/prompt")
        .iter()
        .filter_map(|p| p["params"]["prompt"][0]["text"].as_str().map(str::to_owned))
        .collect()
}

#[gpui_kit::test]
fn slash_lists_the_commands_and_filters_them_as_the_user_types(cx: &mut TestAppContext) {
    let user = user_with_commands();
    let lead = start(&user, "atlas", Some("login"), "Fix the login");
    let (shell, cx) = open_session(&user, &lead, 1280., cx);
    settle(cx);

    cx.update(|window, cx| window.click("reply-field", cx));
    cx.simulate_input("/");
    until(&shell, cx, "the list offers the commands", |cx| {
        slash_offered(&shell, cx).len() == 3
    });
    settle(cx);
    assert_eq!(
        slash_offered(&shell, cx),
        ["close", "open-prs", "reload-tools"]
    );
    let reply = reply_open(&shell, cx);
    let entries = reply.read_with(cx, |r, _| r.slash_entries());
    assert!(
        entries[1].1.contains("pull requests"),
        "each with its description: {entries:?}"
    );
    cx.update(|window, _| {
        assert!(window.find("slash-list").visible());
        assert!(window.find("slash-open-prs").visible());
        assert!(window.find("slash-close").visible());
    });

    cx.simulate_input("op");
    settle(cx);
    assert_eq!(slash_offered(&shell, cx), ["open-prs"]);
    cx.update(|window, _| assert!(window.try_find("slash-close").is_none()));

    // Escape closes it; the text stays.
    cx.simulate_keystrokes("escape");
    settle(cx);
    cx.update(|window, _| assert!(window.try_find("slash-list").is_none()));
    assert_eq!(
        reply.read_with(cx, |r, cx| r.field().read(cx).value().to_string()),
        "/op"
    );
}

/// The height of the `/` list's frame, once a frame is drawn; `None` when it is not drawn at all.
fn slash_height(cx: &mut VisualTestContext) -> Option<f32> {
    cx.update(|window, cx| {
        window.render_frame(cx);
        let frame = window.try_find("slash-panel")?;
        Some(f32::from(frame.bounds().size.height))
    })
}

#[gpui_kit::test]
fn the_command_menu_unfolds_when_slash_is_typed_and_folds_away_when_closed(
    cx: &mut TestAppContext,
) {
    let user = user_with_commands();
    let lead = start(&user, "atlas", Some("login"), "Fix the login");
    let (shell, cx) = open_session(&user, &lead, 1280., cx);
    settle(cx);

    cx.update(|window, cx| window.click("reply-field", cx));
    cx.simulate_input("/");
    until(&shell, cx, "the list offers the commands", |cx| {
        slash_offered(&shell, cx).len() == 3
    });
    let first = slash_height(cx).expect("drawn from the first frame");
    run_for(Duration::from_millis(60), cx);
    let part_way = slash_height(cx).unwrap();
    run_for(Duration::from_millis(600), cx);
    let open = slash_height(cx).unwrap();
    assert!(
        first < part_way && part_way < open,
        "it unfolds: {first} then {part_way} then {open}"
    );
    assert_eq!(pending_frames(cx), 0, "nothing is redrawn at rest");

    // Escape: it folds away, still drawn part way, gone once the fold ended.
    cx.simulate_keystrokes("escape");
    run_for(Duration::from_millis(60), cx);
    let leaving = slash_height(cx).expect("still drawn, leaving");
    assert!(
        leaving < open && leaving > 0.,
        "it folds: {leaving} of {open}"
    );
    run_for(Duration::from_millis(600), cx);
    assert_eq!(slash_height(cx), None, "gone once the fold ended");
    assert_eq!(pending_frames(cx), 0, "nothing is redrawn at rest");
}

#[gpui_kit::test]
fn the_command_menu_s_height_follows_its_rows_smoothly(cx: &mut TestAppContext) {
    let user = user_with_commands();
    let lead = start(&user, "atlas", Some("login"), "Fix the login");
    let (shell, cx) = open_session(&user, &lead, 1280., cx);
    settle(cx);

    cx.update(|window, cx| window.click("reply-field", cx));
    cx.simulate_input("/");
    until(&shell, cx, "the list offers the commands", |cx| {
        slash_offered(&shell, cx).len() == 3
    });
    run_for(Duration::from_millis(600), cx);
    let two = slash_height(cx).unwrap();

    // A row that no longer matches folds away: the height goes down by steps of a frame.
    cx.simulate_input("op");
    run_for(Duration::from_millis(60), cx);
    let part_way = slash_height(cx).unwrap();
    cx.update(|window, _| {
        assert!(
            window.try_find("slash-close").is_some(),
            "the row that left is still drawn, folding"
        )
    });
    run_for(Duration::from_millis(600), cx);
    let one = slash_height(cx).unwrap();
    assert!(
        one < part_way && part_way < two,
        "it shrinks: {two} then {part_way} then {one}"
    );
    cx.update(|window, _| assert!(window.try_find("slash-close").is_none()));
    assert_eq!(pending_frames(cx), 0, "nothing is redrawn at rest");

    // A row that comes back unfolds.
    cx.simulate_keystrokes("backspace backspace");
    run_for(Duration::from_millis(60), cx);
    let growing = slash_height(cx).unwrap();
    run_for(Duration::from_millis(600), cx);
    let again = slash_height(cx).unwrap();
    assert!(
        one < growing && growing < again,
        "it grows: {one} then {growing} then {again}"
    );
    assert_eq!(pending_frames(cx), 0, "nothing is redrawn at rest");
}

#[gpui_kit::test]
fn the_highlight_moves_with_a_fade(cx: &mut TestAppContext) {
    let user = user_with_commands();
    let lead = start(&user, "atlas", Some("login"), "Fix the login");
    let (shell, cx) = open_session(&user, &lead, 1280., cx);
    settle(cx);

    cx.update(|window, cx| window.click("reply-field", cx));
    cx.simulate_input("/");
    until(&shell, cx, "the list offers the commands", |cx| {
        slash_offered(&shell, cx).len() == 3
    });
    run_for(Duration::from_millis(600), cx);
    assert_eq!(pending_frames(cx), 0, "nothing is redrawn at rest");

    // The arrow moves the highlight: its fill is on its way, not there at once.
    cx.simulate_keystrokes("down");
    assert!(
        cx.update(|window, cx| {
            window.render_frame(cx);
            window.simulate_next_frame(cx)
        }) > 0,
        "the fill moves over a few frames"
    );
    run_for(Duration::from_millis(600), cx);
    assert_eq!(pending_frames(cx), 0, "nothing is redrawn at rest");
}

#[gpui_kit::test]
fn picking_a_command_with_slash_puts_its_name_in_the_field_and_sends_nothing(
    cx: &mut TestAppContext,
) {
    let user = user_with_commands();
    let lead = start(&user, "atlas", Some("login"), "Fix the login");
    let (shell, cx) = open_session(&user, &lead, 1280., cx);
    settle(cx);
    let before = agents_started(&user);
    let sent = prompts(&user).len();

    cx.update(|window, cx| window.click("reply-field", cx));
    cx.simulate_input("/");
    until(&shell, cx, "the list offers the commands", |cx| {
        slash_offered(&shell, cx).len() == 3
    });
    // The keyboard picks: down to the second, Enter.
    cx.simulate_keystrokes("down");
    cx.simulate_keystrokes("enter");
    settle(cx);
    let reply = reply_open(&shell, cx);
    assert_eq!(
        reply.read_with(cx, |r, cx| r.field().read(cx).value().to_string()),
        "/open-prs ",
        "the name waits for what the command is about"
    );
    cx.update(|window, _| assert!(window.try_find("slash-list").is_none()));
    assert_eq!(prompts(&user).len(), sent, "nothing was sent to the lead");
    assert_eq!(agents_started(&user), before, "nothing started");

    // A click on an entry picks it too.
    reply.update_in(cx, |r, window, cx| {
        r.field()
            .clone()
            .update(cx, |f, cx| f.set_value("", window, cx));
        r.typed("", cx);
    });
    cx.simulate_input("/");
    until(&shell, cx, "the list is back", |cx| {
        slash_offered(&shell, cx).len() == 3
    });
    settle(cx);
    cx.update(|window, cx| window.click("slash-close", cx));
    settle(cx);
    assert_eq!(
        reply.read_with(cx, |r, cx| r.field().read(cx).value().to_string()),
        "/close "
    );
    assert_eq!(prompts(&user).len(), sent);
}

#[gpui_kit::test]
fn slash_name_sends_the_instructions_with_the_trailing_text(cx: &mut TestAppContext) {
    let user = user_with_commands();
    let instructions = user
        .call("command.show", json!({"project": "atlas", "name": "close"}))
        .unwrap()["instructions"]
        .as_str()
        .unwrap()
        .trim()
        .to_owned();
    let lead = start(&user, "atlas", Some("login"), "Fix the login");
    let (shell, cx) = open_session(&user, &lead, 1280., cx);
    settle(cx);

    cx.update(|window, cx| window.click("reply-field", cx));
    cx.simulate_input("/close keep the branch");
    settle(cx);
    cx.simulate_keystrokes("enter");
    until(&shell, cx, "the lead was sent the command", |_| {
        prompts(&user)
            .iter()
            .any(|text| text.contains(&instructions))
    });

    let sent = prompts(&user)
        .into_iter()
        .find(|text| text.contains(&instructions))
        .unwrap();
    assert!(
        sent.contains("\nThe command close of project atlas"),
        "{sent}"
    );
    assert!(sent.contains(&format!("{instructions}\n")), "{sent}");
    assert!(
        sent.ends_with("\n\n[command close] keep the branch"),
        "the message as typed, last: {sent}"
    );
    assert!(!sent.contains("/close"), "{sent}");
}

#[gpui_kit::test]
fn the_command_list_opens_on_the_word_at_the_cursor(cx: &mut TestAppContext) {
    let user = user_with_commands();
    let lead = start(&user, "atlas", Some("login"), "Fix the login");
    let (shell, cx) = open_session(&user, &lead, 1280., cx);
    settle(cx);
    let sent = prompts(&user).len();

    cx.update(|window, cx| window.click("reply-field", cx));
    cx.simulate_input("test /op");
    until(&shell, cx, "the list offers it", |cx| {
        slash_offered(&shell, cx) == ["open-prs"]
    });
    settle(cx);
    cx.simulate_keystrokes("enter");
    settle(cx);
    let reply = reply_open(&shell, cx);
    let value = |cx: &mut VisualTestContext| {
        reply.read_with(cx, |r, cx| r.field().read(cx).value().to_string())
    };
    assert_eq!(
        value(cx),
        "test /open-prs ",
        "the word at the cursor is completed"
    );
    assert_eq!(prompts(&user).len(), sent, "picking sends nothing");
    // The command is a chip in the text, where it was typed (#846).
    cx.update(|window, _| assert!(window.try_find("slash-list").is_none()));
    assert_eq!(chips_of(&reply, cx), ["/open-prs"]);

    // A word in the middle: the list opens on it, and only it is completed.
    reply.update_in(cx, |r, window, cx| {
        r.field().clone().update(cx, |f, cx| {
            f.set_value("first /cl then the rest", window, cx);
            f.set_selected_range(9..9, cx);
        });
        r.typed_at("first /cl then the rest", 9, cx);
    });
    until(&shell, cx, "the list offers close", |cx| {
        slash_offered(&shell, cx) == ["close"]
    });
    settle(cx);
    cx.update(|window, cx| window.click("slash-close", cx));
    settle(cx);
    assert_eq!(value(cx), "first /close then the rest");
    assert_eq!(reply.read_with(cx, |r, cx| r.commands_used(cx)), ["close"]);
    assert_eq!(chips_of(&reply, cx), ["/close"]);

    // A word that is not a `/` word at the cursor leaves the list closed.
    reply.update_in(cx, |r, _, cx| r.typed_at("see /usr/bin here", 2, cx));
    settle(cx);
    assert!(slash_offered(&shell, cx).is_empty());
}

#[gpui_kit::test]
fn a_message_put_back_in_the_field_shows_its_command_chips_before_a_slash_is_typed(
    cx: &mut TestAppContext,
) {
    let user = user_with_commands();
    let lead = start(&user, "atlas", Some("login"), "Fix the login");
    let (shell, cx) = open_session(&user, &lead, 1280., cx);
    until(&shell, cx, "the composer knows the commands", |cx| {
        reply_open(&shell, cx).read_with(cx, |r, _| r.knows_commands())
    });
    settle(cx);

    let reply = reply_open(&shell, cx);
    reply.update_in(cx, |r, window, cx| {
        r.restore("then /close it", Vec::new(), Vec::new(), window, cx)
    });
    settle(cx);

    assert_eq!(reply.read_with(cx, |r, cx| r.commands_used(cx)), ["close"]);
    assert_eq!(chips_of(&reply, cx), ["/close"]);
}

#[gpui_kit::test]
fn a_message_put_back_ending_with_a_command_opens_no_list_and_enter_sends_it(
    cx: &mut TestAppContext,
) {
    let user = user_with_commands();
    let lead = start(&user, "atlas", Some("login"), "Fix the login");
    let (shell, cx) = open_session(&user, &lead, 1280., cx);
    until(&shell, cx, "the composer knows the commands", |cx| {
        reply_open(&shell, cx).read_with(cx, |r, _| r.knows_commands())
    });
    settle(cx);
    let sent = prompts(&user).len();

    let reply = reply_open(&shell, cx);
    reply.update_in(cx, |r, window, cx| {
        r.restore("fix it, then /close", Vec::new(), Vec::new(), window, cx)
    });
    settle(cx);
    assert!(slash_offered(&shell, cx).is_empty(), "no list opens");
    cx.update(|window, _| assert!(window.try_find("slash-list").is_none()));

    cx.simulate_keystrokes("enter");
    until(&shell, cx, "the lead was sent the message", |_| {
        prompts(&user).len() > sent
    });
    let text = prompts(&user).pop().unwrap();
    assert!(text.ends_with("fix it, then [command close]"), "{text}");
}

#[gpui_kit::test]
fn in_main_slash_lists_the_commands_too(cx: &mut TestAppContext) {
    let user = user_with_commands();
    let lead = start(&user, "atlas", None, "Read the notes");
    let (shell, cx) = open_session(&user, &lead, 1280., cx);
    settle(cx);

    cx.update(|window, cx| window.click("reply-field", cx));
    cx.simulate_input("/op");
    until(&shell, cx, "the list offers it", |cx| {
        slash_offered(&shell, cx) == ["open-prs"]
    });
    settle(cx);
    cx.update(|window, _| assert!(window.find("slash-open-prs").visible()));
}

#[gpui_kit::test]
fn a_project_with_no_command_of_its_own_says_so_under_its_heading_only(cx: &mut TestAppContext) {
    let user = user();
    project(&user, "atlas");
    workspace(&user, "atlas", "login");
    let lead = start(&user, "atlas", Some("login"), "Fix the login");
    let (shell, cx) = open_session(&user, &lead, 1280., cx);
    settle(cx);

    cx.update(|window, cx| window.click("reply-field", cx));
    cx.simulate_input("/");
    until(&shell, cx, "the list offers the built-in command", |cx| {
        slash_offered(&shell, cx) == ["reload-tools"]
    });
    settle(cx);
    cx.update(|window, _| {
        assert!(window.find("slash-builtin-label").visible());
        assert!(window.find("slash-reload-tools").visible());
        assert!(window.find("slash-project-label").visible());
        assert!(window.find("slash-none").visible());
    });
}

#[gpui_kit::test]
fn a_project_with_a_command_shows_its_row_and_no_note(cx: &mut TestAppContext) {
    let user = user_with_commands();
    let lead = start(&user, "atlas", Some("login"), "Fix the login");
    let (shell, cx) = open_session(&user, &lead, 1280., cx);
    settle(cx);

    cx.update(|window, cx| window.click("reply-field", cx));
    cx.simulate_input("/");
    until(&shell, cx, "the list offers the commands", |cx| {
        slash_offered(&shell, cx).len() == 3
    });
    settle(cx);
    cx.update(|window, _| {
        assert!(window.find("slash-builtin-label").visible());
        assert!(window.find("slash-project-label").visible());
        assert!(window.find("slash-close").visible());
        assert!(window.try_find("slash-none").is_none());
    });
}

#[gpui_kit::test]
fn an_unknown_slash_word_is_sent_as_text(cx: &mut TestAppContext) {
    let user = user_with_commands();
    let lead = start(&user, "atlas", Some("login"), "Fix the login");
    let (shell, cx) = open_session(&user, &lead, 1280., cx);
    settle(cx);
    let before = agents_started(&user);

    cx.update(|window, cx| window.click("reply-field", cx));
    cx.simulate_input("/deploy");
    until(&shell, cx, "the commands are known", |cx| {
        reply_open(&shell, cx).read_with(cx, |r, _| r.knows_commands())
    });
    settle(cx);
    assert!(
        slash_offered(&shell, cx).is_empty(),
        "no command is named so"
    );
    cx.simulate_keystrokes("enter");
    until(&shell, cx, "the lead was sent the text", |_| {
        prompts(&user)
            .iter()
            .any(|text| text.ends_with("\n/deploy"))
    });
    assert_eq!(agents_started(&user), before);
}

#[gpui_kit::test]
fn the_template_list_adds_a_template_and_a_blank_one(cx: &mut TestAppContext) {
    let user = user();
    project(&user, "atlas");
    let (shell, cx) = window(&user, Arc::new(user.connector()), 1280., cx);
    sections_of(&shell, "atlas", "commands", cx);
    until(&shell, cx, "the empty list is shown", |cx| {
        cx.update(|window, _| window.try_find("no-commands").is_some())
    });
    let section = commands_section(&shell, cx);

    cx.update(|window, cx| window.click("add-command", cx));
    settle(cx);
    // One list: each template with its description, then the blank one last.
    let rows = cx.update(|window, _| {
        ["open-prs", "merge-stack", "close"]
            .map(|t| format!("template-{t}"))
            .into_iter()
            .chain(["blank-command".to_owned()])
            .map(|id| {
                let found = window.find(id.clone());
                assert!(found.visible(), "{id}");
                (
                    found.label().unwrap_or_default().to_owned(),
                    found.bounds().top(),
                )
            })
            .collect::<Vec<_>>()
    });
    assert!(rows[0].0.contains("open-prs"), "{rows:?}");
    assert!(
        rows.windows(2).all(|pair| pair[0].1 < pair[1].1),
        "one under the other, the blank one last: {rows:?}"
    );
    assert!(
        text_of("template-open-prs-line", cx)
            .unwrap()
            .contains("pull requests")
    );

    cx.update(|window, cx| window.click("template-close", cx));
    until(&shell, cx, "the template is listed", |cx| {
        commands_listed(&shell, cx)
            .iter()
            .any(|c| c.name == "close")
    });
    settle(cx);

    cx.update(|window, cx| window.click("add-command", cx));
    settle(cx);
    cx.update(|window, cx| window.click("blank-command", cx));
    settle(cx);
    cx.simulate_input("tidy");
    let description = section.read_with(cx, |s, _| s.description_field().unwrap().clone());
    cx.update(|window, cx| {
        description.update(cx, |f, cx| f.set_value("Tidy the branch", window, cx))
    });
    let instructions = section.read_with(cx, |s, _| s.instructions_field().unwrap().clone());
    cx.update(|window, cx| {
        instructions.update(cx, |f, cx| f.set_value("Remove the dead code.", window, cx))
    });
    cx.update(|window, cx| window.click("save-command", cx));
    until(&shell, cx, "the blank one is listed", |cx| {
        commands_listed(&shell, cx).iter().any(|c| c.name == "tidy")
    });
}

#[gpui_kit::test]
fn the_card_and_the_session_menu_have_no_run_procedure_entry(cx: &mut TestAppContext) {
    let user = user_with_commands();
    let lead = start(&user, "atlas", Some("login"), "Fix the login");
    let (shell, cx) = window(&user, Arc::new(user.connector()), 1280., cx);
    open_project(&shell, "atlas", cx);
    until(&shell, cx, "the workspace's card is drawn", |cx| {
        cx.update(|window, _| window.try_find("place-login").is_some())
    });
    settle(cx);
    cx.update(|window, _| assert!(window.try_find("run-procedure-login").is_none()));

    shell.update_in(cx, |s, window, cx| {
        s.open(Selection::Session(lead.clone()), window, cx)
    });
    until(&shell, cx, "the session is open", |cx| {
        selected(&shell, cx) == Some(Selection::Session(lead.clone()))
    });
    settle(cx);
    cx.update(|window, cx| window.click("workspace-menu", cx));
    settle(cx);
    cx.update(|window, _| {
        assert!(window.try_find("open-in-editor").is_some());
        assert!(window.try_find("run-procedure").is_none());
    });
}

#[gpui_kit::test]
fn a_skill_is_added_with_a_path_picked_in_the_project_folder_and_removed(cx: &mut TestAppContext) {
    let user = user();
    let folder = project(&user, "atlas");
    std::fs::create_dir_all(folder.join("docs")).unwrap();
    std::fs::write(folder.join("docs/react.md"), "How we write components.\n").unwrap();
    let (shell, cx) = window(&user, Arc::new(user.connector()), 1280., cx);
    sections_of(&shell, "atlas", "skills", cx);
    let section = skills_section(&shell, cx);
    until(&shell, cx, "the empty list is shown", |cx| {
        cx.update(|window, _| window.try_find("no-skills").is_some())
    });

    cx.update(|window, cx| window.click("add-skill", cx));
    settle(cx);
    cx.simulate_input("react");
    let description = section.read_with(cx, |s, _| s.description_field().unwrap().clone());
    cx.update(|window, cx| {
        description.update(cx, |f, cx| {
            f.set_value("How we write components", window, cx)
        })
    });
    // The picker lists the project folder (never `.git`): a folder opens and is picked, a file
    // inside it is picked.
    cx.update(|window, _| {
        assert!(window.try_find("skill-entry-docs").is_some());
        assert!(window.try_find("skill-entry-README.md").is_some());
        assert!(window.try_find("skill-entry-.git").is_none());
    });
    cx.update(|window, cx| window.click("skill-entry-docs", cx));
    settle(cx);
    assert_eq!(section.read_with(cx, |s, cx| s.picked(cx)), "docs");
    cx.update(|window, cx| window.click("skill-entry-react.md", cx));
    settle(cx);
    assert_eq!(section.read_with(cx, |s, cx| s.picked(cx)), "docs/react.md");
    cx.update(|window, cx| window.click("save-skill", cx));
    until(&shell, cx, "the skill is listed", |cx| {
        !skills_listed(&shell, cx).is_empty()
    });
    settle(cx);

    let listed = skills_listed(&shell, cx);
    assert_eq!(
        (listed[0].name.as_str(), listed[0].path.as_deref()),
        ("react", Some("docs/react.md"))
    );
    assert!(
        text_of("skill-react-line", cx)
            .unwrap()
            .contains("components")
    );
    assert!(!section.read_with(cx, |s, _| s.is_open()));
    assert!(
        std::fs::read_to_string(user.project_file("atlas"))
            .unwrap()
            .contains("[skills.react]")
    );

    cx.update(|window, cx| window.click("skill-more-react", cx));
    settle(cx);
    cx.update(|window, cx| window.click("remove-skill-react", cx));
    settle(cx);
    assert_eq!(skills_listed(&shell, cx).len(), 1, "the first click asks");
    cx.update(|window, cx| window.click("skill-removal-action", cx));
    until(&shell, cx, "the list is empty", |cx| {
        skills_listed(&shell, cx).is_empty()
    });
    assert!(
        !std::fs::read_to_string(user.project_file("atlas"))
            .unwrap()
            .contains("skills.react")
    );
}

#[gpui_kit::test]
fn a_text_skill_is_written_in_the_settings_and_read_back_to_edit(cx: &mut TestAppContext) {
    let user = user();
    project(&user, "atlas");
    let (shell, cx) = window(&user, Arc::new(user.connector()), 1280., cx);
    sections_of(&shell, "atlas", "skills", cx);
    let section = skills_section(&shell, cx);

    cx.update(|window, cx| window.click("add-skill", cx));
    settle(cx);
    assert_eq!(
        text_of("skill-kind-text", cx).as_deref(),
        Some("A text Flottille keeps"),
        "the choice says what it is"
    );
    cx.simulate_input("style");
    cx.update(|window, cx| window.click("skill-kind-text", cx));
    settle(cx);
    assert!(section.read_with(cx, |s, _| s.is_text()));
    let description = section.read_with(cx, |s, _| s.description_field().unwrap().clone());
    let text = section.read_with(cx, |s, _| s.text_field().unwrap().clone());
    cx.update(|window, cx| {
        description.update(cx, |f, cx| f.set_value("The code style", window, cx));
        text.update(cx, |f, cx| f.set_value("Short functions.", window, cx));
    });
    cx.update(|window, cx| window.click("save-skill", cx));
    until(&shell, cx, "the skill is listed", |cx| {
        !skills_listed(&shell, cx).is_empty()
    });
    settle(cx);

    let listed = skills_listed(&shell, cx);
    assert_eq!(listed[0].name, "style");
    assert_eq!(listed[0].path, None, "a text Flottille keeps");
    assert!(
        !std::fs::read_to_string(user.project_file("atlas"))
            .unwrap()
            .contains("Short functions."),
        "the text is not in the project's file"
    );

    // A click on the row edits it.
    cx.update(|window, cx| window.click("skill-style", cx));
    until(&shell, cx, "the text is read back", |cx| {
        section.read_with(cx, |s, cx| {
            s.is_open()
                && s.text_field()
                    .is_some_and(|f| f.read(cx).value() == "Short functions.")
        })
    });
    settle(cx);
    let text = section.read_with(cx, |s, _| s.text_field().unwrap().clone());
    cx.update(|window, cx| text.update(cx, |f, cx| f.set_value("Short and pure.", window, cx)));
    cx.update(|window, cx| window.click("save-skill", cx));
    until(&shell, cx, "the modal closes", |cx| {
        !section.read_with(cx, |s, _| s.is_open())
    });
    let shown = user
        .call("skill.show", json!({"project": "atlas", "name": "style"}))
        .unwrap();
    assert_eq!(shown["text"], "Short and pure.");
}

#[gpui_kit::test]
fn a_skill_the_daemon_refuses_says_why_in_the_modal_and_adds_nothing(cx: &mut TestAppContext) {
    let user = user();
    project(&user, "atlas");
    let (shell, cx) = window(&user, Arc::new(user.connector()), 1280., cx);
    sections_of(&shell, "atlas", "skills", cx);
    let section = skills_section(&shell, cx);

    cx.update(|window, cx| window.click("add-skill", cx));
    settle(cx);
    cx.simulate_input("elsewhere");
    let description = section.read_with(cx, |s, _| s.description_field().unwrap().clone());
    let path = section.read_with(cx, |s, _| s.path_field().unwrap().clone());
    cx.update(|window, cx| {
        description.update(cx, |f, cx| f.set_value("Outside", window, cx));
        path.update(cx, |f, cx| f.set_value("../outside", window, cx));
    });
    cx.update(|window, cx| window.click("save-skill", cx));
    until(&shell, cx, "the refusal is shown", |cx| {
        section.read_with(cx, |s, _| s.form_error().is_some())
    });
    settle(cx);

    assert!(
        section.read_with(cx, |s, _| s.is_open()),
        "the modal stays open"
    );
    let why = section.read_with(cx, |s, _| s.form_error().unwrap().to_owned());
    assert!(
        why.contains("../outside"),
        "the daemon's sentence names the path: {why}"
    );
    assert!(cx.update(|window, _| window.try_find("skill-error").is_some()));
    assert!(
        user.call("skill.list", json!({"project": "atlas"}))
            .unwrap()["skills"]
            .as_array()
            .unwrap()
            .is_empty()
    );
}

fn settings_of(
    shell: &Entity<Shell>,
    cx: &mut VisualTestContext,
) -> Option<Entity<ProjectSettingsPage>> {
    shell.read_with(cx, |s, cx| {
        s.main().read(cx).project_settings_page().cloned()
    })
}

/// Opens the project's settings from its page's header, and waits for what the daemon read.
fn open_project_settings(
    shell: &Entity<Shell>,
    project: &str,
    cx: &mut VisualTestContext,
) -> Entity<ProjectSettingsPage> {
    open_project(shell, project, cx);
    cx.update(|window, cx| window.click("project-settings", cx));
    until(shell, cx, "the settings are read", |cx| {
        settings_of(shell, cx).is_some_and(|page| {
            page.read_with(cx, |page, _| page.name() == project && page.is_loaded())
        })
    });
    settle(cx);
    settings_of(shell, cx).unwrap()
}

/// The titles of the toasts the window shows, newest first.
fn toasts(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> Vec<String> {
    shell.read_with(cx, |s, cx| {
        s.toasts()
            .read(cx)
            .toasts()
            .map(|toast| toast.title().to_owned())
            .collect()
    })
}

/// Waits for the answer to a save: `kept` once it is saved, or the toast that says why it is not.
fn save_answered(
    shell: &Entity<Shell>,
    said: &str,
    cx: &mut VisualTestContext,
    kept: impl Fn(&mut VisualTestContext) -> bool,
) {
    match said.contains(" not ") {
        true => toast_said(shell, said, cx),
        false => until(shell, cx, said, |cx| kept(cx)),
    }
}

/// Waits for a toast whose title holds `what`.
fn toast_said(shell: &Entity<Shell>, what: &str, cx: &mut VisualTestContext) {
    until(shell, cx, &format!("a toast says {what}"), |cx| {
        toasts(shell, cx).iter().any(|title| title.contains(what))
    });
}

/// A project `atlas` whose remote is a GitHub address, its settings open in a tall window.
fn atlas_on_github<'a>(
    user: &User,
    cx: &'a mut TestAppContext,
) -> (
    Entity<Shell>,
    &'a mut VisualTestContext,
    Entity<ProjectSettingsPage>,
) {
    atlas_on(user, "git@github.com:acme/atlas.git", 1280., cx)
}

/// A project `atlas` whose remote is `remote`, its settings open in a tall window `width` wide.
fn atlas_on<'a>(
    user: &User,
    remote: &str,
    width: f32,
    cx: &'a mut TestAppContext,
) -> (
    Entity<Shell>,
    &'a mut VisualTestContext,
    Entity<ProjectSettingsPage>,
) {
    let folder = project(user, "atlas");
    user.git(&folder, &["remote", "set-url", "origin", remote]);
    let (shell, cx) = window(user, Arc::new(user.connector()), width, cx);
    cx.simulate_resize(size(px(width), px(3200.)));
    let page = open_project_settings(&shell, "atlas", cx);
    until(&shell, cx, "every section is read", |cx| {
        page.read_with(cx, |page, cx| page.has_read(cx))
    });
    settle(cx);
    (shell, cx, page)
}

#[gpui_kit::test]
fn the_forge_is_suggested_from_a_github_remote_and_filled_by_use(cx: &mut TestAppContext) {
    let user = user().with_fake_gh();
    let (shell, cx, page) = atlas_on_github(&user, cx);

    page.read_with(cx, |page, _| {
        let form = &page.forms()[0];
        assert!(form.proposed(), "offered from the remote, not declared");
        assert_eq!(form.declared, None);
    });
    // The row says what is what, labelled: the remote in its short form, the forge offered.
    assert_eq!(
        text_of("repository-remote-.", cx).as_deref(),
        Some("origin · github.com/acme/atlas")
    );
    assert_eq!(
        text_of("repository-forge-.", cx).as_deref(),
        Some("acme/atlas on GitHub?")
    );
    assert!(cx.update(|window, _| window.find("repository-use-.").visible()));
    assert!(
        !std::fs::read_to_string(user.project_file("atlas"))
            .unwrap()
            .contains("forge"),
        "nothing is declared before the user says so"
    );
    assert!(user.gh_received().is_empty(), "nothing was asked of GitHub");

    cx.update(|window, cx| window.click("repository-use-.", cx));
    until(&shell, cx, "the forge is declared", |cx| {
        page.read_with(cx, |page, _| page.forms()[0].declared.is_some())
    });
    let after = user
        .call("project.settings", json!({"name": "atlas"}))
        .unwrap();
    assert_eq!(
        after["repositories"][0]["forge"],
        json!({"kind": "github", "repository": "acme/atlas"}),
        "{after}"
    );
    settle(cx);
    // The forge and its program are one value; the remote already leads to acme/atlas, so the
    // value does not say it again. Whether `gh` is ready is the machine's PATH's to say.
    let said = text_of("repository-forge-.", cx).unwrap();
    assert!(said.starts_with("GitHub · gh"), "{said}");
    assert!(cx.update(|window, _| window.try_find("repository-use-.").is_none()));
}

#[gpui_kit::test]
fn the_use_button_of_a_forge_proposal_stays_inside_its_repository_card(cx: &mut TestAppContext) {
    // The narrowest width that still has the tree beside the page, then a window narrower than
    // the layouts: a long proposal must never push the button out of the card.
    let long = "git@bitbucket.org:an-organisation-with-a-very-long-name/a-repository-whose-name-is-\
                longer-than-any-column-of-the-row.git";
    for (width, remote) in [
        (860., "git@bitbucket.org:krinestt/flottille-sandbox.git"),
        (860., long),
        (480., "git@bitbucket.org:krinestt/flottille-sandbox.git"),
        (480., long),
    ] {
        let user = user();
        let (_, cx, _) = atlas_on(&user, remote, width, cx);
        let (card, row, forge, button) = cx.update(|window, _| {
            (
                window.find("repository-list").bounds(),
                window.find("repository-.").bounds(),
                window.find("repository-forge-.").bounds(),
                window.find("repository-use-.").bounds(),
            )
        });
        for (what, inside) in [("card", card), ("row", row)] {
            assert!(
                button.left() >= inside.left() && button.right() <= inside.right(),
                "the Use button {button:?} leaves its {what} {inside:?} at {width}px for {remote}"
            );
        }
        assert!(
            forge.right() <= button.left(),
            "the proposal {forge:?} and the button {button:?} do not overlap at {width}px"
        );
    }
}

#[gpui_kit::test]
fn a_repository_s_dialog_offers_the_remote_s_forge_and_saves_it(cx: &mut TestAppContext) {
    let user = user().with_fake_gh();
    let (shell, cx, page) = atlas_on_github(&user, cx);

    cx.update(|window, cx| window.click("repository-.", cx));
    settle(cx);
    page.read_with(cx, |page, cx| {
        assert_eq!(page.dialog(), Some(&Dialog::Repository(".".into())));
        assert_eq!(page.forge_choice(), ForgeKind::Github);
        let field = page.forge_repository_field().unwrap();
        assert_eq!(field.read(cx).value().to_string(), "acme/atlas");
    });
    cx.update(|window, _| {
        assert!(window.find("forge-kind").visible());
        assert!(window.find("forge-repository-field-label").visible());
    });
    let save = cx.update(|window, _| {
        let save = window.find("save-settings-modal");
        (save.bounds(), save.visible(), window.viewport_size())
    });
    cx.update(|window, cx| window.click("save-settings-modal", cx));
    let deadline = Instant::now() + Duration::from_secs(12);
    loop {
        shell.update_in(cx, |shell, window, cx| shell.poll(window, cx));
        cx.run_until_parked();
        if page.read_with(cx, |page, _| page.dialog().is_none()) {
            break;
        }
        if Instant::now() > deadline {
            let error = page.read_with(cx, |page, _| page.dialog_error().map(str::to_owned));
            let file = std::fs::read_to_string(user.project_file("atlas"));
            let now = cx.update(|window, _| {
                let save = window.find("save-settings-modal");
                (
                    save.bounds(),
                    save.visible(),
                    save.label().map(str::to_owned),
                )
            });
            let toast = cx.update(|window, _| {
                window
                    .try_find("toast-1")
                    .map(|t| (t.bounds(), t.label().map(str::to_owned)))
            });
            panic!(
                "DIAG save {save:?} now {now:?} error {error:?} toast {toast:?} file {file:?} settings {:?}",
                user.call("project.settings", json!({"name": "atlas"}))
            );
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    assert!(
        std::fs::read_to_string(user.project_file("atlas"))
            .unwrap()
            .contains("forge = {")
    );
}

#[gpui_kit::test]
fn the_tracker_select_unfolds_jira_s_fields(cx: &mut TestAppContext) {
    let user = user().with_fake_gh();
    let (shell, cx, page) = atlas_on_github(&user, cx);
    choose_tab("tracker", cx);

    assert_eq!(text_of("tracker-row", cx).as_deref(), Some("Nowhere"));
    cx.update(|window, cx| window.click("tracker-row", cx));
    settle(cx);
    assert_eq!(
        page.read_with(cx, |page, _| page.dialog().cloned()),
        Some(Dialog::Tracker)
    );
    cx.update(|window, _| {
        assert!(window.find("tracker-kind").visible());
        assert!(window.try_find("tracker-site-field").is_none(), "folded");
    });
    cx.update(|window, cx| window.click("tracker-kind", cx));
    settle(cx);
    cx.update(|window, cx| window.click("tracker-kind-jira", cx));
    settle(cx);
    assert_eq!(
        page.read_with(cx, |p, _| p.tracker_choice()),
        TrackerKind::Jira
    );
    cx.update(|window, _| {
        assert!(window.find("tracker-site-field-label").visible());
        assert!(window.find("tracker-keys-field-label").visible());
    });
    let site = page.read_with(cx, |p, _| p.site_field().unwrap().clone());
    cx.update(|window, cx| site.update(cx, |f, cx| f.set_value("acme.atlassian.net", window, cx)));
    let keys = page.read_with(cx, |p, _| p.keys_field().unwrap().clone());
    cx.update(|window, cx| keys.update(cx, |f, cx| f.set_value("ABC", window, cx)));
    cx.update(|window, cx| window.click("save-settings-modal", cx));
    until(&shell, cx, "the tracker is saved", |cx| {
        page.read_with(cx, |p, _| {
            p.dialog().is_none() && p.tracker() == TrackerKind::Jira
        })
    });
    let file = std::fs::read_to_string(user.project_file("atlas")).unwrap();
    assert!(file.contains("acme.atlassian.net"), "{file}");
}

#[gpui_kit::test]
fn add_skill_offers_two_radio_choices_each_with_its_line(cx: &mut TestAppContext) {
    let user = user();
    project(&user, "atlas");
    let (shell, cx) = window(&user, Arc::new(user.connector()), 1280., cx);
    sections_of(&shell, "atlas", "skills", cx);
    let section = skills_section(&shell, cx);

    cx.update(|window, cx| window.click("add-skill", cx));
    settle(cx);
    cx.update(|window, _| {
        for id in ["skill-kind-file", "skill-kind-text"] {
            assert!(window.find(id).visible(), "{id}");
            assert!(window.find(format!("{id}-line")).visible(), "{id}'s line");
        }
        assert!(
            window.find("skill-file-label").visible(),
            "the file field is unfolded"
        );
        assert!(window.try_find("skill-text-field").is_none());
    });
    assert!(!section.read_with(cx, |s, _| s.is_text()));
    cx.update(|window, cx| window.click("skill-kind-text", cx));
    settle(cx);
    assert!(section.read_with(cx, |s, _| s.is_text()));
    cx.update(|window, _| {
        assert!(window.find("skill-text-field-label").visible());
        assert!(
            window.try_find("skill-file").is_none(),
            "the file field folded away"
        );
    });
}

/// The bounds of the skill dialog's element `id`.
fn bounds_in_dialog(id: &str, cx: &mut VisualTestContext) -> gpui_kit::Bounds<gpui_kit::Pixels> {
    cx.update(|window, _| window.find(id.to_owned()).bounds())
}

/// The skill dialog open to add one, its description set to `text`, the animations over.
fn skill_dialog_with_description(
    text: &str,
    cx: &mut VisualTestContext,
    shell: &Entity<Shell>,
) -> Entity<flottille_window::skills::SkillsSection> {
    sections_of(shell, "atlas", "skills", cx);
    let section = skills_section(shell, cx);
    cx.update(|window, cx| window.click("add-skill", cx));
    settle(cx);
    let description = section.read_with(cx, |s, _| s.description_field().unwrap().clone());
    cx.update(|window, cx| description.update(cx, |f, cx| f.set_value(text, window, cx)));
    settle(cx);
    section
}

#[gpui_kit::test]
fn read_it_when_is_under_the_name_at_full_width(cx: &mut TestAppContext) {
    let user = user();
    project(&user, "atlas");
    let (shell, cx) = window(&user, Arc::new(user.connector()), 1280., cx);
    skill_dialog_with_description("", cx, &shell);

    let name = bounds_in_dialog("skill-name", cx);
    let description = bounds_in_dialog("skill-description-field", cx);
    let file = bounds_in_dialog("skill-path-field", cx);
    assert!(
        description.top() >= name.bottom(),
        "under the name: {description:?} against {name:?}"
    );
    assert_eq!(description.left(), name.left(), "on the name's left edge");
    assert_eq!(
        description.size.width, file.size.width,
        "the dialog's width"
    );
    assert!(
        name.size.width <= gpui_design_system::space::SHORT_FIELD
            && name.size.width < description.size.width,
        "the name is short (#1705): {name:?} against {description:?}"
    );
    let label = bounds_in_dialog("skill-description-label", cx);
    assert!(label.bottom() <= description.top(), "its label is above it");
}

/// The task dialog open to add one, the animations over.
fn task_dialog(shell: &Entity<Shell>, cx: &mut VisualTestContext) {
    sections_of(shell, "atlas", "tasks", cx);
    cx.update(|window, cx| window.click("add-task", cx));
    settle(cx);
}

/// The vault's dialog open to add an entry, the animations over.
fn vault_dialog(shell: &Entity<Shell>, cx: &mut VisualTestContext) {
    let page = open_settings(shell, cx);
    choose_settings_tab("vault", cx);
    let section = page.read_with(cx, |p, _| p.vault().clone());
    until(shell, cx, "the entries are read", |cx| {
        section.read_with(cx, |s, _| s.entries().is_some())
    });
    settle(cx);
    cx.update(|window, cx| window.click("add-vault-entry", cx));
    settle(cx);
}

/// A short field of a dialog `short` is at most `SHORT_FIELD` wide, narrower than its long
/// field `long`.
fn short_beside(short: &str, long: &str, cx: &mut VisualTestContext) {
    let short_box = bounds_in_dialog(short, cx);
    let long_box = bounds_in_dialog(long, cx);
    assert!(
        short_box.size.width <= gpui_design_system::space::SHORT_FIELD,
        "{short} is as wide as what it holds: {short_box:?}"
    );
    assert!(
        short_box.size.width < long_box.size.width,
        "{short} is narrower than {long}: {short_box:?} against {long_box:?}"
    );
}

#[gpui_kit::test]
fn a_dialog_s_name_field_is_as_wide_as_what_it_holds(cx: &mut TestAppContext) {
    let user = user();
    project(&user, "atlas");
    let (shell, cx) = window(&user, Arc::new(user.connector()), 1280., cx);

    skill_dialog_with_description("", cx, &shell);
    short_beside("skill-name", "skill-path-field", cx);
    cancel("skill-modal", cx);

    task_dialog(&shell, cx);
    short_beside("task-name", "task-line", cx);
    cancel("task-modal", cx);
    // The project's settings are a modal too: closed before Settings opens.
    cx.update(|window, cx| window.click("project-settings-dialog-close", cx));
    settle(cx);

    vault_dialog(&shell, cx);
    short_beside("vault-name", "vault-secret", cx);
    short_beside("vault-username", "vault-url", cx);
}

/// A long field of a dialog `long` spans the column of its modal `modal`: from its title's left
/// edge, the same padding on the right.
fn at_full_width(long: &str, modal: &str, cx: &mut VisualTestContext) {
    let long_box = bounds_in_dialog(long, cx);
    let panel = bounds_in_dialog(modal, cx);
    let title = bounds_in_dialog(&format!("{modal}-title"), cx);
    let padding = f32::from(title.left()) - f32::from(panel.left());
    let column = f32::from(panel.size.width) - 2. * padding;
    assert!(
        (f32::from(long_box.left()) - f32::from(title.left())).abs() <= 1.0,
        "{long} starts on the title's edge: {long_box:?} against {title:?}"
    );
    assert!(
        (f32::from(long_box.size.width) - column).abs() <= 1.0,
        "{long} keeps the dialog's width: {long_box:?} in {column}"
    );
}

/// Closes the modal `modal` with its Cancel button.
fn cancel(modal: &str, cx: &mut VisualTestContext) {
    let id = format!("{modal}-cancel");
    cx.update(|window, cx| window.click(id, cx));
    settle(cx);
}

#[gpui_kit::test]
fn a_dialog_s_long_field_keeps_its_width(cx: &mut TestAppContext) {
    let user = user();
    project(&user, "atlas");
    let (shell, cx) = window(&user, Arc::new(user.connector()), 1280., cx);

    skill_dialog_with_description("", cx, &shell);
    at_full_width("skill-description-field", "skill-modal", cx);
    at_full_width("skill-path-field", "skill-modal", cx);
    cancel("skill-modal", cx);

    task_dialog(&shell, cx);
    at_full_width("task-line", "task-modal", cx);
    cancel("task-modal", cx);
    cx.update(|window, cx| window.click("project-settings-dialog-close", cx));
    settle(cx);

    vault_dialog(&shell, cx);
    for long in ["vault-secret", "vault-description", "vault-url"] {
        at_full_width(long, "vault-modal", cx);
    }
}

#[gpui_kit::test]
fn a_long_read_it_when_wraps_on_several_lines(cx: &mut TestAppContext) {
    let user = user();
    project(&user, "atlas");
    let (shell, cx) = window(&user, Arc::new(user.connector()), 1280., cx);
    let short = "writing code";
    let long = "when a task touches the components of the window, their state, their motion or \
                the way a screen is built from them, and before any new screen is started";
    let section = skill_dialog_with_description(short, cx, &shell);
    let one_line = bounds_in_dialog("skill-description-field", cx).size.height;
    assert_eq!(
        one_line,
        bounds_in_dialog("skill-name", cx).size.height,
        "one line is as high as the name's"
    );

    let description = section.read_with(cx, |s, _| s.description_field().unwrap().clone());
    cx.update(|window, cx| description.update(cx, |f, cx| f.set_value(long, window, cx)));
    settle(cx);
    let wrapped = bounds_in_dialog("skill-description-field", cx).size.height;
    assert!(
        wrapped >= one_line * 2.0,
        "{wrapped:?} against {one_line:?}"
    );

    // Past a few lines it stops growing and scrolls.
    let endless = [long; 12].join(" ");
    cx.update(|window, cx| description.update(cx, |f, cx| f.set_value(&endless, window, cx)));
    settle(cx);
    let most = bounds_in_dialog("skill-description-field", cx).size.height;
    assert!(most > wrapped, "{most:?} against {wrapped:?}");
    assert!(most < wrapped * 3.0, "it stops growing: {most:?}");

    // And it shrinks back with the text.
    cx.update(|window, cx| description.update(cx, |f, cx| f.set_value(short, window, cx)));
    settle(cx);
    assert_eq!(
        bounds_in_dialog("skill-description-field", cx).size.height,
        one_line
    );
}

#[gpui_kit::test]
fn enter_in_read_it_when_adds_no_line(cx: &mut TestAppContext) {
    let user = user();
    project(&user, "atlas");
    let (shell, cx) = window(&user, Arc::new(user.connector()), 1280., cx);
    let section = skill_dialog_with_description("", cx, &shell);
    let description = section.read_with(cx, |s, _| s.description_field().unwrap().clone());
    cx.update(|window, cx| window.click("skill-description-field", cx));
    cx.simulate_input("writing code");
    cx.simulate_keystrokes("enter");
    assert_eq!(
        description.read_with(cx, |f, _| f.value().to_string()),
        "writing code",
        "Enter keeps its meaning: no new line"
    );
    assert!(
        section.read_with(cx, |s, _| s.is_open()),
        "and it saves nothing"
    );
}

#[gpui_kit::test]
fn a_line_break_in_read_it_when_is_saved_as_a_space(cx: &mut TestAppContext) {
    let user = user();
    project(&user, "atlas");
    let (shell, cx) = window(&user, Arc::new(user.connector()), 1280., cx);
    let section = skill_dialog_with_description("when a task\ntouches the style\n", cx, &shell);
    cx.update(|window, cx| window.click("skill-name", cx));
    cx.simulate_input("style");
    cx.update(|window, cx| window.click("skill-kind-text", cx));
    settle(cx);
    let text = section.read_with(cx, |s, _| s.text_field().unwrap().clone());
    cx.update(|window, cx| text.update(cx, |f, cx| f.set_value("Short functions.", window, cx)));
    cx.update(|window, cx| window.click("save-skill", cx));
    until(&shell, cx, "the skill is listed", |cx| {
        !skills_listed(&shell, cx).is_empty()
    });
    assert_eq!(
        skills_listed(&shell, cx)[0].description,
        "when a task touches the style"
    );
}

#[gpui_kit::test]
fn a_read_it_when_that_is_not_edited_is_saved_byte_for_byte(cx: &mut TestAppContext) {
    let user = user();
    project(&user, "atlas");
    let (shell, cx) = window(&user, Arc::new(user.connector()), 1280., cx);
    // A double space and a non-breaking space are the author's, not line breaks.
    let said = "when  a task\u{a0}touches\tthe style";
    let section = skill_dialog_with_description(said, cx, &shell);
    cx.update(|window, cx| window.click("skill-name", cx));
    cx.simulate_input("style");
    cx.update(|window, cx| window.click("skill-kind-text", cx));
    settle(cx);
    let text = section.read_with(cx, |s, _| s.text_field().unwrap().clone());
    cx.update(|window, cx| text.update(cx, |f, cx| f.set_value("Short functions.", window, cx)));
    cx.update(|window, cx| window.click("save-skill", cx));
    until(&shell, cx, "the skill is listed", |cx| {
        !skills_listed(&shell, cx).is_empty()
    });
    assert_eq!(
        skills_listed(&shell, cx)[0].description,
        "when  a task\u{a0}touches the style",
        "only the tab, a control character, became a space"
    );
}

#[gpui_kit::test]
fn the_height_of_read_it_when_changes_over_the_panel_duration_not_at_once(cx: &mut TestAppContext) {
    let user = user();
    project(&user, "atlas");
    let (shell, cx) = window(&user, Arc::new(user.connector()), 1280., cx);
    let section = skill_dialog_with_description("writing code", cx, &shell);
    let height = |cx: &mut VisualTestContext| {
        f32::from(bounds_in_dialog("skill-description-grow", cx).size.height)
    };
    // A few frames, enough to be on the way and not yet there.
    let a_few_frames = |cx: &mut VisualTestContext| {
        for _ in 0..3 {
            cx.executor().advance_clock(Duration::from_millis(16));
            cx.update(|window, cx| window.simulate_next_frame(cx));
            cx.run_until_parked();
        }
    };
    let before = height(cx);
    let description = section.read_with(cx, |s, _| s.description_field().unwrap().clone());
    let long = ["when a task touches the components of the window"; 4].join(" ");
    cx.update(|window, cx| description.update(cx, |f, cx| f.set_value(&long, window, cx)));
    a_few_frames(cx);
    let midway = height(cx);
    settle(cx);
    let after = height(cx);
    assert!(after > before, "{after:?} against {before:?}");
    assert!(
        midway > before && midway < after,
        "growing: {before:?} < {midway:?} < {after:?}"
    );

    // And back: it eases down as well.
    cx.update(|window, cx| description.update(cx, |f, cx| f.set_value("writing code", window, cx)));
    a_few_frames(cx);
    let midway = height(cx);
    settle(cx);
    let back = height(cx);
    assert_eq!(back, before, "it shrinks back with the text");
    assert!(
        midway < after && midway > back,
        "shrinking: {back:?} < {midway:?} < {after:?}"
    );
    assert_eq!(pending_frames(cx), 0, "nothing is redrawn at rest");
}

#[gpui_kit::test]
fn every_switch_of_the_task_dialog_draws_its_label_and_its_hint(cx: &mut TestAppContext) {
    let user = user();
    project(&user, "atlas");
    let (shell, cx) = window(&user, Arc::new(user.connector()), 1280., cx);
    sections_of(&shell, "atlas", "tasks", cx);

    cx.update(|window, cx| window.click("add-task", cx));
    settle(cx);
    for flag in flottille_window::tasks::Flag::ALL {
        let id = format!("task-flag-{}", flag.key_of());
        assert_eq!(
            text_of(&format!("{id}-label"), cx).as_deref(),
            Some(flag.label()),
            "{id}"
        );
        assert_eq!(
            text_of(&format!("{id}-hint"), cx).as_deref(),
            Some(flag.hint()),
            "{id}"
        );
    }
    // The project's folder is its only repository: the task runs in the place's folder.
    cx.update(|window, _| assert!(window.try_find("task-place").is_none(), "no place to pick"));
}

#[gpui_kit::test]
fn the_task_dialog_says_what_is_required_and_what_is_optional_once(cx: &mut TestAppContext) {
    let user = user();
    project(&user, "atlas");
    let (shell, cx) = window(&user, Arc::new(user.connector()), 1280., cx);
    sections_of(&shell, "atlas", "tasks", cx);

    cx.update(|window, cx| window.click("add-task", cx));
    settle(cx);
    assert_eq!(
        text_of("task-section-run-tag", cx).as_deref(),
        Some("required")
    );
    assert_eq!(
        text_of("task-optional", cx).as_deref(),
        Some("Optional: everything below can stay empty")
    );
    cx.update(|window, _| {
        let line = window.find("task-optional").bounds();
        for required in ["task-name-field-label", "task-line-field-label"] {
            assert!(
                window.find(required).bounds().bottom() <= line.top(),
                "{required}"
            );
        }
        for optional in [
            "task-section-kind-title",
            "task-needs",
            "task-section-ready-title",
            "task-section-address-title",
            "task-section-agents-title",
        ] {
            assert!(
                window.find(optional).bounds().top() >= line.bottom(),
                "{optional}"
            );
        }
    });
}

#[gpui_kit::test]
fn a_task_s_kinds_read_as_what_they_are(cx: &mut TestAppContext) {
    let user = user();
    project(&user, "atlas");
    let (shell, cx) = window(&user, Arc::new(user.connector()), 1280., cx);
    sections_of(&shell, "atlas", "tasks", cx);

    cx.update(|window, cx| window.click("add-task", cx));
    settle(cx);
    for (id, said) in [
        ("task-flag-read_only", "Changes nothing"),
        ("task-flag-check", "A check (tests, lint)"),
        ("task-flag-serve", "A server"),
    ] {
        assert_eq!(
            text_of(&format!("{id}-label"), cx).as_deref(),
            Some(said),
            "{id}"
        );
    }
    // Asking before each run is not a kind of task: it is its own switch, with its own help.
    assert_eq!(
        text_of("task-flag-ask_before_running-label", cx).as_deref(),
        Some("Ask before each run")
    );
    assert_eq!(
        text_of("task-flag-ask_before_running-hint", cx).as_deref(),
        Some("Each run by an agent waits for you, or for the judge in Auto.")
    );
    assert_eq!(
        text_of("save-task", cx).as_deref(),
        Some("Add"),
        "the dialog's title says it is new: its button only says Add"
    );
}

#[gpui_kit::test]
fn a_removal_goes_through_a_confirmation(cx: &mut TestAppContext) {
    let user = user_with_commands();
    user.call(
        "command.add",
        json!({"project": "atlas", "name": "review", "description": "Review the change",
               "instructions": "Read the diff."}),
    )
    .unwrap();
    let (shell, cx) = window(&user, Arc::new(user.connector()), 1280., cx);
    sections_of(&shell, "atlas", "commands", cx);
    let listed = |shell: &Entity<Shell>, cx: &mut VisualTestContext| {
        commands_listed(shell, cx)
            .iter()
            .any(|command| command.name == "review")
    };
    until(&shell, cx, "the command is listed", |cx| listed(&shell, cx));
    settle(cx);
    let section = commands_section(&shell, cx);

    // The row's "⋯" holds Remove…, which asks first: nothing is removed yet.
    cx.update(|window, cx| window.click("command-more-review", cx));
    settle(cx);
    cx.update(|window, cx| window.click("remove-command-review", cx));
    settle(cx);
    assert!(section.read_with(cx, |s, _| s.is_confirming()));
    cx.update(|window, _| {
        assert!(window.find("command-removal").visible());
        assert!(window.find("command-removal-action").visible());
    });
    assert!(
        listed(&shell, cx),
        "nothing is removed before it is confirmed"
    );
    cx.update(|window, cx| window.click("command-removal-action", cx));
    until(&shell, cx, "the command is removed", |cx| {
        !listed(&shell, cx)
    });
}

#[gpui_kit::test]
fn a_claude_skill_and_command_are_offered_and_imported_and_a_broken_one_shown_with_its_reason(
    cx: &mut TestAppContext,
) {
    let user = user();
    let folder = project(&user, "atlas");
    let write = |relative: &str, text: &str| {
        let file = folder.join(relative);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, text).unwrap();
    };
    write(
        ".claude/skills/react/SKILL.md",
        "---\nname: react\ndescription: How we write React components\n---\n# React\n",
    );
    write(
        ".claude/skills/broken/SKILL.md",
        "---\nname: [unclosed\ndescription: d\n---\nText.\n",
    );
    write(
        ".claude/commands/review.md",
        "---\ndescription: Review the current change\n---\nRead the diff.\n",
    );
    let (shell, cx) = window(&user, Arc::new(user.connector()), 1280., cx);
    sections_of(&shell, "atlas", "skills", cx);
    let skills = skills_section(&shell, cx);
    let commands = commands_section(&shell, cx);
    until(&shell, cx, "the .claude folder is read", |cx| {
        skills.read_with(cx, |s, _| s.found().is_some_and(|f| f.len() == 2))
            && commands.read_with(cx, |s, _| s.found().is_some_and(|f| f.len() == 1))
    });
    settle(cx);
    cx.update(|window, _| {
        assert!(window.find("skill-import-react").visible());
        assert!(
            window.try_find("skill-import-broken").is_none(),
            "it cannot be imported"
        );
        assert!(
            window.find("skill-found-problem-broken").visible(),
            "its reason is shown"
        );
    });
    assert!(
        !text_of("skill-found-problem-broken", cx)
            .unwrap()
            .is_empty()
    );

    cx.update(|window, cx| window.click("skill-import-react", cx));
    until(&shell, cx, "the skill is imported", |cx| {
        skills_listed(&shell, cx).iter().any(|s| s.name == "react")
    });
    choose_tab("commands", cx);
    cx.update(|window, _| assert!(window.find("command-import-review").visible()));
    cx.update(|window, cx| window.click("command-import-all", cx));
    until(&shell, cx, "the command is imported", |cx| {
        commands_listed(&shell, cx)
            .iter()
            .any(|c| c.name == "review")
    });
}

#[gpui_kit::test]
fn every_setting_of_a_project_is_edited_in_its_settings_and_the_project_page_has_no_editor(
    cx: &mut TestAppContext,
) {
    let user = user();
    project(&user, "atlas");
    let (shell, cx) = window(&user, Arc::new(user.connector()), 1280., cx);
    cx.simulate_resize(size(px(1280.), px(3200.)));
    open_project(&shell, "atlas", cx);
    // The project page shows and runs: none of the settings' editors is on it.
    cx.update(|window, _| {
        for id in [
            "repository-list",
            "tracker-row",
            "add-skill",
            "add-command",
            "add-task",
            "add-setup",
            "rules-save-atlas",
        ] {
            assert!(window.try_find(id).is_none(), "{id} is on the project page");
        }
    });
    let page = open_project_settings(&shell, "atlas", cx);
    until(&shell, cx, "every section is read", |cx| {
        page.read_with(cx, |page, cx| page.has_read(cx))
    });
    settle(cx);
    for (key, _) in flottille_window::project_settings::SECTIONS {
        cx.update(|window, _| {
            assert!(
                window
                    .find(format!("project-settings-tabs-{key}"))
                    .visible(),
                "the tabs have {key}"
            );
        });
        choose_tab(key, cx);
        cx.update(|window, _| {
            assert!(window.find(tab_title(key)).visible(), "the page has {key}");
            // What each tab edits: its editors are all there.
            let editors: &[&str] = match key {
                "repositories" => &["repository-list", "tracker-row"],
                "workspaces" => &["add-setup"],
                "tasks" => &["add-task"],
                "instructions" => &["add-skill", "add-command", "message-checks-edit-atlas"],
                "features" => &["project-features-list"],
                "vault" => &["project-vault-add"],
                "notifications" => &["notify-project-request-field-label"],
                other => panic!("no editor known for {other}"),
            };
            for editor in editors {
                assert!(window.find(*editor).visible(), "{editor} in {key}");
            }
        });
    }
}

/// The title of the first section of a tab: what says the tab is shown.
fn tab_title(tab: &str) -> &'static str {
    match tab {
        "repositories" => "repositories-title",
        "workspaces" => "workspaces-section-atlas-title",
        "tasks" => "tasks-title",
        "instructions" => "rules-title",
        "features" => "project-features-list",
        "vault" => "project-vault-title",
        "notifications" => "notifications-project-title",
        other => panic!("no tab {other}"),
    }
}

/// Clicks the tab of the section `key` and lets its section arrive.
fn choose_tab(key: &str, cx: &mut VisualTestContext) {
    // A section is named by the tab that holds it: Tracker is in Repositories, Setup in
    // Workspaces, and Rules, Commands and Skills in Instructions.
    let key = match key {
        "tracker" => "repositories",
        "setup" => "workspaces",
        "rules" | "commands" | "skills" => "instructions",
        tab => tab,
    };
    let id = format!("project-settings-tabs-{key}");
    cx.update(|window, cx| window.click(id, cx));
    settle(cx);
}

fn the_section_shown(cx: &mut VisualTestContext) -> Vec<&'static str> {
    cx.update(|window, _| {
        flottille_window::project_settings::SECTIONS
            .iter()
            .filter(|(key, _)| {
                window
                    .try_find(tab_title(key))
                    .is_some_and(|found| found.visible())
            })
            .map(|(key, _)| *key)
            .collect()
    })
}

#[gpui_kit::test]
fn opening_the_project_settings_shows_the_repositories_alone(cx: &mut TestAppContext) {
    let user = user();
    project(&user, "atlas");
    let (shell, cx) = window(&user, Arc::new(user.connector()), 1280., cx);
    let page = open_project_settings(&shell, "atlas", cx);
    until(&shell, cx, "every section is read", |cx| {
        page.read_with(cx, |page, cx| page.has_read(cx))
    });
    settle(cx);
    assert_eq!(page.read_with(cx, |p, _| p.tab()), 0);
    assert_eq!(the_section_shown(cx), ["repositories"]);
    cx.update(|window, _| {
        assert_eq!(
            window.find("project-settings-tabs-repositories").selected(),
            Some(true),
            "the first tab is the chosen one"
        );
        assert_eq!(
            window.find("project-settings-tabs-workspaces").selected(),
            Some(false)
        );
    });
}

#[gpui_kit::test]
fn choosing_each_tab_shows_its_section_alone(cx: &mut TestAppContext) {
    let user = user();
    project(&user, "atlas");
    let (shell, cx) = window(&user, Arc::new(user.connector()), 1280., cx);
    // Tall enough that each tab's own section title is on screen: the Setup tab starts with the
    // folder and the branches before its setup.
    cx.simulate_resize(size(px(1280.), px(1600.)));
    let page = open_project_settings(&shell, "atlas", cx);
    until(&shell, cx, "every section is read", |cx| {
        page.read_with(cx, |page, cx| page.has_read(cx))
    });
    settle(cx);
    // Forwards, then backwards: each one alone, whichever one it comes from.
    let keys: Vec<&str> = flottille_window::project_settings::SECTIONS
        .iter()
        .map(|(key, _)| *key)
        .collect();
    for (at, key) in keys
        .iter()
        .enumerate()
        .skip(1)
        .chain(keys.iter().enumerate().rev())
    {
        choose_tab(key, cx);
        assert_eq!(page.read_with(cx, |p, _| p.tab()), at, "{key}");
        assert_eq!(the_section_shown(cx), [*key], "{key} alone");
        cx.update(|window, _| {
            assert_eq!(
                window
                    .find(format!("project-settings-tabs-{key}"))
                    .selected(),
                Some(true),
                "{key} is marked"
            );
        });
    }
}

#[gpui_kit::test]
fn a_dialog_opened_from_a_tab_and_closed_brings_back_the_same_tab(cx: &mut TestAppContext) {
    let user = user();
    project(&user, "atlas");
    let (shell, cx) = window(&user, Arc::new(user.connector()), 1280., cx);
    let page = open_project_settings(&shell, "atlas", cx);
    until(&shell, cx, "every section is read", |cx| {
        page.read_with(cx, |page, cx| page.has_read(cx))
    });
    settle(cx);
    choose_tab("tasks", cx);
    let tasks = flottille_window::project_settings::SECTIONS
        .iter()
        .position(|(key, _)| *key == "tasks")
        .unwrap();
    cx.update(|window, cx| window.click("add-task", cx));
    settle(cx);
    cx.update(|window, _| assert!(window.find("task-line").visible(), "the dialog is open"));
    cx.simulate_keystrokes("escape");
    settle(cx);
    cx.update(|window, _| assert!(window.try_find("task-line").is_none(), "it is closed"));
    assert_eq!(page.read_with(cx, |p, _| p.tab()), tasks);
    assert_eq!(the_section_shown(cx), ["tasks"]);
}

#[gpui_kit::test]
fn the_tabs_say_the_count_of_their_lists_and_switching_moves_the_marker_and_fades_the_section_in(
    cx: &mut TestAppContext,
) {
    let user = user();
    project(&user, "atlas");
    user.call(
        "task.add",
        json!({"project": "atlas", "name": "say", "line": "echo hi"}),
    )
    .unwrap();
    let (shell, cx) = window(&user, Arc::new(user.connector()), 1280., cx);
    let page = open_project_settings(&shell, "atlas", cx);
    until(&shell, cx, "every section is read", |cx| {
        page.read_with(cx, |page, cx| page.has_read(cx))
    });
    settle(cx);
    let count = |key: &str, cx: &mut VisualTestContext| {
        let id = format!("project-settings-tabs-{key}-count");
        cx.update(|window, _| {
            window
                .try_find(id)
                .and_then(|found| found.label().map(str::to_owned))
        })
    };
    assert_eq!(count("repositories", cx).as_deref(), Some("1"));
    assert_eq!(count("tasks", cx).as_deref(), Some("1"));
    for key in ["workspaces", "instructions", "features"] {
        assert_eq!(count(key, cx), None, "{key} holds several lists: no count");
    }

    let before = cx.update(|window, _| window.find("project-settings-tabs-marker").bounds());
    cx.update(|window, cx| window.click("project-settings-tabs-tasks", cx));
    cx.update(|window, cx| window.render_frame(cx));
    assert!(
        cx.update(|window, cx| window.simulate_next_frame(cx)) > 0,
        "the marker moves and the section arrives"
    );
    settle(cx);
    let after = cx.update(|window, _| window.find("project-settings-tabs-marker").bounds());
    let tab = cx.update(|window, _| window.find("project-settings-tabs-tasks").bounds());
    assert!(after.left() > before.left());
    assert_eq!(after.left(), tab.left(), "under the chosen tab");
    assert_eq!(
        cx.update(|window, cx| window.simulate_next_frame(cx)),
        0,
        "nothing moves once it is there"
    );
}

#[gpui_kit::test]
fn a_project_is_added_from_the_window_detected_again_and_removed(cx: &mut TestAppContext) {
    let user = user();
    let folder = user.path("work/beta");
    user.git_init(&folder);
    std::fs::write(folder.join("README.md"), "beta\n").unwrap();
    user.git(&folder, &["add", "README.md"]);
    user.git(&folder, &["commit", "--quiet", "-m", "start"]);
    let (shell, cx) = window(&user, Arc::new(user.connector()), 1280., cx);
    until(&shell, cx, "the window is read", |cx| {
        cx.update(|window, _| window.try_find("first-bot").is_some())
    });

    cx.update(|window, cx| window.click("add-project", cx));
    settle(cx);
    let form = shell.read_with(cx, |s, _| s.add_project_form().clone());
    assert!(form.read_with(cx, |f, _| f.is_open()));
    cx.simulate_input(folder.to_str().unwrap());
    cx.simulate_keystrokes("enter");
    until(&shell, cx, "the repositories are detected", |cx| {
        form.read_with(cx, |f, _| f.detected().is_some())
    });
    let detected = form.read_with(cx, |f, _| f.detected().cloned().unwrap());
    assert_eq!(detected.name, "beta");
    assert_eq!(detected.repositories, vec![".".to_owned()]);
    assert!(
        user.call("project.list", json!({})).unwrap()["projects"]
            .as_array()
            .unwrap()
            .is_empty(),
        "nothing is registered before Add"
    );
    settle(cx);
    cx.update(|window, _| assert!(window.find("add-project-detected").visible()));

    cx.update(|window, cx| window.click("add-project-next", cx));
    until(&shell, cx, "its settings open", |cx| {
        settings_of(&shell, cx).is_some_and(|page| {
            page.read_with(cx, |page, _| page.name() == "beta" && page.is_loaded())
        })
    });
    assert!(!form.read_with(cx, |f, _| f.is_open()));
    assert_eq!(
        shell.read_with(cx, |s, _| s.selected().cloned()),
        Some(Selection::ProjectSettings("beta".into()))
    );
    let page = settings_of(&shell, cx).unwrap();
    until(&shell, cx, "every section is read", |cx| {
        page.read_with(cx, |page, cx| page.has_read(cx))
    });
    settle(cx);

    cx.update(|window, cx| window.click("project-more", cx));
    settle(cx);
    cx.update(|window, cx| window.click("remove-project", cx));
    settle(cx);
    assert!(page.read_with(cx, |p, cx| p.is_confirming_removal(cx)));
    cx.update(|window, cx| window.click("project-removal-action", cx));
    until(&shell, cx, "the project is gone", |cx| {
        shell.read_with(cx, |s, _| {
            !matches!(s.selected(), Some(Selection::ProjectSettings(_)))
        })
    });
    assert!(
        user.call("project.list", json!({})).unwrap()["projects"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    assert!(
        folder.join("README.md").exists(),
        "its folder is left as it is"
    );
}

#[gpui_kit::test]
fn the_removal_confirmation_lists_what_runs_and_the_workspaces_states_and_the_switch_discards(
    cx: &mut TestAppContext,
) {
    let user = user();
    let folder = project(&user, "app");
    workspace(&user, "app", "clean");
    workspace(&user, "app", "dirty");
    let dirty = PathBuf::from(
        user.call("workspace.show", json!({"project": "app", "name": "dirty"}))
            .unwrap()["folder"]
            .as_str()
            .unwrap(),
    );
    std::fs::write(dirty.join("draft.txt"), "not committed\n").unwrap();
    let agent = start(&user, "app", Some("clean"), "hello");
    let (shell, cx) = window(&user, Arc::new(user.connector()), 1280., cx);
    let page = open_project_settings(&shell, "app", cx);

    cx.update(|window, cx| window.click("project-more", cx));
    settle(cx);
    cx.update(|window, cx| window.click("remove-project", cx));
    let removal = page.read_with(cx, |p, _| p.removal().clone());
    until(&shell, cx, "what the removal does is read", |cx| {
        removal.read_with(cx, |r, _| r.read().is_some())
    });
    settle(cx);
    let label = |id: &'static str, cx: &mut VisualTestContext| {
        cx.update(|window, _| window.find(id).label().map(str::to_owned))
            .unwrap_or_default()
    };
    cx.update(|window, _| {
        assert!(
            window
                .find(gpui_kit::ElementId::Name(
                    format!("project-removal-session-{agent}").into()
                ))
                .visible()
        );
        assert!(window.find("project-removal-discard").visible());
    });
    assert_eq!(
        label("project-removal-workspace-clean", cx),
        "clean clean · removed"
    );
    assert_eq!(
        label("project-removal-workspace-dirty", cx),
        "dirty uncommitted changes · kept"
    );

    cx.update(|window, cx| window.click("project-removal-discard", cx));
    settle(cx);
    assert!(removal.read_with(cx, |r, _| r.discards()));
    assert_eq!(
        label("project-removal-workspace-dirty", cx),
        "dirty uncommitted changes · removed"
    );
    assert_eq!(
        cx.update(|window, cx| window.simulate_next_frame(cx)),
        0,
        "nothing moves once the line changed"
    );

    // Written after the dialog read it, as an agent still working would: never discarded.
    let clean = PathBuf::from(
        user.call("workspace.show", json!({"project": "app", "name": "clean"}))
            .unwrap()["folder"]
            .as_str()
            .unwrap(),
    );
    std::fs::write(clean.join("late.txt"), "the agent's work\n").unwrap();
    cx.update(|window, cx| window.click("project-removal-action", cx));
    toast_said(&shell, "The project app was removed", cx);
    assert!(!dirty.exists(), "the workspace with unsaved work went too");
    assert!(
        clean.join("late.txt").exists(),
        "what appeared after the dialog read is kept"
    );
    assert_eq!(
        user.call("agent.show", json!({"agent": agent})).unwrap()["agent"]["state"],
        "ended"
    );
    assert!(folder.join("README.md").exists());
}

#[gpui_kit::test]
fn the_new_workspace_modal_previews_the_ticket_as_it_is_typed(cx: &mut TestAppContext) {
    let user = user().with_fake_gh();
    let folder = project(&user, "atlas");
    user.git(
        &folder,
        &[
            "remote",
            "set-url",
            "origin",
            "git@github.com:acme/atlas.git",
        ],
    );
    user.call(
        "project.set_settings",
        json!({"name": "atlas",
            "repositories": [{"path": ".", "forge": {"kind": "github", "repository": "acme/atlas"}}],
            "tracker": {"kind": "github", "repository": "."}}),
    )
    .unwrap();
    user.gh_script(json!({"issues": {"acme/atlas": {"12": {
        "number": 12, "title": "The login fails", "state": "OPEN", "body": "",
        "url": "https://github.com/acme/atlas/issues/12", "comments": []
    }}}}));
    let (shell, cx) = window(&user, Arc::new(user.connector()), 1280., cx);
    open_project(&shell, "atlas", cx);
    let form = shell
        .read_with(cx, |s, _| s.new_workspace_of("atlas").cloned())
        .unwrap();
    cx.update(|window, cx| window.click("new-workspace", cx));
    settle(cx);

    cx.update(|window, cx| window.click("new-workspace-modal-ticket", cx));
    cx.simulate_input("12");
    assert_eq!(
        form.read_with(cx, |f, _| f.preview().cloned()),
        Some(("12".to_owned(), None)),
        "read once typing rests"
    );
    cx.executor().advance_clock(Duration::from_millis(400));
    until(&shell, cx, "the ticket is previewed", |cx| {
        form.read_with(cx, |f, _| {
            f.preview().is_some_and(|(_, read)| read.is_some())
        })
    });
    let read = form
        .read_with(cx, |f, _| f.preview().cloned())
        .unwrap()
        .1
        .unwrap()
        .unwrap();
    assert_eq!(read["title"], "The login fails", "{read}");
    assert_eq!(read["tracker_said"], "GitHub issues of .");
    settle(cx);
    cx.update(|window, _| assert!(window.find("new-workspace-ticket-preview").visible()));

    // A key of another tracker says why it is not taken, before anything is created.
    cx.simulate_keystrokes("backspace backspace");
    cx.simulate_input("ABC-1");
    cx.executor().advance_clock(Duration::from_millis(400));
    until(&shell, cx, "the other key is previewed", |cx| {
        form.read_with(cx, |f, _| {
            f.preview()
                .is_some_and(|(ticket, read)| ticket == "ABC-1" && read.is_some())
        })
    });
    let other = form
        .read_with(cx, |f, _| f.preview().cloned())
        .unwrap()
        .1
        .unwrap()
        .unwrap();
    assert!(
        other["problem"]
            .as_str()
            .unwrap()
            .starts_with("ABC-1 is a Jira key"),
        "{other}"
    );
}

#[gpui_kit::test]
fn the_new_workspace_modal_takes_the_chosen_repositories_and_branch(cx: &mut TestAppContext) {
    let user = user();
    let folder = user.path("work/duo");
    for repository in ["api", "web"] {
        let dir = folder.join(repository);
        user.git_init(&dir);
        std::fs::write(dir.join("README.md"), format!("{repository}\n")).unwrap();
        user.git(&dir, &["add", "."]);
        user.git(&dir, &["commit", "--quiet", "-m", "start"]);
        let remote = user.path(&format!("remotes/{repository}.git"));
        user.git(
            &user.path(""),
            &["init", "--quiet", "--bare", remote.to_str().unwrap()],
        );
        user.git(&dir, &["remote", "add", "origin", remote.to_str().unwrap()]);
        user.git(&dir, &["push", "--quiet", "origin", "main"]);
    }
    user.call("project.add", json!({"folder": folder, "name": "duo"}))
        .unwrap();
    let (shell, cx) = window(&user, Arc::new(user.connector()), 1280., cx);
    open_project(&shell, "duo", cx);
    let form = shell
        .read_with(cx, |s, _| s.new_workspace_of("duo").cloned())
        .unwrap();
    assert_eq!(
        form.read_with(cx, |f, _| f.chosen().to_vec()),
        vec!["api".to_owned(), "web".to_owned()],
        "every repository by default"
    );
    cx.update(|window, cx| window.click("new-workspace", cx));
    settle(cx);

    cx.simulate_input("login");
    cx.update(|window, cx| window.click("new-workspace-take-web", cx));
    cx.update(|window, cx| window.click("new-workspace-modal-branch", cx));
    cx.simulate_input("feature/sign-in");
    assert_eq!(
        form.read_with(cx, |f, _| f.chosen().to_vec()),
        vec!["api".to_owned()]
    );

    cx.update(|window, cx| window.click("create-workspace", cx));
    until(&shell, cx, "the workspace is made", |cx| {
        !form.read_with(cx, |f, _| f.is_open() || f.creating().is_some())
    });
    let shown = user
        .call("workspace.show", json!({"project": "duo", "name": "login"}))
        .unwrap();
    assert_eq!(shown["branch"], "feature/sign-in", "{shown}");
    let taken: Vec<&str> = shown["repositories"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r.as_str().or(r["path"].as_str()).unwrap())
        .collect();
    assert_eq!(taken, ["api"], "{shown}");
}

#[gpui_kit::test]
fn the_project_at_the_root_of_the_picked_folder_is_named_after_its_folder(cx: &mut TestAppContext) {
    let user = user();
    let folder = user.path("work/shop");
    user.git_init(&folder);
    std::fs::write(folder.join("README.md"), "shop\n").unwrap();
    user.git(&folder, &["add", "README.md"]);
    user.git(&folder, &["commit", "--quiet", "-m", "start"]);
    let (shell, cx) = window(&user, Arc::new(user.connector()), 1280., cx);
    until(&shell, cx, "the window is read", |cx| {
        cx.update(|window, _| window.try_find("first-bot").is_some())
    });

    cx.update(|window, cx| window.click("add-project", cx));
    settle(cx);
    let form = shell.read_with(cx, |s, _| s.add_project_form().clone());
    cx.simulate_input(folder.to_str().unwrap());
    cx.simulate_keystrokes("enter");
    until(&shell, cx, "the repositories are detected", |cx| {
        form.read_with(cx, |f, _| f.detected().is_some())
    });
    settle(cx);

    assert_eq!(
        form.read_with(cx, |f, _| f.detected().unwrap().repositories.clone()),
        vec![".".to_owned()],
        "the daemon names the root `.`"
    );
    assert_eq!(
        text_of("add-project-holds", cx).as_deref(),
        Some("shop"),
        "the window names it after its folder"
    );
}

/// A throwaway repository with one commit, at `sub` of the user's folder.
fn repository_at(user: &User, sub: &str) -> PathBuf {
    let folder = user.path(sub);
    user.git_init(&folder);
    std::fs::write(folder.join("README.md"), "start\n").unwrap();
    user.git(&folder, &["add", "README.md"]);
    user.git(&folder, &["commit", "--quiet", "-m", "start"]);
    folder
}

/// The window with "Add a project" open on its folder field, and the form.
fn add_project_open<'a>(
    user: &User,
    cx: &'a mut TestAppContext,
) -> (
    Entity<Shell>,
    Entity<flottille_window::add_project::AddProject>,
    &'a mut VisualTestContext,
) {
    let (shell, cx) = window(user, Arc::new(user.connector()), 1280., cx);
    until(&shell, cx, "the window is read", |cx| {
        cx.update(|window, _| window.try_find("first-bot").is_some())
    });
    cx.update(|window, cx| window.click("add-project", cx));
    settle(cx);
    let form = shell.read_with(cx, |s, _| s.add_project_form().clone());
    assert!(form.read_with(cx, |f, _| f.is_open()));
    (shell, form, cx)
}

#[gpui_kit::test]
fn typing_a_folder_and_pausing_shows_what_it_holds_without_a_click(cx: &mut TestAppContext) {
    let user = user();
    let folder = repository_at(&user, "work/beta");
    let (shell, form, cx) = add_project_open(&user, cx);

    cx.simulate_input(folder.to_str().unwrap());
    assert!(
        form.read_with(cx, |f, _| f.detected().is_none()),
        "nothing is asked while the typing goes on"
    );
    until_time_passes(&shell, cx, "the folder is detected by itself", |cx| {
        form.read_with(cx, |f, _| f.detected().is_some())
    });
    settle(cx);

    let detected = form.read_with(cx, |f, _| f.detected().cloned().unwrap());
    assert_eq!(detected.name, "beta");
    assert_eq!(
        text_of("add-project-holds", cx).as_deref(),
        Some("beta"),
        "what it holds is shown under the field"
    );
    assert!(
        cx.update(|window, _| window.try_find("add-project-looking").is_none()),
        "the busy line is gone once it answered"
    );
    assert!(
        user.call("project.list", json!({})).unwrap()["projects"]
            .as_array()
            .unwrap()
            .is_empty(),
        "detecting registers nothing"
    );
}

#[gpui_kit::test]
fn a_folder_changed_again_before_the_answer_drops_the_old_answer(cx: &mut TestAppContext) {
    let user = user();
    let folder = repository_at(&user, "work/beta");
    let (shell, form, cx) = add_project_open(&user, cx);

    cx.simulate_input(folder.to_str().unwrap());
    until_time_passes(&shell, cx, "the first folder is detected", |cx| {
        form.read_with(cx, |f, _| f.detected().is_some())
    });
    let (asked, answer) = form.read_with(cx, |f, _| {
        let found = f.detected().cloned().unwrap();
        (
            f.generation(),
            json!({"name": found.name, "folder": found.folder, "repositories": found.repositories}),
        )
    });

    // The path changes again; the answer to the first one is still on its way.
    cx.simulate_input("-gone");
    assert!(
        form.read_with(cx, |f, _| f.detected().is_none()),
        "what was detected is for the path it was asked for"
    );
    form.update(cx, |f, cx| f.detect_answered(asked, Ok(answer), cx));
    assert!(
        form.read_with(cx, |f, _| f.detected().is_none()),
        "the old answer is dropped"
    );

    until_time_passes(&shell, cx, "the newer path is answered", |cx| {
        form.read_with(cx, |f, _| f.error().is_some())
    });
    assert!(form.read_with(cx, |f, _| f.detected().is_none()));
}

#[gpui_kit::test]
fn browse_detects_the_picked_folder_at_once(cx: &mut TestAppContext) {
    let user = user();
    let folder = repository_at(&user, "work/beta");
    let (shell, form, cx) = add_project_open(&user, cx);

    // `until` lets no time pass on the window's clock: only a detection asked for at once
    // answers in it.
    cx.update(|window, cx| {
        form.update(cx, |f, cx| f.set_folder(folder.clone(), window, cx));
    });
    until(
        &shell,
        cx,
        "the picked folder is detected without a pause",
        |cx| form.read_with(cx, |f, _| f.detected().is_some()),
    );
    assert_eq!(
        form.read_with(cx, |f, _| f.detected().unwrap().name.clone()),
        "beta"
    );
}

#[gpui_kit::test]
fn add_project_is_disabled_until_a_usable_result(cx: &mut TestAppContext) {
    let user = user();
    let folder = repository_at(&user, "work/beta");
    let (shell, form, cx) = add_project_open(&user, cx);
    let added = |user: &User| {
        user.call("project.list", json!({})).unwrap()["projects"]
            .as_array()
            .unwrap()
            .len()
    };
    assert_eq!(
        text_of("add-project-next", cx).as_deref(),
        Some("Add this project")
    );

    // Nothing typed, then typed but not yet answered: a click does nothing.
    cx.update(|window, cx| window.click("add-project-next", cx));
    cx.simulate_input(user.path("work/missing").to_str().unwrap());
    cx.update(|window, cx| window.click("add-project-next", cx));
    for _ in 0..40 {
        shell.update_in(cx, |shell, window, cx| shell.poll(window, cx));
        cx.run_until_parked();
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(added(&user), 0);
    assert!(
        form.read_with(cx, |f, _| f.detected().is_none() && f.error().is_none()),
        "the disabled button asks nothing either: only the pause does"
    );

    // A folder that cannot be a project: its reason is shown and the button stays disabled.
    until_time_passes(&shell, cx, "the missing folder is refused", |cx| {
        form.read_with(cx, |f, _| f.error().is_some())
    });
    settle(cx);
    cx.update(|window, cx| window.click("add-project-next", cx));
    settle(cx);
    assert_eq!(added(&user), 0);

    // A usable folder enables it.
    cx.update(|window, cx| {
        form.update(cx, |f, cx| f.set_folder(folder.clone(), window, cx));
    });
    until(&shell, cx, "the folder is detected", |cx| {
        form.read_with(cx, |f, _| f.detected().is_some())
    });
    settle(cx);
    assert!(form.read_with(cx, |f, _| f.error().is_none()));
    cx.update(|window, cx| window.click("add-project-next", cx));
    until(&shell, cx, "the project is added", |_| added(&user) == 1);
}

#[gpui_kit::test]
fn agent_steps_are_folded_until_clicked_and_stay_open_while_the_session_is_shown(
    cx: &mut TestAppContext,
) {
    let user = team_user();
    let (lead, _mcp, _) = lead_in_w(&user);
    let (shell, cx) = open_session(&user, &lead, 1280., cx);
    let page = session_page(&shell, cx);
    settle(cx);

    let call = |seq: u64, id: &str, name: &str| {
        made_up(
            seq,
            "agent.tool_call",
            json!({"id": id, "title": name, "status": "completed"}),
        )
    };
    read_events(
        &page,
        vec![call(1, "a", "fs_read"), call(2, "b", "fs_list")],
        cx,
    );
    frame(cx);
    unfold(&page, 0, cx);

    cx.update(|window, _| {
        assert_eq!(
            window.find("row-0-steps-toggle").label(),
            Some("2 steps · fs_list"),
            "how many, and the last one's name"
        );
        assert!(window.try_find("step-0-0").is_none(), "folded");
    });

    cx.update(|window, cx| window.click("row-0-steps-toggle", cx));
    settle(cx);
    cx.update(|window, _| {
        assert!(window.find("step-0-0").visible());
        assert!(window.find("step-0-1").visible());
    });

    // Opened, it stays so while the session goes on.
    live(&page, call(3, "c", "fs_edit"), cx);
    frame(cx);
    cx.update(|window, _| assert!(window.find("step-0-2").visible()));

    cx.update(|window, cx| window.click("row-0-steps-toggle", cx));
    settle(cx);
    cx.update(|window, _| {
        assert!(window.try_find("step-0-0").is_none());
        assert_eq!(
            window.find("row-0-steps-toggle").label(),
            Some("3 steps · fs_edit")
        );
    });
}

/// Types `text` in a rules editor, as the user would have: the field takes it and fires its change.
fn type_rules(
    editor: &Entity<flottille_window::rules::RulesEditor>,
    text: &str,
    cx: &mut VisualTestContext,
) {
    let field = editor
        .read_with(cx, |editor, _| editor.field().cloned())
        .unwrap();
    cx.update(|window, cx| field.update(cx, |field, cx| field.set_value(text, window, cx)));
    cx.run_until_parked();
}

#[gpui_kit::test]
fn the_rules_page_edits_the_rules_of_every_project_saves_them_and_resets_them_to_the_default(
    cx: &mut TestAppContext,
) {
    use flottille_window::rules::Source;
    let user = user();
    project(&user, "atlas");
    let default = user.call("rules.show", json!({})).unwrap()["default"]
        .as_str()
        .unwrap()
        .to_owned();
    let (shell, cx) = window(&user, Arc::new(user.connector()), 1280., cx);
    // Tall enough to show the whole page: a click reaches only what is on screen.
    cx.simulate_resize(size(px(1280.), px(2400.)));
    let page = open_settings(&shell, cx);
    choose_settings_tab("agents", cx);
    let editor = page.read_with(cx, |page, _| page.rules().clone());
    until(&shell, cx, "the default rules are shown", |cx| {
        editor.read_with(cx, |e, _| e.shown().is_some())
    });
    settle(cx);

    // The editor shows Flottille's default, says where a change goes, and has nothing to reset.
    assert_eq!(
        editor.read_with(cx, |e, cx| e.typed(cx)),
        Some(default.clone())
    );
    editor.read_with(cx, |e, _| {
        assert_eq!(e.shown().unwrap().source, Source::Default);
        assert!(!e.is_own());
    });
    cx.update(|window, _| {
        assert_eq!(
            window.find("rules-tag").label(),
            Some("Flottille's own"),
            "no chip says default"
        );
        assert!(window.find("rules-text-").visible());
        assert!(
            window.try_find("rules-reach-").is_none(),
            "no line under the editor repeats when the rules reach the agents"
        );
        assert!(
            window.try_find("rules-save-").is_none(),
            "Save shows once there is a change"
        );
        assert!(window.find("rules-reset-").visible());
    });

    type_rules(&editor, "Answer in French.", cx);
    settle(cx);
    assert!(editor.read_with(cx, |e, cx| e.is_edited(cx)));
    cx.update(|window, cx| window.click("rules-save-", cx));
    until(&shell, cx, "the rules are saved", |cx| {
        editor.read_with(cx, |e, _| e.is_own())
    });
    assert_eq!(
        std::fs::read_to_string(user.path("config/flottille/rules.md")).unwrap(),
        "Answer in French."
    );
    assert!(!editor.read_with(cx, |e, cx| e.is_edited(cx)));
    assert_eq!(
        toasts(&shell, cx),
        Vec::<String>::new(),
        "the page shows it"
    );

    // A new session gets them.
    let agent = start(&user, "atlas", None, "hello");
    let text = user.call("agent.show", json!({"agent": agent})).unwrap()["agent"]["instructions"]
        .as_str()
        .unwrap()
        .to_owned();
    assert!(
        text.contains("# How to work\n\nAnswer in French."),
        "{text}"
    );

    cx.update(|window, cx| window.click("rules-reset-", cx));
    until(&shell, cx, "the rules are reset", |cx| {
        editor.read_with(cx, |e, _| !e.is_own())
    });
    assert_eq!(editor.read_with(cx, |e, cx| e.typed(cx)), Some(default));
    assert!(!user.path("config/flottille/rules.md").exists());
}

#[gpui_kit::test]
fn a_project_s_settings_have_a_rules_section_that_adds_to_the_global_rules_and_resets(
    cx: &mut TestAppContext,
) {
    use flottille_window::rules::Source;
    let user = user();
    project(&user, "atlas");
    user.call("rules.set", json!({"text": "Answer in French."}))
        .unwrap();
    let (shell, cx) = window(&user, Arc::new(user.connector()), 1280., cx);
    cx.simulate_resize(size(px(1280.), px(2400.)));
    let page = open_project_settings(&shell, "atlas", cx);
    choose_tab("rules", cx);
    let editor = page.read_with(cx, |page, _| page.rules().clone());
    until(&shell, cx, "the rules are shown", |cx| {
        editor.read_with(cx, |e, _| e.shown().is_some())
    });
    settle(cx);

    // Without rules of its own the project follows the global ones: its editor is empty, to
    // be filled with what is particular to the project.
    editor.read_with(cx, |e, _| {
        assert_eq!(e.project(), Some("atlas"));
        assert_eq!(e.shown().unwrap().source, Source::Global);
        assert!(!e.is_own());
    });
    assert_eq!(
        editor.read_with(cx, |e, cx| e.typed(cx)),
        Some(String::new())
    );
    assert!(!editor.read_with(cx, |e, cx| e.savable(cx)));
    cx.update(|window, _| {
        assert!(window.find("rules-text-atlas").visible());
        assert!(window.find("rules-reach-atlas").visible());
    });

    type_rules(&editor, "Name branches feat/<n>.", cx);
    // Save unfolds beside the change before it is clicked.
    settle(cx);
    cx.update(|window, cx| window.click("rules-save-atlas", cx));
    until(&shell, cx, "the project's rules are saved", |cx| {
        editor.read_with(cx, |e, _| e.is_own())
    });
    let file = std::fs::read_to_string(user.project_file("atlas")).unwrap();
    assert!(file.contains("Name branches feat/<n>."), "{file}");
    // The user's own are untouched.
    assert_eq!(
        user.call("rules.show", json!({})).unwrap()["text"],
        "Answer in French."
    );

    cx.update(|window, cx| window.click("rules-reset-atlas", cx));
    until(
        &shell,
        cx,
        "the project follows the global rules alone again",
        |cx| editor.read_with(cx, |e, _| !e.is_own()),
    );
    assert_eq!(
        editor.read_with(cx, |e, cx| e.typed(cx)),
        Some(String::new())
    );
    assert!(
        !std::fs::read_to_string(user.project_file("atlas"))
            .unwrap()
            .contains("feat/")
    );
}

#[gpui_kit::test]
fn a_project_s_rules_line_folds_away_with_its_own_rules_and_comes_back_with_the_reset(
    cx: &mut TestAppContext,
) {
    let user = user();
    project(&user, "atlas");
    user.call("rules.set", json!({"text": "Answer in French."}))
        .unwrap();
    let (shell, cx) = window(&user, Arc::new(user.connector()), 1280., cx);
    cx.simulate_resize(size(px(1280.), px(2400.)));
    let page = open_project_settings(&shell, "atlas", cx);
    choose_tab("rules", cx);
    let editor = page.read_with(cx, |page, _| page.rules().clone());
    until(&shell, cx, "the rules are shown", |cx| {
        editor.read_with(cx, |e, _| e.shown().is_some())
    });
    settle(cx);
    let line = |cx: &mut VisualTestContext| {
        cx.update(|window, _| {
            window
                .try_find("rules-reach-atlas")
                .map(|found| found.visible())
        })
    };
    assert_eq!(line(cx), Some(true), "the rules to write say how");

    type_rules(&editor, "Name branches feat/<n>.", cx);
    settle(cx);
    cx.update(|window, cx| window.click("rules-save-atlas", cx));
    until(&shell, cx, "the project's rules are saved", |cx| {
        editor.read_with(cx, |e, _| e.is_own())
    });
    // The line folds and fades: it is still there, a frame is asked, and then it is gone.
    assert_eq!(line(cx), Some(true), "still folding");
    assert!(pending_frames(cx) > 0, "its fold is animated");
    settle(cx);
    assert_ne!(line(cx), Some(true), "folded away");
    assert_eq!(pending_frames(cx), 0, "nothing is redrawn at rest");

    cx.update(|window, cx| window.click("rules-reset-atlas", cx));
    until(
        &shell,
        cx,
        "the project follows the global rules again",
        |cx| editor.read_with(cx, |e, _| !e.is_own()),
    );
    assert!(pending_frames(cx) > 0, "its unfolding is animated");
    settle(cx);
    assert_eq!(line(cx), Some(true), "it comes back");
    assert_eq!(pending_frames(cx), 0, "nothing is redrawn at rest");
}

#[gpui_kit::test]
fn a_project_s_settings_show_the_global_rules_folded_above_its_editor(cx: &mut TestAppContext) {
    let user = user();
    project(&user, "atlas");
    user.call("rules.set", json!({"text": "Answer in French."}))
        .unwrap();
    let (shell, cx) = window(&user, Arc::new(user.connector()), 1280., cx);
    cx.simulate_resize(size(px(1280.), px(2400.)));
    let page = open_project_settings(&shell, "atlas", cx);
    choose_tab("rules", cx);
    let editor = page.read_with(cx, |page, _| page.rules().clone());
    until(&shell, cx, "the rules are shown", |cx| {
        editor.read_with(cx, |e, _| e.shown().is_some())
    });
    settle(cx);

    // Folded by default: the header is there, the text is not.
    cx.update(|window, _| {
        assert!(window.find("rules-global-toggle-atlas").visible());
        assert!(window.try_find("rules-global-text-atlas").is_none());
    });

    // It unfolds, read only: the user's text, and a way to edit it where it lives.
    cx.update(|window, cx| window.click("rules-global-toggle-atlas", cx));
    settle(cx);
    cx.update(|window, _| {
        assert!(window.find("rules-global-text-atlas").visible());
        assert!(window.find("rules-global-edit-atlas").visible());
    });
    assert_eq!(
        editor.read_with(cx, |e, cx| e.typed(cx)),
        Some(String::new())
    );

    assert_eq!(pending_frames(cx), 0, "nothing is redrawn at rest");
    cx.update(|window, cx| window.click("rules-global-edit-atlas", cx));
    settle(cx);
    assert!(
        settings_shown(cx).contains(&"rules"),
        "Agents, scrolled to the rules"
    );
    cx.update(|window, _| assert!(window.find("rules-text-").visible()));
    assert_agents_alone(&shell, cx);
}

#[gpui_kit::test]
fn a_project_s_settings_switch_to_use_only_its_rules(cx: &mut TestAppContext) {
    let user = user();
    project(&user, "atlas");
    user.call("rules.set", json!({"text": "Answer in French."}))
        .unwrap();
    user.call(
        "rules.set",
        json!({"project": "atlas", "text": "Answer in Spanish."}),
    )
    .unwrap();
    let (shell, cx) = window(&user, Arc::new(user.connector()), 1280., cx);
    cx.simulate_resize(size(px(1280.), px(2400.)));
    let page = open_project_settings(&shell, "atlas", cx);
    choose_tab("rules", cx);
    let editor = page.read_with(cx, |page, _| page.rules().clone());
    until(&shell, cx, "the rules are shown", |cx| {
        editor.read_with(cx, |e, _| e.shown().is_some())
    });
    settle(cx);

    cx.update(|window, _| {
        let switch = window.find("rules-alone-atlas");
        assert!(switch.visible());
        assert!(window.find("rules-alone-atlas-label").visible());
    });
    assert!(
        !user
            .call("rules.show", json!({"project": "atlas"}))
            .unwrap()["alone"]
            .as_bool()
            .unwrap()
    );

    cx.update(|window, cx| window.click("rules-alone-atlas", cx));
    until(&shell, cx, "the switch is saved", |cx| {
        editor.read_with(cx, |e, _| e.is_alone())
    });
    settle(cx);
    let file = std::fs::read_to_string(user.project_file("atlas")).unwrap();
    assert!(file.contains("rules_alone = true"), "{file}");
    assert_eq!(pending_frames(cx), 0, "nothing is redrawn at rest");
    // The text is kept, and the editor still shows it.
    assert_eq!(
        editor.read_with(cx, |e, cx| e.typed(cx)),
        Some("Answer in Spanish.".to_owned())
    );
    cx.update(|window, cx| window.click("rules-alone-atlas", cx));
    until(&shell, cx, "the switch is saved again", |cx| {
        editor.read_with(cx, |e, _| !e.is_alone())
    });
    let file = std::fs::read_to_string(user.project_file("atlas")).unwrap();
    assert!(!file.contains("rules_alone"), "{file}");

    // Alone again: the agent started now is not told the global rules.
    cx.update(|window, cx| window.click("rules-alone-atlas", cx));
    until(&shell, cx, "the switch is saved once more", |cx| {
        editor.read_with(cx, |e, _| e.is_alone())
    });
    let agent = start(&user, "atlas", None, "hello");
    let text = user.call("agent.show", json!({"agent": agent})).unwrap()["agent"]["instructions"]
        .as_str()
        .unwrap()
        .to_owned();
    assert!(
        !text.contains("French") && text.contains("Answer in Spanish."),
        "{text}"
    );
}

#[gpui_kit::test]
fn the_switch_keeps_the_rules_being_typed(cx: &mut TestAppContext) {
    let user = user();
    project(&user, "atlas");
    user.call("rules.set", json!({"text": "Answer in French."}))
        .unwrap();
    let (shell, cx) = window(&user, Arc::new(user.connector()), 1280., cx);
    cx.simulate_resize(size(px(1280.), px(2400.)));
    let page = open_project_settings(&shell, "atlas", cx);
    choose_tab("rules", cx);
    let editor = page.read_with(cx, |page, _| page.rules().clone());
    until(&shell, cx, "the rules are shown", |cx| {
        editor.read_with(cx, |e, _| e.shown().is_some())
    });
    settle(cx);

    // Typing is not saved, and the switch does not throw it away.
    type_rules(&editor, "Name branches feat/<n>.", cx);
    cx.update(|window, cx| window.click("rules-alone-atlas", cx));
    until(&shell, cx, "the switch is saved", |cx| {
        editor.read_with(cx, |e, _| e.is_alone())
    });
    settle(cx);
    assert_eq!(
        editor.read_with(cx, |e, cx| e.typed(cx)),
        Some("Name branches feat/<n>.".to_owned())
    );
    let file = std::fs::read_to_string(user.project_file("atlas")).unwrap_or_default();
    assert!(!file.contains("feat/"), "{file}");
    assert_eq!(
        toasts(&shell, cx),
        Vec::<String>::new(),
        "the switch shows it"
    );
}

#[gpui_kit::test]
fn a_project_s_settings_say_when_its_rules_repeat_the_global_ones(cx: &mut TestAppContext) {
    let user = user();
    project(&user, "atlas");
    user.call("rules.set", json!({"text": "Answer in French."}))
        .unwrap();
    user.call(
        "rules.set",
        json!({"project": "atlas", "text": "Answer in French.\n\nName branches feat/<n>."}),
    )
    .unwrap();
    let (shell, cx) = window(&user, Arc::new(user.connector()), 1280., cx);
    cx.simulate_resize(size(px(1280.), px(2400.)));
    let page = open_project_settings(&shell, "atlas", cx);
    choose_tab("rules", cx);
    let editor = page.read_with(cx, |page, _| page.rules().clone());
    until(&shell, cx, "the rules are shown", |cx| {
        editor.read_with(cx, |e, _| e.shown().is_some())
    });
    settle(cx);

    cx.update(|window, _| {
        let note = window.find("rules-repeats-atlas");
        assert!(note.visible());
        assert_eq!(
            note.label(),
            Some("These rules repeat the global ones; you can remove that part.")
        );
    });

    // Removing the copy ends the note.
    type_rules(&editor, "Name branches feat/<n>.", cx);
    // Save unfolds beside the change before it is clicked.
    settle(cx);
    cx.update(|window, cx| window.click("rules-save-atlas", cx));
    until(&shell, cx, "the note goes", |cx| {
        let repeats = user
            .call("rules.show", json!({"project": "atlas"}))
            .unwrap()["repeats"]
            == true;
        !repeats && editor.read_with(cx, |e, cx| !e.is_edited(cx))
    });
    settle(cx);
    cx.update(|window, _| assert!(window.try_find("rules-repeats-atlas").is_none()));
}

#[gpui_kit::test]
fn the_rules_editor_says_when_rules_edited_by_hand_were_cut(cx: &mut TestAppContext) {
    let user = user();
    project(&user, "atlas");
    std::fs::create_dir_all(user.path("config/flottille")).unwrap();
    std::fs::write(
        user.path("config/flottille/rules.md"),
        format!("{}TAIL", "x".repeat(8_000)),
    )
    .unwrap();
    let (shell, cx) = window(&user, Arc::new(user.connector()), 1280., cx);
    cx.simulate_resize(size(px(1280.), px(2400.)));
    let page = open_settings(&shell, cx);
    choose_settings_tab("agents", cx);
    let editor = page.read_with(cx, |page, _| page.rules().clone());
    until(&shell, cx, "the rules are shown", |cx| {
        editor.read_with(cx, |e, _| e.shown().is_some())
    });
    settle(cx);

    let cut = editor.read_with(cx, |e, _| e.shown().unwrap().cut.clone());
    let cut = cut.expect("the cut is said");
    assert!(
        cut.contains("8004 characters") && cut.contains("8000"),
        "{cut}"
    );
    scroll_settings_to(&shell, cx, "rules-cut-");
    cx.update(|window, _| assert!(window.find("rules-cut-").visible()));
    // The editor holds what agents get; saving it makes the file fit.
    assert!(editor.read_with(cx, |e, cx| e.savable(cx)));
    scroll_settings_to(&shell, cx, "rules-save-");
    cx.update(|window, cx| window.click("rules-save-", cx));
    until(&shell, cx, "the cut rules are saved", |cx| {
        editor.read_with(cx, |e, _| e.shown().unwrap().cut.is_none())
    });
    assert_eq!(
        std::fs::read_to_string(user.path("config/flottille/rules.md")).unwrap(),
        "x".repeat(8_000)
    );
}

// ── Tasks and setup in the project's settings, Run on its page (#131) ─────────────────────────

fn tasks_section(
    shell: &Entity<Shell>,
    cx: &mut VisualTestContext,
) -> Entity<flottille_window::tasks::TasksSection> {
    settings_of(shell, cx)
        .expect("the project's settings")
        .read_with(cx, |page, _| page.tasks().clone())
}

fn setup_section(
    shell: &Entity<Shell>,
    cx: &mut VisualTestContext,
) -> Entity<flottille_window::setup::SetupSection> {
    settings_of(shell, cx)
        .expect("the project's settings")
        .read_with(cx, |page, _| page.setup().clone())
}

fn tasks_listed(
    shell: &Entity<Shell>,
    cx: &mut VisualTestContext,
) -> Vec<flottille_window::tasks::TaskInfo> {
    tasks_section(shell, cx).read_with(cx, |s, _| s.tasks().unwrap_or_default().to_vec())
}

fn steps_listed(
    shell: &Entity<Shell>,
    cx: &mut VisualTestContext,
) -> Vec<flottille_core::project::SetupStep> {
    setup_section(shell, cx).read_with(cx, |s, _| s.steps().unwrap_or_default().to_vec())
}

#[gpui_kit::test]
fn the_project_s_settings_show_skills_commands_tasks_and_setup_each_in_its_tab(
    cx: &mut TestAppContext,
) {
    let user = user();
    project(&user, "atlas");
    let (shell, cx) = window(&user, Arc::new(user.connector()), 1280., cx);
    sections_of(&shell, "atlas", "skills", cx);
    until(&shell, cx, "the sections are read", |cx| {
        settings_of(&shell, cx).is_some_and(|page| page.read_with(cx, |p, cx| p.has_read(cx)))
    });
    settle(cx);
    for (tab, add, empty) in [
        ("skills", "add-skill", "no-skills"),
        ("commands", "add-command", "no-commands"),
        ("tasks", "add-task", "no-tasks"),
        ("setup", "add-setup", "no-setup"),
    ] {
        choose_tab(tab, cx);
        cx.update(|window, _| {
            assert!(window.find(add).visible(), "{add} in {tab}");
            assert!(window.find(empty).visible(), "{empty} in {tab}");
        });
    }
    choose_tab("rules", cx);
    cx.update(|window, _| assert!(window.find("rules-text-atlas").visible()));
}

#[gpui_kit::test]
fn a_task_is_added_edited_and_removed_from_the_tasks_section(cx: &mut TestAppContext) {
    let user = user();
    project(&user, "atlas");
    let (shell, cx) = window(&user, Arc::new(user.connector()), 1280., cx);
    sections_of(&shell, "atlas", "tasks", cx);
    let section = tasks_section(&shell, cx);

    cx.update(|window, cx| window.click("add-task", cx));
    settle(cx);
    let (name, line) = section.read_with(cx, |s, _| {
        (
            s.name_field().unwrap().clone(),
            s.line_field().unwrap().clone(),
        )
    });
    cx.update(|window, cx| {
        name.update(cx, |f, cx| f.set_value("test", window, cx));
        line.update(cx, |f, cx| f.set_value("cargo test | tee log", window, cx));
    });
    cx.update(|window, cx| window.click("task-flag-check", cx));
    cx.update(|window, cx| window.click("save-task", cx));
    // Shell syntax: the daemon refuses, the form says why and stays open.
    until(&shell, cx, "the refusal is shown", |cx| {
        section.read_with(cx, |s, _| s.form_error().is_some())
    });
    assert!(section.read_with(cx, |s, _| s.is_open()));
    cx.update(|window, cx| line.update(cx, |f, cx| f.set_value("cargo test", window, cx)));
    cx.update(|window, cx| window.click("save-task", cx));
    until(&shell, cx, "the task is listed", |cx| {
        !tasks_listed(&shell, cx).is_empty()
    });
    let listed = tasks_listed(&shell, cx);
    assert_eq!(
        (
            listed[0].name.as_str(),
            listed[0].line.as_str(),
            listed[0].check
        ),
        ("test", "cargo test", true)
    );
    let file = || std::fs::read_to_string(user.project_file("atlas")).unwrap();
    assert!(file().contains("[tasks.test]"), "{}", file());
    settle(cx);

    // A click on the row edits it.
    cx.update(|window, cx| window.click("task-test", cx));
    until(&shell, cx, "the form is open on it", |cx| {
        section.read_with(cx, |s, _| s.is_open())
    });
    settle(cx);
    cx.update(|window, cx| line.update(cx, |f, cx| f.set_value("cargo test --all", window, cx)));
    cx.update(|window, cx| window.click("save-task", cx));
    until(&shell, cx, "the file says so", |_| {
        file().contains("line = \"cargo test --all\"")
    });
    until(&shell, cx, "the list follows", |cx| {
        tasks_listed(&shell, cx)
            .first()
            .is_some_and(|t| t.line == "cargo test --all")
    });
    settle(cx);

    cx.update(|window, cx| window.click("task-more-test", cx));
    settle(cx);
    cx.update(|window, cx| window.click("remove-task-test", cx));
    settle(cx);

    assert!(
        file().contains("[tasks.test]"),
        "a removal needs a second click"
    );
    cx.update(|window, cx| window.click("task-removal-action", cx));
    until(&shell, cx, "the list is empty", |cx| {
        tasks_listed(&shell, cx).is_empty()
    });
    assert!(!file().contains("tasks"), "{}", file());
}

/// Opens the "Copy to…" dialog of the task `test` of the tasks section.
fn copy_dialog_of_test(shell: &Entity<Shell>, cx: &mut VisualTestContext) {
    until(shell, cx, "the task is listed", |cx| {
        !tasks_listed(shell, cx).is_empty()
    });
    settle(cx);
    cx.update(|window, cx| window.click("task-more-test", cx));
    settle(cx);
    cx.update(|window, _| assert!(window.find("copy-task-test").visible()));
    cx.update(|window, cx| window.click("copy-task-test", cx));
    settle(cx);
}

#[gpui_kit::test]
fn a_task_s_menu_copies_it_to_another_project_and_a_toast_names_it(cx: &mut TestAppContext) {
    let user = user();
    project(&user, "atlas");
    project(&user, "beacon");
    project(&user, "cedar");
    user.call(
        "task.add",
        json!({"project": "atlas", "name": "test", "line": "cargo test", "check": true}),
    )
    .unwrap();
    let (shell, cx) = window(&user, Arc::new(user.connector()), 1280., cx);
    sections_of(&shell, "atlas", "tasks", cx);
    let section = tasks_section(&shell, cx);

    copy_dialog_of_test(&shell, cx);
    assert!(section.read_with(cx, |s, _| s.is_copying()));
    cx.update(|window, _| {
        // The other projects, not the one the task is in.
        assert!(window.find("copy-task-to-beacon").visible());
        assert!(window.find("copy-task-to-cedar").visible());
        assert!(
            window
                .try_find("copy-task-to-atlas")
                .is_none_or(|row| !row.visible())
        );
        assert!(
            window
                .try_find("task-copy-none-line")
                .is_none_or(|line| !line.visible())
        );
    });

    cx.update(|window, cx| window.click("copy-task-to-beacon", cx));
    toast_said(&shell, "Task test copied to beacon", cx);
    settle(cx);
    assert!(!section.read_with(cx, |s, _| s.is_copying()));
    let file = |name: &str| std::fs::read_to_string(user.project_file(name)).unwrap();
    assert!(
        file("beacon").contains("[tasks.test]"),
        "{}",
        file("beacon")
    );
    assert!(file("beacon").contains("line = \"cargo test\""));
    assert!(file("beacon").contains("check = true"));
    assert!(!file("cedar").contains("tasks"), "{}", file("cedar"));
}

#[gpui_kit::test]
fn the_copy_dialog_says_once_that_there_is_no_other_project(cx: &mut TestAppContext) {
    let user = user();
    project(&user, "atlas");
    user.call(
        "task.add",
        json!({"project": "atlas", "name": "test", "line": "cargo test"}),
    )
    .unwrap();
    let (shell, cx) = window(&user, Arc::new(user.connector()), 1280., cx);
    sections_of(&shell, "atlas", "tasks", cx);

    copy_dialog_of_test(&shell, cx);
    cx.update(|window, _| {
        assert!(window.find("task-copy-none-line").visible());
        assert!(
            window
                .try_find("task-copy-list")
                .is_none_or(|list| !list.visible())
        );
    });
}

#[gpui_kit::test]
fn a_name_the_other_project_has_is_refused_in_a_toast(cx: &mut TestAppContext) {
    let user = user();
    project(&user, "atlas");
    project(&user, "beacon");
    for (name, line) in [("atlas", "cargo test"), ("beacon", "make test")] {
        user.call(
            "task.add",
            json!({"project": name, "name": "test", "line": line}),
        )
        .unwrap();
    }
    let (shell, cx) = window(&user, Arc::new(user.connector()), 1280., cx);
    sections_of(&shell, "atlas", "tasks", cx);
    let before = std::fs::read_to_string(user.project_file("beacon")).unwrap();

    copy_dialog_of_test(&shell, cx);
    cx.update(|window, cx| window.click("copy-task-to-beacon", cx));
    toast_said(&shell, "Task test was not copied to beacon", cx);
    assert_eq!(
        std::fs::read_to_string(user.project_file("beacon")).unwrap(),
        before
    );
}

#[gpui_kit::test]
fn a_task_s_ready_and_address_are_chosen_in_its_form(cx: &mut TestAppContext) {
    use flottille_window::tasks::{AddressKind, ReadyKind};
    let user = user();
    project(&user, "atlas");
    let (shell, cx) = window(&user, Arc::new(user.connector()), 1280., cx);
    sections_of(&shell, "atlas", "tasks", cx);
    let section = tasks_section(&shell, cx);

    cx.update(|window, cx| window.click("add-task", cx));
    settle(cx);
    cx.update(|window, _| {
        assert!(window.find("task-ready-switch-label").visible());
        assert!(window.find("task-url-switch-label").visible());
        for hidden in [
            "task-ready-line-block",
            "task-ready-line",
            "task-url-command",
        ] {
            assert!(
                window.try_find(hidden).is_none_or(|b| !b.visible()),
                "{hidden}: nothing while nothing is said"
            );
        }
    });
    let (name, line) = section.read_with(cx, |s, _| {
        (
            s.name_field().unwrap().clone(),
            s.line_field().unwrap().clone(),
        )
    });
    cx.update(|window, cx| {
        name.update(cx, |f, cx| f.set_value("web", window, cx));
        line.update(cx, |f, cx| f.set_value("npm run dev", window, cx));
    });
    cx.update(|window, cx| window.click("task-ready-switch", cx));
    cx.update(|window, cx| window.click("task-url-switch", cx));
    settle(cx);
    cx.update(|window, cx| window.click("task-ready-line", cx));
    cx.update(|window, cx| window.click("task-url-command", cx));
    settle(cx);
    cx.update(|window, _| {
        assert!(window.find("task-ready-line-block").visible());
        assert!(window.find("task-url-command-block").visible());
        // Each field is `space::MD` under the choice that asks for it, not against it.
        for (choice, field) in [
            ("task-ready-command", "task-ready-line-block"),
            ("task-url-command", "task-url-command-block"),
        ] {
            assert_eq!(
                window.find(field).bounds().top() - window.find(choice).bounds().bottom(),
                gpui_design_system::space::MD,
                "{field}"
            );
        }
    });
    let (ready, url) = section.read_with(cx, |s, _| {
        (
            s.ready_field(ReadyKind::Line).unwrap().clone(),
            s.url_field(AddressKind::Command).unwrap().clone(),
        )
    });
    cx.update(|window, cx| {
        ready.update(cx, |f, cx| f.set_value("ready in", window, cx));
        url.update(cx, |f, cx| f.set_value("portless get web", window, cx));
    });
    cx.update(|window, cx| window.click("save-task", cx));

    let file = || std::fs::read_to_string(user.project_file("atlas")).unwrap();
    until(&shell, cx, "the file says so", |_| {
        file().contains(r#"ready = { line = "ready in" }"#)
    });
    assert!(
        file().contains(r#"url = { command = "portless get web" }"#),
        "{}",
        file()
    );
    until(&shell, cx, "the task is listed", |cx| {
        !tasks_listed(&shell, cx).is_empty()
    });
    settle(cx);

    // Edited, the form shows what the task says, and nothing said is nothing written.
    cx.update(|window, cx| window.click("task-web", cx));
    until(&shell, cx, "the form is open on it", |cx| {
        section.read_with(cx, |s, _| s.is_open())
    });
    settle(cx);
    let shown = section.read_with(cx, |s, cx| {
        (
            s.ready_kind(),
            s.ready_field(ReadyKind::Line)
                .unwrap()
                .read(cx)
                .value()
                .to_string(),
        )
    });
    assert_eq!(shown, (Some(ReadyKind::Line), "ready in".to_owned()));
    cx.update(|window, cx| window.click("task-ready-switch", cx));
    settle(cx);
    assert_eq!(section.read_with(cx, |s, _| s.ready_kind()), None);
    cx.update(|window, _| {
        assert!(
            window
                .try_find("task-ready-line-block")
                .is_none_or(|b| !b.visible()),
            "its field folds away with the switch"
        );
    });
    cx.update(|window, cx| window.click("task-url-address", cx));
    let url = section.read_with(cx, |s, _| {
        s.url_field(AddressKind::Address).unwrap().clone()
    });
    cx.update(|window, cx| {
        url.update(cx, |f, cx| {
            f.set_value("https://{workspace}.atlas.localhost", window, cx)
        })
    });
    cx.update(|window, cx| window.click("save-task", cx));
    until(&shell, cx, "the file says so", |_| {
        file().contains(r#"url = "https://{workspace}.atlas.localhost""#)
    });
    assert!(!file().contains("ready"), "{}", file());
}

#[gpui_kit::test]
fn a_task_s_down_is_shown_and_saved_in_its_form_beside_its_ready(cx: &mut TestAppContext) {
    let user = user();
    project(&user, "atlas");
    user.call(
        "task.add",
        json!({"project": "atlas", "name": "web", "line": "npm run dev", "serve": true,
            "ready": {"line": "up"}, "down": {"line": "crashed"}}),
    )
    .unwrap();
    let (shell, cx) = window(&user, Arc::new(user.connector()), 1280., cx);
    sections_of(&shell, "atlas", "tasks", cx);
    let section = tasks_section(&shell, cx);
    until(&shell, cx, "the task is listed", |cx| {
        !tasks_listed(&shell, cx).is_empty()
    });
    settle(cx);
    let block_height = |cx: &mut VisualTestContext| {
        cx.update(|window, _| {
            window
                .try_find("task-down-block")
                .filter(|block| block.visible())
                .map(|block| f32::from(block.bounds().size.height))
        })
    };
    let down_text = |cx: &mut VisualTestContext| {
        section.read_with(cx, |s, cx| {
            s.down_field().unwrap().read(cx).value().to_string()
        })
    };

    // Edited, the form shows the down the task says, under its ready.
    cx.update(|window, cx| window.click("task-web", cx));
    until(&shell, cx, "the form is open on it", |cx| {
        section.read_with(cx, |s, _| s.is_open())
    });
    settle(cx);
    assert_eq!(down_text(cx), "crashed");
    let full = block_height(cx).expect("the down field, beside the ready one");
    cx.update(|window, _| {
        assert_eq!(
            window.find("task-down-text-label").label(),
            Some("Down once a line holds")
        );
        assert!(
            window.find("task-down-block").bounds().top()
                > window.find("task-ready-line-block").bounds().top(),
            "under the ready field"
        );
    });

    // Without a ready there is no down: its field folds away with the switch, and unfolds back.
    cx.update(|window, cx| window.click("task-ready-switch", cx));
    advance(cx, gpui_design_system::motion::PANEL / 3);
    let folding = block_height(cx).expect("still drawn while it folds");
    assert!(
        0. < folding && folding < full,
        "it folds: {folding} of {full}"
    );
    settle(cx);
    assert_eq!(block_height(cx), None);
    cx.update(|window, cx| window.click("task-ready-switch", cx));
    advance(cx, gpui_design_system::motion::PANEL / 3);
    let coming = block_height(cx).expect("it unfolds");
    assert!(
        0. < coming && coming < full,
        "it unfolds: {coming} of {full}"
    );
    settle(cx);
    assert_eq!(block_height(cx), Some(full));

    // Changed, it is saved; emptied, it is removed.
    let field = section.read_with(cx, |s, _| s.down_field().unwrap().clone());
    let file = || std::fs::read_to_string(user.project_file("atlas")).unwrap();
    cx.update(|window, cx| {
        field.update(cx, |f, cx| {
            f.set_value("Waiting for file changes", window, cx)
        })
    });
    cx.update(|window, cx| window.click("save-task", cx));
    until(&shell, cx, "the file says so", |_| {
        file().contains(r#"down = { line = "Waiting for file changes" }"#)
    });
    assert!(file().contains(r#"ready = { line = "up" }"#), "{}", file());
    until(&shell, cx, "the list read again", |cx| {
        !section.read_with(cx, |s, _| s.is_open())
            && tasks_listed(&shell, cx)[0].down.as_deref() == Some("Waiting for file changes")
    });
    settle(cx);
    cx.update(|window, cx| window.click("task-web", cx));
    until(&shell, cx, "the form is open on it again", |cx| {
        section.read_with(cx, |s, _| s.is_open())
    });
    settle(cx);
    assert_eq!(down_text(cx), "Waiting for file changes");
    cx.update(|window, cx| field.update(cx, |f, cx| f.set_value("", window, cx)));
    cx.update(|window, cx| window.click("save-task", cx));
    until(&shell, cx, "the file no longer says it", |_| {
        !file().contains("down =")
    });
    assert!(file().contains(r#"ready = { line = "up" }"#), "{}", file());
}

#[gpui_kit::test]
fn setup_steps_are_added_reordered_and_removed_in_the_setup_section(cx: &mut TestAppContext) {
    let user = user();
    project(&user, "atlas");
    let (shell, cx) = window(&user, Arc::new(user.connector()), 1280., cx);
    sections_of(&shell, "atlas", "setup", cx);
    let section = setup_section(&shell, cx);

    // A copy of the .env files, in each repository.
    cx.update(|window, cx| window.click("add-setup", cx));
    settle(cx);
    let value = section.read_with(cx, |s, _| s.value_field().unwrap().clone());
    cx.update(|window, cx| value.update(cx, |f, cx| f.set_value(".env .env.*", window, cx)));
    cx.update(|window, cx| window.click("setup-where", cx));
    settle(cx);
    cx.update(|window, cx| window.click("setup-where-each", cx));
    settle(cx);
    cx.update(|window, cx| window.click("save-setup", cx));
    until(&shell, cx, "the step is listed", |cx| {
        steps_listed(&shell, cx).len() == 1
    });
    settle(cx);

    // Then a run, with its time limit; a shell line is refused first.
    cx.update(|window, cx| window.click("add-setup", cx));
    settle(cx);
    cx.update(|window, cx| window.click("setup-kind", cx));
    settle(cx);
    cx.update(|window, cx| window.click("setup-kind-run", cx));
    settle(cx);
    cx.update(|window, cx| {
        value.update(cx, |f, cx| f.set_value("npm ci && npm test", window, cx));
    });
    cx.update(|window, cx| window.click("setup-limit", cx));
    settle(cx);
    cx.update(|window, cx| window.click("setup-limit-120", cx));
    settle(cx);
    assert_eq!(section.read_with(cx, |s, _| s.limit()), Some(120));
    cx.update(|window, cx| window.click("save-setup", cx));
    until(&shell, cx, "the refusal is shown", |cx| {
        section.read_with(cx, |s, _| s.form_error().is_some())
    });
    cx.update(|window, cx| value.update(cx, |f, cx| f.set_value("npm ci", window, cx)));
    cx.update(|window, cx| window.click("save-setup", cx));
    until(&shell, cx, "the second step is listed", |cx| {
        steps_listed(&shell, cx).len() == 2
    });
    settle(cx);
    let steps = steps_listed(&shell, cx);
    assert_eq!(steps[0].copy, Some(vec![".env".into(), ".env.*".into()]));
    assert!(steps[0].for_each_repository);
    assert_eq!(
        (steps[1].run.as_deref(), steps[1].time_limit),
        (Some("npm ci"), Some(120))
    );
    assert_eq!(text_of("setup-step-2", cx).as_deref(), Some("Run npm ci"));
    assert_eq!(
        text_of("setup-step-2-line", cx).as_deref(),
        Some("in the project folder · stops after 2 min")
    );

    // Move up, in the row's "⋯", moves the run first, in the file too.
    cx.update(|window, cx| window.click("setup-more-2", cx));
    settle(cx);
    cx.update(|window, cx| window.click("setup-up-2", cx));
    until(&shell, cx, "the run is first", |cx| {
        steps_listed(&shell, cx)
            .first()
            .is_some_and(|s| s.run.is_some())
    });
    let file = || std::fs::read_to_string(user.project_file("atlas")).unwrap();
    assert!(
        file().find("run = ").unwrap() < file().find("copy = ").unwrap(),
        "{}",
        file()
    );
    settle(cx);

    cx.update(|window, cx| window.click("setup-more-1", cx));
    settle(cx);
    cx.update(|window, cx| window.click("remove-setup-1", cx));
    settle(cx);
    cx.update(|window, cx| window.click("setup-removal-action", cx));
    until(&shell, cx, "one step is left", |cx| {
        steps_listed(&shell, cx).len() == 1
    });
    assert!(!file().contains("npm ci"), "{}", file());
}

#[gpui_kit::test]
fn run_a_task_here_in_main_lists_its_run_and_opens_its_output(cx: &mut TestAppContext) {
    let user = user().with_fake_escalation();
    let folder = project(&user, "atlas");
    let say = folder.join("say.sh");
    std::fs::write(&say, "#!/bin/sh\necho first\necho second\n").unwrap();
    std::fs::set_permissions(&say, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
    user.call(
        "task.add",
        json!({"project": "atlas", "name": "say", "line": "./say.sh"}),
    )
    .unwrap();
    let (shell, cx) = window(&user, Arc::new(user.connector()), 1280., cx);
    cx.simulate_resize(size(px(1280.), px(2400.)));
    open_project(&shell, "atlas", cx);
    let tasks = shell.read_with(cx, |s, cx| {
        s.main()
            .read(cx)
            .project_page()
            .unwrap()
            .read(cx)
            .tasks()
            .clone()
    });
    until(&shell, cx, "the task is shown", |cx| {
        tasks.read_with(cx, |t, _| t.tasks().is_some_and(|t| !t.is_empty()))
    });
    settle(cx);

    run_here("main", "say", cx);
    until_time_passes(&shell, cx, "its run ended and is listed", |cx| {
        tasks.read_with(cx, |t, cx| {
            t.commands()
                .read(cx)
                .rows()
                .iter()
                .any(|row| row.name.as_deref() == Some("say") && !row.running())
        })
    });
    let row = tasks.read_with(cx, |t, cx| t.commands().read(cx).rows()[0].clone());
    assert_eq!(row.agent, "", "no agent ran it");
    assert_eq!(row.last_line, "second");
    settle(cx);

    unfold_ended_runs(cx);
    cx.update(|window, cx| window.click(format!("ended-run-{}", row.run), cx));
    until(&shell, cx, "its output is open", |cx| {
        tasks.read_with(cx, |t, cx| {
            t.panel()
                .read(cx)
                .shown()
                .is_some_and(|o| o.lines == ["first", "second"])
        })
    });
    settle(cx);
    // The same drawer as the session's: the user started it, in the project folder.
    assert_eq!(text_of("run-fact-by", cx).as_deref(), Some("you"));
    assert_eq!(text_of("run-fact-where", cx).as_deref(), Some("main"));
    assert_eq!(user.escalations(), Vec::<String>::new(), "a call ran");
}

#[gpui_kit::test]
fn run_in_a_task_s_menu_in_the_settings_starts_it_in_the_project_folder(cx: &mut TestAppContext) {
    let user = user().with_fake_escalation();
    let folder = project(&user, "atlas");
    let say = folder.join("say.sh");
    std::fs::write(&say, "#!/bin/sh\necho first\necho second\n").unwrap();
    std::fs::set_permissions(&say, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
    user.call(
        "task.add",
        json!({"project": "atlas", "name": "say", "line": "./say.sh"}),
    )
    .unwrap();
    let (shell, cx) = window(&user, Arc::new(user.connector()), 1280., cx);
    sections_of(&shell, "atlas", "tasks", cx);
    until(&shell, cx, "the task is listed", |cx| {
        !tasks_listed(&shell, cx).is_empty()
    });
    settle(cx);

    cx.update(|window, cx| window.click("task-more-say", cx));
    settle(cx);
    // Run comes first, beside Edit, and Remove… stays last.
    cx.update(|window, cx| window.click("menu-run-task-say", cx));
    toast_said(&shell, "say started", cx);
    let runs = || {
        user.call(
            "run.list",
            json!({"project": "atlas", "user": true, "ended": true}),
        )
        .unwrap()["commands"]
            .as_array()
            .unwrap()
            .clone()
    };
    until(&shell, cx, "the user's run is listed", |_| {
        runs()
            .iter()
            .any(|r| r["name"] == "say" && r["state"] != "running")
    });
    let run = runs().into_iter().find(|r| r["name"] == "say").unwrap();
    assert_eq!(run["agent"], serde_json::Value::Null, "{run}");
    assert_eq!(run["folder"], folder.to_str().unwrap(), "{run}");
    assert_eq!(user.escalations(), Vec::<String>::new(), "a call ran");
}

// ── Everything that moves is animated ─────────────────────────────────────────────────────────

fn y_of(id: &str, cx: &mut VisualTestContext) -> f32 {
    let id = id.to_owned();
    cx.update(|window, _| f32::from(window.find(id).bounds().origin.y))
}

fn seed_skills(user: &User, names: &[&str]) {
    for name in names {
        user.call(
            "skill.add",
            json!({"project": "atlas", "name": name, "description": format!("The {name}"),
                   "text": "Read it before you start."}),
        )
        .unwrap();
    }
}

#[gpui_kit::test]
fn the_parts_of_a_project_s_settings_enter_one_after_the_other_and_a_section_again_as_its_tab_is_chosen(
    cx: &mut TestAppContext,
) {
    let user = user();
    project(&user, "atlas");
    let (shell, cx) = window(&user, Arc::new(user.connector()), 1280., cx);
    cx.simulate_resize(size(px(1280.), px(2400.)));
    open_project(&shell, "atlas", cx);
    cx.update(|window, cx| window.click("project-settings", cx));
    let ids = ["header", "tabs", "repositories"].map(|part| format!("enter-settings-atlas-{part}"));
    // Every part of the page sits in an entrance, and on the page's first frames the later ones
    // have risen less than the earlier: they come one after the other.
    run_for(Duration::from_millis(120), cx);
    let waiting: Vec<f32> = ids.iter().map(|id| y_of(id, cx)).collect();
    run_for(Duration::from_millis(1500), cx);
    let arrived: Vec<f32> = ids.iter().map(|id| y_of(id, cx)).collect();
    let rise = |at: usize| waiting[at] - arrived[at];
    assert!(rise(0) < 6.0, "the header is on its way: {}", rise(0));
    for (at, id) in ids.iter().enumerate().skip(1) {
        assert!(
            rise(at) >= rise(at - 1) - 0.01,
            "{id} had less to rise ({}) than the part before it ({})",
            rise(at),
            rise(at - 1)
        );
    }
    assert!(
        (rise(2) - 6.0).abs() < 0.5,
        "the section waits for its turn: {}",
        rise(2)
    );

    // A section chosen enters, as the first one did, whichever one it comes after.
    cx.update(|window, cx| window.click("project-settings-tabs-tasks", cx));
    run_for(Duration::from_millis(20), cx);
    let rising = y_of("enter-settings-atlas-tasks", cx);
    run_for(Duration::from_millis(1500), cx);
    let there = y_of("enter-settings-atlas-tasks", cx);
    assert!(
        rising - there > 1.0,
        "the tasks are still rising when chosen: {}",
        rising - there
    );
    cx.update(|window, cx| window.click("project-settings-tabs-repositories", cx));
    run_for(Duration::from_millis(20), cx);
    let again = y_of("enter-settings-atlas-repositories", cx);
    run_for(Duration::from_millis(1500), cx);
    let back = y_of("enter-settings-atlas-repositories", cx);
    assert!(
        again - back > 1.0,
        "the repositories enter again when their tab is chosen again: {}",
        again - back
    );
}

#[gpui_kit::test]
fn a_skill_that_is_removed_folds_away_before_it_is_gone_and_the_empty_line_unfolds(
    cx: &mut TestAppContext,
) {
    let user = user();
    project(&user, "atlas");
    seed_skills(&user, &["alpha"]);
    let (shell, cx) = window(&user, Arc::new(user.connector()), 1280., cx);
    sections_of(&shell, "atlas", "skills", cx);
    until(&shell, cx, "the skill is listed", |cx| {
        !skills_listed(&shell, cx).is_empty()
    });
    settle(cx);
    assert!(text_of("skill-alpha-line", cx).is_some());

    cx.update(|window, cx| window.click("skill-more-alpha", cx));
    settle(cx);
    cx.update(|window, cx| window.click("remove-skill-alpha", cx));
    settle(cx);
    cx.update(|window, cx| window.click("skill-removal-action", cx));
    until(&shell, cx, "the skill is gone from the list", |cx| {
        skills_listed(&shell, cx).is_empty()
    });
    // The daemon has answered, and the row is still there, folding.
    run_for(Duration::from_millis(100), cx);
    let height = cx.update(|window, _| {
        window
            .try_find("skill-item-alpha")
            .map(|row| f32::from(row.bounds().size.height))
    });
    assert!(
        height.is_some_and(|h| h > 0.0),
        "the removed row is still drawn, part way: {height:?}"
    );
    run_for(Duration::from_millis(600), cx);
    assert!(
        cx.update(|window, _| window.try_find("skill-item-alpha").is_none()),
        "and gone once folded"
    );
    cx.update(|window, _| assert!(window.find("no-skills").visible()));
}

#[gpui_kit::test]
fn a_setup_step_moved_down_slides_instead_of_jumping(cx: &mut TestAppContext) {
    let user = user();
    project(&user, "atlas");
    for step in [json!({"copy": [".env"]}), json!({"link": "node_modules"})] {
        user.call("setup.add", json!({"project": "atlas", "step": step}))
            .unwrap();
    }
    let (shell, cx) = window(&user, Arc::new(user.connector()), 1280., cx);
    sections_of(&shell, "atlas", "setup", cx);
    until(&shell, cx, "the steps are listed", |cx| {
        steps_listed(&shell, cx).len() == 2
    });
    settle(cx);
    let (first, second) = (y_of("setup-step-1", cx), y_of("setup-step-2", cx));
    assert!(first < second);

    cx.update(|window, cx| window.click("setup-more-1", cx));
    settle(cx);
    cx.update(|window, cx| window.click("setup-down-1", cx));
    until(&shell, cx, "the list is read in its new order", |cx| {
        steps_listed(&shell, cx)
            .first()
            .is_some_and(|step| step.link.is_some())
    });
    // The link step is first now, and it is drawn where it was, on its way up.
    run_for(Duration::from_millis(16), cx);
    let sliding = y_of("setup-step-1", cx);
    assert!(
        sliding > first + 10.0,
        "the step that went up starts from its old place: {sliding} (in place: {first})"
    );
    settle(cx);
    assert_eq!(y_of("setup-step-1", cx), first);
    assert_eq!(y_of("setup-step-2", cx), second);
}

// ── Runs and approvals in the rail (#137) ──────────────────────────────────────────────────────

/// A frame of the clock and a few of drawing: what a window that is looked at does while a block
/// folds away.
fn moving(cx: &mut VisualTestContext) {
    cx.executor().advance_clock(Duration::from_millis(16));
    for _ in 0..4 {
        cx.update(|window, cx| window.render_frame(cx));
        cx.run_until_parked();
    }
}

fn rect_of(id: &str, cx: &mut VisualTestContext) -> gpui_kit::Bounds<gpui_kit::Pixels> {
    cx.update(|window, _| window.find(id.to_owned()).bounds())
}

#[gpui_kit::test]
fn a_request_waits_above_the_field_and_the_conversation_keeps_one_compact_line(
    cx: &mut TestAppContext,
) {
    let user = team_user();
    let (lead, mcp, _) = lead_in_w(&user);
    let (shell, cx) = open_session(&user, &lead, 1280., cx);

    let number = held_number(mcp.call("fs_read", json!({"path": ".env"})));
    let card = card_for(&shell, number, cx);
    assert_eq!(card.asked.as_deref(), Some("Read .env"));
    settle(cx);

    let rail = rect_of("session-rail", cx);
    let field = rect_of("reply", cx);
    for part in ["allow", "deny"] {
        let button = rect_of(&format!("{part}-{number}"), cx);
        assert!(
            button.right() <= rail.origin.x && button.bottom() <= field.origin.y,
            "{part} is above the field: {button:?} {field:?}"
        );
    }
    cx.update(|window, _| {
        let line = window.find(format!("approval-line-{number}"));
        assert_eq!(
            line.label(),
            Some(format!("Request #{number} · Read .env").as_str())
        );
        assert!(line.bounds().origin.x < rail.origin.x, "it is in the chat");
        assert!(line.bounds().size.height < px(44.), "one compact line");
    });
}

/// What on the session page says that the user is needed: an element whose label says it.
fn needs_you_said(cx: &mut VisualTestContext) -> Vec<String> {
    cx.update(|window, _| {
        window
            .within("session-page")
            .elements()
            .into_iter()
            .filter(|element| {
                element
                    .label()
                    .is_some_and(|label| label.to_lowercase().contains("needs you"))
            })
            .map(|element| format!("{:?}", element.path()))
            .collect()
    })
}

#[gpui_kit::test]
fn on_the_session_page_needs_you_is_said_at_most_once(cx: &mut TestAppContext) {
    let user = team_user();
    let (lead, mcp, _) = lead_in_w(&user);
    let (shell, cx) = open_session(&user, &lead, 1280., cx);
    let number = held_number(mcp.call("fs_read", json!({"path": ".env"})));
    card_for(&shell, number, cx);
    settle(cx);
    let said = needs_you_said(cx);
    assert!(said.len() <= 1, "said once per view: {said:?}");
}

#[gpui_kit::test]
fn three_requests_do_not_pile_up_in_the_conversation_they_wait_above_the_field(
    cx: &mut TestAppContext,
) {
    let user = team_user();
    let (lead, mcp, _) = lead_in_w(&user);
    let (shell, cx) = open_session(&user, &lead, 1280., cx);

    let numbers: Vec<u64> = [".env", ".env.local", ".env.test"]
        .into_iter()
        .map(|path| held_number(mcp.call("fs_read", json!({"path": path}))))
        .collect();
    for number in &numbers {
        card_for(&shell, *number, cx);
    }
    settle(cx);

    let lines: Vec<_> = numbers
        .iter()
        .map(|number| rect_of(&format!("approval-line-{number}"), cx))
        .collect();
    let span = lines.last().unwrap().bottom() - lines[0].origin.y;
    assert!(
        span < px(3. * 44. + 30.),
        "three lines, not three cards: {span:?}"
    );
    let field = rect_of("reply", cx);
    let stack = rect_of("ask-dock", cx);
    assert!(stack.bottom() <= field.origin.y && lines.last().unwrap().bottom() <= stack.origin.y);
}

#[gpui_kit::test]
fn the_conversation_s_line_lights_its_card_and_the_light_goes_out(cx: &mut TestAppContext) {
    let user = team_user();
    let (lead, mcp, _) = lead_in_w(&user);
    let (shell, cx) = open_session(&user, &lead, 1280., cx);
    let numbers: Vec<u64> = [".env", ".env.local", ".env.test"]
        .into_iter()
        .map(|path| held_number(mcp.call("fs_read", json!({"path": path}))))
        .collect();
    for number in &numbers {
        card_for(&shell, *number, cx);
    }
    settle(cx);

    cx.update(|window, cx| window.click(format!("approval-line-{}", numbers[2]), cx));
    let waiting = session_page(&shell, cx).read_with(cx, |p, _| p.waiting().clone());
    assert_eq!(
        waiting.read_with(cx, |w, _| w.pointed()),
        Some(numbers[2]),
        "the card is lit"
    );

    // The light goes out by itself.
    for _ in 0..40 {
        cx.executor().advance_clock(Duration::from_millis(50));
        cx.update(|window, cx| window.simulate_next_frame(cx));
        cx.run_until_parked();
    }
    assert_eq!(waiting.read_with(cx, |w, _| w.pointed()), None);
}

#[gpui_kit::test]
fn an_answered_request_leaves_the_stack_and_its_line_in_the_conversation_says_the_outcome(
    cx: &mut TestAppContext,
) {
    let user = team_user();
    let (lead, mcp, _) = lead_in_w(&user);
    let (shell, cx) = open_session(&user, &lead, 1280., cx);
    let number = held_number(mcp.call("fs_read", json!({"path": ".env"})));
    card_for(&shell, number, cx);
    settle(cx);

    cx.update(|window, cx| window.click(format!("deny-{number}"), cx));
    until(&shell, cx, "the card leaves the rail", |cx| {
        moving(cx);
        cx.update(|window, _| window.try_find(format!("deny-{number}")).is_none())
    });
    settle(cx);
    let waiting = session_page(&shell, cx).read_with(cx, |p, _| p.waiting().clone());
    assert!(waiting.read_with(cx, |w, _| w.cards().is_empty()));
    assert!(
        cx.update(|window, _| window.try_find("ask-dock".to_owned()).is_none()),
        "nothing is left above the field"
    );
    unfold_request(&shell, number, cx);
    assert_eq!(
        text_of(&format!("approval-record-{number}"), cx).as_deref(),
        Some("Denied · Read .env · the conversation")
    );
    cx.update(|window, _| {
        assert!(
            window.try_find(format!("approval-line-{number}")).is_none(),
            "the waiting line is gone"
        );
    });
}

#[gpui_kit::test]
fn a_base_request_keeps_its_alarm_and_its_sentence(cx: &mut TestAppContext) {
    let user = team_user();
    let (lead, mcp, shell, cx) = lead_in_main(&user, cx);
    let _ = lead;
    let number = held_number(mcp.call("run", json!({"line": "git push --force origin main"})));
    let card = card_for(&shell, number, cx);
    assert!(card.base);
    settle(cx);
    cx.update(|window, cx| window.click(format!("approval-details-{number}"), cx));
    settle(cx);
    let rail = rect_of("session-rail", cx);
    assert_eq!(
        text_of(&format!("approval-base-{number}"), cx).as_deref(),
        Some(flottille_window::session::BASE_SAYS)
    );
    assert!(rect_of(&format!("approval-base-{number}"), cx).right() <= rail.origin.x);
    // In the chat the line is in the alarm colour too: a base request is never quiet.
    cx.update(|window, _| {
        assert!(window.try_find(format!("approval-line-{number}")).is_some());
    });
}

#[gpui_kit::test]
fn a_call_with_two_reasons_reads_as_two_sentences_with_no_doubled_word(cx: &mut TestAppContext) {
    let user = team_user();
    let (lead, mcp, _) = lead_in_w(&user);
    let (shell, cx) = open_session(&user, &lead, 1280., cx);
    let number = held_number(mcp.call(
        "setup",
        json!({"action": "add", "step": {"copy": [".env"], "for_each_repository": true}}),
    ));
    let card = card_for(&shell, number, cx);

    let asked = user.call("approval.list", json!({})).unwrap();
    let reasons: Vec<String> = asked["requests"][0]["reasons"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r.as_str().unwrap().to_owned())
        .collect();
    assert!(
        reasons.len() >= 2,
        "the call carries two reasons: {reasons:?}"
    );
    let why = card.why.unwrap();
    assert_eq!(
        why,
        flottille_window::waiting::sentences(reasons.iter().map(String::as_str))
    );
    for reason in &reasons {
        let first = reason.chars().next().unwrap().to_uppercase().to_string();
        let sentence = format!(
            "{first}{}",
            &reason[reason.chars().next().unwrap().len_utf8()..]
        );
        assert!(
            why.contains(&format!("{}. ", sentence.trim_end_matches('.')))
                || why.ends_with(&format!("{}.", sentence.trim_end_matches('.'))),
            "{reason:?} is a sentence of its own in {why:?}"
        );
    }
    // The words one reason ends on and the next begins with are never run together.
    let words: Vec<&str> = why.split_whitespace().collect();
    assert!(
        words
            .windows(2)
            .all(|pair| !pair[0].eq_ignore_ascii_case(pair[1])),
        "a doubled word in {why:?}"
    );
}

#[gpui_kit::test]
fn the_status_sits_in_the_composer_s_bar_under_the_field_not_above_it(cx: &mut TestAppContext) {
    let user = team_user();
    let (lead, _mcp, _) = lead_in_w(&user);
    let (shell, cx) = open_session(&user, &lead, 1280., cx);
    user.call("agent.send", json!({"agent": lead, "message": "HANG"}))
        .unwrap();
    until(&shell, cx, "the status shows", |cx| {
        cx.update(|window, _| window.try_find("reply-status".to_owned()).is_some())
    });
    settle(cx);
    let (status, field, send, reply) = (
        rect_of("reply-status", cx),
        rect_of("reply-field", cx),
        rect_of("reply-send-slot", cx),
        rect_of("reply", cx),
    );
    assert!(
        status.origin.y >= field.bottom(),
        "under the field: {status:?} {field:?}"
    );
    assert!(status.origin.x < send.origin.x, "left of the send slot");
    assert!(status.bottom() <= reply.bottom(), "inside the composer");
    assert_eq!(
        cx.update(|window, _| window
            .find("reply-status".to_owned())
            .label()
            .map(str::to_owned)),
        Some("Thinking…".to_owned())
    );
    user.call("agent.cancel", json!({"agent": lead})).unwrap();
}

#[gpui_kit::test]
fn the_setup_s_move_up_and_down_are_in_the_row_s_menu_and_do_nothing_at_the_ends(
    cx: &mut TestAppContext,
) {
    let user = user();
    project(&user, "atlas");
    for step in [json!({"copy": [".env"]}), json!({"link": "node_modules"})] {
        user.call("setup.add", json!({"project": "atlas", "step": step}))
            .unwrap();
    }
    let (shell, cx) = window(&user, Arc::new(user.connector()), 1280., cx);
    sections_of(&shell, "atlas", "setup", cx);
    until(&shell, cx, "the steps are listed", |cx| {
        steps_listed(&shell, cx).len() == 2
    });
    settle(cx);

    // No button of its own on the row: the moves are words in its "⋯". The line itself is held
    // to move it.
    cx.update(|window, _| {
        assert!(window.try_find("setup-up-1").is_none());
        assert!(window.try_find("setup-grip-1").is_none());
    });
    let before = steps_listed(&shell, cx);
    for (number, entry) in [(1, "setup-up-1"), (2, "setup-down-2")] {
        cx.update(|window, cx| window.click(format!("setup-more-{number}"), cx));
        settle(cx);
        cx.update(|window, _| {
            assert!(window.find(format!("setup-up-{number}")).visible());
            assert!(window.find(format!("setup-down-{number}")).visible());
        });
        // At the ends: the first cannot go up, the last cannot go down.
        cx.update(|window, cx| window.click(entry, cx));
        settle(cx);
    }
    run_for(Duration::from_millis(500), cx);
    assert_eq!(steps_listed(&shell, cx), before, "nothing moved");
}

// ── The project page (#166): it shows and runs, the settings configure ───────────────────────

/// The label of the toast on top of the stack, once one is said.
fn last_toast(cx: &mut VisualTestContext) -> Option<String> {
    (1..20)
        .rev()
        .find_map(|n| text_of(&format!("toast-{n}"), cx))
}

#[gpui_kit::test]
fn the_repository_chips_are_read_only_and_open_their_row_in_the_project_settings(
    cx: &mut TestAppContext,
) {
    let user = user();
    // A project of two repositories: one of one has no chip, its folder is its repository.
    let folder = user.path("work/atlas");
    for name in ["api", "web"] {
        let dir = folder.join(name);
        user.git_init(&dir);
        std::fs::write(dir.join("README.md"), format!("{name}\n")).unwrap();
        user.git(&dir, &["add", "README.md"]);
        user.git(&dir, &["commit", "--quiet", "-m", "start"]);
    }
    user.call("project.add", json!({"folder": folder, "name": "atlas"}))
        .unwrap();
    let (shell, cx) = window(&user, Arc::new(user.connector()), 1280., cx);
    open_project(&shell, "atlas", cx);
    until(&shell, cx, "the chips say their branches", |cx| {
        page_of(&shell, cx).read_with(cx, |page, _| page.chips()) == ["api · main", "web · main"]
    });
    settle(cx);
    cx.update(|window, _| {
        assert!(window.find("repository-chip-api").visible());
        for gone in ["project-repositories", "repository-path-field"] {
            assert!(
                window.try_find(gone).is_none(),
                "{gone}: the page configures nothing, the settings do"
            );
        }
    });

    cx.update(|window, cx| window.click("repository-chip-api", cx));
    until(&shell, cx, "the project's settings are open", |cx| {
        settings_of(&shell, cx).is_some()
    });
    assert_eq!(
        shell.read_with(cx, |s, _| s.selected().cloned()),
        Some(Selection::ProjectSettings("atlas".into()))
    );
    let settings = settings_of(&shell, cx).unwrap();
    assert_eq!(
        settings.read_with(cx, |page, _| page.revealed().cloned()),
        Some(Reveal::Repository("api".into())),
        "at the chip's repository"
    );
}

#[gpui_kit::test]
fn run_a_task_here_with_no_task_opens_the_project_settings_at_their_tasks(cx: &mut TestAppContext) {
    let user = user();
    project(&user, "atlas");
    let (shell, cx) = window(&user, Arc::new(user.connector()), 1280., cx);
    open_project(&shell, "atlas", cx);
    until(&shell, cx, "main is drawn", |cx| {
        cx.update(|window, _| window.try_find("place-row-main").is_some())
    });
    settle(cx);

    run_here("main", "new", cx);
    until(&shell, cx, "the project's settings are open", |cx| {
        settings_of(&shell, cx).is_some()
    });
    let settings = settings_of(&shell, cx).unwrap();
    assert_eq!(
        settings.read_with(cx, |page, _| page.revealed().cloned()),
        Some(Reveal::Tasks)
    );
    until(&shell, cx, "every section is read", |cx| {
        settings.read_with(cx, |page, cx| page.has_read(cx))
    });
    settle(cx);
    let tasks = SECTIONS
        .iter()
        .position(|(key, _)| *key == "tasks")
        .unwrap();
    assert_eq!(
        settings.read_with(cx, |page, _| page.tab()),
        tasks,
        "the Tasks tab is the one chosen"
    );
    assert_eq!(the_section_shown(cx), ["tasks"]);
    assert_eq!(
        cx.update(|window, cx| window.simulate_next_frame(cx)),
        0,
        "nothing moves once it is there"
    );
}

#[gpui_kit::test]
fn a_workspace_s_row_shows_its_chips_only_when_they_have_something(cx: &mut TestAppContext) {
    let user = user().with_fake_gh();
    let folder = project(&user, "app");
    workspace(&user, "app", "fix-login");
    workspace(&user, "app", "plain");
    let fixing = PathBuf::from(
        user.call(
            "workspace.show",
            json!({"project": "app", "name": "fix-login"}),
        )
        .unwrap()["folder"]
            .as_str()
            .unwrap(),
    );
    std::fs::write(fixing.join("NOTES.md"), "not committed\n").unwrap();
    // Declared on GitHub once the workspaces are made: no fetch ever goes to it.
    user.git(
        &folder,
        &["remote", "set-url", "origin", "git@github.com:acme/app.git"],
    );
    declare_on_github(&user);
    user.gh_script(json!({
        "issues": {"acme/app": {"12": {"number": 12, "title": "Login form submits twice",
            "state": "OPEN", "body": "", "comments": [],
            "url": "https://github.com/acme/app/issues/12"}}},
        "pulls": {"acme/app": {"app/fix-login": {
            "number": 17, "title": "Fix the login", "state": "OPEN", "isDraft": false,
            "baseRefName": "main", "url": "https://github.com/acme/app/pull/17",
            "reviewDecision": null, "statusCheckRollup": [], "comments": [], "reviews": []}}}
    }));
    user.call(
        "workspace.link_ticket",
        json!({"project": "app", "name": "fix-login", "ticket": "#12"}),
    )
    .unwrap();
    let (shell, cx) = window(&user, Arc::new(user.connector()), 1280., cx);
    cx.simulate_resize(size(px(1280.), px(1400.)));
    open_project(&shell, "app", cx);
    until(
        &shell,
        cx,
        "the place has its pull request and its ticket",
        |cx| {
            card_of(&shell, Some("fix-login"), cx).is_some_and(|card| {
                card.read_with(cx, |c, _| {
                    !c.pulls().is_empty()
                        && c.ticket().is_some()
                        && c.statuses().iter().any(|s| s.uncommitted == Some(1))
                })
            }) && card_of(&shell, Some("plain"), cx)
                .is_some_and(|card| card.read_with(cx, |c, _| !c.statuses().is_empty()))
        },
    );
    settle(cx);

    // On the row: the pull request with its checks' mark, then the ticket.
    assert_eq!(
        text_of("pull-fix-login-.", cx).as_deref(),
        Some("#17 open, no checks")
    );
    assert_eq!(text_of("ticket-fix-login", cx).as_deref(), Some("#12"));
    // Under it, where it stands.
    assert!(
        text_of("place-facts-fix-login", cx).is_some_and(|line| line.contains("1 file changed")),
        "{:?}",
        text_of("place-facts-fix-login", cx)
    );
    cx.update(|window, _| {
        for gone in [
            "pull-plain-.",
            "ticket-plain",
            "ticket-main",
            "place-facts-main",
        ] {
            assert!(window.try_find(gone).is_none(), "{gone} has nothing to say");
        }
    });
    // Its chips arrived: nothing is drawn at rest.
    assert_eq!(cx.update(|window, cx| window.simulate_next_frame(cx)), 0);
}

#[gpui_kit::test]
fn a_preparing_workspace_lists_its_steps_and_their_states_change_with_motion(
    cx: &mut TestAppContext,
) {
    let user = user();
    project(&user, "atlas");
    let (go, then) = (user.path("go"), user.path("then"));
    let wait = |file: &PathBuf| format!("while [ ! -e {} ]; do sleep 0.05; done\n", file.display());
    recipe(&user, "atlas", &wait(&go));
    // The second waits in a script of its own.
    let second = user.path("tools/second.sh");
    std::fs::write(&second, wait(&then)).unwrap();
    let file = user.project_file("atlas");
    let mut text = std::fs::read_to_string(&file).unwrap();
    text.push_str(&format!(
        "\n[[recipe]]\nrun = \"sh {}\"\n",
        second.display()
    ));
    std::fs::write(file, text).unwrap();
    let (shell, cx) = window(&user, Arc::new(user.connector()), 1280., cx);
    cx.simulate_resize(size(px(1280.), px(1400.)));
    open_project(&shell, "atlas", cx);
    user.call(
        "workspace.create",
        json!({"project": "atlas", "name": "onboarding"}),
    )
    .unwrap();
    let running = |cx: &mut VisualTestContext| {
        card_of(&shell, Some("onboarding"), cx).and_then(|card| {
            card.read_with(cx, |c, _| {
                c.data()
                    .steps
                    .iter()
                    .position(|s| s.verb == "Run" && s.state == StepState::Running)
            })
        })
    };
    until(&shell, cx, "the recipe's step runs", |cx| {
        running(cx).is_some()
    });
    let at = running(cx).unwrap();
    let total = card_of(&shell, Some("onboarding"), cx)
        .unwrap()
        .read_with(cx, |c, _| c.data().steps.len());
    run_for(Duration::from_millis(1500), cx);

    assert_eq!(
        text_of("setup-onboarding", cx).as_deref(),
        Some(format!("Setup · step {} of {total}", at + 1).as_str())
    );
    assert!(
        text_of(&format!("setup-time-onboarding-{at}"), cx).is_some_and(|t| t.ends_with('s')),
        "the time so far"
    );
    assert!(
        text_of("setup-time-onboarding-0", cx).is_some_and(|t| t.ends_with('s')),
        "a step done says how long it took"
    );
    assert_eq!(
        text_of(&format!("setup-mark-onboarding-{at}"), cx).as_deref(),
        Some("running")
    );
    assert!(
        cx.update(|window, _| window.try_find("preparing-onboarding").is_none()),
        "no progress bar"
    );

    std::fs::write(&go, "").unwrap();
    until(&shell, cx, "the step is done", |cx| {
        card_of(&shell, Some("onboarding"), cx).is_some_and(|card| {
            card.read_with(cx, |c, _| c.data().steps[at].state == StepState::Done)
        })
    });
    assert_eq!(
        text_of(&format!("setup-mark-onboarding-{at}"), cx).as_deref(),
        Some("done"),
        "the same mark, now done"
    );
    // The mark swaps to its new shape over a moment, then nothing moves.
    assert!(
        cx.update(|window, cx| window.simulate_next_frame(cx)) > 0,
        "the mark moves to its new state"
    );
    run_for(Duration::from_secs(2), cx);
    assert_eq!(
        text_of(&format!("setup-mark-onboarding-{}", at + 1), cx).as_deref(),
        Some("running")
    );

    std::fs::write(&then, "").unwrap();
    until(&shell, cx, "the workspace is ready", |cx| {
        card_of(&shell, Some("onboarding"), cx).is_some_and(|card| {
            card.read_with(cx, |c, _| c.data().preparation == Preparation::Ready)
        })
    });
    // Ready, its setup folds away with its line instead of vanishing.
    cx.update(|window, cx| window.simulate_next_frame(cx));
    cx.run_until_parked();
    assert!(
        cx.update(|window, _| window.try_find("setup-onboarding").is_some()),
        "the setup is still there while it folds"
    );
    assert!(
        cx.update(|window, cx| window.simulate_next_frame(cx)) > 0,
        "the setup folds away"
    );
    run_for(Duration::from_secs(1), cx);
    assert!(
        cx.update(|window, _| window.try_find("setup-onboarding").is_none()),
        "a ready workspace lists no setup"
    );
}

#[gpui_kit::test]
fn a_ready_workspace_keeps_each_step_s_time_folded_and_unfolds_it_with_motion(
    cx: &mut TestAppContext,
) {
    let user = user();
    project(&user, "atlas");
    recipe(&user, "atlas", "sleep 0.2\n");
    let (shell, cx) = window(&user, Arc::new(user.connector()), 1280., cx);
    cx.simulate_resize(size(px(1280.), px(1400.)));
    open_project(&shell, "atlas", cx);
    user.call(
        "workspace.create",
        json!({"project": "atlas", "name": "onboarding"}),
    )
    .unwrap();
    until(&shell, cx, "the workspace is ready", |cx| {
        card_of(&shell, Some("onboarding"), cx).is_some_and(|card| {
            card.read_with(cx, |c, _| c.data().preparation == Preparation::Ready)
        })
    });
    settle(cx);
    let gone = |id: &str, cx: &mut VisualTestContext| {
        let id = id.to_owned();
        cx.update(|window, _| window.try_find(id).is_none())
    };

    // Ready: its setup is folded away, and a labelled line offers its times, folded.
    assert!(gone("setup-onboarding", cx), "no setup block any more");
    assert_eq!(
        text_of("place-times-onboarding", cx).as_deref(),
        Some("How long it took")
    );
    assert!(
        gone("place-times-onboarding-body", cx),
        "folded, its steps are not drawn"
    );
    assert_eq!(cx.update(|window, cx| window.simulate_next_frame(cx)), 0);

    cx.update(|window, cx| window.click("place-times-onboarding", cx));
    assert!(
        cx.update(|window, cx| window.simulate_next_frame(cx)) > 0,
        "it unfolds with motion"
    );
    run_for(Duration::from_secs(1), cx);
    // The reach of the remote, then every step, the checkout too, each with its time.
    assert_eq!(
        text_of("made-step-onboarding-0", cx).as_deref(),
        Some("Fetch .")
    );
    assert_eq!(
        text_of("made-step-onboarding-1", cx).as_deref(),
        Some("Check out .")
    );
    let steps = card_of(&shell, Some("onboarding"), cx)
        .unwrap()
        .read_with(cx, |c, _| c.data().made.len());
    assert!(
        steps >= 3,
        "the fetch, the checkout and the recipe: {steps}"
    );
    for at in 0..steps {
        assert!(
            text_of(&format!("made-time-onboarding-{at}"), cx).is_some_and(|t| t.ends_with('s')),
            "row {at} says how long it took: {:?}",
            text_of(&format!("made-time-onboarding-{at}"), cx)
        );
    }
    assert_eq!(cx.update(|window, cx| window.simulate_next_frame(cx)), 0);

    cx.update(|window, cx| window.click("place-times-onboarding", cx));
    assert!(
        cx.update(|window, cx| window.simulate_next_frame(cx)) > 0,
        "it folds away with motion"
    );
    run_for(Duration::from_secs(1), cx);
    assert!(gone("place-times-onboarding-body", cx));
}

#[gpui_kit::test]
fn a_run_row_opens_the_run_drawer_and_escape_closes_it(cx: &mut TestAppContext) {
    let user = user().with_fake_escalation();
    let folder = project(&user, "atlas");
    let say = folder.join("say.sh");
    std::fs::write(&say, "#!/bin/sh\necho first\necho second\n").unwrap();
    std::fs::set_permissions(&say, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
    user.call(
        "task.add",
        json!({"project": "atlas", "name": "say", "line": "./say.sh"}),
    )
    .unwrap();
    let (shell, cx) = window(&user, Arc::new(user.connector()), 1280., cx);
    cx.simulate_resize(size(px(1280.), px(2400.)));
    open_project(&shell, "atlas", cx);
    let tasks = page_of(&shell, cx).read_with(cx, |page, _| page.tasks().clone());
    until(&shell, cx, "the task is shown", |cx| {
        tasks.read_with(cx, |t, _| t.tasks().is_some_and(|t| !t.is_empty()))
    });
    settle(cx);
    run_here("main", "say", cx);
    until_time_passes(&shell, cx, "its run ended and is listed", |cx| {
        tasks.read_with(cx, |t, cx| {
            t.commands()
                .read(cx)
                .rows()
                .iter()
                .any(|row| !row.running())
        })
    });
    assert_eq!(last_toast(cx), None, "Work shows its run");
    let run = tasks.read_with(cx, |t, cx| t.commands().read(cx).rows()[0].run.clone());
    settle(cx);

    unfold_ended_runs(cx);
    cx.update(|window, cx| window.click(format!("ended-run-{run}"), cx));
    until(&shell, cx, "the drawer shows its output", |cx| {
        tasks.read_with(cx, |t, cx| {
            t.panel()
                .read(cx)
                .shown()
                .is_some_and(|o| o.lines == ["first", "second"])
        })
    });
    settle(cx);
    cx.update(|window, _| {
        let drawer = window.find("run-drawer-panel").bounds();
        let viewport = window.viewport_size();
        assert_eq!(drawer.size.width, px(520.));
        assert!(
            (drawer.right() - viewport.width).abs() < px(1.),
            "against the right edge"
        );
        assert!(window.try_find("command-panel-scrim").is_none(), "no scrim");
    });
    cx.simulate_keystrokes("escape");
    settle(cx);
    assert!(cx.update(|window, _| window.try_find("run-drawer-panel").is_none()));
    assert!(tasks.read_with(cx, |t, cx| t.panel().read(cx).run().is_none()));
    // Gone, it asks for no frame: nothing is drawn at rest.
    assert_eq!(cx.update(|window, cx| window.simulate_next_frame(cx)), 0);
}

#[gpui_kit::test]
fn a_run_listed_while_running_is_listed_again_once_it_ended(cx: &mut TestAppContext) {
    let user = user().with_fake_escalation();
    let folder = project(&user, "atlas");
    let hold = folder.join("hold.sh");
    std::fs::write(&hold, "#!/bin/sh\nwhile [ ! -e go ]; do sleep 0.05; done\n").unwrap();
    std::fs::set_permissions(&hold, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
    user.call(
        "task.add",
        json!({"project": "atlas", "name": "hold", "line": "./hold.sh"}),
    )
    .unwrap();
    let (shell, cx) = window(&user, Arc::new(user.connector()), 1280., cx);
    cx.simulate_resize(size(px(1280.), px(2400.)));
    open_project(&shell, "atlas", cx);
    let tasks = page_of(&shell, cx).read_with(cx, |page, _| page.tasks().clone());
    until(&shell, cx, "the task is shown", |cx| {
        tasks.read_with(cx, |t, _| t.tasks().is_some_and(|t| !t.is_empty()))
    });
    settle(cx);
    run_here("main", "hold", cx);
    until(&shell, cx, "its run is listed running", |cx| {
        tasks.read_with(cx, |t, cx| {
            t.commands().read(cx).rows().iter().any(|row| row.running())
        })
    });

    std::fs::write(folder.join("go"), "").unwrap();

    until_time_passes(&shell, cx, "its run ended and is listed", |cx| {
        tasks.read_with(cx, |t, cx| {
            t.commands()
                .read(cx)
                .rows()
                .iter()
                .all(|row| !row.running())
        })
    });
}

#[gpui_kit::test]
fn the_new_workspace_form_labels_its_fields_and_has_no_offline(cx: &mut TestAppContext) {
    let user = user();
    project(&user, "atlas");
    let (shell, cx) = window(&user, Arc::new(user.connector()), 1280., cx);
    open_project(&shell, "atlas", cx);
    cx.update(|window, cx| window.click("new-workspace", cx));
    settle(cx);
    for (field, label) in [
        ("new-workspace-name", "Name"),
        ("new-workspace-ticket", "Ticket"),
        ("new-workspace-branch", "Branch"),
    ] {
        assert_eq!(
            text_of(&format!("{field}-label"), cx).as_deref(),
            Some(label),
            "{field}"
        );
    }
    cx.update(|window, _| {
        assert!(window.try_find("new-workspace-offline").is_none());
    });
}

#[gpui_kit::test]
fn remove_opens_a_confirmation_disabled_with_its_reason_when_work_would_be_lost(
    cx: &mut TestAppContext,
) {
    let user = user();
    project(&user, "atlas");
    workspace(&user, "atlas", "dirty");
    workspace(&user, "atlas", "clean");
    let dirty = PathBuf::from(
        user.call(
            "workspace.show",
            json!({"project": "atlas", "name": "dirty"}),
        )
        .unwrap()["folder"]
            .as_str()
            .unwrap(),
    );
    std::fs::write(dirty.join("NOTES.md"), "not committed\n").unwrap();
    let (shell, cx) = window(&user, Arc::new(user.connector()), 1280., cx);
    cx.simulate_resize(size(px(1280.), px(1400.)));
    open_project(&shell, "atlas", cx);
    until(&shell, cx, "the card knows what is not committed", |cx| {
        card_of(&shell, Some("dirty"), cx).is_some_and(|card| {
            card.read_with(cx, |c, _| {
                c.statuses().iter().any(|s| s.uncommitted == Some(1))
            })
        })
    });
    settle(cx);
    cx.update(|window, _| {
        assert!(
            window.try_find("remove-dirty").is_none(),
            "no visible Remove button"
        );
    });

    cx.update(|window, cx| window.click("workspace-menu-dirty", cx));
    settle(cx);
    cx.update(|window, cx| window.click("remove-workspace", cx));
    settle(cx);
    assert!(cx.update(|window, _| window.find("workspace-removal-dirty").visible()));
    assert!(
        text_of("workspace-removal-dirty-refused", cx)
            .is_some_and(|why| why.contains("1 file is not committed in atlas")),
        "{:?}",
        text_of("workspace-removal-dirty-refused", cx)
    );
    cx.update(|window, cx| window.click("workspace-removal-dirty-action", cx));
    settle(cx);
    cx.update(|window, cx| window.click("workspace-removal-dirty-cancel", cx));
    settle(cx);
    assert_eq!(
        user.call("workspace.list", json!({"project": "atlas"}))
            .unwrap()["workspaces"]
            .as_array()
            .unwrap()
            .len(),
        2,
        "nothing was removed"
    );

    cx.update(|window, cx| window.click("workspace-menu-clean", cx));
    settle(cx);
    cx.update(|window, cx| window.click("remove-workspace", cx));
    settle(cx);
    assert!(text_of("workspace-removal-clean-refused", cx).is_none());
    cx.update(|window, cx| window.click("workspace-removal-clean-action", cx));
    until(&shell, cx, "the card is gone", |cx| {
        card_of(&shell, Some("clean"), cx).is_none()
    });
    settle(cx);
    assert_eq!(last_toast(cx), None, "its card is seen to leave");
}

#[gpui_kit::test]
fn the_card_refuses_the_removal_while_sessions_work_there_and_names_them(cx: &mut TestAppContext) {
    let user = user();
    project(&user, "atlas");
    workspace(&user, "atlas", "busy");
    user.call(
        "agent.run",
        json!({"project": "atlas", "workspace": "busy", "message": "work a while"}),
    )
    .unwrap();
    let (shell, cx) = window(&user, Arc::new(user.connector()), 1280., cx);
    cx.simulate_resize(size(px(1280.), px(1400.)));
    open_project(&shell, "atlas", cx);
    until(&shell, cx, "the card lists the session", |cx| {
        card_of(&shell, Some("busy"), cx)
            .is_some_and(|card| card.read_with(cx, |c, _| !c.data().sessions.is_empty()))
    });
    let title = card_of(&shell, Some("busy"), cx)
        .unwrap()
        .read_with(cx, |c, _| c.data().sessions[0].title.clone());
    settle(cx);

    cx.update(|window, cx| window.click("workspace-menu-busy", cx));
    settle(cx);
    cx.update(|window, cx| window.click("remove-workspace", cx));
    settle(cx);
    let why = text_of("workspace-removal-busy-refused", cx).unwrap_or_default();
    assert!(why.contains(&format!("“{title}”")), "{why}");
    assert!(why.contains("End them first"), "{why}");
    cx.update(|window, cx| window.click("workspace-removal-busy-action", cx));
    settle(cx);
    assert_eq!(
        user.call("workspace.list", json!({"project": "atlas"}))
            .unwrap()["workspaces"]
            .as_array()
            .unwrap()
            .len(),
        1,
        "nothing was removed"
    );
}

#[gpui_kit::test]
fn the_developer_mode_is_switched_in_settings_with_its_log_s_path_beside_the_switch(
    cx: &mut TestAppContext,
) {
    let user = User::new();
    let (shell, cx) = window(&user, Arc::new(user.connector()), 1280., cx);
    let page = open_settings(&shell, cx);
    choose_settings_tab("general", cx);
    let file = user.path("state/flottille/developer.log");
    until(&shell, cx, "the page knows the developer mode", |cx| {
        page.read_with(cx, |page, _| page.developer().is_some())
    });
    // The last of the tab, under what Check Flottille finds on this machine: a line more there and
    // it is under the fold, where a click meets nothing.
    until(&shell, cx, "what is above it is read", |cx| {
        let check = page.read_with(cx, |page, _| page.check().clone());
        check.read_with(cx, |check, _| {
            !check.is_checking() && !check.providers().is_empty()
        })
    });
    settle(cx);
    scroll_settings_to(&shell, cx, "developer-switch");
    assert!(!page.read_with(cx, |page, _| page.developer_on()));
    cx.update(|window, _| {
        assert!(window.find("developer-switch-label").visible());
        assert!(window.try_find("developer-file").is_none(), "off: no path");
    });
    assert_eq!(
        page.read_with(cx, |page, _| page.developer().unwrap().file.clone()),
        file.to_str().unwrap()
    );

    cx.update(|window, cx| window.click("developer-switch", cx));
    until(&shell, cx, "the daemon says it is on", |cx| {
        page.read_with(cx, |page, _| page.developer().is_some_and(|d| d.log))
    });
    let config = std::fs::read_to_string(user.path("config/flottille/developer.toml")).unwrap();
    assert!(config.contains("log = true"), "{config}");

    // Switched from elsewhere, the page follows.
    let output = user.run(&["developer", "off"]);
    assert!(output.status.success());
    until(&shell, cx, "the page shows it off", |cx| {
        page.read_with(cx, |page, _| !page.developer_on())
    });
    settle(cx);
}

#[gpui_kit::test]
fn the_switch_that_says_a_file_is_unchanged_is_off_until_it_is_turned_on(cx: &mut TestAppContext) {
    let user = User::new().with_cut_results();
    let (shell, cx) = window(&user, Arc::new(user.connector()), 1280., cx);
    let page = open_settings(&shell, cx);
    choose_settings_tab("agents", cx);
    until(&shell, cx, "the page knows the switch", |cx| {
        page.read_with(cx, |page, _| page.unchanged_said().is_some())
    });
    settle(cx);
    assert_eq!(
        page.read_with(cx, |page, _| page.unchanged_said()),
        Some(false)
    );

    scroll_settings_to(&shell, cx, "tool-results-unchanged-switch");
    cx.update(|window, cx| window.click("tool-results-unchanged-switch", cx));
    until(&shell, cx, "the daemon says it is on", |cx| {
        page.read_with(cx, |page, _| page.unchanged_said() == Some(true))
    });
    let text = std::fs::read_to_string(user.path("config/flottille/tool-results.toml")).unwrap();
    assert!(text.contains("unchanged = true"), "{text}");
    settle(cx);

    // Chosen from elsewhere, the page follows.
    user.call("tool_results.set", json!({"unchanged": false}))
        .unwrap();
    until(&shell, cx, "the page shows it off", |cx| {
        page.read_with(cx, |page, _| page.unchanged_said() == Some(false))
    });
    settle(cx);
}

#[gpui_kit::test]
fn the_switch_that_offers_the_outline_of_a_file_is_on_until_it_is_turned_off(
    cx: &mut TestAppContext,
) {
    let user = User::new().with_cut_results();
    let (shell, cx) = window(&user, Arc::new(user.connector()), 1280., cx);
    let page = open_settings(&shell, cx);
    choose_settings_tab("agents", cx);
    until(&shell, cx, "the page knows the switch", |cx| {
        page.read_with(cx, |page, _| page.outline_said().is_some())
    });
    settle(cx);
    assert_eq!(
        page.read_with(cx, |page, _| page.outline_said()),
        Some(true)
    );

    scroll_settings_to(&shell, cx, "tool-results-outline-switch");
    cx.update(|window, cx| window.click("tool-results-outline-switch", cx));
    until(&shell, cx, "the daemon says it is off", |cx| {
        page.read_with(cx, |page, _| page.outline_said() == Some(false))
    });
    let text = std::fs::read_to_string(user.path("config/flottille/tool-results.toml")).unwrap();
    assert!(text.contains("outline = false"), "{text}");
    settle(cx);

    // Chosen from elsewhere, the page follows.
    user.call("tool_results.set", json!({"outline": true}))
        .unwrap();
    until(&shell, cx, "the page shows it on", |cx| {
        page.read_with(cx, |page, _| page.outline_said() == Some(true))
    });
    settle(cx);
    assert_eq!(
        cx.update(|window, cx| window.simulate_next_frame(cx)),
        0,
        "nothing moves at rest"
    );
}

#[gpui_kit::test]
fn the_switch_that_filters_command_output_is_on_until_it_is_turned_off(cx: &mut TestAppContext) {
    let user = User::new().with_cut_results();
    let (shell, cx) = window(&user, Arc::new(user.connector()), 1280., cx);
    let page = open_settings(&shell, cx);
    choose_settings_tab("agents", cx);
    until(&shell, cx, "the page knows the switch", |cx| {
        page.read_with(cx, |page, _| page.filters_said().is_some())
    });
    settle(cx);
    assert_eq!(
        page.read_with(cx, |page, _| page.filters_said()),
        Some(true)
    );

    scroll_settings_to(&shell, cx, "tool-results-filters-switch");
    cx.update(|window, cx| window.click("tool-results-filters-switch", cx));
    until(&shell, cx, "the daemon says it is off", |cx| {
        page.read_with(cx, |page, _| page.filters_said() == Some(false))
    });
    let text = std::fs::read_to_string(user.path("config/flottille/tool-results.toml")).unwrap();
    assert!(text.contains("filters = false"), "{text}");
    settle(cx);

    // Chosen from elsewhere, the page follows.
    user.call("tool_results.set", json!({"filters": true}))
        .unwrap();
    until(&shell, cx, "the page shows it on", |cx| {
        page.read_with(cx, |page, _| page.filters_said() == Some(true))
    });
    settle(cx);
    assert_eq!(
        cx.update(|window, cx| window.simulate_next_frame(cx)),
        0,
        "nothing moves at rest"
    );
}

#[gpui_kit::test]
fn the_limit_of_tool_results_is_chosen_in_a_section_at_the_end_of_the_providers_tab(
    cx: &mut TestAppContext,
) {
    let user = User::new().with_cut_results();
    let (shell, cx) = window(&user, Arc::new(user.connector()), 1280., cx);
    let page = open_settings(&shell, cx);
    choose_settings_tab("agents", cx);
    until(&shell, cx, "the page knows the limit", |cx| {
        page.read_with(cx, |page, _| page.tool_results_known())
    });
    settle(cx);
    assert_eq!(
        page.read_with(cx, |page, _| page.tool_results_limit()),
        Some(8_000)
    );
    // The accounts of each program made the tab taller than the window: the section is reached by
    // scrolling, which fails when it cannot be.
    scroll_settings_to(&shell, cx, "tool-results-limit");
    cx.update(|window, _| {
        assert!(window.find("tool-results-limit").visible());
    });

    cx.update(|window, cx| window.click("tool-results-limit", cx));
    settle(cx);
    cx.update(|window, cx| window.click("tool-results-limit-16000", cx));
    let file = user.path("config/flottille/tool-results.toml");
    until(&shell, cx, "the daemon says 16000", |cx| {
        page.read_with(cx, |page, _| page.tool_results_said() == Some(Some(16_000)))
    });
    let text = std::fs::read_to_string(&file).unwrap();
    assert!(text.contains("limit = 16000"), "{text}");
    settle(cx);

    cx.update(|window, cx| window.click("tool-results-limit", cx));
    settle(cx);
    cx.update(|window, cx| window.click("tool-results-limit-off", cx));
    settle(cx);
    until(&shell, cx, "the daemon says Off", |cx| {
        page.read_with(cx, |page, _| page.tool_results_said() == Some(None))
    });
    let text = std::fs::read_to_string(&file).unwrap();
    assert!(text.contains("limit = \"off\""), "{text}");
    settle(cx);

    // Chosen from elsewhere, the page follows.
    user.call("tool_results.set", json!({"limit": 4000}))
        .unwrap();
    until(&shell, cx, "the page shows 4000", |cx| {
        page.read_with(cx, |page, _| page.tool_results_said() == Some(Some(4_000)))
    });
    settle(cx);
    assert_eq!(
        cx.update(|window, cx| window.simulate_next_frame(cx)),
        0,
        "nothing moves at rest"
    );
}

/// Types `text` in the field of a workspaces-folder section.
fn type_folder(
    section: &Entity<flottille_window::workspaces_folder::WorkspacesFolder>,
    text: &str,
    cx: &mut VisualTestContext,
) {
    let field = section
        .read_with(cx, |section, _| section.field().cloned())
        .expect("the field is made once the section is drawn");
    field.update_in(cx, |field, window, cx| field.set_value(text, window, cx));
    settle(cx);
}

#[gpui_kit::test]
fn the_folder_for_projects_from_other_machines_is_typed_in_a_dialog(cx: &mut TestAppContext) {
    let user = user();
    let atlas = project(&user, "atlas");
    let (shell, cx) = window(&user, Arc::new(user.connector()), 1280., cx);
    let settings = open_settings(&shell, cx);
    choose_settings_tab("general", cx);
    let section = settings.read_with(cx, |page, _| page.travelled_folder().clone());
    until(&shell, cx, "the folder is read", |cx| {
        section.read_with(cx, |section, _| section.shown().is_some())
    });
    settle(cx);
    // The page says the data folder and holds Change: no field on it, nothing to undo.
    let shown = section.read_with(cx, |s, _| s.shown().cloned()).unwrap();
    let data = user.path("data/flottille/projects");
    assert_eq!(shown.folder, data.to_str().unwrap());
    assert!(shown.own.is_none());
    assert_eq!(
        text_of("travelled-folder-value", cx).as_deref(),
        data.to_str()
    );
    cx.update(|window, _| {
        assert!(window.find("travelled-folder-change").visible());
        assert!(
            window.try_find("travelled-folder-path").is_none(),
            "no field on the page"
        );
        assert!(window.try_find("travelled-folder-default").is_none());
        let made = window
            .find("travelled-folder-made")
            .label()
            .unwrap()
            .to_owned();
        assert!(made.contains("nothing is moved"), "{made}");
    });
    let typed = |text: &str, cx: &mut VisualTestContext| {
        let field = section
            .read_with(cx, |section, _| section.field().cloned())
            .expect("the field is made once the dialog is drawn");
        field.update_in(cx, |field, window, cx| field.set_value(text, window, cx));
        settle(cx);
    };

    // Change opens the dialog, its field filled with the folder kept.
    cx.update(|window, cx| window.click("travelled-folder-change", cx));
    settle(cx);
    cx.update(|window, _| {
        assert!(window.find("travelled-folder-dialog-title").visible());
        assert!(window.find("travelled-folder-path").visible());
    });
    assert_eq!(
        section.read_with(cx, |s, cx| s.typed(cx)).as_deref(),
        data.to_str()
    );

    // A folder inside a project's is refused, under the field, and the dialog stays open.
    typed(atlas.join("others").to_str().unwrap(), cx);
    cx.update(|window, cx| window.click("travelled-folder-save", cx));
    until(&shell, cx, "the refusal", |cx| {
        section.read_with(cx, |s, _| s.problem().is_some())
    });
    settle(cx);
    let said = section.read_with(cx, |s, _| s.problem().unwrap().to_owned());
    assert!(said.contains("the project atlas"), "{said}");
    cx.update(|window, _| {
        assert!(window.find("travelled-folder-problem").visible());
        assert!(window.find("travelled-folder-dialog-title").visible());
    });

    // A folder of the user's: kept in its file, the dialog closed, the data folder offered back.
    typed("~/from-others", cx);
    cx.update(|window, cx| window.click("travelled-folder-save", cx));
    until(&shell, cx, "the folder kept", |cx| {
        section.read_with(cx, |s, _| s.shown().is_some_and(|s| s.own.is_some()))
    });
    settle(cx);
    cx.update(|window, _| {
        assert!(
            window.try_find("travelled-folder-dialog-title").is_none(),
            "closed"
        );
        assert!(window.try_find("travelled-folder-problem").is_none());
        assert!(window.find("travelled-folder-default").visible());
    });
    let text = std::fs::read_to_string(user.path("config/flottille/travelled.toml")).unwrap();
    assert!(text.contains("from-others"), "{text}");

    cx.update(|window, cx| window.click("travelled-folder-default", cx));
    until(&shell, cx, "the data folder again", |cx| {
        section.read_with(cx, |s, _| s.shown().is_some_and(|s| s.own.is_none()))
    });
    settle(cx);
    cx.update(|window, _| assert!(window.try_find("travelled-folder-default").is_none()));
    assert!(!user.path("config/flottille/travelled.toml").exists());
}

#[gpui_kit::test]
fn the_settings_page_sets_the_default_and_the_project_page_its_own(cx: &mut TestAppContext) {
    use flottille_window::workspaces_folder::Place;

    let user = user();
    project(&user, "atlas");
    let (shell, cx) = window(&user, Arc::new(user.connector()), 1280., cx);
    let settings = open_settings(&shell, cx);
    choose_settings_tab("general", cx);
    let section = settings.read_with(cx, |page, _| page.workspaces_folder().clone());
    until(&shell, cx, "the default is read", |cx| {
        section.read_with(cx, |section, _| section.shown().is_some())
    });
    settle(cx);
    // Today's default, with its field folded away.
    assert_eq!(section.read_with(cx, |s, _| s.place()), Place::Data);
    cx.update(|window, _| {
        assert!(window.find("workspaces-choice-default-data").visible());
        assert!(window.find("workspaces-choice-default-beside").visible());
        assert!(window.try_find("workspaces-path-default").is_none());
    });
    let file = user.path("config/flottille/workspaces.toml");
    assert!(!file.exists());

    // Beside the project: kept at once, and a project with no folder of its own follows it.
    cx.update(|window, cx| window.click("workspaces-choice-default-beside", cx));
    until(&shell, cx, "the daemon keeps beside", |cx| {
        section.read_with(cx, |s, _| {
            s.shown().is_some_and(|shown| shown.place == Place::Beside)
        })
    });
    assert_eq!(
        std::fs::read_to_string(&file).unwrap(),
        "place = \"beside\"\n"
    );
    let shown = user.call("project.show", json!({"name": "atlas"})).unwrap();
    assert_eq!(
        shown["workspaces_root"],
        user.path("work/atlas-work").to_str().unwrap()
    );

    // A folder of my own: its dialog opens, and Save keeps what was typed, not what it expands
    // to. Nothing is typed on the page.
    cx.update(|window, cx| window.click("workspaces-choice-default-own", cx));
    settle(cx);
    cx.update(|window, _| {
        assert!(window.find("workspaces-dialog-title").visible());
        assert!(window.find("workspaces-path-default").visible());
    });
    assert!(
        !section.read_with(cx, |s, cx| s.savable(cx)),
        "nothing typed"
    );
    type_folder(&section, "~/Worktrees/<project>", cx);
    assert!(
        section.read_with(cx, |s, cx| s.savable(cx)),
        "a folder typed"
    );
    cx.update(|window, cx| window.click("workspaces-save-default", cx));
    until(&shell, cx, "the daemon keeps the folder", |cx| {
        section.read_with(cx, |s, _| {
            s.shown().is_some_and(|shown| shown.place == Place::Own)
        })
    });
    let text = std::fs::read_to_string(&file).unwrap();
    assert!(text.contains("path = \"~/Worktrees/<project>\""), "{text}");
    settle(cx);
    // The dialog closed; the page says the folder and holds Change, which opens it again.
    cx.update(|window, _| {
        assert!(
            window.try_find("workspaces-dialog-title").is_none(),
            "closed"
        );
        assert!(window.try_find("workspaces-path-default").is_none());
        assert!(window.find("workspaces-change-default").visible());
    });
    assert_eq!(
        text_of("workspaces-own-default", cx).as_deref(),
        Some("~/Worktrees/<project>")
    );
    cx.update(|window, cx| window.click("workspaces-change-default", cx));
    settle(cx);
    cx.update(|window, _| assert!(window.find("workspaces-dialog-title").visible()));
    cx.update(|window, cx| window.click("workspaces-dialog-cancel", cx));
    settle(cx);
    cx.update(|window, _| assert!(window.try_find("workspaces-dialog-title").is_none()));

    // Another kind folds the folder away.
    cx.update(|window, cx| window.click("workspaces-choice-default-data", cx));
    until(&shell, cx, "the daemon keeps the data folder", |cx| {
        section.read_with(cx, |s, _| {
            s.shown().is_some_and(|shown| shown.place == Place::Data)
        })
    });
    settle(cx);
    cx.update(|window, _| assert!(window.try_find("workspaces-own-default").is_none()));
    cx.update(|window, cx| window.click("workspaces-choice-default-own", cx));
    settle(cx);
    type_folder(&section, "~/Worktrees/<project>", cx);
    cx.update(|window, cx| window.click("workspaces-save-default", cx));
    until(&shell, cx, "the folder is kept again", |cx| {
        section.read_with(cx, |s, _| {
            s.shown().is_some_and(|shown| shown.place == Place::Own)
        })
    });

    // The project's page: the folder that results, then a folder of its own, then the default.
    let page = open_project_settings(&shell, "atlas", cx);
    choose_tab("setup", cx);
    let own = page.read_with(cx, |page, _| page.workspaces_folder().clone());
    until(&shell, cx, "the project's folder is read", |cx| {
        own.read_with(cx, |s, _| s.folder().is_some())
    });
    settle(cx);
    let home = user.path("home/Worktrees/atlas");
    assert_eq!(
        text_of("workspaces-folder-atlas", cx),
        Some(format!("Its workspaces are made in {}", home.display()))
    );
    cx.update(|window, cx| window.click("workspaces-choice-atlas-own", cx));
    settle(cx);
    // An absolute folder the daemon can make: under this test's own tree.
    let trees = user.path("trees");
    let folder = format!("{}/<project>", trees.display());
    let made = format!("{}/atlas", trees.display());
    type_folder(&own, &folder, cx);
    cx.update(|window, cx| window.click("workspaces-save-atlas", cx));
    until(&shell, cx, "the project's own folder is kept", |cx| {
        own.read_with(cx, |s, _| s.folder() == Some(made.as_str()))
    });
    settle(cx);
    let text = std::fs::read_to_string(user.project_file("atlas")).unwrap();
    assert!(
        text.contains(&format!("workspaces_root = \"{folder}\"")),
        "{text}"
    );
    assert_eq!(
        text_of("workspaces-folder-atlas", cx),
        Some(format!("Its workspaces are made in {made}"))
    );

    cx.update(|window, cx| window.click("workspaces-choice-atlas-data", cx));
    until(&shell, cx, "the project follows the default again", |cx| {
        own.read_with(cx, |s, _| s.folder() == Some(home.to_str().unwrap()))
    });
    let text = std::fs::read_to_string(user.project_file("atlas")).unwrap();
    assert!(!text.contains("workspaces_root"), "{text}");
    settle(cx);
    assert_eq!(
        cx.update(|window, cx| window.simulate_next_frame(cx)),
        0,
        "nothing moves at rest"
    );
}

#[gpui_kit::test]
fn the_branch_prefix_field_of_the_project_s_settings_accepts_an_empty_prefix(
    cx: &mut TestAppContext,
) {
    let user = user();
    project(&user, "atlas");
    let (shell, cx) = window(&user, Arc::new(user.connector()), 1280., cx);
    let page = open_project_settings(&shell, "atlas", cx);
    choose_tab("setup", cx);
    settle(cx);

    // The slug of the name is what the file gives, shown in the field its dialog makes.
    assert_eq!(
        page.read_with(cx, |page, _| page.branch_prefix().map(str::to_owned)),
        Some("atlas".to_owned())
    );
    cx.update(|window, cx| window.click("branch-prefix-edit-atlas", cx));
    settle(cx);
    assert_eq!(
        page.read_with(cx, |page, cx| page.branch_prefix_typed(cx)),
        "atlas"
    );
    assert!(!page.read_with(cx, |page, cx| page.branch_prefix_savable(cx)));

    // Emptied in its dialog: Save keeps `branch_prefix = ""`, and the daemon says so.
    let field = page
        .read_with(cx, |page, _| page.branch_prefix_field().cloned())
        .expect("the field is made as the dialog opens");
    field.update_in(cx, |field, window, cx| field.set_value("", window, cx));
    settle(cx);
    assert!(page.read_with(cx, |page, cx| page.branch_prefix_savable(cx)));
    cx.update(|window, cx| window.click("branch-prefix-save-atlas", cx));
    until(&shell, cx, "the daemon keeps the empty prefix", |cx| {
        page.read_with(cx, |page, _| page.branch_prefix() == Some(""))
    });
    let text = std::fs::read_to_string(user.project_file("atlas")).unwrap();
    assert!(text.contains("branch_prefix = \"\"\n"), "{text}");
    assert!(!page.read_with(cx, |page, cx| page.branch_prefix_savable(cx)));
    assert!(
        !page.read_with(cx, |page, _| page.is_editing_branch_prefix()),
        "the dialog closed"
    );
}

#[gpui_kit::test]
fn a_refused_branch_prefix_is_said_under_its_field_and_the_dialog_stays(cx: &mut TestAppContext) {
    let user = user();
    project(&user, "atlas");
    let (shell, cx) = window(&user, Arc::new(user.connector()), 1280., cx);
    let page = open_project_settings(&shell, "atlas", cx);
    choose_tab("setup", cx);
    settle(cx);
    cx.update(|window, cx| window.click("branch-prefix-edit-atlas", cx));
    settle(cx);
    let field = page
        .read_with(cx, |page, _| page.branch_prefix_field().cloned())
        .expect("the field is made once the dialog is drawn");
    field.update_in(cx, |field, window, cx| {
        field.set_value("my app", window, cx)
    });
    settle(cx);
    cx.update(|window, cx| window.click("branch-prefix-save-atlas", cx));
    let error = "branch-prefix-input-field-atlas-error";
    until(&shell, cx, "the refusal is said under the field", |cx| {
        text_of(error, cx).is_some()
    });
    settle(cx);
    let said = text_of(error, cx).unwrap();
    assert!(said.contains("must not hold spaces"), "{said}");
    assert!(page.read_with(cx, |page, _| page.is_editing_branch_prefix()));
    assert!(
        !toasts(&shell, cx)
            .iter()
            .any(|title| title.contains("Not saved")),
        "said under the field, not in a toast"
    );
    // Typing again takes the refusal away.
    cx.update(|window, cx| window.click("branch-prefix-input-atlas", cx));
    cx.simulate_input("x");
    settle(cx);
    assert!(text_of(error, cx).is_none_or(|said| said.is_empty()));
}

#[gpui_kit::test]
fn the_branch_prefix_and_format_are_in_one_section(cx: &mut TestAppContext) {
    let user = user();
    project(&user, "atlas");
    let (shell, cx) = window(&user, Arc::new(user.connector()), 1280., cx);
    cx.simulate_resize(size(px(1280.), px(1600.)));
    open_project_settings(&shell, "atlas", cx);
    choose_tab("setup", cx);

    // One section titled once, its two fields labelled once, no section of their own.
    assert_eq!(
        text_of("branches-section-atlas-title", cx),
        Some("Branches".to_owned())
    );
    assert_eq!(
        text_of("branch-prefix-field-atlas-label", cx),
        Some("Prefix".to_owned())
    );
    assert_eq!(
        text_of("branch-format-field-atlas-label", cx),
        Some("Allowed names".to_owned())
    );
    cx.update(|window, _| {
        for gone in [
            "branch-prefix-section-atlas-title",
            "branch-format-section-atlas-title",
        ] {
            assert!(window.try_find(gone).is_none(), "{gone} is still drawn");
        }
        // In order: the section, the prefix, the format, and the setup only after them.
        let y = |id| window.find(id).bounds().origin.y;
        assert!(y("branches-section-atlas-title") < y("branch-prefix-field-atlas-label"));
        assert!(y("branch-prefix-field-atlas-label") < y("branch-format-field-atlas-label"));
        assert!(y("branch-format-field-atlas-label") < y("setup-title"));
    });
}

#[gpui_kit::test]
fn a_prefix_the_format_refuses_is_warned_under_the_prefix(cx: &mut TestAppContext) {
    let user = user();
    project(&user, "atlas");
    let (shell, cx) = window(&user, Arc::new(user.connector()), 1280., cx);
    cx.simulate_resize(size(px(1280.), px(1600.)));
    let page = open_project_settings(&shell, "atlas", cx);
    choose_tab("setup", cx);
    let warning = "branch-prefix-input-field-atlas-warning";

    // The prefix alone, or a prefix the format accepts, says nothing.
    cx.update(|window, _| assert!(window.try_find(warning).is_none()));
    let format = page.read_with(cx, |page, _| page.convention("branch_format").clone());
    cx.update(|window, cx| window.click("branch-format-edit-atlas", cx));
    settle(cx);
    format.update_in(cx, |s, window, cx| {
        s.type_text("^(feat|fix|chore)/[A-Z]+-[0-9]+-[a-z0-9-]+$", window, cx)
    });
    settle(cx);
    cx.update(|window, cx| window.click("branch-format-save-atlas", cx));
    until(&shell, cx, "the daemon keeps the format", |cx| {
        format.read_with(cx, |s, _| s.saved().is_some_and(|saved| !saved.is_empty()))
    });
    settle(cx);
    cx.update(|window, cx| window.click("branch-prefix-edit-atlas", cx));
    settle(cx);
    let field = page
        .read_with(cx, |page, _| page.branch_prefix_field().cloned())
        .expect("the field is made once the dialog is drawn");
    field.update_in(cx, |field, window, cx| field.set_value("feat", window, cx));
    settle(cx);
    cx.update(|window, _| assert!(window.try_find(warning).is_none()));

    // A prefix the format refuses is warned about under the prefix's field, and still savable.
    field.update_in(cx, |field, window, cx| {
        field.set_value("feature", window, cx)
    });
    settle(cx);
    assert_eq!(
        text_of(warning, cx),
        Some("New workspaces get feature/…, which the branch format refuses.".to_owned())
    );
    assert!(page.read_with(cx, |page, cx| page.branch_prefix_savable(cx)));
    cx.update(|window, _| {
        let y = |id| window.find(id).bounds().origin.y;
        assert!(y("branch-prefix-input-atlas") < y(warning));
    });

    // A prefix the format accepts again takes the warning away.
    field.update_in(cx, |field, window, cx| field.set_value("fix", window, cx));
    settle(cx);
    cx.update(|window, _| assert!(window.try_find(warning).is_none()));
}

#[gpui_kit::test]
fn the_branch_format_and_the_pull_request_template_are_saved_from_the_project_s_settings(
    cx: &mut TestAppContext,
) {
    let user = user();
    project(&user, "atlas");
    let (shell, cx) = window(&user, Arc::new(user.connector()), 1280., cx);
    // Tall enough for the Setup tab's sections, the branch format among them, to be clicked.
    cx.simulate_resize(size(px(1280.), px(1600.)));
    let page = open_project_settings(&shell, "atlas", cx);
    choose_tab("setup", cx);
    settle(cx);
    let format = page.read_with(cx, |page, _| page.convention("branch_format").clone());
    assert_eq!(
        format.read_with(cx, |s, _| s.saved().map(str::to_owned)),
        Some(String::new())
    );
    assert!(!format.read_with(cx, |s, cx| s.savable(cx)));

    // A pattern that is no regular expression, typed in its dialog: refused under its field,
    // nothing written.
    cx.update(|window, cx| window.click("branch-format-edit-atlas", cx));
    settle(cx);
    format.update_in(cx, |s, window, cx| s.type_text("^(feat", window, cx));
    settle(cx);
    assert!(format.read_with(cx, |s, cx| s.savable(cx)));
    cx.update(|window, cx| window.click("branch-format-save-atlas", cx));
    until(&shell, cx, "the pattern is refused", |cx| {
        format.read_with(cx, |s, _| s.problem().is_some())
    });
    let problem = format.read_with(cx, |s, _| s.problem().unwrap().to_owned());
    assert!(problem.contains("unclosed group"), "{problem}");
    settle(cx);
    assert_eq!(
        text_of("branch-format-input-field-atlas-error", cx),
        Some(problem.clone())
    );
    let text = std::fs::read_to_string(user.project_file("atlas")).unwrap();
    assert!(!text.contains("branch_format"), "{text}");

    // Typing again takes the refusal away; a pattern is saved, and the daemon says so.
    let pattern = "^(feat|fix)/[A-Z]+-[0-9]+-[a-z0-9-]+$";
    cx.update(|window, cx| window.click("branch-format-input-atlas", cx));
    cx.simulate_input("|fix)/[A-Z]+-[0-9]+-[a-z0-9-]+$");
    settle(cx);
    assert_eq!(
        format.read_with(cx, |s, cx| s.typed(cx)),
        Some(pattern.to_owned())
    );
    assert_eq!(
        format.read_with(cx, |s, _| s.problem().map(str::to_owned)),
        None
    );
    cx.update(|window, cx| window.click("branch-format-save-atlas", cx));
    until(&shell, cx, "the daemon keeps the pattern", |cx| {
        format.read_with(cx, |s, _| s.saved() == Some(pattern))
    });
    let text = std::fs::read_to_string(user.project_file("atlas")).unwrap();
    assert!(text.contains("branch_format = "), "{text}");
    assert!(!format.read_with(cx, |s, cx| s.savable(cx)));
    assert!(
        !format.read_with(cx, |s, _| s.is_open()),
        "the dialog closed"
    );
    settle(cx);
    assert_eq!(
        text_of("branch-format-value-atlas", cx).as_deref(),
        Some(pattern)
    );

    // The template, under the message checks: the Instructions tab is tall.
    cx.simulate_resize(size(px(1280.), px(3200.)));
    choose_tab("rules", cx);
    let template = page.read_with(cx, |page, _| {
        page.convention("pull_request_template").clone()
    });
    let written = "## Why\n\n## How to verify\n";
    cx.update(|window, cx| window.click("pull-request-template-edit-atlas", cx));
    settle(cx);
    template.update_in(cx, |s, window, cx| s.type_text(written, window, cx));
    settle(cx);
    cx.update(|window, cx| window.click("pull-request-template-save-atlas", cx));
    until(&shell, cx, "the daemon keeps the template", |cx| {
        template.read_with(cx, |s, _| s.saved() == Some(written))
    });
    let shown = user
        .call("project.settings", json!({"name": "atlas"}))
        .unwrap();
    assert_eq!(shown["pull_request_template"], written);
    settle(cx);
    assert_eq!(
        cx.update(|window, cx| window.simulate_next_frame(cx)),
        0,
        "nothing moves at rest"
    );
}

#[gpui_kit::test]
fn a_relative_folder_is_refused_under_its_field_and_nothing_is_written(cx: &mut TestAppContext) {
    let user = user();
    project(&user, "atlas");
    let (shell, cx) = window(&user, Arc::new(user.connector()), 1280., cx);
    let settings = open_settings(&shell, cx);
    choose_settings_tab("general", cx);
    let section = settings.read_with(cx, |page, _| page.workspaces_folder().clone());
    until(&shell, cx, "the default is read", |cx| {
        section.read_with(cx, |section, _| section.shown().is_some())
    });
    // The choice crossfades in from its skeleton.
    settle(cx);
    cx.update(|window, cx| window.click("workspaces-choice-default-own", cx));
    settle(cx);
    type_folder(&section, "worktrees/<project>", cx);
    cx.update(|window, cx| window.click("workspaces-save-default", cx));
    until(&shell, cx, "the refusal is shown", |cx| {
        section.read_with(cx, |s, _| s.problem().is_some())
    });
    settle(cx);
    let said = text_of("workspaces-problem-default", cx).expect("said under the field");
    assert!(said.starts_with("path: must be absolute"), "{said}");
    assert!(!user.path("config/flottille/workspaces.toml").exists());

    // Typing again clears it, folding the line away.
    cx.update(|window, cx| window.click("workspaces-path-default", cx));
    cx.simulate_input("x");
    settle(cx);
    assert!(section.read_with(cx, |s, _| s.problem().is_none()));
    cx.update(|window, _| assert!(window.try_find("workspaces-problem-default").is_none()));
}

#[gpui_kit::test]
fn a_workspaces_folder_chosen_is_saved_and_the_data_line_shows_the_real_folder(
    cx: &mut TestAppContext,
) {
    use flottille_window::workspaces_folder::Place;

    let user = user();
    project(&user, "atlas");
    let (shell, cx) = window(&user, Arc::new(user.connector()), 1280., cx);
    let settings = open_settings(&shell, cx);
    choose_settings_tab("general", cx);
    let section = settings.read_with(cx, |page, _| page.workspaces_folder().clone());
    until(&shell, cx, "the default is read", |cx| {
        section.read_with(cx, |section, _| section.shown().is_some())
    });
    settle(cx);
    // The XDG folder of this user, not a path written in the window's code.
    let said = text_of("workspaces-choice-default-data-line", cx).expect("the line is shown");
    let data = user.path("data/flottille");
    assert!(
        said.starts_with(&format!("{}/workspaces/<project>", data.display())),
        "{said}"
    );
    assert!(!said.contains(".local/share"), "{said}");

    cx.update(|window, cx| window.click("workspaces-choice-default-beside", cx));
    until(&shell, cx, "the folder is kept", |cx| {
        section.read_with(cx, |section, _| {
            section
                .shown()
                .is_some_and(|shown| shown.place == Place::Beside)
        })
    });
    assert_eq!(
        toasts(&shell, cx),
        Vec::<String>::new(),
        "the choice shows it"
    );
}

#[gpui_kit::test]
fn a_refused_beside_is_a_failure_toast_and_not_a_line_under_the_field(cx: &mut TestAppContext) {
    let user = user();
    project(&user, "atlas");
    // A folder where the file goes: the daemon cannot keep the choice.
    std::fs::create_dir_all(user.path("config/flottille/workspaces.toml")).unwrap();
    let (shell, cx) = window(&user, Arc::new(user.connector()), 1280., cx);
    let settings = open_settings(&shell, cx);
    choose_settings_tab("general", cx);
    let section = settings.read_with(cx, |page, _| page.workspaces_folder().clone());
    until(&shell, cx, "the default is read", |cx| {
        section.read_with(cx, |section, _| section.shown().is_some())
    });

    // The choice crossfades in from its skeleton.
    settle(cx);
    cx.update(|window, cx| window.click("workspaces-choice-default-beside", cx));

    toast_said(&shell, "The workspaces folder was not kept", cx);
    settle(cx);
    assert!(section.read_with(cx, |s, _| s.problem().is_none()));
    cx.update(|window, _| assert!(window.try_find("workspaces-problem-default").is_none()));
    assert!(
        !toasts(&shell, cx)
            .iter()
            .any(|title| title.contains("saved")),
        "no success"
    );
}

#[gpui_kit::test]
fn a_refused_path_stays_under_its_field_without_a_toast(cx: &mut TestAppContext) {
    let user = user();
    project(&user, "atlas");
    let (shell, cx) = window(&user, Arc::new(user.connector()), 1280., cx);
    let settings = open_settings(&shell, cx);
    choose_settings_tab("general", cx);
    let section = settings.read_with(cx, |page, _| page.workspaces_folder().clone());
    until(&shell, cx, "the default is read", |cx| {
        section.read_with(cx, |section, _| section.shown().is_some())
    });
    // The choice crossfades in from its skeleton.
    settle(cx);
    cx.update(|window, cx| window.click("workspaces-choice-default-own", cx));
    settle(cx);
    type_folder(&section, "~/Worktrees", cx);
    cx.update(|window, cx| window.click("workspaces-save-default", cx));
    until(&shell, cx, "the refusal is shown", |cx| {
        section.read_with(cx, |s, _| s.problem().is_some())
    });
    settle(cx);

    let said = text_of("workspaces-problem-default", cx).expect("said under the field");
    assert!(said.contains("must hold <project>"), "{said}");
    assert_eq!(toasts(&shell, cx), Vec::<String>::new());
}

#[gpui_kit::test]
fn the_project_page_says_when_the_default_cannot_be_followed(cx: &mut TestAppContext) {
    let user = user();
    project(&user, "atlas");
    let file = user.path("config/flottille/workspaces.toml");
    std::fs::write(&file, "place = \"own\"\npath = \"relative\"\n").unwrap();
    let (shell, cx) = window(&user, Arc::new(user.connector()), 1280., cx);
    let page = open_project_settings(&shell, "atlas", cx);
    choose_tab("setup", cx);
    let own = page.read_with(cx, |page, _| page.workspaces_folder().clone());
    until(&shell, cx, "the project's folder is read", |cx| {
        own.read_with(cx, |s, _| s.folder().is_some())
    });
    settle(cx);

    let line = text_of("workspaces-folder-atlas", cx).expect("the folder line");

    assert!(
        line.contains("The default cannot be followed, so the data folder is used"),
        "{line}"
    );
    assert!(line.contains("path: must be absolute"), "{line}");
}

/// The bounds of the element `id` of the open window.
fn bounds_of(
    cx: &mut VisualTestContext,
    id: impl Into<gpui_kit::ElementId>,
) -> gpui_kit::Bounds<gpui_kit::Pixels> {
    let id = id.into();
    cx.update(|window, _| window.find(id).bounds())
}

/// A lead with two workers in a turn, the rail settled.
fn lead_and_two_workers<'a>(
    user: &User,
    cx: &'a mut TestAppContext,
) -> (String, String, String, &'a mut VisualTestContext) {
    let (lead, mcp, _) = lead_in_w(user);
    let (first, _a) = worker(user, &mcp, "build the form");
    let (second, _b) = worker(user, &mcp, "write the tests");
    let (shell, cx) = open_session(user, &lead, 1280., cx);
    let page = session_page(&shell, cx);
    until(&shell, cx, "the rail shows the three agents", |cx| {
        rail_ids(&page, cx).len() == 3
    });
    settle(cx);
    (lead, first, second, cx)
}

/// Whether two positions are within half a pixel of each other: a line of one pixel is centred.
fn near(a: gpui_kit::Pixels, b: gpui_kit::Pixels) -> bool {
    f32::from(a - b).abs() <= 0.5
}

/// The middle of the vertical line a turn draws: its left border, one pixel wide.
fn line_x(turn: gpui_kit::Bounds<gpui_kit::Pixels>) -> gpui_kit::Pixels {
    turn.left() + gpui_kit::px(0.5)
}

/// Where a turn meets its row: its bottom border, one pixel high.
fn turn_y(turn: gpui_kit::Bounds<gpui_kit::Pixels>) -> gpui_kit::Pixels {
    turn.bottom() - gpui_kit::px(0.5)
}

/// The turn of the kit's connector on the rail's row `row`.
fn turn_of(row: &str) -> gpui_kit::ElementId {
    gpui_design_system::tie_turn_id(gpui_kit::ElementId::Name(row.to_owned().into()))
}

/// The line that goes on below the turn on the row `row`.
fn below_of(row: &str) -> gpui_kit::ElementId {
    gpui_design_system::tie_below_id(gpui_kit::ElementId::Name(row.to_owned().into()))
}

/// The shape the state icon of the row `row` is drawn with, and the bounds of that shape.
fn glyph_of(cx: &mut VisualTestContext, row: &str) -> (Mark, gpui_kit::Bounds<gpui_kit::Pixels>) {
    let scope = format!("rail-mark-{row}");
    cx.update(|window, _| {
        let within = window.within(scope.clone());
        [
            Mark::Spinner,
            Mark::Pulse,
            Mark::Hollow,
            Mark::Clock,
            Mark::Person,
            Mark::Check,
            Mark::Cross,
        ]
        .into_iter()
        .find_map(|mark| {
            within
                .try_find(mark_id(mark))
                .map(|found| (mark, found.bounds()))
        })
        .unwrap_or_else(|| panic!("no icon drawn in {scope}"))
    })
}

#[gpui_kit::test]
fn a_parent_s_line_leaves_from_the_middle_of_its_icon(cx: &mut TestAppContext) {
    let user = team_user();
    let (lead, first, _second, cx) = lead_and_two_workers(&user, cx);

    let (mark, icon) = glyph_of(cx, &lead);
    assert_eq!(mark, Mark::Hollow, "a lead between its turns");
    let turn = bounds_of(cx, turn_of(&first));
    assert!(
        near(line_x(turn), icon.center().x),
        "under the middle of the parent's drawn icon: {turn:?} {icon:?}"
    );
    assert!(
        near(turn.top(), icon.bottom()),
        "from the bottom of the parent's drawn icon: {turn:?} {icon:?}"
    );
}

#[gpui_kit::test]
fn a_child_s_turn_ends_at_its_icon_s_middle(cx: &mut TestAppContext) {
    let user = team_user();
    let (_lead, first, second, cx) = lead_and_two_workers(&user, cx);

    for child in [&first, &second] {
        let (mark, icon) = glyph_of(cx, child);
        assert_eq!(mark, Mark::Spinner, "a worker in its turn");
        let turn = bounds_of(cx, turn_of(child));
        assert!(
            near(turn.right(), icon.left()),
            "against the left side of the drawn icon: {turn:?} {icon:?}"
        );
        assert!(
            near(turn_y(turn), icon.center().y),
            "at the vertical middle of the icon: {turn:?} {icon:?}"
        );
    }
}

#[gpui_kit::test]
fn a_two_line_row_is_met_at_its_icon_not_between_its_lines(cx: &mut TestAppContext) {
    let user = team_user();
    let (_lead, first, _second, cx) = lead_and_two_workers(&user, cx);

    let turn = bounds_of(cx, turn_of(&first));
    let (_, icon) = glyph_of(cx, &first);
    let name = bounds_of(cx, format!("rail-name-{first}"));
    let said = bounds_of(cx, format!("rail-runs-on-{first}"));
    assert!(
        f32::from(icon.center().y - name.center().y).abs() <= 1.,
        "the icon sits on the first line: {icon:?} {name:?}"
    );
    let at = turn_y(turn);
    assert!(
        at > name.top() && at < name.bottom() && at < said.top(),
        "the turn meets the first line, not between the two: {turn:?} {name:?} {said:?}"
    );
}

#[gpui_kit::test]
fn the_line_stops_at_the_last_child(cx: &mut TestAppContext) {
    let user = team_user();
    let (_lead, first, second, cx) = lead_and_two_workers(&user, cx);

    let below = bounds_of(cx, below_of(&first));
    let last = bounds_of(cx, turn_of(&second));
    let (_, icon) = glyph_of(cx, &second);
    assert!(
        near(below.left(), last.left()),
        "one line down to the last child: {below:?} {last:?}"
    );
    assert!(
        near(turn_y(last), icon.center().y),
        "it ends in the last child's turn: {last:?} {icon:?}"
    );
    cx.update(|window, _| {
        assert!(
            window.try_find(below_of(&second)).is_none(),
            "nothing runs on below the last child"
        );
        assert!(
            window
                .try_find(gpui_design_system::tie_through_id(
                    gpui_kit::ElementId::Name(second.clone().into()),
                    0
                ))
                .is_none(),
            "nothing runs past the last child"
        );
    });
}

#[gpui_kit::test]
fn the_first_child_s_line_follows_the_root_s_icon_as_its_waiting_line_unfolds_and_folds(
    cx: &mut TestAppContext,
) {
    // The clock is the test's, so that the wake can come due.
    let user = team_user().with_env("FLOTTILLE_TEST_CLOCK", "1");
    let (lead, mcp, _) = lead_in_w(&user);
    let (first, _a) = worker(&user, &mcp, "build the form");
    let (_second, _b) = worker(&user, &mcp, "write the tests");
    let (shell, cx) = open_session(&user, &lead, 1280., cx);
    let page = session_page(&shell, cx);
    until(&shell, cx, "the rail shows the three agents", |cx| {
        rail_ids(&page, cx).len() == 3
    });
    settle(cx);
    let waiting = format!("rail-waiting-{lead}");
    let meets = |cx: &mut VisualTestContext| {
        let (_, icon) = glyph_of(cx, &lead);
        let turn = bounds_of(cx, turn_of(&first));
        assert!(
            near(turn.top(), icon.bottom()) && near(line_x(turn), icon.center().x),
            "from the bottom of the root's icon: {turn:?} {icon:?}"
        );
        icon
    };
    let alone = meets(cx);

    // Its second line unfolds: its icon moves up with its first line, and the line with it.
    let woken = mcp.call("wake", json!({"minutes": 20, "why": "the build"}));
    assert!(!woken.error, "{}", woken.text);
    until(&shell, cx, "the root says what it waits for", |cx| {
        cx.update(|window, _| window.try_find(waiting.clone()).is_some())
    });
    settle(cx);
    let waits = meets(cx);
    assert!(
        waits.top() < alone.top(),
        "it moved up: {alone:?} {waits:?}"
    );

    // It folds away as the wake comes due, over the panel's duration, which passes only as the
    // clock moves: the icon comes back down, and the line with it.
    user.call("test.advance", json!({"ms": 21 * 60_000}))
        .unwrap();
    until_time_passes(&shell, cx, "the waiting line folded away", |cx| {
        cx.update(|window, _| window.try_find(waiting.clone()).is_none())
    });
    settle(cx);
    let back = meets(cx);
    assert!(near(back.top(), alone.top()), "{alone:?} {back:?}");
}

#[gpui_kit::test]
fn a_child_s_turn_follows_its_icon_as_it_swaps(cx: &mut TestAppContext) {
    let user = team_user();
    // The child's turn lasts until the test releases it: running, then idle.
    user.fake_script(json!({"turns": [
        {"when": "HOLD", "do": [{"hold": "release"}]},
    ]}));
    let (lead, mcp, _) = lead_in_w(&user);
    let child = worker_doing(&mcp, "HOLD", "build the form");
    let (shell, cx) = open_session(&user, &lead, 1280., cx);
    let page = session_page(&shell, cx);
    until(&shell, cx, "the rail shows the child", |cx| {
        rail_ids(&page, cx).len() == 2
    });
    settle(cx);
    until(&shell, cx, "the child runs", |cx| {
        glyph_of(cx, &child).0 == Mark::Spinner
    });
    settle(cx);

    // Its turn ends: its spinner swaps to the idle ring, which grows in from smaller.
    std::fs::write(user.path("fake/release"), "").unwrap();
    until(&shell, cx, "the child's icon swaps", |cx| {
        glyph_of(cx, &child).0 == Mark::Hollow
    });
    let mut mid = 0;
    for _ in 0..30 {
        let (mark, icon) = glyph_of(cx, &child);
        let turn = bounds_of(cx, turn_of(&child));
        assert!(
            near(turn.right(), icon.left()),
            "against the left side of the icon as drawn now: {turn:?} {icon:?}"
        );
        if mark == Mark::Hollow && f32::from(icon.size.width) < 7.9 {
            mid += 1;
        }
        cx.executor().advance_clock(Duration::from_millis(16));
        cx.run_until_parked();
        cx.update(|window, cx| window.simulate_next_frame(cx));
    }
    assert!(mid > 0, "sampled while the icon swaps");
}

#[gpui_kit::test]
fn the_rail_s_line_runs_on_between_two_children_of_one_parent(cx: &mut TestAppContext) {
    let user = team_user();
    let (lead, first, second, cx) = lead_and_two_workers(&user, cx);

    let first_turn = bounds_of(cx, turn_of(&first));
    let below = bounds_of(cx, below_of(&first));
    let second_turn = bounds_of(cx, turn_of(&second));
    let first_row = bounds_of(cx, format!("rail-agent-{first}"));
    assert_eq!(below.left(), first_turn.left(), "one line");
    assert_eq!(below.left(), second_turn.left(), "one line");
    assert_eq!(
        below.top(),
        first_turn.bottom(),
        "it goes on from the turn: {below:?} {first_turn:?}"
    );
    assert_eq!(
        below.bottom(),
        first_row.bottom(),
        "to the end of the row: {below:?} {first_row:?}"
    );
    assert_eq!(
        second_turn.top(),
        first_row.bottom(),
        "no gap before the next turn"
    );
    cx.update(|window, _| {
        assert!(
            window.try_find(below_of(&second)).is_none(),
            "nothing goes on past the last child"
        );
        assert!(
            window.try_find(format!("elbow-{lead}")).is_none(),
            "the root has no line"
        );
    });
}

/// A Flottille that takes the connection and never answers (#841): the window says so in a banner
/// above the page, with a way to restart it, and never that there is no project; once the
/// connection is let go, the banner folds away.
#[gpui_kit::test]
fn the_window_says_the_daemon_does_not_answer(cx: &mut TestAppContext) {
    let user = user();
    let socket = user.path("silent.sock");
    let listener = std::os::unix::net::UnixListener::bind(&socket).unwrap();
    // Every connection is taken and kept, and nothing is ever read from it nor written to it.
    let kept = Arc::new(std::sync::Mutex::new(Vec::new()));
    let keeping = kept.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            keeping.lock().unwrap().push(stream);
        }
    });
    // Once restarted, the window reaches a Flottille that answers.
    let restored = Arc::new(AtomicBool::new(false));
    let (answering, connector) = (restored.clone(), user.connector());
    let connect: Connect = Arc::new(move || match answering.load(Ordering::SeqCst) {
        true => connector(),
        false => std::os::unix::net::UnixStream::connect(&socket),
    });
    // Before the window asks anything. It gives up on a Flottille after two seconds, not thirty.
    let limit = Duration::from_secs(2);
    link::not_answering_after_on_this_thread(limit);
    let asked = Instant::now();
    let (shell, cx) = window(&user, connect, 1280., cx);
    let restarted = Arc::new(AtomicUsize::new(0));
    let released = Arc::new(AtomicBool::new(false));
    let folded = Arc::new(AtomicBool::new(false));
    let (counted, release, done) = (restarted.clone(), released.clone(), folded.clone());
    shell.update(cx, |shell, _| {
        // A restart that takes a while, then lets go of every connection, as a daemon ended does,
        // and ends only once the banner folded away: it is said to run all along.
        shell.set_restart(Arc::new(move || {
            counted.fetch_add(1, Ordering::SeqCst);
            while !release.load(Ordering::SeqCst) {
                std::thread::sleep(Duration::from_millis(10));
            }
            restored.store(true, Ordering::SeqCst);
            for stream in kept.lock().unwrap().drain(..) {
                let _ = stream.shutdown(std::net::Shutdown::Both);
            }
            while !done.load(Ordering::SeqCst) {
                std::thread::sleep(Duration::from_millis(10));
            }
        }))
    });

    until_while(
        &shell,
        cx,
        "the window says Flottille does not answer",
        || asked.elapsed() < limit + Duration::from_secs(20),
        |cx| {
            assert!(
                text_of("first-bot", cx).is_none(),
                "an empty store is said of a Flottille that never answered"
            );
            text_of("not-answering-title", cx).is_some()
        },
    );
    assert!(asked.elapsed() >= limit, "{:?}", asked.elapsed());
    assert_eq!(
        text_of("not-answering-title", cx).as_deref(),
        Some("Flottille is not answering")
    );
    let since = text_of("not-answering-since", cx).unwrap();
    assert!(since.starts_with("It has not answered since "), "{since}");
    assert!(cx.update(|window, _| window.try_find("first-bot").is_none()));

    // The banner unfolds before its button can be clicked.
    until_time_passes(&shell, cx, "the banner unfolded", |cx| {
        cx.update(|window, _| {
            window
                .try_find("restart-flottille")
                .is_some_and(|button| button.visible())
        })
    });
    settle(cx);
    cx.update(|window, cx| window.click("restart-flottille", cx));
    until(&shell, cx, "Restart says it runs", |cx| {
        text_of("restart-flottille", cx).as_deref() == Some("Restarting…")
    });
    // Clicked again while it runs: nothing more.
    cx.update(|window, cx| window.click("restart-flottille", cx));
    cx.run_until_parked();
    assert_eq!(restarted.load(Ordering::SeqCst), 1);

    released.store(true, Ordering::SeqCst);
    // Answered again, it folds away still saying it restarts, and cannot be clicked meanwhile.
    until_time_passes(&shell, cx, "the banner folds away", |cx| {
        let shown = cx.update(|window, _| {
            window
                .try_find("restart-flottille")
                .is_some_and(|button| button.visible())
        });
        if shown {
            assert_eq!(
                text_of("restart-flottille", cx).as_deref(),
                Some("Restarting…")
            );
            cx.update(|window, cx| window.click("restart-flottille", cx));
        }
        cx.update(|window, _| window.try_find("not-answering-banner").is_none())
    });
    assert_eq!(restarted.load(Ordering::SeqCst), 1);
    folded.store(true, Ordering::SeqCst);
    settle(cx);
    assert_eq!(pending_frames(cx), 0, "nothing is redrawn at rest");
}

// ── A dialog open holds the update back, Settings left open does not (#1572) ─────────────────

/// How many connections hold this machine's update back, as the daemon says it.
fn update_holds(user: &User) -> u64 {
    user.call("update.show", json!({})).unwrap()["holds"]
        .as_u64()
        .unwrap()
}

#[gpui_kit::test]
fn a_new_task_dialog_being_filled_holds_the_update_back(cx: &mut TestAppContext) {
    let user = user();
    project(&user, "atlas");
    let (shell, cx) = window(&user, Arc::new(user.connector()), 1280., cx);
    sections_of(&shell, "atlas", "tasks", cx);
    assert_eq!(update_holds(&user), 0);

    // A dialog its page draws, not the window's host of dialogs.
    cx.update(|window, cx| window.click("add-task", cx));

    until(&shell, cx, "the hold", |_| update_holds(&user) == 1);
    cx.update(|window, cx| window.click("task-modal-cancel", cx));
    until(&shell, cx, "the hold let go", |_| update_holds(&user) == 0);
}

#[gpui_kit::test]
fn an_edit_dialog_of_settings_holds_the_update_back(cx: &mut TestAppContext) {
    let user = user();
    let (shell, cx) = window(&user, Arc::new(user.connector()), 1280., cx);
    let settings = open_settings(&shell, cx);
    choose_settings_tab("general", cx);
    let section = settings.read_with(cx, |page, _| page.workspaces_folder().clone());
    until(&shell, cx, "the default is read", |cx| {
        section.read_with(cx, |section, _| section.shown().is_some())
    });
    settle(cx);

    cx.update(|window, cx| window.click("workspaces-choice-default-own", cx));

    until(&shell, cx, "the hold", |_| update_holds(&user) == 1);
    cx.update(|window, cx| window.click("workspaces-dialog-cancel", cx));
    until(&shell, cx, "the hold let go, Settings still open", |_| {
        update_holds(&user) == 0
    });
}

#[gpui_kit::test]
fn settings_left_open_does_not_hold_the_update_back(cx: &mut TestAppContext) {
    let user = user();
    let (shell, cx) = window(&user, Arc::new(user.connector()), 1280., cx);

    open_settings(&shell, cx);
    choose_settings_tab("general", cx);
    settle(cx);
    settle(cx);

    // Every edit in Settings is a dialog, which holds: Settings itself does not. A hold is taken
    // on a thread of its own: time for one to reach the daemon.
    std::thread::sleep(std::time::Duration::from_millis(500));
    settle(cx);
    assert_eq!(update_holds(&user), 0);
}

#[gpui_kit::test]
fn a_dialog_whose_page_is_gone_holds_the_update_back_no_more(cx: &mut TestAppContext) {
    let user = user();
    project(&user, "atlas");
    let (shell, cx) = window(&user, Arc::new(user.connector()), 1280., cx);
    sections_of(&shell, "atlas", "tasks", cx);
    cx.update(|window, cx| window.click("add-task", cx));
    until(&shell, cx, "the hold", |_| update_holds(&user) == 1);

    // The project's settings go with their dialog open, as when the project is removed or its
    // machine leaves: nothing is left to close the dialog.
    shell.update_in(cx, |shell, window, cx| {
        shell.open(Selection::Project("atlas".into()), window, cx)
    });
    // Their modal folds out, then they are let go.
    settle(cx);

    until(&shell, cx, "the hold let go", |_| update_holds(&user) == 0);
}

#[gpui_kit::test]
fn a_late_save_does_not_close_a_command_form_opened_since(cx: &mut TestAppContext) {
    let user = user();
    project(&user, "atlas");
    let (shell, cx) = window(&user, Arc::new(user.connector()), 1280., cx);
    sections_of(&shell, "atlas", "commands", cx);
    let section = commands_section(&shell, cx);
    let blank = |cx: &mut VisualTestContext| {
        section.update(cx, |s, cx| s.add(cx));
        settle(cx);
        cx.update(|window, cx| window.click("blank-command", cx));
        settle(cx);
    };
    // One added, then one refused: it says nothing.
    for (instructions, said) in [
        ("Remove the dead code.", "Command tidy added"),
        ("", "The command tidy was not added"),
    ] {
        blank(cx);
        let (name, description, text) = section.read_with(cx, |s, _| {
            (
                s.name_field().unwrap().clone(),
                s.description_field().unwrap().clone(),
                s.instructions_field().unwrap().clone(),
            )
        });
        cx.update(|window, cx| {
            name.update(cx, |f, cx| f.set_value("tidy", window, cx));
            description.update(cx, |f, cx| f.set_value("Tidy the branch", window, cx));
            text.update(cx, |f, cx| f.set_value(instructions, window, cx));
        });
        // The window reads an answer only as it is polled.
        section.update(cx, |s, cx| {
            s.save(cx);
            assert!(s.is_open(), "the answer waits");
            s.close(cx);
        });
        blank(cx);
        name.update_in(cx, |f, window, cx| f.set_value("ship", window, cx));
        save_answered(&shell, said, cx, |cx| {
            commands_listed(&shell, cx).iter().any(|c| c.name == "tidy")
        });
        let held = section.read_with(cx, |s, cx| {
            let name = name.read(cx).value().to_string();
            (s.is_open(), name, s.form_error().map(str::to_owned))
        });
        assert_eq!(held, (true, "ship".to_owned(), None), "{said}");
    }
}

#[gpui_kit::test]
fn a_late_save_does_not_close_a_skill_form_opened_since(cx: &mut TestAppContext) {
    let user = user();
    project(&user, "atlas");
    let (shell, cx) = window(&user, Arc::new(user.connector()), 1280., cx);
    sections_of(&shell, "atlas", "skills", cx);
    let section = skills_section(&shell, cx);
    let add = |cx: &mut VisualTestContext| {
        cx.update(|window, cx| window.click("add-skill", cx));
        settle(cx);
    };
    // One added, then one refused: nothing is at its path.
    for (path, said) in [
        ("README.md", "Skill style added"),
        ("nowhere.md", "The skill style was not added"),
    ] {
        add(cx);
        let (name, description, path_field) = section.read_with(cx, |s, _| {
            (
                s.name_field().unwrap().clone(),
                s.description_field().unwrap().clone(),
                s.path_field().unwrap().clone(),
            )
        });
        cx.update(|window, cx| {
            name.update(cx, |f, cx| f.set_value("style", window, cx));
            description.update(cx, |f, cx| f.set_value("writing code", window, cx));
            path_field.update(cx, |f, cx| f.set_value(path, window, cx));
        });
        // The window reads an answer only as it is polled.
        section.update(cx, |s, cx| {
            s.save(cx);
            assert!(s.is_open(), "the answer waits");
            s.close(cx);
        });
        settle(cx);
        add(cx);
        name.update_in(cx, |f, window, cx| f.set_value("tests", window, cx));
        save_answered(&shell, said, cx, |cx| {
            skills_listed(&shell, cx).iter().any(|s| s.name == "style")
        });
        let held = section.read_with(cx, |s, cx| {
            let name = name.read(cx).value().to_string();
            (s.is_open(), name, s.form_error().map(str::to_owned))
        });
        assert_eq!(held, (true, "tests".to_owned(), None), "{said}");
        section.update(cx, |s, cx| s.close(cx));
        settle(cx);
    }
}

#[gpui_kit::test]
fn a_late_save_does_not_close_a_task_form_opened_since(cx: &mut TestAppContext) {
    let user = user();
    project(&user, "atlas");
    let (shell, cx) = window(&user, Arc::new(user.connector()), 1280., cx);
    sections_of(&shell, "atlas", "tasks", cx);
    let section = tasks_section(&shell, cx);
    // One added, then one refused: shell syntax.
    for (line, said) in [
        ("cargo test", "Task test added"),
        ("cargo test | tee log", "The task test was not added"),
    ] {
        section.update_in(cx, |s, window, cx| s.open(None, window, cx));
        let (name, line_field) = section.read_with(cx, |s, _| {
            (
                s.name_field().unwrap().clone(),
                s.line_field().unwrap().clone(),
            )
        });
        cx.update(|window, cx| {
            name.update(cx, |f, cx| f.set_value("test", window, cx));
            line_field.update(cx, |f, cx| f.set_value(line, window, cx));
        });
        // The window reads an answer only as it is polled.
        section.update_in(cx, |s, window, cx| {
            s.save(cx);
            assert!(s.is_open(), "the answer waits");
            s.close(cx);
            s.open(None, window, cx);
        });
        name.update_in(cx, |f, window, cx| f.set_value("lint", window, cx));
        save_answered(&shell, said, cx, |cx| !tasks_listed(&shell, cx).is_empty());
        let held = section.read_with(cx, |s, cx| {
            let name = name.read(cx).value().to_string();
            (s.is_open(), name, s.form_error().map(str::to_owned))
        });
        assert_eq!(held, (true, "lint".to_owned(), None), "{said}");
    }
}

#[gpui_kit::test]
fn a_late_copy_does_not_close_the_copy_of_another_task(cx: &mut TestAppContext) {
    let user = user();
    project(&user, "atlas");
    project(&user, "beacon");
    for name in ["test", "lint"] {
        user.call(
            "task.add",
            json!({"project": "atlas", "name": name, "line": "cargo test"}),
        )
        .unwrap();
    }
    let (shell, cx) = window(&user, Arc::new(user.connector()), 1280., cx);
    sections_of(&shell, "atlas", "tasks", cx);
    let section = tasks_section(&shell, cx);
    // The window reads an answer only as it is polled.
    section.update(cx, |s, cx| {
        s.copy("test", cx);
        s.copy_to("beacon", cx);
        assert!(s.is_copying(), "the answer waits");
        s.copy("lint", cx);
    });
    toast_said(&shell, "Task test copied to beacon", cx);
    assert!(section.read_with(cx, |s, _| s.is_copying()));
    // It is there already: refused, which closes no other copy either.
    section.update(cx, |s, cx| {
        s.copy("test", cx);
        s.copy_to("beacon", cx);
        s.copy("lint", cx);
    });
    toast_said(&shell, "Task test was not copied to beacon", cx);
    assert!(section.read_with(cx, |s, _| s.is_copying()));
}

#[gpui_kit::test]
fn a_late_add_does_not_close_an_add_project_opened_since(cx: &mut TestAppContext) {
    let user = user();
    let folder = repository_at(&user, "work/beta");
    let (shell, form, cx) = add_project_open(&user, cx);
    cx.simulate_input(folder.to_str().unwrap());
    cx.simulate_keystrokes("enter");
    until(&shell, cx, "the repositories are detected", |cx| {
        form.read_with(cx, |f, _| f.detected().is_some())
    });
    settle(cx);
    // The window reads an answer only as it is polled.
    cx.update(|window, cx| window.click("add-project-next", cx));
    form.update_in(cx, |f, window, cx| {
        assert!(f.is_open(), "the answer waits");
        f.close(cx);
        f.open(false, None, window, cx);
    });
    let field = form.read_with(cx, |f, _| f.folder_field().clone());
    field.update_in(cx, |f, window, cx| f.set_value("/work/gamma", window, cx));
    until(&shell, cx, "the project is listed", |cx| {
        shell.read_with(cx, |s, _| {
            s.snapshot().projects.iter().any(|p| p.name == "beta")
        })
    });
    settle(cx);
    let held = form.read_with(cx, |f, cx| {
        (f.is_open(), field.read(cx).value().to_string())
    });
    assert_eq!(held, (true, "/work/gamma".to_owned()));
    assert!(
        settings_of(&shell, cx).is_none(),
        "beta's settings do not open under the form"
    );
}

#[gpui_kit::test]
fn a_late_creation_does_not_close_a_new_workspace_opened_since(cx: &mut TestAppContext) {
    let user = user();
    project(&user, "atlas");
    workspace(&user, "atlas", "taken");
    let (shell, cx) = window(&user, Arc::new(user.connector()), 1280., cx);
    open_project(&shell, "atlas", cx);
    let form = shell
        .read_with(cx, |s, _| s.new_workspace_of("atlas").cloned())
        .unwrap();
    let name = form.read_with(cx, |f, _| f.name_field().clone());
    // One made, then one refused: its name is taken.
    for (asked, said) in [
        ("login", "Workspace login is being prepared"),
        ("taken", "The workspace taken was not created"),
    ] {
        form.update_in(cx, |f, window, cx| f.open(window, cx));
        name.update_in(cx, |f, window, cx| f.set_value("", window, cx));
        cx.simulate_input(asked);
        // The window reads an answer only as it is polled.
        cx.simulate_keystrokes("enter");
        form.update_in(cx, |f, window, cx| {
            assert!(f.is_open(), "the answer waits");
            f.close(cx);
            f.open(window, cx);
        });
        name.update_in(cx, |f, window, cx| f.set_value("typed-since", window, cx));
        save_answered(&shell, said, cx, |cx| {
            card_of(&shell, Some("login"), cx).is_some()
        });
        let held = form.read_with(cx, |f, cx| {
            let name = name.read(cx).value().to_string();
            (f.is_open(), name, f.error().map(str::to_owned))
        });
        assert_eq!(held, (true, "typed-since".to_owned(), None), "{said}");
    }
}

#[gpui_kit::test]
fn a_refusal_whose_page_is_gone_is_said(cx: &mut TestAppContext) {
    let user = user();
    project(&user, "atlas");
    project(&user, "beacon");
    let (shell, cx) = window(&user, Arc::new(user.connector()), 1280., cx);
    sections_of(&shell, "atlas", "tasks", cx);
    let section = tasks_section(&shell, cx);
    section.update_in(cx, |s, window, cx| s.open(None, window, cx));
    let (name, line) = section.read_with(cx, |s, _| {
        (
            s.name_field().unwrap().clone(),
            s.line_field().unwrap().clone(),
        )
    });
    cx.update(|window, cx| {
        name.update(cx, |f, cx| f.set_value("test", window, cx));
        line.update(cx, |f, cx| f.set_value("cargo test | tee log", window, cx));
    });
    // The window reads an answer only as it is polled: another project's settings open before.
    section.update(cx, |s, cx| s.save(cx));
    shell.update_in(cx, |s, window, cx| {
        s.open(Selection::ProjectSettings("beacon".into()), window, cx)
    });
    toast_said(&shell, "The task test was not added", cx);
}

#[gpui_kit::test]
fn a_late_refusal_does_not_reach_an_add_project_opened_since(cx: &mut TestAppContext) {
    let user = user();
    let folder = repository_at(&user, "work/beta");
    let (shell, form, cx) = add_project_open(&user, cx);
    cx.simulate_input(folder.to_str().unwrap());
    cx.simulate_keystrokes("enter");
    until(&shell, cx, "the repositories are detected", |cx| {
        form.read_with(cx, |f, _| f.detected().is_some())
    });
    settle(cx);
    // Added from the command line meanwhile: refused. The window reads it only as it is polled.
    user.call("project.add", json!({"folder": folder, "name": "beta"}))
        .unwrap();
    cx.update(|window, cx| window.click("add-project-next", cx));
    form.update_in(cx, |f, window, cx| {
        assert!(f.is_open(), "the answer waits");
        f.close(cx);
        f.open(false, None, window, cx);
    });
    let field = form.read_with(cx, |f, _| f.folder_field().clone());
    field.update_in(cx, |f, window, cx| f.set_value("/work/gamma", window, cx));
    toast_said(&shell, "The project beta was not added", cx);
    let held = form.read_with(cx, |f, cx| {
        let typed = field.read(cx).value().to_string();
        (f.is_open(), typed, f.error().map(str::to_owned))
    });
    assert_eq!(held, (true, "/work/gamma".to_owned(), None));
}

#[gpui_kit::test]
fn a_command_read_late_does_not_replace_a_form_opened_since(cx: &mut TestAppContext) {
    let user = user();
    project(&user, "atlas");
    user.call(
        "command.add",
        json!({"project": "atlas", "template": "close"}),
    )
    .unwrap();
    let (connect, held) = holding_answers(&user, &["command.show"]);
    let (shell, cx) = window(&user, connect, 1280., cx);
    sections_of(&shell, "atlas", "commands", cx);
    let section = commands_section(&shell, cx);
    section.update(cx, |s, cx| {
        s.edit("close", cx);
        s.add(cx);
    });
    settle(cx);
    cx.update(|window, cx| window.click("blank-command", cx));
    settle(cx);
    let name = section.read_with(cx, |s, _| s.name_field().unwrap().clone());
    name.update_in(cx, |f, window, cx| f.set_value("ship", window, cx));
    held.lock().unwrap().clear();
    let since = Instant::now();
    until(&shell, cx, "the reading came", |_| {
        since.elapsed() > Duration::from_millis(500)
    });
    let kept = name.read_with(cx, |f, _| f.value().to_string());
    assert_eq!(kept, "ship");
}

#[gpui_kit::test]
fn a_skill_read_late_does_not_replace_a_form_opened_since(cx: &mut TestAppContext) {
    let user = user();
    project(&user, "atlas");
    user.call(
        "skill.add",
        json!({"project": "atlas", "name": "style", "description": "writing code",
            "path": "README.md"}),
    )
    .unwrap();
    let (connect, held) = holding_answers(&user, &["skill.show"]);
    let (shell, cx) = window(&user, connect, 1280., cx);
    sections_of(&shell, "atlas", "skills", cx);
    let section = skills_section(&shell, cx);
    section.update(cx, |s, cx| s.edit("style", cx));
    cx.update(|window, cx| window.click("add-skill", cx));
    settle(cx);
    let name = section.read_with(cx, |s, _| s.name_field().unwrap().clone());
    name.update_in(cx, |f, window, cx| f.set_value("tests", window, cx));
    held.lock().unwrap().clear();
    let since = Instant::now();
    until(&shell, cx, "the reading came", |_| {
        since.elapsed() > Duration::from_millis(500)
    });
    let kept = name.read_with(cx, |f, _| f.value().to_string());
    assert_eq!(kept, "tests");
}

#[gpui_kit::test]
fn a_task_opened_again_before_its_answer_shows_what_was_saved(cx: &mut TestAppContext) {
    let user = user();
    project(&user, "atlas");
    user.call(
        "task.add",
        json!({"project": "atlas", "name": "test", "line": "cargo test"}),
    )
    .unwrap();
    let (shell, cx) = window(&user, Arc::new(user.connector()), 1280., cx);
    sections_of(&shell, "atlas", "tasks", cx);
    let section = tasks_section(&shell, cx);
    until(&shell, cx, "the task is listed", |cx| {
        !tasks_listed(&shell, cx).is_empty()
    });
    settle(cx);
    cx.update(|window, cx| window.click("task-test", cx));
    let line = section.read_with(cx, |s, _| s.line_field().unwrap().clone());
    line.update_in(cx, |f, window, cx| {
        f.set_value("cargo test --all", window, cx)
    });
    // The window reads an answer only as it is polled.
    section.update(cx, |s, cx| {
        s.save(cx);
        s.close(cx);
    });
    settle(cx);
    cx.update(|window, cx| window.click("task-test", cx));
    until(&shell, cx, "the task is opened again", |cx| {
        section.read_with(cx, |s, _| s.is_open())
    });
    let shown = line.read_with(cx, |f, _| f.value().to_string());
    assert_eq!(shown, "cargo test --all");
}

/// Whether the element `id` is drawn.
fn drawn(id: &str, cx: &mut VisualTestContext) -> bool {
    let id = id.to_owned();
    cx.update(|window, _| window.try_find(id).is_some())
}

#[gpui_kit::test]
fn a_late_save_does_not_close_a_convention_opened_since(cx: &mut TestAppContext) {
    let user = user();
    project(&user, "atlas");
    let (shell, cx) = window(&user, Arc::new(user.connector()), 1280., cx);
    let page = open_project_settings(&shell, "atlas", cx);
    let format = page.read_with(cx, |page, _| page.convention("branch_format").clone());
    // One saved, then one refused: no regular expression.
    for (typed, said) in [
        ("^feat/.+$", "Branch format saved"),
        ("(", "The branch format of atlas was not saved"),
    ] {
        // The window reads an answer only as it is polled.
        format.update_in(cx, |s, window, cx| {
            s.edit(window, cx);
            s.type_text(typed, window, cx);
            s.save(cx);
            assert!(s.is_open(), "the answer waits");
            s.close(cx);
            s.edit(window, cx);
            s.type_text("^since$", window, cx);
        });
        save_answered(&shell, said, cx, |cx| {
            format.read_with(cx, |s, _| s.saved() == Some("^feat/.+$"))
        });
        let held = format.read_with(cx, |s, cx| {
            (s.is_open(), s.typed(cx), s.problem().map(str::to_owned))
        });
        assert_eq!(held, (true, Some("^since$".to_owned()), None), "{said}");
    }
}

#[gpui_kit::test]
fn a_late_save_does_not_close_the_message_checks_opened_since(cx: &mut TestAppContext) {
    let user = user();
    project(&user, "atlas");
    let (shell, cx) = window(&user, Arc::new(user.connector()), 1280., cx);
    let page = open_project_settings(&shell, "atlas", cx);
    let checks = page.read_with(cx, |page, _| page.message_checks().clone());
    // One saved, then one refused: it names no message.
    for (typed, said) in [
        ("lint-a {message}", "Message checks saved"),
        ("lint-a", "The message checks of atlas were not saved"),
    ] {
        // The window reads an answer only as it is polled.
        checks.update_in(cx, |s, window, cx| {
            let type_in = |s: &flottille_window::message_checks::MessageChecks,
                           text: &str,
                           window: &mut gpui_kit::Window,
                           cx: &mut gpui_kit::App| {
                let field = s.field().unwrap().clone();
                field.update(cx, |field, cx| field.set_value(text, window, cx));
            };
            s.edit(window, cx);
            type_in(s, typed, window, cx);
            s.save(cx);
            assert!(s.is_open(), "the answer waits");
            s.close(cx);
            s.edit(window, cx);
            type_in(s, "since {message}", window, cx);
        });
        save_answered(&shell, said, cx, |cx| {
            checks.read_with(cx, |s, _| s.saved().is_some_and(|saved| !saved.is_empty()))
        });
        let held = checks.read_with(cx, |s, cx| {
            (s.is_open(), s.typed(cx), s.problem().map(str::to_owned))
        });
        let since = Some("since {message}".to_owned());
        assert_eq!(held, (true, since, None), "{said}");
    }
}

#[gpui_kit::test]
fn a_late_save_does_not_close_the_commit_checks_opened_since(cx: &mut TestAppContext) {
    let user = user();
    project(&user, "atlas");
    let (shell, cx) = window(&user, Arc::new(user.connector()), 1280., cx);
    sections_of(&shell, "atlas", "commands", cx);
    let checks = settings_of(&shell, cx)
        .unwrap()
        .read_with(cx, |page, _| page.commit_checks().clone());
    until(&shell, cx, "the checks are read", |cx| {
        checks.read_with(cx, |s, _| s.repositories().is_some())
    });
    // One saved, then one refused: shell syntax.
    for (typed, said) in [
        ("lint-a --staged", "Commit checks of atlas saved"),
        ("lint-a | tee log", "Commit checks of atlas were not saved"),
    ] {
        // The window reads an answer only as it is polled.
        checks.update_in(cx, |s, window, cx| {
            s.edit(".", window, cx);
            let field = s.field(".", "pre-commit").unwrap();
            field.update(cx, |field, cx| field.set_value(typed, window, cx));
            s.save(".", cx);
            assert_eq!(s.editing(), Some("."), "the answer waits");
            s.close(cx);
            s.edit(".", window, cx);
            field.update(cx, |field, cx| field.set_value("since", window, cx));
        });
        save_answered(&shell, said, cx, |cx| {
            checks.read_with(cx, |s, _| !s.repositories().unwrap()[0].saved(0).is_empty())
        });
        let held = checks.read_with(cx, |s, cx| {
            let repository = &s.repositories().unwrap()[0];
            (
                s.editing().map(str::to_owned),
                repository.typed(0, cx),
                repository.problem().map(str::to_owned),
            )
        });
        let since = (Some(".".to_owned()), Some("since".to_owned()), None);
        assert_eq!(held, since, "{said}");
    }
}

#[gpui_kit::test]
fn a_late_save_does_not_close_a_setup_step_opened_since(cx: &mut TestAppContext) {
    use flottille_window::setup::Kind;

    let user = user();
    project(&user, "atlas");
    let (shell, cx) = window(&user, Arc::new(user.connector()), 1280., cx);
    sections_of(&shell, "atlas", "setup", cx);
    let page = settings_of(&shell, cx).unwrap();
    for teardown in [false, true] {
        let section = page.read_with(cx, |page, _| match teardown {
            true => page.teardown().clone(),
            false => page.setup().clone(),
        });
        until(&shell, cx, "the steps are read", |cx| {
            section.read_with(cx, |s, _| s.steps().is_some())
        });
        let refused = match teardown {
            true => "Teardown step 2 was not added",
            false => "Setup step 2 was not added",
        };
        // One added, then one refused: shell syntax.
        for (line, said) in [("npm ci", "Step 1 added"), ("npm ci | tee log", refused)] {
            // The window reads an answer only as it is polled.
            section.update_in(cx, |s, window, cx| {
                s.open(None, window, cx);
                s.choose_kind(Kind::Run, window, cx);
                let (value, label) = (
                    s.value_field().unwrap().clone(),
                    s.label_field().unwrap().clone(),
                );
                value.update(cx, |field, cx| field.set_value(line, window, cx));
                label.update(cx, |field, cx| field.set_value("Install", window, cx));
                s.save(cx);
                assert!(s.is_open(), "the answer waits: {:?}", s.form_error());
                s.close(cx);
                s.open(None, window, cx);
                value.update(cx, |field, cx| field.set_value("since", window, cx));
            });
            if said.contains(" not ") {
                toast_said(&shell, said, cx);
            }
            until(&shell, cx, "the step added is listed", |cx| {
                section.read_with(cx, |s, _| s.steps().is_some_and(|steps| steps.len() == 1))
            });
            let held = section.read_with(cx, |s, cx| {
                let typed = s.value_field().unwrap().read(cx).value().to_string();
                (s.is_open(), typed, s.form_error().map(str::to_owned))
            });
            assert_eq!(held, (true, "since".to_owned(), None), "{said}");
        }
        section.update(cx, |s, cx| s.close(cx));
        settle(cx);
    }
}

#[gpui_kit::test]
fn a_late_save_does_not_close_the_workspaces_folder_opened_since(cx: &mut TestAppContext) {
    use flottille_window::workspaces_folder::Place;

    let user = user();
    let atlas = project(&user, "atlas");
    let (shell, cx) = window(&user, Arc::new(user.connector()), 1280., cx);
    let settings = open_settings(&shell, cx);
    let section = settings.read_with(cx, |page, _| page.workspaces_folder().clone());
    until(&shell, cx, "the default is read", |cx| {
        section.read_with(cx, |section, _| section.shown().is_some())
    });
    let inside = atlas.join("others").to_str().unwrap().to_owned();
    // One saved, then one refused: inside a project.
    for (typed, said) in [
        ("~/Worktrees/<project>", "Workspaces folder saved"),
        (&inside, "The workspaces folder was not kept"),
    ] {
        // The window reads an answer only as it is polled.
        section.update_in(cx, |s, window, cx| {
            match s.place() {
                Place::Own => s.edit(window, cx),
                _ => s.choose(Place::Own, window, cx),
            }
            let field = s.field().unwrap().clone();
            field.update(cx, |field, cx| field.set_value(typed, window, cx));
            s.save(cx);
            assert!(s.is_open(), "the answer waits");
            s.close(cx);
            s.edit(window, cx);
            field.update(cx, |field, cx| field.set_value("~/since", window, cx));
        });
        save_answered(&shell, said, cx, |cx| {
            section.read_with(cx, |s, _| s.shown().is_some_and(|s| s.place == Place::Own))
        });
        let held = section.read_with(cx, |s, cx| {
            (s.is_open(), s.typed(cx), s.problem().map(str::to_owned))
        });
        assert_eq!(held, (true, Some("~/since".to_owned()), None), "{said}");
    }
}

#[gpui_kit::test]
fn a_late_save_does_not_close_the_travelled_folder_opened_since(cx: &mut TestAppContext) {
    let user = user();
    let atlas = project(&user, "atlas");
    let (shell, cx) = window(&user, Arc::new(user.connector()), 1280., cx);
    let settings = open_settings(&shell, cx);
    let section = settings.read_with(cx, |page, _| page.travelled_folder().clone());
    until(&shell, cx, "the folder is read", |cx| {
        section.read_with(cx, |section, _| section.shown().is_some())
    });
    let inside = atlas.join("others").to_str().unwrap().to_owned();
    // One saved, then one refused: inside a project.
    for (typed, refused) in [("~/from-others", false), (inside.as_str(), true)] {
        // The window reads an answer only as it is polled.
        section.update_in(cx, |s, window, cx| {
            s.edit(window, cx);
            let field = s.field().unwrap().clone();
            field.update(cx, |field, cx| field.set_value(typed, window, cx));
            s.save(cx);
            assert!(s.is_open(), "the answer waits");
            s.close(cx);
            s.edit(window, cx);
            field.update(cx, |field, cx| field.set_value("~/since", window, cx));
        });
        match refused {
            true => toast_said(
                &shell,
                "The folder of the projects from other machines was not kept",
                cx,
            ),
            false => until(&shell, cx, "the folder is kept", |cx| {
                section.read_with(cx, |s, _| s.shown().is_some_and(|s| s.own.is_some()))
            }),
        }
        let held = section.read_with(cx, |s, cx| {
            (s.is_open(), s.typed(cx), s.problem().map(str::to_owned))
        });
        assert_eq!(held, (true, Some("~/since".to_owned()), None), "{typed}");
    }
}

#[gpui_kit::test]
fn a_late_save_does_not_close_about_you_opened_since(cx: &mut TestAppContext) {
    let user = user();
    let (shell, cx) = window(&user, Arc::new(user.connector()), 1280., cx);
    let settings = open_settings(&shell, cx);
    let about = settings.read_with(cx, |page, _| page.about().clone());
    until(&shell, cx, "About you is read", |cx| {
        about.read_with(cx, |s, _| s.shown().is_some())
    });
    let long = "w".repeat(9_000);
    // One saved, then one refused: too long.
    for (typed, said) in [
        ("I like short answers.", "About you saved"),
        (&long, "About you not saved"),
    ] {
        // The window reads an answer only as it is polled.
        about.update_in(cx, |s, window, cx| {
            s.edit(window, cx);
            let notes = s.notes_field().unwrap().clone();
            notes.update(cx, |field, cx| field.set_value(typed, window, cx));
            s.save(cx);
            assert!(s.is_open(), "the answer waits");
            s.close(cx);
            s.edit(window, cx);
            notes.update(cx, |field, cx| field.set_value("since", window, cx));
        });
        save_answered(&shell, said, cx, |cx| {
            about.read_with(cx, |s, _| {
                s.shown().is_some_and(|shown| !shown.notes.is_empty())
            })
        });
        let held = about.read_with(cx, |s, cx| {
            (s.is_open(), s.typed(cx).map(|(_, _, notes)| notes))
        });
        assert_eq!(held, (true, Some("since".to_owned())), "{said}");
    }
}

#[gpui_kit::test]
fn a_setup_step_opened_again_before_its_answer_shows_what_was_saved(cx: &mut TestAppContext) {
    let user = user();
    project(&user, "atlas");
    for step in [json!({"run": "npm ci"}), json!({"run": "npm test"})] {
        user.call("setup.add", json!({"project": "atlas", "step": step}))
            .unwrap();
    }
    let (shell, cx) = window(&user, Arc::new(user.connector()), 1280., cx);
    sections_of(&shell, "atlas", "setup", cx);
    let section = setup_section(&shell, cx);
    until(&shell, cx, "the steps are listed", |cx| {
        steps_listed(&shell, cx).len() == 2
    });
    settle(cx);
    let line = |cx: &mut VisualTestContext| {
        section.read_with(cx, |s, cx| {
            s.value_field().unwrap().read(cx).value().to_string()
        })
    };
    // The window reads an answer only as it is polled.
    section.update_in(cx, |s, window, cx| {
        s.open(Some(1), window, cx);
        let value = s.value_field().unwrap().clone();
        value.update(cx, |f, cx| f.set_value("npm ci --offline", window, cx));
        s.save(cx);
        s.close(cx);
    });
    settle(cx);
    cx.update(|window, cx| window.click("setup-step-1", cx));
    until(&shell, cx, "the step is opened again", |cx| {
        section.read_with(cx, |s, _| s.is_open())
    });
    assert_eq!(line(cx), "npm ci --offline");
    // One moved meanwhile is opened where it went, not the step that took its number.
    section.update_in(cx, |s, window, cx| {
        s.close(cx);
        s.move_step(1, 2, cx);
        s.open(Some(1), window, cx);
    });
    until(&shell, cx, "the step moved is opened", |cx| {
        section.read_with(cx, |s, _| s.is_open())
    });
    assert_eq!(line(cx), "npm ci --offline");
    settle(cx);
    assert_eq!(
        text_of("setup-modal-title", cx).as_deref(),
        Some("Setup step 2")
    );
}

#[gpui_kit::test]
fn a_refusal_whose_project_settings_are_gone_names_what_was_not_saved(cx: &mut TestAppContext) {
    use flottille_window::workspaces_folder::Place;

    let user = user();
    let atlas = project(&user, "atlas");
    project(&user, "beacon");
    let (shell, cx) = window(&user, Arc::new(user.connector()), 1280., cx);
    type Fail = Box<dyn Fn(&mut ProjectSettingsPage, &mut gpui_kit::Window, &mut gpui_kit::App)>;
    let inside = atlas.join("others").to_str().unwrap().to_owned();
    let refused: Vec<(&str, Fail)> = vec![
        (
            "The branch format of atlas was not saved",
            Box::new(|page, window, cx| {
                page.convention("branch_format").update(cx, |s, cx| {
                    s.edit(window, cx);
                    s.type_text("(", window, cx);
                    s.save(cx);
                });
            }),
        ),
        (
            "The message checks of atlas were not saved",
            Box::new(|page, window, cx| {
                page.message_checks().update(cx, |s, cx| {
                    s.edit(window, cx);
                    let field = s.field().unwrap().clone();
                    field.update(cx, |field, cx| field.set_value("lint-a", window, cx));
                    s.save(cx);
                });
            }),
        ),
        (
            "Commit checks of atlas were not saved",
            Box::new(|page, window, cx| {
                page.commit_checks().update(cx, |s, cx| {
                    s.edit(".", window, cx);
                    let field = s.field(".", "pre-commit").unwrap();
                    field.update(cx, |field, cx| field.set_value("a | b", window, cx));
                    s.save(".", cx);
                });
            }),
        ),
        (
            "The workspaces folder of atlas was not kept",
            Box::new(move |page, window, cx| {
                page.workspaces_folder().update(cx, |s, cx| {
                    s.choose(Place::Own, window, cx);
                    let field = s.field().unwrap().clone();
                    field.update(cx, |field, cx| field.set_value(&inside, window, cx));
                    s.save(cx);
                });
            }),
        ),
    ];
    for (said, fail) in refused {
        let page = open_project_settings(&shell, "atlas", cx);
        choose_tab("instructions", cx);
        until(&shell, cx, "what is edited is read", |cx| {
            page.read_with(cx, |page, cx| {
                page.commit_checks().read(cx).repositories().is_some()
                    && page.workspaces_folder().read(cx).shown().is_some()
            })
        });
        // The window reads an answer only as it is polled: another project's settings open before.
        page.update_in(cx, |page, window, cx| fail(page, window, cx));
        shell.update_in(cx, |s, window, cx| {
            s.open(Selection::ProjectSettings("beacon".into()), window, cx)
        });
        toast_said(&shell, said, cx);
        shell.update_in(cx, |s, window, cx| s.close_modal(window, cx));
        settle(cx);
    }
}

#[gpui_kit::test]
fn edit_on_a_thing_just_saved_says_it_waits_and_is_forgotten_when_the_page_changes(
    cx: &mut TestAppContext,
) {
    let user = user();
    project(&user, "atlas");
    user.call(
        "task.add",
        json!({"project": "atlas", "name": "test", "line": "cargo test"}),
    )
    .unwrap();
    let (connect, held) = holding_answers(&user, &["task.edit"]);
    let (shell, cx) = window(&user, connect, 1280., cx);
    sections_of(&shell, "atlas", "tasks", cx);
    let section = tasks_section(&shell, cx);
    until(&shell, cx, "the task is listed", |cx| {
        !tasks_listed(&shell, cx).is_empty()
    });
    settle(cx);
    let tab = settings_of(&shell, cx)
        .unwrap()
        .read_with(cx, |page, _| page.tab());
    assert_ne!(tab, 0);
    let open = |cx: &mut VisualTestContext| {
        cx.update(|window, cx| window.click("task-test", cx));
        until(&shell, cx, "the task opens", |cx| {
            section.read_with(cx, |s, _| s.is_open())
        });
        settle(cx);
    };
    const TAG: &str = "task-test-tag-0";
    let shown = |cx: &mut VisualTestContext| {
        section.read_with(cx, |s, cx| {
            (
                s.is_open(),
                s.line_field().unwrap().read(cx).value().to_string(),
            )
        })
    };
    // Left for another tab and come back, then Escape: neither opens it.
    for (line, leave) in [("cargo test --all", true), ("cargo test --lib", false)] {
        held.lock().unwrap().insert("task.edit");
        open(cx);
        let field = section.read_with(cx, |s, _| s.line_field().unwrap().clone());
        field.update_in(cx, |f, window, cx| f.set_value(line, window, cx));
        section.update(cx, |s, cx| {
            s.save(cx);
            s.close(cx);
        });
        settle(cx);
        assert!(!drawn(TAG, cx), "nothing waits yet");
        cx.update(|window, cx| window.click("task-test", cx));
        // It unfolds rather than appear at once.
        cx.update(|window, cx| window.simulate_next_frame(cx));
        run_for(Duration::from_millis(32), cx);
        let unfolding = cx
            .update(|window, _| f32::from(window.find("task-test-tag-0-slot").bounds().size.width));
        settle(cx);
        assert_eq!(text_of(TAG, cx).as_deref(), Some("Opening…"));
        let whole = cx.update(|window, _| f32::from(window.find(TAG).bounds().size.width));
        assert!(unfolding < whole, "{unfolding} then {whole}");
        assert!(!shown(cx).0, "it waits");
        if leave {
            for tab in [0, tab] {
                settings_of(&shell, cx)
                    .unwrap()
                    .update(cx, |page, cx| page.choose(tab, cx));
                settle(cx);
            }
        } else {
            cx.simulate_keystrokes("escape");
            settle(cx);
            assert!(
                drawn("project-settings-tabs-instructions", cx),
                "Escape forgets it, and nothing more"
            );
        }
        assert!(!drawn(TAG, cx), "it no longer waits");
        held.lock().unwrap().clear();
        until(&shell, cx, "the task saved is listed", |cx| {
            tasks_listed(&shell, cx)[0].line == line
        });
        // The list says so by the event alone: the save is over once its answer came too, which the
        // next one would hold back again.
        std::thread::sleep(Duration::from_millis(100));
        settle(cx);
        assert!(!shown(cx).0, "it does not open over what is shown now");
    }
    // Asked again, it opens on what was saved.
    open(cx);
    assert_eq!(shown(cx), (true, "cargo test --lib".to_owned()));
}

#[gpui_kit::test]
fn a_command_being_read_to_be_edited_says_it_waits(cx: &mut TestAppContext) {
    let user = user();
    project(&user, "atlas");
    user.call(
        "command.add",
        json!({"project": "atlas", "template": "close"}),
    )
    .unwrap();
    let (connect, held) = holding_answers(&user, &["command.show"]);
    let (shell, cx) = window(&user, connect, 1280., cx);
    sections_of(&shell, "atlas", "commands", cx);
    let section = commands_section(&shell, cx);
    until(&shell, cx, "the command is listed", |cx| {
        drawn("command-close", cx)
    });
    settle(cx);
    cx.update(|window, cx| window.click("command-close", cx));
    settle(cx);
    assert_eq!(
        text_of("command-close-tag-0", cx).as_deref(),
        Some("Opening…")
    );
    // Forgotten, its reading opens nothing.
    cx.simulate_keystrokes("escape");
    settle(cx);
    assert!(!drawn("command-close-tag-0", cx));
    held.lock().unwrap().clear();
    let since = Instant::now();
    until(&shell, cx, "the reading came", |_| {
        since.elapsed() > Duration::from_millis(500)
    });
    assert!(!section.read_with(cx, |s, _| s.is_open()));
    // Asked again, it opens, and says no more that it waits.
    cx.update(|window, cx| window.click("command-close", cx));
    until(&shell, cx, "the command opens", |cx| {
        section.read_with(cx, |s, _| s.is_open())
    });
    settle(cx);
    assert!(!drawn("command-close-tag-0", cx));
}

/// The pages of this machine, in no window.
fn no_shell() -> ShellOf {
    gpui_kit::WeakEntity::new_invalid().into()
}

/// The answer of `asked` comes.
fn answered(asked: &For) {
    Opened::<()>::default().answered(asked, true);
}

#[gpui_kit::test]
fn edit_on_a_thing_saved_waits_for_a_read_asked_after_the_answer(cx: &mut TestAppContext) {
    cx.update(|cx| {
        let mut unread = Unread::of(&no_shell(), "vault");
        assert!(!unread.waits("tracker", cx));
        let asked = For::no_form(());
        unread.saving("tracker", "tickets", &asked, cx);
        assert!(unread.waits("tracker", cx) && !unread.waits("wiki", cx));
        assert!(unread.waits("tracker", cx));
        assert_eq!(unread.read(next_read(), cx), None, "not answered yet");
        let before = next_read();
        answered(&asked);
        assert_eq!(unread.read(before, cx), None, "asked before the answer");
        assert!(unread.waits("tracker", cx));
        assert_eq!(
            unread.read(next_read(), cx),
            Some(["tickets".to_owned(), "tracker".to_owned()])
        );
        assert!(!unread.waits("tracker", cx));
        assert!(unread.is_old(before), "a read overtaken is not taken");
        assert_eq!(unread.read(next_read(), cx), None);
    });
}

#[gpui_kit::test]
fn edit_waiting_does_not_open_over_another_form(cx: &mut TestAppContext) {
    cx.update(|cx| {
        let mut unread = Unread::of(&no_shell(), "vault");
        let asked = For::no_form(());
        unread.saving("tracker", "tracker", &asked, cx);
        assert!(unread.waits("tracker", cx));
        unread.forget(cx);
        answered(&asked);
        assert_eq!(unread.read(next_read(), cx), None);
    });
}

#[gpui_kit::test]
fn a_page_made_again_knows_what_the_one_before_it_saved(cx: &mut TestAppContext) {
    cx.update(|cx| {
        // The same window: each made for no shell is another one.
        let shell = no_shell();
        let unread_of = |what: &str| Unread::of(&shell, what);
        let asked = For::no_form(());
        unread_of("atlas/tasks").saving("test", "test", &asked, cx);
        let mut again = unread_of("atlas/tasks");
        assert!(again.is_saving(cx) && again.waits("test", cx));
        assert!(!unread_of("beacon/tasks").holds("test", cx));
        // No page took the answer: what carried it is gone.
        drop(asked);
        assert!(!again.is_saving(cx));
        assert!(again.holds("test", cx), "read before the answer");
        assert!(again.read(next_read(), cx).is_some());
        assert!(!again.holds("test", cx));
        // Made since, it reads after the answer whatever it reads.
        assert!(!unread_of("atlas/tasks").holds("test", cx));
    });
}

#[gpui_kit::test]
fn an_edit_that_waits_is_said_until_it_opens_or_is_forgotten(cx: &mut TestAppContext) {
    cx.update(|cx| {
        let shell = no_shell();
        let (mut tasks, mut entries) = (Unread::of(&shell, "tasks"), Unread::of(&shell, "memory"));
        let (task, entry) = (For::no_form(()), For::no_form(()));
        tasks.saving("test", "test", &task, cx);
        entries.saving("wiki", "wiki", &entry, cx);
        assert!(tasks.waits("test", cx));
        assert!(tasks.is_awaited("test", cx) && !tasks.is_awaited("lint", cx));
        // Another Edit takes its place, of whichever page.
        assert!(entries.waits("wiki", cx));
        assert!(!tasks.is_awaited("test", cx));
        answered(&task);
        assert_eq!(tasks.read(next_read(), cx), None);
        assert!(entries.is_awaited("wiki", cx), "left as it was");
        // The user went to another page.
        assert!(forget_edit(cx));
        assert!(!forget_edit(cx));
        assert!(!entries.is_awaited("wiki", cx));
        answered(&entry);
        assert_eq!(entries.read(next_read(), cx), None);
    });
}
