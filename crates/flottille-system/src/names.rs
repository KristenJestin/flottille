//! When two names are one for the disk. A Unix system tells every two names apart; the disk of macOS
//! finds `.git` by `.GIT`, and `ß` by `SS`: what is judged by a name there is compared as the disk
//! does, whether a file has it already or not. A disk formatted to tell cases apart is judged the
//! same: what is refused too much there is only a name written in another case. Windows folds names
//! too, in its own way: it is not written yet, the daemon, which judges by them, not being built there.

use std::borrow::Cow;
use std::ffi::OsStr;
use std::path::{Component, Path, PathBuf};

/// `name` as the disk compares it: two names are one when this is the same for both.
#[cfg(not(target_os = "macos"))]
pub fn folded(name: &str) -> Cow<'_, str> {
    Cow::Borrowed(name)
}

/// `name` as the disk compares it: two names are one when this is the same for both.
#[cfg(target_os = "macos")]
pub fn folded(name: &str) -> Cow<'_, str> {
    if !name.is_ascii() {
        return Cow::Owned(unicode_folded(name));
    }
    match name.bytes().any(|byte| byte.is_ascii_uppercase()) {
        true => Cow::Owned(name.to_ascii_lowercase()),
        false => Cow::Borrowed(name),
    }
}

/// Decomposed, and each letter folded whole (`ß` is `ss`, the long `ſ` is `s`).
#[cfg(target_os = "macos")]
fn unicode_folded(name: &str) -> String {
    use core_foundation_sys::base::{CFRange, CFRelease, kCFAllocatorDefault};
    use core_foundation_sys::string::{
        CFStringCreateMutableCopy, CFStringCreateWithBytes, CFStringFold, CFStringGetBytes,
        CFStringGetLength, CFStringNormalize, kCFCompareCaseInsensitive, kCFStringEncodingUTF8,
        kCFStringNormalizationFormD,
    };
    // SAFETY: the bytes are UTF-8 of the length given; each string made is released once, and the
    // buffer is as long as the call is told, which first says how much it needs.
    unsafe {
        let given = CFStringCreateWithBytes(
            kCFAllocatorDefault,
            name.as_ptr(),
            name.len() as _,
            kCFStringEncodingUTF8,
            0,
        );
        if given.is_null() {
            return name.to_lowercase();
        }
        let text = CFStringCreateMutableCopy(kCFAllocatorDefault, 0, given);
        CFRelease(given.cast());
        if text.is_null() {
            return name.to_lowercase();
        }
        CFStringNormalize(text, kCFStringNormalizationFormD);
        CFStringFold(text, kCFCompareCaseInsensitive, std::ptr::null());
        CFStringNormalize(text, kCFStringNormalizationFormD);
        let whole = CFRange {
            location: 0,
            length: CFStringGetLength(text.cast_const()),
        };
        let read = |buffer: *mut u8, most: usize| {
            let mut used = 0;
            CFStringGetBytes(
                text.cast_const(),
                whole,
                kCFStringEncodingUTF8,
                0,
                0,
                buffer,
                most as _,
                &mut used,
            );
            used as usize
        };
        let mut bytes = vec![0; read(std::ptr::null_mut(), 0)];
        let used = read(bytes.as_mut_ptr(), bytes.len());
        CFRelease(text.cast_const().cast());
        bytes.truncate(used);
        String::from_utf8(bytes).unwrap_or_else(|_| name.to_lowercase())
    }
}

/// Whether the disk finds what is named `one` by `other`.
pub fn same_name(one: &OsStr, other: &OsStr) -> bool {
    one == other
        || cfg!(target_os = "macos")
            && folded(&one.to_string_lossy()) == folded(&other.to_string_lossy())
}

/// What `path` has below `folder`, when it is in it or is it, each part compared as the disk does.
pub fn below(path: &Path, folder: &Path) -> Option<PathBuf> {
    let mut parts = path.components();
    for wanted in folder.components() {
        let same = match (parts.next()?, wanted) {
            (Component::Normal(part), Component::Normal(wanted)) => same_name(part, wanted),
            (part, wanted) => part == wanted,
        };
        if !same {
            return None;
        }
    }
    Some(parts.as_path().to_owned())
}

/// Whether `path` is `folder` or in it, each part compared as the disk does.
pub fn within(path: &Path, folder: &Path) -> bool {
    below(path, folder).is_some()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_path_is_in_a_folder_as_the_disk_compares_their_names() {
        let own = Path::new("/home/a/.zshenv");
        assert!(within(own, own));
        assert_eq!(
            below(Path::new("/home/a/x/y"), Path::new("/home/a")),
            Some(PathBuf::from("x/y"))
        );
        assert!(!within(Path::new("/home/ab"), Path::new("/home/a")));
        assert!(!within(Path::new("/home"), Path::new("/home/a")));
        assert!(!within(Path::new("home/a"), Path::new("/home/a")));
        let another = within(Path::new("/HOME/a/.Zshenv"), own);
        assert_eq!(another, cfg!(target_os = "macos"));
    }

    /// The disk itself says it: what is written under one name is looked for under the other. Not on
    /// Windows, whose folding is not written yet.
    #[cfg(unix)]
    #[test]
    fn two_names_are_one_when_the_disk_finds_a_file_by_both() {
        let folder = tempfile::tempdir().unwrap();
        for (at, (one, other)) in [
            (".git", ".GIT"),
            (".git", ".gix"),
            (".ssh", ".\u{17f}\u{17f}h"),
            ("stra\u{df}e", "STRASSE"),
            ("\u{e9}t\u{e9}", "E\u{301}TE\u{301}"),
            ("\u{3c3}", "\u{3c2}"),
            ("k", "\u{212a}"),
            ("\u{fb01}le", "file"),
            ("i", "\u{130}"),
            ("i", "\u{131}"),
            ("a", "\u{e0}"),
        ]
        .into_iter()
        .enumerate()
        {
            let own = folder.path().join(at.to_string());
            std::fs::create_dir(&own).unwrap();
            std::fs::write(own.join(one), "").unwrap();
            let found = std::fs::symlink_metadata(own.join(other)).is_ok();
            assert_eq!(
                same_name(OsStr::new(one), OsStr::new(other)),
                found,
                "{one} and {other}"
            );
        }
    }
}
