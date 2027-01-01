//! The browser an agent drives, in the window (#1691), on GPUI's test platform in front of a real
//! daemon whose agents are the fake ACP agent and whose browser connection is the fake
//! Playwright MCP: the session's rail has a card for each browser open, its sidebar row a globe,
//! the card's picture opens a larger view that is read only, and Show and Hide start the browser
//! again in that mode, the agent told. No window opens on a screen, and no browser runs.

use crate::common;

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use common::User;
use common::mcp::{Mcp, server_of};
use flottille_window::Shell;
use flottille_window::browsers::BrowserCard;
use flottille_window::conversation::Block;
use flottille_window::session::SessionPage;
use flottille_window::tree::{session_browsers_id, session_id};
use gpui_design_system::omarchy::Environment;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{Entity, TestAppContext, VisualTestContext, px, size};
use serde_json::{Value, json};

fn fake_mcp() -> PathBuf {
    let path = Path::new(env!("CARGO_BIN_EXE_flottille")).with_file_name("flottille-fake-mcp");
    assert!(
        path.exists(),
        "{} is missing: `cargo build -p flottille-fake-mcp` first",
        path.display()
    );
    path
}

/// A user whose agents are the fake agent and `playwright-mcp` the fake server, whose daemon has no
/// display: a browser cannot be shown.
fn user_without_display() -> User {
    let user = User::with_fake_agent().with_fake_playwright(&fake_mcp());
    user.fake_script(json!({"turns": [{"when": "", "do": [{"say": "ready"}]}]}));
    std::fs::write(user.path("os-release"), "NAME=Test\nID=test\n").unwrap();
    user
}

/// A user whose agents are the fake agent, `playwright-mcp` the fake server, and whose daemon has
/// a display, as a desktop session gives it (a socket of its own, never a real compositor).
fn user() -> (User, std::os::unix::net::UnixListener) {
    let user = User::with_fake_agent()
        .with_fake_playwright(&fake_mcp())
        .with_env("WAYLAND_DISPLAY", "wayland-test");
    user.fake_script(json!({"turns": [{"when": "", "do": [{"say": "ready"}]}]}));
    std::fs::write(user.path("os-release"), "NAME=Test\nID=test\n").unwrap();
    let runtime = user.path("runtime");
    std::fs::create_dir_all(&runtime).unwrap();
    let wayland = std::os::unix::net::UnixListener::bind(runtime.join("wayland-test")).unwrap();
    (user, wayland)
}

/// The fake Playwright MCP's script: an invented shop that a navigation lands on, a click that
/// goes to the basket, and the daemon's own looks (the tabs, a picture).
fn script() -> Value {
    let tool = |name: &str| {
        json!({"name": name, "description": format!("{name} of the browser."),
            "inputSchema": {"type": "object", "properties": {
                "url": {"type": "string"}, "element": {"type": "string"},
                "target": {"type": "string"}, "action": {"type": "string"},
                "index": {"type": "integer"}}}})
    };
    let mut tools = [
        "browser_navigate",
        "browser_click",
        "browser_close",
        "browser_tabs",
    ]
    .map(tool)
    .to_vec();
    tools.push(
        json!({"name": "browser_file_upload", "description": "Upload files.",
        "inputSchema": {"type": "object", "properties": {
            "paths": {"type": "array", "items": {"type": "string"}}}}}),
    );
    json!({
        "server": {"name": "Playwright", "version": "1.66.0-alpha-2026-11-18"},
        "instructions": "Navigate, then snapshot.",
        "tools": tools,
        "pages": {"https://shop.example.com/": {"title": "Delivery · Invented shop",
            "lands_on": "https://shop.example.com/products"},
            "https://shop.example.com/help": {"title": "Help · Invented shop"}},
        "answers": {
            "browser_click": {"text": "clicked", "page": {
                "url": "https://shop.example.com/basket", "title": "Basket · Invented shop"}},
        },
    })
}

/// The project `app`, the connection `browser` on the fake Playwright MCP with its actions
/// passed, and a session of `app` in Full: its id and its MCP client.
fn browsing(user: &User) -> (String, Mcp) {
    let folder = user.path("work/app");
    user.git_init(&folder);
    std::fs::write(folder.join("README.md"), "app\n").unwrap();
    user.git(&folder, &["add", "."]);
    user.git(&folder, &["commit", "--quiet", "-m", "start"]);
    user.call("project.add", json!({"folder": folder, "name": "app"}))
        .unwrap();
    user.call(
        "extension.set",
        json!({"name": "connections", "enabled": true}),
    )
    .unwrap();
    second_browser(user, "browser");
    let opened = user.received_requests("session/new").len();
    let answer = user
        .call("agent.run", json!({"project": "app", "message": "start"}))
        .unwrap();
    let id = answer["agent"]["id"].as_str().unwrap().to_owned();
    let (url, authorization) = server_of(user, opened);
    user.call("agent.mode", json!({"agent": id, "mode": "full"}))
        .unwrap();
    (id, Mcp::initialize(&url, &authorization))
}

/// The connection `name` on the fake Playwright MCP, its actions passed: one more browser, with
/// its own card.
fn second_browser(user: &User, name: &str) {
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
    let passed: serde_json::Map<String, Value> = [
        "browser_navigate",
        "browser_click",
        "browser_close",
        "browser_tabs",
    ]
    .iter()
    .map(|action| ((*action).to_owned(), json!("passes")))
    .collect();
    user.call(
        "connection.accept",
        json!({"name": name, "actions": passed}),
    )
    .unwrap();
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

/// The agent opens a page in the browser of the connection `browser2`.
fn open_second(mcp: &Mcp) {
    let answer = mcp.call(
        "conn_browser2",
        json!({"action": "browser_navigate",
            "arguments": {"url": "https://shop.example.com/"}}),
    );
    assert!(!answer.error, "{}", answer.text);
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

fn open(shell: &Entity<Shell>, cx: &mut VisualTestContext, session: &str) -> Entity<SessionPage> {
    until(shell, cx, "the session is in the tree", |cx| {
        cx.update(|window, _| window.try_find(session_id(session)).is_some())
    });
    cx.update(|window, cx| window.click(session_id(session), cx));
    until(shell, cx, "the session's page shows", |cx| {
        page(shell, cx).is_some_and(|page| page.read_with(cx, |page, _| page.id() == session))
    });
    page(shell, cx).unwrap()
}

fn page(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> Option<Entity<SessionPage>> {
    shell.read_with(cx, |s, cx| s.main().read(cx).session_page().cloned())
}

fn cards(page: &Entity<SessionPage>, cx: &mut VisualTestContext) -> Vec<BrowserCard> {
    page.read_with(cx, |page, cx| page.browsers(cx).read(cx).cards().to_vec())
}

fn label(cx: &mut VisualTestContext, id: impl Into<gpui_kit::ElementId>) -> Option<String> {
    let id = id.into();
    cx.update(|window, _| {
        window
            .try_find(id)
            .and_then(|found| found.label().map(str::to_owned))
    })
}

fn present(cx: &mut VisualTestContext, id: &str) -> bool {
    cx.update(|window, _| window.try_find(id.to_owned()).is_some())
}

/// The card of the server's own session's id part: its browser.
const CARD: &str = "browser/default";
/// Its first tab, the card of its page (#1801).
const TAB: &str = "browser/default#1";

#[gpui_kit::test]
fn a_session_with_an_open_browser_shows_it_in_its_rail(cx: &mut TestAppContext) {
    let (user, _wayland) = user();
    let (id, mcp) = browsing(&user);
    let (shell, cx) = window(&user, cx);
    let shown = open(&shell, cx, &id);
    settle(cx);
    // No browser, no section.
    assert!(!present(cx, "rail-browser"));

    open_page(&mcp);
    until(&shell, cx, "the rail has the browser's card", |cx| {
        !cards(&shown, cx).is_empty()
    });
    settle(cx);
    assert_eq!(label(cx, "rail-browser-heading-title").unwrap(), "Browser");
    assert_eq!(
        label(cx, format!("browser-title-{TAB}")).unwrap(),
        "Delivery · Invented shop"
    );
    assert_eq!(
        label(cx, format!("browser-url-{TAB}")).unwrap(),
        "https://shop.example.com/products"
    );
    assert_eq!(
        label(cx, format!("browser-state-{CARD}")).unwrap(),
        "headless"
    );
    assert!(
        label(cx, format!("browser-changed-{TAB}"))
            .unwrap()
            .starts_with("after navigate · ")
    );
    assert!(present(cx, &format!("browser-thumb-{TAB}")));

    // The agent acts: the card follows, its words fading from one to the next.
    act(
        &mcp,
        "browser_click",
        json!({"element": "Basket", "target": "e4"}),
    );
    until(&shell, cx, "the card follows the page", |cx| {
        cards(&shown, cx)
            .first()
            .is_some_and(|card| card.title == "Basket · Invented shop")
    });
    settle(cx);
    assert_eq!(
        label(cx, format!("browser-url-{TAB}")).unwrap(),
        "https://shop.example.com/basket"
    );

    // The browser closes: its card folds away, then the section with it.
    act(&mcp, "browser_close", json!({}));
    until(&shell, cx, "the card is gone", |cx| {
        cards(&shown, cx).is_empty()
    });
    cx.update(|window, cx| window.simulate_next_frame(cx));
    assert!(
        present(cx, &format!("browser-card-{CARD}")),
        "the card left at once"
    );
    settle(cx);
    assert!(!present(cx, &format!("browser-card-{CARD}")));
    assert!(!present(cx, "rail-browser"));
}

/// A heading's fold chevron is drawn, in the kit's faint ink: an icon with no ink of its own is
/// not drawn at all, and left the title after an empty gap (#1759).
#[gpui_kit::test]
fn the_rail_s_browser_heading_draws_its_chevron(cx: &mut TestAppContext) {
    let (user, _wayland) = user();
    let (id, mcp) = browsing(&user);
    let (shell, cx) = window(&user, cx);
    let shown = open(&shell, cx, &id);
    open_page(&mcp);
    until(&shell, cx, "the rail has the browser's card", |cx| {
        !cards(&shown, cx).is_empty()
    });
    settle(cx);
    let faint = cx.update(|_, cx| gpui_design_system::palette(cx).faint);
    assert_eq!(
        gpui_design_system::seen::colour("rail-browser-heading-chevron"),
        Some(faint),
        "the chevron has its ink"
    );
}

#[gpui_kit::test]
fn its_sidebar_row_has_a_browser_mark_while_it_is_open(cx: &mut TestAppContext) {
    let (user, _wayland) = user();
    let (id, mcp) = browsing(&user);
    let (shell, cx) = window(&user, cx);
    until(&shell, cx, "the session is in the tree", |cx| {
        cx.update(|window, _| window.try_find(session_id(&id)).is_some())
    });
    settle(cx);
    assert_eq!(label(cx, session_browsers_id(&id)).unwrap_or_default(), "");

    open_page(&mcp);
    until(&shell, cx, "the row has its globe", |cx| {
        label(cx, session_browsers_id(&id)).as_deref() == Some("Browser open")
    });
    second_browser(&user, "browser2");
    open_second(&mcp);
    // The globe counts once there are more than one.
    until(&shell, cx, "the row counts two browsers", |cx| {
        label(cx, session_browsers_id(&id)).as_deref() == Some("2 browsers open")
    });
    let width = |cx: &mut VisualTestContext| {
        cx.update(|window, _| window.find(session_browsers_id(&id)).bounds().size.width)
    };
    settle(cx);
    assert!(width(cx) > px(0.), "the globe unfolded");
    // The row's height never changes for it: the globe is on its second line.
    for name in ["browser", "browser2"] {
        user.call("connection.edit", json!({"name": name, "enabled": false}))
            .unwrap();
    }
    // Nothing at all: between the two, it says the one still open.
    until(&shell, cx, "the globe says nothing more", |cx| {
        label(cx, session_browsers_id(&id))
            .unwrap_or_default()
            .is_empty()
    });
    cx.update(|window, cx| window.simulate_next_frame(cx));
    assert!(width(cx) > px(0.), "the globe left at once");
    settle(cx);
    // Folded away, it takes no place on the line, nor its gap.
    assert!(label(cx, session_browsers_id(&id)).is_none());
}

#[gpui_kit::test]
fn the_thumbnail_opens_the_larger_view(cx: &mut TestAppContext) {
    let (user, _wayland) = user();
    let (id, mcp) = browsing(&user);
    open_page(&mcp);
    let (shell, cx) = window(&user, cx);
    let shown = open(&shell, cx, &id);
    until(&shell, cx, "the card", |cx| !cards(&shown, cx).is_empty());
    settle(cx);
    assert!(!present(cx, "browser-view"));

    cx.update(|window, cx| window.click(format!("browser-thumb-{TAB}"), cx));
    settle(cx);
    assert!(present(cx, "browser-view"));
    assert_eq!(
        label(cx, "browser-view-url").unwrap(),
        "https://shop.example.com/products"
    );
    assert_eq!(label(cx, "browser-view-state").unwrap(), "headless");
    let footer = label(cx, "browser-view-footer").unwrap();
    assert!(
        footer.starts_with("Live. Your clicks, scrolls, keys and pastes act in the page"),
        "{footer}"
    );
    assert!(present(cx, &format!("browser-view-picture-{TAB}")));
    shown.read_with(cx, |page, cx| {
        assert_eq!(
            page.browsers(cx).read(cx).viewing().map(|card| card.key()),
            Some(TAB.to_owned())
        );
    });
    // The agent acts: the view follows, as the card does.
    act(
        &mcp,
        "browser_click",
        json!({"element": "Basket", "target": "e4"}),
    );
    until(&shell, cx, "the view follows", |cx| {
        label(cx, "browser-view-url").as_deref() == Some("https://shop.example.com/basket")
    });
}

#[gpui_kit::test]
fn each_open_browser_has_its_own_card(cx: &mut TestAppContext) {
    // A browser per connection, each its card, its state and its own Show: one switches its
    // browser alone.
    let (user, _wayland) = user();
    let (id, mcp) = browsing(&user);
    second_browser(&user, "browser2");
    open_page(&mcp);
    let (shell, cx) = window(&user, cx);
    let shown = open(&shell, cx, &id);
    until(&shell, cx, "the card", |cx| cards(&shown, cx).len() == 1);
    open_second(&mcp);
    until(&shell, cx, "a second card unfolds", |cx| {
        cards(&shown, cx).len() == 2
    });
    settle(cx);
    const SECOND: &str = "browser2/default";
    assert!(present(cx, &format!("browser-card-{CARD}")));
    assert!(present(cx, &format!("browser-card-{SECOND}")));
    assert_eq!(label(cx, "rail-browser-heading-count").unwrap(), "2");
    for card in [CARD, SECOND] {
        assert_eq!(label(cx, format!("browser-toggle-{card}")).unwrap(), "Show");
        assert_eq!(
            label(cx, format!("browser-state-{card}")).unwrap(),
            "headless"
        );
    }
    // Show on the second card switches its browser alone.
    cx.update(|window, cx| window.click(format!("browser-toggle-{SECOND}"), cx));
    until(&shell, cx, "the second card says shown", |cx| {
        cards(&shown, cx)
            .iter()
            .any(|card| card.name == "browser2" && card.shown == Some(true))
    });
    settle(cx);
    assert_eq!(
        label(cx, format!("browser-state-{SECOND}")).unwrap(),
        "shown"
    );
    assert_eq!(
        label(cx, format!("browser-state-{CARD}")).unwrap(),
        "headless"
    );
    assert_eq!(label(cx, format!("browser-toggle-{CARD}")).unwrap(), "Show");
    // And Show on the first, then Hide on the second: each on its own card.
    cx.update(|window, cx| window.click(format!("browser-toggle-{CARD}"), cx));
    until(&shell, cx, "the first card says shown", |cx| {
        cards(&shown, cx)
            .iter()
            .any(|card| card.name == "browser" && card.shown == Some(true))
    });
    cx.update(|window, cx| window.click(format!("browser-toggle-{SECOND}"), cx));
    until(&shell, cx, "the second card says headless", |cx| {
        cards(&shown, cx)
            .iter()
            .any(|card| card.name == "browser2" && card.shown == Some(false))
    });
    settle(cx);
    assert_eq!(label(cx, format!("browser-state-{CARD}")).unwrap(), "shown");
}

#[gpui_kit::test]
fn each_browser_has_its_own_card_and_switch(cx: &mut TestAppContext) {
    // Two browsers of one connection, the second a session the agent named: a card each, its
    // own state and its own Show, which switches that browser alone.
    let (user, _wayland) = user();
    let (id, mcp) = browsing(&user);
    open_page(&mcp);
    let (shell, cx) = window(&user, cx);
    let shown = open(&shell, cx, &id);
    until(&shell, cx, "the card", |cx| cards(&shown, cx).len() == 1);
    act(
        &mcp,
        "browser_navigate",
        json!({"url": "https://shop.example.com/", "session": "second"}),
    );
    until(&shell, cx, "a second card unfolds", |cx| {
        cards(&shown, cx).len() == 2
    });
    settle(cx);
    const SECOND: &str = "browser/second";
    assert!(present(cx, &format!("browser-card-{CARD}")));
    assert!(present(cx, &format!("browser-card-{SECOND}")));
    for card in [CARD, SECOND] {
        assert_eq!(label(cx, format!("browser-toggle-{card}")).unwrap(), "Show");
        assert_eq!(
            label(cx, format!("browser-state-{card}")).unwrap(),
            "headless"
        );
    }
    cx.update(|window, cx| window.click(format!("browser-toggle-{SECOND}"), cx));
    until(&shell, cx, "the second card says shown", |cx| {
        cards(&shown, cx)
            .iter()
            .any(|card| card.session == "second" && card.shown == Some(true))
    });
    settle(cx);
    assert_eq!(
        label(cx, format!("browser-state-{SECOND}")).unwrap(),
        "shown"
    );
    assert_eq!(
        label(cx, format!("browser-state-{CARD}")).unwrap(),
        "headless"
    );
    cx.update(|window, cx| window.click(format!("browser-toggle-{SECOND}"), cx));
    until(&shell, cx, "the second card says headless", |cx| {
        cards(&shown, cx)
            .iter()
            .any(|card| card.session == "second" && card.shown == Some(false))
    });
}

#[gpui_kit::test]
fn the_toggle_says_its_switch_runs(cx: &mut TestAppContext) {
    let (user, _wayland) = user();
    let (id, mcp) = browsing(&user);
    open_page(&mcp);
    let (shell, cx) = window(&user, cx);
    let shown = open(&shell, cx, &id);
    until(&shell, cx, "the card", |cx| !cards(&shown, cx).is_empty());
    settle(cx);
    cx.update(|window, cx| window.click(format!("browser-toggle-{CARD}"), cx));
    cx.update(|window, cx| window.simulate_next_frame(cx));
    // The switch starts the browser again: the button says so, and takes no second click.
    assert_eq!(
        label(cx, format!("browser-toggle-{CARD}")).unwrap(),
        "Showing…"
    );
    shown.read_with(cx, |page, cx| {
        assert_eq!(page.browsers(cx).read(cx).pending(), Some(CARD));
    });
    until(&shell, cx, "the switch ends", |cx| {
        label(cx, format!("browser-toggle-{CARD}")).as_deref() == Some("Hide")
    });
    shown.read_with(cx, |page, cx| {
        assert_eq!(page.browsers(cx).read(cx).pending(), None);
    });
}

#[gpui_kit::test]
fn show_with_no_display_says_why(cx: &mut TestAppContext) {
    let user = user_without_display();
    let (id, mcp) = browsing(&user);
    open_page(&mcp);
    let (shell, cx) = window(&user, cx);
    let shown = open(&shell, cx, &id);
    until(&shell, cx, "the card", |cx| !cards(&shown, cx).is_empty());
    settle(cx);
    cx.update(|window, cx| window.click(format!("browser-toggle-{CARD}"), cx));
    until(&shell, cx, "the rail says why", |cx| {
        label(cx, "rail-browser-error").is_some_and(|said| said.contains("cannot be shown"))
    });
    settle(cx);
    // Nothing switched: the card still says headless, and Show is offered again.
    assert_eq!(
        label(cx, format!("browser-state-{CARD}")).unwrap(),
        "headless"
    );
    assert_eq!(label(cx, format!("browser-toggle-{CARD}")).unwrap(), "Show");
}

#[gpui_kit::test]
fn show_after_the_agent_asked_to_show_with_no_display_ends_its_wait(cx: &mut TestAppContext) {
    // The agent asked to show it with no display: it runs headless, and the user's Show says why
    // and is offered again, never left on `Showing…`.
    let user = user_without_display();
    let (id, mcp) = browsing(&user);
    act(
        &mcp,
        "browser_navigate",
        json!({"url": "https://shop.example.com/", "headed": true}),
    );
    let (shell, cx) = window(&user, cx);
    let shown = open(&shell, cx, &id);
    until(&shell, cx, "the card", |cx| !cards(&shown, cx).is_empty());
    settle(cx);
    cx.update(|window, cx| window.click(format!("browser-toggle-{CARD}"), cx));
    until(&shell, cx, "the rail says why", |cx| {
        label(cx, "rail-browser-error").is_some_and(|said| said.contains("cannot be shown"))
    });
    settle(cx);
    shown.read_with(cx, |page, cx| {
        assert_eq!(page.browsers(cx).read(cx).pending(), None);
    });
    assert_eq!(label(cx, format!("browser-toggle-{CARD}")).unwrap(), "Show");
}

/// The verbs the fake's live view helper played, oldest first, of the kinds the user's input
/// makes (not the still picture the daemon asks).
fn live_verbs(user: &User) -> Vec<Value> {
    std::fs::read_to_string(user.path("browser-log.jsonl"))
        .unwrap_or_default()
        .lines()
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .filter(|line| {
            line["event"] == "live_verb" && line["verb"] != "still" && line["verb"] != "watch"
        })
        .collect()
}

/// The page's session open, its card's larger view open, and its first frame drawn at the size
/// of the view's box.
fn live_view<'a>(
    user: &User,
    live: Value,
    cx: &'a mut TestAppContext,
) -> (
    Entity<Shell>,
    &'a mut VisualTestContext,
    Entity<SessionPage>,
) {
    let (id, mcp) = browsing(user);
    // What the fake's live view does, read as its helper starts.
    let mut script = script();
    script["live"] = live;
    std::fs::write(user.path("browser-script.json"), script.to_string()).unwrap();
    open_page(&mcp);
    let (shell, cx) = window(user, cx);
    let shown = open(&shell, cx, &id);
    until(&shell, cx, "the card", |cx| !cards(&shown, cx).is_empty());
    settle(cx);
    cx.update(|window, cx| window.click(format!("browser-thumb-{TAB}"), cx));
    until(&shell, cx, "the page at the view's size", |cx| {
        shown.read_with(cx, |page, cx| {
            let list = page.browsers(cx).read(cx);
            match (list.live_frame(), list.live_size()) {
                (Some(frame), Some(size)) => (frame.width, frame.height) == size,
                _ => false,
            }
        })
    });
    (shell, cx, shown)
}

#[gpui_kit::test]
fn the_larger_view_shows_the_page_live_at_the_view_s_size(cx: &mut TestAppContext) {
    let (user, _wayland) = user();
    let (shell, cx, shown) = live_view(&user, json!({}), cx);
    settle(cx);
    // The live picture faded in over the card's.
    assert!(present(cx, "browser-view-live"));
    let size = shown.read_with(cx, |page, cx| {
        page.browsers(cx).read(cx).live_size().unwrap()
    });
    let drawn = cx.update(|window, _| window.find(format!("browser-view-picture-{TAB}")).bounds());
    // The page is the box within its border.
    assert_eq!(size.0, f32::from(drawn.size.width).round() as u32 - 2);
    assert_eq!(size.1, f32::from(drawn.size.height).round() as u32 - 2);
    let resized: Vec<Value> = live_verbs(&user)
        .into_iter()
        .filter(|verb| verb["verb"] == "resize")
        .collect();
    assert_eq!(resized.len(), 1, "{resized:?}");
    // Closed, the view reads no more.
    shown.update(cx, |page, cx| {
        page.browsers(cx).update(cx, |list, cx| list.close_view(cx))
    });
    settle(cx);
    assert!(!shown.read_with(cx, |page, cx| page.browsers(cx).read(cx).live_now()));
    // And the page has back the size it had before the view.
    until(&shell, cx, "the page has its size back", |_| {
        std::fs::read_to_string(user.path("browser-log.jsonl"))
            .unwrap_or_default()
            .contains("\"live_restore\"")
    });
}

#[gpui_kit::test]
fn a_button_released_outside_the_picture_is_released_in_the_page(cx: &mut TestAppContext) {
    let (user, _wayland) = user();
    let (shell, cx, _shown) = live_view(&user, json!({}), cx);
    let drawn = cx.update(|window, _| window.find(format!("browser-view-picture-{TAB}")).bounds());
    let inside = drawn.origin + gpui_kit::point(px(50.), px(40.));
    let outside = drawn.origin + gpui_kit::point(px(-30.), px(40.));
    cx.simulate_mouse_down(inside, gpui_kit::MouseButton::Left, Default::default());
    cx.simulate_mouse_up(outside, gpui_kit::MouseButton::Left, Default::default());
    until(&shell, cx, "the release reached the page", |_| {
        live_verbs(&user).iter().any(|verb| verb["verb"] == "up")
    });
    let up = live_verbs(&user)
        .into_iter()
        .find(|verb| verb["verb"] == "up")
        .unwrap();
    // At the page's nearest edge, the border aside.
    assert_eq!((up["x"].as_f64(), up["y"].as_f64()), (Some(0.), Some(39.)));
}

#[gpui_kit::test]
fn a_click_a_key_a_wheel_and_a_paste_in_the_view_reach_the_page(cx: &mut TestAppContext) {
    let (user, _wayland) = user();
    let (shell, cx, _shown) = live_view(&user, json!({}), cx);
    let picture = format!("browser-view-picture-{TAB}");
    cx.update(|window, cx| {
        window.click_at(picture.clone(), gpui_kit::point(px(100.), px(50.)), cx)
    });
    cx.update(|window, cx| window.press("enter", cx));
    cx.update(|window, cx| window.press("ctrl-a", cx));
    cx.update(|window, cx| {
        window.scroll(
            picture.clone(),
            gpui_kit::ScrollDelta::Pixels(gpui_kit::point(px(0.), px(-120.))),
            cx,
        )
    });
    cx.update(|_, cx| {
        cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(
            "pasted: Ünïcødé ✓".to_owned(),
        ))
    });
    cx.update(|window, cx| window.press("ctrl-v", cx));
    until(&shell, cx, "every input reached the page", |_| {
        live_verbs(&user)
            .iter()
            .any(|verb| verb["verb"] == "insert")
    });
    let verbs: Vec<Value> = live_verbs(&user)
        .into_iter()
        .filter(|verb| !["resize", "move"].contains(&verb["verb"].as_str().unwrap()))
        .collect();
    let said: Vec<&str> = verbs.iter().filter_map(|v| v["verb"].as_str()).collect();
    assert_eq!(
        said,
        ["down", "up", "press", "press", "wheel", "insert"],
        "{verbs:?}"
    );
    assert_eq!(
        (verbs[0]["x"].as_f64(), verbs[0]["y"].as_f64()),
        // The box's border is no page: one pixel in.
        (Some(99.), Some(49.))
    );
    assert_eq!(verbs[2]["key"], "Enter");
    assert_eq!(verbs[3]["key"], "Control+a");
    assert_eq!(verbs[4]["dy"], 120.0);
    assert_eq!(verbs[5]["text"], "pasted: Ünïcødé ✓");
}

#[gpui_kit::test]
fn an_alert_in_the_page_is_shown_and_answered_from_the_view(cx: &mut TestAppContext) {
    let (user, _wayland) = user();
    let (shell, cx, shown) = live_view(
        &user,
        json!({"dialog": {"type": "confirm", "message": "Empty the basket?"}}),
        cx,
    );
    assert!(!present(cx, "browser-view-dialog"));
    cx.update(|window, cx| window.click(format!("browser-view-picture-{TAB}"), cx));
    until(&shell, cx, "the page's dialog is shown", |cx| {
        label(cx, "browser-view-dialog-message").as_deref() == Some("Empty the basket?")
    });
    // It unfolds over the page; a confirm may be refused; it is accepted.
    settle(cx);
    assert!(present(cx, "browser-view-dialog-cancel"));
    // A key goes to the dialog, never to the page that waits.
    cx.update(|window, cx| window.press("x", cx));
    cx.update(|window, cx| window.click("browser-view-dialog-ok", cx));
    until(&shell, cx, "the answer reached the page", |_| {
        live_verbs(&user)
            .iter()
            .any(|verb| verb["verb"] == "dialog")
    });
    let answered: Vec<Value> = live_verbs(&user)
        .into_iter()
        .filter(|verb| verb["verb"] == "dialog")
        .collect();
    assert_eq!(answered[0]["accept"], true);
    let keys: Vec<Value> = live_verbs(&user)
        .into_iter()
        .filter(|verb| ["type", "press"].contains(&verb["verb"].as_str().unwrap()))
        .collect();
    assert!(keys.is_empty(), "{keys:?}");
    until(&shell, cx, "the page says no dialog", |cx| {
        shown.read_with(cx, |page, cx| {
            page.browsers(cx)
                .read(cx)
                .live_frame()
                .is_some_and(|frame| frame.dialog.is_none())
        })
    });
    // It folds away.
    settle(cx);
    assert!(!present(cx, "browser-view-dialog"));
}

#[gpui_kit::test]
fn a_new_picture_cross_fades_then_rests(cx: &mut TestAppContext) {
    let (user, _wayland) = user();
    let (id, mcp) = browsing(&user);
    open_page(&mcp);
    let (shell, cx) = window(&user, cx);
    let shown = open(&shell, cx, &id);
    until(&shell, cx, "the card", |cx| !cards(&shown, cx).is_empty());
    settle(cx);
    let drawn = |cx: &mut VisualTestContext| {
        shown.read_with(cx, |page, cx| page.browsers(cx).read(cx).layers_drawn(TAB))
    };
    assert_eq!(drawn(cx), 1);
    // Another page, another picture: it fades in over the last, which then goes.
    act(
        &mcp,
        "browser_click",
        json!({"element": "Basket", "target": "e4"}),
    );
    until(&shell, cx, "the new picture", |cx| {
        cards(&shown, cx)
            .first()
            .is_some_and(|card| card.title == "Basket · Invented shop")
    });
    cx.update(|window, cx| window.simulate_next_frame(cx));
    assert_eq!(drawn(cx), 2, "the old one fades under the new");
    settle(cx);
    assert_eq!(drawn(cx), 1, "the old one is gone once faded");
}

#[gpui_kit::test]
fn the_user_and_the_agent_can_both_show_and_hide_the_browser(cx: &mut TestAppContext) {
    let (user, _wayland) = user();
    let (id, mcp) = browsing(&user);
    open_page(&mcp);
    let (shell, cx) = window(&user, cx);
    let shown = open(&shell, cx, &id);
    until(&shell, cx, "the card", |cx| !cards(&shown, cx).is_empty());
    settle(cx);

    // The user shows it from its card.
    cx.update(|window, cx| window.click(format!("browser-toggle-{CARD}"), cx));
    until(&shell, cx, "the card says shown", |cx| {
        cards(&shown, cx)
            .first()
            .is_some_and(|card| card.shown == Some(true))
    });
    settle(cx);
    assert_eq!(label(cx, format!("browser-state-{CARD}")).unwrap(), "shown");
    assert_eq!(label(cx, format!("browser-toggle-{CARD}")).unwrap(), "Hide");
    let notices = |cx: &mut VisualTestContext| -> Vec<String> {
        shown.read_with(cx, |page, cx| {
            page.conversation()
                .read(cx)
                .blocks()
                .iter()
                .filter_map(|block| match block {
                    Block::Notice { kind, text } if kind == "browser" => Some(text.clone()),
                    _ => None,
                })
                .collect()
        })
    };
    until(&shell, cx, "the conversation says it", |cx| {
        notices(cx)
            .iter()
            .any(|text| text.starts_with("You showed the browser of browser"))
    });
    // The agent is never refused meanwhile, and hides it as it always could.
    act(
        &mcp,
        "browser_navigate",
        json!({"url": "https://shop.example.com/", "headed": false}),
    );
    until(&shell, cx, "the card says headless", |cx| {
        cards(&shown, cx)
            .first()
            .is_some_and(|card| card.shown == Some(false))
    });
    until(&shell, cx, "the conversation says the agent hid it", |cx| {
        notices(cx)
            .iter()
            .any(|text| text.starts_with("The agent hid the browser of browser"))
    });
    settle(cx);
    assert_eq!(label(cx, format!("browser-toggle-{CARD}")).unwrap(), "Show");
}

/// #1738: an upload of a file outside the agent's place is held as any call the gate holds, and
/// its request card in the rail says which file, its size, the page and why; Allow sends it.
#[gpui_kit::test]
fn a_held_upload_says_its_file_its_page_and_why_in_the_request_card(cx: &mut TestAppContext) {
    let user = user_without_display();
    let (id, mcp) = browsing(&user);
    let mut chooser = script();
    chooser["answers"]["browser_click"] = json!({"text": "clicked", "chooser": true});
    std::fs::write(user.path("browser-script.json"), chooser.to_string()).unwrap();
    user.call("agent.mode", json!({"agent": id, "mode": "ask"}))
        .unwrap();
    open_page(&mcp);
    act(
        &mcp,
        "browser_click",
        json!({"element": "Attach", "target": "e3"}),
    );
    let elsewhere = user.path("elsewhere");
    std::fs::create_dir_all(&elsewhere).unwrap();
    std::fs::write(elsewhere.join("photo.png"), "a picture of the parcel").unwrap();
    let asked = mcp.call(
        "conn_browser",
        json!({"action": "browser_file_upload",
            "arguments": {"paths": [elsewhere.join("photo.png")]}}),
    );
    let number: u64 = asked
        .text
        .strip_prefix("Waiting for the user's approval, request #")
        .and_then(|rest| rest.split_once('.'))
        .map(|(number, _)| number.parse().unwrap())
        .unwrap_or_else(|| panic!("not held: {}", asked.text));

    let (shell, cx) = window(&user, cx);
    open(&shell, cx, &id);
    let details = format!("approval-details-{number}");
    until(&shell, cx, "the request's card", |cx| present(cx, &details));
    settle(cx);
    cx.update(|window, cx| window.click(details, cx));
    settle(cx);
    let reason = format!("approval-why-{number}");
    let said = label(cx, reason).unwrap();
    for word in [
        "photo.png",
        "23 bytes",
        "https://shop.example.com/products",
        "outside your place",
    ] {
        assert!(said.contains(word), "{word}: {said}");
    }
    assert_eq!(
        label(cx, format!("approval-class-{number}")).as_deref(),
        Some("Always asks")
    );

    cx.update(|window, cx| window.click(format!("allow-{number}"), cx));
    let sent = || {
        std::fs::read_to_string(user.path("browser-log.jsonl"))
            .unwrap_or_default()
            .lines()
            .any(|line| line.contains("\"upload\"") && line.contains("a picture of the parcel"))
    };
    until(&shell, cx, "the file allowed is sent", |_| sent());
}

// ── Every tab its card (#1801) ────────────────────────────────────────────────────────────────

/// The second tab of the server's own browser.
const SECOND_TAB: &str = "browser/default#2";

/// The agent's `browser_tabs` with `arguments` in the browser of the connection `connection`.
fn tabs_in(mcp: &Mcp, connection: &str, arguments: Value) {
    let answer = mcp.call(
        &format!("conn_{connection}"),
        json!({"action": "browser_tabs", "arguments": arguments}),
    );
    assert!(!answer.error, "{}", answer.text);
}

/// The agent opens the help in a new tab of the browser of `connection`, which it selects.
fn new_tab(mcp: &Mcp, connection: &str) {
    tabs_in(
        mcp,
        connection,
        json!({"action": "new", "url": "https://shop.example.com/help"}),
    );
}

/// The tabs of the browser of the connection `name`, as the rail has them.
fn tabs_of(page: &Entity<SessionPage>, cx: &mut VisualTestContext, name: &str) -> Vec<BrowserCard> {
    cards(page, cx)
        .into_iter()
        .find(|card| card.name == name)
        .map(|card| card.pages())
        .unwrap_or_default()
}

/// The height of the row of the tab `key` in its browser's list.
fn tab_height(cx: &mut VisualTestContext, key: &str) -> gpui_kit::Pixels {
    cx.update(|window, _| {
        window
            .find(format!("browser-tab-item-{key}"))
            .bounds()
            .size
            .height
    })
}

/// The calls of the server of `browser` that selected a tab: the agent's alone.
fn selections(user: &User) -> usize {
    std::fs::read_to_string(user.path("browser-log.jsonl"))
        .unwrap_or_default()
        .lines()
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .filter(|line| {
            line["event"] == "call"
                && line["tool"] == "browser_tabs"
                && line["arguments"]["action"] == "select"
        })
        .count()
}

/// One frame drawn, the clock where it was.
fn one_frame(cx: &mut VisualTestContext) {
    cx.update(|window, cx| window.simulate_next_frame(cx));
    cx.run_until_parked();
}

#[gpui_kit::test]
fn a_second_tab_the_agent_opens_shows_as_a_second_card_under_its_browser(cx: &mut TestAppContext) {
    let (user, _wayland) = user();
    let (id, mcp) = browsing(&user);
    open_page(&mcp);
    let (shell, cx) = window(&user, cx);
    let shown = open(&shell, cx, &id);
    until(&shell, cx, "the first tab", |cx| {
        tabs_of(&shown, cx, "browser").len() == 1
    });
    settle(cx);
    assert_eq!(
        label(cx, format!("browser-name-{CARD}")).unwrap(),
        "browser"
    );
    // Alone, the tab needs no mark to tell it from another.
    assert!(label(cx, format!("browser-current-{TAB}")).is_none());

    new_tab(&mcp, "browser");
    until(&shell, cx, "the second tab's card", |cx| {
        present(cx, &format!("browser-tab-{SECOND_TAB}"))
    });
    // It unfolds under its browser.
    one_frame(cx);
    let start = tab_height(cx, SECOND_TAB);
    cx.executor()
        .advance_clock(gpui_design_system::motion::PANEL / 3);
    one_frame(cx);
    let part = tab_height(cx, SECOND_TAB);
    settle(cx);
    let whole = tab_height(cx, SECOND_TAB);
    assert!(start < part && part < whole, "{start:?} {part:?} {whole:?}");
    assert_eq!(
        label(cx, format!("browser-title-{SECOND_TAB}")).unwrap(),
        "Help · Invented shop"
    );
    assert_eq!(
        label(cx, format!("browser-url-{SECOND_TAB}")).unwrap(),
        "https://shop.example.com/help"
    );
    assert!(present(cx, &format!("browser-thumb-{SECOND_TAB}")));
    assert!(
        label(cx, format!("browser-changed-{SECOND_TAB}"))
            .unwrap()
            .starts_with("after tabs · ")
    );
    // The first keeps its page; the agent's tab is the new one.
    assert_eq!(
        label(cx, format!("browser-title-{TAB}")).unwrap(),
        "Delivery · Invented shop"
    );
    assert_eq!(
        label(cx, format!("browser-current-{SECOND_TAB}")).unwrap(),
        "current"
    );
    assert!(label(cx, format!("browser-current-{TAB}")).is_none());
    // The browser is said once, on its line: one state, one Show.
    assert_eq!(label(cx, "rail-browser-heading-count").unwrap(), "2");
    assert_eq!(
        label(cx, format!("browser-state-{CARD}")).unwrap(),
        "headless"
    );
    assert_eq!(label(cx, format!("browser-toggle-{CARD}")).unwrap(), "Show");
    assert!(label(cx, format!("browser-toggle-{SECOND_TAB}")).is_none());
}

#[gpui_kit::test]
fn a_tab_the_agent_closes_leaves_the_panel(cx: &mut TestAppContext) {
    let (user, _wayland) = user();
    let (id, mcp) = browsing(&user);
    open_page(&mcp);
    new_tab(&mcp, "browser");
    let (shell, cx) = window(&user, cx);
    let shown = open(&shell, cx, &id);
    until(&shell, cx, "two tabs", |cx| {
        tabs_of(&shown, cx, "browser").len() == 2
    });
    settle(cx);
    let whole = tab_height(cx, TAB);

    tabs_in(&mcp, "browser", json!({"action": "close", "index": 0}));
    until(&shell, cx, "the first tab closed", |cx| {
        tabs_of(&shown, cx, "browser").len() == 1
    });
    // It folds away, then is gone; the other stays.
    one_frame(cx);
    assert!(
        present(cx, &format!("browser-tab-{TAB}")),
        "it left at once"
    );
    cx.executor()
        .advance_clock(gpui_design_system::motion::PANEL / 2);
    one_frame(cx);
    assert!(tab_height(cx, TAB) < whole);
    settle(cx);
    assert!(!present(cx, &format!("browser-tab-{TAB}")));
    assert!(present(cx, &format!("browser-tab-{SECOND_TAB}")));
    assert_eq!(label(cx, "rail-browser-heading-count").unwrap(), "1");
    // Alone again, its mark folds away.
    assert!(label(cx, format!("browser-current-{SECOND_TAB}")).is_none());
}

/// Another session of `app`, in Full, on the same browser as `browsing`'s: its id and its MCP
/// client.
fn other_session(user: &User) -> (String, Mcp) {
    let opened = user.received_requests("session/new").len();
    let answer = user
        .call("agent.run", json!({"project": "app", "message": "start"}))
        .unwrap();
    let id = answer["agent"]["id"].as_str().unwrap().to_owned();
    let (url, authorization) = server_of(user, opened);
    user.call("agent.mode", json!({"agent": id, "mode": "full"}))
        .unwrap();
    (id, Mcp::initialize(&url, &authorization))
}

#[gpui_kit::test]
fn a_tab_closed_as_its_child_ends_folds_away_from_the_panel(cx: &mut TestAppContext) {
    let (user, _wayland) = user();
    let (id, mcp) = browsing(&user);
    open_page(&mcp);
    // A child of the session opens the second tab of the same browser (#1846, #1937).
    let (child, child_mcp) = child_of(&user, &mcp, "help");
    new_tab(&child_mcp, "browser");
    let (shell, cx) = window(&user, cx);
    let shown = open(&shell, cx, &id);
    until(&shell, cx, "two tabs", |cx| {
        tabs_of(&shown, cx, "browser").len() == 2
    });
    settle(cx);
    let whole = tab_height(cx, SECOND_TAB);

    user.call("agent.stop", json!({"agent": child})).unwrap();
    until(&shell, cx, "the child's tab closed", |cx| {
        tabs_of(&shown, cx, "browser").len() == 1
    });
    // It folds away as any tab that closes, then is gone; the session's own stays.
    one_frame(cx);
    assert!(
        present(cx, &format!("browser-tab-{SECOND_TAB}")),
        "it left at once"
    );
    cx.executor()
        .advance_clock(gpui_design_system::motion::PANEL / 2);
    one_frame(cx);
    assert!(tab_height(cx, SECOND_TAB) < whole);
    settle(cx);
    assert!(!present(cx, &format!("browser-tab-{SECOND_TAB}")));
    assert!(present(cx, &format!("browser-tab-{TAB}")));
    assert_eq!(label(cx, "rail-browser-heading-count").unwrap(), "1");
}

#[gpui_kit::test]
fn the_current_tab_is_marked_and_follows_the_agent_s_tab_selection(cx: &mut TestAppContext) {
    let (user, _wayland) = user();
    let (id, mcp) = browsing(&user);
    open_page(&mcp);
    new_tab(&mcp, "browser");
    let (shell, cx) = window(&user, cx);
    let shown = open(&shell, cx, &id);
    until(&shell, cx, "two tabs, the second the agent's", |cx| {
        let tabs = tabs_of(&shown, cx, "browser");
        tabs.len() == 2 && tabs[1].current
    });
    settle(cx);
    assert_eq!(
        label(cx, format!("browser-current-{SECOND_TAB}")).unwrap(),
        "current"
    );

    tabs_in(&mcp, "browser", json!({"action": "select", "index": 0}));
    until(&shell, cx, "the first is the agent's", |cx| {
        tabs_of(&shown, cx, "browser")[0].current
    });
    // The mark fades from the one to the other.
    one_frame(cx);
    assert!(present(cx, &format!("browser-current-{TAB}")));
    assert!(present(cx, &format!("browser-current-{SECOND_TAB}")));
    settle(cx);
    assert_eq!(
        label(cx, format!("browser-current-{TAB}")).unwrap(),
        "current"
    );
    assert!(label(cx, format!("browser-current-{SECOND_TAB}")).is_none());
}

#[gpui_kit::test]
fn the_large_view_of_a_background_tab_shows_that_tab_and_leaves_the_agent_s_current_tab_unchanged(
    cx: &mut TestAppContext,
) {
    let (user, _wayland) = user();
    let (id, mcp) = browsing(&user);
    open_page(&mcp);
    new_tab(&mcp, "browser");
    let (shell, cx) = window(&user, cx);
    let shown = open(&shell, cx, &id);
    until(&shell, cx, "two tabs", |cx| {
        tabs_of(&shown, cx, "browser").len() == 2
    });
    settle(cx);

    // The first tab, in the background, opens in the larger view.
    cx.update(|window, cx| window.click(format!("browser-thumb-{TAB}"), cx));
    settle(cx);
    shown.read_with(cx, |page, cx| {
        assert_eq!(
            page.browsers(cx).read(cx).viewing().map(|card| card.key()),
            Some(TAB.to_owned())
        );
    });
    assert_eq!(
        label(cx, "browser-view-url").unwrap(),
        "https://shop.example.com/products"
    );
    until(&shell, cx, "the helper streams that tab", |_| {
        std::fs::read_to_string(user.path("browser-log.jsonl"))
            .unwrap_or_default()
            .lines()
            .filter_map(|line| serde_json::from_str::<Value>(line).ok())
            .any(|verb| verb["verb"] == "watch" && verb["index"] == 0)
    });
    // The page at the view's size: the picture fills its box.
    until(&shell, cx, "that tab at the view's size", |cx| {
        shown.read_with(cx, |page, cx| {
            let list = page.browsers(cx).read(cx);
            match (list.live_frame(), list.live_size()) {
                (Some(frame), Some(size)) => (frame.width, frame.height) == size,
                _ => false,
            }
        })
    });
    // A click in it goes to that page.
    cx.update(|window, cx| {
        window.click_at(
            format!("browser-view-picture-{TAB}"),
            gpui_kit::point(px(100.), px(50.)),
            cx,
        )
    });
    until(&shell, cx, "the click reached that page", |_| {
        live_verbs(&user)
            .iter()
            .any(|verb| verb["verb"] == "up" && verb["page"] == "https://shop.example.com/products")
    });
    // Nothing selected it: the agent's next action goes to its own tab.
    assert_eq!(selections(&user), 0);
    open_page(&mcp);
    until(&shell, cx, "the agent's tab went to the shop", |cx| {
        let tabs = tabs_of(&shown, cx, "browser");
        tabs[1].url == "https://shop.example.com/products" && tabs[1].current
    });
    assert!(!tabs_of(&shown, cx, "browser")[0].current);
}

#[gpui_kit::test]
fn two_browsers_with_two_tabs_each_show_four_cards_in_two_groups(cx: &mut TestAppContext) {
    let (user, _wayland) = user();
    let (id, mcp) = browsing(&user);
    second_browser(&user, "browser2");
    open_page(&mcp);
    open_second(&mcp);
    new_tab(&mcp, "browser");
    new_tab(&mcp, "browser2");
    let (shell, cx) = window(&user, cx);
    let shown = open(&shell, cx, &id);
    until(&shell, cx, "two browsers of two tabs", |cx| {
        tabs_of(&shown, cx, "browser").len() == 2 && tabs_of(&shown, cx, "browser2").len() == 2
    });
    settle(cx);
    assert_eq!(label(cx, "rail-browser-heading-count").unwrap(), "4");
    for browser in ["browser", "browser2"] {
        let group = format!("browser-card-{browser}/default");
        let at = cx.update(|window, _| window.find(group.clone()).bounds());
        assert_eq!(
            label(cx, format!("browser-name-{browser}/default")).unwrap(),
            browser
        );
        // Each tab's card is inside its browser's group.
        for tab in [1, 2] {
            let card = cx.update(|window, _| {
                window
                    .find(format!("browser-tab-{browser}/default#{tab}"))
                    .bounds()
            });
            assert!(
                at.origin.y <= card.origin.y && card.bottom() <= at.bottom(),
                "{browser}#{tab}: {card:?} outside {at:?}"
            );
        }
    }
}

// ── A session's own tabs (#1937) ─────────────────────────────────────────────────────────────

/// A child of the session of `mcp`, titled `title`: its id and its MCP client.
fn child_of(user: &User, mcp: &Mcp, title: &str) -> (String, Mcp) {
    let opened = user.received_requests("session/new").len();
    let launched = mcp.call(
        "agent_launch",
        json!({"kind": "child", "title": title, "brief": "Read the help."}),
    );
    assert!(!launched.error, "{}", launched.text);
    let (url, authorization) = server_of(user, opened);
    let child = Mcp::initialize(&url, &authorization);
    let id = user.call("agent.list", json!({})).unwrap()["agents"]
        .as_array()
        .unwrap()
        .iter()
        .find(|agent| agent["title"] == title)
        .and_then(|agent| agent["id"].as_str())
        .unwrap()
        .to_owned();
    (id, child)
}

/// What the window opens with the system's handler, recorded instead of opened.
fn recording_opener(
    shell: &Entity<Shell>,
    cx: &mut VisualTestContext,
) -> Arc<std::sync::Mutex<Vec<PathBuf>>> {
    let opened: Arc<std::sync::Mutex<Vec<PathBuf>>> = Default::default();
    let given = opened.clone();
    shell.update(cx, |s, _| {
        s.set_opener(Arc::new(move |path: &Path| {
            given.lock().unwrap().push(path.to_owned())
        }))
    });
    opened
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

#[gpui_kit::test]
fn a_session_s_panel_shows_its_own_tab_and_never_another_session_s(cx: &mut TestAppContext) {
    let (user, _wayland) = user();
    let (id, mcp) = browsing(&user);
    open_page(&mcp);
    // Another session acts in the same browser: in a tab of its own.
    let (_other, other_mcp) = other_session(&user);
    act(
        &other_mcp,
        "browser_navigate",
        json!({"url": "https://shop.example.com/help"}),
    );
    let (shell, cx) = window(&user, cx);
    let shown = open(&shell, cx, &id);
    until(&shell, cx, "the session's tab", |cx| {
        tabs_of(&shown, cx, "browser").len() == 1
    });
    settle(cx);
    assert!(present(cx, &format!("browser-tab-{TAB}")));
    assert!(!present(cx, &format!("browser-tab-{SECOND_TAB}")));
    assert_ne!(
        label(cx, format!("browser-url-{TAB}")).unwrap(),
        "https://shop.example.com/help"
    );
    assert_eq!(label(cx, "rail-browser-heading-count").unwrap(), "1");
}

#[gpui_kit::test]
fn a_child_s_tab_shows_under_its_name_in_its_root_s_panel(cx: &mut TestAppContext) {
    let (user, _wayland) = user();
    let (id, mcp) = browsing(&user);
    open_page(&mcp);
    let (shell, cx) = window(&user, cx);
    let shown = open(&shell, cx, &id);
    until(&shell, cx, "the session's tab", |cx| {
        tabs_of(&shown, cx, "browser").len() == 1
    });
    settle(cx);
    let heading = format!("browser-group-{CARD}|group|help");
    assert!(!present(cx, &heading));

    let (_child, child_mcp) = child_of(&user, &mcp, "help");
    new_tab(&child_mcp, "browser");
    until(&shell, cx, "the child's heading", |cx| {
        present(cx, &heading)
    });
    // The heading unfolds with the child's tab, after the root's own.
    one_frame(cx);
    let item = format!("browser-tab-item-{CARD}|group|help");
    let height = |cx: &mut VisualTestContext| {
        cx.update(|window, _| window.find(item.clone()).bounds().size.height)
    };
    let start = height(cx);
    settle(cx);
    assert!(start < height(cx), "{start:?} {:?}", height(cx));
    assert_eq!(label(cx, heading.clone()).unwrap(), "help");
    let (root_tab, child_tab, under) = cx.update(|window, _| {
        (
            window.find(format!("browser-tab-{TAB}")).bounds(),
            window.find(format!("browser-tab-{SECOND_TAB}")).bounds(),
            window.find(heading.clone()).bounds(),
        )
    });
    assert!(root_tab.bottom() <= under.origin.y && under.bottom() <= child_tab.origin.y);
}

#[gpui_kit::test]
fn a_tab_s_address_opens_in_the_user_s_browser_and_copies(cx: &mut TestAppContext) {
    let (user, _wayland) = user();
    let (id, mcp) = browsing(&user);
    open_page(&mcp);
    let (shell, cx) = window(&user, cx);
    let opened = recording_opener(&shell, cx);
    let shown = open(&shell, cx, &id);
    until(&shell, cx, "the session's tab", |cx| {
        tabs_of(&shown, cx, "browser").len() == 1
    });
    settle(cx);
    let url = tabs_of(&shown, cx, "browser")[0].url.clone();
    assert!(url.starts_with("https://"), "{url}");
    // Tall enough for the rail to draw the address, which a click needs.
    cx.simulate_resize(size(px(1280.), px(1600.)));
    settle(cx);
    // Its tooltip holds the whole address: this machine's, it names none.
    assert_eq!(label(cx, format!("browser-address-{TAB}")).unwrap(), url);

    cx.update(|window, cx| window.click(format!("browser-link-{TAB}"), cx));
    settle(cx);
    assert_eq!(*opened.lock().unwrap(), [PathBuf::from(&url)]);

    cx.update(|window, cx| window.click(format!("browser-copy-{TAB}"), cx));
    settle(cx);
    assert_eq!(
        cx.read_from_clipboard().and_then(|item| item.text()),
        Some(url)
    );
    assert!(toasts(&shell, cx).contains(&"Copied".to_owned()));
}
