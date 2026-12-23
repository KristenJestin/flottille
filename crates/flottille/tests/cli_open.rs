//! `flottille open <id>` (`docs/cli.md`): the window comes forward on a bot's page (#2320) or an
//! agent's session, as the default action of a desktop notification asks it (#1002). The open
//! window is played by a listener on its socket, in a throwaway user's runtime folder: no window
//! opens on a screen. A bot's page in the real window is `window_open_bot.rs`.

use crate::common;
use crate::desktop_notifications::{project, root};

use std::io::BufRead as _;
use std::os::unix::net::UnixListener;
use std::time::{Duration, Instant};

use common::User;
use common::mcp::{Mcp, server_of};
use serde_json::json;

/// The next line said to the window, answered with `answer`; empty when none came in time.
fn heard(window: &UnixListener, answer: &str) -> String {
    window.set_nonblocking(true).unwrap();
    let deadline = Instant::now() + Duration::from_secs(20);
    let mut stream = loop {
        match window.accept() {
            Ok((stream, _)) => break stream,
            Err(_) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(20)),
            Err(_) => return String::new(),
        }
    };
    let mut line = String::new();
    std::io::BufReader::new(&stream)
        .read_line(&mut line)
        .unwrap();
    // A command that waits for no answer is gone.
    let _ = std::io::Write::write_all(&mut stream, answer.as_bytes());
    line.trim().to_owned()
}

/// A bot named Ada: its id.
fn ada(user: &User) -> String {
    user.call(
        "bot.create",
        json!({"name": "Ada", "look": {"colour": "#4f8cf7"}, "mode": "full"}),
    )
    .unwrap()["bot"]["id"]
        .as_str()
        .unwrap()
        .to_owned()
}

/// What `flottille open <named>` printed, while a window said `answers` to what it was asked: the
/// lines it heard too.
fn opened(user: &User, named: &str, answers: &'static [&str]) -> (String, Vec<String>) {
    let window = UnixListener::bind(user.path("runtime/flottille/window.sock")).unwrap();
    let hears = std::thread::spawn(move || {
        answers
            .iter()
            .map(|answer| heard(&window, answer))
            .collect::<Vec<_>>()
    });
    let output = user.run(&["open", named]);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    (
        String::from_utf8(output.stdout).unwrap(),
        hears.join().unwrap(),
    )
}

#[test]
fn open_asks_the_open_window_for_the_session_of_the_agent() {
    let user = User::with_fake_agent();
    project(&user);
    let (id, _) = root(&user, "hello");
    let window = UnixListener::bind(user.path("runtime/flottille/window.sock")).unwrap();

    let output = user.run(&["open", &id]);

    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let (stream, _) = window.accept().unwrap();
    let mut line = String::new();
    std::io::BufReader::new(stream)
        .read_line(&mut line)
        .unwrap();
    assert_eq!(line.trim(), format!("open {id}"));
}

#[test]
fn open_names_no_agent_that_is_not_there() {
    let user = User::with_fake_agent();
    project(&user);

    let output = user.run(&["open", "nobody"]);

    assert!(!output.status.success());
}

#[test]
fn open_says_that_a_bot_is_not_there() {
    let user = User::with_fake_agent();
    ada(&user);

    let output = user.run(&["open", "Grace"]);

    assert!(!output.status.success());
    assert_eq!(String::from_utf8_lossy(&output.stdout), "");
    let said = String::from_utf8_lossy(&output.stderr);
    assert!(
        said.contains("there is no bot and no session Grace"),
        "{said}"
    );
}

#[test]
fn open_only_brings_forward_a_window_of_before_and_says_so() {
    let user = User::with_fake_agent();
    let id = ada(&user);

    // It does not know a bot's page: it lets the command go with no answer.
    let (said, heard) = opened(&user, "Ada", &["", ""]);

    assert_eq!(heard, [format!("open bot:{id}"), "raise".to_owned()]);
    assert!(said.contains("only asked to come to the front"), "{said}");
    assert!(!said.contains("Asked the window to show"), "{said}");
}

#[test]
fn open_shows_a_bot_s_agent_on_the_bot_s_page() {
    let user = User::with_fake_agent();
    project(&user);
    let id = ada(&user);
    let sessions = user.received_requests("session/new").len();
    user.call("bot.send", json!({"bot": id, "message": "hello"}))
        .unwrap();
    let (url, authorization) = server_of(&user, sessions);
    let launched = Mcp::initialize(&url, &authorization).call(
        "agent_launch",
        json!({"kind": "child", "title": "Find it", "brief": "Read it.", "project": "app"}),
    );
    assert!(!launched.error, "{}", launched.text);
    let child = launched
        .text
        .split(|c: char| !c.is_ascii_hexdigit())
        .find(|word| word.len() == 12)
        .unwrap()
        .to_owned();
    assert_ne!(child, id);

    let (said, heard) = opened(&user, &child, &["ok\n"]);

    assert_eq!(heard, [format!("open bot:{id}")]);
    assert_eq!(said.trim(), "Asked the window to show Ada's page.");
}
