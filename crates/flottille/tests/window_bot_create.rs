//! A bot another bot created, in the window (`docs/bots.md`, "The bots it creates"): its page says
//! once, at the top of its conversation, who created it, a line that enters as every line of the
//! conversation does. On GPUI's test platform in front of a real daemon whose agents are the fake
//! ACP agent, with a throwaway user. No window opens on a screen.

use crate::common;

use std::sync::Arc;
use std::time::{Duration, Instant};

use common::User;
use common::mcp::{Mcp, server_of};
use flottille_window::Shell;
use gpui_kit::test::{TestQueryExt as _, TestWindowExt as _};
use gpui_kit::{Entity, TestAppContext, VisualTestContext, px, size};
use serde_json::json;

fn user() -> User {
    let user = User::with_fake_agent().with_env("FLOTTILLE_TEST_CLOCK", "1");
    user.fake_script(json!({"turns": [
        {"when": "hello", "do": [{"say": "Hello."}]},
        {"when": "Watch the nightly build.", "do": [{"say": "I will watch it."}]}
    ]}));
    std::fs::write(user.path("os-release"), "NAME=Test\nID=test\n").unwrap();
    let folder = user.path("work/app");
    user.git_init(&folder);
    std::fs::write(folder.join("README.md"), "app\n").unwrap();
    user.git(&folder, &["add", "README.md"]);
    user.git(&folder, &["commit", "--quiet", "-m", "start"]);
    user.call("project.add", json!({"folder": folder, "name": "app"}))
        .unwrap();
    user
}

fn eventually(what: &str, check: impl Fn() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(20);
    while !check() {
        assert!(Instant::now() < deadline, "{what} never happened");
        std::thread::sleep(Duration::from_millis(25));
    }
}

/// The bot Ada, in Full, once it answered its first message: its MCP session.
fn ada(user: &User) -> Mcp {
    let made = user
        .call(
            "bot.create",
            json!({"name": "Ada", "look": {"colour": "#4f8cf7"}, "mode": "full"}),
        )
        .unwrap();
    let id = made["bot"]["id"].as_str().unwrap().to_owned();
    let opened = user.received_requests("session/new").len();
    user.call("bot.send", json!({"bot": id, "message": "hello"}))
        .unwrap();
    let (url, authorization) = server_of(user, opened);
    eventually("Ada's answer", || {
        user.call("agent.show", json!({"agent": id})).unwrap()["agent"]["state"] == "idle"
    });
    Mcp::initialize(&url, &authorization)
}

fn window<'a>(
    user: &User,
    cx: &'a mut TestAppContext,
) -> (Entity<Shell>, &'a mut VisualTestContext) {
    let env = gpui_design_system::omarchy::Environment {
        os_release: user.path("os-release"),
        state_home: user.path("state"),
    };
    cx.update(|cx| flottille_window::init_with(env, cx));
    let connect: flottille_window::link::Connect = Arc::new(user.connector());
    let (shell, cx) = cx.add_window_view(|window, cx| Shell::new_polled(connect, window, cx));
    cx.simulate_resize(size(px(1280.), px(1600.)));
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
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        step(shell, cx);
        if check(cx) {
            return;
        }
        assert!(Instant::now() < deadline, "{what} never happened");
        std::thread::sleep(Duration::from_millis(25));
    }
}

/// The top edge of the element labelled `label`, when it is drawn.
fn top_of(cx: &mut VisualTestContext, label: &str) -> Option<f32> {
    cx.update(|window, _| {
        window
            .try_find_by_label(label)
            .map(|found| f32::from(found.bounds().origin.y))
    })
}

#[gpui_kit::test]
fn a_created_bot_says_once_who_created_it_on_its_page(cx: &mut TestAppContext) {
    let user = user();
    let mcp = ada(&user);
    let made = mcp.call(
        "bot_create",
        json!({"name": "Nova", "instructions": "Watch the nightly build.",
            "first_message": "Watch the nightly build."}),
    );
    assert!(!made.error, "{}", made.text);
    let nova = user.call("bot.list", json!({})).unwrap()["bots"]
        .as_array()
        .unwrap()
        .iter()
        .find(|bot| bot["name"] == "Nova")
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_owned();
    // Its page opens at start, as the default bot's.
    user.call("bot.set", json!({"bot": nova, "default": true}))
        .unwrap();

    let (shell, cx) = window(&user, cx);
    until(&shell, cx, "the line and the first message", |cx| {
        top_of(cx, "Created by Ada").is_some() && top_of(cx, "Watch the nightly build.").is_some()
    });
    // Once, and first: above its first message.
    let found = cx.update(|window, _| window.find_all_by_label("Created by Ada").len());
    assert_eq!(found, 1);
    assert!(top_of(cx, "Created by Ada") < top_of(cx, "Watch the nightly build."));
}

/// The bot asked for has no words of the daemon's: its card says the call itself, its name and its
/// role in it, which nothing else on the card does (#2684).
#[gpui_kit::test]
fn a_bot_asked_for_is_read_whole_on_its_card(cx: &mut TestAppContext) {
    let user = user();
    let mcp = ada(&user);
    let bot = user.call("bot.list", json!({})).unwrap()["bots"][0]["id"].clone();
    user.call(
        "bot.set",
        json!({"bot": bot, "mode": "ask", "default": true}),
    )
    .unwrap();
    let held = mcp.call(
        "bot_create",
        json!({"name": "Nova", "instructions": "Watch the nightly build."}),
    );
    assert!(held.text.starts_with("Waiting for"), "{}", held.text);
    let (shell, cx) = window(&user, cx);
    cx.simulate_resize(size(px(1440.), px(1600.)));
    let call = |cx: &mut VisualTestContext| {
        cx.update(|window, _| {
            window
                .try_find("approval-call-1")
                .and_then(|found| found.label().map(str::to_owned))
        })
    };
    until(&shell, cx, "the card and its call", |cx| call(cx).is_some());
    let said = call(cx).unwrap();
    assert!(
        said.contains("Nova") && said.contains("Watch the nightly build."),
        "{said}"
    );
}
