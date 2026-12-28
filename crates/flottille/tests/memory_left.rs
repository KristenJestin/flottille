//! The global memory is gone (`docs/memory.md`, "What was global", #2629): a store that holds
//! entries of it opens and keeps them, no agent reads them any more, the user moves or removes
//! them, and whoever still writes one is told there is none. The fake ACP agent plays the sessions
//! and the memory writer; temporary folders, never a real agent.

use crate::common;

use std::time::{Duration, Instant};

use common::User;
use serde_json::{Value, json};

/// What the writer's prompt starts with: the turns of the fake that play the writer match it.
const BATCH: &str = "File the notes of this batch";
const GONE: &str = "Flottille has no global memory any more on this machine: an entry is of a \
                    project or of a bot. Those it held stay in its store: `flottille memory list` \
                    names them";
const LEFT: &str = "G-7Q2MXK4D";
const TITLE: &str = "Commits are squashed at the merge only";

/// A user with a project `app`, its agents and its memory writer the fake agent.
fn user(turns: Value) -> User {
    let user = User::with_fake_agent();
    user.fake_script(json!({"turns": turns}));
    let config = user.path("config/flottille");
    std::fs::create_dir_all(&config).unwrap();
    std::fs::write(
        config.join("memory.toml"),
        "[writer]\nprovider = \"claude\"\n",
    )
    .unwrap();
    let folder = user.path("work/app");
    user.git_init(&folder);
    std::fs::write(folder.join("README.md"), "app\n").unwrap();
    user.git(&folder, &["add", "."]);
    user.git(&folder, &["commit", "--quiet", "-m", "start"]);
    user.call("project.add", json!({"folder": folder, "name": "app"}))
        .unwrap();
    user
}

fn memory(arguments: Value) -> Value {
    json!({"mcp": {"tool": "memory", "arguments": arguments}})
}

fn eventually(what: &str, mut check: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(30);
    while !check() {
        assert!(Instant::now() < deadline, "{what} never happened");
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// What the tools answered the fake's calls, each as its text, oldest first.
fn answers(user: &User) -> Vec<String> {
    user.received()
        .into_iter()
        .filter_map(|entry| entry.get("mcp").map(|mcp| mcp["body"].to_string()))
        .collect()
}

fn titles(user: &User, params: Value) -> Vec<String> {
    user.call("memory.list", params).unwrap()["entries"]
        .as_array()
        .unwrap()
        .iter()
        .map(|entry| entry["title"].as_str().unwrap().to_owned())
        .collect()
}

fn said(user: &User, args: &[&str]) -> String {
    let output = user.run(args);
    assert!(output.status.success(), "{args:?}: {output:?}");
    String::from_utf8(output.stdout).unwrap()
}

#[test]
fn an_entry_of_the_global_memory_stays_and_no_agent_is_given_it() {
    let user = user(json!([
        {"when": "READ", "do": [
            memory(json!({"action": "recall", "words": "squashed"})),
            memory(json!({"action": "show", "id": LEFT})),
            {"say": "Read it."}]}
    ]));
    user.left_global(LEFT, TITLE);
    let bot = user
        .call(
            "bot.create",
            json!({"name": "Ada", "look": {"colour": "#3b82f6"}, "role": ""}),
        )
        .unwrap()["bot"]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    user.call("agent.run", json!({"project": "app", "message": "READ"}))
        .unwrap();
    user.call("bot.send", json!({"bot": bot, "message": "READ"}))
        .unwrap();
    eventually("both read", || answers(&user).len() >= 4);

    let everything = format!("{:?}", user.received());
    assert!(!everything.contains(TITLE), "{everything}");
    for unknown in ["in this project", "in your memory"] {
        let refused = format!("there is no entry {LEFT} {unknown}");
        assert!(everything.contains(&refused), "{refused}: {everything}");
    }
    // The user still reads it, and it is in no project's list.
    assert_eq!(titles(&user, json!({})), [TITLE]);
    assert!(!titles(&user, json!({"project": "app"})).contains(&TITLE.to_owned()));
    let settings = user.call("memory.settings", json!({})).unwrap();
    assert_eq!(settings["global_left"], 1);
}

#[test]
fn the_user_lists_what_is_left_then_moves_one_to_a_project_and_removes_another() {
    let user = user(json!([]));
    let none = said(&user, &["memory", "list"]);
    assert!(none.contains("--project"), "{none}");
    user.left_global(LEFT, TITLE);
    user.left_global("G-AAAAAAAA", "Answers are short");

    let listed = said(&user, &["memory", "list"]);
    for said in [
        LEFT,
        TITLE,
        "Answers are short",
        "flottille memory move <id> --project <project>",
        "flottille memory rm <id>",
    ] {
        assert!(listed.contains(said), "{said}: {listed}");
    }
    let moved = said(&user, &["memory", "move", LEFT, "--project", "app"]);
    assert!(moved.contains("project app"), "{moved}");
    said(&user, &["memory", "rm", "G-AAAAAAAA"]);

    assert!(titles(&user, json!({})).is_empty());
    assert_eq!(titles(&user, json!({"project": "app"})), [TITLE]);
    let settings = user.call("memory.settings", json!({})).unwrap();
    assert_eq!(settings["global_left"], 0);
    // No choice of it is left on the command line.
    for args in [
        &["memory", "list", "--global"][..],
        &["memory", "move", LEFT, "--global"],
        &[
            "memory", "write", "--global", "--type", "memo", "--title", "x",
        ],
    ] {
        assert!(!user.run(args).status.success(), "{args:?}");
    }
}

#[test]
fn a_client_that_still_writes_a_global_entry_is_told_there_are_none_any_more() {
    let user = user(json!([]));
    let id = user
        .call(
            "memory.write",
            json!({"scope": "project", "project": "app", "type": "memo", "title": TITLE}),
        )
        .unwrap()["entry"]["id"]
        .clone();
    for (method, params) in [
        (
            "memory.write",
            json!({"scope": "global", "type": "memo", "title": TITLE}),
        ),
        ("memory.move", json!({"id": id, "scope": "global"})),
        (
            "memory.type_set",
            json!({"name": "habit", "when": "How the user works.", "scopes": "global"}),
        ),
        ("memory.set", json!({"project": "app", "private": ["Acme"]})),
    ] {
        let (code, why) = user.call(method, params).unwrap_err();
        assert_eq!((code.as_str(), why.as_str()), ("refused", GONE), "{method}");
    }
    assert_eq!(titles(&user, json!({"project": "app"})), [TITLE]);
    // A type set as a release that had the scopes sets it, for a project or both, is taken.
    user.call(
        "memory.type_set",
        json!({"name": "habit", "when": "How the user works.", "scopes": "both"}),
    )
    .unwrap();
}

#[test]
fn a_sessions_note_about_the_user_is_kept_in_its_project() {
    let user = user(json!([
        {"when": BATCH, "do": [
            memory(json!({"action": "write", "type": "preference", "scope": "global",
                "title": "Squash at the merge",
                "fields": {"user_said": "never squash my commits by hand"}, "notes": ["N-1"]})),
            memory(json!({"action": "write", "type": "preference",
                "title": "Squash at the merge",
                "fields": {"user_said": "never squash my commits by hand"}, "notes": ["N-1"]}))]},
        {"when": "NOTE", "do": [
            memory(json!({"action": "note", "text": "The user squashes at the merge"})),
            {"say": "noted"}]}
    ]));
    user.call(
        "agent.run",
        json!({"project": "app", "message": "NOTE: never squash my commits by hand"}),
    )
    .unwrap();
    eventually("the note is filed", || {
        titles(&user, json!({"project": "app", "type": "preference"})) == ["Squash at the merge"]
    });
    assert!(titles(&user, json!({})).is_empty());
    let answers = answers(&user);
    assert!(
        answers
            .iter()
            .any(|answer| answer.contains("scope is project, not global")),
        "{answers:?}"
    );
}

#[test]
fn a_projects_private_words_of_before_stay_in_its_file() {
    let user = user(json!([]));
    let file = user.project_file("app");
    let text = std::fs::read_to_string(&file).unwrap();
    std::fs::write(&file, format!("{text}\n[memory]\nprivate = [\"Acme\"]\n")).unwrap();

    user.call("memory.set", json!({"project": "app", "on": false}))
        .unwrap();

    let kept = std::fs::read_to_string(&file).unwrap();
    assert!(kept.contains("private = [\"Acme\"]"), "{kept}");
    let settings = user
        .call("memory.settings", json!({"project": "app"}))
        .unwrap();
    assert_eq!(settings["project"]["on"], false);
}
