//! The confinement of Linux: `landlock.rs` and `mounts.rs`, called as they always were, and the
//! page reader's.

use std::io;
use std::path::Path;

use tokio::process::Command;

use crate::display::Folder;
pub(crate) use crate::landlock::runtime_folders;
pub use crate::mounts::{bus_replaced, copies_failed, sandbox, whole_refused};
use crate::{landlock, mounts};

/// Why no command is confined here: this system confines them (what a kernel leaves open is said by
/// [`sandbox`]).
pub fn cannot() -> Option<&'static str> {
    None
}

/// `command` kept out of the user's runtime folders (`landlock::confined`).
pub fn confined(command: &mut Command) -> io::Result<&mut Command> {
    Ok(landlock::confined(command))
}

/// [`confined`], the display folder `open` left within its reach (`landlock::confined_but`).
pub fn confined_but<'a>(
    command: &'a mut Command,
    open: Option<&Folder>,
) -> io::Result<&'a mut Command> {
    Ok(landlock::confined_but(command, open))
}

/// [`confined_but`], each folder of `open` left within its reach (`landlock::confined_given`).
pub fn confined_given<'a>(
    command: &'a mut Command,
    open: &[&Folder],
) -> io::Result<&'a mut Command> {
    Ok(landlock::confined_given(command, open))
}

/// [`confined_given`], given back the folder of one connection's browser
/// (`landlock::confined_browser`).
pub fn confined_browser<'a>(
    command: &'a mut Command,
    open: &[&Folder],
    browser: &crate::browsers::Folder,
) -> io::Result<&'a mut Command> {
    Ok(landlock::confined_browser(command, open, browser))
}

/// [`confined`], lent the user's SSH agent (`landlock::confined_lent`).
pub fn confined_lent(command: &mut Command) -> io::Result<&mut Command> {
    Ok(landlock::confined_lent(command))
}

/// Looks at the daemon's start, before anything runs, at what every confined command is kept from.
pub fn find() {
    mounts::find_bus();
}

/// What the kernel leaves open to the commands Flottille confines, for the daemon's log.
pub fn gap() -> Option<&'static str> {
    (!private_mounts()).then_some(mounts::REFUSED_GAP)
}

/// Whether a confined command starts in its private mount namespace.
pub fn private_mounts() -> bool {
    mounts::available()
}

/// The ABI of the kernel's Landlock, 0 where it has none. A command is confined by it from the
/// second.
pub fn landlock() -> i64 {
    landlock::abi()
}

/// `path` opened with `flags`, no link followed anywhere on its way (`mounts::open_unfollowed`).
pub fn open_unfollowed(path: &Path, flags: libc::c_int) -> Option<std::fs::File> {
    use std::os::fd::FromRawFd as _;
    use std::os::unix::ffi::OsStrExt as _;
    let path = std::ffi::CString::new(path.as_os_str().as_bytes()).ok()?;
    let fd = mounts::open_unfollowed(&path, flags);
    // SAFETY: a descriptor just opened, owned by the file alone.
    (fd >= 0).then(|| unsafe { std::fs::File::from_raw_fd(fd as libc::c_int) })
}

/// The page reader's `command` bound before it runs its program: its memory, its processor time, no
/// right to gain, and a network of its own where the kernel lets a user have one.
pub fn reader(
    command: &mut std::process::Command,
    memory: u64,
    cpu_seconds: u64,
) -> io::Result<()> {
    use std::os::unix::process::CommandExt as _;
    // SAFETY: setrlimit, prctl and unshare are async-signal-safe, and nothing else runs between
    // fork and exec.
    unsafe {
        command.pre_exec(move || {
            // No setuid program it could run, nor a file capability, gives it more than it has.
            if libc::prctl(libc::PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0) != 0 {
                return Err(std::io::Error::last_os_error());
            }
            let limit = |value: u64| libc::rlimit {
                rlim_cur: value,
                rlim_max: value,
            };
            for (resource, value) in [
                (libc::RLIMIT_AS, memory),
                (libc::RLIMIT_CPU, cpu_seconds),
                // A reader that dies leaves no core behind.
                (libc::RLIMIT_CORE, 0),
            ] {
                if libc::setrlimit(resource, &limit(value)) != 0 {
                    return Err(std::io::Error::last_os_error());
                }
            }
            // A network of its own, with no interface but a loopback that is down, when the
            // kernel lets a user have one; refused, its seccomp filter still keeps it off any.
            let _ = libc::unshare(libc::CLONE_NEWUSER | libc::CLONE_NEWNET);
            Ok(())
        });
    }
    Ok(())
}

/// Says once, in the daemon's log, when the reader `pid` that just started shares its network.
pub fn reader_started(pid: u32) {
    if own_network(pid) == Some(false) {
        SHARED_NETWORK.call_once(|| {
            eprintln!(
                "flottille daemon: the kernel gives page readers no user and network \
                 namespaces of their own: their seccomp filter alone keeps them off the network"
            )
        });
    }
}

/// Said once in the daemon's log: the readers share its network namespace.
pub static SHARED_NETWORK: std::sync::Once = std::sync::Once::new();

/// Whether the process `pid` has a network namespace other than the daemon's; `None` when it
/// cannot be told.
fn own_network(pid: u32) -> Option<bool> {
    let theirs = std::fs::read_link(format!("/proc/{pid}/ns/net")).ok()?;
    let ours = std::fs::read_link("/proc/self/ns/net").ok()?;
    Some(theirs != ours)
}

/// The system calls the reader makes once it has started, measured on HTML and PDF pages,
/// whatever their arguments: its memory, ending. Reading its page, writing its answer, mapping
/// memory and aborting on itself are allowed with arguments of their own, below. Opening a file
/// is not among them: what the parsers open (the cgroup files `available_parallelism` reads for
/// `regex`) fails, and they do without.
const READER_CALLS: &[i64] = &[
    libc::SYS_munmap,
    libc::SYS_mremap,
    libc::SYS_brk,
    libc::SYS_getrandom,
    libc::SYS_rt_sigprocmask,
    libc::SYS_getpid,
    libc::SYS_gettid,
    libc::SYS_exit_group,
];

/// Shuts the reader in before it reads a byte of its page: any other system call fails, so code
/// a parser bug let run opens no file, no socket, runs no program and reaches no other process.
pub fn reader_shut_in() -> Result<(), String> {
    use seccompiler::{
        BackendError, BpfProgram, SeccompAction, SeccompCmpArgLen, SeccompCmpOp, SeccompCondition,
        SeccompFilter, SeccompRule,
    };
    let built = || -> Result<BpfProgram, BackendError> {
        let mut calls: std::collections::BTreeMap<i64, Vec<SeccompRule>> = READER_CALLS
            .iter()
            .map(|&call| (call, Vec::new()))
            .collect();
        let when = |arg: u8, op: SeccompCmpOp, value: u64| {
            SeccompRule::new(vec![SeccompCondition::new(
                arg,
                SeccompCmpArgLen::Dword,
                op,
                value,
            )?])
        };
        // Its standard input, output and error alone: a descriptor of the daemon's left open
        // across the exec (a socket, the database) stays out of its reach.
        calls.insert(libc::SYS_read, vec![when(0, SeccompCmpOp::Eq, 0)?]);
        calls.insert(
            libc::SYS_write,
            vec![when(0, SeccompCmpOp::Eq, 1)?, when(0, SeccompCmpOp::Eq, 2)?],
        );
        // No memory it could run: code a parser bug let in stays data.
        let exec = libc::PROT_EXEC as u64;
        calls.insert(
            libc::SYS_mmap,
            vec![when(2, SeccompCmpOp::MaskedEq(exec), 0)?],
        );
        // An abort (memory or stack exhausted) signals the reader itself; refused, it would
        // spin until its processor time is up.
        calls.insert(
            libc::SYS_tgkill,
            vec![when(0, SeccompCmpOp::Eq, u64::from(std::process::id()))?],
        );
        SeccompFilter::new(
            calls,
            SeccompAction::Errno(libc::EPERM as u32),
            SeccompAction::Allow,
            std::env::consts::ARCH.try_into()?,
        )?
        .try_into()
    };
    let program = built().map_err(|e| e.to_string())?;
    seccompiler::apply_filter(&program).map_err(|e| e.to_string())
}
