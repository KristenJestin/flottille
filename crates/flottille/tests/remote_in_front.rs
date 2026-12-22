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
    let user = User::with_fake_agent();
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
    _hub: TestHub,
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
    let (hub, pc, server) = pc_and_server_on(Machine::new(), user);
    Some(Desk {
        _hub: hub,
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

#[test]
fn a_bot_whose_page_is_in_front_on_another_machine_is_read_at_once_and_rings_nothing() {
    let Some(desk) = desk() else {
        return;
    };
    let bot = bot(&desk.server);
    let window = Window::open(&desk.pc.user, true, Some(&row(&bot)));
    eventually("the server knows its page is in front", || {
        elsewhere(&desk.server) == json!([{"machine": "pc", "session": bot}])
    });

    let told = tell(&desk.server, &bot, "status", 1);
    assert!(told["read_at"].is_number(), "read as it arrives: {told}");

    // Its window closed, its next message waits for the user and rings: the first never did.
    drop(window);
    eventually("the server knows it is left", || {
        elsewhere(&desk.server) == json!([])
    });
    let told = tell(&desk.server, &bot, "finish the export", 2);
    assert!(told["read_at"].is_null(), "{told}");
    let rang = desk.desktop.wait_for(1);
    assert_eq!(rang.len(), 1, "{rang:?}");
    assert_eq!(rang[0].body, "Merged.", "{rang:?}");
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
    let opened = user.received_requests("session/new").len();
    let started = user
        .call("agent.run", json!({"project": "app", "message": "hello"}))
        .unwrap();
    let id = started["agent"]["id"].as_str().unwrap().to_owned();
    let (url, authorization) = server_of(user, opened);
    eventually("its first turn", || {
        user.call("agent.show", json!({"agent": id})).unwrap()["agent"]["state"] == "idle"
    });
    let mcp = Mcp::initialize(&url, &authorization);

    let mut window = Window::open(&desk.pc.user, true, Some(&row(&id)));
    eventually("the server knows its page is in front", || {
        elsewhere(&desk.server) == json!([{"machine": "pc", "session": id}])
    });
    // A read the gate holds for the user: a request, which rings.
    mcp.call("fs_read", json!({"path": ".env"}));
    eventually("the first request", || {
        rows(&desk.server, "request").len() == 1
    });

    // The pc's window no longer focused, the next one rings: the first never did.
    window.tell(false, Some(&row(&id)));
    eventually("the server knows it is left", || {
        elsewhere(&desk.server) == json!([])
    });
    mcp.call("fs_read", json!({"path": "keys/.env"}));
    let rang = desk.desktop.wait_for(1);
    assert_eq!(rang.len(), 1, "{rang:?}");
    assert!(rang[0].body.contains("keys/.env"), "{rang:?}");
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
