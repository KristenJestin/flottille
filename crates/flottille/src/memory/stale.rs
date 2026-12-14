//! Stale entries (`docs/memory.md`, "Stale and wrong entries" 2): an entry's files and commits,
//! read against its repository's base with the user's own `git` each time the entry is read, and
//! kept per entry and base tip in the daemon's memory, never in the store. Stale is a mark: the
//! entry stays as it was.

use std::collections::HashMap;
use std::path::Path;
use std::sync::{LazyLock, Mutex};

use flottille_core::memory::{FILES_MAX, Recorded};
use flottille_core::project::Project;
use serde_json::{Value, json};

use crate::daemon::Daemon;
use crate::git::{self, Class};

/// What one read of git said of a repository of an entry, by its folder, its commit, its files
/// and the base's tip: it holds until the base moves. Emptied once it holds [`KEPT`].
static READ: LazyLock<Mutex<HashMap<String, Mark>>> = LazyLock::new(Default::default);
const KEPT: usize = 4096;

#[derive(Clone, Copy)]
enum Mark {
    /// The commits of the base after the entry's that touched one of its files.
    Changed(u64),
    /// The repository does not have the entry's commit.
    Gone,
}

/// A commit as git is given it: a hash, never an option nor a range.
fn is_hash(commit: &str) -> bool {
    commit.len() >= 7 && commit.chars().all(|c| c.is_ascii_hexdigit())
}

/// The files the commit changed against its first parent, [`FILES_MAX`] at most; none when the
/// repository does not have it.
async fn changed_by(folder: &Path, commit: &str) -> Vec<String> {
    if !is_hash(commit) {
        return Vec::new();
    }
    let parent = format!("{commit}^");
    let args = [
        "-c",
        "core.quotePath=false",
        "diff",
        "--name-only",
        "--no-renames",
        "--end-of-options",
        &parent,
        commit,
    ];
    git::output(folder, &args, Class::Read)
        .await
        .map(|listed| {
            listed
                .lines()
                .filter(|line| !line.is_empty())
                .take(FILES_MAX)
                .map(str::to_owned)
                .collect()
        })
        .unwrap_or_default()
}

/// Gives a recorded entry that has commits the files each changed, read from its repository
/// outside the store's lock; those it already has when its commits are the same.
pub(super) fn files_of_commits(daemon: &Daemon, recorded: &mut Recorded) {
    let Some(commits) = recorded.commits.as_object().filter(|c| !c.is_empty()) else {
        return;
    };
    let known = daemon
        .read(|store| store.recorded_memory(&recorded.project, &recorded.key))
        .ok()
        .flatten();
    if let Some(known) = known.filter(|known| known.commits == recorded.commits) {
        recorded.files = known.files;
        return;
    }
    let Ok(project) = crate::projects::load_project(daemon, &recorded.project) else {
        return;
    };
    let commits = commits.clone();
    let Ok(runtime) = tokio::runtime::Handle::try_current() else {
        return;
    };
    let files = runtime.block_on(async {
        let mut files = serde_json::Map::new();
        for (path, commit) in &commits {
            let (Some(folder), Some(commit)) = (
                crate::projects::checkout_of(&project, path),
                commit.as_str(),
            ) else {
                continue;
            };
            let changed = changed_by(&folder, commit).await;
            if !changed.is_empty() {
                files.insert(path.clone(), json!(changed));
            }
        }
        files
    });
    recorded.files = Value::Object(files);
}

/// The base of the repository at `folder` as the stale check reads it: the first branch of its
/// rule with a tracking ref, as last fetched, else the first the repository has itself. Its name
/// as shown and its tip. Nothing is fetched: a read never reaches the remote.
async fn base_of(folder: &Path, remote: &str, rule: &[String]) -> Option<(String, String)> {
    let tip = |reference: String| async move {
        let commit = format!("{reference}^{{commit}}");
        let args = [
            "rev-parse",
            "--verify",
            "--quiet",
            "--end-of-options",
            &commit,
        ];
        git::output(folder, &args, Class::Read)
            .await
            .ok()
            .map(|tip| tip.trim().to_owned())
            .filter(|tip| !tip.is_empty())
    };
    for branch in rule {
        if let Some(at) = tip(format!("refs/remotes/{remote}/{branch}")).await {
            return Some((format!("{remote}/{branch}"), at));
        }
    }
    for branch in rule {
        if let Some(at) = tip(format!("refs/heads/{branch}")).await {
            return Some((branch.clone(), at));
        }
    }
    None
}

/// What git says of `commit` and `files` against the base at `tip`: `git rev-list --count
/// <commit>..<tip> -- <files>`, or that the commit is gone. None when git cannot tell.
async fn mark(folder: &Path, commit: &str, files: &[String], tip: &str) -> Option<Mark> {
    let key = format!(
        "{}\0{commit}\0{tip}\0{}",
        folder.display(),
        files.join("\0")
    );
    if let Some(mark) = READ.lock().ok()?.get(&key) {
        return Some(*mark);
    }
    let known = format!("{commit}^{{commit}}");
    let has = git::run(
        folder,
        &["cat-file", "-e", "--end-of-options", &known],
        Class::Read,
    )
    .await
    .ok()?
    .success;
    let mark = match has {
        false => Mark::Gone,
        true => {
            let range = format!("{commit}..{tip}");
            let mut args = vec![
                "rev-list",
                "--count",
                "--end-of-options",
                range.as_str(),
                "--",
            ];
            // Literal paths: a name that looks like a pattern matches itself alone.
            let literal: Vec<String> = files
                .iter()
                .map(|file| format!(":(literal){file}"))
                .collect();
            args.extend(literal.iter().map(String::as_str));
            let counted = git::output(folder, &args, Class::Read).await.ok()?;
            Mark::Changed(counted.trim().parse().ok()?)
        }
    };
    if let Ok(mut read) = READ.lock() {
        if read.len() >= KEPT {
            read.clear();
        }
        read.insert(key, mark);
    }
    Some(mark)
}

/// The stale mark of an entry as `memory.list` and `memory.show` give it: none for an entry with
/// no files and commits, of no project, or whose repositories git cannot read; else whether a
/// commit of the base after the entry's touched one of its files, per repository.
async fn stale_of(project: Option<&Project>, entry: &Value) -> Value {
    let (Some(project), Some(commits)) = (project, entry["commits"].as_object()) else {
        return Value::Null;
    };
    let mut repositories = Vec::new();
    let (mut stale, mut gone) = (false, false);
    for (path, commit) in commits {
        let files: Vec<String> = entry["files"][path.as_str()]
            .as_array()
            .map(|files| {
                files
                    .iter()
                    .filter_map(|file| file.as_str().map(str::to_owned))
                    .collect()
            })
            .unwrap_or_default();
        let (Some(commit), false) = (commit.as_str().filter(|c| is_hash(c)), files.is_empty())
        else {
            continue;
        };
        let Some(repository) = project.repositories.iter().find(|r| &r.path == path) else {
            continue;
        };
        let Some(folder) = crate::projects::checkout_of(project, path) else {
            continue;
        };
        let Some((base, tip)) = base_of(&folder, &repository.remote, &repository.base).await else {
            continue;
        };
        match mark(&folder, commit, &files, &tip).await {
            Some(Mark::Changed(count)) => {
                stale |= count > 0;
                repositories.push(json!({"path": path, "base": base, "commits": count}));
            }
            Some(Mark::Gone) => {
                gone = true;
                repositories.push(json!({"path": path, "base": base, "gone": true}));
            }
            None => {}
        }
    }
    if repositories.is_empty() {
        return Value::Null;
    }
    json!({"stale": stale, "gone": gone, "repositories": repositories})
}

/// Gives each entry of `entries` its stale mark, each project's file read once.
pub(super) async fn mark_all(daemon: &Daemon, entries: &mut [Value]) {
    let mut projects: HashMap<String, Option<Project>> = HashMap::new();
    for entry in entries {
        let project = match entry["project"].as_str() {
            Some(name) => projects
                .entry(name.to_owned())
                .or_insert_with(|| crate::projects::load_project(daemon, name).ok())
                .as_ref(),
            None => None,
        };
        entry["stale"] = stale_of(project, entry).await;
    }
}
