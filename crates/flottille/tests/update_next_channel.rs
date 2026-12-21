//! The next channel (#2096): `flottille update --channel next` and `install.sh --channel next`
//! take the next version's latest build, the choice is remembered as any channel's, and leaving
//! next for an older stable is refused with why. Against the local server standing for the
//! releases, in a throwaway home.

use crate::common;
use crate::release::{Releases, betas, install, installed, installed_version, sha256, stable_at};

use std::path::Path;
use std::process::Command;

use common::User;

/// Two next lines and dev's betas: the highest line's builds were not published last, and its
/// highest number was published before its latest build (the latest published is taken, as for
/// the betas).
const NEXT_LINES: [(&str, &str); 5] = [
    ("0.4.0-beta.9", "2026-11-04T12:00:00Z"),
    ("0.5.0-next.4", "2026-11-04T11:00:00Z"),
    ("0.6.0-next.2", "2026-11-04T10:00:00Z"),
    ("0.6.0-next.7", "2026-11-04T09:00:00Z"),
    ("0.5.0-next.3", "2026-11-04T08:00:00Z"),
];

fn version_of(binary: &Path) -> String {
    let said = Command::new(binary).arg("--version").output().unwrap();
    String::from_utf8_lossy(&said.stdout).trim().to_owned()
}

#[test]
fn channel_next_installs_the_latest_next_and_is_remembered() {
    let releases = Releases::serve();
    let programs = tempfile::tempdir().unwrap();
    betas(&releases, programs.path(), &NEXT_LINES);
    let user = User::new().with_env("FLOTTILLE_RELEASES", &releases.api());
    let binary = installed();

    let output = user
        .command_through(&binary, &["update", "--channel", "next"])
        .output()
        .unwrap();

    assert!(output.status.success(), "{output:?}");
    assert_eq!(
        version_of(&binary),
        "flottille 0.6.0-next.2 (test, 000000000000)"
    );
    let kept = std::fs::read_to_string(user.path("state/flottille/update-channel.json")).unwrap();
    assert!(kept.contains(r#""channel":"next""#), "{kept}");
}

#[test]
fn a_plain_update_stays_on_next() {
    let releases = Releases::serve();
    let programs = tempfile::tempdir().unwrap();
    betas(&releases, programs.path(), &NEXT_LINES);
    let user = User::new().with_env("FLOTTILLE_RELEASES", &releases.api());
    let output = user
        .command_through(&installed(), &["update", "--channel", "next"])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");

    // A later next build, published last: a plain update of a fresh binary takes it.
    let mut published = NEXT_LINES.to_vec();
    published.insert(0, ("0.6.0-next.3", "2026-11-04T13:00:00Z"));
    betas(&releases, programs.path(), &published);
    let binary = installed();
    let output = user.command_through(&binary, &["update"]).output().unwrap();

    assert!(output.status.success(), "{output:?}");
    assert!(
        String::from_utf8_lossy(&output.stdout)
            .starts_with("Following the channel last chosen: next.\n"),
        "{output:?}"
    );
    assert_eq!(
        version_of(&binary),
        "flottille 0.6.0-next.3 (test, 000000000000)"
    );
}

#[test]
fn moving_from_next_to_stable_refuses_an_older_build_and_says_why() {
    let releases = Releases::serve();
    let programs = tempfile::tempdir().unwrap();
    // This test build is 0.1.0: the stable below it is what leaving next for stable finds.
    betas(
        &releases,
        programs.path(),
        &[("0.2.0-next.1", "2026-11-04T10:00:00Z")],
    );
    stable_at(&releases, programs.path(), "0.0.1");
    let user = User::new().with_env("FLOTTILLE_RELEASES", &releases.api());
    let output = user
        .command_through(&installed(), &["update", "--channel", "next"])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    let binary = installed();
    let before = sha256(&binary);

    let output = user
        .command_through(&binary, &["update", "--channel", "stable"])
        .output()
        .unwrap();

    assert!(!output.status.success(), "{output:?}");
    let said = String::from_utf8_lossy(&output.stderr);
    assert!(said.contains("0.0.1 is the latest of stable"), "{said}");
    assert!(said.contains("--force"), "{said}");
    assert!(said.contains("not migrated down"), "{said}");
    assert_eq!(sha256(&binary), before);
    // Refused, the channel stays the one last chosen.
    let kept = std::fs::read_to_string(user.path("state/flottille/update-channel.json")).unwrap();
    assert!(kept.contains(r#""channel":"next""#), "{kept}");
}

#[test]
fn install_sh_accepts_the_next_channel() {
    let releases = Releases::serve();
    let programs = tempfile::tempdir().unwrap();
    betas(&releases, programs.path(), &NEXT_LINES);
    let home = tempfile::tempdir().unwrap();

    let output = install(home.path(), &releases, &["--channel", "next"]);

    assert!(output.status.success(), "{output:?}");
    assert_eq!(
        installed_version(home.path()),
        "flottille 0.6.0-next.2 (test, 000000000000)"
    );
}

#[test]
fn channel_next_without_a_next_release_says_so() {
    let releases = Releases::serve();
    let programs = tempfile::tempdir().unwrap();
    betas(
        &releases,
        programs.path(),
        &[("0.4.0-beta.9", "2026-11-04T12:00:00Z")],
    );
    let user = User::new().with_env("FLOTTILLE_RELEASES", &releases.api());
    let binary = installed();
    let before = sha256(&binary);

    let output = user
        .command_through(&binary, &["update", "--channel", "next"])
        .output()
        .unwrap();

    assert!(!output.status.success(), "{output:?}");
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("there is no next release"),
        "{output:?}"
    );
    assert_eq!(sha256(&binary), before);
    let home = tempfile::tempdir().unwrap();
    let output = install(home.path(), &releases, &["--channel", "next"]);
    assert!(!output.status.success(), "{output:?}");
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("there is no next release"),
        "{output:?}"
    );
}
