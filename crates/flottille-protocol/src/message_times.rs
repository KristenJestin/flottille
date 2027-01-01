//! The times of a bot's page (`docs/bots.md`, "Each message it told has its time above it"): the
//! one over each message the bot told, and the one that stands before a message of the user's
//! where half an hour passed since the message before, or the day changed. One rule and the same
//! words for every client, each giving its own clock.

/// How long after the message before, in milliseconds, a message of the user's has a time over it.
pub const APART: u64 = 30 * 60 * 1000;

/// An instant on the reader's clock.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Moment {
    /// Milliseconds since the epoch.
    pub ms: u64,
    /// How far east of UTC the clock is at that instant, in seconds.
    pub offset: i64,
}

impl Moment {
    fn local(self) -> i64 {
        (self.ms / 1000) as i64 + self.offset
    }

    /// The day it is on that clock, counted since 1970.
    pub fn day(self) -> i64 {
        self.local().div_euclid(86_400)
    }
}

/// What stands between a message said at `before` and the user's next one, said at `at`, read at
/// `now` on a clock of twelve hours or of twenty-four: `None` when they are close.
pub fn between(before: Moment, at: Moment, now: Moment, twelve: bool) -> Option<String> {
    if at.ms.saturating_sub(before.ms) < APART && at.day() <= before.day() {
        return None;
    }
    Some(said(at, now, twelve))
}

/// When a message said at `at` was, read at `now` on a clock of twelve hours or of twenty-four:
/// `16:12` today, `Yesterday 18:40`, `Monday 14:05` within the week, `12 December 14:05` before.
pub fn said(at: Moment, now: Moment, twelve: bool) -> String {
    let time = clock(at, twelve);
    match now.day() - at.day() {
        0 => time,
        1 => format!("Yesterday {time}"),
        2..=6 => {
            format!("{} {time}", weekday(at.day()))
        }
        _ => {
            let (day, month) = day_and_month(at.day());
            format!("{day} {month} {time}")
        }
    }
}

/// When something was said, in the few letters a line of a list has room for: `16:12` today, `Tue`
/// within the week, `12 Dec` before.
pub fn brief(at: Moment, now: Moment, twelve: bool) -> String {
    match now.day() - at.day() {
        ..=0 => clock(at, twelve),
        1..=6 => weekday(at.day())[..3].to_owned(),
        _ => {
            let (day, month) = day_and_month(at.day());
            format!("{day} {}", &month[..3])
        }
    }
}

/// When something is due, read at `now`, in the few letters a line of a list has room for: `today
/// 18:00`, `tomorrow 09:00`, `Mon 08:30` within the week, `11 Jan 08:30` beyond.
pub fn due(at: Moment, now: Moment, twelve: bool) -> String {
    let time = clock(at, twelve);
    match at.day() - now.day() {
        ..=0 => format!("today {time}"),
        1 => format!("tomorrow {time}"),
        2..=6 => format!("{} {time}", &weekday(at.day())[..3]),
        _ => {
            let (day, month) = day_and_month(at.day());
            format!("{day} {} {time}", &month[..3])
        }
    }
}

/// A date in full: `Monday 11 January, 08:30`.
pub fn in_full(at: Moment, twelve: bool) -> String {
    let (day, month) = day_and_month(at.day());
    let time = clock(at, twelve);
    format!("{} {day} {month}, {time}", weekday(at.day()))
}

/// The time of day of `at`, on a clock of twelve hours or of twenty-four: `16:12`, `4:12 PM`.
pub fn clock(at: Moment, twelve: bool) -> String {
    let minutes = at.local().rem_euclid(86_400) / 60;
    let (hour, minute) = (minutes / 60, minutes % 60);
    match twelve {
        true => format!(
            "{}:{minute:02} {}",
            (hour + 11) % 12 + 1,
            if hour < 12 { "AM" } else { "PM" }
        ),
        false => format!("{hour:02}:{minute:02}"),
    }
}

/// The day of the week of a count of days since 1970: 1 January 1970 was a Thursday.
pub(crate) fn weekday(days: i64) -> &'static str {
    WEEKDAYS[(days + 3).rem_euclid(7) as usize]
}

/// The day of the month and the month of a count of days since 1970 (Howard Hinnant's
/// `civil_from_days`).
pub(crate) fn day_and_month(days: i64) -> (i64, &'static str) {
    let doe = (days + 719_468).rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 2 } else { mp - 10 };
    (day, MONTHS[month as usize])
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

#[cfg(test)]
mod tests {
    use super::*;

    const MINUTE: u64 = 60_000;
    const HOUR: u64 = 60 * MINUTE;
    const DAY: u64 = 24 * HOUR;
    /// Wednesday 23 December 2026, 00:00 UTC.
    const TODAY: u64 = 1_798_000_000_000 - 1_798_000_000_000 % DAY;

    /// What stands between two messages where the clock is `offset` seconds east of UTC.
    fn on(before: u64, at: u64, now: u64, offset: i64, twelve: bool) -> Option<String> {
        let moment = |ms| Moment { ms, offset };
        between(moment(before), moment(at), moment(now), twelve)
    }

    fn stands(before: u64, at: u64) -> Option<String> {
        on(before, at, TODAY + 20 * HOUR, 0, false)
    }

    #[test]
    fn a_time_stands_where_half_an_hour_passed_and_where_the_day_changed() {
        let at = TODAY + 9 * HOUR + 12 * MINUTE;
        assert_eq!(stands(at - 30 * MINUTE, at).as_deref(), Some("09:12"));
        assert_eq!(stands(at - 30 * MINUTE + 1, at), None);
        // Four minutes apart, over midnight.
        let late = TODAY + 2 * MINUTE;
        assert_eq!(stands(late - 4 * MINUTE, late).as_deref(), Some("00:02"));
        // A message dated before the one it follows says nothing.
        assert_eq!(stands(at, at - 2 * DAY), None);
    }

    #[test]
    fn a_time_says_its_day_when_it_is_not_today() {
        let moment = |ms| Moment { ms, offset: 0 };
        let ago = |days: u64, time: u64| {
            let at = moment(TODAY - days * DAY + time);
            said(at, moment(TODAY + 20 * HOUR), false)
        };
        assert_eq!(ago(0, 16 * HOUR + 12 * MINUTE), "16:12");
        assert_eq!(ago(1, 18 * HOUR + 40 * MINUTE), "Yesterday 18:40");
        assert_eq!(ago(2, 14 * HOUR + 5 * MINUTE), "Monday 14:05");
        assert_eq!(ago(6, 14 * HOUR + 5 * MINUTE), "Thursday 14:05");
        assert_eq!(ago(7, 14 * HOUR + 5 * MINUTE), "16 December 14:05");
        assert_eq!(ago(11, 14 * HOUR + 5 * MINUTE), "12 December 14:05");
        // Over a year's end, and a leap day.
        assert_eq!(ago(53, 0), "31 October 00:00");
        assert_eq!(ago(357, 0), "31 December 00:00");
        assert_eq!(ago(1028, 0), "29 February 00:00");
    }

    #[test]
    fn a_line_of_a_list_says_when_in_a_few_letters() {
        let moment = |ms| Moment { ms, offset: 0 };
        let ago = |days: u64| {
            let at = moment(TODAY - days * DAY + 16 * HOUR);
            brief(at, moment(TODAY + 20 * HOUR), false)
        };
        assert_eq!(ago(0), "16:00");
        assert_eq!(ago(1), "Tue");
        assert_eq!(ago(6), "Thu");
        assert_eq!(ago(7), "16 Dec");
        // Said by a machine whose clock is ahead.
        assert_eq!(brief(moment(TODAY + DAY), moment(TODAY), false), "00:00");
    }

    #[test]
    fn a_date_to_come_is_said_short_on_a_line_and_in_full_on_its_card() {
        let moment = |ms| Moment { ms, offset: 0 };
        let ahead = |days: u64| moment(TODAY + days * DAY + 8 * HOUR + 30 * MINUTE);
        let short = |days| due(ahead(days), moment(TODAY), false);
        assert_eq!(short(0), "today 08:30");
        assert_eq!(short(1), "tomorrow 08:30");
        assert_eq!(short(2), "Fri 08:30");
        assert_eq!(short(6), "Tue 08:30");
        assert_eq!(short(7), "30 Dec 08:30");
        assert_eq!(in_full(ahead(19), false), "Monday 11 January, 08:30");
        assert_eq!(in_full(ahead(19), true), "Monday 11 January, 8:30 AM");
    }

    #[test]
    fn a_time_is_in_the_reader_s_hour_format_and_zone() {
        let twelve = |at: u64| on(0, at, TODAY + 23 * HOUR, 0, true).unwrap();
        assert_eq!(twelve(TODAY + 9 * HOUR + 12 * MINUTE), "9:12 AM");
        assert_eq!(twelve(TODAY + 5 * MINUTE), "12:05 AM");
        assert_eq!(twelve(TODAY + 12 * HOUR), "12:00 PM");
        assert_eq!(twelve(TODAY + 18 * HOUR + 40 * MINUTE), "6:40 PM");
        // 23:30 UTC the day before is today's, an hour east.
        let at = TODAY - 30 * MINUTE;
        let east = on(at - HOUR, at, TODAY + HOUR, 3600, false);
        assert_eq!(east.as_deref(), Some("00:30"));
    }
}
