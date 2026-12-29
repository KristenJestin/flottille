//! A place's code on its way to another machine and its new commits on their way back
//! (`docs/remote.md`, "What travels"): git bundles written and read by the user's own `git`, from
//! files only. Nothing here pushes, fetches from a remote or asks anything; what the other side
//! has is a list of object ids its caller carries.

use std::ffi::{OsStr, OsString};
use std::path::Path;

use super::{Class, Output};

/// The uncommitted work of one repository, made a commit on top of `HEAD`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Snapshot {
    /// The branch `HEAD` is on: the name the other side's workspace takes.
    pub branch: String,
    /// The commit `HEAD` was on, the snapshot's parent.
    pub head: String,
    /// The snapshot, held by [`outgoing_ref`].
    pub commit: String,
}

/// What a bundle that was asked for gave.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Bundled {
    /// The bundle file is written.
    Written,
    /// The other side has every commit already: git makes no empty bundle, and no file is written.
    NothingNew,
}

/// What a received bundle laid in the repository, under
/// `refs/flottille/incoming/<machine>/<launch>`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Received {
    /// The sender's snapshot.
    pub snapshot: String,
    /// The commit the sender's branch was on: the base of the workspace's branch.
    pub tip: String,
}

/// The ref that holds a launch's snapshot on the sending side.
pub fn outgoing_ref(launch: &str) -> String {
    format!("refs/flottille/outgoing/{launch}")
}

/// The ref that holds the snapshot of the launch `launch` of `machine` on the receiving side,
/// until its workspace is removed (or its making failed): two machines' launches of one name are
/// two refs.
pub fn incoming_ref(machine: &str, launch: &str) -> String {
    format!("refs/flottille/incoming/{machine}/{launch}")
}

/// The ref the new commits on `branch` of a machine's work for `launch` come back to: two
/// launches from one branch are two refs.
pub fn machines_ref(machine: &str, launch: &str, branch: &str) -> String {
    format!("refs/flottille/machines/{machine}/{launch}/{branch}")
}

/// Removes `reference` from `repository`, when it is there.
pub async fn remove_ref(repository: &Path, reference: &str) -> Result<(), String> {
    if commit_of(repository, reference).await?.is_none() {
        return Ok(());
    }
    output_git(
        repository,
        &["update-ref", "-d", "--end-of-options", reference],
        Class::Work,
    )
    .await
    .map(drop)
}

/// Makes the changed and untracked files of `repository` that are not ignored one commit on top
/// of `HEAD`, held by [`outgoing_ref`]. It is made from a copy of the index: the user's branch,
/// index, files, stash and `HEAD`'s reflog are not touched.
pub async fn snapshot(repository: &Path, launch: &str) -> Result<Snapshot, String> {
    let reference = outgoing_ref(launch);
    one_component(repository, "launch", launch, &reference).await?;
    whole(repository).await?;
    let (branch, head) = standing(repository).await?;
    bounded(repository).await?;
    let tree = work_tree(repository).await?;
    // Its launch's name in it, so that two launches of the same work in the same second are two
    // commits: each is laid, then let go, by its own (`lay_once`).
    let message = format!("Uncommitted work of {branch} for launch {launch}");
    let commit = held(repository, &reference, &head, &tree, &message).await?;
    Ok(Snapshot {
        branch,
        head,
        commit,
    })
}

/// The branch `repository` is on and the commit it is at; why there is nothing to take of it when it
/// is on none, or has none.
pub async fn standing(repository: &Path) -> Result<(String, String), String> {
    let on = run_git(
        repository,
        &["symbolic-ref", "--quiet", "HEAD"],
        Class::Read,
    )
    .await?;
    if !on.success {
        return Err(format!("{} is not on a branch", repository.display()));
    }
    // `--short` would say `heads/<branch>` when a tag has the branch's name.
    let Some(branch) = on.stdout.trim().strip_prefix("refs/heads/") else {
        return Err(format!("{} is not on a branch", repository.display()));
    };
    let branch = branch.to_owned();
    let head = commit_of(repository, "HEAD")
        .await?
        .ok_or_else(|| format!("{} has no commit yet", repository.display()))?;
    Ok((branch, head))
}

/// Refuses uncommitted work longer than a bundle may be, before git writes any of it.
async fn bounded(repository: &Path) -> Result<(), String> {
    let changed = ["diff-index", "-z", "--name-only", "HEAD"];
    let new = ["ls-files", "-z", "--others", "--exclude-standard"];
    let mut paths = output_git(repository, &changed, Class::Work).await?;
    paths.push_str(&output_git(repository, &new, Class::Work).await?);
    let folder = repository.to_owned();
    let size = super::held::read_in(repository, Class::Work, move || {
        let long = |path: &str| std::fs::symlink_metadata(folder.join(path)).map_or(0, |m| m.len());
        let paths = paths.split('\0').filter(|path| !path.is_empty());
        paths.map(long).sum::<u64>()
    })
    .await?;
    if size > crate::travel::MOST_BYTES {
        return Err(format!(
            "the uncommitted work of {} is more than 2 GiB",
            repository.display()
        ));
    }
    Ok(())
}

/// The tree of the files of `repository` as they are, less the ignored ones, made from a copy of
/// its index.
async fn work_tree(repository: &Path) -> Result<String, String> {
    // A linked worktree's index is in its own git folder.
    let index = output_git(
        repository,
        &["rev-parse", "--path-format=absolute", "--git-path", "index"],
        Class::Read,
    )
    .await?;
    let index = Path::new(index.trim_end_matches('\n'));
    let scratch = tempfile::tempdir().map_err(|error| format!("cannot make a folder: {error}"))?;
    let copy = scratch.path().join("index");
    // The copy keeps what the index knows that a tree does not (sparse entries, stat data); a
    // repository with no index yet starts from none.
    if index.exists() {
        std::fs::copy(index, &copy)
            .map_err(|error| format!("cannot copy {}: {error}", index.display()))?;
    }
    let env = [("GIT_INDEX_FILE", copy.as_os_str())];
    // `git add` starts another git in each repository the index links, under that repository's own
    // settings: they leave the copied index for it, then are taken at the commit each is on, which
    // starts none. Not named to `git add` as left out: it refuses one below an ignored folder.
    let linked = linked(repository, &env).await?;
    let update = async |how: &str| {
        if linked.is_empty() {
            return Ok(String::new());
        }
        let args: Vec<&str> = ["update-index", how, "--"]
            .into_iter()
            .chain(linked.iter().map(String::as_str))
            .collect();
        output_git_with(repository, &args, Class::Work, &env).await
    };
    update("--force-remove").await?;
    output_git_with(repository, &["add", "--all"], Class::Work, &env).await?;
    update("--add").await?;
    let tree = output_git_with(repository, &["write-tree"], Class::Work, &env).await?;
    Ok(tree.trim().to_owned())
}

/// A snapshot of nothing uncommitted on `commit`, held by [`outgoing_ref`], for the branch `branch`
/// that starts there: what goes to another machine, or is laid here, is then that commit alone.
pub async fn start(
    repository: &Path,
    launch: &str,
    branch: &str,
    commit: &str,
) -> Result<Snapshot, String> {
    let reference = outgoing_ref(launch);
    one_component(repository, "launch", launch, &reference).await?;
    whole(repository).await?;
    let tree = output_git(
        repository,
        &["rev-parse", "--verify", &format!("{commit}^{{tree}}")],
        Class::Read,
    )
    .await?;
    let message = format!("Start of {branch}");
    let snapshot = held(repository, &reference, commit, tree.trim(), &message).await?;
    Ok(Snapshot {
        branch: branch.to_owned(),
        head: commit.to_owned(),
        commit: snapshot,
    })
}

/// The files `snapshot` changes over the commit it is on.
pub async fn changed(repository: &Path, snapshot: &Snapshot) -> Result<u64, String> {
    let args = [
        "diff-tree",
        "-r",
        "-z",
        "--name-only",
        "--no-renames",
        &snapshot.head,
        &snapshot.commit,
    ];
    let listed = output_git(repository, &args, Class::Work).await?;
    Ok(listed.split('\0').filter(|path| !path.is_empty()).count() as u64)
}

/// The refs of `repository` that hold `snapshot` for its launch.
async fn holding(repository: &Path, snapshot: &str) -> Result<Vec<String>, String> {
    let points = format!("--points-at={snapshot}");
    let args = [
        "for-each-ref",
        "--format=%(refname)",
        &points,
        "refs/flottille/outgoing",
    ];
    let listed = output_git(repository, &args, Class::Read).await?;
    Ok(listed.lines().map(str::to_owned).collect())
}

/// Lays `snapshot`, taken in `repository` of the place of the agent that launched, on the worktree
/// made for its session, once: the ref that holds it goes with it, so that a preparation resumed
/// before that lays it, and one after does not.
pub async fn lay_once(repository: &Path, worktree: &Path, snapshot: &str) -> Result<(), String> {
    if holding(repository, snapshot).await?.is_empty() {
        return Ok(());
    }
    if let Err(why) = lay_snapshot(worktree, snapshot).await {
        if !partly_laid(worktree, snapshot).await? {
            return Err(why);
        }
        // A git killed as it laid leaves its lock; nobody else works there yet.
        let lock = [
            "rev-parse",
            "--path-format=absolute",
            "--git-path",
            "index.lock",
        ];
        let lock = output_git(worktree, &lock, Class::Read).await?;
        let _ = std::fs::remove_file(lock.trim_end_matches('\n'));
        let again = ["read-tree", "--reset", "-u", snapshot];
        output_git(worktree, &again, Class::Work).await?;
        output_git(worktree, &["reset", "--quiet"], Class::Work).await?;
    }
    let_go(repository, snapshot).await
}

/// Whether all that is changed in `worktree` is as `snapshot` has it: files it laid before it was
/// stopped, and nothing else's.
async fn partly_laid(worktree: &Path, snapshot: &str) -> Result<bool, String> {
    let changes = async |tree: &str| {
        let args = ["diff-tree", "-r", "-z", "--no-renames", "HEAD", tree];
        let listed = output_git(worktree, &args, Class::Work).await?;
        let fields: Vec<&str> = listed.split_terminator('\0').collect();
        Ok::<_, String>(fields.chunks(2).map(|one| one.concat()).collect::<Vec<_>>())
    };
    if commit_of(worktree, "HEAD").await? != commit_of(worktree, &format!("{snapshot}^")).await? {
        return Ok(false);
    }
    let brought = changes(snapshot).await?;
    let now = changes(&work_tree(worktree).await?).await?;
    Ok(now.iter().all(|change| brought.contains(change)))
}

/// Removes the refs a daemon that stopped before `since` (in seconds) left in `repository`, but for
/// the snapshots of `kept`, which a preparation is still to lay.
pub async fn sweep(repository: &Path, since: u64, kept: &[String]) -> Result<(), String> {
    let format = "--format=%(objectname) %(committerdate:unix) %(refname)";
    let args = ["for-each-ref", format, "refs/flottille/outgoing"];
    for line in output_git(repository, &args, Class::Read).await?.lines() {
        let [commit, date, reference] = line.splitn(3, ' ').collect::<Vec<_>>()[..] else {
            continue;
        };
        if date.parse().is_ok_and(|date: u64| date < since) && !kept.iter().any(|k| k == commit) {
            remove_ref(repository, reference).await?;
        }
    }
    Ok(())
}

/// Removes the refs of `repository` that hold `snapshot`.
pub async fn let_go(repository: &Path, snapshot: &str) -> Result<(), String> {
    for reference in holding(repository, snapshot).await? {
        remove_ref(repository, &reference).await?;
    }
    Ok(())
}

/// The commit of `tree` on `parent`, held by `reference`.
async fn held(
    repository: &Path,
    reference: &str,
    parent: &str,
    tree: &str,
    message: &str,
) -> Result<String, String> {
    // The snapshot is laid as uncommitted changes, never kept as a commit: it carries Flottille's
    // name rather than needing the user's, and is never signed.
    let name = OsStr::new("Flottille");
    let email = OsStr::new("flottille@localhost");
    let identity = [
        ("GIT_AUTHOR_NAME", name),
        ("GIT_AUTHOR_EMAIL", email),
        ("GIT_COMMITTER_NAME", name),
        ("GIT_COMMITTER_EMAIL", email),
    ];
    let commit = output_git_with(
        repository,
        &[
            "commit-tree",
            "--no-gpg-sign",
            "-p",
            parent,
            "-m",
            message,
            tree,
        ],
        Class::Read,
        &identity,
    )
    .await?;
    let commit = commit.trim().to_owned();
    output_git(
        repository,
        &["update-ref", "--end-of-options", reference, &commit],
        Class::Read,
    )
    .await?;
    Ok(commit)
}

/// The repositories standing in `repository` that the index of `env` links, by their paths.
async fn linked(repository: &Path, env: &[(&str, &OsStr)]) -> Result<Vec<String>, String> {
    let listed = ["ls-files", "--stage", "-z", "--full-name", ":/"];
    let listed = output_git_with(repository, &listed, Class::Read, env).await?;
    Ok(listed
        .split('\0')
        .filter_map(|entry| entry.strip_prefix("160000 ")?.split_once('\t'))
        .map(|(_, path)| path.to_owned())
        .filter(|path| std::fs::symlink_metadata(repository.join(path).join(".git")).is_ok())
        // One below a symbolic link is no longer there to git, which does not go through it.
        .filter(|path| {
            let mut way = Path::new(path)
                .ancestors()
                .filter(|at| *at != Path::new(""));
            !way.any(|at| repository.join(at).is_symlink())
        })
        .collect())
}

/// Writes to `file` a bundle of the launch's snapshot and the history of its branch below it,
/// past the commits of `has` that this repository knows (the bundle's prerequisites; an id it
/// does not know is left out). The snapshot's parent is the branch as it was when it was made.
pub async fn outgoing(
    repository: &Path,
    launch: &str,
    has: &[String],
    file: &Path,
) -> Result<Bundled, String> {
    let reference = outgoing_ref(launch);
    one_component(repository, "launch", launch, &reference).await?;
    whole(repository).await?;
    if commit_of(repository, &reference).await?.is_none() {
        return Err(format!("launch {launch} has no snapshot"));
    }
    bundle(repository, &reference, has, file).await
}

/// Writes to `file` a bundle of the commits of `branch` past those of `has` (what this side was
/// sent), for their way back.
pub async fn returning(
    repository: &Path,
    branch: &str,
    has: &[String],
    file: &Path,
) -> Result<Bundled, String> {
    check_branch(repository, branch).await?;
    whole(repository).await?;
    let reference = format!("refs/heads/{branch}");
    if commit_of(repository, &reference).await?.is_none() {
        return Err(format!("{} has no branch {branch}", repository.display()));
    }
    bundle(repository, &reference, has, file).await
}

async fn bundle(
    repository: &Path,
    reference: &str,
    has: &[String],
    file: &Path,
) -> Result<Bundled, String> {
    let mut known = Vec::new();
    for id in has.iter().filter(|id| object_id(id)) {
        if commit_of(repository, id).await?.is_some() {
            known.push(id.as_str());
        }
    }
    let mut revisions = vec![reference];
    if !known.is_empty() {
        revisions.push("--not");
        revisions.extend(&known);
    }
    let mut count = vec!["rev-list", "--count"];
    count.extend(&revisions);
    if output_git(repository, &count, Class::Work).await?.trim() == "0" {
        return Ok(Bundled::NothingNew);
    }
    let mut create: Vec<OsString> = ["bundle", "create", "--quiet", "--end-of-options"]
        .map(OsString::from)
        .into();
    create.push(file.as_os_str().to_owned());
    create.extend(revisions.iter().map(OsString::from));
    output_git(repository, &create, Class::Work).await?;
    Ok(Bundled::Written)
}

/// Whether `bundle` can be fetched in `repository`: a bundle git can read, whose prerequisites
/// the repository has.
pub async fn verify(repository: &Path, bundle: &Path) -> Result<(), String> {
    whole(repository).await?;
    let args: [&OsStr; 5] = [
        "bundle".as_ref(),
        "verify".as_ref(),
        "--quiet".as_ref(),
        "--end-of-options".as_ref(),
        bundle.as_os_str(),
    ];
    output_git(repository, &args, Class::Work)
        .await
        .map(drop)
        .map_err(|reason| format!("the bundle is refused: {reason}"))
}

/// Fetches the bundle of `machine`'s launch into `repository`, under [`incoming_ref`]: no branch
/// of the repository moves. A bundle refused by [`verify`], or whose pack or objects git cannot
/// read or finds malformed, fetches nothing.
pub async fn receive(
    repository: &Path,
    bundle: &Path,
    machine: &str,
    launch: &str,
) -> Result<Received, String> {
    let into = incoming_ref(machine, launch);
    one_component(repository, "machine", machine, &into).await?;
    one_component(repository, "launch", launch, &into).await?;
    let refspec = format!("+{}:{into}", outgoing_ref(launch));
    fetch(repository, bundle, &refspec).await?;
    let snapshot = commit_of(repository, &into)
        .await?
        .ok_or_else(|| format!("the bundle holds no snapshot of launch {launch}"))?;
    let tip = commit_of(repository, &format!("{snapshot}^"))
        .await?
        .ok_or_else(|| format!("the snapshot of launch {launch} has no parent"))?;
    Ok(Received { snapshot, tip })
}

/// A repository never received: made at `folder` from the bundle alone, never from a remote, and
/// given none. A refused bundle leaves no folder behind.
pub async fn clone(
    folder: &Path,
    bundle: &Path,
    machine: &str,
    launch: &str,
) -> Result<Received, String> {
    std::fs::create_dir(folder)
        .map_err(|error| format!("cannot make {}: {error}", folder.display()))?;
    let made = async {
        output_git(folder, &["init", "--quiet"], Class::Read).await?;
        receive(folder, bundle, machine, launch).await
    }
    .await;
    if made.is_err() {
        let _ = std::fs::remove_dir_all(folder);
    }
    made
}

/// The first of `wanted`, `wanted-2`, `wanted-3`… that is no branch of `repository`, nor the one
/// it is on with no commit yet, as one made by [`clone`] is: git puts no worktree on it.
pub async fn free_branch(repository: &Path, wanted: &str) -> Result<String, String> {
    check_branch(repository, wanted).await?;
    let on = run_git(
        repository,
        &["symbolic-ref", "--quiet", "HEAD"],
        Class::Read,
    )
    .await?;
    let mut name = wanted.to_owned();
    for n in 2.. {
        let reference = format!("refs/heads/{name}");
        if on.stdout.trim() != reference && commit_of(repository, &reference).await?.is_none() {
            break;
        }
        name = format!("{wanted}-{n}");
    }
    Ok(name)
}

/// Lays `snapshot` on the clean worktree at `worktree`, whose `HEAD` is its parent, as
/// uncommitted changes: the files as the sender's were, the index left at `HEAD`, so that a file
/// the sender changed, removed or made executable is changed, removed or executable and unstaged
/// here, and a file `HEAD` does not have is untracked.
pub async fn lay_snapshot(worktree: &Path, snapshot: &str) -> Result<(), String> {
    let head = commit_of(worktree, "HEAD").await?;
    let parent = commit_of(worktree, &format!("{snapshot}^")).await?;
    if head.is_none() || head != parent {
        return Err(format!(
            "the snapshot {snapshot} is not on top of {}",
            worktree.display()
        ));
    }
    // A change already there would be mixed with the sender's, or half laid over.
    let changed = output_git(worktree, &["status", "--porcelain"], Class::Work).await?;
    if !changed.trim().is_empty() {
        return Err(format!(
            "{} has changes of its own: the snapshot is not laid on them",
            worktree.display()
        ));
    }
    output_git(
        worktree,
        &["read-tree", "-m", "-u", "HEAD", snapshot],
        Class::Work,
    )
    .await?;
    output_git(worktree, &["reset", "--quiet"], Class::Work).await?;
    Ok(())
}

/// Fetches the commits a machine sent back for `launch` into [`machines_ref`] for `branch`, never
/// onto a branch of the user's: the ref the bundle holds, whatever its name there. A name that
/// would write anywhere else is refused before anything is read.
pub async fn fetch_returned(
    repository: &Path,
    bundle: &Path,
    machine: &str,
    launch: &str,
    branch: &str,
) -> Result<String, String> {
    let into = machines_ref(machine, launch, branch);
    one_component(repository, "machine", machine, &into).await?;
    one_component(repository, "launch", launch, &into).await?;
    check_branch(repository, branch).await?;
    let list: [&OsStr; 4] = [
        "bundle".as_ref(),
        "list-heads".as_ref(),
        "--end-of-options".as_ref(),
        bundle.as_os_str(),
    ];
    let heads = output_git(repository, &list, Class::Read)
        .await
        .map_err(|reason| format!("the bundle is refused: {reason}"))?;
    let sent: Vec<&str> = heads
        .lines()
        .filter_map(|line| line.split_once(' ').map(|(_, name)| name))
        .collect();
    let [theirs] = sent[..] else {
        return Err(format!(
            "the bundle holds {} refs, not one branch",
            sent.len()
        ));
    };
    if !theirs.starts_with("refs/heads/") || !valid_ref(repository, theirs).await? {
        return Err(format!("the bundle holds {theirs}, not a branch"));
    }
    fetch(repository, bundle, &format!("+{theirs}:{into}")).await?;
    Ok(into)
}

/// Verifies `bundle`, then fetches `refspec` from it, from the file alone.
async fn fetch(repository: &Path, bundle: &Path, refspec: &str) -> Result<(), String> {
    let fetched = fetch_whole(repository, bundle, refspec).await;
    match fetched {
        Err(why) if shallow(repository).await => Err(format!(
            "{why}; {}",
            unshallow(&repository.display().to_string())
        )),
        fetched => fetched,
    }
}

async fn fetch_whole(repository: &Path, bundle: &Path, refspec: &str) -> Result<(), String> {
    verify(repository, bundle).await?;
    let mut args: Vec<OsString> = [
        // A bundle is read through git's "file" transport: a configuration that refuses it
        // (meant for submodules and remotes) is not about a file of Flottille's own.
        "-c",
        "protocol.file.allow=always",
        // The objects come from another machine: each is checked before any is kept.
        "-c",
        "fetch.fsckObjects=true",
        "-c",
        "transfer.fsckObjects=true",
        "fetch",
        "--quiet",
        "--no-tags",
        "--no-write-fetch-head",
        "--no-recurse-submodules",
        // The user's repository is maintained when they say so, not by a launch's fetch.
        "--no-auto-maintenance",
        "--end-of-options",
    ]
    .map(OsString::from)
    .into();
    args.push(bundle.as_os_str().to_owned());
    args.push(refspec.into());
    // The daemon's git reaches no remote by default (`super::command`): the file alone here.
    let file = [("GIT_ALLOW_PROTOCOL", OsStr::new("file"))];
    output_git_with(repository, &args, Class::Work, &file)
        .await
        .map(drop)
        .map_err(|reason| format!("the bundle could not be fetched: {reason}"))
}

/// Set on every git this module runs: none of it reaches the network. A partial clone fetches
/// a missing object from its remote when asked about it, and the ids asked about come from the
/// other machine. Git LFS objects do not travel ("What this does not cover"), their pointers do:
/// the receiver's smudge filter downloads nothing and leaves the pointer. Clean filters still run
/// on the sending side, locally, as the user's own `git add` would run them.
fn offline() -> [(&'static str, &'static OsStr); 2] {
    [
        ("GIT_NO_LAZY_FETCH", OsStr::new("1")),
        ("GIT_LFS_SKIP_SMUDGE", OsStr::new("1")),
    ]
}

async fn run_git<S: AsRef<OsStr>>(dir: &Path, args: &[S], class: Class) -> Result<Output, String> {
    super::run_with(dir, args, class, &offline()).await
}

async fn output_git<S: AsRef<OsStr>>(
    dir: &Path,
    args: &[S],
    class: Class,
) -> Result<String, String> {
    output_git_with(dir, args, class, &[]).await
}

async fn output_git_with<S: AsRef<OsStr>>(
    dir: &Path,
    args: &[S],
    class: Class,
    env: &[(&str, &OsStr)],
) -> Result<String, String> {
    let mut all = offline().to_vec();
    all.extend_from_slice(env);
    super::output_with(dir, args, class, &all).await
}

/// Refuses a partial clone: its missing objects are on its remote, which nothing here contacts,
/// and a bundle of it would lack them.
async fn whole(repository: &Path) -> Result<(), String> {
    let partial = run_git(
        repository,
        &["config", "--get", "extensions.partialClone"],
        Class::Read,
    )
    .await?
    .success;
    let promisors = run_git(
        repository,
        &[
            "config",
            "--type=bool",
            "--get-regexp",
            r"^remote\..*\.promisor$",
        ],
        Class::Read,
    )
    .await?;
    if partial || promisors.stdout.lines().any(|line| line.ends_with(" true")) {
        return Err(format!(
            "{} is a partial clone: what it lacks is on its remote, and nothing is fetched from it",
            repository.display()
        ));
    }
    Ok(())
}

/// Whether `repository` is a shallow clone: its history stops at commits whose parents it lacks.
pub async fn shallow(repository: &Path) -> bool {
    output_git(
        repository,
        &["rev-parse", "--is-shallow-repository"],
        Class::Read,
    )
    .await
    .is_ok_and(|said| said.trim() == "true")
}

/// What to do of the shallow clone `what`, whose code cannot travel.
pub fn unshallow(what: &str) -> String {
    format!(
        "{what} is a shallow clone, which lacks a part of its history: run `git fetch --unshallow` \
         in it, then launch again"
    )
}

/// Refuses `name` unless it is one component of a ref name, `reference` being the ref it makes.
async fn one_component(dir: &Path, what: &str, name: &str, reference: &str) -> Result<(), String> {
    if name.is_empty() || name.contains('/') || !valid_ref(dir, reference).await? {
        return Err(format!("{name:?} is not a {what} name git accepts"));
    }
    Ok(())
}

/// Refuses `branch` unless git would take it for a branch name.
async fn check_branch(dir: &Path, branch: &str) -> Result<(), String> {
    if branch.starts_with('-')
        || branch == "HEAD"
        || !valid_ref(dir, &format!("refs/heads/{branch}")).await?
    {
        return Err(format!("{branch:?} is not a branch name git accepts"));
    }
    Ok(())
}

async fn valid_ref(dir: &Path, reference: &str) -> Result<bool, String> {
    Ok(run_git(dir, &["check-ref-format", reference], Class::Read)
        .await?
        .success)
}

/// The commit `revision` leads to; none when it leads to none.
async fn commit_of(dir: &Path, revision: &str) -> Result<Option<String>, String> {
    let shown = run_git(
        dir,
        &[
            "rev-parse",
            "--verify",
            "--quiet",
            "--end-of-options",
            &format!("{revision}^{{commit}}"),
        ],
        Class::Read,
    )
    .await?;
    Ok(shown.success.then(|| shown.stdout.trim().to_owned()))
}

/// A full object id, SHA-1 or SHA-256, as git writes it.
fn object_id(id: &str) -> bool {
    matches!(id.len(), 40 | 64) && id.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

// Of what the daemon's own git carries, which is confined, and so refused elsewhere (`confine.rs`).
#[cfg(target_os = "linux")]
#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;
    use std::os::unix::fs::PermissionsExt;
    use std::path::PathBuf;

    /// `git` as the tests' own user: no configuration of the machine's, a name for commits.
    fn git_command(dir: &Path, args: &[&str]) -> std::process::Command {
        let mut command = std::process::Command::new("git");
        command
            .arg("-C")
            .arg(dir)
            .args(args)
            .env("HOME", crate::git::tests::home())
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_TERMINAL_PROMPT", "0")
            // Reading must not refresh the index whose bytes are compared.
            .env("GIT_OPTIONAL_LOCKS", "0")
            .env("GIT_AUTHOR_NAME", "Ada")
            .env("GIT_AUTHOR_EMAIL", "ada@example.invalid")
            .env("GIT_COMMITTER_NAME", "Ada")
            .env("GIT_COMMITTER_EMAIL", "ada@example.invalid");
        command
    }

    fn git(dir: &Path, args: &[&str]) -> String {
        let output = git_command(dir, args).output().unwrap();
        assert!(
            output.status.success(),
            "git {args:?}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8(output.stdout).unwrap().trim().to_owned()
    }

    fn write(path: &Path, text: &str) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }

    fn executable(path: &Path, yes: bool) {
        let mode = if yes { 0o755 } else { 0o644 };
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)).unwrap();
    }

    fn is_executable(path: &Path) -> bool {
        std::fs::metadata(path).unwrap().permissions().mode() & 0o111 != 0
    }

    /// A repository on `feature` with a first commit: files, a script, an ignore rule.
    fn repository(dir: &Path) -> PathBuf {
        let repo = dir.join("sender");
        std::fs::create_dir_all(&repo).unwrap();
        git(&repo, &["init", "--quiet", "--initial-branch=feature"]);
        write(&repo.join("a.txt"), "a\n");
        write(&repo.join("b.txt"), "b\n");
        write(&repo.join("gone.txt"), "gone\n");
        write(&repo.join("src/run.sh"), "#!/bin/sh\n");
        executable(&repo.join("src/run.sh"), true);
        write(&repo.join(".gitignore"), ".env\ntarget/\n");
        git(&repo, &["add", "--all"]);
        git(&repo, &["commit", "--quiet", "-m", "first"]);
        repo
    }

    fn commit(repo: &Path, file: &str, text: &str) -> String {
        write(&repo.join(file), text);
        git(repo, &["add", "--", file]);
        git(repo, &["commit", "--quiet", "-m", file]);
        git(repo, &["rev-parse", "HEAD"])
    }

    /// Every ref and the commit it is on.
    fn refs(repo: &Path) -> String {
        git(repo, &["for-each-ref", "--format=%(refname) %(objectname)"])
    }

    /// The objects the repository holds, loose and packed.
    fn objects(repo: &Path) -> Vec<String> {
        git(repo, &["count-objects", "-v"])
            .lines()
            .filter(|line| line.starts_with("count:") || line.starts_with("in-pack:"))
            .map(str::to_owned)
            .collect()
    }

    /// The files of a checkout, but its git folder and what it ignores: their bytes and whether
    /// they are executable.
    fn files(root: &Path) -> BTreeMap<String, (Vec<u8>, bool)> {
        let listed = git(
            root,
            &[
                "ls-files",
                "--cached",
                "--others",
                "--exclude-standard",
                "-z",
            ],
        );
        listed
            .split('\0')
            .filter(|name| !name.is_empty() && root.join(name).exists())
            .map(|name| {
                let path = root.join(name);
                (
                    name.to_owned(),
                    (std::fs::read(&path).unwrap(), is_executable(&path)),
                )
            })
            .collect()
    }

    fn status(repo: &Path) -> String {
        git(repo, &["status", "--porcelain=v2", "--untracked-files=all"])
    }

    /// Everything of the user's a snapshot must leave as it was.
    fn user_state(repo: &Path) -> Vec<String> {
        let index = git(
            repo,
            &["rev-parse", "--path-format=absolute", "--git-path", "index"],
        );
        let bytes = std::fs::read(index).unwrap();
        vec![
            format!("{bytes:?}"),
            status(repo),
            git(repo, &["stash", "list"]),
            git(repo, &["rev-parse", "HEAD"]),
            git(repo, &["symbolic-ref", "HEAD"]),
            git(repo, &["reflog", "show", "HEAD"]),
            git(repo, &["for-each-ref", "refs/heads", "refs/stash"]),
            format!("{:?}", files(repo)),
        ]
    }

    /// The prerequisites written in a bundle's header.
    fn prerequisites(bundle: &Path) -> Vec<String> {
        let bytes = std::fs::read(bundle).unwrap();
        let end = bytes.windows(2).position(|w| w == b"\n\n").unwrap();
        String::from_utf8_lossy(&bytes[..end])
            .lines()
            .filter_map(|line| line.strip_prefix('-'))
            .map(|line| line.split(' ').next().unwrap().to_owned())
            .collect()
    }

    /// Sends the work of `sender` as launch `launch` to a new repository at `receiver`, and makes
    /// its workspace at `worktree` with its snapshot laid.
    async fn travel(sender: &Path, launch: &str, receiver: &Path, worktree: &Path) -> Snapshot {
        let snapshot = snapshot(sender, launch).await.unwrap();
        let file = receiver.with_extension("bundle");
        let bundled = outgoing(sender, launch, &[], &file).await.unwrap();
        assert_eq!(bundled, Bundled::Written);
        let received = clone(receiver, &file, "pc", launch).await.unwrap();
        assert_eq!(received.snapshot, snapshot.commit);
        assert_eq!(received.tip, snapshot.head);
        make_workspace(receiver, &snapshot.branch, &received, worktree).await;
        snapshot
    }

    /// What the workspace creation does with what was received: a worktree on a free branch at
    /// the sender's tip, the snapshot laid on it.
    async fn make_workspace(
        receiver: &Path,
        wanted: &str,
        received: &Received,
        worktree: &Path,
    ) -> String {
        let branch = free_branch(receiver, wanted).await.unwrap();
        let target = worktree.to_str().unwrap();
        git(
            receiver,
            &[
                "worktree",
                "add",
                "--quiet",
                "-b",
                &branch,
                target,
                &received.tip,
            ],
        );
        lay_snapshot(worktree, &received.snapshot).await.unwrap();
        branch
    }

    #[tokio::test]
    async fn two_launches_of_the_same_work_are_each_laid_once() {
        let dir = tempfile::tempdir().unwrap();
        let repo = repository(&dir.path().join("app"));
        write(&repo.join("new.txt"), "new\n");
        let one = snapshot(&repo, "one").await.unwrap();
        let two = snapshot(&repo, "two").await.unwrap();
        assert_ne!(one.commit, two.commit);

        for (name, taken) in [("one", &one), ("two", &two)] {
            let worktree = dir.path().join(name);
            let at = worktree.to_str().unwrap();
            git(
                &repo,
                &["worktree", "add", "--quiet", "-b", name, at, &one.head],
            );
            lay_once(&repo, &worktree, &taken.commit).await.unwrap();
            assert_eq!(status(&worktree), status(&repo), "{name}");
            // Laid again by a preparation that is resumed: nothing is done.
            std::fs::remove_file(worktree.join("new.txt")).unwrap();
            lay_once(&repo, &worktree, &taken.commit).await.unwrap();
            assert!(!worktree.join("new.txt").exists(), "{name}");
        }
        assert_eq!(git(&repo, &["for-each-ref", "refs/flottille/outgoing"]), "");
    }

    #[tokio::test]
    async fn a_laying_stopped_part_way_knows_its_own_files_and_no_one_else_s() {
        let dir = tempfile::tempdir().unwrap();
        let repo = repository(&dir.path().join("app"));
        write(&repo.join("new.txt"), "new\n");
        write(&repo.join("a.txt"), "a, changed\n");
        std::fs::remove_file(repo.join("gone.txt")).unwrap();
        // Laid whole, its ref still there; laid in part; laid, and a file of someone's beside it.
        for (name, laid, theirs) in [
            ("whole", true, false),
            ("part", false, false),
            ("not", true, true),
        ] {
            let taken = snapshot(&repo, name).await.unwrap();
            let worktree = dir.path().join(name);
            let at = worktree.to_str().unwrap();
            git(
                &repo,
                &["worktree", "add", "--quiet", "-b", name, at, &taken.head],
            );
            match laid {
                true => lay_snapshot(&worktree, &taken.commit).await.unwrap(),
                false => write(&worktree.join("new.txt"), "new\n"),
            }
            if theirs {
                write(&worktree.join("theirs.txt"), "theirs\n");
            }

            let again = lay_once(&repo, &worktree, &taken.commit).await;

            assert_eq!(again.is_ok(), !theirs, "{name}: {again:?}");
            if theirs {
                assert_eq!(
                    std::fs::read_to_string(worktree.join("theirs.txt")).unwrap(),
                    "theirs\n"
                );
            } else {
                assert_eq!(status(&worktree), status(&repo), "{name}");
                assert_eq!(git(&repo, &["for-each-ref", "refs/flottille/outgoing"]), "");
            }
        }
    }

    #[tokio::test]
    async fn uncommitted_work_past_the_ceiling_is_refused_before_it_is_written() {
        let dir = tempfile::tempdir().unwrap();
        let repo = repository(dir.path());
        // A hole: it takes no room on the disk.
        let long = std::fs::File::create(repo.join("long.bin")).unwrap();
        long.set_len(crate::travel::MOST_BYTES + 1).unwrap();
        let before = objects(&repo);

        let refused = snapshot(&repo, "one").await.unwrap_err();

        assert!(refused.contains("is more than 2 GiB"), "{refused}");
        assert_eq!(objects(&repo), before);
        assert_eq!(git(&repo, &["for-each-ref", "refs/flottille/outgoing"]), "");
    }

    #[tokio::test]
    async fn a_sweep_removes_what_a_stopped_daemon_left_and_nothing_still_to_lay() {
        let dir = tempfile::tempdir().unwrap();
        let repo = repository(dir.path());
        let kept = snapshot(&repo, "kept").await.unwrap().commit;
        snapshot(&repo, "left").await.unwrap();

        sweep(&repo, 0, &[]).await.unwrap();
        assert_eq!(
            git(&repo, &["for-each-ref", "refs/flottille/outgoing"])
                .lines()
                .count(),
            2
        );

        sweep(&repo, u64::MAX, &[kept]).await.unwrap();
        let left = git(
            &repo,
            &[
                "for-each-ref",
                "--format=%(refname)",
                "refs/flottille/outgoing",
            ],
        );
        assert_eq!(left, "refs/flottille/outgoing/kept");
    }

    #[tokio::test]
    async fn a_snapshot_takes_a_link_below_an_ignored_folder() {
        let dir = tempfile::tempdir().unwrap();
        let repo = repository(dir.path());
        let kit = repo.join("vendor/kit");
        std::fs::create_dir_all(&kit).unwrap();
        git(&kit, &["init", "--quiet", "--initial-branch=main"]);
        commit(&kit, "k.txt", "k\n");
        git(&repo, &["add", "--", "vendor/kit"]);
        write(&repo.join(".gitignore"), "vendor/\n");
        git(&repo, &["add", "--", ".gitignore"]);
        git(&repo, &["commit", "--quiet", "-m", "link the kit"]);
        let further = commit(&kit, "k.txt", "more\n");
        write(&repo.join("a.txt"), "changed\n");
        let before = git(&repo, &["ls-files", "--stage"]);

        let made = snapshot(&repo, "l1").await.unwrap();

        let tree = git(&repo, &["ls-tree", "-r", &made.commit, "vendor/"]);
        assert!(tree.contains(&further), "{tree}");
        assert_eq!(
            git(&repo, &["show", &format!("{}:a.txt", made.commit)]),
            "changed"
        );
        assert_eq!(git(&repo, &["ls-files", "--stage"]), before);
    }

    #[tokio::test]
    async fn a_snapshot_goes_through_no_symbolic_link_to_a_linked_repository() {
        let dir = tempfile::tempdir().unwrap();
        let repo = repository(dir.path());
        let kit = repo.join("d/kit");
        std::fs::create_dir_all(&kit).unwrap();
        git(&kit, &["init", "--quiet", "--initial-branch=main"]);
        commit(&kit, "k.txt", "k\n");
        git(&repo, &["add", "--", "d/kit"]);
        git(&repo, &["commit", "--quiet", "-m", "link the kit"]);
        let elsewhere = dir.path().join("elsewhere");
        std::fs::rename(repo.join("d"), &elsewhere).unwrap();
        std::os::unix::fs::symlink(&elsewhere, repo.join("d")).unwrap();

        let made = snapshot(&repo, "l1").await.unwrap();

        let tree = git(&repo, &["ls-tree", &made.commit, "d"]);
        assert!(tree.starts_with("120000 blob"), "{tree}");
    }

    #[tokio::test]
    async fn a_snapshot_takes_a_linked_repository_s_commit_and_starts_no_git_in_it() {
        let dir = tempfile::tempdir().unwrap();
        let repo = repository(dir.path());
        let kit = repo.join("kit");
        std::fs::create_dir(&kit).unwrap();
        git(&kit, &["init", "--quiet", "--initial-branch=main"]);
        write(&kit.join(".gitattributes"), "*.txt filter=own\n");
        commit(&kit, "k.txt", "k\n");
        git(&repo, &["add", "--", "kit"]);
        git(&repo, &["commit", "--quiet", "-m", "link the kit"]);
        let ran = dir.path().join("ran");
        let program = dir.path().join("own.sh");
        write(
            &program,
            &format!("#!/bin/sh\necho ran >> '{}'\ncat\n", ran.display()),
        );
        executable(&program, true);
        git(
            &kit,
            &["config", "filter.own.clean", program.to_str().unwrap()],
        );
        let rewritten = || write(&kit.join("k.txt"), "k\n");
        // The program is one git runs when it looks into the linked repository.
        rewritten();
        git(&repo, &["status", "--porcelain"]);
        assert!(ran.exists());
        std::fs::remove_file(&ran).unwrap();
        rewritten();

        snapshot(&repo, "l1").await.unwrap();

        assert!(!ran.exists(), "its program ran");

        git(
            &kit,
            &["commit", "--quiet", "--allow-empty", "-m", "further"],
        );
        let further = git(&kit, &["rev-parse", "HEAD"]);
        write(&repo.join("a.txt"), "changed\n");

        let made = snapshot(&repo, "l2").await.unwrap();

        let tree = git(&repo, &["ls-tree", &made.commit, "kit"]);
        assert!(tree.contains(&further), "{tree}");
        assert_eq!(
            git(&repo, &["show", &format!("{}:a.txt", made.commit)]),
            "changed"
        );
    }

    #[tokio::test]
    async fn uncommitted_and_untracked_files_travel_and_ignored_files_do_not() {
        let dir = tempfile::tempdir().unwrap();
        let sender = repository(dir.path());
        write(&sender.join("a.txt"), "a, changed\n");
        write(&sender.join("notes/new.txt"), "new\n");
        write(&sender.join(".env"), "TOKEN=invented\n");
        write(&sender.join("target/build.o"), "binary\n");
        let worktree = dir.path().join("workspace");

        let snapshot = travel(&sender, "l1", &dir.path().join("receiver"), &worktree).await;

        let held = git(&sender, &["ls-tree", "-r", "--name-only", &snapshot.commit]);
        assert!(held.lines().any(|name| name == "notes/new.txt"), "{held}");
        assert!(
            !held.contains(".env") && !held.contains("target/"),
            "{held}"
        );
        assert_eq!(
            std::fs::read_to_string(worktree.join("a.txt")).unwrap(),
            "a, changed\n"
        );
        assert_eq!(
            std::fs::read_to_string(worktree.join("notes/new.txt")).unwrap(),
            "new\n"
        );
        assert!(!worktree.join(".env").exists());
        assert!(!worktree.join("target").exists());
    }

    #[tokio::test]
    async fn the_user_s_branch_index_and_files_are_untouched_by_the_snapshot() {
        let dir = tempfile::tempdir().unwrap();
        let main = repository(dir.path());
        // A place is a linked worktree: its index is in its own git folder.
        let linked = dir.path().join("linked");
        git(
            &main,
            &[
                "worktree",
                "add",
                "--quiet",
                "-b",
                "place",
                linked.to_str().unwrap(),
            ],
        );
        for (n, repo) in [&main, &linked].into_iter().enumerate() {
            write(&repo.join("stashed.txt"), "stashed\n");
            git(repo, &["stash", "push", "--quiet", "--include-untracked"]);
            // Staged, then changed again: the index differs from both HEAD and the files.
            write(&repo.join("a.txt"), "staged\n");
            git(repo, &["add", "a.txt"]);
            write(&repo.join("a.txt"), "staged, then changed\n");
            std::fs::remove_file(repo.join("gone.txt")).unwrap();
            write(&repo.join("untracked.txt"), "untracked\n");
            write(&repo.join(".env"), "TOKEN=invented\n");
            let before = user_state(repo);

            let launch = format!("l{n}");
            let made = snapshot(repo, &launch).await.unwrap();

            assert_eq!(user_state(repo), before, "{}", repo.display());
            assert_eq!(made.head, git(repo, &["rev-parse", "HEAD"]));
            assert_eq!(
                git(repo, &["rev-parse", &outgoing_ref(&launch)]),
                made.commit
            );
            assert_eq!(
                git(repo, &["show", &format!("{}:a.txt", made.commit)]),
                "staged, then changed"
            );
            let held = git(repo, &["ls-tree", "-r", "--name-only", &made.commit]);
            assert!(!held.lines().any(|name| name == "gone.txt"), "{held}");
            assert!(held.lines().any(|name| name == "untracked.txt"), "{held}");
        }
    }

    #[tokio::test]
    async fn only_the_commits_the_other_side_lacks_are_bundled() {
        let dir = tempfile::tempdir().unwrap();
        let sender = repository(dir.path());
        let receiver = dir.path().join("receiver");
        travel(&sender, "l1", &receiver, &dir.path().join("w1")).await;
        commit(&sender, "c2.txt", "2\n");
        let has: Vec<String> = git(&receiver, &["for-each-ref", "--format=%(objectname)"])
            .lines()
            .map(str::to_owned)
            .chain(["0123456789abcdef0123456789abcdef01234567".to_owned()])
            .collect();
        let first = git(&sender, &["rev-parse", "HEAD^"]);
        commit(&sender, "c3.txt", "3\n");
        write(&sender.join("a.txt"), "changed\n");
        snapshot(&sender, "l2").await.unwrap();
        let file = dir.path().join("l2.bundle");

        let bundled = outgoing(&sender, "l2", &has, &file).await.unwrap();

        assert_eq!(bundled, Bundled::Written);
        // The receiver had the first commit: the bundle starts past it, the unknown id left out.
        assert_eq!(prerequisites(&file), std::slice::from_ref(&first));
        let before = objects(&receiver);
        let received = receive(&receiver, &file, "pc", "l2").await.unwrap();
        assert_ne!(objects(&receiver), before);
        assert_eq!(
            git(
                &receiver,
                &["rev-list", "--count", &format!("{first}..{}", received.tip)]
            ),
            "2"
        );

        // The other side has the snapshot already: nothing new, no file.
        let again = dir.path().join("again.bundle");
        let nothing = outgoing(&sender, "l2", &[received.snapshot], &again)
            .await
            .unwrap();
        assert_eq!(nothing, Bundled::NothingNew);
        assert!(!again.exists());
    }

    #[tokio::test]
    async fn a_repository_with_no_remote_travels_whole_the_first_time() {
        let dir = tempfile::tempdir().unwrap();
        let sender = repository(dir.path());
        commit(&sender, "c2.txt", "2\n");
        commit(&sender, "c3.txt", "3\n");
        assert_eq!(git(&sender, &["remote"]), "");
        snapshot(&sender, "l1").await.unwrap();
        let file = dir.path().join("l1.bundle");

        outgoing(&sender, "l1", &[], &file).await.unwrap();

        assert!(prerequisites(&file).is_empty());
        let receiver = dir.path().join("receiver");
        let received = clone(&receiver, &file, "pc", "l1").await.unwrap();
        assert_eq!(git(&receiver, &["rev-list", "--count", &received.tip]), "3");
        assert_eq!(received.tip, git(&sender, &["rev-parse", "HEAD"]));
        // Made from the bundle alone: it names no remote.
        assert_eq!(git(&receiver, &["remote"]), "");
    }

    #[tokio::test]
    async fn a_launch_of_one_machine_never_lands_on_the_same_launch_of_another() {
        let dir = tempfile::tempdir().unwrap();
        let sender = repository(dir.path());
        snapshot(&sender, "l1").await.unwrap();
        let first = dir.path().join("first.bundle");
        outgoing(&sender, "l1", &[], &first).await.unwrap();
        let receiver = dir.path().join("receiver");
        let from_pc = clone(&receiver, &first, "pc", "l1").await.unwrap();
        // Another machine's launch of the same name, of other work.
        let other = dir.path().join("other");
        std::fs::create_dir_all(&other).unwrap();
        git(&other, &["clone", "--quiet", sender.to_str().unwrap(), "."]);
        commit(&other, "c.txt", "c\n");
        snapshot(&other, "l1").await.unwrap();
        let second = dir.path().join("second.bundle");
        outgoing(&other, "l1", &[], &second).await.unwrap();

        let from_laptop = receive(&receiver, &second, "laptop", "l1").await.unwrap();

        assert_ne!(from_pc.snapshot, from_laptop.snapshot);
        assert_eq!(
            git(&receiver, &["rev-parse", &incoming_ref("pc", "l1")]),
            from_pc.snapshot
        );
        assert_eq!(
            git(&receiver, &["rev-parse", &incoming_ref("laptop", "l1")]),
            from_laptop.snapshot
        );
        assert_eq!(incoming_ref("pc", "l1"), "refs/flottille/incoming/pc/l1");
    }

    #[tokio::test]
    async fn an_object_git_finds_malformed_is_refused_and_fetches_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let sender = repository(dir.path());
        // A commit whose author has no email in angle brackets: git reads it, fsck refuses it.
        let tree = git(&sender, &["rev-parse", "HEAD^{tree}"]);
        let parent = git(&sender, &["rev-parse", "HEAD"]);
        let text = format!(
            "tree {tree}\nparent {parent}\nauthor Ada ada.example.invalid 0 +0000\n\
             committer Ada <ada@example.invalid> 0 +0000\n\nmalformed\n"
        );
        let object = sender.join("malformed");
        std::fs::write(&object, text).unwrap();
        let malformed = git(
            &sender,
            &[
                "hash-object",
                "--literally",
                "-t",
                "commit",
                "-w",
                "malformed",
            ],
        );
        std::fs::remove_file(&object).unwrap();
        git(&sender, &["update-ref", &outgoing_ref("l1"), &malformed]);
        let file = dir.path().join("l1.bundle");
        outgoing(&sender, "l1", &[], &file).await.unwrap();
        let receiver = dir.path().join("receiver");
        std::fs::create_dir_all(&receiver).unwrap();
        git(&receiver, &["init", "--quiet"]);

        let refused = receive(&receiver, &file, "pc", "l1").await;

        assert!(refused.is_err(), "{refused:?}");
        assert_eq!(refs(&receiver), "");
    }

    #[tokio::test]
    async fn nothing_is_pushed_and_no_remote_is_contacted() {
        let dir = tempfile::tempdir().unwrap();
        let sender = repository(dir.path());
        // A remote that leaves a mark when git contacts it.
        let mark = dir.path().join("contacted");
        let url = format!("ext::sh -c touch% {}", mark.display());
        git(&sender, &["config", "protocol.ext.allow", "always"]);
        git(&sender, &["remote", "add", "origin", &url]);
        let _ = git_command(&sender, &["ls-remote", "origin"])
            .output()
            .unwrap();
        assert!(mark.exists(), "the remote leaves its mark");
        std::fs::remove_file(&mark).unwrap();
        let remotes = git(&sender, &["for-each-ref", "refs/remotes"]);
        write(&sender.join("a.txt"), "changed\n");
        let receiver = dir.path().join("receiver");
        let worktree = dir.path().join("workspace");

        let snapshot = travel(&sender, "l1", &receiver, &worktree).await;
        git(&worktree, &["commit", "--quiet", "--all", "-m", "work"]);
        let back = dir.path().join("back.bundle");
        returning(&receiver, &snapshot.branch, &[snapshot.commit], &back)
            .await
            .unwrap();
        fetch_returned(&sender, &back, "server", "l1", &snapshot.branch)
            .await
            .unwrap();

        assert!(!mark.exists(), "a remote was contacted");
        assert_eq!(git(&sender, &["for-each-ref", "refs/remotes"]), remotes);
        assert_eq!(git(&receiver, &["remote"]), "");
    }

    #[tokio::test]
    async fn the_received_branch_has_the_uncommitted_changes_uncommitted() {
        let dir = tempfile::tempdir().unwrap();
        let sender = repository(dir.path());
        write(&sender.join("a.txt"), "a, changed\n");
        std::fs::remove_file(sender.join("gone.txt")).unwrap();
        executable(&sender.join("b.txt"), true);
        executable(&sender.join("src/run.sh"), false);
        write(&sender.join("new/file.txt"), "new\n");
        let worktree = dir.path().join("workspace");

        let snapshot = travel(&sender, "l1", &dir.path().join("receiver"), &worktree).await;

        assert_eq!(git(&worktree, &["rev-parse", "HEAD"]), snapshot.head);
        assert_eq!(
            git(&worktree, &["symbolic-ref", "--short", "HEAD"]),
            "feature"
        );
        // The same files, bytes and modes; changed, removed and unstaged as there, the new one
        // untracked.
        assert_eq!(files(&worktree), files(&sender));
        assert!(is_executable(&worktree.join("b.txt")));
        assert!(!is_executable(&worktree.join("src/run.sh")));
        assert!(!worktree.join("gone.txt").exists());
        assert_eq!(status(&worktree), status(&sender));
        let status = status(&worktree);
        assert!(status.contains("? new/file.txt"), "{status}");
        assert!(
            status
                .lines()
                .any(|l| l.starts_with("1 .D") && l.ends_with(" gone.txt"))
        );
        assert!(
            status
                .lines()
                .any(|l| l.starts_with("1 .M") && l.ends_with(" b.txt"))
        );
        // Nothing staged.
        git(&worktree, &["diff", "--cached", "--quiet"]);
    }

    #[tokio::test]
    async fn a_branch_name_taken_there_gets_a_suffix() {
        let dir = tempfile::tempdir().unwrap();
        let sender = repository(dir.path());
        let receiver = dir.path().join("receiver");
        travel(&sender, "l1", &receiver, &dir.path().join("w1")).await;
        assert_eq!(
            free_branch(&receiver, "feature").await.unwrap(),
            "feature-2"
        );
        assert_eq!(free_branch(&receiver, "other").await.unwrap(), "other");

        write(&sender.join("a.txt"), "second\n");
        snapshot(&sender, "l2").await.unwrap();
        let file = dir.path().join("l2.bundle");
        outgoing(&sender, "l2", &[], &file).await.unwrap();
        let received = receive(&receiver, &file, "pc", "l2").await.unwrap();
        let w2 = dir.path().join("w2");
        let second = make_workspace(&receiver, "feature", &received, &w2).await;

        assert_eq!(second, "feature-2");
        assert_eq!(git(&w2, &["symbolic-ref", "--short", "HEAD"]), "feature-2");
        assert_eq!(
            free_branch(&receiver, "feature").await.unwrap(),
            "feature-3"
        );
        assert!(free_branch(&receiver, "../heads/main").await.is_err());
    }

    #[tokio::test]
    async fn the_branch_a_repository_with_no_commit_is_on_is_taken() {
        let dir = tempfile::tempdir().unwrap();
        git(dir.path(), &["init", "--quiet", "--initial-branch=main"]);

        assert_eq!(free_branch(dir.path(), "main").await.unwrap(), "main-2");
        assert_eq!(free_branch(dir.path(), "other").await.unwrap(), "other");
    }

    #[tokio::test]
    async fn a_corrupt_bundle_or_one_missing_its_prerequisites_is_refused_and_fetches_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let sender = repository(dir.path());
        let receiver = dir.path().join("receiver");
        travel(&sender, "l1", &receiver, &dir.path().join("w1")).await;
        commit(&sender, "c2.txt", "2\n".repeat(4096).as_str());
        snapshot(&sender, "l2").await.unwrap();
        let tip = git(&receiver, &["rev-parse", &incoming_ref("pc", "l1")]);
        let whole = dir.path().join("whole.bundle");
        outgoing(&sender, "l2", &[], &whole).await.unwrap();
        let past = dir.path().join("past.bundle");
        outgoing(&sender, "l2", &[tip], &past).await.unwrap();
        // A repository that has none of the commits the second bundle starts past.
        let stranger = dir.path().join("stranger");
        std::fs::create_dir(&stranger).unwrap();
        git(&stranger, &["init", "--quiet"]);
        let bytes = std::fs::read(&whole).unwrap();
        let truncated = dir.path().join("truncated.bundle");
        std::fs::write(&truncated, &bytes[..bytes.len() - 40]).unwrap();
        let mut flipped = bytes.clone();
        let middle = flipped.len() - 100;
        flipped[middle] ^= 0xff;
        let corrupt = dir.path().join("corrupt.bundle");
        std::fs::write(&corrupt, flipped).unwrap();
        let garbage = dir.path().join("garbage.bundle");
        std::fs::write(&garbage, "not a bundle\n").unwrap();

        for (repo, file) in [
            (&stranger, &past),
            (&receiver, &truncated),
            (&receiver, &corrupt),
            (&receiver, &garbage),
        ] {
            let (refs_before, objects_before) = (refs(repo), objects(repo));

            let refused = receive(repo, file, "pc", "l2").await;

            assert!(refused.is_err(), "{} was taken", file.display());
            assert_eq!(refs(repo), refs_before, "{}", file.display());
            assert_eq!(objects(repo), objects_before, "{}", file.display());
        }
        let new = dir.path().join("new");
        assert!(clone(&new, &past, "pc", "l2").await.is_err());
        assert!(!new.exists(), "a refused clone leaves no folder");
        assert!(verify(&stranger, &past).await.is_err());
    }

    /// A launch sent and worked on: two commits there, on the received branch.
    async fn worked_on(dir: &Path) -> (PathBuf, PathBuf, Snapshot, String) {
        let sender = repository(dir);
        write(&sender.join("a.txt"), "changed\n");
        let receiver = dir.join("receiver");
        let worktree = dir.join("workspace");
        let snapshot = travel(&sender, "l1", &receiver, &worktree).await;
        git(&worktree, &["commit", "--quiet", "--all", "-m", "work"]);
        commit(&worktree, "more.txt", "more\n");
        let tip = git(&worktree, &["rev-parse", "HEAD"]);
        (sender, receiver, snapshot, tip)
    }

    #[tokio::test]
    async fn only_the_new_commits_come_back() {
        let dir = tempfile::tempdir().unwrap();
        let (sender, receiver, snapshot, tip) = worked_on(dir.path()).await;
        let back = dir.path().join("back.bundle");

        let bundled = returning(
            &receiver,
            &snapshot.branch,
            std::slice::from_ref(&snapshot.commit),
            &back,
        )
        .await
        .unwrap();

        assert_eq!(bundled, Bundled::Written);
        assert_eq!(prerequisites(&back), std::slice::from_ref(&snapshot.head));
        let landed = fetch_returned(&sender, &back, "server", "l1", "feature")
            .await
            .unwrap();
        assert_eq!(git(&sender, &["rev-parse", &landed]), tip);
        let range = format!("{}..{landed}", snapshot.head);
        assert_eq!(git(&sender, &["rev-list", "--count", &range]), "2");

        // Nothing committed since: nothing comes back.
        let again = dir.path().join("again.bundle");
        let nothing = returning(&receiver, &snapshot.branch, &[tip], &again)
            .await
            .unwrap();
        assert_eq!(nothing, Bundled::NothingNew);
        assert!(!again.exists());
    }

    #[tokio::test]
    async fn returned_work_lands_in_the_machines_ref_never_on_the_user_s_branch() {
        let dir = tempfile::tempdir().unwrap();
        let (sender, receiver, snapshot, tip) = worked_on(dir.path()).await;
        let back = dir.path().join("back.bundle");
        returning(
            &receiver,
            &snapshot.branch,
            std::slice::from_ref(&snapshot.commit),
            &back,
        )
        .await
        .unwrap();
        let before = user_state(&sender);
        let heads = git(&sender, &["for-each-ref", "refs/heads"]);

        for (machine, branch) in [
            ("..", "feature"),
            ("../heads", "feature"),
            ("a/b", "feature"),
            ("", "feature"),
            ("server", "../heads/main"),
            ("server", "-x"),
            ("server", "a..b"),
            ("server", "a:b"),
        ] {
            let refused = fetch_returned(&sender, &back, machine, "l1", branch).await;
            assert!(refused.is_err(), "{machine} {branch} was taken");
        }
        assert_eq!(
            git(&sender, &["for-each-ref", "refs/flottille/machines"]),
            ""
        );

        let landed = fetch_returned(&sender, &back, "server", "l1", "feature")
            .await
            .unwrap();

        assert_eq!(landed, "refs/flottille/machines/server/l1/feature");
        assert_eq!(git(&sender, &["rev-parse", &landed]), tip);
        assert_eq!(git(&sender, &["for-each-ref", "refs/heads"]), heads);
        assert_eq!(user_state(&sender), before);
    }

    #[tokio::test]
    async fn a_partial_clone_is_refused_and_its_remote_never_contacted() {
        let dir = tempfile::tempdir().unwrap();
        let server = repository(dir.path());
        commit(&server, "old.txt", "old\n");
        git(&server, &["rm", "--quiet", "old.txt"]);
        git(&server, &["commit", "--quiet", "-m", "no old"]);
        git(&server, &["config", "uploadpack.allowFilter", "true"]);
        let url = format!("file://{}", server.display());
        git(
            dir.path(),
            &["clone", "--quiet", "--filter=blob:none", &url, "partial"],
        );
        let partial = dir.path().join("partial");
        // Its remote leaves a mark when git contacts it: a blob it never fetched does.
        let mark = dir.path().join("contacted");
        git(&partial, &["config", "protocol.ext.allow", "always"]);
        let remote = format!("ext::sh -c touch% {}", mark.display());
        git(&partial, &["remote", "set-url", "origin", &remote]);
        let missing = git(&partial, &["rev-parse", "HEAD~1:old.txt"]);
        let _ = git_command(&partial, &["cat-file", "-p", &missing])
            .output()
            .unwrap();
        assert!(mark.exists(), "the remote leaves its mark");
        std::fs::remove_file(&mark).unwrap();
        write(&partial.join("a.txt"), "changed\n");
        // Ids the other machine names, one of them only the remote has.
        let has = [
            missing,
            "0123456789abcdef0123456789abcdef01234567".to_owned(),
        ];
        let file = dir.path().join("l1.bundle");

        let snapshot = snapshot(&partial, "l1").await;
        let outgoing = outgoing(&partial, "l1", &has, &file).await;
        let returning = returning(&partial, "feature", &has, &file).await;

        let refused = snapshot.expect_err("a snapshot of a partial clone is refused");
        assert!(refused.contains("partial clone"), "{refused}");
        assert!(outgoing.is_err() && returning.is_err());
        assert!(!mark.exists(), "the remote was contacted");
        assert!(!file.exists());
        assert_eq!(git(&partial, &["for-each-ref", "refs/flottille"]), "");
    }

    #[tokio::test]
    async fn the_receiver_s_lfs_smudge_downloads_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let sender = repository(dir.path());
        let pointer = "version https://git-lfs.github.com/spec/v1\noid sha256:0\nsize 1\n";
        write(&sender.join("model.bin"), pointer);
        snapshot(&sender, "l1").await.unwrap();
        let file = dir.path().join("l1.bundle");
        outgoing(&sender, "l1", &[], &file).await.unwrap();
        let receiver = dir.path().join("receiver");
        let received = clone(&receiver, &file, "pc", "l1").await.unwrap();
        // git-lfs as the user's configuration installs it: its smudge downloads the object
        // unless it is told to skip.
        let mark = dir.path().join("downloaded");
        let smudge = format!(
            "test -n \"$GIT_LFS_SKIP_SMUDGE\" || touch {}; cat",
            mark.display()
        );
        git(&receiver, &["config", "filter.lfs.smudge", &smudge]);
        write(&receiver.join(".git/info/attributes"), "*.bin filter=lfs\n");
        let worktree = dir.path().join("workspace");

        make_workspace(&receiver, "feature", &received, &worktree).await;

        assert!(!mark.exists(), "the smudge downloaded");
        assert_eq!(
            std::fs::read_to_string(worktree.join("model.bin")).unwrap(),
            pointer
        );
    }

    #[tokio::test]
    async fn a_tag_with_the_branch_s_name_leaves_the_branch_s_name() {
        let dir = tempfile::tempdir().unwrap();
        let sender = repository(dir.path());
        git(&sender, &["tag", "feature"]);

        let made = snapshot(&sender, "l1").await.unwrap();

        assert_eq!(made.branch, "feature");
    }

    #[tokio::test]
    async fn a_workspace_that_is_not_clean_is_refused_and_nothing_is_laid() {
        let dir = tempfile::tempdir().unwrap();
        let sender = repository(dir.path());
        write(&sender.join("a.txt"), "changed\n");
        snapshot(&sender, "l1").await.unwrap();
        let file = dir.path().join("l1.bundle");
        outgoing(&sender, "l1", &[], &file).await.unwrap();
        let receiver = dir.path().join("receiver");
        let received = clone(&receiver, &file, "pc", "l1").await.unwrap();
        let worktree = dir.path().join("workspace");
        let target = worktree.to_str().unwrap();
        git(
            &receiver,
            &[
                "worktree",
                "add",
                "--quiet",
                "-b",
                "feature",
                target,
                &received.tip,
            ],
        );
        write(&worktree.join("left.txt"), "left by a setup\n");
        let before = (files(&worktree), status(&worktree));

        let refused = lay_snapshot(&worktree, &received.snapshot).await;

        assert!(refused.is_err(), "a workspace with changes was laid on");
        assert_eq!((files(&worktree), status(&worktree)), before);
        assert_eq!(
            std::fs::read_to_string(worktree.join("a.txt")).unwrap(),
            "a\n"
        );
    }
}
