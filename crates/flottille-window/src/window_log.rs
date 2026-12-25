//! The window's own log, `$XDG_STATE_HOME/flottille/window.log` (#2143): its connections to the
//! daemon (made, lost, which subscription resumed after which event), every error of an event
//! stream, and each page's follow starting, catching up, stopping and starting again. The window's
//! standard error goes nowhere: without it, a page that stopped following could not be told
//! apart from a daemon that said nothing. `flottille window --log-level debug` says more.
//!
//! A request of the window the daemon refuses is a line the first time, whichever connection asked
//! it: what a page reads and is refused at each read would show nowhere else (#2508).
//!
//! It stays small: past [`LIMIT`] the file becomes `window.log.1`, the one before that is
//! dropped. Every line is masked as every log of Flottille is.

use std::cell::RefCell;
use std::collections::{BTreeMap, HashSet};
use std::fs::{File, OpenOptions};
use std::io::Write;
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use gpui_kit::{App, Global};

use crate::link::Connect;

/// The size past which the log is moved aside and started again.
pub const LIMIT: u64 = 512 * 1024;

/// How much the log says.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub enum Level {
    /// The connections, their errors, each page's follow: what tells a stale page's cause.
    #[default]
    Info,
    /// Every request of a page's link besides.
    Debug,
}

impl Level {
    /// `info` or `debug`, as `--log-level` takes it.
    pub fn of(said: &str) -> Option<Level> {
        match said {
            "info" => Some(Level::Info),
            "debug" => Some(Level::Debug),
            _ => None,
        }
    }
}

/// Where the window writes its log; none writes nothing.
#[derive(Clone, Default)]
pub struct Log(Option<Arc<Written>>);

struct Written {
    path: PathBuf,
    level: Level,
    file: Mutex<Option<File>>,
    /// The refusals said already: each method, and the code of its error.
    refused: Mutex<HashSet<(String, String)>>,
}

impl std::fmt::Debug for Log {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match &self.0 {
            Some(written) => write!(f, "Log({})", written.path.display()),
            None => write!(f, "Log(none)"),
        }
    }
}

impl Log {
    /// The log of the folder `state` (`$XDG_STATE_HOME/flottille`), at `level`.
    pub fn open(state: &Path, level: Level) -> Log {
        Log(Some(Arc::new(Written {
            path: state.join("window.log"),
            level,
            file: Mutex::new(None),
            refused: Mutex::default(),
        })))
    }

    /// Its file, when it writes one.
    pub fn path(&self) -> Option<&Path> {
        self.0.as_ref().map(|written| written.path.as_path())
    }

    pub fn info(&self, line: impl AsRef<str>) {
        self.write(Level::Info, line.as_ref());
    }

    pub fn debug(&self, line: impl AsRef<str>) {
        self.write(Level::Debug, line.as_ref());
    }

    /// The daemon refused `method` with the error `code`, asked by what `about` names: said the
    /// first time only. Neither its arguments nor the error's sentence, which may quote them.
    pub fn refused(&self, about: &str, method: &str, code: &str) {
        let Some(written) = &self.0 else {
            return;
        };
        let first = written
            .refused
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert((method.to_owned(), code.to_owned()));
        if first {
            // The code of a plain refusal says nothing more.
            let why = match code {
                "refused" => String::new(),
                code => format!(": {}", code.replace('-', " ")),
            };
            self.info(format!(
                "{about}{method} was refused{why} (said the first time only)"
            ));
        }
    }

    /// A panic of the window, as its hook says it: the thread, where, and the message, masked as
    /// every line is. The window's standard error goes nowhere once a desktop started it.
    pub fn panicked(&self, thread: &str, at: &str, message: &str) {
        self.info(format!(
            "panic in thread {thread} at {at}: {}",
            unquoted(message)
        ));
    }

    /// Whether a line of `level` is written: what is costly to say is not even made.
    pub fn says(&self, level: Level) -> bool {
        self.0
            .as_ref()
            .is_some_and(|written| level <= written.level)
    }

    fn write(&self, level: Level, line: &str) {
        let Some(written) = self.0.as_ref().filter(|_| self.says(level)) else {
            return;
        };
        // An error of the connection may quote what the daemon sent.
        let line = flottille_core::secrets::mask(line, &BTreeMap::new());
        let level = match level {
            Level::Info => "info",
            Level::Debug => "debug",
        };
        let line = format!("{} {level} {line}\n", jiff::Timestamp::now());
        let mut file = written.file.lock().unwrap_or_else(|e| e.into_inner());
        // A log that cannot be written never stops the window.
        let _ = written.append(&mut file, line.as_bytes());
    }
}

impl Written {
    fn append(&self, file: &mut Option<File>, line: &[u8]) -> std::io::Result<()> {
        let full = file
            .as_ref()
            .and_then(|file| file.metadata().ok())
            .is_some_and(|metadata| metadata.len() + line.len() as u64 > LIMIT);
        if full {
            *file = None;
            std::fs::rename(&self.path, self.path.with_extension("log.1"))?;
        }
        if file.is_none() {
            if let Some(folder) = self.path.parent() {
                std::fs::create_dir_all(folder)?;
            }
            *file = Some(
                OpenOptions::new()
                    .create(true)
                    .append(true)
                    .mode(0o600)
                    .open(&self.path)?,
            );
        }
        file.as_mut().expect("opened above").write_all(line)
    }
}

/// A panic's message, cut before any quoted text: a panic may quote what it worked on (a cut that
/// falls inside a character quotes the text), which is no business of the log nor of a page's line.
pub fn unquoted(message: &str) -> String {
    match message.find(['`', '\'', '"']) {
        Some(at) => format!("{}…", message[..at].trim_end()),
        None => message.to_owned(),
    }
}

/// Every panic of the process written to `log` too, before what the hook before did.
pub fn hook_panics(log: Log) {
    let before = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let thread = std::thread::current();
        let at = info
            .location()
            .map(|at| format!("{}:{}", at.file(), at.line()))
            .unwrap_or_else(|| "an unknown place".into());
        let message = info
            .payload()
            .downcast_ref::<String>()
            .map(String::as_str)
            .or_else(|| info.payload().downcast_ref::<&str>().copied())
            .unwrap_or("no message");
        log.panicked(thread.name().unwrap_or("unnamed"), &at, message);
        before(info);
    }));
}

thread_local! {
    /// The log of the window whose connection this thread dialled last.
    static DIALLED: RefCell<Log> = RefCell::default();
}

/// `connect`, each dial saying on its thread that the connection is of the window that writes
/// `log`, as `timings::dialling` says its recording.
pub fn dialling(connect: Connect, log: Log) -> Connect {
    Arc::new(move || {
        DIALLED.with(|dialled| *dialled.borrow_mut() = log.clone());
        connect()
    })
}

/// The log of the window whose connection this thread dialled last.
pub fn dialled() -> Log {
    DIALLED.with(|dialled| dialled.borrow().clone())
}

/// The log of this app's window.
struct WindowLog(Log);

impl Global for WindowLog {}

/// The window of this app writes `log` from now on: its links, made after, write to it.
pub fn set(log: Log, cx: &mut App) {
    cx.set_global(WindowLog(log));
}

/// The log of this app's window; none when it was given none.
pub fn of(cx: &App) -> Log {
    cx.try_global::<WindowLog>()
        .map(|log| log.0.clone())
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A folder of the test `name`'s own: the tests run side by side.
    fn folder(name: &str) -> PathBuf {
        let folder = std::env::temp_dir().join(format!(
            "flottille-window-log-{name}-{}-{}",
            std::process::id(),
            crate::shell::now_ms()
        ));
        std::fs::create_dir_all(&folder).unwrap();
        folder
    }

    #[test]
    fn a_line_is_written_masked_and_the_debug_ones_only_at_debug() {
        let folder = folder("masked");
        let log = Log::open(&folder, Level::Info);
        log.info("lost: token ghp_abcdefghijklmnopqrstuvwxyz0123456789 refused");
        log.debug("asked agent.tree");
        let written = std::fs::read_to_string(folder.join("window.log")).unwrap();
        assert!(
            written.contains(" info lost: token [masked] refused"),
            "{written}"
        );
        assert!(!written.contains("ghp_"), "{written}");
        assert!(!written.contains("agent.tree"), "{written}");

        let debug = Log::open(&folder, Level::Debug);
        debug.debug("asked agent.tree");
        let written = std::fs::read_to_string(folder.join("window.log")).unwrap();
        assert!(written.contains(" debug asked agent.tree"), "{written}");
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn a_full_log_is_moved_aside_and_started_again() {
        let folder = folder("full");
        let log = Log::open(&folder, Level::Info);
        let line = "x".repeat(1000);
        for _ in 0..(LIMIT / 1000 + 10) {
            log.info(&line);
        }
        let now = std::fs::metadata(folder.join("window.log")).unwrap().len();
        let before = std::fs::metadata(folder.join("window.log.1"))
            .unwrap()
            .len();
        assert!(now < LIMIT && before <= LIMIT, "{now} {before}");
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn a_panic_is_written_with_its_thread_and_place_masked() {
        let folder = folder("panic");
        let log = Log::open(&folder, Level::Info);
        log.panicked(
            "flottille-session",
            "crates/flottille-window/src/session_link.rs:12",
            "bad token ghp_abcdefghijklmnopqrstuvwxyz0123456789",
        );
        log.panicked(
            "main",
            "crates/flottille-window/src/conversation.rs:40",
            "byte index 3 is not a char boundary; it is inside 'é' (bytes 2..4) of `Café secret`",
        );
        let written = std::fs::read_to_string(folder.join("window.log")).unwrap();
        assert!(
            written.contains(
                " info panic in thread flottille-session at \
                 crates/flottille-window/src/session_link.rs:12: bad token [masked]"
            ),
            "{written}"
        );
        assert!(
            written.contains(
                " info panic in thread main at crates/flottille-window/src/conversation.rs:40: \
                 byte index 3 is not a char boundary; it is inside…"
            ),
            "{written}"
        );
        assert!(!written.contains("Café"), "{written}");
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn no_log_writes_nothing() {
        Log::default().info("nothing");
        assert!(Log::default().path().is_none());
    }
}
