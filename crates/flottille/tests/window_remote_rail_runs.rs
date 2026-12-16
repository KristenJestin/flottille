//! A pilot's rail lists the runs of a session it leads on another machine (#1907, "Machines are
//! one"): read on that machine, as the session's own page reads them, with the same rows, labels
//! and drawer as a led session of the pilot's machine (#1887). On GPUI's test platform in front of
//! two real daemons, each with its own temporary HOME and XDG folders, fake agents and no keyring,
//! and a hub served in the test on 127.0.0.1. Throwaway repositories. No window opens on a screen.

use crate::common;
use crate::remote::{Machine, TestHub, pc_and_server_on};

use std::os::unix::fs::PermissionsExt;
use std::sync::Arc;
use std::time::{Duration, Instant};

use common::User;
use common::mcp::{Mcp, server_of};
use flottille_window::Shell;
use flottille_window::device::Device;
use flottille_window::link::Connect;
use flottille_window::runs::CommandRow;
use flottille_window::session::SessionPage;
use gpui_design_system::omarchy::Environment;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{Entity, TestAppContext, VisualTestContext, px, size};
use serde_json::{Value, json};

/// How long a link, a launch or a read of the machines may take.
const WAIT: Duration = Duration::from_secs(60);

/// The title of the session the pilot leads on `server`.
const DOCS: &str = "Write the docs";

/// A user whose agents are the fake agent, Claude enabled and signed in (its login file only
/// there, never read), offers looked at often.
fn runner() -> User {
    let user = User::with_fake_agent()
        .with_env("FLOTTILLE_TEST_OFFER_MS", "300")
        .with_env("ANTHROPIC_API_KEY", "")
        .with_env("CLAUDE_CODE_OAUTH_TOKEN", "")
        .with_env("ANTHROPIC_AUTH_TOKEN", "");
    let claude = user.path("home/.claude");
    let user = user.with_env("CLAUDE_CONFIG_DIR", claude.to_str().unwrap());
    user.write_providers("[claude]\nenabled = true\n");
    std::fs::create_dir_all(&claude).unwrap();
    std::fs::write(claude.join(".credentials.json"), "{}").unwrap();
    std::fs::write(user.path("os-release"), "NAME=Test\nID=test\n").unwrap();
    user
}

/// The project `app` of `machine`, its one repository at `work/app` holding a server that says
/// it is ready at once and runs until stopped, the task `web`.
fn register(machine: &Machine) {
    let repo = machine.user.path("work/app");
    machine.user.git_init(&repo);
    let script = repo.join("web.sh");
    std::fs::write(&script, "#!/bin/sh\necho 'web ready'\nexec sleep 300\n").unwrap();
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
    machine.user.git(&repo, &["add", "."]);
    machine
        .user
        .git(&repo, &["commit", "--quiet", "-m", "first"]);
    let text = format!(
        "folder = \"{}\"\nworkspaces_root = \"{}\"\nbranch_prefix = \"\"\n\
         [[repositories]]\npath = \".\"\nbase = [\"main\"]\n\
         [tasks.web]\nline = \"./web.sh\"\nserve = true\nready = {{ line = \"web ready\" }}\n",
        repo.display(),
        machine.user.path("work/app-work").display()
    );
    machine.user.write_project_file("app", &text);
    machine.user.call("project.list", json!({})).unwrap();
}

fn eventually(what: &str, check: impl Fn() -> bool) {
    let deadline = Instant::now() + WAIT;
    while !check() {
        assert!(Instant::now() < deadline, "{what} never happened");
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// A hub, `pc` its first member and `server` a runner paired with it, both with the project
/// `app`, the server's judge allowing; the two linked, `server` offering.
fn pc_and_server() -> (TestHub, Machine, Machine) {
    let server = runner().with_judge(json!([
        {"say": "{\"verdict\": \"allow\", \"reason\": \"It fits the task.\"}"}
    ]));
    let (hub, pc, server) = pc_and_server_on(Machine::of(runner()), server);
    register(&pc);
    register(&server);
    eventually("server offers app", || {
        pc.remote()["machines"].as_array().unwrap().iter().any(|m| {
            m["name"] == "server"
                && m["offers"]["projects"]
                    .as_array()
                    .is_some_and(|projects| projects.iter().any(|p| p["name"] == "app"))
        })
    });
    (hub, pc, server)
}

/// The pilot the user starts in `app` on `pc`, its first turn ended: its id and its MCP session.
fn pilot(pc: &Machine) -> (String, Mcp) {
    let opened = pc.user.received_requests("session/new").len();
    let started = pc
        .user
        .call("agent.run", json!({"project": "app", "message": "hello"}))
        .unwrap();
    let id = started["agent"]["id"].as_str().unwrap().to_owned();
    let (url, authorization) = server_of(&pc.user, opened);
    eventually("the pilot's first turn", || {
        pc.user.call("agent.show", json!({"agent": id})).unwrap()["agent"]["state"] == "idle"
    });
    (id, Mcp::initialize(&url, &authorization))
}

/// The runs of `machine`, as its daemon lists them, those that ended included.
fn runs(machine: &Machine) -> Vec<Value> {
    machine
        .user
        .call("run.list", json!({"ended": true}))
        .unwrap()["commands"]
        .as_array()
        .unwrap()
        .clone()
}

/// The session the pilot leads on `server`, which runs the task `web` there: the run's id.
fn led_serving(server: &Machine, pilot: &Mcp) -> String {
    let opened = server.user.received_requests("session/new").len();
    let answer = pilot.call(
        "agent_launch",
        json!({"kind": "led", "machine": "server", "title": DOCS, "brief": "Write the docs."}),
    );
    assert!(!answer.error, "{}", answer.text);
    eventually("the led session opens on server", || {
        server.user.received_requests("session/new").len() > opened
    });
    let (url, authorization) = server_of(&server.user, opened);
    let led = Mcp::initialize(&url, &authorization);
    let ran = led.call("run", json!({"task": "web"}));
    assert!(!ran.error, "{}", ran.text);
    eventually("web runs on server", || {
        runs(server)
            .iter()
            .any(|run| run["name"] == "web" && run["state"] == "running")
    });
    runs(server)
        .into_iter()
        .find(|run| run["name"] == "web")
        .unwrap()["run"]
        .as_str()
        .unwrap()
        .to_owned()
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
    cx.simulate_resize(size(px(1280.), px(800.)));
    (shell, cx)
}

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

/// The pilot's page, opened on `pc`'s window.
fn open(shell: &Entity<Shell>, pilot: &str, cx: &mut VisualTestContext) -> Entity<SessionPage> {
    let id = pilot.to_owned();
    until(shell, cx, "the pilot known", |cx| {
        common::known(shell, &id, cx)
    });
    common::open_here(shell, pilot, cx);
    until(shell, cx, "the pilot's page with its tree", |cx| {
        shell.read_with(cx, |s, cx| {
            s.main()
                .read(cx)
                .session_page()
                .is_some_and(|page| !page.read(cx).tree().is_empty())
        })
    });
    shell
        .read_with(cx, |s, cx| s.main().read(cx).session_page().cloned())
        .expect("the pilot's page is open")
}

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

/// The window on `pc`, the pilot's page open, its rail listing the run of the session it leads
/// on `server`.
fn listed<'a>(
    pc: &Machine,
    pilot: &str,
    web: &str,
    cx: &'a mut TestAppContext,
) -> (
    Entity<Shell>,
    &'a mut VisualTestContext,
    Entity<SessionPage>,
) {
    let (shell, cx) = window(pc, cx);
    let page = open(&shell, pilot, cx);
    until(
        &shell,
        cx,
        "the pilot's rail lists the run on server",
        |cx| listed_running(&page, cx) == [web.to_owned()],
    );
    settle(cx);
    (shell, cx, page)
}

#[gpui_kit::test]
fn the_pilot_s_rail_lists_the_run_of_a_session_it_leads_on_another_machine(
    cx: &mut TestAppContext,
) {
    let (_hub, pc, server) = pc_and_server();
    let (pilot, mcp) = pilot(&pc);
    let web = led_serving(&server, &mcp);

    let (_shell, cx, _page) = listed(&pc, &pilot, &web, cx);

    assert!(
        drawn(cx, &format!("command-item-{web}")),
        "its row is drawn"
    );
    assert_eq!(
        label(cx, &format!("command-who-{web}")).as_deref(),
        Some(format!("task web · {DOCS}").as_str()),
        "marked with the led session's title"
    );
    assert!(
        drawn(cx, &format!("command-stop-{web}")),
        "a running run has its Stop"
    );
}

#[gpui_kit::test]
fn a_run_that_ends_on_the_other_machine_folds_away_from_the_pilot_s_rail(cx: &mut TestAppContext) {
    let (_hub, pc, server) = pc_and_server();
    let (pilot, mcp) = pilot(&pc);
    let web = led_serving(&server, &mcp);
    let (shell, cx, page) = listed(&pc, &pilot, &web, cx);
    let item = format!("command-item-{web}");
    assert!(drawn(cx, &item));

    server.user.call("run.stop", json!({"run": web})).unwrap();
    until(&shell, cx, "the run ended in the pilot's rail", |cx| {
        listed_ended(&page, cx) == [web.clone()]
    });
    assert!(listed_running(&page, cx).is_empty());
    // Its running row folds away before it is gone, as one of the pilot's machine does.
    assert!(drawn(cx, &item), "the row folds away, not gone at once");
    settle(cx);
    assert!(!drawn(cx, &item), "folded away");
    assert_eq!(label(cx, "rail-runs-ended").as_deref(), Some("1 ended"));
}

#[gpui_kit::test]
fn the_drawer_of_a_run_on_another_machine_shows_its_output_read_there(cx: &mut TestAppContext) {
    let (_hub, pc, server) = pc_and_server();
    let (pilot, mcp) = pilot(&pc);
    let web = led_serving(&server, &mcp);
    let (shell, cx, page) = listed(&pc, &pilot, &web, cx);

    cx.update(|window, cx| window.click(format!("command-item-{web}"), cx));
    until(&shell, cx, "its drawer shows its output", |cx| {
        page.read_with(cx, |page, cx| {
            let panel = page.command_panel().read(cx);
            panel.run() == Some(web.as_str()) && panel.text().contains("web ready")
        })
    });
}

#[gpui_kit::test]
fn stop_in_the_pilot_s_rail_stops_the_run_on_the_other_machine(cx: &mut TestAppContext) {
    let (_hub, pc, server) = pc_and_server();
    let (pilot, mcp) = pilot(&pc);
    let web = led_serving(&server, &mcp);
    let (shell, cx, page) = listed(&pc, &pilot, &web, cx);

    cx.update(|window, cx| window.click(format!("command-stop-{web}"), cx));
    eventually("the run stopped on server", || {
        runs(&server)
            .iter()
            .any(|run| run["run"] == web.as_str() && run["state"] == "stopped")
    });
    until(&shell, cx, "the run ended in the pilot's rail", |cx| {
        listed_ended(&page, cx) == [web.clone()]
    });
    assert!(
        page.read_with(cx, |page, cx| page.commands(cx).read(cx).error().is_none()),
        "nothing refused"
    );
}

#[gpui_kit::test]
fn a_machine_that_is_off_keeps_its_last_known_runs_said_offline(cx: &mut TestAppContext) {
    let (_hub, pc, server) = pc_and_server();
    let (pilot, mcp) = pilot(&pc);
    let web = led_serving(&server, &mcp);
    let (shell, cx, page) = listed(&pc, &pilot, &web, cx);

    assert!(server.user.run(&["daemon", "stop"]).status.success());
    pc.wait_for("server", "offline");
    let who = format!("command-who-{web}");
    until(&shell, cx, "the run says its machine is off", |cx| {
        label(cx, &who).is_some_and(|said| said.contains("server · offline since "))
    });
    assert_eq!(
        listed_running(&page, cx),
        std::slice::from_ref(&web),
        "the last known runs stay listed"
    );
    let said = label(cx, &who).unwrap();
    assert!(said.starts_with(&format!("task web · {DOCS} · ")), "{said}");
}
