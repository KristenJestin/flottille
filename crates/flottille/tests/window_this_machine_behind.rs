//! This machine's sessions while another machine is in front (#1595, `docs/remote.md`, "Machines
//! are one"): a row of this machine says its place and its runs, and a blocked one goes to the end
//! of its project, as when this machine is in front. On GPUI's test platform in front of two real
//! daemons, each with its own temporary HOME and XDG folders, fake agents, the fake `gh` on this
//! machine, no keyring, and a hub served in the test on 127.0.0.1. Throwaway repositories. No
//! window opens on a screen.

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
use flottille_window::tree::{session_id, session_place_id};
use gpui_design_system::omarchy::Environment;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{Entity, TestAppContext, VisualTestContext, px, size};
use serde_json::{Value, json};

/// How long a link, a list or a read of the machines may take.
const WAIT: Duration = Duration::from_secs(60);

fn user() -> User {
    let user = User::with_fake_agent().with_env("FLOTTILLE_TEST_OFFER_MS", "300");
    std::fs::write(user.path("os-release"), "NAME=Test\nID=test\n").unwrap();
    user
}

/// A hub, `pc` its first member, whose forge is the fake `gh` and whose project `atlas` is one
/// repository on GitHub `acme/atlas`, and `server` a runner with a session of its own in `notes`:
/// its id there.
fn pc_and_server() -> (TestHub, Machine, Machine, String) {
    let (hub, pc, server) = pc_and_server_on(Machine::of(user().with_fake_gh()), user());
    let user = &pc.user;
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
    script(user);
    user.call("items.refresh", json!({"project": "atlas"}))
        .unwrap();

    let notes = server.user.path("work/notes");
    server.user.git_init(&notes);
    server
        .user
        .call("project.add", json!({"folder": notes, "name": "notes"}))
        .unwrap();
    let there = server
        .user
        .call(
            "agent.start",
            json!({"project": "notes", "message": "tidy the notes"}),
        )
        .unwrap()["agent"]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    eventually("the server's session at rest", || {
        line(&server.user, &there)["state"] == "idle"
    });
    (hub, pc, server, there)
}

/// The fake `gh` answers the pull request #12, a review asked of Maya, and the run 900, under way.
fn script(user: &User) {
    user.gh_script(json!({
        "pulls": {"acme/atlas": {"feat/docs": {
            "number": 12, "title": "Write the docs", "state": "OPEN", "isDraft": false,
            "headRefOid": "aaaaaaa1", "baseRefName": "main",
            "url": "https://github.com/acme/atlas/pull/12", "author": {"login": "someone"},
            "assignees": [], "labels": [],
            "reviewRequests": [{"__typename": "User", "login": "maya", "name": "Maya"}],
            "statusCheckRollup": [], "comments": [], "reviews": [],
            "updatedAt": "2999-01-01T00:00:00Z"
        }}},
        "runs": {"acme/atlas": []},
        "run_views": {"acme/atlas": {"900": {
            "databaseId": 900, "workflowName": "CI", "status": "in_progress", "conclusion": "",
            "url": "https://github.com/acme/atlas/actions/runs/900",
            "startedAt": "2026-11-01T11:00:00Z", "updatedAt": "2026-11-01T11:02:05Z",
            "headBranch": "docs",
            "jobs": [{"databaseId": 901, "name": "build", "status": "in_progress",
                "conclusion": ""}]
        }}}
    }));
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
        .cloned()
        .unwrap_or_default()
}

/// A session the user starts in `atlas` on `pc`, in `workspace` when one is given, at rest after
/// its first turn: its id and its MCP session.
fn start(pc: &Machine, message: &str, workspace: Option<&str>) -> (String, Mcp) {
    let user = &pc.user;
    let opened = user.received_requests("session/new").len();
    let mut params = json!({"project": "atlas", "message": message});
    if let Some(workspace) = workspace {
        params["workspace"] = json!(workspace);
    }
    let id = user.call("agent.start", params).unwrap()["agent"]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let (url, authorization) = server_of(user, opened);
    eventually("its first turn", || line(user, &id)["state"] == "idle");
    (id, Mcp::initialize(&url, &authorization))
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

/// Polls the daemon until `check` holds.
fn until(
    shell: &Entity<Shell>,
    cx: &mut VisualTestContext,
    what: &str,
    check: impl Fn(&mut VisualTestContext) -> bool,
) {
    let deadline = Instant::now() + WAIT;
    loop {
        shell.update_in(cx, |shell, window, cx| shell.poll(window, cx));
        cx.executor().advance_clock(Duration::from_millis(16));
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

fn settle(shell: &Entity<Shell>, cx: &mut VisualTestContext) {
    for _ in 0..40 {
        shell.update_in(cx, |shell, window, cx| shell.poll(window, cx));
        cx.executor().advance_clock(Duration::from_millis(16));
        cx.run_until_parked();
        cx.update(|window, cx| window.simulate_next_frame(cx));
    }
    cx.run_until_parked();
}

fn label(cx: &mut VisualTestContext, id: gpui_kit::ElementId) -> Option<String> {
    cx.update(|window, _| {
        window
            .try_find(id)
            .and_then(|found| found.label().map(str::to_owned))
    })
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

/// The window of `pc`, the server's session `there` opened from its row: the server in front.
fn server_in_front<'a>(
    pc: &Machine,
    there: &str,
    cx: &'a mut TestAppContext,
) -> (Entity<Shell>, &'a mut VisualTestContext) {
    let (shell, cx) = window(pc, cx);
    let row = session_id(&elsewhere_id("server", there));
    until(&shell, cx, "the server's session is listed", |cx| {
        cx.update(|window, _| window.try_find(row.clone()).is_some())
    });
    cx.update(|window, cx| window.click(row, cx));
    until(&shell, cx, "the server's session is open", |cx| {
        shell.read_with(cx, |s, cx| {
            s.machine_shown().as_deref() == Some("server")
                && s.main().read(cx).session_page().is_some_and(|p| {
                    !p.read(cx)
                        .id()
                        .starts_with(flottille_window::shell::STARTING)
                })
        })
    });
    settle(&shell, cx);
    (shell, cx)
}

/// The id of this machine's session `id` as a row, whichever machine is in front.
fn row_of(shell: &Entity<Shell>, id: &str, cx: &mut VisualTestContext) -> Option<String> {
    let listed = listed(shell, cx);
    [id.to_owned(), elsewhere_id("pc", id)]
        .into_iter()
        .find(|row| listed.contains(row))
}

/// What the window holds of the row `row`: its workspace, what it runs on and the runs it follows.
fn said(
    shell: &Entity<Shell>,
    row: &str,
    cx: &mut VisualTestContext,
) -> (Option<String>, String, Vec<String>) {
    shell.read_with(cx, |s, _| {
        let snapshot = s.snapshot();
        snapshot
            .session(row)
            .or_else(|| snapshot.elsewhere.iter().find(|session| session.id == row))
            .map(|session| {
                (
                    session.place.clone(),
                    session.runs.clone(),
                    session.followed.clone(),
                )
            })
            .unwrap_or_default()
    })
}

#[gpui_kit::test]
fn a_session_of_this_machine_seen_while_another_is_in_front_says_its_place_and_runs(
    cx: &mut TestAppContext,
) {
    let (_hub, pc, _server, there) = pc_and_server();
    let made = pc
        .user
        .call(
            "workspace.create",
            json!({"project": "atlas", "name": "docs", "offline": true}),
        )
        .unwrap();
    assert_eq!(made["state"], "ready", "{made}");
    let (id, mcp) = start(&pc, "watch the docs build", Some("docs"));
    let answer = mcp.call("forge", json!({"action": "follow_run", "run": 900}));
    assert!(!answer.error, "{}", answer.text);
    eventually("it follows the run", || {
        pc.user.call("subscription.list", json!({})).unwrap()["subscriptions"]
            .as_array()
            .is_some_and(|all| all.iter().any(|s| s["agent"] == id.as_str()))
    });

    let (shell, cx) = server_in_front(&pc, &there, cx);
    until(&shell, cx, "its row", |cx| {
        row_of(&shell, &id, cx).is_some()
    });
    let row = row_of(&shell, &id, cx).unwrap();
    until(&shell, cx, "the run it follows", |cx| {
        said(&shell, &row, cx).2 == ["run 900"]
    });
    settle(&shell, cx);
    // As with this machine in front: its place, its workspace, and what it runs on, on its row.
    let place = label(cx, session_place_id(&row)).unwrap_or_default();
    assert!(place.starts_with("docs"), "{place}");
    let (workspace, runs, _) = said(&shell, &row, cx);
    assert_eq!(workspace.as_deref(), Some("docs"));
    assert!(!runs.is_empty(), "what it runs on");
    assert_eq!(
        shell.read_with(cx, |s, _| s.machine_shown()),
        Some("server".to_owned()),
        "the server still in front"
    );
}

#[gpui_kit::test]
fn a_blocked_session_of_this_machine_seen_while_another_is_in_front_goes_to_the_end_of_its_project(
    cx: &mut TestAppContext,
) {
    let (_hub, pc, _server, there) = pc_and_server();
    let (other, _) = start(&pc, "write the readme", None);
    let (id, mcp) = start(&pc, "open the docs pull request", None);
    let (shell, cx) = server_in_front(&pc, &there, cx);
    until(&shell, cx, "both rows", |cx| {
        row_of(&shell, &id, cx).is_some() && row_of(&shell, &other, cx).is_some()
    });
    let (row, other_row) = (
        row_of(&shell, &id, cx).unwrap(),
        row_of(&shell, &other, cx).unwrap(),
    );
    assert_eq!(listed(&shell, cx), [row.clone(), other_row.clone()]);

    let answer = mcp.call(
        "forge",
        json!({"action": "subscribe", "number": 12, "events": ["review"]}),
    );
    assert!(!answer.error, "{}", answer.text);
    eventually("the session blocked", || {
        !line(&pc.user, &id)["blocked"].is_null()
    });
    until(&shell, cx, "the row at the end of its project", |cx| {
        listed(&shell, cx) == [other_row.clone(), row.clone()]
    });
    settle(&shell, cx);
    assert_eq!(blocked(&shell, cx), [row]);
    assert_eq!(
        shell.read_with(cx, |s, _| s.machine_shown()),
        Some("server".to_owned()),
        "the server still in front"
    );
}
