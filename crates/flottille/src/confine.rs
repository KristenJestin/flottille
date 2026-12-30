//! What confines a command Flottille runs (`docs/vault.md`, "The runtime folder"), whatever the
//! system: its callers ask for a confinement here, and never which system they run on. Linux has
//! one (Landlock, `landlock.rs`; the private mount namespace, `mounts.rs`; the page reader's seccomp
//! filter); macOS has its own sandbox (`confine/macos.rs`), checked at each start, for the runs and
//! git. **Where there is none, what asks for one is refused, whole**: each function that confines
//! a command answers [`CANNOT`] or the like as its error there, and its caller, given no command,
//! starts nothing. Never a part of a confinement, and never none in silence.
//!
//! What is confined nowhere (a run in Full, a command of the user's own) does not come here.

#[cfg(target_os = "linux")]
#[path = "confine/linux.rs"]
mod system;
#[cfg(not(target_os = "linux"))]
#[path = "confine/macos.rs"]
mod system;

pub(crate) use system::*;

/// What a command that must be confined is answered where the system confines none, an agent's or
/// the user's own to read.
#[cfg_attr(target_os = "linux", allow(dead_code))]
pub const CANNOT: &str = "This machine cannot confine a command: it runs in Full only";

/// The same for the git the daemon runs for itself, which no mode changes.
#[cfg_attr(target_os = "linux", allow(dead_code))]
pub const CANNOT_GIT: &str = "This machine cannot confine a command: Flottille runs no git of \
                              its own here, so no workspace, branch nor diff";

/// The same for the process that reads a page or a document.
#[cfg_attr(target_os = "linux", allow(dead_code))]
pub const CANNOT_READ: &str =
    "This machine cannot confine the reader of a page or a document yet: it was not read";

/// The same for the program of a connection.
#[cfg_attr(target_os = "linux", allow(dead_code))]
pub const CANNOT_CONNECT: &str =
    "This machine cannot confine the program of a connection yet: it was not started";

/// Whether a confined command can read the environment the user's other programs were started with:
/// no rule of the sandbox of macOS takes that away.
pub const ENVIRONMENTS_OPEN: bool = cfg!(target_os = "macos");

/// The same as [`CANNOT`] for a push, which would run outside the sandbox, from a folder kept from every run.
#[cfg_attr(target_os = "linux", allow(dead_code))]
const CANNOT_PUSH: &str = "on macOS Flottille cannot yet keep what such a push reads from the runs";

/// Why no push goes outside the sandbox on this system, if none does.
pub fn cannot_push() -> Option<&'static str> {
    cannot().or((!cfg!(target_os = "linux")).then_some(CANNOT_PUSH))
}

/// Why no program of a connection is started on this system, if none is.
pub fn cannot_connect() -> Option<&'static str> {
    (!cfg!(target_os = "linux")).then_some(CANNOT_CONNECT)
}

/// What an agent is told when a confined run of `line` failed for a tool that cannot work in the
/// sandbox of macOS, by what it wrote (`output`).
pub fn cannot_work(line: &str, output: &str) -> Option<&'static str> {
    if !cfg!(target_os = "macos") {
        return None;
    }
    if output.contains("sandbox_apply: Operation not permitted") {
        return Some(
            "this tool starts a sandbox of its own, which macOS refuses to a command that is in \
             one already, as every run outside Full is. Turn the tool's own off (`swift build \
             --disable-sandbox`), or run it in a session the user put in Full",
        );
    }
    let mut words = line.split_whitespace().map(|word| word.rsplit('/').next());
    let first = words.next().flatten();
    let named = match first {
        Some("xcrun") => words.next().flatten(),
        first => first,
    };
    (named == Some("xcodebuild")).then_some(
        "xcodebuild needs services of macOS that no confined command is given (the simulator's, the \
         one that registers applications), so it works in a session the user put in Full alone",
    )
}
