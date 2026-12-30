//! A system with no confinement of Flottille's yet (macOS): everything that asks for one is refused,
//! and nothing is started.

use std::io;
use std::path::{Path, PathBuf};

use tokio::process::Command;

use super::{CANNOT, CANNOT_CONNECT, CANNOT_GIT, CANNOT_READ};
use crate::display::Folder;

/// Why no command is confined here.
pub fn cannot() -> Option<&'static str> {
    Some(CANNOT)
}

fn refused<T>(why: &'static str) -> io::Result<T> {
    Err(io::Error::new(io::ErrorKind::Unsupported, why))
}

pub fn confined(_: &mut Command) -> io::Result<&mut Command> {
    refused(CANNOT)
}

pub fn confined_but<'a>(_: &'a mut Command, _: Option<&Folder>) -> io::Result<&'a mut Command> {
    refused(CANNOT)
}

pub fn confined_given<'a>(_: &'a mut Command, _: &[&Folder]) -> io::Result<&'a mut Command> {
    refused(CANNOT_CONNECT)
}

pub fn confined_browser<'a>(
    _: &'a mut Command,
    _: &[&Folder],
    _: &crate::browsers::Folder,
) -> io::Result<&'a mut Command> {
    refused(CANNOT_CONNECT)
}

pub fn confined_lent(_: &mut Command) -> io::Result<&mut Command> {
    refused(CANNOT)
}

pub fn find() {}

pub fn gap() -> Option<&'static str> {
    Some(CANNOT)
}

pub fn private_mounts() -> bool {
    false
}

pub fn landlock() -> i64 {
    0
}

pub fn bus_replaced() -> bool {
    false
}

pub fn whole_refused() -> Option<String> {
    None
}

pub fn copies_failed() -> Option<String> {
    None
}

/// The folder of the user's sockets, which nothing of it is told to an agent.
pub fn runtime_folders() -> Vec<PathBuf> {
    std::env::var_os("XDG_RUNTIME_DIR")
        .map(PathBuf::from)
        .into_iter()
        .chain(flottille_system::files::runtime_folder())
        .filter_map(|folder| folder.canonicalize().ok())
        .collect()
}

/// `path` opened with `flags`, no link followed anywhere on its way.
pub fn open_unfollowed(path: &Path, flags: libc::c_int) -> Option<std::fs::File> {
    let flags = rustix::fs::OFlags::from_bits_retain(flags as _);
    crate::nofollow::open(path, flags).ok()
}

/// What `daemon.status` and `flottille doctor` say: nothing is confined, and what follows from it.
pub fn sandbox() -> serde_json::Value {
    let unlifted = crate::pushed::unlifted_said(CANNOT);
    serde_json::json!({
        "landlock_abi": 0,
        "private_mounts": false,
        "browser_network": false,
        "ssh_lent": false,
        "warnings": [CANNOT, CANNOT_GIT, CANNOT_CONNECT, CANNOT_READ, unlifted],
    })
}

pub fn reader(_: &mut std::process::Command, _: u64, _: u64) -> io::Result<()> {
    refused(CANNOT_READ)
}

pub fn reader_started(_: u32) {}

pub fn reader_shut_in() -> Result<(), String> {
    Err(CANNOT_READ.to_owned())
}
