//! Where an agent works, and how the paths it names are resolved and contained
//! (`docs/tools.md`, `docs/reference/hemera.md` §3 "Path resolution").
//!
//! A path is resolved on the disk, links and `..` followed in the order the kernel follows them (at
//! most 40 links), and contained by its segments: `..notes` is a name inside, `../x` a step out.
//! `src/cfg/../x` is where `src/cfg` leads, then up: never `src/x` when `src/cfg` is a link.

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::os::fd::AsFd as _;
use std::os::unix::ffi::OsStringExt;
use std::path::{Component, Path, PathBuf};
use std::time::Duration;

use flottille_core::secrets;
use rustix::fs::{AtFlags, FileType, Mode};
use rustix::io::Errno;

use crate::nofollow;

/// Links followed at most, resolving one path: Linux follows 40.
const LINKS_MAX: usize = 40;

/// The longest name of one part of a path Linux takes; a longer one is not there.
const NAME_MAX: usize = 255;

/// How long a place is waited for by what is answered at once ([`Place::at_once`]).
const AT_ONCE: Duration = Duration::from_secs(1);

/// What a process's folder in `/proc` holds that leads elsewhere: its root, its working folder,
/// its open files, its program, its mapped files.
pub const LEADS_ELSEWHERE: [&str; 5] = ["root", "cwd", "fd", "exe", "map_files"];

/// The open files of whoever looks, by their number: the daemon's own here. A link into `/proc` on
/// Linux, a folder on macOS, and what is in it leads elsewhere as much.
pub const OWN_FILES: &str = "/dev/fd";

/// Why a path could not be followed to where it leads.
#[derive(Clone, Debug, PartialEq)]
pub enum Unfollowed {
    /// It goes through a process's folder in `/proc` that leads elsewhere (`LEADS_ELSEWHERE`),
    /// under whatever name it was reached.
    Through(PathBuf),
    /// The disk finds it by a number, or by a name that is not its own for a reason the gate does not
    /// know (macOS): it may be any file, a login or a startup file.
    Misnamed,
    /// The disk would not let it be followed: more than `LINKS_MAX` links, a folder it may not
    /// look into.
    Failed(String),
    /// It names what the kernel could never make, a name too long or a part below a file, then
    /// goes up out of it: a malformed path, which the kernel refuses too, and whose later parts
    /// the gate cannot follow.
    UpFromMissing,
}

impl std::fmt::Display for Unfollowed {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        match self {
            Unfollowed::Through(process) => write!(
                f,
                "goes through {}, which leads anywhere on the disk",
                process.display()
            ),
            Unfollowed::Misnamed => {
                f.write_str("is found on the disk under another name, which may be any file's")
            }
            Unfollowed::Failed(why) => write!(f, "could not be followed on the disk ({why})"),
            Unfollowed::UpFromMissing => {
                f.write_str("names a folder that does not exist and then goes up out of it")
            }
        }
    }
}

/// The place of an agent: its folder, the project's repositories in it, and what a command run
/// there is given.
#[derive(Clone, Debug)]
pub struct Place {
    pub project: String,
    /// The workspace's name; `None` for the project folder itself (`main`).
    pub workspace: Option<String>,
    /// The agent's folder, absolute.
    pub root: PathBuf,
    /// Each repository: its path in the project, its folder here.
    pub repositories: Vec<(String, PathBuf)>,
    /// The workspace's branch, empty in the project folder.
    pub branch: String,
    /// The variables of a command run here, templates: the workspace's, frozen when it was made,
    /// or the project's in its folder.
    pub variables: BTreeMap<String, String>,
    pub home: Option<PathBuf>,
}

/// Where a tool takes a folder, which an agent that gave one as `repository` is told.
#[derive(Clone, Copy)]
pub enum Folder {
    /// The `path` of the file tools.
    Path,
    /// `search` has no `path`: a glob keeps it to a folder.
    Glob,
    /// `run` has no folder: the program takes it.
    Line,
    /// A task's declared repository: nothing to give instead.
    Task,
}

impl Folder {
    /// The end of a refusal: what to give instead of `folder` as a repository.
    fn give(self, folder: &str) -> String {
        match self {
            Folder::Path => format!(": give `path: \"{folder}\"`"),
            Folder::Glob => format!(": give `glob: \"{folder}/**\"`"),
            Folder::Line => {
                ": give the folder in the command line, as an argument of the program".into()
            }
            Folder::Task => String::new(),
        }
    }
}

/// A repository's path as a refusal lists it: `.` is the project folder itself.
fn listed_repository(path: &str) -> String {
    match path {
        "." => "`.` (the project folder itself)".into(),
        path => path.to_owned(),
    }
}

/// A path an agent named, resolved.
#[derive(Clone, Debug, PartialEq)]
pub struct Resolved {
    /// As the place shows it: relative to its folder when inside, `~/…` or absolute when not.
    pub shown: String,
    /// Absolute: the real path, every link and `..` followed, which the tools open; the path as
    /// written when it cannot be followed (`unfollowed`).
    pub path: PathBuf,
    pub inside: bool,
    /// Absolute, as written: `.` and `..` taken on the text. Checked by its names too.
    pub written: PathBuf,
    /// Why where the path leads is not known.
    pub unfollowed: Option<Unfollowed>,
    /// It names a folder that does not exist, then goes up out of it: `path` is where it leads
    /// once a program makes that folder (`install -D`), which the kernel alone would refuse.
    pub up_from_missing: bool,
}

impl Resolved {
    /// A path known to be inside, already real.
    pub fn real_inside(shown: String, path: PathBuf) -> Resolved {
        Resolved {
            shown,
            written: path.clone(),
            path,
            inside: true,
            unfollowed: None,
            up_from_missing: false,
        }
    }
}

impl Place {
    /// The project folder itself (`main`), whose folder is `root`: its repositories where they
    /// are, the project's variables.
    pub fn main(project: &flottille_core::project::Project, root: PathBuf) -> Place {
        Place {
            project: project.name.clone(),
            workspace: None,
            root,
            repositories: project
                .repositories
                .iter()
                .map(|r| {
                    let folder = match r.path.as_str() {
                        "." => project.folder.clone(),
                        path => project.folder.join(path),
                    };
                    (r.path.clone(), folder)
                })
                .collect(),
            branch: String::new(),
            variables: project.variables.clone(),
            home: std::env::var_os("HOME").map(Into::into),
        }
    }

    /// A workspace, whose folder is `root`: its repositories' worktrees, its branch and its
    /// variables, frozen when it was made.
    pub fn of_workspace(workspace: &flottille_core::workspace::Workspace, root: PathBuf) -> Place {
        Place {
            project: workspace.project.clone(),
            workspace: Some(workspace.name.clone()),
            root,
            repositories: workspace
                .repositories
                .iter()
                .map(|r| (r.path.clone(), workspace.folder_of(&r.path)))
                .collect(),
            branch: workspace.branch.clone(),
            variables: workspace.variables.clone(),
            home: std::env::var_os("HOME").map(Into::into),
        }
    }

    /// Where relative paths start: the repository's folder, or the place's.
    pub fn base(&self, repository: Option<&str>) -> Result<(&str, &Path), String> {
        self.base_for(repository, Folder::Path)
    }

    /// `base`, for a tool that takes a folder as `field` says.
    pub fn base_for(
        &self,
        repository: Option<&str>,
        field: Folder,
    ) -> Result<(&str, &Path), String> {
        self.known_base(repository)
            .ok_or_else(|| self.not_a_repository(repository.unwrap_or_default(), field))
    }

    /// [`Place::base_for`] without its refusal, which looks at the disk: nothing is read here.
    pub fn known_base(&self, repository: Option<&str>) -> Option<(&str, &Path)> {
        let Some(asked) = repository else {
            return Some((".", &self.root));
        };
        self.repositories
            .iter()
            .find(|(path, _)| path == asked)
            .map(|(path, folder)| (path.as_str(), folder.as_path()))
    }

    /// The refusal of a `repository` that is none: a folder of one, with the field that takes a
    /// folder, or only unknown, with the repositories said by name.
    fn not_a_repository(&self, asked: &str, field: Folder) -> String {
        // An agent takes a folder of a monorepo for a repository: the most specific one holding it.
        let inside = (Path::new(asked)
            .components()
            .all(|part| matches!(part, Component::Normal(_)))
            && self.root.join(asked).is_dir())
        .then(|| {
            self.repositories
                .iter()
                .filter(|(path, _)| path == "." || Path::new(asked).starts_with(path))
                .max_by_key(|(path, _)| path.len())
        })
        .flatten();
        if let Some((path, _)) = inside {
            return format!(
                "refused: {asked} is a folder of the repository {}, not a repository{}",
                if path == "." {
                    listed_repository(path)
                } else {
                    format!("`{path}`")
                },
                field.give(asked)
            );
        }
        let names: Vec<String> = self
            .repositories
            .iter()
            .map(|(path, _)| listed_repository(path))
            .collect();
        format!(
            "refused: the project has no repository {asked}: it has {}",
            names.join(", ")
        )
    }

    /// `named`, relative to `base` unless absolute or starting with `~`.
    pub fn resolve(&self, base: &Path, named: &str) -> Resolved {
        let expanded = match (named.strip_prefix('~'), &self.home) {
            (Some(rest), Some(home)) if rest.is_empty() || rest.starts_with('/') => {
                home.join(rest.trim_start_matches('/'))
            }
            _ => PathBuf::from(named),
        };
        self.at(&base.join(expanded))
    }

    /// An absolute path, resolved.
    pub fn at(&self, joined: &Path) -> Resolved {
        let written = lexical(joined);
        let real_root =
            flottille_system::files::canonical(&self.root).unwrap_or_else(|_| self.root.clone());
        let unfollowed = |why: Unfollowed| Resolved {
            shown: self.shown_outside(&written),
            path: written.clone(),
            inside: false,
            written: written.clone(),
            unfollowed: Some(why),
            up_from_missing: false,
        };
        match follow(joined) {
            Ok(Followed {
                through: Some(process),
                up_from_missing,
                ..
            }) => Resolved {
                up_from_missing,
                ..unfollowed(Unfollowed::Through(process))
            },
            Ok(Followed {
                path: real,
                up_from_missing,
                ..
            }) => match real.strip_prefix(&real_root) {
                Ok(relative) => Resolved {
                    shown: shown_inside(relative),
                    path: real.clone(),
                    inside: true,
                    written,
                    unfollowed: None,
                    up_from_missing,
                },
                // A link that leads out: outside, and shown where it leads.
                Err(_) => Resolved {
                    shown: self.shown_outside(&real),
                    path: real,
                    inside: false,
                    written,
                    unfollowed: None,
                    up_from_missing,
                },
            },
            // Anything that cannot be resolved is neither inside nor known.
            Err(why) => unfollowed(why),
        }
    }

    /// A path outside the place, with the home folder as `~`.
    fn shown_outside(&self, path: &Path) -> String {
        let homes = self
            .home
            .iter()
            .flat_map(|home| [Some(home.clone()), std::fs::canonicalize(home).ok()])
            .flatten();
        for home in homes {
            match path.strip_prefix(&home) {
                Ok(rest) if rest.as_os_str().is_empty() => return "~".into(),
                Ok(rest) => return format!("~/{}", rest.display()),
                Err(_) => {}
            }
        }
        path.display().to_string()
    }

    /// The values of the files holding secrets (`.env`, `.env.*`) at the top of the place and of
    /// each of its repositories: masked out of what Flottille keeps or shows of a call.
    pub fn secret_values(&self) -> Vec<String> {
        secrets_in(&self.tops(), |file| Ok(std::fs::read_to_string(file).ok())).unwrap_or_default()
    }

    /// [`Place::secret_values`], for a thread aside: an error when one of the files is a pipe that
    /// nobody writes, which is not waited for as long as its folder.
    pub fn read_secrets(&self) -> Result<Vec<String>, String> {
        read_secrets_of(&self.tops())
    }

    /// [`Place::read_secrets`], off the runtime's thread.
    pub async fn secrets(&self) -> Result<Vec<String>, String> {
        self.aside(Place::read_secrets).await?
    }

    /// [`Place::secrets`], never taking what cannot be read for no secret: an error too when a folder
    /// of the place is gone, when one that holds a repository is empty, as a disk that went leaves
    /// it, or when a read fails. What the user's rights refuse holds none: its agents, which have the
    /// same, had nothing from it either.
    pub async fn secrets_there(&self) -> Result<Vec<String>, String> {
        self.aside(Place::read_secrets_there).await?
    }

    /// `read` ([`Place::secrets`] or [`Place::secrets_there`]) for what is answered at once: an error
    /// too when it takes longer than [`AT_ONCE`]. It goes on all the same, as its end alone says
    /// whether the folder is silent.
    pub async fn at_once<F>(&self, read: impl FnOnce(Place) -> F) -> Result<Vec<String>, String>
    where
        F: Future<Output = Result<Vec<String>, String>> + Send + 'static,
    {
        let reading = tokio::spawn(read(self.clone()));
        match tokio::time::timeout(AT_ONCE, reading).await {
            Ok(read) => read.map_err(|error| error.to_string())?,
            Err(_) => Err(format!("{} has not answered yet", self.root.display())),
        }
    }

    fn read_secrets_there(&self) -> Result<Vec<String>, String> {
        let empty = |folder: &Path| {
            format!(
                "{} is empty, though it holds a repository: is it on a disk that is gone?",
                folder.display()
            )
        };
        let failed = |path: &Path, error| format!("{} cannot be read: {error}", path.display());
        let mut found = names_in(&self.root).map_err(|error| failed(&self.root, error))?;
        if found.is_empty() {
            // One that never held anything has no secret.
            return match self.repositories.is_empty() {
                true => Ok(Vec::new()),
                false => Err(empty(&self.root)),
            };
        }
        for (_, folder) in &self.repositories {
            if *folder == self.root || never_cloned(folder) {
                continue;
            }
            let held = match names_in(folder) {
                Err(error) if error.kind() == std::io::ErrorKind::PermissionDenied => continue,
                held => held.map_err(|error| failed(folder, error))?,
            };
            if held.is_empty() {
                return Err(empty(folder));
            }
            found.extend(held);
        }
        let mut values = Vec::new();
        for file in found {
            let named = file.file_name().and_then(|name| name.to_str());
            if named.is_some_and(secrets::secret_file)
                && let Some(text) = text_there(&file)?
            {
                values.extend(secrets::file_values(&text));
            }
        }
        Ok(values)
    }

    /// The folders whose secret files are read: the place's and each of its repositories'.
    pub fn tops(&self) -> Vec<PathBuf> {
        let mut folders = vec![self.root.clone()];
        folders.extend(self.repositories.iter().map(|(_, folder)| folder.clone()));
        folders.dedup();
        folders
    }

    /// `read`, which asks the place's folder, off the runtime's thread: an error when it does not
    /// answer. What it read is checked again before it is used where a session may have moved.
    pub async fn aside<T: Send + 'static>(
        &self,
        read: impl FnOnce(&Place) -> T + Send + 'static,
    ) -> Result<T, String> {
        let of = self.clone();
        crate::git::held::read_in(&self.root, crate::git::Class::Read, move || read(&of)).await
    }

    /// How a path inside the place is shown.
    pub fn shown(&self, path: &Path) -> String {
        let real_root =
            flottille_system::files::canonical(&self.root).unwrap_or_else(|_| self.root.clone());
        match path.strip_prefix(&real_root) {
            Ok(relative) => shown_inside(relative),
            Err(_) => self.shown_outside(path),
        }
    }
}

/// What the folder holds: an error when it cannot be read, or is not there.
fn names_in(folder: &Path) -> std::io::Result<Vec<PathBuf>> {
    std::fs::read_dir(folder)?
        .map(|entry| entry.map(|entry| entry.path()))
        .collect()
}

/// Whether nothing is at `path`, not even a link that leads nowhere.
fn is_nowhere(path: &Path) -> bool {
    std::fs::symlink_metadata(path).is_err_and(|error| error.kind() == std::io::ErrorKind::NotFound)
}

/// Whether a repository of the project is not on this machine: its folder is not there, though the
/// one that would hold it is.
fn never_cloned(folder: &Path) -> bool {
    is_nowhere(folder) && folder.parent().is_some_and(Path::is_dir)
}

/// The text of the secret file at `path`; none when it is a folder, is there no more, leads nowhere or
/// is refused by its rights: a project may keep one so for good, and its agents read nothing of it
/// either. Any other failure is an error.
fn text_there(path: &Path) -> Result<Option<String>, String> {
    use std::io::ErrorKind;
    use std::os::unix::fs::FileTypeExt as _;
    let read = match std::fs::metadata(path) {
        Ok(meta) if meta.is_dir() => return Ok(None),
        Ok(meta) if meta.file_type().is_fifo() => {
            return crate::git::held::text_of(path, crate::git::held::pipe_wait());
        }
        Ok(_) => std::fs::read(path),
        Err(error) => Err(error),
    };
    match read {
        Ok(bytes) => Ok(Some(String::from_utf8_lossy(&bytes).into_owned())),
        Err(error)
            if matches!(
                error.kind(),
                ErrorKind::NotFound | ErrorKind::PermissionDenied
            ) =>
        {
            Ok(None)
        }
        Err(error) => Err(format!("{} cannot be read: {error}", path.display())),
    }
}

/// The values of the secret files at the top of `folders`, read on a thread aside
/// ([`Place::read_secrets`]).
pub fn read_secrets_of(folders: &[PathBuf]) -> Result<Vec<String>, String> {
    use crate::git::held::{pipe_wait, text_of};
    secrets_in(folders, |file| text_of(file, pipe_wait()))
}

fn secrets_in(
    folders: &[PathBuf],
    text: impl Fn(&Path) -> Result<Option<String>, String>,
) -> Result<Vec<String>, String> {
    let mut values = Vec::new();
    for folder in folders {
        for entry in std::fs::read_dir(folder).into_iter().flatten().flatten() {
            if entry.file_name().to_str().is_some_and(secrets::secret_file)
                && let Some(text) = text(&entry.path())?
            {
                values.extend(secrets::file_values(&text));
            }
        }
    }
    Ok(values)
}

fn shown_inside(relative: &Path) -> String {
    if relative.as_os_str().is_empty() {
        ".".into()
    } else {
        relative.display().to_string()
    }
}

/// The path with `.` dropped and each `..` taking the segment before it, without the disk.
pub(crate) fn lexical(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            other => out.push(other),
        }
    }
    out
}

/// A path followed on the disk.
pub struct Followed {
    /// The real path; below a process's folder in `/proc`, as written from there.
    pub path: PathBuf,
    /// The first of a process's folders in `/proc` that leads elsewhere (`LEADS_ELSEWHERE`) the
    /// path went through, under whatever name it was reached (`/dev/fd`, a link).
    pub through: Option<PathBuf>,
    /// It went up out of a folder that does not exist (`Resolved::up_from_missing`).
    pub up_from_missing: bool,
}

/// The real path, every link followed (at most `LINKS_MAX`); a missing part and what follows it
/// are taken as written, so a file about to be made resolves to its real folder and its name. A
/// dangling link resolves to its target.
pub fn real_path(path: &Path) -> std::io::Result<PathBuf> {
    follow(path)
        .map(|followed| followed.path)
        .map_err(|why| std::io::Error::other(why.to_string()))
}

/// `real_path`, saying which process's folder in `/proc` it went through. Below `/proc`, links
/// are not followed: `/proc/self` is the reader's own, which is not Flottille's, and what a
/// process's folder leads to is its own; a `..` there is where such a link leads, so the path
/// goes through it. A missing part and its `..` cancel out, as when a program makes that folder
/// first (`install -D`): the walk goes on from the folder before it, on the disk. A `..` after a
/// part the kernel could never make (too long a name, below a file) is refused, since nothing
/// after it can be followed.
///
/// Each part is looked at in the folder opened before it, as the kernel walks: the whole path,
/// links expanded, may be longer than it takes in one name.
pub fn follow(path: &Path) -> Result<Followed, Unfollowed> {
    let failed = |error: Errno| Unfollowed::Failed(std::io::Error::from(error).to_string());
    let mut pending: Vec<PathBuf> = path
        .components()
        .rev()
        .map(|c| PathBuf::from(c.as_os_str()))
        .collect();
    let mut real = PathBuf::from("/");
    // The open folders of `real`, `/` first; `file` when its last part is not a folder.
    let root = rustix::fs::open("/", nofollow::THROUGH, Mode::empty()).map_err(failed)?;
    let mut folders = vec![root];
    let mut file = false;
    let mut links = 0;
    // The missing parts at the end of `real`, which have no open folder; `unmade` when one of
    // them could never be made.
    let mut missing = 0;
    let mut unmade = false;
    let mut up_from_missing = false;
    let mut through = None;
    while let Some(part) = pending.pop() {
        match part.components().next() {
            Some(Component::RootDir) => {
                real = PathBuf::from("/");
                folders.truncate(1);
                file = false;
                missing = 0;
                unmade = false;
                continue;
            }
            Some(Component::CurDir) | None => continue,
            Some(Component::ParentDir) if unmade => return Err(Unfollowed::UpFromMissing),
            Some(Component::ParentDir) if missing > 0 => {
                missing -= 1;
                up_from_missing = true;
                real.pop();
                continue;
            }
            Some(Component::ParentDir)
                if leads_elsewhere(&real)
                    || real.starts_with("/proc") && real != Path::new("/proc") =>
            {
                let process = through.unwrap_or_else(|| real.clone());
                return Ok(Followed {
                    path: real,
                    through: Some(process),
                    up_from_missing,
                });
            }
            Some(Component::ParentDir) => {
                if file {
                    file = false;
                } else if folders.len() > 1 {
                    folders.pop();
                }
                real.pop();
                real = one_path(&folders).unwrap_or(real);
                continue;
            }
            _ => {}
        }
        let next = real.join(&part);
        if missing == 0 && (real.starts_with("/proc") || real.starts_with(OWN_FILES)) {
            real = next;
            if through.is_none() && leads_elsewhere(&real) {
                through = Some(real.clone());
            }
            continue;
        }
        if flottille_system::files::by_number(&next) {
            return Err(Unfollowed::Misnamed);
        }
        let name = part.as_os_str();
        if file || name.len() > NAME_MAX {
            missing += 1;
            unmade = true;
            real = next;
            continue;
        }
        if missing > 0 {
            missing += 1;
            real = next;
            continue;
        }
        let folder = folders.last().expect("`/` is never left");
        match rustix::fs::statat(folder, name, AtFlags::SYMLINK_NOFOLLOW) {
            Ok(stat) => match FileType::from_raw_mode(stat.st_mode) {
                FileType::Symlink => {
                    links += 1;
                    if links > LINKS_MAX {
                        return Err(Unfollowed::Failed(format!("more than {LINKS_MAX} links")));
                    }
                    let target =
                        rustix::fs::readlinkat(folder, name, Vec::new()).map_err(failed)?;
                    let target = PathBuf::from(OsString::from_vec(target.into_bytes()));
                    pending.extend(
                        target
                            .components()
                            .rev()
                            .map(|c| PathBuf::from(c.as_os_str())),
                    );
                }
                FileType::Directory => {
                    let opened = rustix::fs::openat(folder, name, nofollow::THROUGH, Mode::empty())
                        .map_err(failed)?;
                    folders.push(opened);
                    real = one_path(&folders).unwrap_or(next);
                }
                _ if !flottille_system::files::is_named(folder.as_fd(), name) => {
                    return Err(Unfollowed::Misnamed);
                }
                _ => {
                    file = true;
                    real = next;
                }
            },
            Err(Errno::NOENT) => {
                missing = 1;
                real = next;
            }
            Err(error) => return Err(failed(error)),
        }
    }
    Ok(Followed {
        path: real,
        through,
        up_from_missing,
    })
}

/// The one path of the last of `folders`, on a system where a folder has several.
fn one_path(folders: &[std::os::fd::OwnedFd]) -> Option<PathBuf> {
    flottille_system::files::one_path(folders.last()?.as_fd())
}

/// Whether a path is a process's folder in `/proc` that leads elsewhere, or below one, or an open
/// file of this process ([`OWN_FILES`]).
fn leads_elsewhere(path: &Path) -> bool {
    if path.starts_with(OWN_FILES) && path != Path::new(OWN_FILES) {
        return true;
    }
    let Ok(rest) = path.strip_prefix("/proc") else {
        return false;
    };
    rest.components()
        .skip(1)
        .any(|part| LEADS_ELSEWHERE.contains(&part.as_os_str().to_string_lossy().as_ref()))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The files whose requests read the user's folders off the runtime's thread
    /// (`docs/reference/daemon.md`), each with the functions of it that read them all the same:
    /// played aside (`Place::aside`, `git::held::read_in`), masking with what was read as the call
    /// arrived (`mcp::secrets_of`), or of Flottille's own files and `/proc`. It reads these files' text alone: a read
    /// made by a function of another file they call is not seen, nor what waits after a decision.
    const OFF_THE_THREAD: [(&str, &str, &[&str]); 22] = [
        (
            "mcp.rs",
            include_str!("mcp.rs"),
            &[
                "of",
                "masked_cut",
                "secrets_of",
                "judged_off",
                "as_the_gate",
                "with_services",
                "remote_refs",
                "performed",
            ],
        ),
        ("judge.rs", include_str!("judge.rs"), &["own"]),
        ("read_commands.rs", include_str!("read_commands.rs"), &[]),
        ("project_rules.rs", include_str!("project_rules.rs"), &[]),
        (
            "agents.rs",
            include_str!("agents.rs"),
            &["ready", "start_time"],
        ),
        (
            "bots.rs",
            include_str!("bots.rs"),
            &["create_tool", "real", "sessions"],
        ),
        ("approvals.rs", include_str!("approvals.rs"), &["ask"]),
        (
            "runs.rs",
            include_str!("runs.rs"),
            &[
                "entered",
                "is_program",
                "look_at_block",
                "not_runnable",
                "placed",
                "request_of",
                "restart",
                "run_for_user",
                "service_start",
                "start_user_line",
            ],
        ),
        ("run_methods.rs", include_str!("run_methods.rs"), &[]),
        (
            "services.rs",
            include_str!("services.rs"),
            &["load", "named", "reaches", "rewrite"],
        ),
        ("tasks.rs", include_str!("tasks.rs"), &[]),
        ("routines.rs", include_str!("routines.rs"), &[]),
        ("launches.rs", include_str!("launches.rs"), &[]),
        ("late_words.rs", include_str!("late_words.rs"), &[]),
        (
            "sign_in.rs",
            include_str!("sign_in.rs"),
            &[
                "file_there",
                "line",
                "runs",
                "said_by",
                "status",
                "unread_row",
            ],
        ),
        (
            "travel.rs",
            include_str!("travel.rs"),
            &[
                "folders_inside",
                "free_name",
                "offered",
                "playing_held_receive",
                "playing_slow_receive",
                "received_before",
            ],
        ),
        ("bot_tasks.rs", include_str!("bot_tasks.rs"), &["tool"]),
        ("events.rs", include_str!("routines/events.rs"), &[]),
        ("routine_tool.rs", include_str!("routine_tool.rs"), &[]),
        ("session_read.rs", include_str!("session_read.rs"), &[]),
        ("subscriptions.rs", include_str!("subscriptions.rs"), &[]),
        (
            "show.rs",
            include_str!("show.rs"),
            &[
                "found",
                "masked_whole",
                "message_roots",
                "of_place",
                "path_of",
                "picture_of",
                "read_chunk",
                "secrets_around",
                "serve_attached",
                "serve_file",
                "show",
            ],
        ),
    ];

    /// Whether the line calls `masked` of `mcp`, by any path: not a method, nor another function
    /// whose name ends so.
    fn masks(line: &str) -> bool {
        line.match_indices("masked(").any(|(at, _)| {
            let before = &line[..at];
            !before.ends_with(['_', '.']) && !before.ends_with("fn ")
        })
    }

    #[test]
    fn the_families_off_the_thread_read_no_folder_on_it() {
        const READS: [&str; 15] = [
            ".secret_values()",
            "read_secrets",
            "masked_whole(",
            "masked_cut(",
            "record_of(",
            ".is_dir()",
            ".exists()",
            "metadata(",
            "canonicalize(",
            ".resolve(",
            "base_for(",
            "project_files(",
            "of.at(",
            "read_dir(",
            "read_to_string(",
        ];
        for (file, source, aside) in OFF_THE_THREAD {
            let mut function = "";
            let lines = source
                .lines()
                .take_while(|line| !line.ends_with("mod tests {"));
            for line in lines.filter(|line| !line.trim_start().starts_with("//")) {
                if let Some((_, named)) = line.split_once("fn ")
                    && let Some((name, _)) = named.split_once(['(', '<'])
                {
                    function = name;
                }
                assert!(
                    !(masks(line) || READS.iter().any(|read| line.contains(read)))
                        || aside.contains(&function),
                    "{file}: `{function}` reads a folder of the user's, which may never answer: \
                     play it aside (`Place::aside`), check again what it found, then name it \
                     here:\n{line}"
                );
            }
        }
    }

    fn place(root: &Path) -> Place {
        Place {
            project: "app".into(),
            workspace: None,
            root: root.to_owned(),
            repositories: vec![
                (".".into(), root.to_owned()),
                ("api".into(), root.join("api")),
            ],
            branch: String::new(),
            variables: BTreeMap::new(),
            home: root.parent().map(Path::to_owned),
        }
    }

    #[test]
    fn what_cannot_be_read_is_never_taken_for_no_secret() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("app");
        let mut place = place(&root);
        let read = |place: &Place| place.read_secrets_there();
        assert!(read(&place).is_err(), "a folder that is gone");
        std::fs::create_dir(&root).unwrap();
        assert!(read(&place).is_err(), "a repository's folder left empty");
        std::fs::write(root.join(".env"), "KEY=invented-value\n").unwrap();
        // `api` is not on this machine: it holds nothing back.
        assert_eq!(read(&place).unwrap(), ["invented-value"]);
        std::fs::create_dir(root.join("api")).unwrap();
        assert!(read(&place).is_err(), "another repository left empty");
        // A folder of that name holds no secret of a file.
        std::fs::create_dir(root.join("api/.env")).unwrap();
        assert_eq!(read(&place).unwrap(), ["invented-value"]);
        // Nor does a file that leads nowhere or that its rights refuse, nor a folder they refuse.
        std::os::unix::fs::symlink("nowhere", root.join("api/.env.local")).unwrap();
        assert_eq!(read(&place).unwrap(), ["invented-value"]);
        let refused = |path: &Path, mode: u32| {
            use std::os::unix::fs::PermissionsExt as _;
            std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)).unwrap();
        };
        let kept = root.join("api/.env.kept");
        std::fs::write(&kept, "KEY=never-read\n").unwrap();
        refused(&kept, 0o000);
        assert_eq!(read(&place).unwrap(), ["invented-value"]);
        refused(&kept, 0o600);
        assert_eq!(read(&place).unwrap().len(), 2);
        refused(&root.join("api"), 0o000);
        assert_eq!(read(&place).unwrap(), ["invented-value"]);
        refused(&root.join("api"), 0o700);
        // Any other failure is no answer.
        std::os::unix::fs::symlink(".env.loop", root.join("api/.env.loop")).unwrap();
        assert!(read(&place).is_err(), "a secret file whose read fails");

        // A project that never held anything has nothing to wait for.
        place.root = dir.path().join("empty");
        place.repositories.clear();
        std::fs::create_dir(&place.root).unwrap();
        assert!(read(&place).unwrap().is_empty());
    }

    #[test]
    fn a_name_starting_with_two_dots_is_inside_and_a_step_out_is_not() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("app");
        std::fs::create_dir(&root).unwrap();
        let place = place(&root);

        let notes = place.resolve(&root, "..notes");
        assert!(notes.inside);
        assert_eq!(notes.shown, "..notes");
        for path in ["../x", "a/../../x", "/etc/passwd", "~/x"] {
            assert!(!place.resolve(&root, path).inside, "{path}");
        }
        assert_eq!(place.resolve(&root, "~/x").shown, "~/x");
        assert_eq!(place.resolve(&root, ".").shown, ".");
        std::fs::create_dir(root.join("a")).unwrap();
        assert!(place.resolve(&root, "a/../b").inside);
        // Up out of a folder that is not there: where it leads once that folder is made.
        let up = place.resolve(&root, "m/n/../../b");
        assert!(up.up_from_missing && up.inside && up.unfollowed.is_none());
        assert_eq!(up.shown, "b");
        assert!(!place.resolve(&root, "a/../b").up_from_missing);
        // Below a file, or too long a name: it can never be made.
        std::fs::write(root.join("f"), "").unwrap();
        for path in ["f/x/../b".to_owned(), format!("{}/../b", "n".repeat(300))] {
            assert_eq!(
                place.resolve(&root, &path).unfollowed,
                Some(Unfollowed::UpFromMissing),
                "{path}"
            );
        }
    }

    #[test]
    fn links_are_followed_and_one_leading_out_is_outside() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("app");
        std::fs::create_dir_all(root.join("src")).unwrap();
        std::fs::write(dir.path().join("secret"), "s").unwrap();
        std::os::unix::fs::symlink(dir.path().join("secret"), root.join("out")).unwrap();
        std::os::unix::fs::symlink("src", root.join("alias")).unwrap();
        std::os::unix::fs::symlink("../gone", root.join("src/dangling")).unwrap();
        let place = place(&root);

        assert!(!place.resolve(&root, "out").inside);
        let alias = place.resolve(&root, "alias/new.rs");
        assert!(alias.inside);
        assert_eq!(alias.shown, "src/new.rs");
        let dangling = place.resolve(&root, "src/dangling");
        assert!(dangling.inside);
        assert_eq!(dangling.shown, "gone");
    }

    #[test]
    fn a_loop_of_links_is_outside() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("app");
        std::fs::create_dir(&root).unwrap();
        std::os::unix::fs::symlink("b", root.join("a")).unwrap();
        std::os::unix::fs::symlink("a", root.join("b")).unwrap();

        assert!(!place(&root).resolve(&root, "a").inside);
    }

    #[test]
    fn a_repository_is_one_of_the_project_s() {
        let dir = tempfile::tempdir().unwrap();
        let place = place(dir.path());

        assert_eq!(place.base(Some("api")).unwrap().1, dir.path().join("api"));
    }

    #[test]
    fn the_root_repository_is_named_as_the_project_folder() {
        let dir = tempfile::tempdir().unwrap();
        let place = place(dir.path());

        assert_eq!(
            place.base(Some("web")).unwrap_err(),
            "refused: the project has no repository web: it has `.` (the project folder itself), \
             api"
        );
    }

    #[test]
    fn a_folder_given_as_repository_is_refused_with_the_field_to_use() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("apps/front")).unwrap();
        std::fs::create_dir_all(dir.path().join("api/src")).unwrap();
        let place = place(dir.path());

        assert_eq!(
            place.base(Some("apps/front")).unwrap_err(),
            "refused: apps/front is a folder of the repository `.` (the project folder itself), \
             not a repository: give `path: \"apps/front\"`"
        );
        // The most specific repository is the one named.
        assert_eq!(
            place.base(Some("api/src")).unwrap_err(),
            "refused: api/src is a folder of the repository `api`, not a repository: give \
             `path: \"api/src\"`"
        );
        // A path that is no folder here, or that leaves the place, is only unknown.
        for asked in ["apps/missing", "../outside", "/etc"] {
            assert!(
                place.base(Some(asked)).unwrap_err().starts_with(&format!(
                    "refused: the project has no repository {asked}: it has"
                )),
                "{asked}"
            );
        }
    }

    #[test]
    fn a_place_with_one_repository_needs_no_repository_argument() {
        let dir = tempfile::tempdir().unwrap();
        let mut place = place(dir.path());
        place.repositories.truncate(1);

        assert_eq!(place.base(None).unwrap(), (".", dir.path()));
    }
}
