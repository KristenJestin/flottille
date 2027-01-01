//! The small month of the kit in the window's words: what day a date is on, until which day.

use gpui_design_system::{Day, Month, MonthWords};
use gpui_kit::{ElementId, SharedString};
use jiff::civil::Date;
use jiff::tz::TimeZone;

use crate::sentences::say;

/// The day `at` is, on the machine's clocks.
pub(crate) fn day_of(at: u64) -> Date {
    let at = jiff::Timestamp::from_millisecond(at as i64).unwrap_or_default();
    at.to_zoned(TimeZone::system()).date()
}

pub(crate) fn name_of(month: i8) -> &'static str {
    match month {
        1 => say!("month.names.january"),
        2 => say!("month.names.february"),
        3 => say!("month.names.march"),
        4 => say!("month.names.april"),
        5 => say!("month.names.may"),
        6 => say!("month.names.june"),
        7 => say!("month.names.july"),
        8 => say!("month.names.august"),
        9 => say!("month.names.september"),
        10 => say!("month.names.october"),
        11 => say!("month.names.november"),
        _ => say!("month.names.december"),
    }
}

/// The name of the day of the week `weekday` is, 0 for a Monday: in three letters.
fn short(weekday: u8) -> &'static str {
    match weekday {
        0 => say!("days.mon"),
        1 => say!("days.tue"),
        2 => say!("days.wed"),
        3 => say!("days.thu"),
        4 => say!("days.fri"),
        5 => say!("days.sat"),
        _ => say!("days.sun"),
    }
}

/// `Mon` for the day of the week `day` is.
pub(crate) fn short_day(day: Date) -> &'static str {
    short(day.weekday().to_monday_zero_offset() as u8)
}

fn weekday(weekday: u8) -> &'static str {
    match weekday {
        0 => say!("month.weekdays.monday"),
        1 => say!("month.weekdays.tuesday"),
        2 => say!("month.weekdays.wednesday"),
        3 => say!("month.weekdays.thursday"),
        4 => say!("month.weekdays.friday"),
        5 => say!("month.weekdays.saturday"),
        _ => say!("month.weekdays.sunday"),
    }
}

/// `Monday 11 January 2027`.
pub(crate) fn in_full(day: Date) -> String {
    say!(
        "month.day",
        weekday = weekday(day.weekday().to_monday_zero_offset() as u8),
        day = day.day(),
        month = name_of(day.month()),
        year = day.year()
    )
}

fn to_kit(day: Date) -> Option<Day> {
    Day::new(
        i32::from(day.year()),
        u8::try_from(day.month()).ok()?,
        u8::try_from(day.day()).ok()?,
    )
}

fn of_kit(day: Day) -> Option<Date> {
    let (year, month) = (i16::try_from(day.year()).ok()?, day.month() as i8);
    Date::new(year, month, day.day() as i8).ok()
}

/// The month `id`, named `label`, on the day `chosen`: one from `first` to `last` is chosen, and
/// `on_choose` told. A week starts on a Monday.
pub(crate) fn month(
    id: impl Into<ElementId>,
    label: &'static str,
    chosen: Option<Date>,
    today: Date,
    (first, last): (Date, Date),
    on_choose: impl Fn(Date, &mut gpui_kit::Window, &mut gpui_kit::App) + 'static,
) -> Month {
    let words = MonthWords::new(
        |year, month| {
            let name = name_of(month as i8);
            SharedString::from(say!("month.heading", month = name, year = year))
        },
        |day| of_kit(day).map_or_else(SharedString::default, |day| in_full(day).into()),
        [0, 1, 2, 3, 4, 5, 6].map(|day| short(day).into()),
        say!("month.before"),
        say!("month.after"),
    );
    let mut month = Month::new(id, label, words, chosen.and_then(to_kit));
    if let Some(today) = to_kit(today) {
        month = month.today(today);
    }
    if let (Some(first), Some(last)) = (to_kit(first), to_kit(last)) {
        month = month.earliest(first).latest(last);
    }
    month.on_choose(move |day, window, cx| {
        if let Some(day) = of_kit(day) {
            on_choose(day, window, cx);
        }
    })
}
