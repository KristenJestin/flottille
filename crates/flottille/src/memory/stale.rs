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

/// The files the commit changed against its first parent, [`FILES_MAX`] at most, and how many it
/// changed; none when the repository does not have it. A rebase merge's commit is the last one
/// it replayed: its files are that commit's alone.
async fn changed_by(folder: &Path, commit: &str) -> (Vec<String>, usize) {
    if !is_hash(commit) {
        return (Vec::new(), 0);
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
    let listed = git::output(folder, &args, Class::Read)
        .await
        .unwrap_or_default();
    let all: Vec<&str> = listed.lines().filter(|line| !line.is_empty()).collect();
    let kept = all
        .iter()
        .take(FILES_MAX)
        .map(|f| (*f).to_owned())
        .collect();
    (kept, all.len())
}

/// The line of an entry's body that says how many files its commits changed when the cap left
/// some out.
const FILES_LINE: &str = "Files changed: ";

/// The files of each repository of `commits` that has its commit, and the line that says what
/// the cap left out, if it did.
async fn files_in(
    project: &Project,
    commits: &serde_json::Map<String, Value>,
) -> (Value, Option<String>) {
    let mut files = serde_json::Map::new();
    let mut cut = Vec::new();
    for (path, commit) in commits {
        let (Some(folder), Some(commit)) =
            (crate::projects::checkout_of(project, path), commit.as_str())
        else {
            continue;
        };
        let (changed, all) = changed_by(&folder, commit).await;
        if changed.is_empty() {
            continue;
        }
        if all > changed.len() {
            let place = match path.as_str() {
                "." => String::new(),
                path => format!(" in {path}"),
            };
            cut.push(format!("{all}{place}, the first {} kept", changed.len()));
        }
        files.insert(path.clone(), json!(changed));
    }
    let said = (!cut.is_empty()).then(|| format!("{FILES_LINE}{}", cut.join("; ")));
    (Value::Object(files), said)
}

/// Whether an entry has commits whose files were never read: a merge its repository had not
/// fetched when it was recorded.
fn lacks_files(commits: &Value, files: &Value) -> bool {
    commits.as_object().is_some_and(|c| !c.is_empty())
        && files.as_object().is_none_or(|f| f.is_empty())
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
    if let Some(known) = known.filter(|known| {
        known.commits == recorded.commits && !lacks_files(&known.commits, &known.files)
    }) {
        recorded.files = known.files;
        if let Some(line) = known.body.lines().find(|line| line.starts_with(FILES_LINE)) {
            recorded.body = format!("{}\n{line}", recorded.body);
        }
        return;
    }
    let Ok(project) = crate::projects::load_project(daemon, &recorded.project) else {
        return;
    };
    let commits = commits.clone();
    let Ok(runtime) = tokio::runtime::Handle::try_current() else {
        return;
    };
    let (files, said) = runtime.block_on(files_in(&project, &commits));
    recorded.files = files;
    if let Some(said) = said {
        recorded.body = format!("{}\n{said}", recorded.body);
    }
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

/// The bases read in one call, by repository folder and the branches looked for.
type Bases = HashMap<(std::path::PathBuf, Vec<String>), Option<(String, String)>>;

/// The branch a recorded pull request was merged into, as its body says it: read against first.
fn merged_into(entry: &Value) -> Option<String> {
    if entry["type"] != "pull" || entry["by"] != "flottille" {
        return None;
    }
    entry["body"]
        .as_str()?
        .lines()
        .find_map(|line| line.strip_prefix("Base: "))
        .map(|base| base.trim().to_owned())
        .filter(|base| !base.is_empty() && !base.starts_with('-'))
}

/// The stale mark of an entry as `memory.list` and `memory.show` give it: none for an entry with
/// no files and commits, of no project, or whose repositories git cannot read; else whether a
/// commit of the base after the entry's touched one of its files, per repository.
async fn stale_of(project: Option<&Project>, entry: &Value, bases: &mut Bases) -> Value {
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
        // A pull request's own base first, then the repository's rule.
        let mut rule: Vec<String> = merged_into(entry).into_iter().collect();
        for branch in &repository.base {
            if !rule.contains(branch) {
                rule.push(branch.clone());
            }
        }
        let key = (folder.clone(), rule);
        let based = match bases.get(&key) {
            Some(based) => based.clone(),
            None => {
                let based = base_of(&folder, &repository.remote, &key.1).await;
                bases.insert(key, based.clone());
                based
            }
        };
        let Some((base, tip)) = based else {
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

/// Gives each entry of `entries` its stale mark, each project's file and each base read once.
/// An entry whose commits' files were never read has them read now that its repository may have
/// fetched them, and kept.
pub(super) async fn mark_all(daemon: &Daemon, entries: &mut [Value]) {
    let mut projects: HashMap<String, Option<Project>> = HashMap::new();
    let mut bases = Bases::new();
    for entry in entries {
        let project = match entry["project"].as_str() {
            Some(name) => projects
                .entry(name.to_owned())
                .or_insert_with(|| crate::projects::load_project(daemon, name).ok())
                .as_ref(),
            None => None,
        };
        if let Some(project) = project
            && lacks_files(&entry["commits"], &entry["files"])
            && let (Some(id), Some(commits)) = (entry["id"].as_str(), entry["commits"].as_object())
        {
            let (files, said) = files_in(project, commits).await;
            if files.as_object().is_some_and(|f| !f.is_empty()) {
                let kept = daemon.write(|store| {
                    Ok((
                        store.memory_files_found(id, &files, said.as_deref())?,
                        None::<flottille_core::protocol::Event>,
                    ))
                });
                if let Ok(Some(body)) = kept {
                    entry["files"] = files;
                    entry["body"] = json!(body);
                }
            }
        }
        entry["stale"] = stale_of(project, entry, &mut bases).await;
    }
}
