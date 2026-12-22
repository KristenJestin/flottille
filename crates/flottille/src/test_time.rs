//! The waits of the daemon that a test would otherwise sit through: a site that never answers, a
//! process that never stops. In a test build a test shortens one by a `FLOTTILLE_TEST_*_MS`
//! variable of the daemon it starts; a release build reads nothing and keeps the production
//! value, as every other `FLOTTILLE_TEST_*` hook.

use std::path::Path;
use std::time::Duration;

/// In a test build, never comes back while `folder` is in the folder the test names and that one
/// holds a FIFO `.hangs` no one writes: a folder of the user's on a network that is gone.
pub fn may_hang(folder: &Path) {
    if cfg!(debug_assertions)
        && let Some(hung) = std::env::var_os("FLOTTILLE_TEST_HUNG_FOLDER")
        && folder.starts_with(&hung)
    {
        let _ = std::fs::read(Path::new(&hung).join(".hangs"));
    }
}

/// `production`, or, in a test build, the milliseconds the variable `name` says.
pub fn tuned(name: &str, production: Duration) -> Duration {
    cfg!(debug_assertions)
        .then(|| std::env::var(name).ok())
        .flatten()
        .and_then(|ms| ms.parse().ok())
        .map_or(production, Duration::from_millis)
}
