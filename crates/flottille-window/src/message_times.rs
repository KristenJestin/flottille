//! The times of a bot's page ([`flottille_protocol::message_times`]), on this machine's clock and in
//! its hour format.

use std::ffi::CStr;
use std::sync::OnceLock;

use flottille_protocol::message_times::{self, Moment};

use crate::session::local_offset;

pub(crate) fn moment(ms: u64) -> Moment {
    Moment {
        ms,
        offset: local_offset(ms),
    }
}

/// When a message said at `at` was, read at `now`: what stands over each message a bot told.
pub fn said(at: u64, now: u64) -> String {
    message_times::said(moment(at), moment(now), twelve_hours())
}

/// The day it is at `ms`, counted since 1970: what a time says changes with it alone.
pub fn day(ms: u64) -> i64 {
    moment(ms).day()
}

/// What stands between a message said at `before` and the user's next one, said at `at`, read at
/// `now`: `None` when they are close.
pub fn between(before: u64, at: u64, now: u64) -> Option<String> {
    message_times::between(moment(before), moment(at), moment(now), twelve_hours())
}

/// Whether this machine reads its hours by twelve, as its locale writes a time (`LC_TIME`).
pub(crate) fn twelve_hours() -> bool {
    static TWELVE: OnceLock<bool> = OnceLock::new();
    *TWELVE.get_or_init(|| {
        // SAFETY: the locale is this function's own, made from the environment's names and freed
        // once its format, which lives as long as it, is copied.
        let format = unsafe {
            let locale = libc::newlocale(libc::LC_TIME_MASK, c"".as_ptr(), std::ptr::null_mut());
            if locale.is_null() {
                return false;
            }
            let format = CStr::from_ptr(libc::nl_langinfo_l(libc::T_FMT, locale))
                .to_string_lossy()
                .into_owned();
            libc::freelocale(locale);
            format
        };
        ["%r", "%I", "%l", "%p", "%P"]
            .iter()
            .any(|hours| format.contains(hours))
    })
}
