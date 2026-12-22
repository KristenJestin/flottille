//! What was done between two days (`docs/done.md`, "In the window"): the tab Done of a project's
//! page, and the dialog of a bot's "⋯", of the projects of its scope. A period (7, 14 or 30 days,
//! or two dates), a person, the lines by day or by ticket, and Copy as Markdown. The window
//! computes nothing: the totals, the lines, the names and the Markdown are the daemon's
//! (`done.show`), read when it is first shown, when one of these changes, and on Read again.
//!
//! What moves: the sections enter one after the other; the first read waits behind its skeleton;
//! the highlights of the period and of the grouping slide; the date fields, what could not be read
//! and the line of a period with nothing unfold and fold away; the totals fade as they change; a
//! line unfolds when it comes, folds away when it leaves and slides when it moves, its group too;
//! the buttons, the select and the rows are the kit's (their hover and press fade).

use std::collections::{HashMap, HashSet};

use gpui_design_system::{
    Button, EmptyLine, Field, Group, Grouped, Icon, Item, ListRow, Placement, Section, Segmented,
    Select, SelectOption, Skeleton, Toast, awaiting, changing, enter, palette, presence,
    presence_of, space, toast,
};
use gpui_kit::base::input::{Input, InputEvent, InputState};
use gpui_kit::{
    AnyElement, App, ClipboardItem, Context, ElementId, Entity, InteractiveElement, IntoElement,
    ParentElement, Render, SharedString, StatefulInteractiveElement as _, Styled, Subscription,
    TestSupportExt as _, Window, div, px,
};
use serde_json::{Value, json};

use crate::a11y::Told as _;
use crate::actions::Command;
use crate::commands::{ShellOf, boxed, line_field, perform_later, problem_line};

/// The periods offered: the days of each, none for two dates typed.
pub const PERIODS: [(&str, &str); 4] = [
    ("7", "7 days"),
    ("14", "14 days"),
    ("30", "30 days"),
    ("dates", "Dates"),
];

/// How the lines are put together.
pub const GROUPINGS: [(&str, &str); 2] = [("day", "By day"), ("ticket", "By ticket")];

/// The entry of a bot's menu that opens its dialog.
pub const ENTRY: &str = "What was done";

const DAY: u64 = 24 * 3_600_000;

/// Whose work is shown.
#[derive(Clone, Debug, PartialEq)]
pub enum Of {
    Project(String),
    /// A bot's id, and its machine when it is not the one in front: its scope is known there.
    Bot {
        id: String,
        machine: Option<String>,
    },
}

/// What the daemon's answer leads to: the view of `of`, for its reading `asked`.
#[derive(Clone, Debug, PartialEq)]
pub struct Then {
    pub of: Of,
    asked: u64,
}

/// A line, as the daemon says it.
#[derive(Clone, Debug, PartialEq)]
struct Line {
    kind: String,
    day: String,
    who: Option<String>,
    by: Option<String>,
    what: String,
    detail: Option<String>,
    ticket: Option<String>,
    url: Option<String>,
    project: String,
    repository: Option<String>,
    seconds: Option<u64>,
    agent: Option<String>,
    machine: Option<String>,
}

/// A person seen in the period: what names them back, and their name.
type Person = (String, String);

/// A group as drawn: its key, how many lines it holds, and its rows.
type GroupRows = (String, usize, Vec<(String, Placement, Line)>);

/// What a kind of line is called.
fn kind_said(kind: &str) -> &'static str {
    match kind {
        "pull" => "Pull request merged",
        "ticket_closed" => "Ticket closed",
        "ticket_moved" => "Ticket moved",
        "time" => "Time logged",
        "commit" => "Commit",
        "session" => "Session reported",
        "task" => "Task done",
        "decision" => "Decision",
        _ => "Done",
    }
}

/// A day as the window writes one: `14 Dec 2026` for `2026-12-14`.
fn date_said(day: &str) -> String {
    const MONTHS: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    let mut parts = day.split('-').map(|part| part.parse::<usize>().ok());
    match (parts.next(), parts.next(), parts.next()) {
        (Some(Some(year)), Some(Some(month)), Some(Some(day))) if (1..=12).contains(&month) => {
            format!("{day} {} {year}", MONTHS[month - 1])
        }
        _ => day.to_owned(),
    }
}

/// A span as the user reads it: `1h30`, `2h`, `45m`.
fn span(seconds: u64) -> String {
    let minutes = seconds / 60;
    match (minutes / 60, minutes % 60) {
        (0, 0) if seconds > 0 => "<1m".into(),
        (0, m) => format!("{m}m"),
        (h, 0) => format!("{h}h"),
        (h, m) => format!("{h}h{m:02}"),
    }
}

impl Line {
    fn of(value: &Value) -> Line {
        let text = |key: &str| value[key].as_str().map(str::to_owned);
        let name = |key: &str| value[key]["name"].as_str().map(str::to_owned);
        Line {
            kind: text("kind").unwrap_or_default(),
            day: text("day").unwrap_or_default(),
            who: name("who"),
            by: name("by"),
            what: text("what").unwrap_or_default(),
            detail: text("detail"),
            ticket: text("ticket"),
            url: text("url"),
            project: text("project").unwrap_or_default(),
            repository: text("repository"),
            seconds: value["seconds"].as_u64(),
            agent: text("agent"),
            machine: text("machine"),
        }
    }

    /// Its title: a ticket's own line says its key with it.
    fn title(&self) -> String {
        match (&self.ticket, self.kind.as_str()) {
            (Some(ticket), "ticket_closed" | "ticket_moved" | "time") => {
                format!("{ticket} {}", self.what)
            }
            _ => self.what.clone(),
        }
    }

    /// What it is, whose and where, in one line.
    fn facts(&self, by_ticket: bool, several: bool) -> String {
        let mut facts = vec![kind_said(&self.kind).to_owned()];
        if by_ticket {
            facts.insert(0, date_said(&self.day));
        }
        facts.extend(self.seconds.map(span));
        match (&self.who, self.kind.as_str()) {
            (Some(who), _) => facts.push(who.clone()),
            (None, "pull" | "ticket_closed" | "ticket_moved" | "time") => {
                facts.push("no one is named".to_owned());
            }
            _ => {}
        }
        if let Some(by) = self.by.as_ref().filter(|by| Some(*by) != self.who.as_ref()) {
            facts.push(format!("merged by {by}"));
        }
        if !by_ticket
            && !matches!(
                self.kind.as_str(),
                "ticket_closed" | "ticket_moved" | "time"
            )
        {
            facts.extend(self.ticket.clone());
        }
        if several && !self.project.is_empty() {
            facts.push(self.project.clone());
        }
        facts.extend(self.repository.clone().filter(|path| path != "."));
        if let Some(machine) = &self.machine {
            facts.push(format!("on {machine}"));
        }
        facts.join(" · ")
    }
}

struct Typed {
    from: Entity<InputState>,
    to: Entity<InputState>,
    _subscriptions: Vec<Subscription>,
}

pub struct DoneTab {
    shell: ShellOf,
    of: Of,
    started: bool,
    asked: u64,
    reading: bool,
    read: Option<Result<Value, String>>,
    /// An index of [`PERIODS`].
    period: usize,
    /// The person chosen, kept with its name while a period does not hold them.
    person: Option<Person>,
    by_ticket: bool,
    typed: Option<Typed>,
    rows: Grouped<String, Line>,
    /// The name of each group.
    names: HashMap<String, String>,
    folded: HashSet<String>,
}

impl DoneTab {
    pub fn new(shell: ShellOf, of: Of) -> Self {
        Self {
            shell,
            of,
            started: false,
            asked: 0,
            reading: false,
            read: None,
            period: 0,
            person: None,
            by_ticket: false,
            typed: None,
            rows: Grouped::new("done-groups"),
            names: HashMap::new(),
            folded: HashSet::new(),
        }
    }

    /// Whose work it shows.
    pub fn of(&self) -> &Of {
        &self.of
    }

    /// The last answer.
    pub fn answer(&self) -> Option<&Value> {
        self.read.as_ref().and_then(|read| read.as_ref().ok())
    }

    /// Reads it the first time it is shown.
    fn ensure(&mut self, cx: &mut Context<Self>) {
        if !self.started {
            self.started = true;
            let this = cx.entity().downgrade();
            cx.defer(move |cx| {
                this.update(cx, |tab, cx| tab.read(cx)).ok();
            });
        }
    }

    fn make_typed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.typed.is_some() {
            return;
        }
        let from = line_field("2026-12-14", window, cx);
        let to = line_field("2026-12-20", window, cx);
        let subscriptions = [&from, &to]
            .into_iter()
            .map(|field| {
                cx.subscribe(field, |this: &mut Self, _, event, cx| {
                    if matches!(event, InputEvent::Change) && this.dates_typed(cx) {
                        this.read(cx);
                    }
                })
            })
            .collect();
        self.typed = Some(Typed {
            from,
            to,
            _subscriptions: subscriptions,
        });
    }

    /// The two dates typed, each left out while it is empty.
    fn dates(&self, cx: &App) -> (Option<String>, Option<String>) {
        let text = |field: &Entity<InputState>| {
            let text = field.read(cx).value().trim().to_owned();
            (!text.is_empty()).then_some(text)
        };
        match &self.typed {
            Some(typed) => (text(&typed.from), text(&typed.to)),
            None => (None, None),
        }
    }

    /// Whether what is typed is worth asking: a date half typed is not refused at each letter.
    fn dates_typed(&self, cx: &App) -> bool {
        let whole = |date: &Option<String>| date.as_ref().is_none_or(|date| date.len() == 10);
        let (from, to) = self.dates(cx);
        PERIODS[self.period].0 == "dates" && whole(&from) && whole(&to)
    }

    /// Asks the daemon for the period and the person chosen.
    pub fn read(&mut self, cx: &mut Context<Self>) {
        self.asked += 1;
        self.reading = true;
        let (from, to) = match PERIODS[self.period].0.parse::<u64>() {
            Ok(days) => {
                let first = crate::shell::now_ms().saturating_sub((days - 1) * DAY);
                (Some(crate::memory::tab::day_of(first).0), None)
            }
            Err(_) => self.dates(cx),
        };
        let mut params = json!({"from": from, "to": to, "by_ticket": self.by_ticket,
            "by": self.person.as_ref().map(|(id, _)| id)});
        match &self.of {
            Of::Project(project) => params["project"] = json!(project),
            Of::Bot { id, .. } => params["bot"] = json!(id),
        }
        let method = "done.show".to_owned();
        let then = crate::extensions::Then::Done(Then {
            of: self.of.clone(),
            asked: self.asked,
        });
        let command = match &self.of {
            Of::Bot {
                machine: Some(machine),
                ..
            } => Command::Signed {
                machine: Some(machine.clone()),
                method,
                params,
                then,
            },
            _ => Command::Ask {
                method,
                params,
                then,
            },
        };
        perform_later(&self.shell, command, cx);
        cx.notify();
    }

    /// The daemon's answer: one to an older reading is late.
    pub fn answered(&mut self, then: Then, answer: Result<Value, String>, cx: &mut Context<Self>) {
        if then.asked != self.asked {
            return;
        }
        self.reading = false;
        self.read = Some(answer);
        cx.notify();
    }

    pub fn choose_period(&mut self, period: usize, cx: &mut Context<Self>) {
        if period == self.period || period >= PERIODS.len() {
            return;
        }
        self.period = period;
        cx.notify();
        // Two dates are asked once they are typed.
        if PERIODS[period].0 != "dates" || self.dates(cx) != (None, None) && self.dates_typed(cx) {
            self.read(cx);
        }
    }

    fn people(&self) -> Vec<Person> {
        let mut people: Vec<Person> = self
            .answer()
            .and_then(|answer| answer["people"].as_array())
            .into_iter()
            .flatten()
            .filter_map(|person| {
                Some((
                    person["id"].as_str()?.to_owned(),
                    person["name"].as_str()?.to_owned(),
                ))
            })
            .collect();
        people.sort_by_key(|(_, name)| name.to_lowercase());
        if let Some(chosen) = &self.person
            && !people.iter().any(|(id, _)| *id == chosen.0)
        {
            people.insert(0, chosen.clone());
        }
        people
    }

    fn filters(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = palette(cx);
        let this = cx.entity().downgrade();
        let period = Segmented::new("done-period", "Period", PERIODS, self.period).on_choose({
            let this = this.clone();
            move |at, _, cx| {
                this.update(cx, |tab, cx| tab.choose_period(at, cx)).ok();
            }
        });
        let grouping = Segmented::new(
            "done-grouping",
            "Lines",
            GROUPINGS,
            usize::from(self.by_ticket),
        )
        .on_choose({
            let this = this.clone();
            move |at, _, cx| {
                this.update(cx, |tab, cx| {
                    if tab.by_ticket != (at == 1) {
                        tab.by_ticket = at == 1;
                        tab.read(cx);
                    }
                })
                .ok();
            }
        });
        let people = self.people();
        let chosen = self
            .person
            .as_ref()
            .and_then(|(id, _)| people.iter().position(|(seen, _)| seen == id))
            .map_or(0, |at| at + 1);
        let options = std::iter::once(SelectOption::new("everyone", "Everyone")).chain(
            people
                .iter()
                .map(|(id, name)| SelectOption::new(id.clone(), name.clone())),
        );
        let person = Select::new("done-person", options, chosen)
            .fit()
            .on_choose({
                let people = people.clone();
                move |at, _, cx| {
                    let person = at.checked_sub(1).and_then(|at| people.get(at).cloned());
                    this.update(cx, |tab, cx| {
                        if tab.person != person {
                            tab.person = person;
                            tab.read(cx);
                        }
                    })
                    .ok();
                }
            });
        let labelled = div()
            .flex()
            .items_center()
            .gap(space::SM)
            .child(
                div()
                    .id("done-person-label")
                    .reads("Person")
                    .text_size(px(13.))
                    .text_color(p.mute)
                    .child("Person")
                    .test_support(),
            )
            .child(person);
        let Some(typed) = &self.typed else {
            return div().into_any_element();
        };
        let short = |id: &'static str, label: &'static str, input: &Entity<InputState>| {
            div().w(px(150.)).child(Field::new(
                id,
                label,
                boxed(
                    ElementId::Name(format!("{id}-box").into()),
                    Input::new(input),
                    cx,
                ),
            ))
        };
        let dates = div()
            .flex()
            .gap(space::LG)
            .child(short("done-from", "From", &typed.from))
            .child(short("done-to", "To", &typed.to));
        div()
            .flex()
            .flex_col()
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_end()
                    .gap(space::LG)
                    .child(period)
                    .child(labelled)
                    .child(grouping),
            )
            .child(
                presence("done-dates", PERIODS[self.period].0 == "dates", dates).space(space::MD),
            )
            .into_any_element()
    }

    /// The groups of the answer, by day in their order or by ticket in the daemon's.
    fn list(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let (now, reduce) = (cx.background_executor().now(), cx.reduce_motion());
        let groups: Vec<(String, Vec<(String, Line)>)> = self
            .answer()
            .and_then(|answer| answer["groups"].as_array())
            .into_iter()
            .flatten()
            .map(|group| {
                let lines = group["lines"].as_array().into_iter().flatten();
                (
                    group["key"].as_str().unwrap_or_default().to_owned(),
                    lines
                        .map(|line| {
                            let id = line["id"].as_str().unwrap_or_default().to_owned();
                            (id, Line::of(line))
                        })
                        .collect(),
                )
            })
            .collect();
        let named: Vec<(String, String)> = self
            .answer()
            .and_then(|answer| answer["groups"].as_array())
            .into_iter()
            .flatten()
            .map(|group| {
                let text = |key: &str| group[key].as_str().unwrap_or_default().to_owned();
                (text("key"), text("name"))
            })
            .collect();
        self.names.extend(named);
        let several = self
            .answer()
            .and_then(|answer| answer["projects"].as_array())
            .is_some_and(|projects| projects.len() > 1);
        // A refused read leaves no line of the one before under its reason.
        if self.read.is_some() {
            // The groups drawn before stay while their last lines fold away.
            let mut keys: Vec<String> = groups.iter().map(|(key, _)| key.clone()).collect();
            let gone: Vec<String> = self
                .rows
                .groups()
                .filter(|group| group.rows().next().is_some() && !keys.contains(group.group))
                .map(|group| group.group.clone())
                .collect();
            keys.extend(gone);
            let is_day = |key: &String| key.len() == 10 && !key.contains('/');
            if keys.iter().all(is_day) {
                keys.sort();
            }
            let lines = groups.into_iter().flat_map(|(key, lines)| {
                lines
                    .into_iter()
                    .map(move |(id, line)| (id, key.clone(), line))
            });
            self.rows.sync(keys, lines, now, reduce);
        }
        let drawn: Vec<GroupRows> = self
            .rows
            .groups()
            .map(|group| {
                let rows = group
                    .rows()
                    .map(|row| (row.key.to_owned(), row.placement, row.value.clone()))
                    .collect();
                (group.group.clone(), group.len(), rows)
            })
            .collect();
        let mut column = div().flex().flex_col();
        for (key, count, rows) in drawn {
            let mut items = div().flex().flex_col().gap(space::SM).pt(space::SM);
            for (id, placement, line) in rows {
                let row = self.row(&id, &line, several, cx);
                items = items.child(
                    Item::new(
                        ElementId::Name(format!("done-item-{id}").into()),
                        placement,
                        row,
                    )
                    .gap(space::SM),
                );
            }
            let name = match self.names.get(&key) {
                Some(name) if *name != key => name.clone(),
                _ => date_said(&key),
            };
            let this = cx.entity().downgrade();
            let toggled = key.clone();
            column = column.child(
                Group::new(
                    ElementId::Name(format!("done-group-{key}").into()),
                    name,
                    count,
                )
                .open(!self.folded.contains(&key))
                .on_toggle(move |open, _, cx| {
                    let toggled = toggled.clone();
                    this.update(cx, |tab, cx| {
                        match open {
                            true => tab.folded.remove(&toggled),
                            false => tab.folded.insert(toggled),
                        };
                        cx.notify();
                    })
                    .ok();
                })
                .child(items),
            );
        }
        column.into_any_element()
    }

    /// A line's row: its page opens on a click, a session its own.
    fn row(&self, id: &str, line: &Line, several: bool, cx: &App) -> ListRow {
        let mut row = ListRow::new(
            ElementId::Name(format!("done-line-{id}").into()),
            line.title(),
        )
        .line(line.facts(self.by_ticket, several));
        if let Some(detail) = &line.detail {
            let detail = SharedString::from(detail.clone());
            row = row.below(
                div()
                    .id(ElementId::Name(format!("done-line-{id}-detail").into()))
                    .reads(detail.clone())
                    .text_size(px(12.5))
                    .text_color(palette(cx).mute)
                    .child(detail)
                    .test_support(),
            );
        }
        let session = line.agent.clone().filter(|_| line.kind == "session");
        let machine = line.machine.clone().or_else(|| match &self.of {
            Of::Bot {
                machine: Some(machine),
                ..
            } => Some(machine.clone()),
            _ => self.shell.machine().map(str::to_owned),
        });
        let shell = (*self.shell).clone();
        match (session, line.url.clone()) {
            (Some(session), _) => row.on_click(move |_, window, cx| {
                let (session, machine) = (session.clone(), machine.clone());
                shell
                    .update(cx, |shell, cx| {
                        let own = shell.this_machine(cx);
                        match machine.filter(|machine| Some(machine) != own.as_ref()) {
                            Some(machine) => shell.open_elsewhere(machine, session, window, cx),
                            None => shell.open_here(session, window, cx),
                        }
                    })
                    .ok();
            }),
            (None, Some(url)) => row.on_click(move |_, _, cx| {
                if let Some(shell) = shell.upgrade() {
                    shell.read(cx).open_link(&url);
                }
            }),
            (None, None) => row,
        }
    }

    /// What could not be read, and who could not be matched, each as a sentence.
    fn missing(&self) -> Option<SharedString> {
        let answer = self.answer()?;
        let mut lines: Vec<String> = answer["not_read"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|gone| {
                let of: Vec<&str> = ["source", "project", "machine"]
                    .into_iter()
                    .filter_map(|key| gone[key].as_str())
                    .collect();
                format!(
                    "Not read: {}: {}",
                    of.join(", "),
                    gone["why"].as_str().unwrap_or_default()
                )
            })
            .collect();
        let apart: Vec<&str> = answer["apart"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .collect();
        if !apart.is_empty() {
            lines.push(format!(
                "Not matched, with no e-mail nor login in common: {}",
                apart.join(", ")
            ));
        }
        (!lines.is_empty()).then(|| lines.join("\n").into())
    }
}

impl Render for DoneTab {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.ensure(cx);
        self.make_typed(window, cx);
        let p = palette(cx);
        let markdown = self
            .answer()
            .and_then(|answer| answer["markdown"].as_str())
            .map(str::to_owned);
        let sentence = match &self.of {
            Of::Project(_) => {
                "What was merged, closed, logged and decided in this project, read from its forge, \
                 its tracker, git and Flottille, also from before Flottille knew it."
            }
            Of::Bot { .. } => {
                "What was merged, closed, logged and decided in the projects of this bot, with its \
                 own tasks and decisions."
            }
        };
        let header = Section::new("done", "What was done")
            .sentence(sentence)
            .action(
                Button::quiet("done-again", "Read again")
                    .disabled(self.reading)
                    .on_click(cx.listener(|tab, _, _, cx| tab.read(cx))),
            )
            .action(
                Button::quiet("done-copy", "Copy as Markdown")
                    .leading(Icon::Copy)
                    .disabled(markdown.is_none() || self.reading)
                    .on_click(move |_, _, cx| {
                        if let Some(markdown) = &markdown {
                            cx.write_to_clipboard(ClipboardItem::new_string(markdown.clone()));
                            toast(Toast::success("Copied as Markdown"), cx);
                        }
                    }),
            )
            .child(self.filters(cx));
        let said = self
            .answer()
            .and_then(|answer| answer["said"].as_str())
            .unwrap_or_default()
            .to_owned();
        let totals = changing("done-totals-change", said, move |said| {
            div()
                .id("done-totals")
                .reads(said.clone())
                .text_size(px(14.))
                .text_color(p.text)
                .child(said)
                .test_support()
                .into_any_element()
        });
        let missing = presence_of("done-missing-block", self.missing(), move |said| {
            div()
                .id("done-missing")
                .reads(said.clone())
                .flex()
                .flex_col()
                .gap(space::XS)
                .text_size(px(12.5))
                .text_color(p.mute)
                .children(
                    said.lines()
                        .map(|line| div().child(SharedString::from(line.to_owned())))
                        .collect::<Vec<_>>(),
                )
                .test_support()
                .into_any_element()
        })
        .space(space::SM);
        let failed = match &self.read {
            Some(Err(why)) => Some(SharedString::from(why.clone())),
            _ => None,
        };
        let nothing = self
            .answer()
            .filter(|answer| answer["groups"].as_array().is_some_and(Vec::is_empty))
            .map(|_| SharedString::from("Nothing was done in this period."));
        let list = self.list(cx);
        let content = div()
            .flex()
            .flex_col()
            .child(totals)
            .child(missing)
            .child(div().pt(space::LG).child(list))
            .child(presence_of("done-nothing-block", nothing, |said| {
                EmptyLine::new("done-nothing", Icon::Text, said).into_any_element()
            }))
            .child(problem_line("done-problem", failed, space::MD, cx));
        div()
            .id("done-tab")
            .flex()
            .flex_col()
            .child(enter("enter-done-header", 0, header))
            .child(div().pt(space::XL).child(enter(
                "enter-done-list",
                1,
                awaiting(
                    "done-awaiting",
                    self.read.is_none(),
                    Skeleton::new("done-skeleton").h(px(160.)),
                    content,
                ),
            )))
    }
}

/// What was done in a bot's scope, from its page's "⋯", in the kit's modal.
#[derive(Default)]
pub struct BotDone {
    /// The bot's name and the view, which stay while the dialog fades out.
    shown: Option<(String, Entity<DoneTab>)>,
    open: bool,
}

impl BotDone {
    pub fn show(&mut self, name: &str, tab: Entity<DoneTab>, cx: &mut Context<Self>) {
        self.shown = Some((name.to_owned(), tab));
        self.open = true;
        cx.notify();
    }

    pub fn close(&mut self, cx: &mut Context<Self>) {
        self.open = false;
        cx.notify();
    }

    pub fn is_open(&self) -> bool {
        self.open
    }

    /// The view shown, while the dialog is open.
    pub fn tab(&self) -> Option<Entity<DoneTab>> {
        self.shown
            .as_ref()
            .filter(|_| self.open)
            .map(|(_, tab)| tab.clone())
    }
}

impl Render for BotDone {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let name = self
            .shown
            .as_ref()
            .map(|(name, _)| name.clone())
            .unwrap_or_default();
        let closes = cx.entity().downgrade();
        let modal =
            crate::dialogs::modal("bot-done", format!("What was done: {name}"), self.open, cx)
                .large()
                .takes_focus()
                .on_close(move |_, cx| {
                    closes.update(cx, |this, cx| this.close(cx)).ok();
                });
        match &self.shown {
            Some((_, tab)) => modal.child(
                div()
                    .id("bot-done-list")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .child(tab.clone()),
            ),
            None => modal,
        }
    }
}
