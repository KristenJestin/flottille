//! The items (`docs/items.md`): every pull request and every ticket of a project, read by the
//! daemon on its own, incrementally, from the forges and the tracker the project declares, and
//! kept in the store. A round of a source asks only what changed since its cursor (with an
//! overlap), compares it with what is stored, and emits what happened (`item.*`); the first round
//! of a source stores without emitting. Rounds come every minute while a window is connected and
//! every five otherwise (`daemon.toml`), a source that fails waits twice as long each time, and
//! nothing is read of a project that declares nothing.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use flottille_core::declared::ProjectTracker;
use flottille_core::item::{Check, Cursor, Filter, Item};
use flottille_core::project::Project;
use flottille_core::store::now_ms;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::daemon::Daemon;
use crate::forge::{self, Checkout};
use crate::projects::{self, Failure};
use crate::tickets;

/// How far before its cursor a round asks again: what changed while the last round ran, and a
/// forge's clock a little behind ours, are not missed. What it reads again unchanged emits
/// nothing.
pub const OVERLAP_MS: u64 = 5 * 60_000;
/// The longest wait between two rounds of a source that keeps failing, unless its rhythm is
/// longer.
const LONGEST_MS: u64 = 16 * 60_000;
/// How long a source fails before the agents that follow something there are told.
const UNREADABLE_MS: u64 = 30 * 60_000;
/// The rhythm when the configuration says none: minutes between two rounds.
const WINDOW_MINUTES: u64 = 1;
const MINUTES: u64 = 5;
/// How many new comments or reviews one event says at most.
const SAID: usize = 5;
/// What an event shows of a comment.
const EXCERPT_CHARS: usize = 200;

/// A comment or a review a round read, as an event says it.
#[derive(Clone, Debug, PartialEq)]
pub struct Said {
    pub author: String,
    /// What the author is named by besides their display name (`forge::Comment::handle`).
    pub handle: Option<String>,
    pub bot: bool,
    /// Posted by an agent of Flottille (`docs/forges.md`, "What Flottille posts is recorded").
    pub by_agent: bool,
    /// The id the forge gives the comment, and when it was written, to tell it by the record of
    /// what was posted (`posts`).
    pub id: Option<String>,
    pub at: Option<u64>,
    pub state: Option<String>,
    pub excerpt: String,
    /// The whole text, without the mark of Flottille: what an item's detail shows.
    pub body: String,
}

impl Said {
    pub fn of(comment: &forge::Comment) -> Said {
        let (text, by_agent) = comment.unmarked();
        Said {
            author: comment.author.clone(),
            handle: comment.handle.clone(),
            bot: comment.bot,
            by_agent,
            id: comment.id.clone(),
            at: comment.at,
            state: comment.state.clone(),
            excerpt: excerpt(text),
            body: text.to_owned(),
        }
    }

    /// As an item's `details.discussion` keeps it: `kind` is `comment` or `review`.
    fn in_discussion(&self, kind: &str) -> Value {
        json!({"kind": kind, "author": self.author, "bot": self.bot, "by_agent": self.by_agent,
            "state": self.state, "body": tickets::cut(&self.body, tickets::COMMENT_CHARS)})
    }

    fn to_json(&self) -> Value {
        let mut said = json!({"author": self.author, "bot": self.bot, "by_agent": self.by_agent,
            "state": self.state, "excerpt": self.excerpt});
        if let Some(handle) = &self.handle {
            said["handle"] = json!(handle);
        }
        said
    }
}

/// A text on one line, cut.
pub fn excerpt(text: &str) -> String {
    let line = text.split_whitespace().collect::<Vec<_>>().join(" ");
    match line.chars().count() > EXCERPT_CHARS {
        true => format!("{}…", line.chars().take(EXCERPT_CHARS).collect::<String>()),
        false => line,
    }
}

/// An item as a round read it, with its comments and reviews, whose newest an event says.
#[derive(Clone, Debug)]
pub struct Fetched {
    pub item: Item,
    pub comments: Vec<Said>,
    pub reviews: Vec<Said>,
    /// When it was made, when its source says it: one seen first after the first round but made
    /// before it was not opened since (a list cut at its cap shows it late).
    pub created_at: Option<u64>,
    /// Its checks, reviews and comments were read; a listed one keeps those stored.
    pub detailed: bool,
    /// Who merged it, when the forge's read of the pull request says it (`gh pr view`): the
    /// history of the item need not be read to say who made a merge (`who`).
    pub merged_by: Option<String>,
}

impl Fetched {
    /// An item stored that its forge or tracker no longer has, or that left the repository: it
    /// is closed, and says so.
    pub fn removed(mut item: Item) -> Fetched {
        item.state = "closed".into();
        item.details["removed"] = json!(true);
        Fetched {
            item,
            comments: Vec::new(),
            reviews: Vec::new(),
            created_at: None,
            detailed: true,
            merged_by: None,
        }
    }

    fn open(&self) -> bool {
        matches!(self.item.state.as_str(), "open" | "draft")
    }
}

/// What one list of a source found: the items with their cheap fields, what it could not read
/// (a cap), and whether its items have details to read one by one.
pub struct Listing {
    pub items: Vec<Fetched>,
    /// It stopped at its cap: what is past it was not listed.
    pub cut: bool,
    pub note: Option<String>,
    pub details: bool,
    /// What the developer log says of the read, a line each (`docs/developer.md`): Jira's
    /// searches, how many each found.
    pub log: Vec<Value>,
}

/// A time a source says, as milliseconds: RFC 3339 (with an offset written `+0000` too, as Jira
/// writes it), or milliseconds already (Bitbucket Data Center).
pub fn time_ms(text: &str) -> Option<u64> {
    if !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit()) {
        return text.parse().ok();
    }
    crate::session_read::form(text).or_else(|| {
        // `…+0000`: the offset without its colon.
        let (head, offset) = text.split_at_checked(text.len().checked_sub(5)?)?;
        let (sign, digits) = offset.split_at_checked(1)?;
        (["+", "-"].contains(&sign) && digits.bytes().all(|b| b.is_ascii_digit()))
            .then(|| format!("{head}{sign}{}:{}", &digits[..2], &digits[2..]))
            .and_then(|fixed| crate::session_read::form(&fixed))
    })
}

/// An item's `updated_at` as it is stored: RFC 3339 in UTC, with its milliseconds when it has
/// some (a change within the same second is a change), so that the store sorts by it; a time it
/// cannot read is kept as it was said.
fn normalized(text: &str) -> String {
    let Some(ms) = time_ms(text) else {
        return text.to_owned();
    };
    let shown = crate::session_read::shown_date(ms);
    match ms % 1000 {
        0 => shown,
        millis => format!("{}.{millis:03}Z", shown.trim_end_matches('Z')),
    }
}

/// How many items one write keeps: a round that fails keeps what it read before.
const BATCH: usize = 25;
/// How often a source's open items are compared with its open list, at most: what the search of
/// what changed never shows again (an issue deleted or transferred) is found this way.
const SWEEP_MS: u64 = 60 * 60_000;
/// How many rounds read again a change that GitHub's page says and its detail does not yet: what
/// never agrees is then left as it was read.
const LATE_ROUNDS: u32 = 3;
/// Where the details of a pull request read with no check, right after its head changed, say that
/// its checks are awaited: `since` when, and how many `reads` found none.
const AWAITED: &str = "checks_awaited";
/// How long after such a head was read its checks are asked for the first time; each read that
/// finds none waits twice as long as the one before (1, 2, 4 and 8 minutes after the head).
const AWAITED_FIRST_MS: u64 = 60_000;
/// How many reads find none before it is taken for a repository without CI, and how long after the
/// head at most, but for the first: a rhythm slower than this asks once.
const AWAITED_READS: u64 = 4;
const AWAITED_MS: u64 = 15 * 60_000;
/// How long a subscription waits for a round running to store its live read: a tool call answers
/// promptly, and that round stores a read of its own.
const LIVE_WAIT: Duration = Duration::from_secs(3);

/// Each project's sources, as `Store::retain_items` takes them.
type Declared = Vec<(String, Vec<[String; 4]>)>;
/// The rhythm read, with the time its file was changed then.
type Rhythm = (Option<std::time::SystemTime>, (u64, u64));

/// What the daemon keeps of the items in memory: the rounds running, the windows connected, and
/// whom each source is signed in as.
#[derive(Default)]
pub struct Items {
    /// One round of a project at a time, each holding the count of what wrote under it (rounds,
    /// live reads): a live read taken without it knows whether one wrote since.
    rounds: crate::locks::Lock<HashMap<String, Arc<tokio::sync::Mutex<u64>>>>,
    windows: AtomicUsize,
    /// Whom a forge says the user is, by host, once it said it.
    me: crate::locks::Lock<HashMap<String, String>>,
    /// The sources of each project at the last poll: their items are forgotten once they go.
    sources: crate::locks::Lock<Option<Declared>>,
    /// `daemon.toml`'s rhythm, with the time its file was changed: read again when it changes.
    rhythm: crate::locks::Lock<Option<Rhythm>>,
    /// When each source's open items were last compared with its open list (`SWEEP_MS`).
    swept: crate::locks::Lock<HashMap<String, u64>>,
    /// What each source of GitHub said of its last change at its last complete round.
    marks: crate::locks::Lock<HashMap<String, Mark>>,
    /// Since when each source that fails has failed, by source (`source_key`).
    failing: crate::locks::Lock<HashMap<String, u64>>,
    /// The pull requests whose checks could not be read again, said once each.
    unread_checks: crate::locks::Lock<std::collections::HashSet<String>>,
    /// Why a source cannot tell which of its items are the user's, by source (`source_key`), as
    /// its last round found: `items.list` says it of each source.
    mine_unknown: crate::locks::Lock<HashMap<String, String>>,
    /// Rung when items were stored or the user was learned: what blocks a session may have
    /// changed with no event (a reviewer asked or withdrawn), which `blocked` and
    /// `task_doing` read again.
    pub stored: tokio::sync::watch::Sender<()>,
}

/// The last change of a source of GitHub that is stored.
#[derive(Clone)]
struct Mark {
    /// Its page's (`forge::shared::Page`), when every change it says is stored.
    etag: Option<String>,
    /// The newest change under which all is stored.
    newest: String,
    /// Since when more changed than its page says, until GitHub's search surely lists it all.
    behind: Option<u64>,
    /// The changes its page says that were read as they were before, each with how many times.
    late: HashMap<Change, u32>,
}

/// One that a page says changed: its number and when.
type Change = (u64, Option<String>);

/// A source of a project, as the maps of [`Items`] know it.
fn source_key(project: &str, kind: &str, target: &str) -> String {
    format!("{project}\t{kind}\t{target}")
}

/// Whether `key`, a source or a run followed (its subscription), whose read at `at` failed or not
/// (`fails`), has failed for so long that what follows it is told: a blip wakes nobody.
pub(crate) fn fails_for_long(daemon: &Daemon, key: String, fails: bool, at: u64) -> bool {
    let mut failing = daemon.items.failing.lock().unwrap();
    if !fails {
        failing.remove(&key);
        return false;
    }
    at >= *failing.entry(key).or_insert(at) + UNREADABLE_MS
}

/// Says that `key` cannot tell the user's items, and why, or that it can.
fn know_mine(daemon: &Daemon, key: String, unknown: Option<String>) {
    let mut known = daemon.items.mine_unknown.lock().unwrap();
    match unknown {
        Some(why) => known.insert(key, why),
        None => known.remove(&key),
    };
}

/// A window connected to the daemon (`events.watch {client: "window"}`): while one is, the rounds
/// come at the window's rhythm. Dropped when its connection closes.
pub struct Window(Arc<Daemon>);

pub fn window(daemon: &Arc<Daemon>) -> Window {
    daemon.items.windows.fetch_add(1, Ordering::SeqCst);
    Window(daemon.clone())
}

impl Drop for Window {
    fn drop(&mut self) {
        self.0.items.windows.fetch_sub(1, Ordering::SeqCst);
    }
}

/// A source of a project: a repository's forge for its pull requests, or its tracker.
#[derive(Clone, Debug)]
enum Source {
    Pulls(Checkout),
    Tickets(ProjectTracker),
}

impl Source {
    fn kind(&self) -> &'static str {
        match self {
            Source::Pulls(_) => "pull",
            Source::Tickets(_) => "ticket",
        }
    }

    fn target(&self) -> String {
        match self {
            Source::Pulls(checkout) => checkout.path.clone(),
            Source::Tickets(_) => "tracker".into(),
        }
    }

    /// The path of the repository its items are of: a Jira work item is of none.
    fn repository(&self) -> String {
        match self {
            Source::Pulls(checkout) => checkout.path.clone(),
            Source::Tickets(ProjectTracker::Github { repository }) => repository.clone(),
            Source::Tickets(ProjectTracker::Jira { .. }) => String::new(),
        }
    }

    /// Whether it is read on GitHub, whose limit its rounds then keep to (`forge::budget`).
    fn on_github(&self) -> bool {
        self.name() == "github"
    }

    fn name(&self) -> &'static str {
        match self {
            Source::Pulls(checkout) => match checkout.declared.as_ref().map(forge::Forge::from) {
                Some(forge::Forge::Bitbucket { .. }) => "bitbucket",
                _ => "github",
            },
            Source::Tickets(tracker) => tracker.kind(),
        }
    }
}

/// The sources a project declares: nothing is read for a repository with no forge, nor for a
/// project with no tracker.
fn sources_of(project: &Project) -> Vec<Source> {
    let mut sources: Vec<Source> = project
        .repositories
        .iter()
        .filter(|r| r.forge.is_some())
        .map(|r| {
            Source::Pulls(Checkout {
                path: r.path.clone(),
                folder: match r.path.as_str() {
                    "." => project.folder.clone(),
                    path => project.folder.join(path),
                },
                remote: r.remote.clone(),
                declared: r.forge.clone(),
            })
        })
        .collect();
    sources.extend(project.tracker.clone().map(Source::Tickets));
    sources
}

/// The rhythm, from `daemon.toml`'s `[items]`: the minutes between two rounds while a window is
/// connected, and otherwise.
fn rhythm(daemon: &Daemon) -> (u64, u64) {
    let file = daemon.paths.config.join("daemon.toml");
    let changed = std::fs::metadata(&file).and_then(|m| m.modified()).ok();
    let mut kept = daemon.items.rhythm.lock().unwrap();
    if let Some((at, rhythm)) = *kept
        && at == changed
    {
        return rhythm;
    }
    let rhythm = read_rhythm(&file);
    *kept = Some((changed, rhythm));
    rhythm
}

fn read_rhythm(file: &std::path::Path) -> (u64, u64) {
    let Ok(text) = std::fs::read_to_string(file) else {
        return (WINDOW_MINUTES, MINUTES);
    };
    let read = |document: &toml_edit::DocumentMut, key: &str, default: u64| {
        document
            .get("items")
            .and_then(|items| items.get(key))
            .and_then(|value| value.as_integer())
            .and_then(|minutes| u64::try_from(minutes).ok())
            .filter(|minutes| *minutes > 0)
            .unwrap_or(default)
    };
    match text.parse::<toml_edit::DocumentMut>() {
        Ok(document) => (
            read(&document, "window_minutes", WINDOW_MINUTES),
            read(&document, "minutes", MINUTES),
        ),
        Err(error) => {
            eprintln!(
                "flottille daemon: {}: {error}; the items are read at their default rhythm",
                file.display()
            );
            (WINDOW_MINUTES, MINUTES)
        }
    }
}

/// How long a source waits after a round: its rhythm, doubled for each round that failed in a row.
fn wait_ms(every_ms: u64, failures: u32) -> u64 {
    (every_ms << failures.min(8)).min(LONGEST_MS.max(every_ms))
}

/// Starts the rounds whose time has come (from the sweep), and forgets the items of the sources
/// and projects that are gone.
pub fn poll(daemon: &Arc<Daemon>) {
    if std::env::var_os("FLOTTILLE_TEST_NO_FETCH").is_some_and(|v| !v.is_empty()) {
        static SAID: std::sync::Once = std::sync::Once::new();
        SAID.call_once(|| {
            eprintln!("flottille daemon: FLOTTILLE_TEST_NO_FETCH is set: no item is read");
        });
        return;
    }
    let all = projects::all(daemon);
    let declared: Declared = all
        .iter()
        .map(|project| {
            let sources = sources_of(project)
                .iter()
                .map(|s| {
                    [
                        s.kind().to_owned(),
                        s.target(),
                        s.name().to_owned(),
                        s.repository(),
                    ]
                })
                .collect();
            (project.name.clone(), sources)
        })
        .collect();
    let changed = daemon.items.sources.lock().unwrap().as_ref() != Some(&declared);
    if changed {
        let kept: Vec<_> = declared
            .iter()
            .filter(|(_, sources)| !sources.is_empty())
            .cloned()
            .collect();
        match daemon.write_all(|store| Ok(((), store.retain_items(&kept)?))) {
            Ok(_) => {
                undeclared(daemon, &declared);
                *daemon.items.sources.lock().unwrap() = Some(declared);
            }
            Err(error) => eprintln!("flottille daemon: items: {error}"),
        }
    }
    let (window, idle) = rhythm(daemon);
    let every_ms = match daemon.items.windows.load(Ordering::SeqCst) {
        0 => idle,
        _ => window,
    } * 60_000;
    let now = now_ms();
    for project in all {
        let sources = sources_of(&project);
        if sources.is_empty() {
            continue;
        }
        let cursors = daemon
            .read(|store| store.cursors(&project.name))
            .unwrap_or_default();
        let due: Vec<Source> = sources
            .into_iter()
            .filter(|source| !(source.on_github() && forge::budget::until().is_some()))
            .filter(|source| {
                let cursor = cursors
                    .iter()
                    .find(|c| c.kind == source.kind() && c.target == source.target());
                cursor.and_then(|c| c.round_at).is_none_or(|at| {
                    now >= at + wait_ms(every_ms, cursor.map_or(0, |c| c.failures))
                })
            })
            .collect();
        if due.is_empty() {
            continue;
        }
        let lock = lock_of(daemon, &project.name);
        let Ok(mut held) = lock.try_lock_owned() else {
            continue;
        };
        *held += 1;
        let daemon = daemon.clone();
        tokio::spawn(async move {
            round(&daemon, &project, &due, false).await;
            // Removed while its round wrote: what it wrote goes at the next sweep.
            if !projects::exists(&daemon, &project.name) {
                *daemon.items.sources.lock().unwrap() = None;
            }
            drop(held);
        });
    }
}

/// What subscriptions follow in a repository or a tracker no project declares any more: no round
/// will read it, which their agents are told once.
fn undeclared(daemon: &Arc<Daemon>, declared: &Declared) {
    let mut gone: Vec<(String, &str, String)> = crate::subscriptions::all(daemon)
        .iter()
        .filter_map(|subscription| {
            let kind = match subscription.source.as_str() {
                "forge" | crate::subscriptions::RUN => "pull",
                crate::subscriptions::TICKETS => "ticket",
                _ => return None,
            };
            let project = subscription.target["project"].as_str()?;
            let repository = subscription.target["repository"].as_str().unwrap_or("");
            let read = declared.iter().any(|(name, sources)| {
                name == project
                    && sources.iter().any(|[of, target, _, _]| {
                        of == kind && (kind == "ticket" || target == repository)
                    })
            });
            (!read).then(|| (project.to_owned(), kind, repository.to_owned()))
        })
        .collect();
    gone.sort();
    gone.dedup();
    for (project, kind, repository) in gone {
        let why = match kind {
            "pull" => "its repository is no longer declared in the project",
            _ => "the project no longer declares its tracker",
        };
        let of = (kind, repository.as_str());
        crate::subscriptions::source_read(daemon, &project, of, Some(why), true);
    }
}

fn lock_of(daemon: &Daemon, project: &str) -> Arc<tokio::sync::Mutex<u64>> {
    daemon
        .items
        .rounds
        .lock()
        .unwrap()
        .entry(project.to_owned())
        .or_default()
        .clone()
}

/// A round of each of `sources`, one after the other: one that fails stops none of the others.
/// The agents its events are delivered to are rung once, at its end: one wake for the round.
/// `now`, the user asked for it: everything is read, whatever the daemon keeps of GitHub.
async fn round(daemon: &Arc<Daemon>, project: &Project, sources: &[Source], now: bool) {
    let _held = crate::subscriptions::Round::hold(daemon, &project.name);
    if now {
        forge::shared::wrote();
    }
    for source in sources {
        source_round(daemon, project, source, now).await;
    }
}

/// A source ready to read.
enum Reader {
    Pulls(forge::Pulls),
    Tickets(tickets::Tickets),
}

impl Reader {
    async fn open(project: &Project, source: &Source, now: bool) -> Result<Reader, String> {
        match source {
            Source::Pulls(checkout) => forge::Pulls::open(checkout, now).await.map(Reader::Pulls),
            Source::Tickets(_) => tickets::Tickets::open(project, now)
                .await
                .map(Reader::Tickets),
        }
    }

    /// What changed last in the source, asked for free while nothing did: GitHub's alone.
    async fn page(&self, kind: &str) -> Result<Option<forge::shared::Page>, String> {
        match self.history_forge() {
            Some(found @ forge::Forge::GitHub { .. }) => forge::shared::page(found, kind).await,
            _ => Ok(None),
        }
    }

    /// One of GitHub's, which its page says changed at `updated_at`.
    async fn one(&self, number: u64, updated_at: Option<&str>) -> Result<Option<Fetched>, String> {
        match self {
            Reader::Pulls(pulls) => pulls.one(number, updated_at).await,
            Reader::Tickets(tickets) => tickets.one(number).await,
        }
    }

    async fn list(&self, since: Option<u64>, now: u64, stored: &[Item]) -> Result<Listing, String> {
        match self {
            Reader::Pulls(pulls) => {
                let since = since.map(crate::session_read::shown_date);
                pulls.list(since.as_deref(), stored).await
            }
            Reader::Tickets(tickets) => tickets.list(since, now, stored).await,
        }
    }

    async fn detail(&self, fetched: &mut Fetched) -> Result<bool, String> {
        match self {
            Reader::Pulls(pulls) => pulls.detail(fetched).await,
            Reader::Tickets(tickets) => tickets.detail(fetched).await,
        }
    }

    /// The stored open items its open list no longer holds, each read alone.
    async fn swept(&self, stored: &[Item], listed: &[Fetched]) -> Result<Vec<Fetched>, String> {
        match self {
            Reader::Pulls(pulls) => pulls.swept(stored, listed).await,
            Reader::Tickets(tickets) => tickets.swept(stored, listed).await,
        }
    }

    /// The forge whose history says who made a change; none for Jira, whose `acli` gives none.
    fn history_forge(&self) -> Option<&forge::Forge> {
        match self {
            Reader::Pulls(pulls) => Some(pulls.forge()),
            Reader::Tickets(tickets) => tickets.forge(),
        }
    }

    /// The forge whose user `mine` is said of, when it can say it.
    fn forge(&self) -> Option<&forge::Forge> {
        match self {
            Reader::Pulls(pulls) if pulls.knows_me() => Some(pulls.forge()),
            Reader::Pulls(_) => None,
            Reader::Tickets(tickets) => tickets.forge(),
        }
    }
}

/// Whom `found` says the user is, asked again while it has not said it.
pub(crate) async fn me_of(daemon: &Daemon, found: &forge::Forge) -> Option<String> {
    let host = match found {
        forge::Forge::GitHub { .. } => flottille_core::declared::GITHUB.to_owned(),
        forge::Forge::Bitbucket { host, .. } => host.clone(),
    };
    let known = daemon.items.me.lock().unwrap().get(&host).cloned();
    if known.is_some() {
        return known;
    }
    let me = forge::me(found).await;
    if let Some(me) = &me {
        daemon.items.me.lock().unwrap().insert(host, me.clone());
        daemon.items.stored.send_replace(());
    }
    me
}

/// Whom the forge of `item` says the user is, as a round last asked it; none before one did, and
/// for Jira, which says no one.
fn me_known(daemon: &Daemon, item: &Item) -> Option<String> {
    let host = match item.source.as_str() {
        "github" => flottille_core::declared::GITHUB.to_owned(),
        "bitbucket" => item
            .url
            .as_deref()?
            .split_once("://")?
            .1
            .split('/')
            .next()?
            .to_owned(),
        _ => return None,
    };
    daemon.items.me.lock().unwrap().get(&host).cloned()
}

/// Whom the forges said the user is, each forge's: what tells the user apart from the others a
/// pull request or a ticket names (`blocked`).
pub(crate) fn me_names(daemon: &Daemon) -> Vec<String> {
    daemon.items.me.lock().unwrap().values().cloned().collect()
}

/// Whether `item` was opened by, or is assigned to, `me`.
fn mine_of(item: &Item, me: &str) -> bool {
    item.author.as_deref() == Some(me) || item.assignees.iter().any(|a| a == me)
}

/// Says in `new`, just read, whether its checks are awaited: it is open and has none, and its head
/// is not `old`'s, or `old`'s were awaited already. The forge makes them some time after a push.
fn await_checks(old: Option<&Item>, new: &mut Item, at: u64) {
    let awaited = match old {
        Some(old) if old.details["head_commit"] == new.details["head_commit"] => {
            old.details.get(AWAITED).cloned()
        }
        _ => Some(json!({"since": at, "reads": 0})),
    };
    let waits = new.kind == "pull"
        && new.checks.is_empty()
        && matches!(new.state.as_str(), "open" | "draft");
    let Some(details) = new.details.as_object_mut() else {
        return;
    };
    match awaited.filter(|_| waits) {
        Some(awaited) => details.insert(AWAITED.into(), awaited),
        None => details.remove(AWAITED),
    };
}

/// Whether the awaited checks of `item` are to be asked for at `at`: spaced and bounded, unless
/// the user asks (`now`), which waits for no spacing.
fn awaited_due(item: &Item, at: u64, now: bool) -> bool {
    let awaited = &item.details[AWAITED];
    let (Some(since), Some(reads)) = (awaited["since"].as_u64(), awaited["reads"].as_u64()) else {
        return false;
    };
    let waited = at.saturating_sub(since);
    item.checks.is_empty()
        && reads < AWAITED_READS
        && (reads == 0 || waited <= AWAITED_MS)
        && (now || waited >= AWAITED_FIRST_MS << reads)
}

/// Reads again the checks of an open pull request whose CI still runs, or whose checks are awaited
/// (`await_checks`), in the round started at `at`: they move without it. Nothing changes when
/// there is nothing to read, or when the read failed, which is said once for the pull request and
/// tried again at the next round.
/// What waits for GitHub's limit is an error: it is read later.
async fn checks_now(
    daemon: &Daemon,
    reader: &Reader,
    item: &mut Item,
    (at, now): (u64, bool),
) -> Result<(), String> {
    let Reader::Pulls(pulls) = reader else {
        return Ok(());
    };
    let running = item.checks.iter().any(|c| c.state == "pending");
    let awaited = awaited_due(item, at, now);
    if !(running || awaited) || !matches!(item.state.as_str(), "open" | "draft") {
        return Ok(());
    }
    let Ok(number) = item.key.parse::<u64>() else {
        return Ok(());
    };
    let which = format!("{}\t{}\t{}", item.project, item.repository, item.key);
    match pulls.checks(number, item.updated_at.as_deref()).await {
        Ok(checks) => {
            daemon.items.unread_checks.lock().unwrap().remove(&which);
            item.checks = checks;
            item.seen_at = at;
        }
        Err(error) if forge::budget::waits(&error) => return Err(error),
        Err(error) => {
            if daemon.items.unread_checks.lock().unwrap().insert(which) {
                eprintln!(
                    "flottille daemon: items of {}: the checks of the pull request #{number} of \
                     {} could not be read: {error}",
                    item.project, item.repository
                );
            }
        }
    }
    if awaited && let Some(details) = item.details.as_object_mut() {
        if !item.checks.is_empty() {
            details.remove(AWAITED);
        } else if !now {
            // A read the user asked for takes none of the daemon's own.
            let reads = details[AWAITED]["reads"].as_u64().unwrap_or_default();
            details[AWAITED]["reads"] = json!(reads + 1);
        }
    }
    Ok(())
}

/// What `page` says changed that is neither stored so nor just `listed`.
fn changed_of(page: &forge::shared::Page, stored: &[Item], listed: &[Fetched]) -> Vec<Change> {
    let holds = |item: &Item, number: &str, at: &Option<String>| {
        let at = at.as_deref().map(normalized);
        at.is_some() && item.key == number && item.updated_at.as_deref().map(normalized) == at
    };
    page.rows
        .iter()
        .filter(|(number, at)| {
            let number = number.to_string();
            !stored.iter().any(|item| holds(item, &number, at))
                && !listed.iter().any(|one| holds(&one.item, &number, at))
        })
        .cloned()
        .collect()
}

/// Reads each of `changed` alone into `items`: one that is there no more is closed. Why some were
/// not read, when some were not: they stop none of the others.
async fn read_changed(
    reader: &Reader,
    changed: &[Change],
    stored: &[Item],
    items: &mut Vec<Fetched>,
) -> Option<String> {
    let mut unread = None;
    for (number, at) in changed {
        let key = number.to_string();
        let read = match reader.one(*number, at.as_deref()).await {
            Ok(Some(read)) => Some(read),
            Ok(None) => stored
                .iter()
                .find(|item| item.key == key)
                .map(|item| Fetched::removed(item.clone())),
            Err(why) => {
                unread = Some(why);
                continue;
            }
        };
        if let Some(read) = read {
            items.retain(|one| one.item.key != key);
            items.push(read);
        }
    }
    unread
}

/// Whether an item needs its details read: one open, or one changed in a round after the first
/// (a first round reads the history's details for the open ones alone), unless what is stored of
/// it was read in full at the same update.
fn wants_detail(old: Option<&Item>, new: &Fetched, first: bool) -> bool {
    (new.open() || !first)
        && old.is_none_or(|old| {
            old.updated_at != new.item.updated_at || old.details.get("comments").is_none()
        })
}

/// The keys of the Jira work items of a project whose comments a subscription waits for. Every
/// work item costs an `acli` call to read its comments, which a tracker of a thousand cannot
/// carry: a round reads those of the ones followed alone.
fn followed_work_items(daemon: &Daemon, project: &str) -> Vec<String> {
    crate::subscriptions::all(daemon)
        .into_iter()
        .filter(|s| {
            s.source == crate::subscriptions::TICKETS
                && s.target["project"] == project
                && s.target["repository"] == ""
                && s.events.iter().any(|e| e == "commented")
        })
        .filter_map(|s| s.target["key"].as_str().map(str::to_owned))
        .collect()
}

/// A listed item that was not read in full keeps what was read in full of it before: its checks
/// and its details, the listed fields over them.
fn keep_details(old: &Item, new: &mut Item) {
    if let (Some(kept), Some(listed)) = (old.details.as_object(), new.details.as_object()) {
        let mut details = kept.clone();
        details.extend(listed.clone());
        new.details = Value::Object(details);
    }
    new.checks = old.checks.clone();
}

/// The cursor after a round that failed, its reading or its writing: it waits twice as long,
/// saying why.
fn failed(cursor: &mut Cursor, problem: String) {
    cursor.failures = cursor.failures.saturating_add(1);
    cursor.problem = Some(problem);
}

/// Writes what a round read so far, with its events, unless the project is gone meanwhile:
/// then nothing of it is kept, and false says to stop. The subscriptions to those items are
/// offered the events once they are stored, and the routines what was heard in them.
fn flush(
    daemon: &Arc<Daemon>,
    project: &str,
    items: &mut Vec<Item>,
    events: &mut Vec<(&'static str, Value)>,
    heard: &mut Vec<crate::routines::events::Heard>,
) -> Result<bool, String> {
    if !projects::exists(daemon, project) {
        items.clear();
        events.clear();
        heard.clear();
        return Ok(false);
    }
    if items.is_empty() && events.is_empty() {
        return Ok(true);
    }
    let (items, events) = (std::mem::take(items), std::mem::take(events));
    daemon
        .write_all(|store| Ok(((), store.put_items(&items, events.clone())?)))
        .map_err(|error| format!("the items could not be stored: {error}"))?;
    crate::subscriptions::items(daemon, project, &items, &events);
    crate::extensions::heard(daemon, &events);
    crate::automatic::heard(daemon, &events);
    crate::routines::events::heard(daemon, project, std::mem::take(heard));
    daemon.items.stored.send_replace(());
    Ok(true)
}

/// The project's round lock, only when no round of the project runs: that round stores a read of
/// its own. Taken before a live read, so that a round neither lands between the read and its
/// write nor is written over by it.
pub fn held_now(daemon: &Daemon, project: &str) -> Option<tokio::sync::OwnedMutexGuard<u64>> {
    let mut held = lock_of(daemon, project).try_lock_owned().ok()?;
    *held += 1;
    Some(held)
}

/// Where the writes of a project stand when a live read starts without its round lock: none
/// while a round runs.
pub struct Before(Option<u64>);

pub fn before_live(daemon: &Daemon, project: &str) -> Before {
    Before(lock_of(daemon, project).try_lock().ok().map(|count| *count))
}

/// The round lock after a live read taken without it (a subscription's, which never waits behind
/// a whole round), waited for `LIVE_WAIT` at most: given only when nothing wrote since `before`,
/// so that the read is the newest and may be stored. Without it, a round running or just run
/// stores what the next ones compare with.
pub async fn held_after(
    daemon: &Daemon,
    project: &str,
    before: Before,
) -> Option<tokio::sync::OwnedMutexGuard<u64>> {
    let lock = lock_of(daemon, project).lock_owned();
    let mut held = tokio::time::timeout(LIVE_WAIT, lock).await.ok()?;
    if before.0 != Some(*held) {
        return None;
    }
    *held += 1;
    Some(held)
}

/// Why the rounds do not see an item yet, said to an agent that subscribes to it.
pub enum Unseen {
    /// Its source had no complete round: the first one stores without an event.
    Source,
    /// It is not stored: the next round stores it without an event.
    Item,
}

pub fn unseen(
    daemon: &Daemon,
    project: &str,
    kind: &str,
    repository: &str,
    key: &str,
) -> Option<Unseen> {
    let target = match kind {
        "ticket" => "tracker",
        _ => repository,
    };
    let read = daemon
        .read(|store| store.cursors(project))
        .unwrap_or_default()
        .iter()
        .any(|c| c.kind == kind && c.target == target && c.first_at.is_some());
    if !read {
        return Some(Unseen::Source);
    }
    let filter = Filter {
        kind: Some(kind.into()),
        repository: Some(repository.into()),
        ..Filter::default()
    };
    let stored = daemon
        .read(|store| store.items(project, &filter))
        .unwrap_or_default()
        .iter()
        .any(|item| item.key == key);
    (!stored).then_some(Unseen::Item)
}

/// Stores what a live read found of one item (`forge show`, `tickets show`, a subscription's
/// first read) with the events a round would emit of it, so that the next round compares with
/// it; called with the project's round lock held since before the read, or given by `held_after`.
/// What a live read does not say (its author, labels and assignees, when it changed, an empty
/// state) is kept, as are the links of its checks. One no round stored yet (made since the last,
/// or too old to be listed) is stored as it was read, once its source had a first round: the next
/// round's events are from what it was then. As in a round, it is opened only when open and not
/// made before that first round.
pub fn put_live(daemon: &Arc<Daemon>, mut fetched: Fetched) {
    know_posts(daemon, &fetched.item.project.clone(), &mut fetched);
    let item = &mut fetched.item;
    // Cut as a round cuts it, so that the next round finds no change of it.
    if let Some(description) = item.details["description"].as_str() {
        let cut = tickets::cut(description, tickets::DESCRIPTION_CHARS);
        item.details["description"] = json!(cut);
    }
    let stored = daemon
        .read(|store| {
            store.items(
                &item.project,
                &Filter {
                    kind: Some(item.kind.clone()),
                    repository: Some(item.repository.clone()),
                    ..Filter::default()
                },
            )
        })
        .unwrap_or_default();
    let seen_at = now_ms();
    item.seen_at = seen_at;
    let Some(old) = stored.into_iter().find(|old| old.key == item.key) else {
        let target = match item.kind.as_str() {
            "ticket" => "tracker".to_owned(),
            _ => item.repository.clone(),
        };
        let first_at = daemon
            .read(|store| store.cursors(&item.project))
            .unwrap_or_default()
            .iter()
            .find(|c| c.kind == item.kind && c.target == target)
            .and_then(|c| c.first_at);
        // A Jira work item whose live read gives no status category says no state.
        let Some(first_at) = first_at.filter(|_| !item.state.is_empty()) else {
            return;
        };
        let made_before = fetched
            .created_at
            .is_some_and(|made| made + OVERLAP_MS < first_at);
        if !made_before {
            await_checks(None, item, seen_at);
        }
        let mut events = match made_before || matches!(item.state.as_str(), "merged" | "closed") {
            true => Vec::new(),
            false => events_of(None, &fetched),
        };
        let mut heard = match made_before {
            true => Vec::new(),
            false => {
                let me = me_known(daemon, &fetched.item);
                crate::routines::events::heard_of(None, &fetched, me.as_deref())
            }
        };
        let project = fetched.item.project.clone();
        if let Err(error) = flush(
            daemon,
            &project,
            &mut vec![fetched.item],
            &mut events,
            &mut heard,
        ) {
            eprintln!("flottille daemon: items of {project}: {error}");
        }
        return;
    };
    item.source = old.source.clone();
    item.author = old.author.clone();
    item.assignees = old.assignees.clone();
    item.labels = old.labels.clone();
    item.updated_at = old.updated_at.clone();
    item.mine = old.mine;
    if item.state.is_empty() {
        item.state = old.state.clone();
    }
    let live = std::mem::take(&mut item.checks);
    keep_details(&old, item);
    // Found, it is no longer removed.
    if let Some(details) = item.details.as_object_mut() {
        details.remove("removed");
    }
    if item.kind == "pull" {
        item.checks = live
            .into_iter()
            .map(|mut check| {
                if check.link.is_none() {
                    let kept = old.checks.iter().find(|c| c.name == check.name);
                    check.link = kept.and_then(|c| c.link.clone());
                }
                check
            })
            .collect();
    }
    await_checks(Some(&old), item, seen_at);
    let mut events = events_of(Some(&old), &fetched);
    // What the user was asked, or told, is heard here: the next round compares with this read,
    // and would find nothing new.
    let me = me_known(daemon, &fetched.item);
    let mut heard = crate::routines::events::heard_of(Some(&old), &fetched, me.as_deref());
    let project = fetched.item.project.clone();
    if let Err(error) = flush(
        daemon,
        &project,
        &mut vec![fetched.item],
        &mut events,
        &mut heard,
    ) {
        eprintln!("flottille daemon: items of {project}: {error}");
    }
}

/// Marks the comments of `fetched` that an agent posted, as Flottille's record of its posts says
/// (`posts`): no text carries a mark any more.
fn know_posts(daemon: &Daemon, project: &str, fetched: &mut Fetched) {
    let item = &fetched.item;
    crate::posts::Known::of(daemon, project, &item.source, &item.repository, &item.key)
        .mark_said(&mut fetched.comments);
}

/// How old what a source read is, from when its last complete round started: `as of 40 s ago`.
pub fn as_of(at: u64) -> String {
    let seconds = now_ms().saturating_sub(at) / 1000;
    match seconds {
        0..60 => format!("as of {seconds} s ago"),
        60..3600 => format!("as of {} min ago", seconds / 60),
        _ => format!("as of {} h ago", seconds / 3600),
    }
}

async fn source_round(daemon: &Arc<Daemon>, project: &Project, source: &Source, now: bool) {
    let (kind, target) = (source.kind(), source.target());
    let mut cursor = daemon
        .read(|store| store.cursors(&project.name))
        .unwrap_or_default()
        .into_iter()
        .find(|c| c.kind == kind && c.target == target)
        .unwrap_or_else(|| Cursor {
            project: project.name.clone(),
            kind: kind.into(),
            target: target.clone(),
            ..Cursor::default()
        });
    cursor.source = source.name().into();
    let started = now_ms();
    let previous = cursor.problem.clone();
    let stored = daemon
        .read(|store| {
            store.items(
                &project.name,
                &Filter {
                    kind: Some(kind.into()),
                    ..Filter::default()
                },
            )
        })
        .unwrap_or_default()
        .into_iter()
        .filter(|item| kind == "ticket" || item.repository == target)
        .collect::<Vec<_>>();
    let who = match source {
        Source::Pulls(_) => "pull requests",
        Source::Tickets(_) => "tickets",
    };
    let outcome = forge::budget::counted(
        who,
        !now,
        read_round(daemon, project, source, &cursor, &stored, (started, now)),
    )
    .await;
    // The runs agents follow in the repository, read with its pull requests, whatever they gave.
    if let Source::Pulls(checkout) = source {
        forge::budget::counted(
            "followed runs",
            !now,
            forge::followed::round(daemon, &project.name, checkout),
        )
        .await;
        // The workflow runs the project's routines wait for, read with them as well.
        forge::budget::counted(
            "routines",
            !now,
            crate::routines::events::workflow_round(daemon, &project.name, checkout),
        )
        .await;
    }
    match outcome {
        // The project went meanwhile: nothing of it is written back.
        Ok(None) => return,
        Ok(Some((note, cut))) => {
            cursor.first_at = cursor.first_at.or(Some(started));
            cursor.cursor = Some(started);
            cursor.failures = 0;
            cursor.problem = None;
            cursor.note = note;
            cursor.cut |= cut;
        }
        // What waits for GitHub's limit is no failure of the source's: it is read later, and the
        // user is told once for all of them.
        Err(problem) if forge::budget::waits(&problem) => {
            cursor.problem = Some(problem).filter(|why| !forge::budget::is_slowed(why));
        }
        Err(problem) => {
            if previous.as_ref() != Some(&problem) {
                eprintln!(
                    "flottille daemon: items of {} ({kind}s of {target}): {problem}",
                    project.name
                );
            }
            // Another failure says nothing of who the user is: what was known stays.
            if problem.starts_with(tickets::MINE_UNKNOWN) {
                let key = source_key(&project.name, kind, &target);
                know_mine(daemon, key, Some(problem.clone()));
            }
            failed(&mut cursor, problem);
        }
    }
    // What subscriptions follow there: read, or not for long enough, a blip waking nobody.
    let fails = cursor.failures > 0;
    let key = source_key(&project.name, kind, &target);
    let long = fails_for_long(daemon, key, fails, started);
    let unreadable = cursor.problem.as_deref().filter(|_| long);
    if !fails || unreadable.is_some() {
        let of = (kind, target.as_str());
        crate::subscriptions::source_read(daemon, &project.name, of, unreadable, false);
    }
    cursor.round_at = Some(started);
    if !projects::exists(daemon, &project.name) {
        return;
    }
    if let Err(error) = daemon.read(|store| store.set_cursor(&cursor)) {
        eprintln!("flottille daemon: items of {}: {error}", project.name);
    }
}

/// Lists what changed since the cursor, reads in full what needs it, and stores it as it goes,
/// so that a round that fails keeps what it read; then the checks of the open pull requests
/// whose CI still runs. The note of what could not be read, and whether the list was cut; none when
/// the project went meanwhile.
async fn read_round(
    daemon: &Arc<Daemon>,
    project: &Project,
    source: &Source,
    cursor: &Cursor,
    stored: &[Item],
    (started, now): (u64, bool),
) -> Result<Option<(Option<String>, bool)>, String> {
    let reader = Reader::open(project, source, now).await?;
    let since = cursor.cursor.map(|at| at.saturating_sub(OVERLAP_MS));
    let first = cursor.cursor.is_none();
    let swept_key = source_key(&project.name, source.kind(), &source.target());
    let sweep = !first
        && daemon
            .items
            .swept
            .lock()
            .unwrap()
            .get(&swept_key)
            .is_none_or(|at| started >= at + SWEEP_MS);
    // Read before the list: what changes after it is the next round's.
    let page = match now {
        true => None,
        false => reader.page(source.kind()).await?,
    };
    let known = daemon.items.marks.lock().unwrap().get(&swept_key).cloned();
    // Why something was not read (it failed, or waits for GitHub's limit), once the rest is stored.
    let mut unread = None;
    let mark;
    let mut listing = match &page {
        Some(page) if !first => {
            // Under the last complete round, less what may have been missed: all is stored.
            let newest = match &known {
                Some(mark) => mark.newest.clone(),
                None => since
                    .map(crate::session_read::shown_date)
                    .unwrap_or_default(),
            };
            let behind = known.as_ref().and_then(|mark| mark.behind);
            let same = known
                .as_ref()
                .is_some_and(|m| m.etag.as_ref() == Some(&page.etag));
            // One stored whole says nothing new, even when all it says changed at one time, as a
            // change made of many at once: nothing tells then whether more changed than it says.
            let covered = same || page.covers(&newest);
            let mut listing = match covered {
                true => Listing {
                    items: Vec::new(),
                    cut: false,
                    note: cursor.note.clone(),
                    details: true,
                    log: Vec::new(),
                },
                // More changed than the page says: listed by GitHub's search, for as long as it
                // may be behind.
                false => reader.list(since, started, stored).await?,
            };
            let mut late = known.map(|mark| mark.late).unwrap_or_default();
            if !same {
                let mut changed = changed_of(page, stored, &listing.items);
                changed.retain(|change| late.get(change).is_none_or(|n| *n < LATE_ROUNDS));
                unread = read_changed(&reader, &changed, stored, &mut listing.items).await;
                // The detail may be said as it was before the change the page says: it is not
                // stored yet, and is read again at the next round.
                let still = changed_of(page, stored, &listing.items);
                late.retain(|change, _| still.contains(change));
                for change in changed.into_iter().filter(|change| still.contains(change)) {
                    *late.entry(change).or_default() += 1;
                }
            }
            let whole = late.values().all(|n| *n >= LATE_ROUNDS);
            let behind = (!covered).then(|| behind.unwrap_or(started));
            mark = Some(match behind {
                Some(at) if started < at + OVERLAP_MS => Mark {
                    etag: None,
                    newest,
                    behind,
                    late,
                },
                _ => Mark {
                    etag: whole.then(|| page.etag.clone()),
                    newest: page.newest.clone(),
                    behind: None,
                    late,
                },
            });
            listing
        }
        _ => {
            // The next round compares the page with what this one stores.
            mark = page.as_ref().map(|page| Mark {
                etag: None,
                newest: page.newest.clone(),
                behind: None,
                late: HashMap::new(),
            });
            reader.list(since, started, stored).await?
        }
    };
    for line in std::mem::take(&mut listing.log) {
        let mut line = line;
        line["agent"] = Value::Null;
        line["project"] = json!(project.name);
        daemon.developer.write("items", line, &[]);
    }
    if sweep {
        match reader.swept(stored, &listing.items).await {
            Ok(swept) => listing.items.extend(swept),
            Err(why) if forge::budget::waits(&why) => unread = Some(why),
            Err(why) => return Err(why),
        }
    }
    // Unknown when the forge cannot say it, or did not this time: then what is stored is kept.
    let knows_me = reader.forge().is_some();
    let me = match reader.forge() {
        Some(found) => me_of(daemon, found).await,
        None => None,
    };
    let unknown = match (&reader, &me) {
        (Reader::Pulls(_), None) if !knows_me => {
            Some("Bitbucket Data Center does not say whom you are signed in as".to_owned())
        }
        (_, None) if knows_me => Some(
            "the forge did not say whom you are signed in as; it is asked again at the next round"
                .to_owned(),
        ),
        _ => None,
    };
    know_mine(daemon, swept_key.clone(), unknown);
    let (mut items, mut events) = (Vec::new(), Vec::new());
    // What happened to the user in them, for the routines that wait for it.
    let mut heard = Vec::new();
    let mut listed_keys = Vec::new();
    let followed = followed_work_items(daemon, &project.name);
    let subscribed = crate::subscriptions::all(daemon);
    for mut fetched in listing.items {
        let item = &mut fetched.item;
        item.project = project.name.clone();
        item.seen_at = started;
        item.updated_at = item.updated_at.as_deref().map(normalized);
        listed_keys.push((item.repository.clone(), item.key.clone()));
        let old = stored
            .iter()
            .find(|s| s.repository == item.repository && s.key == item.key);
        match &me {
            Some(me) => item.mine = mine_of(item, me),
            None if knows_me => item.mine = old.is_some_and(|old| old.mine),
            None => {}
        }
        // A real Jira search prints no `updated` (`acli` refuses it), so the dates never differ:
        // what its window lists (`updated >= "-Nm"`) is what changed since the last round.
        let changed_in_window = fetched.item.source == "jira" && !first;
        if listing.details
            && !fetched.detailed
            && (changed_in_window || wants_detail(old, &fetched, first))
            && (fetched.item.source != "jira" || followed.contains(&fetched.item.key))
        {
            match reader.detail(&mut fetched).await {
                Ok(true) if fetched.detailed => {
                    know_posts(daemon, &project.name, &mut fetched);
                    let comments = fetched.comments.iter().map(|c| c.in_discussion("comment"));
                    let reviews = fetched.reviews.iter().map(|r| r.in_discussion("review"));
                    let said: Vec<Value> = comments.chain(reviews).collect();
                    let older = said.len().saturating_sub(tickets::COMMENTS);
                    fetched.item.details["discussion"] = said[older..].into();
                    fetched.item.details["discussion_older"] = json!(older);
                }
                Ok(true) => {}
                Ok(false) => {
                    let mut gone = Fetched::removed(fetched.item.clone());
                    gone.item.checks = old.map(|o| o.checks.clone()).unwrap_or_default();
                    fetched = gone;
                }
                // Not stored: it still differs from what GitHub says at the next round.
                Err(error) if forge::budget::waits(&error) => {
                    unread = Some(error);
                    continue;
                }
                Err(error) => {
                    flush(daemon, &project.name, &mut items, &mut events, &mut heard)?;
                    return Err(error);
                }
            }
        }
        if let Some(description) = fetched.item.details["description"].as_str() {
            let cut = tickets::cut(description, tickets::DESCRIPTION_CHARS);
            fetched.item.details["description"] = json!(cut);
        }
        if let Some(old) = old
            && !fetched.detailed
        {
            keep_details(old, &mut fetched.item);
        }
        let made_before = fetched
            .created_at
            .zip(cursor.first_at)
            .is_some_and(|(made, first_at)| made + OVERLAP_MS < first_at);
        // Of a first round, or of one listed late, nothing says that it was just pushed to.
        if !first && (old.is_some() || !made_before) {
            await_checks(old, &mut fetched.item, started);
        }
        if old.is_some()
            && !fetched.detailed
            && let Err(why) = checks_now(daemon, &reader, &mut fetched.item, (started, now)).await
        {
            unread = Some(why);
        }
        if !first {
            let mut found: Vec<_> = events_of(old, &fetched)
                .into_iter()
                .filter(|(name, _)| !(*name == "item.opened" && made_before))
                .collect();
            // Read once, for a change someone made; never on a poll that found none, and for an
            // item someone waits for alone: the others' changes need no author.
            if crate::subscriptions::watches(&subscribed, &fetched.item) {
                let item = &fetched.item;
                let made = crate::posts::changes_of(
                    daemon,
                    &project.name,
                    &item.source,
                    &item.repository,
                    &item.key,
                );
                crate::who::attribute(
                    crate::who::Read {
                        forge: reader.history_forge(),
                        number: &fetched.item.key,
                        me: me.as_deref(),
                        since: old.map(|old| old.seen_at.saturating_sub(OVERLAP_MS)),
                        round: old.map(|old| old.seen_at),
                        merged_by: fetched.merged_by.as_deref(),
                        made: &made,
                    },
                    &mut found,
                )
                .await;
            }
            events.extend(found);
            if old.is_some() || !made_before {
                heard.extend(crate::routines::events::heard_of(
                    old,
                    &fetched,
                    me.as_deref(),
                ));
            }
        }
        items.push(fetched.item);
        if items.len() >= BATCH
            && !flush(daemon, &project.name, &mut items, &mut events, &mut heard)?
        {
            return Ok(None);
        }
    }
    // What was not listed: the checks of an open pull request whose CI still runs or is awaited,
    // which move without it, and whether it is the user's, once the forge says who the user is.
    for old in stored {
        if listed_keys.contains(&(old.repository.clone(), old.key.clone())) {
            continue;
        }
        let mut item = old.clone();
        if let Some(me) = &me {
            item.mine = mine_of(old, me);
        }
        if let Err(why) = checks_now(daemon, &reader, &mut item, (started, now)).await {
            unread = Some(why);
        }
        if item == *old {
            continue;
        }
        let fetched = Fetched {
            item,
            comments: Vec::new(),
            reviews: Vec::new(),
            created_at: None,
            detailed: true,
            merged_by: None,
        };
        events.extend(events_of(Some(old), &fetched));
        items.push(fetched.item);
    }
    if !flush(daemon, &project.name, &mut items, &mut events, &mut heard)? {
        return Ok(None);
    }
    if first {
        crate::subject::project_read(daemon, &project.name);
    }
    if sweep || first {
        daemon
            .items
            .swept
            .lock()
            .unwrap()
            .insert(swept_key.clone(), started);
    }
    // It is read at a next round, which starts from what was known before this one.
    if let Some(why) = unread {
        return Err(why);
    }
    if let Some(mark) = mark {
        let mut marks = daemon.items.marks.lock().unwrap();
        marks.insert(swept_key, mark);
    }
    Ok(Some((listing.note, listing.cut)))
}

/// The checks as one mark: `failing` when one fails, else `pending` when one runs, else `stopped`
/// when one was stopped, else `passing`.
fn mark(checks: &[Check]) -> &'static str {
    if checks.iter().any(|c| c.state == "failing") {
        "failing"
    } else if checks.iter().any(|c| c.state == "pending") {
        "pending"
    } else if checks.iter().any(|c| c.state == "stopped") {
        "stopped"
    } else {
        "passing"
    }
}

/// Who approved a pull request: Bitbucket's reviewers whose verdict is an approval, GitHub's
/// authors whose last review that counts (not a comment) is one.
fn approvers(new: &Fetched) -> Vec<String> {
    if let Some(reviewers) = new.item.details["reviewers"].as_array() {
        return reviewers
            .iter()
            .filter(|r| r["state"] == "approved")
            .filter_map(|r| {
                let name = r["name"].as_str()?;
                Some(forge::named_as(
                    name,
                    r["handle"].as_str().unwrap_or_default(),
                ))
            })
            .collect();
    }
    let mut last: Vec<(&str, &str)> = Vec::new();
    for review in &new.reviews {
        let state = review.state.as_deref().unwrap_or_default();
        if matches!(state, "commented" | "pending" | "") {
            continue;
        }
        last.retain(|(author, _)| *author != review.author);
        last.push((&review.author, state));
    }
    last.into_iter()
        .filter(|(_, state)| *state == "approved")
        .map(|(author, _)| author.to_owned())
        .collect()
}

/// What happened to an item between what was stored and what a round read: its events, each with
/// the item's identity.
fn events_of(old: Option<&Item>, new: &Fetched) -> Vec<(&'static str, Value)> {
    let item = &new.item;
    let base = || {
        json!({"project": item.project, "kind": item.kind, "source": item.source,
            "repository": item.repository, "key": item.key, "title": item.title,
            "state": item.state, "url": item.url})
    };
    let with = |mut data: Value, key: &str, value: Value| {
        data[key] = value;
        data
    };
    let Some(old) = old else {
        return vec![("item.opened", base())];
    };
    let mut events = Vec::new();
    let mut changes = serde_json::Map::new();
    let mut fields: Vec<&str> = Vec::new();
    let mut change = |key: &'static str, from: Value, to: Value| {
        if from != to {
            changes.insert(key.into(), json!({"from": from, "to": to}));
            fields.push(key);
        }
    };
    if old.state != item.state {
        match item.state.as_str() {
            "merged" => events.push(("item.merged", base())),
            "closed" => events.push(("item.closed", base())),
            _ => change("state", json!(old.state), json!(item.state)),
        }
    }
    // A Jira work item's status, which its state says only as open or closed.
    if let (Some(from), Some(to)) = (old.details.get("status"), item.details.get("status")) {
        change("status", from.clone(), to.clone());
    }
    change("title", json!(old.title), json!(item.title));
    // One stored from a live read alone, which says neither, is no change of them.
    if old.updated_at.is_some() {
        change("assignees", json!(old.assignees), json!(item.assignees));
        change("labels", json!(old.labels), json!(item.labels));
        // A ticket moved to another milestone: what shows the milestones reads them again.
        change(
            "milestone",
            old.details["milestone"].clone(),
            item.details["milestone"].clone(),
        );
    }
    let count = |item: &Item, key: &str| item.details[key].as_u64();
    let newest = |said: &[Said], new: u64, old: u64| -> Value {
        let more = (new.saturating_sub(old) as usize).min(SAID);
        said[said.len().saturating_sub(more)..]
            .iter()
            .map(Said::to_json)
            .collect()
    };
    if let (Some(was), Some(now)) = (count(old, "comments"), count(item, "comments"))
        && now > was
    {
        events.push((
            "item.commented",
            with(base(), "comments", newest(&new.comments, now, was)),
        ));
    }
    let reviews = (count(old, "reviews"), count(item, "reviews"));
    let reviewed = matches!(reviews, (Some(was), Some(now)) if now > was)
        || (old.details.get("review").is_some()
            && item.details.get("review").is_some()
            && old.details["review"] != item.details["review"])
        || old.details.get("reviewers").is_some_and(|reviewers| {
            // A handle read later is no new verdict.
            let verdicts = |list: &Value| {
                list.as_array()
                    .into_iter()
                    .flatten()
                    .map(|r| (r["name"].clone(), r["state"].clone()))
                    .collect::<Vec<_>>()
            };
            item.details
                .get("reviewers")
                .is_some_and(|now| verdicts(now) != verdicts(reviewers))
        });
    if reviewed {
        let mut data = with(base(), "review", item.details["review"].clone());
        if let (Some(was), Some(now)) = reviews {
            data["reviews"] = newest(&new.reviews, now, was);
        }
        if let Some(reviewers) = item.details.get("reviewers") {
            data["reviewers"] = reviewers.clone();
            // Bitbucket says a review as a reviewer's verdict: the new ones, by whom.
            let was = |name: &Value| {
                old.details["reviewers"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .find(|r| r["name"] == *name)
                    .map(|r| r["state"].clone())
            };
            data["verdicts"] = reviewers
                .as_array()
                .into_iter()
                .flatten()
                .filter(|r| {
                    r["state"] != "pending" && was(&r["name"]).as_ref() != Some(&r["state"])
                })
                .cloned()
                .collect();
        }
        events.push(("item.reviewed", data));
        // The review as a whole became approved, from any other state (the decision of the
        // forge, or on Bitbucket every reviewer's approval with no change asked): once, never on
        // a round that reads it approved again. A decision never read is unknown, not another
        // state; the end of the pull request is its own event.
        if item.kind == "pull"
            && !matches!(item.state.as_str(), "merged" | "closed")
            && item.details["review"] == "approved"
            && old
                .details
                .get("review")
                .is_some_and(|was| was != "approved")
        {
            let mut data = with(base(), "review", json!("approved"));
            data["by"] = json!(approvers(new));
            events.push(("item.approved", data));
        }
    }
    // The checks ended: none runs now, and one was running, or the pull request's head moved, or
    // it was read in full when it had none, its run starting and ending since.
    let running = |checks: &[Check]| checks.iter().any(|c| c.state == "pending");
    let moved = old.details["head_commit"] != item.details["head_commit"];
    let had_none = old.checks.is_empty() && old.details.get("comments").is_some();
    if item.kind == "pull"
        && !item.checks.is_empty()
        && !running(&item.checks)
        && (running(&old.checks) || moved || had_none)
    {
        let ended: Vec<Value> = item
            .checks
            .iter()
            .filter(|check| {
                moved
                    || had_none
                    || old
                        .checks
                        .iter()
                        .any(|c| c.name == check.name && c.state == "pending")
            })
            .map(|check| json!({"name": check.name, "state": check.state}))
            .collect();
        let mut data = with(base(), "checks", json!(mark(&item.checks)));
        data["ended"] = Value::from(ended);
        events.push(("item.checks", data));
    }
    // What changed whose texts the event does not carry: named, so that what shows them reads
    // them again. One never read before is no change; a new comment, review or end of the checks
    // has its own event.
    let read_both = |key: &str| old.details.get(key).zip(item.details.get(key));
    if read_both("description").is_some_and(|(from, to)| from != to) {
        fields.push("description");
    }
    let said = events
        .iter()
        .any(|(name, _)| matches!(*name, "item.commented" | "item.reviewed"));
    if !said && read_both("discussion").is_some_and(|(from, to)| from != to) {
        fields.push("discussion");
    }
    // Whatever order a source lists them in.
    let states = |checks: &[Check]| -> Vec<(String, String)> {
        let mut states: Vec<_> = checks
            .iter()
            .map(|c| (c.name.clone(), c.state.clone()))
            .collect();
        states.sort();
        states
    };
    let ended = events.iter().any(|(name, _)| *name == "item.checks");
    if item.kind == "pull" && !ended && states(&old.checks) != states(&item.checks) {
        fields.push("checks");
    }
    if !fields.is_empty() {
        let mut data = with(base(), "changes", Value::Object(changes));
        data["fields"] = json!(fields);
        events.insert(0, ("item.changed", data));
    }
    events
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Listed {
    project: String,
    #[serde(default)]
    kind: Option<String>,
    #[serde(default)]
    state: Option<String>,
    #[serde(default)]
    repository: Option<String>,
    #[serde(default)]
    mine: bool,
    /// Whose they are, as their source names them.
    #[serde(default)]
    author: Option<String>,
    /// Merged from the first on and before the second, in milliseconds.
    #[serde(default)]
    merged_since: Option<u64>,
    #[serde(default)]
    merged_until: Option<u64>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Shown {
    project: String,
    kind: String,
    id: String,
    #[serde(default)]
    repository: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct OfProject {
    project: String,
}

fn sources_json(daemon: &Daemon, project: &str) -> Result<Value, Failure> {
    let cursors = daemon.read(|store| store.cursors(project))?;
    let unknown = daemon.items.mine_unknown.lock().unwrap();
    Ok(cursors
        .iter()
        .map(|c| {
            let mine_unknown = unknown.get(&source_key(project, &c.kind, &c.target));
            json!({"kind": c.kind, "target": c.target, "source": c.source, "cursor": c.cursor,
                "round_at": c.round_at, "failures": c.failures, "problem": c.problem,
                "note": c.note, "mine_unknown": mine_unknown})
        })
        .collect())
}

/// What is open of `kind` in the project, from what its rounds stored: `null` while no source of it
/// was read whole, `at_least` when some of it may be missing.
fn open_of(daemon: &Daemon, project: &str, kind: &str) -> Result<Value, Failure> {
    let mut cursors = daemon.read(|store| store.cursors(project))?;
    cursors.retain(|cursor| cursor.kind == kind);
    if cursors.iter().all(|cursor| cursor.cursor.is_none()) {
        return Ok(Value::Null);
    }
    let partly = |cursor: &Cursor| cursor.cut || cursor.cursor.is_none();
    let count = daemon.read(|store| store.open_items(project, kind))?;
    Ok(json!({"count": count, "at_least": cursors.iter().any(partly)}))
}

/// The pull requests and the tickets of the project a bot follows, the last that moved first, each
/// once with the bots that follow it.
fn followed(daemon: &Daemon, project: &str) -> Result<Vec<Value>, Failure> {
    let mut by: BTreeMap<(&str, String, String), BTreeSet<String>> = BTreeMap::new();
    for follow in crate::subscriptions::all(daemon) {
        let target = &follow.target;
        let (kind, key) = match follow.source.as_str() {
            "forge" => ("pull", target["number"].to_string()),
            crate::subscriptions::TICKETS => (
                "ticket",
                target["key"].as_str().unwrap_or_default().to_owned(),
            ),
            _ => continue,
        };
        if target["project"] != project || !crate::bots::acts_as_bot(daemon, &follow.agent) {
            continue;
        }
        let repository = target["repository"].as_str().unwrap_or_default().to_owned();
        by.entry((kind, repository, key))
            .or_default()
            .insert(follow.agent);
    }
    let mut rows = Vec::new();
    for ((kind, repository, key), by) in by {
        // One subscribed to before any round read it has no more to say yet.
        let item = daemon.read(|store| store.item(project, kind, &repository, &key))?;
        let item = item.as_ref();
        let updated_at = item.and_then(|item| item.updated_at.clone());
        rows.push(json!({"kind": kind, "repository": repository, "key": key,
            "title": item.map(|item| &item.title), "state": item.map(|item| &item.state),
            "url": item.and_then(|item| item.url.as_ref()), "updated_at": updated_at, "by": by}));
    }
    // Kept in RFC 3339 UTC, whatever its source writes: the newest sorts last.
    rows.sort_by(|a, b| b["updated_at"].as_str().cmp(&a["updated_at"].as_str()));
    Ok(rows)
}

/// `items.list`, `items.show`, `items.followed` and `items.refresh`.
pub async fn call(daemon: Arc<Daemon>, method: &str, params: Value) -> Result<Value, Failure> {
    match method {
        "items.list" => {
            let asked: Listed = serde_json::from_value(params)?;
            projects::load_project(&daemon, &asked.project)?;
            if let Some(kind) = &asked.kind
                && !["pull", "ticket"].contains(&kind.as_str())
            {
                return Err(Failure::refused(format!(
                    "items have no kind {kind:?}: pull or ticket"
                )));
            }
            let filter = Filter {
                kind: asked.kind,
                state: asked.state,
                repository: asked.repository,
                mine: asked.mine,
                open_or_since: None,
            };
            let mut items = daemon.read(|store| store.items(&asked.project, &filter))?;
            if let Some(author) = &asked.author {
                let author = crate::people::fold(author);
                items.retain(|item| {
                    item.author.as_deref().map(crate::people::fold).as_ref() == Some(&author)
                });
            }
            if asked.merged_since.is_some() || asked.merged_until.is_some() {
                let (since, until) = (
                    asked.merged_since.unwrap_or(0),
                    asked.merged_until.unwrap_or(u64::MAX),
                );
                items.retain(|item| {
                    forge::merged_at(item).is_some_and(|at| (since..until).contains(&at))
                });
            }
            // The texts are `items.show`'s: a list of every item stays small.
            for item in &mut items {
                if let Some(details) = item.details.as_object_mut() {
                    for text in ["description", "discussion", "discussion_older"] {
                        details.remove(text);
                    }
                }
            }
            Ok(json!({"project": asked.project, "items": items,
                "sources": sources_json(&daemon, &asked.project)?}))
        }
        "items.show" => {
            let asked: Shown = serde_json::from_value(params)?;
            projects::load_project(&daemon, &asked.project)?;
            let key = asked.id.trim_start_matches('#');
            let found: Vec<Item> = daemon
                .read(|store| {
                    store.items(
                        &asked.project,
                        &Filter {
                            kind: Some(asked.kind.clone()),
                            repository: asked.repository.clone(),
                            ..Filter::default()
                        },
                    )
                })?
                .into_iter()
                .filter(|item| item.key == key)
                .collect();
            match found.as_slice() {
                [item] => Ok(serde_json::to_value(item)?),
                [] => Err(Failure::new(
                    "not-found",
                    format!(
                        "{} has no {} {} in what was read of it",
                        asked.project, asked.kind, asked.id
                    ),
                )),
                several => Err(Failure::refused(format!(
                    "{} {} is in several repositories of {} ({}): name its repository",
                    asked.kind,
                    asked.id,
                    asked.project,
                    several
                        .iter()
                        .map(|i| i.repository.as_str())
                        .collect::<Vec<_>>()
                        .join(", ")
                ))),
            }
        }
        "items.followed" => {
            let asked: OfProject = serde_json::from_value(params)?;
            projects::load_project(&daemon, &asked.project)?;
            Ok(json!({"project": asked.project,
                "open": {"pull": open_of(&daemon, &asked.project, "pull")?,
                    "ticket": open_of(&daemon, &asked.project, "ticket")?},
                "followed": followed(&daemon, &asked.project)?}))
        }
        "items.refresh" => {
            let asked: OfProject = serde_json::from_value(params)?;
            let project = projects::load_project(&daemon, &asked.project)?;
            let lock = lock_of(&daemon, &project.name);
            let mut held = lock.lock().await;
            *held += 1;
            round(&daemon, &project, &sources_of(&project), true).await;
            drop(held);
            Ok(json!({"project": project.name,
                "sources": sources_json(&daemon, &project.name)?}))
        }
        method => Err(Failure::new(
            "unknown-method",
            format!("unknown method `{method}`"),
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stored(state: &str) -> Item {
        Item {
            project: "app".into(),
            kind: "pull".into(),
            source: "github".into(),
            repository: "api".into(),
            key: "1".into(),
            title: "Add the login".into(),
            state: state.into(),
            author: Some("alice".into()),
            assignees: Vec::new(),
            labels: Vec::new(),
            url: None,
            updated_at: None,
            seen_at: 1,
            mine: false,
            details: json!({"head_commit": "abc1234", "comments": 1, "reviews": 0,
                "review": null}),
            checks: vec![Check {
                name: "test".into(),
                state: "pending".into(),
                started_at: None,
                ended_at: None,
                link: None,
                outcome: None,
            }],
        }
    }

    fn fetched(item: Item) -> Fetched {
        Fetched {
            item,
            comments: Vec::new(),
            reviews: Vec::new(),
            created_at: None,
            detailed: true,
            merged_by: None,
        }
    }

    #[test]
    fn a_round_that_fails_to_store_waits_as_one_that_fails_to_read() {
        let mut cursor = Cursor {
            failures: 1,
            ..Cursor::default()
        };
        failed(
            &mut cursor,
            "the items could not be stored: disk full".into(),
        );
        assert_eq!(cursor.failures, 2);
        assert_eq!(
            cursor.problem.as_deref(),
            Some("the items could not be stored: disk full")
        );
    }

    #[test]
    fn times_are_kept_in_rfc_3339_utc_whatever_the_source_writes() {
        assert_eq!(
            normalized("2026-10-01T12:00:00+02:00"),
            "2026-10-01T10:00:00Z"
        );
        assert_eq!(
            normalized("2026-10-01T10:00:00.000+0000"),
            "2026-10-01T10:00:00Z"
        );
        assert_eq!(normalized("1600000000000"), "2020-09-13T12:26:40Z");
        assert_eq!(normalized("1600000000002"), "2020-09-13T12:26:40.002Z");
        assert_eq!(normalized("soon"), "soon");
    }

    #[test]
    fn a_time_that_holds_an_accent_is_kept_as_it_was_said() {
        // The offset would start inside the letter, then its sign would be half of it.
        assert_eq!(normalized("é1234"), "é1234");
        assert_eq!(normalized("cet été"), "cet été");
    }

    #[test]
    fn details_are_read_for_open_items_and_for_those_changed_after_the_first_round() {
        let mut merged = stored("merged");
        merged.details = json!({});
        let listed = fetched(merged.clone());
        assert!(!wants_detail(None, &listed, true));
        assert!(wants_detail(None, &listed, false));
        let open = fetched(stored("open"));
        assert!(wants_detail(None, &open, true));
        // Read in full at the same update: not again.
        assert!(!wants_detail(Some(&stored("open")), &open, false));
        let mut changed = stored("open");
        changed.updated_at = Some("2026-10-02T00:00:00Z".into());
        assert!(wants_detail(
            Some(&stored("open")),
            &fetched(changed),
            false
        ));
    }

    fn names(events: &[(&str, Value)]) -> Vec<String> {
        events.iter().map(|(name, _)| (*name).to_owned()).collect()
    }

    #[test]
    fn an_item_not_stored_is_opened_and_one_unchanged_says_nothing() {
        let new = fetched(stored("open"));
        assert_eq!(names(&events_of(None, &new)), ["item.opened"]);
        assert!(events_of(Some(&stored("open")), &new).is_empty());
    }

    #[test]
    fn a_pull_merged_or_closed_is_said_so_and_a_reopened_one_changed() {
        let old = stored("open");
        assert_eq!(
            names(&events_of(Some(&old), &fetched(stored("merged")))),
            ["item.merged"]
        );
        assert_eq!(
            names(&events_of(Some(&old), &fetched(stored("closed")))),
            ["item.closed"]
        );
        let reopened = events_of(Some(&stored("closed")), &fetched(stored("open")));
        assert_eq!(names(&reopened), ["item.changed"]);
        assert_eq!(
            reopened[0].1["changes"]["state"],
            json!({"from": "closed", "to": "open"})
        );
    }

    #[test]
    fn new_comments_and_reviews_are_said_with_their_authors() {
        let old = stored("open");
        let mut new = stored("open");
        new.details["comments"] = json!(3);
        new.details["reviews"] = json!(1);
        new.details["review"] = json!("approved");
        let said = |author: &str| Said {
            author: author.into(),
            handle: None,
            bot: false,
            by_agent: false,
            id: None,
            at: None,
            state: None,
            excerpt: "hello".into(),
            body: "hello".into(),
        };
        let new = Fetched {
            item: new,
            comments: vec![said("old"), said("bob"), said("carol")],
            reviews: vec![said("dave")],
            created_at: None,
            detailed: true,
            merged_by: None,
        };
        let events = events_of(Some(&old), &new);
        // The decision went from none to approved: that is an approval too.
        assert_eq!(
            names(&events),
            ["item.commented", "item.reviewed", "item.approved"]
        );
        let authors: Vec<&str> = events[0].1["comments"]
            .as_array()
            .unwrap()
            .iter()
            .map(|c| c["author"].as_str().unwrap())
            .collect();
        assert_eq!(authors, ["bob", "carol"]);
        assert_eq!(events[1].1["review"], "approved");
        assert_eq!(events[1].1["reviews"][0]["author"], "dave");
    }

    #[test]
    fn a_decision_that_becomes_approved_is_item_approved_once_saying_who_approved() {
        let said = |author: &str, state: &str| Said {
            author: author.into(),
            handle: None,
            bot: false,
            by_agent: false,
            id: None,
            at: None,
            state: Some(state.into()),
            excerpt: String::new(),
            body: String::new(),
        };
        let mut old = stored("open");
        old.details["review"] = json!("review required");
        let mut new = old.clone();
        new.details["review"] = json!("approved");
        new.details["reviews"] = json!(3);
        let new = Fetched {
            item: new,
            comments: Vec::new(),
            // Bob approved then asked for changes then approved again; Carol only commented
            // after approving; Dave's request for changes is the last word of Dave.
            reviews: vec![
                said("bob", "approved"),
                said("dave", "changes requested"),
                said("bob", "changes requested"),
                said("bob", "approved"),
                said("carol", "approved"),
                said("carol", "commented"),
            ],
            created_at: None,
            detailed: true,
            merged_by: None,
        };
        let events = events_of(Some(&old), &new);
        assert_eq!(names(&events), ["item.reviewed", "item.approved"]);
        assert_eq!(events[1].1["review"], "approved");
        assert_eq!(events[1].1["by"], json!(["bob", "carol"]));
        // The next round reads it approved again: nothing.
        assert!(events_of(Some(&new.item), &new).is_empty());
        // Back from approved and approved again is a new one.
        let mut back = new.item.clone();
        back.details["review"] = json!("changes requested");
        assert_eq!(
            names(&events_of(Some(&new.item), &fetched(back.clone()))),
            ["item.reviewed"]
        );
        assert_eq!(
            names(&events_of(Some(&back), &new)),
            ["item.reviewed", "item.approved"]
        );
    }

    #[test]
    fn a_decision_that_goes_from_none_to_approved_is_item_approved() {
        // GitHub says no decision (`null`) until a review is required or given.
        let old = stored("open");
        assert!(old.details["review"].is_null());
        let mut new = old.clone();
        new.details["review"] = json!("approved");
        let events = events_of(Some(&old), &fetched(new.clone()));
        assert_eq!(names(&events), ["item.reviewed", "item.approved"]);
        // And none read again as none is nothing.
        assert!(events_of(Some(&old), &fetched(old.clone())).is_empty());
    }

    #[test]
    fn a_decision_never_read_before_or_of_a_pull_that_ended_is_not_item_approved() {
        let mut unknown = stored("open");
        unknown.details.as_object_mut().unwrap().remove("review");
        let mut approved = stored("open");
        approved.details["review"] = json!("approved");
        assert!(
            !names(&events_of(Some(&unknown), &fetched(approved.clone())))
                .contains(&"item.approved".to_owned())
        );
        // Merged with the same round: its end is the event.
        let mut waiting = stored("open");
        waiting.details["review"] = json!("review required");
        let mut merged = approved.clone();
        merged.state = "merged".into();
        let events = events_of(Some(&waiting), &fetched(merged));
        assert!(
            !names(&events).contains(&"item.approved".to_owned()),
            "{events:?}"
        );
        // A Bitbucket pull request says who approved by its reviewers.
        let mut bitbucket = approved;
        bitbucket.details["reviewers"] = json!([
            {"name": "Alice", "state": "approved"}, {"name": "Bob", "state": "approved"}]);
        let events = events_of(Some(&waiting), &fetched(bitbucket));
        assert_eq!(events.last().unwrap().1["by"], json!(["Alice", "Bob"]));
    }

    #[test]
    fn checks_end_when_none_runs_any_more_or_the_head_moved() {
        let old = stored("open");
        let mut new = stored("open");
        new.checks[0].state = "passing".into();
        let events = events_of(Some(&old), &fetched(new.clone()));
        assert_eq!(names(&events), ["item.checks"]);
        assert_eq!(events[0].1["checks"], "passing");
        // Still passing on the next round: nothing.
        assert!(events_of(Some(&new), &fetched(new.clone())).is_empty());
        // A push whose checks ran and ended between two rounds.
        let mut pushed = new.clone();
        pushed.details["head_commit"] = json!("def5678");
        pushed.checks[0].state = "failing".into();
        let events = events_of(Some(&new), &fetched(pushed));
        assert_eq!(events[0].1["checks"], "failing");
        assert_eq!(
            events[0].1["ended"],
            json!([{"name": "test", "state": "failing"}])
        );
    }

    #[test]
    fn checks_that_started_and_ended_since_none_was_read_end() {
        let mut old = stored("open");
        old.checks.clear();
        let mut new = stored("open");
        new.checks[0].state = "passing".into();
        let events = events_of(Some(&old), &fetched(new.clone()));
        assert_eq!(names(&events), ["item.checks"]);
        assert_eq!(
            events[0].1["ended"],
            json!([{"name": "test", "state": "passing"}])
        );
        // Never read in full, whether it had some is not known.
        old.details.as_object_mut().unwrap().remove("comments");
        assert!(!names(&events_of(Some(&old), &fetched(new))).contains(&"item.checks".to_owned()));
    }

    #[test]
    fn checks_are_awaited_only_for_an_open_pull_whose_head_just_changed() {
        let mut old = stored("open");
        old.checks[0].state = "passing".into();
        let mut pushed = old.clone();
        pushed.details["head_commit"] = json!("def5678");
        pushed.checks.clear();
        await_checks(Some(&old), &mut pushed, 1000);
        assert_eq!(pushed.details[AWAITED], json!({"since": 1000, "reads": 0}));
        // Read again at the same head, they are awaited since the same time.
        let mut again = pushed.clone();
        again.details.as_object_mut().unwrap().remove(AWAITED);
        await_checks(Some(&pushed), &mut again, 9000);
        assert_eq!(again.details[AWAITED]["since"], 1000);
        // Not once some are there, nor once it is merged, nor when its head did not change.
        let mut started = pushed.clone();
        started.checks = stored("open").checks;
        await_checks(Some(&pushed), &mut started, 9000);
        assert_eq!(started.details.get(AWAITED), None);
        let mut merged = pushed.clone();
        merged.state = "merged".into();
        await_checks(Some(&pushed), &mut merged, 9000);
        assert_eq!(merged.details.get(AWAITED), None);
        let mut quiet = old.clone();
        quiet.checks.clear();
        await_checks(Some(&quiet.clone()), &mut quiet, 9000);
        assert_eq!(quiet.details.get(AWAITED), None);
    }

    #[test]
    fn awaited_checks_are_asked_for_less_and_less_often_then_no_more() {
        let due = |reads: u64, minutes: u64, now: bool| {
            let mut item = stored("open");
            item.checks.clear();
            item.details[AWAITED] = json!({"since": 1000, "reads": reads});
            awaited_due(&item, 1000 + minutes * 60_000, now)
        };
        for (reads, minutes) in [(0, 1), (1, 2), (2, 4), (3, 8)] {
            assert!(!due(reads, minutes - 1, false), "{reads}");
            assert!(due(reads, minutes, false), "{reads}");
            // The user's own read waits for no spacing.
            assert!(due(reads, 0, true), "{reads}");
        }
        assert!(!due(4, 14, false) && !due(4, 14, true));
        // Too late but for the first, which a slow rhythm makes late.
        assert!(!due(1, 16, false));
        assert!(due(0, 60, false));
    }

    #[test]
    fn a_jira_status_is_a_change_of_status_and_done_closes_it() {
        let mut old = stored("open");
        old.kind = "ticket".into();
        old.source = "jira".into();
        old.checks.clear();
        old.details = json!({"status": "To Do"});
        let mut new = old.clone();
        new.details["status"] = json!("In Progress");
        let events = events_of(Some(&old), &fetched(new.clone()));
        assert_eq!(names(&events), ["item.changed"]);
        assert_eq!(
            events[0].1["changes"]["status"],
            json!({"from": "To Do", "to": "In Progress"})
        );
        let mut done = new.clone();
        done.state = "closed".into();
        done.details["status"] = json!("Done");
        assert_eq!(
            names(&events_of(Some(&new), &fetched(done))),
            ["item.changed", "item.closed"]
        );
    }

    #[test]
    fn a_description_or_a_discussion_changed_alone_is_item_changed_naming_them_not_their_texts() {
        let mut old = stored("open");
        old.details["description"] = json!("First words.");
        old.details["discussion"] = json!([{"kind": "comment", "body": "Looks good"}]);
        assert!(events_of(Some(&old), &fetched(old.clone())).is_empty());
        let mut new = old.clone();
        new.details["description"] = json!("Second words.");
        new.details["discussion"] = json!([{"kind": "comment", "body": "Looks fine"}]);
        let events = events_of(Some(&old), &fetched(new));
        assert_eq!(names(&events), ["item.changed"]);
        assert_eq!(events[0].1["fields"], json!(["description", "discussion"]));
        assert_eq!(events[0].1["changes"], json!({}));
        assert!(
            !events[0].1.to_string().contains("words"),
            "{}",
            events[0].1
        );
        // A title too: every field is named, the short ones with what they were.
        let mut titled = old.clone();
        titled.title = "Add the login form".into();
        titled.details["description"] = json!("Second words.");
        let events = events_of(Some(&old), &fetched(titled));
        assert_eq!(events[0].1["fields"], json!(["title", "description"]));
        assert!(events[0].1["changes"]["title"].is_object());
    }

    #[test]
    fn a_description_never_read_before_is_no_change() {
        let old = stored("open");
        let mut new = old.clone();
        new.details["description"] = json!("First words.");
        new.details["discussion"] = json!([]);
        assert!(events_of(Some(&old), &fetched(new)).is_empty());
    }

    #[test]
    fn a_new_comment_is_item_commented_alone_though_the_discussion_moved() {
        let mut old = stored("open");
        old.details["discussion"] = json!([]);
        let mut new = old.clone();
        new.details["comments"] = json!(2);
        new.details["discussion"] = json!([{"kind": "comment", "body": "Looks good"}]);
        assert_eq!(
            names(&events_of(Some(&old), &fetched(new))),
            ["item.commented"]
        );
    }

    #[test]
    fn a_check_that_moves_while_others_run_is_item_changed_naming_the_checks() {
        let mut old = stored("open");
        old.checks.push(Check {
            name: "build".into(),
            state: "pending".into(),
            started_at: None,
            ended_at: None,
            link: None,
            outcome: None,
        });
        let mut new = old.clone();
        new.checks[1].state = "passing".into();
        let events = events_of(Some(&old), &fetched(new.clone()));
        assert_eq!(names(&events), ["item.changed"]);
        assert_eq!(events[0].1["fields"], json!(["checks"]));
        // Their end is `item.checks`, and says it alone.
        let mut ended = new.clone();
        ended.checks[0].state = "failing".into();
        assert_eq!(
            names(&events_of(Some(&new), &fetched(ended))),
            ["item.checks"]
        );
    }

    #[test]
    fn a_source_that_fails_waits_twice_as_long_each_time_up_to_a_ceiling() {
        assert_eq!(wait_ms(60_000, 0), 60_000);
        assert_eq!(wait_ms(60_000, 1), 120_000);
        assert_eq!(wait_ms(60_000, 10), LONGEST_MS);
        // A rhythm longer than the ceiling is never shortened by it.
        assert_eq!(wait_ms(30 * 60_000, 1), 30 * 60_000);
    }
}
