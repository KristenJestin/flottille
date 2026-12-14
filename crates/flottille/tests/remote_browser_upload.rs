//! A file an agent uploads through its browser, in a session on another machine (#1738,
//! `docs/remote.md`, "Machines are one"): a hub served in the test on 127.0.0.1 and two daemons,
//! each with its own temporary HOME and XDG folders and no keyring; the fake Playwright MCP on the
//! session's machine alone. The session reads and sends the files of its own place, on its own
//! machine, as a session there does: only the request the gate holds crosses the link, and the
//! user answers it from the other machine.

use crate::common;
use crate::remote;

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use common::User;
use common::mcp::{Mcp, server_of};
use remote::{Machine, WAIT, pc_and_server, signed};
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

fn eventually(what: &str, check: impl Fn() -> bool) {
    let deadline = Instant::now() + WAIT;
    while !check() {
        assert!(Instant::now() < deadline, "{what} never happened");
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// The fake Playwright MCP: a page whose button opens a file chooser.
fn script() -> Value {
    let tool = |name: &str, properties: Value| {
        json!({"name": name, "description": format!("{name} of the browser."),
            "inputSchema": {"type": "object", "properties": properties}})
    };
    json!({
        "server": {"name": "Playwright", "version": "1.66.0-alpha-2026-11-18"},
        "tools": [
            tool("browser_navigate", json!({"url": {"type": "string"}})),
            tool("browser_click", json!({"element": {"type": "string"}, "target": {"type": "string"}})),
            tool("browser_file_upload", json!({"paths": {"type": "array", "items": {"type": "string"}}})),
        ],
        "answers": {"browser_click": {"text": "clicked", "chooser": true}},
        "pages": {"https://shop.example.com/delivery": {"title": "Delivery · Invented shop"}},
    })
}

/// `pc` and `server` linked; on `server` the project `app`, the connection `browser` on the fake
/// Playwright MCP, and a session of `app` the user started from `pc`, in Ask: its id and its MCP
/// session.
fn session_on_server() -> (remote::TestHub, Machine, Machine, String, Mcp) {
    let user = User::with_fake_agent().with_fake_playwright(&fake_mcp());
    user.fake_script(json!({"turns": [{"when": "", "do": [{"say": "ready"}]}]}));
    let (hub, pc, server) = pc_and_server(user);
    let folder = server.user.path("work/app");
    server.user.git_init(&folder);
    std::fs::write(folder.join("README.md"), "app\n").unwrap();
    server.user.git(&folder, &["add", "."]);
    server
        .user
        .git(&folder, &["commit", "--quiet", "-m", "start"]);
    server
        .user
        .call("project.add", json!({"folder": folder, "name": "app"}))
        .unwrap();
    server
        .user
        .call(
            "extension.set",
            json!({"name": "connections", "enabled": true}),
        )
        .unwrap();
    std::fs::write(
        server.user.path("browser-script.json"),
        script().to_string(),
    )
    .unwrap();
    server
        .user
        .call(
            "connection.add",
            json!({"name": "browser", "about": "A browser for the tests.",
                "command": ["playwright-mcp"]}),
        )
        .unwrap();
    server
        .user
        .call(
            "connection.accept",
            json!({"name": "browser", "actions": {"browser_navigate": "passes",
                "browser_click": "passes"}}),
        )
        .unwrap();
    let opened = server.user.received_requests("session/new").len();
    let started = pc.raw(&signed(
        &pc.device(),
        "1",
        "server",
        "agent.run",
        json!({"project": "app", "message": "attach the proof"}),
    ));
    let id = started["result"]["agent"]["id"]
        .as_str()
        .unwrap_or_else(|| panic!("not started: {started}"))
        .to_owned();
    let mode = pc.raw(&signed(
        &pc.device(),
        "2",
        "server",
        "agent.mode",
        json!({"agent": id, "mode": "ask"}),
    ));
    assert!(mode["error"].is_null(), "{mode}");
    let (url, authorization) = server_of(&server.user, opened);
    (hub, pc, server, id, Mcp::initialize(&url, &authorization))
}

/// The files the fake's page received on `machine`, each `{name, text}`.
fn uploaded(machine: &Machine) -> Vec<Value> {
    let log = std::fs::read_to_string(machine.user.path("browser-log.jsonl")).unwrap_or_default();
    log.lines()
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .filter(|line| line["event"] == "upload" && line["cancelled"] == false)
        .flat_map(|line| line["files"].as_array().cloned().unwrap_or_default())
        .collect()
}

fn upload(mcp: &Mcp, path: &str) -> common::mcp::Answer {
    mcp.call(
        "conn_browser",
        json!({"action": "browser_file_upload", "arguments": {"paths": [path]}}),
    )
}

#[test]
fn a_session_on_another_machine_uploads_a_file_of_its_own_place_the_same_way() {
    let (_hub, pc, server, _id, mcp) = session_on_server();
    let place = server.user.path("work/app");
    std::fs::write(place.join("proof.txt"), "Delivered on Monday.\n").unwrap();
    // The same path on pc holds another file, which never goes.
    std::fs::create_dir_all(pc.user.path("work/app")).unwrap();
    std::fs::write(pc.user.path("work/app/proof.txt"), "pc's own file\n").unwrap();
    let opened = mcp.call(
        "conn_browser",
        json!({"action": "browser_navigate",
            "arguments": {"url": "https://shop.example.com/delivery"}}),
    );
    assert!(!opened.error, "{}", opened.text);
    let clicked = mcp.call(
        "conn_browser",
        json!({"action": "browser_click", "arguments": {"element": "Attach", "target": "e3"}}),
    );
    assert!(clicked.text.contains("[File chooser]"), "{}", clicked.text);

    // A file of its place, with no secret: at once, as on one machine.
    let sent = upload(&mcp, "proof.txt");
    assert!(!sent.error, "{}", sent.text);
    let files = uploaded(&server);
    assert_eq!(files.len(), 1, "{files:?}");
    assert_eq!(files[0]["text"], "Delivered on Monday.\n");

    // A file outside its place asks the user, who answers from pc.
    let clicked = mcp.call(
        "conn_browser",
        json!({"action": "browser_click", "arguments": {"element": "Attach", "target": "e3"}}),
    );
    assert!(clicked.text.contains("[File chooser]"), "{}", clicked.text);
    let outside = server.user.path("elsewhere");
    std::fs::create_dir_all(&outside).unwrap();
    std::fs::write(outside.join("photo.png"), "a picture of the parcel").unwrap();
    let asked = upload(&mcp, outside.join("photo.png").to_str().unwrap());
    let number: u64 = asked
        .text
        .strip_prefix("Waiting for the user's approval, request #")
        .and_then(|rest| rest.split_once('.'))
        .map(|(number, _)| number.parse().unwrap())
        .unwrap_or_else(|| panic!("not held: {}", asked.text));
    let listed = pc.raw(&signed(
        &pc.device(),
        "3",
        "server",
        "approval.list",
        json!({}),
    ));
    let says = listed["result"].to_string();
    assert!(
        says.contains("photo.png") && says.contains("outside your place"),
        "{says}"
    );
    let approved = pc.raw(&signed(
        &pc.device(),
        "4",
        "server",
        "approval.approve",
        json!({"number": number}),
    ));
    assert!(approved["error"].is_null(), "{approved}");
    eventually("the file allowed is sent", || uploaded(&server).len() == 2);
    assert_eq!(uploaded(&server)[1]["text"], "a picture of the parcel");
    // Nothing of the browser runs on pc.
    assert!(!pc.user.path("browser-log.jsonl").exists());
}
