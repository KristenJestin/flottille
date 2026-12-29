//! What the tests of the crates do to a file as a user or another program would, on each system.

use std::path::Path;

/// A link of the system's own at `at`; false when this user may make none (Windows without its
/// developer mode).
pub fn link(to: &Path, at: &Path) -> bool {
    #[cfg(unix)]
    return std::os::unix::fs::symlink(to, at).is_ok();
    #[cfg(windows)]
    return match to.is_dir() {
        true => std::os::windows::fs::symlink_dir(to, at),
        false => std::os::windows::fs::symlink_file(to, at),
    }
    .is_ok();
}

/// Lets everyone read the file or the folder.
pub fn open_to_all(path: &Path) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        let mode = if path.is_dir() { 0o755 } else { 0o644 };
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)).unwrap();
    }
    #[cfg(windows)]
    {
        let rights = if path.is_dir() { "(OI)(CI)R" } else { "R" };
        let opened = std::process::Command::new("icacls")
            .arg(path)
            .args(["/grant", &format!("*S-1-1-0:{rights}")])
            .output()
            .unwrap();
        assert!(opened.status.success(), "{opened:?}");
    }
}
