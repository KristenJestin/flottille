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
/// index (or every `update` for `FAKE_APT_UPDATE_FAILS`, when set, and with the errors of
/// `update-errors` when a test writes it).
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
        // What apt knows of its sources after an update: the Ubuntu archive of a 24.04 runner,
        // unless a test writes `policy` (the `apt-cache policy` of an image without it).
        write(
            "apt-cache",
            r#"#!/bin/sh
if [ -f "$(dirname "$0")/policy" ]; then cat "$(dirname "$0")/policy"; else
  echo " 500 http://azure.archive.ubuntu.com/ubuntu noble/main amd64 Packages"
fi
"#,
        );
        write(
            "apt-get",
            r#"#!/bin/sh
echo "$*" >> "$(dirname "$0")/calls"
case " $* " in
  *" update "*)
    if [ -n "$FAKE_APT_UPDATE_FAILS" ]; then echo "E: Failed to fetch the index" >&2; exit 100; fi
    if [ -f "$(dirname "$0")/update-errors" ]; then cat "$(dirname "$0")/update-errors" >&2; exit 100; fi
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

    /// The errors every `update` prints before it exits with apt's 100.
    fn update_errors(&self, errors: &str) {
        std::fs::write(self.dir.path().join("update-errors"), errors).unwrap();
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

/// The workflow files of the repository. `try.yml` is the one `gh-slot.sh` injects into its
/// snapshot (a raw `apt-get`, `ubuntu-latest`): it is in no commit, so no test reads it.
fn workflow_files() -> Vec<PathBuf> {
    let mut files: Vec<PathBuf> = std::fs::read_dir(repo(".github/workflows"))
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.file_name().is_some_and(|name| name != "try.yml"))
        .collect();
    files.sort();
    files
}

#[test]
fn every_workflow_installs_packages_through_the_script() {
    let mut installs = 0;
    for path in workflow_files() {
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

/// Playwright's own `install-deps` runs an `apt-get update` and an install of its own, outside the
/// script: a third-party source refusing (#1877) fails it. Only its `--dry-run`, which names the
/// packages Chromium needs and installs nothing, is run, and the script installs them.
#[test]
fn playwright_dependencies_go_through_the_script() {
    let mut dry_runs = 0;
    for path in workflow_files() {
        let text = std::fs::read_to_string(&path).unwrap();
        for (n, line) in text.lines().enumerate() {
            let line = line.trim();
            if line.starts_with('#') || !line.contains("install-deps") {
                continue;
            }
            assert!(
                line.contains("--dry-run"),
                "{}:{} lets Playwright install system packages itself: {line}",
                path.display(),
                n + 1
            );
            dry_runs += 1;
        }
    }
    assert!(dry_runs > 0);
}

#[test]
fn no_workflow_job_runs_on_ubuntu_latest() {
    let mut jobs = 0;
    for path in workflow_files() {
        let text = std::fs::read_to_string(&path).unwrap();
        for (n, line) in text.lines().enumerate() {
            let line = line.trim();
            if line.starts_with('#') || !line.starts_with("runs-on:") {
                continue;
            }
            jobs += 1;
            // `latest` moves under a job, a runner at a time: a job names the image it runs on.
            assert!(
                !line.contains("-latest"),
                "{}:{} runs on a moving image: {line}",
                path.display(),
                n + 1
            );
        }
    }
    assert!(jobs > 0);
}

#[test]
fn a_runner_without_the_ubuntu_archive_is_said_not_retried() {
    let apt = FakeApt::new();
    // The sources of an `ubuntu-26.04` runner: the update succeeds, on a vendor's repository only.
    std::fs::write(
        apt.dir.path().join("policy"),
        " 500 https://packages.example.test/ubuntu/26.04/prod resolute/main amd64 Packages\n",
    )
    .unwrap();
    let output = apt.run(0, false);
    assert!(!output.status.success(), "{output:?}");
    let calls = apt.calls();
    assert_eq!(count(&calls, "update"), 1, "{calls:?}");
    assert_eq!(count(&calls, "install"), 0, "{calls:?}");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("no Ubuntu archive"), "{stderr}");
}

/// What apt prints when the runner image's Microsoft repository refuses (2026-12-11 and -13).
const THIRD_PARTY_REFUSED: &str = "\
E: Failed to fetch https://packages.microsoft.com/ubuntu/24.04/prod/dists/noble/InRelease  403  Forbidden [IP: 192.0.2.10 443]
E: The repository 'https://packages.microsoft.com/ubuntu/24.04/prod noble InRelease' is no longer signed.
E: Some index files failed to download. They have been ignored, or old ones used instead.
";

#[test]
fn a_third_party_source_failing_the_update_does_not_stop_the_install() {
    let apt = FakeApt::new();
    apt.update_errors(THIRD_PARTY_REFUSED);
    let output = apt.run(0, false);
    assert!(output.status.success(), "{output:?}");
    let calls = apt.calls();
    assert_eq!(count(&calls, "update"), 1, "{calls:?}");
    assert_eq!(count(&calls, "install"), 1, "{calls:?}");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("packages.microsoft.com"), "{stderr}");
    assert!(stderr.contains("not an Ubuntu archive"), "{stderr}");
}

#[test]
fn an_incomplete_ubuntu_index_beside_a_third_party_failure_is_tried_again() {
    let apt = FakeApt::new();
    apt.update_errors(THIRD_PARTY_REFUSED);
    let output = apt.run(2, false);
    assert!(output.status.success(), "{output:?}");
    let calls = apt.calls();
    assert_eq!(count(&calls, "update"), 3, "{calls:?}");
    assert_eq!(count(&calls, "install"), 3, "{calls:?}");
}

#[test]
fn an_ubuntu_source_failing_the_update_beside_a_third_party_one_is_tried_again() {
    let apt = FakeApt::new();
    apt.update_errors(&format!(
        "E: Failed to fetch http://azure.archive.ubuntu.com/ubuntu/dists/noble-updates/main/binary-amd64/Packages.xz  File has unexpected size\n{THIRD_PARTY_REFUSED}"
    ));
    let output = apt.run(0, false);
    assert!(!output.status.success(), "{output:?}");
    let calls = apt.calls();
    assert_eq!(count(&calls, "update"), 3, "{calls:?}");
    assert_eq!(count(&calls, "install"), 0, "{calls:?}");
}

#[test]
fn a_third_party_failure_on_a_runner_without_the_ubuntu_archive_is_said_not_retried() {
    let apt = FakeApt::new();
    apt.update_errors(THIRD_PARTY_REFUSED);
    std::fs::write(
        apt.dir.path().join("policy"),
        " 500 https://packages.example.test/ubuntu/26.04/prod resolute/main amd64 Packages\n",
    )
    .unwrap();
    let output = apt.run(0, false);
    assert!(!output.status.success(), "{output:?}");
    let calls = apt.calls();
    assert_eq!(count(&calls, "update"), 1, "{calls:?}");
    assert_eq!(count(&calls, "install"), 0, "{calls:?}");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("no Ubuntu archive"), "{stderr}");
}
