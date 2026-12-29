//! The folders and files that are the user's alone, and how a file is opened without following a
//! link.
//!
//! On a Unix system the user's alone is the mode (`0700`, `0600`) and the owner. On Windows it is
//! the owner and the access list: a folder made here is open to the user, to the system and to the
//! machine's administrators, who can read everything anyway as `root` does, and to nobody else,
//! whatever its parent says; what is made in it takes the same rights. A folder that was there is
//! checked for the same: a right given to anyone else refuses it. What cannot be checked there is
//! what a program with the right to back up files reads, which no access list stops.

use std::fs::{File, OpenOptions};
use std::io;
use std::path::Path;

#[cfg(unix)]
use unix as system;
#[cfg(windows)]
use windows as system;

pub use system::{
    create_new, is_executable, is_link, make_folder, make_new_folder, options, owned_by_user,
    read_unfollowed, runs_by_name, sync_folder, user,
};

/// The folder of this user the system keeps for what lasts as long as their session, a program's
/// sockets first, where no variable names one. macOS has one by user (`/var/folders/…/0`), where
/// nobody else writes, short, and not the temporary folder, which it empties of what is not read for
/// a few days.
#[cfg(target_os = "macos")]
pub fn runtime_folder() -> Option<std::path::PathBuf> {
    use std::os::unix::ffi::OsStrExt as _;
    let mut buffer = [0u8; 1024];
    // SAFETY: the call writes at most the length it is given, its final NUL included.
    let length = unsafe {
        libc::confstr(
            libc::_CS_DARWIN_USER_DIR,
            buffer.as_mut_ptr().cast(),
            buffer.len(),
        )
    };
    let path = buffer.get(..length.checked_sub(1)?)?;
    Some(std::path::PathBuf::from(std::ffi::OsStr::from_bytes(path)))
        .filter(|path| path.is_absolute())
}

/// The folder of this user the system keeps for what lasts as long as their session, where no
/// variable names one: none that Flottille knows here.
#[cfg(not(target_os = "macos"))]
pub fn runtime_folder() -> Option<std::path::PathBuf> {
    None
}

/// The path of the open `file` as the system tells it (`F_GETPATH`).
#[cfg(target_os = "macos")]
fn told_path(file: std::os::fd::BorrowedFd<'_>) -> Option<std::path::PathBuf> {
    use std::os::fd::AsRawFd as _;
    use std::os::unix::ffi::OsStrExt as _;
    let mut buffer = [0u8; libc::PATH_MAX as usize];
    // SAFETY: the call writes a path of at most `PATH_MAX` bytes, its NUL included.
    if unsafe { libc::fcntl(file.as_raw_fd(), libc::F_GETPATH, buffer.as_mut_ptr()) } == -1 {
        return None;
    }
    let path = std::ffi::CStr::from_bytes_until_nul(&buffer).ok()?;
    let path = Path::new(std::ffi::OsStr::from_bytes(path.to_bytes()));
    path.is_absolute().then(|| path.to_owned())
}

/// The one path of the open folder `folder`, however it was reached: macOS has several to the same
/// (`/System/Volumes/Data/Users` is `/Users`, `/.vol/<disk>/<number>` any), and what is judged by
/// where it is must be judged by that one. `None` where a folder has no other path than those its
/// links make.
#[cfg(target_os = "macos")]
pub fn one_path(folder: std::os::fd::BorrowedFd<'_>) -> Option<std::path::PathBuf> {
    told_path(folder)
}

/// The one path of the open folder `folder`: none to tell here, where a folder has no other path than
/// those its links make.
#[cfg(all(unix, not(target_os = "macos")))]
pub fn one_path(_folder: std::os::fd::BorrowedFd<'_>) -> Option<std::path::PathBuf> {
    None
}

/// `path` with its links followed, by the one path of its folder ([`one_path`]).
#[cfg(unix)]
pub fn canonical(path: &Path) -> io::Result<std::path::PathBuf> {
    use std::os::fd::AsFd as _;
    let real = std::fs::canonicalize(path)?;
    if cfg!(target_os = "macos") {
        let folder = match (real.is_dir(), real.parent()) {
            (false, Some(folder)) => folder,
            _ => real.as_path(),
        };
        if let Some(one) = File::open(folder)
            .ok()
            .and_then(|open| one_path(open.as_fd()))
        {
            return Ok(match real.strip_prefix(folder) {
                Ok(name) if !name.as_os_str().is_empty() => one.join(name),
                _ => one,
            });
        }
    }
    Ok(real)
}

/// Whether `path` names what it finds by a number, whatever it is (`/.vol/<disk>/<number>` on macOS).
pub fn by_number(path: &Path) -> bool {
    cfg!(target_os = "macos") && crate::names::within(path, Path::new("/.vol"))
}

/// Whether what `name` finds in the open folder `folder` is there by that name, as the disk compares
/// them (`names::same_name`). When it is not, for a reason not known here (two names the disk
/// alone takes for one), the name says nothing of what it finds.
#[cfg(target_os = "macos")]
pub fn is_named(folder: std::os::fd::BorrowedFd<'_>, name: &std::ffi::OsStr) -> bool {
    use std::os::fd::{AsFd as _, AsRawFd as _, FromRawFd as _, OwnedFd};
    use std::os::unix::ffi::OsStrExt as _;
    use std::os::unix::fs::{DirEntryExt as _, MetadataExt as _};
    let Some(place) = told_path(folder) else {
        return false;
    };
    let Ok(asked) = std::ffi::CString::new(name.as_bytes()) else {
        return false;
    };
    // Neither read nor written, and a link itself.
    let flags = libc::O_EVTONLY | libc::O_SYMLINK | libc::O_NONBLOCK | libc::O_CLOEXEC;
    // SAFETY: an open folder and a C string; the descriptor is owned at once.
    let entry = unsafe {
        match libc::openat(folder.as_raw_fd(), asked.as_ptr(), flags) {
            -1 => None,
            entry => Some(OwnedFd::from_raw_fd(entry)),
        }
    };
    let told = entry.as_ref().and_then(|entry| told_path(entry.as_fd()));
    if let Some(told) = &told
        && told.parent() == Some(&place)
        && told
            .file_name()
            .is_some_and(|own| crate::names::same_name(own, name))
    {
        return true;
    }
    // One that may not be opened, or that has several names and was told by another.
    let Ok(found) = std::fs::symlink_metadata(place.join(name)) else {
        return false;
    };
    std::fs::read_dir(&place)
        .into_iter()
        .flatten()
        .flatten()
        .any(|entry| {
            entry.ino() == found.ino() && crate::names::same_name(&entry.file_name(), name)
        })
}

/// Whether what `name` finds in the open folder `folder` is there by that name: always here, where a
/// name finds what has it, letter for letter.
#[cfg(all(unix, not(target_os = "macos")))]
pub fn is_named(_folder: std::os::fd::BorrowedFd<'_>, _name: &std::ffi::OsStr) -> bool {
    true
}

/// Why the folder at `path` is not one the user alone may enter, as the end of a sentence that
/// begins with its path (`is not owned by you`); `None` when it is. A link is not followed.
pub fn folder_fault(path: &Path) -> io::Result<Option<String>> {
    if !std::fs::symlink_metadata(path)?.is_dir() {
        return Ok(Some("is not a folder".into()));
    }
    system::folder_fault(path)
}

/// Why the opened `file`, at `path`, is not one the user alone may read and write, as
/// [`folder_fault`] says it; `None` when it is.
pub fn file_fault(file: &File, path: &Path) -> io::Result<Option<String>> {
    if !file.metadata()?.is_file() {
        return Ok(Some("is not a file".into()));
    }
    system::file_fault(file, path)
}

#[cfg(unix)]
mod unix {
    use std::fs::Metadata;
    use std::os::unix::fs::{
        DirBuilderExt as _, MetadataExt as _, OpenOptionsExt as _, PermissionsExt as _,
    };

    use super::*;

    fn uid() -> u32 {
        // SAFETY: getuid has no precondition and cannot fail.
        unsafe { libc::getuid() }
    }

    /// What tells this user from the machine's others, plain enough for a file's name.
    pub fn user() -> io::Result<String> {
        Ok(uid().to_string())
    }

    /// Makes the folder `path`, and its missing parents, for the user alone; one that is there is
    /// left as it is.
    pub fn make_folder(path: &Path) -> io::Result<()> {
        std::fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(path)
    }

    /// Makes the folder `path` for the user alone, in a parent that is there: an error when
    /// anything has its name already, a link too.
    pub fn make_new_folder(path: &Path) -> io::Result<()> {
        std::fs::DirBuilder::new().mode(0o700).create(path)
    }

    pub(super) fn folder_fault(path: &Path) -> io::Result<Option<String>> {
        let metadata = std::fs::symlink_metadata(path)?;
        if metadata.uid() != uid() {
            return Ok(Some("is not owned by you".into()));
        }
        let mode = metadata.permissions().mode() & 0o777;
        Ok((mode & 0o077 != 0).then(|| {
            format!(
                "is open to other users (mode {mode:o}): make it yours only with `chmod 700 {}`",
                path.display()
            )
        }))
    }

    pub(super) fn file_fault(file: &File, path: &Path) -> io::Result<Option<String>> {
        let metadata = file.metadata()?;
        if metadata.uid() != uid() {
            return Ok(Some("is not owned by you".into()));
        }
        let mode = metadata.permissions().mode() & 0o777;
        Ok((mode & 0o077 != 0).then(|| {
            let open = if mode & 0o044 != 0 {
                "readable"
            } else {
                "writable"
            };
            format!(
                "is {open} by others (mode {mode:o}): a private key is yours only; make it so \
                 with `chmod 600 {}`",
                path.display()
            )
        }))
    }

    /// Whether what is at `path` belongs to the user; a link is not followed.
    pub fn owned_by_user(path: &Path) -> bool {
        std::fs::symlink_metadata(path).is_ok_and(|metadata| metadata.uid() == uid())
    }

    /// How a file of Flottille's own is opened to be written: one it makes is the user's alone.
    pub fn options() -> OpenOptions {
        let mut options = OpenOptions::new();
        options.mode(0o600);
        options
    }

    /// Makes the file `path` for the user alone, to write it: an error when anything has its name
    /// already, a link too.
    pub fn create_new(path: &Path) -> io::Result<File> {
        options()
            .write(true)
            .create_new(true)
            .custom_flags(libc::O_NOFOLLOW | libc::O_CLOEXEC)
            .open(path)
    }

    /// Opens `path` to read it, unless it is a link ([`is_link`]). Opening a pipe or a device
    /// never waits; on a file, `O_NONBLOCK` changes nothing.
    pub fn read_unfollowed(path: &Path) -> io::Result<File> {
        OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NOFOLLOW | libc::O_CLOEXEC | libc::O_NONBLOCK)
            .open(path)
    }

    /// Whether [`read_unfollowed`] refused what is a link.
    pub fn is_link(error: &io::Error) -> bool {
        error.raw_os_error() == Some(libc::ELOOP)
    }

    /// The entries of the folder `path` durable, as a file's bytes are once synced.
    pub fn sync_folder(path: &Path) -> io::Result<()> {
        File::open(path)?.sync_all()
    }

    /// Whether the file's rights say it is a program.
    pub fn is_executable(metadata: &Metadata) -> bool {
        metadata.permissions().mode() & 0o111 != 0
    }

    /// The extension by which this system runs the file at `path`, whatever its rights say.
    #[cfg(not(target_os = "macos"))]
    pub fn runs_by_name(_path: &Path) -> Option<String> {
        None
    }

    /// The extension by which this system runs the file at `path`, whatever its rights say.
    #[cfg(target_os = "macos")]
    pub fn runs_by_name(path: &Path) -> Option<String> {
        let extension = path.extension()?.to_string_lossy().to_lowercase();
        RUN.contains(&extension.as_str()).then_some(extension)
    }

    /// What macOS runs, installs, mounts or connects to when it opens it, with no execute bit: what
    /// Chromium asks about before it opens a download there (`download_file_types.asciipb`, its
    /// level `ALLOW_ON_USER_GESTURE`), and those it leaves out: a profile of the Terminal, which
    /// holds a command (`terminal`), the other kinds of locations (`url`, `vncloc`…), and the
    /// packages that are code (`app`, `prefPane`, `saver`…).
    #[cfg(target_os = "macos")]
    const RUN: &[&str] = &[
        "action",
        "afploc",
        "app",
        "appex",
        "applescript",
        "as",
        "atloc",
        "bash",
        "bundle",
        "caction",
        "cdr",
        "class",
        "command",
        "configprofile",
        "cpgz",
        "crx",
        "csh",
        "dart",
        "dc42",
        "definition",
        "diskcopy42",
        "dmg",
        "dmgpart",
        "dvdr",
        "dylib",
        "efi",
        "fileloc",
        "ftploc",
        "img",
        "imgpart",
        "inetloc",
        "internetconnect",
        "iso",
        "jar",
        "jnlp",
        "kext",
        "ksh",
        "mailloc",
        "mobileconfig",
        "mpkg",
        "ndif",
        "networkconnect",
        "osas",
        "osax",
        "oxt",
        "pax",
        "pkg",
        "pl",
        "plugin",
        "prefpane",
        "py",
        "pyc",
        "pyd",
        "pyo",
        "pyw",
        "pyz",
        "pyzw",
        "qlgenerator",
        "rb",
        "saver",
        "scpt",
        "scptd",
        "seplugin",
        "service",
        "sh",
        "shar",
        "smi",
        "sparsebundle",
        "sparseimage",
        "spl",
        "swf",
        "tcsh",
        "terminal",
        "toast",
        "tool",
        "udif",
        "url",
        "vncloc",
        "wdgt",
        "webloc",
        "wflow",
        "workflow",
        "xip",
        "xpc",
        "zsh",
    ];
}

#[cfg(windows)]
mod windows {
    use std::fs::Metadata;
    use std::os::windows::fs::OpenOptionsExt as _;
    use std::os::windows::io::AsRawHandle as _;

    use windows_sys::Win32::Foundation::{ERROR_STOPPED_ON_SYMLINK, HANDLE};
    use windows_sys::Win32::Security::Authorization::{
        ConvertStringSecurityDescriptorToSecurityDescriptorW, GetSecurityInfo, SDDL_REVISION_1,
        SE_FILE_OBJECT,
    };
    use windows_sys::Win32::Security::{
        ACCESS_ALLOWED_ACE, DACL_SECURITY_INFORMATION, GetAce, OWNER_SECURITY_INFORMATION,
        SECURITY_ATTRIBUTES,
    };
    use windows_sys::Win32::Storage::FileSystem::{
        CreateDirectoryW, FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT,
        FILE_READ_ATTRIBUTES, FILE_SHARE_READ, FILE_SHARE_WRITE, READ_CONTROL,
    };
    use windows_sys::Win32::System::SystemServices::{
        ACCESS_ALLOWED_ACE_TYPE, ACCESS_DENIED_ACE_TYPE,
    };

    use super::*;
    use crate::windows::{Local, sid_text, wide};

    /// The system itself, and the machine's administrators.
    const MACHINE: [&str; 2] = ["S-1-5-18", "S-1-5-32-544"];

    /// What tells this user from the machine's others, plain enough for a file's name.
    pub fn user() -> io::Result<String> {
        crate::windows::user()
    }

    /// Makes the folder `path`, and its missing parents, for the user alone; one that is there is
    /// left as it is.
    pub fn make_folder(path: &Path) -> io::Result<()> {
        if path.is_dir() {
            return Ok(());
        }
        if let Some(parent) = path
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
        {
            make_folder(parent)?;
        }
        match make_new_folder(path) {
            // Made meanwhile by another process.
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists && path.is_dir() => Ok(()),
            made => made,
        }
    }

    /// Makes the folder `path` for the user alone, in a parent that is there: an error when
    /// anything has its name already, a link too.
    pub fn make_new_folder(path: &Path) -> io::Result<()> {
        // Protected (`P`): nothing is taken from its parent. Whole rights (`FA`) to each, which
        // what is made inside takes too (`OICI`).
        let rights: String = [user()?.as_str(), MACHINE[0], MACHINE[1]]
            .iter()
            .map(|sid| format!("(A;OICI;FA;;;{sid})"))
            .collect();
        let rights = wide(Path::new(&format!("D:P{rights}")))?;
        let path = wide(path)?;
        let mut descriptor = std::ptr::null_mut();
        // SAFETY: the text ends with a zero; the descriptor it fills is freed once.
        let read = unsafe {
            ConvertStringSecurityDescriptorToSecurityDescriptorW(
                rights.as_ptr(),
                SDDL_REVISION_1,
                &mut descriptor,
                std::ptr::null_mut(),
            )
        };
        if read == 0 {
            return Err(io::Error::last_os_error());
        }
        let descriptor = Local(descriptor);
        let attributes = SECURITY_ATTRIBUTES {
            nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: descriptor.0,
            bInheritHandle: 0,
        };
        // SAFETY: the path ends with a zero, and the descriptor outlives the call.
        match unsafe { CreateDirectoryW(path.as_ptr(), &attributes) } {
            0 => Err(io::Error::last_os_error()),
            _ => Ok(()),
        }
    }

    /// Who may use what `handle` is opened on.
    struct Rights {
        /// Its owner is the user, or the machine's own.
        ours: bool,
        /// Somebody else who has a right on it.
        other: Option<String>,
    }

    /// The rights of what `handle`, opened with `READ_CONTROL`, is opened on.
    fn rights(handle: HANDLE) -> io::Result<Rights> {
        let user = user()?;
        let (mut owner, mut list, mut descriptor) = (
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
        );
        // SAFETY: the handle is open; what is filled points into the descriptor, freed at the end.
        let failed = unsafe {
            GetSecurityInfo(
                handle,
                SE_FILE_OBJECT,
                OWNER_SECURITY_INFORMATION | DACL_SECURITY_INFORMATION,
                &mut owner,
                std::ptr::null_mut(),
                &mut list,
                std::ptr::null_mut(),
                &mut descriptor,
            )
        };
        if failed != 0 {
            return Err(io::Error::from_raw_os_error(failed as i32));
        }
        let _descriptor = Local(descriptor);
        let trusted = |sid: &str| sid == user || MACHINE.contains(&sid);
        // SAFETY: Windows gave an owner's valid SID, which lives as the descriptor does.
        let ours = trusted(&unsafe { sid_text(owner) }?);
        if list.is_null() {
            // No list at all: everyone has every right.
            return Ok(Rights {
                ours,
                other: Some("S-1-1-0".into()),
            });
        }
        // SAFETY: the list is a valid one, which lives as the descriptor does.
        for at in 0..u32::from(unsafe { (*list).AceCount }) {
            let mut entry = std::ptr::null_mut();
            // SAFETY: `at` is one of the list's entries.
            if unsafe { GetAce(list, at, &mut entry) } == 0 {
                return Err(io::Error::last_os_error());
            }
            let entry = entry.cast::<ACCESS_ALLOWED_ACE>();
            // SAFETY: every entry begins with this header.
            let kind = u32::from(unsafe { (*entry).Header.AceType });
            if kind == ACCESS_DENIED_ACE_TYPE {
                continue;
            }
            if kind != ACCESS_ALLOWED_ACE_TYPE {
                return Err(io::Error::other(format!(
                    "its access list has an entry of kind {kind}, which Flottille does not read"
                )));
            }
            // SAFETY: an entry of this kind holds a valid SID, which begins at `SidStart`.
            let sid = unsafe { sid_text((&raw mut (*entry).SidStart).cast()) }?;
            // Its owner, whoever makes a thing in it (`S-1-3-…`), and an application package
            // (`S-1-15-…`), whose right counts only for a program of a user who has it too.
            if !trusted(&sid)
                && !matches!(sid.as_str(), "S-1-3-0" | "S-1-3-4")
                && !sid.starts_with("S-1-15-")
            {
                return Ok(Rights {
                    ours,
                    other: Some(sid),
                });
            }
        }
        Ok(Rights { ours, other: None })
    }

    /// What is at `path`, a file or a folder, opened for its rights only; a link is not followed.
    fn for_its_rights(path: &Path) -> io::Result<File> {
        OpenOptions::new()
            .access_mode(READ_CONTROL | FILE_READ_ATTRIBUTES)
            .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
            .open(path)
    }

    fn fault(rights: Rights, path: &Path) -> Option<String> {
        if !rights.ours {
            return Some("is not owned by you".into());
        }
        rights.other.map(|sid| {
            format!(
                "is open to other users ({sid}): make it yours only with \
                 `icacls \"{}\" /inheritance:d /remove *{sid}`",
                path.display()
            )
        })
    }

    pub(super) fn folder_fault(path: &Path) -> io::Result<Option<String>> {
        Ok(fault(rights(for_its_rights(path)?.as_raw_handle())?, path))
    }

    pub(super) fn file_fault(file: &File, path: &Path) -> io::Result<Option<String>> {
        Ok(fault(rights(file.as_raw_handle())?, path))
    }

    /// Whether what is at `path` belongs to the user; a link is not followed.
    pub fn owned_by_user(path: &Path) -> bool {
        for_its_rights(path)
            .and_then(|opened| rights(opened.as_raw_handle()))
            .is_ok_and(|rights| rights.ours)
    }

    /// How a file of Flottille's own is opened to be written: one it makes takes the rights of its
    /// folder.
    pub fn options() -> OpenOptions {
        OpenOptions::new()
    }

    /// Makes the file `path` with the rights of its folder, to write it: an error when anything
    /// has its name already, a link too (std opens none to make a new file).
    pub fn create_new(path: &Path) -> io::Result<File> {
        options().write(true).create_new(true).open(path)
    }

    /// Opens `path` to read it, unless it is a link ([`is_link`]).
    pub fn read_unfollowed(path: &Path) -> io::Result<File> {
        // Held, so that nothing takes its place, while it is opened as any file is: a file kept
        // online only is fetched by an open that follows, never by this one.
        let held = OpenOptions::new()
            .read(true)
            .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE)
            .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
            .open(path)?;
        if held.metadata()?.is_symlink() {
            return Err(io::Error::from_raw_os_error(
                ERROR_STOPPED_ON_SYMLINK as i32,
            ));
        }
        File::open(path)
    }

    /// Whether [`read_unfollowed`] refused what is a link.
    pub fn is_link(error: &io::Error) -> bool {
        error.raw_os_error() == Some(ERROR_STOPPED_ON_SYMLINK as i32)
    }

    /// The entries of the folder `path` durable, as a file's bytes are once synced.
    pub fn sync_folder(path: &Path) -> io::Result<()> {
        OpenOptions::new()
            .write(true)
            .custom_flags(FILE_FLAG_BACKUP_SEMANTICS)
            .open(path)?
            .sync_all()
    }

    /// Whether the file's rights say it is a program: Windows tells one by its name alone
    /// ([`runs_by_name`]).
    pub fn is_executable(_metadata: &Metadata) -> bool {
        false
    }

    /// What Windows runs, installs or lets a file set, when it opens it: what Chromium asks about
    /// before it opens a download there (`download_file_types.asciipb`, its levels
    /// `ALLOW_ON_USER_GESTURE` and `DANGEROUS`), but its plain text (`cfg`, `ini`, `xml`, `xsd`,
    /// `xsl`), and those it leaves out that Windows installs, mounts, connects to or takes its
    /// settings from (`appinstaller`, `msu`, `ppkg`, `vsto`, `wsb`, `rdp`, a disk, a theme).
    const RUN: &[&str] = &[
        "accda",
        "accdb",
        "accde",
        "accdr",
        "ad",
        "ade",
        "adp",
        "app",
        "appinstaller",
        "application",
        "appref-ms",
        "appx",
        "appxbundle",
        "asp",
        "asx",
        "bas",
        "bash",
        "bat",
        "bgi",
        "cer",
        "chi",
        "chm",
        "class",
        "cmd",
        "com",
        "cpi",
        "cpl",
        "crt",
        "crx",
        "csh",
        "der",
        "deskthemepack",
        "diagcab",
        "diagcfg",
        "diagpkg",
        "dll",
        "drv",
        "efi",
        "eml",
        "exe",
        "fon",
        "fxp",
        "gadget",
        "grp",
        "hlp",
        "hta",
        "htt",
        "img",
        "inf",
        "ins",
        "inx",
        "iqy",
        "iso",
        "isp",
        "isu",
        "jar",
        "jnlp",
        "job",
        "js",
        "jse",
        "ksh",
        "library-ms",
        "lnk",
        "local",
        "mad",
        "maf",
        "mag",
        "mam",
        "manifest",
        "maq",
        "mar",
        "mas",
        "mat",
        "mau",
        "mav",
        "maw",
        "mda",
        "mdb",
        "mde",
        "mdt",
        "mdw",
        "mdz",
        "mht",
        "mhtml",
        "mmc",
        "mof",
        "msc",
        "msg",
        "msh",
        "msh1",
        "msh1xml",
        "msh2",
        "msh2xml",
        "mshxml",
        "msi",
        "msix",
        "msixbundle",
        "msp",
        "mst",
        "msu",
        "ocx",
        "ops",
        "oxt",
        "paf",
        "partial",
        "pcd",
        "pif",
        "pl",
        "plg",
        "ppkg",
        "prf",
        "prg",
        "ps1",
        "ps1xml",
        "ps2",
        "ps2xml",
        "psc1",
        "psc2",
        "psm1",
        "pst",
        "py",
        "pyc",
        "pyd",
        "pyo",
        "pyw",
        "pyz",
        "pyzw",
        "rb",
        "rdp",
        "reg",
        "rels",
        "rgs",
        "scf",
        "scr",
        "sct",
        "search-ms",
        "settingcontent-ms",
        "sh",
        "shar",
        "shb",
        "shs",
        "slk",
        "spl",
        "swf",
        "sys",
        "tcsh",
        "theme",
        "themepack",
        "u3p",
        "url",
        "vb",
        "vbe",
        "vbs",
        "vbscript",
        "vdx",
        "vhd",
        "vhdx",
        "vsd",
        "vsdm",
        "vsdx",
        "vsmacros",
        "vss",
        "vssm",
        "vssx",
        "vst",
        "vstm",
        "vsto",
        "vstx",
        "vsw",
        "vsx",
        "vtx",
        "website",
        "ws",
        "wsb",
        "wsc",
        "wsf",
        "wsh",
        "xbap",
        "xll",
        "xnk",
        "xrm-ms",
    ];

    /// The extension by which this system runs the file at `path`, read as Windows reads a name:
    /// without the dots and the spaces it ends with. A name with a `:` names another stream of a
    /// file (`a.hta::$DATA` is `a.hta`): none is opened.
    pub fn runs_by_name(path: &Path) -> Option<String> {
        let name = path.file_name()?.to_string_lossy().to_lowercase();
        let extension = |name: &str| {
            let (_, extension) = name.trim_end_matches(['.', ' ']).rsplit_once('.')?;
            Some(extension.to_owned())
        };
        if name.contains(':') {
            return Some(extension(&name).unwrap_or(name));
        }
        extension(&name).filter(|extension| RUN.contains(&extension.as_str()))
    }
}

#[cfg(test)]
mod tests {
    use std::io::{Read as _, Write as _};

    use super::*;
    use crate::testing::{link, open_to_all};

    #[test]
    fn a_private_folder_is_made_and_found_private() {
        let root = tempfile::tempdir().unwrap();
        let folder = root.path().join("a/b");
        make_folder(&folder).unwrap();
        assert_eq!(folder_fault(&folder).unwrap(), None);
        assert_eq!(folder_fault(&root.path().join("a")).unwrap(), None);
        assert!(owned_by_user(&folder));
        // There already: left as it is.
        make_folder(&folder).unwrap();
        let there = make_new_folder(&folder).unwrap_err();
        assert_eq!(there.kind(), io::ErrorKind::AlreadyExists);
    }

    #[test]
    fn a_folder_open_to_others_is_found_so_and_closed_by_the_command_it_says() {
        let root = tempfile::tempdir().unwrap();
        let folder = root.path().join("own");
        make_folder(&folder).unwrap();
        open_to_all(&folder);
        let fault = folder_fault(&folder).unwrap().unwrap();
        assert!(fault.starts_with("is open to other users ("), "{fault}");
        let command = fault.split('`').nth(1).unwrap();
        #[cfg(unix)]
        let ran = std::process::Command::new("sh")
            .arg("-c")
            .arg(command)
            .status();
        #[cfg(windows)]
        let ran = {
            use std::os::windows::process::CommandExt as _;
            std::process::Command::new("cmd")
                .raw_arg(format!("/c {command}"))
                .status()
        };
        assert!(ran.unwrap().success(), "{command}");
        assert_eq!(folder_fault(&folder).unwrap(), None);
    }

    #[test]
    fn a_link_or_a_file_in_place_of_the_folder_is_no_folder() {
        let root = tempfile::tempdir().unwrap();
        let (real, at) = (root.path().join("real"), root.path().join("link"));
        make_folder(&real).unwrap();
        if link(&real, &at) {
            assert_eq!(
                folder_fault(&at).unwrap().as_deref(),
                Some("is not a folder")
            );
            assert!(make_new_folder(&at).is_err());
        }
        let file = root.path().join("file");
        std::fs::write(&file, "x").unwrap();
        assert_eq!(
            folder_fault(&file).unwrap().as_deref(),
            Some("is not a folder")
        );
    }

    #[test]
    fn a_private_file_is_made_once_and_found_private() {
        let root = tempfile::tempdir().unwrap();
        let folder = root.path().join("own");
        make_folder(&folder).unwrap();
        let path = folder.join("key");
        create_new(&path).unwrap().write_all(b"seed").unwrap();
        assert!(create_new(&path).is_err(), "never written over");
        sync_folder(&folder).unwrap();
        let mut file = read_unfollowed(&path).unwrap();
        assert_eq!(file_fault(&file, &path).unwrap(), None);
        let mut read = String::new();
        file.read_to_string(&mut read).unwrap();
        assert_eq!(read, "seed");

        let log = folder.join("log");
        for line in ["a", "b"] {
            let mut log = options().create(true).append(true).open(&log).unwrap();
            log.write_all(line.as_bytes()).unwrap();
        }
        let log_file = File::open(&log).unwrap();
        assert_eq!(file_fault(&log_file, &log).unwrap(), None);
        assert_eq!(std::fs::read_to_string(&log).unwrap(), "ab");
    }

    #[test]
    fn a_link_is_not_read_through() {
        let root = tempfile::tempdir().unwrap();
        let (real, at) = (root.path().join("real"), root.path().join("link"));
        std::fs::write(&real, "x").unwrap();
        if link(&real, &at) {
            assert!(is_link(&read_unfollowed(&at).unwrap_err()));
            assert!(create_new(&at).is_err());
        }
        let absent = read_unfollowed(&root.path().join("none")).unwrap_err();
        assert_eq!(absent.kind(), io::ErrorKind::NotFound);
        assert!(!is_link(&absent));
    }

    #[cfg(windows)]
    #[test]
    fn windows_runs_a_file_by_its_name_whatever_ends_it() {
        for name in [
            "a.exe",
            "b.HTA",
            "c.js. .",
            "notes.txt.lnk",
            "d.pyc",
            "e.pyzw",
            "f.wsb",
            "g.msu",
            "h.vsto",
            "i.ppkg",
            "x.hta::$DATA",
            "notes.txt:hidden",
        ] {
            assert!(runs_by_name(Path::new(name)).is_some(), "{name}");
        }
        for name in ["a.txt", "exe", "report.pdf."] {
            assert_eq!(runs_by_name(Path::new(name)), None, "{name}");
        }
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn macos_runs_a_file_by_its_name_with_no_execute_bit() {
        for name in [
            "a.terminal",
            "b.Command",
            "c.tool",
            "d.workflow",
            "e.inetloc",
            "f.webloc",
            "g.prefPane",
        ] {
            assert!(runs_by_name(Path::new(name)).is_some(), "{name}");
        }
        for name in ["a.txt", "terminal", "report.pdf"] {
            assert_eq!(runs_by_name(Path::new(name)), None, "{name}");
        }
    }
}
