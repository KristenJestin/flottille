//! A machine updated from another one (#2789, `docs/remote.md`, "The version"): `flottille
//! --machine server update` asks the server for its own next version, which it downloads, checks
//! and applies as it does for itself. Two real daemons and a hub served in the test, each with its
//! own temporary HOME and XDG folders; the releases are a local server standing for GitHub, the
//! server's binary a link to the real one in a folder of its own, its next build a script that says
//! another version on its links, then is the real binary. No real release and no real home.

use crate::common::User;
use crate::release::{Releases, installed, stable_at, standing_for, this_version};
use crate::remote::{
    Machine, TestHub, error_of, eventually, json_of, pair, pc_and_server, set_up, signed,
};
use crate::update_staged::{
    NEWER, newer_stable, requests, runs_from, staging, start_through, with_a_long_turn,
};

use std::path::{Path, PathBuf};
use std::process::Output;
use std::time::Duration;

use serde_json::{Value, json};

/// The methods that install an update.
const INSTALLS: [&str; 3] = ["update.download", "update.cancel", "update.restart"];

/// What a machine of the version `version` says of itself as it links.
fn hello(version: &str) -> String {
    json!({"flottille": version, "protocols": [flottille_protocol::PROTOCOL]}).to_string()
}

/// A program standing for the build at `NEWER`: it notes its start in `marker`, says that version
/// on its links, then is the real binary.
fn links_as_newer(dir: &Path, marker: &Path) -> PathBuf {
    let path = dir.join("flottille-newer");
    std::fs::write(
        &path,
        format!(
            "#!/bin/sh\necho \"$*\" >> '{}'\nexport FLOTTILLE_TEST_LINK_HELLO='{}'\nexec '{}' \"$@\"\n",
            marker.display(),
            hello(NEWER),
            env!("CARGO_BIN_EXE_flottille")
        ),
    )
    .unwrap();
    std::fs::set_permissions(&path, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
    path
}

/// A hub, `pc`, and the server of `server_user`, its daemon run from `binary`, linked.
fn linked(pc: Machine, server_user: User, binary: &Path) -> (TestHub, Machine, Machine) {
    std::fs::write(
        server_user.path("config/flottille/daemon.toml"),
        "[remote]\non = true\n",
    )
    .unwrap();
    runs_from(&start_through(&server_user, binary), binary);
    let server = Machine { user: server_user };
    let hub = TestHub::new();
    set_up(&hub, &pc);
    pair(&hub, &server, "server", "runner");
    pc.wait_for("server", "online");
    server.wait_for("pc", "online");
    (hub, pc, server)
}

fn reading(releases: &Releases) -> User {
    User::new().with_env("FLOTTILLE_RELEASES", &releases.api())
}

fn downloads(releases: &Releases) -> Vec<String> {
    requests(releases)
        .into_iter()
        .filter(|path| path.contains("/download/"))
        .collect()
}

fn said(output: &Output) -> (String, String) {
    (
        String::from_utf8_lossy(&output.stdout).into_owned(),
        String::from_utf8_lossy(&output.stderr).into_owned(),
    )
}

/// Waits until `pc` sees the server linked at the version `version`.
fn seen_at(pc: &Machine, version: &str) {
    pc.wait_until(&format!("server at {version}"), |seen| {
        seen["machines"]
            .as_array()
            .unwrap()
            .iter()
            .any(|machine| machine["name"] == "server" && machine["version"] == version)
    });
}

#[test]
fn a_runner_updates_another_machine_and_sees_its_new_version() {
    let releases = Releases::serve();
    let programs = tempfile::tempdir().unwrap();
    let user = reading(&releases);
    let marker = user.path("started");
    let newer = links_as_newer(programs.path(), &marker);
    newer_stable(&releases, &newer);
    let binary = installed();
    let (_hub, pc, server) = linked(Machine::new(), user, &binary);
    seen_at(&pc, &this_version());

    let updated = json_of(pc.on("server", &["update", "--json"]));

    assert_eq!(
        updated,
        json!({
            "machine": "server",
            "from": this_version(),
            "version": NEWER,
            "state": "updated",
        })
    );
    // It was downloaded there and applied at its restart, and is what this machine sees.
    assert_eq!(std::fs::read_to_string(&marker).unwrap().trim(), "daemon");
    assert_eq!(
        std::fs::read_to_string(&*binary).unwrap(),
        std::fs::read_to_string(&newer).unwrap()
    );
    assert!(!staging(&binary).exists());
    seen_at(&pc, NEWER);
    let log = server.log();
    assert!(log.contains("update.download asked by pc from pc"), "{log}");
    assert!(log.contains("update.restart asked by pc from pc"), "{log}");
}

#[test]
fn a_turn_on_the_other_machine_holds_its_restart_which_says_it_waits() {
    let releases = Releases::serve();
    let programs = tempfile::tempdir().unwrap();
    let user = with_a_long_turn(&releases);
    // Long enough for the command to end first.
    user.fake_script(
        json!({"turns": [{"when": "work long", "do": [{"wait": 25000}, {"say": "done"}]}]}),
    );
    let marker = user.path("started");
    newer_stable(&releases, &links_as_newer(programs.path(), &marker));
    let binary = installed();
    let (_hub, pc, server) = linked(Machine::new(), user, &binary);
    server
        .user
        .call(
            "project.add",
            json!({"folder": server.user.path("work/app"), "name": "app"}),
        )
        .unwrap();
    server
        .user
        .call(
            "agent.start",
            json!({"project": "app", "message": "work long"}),
        )
        .unwrap();
    eventually("the agent's turn", || {
        server.user.status()["agents"]["running"] == 1
    });

    let output = pc.on("server", &["update"]);

    let (out, err) = said(&output);
    assert!(output.status.success(), "{err}");
    assert!(
        out.contains(&format!(
            "Flottille {NEWER} is ready on server, which restarts to apply it once no agent works there."
        )),
        "{out}"
    );
    assert!(!marker.exists(), "nothing restarts while the agent works");
    // What a client reads of it from here.
    let shown = pc.raw(&signed(
        &pc.device(),
        "1",
        "server",
        "update.show",
        json!({}),
    ));
    assert_eq!(shown["result"]["restart"], "idle", "{shown}");
    assert_eq!(shown["result"]["staged"], NEWER, "{shown}");
    assert_eq!(shown["result"]["cannot_install"], Value::Null, "{shown}");

    eventually("the restart", || marker.exists());
    seen_at(&pc, NEWER);
}

#[test]
fn a_viewer_and_a_phone_update_no_machine() {
    let releases = Releases::serve();
    let programs = tempfile::tempdir().unwrap();
    newer_stable(&releases, &standing_for(programs.path(), NEWER));
    let (hub, _pc, server) = pc_and_server(reading(&releases));
    for (name, role, refusal) in [
        (
            "tablet",
            "viewer",
            "refused: tablet may only view: a runner may update a machine",
        ),
        (
            "pixel",
            "controller",
            "refused: pixel is a controller: a runner may update a machine",
        ),
    ] {
        let device = Machine::new();
        pair(&hub, &device, name, role);
        device.wait_for("server", "online");
        server.wait_for_member(name, true);
        for (n, method) in INSTALLS.into_iter().enumerate() {
            let answer = device.raw(&signed(
                &device.device(),
                &n.to_string(),
                "server",
                method,
                json!({"when": "idle"}),
            ));
            assert_eq!(error_of(&answer), refusal, "{method}");
        }
    }
    assert!(downloads(&releases).is_empty(), "{:?}", requests(&releases));
}

#[test]
fn a_machine_of_a_build_of_before_says_to_update_it_there_and_nothing_changes() {
    let releases = Releases::serve();
    let programs = tempfile::tempdir().unwrap();
    newer_stable(&releases, &standing_for(programs.path(), NEWER));
    let user = reading(&releases)
        .with_env("FLOTTILLE_TEST_LINK_HELLO", &hello("0.7.5"))
        .with_env("FLOTTILLE_TEST_LOCAL_METHODS", &INSTALLS.join(","));
    let binary = installed();
    let (_hub, pc, _server) = linked(Machine::new(), user, &binary);

    let output = pc.on("server", &["update"]);

    let (out, err) = said(&output);
    assert!(!output.status.success(), "{out}");
    assert!(
        err.contains(
            "server runs Flottille 0.7.5, which is not updated from another machine: run \
             `flottille update` on server"
        ),
        "{err}"
    );
    assert!(!out.contains("downloads"), "{out}");
    assert!(downloads(&releases).is_empty(), "{:?}", requests(&releases));
    assert!(!staging(&binary).exists());
}

#[test]
fn a_machine_with_nothing_newer_in_its_channel_says_so_and_starts_nothing() {
    let releases = Releases::serve();
    let programs = tempfile::tempdir().unwrap();
    stable_at(&releases, programs.path(), &this_version());
    // This machine runs a later build, which the server's channel does not have.
    let pc = Machine::of(User::new().with_env("FLOTTILLE_TEST_LINK_HELLO", &hello("98.0.0")));
    let binary = installed();
    let (_hub, pc, server) = linked(pc, reading(&releases), &binary);
    let pid = server.user.status()["pid"].clone();

    let output = pc.on("server", &["update"]);

    let (out, err) = said(&output);
    assert!(output.status.success(), "{err}");
    assert_eq!(
        out.trim(),
        format!(
            "server runs Flottille {}, and its channel, stable, has nothing newer: nothing to \
             update. This machine runs 98.0.0.",
            this_version()
        )
    );
    let current = json_of(pc.on("server", &["update", "--json"]));
    assert_eq!(current["state"], "current", "{current}");
    assert_eq!(current["version"], this_version(), "{current}");
    assert!(downloads(&releases).is_empty(), "{:?}", requests(&releases));
    assert!(!staging(&binary).exists());
    assert_eq!(server.user.status()["pid"], pid);
}

#[test]
fn a_file_that_does_not_check_is_refused_on_the_other_machine() {
    let releases = Releases::serve();
    let programs = tempfile::tempdir().unwrap();
    let stable = releases.release(
        &format!("v{NEWER}"),
        NEWER,
        &standing_for(programs.path(), NEWER),
        Some(&"0".repeat(64)),
    );
    releases.put(
        "/repos/o/r/releases/latest",
        stable.to_string().into_bytes(),
    );
    let binary = installed();
    let (_hub, pc, server) = linked(Machine::new(), reading(&releases), &binary);
    let pid = server.user.status()["pid"].clone();

    let output = pc.on("server", &["update"]);

    let (out, err) = said(&output);
    assert!(!output.status.success(), "{out}");
    assert!(
        err.contains(&format!("server did not take Flottille {NEWER}: "))
            && err.contains("SHA-256"),
        "{err}"
    );
    assert!(!staging(&binary).exists());
    assert_eq!(server.user.status()["pid"], pid, "it did not restart");
}

#[test]
fn an_update_of_a_machine_that_is_off_is_refused_and_not_kept() {
    let releases = Releases::serve();
    let programs = tempfile::tempdir().unwrap();
    newer_stable(&releases, &standing_for(programs.path(), NEWER));
    let binary = installed();
    let (_hub, pc, server) = linked(Machine::new(), reading(&releases), &binary);
    assert!(server.user.run(&["daemon", "stop"]).status.success());
    pc.wait_for("server", "offline");

    let output = pc.on("server", &["update"]);

    let (_, err) = said(&output);
    assert!(!output.status.success());
    assert!(err.contains("server is offline since "), "{err}");
    // Back, it was asked nothing.
    start_through(&server.user, &binary);
    pc.wait_for("server", "online");
    std::thread::sleep(Duration::from_secs(2));
    assert!(
        !server.log().contains("update.check asked by"),
        "{}",
        server.log()
    );
    assert!(requests(&releases).is_empty(), "{:?}", requests(&releases));
    assert!(!staging(&binary).exists());
}

#[test]
fn a_machine_that_cannot_write_beside_its_binary_says_so_before_any_download() {
    use std::os::unix::fs::PermissionsExt;

    let releases = Releases::serve();
    let programs = tempfile::tempdir().unwrap();
    newer_stable(&releases, &standing_for(programs.path(), NEWER));
    let binary = installed();
    let folder = binary.parent().unwrap().to_owned();
    let (_hub, pc, _server) = linked(Machine::new(), reading(&releases), &binary);
    let mode = |mode| {
        std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(mode)).unwrap();
    };
    mode(0o555);

    let output = pc.on("server", &["update"]);

    mode(0o755);
    let (out, err) = said(&output);
    assert!(!output.status.success(), "{out}");
    assert!(
        err.contains(&format!(
            "server cannot install Flottille {NEWER} by itself: "
        )) && err.contains(&folder.display().to_string()),
        "{err}"
    );
    assert!(downloads(&releases).is_empty(), "{:?}", requests(&releases));
}

#[test]
fn nothing_is_chosen_for_the_other_machine() {
    let pc = Machine::new();
    for line in [
        &["update", "--channel", "beta"][..],
        &["update", "--version", "99.0.0"],
        &["update", "--force"],
        &["update", "--stage"],
    ] {
        let output = pc.on("server", line);
        let (_, err) = said(&output);
        assert!(
            !output.status.success()
                && err.contains("server takes the next build of its own channel"),
            "{line:?}: {err}"
        );
    }
}
