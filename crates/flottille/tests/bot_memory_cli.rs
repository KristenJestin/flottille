//! A bot's own memory from the command line (`docs/cli.md`, "The memory"; `docs/memory.md`, "A
//! bot's memory"): `memory list --bot`, `memory write --bot` and `memory move --to-bot` act on the
//! bot's own memory through the methods the window uses. Temporary XDG folders, a throwaway
//! repository and the fake ACP agent, never a real one.

use crate::common;

use std::process::Output;

use common::User;
use serde_json::{Value, json};

/// A user with a project `app` and a bot `Ada` of home `app`: the bot's id.
fn user() -> (User, String) {
    let user = User::with_fake_agent();
    let folder = user.path("work/app");
    user.git_init(&folder);
    std::fs::write(folder.join("README.md"), "app\n").unwrap();
    user.git(&folder, &["add", "."]);
    user.git(&folder, &["commit", "--quiet", "-m", "start"]);
    user.call("project.add", json!({"folder": folder, "name": "app"}))
        .unwrap();
    let id = user
        .call(
            "bot.create",
            json!({"name": "Ada", "look": {"colour": "#3b82f6"}, "role": "", "home": "app"}),
        )
        .unwrap()["bot"]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    (user, id)
}

fn json_of(output: Output) -> Value {
    assert!(
        output.status.success(),
        "failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).unwrap()
}

fn titles(listed: &Value) -> Vec<&str> {
    listed["entries"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|entry| entry["title"].as_str())
        .collect()
}

fn write(user: &User, params: Value) -> String {
    user.call("memory.write", params).unwrap()["entry"]["id"]
        .as_str()
        .unwrap()
        .to_owned()
}

#[test]
fn memory_list_bot_lists_the_bots_own_memory_alone() {
    let (user, ada) = user();
    write(
        &user,
        json!({"scope": "bot", "bot": ada, "type": "memo", "title": "Report in three lines"}),
    );
    write(
        &user,
        json!({"scope": "project", "project": "app", "type": "memo", "title": "Demo on Fridays"}),
    );
    write(
        &user,
        json!({"scope": "global", "type": "memo", "title": "Answer in English"}),
    );

    // By its name or its id.
    for named in ["Ada", ada.as_str()] {
        let listed = json_of(user.run(&["memory", "list", "--bot", named, "--json"]));
        assert_eq!(titles(&listed), ["Report in three lines"], "{listed}");
        assert_eq!(listed["entries"][0]["bot"], ada.as_str());
    }
    let text = user.run(&["memory", "list", "--bot", "Ada"]);
    assert!(text.status.success());
    let text = String::from_utf8_lossy(&text.stdout);
    assert!(text.contains("Report in three lines"), "{text}");
    assert!(!text.contains("Demo on Fridays"), "{text}");

    let unknown = user.run(&["memory", "list", "--bot", "Nobody"]);
    assert!(!unknown.status.success());
    let said = String::from_utf8_lossy(&unknown.stderr);
    assert!(said.contains("there is no bot Nobody"), "{said}");
}

#[test]
fn memory_write_bot_writes_an_entry_of_the_bots_own_memory() {
    let (user, ada) = user();

    let written = json_of(user.run(&[
        "memory",
        "write",
        "--bot",
        "Ada",
        "--type",
        "memo",
        "--title",
        "Ask before a push",
        "--json",
    ]));
    let entry = &written["entry"];
    assert_eq!(entry["scope"], "bot", "{written}");
    assert_eq!(entry["bot"], ada.as_str());
    assert!(entry["project"].is_null());
    assert!(entry["id"].as_str().unwrap().starts_with("M-"), "{entry}");
    let listed = user.call("memory.list", json!({"bot": ada})).unwrap();
    assert_eq!(titles(&listed), ["Ask before a push"]);

    // A bot's entry names no project, nor the global scope.
    let both = user.run(&[
        "memory", "write", "--bot", "Ada", "--global", "--type", "memo", "--title", "Two",
    ]);
    assert!(!both.status.success());
}

#[test]
fn memory_move_to_bot_moves_an_entry_into_the_bots_own_memory() {
    let (user, ada) = user();
    let project = write(
        &user,
        json!({"scope": "project", "project": "app", "type": "memo", "title": "Ada reports daily"}),
    );
    let global = write(
        &user,
        json!({"scope": "global", "type": "memo", "title": "Ada answers in English"}),
    );

    let moved = json_of(user.run(&["memory", "move", &project, "--to-bot", "Ada", "--json"]));
    assert_eq!(moved["entry"]["scope"], "bot", "{moved}");
    assert_eq!(moved["entry"]["bot"], ada.as_str());
    assert!(moved["entry"]["project"].is_null());
    assert_eq!(
        moved["entry"]["id"],
        project.as_str(),
        "an M- entry keeps its id"
    );
    let text = user.run(&["memory", "move", &global, "--to-bot", "Ada"]);
    assert!(
        text.status.success(),
        "{}",
        String::from_utf8_lossy(&text.stderr)
    );
    let text = String::from_utf8_lossy(&text.stdout);
    assert!(text.contains("in the memory of Ada"), "{text}");

    let listed = user.call("memory.list", json!({"bot": ada})).unwrap();
    let mut own = titles(&listed);
    own.sort();
    assert_eq!(own, ["Ada answers in English", "Ada reports daily"]);
    assert!(
        titles(
            &user
                .call("memory.list", json!({"scope": "global"}))
                .unwrap()
        )
        .is_empty(),
        "the global entry left the global memory"
    );

    // Already there: a move names another place.
    let again = user.run(&["memory", "move", &project, "--to-bot", "Ada"]);
    assert!(!again.status.success());
    let said = String::from_utf8_lossy(&again.stderr);
    assert!(said.contains("there already"), "{said}");

    // And back out, to its project.
    let back = json_of(user.run(&["memory", "move", &project, "--project", "app", "--json"]));
    assert_eq!(back["entry"]["scope"], "project", "{back}");
    assert!(back["entry"]["bot"].is_null());
}

#[test]
fn memory_move_to_a_bot_names_the_bot_and_no_project() {
    let (user, ada) = user();
    let project = write(
        &user,
        json!({"scope": "project", "project": "app", "type": "memo", "title": "Demo on Fridays"}),
    );
    for params in [
        json!({"id": project, "scope": "bot"}),
        json!({"id": project, "scope": "bot", "bot": ada, "project": "app"}),
        json!({"id": project, "scope": "project", "project": "app", "bot": ada}),
    ] {
        let refused = user.call("memory.move", params.clone());
        assert!(refused.is_err(), "{params}");
    }
    let (code, _) = user
        .call(
            "memory.move",
            json!({"id": project, "scope": "bot", "bot": "nobody"}),
        )
        .unwrap_err();
    assert_eq!(code, "not-found");
}
