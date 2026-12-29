//! The local socket between the daemon, the window and the command line: a Unix socket named by a
//! path, on the three systems (Windows has them since 10 1809). The types are std's own on a Unix
//! system, and have the same interface on Windows.
//!
//! **Who may connect** is held by the rights of the socket's file and of its folder
//! (`files::make_folder`): another user of the machine is refused, on the three. On Windows, where
//! a user may cross a folder they cannot read, it is the access list the file takes from its
//! folder that refuses them. [`peer`] says who did connect, for a server that checks it besides.

#[cfg(unix)]
pub use std::os::unix::net::{UnixListener, UnixStream};
#[cfg(windows)]
pub use windows::{UnixListener, UnixStream};

#[cfg(windows)]
mod windows;

/// The most bytes the path of a socket may have, its final NUL left out: 107 on Linux and Windows,
/// 103 on macOS.
pub const LONGEST: usize = if cfg!(target_os = "macos") { 103 } else { 107 };

/// Why no socket can be at `path`, as the end of a sentence that begins with it; `None` when one can.
pub fn path_fault(path: &std::path::Path) -> Option<String> {
    let length = path.as_os_str().len();
    (length > LONGEST).then(|| {
        format!("is too long for a socket: it has {length} bytes, and this system takes {LONGEST}")
    })
}

/// Bounds the reads of `stream` that follow; `None`: they take as long as they take. macOS refuses
/// it (`EINVAL`) once the other end is closed, when no read waits any more: what is left to read,
/// then the end, comes at once, so that is no failure.
pub fn set_read_timeout(
    stream: &UnixStream,
    wait: Option<std::time::Duration>,
) -> std::io::Result<()> {
    match stream.set_read_timeout(wait) {
        #[cfg(target_os = "macos")]
        Err(error) if error.raw_os_error() == Some(libc::EINVAL) => Ok(()),
        set => set,
    }
}

/// Ends the connection of `stream` for both ends: every read that waits on it, through this handle
/// or a clone, ends at once, as does every one that follows. On Windows shutting a socket wakes
/// none of its readers, so what waits is cancelled too.
pub fn close(stream: &UnixStream) {
    #[cfg(windows)]
    stream.close();
    // Closed already, by the other end or by another thread.
    #[cfg(unix)]
    let _ = stream.shutdown(std::net::Shutdown::Both);
}

/// The process at the other end of a connection.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Peer {
    pub pid: u32,
    /// Whether it runs as the user of this process. False when it cannot be told.
    pub same_user: bool,
}

/// Who is at the other end of `stream`, as the kernel says: the user and the process that
/// connected, even gone since.
#[cfg(any(target_os = "linux", target_os = "android"))]
pub fn peer(stream: &UnixStream) -> std::io::Result<Peer> {
    use std::os::fd::AsRawFd as _;
    // SAFETY: a zeroed `ucred` is a valid one, written over.
    let mut credentials: libc::ucred = unsafe { std::mem::zeroed() };
    let mut length = size_of::<libc::ucred>() as libc::socklen_t;
    // SAFETY: the socket is open; the kernel writes `length` bytes at most.
    let asked = unsafe {
        libc::getsockopt(
            stream.as_raw_fd(),
            libc::SOL_SOCKET,
            libc::SO_PEERCRED,
            (&raw mut credentials).cast(),
            &mut length,
        )
    };
    if asked != 0 {
        return Err(std::io::Error::last_os_error());
    }
    Ok(Peer {
        pid: credentials.pid as u32,
        // SAFETY: getuid has no precondition and cannot fail.
        same_user: credentials.uid == unsafe { libc::getuid() },
    })
}

/// Who is at the other end of `stream`, as the kernel says: the user that connected, and the last
/// process that used that end.
#[cfg(target_os = "macos")]
pub fn peer(stream: &UnixStream) -> std::io::Result<Peer> {
    use std::os::fd::AsRawFd as _;
    let (mut uid, mut gid) = (0, 0);
    // SAFETY: the socket is open; both are written.
    if unsafe { libc::getpeereid(stream.as_raw_fd(), &mut uid, &mut gid) } != 0 {
        return Err(std::io::Error::last_os_error());
    }
    let mut pid: libc::pid_t = 0;
    let mut length = size_of::<libc::pid_t>() as libc::socklen_t;
    // SAFETY: the socket is open; the kernel writes `length` bytes at most.
    let asked = unsafe {
        libc::getsockopt(
            stream.as_raw_fd(),
            libc::SOL_LOCAL,
            libc::LOCAL_PEERPID,
            (&raw mut pid).cast(),
            &mut length,
        )
    };
    if asked != 0 {
        return Err(std::io::Error::last_os_error());
    }
    Ok(Peer {
        pid: pid as u32,
        // SAFETY: getuid has no precondition and cannot fail.
        same_user: uid == unsafe { libc::getuid() },
    })
}

/// Who is at the other end of `stream`: the process, as the kernel says, and whether it runs as
/// this user, asked of the process itself, since Windows keeps no user with the connection. One
/// that is gone, or that this process may not ask (another user's, one run as administrator by a
/// process that is not), is not the user's.
#[cfg(windows)]
pub fn peer(stream: &UnixStream) -> std::io::Result<Peer> {
    use std::os::windows::io::AsRawSocket as _;
    use windows_sys::Win32::Networking::WinSock::{
        SIO_AF_UNIX_GETPEERPID, WSAGetLastError, WSAIoctl,
    };
    use windows_sys::Win32::System::Threading::{OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION};

    let (mut pid, mut length) = (0u32, 0u32);
    // SAFETY: the socket is open, and the answer is a process id of four bytes.
    let asked = unsafe {
        WSAIoctl(
            stream.as_raw_socket() as usize,
            SIO_AF_UNIX_GETPEERPID,
            std::ptr::null(),
            0,
            (&raw mut pid).cast(),
            size_of::<u32>() as u32,
            &mut length,
            std::ptr::null_mut(),
            None,
        )
    };
    if asked != 0 {
        // SAFETY: it reads the error of the call just made on this thread.
        return Err(std::io::Error::from_raw_os_error(unsafe {
            WSAGetLastError()
        }));
    }
    // SAFETY: OpenProcess takes no pointer; its handle is owned at once.
    let process =
        crate::windows::owned(unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) });
    let theirs = process.and_then(|process| crate::windows::user_of(crate::windows::raw(&process)));
    Ok(Peer {
        pid,
        same_user: match theirs {
            Ok(theirs) => theirs == crate::windows::user()?,
            Err(_) => false,
        },
    })
}

#[cfg(test)]
mod tests {
    use std::io::{BufRead as _, BufReader, ErrorKind, Read as _, Write as _};
    use std::time::Duration;

    use super::*;

    #[test]
    fn a_client_and_a_server_of_the_local_socket_exchange_a_message() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("daemon.sock");
        let listener = UnixListener::bind(&path).unwrap();
        let server = std::thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            let mut said = String::new();
            BufReader::new(&stream).read_line(&mut said).unwrap();
            (&stream).write_all(b"{\"id\":\"1\"}\n").unwrap();
            said
        });
        let client = UnixStream::connect(&path).unwrap();
        (&client).write_all("{\"é\":1}\n".as_bytes()).unwrap();
        let mut answer = String::new();
        BufReader::new(&client).read_line(&mut answer).unwrap();
        assert_eq!(answer, "{\"id\":\"1\"}\n");
        assert_eq!(server.join().unwrap(), "{\"é\":1}\n");
    }

    #[test]
    fn the_server_knows_the_process_and_the_user_of_its_client() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("daemon.sock");
        let listener = UnixListener::bind(&path).unwrap();
        let _client = UnixStream::connect(&path).unwrap();
        let (served, _) = listener.accept().unwrap();
        let me = Peer {
            pid: std::process::id(),
            same_user: true,
        };
        assert_eq!(peer(&served).unwrap(), me);
    }

    #[test]
    fn a_path_as_long_as_a_socket_takes_is_served_and_a_longer_one_is_said() {
        let folder = tempfile::tempdir().unwrap();
        let room = LONGEST - folder.path().as_os_str().len() - 1;
        let longest = folder.path().join("s".repeat(room));
        assert_eq!(path_fault(&longest), None);
        UnixListener::bind(&longest).unwrap();
        let longer = folder.path().join("s".repeat(room + 1));
        assert!(path_fault(&longer).unwrap().contains("too long"));
        assert!(UnixListener::bind(&longer).is_err());
    }

    #[test]
    fn a_socket_nobody_serves_is_told_from_one_that_fails() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("daemon.sock");
        let none = UnixStream::connect(&path).unwrap_err();
        assert!(
            matches!(
                none.kind(),
                ErrorKind::NotFound | ErrorKind::ConnectionRefused
            ),
            "{none:?}"
        );
        // The file a server that is gone left: refused, then replaced by the next.
        drop(UnixListener::bind(&path).unwrap());
        let left = UnixStream::connect(&path).unwrap_err();
        assert_eq!(left.kind(), ErrorKind::ConnectionRefused, "{left:?}");
        assert!(UnixListener::bind(&path).is_err());
        std::fs::remove_file(&path).unwrap();
        UnixListener::bind(&path).unwrap();
    }

    #[test]
    fn a_read_ends_at_its_deadline() {
        let (mut window, _daemon) = UnixStream::pair().unwrap();
        set_read_timeout(&window, Some(Duration::from_millis(50))).unwrap();
        let late = window.read(&mut [0; 1]).unwrap_err();
        assert!(
            matches!(late.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut),
            "{late:?}"
        );
    }

    #[test]
    fn a_connection_whose_reads_time_out_loses_nothing() {
        let (mut window, daemon) = UnixStream::pair().unwrap();
        set_read_timeout(&window, Some(Duration::from_millis(2))).unwrap();
        let writer = std::thread::spawn(move || {
            for number in 0..500u32 {
                (&daemon).write_all(&number.to_le_bytes()).unwrap();
                if number % 5 == 0 {
                    std::thread::sleep(Duration::from_millis(7));
                }
            }
        });
        let (mut said, mut late, mut some) = (Vec::new(), 0, [0; 7]);
        loop {
            match window.read(&mut some) {
                Ok(0) => break,
                Ok(read) => said.extend_from_slice(&some[..read]),
                Err(error) => {
                    assert!(
                        matches!(error.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut),
                        "{error:?}"
                    );
                    late += 1;
                }
            }
        }
        writer.join().unwrap();
        assert!(late > 20, "{late}");
        let all: Vec<u8> = (0..500u32).flat_map(u32::to_le_bytes).collect();
        assert_eq!(said, all);
    }

    #[test]
    fn a_reader_whose_wait_is_bounded_wakes_when_its_connection_is_closed() {
        let (window, _daemon) = UnixStream::pair().unwrap();
        set_read_timeout(&window, Some(Duration::from_secs(60))).unwrap();
        let mut reading = window.try_clone().unwrap();
        let start = std::time::Instant::now();
        let reader = std::thread::spawn(move || reading.read(&mut [0; 1]));
        std::thread::sleep(Duration::from_millis(100));
        close(&window);
        let woken = reader.join().unwrap();
        assert!(matches!(woken, Ok(0) | Err(_)), "{woken:?}");
        assert!(start.elapsed() < Duration::from_secs(20));
    }

    #[test]
    fn what_a_peer_that_left_said_is_read_then_its_end() {
        let (mut window, daemon) = UnixStream::pair().unwrap();
        (&daemon).write_all(b"raise\n").unwrap();
        drop(daemon);
        set_read_timeout(&window, Some(Duration::from_secs(5))).unwrap();
        let mut said = String::new();
        window.read_to_string(&mut said).unwrap();
        assert_eq!(said, "raise\n");
        set_read_timeout(&window, None).unwrap();
    }

    #[test]
    fn a_connection_is_read_and_written_at_once_and_its_reader_wakes_when_it_is_closed() {
        let (window, daemon) = UnixStream::pair().unwrap();
        let mut reading = window.try_clone().unwrap();
        let (told, heard) = std::sync::mpsc::channel();
        let reader = std::thread::spawn(move || {
            let mut byte = [0; 1];
            reading.read_exact(&mut byte).unwrap();
            told.send(byte[0]).unwrap();
            // Waits here until the other handle closes it, then no more.
            let woken = reading.read(&mut byte);
            (woken, reading.read(&mut byte))
        });
        // Written while the clone waits to read.
        (&window).write_all(b"w").unwrap();
        let mut byte = [0; 1];
        (&daemon).read_exact(&mut byte).unwrap();
        assert_eq!(byte, *b"w");
        (&daemon).write_all(b"d").unwrap();
        assert_eq!(heard.recv().unwrap(), b'd');
        std::thread::sleep(Duration::from_millis(100));
        close(&window);
        let (woken, after) = reader.join().unwrap();
        assert!(matches!(woken, Ok(0) | Err(_)), "{woken:?}");
        assert!(matches!(after, Ok(0) | Err(_)), "{after:?}");
        assert_eq!((&daemon).read(&mut byte).unwrap(), 0, "the other end");
    }
}
