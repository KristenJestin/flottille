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
use flottille_link::RingAction;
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
        let desktop = Notifications::start(&bus, &["actions", "body", "inline-reply"]);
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
    let server = User::with_fake_agent().without_reports();
    server.fake_script(json!({"turns": [
        {"when": "status", "do": [
            {"mcp": {"tool": "ask", "arguments": {"question": "Which branch?"}}},
            {"say": "Asked."}]},
        {"when": "choose", "do": [
            {"mcp": {"tool": "ask", "arguments": {"questions": [{"question": "Which one?",
                "options": [{"label": "main"}, {"label": "dev"}]}]}}},
            {"say": "Asked."}]},
        {"when": "leak", "do": [
            {"mcp": {"tool": "ask", "arguments": {"question":
                "Use ghp_0123**456789abcdefghijklmnopqrstuvwxyz01** now?"}}},
            {"say": "Asked."}]},
        {"when": "again", "do": [
            {"mcp": {"tool": "tell", "arguments": {"text": "Merged."}}},
            {"say": "Told the user."}]},
        {"when": "tell then ask", "do": [
            {"mcp": {"tool": "tell", "arguments": {"text": "Export ready."}}},
            {"mcp": {"tool": "ask", "arguments": {"question": "Ship it?"}}},
            {"say": "Told and asked."}]}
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
    // It says its machine, as the bell does.
    assert_eq!(told[0].summary, "Asks you a question · server");
    assert!(told[0].body.contains("Which branch?"), "{told:?}");
    eventually("its sound", || desk.at_pc.played() == ["question"]);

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
fn a_bot_that_tells_and_asks_in_one_turn_is_heard_once_where_the_user_is() {
    let Some(desk) = desk() else {
        return;
    };
    let bot = bot(&desk);
    let _window = at_the_pc(&desk);

    send(&desk, &bot, "tell then ask");

    // Two notifications on the pc, one sound there, the message's; none on the server.
    let told = desk.at_pc.desktop.wait_for(2);
    assert_eq!(told.len(), 2, "{told:?}");
    a_moment();
    assert_eq!(desk.at_pc.played(), ["message"]);
    assert!(desk.at_server.desktop.notified().is_empty());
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
    let title = "Read another session's conversation? · server";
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

/// What the user answered the questions of the agent `id` of the server.
fn answers(desk: &Desk, id: &str) -> Vec<Value> {
    let shown = desk.server.user.call("agent.show", json!({"agent": id}));
    (shown.unwrap()["events"].as_array().unwrap().iter())
        .filter(|event| event["name"] == "agent.answered" && event["data"]["answers"].is_array())
        .map(|event| event["data"]["answers"].clone())
        .collect()
}

#[test]
fn a_choice_and_a_reply_from_that_notification_reach_the_bot() {
    let Some(desk) = desk() else {
        return;
    };
    let bot = bot(&desk);
    let _window = at_the_pc(&desk);

    send(&desk, &bot, "choose");
    let asked = desk.at_pc.desktop.wait_for(1)[0].clone();
    assert_eq!(asked.buttons(), ["main", "dev", "Answer"], "{asked:?}");
    assert_eq!(asked.hint("x-flottille-machine"), Some("server"));
    assert_eq!(asked.hint("x-flottille-bot"), Some(bot.as_str()));
    assert_eq!(asked.hint("x-flottille-expression"), Some("asking"));
    desk.at_pc.desktop.invoke(asked.id, asked.key_of("dev"));
    eventually("the choice", || {
        answers(&desk, &bot) == [json!([{"choices": ["dev"]}])]
    });
    desk.at_pc.desktop.wait_closed(asked.id);

    send(&desk, &bot, "again");
    let told = desk.at_pc.desktop.wait_for(2)[1].clone();
    assert_eq!(told.buttons(), ["Reply"], "{told:?}");
    desk.at_pc.desktop.reply(told.id, "Now the export");
    eventually("the message", || {
        let prompts = desk.server.user.received_requests("session/prompt");
        (prompts.iter()).any(|prompt| prompt.to_string().contains("Now the export"))
    });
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
    assert!(told[0].body.contains("\n.env\n"), "{told:?}");
    assert_eq!(told[0].label_of("allow"), Some("Let it read"), "{told:?}");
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
    let watch = desk.pc.user.watch(&["--after", "0"]);
    let _front = Window::open(&desk.pc.user, true, None);
    mcp.call("fs_read", json!({"path": "third/.env"}));
    let events = watch.until(|event| event["name"] == "notification.rang");
    let rang = &events.last().unwrap()["data"];
    assert_eq!(rang["machine"], "server", "{rang}");
    assert!(
        rang["excerpt"].as_str().unwrap().ends_with("\nthird/.env"),
        "{rang}"
    );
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
    assert_eq!(format!("{} · server", here[0].summary), there[0].summary);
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
    assert!(told[0].body.contains("\n.env\n"), "{told:?}");
}

#[test]
fn the_quiet_is_the_one_of_the_place_and_the_kind_is_judged_where_it_comes_from() {
    let Some(desk) = desk() else {
        return;
    };
    let (_, mcp) = session(&desk);
    let _window = at_the_pc(&desk);
    let set = |machine: &Machine, params: Value| {
        (machine.user.call("notifications.set_settings", params)).unwrap()
    };

    set(&desk.pc, json!({"do_not_disturb": {"on": true}}));
    mcp.call("fs_read", json!({"path": "quiet/.env"}));
    a_moment();
    set(&desk.pc, json!({"do_not_disturb": {"on": false}}));
    mcp.call("fs_read", json!({"path": "after/.env"}));
    let told = desk.at_pc.desktop.wait_for(1);
    assert!(told[0].body.contains("after/.env"), "{told:?}");
    assert!(told[0].body.ends_with("1 new while quiet"), "{told:?}");

    // The pc's own choice of kinds is for what comes from the pc.
    set(&desk.pc, json!({"kinds": {"request": "centre"}}));
    mcp.call("fs_read", json!({"path": "rings/.env"}));
    desk.at_pc.desktop.wait_for(2);
    // The server's is for what comes from it, wherever it would ring.
    set(&desk.server, json!({"kinds": {"request": "centre"}}));
    mcp.call("fs_read", json!({"path": "centre/.env"}));
    a_moment();
    assert_eq!(desk.at_pc.desktop.notified().len(), 2);
    assert!(desk.at_server.desktop.notified().is_empty());
}

/// Ends the daemon of `machine` as a crash does, and starts it again.
fn killed(machine: &Machine) {
    let pid = machine.user.status()["pid"].as_u64().unwrap();
    // SAFETY: kill has no memory precondition; the process is the daemon this test started.
    unsafe { libc::kill(pid as i32, libc::SIGKILL) };
    eventually("the daemon started again", || {
        let started = machine.user.run(&["status", "--json"]);
        started.status.success() && machine.user.status()["pid"] != pid
    });
}

fn restarted(machine: &Machine) {
    assert!(machine.user.run(&["daemon", "stop"]).status.success());
    machine.user.status();
}

#[test]
fn a_machine_whose_daemon_restarts_still_knows_the_user_is_at_it() {
    let Some(desk) = desk() else {
        return;
    };
    // An older input on the pc, then the user at the server.
    let _pc = at_the_pc(&desk);
    a_moment();
    Window::input(&desk.server.user);
    known(&desk, "server");

    restarted(&desk.server);
    // Its window comes back, with no input.
    let _window = Window::open(&desk.server.user, false, None);
    (desk.server.user)
        .call("client.presence", json!({"focused": false}))
        .unwrap();
    desk.server.wait_for("pc", "online");
    known(&desk, "server");
    let (_, mcp) = session(&desk);
    mcp.call("fs_read", json!({"path": ".env"}));

    desk.at_server.desktop.wait_for(1);
    a_moment();
    let there = desk.at_pc.desktop.notified();
    assert!(there.is_empty(), "{there:?}");
}

#[test]
fn an_old_input_said_late_does_not_move_the_user_to_its_machine() {
    let Some(desk) = desk() else {
        return;
    };
    // An older input on the pc, then the user at the server.
    let mut pc = at_the_pc(&desk);
    a_moment();
    Window::input(&desk.server.user);
    known(&desk, "server");

    // The server is busy (a disk that stalls) while the pc says again when its input was.
    let daemon = desk.server.user.status()["pid"].as_u64().unwrap() as i32;
    // SAFETY: kill has no memory precondition; the process is the daemon this test started.
    unsafe { libc::kill(daemon, libc::SIGSTOP) };
    pc.tell(true, None);
    std::thread::sleep(Duration::from_secs(4));
    // SAFETY: as above.
    unsafe { libc::kill(daemon, libc::SIGCONT) };

    // It has taken what the pc said, and the user is at the server still.
    a_moment();
    known(&desk, "server");
    let (_, mcp) = session(&desk);
    mcp.call("fs_read", json!({"path": ".env"}));
    desk.at_server.desktop.wait_for(1);
}

#[test]
fn a_ring_beside_an_old_input_said_late_rings_where_the_user_is() {
    let Some(desk) = desk() else {
        return;
    };
    let (_, mcp) = session(&desk);
    // An older input on the pc, then the user at the server.
    let mut pc = at_the_pc(&desk);
    a_moment();
    Window::input(&desk.server.user);
    known(&desk, "server");

    // The server is busy while the pc says again when its input was, and something rings as soon as
    // it has taken it.
    let daemon = desk.server.user.status()["pid"].as_u64().unwrap() as i32;
    // SAFETY: kill has no memory precondition; the process is the daemon this test started.
    unsafe { libc::kill(daemon, libc::SIGSTOP) };
    pc.tell(true, None);
    std::thread::sleep(Duration::from_secs(4));
    // SAFETY: as above.
    unsafe { libc::kill(daemon, libc::SIGCONT) };
    std::thread::sleep(Duration::from_millis(300));
    mcp.call("fs_read", json!({"path": ".env"}));

    desk.at_server.desktop.wait_for(1);
    a_moment();
    let there = desk.at_pc.desktop.notified();
    assert!(there.is_empty(), "{there:?}");
}

/// Until the pc's screen has one notification again, another than `before`: what it says.
fn back(desk: &Desk, before: &Notified) -> Notified {
    eventually("it is back on the pc's screen", || {
        let on_it = desk.at_pc.on_it();
        on_it.len() == 1 && on_it[0].id != before.id
    });
    a_moment();
    let mut on_it = desk.at_pc.on_it();
    assert_eq!(on_it.len(), 1, "{on_it:?}");
    on_it.remove(0)
}

#[test]
fn what_waits_is_back_on_the_screen_of_a_machine_whose_daemon_restarts_or_is_killed() {
    let Some(desk) = desk() else {
        return;
    };
    let (root, mcp) = session(&desk);
    let _window = at_the_pc(&desk);
    mcp.call("fs_read", json!({"path": ".env"}));
    let told = desk.at_pc.desktop.wait_for(1).remove(0);
    eventually("its sound", || desk.at_pc.played().len() == 1);

    restarted(&desk.pc);
    let told = back(&desk, &told);
    // Killed, it could take nothing off: what it left is closed.
    killed(&desk.pc);
    let told = back(&desk, &told);

    assert!(told.body.contains("\n.env\n"), "{told:?}");
    assert_eq!(desk.at_pc.played().len(), 1, "with no second sound");
    desk.at_pc.desktop.invoke(told.id, "deny");
    let number = 1;
    eventually("the request was denied", || {
        state_of(&desk, &root, number) == "denied"
    });
    desk.at_pc.desktop.wait_closed(told.id);
}

#[test]
fn what_a_machine_whose_daemon_was_killed_told_is_back_and_leaves_once_read() {
    let Some(desk) = desk() else {
        return;
    };
    let bot = bot(&desk);
    // Nobody anywhere: on both screens.
    send(&desk, &bot, "again");
    desk.at_pc.desktop.wait_for(1);
    let here = desk.at_server.desktop.wait_for(1).remove(0);
    // On the pc's screen a moment before the server hears that it is: a daemon killed in between
    // does not know it.
    let told = desk.server.user.path("state/flottille/rings/told.json");
    eventually("the server knows that the pc took it", || {
        std::fs::read_to_string(&told).is_ok_and(|told| told.contains("\"taken\""))
    });

    killed(&desk.server);
    // Killed and back at once, it may be linked again before the pc saw that it left: the pc keeps
    // then the notification it shows, which it takes off and shows again otherwise.
    desk.server.wait_for("pc", "online");
    eventually("it is on the pc's screen", || desk.at_pc.on_it().len() == 1);
    a_moment();
    let there = desk.at_pc.on_it();
    assert_eq!(there.len(), 1, "{there:?}");
    assert_eq!(there[0].body, "Merged.");
    // Its own too, the one it left closed.
    desk.at_server.desktop.wait_closed(here.id);
    eventually("its own is back", || desk.at_server.on_it().len() == 1);

    let read = json!({"session": bot});
    desk.server.user.call("notifications.read", read).unwrap();
    eventually("it left the pc", || desk.at_pc.on_it().is_empty());
    eventually("its own left", || desk.at_server.on_it().is_empty());
}

#[test]
fn what_comes_back_waits_in_the_quiet_of_the_place() {
    let Some(mut desk) = desk() else {
        return;
    };
    let (_, mcp) = session(&desk);
    let _window = at_the_pc(&desk);
    mcp.call("fs_read", json!({"path": ".env"}));
    let told = desk.at_pc.desktop.wait_for(1);
    desk.hub.stop();
    desk.at_pc.desktop.wait_closed(told[0].id);
    (desk.pc.user)
        .call(
            "notifications.set_settings",
            json!({"do_not_disturb": {"on": true}}),
        )
        .unwrap();

    desk.hub.start_again();
    desk.pc.wait_for("server", "online");
    std::thread::sleep(Duration::from_secs(3));
    assert_eq!(desk.at_pc.desktop.notified().len(), 1);

    // The quiet over, it is back, with no sound.
    quiet(&desk.pc, false);
    let back = desk.at_pc.desktop.wait_for(2);
    assert!(back[1].body.contains("\n.env\n"), "{back:?}");
    assert_eq!(desk.at_pc.played().len(), 1);
}

fn quiet(machine: &Machine, on: bool) {
    let params = json!({"do_not_disturb": {"on": on}});
    (machine.user.call("notifications.set_settings", params)).unwrap();
}

#[test]
fn what_a_daemon_left_on_its_own_screen_in_the_quiet_is_back_after_it() {
    let Some(desk) = desk() else {
        return;
    };
    let bot = bot(&desk);
    Window::input(&desk.server.user);
    known(&desk, "server");
    send(&desk, &bot, "again");
    let told = desk.at_server.desktop.wait_for(1).remove(0);
    quiet(&desk.server, true);

    // Twice: it is kept from one restart to the next.
    killed(&desk.server);
    desk.at_server.desktop.wait_closed(told.id);
    killed(&desk.server);
    a_moment();
    assert!(desk.at_server.on_it().is_empty());

    quiet(&desk.server, false);
    eventually("it is back", || desk.at_server.on_it().len() == 1);
    assert_eq!(desk.at_server.on_it()[0].body, "Merged.");
}

#[test]
fn a_window_that_says_its_focus_again_and_again_is_no_sign_of_the_user() {
    let Some(desk) = desk() else {
        return;
    };
    // The first start of this version: no input known. The server's window has the focus, nobody
    // there; then the user is at the pc.
    let mut left = Window::open(&desk.server.user, false, None);
    left.tell(true, None);
    known(&desk, "server");
    // The pc dates its input early by what the server's clock took to come: more apart than that.
    a_moment();
    let _window = at_the_pc(&desk);

    left.tell(true, None);
    a_moment();
    known(&desk, "pc");
    let status = desk.server.user.call("notifications.status", json!({}));
    assert_eq!(status.unwrap()["at"], "pc");

    // Nor is it after a restart.
    drop(left);
    restarted(&desk.server);
    let mut left = Window::open(&desk.server.user, false, None);
    left.tell(true, None);
    desk.server.wait_for("pc", "online");
    // The pc says where the user is once it is linked again, maybe at its second word.
    known(&desk, "pc");
}

/// The desk with no notification server on the server, as a machine with no screen.
fn no_screen_on_the_server() -> Option<(TestHub, Machine, Machine, Screen, Mcp)> {
    let desk = desk()?;
    let (_, mcp) = session(&desk);
    let _window = at_the_pc(&desk);
    desk.at_server.desktop.stop();
    Some((desk.hub, desk.pc, desk.server, desk.at_pc, mcp))
}

#[test]
fn a_ring_cut_on_its_way_rings_once_the_machine_is_back() {
    let Some((_hub, pc, server, at_pc, mcp)) = no_screen_on_the_server() else {
        return;
    };
    // The pc hears nothing more, and its link is not known to be dead yet.
    let pid = pc.user.status()["pid"].as_u64().unwrap() as i32;
    // SAFETY: kill has no memory precondition; the process is the daemon this test started.
    unsafe { libc::kill(pid, libc::SIGSTOP) };
    mcp.call("fs_read", json!({"path": ".env"}));
    std::thread::sleep(Duration::from_secs(4));
    assert!(at_pc.desktop.notified().is_empty());
    // SAFETY: as above.
    unsafe { libc::kill(pid, libc::SIGKILL) };
    eventually("the pc's daemon started again", || {
        pc.user.run(&["status", "--json"]).status.success()
    });
    server.wait_for("pc", "online");

    let told = at_pc.desktop.wait_for(1);
    assert!(told[0].body.contains("\n.env\n"), "{told:?}");
    eventually("its sound", || at_pc.played() == ["double-tap"]);
    a_moment();
    assert_eq!(at_pc.desktop.notified().len(), 1);
}

#[test]
fn what_came_while_every_screen_was_off_rings_once_one_is_back() {
    let Some((_hub, pc, server, at_pc, mcp)) = no_screen_on_the_server() else {
        return;
    };
    assert!(pc.user.run(&["daemon", "stop"]).status.success());
    server.wait_for("pc", "offline");
    mcp.call("fs_read", json!({"path": "answered/.env"}));
    mcp.call("fs_read", json!({"path": "waits/.env"}));
    a_moment();
    (server.user)
        .call("approval.deny", json!({"number": 1}))
        .unwrap();

    pc.user.status();

    let told = at_pc.desktop.wait_for(1);
    assert!(told[0].body.contains("waits/.env"), "{told:?}");
    a_moment();
    assert_eq!(at_pc.desktop.notified().len(), 1);
}

#[test]
fn a_ring_that_waits_for_a_slow_desktop_is_not_dropped() {
    let Some(desk) = desk() else {
        return;
    };
    let (_, mcp) = session(&desk);
    desk.at_pc.desktop.hold(true);

    // Nobody anywhere: the first has the pc's turn for as long as its desktop takes. Then the user
    // is at the pc, which has 3 s to ring: the second waits its turn for longer.
    mcp.call("fs_read", json!({"path": "first/.env"}));
    eventually("the pc's desktop has it", || desk.at_pc.desktop.came() == 1);
    let _window = at_the_pc(&desk);
    mcp.call("fs_read", json!({"path": "second/.env"}));
    // The server rings in its place, the 3 s over; only then is the pc's desktop let go.
    desk.at_server.desktop.wait_for(2);
    desk.at_pc.desktop.hold(false);

    let second = |one: &Notified| one.body.contains("second/.env");
    eventually("the pc shows the second too", || {
        desk.at_pc.on_it().iter().any(second)
    });
    for number in pending(&desk) {
        (desk.server.user)
            .call("approval.deny", json!({"number": number}))
            .unwrap();
    }
    eventually("closed together", || {
        !desk.at_pc.on_it().iter().any(second) && desk.at_server.on_it().is_empty()
    });
}

#[test]
fn a_machine_that_comes_back_rings_what_needs_the_user_and_counts_the_rest() {
    let Some(desk) = desk() else {
        return;
    };
    let bot = bot(&desk);
    let (_, mcp) = session(&desk);
    let _window = at_the_pc(&desk);
    desk.at_server.desktop.stop();
    let (pc, server, at_pc) = (&desk.pc, &desk.server, &desk.at_pc);
    let off = || {
        assert!(pc.user.run(&["daemon", "stop"]).status.success());
        server.wait_for("pc", "offline");
    };
    let tell = |count: usize| {
        for _ in 0..count {
            let message = json!({"bot": bot, "message": "again"});
            server.user.call("bot.send", message).unwrap();
            eventually("its turn", || state(&server.user, &bot) == "idle");
        }
    };
    off();
    tell(3);
    for path in ["first/.env", "second/.env"] {
        mcp.call("fs_read", json!({"path": path}));
    }
    a_moment();
    pc.user.status();

    // The two requests, one sound for both, and one line for the messages.
    let told = at_pc.desktop.wait_for(2);
    a_moment();
    a_moment();
    let told_since = at_pc.desktop.notified();
    assert_eq!(told_since.len(), 2, "{told_since:?}");
    assert!(told[0].body.contains("first/.env"), "{told:?}");
    assert!(told[0].body.ends_with("3 new while away"), "{told:?}");
    assert!(told[1].body.contains("second/.env"), "{told:?}");
    assert!(!told[1].body.contains("while away"), "{told:?}");
    assert_eq!(at_pc.played(), ["double-tap"]);

    // Messages alone ring nothing when it is back: the next ring counts them.
    off();
    tell(2);
    pc.user.status();
    server.wait_for("pc", "online");
    std::thread::sleep(Duration::from_secs(3));
    let bodies = || -> Vec<String> {
        let told = at_pc.desktop.notified().into_iter();
        told.map(|one| one.body)
            .filter(|body| body.contains("third"))
            .collect()
    };
    let merged = at_pc.desktop.notified();
    assert!(merged.iter().all(|one| one.summary != "Ada"), "{merged:?}");
    mcp.call("fs_read", json!({"path": "third/.env"}));
    eventually("the third", || bodies().len() == 1);
    assert!(bodies()[0].ends_with("2 new while away"), "{:?}", bodies());
}

#[test]
fn what_is_over_is_kept_for_no_machine_that_stays_off() {
    let Some((_hub, pc, server, _at_pc, mcp)) = no_screen_on_the_server() else {
        return;
    };
    assert!(pc.user.run(&["daemon", "stop"]).status.success());
    server.wait_for("pc", "offline");
    mcp.call("fs_read", json!({"path": ".env"}));
    let file = server.user.path("state/flottille/rings/told.json");
    let kept = || std::fs::read_to_string(&file).unwrap_or_default();
    eventually("it is due on the pc", || kept().contains("due"));

    (server.user)
        .call("approval.deny", json!({"number": 1}))
        .unwrap();

    eventually("nothing is kept", || kept().trim() == "{}");
}

#[test]
fn a_ring_refused_before_the_desktop_is_up_is_said_again() {
    let Some((_hub, _pc, _server, at_pc, mcp)) = no_screen_on_the_server() else {
        return;
    };
    let Screen {
        _bus: bus,
        desktop,
        played,
    } = at_pc;
    desktop.stop();
    mcp.call("fs_read", json!({"path": ".env"}));
    std::thread::sleep(Duration::from_secs(4));

    let desktop = Notifications::start(&bus, &["actions", "body"]);

    let told = desktop.wait_for(1);
    assert!(told[0].body.contains("\n.env\n"), "{told:?}");
    a_moment();
    assert_eq!(desktop.notified().len(), 1);
    assert_eq!(desktop::played(&played).len(), 1, "heard once");
}

#[test]
fn a_machine_that_hangs_delays_no_ring_of_another() {
    let pc = User::new();
    let Some(bus) = Bus::start(&pc) else {
        return;
    };
    let hung = Notifications::hung(&bus);
    let server = User::with_fake_agent().without_reports();
    let Some(at_server) = Screen::of(&server) else {
        return;
    };
    let (hub, pc, server) = pc_and_server_on(Machine::of(pc), server);
    let desk = Desk {
        hub,
        pc,
        server,
        at_pc: Screen {
            _bus: bus,
            desktop: hung,
            played: PathBuf::new(),
        },
        at_server,
    };
    let (_, mcp) = session(&desk);

    // Nobody anywhere: the server's own waits for no link.
    let since = Instant::now();
    for count in 1..=3 {
        mcp.call("fs_read", json!({"path": format!("{count}/.env")}));
        desk.at_server.desktop.wait_for(count);
    }
    assert!(
        since.elapsed() < Duration::from_secs(5),
        "{:?}",
        since.elapsed()
    );

    // The user at the machine that hangs: the others ring after a short while.
    let _window = at_the_pc(&desk);
    mcp.call("fs_read", json!({"path": "4/.env"}));
    let told = desk.at_server.desktop.wait_for(4);
    assert!(told[3].body.contains("4/.env"), "{told:?}");
}

#[test]
fn a_clock_an_hour_ahead_says_nothing_of_where_the_user_is() {
    let Some(desk) = desk_on(User::new().with_env("FLOTTILLE_TEST_CLOCK", "1")) else {
        return;
    };
    let hour = json!({"ms": 3_600_000});
    desk.pc.user.call("test.advance", hour).unwrap();
    let _pc = at_the_pc(&desk);
    a_moment();
    Window::input(&desk.server.user);
    known(&desk, "server");
}

/// The pc, its daemon stopped, as a program that speaks with its key: what it says to the server
/// of its notifications, and what the server answers.
struct Speaking {
    runtime: tokio::runtime::Runtime,
    link: flottille_link::Link,
    /// The notifications the server told it.
    told: std::sync::Arc<std::sync::Mutex<Vec<flottille_link::RingSays>>>,
}

impl Speaking {
    fn as_the_pc(desk: &Desk) -> Speaking {
        use flottille_link::{MachineMessage, Message, Ring, Traffic};
        let peer = crate::remote::key_of(&desk.server);
        assert!(desk.pc.user.run(&["daemon", "stop"]).status.success());
        let runtime = tokio::runtime::Runtime::new().unwrap();
        let folder = desk.pc.folder();
        let link = runtime.block_on(async {
            let endpoint = crate::remote::endpoint_of(&folder).await;
            let made = crate::remote::dial(&endpoint, peer, Traffic::Machine, "server").await;
            // Kept for as long as the test runs.
            std::mem::forget(endpoint);
            made.unwrap()
        });
        let told = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let (hears, kept) = (link.clone(), told.clone());
        runtime.spawn(async move {
            while let Some(received) = hears.next().await {
                if let Message::Machine(MachineMessage::Ring(Ring::Show(says))) = received.message()
                {
                    kept.lock().unwrap().push((**says).clone());
                }
                received.answer(Ok(json!({"taken": true})));
            }
        });
        Speaking {
            runtime,
            link,
            told,
        }
    }

    fn act(&self, notification: u64, allow: bool, words: Option<&str>) -> Result<Value, String> {
        let action = match allow {
            true => RingAction::Allow,
            false => RingAction::Deny,
        };
        self.does(notification, action, words)
    }

    fn does(
        &self,
        notification: u64,
        action: RingAction,
        words: Option<&str>,
    ) -> Result<Value, String> {
        self.sends(flottille_link::RingAct {
            notification,
            action,
            words: words.map(str::to_owned),
            delivery: None,
        })
    }

    fn sends(&self, act: flottille_link::RingAct) -> Result<Value, String> {
        use flottille_link::{MachineMessage, Message, Ring};
        let act = Ring::Act(act);
        let message = Message::Machine(MachineMessage::Ring(act));
        let answered = self.runtime.block_on(self.link.send(&message));
        answered.map_err(|error| error.to_string())
    }

    /// The user is at the pc from now on.
    fn is_there(&self, desk: &Desk) {
        use flottille_link::{MachineMessage, Message, Ring, RingHere};
        let here = Ring::Here(RingHere {
            age_ms: 0,
            ..RingHere::default()
        });
        let here = Message::Machine(MachineMessage::Ring(here));
        self.runtime.block_on(self.link.send(&here)).unwrap();
        known(desk, "pc");
    }

    fn wait_told(&self, id: u64) -> flottille_link::RingSays {
        let told = || {
            let told = self.told.lock().unwrap();
            told.iter().find(|one| one.notification == id).cloned()
        };
        eventually("the server told it", || told().is_some());
        told().unwrap()
    }
}

/// The first row of the server's centre whose `field` is `value`.
fn row_of(desk: &Desk, field: &str, value: Value) -> Value {
    let rows = desk.server.user.call("notifications.list", json!({}));
    let rows = rows.unwrap()["notifications"].as_array().unwrap().clone();
    let found = rows.iter().find(|row| row[field] == value).cloned();
    found.unwrap_or_else(|| panic!("no {field} {value}: {rows:?}"))
}

#[test]
fn words_said_again_that_were_taken_are_answered_as_done_and_taken_once() {
    let Some(desk) = desk() else {
        return;
    };
    let bot = bot(&desk);
    let speaking = Speaking::as_the_pc(&desk);
    speaking.is_there(&desk);
    send(&desk, &bot, "again");
    let id = row_of(&desk, "kind", json!("told"))["id"].as_u64().unwrap();
    speaking.wait_told(id);

    let reply = flottille_link::RingAct {
        notification: id,
        action: RingAction::Write("Now the export".to_owned()),
        words: None,
        delivery: Some("user-0a1b2c".to_owned()),
    };
    speaking.sends(reply.clone()).unwrap();
    // Taken, it read the message it answers, which leaves this screen.
    let row = row_of(&desk, "id", json!(id));
    assert!(row["read_at"].is_number(), "{row}");
    a_moment();
    speaking.sends(reply.clone()).unwrap();
    let other = flottille_link::RingAct {
        delivery: Some("user-0d".to_owned()),
        ..reply
    };
    assert!(speaking.sends(other).is_err(), "it is over");

    eventually("its turn", || state(&desk.server.user, &bot) == "idle");
    let prompts = desk.server.user.received_requests("session/prompt");
    let taken = prompts
        .iter()
        .filter(|prompt| prompt.to_string().contains("Now the export"));
    assert_eq!(taken.count(), 1);
}

#[test]
fn a_secret_that_marks_cut_in_parts_is_told_to_no_other_machine() {
    let Some(desk) = desk() else {
        return;
    };
    let bot = bot(&desk);
    let speaking = Speaking::as_the_pc(&desk);
    speaking.is_there(&desk);
    send(&desk, &bot, "leak");
    let id = row_of(&desk, "kind", json!("question"))["id"]
        .as_u64()
        .unwrap();
    let says = speaking.wait_told(id);
    let said = serde_json::to_string(&says).unwrap();
    assert!(!said.contains("456789"), "{said}");
    assert!(says.body.contains("[masked]"), "{said}");
    assert_eq!((says.whole, says.offers), (None, Default::default()));
}

#[test]
fn an_answer_is_taken_only_for_what_was_told_and_as_it_was_said() {
    let Some(desk) = desk() else {
        return;
    };
    let (root, mcp) = session(&desk);
    // Rung on the server alone: the user is at it.
    Window::input(&desk.server.user);
    known(&desk, "server");
    mcp.call("fs_read", json!({"path": "own/.env"}));
    desk.at_server.desktop.wait_for(1);
    let speaking = Speaking::as_the_pc(&desk);

    let refused = speaking.act(1, false, None).unwrap_err();
    assert!(refused.contains("already"), "{refused}");
    assert_eq!(state_of(&desk, &root, 1), "pending");

    // From now on the user is at the pc.
    let here = flottille_link::Ring::Here(flottille_link::RingHere {
        age_ms: 0,
        ..Default::default()
    });
    let here = flottille_link::Message::Machine(flottille_link::MachineMessage::Ring(here));
    speaking
        .runtime
        .block_on(speaking.link.send(&here))
        .unwrap();
    known(&desk, "pc");
    mcp.call("fs_read", json!({"path": "told/.env"}));
    speaking.wait_told(2);
    assert!(speaking.act(2, true, None).is_err(), "no words");
    assert!(speaking.act(2, true, Some("0000")).is_err(), "other words");
    assert_eq!(state_of(&desk, &root, 2), "pending");
    // One too long to be said whole.
    let long = format!("{}/.env", ["folder"; 24].join("/"));
    mcp.call("fs_read", json!({"path": long}));
    speaking.wait_told(3);
    assert!(speaking.act(3, true, Some("0000")).is_err(), "not whole");
    assert_eq!(state_of(&desk, &root, 3), "pending");
    // What it did not offer: a choice, words on a request.
    for action in [
        RingAction::Choose("Yes".to_owned()),
        RingAction::Write("Yes".to_owned()),
    ] {
        assert!(speaking.does(3, action, None).is_err(), "not offered");
    }
    // Nor a choice a question has not, whose own is taken.
    let bot = bot(&desk);
    send(&desk, &bot, "choose");
    let rows = desk.server.user.call("notifications.list", json!({}));
    let rows = rows.unwrap()["notifications"].as_array().unwrap().clone();
    let asked = rows.iter().find(|row| row["kind"] == "question").unwrap();
    let asked = asked["id"].as_u64().unwrap();
    speaking.wait_told(asked);
    let choose = |label: &str| speaking.does(asked, RingAction::Choose(label.to_owned()), None);
    let refused = choose("next").unwrap_err();
    assert!(refused.contains("no choice"), "{refused}");
    assert!(answers(&desk, &bot).is_empty());
    choose("dev").unwrap();
    assert_eq!(answers(&desk, &bot), [json!([{"choices": ["dev"]}])]);

    // A viewer answers nothing, a controller does.
    let role = |role| {
        desk.hub
            .with_hub(|hub| hub.change_role("pc", role))
            .unwrap();
        a_moment();
    };
    role(flottille_link::Role::Viewer);
    let refused = speaking.act(2, false, None).unwrap_err();
    assert!(refused.contains("this device"), "{refused}");
    assert_eq!(state_of(&desk, &root, 2), "pending");
    role(flottille_link::Role::Controller);
    speaking.act(2, false, None).unwrap();
    assert_eq!(state_of(&desk, &root, 2), "denied");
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
