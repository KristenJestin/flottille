//! Another machine of the user's for which a newer version is ready (#2790, `docs/remote.md`, "The
//! version"): a dot on the icon of the machines, how many by Machines in the settings, and on its
//! row "Update" in place of its number, which has it updated there through the very methods of its
//! own window. Nothing over its pages. On GPUI's test platform in front of real daemons, each with
//! its own temporary HOME and XDG folders and fake agents, and a hub served in the test on
//! 127.0.0.1. The releases are a local server standing for GitHub, the server's binary a link to
//! the real one in a folder of its own, its next version a script that says another version on its
//! links, then is the real binary. No window opens on a screen.

use crate::common::User;
use crate::remote::{Machine, TestHub, pair, set_up};
use crate::window_any_machine::{click, present, project, runner, settle, step, until, window};

use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex};

use flottille_window::Shell;
use flottille_window::settings::Reveal;
use flottille_window::settings::frame::SettingsAsPage;
use flottille_window::shell::Selection;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{Entity, TestAppContext, VisualTestContext};
use serde_json::{Value, json};

/// What the server runs, what this computer does, and what is ready for the server.
const OLD: &str = "0.7.10";
const THIS: &str = "98.0.0";
const NEWER: &str = "99.0.0";

/// What a machine of the version `version` says of itself as it links.
fn hello(version: &str) -> String {
    json!({"flottille": version, "protocols": [flottille_protocol::PROTOCOL]}).to_string()
}

/// A local server standing for GitHub, whose files a test changes.
struct Releases {
    base: String,
    files: Arc<Mutex<HashMap<String, Vec<u8>>>>,
}

fn answer(mut stream: TcpStream, files: &Mutex<HashMap<String, Vec<u8>>>) -> std::io::Result<()> {
    let mut reader = BufReader::new(stream.try_clone()?);
    let mut line = String::new();
    reader.read_line(&mut line)?;
    let mut header = String::new();
    while reader.read_line(&mut header)? > 2 {
        header.clear();
    }
    let mut words = line.split_whitespace();
    let (method, path) = (words.next(), words.next().unwrap_or("/"));
    let body = files.lock().unwrap().get(path).cloned();
    let status = match body {
        Some(_) => "200 OK",
        None => "404 Not Found",
    };
    let body = body.unwrap_or_default();
    let length = body.len();
    write!(
        stream,
        "HTTP/1.1 {status}\r\nContent-Length: {length}\r\nConnection: close\r\n\r\n"
    )?;
    match method {
        Some("HEAD") => Ok(()),
        _ => stream.write_all(&body),
    }
}

impl Releases {
    fn serve() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let files: Arc<Mutex<HashMap<String, Vec<u8>>>> = Arc::default();
        let served = files.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let served = served.clone();
                std::thread::spawn(move || answer(stream, &served));
            }
        });
        Self { base, files }
    }

    fn put(&self, path: &str, body: impl Into<Vec<u8>>) {
        self.files
            .lock()
            .unwrap()
            .insert(path.to_owned(), body.into());
    }

    fn archive() -> String {
        format!("/download/v{NEWER}/flottille-{NEWER}-x86_64-linux.tar.gz")
    }

    /// The latest stable is `program`, at `NEWER`.
    fn newer(&self, program: &Path) {
        let out = tempfile::tempdir().unwrap();
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let packed = Command::new(root.join("tools/package.sh"))
            .arg(NEWER)
            .args([program, out.path()])
            .output()
            .unwrap();
        assert!(packed.status.success(), "{packed:?}");
        let (path, sum) = (Self::archive(), format!("{}.sha256", Self::archive()));
        let name = path.rsplit('/').next().unwrap().to_owned();
        self.put(&path, std::fs::read(out.path().join(&name)).unwrap());
        let summed = out.path().join(format!("{name}.sha256"));
        self.put(&sum, std::fs::read(summed).unwrap());
        let release = json!({
            "tag_name": format!("v{NEWER}"),
            "prerelease": false,
            "draft": false,
            "published_at": "2026-11-04T09:00:00Z",
            "assets": [
                {"name": name, "browser_download_url": format!("{}{path}", self.base)},
                {"name": format!("{name}.sha256"),
                    "browser_download_url": format!("{}{sum}", self.base)},
            ],
        });
        for at in ["latest".to_owned(), format!("tags/v{NEWER}")] {
            self.put(&format!("/repos/o/r/releases/{at}"), release.to_string());
        }
        let all = json!([release]).to_string();
        self.put("/repos/o/r/releases?per_page=100", all);
    }

    /// The sum published is not that of the archive.
    fn spoil(&self) -> Vec<u8> {
        let sum = format!("{}.sha256", Self::archive());
        let right = self.files.lock().unwrap()[&sum].clone();
        self.put(&sum, format!("{}  flottille.tar.gz\n", "0".repeat(64)));
        right
    }
}

/// The server's binary, in a folder of its own beside which it stages, and its next version.
struct Programs {
    folder: tempfile::TempDir,
}

impl Programs {
    fn new() -> Self {
        let folder = tempfile::Builder::new()
            .tempdir_in(env!("CARGO_TARGET_TMPDIR"))
            .unwrap();
        let programs = Self { folder };
        let (real, binary) = (env!("CARGO_BIN_EXE_flottille"), programs.binary());
        if std::fs::hard_link(real, &binary).is_err() {
            // By `cp`: a file this process held open for writing could not be run.
            let copied = Command::new("cp").arg(real).arg(&binary).status().unwrap();
            assert!(copied.success());
        }
        programs
    }

    fn binary(&self) -> PathBuf {
        self.folder.path().join("flottille")
    }

    fn newer(&self) -> PathBuf {
        let path = self.folder.path().join("newer");
        let script = format!(
            "#!/bin/sh\nexport FLOTTILLE_TEST_LINK_HELLO='{}'\nexec '{}' \"$@\"\n",
            hello(NEWER),
            env!("CARGO_BIN_EXE_flottille")
        );
        std::fs::write(&path, script).unwrap();
        std::fs::set_permissions(&path, PermissionsExt::from_mode(0o755)).unwrap();
        path
    }
}

/// The computer of the window, of a later version than the others.
fn pc() -> Machine {
    Machine::of(runner().with_env("FLOTTILLE_TEST_LINK_HELLO", &hello(THIS)))
}

/// `user`'s machine at `OLD`, its daemon run from `programs`, paired as `name` and linked.
fn old(hub: &TestHub, pc: &Machine, name: &str, user: User, programs: &Programs) -> Machine {
    std::fs::write(
        user.path("config/flottille/daemon.toml"),
        "[remote]\non = true\n",
    )
    .unwrap();
    let started = user
        .command_through(&programs.binary(), &["status", "--json"])
        .output()
        .unwrap();
    assert!(started.status.success(), "{started:?}");
    let machine = Machine { user };
    pair(hub, &machine, name, "runner");
    pc.wait_for(name, "online");
    machine
}

fn reading(releases: &Releases) -> User {
    runner()
        .with_env(
            "FLOTTILLE_RELEASES",
            &format!("{}/repos/o/r", releases.base),
        )
        .with_env("FLOTTILLE_TEST_LINK_HELLO", &hello(OLD))
}

/// A hub, this computer and the server, for which nothing is ready until it looks.
fn linked(releases: &Releases, programs: &Programs) -> (TestHub, Machine, Machine) {
    let (hub, pc) = (TestHub::new(), pc());
    set_up(&hub, &pc);
    let server = old(&hub, &pc, "server", reading(releases), programs);
    (hub, pc, server)
}

fn label(cx: &mut VisualTestContext, id: &str) -> Option<String> {
    let id = id.to_owned();
    cx.update(|window, _| {
        window
            .try_find(id)
            .and_then(|found| found.label().map(str::to_owned))
    })
}

/// The window of `machine` on its machines: the page of the settings, or today's dialog.
fn machines<'a>(
    machine: &Machine,
    page: bool,
    cx: &'a mut TestAppContext,
) -> (Entity<Shell>, &'a mut VisualTestContext) {
    cx.update(|cx| cx.set_global(SettingsAsPage(page)));
    let (shell, cx) = window(machine, cx);
    shell.update_in(cx, |shell, window, cx| {
        shell.open_settings_at(Reveal::Machines, window, cx)
    });
    settle(&shell, cx);
    (shell, cx)
}

fn says(shell: &Entity<Shell>, cx: &mut VisualTestContext, id: &str, words: &str) {
    until(shell, cx, &format!("{id} says {words}"), |cx| {
        label(cx, id).as_deref() == Some(words)
    });
}

fn gone(shell: &Entity<Shell>, cx: &mut VisualTestContext, id: &str) {
    until(shell, cx, &format!("{id} is gone"), |cx| !present(cx, id));
}

/// The titles of the toasts shown, with their second line.
fn toasts(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> Vec<(String, String)> {
    shell.read_with(cx, |shell, cx| {
        let toasts = shell.toasts().read(cx).toasts();
        let said = |line: Option<&str>| line.unwrap_or_default().to_owned();
        toasts
            .map(|toast| (toast.title().to_owned(), said(toast.second_line())))
            .collect()
    })
}

#[gpui_kit::test]
fn one_machine_to_update_two_none_and_one_that_goes_off(cx: &mut TestAppContext) {
    let (releases, programs, others) = (Releases::serve(), Programs::new(), Programs::new());
    releases.newer(&programs.newer());
    let (hub, pc, server) = linked(&releases, &programs);
    let desk = old(&hub, &pc, "desk", reading(&releases), &others);
    let (shell, cx) = machines(&pc, true, cx);

    // None is ready: another version than this one is its number, and nothing more.
    says(&shell, cx, "member-version-server", OLD);
    assert_eq!(label(cx, "machines").as_deref(), Some("Machines"));
    assert!(!present(cx, "machines-dot") && !present(cx, "member-update-server"));
    assert!(!present(cx, "settings-subject-machines-waits"));

    server.user.call("update.check", json!({})).unwrap();
    says(&shell, cx, "member-update-server", "Update");
    gone(&shell, cx, "member-version-server");
    says(&shell, cx, "machines", "Machines, 1 to update");
    says(&shell, cx, "settings-subject-machines-waits", "1 to update");
    assert!(present(cx, "machines-dot"));
    assert!(!present(cx, "member-update-desk"));

    desk.user.call("update.check", json!({})).unwrap();
    says(&shell, cx, "machines", "Machines, 2 to update");
    says(&shell, cx, "settings-subject-machines-waits", "2 to update");

    // Off, its number stays: no button, no dot of it.
    assert!(desk.user.run(&["daemon", "stop"]).status.success());
    gone(&shell, cx, "member-update-desk");
    says(&shell, cx, "member-version-desk", OLD);
    says(&shell, cx, "machines", "Machines, 1 to update");
    assert!(server.user.run(&["daemon", "stop"]).status.success());
    says(&shell, cx, "machines", "Machines");
    gone(&shell, cx, "machines-dot");
}

#[gpui_kit::test]
fn a_machine_is_updated_from_its_row_and_a_toast_says_it(cx: &mut TestAppContext) {
    let (releases, programs) = (Releases::serve(), Programs::new());
    releases.newer(&programs.newer());
    let (_hub, pc, server) = linked(&releases, &programs);
    let (shell, cx) = machines(&pc, true, cx);
    server.user.call("update.check", json!({})).unwrap();
    says(&shell, cx, "member-update-server", "Update");
    settle(&shell, cx);

    // What it means first.
    click(&shell, "member-update-server", cx);
    says(&shell, cx, "member-update-title-server", "Update server?");
    assert_eq!(
        label(cx, "member-update-says-server-0"),
        Some(format!(
            "It has {OLD}, this computer has {THIS}. Until it is updated, some of what its bots \
             do may not show here."
        ))
    );
    click(&shell, "member-update-go-server", cx);
    says(&shell, cx, "member-update-server", "Updates…");
    assert!(!present(cx, "member-update-title-server"), "it is closed");

    until(&shell, cx, "the toast", |cx| {
        let said = (
            "server is up to date".to_owned(),
            format!("Version {NEWER}"),
        );
        toasts(&shell, cx).contains(&said)
    });
    gone(&shell, cx, "member-update-server");
    says(&shell, cx, "machines", "Machines");
    gone(&shell, cx, "machines-dot");
    let log = server.log();
    assert!(log.contains("update.download asked by pc"), "{log}");
    assert!(log.contains("update.restart asked by pc"), "{log}");
}

#[gpui_kit::test]
fn an_update_that_fails_says_why_and_is_tried_again(cx: &mut TestAppContext) {
    let (releases, programs) = (Releases::serve(), Programs::new());
    releases.newer(&programs.newer());
    let right = releases.spoil();
    let (_hub, pc, server) = linked(&releases, &programs);
    let (shell, cx) = machines(&pc, true, cx);
    server.user.call("update.check", json!({})).unwrap();
    says(&shell, cx, "member-update-server", "Update");
    settle(&shell, cx);
    click(&shell, "member-update-server", cx);
    click(&shell, "member-update-go-server", cx);

    says(&shell, cx, "member-update-server", "Not updated");
    settle(&shell, cx);
    assert_eq!(
        label(cx, "machines").as_deref(),
        Some("Machines, 1 to update")
    );
    click(&shell, "member-update-server", cx);
    let said: Vec<String> = (0..2)
        .filter_map(|n| label(cx, &format!("member-update-says-server-{n}")))
        .collect();
    assert_eq!(
        said,
        [
            "The file it received is not the one published, so it was refused.".to_owned(),
            format!("It still works, with {OLD}."),
        ]
    );

    releases.put(&format!("{}.sha256", Releases::archive()), right);
    assert_eq!(
        label(cx, "member-update-go-server").as_deref(),
        Some("Try again")
    );
    click(&shell, "member-update-go-server", cx);
    until(&shell, cx, "the toast", |cx| {
        let mut said = toasts(&shell, cx).into_iter();
        said.any(|(title, _)| title == "server is up to date")
    });
}

#[gpui_kit::test]
fn a_machine_at_work_says_that_its_update_waits(cx: &mut TestAppContext) {
    let (releases, programs) = (Releases::serve(), Programs::new());
    releases.newer(&programs.newer());
    let (_hub, pc, server) = linked(&releases, &programs);
    server
        .user
        .fake_script(json!({"turns": [{"when": "", "do": [{"say": "On it."}, {"hang": true}]}]}));
    project(&server.user, "app");
    let asked = json!({"project": "app", "message": "Look at the tests"});
    let started = server.user.call("agent.start", asked).unwrap();
    let (shell, cx) = machines(&pc, true, cx);
    server.user.call("update.check", json!({})).unwrap();
    says(&shell, cx, "member-update-server", "Update");
    settle(&shell, cx);
    click(&shell, "member-update-server", cx);
    click(&shell, "member-update-go-server", cx);

    // Nothing is to be done: no dot.
    says(&shell, cx, "member-update-server", "Waits to update");
    says(&shell, cx, "machines", "Machines");
    gone(&shell, cx, "machines-dot");
    settle(&shell, cx);
    click(&shell, "member-update-server", cx);
    assert_eq!(
        label(cx, "member-update-title-server").as_deref(),
        Some("server updates when its work is done")
    );
    assert!(!present(cx, "member-update-go-server"));
    cx.simulate_keystrokes("escape");

    let stop = json!({"agent": started["agent"]["id"]});
    server.user.call("agent.stop", stop).unwrap();
    until(&shell, cx, "the toast", |cx| {
        let mut said = toasts(&shell, cx).into_iter();
        said.any(|(title, _)| title == "server is up to date")
    });
}

#[gpui_kit::test]
fn no_page_of_a_machine_of_another_build_has_a_line_over_it(cx: &mut TestAppContext) {
    let (releases, programs) = (Releases::serve(), Programs::new());
    let (_hub, pc, server) = linked(&releases, &programs);
    project(&server.user, "reports");
    let made = server.user.call(
        "bot.create",
        json!({"name": "Ada", "look": {"colour": "#4f8cf7"}}),
    );
    let bot = made.unwrap()["bot"]["id"].as_str().unwrap().to_owned();
    let (shell, cx) = window(&pc, cx);
    let silent = |cx: &mut VisualTestContext| {
        for _ in 0..40 {
            step(&shell, cx);
            assert!(!present(cx, "machine-build"));
        }
    };
    shell.update_in(cx, |shell, window, cx| {
        shell.open(Selection::Project("reports".into()), window, cx)
    });
    until(&shell, cx, "the server's project", |cx| {
        present(cx, "project-tabs")
            && shell.read_with(cx, |s, _| s.machine_shown().as_deref() == Some("server"))
    });
    silent(cx);
    until(&shell, cx, "the server's bot", |cx| {
        shell.read_with(cx, |s, _| s.snapshot().bots.iter().any(|b| b.id == bot))
    });
    shell.update_in(cx, |shell, window, cx| shell.open_bot(&bot, window, cx));
    until(&shell, cx, "the bot's page", |cx| present(cx, "bot-header"));
    silent(cx);
}

/// The steps and the command that what is open says for `name`.
fn by_hand(cx: &mut VisualTestContext, name: &str) -> Vec<String> {
    let steps = (0..4).map(|n| format!("member-update-step-{name}-{n}"));
    steps
        .chain([format!("member-update-command-{name}")])
        .filter_map(|id| label(cx, &id))
        .collect()
}

#[gpui_kit::test]
fn a_machine_too_old_to_be_asked_says_what_to_do_there(cx: &mut TestAppContext) {
    let (releases, programs) = (Releases::serve(), Programs::new());
    releases.newer(&programs.newer());
    let (hub, pc) = (TestHub::new(), pc());
    set_up(&hub, &pc);
    // One of before the call, one of another protocol.
    let methods = "update.download,update.cancel,update.restart";
    let before = reading(&releases).with_env("FLOTTILLE_TEST_LOCAL_METHODS", methods);
    let server = old(&hub, &pc, "server", before, &programs);
    let apart = json!({"flottille": "0.6.2", "protocols": [0]}).to_string();
    let attic = Machine::of(runner().with_env("FLOTTILLE_TEST_LINK_HELLO", &apart));
    pair(&hub, &attic, "attic", "runner");
    pc.wait_for("attic", "needs an update");
    let (shell, cx) = machines(&pc, true, cx);

    says(&shell, cx, "member-update-attic", "Update by hand");
    says(&shell, cx, "member-state-attic", "Not linked");
    assert!(!present(cx, "member-bots-attic") && !present(cx, "member-projects-attic"));
    says(&shell, cx, "machines", "Machines, 1 to update");
    server.user.call("update.check", json!({})).unwrap();
    says(&shell, cx, "member-update-server", "Update by hand");
    says(&shell, cx, "machines", "Machines, 2 to update");
    settle(&shell, cx);

    click(&shell, "member-update-server", cx);
    assert_eq!(
        label(cx, "member-update-says-server-0"),
        Some(format!(
            "It has {OLD}, too old to be updated from here. The next times, it can be."
        ))
    );
    assert_eq!(
        by_hand(cx, "server"),
        [
            "On server, open Flottille.",
            "Press the arrow at the top, left of Search.",
            "Press “Download”, then “Restart to update”.",
            "flottille update",
        ]
    );
    assert!(!present(cx, "member-update-go-server"));
    cx.simulate_keystrokes("escape");
    settle(&shell, cx);
    click(&shell, "member-update-attic", cx);
    let said = label(cx, "member-update-says-attic-0").unwrap_or_default();
    assert!(said.starts_with("It has 0.6.2, too old to talk with this computer."));
    assert_eq!(by_hand(cx, "attic").len(), 4);
    for (machine, asked) in [(&server, INSTALL), (&attic, INSTALL)] {
        assert!(!machine.log().contains(asked), "{}", machine.log());
    }
}

/// What the log of a machine says of an update another asked.
const INSTALL: &str = "update.download asked";

#[gpui_kit::test]
fn the_dialog_of_today_updates_a_machine_too(cx: &mut TestAppContext) {
    let (releases, programs) = (Releases::serve(), Programs::new());
    releases.newer(&programs.newer());
    let (_hub, pc, server) = linked(&releases, &programs);
    let (shell, cx) = machines(&pc, false, cx);
    server.user.call("update.check", json!({})).unwrap();
    says(&shell, cx, "member-update-server", "Update");
    settle(&shell, cx);
    click(&shell, "member-update-server", cx);
    assert_eq!(
        label(cx, "member-update-go-server").as_deref(),
        Some("Update")
    );
    click(&shell, "member-update-go-server", cx);
    until(&shell, cx, "the toast", |cx| {
        let mut said = toasts(&shell, cx).into_iter();
        said.any(|(title, _)| title == "server is up to date")
    });
    assert_ne!(
        server.user.call("update.show", json!({})).unwrap(),
        Value::Null
    );
}
