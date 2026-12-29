//! A browser a child drives on another machine, in the window of its root's machine (#1691,
//! #1716, `docs/remote.md`, "Machines are one"): the root's rail lists the child's card, read on
//! the child's machine, and the root's sidebar row lights its globe, as for a child of the same
//! machine. On GPUI's test platform in front of two real
//! daemons, each with its own temporary HOME and XDG folders, fake agents, the fake Playwright MCP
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
use flottille_window::tree::{session_browsers_id, session_id};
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

/// The actions of the fake Playwright MCP the agents use, each passed.
const ACTIONS: [&str; 3] = ["browser_navigate", "browser_close", "browser_tabs"];

/// The fake Playwright MCP's script: an invented shop that a navigation lands on, the close, and
/// the daemon's own looks (the tabs, a picture).
fn script() -> Value {
    let tools = ACTIONS.map(|name| {
        json!({"name": name, "description": format!("{name} of the browser."),
            "inputSchema": {"type": "object", "properties": {"url": {"type": "string"},
                "action": {"type": "string"}}}})
    });
    json!({
        "server": {"name": "Playwright", "version": "1.66.0-alpha-2026-11-18"},
        "instructions": "Navigate, then snapshot.",
        "tools": tools,
        "pages": {"https://shop.example.com/": {"title": "Delivery · Invented shop",
            "lands_on": "https://shop.example.com/products"},
            "https://shop.example.com/help": {"title": "Help · Invented shop"}},
        // Its live view: the page sends sixty frames a second, for a second.
        "live": {"burst": 60},
    })
}

/// The connections `browser` and `browser2` of `machine`, two browsers on its fake Playwright
/// MCP, their actions passed.
fn add_browser(machine: &Machine) {
    let user = &machine.user;
    user.call(
        "extension.set",
        json!({"name": "connections", "enabled": true}),
    )
    .unwrap();
    for name in ["browser", "browser2"] {
        std::fs::write(
            user.path(&format!("{name}-script.json")),
            script().to_string(),
        )
        .unwrap();
        user.call(
            "connection.add",
            json!({"name": name, "about": "A browser for the tests.",
                "command": ["playwright-mcp"]}),
        )
        .unwrap();
        let passed: serde_json::Map<String, Value> = ACTIONS
            .iter()
            .map(|action| ((*action).to_owned(), json!("passes")))
            .collect();
        user.call(
            "connection.accept",
            json!({"name": name, "actions": passed}),
        )
        .unwrap();
    }
}

/// The agent opens a page in its second browser, the connection `browser2`'s.
fn second_browser(mcp: &Mcp) {
    let answer = mcp.call(
        "conn_browser2",
        json!({"action": "browser_navigate",
            "arguments": {"url": "https://shop.example.com/"}}),
    );
    assert!(!answer.error, "{}", answer.text);
}

/// A hub, `pc` with the project `app` on `feat/shop`, and `server` a runner paired with it, `app` registered
/// there with the connection `browser` on the fake Playwright MCP, its judge allowing; the two
/// linked, `server` offering.
fn pc_and_server() -> (TestHub, Machine, Machine) {
    pc_and_server_with(runner())
}

/// `pc_and_server`, `pc` its user `pc`.
fn pc_and_server_with(pc: User) -> (TestHub, Machine, Machine) {
    let server = runner()
        .with_fake_playwright(&fake_mcp())
        .with_judge(json!([
            {"say": "{\"verdict\": \"allow\", \"reason\": \"It fits the task.\"}"}
        ]));
    let (hub, pc, server) = pc_and_server_on(Machine::of(pc), server);
    let repo = pc.user.path("work/app");
    pc.user.git_init(&repo);
    std::fs::write(repo.join("a.txt"), "a\n").unwrap();
    pc.user.git(&repo, &["add", "."]);
    pc.user.git(&repo, &["commit", "--quiet", "-m", "first"]);
    pc.user
        .git(&repo, &["checkout", "--quiet", "-b", "feat/shop"]);
    register(&pc);
    register(&server);
    add_browser(&server);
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

/// The lines of the fake browser of `server` whose event is `event`.
fn browser_logged(server: &Machine, event: &str) -> Vec<Value> {
    std::fs::read_to_string(server.user.path("browser-log.jsonl"))
        .unwrap_or_default()
        .lines()
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .filter(|line| line["event"] == event)
        .collect()
}

/// Whether the connection `browser` of `server` runs its server.
fn browser_runs(server: &Machine) -> bool {
    server.user.call("connection.list", json!({})).unwrap()["connections"]
        .as_array()
        .unwrap()
        .iter()
        .any(|row| row["name"] == "browser" && row["running"] == true)
}

/// A session the user starts on `server` itself, in its project `site`, in Full: its id and its
/// MCP session.
fn local_session(server: &Machine) -> (String, Mcp) {
    // A project of the server's own, `site`.
    let repo = server.user.path("work/site");
    server.user.git_init(&repo);
    std::fs::write(repo.join("a.txt"), "a\n").unwrap();
    server.user.git(&repo, &["add", "."]);
    server
        .user
        .git(&repo, &["commit", "--quiet", "-m", "first"]);
    server
        .user
        .call("project.add", json!({"folder": repo, "name": "site"}))
        .unwrap();
    let opened = server.user.received_requests("session/new").len();
    let started = server
        .user
        .call("agent.run", json!({"project": "site", "message": "hello"}))
        .unwrap();
    let id = started["agent"]["id"].as_str().unwrap().to_owned();
    let (url, authorization) = server_of(&server.user, opened);
    server
        .user
        .call("agent.mode", json!({"agent": id, "mode": "full"}))
        .unwrap();
    (id, Mcp::initialize(&url, &authorization))
}

/// The addresses of the tabs of `server`'s browser the session of the root `root` there sees.
fn tabs_seen(server: &Machine, root: &str) -> Vec<String> {
    server
        .user
        .call("connection.browsers", json!({"tree": root}))
        .unwrap()["browsers"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|card| card["name"] == "browser")
        .flat_map(|card| card["tabs"].as_array().cloned().unwrap_or_default())
        .map(|tab| tab["url"].as_str().unwrap_or_default().to_owned())
        .collect()
}

#[test]
fn an_agent_launched_from_another_machine_acts_in_its_own_tab_and_not_in_another_session_s() {
    let (_hub, pc, server) = pc_and_server();
    // A session of the server's own works in its browser first.
    let (local, local_mcp) = local_session(&server);
    act(
        &local_mcp,
        "browser_navigate",
        json!({"url": "https://shop.example.com/"}),
    );
    eventually("the local session's tab", || {
        tabs_seen(&server, &local) == ["https://shop.example.com/products"]
    });
    // pc's root launches a child on the server, which acts in the same browser (#1937).
    let (_id, mcp) = root(&pc);
    let child = child_on_server(&server, &mcp);
    act(
        &child,
        "browser_navigate",
        json!({"url": "https://shop.example.com/help"}),
    );
    // It got a tab of its own: the local session's keeps its page, and sees it alone.
    assert!(
        browser_logged(&server, "call")
            .iter()
            .any(|line| { line["tool"] == "browser_tabs" && line["arguments"]["action"] == "new" }),
        "no tab was opened for the child"
    );
    std::thread::sleep(Duration::from_millis(500));
    assert_eq!(
        tabs_seen(&server, &local),
        ["https://shop.example.com/products"]
    );
    // The local session's tab is not the child's to select or close, as on one machine.
    for asked in ["select", "close"] {
        let refused = child.call(
            "conn_browser",
            json!({"action": "browser_tabs", "arguments": {"action": asked, "index": 0}}),
        );
        assert!(refused.error, "{asked}: {}", refused.text);
        assert!(refused.text.contains("another session"), "{}", refused.text);
        assert!(refused.text.contains(&local), "{}", refused.text);
    }
}

#[test]
fn a_child_s_tab_on_another_machine_closes_when_its_root_is_stopped() {
    let (_hub, pc, server) = pc_and_server();
    let (id, mcp) = root(&pc);
    let child = child_on_server(&server, &mcp);
    // The child opens a page in the browser of its own machine (#1846).
    let opened = child.call(
        "conn_browser",
        json!({"action": "browser_navigate",
            "arguments": {"url": "https://shop.example.com/"}}),
    );
    assert!(!opened.error, "{}", opened.text);
    eventually("the look marked its tab", || {
        browser_logged(&server, "call").iter().any(|line| {
            line["tool"] == "browser_run_code_unsafe"
                && line["arguments"]["code"]
                    .as_str()
                    .is_some_and(|code| code.contains("__flottilleTabs"))
        })
    });
    assert!(browser_runs(&server));

    // The root is stopped on pc: its child on the server ends with it, and its tab closes there,
    // the browser, left with none, stopping.
    pc.user.call("agent.stop", json!({"agent": id})).unwrap();
    eventually("the server's browser stops", || !browser_runs(&server));
    assert_eq!(browser_logged(&server, "tabs_closed").len(), 1);
}

#[gpui_kit::test]
fn a_child_on_another_machine_shows_its_browser_in_its_root_s_rail(cx: &mut TestAppContext) {
    let (_hub, pc, server) = pc_and_server();
    let (id, mcp) = root(&pc);
    let child = child_on_server(&server, &mcp);
    // The child drives the browser of its own machine.
    let opened = child.call(
        "conn_browser",
        json!({"action": "browser_navigate",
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
    until(&shell, cx, "the rail has the helper's card", |cx| {
        cards(&shown, cx)
            .iter()
            .any(|card| card.via.is_some() && card.title == "Delivery · Invented shop")
    });
    let card = cards(&shown, cx).into_iter().next().unwrap();
    assert_eq!(card.url, "https://shop.example.com/products");
    assert_eq!(card.shown, Some(false));
    assert!(card.picture.is_some());
}

#[gpui_kit::test]
fn a_session_on_another_machine_shows_the_same_live_view(cx: &mut TestAppContext) {
    let (_hub, pc, server) = pc_and_server();
    let (id, mcp) = root(&pc);
    let child = child_on_server(&server, &mcp);
    let opened = child.call(
        "conn_browser",
        json!({"action": "browser_navigate",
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
    until(&shell, cx, "the rail has the helper's card", |cx| {
        cards(&shown, cx).iter().any(|card| card.via.is_some())
    });
    let card = cards(&shown, cx).into_iter().next().unwrap();
    settle(cx);
    // Its larger view streams from the machine the browser runs on, through the link.
    cx.update(|window, cx| window.click(format!("browser-thumb-{}", card.pages()[0].key()), cx));
    let heard = |cx: &mut VisualTestContext| {
        shown.read_with(cx, |page, cx| {
            page.browsers(cx).read(cx).live_frames_heard()
        })
    };
    until(&shell, cx, "the live view's first frame", |cx| {
        heard(cx) > 0
    });
    let began = Instant::now();
    let first = heard(cx);
    while began.elapsed() < Duration::from_millis(1500) {
        until(&shell, cx, "a frame", |_| true);
    }
    let came = heard(cx) - first;
    let most = (began.elapsed().as_millis() / 100) as usize + 2;
    assert!(came <= most, "{came} frames in {:?}", began.elapsed());
    // The page still sends: the stream goes on, ten a second at most.
    assert!(heard(cx) >= 2, "{} frames", heard(cx));
    assert!(server.user.path("browser-log.jsonl").exists());
}

/// The agent acts in its browser.
fn act(mcp: &Mcp, action: &str, arguments: Value) {
    let answer = mcp.call(
        "conn_browser",
        json!({"action": action, "arguments": arguments}),
    );
    assert!(!answer.error, "{action}: {}", answer.text);
}

fn open_page(mcp: &Mcp) {
    act(
        mcp,
        "browser_navigate",
        json!({"url": "https://shop.example.com/"}),
    );
}

fn settle(cx: &mut VisualTestContext) {
    for _ in 0..30 {
        cx.executor().advance_clock(Duration::from_millis(16));
        cx.update(|window, cx| window.simulate_next_frame(cx));
        cx.run_until_parked();
    }
}

fn label(cx: &mut VisualTestContext, id: impl Into<gpui_kit::ElementId>) -> Option<String> {
    let id = id.into();
    cx.update(|window, _| {
        window
            .try_find(id)
            .and_then(|found| found.label().map(str::to_owned))
    })
}

/// How many browsers `machine`'s list says the session `id` has open.
fn browsers_of(machine: &Machine, id: &str) -> u64 {
    let listed = machine.user.call("agent.list", json!({})).unwrap();
    listed["agents"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|agent| agent["id"] == id)
        .and_then(|agent| agent["browsers"].as_u64())
        .unwrap_or(0)
}

#[gpui_kit::test]
fn a_child_s_browser_on_another_machine_lights_its_root_s_globe(cx: &mut TestAppContext) {
    let (_hub, pc, server) = pc_and_server();
    let (id, mcp) = root(&pc);
    let child = child_on_server(&server, &mcp);
    let (shell, cx) = window(&pc, cx);
    until(&shell, cx, "the root is in the tree", |cx| {
        cx.update(|window, _| window.try_find(session_id(&id)).is_some())
    });
    settle(cx);
    assert_eq!(label(cx, session_browsers_id(&id)).unwrap_or_default(), "");

    // The child opens the browser of its own machine: its root's row lights, with no page open.
    open_page(&child);
    until(&shell, cx, "the root's row has its globe", |cx| {
        label(cx, session_browsers_id(&id)).as_deref() == Some("Browser open")
    });
    assert_eq!(browsers_of(&pc, &id), 1);
    let width = |cx: &mut VisualTestContext| {
        cx.update(|window, _| window.find(session_browsers_id(&id)).bounds().size.width)
    };
    settle(cx);
    assert!(width(cx) > px(0.), "the globe unfolded");

    // The child closes it: the globe folds away, animated, as on one machine.
    act(&child, "browser_close", json!({}));
    until(&shell, cx, "the globe says nothing more", |cx| {
        label(cx, session_browsers_id(&id)).as_deref() != Some("Browser open")
    });
    cx.update(|window, cx| window.simulate_next_frame(cx));
    assert!(width(cx) > px(0.), "the globe left at once");
    settle(cx);
    assert!(label(cx, session_browsers_id(&id)).is_none());
    assert_eq!(browsers_of(&pc, &id), 0);
}

#[gpui_kit::test]
fn the_globe_counts_the_browsers_of_the_whole_tree_across_machines(cx: &mut TestAppContext) {
    let (_hub, pc, server) = pc_and_server_with(runner().with_fake_playwright(&fake_mcp()));
    add_browser(&pc);
    let (id, mcp) = root(&pc);
    let child = child_on_server(&server, &mcp);
    let (shell, cx) = window(&pc, cx);
    until(&shell, cx, "the root is in the tree", |cx| {
        cx.update(|window, _| window.try_find(session_id(&id)).is_some())
    });
    // The root's own browser, on its machine.
    open_page(&mcp);
    until(&shell, cx, "the root's row has its globe", |cx| {
        label(cx, session_browsers_id(&id)).as_deref() == Some("Browser open")
    });
    // The child's two, on the other.
    open_page(&child);
    second_browser(&child);
    until(&shell, cx, "the row counts the whole tree's", |cx| {
        label(cx, session_browsers_id(&id)).as_deref() == Some("3 browsers open")
    });
    assert_eq!(browsers_of(&pc, &id), 3);
}

/// The id of the child `server` runs: the one agent there.
fn child_id(server: &Machine) -> String {
    let listed = server.user.call("agent.list", json!({})).unwrap();
    let agents = listed["agents"].as_array().unwrap();
    assert_eq!(agents.len(), 1, "{listed}");
    agents[0]["id"].as_str().unwrap().to_owned()
}

/// What `pc` keeps of the session `session` of `server`, as `remote.ghost` says it.
fn ghost(pc: &Machine, session: &str) -> Result<Value, (String, String)> {
    pc.user.call(
        "remote.ghost",
        json!({"machine": "server", "session": session}),
    )
}

fn off(machine: &Machine) {
    let stopped = machine.user.run(&["daemon", "stop"]);
    assert!(stopped.status.success(), "{}", machine.log());
}

#[test]
fn a_remote_child_s_ghost_keeps_its_line_not_its_conversation() {
    let (_hub, pc, server) = pc_and_server();
    let (id, mcp) = root(&pc);
    let child = child_on_server(&server, &mcp);
    let session = child_id(&server);
    open_page(&child);
    second_browser(&child);
    eventually("the root counts the helper's browsers", || {
        browsers_of(&pc, &id) == 2
    });
    // Its conversation moved (its brief, its calls): none of it crossed.
    let there = server
        .user
        .call("agent.show", json!({"agent": session, "after": 0}))
        .unwrap();
    assert!(!there["events"].as_array().unwrap().is_empty());
    let kept = ghost(&pc, &session).unwrap();
    assert_eq!(kept["events"], json!([]), "{kept}");
    assert!(kept["view"]["tree"].is_array(), "{kept}");

    // It still follows the browsers, and goes with them.
    act(&child, "browser_close", json!({}));
    eventually("the root counts one less", || browsers_of(&pc, &id) < 2);
    assert_eq!(ghost(&pc, &session).unwrap()["events"], json!([]));
}

#[test]
fn an_ended_child_leaves_its_root_s_count_when_the_machines_meet_again() {
    let (_hub, pc, server) = pc_and_server();
    let (id, mcp) = root(&pc);
    let child = child_on_server(&server, &mcp);
    let session = child_id(&server);
    open_page(&child);
    eventually("the root counts the helper's browser", || {
        browsers_of(&pc, &id) == 1
    });
    // The child ends while the root's machine is off.
    off(&pc);
    server.wait_for("pc", "offline");
    server
        .user
        .call("agent.stop", json!({"agent": session}))
        .unwrap();
    eventually("the child ended", || {
        let shown = server.user.call("agent.show", json!({"agent": session}));
        shown
            .is_ok_and(|shown| matches!(shown["agent"]["state"].as_str(), Some("ended" | "failed")))
    });
    pc.user.status();
    pc.wait_for("server", "online");
    eventually("the ended child's browser is counted no more", || {
        browsers_of(&pc, &id) == 0 && ghost(&pc, &session).is_err()
    });
}

#[test]
fn a_live_child_s_count_catches_up_when_its_machine_is_back() {
    let (_hub, pc, server) = pc_and_server();
    let (id, mcp) = root(&pc);
    let child = child_on_server(&server, &mcp);
    let session = child_id(&server);
    open_page(&child);
    eventually("the root counts the helper's browser", || {
        browsers_of(&pc, &id) == 1
    });
    // The child's machine stops and starts again: the child lives on, as its browsers say there.
    off(&server);
    pc.wait_for("server", "offline");
    server.user.status();
    pc.wait_for("server", "online");
    let there = || {
        let tree = server
            .user
            .call("agent.tree", json!({"agent": session}))
            .unwrap();
        assert!(
            !matches!(
                tree["agents"][0]["agent"]["state"].as_str(),
                Some("ended" | "failed")
            ),
            "{tree}"
        );
        tree["agents"][0]["agent"]["browsers"].as_u64().unwrap_or(0)
    };
    eventually("the root counts what the child has open there", || {
        browsers_of(&pc, &id) == there()
    });
    assert_eq!(ghost(&pc, &session).unwrap()["events"], json!([]));
}

#[test]
fn a_live_child_s_browsers_catch_up_when_its_root_s_machine_is_back() {
    let (_hub, pc, server) = pc_and_server();
    let (id, mcp) = root(&pc);
    let child = child_on_server(&server, &mcp);
    let session = child_id(&server);
    eventually("pc keeps the helper's line", || {
        ghost(&pc, &session).is_ok()
    });
    // The root's machine is off while the child opens its browser.
    off(&pc);
    server.wait_for("pc", "offline");
    open_page(&child);
    pc.user.status();
    pc.wait_for("server", "online");
    eventually("the child's browser is counted on its root", || {
        browsers_of(&pc, &id) == 1
    });
    assert_eq!(ghost(&pc, &session).unwrap()["events"], json!([]));
}

#[gpui_kit::test]
fn a_session_on_another_machine_shows_the_same_tab_cards(cx: &mut TestAppContext) {
    // Machines are one: a child's browser on another machine shows a card per tab in its root's
    // rail, under its browser, as one of this machine's does (#1801).
    let (_hub, pc, server) = pc_and_server();
    let (id, mcp) = root(&pc);
    let child = child_on_server(&server, &mcp);
    act(
        &child,
        "browser_navigate",
        json!({"url": "https://shop.example.com/"}),
    );
    act(
        &child,
        "browser_tabs",
        json!({"action": "new", "url": "https://shop.example.com/help"}),
    );
    let (shell, cx) = window(&pc, cx);
    until(&shell, cx, "the root is in the tree", |cx| {
        cx.update(|window, _| window.try_find(session_id(&id)).is_some())
    });
    cx.update(|window, cx| window.click(session_id(&id), cx));
    until(&shell, cx, "the root's page shows", |cx| {
        page(&shell, cx).is_some_and(|page| page.read_with(cx, |page, _| page.id() == id))
    });
    let shown = page(&shell, cx).unwrap();
    until(&shell, cx, "the child's browser has its two tabs", |cx| {
        cards(&shown, cx)
            .iter()
            .any(|card| card.via.is_some() && card.pages().len() == 2)
    });
    settle(cx);
    let card = cards(&shown, cx).into_iter().next().unwrap();
    let pages = card.pages();
    assert_eq!(pages[0].url, "https://shop.example.com/products");
    assert_eq!(pages[1].url, "https://shop.example.com/help");
    assert!(pages[1].current && !pages[0].current);
    for page in &pages {
        assert!(page.picture.is_some(), "{}", page.key());
        assert_eq!(
            label(cx, format!("browser-title-{}", page.key())).unwrap(),
            page.title
        );
    }
    assert_eq!(
        label(cx, format!("browser-current-{}", pages[1].key())).unwrap(),
        "current"
    );
    assert_eq!(
        label(cx, format!("browser-name-{}", card.browser_key())).unwrap(),
        "browser"
    );
}

// ── A tab's address (#1937) ──────────────────────────────────────────────────────────────────

#[gpui_kit::test]
fn a_local_address_of_another_machine_s_tab_opens_through_a_tunnel_to_that_machine(
    cx: &mut TestAppContext,
) {
    let (_hub, pc, server) = pc_and_server();
    let (id, mcp) = root(&pc);
    let child = child_on_server(&server, &mcp);
    // The child's page is its own machine's server.
    act(
        &child,
        "browser_navigate",
        json!({"url": "http://localhost:4173/"}),
    );
    let (shell, cx) = window(&pc, cx);
    let opened: Arc<std::sync::Mutex<Vec<PathBuf>>> = Default::default();
    let given = opened.clone();
    shell.update(cx, |s, _| {
        // It signs as pc's window does: a tunnel is asked of the other machine, signed.
        s.sign_with(signing(&pc));
        s.set_opener(Arc::new(move |path: &Path| {
            given.lock().unwrap().push(path.to_owned())
        }))
    });
    until(&shell, cx, "the root is in the tree", |cx| {
        cx.update(|window, _| window.try_find(session_id(&id)).is_some())
    });
    cx.update(|window, cx| window.click(session_id(&id), cx));
    until(&shell, cx, "the root's page shows", |cx| {
        page(&shell, cx).is_some_and(|page| page.read_with(cx, |page, _| page.id() == id))
    });
    let shown = page(&shell, cx).unwrap();
    until(&shell, cx, "the child's tab at its address", |cx| {
        cards(&shown, cx)
            .iter()
            .flat_map(BrowserCard::pages)
            .any(|card| card.via.is_some() && card.url.starts_with("http://localhost:4173"))
    });
    settle(cx);
    let tab = cards(&shown, cx)
        .iter()
        .flat_map(BrowserCard::pages)
        .find(|card| card.url.starts_with("http://localhost:4173"))
        .unwrap();
    let machine = tab.machine.clone().expect("the child's machine");
    let key = tab.key();
    let tip = label(cx, format!("browser-address-{key}")).unwrap();
    assert_eq!(tip, format!("http://localhost:4173/ · on {machine}"));
    // Tall enough for the rail to draw the address, which a click needs.
    cx.simulate_resize(size(px(1280.), px(1600.)));
    settle(cx);

    // A click asks the child's machine for the run that serves that port, to open a tunnel to it,
    // as a link an agent shows there does: none runs, and the toast names that machine.
    cx.update(|window, cx| window.click(format!("browser-link-{key}"), cx));
    let said = format!("Not opened: no run of {machine} serves port 4173");
    let deadline = Instant::now() + WAIT;
    while !toasts(&shell, cx).contains(&said) {
        assert!(
            Instant::now() < deadline,
            "never said {said:?}: {:?}",
            toasts(&shell, cx)
        );
        until(&shell, cx, "a step", |_| true);
        std::thread::sleep(Duration::from_millis(50));
    }
    // Never this machine's own localhost, which is another server.
    assert!(opened.lock().unwrap().is_empty(), "{:?}", opened.lock());
    // Its heading is the child's.
    assert!(tab.group.is_some());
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

/// Signs with the device key the clients of `machine` keep, as the binary's window does.
fn signing(machine: &Machine) -> flottille_window::link::Sign {
    let folder = machine.folder();
    Arc::new(move |target, request| {
        let key = flottille_link::DeviceKey::load(&crate::remote::NoKeyring, &folder)
            .map_err(|error| std::io::Error::other(error.to_string()))?
            .ok_or_else(|| std::io::Error::other("no device key"))?;
        let signed = flottille_link::Request::sign(
            &key,
            &request.id,
            target,
            &request.method,
            &request.params,
            std::time::SystemTime::now(),
        )
        .map_err(|error| std::io::Error::other(error.to_string()))?;
        serde_json::to_value(signed).map_err(std::io::Error::other)
    })
}
