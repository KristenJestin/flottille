//! The confinement of macOS (`docs/vault.md`, "The sandbox of macOS"): the system's own sandbox, by
//! rules written for each command from the very lists `linux.rs` takes. Files are open but for the
//! paths named; the system's services are closed but for the few of [`SERVICES`], since a service
//! does for a command what the command may not do itself.
//!
//! The rules are given to the system by the library `sandbox-exec` itself calls: read before the
//! command is started, then applied in the child, before its program. What `sandbox-exec` would
//! change is so unchanged: the command keeps its session, its streams, its environment (macOS takes
//! some variables from what `sandbox-exec` starts) and the error of a program that is not there.
//!
//! Apple calls that sandbox deprecated, and documents its rules nowhere: nothing here is believed
//! but what [`check`] sees at each start of the daemon.
//!
//! Where it differs from Linux:
//! - a rule holds a path, not a file: another name the file had before (a hard link) reads it.
//!   Every folder on the way to a path named is kept in place, or its rule would hold nothing;
//! - there is no emptied folder: a hidden one is refused, and says so (`EPERM`);
//! - nothing keeps the environment of the user's other programs from being read, whatever the rule;
//! - what macOS alone has is kept out besides: the Keychain's files, the user's preferences and
//!   their launch agents, the sockets `launchd` makes.

use std::collections::BTreeSet;
use std::ffi::{CStr, CString, c_char, c_int, c_void};
use std::io;
use std::os::unix::ffi::OsStrExt as _;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::{Mutex, OnceLock, PoisonError};
use std::time::{Duration, Instant};

use tokio::process::Command;

use super::{CANNOT, CANNOT_CONNECT, CANNOT_GIT, CANNOT_READ};
use crate::display::Folder;

/// The services of the system a confined command may ask, each with what fails without it. Any
/// other is refused, one a later macOS brings too: the Keychain, the clipboard, the screen,
/// `launchd`, the programs that open or drive another.
const SERVICES: [&str; 14] = [
    // The names of the users and groups: `git` and `ssh` ask who runs them.
    "com.apple.system.opendirectoryd.libinfo",
    // The groups a user is in: opening a file by its access list.
    "com.apple.system.opendirectoryd.membership",
    // What changed since (the network, the time zone): the resolver of names listens to it.
    "com.apple.system.notification_center",
    // Writing to the system's log, which every program does. Reading it is another service.
    "com.apple.system.logger",
    "com.apple.logd",
    // Whether a certificate is trusted: every HTTPS of a program that uses the system's.
    "com.apple.trustd",
    "com.apple.trustd.agent",
    "com.apple.TrustEvaluationAgent",
    // The proxies and the servers of names.
    "com.apple.SystemConfiguration.configd",
    "com.apple.SystemConfiguration.DNSConfiguration",
    // The user's temporary and cache folders.
    "com.apple.bsd.dirhelper",
    // Files that change: Node, Cargo and every server that reloads. It says no hidden name.
    "com.apple.FSEvents",
    // Reading preferences; writing them is refused below.
    "com.apple.cfprefsd.daemon",
    "com.apple.cfprefsd.agent",
];

/// What every confined command is refused, whatever its paths.
const FIXED: &str = r##"(version 1)
(allow default)
(deny mach-lookup)
(deny mach-register)
(deny mach-priv-task-port)
(deny appleevent-send)
(deny lsopen)
(deny job-creation)
(deny user-preference-write)
(deny file-mount)
(deny file-unmount)
(deny fs-snapshot*)
(deny nvram*)
(deny system-automount)
(deny distributed-notification-post)
(deny authorization-right-obtain)
(deny process-info* (target others))
(deny signal)
(allow signal (target self) (target children) (target pgrp) (target same-sandbox))
; Two calls that change a file opened to be read.
(deny system-fcntl (fcntl-command 80 110))
; A project's own tests in Chromium: its processes find one another by these names. Never those of
; the Chrome the user browses with.
(allow mach-register mach-lookup (global-name-regex #"^(org\.chromium\.Chromium|com\.google\.chrome\.for\.testing)\.MachPortRendezvousServer\.[0-9]+$"))
; The sockets launchd makes for the session, the SSH agent's and X11's: under one folder or the
; other by the version of macOS.
(deny network-outbound (regex #"^/private/(tmp|var/run)/com\.apple\.launchd\."))
(deny network-outbound (subpath "/private/tmp/.X11-unix"))
"##;

/// The rules of one command: their text, and the paths they name, given beside it (`(param "P0")`)
/// so that no character of a path is ever read as a rule.
struct Rules {
    text: String,
    paths: Vec<PathBuf>,
}

/// What the rules of a command are made of, each path real.
#[derive(Default)]
struct Lists {
    /// Neither read, written, connected to nor listed.
    hidden: Vec<PathBuf>,
    read_only: Vec<PathBuf>,
    /// The sockets no command connects to, wherever they are.
    sockets: Vec<PathBuf>,
    /// Folders of the hidden ones given back, but to be moved or linked out of.
    given: Vec<PathBuf>,
    /// The same, to be read alone.
    given_to_read: Vec<PathBuf>,
    /// Folders neither renamed, removed nor replaced, besides those on the way to the paths above.
    pinned: Vec<PathBuf>,
    /// The sockets connected to all the same: the SSH agent's, lent to a fetch.
    lent: Vec<PathBuf>,
}

impl Rules {
    /// `rule` over each of `paths`; none at all without a path, since a rule that names nothing
    /// holds for everything.
    fn add(&mut self, rule: &str, filter: &str, paths: &[PathBuf]) {
        if paths.is_empty() {
            return;
        }
        self.text.push_str(&format!("({rule}"));
        for path in paths {
            let at = self.paths.iter().position(|known| known == path);
            let at = at.unwrap_or_else(|| {
                self.paths.push(path.clone());
                self.paths.len() - 1
            });
            self.text
                .push_str(&format!(" ({filter} (param \"P{at}\"))"));
        }
        self.text.push_str(")\n");
    }

    fn of(lists: &Lists) -> Rules {
        let mut rules = Rules {
            text: FIXED.to_owned(),
            paths: Vec::new(),
        };
        rules.text.push_str("(allow mach-lookup");
        for service in SERVICES {
            rules
                .text
                .push_str(&format!(" (global-name \"{service}\")"));
        }
        rules.text.push_str(")\n");
        // The last rule that names an operation wins: what is given back comes after.
        rules.add("deny file-read* file-write*", "subpath", &lists.hidden);
        rules.add(
            "deny network-outbound network-bind",
            "subpath",
            &lists.hidden,
        );
        rules.add(
            "deny network-outbound network-bind",
            "literal",
            &lists.sockets,
        );
        rules.add("deny file-write*", "subpath", &lists.read_only);
        rules.add(
            "allow file-read* file-write* network-outbound network-bind",
            "subpath",
            &lists.given,
        );
        rules.add("allow file-read*", "subpath", &lists.given_to_read);
        rules.add("allow network-outbound", "literal", &lists.lent);
        // Another name of a file would be under no rule.
        rules.add("deny file-link", "subpath", &lists.hidden);
        rules.add("deny file-link", "subpath", &lists.read_only);
        rules.add("deny file-link", "literal", &lists.sockets);
        // And so would the file itself, moved with a folder on the way to it.
        let ways = [&lists.hidden, &lists.read_only, &lists.sockets];
        let kept: BTreeSet<PathBuf> = ways
            .into_iter()
            .flatten()
            .flat_map(|path| crate::pushed::on_the_way(path))
            .chain(lists.sockets.iter().cloned())
            .chain(lists.given.iter().cloned())
            .chain(lists.pinned.iter().cloned())
            .collect();
        rules.add(
            "deny file-write-unlink",
            "literal",
            &kept.into_iter().collect::<Vec<_>>(),
        );
        rules
    }
}

/// What every command is kept from now, `open` given back to it and the user's SSH agent `lent`.
fn lists(open: &[&Folder], lent: bool) -> Lists {
    let mut lists = Lists {
        hidden: runtime_folders(),
        read_only: crate::pushed::read_only(),
        sockets: crate::ssh_agent::socket()
            .map(Path::to_owned)
            .into_iter()
            .collect(),
        given: open
            .iter()
            .filter_map(|folder| folder.path().canonicalize().ok())
            .collect(),
        given_to_read: crate::pushed::copies().into_iter().collect(),
        pinned: crate::pushed::pinned(),
        lent: Vec::new(),
    };
    lists.hidden.extend(
        crate::browsers::base()
            .filter(|base| base.is_dir())
            .map(Path::to_owned),
    );
    // Before what a push reads is found, at the daemon's start, its own git runs already.
    let home = crate::pushed::account()
        .map(Path::to_owned)
        .or_else(|| PathBuf::from(std::env::var_os("HOME")?).canonicalize().ok());
    if let Some(home) = home {
        let library = home.join("Library");
        lists.hidden.push(library.join("Keychains"));
        // What `launchd` starts at the next login, confined by nothing, and what the user's
        // programs do.
        lists.read_only.push(library.join("LaunchAgents"));
        lists.read_only.push(library.join("Preferences"));
    }
    if lent {
        lists.lent.clone_from(&lists.sockets);
    }
    lists
}

type NewParams = unsafe extern "C" fn() -> *mut c_void;
type SetParam = unsafe extern "C" fn(*mut c_void, *const c_char, *const c_char) -> c_int;
type Compile = unsafe extern "C" fn(*const c_char, *mut c_void, *mut *mut c_char) -> *mut c_void;
type Apply = unsafe extern "C" fn(*mut c_void) -> c_int;
type Free = unsafe extern "C" fn(*mut c_void);

/// The functions of the system's sandbox, looked for when they are first needed: a macOS that has
/// them no more refuses what must be confined, and runs the rest.
struct Library {
    new_params: NewParams,
    set_param: SetParam,
    free_params: Free,
    compile: Compile,
    apply: Apply,
    free: Free,
}

/// The variable that plays a sandbox that is gone (`missing`) or holds nothing (`nothing`), read by
/// a test build only.
const BROKEN: &str = "FLOTTILLE_TEST_SANDBOX_BROKEN";

fn broken(how: &str) -> bool {
    cfg!(debug_assertions) && std::env::var_os(BROKEN).is_some_and(|broken| broken == how)
}

fn library() -> Option<&'static Library> {
    static LIBRARY: OnceLock<Option<Library>> = OnceLock::new();
    LIBRARY
        .get_or_init(|| {
            let path = match broken("missing") {
                true => c"/usr/lib/flottille-no-sandbox.dylib",
                false => c"/usr/lib/libsandbox.1.dylib",
            };
            // SAFETY: a C string; the library is the system's own, and is never closed.
            let library = unsafe { libc::dlopen(path.as_ptr(), libc::RTLD_LAZY) };
            if library.is_null() {
                return None;
            }
            let found = |name: &CStr| {
                // SAFETY: the library just opened, and a C string.
                let found = unsafe { libc::dlsym(library, name.as_ptr()) };
                (!found.is_null()).then_some(found)
            };
            // SAFETY: each function has this signature in every version that has it (Chromium
            // calls them by it), and a pointer to one is as large as a pointer.
            unsafe {
                Some(Library {
                    new_params: std::mem::transmute::<*mut c_void, NewParams>(found(
                        c"sandbox_create_params",
                    )?),
                    set_param: std::mem::transmute::<*mut c_void, SetParam>(found(
                        c"sandbox_set_param",
                    )?),
                    free_params: std::mem::transmute::<*mut c_void, Free>(found(
                        c"sandbox_free_params",
                    )?),
                    compile: std::mem::transmute::<*mut c_void, Compile>(found(
                        c"sandbox_compile_string",
                    )?),
                    apply: std::mem::transmute::<*mut c_void, Apply>(found(c"sandbox_apply")?),
                    free: std::mem::transmute::<*mut c_void, Free>(found(c"sandbox_free_profile")?),
                })
            }
        })
        .as_ref()
}

/// Rules the system read, ready for a child to be bound to.
struct Compiled {
    library: &'static Library,
    rules: *mut c_void,
}

// SAFETY: the rules are memory of their own, which nothing writes once they are read.
unsafe impl Send for Compiled {}
// SAFETY: the same.
unsafe impl Sync for Compiled {}

impl Drop for Compiled {
    fn drop(&mut self) {
        // SAFETY: made by the same library, and freed once.
        unsafe { (self.library.free)(self.rules) };
    }
}

impl Compiled {
    fn of(rules: &Rules) -> io::Result<Compiled> {
        // One at a time: nothing says that two threads may have their rules read at once.
        static READING: Mutex<()> = Mutex::new(());
        let _reading = READING.lock().unwrap_or_else(PoisonError::into_inner);
        let library = library().ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::Unsupported,
                "this macOS has no sandbox any more",
            )
        })?;
        let text = CString::new(rules.text.as_str())?;
        let named = rules
            .paths
            .iter()
            .enumerate()
            .map(|(at, path)| {
                let name = CString::new(format!("P{at}"))?;
                Ok((name, CString::new(path.as_os_str().as_bytes())?))
            })
            .collect::<io::Result<Vec<_>>>()?;
        let mut why: *mut c_char = std::ptr::null_mut();
        // SAFETY: C strings that outlive the calls, and parameters made and freed here.
        let read = unsafe {
            let params = (library.new_params)();
            if params.is_null() {
                return Err(io::Error::other("the sandbox gave no room for its paths"));
            }
            let set = named
                .iter()
                .all(|(name, path)| (library.set_param)(params, name.as_ptr(), path.as_ptr()) == 0);
            let read = match set {
                true => (library.compile)(text.as_ptr(), params, &mut why),
                false => std::ptr::null_mut(),
            };
            (library.free_params)(params);
            read
        };
        if read.is_null() {
            let why = match why.is_null() {
                true => "it says nothing of why".to_owned(),
                // SAFETY: the C string the call left. Never freed: a rule refused refuses them all.
                false => unsafe { CStr::from_ptr(why) }
                    .to_string_lossy()
                    .into_owned(),
            };
            return Err(io::Error::other(format!(
                "this macOS does not take the rules of Flottille's sandbox: {}",
                why.trim()
            )));
        }
        Ok(Compiled {
            library,
            rules: read,
        })
    }

    /// Binds this process, a child about to run its program, and all it will start, for good.
    fn apply(&self) -> io::Result<()> {
        // SAFETY: rules the library read, alive for the call.
        match unsafe { (self.library.apply)(self.rules) } {
            0 => Ok(()),
            _ => Err(io::Error::last_os_error()),
        }
    }
}

/// `command` bound to `rules` before it runs its program, or not started at all.
fn bound<'a>(command: &'a mut Command, rules: &Rules) -> io::Result<&'a mut Command> {
    let compiled = Compiled::of(rules)?;
    let nothing = broken("nothing");
    // SAFETY: the child only makes the call that binds it, on rules read before the fork.
    Ok(unsafe {
        command.pre_exec(move || match nothing {
            true => Ok(()),
            false => compiled.apply(),
        })
    })
}

fn confine<'a>(
    command: &'a mut Command,
    open: &[&Folder],
    lent: bool,
) -> io::Result<&'a mut Command> {
    if let Some(why) = cannot() {
        return refused(why);
    }
    bound(command, &Rules::of(&lists(open, lent)))
}

/// How long each command of the check may take: a hundredth of it is usual.
const CHECK_LIMIT: Duration = Duration::from_secs(10);

/// Why nothing is confined here, if nothing is: what the check at the daemon's start saw, once for
/// its life. A small command bound to the rules of every other must read one file, and be refused
/// another and a service, the Keychain's.
fn check() -> Option<&'static str> {
    static SEEN: OnceLock<Option<String>> = OnceLock::new();
    SEEN.get_or_init(|| {
        let why = checked().err()?;
        Some(format!(
            "the sandbox of macOS failed its check at the start, so nothing is confined: {why}"
        ))
    })
    .as_deref()
}

fn checked() -> Result<(), String> {
    let folder = tempfile::tempdir().map_err(|error| error.to_string())?;
    let folder = folder.path().canonicalize().map_err(|e| e.to_string())?;
    let (open, hidden) = (folder.join("open"), folder.join("hidden"));
    std::fs::create_dir(&hidden).map_err(|error| error.to_string())?;
    let kept = hidden.join("kept");
    for file in [&open, &kept] {
        std::fs::write(file, "read").map_err(|error| error.to_string())?;
    }
    let mut lists = lists(&[], false);
    lists.hidden.push(hidden);
    let rules = Rules::of(&lists);
    let says = |program: &str, word: &Path| -> Result<(bool, Vec<u8>), String> {
        let mut command = Command::new(program);
        command
            .arg(word)
            .current_dir("/")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        bound(&mut command, &rules).map_err(|error| error.to_string())?;
        let mut child = crate::children::spawn_std(&mut command.into_std())
            .map_err(|error| format!("{program} did not start in it: {error}"))?;
        let deadline = Instant::now() + CHECK_LIMIT;
        while child.try_wait().map_err(|e| e.to_string())?.is_none() {
            if Instant::now() > deadline {
                let _ = child.kill();
                let _ = child.wait();
                return Err(format!("{program} did not end in it"));
            }
            std::thread::sleep(Duration::from_millis(2));
        }
        // A few words, which the pipe held.
        let output = child.wait_with_output().map_err(|e| e.to_string())?;
        Ok((output.status.success(), output.stdout))
    };
    if says("/bin/cat", &open)? != (true, b"read".to_vec()) {
        return Err("a command could not read a file it may".into());
    }
    let (read, said) = says("/bin/cat", &kept)?;
    if read || !said.is_empty() {
        return Err("a command read a file it is kept from".into());
    }
    if says("/usr/bin/security", Path::new("list-keychains"))?.0 {
        return Err("a command reached a service it is kept from (the Keychain's)".into());
    }
    Ok(())
}

/// Why no command is confined here, if none is ([`check`]).
pub fn cannot() -> Option<&'static str> {
    check().map(|_| CANNOT)
}

fn refused<T>(why: &'static str) -> io::Result<T> {
    Err(io::Error::new(io::ErrorKind::Unsupported, why))
}

/// `command` kept from what no command of Flottille's may reach.
pub fn confined(command: &mut Command) -> io::Result<&mut Command> {
    confine(command, &[], false)
}

/// [`confined`], the display folder `open` left within its reach.
pub fn confined_but<'a>(
    command: &'a mut Command,
    open: Option<&Folder>,
) -> io::Result<&'a mut Command> {
    confine(command, open.as_slice(), false)
}

/// The program of a connection: refused still ([`super::cannot_connect`]).
pub fn confined_given<'a>(_: &'a mut Command, _: &[&Folder]) -> io::Result<&'a mut Command> {
    refused(CANNOT_CONNECT)
}

/// The same with its browser.
pub fn confined_browser<'a>(
    _: &'a mut Command,
    _: &[&Folder],
    _: &crate::browsers::Folder,
) -> io::Result<&'a mut Command> {
    refused(CANNOT_CONNECT)
}

/// [`confined`], lent the user's SSH agent: its socket alone, for the daemon's own fetch.
pub fn confined_lent(command: &mut Command) -> io::Result<&mut Command> {
    confine(command, &[], true)
}

/// Checks the sandbox at the daemon's start, before anything runs in it.
pub fn find() {
    check();
}

pub fn gap() -> Option<&'static str> {
    check()
}

/// Linux's: there is no namespace here.
pub fn private_mounts() -> bool {
    false
}

/// Linux's: there is no Landlock here.
pub fn landlock() -> i64 {
    0
}

pub fn bus_replaced() -> bool {
    false
}

pub fn whole_refused() -> Option<String> {
    None
}

pub fn copies_failed() -> Option<String> {
    None
}

/// The folder of the user's sockets, which nothing of it is told to an agent.
pub fn runtime_folders() -> Vec<PathBuf> {
    std::env::var_os("XDG_RUNTIME_DIR")
        .map(PathBuf::from)
        .into_iter()
        .chain(flottille_system::files::runtime_folder())
        .filter_map(|folder| folder.canonicalize().ok())
        .filter(|folder| folder != Path::new("/"))
        .collect()
}

/// `path` opened with `flags`, no link followed anywhere on its way.
pub fn open_unfollowed(path: &Path, flags: libc::c_int) -> Option<std::fs::File> {
    let flags = rustix::fs::OFlags::from_bits_retain(flags as _);
    crate::nofollow::open(path, flags).ok()
}

/// What stays open to every confined command here, as `flottille doctor` says it.
const WEAKER: &str = "on macOS a confined command can read the environment your other programs were \
     started with, and a hidden file by another name it already had (docs/vault.md, \"The sandbox \
     of macOS\")";

/// What `daemon.status` and `flottille doctor` say: whether the sandbox held at its check, what it
/// leaves open, and what is refused still.
pub fn sandbox() -> serde_json::Value {
    let mut warnings: Vec<String> = match check() {
        Some(why) => vec![CANNOT.into(), CANNOT_GIT.into(), why.into()],
        None => std::iter::once(WEAKER.to_owned())
            .chain(crate::pushed::ssh_unlent().map(|why| {
                format!("the user's SSH agent is lent to no fetch of Flottille's own: {why}")
            }))
            .collect(),
    };
    warnings.extend(crate::ssh_owned::last_refusal().map(|said| format!("a run's {said}")));
    warnings.extend([CANNOT_CONNECT.to_owned(), CANNOT_READ.to_owned()]);
    warnings.extend(crate::pushed::unlifted().map(|why| crate::pushed::unlifted_said(&why)));
    serde_json::json!({
        "landlock_abi": 0,
        "private_mounts": false,
        "browser_network": false,
        "ssh_lent": false,
        "warnings": warnings,
    })
}

pub fn reader(_: &mut std::process::Command, _: u64, _: u64) -> io::Result<()> {
    refused(CANNOT_READ)
}

pub fn reader_started(_: u32) {}

pub fn reader_shut_in() -> Result<(), String> {
    Err(CANNOT_READ.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_rule_with_no_path_is_not_written_and_a_path_is_never_read_as_a_rule() {
        let odd = PathBuf::from("/a \"b\") (allow default");
        let bare = Rules::of(&Lists::default());
        let rules = Rules::of(&Lists {
            hidden: vec![odd.clone()],
            ..Lists::default()
        });

        assert!(!bare.text.contains("param"), "{}", bare.text);
        assert!(!bare.text.contains("(deny file-read* file-write*)"));
        assert!(
            rules
                .text
                .contains("(deny file-read* file-write* (subpath (param \"P0\")))")
        );
        assert!(!rules.text.contains(&*odd.to_string_lossy()));
        assert_eq!(rules.paths[0], odd);
    }

    #[test]
    fn the_sandbox_of_this_macos_passes_its_check() {
        assert_eq!(checked(), Ok(()));
    }
}
