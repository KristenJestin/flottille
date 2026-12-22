//! Opening a folder in the user's editor, or a link, with the system's default handler (`docs/design.md`
//! §10): spawned without a shell, the path as one argument. The tests give their own opener and
//! look at what it was given.

use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::Arc;

pub type Opener = Arc<dyn Fn(&Path) + Send + Sync>;

/// The system's default handler.
pub fn system() -> Opener {
    Arc::new(|path: &Path| {
        let program = if cfg!(target_os = "macos") {
            "open"
        } else {
            "xdg-open"
        };
        let child = Command::new(program)
            .arg(path)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn();
        match child {
            // Waited for off the UI thread, so that it leaves no zombie behind.
            Ok(mut child) => {
                std::thread::spawn(move || child.wait());
            }
            Err(error) => eprintln!("flottille: {program} cannot start: {error}"),
        }
    })
}

/// The system's file manager, showing the folder of the file it is given with the file
/// selected: the desktop's `FileManager1` over D-Bus, `open -R` on macOS; the folder alone with
/// the default handler when neither answers. The file itself is never given to a handler that
/// could run it.
pub fn system_reveal() -> Opener {
    Arc::new(|file: &Path| {
        let file = file.to_owned();
        std::thread::spawn(move || {
            let program = if cfg!(target_os = "macos") {
                "open"
            } else {
                "dbus-send"
            };
            reveal_with(std::ffi::OsStr::new(program), &file, &|folder| {
                system()(folder)
            })
        });
    })
}

/// How long the file manager has to answer before its folder opens without it.
const REVEAL_WAIT_MS: u32 = 3_000;

/// Shows `file` selected in its folder with `program` (`dbus-send`, or macOS's `open`), waiting for
/// its answer: when it says nothing came of it (no file manager owns `FileManager1`, it took too
/// long), `fallback` is given the folder. `dbus-send` without `--print-reply` ends well with no
/// service at all, so it is asked for the reply.
fn reveal_with(program: &std::ffi::OsStr, file: &Path, fallback: &dyn Fn(&Path)) {
    let mut command = Command::new(program);
    if program == std::ffi::OsStr::new("open") {
        command.arg("-R").arg(file);
    } else {
        command
            .args([
                "--session",
                "--print-reply",
                &format!("--reply-timeout={REVEAL_WAIT_MS}"),
                "--dest=org.freedesktop.FileManager1",
                "--type=method_call",
                "/org/freedesktop/FileManager1",
                "org.freedesktop.FileManager1.ShowItems",
            ])
            .arg(format!("array:string:{}", file_address(file)))
            .arg("string:");
    }
    let shown = command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
    if !shown.is_ok_and(|status| status.success())
        && let Some(folder) = file.parent()
    {
        fallback(folder);
    }
}

/// The `file://` address of an absolute path, each byte but the unreserved ones and `/` written
/// `%xx`: what `FileManager1` takes.
fn file_address(path: &Path) -> String {
    use std::os::unix::ffi::OsStrExt as _;
    let mut address = String::from("file://");
    for &byte in path.as_os_str().as_bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' | b'/' => {
                address.push(byte as char)
            }
            _ => address.push_str(&format!("%{byte:02X}")),
        }
    }
    address
}

/// Opens what an agent showed the user (`web show_link`, a path in its message), checked again
/// right before, since it may have changed since the agent showed it: a document with the
/// default handler, a folder in the file manager, and a file a desktop would run never: its
/// folder opens with it selected (`reveal`). Anything else opens nothing, and a failure toast
/// says why.
pub fn shown(
    opener: &Opener,
    reveal: &Opener,
    target: &str,
    fragment: Option<&str>,
    cx: &mut gpui_kit::App,
) {
    use flottille_core::shown::Opening;
    match flottille_core::shown::opening(target) {
        Ok(Opening::Open) => match at_anchor(Path::new(target), fragment) {
            Some(address) => opener(Path::new(&address)),
            None => opener(Path::new(target)),
        },
        Ok(Opening::Folder) => opener(Path::new(target)),
        Ok(Opening::Reveal(_)) => reveal(Path::new(target)),
        Err(why) => gpui_design_system::toast(
            gpui_design_system::Toast::failure(format!("Not opened: {why}")),
            cx,
        ),
    }
}

/// The `file://` address of the HTML file at `path` with `fragment` as its anchor, which the
/// handler opens at it (`/w/mock.html#screen-2`); `None` for no anchor, or a file that is no HTML
/// page, which takes none.
pub fn at_anchor(path: &Path, fragment: Option<&str>) -> Option<String> {
    let fragment = fragment.filter(|fragment| !fragment.is_empty())?;
    let html = path
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| matches!(e.to_ascii_lowercase().as_str(), "html" | "htm" | "xhtml"));
    html.then(|| {
        format!(
            "{}#{}",
            file_address(path),
            file_address(Path::new(fragment)).trim_start_matches("file://")
        )
    })
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::PermissionsExt as _;
    use std::path::{Path, PathBuf};
    use std::sync::Mutex;

    /// A `dbus-send` that acts as the real one with no file manager on the bus: it ends well
    /// unless it is asked for the reply, which never comes. It writes its arguments beside it.
    fn no_file_manager(folder: &Path) -> PathBuf {
        let program = folder.join("dbus-send");
        std::fs::write(
            &program,
            "#!/bin/sh\necho \"$@\" > \"$(dirname \"$0\")/asked\"\n\
             for word in \"$@\"; do [ \"$word\" = --print-reply ] && exit 1; done\nexit 0\n",
        )
        .unwrap();
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
        program
    }

    #[test]
    fn a_reveal_no_file_manager_answers_opens_the_folder() {
        let folder = tempfile::tempdir().unwrap();
        let program = no_file_manager(folder.path());
        let opened = Mutex::new(Vec::new());
        super::reveal_with(
            program.as_os_str(),
            Path::new("/w/out/build.sh"),
            &|folder| opened.lock().unwrap().push(folder.to_owned()),
        );
        assert_eq!(*opened.lock().unwrap(), [PathBuf::from("/w/out")]);
        let asked = std::fs::read_to_string(folder.path().join("asked")).unwrap();
        assert!(asked.contains("--print-reply"), "{asked}");
        assert!(
            asked.contains("array:string:file:///w/out/build.sh"),
            "{asked}"
        );
    }

    #[test]
    fn a_reveal_the_file_manager_answers_opens_nothing_else() {
        let folder = tempfile::tempdir().unwrap();
        let program = folder.path().join("dbus-send");
        std::fs::write(&program, "#!/bin/sh\nexit 0\n").unwrap();
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
        let opened = Mutex::new(Vec::<PathBuf>::new());
        super::reveal_with(program.as_os_str(), Path::new("/w/build.sh"), &|folder| {
            opened.lock().unwrap().push(folder.to_owned())
        });
        assert!(opened.lock().unwrap().is_empty());
    }

    #[test]
    fn an_html_file_opens_at_its_anchor_and_another_file_without_it() {
        assert_eq!(
            super::at_anchor(std::path::Path::new("/w/mock up.html"), Some("screen-2")).as_deref(),
            Some("file:///w/mock%20up.html#screen-2")
        );
        assert_eq!(
            super::at_anchor(std::path::Path::new("/w/notes.md"), Some("intro")),
            None
        );
        assert_eq!(
            super::at_anchor(std::path::Path::new("/w/a.html"), None),
            None
        );
    }

    #[test]
    fn a_file_address_writes_what_is_not_plain() {
        assert_eq!(
            super::file_address(std::path::Path::new("/w/my notes/a#1.sh")),
            "file:///w/my%20notes/a%231.sh"
        );
    }
}
