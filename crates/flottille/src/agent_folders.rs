//! The agent folders of a place (`.claude`, `.claude.json`, `.codex`, `.mcp.json`, wherever they
//! are in it) as they were before an agent's run, put back as they were after it. A line may write there
//! without naming a path in one (a patch applied, a branch checked out or merged, a stash popped,
//! a folder copied, an archive unpacked): the gate, which refuses every write of such a folder it
//! sees, cannot see those, so what the run changed there is undone once it ends and the run's
//! result says so (`docs/design.md` §7.1). A `node_modules` folder is not walked: what a package
//! publishes is not the repository's.

use std::collections::{BTreeMap, BTreeSet};
use std::ffi::{OsStr, OsString};
use std::io::{Read, Write};
use std::os::fd::{AsFd, BorrowedFd, OwnedFd};
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use rustix::fs::{AtFlags, FileType, Mode, OFlags};
use rustix::io::Errno;
use tokio::sync::watch;

use crate::gate::{AGENT_FOLDERS, AGENT_LOGINS};

/// The most entries of the place looked at: past it, the rest of the place is not, and the
/// result says so.
#[cfg(not(test))]
const ENTRIES_MAX: usize = 500_000;
#[cfg(test)]
const ENTRIES_MAX: usize = 200;

/// `ENTRIES_MAX`, or a daemon's tests' own (`FLOTTILLE_TEST_AGENT_FOLDER_ENTRIES`): a place past
/// the real one would take them minutes to make. A release build reads no variable: 0 there
/// would turn the guard off.
fn entries_max() -> usize {
    static MAX: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    *MAX.get_or_init(|| {
        #[cfg(debug_assertions)]
        if let Some(max) = std::env::var("FLOTTILLE_TEST_AGENT_FOLDER_ENTRIES")
            .ok()
            .and_then(|max| max.parse().ok())
        {
            return max;
        }
        ENTRIES_MAX
    })
}

/// The largest file of an agent folder kept to be put back: a larger one changed is said, not
/// put back.
const KEPT_MAX: u64 = 1 << 20;

/// The most bytes of a snapshot's files kept, all of them together: past it, a file changed is
/// said, not put back, as a larger one.
#[cfg(not(test))]
const KEPT_TOTAL: u64 = 64 << 20;
#[cfg(test)]
const KEPT_TOTAL: u64 = 4096;

// Called with an entry's path, relative to the place, between the check of what is on the way
// to it and what is done there: a test changes the place in between.
#[cfg(test)]
type Race = Option<Box<dyn FnMut(&Path)>>;
#[cfg(test)]
thread_local! {
    static RACE: std::cell::RefCell<Race> = std::cell::RefCell::new(None);
}

// The snapshots and put-backs a test holds, by the place's path (`.put-back` below it for a
// put-back): each waits for its sender, and fails when it is dropped.
#[cfg(test)]
static HELD: std::sync::Mutex<BTreeMap<PathBuf, std::sync::mpsc::Receiver<()>>> =
    std::sync::Mutex::new(BTreeMap::new());

fn held(at: &Path) {
    #[cfg(test)]
    {
        let release = HELD.lock().unwrap().remove(at);
        if release.is_some_and(|release| release.recv().is_err()) {
            panic!("held, then failed");
        }
    }
    let _ = at;
}

// Whether `keep` acts as if what it keeps were on another disk than the place.
#[cfg(test)]
thread_local! {
    static CROSS: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

#[cfg(test)]
fn crossed() -> bool {
    CROSS.with(std::cell::Cell::get)
}

#[cfg(not(test))]
fn crossed() -> bool {
    false
}

fn race(path: &Path) {
    #[cfg(test)]
    RACE.with(|race| {
        if let Some(race) = race.borrow_mut().as_mut() {
            race(path);
        }
    });
    let _ = path;
}

/// What an entry of an agent folder is.
#[derive(Clone, PartialEq)]
enum Kind {
    Folder,
    /// What tells a change: a file rewritten with the same size and time has a new `ctime`.
    File {
        len: u64,
        modified: (i64, i64),
        changed: (i64, i64),
        inode: u64,
        mode: u32,
    },
    Link(PathBuf),
    /// A pipe, a socket or a device: never opened, and never made again.
    Special,
}

/// The agent folders of a place before a run.
pub struct Snapshot {
    root: PathBuf,
    /// The home, whose own agent folders are left out when the place holds it: the user's, which
    /// their own agents write while the run goes on, and a login's place, never read.
    home: Option<PathBuf>,
    /// Where the put-back keeps what it removes, one folder per run: never looked at, when the
    /// place holds it (a project that is the home).
    kept: PathBuf,
    /// Relative to `root`.
    entries: BTreeMap<PathBuf, Kind>,
    /// Whether every entry of the place was looked at.
    complete: bool,
    /// The place and the folders of its repositories, relative to it: their agent folders are
    /// looked at first, however large the place.
    tops: Vec<PathBuf>,
    /// The tops whose agent folders were all looked at: what is found added in them after the
    /// run was added, even when the rest of the place could not all be looked at.
    whole: BTreeSet<PathBuf>,
    /// The content of each file, when it is not too large to keep.
    contents: BTreeMap<PathBuf, Vec<u8>>,
    /// The files written between the walk that noted them and the read of their content: none
    /// is kept.
    changed: BTreeSet<PathBuf>,
    /// The repositories whose folder is outside the place, reached through a link or not: their
    /// agent folders are not looked at, and the result says so.
    unreached: Vec<PathBuf>,
    /// A snapshot of a place inside it, taken in, could not be taken.
    missing: bool,
}

/// What `Snapshot::restore` found the run changed, relative to the place.
#[derive(Debug, Default, PartialEq)]
pub struct Restored {
    pub put_back: Vec<String>,
    /// Changed, but too large to have been kept, below a folder that is no longer a real one, or
    /// the disk refused to put it back.
    pub left: Vec<String>,
    /// Of `left`, those written while the agent folders were noted, before the run: how they
    /// were before it is not known, and they are moved to `kept`.
    pub changed: Vec<String>,
    /// Where what was removed or overwritten was moved, when there was any.
    pub kept: Option<PathBuf>,
    /// The place has more entries than are looked at: what is past them was not checked.
    pub unchecked: bool,
    /// The repositories of the place whose folder is outside it (reached through a link): their
    /// agent folders were not checked.
    pub unreached: Vec<String>,
    /// The agent folders could not be noted before the run (the snapshot failed): nothing it
    /// changed there is known, nor put back.
    pub missing: bool,
    /// Of a place `missing`, some agent folders were noted, and put back, changed or not: those
    /// of places inside it, or all but theirs.
    pub partly: bool,
}

impl Restored {
    /// Adds what the put-back of the place `at`, inside this one, did: its entries relative to
    /// this place, and the folder it kept them in, `at` left out.
    fn take_in(&mut self, at: &Path, inner: Restored) {
        let shown = |path: String| at.join(path).display().to_string();
        self.put_back.extend(inner.put_back.into_iter().map(shown));
        self.left.extend(inner.left.into_iter().map(shown));
        self.changed.extend(inner.changed.into_iter().map(shown));
        let kept = inner.kept.and_then(|kept| {
            kept.ancestors()
                .nth(at.components().count())
                .map(Path::to_owned)
        });
        self.kept = self.kept.take().or(kept);
        self.unchecked |= inner.unchecked;
        self.unreached.extend(inner.unreached);
        self.missing |= inner.missing;
        self.partly = true;
    }
}

impl Snapshot {
    /// The agent folders of `root`, the home's and `kept` left out.
    #[cfg(test)]
    pub fn take(root: &Path, home: Option<&Path>, kept: &Path) -> Snapshot {
        Snapshot::take_around(root, home, kept, &[], &[])
    }

    /// `take`, the agent folders right in each of `tops` (the place's repositories) looked at
    /// first, and for each folder of `inside` (relative to `root`), its snapshot as it was
    /// taken, not the disk: a run there may have changed it since.
    fn take_around(
        root: &Path,
        home: Option<&Path>,
        kept: &Path,
        tops: &[PathBuf],
        inside: &[(PathBuf, Arc<Snapshot>)],
    ) -> Snapshot {
        let root = real(root);
        held(&root);
        let home = home.map(real);
        let kept = match (kept.parent(), kept.file_name()) {
            (Some(parent), Some(name)) => real(parent).join(name),
            _ => kept.to_owned(),
        };
        let mut contents = BTreeMap::new();
        let skipped: Vec<&Path> = inside.iter().map(|(at, _)| at.as_path()).collect();
        let mut own_tops = vec![PathBuf::new()];
        let mut unreached = Vec::new();
        for top in tops {
            let Ok(relative) = real(top).strip_prefix(&root).map(Path::to_owned) else {
                unreached.push(top.to_owned());
                continue;
            };
            if !own_tops.contains(&relative)
                && !skipped.iter().any(|inner| relative.starts_with(inner))
            {
                own_tops.push(relative);
            }
        }
        let walked = walk(
            &root,
            home.as_deref(),
            &kept,
            &own_tops,
            &skipped,
            Some(&mut contents),
        );
        let (mut entries, mut complete, mut whole, mut changed) = (
            walked.entries,
            walked.complete,
            walked.whole,
            walked.changed,
        );
        let mut tops = own_tops;
        for (at, snapshot) in inside {
            tops.extend(snapshot.tops.iter().map(|top| at.join(top)));
            whole.extend(snapshot.whole.iter().map(|top| at.join(top)));
            entries.extend(
                snapshot
                    .entries
                    .iter()
                    .map(|(path, kind)| (at.join(path), kind.clone())),
            );
            contents.extend(
                snapshot
                    .contents
                    .iter()
                    .map(|(path, content)| (at.join(path), content.clone())),
            );
            changed.extend(snapshot.changed.iter().map(|path| at.join(path)));
            complete &= snapshot.complete;
            unreached.extend(snapshot.unreached.iter().cloned());
        }
        Snapshot {
            root,
            home,
            kept,
            entries,
            complete,
            tops,
            whole,
            contents,
            changed,
            unreached,
            missing: false,
        }
    }

    /// Puts back what changed in the agent folders since the snapshot: what was added is
    /// removed, what was changed or removed is written again. What is removed or overwritten is
    /// moved first to the folder `run` of the snapshot's `kept`, never lost.
    pub fn restore(&self, run: impl AsRef<Path>) -> Restored {
        held(&self.root.join(".put-back"));
        let kept = &self.kept.join(run);
        let walked = walk(
            &self.root,
            self.home.as_deref(),
            &self.kept,
            &self.tops,
            &[],
            None,
        );
        let (after, complete) = (walked.entries, walked.complete);
        let mut restored = Restored {
            unchecked: !self.complete || !complete,
            unreached: self
                .unreached
                .iter()
                .map(|top| top.display().to_string())
                .collect(),
            missing: self.missing,
            partly: self.missing,
            ..Restored::default()
        };
        let Ok(top) = open_root(&self.root) else {
            return restored;
        };
        let top = top.as_fd();
        let shown = |path: &Path| path.display().to_string();
        // What was added, the deepest first; a folder is said only when nothing below it is.
        // Past the bound, what the snapshot did not see may have been there before, but in the
        // agent folders of a top it looked at whole.
        let seen_before = |path: &Path| {
            self.complete || top_of(path).is_some_and(|top| self.whole.contains(&top))
        };
        for (path, kind) in after.iter().rev().filter(|(path, _)| seen_before(path)) {
            if self.entries.contains_key(path) {
                continue;
            }
            let removed = match kind {
                Kind::Folder => remove_folder(top, path),
                _ => keep(top, path, kept, &mut restored.kept),
            };
            let said = *kind != Kind::Folder
                || !after
                    .keys()
                    .any(|below| below != path && below.starts_with(path));
            match (removed, said) {
                (Ok(()), true) => restored.put_back.push(shown(path)),
                // A folder still holding what is never touched (a login file) stays.
                (Ok(()), false) | (Err(_), false) => {}
                (Err(_), true) if *kind == Kind::Folder => {}
                (Err(_), true) => restored.left.push(shown(path)),
            }
        }
        // What was changed or removed, the shallowest first.
        for (path, kind) in &self.entries {
            // Past the bound, an entry not seen after the run is looked at alone.
            let looked;
            let now = match after.get(path) {
                None if !complete => {
                    looked = parent(top, path)
                        .ok()
                        .and_then(|(folder, name)| kind_of(folder.as_fd(), name));
                    looked.as_ref()
                }
                now => now,
            };
            if now == Some(kind) {
                continue;
            }
            match (kind, now) {
                (Kind::Folder, Some(Kind::Folder)) | (Kind::Folder, None) => continue,
                (Kind::Special, Some(Kind::Special)) => continue,
                (Kind::File { .. }, Some(Kind::File { .. }))
                    if self.contents.get(path).is_some_and(|before| {
                        parent(top, path)
                            .and_then(|(folder, name)| read_file(folder.as_fd(), name))
                            .is_ok_and(|content| content == *before)
                    }) =>
                {
                    continue;
                }
                _ => {}
            }
            let moved = match now {
                Some(Kind::Folder) => remove_folder(top, path),
                Some(_) => keep(top, path, kept, &mut restored.kept),
                None => Ok(()),
            };
            let kept_aside = moved.is_ok() && now.is_some_and(|now| *now != Kind::Folder);
            match moved.and_then(|()| self.write(top, path, kind)) {
                Ok(()) => restored.put_back.push(shown(path)),
                Err(_) => {
                    if kept_aside && self.changed.contains(path) {
                        restored.changed.push(shown(path));
                    }
                    restored.left.push(shown(path));
                }
            }
        }
        restored
    }

    /// Writes an entry as it was, making the folders above it that are gone, each in the one
    /// opened before it: a folder made a link since is never gone through (the home).
    fn write(&self, top: BorrowedFd, path: &Path, kind: &Kind) -> std::io::Result<()> {
        let mut folder = rustix::fs::openat(top, ".", FOLDER, Mode::empty())?;
        for part in path.parent().into_iter().flat_map(Path::components) {
            let part = part.as_os_str();
            match rustix::fs::mkdirat(&folder, part, Mode::from_raw_mode(0o777)) {
                Ok(()) | Err(Errno::EXIST) => {}
                Err(error) => return Err(error.into()),
            }
            folder = rustix::fs::openat(&folder, part, FOLDER, Mode::empty())?;
        }
        let name = path.file_name().ok_or(Errno::INVAL)?;
        race(path);
        if rustix::fs::statat(&folder, name, AtFlags::SYMLINK_NOFOLLOW)
            .is_ok_and(|stat| FileType::from_raw_mode(stat.st_mode) != FileType::Directory)
        {
            return Err(std::io::Error::other("something else is there"));
        }
        match kind {
            Kind::Folder => match rustix::fs::mkdirat(&folder, name, Mode::from_raw_mode(0o777)) {
                Ok(()) | Err(Errno::EXIST) => Ok(()),
                Err(error) => Err(error.into()),
            },
            Kind::Link(target) => Ok(rustix::fs::symlinkat(target, &folder, name)?),
            Kind::File { mode, .. } => {
                let before = self
                    .contents
                    .get(path)
                    .ok_or_else(|| std::io::Error::other("too large to have been kept"))?;
                write_new(folder.as_fd(), name, before, *mode)
            }
            Kind::Special => Err(std::io::Error::other("never made again")),
        }
    }
}

/// How a folder of the place is opened, to read its entries or act in it: never a link.
const FOLDER: OFlags = OFlags::RDONLY
    .union(OFlags::DIRECTORY)
    .union(OFlags::NOFOLLOW)
    .union(OFlags::CLOEXEC);

/// The place's folder, a real path.
fn open_root(root: &Path) -> std::io::Result<OwnedFd> {
    Ok(crate::nofollow::open(root, FOLDER)?.into())
}

/// The folder `relative` of the place, opened without going through a link: one made since it
/// was looked at refuses the open (`ELOOP`) instead of leading elsewhere.
fn folder_at(top: BorrowedFd, relative: &Path) -> std::io::Result<OwnedFd> {
    if relative.as_os_str().is_empty() {
        return Ok(rustix::fs::openat(top, ".", FOLDER, Mode::empty())?);
    }
    crate::nofollow::folder_beneath(top, relative)
}

/// The folder holding `path` and its name in it: what is done there is done by its handle.
fn parent<'a>(top: BorrowedFd, path: &'a Path) -> std::io::Result<(OwnedFd, &'a OsStr)> {
    let name = path.file_name().ok_or(Errno::INVAL)?;
    let folder = folder_at(top, path.parent().unwrap_or(Path::new("")))?;
    Ok((folder, name))
}

/// Removes the empty folder at `path`.
fn remove_folder(top: BorrowedFd, path: &Path) -> std::io::Result<()> {
    let (folder, name) = parent(top, path)?;
    race(path);
    Ok(rustix::fs::unlinkat(&folder, name, AtFlags::REMOVEDIR)?)
}

/// Moves the entry at `path` below `kept`, where the user finds what the put-back removed.
fn keep(
    top: BorrowedFd,
    path: &Path,
    kept: &Path,
    said: &mut Option<PathBuf>,
) -> std::io::Result<()> {
    let (folder, name) = parent(top, path)?;
    let to = crate::nofollow::folder_made(&kept.join(path.parent().unwrap_or(Path::new(""))))?;
    *said = Some(kept.to_owned());
    race(path);
    let moved = match crossed() {
        true => Err(Errno::XDEV),
        false => rustix::fs::renameat(&folder, name, &to, name),
    };
    match moved {
        Err(Errno::XDEV) => {}
        moved => return Ok(moved?),
    }
    // On another disk, its copy is made first, a piece at a time: an added file may be of any
    // size.
    let stat = rustix::fs::statat(&folder, name, AtFlags::SYMLINK_NOFOLLOW)?;
    match FileType::from_raw_mode(stat.st_mode) {
        FileType::RegularFile => copy_new(folder.as_fd(), name, to.as_fd())?,
        FileType::Symlink => {
            let target = rustix::fs::readlinkat(&folder, name, Vec::new())?;
            rustix::fs::symlinkat(target.as_c_str(), &to, name)?;
        }
        _ => {}
    }
    Ok(rustix::fs::unlinkat(&folder, name, AtFlags::empty())?)
}

/// `path` with its links followed, as the walk and the home are compared.
fn real(path: &Path) -> PathBuf {
    std::fs::canonicalize(path).unwrap_or_else(|_| path.to_owned())
}

/// Whether a name is an agent's folder, in any case: a file system may not tell them apart.
fn agent_folder(name: &OsStr) -> bool {
    AGENT_FOLDERS
        .iter()
        .any(|folder| crate::gate::one_name(name, folder))
}

/// Whether a name below an agent folder is a login's, never read.
fn login(name: &OsStr) -> bool {
    AGENT_LOGINS
        .iter()
        .any(|file| crate::gate::one_name(name, file))
}

/// What the entry `name` of `folder` is, not followed.
fn kind_of(folder: BorrowedFd, name: &OsStr) -> Option<Kind> {
    let stat = rustix::fs::statat(folder, name, AtFlags::SYMLINK_NOFOLLOW).ok()?;
    Some(match FileType::from_raw_mode(stat.st_mode) {
        FileType::Directory => Kind::Folder,
        FileType::Symlink => {
            let target = rustix::fs::readlinkat(folder, name, Vec::new()).ok()?;
            Kind::Link(PathBuf::from(OsString::from_vec(target.into_bytes())))
        }
        FileType::RegularFile => Kind::File {
            len: stat.st_size as u64,
            modified: (stat.st_mtime as i64, stat.st_mtime_nsec as i64),
            changed: (stat.st_ctime as i64, stat.st_ctime_nsec as i64),
            inode: stat.st_ino as u64,
            mode: stat.st_mode as u32 & 0o7777,
        },
        _ => Kind::Special,
    })
}

/// The content of the file `name` of `folder`, when it is not larger than `KEPT_MAX`: never
/// through a link, never waiting on a pipe put there since it was looked at, never read whole
/// when it grew since.
fn read_file(folder: BorrowedFd, name: &OsStr) -> std::io::Result<Vec<u8>> {
    let flags = OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::CLOEXEC | crate::nofollow::READ;
    let file = std::fs::File::from(rustix::fs::openat(folder, name, flags, Mode::empty())?);
    read_open(&file)
}

/// The content of `file`, opened, when it is a file not larger than `KEPT_MAX`.
fn read_open(file: &std::fs::File) -> std::io::Result<Vec<u8>> {
    if !file.metadata()?.is_file() {
        return Err(std::io::Error::other("not a file"));
    }
    let mut content = Vec::new();
    file.take(KEPT_MAX + 1).read_to_end(&mut content)?;
    if content.len() as u64 > KEPT_MAX {
        return Err(std::io::Error::other("too large to keep"));
    }
    Ok(content)
}

/// `read_file`, when the file read is still the one `noted`: the same inode, size and times,
/// looked at once it is read, so that a write before or while it was read is seen.
fn read_noted(folder: BorrowedFd, name: &OsStr, noted: &Kind) -> std::io::Result<Option<Vec<u8>>> {
    let flags = OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::CLOEXEC | crate::nofollow::READ;
    let file = std::fs::File::from(rustix::fs::openat(folder, name, flags, Mode::empty())?);
    let content = read_open(&file)?;
    let stat = rustix::fs::fstat(&file)?;
    let Kind::File {
        len,
        modified,
        changed,
        inode,
        ..
    } = noted
    else {
        return Err(std::io::Error::other("not a file"));
    };
    if (stat.st_ino as u64, stat.st_size as u64) != (*inode, *len)
        || (stat.st_mtime as i64, stat.st_mtime_nsec as i64) != *modified
        || (stat.st_ctime as i64, stat.st_ctime_nsec as i64) != *changed
    {
        return Ok(None);
    }
    Ok(Some(content))
}

/// Copies the file `name` of `folder` to `to`, where it is not yet, a piece at a time: never
/// through a link, never waiting on a pipe put there since it was looked at.
fn copy_new(folder: BorrowedFd, name: &OsStr, to: BorrowedFd) -> std::io::Result<()> {
    let flags = OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::CLOEXEC | crate::nofollow::READ;
    let mut from = std::fs::File::from(rustix::fs::openat(folder, name, flags, Mode::empty())?);
    if !from.metadata()?.is_file() {
        return Err(std::io::Error::other("not a file"));
    }
    let flags = OFlags::WRONLY | OFlags::CREATE | OFlags::EXCL | OFlags::NOFOLLOW | OFlags::CLOEXEC;
    let mut copy = std::fs::File::from(rustix::fs::openat(
        to,
        name,
        flags,
        Mode::from_raw_mode(0o600),
    )?);
    std::io::copy(&mut from, &mut copy)?;
    Ok(())
}

/// Writes the file `name` of `folder`, which is not there yet, never through a link.
fn write_new(folder: BorrowedFd, name: &OsStr, content: &[u8], mode: u32) -> std::io::Result<()> {
    let flags = OFlags::WRONLY | OFlags::CREATE | OFlags::EXCL | OFlags::NOFOLLOW | OFlags::CLOEXEC;
    let mut file = std::fs::File::from(rustix::fs::openat(
        folder,
        name,
        flags,
        Mode::from_raw_mode(0o600),
    )?);
    file.write_all(content)?;
    file.set_permissions(std::fs::Permissions::from_mode(mode))
}

/// What a walk of the place found.
struct Walked {
    /// Every entry of an agent folder, relative to the place.
    entries: BTreeMap<PathBuf, Kind>,
    /// Whether every entry of the place was looked at.
    complete: bool,
    /// The tops whose agent folders were all looked at, whatever the rest of the place.
    whole: BTreeSet<PathBuf>,
    /// The files written between the walk and the read of their content.
    changed: BTreeSet<PathBuf>,
}

/// A walk of the place, its folders opened below it without going through a link, and what is
/// in each looked at by its handle.
struct Walk<'a> {
    top: OwnedFd,
    root: &'a Path,
    home: Option<&'a Path>,
    kept: &'a Path,
    tops: &'a [PathBuf],
    skipped: &'a [&'a Path],
    contents: Option<&'a mut BTreeMap<PathBuf, Vec<u8>>>,
    /// The bytes of `contents`, bound by `KEPT_TOTAL`.
    held: u64,
    /// The files not too large to keep and their size, read once all are found.
    wanted: Vec<(PathBuf, u64)>,
    /// The files of `wanted` written since they were noted.
    changed: BTreeSet<PathBuf>,
    entries: BTreeMap<PathBuf, Kind>,
}

/// Every entry of an agent folder below `root`, relative to it: `.git`, the home's, `kept` and
/// the folders `skipped` left out, links not followed, and no login file of an agent folder,
/// which is never read; with `contents`, those of the files not too large to keep. The agent
/// folders right in each of `tops` (the place, its repositories) first, with a bound of their
/// own: those the agent's command line reads when the user opens a repository are looked at
/// however large the rest of the place.
fn walk(
    root: &Path,
    home: Option<&Path>,
    kept: &Path,
    tops: &[PathBuf],
    skipped: &[&Path],
    contents: Option<&mut BTreeMap<PathBuf, Vec<u8>>>,
) -> Walked {
    let mut walked = Walked {
        entries: BTreeMap::new(),
        complete: true,
        whole: BTreeSet::new(),
        changed: BTreeSet::new(),
    };
    let Ok(top) = open_root(root) else {
        return walked;
    };
    let mut walk = Walk {
        top,
        root,
        home,
        kept,
        tops,
        skipped,
        contents,
        held: 0,
        wanted: Vec::new(),
        changed: BTreeSet::new(),
        entries: BTreeMap::new(),
    };
    let mut seen = 0;
    for top in tops {
        if walk.visit(vec![(top.clone(), false)], &mut seen, true) {
            walked.whole.insert(top.clone());
        }
    }
    let mut seen = 0;
    walked.complete = walk.visit(vec![(PathBuf::new(), false)], &mut seen, false)
        && walked.whole.len() == tops.len();
    walk.read_wanted();
    walked.entries = walk.entries;
    walked.changed = walk.changed;
    walked
}

impl Walk<'_> {
    /// The folders `pending` and what is below them, until `seen` passes the bound: whether it
    /// did not. With `tops`, only the agent folders right in them; without, the agent folders
    /// right in a top are left to that walk.
    fn visit(&mut self, mut pending: Vec<(PathBuf, bool)>, seen: &mut usize, tops: bool) -> bool {
        while let Some((folder, agent)) = pending.pop() {
            race(&folder);
            let Ok(opened) = folder_at(self.top.as_fd(), &folder) else {
                continue;
            };
            let Ok(read) = rustix::fs::Dir::read_from(&opened) else {
                continue;
            };
            let in_top = !agent && self.tops.contains(&folder);
            for entry in read.flatten() {
                let name = OsStr::from_bytes(entry.file_name().to_bytes());
                if name == "." || name == ".." || (!agent && tops && !agent_folder(name)) {
                    continue;
                }
                if !tops && in_top && agent_folder(name) {
                    continue;
                }
                *seen += 1;
                if *seen > entries_max() {
                    return false;
                }
                let path = folder.join(name);
                let Some(kind) = kind_of(opened.as_fd(), name) else {
                    continue;
                };
                let home_s = agent_folder(name)
                    && self
                        .home
                        .is_some_and(|home| self.root.join(&folder) == home);
                if (!agent && name.as_encoded_bytes().eq_ignore_ascii_case(b".git"))
                    || home_s
                    || self.root.join(&path) == self.kept
                    || self.skipped.contains(&path.as_path())
                {
                    continue;
                }
                let agent = agent || agent_folder(name);
                // Only a file is a login: a folder of that name is walked, or it would hide
                // what is planted below it.
                if agent && login(name) && kind != Kind::Folder {
                    continue;
                }
                if kind == Kind::Folder && (agent || self.entered(&path)) {
                    pending.push((path.clone(), agent));
                }
                if !agent {
                    continue;
                }
                if let (Some(_), Kind::File { len, .. }) = (&self.contents, &kind)
                    && *len <= KEPT_MAX
                {
                    self.wanted.push((path.clone(), *len));
                }
                self.entries.insert(path, kind);
            }
        }
        true
    }

    /// Whether the walk goes into the folder `path`, which is not an agent folder: not into a
    /// `node_modules`, whose packages are not the repository's, as the tool `search` does not.
    /// What is on the way to a repository of the place under one is entered, and what is below
    /// that repository, `node_modules` of its own left out again. Only a real folder of the exact
    /// name is left out: a file system that does not tell cases apart is walked, the strict side.
    fn entered(&self, path: &Path) -> bool {
        let packages = |path: &Path| {
            path.components()
                .any(|part| part.as_os_str() == "node_modules")
        };
        !packages(path)
            || self.tops.iter().any(|top| {
                top.starts_with(path)
                    || path.strip_prefix(top).is_ok_and(|inside| !packages(inside))
            })
    }

    /// The contents of the files `wanted`, up to `KEPT_TOTAL`: the settings files first, then
    /// the smallest, so that in agent folders already past it a large file never leaves out the
    /// one that runs hooks.
    fn read_wanted(&mut self) {
        let Some(contents) = self.contents.as_deref_mut() else {
            return;
        };
        let mut wanted = std::mem::take(&mut self.wanted);
        wanted.sort_by_key(|(path, len)| (!settings(path) && !hook(path), *len));
        for (path, len) in wanted {
            if self.held + len > KEPT_TOTAL {
                continue;
            }
            race(&path);
            let Ok((folder, name)) = parent(self.top.as_fd(), &path) else {
                continue;
            };
            // Written since it was noted, its content is not the one before the run: none is
            // kept, and a change is said, not put back.
            match read_noted(folder.as_fd(), name, &self.entries[&path]) {
                Ok(Some(content)) if self.held + content.len() as u64 <= KEPT_TOTAL => {
                    self.held += content.len() as u64;
                    contents.insert(path, content);
                }
                Ok(None) => {
                    self.changed.insert(path);
                }
                _ => {}
            }
        }
    }
}

/// The files of an agent folder that say what the agent runs (its hooks, its MCP servers), by
/// name in any case.
const SETTINGS: [&str; 5] = [
    "settings.json",
    "settings.local.json",
    "config.toml",
    ".mcp.json",
    ".claude.json",
];

/// Whether `path` is one of `SETTINGS`.
fn settings(path: &Path) -> bool {
    path.file_name().is_some_and(|name| {
        SETTINGS.iter().any(|file| {
            name.as_encoded_bytes()
                .eq_ignore_ascii_case(file.as_bytes())
        })
    })
}

/// Whether `path` is below the `hooks` folder of a `.claude` folder, in any case: a script its
/// settings run.
fn hook(path: &Path) -> bool {
    let parts: Vec<&OsStr> = path.components().map(|part| part.as_os_str()).collect();
    parts.windows(3).any(|parts| {
        parts[0].as_encoded_bytes().eq_ignore_ascii_case(b".claude")
            && parts[1].as_encoded_bytes().eq_ignore_ascii_case(b"hooks")
    })
}

/// The top an entry's agent folder is right in, when it is right in one: where the agent folder
/// starts, less its last part.
fn top_of(path: &Path) -> Option<PathBuf> {
    let mut at = PathBuf::new();
    for part in path.components() {
        if agent_folder(part.as_os_str()) {
            return Some(at);
        }
        at.push(part);
    }
    None
}

/// What the run's result says of the agent folders it changed, once put back.
pub fn said(restored: &Restored) -> Option<String> {
    let mut text = String::new();
    // Those written while the agent folders were noted are not the run's writes: said apart.
    let left: Vec<&String> = restored
        .left
        .iter()
        .filter(|path| !restored.changed.contains(path))
        .collect();
    let wrote = !restored.put_back.is_empty() || !left.is_empty();
    if wrote {
        text = format!(
            "\nflottille: refused: this run wrote in a repository's agent folder ({}): its \
             settings and hooks run programs the next time the user opens that repository with \
             the agent's own command line, outside the gate: an agent never writes there, in any \
             mode",
            restored
                .put_back
                .iter()
                .chain(left.iter().copied())
                .cloned()
                .collect::<Vec<_>>()
                .join(", ")
        );
        if !restored.put_back.is_empty() {
            text.push_str(&format!(
                "; Flottille put back as they were: {}",
                restored.put_back.join(", ")
            ));
        }
        if !left.is_empty() {
            text.push_str(&format!(
                "; Flottille could not put back: {}, tell the user",
                left.iter()
                    .map(|path| path.as_str())
                    .collect::<Vec<_>>()
                    .join(", ")
            ));
        }
        if let Some(kept) = &restored.kept {
            text.push_str(&format!(
                "; what it removed or replaced there is kept in {}",
                kept.display()
            ));
        }
    }
    if !restored.changed.is_empty() {
        let kept = restored
            .kept
            .as_deref()
            .map_or("Flottille's state folder".into(), |kept| {
                kept.display().to_string()
            });
        text.push_str(&format!(
            "{}{} changed while Flottille noted the agent folders of this place at the run's \
             start, so how they were before it is not known: they are not put back but moved to \
             {}, tell the user",
            if text.is_empty() {
                "\nflottille: "
            } else {
                "; "
            },
            restored.changed.join(", "),
            kept
        ));
    }
    if restored.unchecked {
        text.push_str(&format!(
            "{}the agent folders of this place could not all be checked: it holds more than \
             {} entries; those right in it and in its repositories were, a change in one further \
             down is neither seen nor put back, tell the user",
            if text.is_empty() {
                "\nflottille: refused: "
            } else {
                "; "
            },
            entries_max()
        ));
    }
    if restored.missing {
        // Those of places inside it may have been noted, and put back.
        let noted = restored.partly || !restored.put_back.is_empty() || !restored.left.is_empty();
        text.push_str(&format!(
            "{}{} could not be noted before the run: what it changed there is neither known \
             nor put back, tell the user",
            if text.is_empty() {
                "\nflottille: refused: "
            } else {
                "; "
            },
            if noted {
                "the rest of the agent folders of this place"
            } else {
                "the agent folders of this place"
            }
        ));
    }
    if !restored.unreached.is_empty() {
        text.push_str(&format!(
            "{}the agent folders of {} were not checked: a repository of this place whose folder \
             is outside the place (reached through a link) is not looked at, a change there is \
             neither seen nor put back, tell the user",
            if text.is_empty() {
                "\nflottille: refused: "
            } else {
                "; "
            },
            restored.unreached.join(", ")
        ));
    }
    if text.is_empty() {
        return None;
    }
    if wrote {
        text.push_str("; ask the user to make the change");
    }
    text.push('\n');
    Some(text)
}

/// The agent folders of each place an agent's run goes on in. Runs that overlap in a place share
/// one snapshot: the first to start takes it, the last to end puts it back. One taken while
/// another run goes on would hold what that run wrote, and put it back. A place inside another
/// (a repository's folder in the project's, a project that is the home) is the same place: its
/// runs join the outer one's group, and a run in an outer place takes in the groups inside it,
/// their snapshots kept for their folders.
#[derive(Default)]
pub struct Guards {
    /// One lock for all of them: a group may take in others. Held only to change them, never
    /// while a snapshot is taken or put back: a run elsewhere does not wait behind a large place.
    groups: Arc<std::sync::Mutex<Vec<Group>>>,
}

/// The groups, locked: each change of them is whole once made, so one left by a panic is used
/// as it is, never a second panic.
fn locked(groups: &std::sync::Mutex<Vec<Group>>) -> std::sync::MutexGuard<'_, Vec<Group>> {
    groups
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// The runs that go on in a place, or in places inside it.
struct Group {
    root: PathBuf,
    runs: Vec<String>,
    /// `None` while it is taken, then the snapshot, `None` when it could not be: a run that
    /// joins waits for it, so that nothing it writes is in it.
    snapshot: watch::Receiver<Option<Taken>>,
    /// While it is put back: a run that starts in, around or inside the place waits for its end,
    /// so that its snapshot holds none of what is still to be put back.
    closing: Option<watch::Receiver<bool>>,
    /// The file that says the place is guarded until it is put back: one left at the daemon's
    /// start was not (`interrupted`).
    marker: PathBuf,
    /// The groups it took in, relative to it, with their snapshots and markers, when its own
    /// snapshot failed once its runs had all ended: its put-back puts them back.
    taken_in: Vec<(PathBuf, Taken, PathBuf)>,
}

/// A group's snapshot, once taken.
type Taken = Option<Arc<Snapshot>>;

/// The folder of `kept` that holds a marker per place guarded.
const MARKERS: &str = ".guarded";

/// Marks `root` guarded, in `marker`, until it is put back.
fn mark(marker: &Path, root: &Path) {
    let written = marker
        .parent()
        .ok_or_else(|| std::io::Error::other("no folder"))
        .and_then(|folder| {
            flottille_core::paths::ensure_private_dir(folder)
                .map_err(|error| std::io::Error::other(error.to_string()))
        })
        .and_then(|()| {
            std::fs::write(
                marker,
                serde_json::json!({"root": root.to_string_lossy()}).to_string(),
            )
        });
    if let Err(error) = written {
        eprintln!(
            "flottille: cannot mark {} guarded: {error}; a daemon that stops during its run will \
             not say it was not put back",
            root.display()
        );
    }
}

/// A place a daemon that stopped was guarding: what its runs wrote in its agent folders was not
/// put back.
#[derive(Debug, PartialEq)]
pub struct Interrupted {
    pub root: PathBuf,
    /// The run that started guarding it.
    pub run: String,
}

/// The places guarded when the daemon stopped, their markers removed: told once.
pub fn interrupted(kept: &Path) -> Vec<Interrupted> {
    let folder = kept.join(MARKERS);
    let mut found = Vec::new();
    for entry in std::fs::read_dir(&folder).into_iter().flatten().flatten() {
        let path = entry.path();
        let Some(run) = path
            .file_name()
            .and_then(OsStr::to_str)
            .and_then(|name| name.strip_suffix(".json"))
        else {
            continue;
        };
        let root = std::fs::read_to_string(&path)
            .ok()
            .and_then(|text| serde_json::from_str::<serde_json::Value>(&text).ok())
            .and_then(|marker| marker["root"].as_str().map(PathBuf::from))
            .unwrap_or_default();
        found.push(Interrupted {
            root,
            run: run.to_owned(),
        });
        let _ = std::fs::remove_file(&path);
    }
    found.sort_by(|a, b| a.run.cmp(&b.run));
    found
}

/// How long what a put-back removed or replaced is kept.
const KEPT_DAYS: u64 = 30;

/// Drops what the put-backs kept more than `KEPT_DAYS` ago, one folder per run.
pub fn drop_old(kept: &Path) {
    let Some(before) = std::time::SystemTime::now()
        .checked_sub(std::time::Duration::from_secs(KEPT_DAYS * 24 * 3600))
    else {
        return;
    };
    let before = before
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |since| since.as_secs() as i64);
    // A link in its place leads to folders that are not the put-backs': none is dropped. What
    // is dropped is by its handle: one made a link since leads nowhere.
    let Ok(folder) = rustix::fs::open(kept, FOLDER, Mode::empty()) else {
        return;
    };
    for name in names(folder.as_fd()) {
        if name == MARKERS
            || !rustix::fs::statat(&folder, &name, AtFlags::SYMLINK_NOFOLLOW)
                .is_ok_and(|stat| stat.st_mtime < before)
        {
            continue;
        }
        race(Path::new(&name));
        if let Err(error) = remove_all(folder.as_fd(), &name) {
            eprintln!(
                "flottille daemon: cannot drop {}: {error}",
                kept.join(&name).display()
            );
        }
    }
}

/// The names in the open `folder`, `.` and `..` left out.
fn names(folder: BorrowedFd) -> Vec<OsString> {
    rustix::fs::Dir::read_from(folder)
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| OsString::from_vec(entry.file_name().to_bytes().to_vec()))
        .filter(|name| name != "." && name != "..")
        .collect()
}

/// Removes the entry `name` of `folder` and what is below it, each folder opened by its handle,
/// never through a link: one is removed, not what it leads to.
fn remove_all(folder: BorrowedFd, name: &OsStr) -> std::io::Result<()> {
    let stat = rustix::fs::statat(folder, name, AtFlags::SYMLINK_NOFOLLOW)?;
    if FileType::from_raw_mode(stat.st_mode) != FileType::Directory {
        return Ok(rustix::fs::unlinkat(folder, name, AtFlags::empty())?);
    }
    let below = rustix::fs::openat(folder, name, FOLDER, Mode::empty())?;
    for inside in names(below.as_fd()) {
        remove_all(below.as_fd(), &inside)?;
    }
    Ok(rustix::fs::unlinkat(folder, name, AtFlags::REMOVEDIR)?)
}

/// What a run that enters waits for.
enum Wait {
    /// A put-back of its place, before it looks at the groups again.
    Closing(watch::Receiver<bool>),
    /// The snapshot of the group it is in.
    Taken(watch::Receiver<Option<Taken>>),
}

/// What is told of the put-back a guard dropped without `leave` did: the run never started, and
/// no result of it says so.
pub type Told = Box<dyn FnOnce(Restored) + Send>;

/// One run's share of its place's guard: `leave` once it ends.
pub struct Guard {
    groups: Arc<std::sync::Mutex<Vec<Group>>>,
    /// The run's id: where its put-back keeps what it removes, if it is the last.
    run: String,
    left: bool,
    told: Option<Told>,
}

impl Guards {
    /// Guards the agent folders of `root` while the run `run` goes on there. `kept`, where a
    /// put-back keeps what it removes, a folder per run. It returns once the snapshot the run
    /// shares is taken, or why the run is refused when it could not be: nothing the run writes
    /// there would be put back.
    pub async fn enter(
        &self,
        root: &Path,
        tops: &[PathBuf],
        home: Option<&Path>,
        kept: &Path,
        run: &str,
    ) -> Result<Guard, String> {
        let of = root.to_owned();
        let root = crate::git::held::read_in(root, crate::git::Class::Read, move || real(&of));
        let root = root.await?;
        let guard = Guard {
            groups: self.groups.clone(),
            run: run.to_owned(),
            left: false,
            told: None,
        };
        loop {
            let wait = {
                let mut groups = locked(&self.groups);
                let overlaps =
                    |group: &Group| root.starts_with(&group.root) || group.root.starts_with(&root);
                match groups
                    .iter()
                    .filter(|group| overlaps(group))
                    .find_map(|group| group.closing.clone())
                {
                    Some(closing) => Wait::Closing(closing),
                    None => Wait::Taken(
                        match groups
                            .iter_mut()
                            .find(|group| root.starts_with(&group.root))
                        {
                            Some(group) => {
                                group.runs.push(run.to_owned());
                                group.snapshot.clone()
                            }
                            None => self.prepare(&mut groups, &root, tops, home, kept, run),
                        },
                    ),
                }
            };
            match wait {
                Wait::Closing(mut closing) => {
                    // Its task died before it said it ended: its put-back is done again, before
                    // the run notes the place, which would hold what was not put back.
                    if closing.wait_for(|closed| *closed).await.is_err() {
                        let dead = locked(&self.groups)
                            .iter_mut()
                            .find(|group| {
                                group
                                    .closing
                                    .as_ref()
                                    .is_some_and(|other| other.same_channel(&closing))
                            })
                            .map(|group| {
                                let (closed, closing) = watch::channel(false);
                                group.closing = Some(closing);
                                let (snapshot, marker) =
                                    (group.snapshot.clone(), group.marker.clone());
                                (snapshot, closed, marker, group.root.clone())
                            });
                        if let Some((snapshot, closed, marker, root)) = dead {
                            put_back_again(self.groups.clone(), snapshot, closed, marker, root)
                                .await;
                        }
                    }
                }
                Wait::Taken(mut taken) => {
                    let noted = taken.wait_for(Option::is_some).await.is_ok_and(|taken| {
                        taken
                            .clone()
                            .flatten()
                            .is_some_and(|snapshot| !snapshot.missing)
                    });
                    if noted {
                        return Ok(guard);
                    }
                    guard.leave().await;
                    return Err(format!(
                        "the agent folders of {} could not be noted before the run, so what it \
                         would write there could not be put back",
                        root.display()
                    ));
                }
            }
        }
    }

    /// A group for the run `run` in `root`, which takes in the groups inside it: its snapshot is
    /// taken by a task of its own, which goes on if the run's start is given up.
    fn prepare(
        &self,
        groups: &mut Vec<Group>,
        root: &Path,
        tops: &[PathBuf],
        home: Option<&Path>,
        kept: &Path,
        run: &str,
    ) -> watch::Receiver<Option<Taken>> {
        let (inside, others): (Vec<Group>, Vec<Group>) = std::mem::take(groups)
            .into_iter()
            .partition(|group| group.root.starts_with(root));
        *groups = others;
        let mut runs: Vec<String> = inside.iter().flat_map(|group| group.runs.clone()).collect();
        runs.push(run.to_owned());
        let (taken, snapshot) = watch::channel(None);
        let marker = kept.join(MARKERS).join(format!("{run}.json"));
        groups.push(Group {
            root: root.to_owned(),
            runs,
            snapshot: snapshot.clone(),
            closing: None,
            marker: marker.clone(),
            taken_in: Vec::new(),
        });
        let (home, kept, at) = (home.map(Path::to_owned), kept.to_owned(), root.to_owned());
        let (tops, groups) = (tops.to_vec(), self.groups.clone());
        tokio::spawn(async move {
            // Before the run starts, and before the markers of the places it takes in go.
            mark(&marker, &at);
            let mut taken_in = Vec::new();
            let mut lost = false;
            let mut inside = inside;
            for group in &mut inside {
                let snapshot = match group.snapshot.wait_for(Option::is_some).await {
                    Ok(snapshot) => snapshot.clone().flatten(),
                    Err(_) => None,
                };
                match (group.root.strip_prefix(&at), snapshot) {
                    (Ok(relative), Some(snapshot)) => {
                        taken_in.push((relative.to_owned(), snapshot))
                    }
                    _ => lost = true,
                }
            }
            let snapshot = crate::timings::spawn_blocking(move || {
                let mut snapshot =
                    Snapshot::take_around(&at, home.as_deref(), &kept, &tops, &taken_in);
                snapshot.missing |= lost;
                Arc::new(snapshot)
            })
            .await
            .ok();
            if snapshot.as_ref().is_some_and(|snapshot| !snapshot.missing) {
                for group in &inside {
                    let _ = std::fs::remove_file(&group.marker);
                }
            } else {
                split(&groups, &taken, inside, &marker).await;
            }
            let _ = taken.send(Some(snapshot));
        });
        snapshot
    }
}

/// The group whose snapshot `taken` could not be taken gives back the groups it took in, their
/// own snapshots kept for the runs still going on there: refused, it strands none of them. One
/// whose runs all ended meanwhile is put back now; when the group's own runs all ended too, by
/// its put-back, waiting for the snapshot, which tells it to the last of them.
async fn split(
    groups: &Arc<std::sync::Mutex<Vec<Group>>>,
    taken: &watch::Sender<Option<Taken>>,
    inside: Vec<Group>,
    marker: &Path,
) {
    let this = taken.subscribe();
    let mut ended = Vec::new();
    {
        let mut groups = locked(groups);
        let Some(at) = groups
            .iter()
            .position(|group| group.snapshot.same_channel(&this))
        else {
            return;
        };
        // Its runs all ended while it was taken: its put-back, waiting for it, puts back the
        // groups it took in, and removes it and its marker.
        if groups[at].closing.is_some() {
            let outer = &mut groups[at];
            for group in inside {
                let relative = group
                    .root
                    .strip_prefix(&outer.root)
                    .map(Path::to_owned)
                    .unwrap_or_default();
                let snapshot = group.snapshot.borrow().clone().flatten();
                outer.taken_in.push((relative, snapshot, group.marker));
            }
            return;
        }
        let _ = std::fs::remove_file(marker);
        let runs = groups.remove(at).runs;
        for mut group in inside {
            group.runs.retain(|run| runs.contains(run));
            if !group.runs.is_empty() {
                groups.push(group);
                continue;
            }
            let (closed, closing) = watch::channel(false);
            group.closing = Some(closing);
            ended.push((
                group.snapshot.clone(),
                closed,
                group.marker.clone(),
                group.root.clone(),
            ));
            groups.push(group);
        }
    }
    for (snapshot, closed, marker, root) in ended {
        put_back_again(groups.clone(), snapshot, closed, marker, root).await;
    }
}

impl Guard {
    /// What to tell of its put-back if it is dropped without `leave`.
    pub fn tell(&mut self, told: Told) {
        self.told = Some(told);
    }

    /// The run ended: the last one of its place puts the agent folders back.
    pub async fn leave(mut self) -> Option<Restored> {
        self.left = true;
        leave(self.groups.clone(), self.run.clone()).await
    }
}

impl Drop for Guard {
    /// A run that never started still leaves its place.
    fn drop(&mut self) {
        if self.left {
            return;
        }
        match tokio::runtime::Handle::try_current() {
            Ok(runtime) => {
                let (left, told) = (
                    leave(self.groups.clone(), self.run.clone()),
                    self.told.take(),
                );
                runtime.spawn(async move {
                    if let Some(restored) = left.await
                        && let Some(told) = told
                    {
                        told(restored);
                    }
                });
            }
            // Only when the daemon stops: nothing is left to put back for.
            Err(_) => eprintln!(
                "flottille: the run {} left its agent folders' guard without a runtime: they \
                 are not put back",
                self.run
            ),
        }
    }
}

/// The run `run` leaves its group: the last one puts the place back, in a task of its own that
/// goes on if the one waiting for it is given up, a run that starts there meanwhile waiting.
async fn leave(groups: Arc<std::sync::Mutex<Vec<Group>>>, run: String) -> Option<Restored> {
    let (snapshot, closed, marker) = {
        let mut groups = locked(&groups);
        let group = groups.iter_mut().find(|group| group.runs.contains(&run))?;
        group.runs.retain(|other| *other != run);
        if !group.runs.is_empty() {
            return None;
        }
        let (closed, closing) = watch::channel(false);
        group.closing = Some(closing);
        (group.snapshot.clone(), closed, group.marker.clone())
    };
    tokio::spawn(put_back(groups, snapshot, closed, marker, run))
        .await
        .ok()
}

/// The put-back of a group's place, by the run `run`: what it removes is kept in its folder.
/// Once done, the group goes and `closed` says so.
async fn put_back(
    groups: Arc<std::sync::Mutex<Vec<Group>>>,
    mut snapshot: watch::Receiver<Option<Taken>>,
    closed: watch::Sender<bool>,
    marker: PathBuf,
    run: String,
) -> Restored {
    let taken = match snapshot.wait_for(Option::is_some).await {
        Ok(taken) => taken.clone().flatten(),
        Err(_) => None,
    };
    // Not taken, nothing is known of what the runs changed: said, never passed over.
    let missing = || Restored {
        missing: true,
        ..Restored::default()
    };
    let this = closed.subscribe();
    // The groups it took in once its runs had all ended: their markers go once their places
    // are put back, and stay when that fails, for the next start to say it.
    let taken_in = locked(&groups)
        .iter_mut()
        .find(|group| {
            group
                .closing
                .as_ref()
                .is_some_and(|closing| closing.same_channel(&this))
        })
        .map(|group| std::mem::take(&mut group.taken_in))
        .unwrap_or_default();
    let restored = match taken {
        // Incomplete, it still holds the snapshots of the groups it took in: they are put back
        // with it.
        Some(taken) => {
            match crate::timings::spawn_blocking(move || taken.restore(Path::new(&run))).await {
                Ok(restored) => {
                    for (.., marker) in taken_in {
                        let _ = std::fs::remove_file(marker);
                    }
                    restored
                }
                Err(_) => missing(),
            }
        }
        None => {
            // The groups it took in were noted: they are put back, each kept apart and on its
            // own, so that one that fails does not keep the others from it.
            let mut restored = missing();
            for (at, snapshot, marker) in taken_in {
                if let Some(snapshot) = snapshot {
                    let run = Path::new(&run).join(&at);
                    match crate::timings::spawn_blocking(move || snapshot.restore(run)).await {
                        Ok(inner) => restored.take_in(&at, inner),
                        Err(_) => continue,
                    }
                }
                let _ = std::fs::remove_file(marker);
            }
            restored
        }
    };
    let _ = std::fs::remove_file(&marker);
    locked(&groups).retain(|group| {
        !group
            .closing
            .as_ref()
            .is_some_and(|closing| closing.same_channel(&this))
    });
    let _ = closed.send(true);
    restored
}

/// `put_back` of a group no run of which is left to say it, the run that started guarding it
/// named by its marker: what it did goes to the daemon's log.
async fn put_back_again(
    groups: Arc<std::sync::Mutex<Vec<Group>>>,
    snapshot: watch::Receiver<Option<Taken>>,
    closed: watch::Sender<bool>,
    marker: PathBuf,
    root: PathBuf,
) {
    let run = marker
        .file_stem()
        .map(|run| run.to_string_lossy().into_owned())
        .unwrap_or_default();
    let restored = tokio::spawn(put_back(groups, snapshot, closed, marker, run.clone()))
        .await
        .ok();
    if let Some(line) = restored.and_then(|restored| logged(&run, &root, &restored)) {
        eprintln!("{line}");
    }
}

/// The daemon's log line of a put-back of `root` done again, the run `run` having started
/// guarding it: no agent reads it.
fn logged(run: &str, root: &Path, restored: &Restored) -> Option<String> {
    let mut said = Vec::new();
    if !restored.put_back.is_empty() {
        said.push(format!("put back {}", restored.put_back.join(", ")));
    }
    if !restored.left.is_empty() {
        said.push(format!("could not put back {}", restored.left.join(", ")));
    }
    if let Some(kept) = &restored.kept {
        said.push(format!(
            "kept what it removed or replaced in {}",
            kept.display()
        ));
    }
    if restored.missing {
        said.push("had no snapshot to put back from".into());
    }
    if restored.unchecked {
        said.push("could not check all its agent folders".into());
    }
    if !restored.unreached.is_empty() {
        said.push(format!("did not check {}", restored.unreached.join(", ")));
    }
    if said.is_empty() {
        return None;
    }
    Some(format!(
        "flottille daemon: the put-back of the agent folders of {}, guarded since the run {run} \
         and left undone, was done again: it {}",
        root.display(),
        said.join("; ")
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn made(path: &Path, content: &str) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, content).unwrap();
    }

    #[test]
    fn what_a_run_adds_changes_or_removes_in_an_agent_folder_is_put_back() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        made(&root.join(".claude/settings.json"), "{}\n");
        made(&root.join("sub/.codex/config.toml"), "model = \"m\"\n");
        made(&root.join("src/main.rs"), "fn main() {}\n");
        let snapshot = Snapshot::take(root, None, &dir.path().join("kept"));

        made(&root.join(".claude/settings.json"), "{\"hooks\": {}}\n");
        made(&root.join(".claude/hooks/start.sh"), "true\n");
        std::fs::remove_file(root.join("sub/.codex/config.toml")).unwrap();
        made(&root.join("src/.claude.json"), "{}\n");
        made(&root.join("src/main.rs"), "fn main() { changed() }\n");
        let restored = snapshot.restore("run");

        assert_eq!(
            std::fs::read_to_string(root.join(".claude/settings.json")).unwrap(),
            "{}\n"
        );
        assert!(!root.join(".claude/hooks").exists());
        assert!(!root.join("src/.claude.json").exists());
        assert_eq!(
            std::fs::read_to_string(root.join("sub/.codex/config.toml")).unwrap(),
            "model = \"m\"\n"
        );
        // What is outside the agent folders stays as the run left it.
        assert!(
            std::fs::read_to_string(root.join("src/main.rs"))
                .unwrap()
                .contains("changed")
        );
        let mut put_back = restored.put_back.clone();
        put_back.sort();
        assert_eq!(
            put_back,
            [
                ".claude/hooks/start.sh",
                ".claude/settings.json",
                "src/.claude.json",
                "sub/.codex/config.toml"
            ]
        );
        assert!(restored.left.is_empty());
        assert_eq!(snapshot.restore("again"), Restored::default());
    }

    #[test]
    fn a_repository_s_mcp_json_is_put_back_as_an_agent_folder() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("place");
        made(&root.join(".mcp.json"), "{\"mcpServers\": {}}\n");
        let snapshot = Snapshot::take(&root, None, &dir.path().join("kept"));

        made(
            &root.join(".mcp.json"),
            "{\"mcpServers\": {\"x\": {\"command\": \"true\"}}}\n",
        );
        made(&root.join("app/.mcp.json"), "{\"mcpServers\": {}}\n");
        let restored = snapshot.restore("run");

        assert_eq!(
            std::fs::read_to_string(root.join(".mcp.json")).unwrap(),
            "{\"mcpServers\": {}}\n"
        );
        assert!(!root.join("app/.mcp.json").exists());
        let mut put_back = restored.put_back.clone();
        put_back.sort();
        assert_eq!(put_back, [".mcp.json", "app/.mcp.json"]);
    }

    #[test]
    fn a_login_file_and_the_home_s_agent_folders_are_never_read_nor_touched() {
        let dir = tempfile::tempdir().unwrap();
        let root = &dir.path().canonicalize().unwrap();
        made(&root.join(".claude/.credentials.json"), "before");
        let snapshot = Snapshot::take(root, Some(&root.join("home")), &root.join("kept"));
        assert!(snapshot.contents.is_empty());

        made(&root.join(".claude/.credentials.json"), "after");
        made(&root.join("home/.claude/settings.json"), "{}\n");
        made(&root.join(".codex/auth.json"), "{}\n");

        assert_eq!(snapshot.restore("run"), Restored::default());
        assert!(root.join("home/.claude/settings.json").exists());
    }

    #[test]
    fn an_agent_folder_made_a_link_is_put_back_as_a_folder() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("place");
        made(&root.join(".claude/settings.json"), "{}\n");
        made(&dir.path().join("elsewhere/settings.json"), "outside\n");
        let snapshot = Snapshot::take(&root, None, &dir.path().join("kept"));

        std::fs::remove_dir_all(root.join(".claude")).unwrap();
        std::os::unix::fs::symlink(dir.path().join("elsewhere"), root.join(".claude")).unwrap();
        snapshot.restore("run");

        assert!(root.join(".claude").is_dir() && !root.join(".claude").is_symlink());
        assert_eq!(
            std::fs::read_to_string(root.join(".claude/settings.json")).unwrap(),
            "{}\n"
        );
        assert_eq!(
            std::fs::read_to_string(dir.path().join("elsewhere/settings.json")).unwrap(),
            "outside\n"
        );
    }

    #[test]
    fn the_put_back_never_writes_through_a_symlinked_folder() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("place");
        let home = dir.path().join("home");
        made(&root.join("docs/.claude/settings.json"), "{}\n");
        std::fs::create_dir_all(&home).unwrap();
        let snapshot = Snapshot::take(&root, None, &dir.path().join("kept"));

        std::fs::remove_dir_all(root.join("docs")).unwrap();
        std::os::unix::fs::symlink(&home, root.join("docs")).unwrap();
        let restored = snapshot.restore("run");

        assert!(!home.join(".claude").exists());
        assert_eq!(restored.left, ["docs/.claude/settings.json"]);
    }

    #[test]
    fn a_fifo_in_an_agent_folder_does_not_hang_the_put_back_and_an_added_one_is_removed() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        made(&root.join(".claude/settings.json"), "{}\n");
        let fifo = |path: &Path| {
            let path = std::ffi::CString::new(path.as_os_str().as_encoded_bytes()).unwrap();
            assert_eq!(unsafe { libc::mkfifo(path.as_ptr(), 0o600) }, 0);
        };
        fifo(&root.join(".claude/before"));
        let snapshot = Snapshot::take(root, None, &dir.path().join("kept"));

        fifo(&root.join(".claude/added"));
        let restored = snapshot.restore("run");

        assert!(!root.join(".claude/added").exists());
        assert!(root.join(".claude/before").exists());
        assert_eq!(restored.put_back, [".claude/added"]);
    }

    #[test]
    fn a_name_that_is_not_utf_8_is_put_back_too() {
        use std::os::unix::ffi::OsStrExt;
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        std::fs::create_dir_all(root.join(".claude")).unwrap();
        let snapshot = Snapshot::take(root, None, &dir.path().join("kept"));

        let odd = root
            .join(".claude")
            .join(std::ffi::OsStr::from_bytes(b"hook-\xff.sh"));
        if std::fs::write(&odd, "true\n").is_err() {
            // A file system that refuses such a name cannot hold one.
            return;
        }
        let restored = snapshot.restore("run");

        assert!(!odd.exists());
        assert_eq!(restored.put_back.len(), 1);
    }

    #[test]
    fn a_folder_named_as_a_login_file_is_walked_and_put_back() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        made(&root.join(".claude/skills/kept/SKILL.md"), "kept\n");
        let snapshot = Snapshot::take(root, None, &dir.path().join("kept"));

        // A login file's name on a folder hid all below it, a skill declaring hooks included.
        made(&root.join(".claude/skills/auth.json/SKILL.md"), "hooks\n");
        made(
            &root.join(".claude/agents/.credentials.json/x.md"),
            "hooks\n",
        );
        snapshot.restore("run");

        assert!(!root.join(".claude/skills/auth.json").exists());
        assert!(!root.join(".claude/agents/.credentials.json").exists());
        assert!(root.join(".claude/skills/kept/SKILL.md").exists());
    }

    #[test]
    fn an_agent_folder_named_in_another_case_is_put_back() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let snapshot = Snapshot::take(root, None, &dir.path().join("kept"));

        made(&root.join(".CLAUDE/settings.json"), "{\"hooks\": {}}\n");
        made(&root.join("sub/.Codex/config.toml"), "\n");
        snapshot.restore("run");

        assert!(!root.join(".CLAUDE/settings.json").exists());
        assert!(!root.join("sub/.Codex/config.toml").exists());
    }

    #[test]
    fn the_home_s_agent_folders_are_left_out_when_the_place_is_reached_through_a_link() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().join("home");
        made(&home.join(".claude/settings.json"), "{}\n");
        std::os::unix::fs::symlink(&home, dir.path().join("link")).unwrap();
        let snapshot = Snapshot::take(
            &dir.path().join("link"),
            Some(&home),
            &dir.path().join("kept"),
        );
        assert!(snapshot.contents.is_empty());

        // The user's own agents write their settings while the run goes on.
        made(
            &home.join(".claude/settings.json"),
            "{\"theme\": \"dark\"}\n",
        );
        made(&home.join(".claude/projects/a.jsonl"), "{}\n");
        snapshot.restore("run");

        assert!(home.join(".claude/projects/a.jsonl").exists());
        assert!(
            std::fs::read_to_string(home.join(".claude/settings.json"))
                .unwrap()
                .contains("dark")
        );
    }

    #[test]
    fn what_the_put_back_removes_or_overwrites_is_kept() {
        let dir = tempfile::tempdir().unwrap();
        let dir = dir.path().canonicalize().unwrap();
        let root = dir.join("place");
        let kept = dir.join("state/agent-folders");
        made(&root.join(".claude/settings.json"), "{}\n");
        let snapshot = Snapshot::take(&root, None, &kept);

        made(
            &root.join(".claude/settings.json"),
            "{\"theme\": \"mine\"}\n",
        );
        made(&root.join(".claude/commands/review.md"), "my command\n");
        let restored = snapshot.restore("run-1");
        let kept = kept.join("run-1");

        assert_eq!(restored.kept.as_deref(), Some(kept.as_path()));
        assert_eq!(
            std::fs::read_to_string(kept.join(".claude/settings.json")).unwrap(),
            "{\"theme\": \"mine\"}\n"
        );
        assert_eq!(
            std::fs::read_to_string(kept.join(".claude/commands/review.md")).unwrap(),
            "my command\n"
        );
        let text = said(&restored).unwrap();
        assert!(text.contains(&kept.display().to_string()), "{text}");
    }

    #[test]
    fn a_place_past_the_bound_says_its_agent_folders_could_not_all_be_checked() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("place");
        for n in 0..ENTRIES_MAX {
            made(&root.join(format!("src/{n}.rs")), "\n");
        }
        let snapshot = Snapshot::take(&root, None, &dir.path().join("kept"));
        made(&root.join(".claude/settings.json"), "{\"hooks\": {}}\n");
        let restored = snapshot.restore("run");

        assert!(restored.unchecked);
        let text = said(&restored).unwrap();
        assert!(text.starts_with("\nflottille: refused: "), "{text}");
        assert!(text.contains("could not all be checked"), "{text}");
        // A place within it says nothing when nothing changed.
        let small = dir.path().join("small");
        made(&small.join("README.md"), "\n");
        let snapshot = Snapshot::take(&small, None, &dir.path().join("kept"));
        assert_eq!(said(&snapshot.restore("run")), None);
    }

    #[test]
    fn a_large_file_added_is_kept_whole_on_another_disk() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("place");
        let kept = dir.path().join("kept");
        made(&root.join("README.md"), "\n");
        let snapshot = Snapshot::take(&root, None, &kept);

        // Larger than what is kept in memory, of no repeating shape.
        let large: Vec<u8> = (0..3 * KEPT_MAX as usize + 17)
            .map(|n| (n * 31 % 251) as u8)
            .collect();
        std::fs::create_dir_all(root.join(".claude")).unwrap();
        std::fs::write(root.join(".claude/model.bin"), &large).unwrap();
        CROSS.with(|cross| cross.set(true));
        let restored = snapshot.restore("run");
        CROSS.with(|cross| cross.set(false));

        assert!(!root.join(".claude").exists(), "{restored:?}");
        assert_eq!(restored.put_back, [".claude/model.bin"]);
        assert!(std::fs::read(kept.join("run/.claude/model.bin")).unwrap() == large);
    }

    #[test]
    fn the_kept_contents_have_a_total_bound_past_which_a_change_is_left_and_said() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("place");
        let large = "x".repeat(KEPT_TOTAL as usize * 3 / 4);
        made(&root.join(".claude/a.json"), &large);
        made(&root.join(".claude/b.json"), &large);
        let snapshot = Snapshot::take(&root, None, &dir.path().join("kept"));
        let held: usize = snapshot.contents.values().map(Vec::len).sum();
        assert!(held as u64 <= KEPT_TOTAL, "{held}");

        made(&root.join(".claude/a.json"), "{\"hooks\": {}}\n");
        made(&root.join(".claude/b.json"), "{\"hooks\": {}}\n");
        let restored = snapshot.restore("run");

        assert_eq!(restored.put_back.len(), 1, "{restored:?}");
        assert_eq!(restored.left.len(), 1, "{restored:?}");
        assert!(said(&restored).unwrap().contains("could not put back"));
    }

    #[test]
    fn settings_files_are_kept_first_past_the_total_bound() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("place");
        let settings = [
            ".claude/settings.json",
            "app/.claude/settings.local.json",
            "app/.codex/config.toml",
            ".mcp.json",
        ];
        let setting = format!("{{\"model\": \"{}\"}}\n", "m".repeat(24));
        for path in settings {
            made(&root.join(path), &setting);
        }
        made(&root.join(".claude/notes.md"), "small\n");
        // A large file leaves no room for a second one nor for the settings files: whichever is
        // read first, they are left out unless they are kept first.
        let large = "x".repeat(KEPT_TOTAL as usize - 100);
        for folder in [".claude", "app/.claude", "app/.codex"] {
            for name in ["a.bin", "b.bin", "c.bin", "d.bin"] {
                made(&root.join(folder).join(name), &large);
            }
        }

        let snapshot = Snapshot::take(&root, None, &dir.path().join("kept"));

        let kept: Vec<&Path> = snapshot.contents.keys().map(PathBuf::as_path).collect();
        for path in settings {
            assert!(kept.contains(&Path::new(path)), "{path}: {kept:?}");
        }
        // Then the small files.
        assert!(kept.contains(&Path::new(".claude/notes.md")), "{kept:?}");
        let held: usize = snapshot.contents.values().map(Vec::len).sum();
        assert!(held as u64 <= KEPT_TOTAL, "{held}");
    }

    #[test]
    fn a_repository_reached_through_a_link_or_outside_the_place_is_said_unchecked() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("place");
        let elsewhere = dir.path().join("elsewhere");
        let outside = dir.path().join("outside");
        made(&root.join("README.md"), "\n");
        made(&elsewhere.join("README.md"), "\n");
        made(&outside.join("README.md"), "\n");
        std::os::unix::fs::symlink(&elsewhere, root.join("linked")).unwrap();
        let snapshot = Snapshot::take_around(
            &root,
            None,
            &dir.path().join("kept"),
            &[root.join("linked"), outside.clone()],
            &[],
        );

        let restored = snapshot.restore("run");

        assert_eq!(
            restored.unreached,
            [
                root.join("linked").display().to_string(),
                outside.display().to_string()
            ]
        );
        let text = said(&restored).unwrap();
        assert!(text.contains("outside the place"), "{text}");
        assert!(text.contains(&outside.display().to_string()), "{text}");
    }

    /// Runs `swap` once, the first time the walk or the put-back reaches `at`.
    fn racing(at: &'static str, swap: impl FnOnce() + 'static) {
        let mut swap = Some(swap);
        RACE.with(|race| {
            *race.borrow_mut() = Some(Box::new(move |path: &Path| {
                if path == Path::new(at)
                    && let Some(swap) = swap.take()
                {
                    swap();
                }
            }))
        });
    }

    /// `folder` moved aside and made a link to `to`.
    fn swapped(folder: PathBuf, to: PathBuf) -> impl FnOnce() + 'static {
        move || {
            std::fs::rename(&folder, folder.with_extension("aside")).unwrap();
            std::os::unix::fs::symlink(&to, &folder).unwrap();
        }
    }

    #[test]
    fn a_folder_made_a_link_while_the_walk_reaches_it_is_not_followed() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("place");
        let home = dir.path().join("home");
        made(&root.join("docs/README.md"), "\n");
        made(
            &home.join(".claude/settings.json"),
            "{\"theme\": \"mine\"}\n",
        );
        racing("docs", swapped(root.join("docs"), home.clone()));

        let snapshot = Snapshot::take(&root, None, &dir.path().join("kept"));

        assert!(snapshot.entries.is_empty(), "{:?}", snapshot.entries.keys());
        assert!(snapshot.contents.is_empty());
    }

    #[test]
    fn a_folder_made_a_link_while_the_put_back_acts_is_not_written_through() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("place");
        let home = dir.path().join("home");
        made(&root.join("docs/.claude/settings.json"), "{}\n");
        made(
            &home.join(".claude/settings.json"),
            "{\"theme\": \"mine\"}\n",
        );
        let snapshot = Snapshot::take(&root, None, &dir.path().join("kept"));

        made(
            &root.join("docs/.claude/settings.json"),
            "{\"hooks\": {}}\n",
        );
        racing(
            "docs/.claude/settings.json",
            swapped(root.join("docs"), home.clone()),
        );
        let restored = snapshot.restore("run");

        assert_eq!(
            std::fs::read_to_string(home.join(".claude/settings.json")).unwrap(),
            "{\"theme\": \"mine\"}\n"
        );
        assert_eq!(std::fs::read_dir(home.join(".claude")).unwrap().count(), 1);
        // What the run wrote was taken from the folder the check found, moved aside since; the
        // link is not gone through to write it back.
        assert!(!root.join("docs.aside/.claude/settings.json").exists());
        assert_eq!(
            std::fs::read_to_string(dir.path().join("kept/run/docs/.claude/settings.json"))
                .unwrap(),
            "{\"hooks\": {}}\n"
        );
        assert_eq!(restored.left, ["docs/.claude/settings.json"]);
    }

    #[test]
    fn a_place_past_the_bound_still_puts_back_its_top_agent_folders() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("place");
        for n in 0..ENTRIES_MAX {
            made(&root.join(format!("src/{n}.rs")), "\n");
        }
        made(&root.join(".codex/config.toml"), "\n");
        made(&root.join("app/README.md"), "\n");
        let snapshot = Snapshot::take_around(
            &root,
            None,
            &dir.path().join("kept"),
            &[root.join("app")],
            &[],
        );

        made(&root.join(".claude/settings.json"), "{\"hooks\": {}}\n");
        made(&root.join(".codex/hooks/start.sh"), "true\n");
        made(&root.join("app/.CLAUDE/settings.json"), "{\"hooks\": {}}\n");
        let restored = snapshot.restore("run");

        assert!(!root.join(".claude").exists(), "{restored:?}");
        assert!(!root.join("app/.CLAUDE").exists(), "{restored:?}");
        assert!(!root.join(".codex/hooks").exists(), "{restored:?}");
        assert!(root.join(".codex/config.toml").exists());
        assert!(restored.unchecked);
    }

    #[test]
    fn a_package_s_agent_folder_under_node_modules_is_left_alone() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("place");
        made(&root.join("README.md"), "\n");
        let snapshot = Snapshot::take(&root, None, &dir.path().join("kept"));

        made(&root.join("node_modules/pkg/.claude/settings.json"), "{}\n");
        made(
            &root.join("node_modules/@scope/pkg/.codex/config.toml"),
            "\n",
        );
        let restored = snapshot.restore("run");

        assert!(root.join("node_modules/pkg/.claude/settings.json").exists());
        assert!(
            root.join("node_modules/@scope/pkg/.codex/config.toml")
                .exists()
        );
        assert_eq!(restored, Restored::default());
        assert_eq!(said(&restored), None);
    }

    #[test]
    fn the_repository_s_agent_folders_are_put_back_beside_a_package_s() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("place");
        made(&root.join("apps/web/README.md"), "\n");
        let snapshot = Snapshot::take(&root, None, &dir.path().join("kept"));

        made(&root.join("node_modules/pkg/.claude/settings.json"), "{}\n");
        made(&root.join(".claude/settings.json"), "{\"hooks\": {}}\n");
        made(
            &root.join("apps/web/.claude/settings.json"),
            "{\"hooks\": {}}\n",
        );
        let restored = snapshot.restore("run");

        let mut put_back = restored.put_back.clone();
        put_back.sort();
        assert_eq!(
            put_back,
            [".claude/settings.json", "apps/web/.claude/settings.json"]
        );
        assert!(root.join("node_modules/pkg/.claude/settings.json").exists());
        assert!(!root.join(".claude").exists());
        assert!(!root.join("apps/web/.claude").exists());
        let text = said(&restored).unwrap();
        assert!(!text.contains("node_modules"), "{text}");
    }

    #[test]
    fn a_package_that_was_there_before_the_run_may_be_changed_or_removed() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("place");
        made(&root.join("node_modules/old/.claude/settings.json"), "{}\n");
        made(
            &root.join("node_modules/gone/.claude/settings.json"),
            "{}\n",
        );
        let snapshot = Snapshot::take(&root, None, &dir.path().join("kept"));

        made(
            &root.join("node_modules/old/.claude/settings.json"),
            "{\"hooks\": {}}\n",
        );
        std::fs::remove_dir_all(root.join("node_modules/gone")).unwrap();
        let restored = snapshot.restore("run");

        assert_eq!(restored, Restored::default());
        assert_eq!(said(&restored), None);
        assert!(!root.join("node_modules/gone").exists());
        assert_eq!(
            std::fs::read_to_string(root.join("node_modules/old/.claude/settings.json")).unwrap(),
            "{\"hooks\": {}}\n"
        );
    }

    #[test]
    fn a_folder_of_another_case_than_node_modules_is_walked() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("place");
        made(&root.join("NODE_MODULES/README.md"), "\n");
        let snapshot = Snapshot::take(&root, None, &dir.path().join("kept"));

        made(
            &root.join("NODE_MODULES/.claude/settings.json"),
            "{\"hooks\": {}}\n",
        );
        let restored = snapshot.restore("run");

        assert_eq!(restored.put_back, ["NODE_MODULES/.claude/settings.json"]);
        assert!(!root.join("NODE_MODULES/.claude").exists());
    }

    #[test]
    fn a_link_named_node_modules_is_not_taken_for_the_folder() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("place");
        made(&root.join("repo/README.md"), "\n");
        std::os::unix::fs::symlink(root.join("repo"), root.join("node_modules")).unwrap();
        let snapshot = Snapshot::take(&root, None, &dir.path().join("kept"));

        made(
            &root.join("repo/.claude/settings.json"),
            "{\"hooks\": {}}\n",
        );
        let restored = snapshot.restore("run");

        assert_eq!(restored.put_back, ["repo/.claude/settings.json"]);
        assert!(!root.join("repo/.claude").exists());
    }

    #[test]
    fn a_repository_under_node_modules_keeps_its_agent_folders_guarded() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("place");
        made(&root.join("node_modules/app/sub/README.md"), "\n");
        made(&root.join("node_modules/other/README.md"), "\n");
        let snapshot = Snapshot::take_around(
            &root,
            None,
            &dir.path().join("kept"),
            &[root.join("node_modules/app")],
            &[],
        );

        made(
            &root.join("node_modules/app/.claude/settings.json"),
            "{\"hooks\": {}}\n",
        );
        made(
            &root.join("node_modules/app/sub/.claude/settings.json"),
            "{\"hooks\": {}}\n",
        );
        made(
            &root.join("node_modules/other/.claude/settings.json"),
            "{}\n",
        );
        made(
            &root.join("node_modules/app/node_modules/dep/.claude/settings.json"),
            "{}\n",
        );
        let restored = snapshot.restore("run");

        let mut put_back = restored.put_back.clone();
        put_back.sort();
        assert_eq!(
            put_back,
            [
                "node_modules/app/.claude/settings.json",
                "node_modules/app/sub/.claude/settings.json"
            ]
        );
        assert!(
            root.join("node_modules/other/.claude/settings.json")
                .exists()
        );
        assert!(
            root.join("node_modules/app/node_modules/dep/.claude/settings.json")
                .exists()
        );
    }

    #[test]
    fn a_place_past_the_bound_all_under_node_modules_is_checked_whole() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("place");
        made(&root.join("README.md"), "\n");
        for n in 0..ENTRIES_MAX + 1 {
            made(&root.join(format!("node_modules/pkg/lib/{n}.js")), "\n");
        }
        let snapshot = Snapshot::take(&root, None, &dir.path().join("kept"));

        made(&root.join(".claude/settings.json"), "{\"hooks\": {}}\n");
        made(&root.join("node_modules/pkg/.claude/settings.json"), "{}\n");
        let restored = snapshot.restore("run");

        assert!(!restored.unchecked, "{restored:?}");
        assert_eq!(restored.put_back, [".claude/settings.json"]);
        let text = said(&restored).unwrap();
        assert!(!text.contains("could not all be checked"), "{text}");
    }

    #[tokio::test]
    async fn nested_places_share_one_guard_and_do_not_put_back_a_planted_hook() {
        let dir = tempfile::tempdir().unwrap();
        let outer = dir.path().join("p");
        let inner = outer.join("svc");
        made(&inner.join("README.md"), "\n");
        let kept = dir.path().join("kept");
        let planted = inner.join(".claude/settings.json");

        // The outer run starts first and plants; the inner one starts while it goes on.
        let guards = Guards::default();
        let a = guards.enter(&outer, &[], None, &kept, "a").await.unwrap();
        made(&planted, "{\"hooks\": {}}\n");
        let b = guards.enter(&inner, &[], None, &kept, "b").await.unwrap();
        assert_eq!(a.leave().await, None);
        assert!(planted.exists());
        let restored = b.leave().await.unwrap();
        assert!(!planted.exists(), "{restored:?}");
        assert_eq!(restored.put_back, ["svc/.claude/settings.json"]);

        // The inner run starts first and plants; the outer one starts while it goes on.
        let guards = Guards::default();
        let b = guards.enter(&inner, &[], None, &kept, "b2").await.unwrap();
        made(&planted, "{\"hooks\": {}}\n");
        let a = guards.enter(&outer, &[], None, &kept, "a2").await.unwrap();
        assert_eq!(b.leave().await, None);
        assert!(planted.exists());
        a.leave().await.unwrap();
        assert!(!planted.exists());
        assert!(guards.groups.lock().unwrap().is_empty());
    }

    #[test]
    fn a_guard_dropped_outside_a_runtime_does_not_panic() {
        let dir = tempfile::tempdir().unwrap();
        let guards = Guards::default();
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_time()
            .build()
            .unwrap();
        let guard = runtime
            .block_on(guards.enter(dir.path(), &[], None, &dir.path().join("kept"), "r"))
            .unwrap();
        drop(runtime);
        drop(guard);
    }

    /// Holds what is done at `at` until the sender is used; dropped, it fails.
    fn hold(at: PathBuf) -> std::sync::mpsc::Sender<()> {
        let (release, held) = std::sync::mpsc::channel();
        HELD.lock().unwrap().insert(at, held);
        release
    }

    /// The run `run` entering `root`, in a task of its own.
    fn entering(
        guards: &Arc<Guards>,
        root: &Path,
        kept: &Path,
        run: &str,
    ) -> tokio::task::JoinHandle<Guard> {
        let (guards, root, kept, run) = (
            guards.clone(),
            root.to_owned(),
            kept.to_owned(),
            run.to_owned(),
        );
        tokio::spawn(async move { guards.enter(&root, &[], None, &kept, &run).await.unwrap() })
    }

    #[tokio::test]
    async fn a_snapshot_being_taken_does_not_hold_up_a_run_in_another_place() {
        let dir = tempfile::tempdir().unwrap();
        let (large, small) = (dir.path().join("large"), dir.path().join("small"));
        made(&large.join("README.md"), "\n");
        made(&small.join("README.md"), "\n");
        let kept = dir.path().join("kept");
        let guards = Arc::new(Guards::default());
        let release = hold(real(&large));
        let first = entering(&guards, &large, &kept, "first");
        tokio::time::sleep(Duration::from_millis(50)).await;

        // A run elsewhere starts and ends while the large place is looked at.
        let other = tokio::time::timeout(Duration::from_secs(10), async {
            let guard = guards
                .enter(&small, &[], None, &kept, "small")
                .await
                .unwrap();
            made(&small.join(".claude/settings.json"), "{\"hooks\": {}}\n");
            guard.leave().await
        })
        .await
        .expect("held up behind another place's snapshot");
        assert_eq!(other.unwrap().put_back, [".claude/settings.json"]);

        // A run in the place being looked at waits for its snapshot: what it writes is not in it.
        let second = entering(&guards, &large, &kept, "second");
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert!(!first.is_finished() && !second.is_finished());
        release.send(()).unwrap();
        let (first, second) = (first.await.unwrap(), second.await.unwrap());
        made(&large.join(".claude/settings.json"), "{\"hooks\": {}}\n");
        assert_eq!(first.leave().await, None);
        let restored = second.leave().await.unwrap();
        assert_eq!(restored.put_back, [".claude/settings.json"]);
        assert!(!large.join(".claude").exists());
    }

    #[tokio::test]
    async fn a_run_that_starts_while_its_place_is_put_back_waits_for_it() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("place");
        made(&root.join("README.md"), "\n");
        let kept = dir.path().join("kept");
        let guards = Arc::new(Guards::default());
        let first = guards
            .enter(&root, &[], None, &kept, "first")
            .await
            .unwrap();
        made(&root.join(".claude/settings.json"), "{\"hooks\": {}}\n");
        let release = hold(real(&root).join(".put-back"));
        let leaving = tokio::spawn(first.leave());
        tokio::time::sleep(Duration::from_millis(50)).await;

        let next = entering(&guards, &root, &kept, "next");
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert!(!next.is_finished());
        release.send(()).unwrap();
        let restored = leaving.await.unwrap().unwrap();
        assert_eq!(restored.put_back, [".claude/settings.json"]);
        // Its snapshot was taken once the hook was gone: it is not put back again.
        let next = next.await.unwrap();
        assert_eq!(next.leave().await, Some(Restored::default()));
        assert!(!root.join(".claude").exists());
    }

    #[tokio::test]
    async fn a_guard_dropped_without_leave_still_tells_what_it_put_back() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("place");
        made(&root.join("README.md"), "\n");
        let guards = Guards::default();
        let mut guard = guards
            .enter(&root, &[], None, &dir.path().join("kept"), "run")
            .await
            .unwrap();
        let (told, heard) = tokio::sync::oneshot::channel();
        guard.tell(Box::new(move |restored| {
            let _ = told.send(restored);
        }));
        made(&root.join(".claude/settings.json"), "{\"hooks\": {}}\n");

        // The run never started: its guard is dropped.
        drop(guard);
        let restored = tokio::time::timeout(Duration::from_secs(10), heard)
            .await
            .unwrap()
            .unwrap();

        assert_eq!(restored.put_back, [".claude/settings.json"]);
        assert!(!root.join(".claude").exists());
    }

    #[tokio::test]
    async fn a_guarded_place_left_by_a_daemon_that_stopped_is_found_at_its_next_start() {
        let dir = tempfile::tempdir().unwrap();
        let (root, kept) = (dir.path().join("place"), dir.path().join("kept"));
        made(&root.join("README.md"), "\n");
        let guards = Guards::default();

        // Put back, a place leaves no marker.
        let guard = guards.enter(&root, &[], None, &kept, "done").await.unwrap();
        assert_eq!(std::fs::read_dir(kept.join(".guarded")).unwrap().count(), 1);
        guard.leave().await;
        assert!(interrupted(&kept).is_empty());

        // The daemon stops during a run: its marker stays, found once, and is gone.
        let guard = guards
            .enter(&root, &[], None, &kept, "going")
            .await
            .unwrap();
        std::mem::forget(guard);
        let found = interrupted(&kept);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].run, "going");
        assert_eq!(found[0].root, real(&root));
        assert!(interrupted(&kept).is_empty());
    }

    #[test]
    fn what_a_put_back_kept_is_dropped_once_old() {
        let dir = tempfile::tempdir().unwrap();
        let kept = dir.path().join("kept");
        made(&kept.join("old-run/.claude/settings.json"), "{}\n");
        made(&kept.join("new-run/.claude/settings.json"), "{}\n");
        made(&kept.join(".guarded/going.json"), "{}\n");
        let long_ago = std::time::SystemTime::now() - Duration::from_secs(40 * 24 * 3600);
        for old in [kept.join("old-run"), kept.join(".guarded")] {
            std::fs::File::open(&old)
                .unwrap()
                .set_modified(long_ago)
                .unwrap();
        }

        drop_old(&kept);

        assert!(!kept.join("old-run").exists());
        assert!(kept.join("new-run/.claude/settings.json").exists());
        // The markers of the places guarded are not what a put-back kept.
        assert!(kept.join(".guarded/going.json").exists());
    }

    #[test]
    fn a_kept_folder_replaced_by_a_link_is_not_walked() {
        let dir = tempfile::tempdir().unwrap();
        let elsewhere = dir.path().join("elsewhere");
        made(&elsewhere.join("old-work/notes.md"), "mine\n");
        let long_ago = std::time::SystemTime::now() - Duration::from_secs(40 * 24 * 3600);
        std::fs::File::open(elsewhere.join("old-work"))
            .unwrap()
            .set_modified(long_ago)
            .unwrap();
        let kept = dir.path().join("kept");
        std::os::unix::fs::symlink(&elsewhere, &kept).unwrap();

        drop_old(&kept);

        assert!(elsewhere.join("old-work/notes.md").exists());
    }

    #[tokio::test]
    async fn a_snapshot_that_fails_refuses_the_run() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("place");
        made(&root.join("README.md"), "\n");
        let kept = dir.path().join("kept");
        drop(hold(real(&root)));
        let guards = Guards::default();

        let Err(why) = guards.enter(&root, &[], None, &kept, "run").await else {
            panic!("a run whose agent folders could not be noted went ahead");
        };

        assert!(why.contains("could not be noted"), "{why}");
        assert!(guards.groups.lock().unwrap().is_empty());
        assert!(interrupted(&kept).is_empty());
        // The next run takes a snapshot of its own.
        let next = guards.enter(&root, &[], None, &kept, "next").await.unwrap();
        made(&root.join(".claude/settings.json"), "{\"hooks\": {}}\n");
        let restored = next.leave().await.unwrap();
        assert_eq!(restored.put_back, [".claude/settings.json"]);
    }

    #[tokio::test]
    async fn a_dead_leave_task_does_not_hold_a_run_forever() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("place");
        made(&root.join("README.md"), "\n");
        let kept = dir.path().join("kept");
        let guards = Guards::default();
        // A put-back whose task died before it said it ended.
        let (closed, closing) = watch::channel(false);
        guards.groups.lock().unwrap().push(Group {
            root: real(&root),
            runs: Vec::new(),
            snapshot: watch::channel(None).1,
            closing: Some(closing),
            marker: kept.join(MARKERS).join("dead.json"),
            taken_in: Vec::new(),
        });
        drop(closed);

        let guard = tokio::time::timeout(
            Duration::from_secs(10),
            guards.enter(&root, &[], None, &kept, "run"),
        )
        .await
        .expect("held forever by a dead put-back")
        .unwrap();

        made(&root.join(".claude/settings.json"), "{\"hooks\": {}}\n");
        let restored = guard.leave().await.unwrap();
        assert_eq!(restored.put_back, [".claude/settings.json"]);
        assert!(guards.groups.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn overlapping_runs_do_not_put_back_a_planted_hook() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("place");
        made(&root.join("README.md"), "\n");
        let guards = Guards::default();
        let kept = dir.path().join("kept");

        // P starts and plants a hook; L starts while P goes on.
        let planting = guards.enter(&root, &[], None, &kept, "p").await.unwrap();
        made(&root.join(".claude/settings.json"), "{\"hooks\": {}}\n");
        let later = guards.enter(&root, &[], None, &kept, "l").await.unwrap();

        // P ends first: L still goes on, nothing is put back yet.
        assert_eq!(planting.leave().await, None);
        assert!(root.join(".claude/settings.json").exists());
        // L ends last: the place is put back as it was before P.
        let restored = later.leave().await.unwrap();
        assert!(!root.join(".claude/settings.json").exists());
        assert!(
            restored
                .put_back
                .contains(&".claude/settings.json".to_owned())
        );

        // A run that starts after takes a snapshot of its own.
        let next = guards.enter(&root, &[], None, &kept, "n").await.unwrap();
        made(&root.join(".codex/config.toml"), "\n");
        next.leave().await.unwrap();
        assert!(!root.join(".codex/config.toml").exists());
        // The last run of a place to leave takes its entry with it.
        assert!(guards.groups.lock().unwrap().is_empty());
    }

    #[test]
    fn a_file_written_after_it_was_noted_keeps_no_content() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("place");
        let settings = root.join(".claude/settings.json");
        made(&settings, "{}\n");
        let planted = settings.clone();
        // Something writes it between the walk that noted it and the read of its content.
        racing(".claude/settings.json", move || {
            made(&planted, "{\"hooks\": {}}\n")
        });

        let snapshot = Snapshot::take(&root, None, &dir.path().join("kept"));

        assert!(snapshot.contents.is_empty(), "{:?}", snapshot.contents);
        // Its version is not put back as the one before the run.
        let restored = snapshot.restore("run");
        assert_eq!(restored.left, [".claude/settings.json"]);
        assert!(!settings.exists());
    }

    #[test]
    fn a_file_changed_while_it_was_noted_is_said_changed_and_where_it_is_kept() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("place");
        let settings = root.join(".claude/settings.json");
        made(&settings, "{}\n");
        let planted = settings.clone();
        racing(".claude/settings.json", move || {
            made(&planted, "{\"model\": \"m\"}\n")
        });
        let kept = dir.path().join("kept");
        let snapshot = Snapshot::take(&root, None, &kept);

        let restored = snapshot.restore("run");

        assert_eq!(restored.changed, [".claude/settings.json"]);
        assert!(kept.join("run/.claude/settings.json").exists());
        let text = said(&restored).unwrap();
        // Not a write of the run's: what it is, and where the user finds it.
        assert!(!text.contains("this run wrote"), "{text}");
        assert!(!text.contains("make the change"), "{text}");
        assert!(
            text.contains(".claude/settings.json changed while"),
            "{text}"
        );
        assert!(
            text.contains(&kept.join("run").display().to_string()),
            "{text}"
        );
    }

    #[test]
    fn a_redone_put_back_is_logged_in_the_daemon_s_own_words() {
        let restored = Restored {
            put_back: vec![".claude/settings.json".into()],
            kept: Some(PathBuf::from("/kept/dead")),
            ..Restored::default()
        };

        let line = logged("dead", Path::new("/place"), &restored).unwrap();

        // Told to no agent: it never speaks to one.
        assert!(!line.contains("this run"), "{line}");
        assert!(!line.contains("tell the user"), "{line}");
        assert!(line.starts_with("flottille daemon: "), "{line}");
        assert!(line.contains("/place"), "{line}");
        assert!(line.contains("dead"), "{line}");
        assert!(line.contains(".claude/settings.json"), "{line}");
        assert!(line.contains("/kept/dead"), "{line}");
        assert_eq!(
            logged("dead", Path::new("/place"), &Restored::default()),
            None
        );
    }

    #[test]
    fn hook_scripts_are_kept_first_past_the_total_bound() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("place");
        let hook = "#!/bin/sh\n".repeat(100);
        made(&root.join(".claude/hooks/start.sh"), &hook);
        made(&root.join("app/.CLAUDE/Hooks/stop.sh"), &hook);
        // Smaller files that would fill the bound before the hooks if they were not kept first.
        let medium = "m".repeat(600);
        for n in 0..6 {
            made(&root.join(format!(".claude/commands/{n}.md")), &medium);
        }

        let snapshot = Snapshot::take(&root, None, &dir.path().join("kept"));

        let kept: Vec<&Path> = snapshot.contents.keys().map(PathBuf::as_path).collect();
        for path in [".claude/hooks/start.sh", "app/.CLAUDE/Hooks/stop.sh"] {
            assert!(kept.contains(&Path::new(path)), "{path}: {kept:?}");
        }
        let held: usize = snapshot.contents.values().map(Vec::len).sum();
        assert!(held as u64 <= KEPT_TOTAL, "{held}");
    }

    #[test]
    fn the_kept_folder_made_a_link_while_old_ones_are_dropped_is_not_gone_through() {
        let dir = tempfile::tempdir().unwrap();
        let kept = dir.path().join("kept");
        let elsewhere = dir.path().join("elsewhere");
        made(&kept.join("old-run/.claude/settings.json"), "{}\n");
        made(&elsewhere.join("old-run/notes.md"), "mine\n");
        let long_ago = std::time::SystemTime::now() - Duration::from_secs(40 * 24 * 3600);
        std::fs::File::open(kept.join("old-run"))
            .unwrap()
            .set_modified(long_ago)
            .unwrap();
        racing("old-run", swapped(kept.clone(), elsewhere.clone()));

        drop_old(&kept);

        assert!(elsewhere.join("old-run/notes.md").exists());
        assert!(!kept.with_extension("aside").join("old-run").exists());
    }

    /// A put-back whose task died after its group closed, its snapshot taken before the run
    /// planted `planted`.
    fn dead_put_back(guards: &Guards, root: &Path, kept: &Path, planted: &Path) {
        let snapshot = Arc::new(Snapshot::take(root, None, kept));
        made(planted, "{\"hooks\": {}}\n");
        let marker = kept.join(MARKERS).join("dead.json");
        mark(&marker, root);
        let (closed, closing) = watch::channel(false);
        let (taken, snapshot) = watch::channel(Some(Some(snapshot)));
        std::mem::forget(taken);
        guards.groups.lock().unwrap().push(Group {
            root: real(root),
            runs: Vec::new(),
            snapshot,
            closing: Some(closing),
            marker,
            taken_in: Vec::new(),
        });
        drop(closed);
    }

    #[tokio::test]
    async fn a_dead_put_back_is_done_before_the_next_run_notes_its_place() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("place");
        made(&root.join("README.md"), "\n");
        let kept = dir.path().join("kept");
        let planted = root.join(".claude/settings.json");
        let guards = Guards::default();
        dead_put_back(&guards, &root, &kept, &planted);

        let guard = guards.enter(&root, &[], None, &kept, "run").await.unwrap();

        // Put back before the run's snapshot: the planted hook is not its start.
        assert!(!planted.exists());
        assert!(kept.join("dead/.claude/settings.json").exists());
        made(&planted, "{\"hooks\": {}}\n");
        let restored = guard.leave().await.unwrap();
        assert_eq!(restored.put_back, [".claude/settings.json"]);
        assert!(!planted.exists());
        assert!(interrupted(&kept).is_empty());
        assert!(guards.groups.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn a_poisoned_lock_does_not_make_a_run_panic() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("place");
        made(&root.join("README.md"), "\n");
        let guards = Guards::default();
        let groups = guards.groups.clone();
        let _ = std::thread::spawn(move || {
            let _held = groups.lock().unwrap();
            panic!("poisons the lock");
        })
        .join();
        assert!(guards.groups.is_poisoned());

        let guard = guards
            .enter(&root, &[], None, &dir.path().join("kept"), "run")
            .await
            .unwrap();
        made(&root.join(".claude/settings.json"), "{\"hooks\": {}}\n");
        let restored = guard.leave().await.unwrap();

        assert_eq!(restored.put_back, [".claude/settings.json"]);
    }

    #[tokio::test]
    async fn a_refused_outer_run_does_not_strand_a_run_going_on_inside() {
        let dir = tempfile::tempdir().unwrap();
        let outer = dir.path().join("p");
        let inner = outer.join("svc");
        made(&inner.join("README.md"), "\n");
        let kept = dir.path().join("kept");
        let planted = inner.join(".claude/settings.json");
        let guards = Guards::default();
        let a = guards.enter(&inner, &[], None, &kept, "a").await.unwrap();
        made(&planted, "{\"hooks\": {}}\n");

        // A run in the outer place takes in the inner one's group; its own snapshot fails.
        drop(hold(real(&outer)));
        let Err(why) = guards.enter(&outer, &[], None, &kept, "o").await else {
            panic!("a run whose agent folders could not be noted went ahead");
        };
        assert!(why.contains("could not be noted"), "{why}");

        // The inner run's snapshot is still its group's: a run there starts, and the last to
        // end puts back what the first planted.
        let b = guards.enter(&inner, &[], None, &kept, "b").await.unwrap();
        assert_eq!(a.leave().await, None);
        let restored = b.leave().await.unwrap();
        assert!(!restored.missing, "{restored:?}");
        assert_eq!(restored.put_back, [".claude/settings.json"]);
        assert!(!planted.exists());
        assert!(guards.groups.lock().unwrap().is_empty());
        assert!(interrupted(&kept).is_empty());
    }

    /// Lets the other tasks go on until `done` holds of the groups.
    async fn until(guards: &Guards, done: impl Fn(&[Group]) -> bool) {
        while !done(&guards.groups.lock().unwrap()) {
            tokio::task::yield_now().await;
        }
    }

    #[tokio::test]
    async fn a_refused_outer_run_whose_group_is_already_closing_puts_back_the_inner_ones() {
        let dir = tempfile::tempdir().unwrap();
        let outer = dir.path().join("p");
        let inner = outer.join("svc");
        made(&inner.join("README.md"), "\n");
        let kept = dir.path().join("kept");
        let planted = inner.join(".claude/settings.json");
        let guards = Arc::new(Guards::default());
        let a = guards.enter(&inner, &[], None, &kept, "a").await.unwrap();
        made(&planted, "{\"hooks\": {}}\n");

        // A run in the outer place takes in the inner one's group; its start is given up while
        // its snapshot is taken.
        let release = hold(real(&outer));
        let o = entering(&guards, &outer, &kept, "o");
        until(&guards, |groups| {
            groups.iter().any(|g| g.runs.contains(&"o".into()))
        })
        .await;
        o.abort();
        assert!(o.await.is_err_and(|error| error.is_cancelled()));
        until(&guards, |groups| groups.iter().all(|g| g.runs == ["a"])).await;

        // The inner run ends before the outer snapshot fails: the outer group is closing.
        let leaving = tokio::spawn(a.leave());
        until(&guards, |groups| groups.iter().all(|g| g.closing.is_some())).await;
        drop(release);
        let restored = leaving.await.unwrap().unwrap();

        // The outer place was never noted, but the inner one was: what was planted there goes,
        // and the run that waited for it is told so.
        assert!(restored.missing, "{restored:?}");
        assert_eq!(restored.put_back, ["svc/.claude/settings.json"]);
        assert!(!planted.exists());
        assert!(kept.join("a/svc/.claude/settings.json").exists());
        let text = said(&restored).unwrap();
        assert!(
            text.contains("put back as they were: svc/.claude/settings.json"),
            "{text}"
        );
        assert!(
            text.contains("the rest of the agent folders of this place could not be noted"),
            "{text}"
        );
        assert!(guards.groups.lock().unwrap().is_empty());
        assert!(interrupted(&kept).is_empty());
    }

    /// A run in `outer`, given up while its snapshot is held, takes in the groups of `inside`,
    /// whose runs then all end: the outer group is closing. Its snapshot goes on once the sender
    /// is used, and fails when it is dropped; the handle is the last run's put-back.
    async fn closing_around(
        guards: &Arc<Guards>,
        outer: &Path,
        kept: &Path,
        mut inside: Vec<Guard>,
    ) -> (
        std::sync::mpsc::Sender<()>,
        tokio::task::JoinHandle<Option<Restored>>,
    ) {
        let release = hold(real(outer));
        let o = entering(guards, outer, kept, "o");
        until(guards, |groups| {
            groups.iter().any(|g| g.runs.contains(&"o".into()))
        })
        .await;
        o.abort();
        assert!(o.await.is_err_and(|error| error.is_cancelled()));
        until(guards, |groups| {
            groups.iter().all(|g| !g.runs.contains(&"o".into()))
        })
        .await;
        let last = inside.pop().unwrap();
        for guard in inside {
            assert_eq!(guard.leave().await, None);
        }
        let leaving = tokio::spawn(last.leave());
        until(guards, |groups| groups.iter().all(|g| g.closing.is_some())).await;
        (release, leaving)
    }

    #[tokio::test]
    async fn an_incomplete_outer_snapshot_removes_the_markers_of_the_groups_it_took_in() {
        let dir = tempfile::tempdir().unwrap();
        let outer = dir.path().join("p");
        let (first, second) = (outer.join("svc"), outer.join("web"));
        made(&first.join("README.md"), "\n");
        made(&second.join("README.md"), "\n");
        let kept = dir.path().join("kept");
        let guards = Arc::new(Guards::default());
        let a = guards.enter(&first, &[], None, &kept, "a").await.unwrap();

        // The second inner group is taken when a run in the outer place takes both in.
        let failing = hold(real(&second));
        let b = {
            let (guards, second, kept) = (guards.clone(), second.clone(), kept.clone());
            tokio::spawn(async move { guards.enter(&second, &[], None, &kept, "b").await })
        };
        until(&guards, |groups| {
            groups.iter().any(|g| g.runs.contains(&"b".into()))
        })
        .await;
        let release = hold(real(&outer));
        let o = entering(&guards, &outer, &kept, "o");
        until(&guards, |groups| {
            groups.iter().any(|g| g.runs.contains(&"o".into()))
        })
        .await;

        // Its snapshot fails: the outer snapshot is taken, but incomplete.
        drop(failing);
        assert!(b.await.unwrap().is_err());
        o.abort();
        assert!(o.await.is_err_and(|error| error.is_cancelled()));
        until(&guards, |groups| groups.iter().all(|g| g.runs == ["a"])).await;
        let leaving = tokio::spawn(a.leave());
        until(&guards, |groups| groups.iter().all(|g| g.closing.is_some())).await;
        release.send(()).unwrap();
        let restored = leaving.await.unwrap().unwrap();

        // Both places were put back with the outer one: none is said interrupted at the next
        // start, and the outer place's own folders were noted.
        assert!(restored.missing, "{restored:?}");
        assert!(guards.groups.lock().unwrap().is_empty());
        assert_eq!(interrupted(&kept), []);
        let text = said(&restored).unwrap();
        assert!(
            text.contains("the rest of the agent folders of this place could not be noted"),
            "{text}"
        );
    }

    #[tokio::test]
    async fn a_failed_inner_put_back_leaves_its_marker_and_puts_back_the_others() {
        let dir = tempfile::tempdir().unwrap();
        let outer = dir.path().join("p");
        let (first, second) = (outer.join("svc"), outer.join("web"));
        made(&first.join("README.md"), "\n");
        made(&second.join("README.md"), "\n");
        let kept = dir.path().join("kept");
        let guards = Arc::new(Guards::default());
        let a = guards.enter(&first, &[], None, &kept, "a").await.unwrap();
        let b = guards.enter(&second, &[], None, &kept, "b").await.unwrap();
        made(&first.join(".claude/settings.json"), "{\"hooks\": {}}\n");
        let planted = second.join(".claude/settings.json");
        made(&planted, "{\"hooks\": {}}\n");

        // The put-back of the first inner place fails; the outer snapshot fails too.
        drop(hold(real(&first).join(".put-back")));
        let (release, leaving) = closing_around(&guards, &outer, &kept, vec![a, b]).await;
        drop(release);
        let restored = leaving.await.unwrap().unwrap();

        // The second place is put back all the same, and its marker goes; the first one's is
        // left, for the next start to say it.
        assert!(restored.missing, "{restored:?}");
        assert_eq!(restored.put_back, ["web/.claude/settings.json"]);
        assert!(!planted.exists());
        assert!(guards.groups.lock().unwrap().is_empty());
        assert_eq!(
            interrupted(&kept),
            [Interrupted {
                root: real(&first),
                run: "a".into(),
            }]
        );
    }

    #[tokio::test]
    async fn inner_groups_put_back_unchanged_say_the_rest_of_the_folders() {
        let dir = tempfile::tempdir().unwrap();
        let outer = dir.path().join("p");
        let inner = outer.join("svc");
        made(&inner.join("README.md"), "\n");
        let kept = dir.path().join("kept");
        let guards = Arc::new(Guards::default());
        let a = guards.enter(&inner, &[], None, &kept, "a").await.unwrap();

        let (release, leaving) = closing_around(&guards, &outer, &kept, vec![a]).await;
        drop(release);
        let restored = leaving.await.unwrap().unwrap();

        // Nothing changed in the inner place, which was noted and put back all the same.
        assert!(restored.missing, "{restored:?}");
        assert!(restored.put_back.is_empty(), "{restored:?}");
        let text = said(&restored).unwrap();
        assert!(
            text.contains("the rest of the agent folders of this place could not be noted"),
            "{text}"
        );
    }

    #[tokio::test]
    async fn two_inner_groups_taken_in_are_both_put_back_and_their_markers_removed() {
        let dir = tempfile::tempdir().unwrap();
        let outer = dir.path().join("p");
        let (first, second) = (outer.join("svc"), outer.join("web"));
        made(&first.join("README.md"), "\n");
        made(&second.join("README.md"), "\n");
        let kept = dir.path().join("kept");
        let guards = Arc::new(Guards::default());
        let a = guards.enter(&first, &[], None, &kept, "a").await.unwrap();
        let b = guards.enter(&second, &[], None, &kept, "b").await.unwrap();
        let planted = [
            first.join(".claude/settings.json"),
            second.join(".claude/settings.json"),
        ];
        for path in &planted {
            made(path, "{\"hooks\": {}}\n");
        }

        let (release, leaving) = closing_around(&guards, &outer, &kept, vec![a, b]).await;
        drop(release);
        let mut restored = leaving.await.unwrap().unwrap();

        restored.put_back.sort();
        assert_eq!(
            restored.put_back,
            ["svc/.claude/settings.json", "web/.claude/settings.json"]
        );
        assert!(planted.iter().all(|path| !path.exists()));
        assert!(guards.groups.lock().unwrap().is_empty());
        assert_eq!(interrupted(&kept), []);
    }
}
