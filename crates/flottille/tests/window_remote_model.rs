//! The model and effort of a session on another machine, changed from this window (#1784,
//! `docs/remote.md`, "Machines are one"): its picker offers what the session's own machine offers,
//! read there, and the change is made there, as on one machine; while that machine is off, the
//! picker is held as every control of an off machine's page and says why. On GPUI's test platform
//! in front of two real daemons, each with its own temporary HOME and XDG folders, its own fake
//! agent and no keyring, and a hub served in the test on 127.0.0.1. Throwaway repositories. No
//! window opens on a screen.

use crate::common;
use crate::remote::{Machine, TestHub, pc_and_server_on};

use std::sync::Arc;
use std::time::{Duration, Instant};

use common::User;
use flottille_window::Shell;
use flottille_window::device::Device;
use flottille_window::link::Connect;
use flottille_window::model::elsewhere_id;
use flottille_window::tree::session_id;
use gpui_design_system::omarchy::Environment;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{Entity, TestAppContext, VisualTestContext, px, size};
use serde_json::{Value, json};

/// How long a link, a session or a read of the machines may take.
const WAIT: Duration = Duration::from_secs(60);

/// A machine whose fake agent offers `models`: each machine its own.
fn offering(models: [&str; 2]) -> User {
    let user = User::with_fake_agent();
    user.fake_script(json!({"models": models, "efforts": ["low", "high"]}));
    std::fs::write(user.path("os-release"), "NAME=Test\nID=test\n").unwrap();
    user
}

/// The project `app` on `machine`, over a throwaway repository.
fn add_app(machine: &Machine) {
    let user = &machine.user;
    let folder = user.path("work/app");
    user.git_init(&folder);
    std::fs::write(folder.join("README.md"), "app\n").unwrap();
    user.git(&folder, &["add", "README.md"]);
    user.git(&folder, &["commit", "--quiet", "-m", "start"]);
    user.git(
        &folder,
        &[
            "remote",
            "add",
            "origin",
            "https://git.example/acme/app.git",
        ],
    );
    user.call("project.add", json!({"folder": folder, "name": "app"}))
        .unwrap();
}

/// `pc`, whose agent offers `here-small` and `here-large`, and `server`, a runner whose agent
/// offers `there-small` and `there-large`, the two linked, each with `app`.
fn pc_and_server() -> (TestHub, Machine, Machine) {
    let (hub, pc, server) = pc_and_server_on(
        Machine::of(offering(["here-small", "here-large"])),
        offering(["there-small", "there-large"]),
    );
    add_app(&pc);
    add_app(&server);
    (hub, pc, server)
}

fn eventually(what: &str, check: impl Fn() -> bool) {
    let deadline = Instant::now() + WAIT;
    while !check() {
        assert!(Instant::now() < deadline, "{what} never happened");
        std::thread::sleep(Duration::from_millis(100));
    }
}

fn shown(machine: &Machine, agent: &str) -> Value {
    machine
        .user
        .call("agent.show", json!({"agent": agent}))
        .map(|shown| shown["agent"].clone())
        .unwrap_or_default()
}

/// A session the user starts in `app` on `machine`, its first turn ended: its id there. Its
/// machine learned the models its agent offers.
fn session(machine: &Machine, message: &str) -> String {
    let started = machine
        .user
        .call("agent.run", json!({"project": "app", "message": message}))
        .unwrap();
    let id = started["agent"]["id"].as_str().unwrap().to_owned();
    eventually("the first turn ends", || {
        shown(machine, &id)["state"] == "idle"
    });
    id
}

fn on(machine: &Machine) {
    machine.user.status();
}

fn off(machine: &Machine) {
    let stopped = machine.user.run(&["daemon", "stop"]);
    assert!(stopped.status.success(), "{}", machine.log());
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
    cx.simulate_resize(size(px(1440.), px(800.)));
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
    let deadline = Instant::now() + WAIT;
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

fn has(cx: &mut VisualTestContext, id: impl Into<gpui_kit::ElementId>) -> bool {
    let id = id.into();
    cx.update(|window, _| window.try_find(id).is_some())
}

fn label(cx: &mut VisualTestContext, id: impl Into<gpui_kit::ElementId>) -> Option<String> {
    let id = id.into();
    cx.update(|window, _| {
        window
            .try_find(id)
            .and_then(|found| found.label().map(str::to_owned))
    })
}

/// The window of `pc` on the page of `server`'s session `there`, opened from its row.
fn open_there<'a>(
    pc: &Machine,
    there: &str,
    cx: &'a mut TestAppContext,
) -> (Entity<Shell>, &'a mut VisualTestContext) {
    let row = elsewhere_id("server", there);
    let (shell, cx) = window(pc, cx);
    until(&shell, cx, "the row of the session on server", |cx| {
        has(cx, session_id(&row))
    });
    settle(&shell, cx);
    cx.update(|window, cx| window.click(session_id(&row), cx));
    until(&shell, cx, "the session's page opens", |cx| {
        shell.read_with(cx, |s, cx| {
            s.main()
                .read(cx)
                .session_page()
                .is_some_and(|page| page.read(cx).id() == there)
        })
    });
    (shell, cx)
}

/// The ids of the models the open picker's menu offers.
fn offered(cx: &mut VisualTestContext, models: &[&str]) -> Vec<String> {
    models
        .iter()
        .filter(|model| has(cx, format!("session-agent-picker-model-claude-{model}")))
        .map(|model| (*model).to_owned())
        .collect()
}

fn open_menu(shell: &Entity<Shell>, cx: &mut VisualTestContext) {
    until(shell, cx, "the session's picker is drawn", |cx| {
        has(cx, "session-agent-picker")
    });
    settle(shell, cx);
    cx.update(|window, cx| window.click("session-agent-picker", cx));
    settle(shell, cx);
}

#[gpui_kit::test]
fn the_model_of_a_session_on_another_machine_can_be_changed_from_this_window(
    cx: &mut TestAppContext,
) {
    let (_hub, pc, server) = pc_and_server();
    let there = session(&server, "Ship the server part");
    let (shell, cx) = open_there(&pc, &there, cx);

    open_menu(&shell, cx);
    let choice = "session-agent-picker-model-claude-there-large";
    until(&shell, cx, "the server's models are offered", |cx| {
        has(cx, choice)
    });
    cx.update(|window, cx| window.click(choice, cx));
    settle(&shell, cx);

    // Made on the session's machine, as on one machine.
    eventually("the model is set on the server's agent", || {
        shown(&server, &there)["taken"]["model"] == "there-large"
    });
    until(&shell, cx, "the picker says the new model", |cx| {
        label(cx, "session-agent-picker").is_some_and(|said| said.contains("there-large"))
    });
}

#[gpui_kit::test]
fn the_picker_offers_the_other_machine_s_models_not_this_machine_s(cx: &mut TestAppContext) {
    let (_hub, pc, server) = pc_and_server();
    // Each machine learned its own agent's models.
    session(&pc, "Fix the pc part");
    let there = session(&server, "Ship the server part");
    let (shell, cx) = open_there(&pc, &there, cx);

    open_menu(&shell, cx);
    let all = ["here-small", "here-large", "there-small", "there-large"];
    until(&shell, cx, "the server's models are offered", |cx| {
        offered(cx, &all)
            .iter()
            .any(|model| model.starts_with("there-"))
    });
    assert_eq!(offered(cx, &all), ["there-small", "there-large"]);

    // This machine's providers, read again while the server's session is shown, stay this
    // machine's: the server's page keeps the server's.
    let listed = pc.user.call("provider.list", json!({})).unwrap();
    let enabled = listed["providers"]
        .as_array()
        .unwrap()
        .iter()
        .any(|provider| provider["name"] == "opencode" && provider["enabled"] == true);
    let method = if enabled {
        "provider.disable"
    } else {
        "provider.enable"
    };
    pc.user.call(method, json!({"name": "opencode"})).unwrap();
    let read = Instant::now();
    while read.elapsed() < Duration::from_secs(3) {
        step(&shell, cx);
        std::thread::sleep(Duration::from_millis(25));
    }
    assert_eq!(offered(cx, &all), ["there-small", "there-large"]);
}

/// What the toasts say: their titles and second lines.
fn toasts(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> Vec<(String, String)> {
    shell.read_with(cx, |s, cx| {
        s.toasts()
            .read(cx)
            .toasts()
            .map(|toast| {
                (
                    toast.title().to_owned(),
                    toast.second_line().unwrap_or_default().to_owned(),
                )
            })
            .collect()
    })
}

/// `pc` keeps `there`, of `server`, and its ghost: its page opens while `server` is off.
fn kept_on_pc(pc: &Machine, there: &str) {
    eventually("pc keeps server's session and its ghost", || {
        pc.user
            .call(
                "remote.ghost",
                json!({"machine": "server", "session": there}),
            )
            .is_ok_and(|kept| kept["events"].to_string().contains("Ship the server part"))
    });
}

/// `server` back, its session's picker offers its models again and a pick is made there.
fn picks_again(
    shell: &Entity<Shell>,
    server: &Machine,
    there: &str,
    model: &str,
    cx: &mut VisualTestContext,
) {
    until(shell, cx, "the picker is no longer held", |cx| {
        !has(cx, "session-agent-held")
    });
    open_menu(shell, cx);
    let choice = format!("session-agent-picker-model-claude-{model}");
    until(shell, cx, "the server's models are offered again", |cx| {
        has(cx, choice.clone())
    });
    cx.update(|window, cx| window.click(choice.clone(), cx));
    settle(shell, cx);
    // Made there: taken, or held for the next turn by a session its machine resumes.
    eventually("the server's agent has the model", || {
        let agent = shown(server, there);
        agent["taken"]["model"] == model || agent["pending"]["model"] == model
    });
}

#[gpui_kit::test]
fn a_session_on_a_machine_that_is_off_says_why_its_model_cannot_be_changed(
    cx: &mut TestAppContext,
) {
    let (_hub, pc, server) = pc_and_server();
    let there = session(&server, "Ship the server part");
    kept_on_pc(&pc, &there);
    // Opened while the server is on: its picker is drawn.
    let (shell, cx) = open_there(&pc, &there, cx);
    until(&shell, cx, "the session's picker is drawn", |cx| {
        has(cx, "session-agent-picker")
    });

    off(&server);
    pc.wait_for("server", "offline");
    // Held as every control of a page of a machine that is off, saying why.
    until(
        &shell,
        cx,
        "the model says why it cannot be changed",
        |cx| {
            label(cx, "session-agent-held").is_some_and(|said| {
                said.starts_with("server is offline since ")
                    && said.ends_with(": its model can be changed once it is back")
            })
        },
    );
    assert!(has(cx, "session-agent-picker"), "the picker is still drawn");
    // Hovered, it says why in its tooltip.
    cx.update(|window, cx| window.hover("reply-model", cx));
    settle(&shell, cx);
    assert!(
        label(cx, "reply-model-tooltip")
            .is_some_and(|said| said.ends_with(": its model can be changed once it is back")),
        "{:?}",
        label(cx, "reply-model-tooltip")
    );
    // A click on the picker itself opens no menu and says why.
    cx.update(|window, cx| window.click("session-agent-picker", cx));
    settle(&shell, cx);
    assert!(!has(cx, "session-agent-picker-menu"), "the menu opened");
    let said = toasts(&shell, cx);
    assert!(
        said.iter()
            .any(|(title, detail)| title == "The model cannot be changed"
                && detail.starts_with("server is offline since ")),
        "{said:?}"
    );

    // Back, the picker works again.
    on(&server);
    pc.wait_for("server", "online");
    picks_again(&shell, &server, &there, "there-large", cx);
}

#[gpui_kit::test]
fn a_session_first_opened_while_its_machine_is_off_gets_its_picker_once_it_is_back(
    cx: &mut TestAppContext,
) {
    let (_hub, pc, server) = pc_and_server();
    let there = session(&server, "Ship the server part");
    kept_on_pc(&pc, &there);
    off(&server);
    pc.wait_for("server", "offline");

    let (shell, cx) = open_there(&pc, &there, cx);
    until(&shell, cx, "the model is held", |cx| {
        has(cx, "session-agent-held")
    });
    assert!(!has(cx, "session-agent-picker"), "no providers were read");

    on(&server);
    pc.wait_for("server", "online");
    picks_again(&shell, &server, &there, "there-large", cx);
}
