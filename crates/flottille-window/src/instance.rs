//! One window (`docs/cli.md`, `flottille window`): the first window holds a lock beside the
//! daemon's, in the runtime folder, and listens on a socket there. A later `flottille window`
//! finds the lock held, says "raise" on that socket and leaves; the first window brings itself
//! to the front. `open <session>` on the same socket brings it forward on that session (one of
//! another machine is `<id>@<machine>`, as the window names its row), and
//! `open bot:<id>` on that bot's page (`flottille open`, the default action of a desktop
//! notification). The kernel lets the lock go when the window's process ends, however it ends, so
//! a window that died blocks nobody, and its socket file is replaced by the next.
//!
//! A window of before does not know a bot's page, nor a session of another machine, and says
//! nothing of what it is asked: this one answers `ok` to both, and one that does not is asked to
//! come to the front only.

use std::fs::{File, OpenOptions, TryLockError};
use std::io::{self, Read, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::time::{Duration, Instant};

use flottille_core::paths::{Paths, ensure_private_dir};

/// What a command that asks to raise says.
const RAISE: &str = "raise";
/// What a command says to bring the window forward on a session, then the session's id.
const OPEN: &str = "open";
/// What stands before a bot's id after [`OPEN`], as the window names its page.
const BOT: &str = "bot:";
/// What the window answers once it took a page that one of before does not know.
const OK: &str = "ok";
/// What a peer says to the window.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Ask {
    /// Come to the front.
    Raise,
    /// Come to the front on this session (its root agent's id, `<id>@<machine>` for one of another
    /// machine).
    Open(String),
    /// Come to the front on the page of this bot, whichever machine it runs on.
    Bot(String),
}

/// What became of a request to show a page.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Taken {
    /// The open window shows it.
    Shown,
    /// The open window is one of before, which does not know the page: it only came to the front.
    Raised,
    /// No window is open.
    NoWindow,
}

/// What is read of a peer: a line, the longest naming a session and a machine, and a little more.
const LONGEST: usize = 384;
/// How long a peer has, from its connection to its end of line.
const DEADLINE: Duration = Duration::from_secs(1);

pub enum Start {
    /// Nobody else has a window open: this one is the window, and serves the raises.
    First(Instance),
    /// A window is open, and was asked to come to the front.
    Raised,
}

/// The place of the one window, held for as long as it lives.
pub struct Instance {
    _lock: File,
    listener: UnixListener,
}

/// How many times the place is tried, and its window asked, before giving up; and the wait
/// between two.
const TRIES: usize = 20;
const PAUSE: Duration = Duration::from_millis(100);

/// Takes the place of the one window, or asks the window that has it to come to the front.
///
/// A place that looks held is not always a window: a child process between its `fork` and its
/// `exec` holds a copy of the lock for an instant, after the window that took it is gone. So
/// the lock is tried again after each refused connection, and a window that is opening (it holds
/// the place and has not bound its socket yet) is waited for just the same.
pub fn acquire(paths: &Paths) -> io::Result<Start> {
    ensure_private_dir(&paths.runtime).map_err(io::Error::other)?;
    let lock = OpenOptions::new()
        .create(true)
        .write(true)
        .truncate(false)
        .mode(0o600)
        .open(paths.window_lock())?;
    let mut last = None;
    for _ in 0..TRIES {
        match lock.try_lock() {
            Ok(()) => return first(paths, lock),
            Err(TryLockError::WouldBlock) => match UnixStream::connect(paths.window_socket()) {
                Ok(mut stream) => {
                    writeln!(stream, "{RAISE}")?;
                    return Ok(Start::Raised);
                }
                Err(error) => last = Some(error),
            },
            Err(TryLockError::Error(error)) => return Err(error),
        }
        std::thread::sleep(PAUSE);
    }
    Err(last.unwrap_or_else(|| io::Error::other("no window answers")))
}

/// This process is the window: its socket replaces the one a window that died, or closed, left.
fn first(paths: &Paths, lock: File) -> io::Result<Start> {
    match std::fs::remove_file(paths.window_socket()) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error),
        _ => {}
    }
    let listener = UnixListener::bind(paths.window_socket())?;
    Ok(Start::First(Instance {
        _lock: lock,
        listener,
    }))
}

impl Instance {
    /// Calls `raise` each time a command asks the window to come to the front (on a session or
    /// not), from a thread of its own that lives as long as the process. What was asked before
    /// this is kept by the socket and arrives now.
    pub fn serve(self, raise: impl Fn() + Send + 'static) {
        self.serve_asks(move |_| raise());
    }

    /// [`Instance::serve`], told what is asked: to come to the front, or to come on a session.
    pub fn serve_asks(self, on: impl Fn(Ask) + Send + 'static) {
        std::thread::spawn(move || {
            // The lock lives as long as this thread: the process.
            let _lock = self._lock;
            for stream in self.listener.incoming() {
                let Ok(stream) = stream else { continue };
                if let Some(ask) = asked(stream) {
                    on(ask);
                }
            }
        });
    }
}

/// Asks the open window to come to the front on `session`, `<id>@<machine>` for one of another
/// machine. Nothing is started: the caller does when none is open.
pub fn open_session(paths: &Paths, session: &str) -> io::Result<Taken> {
    open(paths, session, session.contains('@'))
}

/// Asks the open window to come to the front on the page of `bot`.
pub fn open_bot(paths: &Paths, bot: &str) -> io::Result<Taken> {
    open(paths, &format!("{BOT}{bot}"), true)
}

/// Asks the open window for `page`. One that is `answered` is not known to a window of before,
/// which drops the request with no answer: it is brought to the front, as it always was.
fn open(paths: &Paths, page: &str, answered: bool) -> io::Result<Taken> {
    let Some(mut stream) = connect(paths)? else {
        return Ok(Taken::NoWindow);
    };
    writeln!(stream, "{OPEN} {page}")?;
    if !answered {
        return Ok(Taken::Shown);
    }
    // Peers are read one at a time: another may hold the window for a deadline first.
    stream.set_read_timeout(Some(3 * DEADLINE))?;
    let mut answer = [0u8; OK.len()];
    if stream.read_exact(&mut answer).is_ok() && answer == *OK.as_bytes() {
        return Ok(Taken::Shown);
    }
    let Some(mut stream) = connect(paths)? else {
        return Ok(Taken::NoWindow);
    };
    writeln!(stream, "{RAISE}")?;
    Ok(Taken::Raised)
}

/// The open window's socket; `None` when no window is open.
fn connect(paths: &Paths) -> io::Result<Option<UnixStream>> {
    match UnixStream::connect(paths.window_socket()) {
        Ok(stream) => Ok(Some(stream)),
        // No socket, or the file of a window that closed.
        Err(error)
            if matches!(
                error.kind(),
                io::ErrorKind::NotFound | io::ErrorKind::ConnectionRefused
            ) =>
        {
            Ok(None)
        }
        Err(error) => Err(error),
    }
}

/// What the peer says, if it is "raise", or "open" and a session or a bot, ending its line; a bot
/// and a session of another machine are answered, so that the peer knows this window shows them. It
/// is read for a short while and a few bytes only: a local peer that says nothing, trickles bytes or
/// never ends its line cannot hold the others back, nor make the window keep what it sends.
fn asked(mut stream: UnixStream) -> Option<Ask> {
    let deadline = Instant::now() + DEADLINE;
    let mut said = [0u8; LONGEST];
    let mut length = 0;
    while length < LONGEST && !said[..length].contains(&b'\n') {
        // The time that is left of the whole line, not a new one at each read.
        let left = deadline.checked_duration_since(Instant::now())?;
        stream.set_read_timeout(Some(left)).ok()?;
        match stream.read(&mut said[length..]) {
            Ok(0) | Err(_) => break,
            Ok(read) => length += read,
        }
    }
    let line = std::str::from_utf8(said[..length].trim_ascii()).ok()?;
    if line == RAISE {
        return Some(Ask::Raise);
    }
    let page = line.strip_prefix(OPEN)?.strip_prefix(' ')?;
    let (bot, id) = match page.strip_prefix(BOT) {
        Some(id) => (true, id),
        None => (false, page),
    };
    // A machine is named by the user: any words of one line.
    let (id, machine) = match id.split_once('@') {
        Some((id, machine)) if !bot => (id, Some(machine)),
        _ => (id, None),
    };
    if machine.is_some_and(|name| flottille_link::check_name(name).is_err()) {
        return None;
    }
    // An agent's id: letters, digits and dashes, nothing a page's name could be bent with.
    let plain = !id.is_empty()
        && id.len() <= 64
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
    if !plain {
        return None;
    }
    if bot || machine.is_some() {
        // A peer that left is no reason not to show the page.
        let _ = writeln!(stream, "{OK}");
    }
    Some(match bot {
        true => Ask::Bot(id.to_owned()),
        false => Ask::Open(page.to_owned()),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn asks(line: &str) -> Option<Ask> {
        let (mut peer, window) = UnixStream::pair().unwrap();
        writeln!(peer, "{line}").unwrap();
        asked(window)
    }

    #[test]
    fn a_session_of_another_machine_is_opened_by_its_row() {
        assert_eq!(asks("open a1"), Some(Ask::Open("a1".into())));
        assert_eq!(asks("open a1@server"), Some(Ask::Open("a1@server".into())));
        let long = format!("open {}@{}", "a".repeat(64), "é".repeat(64));
        assert!(matches!(asks(&long), Some(Ask::Open(_))));
        for odd in [
            "open @server",
            "open a1@",
            "open ../x@server",
            "open bot:b1@server",
        ] {
            assert_eq!(asks(odd), None, "{odd}");
        }
    }
}
