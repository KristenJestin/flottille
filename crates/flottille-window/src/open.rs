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
            let shown = if cfg!(target_os = "macos") {
                Command::new("open").arg("-R").arg(&file).status()
            } else {
                Command::new("dbus-send")
                    .args([
                        "--session",
                        "--dest=org.freedesktop.FileManager1",
                        "--type=method_call",
                        "/org/freedesktop/FileManager1",
                        "org.freedesktop.FileManager1.ShowItems",
                    ])
                    .arg(format!("array:string:{}", file_address(&file)))
                    .arg("string:")
                    .stdin(Stdio::null())
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .status()
            };
            if !shown.is_ok_and(|status| status.success())
                && let Some(folder) = file.parent()
            {
                system()(folder);
            }
        });
    })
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
pub fn shown(opener: &Opener, reveal: &Opener, target: &str, cx: &mut gpui_kit::App) {
    use flottille_core::shown::Opening;
    match flottille_core::shown::opening(target) {
        Ok(Opening::Open | Opening::Folder) => opener(Path::new(target)),
        Ok(Opening::Reveal(_)) => reveal(Path::new(target)),
        Err(why) => gpui_design_system::toast(
            gpui_design_system::Toast::failure(format!("Not opened: {why}")),
            cx,
        ),
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_file_address_writes_what_is_not_plain() {
        assert_eq!(
            super::file_address(std::path::Path::new("/w/my notes/a#1.sh")),
            "file:///w/my%20notes/a%231.sh"
        );
    }
}
