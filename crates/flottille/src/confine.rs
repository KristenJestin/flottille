//! What confines a command Flottille runs (`docs/vault.md`, "The runtime folder"), whatever the
//! system: its callers ask for a confinement here, and never which system they run on. Linux has
//! one (Landlock, `landlock.rs`; the private mount namespace, `mounts.rs`; the page reader's seccomp
//! filter). **Where there is none, what asks for one is refused, whole**: each function that confines
//! a command answers [`CANNOT`] as its error there, and its caller, given no command, starts
//! nothing. Never a part of a confinement, and never none in silence.
//!
//! What is confined nowhere (a run in Full, a command of the user's own) does not come here.

#[cfg(target_os = "linux")]
#[path = "confine/linux.rs"]
mod system;
#[cfg(not(target_os = "linux"))]
#[path = "confine/none.rs"]
mod system;

pub(crate) use system::*;

/// What a command that must be confined is answered where the system confines none, an agent's or
/// the user's own to read.
#[cfg_attr(target_os = "linux", allow(dead_code))]
pub const CANNOT: &str = "This machine cannot confine a command yet: it runs in Full only";

/// The same for the git the daemon runs for itself, which no mode changes.
#[cfg_attr(target_os = "linux", allow(dead_code))]
pub const CANNOT_GIT: &str = "This machine cannot confine a command yet: Flottille runs no git of \
                              its own here, so no workspace, branch nor diff";

/// The same for the process that reads a page or a document.
#[cfg_attr(target_os = "linux", allow(dead_code))]
pub const CANNOT_READ: &str =
    "This machine cannot confine the reader of a page or a document yet: it was not read";

/// The same for the program of a connection.
#[cfg_attr(target_os = "linux", allow(dead_code))]
pub const CANNOT_CONNECT: &str =
    "This machine cannot confine the program of a connection yet: it was not started";
