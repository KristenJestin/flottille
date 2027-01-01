//! Usage (#2707, `docs/usage.md`): how much the agents of the machine used over a period, when, who
//! for, and what cost the most. A click on the chart goes in: a week opens on its days, a day on
//! its hours, and an hour says who worked in it; everything under the chart follows.
//!
//! Every figure is the daemon's (`usage.stats`). It is asked once for each span and kept while the
//! settings are open: what the page draws is worked out as an answer comes, never as a frame is
//! drawn. What no bot, project or account can be given is a line of its own, so that each list adds
//! up to the total.
//!
//! What moves: the blocks enter staggered; the first figures wait behind a skeleton (`awaiting`);
//! the way in and the way back fade in; a figure that changes fades (`changing`); the bars grow in,
//! and those not pointed at fade ([`chart`]); the rows of each list unfold, fold away and slide
//! (`Listing`), their bars easing; a task and the weeks unfold (`presence`, `Unfolding`).

pub mod chart;
pub mod figures;

use std::collections::{HashMap, HashSet};
use std::f32::consts::FRAC_PI_2;
use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui_design_system::motion::{Motion, PANEL};
use gpui_design_system::{
    Button, Card, EmptyState, Icon, ListCard, ListRow, Listing, Section, Segmented, Select,
    SelectOption, Skeleton, TextStep, Unfolding, awaiting, changing, enter, icon, palette,
    presence, presence_of, space, turning,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, ElementId, Entity, Hsla, InteractiveElement,
    IntoElement, ParentElement, Pixels, Render, SharedString, StatefulInteractiveElement, Styled,
    TestSupportExt as _, Transformation, Window, div, px, radians, relative,
};
use jiff::civil::Date;
use jiff::tz::TimeZone;
use jiff::{Timestamp, ToSpan as _};
use serde_json::{Value, json};

use self::chart::Chart;
use self::figures::{Clock, Grain, Inside, PERIODS, Period, Span, Spot, monday};
use super::groups;
use crate::a11y::Told as _;
use crate::actions::Command;
use crate::choice_picture;
use crate::commands::{ShellOf, perform_later};
use crate::design::{Scale as _, step};
use crate::glyphs;
use crate::model::{Bot, BotLook};
use crate::sentences::{say, say_count};
use crate::settings::subject::{Line, Subject, place};
use crate::settings::{Reveal, SettingsPage};
use crate::shell::Selection;
use crate::usage::Then;

pub static SUBJECT: Subject<SettingsPage> = Subject::new(
    "usage",
    groups::flottille,
    glyphs::GAUGE,
    || say!("settings.subjects.usage.title"),
    LINES,
)
.shown(|page, cx| !page.is_of_all(cx))
.read(|page, cx| {
    let usage = page.usage().update(cx, |usage, cx| usage.page(cx));
    usage.update(cx, |usage, cx| usage.opened(cx));
})
.draw(|page, _, cx| {
    let usage = page.usage().update(cx, |usage, cx| usage.page(cx));
    vec![usage.into_any_element()]
});

const LINES: &[Line<SettingsPage>] = &[
    Line::new("usage-summary", || say!("settings.subjects.usage.used"))
        .also(|| say!("settings.subjects.usage.words.used")),
    Line::new("usage-lists", || say!("settings.subjects.usage.lists"))
        .also(|| say!("settings.subjects.usage.words.lists")),
    Line::new("usage-tasks", || say!("settings.subjects.usage.tasks"))
        .also(|| say!("settings.subjects.usage.words.tasks")),
    Line::new("usage-filled", || say!("settings.subjects.usage.filled"))
        .also(|| say!("settings.subjects.usage.words.filled")),
    Line::new("usage-weeks", || say!("settings.subjects.usage.weeks"))
        .also(|| say!("settings.subjects.usage.words.weeks"))
        .unfold(weeks_shown),
    Line::new("usage-calls", || say!("settings.subjects.usage.calls"))
        .also(|| say!("settings.subjects.usage.words.calls"))
        .unfold(weeks_shown),
];

fn weeks_shown(page: &mut SettingsPage, cx: &mut Context<SettingsPage>) {
    let usage = page.usage().update(cx, |usage, cx| usage.page(cx));
    usage.update(cx, |usage, cx| usage.show_weeks(cx));
}

/// How long the figures of a span are taken as they are: chosen again later, they are asked again,
/// those kept being shown meanwhile.
const FRESH: Duration = Duration::from_secs(60);

/// The costliest tasks shown.
const TASKS: usize = 5;
/// The reasons of the calls refused shown.
const REASONS: usize = 8;

/// What the picture before the words of a line takes.
const PICTURE: Pixels = px(26.);
/// The bar of a line, its height, and the columns of its figure and of its share.
const BAR: Pixels = px(170.);
const BAR_HEIGHT: Pixels = px(8.);
const FIGURE: Pixels = px(50.);
const SHARE: Pixels = px(40.);

/// What the lists split the total by, in the order they are offered: how the daemon is asked, and
/// the key of the split in its answer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum By {
    Bot,
    Project,
    Purpose,
    Model,
    Account,
}

const LISTS: [By; 5] = [By::Bot, By::Project, By::Purpose, By::Model, By::Account];

impl By {
    fn key(self) -> &'static str {
        match self {
            By::Bot => "bot",
            By::Project => "project",
            By::Purpose => "purpose",
            By::Model => "model",
            By::Account => "account",
        }
    }

    /// The split asked: with the sessions of a bot, and whose a model and an account are.
    fn asked(self) -> &'static str {
        match self {
            By::Bot => "bot,session",
            By::Project => "project",
            By::Purpose => "purpose",
            By::Model => "model,provider",
            By::Account => "account,provider",
        }
    }

    fn name(self) -> &'static str {
        match self {
            By::Bot => say!("settings.subjects.usage.by.bot"),
            By::Project => say!("settings.subjects.usage.by.project"),
            By::Purpose => say!("settings.subjects.usage.by.purpose"),
            By::Model => say!("settings.subjects.usage.by.model"),
            By::Account => say!("settings.subjects.usage.by.account"),
        }
    }
}

/// The part of the turns recorded before what they are split by was.
const UNKNOWN: &str = "unknown";

/// What is asked of the daemon: the turns of a project, or of all, that started in a span, the
/// chart's bars by the hour or by the day.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct Asked {
    project: Option<String>,
    span: Span,
    by_hour: bool,
}

impl Asked {
    /// The parameters of `usage.stats`. A machine of before the splits by bot, by hour and by
    /// project (`of_before`) is asked those it has.
    fn params(&self, of_before: bool) -> Value {
        let also: Vec<_> = LISTS
            .iter()
            .filter(|by| !of_before || !matches!(by, By::Bot | By::Project))
            .map(|by| by.asked())
            .collect();
        json!({
            "project": self.project,
            "since": self.span.since.as_millisecond(),
            "until": self.span.until.as_millisecond(),
            "by": if self.by_hour && !of_before { "hour" } else { "day" },
            "also": also,
        })
    }
}

/// An answer, and when it came.
struct Kept {
    stats: Value,
    at: Instant,
}

/// The mark before the words of a line.
#[derive(Clone, Debug, PartialEq)]
enum Mark {
    None,
    Bot(Box<Bot>),
    Glyph(Icon),
    Project(String),
}

/// Where a line leads.
#[derive(Clone, Debug, PartialEq)]
enum Leads {
    Nowhere,
    Bot(String),
    Project(String),
    Session(String),
}

/// A line of a list: what it is, how much it used and its share of the total.
#[derive(Clone, Debug, PartialEq)]
struct Part {
    name: SharedString,
    line: Option<SharedString>,
    mark: Mark,
    leads: Leads,
    weighted: f64,
    /// In whole tokens: the lines of a list add up to the total, to the last one.
    whole: u64,
    share: SharedString,
    /// Its bar, against the largest.
    of_most: f32,
}

/// One of the costliest tasks.
#[derive(Clone, Debug, PartialEq)]
struct Task {
    title: SharedString,
    project: String,
    whose: Option<SharedString>,
    ended: Option<SharedString>,
    figure: SharedString,
    /// What filled the most of it, then what else explains it.
    why: Option<SharedString>,
    facts: Vec<SharedString>,
    session: Option<String>,
}

/// A week, in the words of its line.
#[derive(Clone, Debug, PartialEq)]
struct Week {
    key: String,
    cells: [SharedString; 4],
    said: SharedString,
}

/// A reason calls were refused or failed for.
#[derive(Clone, Debug, PartialEq)]
struct Reason {
    text: SharedString,
    tool: SharedString,
    times: SharedString,
    session: Option<String>,
}

/// A figure at the top, in large, with what it is.
#[derive(Clone, Debug, PartialEq)]
struct Tile {
    key: &'static str,
    figure: SharedString,
    words: SharedString,
    line: Option<SharedString>,
}

/// There is nothing to show.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Nothing {
    /// No turn was ever recorded.
    Yet,
    /// None in the span, or in the project chosen.
    Here,
}

/// What the page draws, worked out once for an answer.
#[derive(Clone, Debug, Default)]
struct Shown {
    nothing: Option<Nothing>,
    tiles: Vec<Tile>,
    hint: Option<&'static str>,
    grains: Vec<Grain>,
    grain: Option<Grain>,
    total: SharedString,
    lists: Vec<(By, Vec<(String, Part)>)>,
    filled: Vec<(String, Part)>,
    tasks: Vec<(String, Task)>,
    weeks: Vec<Week>,
    reasons: Vec<(String, Reason)>,
}

pub struct UsagePage {
    shell: ShellOf,
    /// The machine's, once an answer said its name.
    zone: TimeZone,
    zone_said: Option<String>,
    period: Period,
    project: Option<String>,
    inside: Inside,
    /// The grain chosen for each period, and for a week one went into.
    grains: HashMap<Option<Period>, Grain>,
    by: By,
    started: bool,
    /// Its machine is of before some of the splits.
    of_before: bool,
    readings: u64,
    asking: HashMap<u64, Asked>,
    kept: HashMap<Asked, Kept>,
    failed: Option<SharedString>,
    /// What is drawn: it is worked out as an answer comes, and stays until the next one.
    shown: Option<Rc<Shown>>,
    chart: Entity<Chart>,
    lists: [Listing<Part>; 5],
    filled: Listing<Part>,
    tasks: Listing<Task>,
    reasons: Listing<Reason>,
    open_tasks: HashSet<String>,
    weeks_open: bool,
}

impl UsagePage {
    pub fn new(shell: ShellOf, cx: &mut Context<Self>) -> Self {
        let this = cx.entity().downgrade();
        let chart = cx.new(|cx| {
            let go = move |spot, _: &mut Window, cx: &mut App| {
                this.update(cx, |this: &mut Self, cx| this.go_in(spot, cx))
                    .ok();
            };
            Chart::new(go, cx)
        });
        Self {
            shell,
            zone: TimeZone::system(),
            zone_said: None,
            period: Period::Month,
            project: None,
            inside: Inside::default(),
            grains: HashMap::new(),
            by: By::Bot,
            started: false,
            of_before: false,
            readings: 0,
            asking: HashMap::new(),
            kept: HashMap::new(),
            failed: None,
            shown: None,
            chart,
            lists: Default::default(),
            filled: Listing::default(),
            tasks: Listing::default(),
            reasons: Listing::default(),
            open_tasks: HashSet::new(),
            weeks_open: false,
        }
    }

    /// The settings open: what is kept from before is asked again once it is looked at.
    pub fn opened(&mut self, cx: &mut Context<Self>) {
        self.kept.clear();
        self.started = false;
        cx.notify();
    }

    /// How many times the daemon was asked.
    pub fn readings(&self) -> u64 {
        self.readings
    }

    pub fn chart(&self) -> &Entity<Chart> {
        &self.chart
    }

    fn clock(&self) -> Clock {
        Clock {
            zone: self.zone.clone(),
            now: Timestamp::now(),
        }
    }

    /// The day the chart is of: today's, or the one one went into.
    fn day(&self, clock: &Clock) -> Option<Date> {
        self.inside
            .day
            .or((self.period == Period::Today).then(|| clock.today()))
    }

    /// The grains the chart may have: a day has its hours, thirty days their weeks too.
    fn grains(&self, clock: &Clock) -> Vec<Grain> {
        let mut grains = match self.day(clock) {
            Some(_) => vec![Grain::Hour],
            None if self.period == Period::Week || self.inside.week.is_some() => {
                vec![Grain::Hour, Grain::Day]
            }
            None => vec![Grain::Hour, Grain::Day, Grain::Week],
        };
        if self.of_before {
            grains.retain(|grain| *grain != Grain::Hour);
            if grains.is_empty() {
                grains.push(Grain::Day);
            }
        }
        grains
    }

    fn grain(&self, clock: &Clock) -> Grain {
        let grains = self.grains(clock);
        let kept = match self.inside.week {
            Some(_) => None,
            None => Some(self.period),
        };
        let usual = match self.period {
            Period::Quarter if self.inside.week.is_none() => Grain::Week,
            _ => Grain::Day,
        };
        let chosen = self.grains.get(&kept).copied().unwrap_or(usual);
        match grains.contains(&chosen) {
            true => chosen,
            false => grains[0],
        }
    }

    /// What the lists are of, and what the chart is of: an hour is read in the chart of its day.
    fn wanted(&self, clock: &Clock) -> [Asked; 2] {
        let asked = |inside: Inside| Asked {
            project: self.project.clone(),
            span: clock.span(self.period, inside),
            by_hour: self.grain(clock) == Grain::Hour,
        };
        let around = Inside {
            hour: None,
            ..self.inside
        };
        [asked(self.inside), asked(around)]
    }

    /// Asks for what is not kept of what is looked at, then shows it.
    fn look(&mut self, cx: &mut Context<Self>) {
        self.failed = None;
        let now = cx.background_executor().now();
        for asked in self.wanted(&self.clock()) {
            let fresh = (self.kept.get(&asked))
                .is_some_and(|kept| now.saturating_duration_since(kept.at) < FRESH);
            if !fresh && !self.asking.values().any(|asking| *asking == asked) {
                self.ask(asked, cx);
            }
        }
        self.work_out(cx);
        cx.notify();
    }

    fn ask(&mut self, asked: Asked, cx: &mut Context<Self>) {
        self.readings += 1;
        let command = Command::Ask {
            method: "usage.stats".to_owned(),
            params: asked.params(self.of_before),
            then: crate::extensions::Then::Usage(Then::Page {
                reading: self.readings,
            }),
        };
        self.asking.insert(self.readings, asked);
        perform_later(&self.shell, command, cx);
    }

    pub fn answered(
        &mut self,
        reading: u64,
        answer: Result<Value, String>,
        cx: &mut Context<Self>,
    ) {
        let Some(asked) = self.asking.remove(&reading) else {
            return;
        };
        match answer {
            Ok(stats) => {
                // A machine whose days are not this one's: they are asked again, as it has them.
                let said = stats["zone"].as_str().map(str::to_owned);
                if said.is_some() && said != self.zone_said {
                    let zone = said.as_deref().and_then(|name| TimeZone::get(name).ok());
                    let own = said.as_deref() == self.zone.iana_name();
                    self.zone_said = said;
                    if let Some(zone) = zone.filter(|_| !own) {
                        self.zone = zone;
                        return self.look(cx);
                    }
                }
                self.failed = None;
                let at = cx.background_executor().now();
                self.kept.insert(asked, Kept { stats, at });
            }
            Err(why) if !self.of_before && is_of_before(&why) => {
                self.of_before = true;
                self.asking.clear();
                return self.look(cx);
            }
            // What is kept is still shown; under another span's name, it would be a lie.
            Err(why) => {
                let clock = self.clock();
                if !(self.wanted(&clock).iter()).all(|asked| self.kept.contains_key(asked)) {
                    self.failed = Some(why.into());
                    self.shown = None;
                }
            }
        }
        self.work_out(cx);
        cx.notify();
    }

    /// Works out what is drawn, once what is looked at is there: until then the page stays as it
    /// is. After this update: an answer comes while the shell is lent, which knows the bots.
    fn work_out(&mut self, cx: &mut Context<Self>) {
        let this = cx.entity().downgrade();
        cx.defer(move |cx| {
            this.update(cx, |this, cx| {
                let clock = this.clock();
                let [lists, chart] = this.wanted(&clock);
                let (Some(of), Some(around)) = (this.kept.get(&lists), this.kept.get(&chart))
                else {
                    return;
                };
                let bars = figures::bars(
                    &around.stats["groups"],
                    chart.span,
                    this.grain(&clock),
                    &clock,
                );
                let shown = this.shown_of(&of.stats, &around.stats, lists.span, &clock, cx);
                let chosen = this.inside.hour.map(Spot::Hour);
                let grain = this.grain(&clock);
                let name = say!(
                    "settings.subjects.usage.chart.name",
                    grain = grain_name(grain),
                    span = this.span_said(&clock)
                );
                this.chart
                    .update(cx, |chart, cx| chart.set(name, grain, bars, chosen, cx));
                this.shown = Some(Rc::new(shown));
                cx.notify();
            })
            .ok();
        });
    }

    fn choose_period(&mut self, period: Period, cx: &mut Context<Self>) {
        self.period = period;
        self.inside = Inside::default();
        self.look(cx);
    }

    fn choose_project(&mut self, project: Option<String>, cx: &mut Context<Self>) {
        self.project = project;
        self.look(cx);
    }

    fn choose_grain(&mut self, grain: Grain, cx: &mut Context<Self>) {
        let of = match self.inside.week {
            Some(_) => None,
            None => Some(self.period),
        };
        self.grains.insert(of, grain);
        self.look(cx);
    }

    /// A bar was pressed: one goes into it. The hour one is in is left for its whole day.
    fn go_in(&mut self, spot: Spot, cx: &mut Context<Self>) {
        let clock = self.clock();
        match spot {
            Spot::Week(week) => {
                self.inside = Inside {
                    week: Some(week),
                    ..Inside::default()
                }
            }
            // Of a machine that has no hours, a day is all there is.
            Spot::Day(_) if self.of_before => return,
            Spot::Day(day) => {
                self.inside.day = Some(day);
                self.inside.hour = None;
            }
            Spot::Hour(hour) if self.inside.hour == Some(hour) => self.inside.hour = None,
            Spot::Hour(hour) => {
                if self.period != Period::Today {
                    self.inside.day = Some(clock.day_of(hour));
                }
                self.inside.hour = Some(hour);
            }
        }
        self.look(cx);
    }

    fn go_back(&mut self, cx: &mut Context<Self>) {
        let inside = &mut self.inside;
        if inside.hour.take().is_none() && inside.day.take().is_none() {
            inside.week = None;
        }
        self.look(cx);
    }

    /// Where the span before (`-1`) or after (`1`) is; none past the period, nor past now.
    fn beside(&self, by: i64, clock: &Clock) -> Option<Inside> {
        let first = clock.first_of(self.period);
        let fits = |day: Date| (day >= first && day <= clock.today()).then_some(day);
        let mut inside = self.inside;
        if let Some(hour) = inside.hour {
            let hour = hour.checked_add(by.hours()).ok()?;
            let day = clock.day_of(hour);
            (Some(day) == self.day(clock) && hour <= clock.now).then_some(())?;
            inside.hour = Some(hour);
        } else if let Some(day) = inside.day {
            let day = fits(day.saturating_add(by.days()))?;
            inside.day = Some(day);
            inside.week = inside.week.map(|_| monday(day));
        } else {
            let week = inside.week?.saturating_add((7 * by).days());
            (week >= monday(first) && week <= clock.today()).then_some(())?;
            inside.week = Some(week);
        }
        Some(inside)
    }

    /// Unfolds the weeks: over a period that has some.
    fn show_weeks(&mut self, cx: &mut Context<Self>) {
        self.weeks_open = true;
        if !self.has_weeks() {
            self.period = Period::Month;
            self.inside = Inside::default();
            self.look(cx);
        }
        cx.notify();
    }

    fn has_weeks(&self) -> bool {
        self.inside == Inside::default() && matches!(self.period, Period::Month | Period::Quarter)
    }

    /// What is looked at, in words.
    fn span_said(&self, clock: &Clock) -> String {
        let Inside { week, day, hour } = self.inside;
        match (hour, day, week) {
            (Some(hour), ..) => figures::hour_said(hour, clock),
            (_, Some(day), _) if day == clock.today() => Period::Today.name().to_owned(),
            (_, Some(day), _) => figures::day_said(day),
            (.., Some(week)) => week_said(week),
            _ => self.period.name().to_owned(),
        }
    }

    /// Where the way back leads, in words.
    fn back_said(&self, clock: &Clock) -> String {
        let Inside { week, day, hour } = self.inside;
        match (day.filter(|_| hour.is_some()), week) {
            (Some(day), _) if day == clock.today() => Period::Today.name().to_owned(),
            (Some(day), _) => figures::day_said(day),
            (_, Some(week)) if day.is_some() => week_said(week),
            _ => self.period.name().to_owned(),
        }
    }

    // What is drawn, from an answer.

    fn shown_of(
        &self,
        stats: &Value,
        around: &Value,
        span: Span,
        clock: &Clock,
        cx: &App,
    ) -> Shown {
        let total = stats["total"]["weighted"].as_f64().unwrap_or_default();
        let grains = self.grains(clock);
        let grain = self.grain(clock);
        if total <= 0. {
            let never = stats.get("first").is_some_and(Value::is_null);
            return Shown {
                nothing: Some(if never { Nothing::Yet } else { Nothing::Here }),
                grains,
                grain: Some(grain),
                ..Shown::default()
            };
        }
        let known = Known::read(&self.shell, cx);
        let lists: Vec<_> = LISTS
            .iter()
            .filter(|by| **by != By::Project || self.project.is_none())
            .filter_map(|by| {
                let groups = stats["also"][by.asked()].as_array()?;
                Some((*by, self.list(*by, groups, total, stats, &known)))
            })
            .collect();
        let hint = match (grain, self.inside.hour) {
            (Grain::Hour, Some(_)) => say!("settings.subjects.usage.hint.whole_day"),
            (Grain::Hour, None) => say!("settings.subjects.usage.hint.hour"),
            (Grain::Day, _) => say!("settings.subjects.usage.hint.day"),
            (Grain::Week, _) => say!("settings.subjects.usage.hint.week"),
        };
        Shown {
            nothing: None,
            tiles: self.tiles(stats, around, &lists, span, clock),
            hint: (!self.of_before || grain == Grain::Week).then_some(hint),
            grains,
            grain: Some(grain),
            total: figures::tokens(total).into(),
            filled: filled(&stats["filled"], total),
            tasks: tasks(stats, clock, &known),
            weeks: match self.has_weeks() {
                true => weeks(stats),
                false => Vec::new(),
            },
            reasons: match self.has_weeks() {
                true => reasons(stats),
                false => Vec::new(),
            },
            lists,
        }
    }

    fn tiles(
        &self,
        stats: &Value,
        around: &Value,
        lists: &[(By, Vec<(String, Part)>)],
        span: Span,
        clock: &Clock,
    ) -> Vec<Tile> {
        let total = stats["total"]["weighted"].as_f64().unwrap_or_default();
        let line = match self.inside.hour {
            Some(_) => {
                let day = around["total"]["weighted"].as_f64().unwrap_or_default();
                Some(say!(
                    "settings.subjects.usage.of_day",
                    share = figures::share(total, day)
                ))
            }
            None => self.against(total, stats, span, clock),
        };
        let used = Tile {
            key: "total",
            figure: figures::tokens(total).into(),
            words: say!("settings.subjects.usage.tiles.used").into(),
            line: line.map(SharedString::from),
        };
        let mut tiles = vec![used];
        if self.inside.hour.is_some() {
            let bots = lists.iter().find(|(by, _)| *by == By::Bot);
            let names: Vec<_> = (bots.iter())
                .flat_map(|(_, parts)| parts.iter().map(|(_, part)| part.name.to_string()))
                .collect();
            if !names.is_empty() {
                tiles.push(Tile {
                    key: "at-work",
                    figure: names.len().to_string().into(),
                    words: say!("settings.subjects.usage.tiles.at_work").into(),
                    line: Some(names.join(", ").into()),
                });
            }
            return tiles;
        }
        let tasks = &stats["tasks"];
        let count = |key: &str| tasks[key].as_u64().unwrap_or_default();
        if let Some(cost) = tasks["cost_per_merged_task"].as_f64() {
            tiles.push(Tile {
                key: "cost",
                figure: figures::tokens(cost).into(),
                words: say!("settings.subjects.usage.tiles.per_task").into(),
                line: Some(say!("settings.subjects.usage.tiles.per_task_line").into()),
            });
        }
        // Without a forge, how a task ended is not known: nothing is said of it.
        let (merged, failed) = (count("merged"), count("failed"));
        if merged + failed > 0 {
            tiles.push(Tile {
                key: "merged",
                figure: merged.to_string().into(),
                words: match merged {
                    1 => say!("settings.subjects.usage.tiles.merged.one").into(),
                    _ => say!("settings.subjects.usage.tiles.merged.other").into(),
                },
                line: (failed > 0)
                    .then(|| say_count!("settings.subjects.usage.tiles.given_up", failed).into()),
            });
        }
        tiles
    }

    /// The total against the one of the span before, as long; for the first turns ever, since when.
    fn against(&self, total: f64, stats: &Value, span: Span, clock: &Clock) -> Option<String> {
        let before = stats["before"]["total"]["weighted"].as_f64()?;
        if before <= 0. {
            let first = Timestamp::from_millisecond(stats["first"].as_i64()?).ok()?;
            let here = first >= span.since && first < span.until;
            let day = clock.day_of(first);
            return (here && day < clock.today() && self.inside == Inside::default()).then(|| {
                say!(
                    "settings.subjects.usage.since",
                    day = figures::day_said(day)
                )
            });
        }
        let change = ((total / before - 1.) * 100.).round();
        let percent = format!("{:.0}", change.abs());
        let running = span.until > clock.now;
        let days = figures::span_days(span, clock);
        let week = self.inside.week.is_some() && days == 7;
        Some(match (change, days, week, running) {
            (0., ..) => say!("settings.subjects.usage.against.same").to_owned(),
            (c, 1, _, false) if c > 0. => {
                say!(
                    "settings.subjects.usage.against.more_day",
                    percent = percent
                )
            }
            (c, 1, _, true) if c > 0. => {
                say!(
                    "settings.subjects.usage.against.more_today",
                    percent = percent
                )
            }
            (_, 1, _, false) => {
                say!(
                    "settings.subjects.usage.against.less_day",
                    percent = percent
                )
            }
            (_, 1, _, true) => {
                say!(
                    "settings.subjects.usage.against.less_today",
                    percent = percent
                )
            }
            (c, _, true, false) if c > 0. => {
                say!(
                    "settings.subjects.usage.against.more_week",
                    percent = percent
                )
            }
            (c, _, true, true) if c > 0. => say!(
                "settings.subjects.usage.against.more_this_week",
                percent = percent
            ),
            (_, _, true, false) => {
                say!(
                    "settings.subjects.usage.against.less_week",
                    percent = percent
                )
            }
            (_, _, true, true) => say!(
                "settings.subjects.usage.against.less_this_week",
                percent = percent
            ),
            (c, days, ..) if c > 0. => say!(
                "settings.subjects.usage.against.more_days",
                percent = percent,
                days = days
            ),
            (_, days, ..) => say!(
                "settings.subjects.usage.against.less_days",
                percent = percent,
                days = days
            ),
        })
    }

    /// A list, the largest part first, what cannot be given last.
    fn list(
        &self,
        by: By,
        groups: &[Value],
        total: f64,
        stats: &Value,
        known: &Known,
    ) -> Vec<(String, Part)> {
        let named = groups.iter().map(|group| {
            let key = group["key"].as_str().unwrap_or_default().to_owned();
            let weighted = group["weighted"].as_f64().unwrap_or_default();
            let part = |name: SharedString| Part::new(name, weighted);
            let provider = || {
                let split = group["split"].as_array().into_iter().flatten();
                let most = split.max_by(|a, b| {
                    let of = |v: &Value| v["weighted"].as_f64().unwrap_or_default();
                    of(a).total_cmp(&of(b))
                });
                most.and_then(|most| most["key"].as_str())
                    .unwrap_or_default()
            };
            let title = || flottille_protocol::words::provider_title(provider()).to_owned();
            let not_recorded = || Part {
                line: Some(say!("settings.subjects.usage.not_recorded_line").into()),
                ..part(say!("settings.subjects.usage.not_recorded").into())
            };
            let part = match (by, key.as_str()) {
                (By::Bot | By::Purpose | By::Account, UNKNOWN) => not_recorded(),
                (By::Bot, id) => {
                    let sessions = sessions_of(group, id);
                    let line = (sessions > 0)
                        .then(|| say_count!("settings.subjects.usage.sessions", sessions).into());
                    match (id, known.bots.iter().find(|bot| bot.id == id)) {
                        ("", _) => Part {
                            line,
                            mark: Mark::Glyph(glyphs::SESSION),
                            ..part(say!("settings.subjects.usage.own").into())
                        },
                        (_, Some(bot)) => Part {
                            line,
                            mark: Mark::Bot(Box::new(bot.clone())),
                            leads: Leads::Bot(id.to_owned()),
                            ..part(bot.name.clone().into())
                        },
                        // It was removed since.
                        (_, None) => Part {
                            line: Some(say!("settings.subjects.usage.removed").into()),
                            mark: Mark::Glyph(glyphs::BOT),
                            ..part(match group["title"].as_str() {
                                Some(title) => title.to_owned().into(),
                                None => say!("settings.subjects.usage.a_bot").into(),
                            })
                        },
                    }
                }
                (By::Project, "") => part(say!("settings.subjects.usage.no_project").into()),
                (By::Project, name) => Part {
                    mark: Mark::Project(name.to_owned()),
                    leads: match known.projects.iter().any(|project| project == name) {
                        true => Leads::Project(name.to_owned()),
                        false => Leads::Nowhere,
                    },
                    ..part(name.to_owned().into())
                },
                (By::Purpose, purpose) => {
                    let (name, line) = purpose_said(purpose, stats);
                    Part { line, ..part(name) }
                }
                (By::Model, "") => part(say!("settings.subjects.usage.no_model").into()),
                (By::Model, model) => {
                    // A program that offers the models of several: who makes this one.
                    let maker = flottille_protocol::makers::maker(model);
                    let (brand, by) = match maker {
                        Some(maker) => (marked(&maker.key), maker.name),
                        None => (marked(provider()), title()),
                    };
                    Part {
                        line: Some(match group["alias"] == true {
                            true => say!("settings.subjects.usage.alias").into(),
                            false => by.into(),
                        }),
                        mark: brand,
                        ..part(model_said(model).into())
                    }
                }
                (By::Account, "") => part(say!("settings.subjects.usage.no_account").into()),
                (By::Account, account) => Part {
                    line: Some(title().into()),
                    mark: marked(provider()),
                    ..part(flottille_protocol::accounts::said(account).into())
                },
            };
            (key, part)
        });
        shared(named.collect(), total)
    }
}

/// What the window knows of the machine: the bots of every one, and its projects.
struct Known {
    bots: Vec<Bot>,
    projects: Vec<String>,
}

impl Known {
    fn read(shell: &ShellOf, cx: &App) -> Self {
        let read = shell.upgrade().map(|entity| {
            let read = entity.read(cx);
            Self {
                bots: read.bots_section().read(cx).bots().to_vec(),
                projects: read.projects_on(shell.machine()),
            }
        });
        read.unwrap_or(Self {
            bots: Vec::new(),
            projects: Vec::new(),
        })
    }
}

impl Part {
    fn new(name: SharedString, weighted: f64) -> Self {
        Self {
            name,
            line: None,
            mark: Mark::None,
            leads: Leads::Nowhere,
            weighted,
            whole: 0,
            share: SharedString::default(),
            of_most: 0.,
        }
    }
}

/// The logo of a program or of a maker, when it has one here.
fn marked(brand: &str) -> Mark {
    crate::brands::mark(brand).map_or(Mark::None, Mark::Glyph)
}

/// Whether `why` is the refusal of a machine that has not a split asked.
fn is_of_before(why: &str) -> bool {
    why.contains("split")
}

/// The parts of a list with their share of `total`, the largest first, what was not recorded last.
fn shared(mut parts: Vec<(String, Part)>, total: f64) -> Vec<(String, Part)> {
    parts.retain(|(_, part)| part.weighted > 0.);
    parts.sort_by(|(a, one), (b, other)| {
        (a == UNKNOWN)
            .cmp(&(b == UNKNOWN))
            .then(other.weighted.total_cmp(&one.weighted))
    });
    let weighted: Vec<f64> = parts.iter().map(|(_, part)| part.weighted).collect();
    let most = weighted.iter().copied().fold(0., f64::max);
    for ((_, part), whole) in parts.iter_mut().zip(figures::whole(&weighted)) {
        part.whole = whole;
        part.share = figures::share(part.weighted, total).into();
        part.of_most = (part.weighted / most.max(f64::MIN_POSITIVE)) as f32;
    }
    parts
}

/// How many sessions the turns of the bot `id` were in, its own conversation left out.
fn sessions_of(group: &Value, id: &str) -> u64 {
    let split = group["split"].as_array().into_iter().flatten();
    split
        .map(|session| match session["others"].as_u64() {
            Some(others) => others,
            None => u64::from(session["key"] != id),
        })
        .sum()
}

/// What a turn was for: its name, and what that is.
fn purpose_said(purpose: &str, stats: &Value) -> (SharedString, Option<SharedString>) {
    let (name, line) = match purpose {
        "session" => (
            say!("settings.subjects.usage.purposes.session"),
            say!("settings.subjects.usage.purposes.session_line"),
        ),
        "bot" => (
            say!("settings.subjects.usage.purposes.bot"),
            say!("settings.subjects.usage.purposes.bot_line"),
        ),
        "judge" => (
            say!("settings.subjects.usage.purposes.judge"),
            say!("settings.subjects.usage.purposes.judge_line"),
        ),
        "compaction" => (
            say!("settings.subjects.usage.purposes.compaction"),
            say!("settings.subjects.usage.purposes.compaction_line"),
        ),
        "memory" => (
            say!("settings.subjects.usage.purposes.memory"),
            say!("settings.subjects.usage.purposes.memory_line"),
        ),
        "routine" => (
            say!("settings.subjects.usage.purposes.routine"),
            say!("settings.subjects.usage.purposes.routine_line"),
        ),
        "review" => {
            let reviews = &stats["reviews"];
            let line = reviews["per_review"].as_f64().map(|each| {
                let each = figures::tokens(each);
                match reviews["share_of_task"].as_f64() {
                    Some(share) => say!(
                        "settings.subjects.usage.purposes.review_of_task",
                        each = each,
                        share = figures::share(share, 1.)
                    ),
                    None => say!("settings.subjects.usage.purposes.review_line", each = each),
                }
            });
            let name = say!("settings.subjects.usage.purposes.review");
            return (name.into(), line.map(SharedString::from));
        }
        other => return (other.to_owned().into(), None),
    };
    (name.into(), Some(line.into()))
}

/// A model as people call it: Claude's ids say its name and its version (`claude-opus-5-5`, with a
/// day at times), any other is said as it is.
fn model_said(model: &str) -> String {
    let own = model.rsplit('/').next().unwrap_or(model);
    let Some(rest) = own.strip_prefix("claude-") else {
        return own.to_owned();
    };
    let (mut names, mut version) = (Vec::new(), Vec::new());
    for word in rest.split('-') {
        match word.chars().all(|c| c.is_ascii_digit()) {
            true if word.len() < 3 => version.push(word),
            true => {}
            false => {
                let mut chars = word.chars();
                names.extend(chars.next().map(|first| {
                    let first = first.to_uppercase();
                    first.chain(chars).collect::<String>()
                }));
            }
        }
    }
    if !version.is_empty() {
        names.push(version.join("."));
    }
    names.join(" ")
}

/// The parts of what filled the context, as the daemon keys them.
fn filled_said(key: &str) -> (&'static str, Option<&'static str>) {
    match key {
        "files" => (say!("settings.subjects.usage.head.files"), None),
        "tools" => (say!("settings.subjects.usage.head.tools"), None),
        "instructions" => (
            say!("settings.subjects.usage.head.instructions"),
            Some(say!("settings.subjects.usage.head.instructions_line")),
        ),
        "replies" => (say!("settings.subjects.usage.head.replies"), None),
        "compaction" => (say!("settings.subjects.usage.head.compaction"), None),
        "memory" => (say!("settings.subjects.usage.head.memory"), None),
        _ => (
            say!("settings.subjects.usage.not_recorded"),
            Some(say!("settings.subjects.usage.not_recorded_line")),
        ),
    }
}

fn filled(filled: &Value, total: f64) -> Vec<(String, Part)> {
    let parts = filled.as_object().into_iter().flatten().map(|(key, part)| {
        let (name, line) = filled_said(key);
        let part = Part::new(name.into(), part.as_f64().unwrap_or_default());
        (
            key.clone(),
            Part {
                line: line.map(SharedString::from),
                ..part
            },
        )
    });
    shared(parts.collect(), total)
}

/// What filled the most of a task's context, in a sentence.
fn why_said(filled: &Value, weighted: f64) -> Option<String> {
    let parts = filled.as_object()?.iter();
    let (key, most) = parts
        .filter(|(key, _)| *key != UNKNOWN)
        .map(|(key, part)| (key.as_str(), part.as_f64().unwrap_or_default()))
        .max_by(|a, b| a.1.total_cmp(&b.1))
        .filter(|(_, most)| *most > 0.)?;
    let share = figures::share(most, weighted);
    Some(match key {
        "files" => say!("settings.subjects.usage.why.files", share = share),
        "tools" => say!("settings.subjects.usage.why.tools", share = share),
        "instructions" => say!("settings.subjects.usage.why.instructions", share = share),
        "replies" => say!("settings.subjects.usage.why.replies", share = share),
        "compaction" => say!("settings.subjects.usage.why.compaction", share = share),
        "memory" => say!("settings.subjects.usage.why.memory", share = share),
        _ => return None,
    })
}

fn tasks(stats: &Value, clock: &Clock, known: &Known) -> Vec<(String, Task)> {
    let costliest = stats["costliest"].as_array().into_iter().flatten();
    costliest
        .take(TASKS)
        .map(|task| {
            let text = |key: &str| task[key].as_str().unwrap_or_default().to_owned();
            let count = |key: &str| task[key].as_u64().unwrap_or_default();
            let (project, workspace) = (text("project"), text("workspace"));
            let last = task["last"]
                .as_i64()
                .and_then(|at| Timestamp::from_millisecond(at).ok())
                .map(|at| clock.day_of(at));
            let day = last.map(|day| match day == clock.today() {
                true => say!("settings.subjects.usage.today").to_owned(),
                false => figures::day_said(day),
            });
            let ended = match (text("outcome").as_str(), day) {
                ("in_progress", _) => Some(say!("settings.subjects.usage.ended.not").to_owned()),
                ("merged", Some(day)) => {
                    Some(say!("settings.subjects.usage.ended.merged", day = day))
                }
                ("failed", Some(day)) => {
                    Some(say!("settings.subjects.usage.ended.given_up", day = day))
                }
                (_, day) => day,
            };
            let whose = task["bot"].as_str().map(|id| match id {
                "" => say!("settings.subjects.usage.you").to_owned(),
                id => (known.bots.iter().find(|bot| bot.id == id))
                    .map_or(say!("settings.subjects.usage.a_bot").to_owned(), |bot| {
                        bot.name.clone()
                    }),
            });
            let weighted = task["weighted"].as_f64().unwrap_or_default();
            let turns = say_count!("settings.subjects.usage.turns", count("turns"));
            let mut facts = vec![turns];
            if count("compactions") > 0 {
                facts.push(say_count!(
                    "settings.subjects.usage.summed_up",
                    count("compactions")
                ));
            }
            if count("refused") > 0 {
                facts.push(say_count!(
                    "settings.subjects.usage.refused",
                    count("refused")
                ));
            }
            let key = format!("{project}-{workspace}");
            let title = task["title"].as_str().map_or(workspace, str::to_owned);
            let task = Task {
                title: title.into(),
                project,
                whose: whose.map(SharedString::from),
                ended: ended.map(SharedString::from),
                figure: figures::tokens(weighted).into(),
                why: why_said(&task["filled"], weighted).map(SharedString::from),
                facts: facts.into_iter().map(SharedString::from).collect(),
                session: task["session"].as_str().map(str::to_owned),
            };
            (key, task)
        })
        .collect()
}

fn weeks(stats: &Value) -> Vec<Week> {
    let weeks = stats["weeks"].as_array().into_iter().flatten();
    let mut weeks: Vec<Week> = weeks
        .filter_map(|week| {
            let key = week["week"].as_str()?;
            let day = figures::date_said(key.parse().ok()?);
            let used = figures::tokens(week["weighted"].as_f64().unwrap_or_default());
            let each = match week["cost_per_merged_task"].as_f64() {
                Some(cost) => figures::tokens(cost),
                None => say!("settings.subjects.usage.table.none").to_owned(),
            };
            let refused = week["refused"].as_u64().unwrap_or_default().to_string();
            let said = say!(
                "settings.subjects.usage.table.said",
                day = day,
                used = used,
                each = each,
                refused = refused
            );
            Some(Week {
                key: key.to_owned(),
                cells: [day, used, each, refused].map(SharedString::from),
                said: said.into(),
            })
        })
        .collect();
    weeks.reverse();
    weeks
}

/// Why calls were refused or failed over the whole period, the most frequent first.
fn reasons(stats: &Value) -> Vec<(String, Reason)> {
    let mut found: Vec<(String, String, u64, Option<String>)> = Vec::new();
    let weeks = stats["calls"].as_array().into_iter().flatten();
    for reason in weeks.flat_map(|week| week["reasons"].as_array().into_iter().flatten()) {
        let tool = reason["tool"].as_str().unwrap_or_default();
        let text = reason["reason"].as_str().unwrap_or_default();
        let count = reason["count"].as_u64().unwrap_or_default();
        // The weeks come the oldest first: the last session is the latest.
        let session = reason["session"].as_str().map(str::to_owned);
        match (found.iter_mut()).find(|(of, said, ..)| of == tool && said == text) {
            Some(known) => (known.2, known.3) = (known.2 + count, session.or(known.3.take())),
            None => found.push((tool.to_owned(), text.to_owned(), count, session)),
        }
    }
    found.sort_by(|a, b| b.2.cmp(&a.2).then(a.1.cmp(&b.1)).then(a.0.cmp(&b.0)));
    let reasons = found.into_iter().take(REASONS);
    reasons
        .map(|(tool, text, count, session)| {
            let key = crate::usage::reason_id("all", &tool, Some(text.as_str()));
            let reason = Reason {
                text: match text.as_str() {
                    "" => say!("settings.subjects.usage.no_reason").into(),
                    text => reason_said(text).into(),
                },
                tool: tool_said(&tool).into(),
                times: say_count!("settings.subjects.usage.times", count).into(),
                session,
            };
            (key, reason)
        })
        .collect()
}

/// A reason as a sentence of its own: what the agent was told, without the word that opens it.
fn reason_said(text: &str) -> String {
    let text = (text.strip_prefix("refused:")).map_or(text, str::trim_start);
    let mut chars = text.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().chain(chars).collect(),
        None => String::new(),
    }
}

/// What a call of `tool` does.
fn tool_said(tool: &str) -> String {
    match tool {
        "run" => say!("settings.subjects.usage.does.run").to_owned(),
        "fs_read" | "fs_list" | "search" => say!("settings.subjects.usage.does.read").to_owned(),
        "fs_edit" | "fs_write" => say!("settings.subjects.usage.does.edit").to_owned(),
        tool => say!("settings.subjects.usage.does.other", tool = tool),
    }
}

fn week_said(week: Date) -> String {
    say!(
        "settings.subjects.usage.dates.week_of",
        day = figures::date_said(week)
    )
}

fn grain_name(grain: Grain) -> &'static str {
    match grain {
        Grain::Hour => say!("settings.subjects.usage.grains.hour"),
        Grain::Day => say!("settings.subjects.usage.grains.day"),
        Grain::Week => say!("settings.subjects.usage.grains.week"),
    }
}

fn grain_key(grain: Grain) -> &'static str {
    match grain {
        Grain::Hour => "hour",
        Grain::Day => "day",
        Grain::Week => "week",
    }
}

fn id(text: impl std::fmt::Display) -> ElementId {
    ElementId::Name(text.to_string().into())
}

/// A text of the page, read as it is.
fn text(key: impl std::fmt::Display, words: SharedString, ink: Hsla) -> AnyElement {
    div()
        .id(id(key))
        .reads(words.clone())
        .text_color(ink)
        .child(words)
        .test_support()
        .into_any_element()
}

/// The bar of a line: it eases to its length.
fn bar(key: &str, of_most: f32, window: &mut Window, cx: &mut App) -> AnyElement {
    let state = window.use_keyed_state(id(format!("{key}-bar")), cx, |_, _| Motion::settled(0.));
    let now = cx.background_executor().now();
    let reduce = cx.reduce_motion();
    let (long, running) = state.update(cx, |motion, _| {
        if motion.target() != of_most {
            motion.animate(of_most, PANEL, now, reduce);
        }
        (motion.value(now), motion.is_running(now))
    });
    if running {
        window.request_animation_frame();
    }
    div()
        .w(BAR)
        .h(BAR_HEIGHT)
        .child(
            div()
                .h_full()
                .min_w(px(3.))
                .w(relative(long))
                .rounded_r(step::TIGHT)
                .bg(palette(cx).text.opacity(0.52)),
        )
        .into_any_element()
}

/// The mark of a line, in the same place in each.
fn mark(key: &str, mark: Mark, window: &mut Window, cx: &mut App) -> AnyElement {
    let ink = palette(cx).mute;
    let drawn = match mark {
        Mark::None => None,
        Mark::Glyph(glyph) => Some(icon(glyph).size(px(18.)).text_color(ink).into_any_element()),
        Mark::Project(name) => {
            Some(crate::project_picture::drawn(&name, px(20.), cx).into_any_element())
        }
        Mark::Bot(bot) => Some(still(key, &bot, window, cx)),
    };
    div()
        .w(PICTURE)
        .flex_none()
        .flex()
        .justify_center()
        .children(drawn)
        .into_any_element()
}

/// The picture of a bot, its face still.
fn still(key: &str, bot: &Bot, window: &mut Window, cx: &mut App) -> AnyElement {
    let side = f32::from(PICTURE);
    let face = match &bot.look {
        BotLook::Face {
            head,
            colour,
            mouth,
            style,
        } => crate::face::look_of(head, colour, *mouth, *style),
        _ => None,
    };
    match face {
        Some(look) => {
            let key = id(format!("{key}-face"));
            crate::face::Picture::entity(key, look, side, window, cx).into_any_element()
        }
        None => crate::bots::avatar(bot, side, None, false, window, cx),
    }
}

/// What a line shown opens, on the machine whose usage this is.
fn lead(shell: &ShellOf, leads: &Leads, window: &mut Window, cx: &mut App) {
    let machine = shell.machine().map(str::to_owned);
    let leads = leads.clone();
    shell
        .update(cx, |shell, cx| match (leads, machine) {
            (Leads::Nowhere, _) => {}
            (Leads::Bot(bot), _) => shell.open_bot(&bot, window, cx),
            (Leads::Project(project), _) => {
                shell.open(Selection::Project(project), window, cx);
            }
            (Leads::Session(session), Some(machine)) => {
                shell.open_elsewhere(machine, session, window, cx)
            }
            (Leads::Session(session), None) => shell.open_here(session, window, cx),
        })
        .ok();
}

/// The rows of a list, each a line that leads where it says.
fn rows(
    list: &str,
    listing: &mut Listing<Part>,
    parts: &[(String, Part)],
    shell: &ShellOf,
    window: &mut Window,
    cx: &mut App,
) -> ListCard {
    let p = palette(cx);
    let now = cx.background_executor().now();
    listing.sync(parts.iter().cloned(), now, cx.reduce_motion());
    let marked = parts.iter().any(|(_, part)| part.mark != Mark::None);
    let mut card = ListCard::new(id(format!("{list}-list")));
    for row in listing.rows() {
        let Part {
            name,
            line,
            mark: picture,
            leads,
            weighted,
            whole,
            share,
            of_most,
        } = row.value.clone();
        let key = match row.key {
            "" => format!("{list}-none"),
            key => format!("{list}-{key}"),
        };
        let said = say!(
            "settings.subjects.usage.exactly",
            tokens = crate::settings::grouped(whole as usize),
            share = share
        );
        let figures = div()
            .id(id(format!("{key}-value")))
            .reads(said)
            .flex()
            .items_center()
            .text_interface()
            .child(bar(&key, of_most, window, cx))
            .child(div().w(FIGURE).text_right().child(changing(
                id(format!("{key}-figure")),
                figures::tokens(weighted),
                |figure| figure.into_any_element(),
            )))
            .child(
                div()
                    .w(SHARE)
                    .text_right()
                    .text_detail()
                    .text_color(p.faint)
                    .child(share),
            )
            .test_support();
        let leading = marked.then(|| mark(&key, picture, window, cx));
        let mut drawn = ListRow::new(id(&key), name)
            .leading_wide(div().children(leading))
            .trailing(figures);
        if let Some(line) = line {
            drawn = drawn.line(line);
        }
        if leads != Leads::Nowhere {
            let shell = shell.clone();
            drawn = drawn.on_click(move |_, window, cx| lead(&shell, &leads, window, cx));
        }
        card = card.item(id(format!("{key}-item")), row.placement, drawn);
    }
    card
}

impl UsagePage {
    /// The period, or where one went in with the way back and the spans beside; then the project.
    fn top(&self, cx: &mut Context<Self>) -> AnyElement {
        let clock = self.clock();
        let when = match self.inside == Inside::default() {
            true => {
                let at = PERIODS.iter().position(|period| *period == self.period);
                let this = cx.entity().downgrade();
                Segmented::new(
                    "used-period",
                    say!("settings.subjects.usage.period"),
                    PERIODS.map(|period| (period.key(), period.name())),
                    at.unwrap_or_default(),
                )
                .on_choose(move |at, _, cx| {
                    this.update(cx, |this, cx| this.choose_period(PERIODS[at], cx))
                        .ok();
                })
                .into_any_element()
            }
            false => self.way_back(&clock, cx),
        };
        let depth = [
            self.inside.week.is_some(),
            self.inside.day.is_some(),
            self.inside.hour.is_some(),
        ];
        let projects = (self.shell.upgrade())
            .map(|shell| shell.read(cx).projects_on(self.shell.machine()))
            .unwrap_or_default();
        let every = say!("settings.subjects.usage.every_project");
        let mut options = vec![SelectOption::new("every", every)];
        options.extend((projects.iter()).map(|name| {
            SelectOption::new(format!("project-{name}"), name.clone())
                .picture(choice_picture::project(name))
        }));
        let chosen = (self.project.as_ref())
            .and_then(|chosen| projects.iter().position(|name| name == chosen))
            .map_or(0, |at| at + 1);
        let this = cx.entity().downgrade();
        let select = Select::new("used-project", options, chosen)
            .fit()
            .on_choose(move |at, _, cx| {
                let project = at.checked_sub(1).and_then(|at| projects.get(at).cloned());
                this.update(cx, |this, cx| this.choose_project(project, cx))
                    .ok();
            });
        div()
            .flex()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap(space::SM)
            .child(enter(id(format!("used-enter-when-{depth:?}")), 0, when))
            .child(select)
            .into_any_element()
    }

    fn way_back(&self, clock: &Clock, cx: &mut Context<Self>) -> AnyElement {
        let Inside { day, hour, .. } = self.inside;
        let (before, after) = match (hour, day) {
            (Some(_), _) => (
                say!("settings.subjects.usage.beside.hour_before"),
                say!("settings.subjects.usage.beside.hour_after"),
            ),
            (_, Some(_)) => (
                say!("settings.subjects.usage.beside.day_before"),
                say!("settings.subjects.usage.beside.day_after"),
            ),
            _ => (
                say!("settings.subjects.usage.beside.week_before"),
                say!("settings.subjects.usage.beside.week_after"),
            ),
        };
        let beside = |key: &'static str, glyph, words: &'static str, by: i64| {
            let to = self.beside(by, clock);
            Button::icon(key, glyph, words)
                .disabled(to.is_none())
                .on_click(cx.listener(move |this, _, _, cx| {
                    if let Some(to) = this.beside(by, &this.clock()) {
                        this.inside = to;
                        this.look(cx);
                    }
                }))
        };
        let (earlier, later) = (
            beside("used-before", Icon::Previous, before, -1),
            beside("used-after", Icon::Next, after, 1),
        );
        let back = Button::secondary("used-back", self.back_said(clock))
            .leading(Icon::Previous)
            .on_click(cx.listener(|this, _, _, cx| this.go_back(cx)));
        let ink = palette(cx).text;
        let said = SharedString::from(self.span_said(clock));
        div()
            .flex()
            .items_center()
            .gap(space::SM)
            .child(back)
            .child(
                div()
                    .flex_none()
                    .text_heading()
                    .whitespace_nowrap()
                    .child(changing("used-when-words", said, move |said| {
                        text("used-when", said, ink)
                    })),
            )
            .child(div().flex().child(earlier).child(later))
            .into_any_element()
    }

    fn tile(&self, tile: &Tile, cx: &App) -> AnyElement {
        let p = palette(cx);
        let key = format!("used-{}", tile.key);
        let figure = {
            let key = key.clone();
            changing(
                id(format!("{key}-figure")),
                tile.figure.clone(),
                move |figure| text(&key, figure, p.text),
            )
        };
        div()
            .flex_1()
            .min_w(px(150.))
            .child(div().on_step(TextStep::Large).child(figure))
            .child(div().text_interface().child(tile.words.clone()))
            .children(tile.line.clone().map(|line| {
                let line = text(format!("{key}-line"), line, p.faint);
                div().text_detail().child(line)
            }))
            .into_any_element()
    }

    /// How much, and when.
    fn summary(&self, shown: &Shown, cx: &mut Context<Self>) -> AnyElement {
        let p = palette(cx);
        let tiles = shown.tiles.iter().map(|tile| self.tile(tile, cx));
        let tiles = div()
            .flex()
            .flex_wrap()
            .gap(space::LG)
            .children(tiles.collect::<Vec<_>>());
        let hint = changing(
            "used-hint-words",
            shown.hint.unwrap_or_default(),
            move |hint| text("used-hint", hint, p.faint),
        );
        let grains = (shown.grains.len() > 1).then(|| {
            let grains = shown.grains.clone();
            let at = grains.iter().position(|grain| Some(*grain) == shown.grain);
            let this = cx.entity().downgrade();
            Segmented::new(
                "used-grain",
                say!("settings.subjects.usage.grain"),
                grains
                    .iter()
                    .map(|grain| (grain_key(*grain), grain_name(*grain)))
                    .collect::<Vec<_>>(),
                at.unwrap_or_default(),
            )
            .on_choose(move |at, _, cx| {
                let grain = grains[at];
                this.update(cx, |this, cx| this.choose_grain(grain, cx))
                    .ok();
            })
        });
        let say = div()
            .flex()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap(space::SM)
            .child(div().text_detail().child(hint))
            .children(grains);
        let plans = Button::quiet("used-plans", say!("settings.subjects.usage.plans")).on_click(
            cx.listener(|this, _, window, cx| {
                let shell = (*this.shell).clone();
                shell
                    .update(cx, |shell, cx| {
                        shell.open_settings_at(Reveal::Providers, window, cx)
                    })
                    .ok();
            }),
        );
        let foot = div()
            .flex()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap(space::SM)
            .py(space::SM)
            .border_t_1()
            .border_color(p.line)
            .child(div().flex_1().min_w(px(240.)).text_detail().child(text(
                "used-token",
                say!("settings.subjects.usage.token").into(),
                p.faint,
            )))
            .child(plans);
        Card::new()
            .id("used-card")
            .child(
                div()
                    .px(step::WIDE)
                    .pt(space::LG)
                    .flex()
                    .flex_col()
                    .gap(space::MD)
                    .child(tiles)
                    .child(say)
                    .child(self.chart.clone())
                    .child(foot),
            )
            .into_any_element()
    }

    /// Who, or what, it went to.
    fn went(&mut self, shown: &Shown, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let at = shown.lists.iter().position(|(by, _)| *by == self.by);
        let at = at.unwrap_or_default();
        let offered: Vec<By> = shown.lists.iter().map(|(by, _)| *by).collect();
        let this = cx.entity().downgrade();
        let names = offered.iter().map(|by| (by.key(), by.name()));
        // Five choices: the kit's segmented control of four at most is for a form.
        let choice = Segmented::optional(
            "used-by",
            say!("settings.subjects.usage.lists"),
            names.collect::<Vec<_>>(),
            Some(at),
        )
        .on_choose(move |at, _, cx| {
            let by = offered[at];
            this.update(cx, |this, cx| {
                this.by = by;
                cx.notify();
            })
            .ok();
        });
        let list = shown.lists.get(at).map(|(by, parts)| {
            let listing = LISTS.iter().position(|of| of == by).unwrap_or_default();
            let list = format!("used-{}", by.key());
            let card = rows(
                &list,
                &mut self.lists[listing],
                parts,
                &self.shell,
                window,
                cx,
            );
            enter(id(format!("used-enter-{}", by.key())), 0, card)
        });
        Section::new("used-lists", say!("settings.subjects.usage.lists"))
            .child(choice)
            .children(list)
            .into_any_element()
    }

    /// The costliest tasks: a line each, which unfolds on what explains it.
    fn costliest(
        &mut self,
        shown: &Shown,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = palette(cx);
        let now = cx.background_executor().now();
        (self.tasks).sync(shown.tasks.iter().cloned(), now, cx.reduce_motion());
        let drawn: Vec<_> = (self.tasks.rows())
            .map(|row| (row.key.to_owned(), row.placement, row.value.clone()))
            .collect();
        let mut card = ListCard::new("used-tasks-list");
        for (task_key, placement, task) in drawn {
            let key = format!("used-task-{task_key}");
            let open = self.open_tasks.contains(&task_key);
            let turned = turning(id(format!("{key}-chevron")), open, window, cx);
            let chevron = icon(Icon::Chevron)
                .size(px(12.))
                .text_color(p.faint)
                .with_transformation(Transformation::rotate(radians(-FRAC_PI_2 * turned)));
            // Beside the two lines of the task, which stay where they are as it unfolds.
            let figure = div()
                .pt(step::SNUG)
                .flex()
                .items_center()
                .gap(space::SM)
                .text_interface()
                .child(text(format!("{key}-value"), task.figure.clone(), p.text))
                .child(chevron);
            let words = |words: Option<SharedString>| words.map(|words| div().child(words));
            let line = div()
                .flex()
                .gap(space::SM)
                .text_detail()
                .text_color(p.mute)
                .overflow_hidden()
                .whitespace_nowrap()
                .children(words(task.whose.clone()))
                .children(words(task.ended.clone()));
            let why = task
                .why
                .clone()
                .map(|why| text(format!("{key}-why"), why, p.mute));
            let facts = (task.facts.iter().enumerate())
                .map(|(n, fact)| text(format!("{key}-fact-{n}"), fact.clone(), p.faint));
            let opens = task.session.clone().map(|session| {
                let shell = self.shell.clone();
                Button::secondary(
                    id(format!("{key}-open")),
                    say!("settings.subjects.usage.open_task"),
                )
                .on_click(move |_, window, cx| {
                    // The line around it is not pressed.
                    cx.stop_propagation();
                    lead(&shell, &Leads::Session(session.clone()), window, cx);
                })
            });
            let explained = div()
                .pt(space::SM)
                .pb(space::XS)
                .flex()
                .flex_col()
                .items_start()
                .gap(space::SM)
                .text_interface()
                .children(why)
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .gap(space::MD)
                        .text_detail()
                        .children(facts),
                )
                .children(opens);
            let picture = mark(&key, Mark::Project(task.project.clone()), window, cx);
            let row = ListRow::new(id(&key), task.title.clone())
                .leading_wide(div().pt(step::SNUG).child(picture))
                .trailing(figure)
                .below(div().child(line).child(presence(
                    id(format!("{key}-body")),
                    open,
                    explained,
                )))
                .decorate(move |row| row.items_start().aria_expanded(open))
                .on_click(cx.listener(move |this, _, _, cx| {
                    if !this.open_tasks.remove(&task_key) {
                        this.open_tasks.insert(task_key.clone());
                    }
                    cx.notify();
                }));
            card = card.item(id(format!("{key}-item")), placement, row);
        }
        Section::new("used-tasks", say!("settings.subjects.usage.tasks"))
            .sentence(say!("settings.subjects.usage.tasks_line"))
            .child(card)
            .into_any_element()
    }

    /// What filled the agents' context.
    fn head(&mut self, shown: &Shown, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let shell = self.shell.clone();
        let card = rows(
            "used-filled",
            &mut self.filled,
            &shown.filled,
            &shell,
            window,
            cx,
        );
        Section::new("used-filled", say!("settings.subjects.usage.filled"))
            .sentence(say!(
                "settings.subjects.usage.filled_line",
                total = shown.total
            ))
            .child(card)
            .into_any_element()
    }

    /// Week by week, folded, with why calls were refused.
    fn by_week(&mut self, shown: &Shown, cx: &mut Context<Self>) -> AnyElement {
        let p = palette(cx);
        let line =
            |cells: [SharedString; 4], ink: Hsla| {
                div()
                    .flex()
                    .gap(space::SM)
                    .py(space::SM)
                    .text_color(ink)
                    .children(cells.into_iter().enumerate().map(|(n, cell)| {
                        div().flex_1().when(n > 0, |d| d.text_right()).child(cell)
                    }))
            };
        let head = [
            say!("settings.subjects.usage.table.week"),
            say!("settings.subjects.usage.table.used"),
            say!("settings.subjects.usage.table.each"),
            say!("settings.subjects.usage.table.refused"),
        ];
        let weeks = shown.weeks.iter().map(|week| {
            line(week.cells.clone(), p.text)
                .id(id(format!("used-week-{}", week.key)))
                .reads(week.said.clone())
                .border_t_1()
                .border_color(p.line)
                .test_support()
        });
        let table = div()
            .text_interface()
            .child(line(head.map(SharedString::from), p.faint).text_detail())
            .children(weeks);
        let why = self.refused(shown, cx);
        let body = div()
            .flex()
            .flex_col()
            .gap(space::LG)
            .child(table)
            .child(place("usage-calls", why));
        let this = cx.entity().downgrade();
        let title = say!("settings.subjects.usage.weeks");
        let fold = Unfolding::new("used-weeks", self.weeks_open)
            .label(title)
            .line(div().text_heading().child(title))
            .body(body)
            .on_toggle(move |open, _, cx| {
                this.update(cx, |this, cx| {
                    this.weeks_open = open;
                    cx.notify();
                })
                .ok();
            });
        Card::new()
            .id("used-weeks-card")
            .child(div().p(step::TIGHT).child(fold))
            .into_any_element()
    }

    fn refused(&mut self, shown: &Shown, cx: &mut Context<Self>) -> AnyElement {
        let p = palette(cx);
        let now = cx.background_executor().now();
        (self.reasons).sync(shown.reasons.iter().cloned(), now, cx.reduce_motion());
        let mut card = ListCard::new("used-reasons-list");
        for row in self.reasons.rows() {
            let (key, reason) = (row.key, row.value.clone());
            let mut drawn = ListRow::new(id(key), reason.text)
                .line(reason.tool)
                .trailing(div().text_interface().child(text(
                    format!("{key}-value"),
                    reason.times,
                    p.mute,
                )));
            if let Some(session) = reason.session {
                let (shell, leads) = (self.shell.clone(), Leads::Session(session));
                drawn = drawn.on_click(move |_, window, cx| lead(&shell, &leads, window, cx));
            }
            card = card.item(id(format!("{key}-item")), row.placement, drawn);
        }
        let any = !self.reasons.is_empty();
        let none = (!any).then(|| say!("settings.subjects.usage.none_refused").into());
        div()
            .flex()
            .flex_col()
            .child(div().pb(space::SM).text_heading().child(text(
                "used-reasons-title",
                say!("settings.subjects.usage.calls").into(),
                p.text,
            )))
            .child(presence("used-reasons-shown", any, card))
            .child(presence_of("used-no-reason", none, move |none| {
                div()
                    .text_detail()
                    .child(text("used-none-refused", none, p.mute))
                    .into_any_element()
            }))
            .into_any_element()
    }

    /// Nothing was used, or the figures could not be read.
    fn nothing(&self, cx: &mut Context<Self>) -> AnyElement {
        let state = match (&self.shown, &self.failed) {
            (None, Some(why)) => EmptyState::new(
                "used-failed",
                glyphs::FAILED,
                say!("settings.subjects.usage.not_read"),
            )
            .line(why.clone())
            .action(
                Button::secondary("used-again", say!("settings.subjects.usage.again"))
                    .on_click(cx.listener(|this, _, _, cx| this.look(cx))),
            ),
            (Some(shown), _) if shown.nothing == Some(Nothing::Yet) => EmptyState::new(
                "used-nothing-yet",
                glyphs::GAUGE,
                say!("settings.subjects.usage.nothing_yet"),
            )
            .line(say!("settings.subjects.usage.nothing_yet_line")),
            _ => EmptyState::new(
                "used-nothing",
                glyphs::GAUGE,
                match self.project.is_some() {
                    true => say!("settings.subjects.usage.nothing_there"),
                    false => say!("settings.subjects.usage.nothing_then"),
                },
            ),
        };
        Card::new()
            .child(div().min_h(px(200.)).flex().child(state))
            .into_any_element()
    }
}

impl Render for UsagePage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if !self.started {
            self.started = true;
            // The page is being drawn while it asks: after.
            let this = cx.entity().downgrade();
            cx.defer(move |cx| {
                this.update(cx, |this, cx| this.look(cx)).ok();
            });
        }
        let shown = self.shown.clone().unwrap_or_default();
        let waits = self.shown.is_none() && self.failed.is_none();
        let empty = !waits && (self.shown.is_none() || shown.nothing.is_some());
        let mut blocks: Vec<AnyElement> = Vec::new();
        // Before the first turn there is nothing to choose.
        if shown.nothing != Some(Nothing::Yet) {
            blocks.push(self.top(cx));
        }
        if empty {
            blocks.push(self.nothing(cx));
        } else {
            let first = match waits {
                true => div().into_any_element(),
                false => self.summary(&shown, cx),
            };
            let skeleton = Skeleton::new("used-skeleton").h(px(330.));
            blocks.push(
                place(
                    "usage-summary",
                    awaiting("used-awaiting", waits, skeleton, first),
                )
                .into_any_element(),
            );
        }
        if !waits && !empty {
            blocks.push(place("usage-lists", self.went(&shown, window, cx)).into_any_element());
            if !shown.tasks.is_empty() {
                let tasks = self.costliest(&shown, window, cx);
                blocks.push(place("usage-tasks", tasks).into_any_element());
            }
            blocks.push(place("usage-filled", self.head(&shown, window, cx)).into_any_element());
            if self.has_weeks() {
                blocks.push(place("usage-weeks", self.by_week(&shown, cx)).into_any_element());
            }
        }
        div()
            .id("used")
            .w_full()
            .flex()
            .flex_col()
            .gap(space::XL)
            .text_color(palette(cx).text)
            .children(blocks.into_iter().enumerate().map(|(n, block)| {
                // A block keeps its place in the order as others come before it.
                enter(id(format!("used-enter-{n}-{empty}")), n, block)
            }))
            .test_support()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_machine_of_before_is_asked_the_splits_it_has() {
        let asked = Asked {
            project: None,
            span: Span {
                since: Timestamp::from_millisecond(1).unwrap(),
                until: Timestamp::from_millisecond(2).unwrap(),
            },
            by_hour: true,
        };
        assert_eq!(
            asked.params(false),
            json!({"project": null, "since": 1, "until": 2, "by": "hour", "also":
                ["bot,session", "project", "purpose", "model,provider", "account,provider"]})
        );
        assert_eq!(
            asked.params(true),
            json!({"project": null, "since": 1, "until": 2, "by": "day", "also":
                ["purpose", "model,provider", "account,provider"]})
        );
        assert!(is_of_before("no split `bot`: day, model or session"));
        assert!(!is_of_before("the daemon did not answer"));
    }

    #[test]
    fn a_model_is_said_as_people_call_it() {
        for (model, said) in [
            ("claude-opus-5-5", "Opus 5.5"),
            ("claude-haiku-4-5-20251001", "Haiku 4.5"),
            ("gpt-6-codex", "gpt-6-codex"),
            ("mistral/devstral", "devstral"),
            ("fable", "fable"),
        ] {
            assert_eq!(model_said(model), said);
        }
    }

    #[test]
    fn the_same_reason_of_two_weeks_is_one_line() {
        let said = |count: u64, session: &str| {
            json!({"tool": "run", "reason": "refused: this line needs a shell.", "count": count,
                "session": session})
        };
        let other = json!({"tool": "fs_edit", "reason": null, "count": 4, "session": "s3"});
        let stats = json!({"calls": [{"reasons": [said(2, "s1")]},
            {"reasons": [other, said(3, "s2")]}]});
        let found: Vec<_> = reasons(&stats).into_iter().map(|(_, one)| one).collect();
        assert_eq!(found.len(), 2);
        assert_eq!(found[0].text, "This line needs a shell.");
        assert_eq!(found[0].times, "5 times");
        assert_eq!(found[0].session.as_deref(), Some("s2"));
        assert_eq!(found[1].text, "No reason was given");
        assert_eq!(found[1].tool, "Edits a file");
    }

    #[test]
    fn the_parts_of_a_list_add_up_and_what_is_not_recorded_comes_last() {
        let part = |key: &str, weighted: f64| (key.to_owned(), Part::new("".into(), weighted));
        let parts = shared(
            vec![
                part("a", 10.4),
                part(UNKNOWN, 100.4),
                part("", 0.4),
                part("none", 0.),
            ],
            111.2,
        );
        let keys: Vec<_> = parts.iter().map(|(key, _)| key.as_str()).collect();
        assert_eq!(keys, ["a", "", UNKNOWN]);
        assert_eq!(parts.iter().map(|(_, part)| part.whole).sum::<u64>(), 111);
        assert_eq!(parts[2].1.share, "90%");
        assert_eq!(parts[1].1.share, "<1%");
    }
}
