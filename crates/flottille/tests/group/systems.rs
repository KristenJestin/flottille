//! The test binary `group_systems`: what the daemon does on every system it runs on. The one group
//! built on macOS too (`systems.yml`): the others rest on Linux, each saying what for.
//!
//! Each test file stays in `tests/` and is a module of this binary, so a test is named
//! `<file>::<test>` and `cargo test -p flottille --test group_systems <file>::` runs one file
//! (`AGENTS.md`, "Adding a test file", says how a new one joins a group).

#[path = "../common/mod.rs"]
mod common;

#[path = "../every_system.rs"]
mod every_system;

// Of the sandbox of macOS, which only a Mac has.
#[cfg(target_os = "macos")]
#[path = "../mac_sandbox.rs"]
mod mac_sandbox;
