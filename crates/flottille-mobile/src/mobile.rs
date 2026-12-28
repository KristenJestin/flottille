//! The core the app holds: its boundary (`connect`, `request`, `answer`, `stop`, and the batches
//! of events a `Listener` takes, which the Kotlin module turns into a `Flow`), and what runs behind
//! it on a runtime of its own.
//!
//! Behind `connect`: the control session to the hub, which says the phone is present and sends
//! the member list (checked back to the pinned root, a list that does not check refused), dialled
//! again while the app is connected when it ends or cannot be made, unless the hub refused; a link
//! to each runner through the hub, through which every request goes signed with the
//! device key; on each link, `events.watch` resumed after the last event seen of that runner, so
//! that a new link misses nothing and repeats nothing. The events go to the view state in
//! batches: what arrives together is drawn together.

use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};
use std::future::Future;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use flottille_link::{
    Action, Ask, Change, Device, DeviceKey, Endpoint, Link, LinkError, MachineKey, Message, Notice,
    NoticeKind, PeerState, PublicKey, Pushed, Request, Role, Session, Tls,
};
use flottille_protocol::attached;
use flottille_protocol::limit_bar;
use flottille_protocol::offers::Offers;
use flottille_protocol::pages::{self, Pages};
use serde_json::{Value, json};
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender};

use crate::join::pair;
use crate::keys::{Sealed, Sealer, endpoint_key, write_private};
use crate::known::KnownDocument;
use crate::search::FoundView;
use crate::start::StartChoices;
use crate::tunnel::Opened;
use crate::view::{NoticeView, View, ViewState};
use crate::{MobileError, link};

/// The hub this phone joined, as it pinned it and last checked its list.
const HUB_FILE: &str = "hub.json";
/// The number of the last event handed over of each runner, by its machine key.
const SEEN_FILE: &str = "seen.json";
/// The notices handled, each its runner's machine key and its number: the hub sends what it keeps
/// at each session (`flottille-hub`'s `server.rs`), and the phone handles each once.
const NOTICED_FILE: &str = "noticed.json";
/// The lines of a limit near the user closed, each with the reset it is closed for: the window's
/// daemon keeps those its user closed there, and no other device reads them.
const CLOSED_FILE: &str = "closed_limits.json";
/// The most notices remembered as handled: more than the hub keeps.
const NOTICED_KEPT: usize = 512;
/// How long a batch waits for more events after its first.
const BATCH_WAIT: Duration = Duration::from_millis(30);
/// The most events in one batch.
const BATCH_MOST: usize = 256;
/// The waits between two dials of a runner that could not be linked, or whose link ended, and of
/// the hub.
const FIRST_WAIT: Duration = Duration::from_millis(250);
const LONGEST_WAIT: Duration = Duration::from_secs(30);
/// How long a notice waits for the link to its runner: the phone it woke may be linking still.
const NOTICE_WAIT: Duration = Duration::from_secs(20);

/// How long the link to a machine that was reachable a moment ago is waited for before the last copy
/// of its document is read.
const LINK_SOON: Duration = Duration::from_secs(3);

/// What the app is given each time something changed: the events that came, and the view state.
#[derive(Clone, Debug, uniffi::Record)]
pub struct Batch {
    pub events: Vec<Event>,
    pub view: ViewState,
}

/// One event of a runner's, as its daemon emitted it.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct Event {
    pub machine: String,
    pub seq: u64,
    pub name: String,
    /// Its `data`, as JSON.
    pub data: String,
}

/// A picture the user chose for a message: its type and its bytes.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct Picture {
    /// `image/png`, `image/jpeg`, `image/gif` or `image/webp`.
    pub mime: String,
    pub data: Vec<u8>,
}

/// Any other file the user attached to a message (#2132): the name it has on the phone and its
/// bytes.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct AttachedFile {
    pub name: String,
    pub data: Vec<u8>,
}

/// A passage of the conversation the user quoted to answer it (`docs/protocol.md`, `agent.send`):
/// [`Quote::answer`] empty sends the quote alone; [`Quote::agent`] and [`Quote::seq`] are where it
/// was written, the agent whose conversation holds it and the number of its entry (none for a
/// passage of a document).
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct Quote {
    pub text: String,
    pub answer: String,
    pub agent: String,
    pub seq: u64,
}

/// What the user answered to one question of an ask: the options chosen and the words written.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct Reply {
    pub choices: Vec<String>,
    pub text: String,
}

/// A message carries 20 pictures at most, 5 MiB each, as the window's composer does
/// (`docs/protocol.md`, `agent.send`).
const PICTURES_MOST: usize = 20;
const PICTURE_MOST: usize = 5 * 1024 * 1024;
const PICTURE_TYPES: [&str; 4] = ["image/png", "image/jpeg", "image/gif", "image/webp"];
/// How many of the sessions that ended last a runner lists, as the window asks.
const ENDED: usize = 50;
/// What a machine says of an answer a link cannot carry (`docs/remote.md`).
const PAST_A_LINK: &str = "more than a link to another machine carries";

/// What the daemon says of a request or a question that is decided already (`approvals.rs`,
/// `agents.rs`, `agent_command.rs`): the card that asked for the answer folds.
const GONE: [&str; 3] = [
    " is already decided",
    " does not wait for an answer",
    " has no question waiting for you",
];
/// Why a message whose words alone do not fit one frame of the link is refused: its pictures go in
/// chunks, its words cannot.
pub(crate) const TOO_BIG: &str =
    "this message is too big for the link: its words take 1 MiB at most";
/// A `before` past every event: the daemon then gives the latest page.
const LATEST: u64 = i64::MAX as u64;

/// What takes the batches: the Kotlin module's, which hands them to a `Flow`.
#[uniffi::export(with_foreign)]
pub trait Listener: Send + Sync {
    fn batch(&self, batch: Batch);
}

/// The mobile core.
#[derive(uniffi::Object)]
pub struct Core {
    pub(crate) inner: Arc<Inner>,
    runtime: Mutex<Option<tokio::runtime::Runtime>>,
}

pub(crate) struct Inner {
    pub(crate) folder: PathBuf,
    pub(crate) sealed: Sealed,
    pub(crate) handle: tokio::runtime::Handle,
    state: Mutex<State>,
    ids: AtomicU64,
    /// The number of the next connection.
    connections: AtomicU64,
    /// How long a tunnel for the user's browser may go with no connection, in milliseconds.
    browser_idle: AtomicU64,
    /// Android said the network changed: the hub, dialled again, is dialled at once.
    network: tokio::sync::Notify,
    pub(crate) sending: crate::send::Sending,
}

pub(crate) struct State {
    /// The key of the phone's endpoint, its machine in the list: a new one each join.
    endpoint: Arc<MachineKey>,
    device: Option<Device>,
    key: Option<Arc<DeviceKey>>,
    pub(crate) view: View,
    /// The tunnels the phone holds, by id: what closes each.
    pub(crate) tunnels: HashMap<String, crate::tunnel::Held>,
    /// The connection: what `disconnect` ends.
    connection: Option<Connection>,
    /// The number of the connection whose first dial runs: a `connect` that finds another number
    /// here once it is dialled (`disconnect`, or a `connect` since) makes nothing.
    dialling: Option<u64>,
    /// The number of the last event handed over to the app of each runner, by its machine key
    /// (`machine_id`): a name may be another runner's tomorrow.
    seen: BTreeMap<String, u64>,
    /// The notices handled, the oldest first, each its runner's machine key (`machine_id`) and its
    /// number: one sent again is dropped.
    noticed: VecDeque<(String, u64)>,
    pub(crate) corrections: crate::corrections::Corrections,
    /// The agents whose line is being read for what it says of their usage limit, by machine and
    /// id, and whether it is to be read once more after ([`Inner::read_limit`]).
    reading: HashMap<(String, String), bool>,
    /// Those whose read was lost with the link of their machine: its next link reads them.
    lost: BTreeSet<(String, String)>,
}

impl Core {
    /// How long the tunnels opened from now on for the user's browser may go with no connection
    /// (ten minutes by default). Not part of the bindings: for the tests.
    #[doc(hidden)]
    pub fn set_browser_idle(&self, idle: std::time::Duration) {
        self.inner
            .browser_idle
            .store(idle.as_millis() as u64, Ordering::SeqCst);
    }
}

impl Inner {
    pub(crate) fn browser_idle(&self) -> std::time::Duration {
        std::time::Duration::from_millis(self.browser_idle.load(Ordering::SeqCst))
    }
}

/// What `connect` started.
struct Connection {
    /// Its number: a pump of a connection ended hands nothing over.
    id: u64,
    notes: UnboundedSender<Note>,
    /// The session to the hub's, while it is open.
    asker: Option<flottille_link::Asker>,
    endpoint: Option<Endpoint>,
    links: HashMap<String, Link>,
    /// The runners a task links to, by name: the machine key it links to, and the task.
    linking: HashMap<String, (PublicKey, tokio::task::AbortHandle)>,
    tasks: Vec<tokio::task::AbortHandle>,
}

impl Connection {
    /// Ends the links to the runners and their tasks: those of a session to the hub that ended.
    fn unlink(&mut self, why: &str) {
        for (_, task) in self.linking.values() {
            task.abort();
        }
        self.linking.clear();
        for link in self.links.values() {
            link.close(why);
        }
        self.links.clear();
    }
}

impl Drop for Connection {
    fn drop(&mut self) {
        for task in &self.tasks {
            task.abort();
        }
        self.unlink("the app left");
    }
}

/// What reaches the batches, in order.
pub(crate) enum Note {
    Event {
        machine: String,
        key: PublicKey,
        event: Value,
    },
    Loaded {
        machine: String,
        agents: Value,
        requests: Value,
        /// None when the runner would not list them: its last list stays.
        projects: Option<Value>,
        /// Its routines (`routine.list`); none from a runner of before, which has none.
        routines: Option<Value>,
        /// Its bots and those other machines listed (`bot.list`); none from a runner of before.
        bots: Option<Value>,
    },
    /// What the runner lists of the bots again, once one was made or another machine's changed.
    Bots {
        machine: String,
        bots: Value,
    },
    /// What the runner lists again of the requests that wait, once one of them was reworded.
    Requests {
        machine: String,
        requests: Value,
    },
    /// What the runner lists again of the launches on other machines, once one of them had news
    /// while a bot's page of it is followed: its rail lists those of the bot.
    Launches {
        machine: String,
        launches: Value,
    },
    /// What the runner says again of what the followed bot listens to, once it changed or something
    /// of it was heard.
    Listens {
        machine: String,
        bot: String,
        listens: Value,
    },
    /// The documents the followed bot or session handed (`document.list`); `document.changed` says
    /// them from then on.
    Documents {
        machine: String,
        agent: String,
        listed: Value,
    },
    /// What the runner lists of the documents, its own and the copies it keeps of the others'
    /// (`document.list`).
    Listed {
        machine: String,
        listed: Value,
    },
    /// The line of an agent, read again for what it says of its usage limit.
    Limit {
        machine: String,
        agent: String,
        line: Value,
    },
    Changed,
}

#[uniffi::export]
impl Core {
    /// The core over `folder`, the app's private folder for it; `sealer` seals the device key.
    #[uniffi::constructor]
    pub fn new(folder: String, sealer: Arc<dyn Sealer>) -> Result<Arc<Core>, MobileError> {
        let folder = PathBuf::from(folder);
        std::fs::create_dir_all(&folder)
            .map_err(|error| MobileError::new(format!("{}: {error}", folder.display())))?;
        let sealed = Sealed::new(&folder, sealer);
        let endpoint = endpoint_key(&folder)?;
        let device: Option<Device> = read_json(&folder.join(HUB_FILE))?;
        // A key the app cannot open (its Keystore key lost: a restore, a new phone) leaves the
        // phone not joined, to pair again, never a core that cannot start.
        let (device, key, lost) = match DeviceKey::load(&sealed, &folder) {
            Ok(key) => (device, key.map(Arc::new), None),
            Err(error) => (
                None,
                None,
                Some(format!(
                    "this phone's device key cannot be opened ({error}): pair it again"
                )),
            ),
        };
        let seen = read_json(&folder.join(SEEN_FILE))?.unwrap_or_default();
        let noticed = read_json(&folder.join(NOTICED_FILE))?.unwrap_or_default();
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .thread_name("flottille-core")
            .enable_all()
            .build()
            .map_err(|error| MobileError::new(format!("the core cannot start: {error}")))?;
        let mut view = View::default();
        // A file that cannot be read closes nothing: a line shows once more.
        view.keep_closed(
            read_json(&folder.join(CLOSED_FILE))
                .unwrap_or_default()
                .unwrap_or_default(),
        );
        if let (Some(device), Some(key)) = (&device, &key)
            && let Ok(members) = device.members()
        {
            view.members(&members, &key.public());
        }
        if let Some(lost) = lost {
            view.say(lost);
        }
        let (corrections, unread) = crate::corrections::Corrections::read(&folder);
        if let Some(unread) = unread {
            view.say(unread);
        }
        view.asides(corrections.asides());
        let (sending, lost) = crate::send::Sending::read(&folder);
        for lost in lost {
            view.say(lost);
        }
        let inner = Arc::new(Inner {
            folder,
            sealed,
            handle: runtime.handle().clone(),
            state: Mutex::new(State {
                endpoint: Arc::new(endpoint),
                device,
                key,
                view,
                tunnels: HashMap::new(),
                connection: None,
                dialling: None,
                seen,
                noticed,
                corrections,
                reading: HashMap::new(),
                lost: BTreeSet::new(),
            }),
            ids: AtomicU64::new(1),
            connections: AtomicU64::new(1),
            browser_idle: AtomicU64::new(crate::tunnel::BROWSER_IDLE.as_millis() as u64),
            network: tokio::sync::Notify::new(),
            sending,
        });
        Ok(Arc::new(Core {
            inner,
            runtime: Mutex::new(Some(runtime)),
        }))
    }

    /// The device key's fingerprint, once this phone joined a hub.
    pub fn fingerprint(&self) -> Option<String> {
        let state = self.inner.state();
        state.device.as_ref()?;
        state.key.as_ref().map(|key| key.public().fingerprint())
    }

    /// Whether this phone is a member of a hub.
    pub fn joined(&self) -> bool {
        self.fingerprint().is_some()
    }

    /// Pairs with the hub whose pair code the QR holds, as `name` with `role` (`controller` or
    /// `viewer`), both proposed by the app and confirmed by the user: once it returns, the phone
    /// is a member, its endpoint declared and its device key kept.
    pub async fn join(&self, code: String, name: String, role: String) -> Result<(), MobileError> {
        let inner = self.inner.clone();
        self.inner
            .on(async move {
                let (device, key, endpoint) =
                    pair(&inner.folder, &inner.sealed, &code, &name, &role).await?;
                inner.joined(device, key, endpoint)
            })
            .await
    }

    /// Opens the control session to the hub and links to each runner; `listener` takes every
    /// batch until `disconnect`. A hub that refuses the phone is said, and the error returned; one
    /// that cannot be reached, or whose session ends, is said and dialled again, after a wait that
    /// grows while it fails, and the links to the runners follow the new session.
    pub async fn connect(&self, listener: Arc<dyn Listener>) -> Result<(), MobileError> {
        let inner = self.inner.clone();
        self.inner.on(connect(inner, listener)).await
    }

    /// Android says the network changed: a hub the phone dials again is dialled at once.
    pub fn network_changed(&self) {
        self.inner.network.notify_one();
    }

    /// Ends the control session and every link: the app went to the background.
    pub fn disconnect(&self) {
        let ended = self.inner.state().end();
        drop(ended);
    }

    /// Tells the hub whether the user is using the app, and when their last input was.
    pub async fn presence(&self, active: bool) -> Result<(), MobileError> {
        let asker = self
            .inner
            .state()
            .connection
            .as_ref()
            .and_then(|connection| connection.asker.clone())
            .ok_or_else(|| MobileError::new("the phone is not connected to its hub"))?;
        self.inner
            .on(async move {
                asker
                    .ask(Ask::Presence {
                        active,
                        last_input: now_seconds(),
                    })
                    .await
                    .map_err(|error| MobileError::new(error.to_string()))
            })
            .await
    }

    /// Removes this device from the user's list: its own removal, signed with its device key and
    /// sent to the hub. The connection ends, and the view claims no role and says the phone was
    /// removed; joining again is the way back.
    pub async fn leave(&self) -> Result<(), MobileError> {
        let (asker, change) = {
            let state = self.inner.state();
            let asker = state
                .connection
                .as_ref()
                .and_then(|connection| connection.asker.clone())
                .ok_or_else(|| MobileError::new("the phone is not connected to its hub"))?;
            let (Some(device), Some(key)) = (&state.device, &state.key) else {
                return Err(MobileError::new("this phone has joined no hub"));
            };
            let change = Change::sign(
                device.list.head(),
                Action::Remove { key: key.public() },
                key,
            );
            (asker, change)
        };
        let inner = self.inner.clone();
        self.inner
            .on(async move {
                asker
                    .ask(Ask::Submit { change })
                    .await
                    .map_err(|error| MobileError::new(error.to_string()))?;
                // The hub has it: it ends this device's session without sending the list, so the
                // links end here and the view says it. The hub's file and the device key go too:
                // started again, the phone is not joined and never dials with a revoked key.
                let mut state = inner.state();
                let ended = state.end();
                let forgotten = match std::fs::remove_file(inner.folder.join(HUB_FILE)) {
                    Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(error),
                    _ => inner.sealed.forget_kept(),
                };
                state.device = None;
                state.key = None;
                state.view.removed();
                state.corrections_left(true);
                drop(state);
                drop(ended);
                forgotten.map_err(|error| MobileError::new(format!("this device's files: {error}")))
            })
            .await
    }

    /// `method` with `params` (a JSON object) on the runner `machine`, signed with the device key:
    /// its result, as JSON, or the runner's refusal.
    pub async fn request(
        &self,
        machine: String,
        method: String,
        params: String,
    ) -> Result<String, MobileError> {
        let params: Value = serde_json::from_str(&params)
            .map_err(|error| MobileError::new(format!("the parameters are not JSON: {error}")))?;
        let inner = self.inner.clone();
        self.inner
            .on(async move {
                inner
                    .call(&machine, &method, params)
                    .await
                    .map(|result| result.to_string())
            })
            .await
    }

    /// Allows or denies the request `number` of `machine`; an Allow from a card is to its `words`,
    /// and is refused once the request says something else.
    pub async fn answer(
        &self,
        machine: String,
        number: u64,
        allow: bool,
        words: Option<String>,
    ) -> Result<(), MobileError> {
        let method = if allow {
            "approval.approve"
        } else {
            "approval.deny"
        };
        let mut asked = json!({"number": number});
        if let Some(words) = words.filter(|words| allow && !words.is_empty()) {
            asked["words"] = words.into();
        }
        let inner = self.inner.clone();
        self.inner
            .on(async move { inner.call(&machine, method, asked).await.map(drop) })
            .await
    }

    /// Allows the removal `number` of `machine` with what its card says would be lost: the card
    /// that says `words`, no other.
    pub async fn allow_discarding(
        &self,
        machine: String,
        number: u64,
        words: String,
    ) -> Result<(), MobileError> {
        let inner = self.inner.clone();
        self.inner
            .on(async move {
                let mut asked = json!({"number": number, "discard": true});
                // A machine of before names no words, and knows none.
                if !words.is_empty() {
                    asked["words"] = words.into();
                }
                inner
                    .call(&machine, "approval.approve", asked)
                    .await
                    .map(drop)
            })
            .await
    }

    /// The request `number` of `machine` whole, as text, read by the parts its machine gives:
    /// what the card that says `words` left out, refused once it says something else.
    pub async fn whole_request(
        &self,
        machine: String,
        number: u64,
        words: String,
    ) -> Result<String, MobileError> {
        let inner = self.inner.clone();
        self.inner
            .on(async move {
                let mut whole = String::new();
                let mut from = Some(0);
                while let Some(at) = from {
                    let asked = json!({"number": number, "from": at});
                    let part = inner.call(&machine, "approval.show", asked).await?;
                    if part["words"].as_str().is_some_and(|now| now != words) {
                        return Err(MobileError::new("it says something else now"));
                    }
                    whole.push_str(part["text"].as_str().unwrap_or_default());
                    from = part["next"].as_u64();
                }
                Ok(whole)
            })
            .await
    }

    /// Stops the turn the session `agent` of `machine` runs.
    pub async fn stop(&self, machine: String, agent: String) -> Result<(), MobileError> {
        let inner = self.inner.clone();
        self.inner
            .on(async move {
                inner
                    .call(&machine, "agent.cancel", json!({"agent": agent}))
                    .await
                    .map(drop)
            })
            .await
    }

    /// Follows the conversation of the session `agent` of `machine`: its latest page and its tree
    /// read at once, then each event, in the view state's `conversation`.
    pub async fn follow(&self, machine: String, agent: String) -> Result<(), MobileError> {
        self.inner.state().view.follow(&machine, &agent);
        let inner = self.inner.clone();
        self.inner
            .on(async move {
                // The latest page only: a long conversation pages in with `older`, never whole.
                let shown = inner
                    .call(
                        &machine,
                        "agent.show",
                        json!({"agent": agent, "before": LATEST}),
                    )
                    .await?;
                let tree = inner
                    .call(&machine, "agent.tree", json!({"agent": agent}))
                    .await;
                // A bot's page has its tasks above its messages (`docs/bots.md`, "Its tasks").
                let bot = inner.state().view.is_bot(&machine, &agent);
                let tasks = match bot {
                    true => inner
                        .call(&machine, "bot.tasks", json!({"bot": agent}))
                        .await
                        .ok(),
                    false => None,
                };
                // Its agents on other machines, which its rail lists with its own.
                let launches = match bot {
                    true => inner
                        .call(&machine, "remote.launches", json!({}))
                        .await
                        .ok(),
                    false => None,
                };
                {
                    let mut state = inner.state();
                    state.view.shown(&machine, &agent, &shown);
                    if let Ok(tree) = &tree {
                        state.view.tree(&machine, &agent, tree);
                    }
                    if let Some(launches) = &launches {
                        state.view.launched(&machine, &agent, launches);
                    }
                    if let Some(tasks) = &tasks {
                        state.view.tasks(&machine, &agent, tasks);
                    }
                }
                inner.note(Note::Changed);
                // Read last and kept at once, so that it is not older than what an event had read.
                // A machine of before refuses it: the page then says nothing of it.
                if bot
                    && let Ok(listens) = inner
                        .call(&machine, "bot.listens", json!({"bot": agent}))
                        .await
                {
                    inner.note(Note::Listens {
                        machine: machine.clone(),
                        bot: agent.clone(),
                        listens,
                    });
                }
                // Read last too. A machine of before has no document.
                if let Ok(link) = inner.link_of(&machine)
                    && let Ok(listed) = inner
                        .whole(&machine, &link, "document.list", json!({"agent": agent}))
                        .await
                {
                    inner.note(Note::Documents {
                        machine,
                        agent,
                        listed,
                    });
                }
                Ok(())
            })
            .await
    }

    /// The page of `agent` is on screen no more: nothing of it is kept, and no event of it is
    /// followed.
    pub fn unfollow(&self) {
        self.inner.state().view.unfollow();
        self.inner.note(Note::Changed);
    }

    /// The page before the oldest events the followed conversation holds, and those before it, one
    /// after the other, while they show nothing: a bot's hidden work, or events with no entry.
    pub async fn older(&self, machine: String, agent: String) -> Result<(), MobileError> {
        let inner = self.inner.clone();
        self.inner
            .on(async move {
                let had = inner.state().view.first_shown(&machine, &agent);
                loop {
                    let Some(first) = inner.state().view.first_followed(&machine, &agent) else {
                        break;
                    };
                    let shown = inner
                        .call(
                            &machine,
                            "agent.show",
                            json!({"agent": agent, "before": first}),
                        )
                        .await?;
                    let mut state = inner.state();
                    state.view.shown(&machine, &agent, &shown);
                    if shown["more"] != true
                        || state.view.first_shown(&machine, &agent) != had
                        || state.view.first_followed(&machine, &agent) == Some(first)
                    {
                        break;
                    }
                }
                inner.note(Note::Changed);
                Ok(())
            })
            .await
    }

    /// A message of the user to the session `agent` of `machine`, with pictures and the passages
    /// it quotes, in the order they were added. The window's limits on pictures hold here before
    /// anything is sent: 20 pictures, 5 MiB each, png, jpeg, gif or webp; and those on `files`,
    /// 20, 20 MiB each and 50 MiB together. The machine judges the quotes, as it does the window's.
    /// `seen` is the asks whose card was in sight as it was sent: it answers those (#2219).
    #[allow(clippy::too_many_arguments)]
    pub async fn send(
        &self,
        machine: String,
        agent: String,
        text: String,
        pictures: Vec<Picture>,
        files: Vec<AttachedFile>,
        quotes: Vec<Quote>,
        seen: Vec<u64>,
    ) -> Result<(), MobileError> {
        let words = json!({"agent": agent, "message": text, "seen": seen});
        self.message(machine, "agent.send", words, (pictures, files), quotes)
            .await
    }

    /// A message of the user to the bot `bot` of `machine` (`bot.send`), as [`Core::send`] sends
    /// one to a session: the same pictures, files, quotes and limits.
    pub async fn send_bot(
        &self,
        machine: String,
        bot: String,
        text: String,
        pictures: Vec<Picture>,
        files: Vec<AttachedFile>,
        quotes: Vec<Quote>,
    ) -> Result<(), MobileError> {
        let words = json!({"bot": bot, "message": text});
        self.message(machine, "bot.send", words, (pictures, files), quotes)
            .await
    }

    /// The picture of the bot `bot` of `machine` whose look is one (`bot.show`): a 128 px square
    /// PNG.
    pub async fn bot_picture(&self, machine: String, bot: String) -> Result<Vec<u8>, MobileError> {
        let inner = self.inner.clone();
        self.inner
            .on(async move {
                let shown = inner
                    .call(&machine, "bot.show", json!({"bot": bot}))
                    .await?;
                let picture = shown["bot"]["picture"]
                    .as_str()
                    .ok_or_else(|| MobileError::new(format!("{bot} has no picture")))?;
                use base64::Engine;
                base64::engine::general_purpose::STANDARD
                    .decode(picture)
                    .map_err(|error| MobileError::new(format!("{bot}'s picture: {error}")))
            })
            .await
    }
}

impl Core {
    /// `words`, the message to send by `method`, with its pictures, files and quotes, checked
    /// first.
    async fn message(
        &self,
        machine: String,
        method: &'static str,
        mut words: Value,
        (pictures, files): (Vec<Picture>, Vec<AttachedFile>),
        quotes: Vec<Quote>,
    ) -> Result<(), MobileError> {
        let text = words["message"].as_str().unwrap_or_default().to_owned();
        if pictures.len() > PICTURES_MOST {
            return Err(MobileError::new(format!(
                "a message carries {PICTURES_MOST} pictures at most"
            )));
        }
        for picture in &pictures {
            if !PICTURE_TYPES.contains(&picture.mime.as_str()) {
                return Err(MobileError::new(format!(
                    "{} is not a picture Flottille takes (png, jpeg, gif or webp)",
                    picture.mime.escape_debug()
                )));
            }
            if picture.data.len() > PICTURE_MOST {
                return Err(MobileError::new("a picture is 5 MiB at most"));
            }
            if picture.data.is_empty() {
                return Err(MobileError::new("a picture is empty"));
            }
        }
        if files.len() > attached::MAX_FILES {
            return Err(MobileError::new(format!(
                "a message carries {} files at most",
                attached::MAX_FILES
            )));
        }
        const MIB: usize = 1024 * 1024;
        for file in &files {
            if file.data.len() > attached::MAX_FILE_BYTES {
                return Err(MobileError::new(format!(
                    "a file is {} MiB at most",
                    attached::MAX_FILE_BYTES / MIB
                )));
            }
            if file.data.is_empty() {
                return Err(MobileError::new("a file is empty"));
            }
        }
        if files.iter().map(|file| file.data.len()).sum::<usize>() > attached::MAX_TOTAL_BYTES {
            return Err(MobileError::new(format!(
                "the files of a message are {} MiB at most, together",
                attached::MAX_TOTAL_BYTES / MIB
            )));
        }
        if text.trim().is_empty() && pictures.is_empty() && files.is_empty() && quotes.is_empty() {
            return Err(MobileError::new("the message is empty"));
        }
        if !quotes.is_empty() {
            let quotes: Vec<flottille_protocol::Quote> = quotes
                .into_iter()
                .map(|quote| flottille_protocol::Quote {
                    text: quote.text,
                    answer: quote.answer,
                    // A passage of a document was written in no message.
                    from: (!quote.agent.is_empty()).then_some(flottille_protocol::QuoteSource {
                        agent: quote.agent,
                        seq: quote.seq,
                    }),
                })
                .collect();
            words["quotes"] = json!(quotes);
        }
        let inner = self.inner.clone();
        self.inner
            .on(async move {
                inner
                    .send_message(&machine, method, words, &pictures, &files)
                    .await
            })
            .await
    }
}

#[uniffi::export]
impl Core {
    /// The user's answers to the ask `asked` of the session `agent` (the number of its
    /// `agent.asked` event), one per question in order: the daemon sends the agent one message.
    pub async fn answer_ask(
        &self,
        machine: String,
        agent: String,
        asked: u64,
        replies: Vec<Reply>,
    ) -> Result<(), MobileError> {
        let answers: Vec<Value> = replies
            .iter()
            .map(|reply| {
                let mut answer = json!({});
                if !reply.choices.is_empty() {
                    answer["choices"] = json!(reply.choices);
                }
                if !reply.text.is_empty() {
                    answer["text"] = json!(reply.text);
                }
                answer
            })
            .collect();
        let params = json!({"agent": agent, "question": asked, "answers": answers});
        let inner = self.inner.clone();
        self.inner
            .on(async move { inner.call(&machine, "agent.answer", params).await.map(drop) })
            .await
    }

    /// A message of the user to the bot `bot` of `machine`, written in a notification (`bot.send`).
    /// When no answer comes, it is sent once more over the next link: `delivery` (`user-` and
    /// hexadecimal digits) names it, so that it is taken once.
    pub async fn reply(
        &self,
        machine: String,
        bot: String,
        text: String,
        delivery: String,
    ) -> Result<(), MobileError> {
        let words = json!({"bot": bot, "message": text, "delivery": delivery});
        let inner = self.inner.clone();
        self.inner
            .on(async move {
                let sent = inner.call(&machine, "bot.send", words.clone()).await;
                let sent = match sent {
                    // Refused now, the first may have been taken all the same.
                    Err(MobileError::Unanswered { .. }) => {
                        let again = inner.linked_call(&machine, "bot.send", words).await;
                        again.or(sent)
                    }
                    sent => sent,
                };
                sent.map(drop)
            })
            .await
    }

    /// The notification `notification` of `machine` is read: the user answered it from the phone's.
    pub async fn read_notice(&self, machine: String, notification: u64) -> Result<(), MobileError> {
        let read = json!({"ids": [notification]});
        let inner = self.inner.clone();
        self.inner
            .on(async move {
                let read = inner.call(&machine, "notifications.read", read).await;
                read.map(drop)
            })
            .await
    }

    /// Puts the session `agent`'s tree in `mode`: `ask`, `auto` or `full`.
    pub async fn set_mode(
        &self,
        machine: String,
        agent: String,
        mode: String,
    ) -> Result<(), MobileError> {
        if !["ask", "auto", "full"].contains(&mode.as_str()) {
            return Err(MobileError::new(format!(
                "{} is not a mode: ask, auto or full",
                mode.escape_debug()
            )));
        }
        let inner = self.inner.clone();
        self.inner
            .on(async move {
                inner
                    .call(
                        &machine,
                        "agent.mode",
                        json!({"agent": agent, "mode": mode}),
                    )
                    .await
                    .map(drop)
            })
            .await
    }

    /// Pins the root session `agent` (`pinned`), never closed for inactivity, or unpins it
    /// (`agent.pin`): its machine refuses a child.
    pub async fn pin(
        &self,
        machine: String,
        agent: String,
        pinned: bool,
    ) -> Result<(), MobileError> {
        let inner = self.inner.clone();
        self.inner
            .on(async move {
                inner
                    .call(
                        &machine,
                        "agent.pin",
                        json!({"agent": agent, "pinned": pinned}),
                    )
                    .await
                    .map(drop)
            })
            .await
    }

    /// The bytes of a picture of the conversation of `agent`, by the name its message gave.
    pub async fn image(
        &self,
        machine: String,
        agent: String,
        name: String,
    ) -> Result<Vec<u8>, MobileError> {
        let inner = self.inner.clone();
        self.inner
            .on(async move {
                use base64::Engine;
                let image = inner
                    .call(
                        &machine,
                        "agent.image",
                        json!({"agent": agent, "name": name}),
                    )
                    .await?;
                base64::engine::general_purpose::STANDARD
                    .decode(image["data"].as_str().unwrap_or_default())
                    .map_err(|error| {
                        MobileError::new(format!("the picture is not readable: {error}"))
                    })
            })
            .await
    }

    /// The file `agent` of `machine` wrote the path of in its message, said by the event `shown`
    /// (`FileLink`), written whole to `to`, a file of the app's own: read with `agent.file`, a
    /// chunk at a time, as every device reads it (`docs/remote.md`, "A file an agent showed").
    /// A machine that is busy is asked again, half a second apart; `to` is removed when the file
    /// does not all arrive.
    pub async fn file(
        &self,
        machine: String,
        agent: String,
        shown: u64,
        to: String,
    ) -> Result<(), MobileError> {
        let inner = self.inner.clone();
        self.inner
            .on(async move {
                use base64::Engine;
                use std::io::Write as _;
                let written = async {
                    let mut file = std::fs::File::create(&to).map_err(|error| {
                        MobileError::new(format!("the copy cannot be written: {error}"))
                    })?;
                    let mut offset = 0u64;
                    loop {
                        let mut tries = 0;
                        let answer = loop {
                            match inner
                                .call(
                                    &machine,
                                    "agent.file",
                                    json!({"agent": agent, "shown": shown, "offset": offset}),
                                )
                                .await
                            {
                                Err(why) if why.to_string().contains("busy:") && tries < 20 => {
                                    tries += 1;
                                    tokio::time::sleep(std::time::Duration::from_millis(500)).await;
                                }
                                answer => break answer?,
                            }
                        };
                        let size = answer["size"].as_u64().unwrap_or_default();
                        let bytes = base64::engine::general_purpose::STANDARD
                            .decode(answer["data"].as_str().unwrap_or_default())
                            .map_err(|_| MobileError::new("the machine sent what is no file"))?;
                        file.write_all(&bytes).map_err(|error| {
                            MobileError::new(format!("the copy cannot be written: {error}"))
                        })?;
                        offset += bytes.len() as u64;
                        if bytes.is_empty() || offset >= size {
                            return Ok(());
                        }
                    }
                };
                let written: Result<(), MobileError> = written.await;
                if written.is_err() {
                    let _ = std::fs::remove_file(&to);
                }
                written
            })
            .await
    }

    /// Opens the address `url` of `machine` through a tunnel: `run`'s own address when a run is
    /// named, else the run that serves the port a `localhost` link writes. The tunnel lives while
    /// the core stays connected, until the machine ends it (the run ended), the link goes, or
    /// `close_tunnel`. A tunnel already held to the same run, for the same use, is the one
    /// answered: no second one. `browser` says the address goes to the user's browser, which no
    /// panel of the app closes: that tunnel ends on its own after ten minutes with no connection.
    /// A caller that goes before the machine answers (the panel was left) leaves no tunnel open.
    /// The phone listens on a random port of `127.0.0.1`, which any app of the phone can reach.
    pub async fn open_address(
        &self,
        machine: String,
        run: Option<String>,
        url: String,
        browser: bool,
    ) -> Result<Opened, MobileError> {
        self.inner
            .open_address_for_caller(machine, run, url, browser)
            .await
    }

    /// Closes the tunnel `tunnel`.
    pub fn close_tunnel(&self, tunnel: String) -> Result<(), MobileError> {
        self.inner.close_tunnel(&tunnel)
    }

    /// What the New session sheet offers for `project` of `machine`, with the window's defaults:
    /// the agents a session can start on, the mode, and the workspaces (#1768).
    pub async fn start_choices(
        &self,
        machine: String,
        project: String,
    ) -> Result<StartChoices, MobileError> {
        let inner = self.inner.clone();
        self.inner
            .on(async move {
                let asked = json!({"project": project});
                let providers = inner.call(&machine, "provider.list", asked.clone()).await?;
                let workspaces = inner
                    .whole(&machine, &inner.link_of(&machine)?, "workspace.list", asked)
                    .await?;
                // What a new workspace's bases propose: no list leaves the form without them.
                let repositories = inner
                    .call(&machine, "project.repositories", json!({"name": project}))
                    .await
                    .unwrap_or_default();
                let listed = inner.state().view.listed_project(&machine, &project);
                Ok(crate::start::choices(
                    &providers,
                    &workspaces,
                    &repositories,
                    &listed["default_repositories"],
                ))
            })
            .await
    }

    /// Makes the workspace `name` of `project` on `machine` as the window's New workspace form
    /// does (`workspace.create`, its parameters): the project's repositories, `branch` none for
    /// the machine's own (`<prefix>/<name>`), each repository's base as typed in `bases` (by
    /// path; the others keep their rule). It is in the view at once, preparing, until its events
    /// say it is ready.
    pub async fn create_workspace(
        &self,
        machine: String,
        project: String,
        name: String,
        branch: Option<String>,
        bases: HashMap<String, String>,
    ) -> Result<String, MobileError> {
        let params = crate::start::workspace_params(&project, &name, branch.as_deref(), &bases)?;
        let name = name.trim().to_owned();
        let inner = self.inner.clone();
        self.inner
            .on(async move {
                inner.call(&machine, "workspace.create", params).await?;
                inner.state().view.workspace_made(&machine, &project, &name);
                inner.note(Note::Changed);
                Ok(name)
            })
            .await
    }

    /// Starts a session in `project` of `machine` as the window's composer does: `agent.start`,
    /// with its parameters, on that machine (`workspace` none for the project's folder, `agent`,
    /// `model` and `effort` none for the machine's defaults). Its id; the session is under its
    /// project in the view at once.
    #[allow(clippy::too_many_arguments)]
    pub async fn start(
        &self,
        machine: String,
        project: String,
        workspace: Option<String>,
        agent: Option<String>,
        model: Option<String>,
        effort: Option<String>,
        mode: String,
        message: String,
    ) -> Result<String, MobileError> {
        let params = crate::start::params(
            &project,
            workspace.as_deref(),
            agent.as_deref(),
            model.as_deref(),
            effort.as_deref(),
            &mode,
            &message,
        )?;
        let inner = self.inner.clone();
        self.inner
            .on(async move {
                let started = inner.call(&machine, "agent.start", params).await?;
                let agent = started["agent"]["id"].as_str().ok_or_else(|| {
                    MobileError::new("Flottille did not say which agent it started")
                })?;
                let title = crate::start::title(&started, &message);
                inner
                    .state()
                    .view
                    .started(&machine, agent, &project, &title);
                inner.note(Note::Changed);
                Ok(agent.to_owned())
            })
            .await
    }

    /// The view state as it is now.
    pub fn view(&self) -> ViewState {
        self.inner.state().view.state()
    }

    /// What `query` finds of the documents, the sessions and the bots of every machine, in the
    /// window's order; nothing while nothing is typed.
    pub fn find(&self, query: String) -> Vec<FoundView> {
        crate::search::find(&self.inner.state().view, &query)
    }

    /// The documents the closed sessions of `project` handed, on every machine, the last changed
    /// first.
    pub fn closed_documents(&self, project: String) -> Vec<KnownDocument> {
        self.inner.state().view.closed_documents(&project)
    }

    /// The document `document` of `machine` as the lists say it now; none once it is removed.
    pub fn known_document(&self, machine: String, document: String) -> Option<KnownDocument> {
        self.inner.state().view.known_document(&machine, &document)
    }

    /// Whether `machine`, which answers, has no document `document` any more.
    pub fn document_is_gone(&self, machine: String, document: String) -> bool {
        self.inner
            .state()
            .view
            .document_is_gone(&machine, &document)
    }
}

impl Drop for Core {
    fn drop(&mut self) {
        self.disconnect();
        // Dropped from anywhere, an async test's task included: nothing waits for its threads.
        if let Some(runtime) = self.runtime.lock().unwrap().take() {
            runtime.shutdown_background();
        }
    }
}

impl State {
    /// Ends the connection, and the one whose first dial runs: what to drop out of the lock.
    fn end(&mut self) -> Option<Connection> {
        self.dialling = None;
        self.connection.take()
    }
}

impl Inner {
    pub(crate) fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap()
    }

    /// Runs `work` on the core's runtime, whoever awaits it (the Kotlin side's executor).
    pub(crate) async fn on<T: Send + 'static>(
        &self,
        work: impl Future<Output = Result<T, MobileError>> + Send + 'static,
    ) -> Result<T, MobileError> {
        self.handle
            .spawn(work)
            .await
            .map_err(|error| MobileError::new(format!("the core failed: {error}")))?
    }

    /// The join accepted: the hub and the key kept, the view told. A join again starts anew:
    /// the connection to the hub before, and what the view held of it, end.
    fn joined(
        &self,
        device: Device,
        key: DeviceKey,
        endpoint: MachineKey,
    ) -> Result<(), MobileError> {
        write_json(&self.folder.join(HUB_FILE), &device)?;
        let mut state = self.state();
        let ended = state.end();
        state.view = View::default();
        if let Ok(members) = device.members() {
            state.view.members(&members, &key.public());
        }
        state.device = Some(device);
        state.key = Some(Arc::new(key));
        state.endpoint = Arc::new(endpoint);
        state.corrections_left(false);
        drop(state);
        drop(ended);
        self.sending.close();
        Ok(())
    }

    pub(crate) fn note(&self, note: Note) {
        if let Some(connection) = &self.state().connection {
            let _ = connection.notes.send(note);
        }
    }

    pub(crate) fn key(&self) -> Result<Arc<DeviceKey>, MobileError> {
        self.state()
            .key
            .clone()
            .ok_or_else(|| MobileError::new("this phone has joined no hub yet"))
    }

    /// A list the hub sent: kept when it checks, refused and said when it does not.
    fn took_list(self: &Arc<Self>, list: flottille_link::MemberList) {
        let mut state = self.state();
        let Some(own) = state.key.as_ref().map(|key| key.public()) else {
            return;
        };
        let Some(device) = state.device.as_mut() else {
            return;
        };
        match device.take(list) {
            Ok(members) => {
                let kept = device.clone();
                let gone = Inner::unlink_gone(&mut state);
                for name in &gone {
                    state.view.forget(name);
                }
                state.view.members(&members, &own);
                state.corrections_left(members.get(&own).is_none());
                drop(state);
                if let Err(error) = write_json(&self.folder.join(HUB_FILE), &kept) {
                    self.state().view.say(error.to_string());
                }
                self.link_runners();
            }
            Err(error) => {
                state.view.say(format!(
                    "the hub sent a member list that does not check, refused: {error}"
                ));
                drop(state);
            }
        }
        self.note(Note::Changed);
    }

    /// Ends the links to the runners that left the list, or whose machine key changed, and their
    /// tasks: nothing of theirs reaches the phone any more, nothing of the phone's reaches them.
    /// Their names.
    fn unlink_gone(state: &mut State) -> Vec<String> {
        let runners = Inner::runners(state);
        let Some(connection) = &mut state.connection else {
            return Vec::new();
        };
        let mut gone = Vec::new();
        connection.linking.retain(|name, (machine, task)| {
            let still = runners
                .iter()
                .any(|(runner, key)| runner == name && key == machine);
            if !still {
                task.abort();
                gone.push(name.clone());
            }
            still
        });
        for name in &gone {
            if let Some(link) = connection.links.remove(name) {
                link.close("this machine left the user's list");
            }
        }
        gone
    }

    /// The runners of the list, by name, with their machine keys.
    pub(crate) fn runners(state: &State) -> Vec<(String, PublicKey)> {
        let (Some(device), Some(key)) = (&state.device, &state.key) else {
            return Vec::new();
        };
        let Ok(members) = device.members() else {
            return Vec::new();
        };
        members
            .members()
            .iter()
            .filter(|member| member.role == Role::Runner && member.key != key.public())
            .filter_map(|member| Some((member.name.clone(), member.machine?)))
            .collect()
    }

    /// A task for each runner no task links to yet.
    fn link_runners(self: &Arc<Self>) {
        let mut state = self.state();
        let runners = Inner::runners(&state);
        // Between two sessions to the hub, nothing to link through: the next one links them.
        let Some(connection) = state
            .connection
            .as_mut()
            .filter(|connection| connection.endpoint.is_some())
        else {
            return;
        };
        for (name, machine) in runners {
            if let std::collections::hash_map::Entry::Vacant(vacant) =
                connection.linking.entry(name)
            {
                let task =
                    self.handle
                        .spawn(keep_linked(self.clone(), vacant.key().clone(), machine));
                vacant.insert((machine, task.abort_handle()));
            }
        }
    }

    pub(crate) fn request_id(&self) -> String {
        self.ids.fetch_add(1, Ordering::Relaxed).to_string()
    }

    /// The link to `machine`, or why there is none.
    pub(crate) fn link_of(&self, machine: &str) -> Result<Link, MobileError> {
        let mut state = self.state();
        let why = state
            .view
            .state()
            .machines
            .into_iter()
            .find(|view| view.name == machine)
            .map(|view| view.why);
        let connection = state
            .connection
            .as_mut()
            .ok_or_else(|| MobileError::new("the phone is not connected to its hub"))?;
        match connection.links.get(machine) {
            Some(link) => Ok(link.clone()),
            None => Err(MobileError::new(match why {
                Some(why) => format!("{machine} is not linked: {why}"),
                None => format!(
                    "no machine of the user's is named {}",
                    machine.escape_debug()
                ),
            })),
        }
    }

    /// Sends `method` with `params` to `machine` on `link`, signed with the device key: what comes
    /// back on its stream.
    pub(crate) async fn ask(
        &self,
        machine: &str,
        link: &Link,
        method: &str,
        params: Value,
    ) -> Result<flottille_link::Answers, MobileError> {
        let key = self.key()?;
        let id = self.request_id();
        let request = Request::sign(&key, &id, machine, method, &params, SystemTime::now())
            .map_err(|error| MobileError::new(error.to_string()))?;
        let request = serde_json::to_value(&request).expect("a request is JSON");
        let message = Message::Client(request);
        // A request is one frame of the link: what cannot fit, once signed (its parameters travel
        // as a string, escaped again, besides the key, the signature and the nonce), is refused
        // here saying why, rather than ending the link.
        let size = serde_json::to_vec(&message)
            .expect("a message is JSON")
            .len();
        if size > flottille_link::FRAME_LIMIT {
            return Err(MobileError::new(TOO_BIG));
        }
        link.ask(&message)
            .await
            .map_err(|error| MobileError::new(error.to_string()))
    }

    /// The message `words` to `machine` with its `pictures` and `attached` files: inline when,
    /// signed, it fits one frame of the link, else the files sent first in chunks, each a signed request of its own, then
    /// the message naming their upload (`docs/remote.md`, "Pictures sent to another machine"). It
    /// is judged from the pictures' sizes, and one is encoded only as it goes: a phone never holds
    /// 20 large pictures encoded at once. What the runner refuses says which picture and why.
    async fn send_message(
        &self,
        machine: &str,
        method: &str,
        mut words: Value,
        pictures: &[Picture],
        files: &[AttachedFile],
    ) -> Result<(), MobileError> {
        let mut sent = self
            .send_with(machine, method, words.clone(), pictures, files)
            .await;
        // A machine of before refuses the message for one field it does not know, and gets it
        // without, as from the window: the passages go in the words (`quotes`, #2428), and any
        // message answers what was in sight (`seen`, #2219).
        for field in ["quotes", "seen"] {
            let unknown = format!("unknown field `{field}`");
            if !matches!(&sent, Err(why) if why.to_string().contains(&unknown)) {
                continue;
            }
            match field {
                "quotes" => flottille_protocol::quote::in_words(&mut words),
                _ => {
                    words.as_object_mut().map(|words| words.remove(field));
                }
            }
            sent = self
                .send_with(machine, method, words.clone(), pictures, files)
                .await;
        }
        // Refused by a machine from before files could be attached, it says so, not what its
        // parser said.
        match sent {
            Err(why) if !files.is_empty() => {
                Err(attached::older(&why.to_string()).map_or(why, MobileError::new))
            }
            sent => sent,
        }
    }

    /// [`Inner::send_message`], what it refuses as the machine said it.
    async fn send_with(
        &self,
        machine: &str,
        method: &str,
        mut words: Value,
        pictures: &[Picture],
        attached: &[AttachedFile],
    ) -> Result<(), MobileError> {
        let files: Vec<flottille_link::Attached> = pictures
            .iter()
            .map(|picture| flottille_link::Attached::Picture {
                mime: &picture.mime,
                bytes: &picture.data,
            })
            .chain(attached.iter().map(|file| flottille_link::Attached::File {
                name: &file.name,
                bytes: &file.data,
            }))
            .collect();
        if files.is_empty() || flottille_link::fits_with(method, &words, &files) {
            use base64::Engine;
            if !attached.is_empty() {
                words["files"] = attached
                    .iter()
                    .map(|file| {
                        json!({"name": file.name,
                            "data": base64::engine::general_purpose::STANDARD.encode(&file.data)})
                    })
                    .collect();
            }
            if !pictures.is_empty() {
                words["images"] = pictures
                    .iter()
                    .map(|picture| {
                        json!({"mime": picture.mime,
                            "data": base64::engine::general_purpose::STANDARD.encode(&picture.data)})
                    })
                    .collect();
            }
            return self.call(machine, method, words).await.map(drop);
        }
        // The words still travel in one frame: when they cannot, nothing is sent.
        if !flottille_link::fits(method, &words) {
            return Err(MobileError::new(TOO_BIG));
        }
        let link = self.link_of(machine)?;
        let upload = flottille_link::upload_name().map_err(MobileError::new)?;
        for chunk in flottille_link::upload_chunks(&upload, &files) {
            self.call_on(machine, &link, "agent.upload", chunk).await?;
        }
        words["upload"] = json!(upload);
        self.call_on(machine, &link, method, words).await.map(drop)
    }

    /// `method` on `machine`: its result, or its refusal.
    pub(crate) async fn call(
        &self,
        machine: &str,
        method: &str,
        params: Value,
    ) -> Result<Value, MobileError> {
        let link = self.link_of(machine)?;
        self.call_on(machine, &link, method, params).await
    }

    async fn call_on(
        &self,
        machine: &str,
        link: &Link,
        method: &str,
        params: Value,
    ) -> Result<Value, MobileError> {
        let mut answers = self.ask(machine, link, method, params).await?;
        match answers.next().await {
            Some(Ok(answer)) => match answer.get("error") {
                Some(error) => {
                    let why = error["message"]
                        .as_str()
                        .unwrap_or("the runner refused it")
                        .to_owned();
                    // The daemon's own words for a request or a question it does not wait for any
                    // more.
                    let gone = error["code"] == "not-found"
                        || GONE.iter().any(|words| why.contains(words));
                    Err(match gone {
                        true => MobileError::Gone { why },
                        false => MobileError::new(why),
                    })
                }
                None => Ok(answer["result"].clone()),
            },
            Some(Err(error @ LinkError::Declined { .. })) => {
                Err(MobileError::new(error.to_string()))
            }
            Some(Err(error)) => Err(MobileError::Unanswered {
                why: error.to_string(),
            }),
            None => Err(MobileError::Unanswered {
                why: format!("the link to {machine} ended before it answered"),
            }),
        }
    }

    /// A list of the runner read whole, page by page, as the window reads it. What it cannot give
    /// of it is said, once: a runner of before, or a page it refused. What came before that page is
    /// `partial`, which adds to what the phone knows and removes nothing (`View::waiting`).
    pub(crate) async fn whole(
        &self,
        machine: &str,
        link: &Link,
        method: &str,
        params: Value,
    ) -> Result<Value, MobileError> {
        let mut pages = Pages::new(method, params);
        let failed = loop {
            match self.call_on(machine, link, method, pages.params()).await {
                Ok(answer) => {
                    if !pages.add(answer) {
                        break None;
                    }
                }
                Err(error) => {
                    if !pages.refused(&error.to_string()) {
                        break Some(error);
                    }
                }
            }
        };
        let begun = pages.begun();
        let mut read = pages.read();
        let missing = match failed {
            Some(error) if !begun => return Err(error),
            Some(error) => {
                read["partial"] = json!(true);
                pages::not_read(method, &error.to_string())
            }
            None if read["more"] == true => pages::cut(method),
            None => return Ok(read),
        };
        self.state().view.say_once(format!("{machine}: {missing}"));
        Ok(read)
    }

    /// What the runner lists when it links: its sessions, the requests that wait and its
    /// projects.
    async fn load(&self, machine: &str, link: &Link) -> Result<(), MobileError> {
        // The live trees and the sessions that ended last, as the window reads them: not every
        // agent that ever ran. A runner of before lists them all.
        let live = json!({"live": true, "ended": ENDED});
        let agents = match self.whole(machine, link, "agent.list", live).await {
            Err(error) if error.to_string().contains("unknown field") => {
                self.whole(machine, link, "agent.list", json!({})).await?
            }
            read => read?,
        };
        // A machine of before may hold a request larger than the link: its sessions still show,
        // with the requests the phone knew, and the app says so (#2217).
        let requests = match self.whole(machine, link, "approval.list", json!({})).await {
            Ok(requests) => requests,
            Err(error) if error.to_string().contains(PAST_A_LINK) => {
                self.state().view.say(format!(
                    "The requests of {machine} could not be read: {error}"
                ));
                Value::Null
            }
            Err(error) => return Err(error),
        };
        // The sheet's list only: a machine that will not list its projects still shows its
        // sessions, and the projects it listed last.
        let projects = self
            .call_on(machine, link, "project.list", json!({}))
            .await
            .ok();
        // What its routines hold, which the routine events keep up from then on (#1893).
        let routines = self
            .call_on(machine, link, "routine.list", json!({}))
            .await
            .ok();
        // The bots, which head the Sessions destination; their events keep them up from then on.
        let bots = self.whole(machine, link, "bot.list", json!({})).await.ok();
        self.note(Note::Loaded {
            machine: machine.to_owned(),
            agents,
            requests,
            projects,
            routines,
            bots,
        });
        // Lost with its link: the next one reads it. A runner of before has none, and refuses.
        match self.list_documents(machine, link).await {
            Err(why) if link.is_gone() => Err(why),
            _ => Ok(()),
        }
    }

    /// Reads what the runner lists of the documents.
    async fn list_documents(&self, machine: &str, link: &Link) -> Result<(), MobileError> {
        let listed = self
            .whole(machine, link, "document.list", json!({}))
            .await?;
        self.note(Note::Listed {
            machine: machine.to_owned(),
            listed,
        });
        Ok(())
    }

    /// The runner's events on `link`, after the last one handed over, until the link ends. The
    /// pump hands them over, and only then counts them seen.
    async fn watch(self: &Arc<Self>, machine: &str, key: PublicKey, link: &Link) {
        let after = self.state().seen.get(&machine_id(&key)).copied();
        let params = match after {
            Some(after) => json!({"after": after}),
            None => json!({}),
        };
        let Ok(mut answers) = self.ask(machine, link, "events.watch", params).await else {
            return;
        };
        while let Some(Ok(frame)) = answers.next().await {
            if let Some(event) = frame.get("event") {
                if event["seq"].as_u64().is_none() {
                    continue;
                }
                self.note(Note::Event {
                    machine: machine.to_owned(),
                    key,
                    event: event.clone(),
                });
                // A bot made says only its name, and another machine's list of bots says only that
                // it changed: the list is read again, beside the events.
                if event["name"] == "bot.created"
                    || event["name"] == "bot.updated" && event["data"]["machine"].is_string()
                {
                    let (inner, link, machine) = (self.clone(), link.clone(), machine.to_owned());
                    tokio::spawn(async move {
                        if let Ok(bots) = inner.whole(&machine, &link, "bot.list", json!({})).await
                        {
                            inner.note(Note::Bots { machine, bots });
                        }
                    });
                }
                // A request said in other words says only its number: the list is read again, so
                // that the card says what an answer would be to (#2217). So is one that asks a
                // launch, whose event leaves its brief out (#2496).
                let launch = event["name"] == "approval.requested"
                    && event["data"]["tool"] == "agent_launch"
                    && !event["data"]["cut"].is_null();
                if event["name"] == "approval.reworded" || launch {
                    let (inner, link, machine) = (self.clone(), link.clone(), machine.to_owned());
                    tokio::spawn(async move {
                        if let Ok(requests) = inner
                            .whole(&machine, &link, "approval.list", json!({}))
                            .await
                        {
                            inner.note(Note::Requests { machine, requests });
                        }
                    });
                }
                // Several copies of another machine's changed at once: the event names none.
                if event["name"] == "document.changed" && event["data"]["document"].is_null() {
                    let (inner, link, machine) = (self.clone(), link.clone(), machine.to_owned());
                    tokio::spawn(async move {
                        let _ = inner.list_documents(&machine, &link).await;
                    });
                }
                let limited = self.state().view.limit_to_read(machine, event);
                for agent in limited {
                    self.read_limit(machine, agent);
                }
                // The followed bot's agents on other machines follow their news, as the window's
                // rail does: one launched, what that machine says of them in a `remote.` event, or
                // a delivery to the bot.
                let name = event["name"].as_str().unwrap_or_default();
                let bot = self.state().view.followed_bot(machine);
                // What it listens to changed, or something was heard: the event says only whose.
                if let Some(bot) = &bot
                    && name == "bot_listen.changed"
                    && event["data"]["bot"] == bot.as_str()
                {
                    let (inner, link) = (self.clone(), link.clone());
                    let (machine, bot) = (machine.to_owned(), bot.clone());
                    tokio::spawn(async move {
                        if let Ok(listens) = inner
                            .call_on(&machine, &link, "bot.listens", json!({"bot": bot}))
                            .await
                        {
                            inner.note(Note::Listens {
                                machine,
                                bot,
                                listens,
                            });
                        }
                    });
                }
                if let Some(bot) = bot
                    && (name.starts_with("remote.")
                        || name == "agent.tool_served" && event["data"]["tool"] == "agent_launch"
                        || name.starts_with("delivery.") && event["data"]["agent"] == bot.as_str())
                {
                    let (inner, link, machine) = (self.clone(), link.clone(), machine.to_owned());
                    tokio::spawn(async move {
                        if let Ok(launches) = inner
                            .call_on(&machine, &link, "remote.launches", json!({}))
                            .await
                        {
                            inner.note(Note::Launches { machine, launches });
                        }
                    });
                }
            } else if let Some(error) = frame.get("error") {
                let mut state = self.state();
                state.view.say(format!(
                    "{machine} refused to send its events: {}",
                    error["message"].as_str().unwrap_or_default()
                ));
                return;
            } else if let Some(started) = frame["result"]["after"].as_u64() {
                // The first watch of a runner: where its events start for this phone, a position
                // and no event, kept at once so that the next start resumes there.
                let mut state = self.state();
                if let std::collections::btree_map::Entry::Vacant(vacant) =
                    state.seen.entry(machine_id(&key))
                {
                    vacant.insert(started);
                    keep_seen(&self.folder, &state.seen);
                }
            }
        }
    }

    /// The link to the runner `machine`, whose machine key is `key`, up or down. A task the list
    /// ended in the meantime changes nothing.
    fn online(
        &self,
        machine: &str,
        key: PublicKey,
        link: Option<Link>,
        peer: PeerState,
        why: &str,
    ) {
        let mut state = self.state();
        let current = state.connection.as_ref().is_some_and(|connection| {
            connection
                .linking
                .get(machine)
                .is_some_and(|(linked, _)| *linked == key)
        });
        if !current {
            if let Some(link) = link {
                link.close("this machine left the user's list");
            }
            return;
        }
        // Every link goes through the hub.
        let through_hub = link.is_some();
        state.view.online(machine, peer, through_hub, why);
        if let Some(connection) = &mut state.connection {
            match link {
                Some(link) => {
                    connection.links.insert(machine.to_owned(), link);
                }
                None => {
                    connection.links.remove(machine);
                }
            }
        }
        drop(state);
        self.note(Note::Changed);
    }
}

async fn connect(inner: Arc<Inner>, listener: Arc<dyn Listener>) -> Result<(), MobileError> {
    let id = inner.connections.fetch_add(1, Ordering::Relaxed);
    let ended = {
        let mut state = inner.state();
        let ended = state.end();
        state.dialling = Some(id);
        ended
    };
    drop(ended);
    let first = dial(&inner).await;
    let (notes, received) = tokio::sync::mpsc::unbounded_channel();
    {
        let mut state = inner.state();
        // Ended while it dialled (the app left, or connected again): nothing of it stays.
        if state.dialling != Some(id) {
            return Err(MobileError::new(
                "this connection to the hub ended before the hub answered",
            ));
        }
        state.dialling = None;
        if let Err(Failed::Refused(why)) = &first {
            return Err(MobileError::new(why.clone()));
        }
        // Spawned under the lock: neither runs before the connection is the current one.
        let pump = tokio::spawn(pump(inner.clone(), id, received, listener));
        let hub = tokio::spawn(keep_hub(inner.clone(), id, first));
        state.connection = Some(Connection {
            id,
            notes,
            asker: None,
            endpoint: None,
            links: HashMap::new(),
            linking: HashMap::new(),
            tasks: vec![pump.abort_handle(), hub.abort_handle()],
        });
    }
    inner.note(Note::Changed);
    Ok(())
}

/// Why no session to the hub could be made.
enum Failed {
    /// The hub refused the phone, or the phone cannot dial it: not dialled again.
    Refused(String),
    /// It could not be reached, or the session was lost on the way: dialled again.
    Lost(String),
}

/// A session to the hub, the phone said present on it, and the endpoint its links go through.
async fn dial(inner: &Arc<Inner>) -> Result<(Session, flottille_link::Asker, Endpoint), Failed> {
    let (device, machine) = {
        let state = inner.state();
        let device = state
            .device
            .clone()
            .ok_or_else(|| Failed::Refused("this phone has joined no hub yet".to_owned()))?;
        (device, state.endpoint.clone())
    };
    let said = |error: flottille_link::ControlError| {
        use flottille_link::ControlError;
        match error {
            ControlError::Unreachable { .. } | ControlError::Lost { .. } => {
                Failed::Lost(error.to_string())
            }
            error => Failed::Refused(error.to_string()),
        }
    };
    let mut session = device
        .connect(&machine, &crate::hello(), &Tls::System)
        .await
        .map_err(said)?;
    let asker = session.asker();
    asker
        .ask(Ask::About {
            device: "phone".to_owned(),
            system: "android".to_owned(),
            // This core reads a notice (drawn by #828): the hub may send them.
            notices: true,
        })
        .await
        .map_err(said)?;
    asker
        .ask(Ask::Presence {
            active: true,
            last_input: now_seconds(),
        })
        .await
        .map_err(said)?;
    let endpoint = Endpoint::new(&machine).map_err(|error| Failed::Refused(error.to_string()))?;
    // Its links to the runners go through this session to the hub, as a daemon's do.
    if let Some(port) = session.relay() {
        endpoint.through(port);
    }
    if let Some(name) = Some(inner.state().view.state().name).filter(|name| !name.is_empty()) {
        endpoint.name_as(&name);
    }
    Ok((session, asker, endpoint))
}

/// Keeps the session to the hub of the connection `id`, from its first dial: what the hub pushes,
/// until the session ends; then dialled again after a wait that grows while it fails, or at once
/// when the network changed, until the hub refuses the phone or the connection ends.
async fn keep_hub(
    inner: Arc<Inner>,
    id: u64,
    mut dialled: Result<(Session, flottille_link::Asker, Endpoint), Failed>,
) {
    let mut wait = FIRST_WAIT;
    loop {
        let why = match dialled {
            Ok((session, asker, endpoint)) => {
                if !inner.hub_up(id, asker, endpoint) {
                    return;
                }
                let since = tokio::time::Instant::now();
                let why = control(&inner, session).await;
                // A hub that drops the phone as soon as it is in is no hub reached: the wait goes
                // on growing, and starts again only after a session that lasted.
                if since.elapsed() >= LONGEST_WAIT {
                    wait = FIRST_WAIT;
                }
                why
            }
            Err(Failed::Refused(why)) => {
                inner.hub_down(id, &why, false);
                return;
            }
            Err(Failed::Lost(why)) => why,
        };
        if !inner.hub_down(id, &why, true) {
            return;
        }
        tokio::select! {
            _ = tokio::time::sleep(wait) => {}
            _ = inner.network.notified() => {}
        }
        wait = (wait * 2).min(LONGEST_WAIT);
        dialled = dial(&inner).await;
    }
}

impl Inner {
    /// A session to the hub is open for the connection `id`: its asker and its endpoint taken, the
    /// links to the runners made through it as at a first connect. Whether `id` is current.
    fn hub_up(self: &Arc<Self>, id: u64, asker: flottille_link::Asker, endpoint: Endpoint) -> bool {
        {
            let mut state = self.state();
            let Some(connection) = state
                .connection
                .as_mut()
                .filter(|connection| connection.id == id)
            else {
                return false;
            };
            connection.unlink("the session to the hub was made again");
            connection.asker = Some(asker);
            connection.endpoint = Some(endpoint);
            state.view.hub("");
        }
        self.note(Note::Changed);
        self.link_runners();
        true
    }

    /// No session to the hub for the connection `id`, for `why`: its links to the runners end with
    /// it, and the view says whether the hub is dialled `again`. Whether `id` is current.
    fn hub_down(&self, id: u64, why: &str, again: bool) -> bool {
        {
            let mut state = self.state();
            let runners = Inner::runners(&state);
            let Some(connection) = state
                .connection
                .as_mut()
                .filter(|connection| connection.id == id)
            else {
                return false;
            };
            connection.unlink("the session to the hub ended");
            connection.asker = None;
            connection.endpoint = None;
            for (name, _) in &runners {
                state.view.online(
                    name,
                    PeerState::Offline,
                    false,
                    "the session to the hub ended",
                );
            }
            match again {
                true => state.view.reconnecting(why),
                false => state.view.hub(why),
            }
        }
        self.note(Note::Changed);
        true
    }
}

impl Inner {
    /// What the runner whose machine key is `from` told this phone: its row read back over the
    /// link, then in the view for the app to draw; a dismissal leaves the view at once. The notice
    /// holds only a kind and ids: the words are the runner's own, read from its centre.
    async fn noticed(self: Arc<Self>, from: PublicKey, notice: Notice) {
        let runner = Inner::runners(&self.state())
            .into_iter()
            .find(|(_, key)| *key == from)
            .map(|(name, _)| name);
        // The hub relays a runner's notices only; one of a machine not in the list is no one's.
        let Some(machine) = runner else {
            return;
        };
        let number = notice.notification;
        let kind = match notice.kind {
            NoticeKind::Request => "request",
            NoticeKind::Question => "question",
            NoticeKind::Report => "report",
            NoticeKind::Failure => "failure",
            NoticeKind::Dismissed => {
                self.state().view.dismissed(&machine, number);
                self.note(Note::Changed);
                return;
            }
        };
        // Handled once: the hub sends again what it keeps at each new session.
        let handled = (machine_id(&from), number);
        if self.state().noticed.contains(&handled) {
            return;
        }
        let asked = json!({"after": number.saturating_sub(1), "limit": 1});
        let read = self
            .linked_call(&machine, "notifications.list", asked)
            .await;
        let row = match &read {
            Ok(listed) => listed["notifications"]
                .as_array()
                .and_then(|rows| rows.iter().find(|row| row["id"] == number).cloned())
                .unwrap_or_default(),
            Err(_) => Value::Null,
        };
        // Counted handled once its row was read: a row that could not be is read again when the
        // hub sends the notice again.
        if read.is_ok() {
            let mut state = self.state();
            if state.noticed.contains(&handled) {
                return;
            }
            state.noticed.push_back(handled);
            if state.noticed.len() > NOTICED_KEPT {
                state.noticed.pop_front();
            }
            let _ = write_json(&self.folder.join(NOTICED_FILE), &state.noticed);
        }
        // Read or answered at another client: its dismissal may never have come (the runner's
        // session to the hub down then, or the runner started again since).
        if !row["read_at"].is_null() || row["resolved"] == true {
            return;
        }
        let said = |field: &str| row[field].as_str().unwrap_or_default().to_owned();
        let session = notice
            .session
            .map(|session| session.as_str().to_owned())
            .unwrap_or_default();
        let mut state = self.state();
        // A bot's message is titled by the bot, as the desktop's is.
        let title = match row["kind"].as_str() {
            Some("told") => state.view.bot_name(&machine, &session),
            _ => None,
        }
        .unwrap_or_else(|| said("title"));
        // The row's own request, fixed now: Allow answers it or nothing, never another request
        // that waits later in the same session.
        let request = match kind {
            "request" => row["request"].as_u64().unwrap_or_default(),
            _ => 0,
        };
        // A runner of before does not say what it offers: a request was answered with both.
        let offers: Offers = match row.get("offers") {
            Some(offers) => serde_json::from_value(offers.clone()).unwrap_or_default(),
            None if request > 0 => Offers::request(true),
            None => Offers::default(),
        };
        let written = offers.written.unwrap_or_default();
        state.view.noticed(NoticeView {
            machine,
            notification: number,
            kind: kind.to_owned(),
            session,
            title,
            excerpt: match row["whole"].as_str() {
                Some(whole) => whole.to_owned(),
                None => said("excerpt"),
            },
            request,
            words: said("words"),
            allows: offers.allow,
            denies: offers.deny,
            choices: offers.choices,
            written: written.label,
            placeholder: written.placeholder,
            question: row["question"].as_u64().unwrap_or_default(),
        });
        drop(state);
        self.note(Note::Changed);
    }

    /// Whether `machine` is linked now: a link that ended may be held a moment still.
    pub(crate) fn is_linked(&self, machine: &str) -> bool {
        self.link_of(machine).is_ok_and(|link| !link.is_gone())
    }

    /// Whether a link to `machine` is made within [`LINK_SOON`]; at once no for one that has been
    /// off for longer.
    pub(crate) async fn linked_soon(&self, machine: &str) -> bool {
        let until = tokio::time::Instant::now() + LINK_SOON;
        let off = || {
            let soon = LINK_SOON.as_millis() as u64;
            self.state().view.off_since(machine, soon)
        };
        while !self.is_linked(machine) {
            if off() || tokio::time::Instant::now() >= until {
                return false;
            }
            tokio::time::sleep(FIRST_WAIT).await;
        }
        true
    }

    /// Reads the line of `agent` of `machine` again, for what it says of its usage limit: one read
    /// at a time, and once more when it was asked again meanwhile, so that the last one read is the
    /// newest. One lost with its link is asked again by the next link ([`Inner::lost`]), never
    /// before: the machine may be off for days.
    fn read_limit(self: &Arc<Self>, machine: &str, agent: String) {
        let key = (machine.to_owned(), agent);
        if let Some(again) = self.state().reading.get_mut(&key) {
            *again = true;
            return;
        }
        self.state().reading.insert(key.clone(), false);
        let inner = self.clone();
        tokio::spawn(async move {
            loop {
                let (machine, agent) = key.clone();
                let asked = json!({"agent": agent});
                let read = inner.call(&machine, "agent.status", asked).await;
                // An agent that is gone has nothing to read.
                let lost = matches!(&read, Err(why) if !matches!(why, MobileError::Gone { .. }));
                if let Ok(read) = read
                    && let line = read["agent"].clone()
                    && line.is_object()
                {
                    inner.note(Note::Limit {
                        machine,
                        agent,
                        line,
                    });
                }
                let mut state = inner.state();
                match state.reading.get_mut(&key) {
                    Some(again) if *again && !lost => *again = false,
                    _ => {
                        state.reading.remove(&key);
                        if lost {
                            state.lost.insert(key);
                        }
                        return;
                    }
                }
            }
        });
    }

    /// The agents of `machine` whose read was lost with a link: each is given once.
    fn lost(&self, machine: &str) -> Vec<String> {
        let mut state = self.state();
        let lost = std::mem::take(&mut state.lost);
        let (its, others) = lost.into_iter().partition(|(of, _)| of == machine);
        state.lost = others;
        let its: BTreeSet<(String, String)> = its;
        its.into_iter().map(|(_, agent)| agent).collect()
    }

    /// The line of a limit near of the page followed is closed, and kept so on the phone.
    pub(crate) fn close_limit(&self) {
        // Written under the state's lock: two writers never cross.
        let mut state = self.state();
        if let Some(closed) = state.view.close_limit() {
            let _ = write_json(&self.folder.join(CLOSED_FILE), closed);
        }
    }

    /// What the bar of the page followed says for the moment `moment` ends in a while.
    fn fold_soon(self: &Arc<Self>, moment: u64) {
        let inner = self.clone();
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(limit_bar::OVER_MS)).await;
            if inner.state().view.fold(moment) {
                inner.note(Note::Changed);
            }
        });
    }

    /// `method` on `machine` once it is linked, within `NOTICE_WAIT`.
    async fn linked_call(
        &self,
        machine: &str,
        method: &str,
        params: Value,
    ) -> Result<Value, MobileError> {
        let until = tokio::time::Instant::now() + NOTICE_WAIT;
        loop {
            match self.link_of(machine) {
                Ok(link) => return self.call_on(machine, &link, method, params).await,
                Err(error) if tokio::time::Instant::now() >= until => return Err(error),
                Err(_) => tokio::time::sleep(FIRST_WAIT).await,
            }
        }
    }
}

/// What the hub pushes, until the session ends: why it did.
async fn control(inner: &Arc<Inner>, mut session: Session) -> String {
    while let Some(pushed) = session.next().await {
        match pushed {
            Pushed::List(list) => inner.took_list(list),
            Pushed::Notice { from, notice } => {
                tokio::spawn(inner.clone().noticed(from, notice));
            }
            Pushed::Presence(_) | Pushed::Facts(_) | Pushed::Shared(_) | Pushed::Memory { .. } => {}
        }
    }
    session.ended()
}

/// A watch that lasted this long held: the runner is dialled again at once after it.
const HELD: std::time::Duration = std::time::Duration::from_secs(10);

/// Keeps a link to the runner `name`: dialled, listed once, its events watched; dialled again
/// when it ends, after a wait that grows while it fails, until the runner leaves the list.
async fn keep_linked(inner: Arc<Inner>, name: String, machine: PublicKey) {
    let mut wait = FIRST_WAIT;
    let mut loaded = false;
    loop {
        let found = {
            let state = inner.state();
            state
                .connection
                .as_ref()
                .and_then(|connection| connection.endpoint.clone())
        };
        let Some(endpoint) = found else {
            return;
        };
        match link::dial(&endpoint, machine, &name).await {
            Ok(linked) => {
                inner.online(&name, machine, Some(linked.clone()), PeerState::Online, "");
                // What the user wrote there, and what this machine may keep for another.
                inner.send_corrections();
                let lost = inner.lost(&name);
                if !loaded {
                    loaded = inner.load(&name, &linked).await.is_ok();
                } else {
                    // Its list is read once: what was being read as the link ended is not in it.
                    for agent in lost {
                        inner.read_limit(&name, agent);
                    }
                }
                let watched = tokio::time::Instant::now();
                inner.watch(&name, machine, &linked).await;
                // The wait is short again only after a watch that held: one that ends at once
                // (an event it cannot read) is not dialled again ten times a second (#2143).
                if watched.elapsed() >= HELD {
                    wait = FIRST_WAIT;
                }
                inner.online(&name, machine, None, PeerState::Offline, "its link ended");
            }
            Err(error) => inner.online(&name, machine, None, error.state(), &error.to_string()),
        }
        let still = Inner::runners(&inner.state())
            .iter()
            .any(|(runner, key)| *runner == name && *key == machine);
        if !still {
            if let Some(connection) = &mut inner.state().connection
                && connection
                    .linking
                    .get(&name)
                    .is_some_and(|(linked, _)| *linked == machine)
            {
                connection.linking.remove(&name);
            }
            return;
        }
        // A runner that comes online is dialled at once.
        tokio::select! {
            _ = tokio::time::sleep(wait) => {}
            _ = endpoint.online_changed() => {}
        }
        wait = (wait * 2).min(LONGEST_WAIT);
    }
}

/// The notes, in batches: the first, and whatever comes within `BATCH_WAIT` of it. An event
/// counts as seen once its batch is handed over, never before: a connection that ends, or an app
/// killed, with events on their way, has them sent again. A pump of a connection that ended hands
/// nothing over.
async fn pump(
    inner: Arc<Inner>,
    connection: u64,
    mut received: UnboundedReceiver<Note>,
    listener: Arc<dyn Listener>,
) {
    while let Some(first) = received.recv().await {
        let mut notes = vec![first];
        let until = tokio::time::Instant::now() + BATCH_WAIT;
        while notes.len() < BATCH_MOST {
            match tokio::time::timeout_at(until, received.recv()).await {
                Ok(Some(note)) => notes.push(note),
                _ => break,
            }
        }
        let (batch, handed) = {
            let mut state = inner.state();
            if state.connection.as_ref().map(|current| current.id) != Some(connection) {
                return;
            }
            let listed = Inner::runners(&state);
            // The last number of each runner this batch hands over.
            let mut handed: BTreeMap<String, u64> = BTreeMap::new();
            let mut events = Vec::new();
            for note in notes {
                match note {
                    Note::Event {
                        machine,
                        key,
                        event,
                    } => {
                        // A runner the list no longer holds says nothing.
                        if !listed
                            .iter()
                            .any(|(runner, listed)| *runner == machine && *listed == key)
                        {
                            continue;
                        }
                        let id = machine_id(&key);
                        let seq = event["seq"].as_u64().unwrap_or_default();
                        // Never twice: a watch again resends what was on its way.
                        let seen = handed.get(&id).or_else(|| state.seen.get(&id));
                        if seen.is_some_and(|seen| seq <= *seen) {
                            continue;
                        }
                        handed.insert(id, seq);
                        state.view.apply(&machine, &event);
                        events.push(Event {
                            seq,
                            name: event["name"].as_str().unwrap_or_default().to_owned(),
                            data: event["data"].to_string(),
                            machine,
                        });
                    }
                    Note::Loaded {
                        machine,
                        agents,
                        requests,
                        projects,
                        routines,
                        bots,
                    } => {
                        state.view.load(&machine, &agents, &requests);
                        if let Some(bots) = &bots {
                            state.view.bots(&machine, bots);
                        }
                        if let Some(routines) = &routines {
                            state.view.routines(&machine, routines);
                        }
                        if let Some(projects) = &projects {
                            state.view.projects(&machine, projects);
                        }
                    }
                    Note::Bots { machine, bots } => state.view.bots(&machine, &bots),
                    Note::Requests { machine, requests } => state.view.waiting(&machine, &requests),
                    Note::Launches { machine, launches } => {
                        if let Some(bot) = state.view.followed_bot(&machine) {
                            state.view.launched(&machine, &bot, &launches);
                        }
                    }
                    Note::Listens {
                        machine,
                        bot,
                        listens,
                    } => state.view.listens(&machine, &bot, &listens),
                    Note::Documents {
                        machine,
                        agent,
                        listed,
                    } => state.view.documents(&machine, &agent, &listed),
                    Note::Listed { machine, listed } => {
                        state.view.documents_listed(&machine, &listed);
                    }
                    Note::Limit {
                        machine,
                        agent,
                        line,
                    } => state.view.limit_read(&machine, &agent, &line),
                    Note::Changed => {}
                }
            }
            if let Some(moment) = state.view.folds() {
                inner.fold_soon(moment);
            }
            let batch = Batch {
                events,
                view: state.view.state(),
            };
            (batch, handed)
        };
        listener.batch(batch);
        if handed.is_empty() {
            continue;
        }
        let mut state = inner.state();
        for (id, last) in handed {
            let seen = state.seen.entry(id).or_insert(last);
            *seen = (*seen).max(last);
        }
        keep_seen(&inner.folder, &state.seen);
    }
}

/// `seen.json`, written under the state's lock: two writers never cross.
fn keep_seen(folder: &Path, seen: &BTreeMap<String, u64>) {
    let _ = write_json(&folder.join(SEEN_FILE), seen);
}

/// A machine key as `seen.json` names it: its bytes in hexadecimal.
pub(crate) fn machine_id(key: &PublicKey) -> String {
    key.as_bytes()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

fn now_seconds() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|since| since.as_secs())
        .unwrap_or_default()
}

fn read_json<T: for<'de> serde::Deserialize<'de>>(file: &Path) -> Result<Option<T>, MobileError> {
    match std::fs::read(file) {
        Ok(bytes) => serde_json::from_slice(&bytes)
            .map(Some)
            .map_err(|error| MobileError::new(format!("{}: {error}", file.display()))),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(MobileError::new(format!("{}: {error}", file.display()))),
    }
}

fn write_json(file: &Path, value: &impl serde::Serialize) -> Result<(), MobileError> {
    let bytes = serde_json::to_vec(value).expect("a state is JSON");
    write_private(file, &bytes)
        .map_err(|error| MobileError::new(format!("{}: {error}", file.display())))
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Plain;

    impl Sealer for Plain {
        fn seal(&self, plain: Vec<u8>) -> Result<Vec<u8>, MobileError> {
            Ok(plain)
        }

        fn open(&self, sealed: Vec<u8>) -> Result<Vec<u8>, MobileError> {
            Ok(sealed)
        }
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_limit_is_not_asked_of_a_machine_that_is_off() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().to_string_lossy().into_owned();
        let core = Core::new(path, Arc::new(Plain)).unwrap();
        core.inner.read_limit("server", "a1".to_owned());
        // It gives up at once, where it looked for a link for as long as there was none.
        for _ in 0..100 {
            if core.inner.state().reading.is_empty() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        assert!(core.inner.state().reading.is_empty(), "nothing is asked");
        // The next link asks it, once.
        assert!(core.inner.lost("laptop").is_empty());
        assert_eq!(core.inner.lost("server"), ["a1"]);
        assert!(core.inner.lost("server").is_empty());
    }
}
