//! Settings, Usage (#547, `docs/usage.md`): what the agents of this machine used over a period,
//! in weighted tokens, and the cost per merged task. The period (7, 30 or 90 days) and the
//! project (all or one) are chosen at the top; the cost per merged task with its counts, then the
//! weighted tokens by day, by model and by tuning, each a row with a meter and the share that
//! was cache reads. The window computes nothing: each number is the daemon's (`usage.stats`),
//! read, in one call, when the tab is first shown, when the period or the project changes, and
//! on Check again.
//!
//! What moves: the sections enter staggered; each part waits for its read behind its skeleton
//! (`awaiting`); the period's highlight slides (`Segmented`); the rows of a split unfold, fold
//! away and slide as the period changes (`Listing`); a number or a meter whose reading changed
//! fades back in (`changing`); the line about projects with no forge unfolds and folds away
//! (`presence_of`); the buttons and the select are the kit's (their hover and press fade).

use gpui_design_system::{
    Button, Field, ListCard, ListRow, Listing, Progress, Section, Segmented, Select, SelectOption,
    Skeleton, awaiting, changing, enter, palette, presence, presence_of, space,
};
use gpui_kit::{
    AnyElement, Context, ElementId, InteractiveElement, IntoElement, ParentElement, Render,
    SharedString, StatefulInteractiveElement as _, Styled, TestSupportExt as _, Window, div, px,
};
use serde_json::{Value, json};

use crate::actions::Command;
use crate::commands::ShellOf;

/// The periods offered, in days, and their words.
pub const PERIODS: [(&str, &str); 3] = [("7", "7 days"), ("30", "30 days"), ("90", "90 days")];

/// The splits the tab shows, in order; the first is the call's own, the others come `also`.
pub const SPLITS: [(&str, &str); 3] = [
    ("day", "By day"),
    ("model", "By model"),
    ("tuning", "By tuning"),
];

/// Said once under the cost per merged task: a task is counted by its turns in the period.
const PERIOD_NOTE: &str = "Turns in the period only.";

const DAY: u64 = 24 * 3_600_000;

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
}

/// One part of a split, as the daemon said it.
#[derive(Clone, Debug, PartialEq)]
struct Part {
    weighted: f64,
    cache_read_share: Option<f64>,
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
    rows: [Listing<Part>; 3],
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
        }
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
        let Then::Stats { reading } = then;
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
                        .text_size(px(13.))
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
                        .aria_label(text.clone())
                        .flex_none()
                        .whitespace_nowrap()
                        .text_size(px(13.))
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
                ListRow::new("usage-summary-weighted", "Weighted tokens")
                    .line(share_line(total["cache_read_share"].as_f64()))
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
                            .aria_label(PERIOD_NOTE)
                            .text_size(px(12.5))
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
                                    .aria_label(line.clone())
                                    .text_size(px(12.5))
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
                (
                    group["key"].as_str().unwrap_or_default().to_owned(),
                    Part {
                        weighted: group["weighted"].as_f64().unwrap_or_default(),
                        cache_read_share: group["cache_read_share"].as_f64(),
                    },
                )
            })
            .collect();
        // The newest day first; a model or a tuning by what it used.
        match by {
            "day" => groups.reverse(),
            _ => groups.sort_by(|a, b| b.1.weighted.total_cmp(&a.1.weighted)),
        }
        let most = groups
            .iter()
            .map(|(_, part)| part.weighted)
            .fold(0.0, f64::max);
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
                            .aria_label(text.clone())
                            .flex_none()
                            .whitespace_nowrap()
                            .text_size(px(13.))
                            .text_color(p.text)
                            .child(text)
                            .test_support()
                            .into_any_element()
                    },
                )
            };
            let name = match (by, key.as_str()) {
                ("tuning", "") => "None on".to_owned(),
                (_, "") => "Not said".to_owned(),
                _ => key.clone(),
            };
            let row = ListRow::new(ElementId::Name(id.clone().into()), name)
                .line(share_line(part.cache_read_share))
                .trailing(amount)
                .below(div().pt(space::SM).child(meter));
            list = list.item(ElementId::Name(format!("{id}-item").into()), placement, row);
        }
        let parts = groups.len();
        let pending = self.read.is_none();
        let empty = self.rows[at].is_empty();
        let sentence = match by {
            "day" => "Weighted tokens each day that agents worked, the newest first.",
            "model" => "Weighted tokens of each model, the most used first.",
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
                                .aria_label(line.clone())
                                .text_size(px(13.))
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
        options.extend(
            projects
                .iter()
                .map(|name| SelectOption::new(SharedString::from(name.clone()), name.clone())),
        );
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

/// A count of weighted tokens, rounded, its thousands apart.
pub fn tokens(weighted: f64) -> String {
    crate::settings::grouped(weighted.max(0.0).round() as usize)
}

fn share_line(share: Option<f64>) -> String {
    match share {
        Some(share) => format!("Cache reads {:.0}%", share * 100.0),
        None => "No tokens".to_owned(),
    }
}

impl Render for UsageSection {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = palette(cx);
        let mut blocks = vec![self.period(cx), self.summary(cx)];
        for at in 0..SPLITS.len() {
            blocks.push(self.split(at, cx));
        }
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
