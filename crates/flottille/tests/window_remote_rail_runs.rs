//! A pilot's rail lists the runs of a session it leads on another machine (#1907, "Machines are
//! one"): read on that machine, as the session's own page reads them, with the same rows, labels
//! and drawer as a led session of the pilot's machine (#1887). On GPUI's test platform in front of
//! two real daemons, each with its own temporary HOME and XDG folders, fake agents and no keyring,
//! and a hub served in the test on 127.0.0.1. Throwaway repositories. No window opens on a screen.

use crate::common;
use crate::remote::{Machine, NoKeyring, TestHub, pc_and_server_on};

use std::net::TcpListener;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

use common::User;
use common::mcp::{Mcp, server_of};
use flottille_link::{DeviceKey, Request};
use flottille_window::Shell;
use flottille_window::device::Device;
use flottille_window::link::{Connect, Sign};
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

/// The repository of `app` on `machine`, at `work/app`: a server that says it is ready at once
/// and runs until stopped, and a program that writes a line five times a second.
fn make_app(machine: &Machine) {
    let repo = machine.user.path("work/app");
    machine.user.git_init(&repo);
    for (name, text) in [
        ("web.sh", "#!/bin/sh\necho 'web ready'\nexec sleep 300\n"),
        (
            "ticker.sh",
            "#!/bin/sh\ni=0\nwhile true; do i=$((i+1)); echo \"tick $i\"; sleep 0.2; done\n",
        ),
    ] {
        let script = repo.join(name);
        std::fs::write(&script, text).unwrap();
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    machine.user.git(&repo, &["add", "."]);
    machine
        .user
        .git(&repo, &["commit", "--quiet", "-m", "first"]);
}

/// `pc`'s repository of `app`, cloned where `server`'s is to be: a launch finds the project it
/// runs in by a root commit in common (`travelled::recognise`), which two commits of one content
/// share only when both fell in the same second.
fn clone_app(pc: &Machine, server: &Machine) {
    let repo = server.user.path("work/app");
    let from = pc.user.path("work/app");
    server.user.git(
        &server.user.path(""),
        &[
            "clone",
            "--quiet",
            from.to_str().unwrap(),
            repo.to_str().unwrap(),
        ],
    );
    server.user.git(&repo, &["remote", "remove", "origin"]);
}

/// The project `app` of `machine`, its one repository at `work/app`, its tasks `web` (the server)
/// and `ticker` (the program that writes).
fn register(machine: &Machine) {
    let text = format!(
        "folder = \"{}\"\nworkspaces_root = \"{}\"\nbranch_prefix = \"\"\n\
         [[repositories]]\npath = \".\"\nbase = [\"main\"]\n\
         [tasks.web]\nline = \"./web.sh\"\nserve = true\nready = {{ line = \"web ready\" }}\n\
         [tasks.ticker]\nline = \"./ticker.sh\"\n",
        machine.user.path("work/app").display(),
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
    let server = runner();
    // Asked to keep talking, the led session says a line twenty times a second for 15 s.
    let talk: Vec<Value> = (0..300)
        .flat_map(|at| [json!({"say": format!("line {at}. ")}), json!({"wait": 50})])
        .collect();
    server.fake_script(json!({"turns": [{"when": "keep talking", "do": talk}]}));
    let server = server.with_judge(json!([
        {"say": "{\"verdict\": \"allow\", \"reason\": \"It fits the task.\"}"}
    ]));
    let (hub, pc, server) = pc_and_server_on(Machine::of(runner()), server);
    make_app(&pc);
    clone_app(&pc, &server);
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
    led_running(server, pilot, "web").1
}

/// The session the pilot leads on `server`, which runs `task` there: its id and the run's.
fn led_running(server: &Machine, pilot: &Mcp, task: &str) -> (String, String) {
    let opened = server.user.received_requests("session/new").len();
    let answer = pilot.call(
        "agent_launch",
        json!({"kind": "led", "machine": "server", "title": DOCS, "brief": "Write the docs."}),
    );
    assert!(!answer.error, "{}", answer.text);
    let at = answer
        .text
        .find("(agent ")
        .unwrap_or_else(|| panic!("no agent in {}", answer.text));
    let led = answer.text[at + 7..at + 19].to_owned();
    eventually("the led session opens on server", || {
        server.user.received_requests("session/new").len() > opened
    });
    let (url, authorization) = server_of(&server.user, opened);
    let mcp = Mcp::initialize(&url, &authorization);
    let ran = mcp.call("run", json!({"task": task}));
    assert!(!ran.error, "{}", ran.text);
    eventually(&format!("{task} runs on server"), || {
        runs(server)
            .iter()
            .any(|run| run["name"] == task && run["state"] == "running")
    });
    let run = runs(server)
        .into_iter()
        .find(|run| run["name"] == task)
        .unwrap()["run"]
        .as_str()
        .unwrap()
        .to_owned();
    (led, run)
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

/// The conversation of the session the pilot leads on `server`, shown in the pilot's page: the led
/// session, and the page.
fn conversation_there<'a>(
    (pc, server): (&Machine, &Machine),
    cx: &'a mut TestAppContext,
) -> (
    String,
    Entity<Shell>,
    &'a mut VisualTestContext,
    Entity<SessionPage>,
) {
    let (pilot, mcp) = pilot(pc);
    let (led, web) = led_running(server, &mcp, "web");
    let (shell, cx, page) = listed(pc, &pilot, &web, cx);
    let row = format!("rail-remote-{led}-row");
    until(&shell, cx, "the led session's row", |cx| drawn(cx, &row));
    cx.update(|window, cx| window.click(row.clone(), cx));
    until(&shell, cx, "its conversation in the pilot's page", |cx| {
        page.read_with(cx, |page, _| {
            page.aside().is_some_and(|launch| launch.agent == led)
        })
    });
    (led, shell, cx, page)
}

/// #2445: the folder a `cd` names is one of the machine of the session, and the block runs there.
#[gpui_kit::test]
fn a_cd_on_the_first_line_is_where_the_block_runs(cx: &mut TestAppContext) {
    let (_hub, pc, server) = pc_and_server();
    let there = server.user.path("home/only-there");
    std::fs::create_dir_all(&there).unwrap();
    let (led, shell, cx, page) = conversation_there((&pc, &server), cx);

    page.update_in(cx, |page, window, cx| {
        page.ask_run_line("cd ~/only-there\npwd\necho done".into(), window, cx)
    });
    until(&shell, cx, "what it would run, read on server", |cx| {
        drawn(cx, "run-line-place")
    });
    settle(cx);
    let place = label(cx, "run-line-place").unwrap();
    assert!(
        place.starts_with("On server, in the folder ~/only-there."),
        "{place}"
    );
    cx.update(|window, cx| window.click("run-line-action", cx));

    let ran = || {
        runs(&server)
            .into_iter()
            .find(|run| run["line"] == "pwd && echo done")
    };
    until(&shell, cx, "it ran on server", |_| {
        ran().is_some_and(|run| run["state"] == "exited")
    });
    let run = ran().unwrap();
    assert_eq!(run["agent"], led.as_str(), "{run}");
    let there = there.canonicalize().unwrap();
    assert_eq!(run["folder"], there.to_str().unwrap(), "{run}");
    assert_eq!(run["exit_code"], 0, "{run}");
    assert!(runs(&pc).is_empty(), "nothing ran on the machine in front");
}

/// #2140: a command of a message of a session on another machine runs on that machine, through the
/// same path, and is in the runs of that session.
#[gpui_kit::test]
fn a_command_of_a_message_runs_on_the_machine_of_its_session(cx: &mut TestAppContext) {
    let (_hub, pc, server) = pc_and_server();
    let (led, shell, cx, page) = conversation_there((&pc, &server), cx);

    page.update_in(cx, |page, window, cx| {
        page.ask_run_line("echo from the message".into(), window, cx)
    });
    until(&shell, cx, "what it would run, read on server", |cx| {
        drawn(cx, "run-line-place")
    });
    settle(cx);
    let place = label(cx, "run-line-place").unwrap();
    assert!(place.starts_with("On server, in "), "{place}");
    assert!(place.contains(" of app (/"), "{place}");
    cx.update(|window, cx| window.click("run-line-action", cx));
    // A success leaves after a few seconds: looked at first.
    until(&shell, cx, "its end said in a toast", |cx| {
        shell.read_with(cx, |shell, cx| {
            let toasts = shell.toasts().read(cx);
            toasts
                .toasts()
                .any(|toast| toast.title() == "The command ended")
        })
    });

    let ran = || {
        runs(&server)
            .into_iter()
            .find(|run| run["line"] == "echo from the message")
    };
    until(&shell, cx, "it ran on server", |_| {
        ran().is_some_and(|run| run["state"] == "exited")
    });
    let run = ran().unwrap();
    assert_eq!(run["agent"], led.as_str(), "{run}");
    assert_eq!(run["by_user"], true, "{run}");
    assert!(
        runs(&pc).is_empty(),
        "nothing ran on the machine in front: {:?}",
        runs(&pc)
    );
    let id = run["run"].as_str().unwrap().to_owned();
    // The agent there is woken by its end.
    let told = format!("The user ran `echo from the message` (run {id})");
    until(&shell, cx, "its agent on server is told", |_| {
        let prompts = server.user.received_requests("session/prompt");
        prompts.iter().any(|request| {
            let text = request["params"]["prompt"][0]["text"].as_str();
            text.is_some_and(|text| text.contains(&told))
        })
    });
    until(&shell, cx, "it is in the pilot's rail", |cx| {
        listed_ended(&page, cx).contains(&id)
    });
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

/// The last line of `run` as the pilot's rail holds it.
fn last_line(page: &Entity<SessionPage>, run: &str, cx: &mut VisualTestContext) -> String {
    page.read_with(cx, |page, cx| {
        page.commands(cx)
            .read(cx)
            .rows()
            .iter()
            .find(|row| row.run == run)
            .map(|row| row.last_line.clone())
            .unwrap_or_default()
    })
}

#[gpui_kit::test]
fn a_run_on_another_machine_keeps_moving_while_its_session_talks(cx: &mut TestAppContext) {
    let (_hub, pc, server) = pc_and_server();
    let (pilot, mcp) = pilot(&pc);
    let (led, ticker) = led_running(&server, &mcp, "ticker");
    let (shell, cx) = window(&pc, cx);
    let page = open(&shell, &pilot, cx);
    until(&shell, cx, "the pilot's rail lists the ticker", |cx| {
        listed_running(&page, cx) == [ticker.clone()]
    });
    let talking = || {
        server
            .user
            .call("agent.show", json!({"agent": led}))
            .unwrap()["agent"]["state"]
            == "working"
    };
    eventually("the led session is between turns", || !talking());
    server
        .user
        .call(
            "agent.send",
            json!({"agent": led, "message": "keep talking"}),
        )
        .unwrap();
    eventually("the led session talks", talking);
    cx.update(|window, cx| window.click(format!("command-item-{ticker}"), cx));
    let drawer = |cx: &mut VisualTestContext| {
        page.read_with(cx, |page, cx| page.command_panel().read(cx).text())
    };

    // While it talks, the row's last line and the open drawer move on, one read a second.
    let mut lines = std::collections::HashSet::new();
    let mut outputs = std::collections::HashSet::new();
    let deadline = Instant::now() + Duration::from_secs(6);
    while Instant::now() < deadline {
        until(&shell, cx, "a frame", |_| true);
        lines.insert(last_line(&page, &ticker, cx));
        outputs.insert(drawer(cx));
        std::thread::sleep(Duration::from_millis(100));
    }
    assert!(talking(), "it talked all along");
    assert!(
        lines.len() >= 3,
        "the row's last line stood still: {lines:?}"
    );
    assert!(
        outputs.len() >= 3,
        "the drawer stood still: {} outputs",
        outputs.len()
    );
}

#[gpui_kit::test]
fn the_drawer_of_a_run_closes_when_its_session_on_another_machine_leaves(cx: &mut TestAppContext) {
    let (_hub, pc, server) = pc_and_server();
    let (pilot, mcp) = pilot(&pc);
    let (led, web) = led_running(&server, &mcp, "web");
    let (shell, cx, page) = listed(&pc, &pilot, &web, cx);
    cx.update(|window, cx| window.click(format!("command-item-{web}"), cx));
    until(&shell, cx, "its drawer is open", |cx| {
        page.read_with(cx, |page, cx| {
            page.command_panel().read(cx).run() == Some(web.as_str())
        })
    });

    server
        .user
        .call("agent.stop", json!({"agent": led}))
        .unwrap();
    until(&shell, cx, "its drawer closed with its session", |cx| {
        page.read_with(cx, |page, cx| page.command_panel().read(cx).run().is_none())
    });
    assert!(listed_running(&page, cx).is_empty(), "its runs left too");
}

/// Signs with the device key the clients of `machine` keep, as the binary's window does: a
/// tunnel is asked by the user's own device.
fn signing(machine: &Machine) -> Sign {
    let folder = machine.folder();
    Arc::new(move |target, request| {
        let key = DeviceKey::load(&NoKeyring, &folder)
            .map_err(|error| std::io::Error::other(error.to_string()))?
            .ok_or_else(|| std::io::Error::other("no device key"))?;
        let signed = Request::sign(
            &key,
            &request.id,
            target,
            &request.method,
            &request.params,
            SystemTime::now(),
        )
        .map_err(|error| std::io::Error::other(error.to_string()))?;
        serde_json::to_value(signed).map_err(std::io::Error::other)
    })
}

fn toasts(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> Vec<String> {
    shell.read_with(cx, |s, cx| {
        s.toasts()
            .read(cx)
            .toasts()
            .map(|toast| toast.title().to_owned())
            .collect()
    })
}

/// A port nothing listens on now.
fn free_port() -> u16 {
    TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port()
}

#[gpui_kit::test]
fn the_address_of_a_run_on_another_machine_opens_through_a_tunnel_to_it(cx: &mut TestAppContext) {
    let (_hub, pc, server) = pc_and_server();
    let (pilot, mcp) = pilot(&pc);
    // A dev server of the server's that says where it answers: a localhost of that machine.
    let port = free_port();
    let url = format!("http://127.0.0.1:{port}");
    server
        .user
        .call(
            "task.add",
            json!({"project": "app", "name": "site", "check": true, "url": url,
                "line": format!("{} --listen {port}", common::fake_server().display())}),
        )
        .unwrap();
    let (_, site) = led_running(&server, &mcp, "site");
    eventually("the dev server listens", || {
        server
            .user
            .call("run.output", json!({"run": site}))
            .unwrap()["output"]
            .as_str()
            .is_some_and(|text| text.contains("listening on"))
    });
    let (shell, cx) = window(&pc, cx);
    cx.simulate_resize(size(px(1280.), px(2400.)));
    let opened: Arc<std::sync::Mutex<Vec<PathBuf>>> = Arc::default();
    let given = opened.clone();
    shell.update(cx, |s, _| {
        s.sign_with(signing(&pc));
        s.set_opener(Arc::new(move |path: &Path| {
            given.lock().unwrap().push(path.to_owned())
        }))
    });
    let page = open(&shell, &pilot, cx);
    let link = format!("command-link-{site}");
    until(
        &shell,
        cx,
        "the pilot's rail shows the run's address",
        |cx| listed_running(&page, cx) == [site.clone()] && drawn(cx, &link),
    );
    settle(cx);

    cx.update(|window, cx| window.click(link.clone(), cx));
    let deadline = Instant::now() + WAIT;
    while opened.lock().unwrap().is_empty() {
        let said = toasts(&shell, cx);
        assert!(Instant::now() < deadline, "nothing opened: {said:?}");
        until(&shell, cx, "a frame", |_| true);
        std::thread::sleep(Duration::from_millis(25));
    }
    // Not this machine's port of that number: a tunnel to the server's, opened locally.
    let tunnels = pc.user.call("tunnel.list", json!({})).unwrap()["tunnels"]
        .as_array()
        .unwrap()
        .clone();
    assert_eq!(tunnels.len(), 1, "{tunnels:?}");
    assert_eq!(tunnels[0]["machine"], "server");
    assert_eq!(tunnels[0]["port"], port);
    let local = tunnels[0]["local_port"].as_u64().unwrap();
    assert_eq!(
        *opened.lock().unwrap(),
        [PathBuf::from(format!("http://localhost:{local}"))]
    );
}
