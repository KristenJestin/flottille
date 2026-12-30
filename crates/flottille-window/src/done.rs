//! What was done between two days (`docs/done.md`, "In the window"): the tab Done of a project's
//! page, and the dialog of a bot's "⋯", of the projects of its scope. A period (7, 14 or 30 days,
//! or two dates), a person, the lines by day or by ticket, and Copy as Markdown. The window
//! computes nothing: the totals, the lines, the names and the Markdown are the daemon's
//! (`done.show`), read when it is first shown, when one of these changes, and on Check again. An
//! answer is parsed once, when it comes; its lines are drawn fifty at a time. What was chosen is
//! kept while the window is open: a session opened from it and left finds it as it was.
//!
//! What moves: the sections enter one after the other; every read waits behind the skeleton, which
//! takes the place of the totals and of the lines;
//! the highlights of the period and of the grouping slide; the date fields and their errors, what could not
//! be read and the line of a period with nothing unfold and fold away; the totals fade as they change; a
//! line unfolds when it comes, folds away when it leaves and slides when it moves, its group too;
//! the buttons, the select and the rows are the kit's (their hover and press fade).

use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Instant;

use gpui_design_system::motion::PANEL;
use gpui_design_system::{
    Button, EmptyLine, Field, Group, Grouped, Icon, Item, ListRow, Placement, Section, Segmented,
    Select, SelectOption, Skeleton, Toast, awaiting, changing, enter, palette, presence,
    presence_of, space, toast,
};
use gpui_kit::base::input::{Input, InputEvent, InputState};
use gpui_kit::{
    AnyElement, App, AppContext as _, ClipboardItem, Context, ElementId, Entity, EventEmitter,
    Global, InteractiveElement, IntoElement, ParentElement, Render, SharedString,
    StatefulInteractiveElement as _, Styled, Subscription, TestSupportExt as _, Window, div, px,
};
use jiff::ToSpan as _;
use jiff::civil::Date;
use jiff::tz::TimeZone;
use serde_json::{Value, json};

use crate::a11y::Told as _;
use crate::actions::Command;
use crate::commands::{ShellOf, boxed, line_field, perform_later, problem_line};
use crate::design::Scale as _;
use crate::model::ago;
use crate::sentences::say;
use crate::shell::now_ms;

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

/// What the daemon answers a read that another of the same view took the place of.
const REPLACED: &str = "another read took its place";

/// How many lines a page of the list holds.
pub const PAGE: usize = 50;

/// The reads asked by this window's views, one count for them all: a view made again never takes
/// the answer of the one before for its own.
static ASKED: AtomicU64 = AtomicU64::new(0);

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

/// A person an answer named: what the list calls them, and all that is known of them, which the
/// next read is asked with, whether or not its period holds a line of theirs.
#[derive(Clone, Debug, PartialEq)]
struct Person {
    id: String,
    name: String,
    known: Value,
}

impl Person {
    fn of(value: &Value) -> Option<Person> {
        let id = value["id"].as_str()?.to_owned();
        let name = value["name"].as_str()?.to_owned();
        let you = value["you"] == true;
        let mut known = json!({"name": name.trim_end_matches(" (you)"), "you": you,
            "emails": value["emails"], "logins": value["logins"], "ids": value["ids"]});
        // Someone known by a name alone is one of the source that says it.
        if let Some(source) = value["sources"][0].as_str() {
            known["source"] = json!(source);
        }
        Some(Person { id, known, name })
    }

    /// Whether `other` is the same person: the user, or an identity in common.
    fn is(&self, other: &Person) -> bool {
        let you = |person: &Person| person.known["you"] == true;
        (you(self) && you(other))
            || ["emails", "logins", "ids"].into_iter().any(|key| {
                let names = |person: &Person| -> Vec<String> {
                    let names = person.known[key].as_array().into_iter().flatten();
                    names
                        .filter_map(|name| name.as_str().map(str::to_lowercase))
                        .collect()
                };
                let theirs = names(other);
                names(self).iter().any(|name| theirs.contains(name))
            })
            || self.id == other.id
    }
}

/// A group of the answer: its key, its name, its page, and its lines by their ids.
struct Lines {
    key: String,
    name: String,
    url: Option<String>,
    lines: Vec<(String, Rc<Line>)>,
}

/// An answer, parsed once.
struct Answer {
    said: Option<SharedString>,
    nothing: Option<SharedString>,
    missing: Option<SharedString>,
    markdown: String,
    groups: Vec<Lines>,
    several: bool,
    /// When the forges and the trackers were read: what is kept of them is some minutes old.
    read_at: Option<u64>,
}

/// `Read 3m ago`, once what was read is a minute old.
fn read_said(now: u64, read_at: Option<u64>) -> Option<SharedString> {
    match ago(now, read_at?) {
        now if now == "now" => None,
        ago => Some(format!("Read {ago} ago").into()),
    }
}

/// A group as drawn: its key, how many lines it holds, and its rows.
type GroupRows = (String, usize, Vec<(String, Placement, Rc<Line>)>);

/// What was chosen of a view, kept while the window is open.
#[derive(Clone, Default)]
struct Choice {
    /// An index of [`PERIODS`].
    period: usize,
    /// The two dates, once they were typed.
    dates: Option<(Date, Date)>,
    person: Option<Person>,
    by_ticket: bool,
    folded: HashSet<String>,
}

#[derive(Default)]
struct Choices(HashMap<String, Choice>);

impl Global for Choices {}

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
fn from_to(said: &str) -> String {
    match said.split_once(" → ") {
        Some((from, to)) => say!("common.from_to", from = from, to = to),
        None => said.to_owned(),
    }
}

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
    /// Under its ticket's own heading (`by_ticket`), what happened to it rather than its title.
    fn title(&self, by_ticket: bool) -> String {
        if by_ticket && self.is_of_ticket() {
            let to = self
                .detail
                .as_deref()
                .and_then(|said| said.rsplit_once(" → "));
            return match (self.kind.as_str(), to, self.seconds) {
                ("ticket_closed", ..) => "Closed".to_owned(),
                ("ticket_moved", Some((_, to)), _) => format!("Moved to {to}"),
                ("ticket_moved", None, _) => "Moved".to_owned(),
                (_, _, Some(seconds)) => format!("{} logged", span(seconds)),
                (_, _, None) => kind_said(&self.kind).to_owned(),
            };
        }
        match (&self.ticket, self.kind.as_str()) {
            (Some(ticket), "ticket_closed" | "ticket_moved" | "time") => {
                format!("{ticket} {}", self.what)
            }
            _ => self.what.clone(),
        }
    }

    /// What happened to a ticket itself: its title is the ticket's.
    fn is_of_ticket(&self) -> bool {
        self.ticket.is_some() && (self.is_move() || self.kind == "time")
    }

    /// A ticket's change of status, which its line says whole.
    fn is_move(&self) -> bool {
        matches!(self.kind.as_str(), "ticket_closed" | "ticket_moved")
    }

    /// What it is, whose and where, in one line.
    fn facts(&self, by_ticket: bool, several: bool) -> String {
        let mut facts = Vec::new();
        if by_ticket {
            facts.push(date_said(&self.day));
        }
        if !by_ticket || !self.is_of_ticket() {
            facts.push(kind_said(&self.kind).to_owned());
            facts.extend(self.seconds.map(span));
            if self.is_move() {
                facts.extend(self.detail.as_deref().map(from_to));
            }
        }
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

/// The two dates of a period, a view of its own: a letter typed, or the caret that blinks, draws
/// it alone. It says a period ([`Typed`]) once both dates are whole and in order.
pub struct DateFields {
    from: Entity<InputState>,
    to: Entity<InputState>,
    /// The period last said, or filled in.
    said: (Date, Date),
    errors: [Option<SharedString>; 2],
    _subscriptions: Vec<Subscription>,
}

/// Both dates are whole.
struct Typed(Date, Date);

impl EventEmitter<Typed> for DateFields {}

/// A day typed whole (`2026-12-14`); what is wrong with it, once it can no longer become one.
fn typed_day(text: &str) -> Result<Date, Option<SharedString>> {
    let text = text.trim();
    let shape = |at: usize, c: char| match at {
        4 | 7 => c == '-',
        _ => c.is_ascii_digit(),
    };
    let begun = text.len() < 10 && text.chars().enumerate().all(|(at, c)| shape(at, c));
    if begun {
        return Err(None);
    }
    text.parse::<Date>()
        .ok()
        .filter(|_| text.len() == 10)
        .ok_or_else(|| Some("A day is written as 2026-12-14.".into()))
}

impl DateFields {
    fn new((from, to): (Date, Date), window: &mut Window, cx: &mut Context<Self>) -> Self {
        let field = |day: Date, window: &mut Window, cx: &mut Context<Self>| {
            let field = line_field("2026-12-14", window, cx);
            field.update(cx, |field, cx| field.set_value(day.to_string(), window, cx));
            field
        };
        let fields = [field(from, window, cx), field(to, window, cx)];
        let subscriptions = fields
            .iter()
            .map(|field| {
                cx.subscribe(field, |this, _, event, cx| {
                    if matches!(event, InputEvent::Change) {
                        this.typed(cx);
                    }
                })
            })
            .collect();
        let [from_field, to_field] = fields;
        Self {
            from: from_field,
            to: to_field,
            said: (from, to),
            errors: [None, None],
            _subscriptions: subscriptions,
        }
    }

    fn typed(&mut self, cx: &mut Context<Self>) {
        let days = [&self.from, &self.to].map(|field| typed_day(&field.read(cx).value()));
        let mut errors = [None, None];
        for (error, day) in errors.iter_mut().zip(&days) {
            *error = day.as_ref().err().cloned().flatten();
        }
        if let [Ok(from), Ok(to)] = days {
            match from <= to {
                false => errors[1] = Some("It is before the first day.".into()),
                true if self.said != (from, to) => {
                    self.said = (from, to);
                    cx.emit(Typed(from, to));
                }
                true => {}
            }
        }
        if self.errors != errors {
            self.errors = errors;
            cx.notify();
        }
    }
}

impl Render for DateFields {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let short =
            |id: &'static str, label: &'static str, input: &Entity<InputState>, at: usize| {
                let boxed = boxed(
                    ElementId::Name(format!("{id}-box").into()),
                    Input::new(input),
                    cx,
                );
                div()
                    .w(px(190.))
                    .child(Field::new(id, label, boxed).error(self.errors[at].clone()))
            };
        div()
            .flex()
            .flex_wrap()
            .gap(space::LG)
            .child(short("done-from", "From", &self.from, 0))
            .child(short("done-to", "To", &self.to, 1))
    }
}

pub struct DoneTab {
    shell: ShellOf,
    of: Of,
    started: bool,
    asked: u64,
    reading: bool,
    /// The last read goes past what is kept.
    fresh: bool,
    /// The last read was made again, another having taken its place.
    again: bool,
    read: Option<Result<Answer, String>>,
    choice: Choice,
    /// The days last asked.
    days: (Date, Date),
    dates: Option<Entity<DateFields>>,
    _dates_said: Option<Subscription>,
    /// Those the last answer named: kept while another is waited for.
    people: Vec<Person>,
    rows: Grouped<String, Rc<Line>>,
    /// How many lines are drawn.
    most: usize,
    /// How old the answer is, as it is said.
    age: Option<SharedString>,
    /// When the lines that left have folded away, and are let go.
    tidy_at: Option<Instant>,
    /// The name of each group, those that leave too.
    names: HashMap<String, String>,
}

fn today() -> Date {
    jiff::Zoned::now().date()
}

impl DoneTab {
    pub fn new(shell: ShellOf, of: Of, cx: &mut Context<Self>) -> Self {
        let mut tab = Self {
            shell,
            of,
            started: false,
            asked: 0,
            reading: false,
            fresh: false,
            again: false,
            read: None,
            choice: Choice::default(),
            days: (today(), today()),
            dates: None,
            _dates_said: None,
            people: Vec::new(),
            rows: Grouped::new("done-groups"),
            most: PAGE,
            age: None,
            tidy_at: None,
            names: HashMap::new(),
        };
        let kept = cx.try_global::<Choices>();
        if let Some(kept) = kept.and_then(|kept| kept.0.get(&tab.subject())) {
            tab.choice = kept.clone();
        }
        tab.days = tab.chosen_days();
        tab
    }

    /// Whose work it shows.
    pub fn of(&self) -> &Of {
        &self.of
    }

    /// What it is a view of, among the window's.
    fn subject(&self) -> String {
        format!("{:?} {:?}", self.shell.machine(), self.of)
    }

    fn answer(&self) -> Option<&Answer> {
        self.read.as_ref().and_then(|read| read.as_ref().ok())
    }

    /// Reads it the first time it is shown.
    fn ensure(&mut self, cx: &mut Context<Self>) {
        if !self.started {
            self.started = true;
            self.reading = true;
            let this = cx.entity().downgrade();
            cx.defer(move |cx| {
                this.update(cx, |tab, cx| tab.read(false, cx)).ok();
            });
        }
    }

    /// The days of the period chosen, in this machine's zone: whole days, whatever their hours.
    fn chosen_days(&self) -> (Date, Date) {
        match PERIODS[self.choice.period].0.parse::<i32>() {
            Ok(days) => {
                let today = today();
                (today.saturating_sub((days - 1).days()), today)
            }
            Err(_) => self.choice.dates.unwrap_or(self.days),
        }
    }

    /// The fields of the two dates, filled with the period shown.
    fn make_dates(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let days = self.days;
        let dates = cx.new(|cx| DateFields::new(days, window, cx));
        self._dates_said = Some(cx.subscribe(&dates, |tab, _, Typed(from, to), cx| {
            tab.choice.dates = Some((*from, *to));
            tab.read(false, cx);
        }));
        self.dates = Some(dates);
    }

    /// Keeps what is chosen for the next view of the same.
    fn keep(&self, cx: &mut Context<Self>) {
        let (subject, choice) = (self.subject(), self.choice.clone());
        cx.default_global::<Choices>().0.insert(subject, choice);
    }

    /// Asks the daemon for what is chosen; `fresh`, past what it keeps.
    pub fn read(&mut self, fresh: bool, cx: &mut Context<Self>) {
        self.asked = ASKED.fetch_add(1, Ordering::Relaxed) + 1;
        self.reading = true;
        self.fresh = fresh;
        self.again = false;
        self.most = PAGE;
        self.days = self.chosen_days();
        self.keep(cx);
        let subject = self.subject();
        let mut params = json!({
            "from": self.days.0.to_string(),
            "to": self.days.1.to_string(),
            // The days are this machine's, whichever machine reads them.
            "zone": TimeZone::system().iana_name(),
            "by_ticket": self.choice.by_ticket,
            "by": self.choice.person.as_ref().map(|person| &person.known),
            "fresh": fresh,
            "view": format!("{}:{subject}", std::process::id()),
        });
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

    /// The number of its last read: a test answers in its name.
    pub fn asked(&self) -> Then {
        Then {
            of: self.of.clone(),
            asked: self.asked,
        }
    }

    /// The daemon's answer: one to an older reading is late.
    pub fn answered(&mut self, then: Then, answer: Result<Value, String>, cx: &mut Context<Self>) {
        if then.asked != self.asked {
            return;
        }
        // Two reads of this view that crossed: the last one is still wanted.
        if !self.again && answer.as_ref().is_err_and(|why| why.contains(REPLACED)) {
            self.read(self.fresh, cx);
            self.again = true;
            return;
        }
        self.reading = false;
        self.most = PAGE;
        self.read = Some(match answer {
            Ok(answer) => {
                self.people = people_of(&answer);
                // Who was asked, with all this answer adds of them.
                if let Some(by) = Person::of(&answer["by"]) {
                    self.choice.person = Some(by);
                }
                Ok(Answer::of(&answer))
            }
            Err(why) => Err(why),
        });
        let named: Vec<(String, String)> = self
            .answer()
            .map(|answer| {
                let groups = answer.groups.iter();
                groups.map(|of| (of.key.clone(), of.name.clone())).collect()
            })
            .unwrap_or_default();
        self.names.extend(named);
        self.age = self.age_now(now_ms());
        self.arrange(cx);
        cx.notify();
    }

    fn age_now(&self, now: u64) -> Option<SharedString> {
        read_said(now, self.answer()?.read_at)
    }

    /// The age moves on by itself: drawn again only when its text changes.
    pub fn tick(&mut self, now: u64, cx: &mut Context<Self>) {
        let age = self.age_now(now);
        if self.age != age {
            self.age = age;
            cx.notify();
        }
    }

    /// Folds the group `key`, or unfolds it. A folded group takes none of the page: its lines are
    /// given back to those after it, and taken again with it.
    fn fold(&mut self, key: String, open: bool, cx: &mut Context<Self>) {
        let groups = self.answer().map_or(&[][..], |answer| &answer.groups);
        let of = groups.iter().find(|of| of.key == key);
        let lines = of.map_or(0, |of| of.lines.len().min(PAGE));
        match open {
            true => {
                self.choice.folded.remove(&key);
                self.most += lines;
            }
            false => {
                self.choice.folded.insert(key);
                self.most = self.most.saturating_sub(lines).max(PAGE);
            }
        }
        self.keep(cx);
        self.arrange(cx);
        cx.notify();
    }

    /// Draws the next lines after those shown.
    pub fn load_more(&mut self, cx: &mut Context<Self>) {
        if !self.reading && self.has_more() {
            self.most += PAGE;
            self.arrange(cx);
            cx.notify();
        }
    }

    fn has_more(&self) -> bool {
        self.answer().is_some_and(|answer| {
            answer
                .groups
                .iter()
                .filter(|group| !self.choice.folded.contains(&group.key))
                .map(|group| group.lines.len())
                .sum::<usize>()
                > self.most
        })
    }

    /// Brings the rows to the answer's lines, those of the pages shown: what an answer or a page
    /// changes, never what a frame does.
    fn arrange(&mut self, cx: &mut Context<Self>) {
        let (now, reduce) = (cx.background_executor().now(), cx.reduce_motion());
        let mut left = self.most;
        let mut keys: Vec<String> = Vec::new();
        let mut lines: Vec<(String, String, Rc<Line>)> = Vec::new();
        for group in self.answer().map_or(&[][..], |answer| &answer.groups) {
            // A folded one is its heading: its first lines are held for when it unfolds.
            let folded = self.choice.folded.contains(&group.key);
            let most = if folded { PAGE } else { left };
            if most == 0 {
                break;
            }
            keys.push(group.key.clone());
            for (id, line) in group.lines.iter().take(most) {
                lines.push((id.clone(), group.key.clone(), line.clone()));
            }
            if !folded {
                left = left.saturating_sub(group.lines.len());
            }
        }
        // The groups drawn before stay while their last lines fold away.
        let gone: Vec<String> = self
            .rows
            .groups()
            .filter(|group| group.rows().next().is_some() && !keys.contains(group.group))
            .map(|group| group.group.clone())
            .collect();
        keys.extend(gone);
        if keys.iter().all(|key| is_day(key)) {
            keys.sort_by(|a, b| b.cmp(a));
        }
        self.rows.sync(keys, lines, now, reduce);
        self.tidy_at = Some(now + PANEL);
    }

    pub fn choose_period(&mut self, period: usize, window: &mut Window, cx: &mut Context<Self>) {
        if period == self.choice.period || period >= PERIODS.len() {
            return;
        }
        self.choice.period = period;
        if PERIODS[period].0 == "dates" {
            // The days shown, to be changed: nothing to read yet.
            self.choice.dates = Some(self.days);
            self.make_dates(window, cx);
            self.keep(cx);
            cx.notify();
            return;
        }
        self.read(false, cx);
    }

    /// Those to choose from: the last answer's, and the one chosen when it does not hold them.
    fn people(&self) -> (Vec<Person>, usize) {
        let mut people = self.people.clone();
        let Some(chosen) = &self.choice.person else {
            return (people, 0);
        };
        let at = people.iter().position(|person| person.is(chosen));
        let at = at.unwrap_or_else(|| {
            people.insert(0, chosen.clone());
            0
        });
        (people, at + 1)
    }

    fn filters(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = palette(cx);
        let this = cx.entity().downgrade();
        let period = Segmented::new("done-period", "Period", PERIODS, self.choice.period)
            .on_choose({
                let this = this.clone();
                move |at, window, cx| {
                    this.update(cx, |tab, cx| tab.choose_period(at, window, cx))
                        .ok();
                }
            });
        let grouping = Segmented::new(
            "done-grouping",
            "Lines",
            GROUPINGS,
            usize::from(self.choice.by_ticket),
        )
        .on_choose({
            let this = this.clone();
            move |at, _, cx| {
                this.update(cx, |tab, cx| {
                    if tab.choice.by_ticket != (at == 1) {
                        tab.choice.by_ticket = at == 1;
                        tab.read(false, cx);
                    }
                })
                .ok();
            }
        });
        let (people, chosen) = self.people();
        let options = std::iter::once(SelectOption::new("everyone", "Everyone")).chain(
            people
                .iter()
                .map(|person| SelectOption::new(person.id.clone(), person.name.clone())),
        );
        let person = Select::new("done-person", options, chosen)
            .fit()
            .on_choose({
                let people = people.clone();
                move |at, _, cx| {
                    let person = at.checked_sub(1).and_then(|at| people.get(at).cloned());
                    this.update(cx, |tab, cx| {
                        if tab.choice.person != person {
                            tab.choice.person = person;
                            tab.read(false, cx);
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
                    .text_interface()
                    .text_color(p.mute)
                    .child("Person")
                    .test_support(),
            )
            .child(person);
        let shows_dates = PERIODS[self.choice.period].0 == "dates";
        let dates = div().children(self.dates.clone());
        div()
            .flex()
            .flex_col()
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(space::LG)
                    .child(period)
                    .child(labelled)
                    .child(grouping),
            )
            .child(presence("done-dates", shows_dates, dates).space(space::MD))
            .into_any_element()
    }

    /// The groups of the answer, the pages shown of them.
    fn list(&self, cx: &mut Context<Self>) -> AnyElement {
        let several = self.answer().is_some_and(|answer| answer.several);
        let groups = self.answer().map_or(&[][..], |answer| &answer.groups);
        let drawn: Vec<GroupRows> = self
            .rows
            .groups()
            .map(|group| {
                // The rows of a folded group are drawn while it folds away, not after.
                let drawn = self.tidy_at.is_some() || !self.choice.folded.contains(group.group);
                let rows = group
                    .rows()
                    .filter(|_| drawn)
                    .map(|row| (row.key.to_owned(), row.placement, row.value.clone()))
                    .collect();
                // All its lines, those of the next pages too; none once it leaves.
                let of = groups.iter().find(|of| of.key == *group.group);
                let count = of.map_or(0, |of| of.lines.len());
                (group.group.clone(), count, rows)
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
            // A heading is in capitals: only the ticket's key is, its title is read as written.
            let of_ticket = key.split_once('/').and_then(|(_, ticket)| {
                let title = name.strip_prefix(ticket)?.trim();
                (!title.is_empty()).then(|| (ticket.to_owned(), title.to_owned()))
            });
            let (name, title) = match of_ticket {
                Some((ticket, title)) => (ticket, Some(title)),
                None => (name, None),
            };
            let this = cx.entity().downgrade();
            let toggled = key.clone();
            let mut group = Group::new(
                ElementId::Name(format!("done-group-{key}").into()),
                name,
                count,
            )
            // One height with a button at its end or none.
            .header_height(px(36.));
            if let Some(title) = title {
                group = group.sentence(title);
            }
            let page = groups.iter().find(|of| of.key == key);
            if let Some(url) = page.and_then(|page| page.url.clone()) {
                let shell = (*self.shell).clone();
                group = group.trailing(
                    Button::quiet(
                        ElementId::Name(format!("done-group-{key}-open").into()),
                        "Open ticket",
                    )
                    .on_click(move |_, _, cx| {
                        cx.stop_propagation();
                        if let Some(shell) = shell.upgrade() {
                            shell.read(cx).open_link(&url);
                        }
                    }),
                );
            }
            column = column.child(
                group
                    .open(!self.choice.folded.contains(&key))
                    .on_toggle(move |open, _, cx| {
                        let toggled = toggled.clone();
                        this.update(cx, |tab, cx| tab.fold(toggled, open, cx)).ok();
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
            line.title(self.choice.by_ticket),
        )
        .line(line.facts(self.choice.by_ticket, several));
        if let Some(detail) = line.detail.as_ref().filter(|_| !line.is_move()) {
            let detail = SharedString::from(detail.clone());
            row = row.below(
                div()
                    .id(ElementId::Name(format!("done-line-{id}-detail").into()))
                    .reads(detail.clone())
                    .text_detail()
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
                        // A bot's dialog would stay over the page that opens.
                        shell.close_bot_done(cx);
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
}

fn people_of(answer: &Value) -> Vec<Person> {
    let people = answer["people"].as_array().into_iter().flatten();
    let mut people: Vec<Person> = people.filter_map(Person::of).collect();
    people.sort_by_key(|person| person.name.to_lowercase());
    people
}

/// Whether a group's key is a day (`2026-12-14`), not a ticket's (`app/#3`) nor none.
fn is_day(key: &str) -> bool {
    key.len() == 10 && !key.contains('/')
}

impl Answer {
    fn of(value: &Value) -> Answer {
        let text = |key: &str| {
            value[key]
                .as_str()
                .map(|said| SharedString::from(said.to_owned()))
        };
        let several = value["projects"]
            .as_array()
            .is_some_and(|projects| projects.len() > 1);
        let groups = value["groups"].as_array().into_iter().flatten();
        let mut groups: Vec<Lines> = groups
            .map(|group| {
                let text = |key: &str| group[key].as_str().map(str::to_owned);
                let lines = group["lines"].as_array().into_iter().flatten();
                Lines {
                    key: text("key").unwrap_or_default(),
                    name: text("name").unwrap_or_default(),
                    url: text("url"),
                    lines: lines
                        .map(|line| {
                            let id = line["id"].as_str().unwrap_or_default().to_owned();
                            (id, Rc::new(Line::of(line)))
                        })
                        .collect(),
                }
            })
            .collect();
        // The newest day first: what was done today is what one looks for.
        if groups.iter().all(|group| is_day(&group.key)) {
            groups.reverse();
        }
        Answer {
            said: text("said"),
            nothing: text("nothing"),
            missing: missing(value, several),
            markdown: value["markdown"].as_str().unwrap_or_default().to_owned(),
            groups,
            several,
            read_at: value["read_at"].as_u64(),
        }
    }
}

/// What could not be read, and who may be one person, each as a sentence.
fn missing(answer: &Value, several: bool) -> Option<SharedString> {
    let mut lines: Vec<String> = answer["not_read"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|gone| {
            let of: Vec<&str> = ["source", "project", "machine"]
                .into_iter()
                .filter(|key| several || *key != "project")
                .filter_map(|key| gone[key].as_str())
                .collect();
            let why = gone["why"].as_str().unwrap_or_default();
            format!("{}: {why}", of.join(", "))
        })
        .collect();
    let apart = answer["apart"].as_array().into_iter().flatten();
    let apart: Vec<&str> = apart.filter_map(Value::as_str).collect();
    if !apart.is_empty() {
        lines.push(format!(
            "Maybe the same person, with no e-mail nor login in common to say so: {}",
            apart.join(", ")
        ));
    }
    (!lines.is_empty()).then(|| lines.join("\n").into())
}

impl Render for DoneTab {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.ensure(cx);
        if PERIODS[self.choice.period].0 == "dates" && self.dates.is_none() {
            self.make_dates(window, cx);
        }
        // The lines that left are let go once they folded away.
        if self
            .tidy_at
            .is_some_and(|at| cx.background_executor().now() >= at)
        {
            self.arrange(cx);
            self.tidy_at = None;
        }
        let p = palette(cx);
        let markdown = self.answer().map(|answer| answer.markdown.clone());
        // The dialog says what it is and whose: its section says of what.
        let title = match &self.of {
            Of::Project(_) => "What was done",
            Of::Bot { .. } => "In the projects of its scope",
        };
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
        let age = self.age.clone().filter(|_| !self.reading);
        let header = Section::new("done", title)
            .sentence(sentence)
            .trailing(presence_of("done-age-block", age, move |said| {
                div()
                    .id("done-age")
                    .reads(said.clone())
                    .text_detail()
                    .text_color(p.mute)
                    .child(said)
                    .test_support()
                    .into_any_element()
            }))
            .action(
                Button::quiet("done-again", "Check again")
                    .disabled(self.reading)
                    .on_click(cx.listener(|tab, _, _, cx| tab.read(true, cx))),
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
        let said = self.answer().and_then(|answer| answer.said.clone());
        let totals = presence_of("done-totals-block", said, move |said| {
            changing("done-totals-change", said, move |said| {
                div()
                    .id("done-totals")
                    .reads(said.clone())
                    .text_interface()
                    .text_color(p.text)
                    .child(said)
                    .test_support()
                    .into_any_element()
            })
            .into_any_element()
        });
        let missing = presence_of(
            "done-missing-block",
            self.answer().and_then(|answer| answer.missing.clone()),
            move |said| {
                div()
                    .id("done-missing")
                    .reads(said.clone())
                    .flex()
                    .flex_col()
                    .gap(space::XS)
                    .text_detail()
                    .text_color(p.mute)
                    .children(
                        said.lines()
                            .map(|line| {
                                div()
                                    .whitespace_normal()
                                    .child(SharedString::from(line.to_owned()))
                            })
                            .collect::<Vec<_>>(),
                    )
                    .test_support()
                    .into_any_element()
            },
        )
        .space(space::SM);
        let failed = match &self.read {
            Some(Err(why)) => Some(SharedString::from(why.clone())),
            _ => None,
        };
        let nothing = self.answer().and_then(|answer| answer.nothing.clone());
        let list = self.list(cx);
        let content = div()
            .flex()
            .flex_col()
            .child(totals)
            .child(missing)
            .child(div().pt(space::LG).child(list))
            .child(
                presence(
                    "done-more-block",
                    self.has_more(),
                    div().flex().justify_center().child(
                        Button::quiet("done-more", "Show more")
                            .on_click(cx.listener(|tab, _, _, cx| tab.load_more(cx))),
                    ),
                )
                .space(space::MD),
            )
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
                    self.reading,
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
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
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
            Some((_, tab)) => modal.child(crate::dialogs::following(
                "bot-done-list",
                div()
                    .id("bot-done-list")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .child(tab.clone()),
                window,
                cx,
            )),
            None => modal,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_date_is_an_error_only_once_it_can_no_longer_become_one() {
        for begun in ["", "2", "2026-", "2026-12", "2026-12-1"] {
            assert_eq!(typed_day(begun), Err(None), "{begun:?}");
        }
        for wrong in ["2026-2-3", "14/12", "2026-13-01", "2026-12-145"] {
            assert!(matches!(typed_day(wrong), Err(Some(_))), "{wrong:?}");
        }
        assert_eq!(typed_day(" 2026-12-14 ").unwrap().to_string(), "2026-12-14");
    }

    #[test]
    fn a_person_is_the_same_by_any_identity_in_common() {
        let person = |id: &str, logins: Value, ids: Value| {
            let said = json!({"id": id, "name": "Maya", "logins": logins, "ids": ids});
            Person::of(&said).unwrap()
        };
        let whole = person("maya", json!(["maya"]), json!(["m1"]));
        assert!(whole.is(&person("m1", json!([]), json!(["m1"]))));
        assert!(whole.is(&person("Maya", json!(["MAYA"]), json!([]))));
        assert!(!whole.is(&person("bob", json!(["bob"]), json!(["b1"]))));
    }

    #[test]
    fn someone_known_by_a_name_alone_is_asked_with_the_source_that_says_it() {
        let maya = json!({"id": "Maya Lind", "name": "Maya Lind", "you": false, "emails": [],
            "logins": [], "ids": [], "sources": ["Bitbucket"]});
        let known = Person::of(&maya).unwrap().known;
        assert_eq!(known["name"], "Maya Lind");
        assert_eq!(known["source"], "Bitbucket");
    }
}
