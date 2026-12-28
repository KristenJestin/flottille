//! The project a launch to another machine runs in (`docs/remote.md`, "Which project"): the
//! receiving machine recognises one it has by its repositories, whatever its name or folder, or
//! makes it, its repositories cloned from what the caller sends, never from their remotes; and
//! the settings of the caller's project travel with each launch to a project Flottille made.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use flottille_core::project::{Project, valid_name};
use flottille_link::{LaunchAsk, RepositoryIdentity};
use serde_json::Value;

use crate::daemon::Daemon;
use crate::git::{self, Class};
use crate::projects;
use crate::workspaces::{Disk, Presence, presence};

/// The most root commits a repository's identity may name.
const MOST_ROOTS: usize = 16;

/// The longest URL an identity may give, in bytes.
const LONGEST_URL: usize = 2048;

/// The longest settings a launch may carry, as JSON, in bytes.
pub(crate) const LONGEST_SETTINGS: usize = 256 * 1024;

// The caller's machine.

/// What each repository of `place` is: the root commits of its branch (none for a shallow clone),
/// and the URL of the project's remote of it without its credentials, when it has one.
pub(crate) async fn identities(
    project: &Project,
    place: &[(String, PathBuf)],
) -> Vec<RepositoryIdentity> {
    let mut identities = Vec::new();
    for (path, folder) in place {
        let mut roots = roots(folder, "HEAD").await.unwrap_or_default();
        roots.truncate(MOST_ROOTS);
        let remote = project
            .repositories
            .iter()
            .find(|repository| &repository.path == path)
            .map_or("origin", |repository| repository.remote.as_str());
        let url = git::output(
            folder,
            &["remote", "get-url", "--end-of-options", remote],
            Class::Read,
        )
        .await
        .ok()
        .map(|url| flottille_core::declared::without_credentials(url.trim()))
        .filter(|url| !url.is_empty() && url.len() <= LONGEST_URL);
        identities.push(RepositoryIdentity {
            path: path.clone(),
            roots,
            url,
        });
    }
    identities
}

/// The commits with no parent reachable from `from` in the repository at `folder`; `None` for a
/// shallow clone: the commits it stops at have parents, which it lacks.
async fn roots(folder: &Path, from: &str) -> Option<Vec<String>> {
    if git::bundle::shallow(folder).await {
        return None;
    }
    let listed = git::output(
        folder,
        &["rev-list", "--max-parents=0", from, "--"],
        Class::Read,
    )
    .await
    .unwrap_or_default();
    Some(listed.lines().map(str::to_owned).collect())
}

// The machine it runs on.

/// The project of this machine a launch runs in.
pub(crate) enum Found {
    /// One this machine has.
    Here(Box<Project>),
    /// None: it is made, under this name, in this folder.
    Made { name: String, folder: PathBuf },
}

/// Refused when the identities a launch gives are not bounded, or name a repository it does not.
fn check(asked: &LaunchAsk) -> Result<(), String> {
    if asked.identities.len() > asked.repositories.len() {
        return Err("a launch names each of its repositories once".to_owned());
    }
    for identity in &asked.identities {
        if !asked.repositories.contains(&identity.path) {
            return Err(format!(
                "the launch has no repository {}",
                identity.path.chars().take(64).collect::<String>()
            ));
        }
        if identity.roots.len() > MOST_ROOTS
            || identity.roots.iter().any(|root| {
                !matches!(root.len(), 40 | 64) || !root.chars().all(|c| c.is_ascii_hexdigit())
            })
        {
            return Err(format!(
                "the root commits of {} are not commits: {MOST_ROOTS} at most",
                identity.path
            ));
        }
        if let Some(url) = &identity.url
            && (url.len() > LONGEST_URL || url.contains(|c: char| c.is_control()))
        {
            return Err(format!("the URL of {} is not one", identity.path));
        }
    }
    if let Some(settings) = &asked.settings {
        if !serde_json::to_string(settings).is_ok_and(|text| text.len() <= LONGEST_SETTINGS) {
            return Err(format!(
                "the settings of {} are more than {} KiB",
                asked.project,
                LONGEST_SETTINGS / 1024
            ));
        }
        // Only what travels is taken, nor kept in the launch's record: a variable never is.
        flottille_core::project::travelled_toml(settings)
            .map_err(|why| format!("the settings of {}: {why}", asked.project))?;
    }
    if asked.copied.len() > MOST_COPIED {
        return Err(format!(
            "a launch names {MOST_COPIED} files its setup copies at most"
        ));
    }
    if let Some(path) = asked.copied.iter().find(|path| !fit_path(path)) {
        return Err(format!(
            "{:?} is not a path inside the project",
            path.chars().take(64).collect::<String>()
        ));
    }
    Ok(())
}

// What the setup copies.

/// The most files a launch names that its setup copies.
const MOST_COPIED: usize = 32;

/// The largest file the setup copies that becomes a vault entry, in bytes.
pub(crate) const LARGEST_COPIED: u64 = 64 * 1024;

/// The files the setup of `project` copies (its `copy` steps) that its folder holds, in the
/// repositories at `paths`, by their paths in the project: what a launch from there names, never
/// what they hold. A link is not one: it would lead elsewhere.
pub(crate) fn copied(project: &Project, paths: &[String]) -> Vec<String> {
    let mut found = Vec::new();
    for step in &project.setup {
        let Some(globs) = &step.copy else {
            continue;
        };
        let places: Vec<&str> = match (&step.repository, step.for_each_repository) {
            (Some(path), _) if paths.contains(path) => vec![path.as_str()],
            (Some(_), _) => Vec::new(),
            (None, true) => paths.iter().map(String::as_str).collect(),
            (None, false) => vec!["."],
        };
        for place in places {
            let source = match place {
                "." => project.folder.clone(),
                path => project.folder.join(path),
            };
            for relative in crate::workspaces::copy_sources(&source, globs).unwrap_or_default() {
                if std::fs::symlink_metadata(source.join(&relative))
                    .is_ok_and(|metadata| !metadata.is_file())
                {
                    continue;
                }
                let path = match place {
                    "." => relative.to_string_lossy().into_owned(),
                    place => format!("{place}/{}", relative.to_string_lossy()),
                };
                if fit_path(&path) && !found.contains(&path) {
                    found.push(path);
                }
            }
        }
    }
    found.truncate(MOST_COPIED);
    found
}

/// Whether `path` names a file inside a project: relative, of no `.`, `..` or `.git` part, no
/// control character, 255 bytes at most.
pub(crate) fn fit_path(path: &str) -> bool {
    !path.is_empty()
        && path.len() <= 255
        && !path.starts_with('/')
        && !path.contains(|c: char| c.is_control() || c == '\\')
        && path
            .split('/')
            .all(|part| !matches!(part, "" | "." | ".." | ".git"))
}

pub use flottille_core::vault::entry_for;

/// A file the setup of a launch's project copies, which this machine's project lacks: made, once
/// the launch is allowed, from the vault entry `entry`, made of that file (bound to `bound`) and
/// shared from the caller's machine.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub(crate) struct Need {
    pub path: String,
    pub entry: String,
    /// The use the entry is bound to: none matches in a launch recorded before it was kept.
    #[serde(default)]
    pub bound: String,
}

/// What the launch `asked` needs here that the project in `folder` lacks: each file its setup
/// copies that the folder does not hold, with the vault entry it is made from.
pub(crate) fn needs(asked: &LaunchAsk, folder: &Path) -> Vec<Need> {
    asked
        .copied
        .iter()
        .filter(|path| std::fs::symlink_metadata(folder.join(path)).is_err())
        .map(|path| Need {
            path: path.clone(),
            entry: entry_for(&asked.project, path),
            bound: flottille_core::vault::file_use(&asked.project, path),
        })
        .collect()
}

/// Those of `needs` whose vault entry, made of that file and shared from `from`, this machine
/// lacks: what the user is asked to share. An entry of another kind with that name is none.
pub(crate) fn missing(daemon: &Daemon, needs: &[Need], from: &str) -> Vec<Need> {
    let held = daemon
        .read(|store| store.vault_entries())
        .unwrap_or_default();
    needs
        .iter()
        .filter(|need| {
            !held
                .iter()
                .any(|entry| crate::vault::lays_file(entry, &need.entry, &need.bound, from))
        })
        .cloned()
        .collect()
}

/// `a`, `a and b`, `a, b and c`.
pub(crate) fn listed(items: &[String]) -> String {
    match items {
        [] => String::new(),
        [one] => one.clone(),
        [rest @ .., last] => format!("{} and {last}", rest.join(", ")),
    }
}

/// What the user is asked, on every device, for a launch that lacks `missing` here:
/// `app needs .env on server: share it?`.
pub(crate) fn asked_to_share(project: &str, here: &str, missing: &[Need]) -> String {
    let paths: Vec<String> = missing.iter().map(|need| need.path.clone()).collect();
    let them = if missing.len() == 1 { "it" } else { "them" };
    format!(
        "{project} needs {} on {here}: share {them}?",
        listed(&paths)
    )
}

/// What the user is told, on every device, of each of `needs` this machine has: `app lays .env
/// from the vault entry app-.env shared by pc`.
pub(crate) fn lays(project: &str, from: &str, needs: &[Need], missing: &[Need]) -> Vec<String> {
    needs
        .iter()
        .filter(|need| !missing.contains(need))
        .map(|need| {
            format!(
                "{project} lays {} from the vault entry {} shared by {from}",
                need.path, need.entry
            )
        })
        .collect()
}

/// Makes each file of `needs` the project `project` lacks from this machine's vault entry of it,
/// made of that file and shared from `from` (never any other entry), never over anything there,
/// readable by the user alone: the setup's `copy` steps then copy it as any file of the
/// project's. What is still missing is refused, naming it. Each file made is kept with `launch`, by
/// its [`Mark`]: it goes with the project's folder when the launch does not start.
pub(crate) async fn lay(
    daemon: &Daemon,
    launch: &mut flottille_core::store::Launch,
    needs: &[Need],
    from: &str,
) -> Result<(), String> {
    if needs.is_empty() {
        return Ok(());
    }
    let project =
        projects::load_project(daemon, &launch.project).map_err(|failure| failure.message)?;
    let of = project.folder.clone();
    let root =
        move || std::fs::canonicalize(&of).map_err(|error| format!("{}: {error}", of.display()));
    let root = git::held::read_in(&project.folder, Class::Read, root).await??;
    let mut lacking = Vec::new();
    let mut laid: BTreeMap<String, Mark> = BTreeMap::new();
    for need in needs {
        let at = root.join(&need.path);
        let there = move || std::fs::symlink_metadata(at).is_ok();
        if !fit_path(&need.path) || git::held::read_in(&project.folder, Class::Read, there).await? {
            continue;
        }
        let Some(secret) = crate::vault::of_file(daemon, &need.entry, &need.bound, from).await
        else {
            lacking.push(need.path.clone());
            continue;
        };
        crate::vault::mask_lines(&secret, Some(&need.bound));
        let (of, path) = (root.clone(), need.path.clone());
        let write = move || write_new(&of, &path, &secret);
        let mark = git::held::read_in(&project.folder, Class::Read, write)
            .await
            .and_then(|mark| mark)
            .map_err(|why| format!("{} cannot be made: {why}", need.path))?;
        laid.insert(need.path.clone(), mark);
        launch.asked["laid"] = serde_json::json!(laid);
        let kept = daemon.write(|store| {
            store
                .note_laid(&launch.machine, &launch.launch, &launch.asked["laid"])
                .map(|()| ((), None))
        });
        if let Err(error) = kept {
            eprintln!(
                "flottille daemon: launch {}: that {} was laid is not kept: {error}",
                launch.launch, need.path
            );
        }
    }
    match lacking.is_empty() {
        true => Ok(()),
        false => Err(format!(
            "the project {} here still lacks {}: its vault entries were not shared with it",
            project.name,
            listed(&lacking)
        )),
    }
}

/// Writes `text` as the new file `path` of `root`, readable by the user alone: its folders made one
/// at a time, none of them a link (`travel::folders_inside`) and each opened again from the one
/// before without following a link, and the file itself never one nor over one. Its mark.
fn write_new(root: &Path, path: &str, text: &str) -> Result<Mark, String> {
    use rustix::fs::{CWD, Mode, OFlags, openat};
    use std::io::Write as _;
    crate::travel::folders_inside(root, path)?;
    // Walked again from the project's folder, each folder opened from the one before and never
    // through a link: one swapped for a link since it was made is refused, not followed.
    let said = |error: rustix::io::Errno| std::io::Error::from(error).kind().to_string();
    let folder = OFlags::DIRECTORY | OFlags::RDONLY | OFlags::CLOEXEC;
    let mut dir = openat(CWD, root, folder, Mode::empty()).map_err(said)?;
    let path = Path::new(path);
    for part in path.parent().into_iter().flat_map(Path::components) {
        dir = openat(
            &dir,
            part.as_os_str(),
            folder | OFlags::NOFOLLOW,
            Mode::empty(),
        )
        .map_err(said)?;
    }
    let name = path.file_name().ok_or("not a file")?;
    let made = OFlags::WRONLY | OFlags::CREATE | OFlags::EXCL | OFlags::NOFOLLOW | OFlags::CLOEXEC;
    let mut file =
        std::fs::File::from(openat(&dir, name, made, Mode::from_raw_mode(0o600)).map_err(said)?);
    file.write_all(text.as_bytes())
        .and_then(|()| file.metadata())
        .map(|meta| mark(&meta))
        .map_err(|error| error.kind().to_string())
}

/// What tells a file from any other and from itself once changed: its inode, and when that last
/// changed, in seconds and nanoseconds. Nothing of what it holds.
type Mark = (u64, i64, i64);

fn mark(meta: &std::fs::Metadata) -> Mark {
    use std::os::unix::fs::MetadataExt as _;
    (meta.ino(), meta.ctime(), meta.ctime_nsec())
}

/// The project of this machine `asked` runs in: the one whose repositories are the launch's, by
/// their root commits and their remotes' addresses, whatever its name or folder (one of the
/// launch's name first); else the one of the launch's name, by their root commits alone, their
/// addresses written otherwise (an alias of SSH's configuration); else one to make, under the
/// launch's project name or the first of `-2`, `-3`… that is free, in this machine's folder for
/// projects from other machines. A launch of a sender that gives no identities is taken by its
/// project's name alone, as before.
pub(crate) async fn recognise(
    daemon: &Daemon,
    asked: &LaunchAsk,
    here: &str,
) -> Result<Found, String> {
    check(asked)?;
    if asked.identities.is_empty() {
        let project = projects::load_project(daemon, &asked.project)
            .map_err(|_| format!("the project {} is not on {here}", asked.project))?;
        if let Some(missing) = asked
            .repositories
            .iter()
            .find(|path| !project.repositories.iter().any(|r| &r.path == *path))
        {
            return Err(format!(
                "the project {} on {here} has no repository {missing}: add it there with the \
                 same path",
                project.name
            ));
        }
        return Ok(Found::Here(Box::new(project)));
    }
    let mut candidates = projects::all(daemon);
    // The launch's own name first: when two projects hold the same repositories, it is that one.
    candidates.sort_by_key(|project| project.name != asked.project);
    if let Some(named) = candidates.first().filter(|p| p.name == asked.project)
        && is_the_launch_s(named, asked, true).await?
    {
        whole(asked, Some(named), here).await?;
        return Ok(Found::Here(Box::new(named.clone())));
    }
    // The others together first, so that several disks that are gone are waited for at once.
    let others = candidates.iter().filter(|p| p.name != asked.project);
    let mut silent = silent(others.clone(), asked).await;
    for project in others {
        if silent.iter().any(|(name, _)| *name == project.name) {
            continue;
        }
        // One that stops answering meanwhile is as those that did not, and fails no launch that is
        // another's.
        let Ok(is) = is_the_launch_s(project, asked, true).await else {
            silent.push((project.name.clone(), project.folder.clone()));
            continue;
        };
        if is {
            whole(asked, Some(project), here).await?;
            return Ok(Found::Here(Box::new(project.clone())));
        }
    }
    if let Some(named) = candidates.first().filter(|p| p.name == asked.project)
        && is_the_launch_s(named, asked, false).await?
    {
        whole(asked, Some(named), here).await?;
        return Ok(Found::Here(Box::new(named.clone())));
    }
    // One of them may be the launch's: no second copy of it is made.
    if let Some((name, folder)) = silent.first() {
        return Err(format!(
            "the project {name} of {here} may be the one of this launch, and its folder {} does not \
             answer: launch it again once it does",
            folder.display()
        ));
    }
    whole(asked, None, here).await?;
    if !valid_name(&asked.project) {
        return Err(format!(
            "{:?} is not a project's name",
            asked.project.chars().take(64).collect::<String>()
        ));
    }
    let root = folder_for_others(daemon);
    for n in 1.. {
        let name = match n {
            1 => asked.project.clone(),
            n => format!("{}-{n}", asked.project),
        };
        if !valid_name(&name) {
            break;
        }
        let folder = root.join(&name);
        if !projects::exists(daemon, &name) && free(&folder).await? {
            return Ok(Found::Made { name, folder });
        }
    }
    Err(format!(
        "no name is free on {here} for the project {}",
        asked.project
    ))
}

/// Those of `projects` that have all the repositories of the launch by their paths, and whose folder
/// does not answer: asked together, so that they are waited for once.
async fn silent<'a>(
    projects: impl Iterator<Item = &'a Project>,
    asked: &LaunchAsk,
) -> Vec<(String, PathBuf)> {
    let holds = |project: &&Project| {
        let mut paths = asked.repositories.iter();
        paths.all(|path| project.repositories.iter().any(|r| &r.path == path))
    };
    let looks = projects.filter(holds).map(|project| {
        let (name, folder) = (project.name.clone(), project.folder.clone());
        async move {
            let silent = git::held::answers(&folder).await.is_err();
            silent.then_some((name, folder))
        }
    });
    let found = futures::future::join_all(looks).await;
    found.into_iter().flatten().collect()
}

/// Refused when a repository of the launch is a shallow clone, which gives no root, that `project`
/// (none: one to make) has yet to receive: nothing here has the history it lacks.
async fn whole(asked: &LaunchAsk, project: Option<&Project>, here: &str) -> Result<(), String> {
    let received = match project {
        Some(project) => {
            let (folder, paths) = (project.folder.clone(), asked.identities.clone());
            let there = move || {
                let paths = paths.into_iter().map(|identity| identity.path);
                paths
                    .filter(|path| folder.join(path).join(".git").exists())
                    .collect()
            };
            git::held::read_in(&project.folder, Class::Read, there).await?
        }
        None => Vec::new(),
    };
    let Some(shallow) = asked
        .identities
        .iter()
        .find(|identity| identity.roots.is_empty() && !received.contains(&identity.path))
    else {
        return Ok(());
    };
    let what = match shallow.path.as_str() {
        "." => format!("the repository of {}", asked.project),
        path => format!("the repository {path} of {}", asked.project),
    };
    Err(format!(
        "{} ({here} does not have the repository)",
        git::bundle::unshallow(&what)
    ))
}

/// Where this machine makes the projects that come from other machines.
pub(crate) fn folder_for_others(daemon: &Daemon) -> PathBuf {
    crate::travelled_folder::folder(daemon)
}

/// Whether nothing is at `folder`, or an empty folder.
async fn free(folder: &Path) -> Result<bool, String> {
    let at = folder.to_owned();
    let parent = folder.parent().unwrap_or(folder);
    git::held::read_in(parent, Class::Read, move || match std::fs::read_dir(at) {
        Err(error) => error.kind() == std::io::ErrorKind::NotFound,
        Ok(mut entries) => entries.next().is_none(),
    })
    .await
}

/// Whether `project` holds each repository of the launch at its path, the same repository: a
/// root commit in common and, when both have a remote and unless not `addressed`, the same
/// address. A shallow clone, there or here, says no root: the same address is then enough, and
/// needed. A repository that is not there yet is the launch's only in a project of the launch's
/// name: it is received there. An error when its folder does not answer.
async fn is_the_launch_s(
    project: &Project,
    asked: &LaunchAsk,
    addressed: bool,
) -> Result<bool, String> {
    for path in &asked.repositories {
        if !project.repositories.iter().any(|r| &r.path == path) {
            return Ok(false);
        }
        let folder = match path.as_str() {
            "." => project.folder.clone(),
            path => project.folder.join(path),
        };
        // A link in a project Flottille made, which came with a launch's code, leads nowhere
        // else: never to one of the user's own repositories.
        let (of, at, named) = (project.folder.clone(), folder.clone(), path.clone());
        let look = move || {
            let out = std::fs::symlink_metadata(&at).is_ok()
                && projects::leads_inside(&of, &named).is_err();
            (out, at.join(".git").exists())
        };
        let (out, there) = git::held::read_in(&project.folder, Class::Read, look).await?;
        if project.from_machine.is_some() && out {
            return Ok(false);
        }
        if !there {
            if project.name != asked.project {
                return Ok(false);
            }
            continue;
        }
        let Some(identity) = asked.identities.iter().find(|i| &i.path == path) else {
            return Ok(false);
        };
        // Known on both sides, or on neither: a shallow clone says none.
        let here = roots(&folder, "--all")
            .await
            .filter(|_| !identity.roots.is_empty());
        if let Some(here) = &here
            && !identity.roots.iter().any(|root| here.contains(root))
        {
            return Ok(false);
        }
        let shared = here.is_some();
        if shared && !addressed {
            continue;
        }
        let remote = project
            .repositories
            .iter()
            .find(|r| &r.path == path)
            .map_or("origin", |r| r.remote.as_str());
        let url = git::output(
            &folder,
            &["remote", "get-url", "--end-of-options", remote],
            Class::Read,
        )
        .await
        .ok();
        let same = match (&identity.url, url) {
            (Some(theirs), Some(ours)) => same_place(theirs) == same_place(ours.trim()),
            _ => shared,
        };
        if !same {
            return Ok(false);
        }
    }
    Ok(true)
}

/// A remote's URL as the place it leads to, whatever the way it is written: its host and its path,
/// with no case, scheme, user, port, `.git` or final slash, as a forge reads it; a folder of the
/// machine keeps its case.
fn same_place(url: &str) -> String {
    use flottille_core::remote_key::normalised;
    normalised(url).map_or_else(
        || {
            let path = url.strip_prefix("file://").unwrap_or(url);
            let path = path.trim_end_matches('/');
            path.strip_suffix(".git").unwrap_or(path).to_owned()
        },
        |place| place.to_lowercase(),
    )
}

/// What laying a launch's settings would change in its project here, each line and key classed
/// as the matching write of an agent here is (`docs/tools.md`, "The project"): the strongest
/// class is the launch's.
#[derive(Default)]
pub(crate) struct Classed {
    /// One of them is base: only the user decides the launch, never the judge.
    pub base: bool,
    /// Why, as the gate says it of each write.
    pub reasons: Vec<String>,
    /// Each line and key that would change, in words.
    pub words: Vec<String>,
    /// The project's file they were classed against, as it is written: they are laid only on it
    /// (`projects::take_travelled`). None when nothing is laid.
    pub text: Option<String>,
    /// The project as it is once they are laid. None when nothing is laid.
    pub after: Option<Project>,
}

/// Whether the settings of a launch of the machine `machine` (its key) are laid on `project`:
/// only on one Flottille made for that very machine's launches. Its key, never its member's name,
/// which another member may rename it from and take.
pub(crate) fn takes(project: &Project, machine: &str) -> bool {
    project.from_machine.as_deref() == Some(machine)
}

/// Classes what laying the settings of `asked`, from `from` (its machine's key `machine`), would
/// change in the project `found` names (nothing for a project they are not laid on), as the gate
/// classes the same writes of an agent here. Refused when the gate refuses one of them. `led` is where
/// the projects' repositories are (`projects::led`).
pub(crate) fn classed(
    daemon: &Daemon,
    found: &Found,
    asked: &LaunchAsk,
    (from, machine): (&str, &str),
    led: &git::held::Led,
) -> Result<Classed, String> {
    let Some(settings) = &asked.settings else {
        return Ok(Classed::default());
    };
    let (before, text) = match found {
        Found::Made { name, folder } => {
            let mut project = Project::new(
                name,
                folder.clone(),
                asked.repositories.clone(),
                &daemon.paths.data,
            );
            project.from_machine = Some(machine.to_owned());
            let text = project.to_toml().map_err(|error| error.to_string())?;
            (project, text)
        }
        Found::Here(project) if takes(project, machine) => {
            // The project as the very text classed says it, which is what it is laid on.
            let text = projects::text(daemon, &project.name).map_err(|f| f.message)?;
            let before = projects::parsed(daemon, &project.name, &text).map_err(|f| f.message)?;
            (before, text)
        }
        Found::Here(_) => return Ok(Classed::default()),
    };
    let after = projects::as_travelled(daemon, &before.name, &text, settings, from)
        .map_err(|failure| failure.message)?;
    let others = projects::all(daemon);
    let mut classing = Classing {
        daemon,
        grant: launch_grant(asked, &after),
        after: &after,
        from,
        classed: Classed {
            text: Some(text),
            ..Classed::default()
        },
    };
    classing.tasks(&before)?;
    classing.setup(&before)?;
    classing.never(&before);
    classing.rules(&before)?;
    classing.checks(&before);
    classing.repositories(&before, &others, led)?;
    classing.conventions(&before);
    let classed = classing.classed;
    Ok(Classed {
        after: Some(after),
        ..classed
    })
}

/// The agent of the launch `asked` in `project`, as the gate reads the one that calls.
pub(crate) fn launch_grant(asked: &LaunchAsk, project: &Project) -> crate::mcp::Grant {
    crate::mcp::Grant {
        agent: format!("launch-{}", asked.launch),
        epoch: 0,
        tools: Vec::new(),
        place: launch_place(project, &asked.branch),
        launched: false,
    }
}

/// Where the launch's agent will work, which a write of the settings is classed in, as a local
/// write is in its agent's place (`docs/tools.md`, "The project"): a new workspace of `project` on
/// `branch`, not made yet.
fn launch_place(project: &Project, branch: &str) -> crate::place::Place {
    let name = match flottille_core::project::slug(branch) {
        name if name.is_empty() => "launch".to_owned(),
        name => name,
    };
    let root = project.workspaces_root.join(&name);
    crate::place::Place {
        project: project.name.clone(),
        workspace: Some(name),
        repositories: project
            .repositories
            .iter()
            .map(|r| {
                let folder = match r.path.as_str() {
                    "." => root.clone(),
                    path => root.join(path),
                };
                (r.path.clone(), folder)
            })
            .collect(),
        root,
        branch: branch.to_owned(),
        variables: project.variables.clone(),
        home: std::env::var_os("HOME").map(Into::into),
    }
}

/// The settings a launch would lay, being classed.
struct Classing<'a> {
    daemon: &'a Daemon,
    /// An agent of the project in its folder, as the gate sees a write of its settings.
    grant: crate::mcp::Grant,
    after: &'a Project,
    from: &'a str,
    classed: Classed,
}

impl Classing<'_> {
    /// The gate's class of the write `args` of `tool` an agent here would make for `what`.
    fn class(&mut self, tool: &str, args: Value, what: &str) -> Result<(), String> {
        use crate::gate::{Class, Verdict};
        match crate::mcp::classified_in(self.daemon, &self.grant, Some(self.after), tool, &args) {
            Verdict::Deny(why) => Err(format!("{what} from {}: {why}", self.from)),
            Verdict::Ask(ask) => {
                self.classed.base |= ask.class == Class::Base;
                self.reason(ask.reasons.into_iter().map(|why| format!("{what}: {why}")));
                Ok(())
            }
            Verdict::Allow => Ok(()),
        }
    }

    fn reason(&mut self, reasons: impl IntoIterator<Item = String>) {
        for reason in reasons {
            if !self.classed.reasons.contains(&reason) {
                self.classed.reasons.push(reason);
            }
        }
    }

    /// A change no agent's tool makes here: the user's alone, base.
    fn base(&mut self, why: String) {
        self.classed.base = true;
        self.reason([why]);
    }

    /// A change of the project's settings an agent's write would make: to judge.
    fn settings(&mut self) {
        self.reason([crate::actions::asked("settings")]);
    }

    fn say(&mut self, words: String) {
        self.classed.words.push(words);
    }

    /// Each task added, changed or removed, classed as `tasks add`, `edit` or `remove` is.
    fn tasks(&mut self, before: &Project) -> Result<(), String> {
        let after = self.after;
        for (name, task) in &after.tasks {
            let now = serde_json::to_value(task).map_err(|error| error.to_string())?;
            let mut args = serde_json::json!({"name": name});
            match before.tasks.get(name) {
                None => {
                    args = now.clone();
                    args["action"] = "add".into();
                    args["name"] = name.as_str().into();
                    self.say(format!(
                        "It adds the task {name}: `{}`{}",
                        task.line,
                        said(task)
                    ));
                }
                Some(was) if was != task => {
                    let was_json = serde_json::to_value(was).map_err(|error| error.to_string())?;
                    args["action"] = "edit".into();
                    for (key, value) in now.as_object().into_iter().flatten() {
                        if was_json.get(key) != Some(value) {
                            args[key] = value.clone();
                        }
                    }
                    for key in was_json.as_object().into_iter().flatten().map(|(k, _)| k) {
                        if now.get(key).is_none() {
                            args[key] = Value::Null;
                        }
                    }
                    if was.ask_before_running && !task.ask_before_running {
                        self.say(format!("It turns off asking before the task {name} runs"));
                    }
                    self.say(format!(
                        "It changes the task {name}: `{}`{}",
                        task.line,
                        said(task)
                    ));
                }
                Some(_) => continue,
            }
            self.class("tasks", args, &format!("the task {name}"))?;
        }
        for name in before.tasks.keys() {
            if !after.tasks.contains_key(name) {
                self.say(format!("It removes the task {name}"));
                self.class(
                    "tasks",
                    serde_json::json!({"action": "remove", "name": name}),
                    &format!("the task {name}"),
                )?;
            }
        }
        Ok(())
    }

    /// Each setup step that is not the one at its place here, classed as `setup add` is.
    fn setup(&mut self, before: &Project) -> Result<(), String> {
        let after = self.after;
        for (at, step) in after.setup.iter().enumerate() {
            if before.setup.get(at) == Some(step) {
                continue;
            }
            let step = serde_json::to_value(step).map_err(|error| error.to_string())?;
            let what = format!("setup step {}", at + 1);
            self.say(format!("Its {what}: {step}"));
            let said = self.classed.reasons.len();
            self.class(
                "setup",
                serde_json::json!({"action": "add", "step": step}),
                &what,
            )?;
            // A step the launch plays gives its reasons as one that is played
            // (`mcp::steps_judged`), but for those of a write alone: each is said once.
            if after.setup[at].checked {
                let written = [
                    crate::actions::asked("setup"),
                    crate::gate::STEP_VALUES.to_owned(),
                ];
                let mut at = 0;
                self.classed.reasons.retain(|reason| {
                    at += 1;
                    at <= said || written.iter().any(|written| reason.ends_with(written))
                });
            }
        }
        if after.setup.len() < before.setup.len() {
            self.say(format!(
                "It removes the setup steps after step {}",
                after.setup.len()
            ));
            self.reason([crate::actions::asked("setup")]);
        }
        Ok(())
    }

    /// The never list: what it no longer refuses is the user's word alone.
    fn never(&mut self, before: &Project) {
        let after = self.after;
        let line = |entries: Vec<&Vec<String>>| {
            entries
                .iter()
                .map(|entry| format!("`{}`", entry.join(" ")))
                .collect::<Vec<_>>()
                .join(", ")
        };
        let removed: Vec<_> = before
            .never
            .iter()
            .filter(|entry| !after.never.contains(entry))
            .collect();
        let added: Vec<_> = after
            .never
            .iter()
            .filter(|entry| !before.never.contains(entry))
            .collect();
        if !removed.is_empty() {
            match after.never.is_empty() {
                true => self.say(format!(
                    "It empties the never list, which was {}",
                    line(removed)
                )),
                false => self.say(format!("It removes from the never list {}", line(removed))),
            }
            self.base(
                "it lets run what the project's never list refused: only the user's word changes \
                 that list"
                    .into(),
            );
        }
        if !added.is_empty() {
            self.say(format!("It adds to the never list {}", line(added)));
            self.settings();
        }
    }

    /// The rules, classed as `project set_rules` is.
    fn rules(&mut self, before: &Project) -> Result<(), String> {
        let after = self.after;
        let mut args = serde_json::json!({"action": "set_rules"});
        if before.rules != after.rules {
            let text = after.rules.clone().unwrap_or_default();
            match text.is_empty() {
                true => self.say("It removes the project's rules".into()),
                false => self.say(format!("It sets the project's rules: {text}")),
            }
            args["text"] = text.into();
        }
        if before.rules_alone != after.rules_alone {
            match after.rules_alone {
                true => self.say(
                    "It gives the project's agents its rules alone, without the global ones".into(),
                ),
                false => self.say("It gives the project's agents the global rules too".into()),
            }
            args["rules_alone"] = after.rules_alone.into();
        }
        if args.as_object().is_some_and(|args| args.len() > 1) {
            self.class("project", args, "its rules")?;
        }
        Ok(())
    }

    /// The message and commit checks: lines that run by themselves, which only the user sets
    /// here (`project.set_message_checks`, `project.set_commit_checks`).
    fn checks(&mut self, before: &Project) {
        let after = self.after;
        let lines = |lines: &[String]| {
            lines
                .iter()
                .map(|line| format!("`{line}`"))
                .collect::<Vec<_>>()
                .join(", ")
        };
        if before.message_checks != after.message_checks {
            match after.message_checks.is_empty() {
                true => self.say("It removes the message checks".into()),
                false => self.say(format!(
                    "Its message checks, run on each message of an agent: {}",
                    lines(&after.message_checks)
                )),
            }
            self.base(
                "it sets the message checks, lines that run by themselves on the agents' \
                 messages: only the user's word sets them"
                    .into(),
            );
        }
        for repository in &after.repositories {
            let was = before
                .repositories
                .iter()
                .find(|r| r.path == repository.path)
                .map(|r| r.commit_checks.clone())
                .unwrap_or_default();
            let checks = &repository.commit_checks;
            if was == *checks {
                continue;
            }
            self.say(format!(
                "The commit checks of {}: pre-commit {}; commit-msg {}",
                repository.path,
                lines(&checks.pre_commit),
                lines(&checks.commit_msg)
            ));
            self.base(
                "it sets the commit checks, lines that run by themselves at each commit: only \
                 the user's word sets them"
                    .into(),
            );
        }
    }

    /// Each repository's base branches and dependencies, classed as `project set_settings` is;
    /// a repository the project lacks, which no agent's tool adds, is the user's word, and checked
    /// as one the user adds (`projects::refused_repository`).
    fn repositories(
        &mut self,
        before: &Project,
        others: &[Project],
        led: &git::held::Led,
    ) -> Result<(), String> {
        let after = self.after;
        for repository in &after.repositories {
            let was = before
                .repositories
                .iter()
                .find(|r| r.path == repository.path);
            let path = &repository.path;
            if was.is_none() {
                if let Some(why) = projects::refused_repository(others, led, before, path) {
                    return Err(format!("the repository {path} from {}: {why}", self.from));
                }
                self.say(format!("It adds the repository {path} to the project"));
                self.base(format!(
                    "it adds the repository {path} to the project: only the user's word adds one"
                ));
            }
            let mut changed = serde_json::json!({"path": path});
            if was.is_none_or(|was| was.base != repository.base) {
                self.say(format!(
                    "The base branches of {path}: {}",
                    repository.base.join(", ")
                ));
                changed["base"] = repository.base.clone().into();
            }
            if was.is_none_or(|was| was.depends_on != repository.depends_on) {
                if !repository.depends_on.is_empty() || was.is_some() {
                    self.say(format!(
                        "{path} depends on: {}",
                        repository.depends_on.join(", ")
                    ));
                }
                changed["depends_on"] = repository.depends_on.clone().into();
            }
            if changed.as_object().is_some_and(|changed| changed.len() > 1) {
                self.class(
                    "project",
                    serde_json::json!({"action": "set_settings", "repositories": [changed]}),
                    &format!("the repository {path}"),
                )?;
            }
        }
        Ok(())
    }

    /// The branch and pull request conventions, which no agent's tool writes: the user's word,
    /// base. A pull request's template is text given to the agents, as the rules are.
    fn conventions(&mut self, before: &Project) {
        let after = self.after;
        let why = "it sets the project's branch or pull request conventions: only the user's word \
                   sets them";
        if before.branch_prefix != after.branch_prefix {
            self.say(format!("Its branch prefix: {:?}", after.branch_prefix));
            self.base(why.into());
        }
        if before.branch_format != after.branch_format {
            match &after.branch_format {
                Some(format) => self.say(format!("Its branch format: {format}")),
                None => self.say("It removes its branch format".into()),
            }
            self.base(why.into());
        }
        if before.pull_requests != after.pull_requests {
            let conventions = serde_json::to_string(&after.pull_requests).unwrap_or_default();
            self.say(format!("Its pull request conventions: {conventions}"));
            self.base(why.into());
        }
    }
}

/// A task's flags, after its line.
fn said(task: &flottille_core::project::Task) -> String {
    let mut flags = Vec::new();
    if let Some(repository) = &task.repository {
        flags.push(format!("in {repository}"));
    }
    for (on, flag) in [
        (task.serve, "keeps running"),
        (task.check, "a check"),
        (task.read_only, "changes nothing"),
        (task.ask_before_running, "asks before it runs"),
    ] {
        if on {
            flags.push(flag.to_owned());
        }
    }
    if !task.needs.is_empty() {
        flags.push(format!("needs {}", task.needs.join(", ")));
    }
    match flags.is_empty() {
        true => String::new(),
        false => format!(" ({})", flags.join(", ")),
    }
}

/// The words that say, to the judge and the user, which project of this machine the launch runs
/// in, and each setting of the sender's it lays there (`classed`). `from` is the sender's name,
/// `machine` its key, and `name_of` the name of the member whose machine has a key.
pub(crate) fn words(
    found: &Found,
    asked: &LaunchAsk,
    (from, machine): (&str, &str),
    name_of: impl Fn(&str) -> Option<String>,
    classed: &Classed,
) -> Vec<String> {
    let mut said = Vec::new();
    let name = match found {
        Found::Made { name, folder } => {
            said.push(format!(
                "It makes the project {name} on this machine, in {}, its repositories cloned \
                 from what {from} sends",
                folder.display()
            ));
            name
        }
        Found::Here(project) => {
            let name = &project.name;
            match project.from_machine.as_deref() {
                _ if asked.settings.is_none() => {}
                Some(owner) if owner == machine => {}
                Some(owner) => {
                    let owner = name_of(owner).unwrap_or_else(|| "another machine".to_owned());
                    said.push(format!(
                        "In the project {name}, which Flottille made here for {owner}'s launches: \
                         it keeps {owner}'s settings, not {from}'s"
                    ))
                }
                None => said.push(format!(
                    "In the project {name}, which the user registered here: it keeps its own \
                     settings, not {from}'s"
                )),
            }
            name
        }
    };
    // Recognised again (`again`), a project to make may be one made meanwhile for another
    // machine: it takes none of these settings.
    let laid = match found {
        Found::Made { .. } => true,
        Found::Here(project) => takes(project, machine),
    };
    if laid && !classed.words.is_empty() {
        said.push(format!(
            "{name} takes these settings of {} on {from}",
            asked.project
        ));
        said.extend(classed.words.iter().cloned());
    }
    said
}

/// The project `found` names, recognised again, under `making_projects`, held until the launch
/// is recorded and its project made: two launches of a new project at once make it once, and a
/// project made for a launch that did not start is not removed (`unmake`) under one that runs in
/// it. Refused when it is no longer the one the launch was judged for.
pub(crate) async fn again<'a>(
    daemon: &'a Daemon,
    found: Found,
    asked: &LaunchAsk,
    here: &str,
) -> Result<(Found, tokio::sync::MutexGuard<'a, ()>), String> {
    // Every launch needs that lock: what does not answer is waited for before it, and refused at once
    // under it.
    let all = projects::all(daemon);
    let _ = silent(all.iter(), asked).await;
    match &found {
        // Its settings are laid with no wait after this.
        Found::Here(project) => git::held::answers(&project.folder).await?,
        Found::Made { folder, .. } => {
            free(folder).await?;
        }
    }
    let making = daemon.making_projects.lock().await;
    let name = match &found {
        Found::Here(project) if projects::exists(daemon, &project.name) => {
            return Ok((found, making));
        }
        Found::Here(project) => &project.name,
        Found::Made { name, .. } => name,
    };
    let again = recognise(daemon, asked, here).await?;
    let same = match &again {
        Found::Here(project) => &project.name == name,
        Found::Made { name: again, .. } => again == name,
    };
    if !same {
        return Err(format!(
            "the projects of {here} changed while the launch was judged: launch it again"
        ));
    }
    Ok((again, making))
}

/// Makes the project `found` names when it is to be made, for a launch of the machine `machine`
/// (its key).
pub(crate) fn made(
    daemon: &Daemon,
    found: &Found,
    asked: &LaunchAsk,
    machine: &str,
) -> Result<(), String> {
    match found {
        Found::Here(_) => Ok(()),
        Found::Made { name, folder } => {
            // There from now on: once it is not, its disk is not mounted (`taken_away`).
            if let Some(parent) = folder.parent() {
                std::fs::create_dir_all(parent)
                    .map_err(|error| format!("cannot make {}: {error}", parent.display()))?;
            }
            projects::make_travelled(daemon, name, folder, &asked.repositories, machine)
                .map(|_| ())
                .map_err(|failure| failure.message)
        }
    }
}

/// Lays the settings of the launch `asked`, from the machine `machine` (its key), on `project`
/// when Flottille made it for that very machine's launches, and only on the file `classed` was
/// (`Classed::text`): a project the user registered keeps its own, and one made for another
/// machine keeps that machine's. Refused when they cannot be used here, or the project changed
/// since.
pub(crate) fn take_settings(
    daemon: &Daemon,
    project: &str,
    asked: &Value,
    machine: &str,
    classed: Option<&str>,
    led: &git::held::Led,
) -> Result<(), String> {
    let Some(settings) = asked.get("settings").filter(|settings| !settings.is_null()) else {
        return Ok(());
    };
    let here = projects::load_project(daemon, project).map_err(|failure| failure.message)?;
    if !takes(&here, machine) {
        return Ok(());
    }
    projects::take_travelled(daemon, project, settings, machine, classed, led)
        .map(|_| ())
        .map_err(|failure| failure.message)
}

/// A project made for a launch that did not start, to remove with its folder: what the store keeps
/// with that folder once renamed, so that a daemon that starts again goes on with it.
#[derive(Clone, serde::Serialize, serde::Deserialize)]
struct Made {
    project: String,
    /// Where it was made: the folder for projects from other machines may have changed since.
    folder: PathBuf,
    /// The key of the machine it was made for.
    machine: String,
    launch: String,
    workspace: Option<i64>,
    /// What the launch brought: its repositories, by their paths, and the files the vault laid.
    repositories: Vec<String>,
    laid: BTreeMap<String, Mark>,
    /// What its folder, renamed, was found to hold when it held nothing but that; none until then.
    #[serde(default)]
    looked: Option<Looked>,
    /// The disk its folder is on.
    #[serde(default)]
    disk: Option<Disk>,
    /// The user was told that it waits: once.
    #[serde(default)]
    told: bool,
    /// How many looks failed, and when the next one is.
    #[serde(default)]
    failed: u32,
    #[serde(default)]
    again: u64,
}

/// A folder renamed as it was looked at.
#[derive(Clone, serde::Serialize, serde::Deserialize)]
struct Looked {
    /// By the clock the files are dated with.
    at: u64,
    /// All that was in it, by its place there, but what its repositories' objects hold.
    names: BTreeSet<String>,
}

/// Removes the project made for the launch `launch`, which did not start, once nothing uses it:
/// its agent ended, its workspace removed. Its folder goes with it only when it holds nothing but
/// what the launch sent and what the vault laid for it: the user may have put their own files there
/// meanwhile, and is told when it is kept.
///
/// A launch that came to a project made for one before it, whose code never came either, takes it
/// back too: nothing was ever received in it.
pub(crate) fn unmake(daemon: &Arc<Daemon>, launch: &flottille_core::store::Launch) {
    let (daemon, launch) = (daemon.clone(), launch.clone());
    tokio::spawn(async move {
        if let Some(made) = made_for(&daemon, &launch).await {
            unmade(&daemon, made).await;
        }
    });
}

/// The project to remove with `launch` ([`unmake`]), if any: read off the runtime's thread.
async fn made_for(daemon: &Daemon, launch: &flottille_core::store::Launch) -> Option<Made> {
    let never_received = match launch.asked["made"] == true {
        true => None,
        false => {
            let project = projects::load_project(daemon, &launch.project).ok()?;
            if project.from_machine.as_ref() != Some(&launch.machine) {
                return None;
            }
            let of = project.clone();
            let received = move || {
                let mut repositories = of.repositories.iter();
                repositories.any(|r| of.folder.join(&r.path).join(".git").exists())
            };
            // One that does not answer may have received something: it is kept.
            let received = git::held::read_in(&project.folder, Class::Read, received).await;
            (received == Ok(false)).then_some(project)
        }
    };
    if launch.asked["made"] != true && never_received.is_none() {
        return None;
    }
    Some(Made {
        project: launch.project.clone(),
        folder: never_received
            .map(|project| project.folder)
            .or_else(|| launch.asked["folder"].as_str().map(PathBuf::from))
            .unwrap_or_else(|| folder_for_others(daemon).join(&launch.project)),
        machine: launch.machine.clone(),
        launch: launch.launch.clone(),
        workspace: launch.workspace_id,
        repositories: serde_json::from_value(launch.asked["asked"]["repositories"].clone())
            .unwrap_or_default(),
        laid: serde_json::from_value(launch.asked["laid"].clone()).unwrap_or_default(),
        looked: None,
        disk: None,
        told: false,
        failed: 0,
        again: 0,
    })
}

/// [`unmake`], of the project `made`.
async fn unmade(daemon: &Arc<Daemon>, made: Made) {
    let (name, this) = (&made.project, &made.launch);
    // Tried before its disk was back.
    let mut workspace = made.workspace.filter(|_| made.told);
    let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(90);
    loop {
        // A launch being recorded in it finds it gone, or is seen here (`again`).
        let making = daemon.making_projects.lock().await;
        // Another launch of that machine that may still start in it keeps it.
        let others = daemon
            .read(|store| {
                store.launches(
                    "in",
                    Some(&made.machine),
                    flottille_core::store::LaunchFilter::All,
                )
            })
            .unwrap_or_default();
        if others.iter().any(|other| {
            other.launch != *this
                && other.project == *name
                && matches!(other.state.as_str(), "held" | "accepted" | "started")
        }) {
            return;
        }
        // The folder it was made in is not there: its disk is not mounted. Its workspace, whose
        // repositories are on it, is not removed either.
        let at = made.folder.clone();
        let disk = git::held::read_in(&made.folder, Class::Read, move || Disk::of(&at)).await;
        if let (Ok(Ok(None)), Ok(id)) = (disk, flottille_core::agent::new_id()) {
            // A name its folder does not have yet: `go_on` finds none, and does all again.
            let left = made.folder.with_file_name(format!("{LEFT}{id}"));
            wait_for_disk(daemon, &left, &made);
            return;
        }
        // No other launch may start in the project: the workspace is this one's.
        if let Some(id) = workspace.take()
            && daemon
                .read(|store| store.workspace_by_id(id))
                .is_ok_and(|workspace| workspace.project == *name)
        {
            crate::launches::remove_workspace(daemon, id, None);
        }
        // Its workspace is forgotten before its branches are deleted: that ends first.
        let being_removed = || {
            let removing = daemon.removing_workspaces.lock().unwrap();
            made.workspace.is_some_and(|id| removing.contains(&id))
        };
        let taken = match projects::travelled_unused(daemon, name, &made.folder, &made.machine) {
            Ok(()) if being_removed() => {
                Err(projects::Failure::refused(format!("{name} is in use")))
            }
            Ok(()) => taken_away(daemon, &made).await,
            Err(failure) => Err(failure),
        };
        match taken {
            Ok(left) => {
                drop(making);
                if let Some((left, made)) = left
                    && let Err(why) = delete_left(daemon, left, made).await
                {
                    eprintln!(
                        "flottille daemon: the folder of the project {name}, made for launch \
                         {this}, is not deleted yet, and is tried again: {why}"
                    );
                }
                return;
            }
            Err(failure)
                if failure.message.ends_with("is in use")
                    && tokio::time::Instant::now() < deadline =>
            {
                drop(making);
                tokio::time::sleep(std::time::Duration::from_millis(200)).await;
            }
            Err(failure) => {
                eprintln!(
                    "flottille daemon: the project {name}, made for launch {this}, is kept: {}",
                    failure.message
                );
                return;
            }
        }
    }
}

/// How the name of a folder starts that was a removed project's, until it is deleted.
const LEFT: &str = ".flottille-removed-";

/// Removes the project `made`, once unused. Its folder is renamed beside itself ([`LEFT`]) and
/// given, to be deleted: its name is free at once, whatever that takes. One that holds anything
/// else than what came is left where it is, which the user is told, and none is given.
async fn taken_away(
    daemon: &Daemon,
    made: &Made,
) -> Result<Option<(Taken, Made)>, projects::Failure> {
    let at = made.folder.clone();
    let disk = git::held::read_in(&made.folder, Class::Read, move || Disk::of(&at)).await;
    let made = &Made {
        // One that cannot be read fails the look too, which says it.
        disk: disk.ok().and_then(Result::ok).flatten(),
        ..made.clone()
    };
    let aside = set_aside(daemon, made)
        .await
        .map_err(|why| projects::Failure::new("unavailable", why))?;
    if let Aside::Waits = aside {
        return Ok(None);
    }
    if let Err(failure) =
        projects::unmake_travelled(daemon, &made.project, &made.folder, &made.machine)
    {
        if let Aside::Renamed(left, _) = &aside
            && std::fs::rename(&left.0, &made.folder).is_ok()
        {
            forget_left(daemon, &left.0);
        }
        return Err(failure);
    }
    match aside {
        Aside::Gone | Aside::Waits => Ok(None),
        // Said once the project is forgotten: until then it is tried again.
        Aside::Kept(at, found) => {
            say_kept(daemon, &made.project, &at, &found);
            Ok(None)
        }
        Aside::Renamed(left, looked) => {
            let made = looked_at(daemon, &left, made, looked);
            Ok(Some((left, made)))
        }
    }
}

/// Keeps that `left`, the folder of `made`, held nothing but what came when it was `looked` at:
/// only its deletion is left to do, after a restart too. `made`, so looked at.
fn looked_at(daemon: &Daemon, left: &Taken, made: &Made, looked: Looked) -> Made {
    let made = Made {
        looked: Some(looked),
        ..made.clone()
    };
    if let Err(why) = keep_left(daemon, &left.0, &made) {
        eprintln!(
            "flottille daemon: that {} is to delete is not kept: {why}",
            left.0.display()
        );
    }
    made
}

/// Says that `at`, the folder of the project `name`, stays there for what was `found` in it.
fn say_kept(daemon: &Daemon, name: &str, at: &Path, found: &str) {
    eprintln!(
        "flottille daemon: {} is left where it is, it holds more than what a launch sent: {found}",
        at.display()
    );
    let _ = daemon.emit(
        "project.folder_kept",
        serde_json::json!({"project": name, "folder": at, "found": found}),
    );
}

/// How long after a look that failed the next one is, doubled by each, up to [`LAST_LOOK_MS`].
const NEXT_LOOK_MS: u64 = 10 * 1000;
const LAST_LOOK_MS: u64 = 10 * 60 * 1000;

/// Keeps `left`, the record of `made`, whose folder cannot be looked at, for `why`: looked at again
/// later, each time later. The user is told once.
fn look_later(daemon: &Daemon, left: &Path, made: &Made, why: &str) {
    let wait = NEXT_LOOK_MS << made.failed.min(16);
    let made = Made {
        failed: made.failed + 1,
        again: flottille_core::store::now_ms() + wait.min(LAST_LOOK_MS),
        ..made.clone()
    };
    eprintln!(
        "flottille daemon: the folder of the project {} cannot be looked at yet: {why}",
        made.project
    );
    let why = format!("it could not be looked at, which is tried again: {why}");
    keep_waiting(daemon, left, made, &why);
}

/// Keeps `left`, the record of `made`, until the disk of its folder is back. The user is told once.
fn wait_for_disk(daemon: &Daemon, left: &Path, made: &Made) {
    let why = format!(
        "it is on a disk that is not mounted: it is deleted once the disk is back ({})",
        made.folder.parent().unwrap_or(&made.folder).display()
    );
    if !made.told {
        eprintln!("flottille daemon: {why}");
    }
    keep_waiting(daemon, left, made.clone(), &why);
}

fn keep_waiting(daemon: &Daemon, left: &Path, mut made: Made, why: &str) {
    let told = std::mem::replace(&mut made.told, true);
    if let Err(error) = keep_left(daemon, left, &made) {
        eprintln!(
            "flottille daemon: that {} waits is not kept: {error}",
            left.display()
        );
    }
    if !told {
        let _ = daemon.emit(
            "project.folder_kept",
            serde_json::json!({"project": made.project, "folder": left, "why": why}),
        );
    }
}

fn keep_left(daemon: &Daemon, left: &Path, made: &Made) -> Result<(), String> {
    let made = serde_json::json!(made);
    daemon
        .write(|store| store.keep_left_folder(left, &made).map(|()| ((), None)))
        .map_err(|error| error.to_string())
}

fn forget_left(daemon: &Daemon, left: &Path) {
    let forgotten = daemon.write(|store| store.forget_left_folder(left).map(|()| ((), None)));
    if let Err(error) = forgotten {
        eprintln!(
            "flottille daemon: {} is not forgotten: {error}",
            left.display()
        );
    }
}

/// What a launch brought in its project's folder: its repositories, by their paths, and the files
/// the vault laid for it.
type Came<'a> = (&'a [String], &'a BTreeMap<String, Mark>);

/// What became of the folder of a project removed.
enum Aside {
    /// There was none.
    Gone,
    /// Renamed, and as it was looked at since.
    Renamed(Taken, Looked),
    /// It is there, for what was found in it.
    Kept(PathBuf, String),
    /// It could not be looked at, and is again later ([`look_later`]).
    Waits,
}

/// Why a folder is not deleted: something else than what came was found in it, or it could not be
/// looked at, which says nothing of what it holds.
#[derive(Debug, PartialEq)]
enum Doubt {
    Found(String),
    Failed(String),
}

impl From<String> for Doubt {
    fn from(why: String) -> Doubt {
        Doubt::Failed(why)
    }
}

/// Renames the folder of `made` when it holds nothing but what came, once the store keeps that it
/// is: a stop meanwhile is gone on with ([`go_on`]). Looked at again once renamed: a file put there
/// meanwhile takes it back.
async fn set_aside(daemon: &Daemon, made: &Made) -> Result<Aside, String> {
    let folder = &made.folder;
    let came = (&made.repositories[..], &made.laid);
    let failed = |error: std::io::Error| format!("{}: {error}", folder.display());
    let id = flottille_core::agent::new_id().map_err(failed)?;
    let left = Taken::new(folder.with_file_name(format!("{LEFT}{id}")))
        .ok_or_else(|| format!("{} is being removed", folder.display()))?;
    match only_what_came(folder, came).await {
        Ok(()) => {}
        Err(Doubt::Found(found)) => {
            return Ok(Aside::Kept(folder.clone(), inside(folder, &found)));
        }
        Err(Doubt::Failed(why)) => {
            look_later(daemon, &left.0, made, &why);
            return Ok(Aside::Waits);
        }
    }
    keep_left(daemon, &left.0, made)?;
    if let Err(error) = std::fs::rename(folder, &left.0) {
        forget_left(daemon, &left.0);
        return match error.kind() {
            std::io::ErrorKind::NotFound => Ok(Aside::Gone),
            _ => Err(failed(error)),
        };
    }
    // A folder of its own, which a test makes hang once this one is renamed.
    crate::test_time::may_hang(&folder.with_extension("renamed"));
    match look_at(&left.0, came).await {
        Ok(looked) => Ok(Aside::Renamed(left, looked)),
        Err(Doubt::Failed(why)) => {
            // No launch finds the project without its folder meanwhile; else `go_on` gives it back.
            let _ = std::fs::rename(&left.0, folder);
            look_later(daemon, &left.0, made, &why);
            Ok(Aside::Waits)
        }
        Err(Doubt::Found(found)) => {
            let found = inside(&left.0, &found);
            let at = match std::fs::rename(&left.0, folder) {
                Ok(()) => folder,
                Err(_) => &left.0,
            };
            forget_left(daemon, &left.0);
            Ok(Aside::Kept(at.clone(), found))
        }
    }
}

/// `left`, a folder just renamed, as it was seen to hold nothing but what `came`.
async fn look_at(left: &Path, came: Came<'_>) -> Result<Looked, Doubt> {
    // The clock that dates files moves by steps of a few milliseconds: the rename is of before.
    tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    let at = crate::workspaces::file_time();
    // Named before they are looked at: each is then one that came.
    let (of, objects) = (left.to_owned(), objects_of(left, came.0));
    let names = git::held::read_in(left, Class::Read, move || {
        let mut names = BTreeSet::new();
        names_in(&of, &of, &objects, &mut names).map(|()| names)
    })
    .await??;
    only_what_came(left, came).await?;
    Ok(Looked { at, names })
}

/// Where the objects of the `repositories` in `folder` are.
fn objects_of(folder: &Path, repositories: &[String]) -> Vec<PathBuf> {
    repositories
        .iter()
        .map(|path| match path.as_str() {
            "." => folder.join(".git/objects"),
            path => folder.join(path).join(".git/objects"),
        })
        .collect()
}

/// Adds to `names` all that is in the folder `at` of `root`, by its place in it, never through a
/// link; the folders `objects` are named, not what they hold.
fn names_in(
    at: &Path,
    root: &Path,
    objects: &[PathBuf],
    names: &mut BTreeSet<String>,
) -> Result<(), String> {
    for (_, path, kind) in entries(at)? {
        let name = path.strip_prefix(root).unwrap_or(&path);
        names.insert(name.to_string_lossy().into_owned());
        if kind.is_dir() && !objects.contains(&path) {
            names_in(&path, root, objects, names)?;
        }
    }
    Ok(())
}

/// The first entry of `objects`, the objects of a repository, that git does not name so.
fn no_object(objects: &Path) -> Result<Option<PathBuf>, String> {
    let hex = |name: &str| name.bytes().all(|byte| byte.is_ascii_hexdigit());
    for (name, path, kind) in entries(objects)? {
        let folder = name.to_string_lossy();
        if kind.is_dir() && folder.starts_with("tmp_objdir") {
            continue;
        }
        // Held while `git maintenance` runs, which git starts by itself after a commit or a fetch.
        if kind.is_file() && folder == "maintenance.lock" {
            continue;
        }
        let loose = folder.len() == 2 && hex(&folder);
        if !kind.is_dir() || !(loose || folder == "pack" || folder == "info") {
            return Ok(Some(path));
        }
        for (name, path, kind) in entries(&path)? {
            let name = name.to_string_lossy();
            let git_s = match &*folder {
                "pack" => ["pack-", "tmp_", ".tmp-", "multi-pack-index", "loose-"]
                    .iter()
                    .any(|start| name.starts_with(start)),
                "info" => {
                    ["packs", "alternates", "commit-graph", "commit-graphs"].contains(&&*name)
                }
                _ => hex(&name) || name.starts_with("tmp_obj_"),
            };
            // The one folder git makes there.
            if !git_s || (kind.is_dir() && name != "commit-graphs") {
                return Ok(Some(path));
            }
        }
    }
    Ok(None)
}

/// What was `found` in `folder`, by its place in it.
fn inside(folder: &Path, found: &str) -> String {
    found.replace(&format!("{}/", folder.display()), "")
}

/// Refused, naming it, when `folder` holds anything but what `came`: the repositories a launch
/// brought and the files laid for it, as they came: no file beside them, checked out or not, no branch, no commit, no setting. In doubt,
/// it is refused.
async fn only_what_came(folder: &Path, (repositories, laid): Came<'_>) -> Result<(), Doubt> {
    let (of, paths, laid) = (folder.to_owned(), repositories.to_vec(), laid.clone());
    let received = git::held::read_in(folder, Class::Read, move || {
        let mut received = Vec::new();
        if std::fs::symlink_metadata(&of).is_ok_and(|meta| meta.is_symlink()) {
            return Err(Doubt::Found("a link".to_owned()));
        }
        repositories_in(&of, Path::new(""), (&paths, &laid), &mut received)?;
        Ok(received)
    })
    .await??;
    for repository in received {
        let refs = ["for-each-ref", "--format=%(refname)"];
        let refs = git::output(&repository, &refs, Class::Read).await?;
        if let Some(other) = refs
            .lines()
            .find(|name| !name.starts_with("refs/flottille/incoming/"))
        {
            let other = repository.join(".git").join(other);
            return Err(Doubt::Found(other.display().to_string()));
        }
        // What git makes of a new repository here, the user's template with it.
        let new = tempfile::tempdir().map_err(|error| format!("cannot make a folder: {error}"))?;
        git::output(new.path(), &["init", "--quiet"], Class::Read).await?;
        let folder = repository.join(".git");
        git::held::read_in(&repository, Class::Read, move || {
            as_new(&folder, &new.path().join(".git"), true)
        })
        .await??;
    }
    Ok(())
}

/// Finds the repositories of what `came` that are in the folder `at` of `root`, refusing whatever
/// else is there: a file laid that was changed since too.
fn repositories_in(
    root: &Path,
    at: &Path,
    came: Came<'_>,
    received: &mut Vec<PathBuf>,
) -> Result<(), Doubt> {
    let folder = match at.as_os_str().is_empty() {
        true => root.to_owned(),
        false => root.join(at),
    };
    let (repositories, laid) = came;
    // `.` is the project's folder itself.
    let paths = || {
        repositories
            .iter()
            .map(|path| Path::new(if path == "." { "" } else { path }))
    };
    for (name, path, kind) in entries(&folder)? {
        let inside = at.join(&name);
        if kind.is_dir() && name == ".git" && paths().any(|path| path == at) {
            received.push(folder.clone());
        } else if kind.is_dir()
            && paths()
                .chain(laid.keys().map(Path::new))
                .any(|path| path.starts_with(&inside))
        {
            repositories_in(root, &inside, came, received)?;
        } else {
            let as_laid = inside.to_str().and_then(|path| laid.get(path));
            let is_laid = match as_laid {
                Some(laid) => {
                    let now = std::fs::symlink_metadata(&path);
                    *laid == mark(&now.map_err(|error| unread(&path, error))?)
                }
                None => false,
            };
            if !is_laid {
                return Err(Doubt::Found(path.display().to_string()));
            }
        }
    }
    Ok(())
}

fn unread(path: &Path, error: std::io::Error) -> String {
    format!("cannot read {}: {error}", path.display())
}

/// The entries of `folder`, none when it is not there.
fn entries(folder: &Path) -> Result<Vec<(std::ffi::OsString, PathBuf, std::fs::FileType)>, String> {
    let failed = |error: std::io::Error| unread(folder, error);
    match std::fs::read_dir(folder) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(Vec::new()),
        read => read
            .map_err(failed)?
            .map(|entry| {
                let entry = entry.map_err(failed)?;
                let kind = entry.file_type().map_err(failed)?;
                Ok((entry.file_name(), entry.path(), kind))
            })
            .collect(),
    }
}

/// Refused when `folder`, of a repository's `.git` (that folder itself when `top`), holds a file
/// `new`, the same of a repository just made, does not: a hook, a setting, a `HEAD` moved, an
/// index. The objects, the refs (read by git) and their logs are what came.
fn as_new(folder: &Path, new: &Path, top: bool) -> Result<(), Doubt> {
    for (name, path, kind) in entries(folder)? {
        let twin = new.join(&name);
        let failed = |error: std::io::Error| unread(&path, error);
        let same = match name.to_str() {
            Some("objects" | "refs" | "packed-refs" | "logs") if top => true,
            // Another worktree of it stands elsewhere.
            Some("worktrees") if top => entries(&path)?.is_empty(),
            _ if kind.is_dir() && twin.is_dir() => {
                as_new(&path, &twin, false)?;
                true
            }
            _ if kind.is_symlink() => {
                let to = std::fs::read_link(&path).map_err(failed)?;
                Some(to) == std::fs::read_link(&twin).ok()
            }
            _ if kind.is_file() => {
                let text = std::fs::read(&path).map_err(failed)?;
                Some(text) == std::fs::read(&twin).ok()
            }
            _ => false,
        };
        if !same {
            return Err(Doubt::Found(path.display().to_string()));
        }
    }
    Ok(())
}

/// The folders renamed that are looked at or deleted now: the sweep takes none of them meanwhile.
static TAKEN: Mutex<BTreeSet<PathBuf>> = Mutex::new(BTreeSet::new());

/// One of [`TAKEN`], let go when it is dropped.
struct Taken(PathBuf);

impl Taken {
    /// None when it is taken already.
    fn new(folder: PathBuf) -> Option<Taken> {
        let taken = TAKEN.lock().unwrap().insert(folder.clone());
        taken.then_some(Taken(folder))
    }
}

impl Drop for Taken {
    fn drop(&mut self) {
        TAKEN.lock().unwrap().remove(&self.0);
    }
}

/// Goes on, at the start and from the sweep, with what is left of the projects removed (`unmake`):
/// the very folders that were renamed, never one found by its name.
pub(crate) fn remove_left(daemon: &Arc<Daemon>) {
    for (left, made) in daemon
        .read(|store| store.left_folders())
        .unwrap_or_default()
    {
        let made = made.and_then(|made| serde_json::from_value::<Made>(made).ok());
        if let Some(made) = &made
            && made.again > flottille_core::store::now_ms()
        {
            continue;
        }
        let Some(left) = Taken::new(left) else {
            continue;
        };
        let daemon = daemon.clone();
        tokio::spawn(async move {
            match made {
                Some(made) if made.looked.is_none() => go_on(&daemon, left, made).await,
                Some(made) => delete_left(&daemon, left, made).await,
                None => left_before(&daemon, left).await,
            }
        });
    }
}

/// Goes on with the removal of `made`, which a stop cut between the record of `left`, the name its
/// folder was to take, and the look at it once renamed. The folder takes its name back, and all is
/// done again; when the project was forgotten already, only the folder is left to do.
async fn go_on(daemon: &Arc<Daemon>, left: Taken, made: Made) -> Result<(), String> {
    // No launch finds the project without its folder meanwhile.
    let making = daemon.making_projects.lock().await;
    let look_later = |why: &str| {
        look_later(daemon, &left.0, &made, why);
        Ok(())
    };
    let there = match stands(&left, made.disk.as_ref()).await {
        Ok(Presence::Away) if made.told => return Ok(()),
        Ok(Presence::Away) => {
            wait_for_disk(daemon, &left.0, &made);
            return Ok(());
        }
        Ok(presence) => presence == Presence::There,
        Err(why) => return look_later(&why),
    };
    // Another project may have taken its name since, not its folder; one the user made theirs
    // meanwhile is given its folder back, and `unmade` leaves it.
    let listed = match projects::registry(daemon).load(&made.project) {
        Ok(project) => project.is_some_and(|project| {
            project.folder == made.folder
                && project
                    .from_machine
                    .is_none_or(|machine| machine == made.machine)
        }),
        Err(error) => return look_later(&error.to_string()),
    };
    if !there || (listed && std::fs::rename(&left.0, &made.folder).is_ok()) {
        forget_left(daemon, &left.0);
        drop((making, left));
        if listed {
            unmade(daemon, made).await;
        }
        return Ok(());
    }
    drop(making);
    match look_at(&left.0, (&made.repositories, &made.laid)).await {
        Ok(looked) => {
            let made = looked_at(daemon, &left, &made, looked);
            delete_left(daemon, left, made).await
        }
        Err(Doubt::Failed(why)) => look_later(&why),
        Err(Doubt::Found(found)) => {
            forget_left(daemon, &left.0);
            say_kept(daemon, &made.project, &left.0, &inside(&left.0, &found));
            Ok(())
        }
    }
}

/// Whether `left` is there: its name is its own, so that one that is there is it, whatever its
/// disk says.
async fn stands(left: &Taken, disk: Option<&Disk>) -> Result<Presence, String> {
    let (at, disk) = (left.0.clone(), disk.cloned());
    git::held::read_in(
        &left.0,
        Class::Read,
        move || match std::fs::symlink_metadata(&at) {
            Ok(_) => Ok(Presence::There),
            Err(_) => presence(&at, disk.as_ref()),
        },
    )
    .await?
}

/// A folder left by a version that kept no more than its path: what was put in it since cannot be
/// told from what came, so it stays, which the user is told once it is seen there.
async fn left_before(daemon: &Daemon, left: Taken) -> Result<(), String> {
    let presence = stands(&left, None).await?;
    if presence == Presence::Away {
        return Ok(());
    }
    forget_left(daemon, &left.0);
    if presence == Presence::There {
        let name = left.0.file_name().unwrap_or_default().to_string_lossy();
        let found = "what was put in it since it was removed is not known: all of it";
        say_kept(daemon, &name, &left.0, found);
    }
    Ok(())
}

/// Deletes `left`, the folder of `made`: kept for the next sweep when it cannot, or while its disk
/// is not mounted. Looked at before each try: what was put there since it was `looked` at, by its
/// date or its name, is the user's, and it stays. The dates of the objects of the repositories that
/// came are not looked at, only their names: git may still write some.
async fn delete_left(daemon: &Daemon, left: Taken, made: Made) -> Result<(), String> {
    if stands(&left, made.disk.as_ref()).await? == Presence::Away {
        if !made.told {
            wait_for_disk(daemon, &left.0, &made);
        }
        return Ok(());
    }
    let of = left.0.clone();
    let root = left.0.parent().unwrap_or(&left.0);
    let looked = made.looked.ok_or("it was not looked at")?;
    let objects = objects_of(&of, &made.repositories);
    let put = git::held::read_in(root, Class::Work, move || {
        if let Some(mounted) = crate::workspaces::mounted(&of)? {
            return Ok(Some(mounted));
        }
        if let Some(put) = crate::workspaces::written_since(&of, looked.at, &objects)? {
            return Ok(Some(put));
        }
        let mut names = BTreeSet::new();
        names_in(&of, &of, &objects, &mut names)?;
        if let Some(put) = names.difference(&looked.names).next() {
            return Ok(Some(of.join(put)));
        }
        for objects in &objects {
            if let Some(put) = no_object(objects)? {
                return Ok(Some(put));
            }
        }
        match std::fs::remove_dir_all(&of) {
            Err(error) if error.kind() != std::io::ErrorKind::NotFound => {
                Err(format!("{}: {error}", of.display()))
            }
            _ => Ok(None),
        }
    })
    .await??;
    forget_left(daemon, &left.0);
    if let Some(put) = put {
        let found = inside(&left.0, &put.display().to_string());
        say_kept(daemon, &made.project, &left.0, &found);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_remote_is_the_same_place_however_it_is_written() {
        let place = "github.com/acme/ledgerly";
        for url in [
            "https://github.com/acme/ledgerly.git",
            "https://user:token@GitHub.com/acme/ledgerly/",
            "git@github.com:acme/ledgerly.git",
            "ssh://git@github.com:22/acme/ledgerly",
            "https://github.com/Acme/Ledgerly.git",
        ] {
            assert_eq!(same_place(url), place, "{url}");
        }
        assert_ne!(same_place("/srv/Acme/app"), same_place("/srv/acme/app"));
        assert_ne!(same_place("git@github.com:acme/other.git"), place);
    }

    #[test]
    fn a_file_is_laid_through_no_link_never_over_one_and_for_the_user_alone() {
        use std::os::unix::fs::PermissionsExt as _;
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("app");
        let outside = dir.path().join("outside");
        std::fs::create_dir_all(&root).unwrap();
        std::fs::create_dir_all(&outside).unwrap();
        let root = std::fs::canonicalize(&root).unwrap();
        std::os::unix::fs::symlink(&outside, root.join("conf")).unwrap();
        std::os::unix::fs::symlink(outside.join("planted"), root.join("planted")).unwrap();
        std::fs::write(root.join(".env"), "mine").unwrap();

        // Through a linked folder: refused before any folder is made outside.
        assert!(write_new(&root, "conf/a/b/x", "theirs").is_err());
        assert!(!outside.join("a").exists());
        // A link where the file goes, and a file there already: neither is written through.
        assert!(write_new(&root, "planted", "theirs").is_err());
        assert!(!outside.join("planted").exists());
        assert!(write_new(&root, ".env", "theirs").is_err());
        assert_eq!(std::fs::read_to_string(root.join(".env")).unwrap(), "mine");

        write_new(&root, "deep/er/.env", "theirs").unwrap();
        let laid = root.join("deep/er/.env");
        assert_eq!(std::fs::read_to_string(&laid).unwrap(), "theirs");
        let mode = std::fs::metadata(&laid).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600, "{mode:o}");
    }

    #[test]
    fn a_file_the_vault_laid_and_the_user_changed_since_is_theirs() {
        let dir = tempfile::tempdir().unwrap();
        let root = std::fs::canonicalize(dir.path()).unwrap();
        let laid = BTreeMap::from([(
            "conf/.env".to_owned(),
            write_new(&root, "conf/.env", "A=1\n").unwrap(),
        )]);
        let look = || repositories_in(&root, Path::new(""), (&[], &laid), &mut Vec::new());
        assert_eq!(look(), Ok(()));

        // The clock that dates files moves by steps of a few milliseconds.
        std::thread::sleep(std::time::Duration::from_millis(50));
        std::fs::write(root.join("conf/.env"), "A=2\n").unwrap();

        let theirs = root.join("conf/.env").display().to_string();
        assert_eq!(look(), Err(Doubt::Found(theirs)));
    }

    #[test]
    fn what_git_does_not_name_as_an_object_is_no_object() {
        let dir = tempfile::tempdir().unwrap();
        let git = |args: &[&str]| {
            let ran = std::process::Command::new("git")
                .args(["-c", "user.name=T", "-c", "user.email=t@example.com"])
                .args(args)
                .current_dir(dir.path())
                .output()
                .unwrap();
            assert!(ran.status.success(), "{ran:?}");
        };
        git(&["init", "--quiet"]);
        git(&["commit", "--quiet", "--allow-empty", "-m", "one"]);
        git(&["repack", "--quiet", "-a", "-d"]);
        git(&["update-server-info"]);
        git(&["commit", "--quiet", "--allow-empty", "-m", "two"]);
        let objects = dir.path().join(".git/objects");
        assert_eq!(no_object(&objects), Ok(None));

        std::fs::create_dir(objects.join("tmp_objdir-incoming-1")).unwrap();
        std::fs::write(objects.join("maintenance.lock"), "").unwrap();
        assert_eq!(no_object(&objects), Ok(None));
        for theirs in ["notes.txt", "tmp_notes", "pack/notes.txt", "info/notes.txt"] {
            let theirs = objects.join(theirs);
            std::fs::write(&theirs, "").unwrap();
            assert_eq!(no_object(&objects), Ok(Some(theirs.clone())));
            std::fs::remove_file(theirs).unwrap();
        }
    }
}
