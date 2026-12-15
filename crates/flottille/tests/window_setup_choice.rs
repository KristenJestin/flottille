//! The scenarios of a setup chosen at each creation in the window (`docs/projects.md`, "The
//! setup"): the new-workspace dialog and the card of an agent's creation show one box per setup
//! step at its default, and only the steps left checked run. On GPUI's test platform in front of a
//! real daemon whose agents are the fake ACP agent; no window opens on a screen.

use crate::common;

use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use common::User;
use common::mcp::{Mcp, server_of};
use flottille_window::Shell;
use flottille_window::shell::Selection;
use flottille_window::tree::session_id;
use gpui_design_system::omarchy::Environment;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{Entity, TestAppContext, VisualTestContext, px, size};
use serde_json::{Value, json};

fn user() -> User {
    let user = User::with_fake_agent().with_fake_escalation();
    std::fs::write(user.path("os-release"), "NAME=Test\nID=test\n").unwrap();
    user
}

/// The project `app`, one repository, whose setup is `Install` (checked) and `Own database`
/// (unchecked), each recording its word in `.record` of the workspace's folder.
fn project(user: &User) {
    let folder = user.path("work/app");
    user.git_init(&folder);
    std::fs::write(folder.join("README.md"), "app\n").unwrap();
    user.git(&folder, &["add", "."]);
    user.git(&folder, &["commit", "--quiet", "-m", "start"]);
    user.call("project.add", json!({"folder": folder, "name": "app"}))
        .unwrap();
    let fake = user.path("tools/fake.sh");
    std::fs::create_dir_all(fake.parent().unwrap()).unwrap();
    std::fs::write(&fake, "echo \"$1\" >> .record\n").unwrap();
    for step in [
        json!({"label": "Install", "run": format!("sh {} install", fake.display())}),
        json!({"label": "Own database", "run": format!("sh {} own", fake.display()),
            "checked": false}),
    ] {
        user.call("setup.add", json!({"project": "app", "step": step}))
            .unwrap();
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
    let connect: flottille_window::link::Connect = Arc::new(user.connector());
    let (shell, cx) = cx.add_window_view(|window, cx| Shell::new_polled(connect, window, cx));
    cx.simulate_resize(size(px(1280.), px(1000.)));
    (shell, cx)
}

fn until(
    shell: &Entity<Shell>,
    cx: &mut VisualTestContext,
    what: &str,
    check: impl Fn(&mut VisualTestContext) -> bool,
) {
    let deadline = Instant::now() + Duration::from_secs(25);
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
    for _ in 0..30 {
        cx.executor().advance_clock(Duration::from_millis(16));
        cx.update(|window, cx| window.simulate_next_frame(cx));
        cx.run_until_parked();
    }
}

fn present(cx: &mut VisualTestContext, id: &str) -> bool {
    cx.update(|window, _| window.try_find(id.to_owned()).is_some())
}

fn labelled(cx: &mut VisualTestContext, id: &str) -> Option<String> {
    cx.update(|window, _| {
        window
            .try_find(id.to_owned())
            .and_then(|found| found.label().map(str::to_owned))
    })
}

fn checked(cx: &mut VisualTestContext, id: &str) -> bool {
    cx.update(|window, _| window.find(id.to_owned()).selected()) == Some(true)
}

fn workspace(user: &User, name: &str) -> Option<Value> {
    user.call("workspace.show", json!({"project": "app", "name": name}))
        .ok()
}

/// What the steps of the workspace `login` recorded.
fn recorded(user: &User) -> String {
    let folder = workspace(user, "login").unwrap()["folder"]
        .as_str()
        .unwrap()
        .to_owned();
    std::fs::read_to_string(PathBuf::from(folder).join(".record")).unwrap_or_default()
}

#[gpui_kit::test]
fn the_dialog_checks_each_setup_step_at_its_default_and_unchecking_one_skips_it(
    cx: &mut TestAppContext,
) {
    let user = user();
    project(&user);
    let (shell, cx) = window(&user, cx);
    shell.update_in(cx, |s, window, cx| {
        s.open(Selection::Project("app".into()), window, cx)
    });
    until(&shell, cx, "the project's form knows its setup", |cx| {
        shell
            .read_with(cx, |s, cx| {
                s.new_workspace_of("app")
                    .map(|form| form.read(cx).steps().len())
            })
            .unwrap_or_default()
            == 2
    });
    let form = shell
        .read_with(cx, |s, _| s.new_workspace_of("app").cloned())
        .unwrap();

    cx.update(|window, cx| window.click("new-workspace", cx));
    settle(cx);

    // One box per step, with its label and what it does, at its default.
    assert_eq!(
        labelled(cx, "new-workspace-setup-0").as_deref(),
        Some("Install")
    );
    assert!(checked(cx, "new-workspace-setup-0"));
    assert_eq!(
        labelled(cx, "new-workspace-setup-1").as_deref(),
        Some("Own database")
    );
    assert!(!checked(cx, "new-workspace-setup-1"));
    assert!(present(cx, "new-workspace-setup-0-line"));
    assert_eq!(
        cx.update(|window, cx| window.simulate_next_frame(cx)),
        0,
        "the boxes are still once they came in"
    );

    // The user unchecks the install and checks the database.
    cx.simulate_input("login");
    cx.update(|window, cx| window.click("new-workspace-setup-0", cx));
    cx.update(|window, cx| window.click("new-workspace-setup-1", cx));
    settle(cx);
    assert!(!checked(cx, "new-workspace-setup-0"));
    assert!(checked(cx, "new-workspace-setup-1"));
    cx.update(|window, cx| window.click("create-workspace", cx));
    until(&shell, cx, "the workspace is made and ready", |cx| {
        !form.read_with(cx, |f, _| f.is_open() || f.creating().is_some())
            && workspace(&user, "login").is_some_and(|shown| shown["state"] == "ready")
    });

    assert_eq!(recorded(&user), "own\n", "only the step left checked ran");
    let shown = workspace(&user, "login").unwrap();
    let states: Vec<&str> = shown["steps"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|step| step["kind"] != "worktree")
        .map(|step| step["state"].as_str().unwrap())
        .collect();
    assert_eq!(states, ["skipped", "done"], "{shown}");
}

/// A root agent the user started in the project folder: its id and MCP session.
fn root(user: &User) -> (String, Mcp) {
    let opened = user.received_requests("session/new").len();
    let answer = user
        .call("agent.run", json!({"project": "app", "message": "hello"}))
        .unwrap();
    let id = answer["agent"]["id"].as_str().unwrap().to_owned();
    let (url, authorization) = server_of(user, opened);
    (id, Mcp::initialize(&url, &authorization))
}

#[gpui_kit::test]
fn an_agent_s_creation_card_checks_each_setup_step_and_the_answer_runs_those_left_checked(
    cx: &mut TestAppContext,
) {
    let user = user();
    project(&user);
    let (lead, mcp) = root(&user);
    let held = mcp.call(
        "workspace",
        json!({"action": "create", "name": "login", "steps": ["Install", "Own database"]}),
    );
    let number: u64 = held
        .text
        .strip_prefix("Waiting for the user's approval, request #")
        .and_then(|rest| rest.split('.').next())
        .and_then(|number| number.parse().ok())
        .unwrap_or_else(|| panic!("not held: {}", held.text));
    let (shell, cx) = window(&user, cx);
    until(&shell, cx, "the session is in the tree", |cx| {
        cx.update(|window, _| window.try_find(session_id(&lead)).is_some())
    });
    cx.update(|window, cx| window.click(session_id(&lead), cx));
    let first = format!("approval-{number}-setup-0");
    let second = format!("approval-{number}-setup-1");
    until(&shell, cx, "the card's boxes", |cx| present(cx, &second));
    settle(cx);

    // The steps the agent chose, checked.
    assert_eq!(labelled(cx, &first).as_deref(), Some("Install"));
    assert!(checked(cx, &first));
    assert_eq!(labelled(cx, &second).as_deref(), Some("Own database"));
    assert!(checked(cx, &second));

    cx.update(|window, cx| window.click(first.clone(), cx));
    settle(cx);
    assert!(!checked(cx, &first), "its mark is the user's now");
    cx.update(|window, cx| window.click(format!("allow-{number}"), cx));
    until(&shell, cx, "the workspace is made and ready", |_| {
        workspace(&user, "login").is_some_and(|shown| shown["state"] == "ready")
    });

    assert_eq!(
        recorded(&user),
        "own\n",
        "the step unchecked on the card did not run"
    );
}
