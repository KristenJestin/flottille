//! The `workspace.*` methods: workspaces made of one worktree per repository, prepared in the
//! background by the project's setup, and removed safely (`docs/workspaces.md`,
//! `docs/protocol.md`).
//!
//! Git and the steps never run inside a store transaction nor on the daemon's thread: git and the
//! run steps are child processes awaited by tokio, copies and links run on the blocking pool.

use std::collections::BTreeMap;
use std::collections::{HashMap, HashSet, VecDeque};
use std::ffi::OsString;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use flottille_core::command::split_line;
use flottille_core::glob;
use flottille_core::project::{OnFailure, Project, RepositorySet, SetupStep, StepKind, valid_name};
use flottille_core::protocol::{
    WorkspaceCreate, WorkspaceList, WorkspaceName, WorkspaceRemove, WorkspaceRenameBranch,
};
use flottille_core::store::{Store, now_ms};
use flottille_core::variables::{self, Names};
use flottille_core::workspace::{
    Action, Base, Failure as StepFailure, Fetch, FetchOutcome, State, Step, StepState, Teardown,
    Workspace, Worktree,
};
use futures::StreamExt;
use serde_json::{Value, json};
use tokio::io::AsyncReadExt;
use tokio::sync::oneshot;

use crate::daemon::Daemon;
use crate::forge;
use crate::git::bundle::Snapshot;
use crate::git::held::{Held, Of};
use crate::git::{self, Class};
use crate::mcp::{Outcome, workspace_named};
use crate::place::Place;
use crate::projects::{self, Failure};
use crate::runs::{OUTPUT_KEPT, Output};
use crate::tree;

type Answer = Result<Value, Failure>;

/// The lines of a failure's output that are kept, and at most how many characters of them.
const FAILURE_LINES: usize = 40;
const FAILURE_CHARS: usize = 8000;
/// The lines of a step's output `workspace.step_output` gives at most.
const STEP_OUTPUT_LINES: usize = 1000;

/// A setup step running: what it wrote so far, bounded as a run's output is, and what that is
/// masked with (the environment it runs with).
#[derive(Default)]
pub struct StepLive {
    output: Mutex<Output>,
    env: Mutex<BTreeMap<OsString, OsString>>,
}

impl StepLive {
    fn push(&self, read: &[u8]) {
        self.output.lock().unwrap().push(read);
    }

    /// A line of its own after what was written: why the step ended, when it said nothing.
    fn note(&self, text: &str) {
        let mut output = self.output.lock().unwrap();
        if output.kept.last().is_some_and(|last| *last != b'\n') {
            output.push(b"\n");
        }
        output.push(text.as_bytes());
    }

    fn is_empty(&self) -> bool {
        self.output.lock().unwrap().kept.is_empty()
    }

    /// What it wrote, masked, and whether the start of it was cut.
    fn masked(&self) -> (String, bool) {
        let output = self.output.lock().unwrap();
        (
            output.masked(&self.env.lock().unwrap(), &[]),
            output.cut > 0,
        )
    }
}

/// Answers a `workspace.*` request.
pub async fn call(daemon: Arc<Daemon>, method: &str, params: Value) -> Answer {
    match method {
        "workspace.create" => create(daemon, serde_json::from_value(params)?).await,
        "workspace.list" => {
            let WorkspaceList { project, cursor } = match params {
                Value::Null => WorkspaceList::default(),
                params => serde_json::from_value(params)?,
            };
            crate::fits::named_place(cursor.as_deref())?;
            let workspaces = daemon.read(|store| store.workspaces(project.as_deref()))?;
            let page = crate::fits::page(
                workspaces,
                cursor.as_deref(),
                |workspace| crate::fits::named(&workspace.project, &workspace.name),
                |workspace| with_its_wait(&daemon, workspace.clone()).to_json(),
            );
            Ok(crate::fits::answer("workspaces", page))
        }
        "workspace.show" => show(&daemon, serde_json::from_value(params)?).await,
        "workspace.step_output" => step_output(&daemon, serde_json::from_value(params)?),
        "workspace.forge" => crate::forge::call(daemon, params).await,
        "workspace.ticket" => crate::tickets::call(daemon, params).await,
        "workspace.link_ticket" => crate::tickets::link(daemon, params).await,
        "workspace.rename_branch" => rename_branch(&daemon, serde_json::from_value(params)?).await,
        "workspace.prepare" => resume(daemon, serde_json::from_value(params)?, None).await,
        "workspace.remove" => remove(daemon, serde_json::from_value(params)?).await,
        method => Err(Failure::new(
            "unknown-method",
            format!("unknown method `{method}`"),
        )),
    }
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct StepName {
    project: String,
    name: String,
    position: u32,
}

/// `workspace.step_output`: one step of a workspace, where it ran and what it wrote so far or
/// wrote, masked, the last lines of it.
fn step_output(daemon: &Daemon, asked: StepName) -> Answer {
    let workspace = find(
        daemon,
        &WorkspaceName {
            project: asked.project,
            name: asked.name,
        },
    )?;
    let step = workspace
        .steps
        .iter()
        .find(|step| step.position == asked.position)
        .ok_or_else(|| {
            Failure::new(
                "not-found",
                format!(
                    "workspace {} has no step {}: its steps are 0 to {}",
                    workspace.name,
                    asked.position,
                    workspace.steps.len().saturating_sub(1)
                ),
            )
        })?;
    let live = daemon
        .step_outputs
        .lock()
        .unwrap()
        .get(&(workspace.id, step.position))
        .cloned();
    let (text, cut) = match live {
        Some(live) => live.masked(),
        None => {
            let text = daemon
                .read(|store| store.step_output(workspace.id, step.position))?
                .unwrap_or_default();
            let cut = text.len() >= OUTPUT_KEPT;
            (text, cut)
        }
    };
    let lines: Vec<&str> = text.lines().collect();
    let from = lines.len().saturating_sub(STEP_OUTPUT_LINES);
    let place = step.repository.clone().unwrap_or_else(|| ".".into());
    Ok(json!({
        "project": workspace.project,
        "workspace": workspace.name,
        "position": step.position,
        "repository": step.repository,
        "kind": kind_name(&step.action),
        "line": step.doing(),
        "folder": workspace.folder_of(&place),
        "state": step.state.as_str(),
        "started_at": step.started_at,
        "ended_at": step.ended_at,
        "output": lines[from..].join("\n"),
        "earlier": from > 0 || cut,
    }))
}

fn find(daemon: &Daemon, asked: &WorkspaceName) -> Result<Workspace, Failure> {
    daemon
        .read(|store| store.workspace(&asked.project, &asked.name))?
        .ok_or_else(|| {
            Failure::new(
                "not-found",
                format!(
                    "project {} has no workspace named {}",
                    asked.project, asked.name
                ),
            )
        })
}

/// What the folder `dir` is a copy of, for the daemon's own git (`git::held`): a workspace's
/// repository, or the place of a pull request's review, which is one of a project's; none for a
/// folder that is neither.
pub fn copy_of(daemon: &Daemon, dir: &Path) -> Result<Option<Held>, String> {
    let reviews = daemon.paths.reviews();
    let workspaces = daemon
        .read(|store| store.workspaces(None))
        .map_err(|error| error.to_string())?;
    let folders: Vec<&Path> = std::iter::once(reviews.as_path())
        .chain(
            workspaces
                .iter()
                .map(|workspace| workspace.folder.as_path()),
        )
        .collect();
    let Some((at, rest)) = folder_holding(&folders, dir) else {
        return Ok(None);
    };
    let checkouts = |folder: &Path, project: &Project| -> Vec<(PathBuf, PathBuf)> {
        project
            .repositories
            .iter()
            .map(|repository| {
                let checkout = main_checkout(folder, &repository.path);
                (folder.to_owned(), checkout)
            })
            .collect()
    };
    let Some(workspace) = at.checked_sub(1).map(|at| &workspaces[at]) else {
        return Ok(Some(Held {
            copy: rest.components().next().map(|name| reviews.join(name)),
            of: projects::all(daemon)
                .iter()
                .flat_map(|project| checkouts(&project.folder, project))
                .collect(),
            review: true,
        }));
    };
    let repository = workspace
        .repositories
        .iter()
        .filter(|repository| repository.path == "." || rest.starts_with(&repository.path))
        .max_by_key(|repository| depth(&repository.path));
    let Some(repository) = repository else {
        return Ok(Some(Held {
            copy: None,
            of: Vec::new(),
            review: false,
        }));
    };
    Ok(Some(Held {
        copy: Some(workspace.folder_of(&repository.path)),
        of: project_folders(daemon, workspace)
            .into_iter()
            .rev()
            .map(|folder| {
                let checkout = main_checkout(&folder, &repository.path);
                (folder, checkout)
            })
            .collect(),
        review: false,
    }))
}

/// Where the project was when the workspace was made, then where it is now if it was moved since.
fn project_folders(daemon: &Daemon, workspace: &Workspace) -> Vec<PathBuf> {
    let mut folders = vec![workspace.project_folder.clone()];
    if let Ok(project) = projects::load_project(daemon, &workspace.project)
        && project.folder != workspace.project_folder
    {
        folders.push(project.folder);
    }
    folders
}

/// The main checkout each repository of a workspace is a copy of.
#[derive(Clone)]
pub struct Checkouts {
    /// The folder of those that are not in `then`.
    folder: PathBuf,
    /// Those still where the project was when the workspace was made.
    then: BTreeMap<String, PathBuf>,
    /// The repositories no checkout says it made the copy of.
    unknown: Vec<String>,
}

impl Checkouts {
    /// All where `project` is now, nothing read.
    pub fn now(workspace: &Workspace, project: Option<&Project>) -> Checkouts {
        let folder = project.map_or(&workspace.project_folder, |project| &project.folder);
        Checkouts {
            folder: folder.clone(),
            then: BTreeMap::new(),
            unknown: Vec::new(),
        }
    }

    /// The checkout of the repository `place`, or, for `.`, the project's folder when the
    /// workspace does not take the root one.
    pub fn of(&self, place: &str) -> PathBuf {
        let then = self.then.get(place).cloned();
        then.unwrap_or_else(|| main_checkout(&self.folder, place))
    }

    /// The project's folder that checkout is in: the one asked when it is read.
    fn project<'a>(&'a self, workspace: &'a Workspace, place: &str) -> &'a Path {
        match self.then.contains_key(place) {
            true => &workspace.project_folder,
            false => &self.folder,
        }
    }
}

/// The checkouts the workspace's copies are of, each repository on its own: where `project` is
/// now, unless the copy is still of the one where the project was then (it was given another
/// clone). The older folder may be on a disk that is gone: no answer is the folder of now.
pub async fn checkouts(workspace: &Workspace, project: Option<&Project>) -> Checkouts {
    let mut found = Checkouts::now(workspace, project);
    let then = &workspace.project_folder;
    if found.folder == *then {
        return found;
    }
    for Worktree { path, .. } in &workspace.repositories {
        let (copy, before) = (workspace.folder_of(path), main_checkout(then, path));
        let now = main_checkout(&found.folder, path);
        match git::held::made_by(&copy, (&found.folder, &now), (then, &before)).await {
            Of::Now => {}
            Of::Then => {
                found.then.insert(path.clone(), before);
            }
            Of::Unknown => found.unknown.push(path.clone()),
        }
    }
    if found.then.len() == workspace.repositories.len() {
        found.folder = then.clone();
    }
    found
}

/// `checkouts`, of the project as its file says it now.
pub(crate) async fn checkouts_now(daemon: &Daemon, workspace: &Workspace) -> Checkouts {
    let project = projects::load_project(daemon, &workspace.project).ok();
    checkouts(workspace, project.as_ref()).await
}

/// Which of `folders` holds `dir`, the deepest, and the path of `dir` in it. As they are written
/// first; then by where their links lead, of `dir` and of the folders that bear a name on its way
/// alone: another may be on a disk that no longer answers, which is no matter of `dir`'s.
fn folder_holding(folders: &[&Path], dir: &Path) -> Option<(usize, PathBuf)> {
    let deepest = |dir: &Path, real: &dyn Fn(&Path) -> Option<PathBuf>| {
        folders
            .iter()
            .enumerate()
            .filter_map(|(at, folder)| {
                let folder = real(folder)?;
                let rest = dir.strip_prefix(&folder).ok()?.to_owned();
                Some((folder.components().count(), at, rest))
            })
            .max_by_key(|(depth, ..)| *depth)
            .map(|(_, at, rest)| (at, rest))
    };
    let written = |folder: &Path| Some(folder.to_owned());
    if let Some(found) = deepest(dir, &written) {
        return Some(found);
    }
    let led = dir.canonicalize().ok()?;
    let named = |folder: &Path| {
        let name = folder.file_name()?;
        if !led.components().any(|part| part.as_os_str() == name) {
            return None;
        }
        crate::test_time::may_hang(folder);
        folder.canonicalize().ok()
    };
    deepest(&led, &written).or_else(|| deepest(&led, &named))
}

/// `workspace`, saying whether its removal waits for its disk.
fn with_its_wait(daemon: &Daemon, workspace: Workspace) -> Workspace {
    Workspace {
        waits_for_disk: waits(daemon, workspace.id),
        ..workspace
    }
}

/// `workspace.show`: the workspace, and for each of its repositories the lines changed, the
/// branch its worktree is on, its commits ahead of its base and its files not committed.
async fn show(daemon: &Daemon, asked: WorkspaceName) -> Answer {
    let (workspace, _) = follow(daemon, find(daemon, &asked)?).await;
    let checkouts = checkouts_now(daemon, &workspace).await;
    let folders = project_folders(daemon, &workspace);
    // One that does not answer is read as one not made, as git there is.
    let made = made_of(&workspace).await.unwrap_or_default();
    let mut shown = with_its_wait(daemon, workspace.clone()).to_json();
    // A few repositories read at once, each with its git calls together: a workspace of several
    // waits for its slowest, and one of twenty does not start eighty gits.
    let mut read = Vec::new();
    for worktree in &workspace.repositories {
        read.push(repository_read(
            &workspace, worktree, &checkouts, &folders, &made,
        ));
    }
    let read: Vec<Value> = futures::stream::iter(read)
        .buffered(READ_AT_ONCE)
        .collect()
        .await;
    if let Some(repositories) = shown["repositories"].as_array_mut() {
        for (repository, read) in repositories.iter_mut().zip(read) {
            if let (Value::Object(repository), Value::Object(read)) = (repository, read) {
                repository.extend(read);
            }
        }
    }
    let ready_at = match shown["state"] == "ready" {
        true => daemon.read(|store| store.workspace_ready_at(workspace.id))?,
        false => None,
    };
    shown["ready_at"] = ready_at.map_or(Value::Null, Value::from);
    // From the request to its readiness, both read off the wall clock: a monotonic clock would not
    // span a restart of the daemon, and a preparation resumed after a failure counts the wait.
    shown["total_ms"] = ready_at.map_or(Value::Null, |at| {
        at.saturating_sub(workspace.created_at).into()
    });
    Ok(shown)
}

/// What `workspace.show` says of one repository: its lines changed, its branch, its commits ahead
/// of its base and its files not committed, its git calls run together.
async fn repository_read(
    workspace: &Workspace,
    worktree: &Worktree,
    checkouts: &Checkouts,
    folders: &[PathBuf],
    made: &[PathBuf],
) -> Value {
    let folder = workspace.folder_of(&worktree.path);
    // Read only where the worktree is made: git would answer for the one around it.
    let made = made.contains(&folder);
    let setup = match made {
        true => copied_by_setup(workspace, &worktree.path, checkouts).await,
        false => HashSet::new(),
    };
    let read = async |args: &[&str]| match made {
        true => git::output(&folder, args, Class::Read).await.ok(),
        false => None,
    };
    let since = format!("{}..HEAD", worktree.base.commit);
    let ahead = ["rev-list", "--count", "--end-of-options", &since];
    // Without the index's refresh: `status` would write it, as `diff` would.
    let status = [
        "--no-optional-locks",
        "status",
        "--porcelain=v1",
        "-z",
        "--untracked-files=all",
    ];
    let (changes, branch, ahead, status) = futures::join!(
        changes(&folder, &worktree.base.commit, &setup),
        read(&["symbolic-ref", "--quiet", "--short", "HEAD"]),
        read(&ahead),
        read(&status),
    );
    let uncommitted = match status {
        Some(status) => {
            let (of, folders) = (workspace.clone(), folders.to_vec());
            let count = move || uncommitted(&of, &folders, &folder, &status, &setup);
            git::held::read_in(&workspace.folder, Class::Work, count)
                .await
                .ok()
        }
        None => None,
    };
    json!({
        "changes": changes,
        "branch": branch.map(|branch| branch.trim().to_owned()),
        "ahead": ahead.and_then(|count| count.trim().parse::<u64>().ok()),
        "uncommitted": uncommitted,
    })
}

/// How many files of a worktree's `git status` hold work: the links Flottille made, the files
/// its setup copied and the worktrees standing inside this one are not work.
fn uncommitted(
    workspace: &Workspace,
    folders: &[PathBuf],
    folder: &Path,
    status: &str,
    setup: &HashSet<PathBuf>,
) -> usize {
    let mut entries = status.split('\0').filter(|entry| !entry.is_empty());
    let mut count = 0;
    while let Some(entry) = entries.next() {
        let (code, path) = entry.split_at(3.min(entry.len()));
        // A rename or a copy names where it came from next.
        if code.starts_with(['R', 'C']) {
            entries.next();
        }
        let file = folder.join(path).components().collect::<PathBuf>();
        let ours = code == "?? "
            && (made_link(folders, &file)
                || setup.contains(&file)
                || workspace
                    .repositories
                    .iter()
                    .any(|r| workspace.folder_of(&r.path) == file));
        count += usize::from(!ours);
    }
    count
}

/// The files the setup's `copy` steps wrote in the worktree of `place` that are as they were
/// copied: what the setup put there is not the user's work, but a copy that was edited since is.
async fn copied_by_setup(
    workspace: &Workspace,
    place: &str,
    checkouts: &Checkouts,
) -> HashSet<PathBuf> {
    let copies: Vec<Vec<String>> = workspace
        .steps
        .iter()
        .filter(|step| step.state == StepState::Done)
        .filter(|step| step.repository.as_deref().unwrap_or(".") == place)
        .filter_map(|step| match &step.action {
            Action::Copy { globs } => Some(globs.clone()),
            _ => None,
        })
        .collect();
    if copies.is_empty() {
        return HashSet::new();
    }
    let source = checkouts.of(place);
    let target = workspace.folder_of(place);
    // Each folder on its own: one that does not answer is not said of the other.
    let project = checkouts.project(workspace, place);
    let copied = git::held::read_in(project, Class::Work, move || {
        let mut copied: Vec<(PathBuf, String)> = Vec::new();
        for globs in copies {
            for relative in copy_sources(&source, &globs).unwrap_or_default() {
                if let Some(content) = small_content(&source.join(&relative)) {
                    copied.push((relative, content));
                }
            }
        }
        copied
    });
    let Ok(copied) = copied.await else {
        return HashSet::new();
    };
    git::held::read_in(&workspace.folder, Class::Work, move || {
        copied
            .into_iter()
            .map(|(relative, content)| (target.join(relative), content))
            .filter(|(to, content)| small_content(to).as_ref() == Some(content))
            .map(|(to, _)| to.components().collect())
            .collect()
    })
    .await
    .unwrap_or_default()
}

/// The hash of what a regular file, not a link, holds (at most [`COUNTED_FILE`]).
fn small_content(path: &Path) -> Option<String> {
    let metadata = std::fs::symlink_metadata(path).ok()?;
    if !metadata.is_file() || metadata.len() > COUNTED_FILE {
        return None;
    }
    Some(crate::files::sha256(&std::fs::read(path).ok()?))
}

/// A new file larger than this is not read to count its lines.
const COUNTED_FILE: u64 = 8 * 1024 * 1024;
/// How many repositories `workspace.show` reads at once at most.
const READ_AT_ONCE: usize = 4;
/// How many new files, and how many of their bytes, are read at most: past them the count stops
/// and says so (`capped`), rather than reading a dependency folder git does not ignore.
const COUNTED_FILES: usize = 1000;
const COUNTED_BYTES: u64 = 16 * 1024 * 1024;

/// The lines added and removed in a worktree since its base commit: what its branch committed,
/// what is changed and not committed, and the new files git does not ignore but those the setup
/// copied. A binary file counts no line. `None` when git cannot read the worktree (it is not made
/// yet, or gone).
async fn changes(folder: &Path, base: &str, setup: &HashSet<PathBuf>) -> Option<Value> {
    // `diff-index`, not `diff`: `diff` refreshes the index and writes it, under the feet of an
    // agent's own `git add` or `commit` in the same worktree.
    let diff = git::run(
        folder,
        &[
            "diff-index",
            "--numstat",
            "--no-ext-diff",
            "--no-textconv",
            base,
            "--",
        ],
        Class::Read,
    )
    .await
    .ok()
    .filter(|output| output.success)?;
    let (mut added, mut removed) = (0u64, 0u64);
    for line in diff.stdout.lines() {
        let mut counts = line.split('\t');
        // A binary file is `-\t-\t<path>`: no line to count.
        if let (Some(Ok(plus)), Some(Ok(minus))) = (
            counts.next().map(str::parse::<u64>),
            counts.next().map(str::parse::<u64>),
        ) {
            added += plus;
            removed += minus;
        }
    }
    let new = git::run(
        folder,
        &["ls-files", "--others", "--exclude-standard", "-z"],
        Class::Read,
    )
    .await
    .ok()
    .filter(|output| output.success)?;
    let (mut files, mut bytes, mut capped) = (0usize, 0u64, false);
    for path in new.stdout.split('\0').filter(|path| !path.is_empty()) {
        if setup.contains(&folder.join(path).components().collect::<PathBuf>()) {
            continue;
        }
        if files == COUNTED_FILES {
            capped = true;
            break;
        }
        files += 1;
        let Some(text) = new_file(&folder.join(path)).await else {
            continue;
        };
        if bytes + text.len() as u64 > COUNTED_BYTES {
            capped = true;
            break;
        }
        bytes += text.len() as u64;
        if text.contains(&0) {
            continue;
        }
        let breaks = text.iter().filter(|&&byte| byte == b'\n').count() as u64;
        added += breaks + u64::from(text.last().is_some_and(|&last| last != b'\n'));
    }
    Some(json!({"added": added, "removed": removed, "capped": capped}))
}

/// A new file's bytes, when it is a regular file of at most [`COUNTED_FILE`]. Opened once,
/// never through a link (it may lead out of the worktree) and without waiting on a pipe; what is
/// read is what was opened, checked after opening, so a file swapped for a link meanwhile is not
/// followed.
async fn new_file(path: &Path) -> Option<Vec<u8>> {
    let mut file = tokio::fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)
        .await
        .ok()?;
    let metadata = file.metadata().await.ok()?;
    if !metadata.is_file() || metadata.len() > COUNTED_FILE {
        return None;
    }
    let mut text = Vec::with_capacity(metadata.len() as usize);
    (&mut file)
        .take(COUNTED_FILE + 1)
        .read_to_end(&mut text)
        .await
        .ok()?;
    (text.len() as u64 <= COUNTED_FILE).then_some(text)
}

/// What every event of a workspace starts with.
fn about(workspace: &Workspace) -> serde_json::Map<String, Value> {
    let mut data = serde_json::Map::new();
    data.insert("project".into(), workspace.project.clone().into());
    data.insert("workspace".into(), workspace.name.clone().into());
    data
}

fn with(mut data: serde_json::Map<String, Value>, more: Value) -> Value {
    if let Value::Object(more) = more {
        data.extend(more);
    }
    Value::Object(data)
}

// The branch git says.

/// Where a repository's worktree is now.
#[derive(Clone, Debug, PartialEq)]
pub enum Head {
    Branch(String),
    /// Detached, at this short hash.
    Detached(String),
    /// Its worktree is not made, or git could not say.
    Unknown,
}

impl Head {
    /// The branch its worktree is on, the workspace's recorded one where it is on none.
    pub fn branch_or<'a>(&'a self, recorded: &'a str) -> &'a str {
        match self {
            Head::Branch(branch) => branch,
            _ => recorded,
        }
    }
}

/// The folders of the workspace's repositories whose worktree is made, in its order.
fn copies_made(workspace: &Workspace) -> Vec<PathBuf> {
    workspace
        .repositories
        .iter()
        .map(|worktree| workspace.folder_of(&worktree.path))
        .filter(|dir| std::fs::symlink_metadata(dir.join(".git")).is_ok())
        .collect()
}

/// [`copies_made`], off the runtime's thread: an error when the workspace's folder does not answer.
async fn made_of(workspace: &Workspace) -> Result<Vec<PathBuf>, String> {
    let of = workspace.clone();
    git::held::read_in(&workspace.folder, Class::Read, move || copies_made(&of)).await
}

/// Where each repository's worktree is now (`git symbolic-ref`), in the workspace's order.
pub async fn heads(workspace: &Workspace) -> Vec<Head> {
    let made = made_of(workspace).await.unwrap_or_default();
    let mut heads = Vec::new();
    for worktree in &workspace.repositories {
        let folder = workspace.folder_of(&worktree.path);
        // Read only where the worktree is made: git would answer for the one around it.
        if !made.contains(&folder) {
            heads.push(Head::Unknown);
            continue;
        }
        let symbolic = ["symbolic-ref", "--quiet", "--short", "HEAD"];
        let head = match git::run(&folder, &symbolic, Class::Read).await {
            Ok(on) if on.success => Head::Branch(on.stdout.trim().to_owned()),
            Ok(_) => {
                match git::output(&folder, &["rev-parse", "--short", "HEAD"], Class::Read).await {
                    Ok(hash) => Head::Detached(hash.trim().to_owned()),
                    Err(_) => Head::Unknown,
                }
            }
            Err(_) => Head::Unknown,
        };
        heads.push(head);
    }
    heads
}

/// The workspace as git says it now, with where each repository's worktree is: when every
/// worktree made is on one branch other than the recorded one (a `git switch` in it), the record
/// takes that branch and `workspace.changed` says so. Repositories on different branches leave
/// the record as it is; each is then read and written for its own.
pub async fn follow(daemon: &Daemon, mut workspace: Workspace) -> (Workspace, Vec<Head>) {
    let heads = heads(&workspace).await;
    let mut made = heads.iter().filter(|head| **head != Head::Unknown);
    let first = made.next();
    if let Some(first @ Head::Branch(branch)) = first
        && *branch != workspace.branch
        && made.all(|head| head == first)
    {
        let event = with(
            about(&workspace),
            json!({"branch": branch, "was": workspace.branch}),
        );
        let written = daemon.write(|store| {
            let event =
                store.set_workspace_branch(workspace.id, branch, ("workspace.changed", event))?;
            Ok(((), event))
        });
        match written {
            Ok(()) => workspace.branch = branch.clone(),
            Err(error) => eprintln!("flottille daemon: workspace.changed: {error}"),
        }
    }
    (workspace, heads)
}

/// Each repository's branch: the one its worktree is on now, the recorded one where it is on
/// none.
pub fn branches(workspace: &Workspace, heads: &[Head]) -> Vec<String> {
    heads
        .iter()
        .map(|head| head.branch_or(&workspace.branch).to_owned())
        .collect()
}

// Renaming the branch.

/// What renaming a workspace's branch would do: the repositories to do it in, each with its
/// worktree and the branch it is on now.
pub struct Renaming {
    workspace: Workspace,
    branch: String,
    repositories: Vec<(String, PathBuf, String)>,
}

impl Renaming {
    /// In words, as the judge and the user's card say it.
    pub fn says(&self) -> String {
        let paths: Vec<&str> = self.repositories.iter().map(|r| r.0.as_str()).collect();
        let was = self.repositories.first().map_or("", |r| r.2.as_str());
        format!(
            "Rename the branch of the workspace {} from {was} to {} in {}",
            self.workspace.name,
            self.branch,
            paths.join(", ")
        )
    }
}

/// Checks a rename of the branch of `name`, in `repository` or in each of its repositories, to
/// `branch`, and refuses it, saying why, when it would lose or strand anything: nothing is
/// renamed unless every repository can be.
pub async fn renaming(daemon: &Daemon, asked: &WorkspaceRenameBranch) -> Result<Renaming, Failure> {
    let workspace = find(
        daemon,
        &WorkspaceName {
            project: asked.project.clone(),
            name: asked.name.clone(),
        },
    )?;
    if daemon.preparing.lock().unwrap().contains(&workspace.id) {
        return Err(held(daemon, &workspace));
    }
    if let Some(path) = &asked.repository
        && !workspace.repositories.iter().any(|w| &w.path == path)
    {
        return Err(Failure::refused(format!(
            "{path} is not a repository of the workspace {}: its repositories are {}",
            workspace.name,
            workspace
                .repositories
                .iter()
                .map(|w| w.path.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        )));
    }
    check_branch(&workspace.folder, &asked.branch).await?;
    let project = projects::load_project(daemon, &workspace.project)?;
    if let Some(why) = project.branch_refusal(&asked.branch) {
        return Err(Failure::refused(format!("{why}: choose one that does")));
    }
    let heads = heads(&workspace).await;
    let checkouts = checkouts(&workspace, Some(&project)).await;
    let read = forge_read(daemon, &workspace, &checkouts).await;
    let mut repositories = Vec::new();
    for (worktree, head) in workspace.repositories.iter().zip(&heads) {
        if asked
            .repository
            .as_ref()
            .is_some_and(|p| *p != worktree.path)
        {
            continue;
        }
        let path = &worktree.path;
        let Head::Branch(branch) = head else {
            return Err(Failure::refused(format!(
                "{path} is on no branch: switch it to a branch first"
            )));
        };
        if *branch == asked.branch {
            return Err(Failure::refused(format!(
                "{path} is on the branch {branch} already"
            )));
        }
        if worktree.resumed {
            return Err(Failure::refused(format!(
                "the branch {branch} was the user's before the workspace in {path}, which \
                 resumed it: only a branch the workspace started is renamed"
            )));
        }
        let folder = workspace.folder_of(path);
        if let Some(pull) = read
            .repositories
            .iter()
            .find(|r| r.path == *path)
            .and_then(|r| r.pull.as_ref())
        {
            return Err(Failure::refused(format!(
                "the branch {branch} has the pull request #{} in {path}: renaming it would leave \
                 the pull request on the old name",
                pull.number
            )));
        }
        if let Some(remote) = pushed_to(&folder, branch).await {
            return Err(Failure::refused(format!(
                "the branch {branch} is on {remote} in {path}: renaming it would leave the \
                 remote one behind"
            )));
        }
        let main = checkouts.of(path);
        if let Some(elsewhere) = checked_out_in(&main, &asked.branch).await? {
            return Err(Failure::refused(format!(
                "the branch {} is checked out in {elsewhere} for {path}: switch that checkout \
                 to another branch, or choose another name",
                asked.branch
            )));
        }
        if commit_of(&main, &format!("refs/heads/{}", asked.branch))
            .await?
            .is_some()
        {
            return Err(Failure::refused(format!(
                "the branch {} already exists in {path}: choose another name",
                asked.branch
            )));
        }
        repositories.push((path.clone(), folder, branch.clone()));
    }
    Ok(Renaming {
        workspace,
        branch: asked.branch.clone(),
        repositories,
    })
}

/// The remote of the repository at `folder` that has `branch`: its tracking ref as last fetched,
/// or what it lists now (a remote that cannot be listed is taken for not having it).
async fn pushed_to(folder: &Path, branch: &str) -> Option<String> {
    let remotes = git::output(folder, &["remote"], Class::Read).await.ok()?;
    for remote in remotes.lines() {
        let tracking = format!("refs/remotes/{remote}/{branch}");
        let known = ["show-ref", "--verify", "--quiet", &tracking];
        if git::run(folder, &known, Class::Read)
            .await
            .is_ok_and(|shown| shown.success)
        {
            return Some(remote.to_owned());
        }
        let head = format!("refs/heads/{branch}");
        let listed = ["--heads", "--end-of-options", remote, &head];
        if git::output_remote(folder, remote, "ls-remote", &listed, Class::Read)
            .await
            .is_ok_and(|listed| !listed.trim().is_empty())
        {
            return Some(remote.to_owned());
        }
    }
    None
}

/// `workspace.rename_branch`: renames the workspace's branch where it can be, then the record
/// follows the worktrees (`follow`, and its `workspace.changed`).
async fn rename_branch(daemon: &Daemon, asked: WorkspaceRenameBranch) -> Answer {
    let renaming = renaming(daemon, &asked).await?;
    let mut done: Vec<&(String, PathBuf, String)> = Vec::new();
    for repository in &renaming.repositories {
        let (_, folder, was) = repository;
        let rename = ["branch", "-m", "--end-of-options", was, &renaming.branch];
        if let Err(error) = git::output(folder, &rename, Class::Work).await {
            // Back to where it was: a rename is all of its repositories or none.
            for (_, folder, was) in done {
                let back = ["branch", "-m", "--end-of-options", &renaming.branch, was];
                let _ = git::output(folder, &back, Class::Work).await;
            }
            return Err(Failure::refused(format!(
                "git could not rename the branch in {}: {error}",
                repository.0
            )));
        }
        done.push(repository);
    }
    let (workspace, _) = follow(daemon, renaming.workspace).await;
    let mut answer = workspace.to_json();
    answer["renamed"] = json!(
        renaming
            .repositories
            .iter()
            .map(|r| &r.0)
            .collect::<Vec<_>>()
    );
    Ok(answer)
}

/// The base of `repository` in the workspace moves from `from` to `to`, because the forge said
/// where its pull request goes (`why`, in the words of the line that tells it): the record takes
/// it, `workspace.base_changed` says so, and the sessions of the workspace are told, which is also
/// the line in their history. `from` is the base the decision was made on: when the record holds
/// another by the time it is written (another move in between), it is left and the sentence says
/// so. The sentence said, or none when the base was `to` already or could not be recorded. Never
/// called from what an agent or a remote says without the forge confirming.
pub fn move_base(
    daemon: &Arc<Daemon>,
    workspace: &Workspace,
    repository: &str,
    (from, to): (&str, &str),
    why: &str,
) -> Option<String> {
    // Read, compared and written in one transaction: a rename or another move in between is not
    // undone.
    let written = daemon.write(|store| {
        let Some(fresh) = store.workspace(&workspace.project, &workspace.name)? else {
            return Ok((BaseWrite::Nothing, None));
        };
        let mut repositories = fresh.repositories.clone();
        let Some(worktree) = repositories.iter_mut().find(|w| w.path == repository) else {
            return Ok((BaseWrite::Nothing, None));
        };
        if worktree.base.branch == to {
            return Ok((BaseWrite::Nothing, None));
        }
        if worktree.base.branch != from {
            return Ok((BaseWrite::Meanwhile(worktree.base.branch.clone()), None));
        }
        let was = std::mem::replace(&mut worktree.base.branch, to.to_owned());
        // The tracking ref a review compares against follows the branch; a commit it started from
        // is where it started, whatever its base is now.
        if worktree.base.reference.starts_with("refs/remotes/") {
            worktree.base.reference = format!("refs/remotes/{}/{to}", worktree.base.remote);
        }
        worktree.base.note = Some(format!("moved from {was}: {why}"));
        let event = with(
            about(&fresh),
            json!({"repository": repository, "base": to, "was": was, "why": why}),
        );
        let event = store.set_workspace_repositories(
            fresh.id,
            &repositories,
            ("workspace.base_changed", event),
        )?;
        Ok((BaseWrite::Moved(was), Some(event)))
    });
    let was = match written {
        Ok(BaseWrite::Moved(was)) => was,
        Ok(BaseWrite::Meanwhile(now)) => {
            return Some(format!(
                "The base of {repository} in the workspace {} is {now}, moved meanwhile: it was \
                 not moved from {from} to {to}.",
                workspace.name
            ));
        }
        Ok(BaseWrite::Nothing) => return None,
        Err(error) => {
            eprintln!("flottille daemon: workspace.base_changed: {error}");
            return None;
        }
    };
    let said = format!(
        "The base of {repository} in the workspace {} moved from {was} to {to}: {why}. Its pull \
         requests go into {to} now.",
        workspace.name
    );
    let sessions = daemon.read(|store| store.live_agents()).unwrap_or_default();
    for agent in sessions.iter().filter(|agent| {
        agent.parent_here().is_none()
            && agent.project == workspace.project
            && agent.workspace.as_deref() == Some(workspace.name.as_str())
    }) {
        crate::deliveries::deliver(
            daemon,
            &agent.id,
            "workspace-base",
            None,
            &said,
            flottille_core::approval::BETWEEN_TURNS,
        );
    }
    Some(said)
}

/// What `move_base` found when it wrote.
enum BaseWrite {
    Nothing,
    Moved(String),
    /// The base was not the one the decision was made on: the one it is.
    Meanwhile(String),
}

// Creation.

async fn create(daemon: Arc<Daemon>, asked: WorkspaceCreate) -> Answer {
    create_from(daemon, asked, None, BTreeMap::new(), None).await
}

/// `workspace.create` for an agent's call, its services held to what was `read` of them (the
/// `pin` of its card).
pub async fn create_as_read(daemon: Arc<Daemon>, params: Value, read: &[String]) -> Answer {
    create_started(daemon, params, BTreeMap::new(), read).await
}

/// [`create_as_read`] for the session an agent launches, the repositories of `brought` started from
/// the place that snapshot was taken of, its uncommitted work laid on them.
pub async fn create_started(
    daemon: Arc<Daemon>,
    params: Value,
    brought: BTreeMap<String, Snapshot>,
    read: &[String],
) -> Answer {
    let asked = serde_json::from_value(params)?;
    create_from(daemon, asked, None, brought, of_card(read)).await
}

/// `workspace.prepare`, likewise.
pub async fn prepare_as_read(daemon: Arc<Daemon>, params: Value, read: &[String]) -> Answer {
    resume(daemon, serde_json::from_value(params)?, of_card(read)).await
}

/// What the card of a call held it to: none for a call nobody read (allowed at once, or in Full).
fn of_card(read: &[String]) -> Option<&[String]> {
    (!read.is_empty()).then_some(read)
}

/// What another machine sent a new workspace is made of (`docs/remote.md`, "What travels"): for
/// each repository, by its path, the commit the sender's branch was on, its base here, and the
/// sender's uncommitted work, laid on it.
pub struct Travelled {
    /// The machine it came from, as the base's note says it.
    pub from: String,
    pub repositories: BTreeMap<String, (String, String)>,
    /// The branch each started from there, when its launch says it: its base here.
    pub bases: BTreeMap<String, String>,
    /// Whether its setup comes with it: only for a launch this machine's gate judged, which runs
    /// it only once the launch is allowed (`launches::holds`).
    pub setup: bool,
}

/// `workspace.create`, or the workspace made of what another machine sent: on the branch asked,
/// which its caller found free, started at the sender's commits, and never fetched. Of the services
/// its setup starts, only those as they were `read` are started later (`services::held`); as they
/// are now for the user's own (`None`).
pub async fn create_from(
    daemon: Arc<Daemon>,
    asked: WorkspaceCreate,
    travelled: Option<Travelled>,
    brought: BTreeMap<String, Snapshot>,
    read: Option<&[String]>,
) -> Answer {
    // The request's own time: the fetches below are part of what the workspace took to be ready.
    let requested_at = now_ms();
    let project = projects::load_project(&daemon, &asked.project)?;
    projects::refuse_removing(&daemon, &project.name)?;
    if !valid_name(&asked.name) {
        return Err(Failure::refused(format!(
            "{} is not a name for a workspace: use 1 to 64 letters, digits, dots, dashes or \
             underscores, starting with a letter or a digit",
            asked.name
        )));
    }
    if let Some(why) = flottille_core::workspace::reserved(&asked.name) {
        return Err(Failure::refused(why));
    }
    let chosen = chosen_setup(&project, asked.steps.as_deref())?;
    // Taken with the project, before any wait: what is held to is what was read of both.
    let services = setup_services(&daemon, &project, read);
    let taken = taken_repositories(&project, asked.repositories.as_deref())?;
    if let Some(other) = asked.bases.keys().find(|path| !taken.contains(path)) {
        return Err(Failure::refused(format!(
            "a base is chosen for {other}, which the workspace does not take"
        )));
    }
    let ticket = asked
        .ticket
        .as_deref()
        .map(|text| crate::tickets::accepted(&project, text).map(|key| key.text()))
        .transpose()
        .map_err(Failure::refused)?;
    let named = asked.branch.is_some();
    let branch = asked
        .branch
        .unwrap_or_else(|| project.default_branch(&asked.name));
    check_branch(&main_checkout(&project.folder, &taken[0]), &branch).await?;
    // The default name is never resumed: outside the format, it is refused before any fetch.
    let outside_format = || {
        project
            .branch_refusal(&branch)
            .map(|why| Failure::refused(format!("{why}: give a branch that does")))
    };
    if !named && let Some(refusal) = outside_format() {
        return Err(refusal);
    }
    // A branch named that no repository has, nor its remote, would be started everywhere: refused
    // before anything is fetched.
    // A branch that came from another machine is the sender's name for it, whatever the format.
    if named
        && travelled.is_none()
        && let Some(refusal) = outside_format()
    {
        let mut anywhere = false;
        for path in &taken {
            let remote = project
                .repositories
                .iter()
                .find(|r| &r.path == path)
                .map_or("origin", |r| r.remote.as_str());
            let main = main_checkout(&project.folder, path);
            if exists_somewhere(&main, remote, &branch, asked.offline).await {
                anywhere = true;
                break;
            }
        }
        if !anywhere {
            return Err(refusal);
        }
    }
    let folder = project.workspaces_root.join(&asked.name);
    if daemon
        .read(|store| store.workspace(&project.name, &asked.name))?
        .is_some()
    {
        return Err(Failure::refused(format!(
            "project {} already has a workspace named {}",
            project.name, asked.name
        )));
    }
    // A root the daemon cannot make, or write in, fails here with its reason, before any fetch or
    // record: the session that asked says it, and nothing half made is left to resume.
    let (root, at) = (project.workspaces_root.clone(), folder.clone());
    let free = move || match std::fs::symlink_metadata(&at) {
        Ok(_) => Err(format!(
            "{} already exists: remove it or choose another name",
            at.display()
        )),
        Err(_) => crate::workspaces_folder::usable(&root),
    };
    git::held::read_in(&project.workspaces_root, Class::Read, free)
        .await
        .and_then(|free| free)
        .map_err(Failure::refused)?;

    let mut repositories = Vec::new();
    for path in &taken {
        let repository = project
            .repositories
            .iter()
            .find(|r| &r.path == path)
            .expect("a repository taken is one of the project's");
        let main = main_checkout(&project.folder, path);
        if let Some(travelled) = &travelled {
            let (tip, snapshot) = travelled.repositories.get(path).ok_or_else(|| {
                Failure::refused(format!("nothing of {path} came from {}", travelled.from))
            })?;
            repositories.push(Worktree {
                path: path.clone(),
                base: Base {
                    branch: travelled.bases.get(path).unwrap_or(&branch).clone(),
                    remote: repository.remote.clone(),
                    reference: tip.clone(),
                    commit: tip.clone(),
                    fetched_now: false,
                    fetched_at: None,
                    note: Some(format!("started from what {} sent", travelled.from)),
                    fetch: None,
                },
                resumed: false,
                resumed_branch: None,
                laid: Some(snapshot.clone()),
                brought: None,
            });
            continue;
        }
        if let Some(snapshot) = brought.get(path) {
            refuse_taken(&main, path, &branch, named).await?;
            let there = match named {
                true => tip_of(&main, &repository.remote, &branch).await?,
                false => None,
            };
            if there.is_some() {
                return Err(Failure::refused(there_already(&branch, path)));
            }
            repositories.push(Worktree {
                path: path.clone(),
                base: Base {
                    branch: snapshot.branch.clone(),
                    remote: repository.remote.clone(),
                    reference: format!("refs/heads/{}", snapshot.branch),
                    commit: snapshot.head.clone(),
                    fetched_now: false,
                    fetched_at: None,
                    note: None,
                    fetch: None,
                },
                resumed: false,
                resumed_branch: None,
                laid: None,
                brought: Some(snapshot.commit.clone()),
            });
            continue;
        }
        let chosen = asked.bases.get(path).map(String::as_str);
        let base = base_of(&main, repository, chosen, asked.offline).await?;
        let local = commit_of(&main, &format!("refs/heads/{branch}"))
            .await?
            .is_some();
        refuse_checked_out(&main, path, &branch).await?;
        refuse_taken(&main, path, &branch, named).await?;
        let resumed = named
            && (local || on_remote(&main, &repository.remote, &branch, asked.offline).await?);
        repositories.push(Worktree {
            path: path.clone(),
            base,
            resumed,
            resumed_branch: resumed.then(|| branch.clone()),
            laid: None,
            brought: None,
        });
    }
    // A branch resumed everywhere was named before the format: it is taken as it is.
    if travelled.is_none()
        && repositories.iter().any(|worktree| !worktree.resumed)
        && let Some(refusal) = outside_format()
    {
        return Err(refusal);
    }

    // Another machine's code runs nothing here but as part of a launch this machine's gate
    // judged, which brings its setup: its worktrees alone otherwise.
    let mut steps = snapshot(&project, &taken, &chosen);
    hold_services(&mut steps, &services);
    let mut teardown = teardown_snapshot(&project, &taken);
    if travelled.as_ref().is_some_and(|travelled| !travelled.setup) {
        steps.retain(|step| matches!(step.action, Action::Worktree));
        teardown.clear();
    }
    let workspace = Workspace {
        id: 0,
        project: project.name.clone(),
        name: asked.name.clone(),
        branch,
        folder,
        project_folder: project.folder.clone(),
        created_at: requested_at,
        variables: project.variables.clone(),
        steps,
        teardown,
        repositories,
        ticket,
        waits_for_disk: false,
    };
    let event = with(
        about(&workspace),
        json!({
            "branch": workspace.branch,
            "folder": workspace.folder,
            "repositories": workspace.repositories,
        }),
    );
    // Looked at again: the folders and the remotes took their time, and it may have gone meanwhile.
    if projects::load_project(&daemon, &project.name)?.folder != project.folder {
        return Err(Failure::refused(format!(
            "project {} is another one now, in another folder: nothing was made, ask again",
            project.name
        )));
    }
    projects::refuse_removing(&daemon, &project.name)?;
    let id =
        daemon.write(|store| store.create_workspace(&workspace, ("workspace.created", event)))?;

    // The answer waits for the worktrees; the rest of the setup goes on in the background.
    let (made, worktrees) = oneshot::channel();
    daemon.preparing.lock().unwrap().insert(id);
    tokio::spawn(prepare(daemon.clone(), id, Some(made)));
    let _ = worktrees.await;
    let made = daemon.read(|store| store.workspace_by_id(id))?;
    // Another machine's code is placed only whole: a worktree that failed fails the place, which
    // its sender may then send again.
    if travelled.is_some()
        && let Some(step) = made
            .steps
            .iter()
            .find(|step| step.action == Action::Worktree && step.state == StepState::Failed)
    {
        let why = step
            .failure
            .as_ref()
            .map(|failure| format!("{}: {}", failure.doing, failure.output))
            .unwrap_or_else(|| step.doing());
        return Err(Failure::new(
            "failed",
            format!("the workspace {} could not be made: {why}", made.name),
        ));
    }
    Ok(made.to_json())
}

/// Goes on preparing the workspace `id` from its first pending step: a launch of another
/// machine's agent the user allowed, whose setup was held until then.
pub fn go_on_preparing(daemon: &Arc<Daemon>, id: i64) {
    if daemon.preparing.lock().unwrap().insert(id) {
        tokio::spawn(prepare(daemon.clone(), id, None));
    }
}

/// What a workspace made says of the repositories that started from their local branch, one
/// sentence each, each after a space: ` In lib, no remote origin: started from the local main.`
pub fn notes(made: &Value) -> String {
    let mut said = String::new();
    for repository in made["repositories"].as_array().into_iter().flatten() {
        if let Some(note) = repository["base"]["note"].as_str() {
            let place = match repository["path"].as_str().unwrap_or(".") {
                "." => "the project folder".to_owned(),
                path => path.to_owned(),
            };
            said.push_str(&format!(" In {place}, {note}."));
        }
    }
    said
}

/// Refuses `branch` while a checkout of the repository `path`, at `main`, is on it.
pub(crate) async fn refuse_checked_out(
    main: &Path,
    path: &str,
    branch: &str,
) -> Result<(), Failure> {
    match checked_out_in(main, branch).await? {
        None => Ok(()),
        Some(elsewhere) => Err(Failure::refused(format!(
            "the branch {branch} is checked out in {elsewhere} for {path}: a workspace \
             cannot take it while it is; switch that checkout to another branch, or choose \
             another branch"
        ))),
    }
}

/// Refuses `branch` when the repository `path`, at `main`, has it and nobody `named` it. Only a
/// branch named is resumed: under a name made for it, a branch already there is a leftover of an
/// earlier workspace, never work to go on with.
pub(crate) async fn refuse_taken(
    main: &Path,
    path: &str,
    branch: &str,
    named: bool,
) -> Result<(), Failure> {
    let of = format!("refs/heads/{branch}");
    if !named && commit_of(main, &of).await?.is_some() {
        return Err(Failure::refused(format!(
            "the branch {branch} already exists in {path}: choose another name or branch"
        )));
    }
    Ok(())
}

/// Why a session cannot start as its launcher's place is on `branch`, which `path` has already.
pub(crate) fn there_already(branch: &str, path: &str) -> String {
    format!(
        "the branch {branch} already exists in {path}, and \"as it is\" starts a new one: give \
         another branch, or start from {branch} with base \"{branch}\""
    )
}

/// The commit `branch` is at in the repository at `main`: its own, or its remote's, fetched; none
/// when neither has it.
pub(crate) async fn tip_of(
    main: &Path,
    remote: &str,
    branch: &str,
) -> Result<Option<String>, Failure> {
    if let Some(own) = commit_of(main, &format!("refs/heads/{branch}")).await? {
        return Ok(Some(own));
    }
    match on_remote(main, remote, branch, false).await? {
        true => commit_of(main, &format!("refs/remotes/{remote}/{branch}")).await,
        false => Ok(None),
    }
}

/// The base of a new branch of `repository`, whose checkout is `main`: the branch `chosen` for it,
/// or its rule.
pub(crate) async fn base_of(
    main: &Path,
    repository: &flottille_core::project::Repository,
    chosen: Option<&str>,
    offline: bool,
) -> Result<Base, Failure> {
    let (path, remote) = (&repository.path, &repository.remote);
    let rule = match chosen {
        Some(chosen) => {
            check_branch(main, chosen).await?;
            vec![chosen.to_owned()]
        }
        None => repository.base.clone(),
    };
    up_to_date_base(main, path, remote, &rule, offline)
        .await
        .map_err(|failure| match chosen {
            // A branch of its own that neither the remote nor the repository has: the rule
            // it was to replace is what the agent can choose from.
            Some(chosen) if failure.message.contains("has none of its base branches") => {
                Failure::refused(format!(
                    "{chosen} is not a branch of the remote {remote} nor a local one in {path}: \
                     the base rule of {path} is {}; nothing was created",
                    repository.base.join(", ")
                ))
            }
            _ => failure,
        })
}

/// The repositories a new workspace takes: the root one first, then in dependency order.
/// Whether one of the repositories a workspace would take has `branch`, its own or its remote's
/// as last fetched: a branch it may resume, which the creation decides, so the card of a branch
/// outside the project's format does not refuse it beforehand.
pub async fn may_resume(project: &Project, asked: Option<&[String]>, branch: &str) -> bool {
    let Ok(taken) = taken_repositories(project, asked) else {
        return false;
    };
    for path in &taken {
        let Some(repository) = project.repositories.iter().find(|r| &r.path == path) else {
            continue;
        };
        let main = main_checkout(&project.folder, path);
        if exists_somewhere(&main, &repository.remote, branch, true).await {
            return true;
        }
    }
    false
}

/// The base an agent chooses for a new workspace: one branch, taken from every repository the
/// workspace takes, or a branch for each repository named, by path (`docs/tools.md`).
#[derive(Clone, Debug, serde::Deserialize)]
#[serde(untagged)]
pub enum BaseChoice {
    Every(String),
    Each(BTreeMap<String, String>),
}

impl BaseChoice {
    /// The branch of each repository, by path, as `workspace.create`'s `bases` takes it.
    pub fn by_path(
        self,
        project: &Project,
        repositories: Option<&[String]>,
    ) -> Result<BTreeMap<String, String>, Failure> {
        match self {
            BaseChoice::Each(each) => Ok(each),
            BaseChoice::Every(branch) => Ok(taken_repositories(project, repositories)?
                .into_iter()
                .map(|path| (path, branch.clone()))
                .collect()),
        }
    }
}

pub fn taken_repositories(
    project: &Project,
    asked: Option<&[String]>,
) -> Result<Vec<String>, Failure> {
    let wanted: Vec<String> = match (asked, &project.default_repositories) {
        (Some(paths), _) => paths.to_vec(),
        (None, RepositorySet::Only(paths)) => paths.clone(),
        (None, RepositorySet::All) => project
            .repositories
            .iter()
            .map(|r| r.path.clone())
            .collect(),
    };
    if wanted.is_empty() {
        return Err(Failure::refused(
            "a workspace takes at least one repository",
        ));
    }
    if let Some(unknown) = wanted
        .iter()
        .find(|path| !project.repositories.iter().any(|r| &r.path == *path))
    {
        return Err(Failure::refused(format!(
            "project {} has no repository {unknown}",
            project.name
        )));
    }
    let mut taken: Vec<String> = project
        .in_dependency_order()
        .into_iter()
        .map(|r| r.path.clone())
        .filter(|path| wanted.contains(path))
        .collect();
    // The others are made inside its worktree.
    if let Some(root) = taken.iter().position(|path| path == ".") {
        let root = taken.remove(root);
        taken.insert(0, root);
    }
    Ok(taken)
}

/// Asks git itself whether `branch` is a branch name, before anything is written.
pub async fn check_branch(dir: &Path, branch: &str) -> Result<(), Failure> {
    let checked = git::run(dir, &["check-ref-format", "--branch", branch], Class::Read)
        .await
        .map_err(Failure::refused)?;
    // Git expands a shorthand like `@{-1}` into another name: not the one asked for.
    if !checked.success || checked.stdout.trim_end() != branch {
        return Err(Failure::refused(format!(
            "{branch} is not a branch name git accepts"
        )));
    }
    Ok(())
}

/// The checkout of the repository `branch` is on, the main one or another worktree; none when it
/// is on none.
async fn checked_out_in(main: &Path, branch: &str) -> Result<Option<String>, Failure> {
    let list = git::output(main, &["worktree", "list", "--porcelain"], Class::Read)
        .await
        .map_err(Failure::refused)?;
    let wanted = format!("branch refs/heads/{branch}");
    Ok(list.split("\n\n").find_map(|entry| {
        let mut lines = entry.lines();
        let folder = lines.next()?.strip_prefix("worktree ")?;
        lines.any(|line| line == wanted).then(|| folder.to_owned())
    }))
}

/// Whether the remote has `branch`, fetched into its tracking ref when it does. Offline, or when
/// the remote cannot be listed, its tracking ref as last fetched says it.
async fn on_remote(
    main: &Path,
    remote: &str,
    branch: &str,
    offline: bool,
) -> Result<bool, Failure> {
    let tracking = format!("refs/remotes/{remote}/{branch}");
    let has_remote = git::run(
        main,
        &["remote", "get-url", "--end-of-options", remote],
        Class::Read,
    )
    .await
    .map_err(Failure::refused)?
    .success;
    if !has_remote {
        return Ok(false);
    }
    let listed = match offline {
        true => Err(String::new()),
        false => {
            let head = format!("refs/heads/{branch}");
            git::output_remote(
                main,
                remote,
                "ls-remote",
                &["--heads", "--end-of-options", remote, &head],
                Class::Read,
            )
            .await
        }
    };
    match listed {
        Ok(listed) if listed.trim().is_empty() => Ok(false),
        Ok(_) => {
            let refspec = format!("+refs/heads/{branch}:{tracking}");
            let fetch = ["--quiet", "--no-tags", "--end-of-options", remote, &refspec];
            git::output_remote(main, remote, "fetch", &fetch, Class::Read)
                .await
                .map_err(|reason| {
                    Failure::refused(format!(
                        "{branch} is on {remote}, and it could not be fetched ({}): nothing was \
                         created",
                        reason.split_whitespace().collect::<Vec<_>>().join(" ")
                    ))
                })?;
            Ok(true)
        }
        Err(_) => Ok(commit_of(main, &tracking).await?.is_some()),
    }
}

/// Whether the repository at `main` has `branch`, its own, as last fetched from `remote`, or on
/// `remote` as it lists it now (never offline): nothing is fetched.
async fn exists_somewhere(main: &Path, remote: &str, branch: &str, offline: bool) -> bool {
    for reference in [
        format!("refs/heads/{branch}"),
        format!("refs/remotes/{remote}/{branch}"),
    ] {
        if matches!(commit_of(main, &reference).await, Ok(Some(_))) {
            return true;
        }
    }
    let head = format!("refs/heads/{branch}");
    !offline
        && git::output_remote(
            main,
            remote,
            "ls-remote",
            &["--heads", "--end-of-options", remote, &head],
            Class::Read,
        )
        .await
        .is_ok_and(|listed| !listed.trim().is_empty())
}

pub(crate) fn main_checkout(project_folder: &Path, repository: &str) -> PathBuf {
    match repository {
        "." => project_folder.to_owned(),
        path => project_folder.join(path),
    }
}

/// The commit a ref leads to; none when there is no such ref.
pub(crate) async fn commit_of(main: &Path, reference: &str) -> Result<Option<String>, Failure> {
    git::run(
        main,
        &[
            "rev-parse",
            "--verify",
            "--quiet",
            "--end-of-options",
            &format!("{reference}^{{commit}}"),
        ],
        Class::Read,
    )
    .await
    .map(|output| output.success.then(|| output.stdout.trim().to_owned()))
    .map_err(Failure::refused)
}

/// The base of one repository's branch: the first branch of the rule that is on the remote,
/// fetched into its tracking ref. Offline, or when the fetch fails, the first one with a tracking
/// ref, as it is ([`tracked_base`]). A fetch is never a requirement: with no remote, no tracking
/// ref, or none of the rule on the remote, it is the first branch of the rule the repository has
/// itself ([`local_base`]).
pub(crate) async fn up_to_date_base(
    main: &Path,
    path: &str,
    remote: &str,
    rule: &[String],
    offline: bool,
) -> Result<Base, Failure> {
    let mut reach = Reach::default();
    let mut base = reaching_base(main, path, remote, rule, offline, &mut reach).await?;
    base.fetch = reach.timed(base.fetched_now);
    Ok(base)
}

/// The time spent on the network to read a repository's remote: from the listing of its
/// branches to the end of its fetch, whatever the answer, and not the lookups after a failure.
#[derive(Default)]
struct Reach(Option<(u64, Instant, Option<Duration>)>);

impl Reach {
    fn start(&mut self) {
        self.0 = Some((now_ms(), Instant::now(), None));
    }

    fn stop(&mut self) {
        if let Some((_, since, took)) = &mut self.0 {
            took.get_or_insert_with(|| since.elapsed());
        }
    }

    fn timed(&self, fetched: bool) -> Option<Fetch> {
        let (started_at, _, took) = self.0.as_ref()?;
        Some(Fetch {
            started_at: *started_at,
            duration_ms: took.unwrap_or_default().as_millis() as u64,
            outcome: match fetched {
                true => FetchOutcome::Fetched,
                false => FetchOutcome::Failed,
            },
        })
    }
}

async fn reaching_base(
    main: &Path,
    path: &str,
    remote: &str,
    rule: &[String],
    offline: bool,
    reach: &mut Reach,
) -> Result<Base, Failure> {
    let tracking = |branch: &str| format!("refs/remotes/{remote}/{branch}");
    let has_remote = git::run(
        main,
        &["remote", "get-url", "--end-of-options", remote],
        Class::Read,
    )
    .await
    .map_err(Failure::refused)?
    .success;
    if !has_remote {
        return local_base(main, path, remote, rule, format!("no remote {remote}")).await;
    }
    if offline {
        if let Some(base) = tracked_base(main, remote, rule).await? {
            return Ok(base);
        }
        let why = format!(
            "offline, no tracking ref of {remote} for {}",
            rule.join(" nor ")
        );
        return local_base(main, path, remote, rule, why).await;
    }

    // Git's few lines, as one.
    let cannot_fetch = |reason: String| {
        format!(
            "{remote} could not be fetched ({})",
            reason.split_whitespace().collect::<Vec<_>>().join(" ")
        )
    };
    reach.start();
    let heads = match git::output_remote(
        main,
        remote,
        "ls-remote",
        &["--heads", "--end-of-options", remote],
        Class::Read,
    )
    .await
    {
        Ok(heads) => heads,
        Err(reason) => {
            reach.stop();
            return after_failed_fetch(main, path, remote, rule, cannot_fetch(reason)).await;
        }
    };
    let on_remote: Vec<&String> = rule
        .iter()
        .filter(|branch| {
            heads
                .lines()
                .any(|line| line.split('\t').nth(1) == Some(&format!("refs/heads/{branch}")))
        })
        .collect();
    let Some(branch) = on_remote.first() else {
        reach.stop();
        let why = format!("none of {} is on {remote}", rule.join(", "));
        return local_base(main, path, remote, rule, why).await;
    };
    // Every candidate there is, so that the tracking refs are fresh for a later offline creation.
    let mut fetch: Vec<String> = ["--quiet", "--no-tags", "--end-of-options", remote]
        .map(String::from)
        .into();
    fetch.extend(
        on_remote
            .iter()
            .map(|branch| format!("+refs/heads/{branch}:{}", tracking(branch))),
    );
    let fetch: Vec<&str> = fetch.iter().map(String::as_str).collect();
    let fetched = git::output_remote(main, remote, "fetch", &fetch, Class::Read).await;
    reach.stop();
    if let Err(reason) = fetched {
        return after_failed_fetch(main, path, remote, rule, cannot_fetch(reason)).await;
    }
    let commit = commit_of(main, &tracking(branch)).await?.ok_or_else(|| {
        Failure::refused(format!(
            "the fetch of {path} left no tracking ref {}",
            tracking(branch)
        ))
    })?;
    Ok(Base {
        branch: (*branch).clone(),
        remote: remote.to_owned(),
        reference: tracking(branch),
        commit,
        fetched_now: true,
        fetched_at: Some(now_ms()),
        note: None,
        fetch: None,
    })
}

/// The first branch of the rule that has a tracking ref, as it is.
async fn tracked_base(main: &Path, remote: &str, rule: &[String]) -> Result<Option<Base>, Failure> {
    for branch in rule {
        let reference = format!("refs/remotes/{remote}/{branch}");
        let Some(commit) = commit_of(main, &reference).await? else {
            continue;
        };
        let updated = git::run(
            main,
            &[
                "log",
                "-g",
                "-n1",
                "--format=%ct",
                "--end-of-options",
                &reference,
            ],
            Class::Read,
        )
        .await
        .map_err(Failure::refused)?;
        let fetched_at = updated
            .success
            .then(|| updated.stdout.trim().parse::<u64>().ok())
            .flatten()
            .map(|seconds| seconds * 1000);
        return Ok(Some(Base {
            branch: branch.clone(),
            remote: remote.to_owned(),
            reference,
            commit,
            fetched_now: false,
            fetched_at,
            note: None,
            fetch: None,
        }));
    }
    Ok(None)
}

/// A fetch that failed starts from what `--offline` would take (the tracking refs as last
/// fetched), then from the local branches, and says which.
async fn after_failed_fetch(
    main: &Path,
    path: &str,
    remote: &str,
    rule: &[String],
    why: String,
) -> Result<Base, Failure> {
    match tracked_base(main, remote, rule).await? {
        Some(mut base) => {
            base.note = Some(format!(
                "{why}: started from {remote}/{} as last fetched",
                base.branch
            ));
            Ok(base)
        }
        None => local_base(main, path, remote, rule, why).await,
    }
}

/// The first branch of the rule the repository has itself, and a line that says why the base is
/// that one: `no remote origin: started from the local main`.
async fn local_base(
    main: &Path,
    path: &str,
    remote: &str,
    rule: &[String],
    why: String,
) -> Result<Base, Failure> {
    for branch in rule {
        let reference = format!("refs/heads/{branch}");
        if let Some(commit) = commit_of(main, &reference).await? {
            return Ok(Base {
                branch: branch.clone(),
                remote: remote.to_owned(),
                reference,
                commit,
                fetched_now: false,
                fetched_at: None,
                note: Some(format!("{why}: started from the local {branch}")),
                fetch: None,
            });
        }
    }
    Err(Failure::refused(format!(
        "{path} has none of its base branches ({}) itself, and {why}; nothing was created",
        rule.join(", ")
    )))
}

/// The setup of the workspace `id`, made of another machine's code while its launch was held,
/// taken again from its project as the launch laid it, once allowed, before any of it ran; the
/// services it starts as they were `read` when it was asked.
pub(crate) fn resnapshot(daemon: &Daemon, id: i64, read: Option<&[String]>) -> Result<(), String> {
    let workspace = daemon
        .read(|store| store.workspace_by_id(id))
        .map_err(|error| error.to_string())?;
    let project =
        crate::projects::load_project(daemon, &workspace.project).map_err(|f| f.message)?;
    let taken: Vec<String> = workspace
        .repositories
        .iter()
        .map(|r| r.path.clone())
        .collect();
    // A launch from another machine chooses no step: the defaults run.
    let chosen = chosen_setup(&project, None).map_err(|f| f.message)?;
    let mut steps = snapshot(&project, &taken, &chosen);
    hold_services(&mut steps, &setup_services(daemon, &project, read));
    steps.retain(|step| !matches!(step.action, Action::Worktree));
    daemon
        .write(|store| {
            store
                .replace_pending_steps(id, &steps)
                .map(|replaced| (replaced, None))
        })
        .map(|_| ())
        .map_err(|error| error.to_string())
}

/// The services each task of the setup starts first, by the task, as they are now and, when an agent
/// asked, as they were `read` (`services::held`).
fn setup_services(
    daemon: &Daemon,
    project: &Project,
    read: Option<&[String]>,
) -> BTreeMap<String, Vec<String>> {
    let tasks = project.setup.iter().filter_map(|step| match step.kind() {
        StepKind::Task(name) => Some(name),
        _ => None,
    });
    services_of_tasks(daemon, project, tasks, read)
}

fn services_of_tasks<'a>(
    daemon: &Daemon,
    project: &Project,
    tasks: impl Iterator<Item = &'a str>,
    read: Option<&[String]>,
) -> BTreeMap<String, Vec<String>> {
    tasks
        .filter_map(|name| {
            let now = crate::services::needs_pin(daemon, &project.tasks.get(name)?.needs);
            Some((name.to_owned(), crate::services::held(&now, read)))
        })
        .collect()
}

/// Gives each step the services its task is held to.
fn hold_services(steps: &mut [Step], held: &BTreeMap<String, Vec<String>>) {
    for step in steps {
        if let Action::Run {
            task: Some(task),
            services,
            ..
        } = &mut step.action
        {
            *services = held.get(task).cloned().unwrap_or_default();
        }
    }
}

/// The setup steps a creation runs, one flag per step of the project's setup: those `labels`
/// names (a step's label, or its name when it has none), or those checked by default when it
/// names none. A label the project has no step for is refused, naming its steps, before anything
/// is made.
pub fn chosen_setup(project: &Project, labels: Option<&[String]>) -> Result<Vec<bool>, Failure> {
    let Some(labels) = labels else {
        return Ok(project.setup.iter().map(|step| step.checked).collect());
    };
    let names = flottille_core::project::setup_names(&project.setup);
    if let Some(label) = labels.iter().find(|label| !names.contains(label)) {
        let its = match names.is_empty() {
            true => "it has no setup".to_owned(),
            false => format!(
                "its setup steps are {}",
                names
                    .iter()
                    .map(|name| format!("\"{name}\""))
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
        };
        return Err(Failure::refused(format!(
            "project {} has no setup step \"{label}\", nothing was made: {its}",
            project.name
        )));
    }
    Ok(names.iter().map(|name| labels.contains(name)).collect())
}

/// The steps of a new workspace: a worktree per repository, then the setup as it is now, a step
/// for each repository expanded into one per repository; a step `chosen` leaves out is skipped,
/// every place of it.
fn snapshot(project: &Project, taken: &[String], chosen: &[bool]) -> Vec<Step> {
    let mut steps: Vec<(Option<String>, Action, StepState)> = taken
        .iter()
        .map(|path| (Some(path.clone()), Action::Worktree, StepState::Pending))
        .collect();
    let in_order: Vec<String> = project
        .in_dependency_order()
        .into_iter()
        .map(|r| r.path.clone())
        .filter(|path| taken.contains(path))
        .collect();
    for (step, chosen) in project.setup.iter().zip(chosen) {
        let state = match chosen {
            true => StepState::Pending,
            false => StepState::Skipped,
        };
        let action = action_of(project, step);
        let places: Vec<Option<String>> = if step.for_each_repository {
            in_order.iter().cloned().map(Some).collect()
        } else {
            match (step.kind(), &step.repository) {
                (_, Some(path)) => vec![Some(path.clone())],
                (StepKind::Task(name), None) => vec![project.tasks[name].repository.clone()],
                _ => vec![None],
            }
        };
        steps.extend(
            places
                .into_iter()
                .map(|place| (place, action.clone(), state)),
        );
    }
    steps
        .into_iter()
        .enumerate()
        .map(|(position, (repository, action, state))| Step {
            position: position as u32,
            repository,
            action,
            state,
            failure: None,
            started_at: None,
            ended_at: None,
            duration_ms: None,
        })
        .collect()
}

/// The teardown of a new workspace, as the project's is now: each step with the places it runs
/// in, a step for each repository expanded in the setup's reverse order (dependents first), and a
/// task's line.
fn teardown_snapshot(project: &Project, taken: &[String]) -> Vec<Teardown> {
    // The mirror of the setup: what depends on a repository is undone before it.
    let in_order: Vec<String> = project
        .in_dependency_order()
        .into_iter()
        .rev()
        .map(|r| r.path.clone())
        .filter(|path| taken.contains(path))
        .collect();
    project
        .teardown
        .iter()
        .map(|step| {
            let (line, task) = match step.kind() {
                StepKind::Task(name) => (project.tasks[name].line.clone(), Some(name.to_owned())),
                StepKind::Run(line) => (line.to_owned(), None),
                _ => unreachable!("a teardown step runs a line or a task"),
            };
            let (args, refused) = match task_args(project, task.as_deref(), &step.params) {
                Ok(args) => (args, None),
                Err(why) => (Vec::new(), Some(why)),
            };
            let places = if step.for_each_repository {
                in_order.iter().cloned().map(Some).collect()
            } else {
                match (&task, &step.repository) {
                    (_, Some(path)) => vec![Some(path.clone())],
                    (Some(name), None) => vec![project.tasks[name].repository.clone()],
                    _ => vec![None],
                }
            };
            Teardown {
                label: step.label.clone(),
                checked: step.checked,
                places,
                line,
                args,
                refused,
                task,
                time_limit: step.time_limit.unwrap_or(project.run_time_limit),
                on_failure: step.on_failure,
            }
        })
        .collect()
}

fn action_of(project: &Project, step: &SetupStep) -> Action {
    let time_limit = step.time_limit.unwrap_or(project.run_time_limit);
    match step.kind() {
        StepKind::Copy(globs) => Action::Copy {
            globs: globs.to_vec(),
        },
        StepKind::Link(path) => Action::Link { path: path.into() },
        StepKind::RootEntries => Action::RootEntries {
            except: project
                .repositories
                .iter()
                .filter_map(|r| r.path.split('/').next().filter(|top| *top != "."))
                .map(String::from)
                .collect(),
        },
        StepKind::Run(line) => Action::Run {
            line: line.into(),
            args: Vec::new(),
            refused: None,
            task: None,
            services: Vec::new(),
            time_limit,
        },
        StepKind::Task(name) => {
            let (args, refused) = match task_args(project, Some(name), &step.params) {
                Ok(args) => (args, None),
                Err(why) => (Vec::new(), Some(why)),
            };
            Action::Run {
                line: project.tasks[name].line.clone(),
                args,
                refused,
                task: Some(name.into()),
                services: Vec::new(),
                time_limit,
            }
        }
    }
}

/// The arguments a step's values put after its task's line, as they are now, or why they do not fit:
/// a checked project's step gives values within its task's bounds, and one that does not fails
/// rather than run the line without them.
fn task_args(
    project: &Project,
    task: Option<&str>,
    params: &serde_json::Map<String, Value>,
) -> Result<Vec<String>, String> {
    match task {
        Some(name) => {
            flottille_core::params::arguments(name, &project.tasks[name].params, Some(params))
        }
        None => Ok(Vec::new()),
    }
}

// Preparation.

/// Runs the pending steps in order until one fails. `made` is told once the worktrees are made,
/// or when it stops before.
async fn prepare(daemon: Arc<Daemon>, id: i64, mut made: Option<oneshot::Sender<()>>) {
    if let Err(error) = prepare_steps(&daemon, id, &mut made).await {
        eprintln!(
            "flottille daemon: preparing workspace {id}: {}",
            error.message
        );
    }
    daemon.preparing.lock().unwrap().remove(&id);
    if let Some(made) = made {
        let _ = made.send(());
    }
}

async fn prepare_steps(
    daemon: &Arc<Daemon>,
    id: i64,
    made: &mut Option<oneshot::Sender<()>>,
) -> Result<(), Failure> {
    loop {
        let workspace = daemon.read(|store| store.workspace_by_id(id))?;
        if workspace
            .steps
            .iter()
            .any(|step| matches!(step.state, StepState::Failed | StepState::Running))
        {
            return Ok(());
        }
        let Some(step) = workspace
            .steps
            .iter()
            .find(|step| step.state == StepState::Pending)
            .cloned()
        else {
            let total = now_ms().saturating_sub(workspace.created_at);
            let said = with(
                about(&workspace),
                json!({"total_ms": total, "slowest": slowest(&workspace)}),
            );
            daemon.write(|store| {
                store
                    .workspace_ready(id, said.clone())
                    .map(|event| ((), event))
            })?;
            return Ok(());
        };
        // Code another machine sent runs its setup only once its launch is allowed, a start of
        // the daemon included: held otherwise, whatever became of the launch.
        if step.action != Action::Worktree && crate::launches::holds(daemon, &workspace) {
            return Ok(());
        }
        if step.action != Action::Worktree
            && let Some(made) = made.take()
        {
            let _ = made.send(());
        }
        let described = with(
            about(&workspace),
            json!({
                "position": step.position,
                "kind": kind_name(&step.action),
                "repository": step.repository,
                "doing": step.doing(),
            }),
        );
        // The measure starts with the step: what it waits for before running (its services, the
        // agent folders put back after) is what it costs.
        let started = Instant::now();
        daemon.write(|store| {
            store
                .set_step(
                    id,
                    step.position,
                    StepState::Running,
                    None,
                    ("workspace.step_started", described.clone()),
                )
                .map(|event| ((), event))
        })?;

        let live = Arc::new(StepLive::default());
        daemon
            .step_outputs
            .lock()
            .unwrap()
            .insert((id, step.position), live.clone());
        // A line runs what the repositories hold, which an agent may have written: what it
        // writes in their agent folders is put back, as an agent's run's.
        // Refused when they could not be noted: the line does not run.
        let guarded = match step.action {
            Action::Run { .. } => guard_step(daemon, &workspace, &step).await.map(Some),
            _ => Ok(None),
        };
        let (guarded, mut outcome) = match guarded {
            Ok(guarded) => (
                guarded,
                match services_of(daemon, &workspace, &step).await {
                    Ok(()) => run_step(daemon, &workspace, &step, &live).await,
                    Err(why) => Err(StepFailure {
                        doing: step.doing(),
                        output: why,
                    }),
                },
            ),
            Err(why) => (
                None,
                Err(StepFailure {
                    doing: step.doing(),
                    output: format!("refused: {why}"),
                }),
            ),
        };
        if let Some((guard, about)) = guarded
            && let Some(restored) = guard.leave().await
        {
            crate::runs::tell_put_back(daemon, &about, &restored);
            if let (Err(failure), Some(said)) =
                (&mut outcome, crate::agent_folders::said(&restored))
            {
                failure.output.push_str(&said);
            }
        }

        // A task that succeeded restarts what it asks to in this workspace, as a run of it does:
        // nothing at its creation, which runs nothing yet.
        if let (
            Ok(StepState::Done),
            Action::Run {
                task: Some(task), ..
            },
        ) = (&outcome, &step.action)
        {
            let said = crate::runs::restart_served(
                daemon,
                &workspace.project,
                task,
                Some(&workspace.name),
                None,
            )
            .await;
            for line in said {
                live.push(format!("\nflottille: {line}\n").as_bytes());
            }
        }
        let (state, failure, name) = match outcome {
            Ok(StepState::Skipped) => (StepState::Skipped, None, "workspace.step_skipped"),
            Ok(_) => (StepState::Done, None, "workspace.step_done"),
            Err(failure) => (StepState::Failed, Some(failure), "workspace.step_failed"),
        };
        let took = started.elapsed().as_millis() as u64;
        let mut data = described.clone();
        data["duration_ms"] = took.into();
        if let Some(failure) = &failure {
            data["output"] = failure.output.clone().into();
        }
        // A step that failed without a word of its own says why where its output would be.
        if let Some(failure) = &failure
            && live.is_empty()
        {
            live.push(failure.output.as_bytes());
        }
        let (written, _) = live.masked();
        let result = daemon.write(|store| {
            store.set_step_output(id, step.position, &written)?;
            store.set_step_duration(id, step.position, took)?;
            store
                .set_step(id, step.position, state, failure.as_ref(), (name, data))
                .map(|event| ((), event))
        });
        daemon
            .step_outputs
            .lock()
            .unwrap()
            .remove(&(id, step.position));
        result?;
        if failure.is_some() {
            return Ok(());
        }
    }
}

/// How long a part of a workspace's making took, as people say it: `0.4 s`, `42 s`,
/// `1 min 42 s`. Under ten seconds the tenths still tell a fetch from a copy.
pub fn took_said(ms: u64) -> String {
    match ms {
        0..10_000 => format!("{:.1} s", ms as f64 / 1000.0),
        _ => crate::forge::events::lasted(ms / 1000),
    }
}

/// The three parts of a workspace's making that took longest, longest first: the repositories'
/// fetches and the steps, each as the show says it.
fn slowest(workspace: &Workspace) -> Vec<Value> {
    let fetches = workspace.repositories.iter().filter_map(|worktree| {
        let fetch = worktree.base.fetch.as_ref()?;
        let (remote, path) = (&worktree.base.remote, &worktree.path);
        // A failure may come from the listing as well as from the fetch: it is not called one.
        let (doing, outcome) = match fetch.outcome {
            FetchOutcome::Fetched => (format!("git fetch {remote} (in {path})"), "fetched"),
            FetchOutcome::Failed => (format!("reaching {remote} failed (in {path})"), "failed"),
        };
        Some(json!({
            "kind": "fetch",
            "repository": path,
            "doing": doing,
            "outcome": outcome,
            "duration_ms": fetch.duration_ms,
        }))
    });
    let steps = workspace.steps.iter().filter_map(|step| {
        Some(json!({
            "position": step.position,
            "kind": kind_name(&step.action),
            "repository": step.repository,
            "doing": step.doing(),
            "duration_ms": step.duration_ms?,
        }))
    });
    let mut parts: Vec<Value> = fetches.chain(steps).collect();
    parts.sort_by_key(|part| std::cmp::Reverse(part["duration_ms"].as_u64()));
    parts.truncate(3);
    parts
}

fn kind_name(action: &Action) -> &'static str {
    match action {
        Action::Worktree => "worktree",
        Action::Copy { .. } => "copy",
        Action::Link { .. } => "link",
        Action::RootEntries { .. } => "root_entries",
        Action::Run { .. } => "run",
    }
}

/// A step that runs a task first starts the services the task needs, as the project's file says
/// now (`services.rs`), only as they were read when the step was allowed; a task no longer there
/// needs none.
async fn services_of(
    daemon: &Arc<Daemon>,
    workspace: &Workspace,
    step: &Step,
) -> Result<(), String> {
    let Action::Run {
        task: Some(name),
        services,
        ..
    } = &step.action
    else {
        return Ok(());
    };
    let needs = projects::load_project(daemon, &workspace.project)
        .ok()
        .and_then(|project| project.tasks.get(name).map(|task| task.needs.to_vec()))
        .unwrap_or_default();
    crate::services::start_held(
        daemon,
        &needs,
        services,
        "prepare the workspace again to start it as it is now",
    )
    .await
    .map(|_| ())
    .map_err(|why| format!("task {name} cannot run: {why}"))
}

/// Does one step: done, skipped, or its failure.
async fn run_step(
    daemon: &Daemon,
    workspace: &Workspace,
    step: &Step,
    live: &StepLive,
) -> Result<StepState, StepFailure> {
    let fail = |output: String| StepFailure {
        doing: step.doing(),
        output,
    };
    if let Some(path) = &step.repository
        && !workspace.repositories.iter().any(|r| &r.path == path)
    {
        return Ok(StepState::Skipped);
    }
    let place = step.repository.clone().unwrap_or_else(|| ".".into());
    let checkouts = checkouts_now(daemon, workspace).await;
    let source = checkouts.of(&place);
    let target = workspace.folder_of(&place);
    match &step.action {
        Action::Worktree => make_worktree(workspace, &place, &source)
            .await
            .map_err(fail)?,
        Action::Copy { globs } => {
            let globs = globs.clone();
            let project = checkouts.project(workspace, &place);
            blocking(workspace, project, move || copy(&source, &target, &globs))
                .await
                .map_err(fail)?
        }
        Action::Link { path } => {
            let (from, to) = (source.join(path), target.join(path));
            let project = checkouts.project(workspace, &place);
            blocking(workspace, project, move || link(&from, &to))
                .await
                .map_err(fail)?
        }
        Action::RootEntries { except } => {
            let (folder, root, except) =
                (checkouts.of("."), workspace.folder.clone(), except.clone());
            blocking(workspace, checkouts.project(workspace, "."), move || {
                for entry in root_entries(&folder, &root, &except)? {
                    link(&folder.join(&entry), &root.join(&entry))?;
                }
                Ok(())
            })
            .await
            .map_err(fail)?
        }
        Action::Run {
            refused: Some(why), ..
        } => return Err(fail(why.clone())),
        Action::Run {
            line,
            args,
            time_limit,
            ..
        } => run_line(
            daemon,
            workspace,
            &place,
            line,
            args,
            &target,
            *time_limit,
            live,
        )
        .await
        .map_err(fail)?,
    }
    Ok(StepState::Done)
}

/// The guard of the workspace's agent folders while a setup line runs, and what its events say
/// of it.
async fn guard_step(
    daemon: &Arc<Daemon>,
    workspace: &Workspace,
    step: &Step,
) -> Result<(crate::agent_folders::Guard, Value), String> {
    let id = format!("setup-{}-{}-{}", workspace.id, step.position, now_ms());
    guard_line(daemon, workspace, &id).await
}

/// The guard of the workspace's agent folders while a line of its own runs, `id` naming it.
async fn guard_line(
    daemon: &Daemon,
    workspace: &Workspace,
    id: &str,
) -> Result<(crate::agent_folders::Guard, Value), String> {
    let tops: Vec<PathBuf> = workspace
        .repositories
        .iter()
        .map(|repository| workspace.folder_of(&repository.path))
        .collect();
    let guard = daemon
        .mcp
        .runs
        .guards
        .enter(
            &workspace.folder,
            &tops,
            std::env::var_os("HOME").map(PathBuf::from).as_deref(),
            &daemon.paths.state.join("agent-folders"),
            id,
        )
        .await?;
    let about = json!({"agent": null, "project": workspace.project, "workspace": workspace.name,
        "run": id, "folder": workspace.folder});
    Ok((guard, about))
}

/// `work`, a step that takes from `project` what it puts in the workspace, off the runtime's thread:
/// once both answer, it is given as long as a walk of a folder. A project's folder that does not
/// answer fails the step, which is done again with the workspace prepared again.
async fn blocking(
    workspace: &Workspace,
    project: &Path,
    work: impl FnOnce() -> Result<(), String> + Send + 'static,
) -> Result<(), String> {
    git::held::answers(&workspace.folder).await?;
    git::held::read_in(project, Class::Work, work).await?
}

async fn make_worktree(workspace: &Workspace, repository: &str, main: &Path) -> Result<(), String> {
    let target = workspace.folder_of(repository);
    let parent = target.parent().unwrap_or(&target).to_owned();
    let git = target.join(".git");
    let there = move || {
        std::fs::create_dir_all(&parent)
            .map_err(|error| format!("cannot make {}: {error}", parent.display()))?;
        Ok::<_, String>(std::fs::symlink_metadata(git).is_ok())
    };
    // A daemon that stopped may have made it without recording it.
    if git::held::read_in(&workspace.folder, Class::Read, there).await?? {
        let brought = workspace.repositories.iter().find(|r| r.path == repository);
        return match brought.and_then(|worktree| worktree.brought.as_ref()) {
            Some(snapshot) => git::bundle::lay_once(main, &target, snapshot).await,
            None => Ok(()),
        };
    }
    // Its folder removed by hand, git still lists it.
    git::held::forget_copy(main, &target).await?;
    let branch = &workspace.branch;
    let worktree = workspace
        .repositories
        .iter()
        .find(|r| r.path == repository)
        .expect("a worktree step is for a repository of the workspace");
    let exists = git::run(
        main,
        &[
            "rev-parse",
            "--verify",
            "--quiet",
            "--end-of-options",
            &format!("refs/heads/{branch}"),
        ],
        Class::Read,
    )
    .await?
    .success;
    let target = target.to_string_lossy().into_owned();
    // Another machine's code goes on a branch of its own, never on one made meanwhile.
    if exists && worktree.laid.is_some() {
        return Err(format!(
            "the branch {branch} was made meanwhile: another machine's code is not put on it"
        ));
    }
    if exists {
        // Made by an earlier attempt: taken again, never made twice.
        git::output(
            main,
            &[
                "worktree",
                "add",
                "--quiet",
                "--end-of-options",
                &target,
                branch,
            ],
            Class::Work,
        )
        .await?;
    } else if worktree.resumed {
        // Only the remote has it: a local branch tracking the remote's.
        let tracking = format!("refs/remotes/{}/{branch}", worktree.base.remote);
        git::output(
            main,
            &[
                "worktree",
                "add",
                "--quiet",
                "--track",
                "-b",
                branch,
                "--end-of-options",
                &target,
                &tracking,
            ],
            Class::Work,
        )
        .await?;
    } else {
        let base = &worktree.base.commit;
        git::output(
            main,
            &[
                "worktree",
                "add",
                "--quiet",
                "-b",
                branch,
                "--end-of-options",
                &target,
                base,
            ],
            Class::Work,
        )
        .await?;
    }
    if let Some(snapshot) = &worktree.laid {
        git::bundle::lay_snapshot(Path::new(&target), snapshot).await?;
    }
    if let Some(snapshot) = &worktree.brought {
        git::bundle::lay_once(main, Path::new(&target), snapshot).await?;
    }
    Ok(())
}

/// What the globs match in `source`, file by file, relative to it.
pub(crate) fn copy_sources(source: &Path, globs: &[String]) -> Result<Vec<PathBuf>, String> {
    let cannot =
        |path: &Path, error: std::io::Error| format!("cannot read {}: {error}", path.display());
    let mut found = Vec::new();
    let mut pending: Vec<PathBuf> = Vec::new();
    for pattern in globs {
        pending.extend(glob::expand(source, pattern).map_err(|e| cannot(source, e))?);
    }
    while let Some(relative) = pending.pop() {
        let from = source.join(&relative);
        let metadata = std::fs::symlink_metadata(&from).map_err(|e| cannot(&from, e))?;
        if metadata.is_dir() {
            for entry in std::fs::read_dir(&from).map_err(|e| cannot(&from, e))? {
                let entry = entry.map_err(|e| cannot(&from, e))?;
                pending.push(relative.join(entry.file_name()));
            }
        } else {
            found.push(relative);
        }
    }
    found.sort();
    found.dedup();
    Ok(found)
}

/// What the globs match in `source`, file by file, with where each goes in `target`, leaving out
/// what is there already: what a copy step has left to do.
fn copy_plan(
    source: &Path,
    target: &Path,
    globs: &[String],
) -> Result<Vec<(PathBuf, PathBuf)>, String> {
    Ok(copy_sources(source, globs)?
        .into_iter()
        .filter(|relative| std::fs::symlink_metadata(target.join(relative)).is_err())
        .map(|relative| (source.join(&relative), target.join(&relative)))
        .collect())
}

/// Copies from the main checkout, never over anything already there.
fn copy(source: &Path, target: &Path, globs: &[String]) -> Result<(), String> {
    for (from, to) in copy_plan(source, target, globs)? {
        let failed = |error: std::io::Error| {
            format!(
                "cannot copy {} to {}: {error}",
                from.display(),
                to.display()
            )
        };
        if let Some(parent) = to.parent() {
            std::fs::create_dir_all(parent).map_err(failed)?;
        }
        let metadata = std::fs::symlink_metadata(&from).map_err(failed)?;
        if metadata.is_symlink() {
            let pointed = std::fs::read_link(&from).map_err(failed)?;
            match std::os::unix::fs::symlink(pointed, &to) {
                Err(error) if error.kind() != ErrorKind::AlreadyExists => {
                    return Err(failed(error));
                }
                _ => continue,
            }
        }
        let mut reader = std::fs::File::open(&from).map_err(failed)?;
        write_new(&to, &mut reader, metadata.permissions()).map_err(failed)?;
    }
    Ok(())
}

/// Writes what `reader` gives into `to`, unless something is there already (a file that appeared
/// meanwhile is kept, never written over). Written beside, then given its name: one cut halfway,
/// by a failure or by the end of the daemon, is not there, so that resuming copies the file again
/// instead of taking it as done.
fn write_new(
    to: &Path,
    reader: &mut impl std::io::Read,
    permissions: std::fs::Permissions,
) -> std::io::Result<()> {
    let beside = to.with_file_name(COPYING);
    // What a copy cut by the end of the daemon left.
    match std::fs::remove_file(&beside) {
        Err(error) if error.kind() != ErrorKind::NotFound => return Err(error),
        _ => {}
    }
    let mut writer = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&beside)?;
    let written = std::io::copy(reader, &mut writer)
        .and_then(|_| writer.set_permissions(permissions))
        .and_then(|()| named_new(&beside, to));
    if written.is_err() {
        let _ = std::fs::remove_file(&beside);
    }
    written
}

/// The name of a file being copied, in the folder it goes in.
const COPYING: &str = ".flottille-copying";

/// Gives the file `beside` the name `to`, unless something has it already: then `beside` goes.
fn named_new(beside: &Path, to: &Path) -> std::io::Result<()> {
    // A link, not a rename: it fails when the file exists instead of replacing it.
    match std::fs::hard_link(beside, to) {
        Ok(()) => std::fs::remove_file(beside),
        Err(error) if error.kind() == ErrorKind::AlreadyExists => std::fs::remove_file(beside),
        // A file system with no hard links.
        Err(_) if std::fs::symlink_metadata(to).is_err() => std::fs::rename(beside, to),
        Err(_) => std::fs::remove_file(beside),
    }
}

/// Links `from` at `to`, unless something is there already.
fn link(from: &Path, to: &Path) -> Result<(), String> {
    if std::fs::symlink_metadata(to).is_ok() {
        return Ok(());
    }
    if std::fs::symlink_metadata(from).is_err() {
        return Err(format!("{} is not in the main checkout", from.display()));
    }
    let failed = |error: std::io::Error| {
        format!(
            "cannot link {} at {}: {error}",
            from.display(),
            to.display()
        )
    };
    if let Some(parent) = to.parent() {
        std::fs::create_dir_all(parent).map_err(failed)?;
    }
    match std::os::unix::fs::symlink(from, to) {
        Err(error) if error.kind() != ErrorKind::AlreadyExists => Err(failed(error)),
        _ => Ok(()),
    }
}

/// The top-level entries of the project folder a `root_entries` step links: neither a repository
/// nor what holds one, nor `.git` nor `.gitignore` (linking those would make the workspace folder
/// look like the root repository's checkout with every file deleted), nor what holds the workspace
/// itself. Nothing of the workspace is read.
fn root_entries(folder: &Path, root: &Path, except: &[String]) -> Result<Vec<String>, String> {
    let entries = std::fs::read_dir(folder)
        .map_err(|error| format!("cannot read {}: {error}", folder.display()))?;
    let mut names = Vec::new();
    for entry in entries {
        let entry = entry.map_err(|error| format!("cannot read {}: {error}", folder.display()))?;
        let Some(name) = entry.file_name().to_str().map(String::from) else {
            continue;
        };
        if matches!(name.as_str(), ".git" | ".gitignore")
            || except.contains(&name)
            || root.starts_with(folder.join(&name))
        {
            continue;
        }
        names.push(name);
    }
    names.sort();
    Ok(names)
}

/// Runs one line in `dir`, in the environment of a run in the workspace and kept from what a run
/// is kept from (an agent may have written what it runs), for at most `time_limit` seconds. The
/// error is the last lines of its output, masked.
#[allow(clippy::too_many_arguments)]
async fn run_line(
    daemon: &Daemon,
    workspace: &Workspace,
    repository: &str,
    line: &str,
    args: &[String],
    dir: &Path,
    time_limit: u64,
    live: &StepLive,
) -> Result<(), String> {
    let names = Names {
        workspace: workspace.name.clone(),
        workspace_path: workspace.folder.to_string_lossy().into_owned(),
        project: workspace.project.clone(),
        branch: workspace.branch.clone(),
        repository: repository.to_owned(),
    };
    let mut words = Vec::new();
    for word in split_line(line)? {
        words.push(variables::fill(&word, &names)?);
    }
    // A parameter's value is a whole argument as it was given: never split nor templated.
    words.extend_from_slice(args);
    let place = Place::of_workspace(workspace, workspace.folder.clone());
    let env = crate::runs::environment(daemon, &place, repository)?;
    live.env.lock().unwrap().clone_from(&env);

    let (reader, writer) = std::io::pipe().map_err(|error| format!("cannot run it: {error}"))?;
    let mut command = tokio::process::Command::new(&words[0]);
    command
        .args(&words[1..])
        .env_clear()
        .envs(&env)
        .current_dir(dir)
        .stdin(Stdio::null())
        .stdout(
            writer
                .try_clone()
                .map_err(|error| format!("cannot run it: {error}"))?,
        )
        .stderr(writer)
        .kill_on_drop(true);
    crate::children::in_own_session(&mut command);
    let mut command = git::confined_aside(command, false)
        .await
        .map_err(|error| format!("cannot run {}: {error}", words[0]))?;
    let spawned = crate::children::spawn(&mut command);
    // The command holds the pipe's writing end: dropped, only the processes hold it.
    drop(command);
    let mut child = spawned.map_err(|error| format!("cannot run {}: {error}", words[0]))?;
    let group = child.id();
    let mut reader = tokio::net::unix::pipe::Receiver::from_owned_fd(reader.into())
        .map_err(|error| format!("cannot read the output of {}: {error}", words[0]))?;
    let mut buffer = [0; 8192];
    let mut open = true;
    let deadline = tokio::time::sleep(Duration::from_secs(time_limit));
    tokio::pin!(deadline);
    let status = loop {
        tokio::select! {
            status = child.wait() => break Some(status),
            read = reader.read(&mut buffer), if open => match read {
                Ok(0) | Err(_) => open = false,
                Ok(read) => live.push(&buffer[..read]),
            },
            () = &mut deadline => break None,
        }
    };
    // What it left in the background holds the pipe and would keep the step running: it ends
    // with the step, even in a group of its own, and what is already in the pipe is read
    // without waiting for it.
    if let Some(group) = group {
        // SAFETY: kill has no precondition; the group is the step's own (it leads its session).
        unsafe {
            libc::kill(-(group as i32), libc::SIGKILL);
        }
        crate::children::end_session(group).await;
    }
    while let Ok(read) = reader.try_read(&mut buffer) {
        if read == 0 {
            break;
        }
        live.push(&buffer[..read]);
    }
    // Masked whole before its last characters are taken.
    let kept = last_lines(&live.masked().0);
    let Some(status) = status else {
        // Killed with its group: waited for until it has exited.
        let _ = child.wait().await;
        let stopped = format!("it was stopped after {time_limit} s");
        live.note(&stopped);
        return Err(if kept.is_empty() {
            stopped
        } else {
            format!("{kept}\n{stopped}")
        });
    };
    let status = status.map_err(|error| format!("cannot wait for {}: {error}", words[0]))?;
    if status.success() {
        return Ok(());
    }
    Err(if kept.is_empty() {
        let ended = match status.code() {
            Some(code) => format!("it ended with exit {code}"),
            None => "it ended with no exit code".into(),
        };
        live.note(&ended);
        ended
    } else {
        kept
    })
}

/// The last lines of an output, cut to its last characters.
fn last_lines(output: &str) -> String {
    let lines: Vec<&str> = output.trim_end().lines().collect();
    let kept = lines[lines.len().saturating_sub(FAILURE_LINES)..].join("\n");
    let count = kept.chars().count();
    kept.chars()
        .skip(count.saturating_sub(FAILURE_CHARS))
        .collect()
}

// Resume.

async fn resume(daemon: Arc<Daemon>, asked: WorkspaceName, read: Option<&[String]>) -> Answer {
    let workspace = find(&daemon, &asked)?;
    // Held from the start, as a removal does, so that none starts while the steps are checked.
    if !daemon.preparing.lock().unwrap().insert(workspace.id) {
        return Err(held(&daemon, &workspace));
    }
    let resumed = resume_held(&daemon, &workspace, read).await;
    let preparing = resumed
        .as_ref()
        .is_ok_and(|(workspace, _)| workspace.state() == State::Preparing);
    if preparing {
        tokio::spawn(prepare(daemon.clone(), workspace.id, None));
    } else {
        daemon.preparing.lock().unwrap().remove(&workspace.id);
    }
    let (workspace, resumed) = resumed?;
    let mut answer = workspace.to_json();
    answer["resumed"] = resumed;
    Ok(answer)
}

/// The steps to do again put back to pending, held to the services as they are now, or as they were
/// `read`: the workspace as it is then, and `{redone, retried}`.
async fn resume_held(
    daemon: &Daemon,
    workspace: &Workspace,
    read: Option<&[String]>,
) -> Result<(Workspace, Value), Failure> {
    let checkouts = checkouts_now(daemon, workspace).await;
    let redone = missing(workspace, &checkouts)
        .await
        .map_err(|error| Failure::new("unavailable", error))?;
    let resumed = reset(daemon, workspace, redone)?;
    let mut steps = daemon
        .read(|store| store.workspace_by_id(workspace.id))?
        .steps;
    steps.retain(|step| step.state == StepState::Pending);
    if let Ok(project) = projects::load_project(daemon, &workspace.project) {
        let tasks: Vec<String> = steps
            .iter()
            .filter_map(task_of)
            .map(str::to_owned)
            .collect();
        let tasks = tasks.iter().map(String::as_str);
        hold_services(
            &mut steps,
            &services_of_tasks(daemon, &project, tasks, read),
        );
        let actions: Vec<(u32, Action)> = steps
            .into_iter()
            .map(|step| (step.position, step.action))
            .collect();
        daemon.write(|store| {
            store
                .set_step_actions(workspace.id, &actions)
                .map(|()| ((), None))
        })?;
    }
    Ok((
        daemon.read(|store| store.workspace_by_id(workspace.id))?,
        resumed,
    ))
}

/// The task a step runs, when it runs one.
pub fn task_of(step: &Step) -> Option<&str> {
    match &step.action {
        Action::Run { task, .. } => task.as_deref(),
        _ => None,
    }
}

/// [`done_but_missing`] off the runtime's thread, each folder asked on its own: an error when one of
/// them does not answer.
pub async fn missing(workspace: &Workspace, checkouts: &Checkouts) -> Result<Vec<u32>, String> {
    let mut made = Vec::new();
    for step in done(workspace) {
        let place = step.repository.as_deref().unwrap_or(".");
        let files = match step.action {
            Action::Copy { .. } | Action::RootEntries { .. } => {
                let (of, step, checkouts) = (workspace.clone(), step.clone(), checkouts.clone());
                let project = checkouts.project(workspace, place).to_owned();
                let read = move || step_files(&of, &step, &checkouts);
                git::held::read_in(&project, Class::Work, read).await?
            }
            _ => step_files(workspace, step, checkouts),
        };
        made.push((step.position, files));
    }
    git::held::read_in(&workspace.folder, Class::Work, move || gone(made)).await
}

/// Puts back to pending the failed and running steps, and the `redone` ones: `{redone, retried}`.
fn reset(daemon: &Daemon, workspace: &Workspace, redone: Vec<u32>) -> Result<Value, Failure> {
    let retried: Vec<u32> = workspace
        .steps
        .iter()
        .filter(|step| matches!(step.state, StepState::Failed | StepState::Running))
        .map(|step| step.position)
        .collect();
    let counts = json!({"redone": redone.len(), "retried": retried.len()});
    if redone.is_empty() && retried.is_empty() {
        return Ok(counts);
    }
    let positions: Vec<u32> = retried.into_iter().chain(redone).collect();
    let event = with(about(workspace), counts.clone());
    daemon.write(|store| {
        store
            .reset_steps(workspace.id, &positions, ("workspace.resumed", event))
            .map(|event| ((), event))
    })?;
    Ok(counts)
}

/// The done steps, other than runs (never run twice), whose result is gone from the disk.
pub(crate) fn done_but_missing(workspace: &Workspace, checkouts: &Checkouts) -> Vec<u32> {
    let made = done(workspace).map(|step| (step.position, step_files(workspace, step, checkouts)));
    gone(made.collect())
}

fn done(workspace: &Workspace) -> impl Iterator<Item = &Step> {
    let steps = workspace.steps.iter();
    steps.filter(|step| step.state == StepState::Done)
}

/// What the done step `step` made in the workspace, by the project's folder alone: nothing of a run,
/// nor of a step whose sources cannot be read.
fn step_files(workspace: &Workspace, step: &Step, checkouts: &Checkouts) -> Vec<PathBuf> {
    let place = step.repository.as_deref().unwrap_or(".");
    let target = workspace.folder_of(place);
    match &step.action {
        Action::Worktree => vec![target.join(".git")],
        Action::Link { path } => vec![target.join(path)],
        Action::Copy { globs } => {
            let files = copy_sources(&checkouts.of(place), globs).unwrap_or_default();
            files.iter().map(|file| target.join(file)).collect()
        }
        Action::RootEntries { except } => {
            let root = &workspace.folder;
            let names = root_entries(&checkouts.of("."), root, except).unwrap_or_default();
            names.iter().map(|name| root.join(name)).collect()
        }
        Action::Run { .. } => Vec::new(),
    }
}

/// The steps of `made`, each with its files, one of which is no longer there.
fn gone(made: Vec<(u32, Vec<PathBuf>)>) -> Vec<u32> {
    let there = |file: &PathBuf| std::fs::symlink_metadata(file).is_ok();
    made.into_iter()
        .filter(|(_, files)| !files.iter().all(there))
        .map(|(position, _)| position)
        .collect()
}

/// The refusal of an operation on a workspace another one holds: it says which.
pub fn held(daemon: &Daemon, workspace: &Workspace) -> Failure {
    if waits(daemon, workspace.id) {
        return Failure::refused(format!(
            "the removal of the workspace {} of project {} waits for its disk, which is not \
             mounted: the user may mount it, or remove the workspace again to forget it without its disk",
            workspace.name, workspace.project
        ));
    }
    let doing = match daemon
        .removing_workspaces
        .lock()
        .unwrap()
        .contains(&workspace.id)
    {
        true => "removed",
        false => "prepared",
    };
    Failure::refused(format!(
        "workspace {} of project {} is being {doing}: wait until it is done (`flottille \
         workspace show`)",
        workspace.name, workspace.project
    ))
}

/// At the daemon's start, the workspaces left preparing go on, in the background. A failed one
/// waits for the user. A removal cut once it had begun to delete files is finished.
pub fn resume_at_start(daemon: &Arc<Daemon>) {
    let workspaces = match daemon.read(|store| store.workspaces(None)) {
        Ok(workspaces) => workspaces,
        Err(error) => {
            eprintln!("flottille daemon: reading workspaces: {error}");
            return;
        }
    };
    let worktrees = workspaces.iter().flat_map(|w| &w.repositories);
    let brought = worktrees.filter_map(|w| w.brought.clone()).collect();
    tokio::spawn(sweep_snapshots(daemon.clone(), brought, now_ms() / 1000));
    let mut removals = daemon.read(Store::removals).unwrap_or_else(|error| {
        eprintln!("flottille daemon: reading the removals: {error}");
        HashMap::new()
    });
    for workspace in workspaces {
        if let Some(removal) = removals.remove(&workspace.id) {
            finish_removal(daemon, workspace, &removal);
            continue;
        }
        if workspace.state() != State::Preparing {
            continue;
        }
        if let Err(error) = reset(daemon, &workspace, Vec::new()) {
            eprintln!(
                "flottille daemon: resuming {}: {}",
                workspace.name, error.message
            );
            continue;
        }
        daemon.preparing.lock().unwrap().insert(workspace.id);
        tokio::spawn(prepare(daemon.clone(), workspace.id, None));
    }
}

/// Removes the snapshots of launches cut by the last stop, but for those `kept`, which a workspace is
/// still to be given: those of a launch made since `since` are its own.
async fn sweep_snapshots(daemon: Arc<Daemon>, kept: Vec<String>, since: u64) {
    for project in projects::all(&daemon) {
        for repository in &project.repositories {
            let main = main_checkout(&project.folder, &repository.path);
            // One that is not there or does not answer is swept another time.
            let _ = git::bundle::sweep(&main, since, &kept).await;
        }
    }
}

// Removal.

/// The time by the clock the files are dated with, in milliseconds.
pub(crate) fn file_time() -> u64 {
    std::time::UNIX_EPOCH
        .elapsed()
        .map_or(0, |since| since.as_millis() as u64)
}

/// Finishes `removal`, that of `workspace`, which a daemon that stopped cut: held from now on, as
/// any removal holds it. What was written there since it was checked is the user's, and stops it.
fn finish_removal(daemon: &Arc<Daemon>, workspace: Workspace, removal: &Value) {
    let agent = removal["agent"].as_str().map(str::to_owned);
    let moves = agent.clone().filter(|_| removal["moves"] == true);
    let removal = removal.clone();
    daemon.preparing.lock().unwrap().insert(workspace.id);
    daemon
        .removing_workspaces
        .lock()
        .unwrap()
        .insert(workspace.id);
    let hold = Hold {
        workspace: workspace.id,
        _agent: moves
            .as_deref()
            .map(|agent| Removing::new(daemon, agent, &workspace.name)),
        daemon: daemon.clone(),
    };
    let daemon = daemon.clone();
    tokio::spawn(async move {
        let mut moving = match moves {
            Some(agent) => projects::load_project(&daemon, &workspace.project).map(|project| {
                let main = Place::main(&project, project.folder.clone());
                Some(Moving { agent, main })
            }),
            None => Ok(None),
        };
        let mut hold = hold;
        if let Ok(moving) = &mut moving {
            let waited = its_disk(&daemon, &workspace, moving, removal.clone(), hold).await;
            // The user, or an agent, ended the wait: the workspace is forgotten.
            let Some((held, looked)) = waited else {
                return;
            };
            hold = held;
            if let Err(failure) = looked {
                drop(hold);
                not_finished(&daemon, &workspace, agent.as_deref(), &failure.message);
                return;
            }
        }
        let end = async {
            let moving = moving?;
            finish_deletion(
                &daemon,
                &workspace,
                moving.as_ref(),
                agent.as_deref(),
                &removal,
            )
            .await
        };
        let ended = end.await;
        // Let go before it is told: it may be asked again at once.
        drop(hold);
        if let Err(failure) = ended {
            not_finished(&daemon, &workspace, agent.as_deref(), &failure.message);
        }
    });
}

/// Waits for the disk of `workspace`, whose removal was cut, one look at its parent folder at each
/// sweep: `hold` is given back once it can be looked at, with whether it was. Meanwhile it is among
/// `Daemon::waiting_removals`, and a removal asked again takes it from there and ends the wait
/// (`forgotten_without_its_disk`): none is given back. An agent that removed its own workspace
/// waits for nothing: it works in the project's folder from then on.
async fn its_disk(
    daemon: &Arc<Daemon>,
    workspace: &Workspace,
    moving: &mut Option<Moving>,
    mut removal: Value,
    hold: Hold,
) -> Option<(Hold, Result<(), Failure>)> {
    let disk: Option<Disk> = serde_json::from_value(removal["disk"].clone()).unwrap_or_default();
    let mut hold = Some(hold);
    loop {
        let looked = looked_for(workspace, disk.clone()).await;
        if looked != Ok(Presence::Away) {
            let waited = || {
                let mut waiting = daemon.waiting_removals.lock().unwrap();
                waiting
                    .remove(&workspace.id)
                    .map(|waiting: Waiting| waiting.hold)
            };
            let hold = hold.or_else(waited)?;
            return Some((hold, looked.map(|_| ()).map_err(Failure::refused)));
        }
        match hold.take() {
            Some(mut held) => {
                let moved = moving.take();
                if let Some(moving) = &moved {
                    if let Err(failure) = in_main(daemon, workspace, moving, None) {
                        return Some((held, Err(failure)));
                    }
                    removal["moves"] = json!(false);
                    held._agent = None;
                }
                // Before it is told: it may be asked again at once.
                let disk = disk.clone();
                let mut waiting = daemon.waiting_removals.lock().unwrap();
                // Emptied at the stop, once for all (`stop_waiting`).
                if daemon.is_stopping() {
                    drop(waiting);
                    return None;
                }
                waiting.insert(workspace.id, Waiting { hold: held, disk });
                drop(waiting);
                if removal["told"] != true {
                    let agent = removal["agent"].as_str();
                    waits_for_its_disk(daemon, workspace, agent, moved.as_ref());
                }
                // Kept once it is: a stop between the two tells it twice rather than never.
                removal["told"] = json!(true);
                let kept = daemon.write(|store| {
                    store
                        .set_removal(workspace.id, Some(&removal))
                        .map(|()| ((), None))
                });
                if let Err(error) = kept {
                    eprintln!("flottille daemon: that a removal waits is not kept: {error}");
                }
            }
            None if !waits(daemon, workspace.id) => return None,
            None => {}
        }
        tokio::time::sleep(crate::sweep::EVERY).await;
    }
}

/// Whether the folder of `workspace` is there, on its `disk`.
async fn looked_for(workspace: &Workspace, disk: Option<Disk>) -> Result<Presence, String> {
    let folder = workspace.folder.clone();
    let look = move || presence(&folder, disk.as_ref());
    git::held::read_in(&workspace.folder, Class::Read, look).await?
}

/// A removal that waits for the disk of its workspace, among `Daemon::waiting_removals`.
pub struct Waiting {
    hold: Hold,
    disk: Option<Disk>,
}

/// At the daemon's stop, the removals that wait let their workspaces go: they wait again at its
/// next start.
pub(crate) fn stop_waiting(daemon: &Daemon) {
    let waiting = std::mem::take(&mut *daemon.waiting_removals.lock().unwrap());
    // Each takes other locks as it goes.
    drop(waiting);
}

/// Whether the removal of the workspace waits for its disk.
pub(crate) fn waits(daemon: &Daemon, workspace: i64) -> bool {
    let waiting = daemon.waiting_removals.lock().unwrap();
    waiting.contains_key(&workspace)
}

/// The rest of [`finish_removal`], its disk there: the folder is deleted and the workspace
/// forgotten.
async fn finish_deletion(
    daemon: &Arc<Daemon>,
    workspace: &Workspace,
    moving: Option<&Moving>,
    agent: Option<&str>,
    removal: &Value,
) -> Answer {
    let since = removal["since"].as_u64().unwrap_or_default();
    let own: Option<Disk> = serde_json::from_value(removal["own"].clone()).unwrap_or_default();
    let teardown = removal["teardown"].as_array().cloned().unwrap_or_default();
    let folder = workspace.folder.clone();
    let deleting = Arc::new(AtomicBool::new(false));
    let begun = deleting.clone();
    let delete = move || {
        unmounted(&folder)?;
        if let Some(file) = written_since(&folder, since, &[])? {
            return Err(format!(
                "{} was put there since the removal began",
                file.display()
            ));
        }
        let now = Disk::at(&folder).map_err(|error| unreadable(&folder, &error))?;
        if let (Some(own), Some(now)) = (&own, &now)
            && !own.is_folder(now)
        {
            return Err(format!(
                "{} is not the folder that was being removed",
                folder.display()
            ));
        }
        // Past the limit it was given up: nothing is deleted any more.
        if begun.swap(true, Ordering::SeqCst) {
            return Err(format!("{} answered too late", folder.display()));
        }
        crate::test_time::may_hang(&folder.with_extension("deleted"));
        delete_folder(&folder)
    };
    let (told, ended) = oneshot::channel();
    let remove = move || {
        let removed = delete();
        let _ = told.send(removed.clone());
        removed
    };
    let removed = match git::held::read_in(&workspace.folder, Class::Work, remove).await {
        Ok(removed) => removed,
        // It has begun and goes on, the workspace held until it ends.
        Err(_) if deleting.swap(true, Ordering::SeqCst) => {
            still_deleting(daemon, workspace, agent);
            ended
                .await
                .unwrap_or_else(|_| Err("its deletion stopped".to_owned()))
        }
        Err(silent) => Err(silent),
    };
    removed.map_err(Failure::refused)?;
    let checkouts = checkouts_now(daemon, workspace).await;
    forget_copies(workspace, &checkouts).await?;
    gone_for_good(daemon, workspace, moving, teardown, &checkouts).await
}

/// Ends the wait of the removal of `workspace` for its disk, asked again: the workspace is
/// forgotten as if its folder were gone, but its files stay on that disk, and its branches here.
async fn forgotten_without_its_disk(
    daemon: &Arc<Daemon>,
    workspace: &Workspace,
    moving: Option<&Moving>,
) -> Answer {
    crate::travel::forget_laid(daemon, workspace).await;
    let checkouts = checkouts_now(daemon, workspace).await;
    for worktree in &workspace.repositories {
        // The project may be on that disk too: then it lists the copy until git prunes it itself.
        let main = checkouts.of(&worktree.path);
        let _ = git::held::forget_copy(&main, &workspace.folder_of(&worktree.path)).await;
    }
    let mut event = Value::Object(about(workspace));
    event["left"] = json!(workspace.folder);
    match moving {
        Some(moving) => in_main(daemon, workspace, moving, Some(event))?,
        None => daemon.write(|store| {
            store
                .remove_workspace(workspace.id, ("workspace.removed", event))
                .map(|event| ((), event))
        })?,
    }
    let branches: Vec<Value> = workspace
        .repositories
        .iter()
        .filter(|worktree| !worktree.resumed)
        .map(|worktree| {
            json!({"repository": worktree.path, "deleted": false,
                "why": "the workspace was forgotten without its disk"})
        })
        .collect();
    Ok(json!({
        "removed": workspace.name,
        "project": workspace.project,
        "branch": workspace.branch,
        "branches": branches,
        "teardown": [],
        "left": workspace.folder,
    }))
}

/// Where the files stay of a workspace that was removed without its disk, as a sentence led by a
/// space; none when its folder is gone, which `removed`, the answer of its removal, says.
pub fn left_said(removed: &Value) -> Option<String> {
    let left = removed["left"].as_str()?;
    Some(format!(
        " The disk it is on is not mounted: its files stay in {left} if the disk comes back."
    ))
}

/// A folder as its disk tells it from any other: of a folder's parent, the disk that folder is on.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub(crate) struct Disk {
    device: u64,
    inode: u64,
    /// When it was made, in nanoseconds; none where the disk does not say, or says 0.
    made: Option<u64>,
}

impl Disk {
    /// The disk of `folder`, there or not; none when its parent is not.
    pub(crate) fn of(folder: &Path) -> std::io::Result<Option<Disk>> {
        Self::at(folder.parent().unwrap_or(folder))
    }

    /// `folder` itself; none when it is not there.
    fn at(folder: &Path) -> std::io::Result<Option<Disk>> {
        use std::os::unix::fs::MetadataExt as _;
        let meta = match std::fs::metadata(folder) {
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(None),
            meta => meta?,
        };
        let made = meta.created().ok();
        let made = made.and_then(|made| made.duration_since(std::time::UNIX_EPOCH).ok());
        Ok(Some(Disk {
            device: meta.dev(),
            inode: meta.ino(),
            made: made.map(|made| made.as_nanos() as u64),
        }))
    }

    /// Whether `now` is on this disk. Its number may change with each mount: the very folder then
    /// tells it.
    fn is(&self, now: &Disk) -> bool {
        self.device == now.device || self.is_folder(now)
    }

    /// Whether `now` is this very folder: by its inode alone where the disk gives no date.
    fn is_folder(&self, now: &Disk) -> bool {
        let made = |disk: &Disk| disk.made.filter(|made| *made != 0);
        self.inode == now.inode
            && made(self)
                .zip(made(now))
                .is_none_or(|(before, now)| before == now)
    }
}

#[derive(Debug, PartialEq)]
pub(crate) enum Presence {
    There,
    Gone,
    /// Its disk is not mounted: whether it is there is not known.
    Away,
}

/// Whether `folder`, which was on `disk` when that was kept, is still there; an error when it
/// cannot be looked at.
pub(crate) fn presence(folder: &Path, disk: Option<&Disk>) -> Result<Presence, String> {
    let failed = |error: std::io::Error| format!("cannot read {}: {error}", folder.display());
    let now = Disk::of(folder).map_err(failed)?;
    if !now.is_some_and(|now| disk.is_none_or(|disk| disk.is(&now))) {
        return Ok(Presence::Away);
    }
    match std::fs::symlink_metadata(folder) {
        Ok(_) => Ok(Presence::There),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(Presence::Gone),
        Err(error) => Err(failed(error)),
    }
}

/// What is mounted at `folder` or in it, whenever it was: another disk, or a folder of this one,
/// which a deletion never goes through.
pub(crate) fn mounted(folder: &Path) -> Result<Option<PathBuf>, String> {
    let real = match folder.canonicalize() {
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(None),
        real => real.map_err(|error| unreadable(folder, &error))?,
    };
    let point = crate::pushed::mounted_in(&real)?.into_iter().next();
    Ok(point.map(|point| match point.strip_prefix(&real) {
        Ok(inside) if inside.as_os_str().is_empty() => folder.to_owned(),
        Ok(inside) => folder.join(inside),
        Err(_) => point,
    }))
}

/// Refused while something is mounted in `folder`.
fn unmounted(folder: &Path) -> Result<(), String> {
    match mounted(folder)? {
        None => Ok(()),
        Some(point) => Err(format!(
            "a disk or a folder is mounted at {}, which is never deleted: unmount it first",
            point.display()
        )),
    }
}

/// The first of `at` and what it holds that was put there at `since` or later, never through a
/// link. A file moved, copied or unpacked there may keep an old date, never an old change of its
/// inode, which no program sets. Nor does a folder moved there: only its inode changed, when one
/// the deletion took something from was modified too. The folders `but` are not looked at.
pub(crate) fn written_since(
    at: &Path,
    since: u64,
    but: &[PathBuf],
) -> Result<Option<PathBuf>, String> {
    use std::os::unix::fs::MetadataExt as _;
    if but.iter().any(|but| but == at) {
        return Ok(None);
    }
    let failed = |error: std::io::Error| format!("cannot read {}: {error}", at.display());
    let meta = match std::fs::symlink_metadata(at) {
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(None),
        meta => meta.map_err(failed)?,
    };
    let past = |seconds: i64, nanoseconds: i64| {
        seconds * 1000 + nanoseconds / 1_000_000 >= since.min(i64::MAX as u64) as i64
    };
    let modified = past(meta.mtime(), meta.mtime_nsec());
    let changed = past(meta.ctime(), meta.ctime_nsec());
    let put = match meta.is_dir() {
        true => changed && !modified,
        false => changed || modified,
    };
    if put {
        return Ok(Some(at.to_owned()));
    }
    if meta.is_dir() {
        for entry in std::fs::read_dir(at).map_err(failed)? {
            if let Some(put) = written_since(&entry.map_err(failed)?.path(), since, but)? {
                return Ok(Some(put));
            }
        }
    }
    Ok(None)
}

/// The removal of `workspace` stopped: a daemon that starts does not go on with it. Unless this one
/// is stopping, which is what stopped it.
fn given_up(daemon: &Daemon, workspace: &Workspace) {
    if daemon.is_stopping() {
        return;
    }
    let kept = daemon.write(|store| store.set_removal(workspace.id, None).map(|()| ((), None)));
    if let Err(error) = kept {
        eprintln!(
            "flottille daemon: the removal of the workspace {} of project {} is not forgotten: \
             {error}",
            workspace.name, workspace.project
        );
    }
}

/// A removal whose end came after its answer, or after a restart, and failed: it goes on no more,
/// and `agent`, which asked for it, is told, or the user when none did or it has ended.
fn not_finished(daemon: &Arc<Daemon>, workspace: &Workspace, agent: Option<&str>, why: &str) {
    let said = format!(
        "The removal of the workspace {} of project {} did not finish",
        workspace.name, workspace.project
    );
    eprintln!("flottille daemon: {said}: {why}");
    if daemon.is_stopping() {
        return;
    }
    given_up(daemon, workspace);
    let body = format!(
        "{said}: {why}. The workspace is still listed, what was deleted of it is gone: once that \
         is settled, ask for its removal again."
    );
    tell_of_removal(daemon, workspace, agent, why, &body);
}

/// A removal cut by a restart whose deletion outlasts its limit: it goes on, which is told as
/// [`not_finished`] tells.
fn still_deleting(daemon: &Arc<Daemon>, workspace: &Workspace, agent: Option<&str>) {
    let why = format!(
        "{} is still being deleted, its removal goes on: is it on a slow disk or a network folder \
         that is gone?",
        workspace.folder.display()
    );
    eprintln!("flottille daemon: {why}");
    if daemon.is_stopping() {
        return;
    }
    let body = format!(
        "The removal of the workspace {} of project {}, which a restart cut, takes long: {why} \
         Nothing starts in the workspace until that ends; it is then removed, with nothing more \
         to ask.",
        workspace.name, workspace.project
    );
    tell_of_removal(daemon, workspace, agent, &why, &body);
}

/// Tells that a removal cut by a restart waits for the disk of its folder: the user, who alone can
/// mount it, and `agent`, which asked for the removal and may have `moved`.
fn waits_for_its_disk(
    daemon: &Arc<Daemon>,
    workspace: &Workspace,
    agent: Option<&str>,
    moved: Option<&Moving>,
) {
    let why = format!(
        "it is on a disk that is not mounted: mount it, or remove it again to forget it without \
         its disk ({})",
        workspace.folder.display()
    );
    eprintln!("flottille daemon: {why}");
    let mut body = format!(
        "The removal of the workspace {} of project {}, which a restart cut, waits for its disk, which \
         is not mounted ({}). There is nothing for you to do: the user is told, and it goes on by \
         itself once the disk is back. Nothing starts in the workspace meanwhile.",
        workspace.name,
        workspace.project,
        workspace.folder.display()
    );
    if let Some(moved) = moved {
        body.push_str(&format!(
            " You now work in the project's folder (main), {}: your paths and commands start there.",
            moved.main.root.display()
        ));
    }
    tell_of_removal(daemon, workspace, None, &why, "");
    if let Some(agent) = agent.filter(|agent| goes_on(daemon, agent)) {
        deliver_of_removal(daemon, agent, &body);
    }
}

/// Whether `agent` has not ended.
fn goes_on(daemon: &Daemon, agent: &str) -> bool {
    daemon
        .read(|store| store.agent(agent))
        .ok()
        .flatten()
        .is_some_and(|agent| !agent.state.is_final())
}

fn deliver_of_removal(daemon: &Arc<Daemon>, agent: &str, body: &str) {
    crate::deliveries::deliver(
        daemon,
        agent,
        "workspace-removal",
        None,
        body,
        flottille_core::approval::BETWEEN_TURNS,
    );
}

/// Tells `agent` the `body` on its removal of `workspace`, or the user `why` when none asked for it
/// or it has ended.
fn tell_of_removal(
    daemon: &Arc<Daemon>,
    workspace: &Workspace,
    agent: Option<&str>,
    why: &str,
    body: &str,
) {
    let told = agent.filter(|agent| goes_on(daemon, agent));
    let _ = daemon.emit(
        "workspace.removal_failed",
        json!({"project": workspace.project, "workspace": workspace.name, "agent": told,
            "why": why}),
    );
    if let Some(agent) = told {
        deliver_of_removal(daemon, agent, body);
    }
}

async fn remove(daemon: Arc<Daemon>, asked: WorkspaceRemove) -> Answer {
    let WorkspaceRemove {
        project,
        name,
        steps,
    } = asked;
    let asked = WorkspaceName { project, name };
    removed(daemon, asked, None, None, None, None, steps.as_deref()).await
}

/// The agent removing the workspace it works in: it then works in `main`.
#[derive(Clone)]
struct Moving {
    agent: String,
    main: Place,
}

/// Removes the workspace; with `approved`, the losses the user's answer to an agent's request
/// said to discard, even what would be lost: as long as it is exactly what it finds. `moving`,
/// the agent that works in it, which then works in the project's folder. `by`, the agent that
/// removes it and the root of its tree; `None` for the user. `digest`, the workspace's state
/// as the user was shown it: it is removed only if it is still that.
async fn removed(
    daemon: Arc<Daemon>,
    asked: WorkspaceName,
    approved: Option<&[String]>,
    digest: Option<&str>,
    moving: Option<&Moving>,
    by: Option<By<'_>>,
    steps: Option<&[String]>,
) -> Answer {
    let workspace = find(&daemon, &asked)?;
    let waiting = |waiting: &Waiting| waiting.disk.clone();
    let waiting = daemon
        .waiting_removals
        .lock()
        .unwrap()
        .get(&workspace.id)
        .map(waiting);
    if let Some(disk) = waiting {
        // The disk may be back since the last look: then its files go, as was asked.
        let away = looked_for(&workspace, disk)
            .await
            .map_err(Failure::refused)?
            == Presence::Away;
        if !away {
            return Err(Failure::refused(format!(
                "the disk of the workspace {} of project {} is mounted again: its removal goes \
                 on, with nothing more to ask",
                workspace.name, workspace.project
            )));
        }
        let waited = daemon
            .waiting_removals
            .lock()
            .unwrap()
            .remove(&workspace.id);
        let Some(_held) = waited else {
            return Err(Failure::refused(format!(
                "the removal of the workspace {} of project {} waits no more: another request \
                 has just ended its wait, with nothing more to ask",
                workspace.name, workspace.project
            )));
        };
        let forgotten = forgotten_without_its_disk(&daemon, &workspace, moving).await;
        if forgotten.is_err() {
            given_up(&daemon, &workspace);
        }
        return forgotten;
    }
    let chosen = chosen_teardown(&workspace, steps)?;
    // Held for the whole removal, so that no preparation and no agent starts meanwhile.
    if !daemon.preparing.lock().unwrap().insert(workspace.id) {
        return Err(held(&daemon, &workspace));
    }
    daemon
        .removing_workspaces
        .lock()
        .unwrap()
        .insert(workspace.id);
    let hold = Arc::new(Hold {
        workspace: workspace.id,
        _agent: moving.map(|moving| Removing::new(&daemon, &moving.agent, &workspace.name)),
        daemon,
    });
    let removal = remove_held(&hold, &workspace, approved, digest, moving, by, &chosen);
    // A look of its own, whatever was looked at before: what runs in the workspace was being
    // stopped meanwhile, and may have made a repository in it.
    LOOK.scope(Default::default(), Box::pin(removal)).await
}

/// What keeps a workspace being removed from everything else: no preparation and no agent starts in
/// it, and the agent whose own it is starts and writes nothing. Let go with the last that holds it:
/// the removal, or its end when the folder's deletion outlasts its limit (`taken_apart`).
pub struct Hold {
    daemon: Arc<Daemon>,
    workspace: i64,
    _agent: Option<Removing>,
}

impl Drop for Hold {
    fn drop(&mut self) {
        let removing = &self.daemon.removing_workspaces;
        removing.lock().unwrap().remove(&self.workspace);
        let preparing = &self.daemon.preparing;
        preparing.lock().unwrap().remove(&self.workspace);
    }
}

/// The agent that removes a workspace, and the root of its tree.
#[derive(Clone, Copy)]
struct By<'a> {
    agent: &'a str,
    ours: &'a str,
}

/// The refusal of a removal while something works in the workspace (`in_use`).
fn refuse_in_use(
    daemon: &Daemon,
    workspace: &Workspace,
    by: Option<By<'_>>,
) -> Result<(), Failure> {
    let used = in_use(daemon, workspace, by)?;
    if used.is_empty() {
        return Ok(());
    }
    Err(Failure::refused(format!(
        "the workspace {} of project {} is not removed, nothing was touched: {}; they end first",
        workspace.name,
        workspace.project,
        used.join("; ")
    )))
}

/// What works in the workspace but the agent `by` removing it: the other agents not ended, of
/// its tree or not (a tree's agent loses its place as well), and the command runs still running
/// outside its tree (`docs/design.md` §5.1), each as a sentence. For the user, every agent not
/// ended and every command run.
fn in_use(
    daemon: &Daemon,
    workspace: &Workspace,
    by: Option<By<'_>>,
) -> Result<Vec<String>, Failure> {
    let theirs = |agent: &str| by.is_none_or(|by| tree::root_of(daemon, agent) != by.ours);
    let mut used = Vec::new();
    for agent in daemon.read(Store::agents)? {
        if agent.project == workspace.project
            && agent.workspace.as_deref() == Some(workspace.name.as_str())
            // An agent ended whose process lives still works in it.
            && (!agent.state.is_final() || crate::agents::stopping(daemon, &agent.id))
            && by.is_none_or(|by| agent.id != by.agent)
        {
            let whose = match (by, theirs(&agent.id)) {
                (None, _) => "",
                (Some(_), true) => ", outside this agent's tree,",
                (Some(_), false) => ", of this agent's tree,",
            };
            used.push(format!("the agent {}{whose} works in it", agent.id));
        }
    }
    for run in daemon.read(Store::running_runs)? {
        if run.folder.starts_with(&workspace.folder) && run.agent.as_deref().is_none_or(theirs) {
            used.push(format!(
                "the command run {} ({}) runs in it",
                run.id, run.line
            ));
        }
    }
    Ok(used)
}

/// What removing a workspace would find: its worktrees made, what would be lost, each as a
/// sentence, and the links Flottille made that `git status` shows.
struct Checked<'a> {
    made: Vec<&'a Worktree>,
    problems: Vec<String>,
    /// How many of `problems` are commits on no remote; the others are work not committed.
    unpushed: usize,
    ours: Vec<PathBuf>,
    /// The worktrees (their paths) holding uncommitted work of another machine's agent, laid with
    /// its launch and still as it was laid: no loss, though git counts it as a change.
    laid: Vec<String>,
    /// The worktrees (their paths) git does not remove unforced for the repositories standing in
    /// them, each with those: read apart, and holding nothing to lose where nothing is said.
    holding: Vec<(String, Vec<PathBuf>)>,
}

/// What removing the workspace `name` of the project would lose, each as a sentence: nothing when
/// it loses nothing. For the request of an agent's removal, which says it.
pub async fn losses(daemon: &Daemon, project: &str, name: &str) -> Result<Vec<String>, Failure> {
    let asked = WorkspaceName {
        project: project.to_owned(),
        name: name.to_owned(),
    };
    let workspace = find(daemon, &asked)?;
    Ok(checked(daemon, &workspace, None).await?.problems)
}

/// What removing the workspace would lose, as `losses` says it, and its state for the removal of
/// its project: `clean`, `uncommitted` (work not committed, whatever else) or `unpushed` (only
/// commits on no remote). The repositories standing in it are read until `by`, or as long as a
/// removal reads them: what one not read by then holds is not known, and it is said whole.
pub async fn loss_state(
    daemon: &Daemon,
    workspace: &Workspace,
    by: Option<tokio::time::Instant>,
) -> Result<(&'static str, Vec<String>), Failure> {
    let checked = checked(daemon, workspace, by).await?;
    let state = match (checked.problems.len(), checked.unpushed) {
        (0, _) => "clean",
        (all, unpushed) if all == unpushed => "unpushed",
        _ => "uncommitted",
    };
    Ok((state, checked.problems))
}

/// The user's removal of a workspace with its project: `workspace.remove`'s, and with
/// `discard`, what would be lost too, as long as it is exactly what `loss_state` said and the
/// workspace's `digest` is still the one shown.
pub async fn remove_with_project(
    daemon: Arc<Daemon>,
    workspace: &Workspace,
    discard: Option<(&[String], &str)>,
) -> Answer {
    let asked = WorkspaceName {
        project: workspace.project.clone(),
        name: workspace.name.clone(),
    };
    let (approved, digest) = discard.unzip();
    removed(daemon, asked, approved, digest, None, None, None).await
}

/// The work of the workspace as read now: each worktree's commit, what `git status` says and the
/// content of each file it names. The losses' sentences cannot tell a file not committed from
/// the same file with more written in it; two equal digests can.
pub async fn digest(daemon: &Daemon, workspace: &Workspace) -> Result<String, Failure> {
    Ok(states(daemon, workspace).await?.digest)
}

/// A workspace's state as `digest` names it, and as a Flottille of before #2217 did.
pub struct States {
    pub digest: String,
    /// Without what is in no repository, nor what a repository standing in another holds.
    pub before: String,
    /// The files in no repository, below the workspace's folder: what `before` leaves out.
    pub loose: Vec<String>,
}

pub async fn states(daemon: &Daemon, workspace: &Workspace) -> Result<States, Failure> {
    let (mut read, mut before) = (String::new(), String::new());
    let standing = standing(workspace).await?;
    let copies: Vec<PathBuf> = workspace
        .repositories
        .iter()
        .map(|worktree| workspace.folder_of(&worktree.path))
        .collect();
    let made = made_of(workspace)
        .await
        .map_err(|error| cannot_check(&workspace.name, &error))?;
    let mut told: Vec<PathBuf> = Vec::new();
    for worktree in &workspace.repositories {
        let dir = workspace.folder_of(&worktree.path);
        if !made.contains(&dir) {
            continue;
        }
        // An unborn branch has no commit: git says nothing, which is what it is.
        let head = git::run(
            &dir,
            &["rev-parse", "--verify", "--quiet", "HEAD"],
            Class::Read,
        )
        .await
        .map_err(|error| cannot_check(&worktree.path, &error))?
        .stdout;
        let status = git::output(
            &dir,
            &["status", "--porcelain=v1", "-z", "--untracked-files=all"],
            Class::Work,
        )
        .await
        .map_err(|error| cannot_check(&worktree.path, &error))?;
        let mut files = Vec::new();
        let mut entries = status.split('\0').filter(|entry| !entry.is_empty());
        while let Some(entry) = entries.next() {
            let (code, path) = entry.split_at(3.min(entry.len()));
            if code.starts_with(['R', 'C']) {
                entries.next();
            }
            files.push(dir.join(path));
        }
        told.extend(files.iter().map(|file| file.components().collect()));
        let but = copies.clone();
        let contents = move || {
            files
                .iter()
                .map(|file| match std::fs::symlink_metadata(file) {
                    // Another repository: its files, and where its commits are.
                    Ok(meta) if meta.is_dir() => {
                        repository_state(file, &but).map(|state| (state, true))
                    }
                    Ok(meta) if meta.is_symlink() => std::fs::read_link(file)
                        .map(|target| (format!("link {}", target.display()), false))
                        .map_err(|error| error.to_string()),
                    Ok(meta) if meta.is_file() => std::fs::File::open(file)
                        .and_then(|mut file| crate::files::sha256_of(&mut file))
                        .map(|hash| (hash, false))
                        .map_err(|error| error.to_string()),
                    // Gone: `git status` said it already.
                    _ => Ok(("-".to_owned(), false)),
                })
                .collect::<Result<Vec<(String, bool)>, String>>()
        };
        let contents = git::held::read_in(&workspace.folder, Class::Work, contents)
            .await
            .and_then(|contents| contents)
            .map_err(|error| cannot_check(&worktree.path, &error))?;
        let said = |contents: Vec<&str>| {
            format!(
                "{}\0{head}\0{status}\0{}\0",
                worktree.path,
                contents.join("\0")
            )
        };
        read.push_str(&said(
            contents.iter().map(|(now, _)| now.as_str()).collect(),
        ));
        before.push_str(&said(
            contents
                .iter()
                .map(|(now, nested)| if *nested { "-" } else { now.as_str() })
                .collect(),
        ));
    }
    // A repository no `git status` says (ignored, or linked and on the commit it is linked at): in
    // both states, since one named before the card said it is not what is there.
    let around = standing.around;
    let untold: Vec<PathBuf> = standing
        .nested
        .into_iter()
        .filter(|path| !told.contains(path))
        .collect();
    let untold = move || {
        untold
            .iter()
            .map(|path| {
                let state = repository_state(path, &copies)?;
                Ok(format!("{}\0{state}\0", path.display()))
            })
            .collect::<Result<String, String>>()
    };
    let untold = git::held::read_in(&workspace.folder, Class::Work, untold)
        .await
        .and_then(|untold| untold)
        .map_err(|error| cannot_check(&workspace.name, &error))?;
    for state in [&mut read, &mut before] {
        state.push_str(&untold);
        // Its files are among those in no repository, below.
        if around {
            state.push_str("around\0");
        }
    }
    // What is in no repository is said by folder: another file in the place of one is no longer
    // what was shown (#2217).
    let of = workspace.clone();
    let folders = project_folders(daemon, workspace);
    let state = move || outside_state(&of, &folders, &copies_made(&of));
    let (outside, loose) = git::held::read_in(&workspace.folder, Class::Work, state)
        .await
        .and_then(|state| state)
        .map_err(Failure::refused)?;
    read.push_str(&outside);
    Ok(States {
        digest: crate::files::sha256(read.as_bytes()),
        before: crate::files::sha256(before.as_bytes()),
        loose,
    })
}

/// What a removal of the workspace finds; `by` as [`loss_state`] has it.
async fn checked<'a>(
    daemon: &Daemon,
    workspace: &'a Workspace,
    by: Option<tokio::time::Instant>,
) -> Result<Checked<'a>, Failure> {
    let copies = made_of(workspace)
        .await
        .map_err(|error| cannot_check(&workspace.name, &error))?;
    let made: Vec<&Worktree> = workspace
        .repositories
        .iter()
        .filter(|r| copies.contains(&workspace.folder_of(&r.path)))
        .collect();
    // What matters is said first, for all the repositories: the commits that are nowhere else, the
    // tracked files changed, then what git does not track (#2217).
    let (mut commits_alone, mut tracked, mut untracked) = (Vec::new(), Vec::new(), Vec::new());
    let standing = standing(workspace).await?;
    let by = by.unwrap_or_else(|| tokio::time::Instant::now() + nested_limit());
    let mut holding = Vec::new();
    let all = copies.clone();
    let folders = project_folders(daemon, workspace);
    let outside = {
        let of = workspace.clone();
        let (standing, folders) = (standing.clone(), folders.clone());
        let lost = move || outside_worktrees(&of, &folders, &copies, &standing);
        git::held::read_in(&workspace.folder, Class::Work, lost)
            .await
            .and_then(|lost| lost)
            .map_err(Failure::refused)?
    };
    let mut ours = Vec::new();
    let mut unpushed = 0;
    let mut read = None;
    let heads = heads(workspace).await;
    // A workspace made of another machine's launch: what went back there is that machine's now,
    // and so is the uncommitted work laid with it, as long as it is still as it was laid.
    let returned = crate::travel::returned(daemon, workspace);
    let laid_with = crate::travel::laid(daemon, workspace);
    let mut laid = Vec::new();
    for worktree in &made {
        let dir = workspace.folder_of(&worktree.path);
        let mut sent = Vec::new();
        for (_, tip) in returned.iter().filter(|(path, _)| *path == worktree.path) {
            if commit_of(&dir, tip).await.ok().flatten().is_some() {
                sent.push(tip.as_str());
            }
        }
        let head = workspace
            .repositories
            .iter()
            .position(|r| r.path == worktree.path)
            .map_or(&Head::Unknown, |at| &heads[at]);
        let on = match head {
            Head::Detached(hash) => format!("on no branch (detached at {hash})"),
            head => format!("kept on its branch {}", head.branch_or(&workspace.branch)),
        };
        let (mut changes, links) = own_changes(workspace, &folders, &made, &dir)
            .await
            .map_err(|error| cannot_check(&worktree.path, &error))?;
        ours.extend(links);
        // One standing in the copy is read apart, whatever git says of it: ignored, it says nothing.
        // One around the copy holds none of its losses: they are its own.
        let in_it: Vec<PathBuf> = standing
            .nested
            .iter()
            .filter(|path| path.starts_with(&dir))
            .cloned()
            .collect();
        let own: Vec<PathBuf> = in_it
            .iter()
            .filter(|path| holder_of(&all, path) == Some(&dir))
            .cloned()
            .collect();
        let copy = (dir.as_path(), worktree.base.commit.as_str());
        let (lost, holds) = nested_lost(workspace, &all, &own, Some(copy), by).await;
        if holds {
            holding.push((worktree.path.clone(), own));
        }
        // What the copy itself tracks there (the commit it links) is its own, unless all goes.
        changes.retain(|(code, path)| {
            let file = dir.join(path);
            !inside(&in_it, &file) || (code != "?? " && !inside(&lost.whole, &file))
        });
        let snapshot = laid_with
            .iter()
            .find(|(path, _)| *path == worktree.path)
            .map(|(_, snapshot)| snapshot.as_str());
        let as_laid = match snapshot {
            Some(snapshot) => as_laid(&dir, snapshot, &changes).await,
            None => vec![false; changes.len()],
        };
        let (mut changed, mut new, mut nested) = (Vec::new(), Vec::new(), Vec::new());
        for ((code, path), as_laid) in changes.iter().zip(as_laid) {
            if as_laid {
                if !laid.contains(&worktree.path) {
                    laid.push(worktree.path.clone());
                }
                continue;
            }
            match code.as_str() {
                // Another repository, which `git status` gives as one folder.
                "?? " if path.ends_with('/') => nested.push(path.as_str()),
                "?? " => new.push(path.as_str()),
                _ => changed.push(path.as_str()),
            }
        }
        let within = match worktree.path.as_str() {
            "." => String::new(),
            repository => format!("{repository}/"),
        };
        for path in nested {
            commits_alone.push(nested_repository(&within, path));
        }
        commits_alone.extend(lost.commits);
        tracked.extend(not_committed(&within, by_folder(&changed)));
        tracked.extend(lost.tracked);
        untracked.extend(lost.untracked);
        if !new.is_empty() {
            let known = match new.iter().any(|path| path.contains('/')) {
                true => git::output(&dir, &["ls-files", "-z"], Class::Read)
                    .await
                    .map_err(|error| cannot_check(&worktree.path, &error))?,
                false => String::new(),
            };
            untracked.extend(not_committed(&within, by_untracked_folder(&new, &known)));
        }
        // A repository with no remote keeps its work on its own branches: a commit is safe once
        // another branch holds it.
        let remotes = git::output(&dir, &["remote"], Class::Read)
            .await
            .map_err(|error| cannot_check(&worktree.path, &error))?;
        let exclude = format!("--exclude={}", head.branch_or(&workspace.branch));
        let (elsewhere, nowhere): (&[&str], _) = match remotes.trim().is_empty() {
            true => (&[&exclude, "--branches"], "no other branch"),
            false => (&["--remotes"], "no remote"),
        };
        // What the workspace started from is not its own work, wherever that base came from.
        let base = worktree.base.commit.as_str();
        let log = [
            &["log", "--format=%h %s", "HEAD", "--not"][..],
            elsewhere,
            &[base],
            &sent,
        ]
        .concat();
        let commits = git::output(&dir, &log, Class::Read)
            .await
            .map_err(|error| cannot_check(&worktree.path, &error))?;
        let commits: Vec<&str> = commits.lines().filter(|line| !line.is_empty()).collect();
        // A squash-merged branch whose remote branch the forge deleted and a fetch pruned: its
        // commits are on no remote, yet they are what the merged pull request took.
        let mut merged = false;
        if !commits.is_empty() && !remotes.trim().is_empty() {
            let read = match &mut read {
                Some(read) => read,
                None => {
                    let checkouts = checkouts_now(daemon, workspace).await;
                    read.insert(forge_read(daemon, workspace, &checkouts).await)
                }
            };
            if let Some(head) =
                merged_pull(read, &worktree.path).and_then(|p| p.head_commit.as_deref())
            {
                merged = none_beyond(&dir, &log, &worktree.base.remote, head).await;
            }
        }
        // Merged into, or contained in, another local branch: integrated there, not lost.
        if !commits.is_empty() && !merged && !remotes.trim().is_empty() {
            let own = head.branch_or(&workspace.branch);
            merged = integrated_into(&dir, "HEAD", own).await.is_some();
        }
        if !commits.is_empty() && !merged {
            unpushed += 1;
            commits_alone.push(format!(
                "{} has commits on {nowhere}, {on} ({}): {}",
                worktree.path,
                counted(commits.len()),
                first_of(&commits)
            ));
        }
        // The branch recorded, left by a switch, may still hold work of its own.
        let recorded = format!("refs/heads/{}", workspace.branch);
        if head.branch_or(&workspace.branch) != workspace.branch
            && commit_of(&dir, &recorded).await.ok().flatten().is_some()
        {
            let exclude = format!("--exclude={}", workspace.branch);
            let elsewhere: &[&str] = match remotes.trim().is_empty() {
                true => &[&exclude, "--branches"],
                false => &["--remotes"],
            };
            let log = [
                &["log", "--format=%h %s", &recorded, "--not"][..],
                elsewhere,
                &[base],
                &sent,
            ]
            .concat();
            let left = git::output(&dir, &log, Class::Read)
                .await
                .map_err(|error| cannot_check(&worktree.path, &error))?;
            let left: Vec<&str> = left.lines().filter(|line| !line.is_empty()).collect();
            // What a merged pull request took is no more lost on a branch the worktree left: that
            // of the branch it is on now, when it was read, else the recorded one's own.
            let mut merged = false;
            if !left.is_empty() && !remotes.trim().is_empty() {
                let remote = &worktree.base.remote;
                let head = read
                    .as_ref()
                    .and_then(|read| merged_pull(read, &worktree.path))
                    .and_then(|pull| pull.head_commit.as_deref());
                if let Some(head) = head {
                    merged = none_beyond(&dir, &log, remote, head).await;
                }
                if !merged && let Some(head) = merged_head(daemon, workspace, worktree).await {
                    merged = none_beyond(&dir, &log, remote, &head).await;
                }
            }
            if !left.is_empty() && !merged {
                unpushed += 1;
                commits_alone.push(format!(
                    "{} has commits on {nowhere}, kept on its branch {} ({}): {}",
                    worktree.path,
                    workspace.branch,
                    counted(left.len()),
                    first_of(&left)
                ));
            }
        }
    }
    let beside: Vec<PathBuf> = standing
        .nested
        .iter()
        .filter(|path| holder_of(&all, path).is_none())
        .cloned()
        .collect();
    let (lost, _) = nested_lost(workspace, &all, &beside, None, by).await;
    commits_alone.extend(lost.commits);
    tracked.extend(lost.tracked);
    untracked.extend(lost.untracked);
    if standing.around {
        commits_alone.push(nested_repository("", "./"));
    }
    let problems = losses_said(commits_alone, [tracked, untracked, outside].concat());
    Ok(Checked {
        made,
        problems,
        unpushed,
        ours,
        laid,
        holding,
    })
}

/// How long the repositories standing in a workspace are read for, all together: past it, what one
/// holds is not known.
fn nested_limit() -> Duration {
    crate::test_time::tuned("FLOTTILLE_TEST_NESTED_MS", Duration::from_secs(60))
}

/// The copy of `copies` that `path` is in, the deepest.
fn holder_of<'a>(copies: &'a [PathBuf], path: &Path) -> Option<&'a PathBuf> {
    copies
        .iter()
        .filter(|copy| path.starts_with(copy))
        .max_by_key(|copy| copy.components().count())
}

/// What the repositories standing in a workspace would lose with it, said as its own is.
#[derive(Default)]
struct NestedLost {
    commits: Vec<String>,
    tracked: Lost,
    untracked: Lost,
    /// Those that go whole: what they hold is not known, or is all their own.
    whole: Vec<PathBuf>,
}

/// What the repositories `nested`, and those in them, would lose, read until `by`: in `copy` (its
/// folder, and the commit the workspace started from there), or beside the `copies`. Then whether
/// git refuses to remove that copy unforced for them.
async fn nested_lost(
    workspace: &Workspace,
    copies: &[PathBuf],
    nested: &[PathBuf],
    copy: Option<(&Path, &str)>,
    by: tokio::time::Instant,
) -> (NestedLost, bool) {
    let mut lost = NestedLost::default();
    let mut holds = !nested.is_empty();
    // Where the git folders of a copy's submodules are; it goes with the copy.
    let mut modules = None;
    if let Some((dir, _)) = copy
        && let Ok(git) = git::output(dir, &["rev-parse", "--absolute-git-dir"], Class::Read).await
    {
        modules = Some(Path::new(git.trim_end_matches('\n')).join("modules"));
    }
    // A remote in one of these goes with the workspace, and keeps nothing.
    let going: Vec<PathBuf> = std::iter::once(workspace.folder.clone())
        .chain(modules.clone())
        .collect();
    let top = copy.map_or(workspace.folder.as_path(), |(dir, _)| dir);
    let mut holders = VecDeque::from([(top.to_owned(), modules, nested.to_vec())]);
    while let Some((holder, modules, nested)) = holders.pop_front() {
        let linking = copy.filter(|(dir, _)| *dir == holder);
        let mut known = HashSet::new();
        for path in nested {
            let (at, from) = (path.clone(), modules.clone());
            let git = move || git::nested::git_of(&at, from.as_deref());
            let git = git::held::read_in(&path, Class::Read, git).await;
            let git = git.ok().flatten();
            known.extend(git.clone());
            let said = below(workspace, &path);
            // Named so that a line of its commits would pass for another; around a copy, whose
            // files are not its own.
            let apart = said.contains(": ")
                || said.contains(" has commits on ")
                || copies.iter().any(|copy| copy.starts_with(&path));
            let read = match &git {
                Some(git) if !apart => {
                    let read = nested_read(&path, git, linking, &going);
                    tokio::time::timeout_at(by, read).await.ok()
                }
                _ => None,
            };
            let Some(Ok((found, inner))) = read else {
                lost.commits.push(nested_repository("", &said));
                lost.whole.push(path);
                continue;
            };
            if !found.commits.is_empty() {
                let commits: Vec<&str> = found.commits.iter().map(String::as_str).collect();
                lost.commits.push(format!(
                    "{said} has commits on no remote ({}): {}",
                    counted(commits.len()),
                    first_of(&commits)
                ));
            }
            let changed: Vec<&str> = found.changed.iter().map(String::as_str).collect();
            lost.tracked
                .extend(not_committed(&said, by_folder(&changed)));
            let new: Vec<&str> = found
                .new
                .iter()
                .map(String::as_str)
                .filter(|new| !inside(&inner, &path.join(new)))
                .collect();
            let new = by_untracked_folder(&new, &found.tracked);
            lost.untracked.extend(not_committed(&said, new));
            holders.push_back((path, git.map(|git| git.join("modules")), inner));
        }
        // A submodule taken out of the files leaves its commits there.
        let Some(modules) = modules else { continue };
        let left = move || (is_there(&modules), git::nested::left_in(&modules, &known));
        let left = git::held::read_in(&holder, Class::Read, left).await;
        let (there, left) = left.unwrap_or((true, vec![".".to_owned()]));
        holds |= there && linking.is_some();
        let within = match holder == workspace.folder {
            true => String::new(),
            false => below(workspace, &holder),
        };
        for name in left {
            let line = nested_repository(&within, &format!("{name}/"));
            if !lost.commits.contains(&line) {
                lost.commits.push(line);
            }
        }
    }
    (lost, holds)
}

fn is_there(path: &Path) -> bool {
    std::fs::symlink_metadata(path).is_ok()
}

/// What the repository at `path` holds that is nowhere else, and the repositories in it. `linking`
/// is the copy it is in, and the commit the workspace started from there; `going`, what goes with
/// the workspace.
async fn nested_read(
    path: &Path,
    git: &Path,
    linking: Option<(&Path, &str)>,
    going: &[PathBuf],
) -> Result<(git::nested::Found, Vec<PathBuf>), String> {
    let mut linked = None;
    if let Some((dir, base)) = linking
        && let Ok(below) = path.strip_prefix(dir)
    {
        let below = format!(":(literal){}", below.display());
        let said = git::output(dir, &["ls-tree", "-z", base, &below], Class::Read).await;
        linked = said.ok().and_then(|said| {
            let (commit, _) = said.strip_prefix("160000 commit ")?.split_once('\t')?;
            Some(commit.to_owned())
        });
    }
    let found = git::nested::read(path, git, linked.as_deref(), going).await?;
    let of = path.to_owned();
    let look = move || standing_in(&of, &[]);
    let mut inner = git::held::read_in(path, Class::Work, look).await??;
    // One laid out as a bare repository among its own files is no repository.
    let tracked: HashSet<&str> = found.tracked.split('\0').collect();
    inner.retain(|(at, bare)| {
        let head = at.strip_prefix(path).unwrap_or(at).join("HEAD");
        !bare || !tracked.contains(&*head.to_string_lossy())
    });
    Ok((found, inner.into_iter().map(|(at, _)| at).collect()))
}

/// The most lines a removal says of the files it would lose, in all its repositories, and the most
/// commits it names of one branch: high bounds, which a card shows the start of (`Show all` gives
/// the rest).
const LOSS_LINES: usize = 2_000;
const LOSS_COMMITS: usize = 1_000;
/// Past this many files of a repository, those of a folder are said together.
const LOSS_NAMES: usize = 20;

/// The repositories standing in the workspace that it did not make, each of which a removal takes:
/// untracked, ignored by the project or linked by it, in a copy or beside them. Looked for in the
/// folders themselves, since `git status` says neither an ignored one nor a linked one on its
/// commit. A folder laid out as a bare repository is one too, unless its files are the project's.
/// Looked for once in what [`looked_once`] plays.
async fn standing(workspace: &Workspace) -> Result<Standing, Failure> {
    let known = LOOK.try_with(|look| look.borrow().get(&workspace.folder).cloned());
    if let Ok(Some(known)) = known {
        return Ok(known);
    }
    let of = workspace.clone();
    let look = move || {
        let made = copies_made(&of);
        // Around the copies, at the workspace's own folder: it holds them, so it is not among
        // those they are told apart from.
        let around = !made.contains(&of.folder) && repository_at(&of.folder).is_some();
        standing_in(&of.folder, &made).map(|found| (made, around, found))
    };
    let (made, around, found) = git::held::read_in(&workspace.folder, Class::Work, look)
        .await
        .and_then(|found| found)
        .map_err(|error| cannot_check(&workspace.name, &error))?;
    let mut found_all = Standing {
        around,
        nested: Vec::new(),
    };
    for (path, bare) in found {
        let copy = made
            .iter()
            .filter(|copy| path.starts_with(copy))
            .max_by_key(|copy| copy.components().count());
        if let (true, Some(copy)) = (bare, copy) {
            let head = path.strip_prefix(copy).unwrap_or(&path).join("HEAD");
            let head = format!(":(literal){}", head.display());
            let tracked = ["ls-files", "--error-unmatch", "--", &head];
            let tracked = git::run(copy, &tracked, Class::Read)
                .await
                .map_err(|error| cannot_check(&workspace.name, &error))?;
            if tracked.success {
                continue;
            }
        }
        found_all.nested.push(path);
    }
    let _ = LOOK.try_with(|look| {
        look.borrow_mut()
            .insert(workspace.folder.clone(), found_all.clone())
    });
    Ok(found_all)
}

/// The repositories of their own a workspace holds.
#[derive(Clone)]
struct Standing {
    /// One is at the workspace's folder itself, around its copies.
    around: bool,
    /// The others, each at its folder; one may hold copies too.
    nested: Vec<PathBuf>,
}

tokio::task_local! {
    /// What each workspace's folder was found to hold, for one request.
    static LOOK: std::cell::RefCell<HashMap<PathBuf, Standing>>;
}

/// Forgets what was found: the next look goes through the folders again.
fn look_again() {
    let _ = LOOK.try_with(|look| look.borrow_mut().clear());
}

/// `request`, which looks once for the repositories standing in a workspace, however often it says
/// what a removal loses: the look goes through every folder.
pub async fn looked_once<F: Future>(request: F) -> F::Output {
    let request = Box::pin(request);
    match LOOK.try_with(|_| ()) {
        Ok(()) => request.await,
        Err(_) => LOOK.scope(Default::default(), request).await,
    }
}

/// The repositories below `top` but `made`, in order, each with whether it is a bare one. What one
/// holds is not looked at unless a copy is in it, no link is followed, and nothing of any is read
/// by git.
fn standing_in(top: &Path, made: &[PathBuf]) -> Result<Vec<(PathBuf, bool)>, String> {
    let mut found = Vec::new();
    // Not a call per depth: an agent makes the folders, as deep as it likes.
    let mut folders = vec![top.to_owned()];
    while let Some(folder) = folders.pop() {
        for entry in entries_of(&folder)? {
            if entry.file_name() == ".git" || !entry.file_type().is_ok_and(|kind| kind.is_dir()) {
                continue;
            }
            let path = entry.path();
            let repository = (!made.contains(&path)).then(|| repository_at(&path));
            let Some(bare) = repository.flatten() else {
                folders.push(path);
                continue;
            };
            // It goes whole; what it holds of the workspace's own is looked at all the same.
            if made.iter().any(|copy| copy.starts_with(&path)) {
                folders.push(path.clone());
            }
            found.push((path, bare));
        }
    }
    found.sort();
    Ok(found)
}

/// What `folder` holds; nothing for one gone meanwhile, as a build's folders are, nor for an empty
/// one that cannot be read, which git removes all the same.
fn entries_of(folder: &Path) -> Result<Vec<std::fs::DirEntry>, String> {
    let read = || std::fs::read_dir(folder)?.collect::<std::io::Result<Vec<_>>>();
    match read() {
        Ok(entries) => Ok(entries),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(Vec::new()),
        Err(error) if error.kind() == ErrorKind::PermissionDenied && empty_unread(folder) => {
            Ok(Vec::new())
        }
        Err(error) => Err(unreadable(folder, &error)),
    }
}

fn unreadable(folder: &Path, error: &std::io::Error) -> String {
    let advice = match error.kind() {
        ErrorKind::PermissionDenied => {
            ": what it holds cannot be said, change its owner or its mode first"
        }
        _ => "",
    };
    format!("cannot read {}: {error}{advice}", folder.display())
}

/// Whether `folder`, which its mode keeps from being read, is the user's and empty: read with the
/// mode it needs, given for that moment.
fn empty_unread(folder: &Path) -> bool {
    use std::os::unix::fs::{MetadataExt as _, PermissionsExt as _};
    let Ok(meta) = std::fs::symlink_metadata(folder) else {
        return false;
    };
    // SAFETY: geteuid cannot fail.
    if !meta.is_dir() || meta.uid() != unsafe { libc::geteuid() } {
        return false;
    }
    let lent = std::fs::Permissions::from_mode(meta.permissions().mode() | 0o500);
    if std::fs::set_permissions(folder, lent).is_err() {
        return false;
    }
    let empty = std::fs::read_dir(folder).is_ok_and(|mut entries| entries.next().is_none());
    let _ = std::fs::set_permissions(folder, meta.permissions());
    empty
}

/// Whether a repository is at `folder`, a bare one or not: a `.git` that is not an empty folder,
/// or what a bare one is made of.
fn repository_at(folder: &Path) -> Option<bool> {
    let git = folder.join(".git");
    if std::fs::symlink_metadata(&git).is_ok() {
        let empty = std::fs::read_dir(&git).is_ok_and(|mut entries| entries.next().is_none());
        return (!empty).then_some(false);
    }
    let bare = folder.join("HEAD").is_file()
        && folder.join("objects").is_dir()
        && folder.join("refs").is_dir();
    bare.then_some(true)
}

/// Whether `file` is one of the repositories `nested`, or in one.
fn inside(nested: &[PathBuf], file: &Path) -> bool {
    nested.iter().any(|repository| file.starts_with(repository))
}

/// The folder `path` as a removal names it, below the workspace's folder.
fn below(workspace: &Workspace, path: &Path) -> String {
    let path = path.strip_prefix(&workspace.folder).unwrap_or(path);
    format!("{}/", path.display())
}

/// What a removal says of the repository `path`, standing in a workspace, when all of it goes. No git
/// runs under its settings, here nor for the digest: they are whatever made it, an agent's as well,
/// and may name a program (`gpg.program`, `core.fsmonitor`) that would run as the daemon does.
fn nested_repository(within: &str, path: &str) -> String {
    format!("{within}{path} {}", flottille_protocol::words::NESTED)
}

/// The files of a repository a removal would lose, as its lines name them: a file, or a folder
/// (its path ending in `/`) with how many it holds.
type Lost = Vec<(String, usize)>;

/// What a removal would lose, a sentence each: every line of `commits`, then the first
/// [`LOSS_LINES`] of `files` (each with how many it is of), then how many more files there are.
fn losses_said(commits: Vec<String>, files: Lost) -> Vec<String> {
    let left: usize = files.iter().skip(LOSS_LINES).map(|(_, count)| count).sum();
    commits
        .into_iter()
        .chain(files.into_iter().take(LOSS_LINES).map(|(said, _)| said))
        .chain((left > 0).then(|| format!("{} more files would be lost", thousands(left))))
        .collect()
}

/// The sentences of `lost`, below `within`, each with how many files it is of.
fn not_committed(within: &str, lost: Lost) -> Lost {
    lost.into_iter()
        .map(|(path, count)| {
            let said = match count {
                1 => format!("{within}{path} holds work that is not committed"),
                _ => format!(
                    "{within}{path}: {} files hold work that is not committed",
                    thousands(count)
                ),
            };
            (said, count)
        })
        .collect()
}

fn thousands(count: usize) -> String {
    flottille_protocol::words::thousands(count as u64)
}

/// `paths` one by one while they are few; past [`LOSS_NAMES`], those of a folder at the top
/// together.
fn by_folder(paths: &[&str]) -> Lost {
    if paths.len() <= LOSS_NAMES {
        return paths.iter().map(|path| ((*path).to_owned(), 1)).collect();
    }
    grouped(paths, |path| {
        path.split_once('/').map(|(top, _)| format!("{top}/"))
    })
}

/// The files git does not track, those of a folder it tracks nothing of together, as `git status`
/// says that folder; `tracked` is what `git ls-files -z` lists.
fn by_untracked_folder(paths: &[&str], tracked: &str) -> Lost {
    let mut known: HashSet<&str> = HashSet::new();
    for path in tracked.split('\0') {
        for (at, _) in path.match_indices('/').rev() {
            // Its parents are known with it.
            if !known.insert(&path[..=at]) {
                break;
            }
        }
    }
    grouped(paths, |path| {
        path.match_indices('/')
            .map(|(at, _)| &path[..=at])
            .find(|folder| !known.contains(folder))
            .map(str::to_owned)
    })
}

/// `paths` in their order, those `folder` puts in the same folder together; a folder that holds
/// one of them alone is said by that file.
fn grouped(paths: &[&str], folder: impl Fn(&str) -> Option<String>) -> Lost {
    let mut lost: Lost = Vec::new();
    let mut at: HashMap<String, usize> = HashMap::new();
    for path in paths {
        let Some(folder) = folder(path) else {
            lost.push(((*path).to_owned(), 1));
            continue;
        };
        match at.get(&folder) {
            Some(at) => {
                let (said, count) = &mut lost[*at];
                *count += 1;
                *said = folder;
            }
            None => {
                at.insert(folder, lost.len());
                lost.push(((*path).to_owned(), 1));
            }
        }
    }
    lost
}

/// A repository standing in a workspace, as `digest` reads it: the path, the size and the
/// time of each of its files, and those of the log of its `HEAD`, never opened: it may be anything.
/// Not the copies of `but` it holds, which are read by themselves.
fn repository_state(dir: &Path, but: &[PathBuf]) -> Result<String, String> {
    use std::os::unix::fs::MetadataExt as _;
    let mut read = String::new();
    let mut folders = vec![dir.to_owned()];
    while let Some(folder) = folders.pop() {
        let mut entries = entries_of(&folder)?;
        entries.sort_by_key(std::fs::DirEntry::file_name);
        for entry in entries {
            let path = entry.path();
            if but.contains(&path) {
                continue;
            }
            let meta = entry
                .metadata()
                .map_err(|error| unreadable(&path, &error))?;
            // What git writes of its own as it is read says nothing of the work.
            if entry.file_name() == ".git" {
                let git = git::held::git_folder(&folder);
                if let Ok(log) = std::fs::symlink_metadata(git.join("logs/HEAD")) {
                    read.push_str(&format!(
                        "{}.{}.{}\0",
                        log.len(),
                        log.mtime(),
                        log.mtime_nsec()
                    ));
                }
            } else if meta.is_dir() {
                folders.push(path);
            } else {
                read.push_str(&format!(
                    "{}\0{}\0{}.{}\0",
                    path.display(),
                    meta.len(),
                    meta.mtime(),
                    meta.mtime_nsec()
                ));
            }
        }
    }
    Ok(crate::files::sha256(read.as_bytes()))
}

/// `1 commit`, `1,204 commits`.
fn counted(commits: usize) -> String {
    match commits {
        1 => "1 commit".to_owned(),
        commits => format!("{} commits", thousands(commits)),
    }
}

/// The first [`LOSS_COMMITS`] of the commits `lines`, then how many more there are.
fn first_of(lines: &[&str]) -> String {
    let named = lines[..lines.len().min(LOSS_COMMITS)].join(", ");
    match lines.len().saturating_sub(LOSS_COMMITS) {
        0 => named,
        left => format!("{named}, and {} more", thousands(left)),
    }
}

/// What git counts as changed in the copy at `dir`, each entry's code (`XY `) and path, less the
/// other copies of `made` standing in it, which are checked and removed by themselves, and the
/// links Flottille made in it, given apart.
async fn own_changes(
    workspace: &Workspace,
    folders: &[PathBuf],
    made: &[&Worktree],
    dir: &Path,
) -> Result<(Vec<(String, String)>, Vec<PathBuf>), String> {
    let status = git::output(
        dir,
        &["status", "--porcelain=v1", "-z", "--untracked-files=all"],
        Class::Work,
    )
    .await?;
    let copies: Vec<PathBuf> = made.iter().map(|r| workspace.folder_of(&r.path)).collect();
    let (at, folders) = (dir.to_owned(), folders.to_vec());
    git::held::read_in(dir, Class::Work, move || {
        let mut changes = Vec::new();
        let mut links = Vec::new();
        let mut entries = status.split('\0').filter(|entry| !entry.is_empty());
        while let Some(entry) = entries.next() {
            let (code, path) = entry.split_at(3.min(entry.len()));
            // A rename or a copy names where it came from next.
            if code.starts_with(['R', 'C']) {
                entries.next();
            }
            let file = at.join(path).components().collect::<PathBuf>();
            if code == "?? " {
                if copies.contains(&file) {
                    continue;
                }
                if made_link(&folders, &file) {
                    links.push(file);
                    continue;
                }
            }
            changes.push((code.to_owned(), path.to_owned()));
        }
        (changes, links)
    })
    .await
}

/// For each of `changes`, which git says changed in the worktree at `dir`, whether it is as the
/// snapshot `snapshot` laid it: unstaged, as `lay_snapshot` leaves the index at `HEAD`, and the
/// same content, or absent from both. A staged change, a link, a snapshot git no longer has, or
/// anything git cannot read, is not: without the snapshot nothing tells the change from work of
/// the workspace's own. Three git processes for the whole worktree, not per file.
async fn as_laid(dir: &Path, snapshot: &str, changes: &[(String, String)]) -> Vec<bool> {
    let none = vec![false; changes.len()];
    if changes.is_empty() {
        return none;
    }
    let commit = format!("{snapshot}^{{commit}}");
    let there = git::run(dir, &["cat-file", "-e", &commit], Class::Read).await;
    if !there.is_ok_and(|there| there.success) {
        return none;
    }
    let Ok(tree) = git::output(
        dir,
        &["ls-tree", "-r", "-z", "--full-tree", &commit],
        Class::Read,
    )
    .await
    else {
        return none;
    };
    let blobs: BTreeMap<&str, &str> = tree
        .split('\0')
        .filter_map(|line| {
            let (meta, path) = line.split_once('\t')?;
            let mut meta = meta.split(' ');
            let (_, kind, blob) = (meta.next()?, meta.next()?, meta.next()?);
            (kind == "blob").then_some((path, blob))
        })
        .collect();
    // Each file with whether it is unstaged and whether the snapshot holds it.
    let files: Vec<(PathBuf, bool, bool)> = changes
        .iter()
        .map(|(code, path)| {
            let unstaged = code.starts_with([' ', '?']);
            (dir.join(path), unstaged, blobs.contains_key(path.as_str()))
        })
        .collect();
    // `None`: a file of the worktree whose content is still to compare.
    let look = move || -> Vec<Option<bool>> {
        let seen = |(file, unstaged, held): &(PathBuf, bool, bool)| {
            if !unstaged {
                return Some(false);
            }
            match (std::fs::symlink_metadata(file), *held) {
                (Err(error), false) => Some(error.kind() == ErrorKind::NotFound),
                (Ok(meta), true) if meta.is_file() => None,
                _ => Some(false),
            }
        };
        files.iter().map(seen).collect()
    };
    let Ok(seen) = git::held::read_in(dir, Class::Work, look).await else {
        return none;
    };
    let files: Vec<&str> = changes
        .iter()
        .zip(&seen)
        .filter(|(_, seen)| seen.is_none())
        .map(|((_, path), _)| path.as_str())
        .collect();
    let hashes = match files.is_empty() {
        true => String::new(),
        false => git::output(
            dir,
            &[&["hash-object", "--"][..], &files].concat(),
            Class::Read,
        )
        .await
        .unwrap_or_default(),
    };
    let mut hashes = hashes.lines();
    changes
        .iter()
        .zip(seen)
        .map(|((_, path), seen)| {
            seen.unwrap_or_else(|| {
                hashes
                    .next()
                    .is_some_and(|hash| blobs.get(path.as_str()) == Some(&hash.trim()))
            })
        })
        .collect()
}

/// Whether the copy `worktree`, which `checked` found to lose nothing, still loses nothing, read
/// again right before it is removed with `--force`: as the snapshot `snapshot` laid it, if one did,
/// and nothing in the repositories `nested` in it. A file written since is no longer forced away.
async fn still_kept(
    workspace: &Workspace,
    folders: &[PathBuf],
    made: &[&Worktree],
    worktree: &Worktree,
    snapshot: Option<&str>,
    nested: &[PathBuf],
) -> bool {
    let dir = workspace.folder_of(&worktree.path);
    let Ok((mut changes, _)) = own_changes(workspace, folders, made, &dir).await else {
        return false;
    };
    let by = tokio::time::Instant::now() + nested_limit();
    let copy = (dir.as_path(), worktree.base.commit.as_str());
    let (lost, _) = nested_lost(workspace, &[], nested, Some(copy), by).await;
    if !(lost.commits.is_empty() && lost.tracked.is_empty() && lost.untracked.is_empty()) {
        return false;
    }
    changes.retain(|(code, path)| code != "?? " || !inside(nested, &dir.join(path)));
    match snapshot {
        Some(snapshot) => as_laid(&dir, snapshot, &changes)
            .await
            .into_iter()
            .all(|as_laid| as_laid),
        None => changes.is_empty(),
    }
}

/// Whether the copy of the repository at `worktree` is removed with `--force`: when the user
/// approved what it loses, or when what it holds was laid from another machine, still changed to
/// git, and loses nothing.
fn forced(approved: bool, laid: &[String], worktree: &str) -> bool {
    approved || laid.iter().any(|path| path == worktree)
}

async fn remove_held(
    hold: &Arc<Hold>,
    workspace: &Workspace,
    approved: Option<&[String]>,
    shown: Option<&str>,
    moving: Option<&Moving>,
    by: Option<By<'_>>,
    chosen: &[&Teardown],
) -> Answer {
    let daemon = &hold.daemon;
    refuse_in_use(daemon, workspace, by)?;
    let since = file_time();
    let Checked {
        made,
        problems,
        ours,
        laid,
        holding,
        ..
    } = checked(daemon, workspace, None).await?;
    // The user discards what they were shown, not what appeared since.
    let (allowed, changed) = match approved {
        None => (problems.is_empty(), ""),
        Some(approved) => (
            approved == problems,
            "what would be lost is not what the user answered to discard, it is now: ",
        ),
    };
    if !allowed {
        return Err(Failure::refused(format!(
            "workspace {} of project {} is not removed, nothing was touched: {changed}{}",
            workspace.name,
            workspace.project,
            match problems.is_empty() {
                true => "nothing".to_owned(),
                false => problems.join("; "),
            }
        )));
    }
    // Read after the losses: a file written since the user saw it, even one said the same, or a
    // repository made since they were read, which is looked for again.
    look_again();
    if let Some(shown) = shown
        && digest(daemon, workspace).await? != shown
    {
        return Err(Failure::refused(format!(
            "workspace {} of project {} is not removed, nothing was touched: it changed since \
             it was shown",
            workspace.name, workspace.project
        )));
    }
    // Checked again once the checks above, which take time, are done: nothing may have come to
    // work in it meanwhile.
    refuse_in_use(daemon, workspace, by)?;
    // What the setup made outside goes first, while the workspace is all there: a forced
    // removal, whose work the user said to discard, never stays stuck on a step that fails.
    let discarding = approved.is_some_and(|approved| !approved.is_empty());
    let teardown = tear_down(daemon, workspace, chosen, discarding)
        .await
        .map_err(begun)?;
    let apart = taken_apart(
        hold, workspace, approved, moving, by, teardown, made, ours, laid, holding, since,
    )
    .await;
    // One that still deletes its folder goes on, after a restart too.
    if let Err(failure) = &apart
        && failure.data.as_ref().is_none_or(|data| *data != GOES_ON)
    {
        given_up(daemon, workspace);
    }
    apart.map_err(begun)
}

/// The data of the failure of a removal that goes on after its answer.
const GOES_ON: &str = "goes on";

/// What an agent is told of a removal that stopped once it had begun: the request that allowed it
/// is not asked again, since what was done would be done twice.
pub const BEGUN: &str = "what was done of the removal is not undone";

/// How an agent is told to go on once its removal was refused for good.
pub const DECIDED: &str = "; this request is decided: to remove it all the same, call workspace \
    remove again, and the user may answer that new request with discard (flottille approve <n> \
    --discard)";

/// Marks the failure of a removal that had begun.
fn begun(failure: Failure) -> Failure {
    failure.with_data(json!({"begun": true}))
}

/// The rest of [`remove_held`], once the `teardown` ran: what it left is checked, then the copies
/// of the repositories and the workspace's folder go.
#[allow(clippy::too_many_arguments)]
async fn taken_apart(
    hold: &Arc<Hold>,
    workspace: &Workspace,
    approved: Option<&[String]>,
    moving: Option<&Moving>,
    by: Option<By<'_>>,
    teardown: Vec<Value>,
    made: Vec<&Worktree>,
    ours: Vec<PathBuf>,
    laid: Vec<String>,
    mut holding: Vec<(String, Vec<PathBuf>)>,
    mut since: u64,
) -> Answer {
    let daemon = &hold.daemon;
    // A step that wrote in the workspace would stop `git worktree remove` halfway: what it left
    // is checked as the work was, before any worktree is touched. A removal the user's answer
    // allowed forces every worktree, and takes it.
    if approved.is_none() && teardown.iter().any(|step| step["outcome"] != "skipped") {
        // The steps may have made one: looked for again.
        look_again();
        since = file_time();
        let checked = checked(daemon, workspace, None).await?;
        let left = checked.problems;
        holding = checked.holding;
        if !left.is_empty() {
            return Err(Failure::refused(format!(
                "the workspace {} of project {} is kept, its copies untouched: its teardown left \
                 {}",
                workspace.name,
                workspace.project,
                left.join("; ")
            )));
        }
        refuse_in_use(daemon, workspace, by)?;
    }

    for link in ours {
        let folders = project_folders(daemon, workspace);
        let waits = Arc::new(());
        let waited = Arc::downgrade(&waits);
        let unlink = move || {
            // Another file may have taken its place since it was checked: that one is not ours. Past
            // the limit the removal was refused: nothing is unlinked any more.
            if !made_link(&folders, &link) || waited.strong_count() == 0 {
                return Ok(());
            }
            std::fs::remove_file(&link)
                .map_err(|error| format!("cannot remove {}: {error}", link.display()))
        };
        git::held::read_in(&workspace.folder, Class::Read, unlink)
            .await
            .and_then(|unlinked| unlinked)
            .map_err(Failure::refused)?;
    }
    let laid_with = crate::travel::laid(daemon, workspace);
    // Read while the copies are there to say it.
    let checkouts = checkouts_now(daemon, workspace).await;
    let at = workspace.folder.clone();
    let read = move || {
        let failed = |error: std::io::Error| unreadable(&at, &error);
        // Git would go through it as it removes a copy.
        unmounted(&at)?;
        Ok::<_, String>((
            Disk::of(&at).map_err(failed)?,
            Disk::at(&at).map_err(failed)?,
        ))
    };
    let (disk, own) = git::held::read_in(&workspace.folder, Class::Read, read)
        .await
        .and_then(|read| read)
        .map_err(Failure::refused)?;
    // From here on files go: a daemon that stops meanwhile finishes it when it starts again
    // (`finish_removal`), but for what was written `since` it was checked. What the user said to
    // discard is all that is there now.
    let removal = json!({
        "disk": disk,
        "own": own,
        "since": approved.map_or(since, |_| file_time()),
        "agent": by.map(|by| by.agent),
        "moves": moving.is_some(),
        "teardown": teardown,
    });
    daemon.write(|store| {
        store
            .set_removal(workspace.id, Some(&removal))
            .map(|()| ((), None))
    })?;
    // The deepest first: the others may stand inside the root one.
    let mut order = made.clone();
    order.sort_by_key(|r| std::cmp::Reverse(depth(&r.path)));
    for worktree in &order {
        let main = checkouts.of(&worktree.path);
        let dir = workspace.folder_of(&worktree.path);
        let dir = dir.to_string_lossy();
        // Git removes no copy a repository stands in, and would run in it to know it is clean.
        let held = holding.iter().find(|(path, _)| *path == worktree.path);
        let force: &[&str] = if forced(approved.is_some(), &laid, &worktree.path) || held.is_some()
        {
            &["--force"]
        } else {
            &[]
        };
        let snapshot = laid_with
            .iter()
            .find(|(path, _)| *path == worktree.path)
            .map(|(_, snapshot)| snapshot.as_str());
        // Forced for what was laid or stands there, not approved: what came since the check is
        // refused.
        if approved.is_none()
            && !force.is_empty()
            && (snapshot.is_some() || held.is_some())
            && !still_kept(
                workspace,
                &project_folders(daemon, workspace),
                &made,
                worktree,
                snapshot,
                held.map_or(&[], |(_, nested)| nested),
            )
            .await
        {
            return Err(Failure::refused(format!(
                "cannot remove the copy of {}: it holds work that is not committed, written \
                 since it was checked",
                worktree.path
            )));
        }
        let line = [
            &["worktree", "remove"][..],
            force,
            &["--end-of-options", &dir],
        ]
        .concat();
        git::output(&main, &line, Class::Work)
            .await
            .map_err(|error| {
                Failure::refused(format!(
                    "cannot remove the copy of {}: {error}",
                    worktree.path
                ))
            })?;
    }
    forget_copies(workspace, &checkouts).await?;
    let folder = workspace.folder.clone();
    // Links are removed as links, never followed.
    let deleting = Arc::new(AtomicBool::new(false));
    let (begun, held) = (deleting.clone(), hold.clone());
    let (told, ended) = tokio::sync::oneshot::channel();
    let remove = move || {
        // Past its limit it goes on, and would take what is written there meanwhile.
        let _held = held;
        begun.store(true, Ordering::SeqCst);
        // A folder of its own, which a test makes hang while the looks before it answer.
        crate::test_time::may_hang(&folder.with_extension("deleted"));
        let removed = delete_folder(&folder);
        let _ = told.send(removed.clone());
        removed
    };
    match git::held::read_in(&workspace.folder, Class::Work, remove).await {
        Ok(removed) => removed.map_err(Failure::refused)?,
        Err(_) if deleting.load(Ordering::SeqCst) => {
            let then = match moving {
                Some(_) => ", and this session goes on in the project's folder (main)",
                None => "",
            };
            let said = format!(
                "the removal of the workspace {} of project {} has begun and goes on: {} is still \
                 being deleted. Nothing starts in the workspace until that ends; the workspace is \
                 then removed{then}, with nothing more to ask",
                workspace.name,
                workspace.project,
                workspace.folder.display()
            );
            let (hold, workspace, moving) = (hold.clone(), workspace.clone(), moving.cloned());
            let agent = by.map(|by| by.agent.to_owned());
            tokio::spawn(async move {
                let daemon = hold.daemon.clone();
                let end = async {
                    ended
                        .await
                        .unwrap_or_else(|_| Err("its deletion stopped".to_owned()))
                        .map_err(Failure::refused)?;
                    gone_for_good(&daemon, &workspace, moving.as_ref(), teardown, &checkouts).await
                };
                let ended = end.await;
                // Let go before it is told: it may be asked again at once.
                drop(hold);
                if let Err(failure) = ended {
                    not_finished(&daemon, &workspace, agent.as_deref(), &failure.message);
                }
            });
            return Err(Failure::refused(said).with_data(json!(GOES_ON)));
        }
        Err(silent) => return Err(Failure::refused(silent)),
    }
    gone_for_good(daemon, workspace, moving, teardown, &checkouts).await
}

/// Deletes the folder of a workspace.
fn delete_folder(folder: &Path) -> Result<(), String> {
    unmounted(folder)?;
    match std::fs::remove_dir_all(folder) {
        Err(error) if error.kind() != ErrorKind::NotFound => {
            Err(format!("cannot remove {}: {error}", folder.display()))
        }
        _ if std::fs::symlink_metadata(folder).is_ok() => Err(format!(
            "{} is still there after its removal",
            folder.display()
        )),
        _ => Ok(()),
    }
}

/// Has git forget, in each repository of the workspace, its copy, which is gone.
async fn forget_copies(workspace: &Workspace, checkouts: &Checkouts) -> Result<(), Failure> {
    for worktree in &workspace.repositories {
        let main = checkouts.of(&worktree.path);
        git::held::forget_copy(&main, &workspace.folder_of(&worktree.path))
            .await
            .map_err(|error| {
                Failure::refused(format!(
                    "git cannot forget the copy of {}: {error}",
                    worktree.path
                ))
            })?;
    }
    Ok(())
}

/// The end of a removal, once the workspace's folder is deleted: the workspace is forgotten, the
/// agent `moving` works in `main`, and the branches whose work has landed go.
async fn gone_for_good(
    daemon: &Arc<Daemon>,
    workspace: &Workspace,
    moving: Option<&Moving>,
    teardown: Vec<Value>,
    checkouts: &Checkouts,
) -> Answer {
    // What was laid in it is gone with it: the snapshots it was told from may go too.
    crate::travel::forget_laid(daemon, workspace).await;
    for worktree in &workspace.repositories {
        let main = checkouts.of(&worktree.path);
        // Held only by a preparation that never laid it.
        if let Some(snapshot) = &worktree.brought {
            let _ = git::bundle::let_go(&main, snapshot).await;
        }
        let list = git::output(&main, &["worktree", "list", "--porcelain"], Class::Read)
            .await
            .map_err(Failure::refused)?;
        let dir = workspace.folder_of(&worktree.path);
        if list
            .lines()
            .any(|line| line.strip_prefix("worktree ") == Some(&*dir.to_string_lossy()))
        {
            return Err(Failure::refused(format!(
                "git still lists the copy {} of {}",
                dir.display(),
                worktree.path
            )));
        }
    }

    let mut event = Value::Object(about(workspace));
    if !teardown.is_empty() {
        event["teardown"] = json!(teardown);
    }
    match moving {
        None => daemon.write(|store| {
            store
                .remove_workspace(workspace.id, ("workspace.removed", event))
                .map(|event| ((), event))
        })?,
        Some(moving) => in_main(daemon, workspace, moving, Some(event))?,
    }
    let branches = landed(daemon, workspace, checkouts).await;
    Ok(json!({
        "removed": workspace.name,
        "project": workspace.project,
        "branch": workspace.branch,
        "branches": branches,
        "teardown": teardown,
    }))
}

/// The agent `moving` works in `main` from now on. With `removed`, the event that says it, the
/// workspace is forgotten in the same write: it is never gone while the agent still works in it.
fn in_main(
    daemon: &Arc<Daemon>,
    workspace: &Workspace,
    moving: &Moving,
    removed: Option<Value>,
) -> Result<(), Failure> {
    let agent = moving.agent.as_str();
    let instructions = daemon
        .read(|store| store.agent(agent))?
        .map(|agent| {
            crate::roles::moved_to_main(
                &agent.instructions,
                &workspace.project,
                &workspace.name,
                &agent.folder,
                &moving.main.root,
            )
        })
        .unwrap_or_default();
    let moved = json!({"agent": agent, "project": workspace.project,
        "from": workspace.name, "to": null, "folder": moving.main.root});
    let why = format!(
        "agent {agent} moved from the workspace {} to the project's folder (main)",
        workspace.name
    );
    let forgets = removed.is_some().then_some(workspace.id);
    let events = removed
        .map(|removed| ("workspace.removed", removed))
        .into_iter()
        .chain([("agent.moved", moved)])
        .collect();
    let cancelled = daemon.write_all(|store| {
        store
            .move_to_main(
                forgets,
                agent,
                &moving.main.root,
                &instructions,
                events,
                &why,
            )
            .map(|(events, cancelled)| (cancelled, events))
    })?;
    // Its calls are decided in main from now on, not once the branches are deleted.
    daemon.mcp.move_place(agent, moving.main.clone());
    // What it asked in the workspace is not performed in main.
    for request in cancelled {
        let body = format!(
            "Request #{} ({}) was not run: you moved from the workspace {} to the project's \
             folder (main); ask again if it is still needed.",
            request.number, request.tool, workspace.name
        );
        crate::approvals::store_answer(daemon, &request, "not_executed", &body);
    }
    Ok(())
}

/// The teardown steps a removal runs: those `labels` names, in the workspace's order, or those
/// checked by default when it names none. A label the workspace has no step for is refused,
/// naming its steps, before anything is touched.
pub fn chosen_teardown<'a>(
    workspace: &'a Workspace,
    labels: Option<&[String]>,
) -> Result<Vec<&'a Teardown>, Failure> {
    let Some(labels) = labels else {
        return Ok(workspace
            .teardown
            .iter()
            .filter(|step| step.checked)
            .collect());
    };
    let unknown: Vec<&String> = labels
        .iter()
        .filter(|label| !workspace.teardown.iter().any(|step| &step.label == *label))
        .collect();
    if let Some(label) = unknown.first() {
        let its = match workspace.teardown.is_empty() {
            true => "it has no teardown step".to_owned(),
            false => format!(
                "its teardown steps are {}",
                workspace
                    .teardown
                    .iter()
                    .map(|step| format!("\"{}\"", step.label))
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
        };
        return Err(Failure::refused(format!(
            "workspace {} of project {} has no teardown step \"{label}\", nothing was touched: \
             {its}",
            workspace.name, workspace.project
        )));
    }
    Ok(workspace
        .teardown
        .iter()
        .filter(|step| labels.contains(&step.label))
        .collect())
}

/// Runs the chosen teardown steps in order, each in its places, with the environment of a run in
/// the workspace: `{label, outcome, output}` for each, `outcome` being `done`, `failed`, or
/// `skipped` when the workspace has none of the places it runs in. A step
/// that fails or passes its time limit is said and the next one runs; one that blocks refuses the
/// removal instead, the worktrees untouched, unless it is `forced`.
async fn tear_down(
    daemon: &Daemon,
    workspace: &Workspace,
    chosen: &[&Teardown],
    forced: bool,
) -> Result<Vec<Value>, Failure> {
    let mut said = Vec::new();
    for step in chosen {
        let mut failure = None;
        let mut reached = false;
        for place in &step.places {
            // A repository the workspace does not take, or whose copy is gone, has nothing to undo.
            if let Some(path) = place
                && !workspace.repositories.iter().any(|r| &r.path == path)
            {
                continue;
            }
            let place = place.as_deref().unwrap_or(".");
            let dir = workspace.folder_of(place);
            let at = dir.clone();
            let there = move || at.is_dir();
            if !git::held::read_in(&workspace.folder, Class::Read, there)
                .await
                .map_err(Failure::refused)?
            {
                continue;
            }
            reached = true;
            if let Some(why) = &step.refused {
                failure = Some(why.clone());
                break;
            }
            let id = format!("teardown-{}-{}", workspace.id, now_ms());
            let live = StepLive::default();
            let ran = match guard_line(daemon, workspace, &id).await {
                Err(why) => Err(format!("refused: {why}")),
                Ok((guard, about)) => {
                    let mut ran = run_line(
                        daemon,
                        workspace,
                        place,
                        &step.line,
                        &step.args,
                        &dir,
                        step.time_limit,
                        &live,
                    )
                    .await;
                    if let Some(restored) = guard.leave().await {
                        crate::runs::tell_put_back(daemon, &about, &restored);
                        if let (Err(output), Some(said)) =
                            (&mut ran, crate::agent_folders::said(&restored))
                        {
                            output.push_str(&said);
                        }
                    }
                    ran
                }
            };
            if let Err(output) = ran {
                failure = Some(output);
                break;
            }
        }
        match failure {
            None if !reached => said.push(json!({"label": step.label, "outcome": "skipped"})),
            None => said.push(json!({"label": step.label, "outcome": "done"})),
            Some(output) => {
                if step.on_failure == OnFailure::Block && !forced {
                    return Err(Failure::refused(format!(
                        "the workspace {} of project {} is kept, its copies untouched: its \
                         teardown step \"{}\" ({}) failed, and it blocks the removal: {output}",
                        workspace.name, workspace.project, step.label, step.line
                    )));
                }
                said.push(json!({"label": step.label, "outcome": "failed", "output": output}));
            }
        }
    }
    Ok(said)
}

/// Deletes, in each repository, the workspace's local branch once its work has landed: it holds
/// no commit of its own (every commit of it is in its base), or the forge says its pull request
/// is merged, which a squash merge leaves git unable to see, and none of its commits is on no
/// remote. The remote branch is never touched, and nothing is deleted on a guess: a forge that
/// cannot be read keeps it. Each repository's branch as `{repository, deleted, why}`, none where
/// it is gone already.
async fn landed(daemon: &Daemon, workspace: &Workspace, checkouts: &Checkouts) -> Vec<Value> {
    // A branch counted as integrated into another must still be there when it is deleted.
    let _landing = daemon.landing.lock().await;
    let local = format!("refs/heads/{}", workspace.branch);
    let mut fates = Vec::new();
    let mut unsure = Vec::new();
    for worktree in &workspace.repositories {
        // A branch it resumed was there before it: the user's, never deleted with it.
        if worktree.resumed {
            continue;
        }
        let main = checkouts.of(&worktree.path);
        let exists = ["show-ref", "--verify", "--quiet", &local];
        if git::output(&main, &exists, Class::Read).await.is_err() {
            continue;
        }
        // Another clone may have a branch of that name, which is not the workspace's.
        if checkouts.unknown.contains(&worktree.path) {
            let why = format!(
                "nothing says the workspace's copy was made from {}",
                main.display()
            );
            fates.push((worktree, main, Err(why)));
            continue;
        }
        let in_base = [
            "merge-base",
            "--is-ancestor",
            "--end-of-options",
            &local,
            &worktree.base.reference,
        ];
        if git::output(&main, &in_base, Class::Read).await.is_ok() {
            fates.push((worktree, main, Ok("it has no commit of its own".to_owned())));
        } else if let Some(other) = integrated_into(&main, &local, &workspace.branch).await {
            let why = format!("it is integrated into {other}");
            fates.push((worktree, main, Ok(why)));
        } else {
            unsure.push((worktree, main));
        }
    }
    if !unsure.is_empty() {
        let read = forge_read(daemon, workspace, checkouts).await;
        for (worktree, main) in unsure {
            let said = read.repositories.iter().find(|r| r.path == worktree.path);
            let merged = match said {
                Some(forge::Repository {
                    pull: Some(pull), ..
                }) if pull.state == "merged" => {
                    Ok(format!("its pull request #{} is merged", pull.number))
                }
                Some(forge::Repository {
                    pull: Some(pull), ..
                }) => Err(format!(
                    "its pull request #{} is {}, not merged",
                    pull.number,
                    match pull.state {
                        "draft" => "a draft",
                        state => state,
                    }
                )),
                Some(forge::Repository {
                    error: Some(error), ..
                }) => Err(format!(
                    "the forge cannot say whether it is merged: {error}"
                )),
                Some(forge::Repository { blocked: true, .. }) => Err(format!(
                    "the forge cannot say whether it is merged: {}",
                    read.problem.as_deref().unwrap_or("it was not read")
                )),
                Some(forge::Repository {
                    note: Some(note), ..
                }) => Err(format!("no forge says whether it is merged: {note}")),
                _ => Err("it has no pull request".to_owned()),
            };
            // Merged as it was pushed: a commit made since, on no remote nor in what the pull
            // request merged, would be lost.
            let head = merged_pull(&read, &worktree.path).and_then(|p| p.head_commit.as_deref());
            let since = [
                &["log", "--format=%h", &local, "--not", "--remotes"][..],
                head.as_slice(),
            ]
            .concat();
            let merged = match merged {
                Ok(why) => match git::output(&main, &since, Class::Read).await {
                    Ok(commits) if commits.trim().is_empty() => Ok(why),
                    Ok(_) => Err(format!("{why}, but it holds commits on no remote")),
                    Err(error) => Err(format!("{why}, but git cannot read it: {error}")),
                },
                not => not,
            };
            fates.push((worktree, main, merged));
        }
    }
    let mut branches = Vec::new();
    for worktree in &workspace.repositories {
        let Some((_, main, fate)) = fates.iter().find(|(w, ..)| w.path == worktree.path) else {
            continue;
        };
        let (deleted, why) = match fate {
            Ok(why) => match git::output(
                main,
                &["branch", "-D", "--end-of-options", &workspace.branch],
                Class::Work,
            )
            .await
            {
                Ok(_) => (true, why.clone()),
                Err(error) => (
                    false,
                    format!("{why}, but git could not delete it: {error}"),
                ),
            },
            Err(why) => (false, why.clone()),
        };
        branches.push(json!({"repository": worktree.path, "deleted": deleted, "why": why}));
    }
    branches
}

/// The first local branch of the repository at `dir`, but `own`, that holds `commit`: its work is
/// merged into, or contained in, that branch (`git merge-base --is-ancestor`). Full ref names, as
/// a short one may be `heads/<own>` beside a tag of its name, and no symbolic ref: one may point
/// at `own` itself.
pub async fn integrated_into(dir: &Path, commit: &str, own: &str) -> Option<String> {
    let refs = git::output(
        dir,
        &[
            "for-each-ref",
            "--format=%(refname) %(symref)",
            "refs/heads/",
        ],
        Class::Read,
    )
    .await
    .ok()?;
    let own = format!("refs/heads/{own}");
    for line in refs.lines() {
        let (reference, symref) = line.split_once(' ').unwrap_or((line, ""));
        if reference.is_empty() || reference == own || !symref.is_empty() {
            continue;
        }
        let line = [
            "merge-base",
            "--is-ancestor",
            "--end-of-options",
            commit,
            reference,
        ];
        if git::output(dir, &line, Class::Read).await.is_ok() {
            return reference.strip_prefix("refs/heads/").map(str::to_owned);
        }
    }
    None
}

/// How often the forge is asked whether a workspace's work is integrated: the reminder checks at
/// the end of every turn, and each check is a call to `gh` or `bkt`. By the store's clock, which a
/// test moves ahead.
const INTEGRATION_READ_EVERY_MS: u64 = 5 * 60 * 1000;

/// When the forge was last asked for each workspace (project, name).
static INTEGRATION_READS: std::sync::LazyLock<
    std::sync::Mutex<std::collections::HashMap<(String, String), u64>>,
> = std::sync::LazyLock::new(Default::default);

/// Whether the forge may be asked for this workspace now, noting it when it may: either way, the
/// time it may be asked again.
fn may_read_integration(project: &str, name: &str) -> Result<u64, u64> {
    let mut reads = INTEGRATION_READS.lock().unwrap_or_else(|e| e.into_inner());
    let key = (project.to_owned(), name.to_owned());
    let now = now_ms();
    match reads.get(&key) {
        Some(at) if now < at.saturating_add(INTEGRATION_READ_EVERY_MS) => {
            Err(at.saturating_add(INTEGRATION_READ_EVERY_MS))
        }
        _ => {
            reads.insert(key, now);
            Ok(now.saturating_add(INTEGRATION_READ_EVERY_MS))
        }
    }
}

/// The base a workspace's own work is integrated into, when it is in **every** repository that
/// holds commits of its own: the one a repository's pull request aimed at when the forge says it
/// is merged and the branch is no further than the commit it merged, or, with no pull request,
/// the base the workspace started from that holds the branch. Never any other branch that
/// happens to hold it: a second session's branch started from this one holds it too. Closed on
/// doubt: one repository whose pull request is open, a draft or closed, merged but with commits
/// made after, or whose forge cannot be read, is no integration. `None` when no repository has
/// work of its own or the workspace is gone; when it is not integrated (yet), or the forge was
/// asked less than five minutes ago, the time it may be asked again.
pub async fn integrated(daemon: &Daemon, project: &str, name: &str) -> Result<Option<String>, u64> {
    let Some(workspace) = daemon
        .read(|store| store.workspace(project, name))
        .ok()
        .flatten()
    else {
        return Ok(None);
    };
    let local = format!("refs/heads/{}", workspace.branch);
    let mut own = Vec::new();
    for worktree in &workspace.repositories {
        let dir = workspace.folder_of(&worktree.path);
        let in_start = [
            "merge-base",
            "--is-ancestor",
            "--end-of-options",
            &local,
            &worktree.base.commit,
        ];
        if git::output(&dir, &in_start, Class::Read).await.is_err() {
            own.push((worktree, dir));
        }
    }
    if own.is_empty() {
        return Ok(None);
    }
    let again = may_read_integration(project, name)?;
    integrated_by_forge(daemon, &workspace, &local, own)
        .await
        .map(Some)
        .ok_or(again)
}

/// `integrated` once the forge may be asked: the repositories with work of their own, each with
/// its folder.
async fn integrated_by_forge(
    daemon: &Daemon,
    workspace: &Workspace,
    local: &str,
    own: Vec<(&Worktree, PathBuf)>,
) -> Option<String> {
    let checkouts = checkouts_now(daemon, workspace).await;
    let read = forge_read(daemon, workspace, &checkouts).await;
    let mut into = None;
    for (worktree, dir) in own {
        let said = read.repositories.iter().find(|r| r.path == worktree.path)?;
        if said.error.is_some() || said.blocked {
            return None;
        }
        let base = match &said.pull {
            Some(pull) if pull.state == "merged" => {
                let head = pull.head_commit.as_deref()?;
                let in_head = [
                    "merge-base",
                    "--is-ancestor",
                    "--end-of-options",
                    local,
                    head,
                ];
                git::output(&dir, &in_head, Class::Read).await.ok()?;
                pull.base.clone()
            }
            Some(_) => return None,
            None => contained_in_base(&dir, local, &worktree.base).await?,
        };
        into.get_or_insert(base);
    }
    into
}

/// The branch `base` names when `commit` is in it: the commit the workspace started from's
/// reference, or the local branch of the same name, where the user integrates by hand.
async fn contained_in_base(dir: &Path, commit: &str, base: &Base) -> Option<String> {
    let local = format!("refs/heads/{}", base.branch);
    for reference in [base.reference.as_str(), local.as_str()] {
        let line = [
            "merge-base",
            "--is-ancestor",
            "--end-of-options",
            commit,
            reference,
        ];
        if git::output(dir, &line, Class::Read).await.is_ok() {
            return Some(base.branch.clone());
        }
    }
    None
}

/// The workspace's forges, read for its branch.
async fn forge_read(daemon: &Daemon, workspace: &Workspace, of: &Checkouts) -> forge::Read {
    let project = projects::load_project(daemon, &workspace.project).ok();
    let checkouts = forge::repositories_in(workspace, project.as_ref(), of);
    let branches = branches(workspace, &heads(workspace).await);
    forge::read(&checkouts, &branches, false).await
}

/// The commit the forge merged of the workspace's recorded branch in `worktree`, whichever branch
/// that is on now; none when it does not say that its pull request is merged.
async fn merged_head(
    daemon: &Daemon,
    workspace: &Workspace,
    worktree: &Worktree,
) -> Option<String> {
    let project = projects::load_project(daemon, &workspace.project).ok();
    let checkouts = checkouts(workspace, project.as_ref()).await;
    let mut asked = forge::repositories_in(workspace, project.as_ref(), &checkouts);
    asked.retain(|checkout| checkout.path == worktree.path);
    let read = forge::read(&asked, std::slice::from_ref(&workspace.branch), false).await;
    merged_pull(&read, &worktree.path)?.head_commit.clone()
}

/// How long a merged commit the clone does not have is fetched for.
const MERGED_FETCH: Duration = Duration::from_secs(10);

/// Whether the commits `log` lists in `dir` are all in `head`, the commit the forge merged. One
/// the clone does not have (the branch was brought up to date on the forge) is fetched from
/// `remote` first; when it cannot be, nothing is known to be in it.
async fn none_beyond(dir: &Path, log: &[&str], remote: &str, head: &str) -> bool {
    if commit_of(dir, head).await.ok().flatten().is_none() {
        let fetch = [
            "--quiet",
            "--no-tags",
            "--no-write-fetch-head",
            "--end-of-options",
            remote,
            head,
        ];
        let fetched = git::output_remote(dir, remote, "fetch", &fetch, Class::Read);
        if !matches!(tokio::time::timeout(MERGED_FETCH, fetched).await, Ok(Ok(_))) {
            return false;
        }
    }
    let beyond = [log, &[head]].concat();
    git::output(dir, &beyond, Class::Read)
        .await
        .is_ok_and(|beyond| beyond.trim().is_empty())
}

/// The pull request of the repository at `path` when the forge says it is merged.
fn merged_pull<'a>(read: &'a forge::Read, path: &str) -> Option<&'a forge::Pull> {
    read.repositories
        .iter()
        .find(|r| r.path == path)?
        .pull
        .as_ref()
        .filter(|pull| pull.state == "merged")
}

/// What a removal's `branches` say of the workspace's `branch`, as sentences each led by a space:
/// the repositories grouped by what became of it and why, the deleted ones first.
pub fn branches_said(branch: &str, branches: &Value) -> String {
    let mut groups: Vec<(bool, &str, Vec<&str>)> = Vec::new();
    for fate in branches.as_array().into_iter().flatten() {
        let deleted = fate["deleted"].as_bool().unwrap_or(false);
        let why = fate["why"].as_str().unwrap_or_default();
        let repository = fate["repository"].as_str().unwrap_or_default();
        match groups.iter_mut().find(|g| g.0 == deleted && g.1 == why) {
            Some(group) => group.2.push(repository),
            None => groups.push((deleted, why, vec![repository])),
        }
    }
    groups.sort_by_key(|group| !group.0);
    let mut said = String::new();
    for (at, (deleted, why, repositories)) in groups.iter().enumerate() {
        let subject = match at {
            0 => format!("Its branch {branch}"),
            _ => "It".to_owned(),
        };
        let fate = match deleted {
            true => "was deleted",
            false => "is kept",
        };
        said.push_str(&format!(
            " {subject} {fate} in {}: {why}.",
            repositories.join(", ")
        ));
    }
    said
}

/// The command runs of the tree whose root is `ours` still running in the workspace: an agent
/// that removes its own workspace stops them first (`docs/tools.md`, "The workspace").
pub fn runs_of_tree(
    daemon: &Daemon,
    workspace: &Workspace,
    ours: &str,
) -> Result<Vec<flottille_core::run::Run>, Failure> {
    Ok(daemon
        .read(Store::running_runs)?
        .into_iter()
        .filter(|run| {
            run.folder.starts_with(&workspace.folder)
                && run
                    .agent
                    .as_deref()
                    .is_some_and(|agent| tree::root_of(daemon, agent) == ours)
        })
        .collect())
}

/// The agent's own workspace being removed, from its checks to its end.
struct Removing {
    daemon: Arc<Daemon>,
    agent: String,
}

impl Removing {
    fn new(daemon: &Arc<Daemon>, agent: &str, workspace: &str) -> Self {
        // Counted: a second removal refused early leaves the first one guarded.
        daemon
            .removing
            .lock()
            .unwrap()
            .entry(agent.to_owned())
            .or_insert_with(|| (workspace.to_owned(), 0))
            .1 += 1;
        Removing {
            daemon: daemon.clone(),
            agent: agent.to_owned(),
        }
    }
}

impl Drop for Removing {
    fn drop(&mut self) {
        let mut removing = self.daemon.removing.lock().unwrap();
        if let Some((_, count)) = removing.get_mut(&self.agent) {
            *count -= 1;
            if *count == 0 {
                removing.remove(&self.agent);
            }
        }
    }
}

/// The refusal of a call that would start something in the workspace its agent is removing: a
/// command, a child, a write, which the removal would cut or which would outlive it in a folder
/// that is gone.
pub fn being_removed(daemon: &Daemon, agent: &str, tool: &str) -> Option<String> {
    if !matches!(tool, "run" | "agent_launch" | "fs_write" | "fs_edit") {
        return None;
    }
    let removing = daemon.removing.lock().unwrap();
    let (workspace, _) = removing.get(agent)?;
    Some(format!(
        "the workspace {workspace} is being removed: wait until it is done"
    ))
}

/// Why a run of `agent`'s, or of no agent's, about to start in `folder` does not: the workspace
/// that holds it is being removed, or its agent removes its own.
pub fn no_run_in(daemon: &Daemon, agent: Option<&str>, folder: &Path) -> Option<String> {
    if let Some(why) = agent.and_then(|agent| being_removed(daemon, agent, "run")) {
        return Some(why);
    }
    let removing = daemon.removing_workspaces.lock().unwrap().clone();
    removing.into_iter().find_map(|id| {
        let workspace = daemon.read(|store| store.workspace_by_id(id)).ok()?;
        folder
            .starts_with(&workspace.folder)
            .then(|| held(daemon, &workspace).message)
    })
}

/// `workspace` `remove`, once the user allowed it: the workspace named removed as
/// `workspace.remove` removes it, even what would be lost when the user's answer said to discard
/// it and `approved` is exactly what would be lost (the losses the answer covered), its landed
/// branches deleted as that removal deletes them. The agent's own workspace: its tree's commands
/// running in it are stopped first, and once it is removed the agent works in `main`, moved in the
/// removal's own write, so that it is never left with no place. `digest`, the workspace's state
/// when the user was asked: it is removed only if it is still that.
pub async fn workspace_remove(
    daemon: &Arc<Daemon>,
    agent: &str,
    place: &Place,
    named: Option<&str>,
    approved: Option<&[String]>,
    digest: Option<&str>,
    steps: Option<&[String]>,
) -> Outcome {
    let name = match workspace_named(daemon, place, named, "workspace remove") {
        Ok(name) => name,
        Err(refusal) => return refusal,
    };
    let own = place.workspace.as_deref() == Some(name.as_str());
    let asked = WorkspaceName {
        project: place.project.clone(),
        name,
    };
    let workspace = match find(daemon, &asked) {
        Ok(workspace) => workspace,
        Err(failure) => return Outcome::Failed(failure.message),
    };
    let ours = tree::root_of(daemon, agent);
    // From the first check to the end: its session starts nothing in it meanwhile.
    let _removing = own.then(|| Removing::new(daemon, agent, &workspace.name));
    let by = By { agent, ours: &ours };
    match refuse_in_use(daemon, &workspace, Some(by)) {
        Ok(()) => {}
        Err(failure) if failure.code == "refused" => {
            return Outcome::Refused(format!("refused: {}", failure.message));
        }
        Err(failure) => return Outcome::Failed(failure.message),
    }
    // Where the agent goes on, known before anything is touched: the move cannot fail after.
    let moving = match own {
        true => match projects::load_project(daemon, &place.project) {
            Ok(project) => Some(Moving {
                agent: agent.to_owned(),
                main: Place::main(&project, project.folder.clone()),
            }),
            Err(failure) => return Outcome::Failed(failure.message),
        },
        false => None,
    };
    if own {
        // Its commands are not stopped for a removal that cannot start.
        if daemon.preparing.lock().unwrap().contains(&workspace.id) {
            return Outcome::Refused(format!("refused: {}", held(daemon, &workspace).message));
        }
        let runs = match runs_of_tree(daemon, &workspace, &ours) {
            Ok(runs) => runs,
            Err(failure) => return Outcome::Failed(failure.message),
        };
        for run in runs {
            crate::runs::stop_by_removal(daemon, &run.id, agent).await;
        }
    }
    let removed = match removed(
        daemon.clone(),
        asked,
        approved,
        digest,
        moving.as_ref(),
        Some(by),
        steps,
    )
    .await
    {
        Ok(removed) => removed,
        Err(failure) => {
            return match failure.code {
                "refused" if failure.data.is_some_and(|data| data["begun"] == true) => {
                    Outcome::Refused(format!("refused: {}; {BEGUN}", failure.message))
                }
                // What would be lost, which the user's answer did not say to discard.
                "refused"
                    if failure
                        .message
                        .starts_with(&format!("workspace {} of", workspace.name)) =>
                {
                    Outcome::Refused(format!("refused: {}{DECIDED}", failure.message))
                }
                "refused" => Outcome::Refused(format!("refused: {}", failure.message)),
                _ => Outcome::Failed(failure.message),
            };
        }
    };
    let mut said = match left_said(&removed) {
        Some(left) => format!(
            "Workspace {} of project {} is forgotten.{left}",
            workspace.name, workspace.project
        ),
        None => format!(
            "Workspace {} of project {} is removed: its copies of the repositories and its folder are gone.",
            workspace.name, workspace.project
        ),
    };
    if approved.is_some() {
        said.push_str(" The user said to discard what would be lost: it was discarded.");
    }
    said.push_str(&branches_said(&workspace.branch, &removed["branches"]));
    said.push_str(&teardown_said(&removed["teardown"]));
    if let Some(moving) = &moving {
        said.push_str(&format!(
            " The workspace {} is removed; you now work in the project's folder (main), {}: your \
             paths and commands start there.",
            workspace.name,
            moving.main.root.display()
        ));
    }
    Outcome::Done(said)
}

/// What a removal's teardown did, in sentences after the removal's: each step done, each that
/// failed with the end of its output. Nothing when it ran none.
pub fn teardown_said(teardown: &Value) -> String {
    let steps = teardown.as_array().map(Vec::as_slice).unwrap_or_default();
    let mut said = String::new();
    for step in steps {
        let label = step["label"].as_str().unwrap_or_default();
        match step["outcome"].as_str() {
            Some("done") => said.push_str(&format!(" Its teardown step \"{label}\" is done.")),
            Some("skipped") => said.push_str(&format!(
                " Its teardown step \"{label}\" was skipped: the workspace has none of the \
                 repositories it runs in."
            )),
            _ => said.push_str(&format!(
                " Its teardown step \"{label}\" failed, and the removal went on: {}",
                step["output"].as_str().unwrap_or_default()
            )),
        }
    }
    said
}

fn cannot_check(repository: &str, error: &str) -> Failure {
    Failure::refused(format!(
        "cannot check the copy of {repository}, nothing was touched: {error}"
    ))
}

/// What the workspace folder holds outside the worktrees made, which no `git status` sees and the
/// removal of the folder would take: everything but the links Flottille made and the folders
/// holding nothing else (a parent of a worktree, an empty one), in order.
fn outside_files(
    workspace: &Workspace,
    folders: &[PathBuf],
    made: &[PathBuf],
) -> Result<Vec<PathBuf>, String> {
    fn walk(
        dir: &Path,
        folders: &[PathBuf],
        made: &[PathBuf],
        found: &mut Vec<PathBuf>,
    ) -> Result<(), String> {
        let cannot = |error: std::io::Error| unreadable(dir, &error);
        let entries = match std::fs::read_dir(dir) {
            Ok(entries) => entries,
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(()),
            Err(error) => return Err(cannot(error)),
        };
        for entry in entries {
            let path = entry.map_err(cannot)?.path();
            if made.contains(&path) || made_link(folders, &path) {
                continue;
            }
            if std::fs::symlink_metadata(&path).is_ok_and(|m| m.is_dir()) {
                walk(&path, folders, made, found)?;
            } else {
                found.push(path);
            }
        }
        Ok(())
    }
    let mut found = Vec::new();
    if !made.contains(&workspace.folder) {
        walk(&workspace.folder, folders, made, &mut found)?;
    }
    found.sort();
    Ok(found)
}

/// What removing the workspace would lose outside every repository, those `standing` in it too,
/// each sentence with how many files it is of.
fn outside_worktrees(
    workspace: &Workspace,
    folders: &[PathBuf],
    made: &[PathBuf],
    standing: &Standing,
) -> Result<Lost, String> {
    let git = workspace.folder.join(".git");
    let found: Vec<String> = outside_files(workspace, folders, made)?
        .iter()
        .filter(|path| !inside(&standing.nested, path))
        // The repository around the copies is said by a line of its own.
        .filter(|path| !(standing.around && path.starts_with(&git)))
        .map(|path| {
            let shown = path.strip_prefix(&workspace.folder).unwrap_or(path);
            shown.display().to_string()
        })
        .collect();
    let found: Vec<&str> = found.iter().map(String::as_str).collect();
    Ok(by_folder(&found)
        .into_iter()
        .map(|(path, count)| {
            let said = match count {
                1 => format!("{path} is in no repository"),
                _ => format!("{path}: {} files are in no repository", thousands(count)),
            };
            (said, count)
        })
        .collect())
}

/// The files outside every repository as `digest` reads them: each one's path, size and time, and
/// the content of a small one that can be read; then their paths below the workspace's folder.
fn outside_state(
    workspace: &Workspace,
    folders: &[PathBuf],
    made: &[PathBuf],
) -> Result<(String, Vec<String>), String> {
    use std::os::unix::fs::MetadataExt as _;
    const SMALL: u64 = 1 << 20;
    let (mut read, mut loose) = (String::new(), Vec::new());
    for path in outside_files(workspace, folders, made)? {
        let meta = std::fs::symlink_metadata(&path)
            .map_err(|error| format!("cannot read {}: {error}", path.display()))?;
        // One whose content the user cannot read is told by its size and its time alone.
        let content = match () {
            _ if meta.is_symlink() => std::fs::read_link(&path)
                .map(|target| target.display().to_string())
                .unwrap_or_default(),
            _ if meta.is_file() && meta.len() <= SMALL => std::fs::File::open(&path)
                .and_then(|mut file| crate::files::sha256_of(&mut file))
                .unwrap_or_default(),
            _ => String::new(),
        };
        read.push_str(&format!(
            "{}\0{}\0{}.{}\0{content}\0",
            path.display(),
            meta.len(),
            meta.mtime(),
            meta.mtime_nsec()
        ));
        let below = path.strip_prefix(&workspace.folder).unwrap_or(&path);
        loose.push(below.display().to_string());
    }
    Ok((read, loose))
}

/// A link into the project folder, one of `folders` (`project_folders`), made by a `link` or
/// `root_entries` step: one made before the project was moved leads where it was.
fn made_link(folders: &[PathBuf], file: &Path) -> bool {
    std::fs::symlink_metadata(file).is_ok_and(|m| m.is_symlink())
        && std::fs::read_link(file)
            .is_ok_and(|to| folders.iter().any(|folder| to.starts_with(folder)))
}

fn depth(path: &str) -> usize {
    match path {
        "." => 0,
        path => path.split('/').count(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // `/dev/shm`, another disk any user may write to.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_folder_is_gone_only_on_the_disk_it_was_on() {
        let dir = tempfile::tempdir().unwrap();
        let (mount, folder) = (dir.path().join("disk"), dir.path().join("disk/login"));
        std::fs::create_dir(&mount).unwrap();
        let disk = Disk::of(&folder).unwrap().unwrap();
        let now = || presence(&folder, Some(&disk)).unwrap();
        assert_eq!(now(), Presence::Gone);
        std::fs::create_dir(&folder).unwrap();
        assert_eq!(now(), Presence::There);
        std::fs::remove_dir_all(&mount).unwrap();
        assert_eq!(now(), Presence::Away);
        // Another disk where it was, a folder of that name on it or not.
        let other = tempfile::tempdir_in("/dev/shm").unwrap();
        std::os::unix::fs::symlink(other.path(), &mount).unwrap();
        assert_eq!(now(), Presence::Away);
        std::fs::create_dir(&folder).unwrap();
        assert_eq!(now(), Presence::Away);

        // Mounted again under another number: the folder tells it, by its inode alone when the
        // disk gives no date.
        let again = |inode: u64, made: Option<u64>| Disk {
            device: disk.device + 1,
            inode,
            made,
        };
        assert!(disk.is(&again(disk.inode, disk.made)));
        for none in [None, Some(0)] {
            assert!(disk.is(&again(disk.inode, none)));
            assert!(!disk.is(&again(disk.inode + 1, none)));
        }
        let dated = again(disk.inode, Some(1));
        assert!(!dated.is_folder(&again(disk.inode, Some(2))));
    }

    // The mounts are read of Linux's `/proc`.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_disk_mounted_in_a_folder_is_found_whenever_it_was() {
        let point = PathBuf::from("/dev/shm");
        assert_eq!(mounted(&point), Ok(Some(point.clone())));
        // By the path that was asked, below a link too.
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(mounted(dir.path()), Ok(None));
        assert_eq!(mounted(&dir.path().join("gone")), Ok(None));
        let link = dir.path().join("link");
        std::os::unix::fs::symlink("/dev", &link).unwrap();
        let found = mounted(&link).unwrap().unwrap();
        assert!(found.starts_with(&link), "{found:?}");
        assert!(unmounted(&point).unwrap_err().contains("/dev/shm"));
    }

    #[test]
    fn a_repository_standing_in_another_is_read_by_its_digest() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("a.txt"), "a").unwrap();
        let before = repository_state(dir.path(), &[]).unwrap();
        assert_eq!(repository_state(dir.path(), &[]).unwrap(), before);
        std::fs::write(dir.path().join("b.txt"), "b").unwrap();
        assert_ne!(repository_state(dir.path(), &[]).unwrap(), before);
    }

    #[test]
    fn a_lone_commit_is_said_before_the_files_of_every_repository() {
        let names: Vec<String> = (0..20).map(|n| format!("file-{n}.rs")).collect();
        let names: Vec<&str> = names.iter().map(String::as_str).collect();
        let files = |repositories: usize| -> Lost {
            (0..repositories)
                .flat_map(|n| not_committed(&format!("repo-{n}/"), by_folder(&names)))
                .collect()
        };
        let commit = "repo-4 has commits on no remote, kept on its branch login: 1a2b3c work";
        let said = losses_said(vec![commit.to_owned()], files(5));
        assert_eq!(said[0], commit);
        assert_eq!(said.len(), 1 + 100, "whole: the card shows its start");
        // Past the high bound, how many more there are.
        let said = losses_said(vec![commit.to_owned()], files(101));
        assert_eq!(said[0], commit);
        assert_eq!(said.len(), 1 + LOSS_LINES + 1);
        assert_eq!(said.last().unwrap(), "20 more files would be lost");
    }

    /// A project whose setup and teardown give the task `own` a value its bounds no longer take,
    /// as no checked file would: written by hand, past the check.
    fn unfitting() -> Project {
        let data = std::env::temp_dir();
        let mut project = Project::new("app", data.join("app"), vec![".".into()], &data);
        let task: flottille_core::project::Task = serde_json::from_value(json!({
            "line": "tools/db own",
            "params": [{"name": "from", "kind": "string", "pattern": "app", "flag": "--from"}],
        }))
        .unwrap();
        project.tasks.insert("own".into(), task);
        let params = json!({"from": "prod"}).as_object().unwrap().clone();
        project.setup.push(SetupStep {
            task: Some("own".into()),
            params: params.clone(),
            ..SetupStep::default()
        });
        let mut teardown = flottille_core::project::TeardownStep::run("Drop", "x");
        teardown.run = None;
        teardown.task = Some("own".into());
        teardown.params = params;
        project.teardown.push(teardown);
        project
    }

    #[test]
    fn a_step_whose_values_no_longer_fit_its_task_fails_rather_than_run_the_bare_line() {
        let project = unfitting();
        let steps = snapshot(&project, &[".".into()], &[true]);
        match &steps[1].action {
            Action::Run { refused, args, .. } => {
                assert!(args.is_empty());
                let refused = refused.as_deref().unwrap_or_default();
                assert!(refused.contains("from must match app"), "{refused}");
            }
            other => panic!("{other:?}"),
        }
        let teardown = teardown_snapshot(&project, &[".".into()]);
        let refused = teardown[0].refused.as_deref().unwrap_or_default();
        assert!(refused.contains("from must match app"), "{refused}");
    }

    /// Gives a few bytes, then fails.
    struct Failing(bool);

    impl std::io::Read for Failing {
        fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
            if std::mem::replace(&mut self.0, true) {
                return Err(std::io::Error::other("the disk went away"));
            }
            buffer[..4].copy_from_slice(b"half");
            Ok(4)
        }
    }

    /// `git` in `dir`, as the tests' own user, which must succeed.
    // Of the tests Linux alone has.
    #[cfg(target_os = "linux")]
    async fn git_ok(dir: &Path, args: &[&str]) -> String {
        let line = [
            &[
                "-c",
                "user.name=Ada",
                "-c",
                "user.email=ada@example.invalid",
            ][..],
            args,
        ]
        .concat();
        let done = git::run(dir, &line, Class::Work).await.unwrap();
        assert!(done.success, "git {args:?}: {}", done.stderr);
        done.stdout.trim().to_owned()
    }

    /// [`as_laid`] for the one file `path`, with the code git gives it now.
    // Of the tests Linux alone has.
    #[cfg(target_os = "linux")]
    async fn one_as_laid(dir: &Path, snapshot: &str, path: &str) -> bool {
        let status = git::output(
            dir,
            &["status", "--porcelain=v1", "-z", "--", path],
            Class::Read,
        )
        .await
        .unwrap();
        let code = status.get(..3).unwrap_or("   ").to_owned();
        as_laid(dir, snapshot, &[(code, path.to_owned())]).await[0]
    }

    // The daemon's own git is confined, and so refused elsewhere (`confine.rs`).
    #[cfg(target_os = "linux")]
    #[tokio::test]
    async fn a_missing_snapshot_counts_every_change_as_a_loss() {
        let dir = tempfile::tempdir().unwrap();
        let repo = dir.path();
        git_ok(repo, &["init", "--quiet"]).await;
        std::fs::write(repo.join("a.txt"), "a\n").unwrap();
        std::fs::write(repo.join("b.txt"), "b\n").unwrap();
        git_ok(repo, &["add", "--all"]).await;
        git_ok(repo, &["commit", "--quiet", "-m", "start"]).await;
        // The snapshot laid it, then went: pruned, or never received whole.
        let gone = "0123456789abcdef0123456789abcdef01234567";
        std::fs::remove_file(repo.join("a.txt")).unwrap();
        std::fs::write(repo.join("b.txt"), "changed\n").unwrap();

        // Without the snapshot nothing tells the change from the work of the workspace: a loss.
        assert!(!one_as_laid(repo, gone, "a.txt").await);
        assert!(!one_as_laid(repo, gone, "b.txt").await);
        assert!(!one_as_laid(repo, "not-a-commit", "a.txt").await);
        // The snapshot there, a file it does not hold and the workspace deleted is as it laid it.
        let snapshot = git_ok(repo, &["rev-parse", "HEAD"]).await;
        git_ok(repo, &["rm", "--quiet", "--cached", "a.txt"]).await;
        git_ok(repo, &["commit", "--quiet", "-m", "without a"]).await;
        let without = git_ok(repo, &["rev-parse", "HEAD"]).await;
        assert!(one_as_laid(repo, &without, "a.txt").await);
        assert!(!one_as_laid(repo, &snapshot, "a.txt").await);
    }

    // The daemon's own git is confined, and so refused elsewhere (`confine.rs`).
    #[cfg(target_os = "linux")]
    #[tokio::test]
    async fn a_staged_change_put_back_on_disk_is_still_a_loss() {
        let dir = tempfile::tempdir().unwrap();
        let repo = dir.path();
        git_ok(repo, &["init", "--quiet"]).await;
        std::fs::write(repo.join("a.txt"), "start\n").unwrap();
        git_ok(repo, &["add", "--all"]).await;
        git_ok(repo, &["commit", "--quiet", "-m", "start"]).await;
        std::fs::write(repo.join("a.txt"), "laid\n").unwrap();
        git_ok(repo, &["commit", "--quiet", "--all", "-m", "snapshot"]).await;
        let snapshot = git_ok(repo, &["rev-parse", "HEAD"]).await;
        // Laid as `lay_snapshot` lays it: the file changed, the index left at `HEAD`.
        git_ok(repo, &["reset", "--quiet", "HEAD^"]).await;
        assert!(one_as_laid(repo, &snapshot, "a.txt").await);

        // The agent stages its own content, then puts the file back as it was laid: the index
        // holds work the snapshot never had, which a forced removal would lose.
        std::fs::write(repo.join("a.txt"), "the agent's\n").unwrap();
        git_ok(repo, &["add", "a.txt"]).await;
        std::fs::write(repo.join("a.txt"), "laid\n").unwrap();

        assert!(!one_as_laid(repo, &snapshot, "a.txt").await);
    }

    #[test]
    fn only_the_worktree_holding_the_launcher_s_copy_is_forced() {
        let laid = vec!["api".to_owned()];

        // Its changes are all the launch's snapshot: forced, as git still counts them.
        assert!(forced(false, &laid, "api"));
        // Another copy of the workspace laid nothing: what git would refuse to remove stays.
        assert!(!forced(false, &laid, "web"));
        assert!(!forced(false, &[], "api"));
        // What the user approved to lose goes, whatever was laid.
        assert!(forced(true, &laid, "web"));
        assert!(forced(true, &[], "web"));
    }

    /// The daemon may end at any moment of a copy: until it is whole, nothing has its name.
    #[test]
    fn a_file_being_copied_has_its_name_once_it_is_whole() {
        struct Watching<'a>(&'a Path, u8);
        impl std::io::Read for Watching<'_> {
            fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
                assert!(std::fs::symlink_metadata(self.0).is_err(), "half a file");
                if self.1 == 0 {
                    return Ok(0);
                }
                self.1 -= 1;
                buffer[0] = b'x';
                Ok(1)
            }
        }
        let dir = tempfile::tempdir().unwrap();
        let to = dir.path().join("large.bin");
        // What a copy cut before left beside it.
        std::fs::write(dir.path().join(COPYING), "cut").unwrap();
        let permissions = std::fs::metadata(dir.path()).unwrap().permissions();

        write_new(&to, &mut Watching(&to, 3), permissions.clone()).unwrap();

        assert_eq!(std::fs::read_to_string(&to).unwrap(), "xxx");
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);
        // One there already is kept.
        write_new(&to, &mut "other".as_bytes(), permissions).unwrap();
        assert_eq!(std::fs::read_to_string(&to).unwrap(), "xxx");
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);
    }

    #[test]
    fn a_copy_failing_halfway_leaves_no_partial_file() {
        let dir = tempfile::tempdir().unwrap();
        let to = dir.path().join(".env");
        let permissions = std::fs::metadata(dir.path()).unwrap().permissions();

        let written = write_new(&to, &mut Failing(false), permissions);

        assert!(written.is_err());
        // Resuming must see it missing and copy it again, not take it as done.
        assert!(std::fs::symlink_metadata(&to).is_err());
    }
}
