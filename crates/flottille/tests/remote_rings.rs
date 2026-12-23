//! What rings, rings where the user is (#2332, `docs/remote.md`, `ring`): a bot or a session of the
//! server asks the user, who is at the pc, and the pc's desktop tells them. A hub served in the
//! test on 127.0.0.1 and two daemons, each with its own temporary HOME and XDG folders, a private
//! `dbus-daemon` with a fake notification server and a fake audio sink. A window is a connection
//! that says its presence.

use crate::common;
use crate::remote::{Machine, TestHub, WAIT, eventually, pc_and_server_on};

use std::os::unix::net::UnixListener;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use common::User;
use common::desktop::{self, Bus, Notifications, Notified, Window};
use common::mcp::{Mcp, server_of};
use serde_json::{Value, json};

/// A machine with a desktop: its notification server, and the sounds it played.
struct Screen {
    _bus: Bus,
    desktop: Notifications,
    played: PathBuf,
}

impl Screen {
    fn of(user: &User) -> Option<Screen> {
        let bus = Bus::start(user)?;
        let desktop = Notifications::start(&bus, &["actions", "body"]);
        let played = desktop::with_fake_audio(user);
        Some(Screen {
            _bus: bus,
            desktop,
            played,
        })
    }

    /// What is on the screen now: told, and not closed.
    fn on_it(&self) -> Vec<Notified> {
        let closed = self.desktop.closed();
        let mut told = self.desktop.notified();
        told.retain(|one| !closed.contains(&one.id));
        told
    }

    fn played(&self) -> Vec<String> {
        desktop::played(&self.played)
    }
}

/// The two machines, linked, each with its desktop: `None` when this machine has no `dbus-daemon`.
struct Desk {
    hub: TestHub,
    pc: Machine,
    server: Machine,
    at_pc: Screen,
    at_server: Screen,
}

fn desk_on(pc: User) -> Option<Desk> {
    let server = User::with_fake_agent();
    server.fake_script(json!({"turns": [
        {"when": "status", "do": [
            {"mcp": {"tool": "ask", "arguments": {"question": "Which branch?"}}},
            {"say": "Asked."}]},
        {"when": "again", "do": [
            {"mcp": {"tool": "tell", "arguments": {"text": "Merged."}}},
            {"say": "Told the user."}]}
    ]}));
    let at_pc = Screen::of(&pc)?;
    let at_server = Screen::of(&server)?;
    let (hub, pc, server) = pc_and_server_on(Machine::of(pc), server);
    Some(Desk {
        hub,
        pc,
        server,
        at_pc,
        at_server,
    })
}

fn desk() -> Option<Desk> {
    desk_on(User::new())
}

/// Until the server knows the user is at `machine`.
fn known(desk: &Desk, machine: &str) {
    eventually("the server knows where the user is", || {
        let status = desk.server.user.call("notifications.status", json!({}));
        status.unwrap()["at"] == machine
    });
}

/// The user at the pc, in another program: its window is open, had an input, and lost the focus.
fn at_the_pc(desk: &Desk) -> Window {
    let window = Window::open(&desk.pc.user, false, None);
    Window::input(&desk.pc.user);
    known(desk, "pc");
    window
}

/// The bot Ada of the server: its id.
fn bot(desk: &Desk) -> String {
    let look = json!({"face": {"head": "dome", "colour": "teal"}});
    let made = desk.server.user.call(
        "bot.create",
        json!({"name": "Ada", "look": look, "mode": "ask"}),
    );
    made.unwrap()["bot"]["id"].as_str().unwrap().to_owned()
}

/// Writes `message` to the bot, and waits for the end of its turn.
fn send(desk: &Desk, bot: &str, message: &str) {
    let user = &desk.server.user;
    user.call("bot.send", json!({"bot": bot, "message": message}))
        .unwrap();
    eventually("its turn", || state(user, bot) == "idle");
}

fn state(user: &User, agent: &str) -> String {
    let shown = user.call("agent.show", json!({"agent": agent})).unwrap();
    shown["agent"]["state"].as_str().unwrap().to_owned()
}

/// A session of `app` on the server, its first turn ended: its id and its MCP session.
fn session(desk: &Desk) -> (String, Mcp) {
    let user = &desk.server.user;
    let folder = user.path("work/app");
    if !folder.exists() {
        user.git_init(&folder);
        std::fs::write(folder.join("README.md"), "app\n").unwrap();
        user.git(&folder, &["add", "."]);
        user.git(&folder, &["commit", "--quiet", "-m", "start"]);
        user.call("project.add", json!({"folder": folder, "name": "app"}))
            .unwrap();
    }
    let opened = user.received_requests("session/new").len();
    let started = user
        .call("agent.run", json!({"project": "app", "message": "hello"}))
        .unwrap();
    let id = started["agent"]["id"].as_str().unwrap().to_owned();
    let (url, authorization) = server_of(user, opened);
    eventually("its first turn", || state(user, &id) == "idle");
    (id, Mcp::initialize(&url, &authorization))
}

/// The requests that wait for the user on the server, by their numbers.
fn pending(desk: &Desk) -> Vec<u64> {
    let list = desk.server.user.call("approval.list", json!({})).unwrap();
    let requests = list["requests"].as_array().unwrap();
    (requests.iter())
        .map(|request| request["number"].as_u64().unwrap())
        .collect()
}

/// What became of request `number` of the tree of `root`.
fn state_of(desk: &Desk, root: &str, number: u64) -> Value {
    let list = desk
        .server
        .user
        .call("approval.list", json!({"tree": root}))
        .unwrap();
    let requests = list["requests"].as_array().unwrap();
    requests
        .iter()
        .find(|request| request["number"] == number)
        .unwrap_or_else(|| panic!("no request #{number}: {requests:?}"))["state"]
        .clone()
}

/// A while in which nothing more should come.
fn a_moment() {
    std::thread::sleep(Duration::from_secs(1));
}

#[test]
fn a_question_of_a_bot_elsewhere_rings_on_the_desktop_the_user_is_at() {
    let Some(desk) = desk() else {
        return;
    };
    let bot = bot(&desk);
    let _window = at_the_pc(&desk);

    send(&desk, &bot, "status");

    let told = desk.at_pc.desktop.wait_for(1);
    assert_eq!(told[0].summary, "Asks you a question");
    assert!(told[0].body.contains("Which branch?"), "{told:?}");
    eventually("its sound", || desk.at_pc.played() == ["zen-mention"]);

    // And a message of the bot's, titled by it with its face, a file of the pc's.
    send(&desk, &bot, "again");
    let told = desk.at_pc.desktop.wait_for(2);
    assert_eq!(
        (told[1].summary.as_str(), told[1].body.as_str()),
        ("Ada", "Merged.")
    );
    let face = told[1].hints["image-path"].clone().unwrap();
    let face = std::fs::read(face.strip_prefix("file://").unwrap()).unwrap();
    assert!(face.starts_with(b"\x89PNG"), "its face");

    // Not on its own machine, where nobody is.
    a_moment();
    let there = desk.at_server.desktop.notified();
    assert!(there.is_empty(), "{there:?}");
    assert!(desk.at_server.played().is_empty());
}

#[test]
fn an_answer_from_that_notification_reaches_the_bot() {
    let Some(desk) = desk() else {
        return;
    };
    let (root, _) = session(&desk);
    let bot = bot(&desk);
    let opened = desk.server.user.received_requests("session/new").len();
    send(&desk, &bot, "hello");
    let (url, authorization) = server_of(&desk.server.user, opened);
    let mcp = Mcp::initialize(&url, &authorization);
    let _window = at_the_pc(&desk);

    // A read the bot's mode holds for the user; what it told of its turn is there too.
    mcp.call("session_read", json!({"session": root, "last": 6}));
    let number = pending(&desk)[0];
    let title = format!("Request #{number} waits for you");
    let asked = || {
        let told = desk.at_pc.desktop.notified();
        told.into_iter().find(|one| one.summary == title)
    };
    eventually("it rang on the pc", || asked().is_some());
    let asked = asked().unwrap();
    desk.at_pc.desktop.invoke(asked.id, "deny");

    eventually("the request was denied", || {
        state_of(&desk, &bot, number) == "denied"
    });
    desk.at_pc.desktop.wait_closed(asked.id);
}

#[test]
fn allow_from_that_notification_is_offered_on_what_it_says_whole_and_answers_there() {
    let Some(desk) = desk() else {
        return;
    };
    let (root, mcp) = session(&desk);
    let _window = at_the_pc(&desk);

    mcp.call("fs_read", json!({"path": ".env"}));
    let told = desk.at_pc.desktop.wait_for(1);
    let number = pending(&desk)[0];
    assert!(told[0].body.contains("Read .env"), "{told:?}");
    assert_eq!(told[0].label_of("allow"), Some("Allow"), "{told:?}");
    desk.at_pc.desktop.invoke(told[0].id, "allow");
    eventually("the request was allowed", || {
        state_of(&desk, &root, number) == "allowed"
    });

    // One too long to be said whole offers no Allow, and one said all the same does nothing.
    let long = format!("{}/.env", ["folder"; 24].join("/"));
    mcp.call("fs_read", json!({"path": long}));
    let told = desk.at_pc.desktop.wait_for(2);
    let number = pending(&desk)[0];
    assert_eq!(told[1].label_of("allow"), None, "{told:?}");
    desk.at_pc.desktop.invoke(told[1].id, "allow");
    a_moment();
    assert_eq!(state_of(&desk, &root, number), "pending");
}

#[test]
fn a_click_on_that_notification_opens_its_page_in_the_window_here() {
    let Some(desk) = desk() else {
        return;
    };
    let (root, mcp) = session(&desk);
    let _window = at_the_pc(&desk);
    let window = UnixListener::bind(desk.pc.user.path("runtime/flottille/window.sock")).unwrap();
    mcp.call("fs_read", json!({"path": ".env"}));
    let told = desk.at_pc.desktop.wait_for(1);

    desk.at_pc.desktop.invoke(told[0].id, "default");

    let (stream, _) = window.accept().unwrap();
    let mut line = String::new();
    std::io::BufRead::read_line(&mut std::io::BufReader::new(stream), &mut line).unwrap();
    assert_eq!(line.trim(), format!("open {root}@server"));
}

#[test]
fn a_request_answered_on_one_machine_leaves_every_desktop() {
    let Some(desk) = desk() else {
        return;
    };
    let (root, mcp) = session(&desk);
    mcp.call("fs_read", json!({"path": ".env"}));
    let here = desk.at_server.desktop.wait_for(1);
    let there = desk.at_pc.desktop.wait_for(1);

    // Answered on the server, as its window does.
    let number = pending(&desk)[0];
    desk.server
        .user
        .call("approval.approve", json!({"number": number}))
        .unwrap();
    desk.at_server.desktop.wait_closed(here[0].id);
    desk.at_pc.desktop.wait_closed(there[0].id);

    // And one read, not answered.
    mcp.call("fs_read", json!({"path": "other/.env"}));
    let here = desk.at_server.desktop.wait_for(2);
    let there = desk.at_pc.desktop.wait_for(2);
    desk.server
        .user
        .call("notifications.read", json!({"session": root}))
        .unwrap();
    desk.at_server.desktop.wait_closed(here[1].id);
    desk.at_pc.desktop.wait_closed(there[1].id);
}

#[test]
fn nothing_rings_twice_on_a_desktop() {
    let Some(desk) = desk() else {
        return;
    };
    let (_, mcp) = session(&desk);
    let _window = at_the_pc(&desk);
    mcp.call("fs_read", json!({"path": "first/.env"}));
    desk.at_pc.desktop.wait_for(1);
    mcp.call("fs_read", json!({"path": "second/.env"}));
    desk.at_pc.desktop.wait_for(2);
    a_moment();

    let on_it = desk.at_pc.on_it();
    assert_eq!(on_it.len(), 2, "{on_it:?}");
    assert!(on_it[0].body.contains("first/.env"), "{on_it:?}");
    assert!(on_it[1].body.contains("second/.env"), "{on_it:?}");
    assert!(desk.at_server.desktop.notified().is_empty());

    // The window in front: a toast of its own, and nothing on a desktop.
    let watch = desk.pc.user.watch(&[]);
    let _front = Window::open(&desk.pc.user, true, None);
    mcp.call("fs_read", json!({"path": "third/.env"}));
    let events = watch.until(|event| event["name"] == "notification.rang");
    let rang = &events.last().unwrap()["data"];
    assert_eq!(rang["machine"], "server", "{rang}");
    assert_eq!(rang["excerpt"], "Read third/.env", "{rang}");
    let session = rang["session"].as_str().unwrap();
    assert!(session.ends_with("@server"), "{rang}");
    a_moment();
    assert_eq!(desk.at_pc.desktop.notified().len(), 2);
    assert!(desk.at_server.desktop.notified().is_empty());
    assert!(desk.at_server.played().is_empty());

    // It could not draw it: the desktop shows it, once.
    let unshown = json!({"id": rang["id"], "machine": "server"});
    for _ in 0..2 {
        desk.pc
            .user
            .call("notifications.unshown", unshown.clone())
            .unwrap();
    }
    desk.at_pc.desktop.wait_for(3);
    a_moment();
    let told = desk.at_pc.desktop.notified();
    assert_eq!(told.len(), 3, "{told:?}");
    assert!(told[2].body.contains("third/.env"), "{told:?}");
}

#[test]
fn it_rings_on_the_machine_used_last_and_not_on_the_one_left() {
    let Some(desk) = desk() else {
        return;
    };
    let (_, mcp) = session(&desk);
    let _pc = at_the_pc(&desk);
    // The hub tells an input by its second.
    std::thread::sleep(Duration::from_millis(1100));
    let _server = Window::open(&desk.server.user, false, None);
    Window::input(&desk.server.user);
    known(&desk, "server");

    mcp.call("fs_read", json!({"path": "first/.env"}));
    desk.at_server.desktop.wait_for(1);
    a_moment();
    assert!(desk.at_pc.desktop.notified().is_empty());

    // Back at the pc.
    std::thread::sleep(Duration::from_millis(1100));
    Window::input(&desk.pc.user);
    known(&desk, "pc");
    mcp.call("fs_read", json!({"path": "second/.env"}));
    desk.at_pc.desktop.wait_for(1);
    a_moment();
    assert_eq!(desk.at_server.desktop.notified().len(), 1);
}

#[test]
fn with_no_known_presence_every_desktop_rings_and_all_are_closed_together() {
    let Some(desk) = desk() else {
        return;
    };
    let (root, mcp) = session(&desk);

    mcp.call("fs_read", json!({"path": ".env"}));
    let here = desk.at_server.desktop.wait_for(1);
    let there = desk.at_pc.desktop.wait_for(1);
    assert_eq!(here[0].summary, there[0].summary);
    assert_eq!(here[0].body, there[0].body);

    let number = pending(&desk)[0];
    desk.at_pc.desktop.invoke(there[0].id, "deny");
    desk.at_pc.desktop.wait_closed(there[0].id);
    desk.at_server.desktop.wait_closed(here[0].id);
    assert_eq!(state_of(&desk, &root, number), "denied");
}

#[test]
fn a_machine_that_goes_off_leaves_nothing_on_the_others_and_what_waits_is_back_with_it() {
    let Some(mut desk) = desk() else {
        return;
    };
    let (_, mcp) = session(&desk);
    let _window = at_the_pc(&desk);
    mcp.call("fs_read", json!({"path": "first/.env"}));
    desk.at_pc.desktop.wait_for(1);
    mcp.call("fs_read", json!({"path": "second/.env"}));
    let told = desk.at_pc.desktop.wait_for(2);

    // Nothing answers them any more: they leave the pc's screen.
    desk.hub.stop();
    for one in &told {
        desk.at_pc.desktop.wait_closed(one.id);
    }
    // One is answered on the server meanwhile.
    let first = pending(&desk)[0];
    desk.server
        .user
        .call("approval.deny", json!({"number": first}))
        .unwrap();
    desk.hub.start_again();

    let deadline = Instant::now() + WAIT;
    while desk.at_pc.desktop.notified().len() < 3 {
        assert!(Instant::now() < deadline, "what waits never came back");
        std::thread::sleep(Duration::from_millis(100));
    }
    a_moment();
    let on_it = desk.at_pc.on_it();
    assert_eq!(on_it.len(), 1, "{on_it:?}");
    assert!(on_it[0].body.contains("second/.env"), "{on_it:?}");
    // With no second sound, and answered as before.
    assert_eq!(desk.at_pc.played().len(), 2);
    desk.at_pc.desktop.invoke(on_it[0].id, "deny");
    eventually("the other was denied", || pending(&desk).is_empty());
    desk.at_pc.desktop.wait_closed(on_it[0].id);
}

#[test]
fn where_nothing_can_show_it_the_other_desktops_do() {
    let Some(desk) = desk() else {
        return;
    };
    let (_, mcp) = session(&desk);
    let _window = at_the_pc(&desk);
    let Desk {
        hub: _hub,
        pc: _pc,
        server: _server,
        at_pc,
        at_server,
    } = desk;

    // The pc's notification server left.
    at_pc.desktop.stop();
    mcp.call("fs_read", json!({"path": ".env"}));

    let told = at_server.desktop.wait_for(1);
    assert!(told[0].body.contains("Read .env"), "{told:?}");
}

#[test]
fn a_kind_or_the_quiet_of_the_machine_the_user_is_at_holds_it() {
    let Some(desk) = desk() else {
        return;
    };
    let (_, mcp) = session(&desk);
    let _window = at_the_pc(&desk);
    let set = |params: Value| {
        desk.pc
            .user
            .call("notifications.set_settings", params)
            .unwrap()
    };

    set(json!({"do_not_disturb": {"on": true}}));
    mcp.call("fs_read", json!({"path": "quiet/.env"}));
    a_moment();
    set(json!({"do_not_disturb": {"on": false}}));
    mcp.call("fs_read", json!({"path": "after/.env"}));
    let told = desk.at_pc.desktop.wait_for(1);
    assert!(told[0].body.contains("after/.env"), "{told:?}");
    assert!(told[0].body.ends_with("1 new while quiet"), "{told:?}");

    set(json!({"kinds": {"request": "centre"}}));
    mcp.call("fs_read", json!({"path": "centre/.env"}));
    a_moment();
    assert_eq!(desk.at_pc.desktop.notified().len(), 1);
    // What the user silenced where they are rings nowhere else.
    assert!(desk.at_server.desktop.notified().is_empty());
}

#[test]
fn a_machine_of_before_rings_as_it_did() {
    // The pc refuses a ring as a machine that does not know it does, and tells none of its own.
    let before = User::new().with_env("FLOTTILLE_TEST_UNKNOWN_MESSAGES", "ring");
    let Some(desk) = desk_on(before) else {
        return;
    };
    let (_, mcp) = session(&desk);
    let _window = at_the_pc(&desk);

    // The user is at it, and it shows nothing it does not know: the server's own desktop rings.
    for count in 1..=2 {
        mcp.call("fs_read", json!({"path": format!("{count}/.env")}));
        desk.at_server.desktop.wait_for(count);
    }
    assert!(desk.at_pc.desktop.notified().is_empty());
    // Asked once on the link, not for each.
    let log = desk.server.log();
    assert_eq!(log.matches("shows no notification of").count(), 1, "{log}");
}
