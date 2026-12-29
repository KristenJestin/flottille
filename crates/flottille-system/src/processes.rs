//! The processes of this machine.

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
}
