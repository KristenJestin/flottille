//! The scenarios of #2259 for the last requests that read the user's folders: the connections, the
//! vault, a launch from another machine, the sign-ins, and the steps of a setup. A folder that never
//! answers holds that one alone, which is told so at the limit. What never answers is a FIFO no one
//! writes, in the place of a file or `.hangs` in the folder the test names.

use crate::common;
use crate::remote_launch;

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use common::User;
use common::mcp::{Mcp, server_of};
use remote_launch::{allowing, launched, pc_and_server, refused, server_user, titled};
use serde_json::{Value, json};

/// How long the daemon waits for a folder here, in ms.
const LIMIT: &str = "3000";

/// `user`, whose folder `named` can be made to never answer (`goes_away`).
fn waiting(user: User, named: &str) -> User {
    let folder = user.path(named);
    user.with_env("FLOTTILLE_TEST_HUNG_FOLDER", folder.to_str().unwrap())
        .with_env("FLOTTILLE_TEST_PINS_MS", LIMIT)
}

/// The project `app` over a throwaway repository, its folder.
fn app(user: &User) -> PathBuf {
    let folder = user.path("work/app");
    user.git_init(&folder);
    std::fs::write(folder.join("README.md"), "app\n").unwrap();
    std::fs::write(folder.join(".gitignore"), ".env\n").unwrap();
    user.git(&folder, &["add", "."]);
    user.git(&folder, &["commit", "--quiet", "-m", "start"]);
    std::fs::write(folder.join(".env"), "TOKEN=hunter2-hunter2\n").unwrap();
    user.call("project.add", json!({"folder": folder, "name": "app"}))
        .unwrap();
    folder
}

fn eventually(what: &str, mut check: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(30);
    while !check() {
        assert!(Instant::now() < deadline, "{what} never happened");
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// `file` never answers: a FIFO no one writes.
fn never_answers(file: &Path) {
    let made = std::process::Command::new("mkfifo").arg(file).status();
    assert!(made.unwrap().success());
}

/// The folder `named` never answers, whatever is read there.
fn goes_away(user: &User, named: &str) -> PathBuf {
    let hangs = user.path(named).join(".hangs");
    never_answers(&hangs);
    hangs
}

/// It answers again: what waits for it goes on.
fn answers_again(file: &Path) {
    let mut open = std::fs::OpenOptions::new();
    drop(open.read(true).write(true).open(file).unwrap());
    std::fs::remove_file(file).unwrap();
}

fn others_are_answered(user: &User) {
    std::thread::sleep(Duration::from_millis(300));
    let asked = Instant::now();
    user.call("daemon.status", json!({})).unwrap();
    user.call("agent.list", json!({})).unwrap();
    let waited = asked.elapsed();
    assert!(
        waited < Duration::from_secs(1),
        "the others waited {waited:?}"
    );
}

/// `asked`, which waits for a folder, while the other requests are answered: what it came to.
fn held<T: Send>(user: &User, asked: impl FnOnce() -> T + Send) -> T {
    std::thread::scope(|scope| {
        let asking = scope.spawn(asked);
        others_are_answered(user);
        asking.join().unwrap()
    })
}

#[test]
fn a_vault_entry_made_from_a_file_that_never_answers_holds_no_other_request() {
    let user = waiting(User::with_fake_agent(), "work/app");
    app(&user);
    let hangs = goes_away(&user, "work/app");
    let asked = json!({"project": "app", "path": ".env"});

    let (_, why) = held(&user, || user.call("vault.from_file", asked.clone())).unwrap_err();

    assert!(why.contains("does not answer"), "{why}");
    answers_again(&hangs);
    eventually("the entry", || {
        user.call("vault.from_file", asked.clone()).is_ok()
    });
}

#[test]
fn a_connection_asked_from_a_place_that_never_answers_holds_no_other_request() {
    let user = waiting(User::with_fake_agent(), "work/app");
    let secrets = app(&user).join(".env");
    let on = json!({"name": "connections", "enabled": true});
    user.call("extension.set", on).unwrap();
    let opened = user.received_requests("session/new").len();
    let asked = json!({"project": "app", "message": "start"});
    user.call("agent.run", asked).unwrap();
    let (url, authorization) = server_of(&user, opened);
    let mcp = Mcp::initialize(&url, &authorization);
    let add = json!({"action": "add", "name": "almanac", "about": "The notes.",
        "url": "https://almanac.example.com/mcp"});
    let answer = mcp.call("connections", add);
    let requests = user.call("approval.list", json!({})).unwrap();
    let number = requests["requests"][0]["number"].clone();
    assert!(number.is_u64(), "{}: {requests}", answer.text);
    std::fs::remove_file(&secrets).unwrap();
    never_answers(&secrets);

    let shown = || user.call("connection.proposed", json!({"number": number}));
    let (_, why) = held(&user, shown).unwrap_err();

    assert!(why.contains(".env is a pipe"), "{why}");
    answers_again(&secrets);
    std::fs::write(&secrets, "TOKEN=hunter2-hunter2\n").unwrap();
    assert_eq!(shown().unwrap()["current"], true);
}

#[test]
fn a_launch_to_a_project_that_never_answers_holds_no_other_request_there() {
    let server = waiting(server_user(allowing()), "work/app");
    let (_hub, pc, server) = pc_and_server(server, Some(""));
    pc.wait_for_offer("server", 12);
    let (_, mcp) = pc.root("auto");
    // Its code never came there: the folder is empty.
    std::fs::create_dir_all(server.folder()).unwrap();
    let hangs = goes_away(&server.user, "work/app");
    let launch = json!({"kind": "led", "base": "as it is", "machine": "server", "title": "Finish the export",
        "brief": "Finish the export of the report."});

    let answer = held(&server.user, || launched(&mcp, launch.clone()));

    let why = refused(&answer);
    assert!(why.contains("does not answer"), "{why}");
    answers_again(&hangs);
    eventually("the launch", || !launched(&mcp, launch.clone()).error);
    titled(&server, "Finish the export");
}

#[test]
fn the_sign_ins_are_listed_though_the_folder_of_their_programs_never_answers() {
    let user = User::new();
    let programs = user.path("sign-ins");
    std::fs::create_dir_all(&programs).unwrap();
    let named = programs.to_str().unwrap().to_owned();
    let user = waiting(user, "sign-ins").with_env("FLOTTILLE_TEST_PROGRAMS", &named);
    let hangs = goes_away(&user, "sign-ins");

    let listed = held(&user, || user.call("signin.list", json!({}))).unwrap();

    let rows = listed["programs"].as_array().unwrap();
    assert!(!rows.is_empty());
    for row in rows {
        // Never said not installed: it could not be looked for.
        assert_eq!(row["found"], true, "{row}");
        assert_eq!(row["can_sign_in"], false, "{row}");
        let problem = row["problem"].as_str().unwrap();
        assert!(problem.starts_with("no answer in"), "{row}");
    }
    answers_again(&hangs);
}

fn workspace(user: &User) -> Value {
    let named = json!({"project": "app", "name": "logo"});
    user.call("workspace.show", named).unwrap()
}

#[test]
fn a_copy_step_from_a_folder_that_never_answers_fails_and_is_done_again() {
    let user = waiting(User::with_fake_agent(), "work/app");
    app(&user);
    for step in [json!({"run": "sleep 3"}), json!({"copy": [".env"]})] {
        user.call("setup.add", json!({"project": "app", "step": step}))
            .unwrap();
    }
    let made = json!({"project": "app", "name": "logo", "offline": true});
    let made = user.call("workspace.create", made).unwrap();
    let copy = PathBuf::from(made["folder"].as_str().unwrap()).join(".env");
    // Its worktree is made once its first line runs, which leaves the time to lose the disk.
    eventually("its first line", || {
        workspace(&user).to_string().contains("\"running\"")
    });
    let hangs = goes_away(&user, "work/app");

    eventually("the failure of its step", || {
        others_are_answered(&user);
        workspace(&user)["state"] == "failed"
    });

    let shown = workspace(&user).to_string();
    assert!(shown.contains("does not answer"), "{shown}");
    assert!(!copy.exists());
    answers_again(&hangs);
    let again = json!({"project": "app", "name": "logo"});
    eventually("the workspace prepared again", || {
        let _ = user.call("workspace.prepare", again.clone());
        workspace(&user)["state"] == "ready"
    });
    assert!(copy.exists());
}
