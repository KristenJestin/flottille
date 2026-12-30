//! The hour of a wake (`docs/tools.md`, "Waking later"): the date and the hour asked are those of
//! the machine's clocks, and the instant they fall at is read from them. One rule for the hours
//! the clocks do not hold once, the same as a routine's: one that does not exist, as the clocks go
//! forward, is as much later (02:30 is 03:30); one that comes twice, as they go back, is its
//! first. The wall time asked is what is kept: a machine whose zone changes wakes at that hour of
//! its new clocks.

use jiff::civil::DateTime;
use jiff::tz::{AmbiguousOffset, TimeZone};
use jiff::{Timestamp, ToSpan as _, Zoned};

/// How a time is written, by the agent and to it.
const WRITTEN: &str = "%Y-%m-%d %H:%M";

/// How often the clocks show an hour.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shown {
    Once,
    /// The clocks go forward over it.
    Never,
    /// The clocks go back over it.
    Twice,
}

/// `2027-01-11 08:30`, or with a `T` between the two; `None` for anything else.
pub fn parse(at: &str) -> Option<DateTime> {
    DateTime::strptime(WRITTEN, at.trim().replacen('T', " ", 1)).ok()
}

/// How `at` is kept.
pub fn written(at: DateTime) -> String {
    at.strftime(WRITTEN).to_string()
}

/// The instant `at` falls at on the clocks of `zone`, and how often they show it.
pub fn instant(at: DateTime, zone: &TimeZone) -> Option<(u64, Shown)> {
    let found = zone.to_ambiguous_timestamp(at);
    let shown = match found.offset() {
        AmbiguousOffset::Unambiguous { .. } => Shown::Once,
        AmbiguousOffset::Gap { .. } => Shown::Never,
        AmbiguousOffset::Fold { .. } => Shown::Twice,
    };
    let instant = found.compatible().ok()?.as_millisecond();
    Some((u64::try_from(instant).ok()?, shown))
}

fn on_clocks(ms: u64, zone: &TimeZone) -> Option<Zoned> {
    let at = Timestamp::from_millisecond(i64::try_from(ms).ok()?).ok()?;
    Some(at.to_zoned(zone.clone()))
}

/// `Monday 2027-01-11 08:30`, `ms` on the clocks of `zone`.
pub fn said(ms: u64, zone: &TimeZone) -> String {
    on_clocks(ms, zone)
        .map(|at| at.strftime("%A %Y-%m-%d %H:%M").to_string())
        .unwrap_or_default()
}

/// Whose clocks those of `zone` are at `ms`: `Europe/Paris, UTC+01:00`, or its offset alone when it
/// has no name.
pub fn zone_said(ms: u64, zone: &TimeZone) -> String {
    let offset = on_clocks(ms, zone)
        .map(|at| at.strftime("UTC%:z").to_string())
        .unwrap_or_default();
    match zone.iana_name() {
        Some(name) => format!("{name}, {offset}"),
        None => offset,
    }
}

/// A year after `now` on the clocks of `zone`: the furthest a wake is set.
pub fn a_year_after(now: u64, zone: &TimeZone) -> u64 {
    on_clocks(now, zone)
        .and_then(|now| now.checked_add(1.year()).ok())
        .and_then(|then| u64::try_from(then.timestamp().as_millisecond()).ok())
        .unwrap_or(now)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn zone(name: &str) -> TimeZone {
        TimeZone::get(name).unwrap()
    }

    fn on(at: &str, zone: &TimeZone) -> (String, Shown) {
        let (ms, shown) = instant(parse(at).unwrap(), zone).unwrap();
        (said(ms, zone), shown)
    }

    #[test]
    fn a_time_is_a_date_and_an_hour() {
        for at in ["2027-01-11 08:30", " 2027-01-11T08:30 "] {
            assert_eq!(written(parse(at).unwrap()), "2027-01-11 08:30");
        }
        for other in [
            "2027-01-11",
            "08:30",
            "monday 08:30",
            "2027-02-30 08:30",
            "2027-01-11 25:00",
        ] {
            assert_eq!(parse(other), None, "{other}");
        }
    }

    #[test]
    fn an_hour_that_does_not_exist_is_as_much_later_and_one_that_comes_twice_its_first() {
        let paris = zone("Europe/Paris");
        assert_eq!(
            on("2027-01-11 08:30", &paris),
            ("Monday 2027-01-11 08:30".into(), Shown::Once)
        );
        assert_eq!(
            on("2027-03-28 02:30", &paris),
            ("Sunday 2027-03-28 03:30".into(), Shown::Never)
        );
        let (first, shown) = instant(parse("2027-10-31 02:30").unwrap(), &paris).unwrap();
        assert_eq!(shown, Shown::Twice);
        // Summer time still: 00:30 UTC, not 01:30.
        assert_eq!(said(first, &TimeZone::UTC), "Sunday 2027-10-31 00:30");
    }

    #[test]
    fn the_same_hour_is_another_instant_in_another_zone() {
        let at = parse("2027-01-11 08:30").unwrap();
        let (paris, _) = instant(at, &zone("Europe/Paris")).unwrap();
        let (york, _) = instant(at, &zone("America/New_York")).unwrap();
        assert_eq!(york - paris, 6 * 3_600_000);
    }

    #[test]
    fn a_zone_is_said_by_its_name_and_its_offset_that_day() {
        let paris = zone("Europe/Paris");
        let at = |at: &str| instant(parse(at).unwrap(), &paris).unwrap().0;
        for (day, said) in [
            ("2027-01-11 08:30", "Europe/Paris, UTC+01:00"),
            ("2027-07-11 08:30", "Europe/Paris, UTC+02:00"),
        ] {
            assert_eq!(zone_said(at(day), &paris), said);
        }
        let fixed = TimeZone::fixed(jiff::tz::Offset::constant(-3));
        assert_eq!(zone_said(0, &fixed), "UTC-03:00");
    }

    #[test]
    fn a_year_is_a_calendar_s() {
        let (now, _) = instant(parse("2027-03-01 08:30").unwrap(), &TimeZone::UTC).unwrap();
        assert_eq!(
            said(a_year_after(now, &TimeZone::UTC), &TimeZone::UTC),
            "Wednesday 2028-03-01 08:30"
        );
    }
}
