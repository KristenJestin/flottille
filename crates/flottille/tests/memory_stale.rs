//! Stale entries (`docs/memory.md`, "Stale and wrong entries" 2, "The order of the work" 5,
//! #1903): an entry's files and commits, the check against its repository's base, read from git
//! at each read and kept per base tip, never stored, never a removal. The fake `gh`, a throwaway
//! repository, temporary folders, never a real agent.

use crate::common;

use std::path::PathBuf;
use std::time::{Duration, Instant};

use common::User;
use serde_json::{Value, json};

/// A time ahead of any cursor: what changed since the last round.
const NEW: &str = "2999-01-01T00:00:00Z";

/// A user whose daemon keeps the items of a project `app` whose repository's forge is GitHub's
/// `acme/app`, with the fake `gh`.
fn forge_user() -> User {
    let user = User::with_fake_agent()
        .with_fake_gh()
        .with_fetcher()
        .with_env("FLOTTILLE_TEST_CLOCK", "1");
    let folder = folder(&user);
    user.git_init(&folder);
    std::fs::write(folder.join("README.md"), "app\n").unwrap();
    user.git(&folder, &["add", "."]);
    user.git(&folder, &["commit", "--quiet", "-m", "start"]);
    user.git(
        &folder,
        &["remote", "add", "origin", "git@github.com:acme/app.git"],
    );
    user.call("project.add", json!({"folder": folder, "name": "app"}))
        .unwrap();
    user.call(
        "project.set_settings",
        json!({"name": "app", "repositories": [{"path": ".",
            "forge": {"kind": "github", "repository": "acme/app"}}]}),
    )
    .unwrap();
    user.gh_script(json!({"pulls": {"acme/app": {}}}));
    refresh(&user);
    user
}

fn folder(user: &User) -> PathBuf {
    user.path("work/app")
}

fn refresh(user: &User) {
    user.call("items.refresh", json!({"project": "app"}))
        .unwrap();
}

/// Writes `files` in the repository and commits them on its current branch: the new commit.
fn commit(user: &User, files: &[&str], message: &str) -> String {
    let folder = folder(user);
    for file in files {
        let path = folder.join(file);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let before = std::fs::read_to_string(&path).unwrap_or_default();
        std::fs::write(&path, format!("{before}{message}\n")).unwrap();
    }
    user.git(&folder, &["add", "."]);
    user.git(&folder, &["commit", "--quiet", "-m", message]);
    head(user)
}

fn head(user: &User) -> String {
    user.git_output(&folder(user), &["rev-parse", "HEAD"])
        .trim()
        .to_owned()
}

/// What `gh pr list --json` answers of the pull request #212 of `acme/app`, merged as `merge`.
fn merged_pull(merge: &str) -> Value {
    json!({
        "number": 212, "title": "Retry failed uploads", "state": "MERGED", "isDraft": false,
        "headRefName": "fix/208-retry", "baseRefName": "main",
        "headRefOid": "0123456789abcdef0123456789abcdef01234567",
        "mergeCommit": {"oid": merge},
        "url": "https://github.com/acme/app/pull/212",
        "author": {"login": "someone"}, "assignees": [], "labels": [],
        "updatedAt": NEW, "mergeable": "UNKNOWN", "reviewDecision": "",
        "statusCheckRollup": [], "comments": [], "reviews": []
    })
}

/// The entries `memory.list` answers for the project `app`, the replaced ones too.
fn entries(user: &User) -> Vec<Value> {
    user.call("memory.list", json!({"project": "app", "state": "all"}))
        .unwrap()["entries"]
        .as_array()
        .unwrap()
        .clone()
}

/// The entry of the pull request #212 once Flottille recorded its merge with its files.
fn merged_entry(user: &User) -> Value {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        let listed = entries(user);
        if let Some(entry) = listed.iter().find(|entry| {
            entry["type"] == "pull"
                && entry["files"]
                    .as_object()
                    .is_some_and(|files| !files.is_empty())
        }) {
            return entry.clone();
        }
        assert!(
            Instant::now() < deadline,
            "no merged pull request with files among {listed:?}"
        );
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn shown(user: &User, id: &Value) -> Value {
    user.call("memory.show", json!({"id": id})).unwrap()["entry"].clone()
}

/// A project whose pull request #212 was merged as a commit of `main` that changed two files of
/// the upload: the entry recorded of it.
fn merged(user: &User) -> (Value, String) {
    let merge = commit(
        user,
        &["src/upload/retry.rs", "src/upload/client.rs"],
        "Retry failed uploads (#212)",
    );
    user.gh_script(json!({"pulls": {"acme/app": {"fix/208-retry": merged_pull(&merge)}}}));
    refresh(user);
    (merged_entry(user), merge)
}

#[test]
fn a_merged_pull_request_is_recorded_with_its_commit_and_files() {
    let user = forge_user();
    let (entry, merge) = merged(&user);
    assert_eq!(entry["commits"], json!({".": merge}), "{entry}");
    let mut files: Vec<&str> = entry["files"]["."]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(Value::as_str)
        .collect();
    files.sort();
    assert_eq!(
        files,
        ["src/upload/client.rs", "src/upload/retry.rs"],
        "{entry}"
    );
    // Its files are what `file` finds it by.
    let by_file = user
        .call(
            "memory.list",
            json!({"project": "app", "file": "src/upload"}),
        )
        .unwrap();
    assert_eq!(by_file["entries"][0]["id"], entry["id"], "{by_file}");
}

#[test]
fn an_entry_whose_file_changed_on_the_base_is_stale() {
    let user = forge_user();
    let (entry, _) = merged(&user);
    assert_eq!(entry["stale"]["stale"], false, "{entry}");

    commit(&user, &["src/upload/retry.rs"], "Retry with a longer wait");
    let entry = shown(&user, &entry["id"]);
    assert_eq!(entry["stale"]["stale"], true, "{entry}");
    assert_eq!(
        entry["stale"]["repositories"],
        json!([{"path": ".", "base": "main", "commits": 1}]),
        "{entry}"
    );
    let listed = entries(&user);
    let listed = listed.iter().find(|e| e["id"] == entry["id"]).unwrap();
    assert_eq!(listed["stale"]["stale"], true, "{listed}");
}

#[test]
fn an_entry_whose_files_did_not_change_on_the_base_is_not_stale() {
    let user = forge_user();
    let (entry, _) = merged(&user);
    commit(&user, &["README.md", "src/thumbnails.rs"], "Thumbnails");
    let entry = shown(&user, &entry["id"]);
    assert_eq!(entry["stale"]["stale"], false, "{entry}");
    assert_eq!(
        entry["stale"]["repositories"],
        json!([{"path": ".", "base": "main", "commits": 0}]),
        "{entry}"
    );
}

#[test]
fn an_entry_whose_commit_is_gone_says_so() {
    let user = forge_user();
    let (entry, _) = merged(&user);
    let folder = folder(&user);
    // The merge rewritten away: no branch, no reflog, nothing keeps its commit.
    user.git(&folder, &["reset", "--quiet", "--hard", "HEAD~1"]);
    user.git(&folder, &["reflog", "expire", "--expire=now", "--all"]);
    user.git(&folder, &["gc", "--quiet", "--prune=now"]);
    let entry = shown(&user, &entry["id"]);
    assert_eq!(entry["stale"]["gone"], true, "{entry}");
    assert_eq!(
        entry["stale"]["repositories"],
        json!([{"path": ".", "base": "main", "gone": true}]),
        "{entry}"
    );
    assert_eq!(entry["state"], "current", "a mark, never a removal");
}

#[test]
fn stale_is_read_against_the_base_as_last_fetched() {
    let user = forge_user();
    let (entry, merge) = merged(&user);
    let folder = folder(&user);
    // The remote's main moved and was fetched; the local main stayed at the merge.
    let moved = commit(&user, &["src/upload/client.rs"], "One connection per tab");
    user.git(&folder, &["update-ref", "refs/remotes/origin/main", &moved]);
    user.git(&folder, &["reset", "--quiet", "--hard", &merge]);
    let entry = shown(&user, &entry["id"]);
    assert_eq!(entry["stale"]["stale"], true, "{entry}");
    assert_eq!(
        entry["stale"]["repositories"],
        json!([{"path": ".", "base": "origin/main", "commits": 1}]),
        "{entry}"
    );
}

#[test]
fn stale_is_read_again_once_the_base_moves() {
    let user = forge_user();
    let (entry, _) = merged(&user);
    // Read, and kept for this tip of the base.
    assert_eq!(shown(&user, &entry["id"])["stale"]["stale"], false);
    assert_eq!(shown(&user, &entry["id"])["stale"]["stale"], false);
    commit(&user, &["src/upload/client.rs"], "One connection per tab");
    assert_eq!(shown(&user, &entry["id"])["stale"]["stale"], true);
}

#[test]
fn stale_is_never_stored_nor_a_removal() {
    let user = forge_user();
    let (entry, _) = merged(&user);
    commit(&user, &["src/upload/retry.rs"], "Retry with a longer wait");
    let stale = shown(&user, &entry["id"]);
    assert_eq!(stale["stale"]["stale"], true, "{stale}");
    assert_eq!(stale["state"], "current", "{stale}");
    assert_eq!(stale["updated_at"], entry["updated_at"], "{stale}");
    assert_eq!(stale["files"], entry["files"], "{stale}");
    // Its files moving back does not change it either: it is read again, never kept.
    let folder = folder(&user);
    user.git(&folder, &["reset", "--quiet", "--hard", "HEAD~1"]);
    assert_eq!(shown(&user, &entry["id"])["stale"]["stale"], false);
}

#[test]
fn an_entry_without_files_or_commits_is_never_read_as_stale() {
    let user = forge_user();
    let (entry, _) = merged(&user);
    let others: Vec<Value> = entries(&user)
        .into_iter()
        .filter(|other| other["id"] != entry["id"])
        .collect();
    for other in others {
        assert_eq!(other["stale"], Value::Null, "{other}");
    }
}

#[test]
fn the_command_line_shows_the_stale_mark() {
    let user = forge_user();
    let (entry, _) = merged(&user);
    commit(&user, &["src/upload/retry.rs"], "Retry with a longer wait");
    let id = entry["id"].as_str().unwrap();

    let listed = user.run(&["memory", "list", "--project", "app"]);
    assert!(listed.status.success(), "{listed:?}");
    let text = String::from_utf8(listed.stdout).unwrap();
    let line = text.lines().find(|line| line.contains(id)).unwrap();
    assert!(line.contains("stale"), "{text}");

    let shown = user.run(&["memory", "show", id]);
    assert!(shown.status.success(), "{shown:?}");
    let text = String::from_utf8(shown.stdout).unwrap();
    assert!(text.contains("src/upload/retry.rs"), "{text}");
    assert!(
        text.contains("stale: 1 commit of main changed its files since"),
        "{text}"
    );
}
