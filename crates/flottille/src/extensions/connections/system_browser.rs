//! The system's own Chromium as the agent's browser (#1763): Playwright MCP is given
//! `--executable-path` only for a browser the system installed, which no user's program can stand
//! in for, since the program named runs as the browser, with its profile and the passwords a login
//! fills. Playwright is built for one Chromium version: a system one far from it starts, and the
//! connection's card and `flottille doctor` say so.

use std::os::unix::fs::MetadataExt as _;
use std::path::{Component, Path, PathBuf};

/// The folders the system installs its browsers in: the distribution's packages and the vendors'
/// (`/opt/google/chrome`). Not the snaps' (`/snap/bin`): a snap cannot start confined.
pub const SYSTEM_FOLDERS: [&str; 4] = ["/usr/bin", "/usr/lib", "/usr/lib64", "/opt"];

/// The names of a Chromium's program, as the distributions and the vendors install it.
pub const NAMES: &str = "chromium, chromium-browser, google-chrome…, chrome, msedge…, brave…";

/// How many major versions a browser may be from the Chromium Playwright is built for before the
/// card says it may misbehave.
const FEW: u64 = 2;

/// The system the check reads: where its root is and who owns what it installed.
pub struct System {
    root: PathBuf,
    owner: u32,
}

impl System {
    /// A system whose root is `root`, owned by `owner`: a test's.
    #[cfg(test)]
    pub fn at(root: PathBuf, owner: u32) -> Self {
        Self { root, owner }
    }

    /// This machine's: `/`, owned by root. A test build may be given a folder of its own as the
    /// system's root (`FLOTTILLE_TEST_SYSTEM_ROOT`), owned by the user who runs it, as no test
    /// can make a file root's.
    pub fn here() -> Self {
        let root = std::env::var_os("FLOTTILLE_TEST_SYSTEM_ROOT")
            .filter(|_| cfg!(debug_assertions))
            .and_then(|root| std::fs::canonicalize(root).ok());
        match root {
            // SAFETY: getuid cannot fail.
            Some(root) => Self {
                root,
                owner: unsafe { libc::getuid() },
            },
            None => Self {
                root: PathBuf::from("/"),
                owner: 0,
            },
        }
    }
}

/// Whether `name`, a program's file name, is a Chromium's.
fn named_chromium(name: &str) -> bool {
    matches!(name, "chromium" | "chromium-browser" | "chrome")
        || ["google-chrome", "msedge", "brave"]
            .iter()
            .any(|prefix| name.starts_with(prefix))
}

/// Why `given`, the value of Playwright's `--executable-path`, is not a browser the system
/// installed: an absolute path under one of [`SYSTEM_FOLDERS`], named as a Chromium, each folder
/// and link on its way and on the way to the file it leads to owned by root and written by no
/// one else, the file a regular executable that the user cannot write. `None` when it is one.
pub fn not_a_system_browser(given: &str, system: &System) -> Option<String> {
    let path = Path::new(given);
    if !path.is_absolute()
        || path
            .components()
            .any(|part| matches!(part, Component::ParentDir | Component::CurDir))
    {
        return Some("it is not an absolute path".to_owned());
    }
    let Ok(inside) = path.strip_prefix(&system.root) else {
        return Some(under_none());
    };
    let inside = Path::new("/").join(inside);
    if inside.starts_with("/snap") {
        return Some(
            "a snap's browser cannot start confined (Landlock's no_new_privs keeps snap-confine \
             from its privileges): a plain package of it can"
                .to_owned(),
        );
    }
    if !SYSTEM_FOLDERS
        .iter()
        .any(|folder| inside.starts_with(folder))
    {
        return Some(under_none());
    }
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    if !named_chromium(&name) {
        return Some(format!("its name is not a Chromium's ({NAMES})"));
    }
    let file = match resolved(path, system) {
        Ok(file) => file,
        Err(why) => return Some(why),
    };
    let Ok(found) = std::fs::metadata(&file) else {
        return Some("it does not exist".to_owned());
    };
    if !found.is_file() || found.mode() & 0o111 == 0 {
        return Some("it is not an executable file".to_owned());
    }
    if writable(&file) {
        return Some("the user can write it".to_owned());
    }
    None
}

/// The links a resolution follows at most, as the kernel's.
const LINKS: usize = 40;

/// The file `path` leads to, resolved one part at a time as the kernel does: each folder, link
/// and file met on the way, those of every link's target included, is the system's alone
/// (`not_the_systems`), so that no link met can be made to lead elsewhere. Why not, else.
fn resolved(path: &Path, system: &System) -> Result<PathBuf, String> {
    let missing = || "it does not exist".to_owned();
    let mut at = PathBuf::from("/");
    let mut rest: std::collections::VecDeque<std::ffi::OsString> = path
        .components()
        .skip(1)
        .map(|part| part.as_os_str().to_owned())
        .collect();
    let mut followed = 0;
    let checked = |step: &Path, found: &std::fs::Metadata| match step.starts_with(&system.root) {
        true => not_the_systems(found, system).map_or(Ok(()), Err),
        false => Ok(()),
    };
    checked(&at, &std::fs::symlink_metadata(&at).map_err(|_| missing())?)?;
    while let Some(part) = rest.pop_front() {
        match part.to_str() {
            Some(".") => continue,
            Some("..") => {
                at.pop();
                continue;
            }
            _ => {}
        }
        let step = at.join(&part);
        let found = std::fs::symlink_metadata(&step).map_err(|_| missing())?;
        checked(&step, &found)?;
        if !found.file_type().is_symlink() {
            at = step;
            continue;
        }
        followed += 1;
        if followed > LINKS {
            return Err("it goes through too many links".to_owned());
        }
        let target = std::fs::read_link(&step).map_err(|_| missing())?;
        if target.is_absolute() {
            at = PathBuf::from("/");
        }
        for part in target
            .components()
            .rev()
            .filter(|part| !matches!(part, Component::RootDir))
        {
            rest.push_front(part.as_os_str().to_owned());
        }
    }
    if !at.starts_with(&system.root) {
        return Err("it leads out of the system's folders".to_owned());
    }
    Ok(at)
}

fn under_none() -> String {
    format!("it is under none of {}", SYSTEM_FOLDERS.join(", "))
}

/// Why `found`, a file, folder or link on a system browser's way, is not the system's alone: not
/// owned by root, or written by another (a link's own mode says nothing).
fn not_the_systems(found: &std::fs::Metadata, system: &System) -> Option<String> {
    let link = found.file_type().is_symlink();
    let what = if link { "a link" } else { "a file or folder" };
    if found.uid() != system.owner {
        return Some(format!("{what} on its way is not owned by root"));
    }
    if !link && found.mode() & 0o022 != 0 {
        return Some(format!(
            "{what} on its way can be written by others than root"
        ));
    }
    None
}

/// Whether this user can write `file`, its access lists included.
fn writable(file: &Path) -> bool {
    use std::os::unix::ffi::OsStrExt as _;
    let Ok(path) = std::ffi::CString::new(file.as_os_str().as_bytes()) else {
        return true;
    };
    // SAFETY: a C string alive for the call.
    unsafe { libc::access(path.as_ptr(), libc::W_OK) == 0 }
}

/// The value of `--executable-path` among `after`, the words the server's command gives its
/// program.
pub fn executable_path(after: &[String]) -> Option<String> {
    let mut words = after.iter();
    while let Some(word) = words.next() {
        if word == "--executable-path" {
            return words.next().cloned();
        }
        if let Some(value) = word.strip_prefix("--executable-path=") {
            return Some(value.to_owned());
        }
    }
    None
}

/// The version a browser says of itself (`Chromium 140.0.7339.185 built on Debian…`, `Google
/// Chrome 141.0.7390.54`): its first word of numbers and dots.
pub fn version_said(said: &str) -> Option<String> {
    said.split_whitespace()
        .find(|word| word.contains('.') && word.chars().all(|c| c.is_ascii_digit() || c == '.'))
        .map(str::to_owned)
}

fn major(version: &str) -> Option<u64> {
    version.split('.').next()?.parse().ok()
}

/// The Chromium version the playwright-core beside `entry` (Playwright MCP's own script, in
/// `node_modules/@playwright/mcp/`) is built for, as its `browsers.json` says it: found as Node
/// finds a package, in the `node_modules` of each folder above.
pub fn built_for(entry: &Path) -> Option<String> {
    entry.ancestors().skip(1).find_map(|folder| {
        let file = folder.join("node_modules/playwright-core/browsers.json");
        let read: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(file).ok()?).ok()?;
        read["browsers"]
            .as_array()?
            .iter()
            .find(|browser| browser["name"] == "chromium")?["browserVersion"]
            .as_str()
            .map(str::to_owned)
    })
}

/// What the card and doctor say of the browser `path` at `version`, Playwright built for
/// `expected`: nothing when their major versions are a few apart at most.
pub fn far_apart(path: &str, version: &str, expected: &str) -> Option<String> {
    let (is, wanted) = (major(version)?, major(expected)?);
    (is.abs_diff(wanted) > FEW).then(|| {
        format!(
            "the agent's browser {path} is Chromium {version}, and Playwright is built for \
             Chromium {expected}: it starts, and may misbehave"
        )
    })
}

/// What the browser `path` says of its version (`--version`), run confined, with no environment
/// but its `PATH`, within a few seconds.
pub async fn version_of(path: &str) -> Option<String> {
    let mut command = tokio::process::Command::new(path);
    command
        .arg("--version")
        .env_clear()
        .env("PATH", "/usr/local/bin:/usr/bin:/bin")
        .current_dir("/")
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .kill_on_drop(true);
    crate::children::in_own_session(&mut command);
    let child = crate::confine::confined(&mut command)
        .and_then(crate::children::spawn)
        .ok()?;
    let output = tokio::time::timeout(std::time::Duration::from_secs(10), child.wait_with_output())
        .await
        .ok()?
        .ok()?;
    version_said(&String::from_utf8_lossy(&output.stdout))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt as _;

    /// A system root of the test's own, owned by its user as root, with a browser at `at`
    /// (`/usr/lib/chromium/chromium`) in `mode`.
    fn system_with(at: &str, mode: u32) -> (tempfile::TempDir, System, String) {
        let folder = tempfile::tempdir().unwrap();
        let root = std::fs::canonicalize(folder.path()).unwrap();
        let file = root.join(at.trim_start_matches('/'));
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(&file, "#!/bin/sh\necho Chromium 140.0.7339.185\n").unwrap();
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(mode)).unwrap();
        // SAFETY: getuid cannot fail.
        let system = System {
            root,
            owner: unsafe { libc::getuid() },
        };
        let given = file.to_string_lossy().into_owned();
        (folder, system, given)
    }

    #[test]
    fn a_system_chromium_owned_by_root_is_accepted() {
        for at in [
            "/usr/lib/chromium/chromium",
            "/usr/bin/chromium-browser",
            "/opt/google/chrome/google-chrome",
            "/usr/lib64/brave-browser/brave",
        ] {
            let (_folder, system, given) = system_with(at, 0o555);
            assert_eq!(not_a_system_browser(&given, &system), None, "{at}");
        }
    }

    #[test]
    fn a_system_chromium_through_a_link_of_roots_is_accepted() {
        let (_folder, system, _) = system_with("/usr/lib/chromium/chromium", 0o555);
        let link = system.root.join("usr/bin/chromium");
        std::fs::create_dir_all(link.parent().unwrap()).unwrap();
        std::os::unix::fs::symlink("../lib/chromium/chromium", &link).unwrap();
        assert_eq!(not_a_system_browser(link.to_str().unwrap(), &system), None);
    }

    #[test]
    fn a_path_the_user_owns_or_can_write_is_refused_with_the_reason() {
        // Owned by another than root: the user's own file, root being someone else.
        let (_folder, system, given) = system_with("/usr/lib/chromium/chromium", 0o555);
        let others = System {
            root: system.root.clone(),
            owner: system.owner + 1,
        };
        let said = not_a_system_browser(&given, &others).unwrap();
        assert!(said.contains("not owned by root"), "{said}");
        // Writable by the user.
        let (_folder, system, given) = system_with("/usr/lib/chromium/chromium", 0o755);
        let said = not_a_system_browser(&given, &system).unwrap();
        assert!(said.contains("the user can write it"), "{said}");
        // Writable by others.
        let (_folder, system, given) = system_with("/usr/lib/chromium/chromium", 0o577);
        let said = not_a_system_browser(&given, &system).unwrap();
        assert!(said.contains("written by others"), "{said}");
        // A folder on its way writable by others.
        let (_folder, system, given) = system_with("/opt/chrome/chrome", 0o555);
        std::fs::set_permissions(
            system.root.join("opt/chrome"),
            std::fs::Permissions::from_mode(0o777),
        )
        .unwrap();
        let said = not_a_system_browser(&given, &system).unwrap();
        assert!(said.contains("written by others"), "{said}");
        // A link on its way to the user's own file: it leads out of the system's folders.
        let (_folder, system, _) = system_with("/usr/lib/chromium/chromium", 0o555);
        let elsewhere = tempfile::tempdir().unwrap();
        let own = elsewhere.path().join("chromium");
        std::fs::write(&own, "#!/bin/sh\n").unwrap();
        std::fs::set_permissions(&own, std::fs::Permissions::from_mode(0o555)).unwrap();
        let link = system.root.join("usr/bin/chromium");
        std::fs::create_dir_all(link.parent().unwrap()).unwrap();
        std::os::unix::fs::symlink(&own, &link).unwrap();
        let said = not_a_system_browser(link.to_str().unwrap(), &system).unwrap();
        assert!(said.contains("leads out"), "{said}");
        // A link met on the way, in a folder others can write, which could be made to lead
        // elsewhere: its target is the system's, the link is not.
        let (_folder, system, _) = system_with("/usr/lib/chromium/chromium", 0o555);
        let shared = system.root.join("var/shared");
        std::fs::create_dir_all(&shared).unwrap();
        std::fs::set_permissions(&shared, std::fs::Permissions::from_mode(0o777)).unwrap();
        std::os::unix::fs::symlink("../../usr/lib/chromium/chromium", shared.join("chromium"))
            .unwrap();
        let link = system.root.join("usr/bin/chromium");
        std::fs::create_dir_all(link.parent().unwrap()).unwrap();
        std::os::unix::fs::symlink("../../var/shared/chromium", &link).unwrap();
        let said = not_a_system_browser(link.to_str().unwrap(), &system).unwrap();
        assert!(said.contains("written by others"), "{said}");
        // A snap's: it cannot start confined.
        let (_folder, system, given) = system_with("/snap/bin/chromium", 0o555);
        let said = not_a_system_browser(&given, &system).unwrap();
        assert!(said.contains("snap"), "{said}");
        assert!(said.contains("confined"), "{said}");
        // Outside the system's folders, by another name, relative, missing, not executable.
        let (_folder, system, _) = system_with("/usr/lib/chromium/chromium", 0o555);
        let at = |path: &str| format!("{}{path}", system.root.display());
        for (given, says) in [
            (at("/home/u/chromium"), "under none of"),
            (at("/tmp/chrome"), "under none of"),
            ("/tmp/chrome".to_owned(), "under none of"),
            (at("/usr/bin/sh"), "not a Chromium"),
            ("usr/bin/chromium".to_owned(), "not an absolute path"),
            (at("/usr/lib/../bin/chromium"), "not an absolute path"),
            (at("/usr/bin/chromium-browser"), "does not exist"),
        ] {
            let said = not_a_system_browser(&given, &system).unwrap_or_default();
            assert!(said.contains(says), "{given}: {said}");
        }
        let (_folder, system, given) = system_with("/usr/lib/chromium/chromium", 0o444);
        let said = not_a_system_browser(&given, &system).unwrap();
        assert!(said.contains("not an executable file"), "{said}");
    }

    #[test]
    fn this_machines_system_is_roots() {
        let said = not_a_system_browser("/tmp/chrome", &System::here()).unwrap();
        assert!(said.contains("under none of"), "{said}");
    }

    #[test]
    fn the_executable_path_is_read_from_the_options() {
        let words = |line: &[&str]| line.iter().map(|w| (*w).to_owned()).collect::<Vec<_>>();
        assert_eq!(
            executable_path(&words(&[
                "--browser",
                "chromium",
                "--executable-path",
                "/a"
            ])),
            Some("/a".to_owned())
        );
        assert_eq!(
            executable_path(&words(&["--executable-path=/b"])),
            Some("/b".to_owned())
        );
        assert_eq!(executable_path(&words(&["--browser", "chromium"])), None);
    }

    #[test]
    fn a_browser_whose_version_is_far_from_playwrights_starts_and_says_so() {
        assert_eq!(
            version_said("Chromium 140.0.7339.185 built on Debian GNU/Linux 13 (trixie)\n"),
            Some("140.0.7339.185".to_owned())
        );
        assert_eq!(
            version_said("Google Chrome 141.0.7390.54 \n"),
            Some("141.0.7390.54".to_owned())
        );
        assert_eq!(version_said("no version"), None);
        assert_eq!(
            far_apart("/usr/bin/chromium", "140.0.7339.185", "142.0.7444.0"),
            None
        );
        let said = far_apart("/usr/bin/chromium", "131.0.6778.85", "142.0.7444.0").unwrap();
        for words in [
            "/usr/bin/chromium",
            "131.0.6778.85",
            "142.0.7444.0",
            "misbehave",
        ] {
            assert!(said.contains(words), "{words}: {said}");
        }
    }

    #[test]
    fn the_chromium_playwright_is_built_for_is_read_beside_its_server() {
        let folder = tempfile::tempdir().unwrap();
        let modules = folder.path().join("lib/node_modules");
        let entry = modules.join("@playwright/mcp/cli.js");
        std::fs::create_dir_all(entry.parent().unwrap()).unwrap();
        std::fs::write(&entry, "").unwrap();
        assert_eq!(built_for(&entry), None);
        let core = modules.join("playwright-core");
        std::fs::create_dir_all(&core).unwrap();
        std::fs::write(
            core.join("browsers.json"),
            r#"{"browsers": [{"name": "chromium", "revision": "1200",
                "browserVersion": "142.0.7444.0"},
                {"name": "firefox", "revision": "1490", "browserVersion": "144.0"}]}"#,
        )
        .unwrap();
        assert_eq!(built_for(&entry), Some("142.0.7444.0".to_owned()));
    }
}
