//! What a push the gate let through reads, and so runs, outside the sandbox (`docs/vault.md`, "The
//! runtime folder"): the user's `ssh` configuration and their own git settings. Both
//! are read-only to every confined command, in its private mount namespace (`mounts.rs`): `~/.ssh`
//! whole, the files of the user's git settings that were there at the daemon's start with those
//! they include, and each folder on the way to them that a command could otherwise rename kept
//! where it is (bound onto itself: a mount point is not moved or removed).
//!
//! What that cannot hold is not protected file by file: the user's SSH agent is then lent to no
//! push, and a push over SSH is refused, the reason said by `flottille doctor` and the push. It is
//! judged at each push, from the files as they are then: a configuration that reaches outside
//! `~/.ssh` (an `Include` of another folder, a link, a hard link, a program it runs), git settings
//! that include a file not protected since the start, a file protected at the start that is no
//! longer the one at its path, another mount of the same files, a kernel that gives no namespace.
//! Nothing here protects by reading the configuration: reading it only decides whether to lend.
//!
//! A run in Full is confined in no way (`docs/tools.md`, "In Full, a run is the user's own"): it
//! writes `~/.ssh` and the git settings as the user does, and what it writes outlives it. A
//! later push in Ask or Auto still reads them as here, each time: what `ssh`'s configuration
//! runs is refused, the credential helpers are those found at the start, the hooks, the
//! transports, the `ssh` command and the programs a transport names are the daemon's own, and a
//! program of `~/.ssh` the user's `ssh` command names runs only as it was at the start.

use std::ffi::{OsStr, OsString};
use std::os::unix::fs::MetadataExt;
use std::path::{Component, Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError, RwLock};

/// The variable that plays the account's home (what `ssh` reads `~` as), read by a test build
/// only: the tests' daemon is given its own, never the machine's `~/.ssh`.
const ACCOUNT_HOME: &str = "FLOTTILLE_TEST_ACCOUNT_HOME";

/// The variable that plays a kernel without Landlock, read by a test build only.
const NO_LANDLOCK: &str = "FLOTTILLE_TEST_NO_LANDLOCK";

/// What `ssh` runs a program, or loads one, for.
const RUNNING: [&str; 6] = [
    "proxycommand",
    "localcommand",
    "knownhostscommand",
    "pkcs11provider",
    "securitykeyprovider",
    "xauthlocation",
];

/// `ssh`'s short options that take a value (its `getopt` list).
const SSH_VALUED: &str = "bceilmopBDEFIJLOPQRSWw";

/// Keys of an `-o` that share a connection or forward the agent, besides those that run a
/// program: [`crate::git::SSH_OPTIONS`] sets them first, a later one is refused to say so.
const SHARING: [&str; 5] = [
    "controlmaster",
    "controlpath",
    "controlpersist",
    "forwardagent",
    "include",
];

/// Why a short flag of the user's `ssh` command is refused.
fn ssh_flag(letter: char) -> Result<(), String> {
    match letter {
        'A' => Err("has -A, which forwards the user's agent to the host: leave it out".into()),
        'M' => Err("has -M, which shares the connection with any run: leave it out".into()),
        _ => Ok(()),
    }
}

/// Why a short option of the user's `ssh` command, with its value, is refused.
fn ssh_option(letter: char, value: &str) -> Result<(), String> {
    match letter {
        'F' if value == "/dev/null" => Ok(()),
        'F' | 'I' => Err(format!(
            "has -{letter}, which makes ssh read a file Flottille does not keep: put what it \
             says in ~/.ssh/config"
        )),
        'S' => Err("has -S, which shares the connection with any run: leave it out".into()),
        'o' => {
            let key = value
                .split('=')
                .next()
                .unwrap_or_default()
                .to_ascii_lowercase();
            if RUNNING.contains(&key.as_str()) || key == "match" {
                return Err(format!(
                    "runs a program (-o {value}), which a run may have written"
                ));
            }
            match SHARING.contains(&key.as_str()) {
                true => Err(format!(
                    "has -o {value}, which shares the connection or the agent, or reads a \
                     file Flottille does not keep: leave it out"
                )),
                false => Ok(()),
            }
        }
        _ => Ok(()),
    }
}

/// The entries of `~/.ssh` looked at, at most: a folder holding more is not judged.
const ENTRIES_MAX: usize = 10_000;
/// How deep `Include`s go, as `ssh` reads them.
const INCLUDES_MAX: usize = 16;
/// The bytes of a configuration file read, at most.
const CONFIG_MAX: u64 = 1024 * 1024;

/// What the daemon found at its start. Which folders are kept is worked out again when the user
/// adds or removes a project ([`work_changed`]), and nothing else.
#[derive(Clone)]
struct Found {
    /// The account's home, which `ssh` reads `~` as (not `HOME`).
    account: PathBuf,
    /// `HOME`, which git and the shell read `~` as.
    home: Option<PathBuf>,
    /// `<account>/.ssh`, when it is a folder.
    ssh: PathBuf,
    /// The files of the user's git settings that were there, in the order git reads them.
    settings: Vec<Setting>,
    /// The folders that hold a link on the way to those files, kept read-only to every confined
    /// command (and so in `read_only`): no run re-points a link there.
    kept: Vec<PathBuf>,
    /// Those of `kept` that were not, for a while, since the start: a command may have written in
    /// them, and one that runs may still.
    written: Vec<PathBuf>,
    /// The folders no link is kept in, and those runs work in.
    shared: Shared,
    /// Every path made read-only, with its device and inode then.
    read_only: Vec<(PathBuf, (u64, u64))>,
    /// The files the settings were relinked to since, as [`settle`] judged them (the newest of a
    /// setting last). A restart of the daemon starts none.
    later: Arc<Mutex<Vec<Relinked>>>,
    /// The folders kept where they are, outermost first.
    pinned: Vec<PathBuf>,
    /// Whether the daemon found it, and made `~/.ssh` (not `flottille doctor`, which probes
    /// what a daemon would find: one would make a missing `~/.ssh`).
    made: bool,
    /// When: what a run in Full, which writes `~/.ssh` as the user does, changed is after it.
    started: std::time::SystemTime,
}

/// A file of the user's git settings found at the daemon's start.
#[derive(Clone)]
struct Setting {
    /// Where git looks for it: `~/.config/git/config`, `~/.gitconfig`, `GIT_CONFIG_GLOBAL`.
    named: PathBuf,
    /// The file it led to then, its links followed.
    file: PathBuf,
    /// Why no folder is kept for it, which a relink is refused with.
    unkept: Option<String>,
    /// What it held then, and the copy of it the daemon wrote in its runtime folder.
    taken: Option<Taken>,
}

/// What a file of the user's git settings held at the daemon's start, copied where no run
/// reaches: what a push reads instead of a file that holds the same since (`same_bytes`).
#[derive(Clone)]
struct Taken {
    bytes: Vec<u8>,
    copy: PathBuf,
    /// The files it includes, as git read them in it then (`include_paths`): its bytes never
    /// change, and the confined git that reads them reads the copy only where the daemon gives it.
    includes: Vec<String>,
}

/// A setting whose links were moved since the daemon's start, to a file [`settle`] judged sound.
struct Relinked {
    named: PathBuf,
    file: PathBuf,
    /// The file's device and inode when it was judged.
    id: (u64, u64),
}

static FOUND: RwLock<Option<Arc<Found>>> = RwLock::new(None);

/// The account's home found at the daemon's start, which never changes.
static ACCOUNT: OnceLock<PathBuf> = OnceLock::new();

/// Held while what is found is worked out, so that `FOUND` is locked for no read of a folder.
///
/// **Taken before the projects' lock (`Daemon::projects`), never while it is held**: a removal
/// reads the folders still used (`WORK`, which takes that lock) in the same step as its change.
/// What needs both, as an addition does, takes this one first ([`finding`]).
static FINDING: Mutex<()> = Mutex::new(());

/// Says the folders runs work in, as the daemon would find them if it started now.
type Work = Box<dyn Fn() -> Vec<PathBuf> + Send + Sync>;

static WORK: OnceLock<Work> = OnceLock::new();

/// Set once, as the daemon starts to serve.
pub fn work_is(work: Work) {
    let _ = WORK.set(work);
}

impl Found {
    fn later(&self) -> std::sync::MutexGuard<'_, Vec<Relinked>> {
        self.later
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

/// The restart a refusal names: `flottille daemon stop` stops the daemon and the next command
/// starts another, which finds the settings again (`docs/cli.md`, "The daemon").
const RESTART: &str = "restart the daemon, or work in Full (`flottille daemon stop` stops it, and \
     the next command starts another)";

/// Finds what a push reads, before anything runs, and makes a missing `~/.ssh` where `make` (the
/// daemon's start; `0700`, as `ssh` would): a folder that is not there could not be kept
/// read-only, and a run would make it. `work` are the folders runs work in, which no folder kept
/// read-only holds or is in: each project's folder, the folders of its workspaces. `copies` is a
/// folder of the daemon's runtime folder, out of every run's reach, where what the user's git
/// settings hold is copied (`take`): the daemon's, not `flottille doctor`'s.
pub fn find(make: bool, work: &[PathBuf], copies: Option<&Path>) {
    let _finding = finding();
    if found().is_none() {
        let now = find_now(make, work, copies);
        *FOUND.write().unwrap_or_else(PoisonError::into_inner) = now;
    }
}

fn find_now(make: bool, work: &[PathBuf], copies: Option<&Path>) -> Option<Arc<Found>> {
    let account = account_home()?;
    let account = account.canonicalize().unwrap_or(account);
    let _ = ACCOUNT.set(account.clone());
    let ssh = account.join(".ssh");
    if make && std::fs::symlink_metadata(&ssh).is_err() {
        use std::os::unix::fs::DirBuilderExt;
        let made = std::fs::DirBuilder::new().mode(0o700).create(&ssh);
        if let Err(error) = made {
            eprintln!("flottille daemon: cannot make {}: {error}", ssh.display());
        }
    }
    let home = std::env::var_os("HOME")
        .map(PathBuf::from)
        .filter(|home| home.is_absolute());
    let settings: Vec<Setting> = git_settings(home.as_deref())
        .into_iter()
        .filter_map(|named| {
            let file = leads(&named)?;
            Some(Setting {
                named,
                file,
                unkept: None,
                taken: None,
            })
        })
        .collect();
    let mut settings = settings;
    if let Some(copies) = copies {
        take(&mut settings, copies);
    }
    let shared = shared_folders(
        &account,
        home.as_deref(),
        &|name| std::env::var_os(name),
        work,
    );
    let kept = kept_for(&mut settings, &shared);
    let mut paths: Vec<PathBuf> = kept.clone();
    if std::fs::symlink_metadata(&ssh).is_ok_and(|m| m.is_dir()) {
        paths.push(ssh.clone());
    }
    for setting in &settings {
        paths.push(setting.file.clone());
        let mut seen = Vec::new();
        included_files(&setting.file, home.as_deref(), &mut seen);
        paths.extend(seen);
    }
    paths.sort();
    paths.dedup();
    let read_only: Vec<(PathBuf, (u64, u64))> = paths
        .into_iter()
        .filter_map(|path| Some((identity(&path)?, path)))
        .map(|(id, path)| (path, id))
        .collect();
    let pinned = pinned_for(&read_only);
    Some(Arc::new(Found {
        account,
        home,
        ssh,
        settings,
        kept,
        written: Vec::new(),
        shared,
        read_only,
        later: Arc::default(),
        pinned,
        made: make,
        started: std::time::SystemTime::now(),
    }))
}

/// The folders kept for `settings`, each told why where none can be.
fn kept_for(settings: &mut [Setting], shared: &Shared) -> Vec<PathBuf> {
    let mut kept: Vec<PathBuf> = Vec::new();
    for setting in settings {
        setting.unkept = None;
        match keep_for(setting, shared) {
            Ok(folders) => kept.extend(folders),
            Err(why) => setting.unkept = Some(why),
        }
    }
    kept.sort();
    kept.dedup();
    kept
}

/// The folders kept where they are for the paths of `read_only`, outermost first.
fn pinned_for(read_only: &[(PathBuf, (u64, u64))]) -> Vec<PathBuf> {
    let mut pinned: Vec<PathBuf> = read_only
        .iter()
        .flat_map(|(path, _)| on_the_way(path))
        .collect();
    pinned.sort_by_key(|folder| (folder.components().count(), folder.clone()));
    pinned.dedup();
    pinned
}

/// The user gave runs the folders `added` to work in, or took `removed` away (a project, or where
/// its workspaces go): which folders are kept is worked out again as at the daemon's start, for
/// the commands started from now on. Only for what the user asked of the daemon, with the folders
/// they named: never for a file that changed by itself, which a run may have written.
pub fn work_changed(added: &[PathBuf], removed: &[PathBuf]) {
    // Followed once before the lock is taken: a folder that never answers holds this change alone.
    for folder in added.iter().chain(removed) {
        crate::test_time::may_hang(folder);
        let _ = folder.canonicalize();
    }
    work_changed_in(&finding(), added, removed);
}

/// `FINDING`, for a change made with the projects' lock held: taken before that lock.
pub fn finding() -> MutexGuard<'static, ()> {
    FINDING.lock().unwrap_or_else(PoisonError::into_inner)
}

/// [`work_changed`], where [`finding`] is held already. With the projects' lock held too, only to
/// add: what is `removed` is looked for in the projects.
pub fn work_changed_in(_finding: &MutexGuard<'static, ()>, added: &[PathBuf], removed: &[PathBuf]) {
    // Not what another project still has: two may have their workspaces in one folder.
    let still = match (removed.is_empty(), WORK.get()) {
        (false, Some(work)) => work(),
        _ => Vec::new(),
    };
    let gone: Vec<PathBuf> = removed
        .iter()
        .filter(|folder| !still.contains(folder))
        .cloned()
        .collect();
    if let Some(now) = found() {
        let again = Arc::new(found_again(&now, added, &gone));
        *FOUND.write().unwrap_or_else(PoisonError::into_inner) = Some(again);
    }
}

/// `found` with its kept folders worked out again. The settings, their copies and what they were
/// at the start stay: a restart ends every command that could write them, this does not.
fn found_again(found: &Found, added: &[PathBuf], removed: &[PathBuf]) -> Found {
    let real = |path: &PathBuf| path.canonicalize().unwrap_or_else(|_| path.clone());
    let mut again = found.clone();
    let work = &mut again.shared.work;
    work.extend(added.iter().map(real));
    let removed: Vec<PathBuf> = removed.iter().map(real).collect();
    work.retain(|work| !removed.contains(work));
    // Kept for the file each leads to now, whose folder may not be the start's.
    let mut settings = found.settings.clone();
    for setting in &mut settings {
        setting.file = leads(&setting.named).unwrap_or_else(|| setting.file.clone());
    }
    again.kept = kept_for(&mut settings, &again.shared);
    for (setting, now) in again.settings.iter_mut().zip(settings) {
        setting.unkept = now.unkept;
    }
    again.written = again
        .kept
        .iter()
        .filter(|folder| !under_kept(found, folder))
        .cloned()
        .collect();
    again
        .read_only
        .retain(|(path, _)| *path == found.ssh || !found.kept.contains(path));
    for folder in &again.kept {
        if let Some(id) = recorded(found, folder).or_else(|| identity(folder)) {
            again.read_only.push((folder.clone(), id));
        }
    }
    again.read_only.sort();
    again.read_only.dedup_by(|a, b| a.0 == b.0);
    again.pinned = pinned_for(&again.read_only);
    again
}

/// Why git could not write in the repository at `checkout`, whose git folder is `git`, or in one of
/// `named`, the folders its line names: the read-only path that holds one of them, and what to do.
/// None where none is.
pub fn unwritable(checkout: &Path, git: &Path, named: &[PathBuf]) -> Option<String> {
    let work = WORK.get().map(|work| work()).unwrap_or_default();
    found().and_then(|found| unwritable_of(&found, checkout, git, named, &work))
}

/// [`unwritable`], a restart advised only where it would leave the folder writable, `work` being
/// the folders runs work in as the daemon would then find them.
fn unwritable_of(
    found: &Found,
    checkout: &Path,
    git: &Path,
    named: &[PathBuf],
    work: &[PathBuf],
) -> Option<String> {
    let holds = |found: &Found, folder: &Path| {
        let mut paths = found.read_only.iter().map(|(path, _)| path);
        paths.find(|path| folder.starts_with(path)).cloned()
    };
    let (folder, path) = [checkout, git]
        .into_iter()
        .chain(named.iter().map(PathBuf::as_path))
        .find_map(|folder| Some((folder, holds(found, folder)?)))?;
    // A run may have written the `.git` that leads there, to a repository that is not the
    // project's: moving that one would harm the user.
    let moved = match folder == git && !git.starts_with(checkout) {
        true => format!(
            "the .git of {} leads there, to {}: move that folder out of it only if it is that \
             project's own",
            checkout.display(),
            git.display()
        ),
        false => format!("move {} out of it", folder.display()),
    };
    let shown = path.display();
    if path.starts_with(&found.ssh) {
        return Some(format!(
            "{shown} is kept read-only, since ssh reads it: {moved}"
        ));
    }
    let kept =
        format!("{shown} is kept read-only, since the user's git settings are read through it");
    if holds(&found_again(found, work, &[]), folder).is_some() {
        return Some(format!("{kept}: {moved}"));
    }
    // What a restart would open, named: a run may have written it in a project's file.
    let opens: Vec<String> = work
        .iter()
        .filter(|work| !found.shared.work.contains(work))
        .filter(|work| {
            let kept = |kept: &PathBuf| work.starts_with(kept) || kept.starts_with(work);
            found.kept.iter().any(kept)
        })
        .map(|work| work.display().to_string())
        .collect();
    Some(format!(
        "{kept}: if {} is where you want commands to work, restart the daemon (`flottille daemon \
         stop` stops it, and the next command starts another), which then no longer keeps the \
         folder that holds it. The git settings there may then be changed by a command: once they \
         move to another file, a push over SSH is refused until the daemon restarts",
        opens.join(", ")
    ))
}

/// Copies what each of the user's git settings holds into `copies`, made anew (`0700`, its files
/// `0600`): the settings a push reads when the file at their place is another since, holding the
/// same (`same_bytes`). Not for a file larger than Flottille reads, nor one that names a file or a
/// folder from its own place (a relative include, `gitdir:./`), which its copy would not.
fn take(settings: &mut [Setting], copies: &Path) {
    use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
    let _ = std::fs::remove_dir_all(copies);
    if let Err(error) = std::fs::DirBuilder::new().mode(0o700).create(copies) {
        eprintln!(
            "flottille daemon: cannot make {}: {error}",
            copies.display()
        );
        return;
    }
    let Ok(copies) = copies.canonicalize() else {
        return;
    };
    for (at, setting) in settings.iter_mut().enumerate() {
        if !std::fs::metadata(&setting.file).is_ok_and(|m| m.len() <= CONFIG_MAX) {
            continue;
        }
        // What it includes, unknown where git could not read it: no copy.
        let Some(listed) = includes_read(&setting.file).filter(|listed| !from_its_place(listed))
        else {
            continue;
        };
        let Ok(bytes) = std::fs::read(&setting.file) else {
            continue;
        };
        let copy = copies.join(at.to_string());
        let written = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&copy)
            .and_then(|mut file| std::io::Write::write_all(&mut file, &bytes));
        match written {
            Ok(()) => {
                setting.taken = Some(Taken {
                    bytes,
                    copy,
                    includes: listed.into_iter().map(|(_, value)| value).collect(),
                })
            }
            Err(error) => eprintln!("flottille daemon: cannot write {}: {error}", copy.display()),
        }
    }
}

/// Whether git settings whose includes are `listed` name a file or a folder from their own place,
/// which git reads from the folder that holds them: a relative `include.path` or
/// `includeIf.<condition>.path`, a condition `gitdir:./`.
fn from_its_place(listed: &[(String, String)]) -> bool {
    listed.iter().any(|(key, value)| {
        let condition = key
            .strip_prefix("includeif.")
            .unwrap_or_default()
            .to_ascii_lowercase();
        !(value.starts_with('/') || value.starts_with("~/"))
            || condition.starts_with("gitdir:./")
            || condition.starts_with("gitdir/i:./")
    })
}

/// The copy of what `setting` held at the daemon's start, where the file git reads for it now
/// holds the same: the same settings, whatever file holds them (a dotfiles update that moved the
/// link to a new version, an editor that wrote a new file). A push reads the copy, which no run
/// reaches: a run that can write the file git reads now changes nothing of what the push gets.
fn same_bytes(setting: &Setting, now: &Path) -> Option<PathBuf> {
    let taken = setting.taken.as_ref()?;
    let len = std::fs::metadata(now).ok()?.len();
    (len == taken.bytes.len() as u64 && std::fs::read(now).ok()? == taken.bytes)
        .then(|| taken.copy.clone())
}

/// The folder of the copies of what the user's git settings held at the daemon's start, where it
/// took one: given read-only to every command it confines (`confine::confined`), which the
/// runtime folder it is in is kept from, as they read the settings themselves.
pub fn copies() -> Option<PathBuf> {
    found()?
        .settings
        .iter()
        .find_map(|setting| setting.taken.as_ref()?.copy.parent().map(Path::to_owned))
}

/// The paths every confined command has read-only: those found at the daemon's start, and the
/// files a setting was relinked to since (for the commands started after).
pub fn read_only() -> Vec<PathBuf> {
    found()
        .map(|found| {
            let mut paths: Vec<PathBuf> = found
                .read_only
                .iter()
                .map(|(path, _)| path.clone())
                .collect();
            for relinked in found.later().iter() {
                if !paths.contains(&relinked.file) {
                    paths.push(relinked.file.clone());
                }
            }
            paths
        })
        .unwrap_or_default()
}

/// The folders every confined command has kept where they are, outermost first.
pub fn pinned() -> Vec<PathBuf> {
    found()
        .map(|found| {
            let mut pinned = found.pinned.clone();
            for relinked in found.later().iter() {
                for folder in on_the_way(&relinked.file) {
                    if !pinned.contains(&folder) {
                        pinned.push(folder);
                    }
                }
            }
            pinned.sort_by_key(|folder| folder.components().count());
            pinned
        })
        .unwrap_or_default()
}

/// The account's home found at the daemon's start: what `ssh` reads `~` as.
pub fn account() -> Option<&'static Path> {
    ACCOUNT.get().map(PathBuf::as_path)
}

fn found() -> Option<Arc<Found>> {
    FOUND.read().unwrap_or_else(PoisonError::into_inner).clone()
}

/// The account's home, from the user database: what `ssh` reads `~` as.
fn account_home() -> Option<PathBuf> {
    if cfg!(debug_assertions)
        && let Some(home) = std::env::var_os(ACCOUNT_HOME)
    {
        return Some(PathBuf::from(home));
    }
    // SAFETY: getpwuid_r writes into the buffers given, which outlive the call.
    unsafe {
        let mut entry: libc::passwd = std::mem::zeroed();
        let mut buffer = vec![0 as libc::c_char; 16 * 1024];
        let mut result: *mut libc::passwd = std::ptr::null_mut();
        let failed = libc::getpwuid_r(
            libc::getuid(),
            &mut entry,
            buffer.as_mut_ptr(),
            buffer.len(),
            &mut result,
        );
        if failed != 0 || result.is_null() || entry.pw_dir.is_null() {
            return None;
        }
        let dir = std::ffi::CStr::from_ptr(entry.pw_dir);
        use std::os::unix::ffi::OsStrExt;
        let dir = PathBuf::from(std::ffi::OsStr::from_bytes(dir.to_bytes()));
        dir.is_absolute().then_some(dir)
    }
}

/// The files git reads as the user's own settings: `GIT_CONFIG_GLOBAL` alone when it is set,
/// else `$XDG_CONFIG_HOME/git/config` (`~/.config/git/config`) and `~/.gitconfig`, in that order.
fn git_settings(home: Option<&Path>) -> Vec<PathBuf> {
    if let Some(global) = std::env::var_os("GIT_CONFIG_GLOBAL").filter(|g| !g.is_empty()) {
        return vec![PathBuf::from(global)];
    }
    let config = xdg_base(
        &|name| std::env::var_os(name),
        "XDG_CONFIG_HOME",
        home,
        ".config",
    );
    config
        .map(|config| config.join("git/config"))
        .into_iter()
        .chain(home.map(|home| home.join(".gitconfig")))
        .collect()
}

/// An XDG base folder as the specification has it: the variable when it is an absolute path,
/// else `fallback` in the home.
fn xdg_base(
    var: &dyn Fn(&str) -> Option<OsString>,
    name: &str,
    home: Option<&Path>,
    fallback: &str,
) -> Option<PathBuf> {
    var(name)
        .map(PathBuf::from)
        .filter(|base| base.is_absolute())
        .or_else(|| home.map(|home| home.join(fallback)))
}

/// A path's device and inode, its links not followed.
fn identity(path: &Path) -> Option<(u64, u64)> {
    std::fs::symlink_metadata(path)
        .ok()
        .map(|m| (m.dev(), m.ino()))
}

/// The folders on the way to `path` that a command could rename or remove: those whose own
/// folder is the user's or one they may write. Their parents are not: their own folder is
/// another's.
pub(crate) fn on_the_way(path: &Path) -> Vec<PathBuf> {
    path.ancestors()
        .skip(1)
        .filter(|folder| folder.parent().is_some_and(changeable))
        .map(Path::to_owned)
        .collect()
}

/// Whether the user may change what is in `folder`: theirs (they may make it writable), or one
/// they may write.
fn changeable(folder: &Path) -> bool {
    use std::os::unix::ffi::OsStrExt;
    // SAFETY: getuid cannot fail.
    let uid = unsafe { libc::getuid() };
    if std::fs::metadata(folder).is_ok_and(|m| m.uid() == uid) {
        return true;
    }
    let Ok(path) = std::ffi::CString::new(folder.as_os_str().as_bytes()) else {
        return true;
    };
    // SAFETY: a valid C string for the call.
    unsafe { libc::access(path.as_ptr(), libc::W_OK) == 0 }
}

/// Why the user's SSH agent is lent to no push, if it is not: the judgement of each push, made
/// from the files as they are now. Not the user's own `ssh` command, judged with the push
/// (`ssh_command`).
pub fn unlent() -> Option<String> {
    ssh_unlent().or_else(|| found().and_then(|found| git_unlent(&found)))
}

/// [`unlent`], of what `ssh` itself reads alone: what the daemon's own fetch, which runs the `ssh`
/// found at its start, is lent the agent by.
pub fn ssh_unlent() -> Option<String> {
    if let Some(why) = crate::confine::cannot() {
        return Some(why.into());
    }
    // What a kernel may lack is Linux's: the sandbox of macOS holds both, or nothing is confined.
    if cfg!(target_os = "linux")
        && let Some(why) = kernel_unlent()
    {
        return Some(why.into());
    }
    match found() {
        Some(found) => folder_unlent(&found),
        None => Some("the account's home could not be read at the daemon's start".into()),
    }
}

/// What the kernel lacks to keep `~/.ssh` from the commands Flottille confines.
fn kernel_unlent() -> Option<&'static str> {
    if !crate::confine::private_mounts() {
        return Some(
            "the kernel gives no user namespace to the commands Flottille confines, so ~/.ssh \
             cannot be kept read-only to them",
        );
    }
    if !landlock_enforced() {
        return Some(
            "the kernel has no Landlock (its second ABI or later) to confine the commands \
             Flottille runs, so they reach ~/.ssh through /proc as a process outside their \
             namespace sees it",
        );
    }
    None
}

/// Whether the commands Flottille confines are confined by Landlock (`confine::confined`): what
/// keeps them from the daemon's runtime folder, the mount namespace's empty folder being reached
/// through `/proc` too.
fn landlock_enforced() -> bool {
    if cfg!(debug_assertions) && std::env::var_os(NO_LANDLOCK).is_some() {
        return false;
    }
    crate::confine::landlock() >= 2
}

/// Why no push the gate let through is run outside the sandbox, if none is: the kernel has no
/// Landlock to keep the folder it runs from out of a run's reach (`runs::push_folder`), or no
/// `git` only root may change was found at the daemon's start. Every such push is then refused,
/// over SSH or not.
pub fn unlifted() -> Option<String> {
    if let Some(why) = crate::confine::cannot_push() {
        return Some(why.into());
    }
    if !landlock_enforced() {
        return Some(
            "the kernel has no Landlock (its second ABI or later), which keeps the folder a push \
             runs from, in the daemon's runtime folder, out of a run's reach"
                .into(),
        );
    }
    if crate::git::program().is_none() {
        return Some(crate::git::UNFOUND.into());
    }
    None
}

/// The sentence that says why no push is lifted ([`unlifted`]), as `flottille doctor` and a push
/// say it.
pub fn unlifted_said(why: &str) -> String {
    format!(
        "a push an agent asks for is refused, since it would run outside the sandbox: {why}; \
         push from a terminal of your own (docs/vault.md, \"The runtime folder\")"
    )
}

/// The sentence that says why, as `flottille doctor` and a push say it.
pub fn said(why: &str) -> String {
    format!(
        "the user's SSH agent is lent to no push, and a push over SSH is refused: {why} \
         (docs/vault.md, \"The runtime folder\")"
    )
}

/// What a push the gate let through signs in with: the `ssh` it runs, and why the user's agent
/// is lent to it not, if it is not.
pub struct Judged {
    pub ssh: OsString,
    pub unlent: Option<String>,
}

/// Judges a push from the repository at `folder`, the files as they are now.
pub async fn judged(folder: &Path) -> Judged {
    let unlent = crate::timings::spawn_blocking(unlent)
        .await
        .unwrap_or_else(|_| Some("the judgement of what ssh reads failed".into()));
    let ssh = match unlent {
        Some(_) => Ok(crate::git::ssh_command()),
        None => ssh_command(folder).await,
    };
    match ssh {
        Ok(ssh) => Judged { ssh, unlent },
        Err(why) => Judged {
            ssh: crate::git::ssh_command(),
            unlent: Some(why),
        },
    }
}

/// What `~/.ssh` lends nothing for.
fn folder_unlent(found: &Found) -> Option<String> {
    let ssh = &found.ssh;
    let shown = ssh.display();
    let meta = std::fs::symlink_metadata(ssh);
    if !found.made && meta.is_err() {
        return None;
    }
    if !meta.is_ok_and(|m| m.is_dir()) {
        return Some(format!(
            "{shown} is not a folder (a link, or missing): make it a folder of its own"
        ));
    }
    if let Some(why) = changed(found, ssh) {
        return Some(why);
    }
    if let Some(why) = aliased(ssh) {
        return Some(why);
    }
    let mut read = Read::default();
    let config = ssh.join("config");
    if std::fs::symlink_metadata(&config).is_ok()
        && let Err(why) = configuration(&config, ssh, &found.account, 0, &mut read)
    {
        return Some(why);
    }
    tree(ssh, &read)
}

/// The files of `~/.ssh` the configuration names, which `ssh` reads: its `Include`s, keys,
/// certificates and known hosts. `any` where one is named by a token or a variable, which could
/// be any file.
#[derive(Default)]
struct Read {
    paths: Vec<PathBuf>,
    any: bool,
}

/// The directives whose values are files `ssh` reads.
const READ_FILES: [&str; 5] = [
    "identityfile",
    "certificatefile",
    "userknownhostsfile",
    "globalknownhostsfile",
    "revokedhostkeys",
];

impl Read {
    /// Whether `ssh` may read `path` (a link, or a folder on the way to a file it reads): by
    /// default (`config`, `id_*`, `known_hosts*`), or as the configuration names it.
    fn reads(&self, path: &Path) -> bool {
        let name = path
            .file_name()
            .map(|name| name.to_string_lossy())
            .unwrap_or_default();
        self.any
            || name == "config"
            || name.starts_with("id_")
            || name.starts_with("known_hosts")
            || self.paths.iter().any(|read| read.starts_with(path))
    }
}

/// Whether the link at `path` leads to a file of `ssh_folder` with no other link on the way,
/// which no confined command can change.
fn inside(path: &Path, ssh_folder: &Path) -> bool {
    let Ok(target) = std::fs::read_link(path) else {
        return false;
    };
    let lexical = path.parent().unwrap_or(Path::new("/")).join(target);
    let within = lexical.strip_prefix(ssh_folder).is_ok_and(|rest| {
        rest.components()
            .all(|part| matches!(part, Component::Normal(_)))
    });
    within && lexical.canonicalize().is_ok_and(|real| real == lexical)
}

/// The device and inode `path` had when the daemon made it read-only (at its start, or once a
/// setting was relinked to it).
fn recorded(found: &Found, path: &Path) -> Option<(u64, u64)> {
    let relinked = found
        .later()
        .iter()
        .rev()
        .find(|relinked| relinked.file == path)
        .map(|relinked| relinked.id);
    relinked.or_else(|| {
        found
            .read_only
            .iter()
            .find(|(p, _)| p == path)
            .map(|(_, id)| *id)
    })
}

/// Why `path`, made read-only at the daemon's start, may no longer be what a command sees
/// read-only: gone, or another file at its path since, which a command started before it still
/// sees writable; or reached through a link now, which a command started since does not follow
/// to make it read-only (`mounts::Plan::enter`). `~/.ssh` is always to be one of those paths.
fn changed(found: &Found, path: &Path) -> Option<String> {
    let Some(start) = recorded(found, path) else {
        return (path == found.ssh).then(|| {
            format!(
                "{} is not kept read-only, and a run can write it: {RESTART}",
                path.display()
            )
        });
    };
    let same = identity(path) == Some(start) && path.canonicalize().is_ok_and(|real| real == path);
    match same {
        true => None,
        false => Some(format!(
            "{} is not the one the daemon found at its start (removed, or replaced), and a file a \
             run can write: {RESTART}",
            path.display()
        )),
    }
}

/// The file the user's settings at `named` lead to, its links followed.
fn leads(named: &Path) -> Option<PathBuf> {
    let file = named.canonicalize().ok()?;
    std::fs::metadata(&file).ok()?.is_file().then_some(file)
}

/// The links on the way to `path`, each with the real folder it is in: what the kernel walks to
/// open it, the targets of the links met included.
pub(crate) fn links_on_the_way(path: &Path) -> Result<Vec<(PathBuf, PathBuf)>, String> {
    let mut links = Vec::new();
    if !path.is_absolute() {
        return Ok(links);
    }
    let mut real = PathBuf::from("/");
    let mut todo: Vec<OsString> = path
        .components()
        .rev()
        .map(|part| part.as_os_str().to_owned())
        .collect();
    for _ in 0..256 {
        let Some(name) = todo.pop() else {
            return Ok(links);
        };
        match name.to_str() {
            Some("/") => real = PathBuf::from("/"),
            Some(".") => {}
            Some("..") => {
                real.pop();
            }
            _ => {
                let next = real.join(&name);
                match std::fs::read_link(&next) {
                    Ok(target) => {
                        links.push((next, real.clone()));
                        todo.extend(
                            target
                                .components()
                                .rev()
                                .map(|part| part.as_os_str().to_owned()),
                        );
                    }
                    Err(_) => real = next,
                }
            }
        }
    }
    Err(format!(
        "{} has too many links on the way to it to be followed",
        path.display()
    ))
}

/// Whether `folder`, which holds a link on the way to the user's git settings, or the versions of
/// what they lead to, can be kept read-only to every confined command: one below the account's
/// home that is the user's own to write, that is not [`Shared`] and that neither holds nor is in a
/// folder runs work in: keeping a folder of everyone's would take the files of everything else in
/// it away from the runs.
fn keepable(folder: &Path, shared: &Shared) -> bool {
    let Ok(folder) = folder.canonicalize() else {
        return false;
    };
    folder.starts_with(&shared.account)
        && !shared
            .folders
            .iter()
            .any(|shared| shared.starts_with(&folder))
        && !shared.inside.iter().any(|own| folder.starts_with(own))
        && !worked_in(&folder, shared)
        && changeable(&folder)
}

/// Whether runs work in `folder` (a real path), or in one it holds: a project's folder or a
/// workspace's, as the daemon knows them.
fn worked_in(folder: &Path, shared: &Shared) -> bool {
    shared
        .work
        .iter()
        .any(|work| work.starts_with(folder) || folder.starts_with(work))
}

/// The folders no link is kept in: **the one place that lists them.** Listed as real paths.
#[derive(Clone)]
struct Shared {
    account: PathBuf,
    /// Each one, and so each folder above it, is never kept: the home, the XDG base folders
    /// (`~/.config`, `~/.local/share`, `~/.local/state`, `~/.cache`, resolved the way `git_settings`
    /// resolves the first), `~/.local`, and the folders a user keeps their projects in.
    folders: Vec<PathBuf>,
    /// Flottille's own folders (configuration, data, state): nothing in them is kept either, the
    /// data folder holding the workspaces and the projects the daemon makes.
    inside: Vec<PathBuf>,
    /// The folders runs work in, from the daemon's configuration and store: no folder that holds
    /// one or is in one is kept, whatever its name.
    work: Vec<PathBuf>,
}

/// The folders under which a user keeps their projects, by their usual names.
const WORK_FOLDERS: [&str; 11] = [
    "projects",
    "workspaces",
    "src",
    "code",
    "dev",
    "repos",
    "git",
    "work",
    "Documents",
    "Downloads",
    "Desktop",
];

fn shared_folders(
    account: &Path,
    home: Option<&Path>,
    var: &dyn Fn(&str) -> Option<OsString>,
    work: &[PathBuf],
) -> Shared {
    let real = |path: PathBuf| path.canonicalize().unwrap_or(path);
    let base = |name: &str, fallback: &str| {
        xdg_base(var, name, home.or(Some(account)), fallback).map(real)
    };
    let mut folders: Vec<PathBuf> = Vec::new();
    folders.push(real(account.to_owned()));
    folders.extend(home.map(|home| real(home.to_owned())));
    for (name, fallback) in [
        ("XDG_CONFIG_HOME", ".config"),
        ("XDG_DATA_HOME", ".local/share"),
        ("XDG_STATE_HOME", ".local/state"),
        ("XDG_CACHE_HOME", ".cache"),
    ] {
        folders.extend(base(name, fallback));
        // And the default one, which is still every program's when the variable moved the others.
        folders.push(real(account.join(fallback)));
    }
    folders.push(real(account.join(".local")));
    for name in WORK_FOLDERS {
        folders.push(real(account.join(name)));
    }
    let inside = ["XDG_CONFIG_HOME", "XDG_DATA_HOME", "XDG_STATE_HOME"]
        .into_iter()
        .zip([".config", ".local/share", ".local/state"])
        .filter_map(|(name, fallback)| base(name, fallback))
        .map(|folder| folder.join("flottille"))
        .collect();
    folders.sort();
    folders.dedup();
    Shared {
        account: real(account.to_owned()),
        folders,
        inside,
        work: work.iter().cloned().map(real).collect(),
    }
}

/// The folders kept read-only at the daemon's start for `setting`, which a settings file that
/// leads elsewhere later is judged by: **the folders that hold a link on the way to it**, so no
/// run re-points one, and **the dotfiles manager's own folder**: the highest that can be kept
/// over the one above the folder of the file it leads to (`dots/` of `dots/versions/<n>/git-config`,
/// `desk/` of `desk/versions/<hash>/config/.config/git/config`, below a folder every program
/// shares or the home). It holds the versions the manager makes beside the one in use, however
/// deep it puts the file in each, so a new one is under a folder no run could write since the
/// daemon's start; and where it stages a version before moving it in: a version a run made there,
/// and still holds open, would be moved in as the manager's. Nothing is kept for settings with a
/// link no folder can hold. Where the folder above the file's cannot be kept ([`keepable`]: the
/// home, a shared folder, a project's or its workspaces', or one holding them), nothing is kept
/// and the error says why, which a relink is refused with; a file root's alone needs no folder
/// kept.
fn keep_for(setting: &Setting, shared: &Shared) -> Result<Vec<PathBuf>, String> {
    let links = links_on_the_way(&setting.named)?;
    // A link in a folder that cannot be kept (the home, a shared folder) is one a run can replace:
    // the settings are refused when relinked, and nothing else is kept for them.
    if links.is_empty()
        || links
            .iter()
            .any(|(_, folder)| !keepable(folder, shared) && !root_only(folder))
    {
        return Ok(Vec::new());
    }
    let mut kept: Vec<PathBuf> = links
        .into_iter()
        .map(|(_, folder)| folder)
        .filter(|folder| keepable(folder, shared))
        .collect();
    match setting.file.parent().and_then(Path::parent) {
        Some(versions) if root_only(versions) => {}
        // Up to the highest folder that can be kept: the manager's own, which holds its versions
        // however deep it puts the file in one, and where it may stage a version before moving it
        // in among the others, so that no run made the file it moves.
        Some(versions) if keepable(versions, shared) => kept.push(
            versions
                .ancestors()
                .take_while(|folder| keepable(folder, shared))
                .last()
                .unwrap_or(versions)
                .to_owned(),
        ),
        versions => {
            return Err(format!(
                "{} holds the versions of {}, and it cannot be kept read-only: it is the home, a \
                 folder every program shares, or one a project or its workspaces are in or hold, \
                 which runs must write",
                versions.unwrap_or(Path::new("/")).display(),
                setting.file.display()
            ));
        }
    }
    kept.sort();
    kept.dedup();
    Ok(kept)
}

/// Whether no confined command can change what is at `path`, not one started since the daemon's
/// start: every folder over it (and it) is another's, root's, with nothing the user may write.
fn root_only(path: &Path) -> bool {
    path.ancestors().all(|folder| !changeable(folder))
}

/// Whether `folder` is in one kept read-only to every confined command since the daemon's start
/// (`find`) without a break, and that one is still the folder it was then.
fn under_kept(found: &Found, folder: &Path) -> bool {
    found.kept.iter().any(|kept| {
        folder.starts_with(kept)
            && !found.written.contains(kept)
            && recorded(found, kept).is_some_and(|start| identity(kept) == Some(start))
    })
}

/// Whether no confined command can change what `folder` holds: it is root's alone, or it is in a
/// folder kept read-only since the daemon's start.
fn held(found: &Found, folder: &Path) -> bool {
    root_only(folder) || under_kept(found, folder)
}

/// Why `file` is not a single name for its contents: another hard link to it is a way to write it
/// that stays open to a run when the file is kept read-only.
fn linked_elsewhere(file: &Path) -> Option<String> {
    let links = std::fs::metadata(file).ok()?.nlink();
    (links > 1).then(|| {
        format!(
            "{} has another hard link ({links} names), a way to write it that a run keeps: \
             {RESTART}",
            file.display()
        )
    })
}

/// The file the user's settings at `setting.named` are read from now, judged: the one they lead
/// to, which is the one a push reads; or, where that is another file than at the start holding
/// what the start's held, the copy taken then (`same_bytes`). **The rule of the daemon's start,
/// held again for what
/// changed since:** the settings are a file no run can write, because the daemon keeps it
/// read-only to every confined command it starts (`find`), and no link on the way to it is one a
/// run controls, because the folders that hold the links are kept the same. A settings file that
/// leads somewhere else than where it did (a dotfiles update moved its link to a new version
/// folder) is accepted only if **both** hold: every link on the way to it is in a folder kept
/// read-only since the start (or root's), and **the file itself lies under a folder kept since the
/// start** (`keep_for`: the manager's own folder) or root's, with no other hard link, so no
/// command has been able to write it since it was made. It is then kept read-only for the commands
/// started from now on, its identity the one recorded. Not so (no link at all: a file replaced in
/// its own folder, which a run can write; a link or a file where a run can write): refused, saying
/// which rule, until the daemon restarts.
///
/// What remains: the folders are kept for a file a link led to at the daemon's start; a manager
/// that makes its versions elsewhere is refused, not trusted; one that stages a version outside
/// the folders kept (`keep_for`), where a run writes, and then moves it in, is trusted: the file
/// is under a kept folder, and nothing tells a file moved in from one made there.
fn settle(found: &Found, setting: &Setting) -> Result<PathBuf, String> {
    let named = &setting.named;
    let current = found
        .later()
        .iter()
        .rev()
        .find(|relinked| relinked.named == *named)
        .map(|relinked| (relinked.file.clone(), true));
    let (current, relinked) = current.unwrap_or_else(|| (setting.file.clone(), false));
    let Some(now) = leads(named) else {
        // No file there now: the settings the daemon found are gone from their place.
        return Ok(current);
    };
    let same = now == current && changed(found, &current).is_none();
    if !same && let Some(copy) = same_bytes(setting, &now) {
        return Ok(copy);
    }
    if now == current {
        // A file the settings were relinked to stays one name: another hard link made since is a
        // way to write it that is not kept.
        if relinked && let Some(why) = linked_elsewhere(&current) {
            return Err(why);
        }
        return Ok(current);
    }
    if let Some(why) = &setting.unkept {
        return Err(format!(
            "{} leads to another file than at the daemon's start, and nothing was kept \
             read-only for it then: {why}: {RESTART}",
            named.display()
        ));
    }
    let links = links_on_the_way(named)?;
    if links.is_empty() {
        return Err(format!(
            "{} is a file a run can write, and it is not the one the daemon found at its start \
             (no link on the way is kept): {RESTART}",
            named.display()
        ));
    }
    for (link, folder) in &links {
        if !held(found, folder) {
            return Err(format!(
                "{} leads to another file than at the daemon's start through {}, a link a run \
                 can replace (the folder {} is one a run can write): {RESTART}",
                named.display(),
                link.display(),
                folder.display()
            ));
        }
    }
    // The new file: made since the start, so no kept folder holds it unless one above it was kept
    // then; a run could otherwise have written it between the link moving and this push.
    let kept = now
        .parent()
        .is_some_and(|folder| root_only(&now) || under_kept(found, folder));
    if !kept {
        return Err(format!(
            "{} leads to another file than at the daemon's start, a file a run can \
             write: it is not in a folder kept read-only since the daemon's start, \
             and a command may have written it before this push: {RESTART}",
            named.display()
        ));
    }
    if let Some(why) = linked_elsewhere(&now) {
        return Err(why);
    }
    let Some(id) = identity(&now) else {
        return Ok(current);
    };
    let mut accepted = found.later();
    accepted.retain(|relinked| relinked.named != *named);
    accepted.push(Relinked {
        named: named.clone(),
        file: now.clone(),
        id,
    });
    Ok(now)
}

/// The files of the user's git settings a push reads now: each as [`settle`] judges it.
fn git_now(found: &Found) -> Result<Vec<PathBuf>, String> {
    found
        .settings
        .iter()
        .map(|setting| settle(found, setting))
        .collect()
}

/// [`git_now`], or the files found at the daemon's start where it refuses: what the settings a
/// push is given are read from, whose refusal lends no agent already (`unlent`).
fn git_files(found: Option<&Found>) -> Vec<PathBuf> {
    let Some(found) = found else {
        return Vec::new();
    };
    git_now(found).unwrap_or_else(|_| {
        found
            .settings
            .iter()
            .map(|setting| setting.file.clone())
            .collect()
    })
}

/// Why a link or a hard link in the folder, or its size, leaves something a command writes in
/// reach of `ssh`. A link to a file of the folder is kept with it; a link to a socket that `ssh`
/// does not read (`read`), as a terminal multiplexer keeps the agent's, is never read.
fn tree(root: &Path, read: &Read) -> Option<String> {
    let mut seen = 0;
    let mut folders = vec![root.to_owned()];
    while let Some(folder) = folders.pop() {
        let entries = match std::fs::read_dir(&folder) {
            Ok(entries) => entries,
            Err(error) => return Some(format!("{} cannot be read: {error}", folder.display())),
        };
        for entry in entries {
            seen += 1;
            if seen > ENTRIES_MAX {
                return Some(format!(
                    "{} holds more than {ENTRIES_MAX} entries, which are not looked at",
                    folder.display()
                ));
            }
            let Ok(entry) = entry else { continue };
            let path = entry.path();
            let Ok(meta) = std::fs::symlink_metadata(&path) else {
                continue;
            };
            if meta.file_type().is_symlink() {
                use std::os::unix::fs::FileTypeExt;
                let socket =
                    std::fs::metadata(&path).is_ok_and(|target| target.file_type().is_socket());
                if inside(&path, root) || (socket && !read.reads(&path)) {
                    continue;
                }
                return Some(format!(
                    "{} is a link, which ssh follows to a file a run can write: put the file \
                     itself in ~/.ssh",
                    path.display()
                ));
            }
            if meta.is_dir() {
                folders.push(path);
            } else if meta.nlink() > 1 {
                return Some(format!(
                    "{} has a hard link elsewhere, through which a run can write it: copy it in \
                     place of the link",
                    path.display()
                ));
            }
        }
    }
    None
}

/// Checks the `ssh` configuration file `file` and what it includes: an `Include` outside
/// `ssh_folder`, or that Flottille does not read, and a program it runs, lend nothing.
fn configuration(
    file: &Path,
    ssh_folder: &Path,
    account: &Path,
    depth: usize,
    read: &mut Read,
) -> Result<(), String> {
    let shown = file.display();
    if depth > INCLUDES_MAX {
        return Err(format!("{shown} is included more than {INCLUDES_MAX} deep"));
    }
    // Through a link, as `ssh` reads it: one out of `~/.ssh` is refused by `tree`.
    let meta = std::fs::metadata(file).map_err(|e| format!("{shown}: {e}"))?;
    if !meta.is_file() {
        return Ok(());
    }
    if meta.len() > CONFIG_MAX {
        return Err(format!("{shown} is larger than Flottille reads"));
    }
    let text = std::fs::read(file).map_err(|e| format!("{shown} cannot be read: {e}"))?;
    let text = String::from_utf8_lossy(&text);
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let words = ssh_words(line);
        let Some((keyword, args)) = words.split_first() else {
            continue;
        };
        let keyword = keyword.to_ascii_lowercase();
        let rest = args.join(" ");
        if RUNNING.contains(&keyword.as_str()) && !rest.eq_ignore_ascii_case("none") {
            return Err(format!(
                "{shown} runs a program ({}), which a run may have written: Flottille lends \
                 the agent to no push whose ssh runs one",
                words[0]
            ));
        }
        if READ_FILES.contains(&keyword.as_str()) {
            for value in args
                .iter()
                .filter(|value| !value.eq_ignore_ascii_case("none"))
            {
                if value.contains(['%', '$']) {
                    read.any = true;
                }
                match value.strip_prefix("~/") {
                    Some(rest) => read.paths.push(account.join(rest)),
                    None => {
                        read.paths.push(ssh_folder.join(value));
                        read.paths.push(account.join(value));
                    }
                }
            }
        }
        if keyword == "match"
            && args
                .iter()
                .any(|word| word.trim_start_matches('!').eq_ignore_ascii_case("exec"))
        {
            return Err(format!(
                "{shown} runs a program (Match exec), which a run may have written: Flottille \
                 lends the agent to no push whose ssh runs one"
            ));
        }
        if keyword == "include" {
            for pattern in args {
                for included in includes(pattern, ssh_folder, account)
                    .map_err(|why| format!("{shown} includes {pattern}, {why}"))?
                {
                    read.paths.push(included.clone());
                    configuration(&included, ssh_folder, account, depth + 1, read)?;
                }
            }
        }
    }
    Ok(())
}

/// The words of a line of `ssh`'s configuration, as `ssh` splits it: at blanks, the first `=`
/// too, quotes and a backslash's escape undone (`"ProxyCommand"` is the keyword).
pub(crate) fn ssh_words(line: &str) -> Vec<String> {
    let mut words = Vec::new();
    let mut word: Option<String> = None;
    let mut quote: Option<char> = None;
    let mut equals = false;
    let mut chars = line.chars();
    while let Some(c) = chars.next() {
        match (quote, c) {
            (Some(open), c) if c == open => quote = None,
            (None, '"' | '\'') => {
                quote = Some(c);
                word.get_or_insert_default();
            }
            (_, '\\') => word.get_or_insert_default().extend(chars.next()),
            (None, c) if c.is_whitespace() || (c == '=' && !equals) => {
                equals |= c == '=';
                words.extend(word.take());
            }
            (_, c) => word.get_or_insert_default().push(c),
        }
    }
    words.extend(word);
    words
}

/// The files the `Include` pattern names, read as `ssh` reads it: `~` the account's home, a
/// relative path in `~/.ssh`. One outside `~/.ssh`, or that Flottille does not read (a variable, a
/// token, a class of characters), is refused, saying how to fix it.
pub(crate) fn includes(
    pattern: &str,
    ssh_folder: &Path,
    account: &Path,
) -> Result<Vec<PathBuf>, String> {
    if pattern.contains(['$', '%', '[', '\\', '{']) {
        return Err("a pattern Flottille does not read: name the files in ~/.ssh plainly".into());
    }
    let path = match pattern.strip_prefix("~/") {
        Some(rest) => account.join(rest),
        None if pattern.starts_with('~') => {
            return Err("another account's home: move the file into ~/.ssh".into());
        }
        None => ssh_folder.join(pattern),
    };
    let inside = path.strip_prefix(ssh_folder).ok().filter(|rest| {
        rest.components()
            .all(|part| matches!(part, Component::Normal(_)))
    });
    let Some(rest) = inside else {
        return Err(format!(
            "outside ~/.ssh ({}), which a run can write: move it into ~/.ssh",
            path.display()
        ));
    };
    flottille_core::glob::expand(ssh_folder, &rest.to_string_lossy())
        .map(|found| {
            found
                .into_iter()
                .map(|rest| ssh_folder.join(rest))
                .collect()
        })
        .map_err(|error| format!("which cannot be read: {error}"))
}

/// Why `path` is also reached through another mount of its file system, which stays writable:
/// a bind mount of the home elsewhere, the top of a Btrfs volume mounted beside its subvolumes.
/// And why a mount below it is not made read-only with it.
fn aliased(path: &Path) -> Option<String> {
    // The sandbox of macOS holds a path, whatever is mounted there or below it; and another mount
    // of the same files takes a right no command it confines has.
    if cfg!(target_os = "macos") {
        return None;
    }
    let mounts = match std::fs::read_to_string("/proc/self/mountinfo") {
        Ok(mounts) => mounts,
        Err(error) => return Some(format!("the mounts cannot be read: {error}")),
    };
    if let Some(other) = alias(path, &mounts) {
        return Some(format!(
            "{} is also reached through {}, another mount of its file system, which stays \
             writable to a run",
            path.display(),
            other.display()
        ));
    }
    below(path, &mounts).map(|point| {
        format!(
            "{} is mounted below {}, and stays writable to a run",
            point.display(),
            path.display()
        )
    })
}

/// The mount points at `path`, a path with no link, and below it.
#[cfg(target_os = "macos")]
pub(crate) fn mounted_in(path: &Path) -> Result<Vec<PathBuf>, String> {
    use std::os::unix::ffi::OsStrExt as _;
    let failed = || {
        let error = std::io::Error::last_os_error();
        format!("the mounts cannot be read: {error}")
    };
    // SAFETY: with no buffer the call only answers how many there are.
    let count = unsafe { libc::getfsstat(std::ptr::null_mut(), 0, libc::MNT_NOWAIT) };
    // Room for a few made meanwhile.
    let count = usize::try_from(count).map_err(|_| failed())? + 16;
    // SAFETY: an all-zero structure of numbers and characters is a valid one.
    let mut mounts: Vec<libc::statfs> = vec![unsafe { std::mem::zeroed() }; count];
    let size = std::mem::size_of_val(mounts.as_slice()) as libc::c_int;
    // SAFETY: the call writes at most the size of the vector.
    let read = unsafe { libc::getfsstat(mounts.as_mut_ptr(), size, libc::MNT_NOWAIT) };
    mounts.truncate(usize::try_from(read).map_err(|_| failed())?);
    Ok(mounts
        .iter()
        .map(|mount| {
            // SAFETY: the kernel ends the name with a NUL.
            let point = unsafe { std::ffi::CStr::from_ptr(mount.f_mntonname.as_ptr()) };
            PathBuf::from(OsStr::from_bytes(point.to_bytes()))
        })
        .filter(|point| point.starts_with(path))
        .collect())
}

/// The mount points at `path`, a path with no link, and below it.
#[cfg(not(target_os = "macos"))]
pub(crate) fn mounted_in(path: &Path) -> Result<Vec<PathBuf>, String> {
    let mounts = std::fs::read_to_string("/proc/self/mountinfo")
        .map_err(|error| format!("the mounts cannot be read: {error}"))?;
    Ok(mounts
        .lines()
        .filter_map(|line| line.split(' ').nth(4).map(unescape))
        .filter(|point| point.starts_with(path))
        .collect())
}

/// A mount point strictly below `path`.
fn below(path: &Path, mountinfo: &str) -> Option<PathBuf> {
    mountinfo
        .lines()
        .filter_map(|line| line.split(' ').nth(4).map(unescape))
        .find(|point| point != path && point.starts_with(path))
}

/// Of `mountinfo`'s mounts, one other than the mount `path` is in that holds it too.
fn alias(path: &Path, mountinfo: &str) -> Option<PathBuf> {
    // (device, root in the file system, mount point)
    let mounts: Vec<(&str, PathBuf, PathBuf)> = mountinfo
        .lines()
        .filter_map(|line| {
            let fields: Vec<&str> = line.split(' ').collect();
            Some((
                *fields.get(2)?,
                unescape(fields.get(3)?),
                unescape(fields.get(4)?),
            ))
        })
        .collect();
    let (at, (device, root, point)) = mounts
        .iter()
        .enumerate()
        .filter(|(_, (_, _, point))| path.starts_with(point))
        .max_by_key(|(at, (_, _, point))| (point.components().count(), *at))?;
    let inside = root.join(path.strip_prefix(point).ok()?);
    mounts
        .iter()
        .enumerate()
        .find(|(other, (d, r, _))| *other != at && d == device && inside.starts_with(r))
        .map(|(_, (_, r, p))| p.join(inside.strip_prefix(r).unwrap_or(&inside)))
}

/// A path of `mountinfo`, its octal escapes (`\040` for a space) undone.
pub(crate) fn unescape(field: &str) -> PathBuf {
    use std::os::unix::ffi::OsStringExt;
    let bytes = field.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while at < bytes.len() {
        if bytes[at] == b'\\'
            && let Some(code) = field
                .get(at + 1..at + 4)
                .and_then(|octal| u8::from_str_radix(octal, 8).ok())
        {
            out.push(code);
            at += 4;
        } else {
            out.push(bytes[at]);
            at += 1;
        }
    }
    PathBuf::from(OsString::from_vec(out))
}

/// What git lends nothing for: a file of the settings that leads where no rule lets it
/// ([`settle`]), no longer the one protected, or one that includes a file not protected since the
/// start.
fn git_unlent(found: &Found) -> Option<String> {
    let files = match git_now(found) {
        Ok(files) => files,
        Err(why) => return Some(why),
    };
    for (setting, file) in found.settings.iter().zip(&files) {
        let taken = setting.taken.as_ref().filter(|taken| taken.copy == *file);
        if taken.is_none() {
            if changed(found, file).is_some() {
                return Some(format!(
                    "{} is not the file the daemon found at its start (removed, or replaced), \
                     and a file a run can write: {RESTART}",
                    setting.named.display()
                ));
            }
            if let Some(why) = aliased(file) {
                return Some(why);
            }
        }
        let mut seen = Vec::new();
        // A copy's includes are those of the file it copied, judged as that file's.
        let listed = match taken {
            Some(taken) => included_from(
                &setting.named,
                &taken.includes,
                found.home.as_deref(),
                &mut seen,
            ),
            None => included(file, found.home.as_deref(), &mut seen),
        };
        if let Err(why) = listed {
            return Some(why);
        }
        for path in seen {
            if recorded(found, &path).is_none() {
                return Some(format!(
                    "the git settings include {}, which was not there at the daemon's start: \
                     {RESTART}",
                    path.display()
                ));
            }
            if let Some(why) = changed(found, &path).or_else(|| aliased(&path)) {
                return Some(why);
            }
        }
    }
    None
}

/// The files `file` includes, whatever their condition, and what they include in turn, as far
/// as they can be found.
fn included_files(file: &Path, home: Option<&Path>, seen: &mut Vec<PathBuf>) {
    let _ = included(file, home, seen);
}

/// [`included_files`], with why one of them is not a file that can be protected: under git's
/// own prefix, or a hard link. A missing one is left out, as git leaves it.
fn included(file: &Path, home: Option<&Path>, seen: &mut Vec<PathBuf>) -> Result<(), String> {
    if seen.len() > INCLUDES_MAX {
        return Err(format!(
            "{} includes more than Flottille reads",
            file.display()
        ));
    }
    if std::fs::metadata(file).is_ok_and(|m| m.nlink() > 1) {
        return Err(format!(
            "{} has a hard link elsewhere, through which a run can write it: copy it in place of \
             the link",
            file.display()
        ));
    }
    included_from(file, &include_paths(file), home, seen)
}

/// [`included`], of the include values `listed` that `file` holds.
fn included_from(
    file: &Path,
    listed: &[String],
    home: Option<&Path>,
    seen: &mut Vec<PathBuf>,
) -> Result<(), String> {
    for value in listed {
        let path = match value.strip_prefix("~/") {
            Some(rest) => match home {
                Some(home) => home.join(rest),
                None => return Err(format!("{} includes {value}, with no home", file.display())),
            },
            None if value.starts_with("%(prefix)") || value.starts_with('~') => {
                return Err(format!(
                    "{} includes {value}, which Flottille does not read: name a file of yours",
                    file.display()
                ));
            }
            None => file.parent().unwrap_or(Path::new("/")).join(value),
        };
        // Missing, git reads it as nothing: one made since the start is not protected, which
        // the judgement of each push finds (`git_unlent`).
        let Ok(path) = path.canonicalize() else {
            continue;
        };
        if seen.contains(&path) {
            continue;
        }
        seen.push(path.clone());
        included(&path, home, seen)?;
    }
    Ok(())
}

/// The values of `include.path` and `includeIf.<condition>.path` in `file` itself, as git reads
/// them (`git config --file`, not what they include).
fn include_paths(file: &Path) -> Vec<String> {
    includes_read(file)
        .unwrap_or_default()
        .into_iter()
        .map(|(_, value)| value)
        .collect()
}

/// [`include_paths`], each with its key (`includeif.gitdir:~/work/.path`); None where git could
/// not read the file.
fn includes_read(file: &Path) -> Option<Vec<(String, String)>> {
    let listed = crate::git::start_listed(&[
        OsStr::new("config"),
        OsStr::new("--null"),
        OsStr::new("--file"),
        file.as_os_str(),
        OsStr::new("--get-regexp"),
        OsStr::new(r"^include(if\..*)?\.path$"),
    ])?;
    Some(
        listed
            .split('\0')
            .filter_map(|entry| entry.split_once('\n'))
            .map(|(key, value)| (key.to_owned(), value.to_owned()))
            .collect(),
    )
}

/// The `ssh` a push signs in with, read for the repository at `folder`: the daemon's own
/// `GIT_SSH_COMMAND`, else the `core.sshCommand` of the user's git settings as they apply there
/// (an `includeIf` for its folder or branch), read from the files found at the start alone, never
/// the repository's; else the one found at the start. Refused, with why, when it runs a program
/// a run could change, or reads another configuration than `~/.ssh`'s.
pub async fn ssh_command(folder: &Path) -> Result<OsString, String> {
    let own = match std::env::var_os("GIT_SSH_COMMAND").filter(|c| !c.is_empty()) {
        Some(own) => Some(own.to_string_lossy().into_owned()),
        None => {
            let mut own = None;
            for file in &git_files(found().as_deref()) {
                let read = crate::git::run_there(
                    folder,
                    &[
                        "config",
                        "--global",
                        "--includes",
                        "--get",
                        "core.sshCommand",
                    ],
                    crate::git::Class::Read,
                    &[("GIT_CONFIG_GLOBAL", file.as_os_str())],
                )
                .await?;
                let value = read.stdout.trim();
                if read.success && !value.is_empty() {
                    own = Some(value.to_owned());
                }
            }
            own
        }
    };
    match own {
        None => Ok(crate::git::ssh_command()),
        Some(own) => checked(&own, found().as_deref())
            .map_err(|why| format!("the user's ssh command ({own}) {why}")),
    }
}

/// The user's own git settings as they apply to the repository at `folder` (an `includeIf` for
/// its folder or its branch), read from the files found at the daemon's start alone, in the
/// order git reads them: what a push the gate let through is given of them, since it runs from a
/// folder of the daemon's (`push_folder`), where git would read them otherwise. A file that is
/// gone is none, as git reads it. **An included file that was not there at the daemon's start
/// (nor the same file) is left out**, with what it says, and so is a `hasconfig` include of such a
/// file: the push is lent the user's sign-in, and a file a run in Full may have made since could
/// say `http.proxy`, `http.sslVerify=false` or `http.sslCAInfo` for it. A top file of the
/// settings is the user's own to change, as `~/.gitconfig` is for a dotfiles update.
pub async fn user_settings(folder: &Path) -> Result<Vec<(String, String)>, String> {
    let mut settings = Vec::new();
    let files = git_files(found().as_deref());
    for file in &files {
        if std::fs::metadata(file).is_err() {
            continue;
        }
        let read = crate::git::run_there(
            folder,
            &[
                "config",
                "--global",
                "--includes",
                "--null",
                "--show-origin",
                "--list",
            ],
            crate::git::Class::Read,
            &[("GIT_CONFIG_GLOBAL", file.as_os_str())],
        )
        .await?;
        if !read.success {
            return Err(format!(
                "the user's git settings in {} cannot be read: {}",
                file.display(),
                read.stderr.trim()
            ));
        }
        let start = found();
        let start = start.as_deref();
        let protected = |path: &Path| {
            start.is_some_and(|found| {
                path.canonicalize().is_ok_and(|real| {
                    recorded(found, &real).is_some() && changed(found, &real).is_none()
                })
            })
        };
        let top = |path: &Path| {
            start.is_some() && path.canonicalize().is_ok_and(|real| files.contains(&real))
                || protected(path)
        };
        let home = start.and_then(|found| found.home.as_deref());
        settings.extend(given(&read.stdout, &top, &|value| {
            let value = match value.strip_prefix("~/") {
                Some(rest) => home.map(|home| home.join(rest)).unwrap_or_default(),
                None => PathBuf::from(value),
            };
            protected(&value)
        }));
    }
    Ok(settings)
}

/// Of the user's settings as `git config --null --show-origin --list` writes them, with what
/// they include: those a push is given. What they include is listed already, and named again it
/// would be read twice; but what an `includeIf "hasconfig:remote.*.url:…"` includes depends on
/// the URLs of the push's own remotes, which git knows only once it reads them all: it is given
/// as it is, its file named by its full path (a setting given to a command names no file
/// relative to another), for git to include where it applies.
fn given(
    listed: &str,
    from_trusted_file: &dyn Fn(&Path) -> bool,
    include_trusted: &dyn Fn(&str) -> bool,
) -> Vec<(String, String)> {
    let mut parts = listed.split('\0');
    let mut given = Vec::new();
    while let (Some(origin), Some(entry)) = (parts.next(), parts.next()) {
        if origin
            .strip_prefix("file:")
            .is_some_and(|file| !from_trusted_file(Path::new(file)))
        {
            continue;
        }
        let (key, value) = entry.split_once('\n').unwrap_or((entry, "true"));
        if key == "include.path" {
            continue;
        }
        if key.starts_with("includeif.") && key.ends_with(".path") {
            if !key.starts_with("includeif.hasconfig:") {
                continue;
            }
            let path = match (origin.strip_prefix("file:"), value) {
                (_, value) if value.starts_with('/') || value.starts_with("~/") => value.to_owned(),
                (Some(file), value) => Path::new(file)
                    .parent()
                    .unwrap_or(Path::new("/"))
                    .join(value)
                    .to_string_lossy()
                    .into_owned(),
                (None, _) => continue,
            };
            if !include_trusted(&path) {
                continue;
            }
            given.push((key.to_owned(), path));
            continue;
        }
        given.push((key.to_owned(), value.to_owned()));
    }
    given
}

/// The user's own `ssh` command, as a push may run it: `ssh` named alone is the one found at the
/// start; another program must be in `~/.ssh` or only root's to change. No `-F` (another
/// configuration, but `/dev/null`), no `-I` (a library), no option that runs a program, shares a
/// connection (`-M`, `-S`, `ControlPath`…) or forwards the agent (`-A`), and nothing the shell
/// would read as more than words. Given [`crate::git::SSH_OPTIONS`] first, which win over its own.
fn checked(own: &str, found: Option<&Found>) -> Result<OsString, String> {
    let plain = |c: char| c.is_ascii_alphanumeric() || " \t._/~=@:+,-".contains(c);
    if !own.chars().all(plain) {
        return Err(
            "is a shell line Flottille does not read: name a program and its options".into(),
        );
    }
    let mut words = own.split_whitespace();
    let program = words.next().ok_or("is empty")?;
    let words: Vec<&str> = words.collect();
    let mut at = 0;
    while let Some(word) = words.get(at) {
        at += 1;
        let Some(letters) = word.strip_prefix('-').filter(|l| !l.starts_with('-')) else {
            continue;
        };
        for (index, letter) in letters.char_indices() {
            if !SSH_VALUED.contains(letter) {
                ssh_flag(letter)?;
                continue;
            }
            let value = match &letters[index + letter.len_utf8()..] {
                "" => {
                    at += 1;
                    words.get(at - 1).copied().unwrap_or_default()
                }
                rest => rest,
            };
            ssh_option(letter, value)?;
            break;
        }
    }
    let rest = &own.trim_start()[program.len()..];
    if program == "ssh" {
        let mut command = crate::git::ssh_command();
        command.push(rest);
        return Ok(command);
    }
    let path = match program.strip_prefix("~/") {
        Some(rest) => found
            .and_then(|found| found.home.as_ref())
            .map(|home| home.join(rest)),
        None => Some(PathBuf::from(program)).filter(|path| path.is_absolute()),
    };
    let in_ssh = path.as_ref().is_some_and(|path| {
        found.is_some_and(|found| {
            path.strip_prefix(&found.ssh).is_ok_and(|rest| {
                rest.components()
                    .all(|part| matches!(part, Component::Normal(_)))
            })
        })
    });
    let root = |path: &Path| std::fs::metadata(path).is_ok_and(|m| m.uid() == 0);
    let rooted = path
        .as_ref()
        .and_then(|path| path.canonicalize().ok())
        .is_some_and(|real| real.ancestors().all(root));
    // `~/.ssh` is read-only to a confined run, not to a run in Full (`docs/tools.md`): a
    // program there is run only as it was at the daemon's start, its status (`ctime`, which no
    // one sets back) older, through a link or not.
    if in_ssh
        && !rooted
        && let (Some(path), Some(found)) = (&path, found)
    {
        let older = |meta: std::io::Result<std::fs::Metadata>| {
            meta.is_ok_and(|meta| {
                let changed = std::time::UNIX_EPOCH
                    + std::time::Duration::new(meta.ctime() as u64, meta.ctime_nsec() as u32);
                changed <= found.started
            })
        };
        if !older(std::fs::symlink_metadata(path)) || !older(std::fs::metadata(path)) {
            return Err(format!(
                "runs {program}, which was made or changed since the daemon's start (a run in \
                 Full writes ~/.ssh): restart the daemon to have it run"
            ));
        }
    }
    match in_ssh || rooted {
        true => Ok(format!("{program} {}{rest}", crate::git::SSH_OPTIONS).into()),
        false => Err(format!(
            "runs {program}, which a run could change: put it in ~/.ssh, or name ssh itself"
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_user_s_includes_for_a_remote_s_url_are_given_for_git_to_include() {
        let listed = [
            "file:/home/u/.gitconfig\0include.path\nother.gitconfig",
            "file:/home/u/.gitconfig\0includeif.gitdir:~/work/.path\nwork.gitconfig",
            "file:/home/u/.gitconfig\0includeif.hasconfig:remote.*.url:git@forge.invalid:**.path\nforge.gitconfig",
            "file:/home/u/.gitconfig\0includeif.hasconfig:remote.*.url:https://a.invalid/**.path\n~/a.gitconfig",
            "file:/home/u/work.gitconfig\0user.name\nWork",
            "file:/home/u/.gitconfig\0core.askpass",
            "",
        ]
        .join("\0");

        assert_eq!(
            given(&listed, &|_| true, &|_| true),
            [
                (
                    "includeif.hasconfig:remote.*.url:git@forge.invalid:**.path".to_owned(),
                    "/home/u/forge.gitconfig".to_owned()
                ),
                (
                    "includeif.hasconfig:remote.*.url:https://a.invalid/**.path".to_owned(),
                    "~/a.gitconfig".to_owned()
                ),
                ("user.name".to_owned(), "Work".to_owned()),
                ("core.askpass".to_owned(), "true".to_owned()),
            ]
        );
    }

    #[test]
    fn the_settings_of_a_file_made_after_the_start_are_not_given() {
        let listed = [
            "file:/home/u/.gitconfig\0user.name\nKris",
            "file:/home/u/later.gitconfig\0http.proxy\nhttp://127.0.0.1:9",
            "file:/home/u/.gitconfig\0includeif.hasconfig:remote.*.url:https://a.invalid/**.path\nlater.gitconfig",
            "file:/home/u/.gitconfig\0includeif.hasconfig:remote.*.url:https://b.invalid/**.path\nthen.gitconfig",
            "",
        ]
        .join("\0");

        let kept = given(
            &listed,
            &|file| file == Path::new("/home/u/.gitconfig"),
            &|include| include == "/home/u/then.gitconfig",
        );

        assert_eq!(
            kept,
            [
                ("user.name".to_owned(), "Kris".to_owned()),
                (
                    "includeif.hasconfig:remote.*.url:https://b.invalid/**.path".to_owned(),
                    "/home/u/then.gitconfig".to_owned()
                ),
            ]
        );
    }

    #[test]
    fn an_include_outside_ssh_or_not_read_is_refused() {
        let temp = tempfile::tempdir().unwrap();
        let account = temp.path();
        let ssh = account.join(".ssh");
        std::fs::create_dir_all(ssh.join("conf.d")).unwrap();
        std::fs::write(ssh.join("conf.d/a"), "").unwrap();
        std::fs::write(ssh.join("conf.d/.hidden"), "").unwrap();

        assert_eq!(
            includes("conf.d/*", &ssh, account).unwrap(),
            [ssh.join("conf.d/a")]
        );
        assert_eq!(
            includes("~/.ssh/conf.d/a", &ssh, account).unwrap(),
            [ssh.join("conf.d/a")]
        );
        for refused in [
            "~/notes",
            "/etc/ssh/extra",
            "../dots/x",
            "conf.d/../../x",
            "~other/x",
            "${HOME}/.ssh/x",
            "%d/.ssh/x",
            "conf.[ad]/*",
        ] {
            assert!(includes(refused, &ssh, account).is_err(), "{refused}");
        }
    }

    #[test]
    fn a_program_ssh_s_configuration_runs_is_refused() {
        let temp = tempfile::tempdir().unwrap();
        let ssh = temp.path().join(".ssh");
        std::fs::create_dir_all(&ssh).unwrap();
        let config = ssh.join("config");
        for (text, refused) in [
            ("Host x\n  User git\n  ProxyCommand none\n", false),
            ("Host x\n  ProxyJump bastion\n", false),
            ("Host x\n\tProxyCommand nc %h %p\n", true),
            ("host x\n  proxycommand=nc %h %p\n", true),
            ("Match host x exec \"true\"\n", true),
            ("Match host x !exec true\n", true),
            ("PKCS11Provider /usr/lib/p11.so\n", true),
            ("LocalCommand echo\n", true),
            ("# ProxyCommand nc\n", false),
            ("\"ProxyCommand\" nc %h %p\n", true),
            ("Proxy\"Command\"=nc %h %p\n", true),
            ("Match host x \"ex\"ec true\n", true),
        ] {
            std::fs::write(&config, text).unwrap();
            assert_eq!(
                configuration(&config, &ssh, temp.path(), 0, &mut Read::default()).is_err(),
                refused,
                "{text}"
            );
        }
        // Through an include.
        std::fs::write(ssh.join("more"), "ProxyCommand nc %h %p\n").unwrap();
        std::fs::write(&config, "Include more\n").unwrap();
        assert!(configuration(&config, &ssh, temp.path(), 0, &mut Read::default()).is_err());
    }

    #[test]
    fn another_mount_of_the_same_files_is_found() {
        let one = "22 1 0:35 /@home /home rw,relatime shared:1 - btrfs /dev/x rw\n\
                   23 1 0:35 /@ / rw shared:2 - btrfs /dev/x rw\n\
                   24 1 0:22 / /tmp rw shared:3 - tmpfs tmpfs rw\n";
        assert_eq!(alias(Path::new("/home/kris/.ssh"), one), None);
        assert_eq!(below(Path::new("/home/kris/.ssh"), one), None);
        let inside = format!("{one}27 22 0:40 / /home/kris/.ssh/remote rw - fuse.sshfs x rw\n");
        assert_eq!(
            below(Path::new("/home/kris/.ssh"), &inside),
            Some(PathBuf::from("/home/kris/.ssh/remote"))
        );
        let top = format!("{one}25 1 0:35 / /mnt/top\\040volume rw shared:4 - btrfs /dev/x rw\n");
        assert_eq!(
            alias(Path::new("/home/kris/.ssh"), &top),
            Some(PathBuf::from("/mnt/top volume/@home/kris/.ssh"))
        );
        let bound = format!("{one}26 1 0:35 /@home/kris /srv/kris rw - btrfs /dev/x rw\n");
        assert_eq!(
            alias(Path::new("/home/kris/.ssh"), &bound),
            Some(PathBuf::from("/srv/kris/.ssh"))
        );
    }

    /// What a daemon starting now finds in the home `home`.
    fn found_now(home: &Path) -> Found {
        Found {
            account: home.to_owned(),
            home: Some(home.to_owned()),
            ssh: home.join(".ssh"),
            settings: Vec::new(),
            kept: Vec::new(),
            written: Vec::new(),
            shared: shared_folders(home, Some(home), &no_vars, &[]),
            read_only: Vec::new(),
            later: Arc::default(),
            pinned: Vec::new(),
            made: false,
            started: std::time::SystemTime::now(),
        }
    }

    #[test]
    fn a_program_of_ssh_a_run_in_full_may_have_written_is_not_run() {
        let temp = tempfile::tempdir().unwrap();
        let wrapper = temp.path().join(".ssh/wrap");
        std::fs::create_dir_all(wrapper.parent().unwrap()).unwrap();
        std::fs::write(&wrapper, "").unwrap();
        std::thread::sleep(std::time::Duration::from_millis(20));
        let found = found_now(temp.path());
        assert!(checked("~/.ssh/wrap", Some(&found)).is_ok());
        std::thread::sleep(std::time::Duration::from_millis(20));

        // Changed in place since the daemon's start, as a run in Full may (`~/.ssh` is read-only
        // to a confined run alone), or made since.
        std::fs::write(&wrapper, "#!/bin/sh\n").unwrap();
        let made = temp.path().join(".ssh/made");
        std::fs::write(&made, "").unwrap();

        for refused in ["~/.ssh/wrap", "~/.ssh/made", "~/.ssh/missing"] {
            let why = checked(refused, Some(&found)).unwrap_err();
            assert!(why.contains("since the daemon's start"), "{refused}: {why}");
        }
    }

    #[test]
    fn a_replaced_settings_file_says_to_restart_the_daemon_or_work_in_full() {
        let temp = tempfile::tempdir().unwrap();
        let home = temp.path().canonicalize().unwrap();
        let settings = home.join(".gitconfig");
        std::fs::write(&settings, "").unwrap();
        let mut found = found_now(&home);
        found
            .read_only
            .push((settings.clone(), identity(&settings).unwrap()));
        assert!(changed(&found, &settings).is_none());

        // As `git config --global` in Full does: a new file renamed over the old.
        let new = home.join(".gitconfig.lock");
        std::fs::write(&new, "[user]\n").unwrap();
        std::fs::rename(&new, &settings).unwrap();

        let why = changed(&found, &settings).unwrap();
        assert!(why.contains("restart the daemon, or work in Full"), "{why}");
    }

    /// A settings file in the version `name` of a folder a dotfiles manager versions.
    fn version(home: &Path, name: &str) -> PathBuf {
        let file = home.join(format!("dots/{name}/config"));
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(&file, format!("[user]\n\tname = {name}\n")).unwrap();
        file
    }

    /// What a dotfiles update does to `link`: a new link renamed over it.
    fn relink(link: &Path, target: &Path) {
        let new = link.with_extension("new");
        std::os::unix::fs::symlink(target, &new).unwrap();
        std::fs::rename(&new, link).unwrap();
    }

    /// What a daemon starting now finds of the settings at `links`, the folders `kept` kept.
    fn found_settings(home: &Path, links: &[&Path], kept: &[&Path]) -> Found {
        let mut found = found_now(home);
        for link in links {
            found.settings.push(Setting {
                named: link.to_path_buf(),
                file: leads(link).unwrap(),
                unkept: None,
                taken: None,
            });
        }
        for folder in kept {
            found.kept.push(folder.to_path_buf());
            found
                .read_only
                .push((folder.to_path_buf(), identity(folder).unwrap()));
        }
        found
    }

    #[test]
    fn the_links_on_the_way_to_a_file_are_found_with_their_folders() {
        let temp = tempfile::tempdir().unwrap();
        let home = temp.path().canonicalize().unwrap();
        let a = version(&home, "a");
        std::fs::create_dir_all(home.join("config")).unwrap();
        // A link to a folder, then a link to the file, one relative.
        std::os::unix::fs::symlink(home.join("dots"), home.join("config/git")).unwrap();
        std::os::unix::fs::symlink("a/config", home.join("dots/current")).unwrap();

        assert_eq!(links_on_the_way(&a).unwrap(), []);
        assert_eq!(
            links_on_the_way(&home.join("config/git/current")).unwrap(),
            [
                (home.join("config/git"), home.join("config")),
                (home.join("dots/current"), home.join("dots")),
            ]
        );
        assert_eq!(leads(&home.join("config/git/current")), Some(a));
    }

    /// What no environment variable says.
    fn no_vars(_: &str) -> Option<OsString> {
        None
    }

    #[test]
    fn only_a_folder_of_its_own_below_the_home_is_kept_for_a_link() {
        let temp = tempfile::tempdir().unwrap();
        let home = temp.path().canonicalize().unwrap();
        std::fs::create_dir_all(home.join("gitlink")).unwrap();
        let shared = shared_folders(&home, Some(&home), &no_vars, &[]);

        assert!(keepable(&home.join("gitlink"), &shared));
        assert!(!keepable(&home, &shared), "the home itself");
        assert!(!keepable(home.parent().unwrap(), &shared));
        assert!(!keepable(Path::new("/tmp"), &shared));
    }

    #[test]
    fn an_unset_xdg_config_home_never_makes_the_config_folder_read_only() {
        let temp = tempfile::tempdir().unwrap();
        let home = temp.path().canonicalize().unwrap();
        std::fs::create_dir_all(home.join(".config/git")).unwrap();
        std::fs::create_dir_all(home.join("settings")).unwrap();
        std::os::unix::fs::symlink(home.join("settings"), home.join("settings-link")).unwrap();

        // Unset: git reads `~/.config/git/config`, and `~/.config` is every program's.
        let unset = shared_folders(&home, Some(&home), &no_vars, &[]);
        assert!(!keepable(&home.join(".config"), &unset));
        assert!(keepable(&home.join(".config/git"), &unset));

        // Set with a slash at its end, or through a link: the same folder.
        let slash = |name: &str| {
            (name == "XDG_CONFIG_HOME")
                .then(|| OsString::from(format!("{}/", home.join(".config").display())))
        };
        assert!(!keepable(
            &home.join(".config"),
            &shared_folders(&home, Some(&home), &slash, &[])
        ));
        let linked = |name: &str| {
            (name == "XDG_CONFIG_HOME").then(|| home.join("settings-link").into_os_string())
        };
        assert!(!keepable(
            &home.join("settings"),
            &shared_folders(&home, Some(&home), &linked, &[])
        ));
    }

    #[test]
    fn a_link_in_a_shared_folder_of_the_home_is_refused_not_kept() {
        let temp = tempfile::tempdir().unwrap();
        let home = temp.path().canonicalize().unwrap();
        let shared = shared_folders(&home, Some(&home), &no_vars, &[]);
        let a = version(&home, "a");
        for name in [
            ".local",
            ".local/share",
            ".local/state",
            ".cache",
            "projects",
            "workspaces",
            ".local/share/flottille",
            ".local/share/flottille/projects",
        ] {
            let folder = home.join(name);
            std::fs::create_dir_all(&folder).unwrap();
            assert!(!keepable(&folder, &shared), "{name}");
            // A link directly in it is never kept: the whole folder would be read-only to runs.
            let link = folder.join("config");
            std::os::unix::fs::symlink(&a, &link).unwrap();
            let setting = Setting {
                named: link.clone(),
                file: a.clone(),
                unkept: None,
                taken: None,
            };
            assert_eq!(
                keep_for(&setting, &shared).unwrap(),
                Vec::<PathBuf>::new(),
                "{name}"
            );
            std::fs::remove_file(&link).unwrap();
        }
        let own = home.join("gitlink");
        std::fs::create_dir_all(&own).unwrap();
        assert!(keepable(&own, &shared));
    }

    /// A settings file `old` (made), its link at `home/gitlink/config`.
    fn linked(home: &Path, old: &Path) -> Setting {
        std::fs::create_dir_all(old.parent().unwrap()).unwrap();
        std::fs::write(old, "").unwrap();
        std::fs::create_dir_all(home.join("gitlink")).unwrap();
        let link = home.join("gitlink/config");
        let _ = std::fs::remove_file(&link);
        std::os::unix::fs::symlink(old, &link).unwrap();
        Setting {
            named: link,
            file: old.to_owned(),
            unkept: None,
            taken: None,
        }
    }

    #[test]
    fn the_nearest_folder_holding_the_versions_is_kept_at_the_start() {
        let temp = tempfile::tempdir().unwrap();
        let home = temp.path().canonicalize().unwrap();
        let shared = shared_folders(&home, Some(&home), &no_vars, &[]);
        // A manager that keeps `versions/<n>/git-config` and a link to it from a folder of its
        // own: the dotfiles' folder above the versions, where it may stage the next one.
        let setting = linked(&home, &home.join("dots/versions/a/git-config"));
        let mut kept = keep_for(&setting, &shared).unwrap();
        kept.sort();
        assert_eq!(kept, [home.join("dots"), home.join("gitlink")]);

        // Below a folder of projects, only the dotfiles' own: the projects folder is every project's.
        let setting = linked(&home, &home.join("projects/dotfiles/a/config"));
        let mut kept = keep_for(&setting, &shared).unwrap();
        kept.sort();
        assert_eq!(kept, [home.join("gitlink"), home.join("projects/dotfiles")]);
    }

    #[test]
    fn the_folder_of_a_manager_that_copies_the_home_in_each_version_is_kept() {
        let temp = tempfile::tempdir().unwrap();
        let home = temp.path().canonicalize().unwrap();
        let shared = shared_folders(&home, Some(&home), &no_vars, &[]);
        // A manager that keeps a copy of the home in each version, `~/.config/git/config` a link
        // into the one in use: the next version is in the manager's folder, not in this one's.
        let desk = home.join(".local/share/desk");
        let setting = linked(&home, &desk.join("versions/aaa/config/.config/git/config"));
        let mut kept = keep_for(&setting, &shared).unwrap();
        kept.sort();
        assert_eq!(kept, [home.join(".local/share/desk"), home.join("gitlink")]);
    }

    #[test]
    fn a_projects_folder_holding_the_dotfiles_is_never_kept() {
        let temp = tempfile::tempdir().unwrap();
        let home = temp.path().canonicalize().unwrap();
        // A folder of projects no name list knows, holding a project of the daemon's and the
        // dotfiles' versions directly.
        let app = home.join("Projects/app");
        std::fs::create_dir_all(&app).unwrap();
        let shared = shared_folders(&home, Some(&home), &no_vars, std::slice::from_ref(&app));
        assert!(!keepable(&home.join("Projects"), &shared));
        assert!(!keepable(&app, &shared));
        assert!(!keepable(&app.join("src"), &shared));

        let setting = linked(&home, &home.join("Projects/a/config"));
        let why = keep_for(&setting, &shared).unwrap_err();
        assert!(
            why.contains(&home.join("Projects").display().to_string()),
            "{why}"
        );
        assert!(why.contains("project"), "{why}");

        // One folder deeper, the dotfiles' own folder is kept, never the projects folder.
        let setting = linked(&home, &home.join("Projects/dotfiles/a/config"));
        let mut kept = keep_for(&setting, &shared).unwrap();
        kept.sort();
        assert_eq!(kept, [home.join("Projects/dotfiles"), home.join("gitlink")]);
    }

    #[test]
    fn a_dotfiles_repository_that_is_a_project_is_never_kept() {
        let temp = tempfile::tempdir().unwrap();
        let home = temp.path().canonicalize().unwrap();
        let dotfiles = home.join("dotfiles");
        let old = dotfiles.join("a/config");
        let setting = linked(&home, &old);
        // The dotfiles' repository is a project's folder; or a workspace of one is in it.
        for work in [dotfiles.clone(), dotfiles.join("work/feature")] {
            std::fs::create_dir_all(&work).unwrap();
            let shared = shared_folders(&home, Some(&home), &no_vars, std::slice::from_ref(&work));
            let why = keep_for(&setting, &shared).unwrap_err();
            assert!(why.contains(&dotfiles.display().to_string()), "{why}");
            assert!(why.contains("project"), "{why}");
        }

        // Nothing kept, a relink is refused saying why.
        let shared = shared_folders(
            &home,
            Some(&home),
            &no_vars,
            std::slice::from_ref(&dotfiles),
        );
        let mut found = found_now(&home);
        let why = keep_for(&setting, &shared).unwrap_err();
        found.settings.push(Setting {
            unkept: Some(why.clone()),
            ..setting
        });
        let b = dotfiles.join("b/config");
        std::fs::create_dir_all(b.parent().unwrap()).unwrap();
        std::fs::write(&b, "").unwrap();
        relink(&home.join("gitlink/config"), &b);
        let refused = settle(&found, &found.settings[0]).unwrap_err();
        assert!(refused.contains(&why), "{refused}");
        assert!(refused.contains("flottille daemon stop"), "{refused}");
    }

    #[test]
    fn a_read_only_path_reached_through_a_link_now_is_changed() {
        let temp = tempfile::tempdir().unwrap();
        let home = temp.path().canonicalize().unwrap();
        let file = home.join("inc/extra");
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(&file, "").unwrap();
        let mut found = found_now(&home);
        found
            .read_only
            .push((file.clone(), identity(&file).unwrap()));
        assert!(changed(&found, &file).is_none());

        // The same file, its folder moved and a link left at its place: a command started since
        // does not make it read-only.
        std::fs::rename(home.join("inc"), home.join("moved")).unwrap();
        std::os::unix::fs::symlink(home.join("moved"), home.join("inc")).unwrap();

        assert_eq!(identity(&file), recorded(&found, &file));
        assert!(changed(&found, &file).is_some());
    }

    #[test]
    fn a_kept_folder_whose_identity_was_never_read_is_not_kept() {
        let temp = tempfile::tempdir().unwrap();
        let home = temp.path().canonicalize().unwrap();
        let a = version(&home, "a");
        let kept = home.join("gitlink");
        std::fs::create_dir_all(&kept).unwrap();
        let link = kept.join("config");
        std::os::unix::fs::symlink(&a, &link).unwrap();
        // Kept, but never made read-only: no identity recorded for either folder.
        let mut found = found_settings(&home, &[&link], &[]);
        found.kept.extend([kept.clone(), home.join("dots")]);

        let b = version(&home, "b");
        relink(&link, &b);

        assert!(settle(&found, &found.settings[0]).is_err());
    }

    #[test]
    fn links_that_never_end_are_an_error_not_a_short_list() {
        let temp = tempfile::tempdir().unwrap();
        let home = temp.path().canonicalize().unwrap();
        std::os::unix::fs::symlink(home.join("two"), home.join("one")).unwrap();
        std::os::unix::fs::symlink(home.join("one"), home.join("two")).unwrap();
        let why = links_on_the_way(&home.join("one")).unwrap_err();
        assert!(why.contains("too many links"), "{why}");
    }

    #[test]
    fn a_link_moved_to_a_new_version_is_accepted_where_its_folder_is_kept() {
        let temp = tempfile::tempdir().unwrap();
        let home = temp.path().canonicalize().unwrap();
        let a = version(&home, "a");
        let kept = home.join("gitlink");
        std::fs::create_dir_all(&kept).unwrap();
        let link = kept.join("config");
        std::os::unix::fs::symlink(&a, &link).unwrap();
        // The folder of the versions is kept since the start too (`keep_for`).
        let found = found_settings(&home, &[&link], &[&kept, &home.join("dots")]);
        assert_eq!(git_now(&found).unwrap(), std::slice::from_ref(&a));

        // A dotfiles update: a new version, the link moved to it, the old one removed.
        let b = version(&home, "b");
        relink(&link, &b);
        std::fs::remove_dir_all(a.parent().unwrap()).unwrap();

        assert_eq!(git_now(&found).unwrap(), std::slice::from_ref(&b));
        // The new file is kept from now on, its identity the one judged.
        assert_eq!(recorded(&found, &b), identity(&b));
        assert!(changed(&found, &b).is_none());
        // In place afterwards, it is the one judged still; replaced, it is not.
        let replaced = home.join("dots/b/config.new");
        std::fs::write(&replaced, "").unwrap();
        std::fs::rename(&replaced, &b).unwrap();
        assert!(
            changed(&found, &b)
                .unwrap()
                .contains("a file a run can write")
        );
    }

    #[test]
    fn a_relinked_git_config_a_run_wrote_before_the_push_is_refused() {
        let temp = tempfile::tempdir().unwrap();
        let home = temp.path().canonicalize().unwrap();
        let a = version(&home, "a");
        let kept = home.join("gitlink");
        std::fs::create_dir_all(&kept).unwrap();
        let link = kept.join("config");
        std::os::unix::fs::symlink(&a, &link).unwrap();
        // The link's folder is kept, the folder of the versions is not: a run writes there.
        let found = found_settings(&home, &[&link], &[&kept]);

        let b = version(&home, "b");
        relink(&link, &b);
        // Any confined command before the next push, as the manager's own files are the user's.
        std::fs::write(&b, "[core]\n\tsshCommand = ./run-me\n").unwrap();

        let why = settle(&found, &found.settings[0]).unwrap_err();
        assert!(why.contains("a file a run can write"), "{why}");
        assert!(why.contains(&link.display().to_string()), "{why}");
        assert!(why.contains("flottille daemon stop"), "{why}");
        // Nothing was recorded: it is read by nothing.
        assert_eq!(recorded(&found, &b), None);
        assert!(git_unlent(&found).is_some());
    }

    #[test]
    fn a_retargeted_git_config_holding_the_same_is_read_from_the_copy_taken_at_the_start() {
        let temp = tempfile::tempdir().unwrap();
        let home = temp.path().canonicalize().unwrap();
        let a = version(&home, "a");
        let kept = home.join("gitlink");
        std::fs::create_dir_all(&kept).unwrap();
        let link = kept.join("config");
        std::os::unix::fs::symlink(&a, &link).unwrap();
        let mut found = found_settings(&home, &[&link], &[&kept]);
        let runtime = tempfile::tempdir().unwrap();
        let copies = runtime.path().join("git-settings");
        take(&mut found.settings, &copies);

        // An update in a folder a run can write: a new version holding the same, the old removed.
        let b = home.join("dots/b/config");
        std::fs::create_dir_all(b.parent().unwrap()).unwrap();
        std::fs::copy(&a, &b).unwrap();
        relink(&link, &b);
        std::fs::remove_dir_all(a.parent().unwrap()).unwrap();

        let read = git_now(&found).unwrap();
        assert_eq!(read, [copies.canonicalize().unwrap().join("0")]);
        assert!(git_unlent(&found).is_none());
        // A run that writes the file git reads now writes nothing a push reads, and the next
        // judgement refuses it.
        std::fs::write(&b, "[core]\n\tsshCommand = ./run-me\n").unwrap();
        assert_eq!(
            std::fs::read_to_string(&read[0]).unwrap(),
            "[user]\n\tname = a\n"
        );
        assert!(git_unlent(&found).is_some());
    }

    #[test]
    fn a_git_config_that_names_a_file_from_its_own_place_is_not_copied() {
        let temp = tempfile::tempdir().unwrap();
        let home = temp.path().canonicalize().unwrap();
        let mut found = found_now(&home);
        for (name, text) in [
            ("relative", "[include]\n\tpath = local.gitconfig\n"),
            (
                "here",
                "[includeIf \"gitdir:./work/\"]\n\tpath = ~/work.gitconfig\n",
            ),
            (
                "here, whatever the case",
                "[includeIf \"gitdir/i:./work/\"]\n\tpath = ~/work.gitconfig\n",
            ),
            (
                "anchored",
                "[include]\n\tpath = ~/.config/git/config.local\n",
            ),
        ] {
            let file = home.join(name);
            std::fs::write(&file, text).unwrap();
            found.settings.push(Setting {
                named: file.clone(),
                file,
                unkept: None,
                taken: None,
            });
        }
        let runtime = tempfile::tempdir().unwrap();
        take(&mut found.settings, &runtime.path().join("git-settings"));

        let taken: Vec<bool> = found.settings.iter().map(|s| s.taken.is_some()).collect();
        assert_eq!(taken, [false, false, false, true]);
    }

    #[test]
    fn a_moved_config_with_an_include_changed_since_the_start_is_refused() {
        let temp = tempfile::tempdir().unwrap();
        let home = temp.path().canonicalize().unwrap();
        let included = home.join("included.gitconfig");
        std::fs::write(&included, "[user]\n\temail = a@example.invalid\n").unwrap();
        let a = home.join("dots/a/config");
        std::fs::create_dir_all(a.parent().unwrap()).unwrap();
        let text = format!("[include]\n\tpath = {}\n", included.display());
        std::fs::write(&a, &text).unwrap();
        let kept = home.join("gitlink");
        std::fs::create_dir_all(&kept).unwrap();
        let link = kept.join("config");
        std::os::unix::fs::symlink(&a, &link).unwrap();
        let mut found = found_settings(&home, &[&link], &[&kept]);
        found
            .read_only
            .push((included.clone(), identity(&included).unwrap()));
        let runtime = tempfile::tempdir().unwrap();
        take(&mut found.settings, &runtime.path().join("git-settings"));
        assert!(found.settings[0].taken.is_some());
        // The update: a new version holding the same, the old removed.
        let b = home.join("dots/b/config");
        std::fs::create_dir_all(b.parent().unwrap()).unwrap();
        std::fs::write(&b, &text).unwrap();
        relink(&link, &b);
        std::fs::remove_dir_all(a.parent().unwrap()).unwrap();
        assert!(git_unlent(&found).is_none());

        // The file it includes, replaced as a run could, with what a push must not be given.
        let new = home.join("included.new");
        std::fs::write(&new, "[http]\n\tproxy = http://127.0.0.1:9\n").unwrap();
        std::fs::rename(&new, &included).unwrap();

        let why = git_unlent(&found).unwrap();
        assert!(why.contains(&included.display().to_string()), "{why}");
    }

    #[test]
    fn a_git_config_git_cannot_read_at_the_start_is_not_copied() {
        let temp = tempfile::tempdir().unwrap();
        let home = temp.path().canonicalize().unwrap();
        let mut found = found_now(&home);
        // A relative include git would read, past a line it cannot: what it includes is unknown.
        let file = home.join("config");
        std::fs::write(&file, "[include]\n\tpath = local.gitconfig\n[broken\n").unwrap();
        found.settings.push(Setting {
            named: file.clone(),
            file,
            unkept: None,
            taken: None,
        });
        let runtime = tempfile::tempdir().unwrap();
        take(&mut found.settings, &runtime.path().join("git-settings"));

        assert!(found.settings[0].taken.is_none());
    }

    #[test]
    fn a_git_config_that_really_changed_is_refused_naming_the_file_the_user_knows() {
        let temp = tempfile::tempdir().unwrap();
        let home = temp.path().canonicalize().unwrap();
        let version = |hash: &str, text: &str| {
            let file = home.join(format!(
                ".local/share/desk/versions/{hash}/config/.config/git/config"
            ));
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            std::fs::write(&file, text).unwrap();
            file
        };
        let a = version("aaa", "[user]\n\tname = a\n");
        let kept = home.join(".config/git");
        std::fs::create_dir_all(&kept).unwrap();
        let link = kept.join("config");
        std::os::unix::fs::symlink(&a, &link).unwrap();
        let found = found_settings(&home, &[&link], &[&kept]);

        // An update whose settings say something else, in a folder a run can write.
        let b = version("bbb", "[core]\n\tsshCommand = ./run-me\n");
        relink(&link, &b);
        std::fs::remove_dir_all(a.parent().unwrap()).unwrap();

        let why = git_unlent(&found).unwrap();
        assert!(why.contains(&link.display().to_string()), "{why}");
        assert!(!why.contains("versions/"), "{why}");
    }

    #[test]
    fn a_relinked_git_config_with_another_hard_link_is_refused() {
        let temp = tempfile::tempdir().unwrap();
        let home = temp.path().canonicalize().unwrap();
        let a = version(&home, "a");
        let kept = home.join("gitlink");
        std::fs::create_dir_all(&kept).unwrap();
        let link = kept.join("config");
        std::os::unix::fs::symlink(&a, &link).unwrap();
        let found = found_settings(&home, &[&link], &[&kept, &home.join("dots")]);

        let b = version(&home, "b");
        // An alias in a folder a run writes, which stays writable when the file is kept.
        std::fs::create_dir_all(home.join("scratch")).unwrap();
        std::fs::hard_link(&b, home.join("scratch/alias")).unwrap();
        relink(&link, &b);

        let why = settle(&found, &found.settings[0]).unwrap_err();
        assert!(why.contains("another hard link"), "{why}");
        assert!(why.contains("flottille daemon stop"), "{why}");
    }

    #[test]
    fn a_link_a_run_can_replace_is_refused_saying_so() {
        let temp = tempfile::tempdir().unwrap();
        let home = temp.path().canonicalize().unwrap();
        let a = version(&home, "a");
        // In the home folder, which cannot be kept; and in a folder that was not kept.
        let in_home = home.join(".gitconfig");
        std::os::unix::fs::symlink(&a, &in_home).unwrap();
        let other = home.join("other");
        std::fs::create_dir_all(&other).unwrap();
        let in_other = other.join("config");
        std::os::unix::fs::symlink(&a, &in_other).unwrap();
        let found = found_settings(&home, &[&in_home, &in_other], &[]);
        let b = version(&home, "b");
        relink(&in_home, &b);
        relink(&in_other, &b);

        for setting in &found.settings {
            let why = settle(&found, setting).unwrap_err();
            assert!(why.contains("a link a run can replace"), "{why}");
            assert!(why.contains("flottille daemon stop"), "{why}");
        }
    }

    /// What the daemon finds with its settings a link in `home/gitlink` to a version of
    /// `home/dots`, and no project.
    fn found_dotfiles(home: &Path) -> Found {
        let setting = linked(home, &home.join("dots/versions/a/git-config"));
        let mut found = found_now(home);
        found.settings.push(setting);
        found_again(&found, &[], &[]).trusted()
    }

    impl Found {
        /// As at a start, which ends what may have written before.
        fn trusted(mut self) -> Found {
            self.written.clear();
            self
        }
    }

    #[test]
    fn a_project_added_below_a_kept_folder_leaves_the_versions_kept() {
        let temp = tempfile::tempdir().unwrap();
        let home = temp.path().canonicalize().unwrap();
        let found = found_dotfiles(&home);
        assert_eq!(found.kept, [home.join("dots"), home.join("gitlink")]);
        let app = home.join("dots/app");
        std::fs::create_dir_all(&app).unwrap();

        let added = found_again(&found, std::slice::from_ref(&app), &[]);

        let versions = home.join("dots/versions");
        assert_eq!(added.kept, [versions.clone(), home.join("gitlink")]);
        let mut read_only: Vec<&PathBuf> = added.read_only.iter().map(|(path, _)| path).collect();
        read_only.sort();
        assert_eq!(read_only, [&versions, &home.join("gitlink")]);
        // The versions were read-only all along: one made since is still trusted.
        assert!(under_kept(&added, &versions.join("b")));
        assert!(!under_kept(&added, &app));
    }

    #[test]
    fn a_folder_kept_again_once_its_project_is_removed_is_not_trusted() {
        let temp = tempfile::tempdir().unwrap();
        let home = temp.path().canonicalize().unwrap();
        let found = found_dotfiles(&home);
        let versions = home.join("dots/versions");

        let added = found_again(&found, std::slice::from_ref(&versions), &[]);
        assert!(added.kept.iter().all(|kept| !versions.starts_with(kept)));
        assert!(added.settings[0].unkept.is_some());
        let removed = found_again(&added, &[], std::slice::from_ref(&versions));

        assert_eq!(removed.kept, [home.join("dots"), home.join("gitlink")]);
        assert!(removed.settings[0].unkept.is_none());
        // A command may have written there meanwhile, and one may still run.
        assert!(!under_kept(&removed, &versions.join("b")));
        let again = found_again(&removed, &[], &[]);
        assert!(!under_kept(&again, &versions.join("b")));
    }

    #[test]
    fn ssh_stays_read_only_when_it_is_a_kept_folder_a_project_is_added_in() {
        let temp = tempfile::tempdir().unwrap();
        let home = temp.path().canonicalize().unwrap();
        let ssh = home.join(".ssh");
        // The git settings are a link to a file of `~/.ssh`, which is kept for them.
        let setting = linked(&home, &ssh.join("git/config"));
        let mut found = found_now(&home);
        found.settings.push(setting);
        found.read_only.push((ssh.clone(), identity(&ssh).unwrap()));
        let found = found_again(&found, &[], &[]).trusted();
        assert_eq!(found.kept, [ssh.clone(), home.join("gitlink")]);
        let app = ssh.join("app");
        std::fs::create_dir_all(&app).unwrap();

        let mut added = found_again(&found, std::slice::from_ref(&app), &[]);

        assert!(!added.kept.contains(&ssh));
        assert_eq!(recorded(&added, &ssh), identity(&ssh));
        assert_eq!(changed(&added, &ssh), None);
        // Were it ever not there, no agent would be lent.
        added.read_only.retain(|(path, _)| *path != ssh);
        let why = changed(&added, &ssh).unwrap();
        assert!(why.contains("is not kept read-only"), "{why}");
    }

    #[test]
    fn a_restart_is_advised_only_where_it_helps() {
        let temp = tempfile::tempdir().unwrap();
        let home = temp.path().canonicalize().unwrap();
        let mut found = found_dotfiles(&home);
        let ssh = home.join(".ssh");
        let (app, git) = (home.join("dots/app"), home.join("dots/gits/web"));
        for folder in [&app, &git, &ssh.join("web"), &home.join("web")] {
            std::fs::create_dir_all(folder).unwrap();
        }
        found.read_only.push((ssh.clone(), identity(&ssh).unwrap()));
        let said = |folder: &Path, work: &[PathBuf]| {
            unwritable_of(&found, folder, &folder.join(".git"), &[], work).unwrap_or_default()
        };

        // A project put in the projects' files by hand: a restart finds it.
        let why = said(&app, std::slice::from_ref(&app));
        assert!(why.contains("restart the daemon"), "{why}");
        assert!(why.contains("a push over SSH is refused"), "{why}");
        // The folder it would open is named, and no other project's.
        let why = said(&app, &[home.join("web"), app.clone()]);
        assert!(
            why.contains(&format!("if {} is where", app.display())),
            "{why}"
        );
        // What `ssh` reads, and a git folder there of a project elsewhere: it changes nothing.
        let web = [home.join("web"), ssh.join("web")];
        let why = said(&ssh.join("web"), &web);
        let moved = format!("move {} out of it", ssh.join("web").display());
        assert!(why.contains(&moved), "{why}");
        assert!(!why.contains("restart"), "{why}");
        let why = unwritable_of(&found, &web[0], &git, &[], &web).unwrap();
        let leads = format!("the .git of {} leads there", web[0].display());
        assert!(why.contains(&leads), "{why}");
        assert!(why.contains("only if it is that project's own"), "{why}");
        assert!(!why.contains("restart"), "{why}");
        assert_eq!(said(&home.join("web"), &web), "");
    }

    #[test]
    fn a_kept_folder_a_run_swapped_is_no_longer_kept() {
        let temp = tempfile::tempdir().unwrap();
        let home = temp.path().canonicalize().unwrap();
        let a = version(&home, "a");
        let kept = home.join("gitlink");
        std::fs::create_dir_all(&kept).unwrap();
        let link = kept.join("config");
        std::os::unix::fs::symlink(&a, &link).unwrap();
        let found = found_settings(&home, &[&link], &[&kept]);

        // The folder itself replaced by another, with a link of its own to a file it wrote.
        let b = version(&home, "b");
        std::fs::rename(&kept, home.join("gitlink.old")).unwrap();
        std::fs::create_dir_all(&kept).unwrap();
        std::os::unix::fs::symlink(&b, &link).unwrap();

        let why = settle(&found, &found.settings[0]).unwrap_err();
        assert!(why.contains("a link a run can replace"), "{why}");
    }

    #[test]
    fn a_settings_file_that_became_one_with_no_link_is_a_file_a_run_can_write() {
        let temp = tempfile::tempdir().unwrap();
        let home = temp.path().canonicalize().unwrap();
        let a = version(&home, "a");
        let settings = home.join(".gitconfig");
        std::os::unix::fs::symlink(&a, &settings).unwrap();
        let found = found_settings(&home, &[&settings], &[]);

        // The link replaced by a file of its own.
        std::fs::remove_file(&settings).unwrap();
        std::fs::write(&settings, "[user]\n\tname = Someone\n").unwrap();

        let why = settle(&found, &found.settings[0]).unwrap_err();
        assert!(why.contains("a file a run can write"), "{why}");
        assert!(why.contains("flottille daemon stop"), "{why}");
    }

    #[test]
    fn the_user_s_ssh_command_runs_nothing_a_run_can_change() {
        let temp = tempfile::tempdir().unwrap();
        let wrapper = temp.path().join(".ssh/wrap");
        std::fs::create_dir_all(wrapper.parent().unwrap()).unwrap();
        std::fs::write(&wrapper, "").unwrap();
        let found = found_now(temp.path());
        assert!(checked("ssh -i ~/.ssh/work -o IdentitiesOnly=yes", Some(&found)).is_ok());
        // Its first options, which win over any later: no shared connection, no forwarding.
        assert_eq!(
            checked(&format!("{} -v", wrapper.display()), Some(&found)).unwrap(),
            OsString::from(format!(
                "{} -o ControlMaster=no -o ControlPath=none -o ForwardAgent=no -v",
                wrapper.display()
            ))
        );
        let own = checked("ssh -i ~/.ssh/work", Some(&found)).unwrap();
        assert!(
            own.to_string_lossy().ends_with(
                " -o ControlMaster=no -o ControlPath=none -o ForwardAgent=no -i ~/.ssh/work"
            ),
            "{own:?}"
        );
        assert!(checked("~/.ssh/wrap -v", Some(&found)).is_ok());
        assert!(checked("ssh -F /dev/null -i ~/.ssh/work", Some(&found)).is_ok());
        assert!(checked("ssh -vp 2222 -l git", Some(&found)).is_ok());
        for refused in [
            "ssh -vF/tmp/config",
            "ssh -vF /tmp/config",
            "ssh -A",
            "ssh -vA",
            "ssh -S /tmp/master",
            "ssh -M",
            "ssh -oControlPath=/tmp/master",
            "ssh -o ControlMaster=auto",
            "ssh -o ForwardAgent=yes",
            "ssh -o controlpersist=yes",
            "~/bin/wrap",
            "/tmp/wrap",
            "ssh -F ~/dots/ssh_config",
            "ssh -oProxyCommand=nc",
            "ssh -o ProxyCommand=nc",
            "ssh -I /tmp/p11.so",
            "ssh $(cat x)",
            "ssh; true",
            "~/.ssh/../bin/wrap",
        ] {
            assert!(checked(refused, Some(&found)).is_err(), "{refused}");
        }
    }

    #[test]
    fn only_the_folders_a_command_could_move_are_kept_in_place() {
        let temp = tempfile::tempdir().unwrap();
        let file = temp.path().join("dots/git/config");
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(&file, "").unwrap();
        let way = on_the_way(&file);
        // The temporary folder is the user's, so is all below it: kept. `/` and `/tmp` are not.
        assert!(way.contains(&temp.path().join("dots/git")));
        assert!(way.contains(&temp.path().join("dots")));
        assert!(!way.contains(&PathBuf::from("/")));
        // SAFETY: getuid cannot fail.
        if unsafe { libc::getuid() } != 0 {
            assert!(!way.contains(&PathBuf::from("/tmp")));
        }
    }
}
