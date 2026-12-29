//! The processes of Linux: `/proc`, and pidfds.

use std::io;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::os::fd::{AsRawFd as _, FromRawFd as _, OwnedFd};
use std::path::PathBuf;
use std::sync::OnceLock;
use std::time::Duration;

use super::{Listener, Process};

/// The ids of every process of this machine.
pub fn all() -> Vec<u32> {
    let Ok(entries) = std::fs::read_dir("/proc") else {
        return Vec::new();
    };
    entries
        .flatten()
        .filter_map(|entry| entry.file_name().to_str()?.parse().ok())
        .collect()
}

/// The process `pid`, one that ended and waits for its parent included; `None` once it is gone.
/// Its start is in clock ticks after boot (`/proc/<pid>/stat`, field 22).
pub fn read(pid: u32) -> Option<Process> {
    let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    // The command name, field 2, is in parentheses and may hold spaces.
    let fields: Vec<&str> = stat.rsplit_once(')')?.1.split_whitespace().collect();
    Some(Process {
        ended: matches!(fields.first()?.chars().next()?, 'Z' | 'X'),
        parent: fields.get(1)?.parse().ok()?,
        group: fields.get(2)?.parse().ok()?,
        session: fields.get(3)?.parse().ok()?,
        terminal: fields.get(4)?.parse::<i32>().ok()? != 0,
        started: fields.get(19)?.parse().ok()?,
    })
}

/// The children of `pid`, of every thread of it.
pub fn children(pid: u32) -> Vec<u32> {
    let Ok(tasks) = std::fs::read_dir(format!("/proc/{pid}/task")) else {
        return Vec::new();
    };
    tasks
        .flatten()
        .filter_map(|task| std::fs::read_to_string(task.path().join("children")).ok())
        .flat_map(|children| {
            children
                .split_whitespace()
                .filter_map(|child| child.parse().ok())
                .collect::<Vec<u32>>()
        })
        .collect()
}

/// The words `pid` was started with, its program first, each ended by a NUL; `None` when it is gone
/// or another user's.
pub fn arguments(pid: u32) -> Option<Vec<u8>> {
    std::fs::read(format!("/proc/{pid}/cmdline")).ok()
}

/// The environment `pid` started with, each `NAME=value` ended by a NUL; `None` when it is gone or
/// another user's.
pub fn environment(pid: u32) -> Option<Vec<u8>> {
    std::fs::read(format!("/proc/{pid}/environ")).ok()
}

/// The program file `pid` runs.
pub fn program(pid: u32) -> Option<PathBuf> {
    std::fs::read_link(format!("/proc/{pid}/exe")).ok()
}

/// Whether `pid` has loaded a library that talks to the display; one that cannot be read counts
/// as one that has.
pub fn shows_windows(pid: u32) -> bool {
    std::fs::read(format!("/proc/{pid}/maps")).map_or(true, |maps| {
        let maps = String::from_utf8_lossy(&maps);
        ["/libwayland-client.so", "/libX11.so", "/libxcb.so"]
            .iter()
            .any(|library| maps.contains(library))
    })
}

/// This boot's id (`/proc/sys/kernel/random/boot_id`), empty when it cannot be read: a pid and a
/// start time say nothing of a process of another boot.
pub fn boot() -> &'static str {
    static BOOT: OnceLock<String> = OnceLock::new();
    BOOT.get_or_init(|| {
        std::fs::read_to_string("/proc/sys/kernel/random/boot_id")
            .map(|id| id.trim().to_owned())
            .unwrap_or_default()
    })
}

/// How long a process that started at `started` has run.
pub fn age(started: u64) -> Option<Duration> {
    let uptime = std::fs::read_to_string("/proc/uptime").ok()?;
    let uptime: f64 = uptime.split_whitespace().next()?.parse().ok()?;
    // SAFETY: sysconf has no memory precondition.
    let ticks = unsafe { libc::sysconf(libc::_SC_CLK_TCK) };
    let age = uptime - started as f64 / ticks as f64;
    Some(Duration::try_from_secs_f64(age).unwrap_or_default())
}

/// What the descendants of this process leave behind when their parent ends is taken in by this
/// process, not by init: it stays their ancestor, however they detached, and waits for them.
pub fn adopt_orphans() -> io::Result<()> {
    // SAFETY: prctl with these arguments only sets a flag of this process.
    match unsafe { libc::prctl(libc::PR_SET_CHILD_SUBREAPER, 1, 0, 0, 0) } {
        -1 => Err(io::Error::last_os_error()),
        _ => Ok(()),
    }
}

/// A process held by a pidfd: what is sent through it reaches that process or nobody, whoever took
/// its id since.
pub struct Handle(OwnedFd);

impl Handle {
    /// `None` when no process has this id any more; an error where the kernel gives no pidfd (before
    /// 5.3, or a seccomp filter): nothing is ever signalled by a bare id instead.
    pub fn open(pid: u32) -> io::Result<Option<Handle>> {
        // SAFETY: pidfd_open takes a pid and flags and returns a descriptor or -1.
        let fd = unsafe { libc::syscall(libc::SYS_pidfd_open, pid as libc::pid_t, 0) };
        if fd < 0 {
            let error = io::Error::last_os_error();
            return match error.raw_os_error() {
                Some(libc::ESRCH) => Ok(None),
                _ => Err(error),
            };
        }
        // SAFETY: a descriptor just opened, owned by the handle alone.
        Ok(Some(Handle(unsafe {
            OwnedFd::from_raw_fd(fd as libc::c_int)
        })))
    }

    /// `signal` to the process: to nobody once it ended.
    pub fn signal(&self, signal: libc::c_int) {
        // SAFETY: the descriptor is an open pidfd; no siginfo is passed.
        unsafe {
            libc::syscall(
                libc::SYS_pidfd_send_signal,
                self.0.as_raw_fd(),
                signal,
                std::ptr::null::<libc::siginfo_t>(),
                0,
            );
        }
    }

    /// Whether it ended: its pidfd reads as ready then.
    pub fn ended(&self) -> bool {
        let mut poll = libc::pollfd {
            fd: self.0.as_raw_fd(),
            events: libc::POLLIN,
            revents: 0,
        };
        // SAFETY: one pollfd, valid for the call.
        unsafe { libc::poll(&mut poll, 1, 0) == 1 }
    }
}

/// This machine's listening TCP sockets, whoever they belong to.
pub fn listeners() -> Vec<Listener> {
    let mut all = Vec::new();
    for table in ["/proc/net/tcp", "/proc/net/tcp6"] {
        if let Ok(text) = std::fs::read_to_string(table) {
            all.extend(listed(&text));
        }
    }
    all
}

/// The sockets `pid` has open, each by its inode.
pub fn open_sockets(pid: u32) -> Vec<u64> {
    let Ok(entries) = std::fs::read_dir(format!("/proc/{pid}/fd")) else {
        return Vec::new();
    };
    entries
        .flatten()
        .filter_map(|entry| {
            let target = std::fs::read_link(entry.path()).ok()?;
            let inode = target.to_str()?.strip_prefix("socket:[")?;
            inode.strip_suffix(']')?.parse().ok()
        })
        .collect()
}

/// Every socket a table of `/proc/net/tcp` or `tcp6` lists as listening.
fn listed(table: &str) -> Vec<Listener> {
    table
        .lines()
        .skip(1)
        .filter_map(|line| {
            let fields: Vec<&str> = line.split_whitespace().collect();
            // `local_address`, `st` (0A listens) and `inode`.
            let (local, state, socket) = (fields.get(1)?, fields.get(3)?, fields.get(9)?);
            let (host, port) = local.split_once(':')?;
            if *state != "0A" {
                return None;
            }
            Some(Listener {
                address: address(host)?,
                port: u16::from_str_radix(port, 16).ok()?,
                socket: socket.parse().ok()?,
            })
        })
        .collect()
}

/// An address as the kernel prints it: words of 32 bits in the machine's own order.
fn address(host: &str) -> Option<IpAddr> {
    let word = |at: usize| {
        let word = u32::from_str_radix(host.get(at * 8..at * 8 + 8)?, 16).ok()?;
        Some(word.to_ne_bytes())
    };
    match host.len() {
        8 => Some(Ipv4Addr::from(word(0)?).into()),
        32 => {
            let mut bytes = [0; 16];
            for at in 0..4 {
                bytes[at * 4..at * 4 + 4].copy_from_slice(&word(at)?);
            }
            Some(Ipv6Addr::from(bytes).into())
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_kernels_tables_are_read_the_listening_sockets_alone() {
        let v4 = "  sl  local_address rem_address   st tx_queue rx_queue tr tm->when retrnsmt   uid  timeout inode\n\
            0: 0100007F:0BB8 00000000:0000 0A 0:0 0:0 0 1000 0 111 1\n\
            1: 0100007F:0BB9 0100007F:0BB8 01 0:0 0:0 0 1000 0 222 1\n";
        assert_eq!(
            listed(v4),
            [Listener {
                address: Ipv4Addr::LOCALHOST.into(),
                port: 3000,
                socket: 111,
            }]
        );
        let v6 = "  sl  local_address rem_address st tx rx tr tm retr uid timeout inode\n\
            0: 00000000000000000000000001000000:2328 00000000000000000000000000000000:0000 0A 0:0 0:0 0 1000 0 444 1\n\
            1: 0000000000000000FFFF00000100007F:232A 00000000000000000000000000000000:0000 0A 0:0 0:0 0 1000 0 445 1\n";
        let addresses: Vec<IpAddr> = listed(v6).iter().map(|one| one.address).collect();
        assert_eq!(
            addresses,
            [
                IpAddr::from(Ipv6Addr::LOCALHOST),
                Ipv4Addr::LOCALHOST.to_ipv6_mapped().into()
            ]
        );
    }
}
