//! What was done between two dates (`docs/done.md`): the pull requests merged, the tickets closed
//! or moved, the time logged, the commits that came with no pull request, the sessions that
//! reported, the bots' tasks done and the decisions noted, in one read. It is derived each time
//! from the forge, the tracker, git and what Flottille stores, never from a record of its own, so
//! that it holds for a time before Flottille knew the project; what could not be read is said.
//!
//! Every machine gives the same answer: the one asked reads the forge and the tracker, the others
//! add what they alone hold (their sessions, their bots) and what it could not read itself.

pub mod people;

mod own;
mod said;
mod sources;

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::sync::Arc;

use flottille_core::bot::Scope;
use flottille_core::project::Project;
use jiff::civil::Date;
use jiff::tz::TimeZone;
use jiff::{Timestamp, ToSpan as _};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::daemon::Daemon;
use crate::mcp::Outcome;
use crate::projects::{self, Failure};
use people::{People, Who};

/// How many reads of one source run at once.
const AT_ONCE: usize = 6;
/// The longest period one read takes, in days.
const MOST_DAYS: i32 = 366;
/// The most of an answer, in bytes: it fits what a link to another machine carries.
const MOST_BYTES: usize = 900_000;

/// The results of `futures`, in their order, `AT_ONCE` of them running at a time.
pub(crate) async fn at_once<F: Future>(futures: impl Iterator<Item = F>) -> Vec<F::Output> {
    use futures::StreamExt as _;
    // Gathered first: a stream over the iterator itself would carry its borrows in its type.
    let futures: Vec<F> = futures.collect();
    futures::stream::iter(futures)
        .buffered(AT_ONCE)
        .collect()
        .await
}

/// What a line is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Pull,
    TicketClosed,
    TicketMoved,
    Time,
    Commit,
    Session,
    Task,
    Decision,
    /// What a later version says and this one does not know: left out.
    #[default]
    #[serde(other)]
    Unknown,
}

/// One thing done.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Line {
    /// The same thing read by two machines has the same: it is one line.
    pub id: String,
    pub kind: Kind,
    /// In milliseconds.
    pub at: u64,
    /// Whose it is: the author of a pull request, who moved a ticket; none when no one says.
    pub who: Option<Who>,
    /// Who merged a pull request.
    pub by: Option<Who>,
    pub what: String,
    /// `To Do → In Review`, a worklog's comment, the start of a report, why a decision was taken.
    pub detail: Option<String>,
    /// `#12`, `ABC-12`.
    pub ticket: Option<String>,
    pub url: Option<String>,
    pub project: String,
    pub repository: Option<String>,
    /// The time logged.
    pub seconds: Option<u64>,
    /// The session that reported, or the bot whose task it was.
    pub agent: Option<String>,
    /// The machine that has it, when it is another one.
    pub machine: Option<String>,
}

/// What one source gave.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Read {
    pub lines: Vec<Line>,
    /// Names known to be one person, whether or not they did something.
    pub people: Vec<Who>,
    /// What of it could not be read.
    pub notes: Vec<String>,
}

/// A source that could not be read, or not whole.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct NotRead {
    pub project: Option<String>,
    /// `Pull requests of api`, `Tickets`, `Time logged`…
    pub source: String,
    pub machine: Option<String>,
    pub why: String,
    /// The source, when it gave nothing at all: another machine is asked it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub key: Option<String>,
}

/// What one machine gives of a period.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
struct Part {
    lines: Vec<Line>,
    people: Vec<Who>,
    not_read: Vec<NotRead>,
    /// The sources read, each with its project: no other machine reads them again.
    read: Vec<(String, String)>,
}

/// What a machine asks another: its own part of the period, and the sources of `projects` that are
/// not in `have`.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
struct Ask {
    from: u64,
    to: u64,
    projects: Vec<String>,
    have: Vec<(String, String)>,
    /// Every project is asked: the bots' tasks of no known project, and the global decisions, too.
    all: bool,
}

/// Whose tasks and decisions are read beside the projects'.
#[derive(Clone, Copy)]
enum Bots<'a> {
    /// Every bot's, those of the projects read alone unless `all`.
    Any { all: bool },
    /// One bot's, whatever the project.
    One(&'a flottille_core::bot::Bot),
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct Asked {
    project: Option<String>,
    bot: Option<String>,
    /// Days, `2026-12-14`, both ends included; the last seven when left out.
    from: Option<String>,
    to: Option<String>,
    /// One person's alone.
    by: Option<String>,
    /// The lines of one ticket together, rather than those of one day.
    by_ticket: bool,
    /// The zone the days are in; the machine's when left out.
    zone: Option<String>,
}

fn day(key: &str, text: &str) -> Result<Date, Failure> {
    let text = text.trim();
    text.parse::<Date>()
        .ok()
        .filter(|_| text.len() == 10)
        .ok_or_else(|| {
            Failure::refused(format!(
                "{key} is a day as YYYY-MM-DD (2026-12-14), not {text:?}"
            ))
        })
}

/// A period: its days, their zone, and its bounds in milliseconds, the end excluded.
struct Period {
    from: Date,
    to: Date,
    zone: TimeZone,
    zone_name: String,
    bounds: (u64, u64),
}

impl Period {
    fn of(asked: &Asked) -> Result<Period, Failure> {
        let zone = match &asked.zone {
            Some(name) => TimeZone::get(name)
                .map_err(|_| Failure::refused(format!("{name:?} is no time zone")))?,
            None => TimeZone::system(),
        };
        let now = Timestamp::now();
        let to = match &asked.to {
            Some(text) => day("to", text)?,
            None => now.to_zoned(zone.clone()).date(),
        };
        let from = match &asked.from {
            Some(text) => day("from", text)?,
            None => to.saturating_sub(6.days()),
        };
        if to < from {
            return Err(Failure::refused(format!(
                "the period ends ({to}) before it starts ({from})"
            )));
        }
        if from.saturating_add(MOST_DAYS.days()) < to {
            return Err(Failure::refused(format!(
                "a period is {MOST_DAYS} days at most: take a shorter one"
            )));
        }
        let start = |day: Date| {
            day.to_zoned(zone.clone())
                .ok()
                .and_then(|at| u64::try_from(at.timestamp().as_millisecond()).ok())
                .ok_or_else(|| Failure::refused(format!("{day} is out of the days read")))
        };
        let after = to
            .tomorrow()
            .map_err(|_| Failure::refused(format!("{to} is out of the days read")))?;
        let zone_name = zone
            .iana_name()
            .map_or_else(|| format!("UTC{}", zone.to_offset(now)), str::to_owned);
        Ok(Period {
            bounds: (start(from)?, start(after)?),
            from,
            to,
            zone,
            zone_name,
        })
    }

    /// The day of an instant.
    fn day_of(&self, at: u64) -> Date {
        i64::try_from(at)
            .ok()
            .and_then(|at| Timestamp::from_millisecond(at).ok())
            .map_or(self.from, |at| at.to_zoned(self.zone.clone()).date())
    }
}

/// The bounds of the days `since` to `until`, in milliseconds, the end excluded: what a list of
/// pull requests is kept to, read as a period is.
pub(crate) fn days(since: Option<&str>, until: Option<&str>) -> Result<(u64, u64), String> {
    let asked = Asked {
        from: since.map(str::to_owned),
        to: until.map(str::to_owned),
        ..Asked::default()
    };
    Period::of(&asked)
        .map(|period| period.bounds)
        .map_err(|failure| failure.message)
}

/// This machine's part: the sources of `projects` that are not in `have`, then what it holds.
async fn part(
    daemon: &Arc<Daemon>,
    projects: &[Project],
    bounds: (u64, u64),
    have: &HashSet<(String, String)>,
    bots: Bots<'_>,
) -> Part {
    let mut part = Part::default();
    let read = at_once(
        projects
            .iter()
            .map(|project| sources::of_project(daemon, project, bounds, have)),
    )
    .await;
    for one in read {
        part.add(one, None);
    }
    let names: BTreeSet<&str> = projects.iter().map(|p| p.name.as_str()).collect();
    match own::read(daemon, &names, bounds, bots) {
        Ok(read) => {
            part.lines.extend(read.lines);
            part.people.extend(read.people);
            part.not_read
                .extend(read.notes.into_iter().map(|why| NotRead {
                    source: "Sessions and bots".into(),
                    why,
                    ..NotRead::default()
                }));
        }
        Err(error) => part.not_read.push(NotRead {
            source: "Sessions and bots".into(),
            why: error.to_string(),
            ..NotRead::default()
        }),
    }
    part
}

impl Part {
    /// Adds what `machine` gave (`None`: this one): a line already here is one line, and a source
    /// it read is no longer one that could not be.
    fn add(&mut self, other: Part, machine: Option<&str>) {
        let known: HashSet<String> = self.lines.iter().map(|line| line.id.clone()).collect();
        self.lines.extend(
            other
                .lines
                .into_iter()
                .filter(|line| line.kind != Kind::Unknown && !known.contains(&line.id))
                .map(|mut line| {
                    // Where a pull request was read says nothing; where a session is, does.
                    if matches!(line.kind, Kind::Session | Kind::Task | Kind::Decision) {
                        line.machine = machine.map(str::to_owned);
                    }
                    line
                }),
        );
        self.people.extend(other.people);
        self.read.extend(other.read.iter().cloned());
        self.not_read.retain(|gone| {
            let (Some(project), Some(key)) = (&gone.project, &gone.key) else {
                return true;
            };
            !other.read.iter().any(|(p, k)| p == project && k == key)
        });
        for mut gone in other.not_read {
            // The same source refused to both: said once.
            let twice = gone.key.is_some()
                && self
                    .not_read
                    .iter()
                    .any(|said| said.project == gone.project && said.key == gone.key);
            if !twice {
                gone.machine = machine.map(str::to_owned).or(gone.machine);
                self.not_read.push(gone);
            }
        }
    }

    /// As JSON that fits what a link carries: the oldest lines are left out past it, said.
    fn fitted(mut self) -> Value {
        self.lines.sort_by_key(|line| line.at);
        loop {
            let said = json!(self);
            if self.lines.is_empty() || said.to_string().len() <= MOST_BYTES {
                return said;
            }
            let left = self.lines.len().div_ceil(4);
            self.lines.drain(..left);
            self.not_read.retain(|gone| gone.source != LINES);
            self.not_read.push(NotRead {
                source: LINES.into(),
                why: "it has more than one answer carries: its oldest are left out, take a \
                      shorter period"
                    .into(),
                ..NotRead::default()
            });
        }
    }
}

/// How a machine's lines are named in what could not be read.
const LINES: &str = "Lines";

/// `done.show`.
pub async fn call(daemon: Arc<Daemon>, method: &str, params: Value) -> Result<Value, Failure> {
    match method {
        "done.show" => {
            let asked: Asked = match params {
                Value::Null => Asked::default(),
                params => serde_json::from_value(params)?,
            };
            show(&daemon, asked).await
        }
        method => Err(Failure::new(
            "unknown-method",
            format!("unknown method `{method}`"),
        )),
    }
}

async fn show(daemon: &Arc<Daemon>, mut asked: Asked) -> Result<Value, Failure> {
    let period = Period::of(&asked)?;
    let bot = match &asked.bot {
        None => None,
        Some(named) => match crate::bots::find(daemon, named) {
            Ok(bot) => Some(bot),
            // Its tasks and its scope are its machine's: the whole read is made there.
            Err(missing) => {
                let elsewhere = crate::link::bots_elsewhere(daemon).into_iter().find(|bot| {
                    bot["id"] == named.as_str()
                        || bot["name"]
                            .as_str()
                            .is_some_and(|name| name.eq_ignore_ascii_case(named.trim()))
                });
                let Some(elsewhere) = elsewhere else {
                    return Err(missing);
                };
                asked.bot = elsewhere["id"].as_str().map(str::to_owned);
                asked.from = Some(period.from.to_string());
                asked.to = Some(period.to.to_string());
                asked.zone = period.zone.iana_name().map(str::to_owned);
                let machine = elsewhere["machine"].as_str().unwrap_or_default();
                return crate::across::done_there(daemon, machine, &json!({"show": asked}))
                    .await
                    .map_err(|why| Failure::new("unavailable", why));
            }
        },
    };
    let scope = match (&asked.project, &bot) {
        (Some(project), Some(bot)) if !bot.scope.covers(project) => {
            return Err(Failure::refused(format!(
                "{project} is not in the scope of {} ({})",
                bot.name,
                bot.scope.said()
            )));
        }
        (Some(project), _) => Scope::Projects(vec![project.clone()]),
        (None, Some(bot)) => bot.scope.clone(),
        (None, None) => Scope::All,
    };
    let here: Vec<Project> = projects::usable(daemon)
        .unwrap_or_default()
        .into_iter()
        .filter(|project| scope.covers(&project.name))
        .collect();
    let elsewhere = crate::link::projects_elsewhere(daemon);
    if let Some(project) = &asked.project
        && here.is_empty()
        && !elsewhere
            .iter()
            .any(|machine| machine.projects.iter().any(|(name, _)| name == project))
    {
        // The file of one that is here and cannot be used says why.
        projects::load_project(daemon, project)?;
    }
    let bots = match &bot {
        Some(bot) => Bots::One(bot),
        None => Bots::Any {
            all: asked.project.is_none(),
        },
    };
    let mut all = part(daemon, &here, period.bounds, &HashSet::new(), bots).await;
    let mut names: BTreeSet<String> = here.iter().map(|p| p.name.clone()).collect();
    let remotes = remotes_of(&here).await;
    for machine in elsewhere {
        // A project of the same name whose repositories lead elsewhere is another project.
        let shared: Vec<String> = machine
            .projects
            .iter()
            .filter(|(name, _)| scope.covers(name))
            .filter(|(name, theirs)| {
                remotes
                    .get(name)
                    .is_none_or(|ours| ours.is_empty() || theirs.is_empty() || ours == theirs)
            })
            .map(|(name, _)| name.clone())
            .collect();
        let asks_bots = bot.is_none() && machine.has_bots;
        if shared.is_empty() && !asks_bots {
            continue;
        }
        names.extend(shared.iter().cloned());
        let ask = Ask {
            from: period.bounds.0,
            to: period.bounds.1,
            projects: shared,
            have: all.read.clone(),
            all: matches!(bots, Bots::Any { all: true }),
        };
        let answer = match machine.off {
            Some(why) => Err(why),
            None => crate::across::done_there(daemon, &machine.name, &json!({"part": ask}))
                .await
                .and_then(|said| {
                    serde_json::from_value::<Part>(said)
                        .map_err(|_| format!("{} answered what is not known here", machine.name))
                }),
        };
        match answer {
            Ok(part) => all.add(part, Some(&machine.name)),
            Err(why) => all.not_read.push(NotRead {
                source: "What its sessions and its bots did".into(),
                machine: Some(machine.name),
                why,
                ..NotRead::default()
            }),
        }
    }
    answered(daemon, &asked, &period, bot.as_ref(), names, all)
}

/// The remotes each of `projects` is told apart by.
async fn remotes_of(projects: &[Project]) -> BTreeMap<String, Vec<String>> {
    let projects = projects.to_vec();
    crate::timings::spawn_blocking(move || {
        projects
            .into_iter()
            .map(|project| {
                let remotes = crate::link::remotes_here(&project);
                (project.name, remotes)
            })
            .collect()
    })
    .await
    .unwrap_or_default()
}

/// What another machine asks: its part, or the whole read of a bot of this machine.
pub(crate) async fn serve(daemon: &Arc<Daemon>, asked: &Value) -> Result<Value, String> {
    if asked.get("show").is_some() {
        let asked: Asked = serde_json::from_value(asked["show"].clone())
            .map_err(|_| "it asks what this version does not know".to_owned())?;
        // Only of a bot that is here: it is never sent on.
        if let Some(bot) = &asked.bot {
            crate::bots::find(daemon, bot).map_err(|failure| failure.message)?;
        }
        return show(daemon, asked).await.map_err(|failure| failure.message);
    }
    let ask: Ask = serde_json::from_value(asked["part"].clone())
        .map_err(|_| "it asks what this version does not know".to_owned())?;
    let projects: Vec<Project> = projects::usable(daemon)
        .unwrap_or_default()
        .into_iter()
        .filter(|project| ask.projects.contains(&project.name))
        .collect();
    let have = ask.have.into_iter().collect();
    let bots = Bots::Any { all: ask.all };
    Ok(part(daemon, &projects, (ask.from, ask.to), &have, bots)
        .await
        .fitted())
}

/// The totals of `lines`.
fn totals(lines: &[&Line]) -> Value {
    let count = |kind: Kind| lines.iter().filter(|line| line.kind == kind).count();
    json!({
        "pulls": count(Kind::Pull),
        "tickets_closed": count(Kind::TicketClosed),
        "tickets_moved": count(Kind::TicketMoved),
        "seconds": lines.iter().filter_map(|line| line.seconds).sum::<u64>(),
        "commits": count(Kind::Commit),
        "sessions": count(Kind::Session),
        "tasks": count(Kind::Task),
        "decisions": count(Kind::Decision),
    })
}

/// A group of the answer: a day, or a ticket.
struct Group<'a> {
    /// The day, or the ticket with its project; empty for the lines of no ticket.
    key: String,
    name: String,
    url: Option<String>,
    lines: Vec<&'a Line>,
}

/// The lines by day, or by ticket: those of a ticket where its first line falls, those of none
/// last.
fn grouped<'a>(
    daemon: &Daemon,
    by_ticket: bool,
    period: &Period,
    lines: &[&'a Line],
) -> Vec<Group<'a>> {
    let mut groups: Vec<Group<'a>> = Vec::new();
    for line in lines {
        let key = match (by_ticket, &line.ticket) {
            (false, _) => period.day_of(line.at).to_string(),
            (true, Some(ticket)) => format!("{}/{ticket}", line.project),
            (true, None) => String::new(),
        };
        match groups.iter_mut().find(|group| group.key == key) {
            Some(group) => group.lines.push(line),
            None => {
                let (name, url) = match (by_ticket, &line.ticket) {
                    (true, Some(ticket)) => titled(daemon, lines, &line.project, ticket),
                    (true, None) => ("No ticket".to_owned(), None),
                    (false, _) => (key.clone(), None),
                };
                groups.push(Group {
                    key,
                    name,
                    url,
                    lines: vec![line],
                });
            }
        }
    }
    groups.sort_by_key(|group| by_ticket && group.key.is_empty());
    groups
}

/// A ticket with its title and its page: as a line of the tracker says it, else as Flottille last
/// read it, else its key alone.
fn titled(
    daemon: &Daemon,
    lines: &[&Line],
    project: &str,
    ticket: &str,
) -> (String, Option<String>) {
    let of_tracker = |line: &&&Line| {
        matches!(
            line.kind,
            Kind::TicketClosed | Kind::TicketMoved | Kind::Time
        ) && line.project == project
            && line.ticket.as_deref() == Some(ticket)
    };
    if let Some(line) = lines.iter().find(of_tracker) {
        return (format!("{ticket} {}", line.what), line.url.clone());
    }
    let key = ticket.trim_start_matches('#');
    match daemon.read(|store| store.item_by_key(project, "ticket", None, key)) {
        Ok(Some(item)) => (format!("{ticket} {}", item.title), item.url),
        _ => (ticket.to_owned(), None),
    }
}

/// The answer: what was asked, the totals, the lines in their groups, who is seen in the period,
/// what could not be read, and the whole as Markdown.
fn answered(
    daemon: &Daemon,
    asked: &Asked,
    period: &Period,
    bot: Option<&flottille_core::bot::Bot>,
    projects: BTreeSet<String>,
    mut all: Part,
) -> Result<Value, Failure> {
    all.lines.sort_by(|a, b| (a.at, &a.id).cmp(&(b.at, &b.id)));
    let people = People::of(
        all.lines
            .iter()
            .flat_map(|line| line.who.iter().chain(&line.by))
            .chain(&all.people),
    );
    let mut not_read = std::mem::take(&mut all.not_read);
    let by = asked
        .by
        .as_deref()
        .map(str::trim)
        .filter(|by| !by.is_empty());
    let one = match by {
        None => None,
        Some(by) => Some(people.named(by).map_err(Failure::refused)?),
    };
    let mut lines: Vec<&Line> = all.lines.iter().collect();
    if let Some(one) = one {
        let unsaid = lines
            .iter()
            .filter(|line| line.who.as_ref().is_none_or(|who| !who.is_said()))
            .count();
        lines.retain(|line| {
            one.is_some() && line.who.as_ref().and_then(|who| people.number(who)) == one
        });
        if one.is_none() {
            not_read.push(NotRead {
                source: "This person".into(),
                why: format!(
                    "nobody seen in this period is {}",
                    by.unwrap_or_default().escape_debug()
                ),
                ..NotRead::default()
            });
        }
        if unsaid > 0 {
            not_read.push(NotRead {
                source: "Whose they are".into(),
                why: format!(
                    "{unsaid} of the lines of everyone say no one: they are not among these"
                ),
                ..NotRead::default()
            });
        }
    }
    let totals = totals(&lines);
    let count = lines.len();
    let seen: Vec<&people::Person> = {
        let mut numbers: Vec<usize> = all
            .lines
            .iter()
            .filter_map(|line| people.number(line.who.as_ref()?))
            .collect();
        numbers.sort_unstable();
        numbers.dedup();
        numbers.iter().map(|at| &people.all()[*at]).collect()
    };
    let of = said::Of {
        period,
        project: asked.project.as_deref(),
        bot: bot.map(|bot| bot.name.as_str()),
        person: one.map(|one| match one {
            Some(at) => people.all()[at].said(),
            None => by.unwrap_or_default().to_owned(),
        }),
        several: projects.len() > 1,
        by_ticket: asked.by_ticket,
        people: &people,
    };
    loop {
        let groups = grouped(daemon, asked.by_ticket, period, &lines);
        let apart = people.apart();
        let markdown = said::markdown(&of, &totals, &groups, &not_read, &apart);
        let answer = json!({
            "from": period.from.to_string(),
            "to": period.to.to_string(),
            "zone": period.zone_name,
            "project": asked.project,
            "bot": bot.map(|bot| json!({"id": bot.id, "name": bot.name})),
            "projects": projects,
            "by": one.flatten().map(|at| people.all()[at].id.clone()),
            "by_ticket": asked.by_ticket,
            "totals": totals,
            "said": said::totals_said(&totals),
            "groups": groups.iter().map(|group| json!({
                "key": group.key,
                "name": group.name,
                "url": group.url,
                "lines": group.lines.iter()
                    .map(|line| line_json(line, period, &people))
                    .collect::<Vec<_>>(),
            })).collect::<Vec<_>>(),
            "people": seen.iter().map(|person| person.to_json()).collect::<Vec<_>>(),
            "apart": apart,
            "not_read": not_read,
            "markdown": markdown,
        });
        if lines.is_empty() || answer.to_string().len() <= MOST_BYTES {
            return Ok(answer);
        }
        // The totals stay those of the whole period.
        lines.drain(..lines.len().div_ceil(4));
        not_read.retain(|gone| gone.source != LINES);
        not_read.push(NotRead {
            source: LINES.into(),
            why: format!(
                "the newest {} of {count} are shown, the totals count them all: take a shorter \
                 period",
                lines.len()
            ),
            ..NotRead::default()
        });
    }
}

/// A line as a client shows it: who as they are named, whatever the source.
fn line_json(line: &Line, period: &Period, people: &People) -> Value {
    let named = |who: &Option<Who>| {
        let person = people.person(who.as_ref()?)?;
        Some(json!({"id": person.id, "name": person.said()}))
    };
    json!({
        "id": line.id,
        "kind": line.kind,
        "at": line.at,
        "day": period.day_of(line.at).to_string(),
        "who": named(&line.who),
        "by": named(&line.by),
        "what": line.what,
        "detail": line.detail,
        "ticket": line.ticket,
        "url": line.url,
        "project": line.project,
        "repository": line.repository,
        "seconds": line.seconds,
        "agent": line.agent,
        "machine": line.machine,
    })
}

/// What an agent asks with `project {"action": "done"}`.
#[derive(Debug, Default)]
pub struct Told {
    pub project: Option<String>,
    pub from: Option<String>,
    pub to: Option<String>,
    pub by: Option<String>,
    pub by_ticket: bool,
}

/// `project {"action": "done"}`: a session reads its project's, a bot its scope's or one project
/// of it. A read of everything: it disturbs no session and asks nothing.
pub async fn tool(
    daemon: &Arc<Daemon>,
    grant: &crate::mcp::Grant,
    told: Told,
) -> Result<String, Outcome> {
    let is_bot = crate::bots::is_bot(daemon, &grant.agent);
    if !is_bot && told.project.is_some() {
        return Err(Outcome::Refused(
            "refused: only a bot names a project to project done: yours is the one you work in"
                .into(),
        ));
    }
    let asked = Asked {
        project: match is_bot {
            true => told.project,
            false => Some(grant.place.project.clone()),
        },
        bot: is_bot.then(|| grant.agent.clone()),
        from: told.from,
        to: told.to,
        by: told.by,
        by_ticket: told.by_ticket,
        zone: None,
    };
    match show(daemon, asked).await {
        Ok(answer) => Ok(answer["markdown"].as_str().unwrap_or_default().to_owned()),
        Err(failure) if failure.code == "refused" => {
            Err(Outcome::Refused(format!("refused: {}", failure.message)))
        }
        Err(failure) => Err(Outcome::Failed(failure.message)),
    }
}
