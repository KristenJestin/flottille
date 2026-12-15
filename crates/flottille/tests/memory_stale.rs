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
    forge_user_of(User::with_fake_agent())
}

fn forge_user_of(user: User) -> User {
    let user = user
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
    merged_pull_of(212, "fix/208-retry", "main", merge)
}

/// The pull request `number` of `acme/app` from `branch`, merged into `base` as `merge`.
fn merged_pull_of(number: u64, branch: &str, base: &str, merge: &str) -> Value {
    json!({
        "number": number, "title": "Retry failed uploads", "state": "MERGED", "isDraft": false,
        "headRefName": branch, "baseRefName": base,
        "headRefOid": "0123456789abcdef0123456789abcdef01234567",
        "mergeCommit": {"oid": merge},
        "url": format!("https://github.com/acme/app/pull/{number}"),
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
    entry_where(user, "files", |entry| {
        entry["files"]
            .as_object()
            .is_some_and(|files| !files.is_empty())
    })
}

/// The first pull request's entry of which `check` holds, waited for.
fn entry_where(user: &User, what: &str, check: impl Fn(&Value) -> bool) -> Value {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        let listed = entries(user);
        if let Some(entry) = listed
            .iter()
            .find(|entry| entry["type"] == "pull" && check(entry))
        {
            return entry.clone();
        }
        assert!(
            Instant::now() < deadline,
            "no merged pull request with {what} among {listed:?}"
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
    let listed = user.run(&["memory", "list", "--project", "app"]);
    let text = String::from_utf8(listed.stdout).unwrap();
    let id = entry["id"].as_str().unwrap();
    let line = text.lines().find(|line| line.contains(id)).unwrap();
    assert!(
        line.contains("(its commit is gone or not fetched yet)"),
        "{text}"
    );
}

#[test]
fn a_merge_fetched_after_its_record_gets_its_files_when_read() {
    let user = forge_user();
    let folder = folder(&user);
    // The forge merged it: the commit is on the remote, not yet in the user's clone.
    let upstream = user.path("work/upstream");
    user.git(
        &user.path("work"),
        &[
            "clone",
            "--quiet",
            folder.to_str().unwrap(),
            upstream.to_str().unwrap(),
        ],
    );
    std::fs::create_dir_all(upstream.join("src/upload")).unwrap();
    std::fs::write(upstream.join("src/upload/retry.rs"), "retry\n").unwrap();
    user.git(&upstream, &["add", "."]);
    user.git(
        &upstream,
        &["commit", "--quiet", "-m", "Retry failed uploads (#212)"],
    );
    let merge = user
        .git_output(&upstream, &["rev-parse", "HEAD"])
        .trim()
        .to_owned();
    user.gh_script(json!({"pulls": {"acme/app": {"fix/208-retry": merged_pull(&merge)}}}));
    refresh(&user);
    let entry = entry_where(&user, "commits", |entry| {
        entry["commits"] == json!({".": merge})
    });
    assert_eq!(entry["files"], json!({}), "{entry}");
    assert_eq!(entry["stale"], Value::Null, "{entry}");

    user.git(
        &folder,
        &[
            "fetch",
            "--quiet",
            upstream.to_str().unwrap(),
            "+main:refs/remotes/origin/main",
        ],
    );
    let entry = shown(&user, &entry["id"]);
    assert_eq!(
        entry["files"],
        json!({".": ["src/upload/retry.rs"]}),
        "{entry}"
    );
    assert_eq!(
        entry["stale"]["repositories"],
        json!([{"path": ".", "base": "origin/main", "commits": 0}]),
        "{entry}"
    );
    // Kept: the store now finds it by its files.
    let by_file = user
        .call(
            "memory.list",
            json!({"project": "app", "file": "src/upload"}),
        )
        .unwrap();
    assert_eq!(by_file["entries"][0]["id"], entry["id"], "{by_file}");
}

#[test]
fn a_merge_of_more_files_than_kept_says_how_many() {
    let user = forge_user();
    let files: Vec<String> = (0..25).map(|n| format!("src/part{n:02}.rs")).collect();
    let names: Vec<&str> = files.iter().map(String::as_str).collect();
    let merge = commit(&user, &names, "Split the parts (#212)");
    user.gh_script(json!({"pulls": {"acme/app": {"fix/208-retry": merged_pull(&merge)}}}));
    refresh(&user);
    let entry = merged_entry(&user);
    assert_eq!(entry["files"]["."].as_array().unwrap().len(), 20, "{entry}");
    assert!(
        entry["body"]
            .as_str()
            .unwrap()
            .contains("Files changed: 25, the first 20 kept"),
        "{entry}"
    );
}

#[test]
fn stale_is_read_against_the_pull_requests_own_base() {
    let user = forge_user();
    let folder = folder(&user);
    let merge = commit(
        &user,
        &["src/upload/retry.rs"],
        "Retry failed uploads (#212)",
    );
    user.git(&folder, &["branch", "release"]);
    user.gh_script(json!({"pulls": {"acme/app": {
        "fix/208-retry": merged_pull_of(212, "fix/208-retry", "release", &merge)}}}));
    refresh(&user);
    let entry = merged_entry(&user);
    // The release moved on; the repository's own base, main, did not.
    user.git(&folder, &["checkout", "--quiet", "release"]);
    commit(
        &user,
        &["src/upload/retry.rs"],
        "Retry once more on the release",
    );
    let entry = shown(&user, &entry["id"]);
    assert_eq!(
        entry["stale"]["repositories"],
        json!([{"path": ".", "base": "release", "commits": 1}]),
        "{entry}"
    );
}

/// A user whose daemon runs, for itself, a git that writes each of its command lines to the
/// file it answers.
fn counted_git() -> (User, PathBuf) {
    let user = User::with_fake_agent();
    let real = std::process::Command::new("sh")
        .args(["-c", "command -v git"])
        .output()
        .unwrap();
    let real = String::from_utf8(real.stdout).unwrap().trim().to_owned();
    let (bin, calls) = (user.path("counted-git"), user.path("calls"));
    std::fs::create_dir_all(&bin).unwrap();
    // Made here: the daemon's git is confined, and may add to a file it could not have made.
    std::fs::write(&calls, "").unwrap();
    let script = bin.join("git");
    std::fs::write(
        &script,
        format!(
            "#!/bin/sh\necho \"$*\" >> '{calls}'\nexec '{real}' \"$@\"\n",
            calls = calls.display(),
        ),
    )
    .unwrap();
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
    (
        user.with_env("FLOTTILLE_TEST_GIT", script.to_str().unwrap()),
        calls,
    )
}

#[test]
fn a_page_of_one_repositorys_entries_reads_its_base_once() {
    let (user, calls) = counted_git();
    let user = forge_user_of(user);
    let mut pulls = serde_json::Map::new();
    for number in 212..218 {
        let merge = commit(
            &user,
            &[&format!("src/part{number}.rs")],
            &format!("Part {number}"),
        );
        let branch = format!("feat/{number}");
        pulls.insert(
            branch.clone(),
            merged_pull_of(number, &branch, "main", &merge),
        );
    }
    user.gh_script(json!({"pulls": {"acme/app": pulls}}));
    refresh(&user);
    let deadline = Instant::now() + Duration::from_secs(20);
    while entries(&user)
        .iter()
        .filter(|entry| entry["files"].as_object().is_some_and(|f| !f.is_empty()))
        .count()
        < 6
    {
        assert!(
            Instant::now() < deadline,
            "the six merges were never recorded"
        );
        std::thread::sleep(Duration::from_millis(50));
    }

    std::fs::write(&calls, "").unwrap();
    let listed = entries(&user);
    assert!(
        listed
            .iter()
            .filter(|entry| entry["stale"].is_object())
            .count()
            >= 6,
        "{listed:?}"
    );
    let asked = std::fs::read_to_string(&calls).unwrap();
    let bases = asked
        .lines()
        .filter(|line| line.contains("rev-parse") && line.contains("refs/"))
        .count();
    // The tracking ref looked for, then the local branch: once for the page, not per entry.
    assert!(bases <= 2, "{bases} reads of the base:\n{asked}");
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

/// The texts of the prompts the fake agent received, in order.
fn prompts(user: &User) -> Vec<String> {
    user.received_requests("session/prompt")
        .iter()
        .filter_map(|p| p["params"]["prompt"][0]["text"].as_str().map(str::to_owned))
        .collect()
}

/// A root of `app` told `message`, in `workspace` when one is named: its first prompt.
fn first_prompt(user: &User, message: &str, workspace: Option<&str>) -> String {
    user.call(
        "agent.run",
        json!({"project": "app", "message": message, "workspace": workspace}),
    )
    .unwrap();
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        if let Some(found) = prompts(user).into_iter().find(|p| p.contains(message)) {
            return found;
        }
        assert!(Instant::now() < deadline, "no prompt with {message}");
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// The digest says only what still holds (`docs/memory.md`, "The digest"): a merge whose files
/// changed on the base since is left out of a new session's start.
#[test]
fn a_stale_entry_is_not_in_the_digest() {
    let user = forge_user();
    let (entry, _) = merged(&user);
    let fresh = first_prompt(&user, "DIGEST-BEFORE", None);
    assert!(fresh.contains(" · pull · Merged #212"), "{fresh}");

    commit(&user, &["src/upload/retry.rs"], "Retry with a longer wait");
    assert_eq!(shown(&user, &entry["id"])["stale"]["stale"], true);
    let later = first_prompt(&user, "DIGEST-AFTER", None);
    assert!(!later.contains("Merged #212"), "{later}");
}

/// What concerns the session's place comes before the rest of the project: the pull requests of
/// its branch.
#[test]
fn the_digest_says_what_concerns_this_place() {
    let user = forge_user();
    user.call(
        "workspace.create",
        json!({"project": "app", "name": "retry"}),
    )
    .unwrap();
    let branch = user
        .call("workspace.show", json!({"project": "app", "name": "retry"}))
        .unwrap()["branch"]
        .as_str()
        .unwrap()
        .to_owned();
    let merge = commit(
        &user,
        &["src/upload/retry.rs"],
        "Retry failed uploads (#212)",
    );
    user.gh_script(json!({"pulls": {"acme/app": {
        branch.as_str(): merged_pull_of(212, &branch, "main", &merge)}}}));
    refresh(&user);
    merged_entry(&user);

    let prompt = first_prompt(&user, "DIGEST-PLACE", Some("retry"));
    let place = prompt
        .find(&format!("This place (branch {branch})\n- "))
        .unwrap_or_else(|| panic!("no place in {prompt}"));
    let pull = prompt.find(" · pull · Merged #212").unwrap();
    assert!(place < pull, "{prompt}");
    // Said once: not again among the project's last days.
    assert_eq!(prompt.matches("Merged #212").count(), 1, "{prompt}");
}
