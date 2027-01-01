//! The window's side of the socket, on its own thread: it connects, subscribes to the events,
//! reads what the shell shows, and reads it again when an event says it changed. On a broken
//! connection it connects again (with a backoff), resumes the events after the last one it saw and
//! reads everything again, which the events alone cannot rebuild. The UI only ever receives parsed
//! [`Update`]s; it never waits on the socket.

use flottille_system::socket::UnixStream;
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use flottille_client::Connection;
use flottille_protocol::Event;
use flottille_protocol::pages::{self, Pages};
use flottille_protocol::titles::title_of;
use futures::channel::mpsc::{UnboundedReceiver, UnboundedSender, unbounded};
use serde_json::{Value, json};

use crate::actions::Outcome;
use crate::conversation::sections;
use crate::model::{self, Answers, Snapshot};
use crate::refresh::{self, Lists};

type Result<T> = std::result::Result<T, String>;

/// Opens a connection to the daemon, starting it when nobody listens: the command line's
/// `Client::connect_or_start` in the binary, something else in a test.
pub type Connect = Arc<dyn Fn() -> std::io::Result<UnixStream> + Send + Sync>;

/// Why a [`Connect`] did not connect: the daemon migrates its store before it listens. The link
/// says it ([`Update::StoreUpdating`]) and tries again.
#[derive(Debug)]
pub struct StoreUpdating;

impl std::fmt::Display for StoreUpdating {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Flottille is updating its store")
    }
}

impl std::error::Error for StoreUpdating {}

/// Why a [`Connect`] did not connect: the daemon stops and lets its bots compact before it goes,
/// a minute or so at most; a new one starts after it. The link says it ([`Update::Finishing`]) and
/// tries again.
#[derive(Debug)]
pub struct Finishing;

impl std::fmt::Display for Finishing {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Flottille is finishing, starting in a moment")
    }
}

impl std::error::Error for Finishing {}

/// Signs a request for the machine named first with this device's key, which the window reads
/// and the daemon never holds (`docs/remote.md`, "Requests from another machine's clients"): what
/// the line written is then. The binary gives the command line's own; a test, a key of its own.
pub type Sign = Arc<
    dyn Fn(&str, &flottille_protocol::Request) -> std::io::Result<serde_json::Value> + Send + Sync,
>;

static SIGN: std::sync::OnceLock<Sign> = std::sync::OnceLock::new();

/// How this window signs what only the user's device may ask (`vault.share`): given once, before
/// the window opens. A window given none says so when it is asked.
pub fn sign_with(sign: Sign) {
    let _ = SIGN.set(sign);
}

pub(crate) fn signer() -> Option<Sign> {
    SIGN.get().cloned()
}

#[derive(Clone, Debug, PartialEq)]
pub enum Update {
    /// The close of the session `agent` of the machine `machine` was kept by this machine's
    /// daemon, or why not.
    Closed {
        machine: String,
        agent: String,
        refused: Option<String>,
    },
    /// The face of a bot changed alone, with no other change to read (`bot.state` in the state the
    /// bot was in).
    BotFace(BotFace),
    /// Something of a bot's went well or wrong, just now (`bot.reaction`): its face plays it once.
    BotReaction(BotReaction),
    /// A fresh read of everything the shell shows, with the generation of the machine shown its
    /// connection was made for ([`crate::machines::Aim::generation`]).
    Snapshot(Snapshot, u64),
    /// What the daemon keeps of the window (the sidebar's folds, and the sessions that have a
    /// draft), read once, before the first snapshot: the tree is made as it was left, not
    /// animated from its default.
    Kept(
        crate::kept::Folds,
        crate::arrange::Arrangement,
        std::collections::HashSet<String>,
        // The projects this machine hides (`window.get`, `hidden`), in the order they were hidden.
        Vec<String>,
        // The bots it hides, by their ids (`hidden_bots`).
        Vec<String>,
    ),
    /// The connection broke, with why, and the generation of the machine shown it was made for;
    /// the link is connecting again.
    Disconnected(String, u64),
    /// No connection, the daemon migrating its store, with the generation of the machine shown
    /// it was asked for; the link tries again.
    StoreUpdating(u64),
    /// No connection, the daemon finishing before it goes, with the generation of the machine
    /// shown it was asked for; the link tries again, and a new daemon starts once it went.
    Finishing(u64),
    /// Flottille has not answered the link for `NOT_ANSWERING`: since when it was asked, in ms
    /// after the epoch; `None` once it answers again.
    NotAnswering(Option<u64>),
    /// What came of something the window asked (`actions`).
    Done(Outcome),
    /// A fresh read of the providers (`provider.list`), with the read's number
    /// (`providers::next_read`).
    Providers(u64, crate::providers::Providers),
    /// The user's rules (of a project, or theirs for every project when `None`) or the Auto
    /// judge's guidance (`judge` true) changed, from any client: their editor reads them again.
    TextChanged {
        judge: bool,
        project: Option<String>,
    },
    /// What the daemon says of an update of Flottille (`update.show`, `update.changed`): read at
    /// each connection, so that a daemon started again from another build is seen.
    UpdateShown(Value),
    /// What the daemon says is new since the version last run (`whatsnew.show`,
    /// `whatsnew.changed`).
    WhatsNewShown(Value),
    /// What the user says of themselves changed, from any client: the settings page reads it again.
    AboutChanged,
    /// What all machines hold, or what the machine holds itself, may have changed.
    SharedChanged,
    /// The developer mode was switched, from any client: the settings page reads it again.
    DeveloperChanged,
    /// An agent filed a finding, or one was marked filed: the settings page lists them again.
    FindingsChanged,
    /// The window's appearance was chosen, from any client: the window reads it again.
    AppearanceChanged,
    /// The limit of tool results was chosen, from any client: the settings page reads it again.
    ToolResultsChanged,
    /// The compaction's settings or guidance changed, or a compactor was picked.
    CompactionChanged,
    /// After how many days an inactive session is ended was chosen, from any client: the settings
    /// page reads it again.
    SessionsChanged,
    /// A service of the machine started, became ready, ended or was changed, or a project's tasks
    /// changed what needs one: the services page reads them again.
    ServicesChanged,
    /// An entry of the vault was set or removed, from any client: the settings page reads the
    /// list again.
    VaultChanged,
    /// A key of one of Flottille's features was set, removed or refused, from any client: the
    /// vault's "Feature keys" and the tracker's dialog read them again.
    KeysChanged,
    /// The settings of the bot of that id changed on its machine, from any client: its picture and
    /// its role are read again.
    BotChanged(String),
    /// The bot of that id, of another machine, is not what it was there.
    BotTouched(String),
    /// A program's own sign-in or sign-out moved (`signin.changed`): whose it is, its state and,
    /// when it failed, Flottille's sentence of why; never what the program printed.
    ProgramSignIn {
        login: crate::actions::Login,
        state: String,
        why: Option<String>,
    },
    /// The hub refused a value of all machines the user changed, or did not answer
    /// (`settings.share_refused`): its name, the reason and whether the hub answered, said as a
    /// toast.
    ShareRefused {
        name: String,
        why: String,
        answered: bool,
        /// A value the hub does not keep, which stayed on this machine: `shared` when the value
        /// shared became this machine's own, `own` when this machine's own, changed since, stayed.
        kept_here: Option<String>,
    },
    /// Where workspaces go was chosen (a project's own when it names one, the default of every
    /// project when `None`), from any client: the sections read it again.
    WorkspacesFolderChanged { project: Option<String> },
    /// What rings, or when, was changed, from any client: the tab and the project's section read it
    /// again.
    NotificationSettingsChanged,
    /// An agent created or changed a ticket or a pull request.
    Forged(model::Forged),
    /// An agent said something, reported, or was woken: news for its session.
    News(model::News),
    /// An agent handed the user a link: a toast offers it.
    Link(model::LinkShown),
    /// The daemon rang a notification in this window, which is focused: a toast tells it.
    Rang(model::Rang),
    /// An agent was told something (`agent.prompted`): it ends the row of links it was sharing.
    Prompted(String),
    /// An item of the project changed (`item.*`, which names it), or what it declares
    /// (`project.changed`): its pull requests and tickets are read again.
    Items {
        project: String,
        item: Option<crate::items::ItemKey>,
    },
    /// A routine of the project changed, a run of it ended, or a result of it was opened: the
    /// Routines tab reads them again.
    Routines { project: String },
    /// A piece of the project's work changed: its page reads it again.
    Work { project: String },
    /// An event of the memory (`memory.*`): its name, the project it is of (none for a global
    /// entry and for this machine's settings), and what it says.
    Memory {
        name: String,
        project: Option<String>,
        data: Value,
    },
    /// A part of Flottille the window draws in its places was switched or changed what it keeps
    /// (`extension.changed`), or a project changed: what it shows is read again.
    Extensions,
    /// A connection's sign-in ended, or its tokens were lost or not kept (`connection.signed_in`,
    /// `.sign_in_failed`, `.signed_out`, `.tokens_unsaved`): the event's last word, the
    /// connection's name and why.
    SignIn {
        said: String,
        name: String,
        why: Option<String>,
    },
    /// What this machine's daemon says of the user's machines (`machines`).
    Machines(Box<crate::machines::News>),
    /// What the open session page's link read or saw, with the link's token.
    Session {
        token: u64,
        update: crate::session_link::SessionUpdate,
    },
    /// Another machine's notification centre, as its bell link read it (#1280): a snapshot that
    /// holds its bell and its unread counts only.
    Bell(Snapshot),
    /// The sessions that ended on another machine, as it answered when its "Ended" group was
    /// opened (#1280): a snapshot of those roots only, or why it could not be read.
    EndedThere(Result<Snapshot>),
    /// Notifications of another machine asked to be marked read there, which were not: asked
    /// again the next time.
    NotReadThere(Vec<u64>),
    /// An update of another machine's connections ([`Updates::of`]): what its pages asked, or
    /// read of it.
    Machine {
        machine: String,
        update: Box<Update>,
    },
}

/// Where the window's updates go: each one of another machine's connections is said of that
/// machine ([`Update::Machine`]), so that what is read of one machine never fills a page of
/// another.
#[derive(Clone, Debug)]
pub struct Updates {
    sender: UnboundedSender<Update>,
    machine: Option<String>,
    /// Set once the one that made them no longer takes them ([`Updates::ending`]).
    ended: Option<Arc<Ending>>,
    /// Where the links that send them say what happens to their connections (#2143).
    log: crate::window_log::Log,
}

/// Whether the updates are taken no more, and the connection of the link that sends them.
#[derive(Debug, Default)]
struct Ending {
    ended: AtomicBool,
    stream: Mutex<Option<UnixStream>>,
}

/// Dropped, the updates it was made with are taken no more: their link ends at once, its
/// connection shut, idle or not.
#[derive(Debug)]
pub struct End(Arc<Ending>);

impl Drop for End {
    fn drop(&mut self) {
        self.0.ended.store(true, Ordering::SeqCst);
        if let Some(stream) = self.0.stream.lock().unwrap().take() {
            flottille_system::socket::close(&stream);
        }
    }
}

impl Updates {
    /// The same updates, said of `machine`.
    pub fn of(&self, machine: &str) -> Updates {
        Updates {
            sender: self.sender.clone(),
            machine: Some(machine.to_owned()),
            ended: self.ended.clone(),
            log: self.log.clone(),
        }
    }

    /// The same updates, whose links write to `log`.
    pub fn logging(self, log: crate::window_log::Log) -> Updates {
        Updates { log, ..self }
    }

    /// Where the links that send them write their log.
    pub fn log(&self) -> &crate::window_log::Log {
        &self.log
    }

    /// The machine they are said of; `None`, this one's.
    pub fn machine(&self) -> Option<&str> {
        self.machine.as_deref()
    }

    /// The same updates, taken until the [`End`] given with them is dropped.
    pub fn ending(&self) -> (Updates, End) {
        let ended = Arc::new(Ending::default());
        let updates = Updates {
            ended: Some(ended.clone()),
            ..self.clone()
        };
        (updates, End(ended))
    }

    fn ended(&self) -> bool {
        self.ended
            .as_ref()
            .is_some_and(|ending| ending.ended.load(Ordering::SeqCst))
    }

    /// The connection of the link that sends them: shut when they are ended, now if they are.
    fn hold(&self, stream: &UnixStream) {
        let Some(ending) = &self.ended else {
            return;
        };
        let Ok(stream) = stream.try_clone() else {
            return;
        };
        let mut held = ending.stream.lock().unwrap();
        match ending.ended.load(Ordering::SeqCst) {
            true => {
                flottille_system::socket::close(&stream);
            }
            false => *held = Some(stream),
        }
    }

    /// Fails once the window is gone: nothing takes the updates any more.
    pub fn unbounded_send(&self, update: Update) -> std::result::Result<(), Gone> {
        if self.ended() {
            return Err(Gone);
        }
        let update = match &self.machine {
            Some(machine) => Update::Machine {
                machine: machine.clone(),
                update: Box::new(update),
            },
            None => update,
        };
        self.sender.unbounded_send(update).map_err(|_| Gone)
    }

    pub fn is_closed(&self) -> bool {
        self.sender.is_closed() || self.ended()
    }
}

/// The window that took the updates is gone.
#[derive(Debug)]
pub struct Gone;

impl From<UnboundedSender<Update>> for Updates {
    fn from(sender: UnboundedSender<Update>) -> Updates {
        Updates {
            sender,
            machine: None,
            ended: None,
            log: crate::window_log::Log::default(),
        }
    }
}

/// What the link has seen, readable from any thread: the number of the last event, and how many
/// events came that did not follow the one before (a gap in the stream).
#[derive(Debug, Default)]
pub struct Seen {
    pub last_seq: AtomicU64,
    pub events: AtomicU64,
    pub gaps: AtomicU64,
    pub connections: AtomicU64,
    /// The reads of the shell sent to the window: the first one says the link follows the events,
    /// which it subscribes to before it reads.
    pub snapshots: AtomicU64,
    /// The `project.changed` events seen.
    pub project_changes: AtomicU64,
    /// When the link asked what it waits for, in ms after the epoch; 0 while it waits for nothing.
    pub asking: Arc<AtomicU64>,
    /// The generation of the machine shown ([`crate::machines::Aim::generations`]): 0 for good
    /// when the window shows only this machine.
    pub aimed: Arc<AtomicU64>,
    /// The sessions a page asked for that the list may leave out (one that ended before those
    /// "Ended" lists): each read reads their trees too, while the daemon has them (#1744).
    wanted: Mutex<HashSet<String>>,
    /// Starts a read of the shell now, once the link follows the events.
    reread: Reread,
    /// Nothing of the window is on a screen ([`Seen::set_hidden`]).
    hidden: AtomicBool,
    /// When all its lists are to be read together, for a part of them was read alone since they
    /// last were; `None` when none was.
    whole_due: Mutex<Option<Instant>>,
    /// [`WHOLE_EVERY`], or what a scenario set for the links it makes.
    whole_every: Option<Duration>,
    /// Each bot, by its machine (none for this one) and its id, as the last read and the
    /// `bot.state` events since said it: one that says the same state changed a face alone.
    bot_states: Mutex<HashMap<(Option<String>, String), BotSaid>>,
}

/// What was last said of a bot: the number of the event that said it (for a read, the last event
/// seen as it began), its state and its face.
#[derive(Clone, Debug)]
struct BotSaid {
    seq: u64,
    state: String,
    expression: Option<String>,
    unread_since: Option<u64>,
    last: Option<model::LastSaid>,
}

impl Seen {
    /// Takes the bots a read listed, begun when `from` was the last event seen. A face a
    /// `bot.state` said after it began, in the state the read says, is newer than the read: it is
    /// kept, never overwritten by it.
    fn bots_read(&self, from: u64, bots: &mut [model::Bot]) {
        let mut said = self.bot_states.lock().unwrap();
        let mut read = HashMap::new();
        for bot in bots {
            let key = (bot.machine.clone(), bot.id.clone());
            match said.get(&key) {
                Some(newer) if newer.seq > from && newer.state == bot.state => {
                    bot.expression = newer.expression.clone();
                    bot.unread_since = newer.unread_since;
                    bot.last = newer.last.clone();
                    read.insert(key, newer.clone());
                }
                _ => {
                    read.insert(
                        key,
                        BotSaid {
                            seq: from,
                            state: bot.state.clone(),
                            expression: bot.expression.clone(),
                            unread_since: bot.unread_since,
                            last: bot.last.clone(),
                        },
                    );
                }
            }
        }
        *said = read;
    }

    /// The face a `bot.state` event says, when the bot is in the state it was already: the shell
    /// changes that face alone, with no read. `None` when its state changed, which a read shows.
    fn face_alone(&self, event: &Event) -> Option<BotFace> {
        let machine = event.data["machine"].as_str().map(str::to_owned);
        let bot = event.data["bot"].as_str()?.to_owned();
        let state = event.data["state"].as_str()?.to_owned();
        let expression = event.data["expression"].as_str()?.to_owned();
        let unread_since = event.data["unread_since"].as_u64();
        let last = model::LastSaid::of(&event.data["last"]);
        let was = self.bot_states.lock().unwrap().insert(
            (machine.clone(), bot.clone()),
            BotSaid {
                seq: event.seq,
                state: state.clone(),
                expression: Some(expression.clone()),
                unread_since,
                last: last.clone(),
            },
        );
        let waits = event.data["quota_changed"] == true;
        was.is_some_and(|was| was.state == state && !waits)
            .then_some(BotFace {
                machine,
                bot,
                expression,
                unread_since,
                last,
            })
    }
}

/// What the face of a bot plays once: its machine (none for this one), its id, and whether
/// something went wrong or well.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BotReaction {
    pub machine: Option<String>,
    pub bot: String,
    pub error: bool,
    /// The number of its event, which no other reaction has.
    pub nth: u64,
}

/// How old a reaction may be to be played: one of before, read as the link catches up, is not.
const FRESH_MS: u64 = 5_000;

fn reaction_of(event: &Event) -> Option<BotReaction> {
    if event.name != "bot.reaction"
        || flottille_core::store::now_ms().saturating_sub(event.at) > FRESH_MS
    {
        return None;
    }
    Some(BotReaction {
        machine: event.data["machine"].as_str().map(str::to_owned),
        bot: event.data["bot"].as_str()?.to_owned(),
        error: event.data["reaction"] == "error",
        nth: event.seq,
    })
}

/// The face of a bot that changed alone: its machine (none for this one), its id and the
/// expression its daemon says.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BotFace {
    pub machine: Option<String>,
    pub bot: String,
    pub expression: String,
    pub unread_since: Option<u64>,
    pub last: Option<model::LastSaid>,
}

impl Seen {
    /// Asks for the session `id` in the reads of the shell from now on, and reads it now: a page
    /// asked for a session the list left out shows it once read.
    pub fn want(&self, id: &str) {
        if !self.wanted.lock().unwrap().insert(id.to_owned()) {
            return;
        }
        self.read_now(refresh::AGENTS);
    }

    /// Whether the window is hidden: hidden, it goes without the whole read ([`WHOLE_EVERY`]),
    /// which one that is due makes as it is shown again.
    pub fn set_hidden(&self, hidden: bool) {
        self.hidden.store(hidden, Ordering::SeqCst);
        if self.whole_wait() == Some(Duration::ZERO) {
            self.read_now(refresh::ALL);
        }
    }

    fn read_now(&self, lists: Lists) {
        if let Some(reread) = self.reread.0.lock().unwrap().as_ref() {
            reread(lists);
        }
    }

    fn whole_every(&self) -> Duration {
        self.whole_every.unwrap_or(WHOLE_EVERY)
    }

    /// How long until all the lists are to be read together; `None` while nothing asks for it.
    fn whole_wait(&self) -> Option<Duration> {
        let due = *self.whole_due.lock().unwrap();
        due.filter(|_| !self.hidden.load(Ordering::SeqCst))
            .map(|due| due.saturating_duration_since(Instant::now()))
    }

    /// Whether the session `id` was asked for and the daemon still has it, as far as the link
    /// knows.
    pub fn wants(&self, id: &str) -> bool {
        self.wanted.lock().unwrap().contains(id)
    }
}

/// What starts a read of the shell on the link's own thread and connection.
#[derive(Default)]
struct Reread(Mutex<Option<ReadNow>>);

/// Starts a read of the lists it is given.
type ReadNow = Box<dyn Fn(Lists) + Send + Sync>;

impl std::fmt::Debug for Reread {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Reread")
    }
}

/// How long a request of the link may wait before the window says Flottille is not answering.
pub const NOT_ANSWERING: Duration = Duration::from_secs(30);

/// [`NOT_ANSWERING`], or what a scenario of the window set for the window it opens on its thread.
pub(crate) fn not_answering() -> Duration {
    #[cfg(feature = "test-support")]
    if let Some(limit) = NOT_ANSWERING_HERE.with(std::cell::Cell::get) {
        return limit;
    }
    NOT_ANSWERING
}

#[cfg(feature = "test-support")]
thread_local! {
    static NOT_ANSWERING_HERE: std::cell::Cell<Option<Duration>> =
        const { std::cell::Cell::new(None) };
}

/// For a scenario of the window: the windows opened on this thread say Flottille is not
/// answering after `limit`, not [`NOT_ANSWERING`]. A thread of its own, so that the scenarios
/// that run beside it keep the production's.
#[cfg(feature = "test-support")]
pub fn not_answering_after_on_this_thread(limit: Duration) {
    NOT_ANSWERING_HERE.with(|here| here.set(Some(limit)));
}

/// What a scenario of the window set in the place of [`WHOLE_EVERY`] for the links it makes.
fn whole_every_here() -> Option<Duration> {
    #[cfg(feature = "test-support")]
    return WHOLE_EVERY_HERE.with(std::cell::Cell::get);
    #[cfg(not(feature = "test-support"))]
    None
}

#[cfg(feature = "test-support")]
thread_local! {
    static WHOLE_EVERY_HERE: std::cell::Cell<Option<Duration>> =
        const { std::cell::Cell::new(None) };
}

/// For a scenario of the window: the links made on this thread read all their lists together
/// `every` so long, not each minute. A thread of its own, as [`not_answering_after_on_this_thread`].
#[cfg(feature = "test-support")]
pub fn whole_every_on_this_thread(every: Duration) {
    WHOLE_EVERY_HERE.with(|here| here.set(Some(every)));
}

/// How long the link waits for nothing before it asks Flottille whether it still answers.
const PING: Duration = Duration::from_secs(15);

const FIRST_RETRY: Duration = Duration::from_millis(100);
const LAST_RETRY: Duration = Duration::from_secs(5);
/// A connection that lasted this long held: the next one is tried at once again.
const HELD: Duration = Duration::from_secs(10);
/// How often the link tries again while the daemon migrates its store: it listens soon after.
const UPDATING_RETRY: Duration = Duration::from_millis(250);
/// Events that come together are taken in one go before what they change is read again: once
/// they pause this long, or this long after the first of them at most, so that an agent
/// streaming without a pause does not hold the rest back.
const QUIET: Duration = Duration::from_millis(40);
const LONGEST: Duration = Duration::from_millis(250);

/// How long to wait for more events, when what they change was first known to be stale at
/// `since`; `None` (as long as it takes) when nothing is.
pub(crate) fn quiet_wait(since: Option<Instant>) -> Option<Duration> {
    since.map(|since| QUIET.min(LONGEST.saturating_sub(since.elapsed())))
}

/// Starts the link's thread. It ends when the receiver is dropped.
pub fn spawn(connect: Connect) -> (UnboundedReceiver<Update>, Arc<Seen>) {
    let (sender, receiver) = unbounded();
    (receiver, spawn_into(connect, sender))
}

/// Starts the link's thread, sending its updates to `sender`.
pub fn spawn_into(connect: Connect, sender: impl Into<Updates>) -> Arc<Seen> {
    spawn_aimed_into(connect, Arc::default(), sender)
}

/// [`spawn_into`], on connections made to the machine shown, whose generation is `aimed`: what
/// the link reads and says is stamped with the generation its connection was made for.
pub fn spawn_aimed_into(
    connect: Connect,
    aimed: Arc<AtomicU64>,
    sender: impl Into<Updates>,
) -> Arc<Seen> {
    let sender: Updates = sender.into();
    let seen = Arc::new(Seen {
        aimed,
        whole_every: whole_every_here(),
        ..Seen::default()
    });
    let shared = seen.clone();
    let watched = (seen.asking.clone(), sender.clone());
    let limit = not_answering();
    std::thread::Builder::new()
        .name("flottille-link".into())
        .spawn(move || run(connect, sender, shared))
        .expect("a thread for the link to Flottille");
    std::thread::Builder::new()
        .name("flottille-link-watch".into())
        .spawn(move || watch(&watched.0, &watched.1, limit))
        .expect("a thread watching the link to Flottille");
    seen
}

fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |since| {
            u64::try_from(since.as_millis()).unwrap_or(u64::MAX)
        })
}

/// Says when what the link asked waits past `limit`, and when it is answered after that; ends
/// with the window.
fn watch(asking: &AtomicU64, updates: &Updates, limit: Duration) {
    let limit_ms = u64::try_from(limit.as_millis()).unwrap_or(u64::MAX);
    let mut told = None;
    while !updates.is_closed() {
        std::thread::sleep((limit / 10).min(Duration::from_millis(500)));
        let since = Some(asking.load(Ordering::SeqCst)).filter(|since| *since != 0);
        let late = since.filter(|since| now_ms().saturating_sub(*since) > limit_ms);
        match (late, told) {
            (Some(since), None) => {
                told = Some(since);
                let _ = updates.unbounded_send(Update::NotAnswering(Some(since)));
            }
            // The request it was told of was answered, or the connection broke.
            (_, Some(said)) if since != Some(said) => {
                told = None;
                let _ = updates.unbounded_send(Update::NotAnswering(None));
            }
            _ => {}
        }
    }
}

/// How the log names the window's link to a machine: `link`, or `link to <machine>`.
fn name_of(updates: &Updates) -> String {
    match &updates.machine {
        Some(machine) => format!("link to {machine}"),
        None => "link".into(),
    }
}

fn run(connect: Connect, updates: Updates, seen: Arc<Seen>) {
    let mut retry = FIRST_RETRY;
    let shell = ShellReads::default();
    let reads = ProviderReads::default();
    loop {
        let aimed = seen.aimed.load(Ordering::SeqCst);
        let why = match connect() {
            // Made while another machine was chosen: made again, for that one.
            Ok(_) if seen.aimed.load(Ordering::SeqCst) != aimed => continue,
            Ok(stream) => {
                let made = seen.connections.fetch_add(1, Ordering::Relaxed) + 1;
                updates
                    .log()
                    .info(format!("{} connection {made}: made", name_of(&updates)));
                let began = Instant::now();
                let followed = follow(stream, &connect, &updates, &seen, &shell, &reads);
                // The wait is short again only after a watch that held: one that breaks at
                // once (an answer it cannot read) is not made again ten times a second (#2143).
                if began.elapsed() >= HELD {
                    retry = FIRST_RETRY;
                }
                match followed {
                    Ok(()) => {
                        updates.log().info(format!("{}: ended", name_of(&updates)));
                        return;
                    }
                    Err(why) => {
                        updates.log().info(format!(
                            "{} connection {made}: lost: {why}",
                            name_of(&updates)
                        ));
                        why
                    }
                }
            }
            Err(error)
                if error.get_ref().is_some_and(|inner| {
                    inner.is::<StoreUpdating>() || inner.is::<Finishing>()
                }) =>
            {
                let update = match error.get_ref().is_some_and(|inner| inner.is::<Finishing>()) {
                    true => Update::Finishing(aimed),
                    false => Update::StoreUpdating(aimed),
                };
                if updates.unbounded_send(update).is_err() {
                    return;
                }
                std::thread::sleep(UPDATING_RETRY);
                retry = FIRST_RETRY;
                continue;
            }
            Err(error) => {
                let why = format!("cannot reach Flottille: {error}");
                updates.log().info(format!("{}: {why}", name_of(&updates)));
                why
            }
        };
        if updates
            .unbounded_send(Update::Disconnected(why, aimed))
            .is_err()
        {
            return;
        }
        std::thread::sleep(retry);
        retry = (retry * 2).min(LAST_RETRY);
    }
}

/// Follows one connection until it breaks (an error) or the window is gone (`Ok`).
fn follow(
    stream: UnixStream,
    connect: &Connect,
    updates: &Updates,
    seen: &Arc<Seen>,
    shell: &ShellReads,
    reads: &ProviderReads,
) -> Result<()> {
    updates.hold(&stream);
    let mut conn = Conn::new(stream).map_err(|e| e.to_string())?;
    conn.asking = Some(seen.asking.clone());
    conn.log = updates.log().clone();
    let last = seen.last_seq.load(Ordering::Relaxed);
    let after = (seen.connections.load(Ordering::Relaxed) > 1 || last > 0).then_some(last);
    // A window: the daemon reads the items at the window's rhythm while it is open.
    let started = conn.request("events.watch", json!({"after": after, "client": "window"}))?;
    if after.is_none() {
        seen.last_seq
            .store(started["after"].as_u64().unwrap_or(0), Ordering::Relaxed);
    }
    updates.log().info(match after {
        Some(after) => format!("{}: events resumed after event {after}", name_of(updates)),
        None => format!(
            "{}: events followed from event {}",
            name_of(updates),
            started["after"].as_u64().unwrap_or(0)
        ),
    });
    // Before the first snapshot, so that the nodes of the tree are made unfolded or folded as the
    // user left them. A daemon that cannot say leaves every fold at its default.
    if seen.connections.load(Ordering::Relaxed) == 1
        && let Ok(state) = conn.request("window.get", json!({}))
    {
        // The sessions that hold a draft: their rows say it before their pages are opened.
        let drafts = conn
            .request("draft.list", json!({}))
            .ok()
            .and_then(|listed| {
                listed["drafts"].as_array().map(|keys| {
                    keys.iter()
                        .filter_map(|key| key.as_str()?.strip_prefix("session:"))
                        .map(str::to_owned)
                        .collect()
                })
            })
            .unwrap_or_default();
        let kept = Update::Kept(
            crate::kept::Folds::of(&state["state"]),
            crate::arrange::Arrangement::of(&state["state"]["arrangement"]),
            drafts,
            names(&state["state"]["hidden"]),
            names(&state["state"]["hidden_bots"]),
        );
        if updates.unbounded_send(kept).is_err() {
            return Ok(());
        }
    }
    // A daemon too old to say it leaves the version section waiting.
    if let Ok(shown) = conn.request("update.show", json!({}))
        && updates.unbounded_send(Update::UpdateShown(shown)).is_err()
    {
        return Ok(());
    }
    if let Ok(shown) = conn.request("whatsnew.show", json!({}))
        && updates
            .unbounded_send(Update::WhatsNewShown(shown))
            .is_err()
    {
        return Ok(());
    }
    // A page that asks for a session the list left out has it read at once.
    let reread = {
        let (shell, connect, updates) = (shell.clone(), connect.clone(), updates.clone());
        let seen = Arc::downgrade(seen);
        move |lists| {
            if let Some(seen) = seen.upgrade() {
                shell.start(lists, &connect, &updates, &seen);
            }
        }
    };
    *seen.reread.0.lock().unwrap() = Some(Box::new(reread));
    // When what the shell shows, and the providers, were first known to be stale.
    let mut stale = Some(Instant::now());
    // Which of its lists are: all of them, as the events before this connection are not known.
    let mut lists = refresh::ALL;
    let mut providers = Some(Instant::now());
    let timings = conn.timings.clone();
    let mark = |event: &Event,
                stale: &mut Option<Instant>,
                lists: &mut Lists,
                providers: &mut Option<Instant>| {
        if let Some(timings) = &timings {
            timings.event_handled(&event.name, event.at);
        }
        // What an event that did not come said is not known.
        let mut touched = match note(seen, event) {
            true => refresh::ALL,
            false => refresh::touched(event),
        };
        // A bot's face that changed alone changes that face, with no read of the shell.
        if event.name == "bot.state" {
            match seen.face_alone(event) {
                Some(face) => {
                    let _ = updates.unbounded_send(Update::BotFace(face));
                }
                None => touched.add(refresh::BOTS.and(refresh::AGENTS)),
            }
        }
        if !touched.is_empty() {
            lists.add(touched);
            stale.get_or_insert_with(Instant::now);
        }
        if let Some(reaction) = reaction_of(event) {
            let _ = updates.unbounded_send(Update::BotReaction(reaction));
        }
        if about_providers(event) {
            providers.get_or_insert_with(Instant::now);
        }
        if let Some(changed) = settings_changed(event) {
            let _ = updates.unbounded_send(changed);
        }
        if event.name == "update.changed" {
            let _ = updates.unbounded_send(Update::UpdateShown(event.data.clone()));
        }
        if event.name == "whatsnew.changed" {
            let _ = updates.unbounded_send(Update::WhatsNewShown(event.data.clone()));
        }
        if event.name == "appearance.changed" {
            let _ = updates.unbounded_send(Update::AppearanceChanged);
        }
        if event.name.starts_with("service.") || event.name == "project.changed" {
            let _ = updates.unbounded_send(Update::ServicesChanged);
        }
        if let Some(forged) = model::Forged::of(event) {
            let _ = updates.unbounded_send(Update::Forged(forged));
        }
        if let Some(news) = model::News::of(event) {
            let _ = updates.unbounded_send(Update::News(news));
        }
        if extensions_of(event) {
            let _ = updates.unbounded_send(Update::Extensions);
        }
        if event.name == "agent.prompted"
            && let Some(agent) = event.data["agent"].as_str()
        {
            let _ = updates.unbounded_send(Update::Prompted(agent.to_owned()));
        }
        if let Some(link) = model::LinkShown::of(event) {
            let _ = updates.unbounded_send(Update::Link(link));
        }
        if let Some(project) = routines_of(event) {
            let _ = updates.unbounded_send(Update::Routines { project });
        }
        if event.name == "project.work_changed"
            && let Some(project) = event.data["project"].as_str()
        {
            let project = project.to_owned();
            let _ = updates.unbounded_send(Update::Work { project });
        }
        if event.name.starts_with("memory.") {
            let _ = updates.unbounded_send(Update::Memory {
                name: event.name.clone(),
                project: event.data["project"].as_str().map(str::to_owned),
                data: event.data.clone(),
            });
        }
        if let Some(rang) = model::Rang::of(event) {
            let _ = updates.unbounded_send(Update::Rang(rang));
        }
        if let Some((project, item)) = items_of(event) {
            let _ = updates.unbounded_send(Update::Items { project, item });
        }
    };
    // When the daemon last said anything: a link that heard nothing for `PING` asks it.
    let mut heard = Instant::now();
    loop {
        // Everything that came already, then a short quiet (or a short while at most), before
        // reading the shell again.
        let since = [stale, providers].into_iter().flatten().min();
        let wait = quiet_wait(since).unwrap_or_else(|| {
            // No longer than a part read meanwhile may ask for the whole.
            let ping = PING.saturating_sub(heard.elapsed()).min(seen.whole_every());
            seen.whole_wait().map_or(ping, |whole| ping.min(whole))
        });
        match conn.next_event(Some(wait))? {
            Some(event) => {
                heard = Instant::now();
                mark(&event, &mut stale, &mut lists, &mut providers);
            }
            // Nothing more came since a part was read: all of it once, then nothing.
            None if since.is_none() && seen.whole_wait() == Some(Duration::ZERO) => {
                *seen.whole_due.lock().unwrap() = None;
                shell.start(refresh::ALL, connect, updates, seen);
            }
            None if since.is_none() => {
                if heard.elapsed() >= PING {
                    conn.request("daemon.status", json!({}))?;
                    heard = Instant::now();
                }
            }
            None => {
                // Read off this connection, so that the events that come meanwhile are handled
                // as they come, never queued behind the read (#1744).
                if stale.take().is_some() {
                    let lists = std::mem::take(&mut lists);
                    shell.start(lists, connect, updates, seen);
                }
                if providers.take().is_some() {
                    reads.start(connect, updates);
                }
                if updates.is_closed() {
                    return Ok(());
                }
                // Events that came while it asked are queued: they are handled now.
                while let Some(event) = conn.queued() {
                    mark(&event, &mut stale, &mut lists, &mut providers);
                }
            }
        }
    }
}

/// The project whose routines an event says changed: a routine changed, a run ended or a result
/// was opened.
fn routines_of(event: &Event) -> Option<String> {
    matches!(
        event.name.as_str(),
        "routine.changed" | "routine.ran" | "routine.opened"
    )
    .then(|| event.data["project"].as_str().map(str::to_owned))
    .flatten()
}

/// The project whose pull requests and tickets an event says changed, and the item when it names
/// one: an `item.*`, a change of what the project declares, or a source's items forgotten.
fn items_of(event: &Event) -> Option<(String, Option<crate::items::ItemKey>)> {
    let data = &event.data;
    let text = |field: &str| data[field].as_str().map(str::to_owned);
    match event.name.as_str() {
        "project.changed" => Some((text("name")?, None)),
        "items.forgotten" => Some((text("project")?, None)),
        name if name.starts_with("item.") => {
            let item = crate::items::ItemKey {
                kind: text("kind")?,
                repository: text("repository").unwrap_or_default(),
                key: text("key")?,
            };
            Some((text("project")?, Some(item)))
        }
        _ => None,
    }
}

/// Whether an event may change what the window draws in the places of a part of Flottille: one
/// switched, a review's guidance or findings changed, a project's file
/// changed (its own switch is there) or a project added or removed.
fn extensions_of(event: &Event) -> bool {
    let name = event.name.as_str();
    name == "extension.changed"
        || name.starts_with("review.")
        || name.starts_with("connection.")
        || matches!(
            name,
            "project.changed" | "project.added" | "project.removed"
        )
}

/// Whether an event may change what `provider.list` says: a provider enabled or disabled, or a
/// session opened or given another model, or the models of a provider read, which say the models
/// it offers and the efforts of the one a session has.
fn about_providers(event: &Event) -> bool {
    event.name.starts_with("provider.")
        // All machines' judge and new session are what `provider.list` says too.
        || event.name == "settings.shared_changed"
        || event.name == "agent.started"
        || event.name == "agent.options_taken"
}

/// What an event says changed of the machine's settings, which its Settings read again: from
/// the shell's link, and from the bell link of another machine, which follows it while its
/// Settings are shown (#1476).
fn settings_changed(event: &Event) -> Option<Update> {
    let text = |key: &str| event.data[key].as_str().map(str::to_owned);
    let name = event.name.as_str();
    if let Some(said) = name.strip_prefix("connection.")
        && matches!(
            said,
            "signed_in" | "sign_in_failed" | "signed_out" | "tokens_unsaved"
        )
    {
        return Some(Update::SignIn {
            said: said.to_owned(),
            name: text("name").unwrap_or_default(),
            why: text("why"),
        });
    }
    Some(match name {
        "judge.changed" => Update::TextChanged {
            judge: true,
            project: None,
        },
        // What a new bot starts with is read beside what every bot is told.
        "rules.changed" | "bot.starts_changed" => Update::TextChanged {
            judge: false,
            project: text("project"),
        },
        "about.changed" => Update::AboutChanged,
        "settings.shared_changed"
        | "provider.new_session_changed"
        | "provider.new_session_title_rule_changed"
        | "provider.judge_changed"
        | "extension.changed"
        | "connection.changed" => Update::SharedChanged,
        "settings.share_refused" => Update::ShareRefused {
            name: text("name").unwrap_or_default(),
            why: text("why").unwrap_or_default(),
            answered: event.data["answered"].as_bool().unwrap_or(true),
            kept_here: text("kept_here"),
        },
        "developer.changed" => Update::DeveloperChanged,
        "developer.reported" => Update::FindingsChanged,
        "workspaces_folder.changed" => Update::WorkspacesFolderChanged {
            project: text("project"),
        },
        "notifications.settings_changed" => Update::NotificationSettingsChanged,
        "vault.changed" => Update::VaultChanged,
        "key.changed" => Update::KeysChanged,
        // One of another machine is named alone.
        "bot.updated" => match event.data["bot"].as_str() {
            Some(id) => Update::BotTouched(id.to_owned()),
            None => Update::BotChanged(event.data["bot"]["id"].as_str()?.to_owned()),
        },
        "signin.changed" => Update::ProgramSignIn {
            login: crate::actions::Login {
                program: text("program").unwrap_or_default(),
                account: text("account"),
            },
            state: text("state").unwrap_or_default(),
            why: text("why"),
        },
        "sessions.changed" => Update::SessionsChanged,
        "compaction.changed" => Update::CompactionChanged,
        "tool_results.changed" => Update::ToolResultsChanged,
        _ => return None,
    })
}

/// The providers' reads, one at a time: they run on a thread and a connection of their own, with
/// a bounded wait, so that the events are never held behind them (`--version` may take seconds).
/// A read asked while one is in flight only marks that another is due, which the thread makes
/// when its read ends: a lead starting many sessions against a slow daemon gives a read and a
/// last one, not one read each.
#[derive(Clone, Default)]
struct ProviderReads(Arc<Mutex<ReadState>>);

#[derive(Default)]
struct ReadState {
    running: bool,
    due: bool,
}

impl ProviderReads {
    fn start(&self, connect: &Connect, updates: &Updates) {
        let (reads, connect, updates) = (self.clone(), connect.clone(), updates.clone());
        self.begin(move || {
            std::thread::Builder::new()
                .name("flottille-providers".into())
                .spawn(move || reads.run(&connect, &updates))
                .map(drop)
        });
    }

    /// Runs `spawn` when no read is in flight, else marks that another is due. A thread that
    /// cannot start is told and skipped: the next event asks again.
    fn begin(&self, spawn: impl FnOnce() -> std::io::Result<()>) {
        if !self.ask() {
            return;
        }
        if let Err(error) = spawn() {
            eprintln!("flottille: the providers cannot be read: {error}");
            *self.0.lock().unwrap() = ReadState::default();
        }
    }

    /// Whether to read now; when a read is in flight, it will read again when it ends.
    fn ask(&self) -> bool {
        let mut state = self.0.lock().unwrap();
        if state.running {
            state.due = true;
            return false;
        }
        state.running = true;
        true
    }

    /// A read ended: whether another is due. When none is, no read is in flight any more.
    fn ended(&self) -> bool {
        let mut state = self.0.lock().unwrap();
        state.running = std::mem::take(&mut state.due);
        state.running
    }

    fn run(&self, connect: &Connect, updates: &Updates) {
        loop {
            // Numbered as it is asked, whoever asks (`providers::next_read`).
            let read = crate::providers::next_read();
            if let Some(listed) =
                crate::actions::read_providers(connect, crate::actions::BOUNDS.quick)
            {
                let _ = updates.unbounded_send(Update::Providers(read, listed));
            }
            if !self.ended() {
                return;
            }
        }
    }
}

/// The reads of what the shell shows, one at a time as the providers' are ([`ProviderReads`]), on
/// a thread and a connection of their own: the link handles the events while one runs, never
/// queued behind its ten requests (#1744). A read asked while one runs marks that another is due,
/// which starts when it ends. A read that fails is tried again after a while, as a link connects
/// again.
#[derive(Clone, Default)]
struct ShellReads {
    one_at_a_time: ProviderReads,
    /// The lists the next read reads, those of each event since the last one began.
    due: Arc<Mutex<Lists>>,
    /// The message each root of a daemon of before is titled by, kept from a read to the next.
    briefs: Arc<Mutex<Briefs>>,
    /// The connection the reads are made on, with the generation of the machine it reaches: kept
    /// from a read to the next (to another machine, each is a tunnel), made again once broken.
    kept: Arc<Mutex<Option<(u64, Conn)>>>,
}

impl ShellReads {
    fn start(&self, lists: Lists, connect: &Connect, updates: &Updates, seen: &Arc<Seen>) {
        self.due.lock().unwrap().add(lists);
        let (reads, connect, updates, seen) =
            (self.clone(), connect.clone(), updates.clone(), seen.clone());
        self.one_at_a_time.begin(move || {
            std::thread::Builder::new()
                .name("flottille-shell-read".into())
                .spawn(move || reads.run(&connect, &updates, &seen))
                .map(drop)
        });
    }

    fn run(&self, connect: &Connect, updates: &Updates, seen: &Seen) {
        let mut retry = FIRST_RETRY;
        loop {
            if updates.is_closed() {
                return;
            }
            match self.read(connect, seen) {
                // Read for another machine than the one shown now: that one is read on its link.
                Ok(None) => {}
                Ok(Some((snapshot, aimed))) => {
                    retry = FIRST_RETRY;
                    if updates
                        .unbounded_send(Update::Snapshot(snapshot, aimed))
                        .is_err()
                    {
                        return;
                    }
                    seen.snapshots.fetch_add(1, Ordering::Relaxed);
                }
                Err(why) => {
                    eprintln!("flottille: what the window shows cannot be read: {why}");
                    std::thread::sleep(retry);
                    retry = (retry * 2).min(LAST_RETRY);
                    continue;
                }
            }
            if !self.one_at_a_time.ended() {
                return;
            }
        }
    }

    /// One read, stamped with the generation of the machine it was made for; `None` when another
    /// machine was chosen meanwhile.
    fn read(&self, connect: &Connect, seen: &Seen) -> Result<Option<(Snapshot, u64)>> {
        let aimed = seen.aimed.load(Ordering::SeqCst);
        let mut kept = self.kept.lock().unwrap();
        let mut conn = match kept.take() {
            Some((made_for, conn)) if made_for == aimed => conn,
            _ => {
                let stream =
                    connect().map_err(|error| format!("cannot reach Flottille: {error}"))?;
                if seen.aimed.load(Ordering::SeqCst) != aimed {
                    return Ok(None);
                }
                let mut conn = Conn::new(stream).map_err(|e| e.to_string())?;
                conn.asking = Some(seen.asking.clone());
                conn
            }
        };
        let mut briefs = self.briefs.lock().unwrap();
        // Taken before the read: an event that comes meanwhile has its lists read by the next one.
        let due = std::mem::take(&mut *self.due.lock().unwrap());
        // A read that fails leaves its connection behind: the next one makes another, and reads
        // what this one did not.
        let snapshot = read(&mut conn, &mut briefs, seen, aimed, due)
            .inspect_err(|_| self.due.lock().unwrap().add(due))?;
        *kept = Some((aimed, conn));
        Ok((seen.aimed.load(Ordering::SeqCst) == aimed).then_some((snapshot, aimed)))
    }
}

/// Counts the event: whether some before it did not come.
fn note(seen: &Seen, event: &Event) -> bool {
    let last = seen.last_seq.swap(event.seq, Ordering::Relaxed);
    let gap = last != 0 && event.seq != last + 1;
    if gap {
        seen.gaps.fetch_add(1, Ordering::Relaxed);
    }
    seen.events.fetch_add(1, Ordering::Relaxed);
    if event.name == "project.changed" {
        seen.project_changes.fetch_add(1, Ordering::Relaxed);
    }
    gap
}

/// Whether an event changes what the shell shows (`refresh`).
pub(crate) fn matters(event: &Event) -> bool {
    !refresh::touched(event).is_empty()
}

/// A fresh read of everything the shell shows, on any connection.
pub fn read_once(stream: UnixStream) -> Result<Snapshot> {
    let mut conn = Conn::new(stream).map_err(|e| e.to_string())?;
    let (mut briefs, seen) = (Briefs::default(), Seen::default());
    read(&mut conn, &mut briefs, &seen, 0, refresh::ALL)
}

/// The message each root is titled by, and how far the search for it has gone: read of a daemon
/// of before #2502 alone, whose list does not say its sessions' titles (`shown_title`).
#[derive(Default)]
struct Briefs {
    texts: HashMap<String, String>,
    /// For a root whose first message is a greeting: the last event read of its conversation, so
    /// that each read goes on from there.
    scanned: HashMap<String, u64>,
    known: Known,
}

/// The lists of the last read of a machine, which stay when one of them cannot be read, or not to
/// its end: a part of a list never takes the place of the whole one known.
#[derive(Default)]
struct Known {
    /// The generation of the machine they are of (`Seen::aimed`).
    aimed: u64,
    lists: HashMap<&'static str, Arc<Value>>,
    needs: Option<HashSet<String>>,
    /// The last event seen as the bots were read.
    bots_from: u64,
    /// When that read of the bots began; `None` when it failed.
    bots_read_at: Option<Instant>,
    /// Why the desktop shows no notification, when it does not.
    desktop_why: Option<String>,
    /// Those that were not read whole: read again each time, until they are.
    unread: Lists,
    /// When all of them were last read together.
    whole_at: Option<Instant>,
}

/// Once a part of its lists was read alone, how long after they were last read together the shell
/// reads them all again, events or not: what no event says (a file of the user's edited by hand)
/// shows by then. A window at rest since asks for nothing, and nor does one that is hidden.
const WHOLE_EVERY: Duration = Duration::from_secs(60);

impl Known {
    /// What to show of the list `method`, `read` of it and `failed` when the daemon refused a page:
    /// what is missing is said in `unread`. A method a daemon of before does not know reads as
    /// nothing, unsaid.
    fn or(
        &self,
        method: &str,
        (read, failed): (Value, Option<String>),
        unread: &mut Vec<String>,
    ) -> Value {
        match failed {
            Some(why) if unknown_method(&why) => read,
            Some(why) => {
                unread.push(pages::not_read(method, &why));
                let known = self.lists.get(method).filter(|known| !known.is_null());
                known.map_or(read, |known| (**known).clone())
            }
            None => {
                if read["more"] == true {
                    unread.push(pages::cut(method));
                }
                read
            }
        }
    }
}

impl Briefs {
    /// The title follows the first message of the user that is more than a greeting: the first
    /// message is no title when it says no work, and the later ones are looked through, once. A
    /// page that cannot be read stops it, said (`Err`), and leaves the rest of the read as it is.
    fn follow(&mut self, conn: &mut Conn, id: &str) -> Result<std::result::Result<(), String>> {
        let mut after = self.scanned.get(id).copied().unwrap_or(0);
        loop {
            let shown = match conn.ask("agent.show", json!({"agent": id, "after": after}))? {
                Ok(shown) => shown,
                Err(why) => {
                    self.scanned.insert(id.to_owned(), after);
                    return Ok(Err(pages::not_read("agent.show", &why)));
                }
            };
            for event in shown["events"].as_array().into_iter().flatten() {
                after = event["seq"].as_u64().unwrap_or(after);
                if event["name"] != "agent.prompted" {
                    continue;
                }
                let text = event["data"]["text"].as_str().unwrap_or_default();
                let said = sections(text)
                    .into_iter()
                    .filter(|(kind, _)| matches!(kind.as_str(), "" | "user"))
                    .find(|(_, body)| !title_of(body).is_empty());
                if let Some((_, body)) = said {
                    self.texts.insert(id.to_owned(), body);
                    return Ok(Ok(()));
                }
            }
            if shown["more"] != true {
                self.scanned.insert(id.to_owned(), after);
                return Ok(Ok(()));
            }
        }
    }
}

/// A list read whole, page by page, each asked with `ask`: what was read of it (`Null` when nothing
/// was), and why the rest was not when the daemon refused it. Only the connection's own failure is
/// an error.
pub(crate) fn whole_by(
    method: &str,
    params: Value,
    mut ask: impl FnMut(Value) -> Result<std::result::Result<Value, String>>,
) -> Result<(Value, Option<String>)> {
    let mut pages = Pages::new(method, params);
    loop {
        match ask(pages.params())? {
            Ok(answer) => {
                if !pages.add(answer) {
                    return Ok((pages.read(), None));
                }
            }
            Err(why) => {
                if !pages.refused(&why) {
                    return Ok((pages.read(), Some(why)));
                }
            }
        }
    }
}

/// [`whole_by`], on `conn`.
pub(crate) fn whole(
    conn: &mut Conn,
    method: &str,
    params: Value,
) -> Result<(Value, Option<String>)> {
    whole_by(method, params, |params| conn.ask(method, params))
}

/// Whether a daemon refused a request for a method it does not know: one of before it.
pub(crate) fn unknown_method(why: &str) -> bool {
    why.contains("unknown method")
}

/// Whether a daemon of a version before an argument refused it.
fn unknown_argument(why: &str) -> bool {
    why.contains("unknown field")
}

/// Whether the daemon said the title of the session of `root`, be it that it has none yet.
fn says_its_title(root: &Value) -> bool {
    root["shown_title"].is_string()
}

/// What the shell shows, `due` of its lists read, the others as they were last read. `aimed`, the
/// generation of the machine `conn` reaches.
fn read(
    conn: &mut Conn,
    briefs: &mut Briefs,
    seen: &Seen,
    aimed: u64,
    due: Lists,
) -> Result<Snapshot> {
    if briefs.known.aimed != aimed {
        briefs.known = Known {
            aimed,
            ..Known::default()
        };
    }
    let known = &briefs.known;
    let every = seen.whole_every();
    let hidden = seen.hidden.load(Ordering::SeqCst);
    let whole_at = known
        .whole_at
        .filter(|at| due != refresh::ALL && (hidden || at.elapsed() < every));
    let due = match whole_at {
        Some(_) => due.and(known.unread),
        None => refresh::ALL,
    };
    // The last event seen as the read begins: what an event says after it is newer than the read.
    let from = seen.last_seq.load(Ordering::Relaxed);
    // Each read fails alone (an answer past what a link carries): the rest is shown, and the
    // window says what is missing (`Snapshot::not_read`).
    let mut unread = Vec::new();
    let mut missing = refresh::NONE;
    let mut part = |conn: &mut Conn, list: Lists, method: &'static str, params: Value| {
        if !due.have(list)
            && let Some(known) = known.lists.get(method)
        {
            return Ok::<_, String>(known.clone());
        }
        let before = unread.len();
        let read = known.or(method, whole(conn, method, params)?, &mut unread);
        if unread.len() > before {
            missing.add(list);
        }
        Ok(Arc::new(read))
    };
    let projects = part(conn, refresh::PROJECTS, "project.list", json!({}))?;
    let workspaces = part(conn, refresh::WORKSPACES, "workspace.list", json!({}))?;
    let approvals = part(conn, refresh::APPROVALS, "approval.list", json!({}))?;
    let vault_asks = part(conn, refresh::VAULT, "vault.asks", json!({}))?;
    let commands = part(conn, refresh::RUNS, "run.list", json!({}))?;
    let subscriptions = part(conn, refresh::SUBSCRIPTIONS, "subscription.list", json!({}))?;
    let latest = json!({"limit": 1000});
    let notifications = part(conn, refresh::NOTIFICATIONS, "notifications.list", latest)?;
    let begun = Instant::now();
    // A daemon of before has no bot, and none is said missing; nor has it routines.
    let bots = part(conn, refresh::BOTS, "bot.list", json!({}))?;
    let routines = part(conn, refresh::ROUTINES, "routine.list", json!({}))?;
    // Those kept are as old as their own read, whenever they are shown (#2517).
    let (bots_from, bots_read_at) = match due.have(refresh::BOTS) {
        true => (from, (!missing.have(refresh::BOTS)).then_some(begun)),
        false => (known.bots_from, known.bots_read_at),
    };
    // A daemon that does not know the method says nothing of it: the machine shown may be older.
    let desktop_why = match due.have(refresh::NOTIFICATIONS) {
        false => known.desktop_why.clone(),
        true => conn
            .ask("notifications.status", json!({}))?
            .ok()
            .filter(|status| status["desktop"]["shows"] == false)
            .map(|status| {
                status["desktop"]["why"]
                    .as_str()
                    .unwrap_or("no notification server answers")
                    .to_owned()
            }),
    };
    let kept = known.lists.get("agent.list").zip(known.needs.as_ref());
    let (agents, needs_user) = match kept.filter(|_| !due.have(refresh::AGENTS)) {
        Some((agents, needs)) => (agents.clone(), needs.clone()),
        None => {
            let before = unread.len();
            let read = read_agents(conn, briefs, seen, &mut unread)?;
            if unread.len() > before {
                missing.add(refresh::AGENTS);
            }
            read
        }
    };
    let mut snapshot = Snapshot::build(Answers {
        projects: &projects,
        workspaces: &workspaces,
        agents: &agents,
        approvals: &approvals,
        vault_asks: &vault_asks,
        needs_user: &needs_user,
        briefs: &briefs.texts,
        commands: &commands,
        subscriptions: &subscriptions,
    });
    snapshot.set_notifications(&notifications);
    snapshot.bots_read_at = bots_read_at;
    if !bots.is_null() {
        snapshot.set_bots(&bots);
        seen.bots_read(bots_from, &mut snapshot.bots);
    }
    if !routines.is_null() {
        snapshot.set_routines(&routines);
    }
    snapshot.desktop_why = desktop_why.clone();
    snapshot.project_changes = seen.project_changes.load(Ordering::Relaxed);
    snapshot.not_read = unread;
    *seen.whole_due.lock().unwrap() = whole_at.map(|at| at + every);
    briefs.known = Known {
        aimed,
        lists: HashMap::from([
            ("project.list", projects),
            ("workspace.list", workspaces),
            ("agent.list", agents),
            ("approval.list", approvals),
            ("vault.asks", vault_asks),
            ("run.list", commands),
            ("subscription.list", subscriptions),
            ("notifications.list", notifications),
            ("bot.list", bots),
            ("routine.list", routines),
        ]),
        needs: Some(needs_user),
        bots_from,
        bots_read_at,
        desktop_why,
        unread: missing,
        whole_at: whole_at.or_else(|| Some(Instant::now())),
    };
    Ok(snapshot)
}

/// The agents the shell shows, and which sessions need the user; what cannot be read is said in
/// `unread` and stays as it was known.
fn read_agents(
    conn: &mut Conn,
    briefs: &mut Briefs,
    seen: &Seen,
    unread: &mut Vec<String>,
) -> Result<(Arc<Value>, HashSet<String>)> {
    // The live trees and the sessions that ended last, as many as another machine's "Ended"
    // shows: not every agent that ever ran (#1744). A daemon of before lists them all.
    let live = json!({"live": true, "ended": ENDED_THERE});
    let mut listed = whole(conn, "agent.list", live)?;
    if listed.1.as_deref().is_some_and(unknown_argument) {
        listed = whole(conn, "agent.list", json!({}))?;
    }
    let mut agents = briefs.known.or("agent.list", listed, unread);
    if agents["agents"].is_null() {
        agents = json!({"agents": []});
    }
    read_wanted(conn, &mut agents, seen)?;
    let needs_user = needing_the_user(conn, &briefs.known, unread)?;
    // Those whose title the list says need nothing more.
    let roots: Vec<&str> = agents["agents"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|agent| agent["parent"].is_null() && !says_its_title(agent))
        .filter_map(|agent| agent["id"].as_str())
        .collect();
    // A root's first message is its brief and never changes: read once.
    let now = seen.last_seq.load(Ordering::Relaxed);
    for id in roots {
        if !briefs.texts.contains_key(id) {
            let shown = match conn.ask("agent.show", json!({"agent": id, "after": now}))? {
                Ok(shown) => shown,
                Err(why) => {
                    unread.push(pages::not_read("agent.show", &why));
                    continue;
                }
            };
            let brief = shown["agent"]["brief"].as_str().unwrap_or_default();
            briefs.texts.insert(id.to_owned(), brief.to_owned());
        }
        if title_of(&briefs.texts[id]).is_empty()
            && let Err(why) = briefs.follow(conn, id)?
        {
            unread.push(why);
        }
    }
    Ok((Arc::new(agents), needs_user))
}

/// The trees of the sessions a page asked for that the list left out, added to it; one the
/// daemon no longer has is asked for no more.
fn read_wanted(conn: &mut Conn, agents: &mut Value, seen: &Seen) -> Result<()> {
    let wanted: Vec<String> = seen.wanted.lock().unwrap().iter().cloned().collect();
    let Some(listed) = agents["agents"].as_array_mut() else {
        return Ok(());
    };
    let mut known: HashSet<String> = listed
        .iter()
        .filter_map(|agent| agent["id"].as_str().map(str::to_owned))
        .collect();
    for id in &wanted {
        if known.contains(id) {
            continue;
        }
        match conn.ask("agent.tree", json!({"agent": id}))? {
            Ok(tree) => {
                for entry in tree["agents"].as_array().into_iter().flatten() {
                    let agent = &entry["agent"];
                    if let Some(id) = agent["id"].as_str()
                        && known.insert(id.to_owned())
                    {
                        listed.push(agent.clone());
                    }
                }
            }
            Err(_) => {
                seen.wanted.lock().unwrap().remove(id);
            }
        }
    }
    Ok(())
}

/// The sessions the daemon says need the user, by their ids: the window does not decide this
/// itself. What cannot be read is said in `unread` and leaves those known.
fn needing_the_user(
    conn: &mut Conn,
    known: &Known,
    unread: &mut Vec<String>,
) -> Result<HashSet<String>> {
    let why = match conn.ask("agent.trees", json!({"needs_user": true}))? {
        Ok(needing) => {
            return Ok(needing["sessions"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|id| id.as_str().map(str::to_owned))
                .collect());
        }
        Err(why) if unknown_argument(&why) => return needing_in_the_trees(conn, known, unread),
        Err(why) => why,
    };
    unread.push(pages::not_read("agent.trees", &why));
    Ok(known.needs.clone().unwrap_or_default())
}

/// The same, read in the whole trees of the live roots, a page of them at a time: what a daemon
/// of before #2485 gives. A page that cannot be read leaves what the pages before it found.
fn needing_in_the_trees(
    conn: &mut Conn,
    known: &Known,
    unread: &mut Vec<String>,
) -> Result<HashSet<String>> {
    let mut found = HashSet::new();
    let mut before: Option<String> = None;
    loop {
        let page = match conn.ask("agent.trees", json!({"before": before}))? {
            Ok(page) => page,
            Err(why) => {
                unread.push(pages::not_read("agent.trees", &why));
                return Ok(known.needs.clone().unwrap_or(found));
            }
        };
        let trees = page["trees"]
            .as_array()
            .map(Vec::as_slice)
            .unwrap_or_default();
        // The root, and the sessions its agents lead, which its tree holds (#1537).
        let sessions = trees.iter().flat_map(|tree| {
            std::iter::once(&tree["status"]).chain(
                tree["agents"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .skip(1)
                    .filter(|entry| entry["agent"]["parent"].is_null()),
            )
        });
        for entry in sessions {
            if entry["needs_user"] == true {
                let id = entry["agent"]["id"].as_str().unwrap_or_default();
                found.insert(id.to_owned());
            }
        }
        before = trees
            .last()
            .and_then(|tree| tree["status"]["agent"]["id"].as_str())
            .map(str::to_owned);
        if page["more"] != true || before.is_none() {
            return Ok(found);
        }
    }
}

/// Follows the notification centre of the machine `connect` reaches, for the bell (#1280): read
/// at each connection and whenever a notification comes, is read or is answered there. Its
/// update is read too, again once it changed, for its row among the machines (#2790). Its
/// settings and its providers follow too while its pages are shown (#1476, #1483): its events say
/// what changed, and the providers are read again, off this link ([`ProviderReads`]), so that a
/// daemon slow to list them never holds its notices. Connects again with a backoff, which starts
/// over only once the machine was read: a connection that this machine's daemon makes and the
/// other refuses at once is no reason to ask again at once. The events resume after the last one
/// seen, so that nothing made while it was cut is lost. Ends with its updates.
pub fn spawn_bell_into(connect: Connect, updates: Updates, heard: Arc<Seen>) {
    std::thread::Builder::new()
        .name("flottille-bell".into())
        .spawn(move || {
            let mut retry = FIRST_RETRY;
            let mut last = None;
            let reads = ProviderReads::default();
            let name = name_of(&updates);
            while !updates.is_closed() {
                let why = match connect() {
                    Ok(stream) => {
                        match follow_bell(
                            stream, &connect, &updates, &reads, &mut retry, &mut last, &heard,
                        ) {
                            Ok(()) => return,
                            Err(why) => why,
                        }
                    }
                    Err(error) => error.to_string(),
                };
                updates
                    .log()
                    .info(format!("{name} (its bell): lost: {why}"));
                std::thread::sleep(retry);
                retry = (retry * 2).min(LAST_RETRY);
            }
        })
        .expect("a thread for the bell of another machine");
}

fn follow_bell(
    stream: UnixStream,
    connect: &Connect,
    updates: &Updates,
    reads: &ProviderReads,
    retry: &mut Duration,
    last: &mut Option<u64>,
    seen: &Seen,
) -> Result<()> {
    updates.hold(&stream);
    let mut conn = Conn::new(stream).map_err(|e| e.to_string())?;
    conn.log = updates.log().clone();
    // The first connection starts after the events there are; a later one, after the last it saw.
    let started = conn.request("events.watch", json!({"after": *last}))?;
    if last.is_none() {
        *last = Some(started["after"].as_u64().unwrap_or(0));
    }
    // What a page of the machine is behind of, when its own link stops (#2143): the events
    // received, never the last one stored there, which may be one no watch is sent (a bot's
    // compaction) and would leave its pages behind for good.
    let hear = |seq: u64| seen.last_seq.fetch_max(seq, Ordering::Relaxed);
    // Only a provider's own events: a session's start says no change of the providers here.
    let providers_of = |event: &Event| event.name.starts_with("provider.");
    let about = |event: &Event| event.name.starts_with("notifications.");
    let mut stale = Some(Instant::now());
    let mut providers: Option<Instant> = None;
    // Read, not taken of its event: one kept from before a restart is sent again after it.
    let mut update = Some(Instant::now());
    let mut heard = Instant::now();
    loop {
        let since = [stale, providers, update].into_iter().flatten().min();
        let wait = quiet_wait(since).unwrap_or_else(|| PING.saturating_sub(heard.elapsed()));
        match conn.next_event(Some(wait))? {
            Some(event) => {
                heard = Instant::now();
                *last = Some(event.seq);
                hear(event.seq);
                if about(&event) {
                    stale.get_or_insert_with(Instant::now);
                }
                if providers_of(&event) {
                    providers.get_or_insert_with(Instant::now);
                }
                if event.name == "update.changed" {
                    update.get_or_insert_with(Instant::now);
                }
                if let Some(changed) = settings_changed(&event)
                    && updates.unbounded_send(changed).is_err()
                {
                    return Ok(());
                }
            }
            None if since.is_none() => {
                conn.request("daemon.status", json!({}))?;
                heard = Instant::now();
            }
            None => {
                if stale.take().is_some() {
                    // A list that cannot be read keeps the bell as it was: the link goes on.
                    match whole(&mut conn, "notifications.list", json!({"limit": 1000}))? {
                        (notifications, None) => {
                            let mut read = Snapshot::default();
                            read.set_notifications(&notifications);
                            if updates.unbounded_send(Update::Bell(read)).is_err() {
                                return Ok(());
                            }
                        }
                        (_, Some(why)) => eprintln!("flottille: the bell was not read: {why}"),
                    }
                    *retry = FIRST_RETRY;
                }
                if update.take().is_some()
                    && let Ok(shown) = conn.ask_within("update.show", json!({}), NOT_ANSWERING)?
                    && updates.unbounded_send(Update::UpdateShown(shown)).is_err()
                {
                    return Ok(());
                }
                if providers.take().is_some() {
                    // On a thread of its own, one at a time: a daemon slow to list them never
                    // holds the notices of this link.
                    reads.start(connect, updates);
                }
                // Events that came while it read are queued: they make it stale again.
                while let Some(event) = conn.queued() {
                    *last = Some(event.seq);
                    hear(event.seq);
                    if about(&event) {
                        stale.get_or_insert_with(Instant::now);
                    }
                    if providers_of(&event) {
                        providers.get_or_insert_with(Instant::now);
                    }
                    if event.name == "update.changed" {
                        update.get_or_insert_with(Instant::now);
                    }
                    if let Some(changed) = settings_changed(&event) {
                        let _ = updates.unbounded_send(changed);
                    }
                }
            }
        }
    }
}

/// Marks notifications of the machine `connect` reaches read (`notifications.read`), by a
/// connection of its own, off the UI thread: its bell link reads them again on the event that
/// follows. Not marked, `ids` are said back ([`Update::NotReadThere`]).
pub fn read_there(connect: Connect, params: Value, ids: Vec<u64>, updates: Updates) {
    let spawned = std::thread::Builder::new()
        .name("flottille-bell-read".into())
        .spawn(move || {
            let marked = connect()
                .map_err(|error| error.to_string())
                .and_then(|stream| Conn::new(stream).map_err(|error| error.to_string()))
                .and_then(|mut conn| {
                    conn.ask_within("notifications.read", params, NOT_ANSWERING)?
                })
                .map(drop);
            if let Err(why) = marked {
                eprintln!("flottille: the notifications were not marked read: {why}");
                let _ = updates.unbounded_send(Update::NotReadThere(ids));
            }
        });
    if let Err(error) = spawned {
        eprintln!("flottille: the notifications cannot be marked read: {error}");
    }
}

/// How many of a machine's ended sessions its "Ended" group lists here: each is a round trip
/// over the link, for its brief, when that machine's daemon is of before #2502.
pub const ENDED_THERE: usize = 50;

/// The sessions that ended on the machine `connect` reaches, the latest [`ENDED_THERE`], each
/// titled as its own window titles it (#1280), by a connection of their own; and those of `wanted`,
/// which one opened from a longer list, however long ago they ended.
pub fn read_ended(connect: &Connect, wanted: &[String], bound: Duration) -> Result<Snapshot> {
    let stream = connect().map_err(|error| format!("cannot reach it: {error}"))?;
    let mut conn = Conn::new(stream).map_err(|e| e.to_string())?;
    let mut list = |params: Value| {
        whole_by("agent.list", params, |params| {
            conn.ask_within("agent.list", params, bound)
        })
    };
    // As this machine's own "Ended" group is read: not every agent that ever ran there.
    let (mut listed, mut failed) = list(json!({"live": true, "ended": ENDED_THERE}))?;
    // A daemon of before that knows no such list, or left out the end of it, where those that ended
    // are: every agent, of which it gives the newest.
    if failed.as_deref().is_some_and(unknown_argument) || failed.is_none() && listed["more"] == true
    {
        (listed, failed) = list(json!({}))?;
    }
    if let Some(why) = failed {
        return Err(why);
    }
    let cut = listed["more"] == true;
    let mut ended: Vec<Value> = listed["agents"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|agent| agent["parent"].is_null())
        .filter(|agent| matches!(agent["state"].as_str(), Some("ended" | "failed")))
        .cloned()
        .collect();
    ended.sort_by_key(|agent| std::cmp::Reverse(agent["ended_at"].as_u64().unwrap_or(0)));
    ended.truncate(ENDED_THERE);
    for id in wanted {
        if ended.iter().any(|root| root["id"] == id.as_str()) {
            continue;
        }
        // One that is gone since is left out.
        let Ok(tree) = conn.ask_within("agent.tree", json!({"agent": id}), bound)? else {
            continue;
        };
        let agents = tree["agents"].as_array().into_iter().flatten();
        let root = agents
            .map(|entry| &entry["agent"])
            .find(|agent| agent["id"] == id.as_str());
        ended.extend(
            root.filter(|root| matches!(root["state"].as_str(), Some("ended" | "failed")))
                .cloned(),
        );
    }
    let mut briefs = HashMap::new();
    for root in ended.iter().filter(|root| !says_its_title(root)) {
        let Some(id) = root["id"].as_str() else {
            continue;
        };
        // Its agent alone: no event is numbered before the first. One that is gone since the
        // list is left out, not the whole read.
        let Ok(shown) = conn.ask_within("agent.show", json!({"agent": id, "before": 1}), bound)?
        else {
            continue;
        };
        let brief = shown["agent"]["brief"].as_str().unwrap_or_default();
        briefs.insert(id.to_owned(), brief.to_owned());
    }
    ended.retain(|root| {
        says_its_title(root)
            || root["id"]
                .as_str()
                .is_some_and(|id| briefs.contains_key(id))
    });
    let nothing = json!({});
    let mut snapshot = Snapshot::build(Answers {
        projects: &nothing,
        workspaces: &nothing,
        agents: &json!({"agents": ended}),
        approvals: &nothing,
        vault_asks: &nothing,
        needs_user: &HashSet::new(),
        briefs: &briefs,
        commands: &nothing,
        subscriptions: &nothing,
    });
    if cut {
        snapshot.not_read.push(pages::cut("agent.list"));
    }
    Ok(snapshot)
}

/// One connection: requests answered in turn, events kept aside meanwhile.
pub(crate) struct Conn {
    link: Connection<UnixStream>,
    /// Where the link's own connection says when it asked what it waits for (`Seen::asking`).
    asking: Option<Arc<AtomicU64>>,
    /// The recording of the window it serves, as its dial said (`timings::dialling`).
    pub(crate) timings: Option<Arc<crate::timings::Timings>>,
    /// How long [`Conn::ask`] waits for an answer: past it the connection is broken, which its
    /// link makes again (a page's link, #2143); `None`, as long as it takes.
    pub(crate) bound: Option<Duration>,
    /// Where each request is said, at the log's `debug`.
    pub(crate) log: crate::window_log::Log,
    /// Where the first refusal of each kind is said, as its dial said (`window_log::dialling`).
    refusals: crate::window_log::Log,
    /// What its lines of the log are about (`page <agent>: `), empty for the window's own link.
    pub(crate) about: String,
    /// When it was last answered (or its request failed).
    pub(crate) answered_at: Option<Instant>,
}

impl Conn {
    pub(crate) fn new(stream: UnixStream) -> std::io::Result<Conn> {
        flottille_system::socket::set_read_timeout(&stream, None)?;
        Ok(Conn {
            link: Connection::new(stream),
            asking: None,
            timings: crate::timings::dialled(),
            bound: None,
            log: crate::window_log::Log::default(),
            refusals: crate::window_log::dialled(),
            about: String::new(),
            answered_at: None,
        })
    }

    /// Every request of this connection signed for the machine `machine` by `sign`.
    pub(crate) fn signing(mut self, sign: Sign, machine: String) -> Conn {
        self.link = self
            .link
            .signing(Box::new(move |request| sign(&machine, request)));
        self
    }

    pub(crate) fn request(&mut self, method: &str, params: Value) -> Result<Value> {
        self.ask(method, params)?
            .map_err(|message| format!("{method}: {message}"))
    }

    /// The daemon's answer: its result, or the sentence of its error. The outer error is the
    /// connection's.
    pub(crate) fn ask(
        &mut self,
        method: &str,
        params: Value,
    ) -> Result<std::result::Result<Value, String>> {
        Ok(self
            .ask_until(method, params, self.bound)?
            .map_err(|error| error.message))
    }

    /// [`Conn::ask`], waiting at most `bound`: past it the daemon is taken as silent, an error of
    /// the connection, which is not to be used again (its late answer would come to the next
    /// request).
    pub(crate) fn ask_within(
        &mut self,
        method: &str,
        params: Value,
        bound: Duration,
    ) -> Result<std::result::Result<Value, String>> {
        Ok(self
            .ask_until(method, params, Some(bound))?
            .map_err(|error| error.message))
    }

    /// [`Conn::ask_within`], with the code of the daemon's error beside its sentence.
    pub(crate) fn ask_within_coded(
        &mut self,
        method: &str,
        params: Value,
        bound: Duration,
    ) -> Result<flottille_client::Answer> {
        self.ask_until(method, params, Some(bound))
    }

    fn ask_until(
        &mut self,
        method: &str,
        params: Value,
        bound: Option<Duration>,
    ) -> Result<flottille_client::Answer> {
        if let Some(asking) = &self.asking {
            asking.store(now_ms(), Ordering::SeqCst);
        }
        let answer = self.answer_of(method, params, bound);
        if let Some(asking) = &self.asking {
            asking.store(0, Ordering::SeqCst);
        }
        answer
    }

    fn answer_of(
        &mut self,
        method: &str,
        params: Value,
        bound: Option<Duration>,
    ) -> Result<flottille_client::Answer> {
        let params = match params {
            Value::Object(mut map) => {
                map.retain(|_, value| !value.is_null());
                Value::Object(map)
            }
            other => other,
        };
        let asked = self
            .timings
            .as_ref()
            .filter(|timings| timings.on())
            .map(|_| Instant::now());
        let answer = match bound {
            None => self.link.ask(method, params),
            Some(bound) => self.link.ask_within(method, params, bound),
        };
        if let (Some(asked), Some(timings)) = (asked, &self.timings) {
            timings.round_trip(method, asked.elapsed());
        }
        if self.log.says(crate::window_log::Level::Debug) {
            let said = match &answer {
                Ok(Ok(_)) => "answered".to_owned(),
                Ok(Err(error)) => format!("refused: {}", error.message),
                Err(error) => format!("not answered: {error}"),
            };
            self.log.debug(format!("{}{method}: {said}", self.about));
        }
        if let Ok(Err(error)) = &answer {
            self.refusals.refused(&self.about, method, &error.code);
        }
        self.say_passed();
        self.answered_at = Some(Instant::now());
        match answer {
            Ok(answer) => Ok(answer),
            Err(flottille_client::Error::TimedOut) => Err(format!(
                "Flottille did not answer {method} within {}",
                spoken(bound.unwrap_or_default())
            )),
            Err(error) => Err(said(error)),
        }
    }

    /// The next event, waiting at most `wait` (`None`: as long as it takes); `None` when none
    /// came in time.
    pub(crate) fn next_event(&mut self, wait: Option<Duration>) -> Result<Option<Event>> {
        let next = self.link.next_event(wait).map_err(said);
        self.say_passed();
        next
    }

    /// Whether an event kept while a request waited is still to be taken.
    pub(crate) fn has_queued(&self) -> bool {
        self.link.has_queued()
    }

    /// The events the connection passed, each a line of the log.
    fn say_passed(&mut self) {
        for passed in self.link.passed() {
            self.log.info(format!("{}{passed}", self.about));
        }
    }

    /// The next event that came while a request waited for its answer, without reading.
    pub(crate) fn queued(&mut self) -> Option<Event> {
        self.link.queued()
    }
}

/// What went wrong with the connection, as the window says it.
fn said(error: flottille_client::Error) -> String {
    match error {
        flottille_client::Error::Io(error) => format!("the link to Flottille: {error}"),
        flottille_client::Error::Closed => "Flottille closed the connection".into(),
        flottille_client::Error::TimedOut => "Flottille did not answer in time".into(),
        flottille_client::Error::NotAMessage(error) => {
            format!("Flottille sent a line that is not a message: {error}")
        }
    }
}

/// A bound as a sentence says it.
fn spoken(bound: Duration) -> String {
    match bound.as_secs() {
        0 => format!("{} ms", bound.as_millis()),
        secs if secs < 120 => format!("{secs} s"),
        secs => format!("{} min", secs / 60),
    }
}

/// The names a list of the window's state holds, in its order.
fn names(list: &Value) -> Vec<String> {
    list.as_array()
        .into_iter()
        .flatten()
        .filter_map(|name| name.as_str().map(str::to_owned))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The daemon's end of a connection, answering every request (a watch after `after`), and
    /// writing the events the test gives it.
    fn scripted(after: u64) -> (Connect, std::sync::mpsc::Sender<Value>) {
        let (window, daemon) = UnixStream::pair().unwrap();
        let (events, given) = std::sync::mpsc::channel::<Value>();
        let mut writer = daemon.try_clone().unwrap();
        let written = Arc::new(Mutex::new(daemon.try_clone().unwrap()));
        let answering = written.clone();
        std::thread::spawn(move || {
            use std::io::BufRead;
            for line in std::io::BufReader::new(daemon).lines() {
                let Ok(line) = line else { break };
                let request: Value = serde_json::from_str(&line).unwrap_or_default();
                let result = match request["method"].as_str() {
                    Some("events.watch") => json!({"after": after}),
                    Some("notifications.list") => json!({"notifications": []}),
                    _ => json!({}),
                };
                let answer = json!({"id": request["id"], "result": result});
                use std::io::Write;
                let mut out = answering.lock().unwrap();
                let _ = writeln!(out, "{answer}");
            }
        });
        std::thread::spawn(move || {
            use std::io::Write;
            for event in given {
                let _out = written.lock().unwrap();
                let _ = writeln!(writer, "{}", json!({"event": event}));
            }
        });
        let window = Mutex::new(Some(window));
        let connect: Connect = Arc::new(move || {
            window
                .lock()
                .unwrap()
                .take()
                .ok_or_else(|| std::io::Error::other("one connection only"))
        });
        (connect, events)
    }

    #[test]
    fn what_a_bell_hears_starts_at_the_events_it_receives_never_the_last_stored() {
        // The last event stored there, 50, is one no watch is sent: a bot's compaction.
        let (connect, events) = scripted(50);
        let (sender, _taken) = unbounded();
        let heard = Arc::new(Seen::default());
        spawn_bell_into(connect, Updates::from(sender), heard.clone());
        std::thread::sleep(Duration::from_millis(300));
        assert_eq!(
            heard.last_seq.load(Ordering::Relaxed),
            0,
            "nothing received yet"
        );

        events
            .send(json!({"seq": 51, "at": 0, "name": "agent.told", "data": {}}))
            .unwrap();
        let deadline = Instant::now() + Duration::from_secs(5);
        while heard.last_seq.load(Ordering::Relaxed) != 51 {
            assert!(
                Instant::now() < deadline,
                "the event received is never heard"
            );
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    fn event(name: &str, data: Value) -> Event {
        Event {
            seq: 1,
            at: 0,
            name: name.into(),
            data,
        }
    }

    fn a_bot(state: &str, expression: &str) -> model::Bot {
        model::Bot::of(&json!({"id": "b1", "name": "Ada", "state": state,
            "expression": expression}))
        .unwrap()
    }

    fn said_of(seq: u64, state: &str, expression: &str) -> Event {
        Event {
            seq,
            ..event(
                "bot.state",
                json!({"bot": "b1", "state": state, "expression": expression}),
            )
        }
    }

    #[test]
    fn a_bot_state_in_the_state_read_is_its_face_alone_and_no_read() {
        let seen = Seen::default();
        seen.bots_read(4, &mut [a_bot("working", "busy")]);
        assert_eq!(
            seen.face_alone(&said_of(5, "working", "waiting")),
            Some(BotFace {
                machine: None,
                bot: "b1".into(),
                expression: "waiting".into(),
                unread_since: None,
                last: None,
            })
        );
        // Its state changed: a read shows it, not a face alone.
        assert_eq!(seen.face_alone(&said_of(6, "at_rest", "awake")), None);
        // A bot no read listed: read.
        assert_eq!(
            seen.face_alone(&Event {
                seq: 7,
                ..event(
                    "bot.state",
                    json!({"bot": "b2", "state": "at_rest", "expression": "awake"})
                )
            }),
            None
        );
        // `bot.state` is judged apart: never a full read by itself.
        assert!(!matters(&said_of(8, "at_rest", "awake")));
        // Nor is what this machine hides, which is not in that read.
        assert!(!matters(&event(
            "bot.hidden_changed",
            json!({"hidden": ["b1"]})
        )));
    }

    #[test]
    fn a_face_said_while_the_bots_are_read_is_not_overwritten_by_that_read() {
        let seen = Seen::default();
        seen.bots_read(4, &mut [a_bot("working", "busy")]);
        // A read begins at event 9; meanwhile the face thinks (event 10), and the shell shows it.
        assert!(
            seen.face_alone(&said_of(10, "working", "waiting"))
                .is_some()
        );
        // The read answers what the daemon said before: the newer face is kept.
        let mut read = [a_bot("working", "busy")];
        seen.bots_read(9, &mut read);
        assert_eq!(read[0].expression.as_deref(), Some("waiting"));
        // A read begun after it says what it says.
        let mut later = [a_bot("working", "busy")];
        seen.bots_read(11, &mut later);
        assert_eq!(later[0].expression.as_deref(), Some("busy"));
    }

    #[test]
    fn a_request_that_waits_past_the_limit_is_said_once_then_its_answer() {
        let asking = Arc::new(AtomicU64::new(0));
        let (updates, mut said) = unbounded();
        let watched = asking.clone();
        let updates = Updates::from(updates);
        let watcher =
            std::thread::spawn(move || watch(&watched, &updates, Duration::from_millis(100)));
        let next = |said: &mut UnboundedReceiver<Update>| {
            let deadline = Instant::now() + Duration::from_secs(5);
            loop {
                if let Ok(update) = said.try_recv() {
                    return update;
                }
                assert!(Instant::now() < deadline, "nothing said");
                std::thread::sleep(Duration::from_millis(5));
            }
        };

        let since = now_ms() - 1000;
        asking.store(since, Ordering::SeqCst);
        assert_eq!(next(&mut said), Update::NotAnswering(Some(since)));
        std::thread::sleep(Duration::from_millis(100));
        assert!(said.try_recv().is_err(), "said once");
        asking.store(0, Ordering::SeqCst);
        assert_eq!(next(&mut said), Update::NotAnswering(None));

        drop(said);
        watcher.join().unwrap();
    }

    /// Another machine's list told again is no change of settings, the bot it is about named or
    /// not: it says a state, at each of its turns.
    #[test]
    fn a_bot_whose_settings_changed_is_said_and_a_list_told_again_is_not() {
        let changed = event("bot.updated", json!({"bot": {"id": "b1", "name": "Ada"}}));
        assert_eq!(
            settings_changed(&changed),
            Some(Update::BotChanged("b1".into()))
        );
        let told = event("bot.updated", json!({"machine": "server"}));
        assert_eq!(settings_changed(&told), None);
        // One of another machine is named, never told whole.
        let one = event("bot.updated", json!({"machine": "server", "bot": "b2"}));
        assert_eq!(
            settings_changed(&one),
            Some(Update::BotTouched("b2".into()))
        );
    }

    #[test]
    fn a_share_the_hub_refuses_is_said_to_the_user() {
        let refused = event(
            "settings.share_refused",
            json!({"name": "about.name", "why": "the hub cannot write", "answered": true}),
        );
        assert_eq!(
            settings_changed(&refused),
            Some(Update::ShareRefused {
                name: "about.name".into(),
                why: "the hub cannot write".into(),
                answered: true,
                kept_here: None,
            })
        );
        let silent = event(
            "settings.share_refused",
            json!({"name": "about.name", "why": "the hub did not answer in time", "answered": false}),
        );
        assert!(matches!(
            settings_changed(&silent),
            Some(Update::ShareRefused {
                answered: false,
                ..
            })
        ));
    }

    #[test]
    fn another_machine_that_leaves_or_links_reads_its_bots_again() {
        for name in ["remote.disconnected", "remote.connected"] {
            assert!(
                matters(&event(name, json!({"name": "server"}))),
                "{name}: its bots are offline or back"
            );
        }
        assert!(!matters(&event(
            "remote.sessions",
            json!({"name": "server"})
        )));
    }

    #[test]
    fn a_conversation_piece_does_not_read_the_shell_again() {
        assert!(!matters(&event("agent.message", json!({"text": "hi"}))));
        assert!(!matters(&event("agent.tool_call", json!({}))));
        assert!(!matters(&event(
            "delivery.queued",
            json!({"kind": "brief"})
        )));
        assert!(!matters(&event("delivery.queued", json!({"kind": "user"}))));
        assert!(matters(&event("approval.requested", json!({}))));
        assert!(matters(&event("agent.turn_ended", json!({}))));
        for name in [
            "agent.compacting",
            "agent.compacted",
            "agent.compaction_failed",
        ] {
            assert!(
                matters(&event(name, json!({}))),
                "{name}: the session's state"
            );
        }
        assert!(matters(&event("run.started", json!({}))), "the tree's icon");
        assert!(matters(&event("run.ended", json!({}))));
        assert!(
            matters(&event("subscription.ended", json!({}))),
            "a session at rest or waiting"
        );
        assert!(matters(&event("workspace.created", json!({}))));
        assert!(matters(&event("agent.moved", json!({}))), "the rail");
        assert!(
            matters(&event("agent.blocked", json!({}))),
            "the row's place and mark"
        );
        assert!(
            matters(&event("workspace.step_done", json!({}))),
            "a card shows the preparation"
        );
    }

    #[test]
    fn a_provider_changed_or_a_session_opened_reads_the_providers_again() {
        assert!(about_providers(&event("provider.changed", json!({}))));
        assert!(about_providers(&event("provider.models_read", json!({}))));
        assert!(about_providers(&event("agent.started", json!({}))));
        assert!(
            about_providers(&event("agent.options_taken", json!({}))),
            "a model set says its efforts"
        );
        assert!(!about_providers(&event("agent.turn_ended", json!({}))));
        assert!(!about_providers(&event("agent.message", json!({}))));
    }

    #[test]
    fn a_read_asked_while_one_is_in_flight_waits_for_it_and_many_make_one() {
        let reads = ProviderReads::default();
        assert!(reads.ask());
        assert!(!reads.ask());
        assert!(!reads.ask());
        assert!(reads.ended(), "one more read is due");
        assert!(!reads.ended(), "and only one");
        assert!(reads.ask(), "none is in flight any more");
    }

    #[test]
    fn a_read_thread_that_cannot_start_is_skipped_and_the_next_event_asks_again() {
        let reads = ProviderReads::default();
        reads.begin(|| Err(std::io::Error::other("no thread")));

        let mut started = 0;
        reads.begin(|| {
            started += 1;
            Ok(())
        });

        assert_eq!(started, 1);
    }

    #[test]
    fn an_event_that_does_not_follow_the_last_is_a_gap() {
        let seen = Seen::default();
        for seq in [4, 5, 7] {
            note(
                &seen,
                &Event {
                    seq,
                    ..event("x.y", json!({}))
                },
            );
        }
        assert_eq!(seen.gaps.load(Ordering::Relaxed), 1);
        assert_eq!(seen.last_seq.load(Ordering::Relaxed), 7);
    }

    /// A daemon on a socket of a throwaway folder that answers what the link asks, `agent.list`
    /// only once `release` says so; `asked` hears each method as it comes, and the connection
    /// that follows the events is kept in `events`, for the scenario to write to.
    struct SlowDaemon {
        _folder: tempfile::TempDir,
        connect: Connect,
        asked: std::sync::mpsc::Receiver<String>,
        release: std::sync::mpsc::Sender<()>,
        events: Arc<Mutex<Option<UnixStream>>>,
    }

    impl SlowDaemon {
        fn start() -> SlowDaemon {
            use std::io::{BufRead, Write};
            let folder = tempfile::tempdir().unwrap();
            let path = folder.path().join("daemon.sock");
            let listener = flottille_system::socket::UnixListener::bind(&path).unwrap();
            let (said, asked) = std::sync::mpsc::channel();
            let (release, released) = std::sync::mpsc::channel::<()>();
            let released = Arc::new(Mutex::new(released));
            let events: Arc<Mutex<Option<UnixStream>>> = Arc::default();
            let watching = events.clone();
            std::thread::spawn(move || {
                for stream in listener.incoming() {
                    let Ok(stream) = stream else { return };
                    let (said, released, watching) =
                        (said.clone(), released.clone(), watching.clone());
                    std::thread::spawn(move || {
                        let mut writer = stream.try_clone().unwrap();
                        for line in std::io::BufReader::new(stream).lines() {
                            let Ok(line) = line else { return };
                            let asked: Value = serde_json::from_str(&line).unwrap();
                            let method = asked["method"].as_str().unwrap_or_default().to_owned();
                            let _ = said.send(method.clone());
                            let result = match method.as_str() {
                                "events.watch" => {
                                    *watching.lock().unwrap() = Some(writer.try_clone().unwrap());
                                    json!({"after": 0})
                                }
                                "agent.list" => {
                                    let _ = released.lock().unwrap().recv();
                                    json!({"agents": []})
                                }
                                "agent.trees" => json!({"trees": [], "more": false}),
                                _ => json!({}),
                            };
                            let answer = json!({"id": asked["id"], "result": result});
                            if writeln!(writer, "{answer}").is_err() {
                                return;
                            }
                        }
                    });
                }
            });
            let connect: Connect = Arc::new(move || UnixStream::connect(&path));
            SlowDaemon {
                _folder: folder,
                connect,
                asked,
                release,
                events,
            }
        }

        /// Waits until the link asks `method`.
        fn until_asked(&self, method: &str) {
            let deadline = Instant::now() + Duration::from_secs(10);
            loop {
                let left = deadline.saturating_duration_since(Instant::now());
                match self.asked.recv_timeout(left) {
                    Ok(asked) if asked == method => return,
                    Ok(_) => {}
                    Err(_) => panic!("{method} was never asked"),
                }
            }
        }

        fn say(&self, event: Value) {
            use std::io::Write;
            let mut events = self.events.lock().unwrap();
            let stream = events.as_mut().expect("the link follows the events");
            writeln!(stream, "{}", json!({"event": event})).unwrap();
        }
    }

    /// The next update of the link, at most `wait` later, skipping what `skip` says.
    fn next_update(
        updates: &mut UnboundedReceiver<Update>,
        wait: Duration,
        skip: impl Fn(&Update) -> bool,
    ) -> Option<Update> {
        let deadline = Instant::now() + wait;
        while Instant::now() < deadline {
            match updates.try_recv() {
                Ok(update) if skip(&update) => {}
                Ok(update) => return Some(update),
                Err(_) => std::thread::sleep(Duration::from_millis(5)),
            }
        }
        None
    }

    /// #2481: what a daemon refused of a list, its first page or a later one, leaves the list known,
    /// and only an argument it does not know has every agent asked for.
    #[test]
    fn a_page_that_is_refused_keeps_the_whole_list_known() {
        use std::io::{BufRead, Write};
        // How many pages of each list are answered before a refusal.
        let given = Arc::new(AtomicU64::new(9));
        let asked: Arc<Mutex<Vec<Value>>> = Arc::default();
        let (window, daemon) = UnixStream::pair().unwrap();
        let (answers, heard) = (given.clone(), asked.clone());
        std::thread::spawn(move || {
            let mut writer = daemon.try_clone().unwrap();
            for line in std::io::BufReader::new(daemon).lines() {
                let Ok(line) = line else { return };
                let request: Value = serde_json::from_str(&line).unwrap();
                let second = request["params"]["cursor"] == "2";
                let agent = |id: &str| json!({"id": id, "project": "atlas", "state": "idle"});
                let page = |key: &str, first: Value, last: Value| match second {
                    true => json!({key: [last], "more": false}),
                    false => json!({key: [first], "more": true, "cursor": "2"}),
                };
                let result = match request["method"].as_str().unwrap() {
                    "agent.list" => {
                        heard.lock().unwrap().push(request["params"].clone());
                        page("agents", agent("a1"), agent("a2"))
                    }
                    "workspace.list" => {
                        page("workspaces", json!({"name": "w1"}), json!({"name": "w2"}))
                    }
                    "agent.show" => json!({"agent": {"brief": "Fix the login"}, "events": []}),
                    "agent.trees" => json!({"trees": [], "more": false}),
                    _ => json!({}),
                };
                let listed = result["more"].is_boolean() && request["method"] != "agent.trees";
                let answer = if listed && u64::from(second) >= answers.load(Ordering::SeqCst) {
                    json!({"id": request["id"],
                        "error": {"code": "unavailable", "message": "the store is busy"}})
                } else {
                    json!({"id": request["id"], "result": result})
                };
                if writeln!(writer, "{answer}").is_err() {
                    return;
                }
            }
        });
        let mut conn = Conn::new(window).unwrap();
        let mut briefs = Briefs::default();
        let seen = Seen::default();
        let mut sessions = |aimed: u64| {
            let read = read(&mut conn, &mut briefs, &seen, aimed, refresh::ALL).unwrap();
            let mut ids: Vec<String> = read.sessions.iter().map(|s| s.id.clone()).collect();
            ids.sort();
            (ids, read.not_read)
        };
        let busy = [
            "The workspaces could not be read: the store is busy",
            "The sessions could not be read: the store is busy",
        ]
        .map(str::to_owned)
        .to_vec();
        let both = vec!["a1".to_owned(), "a2".to_owned()];

        assert_eq!(sessions(0), (both.clone(), Vec::new()));
        // The second page is refused, then the first: the whole list stays.
        given.store(1, Ordering::SeqCst);
        assert_eq!(sessions(0), (both.clone(), busy.clone()));
        given.store(0, Ordering::SeqCst);
        assert_eq!(sessions(0), (both, busy.clone()));
        // Of another machine, nothing is known: the page it gave is shown.
        given.store(1, Ordering::SeqCst);
        assert_eq!(sessions(1), (vec!["a1".to_owned()], busy));
        assert!(
            asked
                .lock()
                .unwrap()
                .iter()
                .all(|asked| asked["live"] == true),
            "never the whole history"
        );
    }

    /// #1744: the shell is read again on a connection of its own, so that an event that comes
    /// while a slow read runs is handled at once, not queued until the read ends.
    #[test]
    fn an_event_arriving_during_a_slow_refresh_is_shown_before_the_refresh_ends() {
        let daemon = SlowDaemon::start();
        let (mut updates, seen) = spawn(daemon.connect.clone());
        // The first read of the shell waits in `agent.list`.
        daemon.until_asked("agent.list");
        daemon.say(json!({"seq": 1, "at": 0, "name": "update.changed",
            "data": {"available": "9.9.9"}}));

        let said = |update: &Update| matches!(update, Update::UpdateShown(shown) if shown["available"] == "9.9.9");
        // What it says at its start aside: the event, or the read that ended first.
        let first = next_update(&mut updates, Duration::from_secs(5), |update| {
            !said(update) && !matches!(update, Update::Snapshot(..))
        });
        assert_eq!(
            first,
            Some(Update::UpdateShown(json!({"available": "9.9.9"}))),
            "the event is handled while the read waits"
        );
        assert_eq!(
            seen.snapshots.load(Ordering::Relaxed),
            0,
            "the read still runs"
        );

        daemon.release.send(()).unwrap();
        let read = next_update(&mut updates, Duration::from_secs(5), |update| {
            !matches!(update, Update::Snapshot(..))
        });
        assert!(read.is_some(), "the read ends after it");
    }
}
