//! The user's own keyring, the one place the system keeps secrets in (`docs/vault.md`): the Secret
//! Service of the session on Linux, the Keychain on macOS. Never a file of Flottille's. An item is
//! found by its attributes, and a locked keyring is answered at once: only [`Open::unlock`] asks the
//! user for anything.

#[cfg(target_os = "macos")]
#[path = "keyring/keychain.rs"]
mod system;
#[cfg(not(target_os = "macos"))]
#[path = "keyring/secret_service.rs"]
mod system;

pub use system::{NONE, Open};

/// What names an item: its attributes, each with its value.
pub type Attributes<'a> = [(&'a str, &'a str)];

/// What an item keeps.
#[derive(Clone, Copy)]
pub enum Secret<'a> {
    Text(&'a str),
    Bytes(&'a [u8]),
}

/// What was found under attributes.
pub struct Found {
    /// The first item's.
    pub secret: zeroize::Zeroizing<Vec<u8>>,
    /// How many items have them.
    pub of: usize,
}

/// Why the keyring did nothing. It names what failed, never a secret.
#[derive(Debug)]
pub enum Trouble {
    /// There is no keyring to reach (a headless server).
    Absent,
    /// It is locked, or the user dismissed its prompt.
    Locked,
    Other(String),
}
