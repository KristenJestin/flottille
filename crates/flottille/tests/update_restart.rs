//! The scenarios of #2062: the maintainer's sequence, on each channel. Check only, an update
//! available, Download: the state goes Downloading, then Ready, the daemon running on as the
//! build it is, until Restart now starts it again from the new one (`docs/releases.md`,
//! "Updating"). The releases are a local server standing for GitHub, the binary a link to the real
//! one in a folder of its own, the user's folders throwaway ones.
//!
//! This test build is a `local` one, which follows stable: the beta and next channels are followed
//! as the channel remembered, which goes through the same choice of a channel as a build of that
//! channel does (`update::followed`).

use crate::common;
use crate::release::{Releases, installed, sha256, this_version};
use crate::update_staged::{
    checking, runs_from, runs_the_daemon, shown_until, staging, start_through,
};

use std::path::Path;
use std::time::{Duration, Instant};

use common::User;
use serde_json::{Value, json};

/// The build of `channel` above this one: its next patch, on the channel's numbering.
fn newer_of(channel: &str) -> String {
    let this = semver::Version::parse(&this_version()).unwrap();
    let patch = format!("{}.{}.{}", this.major, this.minor, this.patch + 1);
    match channel {
        "stable" => patch,
        other => format!("{patch}-{other}.47"),
    }
}

/// `version` published on `channel` as the API gives it to that channel's check, its binary
/// `program`.
fn publish(releases: &Releases, channel: &str, version: &str, program: &Path) {
    let release = releases.release(&format!("v{version}"), version, program, None);
    match channel {
        "stable" => releases.put(
            "/repos/o/r/releases/latest",
            release.to_string().into_bytes(),
        ),
        // A next build reads the releases page by page.
        "next" => releases.put(
            "/repos/o/r/releases?per_page=100&page=1",
            format!("[{release}]").into_bytes(),
        ),
        _ => {}
    }
    releases.list_as_github(&[&release]);
}

/// The pid of the daemon of `user`.
fn pid(user: &User) -> Value {
    user.status()["pid"].clone()
}

/// The maintainer's sequence on `channel`, from Check only to Restart now.
fn download_then_restart_now(channel: &str) {
    let releases = Releases::serve();
    let programs = tempfile::tempdir().unwrap();
    let user = checking(&releases);
    if channel != "stable" {
        std::fs::create_dir_all(user.path("state/flottille")).unwrap();
        std::fs::set_permissions(
            user.path("state/flottille"),
            std::os::unix::fs::PermissionsExt::from_mode(0o700),
        )
        .unwrap();
        std::fs::write(
            user.path("state/flottille/update-channel.json"),
            json!({"channel": channel}).to_string(),
        )
        .unwrap();
    }
    let marker = user.path("started");
    let program = runs_the_daemon(programs.path(), &marker);
    let new = newer_of(channel);
    publish(&releases, channel, &new, &program);
    let binary = installed();
    let before = sha256(&binary);
    let this = this_version();
    let status = start_through(&user, &binary);
    runs_from(&status, &binary);
    let running = status["pid"].clone();

    // Check only: the daemon checks, and says the build available.
    let shown = shown_until(&user, "the check", |shown| shown["latest"] == new.as_str());
    assert_eq!(shown["check"], "automatically", "{shown}");
    assert_eq!(shown["channel"], channel, "{shown}");
    assert_eq!(shown["staged"], Value::Null, "{shown}");
    assert_eq!(shown["version"], this.as_str(), "{shown}");

    // Download: held halfway, so that the state is seen while it downloads.
    let archive = format!("/download/v{new}/flottille-{new}-x86_64-linux.tar.gz");
    let hold = releases.hold(&archive);
    user.call("update.download", json!({})).unwrap();
    let shown = shown_until(&user, "Downloading", |shown| {
        shown["downloading"].is_object()
    });
    assert_eq!(shown["version"], this.as_str(), "{shown}");
    assert_eq!(shown["staged"], Value::Null, "{shown}");
    hold.release();

    // Ready: staged, offered as a restart, and nothing restarted.
    let shown = shown_until(&user, "Ready", |shown| shown["staged"] == new.as_str());
    assert_eq!(shown["downloading"], Value::Null, "{shown}");
    assert_eq!(shown["restart"], Value::Null, "{shown}");
    assert_eq!(
        shown["version"],
        this.as_str(),
        "this build is what runs: {shown}"
    );
    // A moment later still: nothing applies the build but the user's restart.
    std::thread::sleep(Duration::from_secs(2));
    let shown = user.call("update.show", json!({})).unwrap();
    assert_eq!(shown["staged"], new.as_str(), "{shown}");
    assert_eq!(shown["version"], this.as_str(), "{shown}");
    assert_eq!(pid(&user), running, "the daemon did not restart by itself");
    assert!(!marker.exists(), "the new build was not started");
    assert_eq!(sha256(&binary), before, "the binary was not replaced");
    assert!(staging(&binary).is_dir());

    // Restart now: the daemon starts again from the new build.
    user.call("update.restart", json!({"when": "now"})).unwrap();
    let deadline = Instant::now() + Duration::from_secs(20);
    while !marker.exists() {
        assert!(Instant::now() < deadline, "the daemon never restarted");
        std::thread::sleep(Duration::from_millis(50));
    }
    assert_eq!(std::fs::read_to_string(&marker).unwrap().trim(), "daemon");
    assert_eq!(
        std::fs::read_to_string(&*binary).unwrap(),
        std::fs::read_to_string(&program).unwrap(),
        "the new build is the binary"
    );
    assert!(!staging(&binary).exists());
}

#[test]
fn next_download_waits_ready_until_restart_now() {
    download_then_restart_now("next");
}

#[test]
fn beta_download_waits_ready_until_restart_now() {
    download_then_restart_now("beta");
}

#[test]
fn stable_download_waits_ready_until_restart_now() {
    download_then_restart_now("stable");
}
