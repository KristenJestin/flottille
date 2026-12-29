//! What the user's desktop opens: a file, a folder or an address with the system's default handler,
//! and a file shown in its folder. Spawned without a shell, the path as one argument.

use std::path::Path;
#[cfg(not(windows))]
use std::process::{Command, Stdio};

/// Opens `path`, a file, a folder or an address, with the system's default handler. What cannot
/// be is said on the standard error.
#[cfg(not(windows))]
pub fn open(path: &Path) {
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
        // Waited for off the caller's thread, so that it leaves no zombie behind.
        Ok(mut child) => {
            std::thread::spawn(move || child.wait());
        }
        Err(error) => eprintln!("flottille: {program} cannot start: {error}"),
    }
}

/// Opens `path`, a file, a folder or an address, with the system's default handler. What cannot
/// be is said on the standard error.
#[cfg(windows)]
pub fn open(path: &Path) {
    // Windows takes a name with no extension for that of a program beside it: `out` runs `out.exe`,
    // even when `out` is there. A folder is told by its last separator; no ending tells a file.
    let mut path = path.to_owned();
    if path.is_dir() {
        path.push("");
    } else if path.is_file() && !has_an_extension(&path) {
        return reveal(&path);
    }
    // The handler may be a while to start, and may need COM, which is a thread's own.
    std::thread::spawn(move || {
        if let Err(error) = open_here(&path) {
            eprintln!("flottille: {} cannot be opened: {error}", path.display());
        }
    });
}

/// Whether the name of `path` has an extension as Windows reads one, without the dots and the
/// spaces the name ends with.
#[cfg(windows)]
fn has_an_extension(path: &Path) -> bool {
    path.file_name().is_some_and(|name| {
        let name = name.to_string_lossy();
        name.trim_end_matches(['.', ' ']).contains('.')
    })
}

#[cfg(windows)]
fn open_here(path: &Path) -> std::io::Result<()> {
    use windows_sys::Win32::System::Com::{
        COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, CoInitializeEx, CoUninitialize,
    };
    use windows_sys::Win32::UI::Shell::{SEE_MASK_NOASYNC, SHELLEXECUTEINFOW, ShellExecuteExW};
    use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

    let file = crate::windows::wide(path)?;
    let mut asked = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        // This thread ends right after: nothing is left for it to do.
        fMask: SEE_MASK_NOASYNC,
        lpFile: file.as_ptr(),
        nShow: SW_SHOWNORMAL,
        ..Default::default()
    };
    // SAFETY: COM is initialised for this thread and left once if it was; the path, which ends
    // with a zero, outlives the call, and every other field is null.
    unsafe {
        let com = CoInitializeEx(
            std::ptr::null(),
            (COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) as u32,
        );
        let opened = match ShellExecuteExW(&mut asked) {
            0 => Err(std::io::Error::last_os_error()),
            _ => Ok(()),
        };
        if com >= 0 {
            CoUninitialize();
        }
        opened
    }
}

/// Shows `file` selected in its folder in the system's file manager: the desktop's `FileManager1`
/// over D-Bus, `open -R` on macOS, the Explorer on Windows; the folder alone with the default
/// handler when it does not answer. The file itself is never given to a handler that could run it.
pub fn reveal(file: &Path) {
    let file = file.to_owned();
    #[cfg(not(windows))]
    std::thread::spawn(move || {
        let program = if cfg!(target_os = "macos") {
            "open"
        } else {
            "dbus-send"
        };
        reveal_with(std::ffi::OsStr::new(program), &file, &open)
    });
    #[cfg(windows)]
    std::thread::spawn(move || {
        use std::os::windows::process::CommandExt as _;
        // The Explorer reads its own line: a name holds no quote on Windows. It ends with a
        // failure whatever it did, so only a start that fails is told.
        let shown = std::process::Command::new("explorer.exe")
            .raw_arg(format!("/select,\"{}\"", file.display()))
            .status();
        if shown.is_err()
            && let Some(folder) = file.parent()
        {
            open(folder);
        }
    });
}

/// How long the file manager has to answer before its folder opens without it.
#[cfg(not(windows))]
const REVEAL_WAIT_MS: u32 = 3_000;

/// Shows `file` selected in its folder with `program` (`dbus-send`, or macOS's `open`), waiting for
/// its answer: when it says nothing came of it (no file manager owns `FileManager1`, it took too
/// long), `fallback` is given the folder. `dbus-send` without `--print-reply` ends well with no
/// service at all, so it is asked for the reply.
#[cfg(not(windows))]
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

/// The `file://` address of an absolute path, as `FileManager1` and a browser take one.
pub fn file_address(path: &Path) -> String {
    let path = path.as_os_str().as_encoded_bytes();
    if cfg!(windows) {
        // `C:\a b` is `file:///C:/a%20b`, and `\\server\share` is `file://server/share`.
        let path: Vec<u8> = path
            .iter()
            .map(|&byte| if byte == b'\\' { b'/' } else { byte })
            .collect();
        let address = percent_encoded(&path).replacen("%3A", ":", 1);
        return match address.strip_prefix("//") {
            Some(shared) => format!("file://{shared}"),
            None => format!("file:///{}", address.trim_start_matches('/')),
        };
    }
    format!("file://{}", percent_encoded(path))
}

/// `bytes`, each but the unreserved ones and `/` written `%xx`.
pub fn percent_encoded(bytes: &[u8]) -> String {
    let mut encoded = String::with_capacity(bytes.len());
    for &byte in bytes {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' | b'/' => {
                encoded.push(byte as char)
            }
            _ => encoded.push_str(&format!("%{byte:02X}")),
        }
    }
    encoded
}

#[cfg(all(test, not(windows)))]
mod tests {
    use std::path::{Path, PathBuf};
    use std::sync::Mutex;

    /// A `dbus-send` that acts as the real one with no file manager on the bus: it ends well
    /// unless it is asked for the reply, which never comes. It writes its arguments beside it.
    fn no_file_manager(folder: &Path) -> PathBuf {
        let (text, program) = (folder.join("text"), folder.join("dbus-send"));
        std::fs::write(
            &text,
            "#!/bin/sh\necho \"$@\" > \"$(dirname \"$0\")/asked\"\n\
             for word in \"$@\"; do [ \"$word\" = --print-reply ] && exit 1; done\nexit 0\n",
        )
        .unwrap();
        // Copied by a process of its own: a program this one still writes, in a child another test
        // is starting, cannot be run ("Text file busy").
        let made = std::process::Command::new("install")
            .args(["-m", "755"])
            .args([&text, &program])
            .status();
        assert!(made.unwrap().success());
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
        let opened = Mutex::new(Vec::<PathBuf>::new());
        super::reveal_with("true".as_ref(), Path::new("/w/build.sh"), &|folder| {
            opened.lock().unwrap().push(folder.to_owned())
        });
        assert!(opened.lock().unwrap().is_empty());
    }

    #[test]
    fn a_file_address_writes_what_is_not_plain() {
        assert_eq!(
            super::file_address(std::path::Path::new("/w/my notes/a#1.sh")),
            "file:///w/my%20notes/a%231.sh"
        );
    }
}

#[cfg(all(test, windows))]
mod tests {
    use std::path::Path;

    #[test]
    fn a_folder_is_given_with_its_separator_and_a_name_without_an_extension_is_told() {
        let mut folder = Path::new(r"C:\w\out").to_owned();
        folder.push("");
        assert_eq!(folder.as_os_str(), r"C:\w\out\");
        for (path, has) in [
            (r"C:\w.x\out", false),
            (r"C:\w\out. .", false),
            (r"C:\w\out.txt", true),
        ] {
            assert_eq!(super::has_an_extension(Path::new(path)), has, "{path}");
        }
    }

    #[test]
    fn a_file_address_names_its_drive_or_its_server() {
        for (path, address) in [
            (
                r"C:\w\my notes\a#1.html",
                "file:///C:/w/my%20notes/a%231.html",
            ),
            (r"\\server\share\a.html", "file://server/share/a.html"),
        ] {
            assert_eq!(super::file_address(Path::new(path)), address);
        }
    }
}
