//! What is in front on one machine is in sight for every machine (#2128, `docs/remote.md`,
//! `in_front`): a bot or a session of the server whose page is in front in a focused window of the
//! pc notifies there as if that window were the server's. A hub served in the test on 127.0.0.1
//! and two daemons, each with its own temporary HOME and XDG folders and fake agents; on the
//! server, a private `dbus-daemon` with a fake notification server and a fake audio sink. A window
//! is a connection that says its presence.

use crate::common;
use crate::remote::{Machine, TestHub, eventually, pair, pc_and_server_on};

use std::time::Duration;

use common::User;
use common::desktop::{self, Bus, Notifications, Window};
use common::mcp::{Mcp, server_of};
use serde_json::{Value, json};

/// The server's user: its bot tells `Exported.` to `status`, `Merged.` to `finish the export`.
fn server_user() -> User {
    let user = User::with_fake_agent().without_reports();
    let tells = |text: &str| json!({"mcp": {"tool": "tell", "arguments": {"text": text}}});
    user.fake_script(json!({"turns": [
        {"when": "status", "do": [tells("Exported."), {"say": "Told the user."}]},
        {"when": "finish the export", "do": [tells("Merged."), {"say": "Told the user."}]}
    ]}));
    user
}

/// The server's desktop and the two machines, linked: `None` when this machine has no
/// `dbus-daemon`.
struct Desk {
    hub: TestHub,
    pc: Machine,
    server: Machine,
    _bus: Bus,
    desktop: Notifications,
}

fn desk() -> Option<Desk> {
    let user = server_user();
    let bus = Bus::start(&user)?;
    let desktop = Notifications::start(&bus, &["actions", "body"]);
    desktop::with_fake_audio(&user);
    let (hub, pc, server) = pc_and_server_on(
        Machine::of(User::new().with_env("FLOTTILLE_TEST_CLOCK", "1")),
        user,
    );
    Some(Desk {
        hub,
        pc,
        server,
        _bus: bus,
        desktop,
    })
}

/// The bot Ada on `machine`: its id.
fn bot(machine: &Machine) -> String {
    let made = machine
        .user
        .call(
            "bot.create",
            json!({"name": "Ada", "look": {"colour": "#4f8cf7"}, "mode": "full"}),
        )
        .unwrap();
    made["bot"]["id"].as_str().unwrap().to_owned()
}

fn rows(machine: &Machine, kind: &str) -> Vec<Value> {
    machine.user.call("notifications.list", json!({})).unwrap()["notifications"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|row| row["kind"] == kind)
        .cloned()
        .collect()
}

/// Sends the bot `message`: the row of what it tells, the `count`th of the centre.
fn tell(machine: &Machine, bot: &str, message: &str, count: usize) -> Value {
    machine
        .user
        .call("bot.send", json!({"bot": bot, "message": message}))
        .unwrap();
    eventually("the bot told the user", || {
        rows(machine, "told").len() == count
    });
    rows(machine, "told").pop().unwrap()
}

/// What `machine` knows is in front on the others.
fn elsewhere(machine: &Machine) -> Value {
    machine
        .user
        .call("notifications.status", json!({}))
        .unwrap()["elsewhere"]
        .clone()
}

/// The row of the server's session or bot `id` in the pc's window.
fn row(id: &str) -> String {
    format!("{id}@server")
}

/// Until the server knows the page of its `id` is in front on the pc.
fn known(desk: &Desk, id: &str) {
    eventually("the server knows its page is in front", || {
        elsewhere(&desk.server) == json!([{"machine": "pc", "session": id}])
    });
}

/// Until the server knows nothing of its is in front on the pc.
fn left(desk: &Desk) {
    eventually("the server knows it is left", || {
        elsewhere(&desk.server) == json!([])
    });
}

/// The pc's window, focused on the page of the server's `id`, the user at it, once the server
/// knows.
fn shown(desk: &Desk, id: &str) -> Window {
    let window = Window::open(&desk.pc.user, true, Some(&row(id)));
    known(desk, id);
    window
}

#[test]
fn a_bot_whose_page_is_in_front_on_another_machine_is_read_at_once_and_rings_nothing() {
    let Some(desk) = desk() else {
        return;
    };
    let bot = bot(&desk.server);
    let window = shown(&desk, &bot);

    let told = tell(&desk.server, &bot, "status", 1);
    assert!(told["read_at"].is_number(), "read as it arrives: {told}");

    // Its window closed, its next message waits for the user and rings: the first never did.
    drop(window);
    left(&desk);
    let told = tell(&desk.server, &bot, "finish the export", 2);
    assert!(told["read_at"].is_null(), "{told}");
    let rang = desk.desktop.wait_for(1);
    assert_eq!(rang.len(), 1, "{rang:?}");
    assert_eq!(rang[0].body, "Merged.", "{rang:?}");
}

#[test]
fn a_page_the_user_left_on_another_machine_rings_until_their_next_input() {
    let Some(desk) = desk() else {
        return;
    };
    let bot = bot(&desk.server);
    let mut window = shown(&desk, &bot);

    // Two minutes with no input on the pc: its window is focused still, nobody is there.
    desk.pc
        .user
        .call("test.advance", json!({"ms": 2 * 60_000}))
        .unwrap();
    window.tell(true, Some(&row(&bot)));
    left(&desk);
    let watch = desk.pc.user.watch(&["--after", "0"]);
    let told = tell(&desk.server, &bot, "status", 1);
    assert!(told["read_at"].is_null(), "{told}");
    // It rings in the pc's window, the last used, as one of the pc's own would (#2332).
    let rang = watch.until(|event| event["name"] == "notification.rang");
    assert_eq!(rang.last().unwrap()["data"]["session"], row(&bot));

    // Back at the first input: what arrived meanwhile is read.
    Window::input(&desk.pc.user);
    known(&desk, &bot);
    eventually("what arrived meanwhile is read", || {
        rows(&desk.server, "told")[0]["read_at"].is_number()
    });
    let told = tell(&desk.server, &bot, "finish the export", 2);
    assert!(told["read_at"].is_number(), "{told}");
}

#[test]
fn a_page_in_front_is_forgotten_with_the_link_and_told_again_with_the_next() {
    let Some(mut desk) = desk() else {
        return;
    };
    let bot = bot(&desk.server);
    let _window = shown(&desk, &bot);

    desk.hub.stop();
    left(&desk);
    let told = tell(&desk.server, &bot, "status", 1);
    assert!(told["read_at"].is_null(), "{told}");
    assert_eq!(desk.desktop.wait_for(1)[0].body, "Exported.");

    // The user still at the page, linked again: nothing was opened nor left meanwhile.
    Window::input(&desk.pc.user);
    desk.hub.start_again();
    desk.server.wait_for("pc", "online");
    known(&desk, &bot);
    let told = tell(&desk.server, &bot, "finish the export", 2);
    assert!(told["read_at"].is_number(), "{told}");
}

#[test]
fn a_machine_that_becomes_a_viewer_has_nothing_in_front_any_more() {
    let Some(desk) = desk() else {
        return;
    };
    let bot = bot(&desk.server);
    let _window = shown(&desk, &bot);

    desk.hub
        .with_hub(|hub| hub.change_role("pc", flottille_link::Role::Viewer))
        .unwrap();
    left(&desk);

    let told = tell(&desk.server, &bot, "status", 1);
    assert!(told["read_at"].is_null(), "{told}");
    assert_eq!(desk.desktop.wait_for(1)[0].body, "Exported.");
}

/// A session of `app` on the server, its first turn ended: its id and its MCP session.
fn session(user: &User) -> (String, Mcp) {
    let opened = user.received_requests("session/new").len();
    let started = user
        .call("agent.run", json!({"project": "app", "message": "hello"}))
        .unwrap();
    let id = started["agent"]["id"].as_str().unwrap().to_owned();
    let (url, authorization) = server_of(user, opened);
    eventually("its first turn", || {
        user.call("agent.show", json!({"agent": id})).unwrap()["agent"]["state"] == "idle"
    });
    (id, Mcp::initialize(&url, &authorization))
}

#[test]
fn a_session_whose_page_is_in_front_on_another_machine_rings_nothing() {
    let Some(desk) = desk() else {
        return;
    };
    let user = &desk.server.user;
    let folder = user.path("work/app");
    user.git_init(&folder);
    std::fs::write(folder.join("README.md"), "app\n").unwrap();
    user.git(&folder, &["add", "."]);
    user.git(&folder, &["commit", "--quiet", "-m", "start"]);
    user.call("project.add", json!({"folder": folder, "name": "app"}))
        .unwrap();
    let (id, mcp) = session(user);
    let (_, other) = session(user);
    let mut window = shown(&desk, &id);

    // Reads the gate holds for the user: requests, which ring. The daemon decides them in order:
    // that the other session's rang, in the pc's window (#2332), says the first was left alone.
    let watch = desk.pc.user.watch(&["--after", "0"]);
    mcp.call("fs_read", json!({"path": "seen/.env"}));
    other.call("fs_read", json!({"path": "other/.env"}));
    let events = watch.until(|event| event["name"] == "notification.rang");
    let rang = events.last().unwrap();
    let excerpt = rang["data"]["excerpt"].as_str().unwrap();
    assert!(excerpt.ends_with("\nother/.env"), "{rang}");
    assert!(desk.desktop.notified().is_empty());

    // The pc's window no longer focused, the session's next one rings, on the server's desktop:
    // the pc has none.
    window.tell(false, Some(&row(&id)));
    left(&desk);
    mcp.call("fs_read", json!({"path": "left/.env"}));
    let rang = desk.desktop.wait_for(1);
    assert_eq!(rang.len(), 1, "{rang:?}");
    assert!(rang[0].body.contains("left/.env"), "{rang:?}");

    // Back at it: its requests are read, as when its page is opened; the other session's is not.
    window.tell(true, Some(&row(&id)));
    known(&desk, &id);
    eventually("its requests are read", || {
        rows(&desk.server, "request")
            .iter()
            .all(|row| row["read_at"].is_number() == (row["session"] == id.as_str()))
    });
}

#[test]
fn a_page_in_front_on_a_viewer_marks_nothing_read() {
    let hub = TestHub::new();
    let server = Machine::of(server_user());
    let tablet = Machine::new();
    pair(&hub, &server, "server", "runner");
    pair(&hub, &tablet, "tablet", "viewer");
    server.wait_for("tablet", "online");
    tablet.wait_for("server", "online");
    let bot = bot(&server);
    let _window = Window::open(&tablet.user, true, Some(&row(&bot)));
    // Long enough for it to be told, were it kept.
    std::thread::sleep(Duration::from_secs(2));

    assert_eq!(elsewhere(&server), json!([]));
    let told = tell(&server, &bot, "status", 1);
    assert!(told["read_at"].is_null(), "{told}");
}
