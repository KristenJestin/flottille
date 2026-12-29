//! The Unix sockets of Windows with the interface of std's own, over `uds_windows`. A read that is
//! bounded waits with `WSAPoll` before it receives, never with `SO_RCVTIMEO`: Microsoft says a
//! socket whose receive timed out is in an indeterminate state and is not to be used again
//! ("SOL_SOCKET Socket Options"), and a client's connection goes on after a read that came late.

use std::io::{self, Read, Write};
use std::net::Shutdown;
use std::os::windows::io::{AsRawSocket, RawSocket};
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant};

use uds_windows::SocketAddr;
use windows_sys::Win32::Networking::WinSock::{POLLRDNORM, WSAPOLLFD, WSAPoll};
use windows_sys::Win32::System::IO::CancelIoEx;

/// The longest a wait goes without looking whether its connection was closed on this side: closing
/// cancels a wait that began, not one about to.
const LOOK: Duration = Duration::from_secs(1);

/// What the clones of a connection share.
#[derive(Debug, Default)]
struct Shared {
    /// The bound of a read in milliseconds; 0 for none.
    wait: AtomicU64,
    /// Closed on this side.
    closed: AtomicBool,
}

#[derive(Debug)]
pub struct UnixStream {
    socket: uds_windows::UnixStream,
    shared: Arc<Shared>,
}

impl UnixStream {
    fn of(socket: uds_windows::UnixStream) -> UnixStream {
        UnixStream {
            socket,
            shared: Arc::default(),
        }
    }

    pub fn connect(path: impl AsRef<Path>) -> io::Result<UnixStream> {
        uds_windows::UnixStream::connect(path).map(UnixStream::of)
    }

    pub fn pair() -> io::Result<(UnixStream, UnixStream)> {
        let (one, other) = uds_windows::UnixStream::pair()?;
        Ok((UnixStream::of(one), UnixStream::of(other)))
    }

    pub fn try_clone(&self) -> io::Result<UnixStream> {
        Ok(UnixStream {
            socket: self.socket.try_clone()?,
            shared: self.shared.clone(),
        })
    }

    pub fn shutdown(&self, how: Shutdown) -> io::Result<()> {
        self.socket.shutdown(how)
    }

    pub fn set_read_timeout(&self, wait: Option<Duration>) -> io::Result<()> {
        let wait = match wait {
            None => 0,
            Some(Duration::ZERO) => return Err(io::ErrorKind::InvalidInput.into()),
            Some(wait) => u64::try_from(wait.as_nanos().div_ceil(1_000_000)).unwrap_or(u64::MAX),
        };
        self.shared.wait.store(wait, Ordering::SeqCst);
        Ok(())
    }

    /// Closes the connection for both ends and ends every read that waits on it.
    pub(super) fn close(&self) {
        self.shared.closed.store(true, Ordering::SeqCst);
        // Closed already, by the other end or by another thread.
        let _ = self.socket.shutdown(Shutdown::Both);
        // SAFETY: the socket is open for the call; no request in particular is named, so every
        // one that waits is cancelled.
        unsafe { CancelIoEx(self.as_raw_socket() as _, std::ptr::null()) };
    }

    /// Waits until there is something to receive, the end or an error, or fails once the bound of
    /// the reads is past.
    fn wait(&self) -> io::Result<()> {
        let bound = match self.shared.wait.load(Ordering::SeqCst) {
            0 => return Ok(()),
            bound => Duration::from_millis(bound),
        };
        let start = Instant::now();
        while !self.shared.closed.load(Ordering::SeqCst) {
            let left = bound.saturating_sub(start.elapsed());
            let mut asked = WSAPOLLFD {
                fd: self.as_raw_socket() as usize,
                events: POLLRDNORM,
                revents: 0,
            };
            // Rounded up: a wait of a part of a millisecond is no wait of none.
            let step = left.min(LOOK).as_micros().div_ceil(1000) as i32;
            // SAFETY: one socket, open for the call.
            if unsafe { WSAPoll(&mut asked, 1, step) } != 0 {
                // Ready, or failed: the read says which.
                break;
            }
            if start.elapsed() >= bound {
                return Err(io::ErrorKind::TimedOut.into());
            }
        }
        Ok(())
    }
}

impl Read for &UnixStream {
    fn read(&mut self, into: &mut [u8]) -> io::Result<usize> {
        self.wait()?;
        (&self.socket).read(into)
    }
}

impl Read for UnixStream {
    fn read(&mut self, into: &mut [u8]) -> io::Result<usize> {
        (&*self).read(into)
    }
}

impl Write for &UnixStream {
    fn write(&mut self, from: &[u8]) -> io::Result<usize> {
        (&self.socket).write(from)
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl Write for UnixStream {
    fn write(&mut self, from: &[u8]) -> io::Result<usize> {
        (&*self).write(from)
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl AsRawSocket for UnixStream {
    fn as_raw_socket(&self) -> RawSocket {
        self.socket.as_raw_socket()
    }
}

#[derive(Debug)]
pub struct UnixListener(uds_windows::UnixListener);

impl UnixListener {
    pub fn bind(path: impl AsRef<Path>) -> io::Result<UnixListener> {
        uds_windows::UnixListener::bind(path).map(UnixListener)
    }

    pub fn accept(&self) -> io::Result<(UnixStream, SocketAddr)> {
        let (socket, from) = self.0.accept()?;
        Ok((UnixStream::of(socket), from))
    }

    /// The connections as they come, without end.
    pub fn incoming(&self) -> impl Iterator<Item = io::Result<UnixStream>> + '_ {
        std::iter::repeat_with(|| self.accept().map(|(stream, _)| stream))
    }
}
