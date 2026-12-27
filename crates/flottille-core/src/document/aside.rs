//! The user's words no document took (`docs/documents.md`, "Machines are one"): left in a Markdown
//! file of `Paths::corrections`, theirs alone, so that nothing they wrote is lost.

use std::io::Write;
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};

/// Leaves `text`, masked already, in a file of `folder` named after `title` and `name`, which
/// tells it from another of the same document.
pub fn leave(folder: &Path, title: &str, name: &str, text: &str) -> std::io::Result<PathBuf> {
    let slug: String = crate::project::slug(title).chars().take(40).collect();
    crate::paths::ensure_private_dir(folder)
        .map_err(|error| std::io::Error::other(error.to_string()))?;
    let file = folder.join(format!(
        "{}{name}.md",
        match slug.is_empty() {
            true => String::new(),
            false => format!("{}-", slug.trim_end_matches('-')),
        },
    ));
    let mut to = std::fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(&file)?;
    to.write_all(text.as_bytes())?;
    to.sync_all()?;
    Ok(file)
}
