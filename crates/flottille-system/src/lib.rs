//! What a system does its own way, one small module by subject with one interface on Linux, macOS
//! and Windows: its callers never ask which system they run on.

#[cfg(not(target_os = "android"))]
pub mod clock;
pub mod desktop;
pub mod files;
pub mod processes;
pub mod socket;
#[cfg(windows)]
mod windows;
