//! A browser a child drives on another machine, in the window of its root's machine (#1691,
//! `docs/remote.md`, "Machines are one"): the root's rail lists the child's card, read on the
//! child's machine, as for a child of the same machine. On GPUI's test platform in front of two real
//! daemons, each with its own temporary HOME and XDG folders, fake agents, the fake agent-browser
//! on the child's machine, no keyring, and a hub served in the test on 127.0.0.1. Throwaway
//! repositories. No window opens on a screen, and no browser runs.

use crate::common;
use crate::remote::{Machine, TestHub, pc_and_server_on};

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use common::User;
use common::mcp::{Mcp, server_of};
use flottille_window::Shell;
use flottille_window::browsers::BrowserCard;
use flottille_window::device::Device;
use flottille_window::link::Connect;
use flottille_window::session::SessionPage;
use flottille_window::tree::session_id;
use gpui_design_system::omarchy::Environment;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{Entity, TestAppContext, VisualTestContext, px, size};
use serde_json::{Value, json};

/// How long a link, a launch or a read of the machines may take.
const WAIT: Duration = Duration::from_secs(60);

fn fake_mcp() -> PathBuf {
    let path = Path::new(env!("CARGO_BIN_EXE_flottille")).with_file_name("flottille-fake-mcp");
    assert!(
        path.exists(),
        "{} is missing: `cargo build -p flottille-fake-mcp` first",
        path.display()
    );
    path
}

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

/// The project `app` of `machine`, its one repository at `work/app`.
fn register(machine: &Machine) {
    let text = format!(
        "folder = \"{}\"\nworkspaces_root = \"{}\"\nbranch_prefix = \"\"\n\
         [[repositories]]\npath = \".\"\nbase = [\"main\"]\n",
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

/// The fake agent-browser's script: an invented shop that `open` lands on, and the daemon's own
/// looks (title, address, a picture).
fn script() -> Value {
    json!({
        "server": {"name": "agent-browser", "version": "0.43.0"},
        "instructions": "Open a page, then snapshot it.",
        "tools": [{"name": "agent_browser_open", "description": "Opens a page.",
            "inputSchema": {"type": "object", "properties": {"url": {"type": "string"}}}}],
        "answers": {
            "agent_browser_open": {"text": "opened", "page": {
                "url": "https://shop.example.com/products", "title": "Delivery · Invented shop"}},
            "agent_browser_get_title": {"read": "title"},
            "agent_browser_get_url": {"read": "url"},
            "agent_browser_screenshot": {"shot": true},
        },
    })
}

/// A hub, `pc` with the project `app` on `feat/shop`, and `server` a runner paired with it, `app` registered
/// there with the connection `browser` on the fake agent-browser, its judge allowing; the two
/// linked, `server` offering.
fn pc_and_server() -> (TestHub, Machine, Machine) {
    let server = runner()
        .with_fake_agent_browser(&fake_mcp())
        .with_judge(json!([
            {"say": "{\"verdict\": \"allow\", \"reason\": \"It fits the task.\"}"}
        ]));
    let (hub, pc, server) = pc_and_server_on(Machine::of(runner()), server);
    let repo = pc.user.path("work/app");
    pc.user.git_init(&repo);
    std::fs::write(repo.join("a.txt"), "a\n").unwrap();
    pc.user.git(&repo, &["add", "."]);
    pc.user.git(&repo, &["commit", "--quiet", "-m", "first"]);
    pc.user
        .git(&repo, &["checkout", "--quiet", "-b", "feat/shop"]);
    register(&pc);
    register(&server);
    let user = &server.user;
    user.call(
        "extension.set",
        json!({"name": "connections", "enabled": true}),
    )
    .unwrap();
    let script_file = user.path("browser-script.json");
    std::fs::write(&script_file, script().to_string()).unwrap();
    user.call(
        "connection.add",
        json!({"name": "browser", "about": "A browser for the tests.", "command": [
            user.path("bin/agent-browser"), "--script", script_file,
            "--log", user.path("browser-log.jsonl"), "mcp"]}),
    )
    .unwrap();
    user.call(
        "connection.accept",
        json!({"name": "browser", "actions": {"agent_browser_open": "passes"}}),
    )
    .unwrap();
    eventually("server offers app", || {
        let machines = pc.remote();
        machines["machines"].as_array().unwrap().iter().any(|m| {
            m["name"] == "server"
                && m["offers"]["projects"]
                    .as_array()
                    .is_some_and(|projects| projects.iter().any(|p| p["name"] == "app"))
        })
    });
    (hub, pc, server)
}

/// A session the user starts in `app` on `pc`, in Full: its id and its MCP session.
fn root(pc: &Machine) -> (String, Mcp) {
    let opened = pc.user.received_requests("session/new").len();
    let started = pc
        .user
        .call("agent.run", json!({"project": "app", "message": "hello"}))
        .unwrap();
    let id = started["agent"]["id"].as_str().unwrap().to_owned();
    let (url, authorization) = server_of(&pc.user, opened);
    eventually("the root's first turn", || {
        pc.user.call("agent.show", json!({"agent": id})).unwrap()["agent"]["state"] == "idle"
    });
    pc.user
        .call("agent.mode", json!({"agent": id, "mode": "full"}))
        .unwrap();
    (id, Mcp::initialize(&url, &authorization))
}

/// A child of `pc`'s root launched on `server`: the MCP session of the child there.
fn child_on_server(server: &Machine, mcp: &Mcp) -> Mcp {
    let opened = server.user.received_requests("session/new").len();
    let answer = mcp.call(
        "agent_launch",
        json!({"kind": "child", "machine": "server", "title": "Check the shop",
            "brief": "Check the shop's delivery page."}),
    );
    assert!(!answer.error, "{}", answer.text);
    eventually("the child's session opens on server", || {
        server.user.received_requests("session/new").len() > opened
    });
    let (url, authorization) = server_of(&server.user, opened);
    Mcp::initialize(&url, &authorization)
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

fn page(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> Option<Entity<SessionPage>> {
    shell.read_with(cx, |s, cx| s.main().read(cx).session_page().cloned())
}

fn cards(page: &Entity<SessionPage>, cx: &mut VisualTestContext) -> Vec<BrowserCard> {
    page.read_with(cx, |page, cx| page.browsers(cx).read(cx).cards().to_vec())
}

#[gpui_kit::test]
fn a_child_on_another_machine_shows_its_browser_in_its_root_s_rail(cx: &mut TestAppContext) {
    let (_hub, pc, server) = pc_and_server();
    let (id, mcp) = root(&pc);
    let child = child_on_server(&server, &mcp);
    // The child drives the browser of its own machine.
    let opened = child.call(
        "conn_browser",
        json!({"action": "agent_browser_open",
            "arguments": {"url": "https://shop.example.com/"}}),
    );
    assert!(!opened.error, "{}", opened.text);
    let (shell, cx) = window(&pc, cx);
    until(&shell, cx, "the root is in the tree", |cx| {
        cx.update(|window, _| window.try_find(session_id(&id)).is_some())
    });
    cx.update(|window, cx| window.click(session_id(&id), cx));
    until(&shell, cx, "the root's page shows", |cx| {
        page(&shell, cx).is_some_and(|page| page.read_with(cx, |page, _| page.id() == id))
    });
    let shown = page(&shell, cx).unwrap();
    // Its rail lists the child's browser, read where it runs.
    until(&shell, cx, "the rail has the child's card", |cx| {
        cards(&shown, cx)
            .iter()
            .any(|card| card.via.is_some() && card.title == "Delivery · Invented shop")
    });
    let card = cards(&shown, cx).into_iter().next().unwrap();
    assert_eq!(card.url, "https://shop.example.com/products");
    assert_eq!(card.shown, Some(false));
    assert!(card.picture.is_some());
}
