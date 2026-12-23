//! The private mount namespace a confined command starts in (`docs/vault.md`, "The runtime
//! folder"): a user namespace of its own, where the user's runtime folders and X11's socket
//! folder are empty, so that no socket in them is reached by its path, whatever Landlock's ABI.
//! Only what the daemon itself gives the command is put back in the emptied folders: its display
//! folder, the SSH agent's socket it is lent. Landlock's rules (`landlock.rs`) apply after it,
//! unchanged: this is a layer more.
//!
//! The mounts are the command's own, made before it runs its program: it loses every capability
//! at that `exec` (its user is not root in the namespace), and a namespace it makes inside gets
//! them locked, so it can neither unmount nor remount them.

use std::ffi::{CStr, CString};
use std::io;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicI32, Ordering};
use std::sync::{Mutex, OnceLock};

const OPEN_TREE_CLONE: libc::c_uint = 1;
const AT_RECURSIVE: libc::c_uint = 0x8000;
const MOVE_MOUNT_F_EMPTY_PATH: libc::c_uint = 0x4;
const MOVE_MOUNT_T_EMPTY_PATH: libc::c_uint = 0x40;
const MOUNT_ATTR_RDONLY: u64 = 0x1;

/// `struct mount_attr` of `mount_setattr(2)`, its first version.
#[repr(C)]
struct MountAttr {
    attr_set: u64,
    attr_clr: u64,
    propagation: u64,
    userns_fd: u64,
}

/// `struct open_how` of `openat2(2)`.
#[repr(C)]
struct OpenHow {
    flags: u64,
    mode: u64,
    resolve: u64,
}

/// `path` opened with `flags` without following a link anywhere on its way: the descriptor, or
/// -1 and `errno` (`ENOSYS` before Linux 5.6, `ELOOP` for a link). A system call alone, which a
/// child may make before its program.
pub(crate) fn open_unfollowed(path: &CStr, flags: libc::c_int) -> libc::c_long {
    let how = OpenHow {
        flags: (flags | libc::O_NOFOLLOW | libc::O_CLOEXEC) as u64,
        mode: 0,
        resolve: libc::RESOLVE_NO_SYMLINKS,
    };
    // SAFETY: a C string and a structure alive for the call.
    unsafe {
        libc::syscall(
            libc::SYS_openat2,
            libc::AT_FDCWD,
            path.as_ptr(),
            &how as *const OpenHow,
            std::mem::size_of::<OpenHow>(),
        )
    }
}

/// The variable that plays a kernel refusing user namespaces, read by a test build only: the
/// tests' daemon is given it, never a packaged one.
const REFUSED: &str = "FLOTTILLE_TEST_NO_USER_NAMESPACES";

/// What a kernel that refuses user namespaces leaves open, as the daemon's log and
/// `flottille doctor` say it.
pub const REFUSED_GAP: &str = "the kernel gives no user namespace to the commands Flottille \
     confines: they run without their private mount namespace, and reach the sockets of the \
     user's runtime folder (the session bus, and the accessibility bus, by which a run could \
     answer a card in the window) and X11's by their path where Landlock does not deny connecting \
     (docs/vault.md, \"The gaps\")";

/// The session bus's socket, where the daemon's `DBUS_SESSION_BUS_ADDRESS` names one by its path
/// (`unix:path=…`, as a `dbus-launch` outside the runtime folders makes): read at the daemon's
/// start, with what tells that socket from another made at its path later, for every confined
/// command's namespace to hide. A bus on an abstract socket is no path: Landlock's scope keeps it
/// out (`landlock.rs`).
static BUS: OnceLock<Option<(PathBuf, Socket)>> = OnceLock::new();

/// A socket's device, inode and change time: an inode freed is often given again to the next
/// file made, and the change time of a new one is its making, which no process sets.
type Socket = (u64, u64, i64, i64);

/// Finds the session bus's socket at the daemon's start, before anything runs.
pub fn find_bus() {
    BUS.get_or_init(|| {
        let address = std::env::var("DBUS_SESSION_BUS_ADDRESS").ok()?;
        let path = bus_path(&address)?.canonicalize().ok()?;
        let socket = socket_at(&path)?;
        Some((path, socket))
    });
}

/// The socket at `path`, if a socket is there.
fn socket_at(path: &Path) -> Option<Socket> {
    use std::os::unix::fs::{FileTypeExt, MetadataExt};
    let found = std::fs::symlink_metadata(path).ok()?;
    found
        .file_type()
        .is_socket()
        .then(|| (found.dev(), found.ino(), found.ctime(), found.ctime_nsec()))
}

/// The path of the session bus's socket found at the start, which every confined command's
/// namespace hides whatever is there now: the bus, a bus started there again, or what a command
/// made in its place.
pub fn bus() -> Option<&'static Path> {
    BUS.get()?.as_ref().map(|(path, _)| path.as_path())
}

/// Whether the session bus the daemon found at its start is gone from its path, or something
/// else is there now, which a confined command may have made: no push it lets through is given
/// the bus's address then.
pub fn bus_replaced() -> bool {
    BUS.get()
        .and_then(Option::as_ref)
        .is_some_and(|(path, socket)| socket_at(path) != Some(*socket))
}

/// What a bus gone or replaced leaves, as `flottille doctor` says it.
const BUS_REPLACED_GAP: &str = "the session bus the daemon found at its start is gone from its \
     path, or something else is there now: confined commands still have that path hidden, and \
     a push let through is not given the bus's address (docs/vault.md, \"The gaps\")";

/// The path of the first `unix:path=` of a D-Bus address, its `%xx` escapes undone.
fn bus_path(address: &str) -> Option<PathBuf> {
    let value = address.split(';').find_map(|one| {
        one.strip_prefix("unix:")?
            .split(',')
            .find_map(|pair| pair.strip_prefix("path="))
    })?;
    let mut bytes = Vec::new();
    let mut rest = value.as_bytes();
    while let Some((&byte, after)) = rest.split_first() {
        if byte == b'%' && after.len() >= 2 {
            let hex = std::str::from_utf8(&after[..2]).ok()?;
            bytes.push(u8::from_str_radix(hex, 16).ok()?);
            rest = &after[2..];
        } else {
            bytes.push(byte);
            rest = after;
        }
    }
    Some(PathBuf::from(std::ffi::OsStr::from_bytes(&bytes)))
}

/// The sandbox's state as the daemon has it, for `daemon.status` and `flottille doctor`: Landlock's
/// ABI, whether confined commands get their private mount namespace, and the warnings that say
/// each gap.
pub fn sandbox() -> serde_json::Value {
    // A file of the system that does not answer, in a test build: a FIFO no one writes.
    if cfg!(debug_assertions)
        && let Some(file) = std::env::var_os("FLOTTILLE_TEST_SANDBOX_FILE")
    {
        let _ = std::fs::read(file);
    }
    let namespaces = namespaces();
    let mut warnings: Vec<&str> = match namespaces {
        Namespaces::Refused => vec![REFUSED_GAP],
        Namespaces::Unknown => vec![UNKNOWN_GAP],
        Namespaces::Available => Vec::new(),
    };
    warnings.extend(bus_replaced().then_some(BUS_REPLACED_GAP));
    let unlent = crate::pushed::unlent();
    let mut warnings: Vec<String> = warnings.into_iter().map(str::to_owned).collect();
    // What a confined command's `ssh` refuses of the root-owned files its settings include.
    if namespaces == Namespaces::Available {
        warnings.extend(whole_refused());
        warnings.extend(copies_failed());
        warnings.extend(unviewed());
        warnings.extend(crate::ssh_owned::gaps());
    }
    // The last file a run's `ssh` refused, with what to fix: said by the daemon that ran it.
    warnings.extend(crate::ssh_owned::last_refusal().map(|said| format!("a run's {said}")));
    // Where no push is lifted, the agent's lending to one is moot.
    match crate::pushed::unlifted() {
        Some(why) => warnings.push(crate::pushed::unlifted_said(&why)),
        None => warnings.extend(unlent.as_ref().map(|why| crate::pushed::said(why))),
    }
    // The agent's browser, whose socket a run would reach here (`docs/vault.md`, "The runtime
    // folder").
    if let Err(why) = crate::extensions::browser_out_of_reach() {
        warnings.push(why);
    }
    // Chrome's DevTools, in the network of the browser a connection runs: out of the runs' reach
    // only in a namespace of its own (`docs/vault.md`, "The browser's network").
    let browser = crate::extensions::browser_network_available();
    if let Err(why) = &browser {
        warnings.push(format!(
            "the agent's browser (a connection to agent-browser) cannot run in a network of its \
             own, where no run reaches its DevTools: {why}. It does not start until then"
        ));
    }
    serde_json::json!({
        "landlock_abi": crate::landlock::abi(),
        "private_mounts": namespaces == Namespaces::Available,
        "browser_network": browser.is_ok(),
        "ssh_lent": unlent.is_none(),
        "warnings": warnings,
    })
}

/// The first of the calls a whole read-only copy needs that the system does not answer
/// (`ENOSYS`), asked each time (`whole_refused` keeps its answer).
fn refused_call() -> Option<&'static str> {
    let none = std::ptr::null::<u8>();
    // Each with arguments it refuses at once: only a call the system does not answer fails
    // with `ENOSYS`. Its error is read right after it, before another call sets its own.
    let refused = |result: libc::c_long| {
        result != 0 && io::Error::last_os_error().raw_os_error() == Some(libc::ENOSYS)
    };
    // SAFETY: invalid descriptors, an empty C string and no structure: nothing is touched.
    unsafe {
        if refused(libc::syscall(libc::SYS_openat2, -1, c"".as_ptr(), none, 0)) {
            return Some("openat2");
        }
        if refused(libc::syscall(libc::SYS_open_tree, -1, c"".as_ptr(), 0)) {
            return Some("open_tree");
        }
        if refused(libc::syscall(
            libc::SYS_mount_setattr,
            -1,
            c"".as_ptr(),
            0,
            none,
            0,
        )) {
            return Some("mount_setattr");
        }
        if refused(libc::syscall(
            libc::SYS_move_mount,
            -1,
            c"".as_ptr(),
            -1,
            c"".as_ptr(),
            0,
        )) {
            return Some("move_mount");
        }
    }
    None
}

/// Why every command Flottille confines is refused its start, if it is: Landlock is there (its
/// second ABI), and the system refuses one of the calls that make what a push reads read-only with
/// every mount below it (`Plan::enter`), as a seccomp filter written for an older kernel does.
pub fn whole_refused() -> Option<String> {
    static REFUSED: OnceLock<Option<&'static str>> = OnceLock::new();
    if crate::landlock::abi() < 2 {
        return None;
    }
    let refused = *REFUSED.get_or_init(refused_call);
    refused.map(|call| {
        format!(
            "the system refuses {call} to Flottille (a seccomp filter, Landlock being there), \
             which makes what a push reads read-only to the commands it confines with every mount \
             below it: each is refused its start (docs/vault.md, \"The runtime folder\")"
        )
    })
}

/// What a probe that concluded nothing leaves, as `flottille doctor` says it.
const UNKNOWN_GAP: &str = "whether the kernel gives the commands Flottille confines a user \
     namespace could not be probed yet: each starts in its private mount namespace, or fails to \
     start";

/// A folder or a file put back in an emptied folder: cloned at its path before the folder is
/// emptied, moved onto the same path after, the folders on the way made first.
struct Kept {
    source: CString,
    ways: Vec<CString>,
    target: CString,
    file: bool,
}

/// What the command's namespace is made of, all of it made before the fork: the child only makes
/// system calls with it.
pub struct Plan {
    uid_map: Vec<u8>,
    gid_map: Vec<u8>,
    masked: Vec<CString>,
    emptied: Vec<CString>,
    kept: Vec<Kept>,
    trees: Vec<libc::c_int>,
    cwd: Option<CString>,
    pinned: Vec<CString>,
    read_only: Vec<(CString, libc::c_ulong)>,
    /// The outermost first.
    opened: Vec<Opened>,
    /// Whether the read-only paths must be made read-only with every mount below them, or the
    /// command not start: where Landlock keeps the rest (`landlock::abi`, its second ABI).
    whole: bool,
    copies: Copies,
}

/// A folder left writable in a read-only one: cloned at its path before that one is made
/// read-only, moved onto the same path after.
struct Opened {
    path: CString,
    /// The read-only paths in it, made read-only again once it is back.
    protected: Vec<(CString, libc::c_ulong)>,
    tree: libc::c_int,
}

/// The files given to the command as its own (`ssh_owned.rs`): each written into a file system
/// the namespace makes on `staging` for the time it takes, then put over its `target`.
#[derive(Default)]
struct Copies {
    staging: Option<CString>,
    files: Vec<Copy>,
    /// The folders shown as they were at the start, shallowest first.
    views: Vec<View>,
    /// The folders that would be views but hold too many entries.
    unviewed: Vec<PathBuf>,
    /// Where the child says why they were not given.
    failed: Option<&'static AtomicI32>,
    /// A test's: the file system is not taken away, as when the kernel refuses it.
    #[cfg(test)]
    kept_up: bool,
}

struct Copy {
    staged: CString,
    target: CString,
    /// The file read (device, inode): the copy covers a file with that identity, so not one put at
    /// its path since. A reused inode would match: it is root's own old file, whose text a copy
    /// holds, a harm to no one.
    id: (u64, u64),
    text: Vec<u8>,
    tree: libc::c_int,
}

/// A folder the user cannot write that holds copies, put over itself whole as it was when the
/// command started: its copies files of the view, its links made again, every other entry bound
/// from what it was. A file of it replaced by a rename (as a package update writes one) takes the
/// mount on the old one away in every namespace, and a copy put over the file alone was gone
/// with it for a command that had started: its `ssh` then refused the new file, owned by no one
/// it knows (#1542). Over the folder, the view is not on any file a rename replaces.
struct View {
    staged: CString,
    target: CString,
    /// The folder read (device, inode), as for a copy.
    id: (u64, u64),
    entries: Vec<Entry>,
    tree: libc::c_int,
}

/// An entry of a [`View`], at its path in the staged folder.
struct Entry {
    staged: CString,
    kind: Kind,
}

enum Kind {
    Copied(Vec<u8>),
    Link(CString),
    /// A folder (true) or a file bound from `source`, cloned before anything is mounted, when it
    /// is still the one listed (device, inode); left out of the view when it is not (`tree` -1).
    Bound {
        source: CString,
        folder: bool,
        id: (u64, u64),
        tree: libc::c_int,
    },
}

/// The entries of a folder shown whole, at most; one with more has its copies put over its files
/// alone.
const VIEW_ENTRIES_MAX: usize = 64;

/// Whether the kernel gives a confined command a private mount namespace.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Namespaces {
    Available,
    /// Refused for good (a kernel built without user namespaces, a distribution that forbids
    /// them to unprivileged users): the command runs without it, and the gap is said
    /// (`flottille doctor`, the daemon's log).
    Refused,
    /// The probe concluded nothing (no process could be made, the user's namespaces are all
    /// taken): probed again next time, and the command still starts in one, or fails to.
    Unknown,
}

/// Probed by a child that makes one, until a probe concludes; what it concluded is kept for the
/// daemon's life.
pub fn namespaces() -> Namespaces {
    static CONCLUDED: OnceLock<bool> = OnceLock::new();
    if cfg!(debug_assertions) && std::env::var_os(REFUSED).is_some() {
        return Namespaces::Refused;
    }
    let concluded = match CONCLUDED.get() {
        Some(available) => Some(*available),
        None => probe().map(|available| *CONCLUDED.get_or_init(|| available)),
    };
    match concluded {
        Some(true) => Namespaces::Available,
        Some(false) => Namespaces::Refused,
        None => Namespaces::Unknown,
    }
}

/// Whether a confined command starts in its private mount namespace: unless the kernel was found
/// to refuse it.
pub fn available() -> bool {
    namespaces() != Namespaces::Refused
}

/// Whether the error a namespace's making failed with is the kernel refusing it, not a passing
/// lack.
fn refusal(errno: Option<i32>) -> bool {
    matches!(
        errno,
        Some(libc::EPERM | libc::EACCES | libc::EINVAL | libc::ENOSYS)
    )
}

/// What a probe's child said: made (0), refused (1), or a failure that concludes nothing; and
/// nothing when it could not be waited for.
fn concluded(waited: libc::pid_t, status: libc::c_int) -> Option<bool> {
    if waited < 0 || !libc::WIFEXITED(status) {
        return None;
    }
    match libc::WEXITSTATUS(status) {
        0 => Some(true),
        1 => Some(false),
        _ => None,
    }
}

/// A child that makes the namespace and empties `/` in it, then ends.
fn probe() -> Option<bool> {
    let mut plan = plan(&[PathBuf::from("/")], &[], &[], None)?;
    // SAFETY: the child makes system calls alone, on what was allocated before the fork, then
    // ends without running anything of the parent's.
    unsafe {
        match libc::fork() {
            -1 => None,
            0 => libc::_exit(match plan.enter() {
                Ok(()) => 0,
                Err(error) if refusal(error.raw_os_error()) => 1,
                Err(_) => 2,
            }),
            child => {
                let mut status = 0;
                let waited = loop {
                    let waited = libc::waitpid(child, &mut status, 0);
                    if waited >= 0
                        || io::Error::last_os_error().kind() != io::ErrorKind::Interrupted
                    {
                        break waited;
                    }
                };
                concluded(waited, status)
            }
        }
    }
}

/// The namespace that empties the `emptied` folders, puts the `kept` paths in them back, hides
/// each `masked` socket under `/dev/null`, and goes back to `cwd` in it. None where a path cannot
/// be a C string.
pub fn plan(
    emptied: &[PathBuf],
    kept: &[PathBuf],
    masked: &[PathBuf],
    cwd: Option<&Path>,
) -> Option<Plan> {
    let c = |path: &Path| CString::new(path.as_os_str().as_bytes()).ok();
    // A folder inside another one emptied is gone with it.
    let mut outer: Vec<&PathBuf> = emptied.iter().collect();
    outer.sort();
    outer.dedup();
    let mut folders: Vec<&PathBuf> = Vec::new();
    for folder in outer {
        if !folders.iter().any(|done| folder.starts_with(done)) {
            folders.push(folder);
        }
    }
    let mut put_back = Vec::new();
    for path in kept {
        let Some(folder) = folders.iter().find(|folder| path.starts_with(folder)) else {
            continue;
        };
        let mut ways: Vec<CString> = path
            .ancestors()
            .skip(1)
            .take_while(|way| way != folder)
            .map(c)
            .collect::<Option<_>>()?;
        ways.reverse();
        put_back.push(Kept {
            source: c(path)?,
            ways,
            target: c(path)?,
            file: !path.is_dir(),
        });
    }
    // SAFETY: getuid and getgid cannot fail.
    let (uid, gid) = unsafe { (libc::getuid(), libc::getgid()) };
    Some(Plan {
        uid_map: format!("{uid} {uid} 1").into_bytes(),
        gid_map: format!("{gid} {gid} 1").into_bytes(),
        masked: masked.iter().map(|p| c(p)).collect::<Option<_>>()?,
        emptied: folders.into_iter().map(|f| c(f)).collect::<Option<_>>()?,
        trees: vec![-1; put_back.len()],
        kept: put_back,
        cwd: cwd.filter(|cwd| cwd.is_absolute()).and_then(c),
        pinned: Vec::new(),
        read_only: Vec::new(),
        opened: Vec::new(),
        whole: false,
        copies: Copies::default(),
    })
}

impl Plan {
    /// The plan, which also keeps each `pinned` folder where it is (bound onto itself: a mount
    /// point is neither moved nor removed) and makes each `read_only` path read-only, with what is
    /// below it, before anything else (`pushed.rs`). None where a path cannot be a C string.
    pub fn protecting(mut self, pinned: &[PathBuf], read_only: &[PathBuf]) -> Option<Plan> {
        let c = |path: &Path| CString::new(path.as_os_str().as_bytes()).ok();
        self.pinned = pinned.iter().map(|p| c(p)).collect::<Option<_>>()?;
        self.read_only = read_only
            .iter()
            .map(|p| Some((c(p)?, locked(p))))
            .collect::<Option<_>>()?;
        self.whole = crate::landlock::abi() >= 2;
        Some(self)
    }

    /// The plan, which also leaves the `opened` folders writable in the read-only ones that hold
    /// them, but for the read-only paths at or below each. After [`Plan::protecting`]. None where
    /// a path cannot be a C string.
    pub fn opening(mut self, opened: &[PathBuf]) -> Option<Plan> {
        let mut opened: Vec<&PathBuf> = opened.iter().collect();
        opened.sort_by_key(|folder| folder.components().count());
        for folder in opened {
            let protected = self.read_only.iter().filter(|(path, _)| {
                Path::new(std::ffi::OsStr::from_bytes(path.as_bytes())).starts_with(folder)
            });
            self.opened.push(Opened {
                path: CString::new(folder.as_os_str().as_bytes()).ok()?,
                protected: protected.cloned().collect(),
                tree: -1,
            });
        }
        Some(self)
    }

    /// The plan, which also puts a copy of each file, with its text, over it, read-only and owned
    /// by the user in the namespace (`ssh_owned.rs`). None where a path cannot be a C string.
    pub fn giving(self, copies: Vec<crate::ssh_owned::Copied>) -> Option<Plan> {
        let plan = self.giving_owned(copies, 0)?;
        said_unviewed(&plan.copies.unviewed);
        Some(plan)
    }

    /// As `giving`, with the folders `owner` owns shown whole: root's, the test's own in a test.
    fn giving_owned(mut self, copies: Vec<crate::ssh_owned::Copied>, owner: u32) -> Option<Plan> {
        let c = |path: &Path| CString::new(path.as_os_str().as_bytes()).ok();
        // Said by every command, with copies or none: a failure lasts until one gets them.
        self.copies.failed = failed();
        // Any folder that is there does to stage them: what it holds is hidden for that time only.
        let Some(staging) = copies
            .first()
            .and_then(|copied| copied.path.parent())
            .map(Path::to_owned)
        else {
            return Some(self);
        };
        let mut folders: Vec<PathBuf> = copies
            .iter()
            .filter_map(|copied| copied.path.parent().map(Path::to_owned))
            .collect();
        folders.sort_by_key(|folder| (folder.components().count(), folder.clone()));
        folders.dedup();
        let mut views = Vec::new();
        for folder in folders {
            let k = views.len();
            match view(
                &folder,
                &copies,
                &staging.join(format!(".flottille-view-{k}")),
                owner,
            ) {
                Ok(view) => views.push((folder, view)),
                Err(Unviewed::TooMany) => self.copies.unviewed.push(folder),
                Err(Unviewed::Not) => {}
            }
        }
        let copies: Vec<_> = copies
            .into_iter()
            .filter(|copied| {
                !views
                    .iter()
                    .any(|(folder, _)| copied.path.parent() == Some(folder))
            })
            .collect();
        self.copies.views = views.into_iter().map(|(_, view)| view).collect();
        let mut files = Vec::new();
        for (n, copied) in copies.into_iter().enumerate() {
            files.push(Copy {
                staged: c(&staging.join(format!(".flottille-copy-{n}")))?,
                target: c(&copied.path)?,
                id: copied.id,
                text: copied.text,
                tree: -1,
            });
        }
        self.copies.staging = Some(c(&staging)?);
        self.copies.files = files;
        Some(self)
    }
}

/// Why a folder is not shown whole.
enum Unviewed {
    /// It holds more than [`VIEW_ENTRIES_MAX`] entries: said, its copies put over its files alone.
    TooMany,
    Not,
}

/// The view of `folder` as it is now, staged at `staged`, with the text of each of `copies` it
/// holds: none where `owner` does not own it or another can write it (as `ssh` judges a file: a
/// run could change what it holds, and the copies are then put over its files alone, judged as
/// they were read; a mode alone is no bar, its owner sets it back), it holds more than
/// [`VIEW_ENTRIES_MAX`] entries or another kind than a file, a folder or a link, or a path cannot
/// be a C string.
fn view(
    folder: &Path,
    copies: &[crate::ssh_owned::Copied],
    staged: &Path,
    owner: u32,
) -> Result<View, Unviewed> {
    use std::os::unix::fs::MetadataExt;
    let c = |path: &Path| CString::new(path.as_os_str().as_bytes()).map_err(|_| Unviewed::Not);
    let target = c(folder)?;
    let meta = std::fs::symlink_metadata(folder).map_err(|_| Unviewed::Not)?;
    if !meta.is_dir() || meta.uid() != owner || meta.mode() & 0o022 != 0 {
        return Err(Unviewed::Not);
    }
    let mut entries = Vec::new();
    for entry in std::fs::read_dir(folder).map_err(|_| Unviewed::Not)? {
        let entry = entry.map_err(|_| Unviewed::Not)?;
        if entries.len() >= VIEW_ENTRIES_MAX {
            return Err(Unviewed::TooMany);
        }
        let path = entry.path();
        let kind = entry.file_type().map_err(|_| Unviewed::Not)?;
        let kind = match copies.iter().find(|copied| copied.path == path) {
            Some(copied) => Kind::Copied(copied.text.clone()),
            None if kind.is_symlink() => {
                Kind::Link(c(&std::fs::read_link(&path).map_err(|_| Unviewed::Not)?)?)
            }
            None if kind.is_dir() || kind.is_file() => {
                let meta = entry.metadata().map_err(|_| Unviewed::Not)?;
                Kind::Bound {
                    source: c(&path)?,
                    folder: kind.is_dir(),
                    id: (meta.dev(), meta.ino()),
                    tree: -1,
                }
            }
            None => return Err(Unviewed::Not),
        };
        entries.push(Entry {
            staged: c(&staged.join(entry.file_name()))?,
            kind,
        });
    }
    Ok(View {
        staged: c(staged)?,
        target,
        id: (meta.dev(), meta.ino()),
        entries,
        tree: -1,
    })
}

/// The folders shown file by file for holding too many entries, said once for as long as they
/// are the same, and kept for `flottille doctor`.
static UNVIEWED: Mutex<Vec<PathBuf>> = Mutex::new(Vec::new());

fn said_unviewed(folders: &[PathBuf]) {
    if let Ok(mut said) = UNVIEWED.lock()
        && *said != folders
    {
        if let Some(said) = unviewed_said(folders) {
            eprintln!("flottille daemon: {said}");
        }
        *said = folders.to_vec();
    }
}

/// What a run's `ssh` may meet in `folders`, in the user's words.
fn unviewed_said(folders: &[PathBuf]) -> Option<String> {
    let folders: Vec<_> = folders.iter().map(|f| f.display().to_string()).collect();
    (!folders.is_empty()).then(|| {
        format!(
            "{} holds more than {VIEW_ENTRIES_MAX} entries: a run's ssh is given its files one by \
             one, and refuses one root replaces while the run goes on (Bad owner or permissions)",
            folders.join(", ")
        )
    })
}

/// The last folders [`said_unviewed`] said, for `flottille doctor`.
pub fn unviewed() -> Option<String> {
    unviewed_said(&UNVIEWED.lock().ok()?)
}

/// The flags of the mount `path` is in that a namespace of the user's cannot clear, kept when it
/// is made read-only there: a remount that drops them is refused.
fn locked(path: &Path) -> libc::c_ulong {
    let Ok(c) = CString::new(path.as_os_str().as_bytes()) else {
        return 0;
    };
    // SAFETY: a valid C string, and a buffer alive for the call.
    let flags = unsafe {
        let mut stat: libc::statvfs = std::mem::zeroed();
        match libc::statvfs(c.as_ptr(), &mut stat) {
            0 => stat.f_flag,
            _ => 0,
        }
    };
    [
        (libc::ST_NOSUID, libc::MS_NOSUID),
        (libc::ST_NODEV, libc::MS_NODEV),
        (libc::ST_NOEXEC, libc::MS_NOEXEC),
    ]
    .into_iter()
    .filter(|(st, _)| flags & *st != 0)
    .fold(0, |all, (_, ms)| all | ms)
}

fn check(result: libc::c_long) -> io::Result<()> {
    match result {
        0.. => Ok(()),
        _ => Err(io::Error::last_os_error()),
    }
}

/// `bytes` written to the file at `path`, as one write.
fn write_file(path: &CStr, bytes: &[u8]) -> io::Result<()> {
    // SAFETY: a valid C string, and a buffer alive for the call.
    unsafe {
        let fd = libc::open(path.as_ptr(), libc::O_WRONLY | libc::O_CLOEXEC);
        check(fd as libc::c_long)?;
        let written = libc::write(fd, bytes.as_ptr().cast(), bytes.len());
        let error = io::Error::last_os_error();
        libc::close(fd);
        if written != bytes.len() as isize {
            return Err(error);
        }
    }
    Ok(())
}

/// The mount `fd` (`O_PATH`) is at, and every mount below it, made read-only: cloned, made
/// read-only whole while no one sees it, then put over it.
///
/// # Safety
/// In the child, before its program: system calls alone.
unsafe fn read_only_at(fd: libc::c_int) -> io::Result<()> {
    let attr = MountAttr {
        attr_set: MOUNT_ATTR_RDONLY,
        attr_clr: 0,
        propagation: 0,
        userns_fd: 0,
    };
    // SAFETY: as the function says; C strings and a structure alive for each call.
    unsafe {
        let tree = libc::syscall(
            libc::SYS_open_tree,
            fd,
            c"".as_ptr(),
            OPEN_TREE_CLONE
                | AT_RECURSIVE
                | libc::AT_EMPTY_PATH as libc::c_uint
                | libc::O_CLOEXEC as libc::c_uint,
        );
        check(tree)?;
        let tree = tree as libc::c_int;
        let mut made = check(libc::syscall(
            libc::SYS_mount_setattr,
            tree,
            c"".as_ptr(),
            libc::AT_EMPTY_PATH as libc::c_uint | AT_RECURSIVE,
            &attr as *const MountAttr,
            std::mem::size_of::<MountAttr>(),
        ));
        if made.is_ok() {
            made = check(libc::syscall(
                libc::SYS_move_mount,
                tree,
                c"".as_ptr(),
                fd,
                c"".as_ptr(),
                MOVE_MOUNT_F_EMPTY_PATH | MOVE_MOUNT_T_EMPTY_PATH,
            ));
        }
        libc::close(tree);
        made
    }
}

/// `path` made read-only with what is below it, every mount there included when `whole`. One that
/// is gone is not there to protect.
///
/// # Safety
/// As [`read_only_at`].
unsafe fn protect(path: &CStr, flags: libc::c_ulong, whole: bool) -> io::Result<()> {
    // SAFETY: as the function says.
    unsafe {
        // Opened once, following no link on its way, and made read-only through that descriptor
        // alone: a link put on its way since the daemon's start leads nowhere else between two
        // steps.
        let fd = open_unfollowed(path, libc::O_PATH);
        let made = match fd {
            0.. => {
                let made = read_only_at(fd as libc::c_int);
                libc::close(fd as libc::c_int);
                made
            }
            _ => Err(io::Error::last_os_error()),
        };
        match made {
            Ok(()) => Ok(()),
            // Gone, or a link on its way now: not the path found at the daemon's start, nothing
            // to protect there; the push judges it (`pushed::unlent`).
            Err(error)
                if fd < 0 && matches!(error.raw_os_error(), Some(libc::ENOENT | libc::ELOOP)) =>
            {
                Ok(())
            }
            // A kernel without the calls: before Linux 5.12, with no Landlock of the second ABI
            // either, so no push is lent anything or run outside the sandbox
            // (`pushed::ssh_unlent`, `pushed::unlifted`). With Landlock, a filter of the system's
            // refuses them: the command is refused its start, never left with a mount below a
            // read-only one writable.
            Err(error) if error.raw_os_error() == Some(libc::ENOSYS) && !whole => {
                read_only_by_path(path, flags)
            }
            Err(error) => Err(error),
        }
    }
}

/// `path` bound onto itself and made read-only by its path, on a kernel without the calls of
/// [`read_only_at`]: before Linux 5.12, the top mount alone.
///
/// # Safety
/// As [`read_only_at`].
unsafe fn read_only_by_path(path: &CStr, flags: libc::c_ulong) -> io::Result<()> {
    let none = std::ptr::null::<libc::c_char>();
    // SAFETY: as the function says.
    unsafe {
        if libc::mount(
            path.as_ptr(),
            path.as_ptr(),
            none,
            libc::MS_BIND | libc::MS_REC,
            std::ptr::null(),
        ) != 0
        {
            let error = io::Error::last_os_error();
            return match error.raw_os_error() {
                Some(libc::ENOENT) => Ok(()),
                _ => Err(error),
            };
        }
        check(libc::mount(
            none,
            path.as_ptr(),
            none,
            libc::MS_REMOUNT | libc::MS_BIND | libc::MS_RDONLY | flags,
            std::ptr::null(),
        ) as libc::c_long)
    }
}

impl Plan {
    /// In the child, before its program: the namespace made as planned. Any failure fails the
    /// command's start: one that started without its folders emptied would reach them.
    pub fn enter(&mut self) -> io::Result<()> {
        let none = std::ptr::null::<libc::c_char>();
        // SAFETY: plain system calls on C strings and buffers of the plan, alive for each call;
        // nothing allocates.
        unsafe {
            // A program with file capabilities gains none in the namespace, where no Landlock
            // domain may stop it unmounting what hides the runtime folder.
            check(libc::prctl(libc::PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0) as libc::c_long)?;
            check(libc::unshare(libc::CLONE_NEWUSER | libc::CLONE_NEWNS) as libc::c_long)?;
            write_file(c"/proc/self/setgroups", b"deny")?;
            write_file(c"/proc/self/uid_map", &self.uid_map)?;
            write_file(c"/proc/self/gid_map", &self.gid_map)?;
            // Nothing the user's session mounts later (a runtime folder made again at a new
            // login) reaches in.
            check(libc::mount(
                none,
                c"/".as_ptr(),
                none,
                libc::MS_REC | libc::MS_PRIVATE,
                std::ptr::null(),
            ) as libc::c_long)?;
            // What a push reads, before the rest: each folder on its way kept where it is, then
            // the paths themselves read-only. One gone since the daemon's start is not there to
            // protect; the push judges it (`pushed::unlent`).
            for folder in &self.pinned {
                let pinned = libc::mount(
                    folder.as_ptr(),
                    folder.as_ptr(),
                    none,
                    libc::MS_BIND | libc::MS_REC,
                    std::ptr::null(),
                );
                if pinned != 0 && io::Error::last_os_error().raw_os_error() != Some(libc::ENOENT) {
                    return Err(io::Error::last_os_error());
                }
            }
            // The repository's own folders as they are now, writable, before what holds them is
            // made read-only. One that cannot be had stays read-only with the rest.
            for opened in &mut self.opened {
                let fd = open_unfollowed(&opened.path, libc::O_PATH);
                if fd < 0 {
                    continue;
                }
                let tree = libc::syscall(
                    libc::SYS_open_tree,
                    fd as libc::c_int,
                    c"".as_ptr(),
                    OPEN_TREE_CLONE
                        | AT_RECURSIVE
                        | libc::AT_EMPTY_PATH as libc::c_uint
                        | libc::O_CLOEXEC as libc::c_uint,
                );
                opened.tree = tree as libc::c_int;
                libc::close(fd as libc::c_int);
            }
            for (path, flags) in &self.read_only {
                protect(path, *flags, self.whole)?;
            }
            // Then put back over themselves, the outermost first, and what is protected in each
            // made read-only again.
            for opened in &self.opened {
                if opened.tree < 0 {
                    continue;
                }
                let fd = open_unfollowed(&opened.path, libc::O_PATH);
                if fd >= 0 {
                    libc::syscall(
                        libc::SYS_move_mount,
                        opened.tree,
                        c"".as_ptr(),
                        fd as libc::c_int,
                        c"".as_ptr(),
                        MOVE_MOUNT_F_EMPTY_PATH | MOVE_MOUNT_T_EMPTY_PATH,
                    );
                    libc::close(fd as libc::c_int);
                }
                libc::close(opened.tree);
                for (path, flags) in &opened.protected {
                    protect(path, *flags, self.whole)?;
                }
            }
            // At best: a command started without them meets the refusal of `ssh` alone, where
            // failing its start would fail every command, git's and the daemon's too. But never
            // over a file system of the copies that stayed: it may be writable.
            let given = give(&mut self.copies);
            let errno = |error: &io::Error| error.raw_os_error().unwrap_or(libc::EIO);
            let said = match &given {
                Ok(()) => 0,
                Err(Failed::Without(error)) => errno(error),
                Err(Failed::Left(error)) => errno(error) | LEFT,
            };
            if let Some(failed) = self.copies.failed {
                failed.store(said, Ordering::Relaxed);
            }
            if let Err(Failed::Left(error)) = given {
                return Err(error);
            }
            for (kept, tree) in self.kept.iter().zip(self.trees.iter_mut()) {
                let fd = libc::syscall(
                    libc::SYS_open_tree,
                    libc::AT_FDCWD,
                    kept.source.as_ptr(),
                    OPEN_TREE_CLONE | libc::O_CLOEXEC as libc::c_uint | AT_RECURSIVE,
                );
                check(fd)?;
                *tree = fd as libc::c_int;
            }
            // Whatever is at a masked path now: nothing there (or a loop of links) is nothing to
            // reach, and a folder a command made there is hidden under an empty one.
            for socket in &self.masked {
                let masked = libc::mount(
                    c"/dev/null".as_ptr(),
                    socket.as_ptr(),
                    none,
                    libc::MS_BIND,
                    std::ptr::null(),
                );
                if masked != 0 {
                    let error = io::Error::last_os_error();
                    match error.raw_os_error() {
                        Some(libc::ENOENT | libc::ELOOP) => {}
                        Some(libc::ENOTDIR) => check(libc::mount(
                            c"tmpfs".as_ptr(),
                            socket.as_ptr(),
                            c"tmpfs".as_ptr(),
                            libc::MS_RDONLY | libc::MS_NOSUID | libc::MS_NODEV,
                            c"mode=0".as_ptr().cast(),
                        ) as libc::c_long)?,
                        _ => return Err(error),
                    }
                }
            }
            for folder in &self.emptied {
                check(libc::mount(
                    c"tmpfs".as_ptr(),
                    folder.as_ptr(),
                    c"tmpfs".as_ptr(),
                    libc::MS_NOSUID | libc::MS_NODEV,
                    c"mode=0700".as_ptr().cast(),
                ) as libc::c_long)?;
            }
            for (kept, tree) in self.kept.iter().zip(self.trees.iter()) {
                for way in &kept.ways {
                    if libc::mkdir(way.as_ptr(), 0o700) != 0
                        && io::Error::last_os_error().raw_os_error() != Some(libc::EEXIST)
                    {
                        return Err(io::Error::last_os_error());
                    }
                }
                if kept.file {
                    let fd = libc::open(
                        kept.target.as_ptr(),
                        libc::O_CREAT | libc::O_WRONLY | libc::O_CLOEXEC,
                        0o600,
                    );
                    check(fd as libc::c_long)?;
                    libc::close(fd);
                } else {
                    check(libc::mkdir(kept.target.as_ptr(), 0o700) as libc::c_long)?;
                }
                check(libc::syscall(
                    libc::SYS_move_mount,
                    *tree,
                    c"".as_ptr(),
                    libc::AT_FDCWD,
                    kept.target.as_ptr(),
                    MOVE_MOUNT_F_EMPTY_PATH,
                ))?;
                libc::close(*tree);
            }
            // The folder it was started in, as the namespace shows it: one it held before an
            // emptied folder hid it is not kept.
            if let Some(cwd) = &self.cwd {
                check(libc::chdir(cwd.as_ptr()) as libc::c_long)?;
            }
        }
        Ok(())
    }
}

/// Why the copies were not given.
enum Failed {
    /// The command starts without them.
    Without(io::Error),
    /// Their file system could not be taken away from over the folder it was mounted on: the
    /// command must not start.
    Left(io::Error),
}

/// Said with the error when their file system was left (`Failed::Left`).
const LEFT: i32 = 1 << 30;

/// Writes each copy into a file system of the namespace's own mounted on `staging`, makes it
/// read-only, takes each file out of it, takes the file system away, and puts each file over its
/// target, opened without following a link on its way. A target gone since the plan was made, or
/// whose device and inode are no longer those of the file read, is not covered. A file system that cannot be taken away fails
/// the start (`Failed::Left`).
///
/// # Safety
/// In the child, before its program: plain system calls on what the plan allocated.
unsafe fn give(given: &mut Copies) -> Result<(), Failed> {
    #[cfg(test)]
    let detach = match given.kept_up {
        // Refused by the kernel: an expiry cannot be detached.
        true => libc::MNT_DETACH | libc::MNT_EXPIRE,
        false => libc::MNT_DETACH,
    };
    #[cfg(not(test))]
    let detach = libc::MNT_DETACH;
    let Some(staging) = given.staging.as_deref() else {
        return Ok(());
    };
    let flags = libc::MS_NOSUID | libc::MS_NODEV | libc::MS_NOEXEC;
    // SAFETY: as the function says.
    unsafe {
        // What a view binds, cloned before the staging file system hides the folder it is in.
        let cloned = clone_bound(&mut given.views);
        if cloned.is_err() {
            close_trees(&mut given.files, &mut given.views);
        }
        cloned.map_err(Failed::Without)?;
        let mounted = check(libc::mount(
            c"tmpfs".as_ptr(),
            staging.as_ptr(),
            c"tmpfs".as_ptr(),
            flags,
            c"mode=0755".as_ptr().cast(),
        ) as libc::c_long);
        if mounted.is_err() {
            close_trees(&mut given.files, &mut given.views);
        }
        mounted.map_err(Failed::Without)?;
        let staged = stage(staging, &mut given.files, &mut given.views, flags);
        if staged.is_err() {
            close_trees(&mut given.files, &mut given.views);
        }
        // What the staging folder held before, shown again, whatever came of the copies.
        check(libc::umount2(staging.as_ptr(), detach) as libc::c_long).map_err(Failed::Left)?;
        staged.map_err(Failed::Without)?;
        // The folders first, shallowest first: a copy of a file below one is put over it through
        // the view.
        let mut covered = Ok(());
        for view in &given.views {
            if covered.is_ok() {
                covered = cover_at(&view.target, libc::O_DIRECTORY, view.id, view.tree);
            }
        }
        for copy in &given.files {
            if covered.is_ok() {
                covered = cover_at(&copy.target, 0, copy.id, copy.tree);
            }
        }
        close_trees(&mut given.files, &mut given.views);
        covered.map_err(Failed::Without)?;
    }
    Ok(())
}

/// Each tree of `files` and `views` still open, closed.
///
/// # Safety
/// As `give`.
unsafe fn close_trees(files: &mut [Copy], views: &mut [View]) {
    let views = views.iter_mut().flat_map(|view| {
        let bound = view
            .entries
            .iter_mut()
            .filter_map(|entry| match &mut entry.kind {
                Kind::Bound { tree, .. } => Some(tree),
                _ => None,
            });
        std::iter::once(&mut view.tree).chain(bound)
    });
    for tree in files.iter_mut().map(|copy| &mut copy.tree).chain(views) {
        if *tree >= 0 {
            // SAFETY: a descriptor of the plan's own, open.
            unsafe { libc::close(*tree) };
            *tree = -1;
        }
    }
}

/// What each view binds, cloned with what is mounted below it.
///
/// # Safety
/// As `give`.
unsafe fn clone_bound(views: &mut [View]) -> io::Result<()> {
    for entry in views.iter_mut().flat_map(|view| view.entries.iter_mut()) {
        if let Kind::Bound {
            source, id, tree, ..
        } = &mut entry.kind
        {
            // SAFETY: as the function says.
            *tree = unsafe { cloned_unfollowed(source, *id) }?.unwrap_or(-1);
        }
    }
    Ok(())
}

/// A clone of the tree at `source`, reached through no link, when it is still the one with `id`
/// (device, inode): none where it is gone, a link or another since it was listed. A link on its
/// way could reach what the run is kept from (the runtime folder, its bus): the clone is made
/// before what hides that.
///
/// # Safety
/// As `give`.
unsafe fn cloned_unfollowed(source: &CStr, id: (u64, u64)) -> io::Result<Option<libc::c_int>> {
    // SAFETY: as the function says.
    unsafe {
        let path = open_unfollowed(source, libc::O_PATH);
        if path < 0 {
            let error = io::Error::last_os_error();
            return match error.raw_os_error() {
                Some(libc::ENOENT | libc::ELOOP) => Ok(None),
                _ => Err(error),
            };
        }
        let path = path as libc::c_int;
        let tree = libc::syscall(
            libc::SYS_open_tree,
            path,
            c"".as_ptr(),
            OPEN_TREE_CLONE
                | AT_RECURSIVE
                | libc::AT_EMPTY_PATH as libc::c_uint
                | libc::AT_SYMLINK_NOFOLLOW as libc::c_uint
                | libc::O_CLOEXEC as libc::c_uint,
        );
        libc::close(path);
        check(tree)?;
        let tree = tree as libc::c_int;
        let mut stat: libc::stat = std::mem::zeroed();
        if let Err(error) = check(libc::fstat(tree, &mut stat) as libc::c_long) {
            libc::close(tree);
            return Err(error);
        }
        if (stat.st_dev, stat.st_ino) != id {
            libc::close(tree);
            return Ok(None);
        }
        Ok(Some(tree))
    }
}

/// Moves `copy`'s file onto its target, opened without following a link on its way, when it is
/// still the file read. A kernel without `openat2` (before Linux 5.6) covers none: the walk read
/// none there either.
///
/// # Safety
/// As `give`.
unsafe fn cover_at(
    target: &CStr,
    kind: libc::c_int,
    id: (u64, u64),
    tree: libc::c_int,
) -> io::Result<()> {
    // SAFETY: as the function says.
    unsafe {
        let target = open_unfollowed(target, libc::O_PATH | kind);
        if target < 0 {
            let error = io::Error::last_os_error();
            // Gone, or a link on its way now: not the file read, not covered.
            return match error.raw_os_error() {
                Some(libc::ENOENT | libc::ELOOP) => Ok(()),
                _ => Err(error),
            };
        }
        let target = target as libc::c_int;
        let mut stat: libc::stat = std::mem::zeroed();
        let mut result = check(libc::fstat(target, &mut stat) as libc::c_long);
        if result.is_ok() && (stat.st_dev, stat.st_ino) == id {
            result = check(libc::syscall(
                libc::SYS_move_mount,
                tree,
                c"".as_ptr(),
                target,
                c"".as_ptr(),
                MOVE_MOUNT_F_EMPTY_PATH | MOVE_MOUNT_T_EMPTY_PATH,
            ));
        }
        libc::close(target);
        result
    }
}

/// Writes each copy into the file system on `staging`, makes it read-only and takes each file out
/// of it.
///
/// # Safety
/// As `give`.
unsafe fn stage(
    staging: &CStr,
    copies: &mut [Copy],
    views: &mut [View],
    flags: libc::c_ulong,
) -> io::Result<()> {
    let none = std::ptr::null::<libc::c_char>();
    // SAFETY: as the function says.
    unsafe {
        for copy in copies.iter() {
            written(&copy.staged, &copy.text)?;
        }
        for view in views.iter() {
            check(libc::mkdir(view.staged.as_ptr(), 0o755) as libc::c_long)?;
            for entry in &view.entries {
                match &entry.kind {
                    Kind::Copied(text) => written(&entry.staged, text)?,
                    Kind::Link(to) => {
                        check(libc::symlink(to.as_ptr(), entry.staged.as_ptr()) as libc::c_long)?
                    }
                    Kind::Bound { tree: -1, .. } => {}
                    Kind::Bound { folder: true, .. } => {
                        check(libc::mkdir(entry.staged.as_ptr(), 0o755) as libc::c_long)?
                    }
                    Kind::Bound { folder: false, .. } => written(&entry.staged, &[])?,
                }
            }
        }
        // Read-only as a file system: no mount of it can be written, and a command, which has no
        // capability left once it runs its program, cannot remount it.
        check(libc::mount(
            none,
            staging.as_ptr(),
            none,
            libc::MS_REMOUNT | libc::MS_RDONLY | flags,
            std::ptr::null(),
        ) as libc::c_long)?;
        for copy in copies.iter_mut() {
            let fd = libc::syscall(
                libc::SYS_open_tree,
                libc::AT_FDCWD,
                copy.staged.as_ptr(),
                OPEN_TREE_CLONE | libc::O_CLOEXEC as libc::c_uint,
            );
            check(fd)?;
            copy.tree = fd as libc::c_int;
        }
        // Each bound entry onto its place in the view, then the view taken out whole, with them.
        for view in views.iter_mut() {
            for entry in view.entries.iter_mut() {
                if let Kind::Bound { tree, .. } = &mut entry.kind
                    && *tree >= 0
                {
                    check(libc::syscall(
                        libc::SYS_move_mount,
                        *tree,
                        c"".as_ptr(),
                        libc::AT_FDCWD,
                        entry.staged.as_ptr(),
                        MOVE_MOUNT_F_EMPTY_PATH,
                    ))?;
                    libc::close(*tree);
                    *tree = -1;
                }
            }
            let fd = libc::syscall(
                libc::SYS_open_tree,
                libc::AT_FDCWD,
                view.staged.as_ptr(),
                OPEN_TREE_CLONE | AT_RECURSIVE | libc::O_CLOEXEC as libc::c_uint,
            );
            check(fd)?;
            view.tree = fd as libc::c_int;
        }
    }
    Ok(())
}

/// A new file at `path` holding `text`.
///
/// # Safety
/// As `give`.
unsafe fn written(path: &CStr, text: &[u8]) -> io::Result<()> {
    // SAFETY: as the function says.
    unsafe {
        let fd = libc::open(
            path.as_ptr(),
            libc::O_CREAT | libc::O_EXCL | libc::O_WRONLY | libc::O_CLOEXEC,
            0o644,
        );
        check(fd as libc::c_long)?;
        let mut done = 0;
        while done < text.len() {
            let rest = &text[done..];
            let n = libc::write(fd, rest.as_ptr().cast(), rest.len());
            if n <= 0 {
                let error = io::Error::last_os_error();
                libc::close(fd);
                return Err(error);
            }
            done += n as usize;
        }
        libc::close(fd);
    }
    Ok(())
}

/// Where a confined command's child says why the copies were not given: a page every child shares
/// with the daemon. None where it cannot be mapped.
fn failed() -> Option<&'static AtomicI32> {
    static PAGE: OnceLock<usize> = OnceLock::new();
    let page = *PAGE.get_or_init(|| {
        // SAFETY: a new anonymous mapping of the daemon's, never unmapped.
        let page = unsafe {
            libc::mmap(
                std::ptr::null_mut(),
                std::mem::size_of::<AtomicI32>(),
                libc::PROT_READ | libc::PROT_WRITE,
                libc::MAP_SHARED | libc::MAP_ANONYMOUS,
                -1,
                0,
            )
        };
        match page == libc::MAP_FAILED {
            true => 0,
            false => page as usize,
        }
    });
    // SAFETY: a mapping of the right size and alignment, zeroed, alive for ever.
    (page != 0).then(|| unsafe { &*(page as *const AtomicI32) })
}

/// Why the last confined command started without the copies of the files `ssh` includes, or was
/// refused its start for them, as `flottille doctor` and the daemon's log say it: none once one
/// started with them.
pub fn copies_failed() -> Option<String> {
    let said = failed()?.load(Ordering::Relaxed);
    let error = io::Error::from_raw_os_error(said & !LEFT);
    match said {
        0 => None,
        _ if said & LEFT != 0 => Some(format!(
            "a command was refused its start: the file system its ssh settings were copied in \
             could not be taken away ({error}), and would have stayed writable over a folder ssh \
             reads"
        )),
        _ => Some(format!(
            "the ssh settings of a command could not be copied ({error}): its ssh refuses the \
             files root owns that they include (Bad owner or permissions)"
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_folder_kept_is_put_back_under_the_emptied_one_with_the_folders_on_its_way() {
        let runtime = PathBuf::from("/run/user/1000");
        let display = runtime.join("flottille/display/browser");
        let plan = plan(
            &[
                runtime.clone(),
                runtime.join("inner"),
                PathBuf::from("/x11"),
            ],
            std::slice::from_ref(&display),
            &[],
            None,
        )
        .unwrap();
        let names = |list: &[CString]| -> Vec<String> {
            list.iter()
                .map(|c| c.to_str().unwrap().to_owned())
                .collect()
        };
        assert_eq!(names(&plan.emptied), ["/run/user/1000", "/x11"]);
        assert_eq!(
            names(&plan.kept[0].ways),
            [
                "/run/user/1000/flottille",
                "/run/user/1000/flottille/display"
            ]
        );
    }

    #[test]
    fn an_emptied_folder_holds_what_is_kept_alone_and_cannot_be_unmounted() {
        use std::os::unix::process::CommandExt;
        if !available() {
            eprintln!("skipped: this kernel refuses user namespaces to this user");
            return;
        }
        let temp = tempfile::tempdir().unwrap();
        std::fs::create_dir(temp.path().join("runtime")).unwrap();
        let runtime = temp.path().join("runtime").canonicalize().unwrap();
        let shown = runtime.join("flottille/display/browser");
        std::fs::create_dir_all(&shown).unwrap();
        std::fs::write(shown.join("wayland-9"), "").unwrap();
        let _bus = std::os::unix::net::UnixListener::bind(runtime.join("bus")).unwrap();
        let mut plan = plan(
            std::slice::from_ref(&runtime),
            std::slice::from_ref(&shown),
            &[],
            None,
        )
        .unwrap();
        let mut command = std::process::Command::new("python3");
        command
            .args([
                "-c",
                "import ctypes, json, os, sys\n\
                 libc = ctypes.CDLL(None, use_errno=True)\n\
                 out = {'runtime': sorted(os.listdir(sys.argv[1])),\n\
                     'shown': sorted(os.listdir(sys.argv[2])),\n\
                     'umount': libc.umount2(sys.argv[1].encode(), 2)}\n\
                 print(json.dumps(out))",
            ])
            .arg(&runtime)
            .arg(&shown);
        // SAFETY: as in `landlock::confine`.
        unsafe { command.pre_exec(move || plan.enter()) };
        let output = command.output().unwrap();
        let out: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();

        assert_eq!(out["runtime"], serde_json::json!(["flottille"]), "{out}");
        assert_eq!(out["shown"], serde_json::json!(["wayland-9"]), "{out}");
        assert_eq!(out["umount"], -1, "{out}");
    }

    #[test]
    fn a_probe_concludes_only_on_a_child_it_waited_for() {
        let exited = |code: libc::c_int| code << 8;
        assert_eq!(concluded(42, exited(0)), Some(true));
        assert_eq!(concluded(42, exited(1)), Some(false));
        assert_eq!(concluded(42, exited(2)), None);
        // waitpid failed (ECHILD): the status it left is no answer.
        assert_eq!(concluded(-1, 0), None);
        assert!(refusal(Some(libc::EPERM)));
        assert!(!refusal(Some(libc::ENOSPC)));
    }

    #[test]
    fn the_bus_s_path_is_read_from_its_address() {
        assert_eq!(
            bus_path("unix:abstract=/tmp/x;unix:path=/tmp/dbus%2dab,guid=12"),
            Some(PathBuf::from("/tmp/dbus-ab"))
        );
        assert_eq!(bus_path("unix:abstract=/tmp/dbus-ab,guid=12"), None);
    }

    #[test]
    fn a_command_in_the_namespace_gains_no_privilege() {
        use std::os::unix::process::CommandExt;
        if !available() {
            eprintln!("skipped: this kernel refuses user namespaces to this user");
            return;
        }
        let temp = tempfile::tempdir().unwrap();
        let mut plan = plan(&[temp.path().to_owned()], &[], &[], None).unwrap();
        let mut command = std::process::Command::new("grep");
        command.args(["NoNewPrivs", "/proc/self/status"]);
        // SAFETY: as in `landlock::confine`.
        unsafe { command.pre_exec(move || plan.enter()) };
        let output = command.output().unwrap();

        assert!(
            String::from_utf8_lossy(&output.stdout).contains("1"),
            "{}",
            String::from_utf8_lossy(&output.stdout)
        );
    }
    #[test]
    fn a_copy_that_cannot_be_given_fails_no_command() {
        use std::os::unix::process::CommandExt;
        if !available() {
            eprintln!("skipped: this kernel refuses user namespaces to this user");
            return;
        }
        // Its folder is gone since the plan was made: the copies are not given, and the command
        // runs as it would without them.
        let temp = tempfile::tempdir().unwrap();
        let gone = temp.path().join("gone/ssh_config");
        let mut plan = plan(&[temp.path().to_owned()], &[], &[], None)
            .unwrap()
            .giving(vec![crate::ssh_owned::Copied {
                path: gone,
                id: (0, 0),
                text: b"Host *\n".to_vec(),
            }])
            .unwrap();
        let mut command = std::process::Command::new("true");
        // SAFETY: as in `landlock::confine`.
        unsafe { command.pre_exec(move || plan.enter()) };

        let status = command.status();

        assert!(
            status.as_ref().is_ok_and(|status| status.success()),
            "{status:?}"
        );
    }

    /// What a command run in `plan`'s namespace prints, or why it did not start.
    fn printed(plan: Plan, program: &str, args: &[&std::ffi::OsStr]) -> io::Result<String> {
        use std::os::unix::process::CommandExt;
        let mut plan = plan;
        let mut command = std::process::Command::new(program);
        command.args(args);
        // SAFETY: as in `landlock::confine`.
        unsafe { command.pre_exec(move || plan.enter()) };
        let output = command.output()?;
        Ok(String::from_utf8_lossy(&output.stdout).into_owned())
    }

    /// The copy of `target` with `text`, as `ssh_owned::copies` gives it.
    fn copy_of(target: &Path, text: &str) -> Vec<crate::ssh_owned::Copied> {
        use std::os::unix::fs::MetadataExt;
        let meta = std::fs::metadata(target).unwrap();
        vec![crate::ssh_owned::Copied {
            path: target.to_owned(),
            id: (meta.dev(), meta.ino()),
            text: text.as_bytes().to_vec(),
        }]
    }

    #[test]
    fn a_copy_file_system_that_cannot_be_taken_away_fails_the_start() {
        if !available() {
            eprintln!("skipped: this kernel refuses user namespaces to this user");
            return;
        }
        // The copies fail before their file system is read-only, and it cannot be taken away:
        // a command started then would find a writable folder over the one `ssh` reads.
        let temp = tempfile::tempdir().unwrap();
        let folder = temp.path().canonicalize().unwrap().join("ssh");
        std::fs::create_dir(&folder).unwrap();
        std::fs::write(folder.join("a.conf"), "a\n").unwrap();
        std::fs::write(folder.join("b.conf"), "b\n").unwrap();
        let mut plan = plan(&[], &[], &[], None)
            .unwrap()
            .giving(
                [
                    copy_of(&folder.join("a.conf"), "a\n"),
                    copy_of(&folder.join("b.conf"), "b\n"),
                ]
                .into_iter()
                .flatten()
                .collect(),
            )
            .unwrap();
        // The second copy staged where the first is: written, it fails.
        plan.copies.files[1].staged = plan.copies.files[0].staged.clone();
        plan.copies.kept_up = true;

        let started = printed(plan, "true", &[]);

        assert!(started.is_err(), "{started:?}");
    }

    #[test]
    fn a_target_swapped_since_the_plan_is_not_covered() {
        if !available() {
            eprintln!("skipped: this kernel refuses user namespaces to this user");
            return;
        }
        // Another file renamed over the one read: the copy of the first does not cover it.
        let temp = tempfile::tempdir().unwrap();
        let folder = temp.path().canonicalize().unwrap().join("ssh");
        std::fs::create_dir(&folder).unwrap();
        let target = folder.join("config");
        std::fs::write(&target, "read\n").unwrap();
        let plan = plan(&[], &[], &[], None)
            .unwrap()
            .giving(copy_of(&target, "read\n"))
            .unwrap();
        std::fs::write(folder.join("other"), "other\n").unwrap();
        std::fs::rename(folder.join("other"), &target).unwrap();

        let shown = printed(plan, "cat", &[target.as_os_str()]).unwrap();

        assert_eq!(shown, "other\n");
    }

    #[test]
    fn a_link_on_the_way_to_a_target_is_not_followed() {
        if !available() {
            eprintln!("skipped: this kernel refuses user namespaces to this user");
            return;
        }
        // The target's folder swapped for a link since the plan: the copy covers no file the
        // link leads to.
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap();
        std::fs::create_dir(root.join("ssh")).unwrap();
        std::fs::write(root.join("ssh/config"), "read\n").unwrap();
        std::fs::create_dir(root.join("elsewhere")).unwrap();
        std::fs::write(root.join("elsewhere/config"), "elsewhere\n").unwrap();
        let plan = plan(&[], &[], &[], None)
            .unwrap()
            .giving(copy_of(&root.join("ssh/config"), "read\n"))
            .unwrap();
        std::fs::rename(root.join("ssh"), root.join("moved")).unwrap();
        std::os::unix::fs::symlink(root.join("elsewhere"), root.join("ssh")).unwrap();

        let shown = printed(plan, "cat", &[root.join("elsewhere/config").as_os_str()]).unwrap();

        assert_eq!(shown, "elsewhere\n");
    }

    #[test]
    fn a_copy_stays_read_only_to_a_namespace_the_command_makes_without_landlock() {
        if !available() {
            eprintln!("skipped: this kernel refuses user namespaces to this user");
            return;
        }
        // The read-only layer alone: no Landlock refuses the mounts here, so a namespace of the
        // command's own, where it is root, may make `/` private and try each of them.
        let temp = tempfile::tempdir().unwrap();
        let folder = temp.path().canonicalize().unwrap().join("ssh");
        std::fs::create_dir(&folder).unwrap();
        let target = folder.join("config");
        std::fs::write(&target, "root's\n").unwrap();
        let plan = plan(&[], &[], &[], None)
            .unwrap()
            .giving(copy_of(&target, "copy\n"))
            .unwrap();
        let nested = "import ctypes, errno, json, os, sys\n\
             libc = ctypes.CDLL(None, use_errno=True)\n\
             target = sys.argv[1]\n\
             out = {'root': os.getuid() == 0}\n\
             def call(name, result):\n\
             \x20   out[name] = 'done' if result == 0 else errno.errorcode.get(ctypes.get_errno())\n\
             MS_REMOUNT, MS_BIND = 32, 4096\n\
             call('remount_bind_rw', libc.mount(None, target.encode(), None, MS_REMOUNT | MS_BIND, None))\n\
             call('remount_rw', libc.mount(None, target.encode(), None, MS_REMOUNT, None))\n\
             call('unmounted', libc.umount2(target.encode(), 2))\n\
             try:\n\
             \x20   open(target, 'a').write('planted\\n')\n\
             \x20   out['write'] = 'done'\n\
             except OSError as e:\n\
             \x20   out['write'] = errno.errorcode.get(e.errno)\n\
             out['text'] = open(target).read()\n\
             print(json.dumps(out))\n";
        let outer = "import errno, json, os, subprocess, sys\n\
             target = sys.argv[1]\n\
             out = {}\n\
             def attempt(name, action):\n\
             \x20   try:\n\
             \x20       action()\n\
             \x20       out[name] = 'done'\n\
             \x20   except OSError as e:\n\
             \x20       out[name] = errno.errorcode.get(e.errno)\n\
             attempt('write', lambda: open(target, 'a').write('planted\\n'))\n\
             attempt('mode', lambda: os.chmod(target, 0o666))\n\
             nested = subprocess.run(['unshare', '-Urm', 'python3', '-c', sys.argv[2], target],\n\
             \x20   capture_output=True, text=True)\n\
             out['nested'] = json.loads(nested.stdout) if nested.returncode == 0 \\\n\
             \x20   else nested.stderr[-500:]\n\
             out['text'] = open(target).read()\n\
             print(json.dumps(out))\n";

        let shown = printed(
            plan,
            "python3",
            &[
                "-c".as_ref(),
                outer.as_ref(),
                target.as_os_str(),
                nested.as_ref(),
            ],
        )
        .unwrap();
        let out: serde_json::Value =
            serde_json::from_str(&shown).unwrap_or_else(|_| panic!("{shown}"));

        assert_eq!(out["write"], "EROFS", "{out}");
        assert_eq!(out["mode"], "EROFS", "{out}");
        let nested = &out["nested"];
        assert_eq!(nested["root"], true, "{out}");
        for name in ["remount_bind_rw", "remount_rw", "unmounted", "write"] {
            assert_ne!(nested[name], "done", "{name}: {out}");
        }
        assert_eq!(nested["text"], "copy\n", "{out}");
        assert_eq!(out["text"], "copy\n", "{out}");
        assert_eq!(std::fs::read_to_string(&target).unwrap(), "root's\n");
    }

    /// Makes `mount_setattr` fail with `ENOSYS` for the rest of the process's life, as a seccomp
    /// filter written before Linux 5.12 does on a kernel that has it, Landlock's second ABI too.
    ///
    /// # Safety
    /// In the child, before its program: system calls alone.
    unsafe fn refuse_mount_setattr() -> io::Result<()> {
        let statement = |code: u32, jt: u8, jf: u8, k: u32| libc::sock_filter {
            code: code as u16,
            jt,
            jf,
            k,
        };
        let filter = [
            statement(libc::BPF_LD | libc::BPF_W | libc::BPF_ABS, 0, 0, 0),
            statement(
                libc::BPF_JMP | libc::BPF_JEQ | libc::BPF_K,
                0,
                1,
                libc::SYS_mount_setattr as u32,
            ),
            statement(
                libc::BPF_RET | libc::BPF_K,
                0,
                0,
                libc::SECCOMP_RET_ERRNO | libc::ENOSYS as u32,
            ),
            statement(libc::BPF_RET | libc::BPF_K, 0, 0, libc::SECCOMP_RET_ALLOW),
        ];
        let program = libc::sock_fprog {
            len: filter.len() as u16,
            filter: filter.as_ptr().cast_mut(),
        };
        // SAFETY: as the function says; the program is alive for the call.
        unsafe {
            check(libc::prctl(libc::PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0) as libc::c_long)?;
            check(libc::prctl(
                libc::PR_SET_SECCOMP,
                libc::SECCOMP_MODE_FILTER,
                &program as *const libc::sock_fprog,
            ) as libc::c_long)
        }
    }

    #[test]
    fn the_call_the_system_refuses_is_the_one_said() {
        // In a child of its own: the filter stays with the process that installs it.
        // SAFETY: the child makes system calls alone, then leaves without unwinding.
        let child = unsafe { libc::fork() };
        assert!(child >= 0, "{}", io::Error::last_os_error());
        if child == 0 {
            // SAFETY: as `refuse_mount_setattr` says; this process is the test's alone.
            let code = match unsafe { refuse_mount_setattr() } {
                Err(_) => 2,
                Ok(()) => match refused_call() {
                    Some("mount_setattr") => 0,
                    _ => 1,
                },
            };
            // SAFETY: leaves the child at once, as a forked child of a test must.
            unsafe { libc::_exit(code) };
        }
        let mut status = 0;
        // SAFETY: waits for the child made above.
        assert_eq!(unsafe { libc::waitpid(child, &mut status, 0) }, child);
        assert!(libc::WIFEXITED(status));
        match libc::WEXITSTATUS(status) {
            2 => eprintln!("skipped: no seccomp filter can be installed here"),
            code => assert_eq!(code, 0, "the refused call was not said as mount_setattr"),
        }
    }

    #[test]
    fn a_read_only_path_is_not_left_writable_when_mount_setattr_is_refused() {
        use std::os::unix::process::CommandExt;
        if !available() || crate::landlock::abi() < 2 {
            eprintln!("skipped: no user namespace, or no Landlock of the second ABI");
            return;
        }
        // A read-only folder with a folder kept in place below it: a remount of the top mount
        // alone would leave the one below writable.
        let temp = tempfile::tempdir().unwrap();
        let kept = temp.path().canonicalize().unwrap().join("kept");
        let below = kept.join("below");
        std::fs::create_dir_all(&below).unwrap();
        let mut plan = plan(&[], &[], &[], None)
            .unwrap()
            .protecting(std::slice::from_ref(&below), std::slice::from_ref(&kept))
            .unwrap();
        let planted = below.join("planted");
        let mut command = std::process::Command::new("touch");
        command.arg(&planted);
        // SAFETY: as in `landlock::confine`; the filter first, as the system's would be.
        unsafe {
            command.pre_exec(|| refuse_mount_setattr());
            command.pre_exec(move || plan.enter());
        }

        let started = command.status();

        assert!(!planted.exists(), "{started:?}");
        assert_eq!(
            started.as_ref().err().and_then(io::Error::raw_os_error),
            Some(libc::ENOSYS),
            "{started:?}"
        );
    }

    #[test]
    fn a_read_only_path_swapped_for_a_link_is_not_followed() {
        if !available() {
            eprintln!("skipped: this kernel refuses user namespaces to this user");
            return;
        }
        // The folder made read-only, then a folder on its way, are swapped for a link since the
        // plan: neither link leads the mounts to a folder a run chose.
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap();
        for (kept, swapped) in [
            (root.join("kept"), root.join("kept")),
            (root.join("on/the/way"), root.join("on/the")),
        ] {
            std::fs::create_dir_all(&kept).unwrap();
            let elsewhere = root.join("elsewhere");
            std::fs::create_dir_all(elsewhere.join("way")).unwrap();
            let plan = plan(&[], &[], &[], None)
                .unwrap()
                .protecting(&[], std::slice::from_ref(&kept))
                .unwrap();
            std::fs::rename(&swapped, root.join("moved")).unwrap();
            std::os::unix::fs::symlink(&elsewhere, &swapped).unwrap();
            let planted = elsewhere.join("way/planted");

            let shown = printed(
                plan,
                "sh",
                &[
                    "-c".as_ref(),
                    "touch \"$0\" && echo written".as_ref(),
                    planted.as_os_str(),
                ],
            );

            assert_eq!(
                shown.as_deref().ok(),
                Some("written\n"),
                "{kept:?}: {shown:?}"
            );
            std::fs::remove_file(&swapped).unwrap();
            std::fs::remove_dir_all(root.join("moved")).unwrap();
            std::fs::remove_dir_all(&elsewhere).unwrap();
            let _ = std::fs::remove_dir_all(root.join("on"));
        }
    }

    #[test]
    fn a_copy_outlives_its_file_replaced_while_the_command_runs() {
        use std::os::unix::fs::PermissionsExt;
        use std::os::unix::process::CommandExt;
        if !available() {
            eprintln!("skipped: this kernel refuses user namespaces to this user");
            return;
        }
        // A package update writes a file of `/etc/ssh/ssh_config.d` anew and renames it over the
        // old one: the kernel takes away every mount on the old one, in every namespace, and a
        // command that started before saw the new file as no one's (#1542). A folder of the
        // user's no one else can write plays root's.
        let temp = tempfile::tempdir().unwrap();
        let folder = temp.path().canonicalize().unwrap().join("ssh_config.d");
        std::fs::create_dir(&folder).unwrap();
        let target = folder.join("50-a.conf");
        std::fs::write(&target, "read\n").unwrap();
        std::fs::write(folder.join("README"), "other\n").unwrap();
        let mode = |mode| std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(mode));
        mode(0o555).unwrap();
        let mut plan = plan(&[], &[], &[], None)
            .unwrap()
            .giving_owned(copy_of(&target, "read\n"), me())
            .unwrap();
        let go = temp.path().join("go");
        let mut command = std::process::Command::new("python3");
        command
            .args([
                "-c",
                "import os, sys, time\n\
                 print(open(sys.argv[1]).read(), end='', flush=True)\n\
                 while not os.path.exists(sys.argv[2]):\n\
                 \x20   time.sleep(0.05)\n\
                 print(open(sys.argv[1]).read(), end='')\n\
                 print(sorted(os.listdir(os.path.dirname(sys.argv[1]))))\n",
            ])
            .arg(&target)
            .arg(&go)
            .stdout(std::process::Stdio::piped());
        // SAFETY: as in `landlock::confine`.
        unsafe { command.pre_exec(move || plan.enter()) };
        let mut child = command.spawn().unwrap();
        let mut stdout = std::io::BufReader::new(child.stdout.take().unwrap());
        let mut first = String::new();
        std::io::BufRead::read_line(&mut stdout, &mut first).unwrap();
        mode(0o755).unwrap();
        std::fs::write(folder.join(".new"), "replaced\n").unwrap();
        std::fs::rename(folder.join(".new"), &target).unwrap();
        std::fs::write(folder.join("60-late.conf"), "late\n").unwrap();
        mode(0o555).unwrap();
        std::fs::write(&go, "").unwrap();
        let mut rest = String::new();
        std::io::Read::read_to_string(&mut stdout, &mut rest).unwrap();
        child.wait().unwrap();
        mode(0o755).unwrap();

        assert_eq!(first, "read\n");
        // The folder as the command started with it: its copy, its other files, none since.
        assert_eq!(rest, "read\n['50-a.conf', 'README']\n");
    }

    /// The user, who plays root in a test: a folder of theirs no one else can write.
    fn me() -> u32 {
        // SAFETY: getuid cannot fail.
        unsafe { libc::getuid() }
    }

    /// `folder`'s mode set to `mode`.
    fn chmod(folder: &Path, mode: u32) {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(folder, std::fs::Permissions::from_mode(mode)).unwrap();
    }

    /// What `python3 -c script args` prints, run with `plan`.
    fn printed_with(plan: Plan, script: &str, args: &[&Path]) -> String {
        use std::os::unix::process::CommandExt;
        let mut plan = plan;
        let mut command = std::process::Command::new("python3");
        command.arg("-c").arg(script).args(args);
        // SAFETY: as in `landlock::confine`.
        unsafe { command.pre_exec(move || plan.enter()) };
        let output = command.output().unwrap();
        String::from_utf8_lossy(&output.stdout).into_owned()
    }

    /// Prints the file `argv[1]` and the folder it is in.
    const READ_AND_LIST: &str = "import os, sys\n\
         print(open(sys.argv[1]).read(), end='')\n\
         print(sorted(os.listdir(os.path.dirname(sys.argv[1]))))\n";

    #[test]
    fn a_folder_the_user_owns_unwritable_is_no_view() {
        // Mode 0555 keeps no one from writing a folder of the user's: they chmod it back, which
        // Landlock does not govern. Only root's, written by no one else, is shown whole.
        let temp = tempfile::tempdir().unwrap();
        let folder = temp.path().canonicalize().unwrap().join("x");
        std::fs::create_dir(&folder).unwrap();
        let target = folder.join("50-a.conf");
        std::fs::write(&target, "read\n").unwrap();
        chmod(&folder, 0o555);
        let plan = plan(&[], &[], &[], None)
            .unwrap()
            .giving(copy_of(&target, "read\n"))
            .unwrap();
        chmod(&folder, 0o755);

        assert!(plan.copies.views.is_empty());
        assert_eq!(plan.copies.files.len(), 1);
    }

    #[test]
    fn a_folder_writable_by_others_is_no_view() {
        let temp = tempfile::tempdir().unwrap();
        let folder = temp.path().canonicalize().unwrap().join("x");
        std::fs::create_dir(&folder).unwrap();
        let target = folder.join("50-a.conf");
        std::fs::write(&target, "read\n").unwrap();
        chmod(&folder, 0o575);
        let plan = plan(&[], &[], &[], None)
            .unwrap()
            .giving_owned(copy_of(&target, "read\n"), me())
            .unwrap();
        chmod(&folder, 0o755);

        assert!(plan.copies.views.is_empty());
    }

    #[test]
    fn a_bound_subfolder_swapped_for_a_link_before_the_start_is_not_bound() {
        if !available() {
            eprintln!("skipped: this kernel refuses user namespaces to this user");
            return;
        }
        // Between the daemon's listing and the child's clone, a subfolder becomes a link to a
        // folder the command must not reach: what is bound is the subfolder listed, or nothing.
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap();
        let folder = root.join("x");
        std::fs::create_dir_all(folder.join("d")).unwrap();
        std::fs::write(folder.join("d/inner"), "listed\n").unwrap();
        let hidden = root.join("hidden");
        std::fs::create_dir(&hidden).unwrap();
        std::fs::write(hidden.join("inner"), "hidden\n").unwrap();
        let target = folder.join("50-a.conf");
        std::fs::write(&target, "real\n").unwrap();
        chmod(&folder, 0o555);
        let plan = plan(&[], &[], &[], None)
            .unwrap()
            .giving_owned(copy_of(&target, "copied\n"), me())
            .unwrap();
        chmod(&folder, 0o755);
        std::fs::rename(folder.join("d"), root.join("d.old")).unwrap();
        std::os::unix::fs::symlink(&hidden, folder.join("d")).unwrap();
        chmod(&folder, 0o555);
        let printed = printed_with(
            plan,
            "import os, sys\n\
             print(open(sys.argv[1]).read(), end='')\n\
             print(sorted(os.listdir(os.path.dirname(sys.argv[1]))))\n\
             print(os.path.exists(sys.argv[2]))\n",
            &[&target, &folder.join("d/inner")],
        );
        chmod(&folder, 0o755);

        assert_eq!(printed, "copied\n['50-a.conf']\nFalse\n");
    }

    #[test]
    fn an_entry_removed_before_the_start_leaves_the_copies_given() {
        if !available() {
            eprintln!("skipped: this kernel refuses user namespaces to this user");
            return;
        }
        // A `.dpkg-new` listed, then renamed into place by the very update #1542 is about.
        let temp = tempfile::tempdir().unwrap();
        let folder = temp.path().canonicalize().unwrap().join("x");
        std::fs::create_dir_all(folder.join("d")).unwrap();
        std::fs::write(folder.join("60-b.conf.dpkg-new"), "new\n").unwrap();
        let target = folder.join("50-a.conf");
        std::fs::write(&target, "real\n").unwrap();
        chmod(&folder, 0o555);
        let plan = plan(&[], &[], &[], None)
            .unwrap()
            .giving_owned(copy_of(&target, "copied\n"), me())
            .unwrap();
        chmod(&folder, 0o755);
        std::fs::remove_file(folder.join("60-b.conf.dpkg-new")).unwrap();
        std::fs::remove_dir(folder.join("d")).unwrap();
        chmod(&folder, 0o555);
        let printed = printed_with(plan, READ_AND_LIST, &[&target]);
        chmod(&folder, 0o755);

        assert_eq!(printed, "copied\n['50-a.conf']\n");
    }

    #[test]
    fn a_folder_over_the_limit_keeps_its_copies_and_is_said() {
        let temp = tempfile::tempdir().unwrap();
        let folder = temp.path().canonicalize().unwrap().join("x");
        std::fs::create_dir(&folder).unwrap();
        for n in 0..VIEW_ENTRIES_MAX {
            std::fs::write(folder.join(format!("{n}.conf")), "").unwrap();
        }
        let target = folder.join("50-a.conf");
        std::fs::write(&target, "read\n").unwrap();
        chmod(&folder, 0o555);
        let plan = plan(&[], &[], &[], None)
            .unwrap()
            .giving_owned(copy_of(&target, "read\n"), me())
            .unwrap();
        chmod(&folder, 0o755);

        assert!(plan.copies.views.is_empty());
        assert_eq!(plan.copies.files.len(), 1);
        assert_eq!(plan.copies.unviewed, vec![folder.clone()]);
        let said = unviewed_said(&plan.copies.unviewed).unwrap();
        assert!(said.contains(&folder.display().to_string()), "{said}");
    }
}
