//! The scenarios of #1823: the Android job's Gradle downloads survive Maven Central's 429, Too
//! Many Requests. The cache of the downloads is saved even when the build failed, Gradle reads a
//! mirror of Maven Central before Maven Central itself, and retries a download that failed. Read
//! from the files of the repository: the job is the judge of the rest.

use std::path::{Path, PathBuf};

fn repo(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join(name)
}

fn read(name: &str) -> String {
    std::fs::read_to_string(repo(name)).unwrap()
}

/// The lines of the `actions/cache/save` step that keeps `~/.gradle/caches/modules-2`, from its
/// `uses:` line to the next step.
fn gradle_save_step() -> Vec<String> {
    let text = read(".github/workflows/ci.yml");
    let lines: Vec<&str> = text.lines().collect();
    let start = (0..lines.len())
        .find(|&at| {
            lines[at].trim() == "- uses: actions/cache/save@v4"
                && lines[at..]
                    .iter()
                    .take(8)
                    .any(|line| line.contains("~/.gradle/caches/modules-2"))
        })
        .expect("a save step for Gradle's downloads");
    lines[start..]
        .iter()
        .enumerate()
        .take_while(|(n, line)| *n == 0 || !line.trim_start().starts_with("- "))
        .map(|(_, line)| line.to_string())
        .filter(|line| !line.trim_start().starts_with('#'))
        .collect()
}

#[test]
fn the_gradle_cache_is_saved_when_the_build_failed() {
    let step = gradle_save_step().join("\n");
    // A run that failed on a 429 keeps what it did download.
    assert!(step.contains("!cancelled()"), "{step}");
    assert!(
        !step.contains("success()"),
        "the save waits for the build to succeed:\n{step}"
    );
    // A pull request still reads the cache and keeps none (`docs/releases.md`, "What CI checks").
    assert!(
        step.contains("github.event_name != 'pull_request'"),
        "{step}"
    );
}

#[test]
fn the_gradle_cache_key_follows_the_build_files_and_the_run() {
    let step = gradle_save_step().join("\n");
    assert!(step.contains("hashFiles("), "{step}");
    // A cache is immutable once saved: a key of the build files alone would keep the first, partial
    // save of a failed run for ever. The run's id gives each save its own, and the restore finds the
    // latest through the key's prefix.
    assert!(step.contains("github.run_id"), "{step}");
    let text = read(".github/workflows/ci.yml");
    let restore = text
        .lines()
        .skip_while(|line| !line.contains("actions/cache/restore@v4"))
        .skip_while(|line| !line.contains("~/.gradle/caches/modules-2"))
        .take(5)
        .collect::<Vec<_>>()
        .join("\n");
    assert!(restore.contains("restore-keys"), "{restore}");
    assert!(restore.contains("hashFiles("), "{restore}");
}

#[test]
fn gradle_reads_a_mirror_of_maven_central_before_maven_central() {
    let settings = read("apps/android/settings.gradle.kts");
    let mirror = "https://maven-central.storage-download.googleapis.com/maven2/";
    for block in ["pluginManagement", "dependencyResolutionManagement"] {
        let from = settings
            .find(block)
            .unwrap_or_else(|| panic!("{block} in settings.gradle.kts"));
        let rest = &settings[from..];
        // The block ends where the next one of the file begins.
        let end = rest[block.len()..]
            .find("\ndependencyResolutionManagement")
            .or_else(|| rest[block.len()..].find("\nrootProject"))
            .map_or(rest.len(), |end| end + block.len());
        let body = &rest[..end];
        let mirror_at = body
            .find(mirror)
            .unwrap_or_else(|| panic!("{block} has no mirror:\n{body}"));
        let central_at = body
            .find("mavenCentral()")
            .unwrap_or_else(|| panic!("{block} lost Maven Central:\n{body}"));
        assert!(mirror_at < central_at, "{block} reads Maven Central first");
    }
}

#[test]
fn gradle_retries_a_download_that_failed() {
    let properties = read("apps/android/gradle.properties");
    let value = |key: &str| {
        properties
            .lines()
            .find_map(|line| line.trim().strip_prefix(key)?.strip_prefix('='))
            .and_then(|value| value.trim().parse::<u32>().ok())
    };
    let tries = value("systemProp.org.gradle.internal.repository.max.tentatives");
    assert!(tries.is_some_and(|tries| tries >= 3), "{tries:?}");
    let wait = value("systemProp.org.gradle.internal.repository.initial.backoff");
    assert!(wait.is_some_and(|wait| wait >= 1000), "{wait:?}");
}
