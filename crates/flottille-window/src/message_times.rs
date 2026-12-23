//! The time that stands between two messages of a bot's page ([`flottille_protocol::message_times`]),
//! on this machine's clock and in its hour format.

use std::ffi::CStr;
use std::sync::OnceLock;

use flottille_protocol::message_times::{self, Moment};

use crate::session::local_offset;

/// What stands between a message said at `before` and the next one said at `at`, read at `now`:
/// `None` when they are close.
pub fn between(before: u64, at: u64, now: u64) -> Option<String> {
    let moment = |ms| Moment {
        ms,
        offset: local_offset(ms),
    };
    message_times::between(moment(before), moment(at), moment(now), twelve_hours())
}

/// Whether this machine reads its hours by twelve, as its locale writes a time (`LC_TIME`).
fn twelve_hours() -> bool {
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
