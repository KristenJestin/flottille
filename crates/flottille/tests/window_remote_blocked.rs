//! A blocked session of another machine in the window (#1578, `docs/remote.md`, "Machines are
//! one"; `docs/design.md` §10, "Blocked by others"): its ghost holds its `blocked` as its machine
//! says it, and its row is ranked and marked by the very code that ranks and marks a blocked
//! session of this machine: at the foot of its project, saying whom it waits on and what for, and
//! back in its place, sliding, once the wait ends. On GPUI's test platform in front of two real
//! daemons, each with its own temporary HOME and XDG folders, fake agents, the fake `gh` on the
//! machine of the sessions, no keyring, and a hub served in the test on 127.0.0.1. Throwaway
//! repositories. No window opens on a screen.

use crate::common;
use crate::remote::{Machine, TestHub, pc_and_server_on};

use std::sync::Arc;
use std::time::{Duration, Instant};

use common::User;
use common::mcp::{Mcp, server_of};
use flottille_window::Shell;
use flottille_window::device::Device;
use flottille_window::link::Connect;
use flottille_window::model::elsewhere_id;
use flottille_window::state::AgentState;
use flottille_window::tree::{session_id, session_waits_id};
use gpui_design_system::omarchy::Environment;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{Entity, TestAppContext, VisualTestContext, px, size};
use serde_json::{Value, json};

/// How long a link, a ghost or a read of the machines may take.
const WAIT: Duration = Duration::from_secs(60);

/// A user whose agents are the fake agent, offers looked at often.
fn runner() -> User {
    let user = User::with_fake_agent().with_env("FLOTTILLE_TEST_OFFER_MS", "300");
    std::fs::write(user.path("os-release"), "NAME=Test\nID=test\n").unwrap();
    user
}

/// A hub, `pc` its first member, and `server` a runner paired with it, whose forge is the fake
/// `gh` and whose project `atlas` is one repository on GitHub `acme/atlas`, its pull request #12
/// asking a review of Maya. `atlas` is `server`'s alone: the window of `pc` shows it as a group of
/// its own.
fn pc_and_server() -> (TestHub, Machine, Machine) {
    let (hub, pc, server) = pc_and_server_on(Machine::of(runner()), runner().with_fake_gh());
    let user = &server.user;
    let folder = user.path("work/atlas");
    user.git_init(&folder);
    std::fs::write(folder.join("README.md"), "atlas\n").unwrap();
    user.git(&folder, &["add", "README.md"]);
    user.git(&folder, &["commit", "--quiet", "-m", "start"]);
    let remote = user.path("remotes/atlas.git");
    user.git(
        &user.path(""),
        &["init", "--quiet", "--bare", remote.to_str().unwrap()],
    );
    user.git(
        &folder,
        &["remote", "add", "origin", remote.to_str().unwrap()],
    );
    user.git(&folder, &["push", "--quiet", "origin", "main"]);
    user.call("project.add", json!({"folder": folder, "name": "atlas"}))
        .unwrap();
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
        json!({"name": "atlas", "repositories": [
            {"path": ".", "forge": {"kind": "github", "repository": "acme/atlas"}}
        ]}),
    )
    .unwrap();
    script(
        user,
        json!([{"__typename": "User", "login": "maya", "name": "Maya"}]),
    );
    a_round(user);
    (hub, pc, server)
}

/// The fake `gh` answers the pull request #12, a review asked of `requested`: Maya's, given,
/// once it is asked of no one.
fn script(user: &User, requested: Value) {
    static CHANGES: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let n = CHANGES.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    let reviews = match requested.as_array().is_some_and(Vec::is_empty) {
        true => json!([{"author": {"login": "maya"}, "state": "APPROVED", "body": "Fine"}]),
        false => json!([]),
    };
    user.gh_script(json!({"pulls": {"acme/atlas": {"feat/docs": {
        "number": 12, "title": "Write the docs", "state": "OPEN", "isDraft": false,
        "headRefOid": "aaaaaaa1", "baseRefName": "main",
        "url": "https://github.com/acme/atlas/pull/12", "author": {"login": "someone"},
        "assignees": [], "labels": [], "reviewRequests": requested,
        "statusCheckRollup": [], "comments": [], "reviews": reviews,
        "updatedAt": format!("2999-01-01T00:{:02}:{:02}Z", n / 60 % 60, n % 60)
    }}}}));
}

/// A round of the project's items, as the daemon makes every few minutes.
fn a_round(user: &User) {
    user.call("items.refresh", json!({"project": "atlas"}))
        .unwrap();
}

fn eventually(what: &str, check: impl Fn() -> bool) {
    let deadline = Instant::now() + WAIT;
    while !check() {
        assert!(Instant::now() < deadline, "{what} never happened");
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn line(user: &User, id: &str) -> Value {
    user.call("agent.list", json!({})).unwrap()["agents"]
        .as_array()
        .unwrap()
        .iter()
        .find(|agent| agent["id"] == id)
        .unwrap()
        .clone()
}

/// A session the user starts in `atlas` on `server`, at rest after its first turn: its id there
/// and its MCP session.
fn start(server: &Machine, message: &str) -> (String, Mcp) {
    let user = &server.user;
    let opened = user.received_requests("session/new").len();
    let id = user
        .call(
            "agent.start",
            json!({"project": "atlas", "message": message}),
        )
        .unwrap()["agent"]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let (url, authorization) = server_of(user, opened);
    eventually("its first turn", || line(user, &id)["state"] == "idle");
    (id, Mcp::initialize(&url, &authorization))
}

/// Two sessions of `atlas` on `server`, the one that will wait on top of the other: a project
/// lists the newest first. Their ids there.
fn two_sessions(server: &Machine) -> (String, Mcp, String) {
    let (other, _) = start(server, "write the readme");
    let (id, mcp) = start(server, "open the docs pull request");
    (id, mcp, other)
}

/// The session subscribes to the review of #12, which waits on Maya: it is blocked by her, on
/// its machine.
fn wait_for_maya(server: &Machine, id: &str, mcp: &Mcp) {
    let answer = mcp.call(
        "forge",
        json!({"action": "subscribe", "number": 12, "events": ["review"]}),
    );
    assert!(!answer.error, "{}", answer.text);
    eventually("the session blocked", || {
        !line(&server.user, id)["blocked"].is_null()
    });
}

/// Maya reviews: the round wakes the session, which takes a turn and is no longer blocked.
fn maya_reviews(server: &Machine, id: &str) {
    script(&server.user, json!([]));
    a_round(&server.user);
    eventually("the session no longer blocked", || {
        let line = line(&server.user, id);
        line["blocked"].is_null() && line["state"] == "idle"
    });
}

fn window<'a>(
    machine: &Machine,
    cx: &'a mut TestAppContext,
) -> (Entity<Shell>, &'a mut VisualTestContext) {
    let env = Environment {
        os_release: machine.user.path("os-release"),
        state_home: machine.user.path("state"),
    };
    cx.update(|cx| flottille_window::init_with(env, cx));
    let connect: Connect = Arc::new(machine.user.connector());
    let device = Some(Device::in_folder(
        machine.user.path("state/flottille/remote"),
    ));
    let (shell, cx) =
        cx.add_window_view(|window, cx| Shell::new_polled_with(connect, device, window, cx));
    cx.simulate_resize(size(px(1280.), px(900.)));
    (shell, cx)
}

/// Polls the daemon until `check` holds, the clock of the animations standing still.
fn until(
    shell: &Entity<Shell>,
    cx: &mut VisualTestContext,
    what: &str,
    check: impl Fn(&mut VisualTestContext) -> bool,
) {
    let deadline = Instant::now() + WAIT;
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

fn after(cx: &mut VisualTestContext, by: Duration) {
    cx.executor().advance_clock(by);
    cx.run_until_parked();
    cx.update(|window, cx| window.simulate_next_frame(cx));
}

fn settle(cx: &mut VisualTestContext) {
    for _ in 0..40 {
        after(cx, Duration::from_millis(16));
    }
    cx.run_until_parked();
}

/// The ids of the rows of `atlas`, in the order drawn.
fn listed(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> Vec<String> {
    shell.read_with(cx, |s, cx| {
        s.project("atlas")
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

/// The ids of the rows of `atlas` that wait on someone else, in the order drawn.
fn blocked(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> Vec<String> {
    shell.read_with(cx, |s, cx| {
        s.project("atlas")
            .map(|node| {
                node.read(cx)
                    .sessions(cx)
                    .iter()
                    .filter(|row| row.read(cx).is_blocked())
                    .map(|row| row.read(cx).id().to_owned())
                    .collect()
            })
            .unwrap_or_default()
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

/// Where the rows of the project are drawn.
const IN_PROJECT: &str = "fold-project-atlas";

/// Where a row of the project is drawn, `(top, height)` of its frame, `None` when it is not drawn:
/// the frame is what the list slides, rises and folds.
fn frame(shell: &Entity<Shell>, id: &str, cx: &mut VisualTestContext) -> Option<(f32, f32)> {
    let row = shell.read_with(cx, |s, _| s.session(id).map(|row| row.entity_id()))?;
    let frame = gpui_kit::ElementId::Name(format!("tree-row-{}", row.as_u64()).into());
    cx.update(|window, _| {
        window.within(IN_PROJECT).try_find(frame).map(|found| {
            let bounds = found.bounds();
            (f32::from(bounds.origin.y), f32::from(bounds.size.height))
        })
    })
}

fn top(shell: &Entity<Shell>, id: &str, cx: &mut VisualTestContext) -> f32 {
    frame(shell, id, cx).expect("its row is drawn").0
}

/// Steps the window one frame at a time until the row has left `from`, and gives the top it is
/// drawn at then: a frame in the middle of its slide.
fn midway(shell: &Entity<Shell>, id: &str, from: f32, cx: &mut VisualTestContext) -> f32 {
    for _ in 0..60 {
        after(cx, Duration::from_millis(16));
        let now = top(shell, id, cx);
        if (now - from).abs() > 1. {
            return now;
        }
    }
    panic!("its row never moved from {from}");
}

/// The window of `pc` with the two rows of `server`'s `atlas`, settled, the one that will wait on
/// top: their ids in the window.
fn both_rows<'a>(
    pc: &Machine,
    id: &str,
    other: &str,
    cx: &'a mut TestAppContext,
) -> (Entity<Shell>, &'a mut VisualTestContext, String, String) {
    let (shell, cx) = window(pc, cx);
    let (id, other) = (elsewhere_id("server", id), elsewhere_id("server", other));
    until(&shell, cx, "both rows of server", |cx| {
        listed(&shell, cx).len() == 2
    });
    settle(cx);
    assert_eq!(listed(&shell, cx), [id.clone(), other.clone()]);
    (shell, cx, id, other)
}

#[gpui_kit::test]
fn a_blocked_session_of_another_machine_goes_to_the_end_of_its_project(cx: &mut TestAppContext) {
    let (_hub, pc, server) = pc_and_server();
    let (there, mcp, other_there) = two_sessions(&server);
    let (shell, cx, id, other) = both_rows(&pc, &there, &other_there, cx);
    let (before, full) = frame(&shell, &id, cx).expect("its row");

    wait_for_maya(&server, &there, &mcp);
    until(&shell, cx, "the row after the other", |cx| {
        listed(&shell, cx) == [other.clone(), id.clone()]
    });

    // It slides down over a few frames, drawn all along, as a row of this machine does.
    let slid = midway(&shell, &id, before, cx);
    let (_, height) = frame(&shell, &id, cx).expect("still drawn while it slides");
    assert_eq!(height, full, "no fold: the row keeps its height");
    settle(cx);
    let after = top(&shell, &id, cx);
    assert!(
        before < slid && slid < after,
        "it slides to the foot: {before}, {slid}, {after}"
    );
    assert_eq!(after, before + full, "under the other row, which came up");
    assert_eq!(top(&shell, &other, cx), before);
    assert_eq!(blocked(&shell, cx), [id]);
}

#[gpui_kit::test]
fn a_blocked_session_of_another_machine_says_what_it_waits_on(cx: &mut TestAppContext) {
    let (_hub, pc, server) = pc_and_server();
    let (there, mcp, other_there) = two_sessions(&server);
    let (shell, cx, id, _) = both_rows(&pc, &there, &other_there, cx);

    wait_for_maya(&server, &there, &mcp);
    until(&shell, cx, "the row blocked", |cx| {
        blocked(&shell, cx) == [id.clone()]
    });
    settle(cx);

    // As its own machine says it: its mark, whom it waits for and what for.
    let (mark, waits) = shell.read_with(cx, |s, cx| {
        let row = s.session(&id).unwrap().read(cx);
        (row.mark(), row.waits().to_owned())
    });
    assert_eq!(mark, Some(AgentState::Blocked));
    assert_eq!(waits, "waits for Maya · review of #12");
    assert_eq!(
        label(cx, session_waits_id(&id)).as_deref(),
        Some("waits for Maya · review of #12")
    );
    // What it waits on, as data, as its machine says it: the pull request #12 of its repository.
    let (said, on) = shell.read_with(cx, |s, _| {
        let session = s
            .snapshot()
            .elsewhere
            .iter()
            .find(|session| session.id == id);
        (
            session.map(|session| session.mark_said.clone()),
            session
                .and_then(|session| session.blocked.clone())
                .and_then(|blocked| blocked.on),
        )
    });
    assert_eq!(said.as_deref(), Some("Blocked by Maya: review of #12"));
    let repository = line(&server.user, &there)["blocked"]["on"]["repository"]
        .as_str()
        .map(str::to_owned);
    assert!(repository.is_some(), "its machine says its repository");
    assert_eq!(
        on,
        Some(flottille_window::model::WaitOn::PullRequest {
            repository,
            number: 12
        })
    );
    assert!(label(cx, session_id(&id)).is_some(), "a visible row");
}

#[gpui_kit::test]
fn a_ghost_that_is_no_longer_blocked_moves_back(cx: &mut TestAppContext) {
    let (_hub, pc, server) = pc_and_server();
    let (there, mcp, other_there) = two_sessions(&server);
    let (shell, cx, id, other) = both_rows(&pc, &there, &other_there, cx);
    let place = top(&shell, &id, cx);
    wait_for_maya(&server, &there, &mcp);
    until(&shell, cx, "the row at the foot", |cx| {
        listed(&shell, cx) == [other.clone(), id.clone()]
    });
    settle(cx);
    let foot = top(&shell, &id, cx);
    assert!(foot > place);

    maya_reviews(&server, &there);
    // On top: it had the last exchange, its turn the review woke.
    until(&shell, cx, "the row back on top", |cx| {
        listed(&shell, cx) == [id.clone(), other.clone()]
    });

    // It slides back up over a few frames, drawn all along.
    let slid = midway(&shell, &id, foot, cx);
    assert!(
        frame(&shell, &id, cx).is_some(),
        "still drawn while it slides"
    );
    settle(cx);
    let back = top(&shell, &id, cx);
    assert!(
        back < slid && slid < foot,
        "it slides back: {foot}, {slid}, {back}"
    );
    assert_eq!(back, place, "in its place");
    assert!(blocked(&shell, cx).is_empty());
    let mark = shell.read_with(cx, |s, cx| s.session(&id).unwrap().read(cx).mark());
    assert_ne!(mark, Some(AgentState::Blocked));
}
