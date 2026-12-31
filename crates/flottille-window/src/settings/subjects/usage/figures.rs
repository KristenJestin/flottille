//! What the page of the usage works out from an answer of `usage.stats`: which span is asked, the
//! bars of its chart, and how a date and a number of tokens are said. The figures are the daemon's;
//! a day, a week and an hour are its machine's.

use std::collections::HashMap;

use jiff::civil::Date;
use jiff::tz::TimeZone;
use jiff::{Timestamp, ToSpan as _};
use serde_json::Value;

use crate::sentences::say;

/// The periods offered.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Period {
    Today,
    Week,
    Month,
    Quarter,
}

pub const PERIODS: [Period; 4] = [Period::Today, Period::Week, Period::Month, Period::Quarter];

impl Period {
    pub fn key(self) -> &'static str {
        match self {
            Period::Today => "today",
            Period::Week => "7",
            Period::Month => "30",
            Period::Quarter => "90",
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Period::Today => say!("settings.subjects.usage.periods.today"),
            Period::Week => say!("settings.subjects.usage.periods.week"),
            Period::Month => say!("settings.subjects.usage.periods.month"),
            Period::Quarter => say!("settings.subjects.usage.periods.quarter"),
        }
    }

    pub fn days(self) -> i64 {
        match self {
            Period::Today => 1,
            Period::Week => 7,
            Period::Month => 30,
            Period::Quarter => 90,
        }
    }
}

/// What a bar of the chart is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Grain {
    Hour,
    Day,
    Week,
}

/// How far one went in from the period: a week, one of its days, one of its hours.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Inside {
    /// Its Monday.
    pub week: Option<Date>,
    pub day: Option<Date>,
    pub hour: Option<Timestamp>,
}

/// Where a click on a bar leads.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Spot {
    Hour(Timestamp),
    Day(Date),
    Week(Date),
}

/// The turns that started in `[since, until)`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Span {
    pub since: Timestamp,
    pub until: Timestamp,
}

/// The machine's time zone, and what time it is.
#[derive(Clone, Debug)]
pub struct Clock {
    pub zone: TimeZone,
    pub now: Timestamp,
}

pub fn monday(day: Date) -> Date {
    day.saturating_sub(i64::from(day.weekday().to_monday_zero_offset()).days())
}

impl Clock {
    pub fn day_of(&self, at: Timestamp) -> Date {
        at.to_zoned(self.zone.clone()).date()
    }

    pub fn today(&self) -> Date {
        self.day_of(self.now)
    }

    /// When `day` starts there.
    fn start(&self, day: Date) -> Timestamp {
        day.to_zoned(self.zone.clone())
            .map_or(self.now, |start| start.timestamp())
    }

    /// The first day of `period`.
    pub fn first_of(&self, period: Period) -> Date {
        self.today().saturating_sub((period.days() - 1).days())
    }

    /// The span of `period`, or of what one went into: whole days, today's to its end, so that it is
    /// read against as many whole days before. A week starts no earlier than the period.
    pub fn span(&self, period: Period, inside: Inside) -> Span {
        let days = |first: Date, count: i64| Span {
            since: self.start(first),
            until: self.start(first.saturating_add(count.days())),
        };
        if let Some(hour) = inside.hour {
            return Span {
                since: hour,
                until: hour.saturating_add(1.hour()).unwrap_or(hour),
            };
        }
        if let Some(day) = inside.day {
            return days(day, 1);
        }
        let first = self.first_of(period);
        match inside.week {
            Some(week) => Span {
                since: self.start(week.max(first)),
                until: self.start(week.saturating_add(7.days())),
            },
            None => days(first, period.days()),
        }
    }

    fn hour_key(&self, at: Timestamp) -> String {
        let at = at.to_zoned(self.zone.clone());
        at.strftime("%Y-%m-%dT%H:00%:z").to_string()
    }
}

/// A bar of the chart.
#[derive(Clone, Debug, PartialEq)]
pub struct Bar {
    /// Its day, its Monday or its hour, as the daemon keys it.
    pub key: String,
    pub spot: Spot,
    pub weighted: f64,
    /// What it is of: `Mon 28 Dec, 14:00 to 15:00`.
    pub name: String,
    /// The same under the chart, in a word.
    pub short: String,
    /// It is not over.
    pub so_far: bool,
    /// The first hour of a day.
    pub opens_day: bool,
}

/// The bars of `span` by `grain`, one for each day, week or hour until now, those with nothing
/// too, from the `groups` of an answer split by hour or by day. They add up to its total.
pub fn bars(groups: &Value, span: Span, grain: Grain, clock: &Clock) -> Vec<Bar> {
    let mut found: HashMap<&str, f64> = HashMap::new();
    for group in groups.as_array().into_iter().flatten() {
        let key = group["key"].as_str().unwrap_or_default();
        *found.entry(key).or_default() += group["weighted"].as_f64().unwrap_or_default();
    }
    let mut bars: Vec<Bar> = Vec::new();
    if grain == Grain::Hour {
        let one_day = clock.day_of(span.since) == clock.day_of(before(span.until));
        let mut at = span.since;
        while at < span.until && at <= clock.now {
            let next = at.saturating_add(1.hour()).unwrap_or(span.until);
            let key = clock.hour_key(at);
            let local = at.to_zoned(clock.zone.clone());
            bars.push(Bar {
                weighted: found.get(key.as_str()).copied().unwrap_or_default(),
                key,
                spot: Spot::Hour(at),
                name: say!(
                    "settings.subjects.usage.dates.hour_of",
                    day = day_said(local.date()),
                    hour = hour_said(at, clock)
                ),
                short: match one_day {
                    true => clock_said(local.hour()),
                    false => day_said(local.date()),
                },
                so_far: next > clock.now,
                opens_day: local.hour() == 0,
            });
            // Never still, whatever the clocks do.
            at = if next > at { next } else { span.until };
        }
        return bars;
    }
    let last = clock.day_of(before(span.until)).min(clock.today());
    let mut day = clock.day_of(span.since);
    while day <= last {
        let weighted = found
            .get(day.to_string().as_str())
            .copied()
            .unwrap_or_default();
        let week = monday(day);
        match (grain, bars.last_mut()) {
            (Grain::Week, Some(bar)) if bar.spot == Spot::Week(week) => bar.weighted += weighted,
            (Grain::Week, _) => bars.push(Bar {
                key: week.to_string(),
                spot: Spot::Week(week),
                weighted,
                name: say!(
                    "settings.subjects.usage.dates.week_of",
                    day = date_said(week)
                ),
                short: date_said(week),
                so_far: week == monday(clock.today()),
                opens_day: false,
            }),
            _ => bars.push(Bar {
                key: day.to_string(),
                spot: Spot::Day(day),
                weighted,
                name: day_said(day),
                short: match span_days(span, clock) {
                    ..=7 => weekday_said(day).to_owned(),
                    _ => date_said(day),
                },
                so_far: day == clock.today(),
                opens_day: false,
            }),
        }
        day = match day.tomorrow() {
            Ok(next) => next,
            Err(_) => break,
        };
    }
    bars
}

/// The last instant before `at`, which ends a span.
fn before(at: Timestamp) -> Timestamp {
    at.saturating_sub(1.millisecond()).unwrap_or(at)
}

/// How many days `span` is of.
pub fn span_days(span: Span, clock: &Clock) -> i64 {
    let (first, last) = (clock.day_of(span.since), clock.day_of(before(span.until)));
    i64::from((last - first).get_days()) + 1
}

/// The bar whose words stand under the chart: all of a few, else one in so many, the last among
/// them; by the hours of a day, one in three from midnight.
pub fn is_said(at: usize, bars: &[Bar]) -> bool {
    let count = bars.len();
    if bars.iter().any(|bar| matches!(bar.spot, Spot::Hour(_))) {
        return match count {
            ..=25 => at.is_multiple_of(3),
            _ => bars[at].opens_day || at == 0,
        };
    }
    let every = match count {
        ..=7 => 1,
        8..=14 => 3,
        15..=40 => 7,
        _ => 14,
    };
    (count - 1 - at).is_multiple_of(every)
}

/// The figures at the right of the chart: the top one, and the step between two.
pub fn scale(most: f64) -> (f64, f64) {
    if most <= 0. {
        return (1., 1.);
    }
    let least = most / 3.;
    let power = 10f64.powf(least.log10().floor());
    let step = [1., 2., 5., 10.]
        .map(|times| times * power)
        .into_iter()
        .find(|step| *step >= least)
        .unwrap_or(10. * power);
    ((most / step).ceil() * step, step)
}

/// A number of tokens in a word: `58M`, `6.2M`, `240k`, `12`.
pub fn tokens(weighted: f64) -> String {
    let million = weighted / 1e6;
    let thousand = weighted / 1e3;
    if thousand >= 999.5 {
        let count = match million >= 9.95 {
            true => format!("{million:.0}"),
            false => format!("{million:.1}").replace(".0", ""),
        };
        return say!("settings.subjects.usage.millions", count = count);
    }
    if thousand >= 1. {
        let count = match thousand >= 9.95 {
            true => format!("{thousand:.0}"),
            false => format!("{thousand:.1}").replace(".0", ""),
        };
        return say!("settings.subjects.usage.thousands", count = count);
    }
    format!("{weighted:.0}")
}

/// The parts of a total in whole tokens, which add up to it to the last one: those the rounding
/// leaves go to the largest rests.
pub fn whole(parts: &[f64]) -> Vec<u64> {
    let total = parts.iter().sum::<f64>().round() as u64;
    let mut whole: Vec<u64> = parts.iter().map(|part| part.max(0.) as u64).collect();
    let mut order: Vec<usize> = (0..parts.len()).collect();
    order.sort_by(|a, b| parts[*b].fract().total_cmp(&parts[*a].fract()));
    let left = total.saturating_sub(whole.iter().sum()) as usize;
    for at in order.into_iter().take(left) {
        whole[at] += 1;
    }
    whole
}

/// `part` of `total` in percent, in a word: what is there is never said to be nothing.
pub fn share(part: f64, total: f64) -> String {
    let percent = if total > 0. { part / total * 100. } else { 0. };
    match percent {
        p if p > 0. && p < 1. => say!("settings.subjects.usage.under_one").to_owned(),
        p => say!(
            "settings.subjects.usage.percent",
            percent = format!("{p:.0}")
        ),
    }
}

/// The word `at` of a list of them.
fn word(words: &'static str, at: i8) -> &'static str {
    words
        .split_whitespace()
        .nth(usize::try_from(at).unwrap_or_default())
        .unwrap_or_default()
}

fn weekday_said(day: Date) -> &'static str {
    let at = day.weekday().to_monday_zero_offset();
    word(say!("settings.subjects.usage.dates.weekdays"), at)
}

/// `28 Dec`
pub fn date_said(day: Date) -> String {
    let month = word(
        say!("settings.subjects.usage.dates.months"),
        day.month() - 1,
    );
    say!(
        "settings.subjects.usage.dates.date",
        day = day.day(),
        month = month
    )
}

/// `Mon 28 Dec`
pub fn day_said(day: Date) -> String {
    say!(
        "settings.subjects.usage.dates.day",
        weekday = weekday_said(day),
        date = date_said(day)
    )
}

fn clock_said(hour: i8) -> String {
    say!("settings.subjects.usage.dates.clock", hour = hour)
}

/// `14:00 to 15:00`
pub fn hour_said(at: Timestamp, clock: &Clock) -> String {
    let from = at.to_zoned(clock.zone.clone()).hour();
    say!(
        "settings.subjects.usage.dates.hour",
        from = clock_said(from),
        to = clock_said((from + 1) % 24)
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn clock(now: &str, zone: &str) -> Clock {
        Clock {
            zone: TimeZone::get(zone).unwrap(),
            now: now.parse().unwrap(),
        }
    }

    fn day(day: &str) -> Date {
        day.parse().unwrap()
    }

    fn total(bars: &[Bar]) -> f64 {
        bars.iter().map(|bar| bar.weighted).sum()
    }

    #[test]
    fn the_hours_of_a_day_whose_clocks_change_are_all_there() {
        let clock = clock("2026-10-26T12:00:00Z", "Europe/Paris");
        let inside = Inside {
            day: Some(day("2026-10-25")),
            ..Inside::default()
        };
        let span = clock.span(Period::Month, inside);
        assert_eq!(span.since.to_string(), "2026-10-24T22:00:00Z");
        assert_eq!(span.until.to_string(), "2026-10-25T23:00:00Z");
        let groups = json!([
            {"key": "2026-10-25T02:00+02:00", "weighted": 3.0},
            {"key": "2026-10-25T02:00+01:00", "weighted": 4.0},
        ]);
        let bars = bars(&groups, span, Grain::Hour, &clock);
        assert_eq!(bars.len(), 25);
        assert_eq!(total(&bars), 7.);
        assert_eq!((bars[2].weighted, bars[3].weighted), (3., 4.));
        assert_eq!(bars[3].name, "Sun 25 Oct, 2:00 to 3:00");
    }

    #[test]
    fn a_week_starts_on_its_monday_and_no_earlier_than_the_period() {
        // A Thursday; thirty days start on Wednesday 2 December.
        let clock = clock("2026-12-31T10:00:00Z", "UTC");
        let span = clock.span(Period::Month, Inside::default());
        let groups = json!([
            {"key": "2026-12-02", "weighted": 1.0},
            {"key": "2026-12-07", "weighted": 2.0},
            {"key": "2026-12-13", "weighted": 4.0},
            {"key": "2026-12-31", "weighted": 8.0},
        ]);
        let weeks = bars(&groups, span, Grain::Week, &clock);
        let said: Vec<_> = (weeks.iter())
            .map(|bar| (bar.key.as_str(), bar.weighted))
            .collect();
        assert_eq!(
            said,
            [
                ("2026-11-30", 1.),
                ("2026-12-07", 6.),
                ("2026-12-14", 0.),
                ("2026-12-21", 0.),
                ("2026-12-28", 8.)
            ]
        );
        assert_eq!(weeks[0].name, "Week of 30 Nov");
        assert!(weeks[4].so_far && !weeks[3].so_far);
        let inside = |week: &str| Inside {
            week: Some(day(week)),
            ..Inside::default()
        };
        let first = clock.span(Period::Month, inside("2026-11-30"));
        assert_eq!(first.since.to_string(), "2026-12-02T00:00:00Z");
        assert_eq!(span_days(first, &clock), 5);
        // This week is read whole, against a whole one, and drawn until today.
        let this = clock.span(Period::Month, inside("2026-12-28"));
        assert_eq!(span_days(this, &clock), 7);
        assert_eq!(bars(&groups, this, Grain::Day, &clock).len(), 4);
    }

    #[test]
    fn a_number_of_tokens_is_said_in_a_word() {
        let said = [
            0.,
            12.4,
            999.,
            1_000.,
            4_520.,
            240_300.,
            999_700.,
            6_240_000.,
            57_900_000.,
        ];
        assert_eq!(
            said.map(tokens),
            ["0", "12", "999", "1k", "4.5k", "240k", "1M", "6.2M", "58M"]
        );
        assert_eq!(share(0., 0.), "0%");
        assert_eq!(share(1., 1000.), "<1%");
        assert_eq!(share(29., 100.), "29%");
    }

    #[test]
    fn whole_parts_add_up_to_the_whole_total() {
        let parts = [0.4, 0.4, 0.4, 10.25, 3.55];
        let whole = whole(&parts);
        assert_eq!(whole.iter().sum::<u64>(), 15);
        assert_eq!(whole[4], 4);
    }

    #[test]
    fn the_figures_of_the_chart_are_round() {
        assert_eq!(scale(0.), (1., 1.));
        assert_eq!(scale(6_200_000.), (10_000_000., 5_000_000.));
        assert_eq!(scale(290.), (300., 100.));
    }
}
