//! The network of a connection's browser on a system that confines nothing yet (`crate::confine`):
//! none is made, so no browser starts and none is there to find.

use std::path::Path;

use crate::confine::CANNOT_CONNECT;

/// The hidden command that holds a namespace on Linux.
pub const HOLD: &str = "browser-network";

/// A network of a browser's own: there is none.
pub enum Network {}

impl Network {
    pub fn entered<'a>(
        &self,
        _: &'a mut tokio::process::Command,
    ) -> &'a mut tokio::process::Command {
        match *self {}
    }

    pub fn holds(&self, _: u32) -> bool {
        match *self {}
    }
}

/// What the socket of a session of agent-browser's says of its browser.
#[allow(dead_code)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Session {
    Open,
    Closed,
    Gone,
    Unknown,
}

pub fn available() -> Result<(), String> {
    Err(CANNOT_CONNECT.to_owned())
}

pub fn present(_: &Path) -> Result<Option<Network>, String> {
    Err(CANNOT_CONNECT.to_owned())
}

pub async fn made(_: &Path) -> Result<Network, String> {
    Err(CANNOT_CONNECT.to_owned())
}

pub fn ended(_: &Path) {}

pub fn hold() -> ! {
    eprintln!("flottille {HOLD}: {CANNOT_CONNECT}");
    std::process::exit(1)
}

pub fn daemons(_: &Path) -> Vec<u32> {
    Vec::new()
}

pub fn sessions(_: &Path) -> Vec<String> {
    Vec::new()
}

pub fn session_states(_: &Path) -> Vec<(String, Session)> {
    Vec::new()
}

pub fn alive(_: &Path) -> bool {
    false
}

pub fn swept(_: &Path) {}
