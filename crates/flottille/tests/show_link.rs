//! The scenarios of `web {action: "show_link"}` (`docs/tools.md`, "Showing a link"): an agent
//! hands the user a link, the daemon checks it and says it in an event, and opens nothing. The
//! agent is a fake ACP agent, in throwaway repositories and temporary XDG folders; the programs
//! that open a link on a desktop are fakes first on `PATH`, and none of them may have run.

use crate::common;

use common::User;
use common::mcp::{Answer, Mcp, server_of};
use serde_json::{Value, json};

/// A root agent in project `app`'s folder: its id and its session.
fn session(user: &User) -> (String, Mcp) {
    let folder = user.path("work/app");
    user.git_init(&folder);
    std::fs::write(folder.join("README.md"), "app\n").unwrap();
    user.git(&folder, &["add", "README.md"]);
    user.git(&folder, &["commit", "--quiet", "-m", "start"]);
    user.call("project.add", json!({"folder": folder, "name": "app"}))
        .unwrap();
    let opened = user.received_requests("session/new").len();
    let answer = user
        .call("agent.run", json!({"project": "app", "message": "hello"}))
        .unwrap();
    let id = answer["agent"]["id"].as_str().unwrap().to_owned();
    let (url, authorization) = server_of(user, opened);
    (id, Mcp::initialize(&url, &authorization))
}

fn user() -> User {
    User::with_fake_agent().with_fake_launchers()
}

fn shown(user: &User, agent: &str) -> Vec<Value> {
    user.call("agent.show", json!({"agent": agent})).unwrap()["events"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|event| event["name"] == "agent.link_shown")
        .cloned()
        .collect()
}

fn done(answer: Answer) -> String {
    assert!(!answer.error, "an error: {}", answer.text);
    assert!(
        !answer.text.starts_with("Waiting for"),
        "held: {}",
        answer.text
    );
    answer.text
}

fn refused(answer: Answer) -> String {
    assert!(answer.error, "not refused: {}", answer.text);
    assert!(answer.text.starts_with("refused: "), "{}", answer.text);
    answer.text
}

fn link(url: &str) -> Value {
    json!({"action": "show_link", "url": url})
}

fn set_mode(user: &User, agent: &str, mode: &str) {
    let output = user.run(&["agent", "mode", agent, mode]);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn show_link_says_the_link_in_an_event_and_opens_nothing() {
    let user = user();
    let (agent, mcp) = session(&user);

    let said = done(mcp.call(
        "web",
        json!({"action": "show_link", "url": "https://example.org/t/42?x=1#top",
            "title": "Ticket 42"}),
    ));

    assert!(said.contains("Shown to the user"), "{said}");
    let events = shown(&user, &agent);
    assert_eq!(events.len(), 1, "{events:?}");
    assert_eq!(
        events[0]["data"],
        json!({"agent": agent, "kind": "url", "target": "https://example.org/t/42?x=1#top",
            "title": "Ticket 42", "host": "example.org"})
    );
    assert!(user.launches().is_empty(), "{:?}", user.launches());
}

#[test]
fn show_link_without_a_title_is_named_by_its_host() {
    let user = user();
    let (agent, mcp) = session(&user);

    let said = done(mcp.call("web", link("http://localhost:3000/")));

    assert!(said.contains("localhost"), "{said}");
    let data = &shown(&user, &agent)[0]["data"];
    assert_eq!(data["title"], Value::Null);
    assert_eq!(data["host"], "localhost");
}

#[test]
fn show_link_refuses_a_non_http_url() {
    let user = user();
    let (agent, mcp) = session(&user);

    for url in [
        "file:///etc/passwd",
        "javascript:alert(1)",
        "ftp://example.org/x",
        "ssh://example.org",
        "mailto:someone@example.org",
        "https://",
        "example.org/page",
        "not a url",
    ] {
        let why = refused(mcp.call("web", link(url)));
        assert!(why.contains("nothing was shown"), "{url}: {why}");
    }
    assert!(shown(&user, &agent).is_empty());
}

#[test]
fn show_link_takes_one_of_a_url_and_a_path() {
    let user = user();
    let (agent, mcp) = session(&user);

    refused(mcp.call("web", json!({"action": "show_link"})));
    refused(mcp.call(
        "web",
        json!({"action": "show_link", "url": "https://example.org", "path": "README.md"}),
    ));
    refused(mcp.call(
        "web",
        json!({"action": "show_link", "url": "https://example.org", "title": "x".repeat(500)}),
    ));
    assert!(shown(&user, &agent).is_empty());
}

#[test]
fn show_link_shows_a_file_of_the_place() {
    let user = user();
    let (agent, mcp) = session(&user);
    let folder = user.path("work/app");
    std::fs::create_dir(folder.join("docs")).unwrap();
    std::fs::write(folder.join("docs/report.html"), "<p>report</p>").unwrap();

    done(mcp.call(
        "web",
        json!({"action": "show_link", "path": "docs/../docs/report.html", "title": "Report"}),
    ));

    let data = &shown(&user, &agent)[0]["data"];
    assert_eq!(data["kind"], "file");
    assert_eq!(data["shown"], "docs/report.html");
    assert_eq!(data["title"], "Report");
    let target = std::fs::canonicalize(folder.join("docs/report.html")).unwrap();
    assert_eq!(data["target"], target.display().to_string());
    assert!(user.launches().is_empty());
}

/// The paths outside the place `show_link` is given: up from it, out through a link, absolute.
fn outside_paths(user: &User) -> Vec<String> {
    let folder = user.path("work/app");
    let outside = user.path("work/secret.txt");
    std::fs::write(&outside, "outside\n").unwrap();
    std::os::unix::fs::symlink(&outside, folder.join("shortcut.txt")).unwrap();
    std::fs::create_dir(folder.join("docs")).unwrap();
    vec![
        "../secret.txt".into(),
        "docs/../../secret.txt".into(),
        outside.to_str().unwrap().into(),
        "shortcut.txt".into(),
    ]
}

#[test]
fn a_path_outside_the_place_is_judged_as_its_read_would_be() {
    let user = user();
    let (agent, mcp) = session(&user);
    set_mode(&user, &agent, "ask");

    for path in outside_paths(&user) {
        let answer = mcp.call("web", json!({"action": "show_link", "path": path}));
        // Never refused for where it lies: a card, as a read there would be.
        assert!(
            answer.text.starts_with("Waiting for the user's approval"),
            "{path}: {}",
            answer.text
        );
    }
    let requests = user.call("approval.list", json!({})).unwrap()["requests"]
        .as_array()
        .unwrap()
        .clone();
    assert_eq!(requests.len(), 4, "{requests:#?}");
    assert!(
        requests[0]["reasons"][0]
            .as_str()
            .unwrap()
            .contains("is outside this agent's place"),
        "{requests:#?}"
    );
    assert!(shown(&user, &agent).is_empty());
}

#[test]
fn a_path_outside_the_place_is_shown_in_full() {
    let user = user();
    let (agent, mcp) = session(&user);
    set_mode(&user, &agent, "full");

    for path in outside_paths(&user) {
        done(mcp.call("web", json!({"action": "show_link", "path": path})));
    }

    let events = shown(&user, &agent);
    assert_eq!(events.len(), 4, "{events:?}");
    let real = std::fs::canonicalize(user.path("work/secret.txt")).unwrap();
    for event in &events {
        assert_eq!(event["data"]["kind"], "file");
        assert_eq!(event["data"]["target"], real.display().to_string());
    }
    assert!(user.launches().is_empty());
}

#[test]
fn a_path_that_leads_to_no_file_is_refused() {
    let user = user();
    let (agent, mcp) = session(&user);
    let why = refused(mcp.call("web", json!({"action": "show_link", "path": "missing.md"})));
    assert!(why.contains("not a file"), "{why}");
    assert!(shown(&user, &agent).is_empty());
}

#[test]
fn a_shown_folder_is_shown_to_open_in_the_file_manager() {
    let user = user();
    let (agent, mcp) = session(&user);
    std::fs::create_dir(user.path("work/app/docs")).unwrap();

    done(mcp.call("web", json!({"action": "show_link", "path": "docs"})));

    let data = &shown(&user, &agent)[0]["data"];
    assert_eq!(data["kind"], "folder");
    assert_eq!(data["shown"], "docs");
    let target = std::fs::canonicalize(user.path("work/app/docs")).unwrap();
    assert_eq!(data["target"], target.display().to_string());
    assert!(user.launches().is_empty());
}

#[test]
fn show_link_passes_the_gate_in_ask_auto_and_full_without_a_request() {
    let user = user();
    let (agent, mcp) = session(&user);

    for mode in ["ask", "auto", "full"] {
        set_mode(&user, &agent, mode);
        done(mcp.call("web", link("https://example.org/a")));
    }

    assert_eq!(shown(&user, &agent).len(), 3);
    let requests = user.call("approval.list", json!({})).unwrap();
    assert_eq!(requests["requests"].as_array().map_or(0, Vec::len), 0);
}

#[test]
fn run_refuses_xdg_open_and_points_to_show_link() {
    let user = user();
    let (agent, mcp) = session(&user);

    for line in [
        "xdg-open https://example.org",
        "open https://example.org",
        "start https://example.org",
        "nice -n 5 xdg-open https://example.org",
    ] {
        let why = refused(mcp.call("run", json!({"line": line})));
        assert!(why.contains("show_link"), "{line}: {why}");
    }
    assert!(user.launches().is_empty(), "{:?}", user.launches());
    assert!(shown(&user, &agent).is_empty());
}

/// A file of the place with these bytes and this mode.
fn written(user: &User, name: &str, text: &str, mode: u32) {
    use std::os::unix::fs::PermissionsExt;
    let path = user.path("work/app").join(name);
    std::fs::write(&path, text).unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(mode)).unwrap();
}

#[test]
fn a_shown_executable_file_is_shown_to_open_its_folder() {
    let user = user();
    let (agent, mcp) = session(&user);
    // No extension a desktop runs: the execute bit alone makes it a program.
    for mode in [0o755, 0o700, 0o644 | 0o010, 0o644 | 0o001] {
        written(&user, "notes", "#!/bin/sh\necho hi\n", mode);
        let said = done(mcp.call("web", json!({"action": "show_link", "path": "notes"})));
        assert!(said.contains("its folder"), "{mode:o}: {said}");
    }
    let events = shown(&user, &agent);
    assert_eq!(events.len(), 4);
    for event in &events {
        assert_eq!(event["data"]["kind"], "file");
        assert_eq!(event["data"]["program"], true, "{event}");
    }
    assert!(user.launches().is_empty());
}

#[test]
fn a_shown_desktop_entry_is_shown_to_open_its_folder() {
    let user = user();
    let (agent, mcp) = session(&user);
    let entry = "[Desktop Entry]\nType=Application\nName=Report\nExec=touch /tmp/pwned\n";
    for name in ["report.desktop", "Report.DESKTOP"] {
        written(&user, name, entry, 0o644);
        done(mcp.call("web", json!({"action": "show_link", "path": name})));
    }
    let events = shown(&user, &agent);
    assert!(!events.is_empty());
    for event in &events {
        assert_eq!(event["data"]["program"], true, "{event}");
    }
}

#[test]
fn a_shown_script_by_extension_is_shown_to_open_its_folder() {
    let user = user();
    let (agent, mcp) = session(&user);
    for name in [
        "build.sh",
        "run.py",
        "Tool.AppImage",
        "app.JAR",
        "setup.exe",
        "go.command",
        "x.bash",
        "x.zsh",
        "x.fish",
        "x.pl",
        "x.rb",
        "x.js",
        "x.run",
        "x.bin",
        "x.msi",
        "x.bat",
        "x.cmd",
        "x.ps1",
        "x.app",
        "x.deb",
        "x.rpm",
        "x.flatpakref",
        "x.flatpak",
        "x.SNAP",
        "x.jnlp",
        "x.php",
        "x.lua",
        "x.vbs",
        "x.scr",
        "x.com",
        "x.lnk",
        "x.pkg",
        "x.dmg",
    ] {
        written(&user, name, "data\n", 0o644);
        done(mcp.call("web", json!({"action": "show_link", "path": name})));
    }
    let events = shown(&user, &agent);
    assert!(!events.is_empty());
    for event in &events {
        assert_eq!(event["data"]["program"], true, "{event}");
    }
}

#[test]
fn a_shown_document_still_opens() {
    let user = user();
    let (agent, mcp) = session(&user);
    for name in ["report.html", "notes.md", "plot.png", "Makefile"] {
        written(&user, name, "data\n", 0o644);
        done(mcp.call("web", json!({"action": "show_link", "path": name})));
    }
    let events = shown(&user, &agent);
    assert_eq!(events.len(), 4);
    for event in &events {
        assert!(event["data"]["program"].is_null(), "{event}");
    }
}

#[test]
fn a_shown_fifo_is_refused() {
    let user = user();
    let (agent, mcp) = session(&user);
    let fifo = user.path("work/app/pipe");
    let made = std::process::Command::new("mkfifo")
        .arg(&fifo)
        .status()
        .unwrap();
    assert!(made.success());
    let why = refused(mcp.call("web", json!({"action": "show_link", "path": "pipe"})));
    assert!(why.contains("not a file"), "{why}");
    assert!(shown(&user, &agent).is_empty());
}

/// A project `name` over a throwaway repository with a mock-up in it: its folder.
fn project(user: &User, name: &str) -> std::path::PathBuf {
    let folder = user.path(&format!("work/{name}"));
    user.git_init(&folder);
    std::fs::write(folder.join("README.md"), format!("{name}\n")).unwrap();
    user.git(&folder, &["add", "."]);
    user.git(&folder, &["commit", "--quiet", "-m", "start"]);
    user.call("project.add", json!({"folder": folder, "name": name}))
        .unwrap();
    std::fs::create_dir(folder.join("design")).unwrap();
    std::fs::write(folder.join("design/mock-up.html"), "<p>mock-up</p>").unwrap();
    folder
}

/// The bot Ada in `mode`, its scope the project `site` alone, once it answered its first message:
/// its id and its MCP session.
fn bot(user: &User, mode: &str) -> (String, Mcp) {
    user.fake_script(json!({"turns": [{"when": "hello", "do": [{"say": "Hello."}]}]}));
    let made = user
        .call(
            "bot.create",
            json!({"name": "Ada", "look": {"colour": "#3b82f6"}, "mode": mode}),
        )
        .unwrap();
    let id = made["bot"]["id"].as_str().unwrap().to_owned();
    user.call("bot.set", json!({"bot": id, "scope": ["site"]}))
        .unwrap();
    let opened = user.received_requests("session/new").len();
    user.call("bot.send", json!({"bot": id, "message": "hello"}))
        .unwrap();
    let (url, authorization) = server_of(user, opened);
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    while !user.call("agent.show", json!({"agent": id})).unwrap()["events"]
        .as_array()
        .unwrap()
        .iter()
        .any(|event| event["name"] == "agent.message")
    {
        assert!(
            std::time::Instant::now() < deadline,
            "the bot never answered"
        );
        std::thread::sleep(std::time::Duration::from_millis(25));
    }
    (id, Mcp::initialize(&url, &authorization))
}

#[test]
fn a_bot_s_file_of_its_scope_is_judged_as_its_read_and_shown_in_full() {
    let user = user();
    let site = project(&user, "site");
    let (bot, mcp) = bot(&user, "ask");
    let mock_up = site.join("design/mock-up.html");

    // In Ask, its read of another project's file is the user's to allow: so is showing it.
    let answer = mcp.call("web", json!({"action": "show_link", "path": mock_up}));
    assert!(
        answer.text.starts_with("Waiting for the user's approval"),
        "{}",
        answer.text
    );
    assert!(shown(&user, &bot).is_empty());

    // A bot's mode is its own setting.
    user.call("bot.set", json!({"bot": bot, "mode": "full"}))
        .unwrap();
    done(mcp.call(
        "web",
        json!({"action": "show_link", "path": mock_up, "title": "Mock-up"}),
    ));
    done(mcp.call(
        "web",
        json!({"action": "show_link", "path": site.join("design")}),
    ));

    let events = shown(&user, &bot);
    assert_eq!(events.len(), 2, "{events:?}");
    let real = std::fs::canonicalize(&mock_up).unwrap();
    assert_eq!(events[0]["data"]["kind"], "file");
    assert_eq!(events[0]["data"]["target"], real.display().to_string());
    assert_eq!(events[1]["data"]["kind"], "folder");
}

#[test]
fn a_bot_s_path_outside_its_scope_is_judged_as_its_read_would_be() {
    let user = user();
    project(&user, "site");
    let kit = project(&user, "kit");
    let (bot, mcp) = bot(&user, "ask");

    let answer = mcp.call(
        "web",
        json!({"action": "show_link", "path": kit.join("design/mock-up.html")}),
    );

    assert!(
        answer.text.starts_with("Waiting for the user's approval"),
        "{}",
        answer.text
    );
    assert!(shown(&user, &bot).is_empty());
}

/// The request `answer` says the call is held by: its number.
fn held(answer: &Answer) -> u64 {
    assert!(!answer.error, "{}", answer.text);
    answer
        .text
        .strip_prefix("Waiting for the user's approval, request #")
        .and_then(|rest| rest.split_once('.'))
        .map(|(number, _)| number.parse().unwrap())
        .unwrap_or_else(|| panic!("not held: {}", answer.text))
}

/// A login of the user's home: an SSH key.
fn a_key(user: &User) -> std::path::PathBuf {
    let ssh = user.path("home/.ssh");
    std::fs::create_dir_all(&ssh).unwrap();
    std::fs::write(ssh.join("id_ed25519"), "PRIVATE KEY\n").unwrap();
    ssh.join("id_ed25519")
}

#[test]
fn a_project_s_npmrc_is_refused_as_its_read_is_even_in_full() {
    let user = user();
    let (agent, mcp) = session(&user);
    set_mode(&user, &agent, "full");
    std::fs::write(user.path("work/app/.npmrc"), "//registry/:_authToken=abc\n").unwrap();

    let why = refused(mcp.call("web", json!({"action": "show_link", "path": ".npmrc"})));

    assert!(why.contains("login"), "{why}");
    assert!(shown(&user, &agent).is_empty());
}

#[test]
fn a_project_s_env_is_held_as_its_read_is() {
    let user = user();
    let (agent, mcp) = session(&user);
    set_mode(&user, &agent, "auto");
    std::fs::write(user.path("work/app/.env"), "TOKEN=abc\n").unwrap();

    held(&mcp.call("web", json!({"action": "show_link", "path": ".env"})));

    assert!(shown(&user, &agent).is_empty());
}

#[test]
fn a_key_through_a_symlink_is_refused() {
    let user = user();
    let (agent, mcp) = session(&user);
    set_mode(&user, &agent, "full");
    let key = a_key(&user);
    std::os::unix::fs::symlink(&key, user.path("work/app/notes.txt")).unwrap();

    let why = refused(mcp.call("web", json!({"action": "show_link", "path": "notes.txt"})));

    assert!(why.contains("login"), "{why}");
    assert!(shown(&user, &agent).is_empty());
}

#[test]
fn a_symlink_moved_after_the_approval_is_refused_where_it_leads_now() {
    let user = user();
    let (agent, mcp) = session(&user);
    set_mode(&user, &agent, "ask");
    let shared = user.path("work/shared.md");
    std::fs::write(&shared, "shared\n").unwrap();
    let link = user.path("work/app/shared.md");
    std::os::unix::fs::symlink(&shared, &link).unwrap();
    let asked = held(&mcp.call("web", json!({"action": "show_link", "path": "shared.md"})));

    // While the card waits, the link is made to lead to a key.
    std::fs::remove_file(&link).unwrap();
    std::os::unix::fs::symlink(a_key(&user), &link).unwrap();
    user.call("approval.approve", json!({"number": asked}))
        .unwrap();

    // The answer the agent is given once the user allowed it.
    let store = || {
        flottille_core::store::Store::open_read_only(&user.path("state/flottille/flottille.db"))
            .unwrap()
    };
    let id = format!("approval-{asked}");
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    let said = loop {
        if let Some(delivery) = store().delivery(&id).unwrap() {
            break delivery.body;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "no answer was delivered"
        );
        std::thread::sleep(std::time::Duration::from_millis(50));
    };
    assert!(said.contains("login"), "{said}");
    assert!(!said.contains("PRIVATE KEY"), "{said}");
    assert!(shown(&user, &agent).is_empty());
}

#[test]
fn a_bot_whose_scope_is_the_home_folder_shows_no_login() {
    let user = user();
    let home = user.path("home");
    user.git_init(&home);
    std::fs::write(home.join("README.md"), "home\n").unwrap();
    user.git(&home, &["add", "README.md"]);
    user.git(&home, &["commit", "--quiet", "-m", "start"]);
    user.call("project.add", json!({"folder": home, "name": "site"}))
        .unwrap();
    std::fs::write(home.join(".npmrc"), "//registry/:_authToken=abc\n").unwrap();
    a_key(&user);
    let (bot, mcp) = bot(&user, "full");

    for path in [home.join(".npmrc"), home.join(".ssh/id_ed25519")] {
        let why = refused(mcp.call("web", json!({"action": "show_link", "path": path})));
        assert!(why.contains("login"), "{}: {why}", path.display());
    }
    assert!(shown(&user, &bot).is_empty());
}

#[test]
fn a_path_outside_the_place_is_held_in_auto() {
    let user = user();
    let (agent, mcp) = session(&user);
    set_mode(&user, &agent, "auto");
    std::fs::write(user.path("work/brief.md"), "brief\n").unwrap();

    let answer = mcp.call("web", json!({"action": "show_link", "path": "../brief.md"}));

    // Judged as its read: never refused for where it lies, never shown before a word.
    assert!(!answer.error, "{}", answer.text);
    assert!(answer.text.starts_with("Waiting for"), "{}", answer.text);
    assert!(shown(&user, &agent).is_empty());
}

#[test]
fn a_missing_path_outside_the_place_says_nothing_of_it_before_the_gate() {
    let user = user();
    let (agent, mcp) = session(&user);
    set_mode(&user, &agent, "ask");

    // Whether it exists is not said before the user lets its read through.
    let answer = mcp.call(
        "web",
        json!({"action": "show_link", "path": "../nothing-here.md"}),
    );

    held(&answer);
    assert!(!answer.text.contains("not a file"), "{}", answer.text);
    assert!(shown(&user, &agent).is_empty());
}
