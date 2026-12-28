//! Flottille's domain and store, shared by the daemon and its clients.

// Moved to the protocol crate, which the phone's core reads too and which holds no store: the
// path stays for the daemon and the window.
pub use flottille_protocol::{address, quote};
pub mod agent;
pub mod all_machines;
pub mod ansi;
pub mod approval;
pub mod bot;
pub mod bounded;
pub mod claude_folder;
pub mod command;
pub mod commands;
pub mod declared;
pub mod detect;
pub mod document;
pub mod error;
pub mod filters;
pub mod finding;
pub mod glob;
pub mod images;
pub mod item;
pub mod leads;
pub mod listen;
pub mod memory;
pub mod memory_clean;
pub mod notification;
pub mod notification_settings;
pub mod params;
pub mod pasted;
pub mod paths;
pub mod place;
pub mod project;
pub mod prompt;
pub mod protocol;
pub mod provider;
pub mod question;
pub mod registry;
pub mod remote_key;
pub mod routine;
pub mod run;
pub mod secrets;
pub mod service;
pub mod shown;
pub mod store;
pub mod subscription;
pub mod ticket;
pub mod timings;
pub mod usage;
pub mod user_line;
pub mod variables;
pub mod vault;
pub mod workspace;
pub mod written_paths;

pub use error::{Error, Result};
