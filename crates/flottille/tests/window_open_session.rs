//! `flottille open <id>` for a session of another machine (#2345, `docs/cli.md`): the real command,
//! with no `--machine`, in front of the window, open or not. A hub served in the test and two
//! daemons, with throwaway users; the window is on GPUI's test platform, or played by a listener on
//! its socket. None opens on a screen.

use crate::common;
use crate::remote::Machine;
use crate::window_one_list::{eventually, off, pc_and_server, session, state};
use crate::window_open_bot::{listening, open, paths, started, until};

use std::io::{BufRead as _, BufReader, Write as _};
use std::os::unix::net::UnixListener;
use std::time::{Duration, Instant};

use common::User;
use common::mcp::{Mcp, server_of};
use flottille_window::model::elsewhere_id;
use gpui_kit::TestAppContext;
use serde_json::json;

/// Waits until `pc` lists the session `id` of `server`.
fn listed(pc: &Machine, id: &str) {
    eventually("the pc lists the session", || {
        let lists = pc.user.call("remote.sessions", json!({})).unwrap();
        lists["machines"].to_string().contains(id)
    });
}

/// A session of `machine` in Full, its first turn ended, and the MCP session of its agent.
fn root(machine: &Machine) -> (String, Mcp) {
    let opened = machine.user.received_requests("session/new").len();
    let id = session(machine, "app", "Fix the export");
    let (url, authorization) = server_of(&machine.user, opened);
    machine
        .user
        .call("agent.mode", json!({"agent": id, "mode": "full"}))
        .unwrap();
    (id, Mcp::initialize(&url, &authorization))
}

/// The id of the child the agent of `mcp` launches, on `machine` when one is given.
fn child(mcp: &Mcp, machine: Option<&str>) -> String {
    let mut asked = json!({"kind": "child", "title": "Read it", "brief": "Read the export."});
    if let Some(machine) = machine {
        asked["machine"] = machine.into();
    }
    let launched = mcp.call("agent_launch", asked);
    assert!(!launched.error, "{}", launched.text);
    let at = launched.text.find("(agent ").expect("an agent");
    launched.text[at + 7..at + 19].to_owned()
}

/// What `flottille open <named>` said in front of a window that gives `answers`, and the lines
/// that window heard.
fn played(user: &User, named: &str, answers: &'static [&str]) -> (String, Vec<String>) {
    let socket = paths(user).window_socket();
    let _ = std::fs::remove_file(&socket);
    let window = UnixListener::bind(socket).unwrap();
    window.set_nonblocking(true).unwrap();
    let hears = std::thread::spawn(move || {
        let mut heard = Vec::new();
        for answer in answers {
            let deadline = Instant::now() + Duration::from_secs(20);
            let mut stream = loop {
                match window.accept() {
                    Ok((stream, _)) => break stream,
                    Err(_) if Instant::now() < deadline => {
                        std::thread::sleep(Duration::from_millis(20))
                    }
                    Err(_) => return heard,
                }
            };
            stream.set_nonblocking(false).unwrap();
            let mut line = String::new();
            BufReader::new(&stream).read_line(&mut line).unwrap();
            // A command that waits for no answer is gone.
            let _ = stream.write_all(answer.as_bytes());
            heard.push(line.trim().to_owned());
        }
        heard
    });
    let said = open(user, named);
    (said, hears.join().unwrap())
}

#[gpui_kit::test]
fn open_shows_a_session_of_another_machine(cx: &mut TestAppContext) {
    let (_hub, pc, server) = pc_and_server();
    let here = session(&pc, "app", "Fix the pc part");
    let there = session(&server, "app", "Ship the server part");
    listed(&pc, &there);
    let row = elsewhere_id("server", &there);

    // No window open: one is started on it.
    let (said, page) = started(&pc.user, &there, &row);
    assert_eq!(
        said,
        format!("No window was open: started one on the session of {there} on server.")
    );
    assert_eq!(page, format!("session:{row}"));
    let (shell, cx) = crate::window_bots::window_signing(&pc, cx);
    shell.update(cx, |shell, _| shell.reopen(&page));
    let shows = |id: &str, cx: &mut gpui_kit::VisualTestContext| {
        let page = format!("session:{id}");
        until(&shell, cx, &page, |cx| {
            shell.read_with(cx, |shell, cx| shell.page_name(cx)) == Some(page.clone())
        });
    };
    shows(&row, cx);

    // Open: it comes forward on it, by the same command as for a session of this machine.
    listening(&pc.user, &shell, cx);
    open(&pc.user, &here);
    shows(&here, cx);
    assert_eq!(
        open(&pc.user, &there),
        format!("Asked the window to show the session of {there} on server.")
    );
    shows(&row, cx);
}

#[test]
fn an_id_two_machines_have_is_refused_naming_them() {
    let (_hub, pc, server) = pc_and_server();
    let here = session(&pc, "app", "Fix the pc part");
    let there = session(&server, "app", "Ship the server part");
    listed(&pc, &there);
    // The server's list, as this machine keeps it while that one is off, gives its session the id
    // of one of this machine.
    off(&server);
    off(&pc);
    let store = rusqlite::Connection::open(pc.user.path("state/flottille/flottille.db")).unwrap();
    store
        .execute(
            "UPDATE machine_sessions SET list = replace(list, ?1, ?2)",
            [&there, &here],
        )
        .unwrap();
    drop(store);

    let output = pc.user.run(&["open", &here]);

    assert!(!output.status.success());
    let said = String::from_utf8_lossy(&output.stderr);
    assert!(
        said.contains(&format!(
            "2 of your machines have a session {here}: this machine, server"
        )),
        "{said}"
    );
}

#[test]
fn open_shows_a_sub_agent_of_another_machine_on_its_root_s_page() {
    let (_hub, pc, server) = pc_and_server();
    let (there, mcp) = root(&server);
    let helper = child(&mcp, None);
    eventually("the pc's ghost holds the sub-agent", || {
        pc.user
            .call(
                "remote.ghost",
                json!({"machine": "server", "session": there}),
            )
            .is_ok_and(|ghost| ghost["view"]["tree"].to_string().contains(&helper))
    });

    let (_, heard) = played(&pc.user, &helper, &["ok\n"]);

    assert_eq!(heard, [format!("open {there}@server")]);
}

#[test]
fn open_shows_a_child_launched_on_another_machine_on_its_launcher_s_page() {
    // The server's agents are signed in: it takes a launch.
    let (_hub, pc, server) = crate::window_remote_tree::pc_and_server();
    let (pilot, mcp) = root(&pc);
    let helper = child(&mcp, Some("server"));
    eventually("the child runs on the server", || {
        !state(&server, &helper).is_empty()
    });

    let (_, on_the_pc) = played(&pc.user, &helper, &["ok\n"]);
    let (_, on_the_server) = played(&server.user, &helper, &["ok\n"]);

    assert_eq!(on_the_pc, [format!("open {pilot}")]);
    assert_eq!(on_the_server, [format!("open {pilot}@pc")]);
}

#[test]
fn open_shows_a_session_of_a_machine_that_is_off() {
    let (_hub, pc, server) = pc_and_server();
    let there = session(&server, "app", "Ship the server part");
    listed(&pc, &there);
    off(&server);
    pc.wait_for("server", "offline");

    let (_, heard) = played(&pc.user, &there, &["ok\n"]);

    assert_eq!(heard, [format!("open {there}@server")]);
}

#[test]
fn a_window_of_before_only_comes_forward_for_a_session_of_another_machine() {
    let (_hub, pc, server) = pc_and_server();
    let there = session(&server, "app", "Ship the server part");
    listed(&pc, &there);

    // It takes no machine: it lets the command go with no answer.
    let (said, heard) = played(&pc.user, &there, &["", ""]);

    assert_eq!(heard, [format!("open {there}@server"), "raise".to_owned()]);
    assert!(said.contains("only asked to come to the front"), "{said}");
}
