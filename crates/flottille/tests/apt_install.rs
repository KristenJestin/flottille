//! The scenarios of `tools/apt-install.sh` (#1812): the install of the system packages the
//! workflows share, which retries an apt index that came back incomplete, and the workflow files
//! that all go through it. A fake `apt-get` and `sudo` stand for apt, in a throwaway folder.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn repo(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join(name)
}

/// A folder holding a fake `sudo` (runs what it is given) and a fake `apt-get` that logs each call
/// to `calls` and fails the first `FAKE_APT_FAILS` installs with the error apt gives on a broken
/// index (or every `update` for `FAKE_APT_UPDATE_FAILS`, when set).
struct FakeApt {
    dir: tempfile::TempDir,
}

impl FakeApt {
    fn new() -> FakeApt {
        let dir = tempfile::tempdir().unwrap();
        let write = |name: &str, body: &str| {
            let path = dir.path().join(name);
            std::fs::write(&path, body).unwrap();
            std::fs::set_permissions(&path, std::os::unix::fs::PermissionsExt::from_mode(0o755))
                .unwrap();
        };
        write("sudo", "#!/bin/sh\nexec \"$@\"\n");
        write(
            "apt-get",
            r#"#!/bin/sh
echo "$*" >> "$(dirname "$0")/calls"
case " $* " in
  *" update "*)
    if [ -n "$FAKE_APT_UPDATE_FAILS" ]; then echo "E: Failed to fetch the index" >&2; exit 100; fi
    ;;
  *" install "*)
    done=$(grep -c ' install ' "$(dirname "$0")/calls")
    if [ "$done" -le "${FAKE_APT_FAILS:-0}" ]; then
      echo "E: Unable to locate package libfontconfig-dev" >&2
      exit 100
    fi
    ;;
esac
"#,
        );
        FakeApt { dir }
    }

    fn run(&self, fails: u32, update_fails: bool) -> Output {
        let path = format!(
            "{}:{}",
            self.dir.path().display(),
            std::env::var("PATH").unwrap()
        );
        let mut command = Command::new(repo("tools/apt-install.sh"));
        command
            .args(["pkg-config", "libfontconfig-dev"])
            .env("PATH", path)
            .env("APT_INSTALL_WAIT", "0")
            .env("FAKE_APT_FAILS", fails.to_string());
        if update_fails {
            command.env("FAKE_APT_UPDATE_FAILS", "1");
        }
        command.output().unwrap()
    }

    fn calls(&self) -> Vec<String> {
        std::fs::read_to_string(self.dir.path().join("calls"))
            .unwrap_or_default()
            .lines()
            .map(str::to_string)
            .collect()
    }
}

fn count(calls: &[String], verb: &str) -> usize {
    calls
        .iter()
        .filter(|c| c.split(' ').any(|word| word == verb))
        .count()
}

#[test]
fn a_clean_index_is_updated_and_installed_once() {
    let apt = FakeApt::new();
    let output = apt.run(0, false);
    assert!(output.status.success(), "{output:?}");
    let calls = apt.calls();
    assert_eq!(count(&calls, "update"), 1, "{calls:?}");
    assert_eq!(count(&calls, "install"), 1, "{calls:?}");
    // Apt itself retries a failed fetch, and the packages are those given.
    assert!(
        calls.iter().all(|c| c.contains("Acquire::Retries=3")),
        "{calls:?}"
    );
    assert!(
        calls[1].ends_with("pkg-config libfontconfig-dev"),
        "{calls:?}"
    );
}

#[test]
fn an_install_that_cannot_locate_a_package_updates_and_tries_again() {
    let apt = FakeApt::new();
    let output = apt.run(2, false);
    assert!(output.status.success(), "{output:?}");
    let calls = apt.calls();
    // The pair is retried: a fresh index each time, not the same install again.
    assert_eq!(count(&calls, "update"), 3, "{calls:?}");
    assert_eq!(count(&calls, "install"), 3, "{calls:?}");
    assert!(calls[2].contains("update"), "{calls:?}");
}

#[test]
fn an_update_that_fails_is_tried_again() {
    let apt = FakeApt::new();
    let output = apt.run(0, true);
    assert!(!output.status.success(), "{output:?}");
    assert_eq!(count(&apt.calls(), "update"), 3);
    assert_eq!(count(&apt.calls(), "install"), 0);
}

#[test]
fn the_last_failure_is_the_script_failing_with_apt_output() {
    let apt = FakeApt::new();
    let output = apt.run(99, false);
    assert!(!output.status.success(), "{output:?}");
    let calls = apt.calls();
    assert_eq!(count(&calls, "install"), 3, "{calls:?}");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("E: Unable to locate package libfontconfig-dev"),
        "{stderr}"
    );
}

#[test]
fn every_workflow_installs_packages_through_the_script() {
    let workflows = repo(".github/workflows");
    let mut installs = 0;
    for entry in std::fs::read_dir(&workflows).unwrap() {
        let path = entry.unwrap().path();
        let text = std::fs::read_to_string(&path).unwrap();
        for (n, line) in text.lines().enumerate() {
            let line = line.trim();
            if line.starts_with('#') {
                continue;
            }
            assert!(
                !line.contains("apt-get") && !line.contains("apt install"),
                "{}:{} installs without tools/apt-install.sh: {line}",
                path.display(),
                n + 1
            );
            if line.contains("tools/apt-install.sh") {
                installs += 1;
            }
        }
    }
    // The window's libraries in the jobs that build it, and the cross compilers.
    assert!(installs >= 2, "{installs}");
}
