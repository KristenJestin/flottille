//! The root-owned files `ssh` includes, given to every confined command as its own (#1302,
//! `docs/commands.md`, "The environment"). A confined command's user namespace maps the user's
//! id alone (`mounts.rs`): a file root owns shows there as owned by the overflow id, and `ssh`
//! refuses a configuration it includes that is owned by neither root nor the user ("Bad owner or
//! permissions"), which stopped every git command that reaches an SSH remote. An unprivileged
//! process cannot map root into its namespace (that takes `newuidmap`, a setuid helper), so each
//! such file is copied, as it is when the command starts, into a file system the namespace makes,
//! read-only, and put over the file at its own path: the same name and text, owned by the user in
//! the namespace. The text is root's, which no run can write; it is read for that alone, and
//! never logged nor shown.

use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::MetadataExt;
use std::path::{Component, Path, PathBuf};
use std::sync::Mutex;

/// The machine's `ssh` configuration.
const SYSTEM_CONFIG: &str = "/etc/ssh/ssh_config";

/// The variable that plays the machine's configuration, read by a test build only.
pub const SYSTEM: &str = "FLOTTILLE_TEST_SSH_SYSTEM_CONFIG";

/// The variable naming a file while which the copies fail, read by a test build only: a copy is
/// then asked over a path below that file, which no file system can be mounted on.
const FAILING: &str = "FLOTTILLE_TEST_SSH_COPY_FAILS";

/// How deep `Include`s go, as `ssh` reads them.
const INCLUDES_MAX: usize = 16;
/// The files looked at, at most.
const FILES_MAX: usize = 256;
/// The paths the globs of one walk examine, at most.
const GLOB_MAX: usize = 1024;
/// The files copied, at most.
const COPIES_MAX: usize = 64;
/// The bytes of a file read, at most.
const CONFIG_MAX: u64 = 1024 * 1024;

/// A file given to a confined command as its own: its real path, the file it was when read
/// (device and inode), and what it held.
pub struct Copied {
    pub path: PathBuf,
    pub id: (u64, u64),
    pub text: Vec<u8>,
}

/// Each root-owned file the machine's configuration and the user's include, with its text now:
/// its real path (links followed, as `ssh` opens it) and what it holds.
pub fn copies() -> Vec<Copied> {
    // A command's child cannot log: a failure of one is said here, at a later start, once for as
    // long as it lasts.
    static SAID: Mutex<Option<String>> = Mutex::new(None);
    let failed = crate::confine::copies_failed();
    if let Ok(mut said) = SAID.lock()
        && *said != failed
    {
        if let Some(failed) = &failed {
            eprintln!("flottille daemon: {failed}");
        }
        *said = failed;
    }
    // SAFETY: getuid cannot fail.
    if unsafe { libc::getuid() } == 0 {
        return Vec::new();
    }
    let mut copies = walk(&system(), crate::pushed::account(), 0, false).copies;
    if let Some(failing) = std::env::var_os(FAILING).filter(|_| cfg!(debug_assertions))
        && Path::new(&failing).is_file()
    {
        copies.insert(
            0,
            Copied {
                path: Path::new(&failing).join("ssh_config"),
                id: (0, 0),
                text: Vec::new(),
            },
        );
    }
    copies
}

/// What a confined command's `ssh` still refuses of the files root owns that its settings
/// include, each in a line `flottille doctor` says.
pub fn gaps() -> Vec<String> {
    // SAFETY: getuid cannot fail.
    if unsafe { libc::getuid() } == 0 {
        return Vec::new();
    }
    gaps_of(&system(), crate::pushed::account(), 0)
}

/// The machine's configuration, or the test's.
fn system() -> PathBuf {
    match std::env::var_os(SYSTEM).filter(|_| cfg!(debug_assertions)) {
        Some(system) => PathBuf::from(system),
        None => PathBuf::from(SYSTEM_CONFIG),
    }
}

/// The files `owner` owns that `system` and the `account`'s `~/.ssh/config` include, with their
/// text: root's at every start, the test's own in a test.
#[cfg(test)]
fn copies_of(system: &Path, account: Option<&Path>, owner: u32) -> Vec<Copied> {
    walk(system, account, owner, false).copies
}

/// What the walk of the files `owner` owns leaves to `ssh`'s refusal, in the user's words.
fn gaps_of(system: &Path, account: Option<&Path>, owner: u32) -> Vec<String> {
    walk(system, account, owner, true).gaps
}

fn walk<'a>(system: &Path, account: Option<&'a Path>, owner: u32, scan_outside: bool) -> Walk<'a> {
    let mut walk = Walk {
        account,
        owner,
        scan_outside,
        ssh: None,
        seen: 0,
        examined: 0,
        copies: Vec::new(),
        gaps: Vec::new(),
        found: Vec::new(),
    };
    // `ssh` reads a relative `Include` of the machine's configuration in its folder, of the
    // user's in `~/.ssh`.
    if let Some(folder) = system.parent() {
        walk.visit(system, folder, 0);
    }
    if let Some(account) = account {
        let ssh = account.join(".ssh");
        walk.ssh = ssh.canonicalize().ok().map(|real| (ssh, real));
        if let Some((ssh, _)) = walk.ssh.clone() {
            walk.visit(&ssh.join("config"), &ssh, 0);
        }
    }
    walk
}

/// A walk of the files `ssh` includes. What a confined run can write never steers it: the
/// machine's configuration is followed only through files `ssh` reads, root's (or the walk's
/// first), and the user's only inside `~/.ssh`, read-only to a confined run, as the lent push
/// reads it (`pushed::includes`). A run in Full writes `~/.ssh` as the user does: what it names
/// there is still given only when root owns it, a file the user reads already. Each file is
/// opened without following a link on its way nor waiting on a FIFO, and judged on what was
/// opened. What it cannot give, `ssh` refuses, and it is said (`gaps`).
struct Walk<'a> {
    account: Option<&'a Path>,
    owner: u32,
    /// Whether the user's includes from outside `~/.ssh` are looked at, to be said.
    scan_outside: bool,
    /// `~/.ssh` and its real path, once the user's configuration is walked.
    ssh: Option<(PathBuf, PathBuf)>,
    seen: usize,
    /// The paths the globs of the walk examined so far.
    examined: usize,
    copies: Vec<Copied>,
    gaps: Vec<String>,
    /// The real path of each file the walk read.
    found: Vec<PathBuf>,
}

impl Walk<'_> {
    /// Gives `file` when `ssh` would read it and it is the owner's, and follows what it includes.
    fn visit(&mut self, file: &Path, folder: &Path, depth: usize) {
        if depth > INCLUDES_MAX {
            return;
        }
        if self.seen >= FILES_MAX {
            // Said when something past the limit is the owner's, as a copy past its limit is.
            let owned = file
                .canonicalize()
                .and_then(std::fs::symlink_metadata)
                .is_ok_and(|meta| meta.is_file() && self.owns(&meta));
            if owned {
                self.gap(format!(
                    "the ssh settings include more than {FILES_MAX} files: a run's ssh refuses \
                     those past them that root owns (Bad owner or permissions)"
                ));
            }
            return;
        }
        self.seen += 1;
        let Ok(path) = file.canonicalize() else {
            return;
        };
        if let Some((_, real)) = &self.ssh
            && !path.starts_with(real)
        {
            self.outside(&path);
            return;
        }
        let Some((meta, text)) = read(&path) else {
            if std::fs::symlink_metadata(&path)
                .is_ok_and(|meta| meta.is_file() && meta.len() > CONFIG_MAX && self.owns(&meta))
            {
                self.gap(format!(
                    "{}, which the ssh settings include, is larger than 1 MB: a run's ssh \
                     refuses it (Bad owner or permissions)",
                    path.display()
                ));
            }
            return;
        };
        if !self.found.contains(&path) {
            self.found.push(path.clone());
        }
        // As `ssh` judges an included file, and the user's own configuration: owned by root or
        // the user, written by no one else. The machine's own is not judged.
        let read_by_ssh = meta.mode() & 0o022 == 0;
        let judged = depth > 0 || self.ssh.is_some();
        let given = judged && read_by_ssh && self.owns(&meta);
        if given && !self.copies.iter().any(|done| done.path == path) {
            if self.copies.len() < COPIES_MAX {
                self.copies.push(Copied {
                    path: path.clone(),
                    id: (meta.dev(), meta.ino()),
                    text: text.clone(),
                });
            } else {
                self.gap(format!(
                    "the ssh settings include more than {COPIES_MAX} files root owns: a run's \
                     ssh refuses those past them (Bad owner or permissions)"
                ));
            }
        }
        if self.ssh.is_none() && depth > 0 && !given {
            return;
        }
        for line in String::from_utf8_lossy(&text).lines() {
            let words = crate::pushed::ssh_words(line.trim());
            let Some((keyword, patterns)) = words.split_first() else {
                continue;
            };
            if !keyword.eq_ignore_ascii_case("include") {
                continue;
            }
            for pattern in patterns {
                for found in self.expanded(pattern, folder) {
                    self.visit(&found, folder, depth + 1);
                }
            }
        }
    }

    /// The files the `Include` pattern names, as `ssh` reads it: in the user's configuration,
    /// `~` the account's home and a relative path in `~/.ssh`, inside `~/.ssh` alone; in the
    /// machine's, a relative path in `folder`, and no `~`, which `ssh` refuses there with the
    /// whole configuration. A pattern with a token, a variable or a class of characters names
    /// none here. One of the user's outside `~/.ssh` is not followed: `flottille doctor` looks
    /// at it (`scan_outside`), never a start, following no link on the way, before its first
    /// wildcard as after it: a run may have written any of them.
    fn expanded(&mut self, pattern: &str, folder: &Path) -> Vec<PathBuf> {
        if let (Some((ssh, _)), Some(account)) = (self.ssh.clone(), self.account) {
            return match crate::pushed::includes(pattern, &ssh, account) {
                Ok(found) => found,
                Err(_) => {
                    if self.scan_outside && (!pattern.starts_with('~') || pattern.starts_with("~/"))
                    {
                        let path = match pattern.strip_prefix("~/") {
                            Some(rest) => account.join(rest),
                            None => ssh.join(pattern),
                        };
                        for found in self.glob(&path, false) {
                            self.outside(&found);
                        }
                    }
                    Vec::new()
                }
            };
        }
        if pattern.contains(['$', '%', '[', '\\', '{']) || pattern.starts_with('~') {
            return Vec::new();
        }
        self.glob(&folder.join(pattern), true)
    }

    /// `globbed` within what is left of the walk's budget, said when it runs out.
    fn glob(&mut self, pattern: &Path, links: bool) -> Vec<PathBuf> {
        let (found, cut) = globbed(pattern, links, &mut self.examined);
        if cut {
            self.gap(format!(
                "the ssh settings include patterns that name more than {GLOB_MAX} paths: a run's \
                 ssh refuses the root-owned files past them (Bad owner or permissions)"
            ));
        }
        found
    }

    /// Whether the walk's owner owns what `meta` says.
    fn owns(&self, meta: &std::fs::Metadata) -> bool {
        meta.uid() == self.owner
    }

    /// Says a file of the owner's the user's configuration includes from outside `~/.ssh`: not
    /// followed, so that no run steers the walk, and so refused by `ssh`. A link is no file here:
    /// a run can plant one, and it would name any file root owns.
    fn outside(&mut self, real: &Path) {
        if std::fs::symlink_metadata(real).is_ok_and(|meta| meta.is_file() && self.owns(&meta)) {
            self.gap(format!(
                "{}, which ~/.ssh/config includes from outside ~/.ssh, is root's: a run's ssh \
                 refuses it (Bad owner or permissions). Copy it into ~/.ssh and include the copy",
                real.display()
            ));
        }
    }

    fn gap(&mut self, gap: String) {
        if !self.gaps.contains(&gap) {
            self.gaps.push(gap);
        }
    }
}

/// The paths `pattern`, an absolute path with `*` and `?`, matches, as `glob(3)` finds them for
/// `ssh`: through a link to a folder too, a hidden name matched only by a part that starts with a
/// dot, sorted. Without `links`, none is followed on the way and none is a match: a folder a run
/// can write names what it plants, before a wildcard as after it (the home's own path is a real
/// one). `examined` counts the paths looked at over all the globs of a walk, which stop at
/// `GLOB_MAX`: then the second is whether it was cut.
fn globbed(pattern: &Path, links: bool, examined: &mut usize) -> (Vec<PathBuf>, bool) {
    let parts: Vec<_> = pattern
        .components()
        .filter_map(|part| match part {
            Component::Normal(part) => Some(part),
            Component::ParentDir => Some("..".as_ref()),
            _ => None,
        })
        .collect();
    let mut found = vec![PathBuf::from("/")];
    let unlinked = !links;
    for part in &parts {
        let wild = part.as_bytes().iter().any(|b| matches!(b, b'*' | b'?'));
        let mut next = Vec::new();
        for path in found {
            if *examined >= GLOB_MAX {
                return (Vec::new(), true);
            }
            if !wild {
                *examined += 1;
                let named = path.join(part);
                if std::fs::symlink_metadata(&named)
                    .is_ok_and(|meta| !(unlinked && meta.file_type().is_symlink()))
                {
                    next.push(named);
                }
                continue;
            }
            let Ok(entries) = std::fs::read_dir(&path) else {
                continue;
            };
            for entry in entries.flatten() {
                if *examined >= GLOB_MAX {
                    return (Vec::new(), true);
                }
                *examined += 1;
                let name = entry.file_name();
                if let (Some(name), Some(part)) = (name.to_str(), part.to_str())
                    && flottille_core::glob::matches(part, name)
                    && !(unlinked && entry.file_type().is_ok_and(|kind| kind.is_symlink()))
                {
                    next.push(path.join(name));
                }
            }
        }
        found = next;
    }
    found.sort();
    (found, false)
}

/// What the regular file at `path`, a real path, holds, with what it was when opened: none for a
/// link on its way put there since, a FIFO, a device, a folder or a file past the size read. A
/// kernel without `openat2` (before Linux 5.6) reads none.
fn read(path: &Path) -> Option<(std::fs::Metadata, Vec<u8>)> {
    use std::io::Read;
    let file = crate::confine::open_unfollowed(path, libc::O_RDONLY | libc::O_NONBLOCK)?;
    let meta = file.metadata().ok()?;
    if !meta.is_file() || meta.len() > CONFIG_MAX {
        return None;
    }
    let mut text = Vec::new();
    file.take(CONFIG_MAX + 1).read_to_end(&mut text).ok()?;
    (text.len() as u64 <= CONFIG_MAX).then_some((meta, text))
}

/// What `ssh` refused in `output`: the file of the first "Bad owner or permissions on" that names
/// an absolute path (#1750).
pub fn refused(output: &str) -> Option<PathBuf> {
    const SAID: &str = "Bad owner or permissions on ";
    output.split(SAID).skip(1).find_map(|rest| {
        let file = rest.lines().next()?.trim();
        file.starts_with('/').then(|| PathBuf::from(file))
    })
}

/// The last refusal a run's `ssh` met, as [`said`] said it, for `flottille doctor`.
static LAST: Mutex<Option<String>> = Mutex::new(None);

/// What the run whose `ssh` refused `file` is told of it, in the user's words, and kept for
/// `flottille doctor`: who owns the file and its mode on the machine and, for a `confined` run,
/// as a run started now sees it, why `ssh` refused it and what to fix. The cause of a refusal in
/// a run was not always found (#1750): what is said makes the next one plain. None for a file
/// `ssh` cannot refuse here ([`refusable`]): the line is the run's own output, which it can write,
/// and the daemon reads the machine for it.
pub async fn said(file: &Path, confined: bool) -> Option<String> {
    // Only a namespace of Linux's shows a run other owners than the machine's.
    let confined = confined && cfg!(target_os = "linux");
    let looked = file.to_owned();
    let (machine, gap) = tokio::task::spawn_blocking(move || {
        let found = walk(&system(), crate::pushed::account(), 0, false).found;
        let hidden = crate::confine::runtime_folders();
        if !refusable(&looked, crate::pushed::account(), &hidden, &found) {
            return None;
        }
        let machine = std::fs::metadata(&looked)
            .ok()
            .map(|meta| (meta.uid(), meta.mode()));
        let named = looked.display().to_string();
        let gap = match confined {
            true => gaps().into_iter().find(|gap| gap.contains(&named)),
            false => None,
        };
        Some((machine, gap))
    })
    .await
    .ok()??;
    let in_run = match confined {
        true => Some(seen_in_a_run(file).await),
        false => None,
    };
    let said = said_of(file, machine, in_run, crate::confine::copies_failed(), gap);
    if let Ok(mut last) = LAST.lock() {
        *last = Some(said.clone());
    }
    Some(said)
}

/// Whether a run's `ssh` may refuse `file` here: a path with no `.` nor `..` in it, under
/// `/etc/ssh` or the `account`'s `~/.ssh`, or a file the walk of what `ssh` includes `found`, and
/// neither it nor where it leads in a `hidden` folder (the runtime folders a run is kept from).
/// Any other is a line a run wrote: the daemon tells nothing of what is there.
fn refusable(file: &Path, account: Option<&Path>, hidden: &[PathBuf], found: &[PathBuf]) -> bool {
    let plain = file.is_absolute()
        && file
            .components()
            .all(|part| matches!(part, Component::RootDir | Component::Normal(_)));
    let Some(real) = plain.then(|| file.canonicalize().ok()).flatten() else {
        return false;
    };
    if hidden
        .iter()
        .any(|folder| file.starts_with(folder) || real.starts_with(folder))
    {
        return false;
    }
    file.starts_with("/etc/ssh")
        || account.is_some_and(|account| real.starts_with(account.join(".ssh")))
        || found.contains(&real)
}

/// The last refusal a run's `ssh` met, for `flottille doctor`.
pub fn last_refusal() -> Option<String> {
    LAST.lock().ok()?.clone()
}

/// The owner and mode of `file` as a confined command started now sees it: none where it sees
/// no file there or could not be asked.
async fn seen_in_a_run(file: &Path) -> Option<(u32, u32)> {
    let mut command = tokio::process::Command::new("stat");
    command
        .args(["-L", "-c", "%u %a", "--"])
        .arg(file)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .kill_on_drop(true);
    let child = crate::confine::confined(&mut command)
        .and_then(crate::children::spawn)
        .ok()?;
    let output = tokio::time::timeout(std::time::Duration::from_secs(5), child.wait_with_output())
        .await
        .ok()?
        .ok()?;
    let text = String::from_utf8(output.stdout).ok()?;
    let (uid, mode) = text.trim().split_once(' ')?;
    Some((uid.parse().ok()?, u32::from_str_radix(mode, 8).ok()?))
}

/// Who `uid` is, in the user's words.
fn owner(uid: u32) -> String {
    // SAFETY: getuid cannot fail.
    let me = unsafe { libc::getuid() };
    // The id a user namespace shows for one it does not map (`/proc/sys/kernel/overflowuid`).
    let overflow = std::fs::read_to_string("/proc/sys/kernel/overflowuid")
        .ok()
        .and_then(|id| id.trim().parse().ok())
        .unwrap_or(65534);
    match uid {
        0 => "root".to_owned(),
        uid if uid == me => format!("you (uid {uid})"),
        uid if uid == overflow => {
            format!("nobody (uid {uid}, a user the run's namespace does not map)")
        }
        uid => format!("uid {uid}"),
    }
}

/// Whether `ssh` reads a file it includes owned by `uid` with `mode`.
fn accepted((uid, mode): (u32, u32)) -> bool {
    // SAFETY: getuid cannot fail.
    (uid == 0 || uid == unsafe { libc::getuid() }) && mode & 0o022 == 0
}

/// [`said`], from what was found: `machine` and `in_run` the owner and mode there (`in_run` none
/// for a run that was not confined, `Some(None)` where a run sees no file), `failed` why the copies
/// were not given, `gap` what doctor says of the file.
fn said_of(
    file: &Path,
    machine: Option<(u32, u32)>,
    in_run: Option<Option<(u32, u32)>>,
    failed: Option<String>,
    gap: Option<String>,
) -> String {
    let file = file.display();
    let mut said = format!(
        "ssh refused {file} (Bad owner or permissions): it reads a file its settings include only \
         when root or you own it and neither its group nor others may write it."
    );
    match machine {
        Some((uid, mode)) => said.push_str(&format!(
            " On this machine it is owned by {}, mode {:o}.",
            owner(uid),
            mode & 0o7777
        )),
        None => said.push_str(" It is no longer on this machine."),
    }
    match in_run {
        Some(Some((uid, mode))) => said.push_str(&format!(
            " A run started now sees it owned by {}, mode {:o}.",
            owner(uid),
            mode & 0o7777
        )),
        Some(None) => said.push_str(" A run started now could not look at it."),
        None => {}
    }
    let fix = match machine {
        Some((_, mode)) if mode & 0o022 != 0 => format!(
            "Its group or others may write it, so ssh refuses it outside a run too: take that \
             right away (`chmod go-w {file}`, with sudo when root owns it)."
        ),
        Some((uid, _)) if !accepted((uid, 0)) => format!(
            "It belongs to neither root nor you, so ssh refuses it outside a run too: give it to \
             root (`sudo chown root {file}`) or to you."
        ),
        _ if in_run.is_none() => String::new(),
        _ if failed.is_some() => format!(
            "The last run started without the copies of root's ssh files Flottille gives it: {}. \
             Run the command again; `flottille doctor` says it until a run gets them.",
            failed.unwrap_or_default()
        ),
        _ if gap.is_some() => format!("{}.", gap.unwrap_or_default()),
        _ if in_run.flatten().is_some_and(accepted) => "A run gets its copy of it now: it was \
             most likely replaced while this run went on (a system update writes such files \
             anew). Run the command again."
            .to_owned(),
        _ => "Inside a run, a file root owns is seen as nobody's, so Flottille gives each run its \
             own copy of every root-owned file that /etc/ssh/ssh_config and ~/.ssh/config \
             include, and this one was not given: include it from one of them (or copy it into \
             ~/.ssh and include the copy). If they include it already, Flottille missed it: \
             report this line with what `flottille doctor` says."
            .to_owned(),
    };
    if !fix.is_empty() {
        said.push(' ');
        said.push_str(&fix);
    }
    said
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::CString;

    #[test]
    fn the_file_ssh_refused_is_read_from_its_words() {
        let output = "Bad owner or permissions on /etc/ssh/ssh_config.d/50-a.conf\r\n\
                      fatal: Could not read from remote repository.\n";

        assert_eq!(
            refused(output),
            Some(PathBuf::from("/etc/ssh/ssh_config.d/50-a.conf"))
        );
        assert_eq!(
            refused("fatal: Could not read from remote repository.\n"),
            None
        );
    }

    #[test]
    fn the_first_refusal_naming_an_absolute_path_is_the_one_read() {
        let output = "Bad owner or permissions on relative.conf\n\
                      Bad owner or permissions on /etc/ssh/ssh_config.d/50-a.conf\n";

        assert_eq!(
            refused(output),
            Some(PathBuf::from("/etc/ssh/ssh_config.d/50-a.conf"))
        );
    }

    #[test]
    fn only_a_file_ssh_can_refuse_here_is_looked_at() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let account = root.join("home");
        let included = root.join("included.conf");
        let elsewhere = root.join("elsewhere.conf");
        let runtime = root.join("runtime");
        file(&account.join(".ssh/config"), "", 0o600);
        file(&included, "", 0o644);
        file(&elsewhere, "", 0o644);
        file(&runtime.join("secret"), "", 0o600);
        std::os::unix::fs::symlink(runtime.join("secret"), account.join(".ssh/linked")).unwrap();
        let hidden = [runtime.clone()];
        let found = [included.clone()];
        let looked = |path: &Path| refusable(path, Some(&account), &hidden, &found);

        assert!(looked(&account.join(".ssh/config")));
        assert!(looked(&included));
        assert!(!looked(&elsewhere), "a file ssh does not read");
        assert!(!looked(&runtime.join("secret")), "a runtime folder");
        assert!(
            !looked(&account.join(".ssh/linked")),
            "a link into a runtime folder"
        );
        assert!(
            !looked(&account.join(".ssh/../../elsewhere.conf")),
            "a way out of ~/.ssh"
        );
        assert!(!looked(&account.join(".ssh/gone.conf")), "no file there");
    }

    #[test]
    fn a_root_owned_file_a_run_sees_as_nobody_s_is_said_with_what_to_do() {
        let file = Path::new("/etc/ssh/ssh_config.d/50-a.conf");

        let said = said_of(
            file,
            Some((0, 0o100644)),
            Some(Some((65534, 0o644))),
            None,
            None,
        );

        assert!(said.contains("/etc/ssh/ssh_config.d/50-a.conf"), "{said}");
        assert!(
            said.contains("On this machine it is owned by root, mode 644"),
            "{said}"
        );
        assert!(
            said.contains("sees it owned by nobody (uid 65534"),
            "{said}"
        );
        assert!(said.contains("include it from one of them"), "{said}");
    }

    #[test]
    fn a_file_replaced_while_the_run_went_on_is_said_so() {
        let file = Path::new("/etc/ssh/ssh_config.d/50-a.conf");

        let said = said_of(
            file,
            Some((0, 0o100644)),
            Some(Some((me(), 0o644))),
            None,
            None,
        );

        assert!(said.contains("replaced while this run went on"), "{said}");
        assert!(said.contains("Run the command again"), "{said}");
    }

    #[test]
    fn copies_that_failed_are_said_before_the_rest() {
        let file = Path::new("/etc/ssh/ssh_config.d/50-a.conf");
        let failed = "the ssh settings of a command could not be copied (EIO)".to_owned();

        let said = said_of(
            file,
            Some((0, 0o100644)),
            Some(Some((65534, 0o644))),
            Some(failed),
            Some("a gap".into()),
        );

        assert!(said.contains("could not be copied (EIO)"), "{said}");
        assert!(!said.contains("a gap"), "{said}");
    }

    #[test]
    fn a_file_others_may_write_is_said_as_refused_outside_a_run_too() {
        let file = Path::new("/home/someone/.ssh/extra.conf");

        let said = said_of(file, Some((me(), 0o100664)), None, None, None);

        assert!(said.contains("mode 664"), "{said}");
        assert!(
            said.contains("chmod go-w /home/someone/.ssh/extra.conf"),
            "{said}"
        );
    }

    #[test]
    fn what_ssh_includes_is_followed_as_it_reads_it() {
        let dir = tempfile::tempdir().unwrap();
        let etc = dir.path().canonicalize().unwrap().join("etc");
        let account = dir.path().canonicalize().unwrap().join("home");
        file(
            &etc.join("ssh_config"),
            "Host *\n  include conf.d/*.conf\nInclude=~/mine \"~other\" $X/y\n",
            0o644,
        );
        file(&etc.join("conf.d/10-a.conf"), "Include deeper\n", 0o644);
        file(&etc.join("conf.d/20-b.txt"), "", 0o644);
        file(&etc.join("deeper"), "", 0o644);
        file(&account.join("mine"), "", 0o644);

        let copies = copies_of(&etc.join("ssh_config"), Some(&account), me());

        // `ssh` refuses a `~` in the machine's configuration (a "bad include path", and the
        // configuration with it): the user's home is never read from there.
        assert_eq!(
            given(&copies),
            vec![etc.join("conf.d/10-a.conf"), etc.join("deeper")]
        );
    }

    #[test]
    fn a_link_on_the_way_to_an_included_file_is_not_followed() {
        // A folder on the real path found, swapped for a link before the file is opened: what
        // is opened is no longer what was judged.
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        file(&root.join("real/x.conf"), "", 0o644);
        std::os::unix::fs::symlink(root.join("real"), root.join("linked")).unwrap();

        assert!(read(&root.join("real/x.conf")).is_some());
        assert!(read(&root.join("linked/x.conf")).is_none());
    }

    #[test]
    fn a_wildcard_under_a_linked_folder_is_expanded_as_ssh_expands_it() {
        // `glob(3)`, which `ssh` expands an `Include` with, goes through a link to a folder.
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let etc = root.join("etc");
        file(&etc.join("ssh_config"), "Include conf.d/*.conf\n", 0o644);
        file(&root.join("usr/conf.d/10-a.conf"), "", 0o644);
        std::os::unix::fs::symlink(root.join("usr/conf.d"), etc.join("conf.d")).unwrap();

        let copies = copies_of(&etc.join("ssh_config"), None, me());

        assert_eq!(given(&copies), vec![root.join("usr/conf.d/10-a.conf")]);
    }

    #[test]
    fn the_user_s_config_is_given_when_root_owns_it() {
        // `ssh` reads `~/.ssh/config` only when it is the user's or root's, as it does an include.
        let dir = tempfile::tempdir().unwrap();
        let account = dir.path().canonicalize().unwrap();
        file(&account.join(".ssh/config"), "", 0o644);

        let copies = copies_of(&account.join("no-system"), Some(&account), me());

        assert_eq!(given(&copies), vec![account.join(".ssh/config")]);
    }

    #[test]
    fn copies_past_the_limits_are_said() {
        let dir = tempfile::tempdir().unwrap();
        let etc = dir.path().canonicalize().unwrap();
        file(&etc.join("ssh_config"), "Include conf.d/*\n", 0o644);
        for n in 0..=COPIES_MAX {
            file(&etc.join(format!("conf.d/{n:03}.conf")), "", 0o644);
        }
        let big = etc.join("conf.d/big.conf");
        file(&big, &"#".repeat(CONFIG_MAX as usize + 1), 0o644);

        let gaps = gaps_of(&etc.join("ssh_config"), None, me());

        assert!(gaps.iter().any(|gap| gap.contains("64 files")), "{gaps:?}");
        assert!(
            gaps.iter()
                .any(|gap| gap.contains(&big.display().to_string()) && gap.contains("1 MB")),
            "{gaps:?}"
        );
    }

    #[test]
    fn a_root_owned_file_included_from_outside_ssh_is_said() {
        // Not followed, so that no run steers the daemon's walk: said instead.
        let dir = tempfile::tempdir().unwrap();
        let account = dir.path().canonicalize().unwrap();
        file(
            &account.join(".ssh/config"),
            "Include ~/.config/ssh/*\n",
            0o600,
        );
        let outside = account.join(".config/ssh/outside.conf");
        file(&outside, "", 0o644);

        let gaps = gaps_of(&account.join("no-system"), Some(&account), me());

        assert!(
            gaps.iter()
                .any(|gap| gap.contains(&outside.display().to_string())),
            "{gaps:?}"
        );
    }

    #[test]
    fn an_include_of_itself_ends() {
        let dir = tempfile::tempdir().unwrap();
        let config = dir.path().canonicalize().unwrap().join("config");
        file(&config, "Include config\n", 0o644);

        let copies = copies_of(&config, None, me());

        assert_eq!(given(&copies), vec![config]);
    }

    /// A file of `text` at `path`, of `mode`.
    fn file(path: &Path, text: &str, mode: u32) {
        use std::os::unix::fs::PermissionsExt;
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)).unwrap();
    }

    fn me() -> u32 {
        // SAFETY: getuid cannot fail.
        unsafe { libc::getuid() }
    }

    fn given(copies: &[Copied]) -> Vec<PathBuf> {
        copies.iter().map(|copied| copied.path.clone()).collect()
    }

    #[test]
    fn a_file_ssh_refuses_for_its_mode_is_not_given() {
        // `ssh` refuses an included file that its group or others may write, root's or not: a copy
        // of the user's own, 0644, would make it one ssh reads.
        let dir = tempfile::tempdir().unwrap();
        let etc = dir.path().canonicalize().unwrap().join("etc");
        file(
            &etc.join("ssh_config"),
            "Include kept.conf group.conf others.conf\n",
            0o644,
        );
        file(&etc.join("kept.conf"), "", 0o644);
        file(&etc.join("group.conf"), "", 0o664);
        file(&etc.join("others.conf"), "", 0o646);

        let copies = copies_of(&etc.join("ssh_config"), None, me());

        assert_eq!(given(&copies), vec![etc.join("kept.conf")]);
    }

    #[test]
    fn an_include_of_the_user_s_outside_ssh_is_not_followed() {
        // What a run can write steers no walk of the daemon's: outside `~/.ssh`, by a path or a
        // link, the user's configuration includes nothing here.
        let dir = tempfile::tempdir().unwrap();
        let account = dir.path().canonicalize().unwrap();
        let ssh = account.join(".ssh");
        file(
            &ssh.join("config"),
            "Include ~/.config/ssh/* inside.conf linked.conf\n",
            0o644,
        );
        file(&ssh.join("inside.conf"), "", 0o644);
        file(&account.join(".config/ssh/outside.conf"), "", 0o644);
        file(&account.join("dots/linked.conf"), "", 0o644);
        std::os::unix::fs::symlink(account.join("dots/linked.conf"), ssh.join("linked.conf"))
            .unwrap();

        let copies = copies_of(&account.join("no-system"), Some(&account), me());

        assert_eq!(
            given(&copies),
            vec![ssh.join("config"), ssh.join("inside.conf")]
        );
    }

    #[test]
    fn a_fifo_include_does_not_block_the_walk() {
        let dir = tempfile::tempdir().unwrap();
        let etc = dir.path().canonicalize().unwrap();
        file(&etc.join("ssh_config"), "Include fifo\n", 0o644);
        let fifo = CString::new(etc.join("fifo").as_os_str().as_encoded_bytes()).unwrap();
        // SAFETY: a C string alive for the call.
        assert_eq!(unsafe { libc::mkfifo(fifo.as_ptr(), 0o644) }, 0);
        let (done, walked) = std::sync::mpsc::channel();
        let system = etc.join("ssh_config");
        std::thread::spawn(move || done.send(copies_of(&system, None, me())));

        let copies = walked
            .recv_timeout(std::time::Duration::from_secs(10))
            .expect("the walk blocked on a FIFO");

        assert!(copies.is_empty());
    }

    #[test]
    fn a_run_s_planted_links_never_slow_a_confined_start() {
        // A folder a run can write, with many links back to itself under an outside include:
        // the paths a glob names grow with each wildcard. The start's walk looks at none of
        // them; doctor's looks at a bounded number.
        let dir = tempfile::tempdir().unwrap();
        let account = dir.path().canonicalize().unwrap();
        file(
            &account.join(".ssh/config"),
            "Include ~/work/*/*/*/ssh/*.conf\n",
            0o600,
        );
        file(&account.join("work/ssh/x.conf"), "", 0o644);
        for n in 0..40 {
            std::os::unix::fs::symlink(
                account.join("work"),
                account.join("work").join(format!("p{n}")),
            )
            .unwrap();
        }
        let started = std::time::Instant::now();

        let confined = walk(&account.join("no-system"), Some(&account), me(), false);
        let doctor = walk(&account.join("no-system"), Some(&account), me(), true);

        assert_eq!(
            confined.examined, 0,
            "a confined start looked outside ~/.ssh"
        );
        assert!(doctor.examined <= GLOB_MAX, "{}", doctor.examined);
        assert!(started.elapsed() < std::time::Duration::from_secs(5));
    }

    // What a confined run's `ssh` is given, which Linux alone has (`confine.rs`).
    #[cfg(target_os = "linux")]
    #[test]
    fn doctor_names_no_file_a_run_linked_into_an_outside_include() {
        let dir = tempfile::tempdir().unwrap();
        let account = dir.path().canonicalize().unwrap();
        file(
            &account.join(".ssh/config"),
            "Include ~/work/*.conf ~/work/*/in.conf ~/work/extra\n",
            0o600,
        );
        file(&account.join("work/real.conf"), "", 0o644);
        let target = account.join("elsewhere/target.txt");
        file(&target, "", 0o644);
        file(&account.join("elsewhere/in.conf"), "", 0o644);
        let work = account.join("work");
        std::os::unix::fs::symlink(&target, work.join("evil.conf")).unwrap();
        std::os::unix::fs::symlink(&target, work.join("extra")).unwrap();
        std::os::unix::fs::symlink(account.join("elsewhere"), work.join("folder")).unwrap();

        let gaps = gaps_of(&account.join("no-system"), Some(&account), me());

        let said = gaps.join("\n");
        assert!(said.contains("work/real.conf"), "{gaps:?}");
        for planted in ["target.txt", "evil.conf", "extra", "folder", "in.conf"] {
            assert!(!said.contains(planted), "{planted} named: {gaps:?}");
        }
    }

    #[test]
    fn doctor_follows_no_link_before_the_wildcard_of_an_outside_include() {
        let dir = tempfile::tempdir().unwrap();
        let account = dir.path().canonicalize().unwrap();
        file(
            &account.join(".ssh/config"),
            "Include ~/work/*.conf ~/deeper/work/*.conf\n",
            0o600,
        );
        // A run replaced `~/work`, and a folder above `~/deeper/work`, with links to a folder of
        // files the owner owns.
        let elsewhere = account.join("elsewhere");
        file(&elsewhere.join("named.conf"), "", 0o644);
        file(&elsewhere.join("work/deeper.conf"), "", 0o644);
        std::os::unix::fs::symlink(&elsewhere, account.join("work")).unwrap();
        std::os::unix::fs::symlink(&elsewhere, account.join("deeper")).unwrap();

        let gaps = gaps_of(&account.join("no-system"), Some(&account), me());

        assert!(gaps.is_empty(), "{gaps:?}");
    }

    #[test]
    fn a_glob_past_its_budget_is_cut_and_said() {
        let dir = tempfile::tempdir().unwrap();
        let etc = dir.path().canonicalize().unwrap();
        file(&etc.join("ssh_config"), "Include d/*\n", 0o644);
        std::fs::create_dir_all(etc.join("d")).unwrap();
        for n in 0..GLOB_MAX + 10 {
            std::fs::write(etc.join(format!("d/{n:05}")), "").unwrap();
        }

        let walked = walk(&etc.join("ssh_config"), None, me(), false);

        assert!(walked.examined <= GLOB_MAX, "{}", walked.examined);
        assert!(
            walked.gaps.iter().any(|gap| gap.contains("1024 paths")),
            "{:?}",
            walked.gaps
        );
    }

    // What a confined run's `ssh` is given, which Linux alone has (`confine.rs`).
    #[cfg(target_os = "linux")]
    #[test]
    fn files_past_the_limit_are_said_only_when_the_owner_has_one() {
        let dir = tempfile::tempdir().unwrap();
        let etc = dir.path().canonicalize().unwrap();
        let include: String = (0..FILES_MAX + 20)
            .map(|n| format!("Include f{n:03}\n"))
            .collect();
        file(&etc.join("ssh_config"), &include, 0o644);
        for n in 0..FILES_MAX + 20 {
            file(&etc.join(format!("f{n:03}")), "", 0o644);
        }

        let mine = gaps_of(&etc.join("ssh_config"), None, me());
        let nobody_s = walk(&etc.join("ssh_config"), None, u32::MAX, true).gaps;

        assert!(mine.iter().any(|gap| gap.contains("256 files")), "{mine:?}");
        assert!(
            !nobody_s.iter().any(|gap| gap.contains("256 files")),
            "{nobody_s:?}"
        );
    }
}
