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

/// A secret read, wiped when it is dropped.
pub type Read = zeroize::Zeroizing<Vec<u8>>;

/// Why the keyring did nothing. It names what failed, never a secret.
#[derive(Debug)]
pub enum Trouble {
    /// There is no keyring to reach (a headless server).
    Absent,
    /// It is locked, or the user dismissed its prompt.
    Locked,
    /// It is unlocked, and keeps the item from this program: another build of Flottille's saved it
    /// (the Keychain).
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    Withheld,
    /// So many items have the attributes that only one may have.
    #[cfg_attr(target_os = "macos", allow(dead_code))]
    Several(usize),
    Other(String),
}
