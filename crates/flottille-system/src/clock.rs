//! How the user reads the time.

/// Whether the user reads the hours by twelve, as their system writes a time: the locale of the
/// environment (`LC_TIME`).
#[cfg(not(any(target_os = "macos", windows)))]
pub fn twelve_hours() -> bool {
    // SAFETY: the locale is this function's own, made from the environment's names and freed
    // once its format, which lives as long as it, is copied.
    let format = unsafe {
        let locale = libc::newlocale(libc::LC_TIME_MASK, c"".as_ptr(), std::ptr::null_mut());
        if locale.is_null() {
            return false;
        }
        let format = std::ffi::CStr::from_ptr(libc::nl_langinfo_l(libc::T_FMT, locale))
            .to_string_lossy()
            .into_owned();
        libc::freelocale(locale);
        format
    };
    ["%r", "%I", "%l", "%p", "%P"]
        .iter()
        .any(|hours| format.contains(hours))
}

/// Whether the user reads the hours by twelve, as their system writes a time: their region and
/// their own choice in System Settings. A program started from the Dock has no locale in its
/// environment.
#[cfg(target_os = "macos")]
pub fn twelve_hours() -> bool {
    use core_foundation_sys::base::{CFRange, CFRelease, kCFAllocatorDefault};
    use core_foundation_sys::date_formatter::CFDateFormatterCreateDateFormatFromTemplate;
    use core_foundation_sys::locale::CFLocaleCopyCurrent;
    use core_foundation_sys::string::{
        CFStringCreateWithCString, CFStringGetCharacters, CFStringGetLength, kCFStringEncodingUTF8,
    };
    // SAFETY: each object is checked before it is read, used before it is released, and released
    // once; the characters are written into a buffer of the length asked.
    let pattern = unsafe {
        // "j" is the hour as the user reads it.
        let hour =
            CFStringCreateWithCString(kCFAllocatorDefault, c"j".as_ptr(), kCFStringEncodingUTF8);
        if hour.is_null() {
            return false;
        }
        let locale = CFLocaleCopyCurrent();
        let format =
            CFDateFormatterCreateDateFormatFromTemplate(kCFAllocatorDefault, hour, 0, locale);
        CFRelease(hour.cast());
        if !locale.is_null() {
            CFRelease(locale.cast());
        }
        if format.is_null() {
            return false;
        }
        let length = CFStringGetLength(format);
        let mut pattern = vec![0u16; length as usize];
        let whole = CFRange {
            location: 0,
            length,
        };
        CFStringGetCharacters(format, whole, pattern.as_mut_ptr());
        CFRelease(format.cast());
        pattern
    };
    by_twelve(&String::from_utf16_lossy(&pattern))
}

/// Whether the user reads the hours by twelve, as their system writes a time: their region and
/// their own choice in the settings of Windows.
#[cfg(windows)]
pub fn twelve_hours() -> bool {
    use windows_sys::Win32::Globalization::{GetLocaleInfoEx, LOCALE_SSHORTTIME};
    // The longest a time's pattern may be, as Windows says, is 80 characters.
    let mut pattern = [0u16; 80];
    // SAFETY: no name is the user's own locale; the buffer is of the length given.
    let written = unsafe {
        GetLocaleInfoEx(
            std::ptr::null(),
            LOCALE_SSHORTTIME,
            pattern.as_mut_ptr(),
            pattern.len() as i32,
        )
    };
    by_twelve(&String::from_utf16_lossy(
        &pattern[..usize::try_from(written).unwrap_or(0)],
    ))
}

/// Whether a time's pattern, as Unicode and Windows write one, has its hours by twelve (`h`, `K`):
/// what is between quotes is said as it is (`HH 'h' mm`).
#[cfg(any(target_os = "macos", windows, test))]
fn by_twelve(pattern: &str) -> bool {
    pattern
        .split('\'')
        .step_by(2)
        .any(|part| part.contains(['h', 'K']))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pattern_says_whether_its_hours_go_by_twelve() {
        for twelve in ["h:mm tt", "hh:mm", "h a", "K:mm a"] {
            assert!(by_twelve(twelve), "{twelve}");
        }
        for whole in ["HH:mm", "H:mm", "HH", "HH 'h' mm", ""] {
            assert!(!by_twelve(whole), "{whole}");
        }
    }

    #[test]
    fn the_system_says_how_the_user_reads_the_hours() {
        // Either is right: it is the user's. It answers, and the same twice.
        assert_eq!(twelve_hours(), twelve_hours());
    }
}
