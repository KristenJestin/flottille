//! The window's side of #1584: Allow on an agent's request to change About you for all machines
//! signs `about.share` with this device's key, with what the card says, then allows the request,
//! as Allow on a launch that needs files signs its shares first. On GPUI's test platform in front
//! of a real daemon with its own temporary HOME and XDG folders, the fake agent and no keyring,
//! a hub served in the test on 127.0.0.1: the window signs with the device key file of its
//! machine's key folder. No window opens on a screen; the people are invented.

use crate::common;
use crate::remote::{Machine, NoKeyring, TestHub, set_up};

use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

use common::User;
use common::mcp::{Mcp, server_of};
use flottille_core::store::Store;
use flottille_link::{DeviceKey, Request};
use flottille_window::Shell;
use flottille_window::device::Device;
use flottille_window::link::{Connect, Sign};
use flottille_window::tree::session_id;
use gpui_design_system::omarchy::Environment;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{ElementId, Entity, TestAppContext, VisualTestContext, px, size};
use serde_json::{Value, json};

const WAIT: Duration = Duration::from_secs(60);
const NOTES: &str = "Backend developer, new to Rust. Answer short and direct.";
const NOTE: &str = "Answer in French.";

fn eventually(what: &str, check: impl Fn() -> bool) {
    let deadline = Instant::now() + WAIT;
    while !check() {
        assert!(Instant::now() < deadline, "{what} never happened");
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// `pc`, the hub's first member, with the fake agent and a project `app`, its About you's notes
/// for all machines `NOTES`.
fn pc() -> (TestHub, Machine) {
    let hub = TestHub::new();
    let pc = Machine::of(User::with_fake_agent());
    set_up(&hub, &pc);
    let folder = pc.user.path("work/app");
    pc.user.git_init(&folder);
    std::fs::write(folder.join("README.md"), "app\n").unwrap();
    pc.user.git(&folder, &["add", "."]);
    pc.user.git(&folder, &["commit", "--quiet", "-m", "start"]);
    pc.user
        .call("project.add", json!({"folder": folder, "name": "app"}))
        .unwrap();
    let request = Request::sign(
        &pc.device(),
        "before",
        "pc",
        "about.share",
        &json!({"notes": NOTES}),
        SystemTime::now(),
    )
    .unwrap();
    let answer = pc.raw(&serde_json::to_string(&request).unwrap());
    assert!(answer["error"].is_null(), "{answer}");
    (hub, pc)
}

/// A session of the user's in `app` whose agent proposes `NOTE` for all machines: its id and the
/// request's number.
fn proposed(pc: &Machine) -> (String, u64) {
    let opened = pc.user.received_requests("session/new").len();
    let started = pc
        .user
        .call("agent.run", json!({"project": "app", "message": "hello"}))
        .unwrap();
    let id = started["agent"]["id"].as_str().unwrap().to_owned();
    let (url, authorization) = server_of(&pc.user, opened);
    let mcp = Mcp::initialize(&url, &authorization);
    let answer = mcp.call(
        "project",
        json!({"action": "set_about", "notes": NOTE, "all": true}),
    );
    assert!(!answer.error, "{}", answer.text);
    let number = answer
        .text
        .strip_prefix("Waiting for the user's approval, request #")
        .unwrap_or_else(|| panic!("not held: {}", answer.text))
        .split('.')
        .next()
        .unwrap()
        .parse()
        .unwrap();
    (id, number)
}

fn about(machine: &Machine) -> Value {
    machine.user.call("about.show", json!({})).unwrap()
}

fn answer_of(machine: &Machine, number: u64) -> Option<String> {
    let store = Store::open_read_only(&machine.user.path("state/flottille/flottille.db")).ok()?;
    let delivery = store.delivery(&format!("approval-{number}")).ok()??;
    Some(delivery.body)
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
    shell.update(cx, |s, _| s.sign_with(signing(machine)));
    (shell, cx)
}

/// How the window signs, as its device would: with the device key file of `machine`'s key folder.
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

fn step(shell: &Entity<Shell>, cx: &mut VisualTestContext) {
    shell.update_in(cx, |shell, window, cx| shell.poll(window, cx));
    common::unfold_pilots(shell, cx);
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

fn id(name: String) -> ElementId {
    ElementId::Name(name.into())
}

fn present(cx: &mut VisualTestContext, name: String) -> bool {
    cx.update(|window, _| window.try_find(id(name)).is_some())
}

/// The page of the session `agent` open, its request `number`'s card shown.
fn card(shell: &Entity<Shell>, agent: &str, number: u64, cx: &mut VisualTestContext) {
    until(shell, cx, "the session is in the tree", |cx| {
        cx.update(|window, _| window.try_find(session_id(agent)).is_some())
    });
    cx.update(|window, cx| window.click(session_id(agent), cx));
    until(shell, cx, "the card is shown", |cx| {
        present(cx, format!("allow-{number}"))
    });
    // The card unfolds, then is scrolled to its buttons, as the user scrolls to them.
    for _ in 0..40 {
        step(shell, cx);
    }
    let allow = cx.update(|window, _| window.find(id(format!("allow-{number}"))).bounds());
    let over = gpui_kit::point(allow.center().x, px(760.));
    for _ in 0..4 {
        cx.simulate_event(gpui_kit::ScrollWheelEvent {
            position: over,
            delta: gpui_kit::ScrollDelta::Pixels(gpui_kit::point(px(0.), px(-400.))),
            ..Default::default()
        });
        step(shell, cx);
    }
    until(shell, cx, "the card's buttons are visible", |cx| {
        cx.update(|window, _| {
            window.find(id(format!("allow-{number}"))).visible()
                && window.find(id(format!("deny-{number}"))).visible()
        })
    });
}

#[gpui_kit::test]
fn allow_on_a_note_for_all_machines_signs_it_then_allows_it(cx: &mut TestAppContext) {
    let (_hub, pc) = pc();
    let (agent, number) = proposed(&pc);
    let (shell, cx) = window(&pc, cx);
    card(&shell, &agent, number, cx);

    cx.update(|window, cx| window.click(id(format!("allow-{number}")), cx));
    until(&shell, cx, "the card leaves", |cx| {
        !present(cx, format!("allow-{number}"))
    });

    eventually("the call's answer", || answer_of(&pc, number).is_some());
    let body = answer_of(&pc, number).unwrap();
    assert!(body.contains("Saved for all machines."), "{body}");
    assert_eq!(about(&pc)["all"]["notes"], NOTE);
    assert!(!pc.user.path("config/flottille/about.toml").exists());
}

#[gpui_kit::test]
fn deny_on_a_note_for_all_machines_signs_nothing(cx: &mut TestAppContext) {
    let (_hub, pc) = pc();
    let (agent, number) = proposed(&pc);
    let (shell, cx) = window(&pc, cx);
    card(&shell, &agent, number, cx);

    cx.update(|window, cx| window.click(id(format!("deny-{number}")), cx));
    eventually("the call's answer", || answer_of(&pc, number).is_some());
    let body = answer_of(&pc, number).unwrap();
    assert!(body.contains("was refused by the user"), "{body}");
    assert_eq!(about(&pc)["all"]["notes"], NOTES);
}
