//! The scenarios of #2412: a secret the user replaced is one still, wherever an agent is shown two
//! versions of a file: the refusal of a write to a file that changed, a diff of git's.

use crate::common;

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use common::User;
use common::mcp::{Mcp, server_of};
use serde_json::json;

/// The value of a key whose name does not say it is a secret: only its file does.
const OLD: &str = "hunter2-hunter2";
const NEW: &str = "swordfish-swordfish";

/// The project `app`, its `.env` tracked by git, and a session in Full in its main checkout: its
/// folder and its tools.
fn session(user: &User) -> (PathBuf, Mcp) {
    let folder = user.path("work/app");
    user.git_init(&folder);
    std::fs::write(folder.join("notes.md"), format!("start\nit is {OLD}\n")).unwrap();
    std::fs::write(folder.join(".env"), format!("WHERE={OLD}\n")).unwrap();
    user.git(&folder, &["add", "."]);
    user.git(&folder, &["commit", "--quiet", "-m", "start"]);
    user.call("project.add", json!({"folder": folder, "name": "app"}))
        .unwrap();
    let asked = json!({"project": "app", "message": "hello", "gate_mode": "full"});
    let started = user.call("agent.start", asked).unwrap();
    let id = started["agent"]["id"].as_str().unwrap().to_owned();
    let (url, authorization) = server_of(user, 0);
    let deadline = Instant::now() + Duration::from_secs(20);
    while user.call("agent.show", json!({"agent": id})).unwrap()["agent"]["state"] != "idle" {
        assert!(Instant::now() < deadline, "its turn never ended");
        std::thread::sleep(Duration::from_millis(50));
    }
    (folder, Mcp::initialize(&url, &authorization))
}

fn replaces_the_secret(folder: &Path) {
    std::fs::write(folder.join(".env"), format!("WHERE={NEW}\n")).unwrap();
}

/// What `file` is refused to be written with, read before `meanwhile`.
fn refused(mcp: &Mcp, file: &str, meanwhile: impl FnOnce()) -> String {
    let read = mcp.call("fs_read", json!({"path": file}));
    assert!(!read.error, "{}", read.text);
    assert!(!read.text.contains(OLD), "{}", read.text);
    meanwhile();
    let write = mcp.call("fs_write", json!({"path": file, "content": "x\n"}));
    assert!(write.error, "{}", write.text);
    assert!(write.text.contains("What changed"), "{}", write.text);
    write.text
}

fn shows_neither(text: &str) {
    assert!(!text.contains(OLD), "the old one: {text}");
    assert!(!text.contains(NEW), "the new one: {text}");
}

#[test]
fn a_secret_the_user_replaced_is_masked_in_the_refusal_of_a_write() {
    let user = User::with_fake_agent();
    let (folder, mcp) = session(&user);

    let text = refused(&mcp, ".env", || replaces_the_secret(&folder));

    shows_neither(&text);
    // What changed is said all the same.
    assert!(
        text.contains("-WHERE=") && text.contains("+WHERE="),
        "{text}"
    );
}

#[test]
fn a_replaced_secret_another_file_quotes_is_masked_in_its_refusal() {
    let user = User::with_fake_agent();
    let (folder, mcp) = session(&user);

    let text = refused(&mcp, "notes.md", || {
        replaces_the_secret(&folder);
        std::fs::write(folder.join("notes.md"), format!("end\nwas {OLD}\n")).unwrap();
    });

    shows_neither(&text);
    assert!(text.contains("-it is") && text.contains("+was"), "{text}");
}

/// Every file below `folder` that holds `text`.
fn holding(folder: &Path, text: &str) -> Vec<PathBuf> {
    let mut found = Vec::new();
    for entry in std::fs::read_dir(folder).unwrap().flatten() {
        let path = entry.path();
        let kind = entry.file_type().unwrap();
        if kind.is_dir() {
            found.extend(holding(&path, text));
        } else if kind.is_file()
            && let Ok(bytes) = std::fs::read(&path)
            && bytes
                .windows(text.len())
                .any(|part| part == text.as_bytes())
        {
            found.push(path);
        }
    }
    found
}

#[test]
fn a_replaced_secret_is_in_no_record_of_the_call() {
    let user = User::with_fake_agent().with_cut_results();
    let (folder, mcp) = session(&user);
    assert!(user.run(&["developer", "on"]).status.success());

    refused(&mcp, ".env", || replaces_the_secret(&folder));
    let shown = mcp.call("run", json!({"line": "git diff"}));
    shows_neither(&shown.text);

    // The store, its journal, and what the developer mode writes of each call.
    let state = user.path("state/flottille");
    assert!(state.join("developer.log").exists());
    for secret in [OLD, NEW] {
        assert_eq!(holding(&state, secret), Vec::<PathBuf>::new(), "{secret}");
    }
}

#[test]
fn the_secrets_a_diff_of_git_s_shows_are_masked_those_of_before_too() {
    let user = User::with_fake_agent();
    let (folder, mcp) = session(&user);
    replaces_the_secret(&folder);
    let run = |line: &str| {
        let answer = mcp.call("run", json!({"line": line}));
        assert!(!answer.error, "{}", answer.text);
        answer.text
    };

    for line in ["git diff", "git log -p", "git show HEAD:.env"] {
        let text = run(line);
        assert!(text.contains("WHERE="), "{line}: {text}");
        shows_neither(&text);
    }
}
