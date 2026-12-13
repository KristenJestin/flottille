//! The agent's browser drives the system's own Chromium (#1763): Playwright MCP is given
//! `--executable-path` for a browser the system installed alone, which starts confined as any,
//! and whose version, far from the one Playwright is built for, the card and doctor say.
//!
//! No test can make a file root's: the daemon is given a folder of the test's as the system's
//! root (`FLOTTILLE_TEST_SYSTEM_ROOT`, read by a test build alone), owned by the test's user as
//! root. The browser there is the fake MCP server, which plays Chrome when its server starts it.

use crate::common;

use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use common::User;
use common::mcp::{Mcp, server_of};
use serde_json::{Value, json};

use crate::connections::playwright;

const PLAYWRIGHT_VERSION: &str = "1.66.0-alpha-2026-11-18";

/// What the fake says of its version as a system Chromium.
const CHROMIUM: &str = "140.0.7339.185";

fn fake_mcp() -> PathBuf {
    let path = Path::new(env!("CARGO_BIN_EXE_flottille")).with_file_name("flottille-fake-mcp");
    assert!(
        path.exists(),
        "{} is missing: `cargo build -p flottille-fake-mcp` first",
        path.display()
    );
    path
}

fn eventually(what: &str, mut check: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(20);
    while !check() {
        assert!(Instant::now() < deadline, "{what} never happened");
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// A user whose agents are the fake agent, whose system's root is its folder `system`.
fn user() -> User {
    let user = User::with_fake_agent().with_fake_playwright(&fake_mcp());
    std::fs::create_dir_all(user.path("system")).unwrap();
    let root = user.path("system").display().to_string();
    let user = user.with_env("FLOTTILLE_TEST_SYSTEM_ROOT", &root);
    user.fake_script(json!({"turns": [{"when": "", "do": [{"say": "ready"}]}]}));
    user
}

/// The fake installed as a browser at `at` under the system's root, in `mode`: its path.
fn installed(user: &User, at: &str, mode: u32) -> String {
    let file = user.path("system").join(at.trim_start_matches('/'));
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::copy(fake_mcp(), &file).unwrap();
    std::fs::set_permissions(&file, std::fs::Permissions::from_mode(mode)).unwrap();
    file.display().to_string()
}

/// Playwright MCP's own script, under npx's folder, beside a playwright-core built for Chromium
/// `built_for`: the path the fake's process holds as Node's does.
fn npm_package(user: &User, built_for: &str) -> PathBuf {
    let modules = user.path("npx/lib/node_modules");
    let entry = modules.join("@playwright/mcp/cli.js");
    std::fs::create_dir_all(entry.parent().unwrap()).unwrap();
    std::fs::write(&entry, "").unwrap();
    std::fs::create_dir_all(modules.join("playwright-core")).unwrap();
    std::fs::write(
        modules.join("playwright-core/browsers.json"),
        json!({"browsers": [{"name": "chromium", "revision": "1200",
            "browserVersion": built_for}]})
        .to_string(),
    )
    .unwrap();
    entry
}

fn logged(user: &User, event: &str) -> Vec<Value> {
    std::fs::read_to_string(user.path("browser-log.jsonl"))
        .unwrap_or_default()
        .lines()
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .filter(|line| line["event"] == event)
        .collect()
}

/// The connection `browser`, on the fake as `playwright-mcp`, given `options`.
fn declared(user: &User, script: &Value, options: &[&str]) {
    user.call(
        "extension.set",
        json!({"name": "connections", "enabled": true}),
    )
    .unwrap();
    std::fs::write(user.path("browser-script.json"), script.to_string()).unwrap();
    let mut command = vec!["playwright-mcp"];
    command.extend(options);
    user.call(
        "connection.add",
        json!({"name": "browser", "about": "A browser for the tests.", "command": command}),
    )
    .unwrap();
}

fn connection(user: &User) -> Value {
    user.call("connection.list", json!({})).unwrap()["connections"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["name"] == "browser")
        .cloned()
        .unwrap()
}

/// Reviewed and accepted, opening pages passed; an agent's session of the project `app`.
fn ready(user: &User) -> Mcp {
    user.call("connection.review", json!({"name": "browser"}))
        .unwrap();
    user.call(
        "connection.accept",
        json!({"name": "browser", "actions": {"browser_navigate": "passes"}}),
    )
    .unwrap();
    let folder = user.path("work/app");
    user.git_init(&folder);
    std::fs::write(folder.join("README.md"), "app\n").unwrap();
    user.git(&folder, &["add", "."]);
    user.git(&folder, &["commit", "--quiet", "-m", "start"]);
    user.call("project.add", json!({"folder": folder, "name": "app"}))
        .unwrap();
    let opened = user.received_requests("session/new").len();
    user.call("agent.run", json!({"project": "app", "message": "start"}))
        .unwrap();
    let (url, authorization) = server_of(user, opened);
    Mcp::initialize(&url, &authorization)
}

/// Whether this machine starts the agent's browser: with a user namespace, or Landlock ruling
/// connecting; elsewhere it is refused (`without_isolation_the_login_refuses_to_fill`).
fn browsers_start() -> bool {
    let starts = common::user_namespaces() || common::landlock_abi() >= 9;
    if !starts {
        eprintln!("skipped: this machine refuses user namespaces, and the browser with them");
    }
    starts
}

fn open_page(mcp: &Mcp) {
    let answer = mcp.call(
        "conn_browser",
        json!({"action": "browser_navigate",
            "arguments": {"url": "https://shop.example.com/products"}}),
    );
    assert!(!answer.error, "{}", answer.text);
}

#[test]
fn a_system_chromium_owned_by_root_is_accepted_and_the_browser_starts_confined() {
    if !browsers_start() {
        return;
    }
    let user = user();
    let browser = installed(&user, "/usr/lib/chromium/chromium", 0o555);
    // A socket of the user's runtime folder, which no confined command reaches.
    let bus = user.path("runtime/bus");
    std::fs::create_dir_all(user.path("runtime")).unwrap();
    let _listening = std::os::unix::net::UnixListener::bind(&bus).unwrap();
    let mut script = playwright(PLAYWRIGHT_VERSION);
    script["chrome_probe"] = json!(bus);
    declared(&user, &script, &["--executable-path", &browser]);
    let mcp = ready(&user);

    open_page(&mcp);

    // The system's browser is the one that runs.
    let started = logged(&user, "browser");
    assert_eq!(started[0]["chrome_program"], json!(browser), "{started:?}");
    eventually("the browser tries the socket", || {
        !logged(&user, "chrome").is_empty()
    });
    let chrome = &logged(&user, "chrome")[0];
    assert_eq!(chrome["program"], json!(browser), "{chrome}");
    // Confined: not there at all in its namespace, or refused by Landlock without one.
    if common::user_namespaces() {
        assert_eq!(chrome["probe"], "NotFound", "{chrome}");
    } else {
        assert_ne!(chrome["probe"], "connected", "{chrome}");
    }
    // Its version is near enough, or unknown: nothing is said.
    assert_eq!(connection(&user)["browser_warning"], Value::Null);
}

#[test]
fn a_path_the_user_owns_or_can_write_is_refused_with_the_reason() {
    let user = user();
    // The user's own, outside the system's folders.
    let own = user.path("bin/chromium");
    std::fs::create_dir_all(own.parent().unwrap()).unwrap();
    std::fs::copy(fake_mcp(), &own).unwrap();
    std::fs::set_permissions(&own, std::fs::Permissions::from_mode(0o555)).unwrap();
    // In the system's folders, and the user can write it.
    let writable = installed(&user, "/usr/lib/chromium/chromium", 0o755);
    for (path, says) in [
        (own.display().to_string(), "under none of"),
        (writable, "the user can write it"),
    ] {
        declared(
            &user,
            &playwright(PLAYWRIGHT_VERSION),
            &[&format!("--executable-path={path}")],
        );
        let refused = user
            .call("connection.review", json!({"name": "browser"}))
            .unwrap_err();
        assert!(refused.1.contains("is not started while"), "{}", refused.1);
        assert!(refused.1.contains("--executable-path"), "{}", refused.1);
        assert!(refused.1.contains(says), "{says}: {}", refused.1);
        assert!(refused.1.contains("owned by root"), "{}", refused.1);
        // Said without the path.
        assert!(!refused.1.contains(&path), "{}", refused.1);
        assert!(logged(&user, "start").is_empty(), "it ran");
        user.call("connection.remove", json!({"name": "browser"}))
            .unwrap();
    }
}

#[test]
fn a_browser_whose_version_is_far_from_playwrights_starts_and_says_so() {
    if !browsers_start() {
        return;
    }
    let user = user();
    let browser = installed(&user, "/usr/lib/chromium/chromium", 0o555);
    let mut script = playwright(PLAYWRIGHT_VERSION);
    script["entry"] = json!(npm_package(&user, "147.0.7600.0"));
    declared(&user, &script, &["--executable-path", &browser]);
    let mcp = ready(&user);

    eventually("the card says the version", || {
        connection(&user)["browser_warning"].is_string()
    });
    let said = connection(&user)["browser_warning"]
        .as_str()
        .unwrap()
        .to_owned();
    for words in [CHROMIUM, "147.0.7600.0", "may misbehave", browser.as_str()] {
        assert!(said.contains(words), "{words}: {said}");
    }
    // It is not refused: the browser starts.
    open_page(&mcp);
    assert!(!logged(&user, "browser").is_empty());
    // Doctor says it too.
    let doctor = user.run(&["doctor", "--json"]);
    let report: Value = serde_json::from_slice(&doctor.stdout).unwrap();
    assert!(
        report["warnings"]
            .as_array()
            .unwrap()
            .iter()
            .any(|warning| warning.as_str().is_some_and(|w| w.contains(&said))),
        "{report}"
    );
    let text = String::from_utf8_lossy(&user.run(&["doctor"]).stdout).into_owned();
    assert!(text.contains("may misbehave"), "{text}");
}

#[test]
fn a_browser_whose_version_is_near_playwrights_says_nothing() {
    if !browsers_start() {
        return;
    }
    let user = user();
    let browser = installed(&user, "/usr/lib/chromium/chromium", 0o555);
    let mut script = playwright(PLAYWRIGHT_VERSION);
    script["entry"] = json!(npm_package(&user, "141.0.7390.0"));
    declared(&user, &script, &["--executable-path", &browser]);
    let mcp = ready(&user);
    open_page(&mcp);
    // Long enough for a check that would say something.
    std::thread::sleep(Duration::from_secs(2));
    assert_eq!(connection(&user)["browser_warning"], Value::Null);
}
