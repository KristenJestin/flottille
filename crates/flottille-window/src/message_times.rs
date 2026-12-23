//! The time that stands between two messages of a bot's page, as people separate theirs
//! (`docs/bots.md`, "Time separates its messages"): where half an hour passed since the message
//! before, or the day changed, and nowhere else.

use std::ffi::CStr;
use std::sync::OnceLock;

use crate::session::{local_offset, said_at_offset};

/// How long after the message before, in milliseconds, a message has its time over it.
pub const APART: u64 = 30 * 60 * 1000;

/// What stands between a message said at `before` and the next one said at `at`, read at `now` on
/// this machine's clock and in its hour format: `None` when they are close.
pub fn between(before: u64, at: u64, now: u64) -> Option<String> {
    between_at(before, at, now, local_offset, twelve_hours())
}

/// [`between`] where the clock is `offset` seconds east of UTC at an instant, and reads twelve
/// hours or twenty-four.
pub fn between_at(
    before: u64,
    at: u64,
    now: u64,
    offset: impl Fn(u64) -> i64,
    twelve: bool,
) -> Option<String> {
    let local = |ms: u64| (ms / 1000) as i64 + offset(ms);
    let day = |ms: u64| local(ms).div_euclid(86_400);
    if at.saturating_sub(before) < APART && day(at) <= day(before) {
        return None;
    }
    let minutes = local(at).rem_euclid(86_400) / 60;
    let (hour, minute) = (minutes / 60, minutes % 60);
    let time = match twelve {
        true => format!(
            "{}:{minute:02} {}",
            (hour + 11) % 12 + 1,
            if hour < 12 { "AM" } else { "PM" }
        ),
        false => format!("{hour:02}:{minute:02}"),
    };
    Some(match day(now) - day(at) {
        0 => time,
        1 => format!("Yesterday {time}"),
        2..=6 => {
            // 1 January 1970 was a Thursday.
            let weekday = WEEKDAYS[(day(at) + 3).rem_euclid(7) as usize];
            format!("{weekday} {time}")
        }
        _ => {
            let said = said_at_offset(at, offset(at));
            let mut date = said.split(' ');
            let (day, month) = (date.next()?, date.next()?);
            let month = MONTHS.iter().find(|name| name.starts_with(month))?;
            format!("{day} {month} {time}")
        }
    })
}

const WEEKDAYS: [&str; 7] = [
    "Monday",
    "Tuesday",
    "Wednesday",
    "Thursday",
    "Friday",
    "Saturday",
    "Sunday",
];

const MONTHS: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];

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

#[cfg(test)]
mod tests {
    use super::*;

    const MINUTE: u64 = 60_000;
    const HOUR: u64 = 60 * MINUTE;
    const DAY: u64 = 24 * HOUR;
    /// Wednesday 23 December 2026, 00:00 UTC.
    const TODAY: u64 = 1_798_000_000_000 - 1_798_000_000_000 % DAY;

    fn said(before: u64, at: u64) -> Option<String> {
        between_at(before, at, TODAY + 20 * HOUR, |_| 0, false)
    }

    #[test]
    fn a_time_stands_where_half_an_hour_passed_and_where_the_day_changed() {
        let at = TODAY + 9 * HOUR + 12 * MINUTE;
        assert_eq!(said(at - 30 * MINUTE, at).as_deref(), Some("09:12"));
        assert_eq!(said(at - 30 * MINUTE + 1, at), None);
        // Four minutes apart, over midnight.
        let late = TODAY + 2 * MINUTE;
        assert_eq!(said(late - 4 * MINUTE, late).as_deref(), Some("00:02"));
        // A message dated before the one it follows says nothing.
        assert_eq!(said(at, at - 2 * DAY), None);
    }

    #[test]
    fn a_time_says_its_day_when_it_is_not_today() {
        let on = |days: u64, time: u64| said(0, TODAY - days * DAY + time).unwrap();
        assert_eq!(on(1, 18 * HOUR + 40 * MINUTE), "Yesterday 18:40");
        assert_eq!(on(2, 14 * HOUR + 5 * MINUTE), "Monday 14:05");
        assert_eq!(on(6, 14 * HOUR + 5 * MINUTE), "Thursday 14:05");
        assert_eq!(on(7, 14 * HOUR + 5 * MINUTE), "16 December 14:05");
        assert_eq!(on(11, 14 * HOUR + 5 * MINUTE), "12 December 14:05");
    }

    #[test]
    fn a_time_is_in_the_machine_s_hour_format_and_zone() {
        let twelve = |at: u64| between_at(0, at, TODAY + 23 * HOUR, |_| 0, true).unwrap();
        assert_eq!(twelve(TODAY + 9 * HOUR + 12 * MINUTE), "9:12 AM");
        assert_eq!(twelve(TODAY + 5 * MINUTE), "12:05 AM");
        assert_eq!(twelve(TODAY + 12 * HOUR), "12:00 PM");
        assert_eq!(twelve(TODAY + 18 * HOUR + 40 * MINUTE), "6:40 PM");
        // 23:30 UTC the day before is today's, an hour east.
        let at = TODAY - 30 * MINUTE;
        let east = between_at(at - HOUR, at, TODAY + HOUR, |_| 3600, false);
        assert_eq!(east.as_deref(), Some("00:30"));
    }
}
