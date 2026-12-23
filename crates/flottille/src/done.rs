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

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::sync::{Arc, LazyLock, Mutex, PoisonError};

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

/// How many calls these reads make at once, whatever the projects, the repositories and the clients.
const AT_ONCE: usize = 6;
/// How long what the forges, the trackers and the other machines said of a period is kept: grouping
/// it or keeping one person of it asks nothing again. One that lacks a source is kept less.
const KEPT_MS: u64 = 5 * 60_000;
const LACKING_MS: u64 = 60_000;
/// How many periods are kept.
const KEPT: usize = 16;
/// The longest period one read takes, in days.
const MOST_DAYS: i32 = 366;
/// The most of an answer, in bytes: it fits what a link to another machine carries.
const MOST_BYTES: usize = 900_000;

static CALLS: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(AT_ONCE);

/// `call`, one of the `AT_ONCE` made at a time. A call to a forge, a tracker or a remote, never
/// what waits on others.
pub(crate) async fn one<F: Future>(call: F) -> F::Output {
    let _turn = CALLS.acquire().await;
    call.await
}

/// The results of `futures`, in their order, all going on together: what each calls takes its turn
/// ([`one`]).
pub(crate) async fn at_once<F: Future>(futures: impl Iterator<Item = F>) -> Vec<F::Output> {
    futures::future::join_all(futures).await
}

/// What a source said that never changes, kept for the daemon's life by what was asked: a failure
/// is not kept.
pub(crate) struct Memo<V>(LazyLock<Mutex<HashMap<String, V>>>);

impl<V: Clone> Memo<V> {
    pub(crate) const fn new() -> Memo<V> {
        Memo(LazyLock::new(|| Mutex::new(HashMap::new())))
    }

    /// The answer kept for `asked`, else `call`'s, which takes its turn ([`one`]).
    pub(crate) async fn of(
        &self,
        asked: &str,
        call: impl Future<Output = Result<V, String>>,
    ) -> Result<V, String> {
        self.of_if(asked, |_| true, call).await
    }

    /// The same, an answer `keeps` refuses not kept: it may be another later.
    pub(crate) async fn of_if(
        &self,
        asked: &str,
        keeps: impl FnOnce(&V) -> bool,
        call: impl Future<Output = Result<V, String>>,
    ) -> Result<V, String> {
        let known = |kept: &Mutex<HashMap<String, V>>| {
            let kept = kept.lock().unwrap_or_else(PoisonError::into_inner);
            kept.get(asked).cloned()
        };
        if let Some(known) = known(&self.0) {
            return Ok(known);
        }
        let said = one(call).await?;
        if !keeps(&said) {
            return Ok(said);
        }
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(asked.to_owned(), said.clone());
        Ok(said)
    }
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

impl Line {
    /// What makes it the same thing as another line: its id, which a page or a commit has alone. A
    /// move Flottille saw says the ticket's number, which each project has its own of.
    fn one_thing(&self) -> (String, String) {
        let project = match self.id.starts_with(own::SEEN) {
            true => self.project.clone(),
            false => String::new(),
        };
        (project, self.id.clone())
    }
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

/// The same reason for several sources of one project is one line that names them all.
fn said_once(all: Vec<NotRead>) -> Vec<NotRead> {
    let mut said: Vec<NotRead> = Vec::new();
    for gone in all {
        match said.iter_mut().find(|other| {
            (&other.project, &other.machine, &other.why)
                == (&gone.project, &gone.machine, &gone.why)
        }) {
            Some(other) => {
                let mut letters = gone.source.chars();
                let first = letters.next().map(|letter| letter.to_ascii_lowercase());
                other.source.push_str(", ");
                other.source.extend(first.into_iter().chain(letters));
            }
            None => said.push(gone),
        }
    }
    said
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
    /// Its bots' tasks are asked: not when one bot's are, which are its own machine's.
    bots: bool,
    /// Every project is asked: the bots' tasks of no known project, and the global decisions, too.
    all: bool,
}

/// Whose tasks and decisions are read beside the projects'.
#[derive(Clone, Copy)]
enum Bots<'a> {
    /// None: they are another machine's to say.
    No,
    /// Every bot's, those of the projects read alone unless `all`.
    Any { all: bool },
    /// One bot's: whatever the project, or those of the one project named.
    One {
        bot: &'a flottille_core::bot::Bot,
        named: bool,
    },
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
    by: Option<By>,
    /// The lines of one ticket together, rather than those of one day.
    by_ticket: bool,
    /// The zone the days are in; the machine's when left out.
    zone: Option<String>,
    /// Read again what is kept of it.
    fresh: bool,
    /// The view that asks: its last read replaces the one before, which is dropped.
    view: Option<String>,
}

/// Whose work is asked: a name as someone writes it, or a person an answer said (`people`), whom a
/// period with nothing of theirs still knows.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(untagged)]
enum By {
    Named(String),
    Known(Who),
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

/// The bounds of the days `since` to `until`, in milliseconds, the end excluded, and
/// as they are said: what a list of pull requests is kept to, read as a period is.
pub(crate) fn days(
    since: Option<&str>,
    until: Option<&str>,
) -> Result<((u64, u64), String), String> {
    let asked = Asked {
        from: since.map(str::to_owned),
        to: until.map(str::to_owned),
        ..Asked::default()
    };
    Period::of(&asked)
        .map(|period| {
            (
                period.bounds,
                format!("from {} to {}", period.from, period.to),
            )
        })
        .map_err(|failure| failure.message)
}

/// What the sources of `projects` that are not in `have` say.
async fn sources_part(
    daemon: &Arc<Daemon>,
    projects: &[Project],
    bounds: (u64, u64),
    have: &HashSet<(String, String)>,
) -> Part {
    let names: BTreeSet<String> = projects.iter().map(|p| p.name.clone()).collect();
    let seen = {
        let daemon = daemon.clone();
        crate::timings::spawn_blocking(move || own::seen_moves(&daemon, &names, bounds)).await
    };
    let seen = seen.ok().and_then(Result::ok).unwrap_or_default();
    let read = at_once(projects.iter().map(|project| {
        let seen = seen.get(&project.name).map_or(&[][..], Vec::as_slice);
        sources::of_project(daemon, project, bounds, have, seen)
    }))
    .await;
    let mut part = Part::default();
    for one in read {
        part.add(one, None);
    }
    part
}

/// What this machine's store holds for `projects` and `bots`.
fn own_part(
    daemon: &Daemon,
    projects: &BTreeSet<&str>,
    bounds: (u64, u64),
    bots: Bots<'_>,
) -> Part {
    let not_read = |why: String| NotRead {
        source: "Sessions and bots".into(),
        why,
        ..NotRead::default()
    };
    match own::read(daemon, projects, bounds, bots) {
        Ok(read) => Part {
            lines: read.lines,
            people: read.people,
            not_read: read.notes.into_iter().map(not_read).collect(),
            read: Vec::new(),
        },
        Err(error) => Part {
            not_read: vec![not_read(error.to_string())],
            ..Part::default()
        },
    }
}

impl Part {
    /// Whether a source or a machine gave nothing.
    fn lacks(&self) -> bool {
        self.not_read
            .iter()
            .any(|gone| gone.key.is_some() || gone.machine.is_some())
    }

    /// Calls each project as `name` does: a machine may have the same one under another name.
    fn renamed(mut self, name: impl Fn(&str) -> String) -> Part {
        for line in self
            .lines
            .iter_mut()
            .filter(|line| !line.project.is_empty())
        {
            line.project = name(&line.project);
        }
        for project in self
            .not_read
            .iter_mut()
            .filter_map(|gone| gone.project.as_mut())
        {
            *project = name(project);
        }
        for (project, _) in &mut self.read {
            *project = name(project);
        }
        self
    }

    /// Adds what `machine` gave (`None`: this one): a line already here is one line, and a source
    /// it read is no longer one that could not be.
    fn add(&mut self, other: Part, machine: Option<&str>) {
        // What Flottille saw stood in for a tracker this one read.
        let stood_in: HashSet<&String> = self
            .not_read
            .iter()
            .filter(|gone| gone.key.as_deref() == Some("tickets"))
            .filter_map(|gone| gone.project.as_ref())
            .filter(|project| {
                other
                    .read
                    .iter()
                    .any(|(of, key)| of == *project && key == "tickets")
            })
            .collect();
        self.lines
            .retain(|line| !(line.id.starts_with(own::SEEN) && stood_in.contains(&line.project)));
        let mut known: HashSet<(String, String)> = self.lines.iter().map(Line::one_thing).collect();
        self.lines.extend(
            other
                .lines
                .into_iter()
                .filter(|line| line.kind != Kind::Unknown && known.insert(line.one_thing()))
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
            viewed(&daemon, asked).await
        }
        method => Err(Failure::new(
            "unknown-method",
            format!("unknown method `{method}`"),
        )),
    }
}

/// The read each view waits for: dropped when the view asks another.
type Views = HashMap<String, tokio::sync::oneshot::Sender<()>>;
static VIEWS: LazyLock<Mutex<Views>> = LazyLock::new(Mutex::default);

/// [`show`], until the view that asked asks something else.
async fn viewed(daemon: &Arc<Daemon>, asked: Asked) -> Result<Value, Failure> {
    let Some(view) = asked.view.clone() else {
        return show(daemon, asked, None).await;
    };
    let (this, replaced) = tokio::sync::oneshot::channel();
    let before = {
        let mut views = VIEWS.lock().unwrap_or_else(PoisonError::into_inner);
        views.retain(|_, read| !read.is_closed());
        views.insert(view, this)
    };
    tokio::select! {
        answer = show(daemon, asked, before) => answer,
        _ = replaced => Err(Failure::new("replaced", "another read took its place")),
    }
}

/// What the forges, the trackers and the machines said of a period, without what this machine's
/// store holds, which is read each time.
struct Gathered {
    part: Part,
    /// The projects read, and those of this machine among them.
    names: BTreeSet<String>,
    here: BTreeSet<String>,
    at: u64,
}

type Gathering = futures::future::BoxFuture<'static, Arc<Gathered>>;

/// What is kept of a period of a scope, and the read of it going on, which every client that wants
/// it waits for: it is dropped with the last of them.
#[derive(Default)]
struct Slot {
    kept: Option<Arc<Gathered>>,
    going: Option<futures::future::WeakShared<Gathering>>,
}

static SLOTS: LazyLock<Mutex<HashMap<String, Slot>>> = LazyLock::new(Mutex::default);

/// What [`gather`] gives, as kept unless `fresh`. `before`, the read the asking view waited for, is
/// let go once this one is joined: it may be the same.
async fn gathered(
    daemon: &Arc<Daemon>,
    wanted: Wanted,
    fresh: bool,
    before: Option<tokio::sync::oneshot::Sender<()>>,
) -> Arc<Gathered> {
    use futures::FutureExt as _;
    let key = format!("{wanted:?}");
    let now = flottille_core::store::now_ms();
    let going = {
        let mut slots = SLOTS.lock().unwrap_or_else(PoisonError::into_inner);
        let old = |kept: &Gathered| {
            let most = match kept.part.lacks() {
                true => LACKING_MS,
                false => KEPT_MS,
            };
            now >= kept.at + most
        };
        for slot in slots.values_mut() {
            slot.kept.take_if(|kept| old(kept));
        }
        slots.retain(|of, slot| {
            *of == key
                || slot.kept.is_some()
                || slot
                    .going
                    .as_ref()
                    .is_some_and(|read| read.upgrade().is_some())
        });
        if slots.len() > KEPT {
            let oldest = slots
                .iter()
                .filter(|(of, _)| **of != key)
                .min_by_key(|(_, slot)| slot.kept.as_ref().map_or(now, |kept| kept.at))
                .map(|(of, _)| of.clone());
            oldest.and_then(|of| slots.remove(&of));
        }
        let slot = slots.entry(key.clone()).or_default();
        if !fresh && let Some(kept) = &slot.kept {
            return kept.clone();
        }
        match slot.going.as_ref().and_then(|going| going.upgrade()) {
            Some(going) => going,
            None => {
                let daemon = daemon.clone();
                // The daemon's own reads for GitHub's reserve: a long period never takes what is
                // left for the agents and the user.
                let read = async move {
                    let read = crate::forge::budget::counted("done", true, gather(&daemon, wanted));
                    Arc::new(read.await)
                };
                let going = read.boxed().shared();
                slot.going = going.downgrade();
                going
            }
        }
    };
    drop(before);
    let read = going.await;
    let mut slots = SLOTS.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(slot) = slots.get_mut(&key) {
        slot.kept = Some(read.clone());
        slot.going = None;
    }
    read
}

/// What is gathered: a period of a scope, `named` when it is one project's, `bots` when every bot's
/// tasks are asked.
#[derive(Debug)]
struct Wanted {
    bounds: (u64, u64),
    scope: Scope,
    named: bool,
    bots: bool,
}

/// Reads the sources of the scope here, then asks each other machine for its part.
async fn gather(daemon: &Arc<Daemon>, wanted: Wanted) -> Gathered {
    let Wanted {
        bounds,
        scope,
        named,
        bots,
    } = wanted;
    let at = flottille_core::store::now_ms();
    let (projects, invalid) = projects_of(daemon, |name| scope.covers(name));
    let mut all = sources_part(daemon, &projects, bounds, &HashSet::new()).await;
    all.not_read.extend(invalid);
    let here: BTreeSet<String> = projects.iter().map(|p| p.name.clone()).collect();
    let mut names = here.clone();
    // Each project known so far by the remotes it is told apart by.
    let mut known: Vec<(String, Vec<String>)> = remotes_of(&projects).await.into_iter().collect();
    for machine in crate::link::projects_elsewhere(daemon) {
        // Its name there, and here.
        let mut shared: Vec<(String, String)> = Vec::new();
        for (theirs, remotes) in machine.projects {
            let same = known
                .iter()
                .find(|(_, ours)| !remotes.is_empty() && *ours == remotes)
                .map(|(name, _)| name.clone());
            let ours = match same {
                Some(ours) => ours,
                None if !scope.covers(&theirs) => continue,
                None if !names.contains(&theirs) => theirs.clone(),
                // Another project of that name, as far as anyone can tell.
                None if named => {
                    all.not_read.push(NotRead {
                        project: Some(theirs),
                        source: "The project of that name".into(),
                        machine: Some(machine.name.clone()),
                        why: "its repositories lead elsewhere, or have no remote: nothing says \
                              it is the same project"
                            .into(),
                        key: None,
                    });
                    continue;
                }
                None => format!("{theirs} ({})", machine.name),
            };
            if names.insert(ours.clone()) {
                known.push((ours.clone(), remotes));
            }
            shared.push((theirs, ours));
        }
        let asks_bots = bots && machine.has_bots;
        if shared.is_empty() && !asks_bots {
            continue;
        }
        let theirs = |ours: &str| {
            let found = shared.iter().find(|(_, name)| name == ours);
            found.map(|(theirs, _)| theirs.clone())
        };
        let ask = Ask {
            from: bounds.0,
            to: bounds.1,
            projects: shared.iter().map(|(theirs, _)| theirs.clone()).collect(),
            have: all
                .read
                .iter()
                .filter_map(|(ours, key)| Some((theirs(ours)?, key.clone())))
                .collect(),
            bots,
            all: bots && !named,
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
            Ok(part) => {
                let part = part.renamed(|theirs| {
                    let found = shared.iter().find(|(name, _)| name == theirs);
                    found.map_or_else(|| theirs.to_owned(), |(_, ours)| ours.clone())
                });
                all.add(part, Some(&machine.name));
            }
            Err(why) => all.not_read.push(NotRead {
                source: "What its sessions and its bots did".into(),
                machine: Some(machine.name),
                why,
                ..NotRead::default()
            }),
        }
    }
    Gathered {
        part: all,
        names,
        here,
        at,
    }
}

/// The projects of this machine `keeps` wants, and those whose file cannot be used, said.
fn projects_of(daemon: &Daemon, keeps: impl Fn(&str) -> bool) -> (Vec<Project>, Vec<NotRead>) {
    match projects::files(daemon) {
        Ok(files) => (
            files
                .projects
                .into_iter()
                .filter(|project| keeps(&project.name))
                .collect(),
            files
                .invalid
                .into_iter()
                .filter(|invalid| keeps(&invalid.name))
                .map(|invalid| NotRead {
                    source: "The project's file".into(),
                    why: format!("{}: {}", invalid.file(), invalid.message),
                    project: Some(invalid.name),
                    ..NotRead::default()
                })
                .collect(),
        ),
        Err(why) => (
            Vec::new(),
            vec![NotRead {
                source: "The projects' files".into(),
                why,
                ..NotRead::default()
            }],
        ),
    }
}

async fn show(
    daemon: &Arc<Daemon>,
    mut asked: Asked,
    before: Option<tokio::sync::oneshot::Sender<()>>,
) -> Result<Value, Failure> {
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
                drop(before);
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
    if let Some(project) = &asked.project
        && !crate::link::projects_elsewhere(daemon)
            .iter()
            .any(|machine| machine.projects.iter().any(|(name, _)| name == project))
    {
        // The file of one that is here and cannot be used says why.
        projects::load_project(daemon, project)?;
    }
    let named = asked.project.is_some();
    let wanted = Wanted {
        bounds: period.bounds,
        scope,
        named,
        bots: bot.is_none(),
    };
    let gathered = gathered(daemon, wanted, asked.fresh, before).await;
    let mut all = gathered.part.clone();
    let own = {
        let (daemon, bot, here) = (daemon.clone(), bot.clone(), gathered.here.clone());
        let bounds = period.bounds;
        crate::timings::spawn_blocking(move || {
            let here = here.iter().map(String::as_str).collect();
            let bots = match &bot {
                Some(bot) => Bots::One { bot, named },
                None => Bots::Any { all: !named },
            };
            own_part(&daemon, &here, bounds, bots)
        })
        .await
        .map_err(|error| Failure::new("unavailable", error.to_string()))?
    };
    all.add(own, None);
    let names = gathered.names.clone();
    answered(
        daemon,
        &asked,
        &period,
        bot.as_ref(),
        names,
        gathered.at,
        all,
    )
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
        return viewed(daemon, asked)
            .await
            .map_err(|failure| failure.message);
    }
    let ask: Ask = serde_json::from_value(asked["part"].clone())
        .map_err(|_| "it asks what this version does not know".to_owned())?;
    let (projects, invalid) = projects_of(daemon, |name| {
        ask.projects.iter().any(|asked| asked == name)
    });
    let have = ask.have.into_iter().collect();
    let bounds = (ask.from, ask.to);
    let reads = sources_part(daemon, &projects, bounds, &have);
    let mut part = crate::forge::budget::counted("done", true, reads).await;
    part.not_read.extend(invalid);
    let own = {
        let daemon = daemon.clone();
        let bots = match ask.bots {
            true => Bots::Any { all: ask.all },
            false => Bots::No,
        };
        crate::timings::spawn_blocking(move || {
            let names = projects.iter().map(|p| p.name.as_str()).collect();
            own_part(&daemon, &names, bounds, bots)
        })
        .await
        .map_err(|error| error.to_string())?
    };
    part.add(own, None);
    Ok(part.fitted())
}

/// The totals of `lines`: a ticket moved, or closed, several times is one ticket.
fn totals(lines: &[&Line]) -> Value {
    let tickets = |kind: Kind| {
        let of = lines.iter().filter(|line| line.kind == kind);
        let tickets: HashSet<_> = of.map(|line| (&line.project, &line.ticket)).collect();
        tickets.len()
    };
    let count = |kind: Kind| lines.iter().filter(|line| line.kind == kind).count();
    json!({
        "pulls": count(Kind::Pull),
        "tickets_closed": tickets(Kind::TicketClosed),
        "tickets_moved": tickets(Kind::TicketMoved),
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
    read_at: u64,
    mut all: Part,
) -> Result<Value, Failure> {
    all.lines.sort_by(|a, b| (a.at, &a.id).cmp(&(b.at, &b.id)));
    let people = People::of(
        all.lines
            .iter()
            .flat_map(|line| line.who.iter().chain(&line.by))
            .chain(&all.people)
            // Someone an answer said, with all it knew of them, whatever this period says.
            .chain(match &asked.by {
                Some(By::Known(who)) => Some(who),
                _ => None,
            }),
    );
    let mut not_read = said_once(std::mem::take(&mut all.not_read));
    let one = match &asked.by {
        Some(By::Named(name)) if name.trim().is_empty() => None,
        None => None,
        Some(By::Known(who)) => Some(people.number(who)),
        Some(By::Named(name)) => Some(people.named(name).map_err(Failure::refused)?),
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
        if unsaid > 0 {
            not_read.push(NotRead {
                source: "Authors".into(),
                why: match unsaid {
                    1 => "1 line has no known author: it is not counted here".into(),
                    n => format!("{n} lines have no known author: they are not counted here"),
                },
                ..NotRead::default()
            });
        }
    }
    let person = one.map(|one| match (one, &asked.by) {
        (Some(at), _) => people.all()[at].said(),
        (None, Some(By::Named(name))) => name.trim().to_owned(),
        (None, _) => "this person".to_owned(),
    });
    let nothing = lines
        .is_empty()
        .then(|| match (&person, one, not_read.is_empty()) {
            (Some(name), Some(None), _) => format!("Nobody seen in this period is called {name}."),
            (Some(name), _, true) => format!("Nothing by {name} in this period."),
            (Some(name), _, false) => format!("Nothing by {name} in what could be read."),
            (None, _, true) => "Nothing was done in this period.".to_owned(),
            (None, _, false) => "Nothing was found in what could be read.".to_owned(),
        });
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
        person,
        nothing: nothing.as_deref(),
        several: projects.len() > 1,
        by_ticket: asked.by_ticket,
        age: flottille_core::store::now_ms().saturating_sub(read_at),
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
            "by": one.flatten().map(|at| people.all()[at].to_json()),
            "by_ticket": asked.by_ticket,
            "totals": totals,
            "said": nothing.is_none().then(|| said::totals_said(&totals)),
            "nothing": nothing,
            "read_at": read_at,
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
    /// Past what is kept.
    pub fresh: bool,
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
        by: told.by.map(By::Named),
        by_ticket: told.by_ticket,
        fresh: told.fresh,
        ..Asked::default()
    };
    match show(daemon, asked, None).await {
        Ok(answer) => Ok(answer["markdown"].as_str().unwrap_or_default().to_owned()),
        Err(failure) if failure.code == "refused" => {
            Err(Outcome::Refused(format!("refused: {}", failure.message)))
        }
        Err(failure) => Err(Outcome::Failed(failure.message)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    #[tokio::test]
    async fn six_calls_are_made_at_once_whatever_asks_them() {
        static NOW: AtomicUsize = AtomicUsize::new(0);
        static MOST: AtomicUsize = AtomicUsize::new(0);
        let call = || {
            one(async {
                MOST.fetch_max(NOW.fetch_add(1, Ordering::SeqCst) + 1, Ordering::SeqCst);
                tokio::time::sleep(std::time::Duration::from_millis(5)).await;
                NOW.fetch_sub(1, Ordering::SeqCst);
            })
        };
        // Projects, their repositories, their commits.
        at_once((0..4).map(|_| at_once((0..4).map(|_| at_once((0..4).map(|_| call())))))).await;
        assert_eq!(MOST.load(Ordering::SeqCst), AT_ONCE);
    }

    #[tokio::test]
    async fn an_answer_that_never_changes_is_asked_once_and_a_failure_again() {
        let kept: Memo<u32> = Memo::new();
        assert!(kept.of("a", async { Err("no".to_owned()) }).await.is_err());
        assert_eq!(kept.of("a", async { Ok(1) }).await, Ok(1));
        assert_eq!(kept.of("a", async { Ok(2) }).await, Ok(1));
    }

    #[test]
    fn two_projects_tickets_of_one_number_are_two() {
        let part = |project: &str| Part {
            lines: vec![Line {
                id: format!("{}#7:closed:1", own::SEEN),
                kind: Kind::TicketClosed,
                ticket: Some("#7".into()),
                project: project.into(),
                ..Line::default()
            }],
            ..Part::default()
        };
        let mut all = part("api");
        all.add(part("web"), None);
        assert_eq!(all.lines.len(), 2);
        // Another machine calls `api` by another name.
        all.add(part("server-api").renamed(|_| "api".into()), Some("server"));
        assert_eq!(all.lines.len(), 2);
        let lines: Vec<&Line> = all.lines.iter().collect();
        assert_eq!(totals(&lines)["tickets_closed"], 2);
    }

    #[tokio::test]
    async fn what_may_still_change_is_asked_again() {
        let kept: Memo<bool> = Memo::new();
        let keeps = |came: &bool| *came;
        assert_eq!(kept.of_if("a", keeps, async { Ok(false) }).await, Ok(false));
        assert_eq!(kept.of_if("a", keeps, async { Ok(true) }).await, Ok(true));
        assert_eq!(kept.of_if("a", keeps, async { Ok(false) }).await, Ok(true));
    }

    #[test]
    fn a_ticket_moved_twice_is_one_ticket() {
        let line = |kind: Kind, ticket: &str| Line {
            kind,
            ticket: Some(ticket.into()),
            project: "app".into(),
            ..Line::default()
        };
        let lines = [
            line(Kind::TicketMoved, "ABC-1"),
            line(Kind::TicketMoved, "ABC-1"),
            line(Kind::TicketMoved, "ABC-2"),
            line(Kind::TicketClosed, "ABC-1"),
        ];
        let totals = totals(&lines.iter().collect::<Vec<_>>());
        assert_eq!(totals["tickets_moved"], 2);
        assert_eq!(totals["tickets_closed"], 1);
    }
}
