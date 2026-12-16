//! The paths of files an agent writes in its message (`docs/tools.md`, "A path in the message"):
//! once the message ends, the daemon checks each `file://` address or absolute path against the
//! session's place (its folder, the project's, any workspace of the project) and says those that
//! lead to a file or a folder there in an `agent.path_shown` event; every window then makes them
//! links, and reads a file of another machine with `agent.file`. A path that leads nowhere, or out
//! of the place, is not said. The agent is a fake ACP agent, in a throwaway repository and
//! temporary XDG folders.

use crate::common;

use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use common::User;
use serde_json::{Value, json};

fn eventually(what: &str, check: impl Fn() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(20);
    while !check() {
        assert!(Instant::now() < deadline, "{what} never happened");
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn state(user: &User, agent: &str) -> String {
    user.call("agent.show", json!({"agent": agent})).unwrap()["agent"]["state"]
        .as_str()
        .unwrap_or_default()
        .to_owned()
}

fn events(user: &User, agent: &str) -> Vec<Value> {
    user.call("agent.show", json!({"agent": agent})).unwrap()["events"]
        .as_array()
        .unwrap()
        .clone()
}

/// The paths the daemon said for the agent's messages, in order.
fn paths(user: &User, agent: &str) -> Vec<Value> {
    events(user, agent)
        .into_iter()
        .filter(|event| event["name"] == "agent.path_shown")
        .collect()
}

/// The project `app` in a throwaway repository at `home/work/app` (in the user's home), with a
/// workspace `w`; `prepare` is given both folders. Its session says what `say` writes of them when
/// told `SAY`: the user, the agent's id, the project's folder and the workspace's, once that turn
/// ended.
fn saying(
    say: impl FnOnce(&Path, &Path) -> String,
    prepare: impl FnOnce(&Path, &Path),
) -> (User, String, PathBuf, PathBuf) {
    let user = User::with_fake_agent();
    let folder = user.path("home/work/app");
    user.git_init(&folder);
    std::fs::write(folder.join("README.md"), "app\n").unwrap();
    user.git(&folder, &["add", "README.md"]);
    user.git(&folder, &["commit", "--quiet", "-m", "start"]);
    user.call("project.add", json!({"folder": folder, "name": "app"}))
        .unwrap();
    let workspace = user
        .call("workspace.create", json!({"project": "app", "name": "w"}))
        .unwrap();
    let workspace = PathBuf::from(workspace["folder"].as_str().unwrap());
    eventually("the workspace", || {
        user.call("workspace.show", json!({"project": "app", "name": "w"}))
            .unwrap()["state"]
            == "ready"
    });
    prepare(&folder, &workspace);
    let said = say(&folder, &workspace);
    user.fake_script(json!({"turns": [
        {"when": "lead", "do": [{"say": "On it."}]},
        {"when": "SAY", "do": [{"say": said}]}
    ]}));
    let agent = user
        .call("agent.run", json!({"project": "app", "message": "lead"}))
        .unwrap()["agent"]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    eventually("the first turn's end", || state(&user, &agent) == "idle");
    user.call("agent.send", json!({"agent": agent, "message": "SAY"}))
        .unwrap();
    eventually("the message is said", || {
        events(&user, &agent)
            .iter()
            .filter(|event| event["name"] == "agent.turn_ended")
            .count()
            >= 2
            && state(&user, &agent) == "idle"
    });
    (user, agent, folder, workspace)
}

#[test]
fn a_file_address_of_a_workspace_written_in_the_message_is_said_and_served() {
    let (user, agent, _, workspace) = saying(
        |_, workspace| {
            format!(
                "The report is at file://{}/out/report.html, open it.",
                workspace.display()
            )
        },
        |_, workspace| {
            std::fs::create_dir_all(workspace.join("out")).unwrap();
            std::fs::write(workspace.join("out/report.html"), "<h1>report</h1>").unwrap();
        },
    );
    let real = std::fs::canonicalize(workspace.join("out/report.html")).unwrap();

    let shown = paths(&user, &agent);
    assert_eq!(shown.len(), 1, "{shown:?}");
    let data = &shown[0]["data"];
    assert_eq!(data["agent"], agent);
    let src = format!("file://{}/out/report.html", workspace.display());
    assert_eq!(data["src"], src);
    assert_eq!(data["sources"], json!([src]));
    assert_eq!(data["kind"], "file");
    assert_eq!(data["target"], real.to_str().unwrap());
    assert!(data["line"].is_null(), "{data}");
    // It is said before the turn's end, after the message it is in.
    let all = events(&user, &agent);
    let at = all
        .iter()
        .position(|e| e["name"] == "agent.path_shown")
        .unwrap();
    let message = all
        .iter()
        .rposition(|e| e["name"] == "agent.message")
        .unwrap();
    let ended = all
        .iter()
        .rposition(|e| e["name"] == "agent.turn_ended")
        .unwrap();
    assert!(message < at && at < ended, "{all:?}");

    // Every window of another machine reads it with `agent.file`, named by the event.
    let served = user
        .call(
            "agent.file",
            json!({"agent": agent, "shown": shown[0]["seq"]}),
        )
        .unwrap();
    use base64::Engine as _;
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(served["data"].as_str().unwrap())
        .unwrap();
    assert_eq!(bytes, b"<h1>report</h1>");
}

#[test]
fn a_path_outside_the_place_or_that_does_not_exist_stays_text() {
    let (user, agent, _, _) = saying(
        |folder, _| {
            let outside = folder.parent().unwrap().join("outside.html");
            format!(
                "See {outside}, {folder}/away.html, {folder}/run.html, {folder}/missing.html, \
                 /etc/hostname and `{folder}/notes.md`.",
                outside = outside.display(),
                folder = folder.display()
            )
        },
        |folder, _| {
            let outside = folder.parent().unwrap().join("outside.html");
            std::fs::write(&outside, "out").unwrap();
            std::os::unix::fs::symlink(&outside, folder.join("away.html")).unwrap();
            std::fs::write(folder.join("run.html"), "run").unwrap();
            std::fs::set_permissions(
                folder.join("run.html"),
                std::fs::Permissions::from_mode(0o755),
            )
            .unwrap();
            std::fs::write(folder.join("notes.md"), "# notes\n").unwrap();
        },
    );

    let shown = paths(&user, &agent);
    let said: Vec<&str> = shown
        .iter()
        .map(|event| event["data"]["src"].as_str().unwrap())
        .collect();
    assert_eq!(
        said.len(),
        1,
        "only the note of the place is said: {said:?}"
    );
    assert!(said[0].ends_with("/work/app/notes.md"), "{said:?}");
}

#[test]
fn a_path_from_the_home_and_a_line_suffix_are_read() {
    let (user, agent, folder, _) = saying(
        |_, _| "Look at ~/work/app/src/main.rs:12, then `~/work/app/src`.".to_owned(),
        |folder, _| {
            std::fs::create_dir_all(folder.join("src")).unwrap();
            std::fs::write(folder.join("src/main.rs"), "fn main() {}\n").unwrap();
        },
    );

    let shown = paths(&user, &agent);
    assert_eq!(shown.len(), 2, "{shown:?}");
    let file = &shown[0]["data"];
    assert_eq!(file["src"], "~/work/app/src/main.rs:12");
    assert_eq!(file["kind"], "file");
    assert_eq!(file["line"], 12);
    assert_eq!(
        file["target"],
        std::fs::canonicalize(folder.join("src/main.rs"))
            .unwrap()
            .to_str()
            .unwrap()
    );
    let folder_said = &shown[1]["data"];
    assert_eq!(folder_said["src"], "~/work/app/src");
    assert_eq!(folder_said["kind"], "folder");
    // A folder is opened where it is, never served.
    assert!(
        user.call(
            "agent.file",
            json!({"agent": agent, "shown": shown[1]["seq"]})
        )
        .is_err()
    );
}

#[test]
fn many_spellings_of_one_file_give_one_event() {
    let (user, agent, _, _) = saying(
        |folder, _| {
            format!(
                "{f}/a.html and file://{f}/a.html and `{f}/out/../a.html`.",
                f = folder.display()
            )
        },
        |folder, _| {
            std::fs::create_dir_all(folder.join("out")).unwrap();
            std::fs::write(folder.join("a.html"), "a").unwrap();
        },
    );

    let shown = paths(&user, &agent);
    assert_eq!(shown.len(), 1, "{shown:?}");
    assert_eq!(shown[0]["data"]["sources"].as_array().unwrap().len(), 3);
}

#[test]
fn a_file_of_secrets_or_of_a_repository_s_own_folder_is_never_said() {
    let (user, agent, _, _) = saying(
        |folder, _| {
            format!(
                "Set {f}/.env and {f}/.env.local, see {f}/.git/config, `{f}/.git` and \
                 {f}/conf/.env/keys.txt, then {f}/notes.md.",
                f = folder.display()
            )
        },
        |folder, _| {
            std::fs::write(folder.join(".env"), "TOKEN=abc\n").unwrap();
            std::fs::write(folder.join(".env.local"), "TOKEN=def\n").unwrap();
            std::fs::create_dir_all(folder.join("conf/.env")).unwrap();
            std::fs::write(folder.join("conf/.env/keys.txt"), "key\n").unwrap();
            std::fs::write(folder.join("notes.md"), "# notes\n").unwrap();
        },
    );

    let shown = paths(&user, &agent);
    let said: Vec<&str> = shown
        .iter()
        .map(|event| event["data"]["src"].as_str().unwrap())
        .collect();
    assert_eq!(said.len(), 1, "only the note is said: {said:?}");
    assert!(said[0].ends_with("/work/app/notes.md"), "{said:?}");
}

#[test]
fn a_path_going_up_out_of_the_place_or_a_file_address_outside_it_stays_text() {
    let (user, agent, _, _) = saying(
        |folder, _| {
            format!(
                "See {f}/../outside.html, file://{up}/outside.html and {f}/src/../notes.md.",
                f = folder.display(),
                up = folder.parent().unwrap().display()
            )
        },
        |folder, _| {
            std::fs::write(folder.parent().unwrap().join("outside.html"), "out").unwrap();
            std::fs::create_dir_all(folder.join("src")).unwrap();
            std::fs::write(folder.join("notes.md"), "# notes\n").unwrap();
        },
    );

    let shown = paths(&user, &agent);
    let said: Vec<&str> = shown
        .iter()
        .map(|event| event["data"]["src"].as_str().unwrap())
        .collect();
    // A `..` that stays inside the place is the place's: the one that leaves it is text.
    assert_eq!(said.len(), 1, "{said:?}");
    assert!(said[0].ends_with("/work/app/src/../notes.md"), "{said:?}");
}
