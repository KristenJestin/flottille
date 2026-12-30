//! The processes of this machine: whether one runs, what it is, what it runs, and a hold on one that
//! never reaches another that took its id since. Windows and Android have [`alive`]
//! alone: the rest is the daemon's, which is not built there.

#[cfg(target_os = "linux")]
#[path = "processes/linux.rs"]
mod system;
#[cfg(target_os = "macos")]
#[path = "processes/macos.rs"]
mod system;

#[cfg(any(target_os = "linux", target_os = "macos"))]
pub use system::{
    Handle, adopt_orphans, age, all, arguments, boot, children, environment, listeners,
    open_sockets, program, read, shows_windows,
};

/// A process as it is now.
#[cfg(any(target_os = "linux", target_os = "macos"))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Process {
    /// Whether it ended, and waits for its parent to take its status.
    pub ended: bool,
    pub parent: u32,
    pub group: u32,
    pub session: u32,
    /// Whether it has a controlling terminal.
    pub terminal: bool,
    /// When it started, in the system's own unit: with its id, what tells it from a process that
    /// took the id since, and which of two started first. It compares with others of the same
    /// [`boot`] alone. 0 when the system does not tell it (another user's process, on macOS).
    pub started: u64,
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
impl Process {
    /// Whether it is known to have started after `other`: a parent that did is another process, under
    /// the id of the one that ended. What is not told (`login`, between the user's terminal and their
    /// shell on macOS) is no proof of it.
    pub fn started_after(&self, other: &Process) -> bool {
        self.started != 0 && other.started != 0 && self.started > other.started
    }
}

/// A TCP socket that listens, on whatever address.
#[cfg(any(target_os = "linux", target_os = "macos"))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Listener {
    pub address: std::net::IpAddr,
    pub port: u16,
    /// What names the socket among those a process has open ([`open_sockets`]).
    pub socket: u64,
}

/// Whether a process has this id, whoever it belongs to.
#[cfg(unix)]
pub fn alive(pid: u32) -> bool {
    // 0 and the negative ids name groups of processes.
    let Some(pid) = libc::pid_t::try_from(pid).ok().filter(|pid| *pid > 0) else {
        return false;
    };
    // SAFETY: signal 0 sends nothing; it only asks whether the process exists.
    let asked = unsafe { libc::kill(pid, 0) } == 0;
    asked || std::io::Error::last_os_error().raw_os_error() != Some(libc::ESRCH)
}

/// Whether a process has this id, whoever it belongs to.
#[cfg(windows)]
pub fn alive(pid: u32) -> bool {
    use windows_sys::Win32::Foundation::{ERROR_INVALID_PARAMETER, WAIT_OBJECT_0};
    use windows_sys::Win32::System::Threading::{
        OpenProcess, PROCESS_SYNCHRONIZE, WaitForSingleObject,
    };
    // SAFETY: OpenProcess takes no pointer; its handle is owned at once.
    match crate::windows::owned(unsafe { OpenProcess(PROCESS_SYNCHRONIZE, 0, pid) }) {
        // One that ended is still there while anything holds a handle on it, and is signalled.
        // SAFETY: the handle is open for the call.
        Ok(process) => unsafe {
            WaitForSingleObject(crate::windows::raw(&process), 0) != WAIT_OBJECT_0
        },
        Err(error) => error.raw_os_error() != Some(ERROR_INVALID_PARAMETER as i32),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// This test's own binary, listing its tests: a program there is on every system.
    fn started() -> std::process::Child {
        std::process::Command::new(std::env::current_exe().unwrap())
            .arg("--list")
            .stdout(std::process::Stdio::null())
            .spawn()
            .unwrap()
    }

    #[test]
    fn a_process_is_alive_until_it_ends() {
        assert!(alive(std::process::id()));
        let mut child = started();
        let pid = child.id();
        child.wait().unwrap();
        drop(child);
        assert!(!alive(pid));
    }

    #[test]
    fn no_process_has_an_id_no_system_gives() {
        assert!(!alive(u32::MAX - 3));
    }

    /// This test's own binary, asleep, with a variable of its own.
    #[cfg(unix)]
    fn asleep() -> std::process::Child {
        std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "processes::tests::sleeps", "--ignored"])
            .env("FLOTTILLE_SYSTEM_TEST", "its own")
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .unwrap()
    }

    /// No test: what [`asleep`] runs, a program of ours, whose environment every system tells.
    #[cfg(unix)]
    #[test]
    #[ignore = "started by another test"]
    fn sleeps() {
        std::thread::sleep(std::time::Duration::from_secs(30));
    }

    #[cfg(unix)]
    #[test]
    fn a_process_is_read_with_its_parent_its_group_and_its_session() {
        let me = std::process::id();
        let own = read(me).unwrap();
        assert!(!own.ended);
        // SAFETY: none of them has a precondition.
        let (parent, group, session) =
            unsafe { (libc::getppid(), libc::getpgrp(), libc::getsid(0)) };
        assert_eq!(
            [own.parent, own.group, own.session],
            [parent, group, session].map(|id| id as u32)
        );
        assert!(age(own.started).unwrap() < std::time::Duration::from_secs(24 * 60 * 60));
        assert!(all().contains(&me));
        // The first one, another user's: where every ancestry ends.
        assert_eq!(read(1).unwrap().parent, 0);
        assert_eq!(read(u32::MAX - 3), None);
        assert!(!boot().is_empty());
    }

    #[cfg(unix)]
    #[test]
    fn a_start_that_is_not_told_comes_after_no_other() {
        let at = |started| Process {
            started,
            ..read(std::process::id()).unwrap()
        };
        assert!(at(2).started_after(&at(1)));
        assert!(!at(1).started_after(&at(1)));
        assert!(!at(1).started_after(&at(2)));
        assert!(!at(1).started_after(&at(0)));
        assert!(!at(0).started_after(&at(1)));
    }

    #[cfg(unix)]
    #[test]
    fn a_child_is_read_with_what_it_was_started_with_and_held_until_it_ends() {
        let mut child = asleep();
        let pid = child.id();
        let started = read(pid).unwrap();
        assert_eq!(started.parent, std::process::id());
        assert!(children(std::process::id()).contains(&pid));
        let own = std::env::current_exe().unwrap().canonicalize().unwrap();
        assert_eq!(program(pid).unwrap().canonicalize().unwrap(), own);
        let said = |kept: Option<Vec<u8>>, wanted: &[u8]| {
            kept.unwrap()
                .split(|byte| *byte == 0)
                .any(|one| one == wanted)
        };
        assert!(said(arguments(pid), b"processes::tests::sleeps"));
        assert!(!said(arguments(pid), b"FLOTTILLE_SYSTEM_TEST=its own"));
        assert!(said(environment(pid), b"FLOTTILLE_SYSTEM_TEST=its own"));
        assert!(!said(environment(pid), b"--exact"));

        let held = Handle::open(pid).unwrap().unwrap();
        assert!(!held.ended());
        held.signal(libc::SIGKILL);
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while !held.ended() && std::time::Instant::now() < deadline {
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert!(held.ended());
        // Ended, and not waited for yet: still there, the same one.
        let left = read(pid).unwrap();
        assert!(left.ended);
        assert_eq!(left.started, started.started);
        child.wait().unwrap();
        assert_eq!(read(pid), None);
        assert!(Handle::open(pid).unwrap().is_none());
    }

    #[cfg(unix)]
    #[test]
    fn a_socket_that_listens_is_found_with_its_address_and_its_process() {
        use std::net::{Ipv4Addr, Ipv6Addr, TcpListener};
        let v4 = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let v6 = TcpListener::bind((Ipv6Addr::LOCALHOST, 0)).unwrap();
        let ours = open_sockets(std::process::id());
        for listener in [&v4, &v6] {
            let at = listener.local_addr().unwrap();
            let found: Vec<_> = listeners()
                .into_iter()
                .filter(|one| one.port == at.port() && one.address == at.ip())
                .collect();
            assert_eq!(found.len(), 1, "{at}: {found:?}");
            assert!(ours.contains(&found[0].socket), "{at}");
        }
    }
}
