//! The scenarios of #136: one spinner where the work is, nothing left spinning once an agent
//! ended, "Ended" at the bottom of the sidebar, a session ended or resumed and a session started
//! from a row, Stop in Send's place, the user's own messages selectable; and of #375, a session
//! that removed its own workspace going on under main; and of #482, the composer focused when
//! "New session" opens. On GPUI's test platform
//! in front of a real daemon whose agents are the fake ACP agent, with a throwaway user. No window
//! opens on a screen.

use crate::common;

use std::sync::Arc;
use std::time::{Duration, Instant};

use common::User;
use common::mcp::{Mcp, server_of};
use flottille_window::Shell;
use flottille_window::composer::Choice;
use flottille_window::link::Connect;
use flottille_window::page::Page;
use flottille_window::session::{Reply, SessionPage};
use flottille_window::shell::Selection;
use flottille_window::state::AgentState;
use flottille_window::state::icon_id;
use flottille_window::tree::{ended_id, project_id, session_end_id, session_id, session_resume_id};
use gpui_design_system::omarchy::Environment;
use gpui_design_system::toggle_id;
use gpui_kit::base::input::Position;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{Entity, Focusable as _, TestAppContext, VisualTestContext, px, size};
use serde_json::json;

/// A user whose fake agent works while it is told to.
fn user() -> User {
    let user = User::with_fake_agent();
    user.fake_script(json!({"turns": [
        {"when": "HANG", "do": [{"hang": true}]},
        {"when": "work briefly", "do": [{"wait": 1500}, {"say": "done"}]},
        {"when": "work quietly", "do": [{"wait": 1500}]},
        {"when": "CHATTER", "do": [
            {"mcp": {"tool": "fs_list", "arguments": {}}}, {"wait": 700},
            {"mcp": {"tool": "fs_list", "arguments": {}}}, {"wait": 700},
            {"mcp": {"tool": "fs_list", "arguments": {}}}, {"wait": 700},
            {"mcp": {"tool": "fs_list", "arguments": {}}}, {"wait": 700},
            {"mcp": {"tool": "fs_list", "arguments": {}}}, {"wait": 700}
        ]}
    ]}));
    std::fs::write(user.path("os-release"), "NAME=Test\nID=test\n").unwrap();
    user
}

fn project(user: &User, name: &str) {
    let folder = user.path(&format!("work/{name}"));
    user.git_init(&folder);
    std::fs::write(folder.join("README.md"), format!("{name}\n")).unwrap();
    user.git(&folder, &["add", "README.md"]);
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
}

fn eventually(what: &str, check: impl Fn() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(20);
    while !check() {
        assert!(Instant::now() < deadline, "{what} never happened");
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn state_of(user: &User, agent: &str) -> String {
    user.call("agent.show", json!({"agent": agent})).unwrap()["agent"]["state"]
        .as_str()
        .unwrap()
        .to_owned()
}

/// Starts a session and waits until its first turn ended.
fn start(user: &User, project: &str, message: &str) -> String {
    let answer = user
        .call(
            "agent.start",
            json!({"project": project, "message": message}),
        )
        .unwrap();
    let id = answer["agent"]["id"].as_str().unwrap().to_owned();
    eventually("the first turn ends", || state_of(user, &id) == "idle");
    id
}

fn send(user: &User, agent: &str, message: &str) {
    user.call("agent.send", json!({"agent": agent, "message": message}))
        .unwrap();
}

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
        cx.update(|window, cx| window.simulate_next_frame(cx));
        cx.run_until_parked();
        if check(cx) {
            return;
        }
        assert!(Instant::now() < deadline, "{what} never happened");
        std::thread::sleep(Duration::from_millis(25));
    }
}

fn settle(cx: &mut VisualTestContext) {
    for _ in 0..90 {
        cx.executor().advance_clock(Duration::from_millis(16));
        cx.update(|window, cx| window.simulate_next_frame(cx));
        cx.run_until_parked();
    }
    cx.update(|window, cx| window.draw(cx).clear(cx));
}

/// A frame of the clock and a few of drawing: what a window that is looked at does while a
/// block folds away.
fn moving(cx: &mut VisualTestContext) {
    cx.executor().advance_clock(Duration::from_millis(16));
    frames(cx);
}

/// A few frames, as a window draws them after a change.
fn frames(cx: &mut VisualTestContext) {
    for _ in 0..4 {
        cx.update(|window, cx| window.render_frame(cx));
        cx.run_until_parked();
    }
}

fn open_session<'a>(
    user: &User,
    lead: &str,
    cx: &'a mut TestAppContext,
) -> (Entity<Shell>, Entity<Reply>, &'a mut VisualTestContext) {
    let (shell, cx) = window(user, Arc::new(user.connector()), 1280., cx);
    until(&shell, cx, "the session is in the tree", |cx| {
        cx.update(|window, _| window.try_find(session_id(lead)).is_some())
    });
    // Its row unfolds into the tree: it is there to be clicked once it has.
    settle(cx);
    cx.update(|window, cx| window.click(session_id(lead), cx));
    until(
        &shell,
        cx,
        "the session's page shows its conversation",
        |cx| {
            page_of(&shell, cx).read_with(cx, |page, cx| {
                !page.conversation().read(cx).rows().is_empty() && !page.tree().is_empty()
            })
        },
    );
    settle(cx);
    let reply = shell
        .read_with(cx, |s, _| s.reply_of(lead).cloned())
        .expect("the session has a composer");
    (shell, reply, cx)
}

fn page_of(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> Entity<SessionPage> {
    shell
        .read_with(cx, |s, cx| s.main().read(cx).session_page().cloned())
        .expect("a session's page is open")
}

fn has(id: &'static str, cx: &mut VisualTestContext) -> bool {
    cx.update(|window, _| window.try_find(id).is_some())
}

#[gpui_kit::test]
fn a_session_s_row_out_of_sight_is_not_built_and_is_there_once_scrolled_to(
    cx: &mut TestAppContext,
) {
    let user = user();
    project(&user, "app");
    let ids: Vec<String> = (0..9)
        .map(|n| start(&user, "app", &format!("note {n}")))
        .collect();
    let (shell, cx) = window(&user, Arc::new(user.connector()), 1280., cx);
    let row = |cx: &mut VisualTestContext, at: usize| {
        cx.update(|window, _| {
            window
                .try_find(session_id(&ids[at]))
                .map(|row| row.bounds())
        })
    };
    // The newest first, the oldest last.
    until(&shell, cx, "the sessions", |cx| {
        row(cx, 8).is_some() && row(cx, 0).is_some()
    });
    settle(cx);
    let first = row(cx, 8).unwrap();

    // A low window: the last rows are more than half of it under its edge.
    cx.simulate_resize(size(px(1280.), px(240.)));
    settle(cx);
    assert_eq!(row(cx, 8), Some(first), "the first where it was");
    assert_eq!(row(cx, 0), None, "the last is not built");
    // And that costs nothing at rest: no frame is drawn, none asked.
    cx.update(|window, _| window.reset_layout_stats());
    settle(cx);
    let frames = cx.update(|window, _| window.layout_stats().frames);
    assert!(frames <= 1, "{frames} frames at rest");

    // Scrolled to, it is there in the frame that brings it, where it is drawn and clicked.
    cx.simulate_event(gpui_kit::ScrollEvent {
        position: gpui_kit::point(px(100.), px(200.)),
        delta: gpui_kit::ScrollDelta::Pixels(gpui_kit::point(px(0.), px(-2000.))),
        ..Default::default()
    });
    cx.run_until_parked();
    let last = row(cx, 0).expect("the last row is built as it comes");
    assert!(
        last.top() > px(0.) && last.bottom() < px(240.),
        "in sight: {last:?}"
    );
    settle(cx);
    assert_eq!(row(cx, 0), Some(last), "and stays where it came");

    // Back up, slowly: many small turns of the wheel, as a trackpad gives, which GPUI shows from a
    // layer it painted once. Every row of the window is there at each.
    let height = first.size.height;
    let mut top = last.top() - height * 8.;
    for _ in 0..80 {
        cx.simulate_event(gpui_kit::ScrollEvent {
            position: gpui_kit::point(px(100.), px(200.)),
            delta: gpui_kit::ScrollDelta::Pixels(gpui_kit::point(px(0.), px(6.))),
            ..Default::default()
        });
        cx.executor().advance_clock(Duration::from_millis(16));
        cx.run_until_parked();
        top = (top + px(6.)).min(first.top());
        for at in 0..9 {
            let y = top + height * (8 - at) as f32;
            if y > px(80.) && y + height < px(240.) {
                assert!(row(cx, at).is_some(), "row {at}, at {y}");
            }
        }
    }
    settle(cx);
    // Down once more: the row that came is one that is clicked.
    cx.simulate_event(gpui_kit::ScrollEvent {
        position: gpui_kit::point(px(100.), px(200.)),
        delta: gpui_kit::ScrollDelta::Pixels(gpui_kit::point(px(0.), px(-2000.))),
        ..Default::default()
    });
    settle(cx);
    cx.update(|window, cx| window.click(session_id(&ids[0]), cx));
    until(&shell, cx, "its page", |cx| {
        shell.read_with(cx, |s, cx| s.main().read(cx).session_page().is_some())
    });
}

#[gpui_kit::test]
fn no_workspace_turns_for_ever_wherever_the_project_s_page_is_scrolled(cx: &mut TestAppContext) {
    let user = user();
    project(&user, "app");
    for n in 0..8 {
        let name = format!("work-{n}");
        let made = json!({"project": "app", "name": name, "offline": true});
        user.call("workspace.create", made).unwrap();
        // Some hold sessions, whose rows rise as their block is built; the others say none.
        if n % 3 == 0 {
            user.call(
                "agent.start",
                json!({"project": "app", "message": "note", "workspace": name}),
            )
            .unwrap();
        }
    }
    let (shell, cx) = window(&user, Arc::new(user.connector()), 1280., cx);
    until(&shell, cx, "the project", |cx| {
        cx.update(|window, _| window.try_find(project_id("app")).is_some())
    });
    settle(cx);
    cx.update(|window, cx| window.click(project_id("app"), cx));
    until(&shell, cx, "its places", |cx| {
        cx.update(|window, _| window.try_find("place-main").is_some())
    });
    settle(cx);
    cx.simulate_resize(size(px(1280.), px(240.)));
    settle(cx);
    // A pull request still being read pulses, and a session at work turns: as they should.
    let waits = |cx: &mut VisualTestContext| {
        let skeleton =
            |n| gpui_kit::ElementId::Name(format!("place-pull-skeleton-work-{n}").into());
        cx.update(|window, _| {
            !window.find_all(icon_id(AgentState::Running)).is_empty()
                || (0..8).any(|n| !window.find_all(skeleton(n)).is_empty())
        })
    };
    // To its end, back a little, to the middle, to the top, and to the end again.
    for by in [-5000., 30., 300., 5000., -200., -5000.] {
        cx.simulate_event(gpui_kit::ScrollEvent {
            position: gpui_kit::point(px(700.), px(150.)),
            delta: gpui_kit::ScrollDelta::Pixels(gpui_kit::point(px(0.), px(by))),
            ..Default::default()
        });
        until(&shell, cx, "nothing is waited for", |cx| {
            // What was waited for fades in on the window's clock, which `until` leaves still.
            cx.executor().advance_clock(Duration::from_millis(16));
            !waits(cx)
        });
        settle(cx);
        cx.update(|window, _| window.reset_layout_stats());
        for _ in 0..300 {
            cx.executor().advance_clock(Duration::from_millis(16));
            cx.update(|window, cx| window.simulate_next_frame(cx));
            cx.run_until_parked();
        }
        let frames = cx.update(|window, _| window.layout_stats().frames);
        // A block that turned at each frame would have it draw all of them; what is left is a
        // motion of the page's own that ends.
        assert!(frames <= 30, "scrolled by {by}: {frames} frames in 300");
    }
}

#[gpui_kit::test]
fn a_workspace_that_comes_back_into_sight_is_there_at_its_full_height(cx: &mut TestAppContext) {
    let user = user();
    project(&user, "app");
    for n in 0..8 {
        user.call(
            "workspace.create",
            json!({"project": "app", "name": format!("work-{n}"), "offline": true}),
        )
        .unwrap();
    }
    // In the project's folder, the first block of its page.
    for n in 0..3 {
        start(&user, "app", &format!("note {n}"));
    }
    let (shell, cx) = window(&user, Arc::new(user.connector()), 1280., cx);
    until(&shell, cx, "the project", |cx| {
        cx.update(|window, _| window.try_find(project_id("app")).is_some())
    });
    settle(cx);
    cx.update(|window, cx| window.click(project_id("app"), cx));
    let block = |cx: &mut VisualTestContext, name: &str| {
        cx.update(|window, _| {
            window
                .try_find(gpui_kit::ElementId::Name(format!("place-{name}").into()))
                .map(|b| b.bounds())
        })
    };
    // The newest workspace first: the last ones may be under the edge already.
    until(&shell, cx, "its places", |cx| {
        block(cx, "main").is_some() && block(cx, "work-7").is_some()
    });
    settle(cx);
    let tall = block(cx, "main").expect("the first place").size.height;
    assert!(tall > px(100.), "its three sessions: {tall:?}");
    cx.simulate_resize(size(px(1280.), px(240.)));
    settle(cx);
    let turn = |cx: &mut VisualTestContext, by: f32| {
        cx.simulate_event(gpui_kit::ScrollEvent {
            position: gpui_kit::point(px(700.), px(150.)),
            delta: gpui_kit::ScrollDelta::Pixels(gpui_kit::point(px(0.), px(by))),
            ..Default::default()
        });
        cx.executor().advance_clock(Duration::from_millis(16));
        cx.run_until_parked();
    };
    turn(cx, -5000.);
    settle(cx);
    assert_eq!(block(cx, "main"), None, "out of sight, not built");

    // Back up: as tall as it was from the frame that brings it, its sessions with it.
    let mut turns = 0;
    let back = loop {
        turn(cx, 20.);
        turns += 1;
        assert!(turns < 200, "it never came back");
        if let Some(back) = block(cx, "main") {
            break back;
        }
    };
    assert_eq!(back.size.height, tall, "at once");
    settle(cx);
    assert_eq!(
        block(cx, "main").map(|b| b.size.height),
        Some(tall),
        "and it stays so"
    );
}

#[gpui_kit::test]
fn stop_takes_send_s_place_while_the_agent_works_and_the_swap_moves(cx: &mut TestAppContext) {
    let user = user();
    project(&user, "app");
    let lead = start(&user, "app", "hello");
    let (shell, reply, cx) = open_session(&user, &lead, cx);
    assert!(
        has("reply-send", cx) && !has("reply-stop", cx),
        "idle: Send alone"
    );

    send(&user, &lead, "HANG");
    until(&shell, cx, "the turn runs", |cx| {
        reply.read_with(cx, |r, _| r.is_running())
    });
    // The swap is a cross-fade: for a few frames both are drawn.
    let mut crossed = false;
    for _ in 0..12 {
        moving(cx);
        crossed |= has("reply-send", cx) && has("reply-stop", cx);
    }
    assert!(crossed, "Send fades out while Stop fades in");
    settle(cx);
    assert!(has("reply-stop", cx), "the turn runs: Stop");
    assert!(
        !has("reply-send", cx),
        "Stop replaces Send, it is not beside it"
    );

    // Something to send brings Send back, and takes Stop away.
    cx.update(|window, cx| window.click("reply-field", cx));
    cx.simulate_input("one more thing");
    settle(cx);
    assert!(
        has("reply-send", cx) && !has("reply-stop", cx),
        "text typed: Send"
    );

    // Stop interrupts the turn, and Send comes back for good.
    for _ in 0..14 {
        cx.simulate_keystrokes("backspace");
    }
    settle(cx);
    assert!(has("reply-stop", cx) && !has("reply-send", cx));
    cx.update(|window, cx| window.click("reply-stop", cx));
    until(&shell, cx, "the turn ends", |cx| {
        !reply.read_with(cx, |r, _| r.is_running())
    });
    settle(cx);
    assert!(
        has("reply-send", cx) && !has("reply-stop", cx),
        "the turn ended: Send"
    );
    assert_eq!(state_of(&user, &lead), "idle", "the agent stays");
}

/// The text selecting everything in the row `at` of the conversation gives.
fn selecting_all_in(page: &Entity<SessionPage>, at: usize, cx: &mut VisualTestContext) -> String {
    let row = page.read_with(cx, |p, cx| p.conversation().read(cx).rows()[at].clone());
    row.update(cx, |row, cx| row.select_all(cx));
    frames(cx);
    row.read_with(cx, |row, cx| row.selected_text(cx).trim().to_owned())
}

#[gpui_kit::test]
fn the_user_s_own_message_is_selectable_like_the_agent_s(cx: &mut TestAppContext) {
    let user = user();
    project(&user, "app");
    let lead = start(&user, "app", "keep *this* as_typed [here]");
    let (shell, _reply, cx) = open_session(&user, &lead, cx);
    settle(cx);
    let page = page_of(&shell, cx);
    let (mine, theirs) = page.read_with(cx, |p, cx| {
        let rows = p.conversation().read(cx).rows().to_vec();
        let drawn = |row: &Entity<flottille_window::session::Row>| {
            row.read(cx).rendered(cx).map(|text| text.trim().to_owned())
        };
        (
            rows.iter()
                .position(|row| drawn(row).as_deref() == Some("keep *this* as_typed [here]")),
            rows.iter()
                .position(|row| drawn(row).as_deref() == Some("ok")),
        )
    });
    let (mine, theirs) = (
        mine.expect("the user's message, as typed"),
        theirs.expect("the reply"),
    );

    assert_eq!(
        selecting_all_in(&page, theirs, cx),
        "ok",
        "the agent's reply"
    );
    assert_eq!(
        selecting_all_in(&page, mine, cx),
        "keep *this* as_typed [here]",
        "the user's own message, marks and all"
    );
}

/// A workspace of `project`, ready.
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

/// The width of the left tree: what is drawn to its right belongs to the page.
const TREE: f32 = 300.;

/// The folds of the left tree: what lies in one that is shut is clipped away, though drawn.
const FOLDS: [&str; 2] = ["fold-project-app", "fold-ended"];

/// Whether the left tree shows what is drawn at `bounds`: left of the page, and in no fold that
/// is shut.
fn shown_in_tree(
    bounds: gpui_kit::Bounds<gpui_kit::Pixels>,
    window: &mut gpui_kit::Window,
) -> bool {
    bounds.origin.x < px(TREE)
        && !FOLDS.iter().any(|fold| {
            window.try_find(*fold).is_some_and(|fold| {
                fold.bounds().size.height == px(0.) && bounds.origin.y >= fold.bounds().origin.y
            })
        })
}

/// The spinners the left tree shows; the project page draws its own beside it.
fn running_icons(cx: &mut VisualTestContext) -> usize {
    cx.update(|window, _| {
        let icons = window.find_all(icon_id(AgentState::Running));
        icons
            .iter()
            .filter(|icon| shown_in_tree(icon.bounds(), window))
            .count()
    })
}

/// Whether the left tree shows `id`.
fn in_tree(id: impl Into<gpui_kit::ElementId>, cx: &mut VisualTestContext) -> bool {
    cx.update(|window, _| {
        window
            .try_find(id)
            .is_some_and(|row| shown_in_tree(row.bounds(), window))
    })
}

fn mark_of(shell: &Entity<Shell>, id: &str, cx: &mut VisualTestContext) -> Option<AgentState> {
    shell.read_with(cx, |shell, cx| {
        shell.session(id).and_then(|row| row.read(cx).mark())
    })
}

/// A window on the tree of the user's daemon, its rows drawn.
fn tree_of<'a>(
    user: &User,
    shown: &[&str],
    cx: &'a mut TestAppContext,
) -> (Entity<Shell>, &'a mut VisualTestContext) {
    let (shell, cx) = window(user, Arc::new(user.connector()), 1280., cx);
    until(&shell, cx, "the sessions are in the tree", |cx| {
        cx.update(|window, _| {
            shown
                .iter()
                .all(|id| window.try_find(session_id(id)).is_some())
        })
    });
    settle(cx);
    (shell, cx)
}

#[gpui_kit::test]
fn a_running_agent_shows_one_spinner_on_its_own_row_and_a_folded_parent_shows_one_for_what_runs_inside(
    cx: &mut TestAppContext,
) {
    let user = user();
    project(&user, "app");
    let id = start(&user, "app", "hello");
    send(&user, &id, "HANG");
    let (shell, cx) = tree_of(&user, &[&id], cx);
    until(&shell, cx, "the session runs", |cx| {
        mark_of(&shell, &id, cx) == Some(AgentState::Running)
    });
    settle(cx);
    let project = shell.read_with(cx, |s, _| s.project("app").unwrap().clone());
    assert_eq!(running_icons(cx), 1, "its row, and not its project");
    assert_eq!(project.read_with(cx, |p, _| p.mark()), None);

    // The project folded: it shows one for what runs inside, and the row is out of sight.
    cx.update(|window, cx| window.click(toggle_id(project_id("app")), cx));
    settle(cx);
    assert_eq!(
        project.read_with(cx, |p, _| p.mark()),
        Some(AgentState::Running)
    );
    assert_eq!(running_icons(cx), 1, "the project alone");

    // Unfolded again, the mark goes back to the row: it goes with a fade, not at once.
    cx.update(|window, cx| window.click(toggle_id(project_id("app")), cx));
    moving(cx);
    assert!(
        running_icons(cx) >= 1,
        "the marks are still drawn while they fold away"
    );
    settle(cx);
    assert_eq!(running_icons(cx), 1, "its row, again alone");
    assert_eq!(project.read_with(cx, |p, _| p.mark()), None);
}

#[gpui_kit::test]
fn a_session_stops_spinning_as_soon_as_its_agent_ended(cx: &mut TestAppContext) {
    let user = user();
    project(&user, "app");
    let id = start(&user, "app", "hello");
    send(&user, &id, "HANG");
    let (shell, cx) = tree_of(&user, &[&id], cx);
    until(&shell, cx, "the session runs", |cx| {
        mark_of(&shell, &id, cx) == Some(AgentState::Running)
    });
    user.call("agent.stop", json!({"agent": id})).unwrap();
    until(&shell, cx, "the row stops spinning", |cx| {
        mark_of(&shell, &id, cx).is_none()
    });
    settle(cx);
    assert_eq!(running_icons(cx), 0, "nothing spins anywhere in the window");
}

/// The sessions the "Ended" group lists, and whether it is open.
fn ended_group(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> (Vec<String>, bool) {
    shell.read_with(cx, |s, cx| {
        let Some(node) = s.ended() else {
            return (Vec::new(), false);
        };
        let node = node.read(cx);
        let ids = node
            .sessions(cx)
            .iter()
            .map(|row| row.read(cx).id().to_owned())
            .collect();
        (ids, node.is_open())
    })
}

#[gpui_kit::test]
fn ended_is_one_folded_group_at_the_bottom_of_the_sidebar_below_every_project(
    cx: &mut TestAppContext,
) {
    let user = user();
    project(&user, "app");
    project(&user, "notes");
    let old_app = start(&user, "app", "old in app");
    let old_notes = start(&user, "notes", "old in notes");
    let live_app = start(&user, "app", "alive in app");
    let live_notes = start(&user, "notes", "alive in notes");
    for id in [&old_app, &old_notes] {
        user.call("agent.stop", json!({"agent": id})).unwrap();
    }
    let (shell, cx) = tree_of(&user, &[&live_app, &live_notes], cx);
    until(
        &shell,
        cx,
        "both ended sessions are in the Ended group",
        |cx| ended_group(&shell, cx).0.len() == 2,
    );
    settle(cx);

    let (ids, open) = ended_group(&shell, cx);
    assert!(!open, "folded by default");
    assert!(
        ids.contains(&old_app) && ids.contains(&old_notes),
        "the sessions of every project"
    );
    cx.update(|window, _| {
        let y = |id| window.find(id).bounds().origin.y;
        assert!(
            y(ended_id()) > y(session_id(&live_notes)),
            "below the last project's sessions, not under a project's"
        );
        assert!(y(ended_id()) > y(project_id("notes")));
    });
    assert!(
        !in_tree(session_id(&old_app), cx),
        "its sessions are folded away"
    );

    // It opens on a click, and the sessions of every project are there.
    cx.update(|window, cx| window.click(ended_id(), cx));
    settle(cx);
    assert!(in_tree(session_id(&old_app), cx));
    assert!(in_tree(session_id(&old_notes), cx));
}

#[gpui_kit::test]
fn a_session_row_ends_its_session_from_its_menu_without_opening_it(cx: &mut TestAppContext) {
    let user = user();
    project(&user, "app");
    let id = start(&user, "app", "hello");
    let (shell, cx) = tree_of(&user, &[&id], cx);

    // A right click on the row opens its menu (#1536).
    cx.update(|window, cx| window.right_click(session_id(&id), cx));
    settle(cx);
    assert!(
        !has_id(session_resume_id(&id), cx),
        "a running session has no Resume"
    );
    cx.update(|window, cx| window.click(session_end_id(&id), cx));
    settle(cx);
    let selected = shell.read_with(cx, |s, _| s.selected().cloned());
    assert!(
        !matches!(selected, Some(Selection::Session(_))),
        "no session opened"
    );
    cx.update(|window, _| assert!(window.find("sidebar-end-modal").visible()));

    // Cancel ends nothing.
    cx.update(|window, cx| window.click("sidebar-end-modal-cancel", cx));
    settle(cx);
    assert_eq!(state_of(&user, &id), "idle");

    // Confirmed, it ends and moves to Ended.
    cx.update(|window, cx| window.hover(session_id(&id), cx));
    settle(cx);
    cx.update(|window, cx| window.right_click(session_id(&id), cx));
    settle(cx);
    cx.update(|window, cx| window.click(session_end_id(&id), cx));
    settle(cx);
    cx.update(|window, cx| window.click("sidebar-end-confirm", cx));
    until(&shell, cx, "the session is in Ended", |cx| {
        ended_group(&shell, cx).0 == [id.clone()]
    });
    assert_eq!(state_of(&user, &id), "ended");
    assert!(
        !matches!(
            shell.read_with(cx, |s, _| s.selected().cloned()),
            Some(Selection::Session(_))
        ),
        "no session opened"
    );
}

#[gpui_kit::test]
fn an_ended_session_row_resumes_from_its_menu_when_its_agent_can(cx: &mut TestAppContext) {
    let user = user();
    project(&user, "app");
    let id = start(&user, "app", "hello");
    user.call("agent.stop", json!({"agent": id})).unwrap();
    let (shell, cx) = window(&user, Arc::new(user.connector()), 1280., cx);
    until(&shell, cx, "the Ended group", |cx| {
        cx.update(|window, _| window.try_find(ended_id()).is_some())
    });
    settle(cx);
    cx.update(|window, cx| window.click(ended_id(), cx));
    settle(cx);
    until(&shell, cx, "the process is gone", |_| {
        user.call("agent.list", json!({})).unwrap()["agents"]
            .as_array()
            .unwrap()
            .iter()
            .any(|a| a["id"] == id.as_str() && a["stopping"] == false)
    });
    cx.update(|window, cx| window.hover(session_id(&id), cx));
    settle(cx);
    cx.update(|window, cx| window.right_click(session_id(&id), cx));
    settle(cx);
    assert!(
        !has_id(session_end_id(&id), cx),
        "an ended session has no End"
    );
    cx.update(|window, cx| window.click(session_resume_id(&id), cx));
    until(&shell, cx, "the session is back in its place", |cx| {
        listed_in_main(&shell, cx) == [id.clone()]
    });
    assert!(
        !matches!(
            shell.read_with(cx, |s, _| s.selected().cloned()),
            Some(Selection::Session(_))
        ),
        "no session opened"
    );
}

fn has_id(id: gpui_kit::ElementId, cx: &mut VisualTestContext) -> bool {
    cx.update(|window, _| window.try_find(id).is_some())
}

fn listed_in_main(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> Vec<String> {
    listed_in_place(shell, None, cx)
}

/// The sessions the sidebar lists for `app` that work in `place`, in the order drawn.
fn listed_in_place(
    shell: &Entity<Shell>,
    place: Option<&str>,
    cx: &mut VisualTestContext,
) -> Vec<String> {
    shell.read_with(cx, |s, cx| {
        s.project("app")
            .map(|node| {
                node.read(cx)
                    .sessions(cx)
                    .iter()
                    .filter(|row| row.read(cx).place().as_deref() == place)
                    .map(|row| row.read(cx).id().to_owned())
                    .collect()
            })
            .unwrap_or_default()
    })
}

#[gpui_kit::test]
fn a_new_session_in_a_place_of_the_project_page_starts_there_with_the_field_focused(
    cx: &mut TestAppContext,
) {
    let user = user();
    project(&user, "app");
    workspace(&user, "app", "login");
    let id = start(&user, "app", "hello");
    let (shell, cx) = tree_of(&user, &[&id], cx);
    // The sidebar has no place to start from: the project page, which is open, has them.
    assert!(
        !has_id(named("place-new-app-login"), cx),
        "no + in the sidebar"
    );

    // In a workspace.
    cx.update(|window, cx| window.click("place-new-session-login", cx));
    settle(cx);
    assert_eq!(
        shell.read_with(cx, |s, _| s.selected().cloned()),
        Some(Selection::Project("app".into()))
    );
    let composer = shell
        .read_with(cx, |s, _| s.composer_of("app").cloned())
        .unwrap();
    assert_eq!(
        composer.read_with(cx, |c, _| c.choice().clone()),
        Choice::Workspace("login".into())
    );
    cx.simulate_input("fix the login");
    assert_eq!(
        composer.read_with(cx, |c, cx| c.field().read(cx).value().to_string()),
        "fix the login",
        "the field has the focus"
    );

    // In `main`.
    cx.update(|window, cx| window.click("place-new-session-main", cx));
    settle(cx);
    assert_eq!(
        composer.read_with(cx, |c, _| c.choice().clone()),
        Choice::Main
    );
}

/// Whether the composer of `project` has the window's focus.
fn composer_focused(shell: &Entity<Shell>, project: &str, cx: &mut VisualTestContext) -> bool {
    let composer = shell
        .read_with(cx, |s, _| s.composer_of(project).cloned())
        .expect("the project's composer exists");
    let field = composer.read_with(cx, |c, _| c.field().clone());
    cx.update(|window, cx| field.read(cx).focus_handle(cx).is_focused(window))
}

/// The composer's text and where its caret stands, in bytes.
fn draft_of(shell: &Entity<Shell>, project: &str, cx: &mut VisualTestContext) -> (String, usize) {
    let composer = shell
        .read_with(cx, |s, _| s.composer_of(project).cloned())
        .expect("the project's composer exists");
    composer.read_with(cx, |c, cx| {
        let field = c.field().read(cx);
        (field.value().to_string(), field.cursor())
    })
}

/// Opens the session's page from the tree, so that "New session" has to come back to a project.
fn open_row(id: &str, cx: &mut VisualTestContext) {
    cx.update(|window, cx| window.click(session_id(id), cx));
    settle(cx);
}

#[gpui_kit::test]
fn new_session_focuses_the_composer(cx: &mut TestAppContext) {
    let user = user();
    project(&user, "app");
    let id = start(&user, "app", "hello");
    let (shell, cx) = tree_of(&user, &[&id], cx);
    open_row(&id, cx);

    cx.update(|window, cx| window.click("new-session", cx));
    assert_eq!(
        shell.read_with(cx, |s, _| s.selected().cloned()),
        Some(Selection::Project("app".into()))
    );
    assert!(composer_focused(&shell, "app", cx), "right away");

    // Nothing takes it away: the sections of the page show up, one after the other.
    settle(cx);
    assert!(
        composer_focused(&shell, "app", cx),
        "once the page is drawn"
    );
}

#[gpui_kit::test]
fn a_project_s_new_session_focuses_the_composer(cx: &mut TestAppContext) {
    let user = user();
    project(&user, "app");
    workspace(&user, "app", "login");
    let id = start(&user, "app", "hello");
    let (shell, cx) = tree_of(&user, &[&id], cx);
    cx.update(|window, cx| window.click(project_id("app"), cx));
    settle(cx);
    // The user clicked somewhere else on the page.
    let focus = shell.read_with(cx, |s, _| s.focus_handle());
    cx.update(|window, cx| window.focus(&focus, cx));
    assert!(!composer_focused(&shell, "app", cx));

    cx.update(|window, cx| window.click("place-new-session-login", cx));
    assert!(composer_focused(&shell, "app", cx), "in a workspace");
    let focus = shell.read_with(cx, |s, _| s.focus_handle());
    cx.update(|window, cx| window.focus(&focus, cx));
    cx.update(|window, cx| window.click("place-new-session-main", cx));
    assert!(composer_focused(&shell, "app", cx), "in main");
    settle(cx);
    assert!(
        composer_focused(&shell, "app", cx),
        "once the page is drawn"
    );
}

#[gpui_kit::test]
fn typing_right_after_new_session_writes_in_the_composer(cx: &mut TestAppContext) {
    let user = user();
    project(&user, "app");
    let id = start(&user, "app", "hello");
    let (shell, cx) = tree_of(&user, &[&id], cx);
    open_row(&id, cx);

    cx.update(|window, cx| window.click("new-session", cx));
    cx.simulate_input("fix the login");
    assert_eq!(draft_of(&shell, "app", cx).0, "fix the login");

    // Also from a page that is not a project's, and with the page still drawing.
    cx.update(|window, cx| window.click("new-session", cx));
    settle(cx);
    cx.update(|window, cx| window.click(session_id(&id), cx));
    cx.update(|window, cx| window.click("new-session", cx));
    cx.simulate_input(" now");
    assert_eq!(draft_of(&shell, "app", cx).0, "fix the login now");
}

#[gpui_kit::test]
fn coming_back_to_a_kept_draft_puts_the_caret_at_its_end(cx: &mut TestAppContext) {
    let user = user();
    project(&user, "app");
    let id = start(&user, "app", "hello");
    let (shell, cx) = tree_of(&user, &[&id], cx);
    open_row(&id, cx);
    cx.update(|window, cx| window.click("new-session", cx));
    cx.simulate_input("fix the login");
    // The caret was left at the start of the draft.
    let composer = shell
        .read_with(cx, |s, _| s.composer_of("app").cloned())
        .unwrap();
    let field = composer.read_with(cx, |c, _| c.field().clone());
    cx.update(|window, cx| {
        field.update(cx, |field, cx| {
            field.set_cursor_position(Position::new(0, 0), window, cx)
        })
    });
    assert_eq!(draft_of(&shell, "app", cx).1, 0);

    open_row(&id, cx);
    cx.update(|window, cx| window.click("new-session", cx));
    let (text, caret) = draft_of(&shell, "app", cx);
    assert_eq!(text, "fix the login");
    assert_eq!(caret, text.len(), "at the end of the draft");
    settle(cx);
    assert_eq!(draft_of(&shell, "app", cx).1, text.len(), "and it stays");
}

#[gpui_kit::test]
fn the_rail_moves_the_session_under_main(cx: &mut TestAppContext) {
    let user = user();
    project(&user, "app");
    workspace(&user, "app", "login");
    let opened = user.received_requests("session/new").len();
    let started = user
        .call(
            "agent.start",
            json!({"project": "app", "workspace": "login", "message": "hello"}),
        )
        .unwrap();
    let id = started["agent"]["id"].as_str().unwrap().to_owned();
    eventually("the first turn ends", || state_of(&user, &id) == "idle");
    let (url, authorization) = server_of(&user, opened);
    let agent = Mcp::initialize(&url, &authorization);
    let (shell, cx) = tree_of(&user, &[&id], cx);
    assert_eq!(
        listed_in_place(&shell, Some("login"), cx),
        std::slice::from_ref(&id)
    );
    assert!(listed_in_main(&shell, cx).is_empty());
    assert_eq!(
        label_of(named(&format!("session-place-{id}")), cx).as_deref(),
        Some("login")
    );

    let held = agent.call("workspace", json!({"action": "remove"}));
    let number: u64 = held
        .text
        .strip_prefix("Waiting for the user's approval, request #")
        .and_then(|rest| rest.split('.').next())
        .and_then(|number| number.parse().ok())
        .unwrap_or_else(|| panic!("not held: {}", held.text));
    user.call("approval.approve", json!({"number": number}))
        .unwrap();
    until(&shell, cx, "the session is under main", |cx| {
        listed_in_main(&shell, cx) == [id.clone()]
    });

    // Its row stays where it is, and its second line says `main` now.
    assert!(listed_in_place(&shell, Some("login"), cx).is_empty());
    settle(cx);
    assert!(in_tree(session_id(&id), cx));
    assert_eq!(
        label_of(named(&format!("session-place-{id}")), cx).as_deref(),
        Some("main")
    );
    assert_eq!(
        cx.update(|window, cx| window.simulate_next_frame(cx)),
        0,
        "nothing moves at rest"
    );
}

/// A session started in the workspace `workspace` of `project`, its first turn ended.
fn start_in(user: &User, project: &str, workspace: &str, message: &str) -> String {
    let answer = user
        .call(
            "agent.start",
            json!({"project": project, "workspace": workspace, "message": message}),
        )
        .unwrap();
    let id = answer["agent"]["id"].as_str().unwrap().to_owned();
    eventually("the first turn ends", || state_of(user, &id) == "idle");
    id
}

/// The sessions `project` lists in the sidebar, in the order drawn.
fn listed(shell: &Entity<Shell>, project: &str, cx: &mut VisualTestContext) -> Vec<String> {
    shell.read_with(cx, |s, cx| {
        s.project(project)
            .map(|node| {
                node.read(cx)
                    .sessions(cx)
                    .iter()
                    .map(|row| row.read(cx).id().to_owned())
                    .collect()
            })
            .unwrap_or_default()
    })
}

fn named(id: &str) -> gpui_kit::ElementId {
    gpui_kit::ElementId::Name(id.to_owned().into())
}

fn label_of(id: gpui_kit::ElementId, cx: &mut VisualTestContext) -> Option<String> {
    cx.update(|window, _| {
        window
            .try_find(id)
            .and_then(|found| found.label().map(str::to_owned))
    })
}

fn bounds_of(
    id: gpui_kit::ElementId,
    cx: &mut VisualTestContext,
) -> gpui_kit::Bounds<gpui_kit::Pixels> {
    cx.update(|window, _| window.find(id).bounds())
}

#[gpui_kit::test]
fn a_project_lists_its_sessions_flat_by_recent_activity(cx: &mut TestAppContext) {
    let user = user();
    project(&user, "app");
    workspace(&user, "app", "login");
    let first = start(&user, "app", "first");
    let second = start_in(&user, "app", "login", "second");
    let third = start(&user, "app", "third");
    let (shell, cx) = tree_of(&user, &[&first, &second, &third], cx);

    assert_eq!(
        listed(&shell, "app", cx),
        [third.clone(), second.clone(), first.clone()],
        "one list, the session that moved last on top, whatever its place"
    );
    assert!(
        !has_id(named("place-app-main"), cx) && !has_id(named("place-app-login"), cx),
        "no row for main nor for a workspace"
    );
    let x = |id: &str, cx: &mut VisualTestContext| bounds_of(session_id(id), cx).origin.x;
    let y = |id: &str, cx: &mut VisualTestContext| bounds_of(session_id(id), cx).origin.y;
    let (first_x, second_x, third_x) = (x(&first, cx), x(&second, cx), x(&third, cx));
    assert_eq!(first_x, second_x, "one level");
    assert_eq!(second_x, third_x, "one level");
    assert!(first_x > bounds_of(project_id("app"), cx).origin.x);
    assert!(y(&third, cx) < y(&second, cx) && y(&second, cx) < y(&first, cx));

    // A session that moves goes to the top; the others keep their order.
    send(&user, &first, "work briefly");
    until(&shell, cx, "the session that worked is on top", |cx| {
        listed(&shell, "app", cx).first() == Some(&first)
    });
    settle(cx);
    assert_eq!(listed(&shell, "app", cx), [first, third, second]);
}

#[gpui_kit::test]
fn a_session_row_names_its_workspace_on_its_second_line(cx: &mut TestAppContext) {
    let user = user();
    project(&user, "app");
    workspace(&user, "app", "login");
    let id = start_in(&user, "app", "login", "hello");
    let (_shell, cx) = tree_of(&user, &[&id], cx);

    let row = bounds_of(session_id(&id), cx);
    let place = bounds_of(named(&format!("session-place-{id}")), cx);
    assert_eq!(
        label_of(named(&format!("session-place-{id}")), cx).as_deref(),
        Some("login")
    );
    assert_eq!(
        label_of(named(&format!("session-place-icon-{id}")), cx).as_deref(),
        Some("Workspace")
    );
    assert!(row.size.height >= px(36.), "two lines: {row:?}");
    assert!(
        place.origin.y > row.origin.y + px(14.) && place.bottom() <= row.bottom(),
        "under the title, inside the row: {place:?} in {row:?}"
    );
}

#[gpui_kit::test]
fn a_session_in_the_project_folder_says_main(cx: &mut TestAppContext) {
    let user = user();
    project(&user, "app");
    let id = start(&user, "app", "hello");
    let (_shell, cx) = tree_of(&user, &[&id], cx);

    assert_eq!(
        label_of(named(&format!("session-place-{id}")), cx).as_deref(),
        Some("main")
    );
    assert_eq!(
        label_of(named(&format!("session-place-icon-{id}")), cx).as_deref(),
        Some("Project folder")
    );
}

#[gpui_kit::test]
fn the_pull_request_shows_on_the_second_line_when_there_is_room(cx: &mut TestAppContext) {
    let user = user().with_fake_gh();
    project(&user, "app");
    let long = "a-workspace-whose-name-takes-the-whole-second-line-of-its-row";
    workspace(&user, "app", "login");
    workspace(&user, "app", long);
    let pull = |number: u64, branch: &str| {
        (
            branch.to_owned(),
            json!({"number": number, "title": "A change", "state": "OPEN", "isDraft": false,
                "headRefOid": "aaaaaaa1", "baseRefName": "main",
                "url": format!("https://github.com/acme/app/pull/{number}"),
                "statusCheckRollup": [{"__typename": "CheckRun", "name": "build",
                    "status": "COMPLETED", "conclusion": "SUCCESS"}],
                "comments": [], "reviews": []}),
        )
    };
    user.git(
        &user.path("work/app"),
        &["remote", "set-url", "origin", "git@github.com:acme/app.git"],
    );
    user.call(
        "project.set_settings",
        json!({"name": "app", "repositories": [
            {"path": ".", "forge": {"kind": "github", "repository": "acme/app"}}]}),
    )
    .unwrap();
    let pulls: serde_json::Map<String, serde_json::Value> =
        [pull(12, "app/login"), pull(13, &format!("app/{long}"))]
            .into_iter()
            .collect();
    user.gh_script(json!({"pulls": {"acme/app": pulls}}));
    let short_id = start_in(&user, "app", "login", "short");
    let long_id = start_in(&user, "app", long, "long");
    let (shell, cx) = tree_of(&user, &[&short_id, &long_id], cx);
    let pull_id = |id: &str| named(&format!("session-pull-{id}"));
    until(&shell, cx, "the pull request is read", |cx| {
        has_id(pull_id(&short_id), cx)
    });
    settle(cx);

    assert_eq!(
        label_of(pull_id(&short_id), cx).as_deref(),
        Some("#12, checks passing")
    );
    let (row, pull) = (
        bounds_of(session_id(&short_id), cx),
        bounds_of(pull_id(&short_id), cx),
    );
    assert!(
        pull.bottom() <= row.bottom() && pull.right() <= row.right(),
        "it fits on the line: {pull:?} in {row:?}"
    );
    // No room next to a name that takes the line: the pull request is not shown.
    let (row, pull) = (
        bounds_of(session_id(&long_id), cx),
        has_id(pull_id(&long_id), cx).then(|| bounds_of(pull_id(&long_id), cx)),
    );
    assert!(
        pull.is_none_or(|pull| pull.bottom() > row.bottom() || pull.right() > row.right()),
        "no room: {pull:?} in {row:?}"
    );
}

#[gpui_kit::test]
fn a_workspace_without_session_is_not_in_the_sidebar(cx: &mut TestAppContext) {
    let user = user();
    project(&user, "app");
    workspace(&user, "app", "empty");
    let id = start(&user, "app", "hello");
    let (_shell, cx) = tree_of(&user, &[&id], cx);

    assert!(
        !has_id(named("place-app-empty"), cx),
        "no row for a workspace that holds no session"
    );
    cx.update(|window, _| {
        assert!(
            window
                .find_all(session_id(&id))
                .iter()
                .all(|row| row.label() != Some("empty")),
        )
    });
    // The project page, which is open, keeps its place: that is where workspaces live.
    assert!(
        has_id(named("place-new-session-empty"), cx),
        "the place of the workspace is on the project page"
    );
}

#[gpui_kit::test]
fn a_session_becoming_active_slides_to_the_top_and_stays_selected(cx: &mut TestAppContext) {
    let user = user();
    project(&user, "app");
    let old = start(&user, "app", "old");
    let kept = start(&user, "app", "kept");
    let newest = start(&user, "app", "newest");
    let (shell, cx) = tree_of(&user, &[&old, &kept, &newest], cx);
    assert_eq!(
        listed(&shell, "app", cx),
        [newest.clone(), kept.clone(), old.clone()]
    );

    // The user is on `kept`, in the middle.
    cx.update(|window, cx| window.click(session_id(&kept), cx));
    settle(cx);
    assert_eq!(
        shell.read_with(cx, |s, _| s.selected().cloned()),
        Some(Selection::Session(kept.clone()))
    );
    let (top, before) = (
        bounds_of(session_id(&newest), cx).origin.y,
        bounds_of(session_id(&old), cx).origin.y,
    );

    send(&user, &old, "work briefly");
    until(&shell, cx, "the session that works is on top", |cx| {
        listed(&shell, "app", cx).first() == Some(&old)
    });
    // It slides: a moment after the order changed it is not at its place yet.
    let mid = bounds_of(session_id(&old), cx).origin.y;
    assert!(
        mid > top && mid <= before,
        "sliding from {before:?} to {top:?}, now at {mid:?}"
    );
    settle(cx);
    assert_eq!(
        bounds_of(session_id(&old), cx).origin.y,
        top,
        "at its place"
    );
    assert_eq!(
        listed(&shell, "app", cx),
        [old, newest, kept.clone()],
        "the others keep their order"
    );
    assert_eq!(
        shell.read_with(cx, |s, _| s.selected().cloned()),
        Some(Selection::Session(kept.clone())),
        "the selection stays where the user put it"
    );
    assert!(
        shell.read_with(cx, |s, cx| s.main().read(cx).session_page().is_some_and(
            |p| !p
                .read(cx)
                .id()
                .starts_with(flottille_window::shell::STARTING)
        )),
        "and its page stays open"
    );
}

#[gpui_kit::test]
fn two_working_sessions_keep_their_order_while_they_work(cx: &mut TestAppContext) {
    let user = user();
    project(&user, "app");
    let resting = start(&user, "app", "resting");
    let older = start(&user, "app", "older");
    let newer = start(&user, "app", "newer");
    let (shell, cx) = tree_of(&user, &[&resting, &older, &newer], cx);
    assert_eq!(
        listed(&shell, "app", cx),
        [newer.clone(), older.clone(), resting.clone()]
    );

    // The older one is written to first and goes on talking after the newer one is written to
    // (which says nothing): its last sign of activity is the later one, its last exchange is not.
    send(&user, &older, "CHATTER");
    send(&user, &newer, "HANG");
    eventually("both turns run", || {
        state_of(&user, &older) == "working" && state_of(&user, &newer) == "working"
    });
    let watch = |cx: &mut VisualTestContext| {
        assert!(
            state_of(&user, &older) == "working" && state_of(&user, &newer) == "working",
            "both still work while the order is watched"
        );
        shell.update_in(cx, |shell, window, cx| shell.poll(window, cx));
        cx.run_until_parked();
        cx.update(|window, cx| window.simulate_next_frame(cx));
        cx.run_until_parked();
    };
    // The window reads the daemon again when a turn begins or ends: another session's turn does
    // it, after the chunks of the older one landed.
    std::thread::sleep(Duration::from_millis(1500));
    send(&user, &resting, "hello");
    for _ in 0..200 {
        watch(cx);
        if listed(&shell, "app", cx).first() == Some(&resting) {
            break;
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    settle(cx);
    assert_eq!(
        listed(&shell, "app", cx),
        [resting, newer, older],
        "work done during a turn moves no row: the one written to last stays above"
    );
}

#[gpui_kit::test]
fn a_session_moves_up_when_the_user_writes_to_it(cx: &mut TestAppContext) {
    let user = user();
    project(&user, "app");
    let old = start(&user, "app", "old");
    let kept = start(&user, "app", "kept");
    let newest = start(&user, "app", "newest");
    let (shell, cx) = tree_of(&user, &[&old, &kept, &newest], cx);
    assert_eq!(
        listed(&shell, "app", cx),
        [newest.clone(), kept.clone(), old.clone()]
    );

    // Its turn says nothing and does not end: only the message can move the row.
    send(&user, &old, "HANG");
    until(&shell, cx, "the session written to is on top", |cx| {
        listed(&shell, "app", cx).first() == Some(&old)
    });
    settle(cx);
    assert_eq!(listed(&shell, "app", cx), [old, newest, kept]);
}

#[gpui_kit::test]
fn a_session_moves_up_when_its_turn_ends(cx: &mut TestAppContext) {
    let user = user();
    project(&user, "app");
    let first = start(&user, "app", "first");
    let second = start(&user, "app", "second");
    let third = start(&user, "app", "third");
    let (shell, cx) = tree_of(&user, &[&first, &second, &third], cx);

    // `first` works quietly, then the user writes to `second`: `second` is on top while
    // `first` works.
    send(&user, &first, "work quietly");
    send(&user, &second, "HANG");
    until(&shell, cx, "the session written to last is on top", |cx| {
        listed(&shell, "app", cx) == [second.clone(), first.clone(), third.clone()]
    });
    // Its turn ends without a word: the end alone moves it above.
    until(&shell, cx, "the session whose turn ended is on top", |cx| {
        listed(&shell, "app", cx).first() == Some(&first)
    });
    settle(cx);
    assert_eq!(state_of(&user, &first), "idle");
    assert_eq!(listed(&shell, "app", cx), [first, second, third]);
}

/// Adds `count` sessions of `app` to the user's store, each ended later than every session the
/// daemon ran, none kept to be resumed: those the "Ended" group lists first.
fn ended_later(user: &User, count: usize) {
    let store = rusqlite::Connection::open(user.path("state/flottille/flottille.db")).unwrap();
    store.busy_timeout(Duration::from_secs(10)).unwrap();
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_millis() as u64;
    for n in 0..count {
        store
            .execute(
                "INSERT INTO agents (id, provider, role, project, folder, state, created_at, \
                 updated_at, ended_at, instructions, tools, depth, title) \
                 VALUES (?1, 'fake', 'lead', 'app', ?2, 'ended', ?3, ?3, ?3, '', '[]', 0, ?4)",
                rusqlite::params![
                    format!("later{n:03}"),
                    user.path("work/app").to_str().unwrap(),
                    now + 1_000 + n as u64,
                    format!("Later session {n}"),
                ],
            )
            .unwrap();
    }
}

/// #1744: the window reads the sessions that ended last, not every one that ever ended; a session
/// still kept to be resumed is among them however many ended after it, with its Resume.
#[gpui_kit::test]
fn an_ended_session_beyond_the_50th_still_shows_with_resume(cx: &mut TestAppContext) {
    let user = user();
    project(&user, "app");
    let id = start(&user, "app", "hello");
    user.call("agent.stop", json!({"agent": id})).unwrap();
    ended_later(&user, 55);
    let (shell, cx) = window(&user, Arc::new(user.connector()), 1280., cx);
    until(
        &shell,
        cx,
        "the Ended group holds the later sessions",
        |cx| ended_group(&shell, cx).0.len() >= 50,
    );
    settle(cx);
    assert!(
        ended_group(&shell, cx).0.contains(&id),
        "the session kept to be resumed is in Ended"
    );
    // Its row, the oldest, is below those the group shows before it scrolls: what its menu
    // offers is what the read says of it.
    until(&shell, cx, "its row offers Resume", |cx| {
        shell.read_with(cx, |s, _| {
            s.session(&id).is_some() && s.snapshot().session(&id).is_some_and(|s| s.resumable)
        })
    });
}

/// #1744: a link to an ended session the window's read left out (older than those "Ended"
/// lists, kept for nothing) opens its page: the window reads it when it is asked for.
#[gpui_kit::test]
fn a_link_to_an_ended_session_not_in_the_snapshot_opens_its_page(cx: &mut TestAppContext) {
    let user = user();
    project(&user, "app");
    let id = start(&user, "app", "an old piece of work");
    user.call("agent.stop", json!({"agent": id})).unwrap();
    eventually("its end is recorded", || state_of(&user, &id) == "ended");
    let store = rusqlite::Connection::open(user.path("state/flottille/flottille.db")).unwrap();
    store.busy_timeout(Duration::from_secs(10)).unwrap();
    store
        .execute("UPDATE agents SET reopens = 0 WHERE id = ?1", [&id])
        .unwrap();
    ended_later(&user, 55);
    let (shell, cx) = window(&user, Arc::new(user.connector()), 1280., cx);
    until(
        &shell,
        cx,
        "the Ended group holds the later sessions",
        |cx| ended_group(&shell, cx).0.len() >= 50,
    );
    settle(cx);
    assert!(
        !ended_group(&shell, cx).0.contains(&id),
        "the old session is not listed"
    );

    shell.update_in(cx, |s, window, cx| {
        s.open(Selection::Session(id.clone()), window, cx)
    });
    until(&shell, cx, "the old session's page", |cx| {
        shell.read_with(cx, |s, cx| {
            matches!(s.main().read(cx).page(), Page::Session { id: shown, .. } if *shown == id)
        })
    });
    settle(cx);
    assert_eq!(
        shell.read_with(cx, |s, _| s.selected().cloned()),
        Some(Selection::Session(id.clone())),
        "the page stays on the session"
    );
}
