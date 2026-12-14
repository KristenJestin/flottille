//! The rail's Runs of a session lists the runs of the agent shown and of the agents under it
//! (#1887): the sessions a pilot leads and its children, each row saying whose it is, the
//! session's own first. On GPUI's test platform in front of a real daemon whose agents are the
//! fake ACP agent. No window opens on a screen.

use crate::common;

use std::os::unix::fs::PermissionsExt;
use std::sync::Arc;
use std::time::{Duration, Instant};

use common::User;
use flottille_window::Shell;
use flottille_window::link::Connect;
use flottille_window::runs::CommandRow;
use flottille_window::session::SessionPage;
use gpui_design_system::omarchy::Environment;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{Entity, TestAppContext, VisualTestContext, px, size};
use serde_json::{Value, json};

/// Servers that say they are ready at once and run until stopped.
const SCRIPTS: [(&str, &str); 3] = [
    ("web.sh", "#!/bin/sh\necho 'web ready'\nexec sleep 300\n"),
    ("api.sh", "#!/bin/sh\necho 'api ready'\nexec sleep 300\n"),
    ("site.sh", "#!/bin/sh\necho 'site ready'\nexec sleep 300\n"),
];

const CATALOGUE: &str = "\n[tasks.web]\nline = \"./web.sh\"\nserve = true\n\
    ready = { line = \"web ready\" }\n\
    [tasks.api]\nline = \"./api.sh\"\nserve = true\nready = { line = \"api ready\" }\n\
    [tasks.site]\nline = \"./site.sh\"\nserve = true\nready = { line = \"site ready\" }\n";

fn user() -> User {
    let user = User::with_fake_agent();
    user.fake_script(json!({"turns": [
        {"when": "begin the docs session", "do": [{"mcp": {"tool": "agent_launch",
            "arguments": {"title": "Docs", "brief": "Write the docs", "kind": "led",
                "workspace": "d"}}}]},
        {"when": "Write the docs", "do": [
            {"mcp": {"tool": "run", "arguments": {"task": "web"}}},
            {"say": "The docs server runs."}]},
        {"when": "serve the api", "do": [
            {"mcp": {"tool": "run", "arguments": {"task": "api"}}},
            {"say": "The api runs."}]},
        {"when": "launch the builder", "do": [{"mcp": {"tool": "agent_launch",
            "arguments": {"kind": "child", "title": "Builder", "brief": "build the site"}}}]},
        {"when": "build the site", "do": [
            {"mcp": {"tool": "run", "arguments": {"task": "site"}}},
            {"say": "The site runs."}]}
    ]}));
    std::fs::write(user.path("os-release"), "NAME=Test\nID=test\n").unwrap();
    user
}

fn eventually(what: &str, check: impl Fn() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(20);
    while !check() {
        assert!(Instant::now() < deadline, "{what} never happened");
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// The project `atlas`, its servers committed, its tasks in its file, and its workspaces `w`
/// and `d`.
fn project(user: &User) {
    let folder = user.path("work/atlas");
    user.git_init(&folder);
    std::fs::write(folder.join("README.md"), "atlas\n").unwrap();
    for (name, script) in SCRIPTS {
        let path = folder.join(name);
        std::fs::write(&path, script).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    user.git(&folder, &["add", "."]);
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
    let file = user.project_file("atlas");
    let mut text = std::fs::read_to_string(&file).unwrap();
    text.push_str(CATALOGUE);
    std::fs::write(&file, text).unwrap();
    // A task in the project folder is the judge's: the sessions work in workspaces, the pilot
    // in `w`, the session it leads in `d`.
    for name in ["w", "d"] {
        user.call(
            "workspace.create",
            json!({"project": "atlas", "name": name}),
        )
        .unwrap();
        eventually("the workspace", || {
            user.call("workspace.show", json!({"project": "atlas", "name": name}))
                .unwrap()["state"]
                == "ready"
        });
    }
}

fn agents(user: &User) -> Vec<Value> {
    user.call("agent.list", json!({})).unwrap()["agents"]
        .as_array()
        .unwrap()
        .clone()
}

/// The runs going on, as the daemon lists them all.
fn running(user: &User) -> Vec<Value> {
    user.call("run.list", json!({})).unwrap()["commands"]
        .as_array()
        .unwrap()
        .clone()
}

/// The run of `task` going on: its id.
fn run_of(user: &User, task: &str) -> String {
    eventually(&format!("task {task} runs"), || {
        running(user).iter().any(|run| run["name"] == task)
    });
    running(user)
        .into_iter()
        .find(|run| run["name"] == task)
        .unwrap()["run"]
        .as_str()
        .unwrap()
        .to_owned()
}

/// Allows the launch when it is held for the user: the session exists once it is allowed.
fn allow_launch(user: &User) {
    let requests = || {
        user.call("approval.list", json!({})).unwrap()["requests"]
            .as_array()
            .unwrap()
            .clone()
    };
    eventually("the launch is held or done", || {
        !requests().is_empty() || agents(user).len() == 2
    });
    if let Some(number) = requests().first().and_then(|r| r["number"].as_u64()) {
        user.call("approval.approve", json!({"number": number}))
            .unwrap();
    }
}

/// The pilot the user started in `atlas` and the session it leads, which runs `web`: their ids
/// and the run's.
fn pilot_and_led(user: &User) -> (String, String, String) {
    project(user);
    let pilot = user
        .call(
            "agent.start",
            json!({"project": "atlas", "workspace": "w", "message": "begin the docs session"}),
        )
        .unwrap()["agent"]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    allow_launch(user);
    eventually("the session exists", || agents(user).len() == 2);
    let led = agents(user)
        .into_iter()
        .find(|agent| agent["led_by"] == pilot.as_str())
        .expect("a session led by the pilot")["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let run = run_of(user, "web");
    eventually("the pilot's turn ended", || {
        user.call("agent.show", json!({"agent": pilot})).unwrap()["agent"]["state"] == "idle"
    });
    (pilot, led, run)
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
    let connect: Connect = Arc::new(user.connector());
    let (shell, cx) = cx.add_window_view(|window, cx| Shell::new_polled(connect, window, cx));
    cx.simulate_resize(size(px(1280.), px(800.)));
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

fn label(cx: &mut VisualTestContext, id: &str) -> Option<String> {
    cx.update(|window, _| {
        window
            .try_find(id.to_owned())
            .and_then(|found| found.label().map(str::to_owned))
    })
}

fn drawn(cx: &mut VisualTestContext, id: &str) -> bool {
    cx.update(|window, _| window.try_find(id.to_owned()).is_some())
}

/// Opens the page of `session` and waits for its tree.
fn open(shell: &Entity<Shell>, session: &str, cx: &mut VisualTestContext) -> Entity<SessionPage> {
    let id = session.to_owned();
    until(shell, cx, "the session known", |cx| {
        common::known(shell, &id, cx)
    });
    common::open_here(shell, session, cx);
    until(shell, cx, "the session's page with its tree", |cx| {
        shell.read_with(cx, |s, cx| {
            s.main()
                .read(cx)
                .session_page()
                .is_some_and(|page| !page.read(cx).tree().is_empty())
        })
    });
    shell
        .read_with(cx, |s, cx| s.main().read(cx).session_page().cloned())
        .expect("a session's page is open")
}

/// The running runs the rail lists, in its order.
fn listed_running(page: &Entity<SessionPage>, cx: &mut VisualTestContext) -> Vec<String> {
    page.read_with(cx, |page, cx| {
        let list = page.commands(cx).read(cx);
        list.arranged()
            .running
            .iter()
            .map(|row: &&CommandRow| row.run.clone())
            .collect()
    })
}

fn listed_ended(page: &Entity<SessionPage>, cx: &mut VisualTestContext) -> Vec<String> {
    page.read_with(cx, |page, cx| {
        let list = page.commands(cx).read(cx);
        list.arranged()
            .kept
            .iter()
            .map(|row: &&CommandRow| row.run.clone())
            .collect()
    })
}

#[gpui_kit::test]
fn a_led_session_shown_in_its_pilot_s_page_lists_its_running_served_run(cx: &mut TestAppContext) {
    let user = user();
    let (pilot, led, run) = pilot_and_led(&user);
    let (shell, cx) = window(&user, cx);
    let page = open(&shell, &pilot, cx);
    // The user opens the led session from the pilot's Agents, as its row does.
    until(&shell, cx, "the led session in the pilot's tree", |cx| {
        page.read_with(cx, |page, _| page.tree().iter().any(|a| a.id == led))
    });
    page.update(cx, |page, cx| page.select(&led, cx));
    until(&shell, cx, "the led session's rail lists its run", |cx| {
        listed_running(&page, cx) == [run.clone()]
    });
    settle(cx);
    assert!(
        drawn(cx, &format!("command-item-{run}")),
        "its row is drawn"
    );
    assert!(
        drawn(cx, &format!("command-stop-{run}")),
        "a running run has its Stop"
    );
}

#[gpui_kit::test]
fn a_led_session_s_own_page_lists_its_running_served_run(cx: &mut TestAppContext) {
    let user = user();
    let (_, led, run) = pilot_and_led(&user);
    let (shell, cx) = window(&user, cx);
    let page = open(&shell, &led, cx);
    until(&shell, cx, "the led session's rail lists its run", |cx| {
        listed_running(&page, cx) == [run.clone()]
    });
    settle(cx);
    assert!(
        drawn(cx, &format!("command-item-{run}")),
        "its row is drawn"
    );
}

#[gpui_kit::test]
fn the_pilot_s_rail_lists_the_run_of_the_session_it_leads_marked_with_its_title(
    cx: &mut TestAppContext,
) {
    let user = user();
    let (pilot, _, web) = pilot_and_led(&user);
    // The pilot's own server starts after the led session's.
    user.call(
        "agent.send",
        json!({"agent": pilot, "message": "serve the api"}),
    )
    .unwrap();
    let api = run_of(&user, "api");
    let (shell, cx) = window(&user, cx);
    let page = open(&shell, &pilot, cx);
    until(&shell, cx, "the pilot's rail lists both runs", |cx| {
        listed_running(&page, cx).len() == 2
    });
    settle(cx);
    assert_eq!(
        listed_running(&page, cx),
        [api.clone(), web.clone()],
        "the pilot's own run first"
    );
    assert_eq!(
        label(cx, &format!("command-who-{web}")).as_deref(),
        Some("task web · Docs"),
        "the led session's run says whose it is"
    );
    assert_eq!(
        label(cx, &format!("command-who-{api}")).as_deref(),
        Some("task api"),
        "the pilot's own run names nobody"
    );
}

#[gpui_kit::test]
fn a_child_s_run_is_listed_in_its_parent_s_rail_marked_with_its_title(cx: &mut TestAppContext) {
    let user = user();
    project(&user);
    let lead = user
        .call(
            "agent.start",
            json!({"project": "atlas", "workspace": "w", "message": "launch the builder"}),
        )
        .unwrap()["agent"]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let site = run_of(&user, "site");
    let (shell, cx) = window(&user, cx);
    let page = open(&shell, &lead, cx);
    until(
        &shell,
        cx,
        "the parent's rail lists its child's run",
        |cx| listed_running(&page, cx) == [site.clone()],
    );
    settle(cx);
    assert_eq!(
        label(cx, &format!("command-who-{site}")).as_deref(),
        Some("task site · Builder")
    );
}

#[gpui_kit::test]
fn a_run_of_a_led_session_that_ends_folds_away_from_the_pilot_s_rail(cx: &mut TestAppContext) {
    let user = user();
    let (pilot, _, web) = pilot_and_led(&user);
    let (shell, cx) = window(&user, cx);
    let page = open(&shell, &pilot, cx);
    until(&shell, cx, "the pilot's rail lists the run", |cx| {
        listed_running(&page, cx) == [web.clone()]
    });
    settle(cx);
    let item = format!("command-item-{web}");
    assert!(drawn(cx, &item));

    user.call("run.stop", json!({"run": web})).unwrap();
    until(&shell, cx, "the run ended in the rail", |cx| {
        listed_ended(&page, cx) == [web.clone()]
    });
    assert!(listed_running(&page, cx).is_empty());
    // Its running row folds away before it is gone; the ended ones stay folded.
    assert!(drawn(cx, &item), "the row folds away, not gone at once");
    settle(cx);
    assert!(!drawn(cx, &item), "folded away");
    assert_eq!(
        label(cx, "rail-runs-ended").as_deref(),
        Some("1 ended"),
        "it went under the ended runs"
    );
}
