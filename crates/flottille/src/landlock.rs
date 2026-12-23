//! The user's runtime folder kept out of a run's and a connection server's reach
//! (`docs/vault.md`, "The runtime folder"): its session bus leads to the keyring, and the bus's
//! socket is at a path anyone can guess. Landlock grants only what a rule says, so the rules
//! cover every folder but the runtime ones: each entry of `/`, and of each folder on the way to
//! one of them, but that way itself. Applied in the child before it runs its program, never to
//! the daemon.
//!
//! X11's display is kept out by its abstract name, unless the program is given it (a
//! [`crate::display::Folder`] made for X11): an X11 client reads the keys typed in other windows.
//! The sixth ABI's scope keeps out every abstract socket made outside the program. Its sockets by
//! their path under `/tmp/.X11-unix` stay open to Landlock: a rule on `/tmp` would take from a
//! program what it makes there, and the private mount namespace empties the folder instead
//! (`mounts.rs`).
//!
//! The connections' browsers' profiles (`browsers.rs`) are kept out the same way: the namespace
//! empties their folder, and Landlock denies it only where there is no namespace, for the same
//! reason; the server of a connection and its login are given back their own folder.

use std::ffi::{CStr, CString};
use std::io;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};

use crate::pushed::Opened;

const CREATE_RULESET_VERSION: libc::c_uint = 1;
const RULE_PATH_BENEATH: libc::c_uint = 1;

const EXECUTE: u64 = 1 << 0;
const WRITE_FILE: u64 = 1 << 1;
const READ_FILE: u64 = 1 << 2;
const READ_DIR: u64 = 1 << 3;
const REFER: u64 = 1 << 13;
const TRUNCATE: u64 = 1 << 14;
const IOCTL_DEV: u64 = 1 << 15;
/// Connecting to a socket by its path: only from the ninth ABI on.
const RESOLVE_UNIX: u64 = 1 << 16;
/// Abstract sockets made outside the program's domain are out of its reach: from the sixth ABI.
const SCOPE_ABSTRACT_UNIX_SOCKET: u64 = 1 << 0;
/// The rights a rule on a file, not a folder, may hold.
const FILE_RIGHTS: u64 = EXECUTE | WRITE_FILE | READ_FILE | TRUNCATE | IOCTL_DEV | RESOLVE_UNIX;

#[repr(C, packed)]
struct PathBeneath {
    allowed_access: u64,
    parent_fd: i32,
}

/// The ABI of the running kernel's Landlock, 0 where it has none.
pub fn abi() -> i64 {
    // SAFETY: with a null attribute and the version flag, the call only returns a number.
    let abi = unsafe {
        libc::syscall(
            libc::SYS_landlock_create_ruleset,
            std::ptr::null::<u8>(),
            0usize,
            CREATE_RULESET_VERSION,
        )
    };
    abi.max(0)
}

/// Every right the ABI knows. The first ABI is left out: it refuses every move of a file to
/// another folder, which breaks more than it keeps out.
fn rights(abi: i64) -> u64 {
    let mut rights = (1 << 13) - 1;
    if abi >= 2 {
        rights |= REFER;
    }
    if abi >= 3 {
        rights |= TRUNCATE;
    }
    if abi >= 5 {
        rights |= IOCTL_DEV;
    }
    if abi >= 9 {
        rights |= RESOLVE_UNIX;
    }
    rights
}

/// The user's runtime folders: the daemon's `XDG_RUNTIME_DIR` and `/run/user/<uid>`.
pub(crate) fn runtime_folders() -> Vec<PathBuf> {
    // SAFETY: getuid cannot fail.
    let uid = unsafe { libc::getuid() };
    let mut folders: Vec<PathBuf> = std::env::var_os("XDG_RUNTIME_DIR")
        .map(PathBuf::from)
        .into_iter()
        .chain([PathBuf::from(format!("/run/user/{uid}"))])
        .filter_map(|folder| folder.canonicalize().ok())
        .filter(|folder| folder != Path::new("/"))
        .collect();
    folders.dedup();
    folders
}

/// The folder the accessibility bus has its socket in where the session has no runtime folder:
/// `at-spi` in the user's cache folder. A client of that bus clicks in the user's windows, on a
/// card of Flottille's included. For the private mount namespace to empty: Landlock would take
/// from the cache folder and the home the right to make an entry in them. A link is no such
/// folder: what it leads to is not emptied.
fn accessibility_folders() -> impl Iterator<Item = PathBuf> {
    let caches = [
        std::env::var_os("XDG_CACHE_HOME").map(PathBuf::from),
        std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".cache")),
    ];
    caches
        .into_iter()
        .flatten()
        .filter(|cache| cache.is_absolute())
        .map(|cache| cache.join("at-spi"))
        .filter(|folder| std::fs::symlink_metadata(folder).is_ok_and(|found| found.is_dir()))
        .filter_map(|folder| folder.canonicalize().ok())
}

/// X11's socket folder: `/tmp/.X11-unix`, or in a test build the tests' own
/// (`FLOTTILLE_X11_SOCKETS`). The one place it is named, for the private mount namespace to empty
/// (`mounts.rs`).
fn x11_folder() -> Option<PathBuf> {
    std::env::var_os("FLOTTILLE_X11_SOCKETS")
        .filter(|_| cfg!(debug_assertions))
        .map_or_else(|| PathBuf::from("/tmp/.X11-unix"), PathBuf::from)
        .canonicalize()
        .ok()
        .filter(|folder| folder != Path::new("/"))
}

/// Every path under `dir` but the `denied` folders: an entry on the way to one of them is
/// opened up in turn. A symbolic link gets no rule: what it leads to has its own place.
fn allowed(dir: &Path, denied: &[PathBuf], out: &mut Vec<CString>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(kind) = entry.file_type() else {
            continue;
        };
        if kind.is_symlink() || denied.contains(&path) {
            continue;
        }
        if kind.is_dir() && denied.iter().any(|folder| folder.starts_with(&path)) {
            allowed(&path, denied, out);
        } else if let Ok(path) = CString::new(path.as_os_str().as_bytes()) {
            out.push(path);
        }
    }
}

/// The command runs kept out of the user's runtime folders where the kernel has Landlock (its
/// second ABI or later); elsewhere it runs as before (`docs/vault.md` says the gap).
pub fn confined(command: &mut tokio::process::Command) -> &mut tokio::process::Command {
    confine(command, &[], false, None, &Opened::default())
}

/// [`confined`], `open` (the display folder the daemon made for this command alone) left within
/// its reach, but for the right to link or move a file out of it: the socket in it is not
/// linked elsewhere. A [`crate::display::Folder`] and no path: only the daemon's own folder is
/// ever an exception, never one an environment variable or a request names. The folders of the
/// repository it runs in are `opened`.
pub fn confined_but<'a>(
    command: &'a mut tokio::process::Command,
    open: Option<&crate::display::Folder>,
    opened: &Opened,
) -> &'a mut tokio::process::Command {
    confine(command, open.as_slice(), false, None, opened)
}

/// [`confined_but`], each folder of `open` left within its reach: a connection's browser gets its
/// display folder and its vault's (`display::vault`).
pub fn confined_given<'a>(
    command: &'a mut tokio::process::Command,
    open: &[&crate::display::Folder],
) -> &'a mut tokio::process::Command {
    confine(command, open, false, None, &Opened::default())
}

/// [`confined_given`], given back the folder of one connection's browser too, its profile in it,
/// which every other confined command is kept out of. A [`crate::browsers::Folder`] and no path:
/// only the daemon's own folder is ever an exception. For the connection's server and its login.
pub fn confined_browser<'a>(
    command: &'a mut tokio::process::Command,
    open: &[&crate::display::Folder],
    browser: &crate::browsers::Folder,
) -> &'a mut tokio::process::Command {
    confine(
        command,
        open,
        false,
        Some(browser.path()),
        &Opened::default(),
    )
}

/// [`confined`], the folders of the repository it writes `opened`, and `lent` the user's SSH agent
/// or not: the right to connect to the socket found at the daemon's start, and nothing else of the
/// folder it is in. Never a path a variable or a request names. For the daemon's own git, lent the
/// agent for its fetch of an SSH remote (`git::output_remote`).
pub fn confined_git<'a>(
    command: &'a mut tokio::process::Command,
    lent: bool,
    opened: &Opened,
) -> &'a mut tokio::process::Command {
    confine(command, &[], lent, None, opened)
}

fn confine<'a>(
    command: &'a mut tokio::process::Command,
    open: &[&crate::display::Folder],
    lent: bool,
    browser: Option<&Path>,
    opened: &Opened,
) -> &'a mut tokio::process::Command {
    let abi = abi();
    let mut denied = runtime_folders();
    // The copies of the user's git settings the daemon took at its start (`pushed::take`), in its
    // runtime folder: read-only, as the settings themselves are to every command it confines.
    let copies = crate::pushed::copies();
    // The browsers' profiles (`browsers.rs`), emptied in the namespace with the runtime folders.
    let browsers = crate::browsers::base().filter(|base| base.is_dir());
    // The private mount namespace first: the runtime folders and, unless it is given X11,
    // X11's socket folder emptied, with what the daemon gives the command put back.
    let given_x11 = open.iter().any(|folder| folder.x11());
    let namespace = crate::mounts::available()
        .then(|| {
            let emptied: Vec<PathBuf> = denied
                .iter()
                .cloned()
                .chain(x11_folder().filter(|_| !given_x11))
                .chain(browsers.map(Path::to_owned))
                .chain(accessibility_folders())
                .collect();
            let kept: Vec<PathBuf> = open
                .iter()
                .filter_map(|folder| folder.path().canonicalize().ok())
                .chain(browser.map(Path::to_owned))
                .chain(copies.clone())
                .chain(
                    crate::ssh_agent::socket()
                        .filter(|_| lent)
                        .map(Path::to_owned),
                )
                .collect();
            // The session bus's socket outside the emptied folders, hidden where it is.
            let masked: Vec<PathBuf> = crate::mounts::bus()
                .filter(|bus| !emptied.iter().any(|folder| bus.starts_with(folder)))
                .map(Path::to_owned)
                .into_iter()
                .collect();
            // The daemon's own folder where the command names none: one it held from before a
            // folder on its way was kept in place would still reach below it.
            let cwd = command
                .as_std()
                .get_current_dir()
                .map(Path::to_owned)
                .or_else(|| std::env::current_dir().ok());
            // The folders on the way to the browsers' kept where they are too: renamed, the
            // browsers' would be at a path no namespace empties.
            let mut pinned = crate::pushed::pinned();
            if browsers.is_some() {
                pinned.extend(crate::browsers::pinned().iter().cloned());
            }
            pinned.sort();
            pinned.dedup();
            pinned.sort_by_key(|folder| folder.components().count());
            let mut read_only = crate::pushed::read_only();
            read_only.extend(copies.clone());
            crate::mounts::plan(&emptied, &kept, &masked, cwd.as_deref())?
                .protecting(&pinned, &read_only)?
                .opening(opened.folders())?
                .giving(crate::ssh_owned::copies())
        })
        .flatten();
    // Without the namespace, Landlock denies the browsers' folder itself. Only then: Landlock
    // grants and never takes away, so the folders on the way to a denied one lose the right to
    // make or remove an entry in them, the home among them.
    let hidden = namespace.is_some();
    if let Some(mut plan) = namespace {
        // SAFETY: `Plan::enter` makes system calls alone on what the plan allocated before.
        unsafe { command.pre_exec(move || plan.enter()) };
    }
    let browsers = browsers.filter(|_| !hidden);
    denied.extend(browsers.map(Path::to_owned));
    let rights = rights(abi);
    let connecting = rights & RESOLVE_UNIX != 0;
    // The user's SSH agent's socket outside the runtime folders: denied by its own path, and each
    // folder on the way to it ruled without the right to connect, so that the command still makes
    // its own files there. One inside them is denied with them. Below the ninth ABI connecting is
    // not governed: only the run's environment, which does not name the agent, keeps it out
    // (`runs::defend`).
    let mut ways = Vec::new();
    let kept = crate::ssh_agent::socket()
        .filter(|_| connecting && !lent)
        .filter(|socket| !denied.iter().any(|folder| socket.starts_with(folder)));
    if let Some(socket) = kept {
        ways = socket
            .ancestors()
            .skip(1)
            .filter(|way| !denied.iter().any(|folder| folder.starts_with(way)))
            .filter_map(|way| CString::new(way.as_os_str().as_bytes()).ok())
            .collect();
        denied.push(socket.to_owned());
    }
    // X11's abstract sockets too, unless given, where the kernel has the scope.
    let scoped = match !given_x11 && abi >= 6 {
        true => SCOPE_ABSTRACT_UNIX_SOCKET,
        false => 0,
    };
    if abi < 2 || (denied.is_empty() && scoped == 0) {
        return command;
    }
    let mut paths = Vec::new();
    allowed(Path::new("/"), &denied, &mut paths);
    // The connection's own browser folder given back, with every right, where it is denied.
    paths.extend(
        browser
            .filter(|_| browsers.is_some())
            .and_then(|folder| CString::new(folder.as_os_str().as_bytes()).ok()),
    );
    let open: Vec<CString> = open
        .iter()
        .filter_map(|folder| CString::new(folder.path().as_os_str().as_bytes()).ok())
        .collect();
    // A rule on the lent socket itself: Landlock checks connecting from the socket's own path up,
    // so the folder it is in stays denied. One outside the runtime folders is not denied at all.
    let lent = crate::ssh_agent::socket()
        .filter(|_| connecting && lent)
        .and_then(|socket| CString::new(socket.as_os_str().as_bytes()).ok());
    let read: Vec<CString> = copies
        .and_then(|folder| CString::new(folder.as_os_str().as_bytes()).ok())
        .into_iter()
        .collect();
    // SAFETY: the closure allocates nothing and only makes system calls (open, fstat,
    // landlock_*, prctl, close), all async-signal-safe.
    unsafe {
        command.pre_exec(move || {
            restrict(rights, &paths, &open, &read, scoped, &ways, lent.as_deref())
        })
    }
}

/// In the child: every path a rule with every right, `open` one without `REFER`, `read` one to
/// read alone, the `ways` to the SSH agent's socket without the right to connect, the `lent`
/// socket with that right alone, then the child bound to them and to the `scoped` scopes.
fn restrict(
    rights: u64,
    paths: &[CString],
    open: &[CString],
    read: &[CString],
    scoped: u64,
    ways: &[CString],
    lent: Option<&CStr>,
) -> io::Result<()> {
    // The attribute's fields: the handled rights of files, of the network (none), the scopes.
    let handled = [rights, 0, scoped];
    // A kernel older than the scopes refuses a longer attribute: the rights' field alone then.
    let size = match scoped {
        0 => std::mem::size_of::<u64>(),
        _ => std::mem::size_of_val(&handled),
    };
    // SAFETY: the attribute is `u64` fields of the size given, which the kernel reads as the
    // first fields of its own, the rest zero.
    let ruleset =
        unsafe { libc::syscall(libc::SYS_landlock_create_ruleset, handled.as_ptr(), size, 0) };
    if ruleset < 0 {
        return Err(io::Error::last_os_error());
    }
    let ruleset = ruleset as libc::c_int;
    let ruled = paths
        .iter()
        .map(|path| (path.as_c_str(), rights))
        .chain(open.iter().map(|path| (path.as_c_str(), rights & !REFER)))
        .chain(
            read.iter()
                .map(|path| (path.as_c_str(), READ_FILE | READ_DIR)),
        )
        .chain(
            ways.iter()
                .map(|way| (way.as_c_str(), rights & !RESOLVE_UNIX)),
        )
        .chain(lent.map(|socket| (socket, RESOLVE_UNIX)));
    for (path, granted) in ruled {
        // SAFETY: a valid C string; O_PATH opens nothing but a handle.
        let fd = unsafe {
            libc::open(
                path.as_ptr(),
                libc::O_PATH | libc::O_NOFOLLOW | libc::O_CLOEXEC,
            )
        };
        if fd < 0 {
            continue;
        }
        // SAFETY: an all-zero stat is a valid value for fstat to fill.
        let mut stat: libc::stat = unsafe { std::mem::zeroed() };
        // SAFETY: fd is open and stat is ours.
        let is_dir = unsafe { libc::fstat(fd, &mut stat) } == 0
            && stat.st_mode & libc::S_IFMT == libc::S_IFDIR;
        let mut access = if is_dir {
            granted
        } else {
            granted & FILE_RIGHTS
        };
        loop {
            let rule = PathBeneath {
                allowed_access: access,
                parent_fd: fd,
            };
            // SAFETY: the rule is the packed attribute the kernel reads, alive for the call.
            let added = unsafe {
                libc::syscall(
                    libc::SYS_landlock_add_rule,
                    ruleset,
                    RULE_PATH_BENEATH,
                    &rule as *const PathBeneath,
                    0,
                )
            };
            // A kernel that holds connecting by path a folder's right only: the file is ruled
            // without it. Any other refusal leaves the path out, which denies it.
            if added < 0 && !is_dir && access & RESOLVE_UNIX != 0 {
                access &= !RESOLVE_UNIX;
                continue;
            }
            break;
        }
        // SAFETY: fd is ours.
        unsafe { libc::close(fd) };
    }
    // SAFETY: plain calls on numbers; no_new_privs is what lets an unprivileged process bind
    // itself.
    let bound = unsafe {
        if libc::prctl(libc::PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0) != 0 {
            -1
        } else {
            libc::syscall(libc::SYS_landlock_restrict_self, ruleset, 0)
        }
    };
    let error = io::Error::last_os_error();
    // SAFETY: the ruleset is ours.
    unsafe { libc::close(ruleset) };
    if bound != 0 {
        return Err(error);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_way_to_a_denied_folder_is_opened_up_and_the_folder_left_out() {
        let root = tempfile::tempdir().unwrap();
        let runtime = root.path().join("run/user/1000");
        std::fs::create_dir_all(runtime.join("bus-folder")).unwrap();
        std::fs::create_dir_all(root.path().join("run/lock")).unwrap();
        std::fs::create_dir_all(root.path().join("home")).unwrap();
        std::os::unix::fs::symlink(root.path().join("run"), root.path().join("var-run")).unwrap();

        let mut paths = Vec::new();
        allowed(root.path(), &[runtime], &mut paths);
        let mut paths: Vec<String> = paths
            .into_iter()
            .map(|path| path.into_string().unwrap())
            .collect();
        paths.sort();

        let at = |sub: &str| root.path().join(sub).to_string_lossy().into_owned();
        assert_eq!(paths, [at("home"), at("run/lock")]);
    }

    /// Whether a child confined out of `runtime`, `open` left within its reach, connects to the
    /// socket at `path`.
    fn connects(runtime: &Path, open: &Path, path: &Path) -> bool {
        use std::os::unix::process::CommandExt;
        let mut paths = Vec::new();
        allowed(
            Path::new("/"),
            &[runtime.canonicalize().unwrap()],
            &mut paths,
        );
        let open = CString::new(open.as_os_str().as_bytes()).unwrap();
        let rights = rights(abi());
        let mut command = std::process::Command::new("python3");
        command.args([
            "-c",
            "import socket, sys\ns = socket.socket(socket.AF_UNIX)\ns.connect(sys.argv[1])",
        ]);
        command.arg(path).stderr(std::process::Stdio::null());
        // SAFETY: as in `confined_but`.
        unsafe {
            command.pre_exec(move || {
                restrict(
                    rights,
                    &paths,
                    std::slice::from_ref(&open),
                    &[],
                    0,
                    &[],
                    None,
                )
            })
        };
        command.status().unwrap().success()
    }

    /// What a child confined as the daemon's runs are, out of `runtime` but for `read` given to
    /// read, says of each thing it tries on `read`'s file `0`: `name=done` or the error's name.
    fn tried_on_a_folder_to_read(runtime: &Path, read: &Path, outside: &Path) -> Vec<String> {
        use std::os::unix::process::CommandExt;
        let mut paths = Vec::new();
        allowed(
            Path::new("/"),
            &[runtime.canonicalize().unwrap()],
            &mut paths,
        );
        let given = CString::new(read.as_os_str().as_bytes()).unwrap();
        let rights = rights(abi());
        let mut command = std::process::Command::new("python3");
        command.args([
            "-c",
            "import errno, os, sys\n\
             folder, outside = sys.argv[1], sys.argv[2]\n\
             def attempt(name, action):\n\
             \x20   try:\n\
             \x20       action()\n\
             \x20       print(name + '=done')\n\
             \x20   except OSError as e:\n\
             \x20   \x20   print(name + '=' + errno.errorcode.get(e.errno, str(e.errno)))\n\
             attempt('read', lambda: open(folder + '/0').read())\n\
             attempt('list', lambda: os.listdir(folder))\n\
             attempt('append', lambda: open(folder + '/0', 'a').write('x'))\n\
             attempt('truncate', lambda: open(folder + '/0', 'w'))\n\
             attempt('create', lambda: open(folder + '/1', 'w'))\n\
             attempt('mkdir', lambda: os.mkdir(folder + '/sub'))\n\
             attempt('link', lambda: os.link(folder + '/0', outside + '/hard'))\n\
             attempt('rename', lambda: os.rename(folder + '/0', folder + '/moved'))\n\
             attempt('move out', lambda: os.rename(folder + '/0', outside + '/moved'))\n\
             attempt('replace', lambda: os.rename(outside + '/other', folder + '/0'))\n\
             attempt('remove', lambda: os.unlink(folder + '/0'))\n",
        ]);
        command.arg(read).arg(outside);
        command.stderr(std::process::Stdio::null());
        // SAFETY: as in `confined_but`.
        unsafe {
            command.pre_exec(move || {
                restrict(
                    rights,
                    &paths,
                    &[],
                    std::slice::from_ref(&given),
                    0,
                    &[],
                    None,
                )
            })
        };
        let output = command.output().unwrap();
        String::from_utf8(output.stdout)
            .unwrap()
            .lines()
            .map(str::to_owned)
            .collect()
    }

    #[test]
    fn a_folder_given_to_read_is_read_only() {
        if abi() < 2 {
            eprintln!(
                "skipped: this kernel's Landlock (ABI {}) is not used",
                abi()
            );
            return;
        }
        let temp = tempfile::tempdir().unwrap();
        let runtime = temp.path().join("runtime");
        let copies = runtime.join("flottille/git-settings");
        std::fs::create_dir_all(&copies).unwrap();
        std::fs::write(copies.join("0"), "[user]\n\tname = a\n").unwrap();
        let outside = temp.path().join("outside");
        std::fs::create_dir_all(&outside).unwrap();
        std::fs::write(outside.join("other"), "planted\n").unwrap();

        let said = tried_on_a_folder_to_read(&runtime, &copies, &outside);

        // Reading works; writing, truncating, creating, linking, moving in, out, over and removing
        // each is refused, whatever the error.
        assert_eq!(said[0], "read=done", "{said:?}");
        assert_eq!(said[1], "list=done", "{said:?}");
        assert_eq!(said.len(), 11, "{said:?}");
        for line in &said[2..] {
            assert!(!line.ends_with("=done"), "{said:?}");
        }
        // And nothing changed.
        assert_eq!(
            std::fs::read_to_string(copies.join("0")).unwrap(),
            "[user]\n\tname = a\n"
        );
        assert_eq!(std::fs::read_dir(&copies).unwrap().count(), 1);
        assert_eq!(
            std::fs::read_to_string(outside.join("other")).unwrap(),
            "planted\n"
        );
        assert!(!outside.join("moved").exists() && !outside.join("hard").exists());
    }

    #[test]
    fn a_shown_browser_reaches_the_wayland_socket() {
        if abi() < 2 {
            eprintln!(
                "skipped: this kernel's Landlock (ABI {}) is not used",
                abi()
            );
            return;
        }
        let temp = tempfile::tempdir().unwrap();
        let runtime = temp.path().join("runtime");
        let folder = runtime.join("flottille/display/browser");
        std::fs::create_dir_all(&folder).unwrap();
        let _socket = std::os::unix::net::UnixListener::bind(runtime.join("wayland-9")).unwrap();
        std::fs::hard_link(runtime.join("wayland-9"), folder.join("wayland-9")).unwrap();

        assert!(connects(&runtime, &folder, &folder.join("wayland-9")));
        // The session's own socket, by its own path, stays out of reach where connecting is ruled.
        if abi() >= 9 {
            assert!(!connects(&runtime, &folder, &runtime.join("wayland-9")));
        }
    }

    #[test]
    fn a_display_folder_made_again_is_out_of_reach_of_a_browser_confined_before() {
        // Landlock's rules hold the folder's inode, not its path: a browser confined before
        // cannot reach the socket in a folder made again at the same path.
        use std::os::unix::process::CommandExt;
        if abi() < 9 {
            eprintln!(
                "skipped: this kernel's Landlock (ABI {}) does not rule connecting",
                abi()
            );
            return;
        }
        let temp = tempfile::tempdir().unwrap();
        let runtime = temp.path().join("runtime");
        let folder = runtime.join("flottille/display/browser");
        std::fs::create_dir_all(&folder).unwrap();
        let _socket = std::os::unix::net::UnixListener::bind(runtime.join("wayland-9")).unwrap();
        std::fs::hard_link(runtime.join("wayland-9"), folder.join("wayland-9")).unwrap();
        let go = temp.path().join("go");

        let mut paths = Vec::new();
        allowed(
            Path::new("/"),
            &[runtime.canonicalize().unwrap()],
            &mut paths,
        );
        let open = CString::new(folder.as_os_str().as_bytes()).unwrap();
        let rights = rights(abi());
        let mut command = std::process::Command::new("python3");
        command.args([
            "-c",
            "import os, socket, sys, time\n\
             while not os.path.exists(sys.argv[2]): time.sleep(0.01)\n\
             s = socket.socket(socket.AF_UNIX)\ns.connect(sys.argv[1])",
        ]);
        command
            .arg(folder.join("wayland-9"))
            .arg(&go)
            .stderr(std::process::Stdio::null());
        // SAFETY: as in `confined_but`.
        unsafe {
            command.pre_exec(move || {
                restrict(
                    rights,
                    &paths,
                    std::slice::from_ref(&open),
                    &[],
                    0,
                    &[],
                    None,
                )
            })
        };
        let mut child = command.spawn().unwrap();
        // The folder made again, as `display::share` does at the next start.
        std::fs::remove_dir_all(&folder).unwrap();
        std::fs::create_dir(&folder).unwrap();
        std::fs::hard_link(runtime.join("wayland-9"), folder.join("wayland-9")).unwrap();
        std::fs::write(&go, "").unwrap();
        assert!(!child.wait().unwrap().success());
    }
}
