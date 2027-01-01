//! Settings, Usage (#547, `docs/usage.md`): what the agents of this machine used over a period,
//! in weighted tokens, the cost per merged task and the cost of a review (#1643). The period (7,
//! 30 or 90 days) and the project (all or one) are chosen at the top; the cost per merged task
//! with its counts and the cost of a review, then the weighted tokens by day, by model, by tuning
//! and by purpose, each a row with a meter, the costliest sessions, each opening its session, and
//! the tool calls refused and failed each week (#998), so that a rule's effect can be seen, each
//! week's most frequent reasons folded under it, each opening a session it happened in (#1754).
//! The window computes nothing: each number is the daemon's (`usage.stats`), read, in one call,
//! when the tab is first shown, when the period or the project changes, and on Check again.
//!
//! What moves: the sections enter staggered; each part waits for its read behind its skeleton
//! (`awaiting`); the period's highlight slides (`Segmented`); the rows of a split unfold
//! staggered, fold away and slide as the period changes (`Listing`), a week's row of the calls
//! and a row of its reasons too; a week's reasons unfold and fold away under it, their chevron
//! turning and their count fading (`Disclosure`); a number or a meter whose
//! reading changed fades back in (`changing`), the meters growing in as they are drawn; the line
//! about projects with no forge and the line of a period with no refused call unfold and fold away
//! (`presence_of`); the trend's chart draws in (the kit's `Chart`) and folds away with its last
//! curve when the period has none (`presence_of`); a week's "tuning changed" tag unfolds
//! (`ListRow::tag`); the buttons, the select
//! and a session's or a reason's row are the kit's (their hover and press fade).

use std::collections::{HashMap, HashSet};

use gpui_design_system::{
    Button, Chart, ChartData, Disclosure, Field, ListCard, ListRow, Listing, Progress, Section,
    Segmented, Select, SelectOption, Series, Skeleton, awaiting, changing, enter, palette,
    presence, presence_of, space,
};
use gpui_kit::{
    AnyElement, AppContext as _, Context, ElementId, Entity, InteractiveElement, IntoElement,
    ParentElement, Render, SharedString, Styled, TestSupportExt as _, Window, div, px,
};
use serde_json::{Value, json};

use crate::a11y::Told as _;
use crate::actions::Command;
use crate::choice_picture;
use crate::commands::ShellOf;
use crate::design::Scale as _;
use crate::settings::subjects::usage::UsagePage;

/// The periods offered, in days, and their words.
pub const PERIODS: [(&str, &str); 3] = [("7", "7 days"), ("30", "30 days"), ("90", "90 days")];

/// The splits the tab shows, in order; the first is the call's own, the others come `also`.
pub const SPLITS: [(&str, &str); 6] = [
    ("day", "By day"),
    ("model", "By model"),
    ("tuning", "By tuning"),
    ("purpose", "By purpose"),
    ("account", "By account"),
    ("session", "By session"),
];

/// Said once under the cost per merged task: a task is counted by its turns in the period.
const PERIOD_NOTE: &str = "Turns in the period only.";

const DAY: u64 = 24 * 3_600_000;

/// The part of a split by purpose of the turns recorded before the purpose was, as the daemon
/// keys it.
const UNKNOWN: &str = "unknown";

/// What the tab says of the tasks of a project with no forge, once.
pub fn unknown_line(count: u64) -> String {
    match count {
        1 => "1 task of a project with no forge has no known outcome: it is left out.".to_owned(),
        n => {
            format!("{n} tasks of projects with no forge have no known outcome: they are left out.")
        }
    }
}

/// What to do with the daemon's answer to a request of the tab.
#[derive(Clone, Debug, PartialEq)]
pub enum Then {
    /// `usage.stats`, for the reading `reading`: an answer to an older one is late.
    Stats { reading: u64 },
    /// The same for the page of the settings ([`UsagePage`]).
    Page { reading: u64 },
}

/// One part of a split, as the daemon said it.
#[derive(Clone, Debug, PartialEq)]
struct Part {
    weighted: f64,
    cache_read_share: Option<f64>,
    /// The share of the context read from the cache.
    cache_hit: Option<f64>,
    /// None of its prompts was long enough to cache.
    too_short: bool,
    /// A model recorded by an alias whose model is not known.
    alias: bool,
    /// A session's title.
    title: Option<String>,
    /// The part that sums the sessions past the costliest: how many.
    others: Option<u64>,
}

/// A week of the trend, as the daemon said it (`weeks`).
#[derive(Clone, Debug, PartialEq)]
struct Trend {
    cost: Option<f64>,
    cache: Option<f64>,
    failed: Option<f64>,
    refused: u64,
    tuning_changed: bool,
    /// The change from the week before, when it had turns.
    change: Option<Change>,
}

/// A week's change from the week before: the cost as a ratio, the shares as differences.
#[derive(Clone, Debug, PartialEq)]
struct Change {
    cost: Option<f64>,
    cache: Option<f64>,
    failed: Option<f64>,
    refused: Option<i64>,
}

/// The parts of the weighted tokens by what filled the context, as the daemon keys them
/// (`filled`), with their names, in the order a tie is drawn in.
pub const FILLED: [(&str, &str); 7] = [
    ("instructions", "Instructions"),
    ("memory", "Memory"),
    ("files", "Files read"),
    ("tools", "Tool and command outputs"),
    ("replies", "Reasoning and replies"),
    ("compaction", "Compactions"),
    (UNKNOWN, "Not recorded"),
];

/// One of the costliest tasks, as the daemon said it (`costliest`).
#[derive(Clone, Debug, PartialEq)]
struct Costly {
    project: String,
    workspace: String,
    weighted: f64,
    outcome: String,
    turns: u64,
    refused: u64,
    compactions: u64,
    tool_output_share: Option<f64>,
    /// What filled its context, as the line under it says it.
    filled: String,
    /// The session that cost it the most, which its row opens.
    session: Option<String>,
}

/// A week of tool calls refused and failed, as the daemon counted them.
#[derive(Clone, Debug, PartialEq)]
struct Week {
    refused: u64,
    failed: u64,
    /// Its most frequent reasons, the most frequent first, each by its key (`reason_key`).
    reasons: Vec<(String, Reason)>,
}

/// A reason calls of a week were refused or failed for, as the daemon said it.
#[derive(Clone, Debug, PartialEq)]
struct Reason {
    tool: String,
    /// The first sentence of what the agent was told; none when its agent did not report it.
    reason: Option<String>,
    count: u64,
    /// The session of the last call refused for it, which its row opens.
    session: Option<String>,
}

/// The id of the row of a week's reason: the same for the same tool and reason from one reading
/// to the next, so that a row that moves slides rather than leaving and coming back.
pub fn reason_id(week: &str, tool: &str, reason: Option<&str>) -> String {
    format!("usage-calls-{week}-reason-{}", reason_key(tool, reason))
}

/// A reason's key: a hash of its tool and its text (FNV-1a, stable across runs).
fn reason_key(tool: &str, reason: Option<&str>) -> String {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    let text = format!("{tool}\u{1f}{}", reason.unwrap_or("\u{0}"));
    for byte in text.bytes() {
        hash = (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3);
    }
    format!("{hash:016x}")
}

pub struct UsageSection {
    shell: ShellOf,
    started: bool,
    /// The period chosen, an index of [`PERIODS`].
    period: usize,
    /// The project chosen; none is every project.
    project: Option<String>,
    /// The reading asked last: what answers an older one is dropped.
    reading: u64,
    /// The last answer.
    read: Option<Result<Value, String>>,
    rows: [Listing<Part>; 6],
    /// The weeks of refused and failed calls, the newest first.
    weeks: Listing<Week>,
    /// The weeks whose reasons are unfolded.
    open_weeks: HashSet<String>,
    /// The reasons of each week, as they are drawn.
    reasons: HashMap<String, Listing<Reason>>,
    /// The weeks of the trend that had turns, the newest first.
    trend: Listing<Trend>,
    /// The curve of the cost per merged task drawn last: it stays while it folds away.
    curve: Option<ChartData>,
    /// The weighted tokens by what filled the context, the largest first.
    filled: Listing<f64>,
    /// The costliest tasks, the costliest first.
    costly: Listing<Costly>,
    /// What takes this tab's place once the settings are a page, made when it is first shown.
    page: Option<Entity<UsagePage>>,
}

impl UsageSection {
    pub fn new(shell: ShellOf) -> Self {
        Self {
            shell,
            started: false,
            period: 1,
            project: None,
            reading: 0,
            read: None,
            rows: Default::default(),
            weeks: Listing::default(),
            open_weeks: HashSet::new(),
            reasons: HashMap::new(),
            trend: Listing::default(),
            curve: None,
            filled: Listing::default(),
            costly: Listing::default(),
            page: None,
        }
    }

    /// The usage on the page of the settings.
    pub fn page(&mut self, cx: &mut Context<Self>) -> Entity<UsagePage> {
        let shell = self.shell.clone();
        self.page
            .get_or_insert_with(|| cx.new(|cx| UsagePage::new(shell, cx)))
            .clone()
    }

    /// Whether it asked the daemon already ([`Self::ensure`]).
    pub fn is_started(&self) -> bool {
        self.started
    }

    /// Reads the statistics the first time the tab is shown.
    pub fn ensure(&mut self, cx: &mut Context<Self>) {
        if !self.started {
            self.started = true;
            // The page is being drawn while it asks: after.
            let this = cx.entity().downgrade();
            cx.defer(move |cx| {
                this.update(cx, |this, cx| this.check_again(cx)).ok();
            });
        }
    }

    /// Reads the statistics anew, for the period and the project chosen.
    pub fn check_again(&mut self, cx: &mut Context<Self>) {
        self.started = true;
        self.reading += 1;
        let days: u64 = PERIODS[self.period].0.parse().unwrap_or(30);
        let until = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |now| now.as_millis() as u64);
        self.shell.perform(
            Command::Ask {
                method: "usage.stats".to_owned(),
                params: json!({"project": self.project, "since": until.saturating_sub(days * DAY),
                    "until": until, "by": SPLITS[0].0,
                    "also": SPLITS[1..].iter().map(|(by, _)| *by).collect::<Vec<_>>()}),
                then: crate::extensions::Then::Usage(Then::Stats {
                    reading: self.reading,
                }),
            },
            cx,
        );
        cx.notify();
    }

    pub fn choose_period(&mut self, period: usize, cx: &mut Context<Self>) {
        if period != self.period && period < PERIODS.len() {
            self.period = period;
            self.check_again(cx);
        }
    }

    pub fn choose_project(&mut self, project: Option<String>, cx: &mut Context<Self>) {
        if project != self.project {
            self.project = project;
            self.check_again(cx);
        }
    }

    /// The daemon's answer to a request of the tab.
    pub fn answered(&mut self, then: Then, answer: Result<Value, String>, cx: &mut Context<Self>) {
        let reading = match then {
            Then::Stats { reading } => reading,
            Then::Page { reading } => {
                if let Some(page) = &self.page {
                    page.update(cx, |page, cx| page.answered(reading, answer, cx));
                }
                return;
            }
        };
        if reading != self.reading {
            return;
        }
        self.read = Some(answer);
        cx.notify();
    }

    /// The last answer read: the totals, the tasks and the splits.
    pub fn stats(&self) -> Option<&Value> {
        self.read.as_ref().and_then(|read| read.as_ref().ok())
    }

    fn summary(&self, cx: &mut Context<Self>) -> AnyElement {
        let skeleton = Skeleton::new("usage-summary-skeleton").h(px(160.));
        let section = Section::new("usage-summary", "Cost per merged task").sentence(
            "What a finished task cost, in weighted tokens: merged and failed tasks over the \
             merged ones. Tasks in progress are left out.",
        );
        let Some(stats) = self.stats() else {
            let failed = self
                .read
                .as_ref()
                .and_then(|read| read.as_ref().err())
                .cloned();
            return section
                .child(awaiting(
                    "usage-summary-awaiting",
                    failed.is_none(),
                    skeleton,
                    div()
                        .id("usage-summary-failed")
                        .text_interface()
                        .text_color(palette(cx).mute)
                        .children(failed.map(SharedString::from))
                        .test_support(),
                ))
                .into_any_element();
        };
        let tasks = &stats["tasks"];
        let count = |key: &str| tasks[key].as_u64().unwrap_or_default();
        let value = |id: &str, text: String| {
            let id = id.to_owned();
            changing(
                ElementId::Name(format!("{id}-change").into()),
                text.clone(),
                move |text| {
                    div()
                        .id(ElementId::Name(id.into()))
                        .reads(text.clone())
                        .flex_none()
                        .whitespace_nowrap()
                        .text_interface()
                        .child(text)
                        .test_support()
                        .into_any_element()
                },
            )
        };
        let cost = match tasks["cost_per_merged_task"].as_f64() {
            Some(cost) => tokens(cost),
            None => "No task merged".to_owned(),
        };
        let total = &stats["total"];
        let list = ListCard::new("usage-summary-list")
            .row(
                ListRow::new("usage-summary-cost", "Cost per merged task")
                    .trailing(value("usage-summary-cost-value", cost)),
            )
            .row(
                ListRow::new("usage-summary-merged", "Merged").trailing(value(
                    "usage-summary-merged-value",
                    count("merged").to_string(),
                )),
            )
            .row(
                ListRow::new("usage-summary-failed-tasks", "Failed")
                    .line("Removed without a merged pull request: their cost counts.")
                    .trailing(value(
                        "usage-summary-failed-value",
                        count("failed").to_string(),
                    )),
            )
            .row(
                ListRow::new("usage-summary-in-progress", "In progress").trailing(value(
                    "usage-summary-in-progress-value",
                    count("in_progress").to_string(),
                )),
            )
            .row(
                ListRow::new("usage-summary-review", "Cost per review")
                    .line(review_line(&stats["reviews"]))
                    .trailing(value(
                        "usage-summary-review-value",
                        match stats["reviews"]["per_review"].as_f64() {
                            Some(cost) => tokens(cost),
                            None => "No review".to_owned(),
                        },
                    )),
            )
            .row(
                ListRow::new("usage-summary-weighted", "Weighted tokens")
                    .line(share_line(
                        total["cache_hit"].as_f64(),
                        total["cache_read_share"].as_f64(),
                    ))
                    .trailing(value(
                        "usage-summary-weighted-value",
                        tokens(total["weighted"].as_f64().unwrap_or_default()),
                    )),
            );
        let unknown = count("unknown");
        let p = palette(cx);
        section
            .child(awaiting(
                "usage-summary-awaiting",
                false,
                skeleton,
                div()
                    .flex()
                    .flex_col()
                    .child(list)
                    .child(
                        div()
                            .id("usage-summary-period-note")
                            .pt(space::SM)
                            .reads(PERIOD_NOTE)
                            .text_detail()
                            .text_color(p.mute)
                            .child(PERIOD_NOTE)
                            .test_support(),
                    )
                    .child(
                        presence_of(
                            "usage-summary-unknown-presence",
                            (unknown > 0).then(|| SharedString::from(unknown_line(unknown))),
                            move |line| {
                                div()
                                    .id("usage-summary-unknown")
                                    .reads(line.clone())
                                    .text_detail()
                                    .text_color(p.mute)
                                    .child(line)
                                    .test_support()
                                    .into_any_element()
                            },
                        )
                        .space(space::SM),
                    ),
            ))
            .into_any_element()
    }

    fn split(&mut self, at: usize, cx: &mut Context<Self>) -> AnyElement {
        let (by, title) = SPLITS[at];
        let p = palette(cx);
        let now = cx.background_executor().now();
        let reduce = cx.reduce_motion();
        let mut groups: Vec<(String, Part)> = self
            .stats()
            .and_then(|stats| match at {
                0 => stats["groups"].as_array(),
                _ => stats["also"][by].as_array(),
            })
            .into_iter()
            .flatten()
            .map(|group| {
                let others = group["others"].as_u64();
                (
                    match others {
                        Some(_) => "others".to_owned(),
                        None => group["key"].as_str().unwrap_or_default().to_owned(),
                    },
                    Part {
                        weighted: group["weighted"].as_f64().unwrap_or_default(),
                        cache_read_share: group["cache_read_share"].as_f64(),
                        cache_hit: group["cache_hit"].as_f64(),
                        too_short: group["too_short_to_cache"] == true,
                        alias: group["alias"] == true,
                        title: group["title"].as_str().map(str::to_owned),
                        others,
                    },
                )
            })
            .collect();
        // The newest day first; the sessions as the daemon ordered them, the costliest first and
        // the rest last; a model, a tuning or a purpose by what it used.
        match by {
            "day" => groups.reverse(),
            "session" => {}
            _ => groups.sort_by(|a, b| b.1.weighted.total_cmp(&a.1.weighted)),
        }
        // A purpose's bar is its share of the whole; any other part's, of the largest part.
        let most = match by {
            "purpose" => self
                .stats()
                .and_then(|stats| stats["total"]["weighted"].as_f64())
                .unwrap_or_default(),
            _ => groups
                .iter()
                .map(|(_, part)| part.weighted)
                .fold(0.0, f64::max),
        };
        self.rows[at].sync(groups.clone(), now, reduce);
        let drawn: Vec<_> = self.rows[at]
            .rows()
            .map(|row| (row.key.to_owned(), row.placement, row.value.clone()))
            .collect();
        let mut list = ListCard::new(ElementId::Name(format!("usage-{by}-list").into()));
        for (key, placement, part) in drawn {
            let id = format!("usage-{by}-{}", if key.is_empty() { "none" } else { &key });
            let share = if most > 0.0 {
                part.weighted / most
            } else {
                0.0
            };
            let meter = {
                let id = id.clone();
                changing(
                    ElementId::Name(format!("{id}-meter-change").into()),
                    format!("{share:.4}"),
                    move |reading| {
                        Progress::new(
                            ElementId::Name(format!("{id}-meter-{reading}").into()),
                            share as f32,
                        )
                        .into_any_element()
                    },
                )
            };
            let amount = {
                let id = format!("{id}-value");
                let text = tokens(part.weighted);
                changing(
                    ElementId::Name(format!("{id}-change").into()),
                    text,
                    move |text| {
                        div()
                            .id(ElementId::Name(id.into()))
                            .reads(text.clone())
                            .flex_none()
                            .whitespace_nowrap()
                            .text_interface()
                            .text_color(p.text)
                            .child(text)
                            .test_support()
                            .into_any_element()
                    },
                )
            };
            let name = match (by, key.as_str(), &part.title, part.others) {
                ("session", _, _, Some(1)) => "1 other session".to_owned(),
                ("session", _, _, Some(others)) => format!("{others} other sessions"),
                ("session", _, Some(title), None) => title.clone(),
                ("purpose", UNKNOWN, _, _) => "Not recorded".to_owned(),
                ("purpose", key, _, _) => purpose_name(key),
                ("account", UNKNOWN, _, _) => "Not recorded".to_owned(),
                ("account", "", _, _) => "Other providers".to_owned(),
                ("account", key, _, _) => flottille_protocol::accounts::said(key),
                ("tuning", "", _, _) => "None on".to_owned(),
                (_, "", _, _) => "Not said".to_owned(),
                _ => key.clone(),
            };
            let line = match by {
                "purpose" if key == UNKNOWN => format!(
                    "{:.0}% of the total, from before Flottille recorded what a turn was for",
                    share * 100.0
                ),
                "purpose" if part.too_short => format!(
                    "{:.0}% of the total · its prompts are too short to cache",
                    share * 100.0
                ),
                "purpose" => format!("{:.0}% of the total", share * 100.0),
                "account" if key == UNKNOWN => format!(
                    "From before Flottille recorded the account · {}",
                    cache_line(&part)
                ),
                "model" if part.alias => {
                    format!("An alias; its model is not known · {}", cache_line(&part))
                }
                _ => cache_line(&part),
            };
            let mut row = ListRow::new(ElementId::Name(id.clone().into()), name)
                .line(line)
                .trailing(amount)
                .below(div().pt(space::SM).child(meter));
            // A session's row opens it, on the machine whose usage this is.
            if by == "session" && part.others.is_none() && !key.is_empty() {
                let (shell, machine, session) = (
                    (*self.shell).clone(),
                    self.shell.machine().map(str::to_owned),
                    key.clone(),
                );
                row = row.on_click(move |_, window, cx| {
                    let (machine, session) = (machine.clone(), session.clone());
                    shell
                        .update(cx, |shell, cx| match machine {
                            Some(machine) => shell.open_elsewhere(machine, session, window, cx),
                            None => shell.open_here(session, window, cx),
                        })
                        .ok();
                });
            }
            list = list.item(ElementId::Name(format!("{id}-item").into()), placement, row);
        }
        let parts = groups.len();
        let pending = self.read.is_none();
        let empty = self.rows[at].is_empty();
        let sentence = match by {
            "day" => "Weighted tokens each day that agents worked, the newest first.",
            "model" => "Weighted tokens of each model, the most used first.",
            "purpose" => {
                "Weighted tokens of each kind of work, from what launched the agent: a session, \
                 a review, the Auto judge, a compaction or a routine."
            }
            "session" => "The sessions that cost the most, with all they launched.",
            "account" => "Weighted tokens of each account the agents ran on, the most used first.",
            _ => {
                "Weighted tokens with each set of optimisations on, to compare a period with \
                  and without one."
            }
        };
        Section::new(ElementId::Name(format!("usage-{by}").into()), title)
            .count(parts.to_string())
            .sentence(sentence)
            .child(awaiting(
                ElementId::Name(format!("usage-{by}-awaiting").into()),
                pending,
                Skeleton::new(ElementId::Name(format!("usage-{by}-skeleton").into())).h(px(120.)),
                div()
                    .flex()
                    .flex_col()
                    .child(presence_of(
                        ElementId::Name(format!("usage-{by}-empty-presence").into()),
                        empty.then(|| SharedString::from("No agent worked in this period.")),
                        move |line| {
                            div()
                                .id(ElementId::Name(format!("usage-{by}-empty").into()))
                                .reads(line.clone())
                                .text_interface()
                                .text_color(p.mute)
                                .child(line)
                                .test_support()
                                .into_any_element()
                        },
                    ))
                    .child(presence(
                        ElementId::Name(format!("usage-{by}-list-presence").into()),
                        !empty,
                        list,
                    )),
            ))
            .into_any_element()
    }

    /// The tool calls refused and failed each week, the newest first (#549's "Measured").
    fn calls(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let p = palette(cx);
        let now = cx.background_executor().now();
        let reduce = cx.reduce_motion();
        let mut weeks: Vec<(String, Week)> = self
            .stats()
            .and_then(|stats| stats["calls"].as_array())
            .into_iter()
            .flatten()
            .map(|week| {
                (
                    week["week"].as_str().unwrap_or_default().to_owned(),
                    Week {
                        refused: week["refused"].as_u64().unwrap_or_default(),
                        failed: week["failed"].as_u64().unwrap_or_default(),
                        reasons: week["reasons"]
                            .as_array()
                            .into_iter()
                            .flatten()
                            .map(|said| {
                                let reason = Reason {
                                    tool: said["tool"].as_str().unwrap_or_default().to_owned(),
                                    reason: said["reason"].as_str().map(str::to_owned),
                                    count: said["count"].as_u64().unwrap_or_default(),
                                    session: said["session"].as_str().map(str::to_owned),
                                };
                                (reason_key(&reason.tool, reason.reason.as_deref()), reason)
                            })
                            .collect(),
                    },
                )
            })
            .collect();
        weeks.reverse();
        self.weeks.sync(weeks.clone(), now, reduce);
        let drawn: Vec<_> = self
            .weeks
            .rows()
            .map(|row| (row.key.to_owned(), row.placement, row.value.clone()))
            .collect();
        // A week gone from the period, once it has folded away, leaves nothing behind: back in a
        // later period, it comes folded, its reasons unfolding anew.
        self.open_weeks
            .retain(|week| drawn.iter().any(|(drawn, ..)| drawn == week));
        self.reasons
            .retain(|week, _| drawn.iter().any(|(drawn, ..)| drawn == week));
        let mut list = ListCard::new("usage-calls-list");
        for (week, placement, counts) in drawn {
            let id = format!("usage-calls-{week}");
            let amount = {
                let id = format!("{id}-value");
                changing(
                    ElementId::Name(format!("{id}-change").into()),
                    (counts.refused + counts.failed).to_string(),
                    move |text| {
                        div()
                            .id(ElementId::Name(id.into()))
                            .reads(text.clone())
                            .flex_none()
                            .whitespace_nowrap()
                            .text_interface()
                            .text_color(p.text)
                            .child(text)
                            .test_support()
                            .into_any_element()
                    },
                )
            };
            let reasons = self.week_reasons(&week, &counts, cx);
            let row = ListRow::new(
                ElementId::Name(id.clone().into()),
                format!("Week of {week}"),
            )
            .line(format!(
                "{} refused, {} failed",
                counts.refused, counts.failed
            ))
            .trailing(amount)
            .below(div().pt(space::SM).child(reasons));
            list = list.item(ElementId::Name(format!("{id}-item").into()), placement, row);
        }
        let empty = self.weeks.is_empty();
        Section::new("usage-calls", "Refused and failed calls")
            .count(weeks.len().to_string())
            .sentence(
                "Tool calls of the agents that were refused or failed, each week, the newest \
                 first, with their most frequent reasons: the effect of a project's rule shows \
                 here. The first and the last week count only their days in the period.",
            )
            .child(awaiting(
                "usage-calls-awaiting",
                self.read.is_none(),
                Skeleton::new("usage-calls-skeleton").h(px(120.)),
                div()
                    .flex()
                    .flex_col()
                    .child(presence_of(
                        "usage-calls-empty-presence",
                        empty.then(|| {
                            SharedString::from("No call was refused or failed in this period.")
                        }),
                        move |line| {
                            div()
                                .id("usage-calls-empty")
                                .reads(line.clone())
                                .text_interface()
                                .text_color(p.mute)
                                .child(line)
                                .test_support()
                                .into_any_element()
                        },
                    ))
                    .child(presence("usage-calls-list-presence", !empty, list)),
            ))
            .into_any_element()
    }

    /// A week's most frequent reasons, folded under its row: each with its tool and its count,
    /// opening the session of its last call.
    fn week_reasons(&mut self, week: &str, counts: &Week, cx: &mut Context<Self>) -> AnyElement {
        let p = palette(cx);
        let now = cx.background_executor().now();
        let reduce = cx.reduce_motion();
        let listing = self.reasons.entry(week.to_owned()).or_default();
        listing.sync(counts.reasons.clone(), now, reduce);
        let drawn: Vec<_> = listing
            .rows()
            .map(|row| (row.key.to_owned(), row.placement, row.value.clone()))
            .collect();
        let mut list = ListCard::new(ElementId::Name(
            format!("usage-calls-{week}-reasons-list").into(),
        ));
        for (_, placement, said) in drawn {
            let id = reason_id(week, &said.tool, said.reason.as_deref());
            let amount = {
                let id = format!("{id}-value");
                changing(
                    ElementId::Name(format!("{id}-change").into()),
                    said.count.to_string(),
                    move |text| {
                        div()
                            .id(ElementId::Name(id.into()))
                            .reads(text.clone())
                            .flex_none()
                            .whitespace_nowrap()
                            .text_interface()
                            .text_color(p.text)
                            .child(text)
                            .test_support()
                            .into_any_element()
                    },
                )
            };
            let mut row = ListRow::new(
                ElementId::Name(id.clone().into()),
                said.reason
                    .clone()
                    .unwrap_or_else(|| "No reason recorded".to_owned()),
            )
            .line(format!("Tool: {}", said.tool))
            .trailing(amount);
            // The row opens the session of one of its calls, on the machine whose usage this is.
            if let Some(session) = said.session {
                let (shell, machine) = (
                    (*self.shell).clone(),
                    self.shell.machine().map(str::to_owned),
                );
                row = row.on_click(move |_, window, cx| {
                    let (machine, session) = (machine.clone(), session.clone());
                    shell
                        .update(cx, |shell, cx| match machine {
                            Some(machine) => shell.open_elsewhere(machine, session, window, cx),
                            None => shell.open_here(session, window, cx),
                        })
                        .ok();
                });
            }
            list = list.item(ElementId::Name(format!("{id}-item").into()), placement, row);
        }
        let count = counts.reasons.len();
        let this = cx.entity().downgrade();
        let week = week.to_owned();
        Disclosure::new(
            ElementId::Name(format!("usage-calls-{week}-reasons").into()),
            "Most frequent reasons",
            self.open_weeks.contains(&week),
        )
        .summary(match count {
            1 => "1 reason".to_owned(),
            n => format!("{n} reasons"),
        })
        .body(list)
        .on_toggle(move |open, _, cx| {
            let week = week.clone();
            this.update(cx, |this, cx| {
                match open {
                    true => this.open_weeks.insert(week),
                    false => this.open_weeks.remove(&week),
                };
                cx.notify();
            })
            .ok();
        })
        .into_any_element()
    }

    /// The weekly trend (#1770): each week of the period with turns, the newest first, its cost
    /// per merged task with the curve of it, its cache share, its failure share and its refused
    /// calls, each with its change from the week before; a week whose tuning changed is marked.
    fn trend(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let p = palette(cx);
        let now = cx.background_executor().now();
        let reduce = cx.reduce_motion();
        let said: Vec<&Value> = self
            .stats()
            .and_then(|stats| stats["weeks"].as_array())
            .into_iter()
            .flatten()
            .filter(|week| {
                week["weighted"]
                    .as_f64()
                    .is_some_and(|weighted| weighted > 0.0)
            })
            .collect();
        // The curve, the oldest first, of the weeks that have a cost per merged task.
        let costs: Vec<(String, f64)> = said
            .iter()
            .filter_map(|week| {
                Some((
                    week["week"].as_str()?.to_owned(),
                    week["cost_per_merged_task"].as_f64()?,
                ))
            })
            .collect();
        let mut weeks: Vec<(String, Trend)> = said
            .iter()
            .map(|week| {
                let change = &week["change"];
                (
                    week["week"].as_str().unwrap_or_default().to_owned(),
                    Trend {
                        cost: week["cost_per_merged_task"].as_f64(),
                        cache: week["cache_read_share"].as_f64(),
                        failed: week["failed_share"].as_f64(),
                        refused: week["refused"].as_u64().unwrap_or_default(),
                        tuning_changed: week["tuning_changed"] == true,
                        change: change.is_object().then(|| Change {
                            cost: change["cost_per_merged_task"].as_f64(),
                            cache: change["cache_read_share"].as_f64(),
                            failed: change["failed_share"].as_f64(),
                            refused: change["refused"].as_i64(),
                        }),
                    },
                )
            })
            .collect();
        weeks.reverse();
        let count = weeks.len();
        self.trend.sync(weeks, now, reduce);
        let drawn: Vec<_> = self
            .trend
            .rows()
            .map(|row| (row.key.to_owned(), row.placement, row.value.clone()))
            .collect();
        let mut list = ListCard::new("usage-weeks-list");
        for (week, placement, trend) in drawn {
            let id = format!("usage-weeks-{week}");
            let cost = match trend.cost {
                Some(cost) => tokens(cost),
                None => "No task merged".to_owned(),
            };
            let mut row = ListRow::new(
                ElementId::Name(id.clone().into()),
                format!("Week of {week}"),
            )
            .line(trend_line(&trend))
            .trailing(amount(&format!("{id}-value"), cost, p.text));
            if trend.tuning_changed {
                row = row.tag("tuning changed");
            }
            list = list.item(ElementId::Name(format!("{id}-item").into()), placement, row);
        }
        let empty = self.trend.is_empty();
        // The curve drawn last stays while it folds away, when the period has no curve to draw.
        let curve = (costs.len() > 1).then(|| {
            let (labels, values): (Vec<String>, Vec<f64>) = costs.into_iter().unzip();
            ChartData::new(labels, [Series::new("Cost per merged task", values)])
                .unit("weighted tokens")
        });
        if let Some(curve) = &curve {
            self.curve = Some(curve.clone());
        }
        let drawn_curve = self.curve.clone();
        Section::new("usage-weeks", "Weekly trend")
            .count(count.to_string())
            .sentence(
                "Each week of the period, the newest first: its cost per merged task, the part of \
                 the cost that was cache reads, the part of finished tasks that failed and the \
                 calls refused, each with its change from the week before. A week whose tuning \
                 changed is marked.",
            )
            .child(awaiting(
                "usage-weeks-awaiting",
                self.read.is_none(),
                Skeleton::new("usage-weeks-skeleton").h(px(160.)),
                // The space under the chart is the chart's own, and folds away with it: what
                // follows is then at the top.
                div()
                    .flex()
                    .flex_col()
                    .child(presence_of(
                        "usage-weeks-chart-presence",
                        curve.map(|curve| SharedString::from(curve.text())),
                        move |_| {
                            div()
                                .pb(space::MD)
                                .children(
                                    drawn_curve
                                        .map(|curve| Chart::line("usage-weeks-chart", curve)),
                                )
                                .into_any_element()
                        },
                    ))
                    .child(presence_of(
                        "usage-weeks-empty-presence",
                        empty.then(|| SharedString::from("No agent worked in this period.")),
                        move |line| muted("usage-weeks-empty", line, p.mute),
                    ))
                    .child(presence("usage-weeks-list-presence", !empty, list)),
            ))
            .into_any_element()
    }

    /// Where the tokens go (#1770): the weighted tokens of the period by what filled the agents'
    /// context, the largest first, the turns recorded before last.
    fn where_tokens_go(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let p = palette(cx);
        let now = cx.background_executor().now();
        let reduce = cx.reduce_motion();
        let total = self
            .stats()
            .and_then(|stats| stats["total"]["weighted"].as_f64())
            .unwrap_or_default();
        let parts = self
            .stats()
            .map(|stats| filled_parts(&stats["filled"]))
            .unwrap_or_default();
        let count = parts.len();
        self.filled.sync(parts, now, reduce);
        let drawn: Vec<_> = self
            .filled
            .rows()
            .map(|row| (row.key.to_owned(), row.placement, *row.value))
            .collect();
        let mut list = ListCard::new("usage-filled-list");
        for (key, placement, weighted) in drawn {
            let id = format!("usage-filled-{key}");
            let share = if total > 0.0 { weighted / total } else { 0.0 };
            let line = match key.as_str() {
                UNKNOWN => format!(
                    "{:.0}% of the total, from before Flottille recorded what filled a context",
                    share * 100.0
                ),
                _ => format!("{:.0}% of the total", share * 100.0),
            };
            let row = ListRow::new(ElementId::Name(id.clone().into()), filled_name(&key))
                .line(line)
                .trailing(amount(&format!("{id}-value"), tokens(weighted), p.text))
                .below(div().pt(space::SM).child(meter(&id, share)));
            list = list.item(ElementId::Name(format!("{id}-item").into()), placement, row);
        }
        let empty = self.filled.is_empty();
        Section::new("usage-filled", "Where the tokens go")
            .count(count.to_string())
            .sentence(
                "Weighted tokens by what filled the agents' context: what they were told (their \
                 instructions, their tools and the prompts), the files they read, the outputs \
                 of their tools and commands, their own reasoning and replies, compactions, and \
                 the digest of the memory a session starts with. Estimated from what each \
                 turn's context held, 4 characters a token.",
            )
            .child(awaiting(
                "usage-filled-awaiting",
                self.read.is_none(),
                Skeleton::new("usage-filled-skeleton").h(px(120.)),
                div()
                    .flex()
                    .flex_col()
                    .child(presence_of(
                        "usage-filled-empty-presence",
                        empty.then(|| SharedString::from("No agent worked in this period.")),
                        move |line| muted("usage-filled-empty", line, p.mute),
                    ))
                    .child(presence("usage-filled-list-presence", !empty, list)),
            ))
            .into_any_element()
    }

    /// The costliest tasks of the period (#1770), the costliest first, each with what explains
    /// its cost and where its tokens went, opening the session that cost it the most.
    fn costliest(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let p = palette(cx);
        let now = cx.background_executor().now();
        let reduce = cx.reduce_motion();
        let tasks: Vec<(String, Costly)> = self
            .stats()
            .and_then(|stats| stats["costliest"].as_array())
            .into_iter()
            .flatten()
            .map(|task| {
                let costly = Costly {
                    project: task["project"].as_str().unwrap_or_default().to_owned(),
                    workspace: task["workspace"].as_str().unwrap_or_default().to_owned(),
                    weighted: task["weighted"].as_f64().unwrap_or_default(),
                    outcome: task["outcome"].as_str().unwrap_or_default().to_owned(),
                    turns: task["turns"].as_u64().unwrap_or_default(),
                    refused: task["refused"].as_u64().unwrap_or_default(),
                    compactions: task["compactions"].as_u64().unwrap_or_default(),
                    tool_output_share: task["tool_output_share"].as_f64(),
                    filled: filled_line(&task["filled"]),
                    session: task["session"].as_str().map(str::to_owned),
                };
                (format!("{}-{}", costly.project, costly.workspace), costly)
            })
            .collect();
        let count = tasks.len();
        self.costly.sync(tasks, now, reduce);
        let drawn: Vec<_> = self
            .costly
            .rows()
            .map(|row| (row.key.to_owned(), row.placement, row.value.clone()))
            .collect();
        let mut list = ListCard::new("usage-tasks-list");
        for (key, placement, task) in drawn {
            let id = format!("usage-tasks-{key}");
            let mut row = ListRow::new(ElementId::Name(id.clone().into()), task.workspace.clone())
                .line(task_line(&task))
                .trailing(amount(
                    &format!("{id}-value"),
                    tokens(task.weighted),
                    p.text,
                ))
                .below(div().pt(space::XS).child(muted(
                    &format!("{id}-filled"),
                    task.filled.into(),
                    p.mute,
                )));
            // The row opens the session that cost the task the most, on the machine whose usage
            // this is.
            if let Some(session) = task.session {
                let (shell, machine) = (
                    (*self.shell).clone(),
                    self.shell.machine().map(str::to_owned),
                );
                row = row.on_click(move |_, window, cx| {
                    let (machine, session) = (machine.clone(), session.clone());
                    shell
                        .update(cx, |shell, cx| match machine {
                            Some(machine) => shell.open_elsewhere(machine, session, window, cx),
                            None => shell.open_here(session, window, cx),
                        })
                        .ok();
                });
            }
            list = list.item(ElementId::Name(format!("{id}-item").into()), placement, row);
        }
        let empty = self.costly.is_empty();
        Section::new("usage-tasks", "Costliest tasks")
            .count(count.to_string())
            .sentence(
                "The ten tasks that cost the most in the period, with what explains it: their \
                 turns, the calls refused, the compactions, the part of their tokens that tool \
                 outputs and files filled, and how they ended. Each opens the session that cost \
                 it the most.",
            )
            .child(awaiting(
                "usage-tasks-awaiting",
                self.read.is_none(),
                Skeleton::new("usage-tasks-skeleton").h(px(120.)),
                div()
                    .flex()
                    .flex_col()
                    .child(presence_of(
                        "usage-tasks-empty-presence",
                        empty.then(|| SharedString::from("No task was worked on in this period.")),
                        move |line| muted("usage-tasks-empty", line, p.mute),
                    ))
                    .child(presence("usage-tasks-list-presence", !empty, list)),
            ))
            .into_any_element()
    }

    fn period(&self, cx: &mut Context<Self>) -> AnyElement {
        let this = cx.entity().downgrade();
        let segmented = Segmented::new("usage-period", "Period", PERIODS, self.period).on_choose(
            move |at, _, cx| {
                this.update(cx, |this, cx| this.choose_period(at, cx)).ok();
            },
        );
        let projects: Vec<String> = self
            .shell
            .upgrade()
            .map(|shell| shell.read(cx).projects_on(self.shell.machine()))
            .unwrap_or_default();
        let mut options = vec![SelectOption::new("all", "Every project")];
        options.extend(projects.iter().map(|name| {
            SelectOption::new(SharedString::from(name.clone()), name.clone())
                .picture(choice_picture::project(name))
        }));
        let chosen = self
            .project
            .as_ref()
            .and_then(|chosen| projects.iter().position(|name| name == chosen))
            .map_or(0, |at| at + 1);
        let this = cx.entity().downgrade();
        let select = Select::new("usage-project", options, chosen).on_choose(move |at, _, cx| {
            let project = at.checked_sub(1).and_then(|at| projects.get(at).cloned());
            this.update(cx, |this, cx| this.choose_project(project, cx))
                .ok();
        });
        let again = Button::secondary("usage-again", "Check again")
            .on_click(cx.listener(|this, _, _, cx| this.check_again(cx)));
        Section::new("usage-period-section", "Show")
            .action(again)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(space::MD)
                    .child(segmented)
                    .child(Field::new("usage-project-field", "Project", select)),
            )
            .into_any_element()
    }
}

/// A number at the end of a row, fading back in when it changes.
fn amount(id: &str, text: String, ink: gpui_kit::Hsla) -> AnyElement {
    let id = id.to_owned();
    changing(
        ElementId::Name(format!("{id}-change").into()),
        text,
        move |text| {
            div()
                .id(ElementId::Name(id.into()))
                .reads(text.clone())
                .flex_none()
                .whitespace_nowrap()
                .text_interface()
                .text_color(ink)
                .child(text)
                .test_support()
                .into_any_element()
        },
    )
    .into_any_element()
}

/// A share as a meter, growing in as it is drawn and again when it changes.
pub(crate) fn meter(id: &str, share: f64) -> AnyElement {
    let id = id.to_owned();
    changing(
        ElementId::Name(format!("{id}-meter-change").into()),
        format!("{share:.4}"),
        move |reading| {
            Progress::new(
                ElementId::Name(format!("{id}-meter-{reading}").into()),
                share as f32,
            )
            .into_any_element()
        },
    )
    .into_any_element()
}

/// A line of muted text.
fn muted(id: &str, line: SharedString, ink: gpui_kit::Hsla) -> AnyElement {
    div()
        .id(ElementId::Name(id.to_owned().into()))
        .reads(line.clone())
        .text_detail()
        .text_color(ink)
        .child(line)
        .test_support()
        .into_any_element()
}

/// A part of what filled the context as the tab names it.
fn filled_name(key: &str) -> &'static str {
    FILLED
        .iter()
        .find(|(said, _)| *said == key)
        .map_or("Not said", |(_, name)| name)
}

/// The parts of what filled the context the daemon said, those that cost something, the largest
/// first, the turns recorded before last.
fn filled_parts(filled: &Value) -> Vec<(String, f64)> {
    let mut parts: Vec<(String, f64)> = FILLED
        .iter()
        .map(|(key, _)| ((*key).to_owned(), filled[*key].as_f64().unwrap_or_default()))
        .filter(|(_, weighted)| *weighted > 0.0)
        .collect();
    parts.sort_by(|a, b| {
        (a.0 == UNKNOWN)
            .cmp(&(b.0 == UNKNOWN))
            .then(b.1.total_cmp(&a.1))
    });
    parts
}

/// What filled a task's context, in a line: each part with its share of the task's cost.
fn filled_line(filled: &Value) -> String {
    let parts = filled_parts(filled);
    let total: f64 = parts.iter().map(|(_, weighted)| weighted).sum();
    if total <= 0.0 {
        return "No tokens".to_owned();
    }
    parts
        .iter()
        .map(|(key, weighted)| format!("{} {:.0}%", filled_name(key), weighted / total * 100.0))
        .collect::<Vec<_>>()
        .join(" · ")
}

/// A ratio's change, signed, in percent (`+12%`, `−50%`).
fn signed_percent(change: f64) -> String {
    signed(change * 100.0, "%")
}

/// A number rounded with its sign: a minus sign below zero, a plus above, none at zero.
fn signed(value: f64, unit: &str) -> String {
    let rounded = value.round();
    match rounded {
        r if r > 0.0 => format!("+{r:.0}{unit}"),
        r if r < 0.0 => format!("\u{2212}{:.0}{unit}", -r),
        _ => format!("0{unit}"),
    }
}

/// What a week of the trend says beside its cost: the change of the cost, the cache share, the
/// failure share and the refused calls, each with its change from the week before.
fn trend_line(trend: &Trend) -> String {
    let change = trend.change.as_ref();
    let points = |difference: Option<f64>| {
        difference.map_or(String::new(), |difference| {
            format!(" ({})", signed(difference * 100.0, " pts"))
        })
    };
    let mut parts = Vec::new();
    if let Some(cost) = change.and_then(|change| change.cost) {
        parts.push(format!("Cost {}", signed_percent(cost)));
    }
    if let Some(cache) = trend.cache {
        parts.push(format!(
            "Cache reads {:.0}% of the cost{}",
            cache * 100.0,
            points(change.and_then(|change| change.cache))
        ));
    }
    parts.push(match trend.failed {
        Some(failed) => format!(
            "{:.0}% of tasks failed{}",
            failed * 100.0,
            points(change.and_then(|change| change.failed))
        ),
        None => "No task finished".to_owned(),
    });
    let refused = match trend.refused {
        1 => "1 refused call".to_owned(),
        n => format!("{n} refused calls"),
    };
    parts.push(match change.and_then(|change| change.refused) {
        Some(more) => format!("{refused} ({})", signed(more as f64, "")),
        None => refused,
    });
    parts.join(" · ")
}

/// What explains a costly task's cost: its project, how it ended, its turns, its refused calls,
/// its compactions and the part of it tool outputs filled.
fn task_line(task: &Costly) -> String {
    let counted = |count: u64, one: &str, many: &str| match count {
        1 => format!("1 {one}"),
        n => format!("{n} {many}"),
    };
    let outcome = match task.outcome.as_str() {
        "merged" => "Merged",
        "failed" => "Failed",
        "in_progress" => "In progress",
        _ => "No known outcome",
    };
    let mut parts = vec![
        task.project.clone(),
        outcome.to_owned(),
        counted(task.turns, "turn", "turns"),
        counted(task.refused, "refused call", "refused calls"),
        counted(task.compactions, "compaction", "compactions"),
    ];
    if let Some(share) = task.tool_output_share {
        parts.push(format!("{:.0}% tool outputs", share * 100.0));
    }
    parts.join(" · ")
}

/// A purpose as the tab names it: the daemon's word (`docs/usage.md`), capitalised.
fn purpose_name(key: &str) -> String {
    let mut chars = key.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().chain(chars).collect(),
        None => "Not said".to_owned(),
    }
}

/// What the tab says under the cost of a review: how many, their agents and efforts, and the
/// share of a merged task one costs.
fn review_line(reviews: &Value) -> String {
    let count = reviews["count"].as_u64().unwrap_or_default();
    if count == 0 {
        return "No review in this period.".to_owned();
    }
    let agents = reviews["agents_per_review"].as_f64().unwrap_or_default();
    let agents = match agents.fract() == 0.0 {
        true => format!("{agents:.0}"),
        false => format!("{agents:.1}"),
    };
    let efforts: Vec<&str> = reviews["efforts"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .collect();
    let mut line = format!(
        "{count} review{}, {agents} agent{} each",
        if count == 1 { "" } else { "s" },
        if agents == "1" { "" } else { "s" },
    );
    if !efforts.is_empty() {
        line.push_str(&format!(", at {}", efforts.join(", ")));
    }
    if let Some(share) = reviews["share_of_task"].as_f64() {
        line.push_str(&format!(": {:.0}% of a merged task", share * 100.0));
    }
    line
}

/// A count of weighted tokens, rounded, its thousands apart.
pub fn tokens(weighted: f64) -> String {
    crate::settings::grouped(weighted.max(0.0).round() as usize)
}

/// What the cache did for a part: that its prompts were all too short to cache, rather than a 0 %
/// that reads as a fault (`docs/usage.md`, "The small model and the cache"), else its shares.
fn cache_line(part: &Part) -> String {
    match part.too_short {
        true => "No cache reads: its prompts are too short to cache".to_owned(),
        false => share_line(part.cache_hit, part.cache_read_share),
    }
}

/// What the cache did, named for what each share is: the context read from it, and the part of
/// the cost its reads were.
fn share_line(hit: Option<f64>, share: Option<f64>) -> String {
    let cost = share.map(|share| format!("Cache reads: {:.0}% of the cost", share * 100.0));
    match (hit, cost) {
        (Some(hit), Some(cost)) => {
            format!(
                "Read from the cache: {:.0}% of the context · {cost}",
                hit * 100.0
            )
        }
        (None, Some(cost)) => cost,
        _ => "No tokens".to_owned(),
    }
}

impl Render for UsageSection {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = palette(cx);
        let mut blocks = vec![
            self.period(cx),
            self.summary(cx),
            self.trend(cx),
            self.where_tokens_go(cx),
            self.costliest(cx),
        ];
        for at in 0..SPLITS.len() {
            blocks.push(self.split(at, cx));
        }
        blocks.push(self.calls(cx));
        div()
            .id("usage")
            .flex()
            .flex_col()
            .gap(space::XXL)
            .text_color(p.text)
            .children(blocks.into_iter().enumerate().map(|(n, block)| {
                enter(ElementId::Name(format!("enter-usage-{n}").into()), n, block)
            }))
            .test_support()
    }
}
