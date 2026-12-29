//! The processes of macOS: `libproc` and `sysctl`, which need no right for the user's own
//! processes. There is no pidfd and no subreaper: what replaces each says how it is weaker.

use std::ffi::{CStr, c_int, c_void};
use std::io;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::os::unix::ffi::OsStrExt as _;
use std::path::PathBuf;
use std::sync::OnceLock;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use super::{Listener, Process};

/// The ids of every process of this machine.
pub fn all() -> Vec<u32> {
    let mut pids: Vec<libc::pid_t> = vec![0; 1024];
    loop {
        let bytes = size_of_val(pids.as_slice()) as c_int;
        // SAFETY: the call writes at most `bytes` bytes of the vector.
        let count = unsafe { libc::proc_listallpids(pids.as_mut_ptr().cast(), bytes) };
        let count = usize::try_from(count).unwrap_or(0);
        // A full list may have been cut.
        if count < pids.len() {
            pids.truncate(count);
            break;
        }
        pids = vec![0; pids.len() * 2];
    }
    pids.into_iter()
        .filter_map(|pid| u32::try_from(pid).ok())
        .filter(|pid| *pid > 0)
        .collect()
}

/// What `proc_pidinfo` says of `id`, as `flavor` asks it; `None` when it does not.
///
/// # Safety
///
/// `T` is the structure of numbers `flavor` answers with, for which all zeros is a value.
unsafe fn told<T>(id: libc::pid_t, flavor: c_int) -> Option<T> {
    // SAFETY: the caller's.
    let mut info: T = unsafe { std::mem::zeroed() };
    let size = size_of::<T>() as c_int;
    // SAFETY: the call writes at most `size` bytes. Its argument 1 asks for one that ended too.
    let read = unsafe { libc::proc_pidinfo(id, flavor, 1, (&raw mut info).cast::<c_void>(), size) };
    (read == size).then_some(info)
}

/// The process `pid`, one that ended and waits for its parent included; `None` once it is gone. Its
/// start is in microseconds since 1970, as the clock said then. Of another user's (`launchd`,
/// `login`), macOS tells neither the start, which is 0 then, nor the terminal.
pub fn read(pid: u32) -> Option<Process> {
    let id = libc::pid_t::try_from(pid).ok().filter(|pid| *pid > 0)?;
    // SAFETY: getsid has no memory precondition.
    let session = unsafe { libc::getsid(id) };
    // SAFETY: the structure of that flavor.
    let Some(info) = (unsafe { told::<libc::proc_bsdinfo>(id, libc::PROC_PIDTBSDINFO) }) else {
        // SAFETY: the same.
        let info: libc::proc_bsdshortinfo = unsafe { told(id, libc::PROC_PIDT_SHORTBSDINFO) }?;
        return Some(Process {
            ended: info.pbsi_status == libc::SZOMB,
            parent: info.pbsi_ppid,
            group: info.pbsi_pgid,
            session: u32::try_from(session).unwrap_or(0),
            terminal: false,
            started: 0,
        });
    };
    Some(Process {
        ended: info.pbi_status == libc::SZOMB,
        parent: info.pbi_ppid,
        group: info.pbi_pgid,
        session: u32::try_from(session).unwrap_or(0),
        terminal: info.e_tdev != 0 && info.e_tdev != u32::MAX,
        started: info.pbi_start_tvsec * 1_000_000 + info.pbi_start_tvusec,
    })
}

/// The children of `pid`.
pub fn children(pid: u32) -> Vec<u32> {
    all()
        .into_iter()
        .filter(|child| read(*child).is_some_and(|process| process.parent == pid))
        .collect()
}

/// What the kernel keeps of how `pid` was started (`KERN_PROCARGS2`): the number of its words, the
/// path of its program, its words, then its environment.
fn started_with(pid: u32) -> Option<(usize, Vec<u8>)> {
    let id = c_int::try_from(pid).ok()?;
    let mut size: libc::size_t = size_of::<c_int>();
    let mut most = [libc::CTL_KERN, libc::KERN_ARGMAX];
    let mut bytes: c_int = 0;
    // SAFETY: the name has two numbers, and the answer is one.
    let asked = unsafe {
        libc::sysctl(
            most.as_mut_ptr(),
            2,
            (&raw mut bytes).cast(),
            &mut size,
            std::ptr::null_mut(),
            0,
        )
    };
    if asked != 0 {
        return None;
    }
    let mut buffer = vec![0u8; usize::try_from(bytes).ok()?];
    let mut size = buffer.len();
    let mut name = [libc::CTL_KERN, libc::KERN_PROCARGS2, id];
    // SAFETY: the name has three numbers, and the call writes at most `size` bytes.
    let asked = unsafe {
        libc::sysctl(
            name.as_mut_ptr(),
            3,
            buffer.as_mut_ptr().cast(),
            &mut size,
            std::ptr::null_mut(),
            0,
        )
    };
    if asked != 0 {
        return None;
    }
    buffer.truncate(size);
    let count = c_int::from_ne_bytes(buffer.get(..4)?.try_into().ok()?);
    let count = usize::try_from(count).ok()?;
    let rest = &buffer[4..];
    // The path, then the NULs that align what follows.
    let path = rest.iter().position(|byte| *byte == 0)?;
    let words = rest[path..].iter().position(|byte| *byte != 0)?;
    Some((count, rest[path + words..].to_vec()))
}

/// Where the environment begins in what follows the path of the program: after `count` words.
fn environment_at(count: usize, kept: &[u8]) -> usize {
    let ends = kept.iter().enumerate().filter(|(_, byte)| **byte == 0);
    match count {
        0 => 0,
        count => ends
            .map(|(at, _)| at + 1)
            .nth(count - 1)
            .unwrap_or(kept.len()),
    }
}

/// The words `pid` was started with, its program first, each ended by a NUL; `None` when it is gone
/// or another user's.
pub fn arguments(pid: u32) -> Option<Vec<u8>> {
    let (count, mut kept) = started_with(pid)?;
    kept.truncate(environment_at(count, &kept));
    Some(kept)
}

/// The environment `pid` started with, each `NAME=value` ended by a NUL; `None` when it is gone or
/// another user's. Empty for a program of the system's own (`/bin/sleep`), whose environment macOS
/// tells nobody.
pub fn environment(pid: u32) -> Option<Vec<u8>> {
    let (count, mut kept) = started_with(pid)?;
    Some(kept.split_off(environment_at(count, &kept)))
}

/// The program file `pid` runs.
pub fn program(pid: u32) -> Option<PathBuf> {
    let mut buffer = [0u8; libc::PROC_PIDPATHINFO_MAXSIZE as usize];
    // SAFETY: the call writes at most the length it is given.
    let length = unsafe {
        libc::proc_pidpath(
            c_int::try_from(pid).ok()?,
            buffer.as_mut_ptr().cast(),
            buffer.len() as u32,
        )
    };
    let path = buffer
        .get(..usize::try_from(length).ok()?)
        .filter(|path| !path.is_empty())?;
    Some(PathBuf::from(std::ffi::OsStr::from_bytes(path)))
}

/// Whether `pid` is an application, which shows windows: its program is in a bundle
/// (`….app/Contents/MacOS/`). One that cannot be read counts as one.
pub fn shows_windows(pid: u32) -> bool {
    program(pid).is_none_or(|program| program.to_string_lossy().contains(".app/Contents/MacOS/"))
}

/// This boot's id (`kern.bootsessionuuid`), empty when it cannot be read: a pid and a start time
/// say nothing of a process of another boot.
pub fn boot() -> &'static str {
    static BOOT: OnceLock<String> = OnceLock::new();
    BOOT.get_or_init(|| {
        let mut buffer = [0u8; 64];
        let mut size = buffer.len();
        // SAFETY: a C string, and at most `size` bytes written.
        let asked = unsafe {
            libc::sysctlbyname(
                c"kern.bootsessionuuid".as_ptr(),
                buffer.as_mut_ptr().cast(),
                &mut size,
                std::ptr::null_mut(),
                0,
            )
        };
        match asked {
            0 => CStr::from_bytes_until_nul(&buffer)
                .ok()
                .and_then(|id| id.to_str().ok())
                .unwrap_or_default()
                .to_owned(),
            _ => String::new(),
        }
    })
}

/// How long a process that started at `started` has run.
pub fn age(started: u64) -> Option<Duration> {
    let now = SystemTime::now().duration_since(UNIX_EPOCH).ok()?;
    Some(now.saturating_sub(Duration::from_micros(started)))
}

/// Nothing to ask for: macOS gives what a process leaves behind to `launchd` alone. One that
/// detached is no longer a descendant of this process, and is known by its environment.
pub fn adopt_orphans() -> io::Result<()> {
    Ok(())
}

/// A process, by its id and its start. macOS has no descriptor to signal one through: its start is
/// read again right before each signal, and an id is given again only once all the others were.
pub struct Handle {
    pid: u32,
    started: u64,
}

impl Handle {
    /// `None` when no process has this id any more.
    pub fn open(pid: u32) -> io::Result<Option<Handle>> {
        Ok(read(pid).map(|process| Handle {
            pid,
            started: process.started,
        }))
    }

    /// `signal` to the process: to nobody once it ended.
    pub fn signal(&self, signal: c_int) {
        if !self.ended() {
            // SAFETY: kill has no memory precondition; the id is one process's, above 0.
            unsafe { libc::kill(self.pid as libc::pid_t, signal) };
        }
    }

    /// Whether it ended.
    pub fn ended(&self) -> bool {
        read(self.pid).is_none_or(|now| now.ended || now.started != self.started)
    }
}

/// `struct socket_fdinfo` of `<sys/proc_info.h>`, which `libc` does not have, and where in it is
/// what is read here: the socket's own address in the kernel, its kind, then for a TCP one its
/// local port and address, which family they are of, and its state.
mod socket {
    pub const SIZE: usize = 792;
    pub const ASKED: std::ffi::c_int = 3;
    pub const ITSELF: usize = 24 + 136;
    pub const KIND: usize = 24 + 232;
    const TCP: usize = 24 + 240;
    pub const PORT: usize = TCP + 4;
    pub const FAMILY: usize = TCP + 24;
    pub const ADDRESS: usize = TCP + 48;
    pub const STATE: usize = TCP + 80;
    pub const KIND_TCP: u32 = 2;
    pub const FAMILY_V6: u8 = 2;
    pub const LISTENS: u32 = 1;
}

/// The sockets `pid` has open, as [`socket`] lays each out; none of another user's process.
fn sockets(pid: u32) -> Vec<[u8; socket::SIZE]> {
    let Ok(id) = c_int::try_from(pid) else {
        return Vec::new();
    };
    // SAFETY: with no buffer the call only answers the size one needs.
    let size = unsafe { libc::proc_pidinfo(id, libc::PROC_PIDLISTFDS, 0, std::ptr::null_mut(), 0) };
    let Some(count) = usize::try_from(size)
        .ok()
        .map(|size| size / size_of::<libc::proc_fdinfo>())
        .filter(|count| *count > 0)
    else {
        return Vec::new();
    };
    // SAFETY: an all-zero structure of numbers is a valid one.
    let mut fds: Vec<libc::proc_fdinfo> = (0..count + 16)
        .map(|_| unsafe { std::mem::zeroed() })
        .collect();
    // SAFETY: the call writes at most the size of the vector.
    let written = unsafe {
        libc::proc_pidinfo(
            id,
            libc::PROC_PIDLISTFDS,
            0,
            fds.as_mut_ptr().cast(),
            size_of_val(fds.as_slice()) as c_int,
        )
    };
    fds.truncate(usize::try_from(written).unwrap_or(0) / size_of::<libc::proc_fdinfo>());
    fds.iter()
        .filter(|fd| fd.proc_fdtype == libc::PROX_FDTYPE_SOCKET as u32)
        .filter_map(|fd| {
            let mut info = [0u8; socket::SIZE];
            // SAFETY: the call writes at most the size of the buffer.
            let written = unsafe {
                libc::proc_pidfdinfo(
                    id,
                    fd.proc_fd,
                    socket::ASKED,
                    info.as_mut_ptr().cast(),
                    socket::SIZE as c_int,
                )
            };
            (written == socket::SIZE as c_int).then_some(info)
        })
        .collect()
}

fn number<const N: usize>(info: &[u8; socket::SIZE], at: usize) -> [u8; N] {
    let mut bytes = [0; N];
    bytes.copy_from_slice(&info[at..at + N]);
    bytes
}

fn listener(info: &[u8; socket::SIZE]) -> Option<Listener> {
    let word = |at| u32::from_ne_bytes(number(info, at));
    if word(socket::KIND) != socket::KIND_TCP || word(socket::STATE) != socket::LISTENS {
        return None;
    }
    let address: [u8; 16] = number(info, socket::ADDRESS);
    Some(Listener {
        address: match info[socket::FAMILY] & socket::FAMILY_V6 {
            0 => IpAddr::from(Ipv4Addr::new(
                address[12],
                address[13],
                address[14],
                address[15],
            )),
            _ => Ipv6Addr::from(address).into(),
        },
        // In the network's order, in the low half of the number.
        port: u16::from_be(word(socket::PORT) as u16),
        socket: u64::from_ne_bytes(number(info, socket::ITSELF)),
    })
}

/// The listening TCP sockets of the user's own processes: those of another user, a service of the
/// system's, are told to root alone.
pub fn listeners() -> Vec<Listener> {
    all()
        .into_iter()
        .flat_map(sockets)
        .filter_map(|info| listener(&info))
        .collect()
}

/// The sockets `pid` has open, each by its own address in the kernel.
pub fn open_sockets(pid: u32) -> Vec<u64> {
    sockets(pid)
        .iter()
        .map(|info| u64::from_ne_bytes(number(info, socket::ITSELF)))
        .collect()
}
